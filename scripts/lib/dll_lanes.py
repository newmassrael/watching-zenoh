#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R5033 (no register item) -- the DLL lanes of a commit: the lanes of ci.yml that build a crate or
judge a file the shipped Windows DLL compiles, and what the hosted runs of a commit judged of them
(docs/design/capi-library-shipping.md section 8).

A repository that pins wz and ships its DLL moves its pin to a commit whose DLL lanes have fewer
reds than the pinned commit's, and all green is where that ends. Which lanes are the DLL's is not
written down by hand: it is derived from the DLL's crate closure, by the definition of the commit
that is asked (`--at`), so the lanes move with the commit that defines them.

    dll_lanes.py --lanes [--at REV]
    dll_lanes.py --reds SHA [SHA ...] [--at REV] [--repo OWNER/NAME] [--ask]
    dll_lanes.py --pick PINNED CANDIDATE [CANDIDATE ...] [--at REV] [--repo OWNER/NAME] [--ask]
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
`scripts/lib` beside this file, `reader_hash`). It is kept under `$XDG_CACHE_HOME/wz-dll-lanes`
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
`WZ_JOBS` asks; the count and what bound it are said on stderr). `WZ_PLAN_STORE` names the planner's store in place of the
clone's (`plan_store.py`), so a clone that has never planned can read another's.

## The derivation (`--lanes`, no network)

1. The DLL's builds. The library a repository ships is wz's C library crate
   (`pico_windows_package.LIB_CRATE`, its cdylib under the name the repository gives it) over the ABI
   crate, with the features of a profile of the pico ABI. The profiles are
   `pico_windows_package.RELEASE_PROFILES` and every profile of `THREAD_ARMS` (both arms): wz's
   release, its like-for-like twin, and the build with every extension on that any shipping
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

## The reds (`--reds SHA`)

A commit's verdict has one reader, `commit_verdict.read_commit` (docs/design/commit-verdicts.md),
and `--reds` reads through it: the running copy beside this file, asked of ci.yml alone, which
reads an old commit by its own definition and its own lane parting. Each unit of ci.yml that runs
a DLL lane is red when its verdict is `fail` and not judged when it is `unjudged`; a verdict is
a unit's at its content: a unit a run's plan skipped for a pass at the same key is a pass there
(`inherited`), and so is one a run of a neighbouring commit judged at the same fingerprint. A DLL lane
no unit of `REV` runs is not judged, `not owed`. This file run with no `commit_verdict.py` beside it
is refused.

One JSON line for each `SHA`, in their order, a stable contract (a pinning repository's
candidate picker reads it); the SHAs of one call that share `REV` share its derivation, one
reading of their verdicts and each page that reads:

    {"sha": SHA, "at": REV, "run": id or null | "runs": [id, ...], "lanes": [lane, ...],
     "jobs": [job, ...], "reds": [{"lane", "job", "conclusion"}, ...],
     "unjudged": [{"lane", "job", "why", "owed_by"?, "class"}, ...],
     "unjudged_by": {"no-run": N, "elsewhere": N, "night-only": N, "other": N}}

`run` when at most one run of ci.yml was read for `SHA` (null for none), `runs` in its place
when several. `conclusion` is `failure` or `timed_out`. `why` is `commit_verdict`'s:
`cancelled`, `skipped`, `not run`, `in progress`, `no job` (a run that owes the unit has no
job of it), `no run` (no run that owes it judged the commit); or `not owed`. `owed_by`, where the
reader gives it, names the kinds of run that owe the unit. `class` says why it is not judged
(`unjudged_class`, `CLASSES`: no run of the commit that owes it, owed by the push; a skip whose
plan is not read; as the first, owed only by a night or a change run; any other), and
`unjudged_by` counts them (docs/design/capi-library-shipping.md, 8.4). Exit 0 answered, 4 the runs could not be read,
2 a usage error or a definition that cannot be derived at `REV`; the reason on stderr, and no line
for that SHA or the ones after it.

A line is `comparable` only when every DLL lane is judged: `"comparable": false, "because":
"unjudged N"` otherwise, since a unit not judged is not green and its reds say nothing. A commit
whose tree has no lane declaration has no lane to count: `"because": "<sha12> predates the lane
declaration (scripts/lib/lanes.toml)"`, with empty `reds` and `unjudged`. With
`--ask`, such a line asks the dispatcher (`night_dispatch.ask`, applied) for the candidate's runs
that judge what it has not (`ask_titles`) unless an ask of them newer than its runs waits or a
run of the commit has not ended, and says what in `"asked": {"run", "titles", "new"}`
(`"refused"` in place of `"run"` when the ask was refused); each is appended to `ASKS_LOG` in the
cache (`record_ask`). The verdict is asked of this program again when those runs end.

`--pick PINNED CANDIDATE...` prints one JSON line, `{"pinned", "pick": SHA or null, "because",
"lines": [{"sha", "reds", "unjudged", "unjudged_by", "comparable", "because"?, "asked"?}]}`: the
first candidate,
in the order given (newest first), that is comparable and holds fewer reds than the pinned commit,
which must be comparable itself; when the pinned commit holds none, the first that holds none
either (the newest green). None, and why, otherwise. A candidate not comparable, or that is the
pinned commit, is never picked. The candidates are read newest first and the reading stops at the
first that qualifies (`pick` says why that is the same answer), so `lines` holds the pinned
commit and the candidates read, in order; a pinned commit not comparable reads none, or with
`--ask` the newest candidate, so that the runs of both are asked at once. Each line read is said
on stderr as `dll-lanes: pick <sha12>: <pinned|picked|passed|read ahead>, reds N, unjudged M
[(no-run a, elsewhere b, night-only c, other d)], <comparable|not comparable (why)>; derive X s,
verdict Y s`; `--reds` says `dll-lanes: reds <sha12>: unjudged M (no-run a, ...); derive X s,
verdict Y s` after each line.

`--check` derives HEAD's lanes as `--lanes` does and holds them to having the library crate and the
ABI crate in the closure, at least one lane, and a job for each lane.
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import io
import json
import os
import re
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
#: The one reader of a commit's hosted verdicts, as a tree holds it.
VERDICT_READER = "scripts/lib/commit_verdict.py"
#: Why a DLL lane is not judged when no unit of the definition runs it.
NOT_OWED = "not owed"
#: The classes of a DLL unit not judged (`unjudged_class`): (a) no run of the commit that owes it
#: judged it, and the push owes it; (b) a run of the commit skipped it where its plan, which says
#: whose pass a skip reuses, is not read; (c) as (a) for a unit only dispatched runs owe (a night,
#: a change run); (d) any other: not owed, a run still coming, or a run that ended without it.
NO_RUN, ELSEWHERE, NIGHT_ONLY, OTHER = "no-run", "elsewhere", "night-only", "other"
CLASSES = (NO_RUN, ELSEWHERE, NIGHT_ONLY, OTHER)
#: `commit_verdict`'s words: a push run's kind, a unit a run still runs, a step a run skipped.
PUSH, IN_PROGRESS, SKIPPED = "push", "in progress", "skipped"
#: The record of the runs `--ask` asked for, in the cache (`record_ask`).
ASKS_LOG = "asks.tsv"
ASKS_HEADER = "asked_at\tsha\ttitles\task\tnew\tclasses"
#: Exit codes.
ANSWERED, USAGE, UNREADABLE = 0, 2, 4
#: The directory under the user's cache that keeps derivations (`derivation`).
CACHE = "wz-dll-lanes"
#: The variable that names the planner's store (`plan_store.ENV`).
PLAN_STORE_ENV = "WZ_PLAN_STORE"



class Refusal(Exception):
    """The question cannot be answered as asked: a usage error or an underivable definition."""


class Unreadable(Exception):
    """The runs could not be read."""


# -- the outer process: of the modules beside this file it imports the verdict reader and the -----
# -- projection's (`_projector`) alone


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


def unpack(root: Path, commit: str, into: Path, env: dict[str, str] | None = None) -> None:
    """`commit`'s tree written into `into`, streamed from `git archive` through `tar` (as
    `lane_digest` unpacks one; this process imports no module of a tree), git run with `env`."""
    with tempfile.TemporaryFile() as said:
        archive = subprocess.Popen(["git", "-C", str(root), "archive", "--format=tar", commit],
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


def plan_store_dir(root: Path) -> str:
    """The clone's plan store (`plan_store.py`), which the derivation's readers keep their analyses
    in: they are keyed by content, so every checkout and every commit's copy reads them back."""
    common = Path(git(root, "rev-parse", "--git-common-dir"))
    return str((common if common.is_absolute() else root / common).resolve() / "wz-plan-store")


def running_lib() -> Path:
    """The directory of the running reader: this file's."""
    return Path(__file__).resolve().parent


def reader_files(lib: Path) -> list[Path]:
    """Every module of the reader at `lib`, sorted."""
    return sorted(p for p in lib.rglob("*.py") if "__pycache__" not in p.relative_to(lib).parts)


def reader_hash(lib: Path) -> str:
    """The hash of the reader at `lib`: each module's path below it and its content."""
    whole = hashlib.sha256()
    for path in reader_files(lib):
        whole.update(f"{path.relative_to(lib).as_posix()}\0{hashlib.sha256(path.read_bytes()).hexdigest()}\n".encode())
    return whole.hexdigest()


def overlay(lib: Path, tree: Path) -> int:
    """The reader at `lib` written over the `scripts/lib` of the unpacked `tree`, module by module:
    the code that runs is the reader's, what it reads (each file that is not a module) the tree's.
    The count written."""
    into = tree / Path(SELF).parent
    for path in reader_files(lib):
        dest = into / path.relative_to(lib)
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(path.read_bytes())
    return len(reader_files(lib))


def _projector():
    """The running reader's `derive_inputs` and `git_tree`: what a derivation reads of a commit,
    and so what it is kept by, is the reader's to say and not the commit's."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import derive_inputs  # noqa: E402
    import git_tree  # noqa: E402

    return derive_inputs, git_tree


def _objects_env(root: Path, objects: Path) -> dict[str, str]:
    """`_git_env` reading the objects in `objects` before the clone's own."""
    own = git(root, "rev-parse", "--path-format=absolute", "--git-path", "objects")
    return {**_git_env(), "GIT_OBJECT_DIRECTORY": str(objects), "GIT_ALTERNATE_OBJECT_DIRECTORIES": own}


def derive_at(root: Path, commit: str, record: Path | None = None, objects: Path | None = None,
              named: str | None = None) -> dict:
    """The derivation of `commit`'s definition, made by the running reader in `commit`'s unpacked
    tree (`overlay`, `--derive`). With `record`, what it asked of the tree is written there
    (`recorded`), each analysis made afresh in a store of its own: one read back from the store
    reads nothing. With `objects`, `commit` is the projection of the commit `named`, its objects
    there (`derive_projection`), and the derivation is held to the declaration (`held`)."""
    started = time.monotonic()
    named = named or commit
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-") as tmp, \
            tempfile.TemporaryDirectory(prefix="wz-dll-lanes-store-") as fresh:
        tree = Path(tmp)
        unpack(root, commit, tree, _objects_env(root, objects) if objects is not None else None)
        overlay(running_lib(), tree)
        unpacked = time.monotonic()
        script = tree / SELF
        # A store named by the caller (`plan_store.ENV`) is the one it means.
        store = fresh if record is not None else os.environ.get(PLAN_STORE_ENV) or plan_store_dir(root)
        env = {**os.environ, PLAN_STORE_ENV: store}
        if record is not None:
            # One process: what a forked worker of the analyses asks is kept in that worker alone.
            env["WZ_JOBS"] = "1"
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
    holds it does, and a worker the program left behind held one for hours after it."""
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        # A session of its own, whose processes can be ended together.
        proc = subprocess.Popen(argv, cwd=cwd, env=dict(env), stdin=subprocess.DEVNULL, stdout=out, stderr=err,
                                start_new_session=True)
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


def cached(directory: Path | None, key: str, make: Callable[[], dict]) -> tuple[dict, bool]:
    """(the derivation kept under `key` in `directory`, or the one `make` makes and keeps there;
    whether it was kept). A record that does not read back as a derivation is made again, and one
    that cannot be written is not kept: the cache changes no answer."""
    path = directory / f"{key}.json" if directory is not None else None
    if path is not None:
        try:
            held = json.loads(path.read_text(encoding="utf-8"))
            if isinstance(held, dict) and held.get("schema") == SCHEMA:
                return held, True
        except (OSError, ValueError):
            pass
    made = make()
    if path is not None:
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


def derive_projection(root: Path, commit: str, projection) -> dict:
    """`derive_at` of `commit`'s `projection` (`derive_inputs`), written as a commit into an object
    directory beside the clone's (`OBJECTS` under `cache_dir`, kept: one projection is written once
    a machine; a temporary one when the cache cannot be written)."""
    derive_inputs, git_tree = _projector()
    with contextlib.ExitStack() as scope:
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
                made = derive_inputs.write(root, projection)
        except (git_tree.GitError, OSError) as err:
            raise Refusal(f"the projection of {commit}: {err}") from err
        return derive_at(root, made, objects=objects, named=commit)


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
    `commit` whichever commit of the projection made it."""
    key, projection = derivation_key(root, commit)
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


def verdict_reader(root: Path, repo: str) -> Callable[[str, str], dict]:
    """A reader of a commit's verdict of ci.yml by `at`'s units (`read(sha, at)`): the running
    `commit_verdict.read_commit` beside this file, the one reader of hosted verdicts, which reads an
    old commit by its own lane parting. Each page of the API, each file at a commit and each
    commit's lanes are read once for every commit it is asked of."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    try:
        import commit_verdict  # noqa: E402
    except ImportError as err:
        raise Refusal(f"{Path(VERDICT_READER).name} is not beside {Path(__file__).name}: run this file in "
                      f"place, in a checkout or an unpacked tree ({err})") from err

    held: dict[str, bytes] = {}
    shown: dict[tuple[str, str], str | None] = {}
    git_show = commit_verdict.git_show(root)

    def fetch(path: str) -> bytes:
        if path not in held:
            held[path] = commit_verdict.gh_fetch(path)
        return held[path]

    def show(rev: str, path: str) -> str | None:
        if (rev, path) not in shown:
            shown[(rev, path)] = git_show(rev, path)
        return shown[(rev, path)]

    prints = commit_verdict.local_prints(root, show)

    def read(sha: str, at: str) -> dict:
        try:
            return commit_verdict.read_commit(fetch, repo, sha, at, [WORKFLOW], root=root, show=show, prints=prints)
        except commit_verdict.Refusal as err:
            raise Refusal(str(err)) from err
        except commit_verdict.Unreadable as err:
            raise Unreadable(str(err)) from err
    return read


def undeclared(tree, rev: str, decl_path: str) -> str | None:
    """Why the DLL lanes of `rev` cannot be read, when its tree has no lane declaration at
    `decl_path`: no DLL lane has a definition there, so its reds count nothing."""
    if tree.text(decl_path) is None:
        return f"{rev[:12]} predates the lane declaration ({decl_path})"
    return None


def project(derived: dict, answer: dict, planned: Callable[[str], bool] = lambda _head: True) -> dict:
    """The DLL lanes' part of a commit's verdict (`commit_verdict`'s answer), in the contract
    `--reds` prints (module docstring): each unit of ci.yml that runs a DLL lane, red when its
    verdict is `fail`, not judged when it is `unjudged`; a DLL lane no unit of `at` runs is not
    owed there. Each unit not judged says its class (`unjudged_class`; `planned` as there), and the
    line counts them by class. A commit whose lanes cannot be read (`undeclared`) is not
    comparable, and says why."""
    lanes = derived["lanes"]
    mine = [u for u in answer.get("units") or [] if u.get("workflow") == WORKFLOW and u.get("lane") in lanes]
    runs = sorted({int(r["id"]) for r in answer.get("runs") or [] if r.get("workflow") == WORKFLOW}, reverse=True)
    reds = [{"lane": u["lane"], "job": u["job"], "conclusion": u["conclusion"]} for u in mine if u["verdict"] == "fail"]
    here = list(answer.get("runs") or [])
    unjudged = [{"lane": u["lane"], "job": u["job"], "why": u["why"],
                 **({"owed_by": u["owed_by"]} if "owed_by" in u else {}), "class": unjudged_class(u, here, planned)}
                for u in mine if u["verdict"] == "unjudged"]
    owed = {u["lane"] for u in mine}
    unjudged += [{"lane": lane, "job": "", "why": NOT_OWED, "class": OTHER} for lane in lanes if lane not in owed]
    if derived.get("predates"):
        reds, unjudged = [], []
    by_class = {c: sum(1 for u in unjudged if u["class"] == c) for c in CLASSES}
    # A unit not judged is not green: reds are counted against another commit's only when none is.
    because = derived.get("predates") or (f"unjudged {len(unjudged)}" if unjudged else "")
    return {"sha": answer["sha"], "at": answer["at"], **({"runs": runs} if len(runs) > 1 else {"run": runs[0] if runs else None}),
            "lanes": lanes, "jobs": sorted({u["job"] for u in mine}), "reds": reds, "unjudged": unjudged,
            "unjudged_by": by_class, "comparable": not because, **({"because": because} if because else {})}


def unjudged_class(unit: dict, here: list[dict], planned: Callable[[str], bool]) -> str:
    """Why a unit is not judged (`CLASSES`), from `commit_verdict`'s unit (its `why`, the kinds of
    run that owe it, the run that said it) and the runs of ci.yml of the commit itself (`here`:
    each run's kind as `title`, its status, conclusion, plan and head). A neighbour's run is not the
    commit's, nor is a run of a kind that does not owe the unit: a push run lists a night's job as
    skipped. A run that ended cancelled without saying the unit ran nothing of it (a push run a
    newer one replaced); a run of the commit not ended may still judge it. `planned(head)` says
    whether ci.yml at a run's head has a plan job, without which a skip reuses nothing."""
    why = unit.get("why")
    kinds = list(unit.get("owed_by") or [])
    if why in (NOT_OWED, IN_PROGRESS) or not kinds:
        return OTHER
    owing = {int(r["id"]): r for r in here
             if r.get("workflow", WORKFLOW) == WORKFLOW and not r.get("range") and r.get("title") in kinds}
    seen = owing.get(unit["run"]) if isinstance(unit.get("run"), int) else None
    if seen is not None:
        reused = why == SKIPPED and seen.get("plan") == "none" and planned(str(seen.get("head_sha") or ""))
        return ELSEWHERE if reused else OTHER
    if any(r.get("status") != "completed" or r.get("conclusion") != "cancelled" for r in owing.values()):
        return OTHER
    return NO_RUN if PUSH in kinds else NIGHT_ONLY


def in_flight(answer: dict) -> bool:
    """Whether a run of ci.yml of the commit itself has not ended: it may judge what is not judged."""
    return any(r.get("workflow") == WORKFLOW and not r.get("range") and r.get("status", "completed") != "completed"
               for r in answer.get("runs") or [])


def record_ask(directory: Path | None, line: dict, now: Callable[[], str]) -> None:
    """Appends what `--ask` asked for or found waiting for `line` to `ASKS_LOG` in `directory`,
    a record for a person; which asks wait is read from the dispatcher's runs (`pending_ask`), the
    one record every machine that asks shares. One that cannot be written is not kept."""
    if directory is None:
        return
    asked = line["asked"]
    path = directory / ASKS_LOG
    by = line.get("unjudged_by") or {}
    row = [now(), line["sha"], ",".join(asked.get("titles") or []), str(asked.get("run") or "refused"),
           "" if "refused" in asked else "yes" if asked.get("new") else "no",
           ",".join(f"{c}={by.get(c, 0)}" for c in CLASSES)]
    with contextlib.suppress(OSError):
        directory.mkdir(parents=True, exist_ok=True)
        with path.open("a", encoding="utf-8") as out:
            if out.tell() == 0:
                out.write(ASKS_HEADER + "\n")
            out.write("\t".join(row) + "\n")


def utc_now() -> str:
    import datetime as dt

    return dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def plan_job_at(root: Path) -> Callable[[str], bool]:
    """`planned(head)` of `unjudged_class`, read from the clone: ci.yml at `head` has a plan job. A
    head the clone does not hold may have had one."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import commit_verdict  # noqa: E402

    held: dict[str, bool] = {}

    def planned(head: str) -> bool:
        if head not in held:
            done = subprocess.run(["git", "-C", str(root), "show", f"{head}:{WORKFLOW_PATH}"], capture_output=True,
                                  text=True, env=_git_env())
            jobs = commit_verdict.workflow_doc(done.stdout).get("jobs") or {} if done.returncode == 0 else None
            held[head] = jobs is None or commit_verdict.lane_verdicts.PLAN_JOB in jobs
        return held[head]
    return planned


def ask_titles(unjudged: list[dict], push_titles: list[str], titles: list[str]) -> list[str]:
    """The runs of a candidate (`night_dispatch.CANDIDATE` of ci.yml, `titles`) to ask for so that
    each unit of `unjudged` is judged: a unit owed by the push by the candidate's push run
    (`push_titles`), one owed by a run the table names by that run, one owed by none of those (a
    change run alone, or a unit that names none) by every one of them. A lane no unit runs (`not
    owed`) no run judges, and a unit a run is running asks for none."""
    out: list[str] = []
    for unit in unjudged:
        if unit["why"] in (NOT_OWED, IN_PROGRESS):
            continue
        kinds = unit.get("owed_by") or []
        want = [t for k in kinds for t in (push_titles if k == PUSH else [k] if k in titles else [])]
        for title in want or titles:
            if title not in out:
                out.append(title)
    return [t for t in titles if t in out]


def pending_ask(asks: list, sha: str, titles: list[str], since: str) -> int | None:
    """The ask (`night_dispatch.Ask`) of `sha` for every run of `titles` made after `since`, the
    newest run read of it: its runs have not come yet, so another ask would only queue behind it."""
    for one in reversed(asks):
        if one.sha == sha and set(titles) <= set(one.titles) and str(one.created_at) > since:
            return int(one.id)
    return None


def asker(repo: str) -> Callable[[str, list[str], str], dict]:
    """`ask(sha, titles, since)`: the dispatcher asked (`night_dispatch.ask`, applied) for the runs
    `titles` of `sha`, unless an ask of them made after `since` waits for its runs; what was asked
    or found. The dispatcher's asks are read once."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import night_dispatch  # noqa: E402

    held: list = []

    def ask(sha: str, titles: list[str], since: str) -> dict:
        if not held:
            try:
                held.append(night_dispatch.asks_of(night_dispatch.read_dispatched(repo, night_dispatch.DISPATCHER,
                                                                                  night_dispatch.ASKS_READ)))
            except (subprocess.CalledProcessError, KeyError, ValueError) as err:
                raise Unreadable(f"the dispatcher's asks: {err}") from err
        waiting = pending_ask(held[0], sha, titles, since)
        if waiting is not None:
            return {"run": waiting, "titles": titles, "new": False}
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            rc = night_dispatch.ask(repo, sha, titles, True)
        lines = [line for line in said.getvalue().splitlines() if line.startswith("{")]
        if rc != 0 or not lines:
            return {"titles": titles, "refused": said.getvalue().strip()[-500:] or f"exit {rc}"}
        return {"run": int(json.loads(lines[-1])["ask"]), "titles": titles, "new": True}
    return ask


def candidate_titles() -> tuple[list[str], list[str]]:
    """(the candidate's push runs of ci.yml, every run of the candidate of ci.yml) by title
    (`night_dispatch.CANDIDATE`, `NIGHTS`)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import night_dispatch  # noqa: E402

    titles = [n.title for n in night_dispatch.CANDIDATE if n.workflow == WORKFLOW]
    nights = {n.title for n in night_dispatch.NIGHTS}
    return [t for t in titles if t not in nights], titles


def pick(lines: Iterable[dict], pinned: str, candidates: list[str],
         say: Callable[[str], None] | None = None,
         spent: Mapping[str, tuple[float, float]] | None = None, ahead: bool = False) -> dict:
    """`--pick`: the first of `candidates` (in the order given, newest first) whose DLL lanes are
    all judged and hold fewer reds than the pinned commit's, which must be all judged too; when the
    pinned commit has none, the first that has none either, which moves a green pin to the newest
    green commit. Null and why when none is; a candidate that is the pinned commit is passed by.

    `lines` is read lazily, the pinned commit's first and then the candidates' in their order, and
    no further than the answer needs. Whether a candidate qualifies is a function of its own line
    and the pinned commit's alone, and the answer is the first in order that qualifies: so the
    candidates are judged in that order and the first that qualifies ends the reading, every one
    before it having been judged and found not to; none after it can change which is first. A
    pinned commit that is not comparable ends it before any candidate: no candidate can be picked
    against it. With `ahead` (`--ask`, where reading a line asks for the runs it lacks) such a
    pinned commit reads the newest candidate too, the first the rule would pick, so that the runs
    of both are asked at once; no older one, whose runs are asked only once the newer ones are
    judged and do not qualify. `lines` of the answer are those read, in order.

    With `say`, each line read is said as it is judged, with what its derivation and its verdict
    cost (`spent`, as `reds` records it): the source of a flow record of the pick."""
    stream = iter(lines)
    by: dict[str, dict] = {}

    def line_of(sha: str) -> dict:
        while sha not in by:
            line = next(stream)
            by[line["sha"]] = line
        return by[sha]

    def judged(sha: str, verdict: str) -> None:
        if say is None:
            return
        line = by[sha]
        took = (spent or {}).get(sha)
        cost = f"; derive {took[0]:.1f} s, verdict {took[1]:.1f} s" if took else ""
        state = "comparable" if line["comparable"] else f"not comparable ({line.get('because', '')})"
        counts = line.get("unjudged_by") or {}
        classes = f" ({', '.join(f'{c} {counts.get(c, 0)}' for c in CLASSES)})" if line["unjudged"] else ""
        say(f"dll-lanes: pick {sha[:12]}: {verdict}, reds {len(line['reds'])}, unjudged {len(line['unjudged'])}"
            f"{classes}, {state}{cost}")

    def answer(sha: str | None, because: str) -> dict:
        rows = [{"sha": line["sha"], "reds": len(line["reds"]), "unjudged": len(line["unjudged"]),
                 **({"unjudged_by": line["unjudged_by"]} if "unjudged_by" in line else {}),
                 "comparable": line["comparable"], **({"because": line["because"]} if "because" in line else {}),
                 **({"asked": line["asked"]} if "asked" in line else {})} for line in by.values()]
        return {"pinned": pinned, "pick": sha, "because": because, "lines": rows}

    base = line_of(pinned)
    judged(pinned, "pinned")
    if not base["comparable"]:
        newest = next((sha for sha in candidates if sha != pinned), None)
        if ahead and newest is not None:
            line_of(newest)
            judged(newest, "read ahead")
        return answer(None, f"the pinned commit is not comparable: {base['because']}")
    skipped = 0
    held = len(base["reds"])
    for sha in candidates:
        if sha == pinned:
            continue
        line = line_of(sha)
        if not line["comparable"]:
            skipped += 1
            judged(sha, "passed")
            continue
        if len(line["reds"]) < held:
            judged(sha, "picked")
            return answer(sha, f"reds {len(line['reds'])} < {held}, every DLL lane judged")
        if held == 0 and not line["reds"]:
            judged(sha, "picked")
            return answer(sha, "reds 0 = 0, the newest green candidate, every DLL lane judged")
        judged(sha, "passed")
    wanted = "is green as the pinned commit is" if held == 0 else f"has fewer reds than {held}"
    return answer(None, f"no comparable candidate {wanted}" + (f"; {skipped} not comparable" if skipped else ""))


def reds(root: Path, shas: list[str], at: str | None, read: Callable[[str, str], dict],
         derive: Callable[[Path, str, dict], dict] = derivation,
         ask: Callable[[str, list[str], str], dict] | None = None,
         titles: tuple[list[str], list[str]] = ([], []),
         spent: dict[str, tuple[float, float]] | None = None,
         record: Callable[[dict], None] | None = None,
         planned: Callable[[str], bool] = lambda _head: True) -> Iterator[dict]:
    """`--reds`: the line of each of `shas`, in their order, as it is read, each by the
    definition of `at` or else of its own tree; the SHAs that share a tree share its derivation.
    With `ask`, a line that is not comparable asks for the runs that judge what it has not
    (`ask_titles` of `titles`) and says so (`asked`), unless a run of the commit has not ended
    (`in_flight`); its verdict is read again when they end, and `record` is given the line.
    With `spent`, the seconds of each SHA's derivation and verdict are recorded there. `planned`
    is `unjudged_class`'s."""
    memo: dict[str, dict] = {}
    for sha in shas:
        here = at or sha
        started = time.monotonic()
        derived = derive(root, here, memo)
        derived_at = time.monotonic()
        answer = read(sha, here)
        if spent is not None:
            spent[sha] = (derived_at - started, time.monotonic() - derived_at)
        line = project(derived, answer, planned)
        asking = ask is not None and not line["comparable"] and not in_flight(answer)
        wanted = ask_titles(line["unjudged"], *titles) if asking else []
        if ask is not None and wanted:
            since = max((str(r.get("created_at") or "") for r in answer.get("runs") or []), default="")
            line["asked"] = ask(sha, wanted, since)
            if record is not None:
                record(line)
        yield line


# -- the derivation, run in the unpacked tree of the commit it reads ---------------------------------


def shipped_builds(pwp, wz_config) -> list[tuple[str, list[str]]]:
    """(profile, the library's features) of every build of the DLL (module docstring, step 1)."""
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
    name = named or tree.commit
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


def recorded(root: Path, rev: str) -> tuple[dict, dict[str, list[str]]]:
    """`derive(root, rev)` and what it asked of the commit outside any declaration: each blob it
    read, glob it matched and directory it listed of the commit's tree (`git_tree.guarded`,
    recording), and each file or directory of the unpacked tree it opened or listed on disk (a
    Python audit hook; a `stat` is not audited, and a child process is not seen)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import git_tree  # noqa: E402

    here = Path(__file__).resolve().parents[2]
    opened: set[str] = set()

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
    with git_tree.guarded(tree_id, git_tree.Declaration(()), record=True) as guard:
        derived = derive(root, rev)
    asked = {kind: sorted(paths) for kind, paths in guard.asked.items()}
    asked["opened"] = sorted(p for p in opened if not p.startswith(str(Path(SELF).parent) + "/"))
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


def check(root: Path) -> int:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import pico_windows_package as pwp  # noqa: E402

    head = commit_of(root, "HEAD")
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-asked-") as tmp:
        asked_file = Path(tmp) / "asked.json"
        derived = derive_at(root, head, record=asked_file)
        asked = json.loads(asked_file.read_text(encoding="utf-8"))
    print("dll-lanes: asked of the whole tree -- " + ", ".join(f"{kind} {len(asked[kind])}" for kind in sorted(asked)))
    # The declaration is measured: what the whole tree's derivation asked outside it, and what its
    # projection's derivation answers otherwise (a read no guard sees, a child process's).
    findings = [f"the derivation asked {kind} {what}, which derive_inputs.py does not declare"
                for kind, paths in outside(root, head, asked).items() for what in paths]
    try:
        projected = derivation(root, head)
    except Refusal as err:
        findings.append(f"the derivation of HEAD's projection failed where the whole tree's did not: {err}")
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


def selftest() -> int:
    global overlay
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import collections
    import types

    import git_tree  # noqa: E402
    import lane_graph  # noqa: E402
    import lane_verdicts  # noqa: E402

    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"dll_lanes selftest: {name} FAILED {detail}")
        cases += 1

    sha, other = "a" * 40, "b" * 40

    # The DLL lanes' part of a commit's verdict: red if a unit of another lane or workflow is
    # taken, a reused pass is read as anything but a pass, or a DLL lane no unit runs is dropped.
    derived = {"lanes": ["C1", "C1cs", "E7", "Q"]}
    unit = {"workflow": "ci.yml", "verdict": "pass", "conclusion": "success", "why": ""}
    answer = {"sha": sha, "at": other,
              "runs": [{"id": 10, "workflow": "ci.yml"}, {"id": 11, "workflow": "ci.yml"},
                       {"id": 12, "workflow": "nightly.yml"}],
              "units": [{**unit, "job": "clippy", "lane": "C1", "verdict": "fail", "conclusion": "failure"},
                        {**unit, "job": "cost (shard 1/2)", "lane": "C1cs", "conclusion": "reused"},
                        {**unit, "job": "cost (shard 2/2)", "lane": "C1cs", "verdict": "unjudged",
                         "conclusion": "cancelled", "why": "cancelled", "owed_by": ["push"]},
                        {**unit, "job": "validate", "lane": "A", "verdict": "fail", "conclusion": "failure"},
                        {**unit, "workflow": "nightly.yml", "job": "night", "lane": "Q", "verdict": "fail"},
                        {**unit, "job": "q", "lane": "Q", "verdict": "unjudged", "conclusion": "no run", "why": "no run"},
                        {**unit, "job": "docs", "lane": "", "verdict": "fail"}]}
    got = project(derived, answer)
    expect("the DLL lanes' units of ci.yml: a fail red, a reused pass green, the rest not judged and why",
           got == {"sha": sha, "at": other, "runs": [11, 10], "lanes": ["C1", "C1cs", "E7", "Q"],
                   "jobs": ["clippy", "cost (shard 1/2)", "cost (shard 2/2)", "q"],
                   "reds": [{"lane": "C1", "job": "clippy", "conclusion": "failure"}],
                   "unjudged": [{"lane": "C1cs", "job": "cost (shard 2/2)", "why": "cancelled", "owed_by": ["push"],
                                 "class": NO_RUN},
                                {"lane": "Q", "job": "q", "why": "no run", "class": OTHER},
                                {"lane": "E7", "job": "", "why": NOT_OWED, "class": OTHER}],
                   "unjudged_by": {NO_RUN: 1, ELSEWHERE: 0, NIGHT_ONLY: 0, OTHER: 2},
                   "comparable": False, "because": "unjudged 3"}, got)
    one = project(derived, {**answer, "runs": answer["runs"][:1]})
    none = project({"lanes": ["E7"]}, {"sha": sha, "at": sha, "runs": [], "units": []})
    expect("one run is `run`, none is null and every lane not owed",
           one["run"] == 10 and "runs" not in one
           and none == {"sha": sha, "at": sha, "run": None, "lanes": ["E7"], "jobs": [], "reds": [],
                        "unjudged": [{"lane": "E7", "job": "", "why": NOT_OWED, "class": OTHER}],
                        "unjudged_by": {NO_RUN: 0, ELSEWHERE: 0, NIGHT_ONLY: 0, OTHER: 1},
                        "comparable": False, "because": "unjudged 1"}, (one, none))
    judged = project({"lanes": ["C1"]}, {"sha": sha, "at": sha, "runs": [{"id": 10, "workflow": "ci.yml"}],
                                         "units": [{**unit, "job": "clippy", "lane": "C1"}]})
    expect("a commit whose DLL lanes are all judged is comparable, and says no because",
           judged["comparable"] is True and "because" not in judged, judged)

    # Why a unit is not judged, from the runs of the commit itself (`range` false) that owe it: red
    # if a neighbour's run, or a push run that skipped a unit only a night owes, is taken for one;
    # if a unit a run is coming for, or one a run of the commit ended without, is asked for as
    # having none; or if a skip is read as a pass reused from elsewhere where the run had no plan.
    here = [{"id": 20, "workflow": "ci.yml", "title": PUSH, "status": "completed", "conclusion": "failure",
             "plan": "none", "head_sha": sha, "range": False},
            {"id": 21, "workflow": "ci.yml", "title": "CI night", "status": "completed", "conclusion": "failure",
             "plan": "kept", "head_sha": other, "range": True}]
    nights, pushed = ["CI night", "CI change"], [PUSH, "CI"]
    planned_here = {sha: True}.get

    def classed(owed_by: list[str], why: str, run: int | None, runs: list[dict] = here,
                planned: Callable[[str], bool] = lambda h: bool(planned_here(h))) -> str:
        return unjudged_class({"owed_by": owed_by, "why": why, "run": run}, runs, planned)
    expect("the classes of a unit not judged",
           [classed(nights, "moved", 21), classed(nights, SKIPPED, 20), classed(pushed, SKIPPED, 20),
            classed(pushed, SKIPPED, 20, planned=lambda _h: False), classed(pushed, "cancelled", 20),
            classed([PUSH], "no run", None, [{**here[0], "id": 30, "conclusion": "cancelled"}]),
            classed(["CI night"], "moved", 21, [{**here[1], "id": 31, "range": False, "status": "in_progress",
                                                 "conclusion": None}]),
            classed([PUSH], "no job", None, [{**here[0], "id": 32}]),
            classed(pushed, IN_PROGRESS, 20), classed([], "no run", None), classed(pushed, NOT_OWED, None),
            classed(pushed, "no run", None, [])]
           == [NIGHT_ONLY, NIGHT_ONLY, ELSEWHERE, OTHER, OTHER, NO_RUN, OTHER, OTHER, OTHER, OTHER, OTHER, NO_RUN])
    counted = project({"lanes": ["C1", "Q"]},
                      {"sha": sha, "at": sha, "runs": here,
                       "units": [{**unit, "job": "deep", "lane": "Q", "verdict": "unjudged", "why": SKIPPED,
                                  "run": 20, "owed_by": nights},
                                 {**unit, "job": "test", "lane": "C1", "verdict": "unjudged", "why": SKIPPED,
                                  "run": 20, "owed_by": pushed}]},
                      planned=lambda h: h == sha)
    expect("a line counts its units not judged by class",
           counted["unjudged_by"] == {NO_RUN: 0, ELSEWHERE: 1, NIGHT_ONLY: 1, OTHER: 0}
           and [u["class"] for u in counted["unjudged"]] == [NIGHT_ONLY, ELSEWHERE], counted)

    # A commit from before the lane declaration: red if its tree is not named as predating it,
    # its line counts its units' reds against another commit's, it asks for runs that could not
    # make it comparable, or `--pick` does not say why a pinned commit of it cannot be compared.
    reason = undeclared(types.SimpleNamespace(text=lambda _path: None), sha, "scripts/lib/lanes.toml")
    expect("a tree with no lane declaration predates it",
           reason == f"{sha[:12]} predates the lane declaration (scripts/lib/lanes.toml)", reason)
    expect("a tree with one does not",
           undeclared(types.SimpleNamespace(text=lambda _path: 'schema = "wz-lanes/1"\n'), sha, "x") is None)
    early_answer = {"sha": sha, "at": sha, "runs": [{"id": 10, "workflow": "ci.yml"}],
                    "units": [{**unit, "job": "clippy", "lane": "C1", "verdict": "fail", "conclusion": "failure"}]}
    early = project({"lanes": [], "predates": reason}, early_answer)
    expect("a commit that predates the declaration is not comparable, and says why",
           early == {"sha": sha, "at": sha, "run": 10, "lanes": [], "jobs": [], "reds": [], "unjudged": [],
                     "unjudged_by": dict.fromkeys(CLASSES, 0), "comparable": False, "because": reason}, early)
    early_asked: list[tuple] = []
    early_lines = list(reds(Path("."), [sha], None, lambda s_, at: early_answer,
                            lambda _root, rev, _memo: {"lanes": [], "predates": reason},
                            lambda *a: early_asked.append(a) or {}, (["CI"], ["CI night", "CI"])))
    expect("a commit that predates the declaration asks for no run",
           early_asked == [] and "asked" not in early_lines[0], early_lines)
    judged_c = project({"lanes": ["C1"]}, {"sha": "c" * 40, "at": "c" * 40, "runs": [],
                                           "units": [{**unit, "job": "clippy", "lane": "C1"}]})
    expect("a pinned commit that predates the declaration picks none, and --pick says why",
           pick([early, judged_c], sha, ["c" * 40])
           == {"pinned": sha, "pick": None, "because": f"the pinned commit is not comparable: {reason}",
               "lines": [{"sha": sha, "reds": 0, "unjudged": 0, "unjudged_by": dict.fromkeys(CLASSES, 0),
                          "comparable": False, "because": reason}]})

    # What is asked for a commit not judged: red if a unit owed by the push asks for a night, a
    # lane no unit runs asks for anything, a waiting ask is asked again, or a non-comparable line
    # is counted against the pinned commit's reds.
    push, every = ["CI"], ["CI night", "CI"]
    # Red too if a unit a night and a change run owe asks for the push's run, which does not run
    # it, or a unit a run of the commit is still running asks for another.
    expect("the runs asked for: the push's by the candidate's push run, a night's by it, another by every one",
           [ask_titles([{"why": "cancelled", "owed_by": ["push"]}], push, every),
            ask_titles([{"why": "no run", "owed_by": ["CI night"]}], push, every),
            ask_titles([{"why": "no run", "owed_by": ["CI change"]}], push, every),
            ask_titles([{"why": "no job"}], push, every),
            ask_titles([{"why": NOT_OWED}], push, every),
            ask_titles([{"why": "moved", "owed_by": ["CI night", "CI change"]}], push, every),
            ask_titles([{"why": IN_PROGRESS, "owed_by": ["push"]}], push, every)]
           == [["CI"], ["CI night"], ["CI night", "CI"], ["CI night", "CI"], [], ["CI night"], []])
    Ask = collections.namedtuple("Ask", "id created_at titles sha")
    asks = [Ask(5, "2026-12-10T01:00:00Z", ("CI",), sha), Ask(6, "2026-12-10T03:00:00Z", ("CI night", "CI"), sha)]
    expect("an ask made after the newest run read waits for its runs; an older one is asked again",
           [pending_ask(asks, sha, ["CI"], "2026-12-10T02:00:00Z"),
            pending_ask(asks, sha, ["CI night"], "2026-12-10T04:00:00Z"),
            pending_ask(asks, "b" * 40, ["CI"], "")] == [6, None, None])
    asked: list[tuple] = []

    def fake_ask(sha_: str, titles: list[str], since: str) -> dict:
        asked.append((sha_, titles, since))
        return {"run": 9, "titles": titles, "new": True}

    answers = {sha: {"sha": sha, "at": sha, "runs": [{"id": 1, "workflow": "ci.yml", "created_at": "2026-12-10T00:00:00Z"}],
                     "units": [{**unit, "job": "clippy", "lane": "C1", "verdict": "unjudged", "why": "cancelled",
                                "conclusion": "cancelled", "owed_by": ["push"]}]},
               "c" * 40: {"sha": "c" * 40, "at": "c" * 40, "runs": [], "units": [{**unit, "job": "clippy", "lane": "C1"}]}}
    took_each: dict[str, tuple[float, float]] = {}
    lines = list(reds(Path("."), [sha, "c" * 40], None, lambda s_, at: answers[s_],
                      lambda _root, rev, _memo: {"lanes": ["C1"]}, fake_ask, (push, every), took_each))
    # Red if the worker count a derivation's process said is lost with its stderr: the flow lane
    # reads that line from the program that runs the derivation.
    expect("a derivation's wz-jobs line is passed on, its other stderr not",
           said_by_derivation("x\nwz-jobs: 8 worker(s), bound by memory; cpus 32\ndll-lanes: y\n")
           == ["wz-jobs: 8 worker(s), bound by memory; cpus 32"])
    # Red if a SHA's derivation and verdict are not timed, which the pick's flow lines read.
    expect("each SHA's derivation and verdict are timed",
           list(took_each) == [sha, "c" * 40] and all(len(v) == 2 and min(v) >= 0 for v in took_each.values()),
           took_each)
    expect("a commit not comparable asks for its runs and says so; a comparable one asks nothing",
           asked == [(sha, ["CI"], "2026-12-10T00:00:00Z")] and lines[0]["asked"] == {"run": 9, "titles": ["CI"], "new": True}
           and "asked" not in lines[1], (asked, lines))
    # Red if a commit a run of which is still running asks for another (that run may judge what
    # is asked), or an ask is not recorded.
    logged: list[str] = []
    running = {sha: {**answers[sha], "runs": [{**answers[sha]["runs"][0], "status": "in_progress"}]}}
    asked.clear()
    waiting = list(reds(Path("."), [sha], None, lambda s_, at: running[s_], lambda _root, rev, _memo: {"lanes": ["C1"]},
                        fake_ask, (push, every), record=lambda line: logged.append(line["sha"])))
    expect("a commit a run of which is still running asks for no other run",
           asked == [] and "asked" not in waiting[0] and logged == [], (asked, waiting, logged))
    list(reds(Path("."), [sha], None, lambda s_, at: answers[s_], lambda _root, rev, _memo: {"lanes": ["C1"]},
              fake_ask, (push, every), record=lambda line: logged.append(line["sha"])))
    expect("each ask made or found is recorded", logged == [sha], logged)
    with tempfile.TemporaryDirectory() as held:
        where = Path(held) / "cache"
        asked_line = {"sha": sha, "asked": {"run": 9, "titles": ["CI night", "CI"], "new": True},
                      "unjudged_by": {NO_RUN: 1, ELSEWHERE: 0, NIGHT_ONLY: 3, OTHER: 0}}
        record_ask(where, asked_line, lambda: "2026-12-10T11:00:00Z")
        record_ask(where, {**asked_line, "asked": {"titles": ["CI"], "refused": "no"}}, lambda: "2026-12-10T12:00:00Z")
        record_ask(None, asked_line, lambda: "x")
        log_text = (where / ASKS_LOG).read_text(encoding="utf-8")
    classes_text = "no-run=1,elsewhere=0,night-only=3,other=0"
    expect("the asks are recorded one line each under a header, a refused one as refused",
           log_text == (f"{ASKS_HEADER}\n2026-12-10T11:00:00Z\t{sha}\tCI night,CI\t9\tyes\t{classes_text}\n"
                        f"2026-12-10T12:00:00Z\t{sha}\tCI\trefused\t\t{classes_text}\n"), log_text)
    red = {**lines[1], "sha": "d" * 40, "reds": [{"lane": "C1", "job": "x", "conclusion": "failure"}]}
    green = lines[1]
    unjudged_line = {**lines[0], "reds": []}
    expect("the pinned commit not comparable picks none",
           pick([unjudged_line, green], sha, ["c" * 40])["pick"] is None)
    chosen = pick([red, unjudged_line, green], "d" * 40, [sha, "c" * 40])
    expect("a candidate not comparable is skipped, whatever its reds; a comparable one with fewer is picked",
           chosen["pick"] == "c" * 40 and [r["comparable"] for r in chosen["lines"]] == [True, False, True], chosen)
    expect("no comparable candidate with fewer reds picks none and says why",
           pick([red, {**red, "sha": "e" * 40}, unjudged_line], "d" * 40, ["e" * 40, sha])["because"]
           == "no comparable candidate has fewer reds than 1; 1 not comparable")
    # A green pinned commit moves to the newest green candidate (the first given): red if a pin
    # that is all green never moves, moves to an older green, to itself, or to one not comparable.
    older = {**green, "sha": "e" * 40}
    moved = pick([green, unjudged_line, {**green, "sha": "f" * 40}, older], "c" * 40,
                 ["c" * 40, sha, "f" * 40, "e" * 40])
    expect("a green pin moves to the newest green candidate, past itself and one not comparable",
           (moved["pick"], moved["because"]) == ("f" * 40, "reds 0 = 0, the newest green candidate, every DLL lane judged"),
           moved)
    # The newest candidate that qualifies is the answer, so no older one is read. Red if `pick`
    # reads a line it does not need: forty candidates whose newest qualifies read two lines.
    read_lines: list[str] = []

    def lazily(shas: list[str]):
        for s_ in shas:
            read_lines.append(s_)
            yield {**green, "sha": s_}

    many = [f"{n:040x}" for n in range(1, 41)]
    first_said: list[str] = []
    early_pick = pick(lazily(["c" * 40, *many]), "c" * 40, many, say=first_said.append,
                      spent={"c" * 40: (1.0, 2.0), many[0]: (0.0, 3.5)})
    expect("the newest candidate that qualifies stops the reading",
           early_pick["pick"] == many[0] and read_lines == ["c" * 40, many[0]]
           and [r["sha"] for r in early_pick["lines"]] == ["c" * 40, many[0]], (early_pick, read_lines))
    expect("each line read is said with its judgement and what it cost",
           first_said == [f"dll-lanes: pick {'c' * 12}: pinned, reds 0, unjudged 0, comparable; derive 1.0 s, verdict 2.0 s",
                          f"dll-lanes: pick {many[0][:12]}: picked, reds 0, unjudged 0, comparable; derive 0.0 s, "
                          "verdict 3.5 s"], first_said)
    # With --ask a pinned commit not comparable reads the newest candidate too, so the runs of
    # both are asked at once: red if it reads none, or reads past the newest.
    ahead_read: list[str] = []

    def ahead_lines(shas: list[str]):
        for s_ in shas:
            ahead_read.append(s_)
            yield {**unjudged_line, "sha": s_}
    said_ahead: list[str] = []
    ahead = pick(ahead_lines([sha, "c" * 40, "d" * 40]), sha, [sha, "c" * 40, "d" * 40], say=said_ahead.append,
                 ahead=True)
    expect("with --ask a pinned commit not comparable reads the newest candidate, and no older",
           ahead["pick"] is None and ahead_read == [sha, "c" * 40]
           and [r["sha"] for r in ahead["lines"]] == [sha, "c" * 40], (ahead, ahead_read))
    expect("a line not judged says its classes",
           said_ahead == [f"dll-lanes: pick {sha[:12]}: pinned, reds 0, unjudged 1 (no-run 1, elsewhere 0, "
                          "night-only 0, other 0), not comparable (unjudged 1)",
                          f"dll-lanes: pick {'c' * 12}: read ahead, reds 0, unjudged 1 (no-run 1, elsewhere 0, "
                          "night-only 0, other 0), not comparable (unjudged 1)"], said_ahead)
    expect("a green pin with no green candidate picks none and says why",
           pick([green, unjudged_line, red], "c" * 40, [sha, "d" * 40])["because"]
           == "no comparable candidate is green as the pinned commit is; 1 not comparable")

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

    # The builds of the DLL: every profile of the release and of both arms, once each.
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
    expect("the builds are the release's and both arms' profiles, each once",
           [p for p, _ in built] == ["rel", "rel-st", "all-st", "all"] and built[0][1] == ["rel-f", "os-host"], built)
    pwp.RELEASE_PROFILES = ("rel", "bad")
    try:
        shipped_builds(pwp, wzc)
        expect("a profile that does not resolve refuses the derivation", False)
    except Refusal as err:
        expect("a profile that does not resolve refuses the derivation", "bad" in str(err), err)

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

    # The verdicts are read by the running reader, of every SHA asked and of an old tree that holds
    # no reader: red if a page, a file at a commit or the lanes of a commit (`prints`) are read
    # again for a second SHA, the reader's refusal of the runs is not this file's, or a SHA whose
    # tree has no reader is refused.
    fetched: list[str] = []
    shows: list[tuple[str, str]] = []
    calls: list[tuple] = []
    fake = types.ModuleType("commit_verdict")
    fake.Refusal = type("Refusal", (Exception,), {})
    fake.Unreadable = type("Unreadable", (Exception,), {})
    fake.gh_fetch = lambda path: fetched.append(path) or b"{}"
    fake.git_show = lambda _root: lambda rev, path: shows.append((rev, path)) or "text"
    fake.local_prints = lambda _root, _show: object()

    def read_commit(fetch, repo, sha_, at, workflows, root, show, prints):
        if sha_ == "unreadable":
            raise fake.Unreadable("gh api: HTTP 404")
        fetch(f"repos/{repo}/runs")
        show(at, WORKFLOW_PATH)
        calls.append((sha_, at, workflows, prints))
        return {"sha": sha_, "at": at, "runs": [], "units": []}

    fake.read_commit = read_commit
    held_module = sys.modules.get("commit_verdict")
    sys.modules["commit_verdict"] = fake
    try:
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
                   written == len(reader_files(running_lib())) and (unpacked / SELF).is_file()
                   and (unpacked / VERDICT_READER).is_file()
                   and (unpacked / "scripts" / "lib" / "lanes.toml").read_text(encoding="utf-8") == "old\n")
            read = verdict_reader(old, "o/r")
            got = list(reds(old, [past, "b" * 40], None, read, lambda _root, rev, _memo: {"lanes": ["C1"], "at": rev}))
            try:
                read("unreadable", past)
                refused = None
            except Unreadable as err:
                refused = str(err)
    finally:
        if held_module is None:
            sys.modules.pop("commit_verdict", None)
        else:
            sys.modules["commit_verdict"] = held_module
    expect("a SHA whose tree holds no reader is judged, each by its own tree",
           [g["sha"] for g in got] == [past, "b" * 40] and [g["at"] for g in got] == [past, "b" * 40]
           and all(g["unjudged"] == [{"lane": "C1", "job": "", "why": NOT_OWED, "class": OTHER}] for g in got), got)
    expect("the SHAs of one call share each page, each file at a commit and the lanes of each commit",
           fetched == ["repos/o/r/runs"] and shows == [(past, WORKFLOW_PATH), ("b" * 40, WORKFLOW_PATH)]
           and calls[0][3] is calls[1][3]
           and [c[:3] for c in calls] == [(past, past, [WORKFLOW]), ("b" * 40, "b" * 40, [WORKFLOW])],
           (fetched, shows, calls))
    expect("runs the reader cannot read are this file's unreadable", refused == "gh api: HTTP 404", refused)
    expect("the reader's hash moves with any module of it", len(reader_hash(running_lib())) == 64)

    # A derivation that is killed is a refusal at once, though a worker it left runs on with its
    # output, and that worker ends too: red if the answer waits for the last holder of the output.
    killed = (
        "import os, signal, sys, time\n"
        "open(os.environ['WZ_SELFTEST_SAYS'], 'w').write(' '.join(sys.argv[1:]))\n"
        "pid = os.fork()\n"
        "if pid == 0:\n    time.sleep(120)\n    os._exit(0)\n"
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
        begun = time.monotonic()
        try:
            derive_at(fx.root, at)
            refused_as = "nothing"
        except Refusal as err:
            refused_as = str(err)
        finally:
            overlay = held_overlay
            del os.environ["WZ_SELFTEST_SAYS"]
        took = time.monotonic() - begun
        told, left = says.read_text(encoding="utf-8").split("\n")
        gone, until = False, time.monotonic() + 20
        while not gone and time.monotonic() < until:
            # One killed and not yet reaped has no command line.
            try:
                gone = not (Path("/proc") / left / "cmdline").read_bytes()
            except OSError:
                gone = True
            time.sleep(0.02)
    expect("a derivation that dies is refused at once, what it left running ended with it",
           "failed (-9)" in refused_as and "some" in refused_as and took < 60 and gone, (refused_as, took, gone))
    expect("a derivation is told the process it ends with", f"--parent {os.getpid()}" in told, told)
    # Red if a derivation does not ask to end with that process: one that is gone already ends it.
    orphan = subprocess.run([sys.executable, __file__, "--derive", sha, "--root", "/nonexistent", "--parent", "1"],
                            capture_output=True, text=True)
    expect("a derivation whose reader is gone ends", (orphan.returncode, orphan.stderr) == (1, ""),
           (orphan.returncode, orphan.stderr[-300:]))

    # The command line: a usage error is exit 2, before anything is read.
    with contextlib.redirect_stderr(io.StringIO()):
        usage = [main(["--reds"]), main(["--lanes", "--check"]), main(["--derive", sha])]
    expect("a mode without its value, two modes, and --derive without --root are usage errors",
           usage == [USAGE] * 3, usage)

    print(f"dll-lanes selftest: {cases} cases ok")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="dll_lanes.py", description=__doc__.split("\n\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--lanes", action="store_true")
    mode.add_argument("--reds", metavar="SHA", nargs="+")
    mode.add_argument("--pick", metavar="SHA", nargs="+")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--key", metavar="REV")
    mode.add_argument("--derive", metavar="REV", help=argparse.SUPPRESS)
    ap.add_argument("--record", metavar="FILE", help=argparse.SUPPRESS)
    ap.add_argument("--objects", metavar="DIR", help=argparse.SUPPRESS)
    ap.add_argument("--of", metavar="SHA", help=argparse.SUPPRESS)
    ap.add_argument("--parent", metavar="PID", type=int, help=argparse.SUPPRESS)
    ap.add_argument("--at", metavar="REV")
    ap.add_argument("--repo", metavar="OWNER/NAME")
    ap.add_argument("--ask", action="store_true")
    ap.add_argument("--root", metavar="DIR", help=argparse.SUPPRESS)
    try:
        args = ap.parse_args(argv)
    except SystemExit as exit_:
        return USAGE if exit_.code else ANSWERED
    try:
        if args.selftest:
            return selftest()
        if args.derive:
            if not args.root:
                raise Refusal("--derive is run with --root, by --lanes and --reds")
            if args.parent:
                # It ends with the process that reads its answer, however that one ends.
                sys.path.insert(0, str(Path(__file__).resolve().parent))
                import tool_memory  # noqa: E402

                tool_memory.die_with_parent(args.parent)
            if args.record:
                derived, asked = recorded(Path(args.root), args.derive)
                Path(args.record).write_text(json.dumps(asked, sort_keys=True), encoding="utf-8")
            elif args.objects:
                derived = held(Path(args.root), args.derive, Path(args.objects), args.of or args.derive)
            else:
                derived = derive(Path(args.root), args.derive)
            print(json.dumps(derived, sort_keys=True))
            return ANSWERED
        root = checkout_root(Path.cwd())
        if args.check:
            return check(root)
        if args.key:
            print(derivation_key(root, commit_of(root, args.key))[0])
            return ANSWERED
        if args.lanes:
            at = commit_of(root, args.at or "HEAD")
            print(json.dumps(derivation(root, at), sort_keys=True))
            return ANSWERED
        if args.pick and len(args.pick) < 2:
            raise Refusal("--pick names the pinned commit and at least one candidate")
        shas = [commit_of(root, rev) for rev in (args.reds or args.pick)]
        at = commit_of(root, args.at) if args.at else None
        repo = args.repo or origin_repo(root)
        spent: dict[str, tuple[float, float]] = {}
        lines = reds(root, list(dict.fromkeys(shas)), at, verdict_reader(root, repo),
                     ask=asker(repo) if args.ask else None, titles=candidate_titles(), spent=spent,
                     record=lambda line: record_ask(cache_dir(), line, utc_now), planned=plan_job_at(root))
        if args.reds:
            for line in lines:
                print(json.dumps(line, sort_keys=True), flush=True)
                took = spent[line["sha"]]
                by = line["unjudged_by"]
                print(f"dll-lanes: reds {line['sha'][:12]}: unjudged {len(line['unjudged'])} ("
                      + ", ".join(f"{c} {by[c]}" for c in CLASSES)
                      + f"); derive {took[0]:.1f} s, verdict {took[1]:.1f} s", file=sys.stderr, flush=True)
        else:
            def said(text: str) -> None:
                print(text, file=sys.stderr, flush=True)

            print(json.dumps(pick(lines, shas[0], shas[1:], say=said, spent=spent, ahead=args.ask), sort_keys=True))
        return ANSWERED
    except Refusal as err:
        print(f"dll-lanes: {err}", file=sys.stderr)
        return USAGE
    except Unreadable as err:
        print(f"dll-lanes: the runs could not be read: {err}", file=sys.stderr)
        return UNREADABLE


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
