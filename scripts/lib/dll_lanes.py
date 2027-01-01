#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R5033 (no register item) -- the DLL lanes of a commit: the lanes of ci.yml that build a crate or
judge a file the package DLL compiles, and what this clone's own runs judged of them
(docs/design/capi-library-build.md section 8).

A repository that pins wz and builds its DLL moves its pin to a commit whose DLL lanes hold fewer
reds than the pinned commit's, a lane not judged counted as a red; all green is where that ends. Which lanes are the DLL's is not
written down by hand: it is derived from the DLL's crate closure, by the definition of the commit
that is asked (`--at`), so the lanes move with the commit that defines them.

    dll_lanes.py --lanes [--at REV]
    dll_lanes.py --reds SHA [SHA ...] [--at REV | --lane ID ...] [--repo OWNER/NAME]
    dll_lanes.py --pick PINNED CANDIDATE [CANDIDATE ...] [--at REV] [--repo OWNER/NAME]
    dll_lanes.py --judge SHA --tree DIR [--lane ID ...] [--again] [--no-wait] [--repo OWNER/NAME]
    dll_lanes.py --judge SHA --plan [--lane ID ...]
    dll_lanes.py --follow PINNED --tree DIR [--again] [--no-wait] [--repo OWNER/NAME]
    dll_lanes.py --key REV
    dll_lanes.py --check
    dll_lanes.py --selftest

The working directory is a checkout of wz (any worktree of the clone); nothing of its working tree
is read. The code that reads is the code that runs: this file and the modules beside it (a
checkout's or an unpacked tree's `scripts/lib`, run in place with `python3 -I`), whatever commit
is asked about, since a pinned commit is older than the reader and holds none of it. What is read
is the commit's: `REV` (default: `HEAD` for `--lanes`, `SHA` for `--reds`) names the commit whose
tree defines the DLL and its lanes. Its tree is unpacked from git's objects into a temporary
directory, the running reader's modules are written over its `scripts/lib` (`overlay`: the
tree's data, its manifests, configurations, lane declarations and workflow, stay its own), and the
lanes are derived there (`--derive`, below).

A derivation reads of `REV`'s tree only what `derive_inputs.DECLARATION` names: the bytes of
some paths, the presence of every one. It runs on `REV`'s projection onto that declaration (a
commit of its own, every path present alone holding the empty blob, its objects kept beside the
clone's under the cache's `objects`), held to it (`git_tree.guarded`: a read outside it ends
the derivation), so it is a function of the projection and of the running reader (every module of
`scripts/lib` beside this file and the tables they bring, `reader_hash`). It is kept under `$XDG_CACHE_HOME/wz-dll-lanes`
(default `~/.cache`) as `<key>.json`, the key `<projection tree id>-<first 16 digits of the
reader hash>` (`--key` prints it; a pinning repository's watcher reads a derivation by it), written
by a rename, so every clone of the machine derives a projection once, and a commit that moves only
what no derivation reads is not derived again. `--check` measures the declaration: it derives
`HEAD`'s whole tree recording every read, names each outside the declaration, and compares that
answer with the projection's. A derivation made, not read back, says
on stderr what it cost (`spent`: unpacking, the builds, the closure, the lanes' units, the
planner's context, the analyses, the grounds, and where the planner's analyses came from).

A tree no store knows makes every unit's analysis (four hundred and more, ten minutes on one
worker), as many at once as the run was given workers (`jobs.py`, as for every pool of the workspace: the
least of its CPUs, its cgroup's quota, bx's grant and the workers its memory holds, unless
`WZ_JOBS` asks; the count and what bound it are said on stderr). The planner's store is the machine's user cache
(`plan_store.py`), so a clone that has never planned reads another's; `WZ_PLAN_STORE` names another.

## The derivation (`--lanes`, no network)

1. The DLL's builds. The library a repository builds is wz's C library crate
   (`pico_windows_package.LIB_CRATE`, its cdylib under the name the repository gives it) over the ABI
   crate, with the features of a profile of the pico ABI. The profiles are
   `pico_windows_package.RELEASE_PROFILES` and every profile of `THREAD_ARMS` (both arms): wz's
   all-doors build, its like-for-like twin, and the build with every extension on that any pinning
   repository's own profile is a subset of (configs/profiles/host-peer-all.conf). Each is resolved
   as `--build` resolves it (`resolve_build`, `library_features`).
2. The crate closure. For each build, the packages `lane_graph.feature_closure` reaches from the
   library crate with its features (`abi/<feature>`, no defaults), read from the commit's lock and
   manifests; the local ones are wz's crates. Each crate's files are its tracked files, less what
   a build of it as a dependency does not compile (`lane_graph.test_free`: tests, benches,
   examples, test-only modules); what those name outside every package (`lane_graph.named_reach`:
   a generated source an `include!` names) is `reached`.
3. The lanes. Every lane step of ci.yml (`lane_verdicts.units`), and what `lane_digest.analyse`
   reads of each unit of those lanes (`Analysis.why`). A lane is a DLL lane when what it judges is
   the DLL's: (a) a crate of step 2 is a package it builds, tests or lints (a -p or --manifest-path
   call it runs, its entry's packages, its leg ledger's); or (b) a file of step 2, a generated source
   reached included, is one it judges (a file a text it runs or a gate port names, a file under a
   directory one names that holds no crate of step 2 below it, a file a glob of its entry
   matches). A manifest or a lock, a gitlink, a directory above a crate (the root, crates/: where a
   text runs, or the tree a walk covers) and a
   reading every lane has (the dispatch script's preamble) do not make a lane the DLL's: a lane they
   alone tie to the DLL reads its inputs only. A lane in parts is one lane.
4. The jobs. Each DLL lane's ci.yml job by the name a run gives it (`lane_verdicts.job_name`), and
   the step that runs the lane.

`--lanes` prints one JSON line: {"schema", "at", "builds": [{"profile", "features"}], "crates":
{name: [file, ...]}, "reached": [file, ...], "gitlinks": {path: commit}, "read": [every lane of ci.yml],
"lanes": [lane, ...],
"why": {lane: {"packages": [crate, ...], "files": count, "example": path, "by": reading, "text":
path, "opaque": true}} (each key only where it holds: "packages" is (a), the files (b)), "not": {lane:
"inputs only" | "no input" | "no unit"}, "units": {lane: [[job, step],
...]}}. `job` and `step` are the workflow's names, a matrix value
written `${{ ... }}` where the plan writes it.

The running reader reads a commit's declaration as it stands, not by its own rules: a derivation's
process is started with `DECL_UNJUDGED_ENV`, under which every `wz_config.load_decl` reads it
unjudged. Whether a declaration holds is for the reader of the commit that wrote it to say, since
a rule added after the commit would refuse what the commit never had to state. That reader, the
commit's own `scripts/lib`, judges it in the commit's projection (`own_verdict`), its verdict kept
under the cache's `own` by the projection's tree and that reader's tree. A commit its own reader
refuses has no definition: it is answered as no build and no lane, with the reader's words as its
`underivable`, and that is no failure of the derivation.

## The reds (`--reds SHA`)

What judges a commit's lane here is this clone's own run of it, never a hosted run: a push's run is
replaced while it waits, so a commit of main may have none (owner, 2026-12-11). The verdicts are
the receipts of the clone (`gate_ledger.py`): a unit of a lane (the lane, or one part of a parted
one) has the verdict its receipts give its digest at the commit, whichever commit they were judged
on. That digest is made by the commit's own `lane_digest` (`own_digests`), the function that keyed
what a run at the commit wrote, and not by this reader's, which may compute another; a unit that
reader cannot digest is not judged and not run. A unit whose receipts failed, or both passed and
failed (`flaky`), is red; one with no verdict at its digest is not judged. A DLL lane no unit of `SHA` runs is `not owed`, which counts nothing.

One JSON line for each `SHA`, in their order, a stable contract (a pinning repository reads it);
the SHAs of one call that share `REV` share its derivation:

    {"sha": SHA, "at": REV, "lanes": [lane, ...], "jobs": [job, ...], "digests": {unit: digest},
     "reds": [{"lane", "unit", "job", "conclusion", "judged_at"}, ...],
     "unjudged": [{"lane", "unit", "job", "why"}, ...],
     "hosted": {SHA: {"runs": [{"run", "status", "conclusion"}]} or {"unread": why}}}

Two more keys appear only when they hold something, and neither is counted: `"meaning"`, the units
whose standing the commit's own receipts reader (its `gate_ledger`, `own_standings`) reads otherwise
than this one, each `{"lane", "unit", "job", "counted", "own"}`, so a person sees where a change of
what a pass means, and not of the code judged, moved a count; and `"meaning_unread"`, why that
reader could not be asked. Every commit is counted by this reader's meaning alone.
`conclusion` is `failure` or `flaky`, `judged_at` the commit its newest verdict was judged on, `job`
the ci.yml job (or jobs) the lane is a step of. `why` is `not run`, `not measured: <why>` (bx ran
it and gave no verdict: no machine that can, a machine lost), or `not owed`. `hosted` names the runs of
ci.yml that judged the commit, to be read by a person: nothing here is decided by them. A commit
whose tree has no lane declaration has no lane to count, and says why in `predates`. A commit that
cannot be derived holds no lane either, and its line carries the reader's words in `underivable`.
Each unit that counts is said by name on stderr, with the seconds of the derivation and of the
receipts.

`--pick PINNED CANDIDATE...` prints one JSON line: the line of the commit picked (or of the newest
candidate, when none is), and `"pinned"`, `"pick": SHA or null`, `"because"`, `"pin_reds"` and
`"pin_unjudged"` (the pinned commit's two lists), `"pin_meaning"` where the pinned commit has one,
`"lines": [{"sha", "reds": N, "unjudged": N}]` of every commit read, each with `"meaning": N` where
its own meaning counts N units otherwise and `"underivable"` where it cannot be derived. The candidates are given
newest first, and the one picked holds the fewest reds and units not judged, counted alike, when
that is fewer than the pinned commit's counted so; of several that hold as few, the newest. A pinned
commit that holds none moves to the newest candidate that holds none. A commit that cannot be
derived has no verdict: as the pinned commit, any candidate a receipt judges holds fewer; as a
candidate, it is passed and the reading goes on (`pick` says what is never picked). Every commit
is counted by this reader's judgement of its receipts (`gate_ledger.judged`), the pinned commit's
and the candidates' alike. A unit whose newest receipt is a pass this reader cannot read the tests
of (its run kept no log, or a log that does not show them) is in `"rejudge"`, counted neither as
judged nor as a red, and `--judge` runs it again as it runs a unit not judged: while the pinned
commit holds one the answer is `"pick": null`, `"held": true` and why, since its count would hold
a red the code never measured; a candidate that holds one is passed.

## The judging (`--judge SHA`, `--follow PINNED`)

`--judge` runs the units of `SHA` no receipt judges, and no other: in the fleet, in `bx --checks ci`
calls as `scripts/postsubmit.sh` makes one (every unit runs, whatever fails), and prints the line
of `--reds`. A call holds at most `CALL_WORK_S` of the work bx's timings give its units
(`calls_of`), and its units are kept as receipts with its log (`postsubmit.record`) when it ends,
before the next starts: a judging ended part way keeps every call that ended, and the next runs
only what none kept. Of bx's timings file, which holds a row for every command bx ran, only the
rows of set `ci` are read (`unit_times.set_rows`). `--plan` says how
many would run, which, and the time bx's timings give them, and runs nothing. A unit the fleet did
not measure twice is not run again for six hours unless `--again` asks (`UNMEASURED_RUNS`).

`--lane ID` (once for each lane) asks of those lanes of the commit in place of the DLL's, whatever
hosted run judges them there (a nightly lane's units are judged and read as any other's): the same
units, receipts and fleet, so a consumer that judges a lane of wz needs no judge of its own. A name
the commit's lane declaration does not hold is refused (`named_lanes`). A lane parted by what its
parts read is judged by its parts' receipts, each keyed by what that part reads: Layer FM's parts
are the units of its models (`formal_units.py`), and a unit no commit moved is judged by the
receipt another commit left (`lane_digest.py`).

`--follow` is a pinning service's one command: it fetches main, judges the pinned commit and then
main's tip, and prints what `--pick` of the two prints. Once the pinned commit is judged, a call runs
what main's tip moved.

bx sends a checkout, so `--tree` names a worktree of this clone that is the judging's own: a detached
HEAD and no changes (`ready_tree`), moved to each commit judged. The receipts are the clone's
(`<git common directory>/wz-receipts`): run it in a worktree of the clone whose receipts count.
Judgings of a clone run side by side: reading takes no lock, and a receipt is a record named by its
bytes and published once (`gate_ledger.publish`), so two judgings that run one unit keep two
observations of it. What a judging holds alone is its worktree while it moves it and runs bx there
(`tree_held`): a second judging in that worktree waits, saying every minute which judging holds it
(pid, mode, commit, since), and ends after `WZ_DLL_JUDGE_WAIT_S` seconds (three hours), or at once
with `--no-wait`. It ends with the process that started it, and its bx job a while after
nobody waits for it (`--orphan cancel`). Each call asks bx for a passing unit's output too
(`--show-passing`): a pass whose output shows no block of the tests its layer ran is no verdict
(`gate_ledger.record`), and `test_sets.py --pend-kept` pends the rows the kept logs hold.

Exit codes: 0 answered (`--judge`: and every unit is judged); 1 `--judge`: a unit is not judged, or the
commit cannot be derived (`--plan`: one is to run); 2 a usage error, a derivation that fails other than
by the commit's declaration (`underivable` is an answer), or a commit whose units cannot be read (the
reason on stderr, and no line); 5 another judging holds the worktree past the wait (`--no-wait`: at once).

`--check` derives HEAD's lanes as `--lanes` does and holds them to having the library crate and the
ABI crate in the closure, at least one lane, and a job for each lane.
"""

from __future__ import annotations

import argparse
import ast
import contextlib
import hashlib
import io
import json
import math
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable, Iterable, Iterator, Mapping

SCHEMA = "wz-dll-lanes/1"
#: The workflow whose lanes and runs are read.
WORKFLOW = "ci.yml"
WORKFLOW_PATH = ".github/workflows/" + WORKFLOW
#: This file, as a tree holds it.
SELF = "scripts/lib/dll_lanes.py"
#: The tables a reader reads of the checkout it runs from and never of the tree it plans (`lane_units.py`): the reader's
#: as its modules are.
READER_TABLES = ("scripts/lib/lane_units.toml",)
#: Where the reader of an older commit keeps such a table outside its `scripts`: a commit is read by its own reader
#: (`own_digests`), which fails without it.
TABLES_APART = ("tools/wz-verify/wz-plan/lane_units.toml",)
#: The mode of a receipt `--judge` keeps (`gate_ledger.record`).
JUDGE_MODE = "dll-judge"
#: The lock, in a worktree's own git directory, that one judging moving that worktree holds
#: (`tree_held`); it names its holder.
TREE_LOCK = "dll-judge.lock"
#: How long a judging waits for its worktree while another judging holds it, in seconds
#: (`WAIT_ENV` moves it, `--no-wait` makes it none); how often it says meanwhile which judging
#: holds it, and how often it asks again.
TREE_WAIT_S, TREE_SAY_S, TREE_POLL_S = 3 * 3600, 60, 2.0
WAIT_ENV = "WZ_DLL_JUDGE_WAIT_S"
#: Why a unit is not judged when no receipt at its digest is kept.
NOT_RUN = "not run"
#: Why a DLL lane is not judged when no unit of the definition runs it.
NOT_OWED = "not owed"
#: Why a unit is not judged when its commit's own reader gives it no digest (`own_digests`).
UNKEYED = "no digest by its commit's own reader"
#: Why a unit is judged again: its newest receipt is a pass whose tests this reader cannot read
#: from what its run kept (`gate_ledger.judged`, `unread`), so it is counted neither as judged
#: nor as a red.
REJUDGE = "passed, but its tests cannot be read from what its run kept; to be judged again"
#: A unit bx ran and did not measure this often at one digest is not run again for this long: what
#: does not measure it (no machine that can) is seldom gone by the next judging.
UNMEASURED_RUNS, UNMEASURED_WAIT_S = 2, 6 * 3600
#: The work one bx call of a judging is given, in seconds on bx's reference machine (`unit_times`):
#: a call's receipts are kept as it ends, so a judging ended from outside loses one call's work at
#: most, and the next judging runs only what no call kept.
CALL_WORK_S = 3600.0
#: Exit codes.
ANSWERED, UNJUDGED, USAGE, BUSY = 0, 1, 2, 5
#: The directory under the user's cache that keeps derivations (`derivation`).
CACHE = "wz-dll-lanes"
#: The store, in the planner's store (`plan_store.py`), of each unit's digest by its commit's own reader
#: (`own_digests`): one record a unit, named by the reader (`reader_tree`), the commit,
#: the unit and what this machine reports, so a reader runs once for what it was asked.
OWN_DIGESTS_STORE = "dll-lanes/own-digests"
#: The variable a held tool gives what it runs (`tool_memory.HELD_ENV`), and whether this process
#: was started by one, read before it holds itself.
HELD_ENV = "WZ_TOOL_MEMORY_HELD"
INSIDE = HELD_ENV in os.environ
#: The variable a traced measurement gives what it runs (`tool_memory.SITES_ENV`).
SITES_ENV = "WZ_TOOL_MEMORY_SITES"
#: The variable that tells a derivation's process to read the declaration as it stands, its
#: commit's own reader judging it (`wz_config.UNJUDGED_ENV`, `own_verdict`).
DECL_UNJUDGED_ENV = "WZ_DECL_JUDGED_ELSEWHERE"


class Refusal(Exception):
    """The question cannot be answered as asked: a usage error or an underivable definition."""


class Busy(Exception):
    """Another judging holds the worktree this one judges in, past what this one was to wait."""


# -- the outer process: of the modules beside this file it imports the projection's (`_projector`), --
# -- the times of units and the list of hosted runs alone; what reads a commit's lanes is a `child`


def apart(env: Mapping[str, str]) -> dict[str, str]:
    """`env` for a program this one runs and waits for. This one lets its own reservation of the
    machine's memory go (`lighten`), so what it runs makes its own in place of being counted inside."""
    return {k: v for k, v in env.items() if k != HELD_ENV or INSIDE}


def lighten() -> None:
    """Lets this process's reservation of the machine's memory go (`tool_memory.reserve`): it waits for
    its children, hours for the fleet's, and holds little itself."""
    if not INSIDE:
        sys.path.insert(0, str(Path(__file__).resolve().parent))
        import tool_memory  # noqa: E402

        tool_memory.unreserve()


def _git_env() -> dict[str, str]:
    """The environment git runs with, without the variables that locate a repository: a hook sets
    them, and they would name another repository than the working directory's."""
    return {k: v for k, v in os.environ.items()
            if k not in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY",
                         "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_PREFIX")}


def git(root: Path, *args: str) -> str:
    proc = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True, env=_git_env())
    if proc.returncode != 0:
        raise Refusal(f"git {' '.join(args)}: {proc.stderr.strip()}")
    return proc.stdout.strip()


def checkout_root(cwd: Path) -> Path:
    return Path(git(cwd, "rev-parse", "--show-toplevel"))


def commit_of(root: Path, rev: str) -> str:
    return git(root, "rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}")


def unpack(root: Path, commit: str, into: Path, env: dict[str, str] | None = None, paths: tuple[str, ...] = ()) -> None:
    """`commit`'s tree, or its `paths` alone, written into `into`, streamed from `git archive`
    through `tar` (as `lane_digest` unpacks one; this process imports no module of a tree), git run
    with `env`."""
    with tempfile.TemporaryFile() as said:
        archive = subprocess.Popen(["git", "-C", str(root), "archive", "--format=tar", commit, *paths],
                                   stdout=subprocess.PIPE, stderr=said, env=env or _git_env())
        try:
            untar = subprocess.run(["tar", "-x", "-f", "-", "-C", str(into)], stdin=archive.stdout,
                                   capture_output=True, check=False)
        finally:
            archive.stdout.close()
            archive.wait()
        said.seek(0)
        git_said = said.read().decode("utf-8", "replace").strip()
    if archive.returncode != 0:
        raise Refusal(f"git archive {commit}: {git_said}")
    if untar.returncode != 0:
        raise Refusal(f"tar could not unpack {commit}: {untar.stderr.decode('utf-8', 'replace').strip()}")


def running_lib() -> Path:
    """The directory of the running reader: this file's."""
    return Path(__file__).resolve().parent


def reader_files(lib: Path) -> list[Path]:
    """Every module of the reader at `lib`, sorted."""
    return sorted(p for p in lib.rglob("*.py") if "__pycache__" not in p.relative_to(lib).parts)


def reader_tables(lib: Path) -> dict[str, Path]:
    """Of `READER_TABLES`, those of the reader at `lib`, a checkout's `scripts/lib`, by the path each has in it."""
    return {path: lib.parents[1] / path for path in READER_TABLES if (lib.parents[1] / path).is_file()}


def reader_hash(lib: Path) -> str:
    """The hash of the reader at `lib`: each module's path below it and its content, and its tables' (`reader_tables`)."""
    whole = hashlib.sha256()
    for path in reader_files(lib):
        whole.update(f"{path.relative_to(lib).as_posix()}\0{hashlib.sha256(path.read_bytes()).hexdigest()}\n".encode())
    for name, path in reader_tables(lib).items():
        whole.update(f"{name}\0{hashlib.sha256(path.read_bytes()).hexdigest()}\n".encode())
    return whole.hexdigest()


def overlay(lib: Path, tree: Path) -> int:
    """The reader at `lib` written over the `scripts/lib` of the unpacked `tree`, module by module:
    the code that runs is the reader's and so are its tables (`reader_tables`), what else it reads (each
    file that is not a module) the tree's. The count written."""
    into = tree / Path(SELF).parent
    laid = {into / path.relative_to(lib): path for path in reader_files(lib)}
    laid.update({tree / name: path for name, path in reader_tables(lib).items()})
    for dest, path in laid.items():
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(path.read_bytes())
    return len(laid)


def _projector():
    """The running reader's `derive_inputs` and `git_tree`: what a derivation reads of a commit,
    and so what it is kept by, is the reader's to say and not the commit's."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import derive_inputs  # noqa: E402
    import git_tree  # noqa: E402

    return derive_inputs, git_tree


def derive_at(root: Path, commit: str, record: Path | None = None, objects: Path | None = None,
              named: str | None = None) -> dict:
    """The derivation of `commit`'s definition, made by the running reader in `commit`'s unpacked
    tree (`overlay`, `--derive`). With `record`, what it asked of the tree is written there
    (`recorded`): an analysis read back from the store asks the tree's guard what its making asked
    (`lane_digest.ANALYSIS_FORMAT`), so the clone's store serves this derivation too. With
    `objects`, `commit` is the projection of the commit `named`, its objects there
    (`derive_projection`), and the derivation is held to the declaration (`held`)."""
    started = time.monotonic()
    named = named or commit
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-") as tmp:
        tree = Path(tmp)
        if objects is None:
            unpack(root, commit, tree)
        else:
            _, git_tree = _projector()
            with git_tree.objects_beside(root, objects):
                unpack(root, commit, tree, git_tree.repo_env(root))
        overlay(running_lib(), tree)
        unpacked = time.monotonic()
        script = tree / SELF
        env = {**apart(os.environ), DECL_UNJUDGED_ENV: "1"}
        extra = ["--record", str(record)] if record is not None else []
        if objects is not None:
            extra += ["--objects", str(objects), "--of", named]
        status, stdout, stderr = run_whole(
            [sys.executable, "-I", str(script), "--derive", commit, "--root", str(root),
             "--parent", str(os.getpid()), *extra], tree, env)
    for line in said_by_derivation(stderr):
        print(line, file=sys.stderr, flush=True)
    if status != 0:
        raise Refusal(f"the derivation at {named} failed ({status}): {stderr.strip()[-2000:]}")
    try:
        out = json.loads(stdout.strip().splitlines()[-1])
    except (IndexError, ValueError) as err:
        raise Refusal(f"the derivation at {named} printed no JSON line: {err}") from err
    if out.get("schema") != SCHEMA:
        raise Refusal(f"the derivation at {named} is of schema {out.get('schema')!r}, not {SCHEMA}")
    out["spent"] = {"unpack": round(unpacked - started, 1), "whole": round(time.monotonic() - started, 1),
                    **(out.get("spent") or {})}
    return out


def run_whole(argv: list[str], cwd: Path, env: Mapping[str, str]) -> tuple[int, str, str]:
    """The status of the program `argv` and what it wrote on stdout and stderr, once it ends and
    with what it left running ended too. It writes to files: a pipe ends when the last process that
    holds it does, and a worker the program left behind held one for hours after it. One whose memory
    is traced (`SITES_ENV`) writes on this process's stderr: a measurement that is ended asks each
    for its lines and ends this process first."""
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        # A session of its own, whose processes can be ended together.
        proc = subprocess.Popen(argv, cwd=cwd, env=dict(env), stdin=subprocess.DEVNULL, stdout=out,
                                stderr=None if env.get(SITES_ENV) else err, start_new_session=True)
        try:
            # Waited for and not yet reaped, so its number still names its group.
            os.waitid(os.P_PID, proc.pid, os.WEXITED | os.WNOWAIT)
        finally:
            with contextlib.suppress(ProcessLookupError, PermissionError):
                os.killpg(proc.pid, signal.SIGKILL)
            status = proc.wait()
        said = []
        for stream in (out, err):
            stream.seek(0)
            said.append(stream.read().decode("utf-8", "replace"))
    return status, said[0], said[1]


def said_by_derivation(stderr: str) -> list[str]:
    """The lines of a derivation's stderr its caller says again: the worker count (`jobs.say`)."""
    return [line for line in stderr.splitlines() if line.startswith("wz-jobs: ")]


def cache_dir() -> Path | None:
    """Where derivations are kept for every clone of the machine (`CACHE`), or None without a home."""
    base = os.environ.get("XDG_CACHE_HOME")
    try:
        return (Path(base) if base else Path.home() / ".cache") / CACHE
    except RuntimeError:
        return None


def cached(directory: Path | None, key: str, make: Callable[[], dict],
           keep: Callable[[dict], bool] = lambda _got: True) -> tuple[dict, bool]:
    """(the derivation kept under `key` in `directory`, or the one `make` makes and keeps there
    when `keep` says so; whether it was kept). A record that does not read back as a derivation is
    made again, and one that cannot be written is not kept: the cache changes no answer."""
    path = directory / f"{key}.json" if directory is not None else None
    if path is not None:
        try:
            held = json.loads(path.read_text(encoding="utf-8"))
            if isinstance(held, dict) and held.get("schema") == SCHEMA:
                return held, True
        except (OSError, ValueError):
            pass
    made = make()
    if path is not None and keep(made):
        try:
            directory.mkdir(parents=True, exist_ok=True)
            with tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=directory, prefix=".", suffix=".tmp",
                                             delete=False) as out:
                json.dump(made, out, sort_keys=True)
            os.replace(out.name, path)
        except OSError:
            with contextlib.suppress(OSError, UnboundLocalError):
                os.unlink(out.name)
    return made, False


#: The directory under the cache (`cache_dir`) that holds the projections' objects.
OBJECTS = "objects"


def written(root: Path, commit: str, projection, scope: contextlib.ExitStack) -> tuple[str, Path]:
    """(the commit `commit`'s `projection` (`derive_inputs`) is written as, the object directory
    beside the clone's that holds it): `OBJECTS` under `cache_dir`, kept, so one projection is
    written once a machine; a temporary one of `scope` when the cache cannot be written."""
    derive_inputs, git_tree = _projector()
    kept = cache_dir()
    objects = kept / OBJECTS if kept is not None else None
    if objects is not None:
        try:
            objects.mkdir(parents=True, exist_ok=True)
        except OSError:
            objects = None
    if objects is None:
        objects = Path(scope.enter_context(tempfile.TemporaryDirectory(prefix="wz-dll-lanes-objects-")))
    try:
        with git_tree.objects_beside(root, objects):
            return derive_inputs.write(root, projection), objects
    except (git_tree.GitError, OSError) as err:
        raise Refusal(f"the projection of {commit}: {err}") from err


def derive_projection(root: Path, commit: str, projection) -> dict:
    """`derive_at` of `commit`'s `projection`, written beside the clone's objects (`written`)."""
    with contextlib.ExitStack() as scope:
        made, objects = written(root, commit, projection, scope)
        return derive_at(root, made, objects=objects, named=commit)


#: The directory under the cache (`cache_dir`) that keeps each commit's own reader's verdict on its
#: declaration (`own_verdict`).
OWN = "own"
#: The commit's own reader's module that judges its declaration (`wz_config.load_decl`).
OWN_JUDGE = "scripts/lib/wz_config.py"
#: What runs that judging in the commit's tree: one JSON line, {"refused": its words or null}. A
#: reader from before `DeclarationRefused` says every refusal as a ValueError; a reader that fails
#: otherwise ends with its traceback.
OWN_CHECK = (
    "import json, sys\n"
    "sys.path.insert(0, 'scripts/lib')\n"
    "import wz_config\n"
    "try:\n"
    "    wz_config.load_decl()\n"
    "except getattr(wz_config, 'DeclarationRefused', ValueError) as err:\n"
    "    print(json.dumps({'refused': str(err)}))\n"
    "else:\n"
    "    print(json.dumps({'refused': None}))\n")


def own_verdict(root: Path, commit: str, projection, directory: Path | None = None) -> str | None:
    """The words in which `commit`'s own reader (its `scripts/lib`) refuses the commit's
    declaration, None when it holds it or the commit has no such reader: judged in the commit's
    projection with that reader in place of the running one, and kept in `OWN` under `directory`
    (by default `cache_dir`) by the projection's tree and the reader's. A reader that cannot judge
    is a Refusal."""
    lib = str(Path(OWN_JUDGE).parent)
    has = subprocess.run(["git", "-C", str(root), "cat-file", "-e", f"{commit}:{OWN_JUDGE}"],
                         capture_output=True, env=_git_env())
    if has.returncode != 0:
        return None
    reader_tree = git(root, "rev-parse", f"{commit}:{lib}")

    def judge_own() -> dict:
        with contextlib.ExitStack() as scope:
            made, objects = written(root, commit, projection, scope)
            tree = Path(scope.enter_context(tempfile.TemporaryDirectory(prefix="wz-dll-lanes-own-")))
            _, git_tree = _projector()
            with git_tree.objects_beside(root, objects):
                unpack(root, made, tree, git_tree.repo_env(root))
            unpack(root, commit, tree, paths=(lib,))
            judging = {k: v for k, v in apart(os.environ).items() if k != DECL_UNJUDGED_ENV}
            status, stdout, stderr = run_whole([sys.executable, "-I", "-c", OWN_CHECK], tree, judging)
        if status != 0:
            raise Refusal(f"the reader of {commit[:12]} could not judge its declaration ({status}): "
                          f"{stderr.strip()[-2000:]}")
        try:
            refused = json.loads(stdout.strip().splitlines()[-1])["refused"]
        except (IndexError, KeyError, TypeError, ValueError) as err:
            raise Refusal(f"the reader of {commit[:12]} printed no verdict on its declaration: {err}") from err
        return {"schema": SCHEMA, "refused": refused}

    base = directory or cache_dir()
    got, _ = cached(base / OWN if base is not None else None, f"{projection.tree}-{reader_tree}", judge_own)
    return got["refused"]


def underivable(at: str, words: str) -> dict:
    """The derivation of a commit its own reader refuses (`own_verdict`): no build and no lane."""
    return {"schema": SCHEMA, "spent": {}, "at": at, "builds": [], "crates": {}, "reached": [], "gitlinks": {},
            "read": [], "lanes": [], "why": {}, "not": {}, "units": {}, "underivable": words}


def derivation_key(root: Path, commit: str) -> tuple[str, object]:
    """(the key `commit`'s derivation is kept by, its projection): the contract `--key` prints
    (module docstring)."""
    derive_inputs, git_tree = _projector()
    try:
        projection = derive_inputs.project(root, commit)
    except git_tree.GitError as err:
        raise Refusal(f"the projection of {commit}: {err}") from err
    return derive_inputs.key(projection.tree, reader_hash(running_lib())), projection


def derivation(root: Path, commit: str, memo: dict[str, dict] | None = None,
               make: Callable[..., dict] | None = None, directory: Path | None = None) -> dict:
    """`derive_projection(root, commit, projection)` (or `make`'s), kept in `directory` (by
    default `cache_dir`) by what it is a function of: the commit's projection onto what a
    derivation reads, and the running reader, which reads it (`derivation_key`). `at` is
    `commit` whichever commit of the projection made it. A commit its own reader refuses
    (`own_verdict`) is not derived (`underivable`)."""
    key, projection = derivation_key(root, commit)
    refused = own_verdict(root, commit, projection, directory)
    if refused is not None:
        return underivable(commit, refused)
    if memo is not None and key in memo:
        return {**memo[key], "at": commit}
    got, kept = cached(directory or cache_dir(), key, lambda: (make or derive_projection)(root, commit, projection))
    if not kept:
        spent = got.get("spent") or {}
        print(f"dll-lanes: derived {commit[:12]} in {spent.get('whole', '?')} s: "
              + ", ".join(f"{k} {v}" for k, v in sorted(spent.items()) if k not in ("whole", "digest"))
              + (f"; {spent['digest']}" if spent.get("digest") else ""), file=sys.stderr)
    if memo is not None:
        memo[key] = got
    return {**got, "at": commit}


def origin_repo(root: Path) -> str:
    """OWNER/NAME of the clone's `origin` on GitHub."""
    url = git(root, "remote", "get-url", "origin")
    m = re.search(r"github\.com[:/]([^/]+)/([^/]+?)(?:\.git)?/?$", url)
    if not m:
        raise Refusal(f"origin ({url}) is no GitHub repository: name it with --repo")
    return f"{m.group(1)}/{m.group(2)}"


def undeclared(tree, rev: str, decl_path: str) -> str | None:
    """Why the DLL lanes of `rev` cannot be read, when its tree has no lane declaration at
    `decl_path`: no DLL lane has a definition there, so its reds count nothing."""
    if tree.text(decl_path) is None:
        return f"{rev[:12]} predates the lane declaration ({decl_path})"
    return None


#: What a lane is named by on the command line (`--lane`): a dispatch id of its declaration.
LANE_ID = re.compile(r"[A-Za-z0-9]+")


def show(root: Path, rev: str, path: str) -> str | None:
    """The text of `path` at the commit `rev`; None when the commit holds no such file."""
    proc = subprocess.run(["git", "-C", str(root), "show", f"{rev}:{path}"], capture_output=True, text=True,
                          env=_git_env())
    return proc.stdout if proc.returncode == 0 else None


def named_lanes(root: Path, rev: str, lanes: list[str]) -> dict:
    """The derivation `--lane` reads in place of the DLL's (`derive`): the lanes `lanes` of the
    commit `rev`, each with the steps of every hosted workflow that runs it (`lane_steps` of
    `lane_verdicts.WORKFLOWS`), so a
    lane of the nightly runs is named with its job as one of the push run is. Refused: a commit with
    no lane declaration, and a name its declaration does not hold."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import lane_decl  # noqa: E402
    import lane_verdicts  # noqa: E402
    import yaml  # noqa: E402

    text = show(root, rev, lane_decl.DECL_PATH)
    if text is None:
        raise Refusal(f"{rev[:12]} predates the lane declaration ({lane_decl.DECL_PATH}): it names no lane")
    declared = lane_decl.ids(text)
    unknown = [lane for lane in lanes if lane not in declared]
    if unknown:
        raise Refusal(f"lane(s) {', '.join(unknown)} of --lane are not declared at {rev[:12]} ({lane_decl.DECL_PATH})")
    steps: dict[str, list[list]] = {}
    for name in lane_verdicts.WORKFLOWS:
        workflow = show(root, rev, f".github/workflows/{name}")
        if workflow is None:
            continue
        for lane, entries in lane_steps(lane_verdicts.units(name, yaml.safe_load(workflow))).items():
            if lane in lanes:
                steps.setdefault(lane, []).extend(entries)
    return {"schema": SCHEMA, "at": rev, "lanes": list(dict.fromkeys(lanes)), "units": steps}


def verdict_line(sha: str, at: str, derived: dict, units: list[dict]) -> dict:
    """The line of a commit (module docstring): the DLL lanes of the definition `derived`, and what
    the receipts say of each of `units` (`units_at`). A lane no unit of the commit runs is not owed
    there; a commit whose lanes cannot be read (`undeclared`) says so in `predates`, and one whose
    declaration the reader refuses in `underivable`."""
    lanes = derived["lanes"]
    jobs = {lane: ", ".join(sorted({step[0] for step in derived["units"].get(lane, [])})) for lane in lanes}
    mine = [u for u in units if u["lane"] in jobs]
    reds = [{"lane": u["lane"], "unit": u["unit"], "job": jobs[u["lane"]],
             "conclusion": "flaky" if u["stands"] == "flaky" else "failure", "judged_at": u["judged_at"]}
            for u in mine if u["stands"] in ("fail", "flaky")]
    unjudged = [{"lane": u["lane"], "unit": u["unit"], "job": jobs[u["lane"]], "why": u["why"]}
                for u in mine if u["stands"] is None and u["why"] != REJUDGE]
    rejudge = [{"lane": u["lane"], "unit": u["unit"], "job": jobs[u["lane"]]}
               for u in mine if u["stands"] is None and u["why"] == REJUDGE]
    owed = {u["lane"] for u in mine}
    unjudged += [{"lane": lane, "unit": "", "job": jobs[lane], "why": NOT_OWED} for lane in lanes if lane not in owed]
    # Read beside the count and never counted: where the commit's own meaning of a pass stands
    # otherwise than this reader's.
    meaning = [{"lane": u["lane"], "unit": u["unit"], "job": jobs[u["lane"]], "counted": u["stands"], "own": u["own"]}
               for u in mine if "own" in u and u["own"] != u["stands"]]
    meaning_unread = next((u["own_unread"] for u in mine if u.get("own_unread")), None)
    return {"sha": sha, "at": at, "lanes": lanes, "jobs": sorted({step[0] for lane in lanes for step in derived["units"].get(lane, [])}),
            "digests": {u["unit"]: u["digest"] for u in mine}, "reds": reds, "unjudged": unjudged,
            **({"rejudge": rejudge} if rejudge else {}),
            **({"meaning": meaning} if meaning else {}),
            **({"meaning_unread": meaning_unread} if meaning_unread else {}),
            **({"predates": derived["predates"]} if derived.get("predates") else {}),
            **({"underivable": derived["underivable"]} if derived.get("underivable") else {})}


def unjudged_count(line: dict) -> int:
    """The units of a line no receipt judges: a lane that is not owed is none."""
    return sum(1 for u in line["unjudged"] if u["why"] != NOT_OWED)


def debt(line: dict) -> int:
    """What a line is counted by: its reds, and its units not judged, each as a red."""
    return len(line["reds"]) + unjudged_count(line)


def judged_any(line: dict) -> bool:
    """Whether a receipt judges any unit of the line."""
    return len(line["digests"]) > unjudged_count(line) + len(line.get("rejudge", []))


def named(line: dict) -> list[str]:
    """The units of a line that count against it, a sentence each: the reds, then each unit not
    judged with why, then the lanes that are not owed, which count nothing."""
    out = [f"red {r['unit']} ({r['conclusion']}), judged at {str(r['judged_at'])[:12]}" for r in line["reds"]]
    out += [f"not judged {u['unit']} ({u['why']})" for u in line["unjudged"] if u["why"] != NOT_OWED]
    out += [f"to judge again {u['unit']} ({REJUDGE})" for u in line.get("rejudge", [])]
    out += [f"counted {u['counted'] or 'not judged'} here, {u['own'] or 'not judged'} by the commit's own meaning: "
            f"{u['unit']} (not counted)" for u in line.get("meaning", [])]
    return out + [f"not owed {u['lane']}" for u in line["unjudged"] if u["why"] == NOT_OWED]


def said_of(line: dict, word: str, took: tuple[float, float] | None = None) -> list[str]:
    """What is said of a line on stderr: its counts under `word`, and each unit by name."""
    cost = f"; derive {took[0]:.1f} s, receipts {took[1]:.1f} s" if took else ""
    state = (f", {line['predates']}" if line.get("predates")
             else f", cannot be derived: {line['underivable']}" if line.get("underivable") else "")
    head = f"dll-lanes: {line['sha'][:12]}: {word}, reds {len(line['reds'])}, not judged {unjudged_count(line)}{state}{cost}"
    return [head, *(f"dll-lanes:   {one}" for one in named(line))]


def pick(lines: Iterable[dict], pinned: str, candidates: list[str],
         say: Callable[[dict, str], None] | None = None) -> dict:
    """`--pick`: of `candidates` (newest first), the one whose reds and units not judged, each
    counted as a red, are the fewest, when they are fewer than the pinned commit's counted so; the
    newest of several that hold as few. A pinned commit that holds none moves to the newest candidate
    that holds none. None, and why, otherwise. Never picked: the pinned commit itself, a commit that
    predates the lane declaration (its count is of nothing), one that cannot be derived, and one no
    receipt judges any unit of (its count is what the lanes are, not what it is). A pinned commit that
    cannot be derived has no verdict, which any candidate a receipt judges improves on.

    `lines` is read lazily, the pinned commit's first and then the candidates' in their order, and
    no further than a candidate that holds none, below which nothing is. `say` is given each line as
    it is read, with a word for it."""
    stream = iter(lines)
    by: dict[str, dict] = {}

    def line_of(sha: str) -> dict:
        while sha not in by:
            line = next(stream)
            by[line["sha"]] = line
        return by[sha]

    def tell(sha: str, word: str) -> None:
        if say is not None:
            say(by[sha], word)

    base = line_of(pinned)
    tell(pinned, "pinned")
    if base.get("rejudge"):
        # A pass whose tests cannot be read would count as a red here, so the pinned commit would
        # lose to any candidate for a red nothing measured.
        return {**base, "pinned": pinned, "pick": None, "held": True,
                "because": f"decision held, the pinned commit is being judged again: {len(base['rejudge'])} "
                           "unit(s) of it passed with tests that cannot be read",
                "pin_reds": base["reds"], "pin_unjudged": base["unjudged"],
                "lines": [{"sha": base["sha"], "reds": len(base["reds"]), "unjudged": unjudged_count(base),
                           "rejudge": len(base["rejudge"])}]}
    held = math.inf if base.get("underivable") else debt(base)
    best: dict | None = None
    newest: dict | None = None
    for sha in dict.fromkeys(candidates):
        if sha == pinned:
            continue
        line = line_of(sha)
        newest = newest or line
        barred = (line.get("predates") or line.get("underivable") or base.get("predates") or line.get("rejudge")
                  or not judged_any(line))
        if not barred and (debt(line) < held or held == debt(line) == 0) and (best is None or debt(line) < debt(best)):
            best = line
            tell(sha, "qualifies")
        else:
            tell(sha, "passed")
        if debt(line) == 0 and not barred:
            break
    counts = f"reds {len(base['reds'])} + not judged {unjudged_count(base)}"
    if base.get("predates"):
        because = f"the pinned commit cannot be counted: {base['predates']}"
    elif base.get("underivable"):
        because = f"the pinned commit cannot be derived: {base['underivable']}; " + (
            "no candidate is judged" if best is None
            else f"reds {len(best['reds'])} + not judged {unjudged_count(best)} are judged")
    elif best is None:
        because = ("the pinned commit is green and no candidate is" if held == 0
                   else f"no candidate holds fewer than the pinned commit's {counts}")
    elif held == 0:
        because = "the newest green candidate, as the pinned commit is green"
    else:
        because = f"reds {len(best['reds'])} + not judged {unjudged_count(best)} < the pinned commit's {counts}"
    shown = best or newest or base
    return {**shown, "pinned": pinned, "pick": best["sha"] if best is not None else None, "because": because,
            "pin_reds": base["reds"], "pin_unjudged": base["unjudged"],
            **({"pin_meaning": base["meaning"]} if base.get("meaning") else {}),
            "lines": [{"sha": line["sha"], "reds": len(line["reds"]), "unjudged": unjudged_count(line),
                       **({"meaning": len(line["meaning"])} if line.get("meaning") else {}),
                       **({"underivable": line["underivable"]} if line.get("underivable") else {})}
                      for line in by.values()]}


def reader(root: Path, at: str | None = None, derive: Callable[[Path, str, dict], dict] = derivation,
           units_of: Callable[[Path, str, list[str]], list[dict]] | None = None,
           spent: dict[str, tuple[float, float]] | None = None) -> Callable[[str], tuple[dict, list[dict]]]:
    """`read(sha)`: a commit's line (`verdict_line`) and its units (`receipt_units`, or `units_of`),
    by the definition of `at` or else of its own tree; the commits that share a tree share its
    derivation. With `spent`, the seconds of each commit's derivation and receipts are kept there."""
    memo: dict[str, dict] = {}
    receipts = units_of or receipt_units

    def read(sha: str) -> tuple[dict, list[dict]]:
        started = time.monotonic()
        derived = derive(root, at or sha, memo)
        derived_at = time.monotonic()
        units = receipts(root, sha, derived["lanes"]) if derived["lanes"] else []
        if spent is not None:
            spent[sha] = (derived_at - started, time.monotonic() - derived_at)
        return verdict_line(sha, at or sha, derived, units), units
    return read


# -- the receipts, read and written by a process of its own, which imports the readers of lanes ------


def child(args: list[str], cwd: Path, root: Path) -> str:
    """What this program run with `args` on the checkout `root` prints: a process of its own, so
    what it holds reading a commit's lanes is let go when it ends. Its stderr is said again; one that
    ends otherwise than well is a Refusal."""
    env = apart(os.environ)
    status, stdout, stderr = run_whole([sys.executable, "-I", str(Path(__file__).resolve()), *args, "--root", str(root),
                                        "--parent", str(os.getpid())], cwd, env)
    sys.stderr.write(stderr)
    sys.stderr.flush()
    if status != 0:
        raise Refusal(f"{' '.join(args[:2])} ended {status}")
    return stdout


def receipt_units(root: Path, sha: str, lanes: list[str]) -> list[dict]:
    """`units_at`, asked of a process of its own (`--receipts`)."""
    out = child(["--receipts", sha, "--of-lanes", ",".join(lanes)], root, root).strip().splitlines()
    try:
        return json.loads(out[-1])
    except (IndexError, ValueError) as err:
        raise Refusal(f"the receipts at {sha[:12]} were printed as no JSON line: {err}") from err


#: What runs a commit's own `lane_digest` over the clone (`own_digests`), in a copy of the commit's
#: `scripts`: argv the clone, the commit and the unit ids; one JSON line, {unit id: its digest, or
#: {"error": the reader's words}}. A reader that fails otherwise ends with its traceback.
OWN_DIGESTS = (
    "import json, pathlib, sys\n"
    "sys.path.insert(0, 'scripts/lib')\n"
    "import lane_digest\n"
    "root, commit, ids = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3:]\n"
    "said = tuple(e for e in (getattr(lane_digest, 'DigestError', None), getattr(lane_digest, 'GitError', None),\n"
    "                         getattr(getattr(lane_digest, 'lane_graph', None), 'GraphError', None)) if e)\n"
    "out = {}\n"
    "for unit in ids:\n"
    "    try:\n"
    "        out[unit] = lane_digest.digest(root, commit, unit)\n"
    "    except said as err:\n"
    "        out[unit] = {'error': str(err)}\n"
    "keep = getattr(lane_digest, 'keep_stores', None)\n"
    "if keep is not None:\n"
    "    keep()\n"
    "print(json.dumps(out, sort_keys=True))\n")


def own_digests(root: Path, commit: str, ids: list[str]) -> dict[str, object]:
    """The digest of each unit of `ids` at `commit`, made by the commit's own `lane_digest` (its
    reader, `unpack_reader`) over this clone's objects: the function that keyed the receipts a run at
    that commit wrote, which a later reader's `lane_digest` need not compute alike. Each is a
    digest, or {"error": why} for a unit that reader cannot digest. Its analyses and digests are
    kept in this reader's plan store, by that reader's version. A reader that cannot run is a Refusal."""
    if not ids:
        return {}
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-digest-") as tmp:
        tree = Path(tmp)
        unpack_reader(root, commit, tree)
        sys.path.insert(0, str(Path(__file__).resolve().parent))
        import plan_store  # noqa: E402

        # Named: a reader of a commit before the store moved to the user cache would keep its
        # records under the copy, which ends with this call, and make each again on the next.
        env = {**apart(os.environ), plan_store.ENV: str(plan_store.base(checkout=root))}
        status, stdout, stderr = run_whole([sys.executable, "-I", "-c", OWN_DIGESTS, str(root.resolve()), commit, *ids],
                                           tree, env)
    if status != 0:
        raise Refusal(f"the lane digest of {commit[:12]}'s own reader could not run ({status}): {stderr.strip()[-2000:]}")
    try:
        got = json.loads(stdout.strip().splitlines()[-1])
    except (IndexError, ValueError) as err:
        raise Refusal(f"the lane digest of {commit[:12]}'s own reader printed no JSON line: {err}") from err
    if not isinstance(got, dict):
        raise Refusal(f"the lane digest of {commit[:12]}'s own reader printed {type(got).__name__}, not a table")
    return got


#: What runs a commit's own `gate_ledger` over the clone's receipts (`own_standings`), in a copy of
#: the commit's `scripts`: argv the clone and a JSON list of [unit id, digest]; one JSON line, {unit
#: id: the standing its own reader reads there}.
OWN_STANDINGS = (
    "import json, pathlib, sys\n"
    "sys.path.insert(0, 'scripts/lib')\n"
    "import gate_ledger\n"
    "root, pairs = pathlib.Path(sys.argv[1]), json.loads(sys.argv[2])\n"
    "print(json.dumps({unit: gate_ledger.standing(gate_ledger.verdicts_of(gate_ledger.receipts(root, unit, digest)))\n"
    "                  for unit, digest in pairs}, sort_keys=True))\n")


def own_standings(root: Path, commit: str, pairs: list[tuple[str, str]]) -> dict[str, object]:
    """What `commit`'s own `gate_ledger` reads of the clone's receipts of each (unit, digest) of
    `pairs`: the meaning the commit itself gave a pass. Read beside this reader's count and never
    counted (`verdict_line`, `"meaning"`), so a person sees where a change of meaning, not of the
    code judged, moved a count. A reader that cannot run is a Refusal."""
    if not pairs:
        return {}
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-meaning-") as tmp:
        tree = Path(tmp)
        unpack_reader(root, commit, tree)
        status, stdout, stderr = run_whole([sys.executable, "-I", "-c", OWN_STANDINGS, str(root.resolve()),
                                            json.dumps([list(p) for p in pairs])], tree, apart(os.environ))
    if status != 0:
        raise Refusal(f"the receipts reader of {commit[:12]} could not run ({status}): {stderr.strip()[-2000:]}")
    try:
        got = json.loads(stdout.strip().splitlines()[-1])
    except (IndexError, ValueError) as err:
        raise Refusal(f"the receipts reader of {commit[:12]} printed no JSON line: {err}") from err
    if not isinstance(got, dict):
        raise Refusal(f"the receipts reader of {commit[:12]} printed {type(got).__name__}, not a table")
    return got


def tables_at(root: Path, commit: str) -> dict[str, str]:
    """Of `TABLES_APART`, those `commit` holds, each with its blob."""
    rows = (row.split() for row in git(root, "ls-tree", "--full-tree", commit, "--", *TABLES_APART).splitlines())
    return {path: oid for _mode, _kind, oid, path in rows}


def unpack_reader(root: Path, commit: str, into: Path) -> None:
    """The reader a commit holds, written into `into`: its `scripts` and its tables apart (`tables_at`)."""
    unpack(root, commit, into, paths=("scripts", *tables_at(root, commit)))


def reader_tree(root: Path, commit: str) -> str | None:
    """The reader a commit holds (`unpack_reader`), which `own_digests` runs: its `scripts` tree and the blob of each
    table it holds; None for a commit with no `scripts`."""
    try:
        return " ".join([git(root, "rev-parse", "--verify", "--quiet", f"{commit}:scripts"), *tables_at(root, commit).values()])
    except Refusal:
        return None


def running_reader() -> str | None:
    """The reader the running one is (`reader_tree`), where its checkout holds it as committed; None
    where it has changes of its own or is no checkout (a derivation's unpacked tree)."""
    top = running_lib().parents[1]
    try:
        if git(top, "status", "--porcelain", "--untracked-files=all", "--", "scripts"):
            return None
        return reader_tree(top, "HEAD")
    except Refusal:
        return None


def provider_of(root: Path, lanes: Iterable[str]):
    """The units of `lanes` alone (`gate_ledger.LaneDigest`), read of a tree as one compared and
    not judged: the running planner may refuse to part an older tree's script (`lane_digest.lanes`).
    A unit's digest at a commit, the key its receipts are written and read by, is the commit's own
    reader's (`own_digests`), so a reader of every version finds the receipts every other wrote. A
    commit whose reader is the running one is digested here, by this process; another's digests
    are kept by what they are a function of (`OWN_DIGESTS_STORE`) and its reader runs only for
    those none kept."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import gate_ledger  # noqa: E402
    import plan_store  # noqa: E402

    only = set(lanes)

    class Dll(gate_ledger.LaneDigest):
        def __init__(self, root_: Path) -> None:
            super().__init__(root_)
            self.own: dict[str, dict[str, object]] = {}
            self.kept = plan_store.store(OWN_DIGESTS_STORE, checkout=root_)

        def lanes(self, rev: str, *, decls_from: str | None = None, judged: bool = True) -> list[dict]:
            import lane_digest  # noqa: PLC0415 -- read by the name it calls, as `gate_ledger.LaneDigest` reads it
            return list(self._read(lambda: lane_digest.lanes(self.root, rev, decls_from=decls_from, judged=False,
                                                             only=only)))

        def digest(self, rev: str, lane_id: str, *, decls_from: str | None = None) -> str:
            if decls_from is not None:
                raise gate_ledger.LedgerError("a unit's digest at a commit is read with that commit's declaration")
            commit = gate_ledger.resolve(self.root, rev)
            if commit not in self.own:
                self.own[commit] = self._own(commit, list(gate_ledger.lane_table(self, commit, judged=False)))
            got = self.own[commit].get(lane_id)
            if isinstance(got, str):
                return got
            why = got.get("error") if isinstance(got, dict) else "it names no such unit"
            raise gate_ledger.LedgerError(f"{commit[:12]}'s own reader cannot digest {lane_id}: {why}")

        def _own(self, commit: str, ids: list[str]) -> dict[str, object]:
            """Each unit of `ids` at `commit` as `own_digests` gives it."""
            reader = reader_tree(self.root, commit)
            if reader is not None and reader == running_reader():
                return self._here(commit, ids)
            files = self._files(reader, commit, ids)
            got: dict[str, object] = {}
            for unit, path in files.items():
                try:
                    doc = json.loads(plan_store.read_text(path))
                except (OSError, ValueError):
                    continue
                if isinstance(doc, dict) and doc.get("unit") == unit and own_value(doc.get("own")):
                    got[unit] = doc["own"]
            missing = [unit for unit in ids if unit not in got]
            if not missing:
                return got
            try:
                made = own_digests(self.root, commit, missing)
            except Refusal as err:
                # The reader could not run: no answer of it, so nothing is kept.
                return {**got, **{unit: {"error": str(err)} for unit in missing}}
            for unit in missing:
                value = made.get(unit)
                got[unit] = value
                if unit in files and own_value(value):
                    try:
                        plan_store.write_text(files[unit], json.dumps({"unit": unit, "own": value}, sort_keys=True))
                    except OSError:
                        pass  # kept to save a run; the next reading runs the reader again
            return got

        def _here(self, commit: str, ids: list[str]) -> dict[str, object]:
            """Each unit of `ids` at `commit`, whose reader is the running one, digested here."""
            got: dict[str, object] = {}
            for unit in ids:
                try:
                    got[unit] = gate_ledger.LaneDigest.digest(self, commit, unit)
                except gate_ledger.LedgerError as err:
                    got[unit] = {"error": str(err)}
            self.keep()
            return got

        def _files(self, reader: str | None, commit: str, ids: list[str]) -> dict[str, Path]:
            """The record of each unit of `ids` at `commit` by `reader` on this machine; none
            where the reader or what the machine reports cannot be read."""
            import lane_digest  # noqa: PLC0415 -- as in `lanes`
            if reader is None:
                return {}
            try:
                machine = self._read(lambda: lane_digest.machine_reader(
                    lane_digest._tree_env(lane_digest._tree(self.root, commit))[0]))
            except gate_ledger.LedgerError:
                return {}
            out = {}
            for unit in ids:
                name = hashlib.sha256(json.dumps([reader, commit, unit, machine], sort_keys=True).encode()).hexdigest()
                out[unit] = self.kept / name[:2] / f"{name}.json"
            return out
    return Dll(root)


def own_value(value: object) -> bool:
    """Whether `value` is what a commit's own reader gives a unit: a digest, or why it gives none."""
    return isinstance(value, str) or (isinstance(value, dict) and set(value) == {"error"}
                                      and isinstance(value["error"], str))


def units_at(root: Path, sha: str, provider) -> list[dict]:
    """Each unit of `provider`'s lanes at `sha`: its lane, its digest there, what the clone's
    receipts at that digest say of it (`standing_of`), and the plan lines `bx --checks ci` runs it by
    (`postsubmit.units`: one, or a statistic lane's sample; none for one that declares no sample).
    Beside it, never counted, what `sha`'s own receipts reader reads there (`own`, `own_standings`),
    or why it could not be asked (`own_unread`)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import gate_ledger  # noqa: E402
    import postsubmit  # noqa: E402

    try:
        table = gate_ledger.lane_table(provider, sha)
        rules = postsubmit.sample_rules(root, sha)
        runnable = [i for i, lane in table.items() if lane["class"] != "S" or i in rules]
        plan = {u["name"]: u for u in (postsubmit.units(root, provider, sha, runnable) if runnable else [])}
        out = []
        for unit_id, lane in table.items():
            try:
                digest = provider.digest(sha, unit_id)
            except gate_ledger.LedgerError as err:
                # No key its receipts could be written or read by: not judged, and not run, since
                # a run of it could keep no receipt.
                out.append({"unit": unit_id, "lane": gate_ledger.split_id(unit_id)[0], "digest": "", "plan": [],
                            "stands": None, "judged_at": "", "why": f"{UNKEYED}: {err}", "unmeasured": 0,
                            "last_ns": 0})
                continue
            names = postsubmit.run_names(unit_id, rules[unit_id][0]) if lane["class"] == "S" and unit_id in rules else [unit_id]
            out.append({"unit": unit_id, "lane": gate_ledger.split_id(unit_id)[0], "digest": digest,
                        "plan": [plan[n] for n in names if n in plan],
                        **standing_of(gate_ledger.receipts(root, unit_id, digest), gate_ledger)})
    except gate_ledger.LedgerError as err:
        raise Refusal(f"the units of {sha[:12]}: {err}") from err
    keyed = [(u["unit"], u["digest"]) for u in out if u["digest"]]
    try:
        own = own_standings(root, sha, keyed)
    except Refusal as err:
        for u in out:
            u["own_unread"] = str(err)
    else:
        for u in out:
            if u["unit"] in own:
                u["own"] = own[u["unit"]]
    return out


def standing_of(recs: list[dict], ledger) -> dict:
    """What the receipts of one digest (`gate_ledger.receipts`, oldest first) say together:
    `stands` (`gate_ledger.standing`: "pass", "fail", "flaky" or None), the commit of the newest
    that judged (`judged_at`), `why` when none did, and how many runs of `--judge` were not
    measured with the time of the last (`unmeasured`, `last_ns`)."""
    stands = ledger.standing(ledger.verdicts_of(recs))
    judged = [r for r in recs if r.get("verdict") in ("pass", "fail")]
    ours = [r for r in recs if r.get("verdict") == "unmeasured" and r.get("mode") == JUDGE_MODE]
    why = ""
    if stands is None and recs and recs[-1].get("unread"):
        why = REJUDGE
    elif stands is None:
        why = f"not measured: {recs[-1].get('unmeasured_why') or 'no reason kept'}" if recs else NOT_RUN
    return {"stands": stands, "judged_at": str(judged[-1].get("commit") or "") if judged else "", "why": why,
            "unmeasured": len(ours), "last_ns": int(ours[-1].get("recorded_ns") or 0) if ours else 0}


def keep_receipts(tree: Path, sha: str, provider, ids: list[str], results: Path, log: Path, started: str) -> int:
    """A receipt for each unit of `ids` bx ran at `sha` in `tree` (`postsubmit.record`), with the log
    of the call kept beside them."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import gate_ledger  # noqa: E402
    import postsubmit  # noqa: E402

    try:
        return postsubmit.record(tree, provider, JUDGE_MODE, sha, results, ids, log, started)
    except gate_ledger.LedgerError as err:
        raise Refusal(f"the receipts of {sha[:12]}: {err}") from err


# -- the judging (`--judge`, `--follow`) -------------------------------------------------------------


def to_run(units: list[dict], now_ns: int, again: bool = False) -> tuple[list[dict], list[dict]]:
    """(the units no receipt judges that are to run, those that wait): a unit bx ran and did not
    measure `UNMEASURED_RUNS` times at its digest waits `UNMEASURED_WAIT_S` from the last, unless
    `again`; one with no plan line (a statistic lane with no sample) does neither."""
    asked = [u for u in units if u["stands"] is None and u["plan"]]
    wait = [] if again else [u for u in asked if u["unmeasured"] >= UNMEASURED_RUNS
                             and now_ns - u["last_ns"] < UNMEASURED_WAIT_S * 10**9]
    return [u for u in asked if u not in wait], wait


def plan_said(sha: str, units: list[dict], run: list[dict], wait: list[dict], of: str = "the DLL's lanes") -> list[str]:
    """What `--judge --plan` prints: the units of the lanes `of` names at a commit, those to run
    by name, and the time bx's timings give them (`unit_times`)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import unit_times  # noqa: E402

    stood = [u["stands"] for u in units]
    out = [f"dll-lanes: judge {sha[:12]}: {len(units)} unit(s) of {of}: {stood.count('pass')} passed, "
           f"{stood.count('fail') + stood.count('flaky')} red, {len(run)} to run"]
    if wait:
        out.append("dll-lanes: not run again yet, not measured twice: " + " ".join(u["unit"] for u in wait))
    if run:
        out.append("dll-lanes: to run: " + " ".join(u["unit"] for u in run))
        est, path = timed(run)
        out.append(f"dll-lanes: in {len(calls_of(run, est.secs))} bx call(s) of at most {CALL_WORK_S:.0f} s of work, "
                   "each kept as it ends")
        out += unit_times.plan_lines(est, "ci", None, str(path))
    return out


def timed(run: list[dict]) -> tuple:
    """(bx's estimate of each plan line of the units `run`, `unit_times.estimate`; the timings file
    it is read from). Only the rows of set `ci` are read (`unit_times.set_rows`)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import unit_times  # noqa: E402

    path = unit_times.timings_path(dict(os.environ))
    names = [line["name"] for u in run for line in u["plan"]]
    return unit_times.estimate(unit_times.set_rows(path, "ci"), "ci", names), path


def calls_of(run: list[dict], secs: Mapping[str, float | None], most_s: float = CALL_WORK_S) -> list[list[dict]]:
    """`run` cut, in its order, into bx calls of at most `most_s` of estimated work each (`secs`, by
    plan line). A unit's work is its plan lines'; a line never measured counts as the mean of those
    measured, what a unit nothing is known of is expected to take, or as a presubmit unit's longest
    when none is (`unit_times.PRESUBMIT_UNIT_SECS`). A unit over `most_s` alone is a call of its own."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import unit_times  # noqa: E402

    known = [s for s in secs.values() if s is not None]
    unknown = sum(known) / len(known) if known else unit_times.PRESUBMIT_UNIT_SECS
    calls: list[list[dict]] = []
    work = 0.0
    for u in run:
        own = sum(s if (s := secs.get(line["name"])) is not None else unknown for line in u["plan"])
        if not calls or work + own > most_s:
            calls.append([])
            work = 0.0
        calls[-1].append(u)
        work += own
    return calls


def wait_of(env: Mapping[str, str], no_wait: bool) -> float:
    """The seconds a judging waits for its worktree (`TREE_WAIT_S`, `WAIT_ENV`); none with `--no-wait`."""
    if no_wait:
        return 0.0
    value = env.get(WAIT_ENV, "")
    if not value:
        return float(TREE_WAIT_S)
    try:
        got = float(value)
    except ValueError:
        got = -1.0
    if not 0 <= got < math.inf:
        raise Refusal(f"{WAIT_ENV} is a count of seconds, not {value!r}")
    return got


def holder_of(text: str) -> str:
    """Who holds a worktree, as its lock names it (`tree_held`)."""
    try:
        doc = json.loads(text)
        return f"judging pid {int(doc['pid'])} ({doc['mode']} {str(doc['sha'])[:12]}) since {doc['since']}"
    except (ValueError, KeyError, TypeError):
        return "a judging that has not named itself yet"


@contextlib.contextmanager
def tree_held(tree: Path, sha: str, mode: str, wait_s: float, say: Callable[[str], None],
              clock: Callable[[], float] = time.monotonic, sleep: Callable[[float], None] = time.sleep,
              every_s: float = TREE_SAY_S) -> Iterator[None]:
    """The worktree `tree` held by the judging that moves it to `sha` and runs bx there: the lock
    `TREE_LOCK` of the worktree's own git directory, which names its holder (pid, mode, commit,
    since). A judging that finds it held says that holder every `every_s` and ends Busy past
    `wait_s`. Nothing of the clone is held: reading takes no lock, and a receipt is a record named
    by its bytes, published once (`gate_ledger.publish`). The kernel lets the lock go when its
    holder ends, however that ends."""
    import fcntl

    where = Path(git(tree, "rev-parse", "--absolute-git-dir")) / TREE_LOCK
    with where.open("a+", encoding="utf-8") as held:
        started = said = clock()
        first = True
        while True:
            try:
                fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except BlockingIOError:
                held.seek(0)
                holder = holder_of(held.read())
                waited = clock() - started
                if waited >= wait_s:
                    raise Busy(f"the worktree {tree} is held by {holder}; waited {waited:.0f} s of "
                               f"{wait_s:.0f} s ({WAIT_ENV})") from None
                if first or clock() - said >= every_s:
                    say(f"dll-lanes: the worktree {tree} is held by {holder}; waiting, {waited:.0f} s of "
                        f"{wait_s:.0f} s")
                    first, said = False, clock()
                sleep(min(TREE_POLL_S, wait_s - waited))
        # Opened to append: each write lands at the end, which a truncation makes the start.
        held.truncate(0)
        held.write(json.dumps({"pid": os.getpid(), "mode": mode, "sha": sha, "since": utc_now()}, sort_keys=True))
        held.flush()
        try:
            yield
        finally:
            held.truncate(0)
            held.flush()


def common_dir(checkout: Path) -> Path:
    return Path(git(checkout, "rev-parse", "--path-format=absolute", "--git-common-dir"))


def tool_of(name: str) -> str:
    """bx's program `name`: on PATH, or where its installer puts it."""
    home = Path.home() / ".local" / "bin" / name
    found = shutil.which(name) or (str(home) if home.is_file() else None)
    if found is None:
        raise Refusal(f"no {name} on PATH or in ~/.local/bin")
    return found


def place_submodules(tree: Path) -> None:
    """The submodules of `tree` at the commits its checkout records, as `scripts/postsubmit.sh`
    moves its own."""
    done = subprocess.run([tool_of("bx-wt"), "submodules", "--owned", str(tree)], capture_output=True, text=True)
    if done.returncode != 0:
        raise Refusal(f"bx-wt submodules --owned {tree}: {(done.stderr or done.stdout).strip()[-500:]}")


def ready_tree(root: Path, tree: Path, sha: str, submodules: Callable[[Path], None] = place_submodules) -> None:
    """`tree` checked out at `sha`, for bx to send and the receipts to bind to. Refused: a checkout
    of another clone (its receipts would go to another store), one on a branch (a session's work
    would move under it), one with changes of its own, and the one this program runs from."""
    top = checkout_root(tree)
    if common_dir(top) != common_dir(root):
        raise Refusal(f"{top} is no worktree of the clone {root} is of")
    if running_lib().is_relative_to(top):
        raise Refusal(f"{top} is the checkout this program runs from, which --tree checks other commits out in")
    if git(top, "rev-parse", "--abbrev-ref", "HEAD") != "HEAD":
        raise Refusal(f"{top} is on a branch: --tree names a worktree of its own with a detached HEAD")
    # A submodule an ended run left behind at another commit is this function's to move.
    if git(top, "status", "--porcelain", "--ignore-submodules=all"):
        raise Refusal(f"{top} has changes of its own: a receipt binds to committed bytes")
    git(top, "checkout", "-q", "--detach", sha)
    submodules(top)
    left = git(top, "status", "--porcelain")
    if left:
        raise Refusal(f"{top} is not clean at {sha[:12]}: {left[:300]}")


def bx_run(tree: Path, plan: Path, results: Path, log: Path, bx: str | None = None) -> int:
    """The units of `plan` in one `bx --checks ci` call from `tree`, its output kept in `log` and said
    on stderr; its status. The job ends with nobody to wait for it, and the waiting with this process."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory  # noqa: E402

    mine = os.getpid()
    # A passing unit's output is where its layer prints the tests it ran: without it the receipt of
    # a pass is no verdict (`gate_ledger.record`).
    argv = [bx or tool_of("bx"), "--checks", "ci", "--orphan", "cancel", "--show-passing", "--results", str(results),
            "--", "cat", str(plan)]
    with log.open("wb") as kept:
        proc = subprocess.Popen(argv, cwd=tree, env=apart(os.environ), stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                preexec_fn=lambda: tool_memory.die_with_parent(mine))
        for line in proc.stdout:
            kept.write(line)
            sys.stderr.write(line.decode("utf-8", "replace"))
            sys.stderr.flush()
        return proc.wait()


def run_units(root: Path, tree: Path, sha: str, lanes: list[str], run: list[dict]) -> None:
    """The units `run` of `sha` in the fleet, each a receipt of the clone, in the calls of
    `run_calls`."""
    ready_tree(root, tree, sha)
    run_calls(run, lambda units, which: run_call(tree, sha, lanes, units, which))


def run_calls(run: list[dict], call: Callable[[list[dict], str], None],
              secs: Mapping[str, float | None] | None = None) -> None:
    """The units `run` in the bx calls `calls_of` cuts them into (by `secs`, or this machine's
    timings), one after another: `call(units, which)` keeps a call's receipts before the next starts,
    so what a call measured is kept whatever ends the ones after it, which end the run."""
    calls = calls_of(run, timed(run)[0].secs if secs is None else secs)
    for n, units in enumerate(calls, 1):
        call(units, f"{n} of {len(calls)}")


def run_call(tree: Path, sha: str, lanes: list[str], units: list[dict], which: str) -> None:
    """One bx call of the units `units` of `sha`, the call `which` of a run, each kept as a receipt
    of the clone when it ends."""
    with tempfile.TemporaryDirectory(prefix="wz-dll-judge-") as tmp:
        plan, results, log = (Path(tmp) / n for n in ("units.jsonl", "results.jsonl", "bx.log"))
        plan.write_text("".join(json.dumps(line, separators=(",", ":")) + "\n" for u in units for line in u["plan"]),
                        encoding="utf-8")
        started = utc_now()
        print(f"dll-lanes: bx --checks ci call {which} at {sha[:12]}: {len(units)} unit(s)", file=sys.stderr, flush=True)
        status = bx_run(tree, plan, results, log)
        print(f"dll-lanes: bx --checks ci call {which} ended {status} at {sha[:12]}; keeping what it measured",
              file=sys.stderr, flush=True)
        sys.stderr.write(child(["--keep", sha, "--of-lanes", ",".join(lanes), "--ids", ",".join(u["unit"] for u in units),
                                "--results", str(results), "--log", str(log), "--started", started], tree, tree))


def judge(sha: str, read: Callable[[str], tuple[dict, list[dict]]],
          run: Callable[[str, list[str], list[dict]], None] | None, again: bool = False,
          say: Callable[[str], None] = lambda _line: None, now_ns: Callable[[], int] = time.time_ns,
          of: str = "the DLL's lanes") -> tuple[dict, int]:
    """`--judge`: the units of `sha` no receipt judges run (`run(sha, lanes, units)`, None to run none),
    and (its line then, how many were to run). A run that cannot be made, or is ended part way, is
    said; its units no call of it kept stay not judged, and those one kept count."""
    line, units = read(sha)
    todo, wait = to_run(units, now_ns(), again)
    for text in plan_said(sha, units, todo, wait, of):
        say(text)
    if todo and run is not None:
        try:
            run(sha, line["lanes"], todo)
        except (Refusal, OSError) as err:
            say(f"dll-lanes: {sha[:12]} was not judged: {err}")
        line, _ = read(sha)
    return line, len(todo)


def hosted_runs(root: Path, repo: str | None) -> Callable[[str], dict]:
    """`signal(sha)`: the runs of ci.yml that judged a commit, for a person to read beside a
    verdict: {"runs": [{"run", "status", "conclusion"}]}, or {"unread": why}. No verdict is read of
    them: a hosted run is replaced while it waits."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import commit_verdict  # noqa: E402

    def signal_of(sha: str) -> dict:
        try:
            runs = commit_verdict.read_runs(commit_verdict.gh_fetch, repo or origin_repo(root), sha, WORKFLOW)
        except (commit_verdict.Unreadable, Refusal, OSError) as err:
            return {"unread": str(err)}
        return {"runs": [{"run": int(r["id"]), "status": r.get("status"), "conclusion": r.get("conclusion")} for r in runs]}
    return signal_of


def hosted_said(sha: str, signal_: dict) -> str:
    said = signal_.get("unread") or ", ".join(f"{r['run']} {r['conclusion'] or r['status']}" for r in signal_["runs"]) or "none"
    return f"dll-lanes: {sha[:12]}: hosted runs, no verdict here: {said}"


def utc_now() -> str:
    import datetime as dt

    return dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


# -- the derivation, run in the unpacked tree of the commit it reads ---------------------------------


def shipped_builds(pwp, wz_config) -> list[tuple[str, list[str]]]:
    """(profile, the library's features) of every build of the DLL (module docstring, step 1), of
    the declaration as it stands in a derivation's process (`DECL_UNJUDGED_ENV`): the commit's own
    reader judges it (`own_verdict`)."""
    profiles = list(dict.fromkeys([*pwp.RELEASE_PROFILES, *(p for pair in pwp.THREAD_ARMS.items() for p in pair)]))
    decl = wz_config.load_decl()
    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    out = []
    for profile in profiles:
        try:
            plan = pwp.resolve_build(decl, "--profile", profile)
            out.append((profile, pwp.library_features(plan["features"], table)))
        except pwp.Refusal as err:
            raise Refusal(f"profile {profile}: {err}") from err
    return out


def dll_files(lane_graph, tree, spaces: dict, space: str, key: str, feature_sets: list[list[str]], dependency: str
              ) -> tuple[dict[str, list[str]], list[str], dict[str, str], list[str]]:
    """({crate: its files}, the files they name outside every package, {gitlink: commit}, the
    crates' directories) of the closure of the library crate `key` of `space` built with each of
    `feature_sets` (step 2)."""
    ws = spaces[space]
    reached: set[str] = set()
    for features in feature_sets:
        ask = lane_graph.Ask(frozenset(f"{dependency}/{f}" for f in features), False)
        reached |= lane_graph.feature_closure(tree, ws, {key: ask})
    all_links = tree.gitlinks()
    per: dict[str, set[str]] = {}
    links: dict[str, str] = {}
    places: set[str] = set()
    for k in sorted(reached):
        p = ws.packages[k]
        if p.source:
            continue
        places.update(p.dirs)
        files: set[str] = set()
        for d in p.dirs:
            for path in tree.under(d):
                if path in all_links:
                    links[path] = all_links[path]
                else:
                    files.add(path)
        for g in p.gitlinks:
            links[g] = all_links[g]
        per[k] = files
    paths = set().union(*per.values()) if per else set()
    dropped, views = lane_graph.test_free(tree, spaces, {space: {key}}, paths)
    kept = paths - dropped
    named, named_links = lane_graph.named_reach(tree, spaces, kept, views)
    links.update(named_links)
    crates: dict[str, list[str]] = {}
    for k, files in per.items():
        crates.setdefault(ws.packages[k].name, [])
        crates[ws.packages[k].name] = sorted(set(crates[ws.packages[k].name]) | (files & kept))
    return crates, sorted(named), links, sorted(places)


def lane_steps(units) -> dict[str, list[list]]:
    """{lane: [[job name, step name, whether the plan writes the job's matrix], ...]} of every lane
    step of the workflow's units (`lane_verdicts.units`), each pair once."""
    out: dict[str, list[list]] = {}
    for u in units:
        if not u.lane:
            continue
        entry = [u.job_name, u.name, bool(u.dynamic)]
        if entry not in out.setdefault(u.lane, []):
            out[u.lane].append(entry)
    return out


def built_names(spaces: dict, why: dict[str, list]) -> set[str]:
    """The names of the tree's own packages an analysis builds, tests or lints (its
    "build:<root>" readings, `lane_digest.Analysis.why`): the -p and --manifest-path calls it
    runs, its entry's packages and its leg ledger's."""
    out: set[str] = set()
    for origin, keys in why.items():
        ws = spaces.get(origin[len("build:"):]) if origin.startswith("build:") else None
        for key in keys if ws is not None else ():
            package = ws.packages.get(key)
            if package is not None and not package.source:
                out.add(package.name)
    return out


def judged_files(tree, why: dict[str, list], common: set[str], graph_file: Callable[[str], bool],
                 crate_dirs: list[str]) -> dict[str, list[str]]:
    """{file: [the reading that names it, the first text it holds]} of what an analysis judges: each file a text it runs
    names, each file under a directory one names, each file a glob of its entry matches
    (`lane_digest.Analysis.why`), less the readings of `common` and the files cargo reads for
    the graph (`graph_file`: a manifest, a lock), which every build reads. A directory that holds
    a crate of `crate_dirs` below it (the root, crates/) is where a text runs or the tree a walk
    of it covers: a lane that judges a crate's files names the crate or what is in it."""
    out: dict[str, list[str]] = {}
    for origin in sorted(why):
        if origin in common:
            continue
        if origin.startswith("named:"):
            path = origin[len("named:"):]
            if path not in tree.entries and any(d.startswith(path + "/") or not path for d in crate_dirs):
                continue
            paths = [path] if path in tree.entries else tree.under(path)
        elif origin.startswith("glob:"):
            paths = tree.glob(origin[len("glob:"):])
        else:
            continue
        text = why[origin][0][0] if why[origin] else ""
        for path in paths:
            if not graph_file(path):
                out.setdefault(path, [origin, text])
    return out


def ground(built: set[str], judged: dict[str, list[str]], crates: dict[str, list[str]], reached: list[str]) -> dict:
    """Why a lane is the DLL's (step 3), empty when it is not: (a) "packages", the DLL's crates
    it builds, tests or lints; (b) "files", how many files of the DLL it judges, "example" the
    first, "by" the reading that names it and "text" the text that holds that reading."""
    out: dict = {}
    packages = sorted(built & set(crates))
    if packages:
        out["packages"] = packages
    dll = set(reached).union(*crates.values()) if crates else set(reached)
    hit = sorted(p for p in judged if p in dll)
    if hit:
        out.update({"files": len(hit), "example": hit[0], "by": judged[hit[0]][0], "text": judged[hit[0]][1]})
    return out


def _no_machine(_channel: str | None) -> dict[str, str]:
    """The machine's report a record holds: none, since only its inputs are read here."""
    return {}


def derive(root: Path, rev: str, named: str | None = None) -> dict:
    """The derivation (module docstring, steps 1 to 4) of the commit `rev` of the repository at
    `root`, by the definitions of this file's tree, which is `rev`'s; `at` is `named`, the commit
    `rev` is the projection of, or `rev`."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import git_tree  # noqa: E402
    import gitlinks  # noqa: E402
    import lane_digest  # noqa: E402
    import lane_graph  # noqa: E402
    import lane_verdicts  # noqa: E402
    import pico_windows_package as pwp  # noqa: E402
    import jobs as wz_jobs  # noqa: E402
    import lane_decl  # noqa: E402
    import wz_config  # noqa: E402
    import yaml  # noqa: E402

    spent: dict[str, object] = {}
    mark = [time.monotonic()]

    def took(phase: str) -> None:
        now = time.monotonic()
        spent[phase] = round(now - mark[0], 1)
        mark[0] = now

    tree = git_tree.GitTree(root, rev)
    name = named or tree.commit
    here = Path(__file__).resolve().parents[2]
    # Only a tree this program unpacked is written into; a checkout holds its own submodules.
    if not (here / ".git").exists():
        try:
            gitlinks.place(root, tree, here)
        except gitlinks.Missing as err:
            raise Refusal(f"the commit cannot be derived: {err}") from err
    try:
        builds = shipped_builds(pwp, wz_config)
    except OSError as err:
        raise Refusal(f"the DLL's builds at {rev}: {err}") from err
    took("builds")
    spaces = lane_graph.workspaces(tree)
    found = lane_graph.resolve(spaces, pwp.LIB_CRATE)
    if len(found) != 1:
        raise Refusal(f"{pwp.LIB_CRATE} is {len(found)} local package(s) of the tree's workspaces, not one")
    space, key = found[0]
    crates, reached, links, crate_dirs = dll_files(lane_graph, tree, spaces, space, key, [f for _, f in builds],
                                                   pwp.LIB_DEPENDENCY)
    files = set(reached).union(*crates.values())
    took("closure")
    predates = undeclared(tree, name, lane_decl.DECL_PATH)
    if predates is not None:
        return {"schema": SCHEMA, "spent": spent, "at": name,
                "builds": [{"profile": p, "features": f} for p, f in builds], "crates": crates,
                "reached": reached, "gitlinks": links, "read": [], "lanes": [], "why": {}, "not": {},
                "units": {}, "predates": predates}
    text = tree.text(WORKFLOW_PATH)
    if text is None:
        raise Refusal(f"the tree of {rev} has no {WORKFLOW_PATH}")
    steps = lane_steps(lane_verdicts.units(WORKFLOW, yaml.safe_load(text)))
    try:
        # Planned by its own script's parting, as a tree compared and not judged: the running
        # planner's parting may refuse an older tree's script (`lane_digest.lanes`).
        units = lane_digest.lanes(root, rev, judged=False, only=set(steps))
        took("units")
        ctx = lane_digest.context(root, rev)
        took("context")
        wanted = [(lane, part or None) for lane, _, part in (u["id"].partition(":") for u in units)]
        lane_digest.analyse_all(ctx, wanted)
        analyses = [(lane, lane_digest.analyse(ctx, lane, part)) for lane, part in wanted]
        took("analyses")
    except (lane_digest.DigestError, git_tree.GitError) as err:
        raise Refusal(f"the lanes of {rev}: {err}") from err
    # A reading every lane has (the dispatch script's preamble) judges nothing of one lane.
    common = set.intersection(*(set(a.why) for _, a in analyses)) if analyses else set()
    built: dict[str, set[str]] = {}
    judged: dict[str, dict[str, list[str]]] = {}
    read: dict[str, set[str]] = {}
    opaque: set[str] = set()
    for lane, a in analyses:
        built.setdefault(lane, set()).update(built_names(ctx.spaces, a.why))
        held = judged.setdefault(lane, {})
        for path, origin in judged_files(ctx.tree, a.why, common, lane_graph.graph_file, crate_dirs).items():
            held.setdefault(path, origin)
        read.setdefault(lane, set()).update(a.files, a.links)
        if a.opaque:
            opaque.add(lane)
    why: dict[str, dict] = {}
    others: dict[str, str] = {}
    for lane in sorted(steps):
        if lane not in built:
            others[lane] = "no unit"
            continue
        got = ground(built[lane], judged[lane], crates, reached)
        if got:
            why[lane] = {**got, "opaque": True} if lane in opaque else got
        else:
            others[lane] = "inputs only" if read[lane] & (files | set(links)) else "no input"
    lanes = sorted(why)
    took("grounds")
    spent["digest"] = lane_digest.report().replace("\n", "; ")
    spent["jobs"] = wz_jobs.jobs()
    return {
        "schema": SCHEMA,
        "spent": spent,
        "at": name,
        "builds": [{"profile": p, "features": f} for p, f in builds],
        "crates": crates,
        "reached": reached,
        "gitlinks": links,
        "read": sorted(steps),
        "lanes": lanes,
        "why": why,
        "not": others,
        "units": {lane: steps[lane] for lane in lanes},
    }


def held(root: Path, rev: str, objects: Path, named: str) -> dict:
    """`derive(root, rev, named)` of the projection `rev` of `named`, its objects in `objects`,
    every read of it held to the declaration (`derive_inputs.DECLARATION`, `git_tree.guarded`):
    one outside it ends the derivation (`git_tree.Undeclared`)."""
    derive_inputs, git_tree = _projector()
    with git_tree.objects_beside(root, objects):
        tree_id = git_tree.git(root, "rev-parse", f"{rev}^{{tree}}").decode().strip()
        with git_tree.guarded(tree_id, derive_inputs.DECLARATION):
            return derive(root, rev, named)


class Told(set):
    """A set whose `all` holds what this process's forks added to theirs too: the analyses are made
    in forks, and one's copy ends with it. Each value new to a process is a line of `log`."""

    def __init__(self, log: Path) -> None:
        super().__init__()
        self.log = os.open(log, os.O_RDWR | os.O_APPEND | os.O_CREAT, 0o600)

    def add(self, what: str) -> None:
        if what not in self:
            super().add(what)
            os.write(self.log, json.dumps(what).encode() + b"\n")

    def all(self) -> set[str]:
        return {json.loads(line) for line in os.pread(self.log, os.fstat(self.log).st_size, 0).splitlines()}


def recorded(root: Path, rev: str, make: Callable[[Path, str], dict] | None = None) -> tuple[dict, dict[str, list[str]]]:
    """`derive(root, rev)` (`make`'s in its place) and what it and its forks asked of the commit
    outside any declaration: each blob they read, glob they matched and directory they listed of the
    commit's tree (`git_tree.guarded`, recording), and each file or directory of the unpacked tree
    they opened or listed on disk (a Python audit hook; a `stat` is not audited, and a program one
    starts is not seen)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import git_tree  # noqa: E402

    here = Path(__file__).resolve().parents[2]
    logs = tempfile.TemporaryDirectory(prefix="wz-dll-lanes-asked-")
    opened = Told(Path(logs.name) / "opened")

    def heard(event: str, args: tuple) -> None:
        if event not in ("open", "os.listdir", "os.scandir") or not args or not isinstance(args[0], (str, bytes, os.PathLike)):
            return
        try:
            path = Path(os.fsdecode(args[0]))
            rel = (path if path.is_absolute() else Path.cwd() / path).resolve().relative_to(here)
        except (ValueError, OSError):
            return
        opened.add(rel.as_posix())

    sys.addaudithook(heard)
    tree_id = git(root, "rev-parse", f"{rev}^{{tree}}")
    with logs, git_tree.guarded(tree_id, git_tree.Declaration(()), record=True) as guard:
        told = {kind: Told(Path(logs.name) / kind) for kind in guard.asked}
        guard.asked.update(told)
        derived = (make or derive)(root, rev)
    asked = {kind: sorted(paths.all()) for kind, paths in told.items()}
    asked["opened"] = sorted(p for p in opened.all() if not p.startswith(str(Path(SELF).parent) + "/"))
    return derived, asked


# -- the check and the selftest ----------------------------------------------------------------------


def outside(root: Path, commit: str, asked: Mapping[str, list[str]]) -> dict[str, list[str]]:
    """What a derivation of `commit` asked (`recorded`) that the declaration
    (`derive_inputs.DECLARATION`) does not hold, by kind, as its guard judges (`git_tree.Guard`): a
    file opened on disk is a read when it is a file of the commit (one under a gitlink is the
    gitlink's, and a name that is no file is a listing)."""
    derive_inputs, git_tree = _projector()
    entries = git_tree._ls(git_tree.git(root, "ls-tree", "-r", "-z", "--full-tree", commit))
    guard = git_tree.Guard(derive_inputs.DECLARATION, record=True)
    files = [p for p in asked.get("opened", []) if p in entries and entries[p].mode not in derive_inputs.KEPT_MODES]
    for kind, what in [*(("read", p) for p in [*asked.get("read", []), *files]),
                       *(("glob", p) for p in asked.get("glob", [])), *(("under", p) for p in asked.get("under", []))]:
        guard.ask(kind, what)
    return {kind: sorted(paths) for kind, paths in guard.asked.items() if paths}


def check_key(root: Path, commit: str, lib: Path | None = None) -> str:
    """The name of `--check`'s readings of `commit` (`checked`): what they are a function of, the
    commit's tree, which both derivations read, and the reader that makes them (`reader_hash`)."""
    tree = git(root, "rev-parse", f"{commit}^{{tree}}")
    said = json.dumps(["check", SCHEMA, tree, reader_hash(lib or running_lib())])
    return "check-" + hashlib.sha256(said.encode()).hexdigest()


def check_readings(root: Path, commit: str) -> dict:
    """What `--check` judges of `commit`: the whole tree's derivation and what it asked
    (`recorded`), and its projection's derivation (`derivation`), None with why where that fails."""
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-asked-") as tmp:
        asked_file = Path(tmp) / "asked.json"
        derived = derive_at(root, commit, record=asked_file)
        asked = json.loads(asked_file.read_text(encoding="utf-8"))
    try:
        projected, refused = derivation(root, commit), None
    except Refusal as err:
        projected, refused = None, str(err)
    return {"schema": SCHEMA, "derived": derived, "asked": asked, "projected": projected, "refused": refused}


def checked(root: Path, commit: str, make: Callable[[], dict] | None = None,
            directory: Path | None = None, lib: Path | None = None) -> tuple[dict, bool]:
    """(`check_readings` of `commit`, or `make`'s, kept in `directory` (by default `cache_dir`)
    under `check_key` with the reader at `lib`; whether they were kept). Readings whose projection
    failed are not kept: the failure may be the machine's, and is judged again."""
    return cached(directory or cache_dir(), check_key(root, commit, lib),
                  make or (lambda: check_readings(root, commit)), keep=lambda got: got.get("projected") is not None)


def check(root: Path) -> int:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import pico_windows_package as pwp  # noqa: E402

    head = commit_of(root, "HEAD")
    readings, kept = checked(root, head)
    if kept:
        print(f"dll-lanes: the readings of {head[:12]}'s tree by this reader are kept (`check_key`): read back")
    derived, asked, projected = readings["derived"], readings["asked"], readings["projected"]
    print("dll-lanes: asked of the whole tree -- " + ", ".join(f"{kind} {len(asked[kind])}" for kind in sorted(asked)))
    # The declaration is measured: what the whole tree's derivation asked outside it, and what its
    # projection's derivation answers otherwise (a read no guard sees, a child process's).
    findings = [f"the derivation asked {kind} {what}, which derive_inputs.py does not declare"
                for kind, paths in outside(root, head, asked).items() for what in paths]
    if projected is None:
        findings.append(f"the derivation of HEAD's projection failed where the whole tree's did not: "
                        f"{readings['refused']}")
        projected = derived
    moved = sorted(k for k in set(derived) | set(projected)
                   if k not in ("spent", "at") and derived.get(k) != projected.get(k))
    if moved:
        findings.append("the derivation of HEAD's projection answers otherwise than the whole tree's, in "
                        + ", ".join(moved))
    spent = derived.get("spent") or {}
    print(f"dll-lanes: derived in {spent.get('whole', '?')} s: "
          + ", ".join(f"{k} {v}" for k, v in sorted(spent.items()) if k not in ("whole", "digest"))
          + f"; {spent.get('digest', '')}")
    findings += [f"{name} is not in the DLL's closure" for name in (pwp.LIB_CRATE, pwp.CRATE)
                 if name not in derived["crates"]]
    if not derived["lanes"]:
        findings.append("no lane of ci.yml reads a file of the DLL")
    findings += [f"lane {lane} has no job in ci.yml" for lane in derived["lanes"] if not derived["units"].get(lane)]
    for line in findings:
        print(f"dll-lanes: {line}", file=sys.stderr)
    why = derived["why"]
    by_a = sorted(lane for lane, w in why.items() if "packages" in w)
    by_b = sorted(lane for lane, w in why.items() if "packages" not in w)
    print(f"dll-lanes: {'FAIL' if findings else 'ok'} -- at {derived['at'][:12]}, "
          f"{len(derived['builds'])} build(s), {len(derived['crates'])} crate(s), "
          f"{sum(map(len, derived['crates'].values()))} file(s) and {len(derived['reached'])} reached; "
          f"{len(derived['lanes'])} of {len(derived['read'])} lane(s) of ci.yml are the DLL's, "
          f"{len(by_a)} by (a) the crates they build, {len(by_b)} by (b) alone the files they judge")
    # Each lane's ground: (a) the DLL crates it builds, (b) the first DLL file it judges and the
    # reading that names it; a lane left out, why.
    print("dll-lanes: (a) -- " + "; ".join(
        f"{lane} {' '.join(why[lane]['packages'][:3])}"
        + (f" (+{len(why[lane]['packages']) - 3})" if len(why[lane]['packages']) > 3 else "")
        + (" opaque" if why[lane].get("opaque") else "") for lane in by_a))
    print("dll-lanes: (b) -- " + "; ".join(
        f"{lane} {why[lane]['example']} (+{why[lane]['files'] - 1}) by {why[lane]['by']} in {why[lane]['text'] or '?'}"
        + (" opaque" if why[lane].get("opaque") else "") for lane in sorted(why) if "files" in why[lane]))
    print("dll-lanes: not the DLL's -- " + ("; ".join(
        f"{lane} {reason}" for lane, reason in sorted(derived["not"].items())) or "none"))
    return 1 if findings else 0


def reached_modules(lib: Path, start: str) -> list[str]:
    """The modules of the reader at `lib` the module `start` reaches, itself among them, sorted: by
    every import statement of each, one in a function too."""
    found: set[str] = set()
    todo = [start]
    while todo:
        name = todo.pop()
        if name in found:
            continue
        found.add(name)
        for node in ast.walk(ast.parse((lib / f"{name}.py").read_text(encoding="utf-8"))):
            named: list[str] = []
            if isinstance(node, ast.Import):
                named = [alias.name for alias in node.names]
            elif isinstance(node, ast.ImportFrom) and node.module and not node.level:
                named = [node.module]
            todo += [n for n in named if (lib / f"{n}.py").is_file()]
    return sorted(found)


#: What imports the modules its arguments name, in the unpacked tree it runs in: one JSON line,
#: {module: how its import failed, or each file of the tree it read that is no module}, of each module
#: whose import did either. A file is said of the first module whose import read it.
IMPORT_READS = """
import json, os, pathlib, sys
tree = pathlib.Path.cwd()
found = {}
def heard(event, args):
    if event != "open" or not args or not isinstance(args[0], (str, bytes, os.PathLike)):
        return
    path = pathlib.Path(os.path.abspath(os.fsdecode(args[0])))
    if path.is_relative_to(tree) and path.suffix not in (".py", ".pyc"):
        found.setdefault(name, []).append("read " + path.relative_to(tree).as_posix())
sys.path.insert(0, str(tree / "scripts" / "lib"))
sys.dont_write_bytecode = True
sys.addaudithook(heard)
for name in sys.argv[1:]:
    try:
        __import__(name)
    except Exception as err:
        found.setdefault(name, []).append("failed: " + repr(err))
print(json.dumps(found))
"""


#: Seconds only a defect of what the selftest waits for lets pass.
HANGS = 300.0


def selftest() -> int:
    """`_selftest` over a planner's store of its own: the default one is the machine's
    (`plan_store.py`), and a selftest reading back what another run kept passes on records it did
    not make."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import plan_store  # noqa: E402

    held = os.environ.get(plan_store.ENV)
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-store-") as own:
        os.environ[plan_store.ENV] = own
        try:
            return _selftest()
        finally:
            if held is None:
                os.environ.pop(plan_store.ENV, None)
            else:
                os.environ[plan_store.ENV] = held


def _selftest() -> int:
    global overlay
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import collections
    import types

    import git_tree  # noqa: E402
    import jobs  # noqa: E402
    import lane_graph  # noqa: E402
    import lane_verdicts  # noqa: E402

    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"dll_lanes selftest: {name} FAILED {detail}")
        cases += 1

    sha, other = "a" * 40, "b" * 40

    # The line of a commit, from what the receipts say of each unit: red if a unit of another lane
    # is taken, a flake is read as a pass, or a DLL lane no unit runs is counted.
    derived = {"lanes": ["C1", "C1cs", "E7", "Q", "Z"],
               "units": {"C1": [["clippy", "Layer C1", False]], "C1cs": [["cost", "Layer C1cs", True]],
                         "E7": [["wine", "a", False], ["wine", "b", False]], "Q": [["q", "Layer Q", False]],
                         "Z": [["z", "Layer Z", False]]}}

    def unit(lane: str, stands: str | None, why: str = "", name: str | None = None, **more) -> dict:
        return {"unit": name or lane, "lane": lane, "digest": f"d-{name or lane}", "stands": stands, "why": why,
                "judged_at": other if stands else "", "plan": [{"name": name or lane}], "unmeasured": 0, "last_ns": 0, **more}

    read_units = [unit("C1", "fail"), unit("C1cs", "pass", name="C1cs:1"), unit("C1cs", None, NOT_RUN, name="C1cs:2"),
                  unit("E7", "flaky"), unit("Q", None, "not measured: no machine"), unit("A", "fail")]
    got = verdict_line(sha, sha, derived, read_units)
    expect("the line of a commit: a fail and a flake red, a pass not, the rest not judged and why",
           got == {"sha": sha, "at": sha, "lanes": derived["lanes"], "jobs": ["clippy", "cost", "q", "wine", "z"],
                   "digests": {n: f"d-{n}" for n in ("C1", "C1cs:1", "C1cs:2", "E7", "Q")},
                   "reds": [{"lane": "C1", "unit": "C1", "job": "clippy", "conclusion": "failure", "judged_at": other},
                            {"lane": "E7", "unit": "E7", "job": "wine", "conclusion": "flaky", "judged_at": other}],
                   "unjudged": [{"lane": "C1cs", "unit": "C1cs:2", "job": "cost", "why": NOT_RUN},
                                {"lane": "Q", "unit": "Q", "job": "q", "why": "not measured: no machine"},
                                {"lane": "Z", "unit": "", "job": "z", "why": NOT_OWED}]}, got)
    expect("a line is counted by its reds and its units not judged, a lane not owed counting nothing",
           (unjudged_count(got), debt(got), judged_any(got)) == (2, 4, True))
    expect("each unit that counts is said by name, with why",
           said_of(got, "pinned", (1.0, 2.0))
           == [f"dll-lanes: {'a' * 12}: pinned, reds 2, not judged 2; derive 1.0 s, receipts 2.0 s",
               f"dll-lanes:   red C1 (failure), judged at {'b' * 12}", f"dll-lanes:   red E7 (flaky), judged at {'b' * 12}",
               "dll-lanes:   not judged C1cs:2 (not run)", "dll-lanes:   not judged Q (not measured: no machine)",
               "dll-lanes:   not owed Z"], said_of(got, "pinned", (1.0, 2.0)))

    # A commit from before the lane declaration: red if its tree is not named as predating it, or
    # its count, which is of nothing, is compared.
    reason = undeclared(types.SimpleNamespace(text=lambda _path: None), sha, "scripts/lib/lanes.toml")
    expect("a tree with no lane declaration predates it",
           reason == f"{sha[:12]} predates the lane declaration (scripts/lib/lanes.toml)", reason)
    expect("a tree with one does not",
           undeclared(types.SimpleNamespace(text=lambda _path: 'schema = "wz-lanes/1"\n'), sha, "x") is None)

    # The pick: the fewest reds and units not judged, fewer than the pinned commit's.
    lanes4 = [f"L{n}" for n in range(4)]
    pin_def = {"lanes": lanes4, "units": {}}

    def line(name: str, stands: str, definition: dict = pin_def) -> dict:
        words = {"p": "pass", "f": "fail", "k": "flaky", "u": None}
        return verdict_line(name * 40, name * 40, definition,
                            [unit(lane, words[w], "" if words[w] else NOT_RUN) for lane, w in zip(definition["lanes"], stands)])

    def picked(lines_: list[dict]) -> tuple[str | None, str]:
        one = pick(lines_, lines_[0]["sha"], [l_["sha"] for l_ in lines_])
        return (one["pick"] or "")[:1], one["because"]

    pin = line("d", "fffp")
    expect("a candidate with a unit not judged wins when its reds and those are fewer than the pin's reds",
           picked([pin, line("e", "fupp")]) == ("e", "reds 1 + not judged 1 < the pinned commit's reds 3 + not judged 0"),
           picked([pin, line("e", "fupp")]))
    expect("a candidate loses when the units not judged bring it to the pin's count",
           picked([pin, line("e", "fuup")]) == ("", "no candidate holds fewer than the pinned commit's reds 3 + not judged 0"),
           picked([pin, line("e", "fuup")]))
    expect("the pinned commit's units not judged count too",
           picked([line("d", "fuuu"), line("e", "fffp")])[0] == "e")
    expect("a flake is a red", picked([line("d", "fppp"), line("e", "kppp")])[0] == "")
    expect("the fewest is picked, and the newest of several that hold as few",
           [picked([pin, line("e", "ffpp"), line("f", "fppp"), line("a", "pupp")])[0],
            picked([pin, line("e", "fpup"), line("f", "ffpp")])[0]] == ["f", "e"])
    expect("a candidate that is the pinned commit is passed by", picked([pin, pin])[0] == ""
           and picked([pin, pin, line("e", "fppp")])[0] == "e")
    expect("a candidate no receipt judges is never picked, though its definition holds fewer units",
           picked([line("d", "uuuu"), line("e", "uuu", {"lanes": lanes4[:3], "units": {}})])[0] == "")
    early = verdict_line("e" * 40, "e" * 40, {"lanes": [], "units": {}, "predates": reason}, [])
    expect("a candidate that predates the declaration is never picked", picked([pin, early])[0] == "")
    expect("a pinned commit that does picks none and says why",
           picked([early, line("f", "pppp")]) == ("", f"the pinned commit cannot be counted: {reason}"))
    # A commit whose declaration the reader refuses: red if it is picked, if as the pinned commit it
    # holds a candidate back, or if its reason is lost from its line or the answer.
    refusal = "policy `p`: its upstream note says zenoh-pico runs `x`"
    broken = verdict_line("b" * 40, "b" * 40, {"lanes": [], "units": {}, "underivable": refusal}, [])
    expect("a commit that cannot be derived keeps the reader's words in its line, and is said with them",
           broken["underivable"] == refusal and debt(broken) == 0
           and said_of(broken, "pinned")[0] == f"dll-lanes: {'b' * 12}: pinned, reds 0, not judged 0, cannot be derived: {refusal}",
           (broken, said_of(broken, "pinned")))
    expect("a candidate that cannot be derived is never picked, and the answer names it with why",
           picked([pin, broken])[0] == ""
           and pick([pin, broken], pin["sha"], [broken["sha"]])["lines"][1]
           == {"sha": "b" * 40, "reds": 0, "unjudged": 0, "underivable": refusal})
    expect("the reading goes on past a candidate that cannot be derived",
           picked([pin, broken, line("e", "fppp")])[0] == "e")
    expect("a pinned commit that cannot be derived moves to a judged candidate, however red, and to none unjudged",
           [picked([broken, line("e", "ffff")]), picked([broken, line("e", "uuuu")])]
           == [("e", f"the pinned commit cannot be derived: {refusal}; reds 4 + not judged 0 are judged"),
               ("", f"the pinned commit cannot be derived: {refusal}; no candidate is judged")],
           [picked([broken, line("e", "ffff")]), picked([broken, line("e", "uuuu")])])
    expect("a lane not owed counts nothing",
           picked([line("d", "fppp"), verdict_line("e" * 40, "e" * 40, pin_def, [unit(n, "pass") for n in lanes4[:3]])])[0] == "e")
    expect("a green pin moves to the newest green candidate alone",
           [picked([line("d", "pppp"), line("e", "pupp"), line("f", "pppp"), line("a", "pppp")]),
            picked([line("d", "pppp"), line("e", "pupp")])]
           == [("f", "the newest green candidate, as the pinned commit is green"),
               ("", "the pinned commit is green and no candidate is")])
    # Red if a candidate is read that cannot hold fewer, or one that could is not.
    taken: list[str] = []
    heard: list[tuple[str, str]] = []

    def lazily(lines_: list[dict]) -> Iterator[dict]:
        for one in lines_:
            taken.append(one["sha"][:1])
            yield one
    answer = pick(lazily([pin, line("e", "fppp"), line("f", "pppp"), line("a", "pppp")]), "d" * 40,
                  [c * 40 for c in "efa"], say=lambda l_, word: heard.append((l_["sha"][:1], word)))
    expect("a candidate that holds none ends the reading",
           answer["pick"] == "f" * 40 and taken == ["d", "e", "f"]
           and heard == [("d", "pinned"), ("e", "qualifies"), ("f", "qualifies")], (answer, taken, heard))
    # Red if a pass whose tests the reader cannot read counts as a red or as judged, or is told
    # from a run bx did not measure by anything but the reading; or if a pinned commit that holds
    # one is compared with a candidate.
    import gate_ledger  # noqa: PLC0415

    unread = {"verdict": "unmeasured", "unread": "its output holds no closing line", "mode": "changed",
              "recorded_ns": 5, "commit": other}
    skipped = {"verdict": "unmeasured", "unmeasured_why": "bx says skipped", "mode": JUDGE_MODE,
               "recorded_ns": 6, "commit": other}
    expect("a unit whose newest receipt is a pass with unread tests is to be judged again",
           [standing_of(r, gate_ledger) for r in ([unread], [{**unread, "mode": JUDGE_MODE}], [unread, skipped])]
           == [{"stands": None, "judged_at": "", "why": REJUDGE, "unmeasured": 0, "last_ns": 0},
               {"stands": None, "judged_at": "", "why": REJUDGE, "unmeasured": 1, "last_ns": 5},
               {"stands": None, "judged_at": "", "why": "not measured: bx says skipped", "unmeasured": 1,
                "last_ns": 6}],
           [standing_of(r, gate_ledger) for r in ([unread], [{**unread, "mode": JUDGE_MODE}], [unread, skipped])])

    def schema_line(name: str, stands: str) -> dict:
        words = {"p": ("pass", ""), "f": ("fail", ""), "s": (None, REJUDGE)}
        return verdict_line(name * 40, name * 40, pin_def,
                            [unit(lane, *words[w]) for lane, w in zip(lanes4, stands)])
    old_pin = schema_line("d", "fsss")
    held_answer = pick([old_pin, schema_line("e", "fppp")], "d" * 40, ["e" * 40])
    expect("a pinned commit with a pass of unread tests holds the decision until it is judged again",
           (held_answer["pick"], held_answer.get("held"), unjudged_count(old_pin), debt(old_pin),
            len(old_pin["rejudge"])) == (None, True, 0, 1, 3)
           and held_answer["because"].startswith("decision held, the pinned commit is being judged again: 3 unit(s)")
           and "to judge again L1" in " ".join(named(old_pin)), (held_answer, old_pin))
    expect("a candidate with a pass of unread tests is passed",
           picked([pin, schema_line("e", "pssp")])[0] == "" and picked([pin, schema_line("e", "pppp")])[0] == "e")
    # Red if a commit's own meaning of a pass is counted, or where it reads a unit otherwise than this
    # reader it is not said, by unit, beside the count.
    def meant(name: str, stands: str, own: str) -> dict:
        words = {"p": "pass", "f": "fail", "u": None}
        return verdict_line(name * 40, name * 40, pin_def,
                            [unit(lane, words[w], "" if words[w] else NOT_RUN, own=words[o])
                             for lane, w, o in zip(lanes4, stands, own)])
    pin_m, cand_m = meant("d", "fffp", "pppp"), meant("e", "fupp", "fupp")
    by_meaning = pick([pin_m, cand_m], "d" * 40, ["e" * 40])
    by_count = pick([pin, line("e", "fupp")], "d" * 40, ["e" * 40])
    unread_m = verdict_line("d" * 40, "d" * 40, {"lanes": ["L0"], "units": {}}, [unit("L0", "pass", own_unread="no reader")])
    expect("a commit's own meaning is said beside the count and moves no decision",
           (by_meaning["pick"], by_meaning["because"]) == (by_count["pick"], by_count["because"])
           and [(u["unit"], u["counted"], u["own"]) for u in by_meaning["pin_meaning"]]
           == [("L0", "fail", "pass"), ("L1", "fail", "pass"), ("L2", "fail", "pass")]
           and by_meaning["lines"][0]["meaning"] == 3 and "meaning" not in cand_m and pin_m["reds"] == pin["reds"]
           and "counted fail here, pass by the commit's own meaning: L0 (not counted)" in named(pin_m)
           and unread_m.get("meaning_unread") == "no reader" and "meaning" not in unread_m,
           (by_meaning, unread_m))
    answer = pick([pin, line("e", "ffup")], "d" * 40, ["e" * 40])
    expect("the answer is the candidate's line, with the pinned commit's reds and units not judged",
           (answer["sha"], answer["pick"], answer["pinned"], answer["pin_reds"], answer["pin_unjudged"], answer["lines"])
           == ("e" * 40, None, "d" * 40, pin["reds"], [], [{"sha": "d" * 40, "reds": 3, "unjudged": 0},
                                                            {"sha": "e" * 40, "reds": 2, "unjudged": 1}])
           and [u["why"] for u in answer["unjudged"]] == [NOT_RUN], answer)

    # Red if the worker count a derivation's process said is lost with its stderr: the flow lane
    # reads that line from the program that runs the derivation.
    expect("a derivation's wz-jobs line is passed on, its other stderr not",
           said_by_derivation("x\nwz-jobs: 8 worker(s), bound by memory; cpus 32\ndll-lanes: y\n")
           == ["wz-jobs: 8 worker(s), bound by memory; cpus 32"])

    # What a run judges: red if a unit a receipt judges is run again, one that cannot be measured is
    # run at every call, or the line given is the one before the run.
    hour = 3600 * 10**9
    twice = unit("Q", None, "not measured: no machine", unmeasured=2, last_ns=100 * hour)
    asked_of = [unit("C1", "pass"), unit("C1cs", "fail"), unit("E7", None, NOT_RUN), twice,
                unit("Z", None, NOT_RUN, plan=[])]

    def names_of(found: tuple[list[dict], list[dict]]) -> list[list[str]]:
        return [[u["unit"] for u in part] for part in found]
    expect("the units no receipt judges run; one not measured twice waits its hours, or runs again when asked",
           [names_of(to_run(asked_of, 101 * hour)), names_of(to_run(asked_of, 107 * hour)),
            names_of(to_run(asked_of, 101 * hour, again=True))]
           == [[["E7"], ["Q"]], [["E7", "Q"], []], [["E7", "Q"], []]], names_of(to_run(asked_of, 101 * hour)))
    states = {"E7": None}
    ran: list[tuple[str, list[str], list[str]]] = []

    def read_fake(sha_: str) -> tuple[dict, list[dict]]:
        units = [unit("C1", "pass"), unit("E7", states["E7"], NOT_RUN)]
        return verdict_line(sha_, sha_, {"lanes": ["C1", "E7"], "units": {}}, units), units

    def run_fake(sha_: str, lanes_: list[str], todo: list[dict]) -> None:
        ran.append((sha_, lanes_, [u["unit"] for u in todo]))
        states["E7"] = "pass"

    def run_refused(_sha: str, _lanes: list[str], _todo: list[dict]) -> None:
        raise Refusal("no bx")
    spoke: list[str] = []
    held_timings = os.environ.get("BX_TIMINGS")
    os.environ["BX_TIMINGS"] = os.devnull
    planned, todo_n = judge(sha, read_fake, None, say=spoke.append)
    refused_line, _ = judge(sha, read_fake, run_refused, say=spoke.append)
    expect("a plan runs nothing and counts what would run; a run that cannot be made leaves its units not judged",
           (unjudged_count(planned), todo_n, unjudged_count(refused_line), ran) == (1, 1, 1, [])
           and any("2 unit(s) of the DLL's lanes: 1 passed, 0 red, 1 to run" in one for one in spoke)
           and f"dll-lanes: {sha[:12]} was not judged: no bx" in spoke, spoke)
    after, _ = judge(sha, read_fake, run_fake, say=spoke.append)
    again_line, again_n = judge(sha, read_fake, run_fake, say=spoke.append)
    if held_timings is None:
        del os.environ["BX_TIMINGS"]
    else:
        os.environ["BX_TIMINGS"] = held_timings
    expect("what no receipt judges runs once, and the line is the one after it",
           ran == [(sha, ["C1", "E7"], ["E7"])] and debt(after) == 0 and (debt(again_line), again_n) == (0, 0), ran)
    expect("a plan says the bx calls its units are run in", any("in 1 bx call(s) of at most" in one for one in spoke), spoke)

    # The calls a run is cut into: red if a call is given more work than its bound, a unit never
    # measured counts as nothing, a unit's plan lines are split, or a long unit takes others along.
    def lined(name: str, *lines_: str) -> dict:
        return {**unit(name, None, NOT_RUN), "plan": [{"name": line_} for line_ in lines_ or (name,)]}
    secs = {"A": 1000.0, "B": 2000.0, "C": None, "BIG": 5000.0, "S.run1": 300.0, "S.run2": 300.0}
    cut = calls_of([lined("A"), lined("B"), lined("C"), lined("BIG"), lined("S", "S.run1", "S.run2")], secs, 3600.0)
    expect("units go in calls of their order up to the bound; one never measured counts as the mean of the measured",
           [[u["unit"] for u in call] for call in cut] == [["A", "B"], ["C"], ["BIG"], ["S"]],
           [[u["unit"] for u in call] for call in cut])
    blind = calls_of([lined(f"U{n}") for n in range(13)], {f"U{n}": None for n in range(13)}, 3600.0)
    expect("with nothing measured a unit counts as a presubmit unit's longest", [len(call) for call in blind] == [12, 1],
           [len(call) for call in blind])

    # A run ended part way: red if a call runs before the one ahead of it kept its receipts, a call
    # runs after one was ended, or the receipts the calls that ended kept are not in the line.
    kept_by: dict[str, str | None] = {"E1": None, "E2": None, "E3": None}
    calls: list[list[str]] = []

    def read_three(sha_: str) -> tuple[dict, list[dict]]:
        units = [unit(name, stands, NOT_RUN if stands is None else "") for name, stands in kept_by.items()]
        return verdict_line(sha_, sha_, {"lanes": list(kept_by), "units": {}}, units), units

    def call_ended(units: list[dict], which: str) -> None:
        calls.append([u["unit"] for u in units])
        if which.startswith("2 "):
            raise Refusal("ended from outside")
        kept_by.update((u["unit"], "pass") for u in units)

    def run_three(_sha: str, _lanes: list[str], todo: list[dict]) -> None:
        run_calls(todo, call_ended, {name: 3000.0 for name in kept_by})
    spoke = []
    os.environ["BX_TIMINGS"] = os.devnull
    ended_line, ended_n = judge(sha, read_three, run_three, say=spoke.append)
    if held_timings is None:
        del os.environ["BX_TIMINGS"]
    else:
        os.environ["BX_TIMINGS"] = held_timings
    expect("a run ended in its second call keeps the first, runs no third, and its line reads what was kept",
           calls == [["E1"], ["E2"]] and ended_n == 3 and unjudged_count(ended_line) == 2
           and [u["unit"] for u in ended_line["unjudged"]] == ["E2", "E3"]
           and f"dll-lanes: {sha[:12]} was not judged: ended from outside" in spoke, (calls, ended_line, spoke))

    # A judging holds the worktree it moves and nothing of the clone: red if a --judge cannot hold its
    # worktree and end while a --follow of the same clone holds another, or a second judging in one
    # worktree holds it beside the first, is not told which judging holds it while it waits, or
    # waits past its bound.
    import threading

    with git_tree.Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        fx.commit({"a.txt": "a\n"})
        linked = Path(tmp) / "linked"
        git(fx.root, "worktree", "add", "-q", "--detach", str(linked))
        # Red by this bound where one waits for the other's worktree; without that fault both come, however late.
        both = threading.Barrier(2, timeout=HANGS)
        ended: list[str] = []

        def hold(tree: Path, mode: str) -> None:
            with tree_held(tree, sha, mode, 0.0, lambda _line: None):
                both.wait()
                ended.append(mode)

        threads = [threading.Thread(target=hold, args=(tree, mode)) for tree, mode in ((fx.root, "follow"), (linked, "judge"))]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        expect("a judge holds its worktree and ends while a follow of the same clone holds another",
               sorted(ended) == ["follow", "judge"], ended)
        now = [0.0]
        heard: list[str] = []

        def tick(secs: float) -> None:
            now[0] += secs

        with tree_held(fx.root, sha, "follow", 0.0, heard.append):
            try:
                with tree_held(fx.root, other, "judge", 130.0, heard.append, clock=lambda: now[0], sleep=tick,
                               every_s=60.0):
                    second = "held"
            except Busy as err:
                second = str(err)
        left = (Path(git(fx.root, "rev-parse", "--absolute-git-dir")) / TREE_LOCK).read_text(encoding="utf-8")
        with tree_held(fx.root, other, "judge", 0.0, heard.append):
            third = "held"
        holder = f"judging pid {os.getpid()} (follow {sha[:12]}) since "
        expect("a judging waiting for a worktree says which judging holds it each minute, and ends past its bound",
               second.startswith(f"the worktree {fx.root} is held by {holder}") and "waited 130 s of 130 s" in second
               and len(heard) == 3 and all(holder in h for h in heard) and third == "held" and left == "",
               (second, heard, left))
    bad_waits = []
    for value in ("x", "-1", "inf", "nan"):
        try:
            wait_of({WAIT_ENV: value}, False)
        except Refusal:
            bad_waits.append(value)
    expect("a judging waits three hours, as its variable says, none with --no-wait; another value is refused",
           (wait_of({}, False), wait_of({WAIT_ENV: "90"}, False), wait_of({WAIT_ENV: "90"}, True))
           == (3 * 3600, 90.0, 0.0) and bad_waits == ["x", "-1", "inf", "nan"], bad_waits)

    # The receipts of a clone, through the store's own reader and writer: red if a digest judged at
    # another commit is not read, a fleet's answer is not kept, or a unit it did not measure is read
    # as judged.
    import gate_ledger  # noqa: E402

    with git_tree.Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        fx.commit({"a.txt": "a\n", "b.txt": "b\n"})
        head = commit_of(fx.root, "HEAD")
        fake_lanes = gate_ledger.FakeDigest(fx.root, {"P": ("D", "a.txt"), "F": ("E", "b.txt"), "U:1": ("D", "a.txt")})
        before = units_at(fx.root, head, fake_lanes)
        expect("a unit with no receipt is not run, and is run by the plan line of its lane",
               [(u["unit"], u["lane"], u["stands"], u["why"]) for u in before]
               == [("P", "P", None, NOT_RUN), ("F", "F", None, NOT_RUN), ("U:1", "U", None, NOT_RUN)]
               and before[2]["plan"] == [{"name": "U:1", "argv": ["run", "U:1"]}], before)
        results, log = Path(tmp) / "results.jsonl", Path(tmp) / "bx.log"
        results.write_text('{"name": "P", "exit": 0}\n{"name": "F", "exit": 1}\n{"name": "U:1", "state": "not-measured"}\n',
                           encoding="utf-8")
        log.write_text("log\n", encoding="utf-8")
        with contextlib.redirect_stdout(io.StringIO()):
            keep_receipts(fx.root, head, fake_lanes, ["P", "F", "U:1"], results, log, "2026-12-11T00:00:00Z")
        fx.commit({"a.txt": "a\n", "b.txt": "b\n", "c.txt": "c\n"})
        later = commit_of(fx.root, "HEAD")
        kept = units_at(fx.root, later, fake_lanes)
        expect("a receipt is read at every commit of its digest, red, green or not measured",
               later != head and [(u["unit"], u["stands"], u["judged_at"]) for u in kept]
               == [("P", "pass", head), ("F", "fail", head), ("U:1", None, "")]
               and kept[2]["why"].startswith("not measured: bx measured no exit status") and kept[2]["unmeasured"] == 1, kept)

        # The worktree a run checks out: red if one that is not its own is moved.
        own, away = Path(tmp) / "own", Path(tmp) / "away"
        git(fx.root, "worktree", "add", "-q", "--detach", str(own), later)
        placed: list[Path] = []
        ready_tree(fx.root, own, head, placed.append)
        expect("the judging's worktree is checked out at the commit, its submodules after it",
               commit_of(own, "HEAD") == head and placed == [checkout_root(own)], placed)

        def refused_by(tree_: Path) -> str:
            try:
                ready_tree(fx.root, tree_, later, placed.append)
            except Refusal as err:
                return str(err)
            return ""
        (own / "a.txt").write_text("mine\n", encoding="utf-8")
        dirty = refused_by(own)
        git(own, "checkout", "-q", "--", "a.txt")
        git(own, "checkout", "-q", "-b", "work")
        branched = refused_by(own)
        git(fx.root, "clone", "-q", str(fx.root), str(away))
        expect("one with changes, one on a branch and one of another clone are refused, and stay as they are",
               "changes of its own" in dirty and "on a branch" in branched and "no worktree of the clone" in refused_by(away)
               and commit_of(own, "HEAD") == head and len(placed) == 1, (dirty, branched))

        # The call of the fleet: red if a unit is not sent, its output is lost, or its status is.
        fake_bx = Path(tmp) / "bx"
        fake_bx.write_text("#!/bin/sh\necho \"$@\"\neval last=\\${$#}\ncat \"$last\"\nexit 7\n", encoding="utf-8")
        fake_bx.chmod(0o755)
        sent = Path(tmp) / "units.jsonl"
        sent.write_text('{"name":"P"}\n', encoding="utf-8")
        with contextlib.redirect_stderr(io.StringIO()) as echoed:
            status = bx_run(own, sent, results, log, bx=str(fake_bx))
        expect("the units go to one bx --checks ci call, its output said and kept",
               status == 7 and log.read_text(encoding="utf-8")
               == f"--checks ci --orphan cancel --show-passing --results {results} -- cat {sent}\n" + '{"name":"P"}\n'
               and echoed.getvalue() == log.read_text(encoding="utf-8"), (status, log.read_text(encoding="utf-8")))
    expect("a run's reservation is its own, in place of inside this process's",
           (HELD_ENV in apart({HELD_ENV: "1", "x": "y"}), apart({"x": "y"})) == (INSIDE, {"x": "y"}))

    # The DLL's crates, from a fake tree's manifests and lock.
    files = {
        "crates/Cargo.toml": '[workspace]\nresolver = "2"\nmembers = ["lib", "abi", "extra", "other"]\n',
        "crates/lib/Cargo.toml": ('[package]\nname = "lib"\nversion = "0.1.0"\n\n[lib]\ntest = false\n\n'
                                  '[dependencies]\nabi = { package = "abi", path = "../abi", default-features = false }\n'),
        "crates/lib/src/lib.rs": "pub use abi::*;\n",
        "crates/abi/Cargo.toml": ('[package]\nname = "abi"\nversion = "0.1.0"\n\n[dependencies]\n'
                                  'extra = { path = "../extra", optional = true }\n\n'
                                  '[features]\ndefault = ["ext"]\nos = []\next = ["dep:extra"]\n'),
        "crates/abi/src/lib.rs": 'include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/gen.rs"));\n',
        "crates/abi/tests/t.rs": "#[test]\nfn t() {}\n",
        "crates/extra/Cargo.toml": '[package]\nname = "extra"\nversion = "0.1.0"\n',
        "crates/extra/src/lib.rs": "pub fn e() {}\n",
        "crates/other/Cargo.toml": '[package]\nname = "other"\nversion = "0.1.0"\n\n[dependencies]\nabi = { path = "../abi" }\n',
        "crates/other/src/lib.rs": "pub fn o() {}\n",
        "crates/Cargo.lock": ("version = 3\n\n"
                              '[[package]]\nname = "abi"\nversion = "0.1.0"\ndependencies = [\n "extra",\n]\n\n'
                              '[[package]]\nname = "extra"\nversion = "0.1.0"\n\n'
                              '[[package]]\nname = "lib"\nversion = "0.1.0"\ndependencies = [\n "abi",\n]\n\n'
                              '[[package]]\nname = "other"\nversion = "0.1.0"\ndependencies = [\n "abi",\n]\n'),
        "out/gen.rs": "pub fn g() {}\n",
        "README.md": "fixture\n",
    }
    stores = (lane_graph.SCAN_STORE, lane_graph.SPACES_STORE)
    lane_graph.SCAN_STORE = lane_graph.SPACES_STORE = None
    try:
        tree = git_tree.MemoryTree(files, {})
        spaces = lane_graph.workspaces(tree)
        (space, key), = lane_graph.resolve(spaces, "lib")
        crates, reached, _links, places = dll_files(lane_graph, tree, spaces, space, key, [["os"]], "abi")
        expect("the crates' directories", places == ["crates/abi", "crates/lib"], places)
        expect("the closure of a build without the optional feature: the library and the ABI crate",
               sorted(crates) == ["abi", "lib"], sorted(crates))
        expect("a crate's tests are no file of the DLL", "crates/abi/tests/t.rs" not in crates["abi"]
               and "crates/abi/src/lib.rs" in crates["abi"], crates)
        expect("what a source names outside every package is reached", reached == ["out/gen.rs"], reached)
        crates, _, _, _ = dll_files(lane_graph, tree, spaces, space, key, [["os"], ["os", "ext"]], "abi")
        expect("each build's closure is the DLL's", sorted(crates) == ["abi", "extra", "lib"], sorted(crates))

        # A lane's ground: (a) a crate of the DLL it builds, (b) a file of the DLL it judges.
        crates, reached, _links, places = dll_files(lane_graph, tree, spaces, space, key, [["os"]], "abi")
        (_, other), = lane_graph.resolve(spaces, "other")
        expect("the tree's own packages an analysis builds, by name",
               built_names(spaces, {"build:crates": [key, other], "build:nowhere": ["x"], "named:a": []})
               == {"lib", "other"})
        reading = [["scripts/x.sh", ""]]
        expect("a lane that builds a crate of the DLL is the DLL's by (a)",
               ground({"lib", "other"}, {}, crates, reached) == {"packages": ["lib"]})
        expect("a lane that builds no crate of the DLL and judges none of its files is not the DLL's",
               ground({"other"}, {"crates/other/src/lib.rs": ["named:crates/other", ""]}, crates, reached) == {})
        judged = judged_files(tree, {"named:crates/abi": reading, "named:README.md": reading,
                                     "named:crates/lib/Cargo.toml": reading, "glob:out/*.rs": [],
                                     "named:crates": reading, "named:": reading,
                                     "build:crates": [key], "graph": reading},
                              set(), lane_graph.graph_file, places)
        expect("a lane judges the files it names, under a directory in a crate or none, its globs'; no manifest",
               judged == {"crates/abi/src/lib.rs": ["named:crates/abi", "scripts/x.sh"],
                          "crates/abi/tests/t.rs": ["named:crates/abi", "scripts/x.sh"],
                          "README.md": ["named:README.md", "scripts/x.sh"], "out/gen.rs": ["glob:out/*.rs", ""]}, judged)
        expect("a lane that judges a file of the DLL is the DLL's by (b), a generated source it reaches too",
               ground(set(), judged, crates, reached)
               == {"files": 2, "example": "crates/abi/src/lib.rs", "by": "named:crates/abi", "text": "scripts/x.sh"},
               ground(set(), judged, crates, reached))
        expect("a lane that reads only a manifest of the DLL is not the DLL's",
               ground(set(), judged_files(tree, {"named:crates/abi/Cargo.toml": reading}, set(),
                                          lane_graph.graph_file, places), crates, reached) == {})
        expect("a reading every lane has judges nothing",
               judged_files(tree, {"named:crates/abi": reading, "named:out": reading}, {"named:crates/abi", "named:out"},
                            lane_graph.graph_file, places) == {})
    finally:
        lane_graph.SCAN_STORE, lane_graph.SPACES_STORE = stores

    # The jobs and steps that run each lane, from a fake workflow.
    doc = {"jobs": {
        "plan": {"name": "plan", "runs-on": "ubuntu-22.04", "steps": [{"run": "true"}]},
        "ci": {"name": "validate", "runs-on": "ubuntu-22.04", "steps": [
            {"name": "Layer C1", "run": "bash scripts/run-ci.sh --layer C1"},
            {"name": "prepare", "run": "true"}]},
        "cost": {"name": "cost (shard ${{ matrix.shard }})", "runs-on": "ubuntu-22.04",
                 "strategy": {"matrix": {"shard": "${{ fromJSON(needs.plan.outputs.matrices).cost }}"}},
                 "steps": [{"name": "Layer C1cs", "run": "bash scripts/run-ci.sh --layer C1cs"}]},
        "solo": {"name": "solo", "runs-on": "ubuntu-22.04", "steps": [{"run": "true"}]},
    }}
    got_steps = lane_steps(lane_verdicts.units(WORKFLOW, doc))
    expect("each lane step with its job's name, the plan's matrix kept as written",
           got_steps == {"C1": [["validate", "Layer C1", False]],
                         "C1cs": [["cost (shard ${{ matrix.shard }})", "Layer C1cs", True]]}, got_steps)

    # The builds of the DLL: every host profile and both arms', once each.
    class FakeRefusal(Exception):
        pass

    def resolve_build(_decl, option, name):
        if name == "bad":
            raise FakeRefusal("does not resolve")
        return {"features": [f"{name}-f", "os-host"], "option": option}

    pwp = types.SimpleNamespace(RELEASE_PROFILES=("rel", "rel-st"), THREAD_ARMS={"rel-st": "rel", "all-st": "all"},
                                resolve_build=resolve_build, library_features=lambda f, _t: list(f), Refusal=FakeRefusal)
    wzc = types.SimpleNamespace(load_decl=lambda: {}, manifest_features=lambda _p: {}, MANIFESTS={"pico": None})
    built = shipped_builds(pwp, wzc)
    expect("the builds are the host profiles and both arms' profiles, each once",
           [p for p, _ in built] == ["rel", "rel-st", "all-st", "all"] and built[0][1] == ["rel-f", "os-host"], built)
    pwp.RELEASE_PROFILES = ("rel", "bad")
    try:
        shipped_builds(pwp, wzc)
        expect("a profile that does not resolve refuses the derivation", False)
    except Refusal as err:
        expect("a profile that does not resolve refuses the derivation", "bad" in str(err), err)
    import wz_config  # noqa: E402

    try:
        wz_config.decl_of({"schema_version": 0})
        refused_by = ""
    except wz_config.DeclarationRefused as err:
        refused_by = str(err)
    expect("the reader's verdict on a declaration is a DeclarationRefused, a ValueError",
           issubclass(wz_config.DeclarationRefused, ValueError) and "schema_version is 0" in refused_by, refused_by)

    # A derivation is kept by its key and read back; a record that is not one is made again, and
    # a directory that cannot be written keeps nothing and answers all the same.
    made: list[str] = []

    def make() -> dict:
        made.append("x")
        return {"schema": SCHEMA, "lanes": ["C1"], "at": "a" * 40}

    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        kept = Path(tmp) / "cache"
        first = cached(kept, "t-s", make)
        second = cached(kept, "t-s", make)
        expect("a derivation is made once and read back", first == (make(), False) and second == (make(), True)
               and len(made) == 3 and sorted(p.name for p in kept.iterdir()) == ["t-s.json"], (first, second, made))
        (kept / "t-s.json").write_text("{not json", encoding="utf-8")
        expect("a record that does not read back is made again", cached(kept, "t-s", make)[1] is False
               and cached(kept, "t-s", make)[1] is True)
        (kept / "t-o.json").write_text(json.dumps({"schema": "other/1"}), encoding="utf-8")
        expect("a record of another schema is made again", cached(kept, "t-o", make) == (make(), False))
        blocked = Path(tmp) / "file"
        blocked.write_text("", encoding="utf-8")
        expect("a cache that cannot be written answers all the same",
               cached(blocked / "cache", "t-s", make) == (make(), False) and cached(None, "t-s", make)[1] is False)


    # --check's readings are kept by the commit's tree and the reader (`check_key`): red if a commit
    # of a tree read already is read again, one of another tree or read by another reader takes
    # the kept readings, or readings whose projection failed are kept.
    with git_tree.Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        c_one = fx.commit({"a.txt": "a\n"})
        c_two = fx.commit({"a.txt": "b\n"})
        c_back = fx.commit({"a.txt": "a\n"})
        lib_a, lib_b = Path(tmp) / "lib-a", Path(tmp) / "lib-b"
        for lib_, text in ((lib_a, "A = 1\n"), (lib_b, "A = 2\n")):
            lib_.mkdir()
            (lib_ / "m.py").write_text(text, encoding="utf-8")
        c_made: list[str] = []

        def c_make(at: str, projected: bool = True) -> Callable[[], dict]:
            def make_() -> dict:
                c_made.append(at)
                return {"schema": SCHEMA, "derived": {"at": at}, "asked": {}, "projected": {"at": at} if projected else None,
                        "refused": None if projected else "no"}
            return make_

        c_kept = Path(tmp) / "kept"
        c_said = [checked(fx.root, c, c_make(c), c_kept, lib_)[1]
                  for c, lib_ in ((c_one, lib_a), (c_back, lib_a), (c_two, lib_a), (c_one, lib_b))]
        c_failed = [checked(fx.root, c_two, c_make(c_two, False), c_kept, lib_b)[1] for _ in range(2)]
        expect("a check's readings are kept by the commit's tree and the reader, and not where they failed",
               c_said == [False, True, False, False] and c_made == [c_one, c_two, c_one, c_two, c_two]
               and c_failed == [False, False], (c_said, c_made, c_failed))

    # A derivation is kept by the commit's projection (`derive_inputs`): red if a commit that moves
    # only the bytes of a path no derivation reads is derived again, or one that moves a read path
    # is not; `at` is each commit asked.
    with git_tree.Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        p_first = fx.commit({"crates/a/Cargo.toml": "[package]\n", "docs/n.md": "one\n"})
        p_docs = fx.commit({"docs/n.md": "two\n"})
        p_crate = fx.commit({"crates/a/src/lib.rs": "fn b() {}\n"})
        p_runs: list[str] = []

        def p_make(_root: Path, at: str, *_rest: object) -> dict:
            p_runs.append(at)
            return {"schema": SCHEMA, "lanes": [], "at": at}

        p_said = [derivation(fx.root, c, {}, make=p_make, directory=Path(tmp)) for c in (p_first, p_docs, p_crate)]
        expect("a commit that moves only what no derivation reads is not derived again",
               p_runs == [p_first, p_crate] and [s["at"] for s in p_said] == [p_first, p_docs, p_crate], p_runs)
        # Red if a read outside the declaration, or a file of the commit opened outside it, is not
        # found, or a declared read, a listing or a name that is no file of the commit is.
        p_out = outside(fx.root, p_crate, {"read": ["crates/a/src/lib.rs", "docs/n.md"], "glob": ["docs/*.md"],
                                            "under": [""], "opened": ["docs/n.md", "abi", "crates/a/Cargo.toml"]})
        expect("what a derivation asked outside the declaration is found, and only that",
               p_out == {"read": ["docs/n.md"]}, p_out)
        p_key, p_proj = derivation_key(fx.root, p_first)
        expect("the key is the projection's tree and the running reader's hash (--key)",
               p_key == f"{p_proj.tree}-{reader_hash(running_lib())[:16]}"
               and p_key == derivation_key(fx.root, p_docs)[0] != derivation_key(fx.root, p_crate)[0], p_key)

    # A commit is read by the running reader: red if an old tree's own code is kept, or its data is not.
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        old = Path(tmp) / "old"
        (old / "scripts" / "lib").mkdir(parents=True)
        (old / "scripts" / "lib" / "lanes.toml").write_text("old\n", encoding="utf-8")
        (old / "README.md").write_text("old\n", encoding="utf-8")
        git(old, "init", "-q")
        git(old, "add", "-A")
        git(old, "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", "-c", "user.name=s",
            "-c", "user.email=s@s", "commit", "-q", "-m", "old")
        past = commit_of(old, "HEAD")
        unpacked = Path(tmp) / "tree"
        unpacked.mkdir()
        unpack(old, past, unpacked)
        written = overlay(running_lib(), unpacked)
        expect("an old tree is read by the running reader, its own data kept",
               written == len(reader_files(running_lib())) + len(READER_TABLES) and (unpacked / SELF).is_file()
               and all((unpacked / t).read_bytes() == (running_lib().parents[1] / t).read_bytes() for t in READER_TABLES)
               and (unpacked / "scripts" / "lib" / "lanes.toml").read_text(encoding="utf-8") == "old\n")
    # A commit is derived by a reader younger than it, whose modules are imported in the commit's tree:
    # red if one a derivation reaches reads a file of the tree as it is imported, for the tree of a
    # commit older than the file does not hold it, but one of the reader's own tables, which it brings; or if a table
    # named here is read by none. The commit here is older than every file of wz, so
    # its derivation ends where the derivation itself first reads one, the build declaration.
    with git_tree.Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        eldest = fx.commit({"README.md": "eldest\n"})
        try:
            derive_at(fx.root, eldest)
            ended = "derived"
        except Refusal as err:
            ended = str(err)
        expect("a commit older than every file of wz ends at its build declaration, every module imported",
               f"the DLL's builds at {eldest}: " in ended and "wz-config.toml" in ended, ended)
        eldest_tree = Path(tmp) / "tree"
        eldest_tree.mkdir()
        unpack(fx.root, eldest, eldest_tree)
        overlay(running_lib(), eldest_tree)
        reached = reached_modules(running_lib(), Path(SELF).stem)
        status, stdout, stderr = run_whole([sys.executable, "-I", "-c", IMPORT_READS, *reached], eldest_tree, _git_env())
        import_reads = json.loads(stdout) if status == 0 else {"": stderr}
        expect("no module a derivation reaches reads a file of the tree as it is imported but the reader's own tables",
               {"pico_windows_package", "lane_digest", "wz_package"} <= set(reached)
               and {w for said_ in import_reads.values() for w in said_} == {f"read {t}" for t in READER_TABLES}, import_reads)
    # A unit's digest at a commit, its receipts' key, is the commit's own reader's: red if the running
    # reader's lane_digest keys a commit another wrote the receipts of, a unit that reader cannot
    # digest is given a digest or run, or a reader that cannot run is read as giving one.
    fake = ("class DigestError(RuntimeError):\n    pass\n\n\n"
            "def digest(root, rev, unit):\n    if unit == 'X':\n        raise DigestError('no X here')\n"
            "    return '{mark}-' + unit + '-' + rev[:7]\n")
    with git_tree.Fixture() as fx:
        first = fx.commit({"scripts/lib/lane_digest.py": fake.format(mark="old")})
        second = fx.commit({"scripts/lib/lane_digest.py": fake.format(mark="new")})
        broken = fx.commit({"scripts/lib/lane_digest.py": "raise SystemExit(3)\n"})
        expect("a commit's units are digested by its own reader, each, and a refusal is said",
               own_digests(fx.root, first, ["L", "X"]) == {"L": f"old-L-{first[:7]}", "X": {"error": "no X here"}}
               and own_digests(fx.root, second, ["L"]) == {"L": f"new-L-{second[:7]}"}
               and own_digests(fx.root, broken, []) == {})
        # Red if the reader a commit holds is run without the table it reads of its own checkout outside `scripts`, or is
        # named alike when that table alone moved.
        reads_table = ("import pathlib\n\nTABLE = pathlib.Path('" + TABLES_APART[0] + "').read_text()\n\n\n"
                       "def digest(root, rev, unit):\n    return TABLE.strip() + '-' + unit\n")
        tabled = fx.commit({"scripts/lib/lane_digest.py": reads_table, TABLES_APART[0]: "one\n"})
        retabled = fx.commit({TABLES_APART[0]: "two\n"})
        expect("a commit's own reader is run beside its own table, and one of another table is another reader",
               own_digests(fx.root, tabled, ["L"]) == {"L": "one-L"} and own_digests(fx.root, retabled, ["L"]) == {"L": "two-L"}
               and len({reader_tree(fx.root, c) for c in (first, tabled, retabled)}) == 3)
        # Red if the provider's own reading of a tree's lanes reaches for what the reader's adapter does not hold.
        try:
            provider_of(fx.root, ["L"]).lanes(first)
            laneless = "read"
        except gate_ledger.LedgerError as err:
            laneless = str(err)
        expect("a tree with no dispatch script is refused by the lane reader's own sentence", "scripts/run-ci.sh is not in the tree" in laneless, laneless)
        provider = provider_of(fx.root, ["L"])
        provider.lanes = lambda rev, **_kw: [{"id": "L", "class": "D", "unit": {"name": "L"}},
                                              {"id": "X", "class": "D", "unit": {"name": "X"}}]
        said = []
        for rev, unit_id in ((first, "L"), (second, "L"), (first, "X"), (broken, "L")):
            try:
                said.append(provider.digest(rev, unit_id))
            except gate_ledger.LedgerError as err:
                said.append(str(err))
        try:
            provider.digest(first, "L", decls_from=second)
            crossed = "read"
        except gate_ledger.LedgerError as err:
            crossed = str(err)
        expect("the units' provider keys each commit by its own reader, and no unit by another declaration",
               said[:2] == [f"old-L-{first[:7]}", f"new-L-{second[:7]}"] and "no X here" in said[2]
               and "could not run (3)" in said[3] and "own reader cannot digest L" in said[3]
               and "that commit's declaration" in crossed, (said, crossed))
        # Red if a commit's own digests are not kept by its reader, commit, unit and machine, so a
        # later reading runs that reader again; if a reader that could not run is kept as an
        # answer; or if a commit whose reader is the running one is given a reader of its own.
        spawned: list[str] = []
        real_own, real_running, real_digest = own_digests, running_reader, gate_ledger.LaneDigest.digest

        def counted_own(root_: Path, commit_: str, ids_: list[str]) -> dict[str, object]:
            spawned.append(commit_)
            return real_own(root_, commit_, ids_)

        kept_said: list[str] = []
        here_kept: list[str] = []
        globals()["own_digests"] = counted_own
        try:
            again = provider_of(fx.root, ["L"])
            again.lanes = provider.lanes
            for rev, unit_id in ((first, "L"), (second, "L"), (first, "X"), (broken, "L")):
                try:
                    kept_said.append(again.digest(rev, unit_id))
                except gate_ledger.LedgerError as err:
                    kept_said.append(str(err))
            globals()["running_reader"] = lambda: reader_tree(fx.root, second)
            here = provider_of(fx.root, ["L"])
            here.lanes = provider.lanes
            here.keep = lambda: here_kept.append("kept")
            gate_ledger.LaneDigest.digest = lambda _self, rev, unit_id, decls_from=None: f"here-{unit_id}-{rev[:7]}"
            here_said = [here.digest(second, "L"), here.digest(second, "X")]
        finally:
            globals()["own_digests"], globals()["running_reader"] = real_own, real_running
            gate_ledger.LaneDigest.digest = real_digest
        expect("a commit's own digests are read back by a later reading; its own reader runs only where none is kept",
               kept_said[:3] == said[:3] and "could not run (3)" in kept_said[3] and spawned == [broken]
               and here_said == [f"here-L-{second[:7]}", f"here-X-{second[:7]}"] and here_kept == ["kept"]
               and all(p.is_file() for c in (first, second) for p in again._files(reader_tree(fx.root, c), c, ["L", "X"]).values())
               and not any(p.exists() for p in again._files(reader_tree(fx.root, broken), broken, ["L"]).values()),
               (kept_said, spawned, here_said, here_kept))
        fake_ledger = ("def receipts(root, unit, digest):\n"
                       "    return [{'verdict': 'fail' if unit == 'L' else 'pass', 'digest': digest}]\n\n\n"
                       "def verdicts_of(recs):\n    return [r['verdict'] for r in recs]\n\n\n"
                       "def standing(verdicts):\n    return verdicts[-1] if verdicts else None\n")
        meaning_at = fx.commit({"scripts/lib/gate_ledger.py": fake_ledger})
        try:
            no_reader = own_standings(fx.root, first, [("L", "d1")])
        except Refusal as err:
            no_reader = str(err)
        expect("a commit's own receipts reader reads each unit's standing, and one that cannot run is said",
               own_standings(fx.root, meaning_at, [("L", "d1"), ("M", "d2")]) == {"L": "fail", "M": "pass"}
               and own_standings(fx.root, first, []) == {} and "could not run" in str(no_reader), no_reader)
        unkeyed = units_at(fx.root, first, provider)
        expect("a unit its commit's own reader cannot digest is not judged and not run",
               [(u["unit"], u["stands"], u["plan"], u["why"].split(":")[0]) for u in unkeyed if u["unit"] == "X"]
               == [("X", None, [], UNKEYED)], unkeyed)
    read_by = reader(Path("."), None, lambda _root, rev, _memo: {"lanes": ["C1"], "units": {}, "at": rev},
                     lambda _root, sha_, lanes_: [unit("C1", "pass")], spent := {})
    expect("each commit is read by its own tree's lanes, and timed",
           [read_by(s_)[0]["at"] for s_ in (sha, other)] == [sha, other] and list(spent) == [sha, other]
           and all(min(v) >= 0 for v in spent.values()), spent)
    read_by = reader(Path("."), "w" * 40, lambda _root, rev, _memo: {"lanes": [], "units": {}, "predates": reason}, None)
    expect("a commit whose lanes cannot be read asks for no unit, read by the commit asked for",
           read_by(sha)[0] == {"sha": sha, "at": "w" * 40, "lanes": [], "jobs": [], "digests": {}, "reds": [], "unjudged": [],
                               "predates": reason})
    expect("the reader's hash moves with any module of it", len(reader_hash(running_lib())) == 64)

    # A lane named by `--lane` is read of the commit's own declaration and of every hosted workflow:
    # red if a nightly lane's job is lost, a lane the declaration does not hold is judged, a lane
    # not asked is taken in, or a commit without a declaration is read as naming none.
    def step(name: str, lane: str) -> dict:
        return {"name": name, "run": f"bash scripts/run-ci.sh --layer {lane}"}

    with git_tree.Fixture() as fx:
        bare = fx.commit({"a.txt": "a\n"})
        at = fx.commit({
            "scripts/lib/lanes.toml": 'schema = "wz-lanes/7"\n[[lane]]\nid = "FM"\n[[lane]]\nid = "C1"\n'
                                      '[[lane]]\nid = "Q"\n',
            ".github/workflows/ci.yml": json.dumps({"jobs": {"clippy": {"steps": [step("Layer C1", "C1")]},
                                                             "q": {"steps": [step("Layer Q", "Q")]}}}),
            ".github/workflows/nightly.yml": json.dumps({"jobs": {"formal-models": {
                "name": "formal models", "strategy": {"matrix": {"shard": [0, 1, 2]}},
                "steps": [step("Layer FM", "FM")]}}})})
        named_ = named_lanes(fx.root, at, ["FM", "C1", "FM"])
        expect("the named lanes, each once, with the job of the workflow that runs it",
               named_["lanes"] == ["FM", "C1"] and set(named_["units"]) == {"FM", "C1"}
               and {s[0] for s in named_["units"]["FM"]} == {"formal models (0)", "formal models (1)",
                                                             "formal models (2)"}
               and named_["units"]["C1"] == [["clippy", "Layer C1", False]], named_)
        line = verdict_line(at, at, named_, [unit("FM", "pass", name="FM:root.WzApi.WzApi_samples.cfg"),
                                             unit("Q", "fail")])
        expect("a named nightly lane is judged by its receipts, and a lane not named counts nothing",
               line["lanes"] == ["FM", "C1"] and not line["reds"]
               and [u["lane"] for u in line["unjudged"]] == ["C1"] and "formal models (1)" in line["jobs"], line)
        for rev, lanes, says in [(at, ["FM", "Z9"], "Z9 of --lane are not declared"),
                                 (bare, ["FM"], "predates the lane declaration")]:
            try:
                named_lanes(fx.root, rev, lanes)
                refused = ""
            except Refusal as err:
                refused = str(err)
            expect(f"--lane refuses {lanes} at {rev[:7]}", says in refused, refused)
    expect("--judge --plan names the lanes it plans",
           "unit(s) of lane(s) FM:" in plan_said(sha, [], [], [], "lane(s) FM")[0],
           plan_said(sha, [], [], [], "lane(s) FM"))
    for argv, says in [(["--lanes", "--lane", "FM"], "--lane names the lanes"),
                       (["--reds", sha, "--lane", "FM", "--at", "HEAD"], "--at the DLL's of another"),
                       (["--judge", sha, "--plan", "--lane", "F-M"], "not 'F-M'")]:
        err_out = io.StringIO()
        with contextlib.redirect_stderr(err_out):
            status = main(argv)
        expect(f"{argv} is a usage error", status == USAGE and says in err_out.getvalue(),
               (status, err_out.getvalue()))

    # What a fork of a derivation asks is asked by the derivation. Red if a fork's read, or its open
    # of a file of the tree, is kept in that fork alone.
    with git_tree.Fixture() as fx:
        at = fx.commit({"a.txt": "a\n", "b.txt": "b\n"})

        def asks(which: int) -> bool:
            tree = git_tree.GitTree(fx.root, at)
            opened = (running_lib().parents[1] / "README.md").read_text(encoding="utf-8")
            return bool(opened and tree.read("ab"[which] + ".txt"))

        def forks(_root: Path, _rev: str) -> dict:
            return {"made": jobs.forked(asks, 0, 2, 2)[0]}

        forked, asked = recorded(fx.root, at, forks)
    expect("what a fork of a derivation reads is recorded",
           asked["read"] == ["a.txt", "b.txt"] and [v for v, _, _ in forked["made"].values()] == [True, True],
           (asked, forked))
    expect("what a fork of a derivation opens is recorded", "README.md" in asked["opened"], asked)

    # A derivation that is killed is a refusal at once, though a worker it left runs on with its
    # output, and that worker ends too: red if the answer waits for the last holder of the output.
    killed = (
        "import os, signal, sys, time\n"
        "open(os.environ['WZ_SELFTEST_SAYS'], 'w').write(' '.join(sys.argv[1:]))\n"
        "pid = os.fork()\n"
        "if pid == 0:\n    time.sleep(120)\n    open(os.environ['WZ_SELFTEST_SAYS'] + '.outlived', 'w').close()\n    os._exit(0)\n"
        "open(os.environ['WZ_SELFTEST_SAYS'], 'a').write(f'\\n{pid}')\n"
        "print('some', file=sys.stderr, flush=True)\n"
        "os.kill(os.getpid(), signal.SIGKILL)\n")
    held_overlay = overlay
    with git_tree.Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        at = fx.commit({"a.txt": "a\n"})
        says = Path(tmp) / "says"

        def fake_overlay(_lib: Path, tree: Path) -> int:
            (tree / SELF).parent.mkdir(parents=True)
            (tree / SELF).write_text(killed, encoding="utf-8")
            return 1

        overlay = fake_overlay
        os.environ["WZ_SELFTEST_SAYS"] = str(says)
        try:
            derive_at(fx.root, at)
            refused_as = "nothing"
        except Refusal as err:
            refused_as = str(err)
        finally:
            overlay = held_overlay
            del os.environ["WZ_SELFTEST_SAYS"]
        told, left = says.read_text(encoding="utf-8").split("\n")
        gone, until = False, time.monotonic() + HANGS
        while not gone and time.monotonic() < until:
            # One killed and not yet reaped has no command line.
            try:
                gone = not (Path("/proc") / left / "cmdline").read_bytes()
            except OSError:
                gone = True
            time.sleep(0.02)
        outlived = says.with_name("says.outlived").exists()
    expect("a derivation that dies is refused at once, what it left running ended with it",
           "failed (-9)" in refused_as and "some" in refused_as and gone and not outlived, (refused_as, gone, outlived))
    # A derivation reads the commit's declaration as it stands: red if its process, and so what it
    # calls and starts, is not told that another reader judges it.
    told_env = (f"import json, os\nprint(json.dumps({{'schema': {SCHEMA!r}, "
                f"'unjudged': os.environ.get({DECL_UNJUDGED_ENV!r})}}))\n")
    with git_tree.Fixture() as fx:
        at = fx.commit({"a.txt": "a\n"})

        def env_overlay(_lib: Path, tree: Path) -> int:
            (tree / SELF).parent.mkdir(parents=True, exist_ok=True)
            (tree / SELF).write_text(told_env, encoding="utf-8")
            return 1

        overlay = env_overlay
        try:
            env_said = derive_at(fx.root, at).get("unjudged")
        finally:
            overlay = held_overlay
    expect("a derivation's process reads the declaration unjudged, by wz_config's own switch",
           env_said == "1" and DECL_UNJUDGED_ENV == wz_config.UNJUDGED_ENV, env_said)
    traced = subprocess.run(
        [sys.executable, "-c", "import sys; sys.path.insert(0, sys.argv[1]); import dll_lanes, os, pathlib; "
         "print(dll_lanes.run_whole(['sh', '-c', 'echo lines >&2'], pathlib.Path('/'), os.environ))", str(running_lib())],
        capture_output=True, text=True, env={**os.environ, SITES_ENV: "1"})
    expect("a traced part's lines are written as it writes them, not held for this process to say",
           (traced.stdout, traced.stderr) == ("(0, '', '')\n", "lines\n"), (traced.stdout, traced.stderr))
    expect("a derivation is told the process it ends with", f"--parent {os.getpid()}" in told, told)
    # Red if a derivation does not ask to end with that process: one that is gone already ends it.
    orphan = subprocess.run([sys.executable, __file__, "--derive", sha, "--root", "/nonexistent", "--parent", "1"],
                            capture_output=True, text=True)
    expect("a derivation whose reader is gone ends", (orphan.returncode, orphan.stderr) == (1, ""),
           (orphan.returncode, orphan.stderr[-300:]))

    # A commit's declaration is judged by the commit's own reader, in its projection: red if the
    # running reader's rules judge it, its own reader's refusal is lost or reworded, or a reader that
    # fails is taken for a refusal.
    def refuses(words: str) -> str:
        return ("class DeclarationRefused(ValueError):\n    pass\n\n\ndef load_decl():\n"
                f"    raise DeclarationRefused({words!r})\n")
    own_readers = [None, "def load_decl():\n    return {}\n", refuses("policy `p`: its own rule refuses it"),
                   "def load_decl():\n    raise ValueError('an older reader refuses it')\n",
                   "class DeclarationRefused(ValueError):\n    pass\n\n\ndef load_decl():\n"
                   "    raise KeyError('a fault of the reader')\n"]
    verdicts: list[str] = []
    with git_tree.Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        for n, own in enumerate(own_readers):
            # The running reader refuses this declaration: it states no section it requires.
            at = fx.commit({"deploy/wz-config.toml": f"schema_version = {n}\n", **({OWN_JUDGE: own} if own else {})})
            try:
                verdicts.append(repr(own_verdict(fx.root, at, derivation_key(fx.root, at)[1], Path(tmp))))
            except Refusal as err:
                verdicts.append(f"Refusal: {err}")
    expect("a declaration is judged by its commit's own reader alone, a refusal in that reader's words",
           verdicts[:4] == ["None", "None", "'policy `p`: its own rule refuses it'", "'an older reader refuses it'"]
           and verdicts[4].startswith("Refusal: the reader of ") and "a fault of the reader" in verdicts[4], verdicts)

    # --follow over commits whose own reader refuses their declaration: red if the pick ends with
    # exit 2 and no line, in place of answering with each commit and its reader's words.
    pin_words, tip_words = "policy `p`: the pinned commit's own rule refuses it", "policy `q`: the tip's own rule"
    held_cache, here_cwd = os.environ.get("XDG_CACHE_HOME"), Path.cwd()
    said_out, said_err = io.StringIO(), io.StringIO()
    with git_tree.Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        refused_pin = fx.commit({"deploy/wz-config.toml": "schema_version = 0\n", OWN_JUDGE: refuses(pin_words)})
        refused_tip = fx.commit({OWN_JUDGE: refuses(tip_words)})
        git(fx.root, "branch", "-M", "main")
        git(fx.root, "remote", "add", "origin", str(fx.root))
        os.environ["XDG_CACHE_HOME"] = tmp
        try:
            os.chdir(fx.root)
            with contextlib.redirect_stdout(said_out), contextlib.redirect_stderr(said_err):
                followed = main(["--follow", refused_pin, "--plan"])
        finally:
            os.chdir(here_cwd)
            if held_cache is None:
                del os.environ["XDG_CACHE_HOME"]
            else:
                os.environ["XDG_CACHE_HOME"] = held_cache
    printed = said_out.getvalue().strip().splitlines()
    answered = json.loads(printed[-1]) if printed else {}
    why_of = {one["sha"]: one.get("underivable", "") for one in answered.get("lines", [])}
    expect("--follow answers over commits their own reader refuses, each named in that reader's words",
           followed == ANSWERED and answered.get("pick") is None
           and why_of == {refused_pin: pin_words, refused_tip: tip_words}
           and answered["because"] == f"the pinned commit cannot be derived: {pin_words}; no candidate is judged"
           and f"{refused_tip[:12]}: passed, reds 0, not judged 0, cannot be derived: {tip_words}" in said_err.getvalue(),
           (followed, answered, said_err.getvalue()[-2000:]))

    # The command line: a usage error is exit 2, before anything is read.
    with contextlib.redirect_stderr(io.StringIO()):
        usage = [main(["--reds"]), main(["--lanes", "--check"]), main(["--derive", sha]), main(["--receipts", sha]),
                 main(["--judge", "HEAD"]), main(["--follow", "HEAD"])]
    expect("a mode without its value, two modes, a part run without --root, and a judging without --tree are usage errors",
           usage == [USAGE] * 6, usage)

    print(f"dll-lanes selftest: {cases} cases ok")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="dll_lanes.py", description=__doc__.split("\n\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--lanes", action="store_true")
    mode.add_argument("--reds", metavar="SHA", nargs="+")
    mode.add_argument("--pick", metavar="SHA", nargs="+")
    mode.add_argument("--judge", metavar="SHA")
    mode.add_argument("--follow", metavar="PINNED")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--key", metavar="REV")
    mode.add_argument("--derive", metavar="REV", help=argparse.SUPPRESS)
    mode.add_argument("--receipts", metavar="SHA", help=argparse.SUPPRESS)
    mode.add_argument("--keep", metavar="SHA", help=argparse.SUPPRESS)
    for hidden in ("--of-lanes", "--ids", "--results", "--log", "--started"):
        ap.add_argument(hidden, default="", help=argparse.SUPPRESS)
    ap.add_argument("--record", metavar="FILE", help=argparse.SUPPRESS)
    ap.add_argument("--objects", metavar="DIR", help=argparse.SUPPRESS)
    ap.add_argument("--of", metavar="SHA", help=argparse.SUPPRESS)
    ap.add_argument("--parent", metavar="PID", type=int, help=argparse.SUPPRESS)
    ap.add_argument("--at", metavar="REV")
    ap.add_argument("--repo", metavar="OWNER/NAME")
    ap.add_argument("--tree", metavar="DIR")
    ap.add_argument("--plan", action="store_true")
    ap.add_argument("--lane", metavar="ID", action="append", default=[])
    ap.add_argument("--again", action="store_true")
    ap.add_argument("--no-wait", action="store_true")
    ap.add_argument("--root", metavar="DIR", help=argparse.SUPPRESS)
    try:
        args = ap.parse_args(argv)
    except SystemExit as exit_:
        return USAGE if exit_.code else ANSWERED
    try:
        if args.selftest:
            return selftest()
        if args.derive or args.receipts or args.keep:
            if not args.root:
                raise Refusal("--derive, --receipts and --keep are run with --root, by the other modes")
            if args.parent:
                # It ends with the process that reads its answer, however that one ends.
                sys.path.insert(0, str(Path(__file__).resolve().parent))
                import tool_memory  # noqa: E402

                tool_memory.die_with_parent(args.parent)
            return part(args)
        if args.lane and not (args.judge or args.reds):
            raise Refusal("--lane names the lanes --judge and --reds ask of, in place of the DLL's")
        if args.lane and args.at:
            raise Refusal("--lane reads the named lanes of each commit asked, and --at the DLL's of another")
        bad = [lane for lane in args.lane if not LANE_ID.fullmatch(lane)]
        if bad:
            raise Refusal(f"--lane takes a lane's dispatch id (letters and digits), not {', '.join(map(repr, bad))}")
        root = checkout_root(Path.cwd())
        if args.check:
            return check(root)
        if args.key:
            print(derivation_key(root, commit_of(root, args.key))[0])
            return ANSWERED
        lighten()
        if args.lanes:
            at = commit_of(root, args.at or "HEAD")
            print(json.dumps(derivation(root, at), sort_keys=True))
            return ANSWERED
        if args.pick and len(args.pick) < 2:
            raise Refusal("--pick names the pinned commit and at least one candidate")
        if (args.judge or args.follow) and not (args.tree or args.plan):
            raise Refusal("--judge and --follow check out what they judge in the worktree --tree names; --plan runs nothing")
        return answer(root, args)
    except Refusal as err:
        print(f"dll-lanes: {err}", file=sys.stderr)
        return USAGE
    except Busy as err:
        print(f"dll-lanes: {err}", file=sys.stderr)
        return BUSY


def judged_derive(root: Path, rev: str) -> dict:
    """`derive` once this reader has judged the declaration (`--check`, where it is the commit's own
    reader): what judging it reads is measured with what deriving reads, since `own_verdict` judges
    a commit's declaration in its projection."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import wz_config  # noqa: E402

    try:
        wz_config.load_decl(validate=True)
    except wz_config.DeclarationRefused as err:
        raise Refusal(f"the declaration of {rev[:12]} is refused by its own reader: {err}") from err
    return derive(root, rev)


def part(args: argparse.Namespace) -> int:
    """The part of a mode this program runs in a process of its own (`derive_at`, `child`)."""
    root = Path(args.root)
    if args.derive:
        if args.record:
            derived, asked = recorded(root, args.derive, judged_derive)
            Path(args.record).write_text(json.dumps(asked, sort_keys=True), encoding="utf-8")
        elif args.objects:
            derived = held(root, args.derive, Path(args.objects), args.of or args.derive)
        else:
            derived = derive(root, args.derive)
        print(json.dumps(derived, sort_keys=True))
        return ANSWERED
    provider = provider_of(root, [lane for lane in args.of_lanes.split(",") if lane])
    if args.receipts:
        print(json.dumps(units_at(root, args.receipts, provider), sort_keys=True))
    else:
        keep_receipts(root, args.keep, provider, [i for i in args.ids.split(",") if i], Path(args.results),
                      Path(args.log), args.started)
    return ANSWERED


def answer(root: Path, args: argparse.Namespace) -> int:
    """`--reds`, `--pick`, `--judge` and `--follow`: what the receipts say, the last two after running
    what they do not."""
    spent: dict[str, tuple[float, float]] = {}
    if args.lane:
        def derive_named(root_: Path, rev: str, _memo: dict) -> dict:
            return named_lanes(root_, rev, args.lane)

        read = reader(root, None, derive_named, spent=spent)
    else:
        read = reader(root, commit_of(root, args.at) if args.at else None, spent=spent)
    of = f"lane(s) {', '.join(dict.fromkeys(args.lane))}" if args.lane else "the DLL's lanes"
    signal_of = hosted_runs(root, args.repo)

    def note(text: str) -> None:
        print(text, file=sys.stderr, flush=True)

    def told(line: dict, word: str) -> None:
        for text in said_of(line, word, spent.get(line["sha"])):
            note(text)

    def out(line: dict, shas: Iterable[str]) -> None:
        hosted = {sha: signal_of(sha) for sha in dict.fromkeys(shas)}
        for sha, seen in hosted.items():
            note(hosted_said(sha, seen))
        print(json.dumps({**line, "hosted": hosted}, sort_keys=True), flush=True)

    if args.reds:
        for sha in dict.fromkeys(commit_of(root, rev) for rev in args.reds):
            line, _ = read(sha)
            told(line, "read")
            out(line, [sha])
        return ANSWERED
    if args.pick:
        shas = list(dict.fromkeys(commit_of(root, rev) for rev in args.pick))
        chosen = pick((read(sha)[0] for sha in shas), shas[0], shas[1:], say=told)
        out(chosen, [shas[0], chosen["sha"]])
        return ANSWERED
    pinned = commit_of(root, args.judge or args.follow)
    candidates = []
    if args.follow:
        # Into FETCH_HEAD alone: a remote-tracking ref is every worktree's.
        git(root, "fetch", "-q", "--refmap=", "origin", "main")
        candidates = [commit_of(root, "FETCH_HEAD")]
    lines: dict[str, dict] = {}
    missing = 0

    wait_s = wait_of(os.environ, args.no_wait)
    mode = "follow" if args.follow else "judge"

    def run(sha: str, lanes: list[str], units: list[dict]) -> None:
        tree = Path(args.tree).resolve()
        with tree_held(tree, sha, mode, wait_s, note):
            run_units(root, tree, sha, lanes, units)

    # The pinned commit first: its digests do not move between follows, so what is kept of it is
    # read whole by every one after, where a candidate's is read only where main did not move it.
    for sha in dict.fromkeys([pinned, *candidates]):
        lines[sha], todo = judge(sha, read, None if args.plan else run, args.again, note, of=of)
        missing += todo if args.plan else (unjudged_count(lines[sha]) + len(lines[sha].get("rejudge", []))
                                           + bool(lines[sha].get("underivable")))
    if args.follow:
        chosen = pick([lines[pinned], *(lines[sha] for sha in candidates)], pinned, candidates, say=told)
        out(chosen, [pinned, chosen["sha"]])
        return ANSWERED
    told(lines[pinned], "judged")
    out(lines[pinned], [pinned])
    return UNJUDGED if missing else ANSWERED


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
