#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3768 (no register item) -- Layer C1cn is split into a census half and a builds half, and
the halves must both run.

## Why this exists

Layer C1cn asks two questions of every crate that has a non-default feature: does the
code behind the feature compile (the builds: the compile gate, the domain bundles, the
lifecycle guard), and does anything run the tests only that feature reaches (the census).
The census is sharded over the crates; the builds ran once, in the last shard. That shard
read 93 percent of its 1800 s budget while the first read half of it, because the builds
are most of its time and no choice of census positions moves them.

`WZ_C1CN_PART` splits the layer: `census` runs the census slice of the job's shard and
none of the builds, `builds` runs the builds and no census. The workflow then has one job
of each kind, and that is a pair of facts in two places, which is the shape every gate of
this directory exists to bind. Drop the builds job and the crates stop being compiled with
their features while every job stays green; run the builds twice and a job pays for
nothing.

## What it checks

    1. every job that runs `--layer C1cn` sets `WZ_C1CN_PART` to `census` or `builds`
    2. exactly one job sets `builds`
    3. at least one job sets `census`, and a census job names its shard
       (`WZ_CENSUS_SHARD`) and the count (`WZ_CENSUS_SHARDS`)

## The join

A sharded census lists UNITS and judges nothing: a member's population and its legs may lie in
two shards, so its verdict is the join's (`WZ_C1CN_PART=join`, `nondefault-tests-gate.sh
--census-join`), which reads every shard's units. Drop the join, or let it start before a shard
ends, and the census lists everything and judges nothing while every job stays green. So, when a
census job has more than one shard:

    4. it names where its units go (`WZ_CENSUS_OUT`) and hands that directory on with
       `actions/upload-artifact` under `if: always()`, so a shard that failed still hands on
       what it listed and the join names only what is truly missing
    5. exactly one job sets `join`; it `needs` every census job, runs under `if: always()`,
       names its directory (`WZ_CENSUS_JOIN_DIR`) and fills it with
       `actions/download-artifact`, whose `pattern` takes every name the census jobs upload

An unsharded census judges itself, and a join beside it is a finding: it would judge nothing.

## One workflow

The jobs are read from every hosted workflow (`runci_plan.HOSTED_WORKFLOWS`), and the jobs that
run the layer must all be jobs of one of them: a join `needs` only jobs of its own workflow, and
a census in one workflow with its builds in another is two runs that are never judged together.
"""

from __future__ import annotations

import pathlib
import sys

import yaml

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from runci_plan import HOSTED_WORKFLOWS  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
LAYER = "--layer C1cn"
PARTS = ("census", "builds", "join")


def _runs_layer(job: dict) -> bool:
    return any(
        isinstance(step, dict) and LAYER in str(step.get("run", ""))
        for step in (job.get("steps") or [])
    )


def workflow_of_layer(workflows: dict[str, dict]) -> tuple[str | None, list[str]]:
    """The one workflow (by path) whose jobs run the layer, and the findings when there is not
    exactly one. None with no finding when no workflow runs it: `findings` of an empty workflow
    then says that no job runs either half."""
    running = [
        path for path, doc in workflows.items()
        if any(isinstance(job, dict) and _runs_layer(job)
               for job in ((doc or {}).get("jobs") or {}).values())
    ]
    if len(running) > 1:
        return None, [f"Layer C1cn runs in jobs of {len(running)} workflows {running}; a join "
                      f"needs only jobs of its own workflow, so every half must be in one"]
    return (running[0] if running else None), []


def findings(workflow: dict) -> list[str]:
    jobs = workflow.get("jobs") or {}
    out: list[str] = []
    parts: dict[str, list[str]] = {part: [] for part in PARTS}
    for name, job in jobs.items():
        if not isinstance(job, dict) or not _runs_layer(job):
            continue
        env = job.get("env") or {}
        part = str(env.get("WZ_C1CN_PART", ""))
        if part not in PARTS:
            out.append(
                f"job `{name}` runs Layer C1cn with WZ_C1CN_PART={part!r}, "
                f"which is none of {PARTS}"
            )
            continue
        parts[part].append(name)
        if part == "census" and not (
            "WZ_CENSUS_SHARD" in env and "WZ_CENSUS_SHARDS" in env
        ):
            out.append(f"census job `{name}` does not name its shard and the shard count")
    out.extend(join_findings(jobs, parts["census"], parts["join"]))
    if len(parts["builds"]) != 1:
        out.append(
            f"Layer C1cn's builds run in {len(parts['builds'])} job(s) "
            f"{parts['builds']}, not exactly one"
        )
    if not parts["census"]:
        out.append("no job runs the census half of Layer C1cn")
    return out


def _uses(job: dict, action: str) -> list[dict]:
    return [
        step for step in (job.get("steps") or [])
        if isinstance(step, dict) and str(step.get("uses", "")).split("@", 1)[0] == action
    ]


def _always(node: dict) -> bool:
    return "always()" in str(node.get("if", ""))


def _sharded(job: dict) -> bool:
    try:
        return int(str((job.get("env") or {}).get("WZ_CENSUS_SHARDS", "1"))) > 1
    except ValueError:
        return False


def join_findings(jobs: dict, census: list[str], joins: list[str]) -> list[str]:
    """Checks 4 and 5 of the docstring."""
    out: list[str] = []
    sharded = [name for name in census if _sharded(jobs[name])]
    if not sharded:
        if joins:
            out.append(f"join job(s) {joins} beside a census that is not sharded: it judges "
                       f"itself, so the join would judge nothing")
        return out
    prefixes: set[str] = set()
    for name in sharded:
        job = jobs[name]
        where = str((job.get("env") or {}).get("WZ_CENSUS_OUT", ""))
        if not where:
            out.append(f"sharded census job `{name}` names no WZ_CENSUS_OUT, so its units go "
                       f"nowhere the join can read")
            continue
        uploads = [s for s in _uses(job, "actions/upload-artifact")
                   if str((s.get("with") or {}).get("path", "")).rstrip("/") == where.rstrip("/")]
        if not uploads:
            out.append(f"sharded census job `{name}` does not upload its WZ_CENSUS_OUT "
                       f"({where}) with actions/upload-artifact")
            continue
        for step in uploads:
            if not _always(step):
                out.append(f"census job `{name}` uploads its units without `if: always()`, "
                           f"so a shard that failed hands the join nothing it listed")
            prefixes.add(str((step.get("with") or {}).get("name", "")).split("${{", 1)[0])
    if len(joins) != 1:
        out.append(f"the sharded census is joined by {len(joins)} job(s) {joins}, not exactly "
                   f"one: no job judges it, or two judge it twice")
        return out
    name = joins[0]
    job = jobs[name]
    needs = job.get("needs") or []
    needs = [needs] if isinstance(needs, str) else list(needs)
    for shard_job in sharded:
        if shard_job not in needs:
            out.append(f"join job `{name}` does not need census job `{shard_job}`, so it may "
                       f"judge before that job's units exist")
    if not _always(job):
        out.append(f"join job `{name}` runs without `if: always()`: a failed shard would skip "
                   f"it, and the units that did arrive would be judged by nobody")
    where = str((job.get("env") or {}).get("WZ_CENSUS_JOIN_DIR", ""))
    downloads = [s for s in _uses(job, "actions/download-artifact")
                 if str((s.get("with") or {}).get("path", "")).rstrip("/") == where.rstrip("/")]
    if not where or not downloads:
        out.append(f"join job `{name}` does not fill its WZ_CENSUS_JOIN_DIR ({where!r}) with "
                   f"actions/download-artifact")
        return out
    patterns = {str((s.get("with") or {}).get("pattern", "")) for s in downloads}
    for prefix in sorted(prefixes):
        if f"{prefix}*" not in patterns:
            out.append(f"join job `{name}` downloads {sorted(patterns)}, which does not take "
                       f"the census's uploads named {prefix}<shard>")
    return out


def selftest() -> int:
    def job(part, extra=None, steps=None, **keys):
        env = {"WZ_C1CN_PART": part} if part else {}
        env.update(extra or {})
        out = {"env": env, "steps": [*(steps or []), {"run": f"bash scripts/run-ci.sh {LAYER}"}]}
        out.update(keys)
        return out

    # Unsharded: the census judges itself.
    shard = {"WZ_CENSUS_SHARD": "0", "WZ_CENSUS_SHARDS": "1"}
    good = {"jobs": {"a": job("census", shard), "b": job("builds"), "c": {"steps": []}}}
    assert findings(good) == [], findings(good)
    # The builds job dropped: the defect this gate exists for.
    assert any("not exactly one" in f for f in findings({"jobs": {"a": job("census", shard)}}))
    # The builds run twice.
    twice = {"jobs": {"a": job("census", shard), "b": job("builds"), "c": job("builds")}}
    assert any("not exactly one" in f for f in findings(twice))
    # No census.
    assert any("census half" in f for f in findings({"jobs": {"b": job("builds")}}))
    # A job that runs the layer with no part, or a misspelt one.
    assert any("none of" in f for f in findings({"jobs": {"a": job(None), "b": job("builds")}}))
    assert any("none of" in f for f in findings({"jobs": {"a": job("build")}}))
    # A census job that does not name its shard.
    assert any("shard" in f for f in findings({"jobs": {"a": job("census"), "b": job("builds")}}))
    # A job that does not run the layer is not in the population.
    assert findings({"jobs": {"a": job("census", shard), "b": job("builds"), "c": {"steps": [{"run": "true"}]}}}) == []
    # A join beside a census that judges itself.
    beside = {"jobs": {"a": job("census", shard), "b": job("builds"), "j": job("join")}}
    assert any("not sharded" in f for f in findings(beside))

    # Sharded: the shards hand their units on, and one join that waits for them judges them.
    sharded = {"WZ_CENSUS_SHARD": "${{ matrix.shard }}", "WZ_CENSUS_SHARDS": "2",
               "WZ_CENSUS_OUT": "units"}
    upload = {"uses": "actions/upload-artifact@v4", "if": "always()",
              "with": {"name": "units-${{ matrix.shard }}", "path": "units/"}}
    download = {"uses": "actions/download-artifact@v4",
                "with": {"pattern": "units-*", "path": "got", "merge-multiple": True}}

    def joined(census=None, join=None, extra=None):
        jobs = {"a": census or {**job("census", sharded), "steps": [
                    {"run": f"bash scripts/run-ci.sh {LAYER}"}, upload]},
                "b": job("builds"),
                "j": join or job("join", {"WZ_CENSUS_JOIN_DIR": "got"}, [download],
                                 needs="a", **{"if": "always()"})}
        jobs.update(extra or {})
        return {"jobs": jobs}

    assert findings(joined()) == [], findings(joined())
    # The join dropped: every shard lists and nothing judges.
    no_join = joined()
    del no_join["jobs"]["j"]
    assert any("joined by 0 job(s)" in f for f in findings(no_join)), findings(no_join)
    # Two joins.
    two = joined(extra={"k": job("join", {"WZ_CENSUS_JOIN_DIR": "got"}, [download], needs="a",
                                 **{"if": "always()"})})
    assert any("joined by 2 job(s)" in f for f in findings(two)), findings(two)
    # A join that does not wait for a shard, or that a failed shard skips.
    early = joined(join=job("join", {"WZ_CENSUS_JOIN_DIR": "got"}, [download], **{"if": "always()"}))
    assert any("does not need census job" in f for f in findings(early)), findings(early)
    skipped = joined(join=job("join", {"WZ_CENSUS_JOIN_DIR": "got"}, [download], needs=["a"]))
    assert any("if: always()" in f for f in findings(skipped)), findings(skipped)
    # A join that does not fill its directory, or downloads another name.
    empty = joined(join=job("join", {"WZ_CENSUS_JOIN_DIR": "got"}, [], needs="a",
                            **{"if": "always()"}))
    assert any("does not fill" in f for f in findings(empty)), findings(empty)
    other = {**download, "with": {**download["with"], "pattern": "other-*"}}
    wrong = joined(join=job("join", {"WZ_CENSUS_JOIN_DIR": "got"}, [other], needs="a",
                            **{"if": "always()"}))
    assert any("does not take" in f for f in findings(wrong)), findings(wrong)
    # A shard whose units go nowhere, or go only when it passed.
    nowhere = joined(census={**job("census", {**sharded, "WZ_CENSUS_OUT": ""})})
    assert any("names no WZ_CENSUS_OUT" in f for f in findings(nowhere)), findings(nowhere)
    kept = joined(census={**job("census", sharded)})
    assert any("does not upload" in f for f in findings(kept)), findings(kept)
    passed_only = joined(census={**job("census", sharded), "steps": [
        {"run": f"bash scripts/run-ci.sh {LAYER}"}, {**upload, "if": "success()"}]})
    assert any("without `if: always()`" in f for f in findings(passed_only)), findings(passed_only)

    # The halves in two workflows: the join cannot need a job of the other one.
    runs = {"jobs": {"a": job("census", shard)}}
    builds = {"jobs": {"b": job("builds")}}
    idle = {"jobs": {"c": {"steps": [{"run": "true"}]}}}
    assert workflow_of_layer({"p.yml": idle, "n.yml": good}) == ("n.yml", [])
    assert workflow_of_layer({"p.yml": idle}) == (None, [])
    path, split = workflow_of_layer({"p.yml": runs, "n.yml": builds})
    assert path is None and any("2 workflows" in f for f in split), split
    print("c1cn-part-binding selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv not in ([], ["--check"]):
        print("usage: c1cn_part_binding.py [--selftest | --check]", file=sys.stderr)
        return 2
    workflows = {str(p): yaml.safe_load((ROOT / p).read_text(encoding="utf-8")) or {}
                 for p in HOSTED_WORKFLOWS}
    path, problems = workflow_of_layer(workflows)
    workflow = workflows[path] if path is not None else {"jobs": {}}
    problems = problems or findings(workflow)
    for problem in problems:
        print(f"c1cn-part-binding: FAIL -- {problem}", file=sys.stderr)
    if problems:
        return 1
    jobs = workflow["jobs"]
    def part(name: str) -> list[str]:
        return [n for n, j in jobs.items() if isinstance(j, dict) and _runs_layer(j)
                and (j.get("env") or {}).get("WZ_C1CN_PART") == name]

    print(f"c1cn-part-binding: OK -- census in {part('census')}, joined in {part('join')}, "
          f"builds in one job, all of {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
