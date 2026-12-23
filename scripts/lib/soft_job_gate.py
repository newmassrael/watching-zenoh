#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh soft_job_gate by every
# caller of its check. This file stays for --hosted and --hosted-last, which
# ask GitHub, and for its selftest.
"""R4583 (no register item) -- every soft job of a workflow carries a promise, and keeps it.

## The defect this closes

A job or step with `continue-on-error` reads as a pass whatever it did: the run
concludes `success`, so a reader of run verdicts never sees it. The
Windows package jobs of `platform.yml` failed on every hosted run from the day they
were added (the packager decoded `cargo metadata` in the runner's ANSI code page),
and every one of those runs concluded `success`. Each soft site's own comment
promises that it becomes a gate once two consecutive hosted runs read it green;
nothing held that promise, and nothing read whether the site was red.

A soft STEP hides better than a soft job: the jobs API reports its conclusion as
`success` too. Measured 2026-11-21 on Platform run 44869972603: the macOS
multicast step's log ends `Process completed with exit code 1.` while the API says
`success`, and both steps of the cooperative-engine job's Windows row had failed to
link on each of the six main runs read, behind a job that concluded `success`.
Only the job log carries a soft step's verdict, so that is what the hosted half
reads.

## What is a soft site

  * `continue-on-error` on a job or a step, with any value but `false` (an expression
    can be true);
  * a step whose run script turns its command's failure into a warning
    (`|| echo "::warning...`): the step concludes `success` whatever the command did.

The other `|| true` lines of the workflows were read when this gate was written:
they are diagnostic listings, a cgroup read and the disk-headroom prune, whose
failure is no verdict anyone relies on. No workflow uses `set +e`.

## The declaration (deploy/soft_jobs.json)

One entry per site: `workflow`, `job` (its key under `jobs:`), `step` (its `name:`,
null for a job-level site), `kind`, `why_soft`, `gate_when` (the promise),
`promote_after_green` (consecutive green main runs on every instance of the job
that make it a gate), `allowed_consecutive_red` (consecutive red main runs the
hosted reading tolerates), `declared` and `expires` (ISO dates, at most
MAX_TERM_DAYS apart). Optional: `observe_only` (an instance name mapped to why that
instance is an observation with no gate promise; its readings never fail and it
holds the promotion), `note`, and `renewals` (`{on, until, why}`, each extending the
expiry by at most MAX_TERM_DAYS from the day it was made, with a reason).

## Static (--check, Layer C0): each a FAIL

  UNDECLARED  a soft site with no declaration
  ORPHAN      a declaration whose site is gone (promoted, renamed or removed)
  DUPLICATE   two declarations of one site
  FIELD       a declaration missing a field, with one of the wrong shape, or with
              a field this file does not know
  KIND        a declaration whose kind is not its site's
  EXPIRED     today is past the expiry (the last renewal's `until`)
  TERM        an expiry or a renewal more than MAX_TERM_DAYS ahead of its date, a
              renewal that does not extend the expiry, or one with no reason
  NAMELESS    a soft step with no `name:` (a declaration keys on it)
  UNREADABLE  a site the hosted half could not find: a job name that does not
              render, a step name with an expression in it, a script's log anchor
              another step of the job shares, a step that calls an action with a
              step after it, or an earlier call of that action, that has no plain
              name, two soft steps of one job with one name, an observe-only key
              that is not an instance of the job
  READERS     the text scan and the YAML parse disagree on the soft sites
  EMPTY       no workflow was read
  OVERSIZE    a workflow file larger than WORKFLOW_SIZE_CEILING bytes
  PUSH_JOBS   the workflows a push to main starts can hold more than PUSH_JOB_CEILING runners
              at once, or one of their jobs has a matrix this reader cannot expand or a
              `needs` cycle
  PUSH_TIME   the longest `needs` chain of a push run's jobs, by `timeout-minutes`, is longer
              than PUSH_MINUTES_CEILING

The expiry makes the check depend on the calendar on purpose: a soft site that
nobody revisits turns Layer C0 red on its own date.

A workflow file too large loses every verdict of its jobs at once, more quietly
than a soft site does. GitHub starts no run of a workflow file larger than 500 KB:
"Each workflow file in the .github/workflows directory must be 500 KB or smaller
to trigger a run" (https://docs.github.com/en/actions/reference/limits, "Workflow
file size"). A push then makes a run with no job whose only word is "workflow file
issue", and so does every push after it. ci.yml reached the limit one job at a
time: a run of it at 510,000 bytes started and one at 517,361 bytes did not, so the
500 KB is WORKFLOW_SIZE_LIMIT, 512,000 bytes. OVERSIZE fails a file at
WORKFLOW_SIZE_CEILING, a few jobs short of the limit, so the file is split (into a
second workflow, a reusable workflow or a composite action, as GitHub advises)
while each of its runs still starts. The size is the file's on disk.

A push that asks for more runners than it gets loses its verdict as surely. The
account's twenty runners are shared with another repository that holds about
fourteen, and the owner held a push to six runners and 60 minutes (2026-12-06;
docs/verdicts-in-the-fleet.md, "One push in six slots"). A run that asks for more
queues for hours, every landing behind it waits in its concurrency group and is
replaced with no job run, and main goes ungraded: run 47711311365 made 42 jobs, and
70 minutes after it started 32 of them still waited. PUSH_JOBS counts the jobs of
every workflow a push to main starts, a matrix row as a job, leaving out a job whose
`if` names the night alone (in the words `lanes_gate.py` holds such a
workflow's jobs to), and takes the most of them that no `needs` orders: two jobs
of which one waits for the other never hold runners together. That is the width of
the order, which Dilworth's theorem gives as the jobs less a largest matching of
each to one that waits for it. PUSH_TIME adds the `timeout-minutes` along each
`needs` chain of those jobs; a job that declares none counts GitHub's 360. Both
read what the workflows allow, not what a run took: the wait for a free runner is
in neither.

## Hosted (--hosted <run-id>... | --hosted-last [N])

Reads each named run, or the last N completed push runs and the last N completed
scheduled runs on main of every workflow with a declared site (a lane judged once a
night runs only in the scheduled ones, and a job a run did not start is left out of
its reading) (N defaults to the largest window a declaration
needs), through `gh api repos/<owner>/<repo>/actions/...` with the owner and repo
read from `git remote get-url origin`. A job-level site is read from its job's
conclusion; a step-level one from its section of the job log, from
`##[group]Run <first line of its script>` to the next step: any `##[error]` line in
it is red, and for a warning-swallow step any `##[warning]` line too. A step that
calls an action opens `##[group]Run <the action>` and the action's own steps open
groups inside it, so its section runs to the group of the job's next step that ran,
which the jobs API names; one action called twice in a job is told apart by which
of the calls ran, and a count of groups those steps do not account for is unread.

Per instance of the job (a matrix row), newest run first, leaving out the runs
it did not run in: FAIL when the newest red streak is longer than
`allowed_consecutive_red`, and also while the instance is recovering from such a
breach with fewer than `promote_after_green` greens since; a breach is cleared by
the evidence that would promote the site. `promote` is printed, with the edit,
when every instance has read green on `promote_after_green` consecutive runs and
none is observe-only; a job-level site waits for the soft steps of its job, since
its job concludes success while they fail.

Exit codes: 0 every site within its promise; 1 a site broke it (or, for
--check, a rule failed); 2 usage; 3 NOT-MEASURED (no gh, no network, an
unreadable answer or log, or nothing read at all), never a pass.

Modes (one required): --check [--today YYYY-MM-DD], --selftest,
--hosted <run-id>..., --hosted-last [N].
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from collections import Counter
from dataclasses import dataclass, field
from datetime import date
from itertools import product
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import hosted_cancelled_kind  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS_DIR = ".github/workflows"
DECLARATIONS = "deploy/soft_jobs.json"

MAX_TERM_DAYS = 90
#: GitHub's 500 KB per workflow file, in the bytes a run of ci.yml measured it at.
WORKFLOW_SIZE_LIMIT = 512_000
#: The largest workflow file OVERSIZE passes: about 30 KB, a few jobs, under the limit.
WORKFLOW_SIZE_CEILING = 480_000
#: The most runners one push to main may hold at once (the owner's decision, in the docstring).
PUSH_JOB_CEILING = 6
#: The most minutes the longest `needs` chain of a push's jobs may take, by the same decision.
PUSH_MINUTES_CEILING = 60
#: GitHub's `timeout-minutes` of a job that declares none.
DEFAULT_JOB_MINUTES = 360
#: How a job's `if` names its run in a workflow a push starts that has a night (a dispatch with
#: the `night` input), in the words `lanes_gate.py` (CADENCE) holds it to: a push job, a
#: push-only job, a job of the night. The same text as there, which the selftest holds.
PUSH_RUN = "(github.event_name != 'workflow_dispatch' || !inputs.night)"
PUSH_ONLY = "github.event_name == 'push'"
NIGHTLY_RUN = "(github.event_name == 'workflow_dispatch' && inputs.night)"
SOON_DAYS = 14
MIN_PROSE = 20
GH_TIMEOUT_S = 120

EXIT_OK = 0
EXIT_FAIL = 1
EXIT_USAGE = 2
EXIT_NOT_MEASURED = 3

KIND_COE = "continue-on-error"
KIND_SWALLOW = "warning-swallow"
KINDS = (KIND_COE, KIND_SWALLOW)

REQUIRED = {
    "workflow": "str",
    "job": "str",
    "step": "str-or-null",
    "kind": "str",
    "why_soft": "prose",
    "gate_when": "prose",
    "promote_after_green": "int>=1",
    "allowed_consecutive_red": "int>=0",
    "declared": "date",
    "expires": "date",
}
OPTIONAL = ("observe_only", "note", "renewals")
RENEWAL_KEYS = ("on", "until", "why")

GREEN = "G"
RED = "R"
NOT_RUN = "-"
UNREAD = "?"

# The text reader marks a soft step that has no name with this, so that the YAML
# side, which reports it as NAMELESS, is not also told the two readers disagree.
NAMELESS_STEP = ""

SWALLOW = re.compile(r"""\|\|\s*echo\s+["']?::warning""")
COE_LINE = re.compile(r"^(\s*)(?:-\s+)?continue-on-error:\s*(.*?)\s*(?:#.*)?$")
JOB_KEY = re.compile(r"^  ([A-Za-z_][A-Za-z0-9_-]*):\s*(?:#.*)?$")
ITEM = re.compile(r"^(\s*)-(?:\s|$)")
ITEM_NAME = re.compile(r"^\s*-\s+name:\s*(.*)$")
MATRIX_EXPR = re.compile(r"\$\{\{\s*matrix\.([A-Za-z0-9_-]+)\s*\}\}")
ANY_EXPR = re.compile(r"\$\{\{.*?\}\}")
DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
LOG_STAMP = re.compile(r"^\ufeff?\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z ?")
GROUP_RUN = "##[group]Run "
SECTION_ENDS = ("Post job cleanup.", "Evaluate and set job outputs", "Cleaning up orphan processes")
FRAME_STEPS = ("Set up job", "Complete job")
REMOTE = re.compile(r"github\.com[:/]+([^/\s]+)/([^/\s]+?)(?:\.git)?/?$")


class Unreadable(RuntimeError):
    """An input could not be read. Never a pass."""


@dataclass
class Site:
    workflow: str
    job: str
    step: str | None
    kind: str
    line: int = 0
    instances: list[str] | None = None
    anchor: str | None = None
    # A step that calls an action: the names of the job's earlier steps calling the same
    # one, and (name, anchor) of every step after it, which bound its section of the log.
    calls_action: bool = False
    before: list = field(default_factory=list)
    after: list = field(default_factory=list)

    @property
    def key(self) -> tuple:
        return (self.workflow, self.job, self.step, self.kind)

    def label(self) -> str:
        where = f"{self.workflow}:{self.line}" if self.line else self.workflow
        what = f"job {self.job}" + (f" / step {self.step!r}" if self.step is not None else "")
        return f"{where} {what} ({self.kind})"


@dataclass
class Scan:
    sites: dict = field(default_factory=dict)
    problems: list = field(default_factory=list)
    workflows: int = 0


# -- reading the workflows -------------------------------------------------------


def _yaml_load(text: str, rel: str):
    try:
        import yaml
    except ImportError as exc:
        raise Unreadable("PyYAML is not importable, so no workflow can be parsed") from exc
    try:
        return yaml.safe_load(text)
    except yaml.YAMLError as exc:
        raise Unreadable(f"{rel} is not YAML: {exc}") from exc


def _is_soft(value) -> bool:
    if value is None or value is False:
        return False
    return not (isinstance(value, str) and value.strip().lower() in ("", "false"))


def _unquote(raw: str) -> str:
    s = raw.strip()
    if len(s) >= 2 and s[0] == s[-1] == "'":
        return s[1:-1].replace("''", "'")
    if len(s) >= 2 and s[0] == s[-1] == '"':
        try:
            return json.loads(s)
        except ValueError:
            return s[1:-1]
    return re.sub(r"\s+#.*$", "", s)


def _indent(line: str) -> int:
    return len(line) - len(line.lstrip(" "))


def _meaningful(line: str) -> bool:
    stripped = line.strip()
    return bool(stripped) and not stripped.startswith("#")


def text_sites(rel: str, text: str) -> tuple[list, list]:
    """(job, step name or None, kind, line) for every soft line of the text, and problems.

    The YAML parse is the reading the sites are taken from; this one is the
    independent count it is held to, and the source of the line numbers.
    """
    lines = text.splitlines()
    in_jobs = []
    inside = False
    for line in lines:
        if re.match(r"^jobs:\s*(?:#.*)?$", line):
            inside = True
        elif line[:1] not in ("", " ", "#"):
            inside = False
        in_jobs.append(inside)

    def job_of(i: int):
        for j in range(i, -1, -1):
            m = JOB_KEY.match(lines[j])
            if m and in_jobs[j]:
                return m.group(1)
        return None

    def step_name(start: int) -> str:
        m = ITEM_NAME.match(lines[start])
        if m:
            return _unquote(m.group(1))
        base = _indent(lines[start])
        for j in range(start + 1, len(lines)):
            if not _meaningful(lines[j]):
                continue
            if _indent(lines[j]) <= base:
                break
            m = re.match(r"^\s*name:\s*(.*)$", lines[j])
            if m and _indent(lines[j]) == base + 2:
                return _unquote(m.group(1))
        return NAMELESS_STEP

    def owner(i: int, through: bool):
        """('step', start line) or ('job', key) for the line at i, or None."""
        if ITEM.match(lines[i]):
            return ("step", i)
        threshold = _indent(lines[i])
        for j in range(i - 1, -1, -1):
            if not _meaningful(lines[j]) or _indent(lines[j]) >= threshold:
                continue
            if ITEM.match(lines[j]):
                return ("step", j)
            m = JOB_KEY.match(lines[j])
            if m and in_jobs[j]:
                return ("job", m.group(1))
            if not through:
                return None
            threshold = _indent(lines[j])
        return None

    found: list = []
    problems: list = []
    for i, line in enumerate(lines):
        if not in_jobs[i] or line.lstrip().startswith("#"):
            continue
        hits = []
        m = COE_LINE.match(line)
        if m and _is_soft(_unquote(m.group(2))):
            hits.append((KIND_COE, False))
        if SWALLOW.search(line):
            hits.append((KIND_SWALLOW, True))
        for kind, through in hits:
            own = owner(i, through)
            if own is None or (own[0] == "job" and kind == KIND_SWALLOW):
                problems.append(
                    f"READERS {rel}:{i + 1}: a {kind} line the text reader cannot place on "
                    "a job or a step, so the YAML parse may not see it either"
                )
                continue
            if own[0] == "job":
                found.append((own[1], None, kind, i + 1))
            else:
                found.append((job_of(own[1]), step_name(own[1]), kind, i + 1))
    return found, problems


def matrix_rows(job: dict):
    """The rows of the job's matrix as GitHub expands it, each a dict of its values: [{}] for a
    job with no matrix, None for a matrix this reader cannot expand."""
    strategy = job.get("strategy")
    matrix = strategy.get("matrix") if isinstance(strategy, dict) else None
    combos: list = [{}]
    if matrix is not None:
        if not isinstance(matrix, dict):
            return None
        axes = {k: v for k, v in matrix.items() if k not in ("include", "exclude")}
        if any(not isinstance(v, list) for v in axes.values()):
            return None
        combos = [dict(zip(axes, vals)) for vals in product(*axes.values())] if axes else []
        for exc in matrix.get("exclude") or []:
            if not isinstance(exc, dict):
                return None
            combos = [c for c in combos if not all(c.get(k) == v for k, v in exc.items())]
        base = list(combos)
        for inc in matrix.get("include") or []:
            if not isinstance(inc, dict):
                return None
            matched = False
            for c in base:
                if all(c.get(k) == v for k, v in inc.items() if k in axes):
                    c.update({k: v for k, v in inc.items() if k not in axes})
                    matched = True
            if not matched:
                combos.append(dict(inc))
    return combos


def render_instances(job_key: str, job: dict):
    """The job's run names, one per matrix row, or None when one cannot be rendered."""
    combos = matrix_rows(job)
    if combos is None:
        return None
    template = job.get("name")
    names = []
    for c in combos:
        if isinstance(template, str):
            rendered = MATRIX_EXPR.sub(
                lambda m, c=c: str(c[m.group(1)]) if m.group(1) in c else m.group(0), template
            )
        elif c:
            rendered = f"{job_key} ({', '.join(str(v) for v in c.values())})"
        else:
            rendered = job_key
        if ANY_EXPR.search(rendered):
            return None
        names.append(rendered)
    return names


def step_anchor(step: dict):
    """What the job log prints after `##[group]Run ` for this step."""
    run = step.get("run")
    if isinstance(run, str):
        for line in run.splitlines():
            if line.strip():
                return line.strip()
        return None
    uses = step.get("uses")
    return uses.strip() if isinstance(uses, str) else None


def anchor_regex(anchor: str):
    return re.compile(".*?".join(re.escape(p) for p in ANY_EXPR.split(anchor)))


def _plain_name(step: dict) -> bool:
    """Whether the jobs API lists the step under the name the workflow spells."""
    name = step.get("name")
    return isinstance(name, str) and bool(name.strip()) and not ANY_EXPR.search(name)


def scan_workflow(rel: str, text: str, scan: Scan) -> None:
    doc = _yaml_load(text, rel)
    scan.workflows += 1
    jobs = doc.get("jobs") if isinstance(doc, dict) else None
    parsed: list = []
    if isinstance(jobs, dict):
        for job_key, job in jobs.items():
            if not isinstance(job, dict):
                continue
            instances = render_instances(job_key, job)
            steps = [s for s in job.get("steps") or [] if isinstance(s, dict)]
            anchors = [step_anchor(s) for s in steps]
            job_sites: list = []
            if _is_soft(job.get("continue-on-error")):
                job_sites.append(Site(rel, job_key, None, KIND_COE, instances=instances))
            for idx, step in enumerate(steps):
                kinds = []
                if _is_soft(step.get("continue-on-error")):
                    kinds.append(KIND_COE)
                if isinstance(step.get("run"), str) and SWALLOW.search(step["run"]):
                    kinds.append(KIND_SWALLOW)
                if not kinds:
                    continue
                name = step.get("name")
                if not isinstance(name, str) or not name.strip():
                    scan.problems.append(
                        f"NAMELESS {rel}: job {job_key}, step #{idx + 1} is soft and has no "
                        "`name:`; a declaration keys on the name, so give it one"
                    )
                    continue
                if ANY_EXPR.search(name):
                    scan.problems.append(
                        f"UNREADABLE {rel}: job {job_key}, step {name!r}: the jobs API names a "
                        "step by its rendered name, which a declaration cannot spell"
                    )
                anchor = anchors[idx]
                calls_action = anchor is not None and not isinstance(step.get("run"), str)
                twins = [i for i, a in enumerate(anchors) if a == anchor and i != idx]
                before: list = []
                after: list = []
                if anchor is None or (twins and not calls_action):
                    why = "missing" if anchor is None else "shared by another step of the job"
                    scan.problems.append(
                        f"UNREADABLE {rel}: job {job_key}, step {name!r}: its log anchor "
                        f"{anchor!r} is {why}, so the hosted reading cannot find its section"
                    )
                elif calls_action:
                    earlier = [steps[i] for i in twins if i < idx]
                    unnamed = sum(1 for s in earlier + steps[idx + 1:] if not _plain_name(s))
                    if unnamed:
                        scan.problems.append(
                            f"UNREADABLE {rel}: job {job_key}, step {name!r} calls an action, "
                            "whose log section ends at the job's next step that ran: "
                            f"{unnamed} step(s) after it, or calling the same action before it, "
                            "have no plain `name:`, so the jobs API cannot say which of them ran"
                        )
                    before = [s.get("name") for s in earlier]
                    after = [(s.get("name"), anchors[i]) for i, s in enumerate(steps) if i > idx]
                for kind in kinds:
                    job_sites.append(
                        Site(
                            rel,
                            job_key,
                            name,
                            kind,
                            instances=instances,
                            anchor=anchor,
                            calls_action=calls_action,
                            before=before,
                            after=after,
                        )
                    )
            if job_sites and instances is None:
                scan.problems.append(
                    f"UNREADABLE {rel}: job {job_key} has soft sites and a run name this "
                    "reader cannot render from its matrix, so no hosted job matches it"
                )
            parsed.extend(job_sites)

    text_found, text_problems = text_sites(rel, text)
    scan.problems.extend(text_problems)
    text_keys = Counter((j, s, k) for j, s, k, _ in text_found if s != NAMELESS_STEP)
    yaml_keys = Counter((s.job, s.step, s.kind) for s in parsed)
    if text_keys != yaml_keys:
        scan.problems.append(
            f"READERS {rel}: the text scan and the YAML parse disagree on the soft sites "
            f"(text only: {list((text_keys - yaml_keys).elements())}; "
            f"YAML only: {list((yaml_keys - text_keys).elements())})"
        )
    lines: dict = {}
    for j, s, k, ln in text_found:
        lines.setdefault((j, s, k), []).append(ln)
    for site in parsed:
        if site.key in scan.sites:
            scan.problems.append(
                f"UNREADABLE {rel}: two soft steps of job {site.job} are named {site.step!r}; "
                "a declaration cannot tell them apart"
            )
            continue
        got = lines.get((site.job, site.step, site.kind)) or []
        site.line = got[0] if got else 0
        scan.sites[site.key] = site


def scan_tree(texts: dict) -> Scan:
    scan = Scan()
    for rel in sorted(texts):
        try:
            scan_workflow(rel, texts[rel], scan)
        except Unreadable as exc:
            scan.problems.append(f"EMPTY {exc}")
    if scan.workflows == 0:
        scan.problems.append(
            f"EMPTY no workflow under {WORKFLOWS_DIR} was read; a gate that cannot see its "
            "subject must not pass"
        )
    return scan


# -- the declarations -------------------------------------------------------------


def _date(value):
    if not isinstance(value, str) or not DATE.match(value):
        return None
    try:
        return date.fromisoformat(value)
    except ValueError:
        return None


def _shape_ok(kind: str, value) -> bool:
    if kind == "str":
        return isinstance(value, str) and bool(value.strip())
    if kind == "str-or-null":
        return value is None or (isinstance(value, str) and bool(value.strip()))
    if kind == "prose":
        return isinstance(value, str) and len(value.strip()) >= MIN_PROSE
    if kind == "date":
        return _date(value) is not None
    if kind.startswith("int>="):
        floor = int(kind[len("int>="):])
        return isinstance(value, int) and not isinstance(value, bool) and value >= floor
    raise ValueError(kind)


def expiry_of(decl: dict):
    """The date the declaration lapses on: its last renewal's, else its own."""
    renewals = decl.get("renewals")
    if isinstance(renewals, list) and renewals and isinstance(renewals[-1], dict):
        return _date(renewals[-1].get("until"))
    return _date(decl.get("expires"))


def check_declaration(i: int, decl, today: date) -> list:
    if not isinstance(decl, dict):
        return [f"FIELD declaration #{i + 1}: not an object"]
    tag = f"declaration #{i + 1} ({decl.get('job')} / {decl.get('step')!r})"
    out = []
    for key, kind in REQUIRED.items():
        if key not in decl:
            out.append(f"FIELD {tag}: `{key}` is missing")
        elif not _shape_ok(kind, decl[key]):
            out.append(f"FIELD {tag}: `{key}` is not {kind} (read {decl[key]!r})")
    for key in decl:
        if key not in REQUIRED and key not in OPTIONAL:
            out.append(f"FIELD {tag}: `{key}` is not a field this file knows")
    if decl.get("kind") not in KINDS:
        out.append(f"FIELD {tag}: `kind` is one of {list(KINDS)}")
    if decl.get("kind") == KIND_SWALLOW and decl.get("step") is None:
        out.append(f"FIELD {tag}: a warning-swallow is a step, so `step` names it")
    if "note" in decl and not _shape_ok("str", decl["note"]):
        out.append(f"FIELD {tag}: `note` is empty")
    obs = decl.get("observe_only")
    if "observe_only" in decl and (
        not isinstance(obs, dict)
        or not obs
        or not all(isinstance(k, str) and _shape_ok("prose", v) for k, v in obs.items())
    ):
        out.append(f"FIELD {tag}: `observe_only` maps an instance name to why it is only observed")
    declared, expires = _date(decl.get("declared")), _date(decl.get("expires"))
    if declared and expires:
        if expires < declared:
            out.append(f"TERM {tag}: expires {expires}, before it was declared ({declared})")
        elif (expires - declared).days > MAX_TERM_DAYS:
            out.append(
                f"TERM {tag}: expires {(expires - declared).days} days after it was declared; "
                f"a term is at most {MAX_TERM_DAYS} days"
            )
    if "renewals" in decl:
        renewals = decl["renewals"]
        if not isinstance(renewals, list) or not renewals:
            out.append(f"FIELD {tag}: `renewals` is a non-empty list of {{on, until, why}}")
            renewals = []
        current = expires
        for n, ren in enumerate(renewals):
            rtag = f"{tag}, renewal #{n + 1}"
            if not isinstance(ren, dict) or set(ren) != set(RENEWAL_KEYS):
                out.append(f"FIELD {rtag}: a renewal is exactly {{on, until, why}}")
                current = None
                continue
            on, until = _date(ren.get("on")), _date(ren.get("until"))
            if on is None or until is None:
                out.append(f"FIELD {rtag}: `on` and `until` are ISO dates")
                current = None
                continue
            if not _shape_ok("prose", ren.get("why")):
                out.append(f"TERM {rtag}: a renewal says why the site is still soft")
            if current is not None and until <= current:
                out.append(f"TERM {rtag}: until {until} does not extend the expiry {current}")
            if declared is not None and on < declared:
                out.append(f"TERM {rtag}: made on {on}, before the site was declared")
            if (until - on).days > MAX_TERM_DAYS:
                out.append(
                    f"TERM {rtag}: reaches {(until - on).days} days past the day it was made; "
                    f"a term is at most {MAX_TERM_DAYS} days"
                )
            current = until
    lapse = expiry_of(decl)
    if lapse is not None and today > lapse:
        out.append(
            f"EXPIRED {tag}: lapsed on {lapse}. Make it a gate (remove the soft marker and "
            "this declaration), or renew it with a reason under `renewals`"
        )
    return out


def decl_key(decl: dict) -> tuple:
    return tuple(
        v if isinstance(v, (str, type(None))) else repr(v)
        for v in (decl.get("workflow"), decl.get("job"), decl.get("step"), decl.get("kind"))
    )


def check(texts: dict, doc, today: date):
    """(problems, scan, declarations) for the workflows' texts and the parsed declaration file."""
    scan = scan_tree(texts)
    problems = list(scan.problems)
    decls: list = []
    if not isinstance(doc, dict) or not isinstance(doc.get("sites"), list):
        problems.append(f"FIELD {DECLARATIONS}: an object with a `sites` list")
        return problems, scan, decls
    for key in doc:
        if key not in ("about", "sites"):
            problems.append(f"FIELD {DECLARATIONS}: top-level `{key}` is not a field this file knows")
    by_key: dict = {}
    for i, decl in enumerate(doc["sites"]):
        problems.extend(check_declaration(i, decl, today))
        if isinstance(decl, dict):
            decls.append(decl)
            by_key.setdefault(decl_key(decl), []).append(i)
    for key, idxs in by_key.items():
        if len(idxs) > 1:
            problems.append(f"DUPLICATE {key}: declared by entries {[i + 1 for i in idxs]}")
    loose = {k[:3]: k for k in by_key}
    for key, site in scan.sites.items():
        if key in by_key:
            continue
        if key[:3] in loose:
            problems.append(
                f"KIND {site.label()}: declared as {loose[key[:3]][3]}, but the site is {site.kind}"
            )
        else:
            problems.append(
                f"UNDECLARED {site.label()}: a soft site with no entry in {DECLARATIONS}; say why "
                "it is soft, when it becomes a gate and when the declaration expires"
            )
    site_loose = {k[:3] for k in scan.sites}
    for key in by_key:
        if key in scan.sites or key[:3] in site_loose:
            continue
        problems.append(
            f"ORPHAN {key}: declared, but no such soft site is in the workflows (promoted, "
            "renamed or removed); delete the declaration or correct it"
        )
    for decl in decls:
        site = scan.sites.get(decl_key(decl))
        obs = decl.get("observe_only")
        if site is None or not isinstance(obs, dict) or site.instances is None:
            continue
        for name in obs:
            if name not in site.instances:
                problems.append(
                    f"UNREADABLE {site.label()}: observe-only {name!r} is not one of the "
                    f"job's instances {site.instances}"
                )
    return problems, scan, decls


def oversize(sizes: dict) -> list:
    """The OVERSIZE problems of workflow files, given each file's size in bytes by its path."""
    problems = []
    for rel in sorted(sizes):
        size = sizes[rel]
        if size <= WORKFLOW_SIZE_CEILING:
            continue
        if size > WORKFLOW_SIZE_LIMIT:
            past = f"past GitHub's limit of {WORKFLOW_SIZE_LIMIT:,}, so no run of it starts"
        else:
            past = (
                f"{WORKFLOW_SIZE_LIMIT - size:,} bytes under GitHub's limit of "
                f"{WORKFLOW_SIZE_LIMIT:,}"
            )
        problems.append(
            f"OVERSIZE {rel}: {size:,} bytes, over the ceiling of {WORKFLOW_SIZE_CEILING:,} "
            f"({past}); move jobs to another workflow, a reusable workflow or a composite action"
        )
    return problems


def _workflow_files() -> list:
    wf_dir = ROOT / WORKFLOWS_DIR
    if not wf_dir.is_dir():
        return []
    return sorted(list(wf_dir.glob("*.yml")) + list(wf_dir.glob("*.yaml")))


def workflow_sizes() -> dict:
    return {f"{WORKFLOWS_DIR}/{p.name}": p.stat().st_size for p in _workflow_files()}


def _triggers(doc: dict) -> dict:
    """The events that start a workflow, each with its filters. PyYAML reads `on` as True."""
    on = doc.get("on", doc.get(True))
    if isinstance(on, str):
        return {on: None}
    if isinstance(on, list):
        return {str(event): None for event in on}
    if isinstance(on, dict):
        return {str(event): filters for event, filters in on.items()}
    return {}


def starts_on_push_to_main(doc) -> bool:
    """Whether a push to main starts the workflow: a `push` trigger whose filters let main's
    branch through (one of tags alone, or of branches that are not main, does not)."""
    if not isinstance(doc, dict):
        return False
    triggers = _triggers(doc)
    if "push" not in triggers:
        return False
    push = triggers["push"]
    if not isinstance(push, dict):
        return True
    branches = push.get("branches")
    if isinstance(branches, list):
        return any(branch in ("main", "*", "**") for branch in branches)
    ignored = push.get("branches-ignore")
    if isinstance(ignored, list):
        return "main" not in ignored
    return "tags" not in push


def on_push_run(job: dict) -> bool:
    """Whether a push runs the job: a job whose `if` names the night alone does not; one that
    names neither run, or both, is counted."""
    cond = str(job.get("if") or "")
    return not (NIGHTLY_RUN in cond and PUSH_RUN not in cond and PUSH_ONLY not in cond)


def _needs(job: dict) -> list:
    needs = job.get("needs")
    if isinstance(needs, str):
        return [needs]
    if isinstance(needs, list):
        return [str(n) for n in needs]
    return []


def _minutes(job: dict) -> int:
    value = job.get("timeout-minutes")
    if isinstance(value, int) and not isinstance(value, bool):
        return value
    return DEFAULT_JOB_MINUTES


def _earlier(needs: dict) -> dict:
    """Each job's jobs it waits for, directly or through others; ValueError naming the job a
    walk of `needs` met twice."""
    out: dict = {}

    def walk(job: str, path: set) -> set:
        if job in out:
            return out[job]
        if job in path:
            raise ValueError(job)
        path.add(job)
        got: set = set()
        for n in needs[job]:
            if n in needs:
                got.add(n)
                got |= walk(n, path)
        path.discard(job)
        out[job] = got
        return got

    for job in needs:
        walk(job, set())
    return out


def widest(rows: dict, earlier: dict) -> int:
    """The most runners the jobs (`rows[job]` runners each) can hold at once: the width of the
    order `earlier` puts on them, the runners less a largest matching of each runner to one
    that waits for it (Dilworth's theorem)."""
    nodes = [job for job in sorted(rows) for _ in range(rows[job])]
    later = [
        [v for v, w in enumerate(nodes) if nodes[u] in earlier[w]] for u in range(len(nodes))
    ]
    taken: dict = {}

    def augment(u: int, seen: set) -> bool:
        for v in later[u]:
            if v in seen:
                continue
            seen.add(v)
            if v not in taken or augment(taken[v], seen):
                taken[v] = u
                return True
        return False

    return len(nodes) - sum(1 for u in range(len(nodes)) if augment(u, set()))


def longest(jobs: dict, needs: dict, pushed: set) -> tuple:
    """(minutes, jobs) of the longest `needs` chain by `timeout-minutes`, of the jobs a push
    runs; a job it skips takes no time and still orders the jobs around it."""
    best: dict = {}

    def walk(job: str) -> tuple:
        if job in best:
            return best[job]
        before = (0, [])
        for n in sorted(set(needs[job])):
            if n in needs:
                got = walk(n)
                if got[0] > before[0]:
                    before = got
        own = [job] if job in pushed else []
        best[job] = (before[0] + (_minutes(jobs[job]) if own else 0), before[1] + own)
        return best[job]

    top = (0, [])
    for job in sorted(needs):
        got = walk(job)
        if got[0] > top[0]:
            top = got
    return top


def push_load(texts: dict) -> tuple:
    """(problems, runners, minutes): the PUSH_JOBS and PUSH_TIME problems of the workflows (texts
    by path) a push to main starts, the most runners they can hold at once and the longest
    chain of their jobs in minutes."""
    problems: list = []
    widths: list = []
    minutes = 0
    for rel in sorted(texts):
        try:
            doc = _yaml_load(texts[rel], rel)
        except Unreadable:
            continue
        if not starts_on_push_to_main(doc):
            continue
        raw = doc.get("jobs")
        jobs = {}
        if isinstance(raw, dict):
            jobs = {str(k): v for k, v in raw.items() if isinstance(v, dict)}
        triggers = _triggers(doc)
        pushed = {key for key, job in jobs.items() if on_push_run(job)}
        rows: dict = {}
        for key in sorted(pushed):
            combos = matrix_rows(jobs[key])
            if combos is None:
                problems.append(
                    f"PUSH_JOBS {rel} [{key}]: a matrix this reader cannot expand, so the runners "
                    "a push holds cannot be counted; write its rows out"
                )
                rows[key] = 1
            else:
                rows[key] = len(combos)
        needs = {key: _needs(job) for key, job in jobs.items()}
        try:
            earlier = _earlier(needs)
        except ValueError as exc:
            problems.append(
                f"PUSH_JOBS {rel}: job {exc} is on a cycle of `needs`, so no run of it starts"
            )
            continue
        widths.append((rel, widest(rows, earlier)))
        took, chain = longest(jobs, needs, pushed)
        minutes = max(minutes, took)
        if took > PUSH_MINUTES_CEILING:
            problems.append(
                f"PUSH_TIME {rel}: the longest chain of a push run's jobs by `timeout-minutes` is "
                f"{took} min ({' -> '.join(chain)}), over the ceiling of {PUSH_MINUTES_CEILING}; a "
                f"job that declares none counts GitHub's {DEFAULT_JOB_MINUTES}"
            )
    runners = sum(width for _, width in widths)
    if runners > PUSH_JOB_CEILING:
        each = ", ".join(f"{rel} {width}" for rel, width in widths)
        problems.append(
            f"PUSH_JOBS a push to main can hold {runners} runners at once ({each}), over the "
            f"ceiling of {PUSH_JOB_CEILING}; move the jobs whose lanes can wait to the night"
        )
    return problems, runners, minutes


def read_tree():
    texts = {}
    for p in _workflow_files():
        texts[f"{WORKFLOWS_DIR}/{p.name}"] = p.read_text(encoding="utf-8")
    path = ROOT / DECLARATIONS
    try:
        doc = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        doc = None
    except ValueError as exc:
        raise Unreadable(f"{DECLARATIONS} is not JSON: {exc}") from exc
    return texts, doc


def run_check(today: date) -> int:
    try:
        texts, doc = read_tree()
    except Unreadable as exc:
        print(f"soft-job gate FAIL: {exc}", file=sys.stderr)
        return EXIT_FAIL
    if doc is None:
        print(f"soft-job gate FAIL: {DECLARATIONS} is missing", file=sys.stderr)
        return EXIT_FAIL
    problems, scan, decls = check(texts, doc, today)
    problems += oversize(workflow_sizes())
    load, runners, minutes = push_load(texts)
    problems += load
    if problems:
        print(f"soft-job gate FAIL: {len(problems)} problem(s)", file=sys.stderr)
        for p in problems:
            print(f"    {p}", file=sys.stderr)
        return EXIT_FAIL
    lapses = [(expiry_of(d), d) for d in decls]
    for lapse, decl in lapses:
        if lapse is not None and (lapse - today).days <= SOON_DAYS:
            print(
                f"  soft-job gate: {decl.get('job')} / {decl.get('step')!r} lapses on {lapse}, "
                f"{(lapse - today).days} day(s) from now"
            )
    print(
        f"  soft-job gate: a push to main holds at most {runners} of {PUSH_JOB_CEILING} runner(s) "
        f"at once, its longest chain of jobs {minutes} of {PUSH_MINUTES_CEILING} min"
    )
    nearest = min((lapse for lapse, _ in lapses if lapse is not None), default=None)
    print(
        f"  soft-job gate: {len(scan.sites)} soft site(s) in {scan.workflows} workflow(s), each "
        f"declared; nearest expiry {nearest or 'none'}"
    )
    return EXIT_OK


# -- the hosted reading -----------------------------------------------------------


def normalize_log(raw: bytes) -> list:
    text = raw.decode("utf-8", errors="replace")
    return [LOG_STAMP.sub("", line.rstrip("\r")) for line in text.split("\n")]


def _groups(lines: list, anchor: str, start: int = 0) -> list:
    """Where the log opens `Run <anchor>`, from line `start` on."""
    rx = anchor_regex(anchor)
    return [
        i
        for i in range(start, len(lines))
        if lines[i].startswith(GROUP_RUN) and rx.fullmatch(lines[i][len(GROUP_RUN):].strip())
    ]


def step_section(lines: list, anchor: str):
    """The lines of the one step whose group opens with `Run <anchor>`, or None."""
    starts = _groups(lines, anchor)
    if len(starts) != 1:
        return None
    end = starts[0] + 1
    while end < len(lines) and not lines[end].startswith(GROUP_RUN) and lines[end] not in SECTION_ENDS:
        end += 1
    return lines[starts[0]:end]


def _ran(job: dict, name):
    """Whether the job's one step of that name ran; None when the jobs API does not say."""
    found = [s for s in job.get("steps") or [] if isinstance(s, dict) and s.get("name") == name]
    if len(found) != 1 or found[0].get("conclusion") is None:
        return None
    return found[0]["conclusion"] != "skipped"


def action_section(lines: list, site: Site, job: dict) -> tuple:
    """(section, None) of a step that calls an action, or (None, why it cannot be told).

    The action's own steps open groups of their own, so the section does not end at the
    next group: it ends where the job's next step that ran opens its. Which steps ran is
    the jobs API's answer. A step of an action can open the very group a step of the job
    opens, so a count of groups the steps that ran do not account for is no reading.
    """
    earlier = [_ran(job, name) for name in site.before]
    later = [(_ran(job, name), anchor) for name, anchor in site.after]
    if None in earlier or any(ran is None for ran, _ in later):
        return None, "the jobs API does not say which of the job's other steps ran"
    calls = _groups(lines, site.anchor)
    nth = sum(earlier)
    want = nth + 1 + sum(1 for ran, anchor in later if ran and anchor == site.anchor)
    if len(calls) != want:
        return None, f"{len(calls)} log group(s) `Run {site.anchor}` for the {want} call(s) that ran"
    begin = calls[nth]
    end = len(lines)
    following = [anchor for ran, anchor in later if ran]
    if following:
        nxt = following[0]
        if nxt is None:
            return None, "the job's next step that ran has no log anchor"
        opens = _groups(lines, nxt, begin + 1)
        if len(opens) != following.count(nxt):
            return None, (
                f"{len(opens)} log group(s) `Run {nxt}` after the step for the "
                f"{following.count(nxt)} step(s) that ran"
            )
        end = opens[0]
    for i in range(begin + 1, end):
        if lines[i] in SECTION_ENDS:
            end = i
            break
    return lines[begin:end], None


def _ran_a_step(job: dict) -> bool:
    for s in job.get("steps") or []:
        name = str(s.get("name") or "")
        if name in FRAME_STEPS or name.startswith("Post "):
            continue
        if s.get("conclusion") not in (None, "skipped"):
            return True
    return False


def read_site(site: Site, job, log) -> tuple:
    """(reading, detail) of one site in one job of one run; `log(job_id)` gives its lines."""
    if job is None:
        return NOT_RUN, "no such job in this run"
    if job.get("status") != "completed":
        return UNREAD, f"the job is {job.get('status')!r}"
    c = job.get("conclusion")
    if c == "skipped" or (c == "cancelled" and not hosted_cancelled_kind.job_started(job)):
        return NOT_RUN, f"job {c}"
    if site.step is None:
        if c in hosted_cancelled_kind.JOB_PASS:
            # A dispatch that did not select this row skips every step and still
            # concludes success; that row graded nothing.
            if job.get("steps") and not _ran_a_step(job):
                return NOT_RUN, "every step of the job was skipped"
            return GREEN, f"job {c}"
        if c in hosted_cancelled_kind.JOB_FAIL or c == "cancelled":
            return RED, f"job {c}"
        return UNREAD, f"job concluded {c!r}, which this reader does not know"
    steps = [s for s in job.get("steps") or [] if isinstance(s, dict) and s.get("name") == site.step]
    if len(steps) != 1:
        return UNREAD, f"the jobs API lists {len(steps)} step(s) named {site.step!r}"
    sc = steps[0].get("conclusion")
    if sc == "skipped":
        return NOT_RUN, "step skipped"
    if sc is None:
        return UNREAD, "the step has no conclusion"
    if sc in ("failure", "cancelled", "timed_out"):
        return RED, f"step {sc}"
    if site.anchor is None:
        return UNREAD, "the step has no log anchor"
    try:
        lines = log(job["id"])
    except Unreadable as exc:
        return UNREAD, str(exc)
    if site.calls_action:
        section, why = action_section(lines, site, job)
        if section is None:
            return UNREAD, why
    else:
        section = step_section(lines, site.anchor)
        if section is None:
            return UNREAD, f"no single log group `Run {site.anchor}`"
    marks = ("##[error]",) if site.kind == KIND_COE else ("##[error]", "##[warning]")
    hits = [line for line in section if line.startswith(marks)]
    if hits:
        return RED, hits[0][:160]
    return GREEN, f"step {sc}, and its log section carries no error"


def judge(readings: list, allowance: int, promote: int) -> tuple:
    """(state, detail, leading greens) of one instance; readings newest first, NOT_RUN left out."""
    g = 0
    while g < len(readings) and readings[g] == GREEN:
        g += 1
    i, r = g, 0
    while i < len(readings) and readings[i] == RED:
        r += 1
        i += 1
    unknown = i < len(readings) and readings[i] == UNREAD
    if g >= promote:
        return "OK", f"{g} consecutive green", g
    if r > allowance:
        more = "+" if unknown else ""
        if g == 0:
            return "FAIL", f"red on {r}{more} consecutive run(s); allows {allowance}", g
        return (
            "FAIL",
            f"recovering: {g} of {promote} green run(s) since {r}{more} consecutive red; "
            f"allows {allowance}",
            g,
        )
    if unknown:
        return "UNREAD", "an unread run hides whether the red streak is within the allowance", g
    if not readings:
        return "NOT-READ", "no run read this instance", g
    if r:
        return "OK", f"{r} consecutive red, within the allowance of {allowance}", g
    return "OK", f"{g} consecutive green", g


def promote_edit(site: Site) -> str:
    if site.kind == KIND_SWALLOW:
        return (
            f"drop the `|| echo \"::warning...\"` of the step's run line ({site.workflow}:"
            f"{site.line}) so the command's failure fails the step, and delete its declaration "
            f"in {DECLARATIONS}"
        )
    return (
        f"delete `continue-on-error: true` at {site.workflow}:{site.line}, say in the comment "
        f"above it that it is gated, and delete its declaration in {DECLARATIONS}"
    )


def hosted_report(entries, runs_by_wf, fetch_jobs, fetch_log) -> int:
    """Print the reading of every declared site and return the exit code.

    `entries` is [(Site, declaration)], `runs_by_wf` {workflow: [run, newest first]};
    `fetch_jobs(run_id)` gives the run's jobs and `fetch_log(job_id)` a job's log lines,
    and both raise Unreadable.
    """
    jobs_cache: dict = {}
    log_cache: dict = {}

    def jobs_of(run_id):
        if run_id not in jobs_cache:
            try:
                jobs_cache[run_id] = fetch_jobs(run_id)
            except Unreadable as exc:
                jobs_cache[run_id] = exc
        return jobs_cache[run_id]

    def log_of(job_id):
        if job_id not in log_cache:
            try:
                log_cache[job_id] = fetch_log(job_id)
            except Unreadable as exc:
                log_cache[job_id] = exc
        got = log_cache[job_id]
        if isinstance(got, Unreadable):
            raise got
        return got

    # A job-level site's job concludes success while a soft step of it fails, so
    # its greens say nothing about those steps; it is promoted after them.
    with_soft_steps = {(s.workflow, s.job) for s, _ in entries if s.step is not None}
    failed = unread = read_any = 0
    for site, decl in entries:
        runs = runs_by_wf.get(site.workflow) or []
        allowance = decl["allowed_consecutive_red"]
        promote = decl["promote_after_green"]
        observe = decl.get("observe_only") or {}
        print(f"soft-job {site.label()}: allows {allowance} red, a gate after {promote} green")
        states = []
        greens = []
        for inst in site.instances or []:
            readings = []
            for run in runs:
                jobs = jobs_of(run["id"])
                if isinstance(jobs, Unreadable):
                    readings.append(UNREAD)
                    continue
                match = [j for j in jobs if j.get("name") == inst]
                if len(match) > 1:
                    readings.append(UNREAD)
                    continue
                reading, _ = read_site(site, match[0] if match else None, log_of)
                if reading != NOT_RUN:
                    readings.append(reading)
            state, detail, g = judge(readings, allowance, promote)
            if inst in observe:
                state, detail = "OBSERVED", f"observe-only: {observe[inst]}"
            else:
                states.append(state)
                greens.append(g)
            if any(x in (GREEN, RED) for x in readings):
                read_any += 1
            print(f"    {inst}: {''.join(readings) or '(none)'}  {state}: {detail}")
        if "FAIL" in states:
            failed += 1
        elif "UNREAD" in states:
            unread += 1
        if observe:
            print(f"    promotion held: observe-only instance(s) {sorted(observe)}")
        elif site.step is None and (site.workflow, site.job) in with_soft_steps:
            print("    promotion held: the job still has soft steps; they are promoted first")
        elif greens and all(g >= promote for g in greens):
            print(
                f"    promote: {promote} consecutive green main run(s) on every instance; "
                f"{promote_edit(site)}"
            )
    fetch_failures = [rid for rid, got in jobs_cache.items() if isinstance(got, Unreadable)]
    for rid in fetch_failures:
        print(f"soft-job hosted: run {rid} NOT-MEASURED: {jobs_cache[rid]}", file=sys.stderr)
    if failed:
        print(f"soft-job hosted FAIL: {failed} soft site(s) broke their promise", file=sys.stderr)
        return EXIT_FAIL
    if unread or fetch_failures or not read_any:
        what = "nothing was read" if not read_any else f"{unread} site(s) could not be read"
        print(f"soft-job hosted NOT-MEASURED: {what}", file=sys.stderr)
        return EXIT_NOT_MEASURED
    print("soft-job hosted: every declared site within its promise")
    return EXIT_OK


def _gh(path: str) -> bytes:
    try:
        r = subprocess.run(["gh", "api", path], capture_output=True, timeout=GH_TIMEOUT_S)
    except FileNotFoundError as exc:
        raise Unreadable("gh is not on PATH") from exc
    except subprocess.TimeoutExpired as exc:
        raise Unreadable(f"gh api {path}: no answer in {GH_TIMEOUT_S}s") from exc
    if r.returncode != 0:
        err = r.stderr.decode("utf-8", errors="replace").strip()[:200]
        raise Unreadable(f"gh api {path}: {err or 'failed'}")
    return r.stdout


def _gh_json(path: str):
    try:
        return json.loads(_gh(path).decode("utf-8"))
    except ValueError as exc:
        raise Unreadable(f"gh api {path}: not JSON ({exc})") from exc


def origin_repo() -> tuple:
    try:
        r = subprocess.run(
            ["git", "-C", str(ROOT), "remote", "get-url", "origin"], capture_output=True
        )
    except FileNotFoundError as exc:
        raise Unreadable("git is not on PATH") from exc
    if r.returncode != 0:
        raise Unreadable("`git remote get-url origin` failed")
    url = r.stdout.decode("utf-8", errors="replace").strip()
    m = REMOTE.search(url)
    if not m:
        raise Unreadable(f"origin {url!r} names no GitHub repository")
    return m.group(1), m.group(2)


#: The events of a main run: a push judges the lanes a push runs, a schedule the lanes judged
#: once a night. The API filters one event a request, so each is read and the two are merged.
MAIN_EVENTS = ("push", "schedule")


def main_events(doc) -> tuple:
    """The events whose runs on main are the workflow's main runs: its push and scheduled runs,
    and its dispatched ones when a dispatch starts it. The nights are dispatched once main moved
    (night-dispatch.yml, docs/design/hosted-verdict-flow.md 2.4). A dispatch whose inputs narrow
    its run (ci.yml's night, platform.yml's `host`) starts fewer jobs, and a job a run did not
    start reads as not run (`read_site`), which no judgement counts."""
    triggers = _triggers(doc) if isinstance(doc, dict) else {}
    if "workflow_dispatch" not in triggers:
        return MAIN_EVENTS
    return (*MAIN_EVENTS, "workflow_dispatch")


#: The name a run of a release candidate carries after its workflow's own (`<title> @ <sha>`,
#: scripts/lib/night_dispatch.py): it is dispatched on main, and judges another commit than main's.
CANDIDATE_RUN = re.compile(r" @ [0-9a-f]{40}$")


def newest_first(by_event) -> list:
    """The runs of every event in one list, newest first, each run once, with no run of a
    release candidate: such a run says nothing of main's own soft jobs."""
    seen: dict = {}
    for runs in by_event:
        for run in runs:
            if CANDIDATE_RUN.search(str(run.get("display_title") or "")):
                continue
            seen.setdefault(run.get("id"), run)
    return sorted(seen.values(), key=lambda r: str(r.get("created_at") or ""), reverse=True)


class Api:
    def __init__(self, owner: str, repo: str):
        self.base = f"repos/{owner}/{repo}/actions"

    def run(self, run_id: str) -> dict:
        doc = _gh_json(f"{self.base}/runs/{run_id}")
        if not isinstance(doc, dict) or "id" not in doc:
            raise Unreadable(f"run {run_id}: the answer carries no run")
        return doc

    def main_runs(self, workflow: str, n: int, events: tuple = MAIN_EVENTS) -> list:
        name = workflow.rsplit("/", 1)[-1]
        by_event = []
        for event in events:
            doc = _gh_json(
                f"{self.base}/workflows/{name}/runs?branch=main&event={event}"
                f"&status=completed&per_page={n}"
            )
            if not isinstance(doc, dict) or not isinstance(doc.get("workflow_runs"), list):
                raise Unreadable(f"{workflow}: the {event} answer carries no `workflow_runs` list")
            by_event.append(doc["workflow_runs"])
        return newest_first(by_event)

    def jobs(self, run_id) -> list:
        out: list = []
        page = 1
        while True:
            doc = _gh_json(f"{self.base}/runs/{run_id}/jobs?per_page=100&page={page}")
            if not isinstance(doc, dict) or not isinstance(doc.get("jobs"), list):
                raise Unreadable(f"run {run_id}: the jobs answer has no `jobs` list")
            out.extend(doc["jobs"])
            total = doc.get("total_count")
            if not isinstance(total, int):
                raise Unreadable(f"run {run_id}: the jobs answer has no `total_count`")
            if len(out) >= total or not doc["jobs"]:
                break
            page += 1
        if len(out) < total:
            raise Unreadable(f"run {run_id}: read {len(out)} of {total} job(s)")
        return out

    def log(self, job_id) -> list:
        import commit_verdict

        try:
            log = commit_verdict.gh_fetch(f"{self.base}/jobs/{job_id}/logs")
        except commit_verdict.Unreadable as exc:
            raise Unreadable(str(exc)) from exc
        return normalize_log(log)


def run_hosted(argv: list) -> int:
    try:
        texts, doc = read_tree()
    except Unreadable as exc:
        print(f"soft-job hosted: {exc}", file=sys.stderr)
        return EXIT_FAIL
    problems, scan, decls = check(texts, doc, date.today())
    if doc is None or any(p.startswith(("FIELD", "EMPTY", "READERS")) for p in problems):
        print("soft-job hosted: the declarations or the workflows do not read; run --check", file=sys.stderr)
        return EXIT_FAIL
    entries = [(scan.sites[decl_key(d)], d) for d in decls if decl_key(d) in scan.sites]
    window = max(
        [5] + [d["allowed_consecutive_red"] + 1 + d["promote_after_green"] for _, d in entries]
    )
    try:
        api = Api(*origin_repo())
        runs_by_wf: dict = {}
        if argv[0] == "--hosted":
            for rid in argv[1:]:
                run = api.run(rid)
                wf = str(run.get("path") or "").split("@", 1)[0]
                if run.get("head_branch") != "main" or run.get("event") not in MAIN_EVENTS:
                    print(
                        f"soft-job hosted: run {rid} is a {run.get('event')} run on "
                        f"{run.get('head_branch')}; read as given"
                    )
                runs_by_wf.setdefault(wf, []).append(run)
            for runs in runs_by_wf.values():
                runs.sort(key=lambda r: str(r.get("created_at") or ""), reverse=True)
        else:
            n = int(argv[1]) if len(argv) == 2 else window
            for wf in sorted({s.workflow for s, _ in entries}):
                events = main_events(_yaml_load(texts.get(wf) or "", wf))
                runs_by_wf[wf] = api.main_runs(wf, n, events)
                print(f"soft-job hosted: {wf}: {len(runs_by_wf[wf])} completed main run(s) of {', '.join(events)}")
    except Unreadable as exc:
        print(f"soft-job hosted NOT-MEASURED: {exc}", file=sys.stderr)
        return EXIT_NOT_MEASURED
    return hosted_report(entries, runs_by_wf, api.jobs, api.log)


# -- selftest ---------------------------------------------------------------------

FX = ".github/workflows/fx.yml"
FIXTURE_WF = """\
name: Fixture
on:
  push:
    branches: [main]
jobs:
  plain:
    name: plain (${{ matrix.os }})
    runs-on: ${{ matrix.os }}
    continue-on-error: true
    strategy:
      matrix:
        include:
          - os: ubuntu-22.04
          - os: windows-latest
    steps:
      - name: build
        run: cargo build
      - name: observed probe
        continue-on-error: true
        run: |
          # what the probe asks
          bash probe.sh
      - name: settled
        continue-on-error: false
        run: bash settled.sh
  packed:
    runs-on: ubuntu-22.04
    strategy:
      matrix:
        arch: [x64, x86]
    steps:
      - name: dry run
        run: cargo publish --dry-run || echo "::warning::dry run failed"
"""

ACTION = "./.github/actions/programs"
FIXTURE_CALLS = f"""\
name: Calls
on:
  push:
    branches: [main]
jobs:
  called:
    runs-on: windows-latest
    steps:
      - name: build
        run: cargo build
      - name: first arm
        continue-on-error: true
        uses: {ACTION}
        with:
          arm: first
      - name: second arm
        continue-on-error: true
        uses: {ACTION}
        with:
          arm: second
      - name: sizes
        run: bash sizes.sh
"""


def _fixture_decls() -> dict:
    def d(job, step, kind, **extra):
        base = {
            "workflow": FX,
            "job": job,
            "step": step,
            "kind": kind,
            "why_soft": "a fixture site, soft while it is brought up",
            "gate_when": "two consecutive green main runs on every row",
            "promote_after_green": 2,
            "allowed_consecutive_red": 1,
            "declared": "2026-11-21",
            "expires": "2026-12-21",
        }
        base.update(extra)
        return base

    return {
        "about": "fixture",
        "sites": [
            d("plain", None, KIND_COE),
            d(
                "plain",
                "observed probe",
                KIND_COE,
                observe_only={"plain (windows-latest)": "a fixture row observed only, for the arm"},
            ),
            d("packed", "dry run", KIND_SWALLOW),
        ],
    }


def _selftest_static(say) -> None:
    today = date(2026, 11, 21)

    def run(doc, wf=FIXTURE_WF, when=today, texts=None):
        return check({FX: wf} if texts is None else texts, doc, when)[0]

    def has(problems, word):
        return any(p.startswith(word) for p in problems)

    got = run(_fixture_decls())
    say("control: a declared tree is clean", not got, got)
    scan = scan_tree({FX: FIXTURE_WF})
    site = scan.sites.get((FX, "plain", None, KIND_COE))
    say("a job-level site carries its line", site is not None and site.line == 9, site)
    say(
        "a matrix of include rows renders the job's names",
        site is not None and site.instances == ["plain (ubuntu-22.04)", "plain (windows-latest)"],
        site,
    )
    packed = scan.sites.get((FX, "packed", "dry run", KIND_SWALLOW))
    say(
        "an axis matrix and no name render as key (value)",
        packed is not None and packed.instances == ["packed (x64)", "packed (x86)"],
        packed,
    )
    probe = scan.sites.get((FX, "plain", "observed probe", KIND_COE))
    say(
        "a step's anchor is its script's first line",
        probe is not None and probe.anchor == "# what the probe asks",
        probe,
    )
    say("continue-on-error: false is no site", len(scan.sites) == 3, list(scan.sites))

    doc = _fixture_decls()
    doc["sites"].pop(2)
    say("UNDECLARED: a soft site with no entry", has(run(doc), "UNDECLARED"), run(doc))

    doc = _fixture_decls()
    doc["sites"].append(dict(doc["sites"][0], job="settled-job"))
    say("ORPHAN: an entry with no site", has(run(doc), "ORPHAN"), run(doc))

    doc = _fixture_decls()
    doc["sites"].append(dict(doc["sites"][0]))
    say("DUPLICATE: two entries of one site", has(run(doc), "DUPLICATE"), run(doc))

    doc = _fixture_decls()
    del doc["sites"][0]["gate_when"]
    say("FIELD: a missing field", has(run(doc), "FIELD"), run(doc))
    doc = _fixture_decls()
    doc["sites"][0]["allowed_consecutive_red"] = True
    say("FIELD: a bool is not a count", has(run(doc), "FIELD"), run(doc))
    doc = _fixture_decls()
    doc["sites"][0]["expire"] = "2026-12-01"
    say("FIELD: a field this file does not know", has(run(doc), "FIELD"), run(doc))
    doc = _fixture_decls()
    doc["sites"][0]["why_soft"] = "soft"
    say("FIELD: prose too short to be a reason", has(run(doc), "FIELD"), run(doc))

    doc = _fixture_decls()
    doc["sites"][2]["kind"] = KIND_COE
    say("KIND: the swallow declared as continue-on-error", has(run(doc), "KIND"), run(doc))

    after = date(2026, 12, 22)
    got = run(_fixture_decls(), when=after)
    say("EXPIRED: past the expiry", has(got, "EXPIRED"), got)
    doc = _fixture_decls()
    for decl in doc["sites"]:
        decl["renewals"] = [
            {"on": "2026-12-20", "until": "2027-01-20", "why": "the fix is under review, two runs pending"}
        ]
    got = run(doc, when=after)
    say("a renewal with a reason extends the term", not got, got)
    doc["sites"][0]["renewals"][0]["why"] = ""
    got = run(doc, when=after)
    say("TERM: a renewal with no reason", has(got, "TERM"), got)
    doc = _fixture_decls()
    doc["sites"][0]["renewals"] = [
        {"on": "2026-12-20", "until": "2026-12-01", "why": "a renewal that shortens the term"}
    ]
    say("TERM: a renewal that does not extend", has(run(doc), "TERM"), run(doc))
    doc = _fixture_decls()
    doc["sites"][0]["expires"] = "2027-03-01"
    say("TERM: a term past the maximum", has(run(doc), "TERM"), run(doc))

    nameless = FIXTURE_WF.replace(
        "      - name: observed probe\n        continue-on-error: true\n",
        "      - continue-on-error: true\n",
    )
    got = run(_fixture_decls(), nameless)
    say("NAMELESS: a soft step with no name", has(got, "NAMELESS") and not has(got, "READERS"), got)

    shared = FIXTURE_WF.replace(
        "      - name: settled\n        continue-on-error: false\n        run: bash settled.sh\n",
        "      - name: settled\n        run: |\n          # what the probe asks\n          true\n",
    )
    got = run(_fixture_decls(), shared)
    say("UNREADABLE: two steps of a job share a log anchor", has(got, "UNREADABLE"), got)
    calls = scan_tree({FX: FIXTURE_CALLS})
    first = calls.sites.get((FX, "called", "first arm", KIND_COE))
    second = calls.sites.get((FX, "called", "second arm", KIND_COE))
    sizes = ("sizes", "bash sizes.sh")
    say(
        "one action called twice is two sites, each bounded by the steps around it",
        not calls.problems
        and first is not None
        and second is not None
        and (first.calls_action, first.before, first.after) == (True, [], [("second arm", ACTION), sizes])
        and (second.calls_action, second.before, second.after) == (True, ["first arm"], [sizes]),
        (calls.problems, first, second),
    )
    got = scan_tree(
        {FX: FIXTURE_CALLS.replace("      - name: sizes\n        run:", "      - run:")}
    ).problems
    say("UNREADABLE: an unnamed step after a step that calls an action", has(got, "UNREADABLE"), got)
    doc = _fixture_decls()
    doc["sites"][1]["observe_only"] = {"plain (macos-latest)": "a row the job does not have, for the arm"}
    say("UNREADABLE: an observe-only key that is no instance", has(run(doc), "UNREADABLE"), run(doc))

    hidden = FIXTURE_WF.replace(
        "          bash probe.sh\n",
        "          bash probe.sh\n          cat <<EOF\n          continue-on-error: true\n          EOF\n",
    )
    got = run(_fixture_decls(), hidden)
    say("READERS: a soft line the parse does not see", has(got, "READERS"), got)

    expr = FIXTURE_WF.replace(
        "        continue-on-error: false\n",
        "        continue-on-error: ${{ matrix.os == 'x' }}\n",
    )
    got = run(_fixture_decls(), expr)
    say("an expression value is a site", has(got, "UNDECLARED") and not has(got, "READERS"), got)

    got = run(_fixture_decls(), texts={})
    say("EMPTY: no workflow read", has(got, "EMPTY"), got)

    ci = f"{WORKFLOWS_DIR}/ci.yml"
    got = oversize({ci: 431_179, f"{WORKFLOWS_DIR}/nightly.yml": 93_582})
    say("control: workflow files under the size ceiling", not got, got)
    got = oversize({ci: WORKFLOW_SIZE_CEILING})
    say("control: a workflow file at the size ceiling exactly", not got, got)
    got = oversize({ci: WORKFLOW_SIZE_CEILING + 1, FX: 10_000})
    say(
        "OVERSIZE: a workflow file one byte over the ceiling, and only it",
        len(got) == 1 and got[0].startswith(f"OVERSIZE {ci}: 480,001 bytes")
        and "31,999 bytes under GitHub's limit" in got[0],
        got,
    )
    got = oversize({ci: 517_361})
    say(
        "OVERSIZE: a workflow file past GitHub's limit says no run starts",
        len(got) == 1 and "517,361 bytes" in got[0] and "no run of it starts" in got[0],
        got,
    )
    got = oversize({f"{WORKFLOWS_DIR}/b.yaml": 500_000, f"{WORKFLOWS_DIR}/a.yml": 490_000})
    say(
        "OVERSIZE: each workflow file over the ceiling is named, in path order",
        [p.split(":")[0] for p in got]
        == [f"OVERSIZE {WORKFLOWS_DIR}/a.yml", f"OVERSIZE {WORKFLOWS_DIR}/b.yaml"],
        got,
    )

    px = f"{WORKFLOWS_DIR}/push.yml"
    base = [
        _push_job("a", 20, matrix="[0, 1]"),
        _push_job("b", 30),
        _push_job("c", 30),
        _push_job("d", 30),
        _push_job("g", 30),
        _push_job("e", 5, needs="a", cond="${{ !cancelled() }}"),
        _push_job("f", 10, needs="[a, b, c, d, e, g]", cond="always()"),
    ]
    got = push_load({px: _push_wf(base)})
    say("control: a push of six runners at once and a 40-minute chain", got == ([], 6, 40), got)
    got = push_load({px: _push_wf(base + [_push_job("h", 30)])})
    say(
        "PUSH_JOBS: a seventh job a push starts beside the others",
        len(got[0]) == 1 and got[0][0].startswith("PUSH_JOBS a push to main can hold 7 runners")
        and f"({px} 7)" in got[0][0],
        got,
    )
    got = push_load({px: _push_wf(base + [_push_job("h", 30, needs="b")])})
    say(
        "control: a job that waits for another holds no runner beside it, at 60 minutes exactly",
        got == ([], 6, 60),
        got,
    )
    import lanes_gate  # the words of a run a job's `if` holds are lanes_gate's (CADENCE)

    say("the words of each run are lanes_gate's",
        (PUSH_RUN, PUSH_ONLY, NIGHTLY_RUN) == (lanes_gate.PUSH_RUN, lanes_gate.PUSH_ONLY, lanes_gate.NIGHTLY_RUN))
    nightly_too = ("  push:\n    branches: [main]\n  workflow_dispatch:\n    inputs:\n      night:\n"
                   "        type: boolean\n")
    got = push_load({px: _push_wf(base + [_push_job("h", 30, cond=NIGHTLY_RUN)], on=nightly_too)})
    say("control: a job of the night alone is not counted", got == ([], 6, 40), got)
    got = push_load({px: _push_wf(base + [_push_job("h", 30)], on=nightly_too)})
    say(
        "PUSH_JOBS: a job that names neither run is counted",
        len(got[0]) == 1 and got[0][0].startswith("PUSH_JOBS a push to main can hold 7"),
        got,
    )
    others = {
        f"{WORKFLOWS_DIR}/night.yml": _push_wf(
            [_push_job("n1", 30), _push_job("n2", 30)], on="  schedule:\n    - cron: \"13 0 * * *\"\n"
        ),
        f"{WORKFLOWS_DIR}/tags.yml": _push_wf([_push_job("t1", 30)], on="  push:\n    tags: ['v*']\n"),
        f"{WORKFLOWS_DIR}/side.yml": _push_wf([_push_job("s1", 30)], on="  push:\n    branches: [next]\n"),
    }
    got = push_load({px: _push_wf(base), **others})
    say("control: workflows a push to main does not start are not counted", got == ([], 6, 40), got)
    py2 = f"{WORKFLOWS_DIR}/push2.yml"
    got = push_load({px: _push_wf(base), py2: _push_wf([_push_job("p", 5)])})
    say(
        "PUSH_JOBS: the workflows a push starts are summed",
        len(got[0]) == 1 and f"can hold 7 runners at once ({px} 6, {py2} 1)" in got[0][0],
        got,
    )
    slow = [j.replace("timeout-minutes: 5\n", "timeout-minutes: 45\n") for j in base]
    got = push_load({px: _push_wf(slow)})
    say(
        "PUSH_TIME: a chain past 60 minutes is named job by job",
        len(got[0]) == 1 and got[0][0].startswith(f"PUSH_TIME {px}: ")
        and "is 75 min (a -> e -> f)" in got[0][0],
        got,
    )
    bare = [_push_job("b")] + [j for j in base if not j.startswith("  b:")]
    got = push_load({px: _push_wf(bare)})
    say(
        "PUSH_TIME: a job with no timeout counts GitHub's 360 minutes",
        len(got[0]) == 1 and "is 370 min (b -> f)" in got[0][0] and "GitHub's 360" in got[0][0],
        got,
    )
    loose = [_push_job("a", 20, matrix="${{ fromJSON('[0, 1]') }}")] + base[1:]
    got = push_load({px: _push_wf(loose)})
    say(
        "PUSH_JOBS: a matrix this reader cannot expand is named",
        len(got[0]) == 1 and got[0][0].startswith(f"PUSH_JOBS {px} [a]: a matrix"),
        got,
    )
    got = push_load({px: _push_wf([_push_job("x", 5, needs="y"), _push_job("y", 5, needs="x")])})
    say(
        "PUSH_JOBS: a cycle of needs is named",
        len(got[0]) == 1 and got[0][0].startswith(f"PUSH_JOBS {px}: job ")
        and "is on a cycle of `needs`" in got[0][0],
        got,
    )


def _push_wf(jobs: list, on: str = "  push:\n    branches: [main]\n") -> str:
    """A workflow of the jobs' texts, started by `on`."""
    return "name: Push\non:\n" + on + "jobs:\n" + "".join(jobs)


def _push_job(key: str, minutes=None, needs=None, cond=None, matrix=None) -> str:
    """One job's text; `needs` and `matrix` are YAML as written."""
    lines = [f"  {key}:\n", "    runs-on: ubuntu-22.04\n"]
    if minutes is not None:
        lines.append(f"    timeout-minutes: {minutes}\n")
    if needs is not None:
        lines.append(f"    needs: {needs}\n")
    if cond is not None:
        lines.append(f"    if: {cond}\n")
    if matrix is not None:
        lines.append(f"    strategy:\n      matrix:\n        shard: {matrix}\n")
    return "".join(lines)


def _api_job(jid, name, conclusion, steps=(), started=True):
    return {
        "id": jid,
        "name": name,
        "status": "completed",
        "conclusion": conclusion,
        "runner_name": "GitHub Actions 1" if started else None,
        "steps": [{"name": n, "status": "completed", "conclusion": c} for n, c in steps],
        "started_at": "2026-11-21T00:00:00Z",
        "completed_at": "2026-11-21T00:10:00Z",
    }


def _log(*body: str) -> list:
    raw = "".join(f"2026-11-21T05:20:{n:02d}.0000000Z {line}\r\n" for n, line in enumerate(body))
    return normalize_log(("\ufeff" + raw).encode("utf-8"))


def _selftest_hosted(say) -> None:
    import io
    from contextlib import redirect_stderr, redirect_stdout

    scan = scan_tree({FX: FIXTURE_WF})
    job_site = scan.sites[(FX, "plain", None, KIND_COE)]
    step_site = scan.sites[(FX, "plain", "observed probe", KIND_COE)]
    swallow = scan.sites[(FX, "packed", "dry run", KIND_SWALLOW)]

    def no_log(_):
        raise Unreadable("no log in this arm")

    pushes = [{"id": 3, "created_at": "2026-12-07T09:00:00Z"}, {"id": 1, "created_at": "2026-12-06T09:00:00Z"}]
    nights = [{"id": 2, "created_at": "2026-12-07T02:43:00Z"}, {"id": 3, "created_at": "2026-12-07T09:00:00Z"}]
    say(
        "main runs: the push and the scheduled runs are one list, newest first, each run once",
        [r["id"] for r in newest_first([pushes, nights])] == [3, 2, 1],
    )
    say("main runs: a workflow with no scheduled run reads its push runs", newest_first([pushes, []]) == pushes)
    # Red if a release candidate's run, dispatched on main to judge another commit, is read as one
    # of main's runs, or a run merely named with an @ is dropped.
    candidate = {"id": 4, "created_at": "2026-12-07T10:00:00Z", "display_title": "CI night @ " + "a" * 40}
    named = {"id": 5, "created_at": "2026-12-07T11:00:00Z", "display_title": "CI @ main"}
    say("main runs: a release candidate's run is not one of main's",
        [r["id"] for r in newest_first([pushes, nights + [candidate, named]])] == [5, 3, 2, 1])
    # Red if a dispatch that narrows its run is read as a main run, or a whole one is not.
    say("main events: a dispatch with no input is a main run",
        main_events({"on": {"workflow_dispatch": None}}) == (*MAIN_EVENTS, "workflow_dispatch"))
    say("main events: a dispatch with inputs is read too, the jobs it did not start as not run",
        main_events({"on": {"schedule": [], "workflow_dispatch": {"inputs": {"only": {}}}}})
        == (*MAIN_EVENTS, "workflow_dispatch"))
    say("main events: a workflow with no dispatch reads its push and scheduled runs",
        main_events({"on": {"push": None}}) == MAIN_EVENTS)

    def reading(site, job, log=no_log):
        return read_site(site, job, log)[0]

    say("job-level: failure is red", reading(job_site, _api_job(1, "x", "failure")) == RED)
    say("job-level: success is green", reading(job_site, _api_job(1, "x", "success")) == GREEN)
    say("job-level: skipped did not run", reading(job_site, _api_job(1, "x", "skipped")) == NOT_RUN)
    say(
        "job-level: cancelled before it started did not run",
        reading(job_site, _api_job(1, "x", "cancelled", started=False)) == NOT_RUN,
    )
    say(
        "job-level: a row whose every step was skipped did not run",
        reading(job_site, _api_job(1, "x", "success", [("Set up job", "success"), ("build", "skipped")]))
        == NOT_RUN,
    )
    say("job-level: an unknown conclusion is unread", reading(job_site, _api_job(1, "x", "stale")) == UNREAD)

    masked = _log(
        "##[group]Run cargo build",
        "ok",
        "##[endgroup]",
        "##[group]Run # what the probe asks",
        "probe: FAIL",
        "##[error]Process completed with exit code 1.",
        "Post job cleanup.",
        "##[warning]Node.js 20 is deprecated.",
    )
    job = _api_job(2, "plain (ubuntu-22.04)", "success", [("build", "success"), ("observed probe", "success")])
    got = read_site(step_site, job, lambda _: masked)
    say("step-level: a step the API calls success is red by its log", got[0] == RED, got)
    clean = _log(
        "##[group]Run # what the probe asks", "probe: PASS", "Post job cleanup.", "##[error]a post step"
    )
    got = read_site(step_site, job, lambda _: clean)
    say("step-level: the section ends before the post steps", got[0] == GREEN, got)
    got = read_site(step_site, job, lambda _: _log("##[group]Run something else"))
    say("step-level: a missing anchor is unread, never green", got[0] == UNREAD, got)
    say("step-level: a log that cannot be fetched is unread", reading(step_site, job) == UNREAD)
    skipped = _api_job(2, "plain (ubuntu-22.04)", "success", [("observed probe", "skipped")])
    say("step-level: a skipped step did not run", reading(step_site, skipped) == NOT_RUN)
    pjob = _api_job(3, "packed (x64)", "success", [("dry run", "success")])
    warned = _log(
        '##[group]Run cargo publish --dry-run || echo "::warning::dry run failed"',
        "##[warning]dry run failed",
    )
    got = read_site(swallow, pjob, lambda _: warned)
    say("swallow: a warning in its section is red", got[0] == RED, got)

    calls = scan_tree({FX: FIXTURE_CALLS})
    first = calls.sites[(FX, "called", "first arm", KIND_COE)]
    second = calls.sites[(FX, "called", "second arm", KIND_COE)]

    def called(first_arm="success", sizes="success"):
        steps = [("build", "success"), ("first arm", first_arm), ("second arm", "success"), ("sizes", sizes)]
        return _api_job(4, "called", "success", steps)

    inner = ("##[group]Run bash toolchain.sh", "ok", "##[endgroup]", "##[group]Run python programs.py")
    exit_1 = "##[error]Process completed with exit code 1."
    both = _log(
        "##[group]Run cargo build",
        f"##[group]Run {ACTION}",
        *inner,
        exit_1,
        f"##[group]Run {ACTION}",
        *inner,
        "every line PASS",
        "##[group]Run bash sizes.sh",
        exit_1,
        "Post job cleanup.",
    )
    got = read_site(first, called(), lambda _: both)
    say("action step: a red behind the groups the action's own steps open is the step's", got[0] == RED, got)
    got = read_site(second, called(), lambda _: both)
    say("action step: the second call reads neither the first's red nor the next step's", got[0] == GREEN, got)
    one = _log(f"##[group]Run {ACTION}", *inner, exit_1, "Post job cleanup.")
    got = read_site(second, called(first_arm="skipped", sizes="skipped"), lambda _: one)
    say("action step: with the first call skipped the one group is the second's", got[0] == RED, got)
    got = read_site(first, called(sizes="skipped"), lambda _: one)
    say("action step: fewer groups than the calls that ran is unread, never green", got[0] == UNREAD, got)
    alone = _api_job(4, "called", "success", [("second arm", "success")])
    got = read_site(second, alone, lambda _: one)
    say("action step: a job whose other steps the API does not list is unread", got[0] == UNREAD, got)
    nested = _log(
        f"##[group]Run {ACTION}", "##[group]Run bash sizes.sh", exit_1, "##[group]Run bash sizes.sh", "ok"
    )
    got = read_site(second, called(first_arm="skipped"), lambda _: nested)
    say("action step: an action's step that opens the next step's group is unread", got[0] == UNREAD, got)

    for readings, allowance, want in (
        ([RED, GREEN], 1, "OK"),
        ([RED, RED, GREEN], 1, "FAIL"),
        ([GREEN, RED, RED], 0, "FAIL"),
        ([GREEN, GREEN, RED, RED], 0, "OK"),
        ([RED, UNREAD, RED], 2, "UNREAD"),
        ([RED, RED, UNREAD], 1, "FAIL"),
        ([], 1, "NOT-READ"),
    ):
        got = judge(readings, allowance, 2)
        say(f"judge {''.join(readings) or '(none)'} allowing {allowance}: {want}", got[0] == want, got)

    entries = [
        (job_site, {"allowed_consecutive_red": 0, "promote_after_green": 2}),
        (
            step_site,
            {
                "allowed_consecutive_red": 0,
                "promote_after_green": 2,
                "observe_only": {"plain (windows-latest)": "observed only in this arm"},
            },
        ),
    ]
    runs = {FX: [{"id": 11}, {"id": 10}]}

    def jobs(prefix, windows):
        return [
            _api_job(prefix, "plain (ubuntu-22.04)", "success", [("observed probe", "success")]),
            _api_job(prefix + 1, "plain (windows-latest)", windows, [("observed probe", "success")]),
        ]

    logs = {
        jid: _log("##[group]Run # what the probe asks", "PASS" if jid % 2 == 0 else "##[error]exit 1")
        for jid in (100, 101, 200, 201)
    }

    def report(jobs_by_run, ents=entries):
        out = io.StringIO()

        def fetch_jobs(rid):
            got = jobs_by_run[rid]
            if isinstance(got, Unreadable):
                raise got
            return got

        def fetch_log(jid):
            if jid not in logs:
                raise Unreadable(f"job {jid}: no log")
            return logs[jid]

        with redirect_stdout(out), redirect_stderr(out):
            rc = hosted_report(ents, runs, fetch_jobs, fetch_log)
        return rc, out.getvalue()

    green = {11: jobs(100, "success"), 10: jobs(100, "success")}
    rc, text = report(green, entries[:1])
    say("hosted: two green runs promote a site", rc == EXIT_OK and "promote:" in text, text)
    rc, text = report(green)
    say(
        "hosted: an observe-only row is shown, never fails, and holds the promotion",
        rc == EXIT_OK and "OBSERVED" in text and "observe-only instance" in text,
        text,
    )
    say(
        "hosted: a job with a soft step holds the job's own promotion",
        "still has soft steps" in text and "promote:" not in text,
        text,
    )
    rc, text = report({11: jobs(200, "failure"), 10: jobs(100, "success")})
    say("hosted: a red past the allowance fails", rc == EXIT_FAIL and "FAIL" in text, text)
    down = Unreadable("network down")
    rc, text = report({11: down, 10: down})
    say("hosted: an unreadable run is NOT-MEASURED, never a pass", rc == EXIT_NOT_MEASURED, text)
    rc, text = report({11: [], 10: []})
    say("hosted: a reading of nothing is NOT-MEASURED", rc == EXIT_NOT_MEASURED, text)


def selftest() -> int:
    results: list = []

    def say(name: str, ok: bool, detail=None) -> None:
        results.append(bool(ok))
        print(f"  {'ok ' if ok else 'BAD'}  {name}")
        if not ok and detail is not None:
            print(f"        read: {detail}")

    try:
        _selftest_static(say)
        _selftest_hosted(say)
    except (Unreadable, KeyError) as exc:
        print(f"soft-job gate selftest FAIL: an arm could not run ({exc!r})")
        return EXIT_FAIL
    bad = results.count(False)
    print(f"soft-job gate selftest: {len(results) - bad}/{len(results)} arm(s) behaved as claimed")
    return EXIT_FAIL if bad or not results else EXIT_OK


def main(argv: list) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv[:1] == ["--check"]:
        if argv == ["--check"]:
            return run_check(date.today())
        if len(argv) == 3 and argv[1] == "--today" and _date(argv[2]):
            return run_check(_date(argv[2]))
    elif argv[:1] == ["--hosted"] and len(argv) >= 2 and all(a.isdigit() for a in argv[1:]):
        return run_hosted(argv)
    elif argv[:1] == ["--hosted-last"] and (
        len(argv) == 1 or (len(argv) == 2 and argv[1].isdigit() and int(argv[1]) > 0)
    ):
        return run_hosted(argv)
    print(
        "usage: soft_job_gate.py --check [--today YYYY-MM-DD] | --selftest "
        "| --hosted <run-id>... | --hosted-last [N]",
        file=sys.stderr,
    )
    return EXIT_USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
