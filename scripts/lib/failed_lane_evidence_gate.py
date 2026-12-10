#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a lane that fails keeps what its run said, and the hosted job
uploads it.

A red that left nothing to read is read again only by running it again, and an intermittent red
does not come back on demand: the nightly lanes failed with `exited ExitStatus(..)` and nothing
of either peer's log. The structure that answers it has three parts, and this gate holds each one
to the next:

  * `run-ci.sh` gives every lane a directory, `RUNCI_FAILED_DIR`
    (`$RUNCI_LOG_DIR/failed/<lane>`), drops it when the lane passes and moves the lane's own files
    into it when the lane fails (`_runci_lane_evidence_open` / `_keep` / `_drop` in
    `run_layer`);
  * the test harness's child guard (`ChildGuard` in `crates/wz-integration-tests/src/lib.rs`)
    reads the same variable, by the name its `FAILED_DIR_ENV` constant holds, and a guard dropped
    by a failing test writes its child's captures there; its own tests prove the write;
  * every job of `ci.yml` and `nightly.yml` that runs a lane of `run-ci.sh` ends with the step
    that uploads the log directory when the job failed (`.github/actions/keep-run-ci-logs`),
    named per job and per matrix leg so no two legs of a run collide.

## What is judged (`--check`)

  * the composite action uploads `crates/target/run-ci-logs` with a stated `retention-days`;
  * each job of the two workflows with a step that runs `scripts/run-ci.sh` has a step that uses
    the action, under an `if:` naming `failure()`, AFTER every step that runs a lane, with a name
    carrying `${{ github.job }}` and `${{ strategy.job-index }}`; the population is derived from
    the workflows, and none found is a failure;
  * `run-ci.sh` exports the variable the harness reads, and `run_layer` opens, keeps and drops
    the directory.

Usage:
    failed_lane_evidence_gate.py --check
    failed_lane_evidence_gate.py --selftest
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKFLOWS = (".github/workflows/ci.yml", ".github/workflows/nightly.yml")
ACTION = ".github/actions/keep-run-ci-logs/action.yml"
ACTION_USES = "./.github/actions/keep-run-ci-logs"
LOG_PATH = "crates/target/run-ci-logs"
RUN_CI = "scripts/run-ci.sh"
HARNESS = "crates/wz-integration-tests/src/lib.rs"
ENV_NAME = "RUNCI_FAILED_DIR"
NAME_PARTS = ("${{ github.job }}", "${{ strategy.job-index }}")
HARNESS_CONST = re.compile(r'pub const FAILED_DIR_ENV: &str = "([A-Z_]+)";')
RUN_LAYER_CALLS = ("_runci_lane_evidence_open", "_runci_lane_evidence_keep",
                   "_runci_lane_evidence_drop")


def runs_a_lane(step: dict) -> bool:
    """Whether `step` runs a lane of `run-ci.sh`: a line of its script that is not a comment
    names it."""
    return any(RUN_CI in line and not line.lstrip().startswith("#")
               for line in str(step.get("run") or "").splitlines())


def is_keep_step(step: dict) -> bool:
    return str(step.get("uses") or "").rstrip("/") == ACTION_USES


def job_findings(workflow: str, job: str, body: dict) -> list[str]:
    """What is wrong with one job: nothing when it runs no lane."""
    steps = [s for s in (body.get("steps") or []) if isinstance(s, dict)]
    lanes = [i for i, s in enumerate(steps) if runs_a_lane(s)]
    if not lanes:
        return []
    where = f"{workflow}: job `{job}`"
    keeps = [i for i, s in enumerate(steps) if is_keep_step(s)]
    if not keeps:
        return [f"{where} runs a lane and has no step that uses {ACTION_USES}"]
    found = []
    last_keep = keeps[-1]
    step = steps[last_keep]
    if last_keep < lanes[-1]:
        found.append(f"{where}: the keep step runs before the lane step #{lanes[-1] + 1}, "
                     "so that lane's failure is never uploaded")
    if "failure()" not in str(step.get("if") or ""):
        found.append(f"{where}: the keep step's `if:` does not name failure() "
                     f"(it is {step.get('if')!r})")
    name = str((step.get("with") or {}).get("name") or "")
    missing = [part for part in NAME_PARTS if part not in name]
    if missing:
        found.append(f"{where}: the keep step's artifact name {name!r} lacks "
                     f"{', '.join(missing)}, so two legs of a run would collide")
    return found


def workflow_findings(workflow: str, doc: dict) -> tuple[list[str], int]:
    """The findings of one workflow and how many of its jobs run a lane."""
    found: list[str] = []
    lanes = 0
    for job, body in (doc.get("jobs") or {}).items():
        if not isinstance(body, dict):
            continue
        if any(runs_a_lane(s) for s in (body.get("steps") or []) if isinstance(s, dict)):
            lanes += 1
        found += job_findings(workflow, job, body)
    return found, lanes


def action_findings(doc: dict) -> list[str]:
    steps = ((doc.get("runs") or {}).get("steps")) or []
    uploads = [s for s in steps if isinstance(s, dict)
               and str(s.get("uses") or "").startswith("actions/upload-artifact@")]
    if len(uploads) != 1:
        return [f"{ACTION}: {len(uploads)} upload steps, one expected"]
    with_ = uploads[0].get("with") or {}
    found = []
    if str(with_.get("path") or "").strip() != LOG_PATH:
        found.append(f"{ACTION}: uploads {with_.get('path')!r}, not {LOG_PATH}")
    if not str(with_.get("retention-days") or "").strip():
        found.append(f"{ACTION}: states no retention-days")
    return found


def wiring_findings(run_ci: str, harness: str) -> list[str]:
    """The variable's two ends and the calls of `run_layer`."""
    found = []
    match = HARNESS_CONST.search(harness)
    if match is None:
        found.append(f"{HARNESS}: no `FAILED_DIR_ENV` constant, so the guard reads no directory")
    elif match.group(1) != ENV_NAME:
        found.append(f"{HARNESS}: the guard reads {match.group(1)}, run-ci.sh exports {ENV_NAME}")
    if f"export {ENV_NAME}=" not in run_ci:
        found.append(f"{RUN_CI}: does not export {ENV_NAME}")
    body = run_ci.split("\nrun_layer() {", 1)
    if len(body) != 2:
        return found + [f"{RUN_CI}: no run_layer()"]
    run_layer = body[1].split("\n}\n", 1)[0]
    for call in RUN_LAYER_CALLS:
        if call not in run_layer:
            found.append(f"{RUN_CI}: run_layer does not call {call}")
    return found


def check(root: pathlib.Path) -> int:
    import yaml  # the planner reads the workflows with PyYAML too

    found: list[str] = []
    lanes = 0
    for workflow in WORKFLOWS:
        doc = yaml.safe_load((root / workflow).read_text(encoding="utf-8")) or {}
        more, count = workflow_findings(workflow, doc)
        found += more
        lanes += count
    if lanes == 0:
        found.append("no job of the workflows runs a lane: the population is empty")
    action = root / ACTION
    if not action.is_file():
        found.append(f"{ACTION}: missing")
    else:
        found += action_findings(yaml.safe_load(action.read_text(encoding="utf-8")) or {})
    found += wiring_findings((root / RUN_CI).read_text(encoding="utf-8"),
                             (root / HARNESS).read_text(encoding="utf-8"))
    for line in found:
        print(f"failed_lane_evidence_gate: FAIL {line}")
    if found:
        return 1
    print(f"failed_lane_evidence_gate: PASS {lanes} lane job(s) keep their logs on failure")
    return 0


def selftest() -> int:
    failures = []

    def expect(label: str, cond: bool, detail: object = "") -> None:
        if not cond:
            failures.append(f"{label}: {detail}")

    name = "run-ci-logs-${{ github.job }}-${{ strategy.job-index }}"
    lane = {"name": "Layer X", "run": "bash scripts/run-ci.sh --layer X"}
    keep = {"if": "failure()", "uses": ACTION_USES, "with": {"name": name}}
    ok = {"jobs": {"a": {"steps": [lane, keep]}, "b": {"steps": [{"run": "echo"}]}}}
    found, lanes = workflow_findings("w", ok)
    expect("a lane job that keeps passes", found == [] and lanes == 1, (found, lanes))
    found, _ = workflow_findings("w", {"jobs": {"a": {"steps": [lane]}}})
    expect("a lane job with no keep step fails", len(found) == 1 and "no step" in found[0], found)
    found, _ = workflow_findings("w", {"jobs": {"a": {"steps": [keep, lane]}}})
    expect("a keep step before the lane fails", any("before the lane" in f for f in found), found)
    found, _ = workflow_findings(
        "w", {"jobs": {"a": {"steps": [lane, dict(keep, **{"if": "always()"})]}}})
    expect("a keep step not under failure() fails", any("failure()" in f for f in found), found)
    found, _ = workflow_findings(
        "w", {"jobs": {"a": {"steps": [lane, dict(keep, **{"with": {"name": "x"}})]}}})
    expect("an artifact name without the job and leg fails",
           any("collide" in f for f in found), found)
    _, lanes = workflow_findings("w", {"jobs": {"b": {"steps": [{"run": "echo"}]}}})
    expect("a workflow with no lane job counts none", lanes == 0, lanes)
    said = {"run": "# what scripts/run-ci.sh prints\ngrep -c red log"}
    found, lanes = workflow_findings("w", {"jobs": {"b": {"steps": [said]}}})
    expect("a comment naming run-ci.sh runs no lane", found == [] and lanes == 0, (found, lanes))

    upload = {"uses": "actions/upload-artifact@v4",
              "with": {"path": LOG_PATH, "retention-days": 7}}
    expect("the action that uploads the log directory passes",
           action_findings({"runs": {"steps": [upload]}}) == [])
    expect("an action with no retention fails",
           action_findings({"runs": {"steps": [dict(upload, **{"with": {"path": LOG_PATH}})]}}))
    expect("an action uploading elsewhere fails",
           action_findings({"runs": {"steps": [dict(upload, **{"with": {
               "path": "target", "retention-days": 7}})]}}))

    harness = 'pub const FAILED_DIR_ENV: &str = "RUNCI_FAILED_DIR";'
    run_ci = ("export RUNCI_FAILED_DIR=x\nrun_layer() {\n    _runci_lane_evidence_open a\n"
              "    _runci_lane_evidence_keep\n    _runci_lane_evidence_drop\n}\n")
    expect("both ends of the variable and the calls pass", wiring_findings(run_ci, harness) == [],
           wiring_findings(run_ci, harness))
    expect("a guard reading another name fails",
           wiring_findings(run_ci, harness.replace("RUNCI_FAILED_DIR", "OTHER_DIR")))
    expect("a run_layer that keeps nothing fails",
           wiring_findings(run_ci.replace("    _runci_lane_evidence_keep\n", ""), harness))
    expect("a run-ci.sh that exports nothing fails",
           wiring_findings(run_ci.replace("export ", ""), harness))

    for failure in failures:
        print(f"failed_lane_evidence_gate selftest: FAIL {failure}")
    if failures:
        return 1
    print("failed_lane_evidence_gate selftest: PASS")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    return check(ROOT)


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
