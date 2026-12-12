#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y726 (N14) — MUTATE EACH LEG OF THE VERDICT AND REQUIRE A TEST TO REDDEN.

WHAT THIS IS. The sufficient condition `verdict_reason_lint` cannot express.
That gate asks whether a test NAMES each `VerdictReason`; this one asks whether
any test DEPENDS on it. For each variant in turn the leg is broken, the suite is
run, and at least one test must fail. A leg no test misses is a leg that can be
deleted in silence.

TWO OPERATORS, BECAUSE A LEG HAS TWO WAYS TO BE WRONG (R311y727, N16).

  * `sever` — the `out.push(...)` becomes a statement with no effect, so no
    capture can raise the leg. This asks: does anything notice when the reason
    STOPS being reported?
  * `widen` — the single-line `if` guarding that push is `|| true`, so every
    capture raises the leg. This asks: does anything notice when the reason
    starts being reported by captures that are FINE?

R311y726 shipped only the first and wrote the gap down: a guard that is too wide
-- `>= 0` where `> 0` was meant, or a counter read off the wrong plane -- keeps
its push, keeps raising the reason on the fixtures that trip it, and walks
through a severing sweep untouched. The defect it hides is the worse-reading
one: a verdict that cries incomplete over a whole capture teaches an operator to
stop reading verdicts. `widen` is the smallest operator that reaches it, and it
is the exact complement of `sever` -- the two pin the guard from both sides,
false-negative and false-positive.

The condition is preserved inside the widened guard (`(COND) || true`, never a
bare `true`) so that every binding it reads stays read. A bare `true` orphans
the `let`s above it, and this tool would then be reporting its own dead-code
warnings as facts about the verdict.

WHY IT HAD TO EXIST. R311y715 ran exactly this sweep BY HAND and found nine of
the twenty-four guards in the old `is_complete` binding nothing. R311y725 built
the static gate and MEASURED thirteen of twenty-three variants named by no test
at all -- then bound all thirteen, most of them by turning an existing
`!is_complete()` witness into an assertion on `reasons()`. Neither round proved
the legs are load-bearing; both proved something weaker. The register carried the
gap as N14, and a hand-run sweep is not a gate.

WHAT A RESULT MEANS.

  * a mutant whose tests FAIL -- the leg is load-bearing. This is the pass.
  * a mutant whose tests PASS -- nothing in the suite depends on that half of
    the leg. Severed, it can be deleted and no one will know; widened, it can
    fire on every capture in the tree and no one will know.
  * a mutant that does not COMPILE -- proves NOTHING, and is reported as a
    failure of this tool rather than a finding about the code. A mutation that
    cannot be expressed needs a human, and counting it as "red, therefore
    load-bearing" is exactly the false pass this gate exists to refuse.
  * a leg whose guard this tool cannot SEE is likewise a failure of the tool
    and is named. Skipping it would answer half the question in silence, which
    is the population-of-zero green this file exists to refuse.

WHY IT MUTATES THE TREE IN PLACE. The alternative is a copy, and the copy is
worse than it looks: this workspace's cargo root is `crates/` with path
dependencies reaching `../vendor/`, so a hermetic copy is most of the repository.
Instead the original bytes are held, every exit path restores them, and the
restore is verified BYTE FOR BYTE before this reports anything. A signal is an
exit path too: SIGTERM and SIGHUP end a Python process without running a
`finally`, so `InterruptGuard` turns them into an exception for the restore and
the process then dies of the same signal (open-debt item 725, where a `timeout`
around this gate left a mutant in the tree). SIGKILL cannot be caught. A backup
left behind is a previous run that died that way, and the next run REFUSES
rather than guessing which of the two files on disk is the real one.

THE BASELINE IS CHECKED FIRST, and that is not a formality: over a red tree every
mutant is red and this gate would report every leg load-bearing while measuring
nothing. A population-of-zero green, arriving through the front door.
"""

from __future__ import annotations

import os
import re
import shutil
import signal
import subprocess
import sys
import time
import typing
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from artifact_root import artifact  # noqa: E402  (a sibling: where products are)
# The static lint's parser, imported rather than rewritten: the population of
# legs must be the one both gates check.
import verdict_reason_lint  # noqa: E402

#: What ends this process from outside while a mutant is on disk: a `timeout`
#: or a cancelled job (SIGTERM), a closed session (SIGHUP), a terminal
#: (SIGINT). Python makes only SIGINT an exception by default.
INTERRUPTS = (signal.SIGTERM, signal.SIGHUP, signal.SIGINT)


class Interrupted(BaseException):
    """A signal in `INTERRUPTS`, raised so the restore in `finally` runs.

    A `BaseException`, so no `except Exception` between the signal and the
    restore can swallow it and carry on sweeping a tree that should stop.
    """

    def __init__(self, signum: int) -> None:
        super().__init__(signum)
        self.signum = signum


class InterruptGuard:
    """While installed, a signal in `INTERRUPTS` raises `Interrupted`.

    Once `restoring` is set -- by the first signal, or by the `finally` that
    puts the pristine bytes back -- a signal is only recorded in `pending`:
    raising there would stop the restore half way, which is the damage this
    exists to prevent. The caller ends with `pending` once the tree is whole.
    """

    def __init__(self) -> None:
        self.restoring = False
        self.pending: int | None = None
        self._saved: dict[int, typing.Any] = {}

    def _on_signal(self, signum: int, _frame: object) -> None:
        if self.pending is None:
            self.pending = signum
        if not self.restoring:
            self.restoring = True
            raise Interrupted(signum)

    def install(self) -> None:
        for sig in INTERRUPTS:
            self._saved[sig] = signal.signal(sig, self._on_signal)

    def uninstall(self) -> None:
        for sig, handler in self._saved.items():
            signal.signal(sig, handler)
        self._saved.clear()


def die_of(signum: int) -> typing.NoReturn:
    """End this process by `signum` itself, so a caller reading the exit status
    sees the signal it sent rather than an ordinary failure."""
    signal.signal(signum, signal.SIG_DFL)
    signal.raise_signal(signum)
    # Reached only if the default action did not end the process.
    sys.exit(128 + signum)


def interrupt_probe(path: Path, signame: str, guarded: bool) -> int:
    """The selftest's child: mutate `path`, take `signame`, restore in `finally`.

    The same shape as `main`'s sweep, reduced to one file. A second signal is
    sent from inside the restore, which must be recorded and not raised.
    """
    signum = getattr(signal, signame)
    pristine = path.read_text(encoding="utf-8")
    guard = InterruptGuard()
    if guarded:
        guard.install()
    else:
        # As a process that handles no signal ends: the entry's handler (`tool_memory.hold`)
        # would turn the signal into an exit.
        signal.signal(signum, signal.SIG_DFL)
    # `raise_signal` runs the Python handler before it returns, so the probe
    # does not depend on where the interpreter next checks for signals.
    try:
        path.write_text("mutant\n", encoding="utf-8")
        signal.raise_signal(signum)
    finally:
        guard.restoring = True
        signal.raise_signal(signum)
        path.write_text(pristine, encoding="utf-8")
        guard.uninstall()
    if guard.pending is not None:
        raise Interrupted(guard.pending)
    return 0

REPO_ROOT = Path(__file__).resolve().parents[2]

# The file the legs live in, and where its untouched bytes are held while a
# mutant is on disk.
#
# R2268 (open-debt item 609) — the backup is a DIRECTORY, not a name. There
# used to be a `BACKUP` constant spelling one file,
# `crates/target/verdict-mutation/report.rs.pristine`, and a pre-flight that
# tested it. Nothing has written that name since the sweep grew past one file:
# the only code that creates a backup writes `<path with / as __>.pristine`, so
# that guard had NO PATH TO BEING TRUE and the one below it did all the work.
# Two guards spelling different names means one of them is vacuous, and the
# vacuous one is where the better sentence had been left.
SOURCE = Path("crates/wz-capture/src/report.rs")
# A product, like the build directory below: under WZ_ARTIFACT_ROOT when it is
# set (scripts/lib/artifact-root.sh), so both are absolute paths.
BACKUP_DIR = artifact("crates/target/verdict-mutation")
BACKUP_SUFFIX = ".pristine"

# The test that killed each mutant when it was last asked, by cargo's own rerun words
# (`--killers-from` writes it from a run's log). A mutant asks its prior killer ALONE before its
# suite: one failing test is a kill whichever test it is, so the verdict is the suite's, and a kill
# that one test settles costs that test instead of every test of the leg's crates (313 to 455 s
# for each of the slowest ten mutants). A row that no longer kills, names a renamed test or a target this cannot
# select, or is missing, falls back to the suite exactly as if there were no table.
KILLERS = Path(__file__).resolve().parent / "verdict_leg_killers.tsv"
# cargo's words for the test binary that failed: to rerun pass `-p wz-capture --lib`.
RERUN = re.compile(r"to rerun pass `(?P<args>[^`]+)`")
# The evidence line of a kill as `kill_line` writes it, after a hosted log's timestamp or not.
KILL_LINE = re.compile(
    r"^(?:\d{4}-\d\d-\d\dT\S+Z)?\s+(?P<mutant>.+?) \[(?P<op>[a-z]+)\]: killed by .*?"
    r" — killer `(?P<test>[^`]+)` via `(?P<rerun>[^`]+)`"
)
#: `(cargo rerun arguments, test name)`: one test, and the binary cargo says it is in.
Killer = tuple[str, str]


def backup_name(rel: str) -> str:
    """The file name this tool holds `rel`'s pristine bytes under.

    R2268 (item 609) — this used to be an expression inlined at the one place
    that built the map, which is why the ORPHAN question below could not be
    asked: naming the encoder is what makes "which names are ours" a set.

    ⛔ The encoding is LOSSY AND COLLIDING, measured rather than assumed:
    `crates/wz-capture/src/report.rs` and `crates__wz-capture/src/report.rs`
    produce the SAME name, and a path that already contains `__` does not
    survive a round trip. So nothing may DECIDE anything by decoding a name
    back into a path -- see `orphan_verdict`, which prints a decoded guess and
    labels it a guess.
    """
    return rel.replace("/", "__") + BACKUP_SUFFIX

# A build directory of this sweep's own, so twenty-three recompiles do not
# evict the tree's ordinary one.
TARGET_DIR = artifact("crates/target/verdict-mutation/target")


# R2268 (open-debt item 609) — WHAT A LEFTOVER BACKUP MEANS, decided rather
# than assumed.
#
# ## What the old pre-flight did, and the day it nearly cost
#
# It tested `backup.exists()` and said, for every case: "a previous run died
# with a MUTANT on disk. Compare it against <file>, restore by hand, delete the
# backup, and run again." Following that instruction on 2026-09-02 would have
# been DESTRUCTIVE. Five backups were present; every one carried
# `SPDX-License-Identifier: LGPL-3.0-or-later`, from before the 2026-08-25
# relicense; and all five working files were byte-identical to HEAD. There was
# no mutant anywhere. "Restoring" would have reinstated the old licence header
# and months-old code.
#
# ## Three states, not one, and the discriminator is already in the repo
#
# A backup is a copy of the file BEFORE mutation, so it is never itself a
# mutant; the mutant, if there is one, is in the WORKING TREE. That makes
# `git` the oracle, and no new heuristic is needed:
#
#   * worktree == HEAD  -> nothing was left mutated. The backup is DEBRIS.
#     Whether it also matches HEAD only changes what we SAY, not what we do.
#   * worktree != HEAD, backup == HEAD -> the working tree is a mutant and the
#     backup is the real pristine. Restoring is right, and this refuses to
#     guess further: it stops and says so.
#   * worktree != HEAD, backup != HEAD, backup != worktree -> all three
#     disagree. The backup is STALE, and restoring from it walks the tree
#     BACKWARDS. This is the case the old wording got wrong, and here it
#     REFUSES to recommend a restore.
#   * worktree != HEAD, backup == worktree -> somebody is editing, and the
#     backup is a copy of that edit. Nothing is lost by dropping it.
#
# ## Why the safe states CLEAR rather than stop
#
# The old guard made this lane PERMANENTLY red until a human deleted a file by
# hand, and hosted CI never saw it because every run gets a fresh runner. When
# the derivation proves there is no mutant, stopping buys nothing and costs the
# lane. It stops only where a human judgement is actually required.
#
# ⛔ THE FIVE BRANCHES ARE A PARTITION, and that is checked rather than hoped
# for. The three comparisons admit eight assignments and equality is
# transitive, so any two of them force the third: (worktree==HEAD,
# backup==HEAD, backup==worktree) cannot be (0,1,1), (1,0,1) or (1,1,0). Five
# remain, and the branches below take exactly those five. There is therefore NO
# fall-through case, and writing one would have been the same defect this
# function exists to remove -- a guard with no path to being true. `unknown` is
# reserved for the one thing that genuinely can happen and is not a state of
# the files: the oracle being unreadable.
class Preflight(typing.NamedTuple):
    """What to do about one leftover backup, and what to say about it."""

    #: `clean` / `debris` / `stale-debris` / `edited` / `mutant` /
    #: `stale-backup` / `unknown`
    state: str
    #: True when the sweep may proceed after dropping the backup
    proceed: bool
    #: what to print; `None` only for `clean`
    message: str | None


def preflight(
    rel: str,
    worktree: bytes,
    backup: bytes | None,
    head: bytes | None,
) -> Preflight:
    """Classify one leftover backup. Pure: bytes in, verdict out.

    `head` is `None` when the file's committed bytes could not be read, which
    is not a pass -- a guard that cannot reach its oracle must say so, the same
    rule this tool applies to its own inputs elsewhere.
    """
    if backup is None:
        return Preflight("clean", True, None)
    if head is None:
        return Preflight(
            "unknown",
            False,
            f"a backup for `{rel}` is present and its committed bytes could "
            f"not be read, so nothing here can tell debris from a mutant. "
            f"A guard that cannot reach its oracle does not get to pass.",
        )
    w_head = worktree == head
    b_head = backup == head
    b_work = backup == worktree
    if w_head and b_head:
        return Preflight(
            "debris",
            True,
            f"a backup for `{rel}` was left behind by a run that did not "
            f"finish, and the working file is identical to HEAD -- no mutant "
            f"was left on disk. Dropping the backup and continuing.",
        )
    if w_head and not b_head:
        return Preflight(
            "stale-debris",
            True,
            f"a backup for `{rel}` was left behind and is OLDER than HEAD -- "
            f"the file has been committed over since. The working file is "
            f"identical to HEAD, so there is no mutant; restoring from that "
            f"backup would walk the tree backwards. Dropping it and "
            f"continuing.",
        )
    if not w_head and b_head:
        return Preflight(
            "mutant",
            False,
            f"`{rel}` differs from HEAD and its backup matches HEAD, which is "
            f"what a run dying mid-mutation leaves. Restore `{rel}` from the "
            f"backup, delete the backup, and run again.",
        )
    if b_work:
        return Preflight(
            "edited",
            True,
            f"`{rel}` differs from HEAD and its backup is a copy of exactly "
            f"those bytes, so the difference is an edit in progress and not a "
            f"mutant. Dropping the backup and continuing.",
        )
    return Preflight(
        "stale-backup",
        False,
        f"`{rel}`, its backup and HEAD all disagree, and the backup is "
        f"not HEAD. This tool will not guess which copy is real, and it "
        f"will NOT tell you to restore: that backup predates HEAD, so "
        f"restoring from it would undo committed work. Decide by hand "
        f"which bytes are wanted, then delete the backup.",
    )


def committed_bytes(rel: str) -> bytes | None:
    """`rel` as HEAD holds it, or `None` when git cannot say."""
    out = subprocess.run(
        ["git", "show", f"HEAD:{rel}"],
        cwd=REPO_ROOT,
        capture_output=True,
    )
    return out.stdout if out.returncode == 0 else None


# R2268 (open-debt item 609, condition 6) — THE POPULATION COMES FROM THE
# DIRECTORY, not from what this run happens to mutate.
#
# `backup_of` is built from `[SOURCE] + the files named in PREDICATES`. Classify
# only those and a `.pristine` belonging to a file that has since LEFT
# `PREDICATES` is never looked at by anything, ever: not debris, not a mutant,
# not reported -- simply invisible. That is the rule "an unclassified thing is
# RED, not a pass" broken by the classifier's own reach, and it is the same seam
# the five-state split was closing one layer up.
#
# ⚠ Stated precisely: this is not a hole that HAS leaked, it is one that cannot
# be seen. Measured over the last twenty commits that moved this file, the
# `PREDICATES` file set was always the same five (agg, exchange, filter, lib,
# report) and no orphan has ever existed. But the set does move -- `432296ed`
# GREW it by adding the predicate layer -- and the shrinking direction is what
# strands a backup. A gate for a case that has not happened yet only lives if it
# is shown red on one, which is why the sweep below is proved by making one.
#
# ⛔ AND A REFUTED PRESCRIPTION, recorded where it would be repeated. Item 609
# first said to "decode the name back into a path and put it through the same
# classifier". That is NOT safe: `backup_name` is lossy and collides (see its
# docstring). Decoding to judge would hand `preflight` a path that is not the
# one the bytes came from, and `git show HEAD:<wrong path>` answering is worse
# than it failing. So an orphan is refused BY NAME, unconditionally, and the
# decoded path appears only in the message, marked as a guess.
def orphans(present: typing.Iterable[str], expected: typing.Iterable[str]) -> list[str]:
    """Backup file names on disk that this run does not account for."""
    return sorted(set(present) - set(expected))


def orphan_verdict(name: str) -> Preflight:
    """Refuse one unaccounted-for backup, and guess out loud."""
    guess = name[: -len(BACKUP_SUFFIX)].replace("__", "/")
    return Preflight(
        "orphan",
        False,
        f"`{BACKUP_DIR / name}` is a backup this run cannot account for: no "
        f"file it touches is held under that name. It was most likely left by "
        f"a run whose file set differed from this one's. This tool will NOT "
        f"decide what it is -- the name encoding is lossy and collides, so "
        f"reading a path back out of it would judge the wrong file -- but as "
        f"a GUESS ONLY, unverified, the name reads as `{guess}`. Check that "
        f"file by hand, then delete the backup.",
    )

# One leg, as `reasons()` raises it.
PUSH = re.compile(r"^(\s*)out\.push\(VerdictReason::(\w+)\);\s*$", re.M)

# One leg's GUARD -- the single-line `if` whose whole body is that push.
#
# The shape is insisted upon rather than searched for. A guard spread over
# several lines, or one holding more than the push, is not matched here and is
# then reported BY NAME as a leg this tool could not ask its second question of.
# Guessing at where such a condition begins is how a mutation tool starts
# producing findings about its own parsing.
GUARD = re.compile(
    r"^(?P<indent>[ \t]*)if (?P<cond>.+) \{\n"
    r"(?P<push>[ \t]*out\.push\(VerdictReason::(?P<variant>\w+)\);)$",
    re.M,
)


def sever(pristine: str, variant: str) -> str:
    """Operator 1 — this leg can no longer be raised by any capture."""
    return PUSH.sub(
        lambda m: (
            f"{m.group(1)}let _ = VerdictReason::{m.group(2)};"
            if m.group(2) == variant
            else m.group(0)
        ),
        pristine,
    )


def widen(pristine: str, variant: str) -> str:
    """Operator 2 — this leg is now raised by EVERY capture.

    `(COND) || true` and not `true`: the condition still runs, so every binding
    it reads stays read and the mutant does not collect unused-variable
    warnings that have nothing to do with the verdict.
    """

    def rewrite(m: re.Match) -> str:
        if m.group("variant") != variant:
            return m.group(0)
        return f"{m.group('indent')}if ({m.group('cond')}) || true {{\n{m.group('push')}"

    return GUARD.sub(rewrite, pristine)


# A comparison against a literal, which is what almost every guard here is.
LITERAL_CMP = re.compile(r">\s*(\d+)\b")


def tighten(cond: str) -> str | None:
    """`cond` with its threshold moved ONE step, or None if it has no threshold.

    Two shapes, in order:

      * `.. > <literal> ..` becomes `.. > <literal + 1> ..`, which reaches the
        comparisons written inside a closure (`is_some_and(|q| q.x > 0)`) as
        well as the plain ones.
      * a single TOP-LEVEL `>` between two expressions becomes
        `lhs > (rhs) + 1`. Depth-aware, so a `>` inside a call's arguments is
        not mistaken for the comparison.

    Ambiguity returns None rather than guessing: two literal comparisons in one
    guard could be tightened two ways and picking one silently would make this
    operator's question unstatable.
    """
    hits = list(LITERAL_CMP.finditer(cond))
    if len(hits) == 1:
        m = hits[0]
        return f"{cond[: m.start()]}> {int(m.group(1)) + 1}{cond[m.end() :]}"
    if len(hits) > 1:
        return None
    depth, at, seen = 0, -1, 0
    for i, ch in enumerate(cond):
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
        elif ch == ">" and depth == 0:
            if i + 1 < len(cond) and cond[i + 1] == "=":
                continue
            if i and cond[i - 1] in "-=<>":
                continue
            at, seen = i, seen + 1
    if seen == 1:
        return f"{cond[:at]}> ({cond[at + 1 :].strip()}) + 1"
    return None


def boundary(pristine: str, variant: str) -> str | None:
    """Operator 3 — the leg's threshold moves ONE step.

    R311y727 (N18) — `sever` and `widen` are the two EXTREMES of a guard: never
    true and always true. A guard wrong by a step sits between them, and both
    extremes step right over it. `> 1` where `> 0` was meant keeps firing on
    every fixture that trips the leg hard and stays quiet exactly where the
    right guard was quiet -- the one capture it now misses is the one holding a
    single instance of the thing.

    So this asks a question the other two cannot: is there a fixture that trips
    this leg with the SMALLEST possible evidence? A suite whose every fixture
    loses three packets never notices a reader that stopped reporting one.

    Returns None when the guard holds no threshold to move -- `drops().any()`,
    `!gaps().is_clean()`. That is a fact about the guard, not a failure, and it
    is reported by name rather than skipped.
    """
    reached = False

    def rewrite(m: re.Match) -> str:
        nonlocal reached
        if m.group("variant") != variant:
            return m.group(0)
        tightened = tighten(m.group("cond"))
        if tightened is None:
            return m.group(0)
        reached = True
        return f"{m.group('indent')}if {tightened} {{\n{m.group('push')}"

    out = GUARD.sub(rewrite, pristine)
    return out if reached else None


# ─── The PREDICATE layer (R311y729, N20) ────────────────────────────
#
# Eight of the twenty-three guards hold no threshold of their own: they ask
# `drops().any()`, `!gaps().is_clean()`, `!selection().is_decisive()`. R311y728
# named them and moved on, which was honest and left the most interesting legs
# -- the plane and bounds ones, whose fixtures are hardest to reduce to a single
# instance -- with no boundary question at all.
#
# The thresholds are one level down, inside those predicates, so this follows
# the call ONE STEP and moves them there. What that buys is the same question in
# a different unit: not "does a fixture trip THIS LEG with the smallest
# evidence" but "does any test depend on this PREDICATE's threshold". The unit
# is deliberately not the leg -- three legs share `is_decisive`, so a mutant
# there is answered by any of them, and claiming otherwise would be this tool
# reporting a precision it does not have.
#
# Each recipe is an exact (anchor, old, new) inside one function. A recipe whose
# `old` no longer matches, or matches twice, FAILS the run rather than being
# skipped: the predicate moved, and a stale recipe silently mutating nothing is
# the population-of-zero green in its purest form.

_IS_CLEAN_OLD = """    pub fn is_clean(&self) -> bool {
        *self == Self::default()
    }"""


def _relax_field(*fields: str) -> str:
    """`is_clean` that forgives ONE of each named field, and nothing else.

    R311y730 (N22) — several fields at once, because some COUNTERS ARE COUPLED.
    All three producers of `halted_batches` and `unparsed_bytes` raise them in
    one `if`, so a capture holding a single halt has both at one; relaxing
    either alone leaves the other holding the plane unclean and the mutant
    survives no matter what any fixture does. Asking about the PAIR is the
    question a fixture can answer, which is R311y716's lesson in the small: when
    legs are coupled, move the unit rather than demand an impossible isolation.
    """
    body = "\n".join(
        f"        relaxed.{f} = relaxed.{f}.saturating_sub(1);" for f in fields
    )
    return f"""    pub fn is_clean(&self) -> bool {{
        let mut relaxed = *self;
{body}
        relaxed == Self::default()
    }}"""


PREDICATES = [
    # `DissectionDrops::any` -- six counters ORed. Each is its own question:
    # "is there a capture that gave up exactly one of THESE".
    *[
        (
            f"drops.any/{f}",
            "crates/wz-capture/src/lib.rs",
            "pub fn any(&self) -> bool {",
            f"self.{f} > 0",
            f"self.{f} > 1",
        )
        for f in (
            "frames",
            "stream_bytes",
            "skipped",
            "flows",
            "scouting",
            "scout_askers",
        )
    ],
    # R311y860 -- `SkipCensus::bytes_absent`, six counters SUMMED. Same unit as
    # `drops.any` above and for the same reason: each field is a different way
    # for the capture to be short, and zeroing one asks "is there a capture that
    # loses bytes exactly THIS way, and does anything notice".
    #
    # The sum has no threshold inside it, which is why the relaxation is per
    # field rather than a `> 0` moved to `> 1`: the threshold lives at the
    # guard, where `boundary` already mutates it. What is one level down here is
    # the SET of reasons, not a number.
    *[
        (
            f"SkipCensus.bytes_absent/{f}",
            "crates/wz-capture/src/lib.rs",
            "pub fn bytes_absent(&self) -> usize {",
            f"self.{f}",
            "0",
        )
        for f in (
            "unsupported_link_type",
            "truncated",
            "ipv4_fragment",
            "ipv6_extension_chain",
            "ipv6_fragment",
            "unwalked_encapsulation",
            # R311y864 -- GRE opened, payload ethertype not walked. A seventh
            # way to be short, and it is here because `unswept_summands`
            # DEMANDED it: the sweep named `self.gre_payload` on the first run
            # after the field landed, which is the first time that check has
            # fired on a round that was not the one that wrote it.
            "gre_payload",
            # Round 2013 (item 256) -- a chain longer than the walk goes, split
            # out of `unwalked_encapsulation` so the page stops naming an
            # OPENED protocol as unsupported. An eighth way to be short, and it
            # is here for the same reason `gre_payload` is: the check demanded
            # it on the first run after the field landed. Item 256 predicted
            # this line ("a census field grows and so does a recipe") before
            # either was written.
            "encapsulation_too_deep",
        )
    ],
    # R311y861 -- `Dissection::unfinished_fragment_chains`, three ENDS summed.
    #
    # `ip_fragment_pending` left the list above because a piece held at the door
    # is not absent: the datagram it belongs to may complete a packet later, and
    # counting it as a loss made the verdict fire on ordinary fragmentation. The
    # question moved one level out, from pieces to CHAINS, and this is where it
    # is asked now.
    #
    # Registered per end rather than as one guard even though `uncovered_calls`
    # does not demand it -- the guard holds a single call, so the check that
    # forced the six recipes above never reaches this one. Declared anyway: the
    # three ends are three different fixtures and three different things for an
    # operator to do about them, and a sweep that only moved the sum would pass
    # with two of them witnessed by nothing.
    *[
        (
            f"Dissection.unfinished_fragment_chains/{expr}",
            "crates/wz-capture/src/lib.rs",
            "pub fn unfinished_fragment_chains(&self) -> usize {",
            expr,
            "0",
        )
        for expr in (
            "s.expired",
            "s.evicted",
            "self.open_fragment_chains()",
        )
    ],
    # The two gap structs compare against `default()`, so there is no threshold
    # to move -- the relaxation has to be per FIELD, which is the right unit
    # anyway: each field is a different way for the plane to be short.
    *[
        (
            f"ThroughputGaps.is_clean/{'+'.join(fs)}",
            "crates/wz-capture/src/agg.rs",
            _IS_CLEAN_OLD,
            _IS_CLEAN_OLD,
            _relax_field(*fs),
        )
        # The first is a PAIR because those two counters cannot move apart.
        for fs in (
            ("halted_batches", "unparsed_bytes"),
            ("undecompressible_batches",),
            ("unresolvable_fragments",),
        )
    ],
    *[
        (
            f"ExchangeGaps.is_clean/{f}",
            "crates/wz-capture/src/exchange.rs",
            _IS_CLEAN_OLD,
            _IS_CLEAN_OLD,
            _relax_field(f),
        )
        for f in (
            "orphan_responses",
            "unstamped",
            "non_monotonic",
            "unattributed_requests",
        )
    ],
    (
        "Selection.is_decisive/undecided",
        "crates/wz-capture/src/filter.rs",
        "pub fn is_decisive(&self) -> bool {",
        "self.undecided == 0",
        "self.undecided <= 1",
    ),
    # `DissectionHealth::transport_uncorroborated` -- the guard of
    # `ChecksumsUncorroborated`. Before the offload fix the leg compared the
    # counts inline (`invalid > 0 && valid == 0`), so `boundary` reached the
    # threshold at the guard; the condition now lives one level down, in a
    # predicate that hands three counters to `layer_uncorroborated`, and
    # `boundary` finds no `>` in `health().transport_uncorroborated()`.
    #
    # Two units, because the rule has two places to be wrong. The ARGUMENTS the
    # predicate passes: each counter is zeroed in turn, which asks "is there a
    # capture that only THIS counter tells apart". And the RULE,
    # `valid == 0 && (invalid > 0 || partial > 0)`: each comparison moved one
    # step and each connective flipped, which asks the same of the threshold.
    #
    # The rule is shared with the `ip` and `tunnel` entries of
    # `uncorroborated_layers`, so a kill of a rule mutant may come from a test of
    # the health document rather than of the verdict; the argument mutants are
    # the transport layer's own and pin THIS leg's inputs.
    *[
        (
            f"DissectionHealth.transport_uncorroborated/{f}",
            "crates/wz-capture/src/lib.rs",
            "pub(crate) fn transport_uncorroborated(&self) -> bool {",
            f"self.transport_checksum_{f}",
            "0",
        )
        for f in ("valid", "invalid", "partial")
    ],
    *[
        (
            f"layer_uncorroborated/{label}",
            "crates/wz-capture/src/lib.rs",
            "const fn layer_uncorroborated(valid: usize, invalid: usize, partial: usize) -> bool {",
            old,
            new,
        )
        for label, old, new in (
            ("valid-forgives-one", "valid == 0", "valid <= 1"),
            ("invalid-needs-two", "invalid > 0", "invalid > 1"),
            ("partial-needs-two", "partial > 0", "partial > 1"),
            (
                "failure-and-partial-both",
                "(invalid > 0 || partial > 0)",
                "(invalid > 0 && partial > 0)",
            ),
            (
                "judged-not-required",
                "valid == 0 && (invalid",
                "valid == 0 || (invalid",
            ),
        )
    ],
]


# Predicate thresholds NO fixture in this tree reaches at exactly one, each with
# why it is not paid yet. Registered rather than tolerated: every one is printed
# on the way to OK, so the list is read every run, and a survivor that is NOT on
# it still fails. R311y729 measured nine survivors and paid the three that could
# be reduced to a single instance today (the exchange gap counters); these six
# need a fixture built around the bound rather than a fixture adjusted.
#
# R311y860 admits a SECOND class, because the first two entries are not of the
# kind the paragraph above describes and filing them as "unbuilt" would be the
# dishonest half of an honest register. `SkipReason::Ipv4Fragment` and
# `SkipReason::Ipv6Fragment` are constructed NOWHERE in this tree: every IP
# fragment `Dissection` sees goes to the reassembly table and is recorded as
# `IpFragmentPending` or completes. The counters they feed are therefore
# structurally zero, and no fixture can move them without a code change.
#
# So the register now carries two sentences, and each entry says which it is:
# UNBUILT (a fixture nobody has written) or UNREACHABLE (a counter no path
# sets). The difference matters to a reader deciding what to do about it — the
# first is a test to write, the second is a decision about whether the counter
# should exist at all, which is filed as a carry rather than taken here.
UNWITNESSED = {
    "SkipCensus.bytes_absent/ipv4_fragment": (
        "UNREACHABLE: nothing in this tree constructs `SkipReason::Ipv4Fragment`. "
        "`Dissection::push_packet` routes every IPv4 fragment to `push_fragment`, "
        "which records `IpFragmentPending` or completes the datagram "
        "(crates/wz-capture/src/lib.rs:4125). The variant exists for a consumer "
        "of `link::decapsulate` that declines to reassemble, and this tree "
        "has none, so the counter is structurally zero and a fixture cannot "
        "move it."
    ),
    "SkipCensus.bytes_absent/ipv6_fragment": (
        "UNREACHABLE: the v6 twin of the row above, and unreachable for the same "
        "reason — the IPv6 fragment header reaches the same reassembly table. "
        "Both are reported in the skip census and in both renderings as fields "
        "that can never be non-zero, which is the part worth deciding about."
    ),
}


# Which (TYPE, predicate) pairs the recipes above cover.
#
# R311y731 (N23) made this check exist; R311y732 (N24) raises it from names to
# TYPES, which is what it needed to actually answer the question. Keying on the
# accessor name accepted `(gaps, is_clean)` for any struct reached through a
# method called `gaps` -- and this tree already has two: `ExchangeTable::gaps`
# returns `ExchangeGaps` while `PayloadCensus::gaps` and `ThroughputTable::gaps`
# return `ThroughputGaps`. A third type behind the same name would have walked
# straight through.
#
# The type is READ FROM THE DECLARATION rather than inferred: an accessor's
# return type is written down at its `fn`, and a recipe sits inside an `impl`
# block that names the type it mutates. Neither needs type inference, which is
# what made R311y731 stop at names.
COVERED_TYPES = {
    ("DissectionDrops", "any"),
    ("SkipCensus", "bytes_absent"),
    ("Dissection", "unfinished_fragment_chains"),
    ("ThroughputGaps", "is_clean"),
    ("ExchangeGaps", "is_clean"),
    ("Selection", "is_decisive"),
    ("DissectionHealth", "transport_uncorroborated"),
}

# A no-argument method call. Adapters (`is_some_and(..)`, `map_or(..)`) carry
# arguments and so never match -- their inner comparison is `boundary`'s job,
# not a predicate's.
CALL = re.compile(r"\.(\w+)\(\)")

# An accessor's declared return type, and the `impl` a recipe sits in.
#
# R311y860 — the return may be a REFERENCE, and until this round the pattern
# stopped at the `&`. `Dissection::skip_census` returns `&SkipCensus`, so the
# type came back as the empty set and the guard leaning on it was reported as
# `<unknown:skip_census>`: an honest refusal, but one that named the accessor
# rather than the type, so the reader could not tell "this predicate has no
# recipe" from "this tool cannot see the type". A borrowed threshold is exactly
# as mutable as an owned one; the borrow is a calling convention.
RETURNS = re.compile(r"\bfn\s+{name}\s*\(\s*&self\s*\)\s*->\s*&?(?:'\w+\s+)?([\w:]+)")
IMPL = re.compile(r"^impl(?:<[^>]*>)?\s+([A-Za-z_]\w*)", re.M)

# R311y862 — one term of a summing predicate: a bare `self.field` read and
# nothing else. See `unswept_summands` for why the test has to be this tight.
SUMMAND = re.compile(r"self\.\w+")

# Round 2012 (item 253) — ONE TERM OF A PREDICATE, whatever joins them.
#
# A field or accessor read on a receiver: `self.frames`, `s.expired`,
# `self.open_fragment_chains()`. The trailing `()` is part of the term because
# a recipe zeroes the CALL, not the name.
#
# Deliberately NOT anchored to `self`: `unfinished_fragment_chains` binds
# `let s = self.fragments.stats()` and adds `s.expired + s.evicted`, and those
# two are exactly the terms a recipe zeroes. A pattern that only saw `self.`
# would report that predicate as having one term (`self.open_fragment_chains`)
# and miss the two that a `let` had renamed.
TERM = re.compile(r"\b([a-z_]\w*)((?:\.\w+)+)(\(\))?")

# Receivers that name a NAMESPACE rather than a value, so a read through them
# is not a term this gate can ask a recipe to zero.
NOT_A_RECEIVER = frozenset({"crate", "core", "alloc", "std", "super"})


def _last_segment(path: str) -> str:
    return path.rsplit("::", 1)[-1]


_SOURCES: list[str] | None = None


def _crate_sources() -> list[str]:
    """Every crate source, read once. The type lookup runs per guard and this
    keeps it from re-reading the tree each time."""
    global _SOURCES
    if _SOURCES is None:
        _SOURCES = [
            p.read_text(encoding="utf-8", errors="replace")
            # RELATIVE (R2338): whether an ABSOLUTE test means the same thing
            # is a fact about where the tree happens to sit, not about this
            # walk.
            for p in sorted((REPO_ROOT / "crates").rglob("*.rs"))
            if "target" not in p.relative_to(REPO_ROOT).parts
        ]
    return _SOURCES


def accessor_types(accessor: str) -> set[str]:
    """Every type an accessor of this name is declared to return.

    ALL of them, not one: two structs in this tree answer to `gaps()`, and
    picking either would be this tool guessing which receiver a guard held.
    Requiring every candidate to be covered is the conservative direction.
    """
    pattern = re.compile(RETURNS.pattern.format(name=re.escape(accessor)))
    out: set[str] = set()
    for text in _crate_sources():
        for hit in pattern.finditer(text):
            out.add(_last_segment(hit.group(1)))
    return out


# The type an `impl` block is for: `impl T`, `impl<..> T` and `impl Trait for T`.
IMPL_FOR = re.compile(
    r"^impl(?:<[^>]*>)?\s+(?:[\w:]+(?:<[^>]*>)?\s+for\s+)?([A-Za-z_]\w*)", re.M
)


def predicate_owners(predicate: str) -> set[str]:
    """Every type that declares a `&self` method of this name.

    `accessor_types` answers by NAME across the whole tree, so an accessor that
    two crates spell alike returns both of their types: `health` is
    `Dissection::health -> DissectionHealth` and also the live handle's
    `health -> String`. Only the first can own `transport_uncorroborated`, and
    `String` has no such method for a recipe to mutate. Asking which types
    declare the predicate is a fact read from the same declarations, with no
    type inference.
    """
    pattern = re.compile(r"\bfn\s+" + re.escape(predicate) + r"\s*\(\s*&self\b")
    out: set[str] = set()
    for text in _crate_sources():
        for hit in pattern.finditer(text):
            impls = IMPL_FOR.findall(text[: hit.start()])
            if impls:
                out.add(impls[-1])
    return out


def narrow_candidates(candidates: set[str], owners: set[str]) -> set[str]:
    """The accessor's return types that can actually own the predicate.

    CONSERVATIVE in the one direction that matters: when no candidate is a known
    owner (a trait-provided method, a macro-generated one) nothing is dropped,
    so a predicate this tool cannot place is still asked about by every type it
    might have been, exactly as before this narrowing existed.
    """
    return (candidates & owners) or candidates


def recipe_types() -> set[tuple[str, str]]:
    """`(type, predicate)` for each recipe, read from its `impl` block."""
    out: set[tuple[str, str]] = set()
    for _label, rel, anchor, _old, _new in PREDICATES:
        text = (REPO_ROOT / rel).read_text(encoding="utf-8")
        if anchor not in text:
            continue
        at = text.index(anchor)
        name = re.search(r"fn (\w+)\(", anchor)
        impls = IMPL.findall(text[:at])
        if name and impls:
            out.add((impls[-1], name.group(1)))
    return out


def uncovered_calls(pristine: str) -> list[tuple[str, str, str, str]]:
    """`(variant, accessor, type, predicate)` for guards leaning on an unmutated
    threshold.

    EVERY guard is asked, not only the ones `boundary` cannot reach. R311y731
    filtered on reachability as a proxy for "depends on a predicate", and the
    two come apart the moment a guard has two clauses: `x > 0 && !y.is_clean()`
    is reached by `boundary` on the first half and its second half would never
    be asked about.
    """
    out: list[tuple[str, str, str, str]] = []
    for g in GUARD.finditer(pristine):
        calls = CALL.findall(g.group("cond"))
        if len(calls) < 2:
            continue
        accessor, predicate = calls[-2], calls[-1]
        candidates = accessor_types(accessor)
        if candidates:
            candidates = narrow_candidates(candidates, predicate_owners(predicate))
        for ty in candidates or {f"<unknown:{accessor}>"}:
            if (ty, predicate) not in COVERED_TYPES:
                out.append((g.group("variant"), accessor, ty, predicate))
    return out


def result_expression(body: str) -> str:
    """A predicate body's RESULT, with its `let` bindings dropped.

    Round 2012 (item 253) — the bindings have to go or the reads that produce
    them are counted as terms. `unfinished_fragment_chains` opens with
    `let s = self.fragments.stats();`, and that call is how the terms are
    OBTAINED rather than one of them: no recipe zeroes it, and requiring one
    would be this gate inventing a finding.

    Split on `;` rather than parsed, which is enough because a predicate is one
    expression with at most a few bindings in front of it — and if one ever
    stops being that, the terms it reports change and a recipe has to be
    written, which is the direction this gate is meant to fail in.
    """
    statements = [s for s in body.split(";") if s.strip()]
    return statements[-1] if statements else ""


def predicate_terms(body: str) -> set[str]:
    """Every term a predicate's result reads, whatever operator joins them."""
    out: set[str] = set()
    for receiver, path, call in TERM.findall(result_expression(body)):
        if receiver in NOT_A_RECEIVER:
            continue
        out.add(f"{receiver}{path}{call}")
    return out


def unswept_summands() -> list[tuple[str, str]]:
    """`(anchor, term)` for every term a recipe-bearing predicate reads that no
    recipe touches.

    R311y862 — THE RECIPE LISTS ARE HAND-WRITTEN AND THE ACCESSORS THEY DESCRIBE
    ARE NOT. `SkipCensus::bytes_absent` grew a sixth field this round; the loop
    above names five, and nothing would have said so — the new counter would
    have been swept by no mutant while the gate reported OK, which is coverage
    claimed rather than measured. Exactly the shape this file exists to refuse,
    on the file itself.

    Read from the function body rather than from a second list, because a second
    list is the thing that just went stale.

    ## Round 2012 (item 253) — WHY THIS STOPPED BEING ABOUT SUMS

    It used to split the body on `+` and walk away unless EVERY chunk was a
    bare `self.field`. That test was written to keep `drops.any` — a `||`
    chain — from being reported as one enormous summand, and it worked, by
    declining to look at it at all. Measured before this round: of the SIX
    recipe-bearing predicates, exactly ONE reached the check. `drops.any` could
    grow a seventh disjunct and `unfinished_fragment_chains` a fourth term, and
    the gate would have reported OK about a counter nothing measured — which is
    the very sentence the paragraph above is written against.

    The operator was never the point. A predicate grows COVERAGE DEBT by
    growing a TERM, and `+`, `||` and `&&` are three spellings of that. So the
    terms are extracted from the result expression whatever joins them, and a
    term counts as covered when some recipe for that predicate MENTIONS it —
    `is_decisive`'s recipe rewrites `self.undecided == 0`, which is how it
    zeroes the term `self.undecided`, and a set difference over bare names
    would have called that uncovered.
    """
    out: list[tuple[str, str]] = []
    covered: dict[tuple[str, str], set[str]] = {}
    for _label, rel, anchor, old, _new in PREDICATES:
        covered.setdefault((rel, anchor), set()).add(old.strip())
    for (rel, anchor), recipes in covered.items():
        text = (REPO_ROOT / rel).read_text(encoding="utf-8")
        if anchor not in text:
            continue
        at, end = _function_span(text, anchor)
        body = text[text.index("{", at) + 1 : end - 1]
        for term in sorted(predicate_terms(body)):
            if not any(term in recipe for recipe in recipes):
                out.append((anchor, term))
    return out


# Round 2012 (item 253) — THE TERM EXTRACTOR'S OWN TEST.
#
# R1994's lesson, applied where it was earned: a gate is code, and a gate with
# no test is a claim. This one is worth more than most, because its failure
# mode is SILENCE — a shape it cannot read is a predicate it declines to check,
# and declining looks exactly like passing. That is precisely how item 253
# survived: `unswept_summands` reported OK for two years while reaching one
# predicate out of six.
#
# `(label, body, expected terms)`. The bodies are the four real shapes plus the
# two the old splitter could not read, spelled out here so the extractor can be
# asked about them without a tree to read.
TERM_CASES = (
    (
        "a plain sum",
        "self.a + self.b + self.c",
        {"self.a", "self.b", "self.c"},
    ),
    (
        "an || chain -- what the sum splitter walked away from",
        "self.frames > 0\n || self.stream_bytes > 0\n || self.flows > 0",
        {"self.frames", "self.stream_bytes", "self.flows"},
    ),
    (
        "an && chain, which nothing had ever asked about",
        "self.opened && self.closed",
        {"self.opened", "self.closed"},
    ),
    (
        "a let binding: the bound call is NOT a term, the reads through it are",
        "let s = self.fragments.stats();\n s.expired + s.evicted + self.open()",
        {"s.expired", "s.evicted", "self.open()"},
    ),
    (
        "a comparison, whose term is the side that can grow",
        "self.undecided == 0",
        {"self.undecided"},
    ),
    (
        "a whole-value equality reads no field and has no term",
        "*self == Self::default()",
        set(),
    ),
    (
        "a path is a namespace, not a receiver",
        "self.n + crate::limits::FLOOR",
        {"self.n"},
    ),
)


#: The variables that tell a child of `make` or a cargo that a jobserver is open, and on which
#: file descriptors. `subprocess.run` closes every descriptor above 2 in its child, so a child
#: handed these reads `--jobserver-auth=3,4` and finds nothing there: `sccache` then cannot
#: run `rustc -vV`, and the sweep reports an unmutated tree that is not green for a reason that
#: has nothing to do with the tree. The runner that sets them (a build host's `make`-style
#: slot pool) does not set them for a program that cannot use them.
JOBSERVER_ENV = ("MAKEFLAGS", "MFLAGS", "CARGO_MAKEFLAGS")

#: The variables that put a compiler cache in front of `rustc`. The sweep builds INCREMENTALLY on
#: purpose (round 3140, below), and `sccache` refuses an incremental build outright (`incremental
#: compilation is prohibited`), so on a host that wraps `rustc` the baseline cannot even run
#: `rustc -vV`. A cache pays where each crate is compiled once from a clean checkout; this sweep
#: recompiles one crate after a one-line edit a hundred times, which incremental state serves and a
#: cache cannot, so the sweep does without the wrapper rather than without the incremental state.
COMPILER_CACHE_ENV = ("RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER")


def without_jobserver(env: dict[str, str]) -> dict[str, str]:
    """`env` as a child that inherits no descriptors may be told it: no jobserver variables."""
    return {k: v for k, v in env.items() if k not in JOBSERVER_ENV}


def sweep_env(env: dict[str, str]) -> dict[str, str]:
    """The environment of one cargo run of the sweep: no jobserver it cannot reach, no compiler cache
    it cannot use. Everything else is the caller's."""
    return {k: v for k, v in without_jobserver(env).items() if k not in COMPILER_CACHE_ENV}


def selftest() -> int:
    """Drive [`predicate_terms`] over the shapes above, both directions.

    The second direction is the half that matters and it is asserted at the
    end: a term NOT named by any recipe must be reported. A checker that
    returned the empty list for everything would pass every case above.
    """
    failures: list[str] = []
    for label, body, expected in TERM_CASES:
        got = predicate_terms(body)
        if got != expected:
            failures.append(f"  {label}: expected {sorted(expected)}, got {sorted(got)}")

    # The gate's own claim, driven rather than trusted: a term no recipe
    # mentions is REPORTED, and one a recipe mentions is not.
    terms = predicate_terms("self.a + self.b")
    recipes = {"self.a"}
    unswept = sorted(t for t in terms if not any(t in r for r in recipes))
    if unswept != ["self.b"]:
        failures.append(f"  coverage test: expected ['self.b'], got {unswept}")
    if [t for t in predicate_terms("self.a") if not any(t in r for r in {"self.a == 0"})]:
        failures.append("  coverage test: a recipe rewriting a COMPARISON must cover its term")

    # The child's environment, both directions: the jobserver variables are gone and nothing else is.
    handed = {
        "MAKEFLAGS": " -j --jobserver-auth=3,4",
        "MFLAGS": "-j",
        "CARGO_MAKEFLAGS": "x",
        "RUSTC_WRAPPER": "sccache",
        "CARGO_BUILD_RUSTC_WRAPPER": "sccache",
        "PATH": "/bin",
    }
    cleaned = sweep_env(handed)
    if cleaned != {"PATH": "/bin"}:
        failures.append(f"  child environment: expected only PATH to remain, got {cleaned}")
    if sweep_env({"PATH": "/bin"}) != {"PATH": "/bin"}:
        failures.append("  child environment: an environment with neither must be unchanged")

    # R2268 (item 609) — AND THE LEFTOVER-BACKUP CLASSIFIER, every state.
    #
    # This half did not exist and neither did any test of it: the old
    # pre-flight read `backup.exists()` and its three states were never once
    # walked. The fixture below can BUILD each of them, which is the property
    # that matters -- a fixture that cannot reach a branch never exercises the
    # rule on it, and `stale-backup` is exactly such a branch (it needs a
    # backup that differs from HEAD, which no run of this tool produces).
    HEAD_, WORK_, OLD_ = b"head", b"mutant", b"older"
    cases = (
        # (backup, worktree, head) -> state, may proceed
        ("clean", None, HEAD_, HEAD_, True),
        ("debris", HEAD_, HEAD_, HEAD_, True),
        ("stale-debris", OLD_, HEAD_, HEAD_, True),
        ("mutant", HEAD_, WORK_, HEAD_, False),
        ("edited", WORK_, WORK_, HEAD_, True),
        ("stale-backup", OLD_, WORK_, HEAD_, False),
        # the oracle itself missing is not a pass
        ("unknown", HEAD_, HEAD_, None, False),
    )
    seen: set[str] = set()
    for want_state, backup, worktree, head, want_proceed in cases:
        got = preflight("x.rs", worktree, backup, head)
        seen.add(got.state)
        if got.state != want_state or got.proceed != want_proceed:
            failures.append(
                f"  leftover-backup {want_state}: expected "
                f"({want_state}, proceed={want_proceed}) and got "
                f"({got.state}, proceed={got.proceed})"
            )
        if want_state != "clean" and not got.message:
            failures.append(f"  leftover-backup {want_state}: no message to print")
    # The two REFUSALS must not read alike, and the one this item is about must
    # forbid the restore the other one prescribes. A classifier that split the
    # states and then said the same thing about both would have fixed nothing.
    mutant_msg = preflight("x.rs", WORK_, HEAD_, HEAD_).message or ""
    stale_msg = preflight("x.rs", WORK_, OLD_, HEAD_).message or ""
    if "Restore" not in mutant_msg:
        failures.append("  leftover-backup: the `mutant` state must prescribe a restore")
    if "NOT tell you to restore" not in stale_msg:
        failures.append(
            "  leftover-backup: the `stale-backup` state must REFUSE to "
            "prescribe a restore -- that is the whole of item 609"
        )
    # THE PARTITION CLAIM, measured rather than asserted. Over every assignment
    # of three distinct byte strings to (worktree, backup), the three
    # comparisons land on exactly five triples -- equality is transitive, so
    # the other three of the eight cannot occur -- and those five reach five
    # DIFFERENT states. That is what makes a fall-through case unnecessary, and
    # writing one anyway would be a guard with no path to being true, which is
    # the very defect this classifier replaced.
    triples: set[tuple[bool, bool, bool]] = set()
    reached: set[str] = set()
    for w in (HEAD_, WORK_, OLD_):
        for b in (HEAD_, WORK_, OLD_):
            triples.add((w == HEAD_, b == HEAD_, b == w))
            reached.add(preflight("x.rs", w, b, HEAD_).state)
    if len(triples) != 5 or len(reached) != 5:
        failures.append(
            f"  leftover-backup: the five branches must be a PARTITION of the "
            f"reachable comparisons -- got {len(triples)} triple(s) reaching "
            f"{len(reached)} state(s) {sorted(reached)}"
        )

    # R2268 (item 609, condition 4) — ONE SPELLING OF A BACKUP NAME, derived.
    #
    # What this file arrived with was TWO pre-flights reading two different
    # names: a `BACKUP` constant spelling `report.rs.pristine`, which nothing
    # had written since the sweep grew past one file, and the `backup_of` map
    # spelling `crates__wz-capture__src__report.rs.pristine`, which is what the
    # only backup-writing line produces. Two guards over two names means one of
    # them has no path to being true, and it was the dead one that carried the
    # better sentence. Deleting it is not enough on its own: nothing stopped a
    # second spelling from being introduced again.
    #
    # So the rule is derived from the module's own syntax rather than reviewed.
    # Every string literal here that names a backup file must be the ONE suffix
    # constant; a second literal ending in it is a second spelling, whoever
    # wrote it. `ast` is the right reader precisely because comments are not in
    # it -- the prose above says `.pristine` repeatedly and must not count,
    # while a literal in code must.
    import ast as _ast

    _src = Path(__file__).read_text()
    _tree = _ast.parse(_src)
    _docstrings = {
        id(n.body[0].value)
        for n in _ast.walk(_tree)
        if isinstance(
            n, (_ast.Module, _ast.FunctionDef, _ast.AsyncFunctionDef, _ast.ClassDef)
        )
        and n.body
        and isinstance(n.body[0], _ast.Expr)
        and isinstance(n.body[0].value, _ast.Constant)
        and isinstance(n.body[0].value.value, str)
    }
    _spellings = sorted(
        {
            n.value
            for n in _ast.walk(_tree)
            if isinstance(n, _ast.Constant)
            and isinstance(n.value, str)
            and n.value.endswith(BACKUP_SUFFIX)
            and id(n) not in _docstrings
        }
    )
    if _spellings != [BACKUP_SUFFIX]:
        failures.append(
            f"  backup naming: a backup file name must be spelled ONCE, by "
            f"`backup_name`, and this module holds the literal(s) {_spellings}. "
            f"Two spellings is how item 609's dead guard came to exist -- one "
            f"of them necessarily never fires"
        )
    # ...and the ENCODING itself, counted the same way. Deliberately not a text
    # count: spelling the call out as a string would make this check its own
    # second occurrence, which is how a self-referential rule reports a defect
    # that is only itself. Measured -- the text form said 2 and named nothing.
    _encoders = [
        n
        for n in _ast.walk(_tree)
        if isinstance(n, _ast.Call)
        and isinstance(n.func, _ast.Attribute)
        and n.func.attr == "replace"
        and len(n.args) == 2
        and all(isinstance(a, _ast.Constant) for a in n.args)
        and [a.value for a in n.args] == ["/", "_" * 2]
    ]
    if len(_encoders) != 1:
        failures.append(
            f"  backup naming: the path-to-name encoding must live in "
            f"`backup_name` alone and this module performs it "
            f"{len(_encoders)} time(s); a second copy is a second spelling "
            f"that can drift from it"
        )

    # R2268 (item 609, condition 6) — THE ORPHAN SWEEP, both directions.
    #
    # A name this run accounts for must NOT be called an orphan, and a name it
    # does not account for MUST be. Only the second direction is the bug; only
    # the first stops the fix from being "call everything an orphan".
    ours = {backup_name("crates/wz-capture/src/report.rs")}
    stray = backup_name("crates/wz-capture/src/gone.rs")
    if orphans(ours, ours):
        failures.append("  orphan sweep: a name this run holds is not an orphan")
    if orphans(ours | {stray}, ours) != [stray]:
        failures.append(
            "  orphan sweep: a backup for a file no longer in PREDICATES must "
            "be REFUSED, not silently skipped -- that is the whole of "
            "condition 6"
        )
    if not orphans(ours, set()):
        failures.append("  orphan sweep: an empty expected set makes everything stray")
    orphan_msg = orphan_verdict(stray).message or ""
    seen.add(orphan_verdict(stray).state)
    if orphan_verdict(stray).proceed:
        failures.append("  orphan sweep: an unaccounted-for backup must not proceed")
    if "GUESS ONLY" not in orphan_msg or "crates/wz-capture/src/gone.rs" not in orphan_msg:
        failures.append(
            "  orphan sweep: the decoded path must be printed AND marked a "
            "guess -- item 609 refuted deciding by it"
        )
    # THE REASON it is only a guess, measured here rather than asserted in
    # prose: the encoding is not injective, so a decoded name can name a file
    # the bytes never came from. If this ever starts holding, the refusal above
    # is over-cautious and should be revisited -- which is why it is a test and
    # not a comment.
    if backup_name("crates__wz-capture/src/report.rs") != backup_name(
        "crates/wz-capture/src/report.rs"
    ):
        failures.append(
            "  orphan sweep: `backup_name` was believed to COLLIDE, and this "
            "measurement says it no longer does -- the guess-only wording "
            "rests on that"
        )

    # Every state this classifier can return has to be reached by the fixture,
    # or the ones it does not reach are untested while reporting green.
    #
    # ⛔ The state list is DERIVED from this module's own source, not typed out
    # here. A hand-written list is the R2185 defect exactly: the gate would be
    # comparing a table it wrote against a literal it also wrote, so adding a
    # seventh state and forgetting to test it would stay green forever. Reading
    # the constructions means a new state arrives UNREACHED, which is red.
    declared = set(
        re.findall(r"Preflight\(\s*\n?\s*\"([a-z-]+)\"", Path(__file__).read_text())
    )
    if len(declared) < len(seen):
        failures.append(
            f"  leftover-backup: the state list must be derived from the "
            f"`Preflight(...)` constructions and found only {sorted(declared)}, "
            f"which is fewer than the fixture reaches"
        )
    unreached = declared - seen
    if unreached:
        failures.append(
            f"  leftover-backup: {sorted(unreached)} is a state the fixture "
            f"never builds, so nothing tests it"
        )

    # The type-narrowing step, both directions. Narrowing that dropped too much
    # would let a predicate no recipe mutates walk past as "owned by something
    # else"; narrowing that dropped too little reports a type that never had the
    # method, which is the `String` this was written for.
    narrowing = (
        (
            "an accessor two crates spell alike keeps only the type that owns the predicate",
            {"DissectionHealth", "String"},
            {"DissectionHealth"},
            {"DissectionHealth"},
        ),
        (
            "two owners are both kept",
            {"ExchangeGaps", "ThroughputGaps"},
            {"ExchangeGaps", "ThroughputGaps"},
            {"ExchangeGaps", "ThroughputGaps"},
        ),
        (
            "no known owner drops nothing, so an unplaced predicate is still asked",
            {"A", "B"},
            set(),
            {"A", "B"},
        ),
        (
            "an owner outside the candidates drops nothing",
            {"A", "B"},
            {"C"},
            {"A", "B"},
        ),
    )
    for label, candidates, owners, expected in narrowing:
        got = narrow_candidates(candidates, owners)
        if got != expected:
            failures.append(
                f"  narrowing, {label}: expected {sorted(expected)}, got {sorted(got)}"
            )
    for header, ty in (
        ("impl Plain {", "Plain"),
        ("impl<'a> Lifetimed<'a> {", "Lifetimed"),
        ("impl Display for Shown {", "Shown"),
        ("impl<T: Copy> Marker<T> for Generic<T> {", "Generic"),
    ):
        if IMPL_FOR.findall(header) != [ty]:
            failures.append(
                f"  impl header `{header}`: expected [{ty!r}], got {IMPL_FOR.findall(header)}"
            )

    # Open-debt item 725 -- a signal is an exit path, driven in a child process
    # because the process under test has to die of it. The unguarded arm is the
    # control: it must leave the mutant behind, or this probe cannot see the
    # damage the guarded arms claim to prevent.
    import tempfile

    interrupt_arms = (
        ("SIGTERM", "guarded", "pristine\n"),
        ("SIGHUP", "guarded", "pristine\n"),
        ("SIGTERM", "bare", "mutant\n"),
    )
    with tempfile.TemporaryDirectory() as scratch:
        for signame, mode, left in interrupt_arms:
            probe = Path(scratch) / f"{signame}-{mode}.rs"
            probe.write_text("pristine\n", encoding="utf-8")
            child = subprocess.run(
                [sys.executable, __file__, "--interrupt-probe", str(probe), signame, mode],
                capture_output=True,
                text=True,
                timeout=60,
            )
            want_rc = -getattr(signal, signame)
            got = probe.read_text(encoding="utf-8")
            if child.returncode != want_rc or got != left:
                failures.append(
                    f"  interrupt, {signame} {mode}: expected rc {want_rc} leaving "
                    f"{left!r}, got rc {child.returncode} leaving {got!r}"
                    f"\n{child.stderr[-800:]}"
                )

    # The prior killer: the table's shape, cargo's rerun words, what can be asked alone, and the
    # evidence line read back into the row it came from.
    table = {
        ("GapsForced", "sever"): ("-p wz-replay --test live", "live::a_gap"),
        ("p/q", "predicate"): ("-p a --lib", "t"),
    }
    if read_killers("# prose\n\n" + format_killers(table)) != table:
        failures.append("  killers: the table does not survive its own round trip")
    for bad in ("a\tb\tc\n", "a\tb\t\td\n", "a\tb\tc\td\na\tb\te\tf\n"):
        try:
            read_killers(bad)
            failures.append(f"  killers: accepted {bad!r}")
        except ValueError:
            pass
    cargo_out = "test x ... FAILED\nerror: test failed, to rerun pass `-p wz-capture --lib`\n"
    if rerun_of(cargo_out) != "-p wz-capture --lib" or rerun_of("ok") is not None:
        failures.append("  killers: rerun words not read from cargo's failure line")
    if rerun_of(cargo_out + cargo_out.replace("--lib", "--test live")) is not None:
        failures.append("  killers: two failing binaries read as one killer")
    for rerun, want in (
        ("-p wz-capture --lib", ("wz-capture", ["--lib"])),
        ("-p wz-replay --test live", ("wz-replay", ["--test", "live"])),
        ("-p wz-capture --doc", None),
        ("--lib", None),
        ("-p a -p b --lib", None),
        ("-p a", None),
    ):
        if replay_args(rerun) != want:
            failures.append(f"  killers: {rerun!r} read as {replay_args(rerun)}, expected {want}")
    every = ["wz-analyze", "wz-capture", "wz-replay"]
    for prior, start, want in (
        (("-p wz-capture --lib", "t"), ["wz-capture"], (["wz-capture"], ["--lib", "--", "--exact", "t"])),
        (
            ("-p wz-replay --test live", "t"),
            ["wz-capture"],
            (every, ["--test", "live", "--", "--exact", "t"]),
        ),
        (("-p elsewhere --lib", "t"), ["wz-capture"], None),
        (("-p wz-capture --doc", "t"), ["wz-capture"], None),
        (None, ["wz-capture"], None),
    ):
        if first_ask(prior, start, every) != want:
            failures.append(f"  killers: {prior} from {start} asked as {first_ask(prior, start, every)}")
    killed = (
        "failures:\n    report::tests::b\n    report::tests::a\n\n"
        "error: test failed, to rerun pass `-p wz-capture --lib`"
    )
    found = ("-p wz-capture --lib", "report::tests::a")
    for prior, alone, says in (
        (found, True, ", the prior killer, asked alone"),
        (None, False, ", no prior killer"),
        (found, False, ", the prior killer, found by the suite"),
        (("-p wz-capture --lib", "report::tests::z"), False, ", not the prior killer `report::tests::z`"),
    ):
        line = kill_line(
            "drops.any/frames", "predicate", killed, ["wz-capture"], prior, alone, " [build 1.0s, run 2.0s]"
        )
        if says not in line or killers_from(["2026-12-01T20:53:06.8266651Z " + line, line]) != {
            ("drops.any/frames", "predicate"): found
        }:
            failures.append(f"  killers: the evidence line {line!r} does not name its killer")
    if killers_from([kill_line("X", "sever", "failures:\n    t\n\n", ["a"], None, False, "")]):
        failures.append("  killers: a kill with no rerun words recorded a killer")

    # A suite that is not green is named in cargo's words, not by the output's tail: cargo prints
    # the cached warnings of every crate it built after the test report, and a red baseline was
    # once reported as 4000 characters of a vendored crate's lints with no test named.
    lints = "warning: hidden lifetime\n  --> third-party/x.rs:1:1\n\n" * 200
    red_run = (
        "running 2 tests\ntest a::kept ... ok\ntest a::broke ... FAILED\n\nfailures:\n\n"
        "---- a::broke stdout ----\n\nthread 'a::broke' panicked at src/a.rs:9:5:\nthe pin moved\n\n"
        "failures:\n    a::broke\n\ntest result: FAILED. 1 passed; 1 failed\n\n"
        + lints
        + "error: test failed, to rerun pass `-p wz-capture --lib`\n"
    )
    told = why_not_green("red", red_run)
    for want in ("failing test(s): a::broke", "the pin moved", "to rerun pass `-p wz-capture --lib`"):
        if want not in told:
            failures.append(f"  account of a red suite: {want!r} not in {told[:300]!r}")
    if "hidden lifetime" in told:
        failures.append("  account of a red suite: carries the lints cargo printed after it")
    broken_build = lints + "error[E0308]: mismatched types\n --> src/a.rs:3:9\n  |\n3 | x\n\n" + lints
    told = why_not_green("uncompilable", broken_build, 1500)
    if not told.startswith("error[E0308]: mismatched types") or "hidden lifetime" in told:
        failures.append(f"  account of a failed build: {told[:300]!r}")
    if why_not_green("hung", "no result within 9s") != "no result within 9s":
        failures.append("  account of a hung suite: not its own words")
    if why_not_green("unrun", "x" * 50 + "the end", 10) != "xxxthe end":
        failures.append("  account with no error named: not the output's tail")
    told = why_not_green("red", red_run.replace("the pin moved", "y" * 5000), 200)
    if not told.startswith("failing test(s): a::broke") or not told.endswith("more characters of cargo's account]"):
        failures.append(f"  account past its room: the names are not kept first ({told[:80]!r})")

    if failures:
        print("verdict-leg mutation selftest: FAIL", file=sys.stderr)
        for f in failures:
            print(f, file=sys.stderr)
        return 1
    print(
        f"verdict-leg mutation selftest: OK — {len(TERM_CASES)} predicate "
        "shape(s) read, including the two the sum splitter could not; and "
        f"{len(declared)} leftover-backup state(s) derived from this file's "
        "own `Preflight` constructions, each built by the fixture, with "
        "`mutant` prescribing a restore, `stale-backup` refusing one, and "
        "`orphan` reached from the directory rather than from `PREDICATES`; "
        f"and {len(_spellings)} backup-name spelling(s) in "
        f"{len(_encoders)} encoder(s), so no guard can read a name nothing writes; "
        f"and {len(narrowing)} accessor-type narrowing case(s); and "
        f"{len(interrupt_arms)} signal arm(s), the unguarded one leaving its mutant; "
        "and the prior-killer table read, written and asked; and a suite that is not green "
        "named in cargo's words, its lints left out"
    )
    return 0


def _function_span(text: str, anchor: str) -> tuple[int, int]:
    """Byte range of the function body opened by `anchor`."""
    at = text.index(anchor)
    depth, j = 0, text.index("{", at)
    while j < len(text):
        if text[j] == "{":
            depth += 1
        elif text[j] == "}":
            depth -= 1
            if depth == 0:
                break
        j += 1
    return at, j + 1


def apply_predicate(text: str, anchor: str, old: str, new: str) -> str | None:
    """`text` with `old` -> `new` inside `anchor`'s function, or None if the
    recipe no longer describes the code."""
    if anchor not in text:
        return None
    if anchor == old:
        # The whole-function form: the anchor IS what gets replaced.
        return text.replace(old, new, 1) if text.count(old) == 1 else None
    start, end = _function_span(text, anchor)
    body = text[start:end]
    if body.count(old) != 1:
        return None
    return text[:start] + body.replace(old, new, 1) + text[end:]


# Name, mutation, what a survivor means, whether EVERY leg must be reachable.
#
# The third field is the sentence the failure prints, because "SURVIVED" means a
# different defect per operator and one generic message sends the reader to the
# wrong fix. The fourth separates two very different kinds of unreachability: a
# leg `sever` or `widen` cannot reach is a hole in this TOOL and fails the run,
# while a guard with no threshold in it is simply not a question `boundary` can
# ask -- reported by name, never silently skipped.
OPERATORS = (
    (
        "sever",
        sever,
        "every test passed with this leg SEVERED, so nothing in the suite "
        "depends on it being raised",
        True,
    ),
    (
        "widen",
        widen,
        "every test passed with this leg's guard WIDENED to always fire, so "
        "no test holds it quiet over a capture that is fine",
        True,
    ),
    (
        "boundary",
        boundary,
        "every test passed with this leg's threshold moved ONE step, so no "
        "fixture trips it with the smallest possible evidence -- a reader that "
        "stopped reporting the single-instance case would go unnoticed",
        False,
    ),
)

# How long one mutant's suite may take before this calls it hung. Generous --
# the point is to notice a mutant that never returns, not to police speed.
RUN_TIMEOUT_S = 900


def crate_of(rel_path: str) -> str | None:
    """The cargo package name owning `rel_path`, read from its own Cargo.toml."""
    at = (REPO_ROOT / rel_path).parent
    while at != REPO_ROOT and at != at.parent:
        manifest = at / "Cargo.toml"
        if manifest.is_file():
            hit = re.search(
                r"(?ms)^\[package\].*?^name\s*=\s*\"([^\"]+)\"",
                manifest.read_text(encoding="utf-8"),
            )
            if hit:
                return hit.group(1)
        at = at.parent
    return None


# Wall clock spent in cargo, by phase. Round 3140 -- the hosted job ran into
# its 30-minute timeout with the sweep two thirds of the way through, and the
# only number anyone had was the per-mutant gap in the log. A mutant is a
# BUILD (one source edit, recompile, relink) followed by a RUN of the test
# binaries; they scale with different things (crate size against suite size),
# so the sweep keeps them apart and prints both rather than leaving the next
# slowdown to be argued from timestamps.
SPENT = {"build": 0.0, "run": 0.0, "suites": 0}
LAST = {"build": 0.0, "run": 0.0}


def timing_note() -> str:
    """` [build 12.3s, run 2.1s]` for the suite that just ran."""
    return f" [build {LAST['build']:.1f}s, run {LAST['run']:.1f}s]"


def run_suite(packages: list[str], selection: list[str] | None = None) -> tuple[str, str]:
    """`(verdict, output)` where verdict is `green` / `red` / `uncompilable`.

    `selection` narrows the RUN to those cargo arguments (one prior killer); the build is of
    every target of `packages` either way, so a mutant that does not build is told the same.

    The three are told apart deliberately. `cargo test` exits non-zero for a
    failing test and for a source that does not build, and reading the second as
    the first would let this gate pass a leg on the strength of a syntax error.

    Built first and run second (`--no-run`, then the run), so a source that does
    not build is told apart from a test that fails by WHICH CALL stopped, not by
    reading cargo's prose, and so each phase has a clock of its own.
    """
    env = sweep_env(dict(os.environ))
    env["CARGO_TARGET_DIR"] = str(TARGET_DIR)
    # Round 3140 -- INCREMENTAL, on purpose and against the workflow's
    # `CARGO_INCREMENTAL=0`. That setting is right for a job that compiles each
    # crate once from a fresh checkout and wrong for this one, which recompiles
    # the SAME 120k-line crate a hundred times after a one-line edit: the
    # incremental state is written once by the baseline and reused by every
    # mutant. The mutated file is restored byte for byte, so the state a
    # restored tree leaves is the state of the pristine one.
    env["CARGO_INCREMENTAL"] = "1"
    # And no debug info: nothing here reads a backtrace, and emitting DWARF for
    # a 120k-line crate is a large share of every rebuild and relink.
    env["CARGO_PROFILE_DEV_DEBUG"] = "0"
    pkgs: list[str] = []
    for p in packages:
        pkgs += ["-p", p]
    LAST["build"] = LAST["run"] = 0.0
    SPENT["suites"] += 1

    def cargo(extra: list[str], phase: str) -> subprocess.CompletedProcess | None:
        started = time.monotonic()
        try:
            return subprocess.run(
                ["cargo", "test", *pkgs, *extra],
                cwd=REPO_ROOT / "crates",
                env=env,
                capture_output=True,
                text=True,
                timeout=RUN_TIMEOUT_S,
            )
        except subprocess.TimeoutExpired:
            return None
        finally:
            spent = time.monotonic() - started
            LAST[phase] = spent
            SPENT[phase] += spent

    built = cargo(["--no-run"], "build")
    if built is None:
        return "hung", f"no result within {RUN_TIMEOUT_S}s"
    built_out = built.stdout + built.stderr
    if built.returncode != 0:
        # Nothing ran, so there is no test report to wait for: a build that
        # failed is a mutant that does not compile, and one that failed without
        # saying so is a harness that could not start.
        if "could not compile" in built_out or "error: linking with" in built_out:
            return "uncompilable", built_out
        return "unrun", built_out
    done = cargo(selection or [], "run")
    if done is None:
        return "hung", f"no result within {RUN_TIMEOUT_S}s"
    out = done.stdout + done.stderr
    # THE DISCRIMINATOR, and the first version of it was wrong in a way worth
    # recording: it read any line opening `error: ` as a build failure, and
    # `cargo test` prints `error: test failed, to rerun pass ...` for a FAILING
    # TEST. Every one of the twenty-three mutants was therefore reported
    # uncompilable. The gate failed closed, which is the right direction to be
    # wrong in, and it still measured nothing.
    #
    # `could not compile` is cargo's own words for a crate that did not build,
    # and it is printed for nothing else. Linking is separate and is not a
    # compile, so it is named separately rather than assumed to be covered.
    if "could not compile" in out or "error: linking with" in out:
        return "uncompilable", out
    if done.returncode == 0:
        return "green", out
    # A non-zero exit with no test report at all is neither a red test nor a
    # build failure -- a harness that could not start, a panic in a build
    # script. Reading it as `red` would credit the leg with a kill it did not
    # earn, which is the false pass this whole tool exists to refuse.
    if "test result:" not in out:
        return "unrun", out
    return "red", out


def read_killers(text: str) -> dict[tuple[str, str], Killer]:
    """`mutant<TAB>operator<TAB>rerun arguments<TAB>test` per line; `#` and blank lines are prose."""
    table: dict[tuple[str, str], Killer] = {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) != 4 or not all(field.strip() for field in fields):
            raise ValueError(f"killers line {number} is not mutant<TAB>operator<TAB>rerun<TAB>test")
        key = (fields[0], fields[1])
        if key in table:
            raise ValueError(f"killers line {number} repeats {key}")
        table[key] = (fields[2], fields[3])
    return table


def format_killers(table: dict[tuple[str, str], Killer]) -> str:
    return "".join(
        f"{mutant}\t{op}\t{rerun}\t{test}\n" for (mutant, op), (rerun, test) in sorted(table.items())
    )


def rerun_of(output: str) -> str | None:
    """The one failing binary's rerun arguments; None when cargo names none or several."""
    found = RERUN.findall(output)
    return found[0] if len(found) == 1 else None


def replay_args(rerun: str) -> tuple[str, list[str]] | None:
    """The package and the target selection of a rerun hint, or None for one this cannot select
    (a doc test, whose names are not single words, or arguments it does not know)."""
    words = rerun.split()
    package: str | None = None
    selection: list[str] = []
    at = 0
    while at < len(words):
        word = words[at]
        if word == "-p" and at + 1 < len(words) and package is None:
            package = words[at + 1]
            at += 2
        elif word in ("--lib", "--bins", "--tests"):
            selection.append(word)
            at += 1
        elif word in ("--bin", "--test") and at + 1 < len(words):
            selection += [word, words[at + 1]]
            at += 2
        else:
            return None
    return (package, selection) if package and selection else None


# A failing test's own report, as libtest prints it before the list of names: its header and what
# the test wrote, up to the next report or the list.
FAILURE_REPORT = re.compile(r"(?ms)^---- (?P<name>\S+) stdout ----\n.*?(?=^---- |^failures:$|\Z)")
# One of rustc's or cargo's errors, through the blank line that ends it.
ERROR_REPORT = re.compile(r"(?ms)^error(?:\[E\d+\])?: .*?(?=\n\n|\Z)")


def why_not_green(verdict: str, output: str, room: int = 4000) -> str:
    """What cargo said about a suite that did not pass, at most `room` characters, the names first.

    Not the output's tail: cargo replays every cached warning of every crate it builds on each call,
    after the test report, so a tail of a red run is lints of crates the sweep never mutated, and
    the failing test it should have named is attributed to nothing. A red names its failing tests,
    cargo's rerun words and each test's report; a build that failed names its errors; anything else,
    or a run in which none of those is found, keeps the tail."""
    if verdict == "red":
        names = failing_tests(output)
        parts = [f"failing test(s): {', '.join(names) if names else 'none listed under failures:'}"]
        parts += [f"cargo: to rerun pass `{args}`" for args in RERUN.findall(output)]
        parts += [report.group(0).rstrip() for report in FAILURE_REPORT.finditer(output)]
        if not names and len(parts) == 1:
            parts.append(output[-room:])
    elif verdict in ("uncompilable", "unrun"):
        parts = [report.group(0).rstrip() for report in ERROR_REPORT.finditer(output)] or [output[-room:]]
    else:
        parts = [output[-room:]]
    text = "\n".join(parts)
    if len(text) <= room:
        return text
    return text[:room] + f"\n[{len(text) - room} more characters of cargo's account]"


def first_ask(
    prior: Killer | None, start: list[str], packages: list[str]
) -> tuple[list[str], list[str]] | None:
    """The packages to build and the arguments that run `prior` alone, or None to ask the suite.

    Built over a set the suite asks anyway (`start`, or every package), never the killer's package
    alone: a different set of packages resolves features differently, and the mutant would be built
    a second time for the suite that may follow."""
    parsed = replay_args(prior[0]) if prior else None
    if prior is None or parsed is None:
        return None
    package, selection = parsed
    pkgs = start if package in start else packages if package in packages else None
    if pkgs is None:
        return None
    return pkgs, [*selection, "--", "--exact", prior[1]]


def ask_prior(prior: Killer | None, start: list[str], packages: list[str]) -> tuple[list[str], str] | None:
    """`(packages, output)` when the prior killer, asked alone, fails; None otherwise.

    Anything but a red -- the test passed alone, no longer exists, or its target did not build or
    start -- proves nothing about the mutant, and the caller asks the suite as if no killer were
    known. So a mutant that survives has always run the whole suite."""
    first = first_ask(prior, start, packages)
    if first is None:
        return None
    pkgs, selection = first
    verdict, output = run_suite(pkgs, selection)
    return (pkgs, output) if verdict == "red" else None


def kill_line(
    mutant: str,
    op: str,
    output: str,
    ran: list[str],
    prior: Killer | None,
    alone: bool,
    note: str,
) -> str:
    """The evidence line of a kill. It names the killer (the first failing test, and cargo's words
    for its binary), which `--killers-from` reads back into the table, and whether it was the
    prior one."""
    names = failing_tests(output)
    rerun = rerun_of(output)
    killer = (rerun, names[0]) if rerun and names else None
    line = (
        f"  {mutant} [{op}]: killed by {len(names)} test(s) in {' '.join(ran)}"
        + (f" (e.g. {names[0]})" if names else "")
    )
    if killer is None:
        line += " — no one failing test binary named, so no killer recorded"
    else:
        line += f" — killer `{killer[1]}` via `{killer[0]}`"
        if alone:
            line += ", the prior killer, asked alone"
        elif prior is None:
            line += ", no prior killer"
        elif prior == killer:
            line += ", the prior killer, found by the suite"
        else:
            line += f", not the prior killer `{prior[1]}`"
    return line + note


def killers_from(lines: typing.Iterable[str]) -> dict[tuple[str, str], Killer]:
    """The killers that kill lines name, the last line of a mutant winning."""
    table: dict[tuple[str, str], Killer] = {}
    for line in lines:
        found = KILL_LINE.search(line)
        if found:
            table[(found["mutant"], found["op"])] = (found["rerun"], found["test"])
    return table


def write_killers(logs: list[str]) -> int:
    """Fold the kill lines of `logs` into the table; a mutant the logs do not name keeps its row."""
    fresh = killers_from(
        line for log in logs for line in Path(log).read_text(encoding="utf-8", errors="replace").splitlines()
    )
    if not fresh:
        print("verdict-leg mutation: the logs hold no kill line naming its killer", file=sys.stderr)
        return 1
    text = KILLERS.read_text(encoding="utf-8") if KILLERS.is_file() else ""
    table = {**read_killers(text), **fresh}
    header = [line for line in text.splitlines(keepends=True) if line.startswith("#")]
    KILLERS.write_text("".join(header) + format_killers(table), encoding="utf-8")
    print(f"verdict-leg mutation: {KILLERS.name}: {len(fresh)} of {len(table)} killer(s) from the logs")
    return 0


def failing_tests(output: str) -> list[str]:
    """The test names cargo listed under `failures:`, for the evidence line."""
    names: list[str] = []
    for block in re.findall(r"(?ms)^failures:\n(.*?)(?:\n\n|\Z)", output):
        for line in block.splitlines():
            line = line.strip()
            if line and not line.endswith(":") and " " not in line:
                names.append(line)
    return sorted(set(names))


def main() -> int:
    # `--only X` narrows the sweep to one leg. It exists for the probe that
    # keeps this gate honest -- weaken the single test that kills one mutant and
    # re-ask about THAT leg -- and re-running forty-six mutants to learn about
    # one is how a probe stops being run at all. It says PROBE in the headline
    # and in the OK line, because a partial population reporting a plain OK is
    # the population-of-zero green wearing this tool's own words.
    only: str | None = None
    argv = sys.argv[1:]
    while argv:
        arg = argv.pop(0)
        if arg == "--only" and argv:
            only = argv.pop(0)
        elif arg == "--selftest":
            # Round 2012 (item 253) — the term extractor asked about fixtures
            # rather than about the tree. Cheap, needs no build, and it is what
            # would have caught this gate reaching one predicate out of six.
            return selftest()
        elif arg == "--killers-from" and argv:
            # Not a sweep: folds a run's kill lines into the committed table.
            return write_killers(argv)
        elif arg == "--interrupt-probe" and len(argv) == 3:
            # The selftest's child (`interrupt_probe`); not an operator mode.
            path, signame, mode = argv
            return interrupt_probe(Path(path), signame, mode == "guarded")
        else:
            print(
                f"usage: {Path(sys.argv[0]).name} [--only VARIANT] [--selftest] "
                "[--killers-from LOG...]",
                file=sys.stderr,
            )
            return 2

    source_path = REPO_ROOT / SOURCE
    if not source_path.is_file():
        print(
            f"verdict-leg mutation: FAIL — {SOURCE} is not there, so there are "
            "no legs to sever and this must not report OK.",
            file=sys.stderr,
        )
        return 1

    pristine = source_path.read_text(encoding="utf-8")

    lint = verdict_reason_lint
    declared, _wire = lint.declared(pristine)
    pushes = PUSH.findall(pristine)
    raised = sorted({variant for _indent, variant in pushes})
    if not declared:
        print(
            "verdict-leg mutation: FAIL — the enum declaration did not parse. "
            "The population is read from it and a sweep with no population "
            "measures nothing.",
            file=sys.stderr,
        )
        return 1
    missing = sorted(set(declared) - set(raised))
    if missing:
        # A variant nothing raises is a leg no capture can reach: severing it
        # would change nothing, and reporting that as "not load-bearing" would
        # name the wrong defect.
        print("verdict-leg mutation: FAIL", file=sys.stderr)
        for v in missing:
            print(
                f"  `VerdictReason::{v}` is declared and `reasons()` never "
                "pushes it — no capture can raise this leg at all",
                file=sys.stderr,
            )
        return 1

    # Every leg must be reachable by BOTH operators before any of them runs.
    # Discovering half way through that a guard cannot be widened would leave
    # the run reporting on a population it never states.
    guarded = {m.group("variant") for m in GUARD.finditer(pristine)}
    unguarded = sorted(set(raised) - guarded)
    if unguarded:
        print("verdict-leg mutation: FAIL", file=sys.stderr)
        for v in unguarded:
            print(
                f"  `VerdictReason::{v}` is raised, but its guard is not a "
                "single-line `if COND {` directly above the push, so the "
                "`widen` operator cannot reach it",
                file=sys.stderr,
            )
        print(
            "\nThis is a failure of the SWEEP. Half a question asked in "
            "silence is the\npopulation-of-zero green this gate exists to "
            "refuse: either give the leg a\nsingle-line guard, or teach this "
            "tool the shape it now has.",
            file=sys.stderr,
        )
        return 1

    # Which packages to run. DERIVED from where the bindings actually are, so a
    # binding that moves to a new crate brings that crate into the sweep without
    # anyone editing a list here.
    bound, _tests, _files = lint.test_bindings(REPO_ROOT)
    crates_for: dict[str, list[str]] = {}
    for variant, sites in bound.items():
        crates_for[variant] = sorted(
            {crate for site in sites if (crate := crate_of(site.split("::", 1)[0]))}
        )
    packages = sorted({c for cs in crates_for.values() for c in cs})
    if not packages:
        print(
            "verdict-leg mutation: FAIL — no crate owns any binding, so the "
            "sweep would run no tests at all.",
            file=sys.stderr,
        )
        return 1

    # Every predicate an unreachable guard leans on must be one the recipes
    # mutate. Checked BEFORE anything runs, like every other population claim
    # in this file.
    # And a declaration cannot outrun the recipe it claims. Every pair in
    # COVERED_CALLS must name a predicate some recipe actually mutates,
    # otherwise the declaration silences the check while nothing is swept --
    # the same failure the register's stale check exists to stop, on the other
    # side of the same list.
    declared = recipe_types()
    orphan_pairs = sorted(COVERED_TYPES - declared)
    if orphan_pairs:
        print("verdict-leg mutation: FAIL", file=sys.stderr)
        for ty, pred in orphan_pairs:
            print(
                f"  COVERED_TYPES declares `{ty}::{pred}` covered, and no "
                "recipe mutates it",
                file=sys.stderr,
            )
        return 1

    # R311y862 — and a recipe LIST cannot outrun the accessor it describes,
    # which is the same failure one level in: the pairs above are declared by
    # hand and so are the fields, and a summing predicate that grows a term
    # nobody zeroes is a counter this sweep silently stops asking about.
    unswept = unswept_summands()
    if unswept:
        print("verdict-leg mutation: FAIL", file=sys.stderr)
        for anchor, term in unswept:
            print(
                f"  `{anchor.strip()}` reads `{term}`, and no recipe zeroes it "
                "-- the sweep would report OK while that counter is measured "
                "by nothing",
                file=sys.stderr,
            )
        print(
            "\nAdd it to that predicate's recipe loop in PREDICATES. A term "
            "added to a\nverdict predicate is a new way for the capture to be "
            "short, and the question\nthis gate asks is whether anything "
            "notices. Round 2012 (item 253) — `reads`\nand not `sums`: the "
            "check no longer walks away from a predicate whose terms\nare "
            "joined by `||` or `&&` rather than by `+`.",
            file=sys.stderr,
        )
        return 1

    uncovered = uncovered_calls(pristine)
    if uncovered:
        print("verdict-leg mutation: FAIL", file=sys.stderr)
        for variant, accessor, ty, predicate in uncovered:
            print(
                f"  `VerdictReason::{variant}` guards on "
                f"`{accessor}().{predicate}()`, which reaches `{ty}` -- a "
                "threshold this sweep does not mutate and is not in "
                "COVERED_TYPES",
                file=sys.stderr,
            )
        print(
            "\nThe threshold this guard depends on lives inside that "
            "predicate, one level\ndown. Add a recipe for it to PREDICATES "
            "and declare the (type, predicate) pair\nin COVERED_TYPES. "
            "Silence here reads as coverage.",
            file=sys.stderr,
        )
        return 1

    if only is not None:
        if only not in raised:
            print(
                f"verdict-leg mutation: FAIL — `--only {only}` names no leg "
                f"`reasons()` raises. The population is {', '.join(raised)}.",
                file=sys.stderr,
            )
            return 1
        raised = [only]

    # R4245 -- SHARDED (hosted runs 41732702195 to 41884918361). The one job read 26 to 28
    # minutes when it finished and was cancelled at its 30-minute limit in the others: each
    # mutant is a build and a run of the leg's crates (3.4 s and 12.8 s in wz-capture), and
    # the population only grows. Hosted CI runs `WZ_MUTANTS_SHARDS` jobs, each asking the legs
    # and the predicate thresholds whose position is congruent to its `WZ_MUTANTS_SHARD`.
    # Every check of the POPULATION above runs in every shard, since each is cheap and each
    # is about the whole. Unset, one shard asks everything, which is what a local run wants.
    # The partition covers the population only if every shard runs, and this script cannot
    # see a missing one: `scripts/lib/shard_matrix_binding.py` holds the workflow's list to
    # the count. `--only` is a probe of one leg and is not sharded.
    shards_text = os.environ.get("WZ_MUTANTS_SHARDS", "1")
    shard_text = os.environ.get("WZ_MUTANTS_SHARD", "0")
    if not (shards_text.isdigit() and shard_text.isdigit()) or not (
        0 <= int(shard_text) < int(shards_text)
    ):
        print(
            f"verdict-leg mutation: FAIL — WZ_MUTANTS_SHARD={shard_text} of "
            f"WZ_MUTANTS_SHARDS={shards_text} is not a shard of a positive count",
            file=sys.stderr,
        )
        return 1
    shards, shard = int(shards_text), int(shard_text)
    if only is not None:
        shards, shard = 1, 0
    raised = [v for i, v in enumerate(raised) if i % shards == shard]
    predicates = [p for j, p in enumerate(PREDICATES) if j % shards == shard]
    part = f" (shard {shard} of {shards})" if shards > 1 else ""

    # Every file this run can touch, held together. R311y729 (N20) added the
    # predicate layer, which mutates three files outside `report.rs`, and a
    # restore that covered only the first would leave the others rewritten.
    touched = [SOURCE] + sorted({Path(rel) for _l, rel, *_r in PREDICATES})
    pristine_of = {
        rel: (REPO_ROOT / rel).read_text(encoding="utf-8") for rel in touched
    }
    backup_dir = BACKUP_DIR
    backup_of = {rel: backup_dir / backup_name(str(rel)) for rel in touched}
    # R2268 (item 609) — a leftover backup is CLASSIFIED, not assumed. See
    # `preflight`: the working tree, the backup and HEAD decide between debris
    # this may clear and a state only a person can settle.
    blocked = False
    # ...and the population is the DIRECTORY's, so a backup belonging to a file
    # this run no longer touches is REFUSED rather than never looked at. See
    # `orphans` for why it is refused by name instead of decoded.
    on_disk = (
        sorted(p.name for p in backup_dir.glob("*" + BACKUP_SUFFIX))
        if backup_dir.is_dir()
        else []
    )
    for name in orphans(on_disk, (bk.name for bk in backup_of.values())):
        verdict = orphan_verdict(name)
        print(
            f"verdict-leg mutation: FAIL [{verdict.state}] — {verdict.message}",
            file=sys.stderr,
        )
        blocked = True
    for rel, bk in sorted(backup_of.items()):
        verdict = preflight(
            str(rel),
            (REPO_ROOT / rel).read_bytes(),
            bk.read_bytes() if bk.exists() else None,
            committed_bytes(str(rel)) if bk.exists() else None,
        )
        if verdict.state == "clean":
            continue
        if verdict.proceed:
            print(f"  leftover backup [{verdict.state}]: {verdict.message}", flush=True)
            bk.unlink()
        else:
            print(
                f"verdict-leg mutation: FAIL [{verdict.state}] — {verdict.message}",
                file=sys.stderr,
            )
            blocked = True
    if blocked:
        return 1

    try:
        killers = read_killers(KILLERS.read_text(encoding="utf-8")) if KILLERS.is_file() else {}
    except ValueError as error:
        print(f"verdict-leg mutation: FAIL — {KILLERS.name}: {error}", file=sys.stderr)
        return 1
    by_prior = 0

    backup_dir.mkdir(parents=True, exist_ok=True)
    for rel, bk in backup_of.items():
        shutil.copy2(REPO_ROOT / rel, bk)
    survivors: list[tuple[str, str, str]] = []
    broken: list[tuple[str, str, str]] = []
    unasked: list[tuple[str, str]] = []
    registered: list[tuple[str, str]] = []
    evidence: dict[tuple[str, str], list[str]] = {}
    guard = InterruptGuard()
    guard.install()
    try:
        print(
            ("verdict-leg mutation PROBE: " if only else "verdict-leg mutation: ")
            + f"{len(raised)} leg(s) × {len(OPERATORS)} operator(s){part}, suite = "
            + " ".join(packages),
            flush=True,
        )
        verdict, output = run_suite(packages)
        if verdict != "green":
            print(
                "verdict-leg mutation: FAIL — the UNMUTATED tree is not green "
                f"({verdict}). Over a red tree every mutant is red and this "
                "sweep would report every leg load-bearing while measuring "
                "nothing.\n" + why_not_green(verdict, output),
                file=sys.stderr,
            )
            return 1
        # The baseline also PROVES the discriminator: a green here means the
        # unmutated suite was run and read as green, so a later `red` is this
        # tool telling two states apart rather than always saying one of them.
        if "test result:" not in output:
            print(
                "verdict-leg mutation: FAIL — the baseline run produced no "
                "`test result:` line, so nothing was actually run and every "
                "verdict below would be about an empty suite.",
                file=sys.stderr,
            )
            return 1
        print("  baseline green", flush=True)

        for variant in raised:
            for op_name, mutate, survived_means, must_reach in OPERATORS:
                mutant = mutate(pristine, variant)
                if mutant is None:
                    # Not a question this operator can ask of this guard.
                    unasked.append((variant, op_name))
                    continue
                if mutant == pristine:
                    broken.append(
                        (variant, op_name, f"the `{op_name}` produced no change")
                    )
                    continue
                source_path.write_text(mutant, encoding="utf-8")
                # The crates whose tests NAME this leg go first. A kill found in
                # a subset is a kill: running fewer tests can only make a mutant
                # harder to catch, never easier, so a red here is proof and a
                # green here is not yet an answer. Twenty of the twenty-three
                # legs are named only inside `wz-capture`, and asking about
                # those without rebuilding the reader is most of this sweep's
                # wall clock.
                narrow = crates_for.get(variant) or packages
                prior = killers.get((variant, op_name))
                alone = ask_prior(prior, narrow, packages)
                if alone is not None:
                    ran, output = alone
                    verdict = "red"
                else:
                    ran = narrow
                    verdict, output = run_suite(narrow)
                if verdict == "green" and narrow != packages:
                    # ESCALATION, and it is what keeps the narrowing honest: a
                    # leg that survives its own crate might still be depended on
                    # by a test that never names it, and calling that a survivor
                    # would be this tool reporting a defect it manufactured.
                    #
                    # R311y727 — and the evidence line now names the set that
                    # ACTUALLY ran. It used to print `narrow` either way, so an
                    # escalated kill was reported against a package set the
                    # killing test is not even in. Measured, not reasoned: a
                    # probe here printed a `wz-replay` test as killed "in
                    # wz-capture".
                    ran = packages
                    verdict, output = run_suite(packages)
                if verdict == "uncompilable":
                    broken.append(
                        (
                            variant,
                            op_name,
                            f"the mutant does not compile\n{why_not_green(verdict, output, 1500)}",
                        )
                    )
                elif verdict in ("hung", "unrun"):
                    broken.append((variant, op_name, f"{verdict}: {why_not_green(verdict, output, 1500)}"))
                elif verdict == "green":
                    survivors.append((variant, op_name, survived_means))
                    print(f"  {variant} [{op_name}]: SURVIVED", flush=True)
                else:
                    evidence[(variant, op_name)] = failing_tests(output)
                    by_prior += alone is not None
                    print(
                        kill_line(variant, op_name, output, ran, prior, alone is not None, timing_note()),
                        flush=True,
                    )

        # ─── The predicate layer (N20) ───────────────────────────────
        #
        # `report.rs` FIRST, because the loop above leaves its LAST mutant on
        # disk and every predicate mutant would then be measured on top of it.
        # This was not reasoned about -- the first run reported all fifteen
        # predicate mutants killed, and running one by hand showed zero failing
        # tests. The kills were the leftover leg mutant, not the predicate: a
        # gate reporting green for a reason that has nothing to do with what it
        # claims to measure.
        source_path.write_text(pristine, encoding="utf-8")
        #
        # Reported apart from the legs because the UNIT is different: a
        # threshold here belongs to a predicate that several legs share, so a
        # kill says "some test depends on this threshold", not "this leg is
        # pinned at its boundary". Conflating the two would claim a precision
        # this does not have.
        if predicates:
            print(
                f"  predicate thresholds: {len(predicates)} mutant(s), one "
                "step each",
                flush=True,
            )
        for label, rel, p_anchor, p_old, p_new in predicates:
            at = REPO_ROOT / Path(rel)
            base = pristine_of[Path(rel)]
            mutant = apply_predicate(base, p_anchor, p_old, p_new)
            if mutant is None or mutant == base:
                broken.append(
                    (
                        label,
                        "predicate",
                        "the recipe no longer describes the code -- the "
                        "predicate moved and a stale recipe mutates nothing",
                    )
                )
                continue
            at.write_text(mutant, encoding="utf-8")
            # The crate that OWNS the mutated file goes first, exactly as the
            # leg loop above does and for the same reason: a kill found in a
            # subset is a kill, and the other packages here depend on this one,
            # so asking them first rebuilds their test binaries (and the
            # binaries those drive) for a mutant the owner's own unit tests
            # already catch. Measured on the hosted run that timed out: 21s per
            # predicate mutant against 15s per leg mutant, the six seconds
            # being exactly this. A mutant the owner does not kill is escalated
            # to the full set before it is called a survivor.
            owner = crate_of(rel)
            first = [owner] if owner in packages and [owner] != packages else packages
            prior = killers.get((label, "predicate"))
            alone = ask_prior(prior, first, packages)
            if alone is not None:
                ran, output = alone
                verdict = "red"
            else:
                ran = first
                verdict, output = run_suite(first)
                if verdict == "green" and first != packages:
                    ran = packages
                    verdict, output = run_suite(packages)
            note = timing_note()
            at.write_text(base, encoding="utf-8")
            if verdict == "uncompilable":
                broken.append(
                    (label, "predicate", f"the mutant does not compile\n{why_not_green(verdict, output, 1500)}")
                )
            elif verdict in ("hung", "unrun"):
                broken.append((label, "predicate", f"{verdict}: {why_not_green(verdict, output, 1500)}"))
            elif verdict == "green":
                if label in UNWITNESSED:
                    registered.append((label, UNWITNESSED[label]))
                    print(
                        f"  {label} [predicate]: unwitnessed (registered)",
                        flush=True,
                    )
                else:
                    survivors.append(
                        (
                            label,
                            "predicate",
                            "every test passed with this predicate forgiving "
                            "ONE -- no fixture reaches this counter at a "
                            "single instance, and it is not registered as "
                            "unwitnessed",
                        )
                    )
                    print(f"  {label} [predicate]: SURVIVED", flush=True)
            else:
                evidence[(label, "predicate")] = failing_tests(output)
                by_prior += alone is not None
                print(kill_line(label, "predicate", output, ran, prior, alone is not None, note), flush=True)

    finally:
        guard.restoring = True
        for rel, text in pristine_of.items():
            at = REPO_ROOT / rel
            at.write_text(text, encoding="utf-8")
            if at.read_text(encoding="utf-8") != text:
                print(
                    f"verdict-leg mutation: FAIL — {rel} did not restore to "
                    f"its original bytes. The backup is at {backup_of[rel]}; "
                    "restore it by hand.",
                    file=sys.stderr,
                )
                return 1
        for bk in backup_of.values():
            bk.unlink(missing_ok=True)
        guard.uninstall()
    if guard.pending is not None:
        # A signal that arrived during the restore was held for it; the tree
        # is whole now, so the process ends the way it was asked to.
        raise Interrupted(guard.pending)

    stale = sorted(set(UNWITNESSED) - {lbl for lbl, _r, *_x in PREDICATES})
    if stale:
        print("verdict-leg mutation: FAIL", file=sys.stderr)
        for lbl in stale:
            print(
                f"  `{lbl}` is registered as unwitnessed and is not a "
                "predicate this sweep mutates -- the register has outlived "
                "the recipe it excuses",
                file=sys.stderr,
            )
        return 1

    if registered:
        print(
            # R311y860 — no longer "each awaiting a fixture". Two of these are
            # UNREACHABLE rather than unbuilt, and a summary that told a reader
            # to go write a test for a counter no code path sets would be this
            # tool's own prose outliving the register beneath it. Each entry
            # states its own class; the heading stops asserting one for all.
            f"  {len(registered)} predicate threshold(s) REGISTERED as "
            "unwitnessed, each with the class it is in:",
            flush=True,
        )
        for lbl, why in registered:
            print(f"    {lbl} — {why}", flush=True)

    if unasked:
        # Printed on the way to OK, never instead of it. An operator that
        # cannot reach a guard has to say so out loud: a summary that counted
        # only what it asked would read as coverage it does not have.
        by_op: dict[str, list[str]] = {}
        for variant, op_name in unasked:
            by_op.setdefault(op_name, []).append(variant)
        for op_name, variants in sorted(by_op.items()):
            print(
                f"  [{op_name}] NOT ASKED of {len(variants)} leg(s) whose "
                "guard holds no threshold to move: " + ", ".join(sorted(variants)),
                flush=True,
            )

    if broken:
        print("verdict-leg mutation: FAIL", file=sys.stderr)
        for variant, op_name, why in broken:
            print(f"  `VerdictReason::{variant}` [{op_name}]: {why}", file=sys.stderr)
        print(
            "\nA mutant that does not build proves nothing about the leg. This "
            "is a\nfailure of the SWEEP, not a finding about the code: the "
            "mutation has to be\nexpressible before the question can be asked.",
            file=sys.stderr,
        )
        return 1
    if survivors:
        print("verdict-leg mutation: FAIL", file=sys.stderr)
        for variant, op_name, survived_means in survivors:
            print(
                f"  `VerdictReason::{variant}` [{op_name}] SURVIVED — "
                f"{survived_means}",
                file=sys.stderr,
            )
        print(
            "\nA leg surviving `sever` can be deleted and no one will know; "
            "R311y715 measured\nnine such guards at once. Bind it with a "
            "fixture that raises the reason and\nasserts it BY NAME — "
            "`reasons() == vec![VerdictReason::X]`.\n\n"
            "A leg surviving `widen` fires on every capture in the tree "
            "unnoticed, so the\nverdict can start crying incomplete over "
            "whole captures in silence. Bind it\nwith a fixture that is FINE "
            "in this respect and assert the reason is ABSENT —\n"
            "`assert!(!report.reasons().contains(&VerdictReason::X))`.",
            file=sys.stderr,
        )
        return 1

    print(
        f"  cargo time: {SPENT['build']:.0f}s building and {SPENT['run']:.0f}s "
        f"running tests over {SPENT['suites']} suite run(s); {by_prior} of "
        f"{len(evidence)} mutant(s) killed by their prior killer asked alone",
        flush=True,
    )
    least = min(len(v) for v in evidence.values()) if evidence else 0
    ops =", ".join(name for name, _fn, _why, _reach in OPERATORS)
    print(
        ("verdict-leg mutation PROBE: OK for " if only else "verdict-leg mutation: OK (")
        + f"{len(raised)} leg(s) × {len(OPERATORS)} operator(s) [{ops}] = "
        f"{len(evidence)} mutant(s) asked"
        + (f" (incl. {len(predicates)} predicate threshold(s))" if predicates else "")
        + part
        + (f", {len(unasked)} not applicable" if unasked else "")
        + f", every one killed by at least {least} test(s); "
        f"suite = {' '.join(packages)}"
        + (
            " — A PARTIAL POPULATION: this says nothing about the other legs"
            if only
            else ")"
        )
    )
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    try:
        sys.exit(main())
    except Interrupted as stop:
        die_of(stop.signum)
