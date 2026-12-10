#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R5033 (no register item) -- the DLL lanes of a commit: the lanes of ci.yml whose inputs hold a
file the shipped Windows DLL compiles, and what the hosted runs of a commit judged of them
(docs/design/capi-library-shipping.md section 8).

A repository that pins wz and ships its DLL moves its pin to a commit whose DLL lanes have fewer
reds than the pinned commit's, and all green is where that ends. Which lanes are the DLL's is not
written down by hand: it is derived from the DLL's crate closure, by the definition of the commit
that is asked (`--at`), so the lanes move with the commit that defines them.

    dll_lanes.py --lanes [--at REV]
    dll_lanes.py --reds SHA [SHA ...] [--at REV] [--repo OWNER/NAME]
    dll_lanes.py --check
    dll_lanes.py --selftest

The working directory is a checkout of wz (any worktree of the clone); nothing of its working tree
is read. `REV` (default: `HEAD` for `--lanes`, `SHA` for `--reds`) names the commit whose
definition is read: its tree is unpacked from git's objects into a temporary directory, and that
tree's own copy of this file derives the lanes there (`--derive`, below), so a copy of this file
taken out of any commit (`git show REV:scripts/lib/dll_lanes.py`) and run with `python3 -I`
answers by `REV`'s definition, with no import of its own beside it.

A derivation is a function of `REV`'s tree and of this file, which reads it: it is kept under
`$XDG_CACHE_HOME/wz-dll-lanes` (default `~/.cache`), named by the two hashes and written by a
rename, so every clone of the machine derives a tree once. A derivation made, not read back, says
on stderr what it cost (`spent`: unpacking, the builds, the closure, the lanes' units, the
planner's context, the analyses, the grounds, and where the planner's analyses came from).

A tree no store knows makes every unit's analysis (four hundred and more, ten minutes on one
worker), as many at once as the caller gives workers: `WZ_JOBS` (`jobs.py`; one when unset, as
for every pool of the workspace). `WZ_PLAN_STORE` names the planner's store in place of the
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
...]}, "titles": [run name, ...]}. `job` and `step` are the workflow's names, a matrix value
written `${{ ... }}` where the plan writes it.

## The reds (`--reds SHA`)

The ci.yml runs that judge `SHA`: every run whose head is `SHA` (a push, a dispatch of the branch
at it) but one named for another commit, and every dispatch named `<title> @ SHA` for a title of
the candidate's runs of ci.yml (`night_dispatch.CANDIDATE`, in `titles`) among the newest
`DISPATCH_PAGES` pages of dispatches. For each DLL lane and each job instance that runs it, the
newest instance across those runs whose lane step judged (`success`, `failure`, `timed_out`, or a
step skipped because the run's plan reused a pass, read from its `lane-plan` artifact) is the
lane's verdict there; with none, the lane is not judged there, and why.

One JSON line for each `SHA`, in their order, a stable contract (a pinning repository's
candidate picker reads it); the SHAs of one call share each derivation and each page they read:

    {"sha": SHA, "at": REV, "run": id or null | "runs": [id, ...], "lanes": [lane, ...],
     "jobs": [job, ...], "reds": [{"lane", "job", "conclusion"}, ...],
     "unjudged": [{"lane", "job", "why"}, ...]}

`run` when at most one run judges `SHA` (null for none), `runs` in its place when several.
`conclusion` is `failure` or `timed_out`. `why` is one of `cancelled`, `skipped`, `not run`,
`in progress`, `no job` (no run has the job). Exit 0 answered, 4 the runs could not be read,
2 a usage error or a definition that cannot be derived at `REV`; the reason on stderr, and no line
for that SHA or the ones after it.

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
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path
from typing import Callable

SCHEMA = "wz-dll-lanes/1"
#: The workflow whose lanes and runs are read.
WORKFLOW = "ci.yml"
WORKFLOW_PATH = ".github/workflows/" + WORKFLOW
#: This file, as a tree holds it.
SELF = "scripts/lib/dll_lanes.py"
#: The artifact a run's plan keeps, and the file in it (ci.yml's plan job).
PLAN_ARTIFACT = "lane-plan"
PLAN_FILE = "lane-plan.json"
#: The pages of dispatched runs read for a candidate's runs of a commit, a hundred a page.
DISPATCH_PAGES = 3
#: A run's name when it judges a commit it names (`night_dispatch.candidate_title`).
NAMED_SHA = re.compile(r" @ ([0-9a-f]{40})$")
#: The conclusions of a lane step that judged the lane, and the ones of those that are red.
JUDGED = ("success", "failure", "timed_out")
RED = ("failure", "timed_out")
#: A step skipped because the run's plan reused a pass of its lane.
REUSED = "reused"
#: Exit codes.
ANSWERED, USAGE, UNREADABLE = 0, 2, 4
#: The directory under the user's cache that keeps derivations (`derivation`).
CACHE = "wz-dll-lanes"
#: The variable that names the planner's store (`plan_store.ENV`).
PLAN_STORE_ENV = "WZ_PLAN_STORE"

Fetch = Callable[[str], bytes]


class Refusal(Exception):
    """The question cannot be answered as asked: a usage error or an underivable definition."""


class Unreadable(Exception):
    """The runs could not be read."""


# -- the outer process: no module beside this file is imported here --------------------------------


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


def unpack(root: Path, commit: str, into: Path) -> None:
    """`commit`'s tree written into `into`, streamed from `git archive` through `tar` (as
    `lane_digest` unpacks one; this process imports no module of a tree)."""
    with tempfile.TemporaryFile() as said:
        archive = subprocess.Popen(["git", "-C", str(root), "archive", "--format=tar", commit],
                                   stdout=subprocess.PIPE, stderr=said, env=_git_env())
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


def derive_at(root: Path, commit: str) -> dict:
    """The derivation of `commit`'s definition, made by that commit's own copy of this file in its
    unpacked tree (`--derive`)."""
    started = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-") as tmp:
        tree = Path(tmp)
        unpack(root, commit, tree)
        unpacked = time.monotonic()
        script = tree / SELF
        if not script.is_file():
            raise Refusal(f"the tree of {commit} has no {SELF}: its DLL lanes are not defined there")
        # A store named by the caller (`plan_store.ENV`) is the one it means.
        env = {**os.environ, PLAN_STORE_ENV: os.environ.get(PLAN_STORE_ENV) or plan_store_dir(root)}
        proc = subprocess.run([sys.executable, "-I", str(script), "--derive", commit, "--root", str(root)],
                              cwd=tree, capture_output=True, text=True, env=env)
    if proc.returncode != 0:
        raise Refusal(f"the derivation at {commit} failed ({proc.returncode}): {proc.stderr.strip()[-2000:]}")
    try:
        out = json.loads(proc.stdout.strip().splitlines()[-1])
    except (IndexError, ValueError) as err:
        raise Refusal(f"the derivation at {commit} printed no JSON line: {err}") from err
    if out.get("schema") != SCHEMA:
        raise Refusal(f"the derivation at {commit} is of schema {out.get('schema')!r}, not {SCHEMA}")
    out["spent"] = {"unpack": round(unpacked - started, 1), "whole": round(time.monotonic() - started, 1),
                    **(out.get("spent") or {})}
    return out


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


def derivation(root: Path, commit: str, memo: dict[str, dict] | None = None) -> dict:
    """`derive_at(root, commit)`, kept by what it is a function of: the commit's tree, which holds
    every definition it reads and the copy of this file that makes it, and this file, which reads it
    (`cache_dir`). `at` is `commit` whichever commit of the tree made it."""
    key = f"{git(root, 'rev-parse', commit + '^{tree}')}-{hashlib.sha256(Path(__file__).read_bytes()).hexdigest()[:16]}"
    if memo is not None and key in memo:
        return {**memo[key], "at": commit}
    got, kept = cached(cache_dir(), key, lambda: derive_at(root, commit))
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


def gh_fetch(path: str) -> bytes:
    proc = subprocess.run(["gh", "api", path], capture_output=True)
    if proc.returncode != 0:
        raise Unreadable(f"gh api {path}: {proc.stderr.decode('utf-8', 'replace').strip()}")
    return proc.stdout


def _json(fetch: Fetch, path: str) -> dict:
    try:
        return json.loads(fetch(path))
    except ValueError as err:
        raise Unreadable(f"{path}: {err}") from err


def read_runs(fetch: Fetch, repo: str, sha: str, titles: list[str]) -> list[dict]:
    """The runs of ci.yml that judge `sha` (module docstring), newest first, each once."""
    base = f"repos/{repo}/actions/workflows/{WORKFLOW}/runs"
    found: dict[int, dict] = {}
    try:
        for run in _json(fetch, f"{base}?head_sha={sha}&per_page=100")["workflow_runs"]:
            named = NAMED_SHA.search(str(run.get("display_title") or ""))
            if named is None or named.group(1) == sha:
                found[int(run["id"])] = run
        wanted = {f"{title} @ {sha}" for title in titles}
        for page in range(1, DISPATCH_PAGES + 1):
            runs = _json(fetch, f"{base}?event=workflow_dispatch&per_page=100&page={page}")["workflow_runs"]
            for run in runs:
                if run.get("display_title") in wanted:
                    found[int(run["id"])] = run
            if len(runs) < 100:
                break
    except (KeyError, TypeError) as err:
        raise Unreadable(f"the runs of {sha}: {err}") from err
    return sorted(found.values(), key=lambda r: (str(r.get("created_at") or ""), int(r["id"])), reverse=True)


def read_jobs(fetch: Fetch, repo: str, run_id: int) -> list[dict]:
    """Every job of a run (its latest attempt), page by page."""
    out: list[dict] = []
    page = 1
    try:
        while True:
            doc = _json(fetch, f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100&page={page}")
            out.extend(doc["jobs"])
            if len(out) >= int(doc["total_count"]) or not doc["jobs"]:
                break
            page += 1
        if len(out) < int(doc["total_count"]):
            raise Unreadable(f"run {run_id}: read {len(out)} of {doc['total_count']} job(s)")
    except (KeyError, TypeError) as err:
        raise Unreadable(f"the jobs of run {run_id}: {err}") from err
    return out


def read_reused(fetch: Fetch, repo: str, run_id: int) -> set[tuple[str, str]]:
    """(job name, step name) of each lane step the run's plan reused a pass of, read from its
    `lane-plan` artifact; none when the run kept no plan or it cannot be read, so such a step
    stays not judged and is never taken for a pass it may not have."""
    try:
        listed = json.loads(fetch(f"repos/{repo}/actions/runs/{run_id}/artifacts?name={PLAN_ARTIFACT}"))
        artifacts = [a for a in listed.get("artifacts") or [] if a.get("name") == PLAN_ARTIFACT and not a.get("expired")]
        if not artifacts:
            return set()
        url = str(artifacts[0]["archive_download_url"])
        data = fetch(url.split("://", 1)[-1].split("/", 1)[-1] if url.startswith("http") else url)
        with zipfile.ZipFile(io.BytesIO(data)) as zf:
            plan = json.loads(zf.read(PLAN_FILE))
    except (Unreadable, ValueError, KeyError, TypeError, zipfile.BadZipFile):
        return set()
    return {(str(u.get("job_name")), str(u.get("name"))) for u in plan.get("units") or []
            if u.get("reused") and u.get("lane")}


def template_regex(template: str, dynamic: bool = False) -> re.Pattern[str]:
    """The names a run gives the instances of a job or a step the workflow names `template`: each
    `${{ ... }}` any text; a job whose matrix the plan writes and whose name uses none of it is
    named with its value after it, as GitHub names it."""
    parts = re.split(r"\$\{\{.*?\}\}", template)
    body = ".+?".join(re.escape(p) for p in parts)
    if dynamic and len(parts) == 1:
        body += r"(?: \(.+\))?"
    return re.compile(f"^{body}$")


def _step_outcome(job: dict, step: re.Pattern[str], reused: set[tuple[str, str]]) -> str:
    """What a finished job instance says of the lane step: a conclusion of `JUDGED`, `REUSED`,
    or why it did not judge (`cancelled`, `skipped`, `not run`)."""
    for s in job.get("steps") or []:
        name = str(s.get("name") or "")
        if not step.match(name):
            continue
        got = s.get("conclusion")
        if got in JUDGED:
            return str(got)
        if got == "skipped" and (str(job.get("name")), name) in reused:
            return REUSED
        return "cancelled" if got == "cancelled" else "skipped" if got == "skipped" else "not run"
    return "cancelled" if job.get("conclusion") == "cancelled" else "not run"


def verdict(derivation: dict, sha: str, at: str, runs: list[tuple[dict, list[dict], set[tuple[str, str]]]]) -> dict:
    """The answer of `--reds` (module docstring) from the derivation at `at` and each run that
    judges `sha` with its jobs and the steps its plan reused, newest run first."""
    lanes = list(derivation["lanes"])
    units = derivation["units"]
    reds: list[dict] = []
    unjudged: list[dict] = []
    jobs: set[str] = set()
    for lane in lanes:
        for job_template, step_template, dynamic in (tuple(u) for u in units.get(lane, [])):
            pattern = template_regex(job_template, bool(dynamic))
            step = template_regex(step_template)
            seen: dict[str, list[tuple[str, str, str]]] = {}
            for run, run_jobs, reused in runs:
                for job in run_jobs:
                    name = str(job.get("name") or "")
                    if not pattern.match(name):
                        continue
                    when = str(job.get("completed_at") or job.get("started_at") or run.get("created_at") or "")
                    if job.get("status") != "completed":
                        outcome = "in progress"
                    else:
                        outcome = _step_outcome(job, step, reused)
                    seen.setdefault(name, []).append((when, str(run.get("id")), outcome))
            if not seen:
                jobs.add(job_template)
                unjudged.append({"lane": lane, "job": job_template, "why": "no job"})
                continue
            for name, instances in sorted(seen.items()):
                jobs.add(name)
                judged = sorted((i for i in instances if i[2] in JUDGED + (REUSED,)), reverse=True)
                if judged:
                    if judged[0][2] in RED:
                        reds.append({"lane": lane, "job": name, "conclusion": judged[0][2]})
                    continue
                if any(i[2] == "in progress" for i in instances):
                    why = "in progress"
                else:
                    why = sorted(instances, reverse=True)[0][2]
                unjudged.append({"lane": lane, "job": name, "why": why})
    answer: dict = {"sha": sha, "at": at}
    ids = [int(run["id"]) for run, _, _ in runs]
    if len(ids) > 1:
        answer["runs"] = ids
    else:
        answer["run"] = ids[0] if ids else None
    answer.update(lanes=lanes, jobs=sorted(jobs), reds=reds, unjudged=unjudged)
    return answer


def remembered(fetch: Fetch) -> Fetch:
    """`fetch` asking each path once in this process: the SHAs of one call share the pages of
    dispatched runs and a run that judges two of them."""
    held: dict[str, bytes] = {}

    def get(path: str) -> bytes:
        if path not in held:
            held[path] = fetch(path)
        return held[path]
    return get


def reds(root: Path, sha: str, at: str, repo: str, fetch: Fetch = gh_fetch, memo: dict[str, dict] | None = None) -> dict:
    derived = derivation(root, at, memo)
    runs = []
    for run in read_runs(fetch, repo, sha, list(derived.get("titles") or [])):
        run_id = int(run["id"])
        runs.append((run, read_jobs(fetch, repo, run_id), read_reused(fetch, repo, run_id)))
    return verdict(derived, sha, at, runs)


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


def place_graph(lane_graph, subtree, into: Path) -> int:
    """Write below `into` what cargo reads of `subtree` to load its package graph and nothing
    else (`lane_graph.manifest_inputs`: the manifests, locks, toolchain pins and cargo
    configurations, and the paths that decide which targets cargo discovers); the count written."""
    paths, _links = lane_graph.manifest_inputs(subtree)
    written = 0
    for path in sorted(paths):
        data = subtree.read(path)
        if data is None:
            continue
        dest = into / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)
        written += 1
    return written


def place_submodules(git_tree, lane_graph, root: Path, tree, into: Path) -> list[str]:
    """Each submodule of `tree` at its pinned commit, read from its repository in the checkout
    `root`, placed below `into` as far as cargo reads it (`place_graph`): `git archive` leaves
    a gitlink empty, and the configuration's resolver asks cargo for the workspace's manifests,
    which name path dependencies inside a submodule. The gitlinks whose commit the checkout does
    not hold, which a cargo call that needs them then names."""
    missing = []
    for path, commit in sorted(tree.gitlinks().items()):
        if not (root / path / ".git").exists():
            missing.append(path)
            continue
        try:
            sub = git_tree.GitTree(root / path, commit)
        except git_tree.GitError:
            missing.append(path)
            continue
        place_graph(lane_graph, sub, into / path)
    return missing


def _no_machine(_channel: str | None) -> dict[str, str]:
    """The machine's report a record holds: none, since only its inputs are read here."""
    return {}


def derive(root: Path, rev: str) -> dict:
    """The derivation (module docstring, steps 1 to 4) of the commit `rev` of the repository at
    `root`, by the definitions of this file's tree, which is `rev`'s."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import git_tree  # noqa: E402
    import lane_digest  # noqa: E402
    import lane_graph  # noqa: E402
    import lane_verdicts  # noqa: E402
    import night_dispatch  # noqa: E402
    import pico_windows_package as pwp  # noqa: E402
    import jobs as wz_jobs  # noqa: E402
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
    missing = [] if (here / ".git").exists() else place_submodules(git_tree, lane_graph, root, tree, here)
    try:
        builds = shipped_builds(pwp, wz_config)
    except OSError as err:
        held = f"; submodule(s) not held at their pinned commit in {root}: {', '.join(missing)}" if missing else ""
        raise Refusal(f"the DLL's builds at {rev}: {err}{held}") from err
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
    text = tree.text(WORKFLOW_PATH)
    if text is None:
        raise Refusal(f"the tree of {rev} has no {WORKFLOW_PATH}")
    steps = lane_steps(lane_verdicts.units(WORKFLOW, yaml.safe_load(text)))
    try:
        units = lane_digest.lanes(root, rev, only=set(steps))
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
        "at": tree.commit,
        "builds": [{"profile": p, "features": f} for p, f in builds],
        "crates": crates,
        "reached": reached,
        "gitlinks": links,
        "read": sorted(steps),
        "lanes": lanes,
        "why": why,
        "not": others,
        "units": {lane: steps[lane] for lane in lanes},
        "titles": [n.title for n in night_dispatch.CANDIDATE if n.workflow == WORKFLOW],
    }


# -- the check and the selftest ----------------------------------------------------------------------


def check(root: Path) -> int:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import pico_windows_package as pwp  # noqa: E402

    derived = derive_at(root, commit_of(root, "HEAD"))
    spent = derived.get("spent") or {}
    print(f"dll-lanes: derived in {spent.get('whole', '?')} s: "
          + ", ".join(f"{k} {v}" for k, v in sorted(spent.items()) if k not in ("whole", "digest"))
          + f"; {spent.get('digest', '')}")
    findings = [f"{name} is not in the DLL's closure" for name in (pwp.LIB_CRATE, pwp.CRATE)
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
    sys.path.insert(0, str(Path(__file__).resolve().parent))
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

    # The names a run gives a job: red if a matrix value written by the plan is not read as any
    # text, or a name that only begins like the template is taken for it.
    shard = template_regex("capability cost (shard ${{ matrix.shard }}/2)")
    expect("a matrix value in a name is any text",
           [bool(shard.match(n)) for n in ("capability cost (shard 1/2)", "capability cost (shard 1/2) x",
                                            "capability cost (shard /2)")] == [True, False, False])
    plain = template_regex("isolated", dynamic=True)
    expect("a planned matrix not named in the job's name follows it in parentheses",
           [bool(plain.match(n)) for n in ("isolated", "isolated (3)", "isolated-x")] == [True, True, False])
    expect("a static name is itself", [bool(template_regex("ci").match(n)) for n in ("ci", "ci (1)")] == [True, False])

    # The verdict of the DLL lanes from fake runs.
    derivation = {"lanes": ["B", "C1", "C1cs", "E7", "Fz", "Q"], "units": {
        "B": [["codegen verify", "Layer B", False]],
        "C1": [["validate + verify + test", "Layer C1", False]],
        "C1cs": [["capability cost (shard ${{ matrix.shard }}/2)", "Layer C1cs", False]],
        "E7": [["interop", "Layer E7", False]],
        "Fz": [["fuzz", "Layer Fz", False]],
        "Q": [["cross-mcu", "Layer Q", False]],
    }}

    def job(name: str, at: str, conclusion: str | None, steps: list[tuple[str, str | None]], status: str = "completed"):
        return {"name": name, "status": status, "conclusion": conclusion, "completed_at": at,
                "steps": [{"name": s, "conclusion": c} for s, c in steps]}

    push = {"id": 10, "created_at": "2026-12-10T01:00:00Z"}
    night = {"id": 11, "created_at": "2026-12-10T02:00:00Z"}
    push_jobs = [
        job("validate + verify + test", "2026-12-10T01:30:00Z", "failure", [("Layer C1", "failure"), ("Layer L", "success")]),
        job("capability cost (shard 1/2)", "2026-12-10T01:20:00Z", "success", [("Layer C1cs", "success")]),
        job("capability cost (shard 2/2)", "2026-12-10T01:21:00Z", "success", [("Layer C1cs", "skipped")]),
        job("codegen verify", "2026-12-10T01:05:00Z", "cancelled", []),
        job("cross-mcu", "2026-12-10T01:40:00Z", "failure", [("Layer Q", "timed_out")]),
    ]
    night_jobs = [
        job("validate + verify + test", "2026-12-10T02:01:00Z", "skipped", []),
        job("fuzz", "", None, [("Layer Fz", None)], status="in_progress"),
    ]
    runs = [(night, night_jobs, set()), (push, push_jobs, {("capability cost (shard 2/2)", "Layer C1cs")})]
    got = verdict(derivation, sha, other, runs)
    want = {
        "sha": sha, "at": other, "runs": [11, 10], "lanes": ["B", "C1", "C1cs", "E7", "Fz", "Q"],
        "jobs": ["capability cost (shard 1/2)", "capability cost (shard 2/2)", "codegen verify", "cross-mcu", "fuzz",
                 "interop", "validate + verify + test"],
        "reds": [{"lane": "C1", "job": "validate + verify + test", "conclusion": "failure"},
                 {"lane": "Q", "job": "cross-mcu", "conclusion": "timed_out"}],
        "unjudged": [{"lane": "B", "job": "codegen verify", "why": "cancelled"},
                     {"lane": "E7", "job": "interop", "why": "no job"},
                     {"lane": "Fz", "job": "fuzz", "why": "in progress"}],
    }
    expect("a lane step's newest judging instance is its verdict, a reused step a pass, the rest unjudged",
           got == want, json.dumps(got, sort_keys=True))
    expect("a run that did not run the job does not hide the run that judged it",
           {"lane": "C1", "job": "validate + verify + test", "conclusion": "failure"} in got["reds"])
    unreused = verdict(derivation, sha, sha, [(push, push_jobs, set())])
    expect("a skipped step no plan says was reused is not judged",
           {"lane": "C1cs", "job": "capability cost (shard 2/2)", "why": "skipped"} in unreused["unjudged"]
           and unreused["run"] == 10 and "runs" not in unreused, unreused)
    newer_pass = verdict(derivation, sha, sha, [
        ({"id": 12}, [job("validate + verify + test", "2026-12-10T03:00:00Z", "success", [("Layer C1", "success")])], set()),
        (push, push_jobs, set())])
    expect("a newer pass of the same job replaces an older red",
           not any(r["lane"] == "C1" for r in newer_pass["reds"]), newer_pass)
    none = verdict(derivation, sha, sha, [])
    expect("no run: null, and every lane's job not judged",
           none["run"] is None and none["reds"] == [] and len(none["unjudged"]) == 6
           and {u["why"] for u in none["unjudged"]} == {"no job"}, none)

    # Reading the runs of a commit: red if a run named for another commit is taken, a candidate's
    # run named for this one is missed, or a failed read is answered.
    def fetcher(pages: dict[str, object]) -> Fetch:
        def fetch(path: str) -> bytes:
            if path not in pages:
                raise Unreadable(f"no page {path}")
            got = pages[path]
            return got if isinstance(got, bytes) else json.dumps(got).encode()
        return fetch

    base = f"repos/o/r/actions/workflows/{WORKFLOW}/runs"
    pages = {
        f"{base}?head_sha={sha}&per_page=100": {"workflow_runs": [
            {"id": 1, "display_title": "fix(x): a landing", "created_at": "2026-12-10T01:00:00Z"},
            {"id": 2, "display_title": f"CI @ {other}", "created_at": "2026-12-10T01:10:00Z"},
            {"id": 3, "display_title": "CI night", "created_at": "2026-12-10T01:20:00Z"}]},
        f"{base}?event=workflow_dispatch&per_page=100&page=1": {"workflow_runs": [
            {"id": 4, "display_title": f"CI night @ {sha}", "created_at": "2026-12-10T01:30:00Z"},
            {"id": 5, "display_title": f"CI @ {other}", "created_at": "2026-12-10T01:40:00Z"},
            {"id": 3, "display_title": "CI night", "created_at": "2026-12-10T01:20:00Z"}]},
    }
    found = [r["id"] for r in read_runs(fetcher(pages), "o/r", sha, ["CI night", "CI"])]
    expect("the runs of a commit: its own, and the candidate's named for it, newest first", found == [4, 3, 1], found)
    try:
        read_runs(fetcher({}), "o/r", sha, ["CI"])
        expect("a failed read is refused", False)
    except Unreadable:
        expect("a failed read is refused", True)
    try:
        read_runs(fetcher({f"{base}?head_sha={sha}&per_page=100": {"runs": []}}), "o/r", sha, ["CI"])
        expect("a page without its runs is refused", False)
    except Unreadable:
        expect("a page without its runs is refused", True)
    jobs_pages = {"repos/o/r/actions/runs/7/jobs?per_page=100&page=1": {"total_count": 3, "jobs": [{"id": 1}, {"id": 2}]},
                  "repos/o/r/actions/runs/7/jobs?per_page=100&page=2": {"total_count": 3, "jobs": [{"id": 3}]}}
    expect("the jobs of a run, page by page",
           [j["id"] for j in read_jobs(fetcher(jobs_pages), "o/r", 7)] == [1, 2, 3])
    short = {"repos/o/r/actions/runs/7/jobs?per_page=100&page=1": {"total_count": 3, "jobs": [{"id": 1}]},
             "repos/o/r/actions/runs/7/jobs?per_page=100&page=2": {"total_count": 3, "jobs": []}}
    try:
        read_jobs(fetcher(short), "o/r", 7)
        expect("a run whose pages hold fewer jobs than they count is refused", False)
    except Unreadable:
        expect("a run whose pages hold fewer jobs than they count is refused", True)

    held = io.BytesIO()
    with zipfile.ZipFile(held, "w") as zf:
        zf.writestr(PLAN_FILE, json.dumps({"units": [
            {"job_name": "j (1)", "name": "Layer X", "lane": "X", "reused": True},
            {"job_name": "j (2)", "name": "Layer X", "lane": "X", "reused": False},
            {"job_name": "k", "name": "", "lane": None, "reused": True}]}))
    listing = f"repos/o/r/actions/runs/8/artifacts?name={PLAN_ARTIFACT}"
    plan_pages = {listing: {"artifacts": [{"name": PLAN_ARTIFACT, "expired": False,
                                           "archive_download_url": "https://api.github.com/repos/o/r/actions/artifacts/9/zip"}]},
                  "repos/o/r/actions/artifacts/9/zip": held.getvalue()}
    expect("the steps a run's plan reused, lane steps alone",
           read_reused(fetcher(plan_pages), "o/r", 8) == {("j (1)", "Layer X")})
    expect("a run with no plan reused nothing", read_reused(fetcher({listing: {"artifacts": []}}), "o/r", 8) == set())
    expect("an unreadable plan reused nothing",
           read_reused(fetcher({**plan_pages, "repos/o/r/actions/artifacts/9/zip": b"not a zip"}), "o/r", 8) == set())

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

    # What a submodule gives the unpacked tree: what cargo reads of its graph, nothing else.
    sub = git_tree.MemoryTree({"rt/Cargo.toml": '[package]\nname = "rt"\nversion = "0.1.0"\n',
                               "rt/src/lib.rs": "pub fn r() {}\n", "rt/build.rs": "fn main() {}\n",
                               "docs/big.md": "not read\n", "tools/x.py": "print()\n"}, {})
    with tempfile.TemporaryDirectory(prefix="wz-dll-lanes-selftest-") as tmp:
        placed = place_graph(lane_graph, sub, Path(tmp) / "vendor" / "sub")
        listed = sorted(str(p.relative_to(tmp)) for p in Path(tmp).rglob("*") if p.is_file())
    expect("a submodule's manifests and target files are placed, its other files not",
           placed == 3 and listed == ["vendor/sub/rt/Cargo.toml", "vendor/sub/rt/build.rs", "vendor/sub/rt/src/lib.rs"],
           (placed, listed))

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

    asked: list[str] = []

    def counted(path: str) -> bytes:
        asked.append(path)
        return path.encode()

    once = remembered(counted)
    expect("each path is fetched once in a process", [once("a"), once("b"), once("a")] == [b"a", b"b", b"a"]
           and asked == ["a", "b"], asked)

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
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--derive", metavar="REV", help=argparse.SUPPRESS)
    ap.add_argument("--at", metavar="REV")
    ap.add_argument("--repo", metavar="OWNER/NAME")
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
            print(json.dumps(derive(Path(args.root), args.derive), sort_keys=True))
            return ANSWERED
        root = checkout_root(Path.cwd())
        if args.check:
            return check(root)
        if args.lanes:
            at = commit_of(root, args.at or "HEAD")
            print(json.dumps(derivation(root, at), sort_keys=True))
            return ANSWERED
        shas = [commit_of(root, rev) for rev in args.reds]
        at = commit_of(root, args.at) if args.at else None
        repo = args.repo or origin_repo(root)
        fetch = remembered(gh_fetch)
        memo: dict[str, dict] = {}
        for sha in shas:
            print(json.dumps(reds(root, sha, at or sha, repo, fetch, memo), sort_keys=True), flush=True)
        return ANSWERED
    except Refusal as err:
        print(f"dll-lanes: {err}", file=sys.stderr)
        return USAGE
    except Unreadable as err:
        print(f"dll-lanes: the runs could not be read: {err}", file=sys.stderr)
        return UNREADABLE


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
