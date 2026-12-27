#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3353 (no register item) -- the author receipt store, and the plan it answers.

The citation is the round that first kept verification receipts (the table of
which lanes a change needs and `scripts/verify-once.sh`); its register item lives
in the operator's notes, which have no store id for `gate_provenance_lint.py` to
resolve.

## The defect, measured twice

On 2026-10-19 the first receipts were removed: they lived one file per lane in a
directory every worktree of the clone shares, so one session's run overwrote
another's and a push that had passed every lane was refused. Without receipts, on
2026-11-26 one integration ran its layer lanes for the first time on the merged
branch and re-ran a hand-chained whole gate from its first step at every repair,
50 to 80 minutes a time.

## What this holds (stage M2 of the landing RFC)

A verdict is keyed by the DIGEST of what its lane read, D(L, t), which
`scripts/lib/lane_digest.py` (stage M1) computes from a commit's tree together
with the lane set G(t) and each lane's class (D, E or S). This module does not
compute either; it reads them through `LaneDigest`, the one adapter.

The store is `<git common dir>/wz-receipts/`, shared by every worktree of the
clone, never tracked, never pushed:

    <lane>/<digest[0:2]>/<digest>/<receipt-id>.json

where receipt-id is the SHA-256 of the record's bytes. A record is written to a
temporary name in the same directory and published with link(2), which fails when
the name exists: nothing renames over a receipt or edits one. Two sessions that
judged different trees write different keys; two that judged the same inputs write
two receipts of one key. A receipt whose bytes do not hash to its name, or whose
digest or lane is not its directory's, is ignored and reported. A receipt keeps the run as bx
measured it, and its verdict is read, not kept (`judged`): a pass is a verdict only when the log
its run kept shows the tests its layer ran, judged by the code that reads it against the dispatch
script of the receipt's own commit. A change of that code judges every kept run again, so no
receipt says which code judged it (docs/design/verdicts-as-content-addressed-actions.md, 7).

Author receipts are advisory: they let an author skip a run whose inputs were
already judged here, and nothing that admits a candidate to main reads them.

## The plans (what `scripts/verify-once.sh` passes)

  changed    the lanes of G(tip) whose digest differs from their digest on the
             merge base with the target (a lane the change did not move was judged
             when the base was admitted), minus those with a pass at their
             digest here, which are INHERITED and printed with the commit they
             were judged on. The default. The base is read with the tip's
             declaration for every lane the base does not declare itself
             (`lane_digest.py`, "Comparing two trees"), so a base older than a
             lane's entry is compared by that lane's inputs. A lane with a guarded
             leg whose label its layer's test record (`deploy/test-sets`) and its
             pending files hold no row of runs whatever its digest says: a record
             is written only from what a verification run printed, so that leg
             has never been verified (`unrecorded_at`), and this run writes it.
  only-red   the lanes whose latest measured receipt at their current digest is a
             failure, and the lanes with no verdict at their current digest that this
             line of history judged at other inputs (`line_verdict`: a receipt whose
             commit is the head or an ancestor of it). A repair moves the digest of what
             it repairs, so reading the current digest alone would drop the repaired lane
             and call the plan green; a later commit moves the digest of a lane it passed.
             A lane this line never judged is the changed plan's.
  all        every lane of G(tip); refused when this store already holds a verdict
             at any of their digests, unless a reason is given, which every
             receipt of the run keeps.

An S lane (a statistic) is never run or reused here; it is printed as deferred to
its post-merge sample. A failure is never reused: a lane whose latest receipt at its
digest failed runs again. A digest that holds a pass and a fail is FLAKY
(`standing`): never inherited and not run again, since no run at the same inputs
can clear it; a plan prints it as `flaky` and `plan` exits 4 when nothing else is
to run, `record` fails a pass that leaves its digest flaky, and only a change of
the lane's inputs (a new digest) leaves the state. `postsubmit.py` reads a key
with the same two functions.

## The tiers (`docs/design/two-tier-verification.md`)

Every plan takes a tier. `presubmit`, the landing gate, keeps of the rows to run only
the lanes whose entry declares `tier = "presubmit"`; a postsubmit lane it would
have run is printed as `postsubmit`, judged on main after the landing, and not run.
With `changed` that is the affected selection: the presubmit lanes whose digest the
branch moved. A digest moves exactly when one of the lane's inputs does, and its
inputs are the cargo closure of what it builds and the files its scripts read, so
comparing digests selects the lanes in the reverse-dependency closure of the changed
paths without a second index of the graph. A presubmit plan refuses a lane that
declares no tier, and a presubmit lane that is opaque (its inputs are the whole
tree, so every change would select it): the declaration is broken, and the checks
that hold it say so (`runci_plan.py --check`, `lane_digest_check.py`).
`postsubmit`, or no tier, runs every tier, as the postsubmit runner on main does.

## Build shapes (docs/design/verify-incremental.md)

The compile shapes `scripts/preflight-shapes.sh` runs before the lanes keep their verdicts in the
same store, under `shapes/<d[0:2]>/<d>/` by S(s, t) (`lane_digest.build_record`), with the same
publication, soundness and standing rules (`shape_receipts`, `write_shape_receipt`); a shape
receipt names `"unit": "shape"` where a lane's names its `lane_id`.

## Measurements (`scripts/lib/measure_tier.py`)

What a commit's images measure (the explanation of the zenoh-pico comparison cases, the holders of
each entity, the image entity by entity, a lane tip's size verdict) is kept in the same store,
under `measures/<kind>/<d[0:2]>/<d>/` by the digest of what the measurement read, with the same
publication and soundness rules (`measure_receipts`, `write_measure_receipt`); a measurement
receipt names its `kind`. A measurement is a reading, not a pass or a fail, so it has no
standing: the newest sound receipt of a key is what that key measured.

## Quarantine (RFC 0001, 8.3; `deploy/quarantine.json`, `quarantine_gate.py`)

A lane the judged tree's quarantine list holds at its digest (`quarantine_gate.active`, on the
day of the plan) still runs and is still recorded, and its verdict blocks nothing: `record`
prints its failure, its flake or its unmeasured run with the entry (the lane, the debt, the
expiry) and does not count it. A changed plan that finds it already failed or flaked at these
inputs prints it `quarantined` and does not run it again; `--all` and `--only-red` run it.
An entry past its expiry holds nothing, so the lane gates again on that day.

## What this does NOT claim

That a receipt says how many tests ran (bx's result file does not carry it). Where
the lane's log is kept is written only by a runner that kept it: the postsubmit
tier (`scripts/lib/postsubmit.py`) keeps each bx call's log in the store by its
SHA-256 and names it in every receipt of the call; `verify-once.sh` keeps none, and
its receipts say null. Receipts are not deleted; removal by age is left to a later
stage.

## Plan times

`verify-once.sh` keeps how long each plan took, step by step (`plan-time`), under
`plans/<head>/<sha256>.json`; the first kept for a head is its plan at a new commit, which
`land_flow_stats.py daily` reports by day.

Usage:
    python3 scripts/lib/gate_ledger.py plan --mode changed --tier presubmit --base origin/main --head HEAD
    python3 scripts/lib/gate_ledger.py units --head HEAD --ids C1nh,C1co
    python3 scripts/lib/gate_ledger.py record --mode changed --head H \\
        --results results.jsonl --ids C1nh,C1co --started T
    python3 scripts/lib/gate_ledger.py summary --base origin/main --head HEAD
    python3 scripts/lib/gate_ledger.py plan-time --head H --mode changed [--tier T] <step>=<seconds>...
    python3 scripts/lib/gate_ledger.py without --ids C1h:1,A5 --held C1h
    python3 scripts/lib/gate_ledger.py --selftest

`without` prints the ids whose lane is not held: the lanes `verify-once.sh --keep-going` runs while
a failed shape holds the others. `verify-once.sh` runs its bx calls as landing work
(`BX_CLASS=land`, bx RFC 0046, 4) and its plan as none; the selftest holds that against the script's
text (`land_class_problems`).
"""

from __future__ import annotations

import argparse
import contextlib
import datetime
import functools
import hashlib
import io
import itertools
import json
import os
import re
import secrets
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))

import quarantine_gate  # noqa: E402
import red_lanes  # noqa: E402
import test_legs  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
STORE_DIR = "wz-receipts"
#: Where the store keeps the log of a run, by its SHA-256 (`keep_log`).
LOGS_DIR = "logs"
#: Where the store keeps how long each plan of a commit took (`keep_plan_time`).
PLANS_DIR = "plans"
CLONE_ID = "clone-id"
SCHEMA = 1
#: The format of a lane's receipt (`record`): the run as bx measured it, whose verdict is read
#: (`judged`). Not an integer, since a reader of an earlier version takes a pass of an integer
#: format of 2 or more as one its writer judged, and nothing judged this one when it was written.
RECEIPT_FORMAT = "observation"
MODES = ("changed", "only-red", "all")
CLASSES = ("D", "E", "S")
#: The tiers a plan may be made for (`lane_decl.TIERS`); only `presubmit` leaves lanes out.
TIERS = ("presubmit", "postsubmit")
#: Variables that pin git to one repository. Every call here names its repository
#: with `-C`, and a hook (or the selftest under a hook) must not be redirected.
GIT_PINS = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
)
REFUSAL_HEAD = "verify-once: REFUSED --all:"
_SEQ = itertools.count()
_LAST_NS = [0]


class LedgerError(Exception):
    """A plan, a store or a lane set that cannot be read: exit 2, never a pass."""


# ---------------------------------------------------------------------------
# git
# ---------------------------------------------------------------------------


def git_env() -> dict[str, str]:
    return {k: v for k, v in os.environ.items() if k not in GIT_PINS}


def git(root: Path, *args: str, check: bool = True) -> str:
    run = subprocess.run(
        ["git", "-C", str(root), *args], capture_output=True, text=True, env=git_env()
    )
    if check and run.returncode != 0:
        said = (run.stderr or run.stdout).strip() or f"exit {run.returncode}"
        raise LedgerError(f"git {' '.join(args)} failed: {said}")
    return run.stdout


def resolve(root: Path, rev: str) -> str:
    sha = git(root, "rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}", check=False).strip()
    if not sha:
        raise LedgerError(f"{rev!r} names no commit")
    return sha


def merge_base(root: Path, base: str, head: str) -> str:
    sha = git(root, "merge-base", base, head, check=False).strip()
    if not sha:
        raise LedgerError(f"{base} and {head} have no merge base")
    return sha


def common_dir(root: Path) -> Path:
    return _common_dir(str(Path(root).resolve()))


@functools.lru_cache(maxsize=None)
def _common_dir(root: str) -> Path:
    # A plan reads a receipt directory for each lane; a checkout's git directory stays where it is
    # while a process runs, so it is asked once.
    return Path(git(Path(root), "rev-parse", "--path-format=absolute", "--git-common-dir").strip())


def tree_is_clean(root: Path) -> bool:
    return not git(root, "status", "--porcelain").strip()


# ---------------------------------------------------------------------------
# the lane set and the digest: stage M1's, read through one adapter
# ---------------------------------------------------------------------------


class LaneDigest:
    """The lane set G(t), each lane's class and unit, and D(L, t), from
    `scripts/lib/lane_digest.py`. Every read of that module is here, each by the name it calls: a
    module kept as a value is one whose use no reader can say, and every unit that runs this one
    would be keyed by all that module names."""

    def __init__(self, root: Path) -> None:
        here = str(Path(__file__).resolve().parent)
        if here not in sys.path:
            sys.path.insert(0, here)
        try:
            import lane_digest  # noqa: F401, PLC0415 -- the module is stage M1's, read on use
        except ImportError as exc:
            raise LedgerError(f"scripts/lib/lane_digest.py cannot be imported: {exc}") from exc
        self.root = root

    def _read(self, call):
        """A tree the module cannot read is a plan that cannot be made (exit 2), with
        the module's sentence; never a traceback."""
        import lane_digest  # noqa: PLC0415 -- as in `__init__`
        try:
            return call()
        except (lane_digest.DigestError, lane_digest.lane_graph.GraphError, lane_digest.GitError) as exc:
            raise LedgerError(str(exc)) from exc

    def lanes(self, rev: str, *, decls_from: str | None = None, judged: bool = True) -> list[dict]:
        import lane_digest  # noqa: PLC0415 -- as in `__init__`
        return list(self._read(
            lambda: lane_digest.lanes(self.root, rev, decls_from=decls_from, judged=judged)))

    def digest(self, rev: str, lane_id: str, *, decls_from: str | None = None) -> str:
        import lane_digest  # noqa: PLC0415 -- as in `__init__`
        return str(self._read(
            lambda: lane_digest.digest(self.root, rev, lane_id, decls_from=decls_from)))

    def reader_version(self) -> str:
        """The version of the code that computes these digests (the module's `_reader_version`): a
        digest kept between runs is kept by it, so one reader's is never compared with another's."""
        import lane_digest  # noqa: PLC0415 -- as in `__init__`
        return str(self._read(lane_digest._reader_version))

    def told(self, base: str, head: str, lane_id: str) -> bool | None:
        """Whether the lane's digest at head differs from the one at base (read with head's
        declaration), told without making either; None where the digests must say."""
        import lane_digest  # noqa: PLC0415 -- as in `__init__`
        return self._read(lambda: lane_digest.told(self.root, base, head, lane_id))

    def report(self) -> str:
        import lane_digest  # noqa: PLC0415 -- as in `__init__`
        return str(lane_digest.report())

    def keep(self) -> None:
        """Keeps the digests and explanations this plan made, so the next plan reads them back."""
        import lane_digest  # noqa: PLC0415 -- as in `__init__`
        self._read(lane_digest.keep_stores)

    def narrow(self, base: str, head: str, lane_id: str) -> tuple[tuple[tuple[str, str, str], ...] | None, str]:
        """The tests of the unit the change moves (`lane_digest.narrow`): its filters, () where it
        does not move, None where it runs whole; and why."""
        import lane_digest  # noqa: PLC0415 -- as in `__init__`
        got = self._read(lambda: lane_digest.narrow(self.root, base, head, lane_id))
        return got.tests, got.why

    def explain(self, base: str, head: str, lane_id: str) -> str:
        import lane_digest  # noqa: PLC0415 -- as in `__init__`
        return str(self._read(lambda: lane_digest.explain(self.root, base, head, lane_id)))


def lane_table(provider, rev: str, decls_from: str | None = None, judged: bool = True) -> dict[str, dict]:
    """G(rev) by lane id, each entry checked for the fields this module reads; with
    `decls_from`, read with that tree's entry for a lane `rev` does not declare. `judged` is
    False for a tree only compared with the one judged (a base): it is planned by the parting its
    own dispatch script supports (`lane_digest.lanes`)."""
    out: dict[str, dict] = {}
    for lane in provider.lanes(rev, decls_from=decls_from, judged=judged):
        lane_id = lane.get("id") if isinstance(lane, dict) else None
        if not isinstance(lane_id, str) or not lane_id:
            raise LedgerError(f"the lane set at {rev[:12]} holds an entry with no id: {lane!r}")
        if lane.get("class") not in CLASSES:
            raise LedgerError(f"lane {lane_id}: class {lane.get('class')!r} is none of {CLASSES}")
        unit = lane.get("unit")
        if lane["class"] != "S" and (not isinstance(unit, dict) or unit.get("name") != lane_id):
            raise LedgerError(f"lane {lane_id}: its unit is not a plan line named {lane_id}")
        if lane_id in out:
            raise LedgerError(f"lane {lane_id} is in the lane set twice")
        out[lane_id] = lane
    return out


def split_id(lane_id: str) -> tuple[str, str | None]:
    lane, _, part = lane_id.partition(":")
    return lane, (part or None)


# ---------------------------------------------------------------------------
# the test records a lane has not yet left
# ---------------------------------------------------------------------------

#: The dispatch script, whose layers' guarded legs are read for their labels.
RUNCI = "scripts/run-ci.sh"
#: The test records (`scripts/lib/test_sets.py`): `<layer>.txt` and the pending files a run wrote.
TEST_SETS = "deploy/test-sets"
#: A row of a record (`row_table.py`): `"<label> :: <name>" = ""`, its label `test_legs.escape`d.
_RECORD_ROW = re.compile(r'^"([^"]*?) :: ([^"]*)" = "')
#: A guarded leg where a command starts (a line, after `;`, `&`, `|`, `(` or `!`, after a
#: keyword, or as a ledger leg's command after `--`), and its label as written.
_LEG_LABEL = re.compile(
    r"""(?:^[ \t]*|[;&|(!][ \t]*|(?:^|[ \t])(?:then|do|else|if|--)[ \t]+)"""
    r"""_runci_guarded_test[ \t]+("[^"\n]*"|'[^'\n]*'|[^\s;&|()<>"'`]+)""", re.M)



#: A guarded call whose label is on the line after its continuation.
_LABEL_ON_NEXT_LINE = re.compile(r"_runci_guarded_test[ \t]*\\\n[ \t]*")


def layer_legs(text: str) -> dict[str, set[str]]:
    """The labels of the guarded legs each layer of a dispatch script reaches through the
    functions its own function names, as written, a label with an expansion included."""
    try:
        import lane_digest  # noqa: PLC0415 -- read on use, as LaneDigest reads it
        funcs = lane_digest.parse_shell(text).funcs
    except ImportError as exc:
        raise LedgerError(f"scripts/lib/lane_digest.py cannot be imported: {exc}") from exc
    except lane_digest.ShellParseError as exc:
        raise LedgerError(f"{RUNCI} cannot be read for its legs: {exc}") from exc
    import runci_plan  # noqa: PLC0415 -- lane_digest imports it
    out: dict[str, set[str]] = {}
    for m in runci_plan.DISPATCH.finditer(text):
        labels = out.setdefault(m.group(1), set())
        for name in lane_digest.function_closure(funcs, {m.group(2)}):
            # A label on the line after the call's own continuation is the call's; the lines
            # before it stay apart, as a call a wrapper is handed starts its own line.
            for leg in _LEG_LABEL.finditer(_LABEL_ON_NEXT_LINE.sub("_runci_guarded_test ", funcs[name])):
                label = leg.group(1)
                if label[0] in "\"'":
                    label = label[1:-1]
                if label:
                    labels.add(label)
    return out


def guarded_layers(text: str) -> set[str]:
    """The layers of a dispatch script that reach a guarded leg (`layer_legs`): a pass of one is a
    verdict only with the block of the tests its legs ran (`test_sets.unread_tests`)."""
    return {layer for layer, labels in layer_legs(text).items() if labels}


#: A shell expansion in a leg's label as written: its value is known only when the leg runs.
_EXPANSION = re.compile(r"\$\{[^}]*\}|\$\([^)]*\)|\$[A-Za-z_][A-Za-z0-9_]*|\$[0-9@*#?!$-]")


def label_pattern(label: str) -> re.Pattern[str]:
    """The labels a record writes (`test_legs.escape`) that a leg's label as written can be: the
    label itself, or with each expansion any non-empty text."""
    out, at = "", 0
    for m in _EXPANSION.finditer(label):
        out += re.escape(_escaped(label[at:m.start()])) + "(.+)"
        at = m.end()
    return re.compile(out + re.escape(_escaped(label[at:])) + r"\Z", re.S)


def _escaped(piece: str) -> str:
    # `test_legs.escape` a character at a time: it strips the blanks at the ends of what it is
    # given, which in a piece of a label are the label's own.
    return "".join(" " if ch == " " else test_legs.escape(ch) for ch in piece)


def recorded_at(root: Path, rev: str) -> dict[str, set[tuple[str, str]]]:
    """The rows (label, name) each layer's record and pending files hold at `rev`, as written
    (`test_legs.escape`d), by layer."""
    found = git(root, "grep", "--full-name", "-I", "-e", '^"', rev, "--",
                f"{TEST_SETS}/*.txt", check=False)
    # Compiled here and not at import: a module that imports this one for its store reads no
    # test record, and no lane may read them (`lane_digest_check.py`).
    sets = re.escape(TEST_SETS)
    record_path = re.compile(rf"^{sets}/([A-Za-z0-9]+)\.txt$|^{sets}/pending/([A-Za-z0-9]+)\.[0-9a-f]+\.txt$")
    out: dict[str, set[tuple[str, str]]] = {}
    for line in found.splitlines():
        path, _, row = line.removeprefix(f"{rev}:").partition(":")
        where = record_path.match(path)
        got = _RECORD_ROW.match(row)
        if where and got:
            out.setdefault(where.group(1) or where.group(2), set()).add((got.group(1), got.group(2)))
    return out


def unrecorded_at(root: Path, rev: str) -> dict[str, list[str]]:
    """The labels of each layer's guarded legs, as written, that no row of its record or of a
    pending file holds at `rev` (a label with an expansion is held by a row of any value of it,
    `label_pattern`), by layer; a layer that has them all is left out. A record is written only
    from what a verification run printed, so a leg with no row was never run there: its lane is
    not verified, whatever receipt its digest holds."""
    text = git(root, "show", f"{rev}:{RUNCI}", check=False)
    if not text:
        return {}
    labels = layer_legs(text)
    recorded = {layer: {label for label, _ in rows} for layer, rows in recorded_at(root, rev).items()}
    out: dict[str, list[str]] = {}
    for layer, written in sorted(labels.items()):
        have = recorded.get(layer, set())
        missing = sorted(label for label in written
                         if not any(label_pattern(label).match(held) for held in have))
        if missing:
            out[layer] = missing
    return out


# ---------------------------------------------------------------------------
# the store
# ---------------------------------------------------------------------------


def store_root(root: Path) -> Path:
    return common_dir(root) / STORE_DIR


def safe(name: str) -> str:
    return re.sub(r"[^A-Za-z0-9_.-]", "_", name)


def digest_dir(root: Path, lane_id: str, digest: str) -> Path:
    lane, _ = split_id(lane_id)
    return store_root(root) / safe(lane) / digest[:2] / digest


def publish(path: Path, data: bytes) -> bool:
    """Write `data` at `path` by link(2) from a temporary name beside it.

    True when this call published it, False when the name already existed; an
    existing file is never replaced."""
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f".{path.name}.{os.getpid()}.{secrets.token_hex(4)}.tmp")
    tmp.write_bytes(data)
    try:
        os.link(tmp, path)
        return True
    except FileExistsError:
        return False
    finally:
        tmp.unlink()


def encode(record: dict) -> bytes:
    return (json.dumps(record, sort_keys=True, separators=(",", ":")) + "\n").encode()


def plan_steps(words: list[str]) -> dict[str, float]:
    """The steps of a plan as `verify-once.sh` says them, `<step>=<seconds>` a word.
    ValueError for a word of another shape."""
    steps: dict[str, float] = {}
    for word in words:
        name, sep, secs = word.rpartition("=")
        try:
            value = float(secs)
        except ValueError:
            value = -1.0
        if not (sep and name.strip()) or not value >= 0:
            raise ValueError(f"{word!r} is not <step>=<seconds>")
        steps[name.strip()] = steps.get(name.strip(), 0.0) + value
    return steps


def keep_plan_time(root: Path, head: str, mode: str, tier: str | None, steps: dict[str, float],
                   at: str, ns: int) -> Path:
    """How long one plan of `head` took, step by step, kept under `plans/<head>/` by the SHA-256
    of its bytes: the first of a head is the plan at a new commit (`plan_times`)."""
    rec = {"schema": SCHEMA, "head": head, "mode": mode, "tier": tier, "at": at, "recorded_ns": ns,
           "steps": {k: round(v, 3) for k, v in sorted(steps.items())},
           "seconds": round(sum(steps.values()), 3)}
    data = encode(rec)
    path = store_root(root) / PLANS_DIR / head / (hashlib.sha256(data).hexdigest() + ".json")
    publish(path, data)
    return path


def plan_times(root: Path) -> list[dict]:
    """Every sound plan time the store holds, oldest first; one whose bytes do not hash to its
    name, or that names another head than its directory, is left out."""
    out = []
    for path in sorted((store_root(root) / PLANS_DIR).glob("*/*.json")):
        data = path.read_bytes()
        try:
            rec = json.loads(data)
        except ValueError:
            continue
        if (isinstance(rec, dict) and hashlib.sha256(data).hexdigest() == path.stem
                and rec.get("head") == path.parent.name and isinstance(rec.get("seconds"), (int, float))):
            out.append(rec)
    return sorted(out, key=lambda r: int(r.get("recorded_ns") or 0))


def keep_log(root: Path, log: Path) -> dict | None:
    """The log of a bx call, kept in the store by its SHA-256 as {"sha256", "ref"} (`ref` a
    path under the store), which every receipt of the run names; None when there is no log."""
    if not log.is_file():
        return None
    data = log.read_bytes()
    sha = hashlib.sha256(data).hexdigest()
    ref = f"{LOGS_DIR}/{sha}.log"
    publish(store_root(root) / ref, data)
    return {"sha256": sha, "ref": ref}


def write_receipt(root: Path, record: dict) -> Path:
    data = encode(record)
    path = digest_dir(root, record["lane_id"], record["digest"]) / (
        hashlib.sha256(data).hexdigest() + ".json"
    )
    publish(path, data)
    return path


def receipts(root: Path, lane_id: str, digest: str, *, _from: frozenset[str] = frozenset()) -> list[dict]:
    """The sound receipts of one lane at one digest, oldest first. One whose bytes do
    not hash to its name, or that names another lane or digest, is reported and left
    out: it answers no question this key asks. A narrowed pass is read as one only where its
    base stands (`stood`)."""
    return [stood(root, lane_id, judged(root, r), _from)
            for r in _sound_receipts(digest_dir(root, lane_id, digest), digest, "lane_id", lane_id)]


def judged(root: Path, rec: dict) -> dict:
    """A receipt as it is read: the run it keeps, judged now by this code. A run bx measured a pass
    of is a pass only when the tests it ran can be read from the log it kept
    (`test_sets.unread_of`); a layer with a guarded leg needs its closed block, and which layers
    have one is read from the dispatch script of the receipt's own commit. The verdict is never
    taken from the receipt: the code that reads it is the judging code, so a change of that code
    judges every kept run again, a run written under an earlier one included. A pass that cannot
    be read so is unmeasured, with why in `unread` too, so a reader tells it from a run bx did not
    measure. A statistic's sample runs no layer and is read as written."""
    if rec.get("class") == "S":
        return rec
    verdict, why = rec.get("verdict"), rec.get("unmeasured_why")
    exit_status = rec.get("exit")
    if verdict == "unmeasured" and is_exit(exit_status):
        # A receipt written before this reading kept its writer's judgement in place of the run;
        # bx measured every run that has an exit status (`run_verdict`), so the exit is the run.
        verdict, why = ("pass" if exit_status == 0 else "fail"), None
    if verdict != "pass":
        return {**rec, "verdict": verdict, "unmeasured_why": why}
    unread = _unread(root, rec)
    if unread is None:
        return {**rec, "verdict": "pass", "unmeasured_why": None}
    return {**rec, "verdict": "unmeasured", "unmeasured_why": unread, "unread": unread}


def _unread(root: Path, rec: dict) -> str | None:
    """Why the tests of the pass `rec` keeps cannot be read (`judged`), or None."""
    import test_sets  # noqa: PLC0415 -- read on use: a module that imports this one for its store reads no log

    commit, unit = rec.get("commit"), str(rec.get("lane_id") or "")
    if not (isinstance(commit, str) and commit):
        return "the receipt names no commit, so the layers that need their tests shown are not known"
    guarded = _guarded_at(str(Path(root).resolve()), commit)
    if guarded is None:
        return f"this clone holds no commit {commit[:12]}, so the layers that need their tests shown are not known"
    readings = None
    ref = rec.get("log_ref")
    if isinstance(ref, str) and ref:
        readings, why = _readings(str(store_root(root)), ref)
        if why is not None:
            return why
    return test_sets.unread_of(readings, [unit], set(guarded)).get(unit)


@functools.lru_cache(maxsize=None)
def _guarded_at(root: str, commit: str) -> frozenset[str] | None:
    """The layers of `commit`'s dispatch script that reach a guarded leg (`guarded_layers`): none
    where the commit has no such script; None for a commit this clone does not hold."""
    try:
        text = git(Path(root), "show", f"{commit}:{RUNCI}")
    except LedgerError:
        if not git(Path(root), "rev-parse", "--verify", "--quiet", f"{commit}^{{commit}}", check=False).strip():
            return None
        text = ""
    return frozenset(guarded_layers(text)) if text else frozenset()


@functools.lru_cache(maxsize=16)
def _readings(store: str, ref: str) -> tuple[dict | None, str | None]:
    """The unit readings (`test_sets.unit_readings`) of the log kept at `ref` under `store`, once
    for every receipt of its run, and why none when it cannot be read or is not the bytes its name
    is the hash of (`keep_log`)."""
    import test_sets  # noqa: PLC0415

    try:
        data = (Path(store) / ref).read_bytes()
    except OSError as exc:
        return None, f"the kept log {ref} cannot be read: {exc}"
    if hashlib.sha256(data).hexdigest() != Path(ref).stem:
        return None, f"the kept log {ref} is not the bytes its name is the hash of"
    return test_sets.unit_readings(data.decode("utf-8", errors="replace")), None


def all_receipts(root: Path) -> list[dict]:
    """Every sound receipt of the clone's store (`receipts`), lane by lane."""
    store = store_root(root)
    out: list[dict] = []
    if not store.is_dir():
        return out
    skip = {LOGS_DIR, PLANS_DIR, SHAPES_DIR}
    for lane_dir in sorted(p for p in store.iterdir() if p.is_dir() and p.name not in skip):
        for digest_dir in sorted(lane_dir.glob("*/*")):
            ids: set[str] = set()
            for path in digest_dir.glob("*.json"):
                try:
                    ids.add(str(json.loads(path.read_bytes()).get("lane_id") or ""))
                except (OSError, ValueError, AttributeError):
                    continue
            for lane_id in sorted(i for i in ids if i):
                out += receipts(root, lane_id, digest_dir.name)
    return out


def kept_logs(root: Path, commit: str) -> list[Path]:
    """The logs the receipts of runs at `commit` keep in the store (`keep_log`), each once."""
    refs = {str(r["log_ref"]) for r in all_receipts(root) if r.get("commit") == commit and r.get("log_ref")}
    return [store_root(root) / ref for ref in sorted(refs)]


def stood(root: Path, lane_id: str, rec: dict, _from: frozenset[str] = frozenset()) -> dict:
    """A receipt as a plan reads it. A narrowed run (`narrowed`: the digest `from` of the unit at
    the merge base and the filters it ran, docs/design/test-fixtures.md, "Receipts") ran only the
    tests of the modules the change moved; every other test of the unit read the same inputs at
    `from` (`lane_digest.narrow`). So its pass is a pass of the unit where a pass stands at
    `from`, itself whole or narrowed, and otherwise no verdict: it is read unmeasured, with why.
    Its failure is a failure either way. A chain that comes back to a digest it left stands on
    nothing."""
    narrowed = rec.get("narrowed")
    if rec.get("verdict") != "pass" or narrowed is None:
        return rec
    since = narrowed.get("from") if isinstance(narrowed, dict) else None
    seen = _from | {str(rec.get("digest"))}
    if isinstance(since, str) and since not in seen and standing(
            verdicts_of(receipts(root, lane_id, since, _from=seen))) == "pass":
        return rec
    where = since[:12] if isinstance(since, str) else "no digest"
    return {**rec, "verdict": "unmeasured",
            "unmeasured_why": f"it ran only the tests the change moved from {where}, where no pass stands"}


def _sound_receipts(here: Path, digest: str, field: str, owner: str,
                    kin: Callable[[object], bool] | None = None) -> list[dict]:
    """The receipts of one key's directory whose bytes hash to their name and that name the key's
    digest and owner (`field` of the record equal to `owner`), oldest first. A sound record whose
    `field` `kin` accepts is another owner's that shares the directory (another part of a parted
    lane) and is left out without a word."""
    if not here.is_dir():
        return []
    out = []
    for path in sorted(here.glob("*.json")):
        data = path.read_bytes()
        try:
            record = json.loads(data)
        except ValueError:
            record = None
        sound = (
            isinstance(record, dict)
            and hashlib.sha256(data).hexdigest() == path.stem
            and record.get("digest") == digest
            and record.get(field) == owner
        )
        if not sound:
            if (kin is not None and isinstance(record, dict) and hashlib.sha256(data).hexdigest() == path.stem
                    and record.get("digest") == digest and kin(record.get(field))):
                continue
            print(f"gate-ledger: ignored receipt {path}: its bytes, digest or owner are not its key",
                  file=sys.stderr)
            continue
        out.append(record)
    out.sort(key=lambda r: (int(r.get("recorded_ns") or 0), str(r.get("ended"))))
    return out


#: Where the store keeps the receipts of build shapes, by S(s, t) (`lane_digest.build_record`;
#: docs/design/verify-incremental.md, 5); no lane is named so.
SHAPES_DIR = "shapes"


def shape_dir(root: Path, digest: str) -> Path:
    return store_root(root) / SHAPES_DIR / digest[:2] / digest


def shape_receipts(root: Path, digest: str) -> list[dict]:
    """The sound receipts of the build shapes keyed `digest`, oldest first (`receipts`'s rules)."""
    return _sound_receipts(shape_dir(root, digest), digest, "unit", "shape")


def write_shape_receipt(root: Path, record: dict) -> Path:
    data = encode(record)
    path = shape_dir(root, record["digest"]) / (hashlib.sha256(data).hexdigest() + ".json")
    publish(path, data)
    return path


#: Where the store keeps the receipts of measurements, by kind and by the digest of what each read
#: (`measure_tier.py`); no lane is named so.
MEASURES_DIR = "measures"


def measure_dir(root: Path, kind: str, digest: str) -> Path:
    return store_root(root) / MEASURES_DIR / safe(kind) / digest[:2] / digest


def measure_receipts(root: Path, kind: str, digest: str) -> list[dict]:
    """The sound receipts of the measurement `kind` keyed `digest`, oldest first (`receipts`'s
    rules: a record whose bytes, digest or kind are not its key is reported and left out)."""
    return _sound_receipts(measure_dir(root, kind, digest), digest, "kind", kind)


def write_measure_receipt(root: Path, record: dict) -> Path:
    data = encode(record)
    path = measure_dir(root, record["kind"], record["digest"]) / (hashlib.sha256(data).hexdigest() + ".json")
    publish(path, data)
    return path


def is_ancestor(root: Path, commit: str, head: str) -> bool:
    """Whether `commit` is `head` or one of its ancestors; False for a commit this clone lacks."""
    return _is_ancestor(str(Path(root).resolve()), commit, head)


@functools.lru_cache(maxsize=None)
def _is_ancestor(root: str, commit: str, head: str) -> bool:
    # A plan asks it of each commit a lane's receipts name, against one head: the answer of two
    # commits never changes.
    run = subprocess.run(["git", "-C", root, "merge-base", "--is-ancestor", commit, head],
                         capture_output=True, text=True, env=git_env())
    return run.returncode == 0


def _owners(here: Path) -> set[str]:
    """The lane ids the receipts of a key's directory name; "" beside them for one that does not read."""
    names = set()
    for path in here.glob("*.json"):
        try:
            names.add(str(json.loads(path.read_bytes())["lane_id"]))
        except (ValueError, KeyError, TypeError):
            names.add("")
    return names


def measured_receipts(root: Path, lane_ids: list[str]) -> dict[str, list[dict]]:
    """The measured receipts of each lane or part named at every digest the store holds, oldest
    first. A lane's directory is walked once, whatever number of its parts is named."""
    found: dict[str, list[dict]] = {lane_id: [] for lane_id in lane_ids}
    for lane in sorted({split_id(lane_id)[0] for lane_id in found}):
        for directory in sorted(p for p in (store_root(root) / safe(lane)).glob("*/*") if p.is_dir()):
            names = _owners(directory)
            for lane_id in (i for i in found if split_id(i)[0] == lane and (i in names or "" in names)):
                sound = _sound_receipts(directory, directory.name, "lane_id", lane_id,
                                        kin=lambda other: isinstance(other, str) and split_id(other)[0] == lane)
                found[lane_id] += [r for r in (stood(root, lane_id, judged(root, s)) for s in sound)
                                   if r.get("verdict") in ("pass", "fail") and isinstance(r.get("commit"), str)]
    return {lane_id: sorted(recs, key=lambda r: (int(r.get("recorded_ns") or 0), str(r.get("ended"))))
            for lane_id, recs in found.items()}


def line_verdict(root: Path, lane_id: str, head: str) -> dict | None:
    """The newest measured receipt of the lane, at any digest, judged on `head` or an ancestor of
    it: what this line of history last said of the lane ("The plans", only-red)."""
    for rec in reversed(measured_receipts(root, [lane_id])[lane_id]):
        if is_ancestor(root, rec["commit"], head):
            return rec
    return None


#: The class `scripts/verify-once.sh` runs bx as: it runs again a red lane main carries, on its
#: repair, and the landings behind that red wait on it, so it waits in the fleet's fair queue as
#: landing work (bx RFC 0046, 4), not as a person's. It is no step of a landing.
LAND_CLASS_LINE = "export BX_CLASS=land"
_PLAN_EXIT = re.compile(r"^if \[\[ \$plan_only -eq 1 \|\| \$check_only -eq 1 \]\]; then$")
_BX_CALL = re.compile(r'^\s*(?:\S+=\S*\s+)*(?:"\$bx_bin"|bash scripts/preflight-shapes\.sh(?! --plan))\s')


def ids_without(ids: list[str], held: list[str]) -> list[str]:
    """The lane ids of `ids` whose lane is not one of `held` (a part, `C1h:2`, by its lane), in order:
    what `verify-once.sh --keep-going` runs while a shape holds those lanes."""
    out = set(held)
    return [i for i in ids if split_id(i)[0] not in out]


def land_class_problems(text: str) -> list[str]:
    """What keeps `verify-once.sh`'s text (`text`) from running its bx calls, and only them, as
    landing work: the class is exported once, after the branch where a plan or a check exits (a
    person reading a plan charges the fleet nothing), before the first bx call (the shapes' call
    inherits it), and no line sets another."""
    lines = text.splitlines()
    sets = [i for i, line in enumerate(lines) if "BX_CLASS" in line]
    at = [i for i in sets if lines[i].strip() == LAND_CLASS_LINE]
    problems: list[str] = []
    if len(at) != 1:
        problems.append(f"`{LAND_CLASS_LINE}` is on {len(at)} lines, not one")
    problems += [f"line {i + 1} sets another class: {lines[i].strip()}" for i in sets if i not in at]
    if len(at) != 1:
        return problems
    plan = next((i for i, line in enumerate(lines) if _PLAN_EXIT.match(line)), None)
    if plan is None or plan > at[0]:
        problems.append("the class is set before the branch where a plan or a check exits")
    problems += [f"line {i + 1} runs bx before the class is set: {line.strip()}"
                 for i, line in enumerate(lines[:at[0]]) if _BX_CALL.match(line)]
    return problems


def latest_verdict(root: Path, lane_id: str, digest: str) -> dict | None:
    """The newest receipt with a verdict (pass or fail); an unmeasured run is none."""
    measured = [r for r in receipts(root, lane_id, digest) if r.get("verdict") in ("pass", "fail")]
    return measured[-1] if measured else None


def verdicts_of(recs: list[dict]) -> list[str]:
    """The measured verdicts of one key's receipts, oldest first; an unmeasured run is none."""
    return [str(r["verdict"]) for r in recs if r.get("verdict") in ("pass", "fail")]


def standing(verdicts: list[str]) -> str | None:
    """What one key's verdicts say together: None when there is none, "flaky" when it holds a pass
    and a fail (the same inputs judged both ways, whichever came last), else the one verdict it
    holds. A flaky key is never a pass: neither a plan here nor the postsubmit runner
    (`postsubmit.py`) inherits it, and a run at it cannot clear it; a change of the inputs can."""
    if not verdicts:
        return None
    if "pass" in verdicts and "fail" in verdicts:
        return "flaky"
    return verdicts[-1]


def clone_id(root: Path) -> str:
    """A random id for this clone, made once; it names no host, path or person."""
    path = store_root(root) / CLONE_ID
    if not path.is_file():
        publish(path, (secrets.token_hex(8) + "\n").encode())
    return path.read_text(encoding="utf-8").strip()


def recorded_ns() -> int:
    """The order of receipts at one key: nanoseconds, strictly increasing within a
    process, since two runs of one lane can end in the same second."""
    _LAST_NS[0] = max(time.time_ns(), _LAST_NS[0] + 1)
    return _LAST_NS[0]


def now() -> str:
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


# ---------------------------------------------------------------------------
# the plan
# ---------------------------------------------------------------------------


class Row:
    def __init__(self, lane: dict, state: str, digest: str = "", last: dict | None = None,
                 quarantine: dict | None = None, stands: str | None = None,
                 unrecorded: list[str] | None = None, line: dict | None = None) -> None:
        self.lane = lane
        self.id = lane["id"]
        # run | inherited | unchanged | deferred | postsubmit | flaky | quarantined
        self.state = state
        self.digest = digest
        self.last = last
        # the entry of deploy/quarantine.json that holds the lane at this digest, if any
        self.quarantine = quarantine
        # what the receipts at the digest say together (`standing`)
        self.stands = stands
        # the labels of the lane's legs its layer's test record holds no row of (`unrecorded_at`)
        self.unrecorded = unrecorded or []
        # of an only-red row with no verdict at its digest, what this line last said of the lane at
        # other inputs (`line_verdict`)
        self.line = line


class Plan:
    def __init__(self, mode: str, base: str, head: str, rows: list[Row], refused: bool,
                 tier: str | None = None) -> None:
        self.mode = mode
        self.base = base
        self.head = head
        self.rows = rows
        self.refused = refused
        self.tier = tier

    def to_run(self) -> list[str]:
        return [r.id for r in self.rows if r.state == "run"]

    def flaky(self) -> list[str]:
        return [r.id for r in self.rows if r.state == "flaky"]


def held_by(lane: dict, tier: str | None) -> bool:
    """Whether a plan made for `tier` runs this lane (see "The tiers"). A presubmit plan
    refuses a lane the tier's checks refuse, rather than guess which tier was meant."""
    if tier != "presubmit":
        return True
    declared = lane.get("tier") or ""
    if declared not in TIERS:
        raise LedgerError(f"lane {lane['id']} declares no tier in scripts/lib/lanes.toml "
                          f"(runci_plan.py --check refuses it): one of {', '.join(TIERS)}")
    if declared == "presubmit" and lane.get("opaque"):
        raise LedgerError(f"lane {lane['id']} is declared presubmit and is opaque, so every change "
                          f"would select it (the check of the lane digests refuses it)")
    return declared == "presubmit"


def quarantine_at(root: Path, rev: str) -> list[dict]:
    """The entries of the quarantine list as the tree of `rev` holds it; none when it holds no
    list. The judged tree's list is read, so what a branch quarantines is a function of it."""
    text = git(root, "show", f"{rev}:{quarantine_gate.QUARANTINE}", check=False)
    entries, problems = quarantine_gate.load(text or None)
    for problem in problems:
        print(f"gate-ledger: {problem}; no lane is quarantined at {rev[:12]}", file=sys.stderr)
    return entries


def red_at(root: Path, rev: str) -> list[dict]:
    """The rows of the red lanes file (`red_lanes.py`) as the tree of `rev` holds it; none when it
    holds no file. The tree's own file is read, so what is closed is a function of it."""
    text = git(root, "show", f"{rev}:{red_lanes.RED_LANES}", check=False)
    rows, problems = red_lanes.load(text or None)
    for problem in problems:
        print(f"gate-ledger: {problem}; no lane is red at {rev[:12]}", file=sys.stderr)
    return rows


def today_utc() -> datetime.date:
    return datetime.datetime.now(datetime.timezone.utc).date()


def held_line(entry: dict) -> str:
    """The quarantine entry a lane is held by, as a plan and a record print it."""
    expiry = quarantine_gate.expiry_of(entry)
    scope = entry.get("scope")
    at = f"digest {str(entry.get('digest'))[:12]}" if scope == "digest" else "every digest"
    return (f"quarantined by the entry of {entry.get('lane')} at {at} (debt {entry.get('debt')}), "
            f"expires {expiry.isoformat() if expiry else '?'}; its verdict does not block")


def make_plan(root: Path, provider, mode: str, base: str, head: str,
              reason: str | None = None, *, tier: str | None = None,
              today: datetime.date | None = None) -> Plan:
    if mode not in MODES:
        raise LedgerError(f"mode {mode!r} is none of {', '.join(MODES)}")
    if tier is not None and tier not in TIERS:
        raise LedgerError(f"tier {tier!r} is none of {', '.join(TIERS)}")
    head_sha = resolve(root, head)
    lanes = lane_table(provider, head_sha)
    base_sha = merge_base(root, base, head_sha) if mode == "changed" else ""
    base_lanes = lane_table(provider, base_sha, decls_from=head_sha, judged=False) if base_sha else {}
    entries = quarantine_at(root, head_sha)
    unrecorded = unrecorded_at(root, head_sha) if mode == "changed" else {}
    today = today or today_utc()
    rows: list[Row] = []
    for lane_id in sorted(lanes):
        lane = lanes[lane_id]
        if lane["class"] == "S":
            if mode != "only-red":
                rows.append(Row(lane, "deferred"))
            continue
        held = held_by(lane, tier)
        unrun = unrecorded.get(split_id(lane_id)[0], [])
        # A lane whose digest is told unmoved needs neither digest: it is unchanged, and a row
        # in that state reads no receipt.
        told = (provider.told(base_sha, head_sha, lane_id)
                if mode == "changed" and lane_id in base_lanes and hasattr(provider, "told") else None)
        if told is False and not unrun:
            rows.append(Row(lane, "unchanged"))
            continue
        digest = provider.digest(head_sha, lane_id)
        moved_from: dict | None = None
        measured = [r for r in receipts(root, lane_id, digest) if r.get("verdict") in ("pass", "fail")]
        last = measured[-1] if measured else None
        stands = standing(verdicts_of(measured))
        if mode == "all":
            state = "run"
        elif mode == "only-red":
            if stands is None:
                # No verdict at these inputs: red when this line judged the lane at other inputs,
                # since a repair moves the digest of what it repairs (and a later commit that of a
                # lane it passed). A lane this line never judged is the changed plan's.
                moved_from = line_verdict(root, lane_id, head_sha)
                if moved_from is None:
                    continue
            elif stands not in ("fail", "flaky"):
                continue
            state = "flaky" if stands == "flaky" else "run"
        elif told is False or (told is None and lane_id in base_lanes
                               and provider.digest(base_sha, lane_id, decls_from=head_sha) == digest):
            state = "unchanged"
        elif stands == "flaky":
            state = "flaky"
        elif stands == "pass":
            state = "inherited"
        else:
            state = "run"
        # No verification run has printed these legs' tests, so neither the base's admission nor a
        # pass here verified them: the lane runs, and its run writes the record.
        unrun = unrun if state in ("unchanged", "inherited") else []
        if unrun:
            state = "run"
        if not held and state in ("run", "flaky"):
            state = "postsubmit"
        entry = quarantine_gate.active(entries, lane_id, digest, today) if state in ("run", "flaky") else None
        # A quarantined lane still runs, as an observation that never blocks (RFC 0001, 8.3). Once
        # it failed or flaked at these inputs, a changed plan has observed it there: running it
        # again would observe the same inputs, so it is printed and not run.
        if entry is not None and (state == "flaky" or (mode == "changed" and stands == "fail")):
            state = "quarantined"
        rows.append(Row(lane, state, digest, last, entry, stands, unrun if state == "run" else None,
                        line=moved_from))
    refused = mode == "all" and not reason and any(
        receipts(root, r.id, r.digest) for r in rows if r.state == "run"
    )
    if hasattr(provider, "keep"):
        provider.keep()
    return Plan(mode, base, head_sha, rows, refused, tier)


def describe(row: Row) -> str:
    last = row.last
    if row.state == "deferred":
        return f"  deferred   {row.id}  class S: judged by its sample after the merge, not here"
    if row.state == "postsubmit":
        return f"  postsubmit {row.id}  tier postsubmit: judged on main after the landing, not here"
    if row.state == "flaky":
        return f"  flaky      {row.id}  passed and failed at digest {row.digest[:12]}; not run again here"
    if row.state == "unchanged":
        return f"  unchanged  {row.id}  same inputs as the base; judged when the base was admitted"
    if row.state == "quarantined" and row.quarantine is not None:
        seen = "failed" if row.stands == "fail" else "passed and failed"
        return (f"  quarantined {row.id}  {seen} at digest {row.digest[:12]}; not run again here\n"
                f"             {held_line(row.quarantine)}")
    if row.state == "inherited" and last is not None:
        said = f", reason: {last['reason']}" if last.get("reason") else ""
        return (f"  inherited  {row.id}  pass on {str(last.get('commit'))[:12]} "
                f"(digest {row.digest[:12]}, {last.get('ended')}{said})")
    if row.unrecorded:
        why = (f"no test record of its leg(s) {', '.join(row.unrecorded)} ({TEST_SETS}); "
               f"this run writes it")
    elif row.line is not None:
        why = (f"no verdict at digest {row.digest[:12]}; this line judged it {row.line.get('verdict')} on "
               f"{str(row.line.get('commit'))[:12]} at digest {str(row.line.get('digest'))[:12]}")
    elif last is None:
        why = f"no verdict at digest {row.digest[:12]}"
    elif last.get("verdict") == "pass":
        why = f"pass on {str(last.get('commit'))[:12]} already; run again by --all --reason"
    else:
        why = f"fail on {str(last.get('commit'))[:12]} at {last.get('ended')} (exit {last.get('exit')})"
    if row.quarantine is not None:
        why += f"\n             {held_line(row.quarantine)}"
    return f"  run        {row.id}  {why}"


def print_plan(plan: Plan, provider=None) -> None:
    counts: dict[str, int] = {}
    for r in plan.rows:
        counts[r.state] = counts.get(r.state, 0) + 1
    summary = ", ".join(f"{n} {s}" for s, n in sorted(counts.items())) or "no lane"
    mode = plan.mode if plan.tier is None else f"{plan.mode} {plan.tier}"
    print(f"verify-once: {mode} {plan.base or '-'}..{plan.head[:12]}: {summary}")
    for r in plan.rows:
        if r.state == "unchanged":
            continue
        print(describe(r))
        if provider is not None and r.state == "run" and plan.base:
            said = provider.explain(plan.base, plan.head, r.id)
            if said:
                print("             " + said.replace("\n", "\n             "))
    if plan.refused:
        judged = sum(1 for r in plan.rows if r.state == "run" and r.last is not None)
        print(f"{REFUSAL_HEAD} the receipt store already holds a verdict for {judged} of "
              f"{len(plan.to_run())} lane(s) at these exact inputs.", file=sys.stderr)
        print("verify-once: run `bash scripts/verify-once.sh` (the lanes whose inputs changed "
              "or failed) or `bash scripts/verify-once.sh --only-red`; a whole run is "
              "`bash scripts/verify-once.sh --all --reason '<why>'`, and every receipt keeps the "
              "reason.", file=sys.stderr)


# ---------------------------------------------------------------------------
# units (the plan bx reads), the record of their results, the round's summary
# ---------------------------------------------------------------------------


def is_exit(value) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


def run_verdict(row: dict) -> tuple[str, int | None, str | None]:
    """A unit's verdict from its line of bx's results file: (verdict, exit, why it is unmeasured).

    A lane's verdict is the exit status the lane itself returned, and nothing else. bx says on
    the line when the status is not that: `stopped` names a run bx ended (its agent's progress
    limit, `idle` or `quiet`, whose status 124 is the limit's; its set's end; a refused tree),
    and `state` is `not-measured` or `skipped` with no `exit` for a unit it never measured (no
    machine free, a lost sentinel). A run that bx re-ran for memory pressure (`pressure`) is not
    the verdict; the line's `exit` is the run that is. Each of the others is UNMEASURED, so a hung
    machine or tool neither fails a digest nor makes it flaky (`standing` reads pass and fail
    only); unmeasured is still no pass. The postsubmit runner reads a line with this function."""
    exit_status = row.get("exit")
    stopped = row.get("stopped")
    state = row.get("state")
    if not is_exit(exit_status):
        return "unmeasured", None, f"bx measured no exit status ({state or 'no state'})"
    if stopped:
        return "unmeasured", None, f"bx ended the run ({stopped}), not the lane"
    if state is not None and state not in ("pass", "fail"):
        return "unmeasured", None, f"bx says {state}"
    return ("pass" if exit_status == 0 else "fail"), exit_status, None


def rows_of(results: Path) -> dict[str, dict]:
    """The lines of a bx results file, by the unit each is of; none of a file that is not there."""
    rows: dict[str, dict] = {}
    if results.is_file():
        for line in results.read_text(encoding="utf-8").splitlines():
            if line.strip():
                row = json.loads(line)
                rows[str(row.get("name"))] = row
    return rows


def ran_at(root: Path, head_sha: str, rows: dict[str, dict]) -> bool:
    """Whether the lines say what the commit's own bytes did: bx wrote the commit out itself and names it on
    each (`bx --checks --at`, bx RFC 0004, 20), or it was sent this checkout, which still is the commit."""
    said = {row.get("commit") for row in rows.values()}
    if said - {None}:
        return said == {head_sha}
    return resolve(root, "HEAD") == head_sha and tree_is_clean(root)


def record(root: Path, provider, mode: str, head: str, results: Path, ids: list[str],
           reason: str | None, started: str, *, log: dict | None = None,
           today: datetime.date | None = None,
           narrowed: dict[str, tuple[str, tuple[tuple[str, str, str], ...]]] | None = None) -> int:
    """A receipt per lane the results name, keeping the run as bx measured it (`run_verdict`)
    and printing it as it is read (`judged`): a unit with no exit status is unmeasured, which is
    no verdict, and so is a pass whose tests the run's log does not show whole (a lane of a layer
    with a guarded leg, `guarded_layers`, needs its layer's closed block), since a pass is never
    run again and one whose tests nothing compared with the record would stand unjudged. `log`,
    the run's log kept in the store, is its {"sha256", "ref"} (a path under the store), named by
    every receipt; None keeps no test to read. A lane
    the judged tree's quarantine list holds at its digest is recorded as any other and blocks
    nothing: its failure, its flake and its unmeasured run are printed with the entry. `narrowed`
    (lane id -> the unit's digest at the merge base and the filters it ran, `narrowed_from`) marks
    the receipts of a narrowed run, whose pass stands only on a pass at that digest (`stood`)."""
    head_sha = resolve(root, head)
    rows = rows_of(results)
    if not ran_at(root, head_sha, rows):
        print("verify-once: the checkout changed while the lanes ran (dirty, untracked or HEAD "
              "moved), or the run judged another commit; no receipt is written for bytes that were "
              "not the ones judged", file=sys.stderr)
        return 1
    lanes = lane_table(provider, head_sha)
    entries = quarantine_at(root, head_sha)
    today = today or today_utc()
    executor = {"kind": "author", "clone": clone_id(root)}
    ended = now()
    failed = 0
    for lane_id in ids:
        lane = lanes.get(lane_id)
        row = rows.get(lane_id)
        if lane is None or row is None:
            print(f"  NO RESULT  {lane_id}: {'not in the lane set' if lane is None else 'bx reported no unit of it'}")
            failed += 1
            continue
        verdict, exit_status, why = run_verdict(row)
        name, part = split_id(lane_id)
        receipt = {
            "schema": RECEIPT_FORMAT,
            "lane": name,
            "lane_id": lane_id,
            "part_or_leg": part,
            "class": lane["class"],
            "digest": provider.digest(head_sha, lane_id),
            "manifest": lane.get("manifest"),
            "argv": list(lane["unit"].get("argv", [])),
            "verdict": verdict,
            "exit": exit_status,
            "unmeasured_why": why,
            "ran": None,
            "log_sha256": log["sha256"] if log else None,
            "log_ref": log["ref"] if log else None,
            # The machine bx ran it on, and how many machines returned no verdict of it first
            # (`retried`, bx RFC 0004): a second run on the same machine classifies nothing.
            "host": row.get("host") if isinstance(row.get("host"), str) else None,
            "retried": row.get("retried") if is_exit(row.get("retried")) else None,
            "executor": executor,
            "tools": lane.get("tools"),
            "started": started,
            "ended": ended,
            "commit": head_sha,
            "recorded_ns": recorded_ns(),
            "mode": mode,
            "reason": reason or None,
        }
        if narrowed and lane_id in narrowed:
            since, tests = narrowed[lane_id]
            receipt["narrowed"] = {"from": since, "tests": [list(t) for t in tests]}
        write_receipt(root, receipt)
        read = stood(root, lane_id, judged(root, receipt))
        verdict, why = read["verdict"], read.get("unmeasured_why") or why
        print(f"  {verdict:10} {lane_id}" + (f" (exit {exit_status})" if is_exit(exit_status) else "")
              + (f" ({why})" if why else ""))
        flaky = verdict == "pass" and standing(verdicts_of(receipts(root, lane_id, receipt["digest"]))) == "flaky"
        if flaky:
            # A pass where these inputs also failed is a flake, not a repair (`standing`).
            print(f"  flaky      {lane_id}  passed and failed at digest {receipt['digest'][:12]}; "
                  f"change its inputs to clear it")
        if flaky or verdict != "pass":
            entry = quarantine_gate.active(entries, lane_id, receipt["digest"], today)
            if entry is not None:
                print(f"  quarantined {lane_id}  {held_line(entry)}")
            else:
                failed += 1
    return 1 if failed else 0


def summary_lines(root: Path, provider, base: str, head: str) -> list[str]:
    """The round's verification, one line per lane the change moved: what an auditor
    can recompute (lane, digest, verdict, executor class) instead of a sentence."""
    plan = make_plan(root, provider, "changed", base, head)
    out = []
    for r in plan.rows:
        if r.state in ("unchanged", "deferred"):
            continue
        last = r.last
        verdict = r.state if r.state in ("flaky", "quarantined") else (last.get("verdict") if last else "none")
        executor = (last.get("executor") or {}).get("kind") if last else "-"
        out.append(f"{r.id} {r.digest} {verdict} {executor}")
    return out


# ---------------------------------------------------------------------------
# self test
# ---------------------------------------------------------------------------


class FakeDigest:
    """A lane set for the selftest: each lane reads one path, and its digest is the
    hash of its id and that path's blob in the commit."""

    def __init__(self, root: Path, lanes: dict[str, tuple[str, str]]) -> None:
        self.root = root
        self.spec = lanes  # id -> (class, path it reads)
        # id -> declared tier, and the ids whose inputs are the whole tree; empty unless a case sets them
        self.tiers: dict[str, str] = {}
        self.opaque: set[str] = set()
        # (rev, decls_from) of every read: the fake's lanes have no declaration to
        # borrow, so the selftest asks which tree each read was told to borrow from.
        self.reads: list[tuple[str, str | None]] = []
        # The revs whose lane set was read as a tree only compared with the judged one.
        self.compared: list[str] = []
        # What `told` answers for a lane (none: the digests decide), and each (rev, lane) digested.
        self.told_by: dict[str, bool] = {}
        self.digested: list[tuple[str, str]] = []
        # What `narrow` answers for a lane (none: it runs whole), and each (base, head) it was asked.
        self.narrowed: dict[str, tuple[tuple[str, str, str], ...]] = {}
        self.narrow_reads: list[tuple[str, str]] = []

    def lanes(self, rev: str, *, decls_from: str | None = None, judged: bool = True) -> list[dict]:
        self.reads.append((rev, decls_from))
        if not judged:
            self.compared.append(rev)
        return [{"id": i, "class": c, "tier": self.tiers.get(i, ""), "opaque": i in self.opaque,
                 "unit": {"name": i, "argv": ["run", i]}}
                for i, (c, _) in self.spec.items()]

    def digest(self, rev: str, lane_id: str, *, decls_from: str | None = None) -> str:
        self.reads.append((rev, decls_from))
        self.digested.append((rev, lane_id))
        path = self.spec[lane_id][1]
        blob = git(self.root, "rev-parse", f"{rev}:{path}", check=False).strip()
        return hashlib.sha256(f"{lane_id}\0{blob}".encode()).hexdigest()

    def told(self, base: str, head: str, lane_id: str) -> bool | None:
        return self.told_by.get(lane_id)

    def explain(self, base: str, head: str, lane_id: str) -> str | None:
        return f"reads {self.spec[lane_id][1]}"

    def narrow(self, base: str, head: str, lane_id: str) -> tuple[tuple[tuple[str, str, str], ...] | None, str]:
        self.narrow_reads.append((base, head))
        tests = self.narrowed.get(lane_id)
        return tests, "the fake narrows it" if tests is not None else "the fake runs it whole"


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: str = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + detail}")
        if not ok:
            failures.append(name)

    def quiet(fn):
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            return fn()

    with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as scratch:
        root = Path(tmp)

        def sh(*args: str) -> str:
            return git(root, "-c", "user.name=t", "-c", "user.email=t@t", "-c",
                       "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args)

        def put(path: str, text: str) -> None:
            target = root / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text, encoding="utf-8")

        def commit(msg: str) -> str:
            sh("add", "-A")
            sh("commit", "-q", "-m", msg)
            return resolve(root, "HEAD")

        lanes = FakeDigest(root, {"A": ("D", "a.txt"), "B": ("E", "b.txt"),
                                  "C1:p": ("D", "c.txt"), "M": ("S", "a.txt")})

        def judge(mode: str, head: str, results: list[tuple[str, object]],
                  reason: str | None = None, log: dict | None = None) -> int:
            path = Path(scratch) / f"results-{next(_SEQ)}.jsonl"
            path.write_text("".join(json.dumps({"name": n, "exit": e}) + "\n" for n, e in results),
                            encoding="utf-8")
            ids = [n for n, _ in results]
            return quiet(lambda: record(root, lanes, mode, head, path, ids, reason, now(), log=log))

        def states(plan: Plan) -> dict[str, str]:
            return {r.id: r.state for r in plan.rows}

        git(root, "init", "-q", "-b", "main")
        for name in ("a.txt", "b.txt", "c.txt", "d.txt"):
            put(name, "0\n")
        base = commit("base")

        # Red when --all is refused on inputs nobody judged.
        plan = make_plan(root, lanes, "all", base, base)
        expect("--all runs without a reason when the store judged none of its inputs",
               not plan.refused and sorted(plan.to_run()) == ["A", "B", "C1:p"], str(plan.to_run()))

        # Red when the base comparison is dropped: every lane would run on every change.
        put("a.txt", "1\n")
        c1 = commit("a moves")
        lanes.reads.clear()
        lanes.compared.clear()
        got = states(make_plan(root, lanes, "changed", base, c1))
        expect("a change owes the lanes whose digest it moved, and no other",
               got == {"A": "run", "B": "unchanged", "C1:p": "unchanged", "M": "deferred"}, str(got))
        # Red when the base is read with its own declaration alone: a base older than a
        # lane's entry would refuse the plan instead of comparing the lane's inputs.
        expect("the base is read with the tip's declaration, the tip with its own",
               (base, c1) in lanes.reads and (c1, None) in lanes.reads
               and all(d in (None, c1) for _, d in lanes.reads)
               and all(r != c1 or d is None for r, d in lanes.reads), str(lanes.reads))
        # Red when the base's lane set is planned as the judged tree's: a lane the tip parts and
        # the base does not would refuse the plan (lane_digest.lanes, `judged`).
        expect("the base's lane set is read as a compared tree, the tip's as the judged one",
               lanes.compared == [base], str(lanes.compared))
        # Red when a lane told unmoved still has a digest made, or one told moved is compared
        # with the base, or a lane nothing is told of is not.
        lanes.told_by = {"B": False, "A": True}
        lanes.digested.clear()
        got = states(make_plan(root, lanes, "changed", base, c1))
        expect("a lane told unmoved is unchanged with no digest; one told moved is not compared",
               got == {"A": "run", "B": "unchanged", "C1:p": "unchanged", "M": "deferred"}
               and all(lane != "B" for _, lane in lanes.digested) and (base, "A") not in lanes.digested
               and (c1, "A") in lanes.digested and (base, "C1:p") in lanes.digested,
               str((got, lanes.digested)))
        lanes.told_by = {}

        # Red when an S lane is planned to run, or a D lane's pass is not reused.
        expect("a pass is recorded", judge("changed", c1, [("A", 0)]) == 0)
        plan = make_plan(root, lanes, "changed", base, c1)
        got = states(plan)
        expect("a lane with a pass at its digest is inherited", got.get("A") == "inherited", str(got))
        line = describe(next(r for r in plan.rows if r.id == "A"))
        expect("an inherited pass names the commit it was judged on", c1[:12] in line, line)

        # Red when the store is keyed by lane or by commit: a verdict on other bytes must
        # not displace this one, and a rebase with equal inputs must find it.
        put("a.txt", "2\n")
        c2 = commit("a moves again")
        expect("a fail at other inputs is recorded and reported", judge("changed", c2, [("A", 1)]) == 1)
        sh("checkout", "-q", "-b", "rebased", base)
        put("d.txt", "unrelated\n")
        commit("an unrelated base change")
        put("a.txt", "1\n")
        c1r = commit("the same a on another base")
        got = states(make_plan(root, lanes, "changed", base, c1r))
        expect("a pass survives a verdict on other bytes and a rebase with equal inputs",
               got.get("A") == "inherited", str(got))

        # Red when a failure is reused, or --only-red reads anything but the current digest.
        sh("checkout", "-q", "main")
        got = states(make_plan(root, lanes, "changed", base, c2))
        expect("a fail at the same digest runs again", got.get("A") == "run", str(got))
        got = states(make_plan(root, lanes, "only-red", base, c2))
        expect("--only-red picks the lane whose latest verdict here failed, and only it",
               got == {"A": "run"}, str(got))
        expect("an unmeasured run is recorded", judge("changed", c2, [("A", None)]) == 1)
        got = states(make_plan(root, lanes, "only-red", base, c2))
        expect("an unmeasured run is no verdict: the fail still stands", got == {"A": "run"}, str(got))
        # Red when a pass at inputs that also failed is read as a repair: the fail would be hidden.
        expect("a pass where the same inputs failed is recorded as a flake, not a repair",
               judge("changed", c2, [("A", 0)]) == 1)
        plan = make_plan(root, lanes, "only-red", base, c2)
        expect("a digest that passed and failed is flaky: shown, and not run again",
               states(plan) == {"A": "flaky"} and plan.to_run() == [] and plan.flaky() == ["A"],
               str(states(plan)))
        got = states(make_plan(root, lanes, "changed", base, c2))
        expect("a changed plan does not inherit a flaky digest", got.get("A") == "flaky", str(got))
        line = describe(next(r for r in make_plan(root, lanes, "changed", base, c2).rows if r.id == "A"))
        expect("a flaky row says so", line.startswith("  flaky      A  passed and failed"), line)
        # Red when a status bx did not take from the lane (a run it ended, a unit it never measured)
        # is read as the lane's fail: a hung machine would make a digest red or flaky.
        cases_rv = [({"exit": 0, "state": "pass"}, "pass"), ({"exit": 3, "state": "fail"}, "fail"),
                    ({"exit": 1}, "fail"), ({"exit": None, "state": "not-measured"}, "unmeasured"),
                    ({"exit": None, "state": "skipped"}, "unmeasured"),
                    ({"exit": 124, "state": "fail", "stopped": "idle"}, "unmeasured"),
                    ({"exit": 0, "state": "pass", "pressure": ["oom_kill on m1"]}, "pass"),
                    ({"exit": True}, "unmeasured")]
        got_rv = [run_verdict(row)[0] for row, _ in cases_rv]
        expect("a unit's verdict is the lane's own exit status, and only that",
               got_rv == [want for _, want in cases_rv], str(got_rv))
        expect("a run bx ended keeps why, and no exit", run_verdict({"exit": 124, "stopped": "quiet"})[1:]
               == (None, "bx ended the run (quiet), not the lane"))
        # Red when `standing` lets the last verdict decide a key that holds both.
        expect("a key's standing is flaky when it holds both verdicts, in either order",
               [standing(v) for v in ([], ["pass"], ["fail", "fail"], ["fail", "pass"], ["pass", "fail"])]
               == [None, "pass", "fail", "flaky", "flaky"])

        # Red when two writers of one digest overwrite each other, or publication replaces.
        digest = lanes.digest(c2, "A")
        before = len(receipts(root, "A", digest))
        rec = {"schema": RECEIPT_FORMAT, "lane": "A", "lane_id": "A", "digest": digest, "verdict": "pass",
               "ended": "z1", "started": "z0", "commit": c2}
        write_receipt(root, rec)
        write_receipt(root, {**rec, "ended": "z2"})
        write_receipt(root, rec)
        expect("two writers of one digest leave two receipts, and a repeat adds none",
               len(receipts(root, "A", digest)) == before + 2, str(len(receipts(root, "A", digest))))

        # Red when a receipt's verdict is taken from what its writer kept and not judged from its
        # run when it is read: a pass of an earlier format, or one an earlier reading wrote as
        # unmeasured, would stand or fall by the code that wrote it.
        early = {**rec, "digest": "e1" * 32, "schema": 1, "exit": 0, "class": "E", "ended": "z3"}
        for case in (early, {**early, "schema": 2, "verdict": "unmeasured", "ended": "z4",
                             "unmeasured_why": "its tests were not judged: a block was cut"},
                     {**early, "verdict": "fail", "exit": 3, "ended": "z5"},
                     {**early, "verdict": "unmeasured", "exit": None, "unmeasured_why": "bx says skipped", "ended": "z6"}):
            write_receipt(root, case)
        got = {r["ended"]: (r["verdict"], r.get("unmeasured_why")) for r in receipts(root, "A", "e1" * 32)}
        expect("a receipt of any format is judged from its run when read, an exit status being the run",
               got == {"z3": ("pass", None), "z4": ("pass", None), "z5": ("fail", None),
                       "z6": ("unmeasured", "bx says skipped")}, str(got))
        sample = {"class": "S", "verdict": "pass", "exit": None, "commit": "0" * 40}
        lacked = judged(root, {**early, "commit": "0" * 40})
        expect("a statistic's sample is read as written, and a pass of a commit this clone lacks is none",
               judged(root, sample) == sample and lacked["verdict"] == "unmeasured"
               and "holds no commit" in str(lacked.get("unread")), str(lacked))
        expect("the format a receipt is written in is not one an earlier reader takes as judged",
               not isinstance(RECEIPT_FORMAT, int))
        target = Path(scratch) / "taken.json"
        target.write_bytes(b"first\n")
        expect("publication never replaces an existing name",
               publish(target, b"second\n") is False and target.read_bytes() == b"first\n")

        # Red when a receipt is trusted without its key: bytes, digest and lane.
        forged = digest_dir(root, "A", digest) / ("0" * 64 + ".json")
        forged.write_bytes(encode({**rec, "verdict": "fail", "ended": "z9"}))
        expect("a receipt whose bytes do not hash to its name is ignored",
               all(r.get("ended") != "z9" for r in quiet(lambda: receipts(root, "A", digest))))
        moved = {**rec, "digest": "f" * 64, "ended": "z8"}
        data = encode(moved)
        (digest_dir(root, "A", digest) / (hashlib.sha256(data).hexdigest() + ".json")).write_bytes(data)
        expect("a receipt filed under another digest is ignored",
               all(r.get("ended") != "z8" for r in quiet(lambda: receipts(root, "A", digest))))
        forged.unlink()
        (digest_dir(root, "A", digest) / (hashlib.sha256(data).hexdigest() + ".json")).unlink()

        # Red when a measurement is read under another kind or key, or a forged one is read.
        measured = {"kind": "explain", "digest": "e" * 64, "recorded_ns": 1, "cases": {}}
        written = write_measure_receipt(root, measured)
        expect("a measurement is read back under its kind and digest",
               measure_receipts(root, "explain", "e" * 64) == [measured], str(written))
        expect("a measurement of one kind is no measurement of another",
               measure_receipts(root, "entities", "e" * 64) == [])
        (written.parent / ("0" * 64 + ".json")).write_bytes(encode({**measured, "recorded_ns": 2}))
        expect("a measurement whose bytes do not hash to its name is ignored",
               quiet(lambda: measure_receipts(root, "explain", "e" * 64)) == [measured])

        # Red when a dirty or untracked checkout gets a receipt.
        put("untracked.txt", "x\n")
        expect("an untracked file in the checkout writes no receipt",
               judge("changed", c2, [("B", 0)]) == 1 and latest_verdict(root, "B", lanes.digest(c2, "B")) is None)
        (root / "untracked.txt").unlink()

        # Red when --all is not refused on judged inputs, or the reason is not kept.
        plan = make_plan(root, lanes, "all", base, c2)
        err = io.StringIO()
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
            print_plan(plan)
        expect("--all is refused when the store already judged these inputs",
               plan.refused and err.getvalue().startswith(REFUSAL_HEAD), err.getvalue())
        plan = make_plan(root, lanes, "all", base, c2, reason="a new toolchain")
        expect("--all with a reason runs every lane but the S lane",
               not plan.refused and sorted(plan.to_run()) == ["A", "B", "C1:p"], str(plan.to_run()))
        judge("all", c2, [("C1:p", 0)], reason="a new toolchain")
        last = latest_verdict(root, "C1:p", lanes.digest(c2, "C1:p"))
        expect("every receipt of a whole run keeps its reason, and its part",
               last is not None and last.get("reason") == "a new toolchain"
               and last.get("lane") == "C1" and last.get("part_or_leg") == "p", str(last))
        sh("checkout", "-q", "-b", "fresh", base)
        put("b.txt", "fresh\n")
        fresh = commit("b moves")

        # Red when a presubmit plan runs a moved postsubmit lane, or stops printing it.
        lanes.tiers = {"A": "presubmit", "B": "postsubmit", "C1:p": "presubmit"}
        plan = make_plan(root, lanes, "changed", base, fresh, tier="presubmit")
        got = states(plan)
        expect("a presubmit plan leaves a moved postsubmit lane to main",
               got == {"A": "unchanged", "B": "postsubmit", "C1:p": "unchanged", "M": "deferred"}
               and plan.to_run() == [], str(got))
        line = describe(next(r for r in plan.rows if r.id == "B"))
        expect("a postsubmit row says where it is judged", line.startswith("  postsubmit B  "), line)
        # Red when the tier filter drops a moved presubmit lane, or a plan of every tier filters.
        lanes.tiers["B"] = "presubmit"
        got = states(make_plan(root, lanes, "changed", base, fresh, tier="presubmit"))
        expect("a presubmit plan runs a moved presubmit lane", got.get("B") == "run", str(got))
        lanes.tiers["B"] = "postsubmit"
        got = states(make_plan(root, lanes, "changed", base, fresh, tier="postsubmit"))
        expect("a postsubmit plan runs every tier", got.get("B") == "run", str(got))
        # Red when a presubmit plan guesses a tier that is missing, or runs an opaque lane.
        for tiers, opaque, what in (({"A": "presubmit", "B": "", "C1:p": "presubmit"}, set(), "no tier"),
                                    ({"A": "presubmit", "B": "presubmit", "C1:p": "presubmit"}, {"B"}, "opaque")):
            lanes.tiers, lanes.opaque = tiers, opaque
            try:
                make_plan(root, lanes, "changed", base, fresh, tier="presubmit")
                said = ""
            except LedgerError as exc:
                said = str(exc)
            expect(f"a presubmit plan refuses a lane of {what}", said.startswith("lane B "), said)
        lanes.tiers, lanes.opaque = {}, set()

        # Red when the units carry a lane not asked for, or an S lane.
        units = quiet(lambda: units_for_root(root, lanes, fresh, ["B"]))
        expect("the units are the lanes asked for, by their plan lines",
               units == [{"name": "B", "argv": ["run", "B"]}], str(units))
        try:
            units_for_root(root, lanes, fresh, ["M"])
            refused_s = False
        except LedgerError:
            refused_s = True
        expect("an S lane has no unit here", refused_s)
        # Red when a narrowed unit loses its filters, an unmoved unit (no filters) or a unit that
        # runs whole is narrowed, or the change is read from another commit than the merge base.
        lanes.narrowed = {"B": (("core", "mods", "files::t::"), ("core", "it", "")), "A": ()}
        # The base is given as a ref, which only the merge base turns into the commit read.
        units = quiet(lambda: units_for_root(root, lanes, fresh, ["B", "A", "C1:p"], f"{base}^{{commit}}"))
        expect("a narrowed unit carries a --tests for each filter, and the others run whole",
               units == [{"name": "B", "argv": ["run", "B", "--tests", "core|mods|files::t::", "--tests", "core|it|"]},
                         {"name": "A", "argv": ["run", "A"]}, {"name": "C1:p", "argv": ["run", "C1:p"]}]
               and lanes.narrow_reads[0] == (merge_base(root, base, fresh), resolve(root, fresh)),
               str((units, lanes.narrow_reads)))
        expect("the narrowings say each unit's filters or that it runs whole",
               {k: v[0] for k, v in quiet(lambda: narrowings(root, lanes, base, fresh, ["B", "A"])).items()}
               == {"B": (("core", "mods", "files::t::"), ("core", "it", "")), "A": None})
        # Red when a run at a commit bx wrote out is refused for this checkout's sake, or one of another
        # commit, or of two, is recorded as this one's.
        at_file = Path(scratch) / "at.jsonl"

        def judged_at(*commits: str | None) -> int:
            at_file.write_text("".join(json.dumps({"name": n, "exit": 0, **({"commit": c} if c else {})}) + "\n"
                                       for n, c in zip("AB", commits)), encoding="utf-8")
            return quiet(lambda: record(root, lanes, "changed", base, at_file, ["A", "B"][:len(commits)], None, now(),
                                        log=log_of_at))

        log_of_at = keep_log(root, at_file) if at_file.write_text("x\n", encoding="utf-8") else None
        expect("a run of a commit bx wrote out is that commit's, whatever is checked out",
               resolve(root, "HEAD") != base and judged_at(base) == 0 and judged_at(base, base) == 0)
        expect("a run that names another commit, or none of its own, is not",
               [judged_at(fresh), judged_at(base, fresh), judged_at(base, None), judged_at(None)] == [1, 1, 1, 1])
        # Red when a narrowed pass stands without a pass at the digest it was narrowed from, when it
        # stops standing on one, when a chain that comes back to its own digest stands, or when a
        # narrowed failure is read as anything but a failure.
        moved = lanes.narrowed["B"]
        from_b = narrowed_from(root, lanes, base, fresh, ["B", "A"])
        expect("a narrowed unit's base is its digest at the merge base, read with head's declaration",
               from_b == {"B": (lanes.digest(merge_base(root, base, fresh), "B"), moved)}
               and (merge_base(root, base, fresh), resolve(root, fresh)) in lanes.reads, str(from_b))
        n_rows = Path(scratch) / "narrowed.jsonl"
        n_rows.write_text(json.dumps({"name": "N", "exit": 0}) + "\n", encoding="utf-8")
        lanes.spec["N"] = ("D", "d.txt")
        d_head = lanes.digest(fresh, "N")
        orphan = "ab" * 32
        rc_orphan = quiet(lambda: record(root, lanes, "changed", fresh, n_rows, ["N"], None, now(),
                                         narrowed={"N": (orphan, moved)}))
        read = receipts(root, "N", d_head)
        expect("a narrowed pass with no pass at its base is no verdict, and the run says so",
               rc_orphan == 1 and [r["verdict"] for r in read] == ["unmeasured"]
               and read[0]["narrowed"] == {"from": orphan, "tests": [list(t) for t in moved]}
               and orphan[:12] in read[0]["unmeasured_why"], str((rc_orphan, read)))
        whole = {"schema": RECEIPT_FORMAT, "lane": "N", "lane_id": "N", "digest": orphan, "verdict": "pass",
                 "recorded_ns": 1, "ended": "w", "commit": base}
        write_receipt(root, whole)
        expect("a narrowed pass stands once a pass stands at its base",
               [r["verdict"] for r in receipts(root, "N", d_head)] == ["pass"]
               and standing(verdicts_of(receipts(root, "N", d_head))) == "pass")
        write_receipt(root, {**whole, "verdict": "fail", "recorded_ns": 2})
        expect("a narrowed pass stops standing when its base is no longer a pass",
               [r["verdict"] for r in receipts(root, "N", d_head)] == ["unmeasured"])
        loop_a, loop_b = "cd" * 32, "ef" * 32
        for here, there in ((loop_a, loop_b), (loop_b, loop_a)):
            write_receipt(root, {**whole, "digest": here, "recorded_ns": 3,
                                 "narrowed": {"from": there, "tests": [["core", "it", ""]]}})
        expect("a chain of narrowed passes that comes back to its own digest stands on nothing",
               [r["verdict"] for r in receipts(root, "N", loop_a)] == ["unmeasured"])
        failing = {**whole, "digest": "12" * 32, "verdict": "fail", "recorded_ns": 4,
                   "narrowed": {"from": orphan, "tests": [["core", "it", ""]]}}
        write_receipt(root, failing)
        expect("a narrowed failure is a failure", [r["verdict"] for r in receipts(root, "N", "12" * 32)] == ["fail"])
        del lanes.spec["N"]
        lanes.narrowed, lanes.narrow_reads = {}, []

        # Red when the round's verification is not read from the receipts.
        judge("changed", fresh, [("B", 0)])
        lines = summary_lines(root, lanes, base, fresh)
        expect("the round's verification names lane, digest, verdict and executor class",
               lines == [f"B {lanes.digest(fresh, 'B')} pass author"], str(lines))

        # Red when a quarantined lane blocks a landing, stops running, or is held past its expiry.
        sh("checkout", "-q", "-b", "held", fresh)
        put("c.txt", "held\n")
        put(quarantine_gate.QUARANTINE, json.dumps({"about": "selftest", "entries": [
            {"lane": "C1", "scope": "lane", "why": "the selftest's flake", "flake": "-",
             "debt": "debt-1", "declared": "2026-12-01", "expires": "2026-12-31"}]}))
        held = commit("c moves under a quarantine")
        on, after = datetime.date(2026, 12, 5), datetime.date(2027, 1, 1)
        plan = make_plan(root, lanes, "changed", base, held, today=on)
        row = next(r for r in plan.rows if r.id == "C1:p")
        expect("a quarantined lane its change moved still runs, and says what holds it",
               row.state == "run" and "C1:p" in plan.to_run()
               and "quarantined by the entry of C1 at every digest (debt debt-1), expires 2026-12-31"
               in describe(row), describe(row))
        path = Path(scratch) / "held.jsonl"
        path.write_text(json.dumps({"name": "C1:p", "exit": 1}) + "\n", encoding="utf-8")
        rc = quiet(lambda: record(root, lanes, "changed", held, path, ["C1:p"], None, now(), today=on))
        expect("a quarantined lane's failure is recorded and blocks nothing",
               rc == 0 and (latest_verdict(root, "C1:p", lanes.digest(held, "C1:p")) or {}).get("verdict") == "fail",
               str(rc))
        plan = make_plan(root, lanes, "changed", base, held, today=on)
        row = next(r for r in plan.rows if r.id == "C1:p")
        expect("a quarantined lane that failed at these inputs is shown and not run again",
               row.state == "quarantined" and plan.to_run() == [] and plan.flaky() == []
               and describe(row).startswith("  quarantined C1:p  failed at digest"), describe(row))
        got = states(make_plan(root, lanes, "only-red", base, held, today=on))
        expect("--only-red runs a quarantined red", got.get("C1:p") == "run", str(got))
        row = next(r for r in make_plan(root, lanes, "changed", base, held, today=after).rows
                   if r.id == "C1:p")
        expect("an entry past its expiry holds nothing", row.state == "run" and row.quarantine is None,
               row.state)
        rc = quiet(lambda: record(root, lanes, "changed", held, path, ["C1:p"], None, now(), today=after))
        expect("past its expiry the lane's failure blocks again", rc == 1, str(rc))

        # Red when the red lanes of a tree are not its own file's rows, or a tree without the file
        # or with one that does not read is not read as no row.
        red_row = {"lane": "C1:p", "digest": lanes.digest(held, "C1:p"), "tip": held, "culprit": None,
                   "since": "2026-12-05"}
        sh("checkout", "-q", "-b", "red", held)
        put(red_lanes.RED_LANES, red_lanes.closed(None, red_row))
        closed_at = commit("C1:p is red")
        put(red_lanes.RED_LANES, "{")
        broken = commit("the red lanes file does not read")
        got = [red_at(root, closed_at), red_at(root, held), quiet(lambda: red_at(root, broken))]
        expect("a tree's red lanes are its file's rows", got == [[red_row], [], []], str(got))
        sh("checkout", "-q", "held")

        # Red when a log that is not there is kept, a kept log is not its bytes by their hash, or
        # the receipt drops the log the run kept.
        expect("no file, no log", keep_log(root, Path(scratch) / "none.log") is None)
        run_log = Path(scratch) / "run.log"
        run_log.write_bytes(b"the lane's output\n")
        kept = keep_log(root, run_log)
        log_sha = hashlib.sha256(b"the lane's output\n").hexdigest()
        expect("a log is kept by its hash", kept == {"sha256": log_sha, "ref": f"{LOGS_DIR}/{log_sha}.log"}
               and (store_root(root) / LOGS_DIR / f"{log_sha}.log").read_bytes() == b"the lane's output\n",
               str(kept))
        path.write_text(json.dumps({"name": "A", "exit": 0}) + "\n", encoding="utf-8")
        quiet(lambda: record(root, lanes, "changed", held, path, ["A"], None, now(), log=kept, today=on))
        rec = latest_verdict(root, "A", lanes.digest(held, "A")) or {}
        expect("a receipt names the log its run kept",
               (rec.get("log_sha256"), rec.get("log_ref")) == (log_sha, f"{LOGS_DIR}/{log_sha}.log"), str(rec))
        # Red when the logs a commit's receipts keep are not found from the commit, or a commit no
        # receipt names is given another's.
        held_logs = kept_logs(root, resolve(root, held))
        expect("a commit's receipts give the logs their runs kept, and a commit none names gives none",
               store_root(root) / LOGS_DIR / f"{log_sha}.log" in held_logs and kept_logs(root, "0" * 40) == [],
               str(held_logs))

        # Red when a pass whose log kept part of the tests it ran stands as a pass: nothing compared
        # those tests with the record, and a pass would not run again to be compared.
        path.write_text(json.dumps({"name": "B", "exit": 0}) + "\n", encoding="utf-8")
        cut_log = Path(scratch) / "cut.log"
        cut_log.write_text("[pass 0] B on h, 1.0s\n    | test-sets ran: C1x l :: p|t|a\n"
                           "    | [... 9 byte(s) of output left out; none of their lines says a verdict ...]\n",
                           encoding="utf-8")
        rc = quiet(lambda: record(root, lanes, "changed", held, path, ["B"], None, now(), today=on,
                                  log=keep_log(root, cut_log)))
        rec = (receipts(root, "B", lanes.digest(held, "B")) or [{}])[-1]
        expect("a pass whose tests were not judged is refused and written as no verdict",
               rc == 1 and rec.get("verdict") == "unmeasured" and rec.get("exit") == 0
               and "C1x" in str(rec.get("unmeasured_why")), str((rc, rec)))

        # Red when a plan's steps are not kept as said, a word of another shape is taken, or a
        # kept time whose bytes were changed is read back.
        steps = plan_steps(["tree=0.5", "ledger plan=12.25", "shapes=3"])
        kept_plan = keep_plan_time(root, held, "changed", "presubmit", steps, "2026-12-05T00:00:00Z", 1)
        keep_plan_time(root, held, "changed", "presubmit", plan_steps(["ledger plan=2"]), "2026-12-05T01:00:00Z", 2)
        bad_words = []
        for word in ("tree", "=1", "x=-1", "x=nan", "x=y"):
            try:
                plan_steps([word])
            except ValueError:
                continue
            bad_words.append(word)
        times = plan_times(root)
        expect("a plan's time is kept by step and read back in the order made",
               steps == {"tree": 0.5, "ledger plan": 12.25, "shapes": 3.0} and not bad_words
               and [t["seconds"] for t in times] == [15.75, 2.0] and times[0]["head"] == held,
               (steps, bad_words, times))
        kept_plan.chmod(0o644)
        kept_plan.write_bytes(kept_plan.read_bytes().replace(b"15.75", b"1.75"))
        expect("a kept plan time whose bytes changed is not read", [t["seconds"] for t in plan_times(root)] == [2.0])

        # Red when a lane whose legs no record holds is read as verified by its base or a pass, a
        # label with an expansion or a row of another layer is taken for a record of it, or a lane
        # whose every label a record or a pending file holds is still run for it.
        sh("checkout", "-q", "-b", "records", base)
        put(RUNCI, "layer_b() {\n    _runci_leg one -- _runci_guarded_test 'B one' cargo test -p x\n"
                   "    _runci_guarded_test \"B $part\" cargo test -p y\n    _b_more\n"
                   "    _runci_guarded_test \\\n        B3 cargo test -p w\n}\n"
                   "_b_more() {\n    if true; then _runci_guarded_test B2 cargo test -p z; fi\n}\n"
                   "run_layer B layer_b || overall=1\n")
        put(f"{TEST_SETS}/B.txt", '"B2 :: z|lib|t" = ""\n"B3 :: w|lib|t" = ""\n')
        put(f"{TEST_SETS}/C1.txt", '"B one :: x|lib|t" = ""\n')
        expect("a label with an expansion is held by a row of any value of it, and no other label is",
               [bool(label_pattern(w).match(h)) for w, h in (("B $part", "B x"), ("B $part", "B "), ("B $part", "Bx"),
                                                              ("C ${a[i]} on ${b%-x}", "C 1 on 2"), ("L ($leg)", "L (k)"),
                                                              ("t.$1", "t.m"), ("B one", "B one"), ("B one", "B onex"),
                                                              ('a"b', "a%22b"))]
               == [True, False, False, True, True, True, True, False, True])
        bare = commit("B's legs, one of them recorded")
        plan = make_plan(root, lanes, "changed", base, bare)
        row = next(r for r in plan.rows if r.id == "B")
        expect("a lane with a leg no record holds runs, its base and its pass notwithstanding",
               unrecorded_at(root, bare) == {"B": ["B $part", "B one"]} and row.state == "run"
               and row.unrecorded == ["B $part", "B one"] and "B one" in describe(row)
               and states(plan)["A"] == "unchanged",
               str((unrecorded_at(root, bare), states(plan), describe(row))))
        # Red when a pass of a layer with a guarded leg stands with no block of its tests: the run
        # kept no log, or its report holds no output of the unit (bx without --show-passing) or
        # no closing line of the layer; or when the block closed whole is not read as one.
        report = Path(scratch) / "report.log"
        for said, text in (("no output of it", "[pass 0] A on h, 1.0s\n"),
                           ("no closing line", "[pass 0] B on h, 1.0s\n    | Layer B pass\n"
                                               + "".join(f"    | {line}\n" for line in
                                                         test_legs.ran_lines("C1", {}).splitlines()))):
            report.write_text(text, encoding="utf-8")
            rc = judge("changed", bare, [("B", 0)], log=keep_log(root, report))
            rec = (receipts(root, "B", lanes.digest(bare, "B")) or [{}])[-1]
            expect(f"a pass whose report holds {said} of its layer is no verdict",
                   rc == 1 and rec.get("verdict") == "unmeasured" and said in str(rec.get("unmeasured_why")),
                   str((rc, rec)))
        rc = judge("changed", bare, [("B", 0)])
        rec = (receipts(root, "B", lanes.digest(bare, "B")) or [{}])[-1]
        expect("a pass of a guarded layer whose run kept no log is no verdict",
               rc == 1 and rec.get("verdict") == "unmeasured" and "kept no log" in str(rec.get("unmeasured_why")),
               str((rc, rec)))
        rc = judge("changed", bare, [("A", 0)])
        expect("a pass of a layer with no guarded leg needs no block",
               rc == 0 and (receipts(root, "A", lanes.digest(bare, "A")) or [{}])[-1].get("verdict") == "pass")
        report.write_text("[pass 0] B on h, 1.0s\n"
                          + "".join(f"    | {line}\n" for line in test_legs.ran_lines("B", {}).splitlines()),
                          encoding="utf-8")
        expect("a pass at the lane's digest is not a record of its legs",
               judge("changed", bare, [("B", 0)], log=keep_log(root, report)) == 0
               and states(make_plan(root, lanes, "changed", base, bare))["B"] == "run")
        expect("a layer reaches a guarded leg through the functions it names, an expanded label too",
               guarded_layers(sh("show", f"{bare}:{RUNCI}")) == {"B"}
               and layer_legs(sh("show", f"{bare}:{RUNCI}"))["B"] == {"B one", "B $part", "B2", "B3"},
               str(layer_legs(sh("show", f"{bare}:{RUNCI}"))))
        # Red when a pass of a guarded layer is read by what its writer judged and not by the code
        # that reads it: a run whose kept log shows the layer's closed block is a pass whatever its
        # receipt says, one that kept no log or a log that is not its name's bytes is none.
        closed = keep_log(root, report)
        of_b = {"lane": "B", "lane_id": "B", "class": "E", "digest": "e2" * 32, "commit": bare, "exit": 0}
        forged_log = Path(scratch) / "forged.log"
        forged_log.write_text("[pass 0] B on h, 1.0s\n", encoding="utf-8")
        forged = keep_log(root, forged_log)
        forged_path = store_root(root) / forged["ref"]
        forged_path.chmod(0o644)
        forged_path.write_bytes(report.read_bytes())
        reads = [judged(root, {**of_b, "schema": 2, "verdict": "unmeasured", "log_ref": closed["ref"],
                               "unmeasured_why": "its tests were not judged: no block"}),
                 judged(root, {**of_b, "schema": 1, "verdict": "pass"}),
                 judged(root, {**of_b, "schema": RECEIPT_FORMAT, "verdict": "pass", "log_ref": forged["ref"]}),
                 judged(root, {**of_b, "schema": RECEIPT_FORMAT, "verdict": "pass",
                               "log_ref": f"{LOGS_DIR}/{'0' * 64}.log"})]
        expect("a guarded layer's pass is judged from its kept log by the reading code, whatever was kept",
               [r["verdict"] for r in reads] == ["pass", "unmeasured", "unmeasured", "unmeasured"]
               and reads[0].get("unread") is None and "kept no log" in str(reads[1].get("unread"))
               and "not the bytes" in str(reads[2].get("unread")) and "cannot be read" in str(reads[3].get("unread")),
               str(reads))
        write_receipt(root, {**of_b, "digest": "e3" * 32, "schema": RECEIPT_FORMAT, "verdict": "pass",
                             "recorded_ns": recorded_ns(), "ended": "newest"})
        last = line_verdict(root, "B", bare) or {}
        expect("what a line last said of a lane is judged as every receipt is",
               last.get("verdict") == "pass" and last.get("digest") != "e3" * 32, str(last))
        put(f"{TEST_SETS}/pending/B.0123456789ab.txt", '"B one :: x|lib|t" = ""\n"B x :: y|lib|t" = ""\n')
        filed = commit("B's other leg pended")
        got = states(make_plan(root, lanes, "changed", base, filed))
        expect("a lane whose every leg a record or a pending file holds is planned by its digest",
               got["B"] == "unchanged" and unrecorded_at(root, filed) == {}, str(got))
        sh("checkout", "-q", "held")

        # Red when the adapter lets the module's error through: the plan command would
        # die with a traceback instead of exit 2 and the module's sentence.
        try:
            LaneDigest(root).lanes(base)
            unreadable = "read"
        except LedgerError as exc:
            unreadable = str(exc)
        expect("a tree the lane module cannot read is a LedgerError",
               "run-ci.sh" in unreadable, unreadable)

    with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as scratch:
        root = Path(tmp)

        def sh2(*args: str) -> str:
            return git(root, "-c", "user.name=t", "-c", "user.email=t@t", "-c",
                       "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args)

        def commit2(path: str, text: str) -> str:
            (root / path).write_text(text, encoding="utf-8")
            sh2("add", "-A")
            sh2("commit", "-q", "-m", path)
            return resolve(root, "HEAD")

        git(root, "init", "-q", "-b", "main")
        for name in ("r.txt", "n.txt", "s.txt", "p.txt"):
            (root / name).write_text("0\n", encoding="utf-8")
        sh2("add", "-A")
        sh2("commit", "-q", "-m", "base")
        line_base = resolve(root, "HEAD")
        red_lanes_ = FakeDigest(root, {"R": ("D", "r.txt"), "N": ("D", "n.txt"), "S": ("D", "s.txt"),
                                       "P": ("D", "p.txt")})

        def judge2(head: str, results: list[tuple[str, object]]) -> int:
            path = Path(scratch) / f"results-{next(_SEQ)}.jsonl"
            path.write_text("".join(json.dumps({"name": n, "exit": e}) + "\n" for n, e in results),
                            encoding="utf-8")
            return quiet(lambda: record(root, red_lanes_, "changed", head, path, [n for n, _ in results], None,
                                        now()))

        commit2("r.txt", "1\n")
        commit2("p.txt", "1\n")
        on_line = resolve(root, "HEAD")
        judge2(on_line, [("R", 1), ("P", 0)])
        sh2("checkout", "-q", "-b", "side", line_base)
        side = commit2("s.txt", "1\n")
        judge2(side, [("S", 1)])
        sh2("checkout", "-q", "main")
        sh2("merge", "-q", "--no-ff", "--no-edit", "side")
        commit2("r.txt", "2\n")
        repaired = commit2("p.txt", "2\n")
        got = {r.id: r.state for r in make_plan(root, red_lanes_, "only-red", line_base, repaired).rows}
        # Red when --only-red reads the current digest alone: the repair moved R's digest, R would
        # drop out, and the plan would say every red lane passes with R never judged again.
        expect("--only-red follows a red lane the repair moved to its new digest", got.get("R") == "run", str(got))
        # Red when a lane the line judged and a later commit moved is left out: its pass was at
        # inputs the branch no longer has.
        expect("--only-red runs a lane judged on the line whose digest moved since", got.get("P") == "run", str(got))
        # Red when a lane never judged on the line is called red, or a fail of a merged side branch
        # judged before the merge is not on the line.
        expect("--only-red leaves out a lane never judged; a merged side's fail is on the line",
               "N" not in got and got.get("S") == "run", str(got))
        said = describe(next(r for r in make_plan(root, red_lanes_, "only-red", line_base, repaired).rows
                             if r.id == "R"))
        expect("--only-red names the verdict and commit a lane was last judged on at other inputs",
               f"judged it fail on {on_line[:12]}" in said, said)
        judge2(repaired, [("R", 0), ("P", 0)])
        got = {r.id: r.state for r in make_plan(root, red_lanes_, "only-red", line_base, repaired).rows}
        expect("a pass at the new digest clears it; a fail at unmoved inputs stands", got == {"S": "run"}, str(got))
        sh2("checkout", "-q", "-b", "other", line_base)
        other = commit2("n.txt", "1\n")
        judge2(other, [("N", 1)])
        sh2("checkout", "-q", "main")
        got = {r.id: r.state for r in make_plan(root, red_lanes_, "only-red", line_base, repaired).rows}
        # Red when a fail on a branch the head does not contain is read as this line's.
        expect("a fail on another line is not this line's", "N" not in got, str(got))
        write_receipt(root, {"schema": SCHEMA, "lane_id": "Q:1", "digest": "cd" * 32, "verdict": "fail",
                             "commit": repaired, "recorded_ns": recorded_ns()})
        said_err = io.StringIO()
        with contextlib.redirect_stderr(said_err):
            other_part, own_part = line_verdict(root, "Q:2", repaired), line_verdict(root, "Q:1", repaired)
        # Red when a part of a parted lane takes another part's verdict, or reads it as a broken
        # receipt: the parts share their lane's directory.
        expect("a part's line verdict is its own, and a sibling part's receipt is no warning",
               other_part is None and own_part is not None and own_part["lane_id"] == "Q:1"
               and said_err.getvalue() == "", str((other_part, said_err.getvalue())))

        # The store of build shapes (docs/design/verify-incremental.md, 5).
        shape_digest = "ab" * 32
        expect("a key with no shape receipt holds none", shape_receipts(root, shape_digest) == [])
        rec = {"schema": SCHEMA, "unit": "shape", "name": "check:x:00000000", "digest": shape_digest,
               "verdict": "fail", "exit": 101, "commit": repaired, "recorded_ns": recorded_ns()}
        write_shape_receipt(root, rec)
        write_shape_receipt(root, {**rec, "verdict": "pass", "exit": 0, "recorded_ns": recorded_ns()})
        held = shape_receipts(root, shape_digest)
        # Red when a shape's receipt is filed under a lane's directory, or read back out of order.
        expect("a shape's receipts are kept by its key, oldest first",
               [r["verdict"] for r in held] == ["fail", "pass"]
               and (store_root(root) / SHAPES_DIR / shape_digest[:2] / shape_digest).is_dir(), str(held))
        expect("a shape key that passed and failed is flaky", standing(verdicts_of(held)) == "flaky")
        stray = shape_dir(root, "cd" * 32) / "bad.json"
        stray.parent.mkdir(parents=True, exist_ok=True)
        stray.write_bytes(encode({**rec, "digest": "cd" * 32}))
        # Red when a receipt whose bytes are not its name is read.
        expect("a shape receipt whose bytes are not its name is ignored",
               quiet(lambda: shape_receipts(root, "cd" * 32)) == [])
    # Red when a part of a held lane runs, or a lane a held name only begins with is dropped.
    expect("--keep-going leaves out every part of a held lane and nothing else",
           ids_without(["C1h:1", "C1h:2", "C1hx", "A5"], ["C1h", "Z9"]) == ["C1hx", "A5"],
           str(ids_without(["C1h:1", "C1h:2", "C1hx", "A5"], ["C1h", "Z9"])))
    # The class verify-once's bx calls wait in the fleet's queue as (bx RFC 0046, 4).
    plan_exit = ("if [[ $plan_only -eq 1 || $check_only -eq 1 ]]; then\n    exit 1\nfi\n")
    good = plan_exit + "export BX_CLASS=land\nbash scripts/preflight-shapes.sh --lanes \"$ids\"\n\"$bx_bin\" --checks ci\n"
    expect("a run that sets the land class after the plan's exit and before bx is sound",
           land_class_problems(good) == [], str(land_class_problems(good)))
    # Red when a run's bx call waits as interactive work: no class is set.
    expect("a run that sets no class is refused",
           land_class_problems(plan_exit + "\"$bx_bin\" --checks ci\n") != [])
    # Red when a plan a person only reads is charged as landing work.
    expect("a class set before the plan's exit is refused",
           land_class_problems("export BX_CLASS=land\n" + plan_exit + "\"$bx_bin\" --checks ci\n") != [])
    # Red when the shapes compile before the class is set, or a later line sets another class.
    expect("a bx call before the class is set is refused",
           land_class_problems(plan_exit + "bash scripts/preflight-shapes.sh --lanes x\nexport BX_CLASS=land\n") != [])
    expect("a second class is refused",
           land_class_problems(good + "BX_CLASS=interactive \"$bx_bin\" --checks ci\n") != [])
    said = land_class_problems((REPO_ROOT / "scripts/verify-once.sh").read_text(encoding="utf-8"))
    expect("scripts/verify-once.sh runs its bx calls as landing work, and its plan as none", said == [], str(said))
    shapes_text = (REPO_ROOT / "scripts/preflight-shapes.sh").read_text(encoding="utf-8")
    # Red when the shapes' call sets a class of its own and does not take verify-once's.
    expect("scripts/preflight-shapes.sh takes its caller's class", "BX_CLASS" not in shapes_text)
    print(f"gate-ledger selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def narrowed_unit(unit: dict, tests: tuple[tuple[str, str, str], ...]) -> dict:
    """`unit` run for the tests `tests` names only: its argv and a `--tests` for each filter,
    which `runci_plan.py --layer` hands the lane's guarded legs."""
    out = dict(unit)
    out["argv"] = [*unit["argv"], *(word for t in tests for word in ("--tests", "|".join(t)))]
    return out


def narrowings(root: Path, provider, base: str, head: str,
               ids: list[str]) -> dict[str, tuple[tuple[tuple[str, str, str], ...] | None, str]]:
    """{lane id: (its filters, or None where it runs whole; why)}, of the change from the merge
    base of `base` and `head` to `head`. A unit the change does not move runs whole: it is to
    run for another reason (no pass at its digest), which no narrowing answers."""
    head = resolve(root, head)
    since = merge_base(root, base, head)
    out: dict[str, tuple[tuple[tuple[str, str, str], ...] | None, str]] = {}
    for lane_id in ids:
        tests, why = provider.narrow(since, head, lane_id)
        out[lane_id] = (tests, why) if tests else (None, why)
    return out


def narrowed_from(root: Path, provider, base: str, head: str,
                  ids: list[str]) -> dict[str, tuple[str, tuple[tuple[str, str, str], ...]]]:
    """{lane id: (its digest at the merge base, its filters)} of each unit of `ids` the change
    narrows (`narrowings`): the base digest is read with head's declaration, as `lane_digest.narrow`
    compared the two."""
    head = resolve(root, head)
    since = merge_base(root, base, head)
    return {lane_id: (provider.digest(since, lane_id, decls_from=head), tests)
            for lane_id, (tests, _) in narrowings(root, provider, base, head, ids).items() if tests}


def units_for_root(root: Path, provider, head: str, ids: list[str], narrow_base: str | None = None) -> list[dict]:
    """The plan lines of the lanes `ids`, each narrowed to the tests the change from `narrow_base`
    moves when it is given (`narrowings`); what each runs is said on stderr."""
    lanes = lane_table(provider, resolve(root, head))
    narrow = narrowings(root, provider, narrow_base, head, ids) if narrow_base is not None else {}
    out = []
    for lane_id in ids:
        lane = lanes.get(lane_id)
        if lane is None:
            raise LedgerError(f"no lane {lane_id} in the lane set at {head}")
        if lane["class"] == "S":
            raise LedgerError(f"lane {lane_id} is class S: it is never judged here")
        unit = dict(lane["unit"])
        tests, why = narrow.get(lane_id, (None, ""))
        if tests:
            unit = narrowed_unit(unit, tests)
            print(f"gate-ledger: {lane_id}: narrowed to {len(tests)} test filter(s)", file=sys.stderr)
        elif lane_id in narrow:
            print(f"gate-ledger: {lane_id}: runs whole ({why})", file=sys.stderr)
        out.append(unit)
    return out


# ---------------------------------------------------------------------------
# main
# ---------------------------------------------------------------------------


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--selftest", action="store_true")
    sub = parser.add_subparsers(dest="cmd")
    p = sub.add_parser("plan")
    p.add_argument("--mode", choices=MODES, default="changed")
    p.add_argument("--base", default="origin/main")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--reason")
    p.add_argument("--tier", choices=TIERS,
                   help="presubmit: run only the presubmit lanes; postsubmit or none: every tier")
    p.add_argument("--ids-out", help="write the ids of the lanes to run here, comma-separated")
    p.add_argument("--flaky-out", help="write the ids of the flaky lanes here, comma-separated")
    p = sub.add_parser("units")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--ids", required=True)
    p.add_argument("--narrow-base", metavar="REF",
                   help="narrow each unit to the tests the change from REF's merge base moves")
    p = sub.add_parser("narrowings")
    p.add_argument("--base", default="origin/main")
    p.add_argument("--head", default="HEAD")
    p.add_argument("--ids", required=True)
    p = sub.add_parser("record")
    p.add_argument("--mode", choices=MODES, required=True)
    p.add_argument("--head", default="HEAD")
    p.add_argument("--results", required=True)
    p.add_argument("--ids", required=True)
    p.add_argument("--reason")
    p.add_argument("--started", default="")
    p.add_argument("--log", type=Path, help="the run's log: kept in the store, named by every receipt")
    p.add_argument("--narrow-base", metavar="REF",
                   help="the units ran only the tests the change from the merge base with REF moves "
                        "(narrowed_from): their receipts say so, and a pass stands on one there")
    p = sub.add_parser("without")
    p.add_argument("--ids", required=True, help="the lane ids, comma-separated")
    p.add_argument("--held", required=True, help="the lanes to leave out, comma-separated")
    p = sub.add_parser("plan-time")
    p.add_argument("--head", required=True)
    p.add_argument("--mode", choices=MODES, required=True)
    p.add_argument("--tier", choices=TIERS)
    p.add_argument("steps", nargs="+", help="<step>=<seconds>, one a word")
    p = sub.add_parser("summary")
    p.add_argument("--base", default="origin/main")
    p.add_argument("--head", default="HEAD")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    try:
        if args.cmd is None:
            parser.print_help()
            return 2
        provider = LaneDigest(REPO_ROOT)
        if args.cmd == "plan":
            if args.reason and args.mode != "all":
                raise LedgerError("--reason is the reason of a whole run, given with --mode all")
            started = time.monotonic()
            plan = make_plan(REPO_ROOT, provider, args.mode, args.base, args.head, args.reason,
                             tier=args.tier)
            planned = time.monotonic()
            print_plan(plan, provider)
            provider.keep()
            print(f"gate-ledger: plan made in {planned - started:.1f} s, printed with its explanations "
                  f"in {time.monotonic() - planned:.1f} s\n{provider.report()}", file=sys.stderr)
            if plan.refused:
                return 3
            if args.ids_out:
                Path(args.ids_out).write_text(",".join(plan.to_run()), encoding="utf-8")
            if args.flaky_out:
                Path(args.flaky_out).write_text(",".join(plan.flaky()), encoding="utf-8")
            return 1 if plan.to_run() else (4 if plan.flaky() else 0)
        if args.cmd == "without":
            print(",".join(ids_without([i for i in args.ids.split(",") if i],
                                       [h for h in args.held.split(",") if h])))
            return 0
        if args.cmd == "plan-time":
            try:
                steps = plan_steps(args.steps)
            except ValueError as exc:
                raise LedgerError(str(exc)) from exc
            keep_plan_time(REPO_ROOT, resolve(REPO_ROOT, args.head), args.mode, args.tier, steps, now(),
                           recorded_ns())
            return 0
        if args.cmd == "units":
            ids = [i for i in args.ids.split(",") if i]
            for unit in units_for_root(REPO_ROOT, provider, args.head, ids, args.narrow_base):
                print(json.dumps(unit, separators=(",", ":")))
            return 0
        if args.cmd == "narrowings":
            ids = [i for i in args.ids.split(",") if i]
            for lane_id, (tests, why) in narrowings(REPO_ROOT, provider, args.base, args.head, ids).items():
                if tests:
                    for t in tests:
                        print(f"{lane_id}: {'|'.join(t)}")
                else:
                    print(f"{lane_id}: whole ({why})")
            return 0
        if args.cmd == "record":
            ids = [i for i in args.ids.split(",") if i]
            kept = keep_log(REPO_ROOT, args.log) if args.log is not None else None
            if args.log is not None and kept is None:
                print(f"gate-ledger: no log at {args.log}; the receipts name none", file=sys.stderr)
            narrowed = (narrowed_from(REPO_ROOT, provider, args.narrow_base, args.head, ids)
                        if args.narrow_base else None)
            return record(REPO_ROOT, provider, args.mode, args.head, Path(args.results), ids,
                          args.reason, args.started or now(), log=kept,
                          narrowed=narrowed)
        lines = summary_lines(REPO_ROOT, provider, args.base, args.head)
        for line in lines:
            print(line)
        return 0
    except LedgerError as exc:
        print(f"gate-ledger: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    os.environ.setdefault("LC_ALL", "C")
    sys.exit(main())
