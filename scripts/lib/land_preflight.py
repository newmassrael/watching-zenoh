#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4392 (no register item) -- what the landing queue will say of an item that git alone decides,
said before the item is submitted. The citation is the round that moved every landing onto the
queue (`bx --land`), whose integrator merges each item onto main.

## Why before

The integrator merges an item onto main's tip after the items ahead of it (`strategy = "merge"`,
the queue's prefixes stacked from the front), and the pre-push hook it judges with refuses a merge
that changes what git merged (gate 0m). An item that conflicts there, or that carries such a
merge, is returned only when its turn comes, after every item ahead of it. Both are decided by
the item's commits, main's tip and the commits of the items ahead, which are all in the clone
before submission: nothing of them has to wait for the integrator.

## What it judges (`preflight`)

  1. main: git's merge of main's tip (the first parent) and the item, made as the integrator
     makes it -- the merge drivers `[land.merge.<name>]` of bx.toml named for their paths, the
     configuration every re-merge runs under (`merge_keeps_parents_gate.as_git_merge`); a path git
     leaves in conflict is named with the commits of main on it the item lacks. A file a derive of
     `[land]` writes from others (`derived_merge.landing_writes`: the generated Rust under out/**) is
     no conflict: the integrator takes main's copy and derives it again. A row table of the notes
     (`doc_rows.CLOSED`) whose merged copy carries an id finding (`doc_rows.made_findings`) its
     first parent does not, a name each side gave a row of its own at two places above all, is a
     conflict too: git merges those rows cleanly, and doc_rows leaves them to the merged tree. So is a
     cargo manifest the merge leaves unread where its first parent's was read (`_manifests_made`): a
     dependency each side added at a place of its own is there twice, and cargo builds nothing of the tree;
  2. the queue: the open items ahead that change a path the item changes, in the queue's order, are
     merged one by one onto the tip the ones before them made (an item that conflicts there would be
     returned, and is left out and named), and the item is merged onto the tip the last one made. An
     item ahead that changes none of those paths decides nothing here and is counted, not merged.
     Where the item conflicts there, or has nothing left of its own, it is merged onto each of those
     tips: a path that first conflicts on the tip item N made is item N's conflict;
  3. with `--new-round` (land.sh has a round to write): each round descriptor the item adds to main
     (`docs/rounds/pending`) is carried, the same blob at the same path, by an open item of the
     queue (`uncarried_rounds`), or left out of the landing (`--left`). One no open item carries is
     the round of an item that was returned or never submitted; a new round beside it would file the
     same work twice, so `land.sh` names those `--ahead` names (`rounds_left`) in its own round, and
     the filing deletes them (`round_descriptor.py leave`). A branch submitted again while its item is open carries
     that item's round, which is no refusal (docs/design/land-submit-side.md, 7). A file of inventory
     edits beside them (`inventory_edits.py`) is a lane's own change and no round: it stays, unless
     main has held its path, so that the filing applied it already;
  4. what is the item's own: the paths its merge changes of the tip, round descriptors aside, on
     main and then on the tip of 2. An item that changes nothing main and the items ahead do not
     make already would land a round that tells another item's work (the folder was not on the
     commit its caller meant), so it is refused and the items that hold it are named. A round of
     the ledger alone says so (`--ledger-only`), and is refused where it changes anything of main
     but round descriptors (docs/design/land-submit-side.md, 8).
  5. what the pre-push hook's gates say of the commit the landing would make: git's merge of 1, in a
     checkout of its own (`candidate`), against main's tip. A candidate's refusal holds every item behind
     it. The gates are read off the hook the merge holds (`hook_gates`): each `# ─── gate` section is
     asked, by its own lines and on the ref line the landing pushes, but one whose `# preflight: no` line
     says why it cannot be (a compile, or what the landing's filing writes on the candidate); a gate
     added to the hook is asked with no word here. And, beside them and no gate of the hook (`TIP_GATES`),
     the arms of the gate modules of
     scripts/lib the item changes or that declare they read a path it changes, each an arm that
     builds nothing (`changed_gate_selftests.py --range`, gate `arms`), so a table one commit
     changes meets the module that reads it before the landing and not in a lane after it; whether each
     tool of scripts/lib the item changes has its memory budget and holds itself to it
     (`tool_memory_gate.py --range`, gate `tools`); whether what its scripts, and those that call them,
     ask of a module of scripts/lib is there and takes what it is given (`sibling_call_gate.py --range`,
     gate `calls`); whether each test it adds behind a feature has a
     leg that builds it, and each leg it adds a test (`leg_filter_gate.py --range`, gate `legs`); whether
     each leg it adds is named by its rows (`row_table.py --new-legs`, gate `rows`); whether the versions
     of the reference export and the facts published to a selector that main records are still there
     (`capi_manual.py --versions-kept`, gate `manual`; `publish_selector_paths --check`, gate `facts`); whether
     the lanes declare what the item's workspaces hold, where it moves a manifest, a lock, the
     declaration or the dispatch table (`lanes_gate.py`, gate `lanes`); whether each job whose entry
     of job_reads.toml it changes is read as the entry says, or without one (`lane_digest.py --range`,
     gate `job-reads`), where a job whose entry stands while a script it runs changed is Layer C0's to
     find after the landing; whether the landing
     can write the feature models its crates' manifests give (`sce_feature_model.py --owed`, gate `model`,
     which says those it writes); and what
     the item adds to the findings of the C ABIs' pending records (`abi_register.py --added`, gate
     `abi`), whose words the landing files into rows that never change; the lines it adds to the
     list of pico functions not compared with zenoh-pico for a function the item's drawing of
     zenoh-pico did not gain, the comments it adds to a crate that judge zenoh-pico and name no
     cell, and the answers whose cell it moves apart from zenoh-pico's or back with no record of the
     interface (`capi_pico_differential.py --added`, gate `pico-diff`); the size
     steps whose change the item carries and files nowhere (`size_register_gate.py --unfiled`, gate
     `size`); whether a script of the item writes an object no ref names outside a scope of its
     own (`git_tree.py --check`, gate `scopes`); whether each recorded test it takes away has the row that
     says why (`test_sets.py --check --range`, gate `drops`); and what the item puts into the tree that the gates
     the commit hook asks refuse (`wz-verify change`, gate `change`); and whether each derive of the landing
     that builds nothing, and reads what the item changes, takes the merge (`derive_rehearsal.py --range`,
     gate `derives`);
  6. where the item changes bx.toml: what the integrator's own reader (`bx-fleet decl validate`, the
     installed release's) says of the bx.toml main would hold after the item. The integrator reads
     that file before it looks at any item, and refuses a key its release does not know, so a file
     it cannot read returns every item after the one that landed it, the one that repairs it
     among them. The shell's `bx` passes such a key over with a warning;
  7. where the item changes what a generator of `GENERATORS` reads (out/** by `[actions.regen-codegen]`,
     the transport chart's modules by `[actions.formal-transport-models]`): that the generator takes it.
     The integrator runs it on the candidate, so a document it refuses returns the item, minutes after
     it was submitted. An item nothing above refuses is run through it before it is submitted (`previewed`), by the
     landing's own action, and the integrator takes the result bx keeps of that. That is minutes where nobody made
     them, so scripts/land.sh has it done apart from its call (`--apart`, land_making.py), and `--tip` starts it for
     the lane. What the queue would return the item for refuses it, by the derive's own words, and one
     bx gave no answer of is not judged.
  8. what the size register's check finds of the last merge of 1 and 2 that it does not find of the
     tip that merge is made onto (`size_register_gate.py --check-at`, `size_at`). A row of the register
     and the change it names can land in two items, so neither item's range (gate `size`) holds both
     and only the merge does; an item ahead that changes the register is merged for it whatever paths
     it changes.

What an item changes is the merge against main's tip, and no range from a commit of the item's history:
an item that carries another, landed by another merge, leaves main at more than one commit, and a range from
either holds changes main made (two items on 2026-12-24, each refused for rows it never touched).

An item one of these refuses is answered then, with every refusal known by that time and the names of the gates it was
not waited for (`Gates.told`): a gate can wait minutes for a binary to be made, and the submissions behind this one wait
for the answer. A lane that asks with `--tip` holds nobody up and is told of them all. Where nothing refuses, an answer of
each is waited for, and one that does not come is no pass: a gate that could not judge
(its status reads as the hook's, scripts/lib/push-verdict.sh), one that refuses as a signal ended a `cargo` it ran
(`cargo_noted`), one that has not ended in `ENDS_SECS`, a merge
or a size register that has not, is said as NOT JUDGED, and the check ends 2, so nothing is submitted. Until
2026-12-24 such a gate was a line beside a pass: the size register of almost every submission, and of two items
the gates of tools/wz-verify, whose binary was not kept; the hook then refused both. A missing binary is made
(`scripts/wz-verify.sh`), and its gates wait for it. The gates run side by side, beside the rest, and the
seconds of each are printed.

Every object these merges write goes to a directory of this process (`git_tree.scratch_objects`, and the
merge the gates read, the candidate's own store) and is gone when the judgment is made. No lane runs, and
no build but the binary of the gates and what a generator of 7 is made of (owner decision 2026-12-05, no lane before a landing): the tests that
run are the arms of gate `arms`, which their modules declare build nothing and end in seconds. The
integrator's derive actions (the round it files, ABI numbers, test records, the generated Rust), which write after the
merge, are not made here, so a conflict in what they write is not seen.

## The seam

`preflight(root, base, head, queue)` is the whole judgment and `Report.lines` its words; reading the
queue (`bx --land-queue --json`, `read_queue`) and fetching the commits of its items
(`fetch_items`) are apart from it, so `scripts/land.sh`'s one call is what moves when `bx --land`
judges the same before it submits.

  python3 scripts/lib/land_preflight.py --check [--bx <path>] [--commit <sha>] [--new-round]
                                    [--ledger-only] [--base <rev>] [--left <path>]... [--apart <file> | --later <file>]
      the commit (HEAD) against origin/main (or `<rev>`: land.sh names main's tip it fetched, since
      its fetch moves no remote-tracking ref) and the queue's open items. With --apart an item of 7 is not derived
      here: the name of what its generators read is written to <file>, for land_making.py, and the exit is 3. With --later
      nor is the gates' binary waited for where the merge is of sources nobody has made it of: the gates that need none
      answer, and where none of them refuses, <file> holds what land_making.py is asked, an argument a line: --key and
      that name, or --judge and the base, on which it asks all of this again with the binary made
  python3 scripts/lib/land_preflight.py --tip [--commit <sha>] [--base <rev>]
      what `--check` says of the commit and main alone, by the gates `--check` asks, before the commit is given
      to anyone: git's merge onto origin/main as this clone holds it (it fetches nothing), every gate on that
      merge, the size register there. It reads neither the queue nor the remote and waits for no build: a gate whose
      binary neither this machine nor the site keeps is NOT JUDGED (`WZ_TOOL_BUILD=none`), and that binary, or what the
      landing derives of an item of 7, is made apart from it (land_making.py), for who asks next to find. It writes a
      temporary directory, gone at its end, and the machine's caches; no ref, index or file of the caller's
      checkout. 0 says no gate refuses the commit, and not that the queue would take it
      Both say last which forms main itself is known not to compile in (`main_red`), and refuse no item for it
  python3 scripts/lib/land_preflight.py --ahead [--bx <path>] [--commit <sha>] [--base <rev>]
      `item <sha>` for each open item of the queue, in its order: what lands before an item submitted
      now; and `round <path>` for each round descriptor of the commit a landing with a round of its
      own leaves out
  python3 scripts/lib/land_preflight.py --id-of <number> [--bx <path>]
      the id of the queue's item of that number: a submission is told its id and not its number
  python3 scripts/lib/land_preflight.py --selftest

Exit codes: 0 the queue would take the item as far as this says; 1 it would return it (a conflict
with main or with an item ahead, or a gate of the hook refuses), a new round would file a round
twice, or the item has nothing of its own (4); 2 usage, git failed, the queue was not read, so
what its items hold is not known, or a gate, a merge or the size register did not judge the item; 3 (--apart,
--later) nothing refuses it so far, and what <file> names is not made yet.
"""

from __future__ import annotations

import concurrent.futures
import contextlib
import functools
import hashlib
import io
import json
import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import zipfile
from dataclasses import dataclass, field
from pathlib import Path
from queue import Empty, SimpleQueue
from typing import IO, Callable, Iterable, Iterator, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

from git_tree import (  # noqa: E402
    FIXTURE_COMMIT_ENV,
    Fixture,
    GitError,
    checkout_apart,
    clean_env,
    common_dir_of,
    git,
    held_submodules,
    in_scratch,
    link_submodules,
    repo_env,
    scope_env,
    scratch_objects,
    temporaries_passing,
)
from derived_merge import bx_section, import_closure, landing_actions, landing_writes  # noqa: E402
from doc_rows import CLOSED as ROW_FILES  # noqa: E402
from doc_rows import closed_ids, made_findings  # noqa: E402
from merge_keeps_parents_gate import (  # noqa: E402
    BX_TOML,
    LandMerges,
    TookTooLong,
    as_git_merge,
    attr_source,
    checkout_land_merges,
    end_group,
    remerge,
    run_within,
)
import hosted_artifacts  # noqa: E402
import inventory_edits  # noqa: E402
import opcount_lowered  # noqa: E402
import opcount_ratchet  # noqa: E402
import plan_store  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402

EXIT_OK, EXIT_FAIL, EXIT_USAGE, EXIT_MAKING = 0, 1, 2, 3
REPO_ROOT = Path(__file__).resolve().parents[2]
#: The queue's remote and branch, the ones `scripts/land.sh` fetches and bx.toml's `[land]` names.
REMOTE, TARGET = "origin", "main"
BASE = f"{REMOTE}/{TARGET}"
#: Where the remote holds an item's commit: bx's namespace, and the one a remote that refuses
#: refs outside refs/heads takes instead.
ITEM_REFS = ("refs/bx-land/{target}/items/{id}", "refs/heads/bx-land/{target}/items/{id}")
#: How many commits a conflict names for the other side.
COMMITS_SHOWN = 6
#: How many paths a line of the report names.
PATHS_SHOWN = 4
#: How many of its lines a gate that refuses is told by (`why_shown`).
GATE_LINES_SHOWN = 20
#: How many of them one that could not judge is told by, in a line.
WHY_SHOWN = 6
#: A line in which a gate says what fails, and one that says a case passed, whatever the case is named.
SAYS_FAIL = re.compile(r"\b(?:FAIL|FAILED|ERROR)\b")
SAYS_PASS = re.compile(r"\s*\[?ok\b|.*: ok$")
#: How a gate that passes says of a file the item leaves behind that the landing's derive writes it.
LANDING_WRITES = "the landing writes "
#: How a gate that passes says what a part of it took, and the seconds from which that is shown.
PART_TOOK = re.compile(r"[ ,:](\d+\.\d) s$")
PART_SHOWN_SECS = 1.0
#: The seconds after which the gates, the merges or a question of the fleet are given up. Nothing they do takes
#: them where the machine is not stuck: the longest wait is bx making a missing binary of tools/wz-verify. What
#: is given up is not judged, and nothing is submitted.
ENDS_SECS = 600.0
#: Where the forms main does not compile in are said, below the clone's common git directory (`queue_forms.py`).
MAIN_RED = ("wz-queue-forms", "main-red")
#: What runs a gate of tools/wz-verify, and the variable that names it the checkout bx is asked from: bx reads
#: the clone, which holds no commit of `candidate`'s.
WZ_VERIFY = "scripts/wz-verify.sh"
ASK_IN = "WZ_VERIFY_ASK_IN"
#: The directory a gate's `cargo` is named in while it runs.
RUNS_IN = "WZ_LAND_RUNS_IN"
#: How it makes a binary that is not kept.
TOOL_BUILD = "WZ_TOOL_BUILD"
#: What scripts/wz-verify.sh --at-hand ends in where a gate would wait for its binary to be made.
NOT_AT_HAND = 10
#: How many git processes ask what the items ahead change at a time.
GITS_AT_ONCE = 8
#: The hook the integrator judges a candidate by, its sections, and the line by which one says it is not asked
#: by itself here: a gate that sets up what the others read, or one with the reason it cannot be.
HOOK = ".githooks/pre-push"
HOOK_SECTION = re.compile(r"^# ─── (?=(?:gate (?P<gate>\d+[a-z0-9]*)\b)?)", re.MULTILINE)
HOOK_MARK = re.compile(r"^# preflight: (?:(?P<setup>each gate's setup)$|no -- \S)", re.MULTILINE)
#: The action of bx.toml that writes out/** whole, and the gate that says which file there is stale.
REGEN = "regen-codegen"
OUT_STALE = "scripts/lib/out_source_hash_gate.py"
#: The actions of `[land] derive` that can refuse a document an item writes by hand, each with the program
#: that says of a commit that it holds what the action writes of it, where one can tell without running it.
#: The feature model's generator is asked by gate `model`.
GENERATORS = ((REGEN, OUT_STALE), ("formal-transport-models", ""))
#: The seconds after which a generator is given up. The longest one is after a move of the SCE pin, when the fleet
#: makes the two programs that write out/** first.
GENERATES_SECS = 3600.0
#: Where what is made for an item apart from its submission is kept (land_making.py), below the clone's common git directory.
MAKING_HOME = "wz-land-making"
#: Where the worktrees the landing keeps for its own runs are, below the clone's main checkout. scripts/land.sh asks the
#: `--watch` of queue_forms.py's.
COPIES = (".claude", "worktrees")
#: The one the generators of `GENERATORS` are run in, until `previewed` asks bx for its preview again.
GENERATES = "door-generates"
#: What judges the size register at the merge the queue would make, and the paths of the register: an
#: item ahead that changes one of them is merged into that tree whatever paths it changes, since a row
#: of the register judges commits another item carries.
SIZE_CHECK = "scripts/lib/size_register_gate.py"
SIZE_PATHS = ("deploy/size_register.toml", "deploy/size-steps/", "docs/size/")
#: Where the round descriptors an item carries are (`scripts/lib/round_descriptor.py`).
ROUNDS_PENDING = "docs/rounds/pending/"
#: The drivers of bx.toml whose answer is a function of the three copies, the path and the marker size git
#: hands them, and their program: a derived file's is not, which reads the trees merged.
BY_COPIES = frozenset({"row-table", "doc-rows"})
#: The store of the machine's (plan_store.py) those answers are kept in.
MERGES_STORE = "land-preflight/merges"
#: git's empty tree, whose attributes name no merge driver.
EMPTY_TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
#: The identity and dates of the trial commits that stack the queue's items: no host's identity,
#: so a host without one judges too.
TRIAL_COMMIT_ENV = {
    "GIT_AUTHOR_NAME": "land preflight",
    "GIT_AUTHOR_EMAIL": "land-preflight@invalid",
    "GIT_AUTHOR_DATE": "@0 +0000",
    "GIT_COMMITTER_NAME": "land preflight",
    "GIT_COMMITTER_EMAIL": "land-preflight@invalid",
    "GIT_COMMITTER_DATE": "@0 +0000",
}


class TipGate(NamedTuple):
    """A gate asked of the commit a landing of the item would make, in a checkout of it (`candidate`): its name,
    the script it runs, and its command, in which `{base}` is main's tip and `{head}` that commit. `reads`,
    where the gate does not itself read only what the item moves, names what it judges by: an item that moves
    none of it is not judged again. `tells` says that what a pass ran is said too. `program` is a gate of the
    pre-push hook (`hook_gates`), run in place of a command on the ref line the landing pushes."""

    name: str
    script: str
    command: tuple[str, ...] = ()
    reads: tuple[str, ...] = ()
    tells: bool = False
    program: str = ""

    def argv(self, base: str, head: str) -> list[str]:
        if self.program:
            # `$0` is the hook's path, by which it finds its libraries.
            return ["bash", "-c", self.program, HOOK]
        return [word.format(base=base, head=head) for word in self.command]


#: What gate `lanes` is asked over: every workspace's manifest and lock, which say what package a name is, and
#: the two files it holds to each other.
LANES_READS = (":(glob)**/Cargo.toml", ":(glob)**/Cargo.lock", "scripts/lib/lanes.toml", "scripts/run-ci.sh")

#: The gates the hook does not run. Nothing asks them again before the landing: the lanes do after it, or none.
TIP_GATES = (
    # a test the item adds behind a feature no leg builds, and a leg of its own that
    # selects none (leg_filter_gate.py, "Who answers for one"). What two items make together is no item's,
    # and the night's census lists it. A leg that selects none judges nothing on main until Layer C0s
    # says so.
    TipGate("legs", "scripts/lib/leg_filter_gate.py",
            ("python3", "-I", "-B", "scripts/lib/leg_filter_gate.py", "--range", "{base}..{head}")),
    # the name of each leg the item adds to the table of the feature legs, which its own rows give
    # (row_table.py, `new_leg_findings`). Layer C0 reads one tree and cannot tell which legs are new.
    TipGate("rows", "scripts/lib/row_table.py", ("python3", "-I", "-B", "scripts/lib/row_table.py", "--new-legs", "{base}..{head}"),
            reads=("scripts/lib/nondefault_test_legs.toml",)),
    # each version of the reference export main records keeps its digest (capi_manual.py), and each fact main
    # published to a selector stays in the ledger (publish_selector_paths). Layer C0's checks of both read one
    # tree, in which what the item took away is not.
    TipGate("manual", "scripts/lib/capi_manual.py", ("python3", "-I", "-B", "scripts/lib/capi_manual.py", "--versions-kept", "{base}"),
            reads=("deploy/capi-reference.schema.json", "deploy/capi-reference-versions.json", "scripts/lib/capi_manual.py")),
    TipGate("facts", WZ_VERIFY, ("bash", WZ_VERIFY, "publish_selector_paths", "--check", "{base}"),
            reads=("crates/wz-session-core/src/published_selector_paths.txt",)),
    # what the lanes declare held to the workspaces and the dispatch table. An item
    # that moved a workspace left every package 42 lanes declared naming none, each of them then keyed by
    # the whole tree, and the leg of Layer C0 that says so runs after the landing.
    TipGate("lanes", "scripts/lib/lanes_gate.py", ("python3", "-I", "-B", "scripts/lib/lanes_gate.py", "--check"),
            reads=LANES_READS),
    # the entries of job_reads.toml the item adds, takes out or gives other
    # packages, each held to what the reader reads of its job. A row taken out that its job still needs
    # keys the job by the whole tree, and the leg of Layer C0 that says so runs after the landing. It is
    # asked only where the item moves that file, since reading one job takes tens of seconds.
    TipGate("job-reads", "scripts/lib/lane_digest.py",
            ("python3", "-I", "-B", "scripts/lib/lane_digest.py", "--range", "{base}..{head}"),
            reads=("scripts/lib/job_reads.toml",)),
    # the feature models the state machines are gated by, each written by the landing
    # from its crate's manifest (the action `feature-models`). One the item leaves behind its manifest is
    # said and refuses nothing; a manifest the landing could write no model from is refused, since every
    # item after it would meet the action's failure.
    TipGate("model", "scripts/lib/sce_feature_model.py", ("python3", "-I", "-B", "scripts/lib/sce_feature_model.py", "--owed"),
            reads=(":(glob)crates/*/Cargo.toml", "sources/features", "scripts/lib/sce_feature_model.py")),
    # the arms of the gate modules the item changes, or that declare they read
    # a path it changes, and the selftest of a shell script it changes, each an arm that builds
    # nothing (changed_gate_selftests.py). Without it a
    # table changed by one commit met the module that reads it only in a lane after the landing. What
    # such an arm already says of main's tip is main's, and refuses no item.
    TipGate("arms", "scripts/lib/changed_gate_selftests.py",
            ("python3", "-I", "-B", "scripts/lib/changed_gate_selftests.py", "--range", "{base}..{head}"),
            tells=True),
    # the memory budget of each tool of scripts/lib the item changes, and the hold
    # its `__main__` opens with. A tool added with neither is main's finding in Layer C0 until someone
    # adds them.
    TipGate("tools", "scripts/lib/tool_memory_gate.py",
            ("python3", "-I", "-B", "scripts/lib/tool_memory_gate.py", "--range", "{base}..{head}"),
            reads=("scripts/lib",)),
    # what a script asks of a module of scripts/lib that the item took away or
    # gave other parameters (sibling_call_gate.py). The caller is a script the item need not touch, whose
    # selftest gate `arms` then does not run, and Python reads the call only when it makes it.
    TipGate("calls", "scripts/lib/sibling_call_gate.py",
            ("python3", "-I", "-B", "scripts/lib/sibling_call_gate.py", "--range", "{base}..{head}"),
            reads=(":(glob)scripts/**/*.py",)),
    # what the item adds to the findings of the C ABIs' records (abi_register.py
    # --check, a leg of Layer C0). The landing numbers the item's pending records, and the words
    # they said are then rows no later change writes again.
    TipGate("abi", "scripts/lib/abi_register.py",
            ("python3", "-I", "-B", "scripts/lib/abi_register.py", "--added", "{base}..{head}")),
    # a line the item adds to the list of the pico functions not compared with
    # zenoh-pico for a function the item's drawing of zenoh-pico did not gain, a comment it adds to
    # a crate that judges zenoh-pico and names no cell (capi_pico_differential.py --added), and a cell whose
    # answer parts from zenoh-pico's or comes back to it with no record of the interface. Layer C0's
    # --check reads one tree and cannot tell what an item added, so nothing after the landing judges
    # either, and an item that moves neither table nor a crate can add none.
    TipGate("pico-diff", "scripts/lib/capi_pico_differential.py",
            ("python3", "-I", "-B", "scripts/lib/capi_pico_differential.py", "--added", "{base}..{head}"),
            reads=("deploy/capi-pico-differential/not-compared.toml", "deploy/capi-pico-differential/cells.toml",
                   "crates")),
    # a size step whose change the item carries and no record of it files
    # (size_register_gate.py, "Landing"). Landed so, the register says of a body main holds that it
    # waits on a branch, and whoever reads it plans the step again.
    TipGate("size", "scripts/lib/size_register_gate.py",
            ("python3", "-I", "-B", "scripts/lib/size_register_gate.py", "--unfiled", "{base}..{head}")),
    # a script that writes a git object no ref names outside a scope of its own
    # (git_tree.py's scope rule), where it stays a loose object of the shared clone until gc.
    TipGate("scopes", "scripts/lib/git_tree.py", ("python3", "-I", "-B", "scripts/lib/git_tree.py", "--check", "{head}"),
            reads=("scripts", ".githooks")),
    # a recorded test whose fn the item takes away with no row that says why
    # (test_sets.py, "drops"). The commit hook asks each commit, and is not asked of a merge or of a commit
    # made where no hook runs; the lane that ran the test is red after the landing.
    TipGate("drops", "scripts/lib/test_sets.py",
            ("python3", "-I", "-B", "scripts/lib/test_sets.py", "--check", "--range", "{base}..{head}"),
            reads=("crates", "deploy/test-sets/removed.toml")),
    # what the commit hook asks of each commit (change-gates.sh), asked of the
    # whole item. A commit made where no binary of the gates was kept went past the hook unasked. What
    # main's tip already has is main's.
    TipGate("change", WZ_VERIFY, ("bash", WZ_VERIFY, "change", "{head}", "{base}")),
    # the derives of the landing that build nothing, each run as bx runs it in a copy of its declared inputs
    # where the item moves one (derive_rehearsal.py). One that refuses the candidate ends the turn of every
    # item judged beside it.
    TipGate("derives", "scripts/lib/derive_rehearsal.py",
            ("python3", "-I", "-B", "scripts/lib/derive_rehearsal.py", "--range", "{base}..{head}")),
)


def hook_sections(hook: str) -> list[tuple[str, str]]:
    """The sections of the pre-push hook's text, each with the name of its gate, or none; what is before the
    first of them is one too."""
    starts = [(0, "")] + [(m.start(), m["gate"] or "") for m in HOOK_SECTION.finditer(hook)]
    ends = [at for at, _ in starts[1:]] + [len(hook)]
    return [(gate, hook[at:end]) for (at, gate), end in zip(starts, ends)]


def hook_gates(hook: str) -> tuple[TipGate, ...]:
    """The gates of the pre-push hook `hook` asked here, each the program of one: the sections up to the last
    that says it is each gate's setup, its own, and the hook's end."""
    sections = hook_sections(hook)
    marks = [HOOK_MARK.search(text) if gate else None for gate, text in sections]
    setup = max((n for n, mark in enumerate(marks) if mark and mark["setup"]), default=-1)
    if setup < 0:
        raise ValueError(f"no gate of {HOOK} says it is each gate's setup, so none can be asked by itself")
    before = "".join(text for (_, text), mark in zip(sections[:setup + 1], marks) if not mark or mark["setup"])
    return tuple(TipGate(gate, HOOK, program=f"{before}{text}\n_prepush_settle\nexit 0\n")
                 for (gate, text), mark in zip(sections[setup + 1:], marks[setup + 1:]) if gate and not mark)


class Stages:
    """What each part of a check took, in the order they ended, by a clock its caller gives."""

    def __init__(self, clock: Callable[[], float]) -> None:
        self.clock = clock
        self.began = clock()
        self.took: list[tuple[str, float]] = []
        #: The processor seconds of those that are programs (`cpu_of`): a loaded machine moves what a gate took and
        #: hardly what it used.
        self.used: list[tuple[str, float]] = []

    @contextlib.contextmanager
    def of(self, name: str) -> Iterator[None]:
        at = self.clock()
        try:
            yield
        finally:
            self.took.append((name, self.clock() - at))

    def line(self) -> str:
        parts = ", ".join(f"{name} {secs:.1f}" for name, secs in self.took)
        took = f"land preflight: took {self.clock() - self.began:.1f} s ({parts})"
        if not self.used:
            return took
        parts = ", ".join(f"{name} {secs:.1f}" for name, secs in self.used)
        return f"{took}\nland preflight: used {sum(secs for _, secs in self.used):.1f} processor s ({parts})"


def cpu_of(pid: int) -> float | None:
    """The processor seconds of the child `pid` and of every process it waited for, once it has ended and before anyone
    takes its status; None where that is not to be read. What another machine ran for it is not among them."""
    try:
        os.waitid(os.P_PID, pid, os.WEXITED | os.WNOWAIT)
        # After the name, which may hold any character: utime, stime, cutime and cstime (proc_pid_stat(5)).
        ticks = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8", errors="replace").rpartition(")")[2].split()[11:15]
        return sum(map(int, ticks)) / os.sysconf("SC_CLK_TCK")
    except (OSError, AttributeError, ValueError):
        return None


def still() -> float:
    """The clock of a check nobody times."""
    return 0.0


@dataclass(frozen=True)
class Queued:
    """An open item of the queue: its number, which it has none of until the integrator takes it in, its id
    (the name of its ref) and its commit."""

    seq: int | None
    id: str
    commit: str
    branch: str = ""

    def name(self) -> str:
        if self.seq is None:
            return f"item {self.id} (received, no number yet)"
        return f"item {self.seq} ({self.id}{', ' + self.branch if self.branch else ''})"


@dataclass
class Conflict:
    """A path git's merge of the item leaves in conflict, and with what."""

    path: str
    #: None for main's tip, else the item ahead whose tip it first conflicts on
    item: Queued | None
    #: "<abbrev> <subject>" of the other side's commits on the path the item lacks, newest first
    commits: list[str] = field(default_factory=list)


@dataclass(frozen=True)
class Generator:
    """A derive of the landing that reads what the item changes: its action, and those paths."""

    action: str
    reads: list[str]
    inputs: tuple[str, ...] = field(default=(), compare=False)


@dataclass
class Report:
    base: str
    head: str
    main: list[Conflict] = field(default_factory=list)
    #: what did not judge the item, each with why: nothing is submitted until all have
    unknown: list[str] = field(default_factory=list)
    queue: list[Conflict] = field(default_factory=list)
    #: the items ahead that were merged in order, those that change none of the item's paths and so
    #: were not, and what was not judged, and why
    stacked: list[Queued] = field(default_factory=list)
    apart: list[Queued] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)
    #: the base already holds the head
    nothing: bool = False
    #: what the base is called to whoever reads the report: the name it was asked by
    name: str = BASE
    #: the round descriptors of the head neither an open item carries nor the landing leaves out,
    #: judged when a new round is asked
    rounds: list[str] = field(default_factory=list)
    #: the paths, round descriptors aside, the item changes of the tip the items ahead make; None
    #: where that was not judged
    left: list[str] | None = None
    #: whether the base's own tree holds every change of the item's
    in_base: bool = False
    #: the items ahead whose commit holds the head, and those that already make changes of it
    carriers: list[Queued] = field(default_factory=list)
    held: list[tuple[Queued, list[str]]] = field(default_factory=list)
    #: what an item said to be of the ledger alone changes of the base beside it
    beside: list[str] = field(default_factory=list)
    #: the gates that refuse the item, each with what it said
    gates: list[tuple[TipGate, str]] = field(default_factory=list)
    #: the bx.toml the base would hold after the item, where the item changes it
    declares: str | None = None
    #: why the integrator cannot read it, where it cannot
    unread: str = ""
    #: the generators that read what the item changes, and what they said where they refuse it
    generators: list[Generator] = field(default_factory=list)
    ungenerated: str = ""
    #: what doc_rows finds of the row ids of each path a merge made here that its first parent does
    #: not hold (_rows_made), and why a manifest a merge made is not read (_manifests_made): conflicts
    #: git's merge cannot show
    rows: dict[str, list[str]] = field(default_factory=dict)
    #: the tip the item is merged onto last (main's, or the queue's), and the tree of that merge
    onto: str = ""
    candidate: str = ""
    #: what the size register's check finds of that merge and not of the tip (`size_at`)
    sized: list[str] = field(default_factory=list)
    #: whether the queue was not to be read (`--tip`)
    alone: bool = False

    def bare(self) -> bool:
        """Whether the item has nothing of its own beside round descriptors."""
        return self.left is not None and not self.left

    def refused(self) -> bool:
        return bool(self.main or self.queue or self.rounds or self.bare() or self.beside or self.gates
                    or self.unread or self.ungenerated or self.sized)

    def lines(self) -> list[str]:
        out = [f"land preflight: {self.head[:12]} onto {self.name} {self.base[:12]}"]
        for c in self.main:
            out.append(f"  CONFLICT with {self.name} on {c.path}")
            out += [f"      the merged tree: {line}" for line in self.rows.get(c.path, [])]
            out += [f"      {self.name} has {line}" for line in c.commits]
        if any(c.path not in self.rows for c in self.main):
            out.append(f"  to land it: git merge {self.name}, resolve only the conflicts and commit the merge; "
                       "what else the merged tree needs is a commit of its own after it (gate 0m); "
                       "then land again")
        for item in dict.fromkeys(c.item for c in self.queue if c.item is not None):
            paths = [c for c in self.queue if c.item == item]
            for c in paths:
                out.append(f"  CONFLICT with {item.name()} ahead in the queue on {c.path}")
                out += [f"      the merged tree: {line}" for line in self.rows.get(c.path, [])]
                out += [f"      it has {line}" for line in c.commits]
            ref = ITEM_REFS[0].format(target=TARGET, id=item.id)
            # Main's tip after that item lands, not the tip judged here.
            if any(c.path not in self.rows for c in paths):
                out.append(f"  to land it: after {item.name()} lands, git fetch {REMOTE} {TARGET} && "
                           "git merge FETCH_HEAD, resolve only the "
                           "conflicts and land again; or now: git fetch origin "
                           f"{ref} && git merge FETCH_HEAD, resolve only the conflicts, and land with "
                           f"--land-after {item.id}")
        shown = [c.path for c in [*self.main, *self.queue] if c.path in self.rows]
        if any(_is_manifest(p) for p in shown):
            out.append("  to land it: git merges the manifest without a conflict, and cargo reads no key or table "
                       "twice: merge the other side, keep one of the two in the merge, and land again")
        if any(not _is_manifest(p) for p in shown):
            out.append("  to land it: git merges those rows without a conflict, and the merged tree carries "
                       "their id twice or one taken past the file's closed ids: give the item's row a name "
                       "no other row of the file carries (scripts/lib/doc_rows.py), move its citations in "
                       "the same commit, and land again")
        for path in self.rounds:
            out.append(f"  ROUND {path} is in the tree and no open item of the queue carries it as it is there")
        if self.rounds:
            out.append("  a new round beside it would file the same work twice, and scripts/land.sh leaves out "
                       "only what no open item of the queue it read carries: run it again where an item ended "
                       "since; put back the text an open item carries where the branch changed it; or land the "
                       "round itself with `bash scripts/land.sh --commit <its commit>` and no round")
        if self.bare():
            out.append(f"  NOTHING OF ITS OWN: beside round descriptors, {self.head[:12]} changes nothing "
                       f"that {self.name} and the queue's open items do not hold already")
            out += [f"      {item.name()} carries this commit (the item is {item.commit[:12]})"
                    for item in self.carriers]
            out += [f"      {item.name()} already changes {_some(paths)} so"
                    for item, paths in self.held if item not in self.carriers]
            if self.in_base:
                out.append(f"      {self.name} already holds every change of it")
            out.append("  to land it: a round beside another item's work tells that item's work again; land "
                       "from the folder that is on the commit meant, named with --commit. A round of the "
                       f"ledger alone starts at {self.name} and says --ledger-only")
        if self.beside:
            out.append(f"  NOT THE LEDGER ALONE: --ledger-only, and {self.head[:12]} changes "
                       f"{_some(self.beside)} of {self.name}")
            out.append("  to land it: without --ledger-only, or the round alone from a branch at "
                       f"{self.name}")
        for gate, said in self.gates:
            out.append(f"  GATE {gate.name}{' of the pre-push hook' if gate.program else ''} refuses the merge onto "
                       f"{self.name}:")
            out += [f"      {line}" for line in said.splitlines()]
        if self.gates:
            out.append("  to land it: repair what the gate names in a commit of this item"
                       + ("; the integrator runs the hook on the candidate and would return the item"
                          if any(gate.program for gate, _ in self.gates) else ""))
        if self.unread:
            out.append(f"  {BX_TOML} as {self.name} would hold it is none the queue's integrator reads:")
            out += [f"      {line}" for line in self.unread.splitlines()]
            out.append("  to land it: repair the file in a commit. The integrator reads it before any item, so "
                       "landed as it is it returns every item after this one; a key a later release of bx "
                       "reads lands once the integrator runs that release")
        if self.ungenerated:
            names = " ".join(gen.action for gen in self.generators)
            out.append(f"  NOT GENERATED: the landing derives {names} of the item, and would return it:")
            out += [f"      it changes {_some(gen.reads)}, which {gen.action} reads" for gen in self.generators]
            out += [f"      {line}" for line in self.ungenerated.splitlines()]
            out.append("  to land it: repair what the generator names in a commit of this item, and land again; what it "
                       "writes is the integrator's to commit")
        for finding in self.sized:
            out.append(f"  SIZE REGISTER at the merge onto {self.onto[:12]}: {finding}")
        if self.sized:
            out.append("  to land it: the register and the change it names land in two items, and only their "
                       "merge holds both: file what it names in a commit of this item (deploy/size-steps/"
                       "pending, size_register_gate.py \"Landing\"), or land after the item that holds the row")
        out += [f"  {note}" for note in self.notes]
        out += [f"  NOT JUDGED: {why}" for why in self.unknown]
        if self.unknown:
            out.append("  to land it: nothing is submitted that was not judged; repair what kept it from being, "
                       "and land again")
        if self.alone and not self.refused() and not self.nothing and not self.unknown:
            out.append(f"  ok: merges onto {self.name} as this clone holds it without conflict, and no gate refuses "
                       "it; what the queue's items hold is asked when it is submitted")
        elif not self.refused() and not self.nothing and not self.unknown:
            out.append(f"  ok: merges onto {self.name} without conflict; {len(self.stacked)} item(s) ahead in the "
                       f"queue stacked in order and {len(self.apart)} that change none of its paths, none "
                       "conflicts with it")
        return out


def _some(paths: list[str]) -> str:
    """The first of `paths` by name, and how many more there are."""
    more = len(paths) - PATHS_SHOWN
    return ", ".join(paths[:PATHS_SHOWN]) + (f" and {more} more" if more > 0 else "")


def _text(root: Path, *args: str) -> str:
    return git(root, *args).decode("utf-8", "replace")


def _is_ancestor(root: Path, a: str, b: str) -> bool:
    try:
        git(root, "merge-base", "--is-ancestor", a, b)
        return True
    except GitError:
        return False


def _commits_here(root: Path, revs: Iterable[str]) -> set[str]:
    """Those of `revs` that name a commit of the clone, asked of git in one call."""
    asked = sorted(set(revs))
    if not asked:
        return set()
    said = subprocess.run(["git", "-C", str(root), "cat-file", "--batch-check"], env=repo_env(root), check=True,
                          input="".join(f"{rev}^{{commit}}\n" for rev in asked), capture_output=True, text=True)
    return {rev for rev, line in zip(asked, said.stdout.splitlines(), strict=True) if line.split()[1:2] == ["commit"]}


def _merge(root: Path, land: LandMerges, p1: str, p2: str, within: float) -> tuple[str, set[str]]:
    """The tree of git's merge of `p1` and `p2` made as the integrator makes it, and the paths it
    leaves in conflict. Its objects last as long as the caller's `scratch_objects` scope.
    TookTooLong past `within` seconds."""
    with as_git_merge(root, p1, p2, land) as env:
        attrs = attr_source(env, p1, land)
        tree, conflicted, _ = remerge(env, attrs, p1, p2, within)
    return tree, conflicted


def _ancestor(root: Path, bases: tuple[str, ...]) -> tuple[str, set[str]]:
    """The ancestor git's merge gives two commits whose merge bases are `bases`: that commit, or a commit
    of the merge git makes of several, and the paths that merge leaves in conflict. Made with the
    attributes of the empty tree, which name no driver: a driver's merge of a table is asked of no
    path but the ones the caller cannot judge without it. Called inside a `scratch_objects` scope."""
    at, unsure = bases[0], set[str]()
    if len(bases) == 1:
        return at, unsure
    env = {**repo_env(root), "GIT_WORK_TREE": str(root),
           "GIT_DIR": _text(root, "rev-parse", "--absolute-git-dir").strip()}
    for other in bases[1:]:
        tree, conflicted, _ = remerge(env, EMPTY_TREE, at, other)
        at = git(root, "commit-tree", tree, "-p", at, "-p", other, "-m", "ancestor",
                 env=TRIAL_COMMIT_ENV).decode("ascii").strip()
        unsure |= conflicted
    return at, unsure


def _touched(root: Path, base: str, commit: str, made: dict[tuple[str, ...], tuple[str, set[str]]]) -> set[str]:
    """The paths `commit` changes since it left `base`, both names of one it renames: against the
    ancestor their merge would have (`_ancestor`, each kept in `made`), and each path that ancestor
    does not say. Against one of several merge bases, which is what `git diff base...commit` reads, every
    path main changed between them would be the commit's."""
    bases = tuple(_text(root, "merge-base", "--all", base, commit).split())
    if not bases:
        return {p for p in _text(root, "ls-tree", "-r", "-z", "--name-only", commit).split("\0") if p}
    if bases not in made:
        made[bases] = _ancestor(root, bases)
    at, unsure = made[bases]
    return unsure | {p for p in _text(root, "diff-tree", "-r", "-z", "--no-renames", "--name-only", at,
                                      commit).split("\0") if p}


def _program_id(root: Path, driver: str) -> str:
    """What the answer of `driver` depends on beside what git hands it: the scripts of `root` it names, with
    those they import, and the python and the git that run them; nothing where it names no such script."""
    named = re.findall(r"scripts/lib/(\w+)\.py", driver)
    inside, _ = import_closure(root, named)
    if not named or not inside.issuperset(named):
        return ""
    said = hashlib.sha256(f"{driver}\0{sys.version}\0{_text(root, 'version')}".encode())
    for name in sorted(inside):
        said.update(f"\0{name}\0".encode() + (root / "scripts" / "lib" / f"{name}.py").read_bytes())
    return said.hexdigest()[:32]


def _keeping(root: Path, land: LandMerges, kept: Path) -> LandMerges:
    """`land` with each driver of `BY_COPIES` asked once for one merge: its command first looks in `kept`
    for what it wrote for the same three copies, path and marker size, and keeps there what it writes. A
    merge it refuses is not kept, so its words are printed every time, and one kept that does not unpack is
    made again. Each submission merges the items ahead of it, which others merged before: a table's three
    copies stay the same when main moves by landing the first of them, where no merged tree does."""
    out = dict(land)
    for name in BY_COPIES & land.keys():
        paths, driver = land[name]
        program = _program_id(root, driver)
        if not program:
            continue
        at = shlex.quote(str(kept / program)).replace("%", "%%")
        out[name] = (paths, (
            "h=$(git hash-object --no-filters %O %A %B) && "
            "n=$(printf '%%s %%s %%s' \"$h\" %L %P | git hash-object --stdin) || n=; "
            f"k={at}/$n; "
            'if [ -n "$n" ] && [ -f "$k" ] && gzip -dc "$k" >%A.kept 2>/dev/null; then '
            'touch -c "$k"; mv %A.kept %A; exit; fi; rm -f %A.kept; '
            f"{driver} || exit; "
            f'[ -z "$n" ] || {{ mkdir -p {at} && gzip -1c %A >"$k.$$.tmp" && mv "$k.$$.tmp" "$k"; }} '
            '2>/dev/null || rm -f "$k.$$.tmp"; exit 0'))
    return out


def _kept_merges(root: Path, land: LandMerges) -> LandMerges:
    """`_keeping` in the machine's store of merges."""
    return _keeping(root, land, plan_store.store(MERGES_STORE, checkout=root))


def _changed(root: Path, before: str, after: str) -> list[str]:
    """The paths whose entries differ between a commit and a tree made on it, sorted, the round descriptors
    aside and the inventory edits the commit's history applied (`_applied`)."""
    out = _text(root, "diff-tree", "-r", "-z", "--no-renames", "--name-only", f"{before}^{{tree}}",
                f"{after}^{{tree}}")
    return sorted(p for p in out.split("\0") if p and not (
        p.startswith(ROUNDS_PENDING) and (not inventory_edits.is_edits(p) or _applied(root, before, p))))


def _applied(root: Path, base: str, path: str) -> bool:
    """Whether a file of inventory edits landed with `base`: its history held the path, and the filing
    deletes the file it applies. The whole history is read: a merge that takes the file out of the side
    that brought it is otherwise read by its other side alone."""
    return bool(_text(root, "log", "--max-count=1", "--full-history", "--format=%h", base, "--", path).strip())


def why_shown(words: str, most: int) -> list[str]:
    """At most `most` lines of what a gate that ended red printed: all of them where they are no more, else first
    each line that says what fails with the indented lines under it, each given an even share, and then the last
    of the others. A gate says other things after its finding, and its last lines alone do not say why it is red."""
    lines = [line.rstrip() for line in words.splitlines() if line.strip()]
    if len(lines) <= most:
        return lines
    heads = [n for n, line in enumerate(lines) if SAYS_FAIL.search(line) and not SAYS_PASS.match(line)][:most]
    picked: list[int] = []
    for head in heads:
        under = head + 1
        while under < len(lines) and under not in heads and lines[under][:1].isspace() \
                and under - head < most // len(heads):
            under += 1
        picked += range(head, under)
    others = [n for n in range(len(lines)) if n not in picked]
    return [lines[n] for n in picked + others[len(others) - (most - len(picked)):]]


def _commits_on(root: Path, path: str, side: str, *lacking: str) -> list[str]:
    """The commits of `side` on `path` that none of `lacking` holds, newest first."""
    log = _text(root, "log", f"--max-count={COMMITS_SHOWN}", "--format=%h %s", side,
                *[f"^{rev}" for rev in lacking], "--", path)
    return [line for line in log.splitlines() if line.strip()]


def merging(root: Path, base: str, land: LandMerges, ends: float, clock: Callable[[], float],
            rows: dict[str, list[str]]) -> Callable[[str, str], tuple[str, set[str]]]:
    """The merge of two commits as the integrator makes it on `base`, given until `ends` of `clock`: its tree and
    the paths the integrator returns the item for, git's conflicts and those git does not show, the words of
    the latter into `rows`. A path in conflict that the landing writes is in the tree as the first commit holds
    it. Called inside a `scratch_objects` scope."""
    derives = _derives(root, base)

    def merge(p1: str, p2: str) -> tuple[str, set[str]]:
        tree, conflicted = _merge(root, land, p1, p2, max(0.0, ends - clock()))
        made = {**_rows_made(root, p1, tree, conflicted), **_manifests_made(root, p1, tree, conflicted)}
        rows.update(made)
        written = {p for p in conflicted if landing_writes(derives, p)}
        if written:
            tree = _with_theirs(root, tree, p1, sorted(written))
        return tree, (conflicted | set(made)) - written

    return merge


def _with_theirs(root: Path, tree: str, theirs: str, paths: list[str]) -> str:
    """`tree` with each of `paths` as the commit `theirs` holds it, or without it where that holds none."""
    if not in_scratch(root):
        raise ValueError("a tree no ref names is written in a scratch_objects scope")
    with tempfile.TemporaryDirectory(prefix="wz-land-index-") as held:
        index = {"GIT_INDEX_FILE": str(Path(held, "index"))}
        git(root, "read-tree", tree, env=index)
        for path in paths:
            entry = _text(root, "ls-tree", theirs, "--", f":(literal){path}").split()
            git(root, "update-index", *(("--add", "--cacheinfo", f"{entry[0]},{entry[2]},{path}") if entry
                                        else ("--force-remove", "--", path)), env=index)
        return git(root, "write-tree", env=index).decode("ascii").strip()


def candidate(root: Path, base: str, head: str, at: Path, within: float = ENDS_SECS) -> str:
    """`at` made a checkout of the commit the integrator would make of `head` on `base` alone, and that commit;
    of `base`, and nothing, where git's merge of them conflicts. The merge is made there, by the drivers main
    declares and their programs as main holds them: a branch left main with an older copy of either."""
    checkout_apart(root, base, at)
    # The author of main's tip: the integrator's, whom the gates of a published name let by.
    name, email, date = _text(at, "log", "-1", "--format=%an%x00%ae%x00%ct", base).strip().split("\0")
    who = {f"GIT_{role}_{what}": value for role in ("AUTHOR", "COMMITTER")
           for what, value in (("NAME", name), ("EMAIL", email), ("DATE", f"@{date} +0000"))}
    with scratch_objects(at):
        tree, conflicted = merging(at, base, checkout_land_merges(at), within, still, {})(base, head)
        if conflicted:
            return ""
        commit = git(at, "commit-tree", tree, "-p", base, "-p", head, "-m", f"Merge commit '{head}' into HEAD",
                     env=who).decode("ascii").strip()
        # Read after the scope, by programs that know nothing of it.
        shutil.copytree(scope_env(at)["GIT_OBJECT_DIRECTORY"], at / ".git" / "objects", dirs_exist_ok=True)
    modules = held_submodules(root, at)
    link_submodules(modules, False)
    git(at, "read-tree", "-m", "-u", "--no-recurse-submodules", base, commit)
    (at / ".git" / "HEAD").write_text(f"{commit}\n", encoding="ascii")
    link_submodules(held_submodules(root, at), True)
    return commit


def preflight(root: Path, base: str, head: str, queue: list[Queued] | None,
              land: LandMerges | None = None, new_round: bool = False,
              ledger_only: bool = False, stages: Stages | None = None,
              within: float = ENDS_SECS, sized: SizeJudge | None = None, name: str = "",
              keeping: Callable[[], LandMerges] | None = None) -> Report:
    """What the integrator's merge will say of `head` landed onto `base` after the open items
    `queue` (in the queue's order; None where the queue was not read), with the merge drivers
    `land` (the checkout's bx.toml's where it is None), and what of it is the item's own, a round to
    be written on it (`new_round`) or the ledger alone landed (`ledger_only`), and what `sized`
    (`size_at` where None) says of the size register at the last merge it makes. The merges are
    given `within` seconds in all; what they did not reach is not judged. The report calls the base `name`, or
    as it was asked by. `keeping` gives `land` as `_kept_merges` makes it, where a caller had that begun.
    GitError where git fails."""
    stages = Stages(still) if stages is None else stages
    asked = name or base
    base = _text(root, "rev-parse", "--verify", f"{base}^{{commit}}").strip()
    head = _text(root, "rev-parse", "--verify", f"{head}^{{commit}}").strip()
    report = Report(base, head, name=asked)
    if _is_ancestor(root, head, base):
        report.nothing = True
        if new_round and ledger_only:
            report.notes.append(f"{asked} already holds {head[:12]}: the round is all that lands")
        elif new_round:
            report.left, report.in_base = [], True
        else:
            report.notes.append(f"nothing to land: {asked} already holds {head[:12]}")
        return report
    if land is None:
        land = checkout_land_merges(root)
    kept = plan_store.store(MERGES_STORE, checkout=root)
    merge = merging(root, base, keeping() if keeping is not None else _kept_merges(root, land),
                    stages.clock() + within, stages.clock, report.rows)
    with scratch_objects(root):
        _preflight_merges(root, report, asked, queue, ledger_only, stages, within, merge)
        if kept.is_dir():
            plan_store.trim(kept, plan_store.limit_of(MERGES_STORE))
        if report.candidate and not (ledger_only or report.refused()):
            with stages.of("size register"):
                _judge_size(root, report, sized or size_at)
    return report


def _preflight_merges(root: Path, report: Report, asked: str, queue: list[Queued] | None, ledger_only: bool,
                      stages: Stages, within: float, merge: Callable[[str, str], tuple[str, set[str]]]) -> None:
    """The merges of `preflight` onto the report's base, in a scope of scratch objects: main's, then
    the queue's; the last of them is the report's `onto` and `candidate`."""
    base, head = report.base, report.head
    try:
        with stages.of("merge"):
            merged, conflicted = merge(base, head)
    except TookTooLong:
        report.unknown.append(f"its merge onto {asked} was not made in {within:.0f} s")
        return
    report.main = [Conflict(p, None, _commits_on(root, p, base, head)) for p in sorted(conflicted)]
    if report.main:
        report.notes.append("the queue was not read: the item conflicts with main first")
        return
    report.onto, report.candidate = base, merged
    left = _changed(root, base, merged)
    report.in_base = not left
    if BX_TOML in left and _text(root, "ls-tree", "--name-only", merged, "--", BX_TOML).strip():
        report.declares = _text(root, "cat-file", "blob", f"{merged}:{BX_TOML}")
    if ledger_only:
        report.beside = left
    else:
        report.left = left
    if queue is None:
        report.notes.append("the queue was not read; only main was")
        return
    here = _commits_here(root, (i.commit for i in queue))
    report.carriers = [i for i in queue if i.commit in here and _is_ancestor(root, head, i.commit)]
    try:
        with stages.of("queue's merges"):
            _stack(root, report, queue, left, ledger_only, merge)
    except TookTooLong:
        report.unknown.append(f"not every item ahead was merged in {within:.0f} s, so a conflict with one was not "
                              "looked for")


#: What judges the size register at a merge: (the clone, the merge's commit, the tip it is made
#: onto) to the findings the merge adds and why it did not judge, where it did not.
SizeJudge = Callable[[Path, str, str], tuple[list[str], str]]


def _judge_size(root: Path, report: Report, judge: SizeJudge) -> None:
    """The report's last merge made a commit, with the tip it was made onto and the item as its
    parents as the integrator's merge has, and judged by `judge`: a row of the size register and the
    change it names can each land in another item, and only their merge holds both."""
    commit = git(root, "commit-tree", report.candidate, "-p", report.onto, "-p", report.head, "-m", "candidate",
                 env=TRIAL_COMMIT_ENV).decode("ascii").strip()
    report.sized, why = judge(root, commit, report.onto)
    if why:
        report.unknown.append(why)


def size_at(root: Path, commit: str, onto: str, within: float = ENDS_SECS) -> tuple[list[str], str]:
    """What `size_register_gate.py --check-at` of the checkout finds of `commit` and not of `onto`,
    read off the scratch objects the merge was written to, and why it did not judge, where it did not; a
    checkout with no such script holds no register to judge."""
    script = root / SIZE_CHECK
    unjudged = "the size register at the merge: "
    if not script.is_file():
        return [], ""
    try:
        done = run_within([sys.executable, "-I", "-B", str(script), "--check-at", commit, "--against", onto],
                          within, str(root), repo_env(root))
    except (TookTooLong, OSError) as err:
        return [], unjudged + str(err)
    said = [line.strip() for line in done.stderr.decode("utf-8", "replace").splitlines() if line.strip()]
    if done.returncode == 0:
        return [], ""
    if done.returncode == 1:
        found = [line.partition("FAIL: ")[2] for line in said if "FAIL: " in line]
        return found or said[-1:] or ["size_register_gate.py --check-at refused it and said nothing"], ""
    return [], unjudged + (said[-1] if said else f"it ended {done.returncode}")


def _derives(root: Path, base: str) -> list[tuple[list[str], list[str]]]:
    """What every landing on `base` writes and from what, as its bx.toml says; nothing where it says
    nothing that reads so."""
    if not _text(root, "ls-tree", "--name-only", base, "--", BX_TOML).strip():
        return []
    try:
        return landing_actions(_text(root, "cat-file", "blob", f"{base}:{BX_TOML}"))
    except ValueError:
        return []


def _stack(root: Path, report: Report, queue: list[Queued], left: list[str], ledger_only: bool,
           merge: Callable[[str, str], tuple[str, set[str]]]) -> None:
    """The items of `queue` that change a path the report's item changes, or the size register,
    merged by `merge` in order onto its base, and the item onto the tip they make: its conflicts
    there, each named with the first item ahead whose tip it is on, and what of it is left its own
    (`left`, what is on the base). An item that changes none of those paths moves nothing this asks
    of the tip; one that changes the register moves what the register judges of the item."""
    base, head = report.base, report.head
    ancestors: dict[tuple[str, ...], tuple[str, set[str]]] = {}
    here = _commits_here(root, (item.commit for item in queue))
    with concurrent.futures.ThreadPoolExecutor(max_workers=GITS_AT_ONCE) as pool:
        asked = {commit: pool.submit(_touched, root, base, commit, ancestors) for commit in {head, *here}}
    touched = {commit: one.result() for commit, one in asked.items()}
    mine = touched[head]
    tips: list[tuple[Queued, str]] = []
    tip = base
    for item in queue:
        if item.commit not in here:
            report.notes.append(f"{item.name()} not judged: its commit {item.commit[:12]} is not in "
                                "this clone")
            continue
        if _is_ancestor(root, item.commit, tip):
            continue
        theirs = touched[item.commit]
        if not mine & theirs and not any(p.startswith(SIZE_PATHS) for p in theirs):
            report.apart.append(item)
            continue
        tree, theirs = merge(tip, item.commit)
        if theirs:
            report.notes.append(f"{item.name()} left out: it conflicts with what lands before it "
                                f"({', '.join(sorted(theirs))}), so the queue returns it")
            continue
        tip = git(root, "commit-tree", tree, "-p", tip, "-p", item.commit, "-m", f"trial {item.id}",
                  env=TRIAL_COMMIT_ENV).decode("ascii").strip()
        report.stacked.append(item)
        tips.append((item, tip))
    if not tips:
        return
    merged, conflicted = merge(tip, head)
    if not conflicted:
        report.onto, report.candidate = tip, merged
    if not ledger_only:
        report.left = _changed(root, tip, merged)
    if not conflicted and not report.bare():
        return
    # Which item ahead it is, asked only of an item that is refused: a merge for each.
    seen: set[str] = set()
    for item, at in tips:
        merged, met = merge(at, head)
        for path in sorted((met & conflicted) - seen):
            report.queue.append(Conflict(path, item, _commits_on(root, path, item.commit, base, head)))
        seen |= met
        before, left = left, _changed(root, at, merged)
        made = [p for p in before if p not in set(left)]
        if made:
            report.held.append((item, made))


def _file_at(root: Path, rev: str, path: str) -> str | None:
    """The text of `path` in the commit or tree `rev`; None where it holds none."""
    try:
        return _text(root, "cat-file", "blob", f"{rev}:{path}")
    except GitError:
        return None


def _rows_made(root: Path, before: str, tree: str, conflicted: set[str]) -> dict[str, list[str]]:
    """The row tables of the notes (doc_rows.py) whose ids `tree`, a merge onto `before`, breaks
    where `before` did not, each path with what doc_rows says of it; a path git left in conflict
    is git's to tell. A row each side added under one name at two places of a file merges
    cleanly, so only the merged tree shows it (doc_rows' contract for its `--check`)."""
    changed = _text(root, "diff-tree", "-r", "-z", "--no-renames", "--name-only", f"{before}^{{tree}}", tree,
                    "--", *ROW_FILES)
    out: dict[str, list[str]] = {}
    for path in (p for p in changed.split("\0") if p and p not in conflicted):
        after = _file_at(root, tree, path)
        if after is None:
            continue
        made = made_findings(path, _file_at(root, before, path) or "", after, closed_ids(ROW_FILES[path]))
        if made:
            out[path] = made
    return out


def _is_manifest(path: str) -> bool:
    return path.rpartition("/")[2] == "Cargo.toml"


def _manifests_made(root: Path, before: str, tree: str, conflicted: set[str]) -> dict[str, list[str]]:
    """The cargo manifests that `tree`, a merge onto `before`, leaves unread where `before` did not,
    each path with why; a path git left in conflict is git's to tell. Two sides that add one key at two
    places of a file merge cleanly, and every build of that workspace then ends before it starts."""
    import lane_graph  # noqa: PLC0415 -- its reader, for a merge that changes a manifest alone

    changed = _text(root, "diff-tree", "-r", "-z", "--no-renames", "--name-only", f"{before}^{{tree}}", tree,
                    "--", ":(glob)**/Cargo.toml")

    def unread(text: str) -> str:
        try:
            lane_graph.read_toml(text)
        except lane_graph.TomlError as err:
            return str(err)
        return ""

    out: dict[str, list[str]] = {}
    for path in (p for p in changed.split("\0") if p and p not in conflicted):
        after = _file_at(root, tree, path)
        why = "" if after is None else unread(after)
        if why and not unread(_file_at(root, before, path) or ""):
            out[path] = [f"cargo does not read it: {why}"]
    return out


def _blob(root: Path, rev: str, path: str) -> str | None:
    try:
        return _text(root, "rev-parse", "--verify", "-q", f"{rev}:{path}").strip()
    except GitError:
        return None


def added_rounds(root: Path, base: str, head: str) -> list[str]:
    """The round descriptors `head` adds to `base`: those of its tree that each of their merge bases lacks. One
    a merge base holds came to main with the item that carried it, and the filing took it out. A file
    of inventory edits is among them only where `base` applied it (`_applied`)."""
    def held(rev: str) -> list[str]:
        listed = _text(root, "ls-tree", "-r", "--name-only", rev, "--", ROUNDS_PENDING)
        return [p for p in listed.splitlines() if p.endswith(".toml")]

    before = {p for at in _text(root, "merge-base", "--all", base, head).split() for p in held(at)}
    return [p for p in held(head) if p not in before
            and (not inventory_edits.is_edits(p) or _applied(root, base, p))]


def _filed(root: Path, rev: str, path: str) -> str | None:
    """The blob of the round descriptor `path` in `rev`, None where `rev` lacks it or its own round leaves it out
    (`round_descriptor.py leave`): a landing of `rev` then deletes the file and files none of it."""
    blob = _blob(root, rev, path)
    if blob is None:
        return None
    beside = _text(root, "ls-tree", "-r", "--name-only", rev, "--", ROUNDS_PENDING).splitlines()
    left = any(Path(path).name in inventory_edits.leaves(_text(root, "show", f"{rev}:{other}"))
               for other in beside if other.endswith(".toml") and other != path and not inventory_edits.is_edits(other))
    return None if left else blob


def uncarried_rounds(root: Path, base: str, head: str, queue: list[Queued] | None) -> list[str]:
    """The round descriptors a landing of `head` on `base` would file that no open item of `queue` files as the
    same blob at the same path; every one of them where the queue was not read (None)."""
    out: list[str] = []
    paths = added_rounds(root, base, head)
    here = _commits_here(root, (item.commit for item in queue or [])) if paths else set()
    for path in paths:
        mine = _filed(root, head, path)
        if mine is None:
            continue
        carried = any(_filed(root, commit, path) == mine for commit in here)
        if not carried:
            out.append(path)
    return out


def rounds_left(root: Path, base: str, head: str, queue: list[Queued]) -> tuple[list[str], str]:
    """The round descriptors `head` adds to `base` whose path no open item of `queue` files, which a
    landing with a round of its own leaves out, and why none is named where that cannot be told. A path
    an open item files in another text is that item's round, and this branch may hold that item's
    commit: left out here it would be gone from what that item lands."""
    paths = added_rounds(root, base, head)
    here = _commits_here(root, (item.commit for item in queue))
    lacking = [item.name() for item in queue if item.commit not in here]
    if paths and lacking:
        return [], (f"whether {_some(paths)} is the round of an open item is not known: the commit of "
                    f"{', '.join(lacking)} is not in this clone")
    return [p for p in paths if all(_filed(root, item.commit, p) is None for item in queue)], ""


def queue_ahead(doc: dict) -> list[Queued]:
    """The open items of `bx --land-queue --json`'s document, in the queue's order (`order`), then those sent
    and not numbered yet (`received`), in the order the integrator takes them in, which the document of a bx
    whose submissions wait for their number may not have; ValueError where it does not read so."""
    order = doc.get("order")
    items = doc.get("items")
    if not isinstance(order, list) or not isinstance(items, list):
        raise ValueError("no order and items")
    by_seq: dict[int, dict] = {}
    for item in items:
        if isinstance(item, dict) and isinstance(item.get("seq"), int):
            by_seq[item["seq"]] = item
    out: list[Queued] = []
    for seq in order:
        item = by_seq.get(seq)
        if item is None or not isinstance(item.get("commit"), str) or not isinstance(item.get("id"), str):
            raise ValueError(f"open item {seq} has no commit and id")
        if item.get("state", "open") != "open":
            continue
        branch = item.get("branch")
        out.append(Queued(seq, item["id"], item["commit"], branch if isinstance(branch, str) else ""))
    received = doc.get("received", [])
    if not isinstance(received, list):
        raise ValueError("what it received is no list")
    numbered = {item.get("id") for item in by_seq.values()}
    for item in received:
        if not isinstance(item, dict) or not isinstance(item.get("commit"), str) or not isinstance(item.get("id"), str):
            raise ValueError("a received item has no commit and id")
        if item["id"] not in numbered:
            out.append(Queued(None, item["id"], item["commit"]))
    return out


def id_of(doc: dict, seq: str) -> str | None:
    """The id of the item, open or ended, that `bx --land-queue --json`'s document gives the number `seq`."""
    items = doc.get("items")
    for item in items if isinstance(items, list) else []:
        if isinstance(item, dict) and str(item.get("seq")) == seq and isinstance(item.get("id"), str):
            return item["id"]
    return None


def find_bx(name: str = "bx") -> str | None:
    """The program of bx named `name` where `scripts/land.sh` finds bx: on PATH, else ~/.local/bin."""
    found = shutil.which(name)
    if found:
        return found
    home = Path(os.path.expanduser("~/.local/bin"), name)
    return str(home) if os.access(home, os.X_OK) else None


def queue_doc(root: Path, bx: str) -> tuple[dict | None, str]:
    """What `bx --land-queue --json` says, or None and why it said nothing."""
    done = subprocess.run([bx, "--land-queue", "--json"], cwd=root, capture_output=True, check=False)
    if done.returncode != 0:
        said = done.stderr.decode("utf-8", "replace").strip().splitlines()
        return None, f"bx --land-queue --json ended {done.returncode}: {said[-1] if said else 'no word'}"
    try:
        doc = json.loads(done.stdout)
    except ValueError as err:
        return None, f"bx --land-queue --json does not read as the queue: {err}"
    return (doc, "") if isinstance(doc, dict) else (None, "bx --land-queue --json does not read as the queue: no object")


def read_queue(root: Path, bx: str) -> tuple[list[Queued] | None, str]:
    """The queue's open items as `bx --land-queue --json` says them, or None and why not."""
    doc, why = queue_doc(root, bx)
    try:
        return (None, why) if doc is None else (queue_ahead(doc), "")
    except ValueError as err:
        return None, f"bx --land-queue --json does not read as the queue: {err}"


def cmd_id_of(root: Path, bx: str | None, seq: str) -> int:
    doc, why = queue_doc(root, bx) if bx else (None, "no bx on PATH or at ~/.local/bin/bx")
    found = None if doc is None else id_of(doc, seq)
    if found is None:
        print(f"land preflight: the id of item {seq} is not known: {why or 'the queue has no item of that number'}",
              file=sys.stderr)
        return EXIT_USAGE
    print(found)
    return EXIT_OK


def _fetched(root: Path, refs: list[str]) -> bool:
    try:
        git(root, "fetch", "-q", "--refmap=", "--no-tags", "--no-write-fetch-head", REMOTE, *refs)
    except GitError:
        return False
    return True


def fetch_items(root: Path, items: list[Queued]) -> None:
    """Fetch the commits of `items` the clone lacks from their refs; one still missing after it is
    named by `preflight`."""
    for pattern in ITEM_REFS:
        here = _commits_here(root, (i.commit for i in items))
        refs = [pattern.format(target=TARGET, id=i.id) for i in items if i.commit not in here]
        # In one call; a ref the remote no longer has fails it whole, and then each in its own.
        if refs and not _fetched(root, refs) and len(refs) > 1:
            for ref in refs:
                _fetched(root, [ref])


@dataclass
class Asked:
    """A gate as it runs: its process, the file it prints to, when it was started and had ended, and what it used."""

    gate: TipGate
    run: subprocess.Popen
    said: IO[bytes]
    began: float
    ended: float = 0.0
    used: float | None = None
    waits: threading.Thread | None = None
    #: Where each `cargo` it runs is named until it has ended by itself (`cargo_noted`).
    runs: Path | None = None


def cargo_noted(at: Path, cargo: str) -> None:
    """Write `cargo` at `at`, which runs the `cargo` given and names it, for as long as it has not ended by itself, by a
    file in the directory RUNS_IN says: one is left there where a signal ended it or this shell. Such a signal ends one
    program of a gate and not the gate, which reads it as cargo's refusal and refuses the item."""
    at.write_text(
        f'#!/bin/sh\n[ -d "${{{RUNS_IN}:-}}" ] || exec {shlex.quote(cargo)} "$@"\n'
        f'one="${RUNS_IN}/$$"\necho "cargo ${{1:-}}" >"$one"\n{shlex.quote(cargo)} "$@"\nended=$?\n'
        '[ "$ended" -gt 128 ] || rm -f "$one"\nexit "$ended"\n', encoding="utf-8")
    at.chmod(0o755)


def cut_off(one: Asked) -> list[str]:
    """What the gate `one`, which has ended, ran that a signal ended."""
    if one.runs is None:
        return []
    return sorted({path.read_text(encoding="utf-8", errors="replace").strip() for path in one.runs.iterdir()})


class Gates:
    """`gates`, started side by side in the checkout `at` of `merged`, the merge of an item onto `base`: `told`
    waits for them, or for the first that refuses, and says what they said; `end` ends what still runs. `ask_in` is the checkout bx is asked
    from for a binary they need; with `builds` false one that is not kept is not made, and its gates do not judge."""

    def __init__(self, at: Path, base: str, merged: str, gates: tuple[TipGate, ...], within: float = ENDS_SECS,
                 clock: Callable[[], float] = still, ask_in: Path | None = None, builds: bool = True,
                 cargo: str | None = None) -> None:
        self.within = within
        self.notes: list[str] = []
        self.unknown: list[str] = []
        self.refused: list[tuple[TipGate, str]] = []
        self.running: list[Asked] = []
        #: Each gate as it ends.
        self.ending: SimpleQueue[Asked] = SimpleQueue()
        env = {**clean_env(), **({ASK_IN: str(ask_in)} if ask_in is not None else {}),
               **({} if builds else {TOOL_BUILD: "none"})}
        self.noted = tempfile.TemporaryDirectory(prefix="wz-land-runs-", ignore_cleanup_errors=True)
        cargo = cargo or shutil.which("cargo")
        if cargo is not None:
            found = Path(self.noted.name, "bin")
            found.mkdir()
            cargo_noted(found / "cargo", cargo)
            env["PATH"] = os.pathsep.join([str(found), env.get("PATH", os.defpath)])
        scripts = sorted({gate.script for gate in gates})
        held = set(_text(at, "ls-tree", "--name-only", merged, "--", *scripts).splitlines()) if scripts else set()
        for gate in gates:
            if gate.script not in held:
                self.notes.append(f"gate {gate.name} was not run: the merge has no {gate.script}")
                continue
            if gate.reads and not _text(at, "diff", "--name-only", base, merged, "--", *gate.reads).strip():
                continue
            # Files, so a gate that says much is not held by a pipe nobody reads yet.
            said = tempfile.TemporaryFile()
            runs = Path(self.noted.name, str(len(self.running)))
            runs.mkdir(exist_ok=True)
            with tempfile.TemporaryFile() as asked:
                if gate.program:
                    asked.write(f"refs/heads/{TARGET} {merged} refs/heads/{TARGET} {base}\n".encode("ascii"))
                    asked.seek(0)
                began = clock()
                try:
                    run = subprocess.Popen(gate.argv(base, merged), cwd=at, env={**env, RUNS_IN: str(runs)}, stdin=asked, stdout=said,
                                           stderr=subprocess.STDOUT, start_new_session=True)
                except OSError as err:
                    said.close()
                    self.unknown.append(f"gate {gate.name} was not run: {err}")
                    continue
            one = Asked(gate, run, said, began, runs=runs)

            def wait(one: Asked = one) -> None:
                one.used = cpu_of(one.run.pid)
                one.run.wait()
                one.ended = clock()
                self.ending.put(one)

            one.waits = threading.Thread(target=wait, daemon=True)
            one.waits.start()
            self.running.append(one)

    def _ended(self, refused: bool, every: bool) -> tuple[list[Asked], bool]:
        """The gates that end in the time given, and whether a refusal cut the wait for the others: `refused`, one
        that stood before, or a gate's. With `every` none cuts it."""
        ends = time.monotonic() + self.within
        ended: list[Asked] = []
        while len(ended) < len(self.running):
            cut = refused and not every
            try:
                one = self.ending.get_nowait() if cut else self.ending.get(timeout=max(0.0, ends - time.monotonic()))
            except Empty:
                return ended, cut
            ended.append(one)
            refused = refused or refuses(one.run.returncode) and not cut_off(one)
        return ended, False

    def told(self, stages: Stages, refused: bool = False, every: bool = False) -> tuple[list[tuple[TipGate, str]], list[str], list[str]]:
        """The gates that refuse the merge, each with why (`why_shown`); what those that pass say
        of it; and why each that did not judge it did not. A status reads as the hook reads it
        (scripts/lib/push-verdict.sh), and each gate's own seconds are kept in `stages`.

        An item `refused` already, or by a gate, is answered with what has ended by then: a gate may wait minutes for a
        binary to be made, and the submissions after this one wait for its answer. The notes name the gates that were
        not waited for. `every` waits for them all."""
        ended, cut = self._ended(refused, every)
        if left := [one.gate.name for one in self.running if cut and one not in ended]:
            self.notes.append(f"not waited for, as the item is refused: gate {', '.join(left)}")
        for one in self.running:
            name = one.gate.name
            if one not in ended:
                if not cut:
                    self.unknown.append(f"gate {name} did not end in {self.within:.0f} s")
                continue
            stages.took.append((f"gate {name}", one.ended - one.began))
            if one.used is not None:
                stages.used.append((f"gate {name}", one.used))
            one.said.seek(0)
            words = one.said.read().decode("utf-8", "replace")
            status = one.run.returncode
            if status == 0:
                # What the landing writes on the candidate refuses nothing, and is not left unsaid.
                self.notes += [line for line in words.splitlines() if line.startswith(LANDING_WRITES)]
                self.notes += [f"gate {name}: {' '.join(line.split())}" for line in words.splitlines()
                               if one.gate.tells and line.startswith("  ")]
                parts = ((PART_TOOK.search(line), line) for line in words.splitlines() if not line.startswith("  "))
                self.notes += [f"gate {name}: {line}" for took, line in parts
                               if took and float(took[1]) >= PART_SHOWN_SECS]
                continue
            if not refuses(status):
                why = " | ".join(why_shown(words, WHY_SHOWN))
                self.unknown.append(f"gate {name} could not judge it (rc {status}): {why}")
            elif cut := cut_off(one):
                # What the gate says then is of its program's end, which says nothing of the item.
                why = " | ".join(why_shown(words, WHY_SHOWN))
                self.unknown.append(f"gate {name} could not judge it, a signal ended its {', '.join(cut)} (rc {status}): {why}")
            else:
                self.refused.append((one.gate, "\n".join(why_shown(words, GATE_LINES_SHOWN))))
        return self.refused, self.notes, self.unknown

    def end(self) -> None:
        for one in self.running:
            if one.run.poll() is None:
                end_group(one.run)
            if one.waits is not None:
                one.waits.join()
            one.said.close()
        self.running = []
        self.noted.cleanup()


def binary_at_hand(root: Path, at: Path) -> bool:
    """Whether the gates of tools/wz-verify answer in the checkout `at` with nothing built. False only where that is said."""
    if not (at / WZ_VERIFY).is_file():
        return True
    done = subprocess.run(["bash", WZ_VERIFY, "--at-hand"], cwd=at, env={**clean_env(), ASK_IN: str(root)},
                          stdin=subprocess.DEVNULL, capture_output=True, check=False)
    return done.returncode != NOT_AT_HAND


def binary_made(root: Path, commit: str, base: str, within: float) -> str:
    """The gates' binary of `commit` put on `base`, made and kept; why it was not, where it was not."""
    with tempfile.TemporaryDirectory(prefix="wz-landing-", ignore_cleanup_errors=True) as held:
        at = Path(held, "tree")
        try:
            if not candidate(root, base, commit, at, within):
                return f"{commit[:12]} conflicts with {base[:12]}"
            done = run_within(["bash", WZ_VERIFY, "--build"], within, str(at), {**clean_env(), ASK_IN: str(root)})
        except (GitError, TookTooLong, OSError) as err:
            return f"the binary of the gates was not made: {err}"
    if done.returncode == 0:
        return ""
    said = why_shown((done.stdout + done.stderr).decode("utf-8", "replace"), WHY_SHOWN)
    return f"{WZ_VERIFY} --build ended {done.returncode}: {' | '.join(said)}"


def refuses(status: int) -> bool:
    """Whether a gate that ended `status` refuses the item: one that ended 2, was ended or was not found judged nothing."""
    return 0 < status < 126 and status != 2


def merge_gates(at: Path, base: str, merged: str) -> tuple[TipGate, ...]:
    """The gates of the hook `merged` holds (`hook_gates`); none where neither it nor `base` holds one."""
    hook = _file_at(at, merged, HOOK)
    if hook is None:
        if _file_at(at, base, HOOK) is not None:
            raise GitError(f"the merge has no {HOOK}, which main's tip holds: nothing says what judges it")
        return ()
    try:
        return hook_gates(hook)
    except ValueError as err:
        raise GitError(str(err)) from None



def declaration_refusal(text: str, reader: str | None) -> tuple[str, str]:
    """Why the integrator's reader of bx.toml, `bx-fleet decl validate` at `reader`, refuses `text`
    (its words from the parse error on, warnings left out), and a note where it did not judge it;
    each empty where there is none."""
    if reader is None:
        return "", f"{BX_TOML} was not read as the integrator reads it: no bx-fleet on PATH or at ~/.local/bin"
    with tempfile.TemporaryDirectory(prefix="wz-land-declares-") as held:
        path = Path(held, BX_TOML)
        path.write_bytes(text.encode("utf-8"))
        try:
            # No registry: whether a name in the file is one of the fleet's is not the integrator's question.
            done = subprocess.run([reader, "decl", "validate", "--no-registry", str(path)], cwd=held,
                                  stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                  text=True, errors="replace", check=False)
        except OSError as err:
            return "", f"{BX_TOML} was not read as the integrator reads it: {err}"
        said = [line.replace(f"{held}/", "") for line in done.stdout.splitlines() if line.strip()]
    if done.returncode == 0:
        return "", ""
    said = [line for line in said if not line.startswith(f"{BX_TOML}: warning:")]
    if done.returncode != 1:
        return "", (f"{BX_TOML} was not read as the integrator reads it: bx-fleet decl validate ended "
                    f"{done.returncode}: {said[-1] if said else 'no word'}")
    # A file whose tables do not parse is also told as what it is not, the shorthand of one.
    start = next((n for n, line in enumerate(said) if "parse error" in line), 0)
    return "\n".join(said[start:][:GATE_LINES_SHOWN]) or "bx-fleet decl validate refused it and said nothing", ""


def check_declaration(root: Path, rev: str, reader: str | None, index: str | None = None) -> int:
    """`--declaration <rev>`: whether the integrator's reader takes the bx.toml of `rev`, or of the index
    (`:`), the one at `index` where a hook names it: `git commit -- <paths>` builds one of its own, and
    the repository's still holds the text before the commit. Where nothing read it, the end is 2 and
    what was missing is said."""
    held = git(root, "show", f"{'' if rev == ':' else rev}:{BX_TOML}",
               env={"GIT_INDEX_FILE": os.path.abspath(index)} if index else None).decode("utf-8", "replace")
    refused, unread = declaration_refusal(held, reader)
    for line in refused.splitlines():
        print(f"land-preflight: {line}", file=sys.stderr)
    if unread:
        print(f"land-preflight: {unread}", file=sys.stderr)
    return EXIT_FAIL if refused else EXIT_USAGE if unread else EXIT_OK


def to_generate(root: Path, changed: list[str], head: str) -> list[Generator]:
    """The generators of `GENERATORS` that read one of `changed`, the paths `head` changes of what it lands on,
    less one whose files `head` carries, none of them stale."""
    if not _text(root, "ls-tree", "--name-only", head, "--", BX_TOML).strip():
        return []
    text = _text(root, "cat-file", "blob", f"{head}:{BX_TOML}")
    try:
        derive = read_decl_toml(bx_section(text, "land")).get("land", {}).get("derive", [])
        actions = read_decl_toml(text).get("actions", {})
    except ValueError:
        return []
    # Here and not above: it imports what every derive files with, which no other item needs.
    from bx_patterns import may_overlap

    asks: list[Generator] = []
    for name, stale in GENERATORS:
        if name not in derive:
            continue
        action = actions.get(name, {})
        read = [p for p in changed if any(may_overlap(i, p) for i in action.get("inputs", []))]
        if not read or stale and any(may_overlap(o, p) for o in action.get("outputs", []) for p in changed) and subprocess.run(
                [sys.executable, "-I", "-B", stale, "--check", head], cwd=root, stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False).returncode == 0:
            continue
        asks.append(Generator(name, read, tuple(action.get("inputs", []))))
    return asks


def submodules_of(copy: Path) -> None:
    """The submodules of the worktree `copy` at the commits its checkout records, as bx lays a commit out from it."""
    if not (copy / ".gitmodules").is_file():
        return
    program = find_bx("bx-wt")
    if program is None:
        raise GitError("no bx-wt on PATH or in ~/.local/bin: it moves the submodules with the commit")
    done = subprocess.run([program, "submodules", "--owned", str(copy)], stdin=subprocess.DEVNULL, capture_output=True,
                          text=True, check=False)
    if done.returncode != 0:
        raise GitError(f"bx-wt submodules --owned {copy} ended {done.returncode}: {(done.stderr or done.stdout).strip()[-300:]}")


def own_copy(root: Path, name: str, tip: str, submodules: Callable[[Path], None] = submodules_of) -> Path:
    """The worktree `name` of the clone at `tip`: made the first time, moved after that, and made again where git cannot
    move it (a move that was ended leaves its lock). Who holds the lock it is the copy of alone moves it."""
    common = common_dir_of(root)
    copy = common.parent.joinpath(*COPIES, name)
    unhooked = ("-c", "core.hooksPath=/dev/null")
    try:
        if not (copy / ".git").is_file():
            raise GitError("no worktree is there")
        git(copy, *unhooked, "checkout", "-q", "--detach", "--force", tip)
    except GitError:
        shutil.rmtree(copy, ignore_errors=True)
        copy.parent.mkdir(parents=True, exist_ok=True)
        # Twice: over the entry of a worktree that is gone, and over that entry's lock.
        git(root, *unhooked, "worktree", "add", "-q", "--force", "--force", "--detach", "--lock", "--reason",
            f"the landing runs in it as {name} (scripts/lib/land_preflight.py, own_copy)", str(copy), tip)
    submodules(copy)
    return copy


def generator_key(root: Path, commit: str, asks: list[Generator]) -> str:
    """The name of what the generators `asks` read of `commit`: two items of one name have one result."""
    from bx_patterns import covered

    said = hashlib.sha256()
    for line in _text(root, "ls-tree", "-r", "-z", "--full-tree", commit).split("\0"):
        path = line.partition("\t")[2]
        said.update("".join(f"{gen.action} {line}\0" for gen in asks if path and covered(gen.inputs, path)).encode())
    return said.hexdigest()


def to_preview(root: Path, at: Path, merged: str, key: str, asks: list[Generator]) -> None:
    """Keep what `previewed` runs for the `key`: `merged`, a commit of the checkout `at`, and the actions `asks` names.
    Every merge of one key holds the same for them."""
    held = common_dir_of(root) / MAKING_HOME
    held.mkdir(exist_ok=True)
    git(root, "fetch", "-q", "--no-tags", "--no-write-fetch-head", "--refmap=", str(at), merged)
    made = held / f"{key}.{os.getpid()}.tmp"
    made.write_text(" ".join([merged, *(gen.action for gen in asks)]) + "\n", encoding="utf-8")
    os.replace(made, held / f"{key}.on")


def previewed(root: Path, commit: str, key: str, bx: str, within: float) -> tuple[str, str]:
    """What the queue would return `commit` for once it derived it, and why there is no answer, where there is none; both empty
    where it takes it. The actions of its `key` (`generator_key`, `to_preview`) are run on the merge as the integrator runs
    them, by bx in a worktree of the clone, and bx keeps each result for the integrator by what the action read. One runs
    at a time there.

    `bx --land-preview <commit> --onto main` is the call this is for (bx RFC 0024, 4.5h), and up to bx 45 it is not made:
    it writes the queue's merge drivers into the clone's `info/attributes`, over the `.gitattributes` of every worktree, and
    gate 0d then refuses the merges of them all. Take this back once bx 46, which gives them to its own worktree, is
    installed."""
    import fcntl  # noqa: PLC0415 -- not on Windows, where nothing submits

    try:
        at = common_dir_of(root) / MAKING_HOME
        at.mkdir(exist_ok=True)
        merged, *names = (at / f"{key}.on").read_text(encoding="utf-8").split()
        with open(at / f"{GENERATES}.lock", "a", encoding="utf-8") as turn:
            fcntl.flock(turn, fcntl.LOCK_EX)
            done = run_within([bx, "--actions", "--", *names], within, str(own_copy(root, GENERATES, merged)), clean_env())
    except (GitError, TookTooLong, OSError) as err:
        return "", f"what the landing derives of it did not run: {err}"
    if done.returncode == 0:
        return "", ""
    said = "\n".join(why_shown((done.stdout + done.stderr).decode("utf-8", "replace"), GATE_LINES_SHOWN)) or "bx said nothing"
    if done.returncode == 1:
        return said, ""
    return "", f"bx --actions -- {' '.join(names)} ended {done.returncode}: {' | '.join(said.splitlines()[-WHY_SHOWN:])}"


def making_started(root: Path, bx: str, commit: str, *what: str) -> str:
    """Start `what` of `commit` apart from this call (land_making.py: --key or --judge), and what that came to in words."""
    done = subprocess.run([sys.executable, "-I", "-B", str(Path(__file__).resolve().with_name("land_making.py")), "--start", commit,
                           *what, "--bx", bx], cwd=root, stdin=subprocess.DEVNULL, capture_output=True, text=True, check=False)
    return (done.stdout + done.stderr).strip()


def cmd_ahead(root: Path, bx: str | None, head: str = "HEAD", base: str = BASE) -> int:
    """`--ahead`: the commits of the open items, fetched, one a line in the queue's order. An item landed now
    lands after every one of them; one whose commit cannot be fetched is said and left out. Then the
    round descriptors of `head` its landing leaves out (`rounds_left`)."""
    queue, why = read_queue(root, bx) if bx is not None else (None, "no bx on PATH or at ~/.local/bin/bx")
    if queue is None:
        print(f"land preflight: the queue was not read: {why}", file=sys.stderr)
        return EXIT_USAGE
    fetch_items(root, queue)
    here = _commits_here(root, (item.commit for item in queue))
    for item in queue:
        if item.commit in here:
            print(f"item {item.commit}")
        else:
            print(f"land preflight: {item.name()} is left out: its commit is not in this clone", file=sys.stderr)
    try:
        left, unknown = rounds_left(root, base, head, queue)
    except GitError as err:
        print(f"land preflight: {err}", file=sys.stderr)
        return EXIT_USAGE
    for path in left:
        print(f"round {path}")
    if unknown:
        print(f"land preflight: {unknown}", file=sys.stderr)
    return EXIT_OK


def _ahead_of(root: Path, bx: str, stages: Stages) -> tuple[list[Queued] | None, str]:
    """The queue's open items (`read_queue`), the commits the clone lacks fetched."""
    with stages.of("queue"):
        queue, why = read_queue(root, bx)
    if queue:
        with stages.of("fetch"):
            fetch_items(root, queue)
    return queue, why


def main_red(root: Path) -> list[str]:
    """What the judge of the queue's forms last said of main, nothing where it said nothing."""
    try:
        common = common_dir_of(root)
        return Path(common, *MAIN_RED).read_text(encoding="utf-8").splitlines()
    except (GitError, OSError):
        return []


def run_check(root: Path, bx: str | None, new_round: bool = False, ledger_only: bool = False,
              head: str = "HEAD", base: str = BASE, gates: tuple[TipGate, ...] | None = None,
              reader: str | None = None, clock: Callable[[], float] = still, left: tuple[str, ...] = (),
              within: float = ENDS_SECS, alone: bool = False, making: Path | None = None,
              starts: Callable[..., str] | None = None, later: Path | None = None) -> int:
    """`--check`, or, `alone`, `--tip`: the same judgment of the item and main as the clone holds it, by the same
    gates, with nothing asked of the queue or the remote, and nothing waited for that has to be built.

    Of an item a generator has to run for, `--check` waits for it, or with `making` writes its key there and ends in
    EXIT_MAKING; `--tip` has it started by `starts` (the commit and what land_making.py is asked of it), whose words it
    says. With `later`, the binary of the gates is not waited for either: where one of them needs it, all of this is asked
    again by who makes it, so what has no answer here is not judged by nobody, and what `later` holds is asked of them.

    `gates` are `TIP_GATES` where none are given: named here and by no default, which whoever imports this module
    reads, and with it each path a gate judges by (lane_digest.py)."""
    gates = TIP_GATES if gates is None else gates
    stages = Stages(clock)
    notes: list[str] = []
    queue: list[Queued] | None = None
    started: Gates | None = None
    apart = False
    kept = True
    # Its cleanup takes what bx placed too, whose directories are read-only.
    with (tempfile.TemporaryDirectory(prefix="wz-landing-", ignore_cleanup_errors=True) as held,
          concurrent.futures.ThreadPoolExecutor(max_workers=2) as aside):
        # The network is waited for beside the checkout, which needs none of it, and what the drivers import is read.
        ahead = aside.submit(_ahead_of, root, bx, stages) if bx is not None and not alone else None
        try:
            tip, item = (_text(root, "rev-parse", "--verify", f"{rev}^{{commit}}").strip() for rev in (base, head))
            at, merged, land, keeping = root, "", None, None
            if not _is_ancestor(root, item, tip):
                with stages.of("candidate"):
                    at = Path(held, "tree")
                    merged = candidate(root, tip, item, at, within)
                    land = checkout_land_merges(at)
                    keeping = aside.submit(_kept_merges, at, land).result
            if merged:
                # Beside everything below, which waits on the network and on git's merges.
                if alone or later is not None:
                    with stages.of("binary"):
                        kept = binary_at_hand(root, at)
                with stages.of("start"):
                    asked = merge_gates(at, tip, merged) + (() if ledger_only else gates)
                    started = Gates(at, tip, merged, asked, within, clock, root, kept and not alone)
            if ahead is not None:
                queue, why = ahead.result()
                if queue is None:
                    notes.append(f"the queue was not read: {why}")
            elif not alone:
                notes.append("the queue was not read: no bx on PATH or at ~/.local/bin/bx")
            report = preflight(at, tip, item, queue, land, new_round, ledger_only, stages, within, name=base,
                               keeping=keeping)
            report.alone = alone
            if new_round:
                report.rounds = [p for p in uncarried_rounds(root, tip, item, queue) if p not in left]
            if report.declares is not None:
                with stages.of("declaration"):
                    report.unread, unjudged = declaration_refusal(report.declares, reader)
                notes += [unjudged] if unjudged else []
            # Of an item refused already too, so its author is told what is known. A lane that asks for itself holds
            # nobody up, and builds nothing.
            if started is not None:
                report.gates, said, unknown = started.told(stages, report.refused(), every=alone)
                notes += said
                if unknown and not kept:
                    # Each line of it begins with the gate and its name.
                    names = ", ".join(why.split(maxsplit=2)[1] for why in unknown)
                    if later is not None:
                        notes.append("the binary of the gates is kept nowhere for these sources, so these have not judged the item "
                                     f"yet: gate {names}")
                        apart, unknown = not (report.refused() or report.unknown), []
                    elif starts is not None:
                        # For one a gate refuses too: its repair is judged by the same binary, where that is not what it repairs.
                        notes.append(f"the binary of the gates is kept nowhere for these sources: {starts(item, '--judge', tip)}")
                report.unknown += unknown
                if apart:
                    later.write_text("\n".join(["--judge", tip, *(["--ledger-only"] if ledger_only else [])]) + "\n", encoding="utf-8")
            # Last, since it may take minutes: of an item nothing else refuses or leaves unjudged.
            if merged and not (report.refused() or report.unknown or ledger_only or apart):
                with stages.of("generated code"):
                    changed = _text(at, "diff", "--name-only", "--no-renames", "-z", tip, merged).split("\0")
                    report.generators = to_generate(at, sorted(p for p in changed if p), merged)
                    names = " and ".join(gen.action for gen in report.generators)
                    key = generator_key(at, merged, report.generators) if names else ""
                    if names and (bx is not None or starts is not None):
                        to_preview(root, at, merged, key, report.generators)
                    if names and alone:
                        notes.append(f"the item changes what {names} reads: " + (
                            starts(item, "--key", key) if starts is not None else "whether it takes that is asked where it is submitted"))
                    elif names and bx is None:
                        report.unknown.append(f"{names} did not run on the merge: no bx on PATH or at ~/.local/bin/bx")
                    elif names and (making is not None or later is not None):
                        if later is not None:
                            later.write_text(f"--key\n{key}\n", encoding="utf-8")
                        else:
                            making.write_text(f"{key}\n", encoding="utf-8")
                        notes.append(f"the item changes what {names} reads: it is submitted once that ran on it")
                        apart = True
                    elif bx is not None and names:
                        print(f"land preflight: the item changes what {names} reads: bx derives it as the landing does, or takes "
                              "the result it keeps; the integrator takes this one", flush=True)
                        report.ungenerated, unasked = previewed(root, item, key, bx, GENERATES_SECS)
                        report.unknown += [unasked] if unasked else []
        except GitError as err:
            print(f"land preflight: {err}", file=sys.stderr)
            return EXIT_USAGE
        finally:
            if started is not None:
                started.end()
    report.notes += notes
    print(stages.line())
    stream = sys.stderr if report.refused() or report.unknown else sys.stdout
    for line in report.lines():
        print(line, file=stream)
    if known := main_red(root):
        print("land preflight: main is red, which this item is not refused for; a red of these forms on the item is main's "
              "where the error is the same")
        print("\n".join(f"  {line}" for line in known))
    if report.refused():
        return EXIT_FAIL
    if queue is None and not (report.nothing or alone):
        print("land preflight: what the queue's open items hold is not known, so whether this one has "
              "anything of its own is not", file=sys.stderr)
        return EXIT_USAGE
    if report.unknown:
        return EXIT_USAGE
    return EXIT_MAKING if apart else EXIT_OK


def land_script_arms(expect: Callable[..., None]) -> None:
    """`scripts/land.sh` itself, run in a fixture repository whose remote is itself and whose queue is
    a program that says one open item and keeps what is submitted to it."""
    import fcntl  # noqa: PLC0415 -- not on Windows, where nothing submits

    with Fixture() as fx:
        root = fx.root
        for key, value in (("core.hooksPath", "/dev/null"), ("commit.gpgsign", "false"), ("gc.auto", "0")):
            git(root, "config", key, value)
        git(root, "remote", "add", REMOTE, str(root))
        # A copy: a state with a link out of the tree is one no validation is recorded of.
        # Of the modules it holds what land.sh runs and that imports: all of them, with the doors, are more than a passing
        # directory is given.
        runs = re.findall(r"scripts/lib/(\w+)\.py", (REPO_ROOT / "scripts/land.sh").read_text(encoding="utf-8"))
        needed = import_closure(REPO_ROOT, sorted({*runs, "changed_gate_selftests", "tool_memory"}))[0]
        shutil.copytree(REPO_ROOT / "scripts", root / "scripts", ignore=lambda at, names: [
            name for name in names if name == "__pycache__"
            or (Path(at).name == "lib" and name.endswith(".py") and name[:-3] not in needed)])
        # The filing's own check reads a store and a gate binary (run-ci.sh, Layer C0i): here it says what it
        # was asked of, and refuses a round of one word.
        (root / "scripts/file-round.sh").write_text(
            '[ "$*" = --check ] || exit 2\nfor f in docs/rounds/pending/*.toml; do\n    [ -f "$f" ] || continue\n'
            '    ! grep -qs "^leaves = .*\\"${f##*/}\\"" docs/rounds/pending/*.toml || continue\n'
            '    echo "asked of $f"\n    ! grep -q unshaped "$f" || { echo "a bullet is wrapped" >&2; exit 1; }\ndone\n',
            encoding="utf-8")
        # The compile of the queue's tip outlives the call and asks the fleet, and what is said of main asks the queue (the
        # own arms of queue_forms.py and postsubmit_forms.py): here each says how it was called, and a wait is told of a red
        # where the file `red` is.
        (root / "scripts/lib/postsubmit_forms.py").write_text(
            "import pathlib, sys\nwith open(pathlib.Path('.git/fx-bin') / 'main-forms', 'a') as f:\n"
            "    print(*sys.argv[1:], file=f)\n", encoding="utf-8")
        (root / "scripts/lib/queue_forms.py").write_text(
            "import pathlib, sys, time\nat = pathlib.Path('.git/fx-bin')\n"
            "with open(at / 'forms', 'a') as f:\n    print(*sys.argv[1:], file=f)\n"
            "if sys.argv[1] == '--watch':\n    if (at / 'red').exists():\n        sys.exit(5)\n    time.sleep(600)\n",
            encoding="utf-8")
        # main holds the preflight and what it imports, and the script of no gate it could do without, so none is
        # asked of an item here but the gates of tools/wz-verify, which a script stands for.
        spared = {SIZE_CHECK, *(gate.script for gate in TIP_GATES)} - {"scripts/lib/git_tree.py", "scripts/lib/row_table.py"}
        program = "scripts/lib/land_preflight.py"
        imported = {f"scripts/lib/{name}.py" for name in import_closure(root, ["land_making", "tool_memory"])[0]}
        tools = root / ".git" / "fx-bin"
        tools.mkdir()
        # The gates of tools/wz-verify: their binary is at hand while `built` is there, and gate `change` makes it once
        # `hold` is gone. One left behind by a selftest that was killed ends with it.
        (tools / "built").touch()
        (root / WZ_VERIFY).write_text(
            f'cd "{tools}"\ncase "$1" in\n--at-hand) [ -f built ] || exit {NOT_AT_HAND} ;;\nchange) [ ! -f built ] || exit 0\n'
            f'    [ "${TOOL_BUILD}" != none ] || exit 2\n    echo "$3" >>judged\n'
            f'    while [ -f hold ]; do kill -0 {os.getpid()} || exit 2; sleep 0.1; done; : >built ;;\nesac\n', encoding="utf-8")
        git(root, "add", "--", *sorted(imported - spared), WZ_VERIFY, "scripts/lib/tool_budgets.toml", "scripts/host-bench")
        start = fx.commit({"a.txt": "a\n", "b.txt": "b\n"})
        git(root, "checkout", "-q", "-b", "work")
        git(root, "branch", "-f", TARGET, start)
        queued = fx.commit({"a.txt": "the open item's\n"})
        own = fx.commit({"b.txt": "this item's own\n"})

        (tools / "queue.json").write_text(json.dumps({"order": [7], "items": [
            {"seq": 7, "id": "id7", "commit": queued, "branch": "b7", "state": "open"}]}), encoding="utf-8")
        bx = tools / "bx"
        bx.write_text('#!/bin/sh\nhere="$(dirname "$0")"\ncase "$1" in\n'
                      '--land-queue) cat "$here/queue.json"; [ ! -f "$here/aside" ] || sh "$here/aside" ;;\n'
                      '--land) echo "$2" >>"$here/submitted" && cat "$here/item" ;;\n'
                      '--land-wait) echo "waited for $2"; [ ! -f "$here/red" ] || exec sleep 600; exit "$(cat "$here/ended")" ;;\n'
                      "*) exit 2 ;;\nesac\n", encoding="utf-8")
        bx.chmod(0o755)
        (tools / "item").write_text("item 9 id9\n", encoding="utf-8")
        told = []
        for name in ("decision", "changes", "verification", "carry"):
            (tools / name).write_text(f"{name}\n", encoding="utf-8")
            told += [f"--{name}-file", str(tools / name)]
        told = ["--", *told, "--impact", "a/b"]
        env = {**clean_env(), **FIXTURE_COMMIT_ENV, "WZ_VALIDATE_CACHE": str(tools / "passes"), "PATH": f"{tools}{os.pathsep}{os.environ.get('PATH', '')}"}

        def land(at: str, *args: str) -> tuple[int, str, list[str], str]:
            """land.sh in the folder at `at`: its status, its words, what it submitted, HEAD after."""
            git(root, "reset", "-q", "--hard", at)
            (tools / "submitted").unlink(missing_ok=True)
            done = subprocess.run(["bash", "scripts/land.sh", *args], cwd=root, env=env, capture_output=True,
                                  text=True, check=False)
            took = (tools / "submitted").read_text(encoding="utf-8").split() if (tools / "submitted").exists() else []
            return done.returncode, done.stdout + done.stderr, took, _text(root, "rev-parse", "HEAD").strip()

        # Red when land.sh submits a HEAD nobody named.
        rc, said, took, _ = land(own, *told)
        expect("land.sh: a call that names no commit is refused, and says the line to land by hand",
               rc == 2 and took == [] and f"bash scripts/land.sh --commit {own[:12]}" in said, (rc, said))
        rc, said, took, _ = land(own, "--commit", "HEAD")
        expect("land.sh: a name that follows HEAD is refused", rc == 2 and took == [], (rc, said))
        # Red when a folder whose checkout failed submits what it is on.
        rc, said, took, after = land(queued, "--commit", own, *told)
        expect("land.sh: a commit that is not HEAD is refused, and both are said",
               rc == 1 and took == [] and after == queued and "the commit named is not this folder's" in said
               and own[:7] in said and queued[:7] in said, (rc, said))
        rc, said, took, _ = land(own, "--commit", "0" * 40)
        expect("land.sh: a sha the clone does not have is refused", rc == 1 and took == [], (rc, said))
        # Red when land.sh does not ask what is the item's own, or asks after the round is committed.
        rc, said, took, after = land(queued, "--commit", queued, *told)
        expect("land.sh: a round on an open item's commit is refused, and no descriptor is committed",
               rc == 1 and took == [] and after == queued and "item 7 (id7, b7) carries this commit" in said,
               (rc, said))
        rc, said, took, after = land(start, "--commit", start, *told)
        expect("land.sh: a round alone is refused", rc == 1 and took == [] and after == start, (rc, said))

        # Red when a call that submitted nothing has the queue's tip compiled.
        expect("land.sh: a call that submits nothing starts no compile and says nothing of main", not (tools / "forms").exists() and not (tools / "main-forms").exists())
        doors = root / ".git" / "wz-land-doors"
        for name in ("left", "read"):
            (doors / name).mkdir(parents=True)
            os.utime(doors / name, (1, 1))
        reader = os.open(doors / "read", os.O_RDONLY)
        fcntl.flock(reader, fcntl.LOCK_SH)
        rc, said, took, after = land(own, "--commit", own)
        os.close(reader)
        expect("land.sh: the commit named, with a change of its own, is submitted",
               rc == 0 and took == [own] and "LAND_ITEM=id9" in said.splitlines(), (rc, said))
        door = doors / _text(root, "rev-parse", f"{start}:scripts").strip()
        # Red when main's preflight is taken out under another name than its tree's, one nobody took stays, or
        # one goes from under the call that reads it.
        expect("land.sh: main's preflight is kept by its tree, an old one goes, and one that is read stays",
               sorted(p.name for p in doors.iterdir()) == sorted([door.name, "read"]), sorted(doors.iterdir()))
        taken = door.stat().st_ino
        expect("land.sh: a submission starts the compile of the queue's tip once",
               (tools / "forms").read_text(encoding="utf-8").splitlines() == ["--start"])
        # Red when a submission says nothing of main's forms.
        expect("land.sh: a submission says what is known of main's forms",
               (tools / "main-forms").read_text(encoding="utf-8").splitlines() == ["--show"])
        # Red when what is known of the queue's forms is asked of the folder, which a session may be moving, where their
        # judge has its own copy.
        copied = root.joinpath(".claude", "worktrees", "queue-forms", "scripts", "lib", "queue_forms.py")
        copied.parent.mkdir(parents=True)
        copied.write_text("import sys\nprint('queue_forms was asked', *sys.argv[1:])\nsys.exit(5 if '--watch' in sys.argv else 0)\n",
                          encoding="utf-8")
        rc, said, _, _ = land(own, "--status")
        expect("land.sh: what is known of main's forms and the queue's is said in one place", rc == 0 and "queue_forms was asked" not in said
               and (tools / "main-forms").read_text(encoding="utf-8").splitlines() == ["--show", "--show"], (rc, said))
        (tools / "red").touch()
        rc, said, _, _ = land(own, "--wait", "id9")
        (tools / "red").unlink()
        expect("land.sh: and a wait is told by that copy", rc == 5 and "queue_forms was asked --watch id9" in said, (rc, said))
        shutil.rmtree(root / ".claude")
        # The preflight asked is main's. Red when the folder's own answers, or stands in for one main's tip
        # does not hold or cannot run.
        git(root, "reset", "-q", "--hard", own)
        with_its_own = fx.commit({program: "print('the folder has its own word')\n"})
        rc, said, _, _ = land(with_its_own, "--commit", with_its_own)
        expect("land.sh: the preflight asked is the one of main's tip, not the folder's",
               "the folder has its own word" not in said and f"land preflight: {with_its_own[:12]} onto" in said, (rc, said))
        for what, held in (("does not hold it", None), ("holds one that does not run", "import nothing_of_that_name\n"),
                           ("holds one that says nothing", "")):
            git(root, "reset", "-q", "--hard", start)
            git(root, "branch", "-f", TARGET, fx.commit({program: held}))
            rc, said, took, after = land(own, "--commit", own, *told)
            expect(f"land.sh: a main that {what} is said, and nothing is submitted",
                   rc == 1 and took == [] and after == own and "could not be taken out of it or run" in said
                   and not {_text(root, "rev-parse", f"{TARGET}:scripts").strip(), *(p.name for p in doors.glob("making.*"))}
                   & {p.name for p in doors.iterdir()}
                   and not _text(root, "status", "--porcelain", "--", "docs").strip(), (what, rc, said))
        git(root, "branch", "-f", TARGET, start)
        # A wait ends with the item, and before it where a form of the queue's tip does not compile with it.
        # Red when the red waits for the item's end, or an end is read as the watcher's.
        waits = {}
        for ended in ("0", "1", "2"):
            (tools / "ended").write_text(ended, encoding="utf-8")
            waits[ended] = land(own, "--wait", "id9")[0]
        (tools / "red").touch()
        rc, said, _, _ = land(own, "--wait", "id9")
        (tools / "red").unlink()
        expect("land.sh: a wait ends as its item does, and at once in 5 where the item is red at the tip",
               waits == {"0": 0, "1": 1, "2": 3} and rc == 5 and "still in the queue" in said, (waits, rc, said))
        # A submission that is told no number, and its wait by the number the queue gave it since.
        kept = root / ".git" / "wz-land-submitted"
        (tools / "item").write_text("item - id9\n", encoding="utf-8")
        kept.unlink(missing_ok=True)
        rc, said, took, _ = land(own, "--commit", own)
        # Red when a call takes out again what an earlier one kept.
        expect("land.sh: a later call reads the preflight an earlier one kept", door.stat().st_ino == taken, taken)
        expect("land.sh: a submission with no number yet is submitted, and called by its id",
               rc == 0 and took == [own] and "LAND_ITEM=id9" in said.splitlines() and "submitted as item id9" in said
               and "item -" not in said and kept.read_text(encoding="utf-8") == f"id9 - {own}\n", (rc, said))
        listed = (tools / "queue.json").read_text(encoding="utf-8")
        (tools / "queue.json").write_text(json.dumps({"order": [], "items": [
            {"seq": 9, "id": "id9", "commit": own, "state": "landed"}]}), encoding="utf-8")
        (tools / "ended").write_text("1", encoding="utf-8")
        rc, said, _, _ = land(own, "--wait", "9")
        # Red when a wait by the number does not find what this worktree submitted: its branch would not move.
        expect("land.sh: a wait by the number is a wait for the id the queue gives it, this worktree's own",
               rc == 1 and "waited for id9" in said and not kept.exists(), (rc, said))
        rc, said, _, _ = land(own, "--wait", "10")
        expect("land.sh: a number the queue does not know is waited for as it was given",
               rc == 1 and "waited for 10" in said and "the id of item 10 is not known" in said, (rc, said))
        # Red when what was sent a moment ago is not asked: both of two that conflict are submitted.
        git(root, "reset", "-q", "--hard", start)
        rival = fx.commit({"b.txt": "a rival's\n"})
        (tools / "queue.json").write_text(json.dumps({"order": [], "items": [], "received": [
            {"id": "idr", "commit": rival, "machine": "m", "submitted": 1, "state": "received"}]}), encoding="utf-8")
        rc, said, took, _ = land(own, "--commit", own)
        expect("land.sh: an item that conflicts with one received and not numbered yet is refused, and that one named",
               rc == 1 and took == [] and "item idr (received, no number yet)" in said, (rc, said))
        (tools / "queue.json").write_text(listed, encoding="utf-8")
        (tools / "item").write_text("item 9 id9\n", encoding="utf-8")
        rc, said, took, after = land(own, "--commit", own[:9], *told)
        expect("land.sh: its round is committed on it, and that commit submitted",
               rc == 0 and took == [after] and _text(root, "rev-parse", f"{after}^").strip() == own, (rc, said))
        steps = [name.split()[0] for ln in said.splitlines() if ln.startswith("land: took ")
                 for name in ln.partition("(")[2].rstrip(")").split(", ")]
        # Red when a step runs untimed, or its time is not said.
        expect("land.sh: what each step took is said in one line",
               steps == ["fetch", "door", "descriptor", "ahead", "round", "readings", "tests", "preflight", "descriptor-commit", "submit"], said)
        # An item a generator has to run for: `preview` says how bx's preview of it ends, once `hold` is gone.
        bx.write_text(bx.read_text(encoding="utf-8").replace("*) exit 2 ;;", '--actions) while [ -f "$here/hold" ]; do sleep '
                      '0.05; done; echo "$3 $2: no such state"; exit "$(cat "$here/preview")" ;;\n*) exit 2 ;;'), encoding="utf-8")
        git(root, "reset", "-q", "--hard", start)
        git(root, "branch", "-f", TARGET, fx.commit({BX_TOML: (f'[land]\nderive = ["{REGEN}"]\n[actions.{REGEN}]\nrun = "x"\n'
                                                               'inputs = ["src/**"]\noutputs = ["out/**"]\n'), "src/a": "0\n"}))
        derived = fx.commit({"src/a": "1\n"})
        # The making's end decides, and no second of the seat.
        env["WZ_LAND_SEAT_SECS"] = "inf"
        for ends, code in (("0", 0), ("1", 1), ("2", 1)):
            (tools / "preview").write_text(ends, encoding="utf-8")
            rc, said, took, after = land(derived, "--commit", derived, *told)
            # Red when an item is submitted whose generated code the landing would refuse, or nobody could make.
            expect(f"land.sh: an item whose preview ends {ends} is {'submitted, once' if ends == '0' else 'not submitted, and said why'}",
                   rc == code and took == ([after] if ends == "0" else []) and after != derived
                   and ("LAND_ITEM=id9" in said.splitlines()) == (ends == "0") and (ends == "0" or "not submitted" in said), (rc, said, took))
            expect("land.sh: and its worktree has one line of it", ends != "0" or [ln for ln in kept.read_text(
                encoding="utf-8").splitlines() if after in ln] == [f"id9 9 {after}"], kept.read_text(encoding="utf-8"))
        (tools / "preview").write_text("0", encoding="utf-8")
        (tools / "hold").touch()
        env["WZ_LAND_SEAT_SECS"] = "0"
        rc, said, took, after = land(derived, "--commit", derived, *told)
        # Red when the call waits for the generator, or says an item it does not have.
        expect("land.sh: one whose code is not made in the seconds of the seat ends the call, and is not submitted yet",
               rc == 0 and took == [] and f"LAND_MAKING={after}" in said.splitlines() and "LAND_ITEM" not in said, (rc, said, took))
        (tools / "hold").unlink()
        (tools / "ended").write_text("1", encoding="utf-8")
        waited_for = subprocess.run(["bash", "scripts/land.sh", "--wait", after], cwd=root, env=env, capture_output=True, text=True, check=False)
        took = (tools / "submitted").read_text(encoding="utf-8").split()
        # Red when somebody has to submit it again, or a wait for its commit does not go on to the item's end.
        expect("land.sh: it is submitted by itself, and a wait for its commit is a wait for its item",
               took == [after] and waited_for.returncode == 1 and "waited for id9" in waited_for.stdout, (took, waited_for))
        # One named so by mistake, taken back before it is an item.
        (tools / "hold").touch()
        rc, said, took, after = land(derived, "--commit", derived, *told)

        def of_making(what: str) -> subprocess.CompletedProcess:
            return subprocess.run(["bash", "scripts/land.sh", what, after], cwd=root, env=env, capture_output=True, text=True, check=False)

        taken = of_making("--cancel")
        (tools / "hold").unlink()
        ends = of_making("--wait")
        # Red when what was taken back is submitted once it is made.
        expect("land.sh: one that is being made is taken back, and is not submitted when it is made",
               rc == 0 and taken.returncode == 0 and "is not submitted" in taken.stdout and ends.returncode == 3
               and "cancelled" in ends.stderr and not (tools / "submitted").exists(), (said, taken, ends))
        nobody = subprocess.run(["bash", "scripts/land.sh", "--cancel", "id9"], cwd=root, env=env, capture_output=True, text=True, check=False)
        expect("land.sh: an item's id is none to cancel here", nobody.returncode == 2 and "whole commit id" in nobody.stderr, nobody)
        # An item whose gates' binary nobody has made: the gate `change` of main's makes it, `built`, once `hold` is gone.
        (tools / "built").unlink()
        git(root, "reset", "-q", "--hard", start)
        then = fx.commit({"c.txt": "main's\n"})
        git(root, "branch", "-f", TARGET, then)
        unbuilt = fx.commit({"b.txt": "unbuilt\n"})
        (tools / "hold").touch()
        rc, said, took, after = land(unbuilt, "--commit", unbuilt, *told)
        # Red when the call holds its caller for the build, or submits what no gate judged.
        expect("land.sh: an item whose gates' binary is kept nowhere is handed on at once, and is not submitted yet",
               rc == 0 and took == [] and f"LAND_MAKING={after}" in said.splitlines() and "NOT JUDGED" not in said, (rc, said, took))
        git(root, "reset", "-q", "--hard", then)
        git(root, "branch", "-f", TARGET, fx.commit({"a.txt": "main moved\n"}))
        git(root, "reset", "-q", "--hard", after)
        (tools / "hold").unlink()
        ends = of_making("--wait")
        # Red when it is judged on another main than the call met, twice, or never submitted.
        expect("land.sh: it is judged on the main it met, its round with it, and submitted by itself",
               ends.returncode == 1 and "waited for id9" in ends.stdout and (tools / "submitted").read_text(encoding="utf-8").split() == [after]
               and (tools / "judged").read_text(encoding="utf-8").split() == [then], ends)

        def comes(what: Path) -> None:
            """Wait for a file another process writes. One that never does is no verdict, so it ends the selftest."""
            for _ in range(6000):
                if what.exists():
                    return
                time.sleep(0.1)
            raise RuntimeError(f"{what.name} was never written")

        # The gate a killed maker had begun outlives it and ends when it ends: before the next call reads whether the
        # binary is at hand, or not at all for that call. Each is told its turn here, so no clock says which one it is.
        for built, by in ((True, "the call itself"), (False, "a maker of its own")):
            for old in ("built", "judged"):
                (tools / old).unlink()
            (tools / "hold").touch()
            git(root, "branch", "-f", TARGET, then)
            rc, said, took, after = land(unbuilt, "--commit", unbuilt, *told)
            comes(tools / "judged")
            os.kill(json.loads((root / ".git" / MAKING_HOME / f"{after}.json").read_text(encoding="utf-8"))["pid"], signal.SIGKILL)
            lost = of_making("--wait")
            shown = subprocess.run(["bash", "scripts/land.sh", "--status"], cwd=root, env=env, capture_output=True, text=True, check=False).stdout
            (tools / "hold").unlink()
            goes_on = f"bash scripts/land.sh --commit {after}"
            # Red when a submission whose maker was killed is told by nobody.
            expect("land.sh: one whose maker was killed is said by a wait and by --status, with the call that goes on with it",
                   lost.returncode == 3 and goes_on in lost.stderr and goes_on in shown, (lost, shown))
            comes(tools / "built")
            if not built:
                (tools / "built").unlink()
            rc, said, took, again = land(after, "--commit", after)
            ends = of_making("--wait")
            # Red when a wait for the commit is still told of the maker that was killed.
            expect(f"land.sh: that call submits the same commit, once, by {by}", rc == 0 and again == after
                   and (took == [after] or not built) and "waited for id9" in ends.stdout
                   and (tools / "submitted").read_text(encoding="utf-8").split() == [after], (rc, said, took, ends))
        # The arms of what an item changes, beside the round this call wrote. The copy of the scripts is no
        # file of the repository's, as a build directory is not.
        (root / ".git/info/exclude").write_text("/scripts/\n", encoding="utf-8")
        arms = root / "scripts/lib/changed_gate_selftests.py"
        real = arms.read_text(encoding="utf-8")
        # main holds the script of the arms: an item that changed a script here would be asked gate `scopes` too.
        git(root, "reset", "-q", "--hard", start)
        arms.write_text('import pathlib, sys\nassert sys.argv[1] == "--range"\n'
                        'print("  ok         scripts/x.sh --selftest (0.1 s; its source changed)")\n'
                        'sys.exit({"red": 1, "blind": 2}.get(pathlib.Path("b.txt").read_text().strip(), 0))\n', encoding="utf-8")
        git(root, "add", "-f", "--", "scripts/lib/changed_gate_selftests.py")
        git(root, "branch", "-f", TARGET, fx.commit({}))
        with_arms = fx.commit({"b.txt": "with arms\n"})
        rc, said, took, after = land(with_arms, "--commit", with_arms, *told)
        # Red when the round's own file keeps the arms from being asked.
        expect("land.sh: the arms of what the item changes are asked beside a round, and said",
               rc == 0 and took == [after] and "gate arms: ok scripts/x.sh --selftest" in said, (rc, said))
        (root / "left").write_text("behind\n", encoding="utf-8")
        rc, said, took, after = land(with_arms, "--commit", with_arms, *told)
        # Red when the arms read the folder, where what is no commit's stands beside what is judged.
        expect("land.sh: a file beside the item keeps no gate from it", rc == 0 and took == [after]
               and "gate arms: ok scripts/x.sh --selftest" in said, (rc, said))
        (root / "left").unlink()
        git(root, "reset", "-q", "--hard", with_arms)
        red_arms = fx.commit({"b.txt": "red\n"})
        rc, said, took, _ = land(red_arms, "--commit", red_arms, *told)
        expect("land.sh: an item that breaks an arm is refused beside a round", rc == 1 and took == []
               and "GATE arms" in said, (rc, said))
        git(root, "reset", "-q", "--hard", with_arms)
        blind_arms = fx.commit({"b.txt": "blind\n"})
        rc, said, took, after = land(blind_arms, "--commit", blind_arms, *told)
        # Red when an item whose arms did not answer is submitted with a line that says so.
        expect("land.sh: an item a gate could not judge is not submitted, and the gate is named",
               rc == 1 and took == [] and after == blind_arms and "NOT JUDGED: gate arms could not judge it (rc 2)" in said,
               (rc, said))
        git(root, "branch", "-f", TARGET, start)
        git(root, "reset", "-q", "--hard", own)
        arms.write_text(real, encoding="utf-8")
        (root / ".git/info/exclude").unlink()
        rc, said, took, after = land(start, "--commit", start, "--ledger-only", *told)
        expect("land.sh: a round alone lands with --ledger-only",
               rc == 0 and took == [after] and _text(root, "rev-parse", f"{after}^").strip() == start, (rc, said))
        rc, said, took, _ = land(own, "--commit", own, "--ledger-only", *told)
        expect("land.sh: --ledger-only with a change beside the round is refused", rc == 1 and took == [], (rc, said))
        (tools / "changes").write_text("unshaped\n", encoding="utf-8")
        rc, said, took, after = land(own, "--commit", own, *told)
        # Red when a round the integrator would refuse is submitted, or its descriptor is left behind.
        expect("land.sh: a round its filing would refuse is not submitted, and leaves no descriptor",
               rc == 1 and took == [] and after == own and "a bullet is wrapped" in said and "would not file" in said
               and not _text(root, "status", "--porcelain", "--", "docs").strip(), (rc, said))
        (tools / "changes").write_text("changes\n", encoding="utf-8")
        git(root, "reset", "-q", "--hard", own)
        carried = fx.commit({"docs/rounds/pending/20260101T000000Z-carried.toml": "unshaped\n"})
        rc, said, took, _ = land(carried, "--commit", carried)
        # Red when only a round written now is asked, and one the commit carries reaches the integrator unasked.
        expect("land.sh: a round the commit carries is asked too", rc == 1 and took == [] and "carried.toml" in said, (rc, said))

        # What is left of an item that came back: its round, in the branch whose next landing writes another.
        def rounds_of(commit: str) -> list[str]:
            return _text(root, "ls-tree", "-r", "--name-only", commit, "--", ROUNDS_PENDING).split()

        def open_items(*commits: str) -> None:
            (tools / "queue.json").write_text(json.dumps({"order": [*range(7, 7 + len(commits))], "items": [
                {"seq": n, "id": f"id{n}", "commit": at, "branch": f"b{n}", "state": "open"}
                for n, at in enumerate(commits, 7)]}), encoding="utf-8")

        old = "docs/rounds/pending/20260101T000000Z-carried.toml"
        rc, said, took, after = land(carried, "--commit", carried, *told)
        # Red when it is left to its author, asked of the filing, left out with no word, or deleted by the item.
        expect("land.sh: a round no open item holds is left out by the new one, which names it, and the item keeps it",
               rc == 0 and took == [after] and len(rounds_of(after)) == 2
               and [p for p in rounds_of(after) if _filed(root, after, p) is None] == [old]
               and _text(root, "rev-parse", f"{after}^").strip() == carried and f"land: {old} is no open item's round" in said
               and f"asked of {old}" not in said and not _text(root, "status", "--porcelain", "--", "docs").strip(), (rc, said))
        lanes = f"docs/rounds/pending/lane{inventory_edits.SUFFIX}"
        both = fx.commit({lanes: "shaped\n"})
        rc, said, took, after = land(both, "--commit", both, *told)
        # Red when the landing's own round takes a lane's edits out of the branch, or the filing is not asked of them.
        expect("land.sh: a lane's inventory edits stay beside the new round, and are asked",
               rc == 0 and took == [after] and _filed(root, after, old) is None and _filed(root, after, lanes) is not None
               and f"asked of {lanes}" in said and f"land: {lanes}" not in said, (rc, said))
        git(root, "reset", "-q", "--hard", carried)
        rc, said, took, after = land(carried, "--commit", carried, "--ledger-only", *told)
        expect("land.sh: nor does a refused item lose it",
               rc == 1 and took == [] and after == carried and f"land: {old} is no open item's round" in said
               and (root / old).exists() and not _text(root, "status", "--porcelain", "--", "docs").strip(),
               (rc, _text(root, "status", "--porcelain"), said))
        git(root, "reset", "-q", "--hard", carried)
        (root / old).write_text("shaped\n", encoding="utf-8")
        theirs_open = fx.commit({old: "shaped\n"})
        more = fx.commit({"c.txt": "more of this item's\n"})
        open_items(queued, theirs_open)
        rc, said, took, after = land(more, "--commit", more, *told)
        # Red when an open item's round is taken out of a branch that stands on it: its landing would lose it.
        expect("land.sh: a round an open item holds stays beside the new one",
               rc == 0 and took == [after] and _filed(root, after, old) is not None and len(rounds_of(after)) == 2
               and "no open item's round" not in said, (rc, said))
        reworded = fx.commit({old: "shaped otherwise\n"})
        rc, said, took, after = land(reworded, "--commit", reworded, *told)
        expect("land.sh: one an open item holds in another text is refused, not taken out",
               rc == 1 and took == [] and after == reworded and f"ROUND {old} " in said and (root / old).exists(), (rc, said))
        open_items(queued, "0" * 40)
        rc, said, took, after = land(more, "--commit", more, *told)
        expect("land.sh: nor is any taken out while an open item's commit is not in the clone",
               rc == 1 and took == [] and after == more and "is not known: the commit of item 8" in said
               and f"ROUND {old} " in said and (root / old).exists(), (rc, said))
        open_items(queued)
        # Two items whose branches hold one round of a landing that came back, each telling the same work again: git
        # pairs a round deleted with one added that reads like it. Red when either item deletes the shared one: the
        # second of them then conflicts on it (2026-12-25, four items returned).
        same = "".join(f"{key} = '''\n{key}\n'''\n" for key in ("decision", "changes", "verification", "carry"))
        git(root, "reset", "-q", "--hard", own)
        shared = fx.commit({old: f'impact = ["a/b"]\n{same}'})
        others = []
        for name in ("d.txt", "e.txt"):
            git(root, "reset", "-q", "--hard", shared)
            one = fx.commit({name: "an item's own\n"})
            rc, said, took, after = land(one, "--commit", one, *told)
            others += took
        merges = subprocess.run(["git", "merge-tree", "--write-tree", *others], cwd=root, env=env, capture_output=True,
                                text=True, check=False)
        expect("land.sh: two items that hold one returned round merge", len(others) == 2 and merges.returncode == 0
               and "git reads" not in said, (others, merges.stdout, said))
        git(root, "reset", "-q", "--hard", shared)
        by_hand = fx.commit({old: None, "d.txt": "an item's own\n"})
        rc, said, took, after = land(by_hand, "--commit", by_hand, *told)
        # Red when a round deleted by hand is refused, or is submitted with no word where git reads it as a rename.
        expect("land.sh: a round deleted by hand is submitted, and said to be a rename to git",
               rc == 0 and took == [after] and f"land: git reads {old} as renamed to docs/rounds/pending/" in said, (rc, said))
        git(root, "reset", "-q", "--hard", shared)
        by_hand = fx.commit({old: "nothing any round tells\n"})
        by_hand = fx.commit({old: None, "d.txt": "an item's own\n"})
        rc, said, took, after = land(by_hand, "--commit", by_hand, *told)
        expect("CONTROL: one that reads like no round is submitted with no word", rc == 0 and took == [after]
               and "git reads" not in said, (rc, said))
        # Red when a folder another process moves under the call submits what it was moved to.
        (tools / "aside").write_text(f"git reset -q --hard {queued}\n", encoding="utf-8")
        rc, said, took, _ = land(own, "--commit", own)
        expect("land.sh: a folder moved while the queue is read submits nothing",
               rc == 1 and took == [] and "moved to" in said, (rc, said))
        (tools / "aside").unlink()
        hook = tools / "post-commit"
        hook.write_text(f"#!/bin/sh\ngit reset -q --hard {queued}\n", encoding="utf-8")
        hook.chmod(0o755)
        git(root, "config", "core.hooksPath", str(tools))
        rc, said, took, _ = land(own, "--commit", own, *told)
        expect("land.sh: a folder moved by the round's commit submits nothing",
               rc == 1 and took == [] and "not on the commit named" in said, (rc, said))
        hook.unlink()
        # The validator the hook of the round's commit runs, as .githooks/pre-commit ends in it.
        ran = tools / "validated"
        cli = tools / "mnemosyne-cli"
        cli.write_text(f'#!/bin/sh\nls docs/rounds/pending >>"{ran}"\necho "T1 orphan total=0"\n', encoding="utf-8")
        hook = tools / "pre-commit"
        hook.write_text("#!/bin/sh\nexec python3 -I scripts/lib/validate_once.py\n", encoding="utf-8")
        for program in (cli, hook):
            program.chmod(0o755)
        rc, said, took, after = land(own, "--commit", own, *told)
        # Red when what is validated beside the preflight is not the state the commit makes.
        expect("land.sh: the hook of the round's commit replays the pass made beside the preflight",
               rc == 0 and took == [after] and "this state passed before" in said
               and len(ran.read_text(encoding="utf-8").splitlines()) == 1, (rc, said))
        cli.write_text(f'#!/bin/sh\necho failed >>"{ran}"\necho "a new orphan" >&2\nexit 1\n', encoding="utf-8")
        ran.unlink()
        rc, said, took, after = land(own, "--commit", own, *told)
        # Red when a refused commit leaves what it staged: the folder's next landings were each refused for it.
        expect("land.sh: a commit its hook refuses leaves the folder as it was",
               after == own and not _text(root, "status", "--porcelain", "--", "docs", "deploy").strip()
               and "is taken back" in said, (_text(root, "status", "--porcelain"), said))
        # Red when a validation that failed beside the preflight is not made again by the hook.
        expect("land.sh: a state that does not validate is refused by the hook, and not submitted",
               rc == 1 and took == [] and "a new orphan" in said
               and len(ran.read_text(encoding="utf-8").splitlines()) == 2, (rc, said))
        cli.unlink()
        hook.unlink()
        git(root, "config", "core.hooksPath", "/dev/null")
        git(root, "reset", "-q", "--hard", queued)
        rc, said, took, after = land(queued, "--commit", queued, *told)
        # Red when a refused item leaves its round's descriptor in the folder.
        expect("land.sh: a refused round leaves no descriptor and nothing staged",
               rc == 1 and not _text(root, "status", "--porcelain", "--", "docs").strip()
               and not list((root / ".git").glob("wz-land-index.*")), _text(root, "status", "--porcelain"))
        # What a lane of main read below its row, on a main that holds the row, asked of a program in
        # GitHub's place.
        import test_sets  # noqa: PLC0415 -- the fixture's alone; no landing's preflight reads the records

        # A record so old no artifact of its time is kept, which loses nothing where no run of main ended since.
        long_ago, to_come, then = "20200101T000000Z", "20990101T000000Z", "2026-12-24T00:00:00Z"
        no_run, one_run = ({"total_count": len(runs), "workflow_runs": runs} for runs in ([], [
            {"id": 71, "path": ".github/workflows/nightly.yml", "created_at": "2020-02-01T00:00:00Z"}]))

        def read_up_to(at: str) -> str:
            """The record of a main whose last landing read the runs up to that time."""
            return "# Read.\n\n" + "".join(f'"{name}" = "{at}"\n'
                                           for name in sorted((opcount_lowered.ARTIFACT, test_sets.HOSTED_NAME)))

        def marks_in(commit: str) -> list[str]:
            return [name.partition(".")[0].rpartition("/")[2] for name in _text(
                root, "ls-tree", "-r", "--name-only", commit, "--", hosted_artifacts.PENDING).split()]

        tool = {"valgrind": "3"}
        row = {"ir": 100.0, "waits": 1.0, "commit": "a" * 40, "date": "2026-12-13", "counts": "1 2",
               "instrument": opcount_ratchet.digest(tool)}
        fewer = {**row, "ir": 90.0, "commit": start, "of": {"ir": 100.0, "commit": "a" * 40}}
        rowed = fx.commit({
            opcount_ratchet.TABLE: opcount_ratchet.render({"cells": {"get/op": row}, "instruments": {row["instrument"]: tool}}),
            opcount_ratchet.LOWERED: opcount_ratchet.render(opcount_ratchet.EMPTY, lowered=True),
            hosted_artifacts.READ: read_up_to(long_ago)})
        git(root, "branch", "-f", TARGET, rowed)
        theirs = fx.commit({"b.txt": "this item's own\n"})
        with zipfile.ZipFile(tools / "lowered.zip", "w") as into:
            into.writestr("get.json", opcount_ratchet.render(
                {"cells": {"get/op": fewer}, "instruments": {row["instrument"]: tool}}, lowered=True))
        (tools / "artifacts.json").write_text(json.dumps({"artifacts": [{
            "id": 5, "name": opcount_lowered.ARTIFACT, "expired": False, "size_in_bytes": 400, "created_at": then,
            "workflow_run": {"head_branch": "main", "repository_id": 1, "head_repository_id": 1}}]}), encoding="utf-8")
        (tools / "runs.json").write_text(json.dumps(no_run), encoding="utf-8")
        hub = tools / "gh"
        # And what main's runs kept of the tests they ran, under a name and a number of its own.
        ran_there = {"C1z": {test_sets.row_key("leg one", "p|src/lib.rs|t")}}
        with zipfile.ZipFile(tools / "tests.zip", "w") as into:
            into.writestr(test_sets.pending_name("C1z", ran_there["C1z"]), test_sets.render_record(ran_there["C1z"]))
        (tools / "tests.json").write_text(json.dumps({"artifacts": [{
            "id": 6, "name": test_sets.HOSTED_NAME, "expired": False, "size_in_bytes": 400, "created_at": then,
            "workflow_run": {"head_branch": "main", "repository_id": 1, "head_repository_id": 1}}]}), encoding="utf-8")
        # It knows no flag for escape bytes, as an older gh does not (`commit_verdict.gh_api_flags`).
        hub.write_text('#!/bin/sh\nhere="$(dirname "$0")"\ncase "$2" in\n--*) exit 1 ;;\n'
                       '*/runs[?]*) cat "$here/runs.json" ;;\n'
                       f'*name={test_sets.HOSTED_NAME}*) cat "$here/tests.json" ;;\n'
                       '*name=*) cat "$here/artifacts.json" ;;\n*/6/zip) cat "$here/tests.zip" ;;\n'
                       '*) cat "$here/lowered.zip" ;;\nesac\n', encoding="utf-8")
        hub.chmod(0o755)

        def receipts_in(commit: str) -> list[str]:
            return _text(root, "ls-tree", "-r", "--name-only", commit, "--", opcount_lowered.PENDING).split()

        rc, said, took, after = land(theirs, "--commit", theirs, *told)
        expect("land.sh: the round's commit carries what a lane of main read below its row",
               rc == 0 and took == [after] and len(receipts_in(after)) == 1
               and _text(root, "rev-parse", f"{after}^").strip() == theirs, (rc, said))
        names = _text(root, "ls-tree", "-r", "--name-only", after, "--", "deploy/test-sets/pending").split()
        expect("land.sh: the same commit carries the tests main's runs ran that its records lack",
               names == [f"deploy/test-sets/pending/{test_sets.pending_name('C1z', ran_there['C1z'])}"], (names, said))
        # Red when what a landing read is not marked, and every later one reads it again.
        expect("land.sh: and marks up to when each was read",
               marks_in(after) == [opcount_lowered.ARTIFACT, test_sets.HOSTED_NAME], (marks_in(after), said))
        # Red when a landing carries again what an open item does: two files of one test met in a merge, and
        # the count the filing derives from both was refused of each author.
        (tools / "queue.json").write_text(json.dumps({"order": [7, 8], "items": [
            {"seq": 7, "id": "id7", "commit": queued, "branch": "b7", "state": "open"},
            {"seq": 8, "id": "id8", "commit": after, "branch": "b8", "state": "open"}]}), encoding="utf-8")
        git(root, "reset", "-q", "--hard", theirs)
        beside = fx.commit({"c.txt": "another item's\n"})
        rc, said, took, after = land(beside, "--commit", beside, *told)
        expect("land.sh: what an open item carries of main's runs is not carried again",
               rc == 0 and took == [after] and receipts_in(after) == []
               and not _text(root, "ls-tree", "-r", "--name-only", after, "--", "deploy/test-sets/pending").split(),
               (rc, said))
        (tools / "queue.json").write_text(json.dumps({"order": [7], "items": [
            {"seq": 7, "id": "id7", "commit": queued, "branch": "b7", "state": "open"}]}), encoding="utf-8")
        rc, said, took, after = land(theirs, "--commit", theirs)
        expect("land.sh: a landing with no round is submitted as it was named", rc == 0 and took == [theirs], (rc, said))
        # Red when what no landing can read any more goes unsaid, or is said and the item lands.
        (tools / "runs.json").write_text(json.dumps(one_run), encoding="utf-8")
        rc, said, took, after = land(theirs, "--commit", theirs, *told)
        expect("land.sh: a landing that finds a run of main no landing can read any more names it and is not submitted",
               rc == 1 and took == [] and after == theirs and "71 (nightly.yml" in said and "can be read no more" in said
               and not _text(root, "status", "--porcelain", "--", "docs", "deploy").strip(), (rc, said))
        repaired = fx.commit({hosted_artifacts.READ: read_up_to(to_come)})
        rc, said, took, after = land(repaired, "--commit", repaired, *told)
        expect("land.sh: an item that repairs it by the row lands", rc == 0 and took == [after], (rc, said))
        (tools / "runs.json").write_text(json.dumps(no_run), encoding="utf-8")
        # Beside a round, the files of main's runs. Red when the hook's refusal leaves one of them.
        cli.write_text('#!/bin/sh\necho "a new orphan" >&2\nexit 1\n', encoding="utf-8")
        hook.write_text("#!/bin/sh\nexec python3 -I scripts/lib/validate_once.py\n", encoding="utf-8")
        for program in (cli, hook):
            program.chmod(0o755)
        git(root, "config", "core.hooksPath", str(tools))
        rc, said, took, after = land(theirs, "--commit", theirs, *told)
        git(root, "config", "core.hooksPath", "/dev/null")
        cli.unlink()
        hook.unlink()
        expect("land.sh: nor does it leave the files of main's runs the round carried",
               rc == 1 and took == [] and after == theirs
               and not _text(root, "status", "--porcelain", "--", "docs", "deploy").strip(),
               (rc, _text(root, "status", "--porcelain"), said))
        hub.write_text("#!/bin/sh\necho 'no network' >&2\nexit 1\n", encoding="utf-8")
        rc, said, took, after = land(theirs, "--commit", theirs, *told)
        # Red when a landing waits on a reading it could not make.
        expect("land.sh: a reading that cannot be made is said and holds nothing back",
               rc == 0 and took == [after] and receipts_in(after) == [] and "no network" in said, (rc, said))
        (tools / "queue.json").write_text("not the queue", encoding="utf-8")
        rc, said, took, _ = land(own, "--commit", own)
        expect("land.sh: an item is not submitted past a queue that was not read", rc == 1 and took == [], (rc, said))


def selftest() -> int:
    failures: list[str] = []
    # `--tip` runs this as a gate of a tip that changes this file, with no build let; the cases say
    # themselves which of theirs may build.
    os.environ.pop(TOOL_BUILD, None)

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + str(detail)}")
        if not ok:
            failures.append(name)

    body = "".join(f"line {n}\n" for n in range(1, 21))

    def edit(text: str, n: int, new: str) -> str:
        lines = text.splitlines(keepends=True)
        lines[n - 1] = new + "\n"
        return "".join(lines)

    with Fixture() as fx:
        root = fx.root

        def at(rev: str) -> None:
            git(root, "reset", "-q", "--hard", rev)

        def merge_of(tree_from: str, *parents: str) -> str:
            args = ["commit-tree", f"{tree_from}^{{tree}}", "-m", "merge"]
            for p in parents:
                args += ["-p", p]
            return git(root, *args, env=TRIAL_COMMIT_ENV).decode().strip()

        def item(seq: int, commit: str) -> Queued:
            return Queued(seq, f"id{seq}", commit, f"b{seq}")

        def gates_say(base: str, head: str, gates: tuple[TipGate, ...],
                      within: float = 600.0) -> tuple[list[tuple[TipGate, str]], list[str], list[str]]:
            """What `gates` say of the landing of `head` on `base` (`Gates.told`)."""
            with tempfile.TemporaryDirectory(prefix="wz-land-fixture-") as held:
                tree = Path(held, "tree")
                started = Gates(tree, base, candidate(root, base, head, tree), gates, within, ask_in=root)
                try:
                    return started.told(Stages(still), every=True)
                finally:
                    started.end()

        start = fx.commit({"a.txt": body, "b.txt": body, "c.txt": body})
        main = fx.commit({"a.txt": edit(body, 2, "main")})

        # Red when a branch that touches nothing main touched is refused.
        at(start)
        clean = fx.commit({"b.txt": edit(body, 2, "clean")})
        r = preflight(root, main, clean, [], {})
        expect("a branch whose change main did not touch merges clean",
               not r.refused() and r.main == [] and r.queue == [], r.lines())
        expect("CONTROL: its words say what was judged", any(ln.startswith("  ok: ") for ln in r.lines()),
               r.lines())

        # Red when a conflict with main is not found, or not named with main's commit on the path.
        at(start)
        clash = fx.commit({"a.txt": edit(body, 2, "branch")})
        r = preflight(root, main, clash, [], {})
        expect("a branch that changes main's line conflicts with main on that path",
               r.refused() and [(c.path, c.item) for c in r.main] == [("a.txt", None)], r.lines())
        expect("the conflict names main's commit on the path",
               bool(r.main) and any(c.startswith(main[:7]) for c in r.main[0].commits), r.lines())
        # Red if the words name another base than the one asked by: land.sh asks by main's tip it
        # fetched, which no remote-tracking ref holds.
        expect("its words say merge main as asked, resolve only the conflicts, adapt in a commit of its own",
               any(f"git merge {main}, resolve only the conflicts" in ln and "a commit of its own" in ln
                   for ln in r.lines()) and r.lines()[0].endswith(f"onto {main} {main[:12]}"), r.lines())

        # A branch that merged main, resolved the conflict, and changed a line git merged cleanly.
        # Red when gate 0m's judgment of the range is not made here.
        resolved = edit(body, 2, "both")
        at(clash)
        kept = merge_of(fx.commit({"a.txt": resolved}), clash, main)
        at(clash)
        evil = merge_of(fx.commit({"a.txt": edit(resolved, 9, "a fix")}), clash, main)
        merges_kept = (TipGate("0m", "a.txt", (
            sys.executable, "-I", "-B", str(REPO_ROOT / "scripts/lib/merge_keeps_parents_gate.py"), "--range",
            "{base}..{head}")),)
        got = gates_say(main, evil, merges_kept)[0]
        expect("a merge that carries a change outside its conflict is refused as gate 0m refuses it",
               [g.name for g, _ in got] == ["0m"] and "a.txt" in got[0][1] and "git merge" in got[0][1], got)
        expect("CONTROL: the merge that resolves only the conflict passes",
               gates_say(main, kept, merges_kept) == ([], [], []) and not preflight(root, main, kept, [], {}).refused())

        # The queue: item 7 touches c.txt line 5, item 8 b.txt, item 9 conflicts with item 7 itself.
        # The queue: item 7 changes mine's line of c.txt, item 8 another file's line mine leaves,
        # item 9 conflicts with item 7 itself, and item 10, on item 7, changes mine's line of b.txt.
        at(main)
        i7 = fx.commit({"c.txt": edit(body, 5, "item 7")})
        i10 = fx.commit({"c.txt": edit(body, 5, "item 10"), "b.txt": edit(body, 3, "item 10")})
        at(main)
        i8 = fx.commit({"b.txt": edit(body, 18, "item 8")})
        at(main)
        i9 = fx.commit({"c.txt": edit(body, 5, "item 9")})
        at(main)
        mine = fx.commit({"c.txt": edit(body, 5, "mine"), "b.txt": edit(body, 3, "mine")})
        queue = [item(7, i7), item(8, i8), item(9, i9)]
        # Red when an item's conflict is checked against main alone and not the tip the items
        # before it made, or when a path already in conflict is named again for a later item.
        r = preflight(root, main, mine, [*queue, item(10, i10)], {})
        expect("each path's conflict is the first item ahead whose tip it conflicts on",
               r.refused() and r.main == [] and [(c.path, c.item.seq if c.item else None) for c in r.queue]
               == [("c.txt", 7), ("b.txt", 10)], r.lines())
        expect("it names the item's commit on the path",
               bool(r.queue) and any(c.startswith(i7[:7]) for c in r.queue[0].commits), r.lines())
        expect("its words say land after the item, or merge its commit and land with --land-after",
               any("item 7 (id7, b7)" in ln and "--land-after id7" in ln and "refs/bx-land/main/items/id7" in ln
                   for ln in r.lines()), r.lines())
        expect("an item that conflicts with what lands before it is left out and named",
               [i.seq for i in r.stacked] == [7, 8, 10] and any("item 9" in n and "left out" in n for n in r.notes),
               (r.stacked, r.notes))

        # A branch that merged item 7's commit and resolved the conflict, as the words advise.
        at(mine)
        took = merge_of(fx.commit({"c.txt": edit(body, 5, "mine and item 7"), "b.txt": edit(body, 3, "mine")}),
                        mine, i7)
        r = preflight(root, main, took, queue, {})
        expect("CONTROL: a branch that merged the item ahead and resolved it conflicts with nothing",
               not r.refused(), r.lines())

        at(main)
        elsewhere = fx.commit({"a.txt": edit(body, 19, "elsewhere")})
        r = preflight(root, main, elsewhere, queue, {})
        # Red when every item ahead is merged: one that changes none of the item's paths says nothing of it.
        expect("an item ahead that changes none of the item's paths is not merged, and is counted",
               not r.refused() and r.stacked == [] and [i.seq for i in r.apart] == [7, 8, 9]
               and any("3 that change none of its paths" in ln for ln in r.lines()), r.lines())
        # Item 11 and main each merged the same two sides, so the two merge at both and git's three-dot
        # diff reads one of them: the sides' own paths are main's as much as the item's. Red when they
        # are taken for the item's, or when a path the two sides both changed is taken for no one's.
        at(start)
        side = fx.commit({"b.txt": edit(body, 9, "side"), "d.txt": "side\n"})
        at(main)
        fx.commit({"d.txt": "main\n"})
        left = git(root, "rev-parse", "HEAD").decode().strip()
        fx.commit({"b.txt": edit(body, 9, "side"), "d.txt": "both\n"})
        crossed = merge_of("HEAD", left, side)
        at(merge_of("HEAD", side, left))
        i11 = fx.commit({"c.txt": edit(body, 5, "item 11")})
        expect("CONTROL: main and the item have two merge bases",
               len(_text(root, "merge-base", "--all", crossed, i11).split()) == 2)
        for what, paths, stacked in (
                ("a path both sides of a crossed history hold alike is not the item's", {"b.txt": edit(body, 3, "x")}, []),
                ("a path the crossed history's two bases left in conflict is asked of the merge", {"d.txt": "x\n"}, [11]),
                ("a path the item changes past a crossed history is its own", {"c.txt": edit(body, 15, "x")}, [11])):
            at(crossed)
            r = preflight(root, crossed, fx.commit(paths), [item(11, i11)], {})
            expect(what, not r.refused() and [i.seq for i in r.stacked] == stacked, (r.stacked, r.apart, r.lines()))
        # A driver asked twice for one merge of a table. Red when it runs for a merge it made, when a merge
        # other than the one kept is taken for it (another copy, path or program), when one it refused or
        # one kept that does not unpack is taken for an answer, or when a driver not of its copies is kept.
        ran, script = root / "ran", root / "scripts/lib/fx_table.py"
        ran.write_text("", encoding="utf-8")
        program = ("import sys\nran, a, b, path = sys.argv[1], *sys.argv[3:6]\nopen(ran, 'a').write(path + '\\n')\n"
                   "one, two = open(a).read(), open(b).read()\nif 'no' in two:\n    sys.exit(1)\n"
                   "open(a, 'w').write(one + two)\n")
        script.parent.mkdir(parents=True)
        script.write_text(program, encoding="utf-8")
        at(start)
        old = fx.commit({"t.txt": "0\n", "u.txt": "0\n", "scripts/lib/fx_table.py": program})
        ours = fx.commit({"t.txt": "ours\n", "u.txt": "ours\n"})

        def theirs(**texts: str) -> str:
            at(old)
            return fx.commit({f"{name}.txt": text for name, text in texts.items()})

        table, tables, refused_one = theirs(t="one\n"), theirs(t="one\n", u="one\n"), theirs(t="no\n")
        at(old)
        run_it = f"{shlex.quote(sys.executable)} scripts/lib/fx_table.py {shlex.quote(str(ran))} %O %A %B %P"
        with tempfile.TemporaryDirectory(prefix="wz-land-kept-") as where:
            kept = Path(where, "50% kept")

            def merged(other: str, name: str = "row-table") -> tuple[list[str], list[str], str]:
                """The paths the driver ran for in the merge of `ours` and `other`, those left in conflict
                and the merged t.txt."""
                ran.write_text("", encoding="utf-8")
                land = _keeping(root, {name: (("t.txt", "u.txt"), run_it)}, kept)
                with scratch_objects(root):
                    tree, conflicted = _merge(root, land, ours, other, 600.0)
                    return ran.read_text(encoding="utf-8").split(), sorted(conflicted), _file_at(root, tree, "t.txt") or ""

            whole = (["t.txt"], [], "ours\none\n")
            expect("a merge of a table is made by its driver once", merged(table) == whole
                   and merged(table) == ([], *whole[1:]), list(kept.rglob("*")))
            expect("the same copies at another path are another merge", merged(tables)[0] == ["u.txt"])
            expect("a merge its driver refuses is refused by it each time",
                   [merged(refused_one)[:2] for _ in range(2)] == [(["t.txt"], ["t.txt"])] * 2)
            for entry in (p for p in kept.rglob("*") if p.is_file()):
                entry.write_bytes(entry.read_bytes()[:-9])
            expect("a kept merge that does not unpack is made again", merged(table) == whole and merged(table)[0] == [])
            script.write_text(program + "# another\n", encoding="utf-8")
            expect("another program's merge is its own", merged(table) == whole)
            expect("a driver that reads more than its copies is asked each time",
                   [merged(table, "derived")[0] for _ in range(2)] == [["t.txt"]] * 2)
            expect("no temporary file is left", not [p for p in kept.rglob("*.tmp")])
        at(main)
        for what, commit in (("with main", mine), ("with main that conflicts", clash)):
            r = preflight(root, main, commit, queue, {}, within=0.0)
            # Red when a merge past its time refuses the item, or is taken for one without conflict.
            expect(f"a merge {what} not made in its time is not judged, and refuses nothing",
                   not r.refused() and any("NOT JUDGED: its merge onto" in ln and "in 0 s" in ln for ln in r.lines())
                   and not any(ln.startswith("  ok") for ln in r.lines()), r.lines())
        r = preflight(root, main, mine, None, {})
        expect("an unread queue judges main alone and says so",
               not r.refused() and any("queue was not read" in n for n in r.notes), r.lines())
        r = preflight(root, main, mine, [Queued(12, "id12", "0" * 40)], {})
        expect("an item whose commit the clone lacks is named, not judged",
               not r.refused() and any("item 12" in n and "not in this clone" in n for n in r.notes), r.notes)
        apart = root / ".git" / "fx-clone"
        git(root, "init", "-q", str(apart))
        git(apart, "remote", "add", REMOTE, str(root))
        for pattern, name, commit in ((ITEM_REFS[0], "here", i7), (ITEM_REFS[0], "too", i8), (ITEM_REFS[1], "other", i9)):
            git(root, "update-ref", pattern.format(target=TARGET, id=name), commit)
        fetch_items(apart, [Queued(1, "here", i7), Queued(2, "gone", "0" * 40), Queued(3, "too", i8),
                            Queued(4, "other", i9)])
        # Red when one item the remote no longer holds keeps another's commit from the clone.
        expect("the commits of the items are fetched, past one whose ref is gone",
               _commits_here(apart, (i7, i8, i9)) == {i7, i8, i9})
        r = preflight(root, main, start, queue, {})
        expect("a commit main already holds is nothing to land",
               not r.refused() and r.nothing and not any("ok:" in ln for ln in r.lines()), r.lines())

        # The size register at the merge the queue would make: a row and the change it names can land
        # in two items, and only their merge holds both. Red when that merge is not what is judged,
        # when an item ahead that changes the register alone is left apart, or when a judgment that
        # was not made refuses the item.
        asked: list[tuple[list[str], list[str]]] = []

        def judged(said: list[str], note: str = "") -> SizeJudge:
            def judge(_root: Path, commit: str, onto: str) -> tuple[list[str], str]:
                asked.append((_text(root, "rev-list", "--parents", "-n", "1", commit).split()[1:],
                              _text(root, "rev-list", "--parents", "-n", "1", onto).split()[1:]))
                return said, note
            return judge

        at(main)
        code = fx.commit({"b.txt": edit(body, 7, "code")})
        unfiled_step = 'step `S1`: its change is in commit abc of this history and nothing files the step'
        r = preflight(root, main, code, [], {}, sized=judged([unfiled_step]))
        expect("the merge onto main is judged, with main and the item its parents, and what it finds refuses",
               r.refused() and asked[-1][0] == [main, code]
               and f"  SIZE REGISTER at the merge onto {main[:12]}: {unfiled_step}" in r.lines()
               and any("file what it names" in ln for ln in r.lines()), (asked, r.lines()))
        r = preflight(root, main, code, [], {}, sized=judged([]))
        expect("CONTROL: a merge the register finds nothing new of passes", not r.refused(), r.lines())
        unjudged = "the size register at the merge: it took too long"
        r = preflight(root, main, code, [], {}, sized=judged([], unjudged))
        # Red when a register that was not judged reads as one with nothing to find.
        expect("a judgment not made is no pass", not r.refused() and r.unknown == [unjudged]
               and f"  NOT JUDGED: {unjudged}" in r.lines() and not any(ln.startswith("  ok") for ln in r.lines()), r.lines())
        at(main)
        row = fx.commit({"deploy/size-steps/register/S1.toml": 'change = "I0"\n'})
        before = len(asked)
        r = preflight(root, main, code, [item(30, row)], {}, sized=judged([]))
        expect("an item ahead that changes the size register alone is merged before the item is judged",
               [i.seq for i in r.stacked] == [30] and len(asked) == before + 1
               and asked[-1][0][1] == code and asked[-1][1] == [main, row], (r.stacked, asked[before:]))
        r = preflight(root, main, clash, [], {}, sized=judged([unfiled_step]))
        expect("an item that conflicts with main is not judged at a merge git did not make",
               len(asked) == before + 1 and not r.sized, (asked[before:], r.sized))

        # Rows of a census slice (doc_rows.py) two items name alike at two places of the file: git
        # merges them cleanly, and only the merged tree carries the name twice. Red when the second
        # to land, after the first or behind it in the queue, is not returned as a conflict.
        census_slice = "docs/zenoh-logic-as-sce-kinds/S7.md"
        census_head = "| # | what |\n|---|---|\n"

        def census(first: str = "", second: str = "") -> str:
            return (f"# S7\n\n{census_head}| 1 | one |\n| 2 | two |\n{first}\nprose between\n\n"
                    f"{census_head}| 121 | three |\n{second}")

        at(main)
        rows0 = fx.commit({census_slice: census()})
        row_a = fx.commit({census_slice: census(first="| driven-reader | a |\n")})
        at(rows0)
        row_b = fx.commit({census_slice: census(second="| driven-reader | b |\n")})
        at(rows0)
        row_c = fx.commit({census_slice: census(second="| other-reader | c |\n")})
        r = preflight(root, rows0, row_b, [], {})
        expect("CONTROL: a row named once lands", not r.refused(), r.lines())
        r = preflight(root, row_a, row_b, [], {})
        expect("the second of two items that name a row alike at two places is returned as a conflict",
               r.refused() and [(c.path, c.item) for c in r.main] == [(census_slice, None)], r.lines())
        expect("its words say the merged tree carries the name twice, and how to land it",
               any("the name driven-reader is carried by 2 rows" in ln for ln in r.lines())
               and any("give the item's row a name" in ln for ln in r.lines()), r.lines())
        r = preflight(root, rows0, row_b, [item(21, row_a)], {})
        expect("behind the first in the queue, it conflicts with that item",
               r.refused() and [(c.path, c.item.seq if c.item else None) for c in r.queue] == [(census_slice, 21)],
               r.lines())
        r = preflight(root, row_a, row_c, [], {})
        expect("CONTROL: a row of another name lands after it", not r.refused(), r.lines())
        # A dependency two items add to one manifest at two places (2026-12-24, a dev-dependency each
        # lane wrote beside its own neighbours): git merges them cleanly. Red when the merged manifest, which
        # cargo does not read, is not returned as a conflict of the second.
        manifest = "crates/one/Cargo.toml"

        def crate(first: str = "", last: str = "") -> str:
            return ('[package]\nname = "one"\nversion = "0.1.0"\n\n[dev-dependencies]\n' + first
                    + "".join(f'd{i} = "1"\n' for i in range(8)) + last)

        at(main)
        dep0 = fx.commit({manifest: crate()})
        dep_a = fx.commit({manifest: crate(first='support = { path = "../support" }\n')})
        at(dep0)
        dep_b = fx.commit({manifest: crate(last='support = { path = "../support" }\n')})
        at(dep0)
        dep_c = fx.commit({manifest: crate(last='other = "1"\n')})
        r = preflight(root, dep_a, dep_b, [], {})
        expect("a dependency the merge leaves twice in a manifest is a conflict, and is said",
               r.refused() and [(c.path, c.item) for c in r.main] == [(manifest, None)]
               and any("cargo does not read it: line 15: key 'support' given twice" in ln for ln in r.lines())
               and any("keep one of the two" in ln for ln in r.lines())
               and not any("give the item's row a name" in ln for ln in r.lines()), r.lines())
        r = preflight(root, dep0, dep_b, [item(22, dep_a)], {})
        expect("behind the first in the queue, it conflicts with that item too",
               r.refused() and [(c.path, c.item.seq if c.item else None) for c in r.queue] == [(manifest, 22)], r.lines())
        r = preflight(root, dep_a, dep_c, [], {})
        expect("CONTROL: another dependency at that place lands", not r.refused(), r.lines())
        # Red when what main carries already is charged to an item beside it.
        at(rows0)
        taken = fx.commit({census_slice: census(first="| 233 | x |\n", second="| 233 | y |\n")})
        beside = fx.commit({census_slice: census(first="| 233 | x |\n", second="| 233 | y |\n| late-row | z |\n")})
        at(taken)
        again = fx.commit({census_slice: census(first="| 233 | x |\n", second="| 233 | y |\n| 233 | z |\n")})
        r = preflight(root, taken, beside, [], {})
        expect("CONTROL: ids main took past the closed ones are not charged to an item beside them",
               not r.refused(), r.lines())
        r = preflight(root, taken, again, [], {})
        expect("an item that takes such an id once more is returned",
               r.refused() and [c.path for c in r.main] == [census_slice], r.lines())

        # The gates, asked of the merge a landing makes.
        at(main)
        judged = fx.commit({"gate.sh": "", "b.txt": edit(body, 9, "judged")})

        def gate(name: str, script: str, **how) -> TipGate:
            return TipGate(name, "gate.sh", ("bash", "-c", script, "{base}", "{head}"), **how)

        got, said, unknown = gates_say(start, judged, (
            gate("ok", "exit 0"), gate("no", "echo first; echo why >&2; exit 1"), gate("built", "exit 101"),
            gate("unread", "echo no list; exit 2"), gate("gone", "exit 127"), gate("ended", "kill -KILL $$"),
            TipGate("absent", "nowhere.sh", ("bash", "-c", "exit 1")),
            TipGate("lacks", "gate.sh", ("no-such-command-here",))))
        expect("a gate that refuses is named, with what it said",
               [(g.name, text) for g, text in got] == [("no", "first\nwhy"), ("built", "")], got)
        # Red when a gate that did not judge is a line beside a pass, or refuses in the item's name.
        expect("one that could not judge, was ended or did not start is unknown, and why is said",
               [line.split()[1] for line in unknown] == ["lacks", "unread", "gone", "ended"]
               and "(rc 2): no list" in unknown[1] and len(said) == 1 and "gate absent was not run" in said[0], (unknown, said))
        at(start)
        behind = fx.commit({"gate.sh": "", "b.txt": edit(body, 9, "behind")})
        at(judged)
        (root / "b.txt").write_text("not a commit's\n", encoding="utf-8")
        objects = _text(root, "count-objects")
        here = root / ".git" / "fx-here"
        holds = gate("holds", 'test "$(git rev-parse HEAD)" = "$1" && test "$(git rev-parse HEAD^1)" = "$0" '
                              f'&& test "$(git rev-parse HEAD^2)" = {behind} && test -z "$(git status --porcelain)" '
                              "&& sed -n 2p a.txt && sed -n 9p b.txt && git diff --name-only $0 $1 "
                              f"&& pwd >{here} && echo ${ASK_IN} && exit 1")
        got, said, unknown = gates_say(main, behind, (holds,))
        # Red when the gates read the folder, the item alone, or what main gained since the item left it.
        expect("a gate reads a clean checkout of the merge, wherever the folder is, against main's tip",
               [text for _, text in got] == [f"main\nbehind\nb.txt\ngate.sh\n{root}"] and unknown == [], (got, unknown))
        expect("the checkout goes with the judgment, and leaves no object in the clone",
               not Path(here.read_text(encoding="utf-8").strip()).exists() and _text(root, "count-objects") == objects,
               (objects, _text(root, "count-objects")))
        at(main)
        mark = root / ".git" / "fx-outlived"
        got, said, unknown = gates_say(start, judged, (gate("slow", f"sleep 600; : >{mark}"),), 0.0)
        # Red when a gate past its time refuses the item, is waited for without end, or passes.
        expect("a gate that does not end in its time is unknown",
               got == [] and unknown == ["gate slow did not end in 0 s"], (got, unknown))
        # Red while a gate's finding is lost behind what it says after it.
        after = [f"counted anew {n}" for n in range(30)]
        finding = ["held-counts: FAIL -- two holders", "  - a: 3, main has 2", "  - b: new"]
        expect("a gate is told first by the lines that say what fails, and then by its last",
               why_shown("\n".join(["reads 4 files", *finding, *after]), 5) == [*finding, *after[-2:]],
               why_shown("\n".join(["reads 4 files", *finding, *after]), 5))
        many = [line for n in range(3) for line in (f"gate {n}: FAIL", *(f"  - {n}.{m}" for m in range(9)))]
        expect("and each of several findings has a share",
               why_shown("\n".join(many + after), 6) == [f"{line}" for n in range(3) for line in (f"gate {n}: FAIL", f"  - {n}.0")],
               why_shown("\n".join(many + after), 6))
        expect("a case that passes names no finding, and what is short is shown as it was said",
               (why_shown("\n".join(["  [ok] a FAIL is told", "a FAIL is told: ok", *after]), 2), why_shown("a\nb: FAIL\n", 2))
               == (after[-2:], ["a", "b: FAIL"]))
        got, said, unknown = gates_say(start, judged, (
            gate("tells", "echo '  ok     a.py --selftest (0.1 s)'; echo one arm", tells=True), gate("quiet", "echo '  ok'")))
        expect("a gate that tells says what it ran where it passes, and another does not",
               (got, said, unknown) == ([], ["gate tells: ok a.py --selftest (0.1 s)"], []), (got, said, unknown))
        said = gates_say(start, judged, (
            gate("parts", "echo 'one: 2 of 3 counted anew, 1.0 s'; echo 'two: 0.9 s'; echo 'in 7 s'; exit 0"),))[1]
        # Red when a gate that takes long leaves unsaid which of its parts did.
        expect("a gate that passes says each part that took a second", said == ["gate parts: one: 2 of 3 counted anew, 1.0 s"], said)
        with tempfile.TemporaryDirectory(prefix="wz-land-fixture-") as held:
            tree = Path(held, "tree")
            merged = candidate(root, start, judged, tree)
            waits = gate("waits", "sleep 600 & wait")
            for refused, first in ((False, "echo why; exit 1"), (True, "echo why; exit 1"), (True, "exit 0")):
                begun = Gates(tree, start, merged, (waits, gate("first", first)))
                begun.running[1].waits.join()
                got, said, unknown = begun.told(Stages(still), refused)
                begun.end()
                # Red when an item refused already, or by one gate, is answered once every other has ended; when what has
                # ended by then is not told; or when a gate nobody waited for is one that did not judge.
                expect(f"an item refused {'already' if refused else 'by a gate'} is told what has ended, and what was not waited for",
                       [(g.name, text) for g, text in got] == ([("first", "why")] if "1" in first else [])
                       and said == ["not waited for, as the item is refused: gate waits"] and unknown == [], (got, said, unknown))
            begun = Gates(tree, start, merged, (gate("unread", "exit 2"), gate("no", "sleep 0.2; exit 1")))
            got, said, unknown = begun.told(Stages(still))
            begun.end()
            expect("a gate that did not judge refuses nothing, and ends no wait",
                   [g.name for g, _ in got] == ["no"] and len(unknown) == 1 and said == [], (got, said, unknown))
            busy = "import time\nwhile time.process_time() < 0.3: pass"
            begun = Gates(tree, start, merged, (gate("busy", f"{shlex.quote(sys.executable)} -I -c {shlex.quote(busy)}; exit 0"),
                                                gate("idle", "sleep 0.5")))
            stages = Stages(still)
            begun.told(stages)
            begun.end()
            used = dict(stages.used)
            if sys.platform == "linux":
                # Red when a gate is told by its own shell's seconds and not by those of what it ran, or by the wall's.
                expect("the seconds a gate used are those of what it ran, and not those it waited",
                       set(used) == {"gate busy", "gate idle"} and used["gate busy"] >= 0.25 > used["gate idle"]
                       and "land preflight: used " in stages.line().split("\n")[1], (used, stages.line()))
            begun = Gates(tree, start, merged, (waits,))
            runs = [one.run for one in begun.running]
            begun.end()
            program = Path(held, "a cargo")
            program.write_text("#!/bin/sh\ncase $1 in ended) kill -TERM $$ ;; starts) kill -KILL $PPID ;; refuses) exit 101 ;; esac\n",
                               encoding="utf-8")
            program.chmod(0o755)
            begun = Gates(tree, start, merged, (
                gate("ended", "cargo ended; echo why; exit 1"), gate("starts", "cargo starts; exit 1"),
                gate("passes", "cargo ended; exit 0"), gate("refuses", "cargo refuses || exit 1"),
                gate("both", "cargo reads && exit 1")), cargo=str(program))
            got, said, unknown = begun.told(Stages(still), every=True)
            begun.end()
            # Red when a gate whose program a signal ended refuses the item for it: its own end, or that of the shell the
            # program is named by.
            expect("a gate that refuses as a signal ended its cargo did not judge, and which one is said",
                   [line.split(" (rc 1)")[0] for line in unknown]
                   == [f"gate {name} could not judge it, a signal ended its cargo {name}" for name in ("ended", "starts")]
                   and "why" in unknown[0], (got, unknown))
            expect("CONTROL: one whose cargo ended by itself refuses, whatever cargo said",
                   [g.name for g, _ in got] == ["refuses", "both"], got)
        # Asked first (end_group), a shell that heeds SIGTERM ends of it, before any SIGKILL.
        expect("a gate ended is ended with its program", [run.returncode for run in runs] == [-signal.SIGTERM],
               [run.returncode for run in runs])
        got = gates_say(start, judged, (gate("loud", "head -c 300000 /dev/zero | tr '\\0' x; echo; echo last; exit 1"),))[0]
        # Red when a gate's words are read through a pipe it fills before anyone reads it.
        expect("a gate that says much is heard to its end", bool(got) and got[0][1].endswith("last"), len(got))

        # An item that carries another, and the same item once main took that other by a merge of its own: main
        # and the item then have two merge bases. Red when the gates are asked over a range from either, which
        # holds what the other side brought.
        of_ahead = {"gate.sh": "", "c.txt": edit(body, 5, "ahead"), "gone.txt": "ahead's\n"}
        at(start)
        ahead = fx.commit(of_ahead)
        at(ahead)
        merge_of(fx.commit({"a.txt": edit(body, 2, "main")}), ahead, main)
        crossing = merge_of(_text(root, "rev-parse", "HEAD").strip(), ahead, main)
        at(crossing)
        carrying = fx.commit({"b.txt": edit(body, 9, "carrying")})
        at(main)
        further = fx.commit({"a.txt": edit(edit(body, 2, "main"), 12, "main again"), "d.txt": "main's\n"})
        at(further)
        took_it = merge_of(fx.commit(of_ahead), further, ahead)
        at(took_it)
        since = fx.commit({"gone.txt": None})
        expect("CONTROL: the item and main have more than one merge base",
               len(_text(root, "merge-base", "--all", since, carrying).split()) == 2)
        # As a gate that holds a row to who may move it: any path but the two items' own is main's.
        rows = gate("rows", 'moved="$(git diff --name-only "$0" "$1" | tr "\\n" " ")"; echo "$moved"; exit 1')
        for what, onto, moves in (("before the item it carries landed", further, "b.txt c.txt gate.sh gone.txt"),
                                  ("after it landed by another merge", since, "b.txt")):
            got, _, unknown = gates_say(onto, carrying, (rows,))
            expect(f"an item that carries another is asked of what main lacks {what}",
                   [text for _, text in got] == [moves] and unknown == [], (got, unknown))
        rounds = f"{ROUNDS_PENDING}ahead.toml"
        at(ahead)
        ahead_told = fx.commit({rounds: "ahead's\n"})
        at(ahead_told)
        crossed = merge_of(fx.commit({"a.txt": edit(body, 2, "main")}), ahead_told, main)
        at(further)
        filed_it = merge_of(fx.commit(of_ahead), further, ahead_told)
        # Red when one merge base is read of the two, and the round main filed is taken for a returned item's.
        expect("a round either merge base holds is no returned item's",
               len(_text(root, "merge-base", "--all", filed_it, crossed).split()) == 2
               and added_rounds(root, filed_it, crossed) == [], added_rounds(root, filed_it, crossed))

        # The merge is made, and an item's merges are made again, by the drivers main holds and not by the item's
        # copy of them: here the item's lock driver takes their copy whole, and main's merges the two.
        at(main)
        older = fx.commit({"gate.sh": "", "lock.txt": body, "scripts/lock.sh": 'cp "$3" "$2"\n',
                           BX_TOML: '[land.merge.lock]\npaths  = ["lock.txt"]\ndriver = "sh scripts/lock.sh %O %A %B"\n'})
        newer = fx.commit({"scripts/lock.sh": 'git merge-file -q "$2" "$1" "$3"\n', "lock.txt": edit(body, 10, "mains")})
        at(older)
        lock_a = fx.commit({"lock.txt": edit(body, 2, "ours")})
        at(older)
        lock_b = fx.commit({"lock.txt": edit(body, 15, "theirs")})
        at(lock_a)
        dropping = merge_of(fx.commit({"lock.txt": edit(body, 15, "theirs")}), lock_a, lock_b)
        at(dropping)
        remade = TipGate("0m", "gate.sh", (sys.executable, "-I", "-B", str(REPO_ROOT / "scripts/lib/merge_keeps_parents_gate.py"),
                                           "--range", "{base}..{head}"))
        expect("CONTROL: by the item's own driver, which drops a side's line, its merge is git's",
               gates_say(older, dropping, (remade,)) == ([], [], []))
        got, _, unknown = gates_say(newer, dropping, (remade,))
        expect("a merge the item's older driver made is refused by the driver main holds, as the integrator does",
               [g.name for g, _ in got] == ["0m"] and "lock.txt: a file git merged without conflict" in got[0][1]
               and unknown == [], (got, unknown))
        got = gates_say(newer, lock_a, (gate("lock", "sed -n '2p;10p' lock.txt; exit 1"),))[0]
        # Red when the merge is made in the folder, by the drivers it holds: here one that drops main's line.
        expect("the merge asked of is made by the drivers main holds", [text for _, text in got] == ["ours\nmains"], got)
        with tempfile.TemporaryDirectory(prefix="wz-land-fixture-") as held:
            expect("an item that conflicts with main has no merge to ask of",
                   candidate(root, main, clash, Path(held, "tree")) == "")

        # The hook's gates, off the hook the merge holds.
        hook = ("set -eu\nprepush_refused=0\n_prepush_settle() { exit \"$prepush_refused\"; }\n"
                "# ─── gate 0r — reads the refs ───\n# grades: pushed-range\n# preflight: each gate's setup\n"
                "read -r _ tip ref from\n# ─── a part of no gate ───\necho a part\nexit 9\n"
                "# ─── gate 0q — a compile ───\n# preflight: no -- it compiles\nexit 9\n"
                "# ─── gate 1a — passes ───\n[ \"$tip\" = \"$(git rev-parse HEAD)\" ] && [ \"$ref $from\" = "
                f"\"refs/heads/{TARGET} $(git rev-parse HEAD^1)\" ]\n[ \"$0\" = {HOOK} ]\n"
                "# ─── gate 1b2 — refuses ───\necho \"[gate 1b2] no\" >&2\nprepush_refused=1\n"
                "# ─── gate 1c — cannot judge ───\n# preflight: no\nexit 2\n# ─── the end ───\nexit 9\n")
        at(main)
        hooked = fx.commit({HOOK: hook})
        with tempfile.TemporaryDirectory(prefix="wz-land-fixture-") as held:
            tree = Path(held, "tree")
            of_hook = merge_gates(tree, main, candidate(root, main, hooked, tree))
        # Red when a gate of the hook is asked by a list of its own, or one is left out with no reason given.
        expect("each gate of the hook is asked but the one that says why not, and one that gives no reason is asked",
               [g.name for g in of_hook] == ["1a", "1b2", "1c"], [g.name for g in of_hook])
        got, _, unknown = gates_say(main, hooked, of_hook)
        expect("each by itself, on the line the landing pushes, and settled as the hook settles",
               [(g.name, text) for g, text in got] == [("1b2", "[gate 1b2] no")]
               and [line.partition(":")[0] for line in unknown] == ["gate 1c could not judge it (rc 2)"], (got, unknown))
        at(hooked)
        hookless = fx.commit({HOOK: None})
        at(main)
        unset = fx.commit({HOOK: hook.replace("each gate's setup", "no -- x")})
        for what, over, holds_it in (("the merge no longer holds", hooked, hookless), ("names no setup", main, unset)):
            told = ""
            with tempfile.TemporaryDirectory(prefix="wz-land-fixture-") as held:
                tree = Path(held, "tree")
                merged = candidate(root, over, holds_it, tree)
                try:
                    merge_gates(tree, over, merged)
                except GitError as err:
                    told = str(err)
            # Red when a hook nothing can be read off is one with no gate.
            expect(f"a hook that {what} ends the check", HOOK in told, told)
        at(judged)
        # Gate `lanes` on a workspace moved to the root: the real check, on a tree of one lane.
        import lanes_gate

        of_tree = ("import sys\nfrom pathlib import Path\n"
                   f"sys.path.insert(0, {str(Path(lanes_gate.__file__).parent)!r})\nimport lanes_gate\n"
                   "sys.exit(lanes_gate.check(Path(__file__).resolve().parents[2]))\n")
        manifest = '[workspace]\nmembers = ["app"]\n'
        lock = 'version = 3\n\n[[package]]\nname = "app"\nversion = "0.1.0"\n'
        declared = 'schema = "wz-lanes/7"\n\n[[lane]]\nid = "A"\nfn = "layer_a_x"\nclass = "D"\npackages = ["crates:app"]\n'
        in_crates = fx.commit({
            "scripts/lib/lanes_gate.py": of_tree, "scripts/lib/lanes.toml": declared,
            "scripts/run-ci.sh": "layer_a_x() {\n    cargo test -p app\n}\nrun_layer A layer_a_x || overall=1\n",
            "crates/Cargo.toml": manifest, "crates/Cargo.lock": lock, "crates/app/src/lib.rs": "\n",
            "crates/app/Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\n'})
        lane_gate = tuple(g for g in TIP_GATES if g.name == "lanes")
        got, said, unknown = gates_say(judged, in_crates, lane_gate)
        expect("CONTROL: an item whose lanes name what the tree holds passes gate lanes",
               len(lane_gate) == 1 and got == [] and said == [], (got, said))
        to_root = {"crates/Cargo.toml": None, "crates/Cargo.lock": None, "Cargo.lock": lock,
                   "Cargo.toml": manifest.replace('"app"', '"crates/app"')}
        moved = fx.commit(to_root)
        got, said, unknown = gates_say(in_crates, moved, lane_gate)
        # Red when a manifest is not what the gate is asked over, or the gate is not among TIP_GATES.
        expect("an item that moves a workspace and leaves what the lanes declare of it is refused",
               [g.name for g, _ in got] == ["lanes"] and "package `crates:app` is a local package of no workspace"
               in got[0][1] and said == [], (got, said))
        beside = fx.commit({"b.txt": edit(body, 9, "beside")})
        got, said, unknown = gates_say(moved, beside, lane_gate)
        expect("CONTROL: an item that moves none of what it reads is not asked, whatever main holds",
               got == [] and said == [], (got, said))
        at(in_crates)
        followed = fx.commit({**to_root, "scripts/lib/lanes.toml": declared.replace("crates:app", ".:app")})
        got, said, unknown = gates_say(in_crates, followed, lane_gate)
        expect("and one whose declaration follows the workspace passes", got == [] and said == [], (got, said))
        # Gate `rows`: the real check, over a table one item adds a leg to and another a comment.
        import row_table

        of_table = ("import sys\nfrom pathlib import Path\n"
                    f"sys.path.insert(0, {str(REPO_ROOT / 'scripts/lib')!r})\nimport row_table\n"
                    "assert sys.argv[1] == '--new-legs'\n"
                    "found = row_table.range_findings(Path.cwd(), sys.argv[2])\n"
                    "print('\\n'.join(found))\nsys.exit(1 if found else 0)\n")
        at(judged)
        one_leg = fx.commit({"scripts/lib/row_table.py": of_table, row_table.LEGS_TABLE: row_table.legs_text(["app|hook||m::"])})
        names_gate = tuple(g for g in TIP_GATES if g.name == "rows")
        two_legs = fx.commit({row_table.LEGS_TABLE: row_table.legs_text(["app|hook||m::", "app|hook||n::"])})
        got, said, unknown = gates_say(one_leg, two_legs, names_gate)
        # Red when a leg may take a name its rows do not give, or the gate is not among TIP_GATES.
        expect("an item whose new leg is named by hand is refused, and main's own leg is not",
               [g.name for g, _ in got] == ["rows"] and "'app:n:::1'" in got[0][1] and "'app:m:::0'" not in got[0][1] and said == [], (got, said))
        at(one_leg)
        retold = fx.commit({row_table.LEGS_TABLE: row_table.legs_text(["app|hook||m::"], "# the legs")})
        got, said, unknown = gates_say(one_leg, retold, names_gate)
        expect("CONTROL: an item that adds no leg passes, whatever main's are named", got == [] and said == [] and unknown == [], (got, said, unknown))
        # Gate `manual`: the real check, over the export's schema and versions as this tree records them.
        import capi_manual

        of_manual = ("import sys\nfrom pathlib import Path\n"
                     f"sys.path.insert(0, {str(REPO_ROOT / 'scripts/lib')!r})\nimport capi_manual\n"
                     "sys.exit(capi_manual.run(sys.argv[1:], Path.cwd(), show=capi_manual.git_show))\n")
        schema, digests = capi_manual.REFERENCE_SCHEMA.as_posix(), capi_manual.REFERENCE_VERSIONS.as_posix()
        recorded = (REPO_ROOT / digests).read_text(encoding="utf-8")
        first = {"versions": {"0": "a" * 64, **json.loads(recorded)["versions"]}}
        at(judged)
        with_first = fx.commit({"scripts/lib/capi_manual.py": of_manual, digests: json.dumps(first),
                                schema: (REPO_ROOT / schema).read_text(encoding="utf-8")})
        manual_gate = tuple(g for g in TIP_GATES if g.name == "manual")
        rewritten = fx.commit({digests: recorded})
        got, said, unknown = gates_say(with_first, rewritten, manual_gate)
        # Red when an item may take back a version main records, or the gate is not among TIP_GATES.
        expect("an item that takes back a recorded version of the export is refused",
               [g.name for g, _ in got] == ["manual"] and "version 0 was recorded" in got[0][1] and unknown == [], (got, said, unknown))
        at(with_first)
        respaced = fx.commit({digests: json.dumps(first, indent=1)})
        got, said, unknown = gates_say(with_first, respaced, manual_gate)
        expect("CONTROL: one that keeps them all passes", got == [] and unknown == [], (got, said, unknown))
        facts = next(g for g in TIP_GATES if g.name == "facts")
        # Red when the ledger is held to a main the clone last fetched.
        expect("the published facts are held to the main the landing names",
               facts.argv("b", "h") == ["bash", WZ_VERIFY, "publish_selector_paths", "--check", "b"], facts.argv("b", "h"))
        # Gate `job-reads`: the real check, over a job whose build only its entry says.
        of_rows = ("import sys\nfrom pathlib import Path\n"
                   f"sys.path.insert(0, {str(REPO_ROOT / 'scripts/lib')!r})\nimport lane_digest\n"
                   "assert sys.argv[1] == '--range'\n"
                   "found, asked = lane_digest.changed_row_findings(Path.cwd(), *sys.argv[2].split('..'))\n"
                   "print('\\n'.join(found))\nsys.exit(1 if found else 0)\n")
        rows, head_row = "scripts/lib/job_reads.toml", 'schema = "wz-job-reads/1"\n'
        one_row = head_row + '\n[[job]]\nid = "ci.yml:built"\npackages = ["crates:app"]\nreason = "read at run time"\n'
        build = '      - run: for p in $(cat list); do cargo build -p "$p"; done\n'
        workflow = "on: push\njobs:\n  built:\n    runs-on: ubuntu-latest\n    steps:\n" + build
        at(in_crates)
        with_rows = fx.commit({"scripts/lib/lane_digest.py": of_rows, rows: one_row, ".github/workflows/ci.yml": workflow})
        rows_gate = tuple(g for g in TIP_GATES if g.name == "job-reads")
        rowless = fx.commit({rows: head_row})
        got, said, unknown = gates_say(with_rows, rowless, rows_gate)
        # Red when a row a job is unreadable without can land out, or the gate is not among TIP_GATES.
        expect("an item that takes out a row its job still needs is refused, for that job",
               [g.name for g, _ in got] == ["job-reads"]
               and "job ci.yml:built cannot be read without an entry" in got[0][1] and said == [], (got, said))
        read_whole = fx.commit({".github/workflows/ci.yml": workflow.replace(build, "      - run: cargo build -p app\n")})
        got, said, unknown = gates_say(with_rows, read_whole, rows_gate)
        expect("CONTROL: the row taken out with the call it stood for passes", got == [] and said == [], (got, said))
        at(with_rows)
        unread = fx.commit({".github/workflows/ci.yml": workflow + "  other:\n    runs-on: ubuntu-latest\n    steps:\n" + build})
        got, said, unknown = gates_say(with_rows, unread, rows_gate)
        # The bound the gate states: such a job is Layer C0's to find.
        expect("and an item that changes no row is not asked", got == [] and said == [], (got, said))
        at(judged)
        with_verify = judged
        # Gate `model`, its script's part played by one that holds a manifest's names to its model.
        named, model_of, writer = "crates/app/Cargo.toml", "sources/features/app.scxml", "scripts/lib/sce_feature_model.py"
        with_model = fx.commit({
            named: "[features]\na = []\n", model_of: "a\n",
            writer: "import re, sys\nfrom pathlib import Path\nassert sys.argv[1:] == ['--owed']\n"
                    f"text = Path({named!r}).read_text()\n"
                    "if 'loop' in text:\n    print('sce-feature-model FAIL: a cycle')\n    sys.exit(1)\n"
                    f"if re.findall(r'^(\\w+) =', text, re.M) != Path({model_of!r}).read_text().split():\n"
                    f"    print('the landing writes {model_of}')\nprint('beside it')\n"})
        model_gate = tuple(g for g in TIP_GATES if g.name == "model")
        got, said, unknown = gates_say(with_verify, with_model, model_gate)
        expect("CONTROL: an item whose manifest and model agree passes gate model",
               len(model_gate) == 1 and got == [] and said == [], (got, said))
        looped = fx.commit({named: "[features]\nloop = []\n"})
        got, said, unknown = gates_say(with_model, looped, model_gate)
        # Red when a manifest the landing's action would end on is submitted, and stops the queue there.
        expect("an item whose manifest gives no model is refused",
               [(g.name, text) for g, text in got] == [("model", "sce-feature-model FAIL: a cycle")] and said == [],
               (got, said))
        at(with_model)
        unmodelled = fx.commit({named: "[features]\na = []\nb = []\n"})
        got, said, unknown = gates_say(with_model, unmodelled, model_gate)
        # Red when a crate's manifest is not what the gate is asked over, or when a lane that adds a feature
        # is refused for the model the landing writes, or is not told of it.
        expect("an item that gives a manifest a feature its model lacks passes, and what the landing writes is said",
               got == [] and said == [f"the landing writes {model_of}"], (got, said))
        at(unmodelled)
        beside = fx.commit({"b.txt": edit(body, 9, "beside a model")})
        got, said, unknown = gates_say(unmodelled, beside, model_gate)
        expect("CONTROL: an item that moves no manifest and no model is not asked", got == [] and said == [], (got, said))
        change = next(g for g in TIP_GATES if g.name == "change")
        # Red when what main already has is laid on the item, or a binary that is not kept passes it.
        expect("the gates the commit hook asks are asked of the merge against main's tip, with their binary made",
               change.argv("b", "h") == ["bash", WZ_VERIFY, "change", "h", "b"], change.argv("b", "h"))
        # Gate `tools` on a tool that comes with no budget: the real check, over the fixture's own.
        of_tools = ("import sys\nfrom pathlib import Path\n"
                    f"sys.path.insert(0, {str(REPO_ROOT / 'scripts/lib')!r})\nimport tool_memory_gate\n"
                    "found = tool_memory_gate.range_findings(Path.cwd(), sys.argv[2])\n"
                    "print('\\n'.join(found))\nsys.exit(bool(found))\n")
        held_tool = 'if __name__ == "__main__":\n    import tool_memory\n\n    tool_memory.hold(__file__)\n'
        row = '[tool."%s"]\nmem_mb = 64\nwhere = "local"\n'
        at(judged)
        with_tool = fx.commit({"scripts/lib/tool_memory_gate.py": of_tools,
                               "scripts/lib/old.py": 'if __name__ == "__main__":\n    pass\n',
                               "scripts/lib/tool_budgets.toml": row % "old.py"})
        tools_gate = tuple(g for g in TIP_GATES if g.name == "tools")
        added = fx.commit({"scripts/lib/new.py": held_tool})
        got, said, unknown = gates_say(with_tool, added, tools_gate)
        # Red when a new tool with no row lands, or one main already holds wrongly is laid on the item.
        expect("an item that adds a tool with no memory budget is refused, for that tool alone",
               [(g.name, text.strip()) for g, text in got]
               == [("tools", 'new.py: a tool with no [tool."new.py"] in scripts/lib/tool_budgets.toml')]
               and said == [], (got, said))
        given = fx.commit({"scripts/lib/tool_budgets.toml": row % "new.py" + "\n" + row % "old.py"})
        got, said, unknown = gates_say(with_tool, given, tools_gate)
        expect("CONTROL: the same tool with its budget passes", got == [] and said == [], (got, said))
        # Gate `calls` on a function given another parameter: the real check, over the fixture's own tree.
        of_calls = ("import sys\nfrom pathlib import Path\n"
                    f"sys.path.insert(0, {str(REPO_ROOT / 'scripts/lib')!r})\nimport sibling_call_gate as calls\n"
                    "assert sys.argv[1] == '--range'\n"
                    "sys.exit(calls.say(calls.range_findings(Path.cwd(), *sys.argv[2].split('..')), 'the item'))\n")
        at(judged)
        with_calls = fx.commit({"scripts/lib/sibling_call_gate.py": of_calls, "scripts/lib/lender.py": "def lent(a):\n    pass\n",
                                "scripts/lib/borrower.py": "import lender\n\nlender.lent(1)\n"})
        calls_gate = tuple(g for g in TIP_GATES if g.name == "calls")
        wider = fx.commit({"scripts/lib/lender.py": "def lent(a, b):\n    pass\n"})
        got, said, unknown = gates_say(with_calls, wider, calls_gate)
        # Red when a caller the item leaves alone is not read, or the gate is not among TIP_GATES.
        expect("an item that gives a function a parameter its caller does not give is refused",
               [(g.name, text.splitlines()[0]) for g, text in got]
               == [("calls", "sibling-calls: scripts/lib/borrower.py:3: lender.lent is not given b")] and unknown == [],
               (got, said, unknown))
        both = fx.commit({"scripts/lib/borrower.py": "import lender\n\nlender.lent(1, 2)\n"})
        got, said, unknown = gates_say(with_calls, both, calls_gate)
        expect("CONTROL: the same item with its caller changed passes", got == [] and unknown == [], (got, said, unknown))
        # Gate `derives` on a file a derive takes no form of: the real check, over the fixture's own tree.
        import derive_rehearsal

        of_derives = ("import sys\nfrom pathlib import Path\n"
                      f"sys.path.insert(0, {str(REPO_ROOT / 'scripts/lib')!r})\nimport derive_rehearsal\n"
                      "assert sys.argv[1] == '--range'\nsys.exit(derive_rehearsal.judge(Path.cwd(), sys.argv[2]))\n")
        derive = ", ".join(f'"{name}"' for name in ("count", *derive_rehearsal.LEFT))
        at(judged)
        with_derive = fx.commit({"scripts/lib/derive_rehearsal.py": of_derives, "listed.txt": "a form\n",
                                 BX_TOML: '[actions.count]\nrun = "grep -q form listed.txt || { echo no form of it; exit 1; }"\n'
                                          f'inputs = ["listed.txt"]\n\n[land]\nderive = [{derive}]\n'})
        derives_gate = tuple(g for g in TIP_GATES if g.name == "derives")
        formless = fx.commit({"listed.txt": "another\n"})
        got, said, unknown = gates_say(with_derive, formless, derives_gate)
        # Red when what a derive refuses is found by the landing alone, or the gate is not among TIP_GATES.
        expect("an item a derive of the landing refuses is refused, in the derive's words",
               [g.name for g, _ in got] == ["derives"] and "no form of it" in got[0][1] and unknown == [], (got, said, unknown))
        at(with_derive)
        formed = fx.commit({"listed.txt": "another form\n"})
        got, said, unknown = gates_say(with_derive, formed, derives_gate)
        expect("CONTROL: one the derive takes passes", got == [] and unknown == [], (got, said, unknown))
        # Gate `drops` on a recorded test taken away: the real check, over the fixture's own tree.
        import row_table
        import test_sets

        of_drops = ("import sys\nfrom pathlib import Path\n"
                    f"sys.path.insert(0, {str(REPO_ROOT / 'scripts/lib')!r})\nimport test_sets\n"
                    "assert sys.argv[1:3] == ['--check', '--range']\n"
                    "sys.exit(test_sets.check_range(Path.cwd(), *sys.argv[3].split('..')))\n")
        kept_test, gone_test = "#[test]\nfn kept() {}\n", "#[test]\nfn gone() {}\n"
        at(judged)
        with_tests = fx.commit({"scripts/lib/test_sets.py": of_drops, "Cargo.toml": '[workspace]\nmembers = [\n    "crates/app",\n]\n',
                                "crates/app/Cargo.toml": '[package]\nname = "app"\n', "crates/app/src/lib.rs": kept_test + gone_test,
                                "deploy/test-sets/C1x.txt": test_sets.render_record({f"leg :: app|src/lib.rs|{n}" for n in ("gone", "kept")})})
        drops_gate = tuple(g for g in TIP_GATES if g.name == "drops")
        dropping = fx.commit({"crates/app/src/lib.rs": kept_test})
        got, said, unknown = gates_say(with_tests, dropping, drops_gate)
        # Red when an item may take a recorded test away in silence, or the gate is not among TIP_GATES.
        expect("an item that takes a recorded test away with no row is refused, for that test alone",
               [g.name for g, _ in got] == ["drops"] and "takes its fn away" in got[0][1] and "|gone" in got[0][1]
               and "|kept" not in got[0][1] and said == [], (got, said))
        reasoned = fx.commit({test_sets.REMOVED_FILE: row_table.render(row_table.Table(
            test_sets.REMOVED_HEADER, (row_table.Row("C1x :: app|src/lib.rs|gone", "it went"),)))})
        got, said, unknown = gates_say(with_tests, reasoned, drops_gate)
        expect("CONTROL: the same item with the reason passes", got == [] and said == [], (got, said))
        at(judged)
        got, said, unknown = gates_say(main, judged, tuple(
            TipGate(path, "gate.sh", ("bash", "-c", "exit 1"), reads=(path,)) for path in ("a.txt", "b.txt")))
        # Red when an item is judged by a gate it moves nothing of, a minute for nothing.
        expect("a gate that says what it judges by is run where the item moves some of it",
               [g.name for g, _ in got] == ["b.txt"] and said == unknown == [], (got, said, unknown))
        told_by = Report(main, judged, gates=[(gate("1x", ""), "why\nthen")])
        expect("a report with a gate that refuses refuses, and says the gate and its words",
               told_by.refused() and any("GATE 1x" in ln for ln in told_by.lines())
               and "      why" in told_by.lines(), told_by.lines())
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as why:
            ends = [run_check(root, None, False, False, judged, start, (gate("1x", script),))
                    for script in ("echo no; exit 1", "exit 0")]
        timed = iter(range(100))
        with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()):
            run_check(root, None, False, False, judged, start, (gate("1x", "exit 0"),), clock=lambda: float(next(timed)))
        expect("the check says what each part took, each gate by itself", any(
            ln.startswith("land preflight: took ") and re.search(r"\bmerge \d+\.0\b.*\bgate 1x \d+\.0", ln)
            for ln in out.getvalue().splitlines()), out.getvalue())
        late = root / ".git" / "fx-late"
        both = (gate("no", "exit 1"), gate("late", f"sleep 1; : >{late}; exit 1"))
        said_of: list[str] = []
        for alone in (False, True):
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as told_all:
                run_check(root, None, False, False, judged, start, both, alone=alone)
            said_of.append(told_all.getvalue())
        # Red when a submission a gate refuses is held until the others end, or a lane is not told all of them at once.
        expect("a submission is answered at its first refusal, and a tip judged alone is told every one",
               "gate late" in said_of[0] and "GATE late" not in said_of[0] and "GATE late" in said_of[1], said_of)
        # Red when the check does not ask the hook's gates. Nothing read the queue: 2 where none refuses.
        expect("the check refuses an item one of the hook's gates refuses",
               ends == [EXIT_FAIL, EXIT_USAGE] and "GATE 1x" in why.getvalue(), (ends, why.getvalue()))
        ask = root / ".git" / "fx-queue"
        ask.write_text('#!/bin/sh\necho \'{"order": [], "items": []}\'\n', encoding="utf-8")
        ask.chmod(0o755)
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as why:
            ends = [run_check(root, str(ask), False, False, judged, start, (gate("1x", script),))
                    for script in ("exit 0", "exit 2")]
        # Red when an item a gate did not judge is submitted: land.sh submits what ends 0.
        expect("the check ends 0 where all judged, and 2 where one could not",
               ends == [EXIT_OK, EXIT_USAGE] and "NOT JUDGED: gate 1x could not judge it (rc 2)" in why.getvalue(),
               (ends, why.getvalue()))

        # `--tip`: the same judgment with nothing asked and nothing built.
        called = root / ".git" / "fx-called"
        ask.write_text(f'#!/bin/sh\n: >"{called}"\necho \'{{"order": [], "items": []}}\'\n', encoding="utf-8")
        with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as why:
            ends = [run_check(root, str(ask), False, False, judged, start, (gate("1x", script),), alone=True)
                    for script in ("exit 0", "echo no; exit 1", "exit 2", f'[ "${TOOL_BUILD}" = none ]')]
        # Red when a commit no gate refuses is not told so without the queue, or a refusal or a gate that did
        # not judge is lost with it; when a gate may build.
        expect("a tip judged alone ends as its gates say, which build nothing",
               ends == [EXIT_OK, EXIT_FAIL, EXIT_USAGE, EXIT_OK] and "GATE 1x" in why.getvalue()
               and "  ok: merges onto" in out.getvalue() and "ahead in the queue" not in out.getvalue(),
               (ends, out.getvalue(), why.getvalue()))
        expect("and the queue is not asked", not called.exists())
        said_red = Path(root, ".git", *MAIN_RED)
        said_red.parent.mkdir()
        said_red.write_text("main does not compile in form:x\n", encoding="utf-8")
        with contextlib.redirect_stdout(io.StringIO()) as red, contextlib.redirect_stderr(io.StringIO()):
            ends = [run_check(root, None, False, False, judged, start, (gate("1x", "exit 0"),), alone=True)]
        shutil.rmtree(said_red.parent)
        # Red when a lane that meets main's red looks for its cause, or is refused for it.
        expect("a main known red is said, and refuses nothing", ends == [EXIT_OK]
               and "  main does not compile in form:x" in red.getvalue().splitlines()
               and "main is red" not in out.getvalue(), (ends, red.getvalue(), out.getvalue()))
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            ends = [run_check(root, str(ask), False, False, judged, start, (gate("1x", f'[ "${TOOL_BUILD}" != none ]'),))]
        expect("CONTROL: a submission asks it, and its gates may build", ends == [EXIT_OK] and called.exists(), ends)

        # A merge whose gates' binary is kept nowhere until the file `made` is there.
        made, later = root / ".git" / "fx-made", root / ".git" / "fx-later"
        at(judged)
        unmade = fx.commit({WZ_VERIFY: f'[ "$1" != --at-hand ] || {{ [ -f "{made}" ] || exit {NOT_AT_HAND}; exit 0; }}\n'
                                       f'[ "$*" = --build ] && [ "${ASK_IN}" = "{root}" ] && : >"{made}"\n'})
        needs = gate("needs", f'[ -f "{made}" ] || [ "${TOOL_BUILD}" != none ] || exit 2')
        begins: list[tuple[str, ...]] = []

        def begun_of(*asked: str) -> str:
            begins.append(asked)
            return "it is begun"

        def asks_of(*gates: TipGate, **more: object) -> tuple[int, str, list[str]]:
            later.unlink(missing_ok=True)
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(out):
                rc = run_check(root, str(ask), head=unmade, base=start, gates=gates, **more)
            return rc, out.getvalue(), later.read_text(encoding="utf-8").splitlines() if later.exists() else []

        got = asks_of(needs, gate("1x", "exit 0"), later=later)
        # Red when a submission waits for the binary, or its gates are passed over as though they had judged.
        expect("a submission whose gates' binary is kept nowhere is handed on to be judged, on the main it was asked on",
               got[0] == EXIT_MAKING and got[2] == ["--judge", start] and "yet: gate needs" in got[1]
               and "NOT JUDGED" not in got[1], got)
        got = asks_of(needs, gate("1x", "echo why; exit 1"), later=later)
        # Red when a refusal known at once is told only after the build.
        expect("one a gate refuses without it is refused then", got[0] == EXIT_FAIL and got[2] == [] and "GATE 1x" in got[1], got)
        got = asks_of(gate("1x", "exit 0"), later=later)
        expect("one whose gates all answered without it is not handed on", got[0] == EXIT_OK and got[2] == [], got)
        got = asks_of(needs)
        expect("CONTROL: where the caller hands nothing on, the gates make it", got[0] == EXIT_OK, got)
        got = asks_of(needs, alone=True, starts=begun_of)
        # Red when a lane is told its commit was judged, or has to make the binary by hand.
        expect("a lane that asks is told what is not judged, and the binary is begun", got[0] == EXIT_USAGE
               and "NOT JUDGED: gate needs" in got[1] and "it is begun" in got[1] and begins == [(unmade, "--judge", start)], (got, begins))
        why_not = binary_made(root, unmade, start, 60.0)
        expect("what is begun makes it of the merge, asked from the clone", why_not == "" and made.exists(), why_not)
        got = asks_of(needs, later=later)
        # Red when a binary that is kept is taken for none.
        expect("and once it is kept every gate answers in the call", got[0] == EXIT_OK and got[2] == [], got)
        why_not = binary_made(root, judged, start, 60.0)
        expect("one that cannot be made is said", why_not.startswith(f"{WZ_VERIFY} --build ended "), why_not)

        # The bx.toml main would hold after the item, read as the integrator reads it.
        reader = root / ".git" / "fx-bx-fleet"
        reader.write_text('#!/bin/sh\n[ "$1 $2 $3" = "decl validate --no-registry" ] || exit 9\n'
                          'grep -q strange "$4" || { echo "$4: warning: w"; exit "$(sed -n "s/^end = //p" "$4")"; }\n'
                          'echo "$4: warning: w"; echo "$4: table x is not part of it"\n'
                          'echo "$4: TOML parse error at line 2"; echo "unknown field strange"; exit 1\n',
                          encoding="utf-8")
        reader.chmod(0o755)
        at(start)
        held = fx.commit({BX_TOML: "end = 0\nrun = 1\npad = 1\npad = 2\nkey = 1\n"})
        fine = fx.commit({BX_TOML: "end = 0\nrun = 1\npad = 1\npad = 2\nkey = 2\n"})
        strange = fx.commit({BX_TOML: "end = 0\nstrange = 1\npad = 1\npad = 2\nkey = 2\n"})
        blind = fx.commit({BX_TOML: "end = 3\nrun = 1\npad = 1\npad = 2\nkey = 2\n"})
        at(held)
        aside = fx.commit({"a.txt": edit(body, 12, "aside")})
        at(strange)
        repaired = fx.commit({BX_TOML: "end = 0\nrun = 2\npad = 1\npad = 2\nkey = 2\n"})
        at(strange)
        beside = fx.commit({"a.txt": edit(body, 12, "beside")})

        def read_as(commit: str, onto: str, program: str | None = str(reader)) -> tuple[int, str]:
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(out):
                return run_check(root, None, False, False, commit, onto, (), program), out.getvalue()

        rc, said_so = read_as(strange, held)
        # Red when a bx.toml the integrator cannot read is submitted.
        expect("a bx.toml the integrator's reader refuses refuses the item, in the reader's words",
               rc == EXIT_FAIL and "      bx.toml: TOML parse error at line 2\n      unknown field strange\n" in said_so
               and "not part of it" not in said_so and "warning" not in said_so and "every item after" in said_so,
               (rc, said_so))
        # Red when a commit's bx.toml is not read as the integrator reads it before the commit is made.
        with contextlib.redirect_stderr(io.StringIO()) as told:
            of_commits = [check_declaration(root, rev, with_reader) for rev, with_reader in (
                (strange, str(reader)), (fine, str(reader)), (blind, str(reader)), (fine, None))]
        expect("a commit's bx.toml is asked of the same reader, and one nothing read is no pass",
               of_commits == [EXIT_FAIL, EXIT_OK, EXIT_USAGE, EXIT_USAGE] and "unknown field strange" in told.getvalue(),
               (of_commits, told.getvalue()))
        of_hook = root / ".git" / "fx-index"
        for tree in (fine, strange):
            git(root, "read-tree", tree, env={"GIT_INDEX_FILE": str(of_hook)})
            with contextlib.redirect_stderr(io.StringIO()):
                rc = check_declaration(root, ":", str(reader), str(of_hook))
            # Red when the index a hook commits is not the one read, but the repository's.
            expect(f"the index a commit is made from is the one asked ({'taken' if tree == fine else 'refused'})",
                   rc == (EXIT_OK if tree == fine else EXIT_FAIL), rc)
        # Nothing read the queue, so a check that refuses nothing ends 2.
        for what, commit, onto in (("a bx.toml it reads", fine, held), ("an item that leaves bx.toml alone", aside, held),
                                   ("an item beside a bx.toml main itself cannot read", beside, strange),
                                   ("an item that repairs that bx.toml", repaired, strange)):
            rc, said_so = read_as(commit, onto)
            expect(f"{what} refuses nothing", rc == EXIT_USAGE and "bx.toml" not in said_so, (rc, said_so))
        # Red when the item's own file is read and not the one the merge makes: main changed another line.
        at(held)
        mains = fx.commit({BX_TOML: "end = 0\nstrange = 1\npad = 1\npad = 2\nkey = 1\n"})
        rc, said_so = read_as(fine, mains)
        expect("the bx.toml read is the one the merge makes", rc == EXIT_FAIL and "unknown field strange" in said_so,
               (rc, said_so))
        for what, commit, program in (("that could not judge", blind, str(reader)), ("the machine lacks", fine, None),
                                      ("that does not start", fine, str(root / "nowhere"))):
            rc, said_so = read_as(commit, held, program)
            expect(f"a reader {what} is said, and refuses nothing",
                   rc == EXIT_USAGE and "was not read as the integrator reads it" in said_so, (rc, said_so))

        # What the generator of out/** reads, changed by an item.
        regen = (f'[actions.{REGEN}]\nrun = "x"\ninputs = ["src/**"]\noutputs = ["out/**"]\ncache = true\n\n'
                 f'[land]\nderive = ["{REGEN}"]\n')
        chart = "formal-transport-models"
        two = regen.replace(f'["{REGEN}"]', f'["{REGEN}", "{chart}"]') + (
            f'\n[actions.{chart}]\nrun = "y"\ninputs = ["chart/**", "src/shared/**"]\n'
            'outputs = ["tla/A.tla", "tla/B C.tla"]\ncache = true\n')
        at(start)
        judged_by = "import sys\nsys.exit(0 if 'fresh' in open('out/a.rs').read() else 1)\n"
        gen = fx.commit({BX_TOML: regen, "src/a": "0\n", "out/a.rs": "0\n", OUT_STALE: judged_by, "gate.sh": ""})
        sources = fx.commit({"src/a": "1\n"})
        at(gen)
        fresh = fx.commit({"src/a": "1\n", "out/a.rs": "fresh\n"})
        at(gen)
        stale = fx.commit({"src/a": "1\n", "out/a.rs": "old\n"})
        at(gen)
        other = fx.commit({"b.txt": edit(body, 9, "other")})
        at(gen)
        both = fx.commit({BX_TOML: two, "src/shared/x": "1\n", "tla/A.tla": "written\n"})

        def reads(commit: str) -> list[Generator]:
            at(commit)
            return to_generate(root, _changed(root, gen, commit), commit)

        # Red when an item whose documents no run of the generator took is submitted without one.
        expect("an item that changes what a generator reads is run through it, stale files of it or none",
               reads(sources) == reads(stale) == [Generator(REGEN, ["src/a"])], (reads(sources), reads(stale)))
        expect("not one that carries what the generator writes of it, nor one that changes nothing it reads",
               reads(fresh) == reads(other) == [], (reads(fresh), reads(other)))
        # Red when the second is not asked, or the files of one that cannot be told stale are taken for evidence.
        expect("each generator is asked by its own name", reads(both) == [
            Generator(REGEN, ["src/shared/x"]), Generator(chart, ["src/shared/x"])], reads(both))

        # bx as the door meets it: the queue is empty, and an action ends as the case says, having written its output.
        runner = root / ".git" / "fx-bx"
        runner.write_text('#!/bin/sh\nif [ "$1" = --land-queue ]; then echo \'{"order": [], "items": []}\'; exit; fi\n'
                          'echo "$* $(git rev-parse HEAD^2) $(cat src/a)" >>"$0.ran"\necho "src/a:1: FAIL no such state"\nexit "$(cat "$0.end")"\n', encoding="utf-8")
        runner.chmod(0o755)

        def submitted(commit: str, end: int, alone: bool = False, says: int = 0, **more: object) -> tuple[int, str, list[str]]:
            at(commit)
            Path(f"{runner}.end").write_text(f"{end}\n", encoding="utf-8")
            ran = Path(f"{runner}.ran")
            ran.write_text("", encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(out):
                rc = run_check(root, str(runner), head=commit, base=gen, gates=(gate("1x", f"exit {says}"),), alone=alone, **more)
            return rc, out.getvalue(), ran.read_text(encoding="utf-8").splitlines()

        def a_run(commit: str, src: str = "1", *names: str) -> str:
            return f"--actions -- {' '.join(names or (REGEN,))} {commit} {src}"

        rc, words, ran = submitted(sources, 0)
        # Red when the call is left to a person, or another tree is derived than the integrator would.
        expect("the item is derived as the landing derives it, and one that takes it goes on", rc == EXIT_OK
               and ran == [a_run(sources)] and "NOT GENERATED" not in words and "generated code" in words, (rc, words, ran))
        # Red when a submission waits for minutes of the fleet though its caller hands the item on.
        key_file = root / ".git" / "fx-key"
        rc, words, ran = submitted(sources, 0, making=key_file)
        expect("where the caller has it made apart nothing is run, and its key is said", rc == EXIT_MAKING and ran == []
               and re.fullmatch(r"[0-9a-f]{64}\n", key_file.read_text(encoding="utf-8")) is not None, (rc, words, ran))
        key_file.unlink()
        expect("and an item no generator reads is none of those",
               submitted(other, 0, making=key_file)[0] == EXIT_OK and not key_file.exists())
        asks = reads(sources)
        at(sources)
        beside = fx.commit({"b.txt": edit(body, 12, "beside")})
        moved = fx.commit({"src/a": "2\n"})
        keys = [generator_key(root, commit, asks) for commit in (sources, beside, moved)]
        # Red when a round beside the sources makes their result again, or two sources are taken for one.
        expect("a key is of what the generator reads and of nothing else", keys[0] == keys[1] != keys[2], keys)
        rc, words, ran = submitted(sources, 1)
        expect("an item the generator refuses is refused by its words", rc == EXIT_FAIL and "NOT GENERATED" in words
               and "it changes src/a, which" in words and "src/a:1: FAIL no such state" in words, (rc, words))
        rc, words, ran = submitted(sources, 75)
        # Red when a generator that gave no answer lets the item by, or is said to have refused it.
        expect("one bx gave no answer of is not judged", rc == EXIT_USAGE and "NOT JUDGED" in words and "ended 75" in words
               and "NOT GENERATED" not in words, (rc, words))
        rc, words, ran = submitted(both, 0)
        expect("two that read the item are asked in one call", rc == EXIT_OK and ran == [a_run(both, "0", REGEN, chart)], (rc, ran))
        told_of: list[tuple[str, ...]] = []

        def begun(*asked: str) -> str:
            told_of.append(asked)
            return "begun"

        rc, words, ran = submitted(sources, 1, True, starts=begun)
        # Red when a lane that asks alone waits, or leaves the making to who submits its commit.
        expect("asked alone it is begun, and not waited for", rc == EXIT_OK and ran == [] and told_of == [(sources, "--key", keys[0])]
               and "reads: begun" in words, (rc, words, told_of))
        told_of.clear()
        submitted(sources, 0, True, 1, starts=begun)
        expect("and not for an item a gate refuses", told_of == [], told_of)
        for what, got in (("nothing a generator reads", submitted(other, 1)), ("no run, asked alone,", submitted(sources, 1, True))):
            expect(f"an item with {what} waits for none", got[0] == EXIT_OK and got[2] == [], got)
        expect("and alone that is said", "is asked where it is submitted" in submitted(sources, 1, True)[1])
        # Red when minutes of the fleet go to an item that is refused anyway.
        expect("nor does one a gate refuses", submitted(sources, 0, says=1)[::2] == (EXIT_FAIL, []), submitted(sources, 0, says=1))
        # A key nobody kept the merge of, and one that is kept.
        for key in ("k", keys[0]):
            asked = previewed(root, sources, key, str(root / "nowhere"), 9.0)
            expect("a bx that does not start is no refusal", asked[0] == "" and "did not run" in asked[1], asked)
        declares = (REPO_ROOT / BX_TOML).read_text(encoding="utf-8")
        for name, stale_by in GENERATORS:
            action = read_decl_toml(bx_section(declares, f"actions.{name}"))["actions"][name]
            # Red when the table names an action the landing no longer runs, or one the integrator would run again.
            expect(f"{name} is a derive of the landing whose results are kept",
                   name in read_decl_toml(bx_section(declares, "land"))["land"]["derive"] and action["cache"] is True
                   and (not stale_by or (REPO_ROOT / stale_by).is_file()), action)
        at(gen)
        mains = fx.commit({"src/b": "main\n", "out/a.rs": "main\n"})
        # Red when two branches that each carry a generated file conflict in it.
        r = preflight(root, mains, stale, [], {})
        expect("a conflict in what the landing writes again is none", not r.refused() and r.main == [], r.lines())
        at(gen)
        unwritten = fx.commit({BX_TOML: regen.replace(f'["{REGEN}"]', "[]"), "out/a.rs": "main\n"})
        r = preflight(root, unwritten, stale, [], {})
        expect("CONTROL: it is one where no landing writes it", [c.path for c in r.main] == ["out/a.rs"], r.lines())

        real = (REPO_ROOT / HOOK).read_text(encoding="utf-8")
        gates_of = {g.name: g for g in hook_gates(real)}
        left_out = {gate for gate, text in hook_sections(real) if gate and HOOK_MARK.search(text)}
        # Red when a section of the hook is neither asked nor says why, or a mark is misspelt and says nothing.
        expect("each gate of this tree's hook is asked by itself, or is a setup, or says why it is not",
               len(gates_of) > 10 and not left_out & set(gates_of)
               and len(left_out) == real.count("\n# preflight: "), (sorted(gates_of), sorted(left_out)))
        for tip in gates_of.values():
            read = subprocess.run(["bash", "-n", "-c", tip.program], capture_output=True, text=True, check=False)
            # A name only another gate's section sets is unbound here, which ends the shell as a refusal does.
            code = "\n".join(ln for ln in tip.program.splitlines() if not ln.lstrip().startswith("#"))
            named = set(re.findall(r"\$\{?#?([a-z][a-z0-9_]*)", code))
            sets = set(re.findall(r"(?:^|[\s;(])([a-z][a-z0-9_]*)(?:\+?=|\(\) *\{)", code, re.MULTILINE)) | {
                name for words in re.findall(r"\b(?:read(?: -r)?|for|local) ([a-z_][a-z0-9_ ]*)", code) for name in words.split()}
            expect(f"gate {tip.name} of the hook reads as a program of its own, and names nothing another sets",
                   read.returncode == 0 and named <= sets, (read.stderr, sorted(named - sets)))
            calls = set(re.findall(r"\bwz_[a-z0-9_]+", code)) - sets
            gives = {name for path in re.findall(r"\bsource (scripts/lib/\S+[.]sh)", code)
                     for name in re.findall(r"^(wz_[a-z0-9_]+)\(\)", (REPO_ROOT / path).read_text(encoding="utf-8"), re.MULTILINE)}
            # Red when a gate runs what only another's section sources: it is then no program here, and unknown.
            expect(f"gate {tip.name} of the hook sources what it runs", calls <= gives, sorted(calls - gives))
        for tip in TIP_GATES:
            # Red when a gate is asked by a script this tree has not.
            expect(f"gate {tip.name} has its script", (REPO_ROOT / tip.script).is_file(), tip.script)

        # What is the item's own. The shape of 2026-12-11: a folder still on an item's commit, with
        # another lane's round to be written on it.
        r = preflight(root, main, i7, queue, {}, new_round=True)
        # Red when a round on a commit the queue already holds is taken for an item.
        expect("a commit an open item carries is refused, and the item named",
               r.refused() and r.left == [] and [c.seq for c in r.carriers] == [7]
               and any("item 7 (id7, b7) carries this commit" in ln for ln in r.lines()), r.lines())
        at(i7)
        told = fx.commit({f"{ROUNDS_PENDING}told.toml": "another lane's round\n"})
        r = preflight(root, main, told, queue, {})
        # Red when a round descriptor counts as a change of the item's own.
        expect("a round on an open item's commit is refused, and the item named",
               r.refused() and [(i.seq, p) for i, p in r.held] == [(7, ["c.txt"])]
               and any("item 7 (id7, b7) already changes c.txt so" in ln for ln in r.lines()), r.lines())
        at(main)
        again = fx.commit({"c.txt": edit(body, 5, "item 7"), "b.txt": edit(body, 18, "item 8")})
        r = preflight(root, main, again, queue, {})
        # Red when only the commit's own id is looked for in the queue, or one item's part is enough.
        expect("the same changes in another commit are refused, each item named for its part",
               r.refused() and r.carriers == []
               and [(i.seq, p) for i, p in r.held] == [(7, ["c.txt"]), (8, ["b.txt"])], r.lines())
        at(i7)
        more = fx.commit({"a.txt": edit(body, 15, "more"), f"{ROUNDS_PENDING}more.toml": "its round\n"})
        r = preflight(root, main, more, queue, {}, new_round=True)
        expect("CONTROL: a change of its own on an open item's commit passes",
               not r.refused() and r.left == ["a.txt"], r.lines())
        r = preflight(root, main, i7, [item(8, i8)], {}, new_round=True)
        expect("CONTROL: the commit of an item the queue returned passes",
               not r.refused() and r.left == ["c.txt"], r.lines())
        at(start)
        fx.commit({})
        same = fx.commit({"a.txt": edit(body, 2, "main")})
        r = preflight(root, main, same, [], {})
        expect("a change main already made in another commit is refused, and main named",
               r.refused() and any(f"{main} already holds every change of it" in ln for ln in r.lines()),
               r.lines())
        at(main)
        edits = f"{ROUNDS_PENDING}lane{inventory_edits.SUFFIX}"
        lane = fx.commit({edits: "a lane's\n"})
        r = preflight(root, main, lane, [], {}, new_round=True)
        # Red when a lane's edits are taken for a returned item's round, or for nothing of its own.
        expect("a lane's inventory edits are its own change, and no round",
               not r.refused() and r.left == [edits] and rounds_left(root, main, lane, []) == ([], ""), r.lines())
        # As the landing makes it where the merge itself holds what the filing left.
        applied = git(root, "commit-tree", f"{main}^{{tree}}", "-p", main, "-p", lane, "-m", "landed",
                      env=FIXTURE_COMMIT_ENV).decode("ascii").strip()
        at(main)
        stale = fx.commit({edits: "a lane's\n", "d.txt": "since\n"})
        # Red when edits main applied are filed again by the branch's next landing.
        expect("edits main applied are left out, and are nothing of its own",
               rounds_left(root, applied, stale, []) == ([edits], "")
               and preflight(root, applied, stale, [], {}).left == ["d.txt"], rounds_left(root, applied, stale, []))
        at(main)
        alone = fx.commit({f"{ROUNDS_PENDING}alone.toml": "a round\n"})
        expect("a round with no change beside it is refused", preflight(root, main, alone, [], {}).refused())
        expect("a round to be written on main's own commit is refused",
               preflight(root, main, main, [], {}, new_round=True).refused())
        # Red when --ledger-only lets nothing past, or lets past what is not the ledger alone.
        expect("CONTROL: with --ledger-only either lands",
               not preflight(root, main, alone, queue, {}, ledger_only=True).refused()
               and not preflight(root, main, main, queue, {}, new_round=True, ledger_only=True).refused())
        for name, commit in (("a change beside the round", more), ("a round on an open item's commit", told)):
            r = preflight(root, main, commit, queue, {}, ledger_only=True)
            expect(f"--ledger-only with {name} is refused, and the paths named",
                   r.refused() and "c.txt" in r.beside
                   and any(ln.startswith("  NOT THE LEDGER ALONE") and "c.txt" in ln for ln in r.lines()),
                   r.lines())

        # A path the queue's merge driver resolves is no conflict, as on the integrator. The driver
        # takes the item's side; without it the same path conflicts.
        driver = root / ".git" / "fx-take-theirs.sh"
        driver.write_text('cp "$3" "$2"\n', encoding="utf-8")
        land = {"fx-theirs": (("a.txt",), f"sh {driver.as_posix()} %O %A %B")}
        r = preflight(root, main, clash, [], land)
        expect("a path the declared merge driver resolves is no conflict", not r.refused(), r.lines())
        held = git(root, "count-objects").split()[0]
        r = preflight(root, main, mine, [*queue, item(10, i10)], land)
        expect("the trial merges leave no object in the clone",
               git(root, "count-objects").split()[0] == held, git(root, "count-objects"))

        # A new round beside a descriptor already in the tree (judged with --new-round).
        at(start)
        r1 = f"{ROUNDS_PENDING}r1.toml"
        first = fx.commit({r1: "round 1\n", "b.txt": edit(body, 4, "first")})
        stacked = fx.commit({"b.txt": edit(body, 5, "second")})
        expect("CONTROL: a tree with no descriptor carries nothing to refuse",
               uncarried_rounds(root, start, start, []) == [], uncarried_rounds(root, start, start, []))
        # Red when an open item's round in the branch is taken for a returned item's.
        expect("a descriptor an open item carries is no refusal",
               uncarried_rounds(root, start, stacked, [item(20, first)]) == [],
               uncarried_rounds(root, start, stacked, [item(20, first)]))
        expect("a descriptor no open item carries is named", uncarried_rounds(root, start, stacked, []) == [r1],
               uncarried_rounds(root, start, stacked, []))
        expect("an unread queue carries no descriptor", uncarried_rounds(root, start, stacked, None) == [r1],
               uncarried_rounds(root, start, stacked, None))
        changed = fx.commit({r1: "round 1, edited\n"})
        expect("a descriptor the branch changed is not the open item's",
               uncarried_rounds(root, start, changed, [item(20, first)]) == [r1],
               uncarried_rounds(root, start, changed, [item(20, first)]))
        expect("an item whose commit the clone lacks carries nothing",
               uncarried_rounds(root, start, stacked, [item(21, "0" * 40)]) == [r1],
               uncarried_rounds(root, start, stacked, [item(21, "0" * 40)]))
        # Main after the item that held it landed: the branch still has the descriptor, and the merge takes
        # main's word. Red when it is taken for a returned item's.
        at(first)
        filed = fx.commit({r1: None})
        expect("a descriptor of an item that landed is not asked about", uncarried_rounds(root, filed, stacked, []) == []
               and rounds_left(root, filed, stacked, []) == ([], ""), uncarried_rounds(root, filed, stacked, []))
        expect("a landing leaves out what no open item's path is, and nothing where one cannot be read",
               [rounds_left(root, start, at_, items)[0] for at_, items in (
                   (stacked, []), (stacked, [item(20, first)]), (changed, [item(20, first)]), (stacked, [item(21, "0" * 40)]))]
               == [[r1], [], [], []]
               and "item 21" in rounds_left(root, start, stacked, [item(21, "0" * 40)])[1])
        # Red when an open item that leaves a round out is taken to file it: the item after it would file it if the
        # first is returned, or be refused for it.
        r2 = f"{ROUNDS_PENDING}r2.toml"
        at(stacked)
        leaving = fx.commit({r2: 'leaves = ["r1.toml"]\n'})
        expect("a descriptor an open item leaves out is not that item's", rounds_left(root, start, stacked, [item(22, leaving)])
               == ([r1], "") and uncarried_rounds(root, start, stacked, [item(22, leaving)]) == [r1],
               rounds_left(root, start, stacked, [item(22, leaving)]))
        expect("one the item leaves out itself is not asked about", uncarried_rounds(root, start, leaving, []) == [r2],
               uncarried_rounds(root, start, leaving, []))
        held_round = Report(main, stacked, rounds=[r1])
        expect("a descriptor no open item carries refuses, and says how to land it",
               held_round.refused() and any("--commit <its commit>` and no round" in ln
                                            for ln in held_round.lines()),
               held_round.lines())

    land_script_arms(expect)

    doc = {"order": [4, 2], "items": [
        {"seq": 2, "id": "b", "commit": "c2", "branch": "x", "state": "open"},
        {"seq": 3, "id": "c", "commit": "c3", "state": "landed"},
        {"seq": 4, "id": "d", "commit": "c4", "branch": None, "state": "open"},
    ]}
    got = queue_ahead(doc)
    expect("the queue's open items are read in its order",
           got == [Queued(4, "d", "c4", ""), Queued(2, "b", "c2", "x")], got)
    # Red when an item sent and not numbered yet is left out: two that conflict are then both submitted.
    sent = {"id": "e", "commit": "c5", "machine": "m", "submitted": 1, "with": [], "after": [], "state": "received"}
    got = queue_ahead({**doc, "received": [sent, {**sent, "id": "f", "commit": "c6"}, {**sent, "id": "c", "commit": "c3"}]})
    expect("an item received and not numbered yet is after those that are, by its id, and one that has its number is read once",
           got == [Queued(4, "d", "c4", ""), Queued(2, "b", "c2", "x"), Queued(None, "e", "c5"), Queued(None, "f", "c6")]
           and got[2].name() == "item e (received, no number yet)", got)
    expect("the id of a number is the queue's, of an item that ended too, and none's where it has none",
           [id_of(doc, n) for n in ("4", "3", "9", "None")] == ["d", "c", None, None])
    for bad in ({**doc, "received": [{"id": "e"}]}, {**doc, "received": {}}, {"items": []}, {"order": [5], "items": []}):
        try:
            queue_ahead(bad)
            refused = False
        except ValueError:
            refused = True
        expect(f"a queue document that does not say its items is refused: {sorted(bad)}", refused)

    print(f"land preflight selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        # Its fixtures run whole scripts, which make their own temporaries.
        with temporaries_passing("wz-land-preflight-"):
            return selftest()
    if argv[:1] in (["--check"], ["--ahead"], ["--tip"]):
        rest, bx, new_round, ledger_only = argv[1:], find_bx(), False, False
        head, base = "HEAD", BASE
        making: Path | None = None
        later: Path | None = None
        left: list[str] = []
        checks = argv[0] == "--check"
        while rest:
            if rest[0] == "--bx" and len(rest) >= 2 and argv[0] != "--tip":
                bx, rest = rest[1], rest[2:]
            elif rest[0] == "--commit" and len(rest) >= 2:
                head, rest = rest[1], rest[2:]
            elif rest[0] == "--base" and len(rest) >= 2:
                base, rest = rest[1], rest[2:]
            elif checks and rest[0] == "--ledger-only":
                ledger_only, rest = True, rest[1:]
            elif checks and rest[0] == "--new-round":
                new_round, rest = True, rest[1:]
            elif checks and rest[0] == "--left" and len(rest) >= 2:
                left, rest = [*left, rest[1]], rest[2:]
            # Another name than it had: a folder's land.sh that looks for that one has a land_making.py beside it that
            # still asks bx's preview (`previewed`), so its items are derived in its call.
            elif checks and rest[0] == "--apart" and len(rest) >= 2:
                making, rest = Path(rest[1]), rest[2:]
            # A folder's land.sh of before it reads the key alone out of --apart's file.
            elif checks and rest[0] == "--later" and len(rest) >= 2:
                later, rest = Path(rest[1]), rest[2:]
            else:
                break
        if not rest and argv[0] == "--tip":
            return run_check(Path.cwd(), None, head=head, base=base, reader=find_bx("bx-fleet"),
                             clock=time.monotonic, alone=True,
                             starts=None if bx is None else functools.partial(making_started, Path.cwd(), bx))
        if not rest and not checks:
            return cmd_ahead(Path.cwd(), bx, head, base)
        if not rest:
            return run_check(Path.cwd(), bx, new_round, ledger_only, head, base, reader=find_bx("bx-fleet"),
                             clock=time.monotonic, left=tuple(left), making=making, later=later)
    if argv[:1] == ["--id-of"] and len(argv) in (2, 4) and argv[2:3] in ([], ["--bx"]):
        return cmd_id_of(Path.cwd(), argv[3] if len(argv) == 4 else find_bx(), argv[1])
    if argv[:1] == ["--declaration"] and len(argv) == 2:
        return check_declaration(Path.cwd(), argv[1], find_bx("bx-fleet"), os.environ.get("GIT_INDEX_FILE"))
    print("usage: land_preflight.py --declaration <rev>|: | --check [--bx <path>] [--commit <sha>] [--new-round] [--ledger-only] "
          "[--base <rev>] [--left <path>]... [--apart <file> | --later <file>] | --tip [--commit <sha>] [--base <rev>] | --ahead [--bx <path>] [--commit <sha>] [--base <rev>] | "
          "--id-of <number> [--bx <path>] | --selftest", file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
