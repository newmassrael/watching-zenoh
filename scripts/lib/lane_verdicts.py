#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4997 (no register item) -- a hosted run runs only the lanes whose digest moved since a hosted
run passed them; the others reuse that pass and say whose it is (docs/design/hosted-verdict-flow.md,
2.7).

## The key

A lane step of a hosted workflow (a step whose whole run is `bash scripts/run-ci.sh --layer <lane>`)
is one instance per value of its job's matrix (`Step`). Its verdict is keyed by K (`hosted_key`): the
lane's digest D(L, t) at the run's head (`lane_digest.digest`, the sum `scripts/verify-once.sh` keys
a lane by, read with `hosted_reader` so a runner's machine is its image), and what D does not hold
and a hosted verdict depends on: the runner image (`ImageOS`, `ImageVersion`), the runner's OS and
arch, the step's env and matrix value, the job's `runs-on`, and each `uses:` of the job resolved to
the commit its ref names (a local action by the tree of its directory). A step whose unit is opaque
or of class S, whose job runs on another kind of runner than the plan, or whose job's matrix is not
one list of values, has no key and always runs.

## The plan

`--plan` runs first in a run: for each lane step it computes K and looks it up in the newest manifest
of passes (`Manifest`). A K the manifest holds and does not distrust is reused, unless the step is
drawn for the audit (`audited`, a night's runs only). It writes the job outputs `reuse` (the step ids
reused) and `jobs` (the jobs with a step to run, with every job they need), the run's reading as
`lane-plan.json`, and with --apply a commit status on the head for each reused step (context
`lane <step id>`, naming the run and commit whose pass it reuses). `--observe` plans and writes all of
that but reuses nothing. Any failure of the plan writes a plan that reuses nothing and runs every
job: a plan never skips what it could not judge.

## The record

`--record` runs when a run ends: it reads the run's jobs and their steps, and each planned step that
ran and passed enters the manifest under its K, recomputed with the image its job ran on when that
differs from the plan's (`job_image`, read from the job's log). A red, a skipped, a cancelled or a
timed-out step enters nothing; a reused step's entry is marked used. A step drawn for the audit that
failed while the manifest held its K as a pass is an audit red: the key is distrusted, never reused
again, and the record exits 1 naming the lane and both runs (the lane's declaration leaves out
something it reads). Entries unused for `KEEP_DAYS` leave it.

    lane_verdicts.py --plan --out <dir> [--manifest <file>] [--audit] [--observe] [--run <id>]
                     [--repo <o/r>] [--apply]
    lane_verdicts.py --record --run <id> --attempt <n> --plan-file <file> --repo <o/r>
                     [--manifest <file>] --out <file>
    lane_verdicts.py --check     the plan of HEAD with no manifest: every lane step's key, and the
                                 seconds lane_digest took cold (an empty plan store)
    lane_verdicts.py --selftest
"""

from __future__ import annotations

import datetime as dt
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = "wz-hosted-lane-verdict/1"
#: The workflows whose lane steps a plan reads, and which share one manifest.
WORKFLOWS = (".github/workflows/ci.yml", ".github/workflows/nightly.yml")
LANE = re.compile(r"^bash scripts/run-ci\.sh --layer ([A-Za-z0-9]+)$")
MATRIX_REF = re.compile(r"\$\{\{\s*matrix\.([A-Za-z0-9_-]+)\s*\}\}")
#: The cache key prefix of the manifest; each publisher saves `<prefix><run>-<attempt>`.
MANIFEST_PREFIX = "lane-verdicts-"
#: How long an entry no run has reused stays in the manifest.
KEEP_DAYS = 30
#: The share of the steps a night would reuse that it runs anyway, to find a declaration that
#: leaves out an input (2.7, "The audit"): first a quarter, raised when an audit red appears.
AUDIT_SHARE = 0.25
#: The context of the commit status a reused step's verdict is set with.
STATUS_PREFIX = "lane "
STATUS_DESCRIPTION_MAX = 140
#: The runner a plan runs on; a step of a job on another kind of runner is never reused, since the
#: plan cannot read that runner's image.
PLAN_RUNNER = "ubuntu-22.04"


class Step(NamedTuple):
    """One instance of a lane step: one per value of its job's matrix, when the job has one."""
    workflow: str
    job: str
    name: str
    job_name: str
    lane: str
    matrix: tuple[str, str] | None
    env: dict
    runs_on: str
    uses: tuple[str, ...]
    #: Why the step can have no key, or "".
    unkeyed: str = ""

    @property
    def id(self) -> str:
        return f"{self.job}/{self.lane}" + (f"/{self.matrix[1]}" if self.matrix else "")


# -- pure: steps, keys, the plan, the record -------------------------------------------------------


def _canon(value: object) -> bytes:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()


def _sub(text: object, matrix: tuple[str, str] | None) -> str:
    text = "" if text is None else str(text)
    if matrix is None:
        return text
    return MATRIX_REF.sub(lambda m: matrix[1] if m.group(1) == matrix[0] else m.group(0), text)


def matrix_values(job: dict) -> tuple[str | None, list[str] | None, str]:
    """The job's matrix as (key, values, ""): (None, None, "") for a job with none; a matrix that is
    not one key with a list of plain values is said, and its steps get no key."""
    strategy = job.get("strategy") or {}
    if "matrix" not in strategy:
        return None, None, ""
    matrix = strategy["matrix"]
    if not isinstance(matrix, dict) or len(matrix) != 1:
        return None, None, "its job's matrix is not one key"
    (key, values), = matrix.items()
    if not isinstance(values, list) or not all(isinstance(v, (str, int, float)) for v in values):
        return None, None, "its job's matrix is not a list of values"
    return str(key), [str(v) for v in values], ""


def job_name(job: dict, job_id: str, instance: tuple[str, str] | None) -> str:
    """The name a run gives the job's instance: its name with the matrix value in it, or, when the
    name does not use it, GitHub's `<name> (<value>)`."""
    name = str(job.get("name") or job_id)
    if instance is None:
        return name
    named = _sub(name, instance)
    return named if named != name else f"{name} ({instance[1]})"


def steps(workflow: str, doc: dict) -> list[Step]:
    """Every lane step instance of a workflow, in its order."""
    out: list[Step] = []
    top = doc.get("env") or {}
    for job_id, job in (doc.get("jobs") or {}).items():
        key, values, why = matrix_values(job)
        instances: list[tuple[str, str] | None] = [None] if key is None else [(key, v) for v in values or []]
        uses = tuple(str(s["uses"]) for s in job.get("steps") or [] if s.get("uses"))
        for instance in instances:
            runs_on = _sub(job.get("runs-on"), instance)
            for step in job.get("steps") or []:
                m = LANE.match(str(step.get("run") or "").strip())
                if not m:
                    continue
                env = {str(k): _sub(v, instance)
                       for k, v in {**top, **(job.get("env") or {}), **(step.get("env") or {})}.items()}
                unkeyed = why or ("" if runs_on == PLAN_RUNNER
                                  else f"its job runs on {runs_on!r}, not the plan's {PLAN_RUNNER}")
                out.append(Step(workflow, str(job_id), _sub(step.get("name") or "", instance),
                                job_name(job, str(job_id), instance), m.group(1), instance, env, runs_on, uses,
                                unkeyed))
    return out


def units_of(step: Step, units: dict[str, dict], parted: dict[str, tuple[str, list[str]]]) -> list[str]:
    """The units of `lane_digest.lanes` a step runs: its lane's part when the step's env names one,
    else the whole lane, else every part of a parted lane (a job that shards a lane by a key of its
    own runs some of its parts, and which ones is the lane's to say); none for a lane the
    declaration does not hold."""
    if step.lane in parted:
        part = step.env.get(parted[step.lane][0])
        if part and f"{step.lane}:{part}" in units:
            return [f"{step.lane}:{part}"]
    if step.lane in units:
        return [step.lane]
    return sorted(u for u in units if u.startswith(step.lane + ":"))


def joint_digest(digests: list[tuple[str, str]]) -> str:
    """One digest for a step that runs several units: one unit's own, else the sum of every one."""
    if len(digests) == 1:
        return digests[0][1]
    return hashlib.sha256(_canon(sorted(digests))).hexdigest()


def hosted_key(digest: str, step: Step, image: dict, uses: dict[str, str]) -> str:
    """K: the lane's digest and what a hosted verdict depends on beyond it."""
    doc = {"schema": SCHEMA, "digest": digest, "workflow": step.workflow, "job": step.job, "lane": step.lane,
           "matrix": list(step.matrix) if step.matrix else None, "env": step.env, "runs_on": step.runs_on,
           "image": image, "uses": [[u, uses.get(u)] for u in step.uses]}
    return hashlib.sha256(_canon(doc)).hexdigest()


def audited(key: str, day: str, share: float = AUDIT_SHARE) -> bool:
    """Whether a night of `day` runs the step of `key` anyway: a draw by the key and the day, so each
    key is drawn within a few nights and anyone reads the draw back the same."""
    return int(hashlib.sha256(f"{key}/{day}".encode()).hexdigest()[:8], 16) < share * 0x100000000


class Manifest(NamedTuple):
    entries: dict[str, dict]
    distrusted: frozenset[str]

    @staticmethod
    def read(text: str | None) -> "Manifest":
        if not text:
            return Manifest({}, frozenset())
        doc = json.loads(text)
        if doc.get("schema") != SCHEMA:
            return Manifest({}, frozenset())
        return Manifest(dict(doc.get("entries") or {}), frozenset(doc.get("distrusted") or ()))

    def text(self) -> str:
        return json.dumps({"schema": SCHEMA, "entries": self.entries, "distrusted": sorted(self.distrusted)},
                          sort_keys=True, indent=1) + "\n"

    def pass_of(self, key: str) -> dict | None:
        return None if key in self.distrusted else self.entries.get(key)


class Planned(NamedTuple):
    step: Step
    unit: str | None
    digest: str | None
    key: str | None
    reused: dict | None
    audit: bool
    why: str


KeyOf = Callable[[Step], "tuple[str | None, str | None, str | None, str]"]


def decide(found: list[Step], key_of: KeyOf, manifest: Manifest, audit_day: str | None,
           observe: bool = False) -> list[Planned]:
    """Each step's plan: `key_of` gives (unit, digest, key, why it has no key). `observe` reuses
    nothing and says what it would have reused."""
    out = []
    for step in found:
        unit, digest, key, why = key_of(step)
        if key is None:
            out.append(Planned(step, unit, digest, None, None, False, why or "no key"))
            continue
        held = manifest.pass_of(key)
        if held is None:
            out.append(Planned(step, unit, digest, key, None, False,
                               "distrusted by an audit" if key in manifest.distrusted else "no pass at this key"))
        elif audit_day is not None and audited(key, audit_day):
            out.append(Planned(step, unit, digest, key, None, True, "drawn for the audit"))
        elif observe:
            out.append(Planned(step, unit, digest, key, None, False,
                               f"observed: a pass of run {held.get('run')} at this key"))
        else:
            out.append(Planned(step, unit, digest, key, held, False, "a pass at this key"))
    return out


def jobs_to_run(planned: list[Planned], docs: dict[str, dict]) -> list[str]:
    """The jobs of the workflows with a step to run, every job with no lane step, and every job a
    running job needs; as `<workflow>:<job>` ids."""
    run: set[str] = set()
    laned: set[str] = set()
    for p in planned:
        jid = f"{p.step.workflow}:{p.step.job}"
        laned.add(jid)
        if p.reused is None:
            run.add(jid)
    needs: dict[str, list[str]] = {}
    for wf, doc in docs.items():
        for job_id, job in (doc.get("jobs") or {}).items():
            jid = f"{wf}:{job_id}"
            if jid not in laned:
                run.add(jid)
            n = job.get("needs") or []
            needs[jid] = [f"{wf}:{x}" for x in ([n] if isinstance(n, str) else n)]
    todo = list(run)
    while todo:
        for need in needs.get(todo.pop(), []):
            if need not in run:
                run.add(need)
                todo.append(need)
    return sorted(run)


def status_of(p: Planned) -> tuple[str, str]:
    """The context and description of a reused step's commit status."""
    held = p.reused or {}
    text = (f"reused: run {held.get('run')} at {str(held.get('commit', ''))[:12]}, "
            f"digest {str(p.digest or '')[:12]}")
    return STATUS_PREFIX + p.step.id, text[:STATUS_DESCRIPTION_MAX]


def plan_doc(planned: list[Planned], run: str, commit: str, image: dict, failed: str = "",
             uses: dict[str, str] | None = None) -> dict:
    return {"schema": SCHEMA, "run": run, "commit": commit, "image": image, "failed": failed, "uses": uses or {},
            "steps": [{"id": p.step.id, "workflow": p.step.workflow, "job": p.step.job, "job_name": p.step.job_name,
                       "name": p.step.name, "lane": p.step.lane, "unit": p.unit, "digest": p.digest, "key": p.key,
                       "reused": p.reused, "audit": p.audit, "why": p.why,
                       "matrix": list(p.step.matrix) if p.step.matrix else None, "env": p.step.env,
                       "runs_on": p.step.runs_on, "uses": list(p.step.uses)} for p in planned]}


def _stamp_time(text: object) -> dt.datetime:
    return dt.datetime.fromisoformat(str(text).replace("Z", "+00:00"))


def record(manifest: Manifest, plan: dict, outcomes: dict[tuple[str, str], str | None], run: str, attempt: int,
           now: dt.datetime, rekey: Callable[[dict], str | None]) -> tuple[Manifest, list[str]]:
    """The manifest after a run of the plan `plan`: `outcomes` maps (job display name, step name) to
    the step's conclusion; `rekey` gives a planned step's key under the image its job ran on (None
    keeps the plan's). Returns the new manifest and a line for each audit red."""
    entries = dict(manifest.entries)
    distrusted = set(manifest.distrusted)
    reds: list[str] = []
    stamp = now.strftime("%Y-%m-%dT%H:%M:%SZ")
    commit = str(plan.get("commit") or "")
    for s in plan.get("steps") or []:
        if s.get("key") is None:
            continue
        if s.get("reused"):
            if s["key"] in entries:
                entries[s["key"]] = {**entries[s["key"]], "used": stamp}
            continue
        got = outcomes.get((s["job_name"], s["name"]))
        key = rekey(s) or s["key"]
        if got == "success":
            entries[key] = {"lane": s["lane"], "unit": s["unit"], "step": s["id"], "run": run, "attempt": attempt,
                            "commit": commit, "at": stamp, "used": stamp, "digest": s["digest"]}
        elif got in ("failure", "timed_out") and s.get("audit") and key in entries:
            held = entries.pop(key)
            distrusted.add(key)
            reds.append(f"audit red: {s['id']} ({s['unit']}) failed in run {run} at {commit[:12]} under the key "
                        f"{key[:12]} that run {held.get('run')} at {str(held.get('commit', ''))[:12]} passed: the "
                        f"lane's declaration leaves out something it reads")
    horizon = now - dt.timedelta(days=KEEP_DAYS)
    entries = {k: v for k, v in entries.items() if _stamp_time(v.get("used") or v.get("at")) >= horizon}
    return Manifest(entries, frozenset(distrusted)), reds


#: The runner image's version in the head of a job's log: the `Version:` line under its `Image:`
#: line. The provisioner's group above it has a `Version:` line of its own, the agent's.
IMAGE_VERSION = re.compile(r"^\S*\s*Image:\s*\S+\s*\n\S*\s*Version:\s*(\S+)\s*$", re.M)


def job_image(log_head: str) -> str | None:
    """The image version a job ran on, from the runner's lines at the top of its log."""
    m = IMAGE_VERSION.search(log_head)
    return m.group(1) if m else None


# -- reading: the tree, the API --------------------------------------------------------------------


def hosted_image(environ: dict | None = None) -> dict:
    env = os.environ if environ is None else environ
    return {"os": env.get("ImageOS"), "version": env.get("ImageVersion"),
            "runner_os": env.get("RUNNER_OS"), "runner_arch": env.get("RUNNER_ARCH")}


def hosted_reader(image: dict) -> Callable[[str | None], dict]:
    """A `lane_digest` env reader for a hosted runner: its machine is its image, and the channel is the
    pin's (exact), so what a probe of the runner would read is named by the two."""
    frozen = json.dumps(image, sort_keys=True)

    def reader(channel: str | None) -> dict:
        return {"hosted_image": frozen, "channel": str(channel), "machine": frozen}
    return reader


def load_docs(root: Path) -> dict[str, dict]:
    import yaml

    return {wf: yaml.safe_load((root / wf).read_text()) for wf in WORKFLOWS if (root / wf).exists()}


def gh(*args: str) -> str:
    return subprocess.run(["gh", *args], capture_output=True, text=True, check=True).stdout


def resolve_uses(found: list[Step], root: Path) -> dict[str, str]:
    """Each `uses:` the steps' jobs name, to the commit its ref names, or for a local action the tree
    of its directory; an action that cannot be resolved maps to nothing, and its steps get no key."""
    out: dict[str, str] = {}
    for u in sorted({u for s in found for u in s.uses}):
        try:
            if u.startswith("./"):
                out[u] = subprocess.run(["git", "-C", str(root), "rev-parse", f"HEAD:{u[2:]}"],
                                        capture_output=True, text=True, check=True).stdout.strip()
            elif "@" in u and not u.startswith("docker://"):
                name, ref = u.rsplit("@", 1)
                repo = "/".join(name.split("/")[:2])
                out[u] = json.loads(gh("api", f"repos/{repo}/commits/{ref}"))["sha"]
        except (subprocess.CalledProcessError, KeyError, ValueError, OSError):
            continue
    return out


def keyer(root: Path, image: dict, uses: dict[str, str]) -> KeyOf:
    import lane_digest
    import runci_plan

    units = {u["id"]: u for u in lane_digest.lanes(root, "HEAD")}
    reader = hosted_reader(image)

    def key_of(step: Step) -> tuple[str | None, str | None, str | None, str]:
        if step.unkeyed:
            return None, None, None, step.unkeyed
        ran = units_of(step, units, runci_plan.PARTED_LANES)
        if not ran:
            return None, None, None, "its lane is not a unit of the declaration"
        unit = ran[0] if len(ran) == 1 else f"{step.lane}:*"
        if any(units[u].get("opaque") for u in ran):
            return unit, None, None, "its unit is opaque"
        if any(units[u].get("class") == "S" for u in ran):
            return unit, None, None, "its unit is of class S"
        if any(x not in uses for x in step.uses):
            return unit, None, None, "an action of its job could not be resolved"
        d = joint_digest([(u, lane_digest.digest(root, "HEAD", u, env_reader=reader)) for u in ran])
        return unit, d, hosted_key(d, step, image, uses), ""
    return key_of


# -- commands --------------------------------------------------------------------------------------


def _outputs(path: str | None, values: dict[str, str]) -> None:
    if path:
        with open(path, "a", encoding="utf-8") as fh:
            fh.writelines(f"{k}={v}\n" for k, v in values.items())


def cmd_plan(out: Path, manifest_path: str | None, audit: bool, observe: bool, run: str, repo: str | None,
             apply: bool) -> int:
    started = time.monotonic()
    image = hosted_image()
    commit = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "HEAD"], capture_output=True,
                            text=True).stdout.strip()
    docs: dict[str, dict] = {}
    planned: list[Planned] = []
    uses: dict[str, str] = {}
    failed = ""
    try:
        docs = load_docs(ROOT)
        found = [s for wf, doc in docs.items() for s in steps(wf, doc)]
        text = Path(manifest_path).read_text() if manifest_path and Path(manifest_path).exists() else None
        day = dt.datetime.now(dt.timezone.utc).date().isoformat() if audit else None
        uses = resolve_uses(found, ROOT)
        planned = decide(found, keyer(ROOT, image, uses), Manifest.read(text), day, observe)
    except Exception as err:  # noqa: BLE001 -- a plan that fails runs everything, and says why
        planned, failed = [], f"{type(err).__name__}: {err}"
    spent = time.monotonic() - started
    doc = plan_doc(planned, run, commit, image, failed, uses)
    doc["seconds"] = round(spent, 1)
    out.mkdir(parents=True, exist_ok=True)
    (out / "lane-plan.json").write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n")
    every = sorted(f"{wf}:{j}" for wf, d in docs.items() for j in (d.get("jobs") or {}))
    if failed:
        reuse, jobs = [], every
        print(f"lane-verdicts: the plan failed ({failed}): every job runs")
    else:
        reuse = sorted(p.step.id for p in planned if p.reused)
        jobs = jobs_to_run(planned, docs)
    _outputs(os.environ.get("GITHUB_OUTPUT"), {"reuse": json.dumps(reuse), "jobs": json.dumps(jobs)})
    keyed = sum(1 for p in planned if p.key)
    print(f"lane-verdicts: {len(planned)} lane step(s), {keyed} keyed, {len(reuse)} reused, "
          f"{sum(1 for p in planned if p.audit)} drawn for the audit; {len(jobs)} of {len(every)} job(s) run; "
          f"the plan took {spent:.1f} s")
    for p in planned:
        if p.reused:
            print(f"  reused {p.step.id}: run {p.reused.get('run')} at {str(p.reused.get('commit', ''))[:12]}")
        elif p.why.startswith("observed"):
            print(f"  {p.step.id}: {p.why}")
    if apply and repo and not failed:
        for p in planned:
            if not p.reused:
                continue
            context, text = status_of(p)
            try:
                gh("api", "-X", "POST", f"repos/{repo}/statuses/{commit}", "-f", "state=success",
                   "-f", f"context={context}", "-f", f"description={text}",
                   "-f", f"target_url=https://github.com/{repo}/actions/runs/{p.reused.get('run')}")
            except subprocess.CalledProcessError as err:
                print(f"lane-verdicts: the status of {p.step.id} was not set ({err.stderr.strip()}); "
                      f"lane-plan.json still records it")
    return 0


def _job_outcomes(repo: str, run: str, attempt: int) -> tuple[dict[tuple[str, str], str | None], dict[str, str | None]]:
    import hosted_ranges

    jobs = [j for j in hosted_ranges.read_jobs(repo, int(run)) if int(j.get("run_attempt") or 1) == attempt]
    outcomes = {(j["name"], s["name"]): s.get("conclusion") for j in jobs for s in j.get("steps") or []}
    images: dict[str, str | None] = {}
    for j in jobs:
        try:
            images[j["name"]] = job_image(gh("api", f"repos/{repo}/actions/jobs/{j['id']}/logs")[:20000])
        except subprocess.CalledProcessError:
            images[j["name"]] = None
    return outcomes, images


def cmd_record(repo: str, run: str, attempt: int, plan_file: Path, manifest_in: str | None, out: Path) -> int:
    plan = json.loads(plan_file.read_text())
    text = Path(manifest_in).read_text() if manifest_in and Path(manifest_in).exists() else None
    manifest = Manifest.read(text)
    outcomes, images = _job_outcomes(repo, run, attempt)
    planned_image = plan.get("image") or {}

    def rekey(s: dict) -> str | None:
        ran_on = images.get(s["job_name"])
        if not ran_on or ran_on == planned_image.get("version") or not s.get("digest"):
            return None
        step = Step(s["workflow"], s["job"], s["name"], s["job_name"], s["lane"],
                    tuple(s["matrix"]) if s.get("matrix") else None, s.get("env") or {}, s["runs_on"],
                    tuple(s.get("uses") or ()))
        return hosted_key(s["digest"], step, {**planned_image, "version": ran_on}, plan.get("uses") or {})

    new, reds = record(manifest, plan, outcomes, run, attempt, dt.datetime.now(dt.timezone.utc), rekey)
    out.write_text(new.text())
    added = len(set(new.entries) - set(manifest.entries))
    print(f"lane-verdicts: run {run} attempt {attempt}: {added} pass(es) added, {len(new.entries)} held, "
          f"{len(new.distrusted)} key(s) distrusted")
    for line in reds:
        print(f"::error::{line}")
    return 1 if reds else 0


def cmd_check() -> int:
    started = time.monotonic()
    with tempfile.TemporaryDirectory() as store:
        os.environ["WZ_PLAN_STORE"] = store
        docs = load_docs(ROOT)
        found = [s for wf, doc in docs.items() for s in steps(wf, doc)]
        image = {"os": "check", "version": "check", "runner_os": "Linux", "runner_arch": "X64"}
        planned = decide(found, keyer(ROOT, image, {u: u for s in found for u in s.uses}),
                         Manifest({}, frozenset()), None)
    spent = time.monotonic() - started
    keyed = [p for p in planned if p.key]
    by_why: dict[str, int] = {}
    for p in planned:
        if not p.key:
            by_why[p.why] = by_why.get(p.why, 0) + 1
    print(f"lane-verdicts: {len(planned)} lane step(s) of {len(docs)} workflow(s), {len(keyed)} keyed; "
          f"cold plan {spent:.1f} s")
    for why, n in sorted(by_why.items()):
        print(f"  unkeyed, {why}: {n}")
    for p in planned:
        if not p.key:
            print(f"    {p.step.workflow} {p.step.id}: {p.why}")
    dup = len(keyed) - len({p.key for p in keyed})
    if dup:
        print(f"lane-verdicts: FAIL -- {dup} step(s) share a key with another step")
        return 1
    return 0


def selftest() -> int:
    failed = total = 0

    def check(name: str, ok: bool, detail: object = "") -> None:
        nonlocal failed, total
        total += 1
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}{f' ({detail})' if detail and not ok else ''}")

    doc = {"env": {"TOP": "1"}, "jobs": {
        "a": {"name": "Job A", "runs-on": PLAN_RUNNER, "steps": [
            {"uses": "actions/checkout@v4"},
            {"name": "Layer X", "run": "bash scripts/run-ci.sh --layer X"},
            {"name": "Layer Y", "env": {"WZ_Y_PART": "p1"}, "run": "bash scripts/run-ci.sh --layer Y"},
            {"name": "Two", "run": "bash scripts/run-ci.sh --layer X\nbash scripts/run-ci.sh --layer Y"}]},
        "b": {"name": "Job B (shard ${{ matrix.shard }}/2)", "runs-on": PLAN_RUNNER, "needs": "c",
              "strategy": {"matrix": {"shard": [0, 1]}},
              "steps": [{"name": "Layer Z", "env": {"WZ_Z_SHARD": "${{ matrix.shard }}"},
                         "run": "bash scripts/run-ci.sh --layer Z"}]},
        "c": {"runs-on": PLAN_RUNNER, "steps": [{"run": "echo build"}]},
        "w": {"runs-on": "windows-latest", "steps": [{"name": "Layer W", "run": "bash scripts/run-ci.sh --layer W"}]},
        "m": {"runs-on": PLAN_RUNNER, "strategy": {"matrix": {"include": [{"x": 1}]}},
              "steps": [{"name": "Layer M", "run": "bash scripts/run-ci.sh --layer M"}]}}}
    found = steps("ci.yml", doc)
    ids = [s.id for s in found]
    # Red if a step that runs two lanes is read as one, or a matrix is not expanded.
    check("each lane step instance is read, a matrix job once per value",
          ids == ["a/X", "a/Y", "b/Z/0", "b/Z/1", "w/W", "m/M"], ids)
    z1 = found[3]
    check("a matrix job whose name does not use its value is named as GitHub names it",
          job_name({"name": "Legs", "strategy": {}}, "legs", ("shard", "1")) == "Legs (1)"
          and job_name({}, "legs", None) == "legs")
    check("a matrix value reaches the step's env and its job's name",
          z1.env.get("WZ_Z_SHARD") == "1" and z1.job_name == "Job B (shard 1/2)" and z1.env.get("TOP") == "1", z1)
    # Red if a step on a runner the plan cannot read, or of a matrix it cannot expand, is keyed.
    check("a step on another runner, or of a matrix not one list, has no key",
          bool(found[4].unkeyed and found[5].unkeyed) and not found[0].unkeyed,
          (found[4].unkeyed, found[5].unkeyed))
    units: dict[str, dict] = {"X": {}, "Y": {}, "Y:p1": {}, "Z:a": {}, "Z:b": {}}
    parted = {"Y": ("WZ_Y_PART", []), "Z": ("WZ_Z_PART", [])}
    # Red if a step names a part it does not run, or a shard of a parted lane is keyed by less
    # than every part.
    check("a step's unit is its lane's part when its env names one, else its lane, else every part",
          units_of(found[1], units, parted) == ["Y:p1"] and units_of(found[0], units, parted) == ["X"]
          and units_of(found[2], units, parted) == ["Z:a", "Z:b"] and units_of(found[4], units, parted) == [],
          [units_of(s, units, parted) for s in found])
    check("a step of several units is keyed by every one's digest",
          joint_digest([("Z:a", "1"), ("Z:b", "2")]) != joint_digest([("Z:a", "1"), ("Z:b", "3")])
          and joint_digest([("X", "1")]) == "1")
    image = {"os": "ubuntu22", "version": "20261201.1", "runner_os": "Linux", "runner_arch": "X64"}
    uses = {"actions/checkout@v4": "c0ffee"}
    base = hosted_key("d" * 64, found[0], image, uses)
    moved = [hosted_key("e" * 64, found[0], image, uses),
             hosted_key("d" * 64, found[0], {**image, "version": "20261208.2"}, uses),
             hosted_key("d" * 64, found[0], {**image, "runner_arch": "ARM64"}, uses),
             hosted_key("d" * 64, found[0], image, {"actions/checkout@v4": "beef"}),
             hosted_key("d" * 64, found[0]._replace(env={"TOP": "2"}), image, uses)]
    # Red if any part of the hosted key is left out of it.
    check("the key moves with the digest, the image, the arch, an action's commit and the env",
          base not in moved and len(set(moved)) == len(moved), moved)
    check("each shard of a matrix job has its own key",
          hosted_key("d" * 64, found[2], image, uses) != hosted_key("d" * 64, found[3], image, uses))
    keys = {s.id: hosted_key("d" * 64, s, image, uses) for s in found}

    def key_of(s: Step) -> tuple[str | None, str | None, str | None, str]:
        if s.unkeyed:
            return None, None, None, s.unkeyed
        return s.lane, "d" * 64, keys[s.id], ""

    held = {"run": "7", "commit": "a" * 40, "at": "2026-12-08T00:00:00Z", "used": "2026-12-08T00:00:00Z"}
    manifest = Manifest({keys["a/X"]: held, keys["b/Z/0"]: held, keys["b/Z/1"]: held}, frozenset({keys["a/Y"]}))
    planned = decide(found, key_of, manifest, None)
    reused = [p.step.id for p in planned if p.reused]
    # Red if a key the manifest does not hold, or one it distrusts, is reused.
    check("a step whose key holds a pass is reused, and no other", reused == ["a/X", "b/Z/0", "b/Z/1"], reused)
    check("a distrusted key is not reused",
          next(p for p in planned if p.step.id == "a/Y").why == "distrusted by an audit")
    observed = decide(found, key_of, manifest, None, observe=True)
    check("an observing plan reuses nothing and says what it would have",
          not any(p.reused for p in observed)
          and next(p for p in observed if p.step.id == "a/X").why.startswith("observed: a pass of run 7"))
    jobs = jobs_to_run(planned, {"ci.yml": doc})
    # Red if a job whose steps are all reused runs, or a job with no lane step is skipped.
    check("a job runs when a step of it runs, or it has no lane step",
          jobs == ["ci.yml:a", "ci.yml:c", "ci.yml:m", "ci.yml:w"], jobs)
    some = decide(found, key_of, Manifest({keys["a/X"]: held}, frozenset()), None)
    check("a job a running job needs runs", {"ci.yml:b", "ci.yml:c"} <= set(jobs_to_run(some, {"ci.yml": doc})))
    drawn = [d for d in (f"2026-12-{n:02d}" for n in range(1, 29)) if audited(keys["a/X"], d)]
    check("the audit draws a key on some nights and not on all", 0 < len(drawn) < 28, drawn)
    audit_plan = decide(found, key_of, manifest, drawn[0] if drawn else "none")
    ax = next(p for p in audit_plan if p.step.id == "a/X")
    check("a step drawn for the audit runs", ax.audit and not ax.reused, ax)
    share = sum(audited(f"{n:064x}", "2026-12-09") for n in range(4000)) / 4000
    check("the audit draws about AUDIT_SHARE of the keys", abs(share - AUDIT_SHARE) < 0.03, share)
    ctx, text = status_of(planned[0])
    check("a reused step's status names its step, the run and the commit it reuses",
          ctx == "lane a/X" and "run 7" in text and "a" * 12 in text and len(text) <= STATUS_DESCRIPTION_MAX, text)
    now = dt.datetime(2026, 12, 9, 12, tzinfo=dt.timezone.utc)
    first = Manifest({keys["b/Z/0"]: held}, frozenset())
    pdoc = plan_doc(decide(found, key_of, first, None), "9", "c" * 40, image)
    outcomes: dict[tuple[str, str], str | None] = {("Job A", "Layer X"): "success", ("Job A", "Layer Y"): "failure",
                                                   ("Job B (shard 1/2)", "Layer Z"): "skipped"}
    new, reds = record(first, pdoc, outcomes, "9", 1, now, lambda s: None)
    # Red if a red, a skipped step or a reused one enters as a pass, or a pass that ran is lost.
    check("a step that ran and passed enters; a red and a skipped step do not",
          keys["a/X"] in new.entries and keys["a/Y"] not in new.entries and keys["b/Z/1"] not in new.entries
          and new.entries[keys["a/X"]]["run"] == "9" and new.entries[keys["a/X"]]["commit"] == "c" * 40
          and not reds, new.entries)
    check("a reused step's entry is marked used", new.entries[keys["b/Z/0"]]["used"] == "2026-12-09T12:00:00Z")
    old = {**held, "used": "2026-10-01T00:00:00Z"}
    pruned, _ = record(Manifest({"old": old}, frozenset()), {"steps": []}, {}, "9", 1, now, lambda s: None)
    check("an entry unused for KEEP_DAYS leaves", "old" not in pruned.entries)
    apdoc = plan_doc(audit_plan, "10", "c" * 40, image)
    after, reds = record(manifest, apdoc, {("Job A", "Layer X"): "failure"}, "10", 1, now, lambda s: None)
    # Red if an audit red is not said, or its key stays reusable.
    check("an audited step that fails under a held key is an audit red, and the key is distrusted",
          len(reds) == 1 and "a/X" in reds[0] and "run 7" in reds[0] and keys["a/X"] in after.distrusted
          and keys["a/X"] not in after.entries, reds)
    rekeyed, _ = record(Manifest({}, frozenset()), pdoc, outcomes, "9", 1, now,
                        lambda s: "k-other" if s["id"] == "a/X" else None)
    check("a pass is kept under the key of the image its job ran on",
          "k-other" in rekeyed.entries and keys["a/X"] not in rekeyed.entries)
    check("a manifest of another schema is read as empty",
          Manifest.read('{"schema": "x", "entries": {"k": {}}}').entries == {})
    check("the manifest reads back what it wrote", Manifest.read(after.text()) == after)
    # The head of a hosted job's log as it read on 2026-12-09 (run 48213580458).
    log = ("2026-12-09T02:30:52.6335869Z Current runner version: '2.338.2'\n"
           "2026-12-09T02:30:52.6353579Z ##[group]Runner Image Provisioner\n"
           "2026-12-09T02:30:52.6354158Z Hosted Compute Agent\n"
           "2026-12-09T02:30:52.6354541Z Version: 20261111.635\n"
           "2026-12-09T02:30:52.6359690Z ##[group]Runner Image\n"
           "2026-12-09T02:30:52.6360039Z Image: ubuntu-22.04\n"
           "2026-12-09T02:30:52.6360381Z Version: 20261129.378.1\n")
    # Red if the agent's version above it is read as the image's.
    check("a job's image version is read from its log, not the agent's",
          job_image(log) == "20261129.378.1", job_image(log))
    check("a log with no image group names no image", job_image(log.split("##[group]Runner Image\n")[0]) is None)
    reader = hosted_reader(image)
    check("the hosted reader names the image and the channel, and is the same on every call",
          reader("1.97.0") == reader("1.97.0") and "20261201.1" in reader("1.97.0")["machine"]
          and reader("1.97.0")["channel"] == "1.97.0")
    print(f"lane-verdicts selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return cmd_check()
    flags = ("--plan", "--record", "--audit", "--observe", "--apply")
    valued = ("--out", "--manifest", "--run", "--repo", "--attempt", "--plan-file")
    opts: dict[str, str] = {}
    it = iter(argv)
    for word in it:
        if word in flags:
            opts[word] = ""
        elif word in valued:
            value = next(it, None)
            if value is None:
                break
            opts[word] = value
        else:
            break
    else:
        if "--plan" in opts and "--out" in opts:
            return cmd_plan(Path(opts["--out"]), opts.get("--manifest"), "--audit" in opts, "--observe" in opts,
                            opts.get("--run", ""), opts.get("--repo"), "--apply" in opts)
        if "--record" in opts and all(k in opts for k in ("--run", "--attempt", "--plan-file", "--repo", "--out")):
            return cmd_record(opts["--repo"], opts["--run"], int(opts["--attempt"]), Path(opts["--plan-file"]),
                              opts.get("--manifest"), Path(opts["--out"]))
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
