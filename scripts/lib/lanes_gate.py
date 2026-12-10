#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4654 (no register item) -- the lane declaration held to the dispatch table it declares.

RFC 0001 (`docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md`,
section 5.4, stage M1): every lane of `scripts/run-ci.sh` has one entry in `scripts/lib/lanes.toml`,
and the entry says what the dispatch line and the lane's hosted job say, the way `soft_job_gate.py`
holds `deploy/soft_jobs.json` to the workflows. A lane with no entry would have no class and no
declared inputs, and a lane's key would silently lose what its entry adds; an entry with no lane is a
declaration nothing reads. Findings, each a word the reader can grep:

  UNDECLARED  a dispatch line `run_layer <id> <fn>` with no entry
  ORPHAN      an entry whose id no dispatch line has
  DUPLICATE   an id declared by two entries
  FIELD       an entry breaks the schema (`lane_decl.py`), names another function than its
              dispatch line, declares a glob no tracked path matches, a package no workspace has,
              a leg table that is missing or names such a package, or whose legs its function does
              not run through `_runci_table_legs` with that table (a run that reached none of them
              would read as its command's exit alone; a call naming a table the entry does not
              declare is a finding too), is class S and does not write
              out its `sample` (the reader's default is for trees from before the key; a lane of
              this tree says the rule it is judged by), or is class D while its hosted
              job provisions something before it or the lane asks the machine for a program or a
              package (`runci_plan.py`'s requirements): such a verdict depends on the machine, which
              a D key does not hold (RFC 0001 5.5). A tool of bx's store the lane asks by name
              (`tools`) is no such ask: its entry is keyed by its version and install inputs,
              and what building it takes from the system is the entry's `packages`, not the lane's
  CADENCE     a job of a hosted workflow runs a lane on another run than the lane's `cadence`
              says (a dispatched lane on the push run, a push lane on the dispatched runs only, a
              nightly lane on the change runs, a change lane kept off them by `CHANGE_OFF`), or a
              job of a workflow that both a push and a schedule start does not say in its `if`
              which of the two runs it belongs to (`PUSH_RUN` or `NIGHTLY_RUN`), so the
              night would repeat it or the push run would carry a nightly lane; or a schedule
              starts such a workflow too: its night is a dispatch with `NIGHT_INPUT`
              (night-dispatch.yml), and a scheduled run would run what no `if` names. A job
              that runs no lane and that a job of each run needs (the run's plan) belongs to
              every run and says neither: skipping it on one run would skip that run's jobs
  MASK        a job of a hosted workflow whose lanes do not each give their own verdict: it has no
              step `id: ready` before its first lane (the end of its prerequisites) or no
              step that says, when a prerequisite failed, that none of its lanes ran; or a step from
              its first lane to its last runs only if the steps before it passed, so a red of an
              earlier lane would skip it and hide its own (each such step's `if` holds `LANE_IF`,
              or a status rule of its own, `always()` or `failure()`)

A change lane is judged at each commit of main the night dispatcher reaches, by its workflow's
change run (scripts/lib/nights.json, `change`), and a nightly lane by the night alone; a nightly
lane's verdict reaches the push runs too: ci.yml's `nightly-verdict` job prints each failed job of
the newest finished night on the push run that follows it, so a nightly red is seen by whoever
reads only the push runs.

It reads the checkout (the index's paths, the files on disk), so it judges what a commit would
carry. It prints the lanes by class; how many of them are opaque is `lane_digest.py --check`'s.

  python3 scripts/lib/lanes_gate.py --check
  python3 scripts/lib/lanes_gate.py --selftest
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lane_decl  # noqa: E402
import lane_graph  # noqa: E402
import row_table  # noqa: E402
import runci_plan  # noqa: E402
from git_tree import MemoryTree, WorkTree  # noqa: E402

RUNCI = "scripts/run-ci.sh"
#: The call that runs a lane's leg table and judges how many of its legs the run reached
#: (`_runci_table_legs <label> <table> -- <command...>` in the dispatch script): the table it names.
TABLE_LEGS = re.compile(r"^[ \t]*_runci_table_legs[ \t]+\S+[ \t]+(\S+)[ \t]+--", re.M)

#: The input of a dispatch that makes the run of a workflow a push starts its night: night-dispatch.yml
#: dispatches ci.yml with it once main has moved and the last night is a day old, because GitHub
#: drops scheduled events under load (docs/design/hosted-verdict-flow.md, 2.4).
NIGHT_INPUT = "night"
#: What the `if` of a job holds when its workflow is started by a push and has a night: the push
#: run's jobs run on every run but the night (a push, a pull request, a dispatch without the
#: input), and the nightly run's jobs on the night alone. `github.event_name == 'push'` is a push
#: job too, which runs on no dispatch.
PUSH_RUN = f"(github.event_name != 'workflow_dispatch' || !inputs.{NIGHT_INPUT})"
PUSH_ONLY = "github.event_name == 'push'"
NIGHTLY_RUN = f"(github.event_name == 'workflow_dispatch' && inputs.{NIGHT_INPUT})"
#: The input a change run is dispatched with (scripts/lib/nights.json, `change`): the night's jobs
#: at one commit of main, less those of a nightly lane, whose `if` holds `CHANGE_OFF`
#: (docs/design/commit-verdicts.md).
CHANGE_INPUT = "change"
CHANGE_OFF = f"!inputs.{CHANGE_INPUT}"
#: The step that ends a job's prerequisites (checkout, toolchains, caches): it passes only when
#: every step before it did. Each step from the job's first lane to its last runs on it alone, so a
#: lane gives its verdict whatever an earlier lane found, and none runs on a failed prerequisite.
READY_ID = "ready"
LANE_IF = f"!cancelled() && steps.{READY_ID}.outcome == 'success'"
#: The `if` of the step that says no lane of the job ran because a prerequisite failed.
NO_VERDICT_IF = f"!cancelled() && steps.{READY_ID}.outcome != 'success'"


def findings(runci_text: str, decl_text: str, tree, hosted: dict[str, runci_plan.Hosted],
             asks: dict[str, runci_plan.Asks]) -> list[str]:
    """Every finding of the declaration against the dispatch table, the tree, the hosted jobs and
    the lanes' requirements (see the module docstring)."""
    out: list[str] = []
    entries, schema = lane_decl.parse(decl_text)
    out.extend(schema)
    dispatch = {m.group(1): m.group(2) for m in runci_plan.DISPATCH.finditer(runci_text)}
    declared = set(lane_decl.ids(decl_text))
    for lane in dispatch:
        if lane not in declared:
            out.append(f"UNDECLARED lane {lane} ({dispatch[lane]}) has no entry in {lane_decl.DECL_PATH}")
    for lane in sorted(declared - set(dispatch)):
        out.append(f"ORPHAN {lane_decl.DECL_PATH}: lane {lane} is in no dispatch line of {RUNCI}")
    spaces = lane_graph.workspaces(tree)
    bodies = runci_plan.lane_bodies(runci_text)
    for e in entries:
        where = f"FIELD {lane_decl.DECL_PATH}: lane {e.id}"
        if e.id in dispatch and dispatch[e.id] != e.fn:
            out.append(f"{where}: fn is {e.fn}, the dispatch line runs {dispatch[e.id]}")
        if e.id in dispatch:
            judged = set(TABLE_LEGS.findall(bodies.get(e.id, "")))
            if e.legs and e.legs not in judged:
                out.append(f"{where}: {dispatch[e.id]} runs the legs of {e.legs} through no "
                           f"`_runci_table_legs <label> {e.legs} -- <command>`, so a run that "
                           f"reached none of them reads as its command's exit alone")
            for table in sorted(judged - {e.legs}):
                out.append(f"{where}: {dispatch[e.id]} judges the legs of {table}, which the entry "
                           f"does not declare as its `legs`")
        for pattern in e.decl:
            if not tree.glob(pattern):
                out.append(f"{where}: decl glob {pattern!r} matches no tracked path")
        for spec in e.packages:
            if not lane_graph.resolve(spaces, spec):
                out.append(f"{where}: package {spec!r} is a local package of no workspace")
        if e.legs:
            text = tree.text(e.legs)
            if text is None:
                out.append(f"{where}: legs {e.legs} is not a tracked file")
            else:
                try:
                    rows = lane_decl.leg_packages(text)
                except ValueError as err:
                    out.append(f"{where}: legs {e.legs}: {err}")
                    rows = []
                for name in sorted(set(rows)):
                    if not lane_graph.resolve(spaces, name):
                        out.append(f"{where}: a row of {e.legs} runs {name}, a local package of no workspace")
        if e.cls == "S" and e.sample is None:
            out.append(f"{where}: class S declares no `sample` (runs and passes); write out the rule "
                       f"it is judged by, {lane_decl.DEFAULT_SAMPLE[1]} of {lane_decl.DEFAULT_SAMPLE[0]} "
                       f"unless a `sample_reason` says why fewer")
        if e.cls == "D" and e.id in dispatch:
            why = []
            h = hosted.get(e.id)
            if h is not None and h.prep:
                why.append("its hosted job provisions " + ", ".join(" ".join(argv) for _, argv in h.prep))
            a = asks.get(e.id)
            if a is not None and (a.needs or a.packages):
                why.append("it asks the machine for " + ", ".join(a.needs + a.packages))
            if why:
                out.append(f"{where}: class D, but {'; and '.join(why)}: the verdict depends on the machine (E)")
    return out


def _triggers(doc: dict) -> set[str]:
    """The events that start a workflow. PyYAML reads the key `on` as the boolean True."""
    on = doc.get("on", doc.get(True))
    if isinstance(on, str):
        return {on}
    if isinstance(on, (list, dict)):
        return {str(event) for event in on}
    return set()


def _dispatch_inputs(doc: dict) -> dict:
    on = doc.get("on", doc.get(True))
    dispatch = on.get("workflow_dispatch") if isinstance(on, dict) else None
    inputs = dispatch.get("inputs") if isinstance(dispatch, dict) else None
    return inputs if isinstance(inputs, dict) else {}


def _has_night(doc: dict) -> bool:
    """Whether a workflow's dispatch takes `NIGHT_INPUT`, so that one of its runs is its night."""
    return NIGHT_INPUT in _dispatch_inputs(doc)


def _has_change(doc: dict) -> bool:
    """Whether a workflow's dispatch takes `CHANGE_INPUT`, so that a change run judges its jobs."""
    return CHANGE_INPUT in _dispatch_inputs(doc)


def job_cadence(pushed: bool, night: bool, job: dict, change: bool = False) -> str | None:
    """The run a job belongs to, "push", "change" or "nightly", of a workflow a push starts or not,
    that has a night (`_has_night`) or not and whose dispatch takes `CHANGE_INPUT` or not; None
    when the job does not say and its workflow does not either (a push starts it and it has a
    night). A workflow no push starts runs on a dispatch alone, and each of its runs is a night
    or, when it takes `CHANGE_INPUT`, a change run too (nightly.yml, which night-dispatch.yml
    dispatches). A dispatched job of a workflow that takes `CHANGE_INPUT` is a change job unless
    its `if` holds `CHANGE_OFF`, which keeps it to the night."""
    cond = str(job.get("if") or "")
    dispatched = "nightly" if not change or CHANGE_OFF in cond else "change"
    if not pushed:
        return dispatched
    if not night:
        return "push"
    push = PUSH_RUN in cond or PUSH_ONLY in cond
    nightly = NIGHTLY_RUN in cond
    if push == nightly:
        return None
    return "push" if push else dispatched


def _needed_by_every_run(name: str, job: dict, jobs: dict, pushed: bool, night: bool) -> bool:
    """Whether a job whose `if` names no run is a prerequisite of both runs: it runs no lane, and
    a job of the push run and a job of the night each name it in `needs`. Such a job (the run's
    plan) cannot be given either run's word, for the other run's jobs would then be skipped."""
    if _job_lanes(job):
        return False
    runs: set[str] = set()
    for other in jobs.values():
        if not isinstance(other, dict):
            continue
        needs = other.get("needs")
        if name in ([needs] if isinstance(needs, str) else needs or []):
            cadence = job_cadence(pushed, night, other)
            if cadence is not None:
                runs.add("push" if cadence == "push" else "dispatched")
    return runs == {"push", "dispatched"}


def _job_lanes(job: dict) -> list[str]:
    """The lanes a job's steps run, in the one form `runci_plan.LANE` reads."""
    out: list[str] = []
    for step in job.get("steps") or []:
        if not isinstance(step, dict):
            continue
        for raw in str(step.get("run") or "").splitlines():
            m = runci_plan.LANE.match(raw.strip())
            if m and m.group(1) not in out:
                out.append(m.group(1))
    return out


def cadence_findings(entries: list[lane_decl.LaneDecl], workflows: dict[str, dict]) -> list[str]:
    """CADENCE findings of the hosted workflows (by path) against the lanes' declared cadence."""
    declared = {e.id: e.cadence for e in entries}
    out: list[str] = []
    for path, doc in workflows.items():
        triggers = _triggers(doc)
        pushed, night, change = "push" in triggers, _has_night(doc), _has_change(doc)
        if {"push", "schedule"} <= triggers:
            out.append(f"CADENCE {path}: a push and a schedule both start the workflow: its night is a "
                       f"dispatch with `{NIGHT_INPUT}` (night-dispatch.yml), and a scheduled run would "
                       "run what no job's `if` names")
        jobs = doc.get("jobs") or {}
        for name, job in jobs.items():
            if not isinstance(job, dict):
                continue
            cadence = job_cadence(pushed, night, job, change)
            if cadence is None and _needed_by_every_run(name, job, jobs, pushed, night):
                continue
            if cadence is None:
                out.append(f"CADENCE {path} [{name}]: a push starts the workflow and it has a night, and the "
                           f"job's `if` holds neither {PUSH_RUN!r} nor {NIGHTLY_RUN!r}, so it says no run it "
                           "belongs to")
                continue
            for lane in _job_lanes(job):
                want = declared.get(lane)
                if want is not None and want != cadence:
                    out.append(f"CADENCE {path} [{name}]: runs lane {lane} on the {cadence} run, and "
                               f"{lane_decl.DECL_PATH} declares it {want}")
    return out


def _lane_steps(steps: list) -> list[int]:
    """The indexes of the steps that run a lane, in the one form `runci_plan.LANE` reads."""
    return [i for i, step in enumerate(steps) if isinstance(step, dict)
            and any(runci_plan.LANE.match(raw.strip()) for raw in str(step.get("run") or "").splitlines())]


def mask_findings(workflows: dict[str, dict]) -> list[str]:
    """MASK findings of the hosted workflows (by path): see the module docstring."""
    out: list[str] = []
    for path, doc in workflows.items():
        for name, job in (doc.get("jobs") or {}).items():
            steps = (job or {}).get("steps") or [] if isinstance(job, dict) else []
            lanes = _lane_steps(steps)
            if not lanes:
                continue
            where = f"MASK {path} [{name}]"
            ready = [i for i, s in enumerate(steps) if isinstance(s, dict) and s.get("id") == READY_ID]
            if len(ready) != 1 or ready[0] > lanes[0]:
                out.append(f"{where}: no one step `id: {READY_ID}` ends its prerequisites before its first lane")
                continue
            if not any(NO_VERDICT_IF in str((s or {}).get("if") or "") for s in steps[ready[0] + 1:lanes[0]]):
                out.append(f"{where}: no step between `{READY_ID}` and its first lane says, when a prerequisite "
                           f"failed, that none of its lanes ran (`if: ${{{{ {NO_VERDICT_IF} }}}}`)")
            for i in range(lanes[0], lanes[-1] + 1):
                cond = str((steps[i] or {}).get("if") or "")
                if LANE_IF in cond or "always()" in cond or "failure()" in cond:
                    continue
                label = (steps[i] or {}).get("name") or f"step {i}"
                out.append(f"{where}: {label!r} runs only if every step before it passed, so an earlier "
                           f"lane's red would skip it; its `if` holds `{LANE_IF}`")
    return out


def _workflows(tree) -> dict[str, dict]:
    import yaml  # the planner reads the workflows with PyYAML too

    out: dict[str, dict] = {}
    for p in runci_plan.HOSTED_WORKFLOWS:
        text = tree.text(str(p))
        if text is not None:
            out[str(p)] = yaml.safe_load(text) or {}
    return out


def _hosted(tree) -> dict[str, runci_plan.Hosted]:
    import yaml  # the planner reads the workflows with PyYAML too

    docs = [yaml.safe_load(tree.text(str(p)) or "") or {} for p in runci_plan.HOSTED_WORKFLOWS
            if tree.text(str(p)) is not None]
    return runci_plan.hosted_runs(docs)


def check(root: Path) -> int:
    tree = WorkTree(root)
    runci_text = tree.text(RUNCI)
    decl_text = tree.text(lane_decl.DECL_PATH)
    if runci_text is None or decl_text is None:
        print(f"lanes_gate: FAIL -- {RUNCI} or {lane_decl.DECL_PATH} is not a tracked file", file=sys.stderr)
        return 1
    asks = runci_plan.lane_asks(runci_text, runci_plan.lane_commands(), runci_plan.LANE_PACKAGES,
                                runci_plan.LANE_TOOLS, doors=runci_plan.tree_doors(tree))
    entries, _ = lane_decl.parse(decl_text)
    found = findings(runci_text, decl_text, tree, _hosted(tree), asks)
    workflows = _workflows(tree)
    found += cadence_findings(entries, workflows)
    found += mask_findings(workflows)
    for f in found:
        print(f"lanes_gate: {f}", file=sys.stderr)
    if found:
        print(f"lanes_gate: FAIL -- {len(found)} finding(s)", file=sys.stderr)
        return 1
    by = {c: sum(1 for e in entries if e.cls == c) for c in lane_decl.CLASSES}
    print(f"lanes_gate: OK -- {len(entries)} lane(s) declared, one per dispatch line: "
          + ", ".join(f"{n} {c}" for c, n in by.items())
          + f"; {sum(1 for e in entries if e.cadence == 'change')} judged by the change runs, "
          + f"{sum(1 for e in entries if e.cadence == 'nightly')} by the night alone")
    return 0


# -- the selftest --------------------------------------------------------------------------------

_RUNCI = (
    "layer_a_x() {\n    cargo test -p app\n}\n"
    "layer_b_y() {\n    _runci_table_legs B scripts/lib/legs.toml -- bash scripts/lib/legs.sh || return 1\n}\n"
    "run_layer A layer_a_x || overall=1\n"
    "run_layer B layer_b_y || overall=1\n"
)
_DECL = (
    'schema = "wz-lanes/5"\n\n'
    '[[lane]]\nid = "A"\nfn = "layer_a_x"\nclass = "D"\ndecl = ["docs/**"]\npackages = ["crates:app"]\n\n'
    '[[lane]]\nid = "B"\nfn = "layer_b_y"\nclass = "E"\nreason = "an oracle"\nlegs = "scripts/lib/legs.toml"\n'
)
_LEGS = row_table.legs_text(["app|hook|y|", "core|lane|x|"])


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"lanes_gate selftest: {name} FAILED {detail}")
        cases += 1

    files = {**lane_graph.FIXTURE, "scripts/lib/legs.toml": _LEGS, "docs/x.md": "x\n"}
    tree = MemoryTree(files, lane_graph.FIXTURE_LINKS)
    quiet: dict[str, runci_plan.Hosted] = {"A": runci_plan.Hosted({}), "B": runci_plan.Hosted({})}
    none: dict[str, runci_plan.Asks] = {}
    clean = findings(_RUNCI, _DECL, tree, quiet, none)
    expect("a declaration that agrees with everything has no finding", clean == [], clean)
    # Each case: the declaration, table or job broken one way, the word expected, and the
    # rule of `findings` whose removal turns the case red.
    for runci, decl, hosted, asks, word, rule in (
        (_RUNCI + "run_layer C layer_a_x || overall=1\n", _DECL, quiet, none, "UNDECLARED", "a dispatch id with no entry"),
        (_RUNCI, _DECL + '\n[[lane]]\nid = "Z"\nfn = "layer_z"\nclass = "D"\n', quiet, none, "ORPHAN", "an entry with no dispatch line"),
        (_RUNCI, _DECL + '\n[[lane]]\nid = "A"\nfn = "layer_a_x"\nclass = "D"\n', quiet, none, "DUPLICATE", "an id twice"),
        (_RUNCI, _DECL.replace('fn = "layer_a_x"', 'fn = "layer_a_other"'), quiet, none, "FIELD", "fn against the dispatch line"),
        (_RUNCI, _DECL.replace('class = "D"', 'class = "Q"'), quiet, none, "FIELD", "the schema"),
        (_RUNCI, _DECL.replace('"docs/**"', '"nowhere/**"'), quiet, none, "FIELD", "a glob that matches nothing"),
        (_RUNCI, _DECL.replace('"crates:app"', '"crates:ghost"'), quiet, none, "FIELD", "a package no workspace has"),
        (_RUNCI, _DECL.replace('legs = "scripts/lib/legs.toml"', 'legs = "scripts/lib/gone.sh"'), quiet, none, "FIELD", "a leg table that is not tracked"),
        (_RUNCI, _DECL.replace('legs = "scripts/lib/legs.toml"', 'legs = "docs/x.md"'), quiet, none, "FIELD", "a leg file that is no table of legs"),
        (_RUNCI.replace("_runci_table_legs B scripts/lib/legs.toml -- ", ""), _DECL, quiet, none, "FIELD",
         "a leg table its lane runs without judging what a run reached"),
        (_RUNCI.replace("    _runci_table_legs B", "    # _runci_table_legs B scripts/lib/legs.toml -- x\n    _runci_table_legs B")
         .replace("_runci_table_legs B scripts/lib/legs.toml -- bash", "bash"), _DECL, quiet, none, "FIELD",
         "a leg table judged only in a comment"),
        (_RUNCI, _DECL.replace('legs = "scripts/lib/legs.toml"\n', ''), quiet, none, "FIELD",
         "a table judged that the entry does not declare"),
        (_RUNCI, _DECL, {"A": runci_plan.Hosted({}, [({}, ["scripts/build-zenohd.sh"])]), "B": runci_plan.Hosted({})}, none, "FIELD", "class D under a provisioning job"),
        (_RUNCI, _DECL, quiet, {"A": runci_plan.Asks(["qemu-system-arm"])}, "FIELD", "class D asking for a program"),
        (_RUNCI, _DECL.replace('class = "E"\nreason = "an oracle"\n', 'class = "S"\nreason = "timed"\nnondet = ["wall-clock"]\n'),
         quiet, none, "FIELD", "an S lane that does not write out its sample"),
    ):
        got = findings(runci, decl, tree, hosted, asks)
        expect(f"refused: {rule}", any(f.startswith(word) for f in got), got)
    ghost = row_table.legs_text(["app|hook|y|", "ghost|lane|x|"])
    ghosted = MemoryTree({**files, "scripts/lib/legs.toml": ghost}, lane_graph.FIXTURE_LINKS)
    got = findings(_RUNCI, _DECL, ghosted, quiet, none)
    # Red if the rows of a leg table are not resolved against the workspaces.
    expect("refused: a leg row naming a package no workspace has", any("ghost" in f for f in got), got)
    e_asks = findings(_RUNCI, _DECL, tree, quiet, {"B": runci_plan.Asks(["zenohd"])})
    # Red if the class-D machine rule is applied to an E lane too.
    expect("an E lane may ask the machine", e_asks == [], e_asks)
    d_tool = findings(_RUNCI, _DECL, tree, quiet,
                      {"A": runci_plan.Asks(tools=[runci_plan.KCONFIG_TOOL])})
    # Red if a tool of bx's store, keyed by its pin, is read as the machine's.
    expect("a D lane may ask a tool of bx's store", d_tool == [], d_tool)
    sampled = _DECL.replace('class = "E"\nreason = "an oracle"\n',
                            'class = "S"\nreason = "timed"\nnondet = ["wall-clock"]\nsample = { runs = 5, passes = 5 }\n')
    got = findings(_RUNCI, sampled, tree, quiet, none)
    # Red if the sample check refuses an S lane that writes its sample out.
    expect("an S lane that writes out its sample has no finding", got == [], got)
    cases += _selftest_cadence()
    cases += _selftest_mask()
    print(f"lanes_gate selftest: {cases} cases pass")
    return 0


def _selftest_cadence() -> int:
    """The CADENCE rule over workflow fixtures; the number of cases."""
    decl = (
        'schema = "wz-lanes/5"\n\n'
        '[[lane]]\nid = "A"\nfn = "layer_a_x"\nclass = "D"\ntier = "postsubmit"\n\n'
        '[[lane]]\nid = "B"\nfn = "layer_b_y"\nclass = "D"\ntier = "postsubmit"\ncadence = "nightly"\n'
        'cadence_reason = "one run is 5 h"\n\n'
        '[[lane]]\nid = "C"\nfn = "layer_c_z"\nclass = "D"\ntier = "postsubmit"\ncadence = "change"\n'
    )
    entries, bad = lane_decl.parse(decl)
    assert bad == [], bad

    def job(lane: str | None, cond: str | None = None) -> dict:
        j: dict = {"steps": [{"run": f"bash scripts/run-ci.sh --layer {lane}" if lane else "true"}]}
        if cond is not None:
            j["if"] = cond
        return j

    both = {"push": {"branches": ["main"]},
            "workflow_dispatch": {"inputs": {NIGHT_INPUT: {"type": "boolean", "default": False}}}}
    clean = {"on": both, "jobs": {
        "a": job("A", PUSH_RUN),
        "b": job("B", NIGHTLY_RUN),
        "settle": job(None, f"always() && {NIGHTLY_RUN}"),
        "report": job(None, f"{PUSH_ONLY} && github.ref == 'refs/heads/main'"),
    }}
    planned = {"a": {**job("A", PUSH_RUN), "needs": "plan"}, "b": {**job("B", NIGHTLY_RUN), "needs": ["plan"]}}
    cases = 0
    changed = {"push": {"branches": ["main"]}, "workflow_dispatch": {"inputs": {
        NIGHT_INPUT: {"type": "boolean", "default": False}, CHANGE_INPUT: {"type": "boolean", "default": False}}}}
    off = f"{NIGHTLY_RUN} && {CHANGE_OFF}"
    asked = {"workflow_dispatch": {"inputs": {CHANGE_INPUT: {"type": "boolean", "default": False}}}}
    # Each case: the workflows, whether a CADENCE finding is wanted, and the rule it exercises.
    for flows, want, rule in (
        # Red if a change run's jobs are not read as judging the change lanes, or a night's job kept
        # off the change runs is not read as nightly.
        ({"ci.yml": {"on": changed, "jobs": {"c": job("C", NIGHTLY_RUN), "b": job("B", off), "a": job("A", PUSH_RUN)}}},
         False, "a change lane on the dispatched runs, a nightly lane kept off the change runs"),
        ({"ci.yml": {"on": changed, "jobs": {"b": job("B", NIGHTLY_RUN)}}}, True,
         "a nightly lane a change run would run"),
        ({"ci.yml": {"on": changed, "jobs": {"c": job("C", off)}}}, True,
         "a change lane kept off the change runs"),
        ({"ci.yml": {"on": both, "jobs": {"c": job("C", NIGHTLY_RUN)}}}, True,
         "a change lane in a workflow no change run is dispatched of"),
        ({"nightly.yml": {"on": asked, "jobs": {"c": job("C"), "b": job("B", CHANGE_OFF)}}}, False,
         "a dispatch-only workflow that takes the change input: change and nightly jobs"),
        ({"nightly.yml": {"on": asked, "jobs": {"b": job("B")}}}, True,
         "a nightly lane on the change run of a dispatch-only workflow"),
        ({"ci.yml": clean}, False, "push and nightly jobs that say their run, each running its own lanes"),
        # Red if the boolean key PyYAML gives `on` is not read as the triggers.
        ({"ci.yml": {True: both, "jobs": clean["jobs"]}}, False, "the triggers under PyYAML's key for `on`"),
        ({"mutation.yml": {"on": {"schedule": None}, "jobs": {"b": job("B")}}}, False,
         "a nightly lane in a workflow only a schedule starts"),
        # Red if a workflow only a dispatch starts reads as saying no run for its jobs.
        ({"nightly.yml": {"on": {"workflow_dispatch": None}, "jobs": {"b": job("B")}}}, False,
         "a nightly lane in a workflow only a dispatch starts"),
        ({"nightly.yml": {"on": {"workflow_dispatch": None}, "jobs": {"a": job("A")}}}, True,
         "a push lane in a workflow only a dispatch starts"),
        ({"ci.yml": {"on": {"push": None}, "jobs": {"a": job("A")}}}, False,
         "a push lane in a workflow only a push starts"),
        ({"ci.yml": {**clean, "jobs": {**clean["jobs"], "b": job("B")}}}, True,
         "a job of a push workflow with a night whose `if` says no run"),
        # Red if the plan every run needs must say one run, which would skip the other's jobs.
        ({"ci.yml": {**clean, "jobs": {"plan": job(None), **planned}}}, False,
         "a lane-less job a job of each run needs"),
        ({"ci.yml": {**clean, "jobs": {"plan": job(None), "a": planned["a"]}}}, True,
         "a lane-less job only the push run needs"),
        ({"ci.yml": {**clean, "jobs": {"plan": job("A"), **planned}}}, True,
         "a job each run needs that runs a lane itself"),
        ({"ci.yml": {**clean, "jobs": {**clean["jobs"], "b": job("B", PUSH_RUN)}}}, True,
         "a nightly lane on the push run"),
        ({"ci.yml": {**clean, "jobs": {**clean["jobs"], "a": job("A", NIGHTLY_RUN)}}}, True,
         "a push lane on the night only"),
        ({"ci.yml": {"on": {"push": None}, "jobs": {"b": job("B")}}}, True,
         "a nightly lane in a workflow only a push starts"),
        ({"mutation.yml": {"on": {"schedule": None}, "jobs": {"a": job("A")}}}, True,
         "a push lane in a workflow only a schedule starts"),
        ({"ci.yml": {**clean, "jobs": {**clean["jobs"], "a": job("A", f"{PUSH_RUN} && {NIGHTLY_RUN}")}}}, True,
         "a job whose `if` claims both runs"),
        # Red if a schedule beside the push passes: its run would be neither the push run nor the night.
        ({"ci.yml": {**clean, "on": {**both, "schedule": [{"cron": "13 12 * * *"}]}}}, True,
         "a push workflow with a schedule too"),
        # Red if a workflow a push starts with no night reads its jobs as owing a word.
        ({"ci.yml": {"on": {"push": None, "workflow_dispatch": None}, "jobs": {"a": job("A")}}}, False,
         "a push lane in a push workflow whose dispatch takes no night"),
        ({"ci.yml": {"on": {"push": None, "workflow_dispatch": None}, "jobs": {"b": job("B", NIGHTLY_RUN)}}},
         True, "a nightly lane in a push workflow with no night"),
        ({"mutation.yml": {"on": {"schedule": [{"cron": "41 4 * * *"}]}, "jobs": {"b": job("B")}}}, False,
         "a workflow only a schedule starts keeps its own cron"),
    ):
        got = cadence_findings(entries, flows)
        if want != any(f.startswith("CADENCE") for f in got):
            raise AssertionError(f"lanes_gate selftest: cadence, {rule}: FAILED {got}")
        cases += 1
    return cases


def _selftest_mask() -> int:
    """The MASK rule over workflow fixtures; the number of cases."""
    lane_if = f"${{{{ {LANE_IF} }}}}"
    ready = {"name": "Prerequisites ready", "id": READY_ID, "run": "true"}
    no_verdict = {"name": "No verdict", "if": f"${{{{ {NO_VERDICT_IF} }}}}", "run": "exit 1"}

    def lane(lane_id: str, cond: str | None = lane_if) -> dict:
        step = {"name": f"Layer {lane_id}", "run": f"bash scripts/run-ci.sh --layer {lane_id}"}
        if cond is not None:
            step["if"] = cond
        return step

    def flow(*steps: dict) -> dict:
        return {"ci.yml": {"jobs": {"j": {"steps": [{"uses": "actions/checkout@v4"}, *steps]}}}}

    clean = (ready, no_verdict, lane("A"), {"name": "build", "if": lane_if, "run": "make"}, lane("B"),
             {"name": "upload", "run": "true"})
    cases = 0
    for flows, want, rule in (
        (flow(*clean), False, "every lane and the build between them run on the prerequisites alone"),
        ({"ci.yml": {"jobs": {"j": {"steps": [{"run": "true"}]}}}}, False, "a job of no lane owes nothing"),
        (flow(*clean[:5], {"name": "margin", "if": "always()", "run": "true"}), False,
         "a step after the last lane keeps its own rule"),
        (flow(ready, no_verdict, lane("A"), {"name": "save", "if": "always() && x", "run": "true"}, lane("B")),
         False, "a step of its own status rule between lanes"),
        # Red if a lane that runs only after every earlier step passed is not named.
        (flow(ready, no_verdict, lane("A"), lane("B", None)), True, "a lane on the default status rule"),
        (flow(ready, no_verdict, lane("A"), lane("B", "${{ !cancelled() }}")), True,
         "a lane that runs after a red lane but also after a failed prerequisite"),
        # Red if a build between two lanes may still be skipped by the first lane's red.
        (flow(ready, no_verdict, lane("A"), {"name": "build", "run": "make"}, lane("B")), True,
         "a build between lanes on the default status rule"),
        (flow(no_verdict, lane("A")), True, "no step ends the prerequisites"),
        (flow(lane("A"), ready, no_verdict, lane("B")), True, "the prerequisites end after the first lane"),
        # Red if a failed prerequisite could leave a job with no line saying that its lanes did not run.
        (flow(ready, lane("A")), True, "no step says that no lane ran"),
    ):
        got = mask_findings(flows)
        if want != any(f.startswith("MASK") for f in got):
            raise AssertionError(f"lanes_gate selftest: mask, {rule}: FAILED {got}")
        cases += 1
    return cases


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check(Path(__file__).resolve().parents[2])
    print("usage: lanes_gate.py --check | --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
