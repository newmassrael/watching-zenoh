#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4654 (no register item) -- D(L, t): the digest a lane's verdict is keyed by (RFC 0001, stage M1).

## Interface (fixed: the receipt store and `scripts/verify-once.sh`, stages M2 and M3, call these
## names with these signatures; a change of meaning is a new SCHEMA word)

    lanes(root, rev, *, tables=None, decls_from=None, judged=True, only=None) -> list[dict]
        G(t) for the tree of `rev`: one dict per unit `bx --checks ci` runs, in the dispatch table's
        order: {"id": the unit's name ("C1nh", "Qzk:<part>"), "lane": the dispatch id, "part": the
        part or None, "class": "D" | "E" | "S", "tier": "presubmit" | "postsubmit" | "" (none
        declared), "opaque": bool, "unit": the planner's unit dict, whose "name" equals "id"}. `tables` overrides the planner's lane tables (a selftest's).
        With `decls_from` (see "Comparing two trees"), a unit neither tree declares is left out.
    digest(root, rev, lane_id, *, env_reader=None, decls_from=None) -> str
        D(L, t) as 64 lowercase hex digits. `lane_id` is a dispatch id or `<id>:<part>`.
    digests(root, rev, *, env_reader=None, tables=None) -> list[tuple[str, str]]
        each unit of G(rev) and its digest, in G's order: with `lanes`, what `wz-plan parity`
        compares with the Rust port's.
    keyed_lanes(root, rev, names=None, *, decls_from=None, env_reader=None, tables=None) -> list[dict]
        the units of `lanes` that `names` names (a unit by its id, every part of a lane by the
        lane's; every unit when None), each with its "digest"; a lane not named is not analysed.
    record(root, rev, lane_id, *, env_reader=None, decls_from=None) -> dict
        what the digest hashes, so an auditor recomputes it from the record alone with
        `digest_of(record)`: {"schema", "lane", "opaque", "spec", "env", "inputs"}.
    digest_of(record) -> str
    explain(root, base, head, lane_id, *, env_reader=None) -> str
        why the lane is or is not selected between two trees: equal digests, or the spec fields,
        env fields and input entries that differ.
    select(root, base, head, *, env_reader=None, tables=None) -> list[str]
        Sel (RFC 0001 5.1, the base form): the unit ids of G(head) whose digest at head differs
        from their digest at base, or that base does not have.
    plan_for_paths(root, rev, paths, source=None, *, env_reader=None, tables=None) -> (list[str], int)
        `select` from `rev` to `rev` with `paths` alone changed (to their content at `source`,
        or each with a line added), with no commit a ref names; and the number of units.
    plan_for_diff(root, rev, start, end, *, env_reader=None, tables=None) -> (list[str], int)
        the same with the change from `start` to `end` applied to `rev`'s tree.
    narrow(root, base, head, lane_id, *, env_reader=None) -> Narrowing
        the tests of a selected unit the change moves, as (package, test target, module path
        prefix) filters, where it changes only private test module files; None runs it whole.
    told(root, base, head, lane_id) -> bool | None
        whether the unit's digest at head differs from its digest at base (read with head's
        declaration), told from the two trees' analyses without either record; None where only
        the records can say. Equal digests are equal for every machine read at both.
    report() -> str
        one line of where this process's analyses came from (made, from the store, carried) and
        of the store files it wrote; every command but --selftest and --check prints it on stderr.
    program_digest(root, rev, path, argv, *, cwd="", env=(), env_reader=None) -> str | None
        the digest of what a run of the python program `path` of `rev`'s tree reads, run as
        `argv`, or of a gate run through `WZ_VERIFY` (`path` is the wrapper, and the word
        after it in `argv` the gate); None where this reader cannot say all it reads. `program_record` (same
        arguments) -> dict | None is what it hashes.
    build_record(root, rev, call, *, argv, runner, channel=None, env_reader=None) -> dict
        K(b, t), the key of one cargo build (see "The key of one build"): {"schema", "opaque",
        "spec", "env", "inputs"}; `build_digest` (same arguments) -> str is `digest_of` it.
    stored_output(key) -> str | int | None / store_output(key, argv, got) -> None
        what a program's run printed (or its exit status when it failed), kept by its
        `program_digest` in the clone's plan store (`plan_store.py`).
    parse_shell(text) -> ShellDefs
        a shell text's top-level function definitions and the code outside them, each without
        comments; ShellParseError where the text cannot be split (see "The dispatch script").
    DigestError       raised for a tree whose digest cannot be computed (no dispatch table, an
                      undeclared lane, a workflow that does not parse); never a silent default.
    GitError          (`git_tree`'s) raised for a revision git cannot read.

    python3 scripts/lib/lane_digest.py --lanes   [--rev R]                JSON lines of lanes()
    python3 scripts/lib/lane_digest.py --keyed [IDS] [--rev R] [--decls-from D]
                                       JSON lines of keyed_lanes(), IDS comma-separated: what a
                                       tool that holds less than an analysis asks in a process
                                       of its own (`postsubmit.LaneReader`)
    python3 scripts/lib/lane_digest.py --digest ID  [--rev R] [--decls-from D]
    python3 scripts/lib/lane_digest.py --digests    [--rev R]             `<id> <digest>` a unit a line
    python3 scripts/lib/lane_digest.py --record ID  [--rev R]             the record as JSON, with the
                                       directories the unit reads whole and what names each
    python3 scripts/lib/lane_digest.py --explain ID --base B [--head H]
                                       why the unit moves or not: its key's parts that differ,
                                       and of each input that moved what made it one (`_origin`)
    python3 scripts/lib/lane_digest.py --select --base B [--head H]       one unit id a line
    python3 scripts/lib/lane_digest.py --range A..B       what a change of job_reads.toml breaks (rc 1)
    python3 scripts/lib/lane_digest.py --plan-for-paths PATH... [--rev R] [--from F]
                                       the units a change to those paths alone moves, one a
                                       line, and how many of how many on stderr (`plan_for_paths`)
    python3 scripts/lib/lane_digest.py --plan-for-diff A..B [--rev R] [--explain ID]
                                       the same for the change from A to B applied to R
                                       (`plan_for_diff`); with --explain, why that unit
                                       moves there or not
    python3 scripts/lib/lane_digest.py --check      every declared lane of HEAD has a digest and
                                                    names what HEAD holds, no presubmit lane is opaque, and a line added to
                                                    one crate's tests moves some unit and not a
                                                    unit of `_GUARD_UNMOVED`, explaining one it
                                                    moves (`_guard_selection`); prints the plan's
                                                    seconds and where they went
    python3 scripts/lib/lane_digest.py --selftest

`--root` (default: the repository holding this file) names another checkout; R, B and H default
to HEAD and are anything `git rev-parse` reads.

## What the digest holds (RFC 0001 4.2 and 4.3)

    D(L, t) = SHA-256( len-prefixed "wz-lane-digest/3", spec, env, inputs ), each a canonical JSON
    document (sorted keys, no whitespace), each prefixed by its length in bytes.

* **spec** -- the question: the lane id, part and function; its `lanes.toml` entry; the planner's
  unit and the env and provisioning the hosted job gives it; the definitions the lane runs from
  `scripts/run-ci.sh` (`runci`, see "The dispatch script"); and the blob of every script those
  name, transitively (`scripts/...` paths, a sibling a script names, a python module it imports).
* **env** -- what the verdict depends on outside the tree: the toolchain pin's blob, the
  `[tools.*]` tables of `bx.toml` the lane asks (its unit's `tools` and each table whose
  `needed_by` names the lane or a script it runs), each as read and with the version its
  `version_file` holds, so a tool no lane asks moves no lane; the oracle pins
  (`scripts/zenoh-c-oracle.pin`, the `UPSTREAM_VERSION` line of
  `scripts/lib/upstream_feature_census.py`); and what `env_reader` reads from the machine:
  `rustc -vV` and `cargo -V` of the pinned channel, `cc --version`, `python3 --version`. No
  lane's key holds the identity of the machine that reads it, which plans the lane and does not
  run it; an E lane's machine is the one its receipt names (`host`), and the hosted key holds the
  runner image (`lane_verdicts.py`).
* **inputs** -- M(L, t): (path, mode, blob) of every tracked file in inputs(L, t), (path, commit)
  of every submodule gitlink in it, and the lock entries of the packages it builds.
  inputs(L, t) is the union of: the cargo closure (`lane_graph.py`) of every package the lane's
  cargo calls name (`-p`, `--manifest-path`, `--workspace` after a `cd` to a workspace, or the
  words of a script's argv list that say what it builds, `_cargo_argv`), narrowed to what the
  call's features build (`--features`, `-F`, `--no-default-features`; `lane_graph.feature_closure`;
  an argv list, `--all-features` or a computed value asks every feature), of every member of every
  workspace and every submodule for an argv list whose words leave that open (`_every_package`),
  and of its declared `packages` and `legs`; every tracked file
  and directory its executed lines name (of a python text, a path whose value can reach a read:
  one only compared, matched or printed names nothing, and one handed to another module of the
  tree is read where that module reads it, `_Reads`); its declared `decl` globs; what the port of each gate
  its executed lines run through `scripts/wz-verify.sh` declares a run of the gate reads
  (`gate_reads`); and, when it reads the package graph without building (`cargo metadata`,
  `cargo tree`, or a gate that declares it), `lane_graph.manifest_inputs`, a path of it that
  only decides which targets cargo discovers listed with `PRESENT` in place of its blob, as the
  graph reads whether it is there and not what it holds.
  Of a package the lane builds only as a dependency (none of its cargo calls, declared `packages`
  or `legs` names it), the build compiles no test: the files below its `tests`, `benches` and
  `examples` and the sources of its test-only modules are no input, and each other source is
  listed with `lane_graph.TEST_FREE` and the hash of its text without its test-only items in
  place of its blob (`lane_graph.test_free`). So a change to a package's test code moves the
  lanes that build its tests and no other. A file a kept file may name (a string literal, which
  is how `#[path]`, `include_str!` and `CARGO_MANIFEST_DIR` reach one, or a `mod`) and a file
  the lane names itself are read whole.
  What the closure names outside its packages is an input too, read whole
  (`lane_graph.named_reach`): every tracked file below a place a kept source's literal or a
  dependency manifest's string may name, followed until nothing new is named. This is how the
  generated sources an `include!` names under `out/`, and a build script a manifest names outside
  its package, are in the key of every lane whose builds read them.
  The table of the tools' memory budgets (`TOOL_TABLE`) is read by every python tool for its own
  rows: a unit whose scripts name it nowhere but in the module that holds a tool to them, and whose
  build reads no source that names it, lists it with the rows of the tools it runs and imports
  (`_table_view`), so another tool's row moves it nowhere.

The time, the machine's identity, the commit id and the branch are not in the key.

## The key of one build

A verdict of one cargo build alone (a preflight shape, `preflight_shapes.py`) is keyed as a lane is
and by less: K(b, t) (`build_record`, schema `BUILD_SCHEMA`) holds, as spec, the command as it runs
and the blob of the program of the tree that runs it; as env, the toolchain pin and what the
machine reports of the toolchain the command names (the pin's, or a `+channel` it gives); and as
inputs, the listing a lane's analysis makes of that call alone: the closure of what it builds with
the features it asks, a dependency's sources without their test-only items, and what that closure
names outside its packages (`lane_graph.named_reach`: the generated sources an `include!` names, a
build script a manifest names), read whole. A call this reader cannot resolve is keyed by the whole
tree. The machine's identity, the commit and the branch are not in it.

## The dispatch script

`scripts/run-ci.sh` holds every lane, so a lane's key holds the part of it the lane runs, as a build
key holds a target's own rule and not the whole build file: the code outside the functions (the
script's global setup, so a change there moves every lane), the lane's function, and every function
those name, transitively; each without its comments, the code without the other lanes' dispatch
lines (`spec.runci`: `unit` "definitions", the digest of `top` and of each of `defs`). A text
names a function when it spells the function's name anywhere (`spelled`), an argument too, so a
helper an edit moves moves exactly the lanes whose texts reach it, and a name handed to the
function that runs it is read as the call it becomes.
`parse_shell` reads the script as bash tokenizes it (quotes, `$(...)`, `${...}`, heredoc bodies and
comments are units), so no brace in a string or a heredoc ends a function.

## A sourced library

A script a shell text sources (`source x.sh`, `. x.sh`) runs in the shell that sources it: its top
runs there and its functions join that shell's function table (`_Space`), the dispatch script's for
a text of it, and a program's own for a script run as one. So a library is read as the dispatch
script is: a lane's key holds its top and the functions the texts of that shell name, transitively,
and the library is listed with "defs:" and the digest of those (`_key_libraries`), not its blob. A
library function no lane reaches moves no lane, and its cargo calls are none of a lane's builds.
A text that may call a function by a name it does not spell (`computed_calls`), and in a program a
command whose first word is an expansion, which runs what its caller hands it, reach every function
of the table. A library this reader cannot split, or one a text also runs as a program, is read
whole.

A definition's cargo call that a positional parameter decides (`-p "$1"`) is read as each call of the
function runs it, once every text of its shell is read: the words each call gives
(`given_sites`) put in place of the parameters they bind, and of the words it forwards (`"$@"`), in
the code of the function that holds the call (`units`, `given_texts`). A mention of the function
outside a string is read as a call with the words after it, a name handed to a command that runs it
too; a call that forwards its own function's words is read as each call of that function, and one
that reaches a wrapper of cargo itself (`cargo() { command cargo "$@"; }`) is the cargo call each of
its callers makes, read where it stands. A word that is not one literal word, words that forward
what no call of a function gives, or a function that moves its parameters (`shift`, `set --`,
`getopts`) leaves the call unresolved, as it was. A cargo call whose subcommand a word computes is
unresolved, never left out; a computed toolchain word (`cargo "+${chan}" fmt`) is skipped to the
subcommand.

A call in a package its script generates names nothing of the tree where the reader could see it, so
the script says it beside the call: `# lane-digest: builds PACKAGE... in NAME -- why` reads a call
under the variable NAME as the build of those packages with every feature (`generated_builds`). One
that builds an upstream checkout is declared to build nothing of the tree (`outside_names`). A
declaration that does not hold is a DigestError.

A script the reader cannot split is no key of any lane: bash cannot run it either, so every lane of
that tree fails before it judges anything, and reading it whole would only make every lane opaque
and so selected without saying why. Reading the tree is a DigestError naming where it does not
parse: `--check` fails at HEAD, and a base that does not parse leaves the lanes selected
(`explain`, `select`).

The script is an input whole (`unit` "file", `why` saying why, and `--explain` printing it) when
the lane's function is not one it found, when a text the lane runs
may call a function by a name it does not spell (`computed_calls`: `eval`, a listing of the
functions, a word that glues an expansion onto the start of a function's name), or when the lane
reads it as data: a script the lane runs opens it, a text the lane runs names it (another lane run
whole, the script read by a command), or a directory or a glob the lane reads holds it.

What a python script reads is read from its code. When a shell line runs it with options it spells,
and the script parses its command line once with argparse, the body of an `if args.<flag>:` whose
`store_true` option no such line passes is left out (`call_modes`, `py_options`, `_py_reached`),
each place a line runs it read as a run of its own (`python_runs_refs`):
every lane's `run_layer` runs `lane_decline_read.py --read`, and only Layer C0 runs its `--audit`,
which reads the whole dispatch script. A subcommand whose parser takes no option a branch is decided
by closes the line: no word after it, computed or not, changes the mode (`PyOptions.commands`). A
call site that may pass more than its words show (a variable where an option could stand, the script
named outside a command), a script spawned by another, or one that could set an option some other
way is read in every mode. A script run, as a module
imported (below), reads an inert value's strings only where code it reaches reads the value's name,
unless that code can name it by a computed name.

A module a python script imports is not run: what it reads is what importing it runs and what its
importers call (`_lib_reached`): its top-level statements but its `__main__` guard's body and the
inert values no reached code names (a table of literals, a path `ROOT / "crates"`:
`_inert_bindings`), the functions a standard wrapper decorates that no reached code names
(`_WRAPPERS`), and the definitions and values its importers use (`mod.name`, `from mod import
name`) and those name, transitively. A name a function, a lambda or a comprehension binds itself (an
argument, a loop's variable, an assignment) is that scope's and names no definition of the module
(`_own_names`): in both, a variable spelled as a function reaches nothing of it.
So a config reader whose selftest imports a builder lends a lane that calls the reader none of the
builder's cargo calls. A module whose use is not read (the module passed as a value, `import *`,
`import_module`) or that can reach a definition by a name no code spells (`globals()`,
`sys.modules`, `eval`, a module `__getattr__`, running itself) is read whole; a string or a
comment that spells one is no code, so it does not (`_code_of`).

A unit that asks for a test fixture is keyed by what makes that fixture, as
`scripts/lib/fixtures.toml` says it: its inputs, the submodules it is built from and what it
requires (`_read_fixture`). It asks in its shell texts, by the name `fixtures.py ensure` is given
there, through a function that hands the name on or with a part of it computed (every fixture of that
start), or in the tests it runs, through a door of `wz-codegen-build`: which test asks for which is
not read, so every declared name a source of the build spells counts. The recipe of a fixture built
from this tree's own programs is read as its script runs with those words, the arms of a `case` they
do not take left out (`run_with`); one only a test asks for is keyed by the packages its words name.

Every unit runs through the planner (`scripts/lib/runci_plan.py --layer <id>`), and what it reads
there, the hosted workflows and the dispatch script, a lane holds as its spec's `unit` and
`hosted` and its `runci`. The planner's code is read in the mode the unit's argv runs it, and the
modules it imports as their importers reach them, each for its code alone ("code" in `names_in`):
an edit of a workflow that leaves a lane's hosted env as it was, or of a definition only another
mode of the planner reaches, moves no lane. A lane that reads a workflow itself names it.

A python text read in runs or for names that reach part of it, the planner and the modules it
imports among them, is keyed by that part (`_reached_code`) in place of its blob: an edit of a
definition none of them reaches, a docstring, or an import of a name nothing reached reads keeps
every lane's key, while an edit of a reached line or of a reached definition's signature moves it.
A module that postpones its annotations evaluates none, so a name only an annotation spells
reaches nothing (`_lib_reached`).

A name that follows a backslash inside a string is a pattern's and not a path (`_escaped`):
`grep -E '^\\.github/workflows/'` reads no workflow, and every lane's code outside the functions
holds that pattern. Nor is a name an `echo` or a `printf` only prints (`_said`): a message that
names a script runs it no more than it reads it, while a command that takes the name as an
argument (`cat`, `grep`, `bash`) still reads or runs it. Nor is a pattern the shell matches a
string against (`_matched`): the operand of `${entry##*/}`, the right side of a `[[ ]]`
comparison and a `case` pattern open no file, and `*/` read as a glob would name the whole tree.

A word of a shell text that starts with a variable is not read from the directory of the text's file
(`_shell_paths`): under a variable the text binds to that directory, or to one a literal path
climbs to from it (`SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"`, `_located`),
it is that directory's path, so `$SCRIPT_DIR/lib/x.py` runs scripts/lib/x.py and
`cd "$SCRIPT_DIR/.."` reads no directory; under any other variable it is one of its tails.

## Comparing two trees

The declaration is metadata about the lanes, as a build file is about its targets, and a
comparison evaluates both trees under declarations it can name. `explain` and `select` read
the base with `decls_from=head`: a lane the base's `lanes.toml` declares is read with the
base's entry, and a lane it has no entry for (every lane, when the base has no `lanes.toml`) is
read with the head's. So a lane whose entry differs between the trees moves, since the entry is
in its spec, and a lane the base did not declare moves only when its inputs differ. A single
tree read without `decls_from` still refuses an undeclared lane: a tree's own digest is never
taken from another tree's declaration unless a comparison asks for it.

## Opaque lanes (RFC 0001 5.4)

A lane is opaque when its inputs cannot be read off its commands: a cargo call of its shell text
whose package set is computed (`-p "$pkg"`) or depends on a directory the reader cannot see, or a
lane that runs another lane (`run-ci.sh --layer`); unless its entry declares the `packages` or
`legs` it builds. A script that spawns cargo from an argv list is not: what any cargo call can
build is bounded by the tree, every package of its workspaces and every submodule, and an argv list
whose words do not say what it builds is read as building all of that (`_every_package`), or every
package of the workspaces its script declares: `# lane-digest: builds in WORKSPACE... -- why`
(`cargo_workspaces`), a DigestError where that does not hold. A `-p "$x"` whose `x` is the variable of a `for`
over literal words names those words, and so does one whose `x` the text binds only to literal
words (`x=wz-a`), and so does a `-p "$1"` of a function each call of which gives that parameter a
literal word (see "A sourced library"); a word of a script's argv list that is a name its module binds once to a
string (`PACKAGE = "wz-a"`) is that string. A cargo call that reads the package graph and
builds nothing (`cargo metadata`, `cargo tree`, `cargo vendor`, from the shell or from a
script's argv list) is not opaque: it
reads what `lane_graph.manifest_inputs` lists, the manifests and locks of the tree and what
decides the targets cargo discovers. Nor is a `cargo fmt` in a workspace the reader cannot
tell (`cd "$dir" && cargo fmt`): it formats and builds nothing, so it reads the Rust sources, the
manifests, rustfmt's configurations and the toolchain pins of the tree and its submodules
(`lane_graph.format_inputs`), and a document or a script moves none of it. A `cargo` among the
words a `for` lists is no call. An opaque lane's inputs are the WHOLE tree, so its digest is still
sound (an equal digest is an equal tree) and moves on every change: it is always selected. The record
names why (`"opaque": [reasons]`); RFC 0001 counts each as a debt of its entry.

## Soundness, and what holds it

A digest is sound when inputs(L, t) holds every tracked file L reads (RFC 0001 4.4). The derivation
above over-approximates where it can (the lock's resolve over every feature, a directory named
means all of it) but a file a lane reaches through a computed path is found only by running it:
`lane_input_closure.py` is that traced audit, and the sampled re-check and the hosted audit of
stages M5 and M6 are the other two. Until a lane has been audited its digest is as sound as its
declaration; the record carries the declaration so that an auditor sees which.
"""

from __future__ import annotations

import argparse
import ast
import bisect
import collections
import concurrent.futures
import contextlib
import copy
import fnmatch
import functools
import hashlib
import io
import json
import gc
import multiprocessing
import os
import posixpath
import re
import signal
import subprocess
import sys
import tempfile
import time
import tokenize
import weakref
from pathlib import Path
from typing import Any, Callable, Iterable, Iterator, NamedTuple, Sequence

#: This file, resolved once at import: `lanes` plans inside a checkout (`_chdir`), where a
#: `__file__` given relative names another file.
_SELF = Path(__file__).resolve()
sys.path.insert(0, str(Path(__file__).resolve().parent))
import lane_decl  # noqa: E402
import lane_graph  # noqa: E402
import runci_plan  # noqa: E402
import plan_store  # noqa: E402
import doc_part_sources  # noqa: E402
import formal_units  # noqa: E402
import row_table  # noqa: E402
import jobs as wz_jobs  # noqa: E402  (the one count of every pool's workers)
import tool_memory  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402
from wz_config import bx_tools  # noqa: E402
import git_tree  # noqa: E402
from git_tree import (Fixture, GitError, GitTree, MemoryTree, git, glob_regex, in_scratch, repo_env,  # noqa: E402
                      scratch_objects)

SCHEMA = "wz-lane-digest/3"
#: The form of a stored analysis (`_store`): one that holds what its making asked the tree's guard
#: (`git_tree.ASKED`, in `Analysis.probes`), so a reading that takes it asks the guard alike. A
#: record of another form does not say what it read and is made again (`COUNTS["unasked"]`).
ANALYSIS_FORMAT = "wz-lane-analysis/2"
#: The schema word of a build's key (`build_record`), apart from a lane's.
BUILD_SCHEMA = "wz-build-digest/1"
RUNCI = "scripts/run-ci.sh"
PLANNER = "scripts/lib/runci_plan.py"
#: The one way a lane, a hook or a script runs a gate of tools/wz-verify, and the directory of the
#: gates' ports, each of which may declare what a run of its gate reads (`gate_reads`).
WZ_VERIFY = "scripts/wz-verify.sh"
GATE_PORTS = "tools/wz-verify/wz-verify/src/gates"
WORKFLOWS = tuple(str(p) for p in runci_plan.HOSTED_WORKFLOWS)
TOOLCHAIN = "rust-toolchain.toml"
BX_TOML = "bx.toml"
ORACLE_PIN = "scripts/zenoh-c-oracle.pin"
UPSTREAM = "scripts/lib/upstream_feature_census.py"
#: What a machine reports about itself, given the pinned channel (None when the tree pins none).
EnvReader = Callable[[str | None], dict[str, str]]


class DigestError(RuntimeError):
    """The tree's digest for the lane cannot be computed; the message says what is missing."""


class NoJob(DigestError):
    """The tree has no job of the name asked for."""


# -- canonical bytes -----------------------------------------------------------------------------


def _canon(value: object) -> bytes:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def digest_of(rec: dict) -> str:
    """D(L, t) of a record: SHA-256 over the schema word and the three documents, each preceded by
    its length, so no two different records share a byte string."""
    h = hashlib.sha256()
    inputs = rec["inputs"]
    # A whole tree's inputs are encoded once (`_whole_tree`), and a listing's rows once per tree
    # (`_listing`); the same object is the same bytes.
    whole = next((canon for kept, canon in _WHOLE.values() if kept is inputs), None)
    if whole is None:
        whole = _listing_bytes(inputs)
    for part in (rec["schema"].encode("utf-8"), _canon(rec["spec"]), _canon(rec["env"]),
                 whole if whole is not None else _canon(inputs)):
        h.update(str(len(part)).encode("ascii") + b":")
        h.update(part)
    return h.hexdigest()


def _sha(text: str | bytes) -> str:
    return hashlib.sha256(text.encode("utf-8") if isinstance(text, str) else text).hexdigest()


# -- the dispatch script ---------------------------------------------------------------------------

_WORD = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
#: A whole word in the shape a function's name takes (`_HEADER`).
_FUNCTION_WORD = re.compile(r"(?<![\w:.-])[A-Za-z_][\w:.-]*")
#: What lists the functions or runs a computed command: `eval`, `compgen`, and `declare` or
#: `typeset` with `-f` or `-F` and no name after it.
_COMPUTED_CALL = re.compile(
    r"(?<![\w./-])(?:eval|compgen)(?![\w./-])"
    r"|(?<![\w./-])(?:declare|typeset)[ \t]+-[A-Za-z]*[fF][A-Za-z]*(?=[ \t]*(?:$|[;&|)<>]))",
    re.M)
#: The name characters a word holds right before an expansion (a quote between them is no break).
_GLUED = re.compile(r"(?<![\w:.-])([A-Za-z_][\w:.-]*)[\"']?(?=\$[{(A-Za-z_0-9@*#?!$-])")
#: A function definition at the start of a command: `name() {`, `function name {`, `function name() {`.
_HEADER = re.compile(r"function[ \t]+([A-Za-z_][\w:.-]*)(?:[ \t]*\([ \t]*\))?|([A-Za-z_][\w:.-]*)[ \t]*\([ \t]*\)")
#: A word that assigns (`x=`, `x+=`, `x[i]=`); one that ends at the `=` and meets a `(` starts an array.
_ASSIGNMENT = re.compile(r"[A-Za-z_]\w*(?:\[[^\]]*\])?\+?=")
#: Where a command starts on a line: its start, an operator or a reserved word that leads one.
_COMMAND_LEAD = r"(?:^|[;&|({!]|\b(?:then|do|else|elif|if|while|until)\b)[ \t]*"
#: A command that sources a file into the shell that runs it (`source x`, `. x`), to its end.
_SOURCES = re.compile(_COMMAND_LEAD + r"(?:source|\.)[ \t]+[^\n;&|)]+", re.M)
#: A command whose first word is an expansion: it runs what its caller hands it, a function too.
_EXPANDED_COMMAND = re.compile(_COMMAND_LEAD + r"\"?\$", re.M)
#: Whether a text reads a function's parameters: `$1`, `${1}`, `$@`, `$*`.
_PARAMETERS = re.compile(r"\$(?:[1-9@*]|\{[1-9@*]\})")
#: A positional parameter a function is given, `$1` or `${1}`.
_POSITIONAL = re.compile(r"\$(?:([1-9])|\{([1-9])\})")
#: What gives a function's positional parameters other values than its call's words.
_REPOSITIONS = re.compile(r"(?<![\w-])(?:shift|getopts)(?![\w-])|(?<![\w-])set[ \t]+--")
#: A word a call gives that is one literal word.
_LITERAL = re.compile(r"[A-Za-z0-9_.,+-]+")
#: The reserved word each closing word closes.
_CLOSES = {"fi": "if", "done": "do", "esac": "case"}
#: Reserved words after which a command starts.
_LEADS = frozenset({"then", "else", "elif", "while", "until", "!", "time"})


class ShellParseError(ValueError):
    """A shell text the reader cannot split into its definitions; the message says where."""


class ShellDefs(NamedTuple):
    """A shell text as `parse_shell` splits it (see "The dispatch script")."""

    #: each top-level function's definition, from its name to its closing brace, without comments
    funcs: dict[str, str]
    #: the code outside those functions, without comments and without the dispatch lines
    top: str


class _OpenCase:
    """A `case` whose `esac` the reader has not come to."""

    def __init__(self, start: int, nested: bool) -> None:
        self.start = start
        self.nested = nested
        #: its words before its first pattern: the subject and `in`
        self.words: list[str] = []
        self.arms: list[tuple[str, str]] = []
        #: where the pattern or the body being read starts
        self.at = 0
        #: the patterns of the arm whose body is being read; None while a pattern is
        self.pattern: str | None = None
        #: whether each arm ends where it is written to, so what a word runs is one arm's body
        self.plain = True


class _ShellReader:
    """Bash's tokenizing, as far as finding where each top-level function starts and ends needs:
    quotes, expansions, heredoc bodies and comments are skipped whole, and `{ }`, `if fi`,
    `case esac` and `do done` count only where they are reserved words, at the start of a command.
    What it cannot place raises ShellParseError; it never guesses a boundary."""

    def __init__(self, text: str) -> None:
        self.t = text
        self.n = len(text)
        #: (start, end) of every comment, the newline that ends it excluded
        self.comments: list[tuple[int, int]] = []
        #: (name, start, the index after its closing brace) of each top-level function
        self.defs: list[tuple[str, int, int]] = []
        #: the same of every function, one defined in another's body or in a compound command too
        self.inner: list[tuple[str, int, int]] = []
        #: (start, the index after its `esac`, its subject, each arm as its patterns and its body)
        #: of every `case` outside a substitution whose arms each end in `;;` or at its `esac`
        self.cases: list[tuple[int, int, str, list[tuple[str, str]]]] = []
        #: the arms read so far of each `case` that is open, innermost last (`_OpenCase`)
        self.arms: list[_OpenCase] = []

    def fail(self, at: int, what: str) -> ShellParseError:
        return ShellParseError(f"line {self.t.count(chr(10), 0, at) + 1}: {what}")

    def comment(self, i: int) -> int:
        j = self.t.find("\n", i)
        end = self.n if j < 0 else j
        self.comments.append((i, end))
        return end

    def squote(self, i: int) -> int:
        j = self.t.find("'", i + 1)
        if j < 0:
            raise self.fail(i, "a ' is not closed")
        return j + 1

    def escaped(self, i: int, close: str, what: str) -> int:
        """The index after the `close` that ends the span opened at i, a backslash escaping."""
        start = i
        i += 1
        while i < self.n:
            c = self.t[i]
            if c == "\\":
                i += 2
            elif c == close:
                return i + 1
            else:
                i += 1
        raise self.fail(start, f"{what} is not closed")

    def dquote(self, i: int) -> int:
        t, start = self.t, i
        i += 1
        while i < self.n:
            c = t[i]
            if c == "\\":
                i += 2
            elif c == '"':
                return i + 1
            elif c == "$":
                i = self.dollar(i)
            elif c == "`":
                i = self.escaped(i, "`", "a backtick")
            else:
                i += 1
        raise self.fail(start, 'a " is not closed')

    def dollar(self, i: int) -> int:
        """The index after the expansion the `$` at i starts (i + 1 for a plain `$`)."""
        t = self.t
        # The shell's process id, so a quote or a brace after it opens no expansion.
        if t.startswith("$$", i):
            return i + 2
        if t.startswith("$((", i):
            return self.matched(i + 3, 2, "a $((")
        if t.startswith("$(", i):
            return self.run(i + 2, nested=True)
        if t.startswith("${", i):
            return self.matched(i + 2, 1, "a ${", "{", "}")
        if t.startswith("$'", i):
            return self.escaped(i + 1, "'", "a $' string")
        if t.startswith('$"', i):
            return self.dquote(i + 1)
        return i + 1

    def matched(self, i: int, depth: int, what: str, opening: str = "(", closing: str = ")",
                comments: bool = False) -> int:
        """The index after the `closing` that brings `depth` to zero; quotes and expansions are
        skipped whole, and with `comments` a `#` after a blank starts one (an array's)."""
        t, start = self.t, i
        while i < self.n:
            c = t[i]
            if c == "\\":
                i += 2
            elif c == "'":
                i = self.squote(i)
            elif c == '"':
                i = self.dquote(i)
            elif c == "`":
                i = self.escaped(i, "`", "a backtick")
            elif c == "$":
                i = self.dollar(i)
            elif comments and c == "#" and t[i - 1] in " \t\n(":
                i = self.comment(i)
            elif c == opening:
                depth += 1
                i += 1
            elif c == closing:
                depth -= 1
                i += 1
                if depth == 0:
                    return i
            else:
                i += 1
        raise self.fail(start, f"{what} is not closed")

    def word_end(self, i: int) -> int:
        """The index after the word at i: up to a blank or an operator outside quotes."""
        t, start = self.t, i
        while i < self.n:
            c = t[i]
            if c in " \t\r\n;&|<>)":
                break
            if c == "(":
                if i > start and t[i - 1] in "@!+*?":
                    i = self.matched(i + 1, 1, "a pattern group")
                    continue
                break
            if c == "\\":
                i += 2
            elif c == "'":
                i = self.squote(i)
            elif c == '"':
                i = self.dquote(i)
            elif c == "`":
                i = self.escaped(i, "`", "a backtick")
            elif c == "$":
                i = self.dollar(i)
            else:
                i += 1
        return i

    def bodies(self, i: int, pending: list[tuple[str, bool]]) -> int:
        """The index after the heredoc bodies that start at i, one per pending delimiter."""
        t = self.t
        for delim, strip in pending:
            while True:
                if i >= self.n:
                    raise self.fail(self.n, f"the heredoc ending in {delim} has no end")
                j = t.find("\n", i)
                line = t[i:] if j < 0 else t[i:j]
                i = self.n if j < 0 else j + 1
                if (line.lstrip("\t") if strip else line) == delim:
                    break
        return i

    def word(self, i: int, command: bool, stack: list[tuple[str, str | None, int]],
             nested: bool) -> tuple[int, bool]:
        """Read the word at i: (the index after it, whether a command starts after it)."""
        t = self.t
        if command:
            m = _HEADER.match(t, i)
            if m:
                name = m.group(1) or m.group(2)
                j = m.end()
                while j < self.n and t[j] in " \t\r\n":
                    j += 1
                if t.startswith("{", j) and (j + 1 >= self.n or t[j + 1] in " \t\r\n"):
                    stack.append(("{", name, i))
                    return j + 1, True
                raise self.fail(i, f"the body of function {name} is not a {{ }} group")
        start = i
        i = self.word_end(i)
        if i == start:
            raise self.fail(i, f"no word at {t[i:i + 10]!r}")
        w = t[start:i]
        if command:
            if w == "{":
                stack.append(("{", None, start))
                return i, True
            if w == "}":
                if not stack or stack[-1][0] != "{":
                    raise self.fail(start, "a } closes no {")
                _, name, first = stack.pop()
                if name is not None and not nested:
                    self.inner.append((name, first, i))
                if name is not None and not stack and not nested:
                    self.defs.append((name, first, i))
                return i, False
            if w in ("if", "do", "case"):
                stack.append((w, None, start))
                if w == "case":
                    self.arms.append(_OpenCase(start, nested))
                return i, w != "case"
            if w in _CLOSES:
                if not stack or stack[-1][0] != _CLOSES[w]:
                    raise self.fail(start, f"{w} closes no {_CLOSES[w]}")
                stack.pop()
                if w == "esac":
                    case = self.arms.pop()
                    if case.pattern is not None:
                        case.arms.append((case.pattern, t[case.at:start]))
                    if case.plain and not case.nested and len(case.words) == 2:
                        self.cases.append((case.start, i, case.words[0], case.arms))
                return i, False
            if w in _LEADS:
                return i, True
            if _ASSIGNMENT.match(w):
                if w.endswith("=") and t.startswith("(", i):
                    i = self.matched(i + 1, 1, "an array", comments=True)
                return i, True
        elif _ASSIGNMENT.fullmatch(w) and t.startswith("(", i):
            return self.matched(i + 1, 1, "an array", comments=True), False
        elif stack and stack[-1][0] == "case" and len(self.arms[-1].words) < 2:
            self.arms[-1].words.append(w)
            self.arms[-1].at = i
        return i, False

    def run(self, i: int, nested: bool) -> int:
        """Read commands from i. Nested (the body of a `$(` or `<(`), return the index after the
        `)` that closes it; else read to the end, recording the top-level functions."""
        t, n = self.t, self.n
        stack: list[tuple[str, str | None, int]] = []
        command = True
        pending: list[tuple[str, bool]] = []
        while i < n:
            c = t[i]
            if c == "\n":
                i += 1
                if pending:
                    i = self.bodies(i, pending)
                    pending = []
                command = True
            elif c in " \t\r":
                i += 1
            elif c == "\\" and t.startswith("\n", i + 1):
                i += 2
            elif c == "#":
                i = self.comment(i)
            elif c == "&" and t.startswith(">", i + 1):
                i += 2
                while i < n and t[i] == ">":
                    i += 1
            elif c in ";&|":
                case = self.arms[-1] if stack and stack[-1][0] == "case" else None
                if case is not None and case.pattern is not None and t[i:i + 2] in (";;", ";&"):
                    case.arms.append((case.pattern, t[case.at:i]))
                    ends = re.compile(r";;&|;;|;&").match(t, i).group(0)
                    case.plain = case.plain and ends == ";;"
                    case.pattern = None
                    i += len(ends)
                    case.at = i
                else:
                    i += 1
                command = True
            elif c in "<>":
                if t.startswith("<<<", i):
                    i += 3
                elif t.startswith("<<", i):
                    i += 2
                    strip = t.startswith("-", i)
                    if strip:
                        i += 1
                    while i < n and t[i] in " \t":
                        i += 1
                    j = self.word_end(i)
                    if j == i:
                        raise self.fail(i, "a heredoc names no delimiter")
                    pending.append((re.sub(r"[\"'\\]", "", t[i:j]), strip))
                    i = j
                elif t.startswith("(", i + 1):
                    i = self.run(i + 2, nested=True)
                    command = False
                else:
                    i += 1
                    while i < n and t[i] in "<>&|-":
                        i += 1
            elif c == "(":
                if command and t.startswith("(", i + 1):
                    i = self.matched(i + 2, 2, "a ((")
                    command = False
                else:
                    stack.append(("(", None, i))
                    i += 1
                    command = True
            elif c == ")":
                top = stack[-1][0] if stack else None
                if top == "(":
                    stack.pop()
                elif top != "case":
                    if nested and top is None:
                        return i + 1
                    raise self.fail(i, "a ) closes nothing")
                i += 1
                case = self.arms[-1] if stack and stack[-1][0] == "case" else None
                if case is not None and case.pattern is None:
                    # The `)` after an arm's patterns, or the one that closes them in parentheses.
                    case.pattern, case.at = t[case.at:i - 1], i
                command = True
            else:
                i, command = self.word(i, command, stack, nested)
        if nested:
            raise self.fail(n, "a $( or <( is not closed")
        if pending:
            raise self.fail(n, "a heredoc at the end has no body")
        if stack:
            raise self.fail(stack[-1][2], f"a {stack[-1][0]} is not closed")
        return i


def parse_shell(text: str) -> ShellDefs:
    """Split a shell text into its top-level functions and the code outside them (see "The dispatch
    script"). A redefinition keeps both texts under the name. Raises ShellParseError."""
    reader = _ShellReader(text)
    reader.run(0, nested=False)
    # A comment that is its whole line goes with its line; one after code, with the blanks before it.
    comments: list[tuple[int, int]] = []
    for a, b in sorted(reader.comments):
        line = text.rfind("\n", 0, a) + 1
        if not text[line:a].strip(" \t"):
            comments.append((line, min(b + 1, len(text))))
        else:
            while text[a - 1] in " \t":
                a -= 1
            comments.append((a, b))
    starts = [a for a, _ in comments]

    def code(lo: int, hi: int) -> str:
        out: list[str] = []
        at = lo
        k = bisect.bisect_left(starts, lo)
        while k < len(comments) and comments[k][0] < hi:
            a, b = comments[k]
            out.append(text[at:a])
            at = min(b, hi)
            k += 1
        out.append(text[at:hi])
        return "".join(out)

    funcs: dict[str, str] = {}
    top: list[str] = []
    at = 0
    for name, start, close in reader.defs:
        nl = text.find("\n", close)
        eol = len(text) if nl < 0 else nl
        top.append(code(at, start))
        funcs[name] = funcs.get(name, "") + code(start, close)
        # The rest of the closing line goes with the function when it holds nothing to run.
        at = (len(text) if nl < 0 else nl + 1) if not code(close, eol).strip() else close
    top.append(code(at, len(text)))
    return ShellDefs(funcs, runci_plan.DISPATCH.sub("", "".join(top)))


#: A positional parameter a script's own code reads, with the default it takes where a call gives it
#: none (`${1:-}`, group 3); a default that expands anything is none of these.
_SCRIPT_WORD = re.compile(r"\$(?:([1-9])|\{([1-9])(?::?-([^{}$`\"']*))?\})")


def _arm_runs(patterns: str, word: str) -> bool | None:
    """Whether the arm of a `case` whose patterns are written `patterns` takes `word`; None where a
    pattern is computed or of a shape bash alone reads."""
    said = _shell_words(patterns.strip().removeprefix("(").replace("|", " | "))
    if said is None or any(c in patterns for c in "$`"):
        return None
    known = [p for p in said if p != "|"]
    if any(word == p for p in known):
        return True
    # A bracket or a group of patterns is bash's own to read.
    if any(fnmatch.fnmatchcase(word, p) for p in known if not any(c in p for c in "[(\\")):
        return True
    return None if any(c in p for p in known for c in "[(\\") else False


@functools.lru_cache(maxsize=None)
def run_with(text: str, words: tuple[str, ...]) -> str:
    """The code of a shell script as a run given the literal words `words` runs it: its functions as
    written, and the code outside them with each positional parameter as the word it is, and of a
    `case` of such a word the arms the word takes. The text as written where the reader cannot split
    it, where that code moves its parameters or defines a function inside a command, and each `case`
    as written whose subject is no literal word then."""
    try:
        shell = parse_shell(text)
    except ShellParseError:
        return text
    if (_REPOSITIONS.search(shell.top) or inner_defs(shell.top) or not all(_LITERAL.fullmatch(w) for w in words)):
        return text

    def word(m: re.Match[str]) -> str:
        k = int(m.group(1) or m.group(2))
        return words[k - 1] if k <= len(words) else m.group(3) or ""

    top = _SCRIPT_WORD.sub(word, shell.top)
    while True:
        reader = _ShellReader(top)
        try:
            reader.run(0, nested=False)
        except ShellParseError:
            return text
        for start, end, subject, arms in reader.cases:
            asked = _shell_words(subject)
            if asked is None or len(asked) != 1 or asked[0] and not _LITERAL.fullmatch(asked[0]):
                continue
            kept: list[str] = []
            for patterns, body in arms:
                runs = _arm_runs(patterns, asked[0])
                if runs is not False:
                    kept.append(body)
                if runs:
                    break
            top = top[:start] + "{ :\n" + "\n".join(kept) + "\n}" + top[end:]
            break
        else:
            break
    declared = "".join(f"{line}\n" for line in _CALLS_DECL.findall(text))
    return declared + "\n".join(shell.funcs.values()) + "\n" + top


@functools.lru_cache(maxsize=None)
def executed(text: str) -> str:
    """The lines of a shell or python text that are not whole-line comments: a path or a call named
    only in a comment runs nothing. A continuation is joined first, as the shell joins it."""
    joined = text.replace("\\\n", "  ")
    return "\n".join(line for line in joined.splitlines() if not line.lstrip().startswith("#"))


@functools.lru_cache(maxsize=None)
def spelled(text: str) -> frozenset[str]:
    """The names a shell text spells: each identifier, and each word a function name may be
    (`_HEADER` takes `:`, `.` and `-` in one), so a call of `a-b` names `a-b` and not only `a`."""
    body = executed(text)
    return frozenset(_WORD.findall(body)) | frozenset(_FUNCTION_WORD.findall(body))


def function_closure(funcs: dict[str, str], seeds: set[str]) -> list[str]:
    """Every function the seeds name, and every function those may call (`called`), transitively."""
    out: set[str] = set()
    stack = [s for s in seeds if s in funcs]
    while stack:
        name = stack.pop()
        if name in out:
            continue
        out.add(name)
        stack.extend(w for w in called(funcs[name], funcs) if w not in out)
    return sorted(out)


def computed_calls(text: str) -> list[str]:
    """The constructs of a shell text that can call a function by any name, each as it is
    written: `eval`, `compgen` and a `declare -f`/`-F` with no name after it (both list the
    functions). `function_closure` reads names, so a lane whose texts hold one is keyed by the
    whole script. A word that glues an expansion onto the start of a name (`layer_${x}`) calls
    only a function that starts with it (`called`), and is not this."""
    body = executed(text)
    return [" ".join(m.group(0).split()) for m in _COMPUTED_CALL.finditer(body)]


@functools.lru_cache(maxsize=None)
def glued_prefixes(text: str) -> frozenset[str]:
    """The name text each word of a shell text glues an expansion onto (`"netns_net_${n}"` gives
    `netns_net_`): the word, run as a command, calls a function whose name starts with it."""
    return frozenset(m.group(1) for m in _GLUED.finditer(executed(text)))


def called(text: str, names) -> set[str]:
    """The names of `names` a shell text may call: each it spells (`spelled`), and each that
    starts with a text a word of it glues an expansion onto (`glued_prefixes`)."""
    prefixes = glued_prefixes(text)
    return set(spelled(text)).intersection(names) | {n for n in names if n.startswith(tuple(prefixes))}


_LIBRARIES: dict[str, ShellDefs | None] = {}


def library(text: str) -> ShellDefs | None:
    """A sourced shell text's definitions (`parse_shell`), None for one that does not split: that one
    is read whole (see "A sourced library")."""
    if text not in _LIBRARIES:
        try:
            _LIBRARIES[text] = parse_shell(text)
        except ShellParseError:
            _LIBRARIES[text] = None
    return _LIBRARIES[text]


def defined_name(text: str) -> str | None:
    """The function a text is the definition of, as `parse_shell` cuts one; None for other code."""
    m = _HEADER.match(text)
    return (m.group(1) or m.group(2)) if m else None


@functools.lru_cache(maxsize=None)
def inner_defs(body: str) -> tuple[tuple[str, int, int], ...] | None:
    """Every function an executed shell text defines, at any depth (in another's body, in an `if`),
    as (name, start, the index after its closing brace) in order of start; None for a text the
    reader cannot split."""
    reader = _ShellReader(body)
    try:
        reader.run(0, nested=False)
    except ShellParseError:
        return None
    return tuple(sorted(reader.inner, key=lambda d: (d[1], -d[2])))


def units(text: str) -> list[tuple[str | None, str]]:
    """A shell text's executed code cut into the code of each function it defines, a function
    defined in its body left to that one, and the code outside them (name None); one unit of the
    function it defines, or None, for a text the reader cannot split."""
    body = executed(text)
    defs = inner_defs(body)
    if defs is None:
        return [(defined_name(text), body)]

    def own(lo: int, hi: int, of: int | None) -> str:
        # The code from lo to hi without each function defined in it but the one, `of`, it is.
        out: list[str] = []
        at = lo
        for k, (_, a, b) in enumerate(defs):
            if k != of and lo <= a and b <= hi and a >= at:
                out.append(body[at:a])
                at = b
        out.append(body[at:hi])
        return "".join(out)
    return [(name, own(a, b, k)) for k, (name, a, b) in enumerate(defs)] + [(None, own(0, len(body), None))]


def call_sites(texts: Iterable[str], name: str) -> list[tuple[str | None, list[str]]] | None:
    """Each call of function `name` in `texts`: the function whose code holds it (None outside
    any) and the words after the name to the end of its command, quotes taken off. Every mention
    outside a string (`_stringed`) is read as a call, a name handed to a command that runs it too,
    and one in a substitution a string holds (`"$(f ...)"`) as well; its own definition is none. None where the words of one do not split (a quote left open)."""
    pattern = re.compile(rf"(?<![\w:.-]){re.escape(name)}(?![\w:.-])")
    sites: list[tuple[str | None, list[str]]] = []
    for text in texts:
        body = executed(text)
        if name not in body or not pattern.search(body):
            continue
        defs = inner_defs(body)
        strings = _STRINGED.take(body, lambda: _stringed(body))
        for m in pattern.finditer(body):
            where = m.start()
            if strings[where]:
                continue
            nl = body.find("\n", m.end())
            before, after = body[body.rfind("\n", 0, where) + 1:where], body[m.end():len(body) if nl < 0 else nl]
            if re.match(r"[ \t]*\([ \t]*\)", after) or re.search(r"(?:^|[ \t])function[ \t]+$", before):
                continue
            said = re.match(r"[^;&|)<>]*", after).group(0)
            if after[len(said):len(said) + 1] in ("<", ">") and after[len(said):]:
                # `f a 2>&1`: the digit is the redirection's descriptor, no word of the call.
                said = re.sub(r"(?:^|(?<=\s))\d+$", "", said)
            words = _shell_words(said)
            if words is None:
                return None
            if defs is None:
                holder = defined_name(text)
            else:
                # The functions are in order of their start and nest whole: the last begun before it that has not
                # ended is the innermost.
                begun = bisect.bisect_right(defs, where, key=lambda d: d[1])
                holder = next((defs[k][0] for k in range(begun - 1, -1, -1) if where < defs[k][2]), None)
            sites.append((holder, words))
    return sites


def given_sites(texts: Iterable[str], name: str,
                seen: frozenset[str] = frozenset()) -> tuple[list[list[str]] | None, bool]:
    """The words each call of function `name` in `texts` gives it (`call_sites`), a call that
    forwards the words of the function that holds it (`f "$@"`) read as each call of that
    function; and whether a forward reaches a wrapper of cargo itself, whose calls are read where
    they stand. None where a call's words are not read: they do not split, or forward words no
    call of a function gives (the script's own, or part of a function's)."""
    texts = tuple(texts)
    sites = call_sites(texts, name)
    if sites is None:
        return None, False
    out: list[list[str]] = []
    covered = False
    for holder, words in sites:
        if not any(re.search(r"\$\{?[@*]", w) for w in words):
            out.append(words)
            continue
        if len(words) != 1 or not _FORWARDED.fullmatch(words[0]) or holder is None:
            return None, False
        if holder == "cargo":
            covered = True
            continue
        if holder == name or holder in seen:
            continue
        more, also = given_sites(texts, holder, seen | {name})
        if more is None:
            return None, False
        out.extend(more)
        covered = covered or also
    return out, covered


def given_texts(text: str, sites: list[list[str]]) -> list[str]:
    """A function's code as each call in `sites` runs it: each positional parameter a call gives a
    literal word replaced by that word, and its forwarded words (`"$@"`) by the call's words. The
    code as written where no call is known, or where it moves its parameters (`shift`, `set --`,
    `getopts`)."""
    if not sites or _REPOSITIONS.search(text):
        return [text]

    def given(words: list[str]) -> str:
        def word(m: re.Match[str]) -> str:
            k = int(m.group(1) or m.group(2))
            return words[k - 1] if k <= len(words) and _LITERAL.fullmatch(words[k - 1]) else m.group(0)
        spelled_words = " ".join(w if _LITERAL.fullmatch(w) else '"' + w.replace('"', '\\"') + '"' for w in words)
        return _FORWARDED.sub(lambda _: spelled_words, _POSITIONAL.sub(word, text))
    return sorted({given(words) for words in sites})


# -- what a text names ---------------------------------------------------------------------------

#: A path of two or more names. Not the directory a wildcard follows (`deploy` of `deploy/*.json`):
#: that path is a glob, read as the files it matches (`_GLOB_WORD`).
_PATH = re.compile(r"[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)+(?![A-Za-z0-9_.-]|/[*?])")
_SIBLING = re.compile(r"(?<![A-Za-z0-9_.-])([A-Za-z0-9_.-]+\.(?:sh|bash|py|tcl|json|toml|tsv|txt|yaml|yml|cfg|conf|pin))\b")
_SCRIPT_SUFFIX = (".sh", ".bash", ".py", ".tcl")
_ROOT_VARS = re.compile(r"^(?:\$\{?(?:ROOT|REPO|repo|root|PWD|REPO_ROOT|repo_root)\}?/|\./)+")
#: A directory written as one name and a slash (`out/`): a path `_PATH` does not read, no name or
#: wildcard following its slash (`out/*.rs` is a glob); not the tail of a longer path, nor of a
#: variable.
_DIR_WORD = re.compile(r"(?<![A-Za-z0-9_./${}-])([A-Za-z0-9_.-]+)/(?![A-Za-z0-9_.*?-])")
#: A path with a wildcard, under a root variable or not (`deploy/*.json`, `$ROOT/out/**/*.rs`): read
#: as the files it matches (`glob_paths`), never as the directory before its wildcard.
_GLOB_WORD = re.compile(r"(?<![A-Za-z0-9_./*?${}-])((?:\$\{?[A-Za-z_]\w*\}?/)?[A-Za-z0-9_.*?-]*(?:/[A-Za-z0-9_.*?-]*)+)")
#: One name under the root a variable holds (`"$ROOT/deploy"`): `_PATH` reads it as `ROOT/deploy`,
#: whose only tail of two segments is itself.
_ROOT_NAME = re.compile(r"\$\{?(?:ROOT|REPO|repo|root|PWD|REPO_ROOT|repo_root)\}?/([A-Za-z0-9_.-]+)(?![A-Za-z0-9_./-])")
#: The pathspecs of a git command: the words after its `--` (`git diff --name-only -- out`).
_GIT_PATHSPEC = re.compile(r"\bgit\b(?:[ \t]+(?!--[ \t])[^\s;&|)<>]+)*?[ \t]+--[ \t]+([^\n;&|)<>]*)")
#: The variable a `git -C` moves to, whose directory its pathspecs are read from.
_GIT_AT = re.compile(r"[ \t]-C[ \t]+[\"']?\$\{?([A-Za-z_]\w*)")
#: A word a `cd` or `pushd` moves to: where a command runs, which names what it reads itself.
_MOVES_TO = re.compile(r"\b(?:cd|pushd)[ \t]+[\"']?$")


def pathspec_regex(spec: str) -> re.Pattern[str]:
    """A git pathspec's glob as git matches it by default: `*` and `?` cross a slash, a `[...]`
    is a class (`[!...]` its complement), every other character is itself."""
    out: list[str] = []
    i = 0
    while i < len(spec):
        c = spec[i]
        if c == "*":
            out.append(".*")
        elif c == "?":
            out.append(".")
        elif c == "[" and spec.find("]", i + 2) != -1:
            j = spec.find("]", i + 2)
            body = spec[i + 1:j]
            neg = body.startswith("!")
            body = (body[1:] if neg else body).replace("\\", "\\\\").replace("^", "\\^")
            out.append("[" + ("^" if neg else "") + body + "]")
            i = j
        else:
            out.append(re.escape(c))
        i += 1
    return re.compile("".join(out), re.S)


def glob_paths(tree, word: str, base: str) -> tuple[list[str], list[str]]:
    """The files and gitlinks of `tree` a path with a wildcard names (`_GLOB_WORD`), from the root
    or from `base`: those it matches as a glob (`glob_regex`: `*` and `?` within a name, `**` across
    names) and those under a directory it matches. A word under a variable other than a root's, or
    without a wildcard, names none here."""
    spec = _ROOT_VARS.sub("", word).rstrip("/")
    if not spec or "$" in spec or not any(c in spec for c in "*?"):
        return [], []
    gitlinks = tree.gitlinks()
    files: set[str] = set()
    links: set[str] = set()
    for candidate in {posixpath.normpath(spec), posixpath.normpath(posixpath.join(base, spec))}:
        if candidate.startswith(("../", "/")) or candidate in (".", ".."):
            continue
        try:
            matched = tree.glob(candidate) + tree.glob(candidate + "/**")
        except ValueError:
            continue
        for path in matched:
            (links if path in gitlinks else files).add(path)
    return sorted(files), sorted(links)


def _globs(text: str) -> list[re.Match[str]]:
    """The paths of `text` with a wildcard (`_GLOB_WORD`). One of wildcards alone names nothing: it
    is a regex's, a comment's bounds or a shell's `${path##*/}` (`.*/`, `*/`, `**/`), and as a glob
    it would be every file of the tree."""
    return [m for m in _GLOB_WORD.finditer(text)
            if ("*" in m.group(1) or "?" in m.group(1)) and any(c.isalnum() for c in m.group(1))]


#: A value a shell variable is given that names a path from the root and nothing else a run may
#: change (`$ROOT/deploy`, `out`), once the root variable is taken off.
_PATH_VALUE = re.compile(r"[A-Za-z0-9_.*?-]+(?:/[A-Za-z0-9_.*?-]+)*/?")


def path_vars(body: str) -> dict[str, list[str]]:
    """The variables of a shell script read whole whose every use the script itself holds, and the
    paths they hold: each assigned only by plain assignments of a path (`_PATH_VALUE`), bound no
    other way (`for`, `read`, `mapfile`, `+=`), not exported, in a script that sources nothing and
    evaluates nothing, so no text but this one reads it. A use of one names the path it holds with
    what follows it (`"$dir"/*.json`), and its assignment names nothing by itself."""
    if _SOURCES.search(body) or re.search(r"(?<![\w-])eval\b", body):
        return {}
    values: dict[str, set[str]] = {}
    count: dict[str, int] = {}
    other: set[str] = set()
    for line in body.split("\n"):
        a = _ASSIGN.match(line)
        if a is None:
            continue
        name = a.group(1)
        count[name] = count.get(name, 0) + 1
        values.setdefault(name, set()).add(a.group(3))
        if re.match(r"\s*(?:export|readonly)\s", line) or not _PATH_VALUE.fullmatch(_ROOT_VARS.sub("", a.group(3))):
            other.add(name)
    out: dict[str, list[str]] = {}
    for name, held in values.items():
        word = re.escape(name)
        if (name in other
                or len(re.findall(rf"(?<![\w$]){word}\+?=", body)) != count[name]
                or re.search(rf"\bfor\s+{word}\b", body)
                or re.search(rf"\b(?:read|mapfile|readarray|getopts|export|declare|typeset|unset)\b[^\n;|&]*(?<![\w$]){word}\b", body)
                or re.search(rf"printf\s+-v\s*{word}\b", body)):
            continue
        out[name] = sorted(held)
    return out


def _expanded(body: str, held: dict[str, list[str]]) -> str:
    """`body` with the assignments of `held` (`path_vars`) emptied and each use of one replaced by
    the path it holds, a line that uses one of several paths once for each."""
    if not held:
        return body
    names = "|".join(re.escape(n) for n in sorted(held, key=len, reverse=True))
    use = re.compile(rf"\"\$(?:({names})|\{{({names})\}})\"|\$(?:({names})(?!\w)|\{{({names})\}})")
    out: list[str] = []
    for line in body.split("\n"):
        a = _ASSIGN.match(line)
        if a and a.group(1) in held:
            out.append("")
            continue
        variants = [line]
        for _ in range(4):
            more: list[str] = []
            for v in variants:
                m = use.search(v)
                if m is None:
                    more.append(v)
                    continue
                name = next(g for g in m.groups() if g)
                more.extend(v[:m.start()] + value + v[m.end():] for value in held[name])
            if more == variants:
                break
            variants = more
        out.append(" ; ".join(variants))
    return "\n".join(out)


@functools.lru_cache(maxsize=16)
def _quoted(body: str) -> bytes:
    """One byte for each character of a shell text: 1 where bash reads it inside quotes ('...',
    "...", $'...'). A comment that starts a word ends at its line; a heredoc body is read as code,
    which keeps every name in it a name."""
    mask = bytearray(len(body))
    i, n = 0, len(body)
    quote = ""
    while i < n:
        c = body[i]
        if quote:
            mask[i] = 1
            if c == "\\" and quote != "'" and i + 1 < n:
                mask[i + 1] = 1
                i += 2
                continue
            if c == ("'" if quote == "$" else quote):
                quote = ""
        elif c == "\\":
            i += 2
            continue
        elif c == "'":
            quote = "$" if i > 0 and body[i - 1] == "$" else "'"
        elif c == '"':
            quote = '"'
        elif c == "#" and (i == 0 or body[i - 1] in " \t\n;|&("):
            nl = body.find("\n", i)
            i = n if nl < 0 else nl
            continue
        i += 1
    return bytes(mask)


#: An `echo` or a `printf`, the builtins that only print their words.
_SAYS = re.compile(r"(?<![\w./$-])(?:echo|printf)(?![\w./-])")
#: What a line holds before a word that starts a command.
_SAYS_AT = re.compile(r"(?:^|[;&|{]|(?<!\$)\(|\b(?:then|do|else))\s*$")


#: `_stringed` of the executed texts asked last: every function of a lane's scripts is asked for its calls in each of
#: them, and the walk of a text's characters costs more than all that is asked of it.
_STRINGED = git_tree.Bounded(32 << 20, lambda body, mask: len(body) * (1 if body.isascii() else 2) + len(mask))


def _stringed(body: str) -> bytes:
    """One byte for each character of a shell text: 1 inside a string of the level it is read in
    ('...', "...", $'...'), where a mention of a name runs nothing. A substitution in a string
    (`"$(...)"`, a backquoted one) is code again, as bash reads it, and quotes anew."""
    mask = bytearray(len(body))
    # Each open level: its kind (as `_substituted` keeps them) and the quote open in it.
    kinds = [""]
    quotes = [""]
    i, n = 0, len(body)
    while i < n:
        c = body[i]
        quote = quotes[-1]
        mask[i] = 1 if quote else 0
        if quote == "'":
            if c == "'":
                quotes[-1] = ""
            i += 1
            continue
        if c == "\\":
            if i + 1 < n:
                mask[i + 1] = mask[i]
            i += 2
            continue
        if c == "`" and kinds[-1] == "T":
            kinds.pop()
            quotes.pop()
        elif c == "$" and body[i + 1:i + 2] == "(":
            kinds.append("S")
            quotes.append("")
            i += 2
            continue
        elif c == "`":
            kinds.append("T")
            quotes.append("")
        elif quote == '"':
            if c == '"':
                quotes[-1] = ""
        elif c == "$" and body[i + 1:i + 2] == "'":
            quotes[-1] = "'"
            mask[i] = 1
        elif c in "'\"":
            quotes[-1] = c
            mask[i] = 1
        elif c == "#" and (i == 0 or body[i - 1] in " \t\n;|&("):
            nl = body.find("\n", i)
            i = n if nl < 0 else nl
            continue
        elif c == "(":
            kinds.append("P")
            quotes.append("")
        elif c == ")" and len(kinds) > 1 and kinds[-1] in ("S", "P"):
            kinds.pop()
            quotes.pop()
        i += 1
    return bytes(mask)


def _substituted(body: str) -> bytes:
    """One byte for each character of a shell text: 1 inside a command substitution (`$(...)`,
    a backquoted one), whose output the text may run. Each substitution and subshell quotes
    anew, as bash reads them; a parenthesis that opens neither closes nothing it did not open."""
    mask = bytearray(len(body))
    # Each open level: its kind ("" the text, "S" a substitution, "P" a subshell or a group, "T"
    # a backquoted substitution) and the quote open in it.
    kinds = [""]
    quotes = [""]
    inside = 0
    i, n = 0, len(body)
    while i < n:
        c = body[i]
        mask[i] = 1 if inside else 0
        quote = quotes[-1]
        if quote == "'":
            if c == "'":
                quotes[-1] = ""
            i += 1
            continue
        if c == "\\":
            if i + 1 < n:
                mask[i + 1] = mask[i]
            i += 2
            continue
        if c == "`" and kinds[-1] == "T":
            kinds.pop()
            quotes.pop()
            inside -= 1
        elif c == "$" and body[i + 1:i + 2] == "(":
            kinds.append("S")
            quotes.append("")
            inside += 1
            mask[i] = 1
            if i + 1 < n:
                mask[i + 1] = 1
            i += 2
            continue
        elif c == "`":
            kinds.append("T")
            quotes.append("")
            inside += 1
            mask[i] = 1
        elif quote == '"':
            if c == '"':
                quotes[-1] = ""
        elif c in "'\"":
            quotes[-1] = c
        elif c == "#" and (i == 0 or body[i - 1] in " \t\n;|&("):
            nl = body.find("\n", i)
            i = n if nl < 0 else nl
            continue
        elif c == "(":
            kinds.append("P")
            quotes.append("")
        elif c == ")" and len(kinds) > 1 and kinds[-1] in ("S", "P"):
            if kinds.pop() == "S":
                inside -= 1
            quotes.pop()
        i += 1
    return bytes(mask)


def _said(body: str) -> bytes:
    """One byte for each character of a shell text: 1 on the words of an `echo` or a `printf`
    that only prints them. Such a word names a path to a reader and runs or reads nothing, as a
    message does (`echo "needs scripts/lib/x.py"`). A builtin whose output a pipe takes, one
    inside a command substitution, and `printf -v` (which sets a variable a later line may
    run) print to something that may run what they print: their words stay names. Nor is a
    redirection's target, or a substitution among the words, which runs."""
    mask = bytearray(len(body))
    quoted = _quoted(body)
    inside = _substituted(body)
    n = len(body)
    for m in _SAYS.finditer(body):
        at = m.start()
        if quoted[at] or inside[at]:
            continue
        if not _SAYS_AT.search(body[body.rfind("\n", 0, at) + 1:at]):
            continue
        if m.group(0) == "printf" and re.match(r"\s+-v", body[m.end():]):
            continue
        i = m.end()
        piped = False
        while i < n:
            c = body[i]
            if not quoted[i] and not inside[i]:
                if c in ";&\n)<>":
                    break
                if c == "|":
                    piped = body[i + 1:i + 2] != "|"
                    break
            i += 1
        if piped:
            continue
        for k in range(m.end(), i):
            if not inside[k]:
                mask[k] = 1
    return bytes(mask)


#: What follows a parameter expansion's `${`: its name, and an operator whose operand the shell
#: matches against the value or puts in its place (`${x##p}`, `${x%p}`, `${x/p/r}`, `${x^p}`,
#: `${x,p}`, `${x@Q}`), a pattern or a string and never a word it expands to paths. The operand
#: of `${x:-w}` and its kin is a word, and is not this.
_EXPANSION_OP = re.compile(r"[!#]?(?:[A-Za-z_]\w*|[0-9]+|[@*#?$!-])(?:\[[^\]]*\])?(?:##?|%%?|/[#%]|//?|\^\^?|,,?|@)")
#: A binary operator of a `[[ ]]` test whose right side is a pattern or a string.
_TEST_MATCH = re.compile(r"(?<=[ \t])(?:==|!=|=~|=|<|>)(?=[ \t])")
#: A word of a shell text that opens or closes a `case` command.
_CASE_WORD = re.compile(r"(?<![\w./$-])(case|esac)(?![\w./-])")


def _matched(body: str) -> bytes:
    """One byte for each character of a shell text: 1 on what the shell matches against a string
    or puts in one, and never expands to the paths of the tree: the operand of a parameter
    expansion's pattern or case operator (`${entry##*/}`, `_EXPANSION_OP`), the right side of a
    `[[ ]]` comparison (`[[ $f == */x.sh ]]`) and the patterns of a `case` clause. A command
    substitution inside one still runs, and keeps its names."""
    mask = bytearray(len(body))
    inside = _substituted(body)
    quoted = _quoted(body)
    n = len(body)

    def cover(start: int, end: int) -> None:
        for k in range(start, end):
            if not inside[k] or inside[start]:
                mask[k] = 1

    for m in re.finditer(r"\$\{", body):
        end = _group_end(body, m.start() + 1)
        op = _EXPANSION_OP.match(body, m.end(), end) if end is not None else None
        if op is not None:
            cover(op.end(), end)
    for m in re.finditer(r"\[\[", body):
        if quoted[m.start()]:
            continue
        close = m.end()
        while close < n and not (body.startswith("]]", close) and not quoted[close]):
            close += 1
        for op in _TEST_MATCH.finditer(body, m.end(), close):
            if quoted[op.start()]:
                continue
            stop = op.end()
            while stop < close and (quoted[stop] or inside[stop] or not body.startswith(("&&", "||"), stop)):
                stop += 1
            cover(op.end(), stop)
    words = [w for w in _CASE_WORD.finditer(body) if not quoted[w.start()]]
    for w in words:
        if w.group(1) != "case":
            continue
        head = re.compile(r"[ \t]+in(?![\w./-])").search(body, w.end())
        if head is None:
            continue
        i = head.end()
        while i < n:
            while i < n and (body[i] in " \t\n;" ):
                i += 1
            if _CASE_WORD.match(body, i) and body.startswith("esac", i):
                break
            start = i
            while i < n and not (body[i] == ")" and not quoted[i] and not inside[i]):
                if body.startswith("$(", i) and not quoted[i]:
                    end = _group_end(body, i + 1)
                    i = n if end is None else end + 1
                    continue
                i += 1
            cover(start, i)
            depth = 0
            while i < n:
                if not quoted[i] and not inside[i]:
                    nested = _CASE_WORD.match(body, i)
                    if nested and (i == 0 or not re.match(r"[\w./$-]", body[i - 1])):
                        depth += 1 if nested.group(1) == "case" else -1
                        if depth < 0:
                            break
                        i = nested.end()
                        continue
                    if depth == 0 and body.startswith(";;", i) or depth == 0 and body.startswith(";&", i):
                        i += 3 if body.startswith(";;&", i) else 2
                        break
                i += 1
            else:
                break
            if depth < 0:
                break
    return bytes(mask)


def _escaped(text: str, at: int, *, shell: bool) -> bool:
    """Whether the name found at `at` follows a backslash that is part of the string: a pattern
    (`grep -E '^\\.github/workflows/'`, `re.compile(r"^\\.github/")`) spells a name it reads
    no file of. In a python string's value the backslash is always there; in a shell text only
    inside quotes, since an unquoted backslash is removed and leaves the name itself."""
    if at == 0 or text[at - 1] != "\\":
        return False
    return not shell or bool(_quoted(text)[at])


class Named(NamedTuple):
    """What a text names: scripts it runs or imports, data files it reads, directories, gitlinks,
    and the modules a python text imports with the names of each it uses (None: every one)."""

    scripts: set[str]
    files: set[str]
    dirs: set[str]
    links: set[str]
    imported: dict[str, frozenset[str] | None]
    #: what a python text names that it hands to its importers or to another module to read:
    #: (the conditions under which it is read, `Cond`, and what it names then)
    pending: tuple[tuple[frozenset, "Named"], ...] = ()


# A python line that starts a program: what it names with a script's suffix is run, not read.
_PY_SPAWN = re.compile(r"subprocess|sys\.executable|os\.exec|[\"'](?:bash|sh|python3?)[\"']")


def _div_segments(node: ast.AST, consumed: set[int]) -> list[str]:
    """The string segments a `a / "b" / "c"` chain ends in (["b", "c"]); the inner links of the
    chain are marked consumed, so a walk does not read `a / "b"` again as the directory "b"."""
    segs: list[str] = []
    while (isinstance(node, ast.BinOp) and isinstance(node.op, ast.Div)
           and isinstance(node.right, ast.Constant) and isinstance(node.right.value, str)):
        consumed.add(id(node))
        segs.insert(0, node.right.value)
        node = node.left
    if isinstance(node, ast.Constant) and isinstance(node.value, str):
        segs.insert(0, node.value)
    return segs


class PyRefs(NamedTuple):
    #: the top-level modules it imports
    imports: list[str]
    #: (a path-like string of its code, whether the line it is on starts a program)
    found: list[tuple[str, bool]]
    #: each argv list that starts with "cargo": (its subcommand, "?" when that is no constant;
    #: the words after "cargo" that say what it builds, or None when a computed word may say it,
    #: `_cargo_argv`)
    cargo: list[tuple[str, tuple[str, ...] | None]]
    #: an argv list naming run-ci.sh and --layer
    runs_lane: bool
    #: for each module in `imports`, the top-level names of it the code uses (`mod.name`,
    #: `from mod import name`), or None when a use cannot be read: the module bound and used as a
    #: value, `from mod import *`, a dotted import, `import_module`
    uses: dict[str, frozenset[str] | None]
    #: each read of the environment a program's key does not hold (`_environ_reads`)
    environ: tuple[str, ...] = ()
    #: each item of `found` whose value no reached code of this text reads (`_Reads`): it, and
    #: the conditions under which another text reads it (`Cond`; none: nothing reads it), decided
    #: once every text is read. `found` is what the code reached spells, read or not.
    unread: tuple[tuple[str, bool, frozenset], ...] = ()
    #: of each module this text imports and each name of it the code uses, whether the value the
    #: name holds, or the function returns, is read here, and if not, under what
    imports_read: tuple[tuple[str, str, bool, frozenset], ...] = ()
    #: of each top-level function the code reaches, each named parameter: (its function, its
    #: position or None, its name, whether a value given to it is read, and if not, under what)
    params: tuple[tuple[str, int | None, str, bool, frozenset], ...] = ()
    #: the directories it puts on `sys.path`, relative to its own (`_Reads.searched`): the modules it
    #: imports are looked for there too
    searched: tuple[str, ...] = ()


#: Cargo subcommands that read the package graph and build nothing: their inputs are
#: `lane_graph.manifest_inputs`, not the closure of a package. `vendor` copies the sources the
#: lock names out of the registry and compiles none of the tree's.
CARGO_READS = frozenset({"metadata", "tree", "locate-project", "pkgid", "verify-project", "read-manifest",
                         "vendor"})
#: Cargo words that ask cargo about itself and read nothing of the tree (env holds `cargo -V`).
CARGO_ASKS = frozenset({"-V", "--version", "version", "-vV", "--list"})
#: The cargo subcommands that format and build nothing: what they read is the sources and their
#: configuration (`lane_graph.format_inputs`), whichever workspace they run in.
CARGO_FORMATS = frozenset({"fmt"})


def _word(e: ast.expr, consts: dict[str, str]) -> str | None:
    """The word an argv element spells: a string literal, or a name the module binds once to one
    (`_module_constants`); None for anything computed."""
    if isinstance(e, ast.Constant) and isinstance(e.value, str):
        return e.value
    if isinstance(e, ast.Name) and e.id in consts:
        return consts[e.id]
    return None


#: Options of a cargo call whose value says how the call builds and not what: a computed value of
#: one leaves the packages the call's other words name.
_CARGO_HOW = frozenset({"--features", "-F", "--target", "--target-dir", "--profile", "--message-format", "--color",
                        "-j", "--jobs", "--bin", "--example", "--test", "--bench"})


def _leading(e: ast.expr) -> str | None:
    """The literal text an f-string starts with, or None for anything else."""
    if isinstance(e, ast.JoinedStr) and e.values and isinstance(e.values[0], ast.Constant):
        return str(e.values[0].value)
    return None


def _cargo_argv(elts: list[ast.expr],
                consts: dict[str, str] | None = None) -> tuple[str, tuple[str, ...] | None] | None:
    """(the subcommand, the words after "cargo" that say what the call builds, or None when a
    computed word may say it) of a list whose first string literal is "cargo", or None for any
    other list; the list is an argv only where its value can reach a call (`_Flow`). A word is a
    constant when it is a string literal or a name of `consts`. A computed word is left out where
    what cargo builds does not depend on it: a toolchain before the subcommand (`f"+{channel}"`,
    skipped as cargo skips it), the value of an option of `_CARGO_HOW` (left out with its option),
    such an option and its value in one word (`f"--features={x}"`), or a word after `--`, which
    the program built is given. Anywhere else it may be any option, a package or a manifest among
    them, and so may anything before "cargo". The subcommand is "?" when the word that holds it is
    not a constant."""
    first = next((i for i, e in enumerate(elts) if isinstance(e, ast.Constant) and isinstance(e.value, str)), None)
    if first is None or elts[first].value != "cargo":
        return None
    tail = elts[first + 1:]
    rest = [_word(e, consts or {}) for e in tail]
    sub = "?"
    for e, w in zip(tail, rest):
        if w is not None:
            if w.startswith("+"):
                continue
            sub = w
        elif (_leading(e) or "").startswith("+"):
            continue
        break
    words: list[str] = []
    told = first == 0
    for i, (e, w) in enumerate(zip(tail, rest)):
        leading = _leading(e) or ""
        if w is not None:
            words.append(w)
        elif ("--" in words or leading.split("=", 1)[0] in _CARGO_HOW and "=" in leading
              or leading.startswith("+") and all(word.startswith("+") for word in words)):
            continue
        elif (not isinstance(e, ast.Starred) and i and rest[i - 1] in _CARGO_HOW and words
              and words[-1] == rest[i - 1]):
            words.pop()
        else:
            told = False
            break
    return sub, (tuple(words) if told else None)


#: The nodes that open a scope of names: a name a node binds is of the nearest one around it.
_SCOPES = (ast.Module, ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef)
#: How many containers deep `_Flow` follows a value before it takes it to reach a call.
_FLOW_DEPTH = 8


class _Flow:
    """Where the value of an expression of a module can go, read by its syntax and the scopes of
    its names. A value reaches a call when it can become an argument of one: a call of anything
    may spawn it (a wrapper, a record run later), and so may a value returned, yielded, kept in an
    attribute or an item, or passed by a way this reader does not follow. It reaches none when
    every way it flows ends in a comparison, a truth test, an index, a formatted string, a
    discarded statement, or an unpacking into its words (`for role, path in pairs`)."""

    def __init__(self, nodes: list[ast.AST], parents: dict[int, ast.AST]) -> None:
        self.parents = parents
        self.module = nodes[0]
        self._scope: dict[int, ast.AST] = {}
        local: dict[int, set[str]] = {}
        declared: dict[int, set[str]] = {}
        self.globals: dict[int, set[str]] = {}
        for node, names in _binders(self.module):
            if isinstance(node, (ast.Global, ast.Nonlocal)):
                declared.setdefault(id(self.scope(node)), set()).update(names)
                if isinstance(node, ast.Global):
                    self.globals.setdefault(id(self.scope(node)), set()).update(names)
            else:
                local.setdefault(id(self.scope(node)), set()).update(names)
        self.local = {k: names - declared.get(k, set()) for k, names in local.items()}
        self.loads: dict[tuple[int, str], list[ast.Name]] = {}
        for node in nodes:
            if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load):
                self.loads.setdefault((id(self.resolve(node, node.id)), node.id), []).append(node)

    def scope(self, node: ast.AST) -> ast.AST:
        """The scope around `node` (not `node` itself)."""
        got = self._scope.get(id(node))
        if got is None:
            parent = self.parents[id(node)]
            got = parent if isinstance(parent, _SCOPES) else self.scope(parent)
            self._scope[id(node)] = got
        return got

    def resolve(self, node: ast.AST, name: str) -> ast.AST:
        """The scope whose binding of `name` the name at `node` is: a class's own names are seen
        only by its body, a `global` one is the module's, a `nonlocal` one an outer one's."""
        here = self.scope(node)
        inner = True
        while here is not self.module:
            if name in self.globals.get(id(here), ()):
                return self.module
            if (inner or not isinstance(here, ast.ClassDef)) and name in self.local.get(id(here), ()):
                return here
            here, inner = self.scope(here), False
        return here

    def reaches_call(self, start: ast.expr) -> bool:
        """Whether the value of `start` can reach a call (the class's rule)."""
        todo: list[tuple[ast.AST, int]] = [(start, 0)]
        seen: set[tuple[int, int]] = set()
        while todo:
            node, depth = todo.pop()
            if (id(node), depth) in seen:
                continue
            seen.add((id(node), depth))
            if depth > _FLOW_DEPTH:
                return True
            nxt = self._step(node, self.parents.get(id(node)), depth)
            if nxt is None:
                return True
            todo.extend(nxt)
        return False

    def _step(self, x: ast.AST, p: ast.AST | None,
              depth: int) -> list[tuple[ast.AST, int]] | None:
        """Where the value of `x`, held `depth` containers deep, goes in its parent `p`;
        None when it can reach a call there."""
        if isinstance(p, ast.Call):
            return [] if x is p.func else None
        if isinstance(p, (ast.Starred, ast.BoolOp)):
            return [(p, depth)]
        if isinstance(p, ast.IfExp):
            return [] if x is p.test else [(p, depth)]
        if isinstance(p, ast.BinOp):
            return [(p, depth)] if isinstance(p.op, (ast.Add, ast.Mult)) else None
        if isinstance(p, (ast.List, ast.Tuple, ast.Set)):
            return [(p, depth if isinstance(x, ast.Starred) else depth + 1)]
        if isinstance(p, ast.Dict):
            spread = any(k is None and v is x for k, v in zip(p.keys, p.values))
            return [(p, depth if spread else depth + 1)]
        if isinstance(p, (ast.ListComp, ast.SetComp, ast.GeneratorExp, ast.DictComp)):
            return [(p, depth + 1)]
        if isinstance(p, ast.comprehension):
            return self._iterated(p.target, depth) if x is p.iter else []
        if isinstance(p, (ast.For, ast.AsyncFor)):
            return self._iterated(p.target, depth) if x is p.iter else None
        if isinstance(p, ast.Subscript):
            if x is not p.value:
                return []
            if isinstance(p.slice, ast.Slice):
                return [(p, depth)]
            return [(p, depth - 1)] if depth else []
        if isinstance(p, (ast.Compare, ast.UnaryOp, ast.FormattedValue, ast.Expr, ast.If, ast.While,
                          ast.Assert)):
            return []
        if isinstance(p, ast.NamedExpr):
            stored = self._stored(p.target, depth)
            return None if stored is None else [(p, depth), *stored]
        if isinstance(p, (ast.Assign, ast.AnnAssign, ast.AugAssign)):
            if x is not p.value:
                return []
            out: list[tuple[ast.AST, int]] = []
            for target in (p.targets if isinstance(p, ast.Assign) else [p.target]):
                stored = self._stored(target, depth)
                if stored is None:
                    return None
                out.extend(stored)
            return out
        return None

    def _iterated(self, target: ast.expr, depth: int) -> list[tuple[ast.AST, int]] | None:
        """A loop over a value `depth` deep binds `target` to each of its items; the items of
        an argv are its words."""
        return self._stored(target, depth - 1) if depth else []

    def _stored(self, target: ast.expr, depth: int) -> list[tuple[ast.AST, int]] | None:
        """The loads of what `target` binds to a value `depth` deep; None when it keeps the value
        in an attribute or an item."""
        if isinstance(target, ast.Name):
            return [(load, depth) for load in self.loads.get((id(self.resolve(target, target.id)), target.id), ())]
        if isinstance(target, (ast.Tuple, ast.List)):
            out: list[tuple[ast.AST, int]] = []
            for e in target.elts:
                if isinstance(e, ast.Starred):
                    stored = self._stored(e.value, depth)
                elif depth:
                    stored = self._stored(e, depth - 1)
                else:
                    continue
                if stored is None:
                    return None
                out.extend(stored)
            return out
        return None


#: The functions of `tempfile` that make a directory for the code and give its path: the value a
#: `with` binds of the first, and what the second returns. The third positional argument of each,
#: or a `dir` keyword, places the directory, perhaps in the tree.
_TEMP_WITH = "TemporaryDirectory"
_TEMP_CALL = "mkdtemp"


class _TempPaths:
    """Which expressions of a module are paths under a directory the code makes for itself with
    `tempfile` (`_TEMP_WITH`, `_TEMP_CALL`, given no place for it): what a `with` of the first
    binds, what the second returns, a name every binding of which in its scope (`_Flow.resolve`)
    is one of these, a class of `pathlib` or `str` called on one alone, and one `/` a string that
    does not leave it (no leading "/", no ".." segment). A string joined onto such a path names a
    file of that directory and nothing of the tree, as a selftest's fixture does (`tree /
    "crates"`). A module that can bind a name by a computed name (`_dynamic`) has none, and so
    has a module that binds `tempfile`, `pathlib`, a name it imports of them or `str` again. A
    parameter is one where every call of its function passes it one (`_passed`); `outside` names
    the top-level functions code outside the module may call, None for every one."""

    def __init__(self, parsed: _PyText, outside: frozenset[str] | None) -> None:
        self.parents = parsed.parents
        self.outside = outside
        bindings = _binding_counts(parsed.module)
        self.dynamic = _any_dynamic(parsed.module)
        #: each name an import binds once to one of the two modules, or to a name of one
        self.modules: dict[str, str] = {}
        self.imported: dict[str, tuple[str, str]] = {}
        for node in parsed.nodes:
            if isinstance(node, ast.Import):
                for a in node.names:
                    if a.name in ("tempfile", "pathlib") and bindings.get(a.asname or a.name) == 1:
                        self.modules[a.asname or a.name] = a.name
            elif isinstance(node, ast.ImportFrom) and node.module in ("tempfile", "pathlib") and not node.level:
                for a in node.names:
                    if bindings.get(a.asname or a.name) == 1:
                        self.imported[a.asname or a.name] = (node.module, a.name)
        self.str_free = "str" not in bindings
        self.flow = _flow_of(parsed)
        #: every binding of each name, by the scope that holds it
        self.binds: dict[tuple[int, str], list[ast.AST]] = {}
        for node, names in _binders(parsed.module):
            for name in names:
                self.binds.setdefault((id(self.flow.resolve(node, name)), name), []).append(node)
        self._names: dict[tuple[int, str], bool] = {}

    def _of(self, f: ast.expr, module: str, names: frozenset[str] | set[str]) -> bool:
        """Whether `f` is a function of `names` of `module`, read off it or imported from it."""
        if isinstance(f, ast.Attribute) and isinstance(f.value, ast.Name):
            return self.modules.get(f.value.id) == module and f.attr in names
        if isinstance(f, ast.Name):
            got = self.imported.get(f.id)
            return got is not None and got[0] == module and got[1] in names
        return False

    def _made(self, e: ast.expr, function: str) -> bool:
        """Whether `e` calls `function` of `tempfile` with no place for the directory."""
        return (isinstance(e, ast.Call) and self._of(e.func, "tempfile", {function}) and len(e.args) < 3
                and not any(isinstance(a, ast.Starred) for a in e.args)
                and all(k.arg is not None and k.arg != "dir" for k in e.keywords))

    def path(self, e: ast.expr) -> bool:
        """Whether `e` is a path under a directory the code made (the class's rule)."""
        if self.dynamic:
            return False
        if isinstance(e, ast.Name):
            return isinstance(e.ctx, ast.Load) and self._name(e)
        if isinstance(e, ast.Call):
            if self._made(e, _TEMP_CALL):
                return True
            wraps = (self._of(e.func, "pathlib", _PATH_CLASSES)
                     or (isinstance(e.func, ast.Name) and e.func.id == "str" and self.str_free))
            return (wraps and len(e.args) == 1 and not e.keywords and not isinstance(e.args[0], ast.Starred)
                    and self.path(e.args[0]))
        if isinstance(e, ast.BinOp) and isinstance(e.op, ast.Div):
            r = e.right
            return (isinstance(r, ast.Constant) and isinstance(r.value, str) and not r.value.startswith("/")
                    and ".." not in r.value.split("/") and self.path(e.left))
        return False

    def _name(self, e: ast.Name) -> bool:
        key = (id(self.flow.resolve(e, e.id)), e.id)
        if key not in self._names:
            # A name bound through itself is none while it is read: the answer can only narrow.
            self._names[key] = False
            binds = self.binds.get(key, [])
            self._names[key] = bool(binds) and all(self._binds(b) for b in binds)
        return self._names[key]

    def _binds(self, node: ast.AST) -> bool:
        """Whether a binding of a name binds it to such a path: a `with`'s target, or the one
        target of an assignment of one."""
        if isinstance(node, ast.arg):
            return self._passed(node)
        if not isinstance(node, ast.Name):
            return False
        p = self.parents.get(id(node))
        if isinstance(p, ast.withitem):
            return p.optional_vars is node and self._made(p.context_expr, _TEMP_WITH)
        if isinstance(p, ast.Assign):
            return len(p.targets) == 1 and p.targets[0] is node and self.path(p.value)
        if isinstance(p, ast.AnnAssign):
            return bool(p.simple) and p.target is node and p.value is not None and self.path(p.value)
        return False

    def _passed(self, param: ast.arg) -> bool:
        """Whether every call of the function `param` is a parameter of passes it such a path, by
        its place or its name. Every call is read only of an undecorated function its definition
        alone binds, in a function's scope, or in the module's where no code outside the module may
        call it (`outside`), and that every name of which calls; any other takes what a caller
        this reader does not see gives it (the tree's root)."""
        args = self.parents.get(id(param))
        fn = self.parents.get(id(args))
        if not isinstance(args, ast.arguments) or not isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef)):
            return False
        if fn.decorator_list:
            return False
        positional = [*args.posonlyargs, *args.args]
        at = next((i for i, p in enumerate(positional) if p is param), None)
        if at is None and not any(p is param for p in args.kwonlyargs):
            return False
        scope = self.flow.resolve(fn, fn.name)
        if isinstance(scope, ast.ClassDef):
            return False
        if scope is self.flow.module and (self.outside is None or fn.name in self.outside):
            return False
        key = (id(scope), fn.name)
        binds = self.binds.get(key, [])
        calls = self.flow.loads.get(key, [])
        if len(binds) != 1 or binds[0] is not fn or not calls:
            return False
        for ref in calls:
            call = self.parents.get(id(ref))
            if (not isinstance(call, ast.Call) or call.func is not ref
                    or any(isinstance(a, ast.Starred) for a in call.args)
                    or any(k.arg is None for k in call.keywords)):
                return False
            value = (call.args[at] if at is not None and at < len(call.args)
                     else next((k.value for k in call.keywords if k.arg == param.arg), None))
            if value is None or not self.path(value):
                return False
        return True


#: Calls that reach a top-level definition by a name no code spells.
_DYNAMIC_CALLS = frozenset({"globals", "vars", "eval", "exec", "__import__"})


def _dynamic(node: ast.AST) -> bool:
    """Whether a node can reach a module's definitions by a computed name: a call of
    `_DYNAMIC_CALLS`, `sys.modules` or a `__dict__`."""
    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name):
        return node.func.id in _DYNAMIC_CALLS
    if isinstance(node, ast.Attribute):
        return node.attr == "__dict__" or (node.attr == "modules" and isinstance(node.value, ast.Name)
                                           and node.value.id == "sys")
    return False


def _bound_names(node: ast.AST) -> list[str]:
    """The names a node binds: an assignment's, a parameter's, an import's, a definition's, a
    `global`'s, an `except ... as`'s, a pattern's."""
    if isinstance(node, ast.Name):
        return [] if isinstance(node.ctx, ast.Load) else [node.id]
    if isinstance(node, ast.arg):
        return [node.arg]
    if isinstance(node, ast.alias):
        return [(node.asname or node.name).split(".")[0]]
    if isinstance(node, (ast.Global, ast.Nonlocal)):
        return list(node.names)
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
        return [node.name]
    if isinstance(node, ast.ExceptHandler):
        return [node.name] if node.name else []
    name = getattr(node, "name", None) if type(node).__name__ in ("MatchAs", "MatchStar") else None
    rest = getattr(node, "rest", None) if type(node).__name__ == "MatchMapping" else None
    return [n for n in (name, rest) if isinstance(n, str)]


#: What the reader asks of a module more than once, by what it is, while some reader holds the
#: module: every run and importer of a text asks its own question of one parse.
_OF_MODULE: weakref.WeakKeyDictionary[ast.Module, dict[str, object]] = weakref.WeakKeyDictionary()


def _of_module(module: ast.Module, what: str, make: Callable[[], object]):
    """What `make` gives of a module, once while the module lives. It must not hold the module
    itself, which this would then hold for good."""
    held = _OF_MODULE.setdefault(module, {})
    if what not in held:
        held[what] = make()
    return held[what]


def _nodes(module: ast.Module) -> list[ast.AST]:
    """Every node of a module, in `ast.walk` order."""
    return [module, *_of_module(module, "nodes", lambda: list(ast.walk(module))[1:])]


#: The types of the nodes `_bound_names` gives a name of.
_BINDERS = tuple(getattr(ast, name) for name in ("Name", "arg", "alias", "Global", "Nonlocal", "FunctionDef",
                                                 "AsyncFunctionDef", "ClassDef", "ExceptHandler", "MatchAs",
                                                 "MatchStar", "MatchMapping") if hasattr(ast, name))


def _binders(module: ast.Module) -> list[tuple[ast.AST, list[str]]]:
    """Each node of a module that binds a name, in `ast.walk` order, with the names."""
    return _of_module(module, "binders", lambda: [(n, names) for n in _nodes(module) if isinstance(n, _BINDERS)
                                                  and (names := _bound_names(n))])


def _binding_counts(module: ast.Module) -> dict[str, int]:
    """How many nodes of a module bind each name."""
    def made() -> dict[str, int]:
        out: dict[str, int] = {}
        for _, names in _binders(module):
            for name in names:
                out[name] = out.get(name, 0) + 1
        return out

    return _of_module(module, "bindings", made)


def _any_dynamic(module: ast.Module) -> bool:
    """Whether a node of a module can reach its definitions by a computed name (`_dynamic`)."""
    return _of_module(module, "dynamic", lambda: any(map(_dynamic, _nodes(module))))


def _module_constants(module: ast.Module) -> dict[str, str]:
    """The names a module binds exactly once, by a top-level assignment of a string literal
    (`PACKAGE = "wz-x"`), with their strings; an argv list that names one spells that word. A
    module that reaches a definition by a computed name (`_dynamic`) has none."""
    once: dict[str, str] = {}
    for stmt in module.body:
        target = (stmt.targets[0] if isinstance(stmt, ast.Assign) and len(stmt.targets) == 1
                  else stmt.target if isinstance(stmt, ast.AnnAssign) else None)
        value = stmt.value if isinstance(stmt, (ast.Assign, ast.AnnAssign)) else None
        if isinstance(target, ast.Name) and isinstance(value, ast.Constant) and isinstance(value.value, str):
            once[target.id] = value.value
    if _any_dynamic(module):
        return {}
    bindings = _binding_counts(module)
    return {name: value for name, value in once.items() if bindings.get(name) == 1}


#: Decorators of the standard library that wrap a function and keep it nowhere but under its own
#: name, so its body runs only where code names it, by module and name.
_WRAPPERS = {"functools": frozenset({"cache", "lru_cache"}), "contextlib": frozenset({"contextmanager"})}


def _wrapper_test(module: ast.Module) -> Callable[[ast.expr], bool]:
    """Whether a decorator of the module is one of `_WRAPPERS` (called or not), read through an
    `import` of its module or a `from` import of it, each bound nowhere else in the module."""
    bindings = _binding_counts(module)
    mods = {a.asname or a.name: a.name for s in module.body if isinstance(s, ast.Import) for a in s.names
            if a.name in _WRAPPERS}
    funcs = {a.asname or a.name for s in module.body if isinstance(s, ast.ImportFrom) and not s.level
             and s.module in _WRAPPERS for a in s.names if a.name in _WRAPPERS[s.module]}
    mods = {k: v for k, v in mods.items() if bindings.get(k) == 1}
    funcs = {f for f in funcs if bindings.get(f) == 1}

    own = {s.name for s in module.body if isinstance(s, ast.FunctionDef) and bindings.get(s.name) == 1 and _only_wraps(s)}

    def test(d: ast.expr) -> bool:
        if isinstance(d, ast.Name) and d.id in own:
            return True
        e = d.func if isinstance(d, ast.Call) else d
        if isinstance(e, ast.Attribute) and isinstance(e.value, ast.Name) and e.value.id in mods:
            return e.attr in _WRAPPERS[mods[e.value.id]]
        return isinstance(e, ast.Name) and e.id in funcs

    return test


def _only_wraps(fn: ast.FunctionDef) -> bool:
    """Whether a decorator a module writes itself only makes a function and gives it back: its one
    parameter, functions decorated by nothing but `wraps` of it, and a return of one of them. Applying it calls neither
    what it decorates nor what it makes, so what it decorates runs where its name is called."""
    a = fn.args
    if fn.decorator_list or len(a.args) != 1 or a.posonlyargs or a.kwonlyargs or a.vararg or a.kwarg or a.defaults:
        return False
    body = fn.body[1:] if ast.get_docstring(fn, clean=False) is not None else fn.body
    made = {s.name for s in body[:-1] if isinstance(s, ast.FunctionDef)}

    def wraps(d: ast.expr) -> bool:
        return (isinstance(d, ast.Call) and _dotted(d.func) in ("functools.wraps", "wraps") and not d.keywords
                and len(d.args) == 1 and isinstance(d.args[0], ast.Name) and d.args[0].id == a.args[0].arg)

    return (bool(made) and len(made) == len(body) - 1 and isinstance(body[-1], ast.Return)
            and isinstance(body[-1].value, ast.Name) and body[-1].value.id in made
            and all(all(map(wraps, s.decorator_list)) and not s.args.defaults and not any(s.args.kw_defaults)
                    for s in body[:-1]))


#: The classes of `pathlib` whose `/` joins a string and reads nothing.
_PATH_CLASSES = frozenset({"Path", "PurePath", "PosixPath", "PurePosixPath", "WindowsPath", "PureWindowsPath"})
#: What a path of `pathlib` returns another path for: methods, and the attribute `parent`
#: (`parents` is read through a subscript).
_PATH_METHODS = frozenset({"resolve", "absolute", "expanduser", "with_name", "with_suffix", "with_stem",
                           "joinpath", "relative_to"})


def _path_names(module: ast.Module, bindings: dict[str, int]) -> set[str]:
    """The names the module binds once, at its top level, to a path of `pathlib`: a class of
    `_PATH_CLASSES` it imports from `pathlib` (or one read off `import pathlib`) called, a method
    of `_PATH_METHODS` of a path, its `parent`, an item of its `parents`, a path `/` a string,
    or another such name bound before it. Each name, and each import it is read through, is bound
    nowhere else in the module, so the value is that path wherever the name is read."""
    classes = {a.asname or a.name for s in module.body if isinstance(s, ast.ImportFrom) and s.module == "pathlib"
               and not s.level for a in s.names if a.name in _PATH_CLASSES}
    classes = {c for c in classes if bindings.get(c) == 1}
    mods = {a.asname or a.name for s in module.body if isinstance(s, ast.Import) for a in s.names
            if a.name == "pathlib"}
    mods = {m for m in mods if bindings.get(m) == 1}
    names: set[str] = set()

    def path(e: ast.expr) -> bool:
        if isinstance(e, ast.Name):
            return e.id in names
        if isinstance(e, ast.Call):
            f = e.func
            if isinstance(f, ast.Name):
                return f.id in classes
            if isinstance(f, ast.Attribute):
                return ((isinstance(f.value, ast.Name) and f.value.id in mods and f.attr in _PATH_CLASSES)
                        or (f.attr in _PATH_METHODS and path(f.value)))
            return False
        if isinstance(e, ast.Attribute):
            return e.attr == "parent" and path(e.value)
        if isinstance(e, ast.Subscript):
            return isinstance(e.value, ast.Attribute) and e.value.attr == "parents" and path(e.value.value)
        if isinstance(e, ast.BinOp):
            # A string on the right: anything else may be an object whose own `__rtruediv__` runs.
            return (isinstance(e.op, ast.Div) and isinstance(e.right, ast.Constant)
                    and isinstance(e.right.value, str) and path(e.left))
        return False

    for stmt in module.body:
        if isinstance(stmt, ast.Assign):
            targets, value = stmt.targets, stmt.value
        elif isinstance(stmt, ast.AnnAssign) and stmt.simple and stmt.value is not None:
            targets, value = [stmt.target], stmt.value
        else:
            continue
        if (len(targets) == 1 and isinstance(targets[0], ast.Name) and bindings.get(targets[0].id) == 1
                and path(value)):
            names.add(targets[0].id)
    return names


def _is_main_guard(stmt: ast.stmt) -> bool:
    """`if __name__ == "__main__":`, whose body an import does not run."""
    test = stmt.test if isinstance(stmt, ast.If) else None
    return (isinstance(test, ast.Compare) and isinstance(test.left, ast.Name) and test.left.id == "__name__"
            and len(test.ops) == 1 and isinstance(test.ops[0], ast.Eq) and len(test.comparators) == 1
            and isinstance(test.comparators[0], ast.Constant) and test.comparators[0].value == "__main__")


#: Builtins whose call on inert arguments builds a container and runs no code of the tree.
_INERT_BUILDERS = frozenset({"dict", "frozenset", "list", "set", "tuple"})


#: `_inert_bindings` of each module some reader still holds.
_INERT: weakref.WeakKeyDictionary[ast.Module, dict[str, list[ast.stmt]]] = weakref.WeakKeyDictionary()


def _inert_bindings(module: ast.Module) -> dict[str, list[ast.stmt]]:
    """`_read_inert_bindings` of a module, once while the module lives."""
    if module not in _INERT:
        _INERT[module] = _read_inert_bindings(module)
    return _INERT[module]


def _read_inert_bindings(module: ast.Module) -> dict[str, list[ast.stmt]]:
    """The module's top-level assignments of an inert value to plain names, by the names they bind.

    A value is inert when evaluating it runs no code of the tree and opens nothing: a literal, a
    name, a name of a module the text imports (`mod.name`: a module whose `__getattr__` that runs is
    read whole, `_lib_reached`), a lambda, which runs where it is called, a tuple, list, set or dict
    of inert values, and a call, on inert arguments, of a builtin
    of `_INERT_BUILDERS` or of a record class of the module (a class whose one base is the
    `NamedTuple` of `typing`, which refuses a `__new__` or an `__init__` of its own), and a
    path of `pathlib` the module binds a name to (`_path_names`), joined with a string or taken
    its `parent` or an item of its `parents` (`ROOT / "crates"`), which is pathlib's code. Where a
    value is hashed or iterated (a set's member, a dict's key, a builtin's argument) a name is not
    inert: its object's own methods would run. A builtin, `NamedTuple` or a record class the
    module binds more than once is not one of these. What an inert value's strings name is read
    only by code that names what it binds (`_lib_reached`): a table of evidence rows lends a lane
    that calls one parser of the module none of the files the rows cite."""
    bindings = _binding_counts(module)
    typed = bindings.get("NamedTuple") == 1 and any(
        isinstance(s, ast.ImportFrom) and s.module == "typing" and not s.level
        and any(a.name == "NamedTuple" and a.asname is None for a in s.names) for s in module.body)
    records = {s.name for s in module.body
               if typed and isinstance(s, ast.ClassDef) and not s.decorator_list and not s.keywords
               and len(s.bases) == 1 and isinstance(s.bases[0], ast.Name) and s.bases[0].id == "NamedTuple"
               and bindings.get(s.name) == 1}
    builders = {b for b in _INERT_BUILDERS if b not in bindings}
    paths = _path_names(module, bindings)
    modules = {name for s in module.body if isinstance(s, ast.Import) for a in s.names
               if bindings.get(name := (a.asname or a.name).split(".")[0]) == 1}

    def joined(e: ast.expr) -> bool:
        # A path of pathlib from a name of `paths` by `/` a string, `.parent` and `.parents[n]`:
        # pathlib's own code, which opens nothing.
        if isinstance(e, ast.Name):
            return e.id in paths and isinstance(e.ctx, ast.Load)
        if isinstance(e, ast.Attribute):
            return e.attr == "parent" and joined(e.value)
        if isinstance(e, ast.Subscript):
            return (isinstance(e.value, ast.Attribute) and e.value.attr == "parents" and isinstance(e.slice, ast.Constant)
                    and isinstance(e.slice.value, int) and joined(e.value.value))
        return (isinstance(e, ast.BinOp) and isinstance(e.op, ast.Div) and isinstance(e.right, ast.Constant)
                and isinstance(e.right.value, str) and joined(e.left))

    def inert(e: ast.expr, stored: bool) -> bool:
        if isinstance(e, ast.Constant):
            return True
        if isinstance(e, ast.Attribute) and isinstance(e.value, ast.Name) and e.value.id in modules:
            return stored
        if isinstance(e, ast.Lambda):
            return all(d is None or inert(d, stored) for d in (*e.args.defaults, *e.args.kw_defaults))
        if isinstance(e, (ast.BinOp, ast.Attribute, ast.Subscript)):
            return joined(e)
        if isinstance(e, ast.Name):
            return stored and isinstance(e.ctx, ast.Load)
        if isinstance(e, (ast.Tuple, ast.List)):
            return all(not isinstance(x, ast.Starred) and inert(x, stored) for x in e.elts)
        if isinstance(e, ast.Set):
            return all(not isinstance(x, ast.Starred) and inert(x, False) for x in e.elts)
        if isinstance(e, ast.Dict):
            return (all(k is not None and inert(k, False) for k in e.keys)
                    and all(inert(v, stored) for v in e.values))
        if isinstance(e, ast.Call) and isinstance(e.func, ast.Name):
            if e.func.id in records:
                inner = stored
            elif e.func.id in builders:
                inner = False
            else:
                return False
            return (all(not isinstance(a, ast.Starred) and inert(a, inner) for a in e.args)
                    and all(k.arg is not None and inert(k.value, inner) for k in e.keywords))
        return False

    out: dict[str, list[ast.stmt]] = {}
    for stmt in module.body:
        if isinstance(stmt, ast.Assign):
            targets, value = stmt.targets, stmt.value
        elif isinstance(stmt, ast.AnnAssign) and stmt.simple and stmt.value is not None:
            targets, value = [stmt.target], stmt.value
        else:
            continue
        if all(isinstance(t, ast.Name) for t in targets) and inert(value, True):
            for t in targets:
                out.setdefault(t.id, []).append(stmt)
    return out


#: `_own_names` of each module some reader still holds.
_OWN: "weakref.WeakKeyDictionary[ast.Module, frozenset[int]]" = weakref.WeakKeyDictionary()
_COMPREHENSIONS = (ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)
_FUNCTIONS = (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)


def _bound_by(body: list[ast.AST]) -> tuple[set[str], set[str]]:
    """The names the statements of a scope bind there, and those they declare `global`: not what a
    function, a class or a comprehension in them binds in its own, but a `:=` in a comprehension."""
    bound: set[str] = set()
    declared: set[str] = set()
    stack: list[tuple[ast.AST, bool]] = [(n, False) for n in body]
    while stack:
        node, inner = stack.pop()
        if isinstance(node, ast.NamedExpr):
            bound.add(node.target.id)
        elif isinstance(node, ast.Name) and not inner and not isinstance(node.ctx, ast.Load):
            bound.add(node.id)
        elif isinstance(node, ast.Global):
            declared.update(node.names)
        elif isinstance(node, (ast.Import, ast.ImportFrom)):
            bound.update(a.asname or a.name.split(".")[0] for a in node.names)
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            bound.add(node.name)
            continue
        elif isinstance(node, ast.Lambda):
            continue
        elif isinstance(node, (ast.ExceptHandler, ast.MatchAs, ast.MatchStar)) and node.name:
            bound.add(node.name)
        elif isinstance(node, ast.MatchMapping) and node.rest:
            bound.add(node.rest)
        inner = inner or isinstance(node, _COMPREHENSIONS)
        stack.extend((c, inner) for c in ast.iter_child_nodes(node))
    return bound - declared, declared


def _own_names(module: ast.Module) -> frozenset[int]:
    """The ids of the names in a module that a function, a lambda or a comprehension around them
    binds, once while the module lives: none of them is the module's name of the same spelling, as
    the compiler decides it. A name whose scope this does not decide (a type parameter, a `:=` in a
    default) is left out, and so read as the module's."""
    if module in _OWN:
        return _OWN[module]
    own: set[int] = set()
    # (a node, the names bound around it, those a function in it sees: a class's body binds names
    # no function of it sees, and may read one it binds from the module).
    stack: list[tuple[ast.AST, frozenset[str], frozenset[str]]] = [(s, frozenset(), frozenset()) for s in module.body]
    while stack:
        node, here, seen = stack.pop()
        if isinstance(node, ast.Name):
            if node.id in here:
                own.add(id(node))
        elif isinstance(node, _FUNCTIONS):
            a = node.args
            args = [*a.posonlyargs, *a.args, *a.kwonlyargs, *(x for x in (a.vararg, a.kwarg) if x)]
            body = [node.body] if isinstance(node, ast.Lambda) else node.body
            bound, declared = _bound_by(body)
            within = (seen - declared) | bound | {x.arg for x in args}
            stack.extend((b, within, within) for b in body)
            outside = [*a.defaults, *(d for d in a.kw_defaults if d), *(x.annotation for x in args if x.annotation)]
            if not isinstance(node, ast.Lambda):
                outside += [*node.decorator_list, *([node.returns] if node.returns else [])]
            stack.extend((x, here, seen) for x in outside)
        elif isinstance(node, ast.ClassDef):
            bound, declared = _bound_by(node.body)
            stack.extend((b, here - bound - declared, seen) for b in node.body)
            stack.extend((x, here, seen) for x in [*node.decorator_list, *node.bases, *(k.value for k in node.keywords)])
        elif isinstance(node, _COMPREHENSIONS):
            targets = {n.id for g in node.generators for n in ast.walk(g.target)
                       if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store)}
            within = seen | targets
            # The first iterable is evaluated around the comprehension, the rest of it inside.
            stack.append((node.generators[0].iter, here, seen))
            stack.extend((c, within, within) for g in node.generators for c in [g.target, *g.ifs])
            stack.extend((g.iter, within, within) for g in node.generators[1:])
            made = [node.key, node.value] if isinstance(node, ast.DictComp) else [node.elt]
            stack.extend((c, within, within) for c in made)
        else:
            stack.extend((c, here, seen) for c in ast.iter_child_nodes(node))
    _OWN[module] = frozenset(own)
    return _OWN[module]


def _postpones_annotations(module: ast.Module) -> bool:
    """Whether the module imports `annotations` from `__future__`: its annotations stay strings,
    so loading it evaluates none and names nothing they spell."""
    return any(isinstance(s, ast.ImportFrom) and s.module == "__future__"
               and any(a.name == "annotations" for a in s.names) for s in module.body)


def _lib_reached(module: ast.Module, used: frozenset[str], lines: list[str]) -> list[ast.AST] | None:
    """The nodes importing the module runs when its importers use its top-level names `used`,
    parents before their children: its top-level statements but the body of its `__main__`
    guard, the inert values no reached node names (`_inert_bindings`) and the annotations of a
    module that postpones them (`_postpones_annotations`), what loading it
    evaluates of its definitions (decorators, defaults, base classes, a class's own statements),
    the body of every function a decorator other than a wrapper of `_WRAPPERS` decorates (the
    decorator may keep it), and the body of every top-level definition and inert value `used`
    or a reached node names, transitively.
    None, the whole text, when the module defines `__getattr__`, or a reached node reaches a
    definition by a computed name (`_dynamic`) or starts the module as a program (`__file__`
    on a line that starts one)."""
    defs: dict[str, list[ast.stmt]] = {}
    for stmt in module.body:
        if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            defs.setdefault(stmt.name, []).append(stmt)
    if "__getattr__" in defs:
        return None
    wrapper = _wrapper_test(module)
    values = _inert_bindings(module)
    deferred = {id(s) for stmts in values.values() for s in stmts}
    postponed = _postpones_annotations(module)
    roots: list[ast.AST] = []
    named: set[str] = set()

    def enter(name: str) -> None:
        if name in named or (name not in defs and name not in values):
            return
        named.add(name)
        for d in defs.get(name, ()):
            if isinstance(d, ast.ClassDef):
                roots.extend(s for s in d.body if isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef)))
            else:
                roots.extend(d.body)
        roots.extend(s.value for s in values.get(name, ()) if s.value is not None)

    for stmt in module.body:
        if isinstance(stmt, ast.ClassDef):
            roots.extend([*stmt.decorator_list, *stmt.bases, *(k.value for k in stmt.keywords)])
            roots.extend(s for s in stmt.body if not isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef)))
        elif isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef)):
            roots.extend([*stmt.decorator_list, *stmt.args.defaults, *(d for d in stmt.args.kw_defaults if d)])
            if not all(wrapper(d) for d in stmt.decorator_list):
                enter(stmt.name)
        elif _is_main_guard(stmt):
            roots.append(stmt.test)
            roots.extend(stmt.orelse)
        elif id(stmt) in deferred:
            # Loading the module evaluates an annotation (unless it postpones them) and the
            # inert value, which reads nothing; the value's strings wait for a reader.
            if isinstance(stmt, ast.AnnAssign) and not postponed:
                roots.append(stmt.annotation)
        elif isinstance(stmt, ast.AnnAssign) and postponed:
            roots.extend(x for x in (stmt.target, stmt.value) if x is not None)
        else:
            roots.append(stmt)
    for name in sorted(used):
        enter(name)
    own = _own_names(module)
    out: list[ast.AST] = []
    while roots:
        node = roots.pop()
        out.append(node)
        if _dynamic(node):
            return None
        if isinstance(node, ast.Name):
            n = getattr(node, "lineno", 0)
            if node.id == "__file__" and 0 < n <= len(lines) and _PY_SPAWN.search(lines[n - 1]):
                return None
            # A name bound (a class's field, a rebinding) is not what it is bound to anew.
            if id(node) not in own and isinstance(node.ctx, ast.Load):
                enter(node.id)
        roots.extend(ast.iter_child_nodes(node))
    return out


class _PyText(NamedTuple):
    """What `python_refs` reads of a python text whatever its call sites and importers reach."""

    module: ast.Module
    lines: list[str]
    #: `_module_constants`
    consts: dict[str, str]
    #: the ids of the docstrings and bare string statements, which name nothing
    bare: frozenset[int]
    #: every node, in `ast.walk` order
    nodes: list[ast.AST]
    #: the node each node is a child of, by the child's id
    parents: dict[int, ast.AST]
    #: the nodes its runs and importers reach, by the question (`_lib_reached_of`, `_py_reached_of`):
    #: what reads them compares them with `nodes` by identity, so they are this parse's
    reached: dict[tuple[str, frozenset[str]], list[ast.AST] | None]
    #: what every question reads of it alike (`_flow_of`, `_read_names`)
    shared: dict[str, object]


#: The parses of the python texts read last, up to `_PARSED_CHARS` characters of text. A parse
#: takes some 200 times its text, and what is read of it is kept in the store (`TEXTS_STORE`),
#: so it is held while one text is read and not for the life of the process.
_PARSED_CHARS = 1 << 20
_PARSED = git_tree.Bounded(_PARSED_CHARS, lambda text, _parsed: len(text))


def _py_text(text: str) -> _PyText | None:
    """The parse of a python text and what of it no call site changes; None when it does not
    parse."""
    return _PARSED.take(text, lambda: _parse_py(text))


def _parse_py(text: str) -> _PyText | None:
    try:
        module = ast.parse(text)
    except (SyntaxError, ValueError):
        return None
    nodes = _nodes(module)
    bare = frozenset(id(n.value) for n in nodes if isinstance(n, ast.Expr) and isinstance(n.value, ast.Constant)
                     and isinstance(n.value.value, str))
    parents = {id(child): node for node in nodes for child in ast.iter_child_nodes(node)}
    return _PyText(module, text.splitlines(), _module_constants(module), bare, nodes, parents, {}, {})


def _flow_of(parsed: _PyText) -> _Flow:
    """The `_Flow` of a parse."""
    if "flow" not in parsed.shared:
        parsed.shared["flow"] = _Flow(parsed.nodes, parsed.parents)
    return parsed.shared["flow"]


#: What a value of the environment is read by: a method of `os.environ` given its name.
_ENVIRON_GETS = frozenset({"get", "pop", "setdefault"})
#: What writes the environment and reads none of it.
_ENVIRON_WRITES = frozenset({"update", "clear", "__setitem__", "__delitem__"})


def _environ_reads(nodes: list[ast.AST], parents: dict[int, ast.AST], consts: dict[str, str]) -> list[str]:
    """Each read of this process's environment in `nodes` that a program's key does not hold
    (`_PROGRAM_ENVIRON`): a variable named by a constant of another name, one named by no
    constant, or the whole environment (`dict(os.environ)`, `os.environ` passed or iterated).
    What the code does with a value it is handed is not read, so a whole environment handed on is
    a read of all of it."""
    def name_of(node: ast.AST | None) -> str | None:
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            return node.value
        if isinstance(node, ast.Name):
            return consts.get(node.id)
        return None

    def said(name: str | None, node: ast.AST) -> str | None:
        if name is not None and not _unkeyed_variable(name):
            return None
        what = "a variable no constant names" if name is None else name
        return f"reads {what} of the environment (line {getattr(node, 'lineno', 0)})"

    out: list[str] = []
    for node in nodes:
        if (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and node.func.attr == "getenv"
                and isinstance(node.func.value, ast.Name) and node.func.value.id == "os"):
            got = said(name_of(node.args[0] if node.args else None), node)
        elif (isinstance(node, ast.Attribute) and node.attr == "environ" and isinstance(node.ctx, ast.Load)
              and isinstance(node.value, ast.Name) and node.value.id == "os"):
            # `(os.environ if env is None else env).get(NAME)` reads NAME of the environment.
            here = node
            parent = parents.get(id(here))
            while isinstance(parent, (ast.IfExp, ast.BoolOp)) and here is not getattr(parent, "test", None):
                here, parent = parent, parents.get(id(parent))
            if isinstance(parent, ast.Attribute) and parent.value is here and parent.attr in _ENVIRON_WRITES:
                got = None
            elif isinstance(parent, ast.Attribute) and parent.value is here and parent.attr in _ENVIRON_GETS:
                call = parents.get(id(parent))
                first = call.args[0] if isinstance(call, ast.Call) and call.func is parent and call.args else None
                got = said(name_of(first), node)
            elif isinstance(parent, ast.Subscript) and parent.value is here:
                got = None if not isinstance(parent.ctx, ast.Load) else said(name_of(parent.slice), node)
            elif (isinstance(parent, ast.Compare) and len(parent.ops) == 1 and isinstance(parent.ops[0], (ast.In, ast.NotIn))
                  and parent.comparators[0] is here):
                got = said(name_of(parent.left), node)
            else:
                got = f"reads the whole environment (line {node.lineno})"
        else:
            continue
        if got is not None:
            out.append(got)
    return out


#: Where `python_refs`, `py_options` and `_reached_code` keep what they read of a text, one file per text and
#: question, under the reader's version: what they read is the text's syntax alone, so a text read
#: at one commit reads alike at every other, and a plan whose analyses the store cannot carry (a
#: manifest moved) parses only the texts no plan read before. None keeps them in this process
#: only. In the clone's plan store (`plan_store.py`).
TEXTS_STORE: Path | None = plan_store.store("lane-digest/texts")


def _words_key(words: frozenset[str] | None) -> str:
    # No set and the empty set ask two questions.
    return "-" if words is None else "=" + ",".join(sorted(words))


def _text_file(kind: str, text: str, *words: frozenset[str] | None) -> Path | None:
    if TEXTS_STORE is None:
        return None
    blob = hashlib.sha256(text.encode("utf-8", "surrogateescape")).hexdigest()
    name = hashlib.sha256("\0".join((kind, blob, *map(_words_key, words))).encode()).hexdigest()
    return TEXTS_STORE / _reader_version()[:16] / name[:2] / f"{name}.json"


def _kept_text(path: Path | None, make, dump, load):
    """What `make` reads of a text, read back from `path` (`_text_file`) when a plan kept it
    there, else made and kept; a file that does not read back as one is made again."""
    if path is not None:
        try:
            got = load(json.loads(plan_store.read_text(path))["result"])
        except FileNotFoundError:
            pass
        except (OSError, ValueError, KeyError, TypeError, AttributeError, IndexError):
            COUNTS["unreadable"] += 1
        else:
            COUNTS["texts read"] += 1
            return got
    value = make()
    COUNTS["texts made"] += 1
    if path is not None:
        try:
            plan_store.write_text(path, json.dumps({"result": dump(value)}, sort_keys=True))
        except OSError:
            # Kept to save work; a run that cannot keep it parses the text itself next time.
            COUNTS["unwritten"] += 1
    return value


def _conds_doc(conds: frozenset) -> list:
    return sorted([list(c) for c in conds], key=json.dumps)


def _conds_of(doc: list) -> frozenset:
    return frozenset(tuple(c) for c in doc)


def _refs_doc(refs: PyRefs | None) -> dict | None:
    if refs is None:
        return None
    return {"imports": refs.imports, "found": [[p, r] for p, r in refs.found],
            "cargo": [[sub, None if words is None else list(words)] for sub, words in refs.cargo],
            "runs_lane": refs.runs_lane,
            "uses": {mod: None if names is None else sorted(names) for mod, names in refs.uses.items()},
            "environ": list(refs.environ),
            "unread": [[p, r, _conds_doc(c)] for p, r, c in refs.unread],
            "imports_read": [[m, n, r, _conds_doc(c)] for m, n, r, c in refs.imports_read],
            "params": [[f, i, n, r, _conds_doc(c)] for f, i, n, r, c in refs.params],
            "searched": list(refs.searched)}


def _refs_of(doc: dict | None) -> PyRefs | None:
    if doc is None:
        return None
    return PyRefs([str(m) for m in doc["imports"]], [(str(p), bool(r)) for p, r in doc["found"]],
                  [(str(sub), None if words is None else tuple(map(str, words))) for sub, words in doc["cargo"]],
                  bool(doc["runs_lane"]),
                  {str(mod): None if names is None else frozenset(map(str, names)) for mod, names in doc["uses"].items()},
                  tuple(map(str, doc["environ"])),
                  tuple((str(p), bool(r), _conds_of(c)) for p, r, c in doc["unread"]),
                  tuple((str(m), str(n), bool(r), _conds_of(c)) for m, n, r, c in doc["imports_read"]),
                  tuple((str(f), i, str(n), bool(r), _conds_of(c)) for f, i, n, r, c in doc["params"]),
                  tuple(map(str, doc["searched"])))


#: A condition under which a value a module holds is read from the tree, decided by other texts
#: (`_Reads`): ("export", name), the module's importers read what its top-level `name` holds or
#: returns; ("call", module, function, slot), `function` of the imported `module` reads what its
#: parameter at `slot` (a position, or a keyword's name) is given.
Cond = tuple
#: The value is read: a call that may open, list, stat, run or keep it was reached.
_READ = "read"
#: Builtins that read nothing and give a value that may hold what they are given.
_PURE_BUILTINS = frozenset({
    "len", "sorted", "set", "frozenset", "list", "tuple", "dict", "str", "repr", "print", "any", "all",
    "isinstance", "issubclass", "min", "max", "sum", "enumerate", "zip", "reversed", "bool", "int",
    "float", "hash", "id", "type", "range", "abs", "round", "format", "iter", "next", "ord", "chr",
    "ascii", "divmod", "bytes", "bytearray", "slice", "object", "super", "callable", "hex", "oct",
    "bin", "pow", "complex", "memoryview"})
#: The standard modules whose functions read no file: what they give may hold what they are given.
#: A module named here with None has every attribute so; another lists its own.
_PURE_MODULES: dict[str, frozenset[str] | None] = {
    "re": None, "json": None, "tomllib": None, "fnmatch": None, "shlex": None, "textwrap": None,
    "hashlib": None, "difflib": None, "string": None, "itertools": None, "collections": None,
    "dataclasses": None, "typing": None, "math": None, "operator": None, "base64": None,
    "binascii": None, "struct": None, "ast": None, "enum": None, "copy": None, "html": None,
    "unicodedata": None, "decimal": None, "fractions": None, "statistics": None, "bisect": None,
    "heapq": None, "types": None, "warnings": None, "argparse": None, "datetime": None,
    "posixpath": frozenset({"join", "normpath", "basename", "dirname", "splitext", "split", "relpath",
                            "commonpath", "commonprefix", "isabs", "normcase"}),
    "os.path": frozenset({"join", "normpath", "basename", "dirname", "splitext", "split", "relpath",
                          "commonpath", "commonprefix", "isabs", "normcase"}),
    "pathlib": frozenset({"Path", "PurePath", "PurePosixPath", "PosixPath", "PureWindowsPath"}),
    "functools": frozenset({"reduce", "cmp_to_key", "total_ordering", "lru_cache", "cache", "wraps"}),
    "sys": frozenset({"exit", "intern", "getsizeof"}),
}
#: What `re` runs a pattern with and gives no pattern back: the pattern ends there, and what it
#: matched is the searched text's.
_PATTERN_CALLS = frozenset({"findall", "finditer", "fullmatch", "match", "search", "split", "sub", "subn"})
#: Methods that read nothing of a file, called on a value or given one: a string's, a path's
#: pure part, a match's or a pattern's, a container's that gives a value. What they give may hold
#: the value.
_PURE_METHODS = frozenset({
    "as_posix", "relative_to", "with_suffix", "with_name", "with_stem", "joinpath", "is_absolute",
    "is_relative_to", "match", "format", "format_map", "replace", "strip", "lstrip", "rstrip", "split",
    "rsplit", "splitlines", "startswith", "endswith", "lower", "upper", "casefold", "title",
    "capitalize", "join", "encode", "decode", "partition", "rpartition", "count", "find", "rfind",
    "index", "rindex", "removeprefix", "removesuffix", "zfill", "ljust", "rjust", "center",
    "expandtabs", "isdigit", "isalpha", "isalnum", "isspace", "isidentifier", "islower", "isupper",
    "translate", "swapcase", "group", "groups", "groupdict", "start", "end", "span", "fullmatch",
    "search", "findall", "finditer", "sub", "subn", "copy", "keys", "values", "items", "get", "pop",
    "__str__", "__fspath__", "__repr__"})
#: The endings of the names of the builtin exceptions, which keep what they are given as their
#: arguments: an exception is raised and said, its arguments read by nothing.
_EXCEPTION_ENDINGS = ("Error", "Exception", "Exit", "Warning")
#: Methods that keep what they are given in the container they are called on.
_KEEPS = frozenset({"append", "add", "extend", "insert", "update", "appendleft", "setdefault", "extendleft"})
#: Decorators that hand what the function they decorate returns to its callers alone.
_KEEPING_DECORATORS = frozenset({"lru_cache", "cache", "staticmethod", "wraps"})
#: How many nodes one value is followed through before it is taken to be read.
_READS_STEPS = 4000


def _dotted(node: ast.AST) -> str:
    """A name or a chain of attributes as it is spelled (`os.path.join`); "" for anything else."""
    if isinstance(node, ast.Name):
        return node.id
    if isinstance(node, ast.Attribute):
        head = _dotted(node.value)
        return f"{head}.{node.attr}" if head else ""
    return ""


#: The file of a text itself, as `_Reads._place` says a path from its directory: no path's normal form.
_OWN_FILE = ""
#: How deep `_place` reads an expression and the names it is made of, one bound to itself among them.
_PLACE_DEPTH = 32


class _ReadNames(NamedTuple):
    """What each name of a text is, by the scope that holds it and the name: what every question
    asked of the text (`_Reads`) reads alike."""
    defs: dict[tuple[int, str], list[ast.AST]]
    modules: dict[tuple[int, str], str]
    imported: dict[tuple[int, str], tuple[str, str]]
    #: the names bound once, to a pattern
    regexes: frozenset[tuple[int, str]]
    #: every name bound
    bound: frozenset[tuple[int, str]]


def _read_names(parsed: _PyText, flow: _Flow) -> _ReadNames:
    """The `_ReadNames` of a parse."""
    if "names" in parsed.shared:
        return parsed.shared["names"]
    out = _ReadNames({}, {}, {}, frozenset(), frozenset())
    regexes: set[tuple[int, str]] = set()
    bindings: dict[tuple[int, str], int] = {}
    for node, names in _binders(parsed.module):
        for name in names:
            here = id(flow.scope(node)), name
            bindings[here] = bindings.get(here, 0) + 1
    for node in parsed.nodes:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            out.defs.setdefault((id(flow.scope(node)), node.name), []).append(node)
        elif isinstance(node, ast.Import):
            for alias in node.names:
                out.modules[(id(flow.scope(node)), (alias.asname or alias.name).split(".")[0])] = (
                    alias.name if alias.asname else alias.name.split(".")[0])
        elif isinstance(node, ast.ImportFrom) and node.module and not node.level:
            for alias in node.names:
                out.imported[(id(flow.scope(node)), alias.asname or alias.name)] = (node.module, alias.name)
        elif (isinstance(node, ast.Assign) and len(node.targets) == 1 and isinstance(node.targets[0], ast.Name)
              and isinstance(node.value, ast.Call) and _dotted(node.value.func) == "re.compile"):
            regexes.add((id(flow.scope(node)), node.targets[0].id))
    got = parsed.shared["names"] = out._replace(regexes=frozenset(k for k in regexes if bindings.get(k) == 1),
                                                bound=frozenset(bindings))
    return got


class _Reads:
    """Whether a value a text holds (a path it spells) is read from the tree: whether it can reach
    a call that may open, list, stat, run or keep it, read by its syntax and the scopes of its
    names (`_Flow`). A value flows through what holds it (a name bound to it, a container, a
    string or path made of it, an argument of a function of the text to that parameter's loads, a
    return to the calls of its function) and ends, read by nothing, in a comparison, a test, a
    print, a raise, a directory put on `sys.path` that the text says from its own place
    (`searched`), or a call of a pure builtin (`_PURE_BUILTINS`), standard function
    (`_PURE_MODULES`) or method (`_PURE_METHODS`) whose value it ends in the same way. What
    this text cannot follow (a call of a parameter, a value kept in an attribute, another method)
    is a read. Where the text is a module its importers use, a value its top-level names hold or
    its functions return is theirs to read (("export", name)), and one a function of another
    module is given is that function's (("call", ...)): the planner decides those once every text
    is read (`_resolve_reads`)."""

    def __init__(self, parsed: _PyText, reached: list[ast.AST] | None, outside: frozenset[str] | None,
                 flow: _Flow) -> None:
        self.parsed = parsed
        self.parents = parsed.parents
        self.flow = flow
        self.module = parsed.module
        self.reached = None if reached is None else {id(n) for n in reached}
        self.outside = outside
        self.defs, self.modules, self.imported, self.regexes, self.bound = _read_names(parsed, flow)
        self._memo: dict[int, tuple[bool, frozenset]] = {}

    def _in(self, node: ast.AST) -> bool:
        return self.reached is None or id(node) in self.reached

    def reached_node(self, node: ast.AST) -> bool:
        """Whether a run, or the importers, reach `node`."""
        return self._in(node)

    def _loads(self, at: ast.AST, name: str) -> list:
        return [n for n in self.flow.loads.get((id(self.flow.resolve(at, name)), name), ()) if self._in(n)]

    def ends(self, start: ast.AST) -> tuple[bool, frozenset]:
        """Whether the value of `start` is read, and if not, the conditions under which it is."""
        got = self._memo.get(id(start))
        if got is not None:
            return got
        todo = [start]
        seen: set[int] = set()
        conds: set = set()
        read = False
        while todo and not read:
            x = todo.pop()
            if id(x) in seen:
                continue
            seen.add(id(x))
            if len(seen) > _READS_STEPS:
                read = True
                break
            for nxt in self._next(x, self.parents.get(id(x))):
                if nxt is _READ:
                    read = True
                    break
                if isinstance(nxt, tuple):
                    conds.add(nxt)
                else:
                    todo.append(nxt)
        got = (read, frozenset() if read else frozenset(conds))
        self._memo[id(start)] = got
        return got

    def _next(self, x: ast.AST, p: ast.AST | None) -> list:
        if p is None:
            return [_READ]
        if isinstance(p, ast.keyword):
            call = self.parents.get(id(p))
            if not isinstance(call, ast.Call) or p.arg is None:
                return [_READ]
            return self._argument(call, p.arg)
        if isinstance(p, ast.Call):
            if x is p.func:
                return []
            if isinstance(x, ast.Starred):
                return self._argument(p, None)
            return self._argument(p, next((i for i, a in enumerate(p.args) if a is x), None))
        if isinstance(p, ast.Starred):
            return [p]
        if isinstance(p, ast.Attribute):
            call = self.parents.get(id(p))
            if isinstance(call, ast.Call) and call.func is p:
                return [call] if p.attr in _PURE_METHODS else [_READ]
            return [p]
        if isinstance(p, (ast.BinOp, ast.BoolOp, ast.JoinedStr, ast.FormattedValue, ast.List, ast.Tuple,
                          ast.Set, ast.Dict, ast.ListComp, ast.SetComp, ast.GeneratorExp, ast.DictComp)):
            return [p]
        if isinstance(p, ast.IfExp):
            return [] if x is p.test else [p]
        if isinstance(p, ast.Subscript):
            return [p] if x is p.value else []
        if isinstance(p, (ast.Compare, ast.UnaryOp, ast.Expr, ast.If, ast.While, ast.Assert, ast.Raise,
                          ast.Slice)):
            return []
        if isinstance(p, (ast.comprehension, ast.For, ast.AsyncFor)):
            return self._stored(p.target) if x is p.iter else []
        if isinstance(p, ast.NamedExpr):
            return [p, *self._stored(p.target)]
        if isinstance(p, (ast.Assign, ast.AnnAssign, ast.AugAssign)):
            if x is not p.value:
                return []
            out: list = []
            for target in (p.targets if isinstance(p, ast.Assign) else [p.target]):
                out.extend(self._stored(target))
            return out
        if isinstance(p, ast.Return):
            return self._returned(p)
        if isinstance(p, ast.arguments):
            return self._default(x, p)
        return [_READ]

    def _default(self, x: ast.AST, args: ast.arguments) -> list:
        """The loads of the parameter whose default `x` is."""
        fn = self.parents.get(id(args))
        positional = [*args.posonlyargs, *args.args]
        arg = next((a for a, d in zip(positional[len(positional) - len(args.defaults):], args.defaults) if d is x),
                   None)
        if arg is None:
            arg = next((a for a, d in zip(args.kwonlyargs, args.kw_defaults) if d is x), None)
        if arg is None or fn is None:
            return [_READ]
        return [n for n in self.flow.loads.get((id(fn), arg.arg), ()) if self._in(n)]

    def _stored(self, target: ast.AST) -> list:
        """Where a value bound to `target` goes: the loads of a name, and an export where the
        name is a module's top-level one its importers use; a read where it is kept in an
        attribute."""
        if isinstance(target, (ast.Tuple, ast.List)):
            out: list = []
            for e in target.elts:
                out.extend(self._stored(e.value if isinstance(e, ast.Starred) else e))
            return out
        if isinstance(target, ast.Subscript) and isinstance(target.value, ast.Name):
            return self._loads(target, target.value.id)
        if not isinstance(target, ast.Name):
            return [_READ]
        out = list(self._loads(target, target.id))
        if self.flow.resolve(target, target.id) is self.module:
            if self.outside is None:
                out.append(_READ)
            elif target.id in self.outside:
                out.append(("export", target.id))
        return out

    def _returned(self, ret: ast.Return) -> list:
        """Where what a function returns goes: each reached call of it; a read where it is a
        method, a lambda, decorated, or named other than by a call; an export where it is a
        top-level function its importers use."""
        fn = self.flow.scope(ret)
        if not isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef)):
            return [_READ]
        home = self.flow.scope(fn)
        if isinstance(home, ast.ClassDef):
            return [_READ]
        if any(_dotted(d.func if isinstance(d, ast.Call) else d).rpartition(".")[2] not in _KEEPING_DECORATORS
               for d in fn.decorator_list):
            return [_READ]
        out: list = []
        for load in self.flow.loads.get((id(home), fn.name), ()):
            if not self._in(load):
                continue
            call = self.parents.get(id(load))
            if not (isinstance(call, ast.Call) and call.func is load):
                return [_READ]
            out.append(call)
        if home is self.module:
            if self.outside is None:
                out.append(_READ)
            elif fn.name in self.outside:
                out.append(("export", fn.name))
        return out

    def _argument(self, call: ast.Call, slot: int | str | None) -> list:
        """Where a value given to `call` at `slot` (None: spread among its arguments) goes."""
        func = call.func
        if isinstance(func, ast.Name):
            key = (id(self.flow.resolve(func, func.id)), func.id)
            if key in self.defs:
                out: list = [call]
                for d in self.defs[key]:
                    out.extend(self._parameter(d, slot))
                return out
            if key in self.imported:
                mod, name = self.imported[key]
                return self._module_call(mod, name, slot, call)
            if key not in self.bound and (func.id in _PURE_BUILTINS or func.id.endswith(_EXCEPTION_ENDINGS)):
                return [call]
            return [_READ]
        if isinstance(func, ast.Attribute):
            owner = func.value
            if isinstance(owner, ast.Name):
                key = (id(self.flow.resolve(owner, owner.id)), owner.id)
                if key in self.modules:
                    return self._module_call(self.modules[key], func.attr, slot, call)
                if key in self.regexes:
                    return [call]
                if func.attr in _KEEPS:
                    return self._loads(owner, owner.id)
            dotted = _dotted(owner)
            if dotted == "os.path" and (id(self.flow.resolve(owner, "os")), "os") in self.modules:
                return self._module_call("os.path", func.attr, slot, call)
            if dotted in ("sys.stdout", "sys.stderr"):
                return [call] if func.attr == "write" else [_READ]
            if func.attr in _PURE_METHODS:
                return [call]
            if self.searched(call):
                return []
        return [_READ]

    def searched(self, node: ast.AST) -> list[str]:
        """The directory a call puts on `sys.path`, relative to the text's own; none where the node is no
        such call or what it is given is not said from the text's own place. An import opens the
        modules of it that the text names and nothing else there."""
        if not isinstance(node, ast.Call) or node.keywords:
            return []
        at = {"sys.path.insert": 1, "sys.path.append": 0}.get(_dotted(node.func))
        if at is None or len(node.args) != at + 1 or (id(self.flow.resolve(node, "sys")), "sys") not in self.modules:
            return []
        place = self._place(node.args[at], 0)
        return [] if place in (None, _OWN_FILE) else [place]

    def _place(self, e: ast.AST, depth: int) -> str | None:
        """The path `e` holds, relative to the directory of the text's file, read off `__file__`;
        `_OWN_FILE` for the file itself, None where it is not so said."""
        if depth > _PLACE_DEPTH:
            return None
        if isinstance(e, ast.Name):
            if e.id == "__file__":
                return _OWN_FILE
            stores = [n for n in self.parsed.nodes if isinstance(n, ast.Name) and n.id == e.id and not isinstance(n.ctx, ast.Load)]
            bound = self.parents.get(id(stores[0])) if len(stores) == 1 else None
            if (not isinstance(bound, ast.Assign) or bound.targets != stores or bound not in self.module.body
                    or self.flow.resolve(e, e.id) is not self.module):
                return None
            return self._place(bound.value, depth + 1)
        if isinstance(e, ast.Call) and not e.keywords:
            if isinstance(e.func, ast.Attribute) and e.func.attr in ("resolve", "absolute") and not e.args:
                return self._place(e.func.value, depth + 1)
            if len(e.args) == 1 and _dotted(e.func) in ("str", "Path", "pathlib.Path"):
                return self._place(e.args[0], depth + 1)
            return None
        if isinstance(e, ast.BinOp) and isinstance(e.op, ast.Div):
            left = self._place(e.left, depth + 1)
            if left in (None, _OWN_FILE) or not (isinstance(e.right, ast.Constant) and isinstance(e.right.value, str)):
                return None
            return posixpath.normpath(posixpath.join(left, e.right.value))
        above, of = 0, None
        if isinstance(e, ast.Attribute) and e.attr == "parent":
            above, of = 1, e.value
        elif (isinstance(e, ast.Subscript) and isinstance(e.value, ast.Attribute) and e.value.attr == "parents"
              and isinstance(e.slice, ast.Constant) and type(e.slice.value) is int and e.slice.value >= 0):
            above, of = e.slice.value + 1, e.value.value
        inner = None if of is None else self._place(of, depth + 1)
        if inner is None:
            return None
        if inner == _OWN_FILE:
            inner, above = ".", above - 1
        return posixpath.normpath(posixpath.join(inner, *[".."] * above))

    def _module_call(self, mod: str, name: str, slot: int | str | None, call: ast.Call) -> list:
        """A call of `name` of module `mod`: what a standard pure one gives holds the value; one
        of another module reads it where that function reads its parameter at `slot`."""
        pure = _PURE_MODULES.get(mod, False)
        if mod == "re" and name in _PATTERN_CALLS and slot in (0, "pattern"):
            return []
        if pure is not False:
            return [call] if pure is None or name in pure else [_READ]
        if slot is None:
            return [_READ]
        return [call, ("call", mod.split(".")[0], name, slot)]

    def _exception(self, d: ast.ClassDef, seen: frozenset[int]) -> bool:
        """Whether class `d` keeps what it is given only as an exception's arguments: it defines
        no `__init__`, and each base is a builtin exception (`_EXCEPTION_ENDINGS`, a name the
        text does not bind) or a class of the text that is so."""
        if id(d) in seen or not d.bases or d.keywords or any(
                isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef)) and s.name == "__init__" for s in d.body):
            return False
        for base in d.bases:
            if not isinstance(base, ast.Name):
                return False
            key = (id(self.flow.resolve(base, base.id)), base.id)
            if key in self.defs:
                if not all(isinstance(c, ast.ClassDef) and self._exception(c, seen | {id(d)})
                           for c in self.defs[key]):
                    return False
            elif key in self.bound or not base.id.endswith(_EXCEPTION_ENDINGS):
                return False
        return True

    def _parameter(self, d: ast.AST, slot: int | str | None) -> list:
        """The loads of the parameter of definition `d` a value given at `slot` binds; a read
        where no parameter is that slot's or the value is spread."""
        if isinstance(d, ast.ClassDef):
            init = [s for s in d.body if isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef))
                    and s.name == "__init__"]
            if not init:
                # A class without its own __init__ keeps what it is given (a dataclass, a tuple),
                # but an exception of the text's own keeps it only as its arguments.
                return [] if self._exception(d, frozenset()) else [_READ]
            return self._parameter(init[0], slot + 1 if isinstance(slot, int) else slot)
        if slot is None or not isinstance(d, (ast.FunctionDef, ast.AsyncFunctionDef)):
            return [_READ]
        args = d.args
        positional = [*args.posonlyargs, *args.args]
        if isinstance(slot, int):
            arg = positional[slot] if slot < len(positional) else args.vararg
        else:
            arg = next((a for a in [*args.args, *args.kwonlyargs] if a.arg == slot), None) or args.kwarg
        if arg is None:
            return [_READ]
        return [n for n in self.flow.loads.get((id(d), arg.arg), ()) if self._in(n)]

    def params(self, fn: ast.AST) -> list[tuple[int | None, str, bool, frozenset]]:
        """For each named parameter of a top-level function: its position (None for a keyword-only
        one), its name, whether a value given to it is read, and if not, under what."""
        args = fn.args
        positional = [*args.posonlyargs, *args.args]
        out = []
        for i, a in enumerate([*positional, *args.kwonlyargs]):
            read, conds = False, set()
            for load in self.flow.loads.get((id(fn), a.arg), ()):
                if self._in(load):
                    r, c = self.ends(load)
                    read = read or r
                    conds |= c
            out.append((i if i < len(positional) else None, a.arg, read, frozenset() if read else frozenset(conds)))
        return out

    def imports_read(self, nodes: list[ast.AST]) -> dict[tuple[str, str], tuple[bool, frozenset]]:
        """For each (module, name) of a module of the tree the text uses, whether the value it
        holds or its function returns is read here, and if not, under what. A name of the
        standard library that reads nothing (`_PURE_MODULES`) is not one of them."""
        out: dict[tuple[str, str], tuple[bool, frozenset]] = {}

        def note(mod: str, name: str, use: ast.AST) -> None:
            call = self.parents.get(id(use))
            start = call if isinstance(call, ast.Call) and call.func is use else use
            read, conds = self.ends(start)
            before = out.get((mod, name), (False, frozenset()))
            read = read or before[0]
            out[(mod, name)] = (read, frozenset() if read else before[1] | conds)

        for node in nodes:
            if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and isinstance(node.ctx, ast.Load):
                key = (id(self.flow.resolve(node, node.value.id)), node.value.id)
                if key in self.modules and _PURE_MODULES.get(self.modules[key], False) is False:
                    note(self.modules[key].split(".")[0], node.attr, node)
        for (scope, alias), (mod, name) in self.imported.items():
            if _PURE_MODULES.get(mod, False) is not False:
                continue
            for load in self.flow.loads.get((scope, alias), ()):
                if self._in(load):
                    note(mod.split(".")[0], name, load)
        return out


@functools.lru_cache(maxsize=512)
def python_refs(text: str, given: frozenset[str] | None = None,
                used: frozenset[str] | None = None) -> PyRefs | None:
    """What a python text names, read by its syntax: a docstring, a bare string statement and a
    comment are no reference. None when the text does not parse. With `given`, the dests of the
    `store_true` options its call sites pass (`call_modes`), only the code a run with those
    options reaches (`_py_reached`), or the whole text when that cannot be read off it. With
    `used`, the text is a module imported and not run, and its importers use these of its
    top-level names: only the code importing it reaches (`_lib_reached`), or the whole text when
    that cannot be read off it (`given` is then not read). Kept by the text (`TEXTS_STORE`)."""
    return _kept_text(_text_file("refs", text, given, used), lambda: _read_python_refs(text, given, used),
                      _refs_doc, _refs_of)


def python_runs_refs(text: str, runs: frozenset[frozenset[str]] | None,
                     used: frozenset[str] | None = None) -> PyRefs | None:
    """What the runs `runs` of a python text name together (`call_modes`), each read alone by
    `python_refs`: the whole text when `runs` is None or none, and the module imported when
    `used` is given. Lists keep each item once, in the order the runs give them first."""
    if used is not None or not runs:
        return python_refs(text, None, used)
    got = [python_refs(text, run) for run in sorted(runs, key=sorted)]
    if len(got) == 1 or any(refs is None for refs in got):
        return got[0] if len(got) == 1 else None
    uses: dict[str, frozenset[str] | None] = {}
    for refs in got:
        for mod, names in refs.uses.items():
            before = uses.get(mod, frozenset())
            uses[mod] = None if names is None or before is None else before | names
    return PyRefs(list(dict.fromkeys(m for refs in got for m in refs.imports)),
                  list(dict.fromkeys(f for refs in got for f in refs.found)),
                  list(dict.fromkeys(c for refs in got for c in refs.cargo)),
                  any(refs.runs_lane for refs in got), uses,
                  tuple(dict.fromkeys(e for refs in got for e in refs.environ)),
                  _merged_unread(got),
                  tuple(dict.fromkeys(i for refs in got for i in refs.imports_read)),
                  tuple(dict.fromkeys(p for refs in got for p in refs.params)),
                  tuple(dict.fromkeys(d for refs in got for d in refs.searched)))


def _merged_unread(got: list[PyRefs]) -> tuple[tuple[str, bool, frozenset], ...]:
    """What no run of `got` reads: an item one run reads is read."""
    read = {f for refs in got for f in set(refs.found) - {(p, r) for p, r, _ in refs.unread}}
    conds: dict[tuple[str, bool], frozenset] = {}
    for refs in got:
        for p, r, c in refs.unread:
            if (p, r) not in read:
                conds[(p, r)] = conds.get((p, r), frozenset()) | c
    return tuple((p, r, c) for (p, r), c in conds.items())


def _read_python_refs(text: str, given: frozenset[str] | None, used: frozenset[str] | None) -> PyRefs | None:
    parsed = _py_text(text)
    if parsed is None:
        return None
    module, lines, consts, bare = parsed.module, parsed.lines, parsed.consts, parsed.bare
    reached = None
    if used is not None:
        reached = _lib_reached_of(parsed, used)
    elif given is not None:
        reached = _py_reached_of(parsed, py_options(text), given)
    consumed: set[int] = set()
    imports: list[str] = []
    found: list[tuple[str, bool]] = []
    cargo: list[tuple[str, tuple[str, ...] | None]] = []
    runs_lane = False
    # The names an import binds to a module, and what of each module the code uses.
    bound: dict[str, set[str]] = {}
    uses: dict[str, set[str] | None] = {}

    def runs(node: ast.AST) -> bool:
        n = getattr(node, "lineno", 0)
        return 0 < n <= len(lines) and bool(_PY_SPAWN.search(lines[n - 1]))

    def use(mod: str, names: set[str] | None) -> None:
        before = uses.setdefault(mod, set())
        if names is None or before is None:
            uses[mod] = None
        else:
            before.update(names)

    temps: _TempPaths | None = None
    # Who may call a top-level function but the module's own code: nobody in a run, its importers'
    # names in a module imported, anybody in the whole text.
    outside = used if used is not None else (frozenset() if given is not None else None)
    reads: _Reads | None = None
    verdicts: dict[tuple[str, bool], tuple[bool, frozenset]] = {}

    def take(node: ast.AST, candidate: str, starts: bool) -> None:
        # Whether the value of a path is read (`_Reads`): one only compared, matched, printed or
        # kept as data names nothing; one handed to another text waits for its verdict.
        nonlocal reads
        found.append((candidate, starts))
        reads = reads or _Reads(parsed, reached, outside, _flow_of(parsed))
        read, conds = reads.ends(node)
        before = verdicts.get((candidate, starts), (False, frozenset()))
        verdicts[(candidate, starts)] = (True, frozenset()) if read or before[0] else (False, before[1] | conds)

    def under_temp(e: ast.AST) -> bool:
        # A path joined onto a directory the code made for itself names nothing of the tree.
        nonlocal temps
        temps = temps or _TempPaths(parsed, outside)
        return isinstance(e, ast.expr) and temps.path(e)

    nodes = parsed.nodes if reached is None else reached
    for node in nodes:
        if isinstance(node, (ast.List, ast.Tuple)):
            words = [e.value for e in node.elts if isinstance(e, ast.Constant) and isinstance(e.value, str)]
            argv = _cargo_argv(node.elts, consts)
            if argv is not None:
                # A list is an argv only where it can reach a call: a row of data that holds
                # the word is not one.
                if _flow_of(parsed).reaches_call(node):
                    cargo.append(argv)
            # Recognises a lane call in a module's source and never makes one, so the decline
            # assertion (`WZ_DECLINED_EXPECT`) is not this reader's to arm or to drop.
            runs_lane = runs_lane or (any(w.endswith("run-ci.sh") for w in words) and "--layer" in words)
        if isinstance(node, ast.Import):
            for alias in node.names:
                mod = alias.name.split(".")[0]
                imports.append(mod)
                if "." in alias.name:
                    use(mod, None)
                else:
                    bound.setdefault(alias.asname or mod, set()).add(mod)
                    use(mod, set())
        elif isinstance(node, ast.ImportFrom):
            if node.module and not node.level:
                mod = node.module.split(".")[0]
                imports.append(mod)
                star = "." in node.module or any(alias.name == "*" for alias in node.names)
                use(mod, None if star else {alias.name for alias in node.names})
        elif isinstance(node, ast.Call):
            name = getattr(node.func, "attr", None) or getattr(node.func, "id", None)
            first = node.args[0] if node.args else None
            if name == "import_module" and isinstance(first, ast.Constant) and isinstance(first.value, str):
                imports.append(first.value.split(".")[0])
                use(first.value.split(".")[0], None)
        elif isinstance(node, ast.BinOp) and isinstance(node.op, ast.Div) and id(node) not in consumed:
            segs = _div_segments(node, consumed)
            if segs and not under_temp(node):
                take(node, "/".join(segs), runs(node))
        elif isinstance(node, ast.Constant) and isinstance(node.value, str) and id(node) not in bare:
            joined = parsed.parents.get(id(node))
            if (isinstance(joined, ast.BinOp) and isinstance(joined.op, ast.Div) and joined.right is node
                    and under_temp(joined)):
                continue
            text = node.value
            if (isinstance(joined, ast.BinOp) and isinstance(joined.op, ast.Add) and joined.right is node
                    and isinstance(joined.left, ast.Name)):
                # Joined onto a constant of the module, it is the end of the path the two spell.
                text = consts.get(joined.left.id, "") + text
            for m in _PATH.finditer(text):
                if not _escaped(text, m.start(), shell=False):
                    take(node, m.group(0), runs(node))
            for m in (*_DIR_WORD.finditer(text), *_globs(text)):
                if not _escaped(text, m.start(1), shell=False):
                    take(node, m.group(1), runs(node))
            for m in _SIBLING.finditer(text):
                if not _escaped(text, m.start(1), shell=False):
                    take(node, m.group(1), runs(node))
    # A module's name read as `mod.name` uses that name; read any other way (passed, compared,
    # rebound) it is a value whose use is not read.
    attr_bases = {id(n.value) for n in nodes if isinstance(n, ast.Attribute) and isinstance(n.value, ast.Name)}
    for node in nodes:
        if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and node.value.id in bound:
            for mod in bound[node.value.id]:
                use(mod, {node.attr})
        elif isinstance(node, ast.Name) and node.id in bound and id(node) not in attr_bases:
            for mod in bound[node.id]:
                use(mod, None)
    reads = reads or _Reads(parsed, reached, outside, _flow_of(parsed))
    imports_read = tuple((mod, name, read, conds)
                         for (mod, name), (read, conds) in sorted(reads.imports_read(nodes).items()))
    params = tuple((fn.name, pos, name, read, conds)
                   for fn in module.body if isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef))
                   and fn.body and reads.reached_node(fn.body[0])
                   for pos, name, read, conds in reads.params(fn))
    return PyRefs(imports, found, cargo, runs_lane,
                  {mod: (None if names is None else frozenset(names)) for mod, names in uses.items()},
                  tuple(_environ_reads(nodes, parsed.parents, consts)),
                  tuple((p, s, c) for (p, s), (read, c) in verdicts.items() if not read), imports_read, params,
                  tuple(dict.fromkeys(d for node in nodes for d in reads.searched(node))))


# -- a python script's modes -----------------------------------------------------------------------

#: argparse actions whose option takes no value on the command line.
_NO_VALUE = frozenset({"store_true", "store_false", "store_const", "append_const", "count", "help", "version"})
#: The argparse calls that parse a command line: given no list, the script's own.
_PARSES = frozenset({"parse_args", "parse_known_args", "parse_intermixed_args", "parse_known_intermixed_args"})
#: What calls a function, or reads or sets a name, by a name no code spells: a script whose code
#: holds one (`_code_of`) is read whole.
_UNREAD_MODES = ("__dict__", "vars(", "globals()", "sys.modules", "eval(", "exec(")
#: What sets an option of argparse by a way no call site shows: a script whose code holds one has
#: no argparse option a call site decides.
_UNREAD_OPTIONS = ("set_defaults", "fromfile_prefix_chars", "Namespace(", "setattr(")


def _spelled_re(words: tuple[str, ...]) -> re.Pattern[str]:
    # A word as a name of its own: not the end of a longer one (`warn_reexec(`).
    return re.compile("|".join(rf"(?<!\w){re.escape(word)}" for word in words))


_UNREAD_MODE = _spelled_re(_UNREAD_MODES)
_UNREAD_OPTION = _spelled_re(_UNREAD_OPTIONS)
#: The tokens that open and close an f-string where `tokenize` splits one (Python 3.12 and later);
#: None before, where an f-string is one STRING token.
_FSTRING_START = getattr(tokenize, "FSTRING_START", None)
_FSTRING_END = getattr(tokenize, "FSTRING_END", None)


def _code_of(text: str) -> str:
    """`text` with each comment and each string but an f-string blanked, line ends as LF: what a
    search for a word its code spells reads. A string the code hands on (to `python -c`, a
    message) and a comment call nothing, and a call that runs a string's text in this process is
    itself a word the search finds (`eval(`, `exec(`). An f-string is kept whole, strings and
    comments in its fields too, since those fields are code. The text itself when `tokenize` refuses it."""
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    starts = [0, *(m.end() for m in re.finditer("\n", text))]
    kept: list[str] = []
    at = inside = 0
    try:
        for tok in tokenize.generate_tokens(io.StringIO(text).readline):
            if tok.type == _FSTRING_START:
                inside += 1
            elif tok.type == _FSTRING_END:
                inside -= 1
            elif inside == 0 and (tok.type == tokenize.COMMENT or (
                    tok.type == tokenize.STRING and "f" not in re.match(r"[A-Za-z]*", tok.string).group(0).lower())):
                kept += [text[at:starts[tok.start[0] - 1] + tok.start[1]], " "]
                at = starts[tok.end[0] - 1] + tok.end[1]
    except (tokenize.TokenError, SyntaxError):
        return text
    return "".join([*kept, text[at:]])


class PyOptions(NamedTuple):
    """What of a script's command line its call sites decide, as they spell it (`py_options`)."""

    #: each option string of a `store_true` option of argparse -> its dest
    flags: dict[str, str]
    #: the option strings that take exactly one value
    valued: frozenset[str]
    #: the words the script tests its command line for (`_CommandLine`): a run is given
    #: `_WORD_DEST + w` where its command line holds the word `w` itself
    words: frozenset[str] = frozenset()
    #: the argparse dests only a word of the command line sets, whose tests a run decides
    word_dests: frozenset[str] = frozenset()
    #: the subcommands no word after which decides a run (`_closing_commands`)
    commands: frozenset[str] = frozenset()


def _dest(names: list[str], kw: dict[str, ast.expr]) -> str:
    dest = kw.get("dest")
    if isinstance(dest, ast.Constant) and isinstance(dest.value, str):
        return dest.value
    longs = [n for n in names if n.startswith("--")]
    return (longs or names)[0].lstrip("-").replace("-", "_")


@functools.lru_cache(maxsize=512)
def py_options(text: str) -> PyOptions | None:
    """What of a script's command line its call sites decide: its `store_true` options of argparse
    when it parses its own command line once and nothing else can set one (`_UNREAD_OPTIONS`, a
    list given to a parse other than its command line or a seam's, `_argv_seams`; an action of
    its own), and the words its tests of the command line hold (`_CommandLine`). Options with
    nothing to decide when it has neither. None, no run of it read apart, when code may call a
    function by a name no code spells (`_UNREAD_MODES`) or change its command line, or the text
    does not parse. Kept by the text (`TEXTS_STORE`)."""
    if _UNREAD_MODE.search(text) and _UNREAD_MODE.search(_code_of(text)):
        return None
    return _kept_text(_text_file("options", text), lambda: _read_py_options(text),
                      lambda o: None if o is None else {"flags": o.flags, "valued": sorted(o.valued),
                                                        "words": sorted(o.words),
                                                        "word_dests": sorted(o.word_dests),
                                                        "commands": sorted(o.commands)},
                      lambda d: None if d is None else PyOptions({str(k): str(v) for k, v in d["flags"].items()},
                                                                 frozenset(map(str, d["valued"])),
                                                                 frozenset(map(str, d["words"])),
                                                                 frozenset(map(str, d["word_dests"])),
                                                                 frozenset(map(str, d["commands"]))))


def _is_none(node: ast.AST | None) -> bool:
    return isinstance(node, ast.Constant) and node.value is None


def _own_nodes(fn: ast.FunctionDef | ast.AsyncFunctionDef) -> list[ast.AST]:
    """The nodes of a function's body that run in its own frame: a nested def, class or lambda is
    a node of it and its insides are not."""
    out: list[ast.AST] = []
    todo: list[ast.AST] = list(fn.body)
    while todo:
        node = todo.pop()
        out.append(node)
        if not isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef, ast.Lambda)):
            todo.extend(ast.iter_child_nodes(node))
    return out


def _seam_parameter(fn: ast.FunctionDef | ast.AsyncFunctionDef, name: str) -> bool:
    """Whether `name` is a parameter of `fn` that defaults to None and that `fn` never binds: a
    call that does not pass it hands the script's own command line on."""
    a = fn.args
    positional = [*a.posonlyargs, *a.args]
    defaults = dict(zip(positional[len(positional) - len(a.defaults):], a.defaults))
    defaults.update((p, d) for p, d in zip(a.kwonlyargs, a.kw_defaults) if d is not None)
    param = next((p for p in [*positional, *a.kwonlyargs] if p.arg == name), None)
    if param is None or not _is_none(defaults.get(param)):
        return False
    return not any((isinstance(n, ast.Name) and n.id == name and not isinstance(n.ctx, ast.Load))
                   or (isinstance(n, (ast.Global, ast.Nonlocal)) and name in n.names) for n in ast.walk(fn))


def _argv_seams(module: ast.Module, line: _CommandLine) -> frozenset[int] | None:
    """The calls that hand a parse of the command line a list made elsewhere, by their ids. A parse
    may be given the words of the command line after the script's name (a list `line` reads from
    index 1), or a list only as `parse_args(<p>)` in a top-level function, `p` a parameter that
    defaults to None and that the function never binds (`_seam_parameter`); a call of that function
    that leaves `p` out, passes None, passes those words or passes its own such parameter on (the
    function then a seam in turn) hands on the script's command line, any other call hands a list.
    None when a parse is given anything else, or a seam function is named other than as the function
    of a call: a run that reaches such a call parses a command line no call site spells."""
    defs: dict[str, list[ast.AST]] = {}
    for stmt in module.body:
        if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            defs.setdefault(stmt.name, []).append(stmt)
    owner: dict[int, ast.FunctionDef | ast.AsyncFunctionDef] = {}
    for fns in defs.values():
        for fn in fns:
            if isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef)):
                owner.update((id(n), fn) for n in _own_nodes(fn))
    walked = _nodes(module)
    todo: list[tuple[str, str]] = []
    for node in walked:
        if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and node.func.attr in _PARSES
                and (node.args or node.keywords)):
            continue
        fn = owner.get(id(node))
        given = node.args[0] if len(node.args) == 1 and not node.keywords else None
        if given is not None and line.level(given) == 1:
            continue
        if (fn is None or len(defs[fn.name]) != 1 or not isinstance(given, ast.Name)
                or not _seam_parameter(fn, given.id)):
            return None
        todo.append((fn.name, given.id))
    if not todo:
        return frozenset()
    calls = [n for n in walked if isinstance(n, ast.Call) and isinstance(n.func, ast.Name)]
    called = {id(c.func) for c in calls}
    handed: set[int] = set()
    done: set[tuple[str, str]] = set()
    while todo:
        seam = todo.pop()
        if seam in done:
            continue
        done.add(seam)
        name, param = seam
        if (len(defs[name]) != 1
                or any(isinstance(n, ast.Name) and n.id == name and id(n) not in called for n in walked)
                or any(isinstance(n, ast.alias) and (n.asname or n.name) == name for n in walked)):
            return None
        fn = defs[name][0]
        assert isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef))
        positional = [p.arg for p in [*fn.args.posonlyargs, *fn.args.args]]
        at = positional.index(param) if param in positional else None
        for call in calls:
            if call.func.id != name:
                continue
            if any(isinstance(a, ast.Starred) for a in call.args) or any(k.arg is None for k in call.keywords):
                handed.add(id(call))
                continue
            value = (call.args[at] if at is not None and at < len(call.args)
                     else next((k.value for k in call.keywords if k.arg == param), None))
            if value is None or _is_none(value) or line.level(value) == 1:
                continue
            caller = owner.get(id(call))
            if (isinstance(value, ast.Name) and caller is not None and len(defs[caller.name]) == 1
                    and _seam_parameter(caller, value.id)):
                todo.append((caller.name, value.id))
                continue
            handed.add(id(call))
    return frozenset(handed)


def _read_py_options(text: str) -> PyOptions | None:
    parsed = _py_text(text)
    if parsed is None:
        return None
    module, consts = parsed.module, parsed.consts
    parses = _parse_targets(module)
    line = _CommandLine(module, parses, set())
    if not line.readable:
        return None
    flags: dict[str, str] = {}
    valued: set[str] = set()
    others: set[str] = set()
    decided = (not (_UNREAD_OPTION.search(text) and _UNREAD_OPTION.search(_code_of(text)))
               and _argv_seams(module, line) is not None)
    tuples = _string_tuples(module)
    loops = _loop_strings(module, tuples)
    for node in parsed.nodes if decided else []:
        if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)):
            continue
        if node.func.attr == "add_parser" and (any(k.arg in ("aliases", None) for k in node.keywords)
                                               or any(isinstance(a, ast.Starred) for a in node.args)):
            # Another word may name the same parser: a test of the parser's name does not say
            # which word the command line holds.
            decided = False
            break
        if node.func.attr != "add_argument":
            continue
        variants = _argument_names(node, consts, tuples, loops)
        if not variants:
            continue
        kw = {k.arg: k.value for k in node.keywords if k.arg}
        action = kw.get("action")
        if action is not None and not (isinstance(action, ast.Constant) and isinstance(action.value, str)):
            decided = False
            break
        word = "store" if action is None else action.value
        default = kw.get("default")
        nargs = kw.get("nargs")
        for names in variants:
            if (word == "store_true" and all(n.startswith("-") for n in names)
                    and (default is None or (isinstance(default, ast.Constant) and default.value is False))):
                flags.update((n, _dest(names, kw)) for n in names)
                continue
            # Any other option sharing a dest with a flag can set it without the flag.
            others.add(_dest(names, kw))
            if word not in _NO_VALUE and (nargs is None or (isinstance(nargs, ast.Constant) and nargs.value == 1)):
                valued.update(n for n in names if n.startswith("-"))
    commands: frozenset[str] = frozenset()
    if not decided:
        flags, valued, word_dests = {}, set(), set()
    else:
        flags = {o: d for o, d in flags.items() if d not in others}
        word_dests = _word_dests(module, consts, tuples, loops)
        line = _CommandLine(module, parses, word_dests)
        commands = _closing_commands(module, line, word_dests, set(flags.values()))
    return PyOptions(flags, frozenset(valued), line.words(), frozenset(word_dests), commands)


#: What `add_parser` may be given that says nothing of what its parser takes.
_SAYS_NOTHING_OF_WORDS = frozenset({"help", "description", "epilog", "usage", "prog", "formatter_class"})


def _closing_commands(module: ast.Module, line: _CommandLine, word_dests: set[str], flags: set[str]) -> frozenset[str]:
    """The subcommands of a script after which no word of its command line decides what a run does.
    argparse gives a subcommand's parser every word after its name, an option too: none of them is
    the script's own option or another subcommand's name. So where the script tests its command
    line for the subcommand's name alone, a word after the name decides a run only by a dest of
    `flags` its own parser sets, and one whose parser sets none closes the line. None at all where
    a parser takes its arguments by a way no name here shows (a group, a function handed the
    parser), where a word before the subcommand may be taken otherwise than as one option's one
    value, or where the script tests its words any other way."""
    calls = [n for n in _nodes(module) if isinstance(n, ast.Call) and isinstance(n.func, ast.Attribute)]
    several = [c for c in calls if c.func.attr == "add_subparsers"]
    if len(several) != 1:
        return frozenset()
    # The function that makes the parsers, whose names are its own; the module where none does.
    holds = next((s for s in module.body if isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef))
                  and any(n is several[0] for n in ast.walk(s))), module)
    nodes = list(ast.walk(holds))
    counts = collections.Counter(name for n in nodes for name in _bound_names(n))

    def method(e: ast.AST | None, attr: str) -> str | None:
        # The name `e` calls method `attr` of.
        if (isinstance(e, ast.Call) and isinstance(e.func, ast.Attribute) and e.func.attr == attr
                and isinstance(e.func.value, ast.Name)):
            return e.func.value.id
        return None

    made = {id(n.value): n.targets[0].id for n in nodes
            if isinstance(n, ast.Assign) and len(n.targets) == 1 and isinstance(n.targets[0], ast.Name)
            and counts.get(n.targets[0].id) == 1}
    dropped = {id(n.value) for n in nodes if isinstance(n, ast.Expr)}
    if id(several[0]) not in made:
        return frozenset()
    parser, subparsers = method(several[0], "add_subparsers"), made[id(several[0])]
    dest = next((k.value.value for k in several[0].keywords if k.arg == "dest" and isinstance(k.value, ast.Constant)), None)
    if parser is None or counts.get(parser) != 1 or dest not in word_dests:
        return frozenset()
    if any(id(n) in line.tests and not any(isinstance(e, ast.Attribute) and e.attr == dest
                                           for e in (n.left, n.comparators[0]))
           for n in _nodes(module) if isinstance(n, ast.Compare)):
        return frozenset()
    closed: set[str] = set()
    named: dict[str, str] = {}
    for call in calls:
        if call.func.attr != "add_parser":
            continue
        word = call.args[0] if len(call.args) == 1 else None
        if (method(call, "add_parser") != subparsers or not isinstance(word, ast.Constant)
                or not isinstance(word.value, str) or id(call) not in made and id(call) not in dropped
                or any(k.arg not in _SAYS_NOTHING_OF_WORDS for k in call.keywords)):
            return frozenset()
        closed.add(word.value)
        if id(call) in made:
            named[made[id(call)]] = word.value
    for node in nodes:
        # A parser named otherwise than to call a method of it may be given arguments elsewhere.
        if isinstance(node, ast.Call) and any(isinstance(a, ast.Name) and a.id in {parser, subparsers, *named}
                                              for a in [*node.args, *(k.value for k in node.keywords)]):
            return frozenset()
    for call in calls:
        if call.func.attr in ("add_argument_group", "add_mutually_exclusive_group"):
            return frozenset()
        if call.func.attr != "add_argument":
            continue
        holder = method(call, "add_argument")
        kw = {k.arg: k.value for k in call.keywords if k.arg}
        names = [a.value for a in call.args if isinstance(a, ast.Constant) and isinstance(a.value, str)]
        if len(names) != len(call.args) or not names:
            return frozenset()
        if holder == parser:
            nargs = kw.get("nargs")
            if not all(n.startswith("-") for n in names) or not (
                    nargs is None or isinstance(nargs, ast.Constant) and nargs.value == 1):
                return frozenset()
        elif holder not in named:
            return frozenset()
        elif _dest(names, kw) in flags:
            closed.discard(named[holder])
    return frozenset(closed)


def _plain_sys(module: ast.Module) -> bool:
    """Whether the name `sys` is the module `sys` wherever it is read: every binding of it is an
    `import sys`, and nothing is imported of `sys` or as another name (`from sys import argv`,
    `import sys as s` read the command line by another name)."""
    plain = 0
    for node in _nodes(module):
        if isinstance(node, ast.ImportFrom) and node.module == "sys" and not node.level:
            return False
        if isinstance(node, ast.Import):
            for a in node.names:
                if a.name == "sys" and a.asname is not None:
                    return False
                plain += a.name == "sys"
    return _binding_counts(module).get("sys", 0) == plain > 0


def _ends_test(module: ast.Module):
    """A test of whether a statement surely ends the block it is in: a `return`, a `raise`, a
    `continue`, a `break`, or a call of `exit` of the module `sys` (`_plain_sys`) as a statement."""
    sys_bound = _plain_sys(module)

    def test(stmt: ast.AST) -> bool:
        if isinstance(stmt, (ast.Return, ast.Raise, ast.Continue, ast.Break)):
            return True
        call = stmt.value if isinstance(stmt, ast.Expr) else None
        return (sys_bound and isinstance(call, ast.Call) and isinstance(call.func, ast.Attribute)
                and call.func.attr == "exit" and isinstance(call.func.value, ast.Name) and call.func.value.id == "sys")

    return test


#: Builtins that read a list they are handed and keep no hold of it.
_LIST_READERS = frozenset({"len", "list", "tuple", "set", "frozenset", "sorted", "reversed", "enumerate", "iter",
                           "any", "all"})
#: Methods of a list that read it and change nothing.
_LIST_READ_METHODS = frozenset({"index", "count", "copy"})
#: The prefix of the dest a word of the command line gives a run (`call_modes`, `_CommandLine`): a
#: name no `store_true` dest can be.
_WORD_DEST = "word:"


class _WordTest(NamedTuple):
    """A test of the words of a run's command line (`_CommandLine`)."""

    #: the test holds only if the run's words hold every word of one of these
    alts: tuple[frozenset[str], ...]
    #: the test is `!=` or `not in`: it fails only if they do
    negated: bool
    #: the test holds exactly when they do (`w in argv`)
    sure: bool


class _CommandLine:
    """How a script reads its own command line, by its syntax. A list of its words is `sys.argv`
    (`_plain_sys`), a slice of one from a constant, or a parameter of a top-level function that
    every call of it passes such a list for, of the same start, and that it never binds; the
    level of each is the index of `sys.argv` it starts at (`level`). The command line can be read
    when no code may change it: `sys.argv` is not bound, and none of these lists but a slice (a
    copy) is handed anywhere but to an index, a test, a truth test, a read-only method, a loop, a
    builtin that reads it, a parse of argparse or such a parameter. Its tests (`tests`, by their
    ids) are `w in argv`, `argv[i] == w`, `argv[i] in (w, ...)`, `argv[k:] == [w, ...]` and their
    negations, and the same of a dest of argparse that only a word of the command line sets
    (`word_dests`, of a parse's result, `parses`); each holds only if the run's words hold one of
    its alternatives, and `w in argv` of a list from index 0 or 1 holds exactly when `w` is one of
    the words. `readable` is False, and no test is read, when code may change the command line or
    the name `sys` may be another module."""

    def __init__(self, module: ast.Module, parses: set[str], word_dests: set[str]) -> None:
        self.tests: dict[int, _WordTest] = {}
        #: the ids of the strings the tests spell
        self.spelled: set[int] = set()
        #: each name read that is such a list, by its id, and its level
        self._loads: dict[int, int] = {}
        walked = _nodes(module)
        named_sys = any(isinstance(n, ast.Name) and n.id == "sys" for n in walked)
        self._plain = _plain_sys(module)
        self.readable = self._plain or not named_sys
        if not self.readable:
            return
        parents = {id(c): p for p in walked for c in ast.iter_child_nodes(p)}
        bindings = _binding_counts(module)
        defs = {s.name: s for s in module.body if isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef))
                and bindings.get(s.name) == 1}
        # A function named other than as the function of a call is called by no site read here.
        calls: dict[str, list[ast.Call]] = {}
        for node in walked:
            if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) and node.id in defs:
                call = parents.get(id(node))
                if isinstance(call, ast.Call) and call.func is node:
                    calls.setdefault(node.id, []).append(call)
                else:
                    defs.pop(node.id)
        #: each parameter (function, name) that is such a list, by its level
        params: dict[tuple[str, str], int] = {}

        def passed(call: ast.Call, fn: ast.FunctionDef | ast.AsyncFunctionDef, param: str) -> ast.AST | None:
            if any(isinstance(a, ast.Starred) for a in call.args) or any(k.arg is None for k in call.keywords):
                return None
            positional = [p.arg for p in [*fn.args.posonlyargs, *fn.args.args]]
            if param in positional and positional.index(param) < len(call.args):
                return call.args[positional.index(param)]
            return next((k.value for k in call.keywords if k.arg == param), None)

        changed = True
        while changed:
            changed = False
            for name, fn in defs.items():
                a = fn.args
                for p in [*a.posonlyargs, *a.args, *a.kwonlyargs]:
                    key = (name, p.arg)
                    if key in params or name not in calls:
                        continue
                    values = [passed(c, fn, p.arg) for c in calls[name]]
                    levels = {None if v is None else self.level(v) for v in values}
                    if (len(levels) == 1 and None not in levels
                            and sum(_bound_names(n).count(p.arg) for n in ast.walk(fn)) == 1):
                        params[key] = levels.pop()
                        self._loads.update((id(n), params[key]) for n in ast.walk(fn)
                                           if isinstance(n, ast.Name) and n.id == p.arg
                                           and isinstance(n.ctx, ast.Load))
                        changed = True

        def held(e: ast.AST) -> bool:
            # Whether a list of the words that is no copy goes only where nothing changes it.
            p = parents.get(id(e))
            if isinstance(p, ast.Subscript):
                return p.value is e and isinstance(p.ctx, ast.Load)
            if isinstance(p, ast.Compare) or isinstance(p, ast.FormattedValue):
                return True
            if isinstance(p, ast.UnaryOp):
                # `not` is the one that takes a list; any other raises.
                return True
            if isinstance(p, (ast.If, ast.While, ast.IfExp)):
                return p.test is e
            if isinstance(p, ast.Attribute):
                return (p.attr in _LIST_READ_METHODS and isinstance(parents.get(id(p)), ast.Call)
                        and parents[id(p)].func is p)
            if isinstance(p, (ast.For, ast.comprehension)):
                return p.iter is e
            call, key = (parents.get(id(p)), p.arg) if isinstance(p, ast.keyword) else (p, None)
            if not isinstance(call, ast.Call) or key is None and e not in call.args:
                return False
            if isinstance(call.func, ast.Attribute):
                return call.func.attr in _PARSES and key is None and call.args == [e]
            if not isinstance(call.func, ast.Name):
                return False
            f = call.func.id
            if f in _LIST_READERS and f not in bindings and key is None:
                return True
            fn = defs.get(f)
            if fn is None:
                return False
            if key is None:
                positional = [q.arg for q in [*fn.args.posonlyargs, *fn.args.args]]
                at = next(i for i, x in enumerate(call.args) if x is e)
                key = positional[at] if at < len(positional) else None
            return key is not None and (f, key) in params

        for node in walked:
            bare = ((isinstance(node, ast.Attribute) and node.attr == "argv" and isinstance(node.value, ast.Name)
                     and node.value.id == "sys") or id(node) in self._loads)
            if bare and not held(node):
                self.readable = False
                self._loads = {}
                return

        def subject(e: ast.AST) -> bool:
            # One word of the run's command line, or a dest only such a word sets.
            if isinstance(e, ast.Subscript) and isinstance(e.slice, ast.Constant) and type(e.slice.value) is int:
                inner = self.level(e.value)
                return inner is not None and e.slice.value >= 0 and inner + e.slice.value >= 1
            return (isinstance(e, ast.Attribute) and isinstance(e.value, ast.Name) and e.value.id in parses
                    and e.attr in word_dests)

        def strings(e: ast.AST, kinds: tuple) -> list[ast.Constant] | None:
            if isinstance(e, kinds) and all(isinstance(x, ast.Constant) and isinstance(x.value, str) for x in e.elts):
                return list(e.elts)
            return None

        for node in walked:
            if not (isinstance(node, ast.Compare) and len(node.ops) == 1):
                continue
            op, left, right = node.ops[0], node.left, node.comparators[0]
            found: tuple[list[ast.Constant], tuple[frozenset[str], ...], bool] | None = None
            if isinstance(op, (ast.In, ast.NotIn)):
                inner = self.level(right)
                if (isinstance(left, ast.Constant) and isinstance(left.value, str) and inner is not None
                        and (inner >= 1 or left.value.startswith("-"))):
                    found = ([left], (frozenset({left.value}),), inner <= 1)
                elif subject(left):
                    words = strings(right, (ast.Tuple, ast.List, ast.Set))
                    if words:
                        found = (words, tuple(frozenset({w.value}) for w in words), False)
            elif isinstance(op, (ast.Eq, ast.NotEq)):
                for a, b in ((left, right), (right, left)):
                    if subject(a) and isinstance(b, ast.Constant) and isinstance(b.value, str):
                        found = ([b], (frozenset({b.value}),), False)
                        break
                    inner = self.level(a)
                    words = strings(b, (ast.List,))
                    if inner is not None and inner >= 1 and words:
                        found = (words, (frozenset(w.value for w in words),), False)
                        break
            if found is not None:
                spelled, alts, sure = found
                self.tests[id(node)] = _WordTest(alts, isinstance(op, (ast.NotEq, ast.NotIn)), sure)
                self.spelled.update(id(w) for w in spelled)

    def level(self, e: ast.AST) -> int | None:
        """The index of `sys.argv` the list `e` starts at, if it is a list of the command line's
        words this reader follows; None otherwise."""
        if not self.readable:
            return None
        if (isinstance(e, ast.Attribute) and e.attr == "argv" and isinstance(e.value, ast.Name)
                and e.value.id == "sys" and self._plain):
            return 0
        if (isinstance(e, ast.Subscript) and isinstance(e.slice, ast.Slice) and e.slice.upper is None
                and e.slice.step is None):
            low = e.slice.lower
            start = 0 if low is None else (low.value if isinstance(low, ast.Constant) and type(low.value) is int
                                           and low.value >= 0 else None)
            inner = self.level(e.value)
            return None if start is None or inner is None else inner + start
        if isinstance(e, ast.Name) and isinstance(e.ctx, ast.Load):
            return self._loads.get(id(e))
        return None

    def words(self) -> frozenset[str]:
        """Every word a test reads."""
        return frozenset(w for t in self.tests.values() for alt in t.alts for w in alt)


def _parse_targets(module: ast.Module) -> set[str]:
    """The names an argparse parse of a command line binds its result to."""
    parsed: set[str] = set()
    for node in _nodes(module):
        if (isinstance(node, ast.Assign) and isinstance(node.value, ast.Call) and isinstance(node.value.func, ast.Attribute)
                and node.value.func.attr in _PARSES):
            for target in node.targets:
                first = target.elts[0] if isinstance(target, ast.Tuple) and target.elts else target
                if isinstance(first, ast.Name):
                    parsed.add(first.id)
    return parsed


def _string_tuples(module: ast.Module) -> dict[str, ast.Tuple]:
    """The names a top-level assignment binds to a tuple of string literals and nothing binds
    again, with their tuples."""
    counts = _binding_counts(module)
    tuples: dict[str, ast.Tuple] = {}
    for stmt in module.body:
        target = (stmt.targets[0] if isinstance(stmt, ast.Assign) and len(stmt.targets) == 1
                  else stmt.target if isinstance(stmt, ast.AnnAssign) else None)
        value = stmt.value if isinstance(stmt, (ast.Assign, ast.AnnAssign)) else None
        if (isinstance(target, ast.Name) and counts.get(target.id) == 1 and isinstance(value, ast.Tuple)
                and all(isinstance(e, ast.Constant) and isinstance(e.value, str) for e in value.elts)):
            tuples[target.id] = value
    return tuples


def _loop_strings(module: ast.Module, tuples: dict[str, ast.Tuple]) -> dict[int, str]:
    """Each name read in the body of a `for` over a tuple of `tuples` that the loop binds and its
    body does not, by its id, with the tuple's name: `add_argument(flag)` in a loop over
    `MODE_FLAGS` declares an option of each of its strings."""
    out: dict[int, str] = {}
    for node in _nodes(module):
        if not (isinstance(node, ast.For) and isinstance(node.target, ast.Name) and isinstance(node.iter, ast.Name)
                and node.iter.id in tuples):
            continue
        name = node.target.id
        body = [n for stmt in node.body for n in ast.walk(stmt)]
        if any(name in _bound_names(n) for n in body):
            continue
        out.update((id(n), node.iter.id) for n in body
                   if isinstance(n, ast.Name) and n.id == name and isinstance(n.ctx, ast.Load))
    return out


def _argument_names(call: ast.Call, consts: dict[str, str], tuples: dict[str, ast.Tuple],
                    loops: dict[int, str]) -> list[list[str]]:
    """The option strings of each argument an `add_argument` call declares: one of each string of
    the tuple a loop's name takes (`_loop_strings`), or the strings it spells as themselves or by
    a module constant's name; none when it spells none."""
    if len(call.args) == 1 and id(call.args[0]) in loops:
        return [[e.value] for e in tuples[loops[id(call.args[0])]].elts]
    names = [a.value if isinstance(a, ast.Constant) else consts[a.id] for a in call.args
             if (isinstance(a, ast.Constant) and isinstance(a.value, str))
             or (isinstance(a, ast.Name) and a.id in consts)]
    return [names] if names else []


def _word_dests(module: ast.Module, consts: dict[str, str], tuples: dict[str, ast.Tuple],
                loops: dict[int, str]) -> set[str]:
    """The argparse dests only a word of the command line sets, as it is: a positional that takes
    one word, which no other argument shares, and the dest of `add_subparsers`, which no argument
    shares; none that code assigns. None at all when an argument's dest cannot be read."""
    set_by: dict[str, int] = {}
    single: set[str] = set()
    subs: set[str] = set()
    assigned: set[str] = set()
    for node in _nodes(module):
        if isinstance(node, ast.Attribute) and not isinstance(node.ctx, ast.Load):
            assigned.add(node.attr)
        if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)):
            continue
        kw = {k.arg: k.value for k in node.keywords if k.arg}
        dest = kw.get("dest")
        if dest is not None and not (isinstance(dest, ast.Constant) and isinstance(dest.value, str)):
            return set()
        if node.func.attr == "add_subparsers":
            if dest is not None:
                subs.add(dest.value)
            continue
        if node.func.attr != "add_argument":
            continue
        variants = _argument_names(node, consts, tuples, loops)
        if (not variants or any(k.arg is None for k in node.keywords)
                or len(variants) == 1 and len(variants[0]) != len(node.args)):
            return set()
        for names in variants:
            name = _dest(names, kw)
            set_by[name] = set_by.get(name, 0) + 1
            if len(names) == 1 and not names[0].startswith("-") and set(kw) <= {"help", "metavar", "choices"}:
                single.add(name)
    return ({d for d in single if set_by[d] == 1} | {d for d in subs if d not in set_by}) - assigned


def _dests_of(opts: PyOptions, word: str) -> set[str]:
    """The dests a run is given where its command line holds `word`: the flag it spells, and the
    word itself where a test reads it."""
    got = {d for o, d in opts.flags.items() if o == word}
    if word in opts.words:
        got.add(_WORD_DEST + word)
    return got


class _LineReading(NamedTuple):
    """How a script reads its command line, whatever its run is given (`_line_reading`)."""
    #: `_parse_targets`
    parsed: set[str]
    line: _CommandLine
    #: `_argv_seams`
    handed: frozenset[int]
    #: the attributes code assigns
    assigned: frozenset[str]
    #: the ids of the nodes of the calls that declare an option, and of the strings a test spells
    declared: frozenset[int]


def _line_reading(module: ast.Module, word_dests: frozenset[str]) -> _LineReading:
    """The `_LineReading` of a script whose dests `word_dests` only a word sets
    (`PyOptions.word_dests`), which is the module's own."""
    def made() -> _LineReading:
        parsed = _parse_targets(module)
        tuples = _string_tuples(module)
        loops = _loop_strings(module, tuples)
        line = _CommandLine(module, parsed, set(word_dests))
        declared: set[int] = set(line.spelled)
        assigned: set[str] = set()
        for node in _nodes(module):
            if isinstance(node, ast.Attribute) and not isinstance(node.ctx, ast.Load):
                assigned.add(node.attr)
            elif (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
                  and node.func.attr in ("add_argument", "add_parser", "add_subparsers")):
                declared.update(id(n) for n in ast.walk(node))
                if node.func.attr == "add_argument" and len(node.args) == 1 and id(node.args[0]) in loops:
                    # The strings of a tuple a loop declares an option of each of declare them.
                    declared.update(id(e) for e in tuples[loops[id(node.args[0])]].elts)
        return _LineReading(parsed, line, _argv_seams(module, line) or frozenset(), frozenset(assigned),
                            frozenset(declared))

    return _of_module(module, "line " + ",".join(sorted(word_dests)), made)


def _py_reached(module: ast.Module, opts: PyOptions, given: frozenset[str]) -> list[ast.AST] | None:
    """The nodes a run of the script reaches when its command line holds the `store_true` options
    whose dests are `given` and no other, parents before their children: its module-level
    statements, what loading it evaluates of its definitions (decorators, defaults, base classes,
    a class's own statements), and the body of every top-level function or class a reached node
    names or a decorator other than a wrapper of `_WRAPPERS` decorates (the decorator may keep it).
    Never the body of an `if <args>.<dest>:` whose dest is not given (`<args>` a name `parse_args`
    binds, the dest no code assigns), nor of a test of the command line's words (`_CommandLine`)
    that holds none of its alternatives (`opts.words`, a run given `_WORD_DEST + w` for a word
    `w` it holds), nor the `else` of one that surely holds; no statement of a block after one that
    surely ends it (`_ends_test`), or after an `if <args>.<dest>:` whose dest is given, in a run
    alone, or an `if` of a test of the words that surely holds, whose body surely ends it. A string
    equal to an option or a word, outside the calls that declare them and the tests (the script
    running itself with it), gives its dest too; a module constant's string does where its name is
    read, not where it is bound; a call that hands a parse a list made elsewhere (`_argv_seams`)
    gives every dest where it is reached. None, the whole text, when a reached node can reach a
    definition by a computed name (`_dynamic`)."""
    parsed, line, handed, assigned, declared = _line_reading(module, opts.word_dests)
    dests = set(opts.flags.values()) - assigned
    every = set(opts.flags.values()) | {_WORD_DEST + w for w in opts.words}
    defs = {s.name: s for s in module.body if isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef))}
    ends = _ends_test(module)
    wrapper = _wrapper_test(module)
    consts = _module_constants(module)
    # A constant's string is bound once at the top and spelled where its name is read: in
    # `add_argument` it declares an option, anywhere else it may run the script with it.
    bound = {id(s.value) for s in module.body if isinstance(s, (ast.Assign, ast.AnnAssign))
             and isinstance(s.targets[0] if isinstance(s, ast.Assign) else s.target, ast.Name)
             and (s.targets[0] if isinstance(s, ast.Assign) else s.target).id in consts}
    on = set(given)
    # An inert value's strings are read where its name is (`_inert_bindings`), as an importer's
    # are; unless a reached node can name it by a computed name.
    values = _inert_bindings(module)
    deferred = {id(s) for stmts in values.values() for s in stmts}
    own_names = _own_names(module)
    # While no reached code runs the script again with other options, the run is this one alone:
    # an option it is given holds, so the `else` of a test of it is not reached.
    alone = True
    while True:

        def given_if(s: ast.AST) -> bool:
            test = s.test if isinstance(s, ast.If) else None
            return (isinstance(test, ast.Attribute) and isinstance(test.value, ast.Name) and test.value.id in parsed
                    and test.attr in dests and test.attr in given)

        def decided(test: ast.AST | None) -> bool | None:
            # Whether a test of the words surely holds (True) or surely fails (False) in this run.
            t = line.tests.get(id(test)) if test is not None else None
            if t is None:
                return None
            if not any(all(_WORD_DEST + w in on for w in alt) for alt in t.alts):
                return t.negated
            if (alone and t.sure and len(t.alts) == 1
                    and all(_WORD_DEST + w in given for w in t.alts[0])):
                return not t.negated
            return None

        def block(stmts: list) -> list:
            # A run goes no further in a block than a statement that surely ends it, or an `if` of
            # an option it is given, alone, or of a test of the words that surely holds, whose body
            # surely ends it (`if args.selftest: return`).
            for i, s in enumerate(stmts):
                if ends(s) or ((alone and given_if(s) or isinstance(s, ast.If) and decided(s.test) is True)
                               and ends(s.body[-1])):
                    return stmts[: i + 1]
            return stmts

        def children(node: ast.AST) -> list[ast.AST]:
            got: list[ast.AST] = []
            for _, value in ast.iter_fields(node):
                if isinstance(value, list):
                    items = [v for v in value if isinstance(v, ast.AST)]
                    got.extend(block(items) if items and all(isinstance(v, ast.stmt) for v in items) else items)
                elif isinstance(value, ast.AST):
                    got.append(value)
            return got

        def enter(d: ast.stmt) -> None:
            named.add(d.name)
            if isinstance(d, ast.ClassDef):
                roots.extend(s for s in d.body if isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef)))
            else:
                roots.extend(block(d.body))

        roots: list[ast.AST] = []
        named: set[str] = set()
        for stmt in block(module.body):
            if isinstance(stmt, ast.ClassDef):
                roots.extend([*stmt.decorator_list, *stmt.bases, *(k.value for k in stmt.keywords)])
                own = [s for s in stmt.body if not isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef))]
                roots.extend(block(own))
            elif isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef)):
                roots.extend([*stmt.decorator_list, *stmt.args.defaults, *(d for d in stmt.args.kw_defaults if d)])
                if not all(wrapper(d) for d in stmt.decorator_list) and stmt.name not in named:
                    enter(stmt)
            elif id(stmt) in deferred:
                if isinstance(stmt, ast.AnnAssign):
                    roots.append(stmt.annotation)
            else:
                roots.append(stmt)
        out: list[ast.AST] = []
        valued: set[str] = set()
        dynamic = False
        more: set[str] = set()
        while roots:
            node = roots.pop()
            out.append(node)
            dynamic = dynamic or _dynamic(node)
            if (isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) and node.id in values
                    and node.id not in valued and id(node) not in own_names):
                valued.add(node.id)
                roots.extend(s.value for s in values[node.id] if s.value is not None)
            test = node.test if isinstance(node, ast.If) else None
            if (isinstance(test, ast.Attribute) and isinstance(test.value, ast.Name) and test.value.id in parsed
                    and test.attr in dests and test.attr not in on):
                roots.append(test)
                roots.extend(block(node.orelse))
                continue
            holds = decided(test)
            if holds is not None:
                # A test of the words that surely holds or fails reaches only the branch it takes.
                roots.append(test)
                roots.extend(block(node.body if holds else node.orelse))
                continue
            if id(node) in handed:
                # The run parses a list made elsewhere: any option may hold from here on.
                more.update(every)
            if (alone and isinstance(test, ast.Attribute) and isinstance(test.value, ast.Name)
                    and test.value.id in parsed and test.attr in dests and test.attr in given):
                roots.append(test)
                roots.extend(block(node.body))
                continue
            if (isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) and node.id in defs
                    and node.id not in named and id(node) not in own_names):
                enter(defs[node.id])
            elif (isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) and node.id in consts
                  and id(node) not in declared):
                more.update(_dests_of(opts, consts[node.id]))
            elif (isinstance(node, ast.Constant) and isinstance(node.value, str) and id(node) not in declared
                  and id(node) not in bound):
                more.update(_dests_of(opts, node.value))
            roots.extend(children(node))
        if dynamic:
            return None
        if alone and more:
            alone = False
            on |= more
            continue
        if more <= on:
            return out
        on |= more


#: The program a python script is run by, as a word of a command line.
_INTERPRETER = re.compile(r"(?:.*/)?python(?:3(?:\.\d+)?)?")
#: What may stand before a script run as a command of its own: a line's start or an operator.
_COMMAND_START = re.compile(r"(?:^|[;&|(]|\bexec|\bthen|\bdo|\belse)\s*$")


def _site_words(rest: str) -> list[str]:
    """The words of a command line after a script's name, up to the first operator outside quotes."""
    words: list[str] = []
    word = ""
    quote = ""
    i = 0
    while i < len(rest):
        c = rest[i]
        if quote:
            word += c
            if c == quote:
                quote = ""
        elif c in "\"'":
            quote = c
            word += c
        elif c in " \t":
            if word:
                words.append(word)
            word = ""
        elif c in ";|&)<>`":
            break
        elif c == "\\":
            word += rest[i : i + 2]
            i += 1
        else:
            word += c
        i += 1
    if word and not quote:
        words.append(word)
    return words


#: A value a shell variable is given that names a program found on the PATH: `$(command -v W)`.
_FOUND_PROGRAM = re.compile(r"\$\((?:command[ \t]+-v|which)[ \t]+([\w./+-]+)[ \t]*\)")
#: An interpreter word that is one variable's expansion (`"$py"`, `${py}`), its quotes split off.
_VAR_WORD = re.compile(r"\$(?:([A-Za-z_]\w*)|\{([A-Za-z_]\w*)\})")


@functools.lru_cache(maxsize=None)
def program_values(shell: str, name: str) -> frozenset[str] | None:
    """The programs a variable of a shell text names where it is run as a command's first word:
    the literal word of each of its bindings (`_bindings`), or `W` of `$(command -v W)`; an empty
    value runs nothing. None when the text binds it nowhere (the environment or an `eval` gives
    it), to input, or to any other value: what it runs is not on the text."""
    bindings = _bindings(executed(shell), name)
    if not bindings:
        return None
    values: set[str] = set()
    for words in bindings:
        if words is None:
            return None
        for word in words:
            word = word[1:-1] if len(word) >= 2 and word[0] == word[-1] and word[0] in "\"'" else word
            found = _FOUND_PROGRAM.fullmatch(word)
            if found:
                word = found.group(1)
            if "$" in word or "`" in word or any(c in word for c in "\"'"):
                return None
            if word:
                values.add(word)
    return frozenset(values)


def _interpreter(word: str, shell: str) -> bool:
    """Whether a command's first word runs a python interpreter: the interpreter's name or path,
    or a variable every value of which in the shell text is one (`program_values`)."""
    if _INTERPRETER.fullmatch(word):
        return True
    var = _VAR_WORD.fullmatch(word)
    values = program_values(shell, var.group(1) or var.group(2)) if var else None
    return bool(values) and all(_INTERPRETER.fullmatch(v) for v in values)


#: An array expanded to words where a command takes them: `"${a[@]}"`, or `${a[@]+"${a[@]}"}`, the
#: form that gives nothing for an unset array under `set -u`.
_ARRAY_WORDS = re.compile(r'\$\{(\w+)\[@\]\+"\$\{\1\[@\]\}"\}|"\$\{(\w+)\[@\]\}"')


@functools.lru_cache(maxsize=None)
def _array_lists(shell: str, name: str) -> tuple[str, ...] | None:
    """The lists of words the array `name` of a shell text may hold, each joined as a command takes
    it, where every binding of it is a list of literal words and none adds to it (`+=`, an element
    assigned); None where one is not. Read once for a text: finding an array's bindings reads the
    whole text, and the runner's has hundreds of lines that expand one, read for each script."""
    body = executed(shell)
    bound = _bindings(body, name)
    added = re.search(rf"(?<![\w$]){re.escape(name)}(?:\[[^\]\n]*\])?\+=|(?<![\w$]){re.escape(name)}\[[^\]\n]*\]=",
                      body)
    if added or not bound or any(b is None or any("$" in w or "`" in w for w in b) for b in bound):
        return None
    return tuple(dict.fromkeys(" ".join(words) for words in bound if words is not None))


def _array_variants(line: str, shell: str) -> list[str]:
    """`line` once for each list of words an array it expands may hold (`_ARRAY_WORDS`,
    `_array_lists`): the computed word is each list it can be. `line` alone where one is not read."""
    m = _ARRAY_WORDS.search(line)
    if m is None:
        return [line]
    lists = _array_lists(shell, m.group(1) or m.group(2))
    if lists is None:
        return [line]
    out: list[str] = []
    for words in lists:
        out += _array_variants(line[:m.start()] + words + line[m.end():], shell)
    return list(dict.fromkeys(out))


def call_modes(text: str, path: str, opts: PyOptions | None, shell: str | None = None
               ) -> frozenset[frozenset[str]] | None:
    """The runs of the python script `path` that the lines of a shell text make: for each place a
    line runs it, the dests of the `store_true` options it passes there, and `_WORD_DEST + w` for
    each word `w` of `opts.words` its command line holds. Each run is read alone
    (`python_runs_refs`): one run's options do not hold in another's. None, every mode, when the
    script's options cannot be read (`opts` None),
    when no line runs it, or when a line may pass more than its words show: a word the shell computes
    where an option could stand, or anywhere when the script tests its words, a cluster of short
    options, the script named anywhere but after its interpreter or at the start of a command (an
    assignment, a loop's list). A line is read up to a subcommand no later word of it decides the
    run after (`PyOptions.commands`). An interpreter a variable holds is read off its bindings in
    `shell`, the text of the whole file the line is in (`text` when None), and so is an array a line
    expands to words (`_array_variants`): the line is read once for each list its bindings give."""
    if opts is None:
        return None
    shell = text if shell is None else shell
    site = re.compile(rf"(?<![\w.-]){re.escape(posixpath.basename(path))}(?![\w.-])")
    runs: set[frozenset[str]] = set()
    lines = executed(text).splitlines()
    for line in (variant for line in lines for variant in _array_variants(line, shell)):
        for m in site.finditer(line):
            # Back over the rest of the word the name ends (`"$ROOT/scripts/lib/x.py"`).
            k = m.start()
            while k > 0 and (line[k - 1].isalnum() or line[k - 1] in "_./${}-\"'"):
                k -= 1
            before = [w for w in re.split(r"[\s\"'=(`]+", line[:k]) if w]
            while before and before[-1].startswith("-"):
                before.pop()
            if not (before and _interpreter(before[-1], shell)) and not _COMMAND_START.search(line[:k]):
                return None
            given: set[str] = set()
            # The words after the one the name ends (its closing quote, if any, is part of it).
            words = _site_words(re.sub(r"^[^\s;|&)<>]*", "", line[m.end():]))
            ended = False
            i = 0
            while i < len(words):
                raw = words[i]
                i += 1
                if "$" in raw or "`" in raw:
                    if opts.words or not ended:
                        return None
                    continue
                w = raw.replace('"', "").replace("'", "")
                # A test of the words reads each word, an option's value and a word after `--` too.
                if w in opts.words:
                    given.add(_WORD_DEST + w)
                if ended:
                    continue
                if w == "--":
                    ended = True
                    continue
                if w in opts.commands:
                    # The words after it are its parser's, and none of them decides the run.
                    break
                if not w.startswith("-") or w == "-":
                    continue
                opt, eq, _ = w.partition("=")
                if opt.startswith("--"):
                    # argparse takes a unique prefix of a long option; every option it could be counts.
                    hit = {d for o, d in opts.flags.items() if o.startswith(opt)}
                    takes = any(v.startswith(opt) for v in opts.valued)
                else:
                    hit = {d for o, d in opts.flags.items() if o == opt}
                    takes = opt in opts.valued
                    if not hit and not takes and len(opt) > 2:
                        return None
                given |= hit
                if takes and not hit and not eq and i < len(words):
                    value = words[i]
                    i += 1
                    if "$" in value or "`" in value:
                        if opts.words:
                            return None
                        continue
                    value = value.replace('"', "").replace("'", "")
                    if value in opts.words:
                        given.add(_WORD_DEST + value)
            runs.add(frozenset(given))
    return frozenset(runs) if runs else None


#: A line that binds a variable to the directory of its own file, or to one a literal path climbs
#: to from there, as a script finds the tree it is in (`X="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"`),
#: or from a variable a line of this shape bound (`Y="$(cd "$X/.." && pwd)"`, group 2 or 3).
_LOCATED = re.compile(
    r'^[ \t]*(?:(?:local|readonly|export)[ \t]+)?([A-Za-z_]\w*)="?\$\(cd[ \t]+"(?:\$\(dirname[ \t]+'
    r'"(?:\$\{BASH_SOURCE(?:\[0\])?\}|\$BASH_SOURCE|\$0)"\)|\$\{([A-Za-z_]\w*)\}|\$([A-Za-z_]\w*))'
    r'((?:/[A-Za-z0-9_.-]+)*)"[ \t]+&&[ \t]+pwd(?:[ \t]+-P)?\)"?[ \t]*$', re.M)
#: The name of a variable a word expands first (`$X/...`), or a positional parameter.
_HEAD = re.compile(r"[A-Za-z_]\w*|[0-9]")
_IDENT = re.compile(r"[A-Za-z_]\w*")


def _located(body: str, base: str) -> dict[str, str]:
    """Each variable an executed shell text binds only by lines of `_LOCATED`, all to one directory
    of the tree, with that directory ("." for the root): the `cd` from `base`, the directory of the
    text's file, or from a variable bound so. A variable the text binds any other way, names other
    than as `$X` or `${X}`, or binds from one that has no directory has none: what it holds is not
    read off the text."""
    found: dict[str, str | None] = {}
    vias: dict[str, set[str]] = {}
    heads: set[int] = set()
    for m in _LOCATED.finditer(body):
        name, via = m.group(1), m.group(2) or m.group(3)
        heads.add(m.start(1))
        start = base if via is None else found.get(via)
        where = None if start is None else posixpath.normpath(posixpath.join(start, m.group(4).lstrip("/")))
        if where is not None and (where == ".." or where.startswith("../")):
            where = None
        found[name] = where if found.get(name, where) == where else None
        if via is not None:
            vias.setdefault(name, set()).add(via)
    out: dict[str, str] = {}
    for name, where in found.items():
        if where is None:
            continue
        for m in re.finditer(rf"(?<!\w){re.escape(name)}(?!\w)", body):
            at = m.start()
            if not (at in heads or body[at - 1:at] == "$"
                    or (body[at - 2:at] == "${" and body[m.end():m.end() + 1] == "}")):
                break
        else:
            out[name] = where
    while True:
        lost = [name for name in out if any(via not in out for via in vias.get(name, ()))]
        if not lost:
            return out
        for name in lost:
            del out[name]


def _tails(rest: str) -> set[str]:
    """The paths the part `rest` of a word after a variable with no known directory may be: each of
    its tails of two or more segments, from the root."""
    parts = rest.split("/")
    options = {posixpath.normpath("/".join(parts[i:])) for i in range(len(parts) - 1)}
    return {p for p in options if not (p.startswith("../") or p in (".", ".."))}


def _shell_paths(body: str, base: str, named: Callable[[int], bool]) -> set[str]:
    """The paths an executed shell text may mean by its words of `_PATH` that start where `named`
    says a name may. A word that starts with a variable (`$X/...`, `${X}/...`) is not read from
    `base`: under a variable the text binds to a directory of the tree (`_located`) it is the path
    from that directory of what follows when that has two segments or more, under any other its
    tails (`_tails`), so a `..` after the variable climbs from no directory of the tree."""
    located = _located(body, base)
    out: set[str] = set()
    for m in _PATH.finditer(body):
        at = m.start()
        if not named(at):
            continue
        token = m.group(0)
        name: str | None = None
        rest: str | None = None
        if body[at - 1:at] == "$":
            head = _HEAD.match(token)
            after = token[head.end():] if head else token
            name = head.group(0) if head and after.startswith("/") else None
            rest = after.split("/", 1)[1] if "/" in after else ""
        elif body[at - 2:at] == "}/" and (opened := body.rfind("${", 0, at - 2)) >= 0 \
                and not set(body[opened + 2:at - 2]) & set("{} \t\n"):
            inner = body[opened + 2:at - 2]
            name = inner if _IDENT.fullmatch(inner) else None
            rest = token
        if rest is None:
            out |= _places(base, _ROOT_VARS.sub("", token))
        elif name in located:
            # Two segments or more, as a literal path is read (`_PATH`): `$ROOT/deploy` names a
            # directory no more than `deploy` does.
            where = posixpath.normpath(posixpath.join(located[name], rest))
            if "/" in rest and not (where.startswith("../") or where in (".", "..")):
                out.add(where)
        else:
            out |= _tails(rest)
    return out


#: `names_in` of a tree that is a commit, by the tree, its directory set and the arguments.
_NAMED: dict[tuple, tuple[Named, tuple]] = {}
#: What `_names_in` reads of a tree that is a commit, by the commit: its paths and which of them
#: are gitlinks.
_NAMED_TREES: dict[str, tuple[str, tuple[str, ...]]] = {}


def names_in(text: str, base: str, tree, dirs: frozenset[str] | set[str], kind: str,
             runs: frozenset[frozenset[str]] | None = None, used: frozenset[str] | None = None,
             whole: bool = False) -> Named:
    """What a text names, relative to the root or to `base`, the directory of its file (see
    `_names_in`), once per paths and gitlinks of trees that are commits: `_names_in` reads
    no file's content, and the lanes of a tree, or of a base and a change to its sources, read
    the same texts."""
    commit = getattr(tree, "commit", None)
    if commit is None:
        return _names_in(text, base, tree, dirs, kind, runs, used, whole)
    if commit not in _NAMED_TREES:
        with git_tree.unrecorded():
            _NAMED_TREES[commit] = (lane_graph.shape(tree), tuple(sorted(tree.gitlinks())))
    key = (_NAMED_TREES[commit], id(dirs), text, base, kind, runs, used, whole)
    return git_tree.kept(_NAMED, key, lambda: _names_in(text, base, tree, dirs, kind, runs, used, whole))


def _places(base: str, candidate: str) -> set[str]:
    """The paths of the tree a text in `base` may mean by `candidate`: a path written under a
    variable (`$ROOT/scripts/x.sh`) is read as the token `ROOT/scripts/x.sh`, so every tail of
    two or more segments is tried too."""
    parts = candidate.split("/")
    tails = {"/".join(parts[i:]) for i in range(max(1, len(parts) - 1))} | {candidate}
    options = {posixpath.normpath(t) for t in tails} | {posixpath.normpath(posixpath.join(base, candidate))}
    return {p for p in options if not (p.startswith("../") or p in (".", ".."))}


def _climbed(base: str, candidate: str, path: str, dirs: frozenset[str] | set[str]) -> bool:
    """Whether `candidate`, read as `_places` reads it in `base`, may open as the directory `path`.
    One that ends by climbing does where each `..` of it climbs out of a directory of the tree:
    `docs/..` beside a script with no `docs` opens nothing, though its normal form is the script's
    own directory. One that goes on after its `..` does, since a run may make what it climbs out of
    (`build/../docs`)."""
    parts = candidate.split("/")
    if parts[-1] != "..":
        return True
    for start in ("", base):
        for i in range(max(1, len(parts) - 1)):
            at = start
            for part in parts[i:]:
                if part == "..":
                    if not at or at not in dirs:
                        break
                    at = posixpath.dirname(at)
                elif part not in ("", "."):
                    at = f"{at}/{part}" if at else part
            else:
                if at == path:
                    return True
    return False


def _module_paths(tree, base: str, mod: str, searched: Sequence[str] = ()) -> list[str]:
    """The files of the tree a python text in `base` imports as `mod`, as `names_in` finds them: beside
    it, and in each directory it puts on `sys.path` (`PyRefs.searched`), whichever of them comes first
    in a run."""
    gitlinks = tree.gitlinks()
    places = set(_places(base, posixpath.join(base, mod + ".py")))
    places |= {posixpath.normpath(posixpath.join(base, d, mod + ".py")) for d in searched}
    return sorted(p for p in places if p in tree.entries and p not in gitlinks)


def _names_in(text: str, base: str, tree, dirs: frozenset[str] | set[str], kind: str,
              runs: frozenset[frozenset[str]] | None = None, used: frozenset[str] | None = None,
              whole: bool = False) -> Named:
    """What a text names, relative to the root or to `base`, the directory of its file.

    `kind` "shell": every script it names runs (`bash x.sh`, `source x.sh`, `python3 x.py`) and every
    other file it names is read. "python": what it imports is `imported`, with the names of it the
    code uses, and a script named on a line that starts a program runs; every other path in a
    string of its code is read (one in a docstring or a comment is not). "code": what it imports
    as a "python" text imports, and nothing it reads -- the planner, whose part in a unit is already
    the unit and the hosted env the spec holds. `runs` narrows a "python" or "code" text to the
    code the runs its call sites make reach (`call_modes`), `used` to the code importing it
    reaches (`python_runs_refs`).
    A shell text names a directory as a name and a slash too (`out/`, `_DIR_WORD`), as one name
    under a root variable (`"$ROOT/deploy"`, `_ROOT_NAME`) and as a git pathspec, a glob of one the
    files git matches (`_GIT_PATHSPEC`, `pathspec_regex`), which git reads and does not run, where a
    `.` under `git -C "$X"` is the directory X holds, named by the text that gives it; the
    directory a `cd` moves to is where a command runs, not a name of what it reads (`_MOVES_TO`).
    A path with a wildcard names the files it matches (`glob_paths`), in any kind of text. In a
    script read `whole`, a variable only it can read names its path where it is used
    (`path_vars`): `dir="$ROOT/deploy"` then `"$dir"/*.json` reads deploy/*.json, not deploy/.
    A name that follows a backslash in a string is no path (`_escaped`), nor one a shell `echo`
    or `printf` only prints (`_said`), nor a pattern the shell matches a string against
    (`_matched`: `${entry##*/}`, `[[ $f == */x ]]`, a `case` pattern), which opens nothing."""
    scripts: set[str] = set()
    files: set[str] = set()
    found_dirs: set[str] = set()
    links: set[str] = set()
    imported: dict[str, frozenset[str] | None] = {}
    gitlinks = tree.gitlinks()

    def put(path: str, runs: bool) -> None:
        if path in gitlinks:
            links.add(path)
        elif path in tree.entries:
            (scripts if runs and path.endswith(_SCRIPT_SUFFIX) else files).add(path)
        elif path in dirs:
            found_dirs.add(path)

    def take(candidate: str, runs: bool) -> None:
        if "*" in candidate or "?" in candidate:
            got, got_links = glob_paths(tree, candidate, base)
            files.update(got)
            links.update(got_links)
            return
        for path in _places(base, candidate):
            if path not in dirs or path in tree.entries or path in gitlinks or _climbed(base, candidate, path, dirs):
                put(path, runs)

    if kind == "shell":
        body = executed(text)
        if whole:
            body = _expanded(body, path_vars(body))
        said = _said(body)
        matched = _matched(body)

        def named(at: int) -> bool:
            return not _escaped(body, at, shell=True) and not said[at] and not matched[at]

        def moves_to(at: int) -> bool:
            return bool(_MOVES_TO.search(body[body.rfind("\n", 0, at) + 1:at]))

        for path in _shell_paths(body, base, named):
            put(path, True)
        for m in _SIBLING.finditer(body):
            if named(m.start(1)):
                take(m.group(1), True)
        for m in (*_DIR_WORD.finditer(body), *_ROOT_NAME.finditer(body), *_globs(body)):
            if named(m.start(1)) and not moves_to(m.start()):
                take(m.group(1), True)
        located = _located(body, base)
        for m in _GIT_PATHSPEC.finditer(body):
            if not named(m.start()):
                continue
            moved = _GIT_AT.search(body, m.start(), m.start(1))
            for word in m.group(1).split():
                spec = word.strip("\"'")
                if not spec or "$" in spec or "`" in spec or spec.startswith(":"):
                    continue
                if spec in (".", "./") and moved is not None and moved.group(1) not in located:
                    continue
                if any(c in spec for c in "*?["):
                    rx = pathspec_regex(posixpath.normpath(spec) if not spec.endswith("/") else spec)
                    # What it asks is the paths the pathspec matches, not every path it walks.
                    git_tree.probe(("match", rx.pattern))
                    with git_tree.unrecorded():
                        for path in tree.entries:
                            if rx.fullmatch(path):
                                (links if path in gitlinks else files).add(path)
                else:
                    take(spec.rstrip("/") or spec, False)
        return Named(scripts, files, found_dirs, links, imported)
    refs = python_runs_refs(text, runs, used)
    if refs is None:
        # Not python this reader can parse: read it as a shell text reads, which runs more.
        return names_in(text, base, tree, dirs, "shell")
    for mod in refs.imports:
        names = refs.uses.get(mod)
        for path in _module_paths(tree, base, mod, refs.searched):
            before = imported.get(path, frozenset())
            imported[path] = None if names is None or before is None else before | names
    pending: list[tuple[frozenset, Named]] = []
    if kind == "python":
        unread = {(p, r): c for p, r, c in refs.unread}
        for candidate, runs in dict.fromkeys(refs.found):
            if (candidate, runs) not in unread:
                take(candidate, runs)
        # What waits for another text's verdict names what it would name read here.
        kept = (scripts, files, found_dirs, links)
        for (candidate, runs), conds in unread.items():
            if not conds:
                continue
            scripts, files, found_dirs, links = set(), set(), set(), set()
            take(candidate, runs)
            if scripts or files or found_dirs or links:
                pending.append((conds, Named(scripts, files, found_dirs, links, {})))
        scripts, files, found_dirs, links = kept
    if kind == "code":
        files.clear()
        found_dirs.clear()
        links.clear()
    return Named(scripts, files, found_dirs, links, imported, tuple(pending))


# -- cargo calls ---------------------------------------------------------------------------------

#: A cargo call: a toolchain word (`+stable`, or one a word computes, `"+${chan}"`) skipped, then its
#: subcommand, a name or a word an expansion computes (read as unresolved, never as no call).
_CARGO = re.compile(r"(?<![\w/.-])cargo(?:\s+[\"']?\+[^\s;&|)]*)?\s+([A-Za-z][\w-]*|[\"']?\$[^\s;&|)]*)([^\n;&|)]*)")
#: Why a cargo call whose words are all its function's parameters is not read where it stands.
FORWARDS_WHY = "cargo runs the words its caller gives"
#: The words a function forwards to the command it runs: all its positional parameters.
_FORWARDED = re.compile(r"[\"']?\$(?:@|\*|\{[@*]\})[\"']?")
# A program's argv written as a list (`["cargo", "tree", ...]`), the shape a script spawns cargo in.
_SPAWNS_CARGO = re.compile(r"[\"']cargo[\"']\s*,")
_CD = re.compile(r"\bcd\s+[\"']?([^\s\"';&|)]+)")


class Call(NamedTuple):
    """One cargo call as read: the packages named, a manifest path, whether the whole workspace is
    asked, the directory a `cd` before it moved to, and why it cannot be read (empty when it can)."""

    sub: str
    packages: tuple[str, ...]
    manifest: str | None
    whole: bool
    cwd: str | None
    unresolved: str
    #: the features it asks (`--features`, `-F`), None for every one (`--all-features`, or a
    #: value this reader cannot read), and whether the default set too (no `--no-default-features`)
    features: tuple[str, ...] | None = None
    default: bool = True
    #: the targets it compiles of the packages it names (`lane_graph.Ask.targets`), None for
    #: every one: those its words name, else its subcommand's own set (`_targets_of`)
    targets: frozenset[str] | None = None
    #: whether it builds in a place outside the repository (`outside_names`): its manifest is
    #: under a declared name, or its directory is and no manifest takes it elsewhere
    outside: bool = False
    #: whether it compiles a target that links its packages' dev-dependencies
    #: (`lane_graph.Ask.dev`, `_compiles_dev`)
    dev: bool = True
    #: whether `features` is what its words ask: False where they are None for a value this reader
    #: cannot read, not for `--all-features` (`_features_known`); such a call is a build of a form
    #: no one can name (`_Reach.form`)
    features_known: bool = True
    #: the value that made `features_known` False, as it stands after the text's assignments
    unread_features: str = ""
    #: the call's words as the text read them, which `_lines_said` finds in the file
    said: str = ""
    #: the variable its directory is under, where the text declares what a call there builds
    #: (`generated_builds`): `packages` are then those
    generated: str = ""

    def ask(self) -> lane_graph.Ask:
        return lane_graph.Ask(None if self.features is None else frozenset(self.features), self.default,
                              self.targets, self.dev)


_ASSIGN = re.compile(r"^\s*(?:local\s+|export\s+|readonly\s+)?([A-Za-z_]\w*)=([\"']?)([^\"'\s;()`]*)\2\s*$")
_VAR = re.compile(r"\$\{?([A-Za-z_]\w*)\}?")


def _expand(value: str, assigned: dict[str, str]) -> str:
    """`value` with the text's own plain assignments substituted (three rounds, for a variable
    defined through another); a variable the text does not assign is left as it is."""
    for _ in range(3):
        value = _VAR.sub(lambda m: assigned.get(m.group(1), m.group(0)), value)
    return value


#: A word of a python argv list that reads as one shell word.
_PLAIN_WORD = re.compile(r"[^\s\"'`$;&|()<>\\]+")
_FOR = re.compile(r"^\s*for\s+([A-Za-z_]\w*)\s+in\s+(.*?)\s*(?:;\s*do\b.*)?$")
_LITERAL_WORD = re.compile(r"([\"']?)([A-Za-z0-9_.+-]+)\1")
_REBINDS = re.compile(r"\b(?:read|local|declare|typeset|mapfile|readarray)\b")


def _constant_words(body: str) -> dict[str, list[str]]:
    """Each variable an executed shell text binds only by whole-line assignments of one literal
    word (`BIN=wz-x`, `local crate="wz-y"`), with every word it is given there. A variable the
    text binds any other way anywhere (`read`, `for`, `local` with no value, `+=`, `${X:=a}`, an
    assignment of a computed value) or names other than as `$X` or `${X...}` is none: what it
    holds would not be read off the text. Every word is kept, wherever it stands, since the order
    the lines run in is not the order they are written in."""
    lines = body.splitlines()
    words: dict[str, set[str]] = {}
    computed: set[str] = set()
    for line in lines:
        a = _ASSIGN.match(line)
        if a:
            if re.fullmatch(r"[A-Za-z0-9_.+-]+", a.group(3)):
                words.setdefault(a.group(1), set()).add(a.group(3))
            else:
                computed.add(a.group(1))
    out: dict[str, list[str]] = {}
    for name in sorted(set(words) - computed):
        mention = re.compile(rf"(?<!\w){re.escape(name)}(?!\w)")
        for line in lines:
            a = _ASSIGN.match(line)
            if a and a.group(1) == name:
                continue
            if any(not (line[: m.start()].endswith("$") or (line[: m.start()].endswith("${")
                                                             and not re.match(r":?=", line[m.end():])))
                   for m in mention.finditer(line)):
                break
        else:
            out[name] = sorted(words[name])
    return out


def _shell_words(text: str) -> list[str] | None:
    """The words of a shell text as the shell splits them, quotes taken off; None for a quote
    left open (a value that runs past what the call's pattern holds)."""
    words: list[str] = []
    cur: list[str] = []
    started = False
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if c in " \t\n":
            if started:
                words.append("".join(cur))
                cur, started = [], False
            i += 1
            continue
        started = True
        if c == "'":
            end = text.find("'", i + 1)
            if end < 0:
                return None
            cur.append(text[i + 1:end])
            i = end + 1
        elif c == '"':
            i += 1
            while True:
                if i >= n:
                    return None
                if text[i] == '"':
                    i += 1
                    break
                if text[i] == "\\" and i + 1 < n and text[i + 1] in '"\\$`':
                    cur.append(text[i + 1])
                    i += 2
                    continue
                cur.append(text[i])
                i += 1
        elif c == "\\" and i + 1 < n:
            cur.append(text[i + 1])
            i += 2
        else:
            cur.append(c)
            i += 1
    if started:
        words.append("".join(cur))
    return words


def _features_of(args: str, assigned: dict[str, str]) -> tuple[tuple[str, ...] | None, bool]:
    """(the features a cargo call's words ask, None for every one or for a value this reader cannot
    read; whether with the default set) (see `Call`). Words after `--` are the program's."""
    words = _shell_words(args)
    if words is None:
        return None, True
    values: list[str] = []
    every, default = False, True
    i = 0
    while i < len(words):
        w = words[i]
        if w == "--":
            break
        if w == "--all-features":
            every = True
        elif w == "--no-default-features":
            default = False
        elif w in ("--features", "-F"):
            if i + 1 >= len(words):
                every = True
            else:
                values.append(words[i + 1])
                i += 1
        elif w.startswith("--features="):
            values.append(w.split("=", 1)[1])
        elif w.startswith("-F") and len(w) > 2:
            values.append(w[2:])
        i += 1
    out: list[str] = []
    for v in values:
        v = _expand(v, assigned)
        if "$" in v or "`" in v:
            return None, default
        out.extend(x for x in re.split(r"[\s,]+", v) if x)
    return (None if every else tuple(out)), default


def _features_known(args: str, assigned: dict[str, str]) -> bool:
    """Whether `_features_of` reads every feature value of a cargo call's words."""
    return not _features_unread(args, assigned)


def _features_unread(args: str, assigned: dict[str, str]) -> str:
    """The first feature value of a cargo call's words this reader cannot read, as it stands after
    the text's assignments; empty when it reads them all."""
    words = _shell_words(args)
    if words is None:
        return "words this reader cannot split"
    for i, w in enumerate(words):
        if w == "--":
            break
        if w in ("--features", "-F"):
            if i + 1 >= len(words):
                return f"{w} with no value"
            value = words[i + 1]
        elif w.startswith("--features="):
            value = w.split("=", 1)[1]
        elif w.startswith("-F") and len(w) > 2:
            value = w[2:]
        else:
            continue
        value = _expand(value, assigned)
        if "$" in value or "`" in value:
            return value
    return ""


#: The targets each subcommand compiles of a package when its call names none
#: (`lane_graph.TARGET_KINDS`): `cargo test` checks its examples build. A subcommand not here
#: compiles, or reads, every target.
_DEFAULT_TARGETS: dict[str, frozenset[str]] = {
    "test": frozenset({"lib", "bins", "tests", "examples"}),
    "bench": frozenset({"lib", "bins", "benches"}),
    "build": frozenset({"lib", "bins"}),
    "check": frozenset({"lib", "bins"}),
    "clippy": frozenset({"lib", "bins"}),
    "doc": frozenset({"lib", "bins"}),
    "run": frozenset({"lib", "bins"}),
}
#: A word that names a kind of target, and the kind; `--doc` runs the library's documentation tests.
_KIND_FLAGS = {"--lib": "lib", "--bins": "bins", "--tests": "tests", "--examples": "examples",
               "--benches": "benches", "--doc": "lib"}
#: A word that names one target, and the table it is a target of.
_ONE_FLAGS = {"--bin": "bin", "--test": "test", "--example": "example", "--bench": "bench"}
#: The words whose value is the next word, or follows their `=`, and names no target: a value of
#: one may be a variable without leaving the targets unread.
_VALUE_FLAGS = frozenset({"-p", "--package", "--features", "-F", "--manifest-path", "--target", "--target-dir",
                          "--profile", "--message-format", "-j", "--jobs", "--config", "--color", "-Z",
                          "--exclude"})


#: The words that expand the arrays `wz_test_args` (scripts/lib/test_target.sh) sets: each names
#: the test target that holds the file the last `wz_test_args` named.
_TEST_ARRAYS = frozenset({"${WZ_TEST_ARGS[@]}", "${WZ_TEST_TARGET[@]}"})
#: A `wz_test_args <crate> <file> [test]` command, the crate and the file in its first two words.
_TEST_ARGS_CALL = re.compile(_COMMAND_LEAD + r"wz_test_args[ \t]+([^\s;&|)]+)[ \t]+([^\s;&|)]+)")
#: A word that opens a compound command, and one that closes it: what a line between them runs may
#: not run.
_BLOCK_OPEN = re.compile(_COMMAND_LEAD + r"(?:if|case|for|while|until|select)(?![\w-])")
_BLOCK_CLOSE = re.compile(_COMMAND_LEAD + r"(?:fi|esac|done)(?![\w-])")


def _targets_of(sub: str, args: str, held: tuple[str, ...] | None = None) -> frozenset[str] | None:
    """The targets a cargo call compiles of the packages it names (see `Call`): those its words
    name, else its subcommand's own set; None for every one (`--all-targets`, a subcommand not
    in `_DEFAULT_TARGETS`, a name given as a pattern, or a word this reader cannot read, which may
    name any). A word of `_TEST_ARRAYS` names the test target of each file of `held`
    (`testfile:<file>`, `lane_graph.untargeted`), the files the arrays may hold for the call's
    package; None when `held` is. Words after `--` are the program's."""
    words = _shell_words(args)
    if words is None:
        return None
    named: set[str] = set()
    i = 0
    while i < len(words):
        w = words[i]
        if w == "--":
            break
        flag, eq, value = w.partition("=")
        if flag in _VALUE_FLAGS:
            i += 1 if eq else 2
            continue
        if w in _TEST_ARRAYS and held:
            named.update(f"testfile:{name}" for name in held)
            i += 1
            continue
        if "$" in w or "`" in w or w == "--all-targets":
            return None
        if w in _KIND_FLAGS:
            named.add(_KIND_FLAGS[w])
        elif flag in _ONE_FLAGS:
            if not eq:
                if i + 1 >= len(words):
                    return None
                value = words[i + 1]
                i += 1
            if not value or value.startswith("-") or any(c in value for c in "$`*?["):
                return None
            named.add(f"{_ONE_FLAGS[flag]}:{value}")
        i += 1
    if named:
        return frozenset(named)
    return _DEFAULT_TARGETS.get(sub)


#: The subcommands that compile every target they build as a test, with the dev-dependencies.
_TEST_SUBCOMMANDS = frozenset({"test", "bench"})
#: The target kinds and tables that link a package's dev-dependencies.
_DEV_TARGETS = frozenset({"tests", "examples", "benches", "test", "example", "bench", "testfile"})
#: The profiles that build no target as a test: `--profile test` (or `bench`) checks the library
#: with `cfg(test)`, and a profile this reader cannot read may be one of those.
_PLAIN_PROFILES = frozenset({"dev", "release"})


def _compiles_dev(sub: str, args: str, targets: frozenset[str] | None) -> bool:
    """Whether a cargo call compiles a target that links its packages' dev-dependencies: a test or
    bench build (`cargo test`, `cargo bench`, a test or bench profile), or a test, example or
    bench target; True when this reader cannot tell (every target, a subcommand without a default
    set in `_DEFAULT_TARGETS`, a profile it cannot read). Words after `--` are the program's."""
    if targets is None or sub in _TEST_SUBCOMMANDS or sub not in _DEFAULT_TARGETS:
        return True
    if any(t.partition(":")[0] in _DEV_TARGETS for t in targets):
        return True
    words = _shell_words(args)
    if words is None:
        return True
    for i, w in enumerate(words):
        if w == "--":
            break
        flag, eq, value = w.partition("=")
        if flag == "--profile":
            value = value if eq else (words[i + 1] if i + 1 < len(words) else "")
            if value not in _PLAIN_PROFILES:
                return True
    return False


#: An array bound to a list (`local subsets=(`), its elements on the line or on those that follow.
_ARRAY_OPEN = re.compile(r"^\s*(?:local\s+|declare\s+-a\s+|readonly\s+)?([A-Za-z_]\w*)=\(")
#: A `for` over every element of an array, each one word (`for s in "${subsets[@]}"; do`).
_FOR_ARRAY = re.compile(r'^\s*for\s+([A-Za-z_]\w*)\s+in\s+"\$\{([A-Za-z_]\w*)\[@\]\}"\s*;\s*do\s*$')
_DO = re.compile(r"(?:^|[;\s])do(?=\s|$)")
_DONE = re.compile(r"(?:^|[;\s])done(?=[\s;)|&]|$)")


def _literal_arrays(lines: list[str]) -> dict[str, list[str]]:
    """Each array an executed shell text binds once, to a list of literal elements: its elements.
    One the text binds or changes any other way (a second binding, `+=`, an element assigned, a
    `read`, `mapfile`, `unset`) or whose list holds an expansion or a pattern is none."""
    found: dict[str, list[str] | None] = {}
    i = 0
    while i < len(lines):
        m = _ARRAY_OPEN.match(lines[i])
        if not m:
            i += 1
            continue
        name, text, j = m.group(1), lines[i][m.end():], i
        while ")" not in text.replace("\\)", "") and j + 1 < len(lines):
            j += 1
            text += "\n" + lines[j]
        inner, _, rest = text.rpartition(")")
        words = _shell_words(inner)
        literal = (words is not None and not rest.strip() and not any(c in inner for c in "$`*?[(")
                   and name not in found)
        found[name] = words if literal else None
        i = j + 1
    out: dict[str, list[str]] = {}
    body = "\n".join(lines)
    for name, words in found.items():
        if words is None:
            continue
        binds = re.findall(rf"(?<![\w$]){re.escape(name)}(?:\[[^\]]*\])?\+?=", body)
        changes = re.search(rf"\b(?:read|mapfile|readarray|unset|declare|typeset)\b[^\n]*(?<![\w$]){re.escape(name)}\b", body)
        if len(binds) == 1 and not changes:
            out[name] = words
    return out


#: A lane's statement that binds two arrays to the forms of a set of the lane forms' table
#: (`row_table.forms`): `_runci_forms_into NAMES FEATURES SET [BASE]` (scripts/run-ci.sh).
_FORMS_INTO = re.compile(r"^\s*_runci_forms_into\s+([A-Za-z_]\w*)\s+([A-Za-z_]\w*)\s+([\w.-]+)"
                         r"(?:\s+([\w.-]+))?\s*(?:\|\|.*)?$")
_FOR_INDEX = re.compile(r'^\s*for\s+([A-Za-z_]\w*)\s+in\s+"\$\{!([A-Za-z_]\w*)\[@\]\}"\s*;\s*do\s*$')


def _forms_parsed(tables: str | Sequence[str] | None) -> list[row_table.Table] | None:
    """The tables of lane forms `tables` (a text, or the texts of each), parsed; None where there is
    none, or one is no table."""
    texts = [] if tables is None else [tables] if isinstance(tables, str) else list(tables)
    try:
        return [row_table.parse(text) for text in texts] or None
    except row_table.Malformed:
        return None


#: A statement of a lane that names a set of the lane forms' tables, `_runci_forms_into` or
#: `_runci_form_of` (scripts/lib/lane-forms.sh), with the set.
_FORMS_NAMED = re.compile(r"^\s*_runci_form(?:s_into\s+\w+\s+\w+|_of\s+\w+)\s+([\w.-]+)", re.M)


def forms_tables_read(text: str, tables: dict[str, str]) -> set[str]:
    """The paths of `tables` (path -> text) that hold a set `text` names (`_FORMS_NAMED`): what a
    lane that runs the text reads its forms from. One that is no table is read by every such text."""
    names = set(_FORMS_NAMED.findall(text))
    if not names:
        return set()
    out: set[str] = set()
    for path, table in tables.items():
        try:
            if names & set(row_table.grouped(row_table.parse(table), "forms")):
                out.add(path)
        except row_table.Malformed:
            out.add(path)
    return out


#: A lane's statement that binds a variable to one form of a set of the lane forms' tables
#: (`row_table.form`): `_runci_form_of VAR SET MEMBER` (scripts/lib/lane-forms.sh).
_FORM_OF = re.compile(r'^(\s*)_runci_form_of\s+([A-Za-z_]\w*)\s+([\w.-]+)\s+("?)([^\s"|;&]+)\4\s*(?:\|\|.*)?$')
_MEMBER = re.compile(r"[\w.-]+")


def declared_form_values(text: str, tables: str | Sequence[str] | None) -> str:
    """A shell text with each `_FORM_OF` statement read as the assignment of the form's feature
    list to its variable, as the lane binds it: a member that is a word, its form; any other
    word, the one list every form of the set holds where they hold one, whichever the lane picks;
    else the variable bound to the member as written, so a call that reads the variable is unread
    by the word that decides it, and a function's parameter is read again with the word each call
    gives (`_given_calls`). A set the tables do not hold, or a member the set lacks, leaves the
    statement as it is: what it binds is then read by nothing."""
    if "_runci_form_of" not in text:
        return text
    parsed = _forms_parsed(tables)
    if parsed is None:
        return text
    out: list[str] = []
    for line in text.splitlines(keepends=True):
        bound = _FORM_OF.match(line.rstrip("\n"))
        if bound:
            indent, var, name, _, member = bound.groups()
            try:
                held: dict[str, str] | None = dict(row_table.forms(parsed, name))
            except row_table.Malformed:
                held = None
            if held is not None:
                word = (held.get(member) if _MEMBER.fullmatch(member)
                        else next(iter(held.values())) if len(set(held.values())) == 1 else f'"{member}"')
                if word is not None:
                    line = f"{indent}{var}={word}" + ("\n" if line.endswith("\n") else "")
        out.append(line)
    return "".join(out)


def declared_forms(text: str, table: str | Sequence[str] | None) -> str:
    """A shell text with each loop over the forms it binds from the lane forms' tables (`table`,
    one text or the texts of each; `_FORMS_INTO`, then `for i in "${!FEATURES[@]}"; do`)
    unrolled: its body once for each form, `${NAMES[i]}` and `${FEATURES[i]}` in it that form's name and feature list, as the
    lane builds them; any array the table bound is read at the loop's index in it, as bash reads
    it. A loop over an array the text binds another way too, or over a set the table does not
    hold, is left as it is, and so is a loop whose body binds its index. An array declared empty
    before the statement that fills it through its name is bound by that statement alone."""
    if table is None or "_runci_forms_into" not in text:
        return text
    parsed = _forms_parsed(table)
    if parsed is None:
        return text
    lines = text.splitlines()
    values: dict[str, list[str] | None] = {}
    filled_at: dict[str, int] = {}
    for at, line in enumerate(lines):
        bound = _FORMS_INTO.match(line)
        if not bound:
            continue
        try:
            got = row_table.forms(parsed, bound.group(3), bound.group(4))
        except row_table.Malformed:
            got = None
        names, features = bound.group(1), bound.group(2)
        for array, held in ((names, got and [n for n, _ in got]), (features, got and [f for _, f in got])):
            values[array] = held if array not in values or values[array] == held else None
            filled_at.setdefault(array, at)
    for array in list(values):
        empty = re.compile(rf"(?<![\w$]){re.escape(array)}=\(\)(?=\s|$)")
        body = "\n".join(empty.sub("", line) if at < filled_at[array] else line for at, line in enumerate(lines))
        other = re.search(rf"(?<![\w$]){re.escape(array)}(?:\[[^\]]*\])?\+?=", body) or re.search(
            rf"\b(?:read|mapfile|readarray|unset)\b[^\n]*(?<![\w$]){re.escape(array)}\b", body)
        if other or values[array] is None:
            values.pop(array)
    if not values:
        return text
    out: list[str] = []
    i = 0
    while i < len(lines):
        loop = _FOR_INDEX.match(lines[i])
        out.append(lines[i])
        i += 1
        if not loop or loop.group(2) not in values:
            continue
        index, depth, start = loop.group(1), 1, i
        while i < len(lines) and depth:
            depth += len(_DO.findall(lines[i])) - len(_DONE.findall(lines[i]))
            i += 1
        inside = lines[start:i - 1] if depth == 0 else lines[start:i]
        if depth or any(re.match(rf"^\s*(?:local\s+)?{index}=", line)
                        or (_REBINDS.search(line) and re.search(rf"(?<![\w$]){index}\b", line)) for line in inside):
            out.extend(lines[start:i])
            continue
        # As bash reads it: `${A[i]}` is the i-th form of any array the table bound, none past its end.
        use = re.compile(r"\$\{(" + "|".join(map(re.escape, values)) + rf")\[\$?{index}\]\}}")
        for k in range(len(values[loop.group(2)] or [])):
            out.extend(use.sub(lambda m: (values[m.group(1)] or [])[k:k + 1] and (values[m.group(1)] or [])[k] or "",
                               line) for line in inside)
        out.append(lines[i - 1])
    return "\n".join(out) + ("\n" if text.endswith("\n") else "")


def _array_loops(body: str) -> str:
    """An executed shell text with each `for` over a literal array (`_literal_arrays`) unrolled
    where its variable spells a command: a line of its body that names the variable unquoted
    (`cargo $s`) is that line once for each element, the element's words in its place. A loop
    whose variable its body binds again is left as it is."""
    lines = body.splitlines()
    arrays = _literal_arrays(lines)
    if not arrays:
        return body
    out: list[str] = []
    i = 0
    while i < len(lines):
        loop = _FOR_ARRAY.match(lines[i])
        out.append(lines[i])
        i += 1
        if not loop or loop.group(2) not in arrays:
            continue
        var, depth, start = loop.group(1), 1, i
        while i < len(lines) and depth:
            depth += len(_DO.findall(lines[i])) - len(_DONE.findall(lines[i]))
            i += 1
        inside = lines[start:i - 1] if depth == 0 else lines[start:i]
        use = re.compile(rf"\$(?:{var}\b|\{{{var}\}})")
        if any(re.match(rf"^\s*(?:local\s+|export\s+|readonly\s+)?{var}=", line)
               or (_REBINDS.search(line) and re.search(rf"(?<![\w$]){var}\b", line)) for line in inside):
            out.extend(lines[start:i])
            continue
        for line in inside:
            unquoted = [m for m in use.finditer(line) if line[: m.start()].count('"') % 2 == 0]
            if not unquoted:
                out.append(line)
                continue
            for element in arrays[loop.group(2)]:
                out.append("".join(
                    line[last.end() if k else 0:m.start()] + element
                    for k, (last, m) in enumerate(zip([None, *unquoted], unquoted))) + line[unquoted[-1].end():])
        out.extend(lines[i - 1:i] if depth == 0 else [])
    return "\n".join(out)


#: A shell text's declaration that variables of it name places outside the repository, which a
#: cargo call under one of them builds nothing of: `# lane-digest: outside NAME... -- why`.
_OUTSIDE_DECL = re.compile(r"^[ \t]*#[ \t]*lane-digest:[ \t]*outside\b(.*)$", re.M)
_OUTSIDE_FORM = re.compile(r"[ \t]+((?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*)[ \t]+--[ \t]+(\S.*)")
#: A shell text's declaration of the packages of the tree a cargo call in a package it generates
#: builds, the directory under a variable of it: `# lane-digest: builds PACKAGE... in NAME -- why`.
_BUILDS_DECL = re.compile(r"^[ \t]*#[ \t]*lane-digest:[ \t]*builds\b(.*)$", re.M)
_BUILDS_FORM = re.compile(r"[ \t]+((?:[\w-]+[ \t]+)+)in[ \t]+([A-Za-z_]\w*)[ \t]+--[ \t]+(\S.*)")
#: Either declaration's line, which a text cut into its functions is read with (`_given_calls`).
_CALLS_DECL = re.compile(r"^[ \t]*#[ \t]*lane-digest:[ \t]*(?:outside|builds)\b.*$", re.M)
#: Where a shell word that binds a variable starts: a line's start or an operator before it.
_BIND_AT = r"(?:^|(?<=[\s;&|(!]))(?:(?:local|export|readonly|declare|typeset)(?:[ \t]+-\w+)*[ \t]+)?"
_BINDS = re.compile(_BIND_AT + r"([A-Za-z_]\w*)(?:\[[^\]\n]*\])?\+?=", re.M)
_FOR_BINDS = re.compile(r"\bfor[ \t]+([A-Za-z_]\w*)[ \t]+in\b")
_DECLARES = re.compile(r"\b(?:read|mapfile|readarray|local|declare|typeset|export|readonly|unset)\b([^\n;|&]*)")
_PRINTF_V = re.compile(r"\bprintf[ \t]+-v[ \t]+([A-Za-z_]\w*)")


def _group_end(s: str, i: int) -> int | None:
    """The index of the parenthesis or brace that closes the one at `s[i]`, past quotes and
    nested expansions; None when it is not closed."""
    opening = s[i]
    closing = ")" if opening == "(" else "}"
    depth = 0
    while i < len(s):
        c = s[i]
        if c == "\\":
            i += 2
            continue
        if c == "'" and opening == "(":
            end = s.find("'", i + 1)
            if end < 0:
                return None
            i = end + 1
            continue
        if c == '"':
            end = _quote_end(s, i + 1)
            if end is None:
                return None
            i = end + 1
            continue
        if c == "$" and i + 1 < len(s) and s[i + 1] in "({":
            end = _group_end(s, i + 1)
            if end is None:
                return None
            i = end + 1
            continue
        if c == opening:
            depth += 1
        elif c == closing:
            depth -= 1
            if depth == 0:
                return i
        i += 1
    return None


def _quote_end(s: str, i: int) -> int | None:
    """The index of the double quote that closes a string whose text starts at `s[i]`."""
    while i < len(s):
        c = s[i]
        if c == "\\":
            i += 2
            continue
        if c == '"':
            return i
        if c == "$" and i + 1 < len(s) and s[i + 1] in "({":
            end = _group_end(s, i + 1)
            if end is None:
                return None
            i = end + 1
            continue
        i += 1
    return None


def _word_end(s: str, i: int, stops: str = " \t\n;&|)") -> int | None:
    """Where the shell word that starts at `s[i]` ends: the first character of `stops` outside its
    quotes and expansions; None for a quote or an expansion left open."""
    while i < len(s):
        c = s[i]
        if c in stops:
            return i
        if c == "\\":
            i += 2
            continue
        if c == "'":
            end = s.find("'", i + 1)
        elif c == '"':
            end = _quote_end(s, i + 1)
        elif c == "$" and i + 1 < len(s) and s[i + 1] in "({":
            end = _group_end(s, i + 1)
        elif c == "`":
            end = s.find("`", i + 1)
            end = None if end < 0 else end
        else:
            i += 1
            continue
        if end is None or end < 0:
            return None
        i = end + 1
    return len(s)


def _raw_words(text: str) -> list[str] | None:
    """The words of a shell text with their quotes and expansions as written; None for one left
    open."""
    out: list[str] = []
    i = 0
    while i < len(text):
        if text[i] in " \t\n":
            i += 1
            continue
        end = _word_end(text, i, " \t\n")
        if end is None:
            return None
        out.append(text[i:end])
        i = end
    return out


def _word_items(word: str) -> list[tuple[str, ...]]:
    """A shell word as what it joins: ("lit", text), ("var", name, what follows the name inside its
    braces), ("cmd", the command a substitution runs), or ("bad",) for what this reader does not
    read (a backquote, a positional or special parameter)."""
    items: list[tuple[str, ...]] = []
    quoted = False
    i = 0
    while i < len(word):
        c = word[i]
        if c == '"':
            quoted = not quoted
            i += 1
        elif c == "'" and not quoted:
            end = word.find("'", i + 1)
            end = len(word) if end < 0 else end
            items.append(("lit", word[i + 1:end]))
            i = end + 1
        elif c == "\\":
            items.append(("lit", word[i + 1:i + 2]))
            i += 2
        elif c == "$" and word.startswith("$(", i):
            end = _group_end(word, i + 1)
            if end is None:
                return items + [("bad",)]
            items.append(("cmd", word[i + 2:end]))
            i = end + 1
        elif c == "$" and word.startswith("${", i):
            end = _group_end(word, i + 1)
            name = re.match(r"[A-Za-z_]\w*", word[i + 2:end] if end is not None else "")
            if end is None or name is None:
                return items + [("bad",)]
            items.append(("var", name.group(0), word[i + 2 + name.end():end]))
            i = end + 1
        elif c == "$":
            name = re.match(r"[A-Za-z_]\w*", word[i + 1:])
            if name is None:
                items.append(("bad",))
                i += 2
            else:
                items.append(("var", name.group(0), ""))
                i += 1 + name.end()
        elif c == "`":
            return items + [("bad",)]
        else:
            items.append(("lit", c))
            i += 1
    return items


def _outside_item(item: tuple[str, ...], outside: Callable[[str], bool]) -> bool:
    """Whether an expansion of a word names a place outside the repository: a variable `outside`
    holds (a default or alternative it gives held to the same rule), or `$(cd W && pwd)` or
    `$(dirname W)` of a word W that does."""
    if item[0] == "var":
        rest = re.sub(r"^\[[@*]\]", "", item[2])
        if not outside(item[1]):
            return False
        op = re.match(r":?[-+=]", rest)
        return not rest or (op is not None and _outside_word(rest[op.end():], outside, empty=True))
    if item[0] == "cmd":
        m = (re.fullmatch(r"\s*cd[ \t]+(.+?)[ \t]*(?:&&|;)[ \t]*pwd(?:[ \t]+-[PL])?\s*", item[1])
             or re.fullmatch(r"\s*dirname[ \t]+(.+?)\s*", item[1]))
        return m is not None and _outside_word(m.group(1), outside, empty=False)
    return False


def _outside_word(word: str, outside: Callable[[str], bool], empty: bool) -> bool:
    """Whether a shell word names a place outside the repository: it starts with an expansion
    that does (`_outside_item`), and joins only text and such expansions to it. An empty word
    is one where `empty` says so."""
    items = [it for it in _word_items(word) if it != ("lit", "")]
    if not items:
        return empty
    return items[0][0] != "lit" and all(it[0] == "lit" or _outside_item(it, outside) for it in items)


def _bindings(body: str, name: str) -> list[list[str] | None]:
    """The words each binding of `name` in an executed shell text gives it: an assignment (an
    array's elements), a `for` over words; None for one whose value is input (`read`, `mapfile`,
    `printf -v`) or a value left open."""
    out: list[list[str] | None] = []
    escaped = re.escape(name)
    quoted = _quoted(body)
    for m in re.finditer(_BIND_AT + escaped + r"(?:\[[^\]\n]*\])?\+?=", body, re.M):
        if quoted[m.start()]:
            continue
        i = m.end()
        if body.startswith("(", i):
            end = _group_end(body, i)
            out.append(None if end is None else _raw_words(body[i + 1:end]))
        else:
            end = _word_end(body, i)
            out.append(None if end is None else [body[i:end]])
    for m in re.finditer(rf"\bfor[ \t]+{escaped}[ \t]+in\b", body):
        if quoted[m.start()]:
            continue
        stop = re.compile(r";|\bdo\b|\n").search(body, m.end())
        out.append(_raw_words(body[m.end():stop.start() if stop else len(body)]))
    if re.search(rf"\b(?:read|mapfile|readarray)\b[^\n;|&]*(?<![\w$]){escaped}\b|\bprintf[ \t]+-v[ \t]+{escaped}\b", body):
        out.append(None)
    return out


def _bound(body: str) -> frozenset[str]:
    """Every variable an executed shell text binds where the reader sees it (an assignment, a
    `for`, a `read`), a superset: the others hold what the environment or an `eval` gives."""
    quoted = _quoted(body)
    names = {m.group(1) for pattern in (_BINDS, _FOR_BINDS, _PRINTF_V) for m in pattern.finditer(body)
             if not quoted[m.start(1)]}
    for m in _DECLARES.finditer(body):
        if quoted[m.start()]:
            continue
        for word in _raw_words(m.group(1)) or []:
            bound = re.match(r"([A-Za-z_]\w*)(?:\[[^\]]*\])?(?:\+?=|$)", word)
            if bound:
                names.add(bound.group(1))
    return frozenset(names)


@functools.lru_cache(maxsize=None)
def outside_names(text: str) -> tuple[frozenset[str], tuple[str, ...]]:
    """(the variables a shell text declares to name places outside the repository, what of its
    declarations does not hold). A declaration is a comment `# lane-digest: outside NAME... --
    why`; it holds where every binding of each name gives it only expansions of the environment,
    of an `eval` (a variable the text binds nowhere the reader sees) or of a declared name, with
    text after them (`_outside_word`). What the declaration states, the script enforces when it
    runs (an oracle's checkout that must name the upstream tag it is built from); this reader
    checks only that no value of the tree's own reaches the names."""
    declared: set[str] = set()
    bad: list[str] = []
    for m in _OUTSIDE_DECL.finditer(text):
        form = _OUTSIDE_FORM.fullmatch(m.group(1))
        if form is None:
            bad.append(f"{m.group(0).strip()!r} is not `# lane-digest: outside NAME... -- why`")
        else:
            declared.update(form.group(1).split())
    if not declared:
        return frozenset(), tuple(bad)
    body = executed(text)
    bound = _bound(body)

    def outside(name: str) -> bool:
        return name in declared or name not in bound

    for name in sorted(declared):
        for words in _bindings(body, name):
            if words is None:
                bad.append(f"{name} is bound to input or to a value left open")
                continue
            bad.extend(f"{name} is bound to {word}, which is no expansion of the environment or of a declared name"
                       for word in words if not _outside_word(word, outside, empty=True))
    return frozenset(declared), tuple(bad)


@functools.lru_cache(maxsize=None)
def generated_builds(text: str) -> tuple[dict[str, tuple[str, ...]], tuple[str, ...]]:
    """(the packages of the tree a cargo call under each variable a shell text declares builds,
    what of its declarations does not hold). A declaration is a comment `# lane-digest: builds
    PACKAGE... in NAME -- why`: NAME holds the directory of a package the text generates when it
    runs, whose manifest no tree has, and the packages are those of the tree that manifest names.
    The call is read as their build with every feature, which is no less than what it builds; a
    package no workspace has leaves it unresolved, as a `-p` of that name does. A declaration
    holds where it has the form, the text binds NAME, no other declares it, and a cargo call
    that names no package is under it, so one whose call is gone is told."""
    made: dict[str, tuple[str, ...]] = {}
    bad: list[str] = []
    for m in _BUILDS_DECL.finditer(text):
        form = _BUILDS_FORM.fullmatch(m.group(1))
        if form is None:
            bad.append(f"{m.group(0).strip()!r} is not `# lane-digest: builds PACKAGE... in NAME -- why`")
        elif form.group(2) in made:
            bad.append(f"{form.group(2)} has two declarations of what a call under it builds")
        else:
            made[form.group(2)] = tuple(form.group(1).split())
    if made:
        bound = _bound(executed(text))
        under = {call.generated for call in cargo_calls(text)}
        bad.extend(f"no cargo call that names no package is under {name}, or the text does not bind it"
                   for name in made if name not in bound or name not in under)
    return made, tuple(bad)



def cargo_calls(text: str, scope: tuple[tuple[str, str], ...] = ()) -> list[Call]:
    """Every cargo call of an executed shell text (see `_cargo_calls`); `scope` is what the text
    that defines it binds once (`text_constants`), which a function defined in a body sees."""
    return list(_cargo_calls(text, scope))


def text_constants(text: str) -> tuple[tuple[str, str], ...]:
    """Each variable a shell text binds exactly once, by a plain assignment of a value whose
    variables are such constants too, with that value: what a function the text defines sees of
    it whenever it runs. A variable bound twice, or by any other way, is none."""
    body = executed(text)
    counts: dict[str, int] = {}
    for m in re.finditer(r"(?:^|[\s;(])(?:local\s+|export\s+|readonly\s+|declare\s+(?:-\w+\s+)?)?([A-Za-z_]\w*)\+?=", body):
        counts[m.group(1)] = counts.get(m.group(1), 0) + 1
    for m in re.finditer(r"\b(?:read|for|mapfile|readarray)\s+(?:-\w+\s+)*([A-Za-z_]\w*)", body):
        counts[m.group(1)] = counts.get(m.group(1), 0) + 2
    out: dict[str, str] = {}
    for line in body.splitlines():
        a = _ASSIGN.match(line)
        if a and counts.get(a.group(1)) == 1:
            value = _expand(a.group(3), out)
            if "$" not in value and "`" not in value:
                out[a.group(1)] = value
    return tuple(sorted(out.items()))


@functools.lru_cache(maxsize=None)
def _cargo_calls(text: str, scope: tuple[tuple[str, str], ...] = ()) -> tuple[Call, ...]:
    """Every cargo call of an executed shell text (see `Call`). A selector that is the variable
    of a `for` over literal words (`for crate in a b; do ... -p "$crate"`) names every word of
    every such `for` since the variable was last bound another way (a `read`, a `local`, an
    assignment, a `for` over anything else), a superset of what it holds; one the text binds only
    by plain assignments of a literal word names every such word (`_constant_words`). A call whose
    selector holds any other variable is unresolved and says why. A `for` over an array the text
    binds once to literal elements is read as one call for each element (`_array_loops`). A
    call inside a quoted string is read only when it names
    its packages, since an `echo` mentions cargo far more often than a `bash -c` runs it. The directory
    is a `cd` earlier on the call's line, or else the last line that is a `cd` alone (one inside a
    subshell starts with its parenthesis and is not read), with the text's plain assignments
    substituted."""
    out: list[Call] = []
    assigned: dict[str, str] = {}
    # What the text that defines this one binds once is seen by its features (`text_constants`);
    # the packages and the directory are read from this text's own bindings alone.
    seen = dict(scope)
    looped: dict[str, list[str]] = {}
    last_cd: str | None = None
    last_cd_raw: str | None = None
    # What the arrays of `wz_test_args` may hold: (crate, file) of each statement that may have set
    # them last, None for one whose words this reader cannot read or before any. A statement the
    # text runs whatever happens (the first word of a line outside every compound command, after
    # a line that does not end in an operator) replaces what they held; any other adds to it.
    holds: list[tuple[str, str] | None] = [None]
    depth = 0
    before = ""
    body = _array_loops(executed(text))
    constant = _constant_words(body)
    declared = outside_names(text)[0]
    generated = {form.group(2): tuple(form.group(1).split())
                 for form in map(_BUILDS_FORM.fullmatch, _BUILDS_DECL.findall(text)) if form}
    for line in body.splitlines():
        for given in _TEST_ARGS_CALL.finditer(line):
            words = [_LITERAL_WORD.fullmatch(w) for w in given.groups()]
            got = (words[0].group(2), words[1].group(2)) if words[0] and words[1] else None
            sure = (depth == 0 and given.start() == 0 and re.match(r"\s*wz_test_args\b", line)
                    and not re.search(r"(?:&&|\|\|?)\s*$", before))
            holds = [got] if sure else [*holds, got]
        # A mention this reader does not read as a command (in a string, with no file) may set them.
        if "wz_test_args" in line and not _TEST_ARGS_CALL.search(line):
            holds = [*holds, None]
        depth = max(0, depth + len(_BLOCK_OPEN.findall(line)) - len(_BLOCK_CLOSE.findall(line)))
        if line.strip():
            before = line
        a = _ASSIGN.match(line)
        if a:
            assigned[a.group(1)] = _expand(a.group(3), assigned)
        loop = _FOR.match(line)
        if loop:
            words = [_LITERAL_WORD.fullmatch(w) for w in loop.group(2).split()]
            if words and all(words):
                looped.setdefault(loop.group(1), []).extend(w.group(2) for w in words if w)
            else:
                looped.pop(loop.group(1), None)
        else:
            for name in list(looped):
                if re.match(rf"^\s*(?:local\s+|export\s+|readonly\s+)?{name}=", line) or (
                        _REBINDS.search(line) and re.search(rf"(?<![\w${{]){name}(?![\w}}])", line)):
                    looped.pop(name)
        bare = re.match(r"^\s*cd\s+[\"']?([^\s\"';&|)]+)[\"']?\s*$", line)
        if bare:
            last_cd = _expand(bare.group(1), assigned)
            last_cd_raw = bare.group(1)
        for m in _CARGO.finditer(line):
            # `for tool in git cargo rustfmt` lists words; a `cargo` among them runs nothing.
            if loop and loop.start(2) <= m.start() < loop.end(2):
                continue
            quoted = line[: m.start()].count('"') % 2 == 1
            if not m.group(1)[0].isalpha():
                # A subcommand a word computes: what it builds or reads is not on the line.
                if not quoted:
                    word = m.group(1)
                    why = (f"{FORWARDS_WHY} ({word})" if _FORWARDED.fullmatch(word)
                           else f"cargo runs a subcommand a word computes ({word})")
                    cds = _CD.findall(line[: m.start()])
                    out.append(Call("?", (), None, False, _expand(cds[-1], assigned) if cds else last_cd, why, None, True,
                                    said=m.group(0)))
                continue
            toks = [t.strip("\"'") for t in m.group(2).split()]
            packages: list[str] = []
            manifest_raw: str | None = None
            whole = False
            bad = ""
            i = 0
            while i < len(toks):
                tok = toks[i]
                value: str | None = None
                if tok in ("-p", "--package") and i + 1 < len(toks):
                    value = toks[i + 1]
                    i += 1
                elif tok.startswith("--package="):
                    value = tok.split("=", 1)[1]
                elif tok.startswith("-p") and len(tok) > 2 and not tok.startswith("--"):
                    value = tok[2:]
                elif tok == "--manifest-path" and i + 1 < len(toks):
                    manifest_raw = toks[i + 1]
                    i += 1
                elif tok.startswith("--manifest-path="):
                    manifest_raw = tok.split("=", 1)[1]
                elif tok in ("--workspace", "--all"):
                    whole = True
                elif m.group(1) == "install" and tok == "--path" and i + 1 < len(toks):
                    # `cargo install --path DIR` builds the package whose manifest is in DIR.
                    manifest_raw = posixpath.join(toks[i + 1], "Cargo.toml")
                    i += 1
                elif m.group(1) == "install" and tok.startswith("--path="):
                    manifest_raw = posixpath.join(tok.split("=", 1)[1], "Cargo.toml")
                if value is not None:
                    var = re.fullmatch(r"\$\{?([A-Za-z_]\w*)\}?", value)
                    if var and var.group(1) in looped:
                        packages.extend(looped[var.group(1)])
                    elif var and var.group(1) in constant:
                        packages.extend(constant[var.group(1)])
                    else:
                        packages.append(value)
                        if "$" in value or "`" in value or not value:
                            bad = f"cargo {m.group(1)} names its packages through a variable ({value or 'nothing'})"
                i += 1
            cds = _CD.findall(line[: m.start()])
            cwd = _expand(cds[-1], assigned) if cds else last_cd
            if quoted and not packages and manifest_raw is None:
                continue
            manifests = [None] if manifest_raw is None else _word_values(manifest_raw, assigned, looped, constant)
            features, default = _features_of(m.group(2), {**seen, **assigned})
            held = (tuple(sorted({h[1] for h in holds if h is not None}))
                    if all(h is not None and [h[0]] == packages for h in holds) else None)
            targets = _targets_of(m.group(1), m.group(2), held)
            dev = _compiles_dev(m.group(1), m.group(2), targets)
            cwd_raw = cds[-1] if cds else last_cd_raw

            def under(names: frozenset[str]) -> bool:
                # Whether the call's manifest, or its directory where no manifest takes it
                # elsewhere, is under one of the variables.
                return bool(names) and (
                    (manifest_raw is not None and _outside_word(manifest_raw, names.__contains__, empty=False))
                    or (cwd_raw is not None and _outside_word(cwd_raw, names.__contains__, empty=False)
                        and (manifest_raw is None or not manifest_raw.startswith(("/", "$")))))
            outside = under(declared)
            into = next((name for name in generated if not packages and not outside and under(frozenset({name}))), "")
            if into:
                out.append(Call(m.group(1), generated[into], None, False, None, "", features_known=False,
                                said=m.group(0), generated=into))
                continue
            unread = _features_unread(m.group(2), {**seen, **assigned})
            out.extend(Call(m.group(1), tuple(packages), manifest, whole, cwd, bad, features, default, targets,
                            outside, dev, not unread, unread, m.group(0))
                       for manifest in manifests)
    return tuple(out)


def _word_values(raw: str, assigned: dict[str, str], looped: dict[str, list[str]],
                 constant: dict[str, list[str]]) -> list[str]:
    """The values a word of a cargo call can hold, sorted: each variable a `for` over literal
    words binds (`looped`) or the text binds only to literal words (`_constant_words`) put in at
    each of its words, as a selector's are, then the text's plain assignments (`_expand`). A
    variable bound any other way, or expanded with an operator (`${x:-d}`), stays in the word."""
    values = [raw]
    for name in sorted({v.group(1) for v in _VAR.finditer(raw)}):
        words = looped.get(name) or constant.get(name)
        if not words:
            continue
        use = re.compile(rf"\$(?:{re.escape(name)}(?!\w)|\{{{re.escape(name)}\}})")
        values = [use.sub(lambda _m, w=w: w, v) for v in values for w in words]
    return sorted({_expand(v, assigned) for v in values})


# -- one tree's context --------------------------------------------------------------------------


class Ctx(NamedTuple):
    tree: GitTree
    text: str
    #: each top-level function of the dispatch script, its definition without comments
    funcs: dict[str, str]
    #: the dispatch script's code outside its functions, without comments and dispatch lines
    preamble: str
    dispatch: dict[str, str]
    decls: dict[str, lane_decl.LaneDecl]
    hosted: dict[str, runci_plan.Hosted]
    #: every directory of the tree's paths (`lane_graph.tree_dirs`)
    dirs: frozenset[str]
    spaces: dict[str, lane_graph.Workspace]
    #: the lanes whose entry is another tree's (`context(..., decls_from=...)`)
    borrowed: frozenset[str] = frozenset()


_CTX: dict[tuple[str, str], Ctx] = {}
#: Commit ids already read: an id names one commit for good, a ref name does not.
_COMMITS: set[tuple[str, str]] = set()
_COMMIT_ID = re.compile(r"[0-9a-f]{40}")


def _commit_of(root: Path, rev: str) -> str:
    """The commit `rev` names. A commit id asked again is not asked of git again."""
    key = (str(root), rev)
    if key in _COMMITS:
        return rev
    commit = git(root, "rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}").decode().strip()
    if commit == rev and _COMMIT_ID.fullmatch(rev):
        _COMMITS.add(key)
    return commit


#: The hosted runs by the texts of the workflows (`_hosted`).
_HOSTED: dict[tuple[str | None, ...], dict[str, runci_plan.Hosted]] = {}
#: The dispatch script's functions by its text, and the declaration's entries by its text.
_SHELLS: dict[str, ShellDefs] = {}
_DECLS: dict[str, dict[str, lane_decl.LaneDecl]] = {}


def _hosted(tree: GitTree) -> dict[str, runci_plan.Hosted]:
    """The hosted runs of the tree's workflows, read once per text of them: a base and a change
    that leaves them alone share one reading."""
    texts = tuple(tree.text(path) for path in WORKFLOWS)
    if texts not in _HOSTED:
        kept = _kept("hosted", texts)
        try:
            _HOSTED[texts] = {lane: runci_plan.Hosted(dict(h["env"]), [(dict(e), list(argv)) for e, argv in h["prep"]])
                              for lane, h in kept.items()}
        except (KeyError, TypeError, ValueError, AttributeError):
            _HOSTED[texts] = _read_hosted(tree, texts)
            _keep("hosted", texts, {lane: {"env": h.env, "prep": [[e, argv] for e, argv in h.prep]}
                                    for lane, h in _HOSTED[texts].items()})
    return _HOSTED[texts]


#: Where readings of a tree's context are kept between runs, by the texts they read: the dispatch
#: script's functions, the declaration's entries and the hosted runs of the workflows, each under
#: the sha256 of its texts and the reader's code (`_reader_version`); None keeps them in this
#: process only. In the clone's plan store (`plan_store.py`).
CONTEXT_STORE: Path | None = plan_store.store("lane-digest/context")


def _context_file(kind: str, texts: tuple[str | None, ...]) -> Path | None:
    if CONTEXT_STORE is None:
        return None
    name = _sha(json.dumps([kind, *texts]).encode("utf-8", "surrogateescape"))
    return CONTEXT_STORE / _reader_version()[:16] / kind / f"{name}.json"


def _kept(kind: str, texts: tuple[str | None, ...]) -> object:
    """What `_keep` kept of `texts` as `kind`; None where it kept nothing. A caller that cannot
    read it as its kind reads the texts itself."""
    path = _context_file(kind, texts)
    if path is None:
        return None
    try:
        return json.loads(plan_store.read_text(path))
    except FileNotFoundError:
        return None
    except (OSError, ValueError):
        COUNTS["unreadable"] += 1
        return None


def _keep(kind: str, texts: tuple[str | None, ...], doc: object) -> None:
    path = _context_file(kind, texts)
    if path is None:
        return
    try:
        plan_store.write_text(path, json.dumps(doc))
    except OSError:
        # The store saves work; a run that cannot write it reads the texts itself next time.
        COUNTS["unwritten"] += 1
    else:
        COUNTS["written"] += 1


def _read_hosted(tree: GitTree, texts: tuple[str | None, ...]) -> dict[str, runci_plan.Hosted]:
    try:
        import yaml  # the planner's workflows are read with PyYAML, as runci_plan reads them
    except ImportError as err:
        raise DigestError(f"PyYAML is needed to read {', '.join(WORKFLOWS)}: {err}") from err
    docs = []
    for path, text in zip(WORKFLOWS, texts):
        if text is None:
            continue
        try:
            docs.append(yaml.safe_load(text) or {})
        except yaml.YAMLError as err:
            raise DigestError(f"{path} at {tree.commit[:12]} does not parse: {err}") from err
    if not docs:
        raise DigestError(f"no hosted workflow ({', '.join(WORKFLOWS)}) at {tree.commit[:12]}")
    return runci_plan.hosted_runs(docs)


def context(root: Path, rev: str, *, decls_from: str | None = None) -> Ctx:
    """The tree of `rev` read once: its dispatch table, declaration, hosted jobs and workspaces.

    With `decls_from`, a lane the tree's own declaration has no entry for is declared by the
    entry of the tree of `decls_from` (see "Comparing two trees"); the tree's own entries stand."""
    commit = _commit_of(root, rev)
    key = (str(Path(root).resolve()), commit)
    if key not in _CTX:
        _CTX[key] = _read_context(root, rev, commit)
    ctx = _CTX[key]
    if decls_from is None:
        return ctx
    lent = {lane: e for lane, e in context(root, decls_from).decls.items() if lane not in ctx.decls}
    return ctx._replace(decls={**ctx.decls, **lent}, borrowed=frozenset(lent)) if lent else ctx


def _read_context(root: Path, rev: str, commit: str) -> Ctx:
    tree = GitTree(root, commit)
    text = tree.text(RUNCI)
    if text is None:
        raise DigestError(f"{RUNCI} is not in the tree of {rev}")
    # What two trees share is read once: a change to sources leaves the script, the declaration,
    # the workflows, the paths and the cargo graph as they were.
    if text not in _SHELLS:
        kept = _kept("shell", (text,))
        try:
            _SHELLS[text] = ShellDefs(dict(kept["funcs"]), kept["top"])
        except (KeyError, TypeError, ValueError):
            try:
                _SHELLS[text] = parse_shell(text)
            except ShellParseError as err:
                raise DigestError(f"{RUNCI} at {commit[:12]} does not parse ({err}): no lane of it can run, "
                                  f"so none has a digest") from err
            _keep("shell", (text,), _SHELLS[text]._asdict())
    shell = _SHELLS[text]
    dispatch = {m.group(1): m.group(2) for m in runci_plan.DISPATCH.finditer(text)}
    decl = tree.text(lane_decl.DECL_PATH) or ""
    if decl not in _DECLS:
        kept = _kept("decls", (decl,))
        try:
            _DECLS[decl] = {e[0]: lane_decl.LaneDecl(e[0], e[1], e[2], e[3], tuple(e[4]), tuple(e[5]), tuple(e[6]), e[7],
                                                      e[8], None if e[9] is None else (e[9][0], e[9][1]), e[10],
                                                      e[11], e[12], None if e[13] is None else (e[13][0], e[13][1]))
                            for e in kept}
        except (KeyError, TypeError, ValueError, IndexError):
            entries, _findings = lane_decl.parse(decl)
            _DECLS[decl] = {e.id: e for e in entries}
            _keep("decls", (decl,), [list(e) for e in entries])
    return Ctx(tree, text, shell.funcs, shell.top, dispatch, dict(_DECLS[decl]), _hosted(tree),
               lane_graph.tree_dirs(tree), lane_graph.workspaces(tree))


# -- one lane's analysis -------------------------------------------------------------------------


#: The view a file is listed with when the lane reads only that it is there: a path that decides
#: which targets cargo discovers, for a lane that reads the package graph.
PRESENT = "present"
#: What a part of a lane of `runci_plan.LEG_TABLE_PARTED` lists its table of legs with in place of
#: its blob: this prefix and the sha256 of its legs' names and rows (`_leg_narrow`).
LEG_ROWS = "leg-rows:"
#: The budgets of the python tools and the module that holds a tool to its own, which every tool
#: imports: a unit that reads the table through that module alone reads the rows of the tools it runs,
#: and lists the table with this prefix and their sha256 in place of its blob (`_table_view`).
TOOL_HOLDER = "scripts/lib/tool_memory.py"
TOOL_TABLE = posixpath.join(posixpath.dirname(TOOL_HOLDER), tool_memory.TABLE)
TOOL_ROWS = "tool-rows:"
#: The key of `Analysis.why` that says the unit's scripts read it so (`_by_tools_alone`).
BY_TOOLS = "tool rows"
#: What a script that reads the table by itself says of it.
_TABLE_READER = re.compile(r"tool_budgets|tool_memory\.(?:TABLE|read_table|parse)\b|from tool_memory import")

#: The tables a lane of `runci_plan.LEG_TABLE_PARTED` deals its legs to shards by. A part is one build
#: on no shard, which opens neither (`nondefault_legs.weights_of`), so no part's key holds them.
LEG_WEIGHTS = ("scripts/lib/c1bnl_leg_weights.tsv", "scripts/lib/c1bnl_build_weights.tsv")


class Analysis(NamedTuple):
    #: the spec's `runci`: the definitions the lane runs, or why the dispatch script is an input whole
    runci: dict
    scripts: dict[str, str]
    files: set[str]
    links: dict[str, str]
    lock: list[str]
    opaque: list[str]
    #: what a file of `files` is listed with in place of its blob (`lane_graph.test_free`, or
    #: `PRESENT` where the lane reads only that it is there)
    views: dict[str, str]
    #: the paths whose content the analysis read beyond the tree's context (`_carried`): the
    #: scripts it read, every file of the packages it builds, test code too, each source or
    #: Python script those name, and the declarations whose rows say what it builds or makes
    reads: frozenset[str] = frozenset()
    #: what made the files of `files` inputs, for `explain` (`_origin`): "named:<path>", a file
    #: or directory, to the readings that name it, each [the text, the text whose reading queued
    #: that one or ""]; "glob:<pattern>" for each glob the entry declares; "graph" to the readings
    #: that ask cargo about it; "build:<root>" to the packages it builds there; "tests" to
    #: [root, key, the targets or None for every one] of each package a `cargo test` runs the
    #: tests of (`narrow`)
    why: dict[str, list] = {}
    #: the text that first ran, imported or declared each text the analysis read
    via: dict[str, str] = {}
    #: what the analysis asked of the tree's paths, by its name (`git_tree.gather`): a tree that
    #: adds or removes a path changes the analysis only where it answers one of the questions
    #: otherwise (`_carried`)
    probes: str = ""


def _split_id(lane_id: str) -> tuple[str, str | None]:
    lane, _, part = lane_id.partition(":")
    return lane, (part or None)


def _workspace_of(ctx: Ctx, directory: str) -> str | None:
    """The workspace root a directory is in: the deepest root holding it; None for a directory outside
    the tree, which the workspace at the tree's root does not hold either."""
    if directory.startswith("/") or directory.split("/")[0] == "..":
        return None
    best = None
    for root in ctx.spaces:
        if directory == root or directory.startswith(root + "/") or root == "":
            if best is None or len(root) > len(best):
                best = root
    return best


def _clean_path(path: str) -> str | None:
    path = _ROOT_VARS.sub("", path)
    if "$" in path or "`" in path:
        return None
    return posixpath.normpath(path)


def _in_gitlink(ctx: Ctx, path: str) -> str | None:
    """The submodule gitlink a path lies in, or None."""
    return next((g for g in ctx.tree.gitlinks() if path == g or path.startswith(g + "/")), None)


def _manifest_dir(ctx: Ctx, cwd: str, root: str) -> str:
    """The directory of the manifest cargo reads in `cwd`, a directory of the workspace at `root`: the
    nearest one up from it, as cargo looks for it. A directory between the root and the packages
    (`crates/`) holds none, so a call there is the workspace's own."""
    place = cwd
    while place != root and f"{place}/Cargo.toml" not in ctx.tree.entries:
        place = posixpath.dirname(place)
    return place


def _resolve_call(ctx: Ctx, call: Call) -> tuple[list[tuple[str, str]], list[str], str]:
    """(the (workspace, package key) pairs a cargo call builds, the submodule gitlinks it builds
    in, why it cannot be read or "")."""
    if call.outside:
        # It builds in a place its text declares outside the repository (`outside_names`).
        return [], [], ""
    if call.unresolved:
        return [], [], call.unresolved
    if call.sub == "install" and call.manifest is None:
        # Without `--path`, `cargo install` builds a crate of a registry or of a git url, in a
        # directory of its own: nothing of the tree.
        return [], [], ""
    if call.manifest is not None:
        manifest = _clean_path(call.manifest)
        if manifest is None:
            return [], [], f"cargo {call.sub} --manifest-path {call.manifest} is computed"
        link = _in_gitlink(ctx, manifest)
        if link is not None:
            return [], [link], ""
        cwd = _clean_path(call.cwd) if call.cwd else None
        # A call with no `cd` this reader sees runs at the root or, through a helper that enters it
        # (`_runci_guarded_test`), in crates/; a manifest given relative to crates/ climbs out of it.
        tried = [posixpath.normpath(m) for m in
                 ([posixpath.join(cwd, manifest)] if cwd else []) + [manifest, f"crates/{manifest}"]]
        found = next((m for m in tried if m in ctx.tree.entries), None)
        if found is None:
            return [], [], f"cargo {call.sub} --manifest-path {call.manifest} names no tracked manifest"
        directory = posixpath.dirname(found)
        root = _workspace_of(ctx, directory)
        if root is None:
            return [], [], f"{found} is in no workspace with a lock"
        ws = ctx.spaces[root]
        if call.packages:
            pairs = [(root, k) for name in call.packages for k in ws.find(name)]
        else:
            name = lane_graph.package_name(ctx.tree.text(found) or "")
            pairs = [(root, k) for k in (ws.members if (name is None or call.whole) else ws.find(name))]
        return (pairs, [], "") if pairs else ([], [], f"{found} builds no package of {root}/Cargo.lock")
    cwd = _clean_path(call.cwd) if call.cwd else None
    if call.packages:
        # In a directory of a workspace that has the package, cargo builds it there; elsewhere the
        # package is read where it is a member.
        here = _workspace_of(ctx, cwd) if cwd else None
        local = ctx.spaces[here] if here is not None else None
        pairs: list[tuple[str, str]] = []
        missing: list[str] = []
        for name in call.packages:
            got = [(here, k) for k in local.find(name) if not local.packages[k].source] if local else []
            got = got or lane_graph.resolve(ctx.spaces, name)
            pairs.extend(got)
            if not got:
                missing.append(name)
        if missing:
            return [], [], f"cargo {call.sub} -p {', '.join(missing)}: no workspace has the package"
        return pairs, [], ""
    if cwd is None:
        return [], [], f"cargo {call.sub} with no package and no directory this reader can see"
    link = _in_gitlink(ctx, cwd)
    if link is not None:
        return [], [link], ""
    root = _workspace_of(ctx, cwd)
    if root is None:
        return [], [], f"cargo {call.sub} in {cwd}, which is in no workspace with a lock"
    ws = ctx.spaces[root]
    place = _manifest_dir(ctx, cwd, root)
    if place == root or call.whole:
        return [(root, k) for k in ws.members], [], ""
    name = lane_graph.package_name(ctx.tree.text(f"{place}/Cargo.toml") or "")
    pairs = [(root, k) for k in ws.find(name)] if name else []
    return (pairs, [], "") if pairs else ([], [], f"cargo {call.sub} in {cwd}, which is no package of {root or '.'}")


def _every_package(ctx: Ctx, declared: tuple[str, ...] = ()) -> tuple[list[tuple[str, str]], list[str]]:
    """What a cargo call whose words do not say what it builds can build, run from any directory:
    every member of every workspace with a lock, whose closures hold what else of the tree a
    package reaches, and every submodule, where a manifest a computed word names may be. ((the
    workspace, package key) pairs, the submodule gitlinks). Of a script that says which workspaces
    its calls build in (`cargo_workspaces`), every member of the `declared` ones, and no submodule."""
    pairs = [(root, key) for root in declared or sorted(ctx.spaces) for key in ctx.spaces[root].members]
    return pairs, [] if declared else sorted(ctx.tree.gitlinks())


#: A python script's declaration of the workspaces its cargo calls build in, "." for the tree's own:
#: `# lane-digest: builds in WORKSPACE... -- why`.
_IN_FORM = re.compile(r"[ \t]+in((?:[ \t]+[\w./-]+)+)[ \t]+--[ \t]+(\S.*)")
#: Its declaration of those below a directory that it names and builds nothing in: `# lane-digest: names DIR... -- why`.
_NAMES_DECL = re.compile(r"^[ \t]*#[ \t]*lane-digest:[ \t]*names\b(.*)$", re.M)
_NAMES_FORM = re.compile(r"((?:[ \t]+[\w./-]+)+)[ \t]+--[ \t]+(\S.*)")


@functools.lru_cache(maxsize=None)
def cargo_workspaces(text: str, roots: frozenset[str]) -> tuple[tuple[str, ...], tuple[str, ...]]:
    """(the workspaces a python script declares its cargo calls build in, what of its declaration does not hold):
    read of a call whose words do not say what it builds (`_every_package`), as `generated_builds` is of a
    shell's. What a word computes is not on the text, so the script says it and why, in one comment or several. A comment of another form,
    a directory that is no workspace of the tree (`roots`), and a string of the script that names a workspace it does
    not declare do not hold. A string names one by its directory, or by the last part of that, a word with a `-`, which a path is
    made of. A script that reads a manifest it does not build says that too, of a directory (`_NAMES_DECL`), and one that names
    nothing there does not hold."""
    said: tuple[str, ...] = ()
    bad: list[str] = []
    for m in _BUILDS_DECL.finditer(text):
        form = _IN_FORM.fullmatch(m.group(1))
        if form is None:
            bad.append(f"{m.group(0).strip()!r} is not `# lane-digest: builds in WORKSPACE... -- why`")
            continue
        here = tuple("" if word == "." else word for word in form.group(1).split())
        said += here
        bad += [f"{root or '.'} is no workspace of the tree" for root in here if root not in roots]
    if said:
        words = {n.value.strip("/") for n in ast.walk(ast.parse(text)) if isinstance(n, ast.Constant) and isinstance(n.value, str)}
        named = [root for root in sorted(roots - {"", *said})
                 if any(w == root or w.startswith(root + "/") or ("-" in w and w == posixpath.basename(root)) for w in words)]
        for m in _NAMES_DECL.finditer(text):
            form = _NAMES_FORM.fullmatch(m.group(1))
            if form is None:
                bad.append(f"{m.group(0).strip()!r} is not `# lane-digest: names DIR... -- why`")
                continue
            for d in form.group(1).split():
                left = [root for root in named if root != d and not root.startswith(d + "/")]
                if left == named:
                    bad.append(f"it names no workspace of {d} but those it declares")
                named = left
        bad += [f"it names {root}, a workspace it does not declare" for root in named]
    return said, tuple(bad)


_ANALYSIS: dict[tuple[str, str, bytes, str | None], Analysis] = {}
#: The latest analyses of each (lane, entry, part), each with the commit it stood at, the latest
#: first, `_STORE_DEPTH` at most: a run that plans several changes of one tree reads that tree's
#: again after each.
_LATEST: dict[tuple[str, bytes, str | None], list[tuple[str, Analysis]]] = {}
#: Where this process's analyses came from: made, read from the store, carried from another
#: commit of the run; the store files written and those that did not read back; the lists of
#: parted lanes' parts run (`lanes`); and the units `told` told moved or unmoved without their
#: records. `report` says it.
COUNTS: dict[str, int] = dict.fromkeys(("made", "stored", "carried", "written", "unwritten", "unreadable", "unasked",
                                         "listed", "told moved", "told unmoved", "digests made", "digests read", "scanned", "records",
                                         "records remembered", "explanations read", "program keys read",
                                         "texts made", "texts read", "narrowed", "unjudged"),
                       0)


def analyse(ctx: Ctx, lane: str, part: str | None = None) -> Analysis:
    """What lane `lane` runs and reads at this tree (see the module docstring), once per tree
    and entry: a tree read with another tree's entry for the lane is another analysis. `part`
    counts only for a lane parted by its leg ledger (`runci_plan.LEG_PARTED`), whose part runs
    its own legs alone; any other part runs the lane's whole text with a key set, and a part of a
    lane parted by what it reads (`runci_plan.INPUT_PARTED`) reads less of the tree (`_narrow`). An analysis
    made at another commit, here or in the store (`STORE`), stands for this one when what it
    read is the same here (`_carried`)."""
    asked = part
    part, canon = _entry_key(ctx, lane, part)
    commit = ctx.tree.commit
    key = (commit, lane, canon, part)
    if key not in _ANALYSIS:
        found = _held(ctx, lane, canon, part)
        if found is None:
            start = time.monotonic()
            made = _shared(_analyse(ctx, lane, part))
            _note((lane, part), time.monotonic() - start, 0)
            _made(commit, lane, canon, part, made)
        else:
            _remember(commit, lane, canon, part, found)
    whole = _ANALYSIS[key]
    if asked is None or lane not in runci_plan.INPUT_PARTED or whole.opaque:
        return whole
    narrowed = (commit, lane, canon, asked)
    if narrowed not in _NARROWED:
        _NARROWED[narrowed] = _narrowed(ctx, lane, canon, asked, whole)
    return _NARROWED[narrowed]


#: The analysis of each part of a lane `runci_plan.INPUT_PARTED` names, by (commit, lane, entry,
#: part): made from the lane's whole analysis at that commit (`_narrowed`).
_NARROWED: dict[tuple[str, str, bytes, str], Analysis] = {}


class _NarrowedAt(NamedTuple):
    """A part's analysis (`_narrow`), the commit it was made at and what it was made from."""
    commit: str
    whole: Analysis
    #: the paths whose content decided what of `whole` the part reads, a Rust source through its
    #: scan alone (`Analysis.reads`)
    reads: frozenset[str]
    #: those whose text did: its table of legs, or the sources `doc_part_sources` reads
    texts: frozenset[str]
    #: what making it asked of the tree's paths (`git_tree.probe`), but of those whose coming or
    #: going is the context's
    probes: tuple[tuple, ...]
    narrowed: Analysis


def _alike(a: Analysis, b: Analysis) -> bool:
    """Whether two analyses say the same of a lane, whatever each asked of its tree's paths: one made
    again at a tree whose paths answer one question otherwise mostly does."""
    if a is b:
        return True
    key = (id(a), id(b))
    if key not in _ALIKE:
        _ALIKE[key] = (a, b, a._replace(probes="") == b._replace(probes=""))
    return _ALIKE[key][2]


#: The answers of `_alike`, by the identities of the two, which are held with each, so an identity
#: is never another's.
_ALIKE: dict[tuple[int, int], tuple[Analysis, Analysis, bool]] = {}


#: The latest of each (lane, entry, part), as `_LATEST` holds them.
_NARROWED_AT: dict[tuple[str, bytes, str], list[_NarrowedAt]] = {}


def _narrowed(ctx: Ctx, lane: str, canon: bytes, part: str, whole: Analysis) -> Analysis:
    """`_narrow` of the part at ctx's tree, or the one made at another commit of the run from a
    `whole` that says the same (`_alike`) where nothing that decided it differs: a plan of a change asks the parts of a
    thousand legs at two commits, and one analysis that stands at both tells what moved without a
    record (`told`)."""
    tree = ctx.tree
    held = _NARROWED_AT.setdefault((lane, canon, part), [])
    for at in held:
        if _alike(at.whole, whole) and _narrowed_stands(Path(tree.root), at, tree.commit):
            # It is this commit's too: the one it was made at may be a guard's, gone with the guard.
            held[:] = [at._replace(commit=tree.commit), *(h for h in held if h.commit != tree.commit)][:_STORE_DEPTH]
            return at.narrowed
    started = time.monotonic()
    with git_tree.recording() as asked:
        made, reads, texts = _narrow(ctx, lane, canon, part, whole)
    COUNTS["narrowed"] += 1
    SPENT["narrowing"] += time.monotonic() - started
    probes = tuple(p for p in asked if not (p[0] == "at" and _context_path(p[1])))
    held[:] = [_NarrowedAt(tree.commit, whole, reads, texts, probes, made), *held][:_STORE_DEPTH]
    return made


def _narrowed_stands(root: Path, at: _NarrowedAt, now: str) -> bool:
    """Whether the part's analysis made at `at.commit` is the one at `now`, as `_carried` says it of
    a lane's."""
    if at.commit == now:
        return True
    d = delta(root, at.commit, now)
    if d is None or d.context or not d.paths.isdisjoint(at.texts) or not d.shifted.isdisjoint(at.reads):
        return False
    if d.shifted and _shift(root, at.commit, now).moves(at.probes) or not _rows_stand(root, now, d, at.narrowed):
        return False
    return all(p.endswith(".rs") and lane_graph.reads_alike(_tree(root, at.commit), _tree(root, now), p,
                                                           p in at.narrowed.views)
               for p in d.paths & at.reads)


#: What every part of one crate reads alike, by (commit, lane, entry, crate): `_CrateReach`, with
#: what reading it asked of the tree's paths (`git_tree.kept`).
_CRATE_REACH: dict[tuple[str, str, bytes, str], tuple["_CrateReach", tuple]] = {}


class _CrateReach(NamedTuple):
    """What every part of one crate of an `INPUT_PARTED` lane reads alike: of the whole lane's
    files, those of the crate's closure, those they name (`lane_graph.named_reach`) and the lane's
    own (`_lanes_own`) (`files`), with the closure's gitlinks and lock, the root of its workspace, the crate's own
    sources under `src/` and what each of them says (`doc_part_sources.facts`). A part then only
    leaves out the sources its feature does not select."""
    root: str
    files: frozenset[str]
    links: dict[str, str]
    lock: list[str]
    sources: frozenset[str]
    facts: dict
    #: the sources whose names decided `files`
    reads: frozenset[str]
    #: whether the crate's build reads the table of budgets (`_table_view`)
    budgets: bool


def _not_built(ctx: Ctx, a: Analysis) -> Callable[[str], bool]:
    """Whether an input of the analysis `a` is one for more than the build of a package (`Analysis.why`):
    a text names it or a directory above it, the entry declares it, the lane asks cargo about the
    graph it is read for or runs cargo fmt over it, or it is the dispatch script."""
    places = {k[len("named:"):] for k in a.why if k.startswith("named:")}
    held = {RUNCI}
    for k in a.why:
        if k.startswith("glob:"):
            held.update(ctx.tree.glob(k[len("glob:"):]))
    if "graph" in a.why:
        held |= lane_graph.manifest_inputs(ctx.tree)[0]
    if "format" in a.why:
        held |= lane_graph.format_inputs(ctx.tree)[0]
    return lambda path: "" in places or path in held or lane_graph._held(path, places)


def _locally(ctx: Ctx) -> Callable[[str], bool]:
    """Whether a path is a local package's: it or a directory above it is one's directory."""
    owned = {d for space in ctx.spaces.values() for p in space.packages.values() if not p.source for d in p.dirs}

    def local(path: str) -> bool:
        if path in owned:
            return True
        at = path.rfind("/")
        while at > 0:
            if path[:at] in owned:
                return True
            at = path.rfind("/", 0, at)
        return False

    return local


def _lanes_own(ctx: Ctx, whole: Analysis) -> Callable[[str], bool]:
    """Whether every part of a lane keeps an input of the lane's analysis `whole`, whatever its own
    package reads: a file outside every local package that something other than a build made an input
    (`_not_built`), or the port of a gate the lane's scripts run (`_reach_gate`). The port is a local
    package's source and no part builds that package, but a run of the gate is judged by it. The rest
    of the gates' binary, which every gate shares, is in no part's key: a change of it is judged by
    the lanes of the gates and by the night's whole run of the lane."""
    local, other = _locally(ctx), _not_built(ctx, whole)
    run = {k[len("named:"):] for k in whole.why if k.startswith(f"named:{GATE_PORTS}/")}
    return lambda path: path in run or (not local(path) and other(path))


def _crate_reach(ctx: Ctx, lane: str, canon: bytes, part: str, whole: Analysis) -> tuple[_CrateReach, str]:
    """The crate's `_CrateReach` and the part's feature, none for a lane of
    `runci_plan.CRATE_PARTED`, whose part is a member alone; DigestError for a part that is no
    `<crate>.<feature>` (no `<crate>` for such a lane) of one member of `crates/`."""
    by_member = lane in runci_plan.CRATE_PARTED
    crate, plus, feature = part.partition(runci_plan.FEATURE_PART_SEP)
    shaped = not plus if by_member else bool(plus and feature)
    tree = ctx.tree
    memo = (tree.commit, lane, canon, crate)
    found = lane_graph.product_package(ctx.spaces, crate) if shaped and crate else []
    if len(found) != 1:
        shape = "<crate>" if by_member else "<crate>.<feature>"
        raise DigestError(f"lane {lane} at {tree.commit[:12]}: part {part} is no {shape} "
                          f"of one member of crates/")
    root, key = found[0]

    def made() -> _CrateReach:
        reach, reach_links, reach_lock = lane_graph.inputs(tree, ctx.spaces[root], {key})
        own = _lanes_own(ctx, whole)
        kept = whole.files & reach
        # What a dependency's test code names no build of the part's crate opens.
        dropped, views = lane_graph.test_free(tree, ctx.spaces, {root: {key}}, set(kept))
        named, named_links = lane_graph.named_reach(tree, ctx.spaces, kept - dropped, {**whole.views, **views})
        dirs = ctx.spaces[root].packages[key].dirs
        sources = frozenset(p for p in reach if p.endswith(".rs") and any(p.startswith(d + "/src/") for d in dirs))
        # A member's part keeps every source, so what each says is never asked.
        read = {} if by_member else doc_part_sources.facts({p: tree.text(p) or "" for p in sorted(sources)})
        return _CrateReach(root, frozenset(p for p in whole.files
                                           if p in kept or p in named or own(p)),
                           {p: c for p, c in whole.links.items() if p in reach_links or p in named_links},
                           sorted({f"{root}: {e}" for e in reach_lock}), sources, read,
                           frozenset(p for p in kept | named if p.endswith((".rs", ".py"))),
                           TOOL_TABLE in kept or TOOL_TABLE in named)

    return git_tree.kept(_CRATE_REACH, memo, made), feature


class _LegReach(NamedTuple):
    """What the build of a leg's package reads, the package's own tests run: the files it
    compiles and the ones those name, what it lists a dependency's source with in place of its
    blob (`lane_graph.test_free`), its gitlinks and its lock entries. `sources` are the Rust
    sources among them of each package the form compiles, by its key, and `named` those a source
    names (`lane_graph.named_sources`): what `lane_graph.gated_off` narrows by the features.
    `outside` are those of `files` that no package the form compiles holds: one of them names each.
    `reads` are the paths whose content decided it, as `Analysis.reads`."""
    files: frozenset[str]
    outside: frozenset[str]
    views: dict[str, str]
    links: frozenset[str]
    lock: list[str]
    sources: dict[str, list[str]]
    named: frozenset[str]
    reads: frozenset[str]


#: `_LegReach` by the hash of the commit, workspace root, package and packages the leg's form
#: compiles: two forms that compile the same packages read the same files. The legs of one
#: package are asked one after another, so the 32 MB read last serve them.
_LEG_REACH = git_tree.Bounded(32 << 20, lambda _key, reach: git_tree.held_bytes(reach))
#: What `lane_graph.gated_off` leaves out of a package of a `_LegReach`, by that one's key, the
#: package, those of its features on that some source of it asks for, and which of the two it is: the 4 MB read last.
_GATED_OFF = git_tree.Bounded(4 << 20, lambda key, off: git_tree.held_bytes((key, off)))


def _leg_ask(leg: row_table.Leg) -> lane_graph.Ask:
    """What a leg asks of its package: every feature token of its row, and the default set unless
    the token `-default` leaves it out. A token `@env:` is no feature (`leg_feature_args`)."""
    names = frozenset(t for t in leg.tokens if t != "-default" and not t.startswith("@env:"))
    return lane_graph.Ask(names, "-default" not in leg.tokens)


def _leg_reach(ctx: Ctx, root: str, key: str, ask: lane_graph.Ask, opened: bool = False) -> tuple[_LegReach, set[str]]:
    """(the `_LegReach` of a test of the package `key` in the form `ask`: the packages that form
    compiles (`lane_graph.feature_sets`), a dependency without its tests, and what they name
    outside themselves, a run-time read a test declares among it; the sources of those packages
    the form's features leave out, or with `opened` those the compiler opens none of,
    `lane_graph.gated_off`)."""
    tree = ctx.tree
    asks = {key: ask}
    sets = lane_graph.feature_sets(tree, ctx.spaces[root], asks)
    targets = "all" if ask.targets is None else ",".join(sorted(ask.targets))
    memo = _sha("\0".join((tree.commit, root, key, targets, str(ask.dev), *sorted(sets))))

    def made() -> _LegReach:
        paths, links, lock = lane_graph.inputs(tree, ctx.spaces[root], {key}, asks)
        dropped, views = lane_graph.test_free(tree, ctx.spaces, {root: {key}}, paths, {root: asks})
        kept = paths - dropped
        named, named_links = lane_graph.named_reach(tree, ctx.spaces, kept, views)
        return _LegReach(frozenset(kept | named), frozenset(named), views, frozenset(links) | frozenset(named_links),
                         sorted({f"{root}: {e}" for e in lock}),
                         lane_graph.package_sources(ctx.spaces, root, sets, kept),
                         frozenset(lane_graph.named_sources(tree, ctx.spaces, kept | named, views)),
                         frozenset(paths) | {p for p in named if p.endswith((".rs", ".py"))})

    reach = git_tree.kept(_LEG_REACH, memo, made)
    left_out: set[str] = set()
    for k, files in reach.sources.items():
        features = sets[k]
        if features is None:
            continue
        on = features & lane_graph.cfg_features(tree, files)
        roots = lane_graph.target_roots(tree, ctx.spaces[root].packages[k].dirs[0]) if opened else None
        left_out |= _GATED_OFF.take((memo, k, on, opened),
                                    lambda files=files, on=on, roots=roots: lane_graph.gated_off(
                                        tree, files, on, reach.named, roots))
    return reach, left_out


#: The legs of the tables read last, by the table's text and the part each is (`_legs`).
_LEGS = git_tree.Bounded(8 << 20, lambda key, legs: len(key) + git_tree.held_bytes(legs))


def _legs(text: str) -> dict[str, list[row_table.Leg]]:
    """`row_table.legs_by_part` of a table of legs; a table's parts are asked one after another, and reading it takes longer
    than a part does."""
    return _LEGS.take(text, lambda: row_table.legs_by_part(row_table.legs(row_table.parse(text))))


def _leg_narrow(ctx: Ctx, lane: str, part: str, whole: Analysis) -> tuple[Analysis, frozenset[str], frozenset[str]]:
    """(the analysis, the sources its build's scans read, the table of legs) of a part of a lane of `runci_plan.LEG_TABLE_PARTED`: the legs of one build of the table of
    legs its entry declares (`legs`), those `row_table.legs_by_part` puts in it. The part
    builds their package alone, in the form they share, so of the files of local packages it keeps
    what that build reads (`_leg_reach`: no module a `cfg` of a feature the form leaves off
    gates, which is a selection the night's whole run of the lane holds), and it reads the table
    for those legs' rows alone: the table is listed with them (`LEG_ROWS` and their hash) in place
    of its blob, so a row of another part's leg moves this one not. It keeps what
    that build names outside the packages and what is the lane's own (`_lanes_own`): what another
    part's package names is that part's. It holds no table of
    weights (`LEG_WEIGHTS`). Its scripts and its
    definitions are the whole lane's.
    DigestError for a part no leg of the table is, or of a package that is no one member of
    `crates/`."""
    entry = ctx.decls.get(lane)
    table = entry.legs if entry is not None else ""
    try:
        legs = _legs(ctx.tree.text(table) or "") if table else {}
    except ValueError as err:
        raise DigestError(f"lane {lane} at {ctx.tree.commit[:12]}: {table}: {err}") from err
    if part not in legs:
        raise DigestError(f"lane {lane} at {ctx.tree.commit[:12]}: part {part} is no part of {table or 'its table'} "
                          "(row_table.legs_by_part)")
    leg = legs[part][0]
    found = lane_graph.product_package(ctx.spaces, leg.package)
    if len(found) != 1:
        raise DigestError(f"lane {lane} at {ctx.tree.commit[:12]}: part {part} is a leg of {leg.package}, "
                          "which is no one member of crates/")
    reach, left_out = _leg_reach(ctx, *found[0], _leg_ask(leg))
    own = _lanes_own(ctx, whole)
    files = {p for p in whole.files if (p in reach.files and p not in left_out) or own(p)}
    scripts = dict(whole.scripts)
    rows = "\0".join(word for leg in legs[part] for word in (leg.name, leg.row))
    scripts[table] = LEG_ROWS + hashlib.sha256(rows.encode("utf-8")).hexdigest()
    files -= {table, *LEG_WEIGHTS}
    views = {p: v for p, v in (*whole.views.items(), *reach.views.items()) if p in files}
    views.update(_table_view(ctx.tree, whole.why, whole.scripts, files, TOOL_TABLE in reach.files))
    return (Analysis(whole.runci, scripts, files, {p: c for p, c in whole.links.items() if p in reach.links},
                     list(reach.lock), whole.opaque, views, whole.reads, whole.why, whole.via, whole.probes),
            reach.reads, frozenset({table}))


#: Where the products a lane of `runci_plan.PRODUCT_PARTED` is listed from are kept by their key, so
#: a machine with no bx reads one bx laid (`formal_units.units_at`); None keeps none. In the plan
#: store (`plan_store.py`).
PRODUCT_STORE: Path | None = plan_store.store(formal_units.STORE)

#: What a part of a lane of `runci_plan.PRODUCT_PARTED` lists its product with: the path the plan
#: lays it at, whose value is its unit's line of it (`formal_units.unit_line`).
PRODUCT_LINE = f"{formal_units.PRODUCT_DIR}/{formal_units.PRODUCT_FILE}"


def _units(ctx: Ctx, lane: str) -> list[formal_units.Unit]:
    """The units of the product lane `lane` is parted by, at ctx's tree; DigestError when no
    reader here reads that product or it cannot be had."""
    action = runci_plan.PRODUCT_PARTED[lane]
    if action != formal_units.PRODUCT_ACTION:
        raise DigestError(f"lane {lane}: no reader here of the product of action {action}")
    root, commit = Path(ctx.tree.root), ctx.tree.commit
    try:
        # Listed by this module's git, which reads the objects of a plan's own commits.
        listed = git(root, "ls-tree", "--full-tree", commit, "--", *formal_units.PRODUCT_INPUTS)
    except GitError as err:
        raise DigestError(f"lane {lane} at {commit[:12]}: its units: {err}") from err
    try:
        return formal_units.units_at(root, commit, listed.decode("utf-8", "surrogateescape"), PRODUCT_STORE,
                                     formal_units.LAY)
    except formal_units.Refused as err:
        raise DigestError(f"lane {lane} at {ctx.tree.commit[:12]}: its units: {err}") from err


def _unit_narrow(ctx: Ctx, lane: str, part: str,
                 whole: Analysis) -> tuple[Analysis, frozenset[str], frozenset[str]]:
    """(the analysis, the paths whose content decided it, those whose text did) of a part of a lane
    of `runci_plan.PRODUCT_PARTED`: one unit of its product, which the judge that made it says reads
    the files it lists. Of the files of the models' directory the part keeps those, and it lists the
    product by its unit's line (`PRODUCT_LINE`), which holds each input's sha256 and the judge's key;
    everything else of the lane's key is the whole lane's. The trace checker's part reads the lane
    whole. Every file of the models' directory decided which units there are and what each reads.
    DigestError for a part that is no unit of the product."""
    if part == formal_units.API_TRACE_PART:
        return whole, frozenset(), frozenset()
    unit = next((u for u in _units(ctx, lane) if u.part == part), None)
    if unit is None:
        raise DigestError(f"lane {lane} at {ctx.tree.commit[:12]}: part {part} is no unit of its product "
                          f"({formal_units.PRODUCT_ACTION})")
    inputs = {p for p, _ in unit.inputs}
    models = frozenset(p for p in whole.files if p.startswith(formal_units.FORMAL_ROOT))
    files = {p for p in whole.files if p not in models or p in inputs}
    scripts = {**whole.scripts, PRODUCT_LINE: formal_units.unit_line(unit)}
    return (whole._replace(scripts=scripts, files=files, views={p: v for p, v in whole.views.items() if p in files}),
            frozenset(), models)


def _verify_narrow(ctx: Ctx, lane: str, part: str,
                   whole: Analysis) -> tuple[Analysis, frozenset[str], frozenset[str]]:
    """(the analysis, the sources its builds' scans read, none) of a part of a lane of
    `runci_plan.VERIFY_PARTED`: `<unit>.<crate>`, a run of one crate's tests, or a leg that builds
    the C library and runs programs against it, whose name holds no `runci_plan.FEATURE_PART_SEP`.
    Of the files of local packages the part keeps what a test build of its crate reads
    (`_leg_reach`), or of each package the lane's entry declares for a leg: every file of those
    builds, whichever the whole lane lists, since a part names its crate and the lane's reading of
    its scripts does not. No source a feature gates is left out: a unit's features are resolved
    when the lane runs (`verify_plan.py`), from the profile and the manifests, so every file cargo
    reads a package graph from stays in every part, whatever package it is in. What is the
    lane's own stays (`_lanes_own`); everything else of the lane's key is the whole lane's. DigestError for a part whose crate is no one member of
    `crates/`, or a leg of a lane that declares no package."""
    unit, plus, crate = part.partition(runci_plan.FEATURE_PART_SEP)
    if plus:
        found = lane_graph.product_package(ctx.spaces, crate) if unit and crate else []
        if len(found) != 1:
            raise DigestError(f"lane {lane} at {ctx.tree.commit[:12]}: part {part} is no <unit>.<crate> "
                              "of one member of crates/")
    else:
        entry = ctx.decls.get(lane)
        found = sorted({node for spec in (entry.packages if entry is not None else ())
                        for node in lane_graph.resolve(ctx.spaces, spec)})
        if not found:
            raise DigestError(f"lane {lane} at {ctx.tree.commit[:12]}: part {part} reads the packages the lane's "
                              "entry declares, and it declares none")
    reaches = [_leg_reach(ctx, root, key, lane_graph.EVERY_FEATURE)[0] for root, key in found]
    own = _lanes_own(ctx, whole)
    files = {p for p in whole.files if lane_graph.graph_file(p) or own(p)}
    views = {p: v for p, v in whole.views.items() if p in files}
    links = dict(whole.links)
    commits = ctx.tree.gitlinks()
    for reach in reaches:
        files |= reach.files
        links.update({p: commits[p] for p in reach.links if p in commits})
    for p in files - views.keys():
        # A file one build reads whole is listed whole, whatever another one's view of it.
        held = [reach.views.get(p) for reach in reaches if p in reach.files]
        if held and None not in held:
            views[p] = held[0]
    views.update(_table_view(ctx.tree, whole.why, whole.scripts, files, any(TOOL_TABLE in reach.files for reach in reaches)))
    return (Analysis(whole.runci, whole.scripts, files, links, sorted({e for reach in reaches for e in reach.lock}),
                     whole.opaque, views, whole.reads, whole.why, whole.via, whole.probes),
            frozenset().union(*(reach.reads for reach in reaches)), frozenset())


def _narrow(ctx: Ctx, lane: str, canon: bytes, part: str,
            whole: Analysis) -> tuple[Analysis, frozenset[str], frozenset[str]]:
    """(the analysis of a part `<crate>.<feature>` of an `INPUT_PARTED` lane, the paths whose
    content decided it and those whose text did, as `_NarrowedAt` has them): the lane's whole
    analysis less what the part does not read. The part builds the crate alone, so of the files the
    lane's builds read it keeps the crate's closure (`lane_graph.inputs`) and what that names, and of
    the crate's own sources under `src/` those `doc_part_sources.selected` names for the feature, or every one for a
    part `<crate>` of a lane of `runci_plan.CRATE_PARTED`; its gitlinks and its lock are the
    closure's. Everything else of the lane's key (its scripts, its definitions, the files outside
    every local package that its texts name) is the whole lane's."""
    if lane in runci_plan.LEG_TABLE_PARTED:
        return _leg_narrow(ctx, lane, part, whole)
    if lane in runci_plan.PRODUCT_PARTED:
        return _unit_narrow(ctx, lane, part, whole)
    if lane in runci_plan.VERIFY_PARTED:
        return _verify_narrow(ctx, lane, part, whole)
    crate, feature = _crate_reach(ctx, lane, canon, part, whole)
    left_out = (frozenset() if lane in runci_plan.CRATE_PARTED
                else crate.sources - doc_part_sources.selected(crate.facts, feature))
    files = set(crate.files - left_out)
    views = {p: v for p, v in whole.views.items() if p in files}
    views.update(_table_view(ctx.tree, whole.why, whole.scripts, files, crate.budgets))
    return (Analysis(whole.runci, whole.scripts, files, dict(crate.links), list(crate.lock), whole.opaque,
                     views, whole.reads, whole.why, whole.via,
                     whole.probes),
            crate.reads, frozenset(crate.facts))


def analyse_all(ctx: Ctx, wanted: list[tuple[str, str | None]]) -> None:
    """`analyse` of each (lane, part) of `wanted` at ctx's tree, ahead of the calls that ask for
    them: the ones neither this process nor the store holds are made side by side
    (`_make_all`), since each is a function of the tree alone and a tree the store does not
    know needs hundreds. One that fails is left to `analyse`, which raises its error where it
    is asked."""
    commit = ctx.tree.commit
    misses: dict[tuple[str, bytes, str | None], None] = {}
    for lane, part in wanted:
        part, canon = _entry_key(ctx, lane, part)
        if (commit, lane, canon, part) in _ANALYSIS or (lane, canon, part) in misses:
            continue
        found = _held(ctx, lane, canon, part)
        if found is None:
            misses[(lane, canon, part)] = None
        else:
            _remember(commit, lane, canon, part, found)
    made = _make_all(ctx, [(lane, part) for lane, _, part in misses])
    for (lane, canon, part), a in zip(misses, made):
        if a is not None:
            _made(commit, lane, canon, part, a)


def _entry_key(ctx: Ctx, lane: str, part: str | None) -> tuple[str | None, bytes]:
    """(the part an analysis counts, the lane's entry as it is keyed)."""
    entry = ctx.decls.get(lane)
    return (part if lane in runci_plan.LEG_PARTED else None,
            b"" if entry is None else _canon(lane_decl.canonical(entry)))


def _held(ctx: Ctx, lane: str, canon: bytes, part: str | None) -> Analysis | None:
    """An analysis made at another commit that stands at ctx's tree: one of the run's latest of the
    lane, or else one the store holds, the one stored at this very commit first."""
    commit = ctx.tree.commit
    for then, latest in _LATEST.get((lane, canon, part), ()):
        if _carried(ctx.tree.root, then, commit, latest) and _asked_again(ctx, latest):
            COUNTS["carried"] += 1
            return latest
    asked = {then for then, _ in _LATEST.get((lane, canon, part), ())}
    # The record of this very commit is found by its name, whether or not this checkout's index
    # names it: another checkout of the clone may have made it.
    for then in [commit, *(c for c in _stored(lane, canon, part) if c != commit)]:
        if then in asked:
            continue
        if then != commit:
            d = delta(ctx.tree.root, then, commit)
            # One of a tree of another context is not read: it cannot be carried (`_carried`).
            if d is None or d.context:
                continue
        found = _stored_analysis(lane, canon, part, then)
        if found is not None and _carried(ctx.tree.root, then, commit, found) and _asked_again(ctx, found):
            COUNTS["stored"] += 1
            return found
    return None


def _asked_again(ctx: Ctx, a: Analysis) -> bool:
    """Whether an analysis taken at ctx's tree says what its making asked the tree's guard; if so,
    asked again here (`git_tree.ask_again`), so a guard hears of an analysis read back what it
    hears of one made. One whose probes are kept no more is not taken."""
    if not git_tree.ask_again(ctx.tree, a.probes):
        COUNTS["unasked"] += 1
        return False
    return True


def _remember(commit: str, lane: str, canon: bytes, part: str | None, a: Analysis) -> None:
    _ANALYSIS[(commit, lane, canon, part)] = a
    held = _LATEST.setdefault((lane, canon, part), [])
    held[:] = [(commit, a), *(e for e in held if e[0] != commit)][:_STORE_DEPTH]


def _made(commit: str, lane: str, canon: bytes, part: str | None, a: Analysis) -> None:
    COUNTS["made"] += 1
    _store(lane, canon, part, commit, a)
    _remember(commit, lane, canon, part, a)


#: Fewer analyses to make than this are made in this process: starting workers costs more.
_POOL_FLOOR = 8
#: What a worker of `_forked` comes to hold of its own, in MB: the pages of this process it
#: touches, copied, and what it makes.
_WORKER_MB = wz_jobs.WORKER_MB
#: Past this many MB of its own after an analysis, a worker of `_forked` ends and a fresh one is
#: forked in its place: what analyses leave in a process's caches grows with the analyses it made
#: (one process making every analysis of a tree came to 7 GB), and a fresh fork holds none of it.
_RETIRE_MB = _WORKER_MB


def _make_all(ctx: Ctx, wanted: list[tuple[str, str | None]], jobs: int | None = None) -> list[Analysis | None]:
    """`_analyse` of each (lane, part) of `wanted` at ctx's tree, None where it raises. From
    `_POOL_FLOOR` of them on, the Rust sources not yet scanned are scanned side by side first
    (`_prescan`), the first analysis is made here and the rest in `jobs` forked processes
    (`wz_jobs.jobs` unless given), each starting from this process's tree and caches and taking
    the next one in turn, as many as the tool's budget has room for (`_WORKER_MB` each), at least
    one. What a worker that dies held is made here; what is made is the same for any `jobs`."""
    pooled = len(wanted) >= _POOL_FLOOR if jobs is None else jobs > 1
    jobs = min(wz_jobs.jobs() if jobs is None else jobs, len(wanted) - 1)
    # The workers share this tool's budget (`tool_memory.hold`): as many as it has room for. A pool
    # of one, on one core or in little room, is still a pool: its one worker at a time keeps what
    # the analyses leave behind out of this process, which makes only the first (`_RETIRE_MB`).
    jobs = min(jobs, tool_memory.pool_size(jobs, _WORKER_MB))
    if not pooled or jobs < 1 or "fork" not in multiprocessing.get_all_start_methods():
        started = time.monotonic()
        made = [_timed(ctx, lane, part, 0)[0] for lane, part in wanted]
        _spent_making(len(wanted), started)
        return made
    _prescan(ctx, jobs)
    started = time.monotonic()
    # The first reads what every lane reads, the planner and the modules it imports: made here,
    # those readings are in every worker's caches from the fork on, and read once.
    out: dict[int, Analysis | None] = {0: _timed(ctx, *wanted[0], 0)[0]}

    def work(i: int) -> tuple | None:
        return tuple(_analyse(ctx, *wanted[i]))

    def take(fields: tuple) -> Analysis:
        return _shared(Analysis(*fields))

    for i, (a, pid, seconds) in _forked(work, 1, len(wanted), jobs, take).items():
        out[i] = a
        _note(wanted[i], seconds, pid)
    made = [out[i] if i in out else _timed(ctx, *wanted[i], 0)[0] for i in range(len(wanted))]
    _spent_making(len(wanted), started)
    return made


def _spent_making(made: int, started: float) -> None:
    if not made:
        return
    seconds = time.monotonic() - started
    SPENT["analysing"] += seconds
    MAKES.append((made, seconds))


def _rust_sources(ctx: Ctx) -> list[str]:
    """Every Rust source in a local package of the tree's workspaces: what `lane_graph.test_free`
    scans of the packages a lane builds."""
    dirs = {d for ws in ctx.spaces.values() for p in ws.packages.values() for d in p.dirs}
    return sorted({p for d in dirs for p in ctx.tree.under(d) if p.endswith(".rs")})


def _prescan(ctx: Ctx, jobs: int, floor: int = _POOL_FLOOR) -> None:
    """Scans the Rust sources of the tree that no scan is kept for, in `jobs` forked processes,
    and keeps the scans here, from `floor` of them on: a lane that builds many packages would
    scan them one after another, the longest analysis of a tree the store does not know."""
    todo = [p for p in _rust_sources(ctx) if not lane_graph.scan_known(ctx.tree, p)]
    if len(todo) < floor:
        return
    started = time.monotonic()

    def work(i: int) -> tuple:
        return tuple(lane_graph.scan_of(ctx.tree, todo[i]))

    for i, (fields, _, _) in _forked(work, 0, len(todo), jobs).items():
        if fields is not None:
            lane_graph.know_scan(ctx.tree, todo[i], lane_graph.RustScan(*fields))
            COUNTS["scanned"] += 1
    SPENT["scanning"] += time.monotonic() - started


def _forked(work: Callable[[int], object], start: int, stop: int, jobs: int,
            take: Callable[[Any], object] = lambda value: value) -> dict[int, wz_jobs.Made]:
    """`wz_jobs.forked` of `work` in `jobs` workers, what is kept of each value `take` of it. One
    worker starts first: what it holds once it has made an analysis is what one analysis costs. A
    worker ends past `_RETIRE_MB` and a fresh fork takes its place, so as many run as the tool's room
    holds of that (`tool_memory.room_for`), beside one analysis by which one of them passes it."""
    def room(more: int, pids: list[int]) -> int:
        # The room is read with what the first holds taken: its place among the workers is counted
        # whole, and what it holds now stands for the analysis past the limit.
        per = max([_RETIRE_MB] + [tool_memory.pss_mb(p) for p in pids])
        return tool_memory.room_for(more + len(pids), per) - len(pids)

    def measured(i: int) -> tuple[object, int, int, int]:
        value = work(i)
        me = os.getpid()
        return value, me, tool_memory.pss_mb(me), tool_memory.peak_mb(me)

    def kept(got: tuple[object, int, int, int]) -> object:
        value, pid, held, peak = got
        was = WORKER_MB.get(pid, (0, 0))
        WORKER_MB[pid] = (max(was[0], held), max(was[1], peak))
        return None if value is None else take(value)

    out, started = wz_jobs.forked(measured, start, stop, jobs, room=room,
                                  full=lambda: tool_memory.pss_mb(os.getpid()) > _RETIRE_MB, take=kept)
    POOLS.append(started)
    return out


#: The analyses made, by the process that made them (0 for this one), and the slowest ones made
#: with their seconds: what `report` says of where a cold plan's time goes.
MADE_BY: dict[int, int] = {}
SLOWEST: list[tuple[float, str]] = []
#: The workers of each pool `_forked` started, and the wall seconds of each phase of making.
POOLS: list[int] = []
#: Each `_make_all`'s analyses and wall seconds, in order.
MAKES: list[tuple[int, float]] = []
#: What each worker of `_forked` held, by its pid, in MB: the most of its own after an item
#: (`tool_memory.pss_mb`) and its resident peak (`tool_memory.peak_mb`), so a run's peak is read
#: by worker, beside how many ran at once (`POOLS`).
WORKER_MB: dict[int, tuple[int, int]] = {}
SPENT = dict.fromkeys(("listing", "scanning", "analysing", "narrowing", "recording"), 0.0)


def _note(wanted: tuple[str, str | None], seconds: float, pid: int) -> None:
    MADE_BY[pid] = MADE_BY.get(pid, 0) + 1
    SLOWEST.append((seconds, wanted[0] if wanted[1] is None else f"{wanted[0]}:{wanted[1]}"))
    SLOWEST.sort(reverse=True)
    del SLOWEST[5:]


def _timed(ctx: Ctx, lane: str, part: str | None, pid: int) -> tuple[Analysis | None, float]:
    start = time.monotonic()
    a = _try_analyse(ctx, lane, part)
    seconds = time.monotonic() - start
    _note((lane, part), seconds, pid)
    return a, seconds


def _try_analyse(ctx: Ctx, lane: str, part: str | None) -> Analysis | None:
    try:
        return _shared(_analyse(ctx, lane, part))
    except (DigestError, lane_graph.GraphError):
        return None


# -- an analysis carried to another tree ---------------------------------------------------------
#
# An analysis is a function of the reader's code, of the paths the tree has, of the tree's
# context (the dispatch script, the declaration, the workflows and the cargo graph: every
# manifest, lock, toolchain pin and cargo configuration, and the submodule gitlinks) and of the
# content of what the analysis itself read (`Analysis.reads`). Between two commits whose trees
# have the same paths, the same context and the same content at those reads, it is the same, and
# the record of the second tree is made from it with that tree's blobs. The reader's code is the
# store's key (`_reader_version`); everything else is `_carried`'s test.

#: Where analyses are kept between runs, one record per (lane, entry, part, commit), and in its
#: index the commits of the latest of each (lane, entry, part); None keeps them in this process
#: only. In the clone's plan store (`plan_store.py`).
STORE: Path | None = plan_store.store("lane-digest/analyses")
#: Where what the analyses asked of their trees' paths is kept, for all of them once.
git_tree.PROBES_STORE = plan_store.store("lane-digest/probes")


class Delta(NamedTuple):
    #: the paths whose entry differs
    paths: frozenset[str]
    #: whether a path was added or removed, or a gitlink or a path of the context moved
    wide: bool
    #: the paths one tree has and the other has not
    shifted: frozenset[str] = frozenset()
    #: whether a gitlink or a path of the context moved
    context: bool = False


_DELTAS: dict[tuple[str, str], Delta | None] = {}


def _context_path(path: str) -> bool:
    base = posixpath.basename(path)
    return (path in (RUNCI, lane_decl.DECL_PATH, *WORKFLOWS)
            or base in ("Cargo.toml", "Cargo.lock", "rust-toolchain", "rust-toolchain.toml")
            or "/.cargo/" in f"/{path}")


def delta(root: Path, old: str, new: str) -> Delta | None:
    """What differs between the trees of two commits (`git diff-tree`); None when git cannot
    compare them (a commit this repository does not have)."""
    if (old, new) not in _DELTAS:
        try:
            raw = git(root, "diff-tree", "-r", "-z", "--no-renames", old, new)
        except GitError:
            _DELTAS[(old, new)] = None
            return None
        fields = raw.split(b"\0")
        paths: set[str] = set()
        shifted: set[str] = set()
        context = False
        for i in range(0, len(fields) - 1, 2):
            meta, path = fields[i].decode(), fields[i + 1].decode("utf-8", "surrogateescape")
            old_mode, new_mode, _, _, status = meta.lstrip(":").split()
            paths.add(path)
            if status in ("A", "D"):
                shifted.add(path)
            context = context or "160000" in (old_mode, new_mode) or _context_path(path)
        _DELTAS[(old, new)] = Delta(frozenset(paths), context or bool(shifted), frozenset(shifted), context)
    return _DELTAS[(old, new)]


def _carried(root: Path, then: str | None, now: str, a: Analysis) -> bool:
    """Whether analysis `a`, made at commit `then`, is the analysis at `now` (see above)."""
    if then is None:
        return False
    if then == now:
        return True
    d = delta(root, then, now)
    if d is None or d.context or not d.shifted.isdisjoint(a.reads):
        return False
    # A path added or removed leaves the analysis as it was where it answers nothing the analysis
    # asked of the tree's paths otherwise (`git_tree.Shift`).
    if d.shifted and _shift(root, then, now).moves_gathered(a.probes):
        return False
    # A Rust source of a package the lane builds is read through its scan alone (`test_free`):
    # one whose scan reads alike leaves the analysis as it was, as a line of a test body does.
    if not _rows_stand(root, now, d, a):
        return False
    return all(p.endswith(".rs") and p not in a.scripts
               and lane_graph.reads_alike(_tree(root, then), _tree(root, now), p, p in a.views)
               for p in d.paths & a.reads)


@functools.lru_cache(maxsize=16)
def _shift(root: Path, then: str, now: str) -> git_tree.Shift:
    """What the paths added and removed between two commits answer otherwise, once for all the
    analyses of `then`: each gathered reading is asked once (`git_tree.Shift`)."""
    d = delta(root, then, now)
    assert d is not None
    return git_tree.Shift(_tree(root, then), _tree(root, now), d.shifted)


_TREES: dict[tuple[str, str], GitTree] = {}


def _tree(root: Path, commit: str) -> GitTree:
    key = (str(root), commit)
    if key not in _TREES:
        _TREES[key] = GitTree(root, commit)
    return _TREES[key]


#: Where the reader's version is kept with the size and modification time of each file it was
#: hashed from, one file per checkout of the reader, named by its path; None keeps none. An index
#: of the plan store, under the checkout's products, not a record: the times are the checkout's,
#: which another lay of the same tree does not share, so the file is a memo of one checkout.
READER_STORE: Path | None = plan_store.index(plan_store.store("lane-digest/reader"))


@functools.lru_cache(maxsize=None)
def _reader_version() -> str:
    """sha256 of the schema and of the reader's code: this file and every file of its directory
    it imports, followed through their imports. Read from the files and not from the modules this
    process holds, so a run under a profiler, through `runpy` or as an imported module keys the
    store alike. Kept (`READER_STORE`) with each file's size and modification time, and read back
    while every file still has both: reading the files costs more than a plan the store knows."""
    kept = _kept_reader_version()
    if kept is not None:
        return kept
    found: dict[Path, tuple[os.stat_result, bytes]] = {}
    stack = [_SELF]
    while stack:
        path = stack.pop()
        if path in found:
            continue
        # Stat before reading: a file written in between is kept with a time it no longer has.
        stat = path.stat()
        data = path.read_bytes()
        found[path] = (stat, data)
        # By its lines: a syntax tree of this file is some seventy megabytes, which a tool that keys one
        # build would hold for its imports alone.
        for name in lane_graph._python_imports(data.decode("utf-8", "replace")):
            near = _SELF.parent / f"{name}.py"
            if near.is_file():
                stack.append(near)
    h = hashlib.sha256(SCHEMA.encode())
    for path in sorted(found):
        h.update(f"\0{path.name}\0".encode())
        h.update(found[path][1])
    version = h.hexdigest()
    _keep_reader_version({str(p): (s.st_size, s.st_mtime_ns) for p, (s, _) in found.items()}, version)
    return version


def _reader_file() -> Path | None:
    if READER_STORE is None:
        return None
    return READER_STORE / f"{_sha(str(_SELF))[:16]}.json"


def _kept_reader_version() -> str | None:
    """The kept version, when every file it was hashed from has the size and time it had then."""
    path = _reader_file()
    if path is None:
        return None
    try:
        doc = json.loads(plan_store.read_text(path))
        files, version = doc["files"], doc["version"]
        if not (isinstance(version, str) and isinstance(files, dict) and files):
            return None
        for name, (size, mtime) in files.items():
            stat = os.stat(name)
            if (stat.st_size, stat.st_mtime_ns) != (size, mtime):
                return None
    except (OSError, ValueError, KeyError, TypeError):
        return None
    return version


def _keep_reader_version(files: dict[str, tuple[int, int]], version: str) -> None:
    path = _reader_file()
    if path is None:
        return
    try:
        plan_store.write_text(path, json.dumps({"files": files, "version": version}, sort_keys=True))
    except OSError:
        # Kept to save work; a run that cannot keep it hashes the files itself next time.
        COUNTS["unwritten"] += 1


def _slot(lane: str, canon: bytes, part: str | None) -> str:
    """The name of (lane, entry, part): what an analysis is of, but for the tree."""
    return hashlib.sha256(canon + f"\0{lane}\0{part or ''}".encode()).hexdigest()


def _store_file(lane: str, canon: bytes, part: str | None, commit: str) -> Path | None:
    """The record of the analysis of (lane, entry, part) at `commit`: its name holds every input
    of the analysis, the reader's code with the commit's tree, so it is written with one content."""
    if STORE is None:
        return None
    name = _sha(f"{_slot(lane, canon, part)}\0{commit}")
    return STORE / _reader_version()[:16] / name[:2] / f"{name}.json"


def _index_file(lane: str, canon: bytes, part: str | None) -> Path | None:
    """The index of (lane, entry, part): the commits of its latest records."""
    index = plan_store.index(STORE)
    if index is None:
        return None
    return index / _reader_version()[:16] / f"{_slot(lane, canon, part)}.json"


#: How many analyses of one (lane, entry, part) the index names, the latest first: a plan reads a
#: base and a changed tree, and the next plan reads both again.
_STORE_DEPTH = 4
#: The indexes read last, by path: the commits they name, the latest first.
_STORED = git_tree.Bounded(1 << 20, lambda _path, kept: sum(len(commit) for commit in kept))


def _stored(lane: str, canon: bytes, part: str | None) -> list[str]:
    """The commits of the stored analyses of (lane, entry, part), the latest first, as its index
    names them; each is read when asked (`_stored_analysis`), as most are asked only for their
    commit. None when the store has no index of it or its file does not read as one. The index's
    first line says whose it is, and each one after it is a commit."""
    path = _index_file(lane, canon, part)
    if path is None:
        return []
    return _STORED.take(path, lambda: _read_stored(path, lane, part))


def _read_stored(path: Path, lane: str, part: str | None) -> list[str]:
    try:
        head, *lines = plan_store.read_text(path).splitlines()
        if json.loads(head) != {"lane": lane, "part": part} or not all(_COMMIT_ID.fullmatch(c) for c in lines):
            return []
        return lines
    except FileNotFoundError:
        return []
    except (OSError, ValueError):
        COUNTS["unreadable"] += 1
        return []


def _stored_analysis(lane: str, canon: bytes, part: str | None, commit: str) -> Analysis | None:
    """The stored analysis of (lane, entry, part) at `commit`; None where the store has none, as a
    trim lets go of a record its index still names, or its record does not read as one."""
    path = _store_file(lane, canon, part, commit)
    if path is None:
        return None
    try:
        a = json.loads(plan_store.read_text(path))
        if a.get("format") != ANALYSIS_FORMAT:
            COUNTS["unasked"] += 1
            return None
        return _shared(Analysis(
            a["runci"], dict(a["scripts"]), set(a["files"]), dict(a["links"]), list(a["lock"]),
            list(a["opaque"]), dict(a["views"]), frozenset(a["reads"]), dict(a["why"]), dict(a["via"]),
            str(a["probes"])))
    except FileNotFoundError:
        return None
    except (OSError, ValueError, KeyError, TypeError):
        COUNTS["unreadable"] += 1
        return None


#: The collections of the analyses, by their type and a hash of what they hold: `_same`'s.
_SAME: dict[tuple[type, int], list] = {}
#: Each of them by its identity: what is held already is given back as it is.
_SAME_ID: dict[int, object] = {}
#: Past this many hashes `_SAME` starts over: an analysis keeps what it has, and shares it no more.
#: The 493 analyses of a tree hold 5,200 different collections.
_SAME_MOST = 1 << 16


def _same(value):
    """The one value equal to `value` every analysis holds, read and never written."""
    if isinstance(value, str):
        return sys.intern(value)
    if _SAME_ID.get(id(value)) is value:
        return value
    made: Any
    if isinstance(value, dict):
        keys, values = _same_each(value), _same_each(value.values())
        made = dict(zip(keys, values))
        # What it holds is held once, so what tells it from another is which objects they are.
        told = hash(frozenset(zip(map(id, keys), map(id, values))))
    elif isinstance(value, (list, tuple)):
        made = type(value)(_same_each(value))
        told = hash(tuple(map(id, made)))
    elif isinstance(value, (set, frozenset)):
        made = type(value)(_same_each(value))
        told = hash(frozenset(made))
    else:
        return value
    if len(_SAME) > _SAME_MOST:
        _SAME.clear()
        _SAME_ID.clear()
    held = _SAME.setdefault((type(made), told), [])
    # An id is another object's once its own has ended: the hash finds, and equality tells.
    for one in held:
        if one == made:
            return one
    held.append(made)
    _SAME_ID[id(made)] = made
    return made


def _same_each(values: Iterable) -> list:
    return [sys.intern(v) if type(v) is str else _same(v) for v in values]


def _shared(a: Analysis) -> Analysis:
    """An analysis, each string and collection of it the one every other analysis holds: the
    analyses of a tree's lanes name the same files for the same reasons, thousands each."""
    return Analysis(*map(_same, a))


def _store(lane: str, canon: bytes, part: str | None, commit: str, a: Analysis) -> None:
    path = _store_file(lane, canon, part, commit)
    if path is None:
        return
    text = json.dumps({**a._asdict(), "files": sorted(a.files), "reads": sorted(a.reads), "format": ANALYSIS_FORMAT},
                      sort_keys=True)
    try:
        plan_store.write_text(path, text)
    except OSError:
        # The store saves work; a run that cannot write it reads every lane itself next time.
        COUNTS["unwritten"] += 1
        return
    COUNTS["written"] += 1
    index = _index_file(lane, canon, part)
    if index is None or not _COMMIT_ID.fullmatch(commit):
        return
    kept = [commit, *(c for c in _stored(lane, canon, part) if c != commit)][:_STORE_DEPTH]
    _STORED.put(index, kept)
    try:
        plan_store.write_text(index, "\n".join([json.dumps({"lane": lane, "part": part}), *kept]))
    except OSError:
        COUNTS["unwritten"] += 1


def report() -> str:
    """Where this process's analyses came from and what it wrote, in one line: a second run of
    the same plan makes none. A run that made any adds who made them and where its time went."""
    where = STORE / _reader_version()[:16] if STORE is not None else "none (this process only)"
    return (f"lane_digest: analyses {COUNTS['made']} made, {COUNTS['stored']} from the store, "
            f"{COUNTS['carried']} carried in the run; store files {COUNTS['written']} written, "
            f"{COUNTS['unwritten']} unwritten, {COUNTS['unreadable']} unreadable, {COUNTS['unasked']} not saying "
            f"what they asked; parts listed "
            f"{COUNTS['listed']} time(s); told without records {COUNTS['told moved']} moved, "
            f"{COUNTS['told unmoved']} unmoved; digests {COUNTS['digests made']} made, "
            f"{COUNTS['digests read']} read back; records {COUNTS['records']} in {SPENT['recording']:.1f} s, "
            f"{COUNTS['records remembered']} remembered; explanations {COUNTS['explanations read']} read back; "
            f"program keys {COUNTS['program keys read']} read back; "
            f"python texts {COUNTS['texts made']} read, {COUNTS['texts read']} read back; "
            f"store {where}"
            + (f"\nlane_digest: made by this process {MADE_BY.get(0, 0)}, by "
               f"{len(MADE_BY) - (0 in MADE_BY)} worker(s) in {len(POOLS)} pool(s) of "
               f"{' '.join(str(n) for n in POOLS) or '-'}; slowest "
               f"{', '.join(f'{name} {seconds:.1f} s' for seconds, name in SLOWEST)}; seconds listing parts "
               f"{SPENT['listing']:.1f}, scanning {COUNTS['scanned']} Rust source(s) {SPENT['scanning']:.1f}, "
               f"narrowing {COUNTS['narrowed']} part(s) {SPENT['narrowing']:.1f}, "
               f"analysing {SPENT['analysing']:.1f} "
               f"({', '.join(f'{n} in {seconds:.1f}' for n, seconds in MAKES)}); {_memory()}" if MADE_BY else ""))


def _memory() -> str:
    """What this process and its workers held, in MB (`WORKER_MB`): a run's peak is these at once."""
    me = os.getpid()
    held = sorted(WORKER_MB.values(), reverse=True)
    return (f"MB held by this process {tool_memory.pss_mb(me)} (peak {tool_memory.peak_mb(me)} resident), "
            f"by {len(held)} worker(s) at most {max((h for h, _ in held), default=0)} after an item "
            f"(peak {max((p for _, p in held), default=0)} resident)")



#: A shell line's run of a gate through the wrapper: the word after the wrapper's name, read from
#: the executed lines with a newline after them, so a name ends at a blank, a quote or an operator;
#: and the words after it to the end of the command, which say the mode it runs in (`_selftest_alone`).
_GATE_RUN = re.compile(r"wz-verify\.sh[\"']?[ \t]+[\"']?([a-z_][a-z0-9_]*)[\"']?"
                       r"((?:[ \t]+[^\s;)|&<>`]+)*)(?=[\s\"';)|&<>`])")
#: A run of a gate through the wrapper whose name a word computes: which gate runs is not read.
_GATE_COMPUTED = re.compile(r"wz-verify\.sh[\"']?[ \t]+[\"']?\$")
#: A command that links, copies, moves or removes the files its words name, up to its end or to a
#: command put in one of them: it runs none of those files, the wrapper no more than another.
_FILE_COMMAND = re.compile(_COMMAND_LEAD + r"(?:cp|ln|mv|rm)(?=[ \t])[^\n;&|()`]*", re.M)
#: A run of another lane of the dispatch script, its path quoted or not.
_RUNS_LANE = re.compile(r"run-ci\.sh[\"']?\s+--layer")
#: The argv of a run of a gate's selftest alone, the one run a port may declare apart
#: (`const SELFTEST_READS`, `Gate::selftest_reads`).
SELFTEST = "--selftest"
#: A port's declaration of what a run of its gate reads, in the form rustfmt writes it: whether it
#: asks cargo about the graph, the paths it reads (files or directories, from the root), the
#: variables of the environment it reads and what it reads outside the tree, which no key holds.
#: The selftest's own declaration, read where a run is of the selftest alone.
_GATE_READS, _GATE_SELFTEST_READS = (
    re.compile(rf'\bconst {name}: Reads = Reads \{{\s*graph: (true|false),\s*'
               r'paths: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],\s*'
               r'env: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],\s*'
               r'outside: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],?\s*\};')
    for name in ("READS", "SELFTEST_READS"))
_GATE_PATH = re.compile(r'"([^"\\\n]*)"')


def _wrapper_runs(body: str) -> tuple[list[tuple[str, str]], str | None]:
    """The runs of a gate through the wrapper in the executed lines `body`: (each gate's name and
    the words after it, the first run whose name a word computes)."""
    run = _FILE_COMMAND.sub(";", body)
    computed = _GATE_COMPUTED.search(run)
    return _GATE_RUN.findall(run + "\n"), computed and computed.group(0)


def _selftest_alone(words: list[str]) -> bool:
    """Whether a gate run with `words` after the gate's name (quotes about a word dropped) runs
    its selftest alone. Any other word, a redirection's, an expansion or a continuation, makes it
    a run of another mode, held to what the port declares every run reads."""
    return [w.strip("\"'") for w in words] == [SELFTEST]


def gate_port(gate: str) -> str:
    """The file of the port of `gate`, a gate of tools/wz-verify."""
    return f"{GATE_PORTS}/{gate}.rs"


def gate_reads(tree, gate: str, selftest: bool = False) -> tuple[bool, list[str], list[str]] | str:
    """What a run of `gate` reads beside the binary's sources, as its port declares it (`const
    READS` of `gate_port(gate)`, which the binary's `Gate::reads` returns and every run of the gate
    is held to): whether it asks cargo about the graph, the files and directories of the tree it
    reads, and the variables of the environment it reads. A run of the selftest alone (`selftest`)
    reads what `const SELFTEST_READS` declares where the port declares it (`Gate::selftest_reads`,
    which that run is held to). What it reads outside the tree is declared beside them for whoever
    reads the port, and keyed by nothing. A string says why there is no declaration: the tree holds
    no such port, or the port declares no READS, so no plan keys a run of the gate in any mode."""
    text = tree.text(gate_port(gate))
    if text is None:
        return f"no gate {gate} is in {GATE_PORTS}"
    m = _GATE_READS.search(text)
    if m is None:
        return f"the port of {gate} declares no READS this reader reads"
    if selftest:
        m = _GATE_SELFTEST_READS.search(text) or m
    return m.group(1) == "true", _GATE_PATH.findall(m.group(2)), _GATE_PATH.findall(m.group(3))


class _Way(NamedTuple):
    """One reading of a text by a walk, and the reading that led to it, None where the walk began:
    `names` are the module's names or the shell's function this reading is of, none for a whole text.
    `used` is every name a module was read for then, those other importers asked for among them, which
    `_asked_way` narrows to the one that led on; None for a text run."""
    path: str
    names: tuple[str, ...] = ()
    before: _Way | None = None
    used: frozenset[str] | None = None

    def said(self) -> str:
        """The readings up to the walk's start, each as its text and the names it was read for. A
        text that led to itself (a function to another of one file) is said once, by the last."""
        steps: list[_Way] = []
        at: _Way | None = self
        while at is not None:
            if not steps or steps[-1].path != at.path:
                steps.append(at)
            at = at.before
        return " <- ".join(s.path + (f" for {', '.join(s.names[:4])}" if s.names else "")
                           + (f" and {len(s.names) - 4} more" if len(s.names) > 4 else "") for s in steps)


class _Unread(NamedTuple):
    """What a walk could not read: why, the reading of the text it stands in and its words there, ""
    where the whole text is meant."""
    why: str
    way: _Way
    said: str = ""


def _lines_said(text: str, said: str) -> list[int]:
    """The lines of `text` whose command, its continuations joined, holds the words `said`; blanks
    count as one. None for words the reader made of others (an array's elements, a bound name)."""
    wanted = " ".join(said.replace("\\\n", " ").split())
    found: list[int] = []
    at, held = 0, ""
    for number, line in enumerate(text.splitlines(), 1):
        at = at or number
        held += line[:-1] + " " if line.endswith("\\") else line
        if line.endswith("\\"):
            continue
        if wanted and wanted in " ".join(held.split()) and not held.lstrip().startswith("#"):
            found.append(at)
        at, held = 0, ""
    return found


def _asked_way(ctx: Ctx, r: _Reach, way: _Way | None, to: tuple[str, str | None] | None = None,
               seen: frozenset[tuple[str, str]] = frozenset()) -> _Way | None:
    """`way` with each module on it read for the one name that leads to the text after it (`to`, and
    the name asked of that one), and led to by the first importer that asks for that name. The walk
    reads a module for the names of every importer so far at once, so the reading alone would name
    an importer that has nothing to do with the call."""
    if way is None:
        return None
    if way.used is None or to is None:
        return way._replace(before=_asked_way(ctx, r, way.before, (way.path, None), seen))
    text = ctx.tree.text(way.path) or ""

    def leads(name: frozenset[str]) -> bool:
        got = names_in(text, posixpath.dirname(way.path), ctx.tree, ctx.dirs, "python", None, name)
        for part in (got, *(p for _, p in got.pending)):
            asked = part.imported.get(to[0], frozenset())
            if to[0] in part.scripts or asked is None or (to[0] in part.imported and (to[1] is None or to[1] in asked)):
                return True
        return False

    if not leads(frozenset()):
        for name in sorted(way.used):
            if (way.path, name) not in seen and leads(frozenset((name,))):
                before = r.asked.get((way.path, name), way.before)
                return _Way(way.path, (name,),
                            _asked_way(ctx, r, before, (way.path, name), seen | {(way.path, name)}))
    # Loading the module leads on whatever it is read for, or no one name does.
    return _Way(way.path, (), _asked_way(ctx, r, way.before, (way.path, None), seen))


def _unread(ctx: Ctx, r: _Reach) -> list[str]:
    """Each thing the walk could not read, with the file and the lines it is at and the way the walk
    came there (`_asked_way`): a reason that leaves them out sends its reader to look for the one
    call among every script the unit reaches."""
    tree = ctx.tree
    out: list[str] = []
    for why, way, said in r.unresolved:
        where = way.path
        lines = _lines_said(tree.text(where) or "", said) if where in tree.entries else []
        place = where + (":" + ",".join(map(str, lines[:3])) + (",..." if len(lines) > 3 else "") if lines
                         else f" ({' '.join(said.split())})" if said else "")
        with git_tree.unrecorded():
            came = _asked_way(ctx, r, way)
        out.append(f"{why}, at {place}" + (f" <- {came.before.said()}" if came.before else ""))
    return out


class _Reach:
    """What a walk of texts from their seeds reached (`_walk`)."""

    def form(self, sub: str, got: list[tuple[str, str]], ask: lane_graph.Ask, known: bool = True,
             unread: str = "") -> None:
        """One cargo call's build: the packages it names, each asked `ask`, in one feature
        resolution (`Analysis.why` "forms", `lane_forms`). A call whose features this reader
        cannot read builds a form it cannot name, and is none: its packages' arms are unknown."""
        if not known:
            self.unnamed.update((root, f"{sub} --features {unread}" if unread else sub, key) for root, key in got)
            return
        held: dict[str, set[str]] = {}
        for root, key in got:
            held.setdefault(root, set()).add(key)
        for root, keys in held.items():
            self.forms.add((root, sub, tuple(sorted(keys)), ask.features, ask.default, ask.dev))

    def build(self, root: str, key: str, ask: lane_graph.Ask, tests: bool = False) -> None:
        """A package a cargo call builds, and what the call asks of it (merged with every other's);
        `tests` when the call runs the tests of the targets it builds (`cargo test`)."""
        self.builds.setdefault(root, set()).add(key)
        held = self.asks.setdefault(root, {})
        held[key] = lane_graph.merge_asks(held[key], ask) if key in held else ask
        if tests:
            ran = self.tested.setdefault(root, {})
            before = ran.get(key, frozenset())
            ran[key] = None if before is None or ask.targets is None else before | ask.targets

    def __init__(self, whole: list[str] | None = None) -> None:
        self.scripts: dict[str, str] = {}
        self.files: set[str] = set()
        self.links: dict[str, str] = {}
        self.named_dirs: set[str] = set()
        self.builds: dict[str, set[str]] = {}
        #: what the builds ask of each package they name (`lane_graph.Ask`), by workspace
        self.asks: dict[str, dict[str, lane_graph.Ask]] = {}
        #: the targets whose tests a `cargo test` runs of each package it names (None for every
        #: one), by workspace
        self.tested: dict[str, dict[str, frozenset[str] | None]] = {}
        self.unresolved: list[_Unread] = []
        #: of each (module path, name), the reading of the first importer that asks for it
        self.asked: dict[tuple[str, str], _Way] = {}
        #: each cargo call this reader read, as (workspace, subcommand, packages, features or None
        #: for every one, with the default set, dev) (`form`): each is one resolution of features,
        #: which the lane's merged `asks` are not
        self.forms: set[tuple] = set()
        #: (workspace, subcommand, package) of each call whose features this reader cannot read
        self.unnamed: set[tuple[str, str, str]] = set()
        #: why the dispatch script is an input whole
        self.whole: list[str] = [] if whole is None else whole
        #: whether a text names the dispatch script as a script it runs, not only one it reads
        self.runs_runci = False
        self.reads_graph = False
        #: whether a text runs `cargo fmt` in a workspace this reader cannot tell
        #: (`lane_graph.format_inputs`), and the readings that do, as `named_by` holds them
        self.formats = False
        self.format_by: set[tuple[str, str]] = set()
        #: what made each file and directory an input, by the path: each reading that names it, as
        #: (the text, the text whose reading queued that one or ""); a gate's port for what the port
        #: declares. `explain` says it of a path that moved
        self.named_by: dict[str, set[tuple[str, str]]] = {}
        #: the readings that ask cargo about the graph, as `named_by` holds them
        self.graph_by: set[tuple[str, str]] = set()
        #: the text that first ran, imported or declared each text the walk read for what it
        #: names (not as the planner's code, which names nothing)
        self.via: dict[str, str] = {}
        #: what a python text reads of the environment that a program's key does not hold: a lane
        #: does not read it (its env is its unit's), a program's run is keyed by none of it
        self.environ: list[str] = []
        #: each gate a shell text runs through the wrapper, and why a plan has no declaration of
        #: what a run of it reads (None where its port declares one, which the reach holds)
        self.gates: dict[str, str | None] = {}
        #: each gate run read, by the gate and whether it runs the selftest alone
        self.gate_runs: set[tuple[str, bool]] = set()
        # The runs each script has been read in; a call site that adds one reads it again. Keyed
        # by the path and whether it is read as the planner's code, which names no input: a module
        # the planner and a lane's script both import is read for each.
        self.modes_read: dict[tuple[str, bool], frozenset[frozenset[str]] | None] = {}
        # The names each module imported and not run has been read for; an importer that uses
        # another reads it again.
        self.names_read: dict[tuple[str, bool], frozenset[str]] = {}
        #: each shell's function table, by the path of the script it runs (`_Space`)
        self.spaces: dict[str, _Space] = {}
        #: each library a shell sources and splits: what of it a shell reached, its functions' names
        #: and "" for its top; it is keyed by those (`_key_libraries`)
        self.libraries: dict[str, set[str]] = {}
        #: what a python text names that waits for another text's verdict (`_note_reads`): (the
        #: conditions, keyed as `_translated` keys them, or None when it is read; what it names;
        #: the text; its reading, as a step of the way and as `named_by` holds it)
        self.pending: list[tuple[frozenset | None, Named, str, _Way, tuple[str, str]]] = []
        #: of each (module path, top-level name), each importer's verdict on it: None, read; else
        #: the conditions under which that importer reads it
        self.exports_in: dict[tuple[str, str], list[frozenset | None]] = {}
        #: of each (module path, function, position or parameter name), the verdict of the
        #: function on what it is given, as `exports_in` holds one
        self.params: dict[tuple[str, str, int | str], list[frozenset | None]] = {}
        #: the test fixtures it asks for that it has read (`_read_fixture`), each with whether its
        #: recipe was read as a script the unit runs
        self.fixtures: dict[str, bool] = {}
        #: the declarations whose rows decided what it reads (`Analysis.reads`)
        self.tables: set[str] = set()


class _Space:
    """One shell's function table (see "A sourced library"): the definitions of the script it runs
    and of each library a text it reads sources, which of them the texts it read reach by name, and
    those texts, which hold every call of a function that runs."""

    def __init__(self, program: bool) -> None:
        #: whether a caller runs the script as a program, which may hand it a function's name to run
        #: as a word its texts do not spell (`_EXPANDED_COMMAND`)
        self.program = program
        #: each function by name: the (path, definition) of each text that defines it
        self.defs: dict[str, list[tuple[str, str]]] = {}
        self.reached: set[str] = set()
        self.spelled: set[str] = set()
        #: the texts a word of the texts glues an expansion onto (`glued_prefixes`): a function
        #: whose name starts with one may be called
        self.prefixes: set[str] = set()
        self.libraries: set[str] = set()
        self.texts: list[str] = []
        #: whether a text may call a function by a name it does not spell: every one is reached
        self.everything = False
        #: the texts whose cargo calls a function's parameters decide, read with the words its calls
        #: give (`_given_calls`) once every text that may call it is read
        self.positional: list[tuple[str, str]] = []


#: The fields of a node that hold a block of statements (or of handlers, or of cases).
_BLOCKS = ("body", "orelse", "finalbody", "handlers", "cases")
#: The types of the nodes that hold one: a lambda's or a conditional expression's `body` is one
#: expression, no block.
_BLOCK_NODES = tuple(getattr(ast, name) for name in (
    "FunctionDef", "AsyncFunctionDef", "ClassDef", "For", "AsyncFor", "While", "If", "With", "AsyncWith", "Try",
    "TryStar", "ExceptHandler", "Match", "match_case") if hasattr(ast, name))


def _lines_of(node: ast.AST) -> tuple[int, int] | None:
    """The first and last line a node spans; a `case` of a `match` from its pattern to its
    body's end."""
    if isinstance(node, ast.match_case):
        return node.pattern.lineno, node.body[-1].end_lineno or node.body[-1].lineno
    first, last = getattr(node, "lineno", None), getattr(node, "end_lineno", None)
    return None if first is None or last is None else (first, last)


def _lib_reached_of(parsed: _PyText, used: frozenset[str]) -> list[ast.AST] | None:
    """`_lib_reached` of a parse, once per names: what it says and what the key holds of it
    (`_reached_code`) read the same nodes."""
    asked = ("lib", used)
    if asked not in parsed.reached:
        parsed.reached[asked] = _lib_reached(parsed.module, used, parsed.lines)
    return parsed.reached[asked]


def _py_reached_of(parsed: _PyText, opts: PyOptions | None, given: frozenset[str]) -> list[ast.AST] | None:
    """`_py_reached` of a parse, once per run (None where its options cannot be read)."""
    asked = ("run", given)
    if asked not in parsed.reached:
        parsed.reached[asked] = None if opts is None else _py_reached(parsed.module, opts, given)
    return parsed.reached[asked]


@functools.lru_cache(maxsize=4096)
def _reached_code(text: str, runs: tuple[frozenset[str], ...], names: tuple[frozenset[str], ...]) -> str | None:
    """`_read_reached_code` of a python text, kept by the text (`TEXTS_STORE`)."""
    if not (runs or names):
        return None
    return _kept_text(_text_file(f"reached by {len(runs)} run(s)", text, *runs, *names),
                      lambda: _read_reached_code(text, runs, names), lambda code: code,
                      lambda doc: None if doc is None else str(doc))


def _read_reached_code(text: str, runs: tuple[frozenset[str], ...], names: tuple[frozenset[str], ...]) -> str | None:
    """What of a python text the runs `runs` and the importers' names `names` reach, as the key
    holds it: "code:" and SHA-256 over its reached lines in order, without their numbers, so an
    edit of a definition none of them reaches, or a line added above, keeps it. A line is reached
    when a node the reach holds spans it outside its blocks (`_py_reached`, `_lib_reached`), and a top-level
    definition's lines from its first decorator to its body when any of its body is: what names
    it and what it takes. None, the blob, when the text does not parse, a run's options cannot be
    read, or any of them reaches the whole text."""
    parsed = _py_text(text)
    if parsed is None:
        return None
    module, lines = parsed.module, parsed.lines
    nodes: list[ast.AST] = []
    for given in runs:
        got = _py_reached_of(parsed, py_options(text), given)
        if got is None:
            return None
        nodes.extend(got)
    for used in names:
        got = _lib_reached_of(parsed, used)
        if got is None:
            return None
        nodes.extend(got)
    # What runs nothing is not held: a bare string (a docstring) unless a reached node reads
    # `__doc__`, and a top-level import none of whose names a reached node reads; a module of the
    # tree it imports is keyed as its own text, and `__future__` changes how the text compiles.
    # Only nodes with a place: `Load` and the operators are one object each, shared by all. A
    # node inside a statement is reached through it (`_py_reached`, `_lib_reached`).
    seen = {id(n) for n in nodes if hasattr(n, "lineno")}
    wrapper = _wrapper_test(module)
    inert: set[int] = set()
    for stmt in module.body:
        # A decorator of `_WRAPPERS` keeps a definition nowhere: loading it does nothing while
        # nothing reached calls what it decorates.
        if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef)) and not any(
                id(b) in seen for b in stmt.body):
            for d in stmt.decorator_list:
                if wrapper(d):
                    inert.update(id(n) for n in ast.walk(d))
    read = {n.id for n in nodes if isinstance(n, ast.Name) and id(n) not in inert}
    # An import is held as the names a reached node reads of it, so an import of another name
    # on its line keeps the key.
    imports: dict[int, str] = {}
    for stmt in module.body:
        if isinstance(stmt, (ast.Import, ast.ImportFrom)) and not (
                isinstance(stmt, ast.ImportFrom) and stmt.module == "__future__"):
            inert.update(id(n) for n in ast.walk(stmt))
            kept = sorted(f"{a.name} as {a.asname}" if a.asname else a.name for a in stmt.names
                          if a.name == "*" or (a.asname or a.name.split(".")[0]) in read)
            if kept:
                imports[stmt.lineno] = (f"from {'.' * stmt.level}{stmt.module or ''} import {', '.join(kept)}"
                                        if isinstance(stmt, ast.ImportFrom) else f"import {', '.join(kept)}")
    if "__doc__" not in read:
        for node in nodes:
            if isinstance(node, ast.Expr) and id(node.value) in parsed.bare:
                inert.update(id(n) for n in ast.walk(node))
    held: set[int] = set()
    for node in nodes:
        if id(node) in inert:
            continue
        span = _lines_of(node)
        if span is None:
            continue
        if not isinstance(node, _BLOCK_NODES):
            held.update(range(span[0], span[1] + 1))
            continue
        own = set(range(span[0], span[1] + 1))
        # A block's statements are held where they are reached: an `if` reached holds its test,
        # not the branch no run takes.
        for name in _BLOCKS:
            block = getattr(node, name, None)
            for child in block if isinstance(block, list) else ():
                inner = _lines_of(child)
                if inner is not None:
                    own.difference_update(range(inner[0], inner[1] + 1))
        held |= own
    for stmt in module.body:
        if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)) and any(
                id(b) in seen for b in stmt.body):
            top = min([stmt.lineno] + [d.lineno for d in stmt.decorator_list])
            held.update(range(top, stmt.body[0].lineno))
    held -= set(imports)
    body = "\n".join(imports[k] if k in imports else lines[k - 1]
                     for k in sorted(held | set(imports)) if 0 < k <= len(lines))
    return "code:" + hashlib.sha256(body.encode("utf-8")).hexdigest()


def _narrow_scripts(tree, r: _Reach) -> None:
    """Each python text of `r.scripts` read only in runs and for names that reach part of it,
    keyed by that part (`_reached_code`) in place of its blob; every other text by its blob."""
    runs: dict[str, list[frozenset[str]]] = {}
    names: dict[str, list[frozenset[str]]] = {}
    whole: set[str] = set()
    for (path, _), mode in r.modes_read.items():
        if mode is None or not mode:
            whole.add(path)
        else:
            runs.setdefault(path, []).extend(sorted(mode, key=sorted))
    for (path, _), used in r.names_read.items():
        names.setdefault(path, []).append(used)
    for path in sorted(r.scripts):
        if path in whole or not (path in runs or path in names) or path not in tree.entries:
            continue
        view = _reached_code(tree.text(path) or "", tuple(runs.get(path, ())), tuple(names.get(path, ())))
        if view is not None:
            r.scripts[path] = view


def _key_libraries(tree, r: _Reach) -> None:
    """Each library of `r.libraries` keyed by what its shells reached of it: "defs:" and SHA-256 over
    the digest of its top and of each function reached, as `spec.runci` keys the dispatch script; one
    a text also runs as a program is read whole and keeps its blob."""
    for path, names in sorted(r.libraries.items()):
        parsed = library(tree.text(path) or "")
        if parsed is None or (path, False) in r.modes_read:
            continue
        r.scripts[path] = "defs:" + _sha(_canon({"top": _sha(parsed.top),
                                                  "defs": [[n, _sha(parsed.funcs[n])] for n in sorted(names - {""})]}))


def _reach_gate(tree, gate: str, r: _Reach, reading: tuple[str, str], selftest: bool = False) -> None:
    """Into `r`, what a run of `gate` that `reading` of a text makes (`_Reach.named_by`) reads as
    its port declares it (`gate_reads`, of the selftest alone where `selftest`): the port, the
    paths it names and the graph where it asks cargo about it; why there is no declaration in
    `r.gates`. A gate whose port declares none adds nothing: a lane that runs it states what it
    reads in its entry, and a plan keys no captured run of it."""
    if (gate, selftest) in r.gate_runs:
        return
    r.gate_runs.add((gate, selftest))
    declared = gate_reads(tree, gate, selftest)
    if isinstance(declared, str):
        r.gates[gate] = declared
        return
    r.gates[gate] = None
    graph, paths, env = declared
    port = gate_port(gate)
    r.via.setdefault(port, reading[0])
    if graph:
        r.reads_graph = True
        r.graph_by.add((port, reading[0]))
    r.files.add(port)
    r.named_by.setdefault(port, set()).add(reading)
    for path in paths:
        (r.files if path in tree.entries else r.named_dirs).add(path)
        r.named_by.setdefault(path, set()).add((port, reading[0]))
    r.environ.extend(f"{gate_port(gate)}: reads {name} of the environment"
                     for name in env if _unkeyed_variable(name))


#: One reading of a text by `_walk`: (the text, the directory of its file, its kind for
#: `names_in`, its path, the runs its call sites make (`call_modes`) or None for every mode, the names its
#: importers use when it is imported and not run, the text whose reading queued this one or "", and
#: for a shell text the path of the script whose shell runs it (`_Space`), "" for its own, and this
#: reading as a step of the way (`_Way`)).
_Reading = tuple[str, str, str, str, "frozenset[frozenset[str]] | None", "frozenset[str] | None", str, str, _Way]


def _forms_tables(tree: GitTree) -> dict[str, str]:
    """The tables of lane forms `tree` holds (`row_table.FORMS_TABLES`), by path."""
    return {path: tree.text(path) for path in row_table.FORMS_TABLES if path in tree.entries}


def _walk(ctx: Ctx, queue: list[_Reading], r: _Reach) -> None:
    """Read each text of `queue` and every text it runs or imports, into `r`: the scripts, the
    files and directories it names, the cargo builds it makes and what this reader cannot read."""
    tree = ctx.tree
    gitlinks = tree.gitlinks()
    forms_tables = _forms_tables(tree)
    while queue:
        text, base, kind, where, modes, used, parent, shell, way = queue.pop()
        reading = (where, parent)
        # The text a function's calls are read again in (`_given_calls`), before a form a word
        # decides is bound: the word each call gives is put in first.
        given_text = text
        if kind == "shell":
            # What a text builds of a set is the table's rows: a change of them moves the lane.
            for path in sorted(forms_tables_read(text, forms_tables)):
                r.files.add(path)
                r.tables.add(path)
                r.named_by.setdefault(path, set()).add(reading)
            given_text = declared_forms(text, list(forms_tables.values()))
            text = declared_form_values(given_text, list(forms_tables.values()))
        # A script read whole is a shell of its own: no other text reads its variables.
        whole = kind == "shell" and not shell
        body = executed(text)
        sourced: set[str] = set()
        if kind == "python":
            refs = python_runs_refs(text, modes, used)
            if refs is None:
                r.unresolved.append(_Unread(f"{where} does not parse as python, so what it spawns is unknown", way))
            else:
                declared, violated = cargo_workspaces(text, frozenset(ctx.spaces)) if refs.cargo else ((), ())
                if violated:
                    raise DigestError(f"{where} violates its declaration of the workspaces its cargo calls build in: "
                                      + "; ".join(violated))
                for sub, words in refs.cargo:
                    if sub in CARGO_READS:
                        r.reads_graph = True
                        r.graph_by.add(reading)
                    elif sub in CARGO_ASKS:
                        continue
                    else:
                        # The words of a list that say what it builds are the shell call they spell,
                        # in a directory this reader does not see; a call they leave open builds
                        # what any call of cargo in the tree can (`_every_package`).
                        plain = sub != "?" and words is not None and all(_PLAIN_WORD.fullmatch(w) for w in words)
                        # A computed `--features` value is left out of the words (`_CARGO_HOW`), so
                        # what they say of features is not read: every feature.
                        calls = [c._replace(features=None, default=True)
                                 for c in cargo_calls("cargo " + " ".join(words or ()))] if plain else []
                        resolved = [_resolve_call(ctx, call) for call in calls]
                        if calls and not any(why for _, _, why in resolved):
                            pairs = [pair for got, _, _ in resolved for pair in got]
                            built_links = [link for _, call_links, _ in resolved for link in call_links]
                        else:
                            pairs, built_links = _every_package(ctx, declared)
                        for root, key in pairs:
                            r.build(root, key, lane_graph.EVERY_FEATURE)
                        r.form(f"argv of {where}", pairs, lane_graph.EVERY_FEATURE, known=False)
                        for link in built_links:
                            r.links[link] = gitlinks[link]
            if refs is not None and refs.runs_lane:
                r.unresolved.append(_Unread(f"{where} runs another lane of run-ci.sh", way))
            if refs is not None:
                r.environ.extend(f"{where} {read}" for read in refs.environ)
        elif kind == "shell":
            violated = (*outside_names(text)[1], *generated_builds(text)[1])
            if violated:
                raise DigestError(f"{where} violates its declaration of what its cargo calls build: "
                                  + "; ".join(violated))
            if _RUNS_LANE.search(body):
                r.unresolved.append(_Unread("it runs another lane of run-ci.sh", way, _RUNS_LANE.search(body).group(0)))
            if _SPAWNS_CARGO.search(body):
                r.unresolved.append(_Unread("a text it runs spawns cargo from an argv list", way,
                                            _SPAWNS_CARGO.search(body).group(0)))
            shell = shell or where
            space = r.spaces.setdefault(shell, _Space(program=True))
            calls = []
            for call in cargo_calls(text):
                if call.sub in CARGO_READS:
                    r.reads_graph = True
                    r.graph_by.add(reading)
                    continue
                calls.append((call, *_resolve_call(ctx, call)))
            # A call a function's parameters decide, what it builds or the features it builds them
            # with, is read with the words its calls give, once every text of its shell is read
            # (`_given_calls`).
            waits = [bool(why and call.sub not in CARGO_FORMATS)
                     or bool(not call.features_known and _PARAMETERS.search(call.unread_features))
                     for call, _, _, why in calls]
            given = bool(_PARAMETERS.search(body)) and any(waits)
            if given:
                space.positional.append((given_text, way))
            for (call, got, call_links, why), wait in zip(calls, waits):
                if why and call.sub in CARGO_FORMATS:
                    # A formatter in a workspace not seen reads the sources of whichever it is.
                    r.formats = True
                    r.format_by.add(reading)
                    continue
                if given and wait:
                    continue
                for root, key in got:
                    r.build(root, key, call.ask(), call.sub == "test")
                if got and not why:
                    r.form(call.sub, got, call.ask(), call.features_known,
                           f"{call.unread_features} in {where}" if call.unread_features else "")
                for link in call_links:
                    r.links[link] = gitlinks[link]
                if why:
                    r.unresolved.append(_Unread(why, way, call.said))
            gate_runs, computed_run = _wrapper_runs(body)
            for gate, words in gate_runs:
                _reach_gate(tree, gate, r, reading, _selftest_alone(words.split()))
            if computed_run:
                r.unresolved.append(_Unread("it runs a gate through the wrapper whose name a word computes", way,
                                            computed_run))
            sourced = {p for m in _SOURCES.finditer(body)
                       for p in names_in(m.group(0), base, tree, ctx.dirs, "shell").scripts if not p.endswith(".py")}
        named = names_in(text, base, tree, ctx.dirs, kind, modes, used, whole)
        _apply_named(ctx, r, named, kind, text, way, reading, sourced, queue)
        if kind == "python":
            _note_reads(tree, r, where, base, python_runs_refs(text, modes, used), named, text, reading, way)
        if kind == "shell":
            _read_in_shell(ctx, r, shell, text, way, sourced, queue)
        if not queue:
            # What waits for another text's verdict is decided once every text is read; what it
            # names then is read in turn, and may hand on more.
            for named_then, text_then, way_then, reading_then in _resolve_reads(r):
                _apply_named(ctx, r, named_then, "python", text_then, way_then, reading_then, set(), queue)
        if not queue:
            for name, asker in _asked_fixtures(ctx, r):
                _read_fixture(ctx, r, name, asker, queue)
    for space in r.spaces.values():
        for text, way in space.positional:
            _given_calls(ctx, r, space, text, way)
        space.positional.clear()


#: The program that makes a test fixture present (`fixtures.py ensure <name>`), and the declaration of
#: every fixture's recipe and of what it reads.
FIXTURES, FIXTURE_DECL = "scripts/lib/fixtures.py", runci_plan.FIXTURE_DECL
#: What a Rust source calls to have a fixture made, by its name (crates/wz-codegen-build/src).
_FIXTURE_DOORS = re.compile(r"(?<!\w)(?:try_)?(?:ensure_fixture(?:_with)?|enter_network)\s*\(")
#: A string of a Rust source that has the shape of a fixture's name.
_FIXTURE_NAME = re.compile(r'"([a-z][\w.]*(?:-[\w.]+)*)"')
#: The crate the doors are defined in, which asks for none of itself.
_FIXTURE_CRATE = "crates/wz-codegen-build/"


@functools.lru_cache(maxsize=4)
def _declared_fixtures(text: str) -> dict[str, Any]:
    """The fixtures the declaration `text` holds, by name (`fixtures.parse`)."""
    try:
        return runci_plan.fixtures.parse(text)
    except runci_plan.fixtures.FixtureError as err:
        raise DigestError(f"{FIXTURE_DECL}: {err}") from err


def _word_given(space: _Space, holder: str | None, word: str,
                seen: frozenset[tuple[str, int]] = frozenset()) -> set[tuple[str, bool]]:
    """What a word of a command in function `holder` of `space` (None outside any) may be, each as
    (its text, True) or, where it is not all on the text, (what it starts with, False). A parameter
    of the function is the word each call of the function gives it."""
    word = word.replace('"', "").replace("'", "")
    if "$" not in word and "`" not in word:
        return {(word, True)}
    whole = _POSITIONAL.fullmatch(word)
    if whole is None:
        return {(re.split(r"[$`]", word, maxsplit=1)[0], False)}
    k = int(whole.group(1) or whole.group(2))
    sites = None if holder is None or space.everything else call_sites(space.texts, holder)
    if (holder is None or sites is None
            or any(name == holder and _REPOSITIONS.search(own) for text in space.texts for name, own in units(text))):
        return {("", False)}
    if (holder, k) in seen:
        return set()
    out: set[tuple[str, bool]] = set()
    for caller, words in sites:
        if any(re.search(r"\$\{?[@*]", w) for w in words):
            if len(words) != 1 or not _FORWARDED.fullmatch(words[0]):
                return {("", False)}
            out |= _word_given(space, caller, f"${k}", seen | {(holder, k)})
        elif k <= len(words):
            out |= _word_given(space, caller, words[k - 1], seen | {(holder, k)})
    return out


def _asked_fixtures(ctx: Ctx, r: _Reach) -> list[tuple[str, str]]:
    """The fixtures the shell texts of a walk ask for (`fixtures.py ensure <name>`) whose recipes it
    has not read, each with the script that asks: every declared one a name not all on the text
    may be."""
    if FIXTURE_DECL not in ctx.tree.entries:
        return []
    program = re.compile(rf"(?<![\w.-]){re.escape(posixpath.basename(FIXTURES))}[\"']?(?=[ \t])")
    asked: list[tuple[str, set[tuple[str, bool]]]] = []
    for shell, space in r.spaces.items():
        for text in space.texts:
            if posixpath.basename(FIXTURES) not in text:
                continue
            for holder, code in units(text):
                for m in program.finditer(code):
                    words = _site_words(code[m.end():].split("\n", 1)[0])
                    at = next((i for i, w in enumerate(words) if w in ("ensure", "key") or "$" in w or "`" in w), None)
                    if at is None:
                        continue
                    asked.append((shell, {("", False)} if words[at] not in ("ensure", "key") or at + 1 == len(words)
                                  else _word_given(space, holder, words[at + 1])))
    if not asked:
        return []
    r.tables.add(FIXTURE_DECL)
    out: dict[str, str] = {}
    for name in _declared_fixtures(ctx.tree.text(FIXTURE_DECL) or ""):
        for shell, given in asked:
            if not r.fixtures.get(name) and any(name == w if all_of_it else name.startswith(w) for w, all_of_it in given):
                out.setdefault(name, shell)
    return sorted(out.items())


def _read_fixture(ctx: Ctx, r: _Reach, name: str, asker: str, queue: list[_Reading] | None) -> None:
    """Into `r`, what making fixture `name` reads, as its declaration says: its inputs, the
    submodules it is built from and the fixtures it requires. A fixture that is a build of this
    tree's own programs (store `cargo`) names no source of them, since cargo's fingerprint is its
    key: its recipe is read as the script it runs, with the words it is given (`run_with`), into
    `queue`; with none, as the packages those words name."""
    walks = queue is not None
    if name in r.fixtures and (r.fixtures[name] or not walks):
        return
    r.fixtures[name] = walks
    tree, gitlinks = ctx.tree, ctx.tree.gitlinks()
    fixture = _declared_fixtures(tree.text(FIXTURE_DECL) or "")[name]
    for required in fixture.requires:
        _read_fixture(ctx, r, required, asker, queue)
    reading = (FIXTURE_DECL, asker)
    for path in (FIXTURE_DECL, *fixture.inputs):
        if path in tree.entries:
            r.files.add(path)
            r.named_by.setdefault(path, set()).add(reading)
    for path in fixture.sources:
        if path in gitlinks:
            r.links[path] = gitlinks[path]
            r.named_by.setdefault(path, set()).add(reading)
    if fixture.store != "cargo":
        return
    if queue is None:
        for word in fixture.recipe:
            for root, key in lane_graph.resolve(ctx.spaces, word) if _LITERAL.fullmatch(word) else []:
                r.build(root, key, lane_graph.EVERY_FEATURE)
        return
    at = next((i for i, w in enumerate(fixture.recipe) if w.endswith(".sh") and w in tree.entries), None)
    if at is None:
        r.unresolved.append(_Unread(f"the recipe of fixture {name} runs no script of the tree", _Way(FIXTURE_DECL)))
        return
    script = fixture.recipe[at]
    r.scripts[script] = tree.entries[script].oid
    r.via.setdefault(script, FIXTURE_DECL)
    # Every word it is given is known, so none of them is a function's name for it to call.
    shell = f"{script} for {name}"
    r.spaces[shell] = _Space(program=False)
    queue.append((run_with(tree.text(script) or "", tuple(fixture.recipe[at + 1:])), posixpath.dirname(script),
                  "shell", script, None, None, FIXTURE_DECL, shell, _Way(script, (), _Way(FIXTURE_DECL))))


#: Of each Rust source, by its blob: whether it calls a door (`_FIXTURE_DOORS`), and each string it
#: holds that may be a fixture's name.
_FIXTURE_WORDS: dict[str, tuple[bool, frozenset[str]]] = {}


def _fixture_words(tree: GitTree, path: str) -> tuple[bool, frozenset[str]]:
    oid = tree.entries[path].oid
    if oid not in _FIXTURE_WORDS:
        text = tree.text(path) or ""
        _FIXTURE_WORDS[oid] = (_FIXTURE_DOORS.search(text) is not None,
                               frozenset(m.group(1) for m in _FIXTURE_NAME.finditer(text)))
    return _FIXTURE_WORDS[oid]


def _read_tested_fixtures(ctx: Ctx, r: _Reach) -> None:
    """Into `r`, the fixtures the tests of its builds ask for by a door of
    crates/wz-codegen-build: where a source they build calls one (`_FIXTURE_DOORS`), each fixture
    any source of the build spells the name of, since a door is handed a name by whatever calls it.
    Which of a crate's tests a unit runs is not read, so these are more than it asks for, and each
    is held by what its declaration says alone: the recipe a unit's own shell asks for is walked."""
    if not r.tested or FIXTURE_DECL not in ctx.tree.entries:
        return
    tree = ctx.tree
    made = _built(ctx, r.builds, r.asks, r.files)
    sources = [(p, *_fixture_words(tree, p)) for p in sorted(made.kept) if p.endswith(".rs")]
    asker = next((p for p, calls, _ in sources if calls and not p.startswith(_FIXTURE_CRATE)), None)
    if asker is None:
        return
    r.tables.add(FIXTURE_DECL)
    names = frozenset(_declared_fixtures(tree.text(FIXTURE_DECL) or ""))
    for name in sorted((names & frozenset().union(*(words for *_, words in sources))) - r.fixtures.keys()):
        _read_fixture(ctx, r, name, asker, None)


def _apply_named(ctx: Ctx, r: _Reach, named: Named, kind: str, text: str, way: _Way, reading: tuple,
                 sourced: set[str], queue: list[_Reading]) -> None:
    """Into `r`, what a text names, read as `way`: its files, directories and gitlinks, and the
    scripts it runs and modules it imports, queued to be read in turn."""
    tree = ctx.tree
    where = way.path
    gitlinks = tree.gitlinks()
    for link in named.links:
        r.links[link] = gitlinks[link]
    r.named_dirs |= named.dirs
    r.files |= named.files
    for path in named.links | named.dirs | named.files:
        r.named_by.setdefault(path, set()).add(reading)
    if RUNCI in named.files:
        r.whole.append(f"{where} reads it")
    # A module imported whose use is not read may run any of its code, as a script spawned does.
    for path in sorted(named.scripts | {p for p, n in named.imported.items() if n is None}):
        if path == RUNCI:
            # Another lane of it run whole, or the script read by a command of a shell text.
            r.whole.append(f"a text of {where} names it (another lane run whole, or the script read)")
            r.runs_runci = True
            continue
        if path in sourced:
            # Read into the shell that sources it, as the functions it reaches (`_read_in_shell`).
            continue
        data = tree.read(path) or b""
        script = data.decode("utf-8", "replace")
        is_python = path.endswith(".py") or data.startswith(b"#!/usr/bin/env python")
        sub = "code" if kind == "code" else ("python" if is_python else "shell")
        # A shell line that runs a python script says which of its modes runs; anything else
        # (an import, a spawn, a declaration) may run any.
        mode = (call_modes(text, path, py_options(script), tree.text(where) if where in tree.entries else None)
                if kind == "shell" and sub == "python" else None)
        key = (path, sub == "code")
        if key in r.modes_read:
            before = r.modes_read[key]
            if before is None or (mode is not None and mode <= before):
                continue
            mode = None if mode is None else before | mode
        r.modes_read[key] = mode
        r.scripts[path] = tree.entries[path].oid
        if sub != "code":
            r.via.setdefault(path, where)
        queue.append((script, posixpath.dirname(path), sub, path, mode, None, where, "", _Way(path, (), way)))
    for path, names in sorted(named.imported.items(), key=lambda item: item[0]):
        # A module the planner's code imports is code too: it names no input either.
        sub = "code" if kind == "code" else "python"
        key = (path, sub == "code")
        if names is None or r.modes_read.get(key, frozenset()) is None:
            continue
        before = r.names_read.get(key)
        if before is not None and names <= before:
            continue
        for name in names:
            r.asked.setdefault((path, name), way)
        names = names if before is None else before | names
        r.names_read[key] = names
        r.scripts[path] = tree.entries[path].oid
        if sub != "code":
            r.via.setdefault(path, where)
        queue.append(((tree.read(path) or b"").decode("utf-8", "replace"), posixpath.dirname(path),
                      sub, path, None, names, where, "", _Way(path, (), way, names)))


def _translated(tree, where: str, base: str, conds: frozenset, searched: Sequence[str] = ()) -> frozenset | None:
    """The conditions of a text at `where` (`Cond`) as the walk keys them: an export by the
    text's path, a call by the path of each file the module may be (any of which may read it);
    None, read, where it is no file of the tree (the standard library, a package installed)."""
    out = set()
    for cond in conds:
        if cond[0] == "export":
            out.add(("export", where, cond[1]))
            continue
        _, mod, fn, slot = cond
        paths = _module_paths(tree, base, mod, searched)
        if not paths:
            return None
        out.update(("call", path, fn, slot) for path in paths)
    return frozenset(out)


def _note_reads(tree, r: _Reach, where: str, base: str, refs: PyRefs | None, named: Named, text: str,
                reading: tuple, way: _Way) -> None:
    """The facts of a python text the walk decides its pending paths by (`_resolve_reads`): what it
    names under conditions, whether it reads the names it uses of the modules it imports, and
    whether its functions read what they are given."""
    if refs is None:
        return
    for conds, part in named.pending:
        keyed = _translated(tree, where, base, conds, refs.searched)
        r.pending.append((keyed, part, text, way, reading))
    for mod, name, read, conds in refs.imports_read:
        keyed = None if read else _translated(tree, where, base, conds, refs.searched)
        for path in _module_paths(tree, base, mod, refs.searched):
            r.exports_in.setdefault((path, name), []).append(keyed)
    for fn, pos, name, read, conds in refs.params:
        keyed = None if read else _translated(tree, where, base, conds, refs.searched)
        for slot in ([pos] if pos is not None else []) + [name]:
            r.params.setdefault((where, fn, slot), []).append(keyed)


def _resolve_reads(r: _Reach) -> list[tuple[Named, str, _Way, tuple]]:
    """The pending paths of `r` that are read, taken out of it: the least fixed point of the
    conditions every text of the walk gives (`_note_reads`). An export is read where an importer
    reads the name, or hands it on to what reads it; a value given to a function of another module
    where that function reads its parameter, or hands it on; a function no text of the walk says
    anything of (a class, a parameter it does not name) reads what it is given."""
    read: set = set()

    def holds(alternatives: list | None) -> bool:
        if alternatives is None:
            return True
        return any(keyed is None or keyed & read for keyed in alternatives)

    def facts(cond: tuple) -> list | None:
        if cond[0] == "export":
            return r.exports_in.get((cond[1], cond[2]), [])
        return r.params.get((cond[1], cond[2], cond[3]))

    changed = True
    while changed:
        changed = False
        wanted: set = set()
        for keyed, *_ in r.pending:
            wanted |= keyed or set()
        for alternatives in (*r.exports_in.values(), *r.params.values()):
            for keyed in alternatives:
                wanted |= keyed or set()
        for cond in wanted - read:
            if holds(facts(cond)):
                read.add(cond)
                changed = True
    out: list[tuple[Named, str, _Way, tuple]] = []
    kept = []
    for keyed, part, text, way, reading in r.pending:
        if keyed is None or keyed & read:
            out.append((part, text, way, reading))
        else:
            kept.append((keyed, part, text, way, reading))
    r.pending[:] = kept
    return out


def _read_in_shell(ctx: Ctx, r: _Reach, shell: str, text: str, way: _Way, sourced: set[str],
                   queue: list[_Reading]) -> None:
    """Into the function table of `shell` (`_Space`), a text its shell runs: the libraries it
    sources, whose top runs here and whose functions join the table, and every function of the table
    the texts read so far name, queued to be read in turn."""
    tree = ctx.tree
    where = way.path
    space = r.spaces[shell]
    space.texts.append(text)
    space.spelled |= spelled(text)
    space.prefixes |= glued_prefixes(text)
    if computed_calls(text) or (space.program and _EXPANDED_COMMAND.search(executed(text))):
        space.everything = True
    for path in sorted(sourced - space.libraries):
        space.libraries.add(path)
        r.scripts.setdefault(path, tree.entries[path].oid)
        r.via.setdefault(path, where)
        lib_text = tree.text(path) or ""
        parsed = library(lib_text)
        if parsed is None:
            # A library this reader cannot split is read whole, as the shell runs it.
            r.modes_read[(path, False)] = None
            r.scripts[path] = tree.entries[path].oid
            queue.append((lib_text, posixpath.dirname(path), "shell", path, None, None, where, shell, _Way(path, (), way)))
            continue
        r.libraries.setdefault(path, set()).add("")
        for name, definition in parsed.funcs.items():
            space.defs.setdefault(name, []).append((path, definition))
        queue.append((parsed.top, posixpath.dirname(path), "shell", path, None, None, where, shell, _Way(path, (), way)))
    prefixes = tuple(space.prefixes)
    names = (set(space.defs) if space.everything
             else {n for n in space.defs if n in space.spelled or n.startswith(prefixes)})
    for name in sorted(names - space.reached):
        space.reached.add(name)
        for path, definition in space.defs[name]:
            if path in r.libraries:
                r.libraries[path].add(name)
            queue.append((definition, posixpath.dirname(path), "shell", path, None, None, where, shell,
                          _Way(path, (name,), way)))


def _may_call(space: _Space, name: str) -> bool:
    """Whether a text of `space` may call function `name`, by a call `call_sites` reads or any
    other way: a word of a function but its own that spells it (in a string too, which a command
    may run), one that glues an expansion onto a start of it (`called`), or a text that may call a
    function by a name it does not spell. A function the shell reaches (`_Space.reached`), a lane's
    own among them, which its dispatch line calls, is called."""
    if space.everything or space.program or name in space.reached:
        return True
    return any(name in called(own, {name}) for text in space.texts for held, own in units(text) if held != name)


def _given_calls(ctx: Ctx, r: _Reach, space: _Space, text: str, way: _Way) -> None:
    """The cargo calls of `text` that a function's parameters decide, read in each function it
    defines (`units`) as each call of the function runs them (`given_sites`, `given_texts`); a call
    that leaves one unread is unresolved, as the text alone would leave it. A forward of the words
    a wrapper of cargo itself is given is the call each cargo call makes where it stands."""
    gitlinks = ctx.tree.gitlinks()
    where = way.path
    tables = list(_forms_tables(ctx.tree).values())
    # A function's code holds no comment, and what the text declares of its calls is one.
    declared = "".join(f"{line}\n" for line in _CALLS_DECL.findall(text))
    # A function defined in the text runs where the text's own bindings are in scope.
    scope = text_constants(declared_form_values(text, tables))
    for name, unit in units(text):
        if name is None or name == "cargo" or not _PARAMETERS.search(unit):
            given = [unit]
        else:
            sites, covered = given_sites(space.texts, name)
            if sites == [] and not covered and not _may_call(space, name):
                # No text of the unit may call it: it runs nothing here, as a function of the
                # dispatch script no lane reaches is none of that lane's.
                given = []
            elif sites is None or not (sites or covered):
                given = [unit]
            else:
                # Each call of it runs it with its words, a word that is what the text binds once
                # (`text_constants`) that value; a forward into cargo's own wrapper is the cargo
                # call of that wrapper's caller, read where that stands.
                bound = dict(scope)
                sites = [[_expand(word, bound) for word in words] for words in sites]
                given = given_texts(unit, sites) if sites else []
        for once in given:
            for call in cargo_calls(declared + declared_form_values(once, tables), scope):
                if call.sub in CARGO_READS:
                    continue
                got, call_links, why = _resolve_call(ctx, call)
                if why and (call.sub in CARGO_FORMATS or (name == "cargo" and why.startswith(FORWARDS_WHY))):
                    continue
                for root, key in got:
                    r.build(root, key, call.ask(), call.sub == "test")
                if got and not why:
                    r.form(call.sub, got, call.ask(), call.features_known,
                           f"{call.unread_features} in {where}" if call.unread_features else "")
                for link in call_links:
                    r.links[link] = gitlinks[link]
                if why:
                    r.unresolved.append(_Unread(why, way, call.said))


class _Built(NamedTuple):
    """What the packages a lane builds read (`_built`)."""
    #: the files of their closures (`lane_graph.inputs`)
    paths: frozenset[str]
    links: dict[str, str]
    lock: frozenset[str]
    #: those of `paths` the builds read (`lane_graph.test_free`), what one is listed with in place
    #: of its blob, and what they name outside themselves (`lane_graph.named_reach`)
    kept: frozenset[str]
    views: dict[str, str]
    named: frozenset[str]
    named_links: dict[str, str]


#: What the closures of a tree's builds hold, and what they name, by the hash of the commit, the
#: packages built and what is asked of each: the parts of a lane, and many lanes, build alike. Those read last, up to 64 MB each,
#: each with what reading it asked of the tree's paths (`git_tree.kept`).
_CLOSURES = git_tree.Bounded(64 << 20, lambda _key, pair: git_tree.held_bytes(pair))
_BUILT = git_tree.Bounded(64 << 20, lambda _key, pair: git_tree.held_bytes(pair))


def _built(ctx: Ctx, builds: dict[str, set[str]], asks: dict[str, dict[str, lane_graph.Ask]],
           files: set[str]) -> _Built:
    """What a lane that builds `builds` ({workspace root: packages}, as `asks` asks of them) and
    names `files` itself reads of them."""
    tree = ctx.tree
    key = _sha(_canon([tree.commit, sorted((root, sorted(keys)) for root, keys in builds.items()),
                       sorted((root, k, [None if x is None else sorted(x) if isinstance(x, frozenset) else x for x in ask])
                              for root, held in asks.items() for k, ask in held.items())]))

    def closure() -> tuple:
        lock: set[str] = set()
        links: dict[str, str] = {}
        paths: set[str] = set()
        for root, keys in sorted(builds.items()):
            held, ws_links, entries = lane_graph.inputs(tree, ctx.spaces[root], keys, asks.get(root))
            paths |= held
            links.update(ws_links)
            lock.update(f"{root}: {e}" for e in entries)
        dropped, views = lane_graph.test_free(tree, ctx.spaces, builds, paths, asks)
        return frozenset(paths), links, frozenset(lock), frozenset(paths - dropped), views

    paths, links, lock, kept, views = git_tree.kept(_CLOSURES, key, closure)
    # What the closure names outside its packages (an `include!` of a generated source, a build
    # script a manifest names) is read as the build reads it.
    named, named_links = git_tree.kept(_BUILT, key,
                                       lambda: _frozen(lane_graph.named_reach(tree, ctx.spaces, kept, views)))
    # A file the lane names itself is listed whole, whatever else builds it.
    if any(p in files for p in views):
        views = {p: v for p, v in views.items() if p not in files}
    return _Built(paths, links, lock, kept, views, named, named_links)


@functools.lru_cache(maxsize=8)
def _budget_rows(text: str) -> tuple[tuple[str, tuple], ...] | None:
    """(script, row) of each row of a table of budgets; None for a text that is none, at which every
    tool stops."""
    try:
        return tuple((b.script, (b.name, b.mem_mb, b.where)) for b in tool_memory.parse(text)[1])
    except tool_memory.Malformed:
        return None


def _tool_rows(tree, scripts: Iterable[str]) -> str:
    """What `TOOL_TABLE` is listed with for a unit that runs or imports `scripts`: the rows of those of
    its directory, or the whole text where it holds no rows."""
    text = tree.text(TOOL_TABLE) or ""
    rows = _budget_rows(text)
    place = posixpath.dirname(TOOL_TABLE)
    names = {posixpath.basename(p) for p in scripts if posixpath.dirname(p) == place}
    return TOOL_ROWS + _sha(text if rows is None else _canon([row for script, row in rows if script in names]))


def _by_tools_alone(tree, r: _Reach, globs: Iterable[str] = ()) -> bool:
    """Whether the scripts of a unit read `TOOL_TABLE` through `TOOL_HOLDER` alone: no directory or
    glob of the unit holds it, and no other script it runs names it or its reader."""
    return ({text for text, _ in r.named_by.get(TOOL_TABLE, ())} == {TOOL_HOLDER}
            and not any(d == "" or TOOL_TABLE.startswith(d + "/") for d in r.named_dirs)
            and not any(glob_regex(g).fullmatch(TOOL_TABLE) for g in globs)
            and not any(p != TOOL_HOLDER and _TABLE_READER.search(tree.text(p) or "") for p in r.scripts))


def _table_view(tree, why: dict[str, list], scripts: Iterable[str], files: set[str], built: bool) -> dict[str, str]:
    """The view of `TOOL_TABLE` for a unit whose scripts read it as `why` says (`BY_TOOLS`); none for
    one whose build reads it (`built`): a Rust source that names it may read every row. A part asks it
    of its own build, since the lane's builds packages the part does not."""
    return {TOOL_TABLE: _tool_rows(tree, scripts)} if BY_TOOLS in why and TOOL_TABLE in files and not built else {}


def _rows_stand(root: Path, now: str, d: "Delta", a: Analysis) -> bool:
    """Whether the rows an analysis lists `TOOL_TABLE` with are the ones at `now`, a change `d` away."""
    rows = a.views.get(TOOL_TABLE)
    return rows is None or TOOL_TABLE not in d.paths or _tool_rows(_tree(root, now), a.scripts) == rows


def _frozen(reached: tuple[set[str], dict[str, str]]) -> tuple[frozenset[str], dict[str, str]]:
    return frozenset(reached[0]), reached[1]


def _analyse(ctx: Ctx, lane: str, part: str | None = None) -> Analysis:
    """`_analysis` with what it asked of the tree's paths (`Analysis.probes`)."""
    with git_tree.recording() as asked:
        made = _analysis(ctx, lane, part)
    return made._replace(probes=git_tree.gather(asked))


def _analysis(ctx: Ctx, lane: str, part: str | None = None) -> Analysis:
    if lane not in ctx.dispatch:
        raise DigestError(f"lane {lane} is not in the dispatch table of {RUNCI} at {ctx.tree.commit[:12]}")
    entry = ctx.decls.get(lane)
    if entry is None:
        raise DigestError(f"lane {lane} has no readable entry in {lane_decl.DECL_PATH} at {ctx.tree.commit[:12]}")
    fn = ctx.dispatch[lane]
    # Why the dispatch script is an input whole (see "The dispatch script"); empty when the lane's
    # key holds only the definitions it runs.
    whole: list[str] = []
    if fn not in ctx.funcs:
        whole.append(f"it defines no function {fn} this reader found")
    funcs = ctx.funcs
    if part is not None and not whole:
        # The part's run executes the lane's function less the other parts' legs; what those legs
        # call is not reached, so the part's key holds neither.
        try:
            funcs = {**ctx.funcs, fn: runci_plan.leg_slice(ctx.funcs[fn], part)}
        except ValueError as err:
            raise DigestError(f"lane {lane} at {ctx.tree.commit[:12]}: {err}") from err
    functions: list[str] = []
    if not whole:
        seeds = {fn, "run_layer"} | called(ctx.preamble, funcs)
        functions = function_closure(funcs, seeds)
        reached = [("the code outside its functions", ctx.preamble)] + [(n, funcs[n]) for n in functions]
        for where, text in reached:
            for construct in computed_calls(text):
                whole.append(f"{where} may call a function by a name it does not spell ({construct})")
    texts = [(ctx.text, ())] if whole else [(ctx.preamble, ())] + [(funcs[n], (n,)) for n in functions]
    tree = ctx.tree
    gitlinks = tree.gitlinks()
    opaque: list[str] = []
    r = _Reach(whole)
    # The script's shell: its functions, and those of each library a text it runs sources.
    dispatch = r.spaces[RUNCI] = _Space(program=False)
    dispatch.defs = {n: [(RUNCI, t)] for n, t in funcs.items()}
    dispatch.reached = set(funcs) if whole else set(functions)
    unit_file = bool(whole)
    # (text, the directory of its file, its kind for `names_in`, its path, the options its call
    # sites pass or None for every mode, the names its importers use when it is imported and not
    # run); the dispatch script is in scripts/ and runs from the root, so a name in it is tried
    # against both.
    queue: list[_Reading] = [(text, "scripts", "shell", RUNCI, None, None, "", RUNCI, _Way(RUNCI, names))
                             for text, names in texts]
    # Every unit runs through the planner; a tree without one (a selftest's) has nothing to add.
    for path in ([PLANNER] if PLANNER in tree.entries else []) + ([entry.legs] if entry.legs else []):
        if path not in tree.entries:
            opaque.append(f"{path} is named by the lane's entry and is not in the tree")
            continue
        r.scripts[path] = tree.entries[path].oid
        if path == entry.legs:
            r.via.setdefault(path, f"the entry of lane {lane}")
        kind = "code" if path == PLANNER else ("python" if path.endswith(".py") else "shell")
        text = tree.text(path) or ""
        # The unit runs the planner with its own argv: the modes that argv passes are its code.
        mode = (call_modes(" ".join(runci_plan.unit(lane, runci_plan.Asks(), part)["argv"]), path,
                           py_options(text)) if kind == "code" else None)
        r.modes_read[(path, kind == "code")] = mode
        queue.append((text, posixpath.dirname(path), kind, path, mode, None, "", "", _Way(path)))
    _walk(ctx, queue, r)
    _read_tested_fixtures(ctx, r)
    if not unit_file and dispatch.everything:
        whole.append("a library it sources may call a function by a name it does not spell")
        unit_file = True
    runci: dict
    if unit_file:
        runci = {"unit": "file"}
    else:
        # A function of the script a library's function names runs too.
        functions = sorted(n for n in dispatch.reached if n in funcs)
        runci = {"unit": "definitions", "top": _sha(ctx.preamble),
                 "defs": [[n, _sha(funcs[n])] for n in functions]}
    _narrow_scripts(tree, r)
    _key_libraries(tree, r)
    scripts, files, links, named_dirs, builds = r.scripts, r.files, r.links, r.named_dirs, r.builds
    reads_graph = r.reads_graph
    for d in named_dirs:
        for path in tree.under(d):
            if path in gitlinks:
                links[path] = gitlinks[path]
            else:
                files.add(path)
    for pattern in entry.decl:
        for path in tree.glob(pattern):
            if path in gitlinks:
                links[path] = gitlinks[path]
            else:
                files.add(path)
    for spec in entry.packages:
        got = lane_graph.resolve(ctx.spaces, spec)
        if not got:
            opaque.append(f"declared package {spec} resolves to no package")
        for root, key in got:
            r.build(root, key, lane_graph.EVERY_FEATURE)
    if entry.legs and entry.legs in tree.entries:
        try:
            for name in lane_decl.leg_packages(tree.text(entry.legs) or ""):
                got = lane_graph.resolve(ctx.spaces, name)
                if not got:
                    opaque.append(f"leg package {name} of {entry.legs} resolves to no package")
                for root, key in got:
                    r.build(root, key, lane_graph.EVERY_FEATURE)
        except ValueError as err:
            opaque.append(f"{entry.legs}: {err}")
    present: set[str] = set()
    if reads_graph:
        graph_paths, graph_links = lane_graph.manifest_inputs(tree)
        # A path that decides which targets cargo discovers is read for being there, not for what
        # it holds, as a program's run reads it (`program_record`).
        present = {p for p in graph_paths - files if not lane_graph.graph_file(p)}
        files |= graph_paths - present
        links.update(graph_links)
    if r.formats:
        format_paths, format_links = lane_graph.format_inputs(tree)
        files |= format_paths
        links.update(format_links)
    # A declaration of what the lane builds stands for the calls this reader cannot read.
    if r.unresolved and not (entry.packages or entry.legs):
        opaque.extend(_unread(ctx, r))
    made = _built(ctx, builds, r.asks, files)
    built, named, views, lock = made.paths, made.named, dict(made.views), made.lock
    links.update(made.links)
    files |= made.kept
    files |= named
    links.update(made.named_links)
    # What nothing but the graph reads is listed by its being there.
    views.update({p: PRESENT for p in present - files})
    files |= present
    if RUNCI in files and not whole:
        whole.append("a directory or a declared glob the lane reads holds it")
    if whole:
        files.add(RUNCI)
        runci = {**runci, "unit": "file", "why": sorted(set(whole))}
    why: dict[str, list] = {f"named:{p}": sorted([w, q] for w, q in readings) for p, readings in r.named_by.items()}
    why.update({f"glob:{pattern}": [] for pattern in entry.decl})
    if reads_graph:
        why["graph"] = sorted([w, q] for w, q in r.graph_by)
    if r.formats:
        why["format"] = sorted([w, q] for w, q in r.format_by)
    why.update({f"build:{root}": sorted(keys) for root, keys in builds.items()})
    if r.tested:
        why["tests"] = sorted([root, key, None if t is None else sorted(t)]
                              for root, ran in r.tested.items() for key, t in ran.items())
    if r.unnamed:
        why["unnamed"] = sorted([root, sub, key] for root, sub, key in r.unnamed)
    if r.forms:
        why["forms"] = sorted(([root, sub, list(keys), None if feats is None else sorted(feats), default, dev]
                               for root, sub, keys, feats, default, dev in r.forms),
                              key=lambda f: json.dumps(f, sort_keys=True))
    if _by_tools_alone(tree, r, entry.decl):
        why[BY_TOOLS] = []
    views.update(_table_view(tree, why, scripts, files, TOOL_TABLE in built or TOOL_TABLE in named))
    return Analysis(runci, scripts, files, links, sorted(lock), sorted(set(opaque)), views,
                    frozenset(scripts) | frozenset(built) | {p for p in named if p.endswith((".rs", ".py"))} | r.tables,
                    why, dict(r.via))


# -- the machine -----------------------------------------------------------------------------------


def _ask(argv: list[str]) -> str:
    """A program's stdout, or `unavailable: ...` when it does not answer; never an install."""
    env = dict(os.environ, RUSTUP_AUTO_INSTALL="0")
    try:
        done = subprocess.run(argv, capture_output=True, text=True, timeout=60, check=False, env=env)
    except (OSError, subprocess.TimeoutExpired) as err:
        return f"unavailable: {type(err).__name__}"
    if done.returncode != 0:
        return f"unavailable: rc={done.returncode}"
    return done.stdout.strip()


_MACHINE: dict[str | None, dict[str, str]] = {}


def machine_reader(channel: str | None) -> dict[str, str]:
    """What this machine reports (see the module docstring). A tool that does not answer is
    recorded as unavailable, which is a value of the key like any other."""
    if channel not in _MACHINE:
        plus = [f"+{channel}"] if channel else []
        try:
            machine = _sha(Path("/etc/machine-id").read_bytes().strip())
        except OSError:
            machine = "unavailable"
        _MACHINE[channel] = {
            "rustc": _ask(["rustc", *plus, "-vV"]),
            "cargo": _ask(["cargo", *plus, "-V"]),
            "cc": (_ask(["cc", "--version"]).splitlines() or [""])[0],
            "python": _ask(["python3", "--version"]),
            "machine": machine,
        }
    return _MACHINE[channel]


#: What the env reads of a tree, by its commit (`_tree_env`): the toolchain channel and the rest
#: of the env, which every lane of the tree shares.
_TREE_ENV: dict[str, tuple[str | None, dict]] = {}


def _tree_env(tree: GitTree) -> tuple[str | None, dict]:
    if tree.commit not in _TREE_ENV:
        toolchain = tree.text(TOOLCHAIN) or ""
        m = re.search(r'(?m)^\s*channel\s*=\s*"([^"]+)"', toolchain)
        upstream = re.search(r"(?m)^UPSTREAM_VERSION\s*=.*$", tree.text(UPSTREAM) or "")
        pin = tree.entries.get(ORACLE_PIN)
        _TREE_ENV[tree.commit] = (m.group(1) if m else None, {
            "toolchain": tree.entries[TOOLCHAIN].oid if TOOLCHAIN in tree.entries else None,
            "oracle_pin": pin.oid if pin else None,
            "upstream_version": upstream.group(0) if upstream else None,
        })
    return _TREE_ENV[tree.commit]


class ToolTable(NamedTuple):
    """A `[tools.<name>]` table of bx.toml as a lane's key holds it: the table as read, so a comment
    near it is not part of it, and the version its `version_file` holds by its `version_pattern`,
    which a bump of moves the lanes that ask the tool and no other."""

    table: dict
    version: list[str]
    #: the file the version is read from, which a record's env therefore reads (`told`)
    version_file: str | None


#: The tool tables of a tree, by its commit (`_tool_tables`): None where bx.toml does not read.
_TOOL_TABLES: dict[str, dict[str, ToolTable] | None] = {}


def _tool_tables(tree: GitTree) -> dict[str, ToolTable] | None:
    """Each tool table of the tree's bx.toml (`wz_config.bx_tools`), by name; None when bx.toml is a TOML the
    floor's reader refuses, and every lane is then keyed by every table's text (`_lane_tools`)."""
    if tree.commit not in _TOOL_TABLES:
        try:
            doc = read_decl_toml(tree.text(BX_TOML) or "")
        except ValueError:
            _TOOL_TABLES[tree.commit] = None
            return None
        out: dict[str, ToolTable] = {}
        for name, table in sorted(bx_tools(doc).items()):
            if not isinstance(table, dict):
                continue
            path, pattern = table.get("version_file"), table.get("version_pattern")
            version: list[str] = []
            if isinstance(path, str) and isinstance(pattern, str):
                found = re.compile(pattern, re.M)
                # Its group where the pattern has one and it took part, else the whole match.
                version = sorted({m.group(0) if not found.groups or m.group(1) is None else m.group(1)
                                  for m in found.finditer(tree.text(path) or "")})
            out[str(name)] = ToolTable(table, version, path if isinstance(path, str) else None)
        _TOOL_TABLES[tree.commit] = out
    return _TOOL_TABLES[tree.commit]


def _asks_tool(needed_by: object, lane: str, scripts: Iterable[str]) -> bool:
    """Whether a tool's `needed_by` names the lane: its id, `--layer <id>`, or a script the lane
    runs, by its path or the end of it (`capability_cost_gate.py`)."""
    if not isinstance(needed_by, list):
        return False
    paths = list(scripts)
    for named in needed_by:
        if not isinstance(named, str):
            continue
        if named in (lane, f"--layer {lane}"):
            return True
        if any(p == named or p.endswith("/" + named) for p in paths):
            return True
    return False


def _lane_tools(tree: GitTree, lane: str, unit: dict, scripts: Iterable[str]) -> dict:
    """The tool tables a lane's key holds: the tools its unit asks (`runci_plan.Asks.tools`) and
    those whose `needed_by` names it. A tool no lane asks moves no lane's key; a bx.toml the reader
    refuses keys every lane by the text of all its tables, as the key did before it read them."""
    tables = _tool_tables(tree)
    if tables is None:
        bx = tree.text(BX_TOML) or ""
        return {"*": _sha("\n".join(re.findall(r"(?ms)^\[(?:platform\.linux\.)?tools\.[^\]]+\]\n.*?(?=^\[|\Z)", bx)))}
    asked = set(unit.get("tools") or [])
    paths = list(scripts)
    return {name: {"table": t.table, "version": t.version} for name, t in tables.items()
            if name in asked or _asks_tool(t.table.get("needed_by"), lane, paths)}


def _env(ctx: Ctx, reader: EnvReader, tools: dict) -> dict:
    """The record's env. The machine's identity is left out of every lane's, an E lane's too: the
    machine that reads a record plans the lane and is not the one that runs it (a build machine of
    the fleet, or a hosted runner whose image the hosted key holds), so it would key a verdict by
    who asked for it. The machine a verdict was judged on is its receipt's (`host`), and an E lane
    that passes on one and fails on another at one digest reads as flaky there."""
    channel, env = _tree_env(ctx.tree)
    machine = dict(reader(channel))
    machine.pop("machine", None)
    return {**env, "tools": tools, "machine": machine}


# -- the public functions --------------------------------------------------------------------------


#: What each lane asks of a machine, by the tree whose dispatch script and tests it reads.
_ASKS: dict[str, dict[str, runci_plan.Asks]] = {}
#: The network doors of each tree, by tree id (`runci_plan.tree_doors`).
_DOORS: dict[str, list] = {}


def _doors(ctx: Ctx) -> list:
    """The network doors of the tree `ctx` reads: a lane that runs a test behind one asks for a
    stack of its own, and the test is the tree's, not the checkout's the digest runs in."""
    if ctx.tree.tree not in _DOORS:
        _DOORS[ctx.tree.tree] = runci_plan.tree_doors(ctx.tree)
    return _DOORS[ctx.tree.tree]


def _unit(ctx: Ctx, lane: str, part: str | None) -> dict:
    """The planner's unit for the lane (or one part of it), as `bx --checks ci` receives it."""
    if ctx.tree.tree not in _ASKS:
        _ASKS[ctx.tree.tree] = runci_plan.planner_asks(ctx.text, doors=_doors(ctx))
    entry = ctx.decls.get(lane)
    hosted = ctx.hosted.get(lane)
    image = runci_plan.tree_image(ctx.tree.text(BX_TOML) or "") if hosted is not None and hosted.image else None
    resources = None if entry is None else entry.resources
    if resources is not None and part is not None and lane in runci_plan.PRODUCT_PARTED:
        resources = runci_plan.part_resources(resources, formal_units.mem_of(_units(ctx, lane)).get(part))
    return runci_plan.unit(lane, _ASKS[ctx.tree.tree].get(lane, runci_plan.Asks()), part, resources, image)


def _locked_image(ctx: Ctx, image: dict) -> str:
    """The line of the tree's lock that a unit's `image` selects, as the tree holds it; empty when
    the lock has none, and the unit then runs on the machine (docs/build-image.md)."""
    import image_lock

    line, _ = image_lock.select_line(ctx.tree.text(image["lock"]) or "", tuple(image["select"]))
    return "" if line is None else " ".join(line.columns)


class _Record(dict):
    """A record `record` made, with its digest once asked (`_digest_of`)."""

    digest: str | None = None


def _record_bytes(_key: object, rec: dict) -> int:
    """About the bytes a record holds of its own; an opaque one's inputs are its tree's."""
    return 4096 + 100 * len(rec["spec"]["scripts"]) + (0 if rec["opaque"] else 16 * len(rec["inputs"]["files"]))


#: The records made last in this process, by root, commit, unit, the commit whose declaration was
#: read and machine: a plan digests a lane and then explains it from the same two records. Nothing
#: changes a record once made. Bounded: a check's thousands of units list thousands of files each.
_RECORDS = git_tree.Bounded(64 << 20, _record_bytes)


def record(root: Path, rev: str, lane_id: str, *, env_reader: EnvReader | None = None,
           decls_from: str | None = None) -> dict:
    key = (str(Path(root).resolve()), _commit_of(root, rev), lane_id,
           None if decls_from is None else _commit_of(root, decls_from), env_reader)
    if key in _RECORDS:
        COUNTS["records remembered"] += 1
        return _RECORDS.take(key, dict)
    started = time.monotonic()
    try:
        return _RECORDS.take(key, lambda: _record(root, rev, lane_id, env_reader, decls_from))
    finally:
        COUNTS["records"] += 1
        SPENT["recording"] += time.monotonic() - started


def _record(root: Path, rev: str, lane_id: str, env_reader: EnvReader | None, decls_from: str | None) -> dict:
    if lane_id.startswith(JOB_UNIT):
        return _job_record(context(root, rev), lane_id)
    ctx = context(root, rev, decls_from=decls_from)
    lane, part = _split_id(lane_id)
    a = analyse(ctx, lane, part)
    entry = ctx.decls[lane]
    hosted = ctx.hosted.get(lane)
    unit = _unit(ctx, lane, part)
    spec = {
        "lane": lane,
        "part": part,
        "fn": ctx.dispatch[lane],
        "decl": lane_decl.canonical(entry),
        "unit": unit,
        "hosted": None if hosted is None else {"env": hosted.env, "prep": [[e, argv] for e, argv in hosted.prep]},
        "runci": a.runci,
        "scripts": sorted([p, oid] for p, oid in a.scripts.items()),
    }
    if "image" in unit:
        # The plan line names the image by its lock, so the line the lock holds is the environment.
        spec["image"] = _locked_image(ctx, unit["image"])
    inputs = _whole_tree(ctx.tree) if a.opaque else _listing(ctx.tree, a)
    return _Record({
        "schema": SCHEMA,
        "lane": lane_id,
        "opaque": a.opaque,
        "spec": spec,
        "env": _env(ctx, env_reader or machine_reader, _lane_tools(ctx.tree, lane, spec["unit"], a.scripts)),
        "inputs": inputs,
    })


#: The inputs of an opaque record at a commit, and their canonical bytes: every opaque unit of a
#: tree lists the same whole tree, read and encoded once.
_WHOLE: dict[str, tuple[dict, bytes]] = {}


#: Each file row a listing of a tree holds, with its canonical bytes, by commit and then by the
#: path and the blob or view it is listed with: the lanes of a tree list mostly the same files,
#: so each row is made and encoded once.
_ROWS: dict[str, dict[tuple[str, str], tuple[list, bytes]]] = {}


class _Listing(dict):
    """The inputs `_listing` made, with the canonical bytes of its rows."""

    encoded: list[bytes]


def _listing(tree: GitTree, a: Analysis) -> dict:
    """The inputs of a record that is not opaque: each file of the analysis the tree has, with its
    mode and its blob or view, its gitlinks and its lock, in the order the canonical bytes take.
    A path is listed once, so the rows sort by their paths."""
    rows = _ROWS.setdefault(tree.commit, {})
    entries = tree.entries
    files: list[list] = []
    encoded: list[bytes] = []
    for p in sorted(p for p in a.files if p in entries):
        entry = entries[p]
        listed = a.views.get(p, entry.oid)
        row = rows.get((p, listed))
        if row is None:
            item = [p, entry.mode, listed]
            row = rows[(p, listed)] = (item, _canon(item))
        files.append(row[0])
        encoded.append(row[1])
    inputs = _Listing(files=files, gitlinks=sorted([p, c] for p, c in a.links.items()), lock=a.lock)
    inputs.encoded = encoded
    return inputs


def _listing_bytes(inputs: dict) -> bytes | None:
    """`_canon(inputs)` of a listing `_listing` made, from its rows' bytes; None for any other."""
    if not isinstance(inputs, _Listing):
        return None
    return (b'{"files":[' + b",".join(inputs.encoded) + b'],"gitlinks":' + _canon(inputs["gitlinks"])
            + b',"lock":' + _canon(inputs["lock"]) + b"}")


def _whole_tree(tree: GitTree) -> dict:
    if tree.commit not in _WHOLE:
        inputs = {"files": sorted([p, e.mode, e.oid] for p, e in tree.entries.items() if e.kind == "blob"),
                  "gitlinks": sorted([p, c] for p, c in tree.gitlinks().items()), "lock": []}
        _WHOLE[tree.commit] = (inputs, _canon(inputs))
    return _WHOLE[tree.commit][0]


def digest(root: Path, rev: str, lane_id: str, *, env_reader: EnvReader | None = None,
           decls_from: str | None = None) -> str:
    """D(L, t): read back from `DIGEST_STORE` where this machine's report keys it (`_Digests`),
    else made from the record. `keep_stores` keeps those made."""
    return _digests(root, env_reader or machine_reader).of(rev, lane_id, decls_from)


def digests(root: Path, rev: str, *, env_reader: EnvReader | None = None,
            tables: dict | None = None) -> list[tuple[str, str]]:
    """Each unit of G(rev) and its D(L, t), in G's order."""
    return [(u["id"], digest(root, rev, u["id"], env_reader=env_reader)) for u in lanes(root, rev, tables=tables)]


def keyed_lanes(root: Path, rev: str, names: Iterable[str] | None = None, *, decls_from: str | None = None,
                env_reader: EnvReader | None = None, tables: dict | None = None) -> list[dict]:
    """The units of G(rev) that `names` names, each with its D(L, t): a unit by its id, every part
    of a lane by the lane's, every unit when None. A lane not named is not analysed."""
    named = None if names is None else set(names)
    only = None if named is None else {_split_id(name)[0] for name in named}
    return [{**u, "digest": digest(root, rev, u["id"], env_reader=env_reader, decls_from=decls_from)}
            for u in lanes(root, rev, tables=tables, decls_from=decls_from, only=only)
            if named is None or u["id"] in named or u["lane"] in named]


#: The digests of each checkout and reader this process asked for (`digest`).
_DIGESTS: dict[tuple[str, EnvReader], "_Digests"] = {}


def _digests(root: Path, reader: EnvReader) -> "_Digests":
    key = (str(Path(root).resolve()), reader)
    if key not in _DIGESTS:
        _DIGESTS[key] = _Digests(root, reader)
    return _DIGESTS[key]


def keep_stores() -> None:
    """Keeps every digest `digest` and every sentence `explain` made in this process where its
    key is kept (`_Digests`, `EXPLAIN_STORE`)."""
    for digests in _DIGESTS.values():
        digests.keep()
    for named, table, new in _EXPLAINED.values():
        made = sorted(new)
        new.clear()
        for lane_id in made:
            path = _explained_file(named, lane_id)
            if path is None:
                continue
            try:
                plan_store.write_text(path, json.dumps({"lane": lane_id, "said": table[lane_id]}, sort_keys=True))
            except OSError:
                COUNTS["unwritten"] += 1
            else:
                COUNTS["written"] += 1


def _digest_of(rec: _Record) -> str:
    """The digest of a record `record` made, made once."""
    if rec.digest is None:
        rec.digest = digest_of(rec)
    return rec.digest


#: The variable that names, to a copy of the tree with no checkout of its own, the checkout whose
#: artifact directory holds the copy's build of its gates (scripts/wz-verify.sh).
BUILD_CHECKOUT = "WZ_VERIFY_BUILD_CHECKOUT"


@contextlib.contextmanager
def _checkout(root: Path, tree: GitTree) -> Iterator[Path]:
    """A directory holding `tree`'s files: `root` itself when its HEAD is that tree and nothing
    tracked is modified, else the tree unpacked into a temporary directory, whose gates build in
    `root`'s artifact directory (`BUILD_CHECKOUT`) while it is in use."""
    head = git(root, "rev-parse", "HEAD^{tree}").decode().strip()
    dirty = git(root, "status", "--porcelain", "--untracked-files=no").strip()
    if head == tree.tree and not dirty:
        yield Path(root)
        return
    with tempfile.TemporaryDirectory(prefix="wz-lane-digest-") as tmp:
        _unpack(root, tree.commit, Path(tmp))
        before = os.environ.get(BUILD_CHECKOUT)
        os.environ[BUILD_CHECKOUT] = str(Path(root).resolve())
        try:
            yield Path(tmp)
        finally:
            if before is None:
                os.environ.pop(BUILD_CHECKOUT, None)
            else:
                os.environ[BUILD_CHECKOUT] = before


def _unpack(root: Path, commit: str, into: Path) -> None:
    """`commit`'s tree written into `into`, streamed from `git archive` through `tar`: the tree
    is some 200 MB, which held in memory and written by `tarfile` took twice as long."""
    with tempfile.TemporaryFile() as said:
        archive = subprocess.Popen(["git", "-C", str(root), "archive", "--format=tar", commit],
                                   stdout=subprocess.PIPE, stderr=said, env=repo_env(root))
        try:
            untar = subprocess.run(["tar", "-x", "-f", "-", "-C", str(into)], stdin=archive.stdout,
                                   capture_output=True, check=False)
        finally:
            archive.stdout.close()
            archive.wait()
        said.seek(0)
        git_said = said.read().decode("utf-8", "replace").strip()
    if archive.returncode != 0:
        raise GitError(f"git archive {commit} in {root} failed (rc={archive.returncode}): {git_said}")
    if untar.returncode != 0:
        raise GitError(f"tar could not unpack the archive of {commit} (rc={untar.returncode}): "
                       f"{untar.stderr.decode('utf-8', 'replace').strip()}")


def own_parting(text: str, parted: dict[str, tuple[str, list[str]]]) -> dict[str, tuple[str, list[str]]]:
    """Of `parted`, the lanes the dispatch script `text` parts itself: a lane of its table whose
    function reads the lane's part key. A lane it does not part is planned whole in it."""
    bodies = runci_plan.lane_bodies(text)
    return {lane: entry for lane, entry in parted.items()
            if lane in bodies and f"${{{entry[0]}" in bodies[lane]}


#: The planner's lane tables beside its parting, by the key of `tables` that names each, and the
#: table `runci_plan.plan` reads where that key names none.
_LANE_TABLES = (("commands", lambda: runci_plan.LANE_COMMANDS), ("packages", lambda: runci_plan.LANE_PACKAGES),
                ("tools", lambda: runci_plan.LANE_TOOLS), ("modules", lambda: runci_plan.LANE_MODULES))


def own_tables(text: str, tables: dict) -> dict:
    """`tables` with each lane table of the planner (`_LANE_TABLES`, its own where `tables` names
    none) cut to the lanes the dispatch script `text` has. A tree only compared was dispatched
    before the planner's tables were written, so a row of a lane it does not have is a lane added
    since, of which it has nothing to judge, and not a stale row: `runci_plan.plan` refuses a row
    whose lane the dispatch table no longer has, which is the judged tree's question alone."""
    have = set(runci_plan.lanes(text))
    out = dict(tables)
    for key, default in _LANE_TABLES:
        table = tables.get(key)
        out[key] = {lane: row for lane, row in (default() if table is None else table).items() if lane in have}
    return out


def lanes(root: Path, rev: str, *, tables: dict | None = None, decls_from: str | None = None,
          judged: bool = True, only: set[str] | None = None) -> list[dict]:
    """G(rev): one entry per unit of the planner. `judged` is the tree a verdict is asked of: the
    planner refuses it when a parted lane's function never reads its key, since every part's unit
    would run the whole lane. A tree only compared with it (a base) was planned by its own
    script, so a lane that script does not part (`own_parting`) is one unit there, the bare lane
    id, and every part of it at the judged tree differs from it. `only` names the lanes asked
    for: the units of any other lane are neither analysed nor returned."""
    ctx, units = _planned(root, rev, tables=tables, decls_from=decls_from, judged=judged, only=only)
    if only is not None:
        units = [u for u in units if _split_id(u["name"])[0] in only]
    analyse_all(ctx, [_split_id(u["name"]) for u in units])
    out: list[dict] = []
    for u in units:
        lane, part = _split_id(u["name"])
        out.append({
            "id": u["name"],
            "lane": lane,
            "part": part,
            "class": ctx.decls[lane].cls,
            "tier": ctx.decls[lane].tier,
            "opaque": bool(analyse(ctx, lane, part).opaque),
            "unit": u,
        })
    return out


def _planned(root: Path, rev: str, *, tables: dict | None = None, decls_from: str | None = None,
             judged: bool = True, only: set[str] | None = None) -> tuple[Ctx, list[dict]]:
    """The context of rev and the planner's units there, which `lanes` analyses (see it). A lane
    parted by a product that `only` does not name is not planned: its product is made only by
    building the judge it lists with, which no other lane's units need."""
    ctx = context(root, rev, decls_from=decls_from)
    tables = tables if tables is not None else {}
    parted = tables.get("parted")
    listing = parted if parted is not None else runci_plan.PARTED_LANES
    if not judged:
        listing = parted = own_parting(ctx.text, listing)
        try:
            tables = own_tables(ctx.text, tables)
        except ValueError as err:
            raise DigestError(f"the planner refuses the tree of {rev}: {err}") from err
    listed = {lane: got for lane, (_, argv) in listing.items()
              if lane not in runci_plan.PRODUCT_PARTED and (got := _stored_parts(ctx.tree, argv)) is not None}
    # A lane parted by a product is listed from it, which bx keeps by what it is made of. Where no
    # product can be had (a machine with no bx and none kept), and at a tree only compared whose
    # product cannot be made, the lane has no unit at all: it is unjudged there, never planned
    # under a key the product's units would not have.
    unjudged: set[str] = set()
    mem_by_part: dict[str, dict[str, int]] = {}
    if only is not None:
        unjudged = {lane for lane in listing if lane in runci_plan.PRODUCT_PARTED and lane not in only}
        if unjudged:
            listing = parted = {k: v for k, v in listing.items() if k not in unjudged}
    for lane in [lane for lane in listing if lane in runci_plan.PRODUCT_PARTED]:
        try:
            units_there = _units(ctx, lane)
            listed[lane], mem_by_part[lane] = formal_units.parts_of(units_there), formal_units.mem_of(units_there)
        except DigestError as err:
            if judged and not isinstance(err.__cause__, formal_units.Unavailable):
                raise DigestError(f"the planner refuses the tree of {rev}: {err}") from err
            COUNTS["unjudged"] += 1
            unjudged.add(lane)
            listing = parted = {k: v for k, v in listing.items() if k != lane}
    with contextlib.ExitStack() as stack:
        if len(listed) < len(listing):
            started = time.monotonic()
            where = stack.enter_context(_checkout(Path(root), ctx.tree))
            stack.enter_context(_chdir(where))
            todo = [(lane, argv) for lane, (_, argv) in listing.items() if lane not in listed]

            def read(lane: str, argv: list[str]) -> list[str] | None:
                try:
                    return runci_plan.read_parts(lane, argv)
                except ValueError:
                    # The planner lists it again in its own order of checks and refuses the tree.
                    return None

            # Each lister is a process of its own, which reads the checkout and writes nothing; as
            # many at once as the plan has workers (`wz_jobs.workers`).
            with concurrent.futures.ThreadPoolExecutor(max_workers=wz_jobs.workers(len(todo))) as listers:
                got = list(listers.map(lambda ask: read(*ask), todo))
            for (lane, argv), parts in zip(todo, got):
                if parts is None:
                    continue
                listed[lane] = parts
                COUNTS["listed"] += 1
                _store_parts(ctx.tree, argv, parts)
            SPENT["listing"] += time.monotonic() - started
        try:
            units = runci_plan.plan(ctx.text, None, ctx.hosted, tables.get("commands"),
                                    tables.get("packages"), parted, listed, tables.get("tools"),
                                    doors=_doors(ctx), modules_by_lane=tables.get("modules"),
                                    resources_by_lane={lane: e.resources for lane, e in ctx.decls.items()
                                                       if e.resources is not None},
                                    mem_by_part=mem_by_part,
                                    image=runci_plan.tree_image(ctx.tree.text(BX_TOML) or ""))
        except ValueError as err:
            raise DigestError(f"the planner refuses the tree of {rev}: {err}") from err
    undeclared = sorted({u["name"].split(":")[0] for u in units} - set(ctx.decls))
    if undeclared and decls_from is None:
        raise DigestError(f"lane(s) with no readable entry in {lane_decl.DECL_PATH}: {', '.join(undeclared)}")
    # Neither tree declares these, so the lane set of `decls_from` (whose own read refuses an
    # undeclared lane) holds none of them, and no comparison with it asks about them.
    return ctx, [u for u in units if _split_id(u["name"])[0] in ctx.decls.keys() - unjudged]


#: Where the parts each lister of a parted lane printed at a tree are kept between runs; None
#: keeps none. A lister runs in a checkout of the tree (`_checkout`) and lists from its files, so
#: what it printed at one tree it prints there again. In the plan store (`plan_store.py`).
PARTS_STORE: Path | None = plan_store.store("lane-digest/parts")


def _parts_file(tree: GitTree, argv: list[str]) -> Path | None:
    if PARTS_STORE is None:
        return None
    name = hashlib.sha256(json.dumps([tree.tree, argv]).encode()).hexdigest()
    return PARTS_STORE / _reader_version()[:16] / f"{name}.json"


def _stored_parts(tree: GitTree, argv: list[str]) -> list[str] | None:
    """The parts `argv` listed at `tree`, as `runci_plan.read_parts` read them; None when the
    store has none or its file does not read as one."""
    path = _parts_file(tree, argv)
    if path is None:
        return None
    try:
        doc = json.loads(plan_store.read_text(path))
    except FileNotFoundError:
        return None
    except (OSError, ValueError):
        COUNTS["unreadable"] += 1
        return None
    parts = doc.get("parts") if isinstance(doc, dict) and doc.get("argv") == argv else None
    if not (isinstance(parts, list) and parts and all(isinstance(p, str) for p in parts)):
        COUNTS["unreadable"] += 1
        return None
    return parts


def _store_parts(tree: GitTree, argv: list[str], parts: list[str]) -> None:
    path = _parts_file(tree, argv)
    if path is None:
        return
    try:
        plan_store.write_text(path, json.dumps({"argv": argv, "tree": tree.tree, "parts": parts}, sort_keys=True))
    except OSError:
        # The store saves work; a run that cannot write it lists the parts itself next time.
        COUNTS["unwritten"] += 1
    else:
        COUNTS["written"] += 1


#: Where what a program of the tree printed is kept by `program_digest`; None keeps none. In
#: the clone's plan store (`plan_store.py`).
PROGRAMS_STORE: Path | None = plan_store.store("lane-digest/programs")
#: The variables of this process's environment a program's run is keyed by: the tree's own, the
#: toolchain's, and the action of bx it runs in, which every tool held to a budget looks at. A run
#: gets the whole environment; any other variable it reads is not keyed.
_PROGRAM_ENVIRON = re.compile(r"^(WZ_(?!TOOL_MEMORY_)|CARGO|RUST|BX_ACTION$)")
#: The variables that say what of its machine a run may take: what bx granted it, and what holds it
#: to its memory (`tool_memory.py`, whose HELD_ENV is the id of the process that asks). They bound
#: how a program runs and not what it prints, so they are in no key and a read of one costs none.
_BOUND_ENVIRON = re.compile(r"^(BX_GRANT_|WZ_TOOL_MEMORY_)")


def _unkeyed_variable(name: str) -> bool:
    """Whether what a program prints may follow the variable `name`, which its key does not hold."""
    return not (_PROGRAM_ENVIRON.match(name) or _BOUND_ENVIRON.match(name))


#: Why each program `program_record` gave no key has none, by (path, argv, cwd): a plan runs it
#: every time, and says why (`preflight_shapes.Queries`).
UNKEYED: dict[tuple[str, tuple[str, ...], str], str] = {}


#: Where each program's key is kept: a key is a function of a commit's tree, the words, the
#: directory, the variables `_PROGRAM_ENVIRON` matches, what the machine reports and the reader's
#: code, which name its record; the index of what it is asked with names the last
#: `KEPT_PROGRAM_KEYS` commits that have one. None keeps none. In the clone's plan store
#: (`plan_store.py`).
PROGRAM_KEYS_STORE: Path | None = plan_store.store("lane-digest/program-keys")
KEPT_PROGRAM_KEYS = 8


def _program_slot(root: Path, commit: str, path: str, argv: list[str], cwd: str, env: list[str],
                  env_reader: EnvReader | None) -> str | None:
    """The name of what a program is asked with, but for the commit."""
    if PROGRAM_KEYS_STORE is None or env_reader not in (None, machine_reader):
        return None
    try:
        channel, _ = _tree_env(_tree(root, commit))
    except GitError:
        return None
    return _sha(_canon([path, list(argv), cwd, sorted(env),
                        {k: v for k, v in sorted(os.environ.items()) if _PROGRAM_ENVIRON.match(k)},
                        machine_reader(channel)]))


def _program_key_file(slot: str, commit: str) -> Path:
    assert PROGRAM_KEYS_STORE is not None
    name = _sha(f"{slot}\0{commit}")
    return PROGRAM_KEYS_STORE / _reader_version()[:16] / name[:2] / f"{name}.json"


def _program_key_index(slot: str) -> Path | None:
    index = plan_store.index(PROGRAM_KEYS_STORE)
    return None if index is None else index / _reader_version()[:16] / f"{slot[:32]}.json"


def _program_key_commits(slot: str) -> list[str]:
    """The commits the index of `slot` names, the latest first; none where it has no index."""
    path = _program_key_index(slot)
    if path is None:
        return []
    try:
        doc = json.loads(plan_store.read_text(path))
    except FileNotFoundError:
        return []
    except (OSError, ValueError):
        COUNTS["unreadable"] += 1
        return []
    return [c for c in doc if isinstance(c, str) and _COMMIT_ID.fullmatch(c)] if isinstance(doc, list) else []


def _kept_program_key(slot: str, commit: str) -> dict | None:
    """The record of `slot` at `commit`: its key (None: it has none), why it has none and what it
    read; None where the store has none or it does not read as one."""
    try:
        doc = json.loads(plan_store.read_text(_program_key_file(slot, commit)))
    except FileNotFoundError:
        return None
    except (OSError, ValueError):
        COUNTS["unreadable"] += 1
        return None
    if not (isinstance(doc, dict) and isinstance(doc.get("why"), str) and isinstance(doc.get("reads"), list)
            and (doc.get("key") is None or isinstance(doc.get("key"), str))):
        COUNTS["unreadable"] += 1
        return None
    return doc


def _program_key_carried(root: Path, then: str, now: str, reads: list[str]) -> bool:
    """Whether a run's key at commit `then`, whose record lists `reads` (its scripts and files),
    is its key at `now`: no path was added or removed and nothing of the context moved, so every
    name it resolves, directory it lists and graph it asks resolves alike (`delta`), and no
    path it read differs."""
    if then == now:
        return True
    d = delta(root, then, now)
    return d is not None and not d.wide and d.paths.isdisjoint(reads)


def program_digest(root: Path, rev: str, path: str, argv: list[str], *, cwd: str = "",
                   env: Iterable[str] = (), env_reader: EnvReader | None = None) -> str | None:
    """The key of a program's run (`program_record`), kept (`PROGRAM_KEYS_STORE`) with what its
    record read, and read back at its commit, or at another where none of that moved
    (`_program_key_carried`); a run with no key keeps why it has none (`UNKEYED`), at its commit
    alone."""
    env = list(env)
    commit = _commit_of(root, rev)
    slot = (_program_slot(root, commit, path, argv, cwd, env, env_reader)
            if _COMMIT_ID.fullmatch(commit) else None)
    commits: list[str] = []
    if slot is not None:
        commits = _program_key_commits(slot)
        for then in [commit, *(c for c in commits if c != commit)]:
            e = _kept_program_key(slot, then)
            if e is None or not (then == commit or (e["key"] is not None
                                                    and _program_key_carried(root, then, commit, e["reads"]))):
                continue
            COUNTS["program keys read"] += 1
            if e["key"] is None:
                UNKEYED[(path, tuple(argv), cwd)] = e["why"]
                return None
            if then != commit:
                _keep_program_key(slot, commits, commit, e)
            return e["key"]
    rec = program_record(root, commit, path, argv, cwd=cwd, env=env, env_reader=env_reader)
    got = None if rec is None else _sha(_canon(rec))
    if slot is not None:
        why = UNKEYED.get((path, tuple(argv), cwd), "") if got is None else ""
        reads = [] if rec is None else sorted({p for p, _ in rec["scripts"]} | {p for p, _, _ in rec["files"]})
        _keep_program_key(slot, commits, commit, {"key": got, "why": why, "reads": reads})
    return got


def _keep_program_key(slot: str, commits: list[str], commit: str, entry: dict) -> None:
    """Keeps the record of `slot` at `commit` and names it first in the slot's index."""
    try:
        plan_store.write_text(_program_key_file(slot, commit),
                              json.dumps({k: entry[k] for k in ("key", "why", "reads")}, sort_keys=True))
        index = _program_key_index(slot)
        if index is not None:
            plan_store.write_text(index, json.dumps([commit, *(c for c in commits if c != commit)][:KEPT_PROGRAM_KEYS]))
    except OSError:
        COUNTS["unwritten"] += 1
    else:
        COUNTS["written"] += 1

# -- a job of a workflow ---------------------------------------------------------------------------

#: The prefix of a unit that is a job of a workflow and runs no lane: `job:<workflow file>:<job id>`.
#: Its record is read from the job's steps by the walk a lane's is read by (`_job_analysis`).
JOB_UNIT = "job:"
WORKFLOW_DIR = ".github/workflows"
#: A workflow expression, which the runner puts into a step's text before the step's shell reads it.
_EXPRESSION = re.compile(r"\$\{\{\s*(.*?)\s*\}\}", re.S)
#: What a step's text holds where an expression stood whose value this reader cannot tell: a
#: variable no text binds, which a path or a cargo call that spells it leaves unread.
_UNREAD_EXPRESSION = "${WZ_WORKFLOW_EXPRESSION}"
#: The most texts the values of a static matrix make of one step; past it, its expressions are
#: read as unread ones.
_MATRIX_TEXTS = 64
#: The shells whose text this reader reads as a shell's.
_STEP_SHELLS = ("bash", "sh")


def job_unit(workflow: str, job: str) -> str:
    """The unit of job `job` of `.github/workflows/<workflow>`."""
    return f"{JOB_UNIT}{workflow}:{job}"


def _job_of(lane_id: str) -> tuple[str, str]:
    workflow, sep, job = lane_id[len(JOB_UNIT):].partition(":")
    if not sep or not workflow or not job:
        raise DigestError(f"{lane_id} names no job: a job unit is {JOB_UNIT}<workflow file>:<job id>")
    return workflow, job


def _literal_env(*maps: object) -> dict[str, str]:
    """The variables of `env` maps, later ones over earlier, each that holds a value no expression
    writes."""
    out: dict[str, str] = {}
    for m in maps:
        for k, v in (m.items() if isinstance(m, dict) else ()):
            if isinstance(v, (str, int, float, bool)) and "${{" not in str(v):
                out[str(k)] = str(v)
            else:
                out.pop(str(k), None)
    return out


def _matrix_values(job: dict) -> dict[str, list[str]] | None:
    """The values each key of a job's static matrix takes, from its lists and its `include` rows ("" too
    for a key some row leaves out); None for a matrix an expression writes."""
    strategy = job.get("strategy")
    matrix = strategy.get("matrix") if isinstance(strategy, dict) else None
    if matrix is None:
        return {}
    if not isinstance(matrix, dict):
        return None
    base = {k: v for k, v in matrix.items() if k not in ("include", "exclude")}
    out: dict[str, list[str]] = {}
    for key, values in base.items():
        if not isinstance(values, list) or any(isinstance(v, (dict, list)) or "${{" in str(v) for v in values):
            return None
        out[key] = [str(v) for v in values]
    include = matrix.get("include") or []
    if not isinstance(include, list):
        return None
    for row in include:
        if not isinstance(row, dict) or any(isinstance(v, (dict, list)) or "${{" in str(v) for v in row.values()):
            return None
        for k, v in row.items():
            got = out.setdefault(str(k), [])
            if str(v) not in got:
                got.append(str(v))
    for k in out:
        if k not in base and any(k not in row for row in include) and "" not in out[k]:
            out[k].append("")
    return out


def _put_expressions(text: str, env: dict[str, str], matrix: dict[str, list[str]] | None,
                     known: dict[str, str]) -> list[str]:
    """The texts a step's `text` is once the runner puts its expressions in: `env.X` of a literal value,
    each name `known` gives a value, and `matrix.X` once for each value of the static matrix (up to
    `_MATRIX_TEXTS` texts); any other expression is `_UNREAD_EXPRESSION`."""
    values = matrix or {}
    keys = sorted({m.group(1)[len("matrix."):] for m in _EXPRESSION.finditer(text)
                   if m.group(1).startswith("matrix.") and m.group(1)[len("matrix."):] in values})
    combos: list[dict[str, str]] = [{}]
    for k in keys:
        combos = [{**c, k: v} for c in combos for v in values[k]]
        if len(combos) > _MATRIX_TEXTS:
            combos = [{}]
            break

    def value(expr: str, combo: dict[str, str]) -> str:
        if expr in known:
            return known[expr]
        if expr.startswith("env.") and expr[len("env."):] in env:
            return env[expr[len("env."):]]
        if expr.startswith("matrix.") and expr[len("matrix."):] in combo:
            return combo[expr[len("matrix."):]]
        return _UNREAD_EXPRESSION

    return list(dict.fromkeys(_EXPRESSION.sub(lambda m: value(m.group(1), combo), text) for combo in combos))


def _may_run_windows(job: dict, matrix: dict[str, list[str]] | None) -> bool:
    """Whether a runner the job asks for may be a Windows one: a label that names it, or one an
    expression writes that no static matrix value tells."""
    labels = job.get("runs-on")
    for word in (labels if isinstance(labels, list) else [labels]):
        for text in _put_expressions(str(word), {}, matrix, {}):
            if "windows" in text.lower() or _UNREAD_EXPRESSION in text:
                return True
    return False


@functools.lru_cache(maxsize=16)
def _yaml_read(text: str) -> object:
    """A workflow's or an action's document, held for the jobs of it asked after one another, which only read it."""
    import yaml

    return yaml.safe_load(text) or {}


class _JobReach(NamedTuple):
    """What the steps of a job reach (`_job_reach`), before what its builds read is listed."""
    r: _Reach
    opaque: tuple[str, ...]
    entry: JobDecl | None
    definition: dict


def _job_opaque(ctx: Ctx, lane_id: str, declared: bool = True) -> list[str]:
    """What of job `lane_id` this reader cannot read (`_job_analysis`'s `opaque`), the files it reads not listed."""
    return sorted(set(_job_reach(ctx, lane_id, declared).opaque))


def _job_reach(ctx: Ctx, lane_id: str, declared: bool = True) -> _JobReach:
    """What job `lane_id` (`JOB_UNIT`) runs and reads at this tree, and its definition: each step's
    text read as a lane's texts are (`_walk`), with the expressions the runner puts in
    (`_put_expressions`); each local action's directory and, for a composite one, its steps; the
    files and directories a literal variable of the job names. A step this reader cannot read (a
    shell other than bash, a step that may run in pwsh, a working directory an expression writes)
    makes the unit opaque, as a lane that runs what it cannot read is; a cargo call it cannot read
    is read as the packages the job's entry of `JOB_DECL` declares, as a lane's declaration stands
    for one (`declared` False reads the job without it)."""
    import yaml

    workflow, job_id = _job_of(lane_id)
    tree = ctx.tree
    path = f"{WORKFLOW_DIR}/{workflow}"
    text = tree.text(path)
    if text is None:
        raise NoJob(f"{path} is not in the tree of {tree.commit[:12]}")
    try:
        doc = _yaml_read(text)
    except yaml.YAMLError as err:
        raise DigestError(f"{path} at {tree.commit[:12]} does not parse: {err}") from err
    job = (doc.get("jobs") or {}).get(job_id) if isinstance(doc, dict) else None
    if not isinstance(job, dict):
        raise NoJob(f"{path} at {tree.commit[:12]} has no job {job_id}")
    definition = json.loads(json.dumps({"env": doc.get("env"), "defaults": doc.get("defaults"), "job": job},
                                       sort_keys=True, default=str))
    matrix = _matrix_values(job)
    windows = _may_run_windows(job, matrix)
    shell_default = (((job.get("defaults") or {}).get("run") or {}).get("shell")
                     or ((doc.get("defaults") or {}).get("run") or {}).get("shell"))
    r = _Reach()
    opaque: list[str] = []
    queue: list[_Reading] = []
    gitlinks = tree.gitlinks()

    def named(value: str, where: str) -> None:
        # A literal value that is a path of the tree is a file or a directory the job reads.
        p = posixpath.normpath(value.strip()) if value.strip() else ""
        if not p or p == "." or p.startswith(("/", "..")):
            return
        if p in tree.entries and p not in gitlinks:
            r.files.add(p)
        elif p in ctx.dirs:
            r.named_dirs.add(p)
        else:
            return
        r.named_by.setdefault(p, set()).add((where, ""))

    def steps(items: object, where: str, env: dict[str, str], shell_of: str | None, known: dict[str, str],
              seen: frozenset[str]) -> None:
        for i, step in enumerate(items if isinstance(items, list) else []):
            if not isinstance(step, dict):
                continue
            name = f"{where} step {i + 1}"
            step_env = {**env, **_literal_env(step.get("env"))}
            for v in _literal_env(step.get("env")).values():
                named(v, name)
            if "run" in step:
                shell = step.get("shell") or shell_of
                if shell is None:
                    if windows:
                        opaque.append(f"{name} names no shell, and on a Windows runner it runs in pwsh, "
                                      f"which this reader does not read")
                        continue
                    shell = "bash"
                if str(shell).split()[0] not in _STEP_SHELLS:
                    opaque.append(f"{name} runs in {shell}, which this reader does not read")
                    continue
                base = str(step.get("working-directory") or ".")
                if "${{" in base:
                    opaque.append(f"{name} runs in a directory an expression writes ({base})")
                    continue
                base = posixpath.normpath(base)
                for once in _put_expressions(str(step["run"]), step_env, matrix, known):
                    queue.append((once, base, "shell", name, None, None, "", "", _Way(name)))
            elif isinstance(step.get("uses"), str) and step["uses"].startswith("./"):
                action = posixpath.normpath(step["uses"][2:])
                found = next((f"{action}/{n}" for n in ("action.yml", "action.yaml") if f"{action}/{n}" in tree.entries),
                             None)
                if found is None:
                    opaque.append(f"{name} uses {step['uses']}, which holds no action.yml")
                    continue
                r.named_dirs.add(action)
                r.named_by.setdefault(action, set()).add((name, ""))
                if action in seen:
                    continue
                try:
                    spec = _yaml_read(tree.text(found) or "")
                except yaml.YAMLError as err:
                    opaque.append(f"{found} does not parse: {err}")
                    continue
                runs = spec.get("runs") if isinstance(spec, dict) else None
                if isinstance(runs, dict) and runs.get("using") == "composite":
                    given = step.get("with") if isinstance(step.get("with"), dict) else {}
                    inputs = spec.get("inputs") if isinstance(spec.get("inputs"), dict) else {}
                    values = {f"inputs.{k}": str(given[k] if k in given else
                                                 (d.get("default", "") if isinstance(d, dict) else ""))
                              for k, d in inputs.items()}
                    values = {k: v for k, v in values.items() if "${{" not in v}
                    for v in values.values():
                        named(v, name)
                    steps(runs.get("steps"), found, step_env, None, {**values, "github.action_path": action},
                          seen | {action})

    env = _literal_env(doc.get("env"), job.get("env"))
    for v in env.values():
        named(v, f"{path} job {job_id}")
    steps(job.get("steps"), f"{path} job {job_id}", env, shell_default, {}, frozenset())
    if job.get("uses"):
        opaque.append(f"it calls the workflow {job['uses']}, which this reader does not follow")
    _walk(ctx, queue, r)
    _narrow_scripts(tree, r)
    _key_libraries(tree, r)
    if r.runs_runci:
        opaque.append("it runs a lane of run-ci.sh, which a lane step of its own would run")
    entry = job_decls(tree.text(JOB_DECL))[0].get(f"{workflow}:{job_id}") if declared else None
    for spec in entry.packages if entry else ():
        got = lane_graph.resolve(ctx.spaces, spec)
        if not got:
            opaque.append(f"declared package {spec} of {JOB_DECL} resolves to no package")
        for root, key in got:
            r.build(root, key, lane_graph.EVERY_FEATURE)
    if r.unresolved and entry is None:
        opaque.extend(_unread(ctx, r))
    return _JobReach(r, tuple(opaque), entry, definition)


def _job_analysis(ctx: Ctx, lane_id: str, declared: bool = True) -> tuple[Analysis, dict]:
    """What job `lane_id` runs and reads at this tree, and its definition: what its steps reach (`_job_reach`),
    and the files of the packages they build."""
    r, opaque, entry, definition = _job_reach(ctx, lane_id, declared)
    tree = ctx.tree
    gitlinks = tree.gitlinks()
    files, links = set(r.files), dict(r.links)
    for d in r.named_dirs:
        for p in tree.under(d):
            if p in gitlinks:
                links[p] = gitlinks[p]
            else:
                files.add(p)
    present: set[str] = set()
    if r.reads_graph:
        graph_paths, graph_links = lane_graph.manifest_inputs(tree)
        present = {p for p in graph_paths - files if not lane_graph.graph_file(p)}
        files |= graph_paths - present
        links.update(graph_links)
    if r.formats:
        format_paths, format_links = lane_graph.format_inputs(tree)
        files |= format_paths
        links.update(format_links)
    made = _built(ctx, r.builds, r.asks, files)
    links.update(made.links)
    files |= made.kept | made.named
    links.update(made.named_links)
    views = dict(made.views)
    views.update({p: PRESENT for p in present - files})
    files |= present
    if r.builds and TOOLCHAIN in tree.entries:
        files.add(TOOLCHAIN)
    why: dict[str, list] = {f"named:{p}": sorted([w, q] for w, q in readings) for p, readings in r.named_by.items()}
    why.update({f"build:{root}": sorted(keys) for root, keys in r.builds.items()})
    if r.forms:
        why["forms"] = sorted(([root, sub, list(keys), None if feats is None else sorted(feats), default, dev]
                               for root, sub, keys, feats, default, dev in r.forms),
                              key=lambda f: json.dumps(f, sort_keys=True))
    if r.unnamed:
        why["unnamed"] = sorted([root, sub, key] for root, sub, key in r.unnamed)
    if _by_tools_alone(tree, r):
        why[BY_TOOLS] = []
    views.update(_table_view(tree, why, r.scripts, files, TOOL_TABLE in made.paths or TOOL_TABLE in made.named))
    return Analysis({"unit": "job", "declared": list(entry.packages) if entry else []}, dict(r.scripts), files, links, sorted(made.lock), sorted(set(opaque)), views,
                    frozenset(r.scripts) | frozenset(made.paths), why, dict(r.via)), definition


def named_reads(root: Path, rev: str, unit: str) -> dict[str, dict]:
    """What texts name of the tree for a unit at `rev`. `directories`: those it reads whole, widest
    first ("" is the tree): of each, how many of the tree's files it holds and the texts that name
    it, each with the text whose reading led there. A unit that names the tree is moved by every
    change of it, though nothing of it is unread; what to narrow is what names it. A directory under
    another listed is left out. `files`: the files named one by one, by the text that names them.
    `others`: the inputs no text names, by what made them inputs (`_origin`)."""
    ctx = context(root, rev)
    a = _job_analysis(ctx, unit)[0] if unit.startswith(JOB_UNIT) else analyse(ctx, *_split_id(unit))
    named = {k[len("named:"):]: v for k, v in a.why.items() if k.startswith("named:")}
    dirs = [d for d in named if d == "" or d in ctx.dirs]
    held = {d: len(list(ctx.tree.under(d))) for d in dirs}
    files: dict[str, set[str]] = {}
    for path, readings in named.items():
        if path not in held:
            for text, _parent in readings:
                files.setdefault(text, set()).add(path)
    return {"directories": {d: {"files": held[d], "named by": sorted(named[d])}
                            for d in sorted(dirs, key=lambda d: (-held[d], d))
                            if not any(o != "" and d.startswith(o + "/") for o in dirs)},
            "files": {text: sorted(paths) for text, paths in sorted(files.items())},
            "others": {why: {"files": len(paths), "first": paths[:5]} for why, paths in _grouped_origins(
                ctx, a, sorted(p for p in a.files if f"named:{p}" not in a.why)).items()}}


#: What a job builds that its steps do not say where this reader cannot read them, one entry a job.
JOB_DECL = "scripts/lib/job_reads.toml"
JOB_DECL_SCHEMA = "wz-job-reads/1"


class JobDecl(NamedTuple):
    """An entry of `JOB_DECL`: `id` the job (`<workflow file>:<job id>`), `packages` what it builds where
    its steps' cargo calls do not say (specs as `lanes.toml`'s, `lane_graph.resolve`), `reason` why the
    reader cannot read them."""
    id: str
    packages: tuple[str, ...]
    reason: str


def job_decls(text: str | None) -> tuple[dict[str, JobDecl], list[str]]:
    """The entries of `JOB_DECL` and what of the file does not read as one."""
    if not text:
        return {}, []
    try:
        doc = lane_decl.read_decl_toml(text)
    except ValueError as err:
        return {}, [f"{JOB_DECL}: not a declaration this reader knows: {err}"]
    found: list[str] = []
    if doc.get("schema") != JOB_DECL_SCHEMA:
        found.append(f"{JOB_DECL}: schema is {doc.get('schema')!r}, want {JOB_DECL_SCHEMA!r}")
    out: dict[str, JobDecl] = {}
    for n, entry in enumerate(doc.get("job") or [], 1):
        job = entry.get("id") if isinstance(entry, dict) else None
        packages = entry.get("packages") if isinstance(entry, dict) else None
        reason = entry.get("reason") if isinstance(entry, dict) else None
        if (not isinstance(job, str) or ":" not in job or not isinstance(packages, list) or not packages
                or not all(isinstance(p, str) for p in packages) or not isinstance(reason, str) or not reason.strip()
                or set(entry) - {"id", "packages", "reason"}):
            found.append(f"{JOB_DECL}: entry {n} is not an `id` (<workflow file>:<job id>), a list of "
                         f"`packages` and a `reason`")
            continue
        if job in out:
            found.append(f"{JOB_DECL}: {job} has two entries")
            continue
        out[job] = JobDecl(job, tuple(packages), reason)
    return out, found


def job_findings(root: Path, rev: str, units: Iterable[str]) -> list[str]:
    """What keeps a job of `units` from being judged by what it reads: a job this reader cannot read
    whole, a declaration that does not read, an entry of `JOB_DECL` naming no job of `units` or one
    the reader reads whole without it (an entry only shrinks)."""
    ctx = context(root, rev)
    decls, found = job_decls(ctx.tree.text(JOB_DECL))
    units = sorted(set(units))
    for unit in units:
        opaque = _job_opaque(ctx, unit)
        if opaque:
            found.append(f"JOBREADS {unit}: {'; '.join(opaque)}: a red of it is one no change of the "
                         f"tree clears; make each step one this reader reads (what a cargo call it cannot "
                         f"read builds may be declared in {JOB_DECL})")
    for job, entry in sorted(decls.items()):
        unit = job_unit(*job.split(":", 1))
        if unit not in units:
            found.append(f"JOBREADS {JOB_DECL}: the entry {job} names no job a row of the ledger holds; take it out")
        elif not _job_opaque(ctx, unit, declared=False):
            found.append(f"JOBREADS {JOB_DECL}: the reader reads job {job} whole without its entry; take it out")
    return found


def _row_findings(ctx: Ctx, job: str) -> dict[str, str]:
    """What is wrong with the entry of `JOB_DECL` `job` has at a tree, or with its having none, by kind."""
    decl = job_decls(ctx.tree.text(JOB_DECL))[0].get(job)
    unit = job_unit(*job.split(":", 1))
    found: dict[str, str] = {}
    try:
        opaque = _job_opaque(ctx, unit)
        if opaque:
            found["opaque"] = (f"job {job} cannot be read {'with' if decl else 'without'} "
                               f"{'the' if decl else 'an'} entry: {'; '.join(opaque)}")
        if decl and not _job_opaque(ctx, unit, declared=False):
            found["needless"] = f"the reader reads job {job} whole without its entry; take it out"
    except NoJob as err:
        if decl:
            found["no job"] = f"the entry {job} names no job: {err}; take it out"
    return found


def changed_row_findings(root: Path, base: str, head: str) -> tuple[list[str], int]:
    """What a change of `JOB_DECL` from `base` to `head` breaks, and how many jobs it was asked of: those
    whose entry it adds, takes out or gives other packages, and no other. A job whose entry stands
    while a script it runs changed is not asked here: `job_findings` asks every job of the ledger,
    in Layer C0, after the landing. What `base` already holds of a job is not the change's."""
    old, new = context(root, base), context(root, head)
    (was, broken), (now, breaks) = (job_decls(ctx.tree.text(JOB_DECL)) for ctx in (old, new))
    found = [line for line in breaks if line not in broken]
    asked = sorted(job for job in was.keys() | now.keys()
                   if (was[job].packages if job in was else None) != (now[job].packages if job in now else None))
    for job in asked:
        got = _row_findings(new, job)
        # The base costs as much to read again, so it is read only where there is something to excuse.
        held = _row_findings(old, job) if got else {}
        found += [f"JOBREADS {JOB_DECL}: {said}" for kind, said in got.items() if kind not in held]
    return found, len(asked)


def _job_record(ctx: Ctx, lane_id: str) -> dict:
    a, definition = _job_analysis(ctx, lane_id)
    _, env = _tree_env(ctx.tree)
    return _Record({
        "schema": SCHEMA,
        "lane": lane_id,
        "opaque": a.opaque,
        "spec": {"job": lane_id, "definition": definition, "declared": a.runci["declared"],
                 "scripts": sorted([p, oid] for p, oid in a.scripts.items())},
        "env": env,
        "inputs": _whole_tree(ctx.tree) if a.opaque else _listing(ctx.tree, a),
    })


def program_record(root: Path, rev: str, path: str, argv: list[str], *, cwd: str = "",
                   env: Iterable[str] = (), env_reader: EnvReader | None = None) -> dict | None:
    """A program's run: the digest of what the python program `path` of `rev`'s tree reads when
    it is run as `argv` in `cwd` with `env` (KEY=VALUE words) added to this process's
    environment. It reads what a lane that ran it would read for it (`_walk` from the program in
    the modes `argv` passes): its code and the code it imports, the files and directories it
    names, the workspaces' manifests and lock files where it asks cargo about the graph and which
    of the paths that decide the targets cargo discovers are there (`lane_graph.graph_file`); with the
    machine (`machine_reader` at the tree's toolchain) and the variables `_PROGRAM_ENVIRON`
    matches. None for a path that is not a python program of the tree, and for a program that
    builds, runs a lane or does what this reader cannot read. A file outside the tree it reads
    is not in the digest, as it is in no lane's.

    `path` the wrapper (`WZ_VERIFY`) is a run of the gate the word after it in `argv` names: it
    reads the wrapper and the code it sources, the sources of what the wrapper builds (the binary
    the gate runs in), and what the gate's port declares a run in the mode `argv` gives reads
    (`gate_reads`). A gate whose port declares nothing has no key."""
    ctx = context(root, rev)
    tree = ctx.tree
    refused = (path, tuple(argv), cwd)
    if path not in tree.entries:
        UNKEYED[refused] = "it is not in the tree"
        return None
    data = tree.read(path) or b""
    text = data.decode("utf-8", "replace")
    r = _Reach()
    r.scripts[path] = tree.entries[path].oid
    if path == WZ_VERIFY:
        at = next((k for k, w in enumerate(argv) if w == path or w.endswith("/" + path)), len(argv))
        gate = argv[at + 1] if at + 1 < len(argv) else ""
        if not gate:
            UNKEYED[refused] = f"it names no gate of {GATE_PORTS}"
            return None
        _reach_gate(tree, gate, r, (path, ""), _selftest_alone(list(argv[at + 2:])))
        if r.gates[gate] is not None:
            UNKEYED[refused] = r.gates[gate]
            return None
        # The programs the wrapper runs before the gate find or make the binary, and print none of the
        # verdict: of the environment the run reads what the gate's port declares, no more.
        environ = list(r.environ)
        _walk(ctx, [(text, posixpath.dirname(path), "shell", path, None, None, "", "", _Way(path))], r)
        r.environ = environ
        # What the wrapper builds is the binary the gate runs in: its sources are read by the run.
        for space, keys in sorted(r.builds.items()):
            built, space_links, _ = lane_graph.inputs(tree, ctx.spaces[space], keys, r.asks.get(space))
            r.files |= built
            r.links.update(space_links)
        r.builds = {}
    elif not (path.endswith(".py") or data.startswith(b"#!/usr/bin/env python")):
        UNKEYED[refused] = "it is no python program"
        return None
    else:
        mode = call_modes(" ".join(argv), path, py_options(text))
        r.modes_read[(path, False)] = mode
        _walk(ctx, [(text, posixpath.dirname(path), "python", path, mode, None, "", "", _Way(path))], r)
        _narrow_scripts(tree, r)
    _key_libraries(tree, r)
    if r.unresolved or r.builds or r.runs_runci or r.environ:
        built = sorted({k for keys in r.builds.values() for k in keys})
        UNKEYED[refused] = "; ".join(
            ([_unread(ctx, r)[0] + (f" (and {len(r.unresolved) - 1} more)" if len(r.unresolved) > 1 else "")]
             if r.unresolved else [])
            + ([f"it builds {', '.join(built[:3])}" + (f" and {len(built) - 3} more" if len(built) > 3 else "")]
               if built else [])
            + (["it runs a lane of the dispatch script"] if r.runs_runci else [])
            + ([r.environ[0] + (f" (and {len(r.environ) - 1} more)" if len(r.environ) > 1 else "")]
               if r.environ else []))
        return None
    files, links = set(r.files), dict(r.links)
    gitlinks = tree.gitlinks()
    for d in r.named_dirs:
        for p in tree.under(d):
            if p in gitlinks:
                links[p] = gitlinks[p]
            else:
                files.add(p)
    present: set[str] = set()
    if r.reads_graph:
        graph_paths, graph_links = lane_graph.manifest_inputs(tree)
        # A path that decides which targets cargo discovers is read for being there, not for what
        # it holds: a line of a crate's `src/lib.rs` leaves the graph as it was.
        present = {p for p in graph_paths - files if not lane_graph.graph_file(p)}
        files |= graph_paths - present
        links.update(graph_links)
    if r.formats:
        format_paths, format_links = lane_graph.format_inputs(tree)
        files |= format_paths
        links.update(format_links)
    channel, _ = _tree_env(tree)
    return {
        "schema": SCHEMA,
        "program": path,
        "cwd": cwd,
        "argv": list(argv),
        "env": sorted(env),
        "environ": {k: v for k, v in sorted(os.environ.items()) if _PROGRAM_ENVIRON.match(k)},
        "machine": (env_reader or machine_reader)(channel),
        "scripts": sorted([p, oid] for p, oid in r.scripts.items()),
        "files": sorted([p, tree.entries[p].mode, tree.entries[p].oid] for p in files if p in tree.entries),
        "present": sorted(present),
        "gitlinks": sorted([p, c] for p, c in links.items()),
    }


#: The inputs of each build `build_record` made, by commit and call: the shapes of a plan share
#: their calls and differ in their commands, so a call's closure is listed once.
_BUILD_INPUTS: dict[tuple[str, Call], tuple[list[str], dict]] = {}


def build_record(root: Path, rev: str, call: Call, *, argv: list[str], runner: str,
                 channel: str | None = None, env_reader: EnvReader | None = None) -> dict:
    """K(b, t): what the verdict of one cargo build of `rev`'s tree reads, as a record that
    `digest_of` hashes ("The key of one build"). `call` says what it builds (its packages,
    manifest, directory and features), `argv` is the command as it runs, `runner` the program of
    the tree that runs it, and `channel` the toolchain the command names, when not the pin's."""
    ctx = context(root, rev)
    tree = ctx.tree
    key = (tree.commit, call)
    if key not in _BUILD_INPUTS:
        _BUILD_INPUTS[key] = _build_inputs(ctx, call)
    opaque, inputs = _BUILD_INPUTS[key]
    pinned, tree_env = _tree_env(tree)
    machine = dict((env_reader or machine_reader)(channel or pinned))
    machine.pop("machine", None)
    held = tree.entries.get(runner)
    return {
        "schema": BUILD_SCHEMA,
        "opaque": opaque,
        "spec": {"argv": list(argv), "runner": [runner, held.oid if held else None]},
        "env": {"toolchain": tree_env["toolchain"], "channel": channel, "machine": machine},
        "inputs": inputs,
    }


def _build_inputs(ctx: Ctx, call: Call) -> tuple[list[str], dict]:
    """(why the build is keyed by the whole tree, or nothing; the listing of what it reads): the
    closure of what it builds with the features it asks, a dependency's sources without their
    test-only items, and what that closure names outside its packages, read whole."""
    tree = ctx.tree
    pairs, in_links, why = _resolve_call(ctx, call)
    if why:
        return [why], _whole_tree(tree)
    gitlinks = tree.gitlinks()
    links = {g: gitlinks[g] for g in in_links}
    builds: dict[str, set[str]] = {}
    asks: dict[str, dict[str, lane_graph.Ask]] = {}
    for space, pkg in pairs:
        builds.setdefault(space, set()).add(pkg)
        held = asks.setdefault(space, {})
        held[pkg] = lane_graph.merge_asks(held[pkg], call.ask()) if pkg in held else call.ask()
    built: set[str] = set()
    lock: set[str] = set()
    for space, keys in sorted(builds.items()):
        paths, space_links, entries = lane_graph.inputs(tree, ctx.spaces[space], keys, asks[space])
        built |= paths
        links.update(space_links)
        lock.update(f"{space}: {e}" for e in entries)
    dropped, views = lane_graph.test_free(tree, ctx.spaces, builds, built, asks)
    files = built - dropped
    named, named_links = lane_graph.named_reach(tree, ctx.spaces, files, views)
    links.update(named_links)
    listed = Analysis({}, {}, files | named, links, sorted(lock), [], views)
    return [], _listing(tree, listed)


#: Where a source has the compiler open a file: an `include!` of any kind, and the path a `mod` is given.
_OPENS = re.compile(r"\binclude(?:_str|_bytes)?\s*!\s*[(\[{]|#\s*\[\s*path\s*=\s*")
#: A string literal, or a bracket.
_OPENED = re.compile(r'r(#*)"(.*?)"\1|"((?:[^"\\]|\\.)*)"|([(\[{])|([)\]}])', re.S)
#: What the source of each blob has the compiler open, by its id: a turn asks for the forms of a package one after another.
_INCLUDED: dict[str, tuple[str, ...]] = {}
#: What a compile opens of the files outside its packages, by the `_LegReach` it is of.
_OPENED_OUTSIDE = git_tree.Bounded(4 << 20, lambda key, found: git_tree.held_bytes((key, found)))


def _included(text: str) -> tuple[str, ...]:
    """The string literals of a Rust source inside each `include!`, `include_str!`, `include_bytes!` and
    `#[path = ..]`: what it has the compiler open. One in a comment counts too."""
    out: list[str] = []
    for m in _OPENS.finditer(text):
        depth = 1
        for word in _OPENED.finditer(text, m.end()):
            depth += bool(word.group(4)) - bool(word.group(5))
            if not depth:
                break
            if word.group(4) is None and word.group(5) is None:
                out.append(word.group(3) if word.group(3) is not None else word.group(2))
    return tuple(dict.fromkeys(out))


def _run_by_build(tree: GitTree, ws: lane_graph.Workspace, compiled: Iterable[str]) -> tuple[set[str], set[str]]:
    """(the local packages of `compiled` whose code a compile runs, those with a build script): a package a build
    script or a procedural macro is built of, whatever kind of edge leads on from it, and the macro's own."""
    held = {k for k in compiled if not ws.packages[k].source and ws.packages[k].dirs}
    top = tree.text(f"{ws.root}/Cargo.toml" if ws.root else "Cargo.toml") or ""
    scripted = {k for k in held if lane_graph.runs_build_script(tree, ws.packages[k])}
    roots: set[str] = set()
    for k in held:
        text = tree.text(posixpath.join(ws.packages[k].dirs[0], "Cargo.toml"))
        model = lane_graph.feature_model(text, top) if text is not None else None
        if model is None or re.search(r"^\s*proc[-_]macro\s*=\s*true", text or "", re.M):
            roots.add(k)
            continue
        builds = {d.package for d in model.deps if d.kind == "build"}
        roots |= {t for t in ws.edges[k] if ws.packages[t].name in builds}
    run: set[str] = set()
    while roots:
        k = roots.pop()
        run.add(k)
        # A package's own dev-dependencies are its tests' (`lane_graph.closure` follows a root's).
        roots |= (ws.edges[k] - ws.dev_only[k]) - run
    return run & held, scripted


def unopened(root: Path, rev: str, call: Call) -> frozenset[str]:
    """Of the files `build_record` lists for `call`, a compile of one package that runs no test of it, those the
    compile opens none of: a module the features leave off (`lane_graph.gated_off` with its targets' roots), and a file outside the packages it
    builds that a source names and no `include!` does, so that it is read by a program that is not run. What a build script
    or a procedural macro names is read, since those run.

    It is a selection, as `gated_off` says, and no proof: a verdict may be kept by it only where the run is given
    the rest alone, so that a file left out by mistake is an error of the build that names it, or a read the run is held
    to (`shape_runner.unkeyed`). None is left out of a call that is not of one package."""
    ctx = context(root, rev)
    pairs, _, why = _resolve_call(ctx, call)
    if why or len(pairs) != 1:
        return frozenset()
    tree = ctx.tree
    (space, key), = pairs
    ws = ctx.spaces[space]
    reach, left_out = _leg_reach(ctx, space, key, call.ask(), opened=True)
    sets = lane_graph.feature_sets(tree, ws, {key: call.ask()})

    def made() -> frozenset[str]:
        run, scripted = _run_by_build(tree, ws, sets)
        within = tuple(f"{d}/" for k in run for d in ws.packages[k].dirs)
        scripts = tuple(posixpath.join(d, "build") for k in scripted for d in ws.packages[k].dirs)
        starts: set[str] = set()
        places: set[str] = set()
        level = {d: 0 for held in ctx.spaces.values() for p in held.packages.values() for d in p.dirs}
        for path in reach.files - reach.outside:
            if posixpath.basename(path) == "Cargo.toml":
                starts.add(path)
            elif path.endswith(".rs"):
                if path.startswith(within) or path.startswith(scripts):
                    starts.add(path)
                oid = tree.entries[path].oid
                if oid not in _INCLUDED:
                    _INCLUDED[oid] = _included(tree.text(path) or "")
                owner = lane_graph._owner(path, level)
                for said in _INCLUDED[oid]:
                    lane_graph._string_places(path, posixpath.dirname(path) if owner is None else owner, said, places)
        held = {p for place in places for p in ([place] if place in tree.entries else tree.under(place))} & reach.outside
        # A script that is included is a text to the compile, and what it imports is read by its own runs.
        found, _ = lane_graph.named_reach(tree, ctx.spaces, starts | {p for p in held if p.endswith(".rs")}, reach.views)
        return frozenset((held | found) & reach.outside)

    opened = _OPENED_OUTSIDE.take(_sha("\0".join((tree.commit, space, key, repr(call.ask()._replace(features=None)), *sorted(sets)))), made)
    return frozenset(left_out) | (reach.outside - opened)


def build_digest(root: Path, rev: str, call: Call, *, argv: list[str], runner: str,
                 channel: str | None = None, env_reader: EnvReader | None = None) -> str:
    return digest_of(build_record(root, rev, call, argv=argv, runner=runner, channel=channel,
                                  env_reader=env_reader))


def _output_file(key: str) -> Path | None:
    if PROGRAMS_STORE is None or not re.fullmatch(r"[0-9a-f]{64}", key):
        return None
    return PROGRAMS_STORE / _reader_version()[:16] / f"{key}.json"


def stored_output(key: str) -> str | int | None:
    """What the run `key` (`program_digest`) printed, or the status it exited with when that was
    not 0; None when the store holds none, or its file does not read as one."""
    path = _output_file(key)
    if path is None:
        return None
    try:
        doc = json.loads(plan_store.read_text(path))
    except FileNotFoundError:
        return None
    except (OSError, ValueError):
        COUNTS["unreadable"] += 1
        return None
    got = doc.get("out") if isinstance(doc, dict) else None
    if isinstance(got, bool) or not isinstance(got, (str, int)):
        COUNTS["unreadable"] += 1
        return None
    return got


def store_output(key: str, argv: list[str], got: str | int) -> None:
    path = _output_file(key)
    if path is None:
        return
    try:
        plan_store.write_text(path, json.dumps({"argv": argv, "out": got}))
    except OSError:
        # The store saves work; a run that cannot write it runs the program again next time.
        COUNTS["unwritten"] += 1
    else:
        COUNTS["written"] += 1


@contextlib.contextmanager
def _chdir(path: Path) -> Iterator[None]:
    before = os.getcwd()
    os.chdir(path)
    try:
        yield
    finally:
        os.chdir(before)


def _runci_lines(before: dict, after: dict) -> list[str]:
    """What `explain` says of the dispatch script: why it is an input whole, and which of the
    definitions the lane runs differ."""
    out: list[str] = []
    if after["unit"] == "file":
        out.append(f"  {RUNCI} is an input whole: {'; '.join(after.get('why', []))}")
    old = {name: sha for name, sha in before.get("defs", [])}
    new = {name: sha for name, sha in after.get("defs", [])}
    for word, names in (("changed", sorted(n for n in new if n in old and old[n] != new[n])),
                        ("added", sorted(n for n in new if n not in old)),
                        ("removed", sorted(n for n in old if n not in new))):
        if names:
            out.append(f"  {RUNCI} definitions {word}: {', '.join(names)}")
    if "top" in before and "top" in after and before["top"] != after["top"]:
        out.append(f"  {RUNCI} code outside its functions changed (every lane runs it)")
    return out


#: Where `explain`'s sentences are kept between runs, one file per pair of trees as a plan names
#: them and the machine (`_Digests`): a sentence is a function of the two records and those names.
#: None keeps none. In the clone's plan store (`plan_store.py`).
EXPLAIN_STORE: Path | None = plan_store.store("lane-digest/explanations")

#: The sentences of each pair of trees as named, by (checkout, names, commits, reader), with what
#: names their records (`_explained_file`) and the lanes whose sentence this process made.
_EXPLAINED: dict[tuple, tuple[list | None, dict[str, str], set[str]]] = {}


class Form(NamedTuple):
    """One cargo call of a lane, as one resolution of features (`lane_forms`)."""
    root: str
    sub: str
    keys: tuple[str, ...]
    ask: lane_graph.Ask


def text_forms(ctx: Ctx, text: str) -> list[Form]:
    """Each cargo call of a shell text outside the dispatch script (a hosted job's step) that this
    reader reads whole, as `lane_forms` gives a lane's: its words name its packages and features."""
    out: list[Form] = []
    for call in cargo_calls(text):
        if call.sub in CARGO_READS or call.sub in CARGO_FORMATS or not call.features_known:
            continue
        got, _links, why = _resolve_call(ctx, call)
        if why or not got:
            continue
        held: dict[str, list[str]] = {}
        for root, key in got:
            held.setdefault(root, []).append(key)
        out += [Form(root, call.sub, tuple(sorted(keys)), call.ask()) for root, keys in sorted(held.items())]
    return out


def lane_unnamed(ctx: Ctx, lane: str) -> list[tuple[str, str, str]]:
    """(workspace, subcommand, package) of each cargo call of the lane whose features this reader
    cannot read (`Call.features_known`), and so builds no form `lane_forms` names."""
    return [tuple(x) for x in analyse(ctx, lane).why.get("unnamed", [])]


def text_unnamed(ctx: Ctx, text: str) -> list[tuple[str, str, str]]:
    """(workspace, subcommand, package) of each cargo call of a shell text whose features this
    reader cannot read, which `text_forms` leaves out."""
    out: list[tuple[str, str, str]] = []
    for call in cargo_calls(text):
        if call.sub in CARGO_READS or call.sub in CARGO_FORMATS or call.features_known:
            continue
        got, _links, why = _resolve_call(ctx, call)
        out += [(root, call.sub, key) for root, key in got] if not why else []
    return out


def lane_forms(ctx: Ctx, lane: str) -> list[Form]:
    """Each cargo call lane `lane` makes that this reader reads, the workspace and packages it
    names and what it asks of them: a build compiles each package with the features one call's
    resolution gives it, so the calls are kept apart where the lane's `asks` merge them. A call
    this reader cannot read is in none (the analysis's `opaque` and its unresolved calls)."""
    out: list[Form] = []
    for root, sub, keys, feats, default, dev in analyse(ctx, lane).why.get("forms", []):
        out.append(Form(root, sub, tuple(keys), lane_graph.Ask(None if feats is None else frozenset(feats),
                                                                bool(default), None, bool(dev))))
    return out


def explain(root: Path, base: str, head: str, lane_id: str, *, env_reader: EnvReader | None = None) -> str:
    """Why the unit is selected or not, read back where a plan of the same two trees said it
    (`EXPLAIN_STORE`, kept by `keep_stores`)."""
    reader = env_reader or machine_reader
    commits = (_commit_of(root, base), _commit_of(root, head))
    key = (str(Path(root).resolve()), base, head, *commits, reader)
    if key not in _EXPLAINED:
        digests = _digests(root, reader)
        marks = [digests._mark(c) for c in commits]
        _EXPLAINED[key] = ([base, head, *commits, *marks] if None not in marks else None, {}, set())
    named, table, new = _EXPLAINED[key]
    if lane_id not in table:
        path = _explained_file(named, lane_id)
        if path is not None:
            try:
                doc = json.loads(plan_store.read_text(path))
                if isinstance(doc, dict) and doc.get("lane") == lane_id and isinstance(doc.get("said"), str):
                    table[lane_id] = doc["said"]
                else:
                    COUNTS["unreadable"] += 1
            except FileNotFoundError:
                pass
            except (OSError, ValueError):
                COUNTS["unreadable"] += 1
        if lane_id not in table:
            table[lane_id] = _explain(root, base, head, lane_id, env_reader=env_reader)
            if path is not None:
                new.add(lane_id)
            return table[lane_id]
    COUNTS["explanations read"] += 1
    return table[lane_id]


def _explained_file(named: list | None, lane_id: str) -> Path | None:
    """The record of what `explain` says of one lane between two trees as named (`named`: the
    names, the commits and what the machine reports at each; None where it cannot be keyed)."""
    if EXPLAIN_STORE is None or named is None:
        return None
    name = _sha(_canon([*named, lane_id]))
    return EXPLAIN_STORE / _reader_version()[:16] / name[:2] / f"{name}.json"


def _chain(a: Analysis, text: str) -> str:
    """`text` and the texts that reached it, each the first to run, import or declare the one
    before it (`Analysis.via`), up to what started the walk."""
    seen = [text]
    while seen[-1] in a.via and len(seen) < 12:
        nxt = a.via[seen[-1]]
        if nxt in seen:
            break
        seen.append(nxt)
    return seen[0] + "".join(f" <- {t}" for t in seen[1:])


def _origin(a: Analysis, path: str, graph: Callable[[], set[str]]) -> str:
    """Why `path` is an input of analysis `a` (`Analysis.why`): the text that names it, the
    directory it is under and the text that names that, the glob of the entry it matches, the
    cargo graph a text asks about, or the build of a package; `graph` gives the paths the graph
    is read from."""
    if path == RUNCI and a.runci.get("unit") == "file":
        return f"the dispatch script is an input whole ({'; '.join(a.runci.get('why', []))})"

    def texts(readings: list) -> str:
        # A reading of a module names what its importer's names reach: the importer is the one
        # that queued it, and the chain above is how the lane first reached that importer.
        if not readings:
            return "this reader"
        text, parent = readings[0]
        shown = f"{text} <- {_chain(a, parent)}" if parent else _chain(a, text)
        return shown + (f" and {len(readings) - 1} other reading(s)" if len(readings) > 1 else "")

    named = a.why.get(f"named:{path}")
    if named is not None:
        return f"named by {texts(named)}"
    under = [k[len("named:"):] for k in a.why if k.startswith("named:")
             and (k == "named:" or path.startswith(k[len("named:"):] + "/"))]
    if under:
        holder = max(under, key=len)
        return f"under {holder + '/' if holder else 'the whole tree'}, named by {texts(a.why['named:' + holder])}"
    globs = [k[len("glob:"):] for k in a.why if k.startswith("glob:")
             and glob_regex(k[len("glob:"):]).fullmatch(path)]
    if globs:
        return f"matched by {', '.join(globs)}, which the lane's entry declares"
    if "graph" in a.why and path in graph():
        how = "there or not" if a.views.get(path) == PRESENT else "read"
        return f"{how} for the cargo graph, which {texts(a.why['graph'])} asks about"
    if "format" in a.why and (lane_graph.format_file(path) or path in a.links):
        return f"read by cargo fmt, which {texts(a.why['format'])} runs in a workspace this reader cannot tell"
    built = sorted(k[len("build:"):] for k in a.why if k.startswith("build:"))
    # A path under no workspace it builds is a path dependency or a submodule one of them reaches.
    roots = [r for r in built if r == "" or path.startswith(r + "/")] or built
    if roots:
        keys = [key for root in roots for key in a.why["build:" + root]]
        listed = " (its scan, test code left out)" if path in a.views else ""
        return (f"a source{listed} of the build in {', '.join(r or '.' for r in roots)} of "
                f"{', '.join(keys[:6])}" + (f" and {len(keys) - 6} more" if len(keys) > 6 else ""))
    return "no reading of this analysis names it"


def _grouped_origins(ctx: Ctx, a: Analysis, paths: Iterable[str]) -> dict[str, list[str]]:
    """`paths` by what made each an input of `a` (`_origin`), in their order."""
    held: list[set[str]] = []

    def graph() -> set[str]:
        if not held:
            held.append(lane_graph.manifest_inputs(ctx.tree)[0])
        return held[0]

    grouped: dict[str, list[str]] = {}
    for path in paths:
        grouped.setdefault(_origin(a, path, graph), []).append(path)
    return grouped


def _origin_lines(root: Path, rev: str, lane_id: str, decls_from: str | None, paths: list[str]) -> list[str]:
    """For `explain`: what made each of `paths` an input of the unit at `rev`, the paths of one
    reason on one line; none where the unit is opaque there."""
    ctx = context(root, rev, decls_from=decls_from)
    lane, part = _split_id(lane_id)
    try:
        a = analyse(ctx, lane, part)
    except (DigestError, lane_graph.GraphError):
        return []
    if a.opaque:
        return []
    return [f"    {why}: {', '.join(items[:5])}" + (f" and {len(items) - 5} more" if len(items) > 5 else "")
            for why, items in _grouped_origins(ctx, a, paths).items()]


def _explain(root: Path, base: str, head: str, lane_id: str, *, env_reader: EnvReader | None) -> str:
    after = record(root, head, lane_id, env_reader=env_reader)
    d_after = _digest_of(after)
    try:
        before = record(root, base, lane_id, env_reader=env_reader, decls_from=head)
    except DigestError as err:
        return f"{lane_id}: selected -- it has no digest at {base} ({err}); D at {head} is {d_after}"
    d_before = _digest_of(before)
    lent = _split_id(lane_id)[0] in context(root, base, decls_from=head).borrowed
    note = [f"  {base} has no entry for the lane in {lane_decl.DECL_PATH}: read with {head}'s"] if lent else []
    if d_before == d_after:
        return "\n".join([f"{lane_id}: not selected -- D is {d_after} at both {base} and {head}", *note])
    lines = [f"{lane_id}: selected -- D moves from {d_before} at {base} to {d_after} at {head}", *note]
    # An opaque side's inputs are the whole tree, so the lists below compare a tree with a lane's
    # inputs; each side says so, or a lane that stopped being opaque reads as one that lost most
    # of the tree.
    if before["opaque"]:
        lines.append(f"  opaque at {base} (its inputs there are the whole tree): {'; '.join(before['opaque'])}")
    if after["opaque"]:
        lines.append(f"  opaque (its inputs are the whole tree): {'; '.join(after['opaque'])}")
    for part in ("spec", "env"):
        changed = sorted(k for k in set(before[part]) | set(after[part]) if before[part].get(k) != after[part].get(k))
        if changed:
            lines.append(f"  {part} differs in: {', '.join(changed)}")
    lines.extend(_runci_lines(before["spec"]["runci"], after["spec"]["runci"]))
    for kind in ("files", "gitlinks", "lock"):
        if kind == "lock":
            old = {json.dumps(x) for x in before["inputs"][kind]}
            new = {json.dumps(x) for x in after["inputs"][kind]}
            added, removed, changed_paths = sorted(new - old), sorted(old - new), []
        else:
            # An entry is a list led by its path; compared as it stands, since a whole tree's
            # entries are too many to encode for a plan that explains every lane it runs.
            old_paths = {x[0]: x for x in before["inputs"][kind]}
            new_paths = {x[0]: x for x in after["inputs"][kind]}
            added = sorted(p for p in new_paths if p not in old_paths)
            removed = sorted(p for p in old_paths if p not in new_paths)
            changed_paths = sorted(p for p in new_paths if p in old_paths and old_paths[p] != new_paths[p])
        for word, items in (("changed", changed_paths), ("added", added), ("removed", removed)):
            if items:
                shown = ", ".join(items[:40]) + (f" and {len(items) - 40} more" if len(items) > 40 else "")
                lines.append(f"  {kind} {word} ({len(items)}): {shown}")
                # What made each an input, read where it is one: a removed path at the base.
                if kind != "lock":
                    lines.extend(_origin_lines(root, base, lane_id, head, items[:40]) if word == "removed"
                                 else _origin_lines(root, head, lane_id, None, items[:40]))
    return "\n".join(lines)


def select(root: Path, base: str, head: str, *, env_reader: EnvReader | None = None,
           tables: dict | None = None) -> list[str]:
    # Each tree is read by its commit id, which git is asked for once.
    base, head = _commit_of(root, base), _commit_of(root, head)
    return _moved(root, base, head, lanes(root, head, tables=tables), env_reader)


def _moved(root: Path, base: str, head: str, units: list[dict], env_reader: EnvReader | None) -> list[str]:
    """The ids of `units` (head's) whose digest at head differs from theirs at base, or that base
    does not have. A unit `told` tells is not recorded. Both records are read on one machine,
    so without `env_reader` they read it as `_one_machine`: what a machine reports differs
    between the two only where the toolchain channel does, and the channel is read from the
    toolchain file, whose blob the env holds too."""
    reader = env_reader or _one_machine
    digests = _digests(root, reader)
    try:
        base_ctx: Ctx | None = context(root, base, decls_from=head)
    except DigestError:
        base_ctx = None  # a base with no context has no analysis: each record says why (`digest`)
    if base_ctx is not None:
        analyse_all(base_ctx, [_split_id(u["id"]) for u in units])
    out: list[str] = []
    for u in units:
        said = told(root, base, head, u["id"])
        if said is not None:
            if said:
                out.append(u["id"])
            continue
        try:
            before = digests.of(base, u["id"], head)
        except DigestError:
            out.append(u["id"])
            continue
        if before != digests.of(head, u["id"], None):
            out.append(u["id"])
    digests.keep()
    return out


#: Where digests are kept between runs, one file per (commit, commit whose entries it borrows,
#: machine): a unit's digest there is a function of those two trees, what the machine reports for
#: the tree's toolchain channel and the reader's code (`_reader_version`). None keeps none. In
#: the clone's plan store (`plan_store.py`).
DIGEST_STORE: Path | None = plan_store.store("lane-digest/digests")


class _Digests:
    """The digests of one checkout read with one machine, read from `DIGEST_STORE` and kept back
    to it where the machine is this one (`machine_reader`) or `_one_machine`: each is keyed by
    what the machine reports for the tree's channel, asked once in a process, so a toolchain or
    a machine that changes between runs is another key. With any other reader each is made."""

    def __init__(self, root: Path, reader: EnvReader) -> None:
        self.root = root
        self.reader = reader
        self.tables: dict[tuple[str, str], dict[str, str]] = {}
        self.new: set[tuple[tuple[str, str], str]] = set()
        self.marks: dict[str, str | None] = {}

    def _mark(self, rev: str) -> str | None:
        """What the machine reports for the channel `rev`'s tree pins, as a file name takes it."""
        if self.reader is not machine_reader and self.reader is not _one_machine:
            return None
        if rev not in self.marks:
            try:
                channel, _ = _tree_env(_tree(self.root, rev))
            except GitError:
                self.marks[rev] = None
            else:
                self.marks[rev] = _sha(_canon(self.reader(channel)))[:16]
        return self.marks[rev]

    def _file(self, key: tuple[str, str], lane_id: str) -> Path | None:
        """The record of one lane's digest at (commit, declarations' commit): one a lane, so two
        runs that made other lanes of one commit write other records, never one table each."""
        if DIGEST_STORE is None or not all(_COMMIT_ID.fullmatch(c) for c in key if c):
            return None
        mark = self._mark(key[0])
        if mark is None:
            return None
        name = _sha(_canon([key[0], key[1], mark, lane_id]))
        return DIGEST_STORE / _reader_version()[:16] / name[:2] / f"{name}.json"

    def of(self, rev: str, lane_id: str, decls_from: str | None) -> str:
        rev = _commit_of(self.root, rev)
        decls_from = None if decls_from is None else _commit_of(self.root, decls_from)
        key = (rev, decls_from or "")
        table = self.tables.setdefault(key, {})
        if lane_id not in table:
            path = self._file(key, lane_id)
            if path is not None:
                try:
                    doc = json.loads(plan_store.read_text(path))
                    if isinstance(doc, dict) and doc.get("lane") == lane_id and isinstance(doc.get("digest"), str):
                        table[lane_id] = doc["digest"]
                    else:
                        COUNTS["unreadable"] += 1
                except FileNotFoundError:
                    pass
                except (OSError, ValueError):
                    COUNTS["unreadable"] += 1
            if lane_id in table:
                COUNTS["digests read"] += 1
                return table[lane_id]
            table[lane_id] = _digest_of(record(self.root, rev, lane_id, env_reader=self.reader,
                                               decls_from=decls_from))
            COUNTS["digests made"] += 1
            self.new.add((key, lane_id))
        else:
            COUNTS["digests read"] += 1
        return table[lane_id]

    def keep(self) -> None:
        new, self.new = self.new, set()
        for key, lane_id in sorted(new):
            path = self._file(key, lane_id)
            if path is None:
                continue
            try:
                plan_store.write_text(path, json.dumps({"lane": lane_id, "digest": self.tables[key][lane_id]},
                                                       sort_keys=True))
            except OSError:
                COUNTS["unwritten"] += 1
            else:
                COUNTS["written"] += 1


def _one_machine(channel: str | None) -> dict[str, str]:
    """A machine that reports the same for every channel (see `_moved`)."""
    return {"rustc": "one", "cargo": "one", "cc": "one", "python": "one", "machine": "one"}


#: What a record reads of the tree beyond its analysis and the context (`_env`).
_ENV_PATHS = frozenset({TOOLCHAIN, BX_TOML, UPSTREAM, ORACLE_PIN})


def _version_files(root: Path, base: str, head: str) -> frozenset[str]:
    """The files the tool tables of either commit read their versions from, which a record's env
    reads as well (`_lane_tools`)."""
    out: set[str] = set()
    for rev in (base, head):
        tables = _tool_tables(_tree(root, rev)) or {}
        out.update(t.version_file for t in tables.values() if t.version_file)
    return frozenset(out)


def told(root: Path, base: str, head: str, lane_id: str) -> bool | None:
    """Whether the unit's digest differs between the commits, told without making either record:
    where one analysis stands at both (`_carried`), or the two say the same, it is not opaque and nothing the context or
    the record's env reads differs, the spec and the env are the same at both, and the records
    differ exactly where a file the analysis lists with its blob does (one listed with its view,
    `views`, has the analysis's view at both) or is there at one of the two alone. Where either analysis is opaque and anything differs, the unit
    is moved: an opaque record lists every blob and gitlink of its tree, and the other record is
    either opaque too, so one of those differs, or not, so its `opaque` does. None when it cannot
    be told so, and the records decide."""
    d = delta(root, base, head)
    if d is None:
        return None
    lane, part = _split_id(lane_id)
    try:
        before = analyse(context(root, base, decls_from=head), lane, part)
        after = analyse(context(root, head), lane, part)
    except DigestError:
        return None
    if (before.opaque or after.opaque) and d.paths:
        COUNTS["told moved"] += 1
        return True
    if (d.context or after.opaque or not _alike(before, after)
            or not d.paths.isdisjoint(_ENV_PATHS | _version_files(root, base, head))):
        return None
    moved = any(p in d.shifted or p not in after.views for p in d.paths & after.files)
    COUNTS["told moved" if moved else "told unmoved"] += 1
    return moved


def plan_for_paths(root: Path, rev: str, paths: list[str], source: str | None = None, *,
                   env_reader: EnvReader | None = None, tables: dict | None = None) -> tuple[list[str], int]:
    """Sel between the tree of `rev` and that tree with `paths` changed and nothing else: each
    path holding its content at `source`, or no file where `source` has none; without `source`,
    its content with a line added (a path `rev` does not have is added holding one). The changed
    tree is written as git objects in a directory of this run (`scratch_objects`), removed with the
    plan, so neither the checkout, a branch nor the repository's objects move.
    (the unit ids it selects, the number of units of the changed tree)."""
    base = git(root, "rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}").decode().strip()
    with scratch_objects(root):
        return _plan_changed(root, base, _paths_changed(root, base, paths, source), env_reader=env_reader,
                             tables=tables)


def _plan_changed(root: Path, base: str, changed: str, *, env_reader: EnvReader | None = None,
                  tables: dict | None = None) -> tuple[list[str], int]:
    """`plan_for_paths` of the commit `changed` it made from `base`."""
    units = lanes(root, changed, tables=tables)
    return _moved(root, base, changed, units, env_reader), len(units)


def _paths_changed(root: Path, base: str, paths: list[str], source: str | None = None) -> str:
    """The commit of `base`'s tree with `paths` changed as `plan_for_paths` changes them, which
    no ref names."""
    tree = GitTree(root, base)
    origin = GitTree(root, source) if source is not None else None

    def change(run: Callable[..., str]) -> None:
        for path in paths:
            now = tree.entries.get(path)
            if origin is not None:
                then = origin.entries.get(path)
                if then is None:
                    run("update-index", "--force-remove", "--", path)
                    continue
                if then.kind == "commit":
                    run("update-index", "--add", "--cacheinfo", f"160000,{then.oid},{path}")
                    continue
                content, mode = origin.read(path) or b"", then.mode
            else:
                if now is not None and now.kind == "commit":
                    raise DigestError(f"{path} is a submodule: give --from to say what its pin moves to")
                content, mode = (tree.read(path) or b"") + b"\n", (now.mode if now is not None else "100644")
            oid = run("hash-object", "-w", "--stdin", data=content)
            run("update-index", "--add", "--cacheinfo", f"{mode},{oid},{path}")

    return _changed_commit(root, base, change)


def plan_for_diff(root: Path, rev: str, start: str, end: str, *, env_reader: EnvReader | None = None,
                  tables: dict | None = None) -> tuple[list[str], int]:
    """Sel between the tree of `rev` and that tree with the change from `start` to `end` applied
    to it, as `git apply` applies it: what that change would move landed on `rev`. DigestError
    when the change is empty or does not apply there. (the unit ids it selects, the number of
    units of the changed tree)."""
    with scratch_objects(root):
        base, changed = diff_commit(root, rev, start, end)
        units = lanes(root, changed, tables=tables)
        return _moved(root, base, changed, units, env_reader), len(units)


class Narrowing(NamedTuple):
    """Which tests of a unit a change between two trees moves (`narrow`)."""

    #: (package, test target, module path prefix) of each module whose tests the change moves,
    #: sorted; None when the unit runs whole, empty when the change does not move the unit
    tests: tuple[tuple[str, str, str], ...] | None
    #: why the unit runs whole, or which files narrow it
    why: str


def narrow(root: Path, base: str, head: str, lane_id: str, *, env_reader: EnvReader | None = None) -> Narrowing:
    """The tests of unit `lane_id` that the change from `base` to `head` moves, by the module
    that defines them: those of the modules of the files that differ, where every file that differs
    is a private module file of a test target (docs/design/test-fixtures.md, "the tests of a
    module") and nothing else of the unit's record does. A unit base does not have, or any other
    change, runs whole. Read with head's declaration of the unit, as `select` reads it."""
    base, head = _commit_of(root, base), _commit_of(root, head)
    try:
        before = record(root, base, lane_id, env_reader=env_reader, decls_from=head)
    except DigestError as err:
        return Narrowing(None, f"no record of it at {base[:12]}: {err}")
    after = record(root, head, lane_id, env_reader=env_reader)
    if before == after:
        return Narrowing((), "the change does not move it")
    if before["opaque"] or after["opaque"]:
        return Narrowing(None, "its inputs are the whole tree")
    for part in ("spec", "env"):
        if before[part] != after[part]:
            return Narrowing(None, f"its {part} moves")
    for kind in ("gitlinks", "lock"):
        if before["inputs"][kind] != after["inputs"][kind]:
            return Narrowing(None, f"its {kind} move")
    old = {row[0]: row for row in before["inputs"]["files"]}
    new = {row[0]: row for row in after["inputs"]["files"]}
    if set(old) != set(new):
        return Narrowing(None, "it gains or loses an input file")
    changed = sorted(p for p in new if old[p] != new[p])
    lane, part = _split_id(lane_id)
    ctx = context(root, head)
    base_ctx = context(root, base, decls_from=head)
    a = analyse(ctx, lane, part)
    found: set[tuple[str, str, str]] = set()
    for path in changed:
        got = _module_tests(ctx, base_ctx, a, path)
        if isinstance(got, str):
            return Narrowing(None, f"{path} {got}")
        found.update(got)
    # A module's prefix holds its descendants' tests.
    kept = tuple(sorted(f for f in found if not any(
        o != f and o[:2] == f[:2] and f[2].startswith(o[2]) for o in found)))
    return Narrowing(kept, f"only private test module file(s) move: {', '.join(changed)}")


def _module_tests(ctx: Ctx, base_ctx: Ctx, a: Analysis, path: str) -> list[tuple[str, str, str]] | str:
    """(package, test target, module path prefix) of each test target that loads the changed file
    `path` of analysis `a` (at ctx's tree) and whose tests one of its `cargo test` calls runs; a
    reason when a change of it may move more than those modules' tests."""
    if not path.endswith(".rs"):
        return "is no Rust source"
    tree = ctx.tree
    owner = _local_package(ctx, path)
    if owner is None:
        return "is in no local package"
    ws_root, key, d = owner
    if not path.startswith(posixpath.join(d, "tests") + "/"):
        return "is no file of a package's tests directory"
    for side, c in (("head", ctx), ("base", base_ctx)):
        if not lane_graph.scan_of(c.tree, path).private:
            return f"declares an item that may reach past its module at {side}"
    for k in a.why:
        if k.startswith("named:") and lane_graph._held(path, {k[len("named:"):]}):
            return f"is named by a text the unit runs ({k[len('named:'):]})"
        if k.startswith("glob:") and path in tree.glob(k[len("glob:"):]):
            return f"is declared by the unit's entry ({k[len('glob:'):]})"
    for other in sorted(a.files):
        if other == path or not other.endswith(".rs") or other not in tree.entries:
            continue
        held = _local_package(ctx, other)
        places = lane_graph._places(tree, other, None if held is None else held[2], False)
        if lane_graph._held(path, places):
            return f"is named by {other}"
    kinds, roots = lane_graph.package_targets_of(tree, d)
    if path in roots:
        return "is a target's root"
    ran = {(r_, k_): t for r_, k_, t in a.why.get("tests", [])}
    if (ws_root, key) not in ran:
        return "is in a package no cargo test of the unit runs the tests of"
    targets = ran[(ws_root, key)]
    left = (set() if targets is None
            else lane_graph.untargeted(tree, d, tree.under(d), frozenset(targets)))
    name = ctx.spaces[ws_root].packages[key].name
    out: list[tuple[str, str, str]] = []
    for target, places in sorted(kinds["tests"].items()):
        modules = {lane_graph.module_of(c.tree, places[0], path) for c in (ctx, base_ctx)} - {None}
        for module in modules:
            if isinstance(module, str):
                return f"may be loaded by test target {target} otherwise: {module}"
            if places[0] in left:
                return f"is loaded by test target {target}, which no cargo test of the unit runs"
            out.append((name, target, "::".join(module) + "::"))
    if not out:
        return "is loaded by no test target of its package"
    return out


def _local_package(ctx: Ctx, path: str) -> tuple[str, str, str] | None:
    """(workspace root, key, directory) of the deepest local package directory that holds
    `path`."""
    best: tuple[str, str, str] | None = None
    for ws_root, ws in ctx.spaces.items():
        for key, package in ws.packages.items():
            if package.source:
                continue
            for d in package.dirs:
                if path.startswith(d + "/") and (best is None or len(d) > len(best[2])):
                    best = (ws_root, key, d)
    return best


def _scratch_scoped(fn: Callable[..., int]) -> Callable[..., int]:
    """`fn(root, ...)` run inside a `scratch_objects` scope of `root`: the commits a guard makes to
    plan its change, and reads while it explains, live as long as the guard."""
    @functools.wraps(fn)
    def scoped(root: Path, *args: object, **kwargs: object) -> int:
        with scratch_objects(root):
            return fn(root, *args, **kwargs)
    return scoped


def diff_commit(root: Path, rev: str, start: str, end: str) -> tuple[str, str]:
    """(the commit `rev` names, a commit no ref names of its tree with the change from `start` to
    `end` applied); DigestError when the change is empty or does not apply there. Inside a
    `scratch_objects` scope of `root`, which the commit lives as long as."""
    base = _commit_of(root, rev)
    patch = git(root, "diff", "--binary", "--no-ext-diff", "--no-textconv", "--src-prefix=a/", "--dst-prefix=b/",
                start, end)
    if not patch:
        raise DigestError(f"no change from {start} to {end}")

    def change(run: Callable[..., str]) -> None:
        try:
            run("apply", "--cached", "--whitespace=nowarn", "-", data=patch)
        except GitError as err:
            raise DigestError(f"the change from {start} to {end} does not apply to {rev}: {err}") from err

    return base, _changed_commit(root, base, change)


def _changed_commit(root: Path, base: str, change: Callable[[Callable[..., str]], None]) -> str:
    """A commit, which no ref names, of the tree of `base` as `change` edits it: `change` is
    handed a git runner over an index of its own, so neither the checkout's index nor a branch
    moves. Only inside a `scratch_objects` scope of `root`: its objects are the scope's, and a commit
    made only to be read never reaches the repository's object store."""
    if not in_scratch(root):
        raise RuntimeError(f"a commit made to be read is written in a scratch_objects scope of {root} alone")
    with tempfile.TemporaryDirectory(prefix="wz-plan-for-paths-") as tmp:
        # A fixed name and time: the same change on the same commit is the same commit, so an
        # analysis stored by one run is found by the next (`_carried`).
        env = dict(repo_env(root), GIT_INDEX_FILE=str(Path(tmp) / "index"),
                   GIT_AUTHOR_NAME="lane_digest", GIT_AUTHOR_EMAIL="lane_digest@invalid",
                   GIT_COMMITTER_NAME="lane_digest", GIT_COMMITTER_EMAIL="lane_digest@invalid",
                   GIT_AUTHOR_DATE="@0 +0000", GIT_COMMITTER_DATE="@0 +0000")

        def run(*args: str, data: bytes | None = None) -> str:
            done = subprocess.run(["git", "-C", str(root), *args], input=data, capture_output=True, env=env,
                                  check=False)
            if done.returncode != 0:
                raise GitError(f"git {' '.join(args)} in {root}: {done.stderr.decode(errors='replace').strip()}")
            return done.stdout.decode().strip()

        run("read-tree", base)
        change(run)
        return run("commit-tree", run("write-tree"), "-p", base, "-m", "lane_digest --plan-for-paths")


# -- the selftest ---------------------------------------------------------------------------------

_RUNCI_FIXTURE = """#!/usr/bin/env bash
# a dispatch table of four lanes over lane_graph's fixture workspace
overall=0
run_layer() {
    "$2" || return 1
    python3 scripts/lib/reader.py --read --lane "$1"
}
_fixture_helper() {
    echo helper
}
layer_c_app() {
    _fixture_helper
    (cd crates && cargo test -p app) || return 1
}
layer_g_gate() {
    python3 scripts/lib/gate.py || return 1
    cat <<'EOF'
}
{ a brace a heredoc holds
EOF
    echo "}" '{' "${FIXTURE_UNSET:-}}"
}
layer_o_opaque() {
    local pkg="$1"
    (cd crates && cargo test -p "$pkg") || return 1
}
layer_w_workspace() {
    (cd crates && cargo test --workspace) || return 1
}
layer_b_build() {
    python3 scripts/lib/build.py || return 1
}
layer_p_computed() {
    python3 scripts/lib/computed.py || return 1
}
layer_r_graph() {
    python3 scripts/lib/graph.py || return 1
}
layer_a_audit() {
    python3 scripts/lib/reader.py --audit || return 1
}
run_layer C layer_c_app || overall=1
run_layer G layer_g_gate || overall=1
run_layer O layer_o_opaque || overall=1
run_layer W layer_w_workspace || overall=1
run_layer B layer_b_build || overall=1
run_layer P layer_p_computed || overall=1
run_layer R layer_r_graph || overall=1
run_layer A layer_a_audit || overall=1
exit "$overall"
"""

_DECL_FIXTURE = """schema = "wz-lanes/7"

[[lane]]
id = "C"
fn = "layer_c_app"
class = "D"

[[lane]]
id = "G"
fn = "layer_g_gate"
class = "D"
decl = ["docs/notes/**"]

[[lane]]
id = "O"
fn = "layer_o_opaque"
class = "D"

[[lane]]
id = "W"
fn = "layer_w_workspace"
class = "E"
reason = "the fixture's machine"

[[lane]]
id = "B"
fn = "layer_b_build"
class = "D"

[[lane]]
id = "P"
fn = "layer_p_computed"
class = "D"

[[lane]]
id = "R"
fn = "layer_r_graph"
class = "D"

[[lane]]
id = "A"
fn = "layer_a_audit"
class = "D"
"""

_CI_FIXTURE = """on: push
jobs:
  all:
    runs-on: ubuntu-22.04
    steps:
      - run: bash scripts/run-ci.sh --layer C
      - run: bash scripts/run-ci.sh --layer G
      - run: bash scripts/run-ci.sh --layer O
      - run: bash scripts/run-ci.sh --layer W
      - run: bash scripts/run-ci.sh --layer B
      - run: bash scripts/run-ci.sh --layer P
      - run: bash scripts/run-ci.sh --layer R
      - run: bash scripts/run-ci.sh --layer A
"""

#: A script the dispatch runs for every lane in one mode (`--read`) and for lane A in another
#: (`--audit`), which alone reads the dispatch script.
_READER_FIXTURE = '''import argparse
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def audit() -> int:
    return len((ROOT / "scripts" / "run-ci.sh").read_text().splitlines())


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--read", action="store_true")
    ap.add_argument("--audit", action="store_true")
    ap.add_argument("--lane")
    args = ap.parse_args()
    if args.audit:
        return audit()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
'''

FIXTURE: dict[str, str] = {
    **lane_graph.FIXTURE,
    RUNCI: _RUNCI_FIXTURE,
    lane_decl.DECL_PATH: _DECL_FIXTURE,
    WORKFLOWS[0]: _CI_FIXTURE,
    "scripts/lib/gate.py": 'import helper\n\nTABLE = "deploy/table.json"\nprint(open(TABLE).read())\n',
    # A module imported for a name, with a build no importer reaches: its own computed cargo call
    # runs only when `build` is called.
    "scripts/lib/helper.py": 'import subprocess\nimport sys\n\nX = 1\n\n\ndef build() -> None:\n'
                             '    subprocess.run(["cargo", "build", "-p", sys.argv[1]], check=True)\n',
    "scripts/lib/build.py": 'import subprocess\n\nsubprocess.run(["cargo", "build", "-p", "core"], check=True)\n',
    "scripts/lib/computed.py": 'import subprocess\nimport sys\n\nsubprocess.run(["cargo", "build", "-p", sys.argv[1]], check=True)\n',
    "scripts/lib/graph.py": 'import subprocess\n\nsubprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"], check=True)\n',
    "scripts/lib/reader.py": _READER_FIXTURE,
    "crates/core/src/inner.rs": "pub fn i() {}\n",
    "deploy/table.json": "{}\n",
    "docs/notes/a.md": "a\n",
    "docs/other.md": "other\n",
}


def selftest() -> int:
    global STORE, PARTS_STORE, READER_STORE, CONTEXT_STORE, DIGEST_STORE, PROGRAMS_STORE, EXPLAIN_STORE
    global PROGRAM_KEYS_STORE, TEXTS_STORE, PRODUCT_STORE
    # The selftest's trees are its own; it keeps no analysis of them beyond the process but where
    # a case says so.
    git_tree.PROBES_STORE = None
    STORE = PARTS_STORE = READER_STORE = CONTEXT_STORE = DIGEST_STORE = PROGRAMS_STORE = EXPLAIN_STORE = None
    PROGRAM_KEYS_STORE = TEXTS_STORE = PRODUCT_STORE = None
    lane_graph.SPACES_STORE = lane_graph.SCAN_STORE = None
    lane_graph.SCAN_STORE = None
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"lane_digest selftest: {name} FAILED {detail}")
        cases += 1

    machine = {"rustc": "rustc 1.0.0 (fixture)", "cargo": "cargo 1.0.0", "cc": "cc", "python": "Python 3", "machine": "m1"}

    def reader(channel: str | None) -> dict[str, str]:
        return dict(machine)

    tables = {"commands": {}, "packages": {}, "parted": {}, "tools": {}, "modules": {}}
    with Fixture() as fx:
        revs = [fx.commit(FIXTURE, lane_graph.FIXTURE_LINKS)]
        root = fx.root

        def d(rev: str, lane: str) -> str:
            return digest(root, rev, lane, env_reader=reader)

        def step(files: dict[str, str | None], links: dict[str, str | None] | None = None) -> tuple[str, str]:
            before = revs[-1]
            revs.append(fx.commit(files, links))
            return before, revs[-1]

        def moved(pair: tuple[str, str], lane: str) -> bool:
            return d(pair[0], lane) != d(pair[1], lane)

        first = revs[0]
        got = lanes(root, first, tables=tables)
        expect("G(t) is the dispatch table's lanes, each unit named by its id",
               [(u["id"], u["class"], u["unit"]["name"]) for u in got]
               == [("C", "D", "C"), ("G", "D", "G"), ("O", "D", "O"), ("W", "E", "W"), ("B", "D", "B"),
                   ("P", "D", "P"), ("R", "D", "R"), ("A", "D", "A")], got)
        # Red if a python argv list, of constants or not, or one that reads the graph, is called
        # opaque, or a shell call whose package is computed is not, or if the computed build of a
        # module G's script imports and never calls makes G opaque (`_lib_reached`).
        expect("only the lane whose shell call's packages are computed is opaque",
               [u["id"] for u in got if u["opaque"]] == ["O"], got)
        # Red if a reason leaves out the file, the line or the way there: its reader then guesses.
        at = next(n for n, line in enumerate(_RUNCI_FIXTURE.splitlines(), 1) if 'cargo test -p "$pkg"' in line)
        why_o = record(root, first, "O", env_reader=reader)["opaque"]
        expect("what a lane's reader could not read is named with its file and line",
               len(why_o) == 1 and why_o[0].endswith(f", at {RUNCI}:{at}"), why_o)
        # Red if a lane not asked for is returned, or one asked for reads otherwise than whole.
        asked = lanes(root, first, tables=tables, only={"G", "W"})
        expect("lanes asked for by name are those lanes alone, as the whole plan reads them",
               asked == [u for u in got if u["id"] in ("G", "W")], asked)
        # Red if a unit is keyed by another digest than its own, or one not named is returned.
        keyed = keyed_lanes(root, first, ["W"], tables=tables, env_reader=reader)
        expect("units asked for with their digests are those units, each with the digest of its record",
               keyed == [{**u, "digest": d(first, u["id"])} for u in got if u["id"] == "W"]
               and [u["id"] for u in keyed_lanes(root, first, tables=tables, env_reader=reader)] == [u["id"] for u in got]
               and keyed_lanes(root, first, ["Nope"], tables=tables, env_reader=reader) == [], keyed)
        ctx0 = context(root, first)
        computed_p = analyse(ctx0, "P")
        # Red if an argv list whose package is computed builds less than every package of every
        # workspace and every submodule: a change of a package it may build would keep its verdict.
        expect("an argv list whose package is computed builds every package and submodule of the tree",
               {k[len("build:"):]: set(v) for k, v in computed_p.why.items() if k.startswith("build:")}
               == {space: set(ws.members) for space, ws in ctx0.spaces.items()}
               and set(ctx0.tree.gitlinks()) <= set(computed_p.links), computed_p.why)
        # The workspaces a script says its computed calls build in. Red if one it does not name is still built, or if the change
        # of a package of one it names keeps the lane.
        said = FIXTURE["scripts/lib/computed.py"] + "# lane-digest: builds in crates -- a word of the lane's is a package there\n"
        with Fixture() as fxw:
            in_crates = fxw.commit({**FIXTURE, "scripts/lib/computed.py": said}, lane_graph.FIXTURE_LINKS)
            space = context(fxw.root, in_crates).spaces["crates"]
            stated = analyse(context(fxw.root, in_crates), "P")
            expect("a script that says its workspaces builds every package of those alone",
                   {k[len("build:"):]: set(v) for k, v in stated.why.items() if k.startswith("build:")} == {"crates": set(space.members)}, stated.why)
            elsewhere = fxw.commit({"tool/src/main.rs": "fn main() { }\n"})
            there = fxw.commit({"crates/leaf/src/lib.rs": "pub fn g3() {}\n"})
            expect("a change of another workspace keeps the lane and one of its own moves it",
                   len({digest(fxw.root, rev, "P", env_reader=reader) for rev in (in_crates, elsewhere)}) == 1
                   and digest(fxw.root, there, "P", env_reader=reader) != digest(fxw.root, elsewhere, "P", env_reader=reader))
            broken_at = fxw.commit({"scripts/lib/computed.py": said.replace("in crates", "in nowhere")})
            try:
                analyse(context(fxw.root, broken_at), "P")
                refused = ""
            except DigestError as err:
                refused = str(err)
            expect("a workspace the tree does not hold is refused by name", "nowhere is no workspace of the tree" in refused, refused)
        roots = frozenset({"", "a", "b/c", "d/e-f"})
        line = "# lane-digest: builds in {} -- why\n"
        for what, text, want in (
                ("one workspace", line.format("."), (("",), 0)), ("two of them", line.format(". b/c"), (("", "b/c"), 0)),
                ("two comments", line.format("a") + line.format("b/c"), (("a", "b/c"), 0)), ("none", "x = 1\n", ((), 0)),
                ("no reason", "# lane-digest: builds in a\n", ((), 1)), ("a shell's form", "# lane-digest: builds core in pkg -- why\n", ((), 1)),
                ("a string of another workspace", line.format("a") + 'P = "b/c/Cargo.toml"\n', (("a",), 1)),
                ("a string of its own", line.format("b/c") + 'P = "b/c/Cargo.toml"\n', (("b/c",), 0)),
                ("a longer name", line.format("a") + 'P = "b/cd"\n', (("a",), 0)),
                ("the last part of another", line.format("a") + 'P = B / "e-f"\n', (("a",), 1)),
                ("one it only reads", line.format("a") + '# lane-digest: names b -- why\nP = "b/c/Cargo.toml"\n', (("a",), 0)),
                ("one it reads and one it does not say", line.format("a") + '# lane-digest: names b -- why\nP = ("b/c", "d/e-f")\n', (("a",), 1)),
                ("a directory it names nothing of", line.format("a") + "# lane-digest: names b -- why\n", (("a",), 1)),
                ("a directory with no reason", line.format("a") + '# lane-digest: names b\nP = "b/c"\n', (("a",), 2))):
            read = cargo_workspaces(text, roots)
            # Red if a declaration that does not hold is taken, or one that holds is not.
            expect(f"a script's declaration of {what} is read", (read[0], len(read[1])) == want, read)
        # A job of a workflow, read as a lane's texts are (`_job_analysis`).
        with Fixture() as fxj:
            job_yml = (
                "on: push\n"
                "jobs:\n"
                "  plain:\n"
                "    runs-on: ubuntu-latest\n"
                "    strategy:\n"
                "      matrix:\n"
                "        pkg: [leaf, support]\n"
                "    steps:\n"
                "      - uses: actions/checkout@v4\n"
                "      - run: bash scripts/job.sh\n"
                "      - shell: bash\n"
                "        run: cargo test -p ${{ matrix.pkg }} --lib\n"
                "      - uses: ./.github/actions/act\n"
                "  win:\n"
                "    runs-on: windows-latest\n"
                "    steps:\n"
                "      - run: bash scripts/job.sh\n"
                "  computed:\n"
                "    runs-on: ubuntu-latest\n"
                "    steps:\n"
                "      - run: for p in $(cat list); do cargo build -p \"$p\"; done\n"
            )
            job_files = {".github/workflows/w.yml": job_yml, "scripts/job.sh": "cat docs/notes/a.md\n",
                         ".github/actions/act/action.yml": "runs:\n  using: composite\n  steps:\n"
                                                          "    - shell: bash\n"
                                                          "      run: bash ${{ github.action_path }}/run.sh\n",
                         ".github/actions/act/run.sh": "cat docs/other.md\n"}
            jrev = fxj.commit({**FIXTURE, **job_files}, lane_graph.FIXTURE_LINKS)
            plain = record(fxj.root, jrev, job_unit("w.yml", "plain"))
            pfiles = {row[0] for row in plain["inputs"]["files"]}
            # Red if a step's script, a value the matrix puts in a cargo call, a composite action's own
            # script or a path a script names is not read, or a package no step builds is.
            expect("a job reads its steps' scripts, the packages its matrix names and its action's texts",
                   plain["opaque"] == [] and {"crates/leaf/src/lib.rs", "crates/support/src/lib.rs", "docs/notes/a.md",
                                              ".github/actions/act/run.sh", "docs/other.md"} <= pfiles
                   and "crates/app/src/main.rs" not in pfiles
                   and "scripts/job.sh" in {s for s, _ in plain["spec"]["scripts"]}, (plain["opaque"], sorted(pfiles)))
            jd = lambda rev, job: digest(fxj.root, rev, job_unit("w.yml", job), env_reader=reader)  # noqa: E731
            jnext = fxj.commit({"scripts/job.sh": "cat docs/notes/a.md\ntrue\n"})
            jaway = fxj.commit({"crates/app/src/main.rs": "fn main() { let _ = 1; }\n"})
            # Red if a job's key misses a script its step runs, or holds a package no step builds.
            expect("a job's key moves with a script its step runs and not with a package it never builds",
                   jd(jrev, "plain") != jd(jnext, "plain") and jd(jnext, "plain") == jd(jaway, "plain"),
                   [jd(r, "plain") for r in (jrev, jnext, jaway)])
            win = record(fxj.root, jaway, job_unit("w.yml", "win"))
            computed = record(fxj.root, jaway, job_unit("w.yml", "computed"))
            # Red if a step that runs in pwsh is read as bash, or a cargo call whose package a word
            # computes is read as building nothing.
            expect("a step with no shell on Windows and a computed package leave their jobs opaque",
                   any("pwsh" in why for why in win["opaque"])
                   and any("through a variable" in why for why in computed["opaque"]), (win["opaque"], computed["opaque"]))
            # Red if a call two scripts down is not named with its own line and each text on the way.
            far = fxj.commit({"scripts/job.sh": "bash scripts/far.sh\n",
                              "scripts/far.sh": '# cargo test -p "$1" is said here\ntrue\ncargo test \\\n    -p "$1"\n'})
            why_far = record(fxj.root, far, job_unit("w.yml", "plain"))["opaque"]
            expect("a call a script of a script makes is named with its line and the way there",
                   len(why_far) == 1 and ", at scripts/far.sh:3 <- scripts/job.sh" in why_far[0], why_far)
            # Red if the way named is the first to reach a module and not the reading that spawns: a job
            # that asks the module for a word, then for a build, is told of the importer of the build.
            two = fxj.commit({"scripts/job.sh": "python3 scripts/word.py\npython3 scripts/build.py\n",
                              "scripts/word.py": "import tool\n\nprint(tool.WORD)\n",
                              "scripts/build.py": "import tool\n\ntool.build()\n",
                              "scripts/tool.py": 'import subprocess\n\nWORD = "w"\n\n\ndef build():\n'
                                                 '    subprocess.run(["bash", "scripts/far.sh"], check=True)\n'})
            why_two = record(fxj.root, two, job_unit("w.yml", "plain"))["opaque"]
            expect("the way named is the reading's own, with the names each module is read for",
                   len(why_two) == 1
                   and "far.sh:3 <- scripts/tool.py for build <- scripts/build.py <- scripts/job.sh" in why_two[0], why_two)
            # Red if the importer named is the last of several to ask the module for anything.
            back = fxj.commit({"scripts/job.sh": "python3 scripts/build.py\npython3 scripts/word.py\n"})
            why_back = record(fxj.root, back, job_unit("w.yml", "plain"))["opaque"]
            expect("the way does not change with the order the importers are read in", why_back == why_two, why_back)
            fxj.commit({"scripts/job.sh": "cat docs/notes/a.md\n", "scripts/far.sh": None, "scripts/word.py": None,
                        "scripts/build.py": None, "scripts/tool.py": None})
            # Red if a directory read whole is not said with its reader, one under it is said again, or
            # a file named alone is not said under the text that names it.
            wide = fxj.commit({"scripts/job.sh": "bash scripts/far.sh\ncat docs/notes/* deploy/table.json\n",
                               "scripts/far.sh": "ls docs/\n"})
            named_w = named_reads(fxj.root, wide, job_unit("w.yml", "plain"))
            got_w = named_w["directories"]
            # Red if an input no text names by its path has no origin said, or one named is said again.
            expect("what else made an input of a file is said",
                   any("under .github/actions/act/" in why and said["files"] == 2 for why, said in named_w["others"].items())
                   and not any("deploy/table.json" in said["first"] for said in named_w["others"].values()), named_w["others"])
            expect("a file a unit's text names is said under that text",
                   "deploy/table.json" in named_w["files"].get("scripts/job.sh", []), named_w["files"])
            expect("a directory a unit reads whole is said with its files and the text that names it",
                   got_w["docs"] == {"files": sum(p.startswith("docs/") for p in FIXTURE),
                                     "named by": [["scripts/far.sh", "scripts/job.sh"]]}
                   and set(got_w) == {".github/actions/act", "docs"}, got_w)
            fxj.commit({"scripts/job.sh": "cat docs/notes/a.md\n", "scripts/far.sh": None})
            jobs_at = [job_unit("w.yml", j) for j in ("plain", "win", "computed")]
            found = job_findings(fxj.root, jaway, jobs_at)
            decl_text = ('schema = "wz-job-reads/1"\n\n[[job]]\nid = "w.yml:computed"\npackages = ["crates:core"]\n'
                         'reason = "the list is read at run time"\n')
            jdecl = fxj.commit({JOB_DECL: decl_text})
            computed_d = record(fxj.root, jdecl, job_unit("w.yml", "computed"))
            found_d = job_findings(fxj.root, jdecl, jobs_at)
            wider = fxj.commit({JOB_DECL: decl_text.replace('["crates:core"]', '["crates:core", "crates:leaf"]')})
            # Red if the packages a declaration stands for are not in the job's key.
            expect("a job's key moves with the packages its entry declares",
                   digest(fxj.root, jdecl, job_unit("w.yml", "computed"), env_reader=reader)
                   != digest(fxj.root, wider, job_unit("w.yml", "computed"), env_reader=reader))
            stale = fxj.commit({JOB_DECL: decl_text + '\n[[job]]\nid = "w.yml:plain"\npackages = ["crates:leaf"]\n'
                                                      'reason = "x"\n[[job]]\nid = "w.yml:gone"\n'
                                                      'packages = ["crates:leaf"]\nreason = "x"\n'})
            found_s = job_findings(fxj.root, stale, jobs_at)
            # Red if an opaque job is not a finding, a declaration does not stand for the call it cannot
            # read, or an entry no job needs, or one naming no job, is kept.
            expect("an opaque job is a finding until its entry declares what it builds, and an entry only shrinks",
                   sorted(f.split(":")[0] + ":" + f.split(":")[1] for f in found if f.startswith("JOBREADS job:"))
                   == ["JOBREADS job:w.yml", "JOBREADS job:w.yml"]
                   and computed_d["opaque"] == []
                   and "crates/core/src/lib.rs" in {row[0] for row in computed_d["inputs"]["files"]}
                   and [f for f in found_d if "computed" in f] == []
                   and any("w.yml:plain" in f and "without its entry" in f for f in found_s)
                   and any("w.yml:gone" in f and "names no job" in f for f in found_s), (found, found_d, found_s))

            def row_change(files: dict[str, str | None], since: str) -> tuple[list[str], int, str]:
                at = fxj.commit(files)
                return *changed_row_findings(fxj.root, since, at), at

            # Red if a landing may take out a row a job is unreadable without, or is told of no way there.
            got_r, asked_r, gone_row = row_change({JOB_DECL: decl_text.split("[[job]]")[0]}, jdecl)
            expect("a row taken out that its job still needs is the change's finding, with where",
                   asked_r == 1 and len(got_r) == 1 and "job w.yml:computed cannot be read without an entry" in got_r[0]
                   and "through a variable" in got_r[0], (got_r, asked_r))
            # Red if a red main holds is charged to a change of another row, or that change goes unjudged.
            got_r, asked_r, _ = row_change({JOB_DECL: decl_text.replace("computed", "plain")}, gone_row)
            expect("a row added that its job does not need is the change's, and an unreadable job of main is not",
                   asked_r == 1 and len(got_r) == 1 and "job w.yml:plain whole without its entry" in got_r[0],
                   (got_r, asked_r))
            got_r, asked_r, _ = row_change({JOB_DECL: decl_text.replace("computed", "win")}, gone_row)
            expect("a job main could not read either is no finding of the row that does not help it",
                   (got_r, asked_r) == ([], 1), (got_r, asked_r))
            got_r, asked_r, again_row = row_change({JOB_DECL: decl_text}, gone_row)
            expect("a row that makes its job readable passes", (got_r, asked_r) == ([], 1), (got_r, asked_r))
            got_r, asked_r, _ = row_change({JOB_DECL: decl_text.replace("run time", "a later time")}, again_row)
            expect("a row given another reason alone asks nothing", (got_r, asked_r) == ([], 0), (got_r, asked_r))
            got_r, asked_r, no_job = row_change({JOB_DECL: decl_text.replace("computed", "nowhere")}, again_row)
            expect("a row renamed asks both jobs, and one that names no job is a finding",
                   asked_r == 2 and len(got_r) == 2 and any("w.yml:nowhere names no job" in f for f in got_r)
                   and any("w.yml:computed cannot be read" in f for f in got_r), (got_r, asked_r))
            got_r, asked_r, _ = row_change({JOB_DECL: decl_text}, no_job)
            expect("and taking out the row of no job passes", (got_r, asked_r) == ([], 2), (got_r, asked_r))
            got_r, asked_r, _ = row_change({JOB_DECL: decl_text + "\n[[job]]\nid = 3\n"}, again_row)
            expect("a row that does not read is the change's finding", asked_r == 0 and len(got_r) == 1
                   and "entry 2 is not an `id`" in got_r[0], (got_r, asked_r))
        listed = digests(root, first, env_reader=reader, tables=tables)
        # Red if `digests` leaves a unit out, orders it apart from G(t), or gives it another digest
        # than `digest`: the parity of the Rust port would compare other digests than the plan's.
        expect("digests gives each unit of G(t) its digest, in G's order",
               listed == [(u["id"], d(first, u["id"])) for u in got] and len(set(v for _, v in listed)) > 1, listed)
        # Red if `_resolve_call` stops normalising the crates/-relative manifest it tries.
        ctx = context(root, first)
        pairs, _links, why = _resolve_call(ctx, Call("test", (), "../tool/Cargo.toml", False, None, ""))
        expect("a manifest given relative to crates/ is found above it",
               why == "" and [ctx.spaces[r].packages[k].name for r, k in pairs] == ["tool"], (pairs, why))
        rooted = MemoryTree({
            "Cargo.toml": '[workspace]\nmembers = ["crates/app", "crates/core"]\n',
            "Cargo.lock": 'version = 3\n\n[[package]]\nname = "app"\nversion = "0.1.0"\n\n'
                          '[[package]]\nname = "core"\nversion = "0.1.0"\n',
            **{f"crates/{name}/Cargo.toml": f'[package]\nname = "{name}"\nversion = "0.1.0"\n' for name in ("app", "core")},
            **{f"crates/{name}/src/lib.rs": "\n" for name in ("app", "core")}}, {})
        at_root = ctx._replace(tree=rooted, spaces=lane_graph.workspaces(rooted))
        built = {}
        for place in ("crates", ".", "crates/app", "crates/app/src", "/tmp/x", "../x"):
            pairs, _links, why = _resolve_call(at_root, Call("clippy", (), None, False, place, ""))
            built[place] = sorted(at_root.spaces[r].packages[k].name for r, k in pairs) or why
        # Red if a call in crates/, which holds no manifest under a workspace at the root, names no package
        # (a lane that clippies its members there is opaque), if one below a package is not that package's,
        # or if a directory outside the tree is the root workspace's.
        expect("a cargo call builds what the nearest manifest up from its directory is of",
               built == {"crates": ["app", "core"], ".": ["app", "core"], "crates/app": ["app"], "crates/app/src": ["app"],
                         "/tmp/x": "cargo clippy in /tmp/x, which is in no workspace with a lock",
                         "../x": "cargo clippy in ../x, which is in no workspace with a lock"}, built)
        installs = [_resolve_call(ctx, call) for call in cargo_calls(
            'cargo install cargo-mutants --version "$v" --locked --root "$tmp/root"\n'
            'cargo "+$T" install "zenohd@$V" --locked --root "$B/x" --bin zenohd\n'
            'cargo install --locked --path tool\n')]
        # Red if a `cargo install` of a registry's crate is read as a build of the tree, or one
        # with `--path` is not read as a build of the package there.
        expect("cargo install builds nothing of the tree but the package --path names",
               [(p, w) for p, _, w in installs[:2]] == [([], ""), ([], "")] and installs[2][2] == ""
               and [ctx.spaces[r].packages[k].name for r, k in installs[2][0]] == ["tool"], installs)
        rec = record(root, first, "C", env_reader=reader)
        expect("a record recomputes its own digest", digest_of(rec) == d(first, "C"))
        expect("the digest is 64 hex digits", re.fullmatch(r"[0-9a-f]{64}", d(first, "C")) is not None)
        # Red if a lane's key carries the machine that plans it (`_env` stops dropping it).
        expect("a D lane's key holds no machine identity", "machine" not in rec["env"]["machine"], rec["env"])
        expect("nor does an E lane's: the planning machine is not the one that runs it",
               "machine" not in record(root, first, "W", env_reader=reader)["env"]["machine"])
        listed = record(root, first, "C", env_reader=reader)["inputs"]
        # Red if a listing's bytes made from its rows' are not the canonical bytes of the listing.
        expect("a listing is encoded as its canonical bytes",
               bool(listed["files"]) and _listing_bytes(listed) == _canon(listed)
               and _listing_bytes(dict(listed)) is None, listed)
        expect("the helper function the lane calls is in its spec",
               "_fixture_helper" in [n for n, _ in rec["spec"]["runci"]["defs"]], rec["spec"]["runci"])

        # Each change below is one commit; each assertion names what, if broken, turns it red.
        outside = step({"README.md": "changed\n", "docs/other.md": "changed\n"})
        # Red if `inputs` hashes the whole tree for a lane that is not opaque.
        expect("a file outside every input set moves no transparent lane",
               not any(moved(outside, lane) for lane in ("C", "G", "W", "B", "R")))
        # Red if an opaque lane's inputs stop being the whole tree.
        expect("an opaque lane moves on any change", moved(outside, "O"))
        dep = step({"crates/core/src/lib.rs": "pub fn f() { }\n"})
        # Red if `lane_graph.inputs` drops the closure's files.
        expect("a dependency crate's file moves the lane", moved(dep, "C"))
        devdep = step({"crates/support/src/lib.rs": "pub fn h() { }\n"})
        expect("the lane's own dev dependency moves it", moved(devdep, "C"))
        dev_of_dep = step({"crates/leaf/src/lib.rs": "pub fn g() { }\n"})
        # Red if `lane_graph.closure` follows a dependency's dev edges.
        expect("a dependency's dev dependency does not move it", not moved(dev_of_dep, "C"))
        expect("a lane over the whole workspace (after a cd) is moved by it", moved(dev_of_dep, "W"))
        pin = step({}, {"vendor/sub": "2" * 40})
        # Red if the closure's gitlinks leave M(L, t).
        expect("a submodule pointer the closure builds moves the lane", moved(pin, "C"))
        expect("a submodule pointer moves no lane that does not build it", not moved(pin, "G"))
        step({lane_decl.DECL_PATH: _DECL_FIXTURE.replace('decl = ["docs/notes/**"]', 'decl = ["docs/notes/**", "vendor/sub"]')})
        declared_pin = step({}, {"vendor/sub": "3" * 40})
        # Red if a declared glob that matches a gitlink leaves M(L, t): a lane that builds from a
        # submodule by a tool this reader does not follow would keep its verdict over a new pointer.
        expect("a submodule pointer a lane's entry declares moves that lane", moved(declared_pin, "G"))
        step({lane_decl.DECL_PATH: _DECL_FIXTURE})
        tool = step({"rust-toolchain.toml": '[toolchain]\nchannel = "1.0.1"\n'})
        # Red if the toolchain pin leaves both the workspace files and env.
        expect("the toolchain pin moves a cargo lane", moved(tool, "C"))
        lock = FIXTURE["crates/Cargo.lock"]
        other = step({"crates/Cargo.lock": lock.replace('checksum = "aa"', 'checksum = "a2"')})
        # Red if the lock is hashed whole instead of projected onto the closure.
        expect("a lock entry outside the closure does not move the lane", not moved(other, "C"))
        reg = step({"crates/Cargo.lock": lock.replace('checksum = "aa"', 'checksum = "a2"').replace('checksum = "bb"', 'checksum = "b2"')})
        expect("a lock entry inside the closure moves it", moved(reg, "C"))
        data = step({"deploy/table.json": "{\"x\": 1}\n"})
        # Red if `names_in` stops reading paths named in an executed script.
        expect("a data file a lane's script names moves that lane", moved(data, "G") and not moved(data, "C"))
        declared = globbed = step({"docs/notes/a.md": "b\n"})
        # Red if the `decl` globs leave the inputs.
        expect("a file a lane declares moves it", moved(declared, "G") and not moved(declared, "C"))
        imported = step({"scripts/lib/helper.py": FIXTURE["scripts/lib/helper.py"] + "print(X)\n"})
        # Red if python imports leave the script closure.
        expect("a module a lane's script imports moves it", moved(imported, "G") and not moved(imported, "C"))
        inner = step({"crates/core/src/inner.rs": "pub fn i() { }\n"})
        # Red if a python argv list of constants is not read as the cargo call it spells.
        expect("a package a script's constant argv builds moves its lane", moved(inner, "B") and moved(inner, "C"))
        # Red if a graph read hashes the packages' sources instead of their manifests.
        expect("a source that decides no target does not move a lane that reads the graph", not moved(inner, "R"))
        manifest = step({"tool/Cargo.toml": FIXTURE["tool/Cargo.toml"] + "\n[features]\nx = []\n"})
        # Red if `lane_graph.manifest_inputs` leaves out a workspace the call may ask.
        expect("any workspace's manifest moves a lane that reads the graph", moved(manifest, "R"))
        expect("and no lane that builds in another workspace", not moved(manifest, "C") and not moved(manifest, "B"))
        targeted = step({"crates/app/src/main.rs": "fn main() { }\n"})
        # Red if a lane that reads the graph lists a path cargo discovers a target by with its
        # blob: a line of any test would move every lane that asks cargo about the graph.
        expect("a target's source moves the lane that builds it and not one that reads the graph",
               moved(targeted, "C") and not moved(targeted, "R"))
        found_target = step({"crates/core/tests/added.rs": "#[test]\nfn t() {}\n"})
        # Red if a path the graph reads for being there leaves the inputs: a target added would
        # move no lane that asks cargo about the graph.
        expect("a target added moves a lane that reads the graph", moved(found_target, "R"))
        said = explain(root, found_target[0], found_target[1], "R", env_reader=reader)
        expect("explain says a target added is read for being there",
               f"    there or not for the cargo graph, which scripts/lib/graph.py <- {RUNCI} asks about: "
               "crates/core/tests/added.rs" in said.splitlines(), said)
        body = step({RUNCI: _RUNCI_FIXTURE.replace("cargo test -p app)", "cargo test -p app --quiet)")})
        # Red if the spec holds run-ci.sh whole instead of the lane's own text.
        expect("a lane's own function moves it and no other lane", moved(body, "C") and not moved(body, "G"))
        runci_text = _RUNCI_FIXTURE.replace("cargo test -p app)", "cargo test -p app --quiet)").replace("echo helper", "echo helper2")
        helper = step({RUNCI: runci_text})
        expect("a function the lane calls moves it", moved(helper, "C") and not moved(helper, "G"))
        every = ("C", "G", "O", "W", "B", "P", "R", "A")

        def movers(pair: tuple[str, str]) -> list[str]:
            return sorted(lane for lane in every if moved(pair, lane))

        # O is opaque and A reads the whole file (below): an edit of run-ci.sh moves both.
        shared_text = (runci_text.replace("_fixture_helper() {", "_fixture_shared() {\n    echo shared\n}\n_fixture_helper() {")
                       .replace("    _fixture_helper\n", "    _fixture_helper\n    _fixture_shared\n")
                       .replace("layer_b_build() {\n", "layer_b_build() {\n    _fixture_shared\n"))
        step({RUNCI: shared_text})
        shared = step({RUNCI: shared_text.replace("echo shared", "echo shared2")})
        # Red if `function_closure` stops following a call, or follows one no lane makes.
        expect("a helper two lanes call moves exactly those two of the lanes that run definitions",
               shared_text.count("_fixture_shared") == 3 and movers(shared) == ["A", "B", "C", "O"], movers(shared))
        own_text = shared_text.replace("echo shared", "echo shared2").replace(
            "    (cd crates && cargo test --workspace)", '    echo "log_${FIXTURE_N:-0}s"\n    (cd crates && cargo test --workspace)')
        own = step({RUNCI: own_text})
        # Red if a lane's key holds another lane's function, or an expansion glued to a word that
        # starts no function's name is read as a computed call.
        expect("a lane's own function moves that lane alone of the lanes that run definitions",
               own_text != shared_text and movers(own) == ["A", "O", "W"]
               and record(root, own[1], "W", env_reader=reader)["spec"]["runci"]["unit"] == "definitions", movers(own))
        glued_text = own_text.replace('    echo "log_', '    "_fixture_${FIXTURE_KIND:-shared}"\n    echo "log_')
        glued = step({RUNCI: glued_text})
        glued_w = record(root, glued[1], "W", env_reader=reader)["spec"]["runci"]
        reached = step({RUNCI: glued_text.replace("echo shared2", "echo shared3")})
        # Red if a word that glues an expansion onto the start of function names holds the file
        # whole, or reaches no function it starts: an edit of one would move no lane.
        expect("a call by a name glued onto a function name's start reaches each function it starts",
               glued_text != own_text and glued_w["unit"] == "definitions"
               and movers(reached) == ["A", "B", "C", "O", "W"], (glued_w, movers(reached)))
        for construct, says in (('eval "$FIXTURE_CMD"', "(eval)"), ("declare -F", "(declare -F)"),
                                ("compgen -A function", "(compgen)")):
            computed = step({RUNCI: own_text.replace('    echo "log_', f"    {construct}\n    echo \"log_")})
            held_w = record(root, computed[1], "W", env_reader=reader)["spec"]["runci"]
            # Red if a call by a name no text spells leaves the lane on its definitions: an edit of
            # the function it reaches would move no lane.
            expect(f"a lane that may call a function by a name it does not spell holds the file whole ({construct})",
                   held_w["unit"] == "file" and any(w.startswith("layer_w_workspace may call") and says in w
                                                    for w in held_w["why"])
                   and record(root, computed[1], "C", env_reader=reader)["spec"]["runci"]["unit"] == "definitions",
                   held_w)
        step({RUNCI: runci_text})
        # Every lane's run_layer runs reader.py --read; lane A alone runs its --audit, which reads
        # run-ci.sh. Red if `call_modes` or `_py_reached` stop narrowing: every lane would hold the file.
        held = record(root, helper[1], "C", env_reader=reader)
        expect("a lane whose scripts do not read run-ci.sh holds its definitions, not the file",
               held["spec"]["runci"]["unit"] == "definitions"
               and RUNCI not in {f[0] for f in held["inputs"]["files"]}, held["spec"]["runci"])
        audit = record(root, helper[1], "A", env_reader=reader)
        expect("a lane whose script reads run-ci.sh in the mode it runs holds the file, and says why",
               audit["spec"]["runci"]["unit"] == "file" and RUNCI in {f[0] for f in audit["inputs"]["files"]}
               and audit["spec"]["runci"]["why"] == ["scripts/lib/reader.py reads it"], audit["spec"]["runci"])
        # Red if the code outside the functions leaves a lane's key.
        topped_text = runci_text.replace("overall=0\n", "overall=0\nexport FIXTURE_TOP=1\n")
        topped = step({RUNCI: topped_text})
        expect("code outside the functions moves every lane",
               topped_text != runci_text and all(moved(topped, lane) for lane in ("C", "G", "W", "B", "R", "A")))
        text = explain(root, topped[0], topped[1], "C", env_reader=reader)
        expect("explain names a change outside the functions", "outside its functions changed" in text, text)
        # Red if comments are hashed: a lane would move on a word the shell never runs.
        noted_text = topped_text.replace("    _fixture_helper\n", "    # the helper\n    _fixture_helper\n")
        noted = step({RUNCI: noted_text})
        expect("a comment moves only the lane that reads the file",
               noted_text != topped_text and not moved(noted, "C") and not moved(noted, "G") and moved(noted, "A"))
        # Red if a brace in a heredoc or a string ends a function: G's tail would be code outside.
        doc_text = noted_text.replace("{ a brace a heredoc holds", "{ another brace a heredoc holds")
        doc = step({RUNCI: doc_text})
        expect("a heredoc of a lane's function moves that lane alone",
               doc_text != noted_text and moved(doc, "G") and not moved(doc, "C") and not moved(doc, "W"))
        text = explain(root, doc[0], doc[1], "G", env_reader=reader)
        expect("explain names the definition that changed", "definitions changed: layer_g_gate" in text, text)
        # Red if a script that does not split is read at all: whole, it made every lane opaque.
        broken = step({RUNCI: doc_text + "cat <<NEVER\nno end\n"})
        try:
            record(root, broken[1], "C", env_reader=reader)
            refused = ""
        except DigestError as err:
            refused = str(err)
        expect("a dispatch script that does not split has no digest, and says where",
               "does not parse" in refused and "heredoc" in refused, refused)
        mended = step({RUNCI: runci_text})
        text = explain(root, mended[0], mended[1], "G", env_reader=reader)
        expect("a lane is selected over a base whose dispatch script does not split",
               text.startswith("G: selected -- it has no digest at") and "does not parse" in text, text)
        cls_text = _DECL_FIXTURE.replace('fn = "layer_c_app"\nclass = "D"', 'fn = "layer_c_app"\nclass = "E"\nreason = "r"')
        cls = step({lane_decl.DECL_PATH: cls_text})
        # Red if the declaration entry leaves the spec.
        expect("a lane's declaration moves it", moved(cls, "C") and not moved(cls, "G"))
        # Red if explain stops saying the base was opaque: the lane that declares what it builds
        # would read as one that lost most of the tree.
        declared_text = cls_text.replace('fn = "layer_o_opaque"\nclass = "D"',
                                         'fn = "layer_o_opaque"\nclass = "D"\npackages = ["crates:core"]')
        declared = step({lane_decl.DECL_PATH: declared_text})
        text = explain(root, declared[0], declared[1], "O", env_reader=reader)
        expect("explain says the base side of a lane that stopped being opaque was the whole tree",
               declared_text != cls_text and f"opaque at {declared[0]} (its inputs there are the whole tree)" in text
               and "opaque (its inputs are the whole tree)" not in text and "files removed" in text, text)
        cls = step({lane_decl.DECL_PATH: cls_text})
        machine["rustc"] = "rustc 1.0.0 (another build)"
        # Red if the machine's toolchain leaves env.
        expect("the machine's compiler moves every lane", d(cls[1], "C") != digest(root, cls[1], "C", env_reader=lambda c: dict(machine, rustc="rustc 1.0.0 (fixture)")))
        machine["rustc"] = "rustc 1.0.0 (fixture)"
        before_m = {lane: d(cls[1], lane) for lane in ("G", "W")}
        machine["machine"] = "m2"
        expect("another planning machine moves no lane, an E lane included",
               {lane: digest(root, cls[1], lane, env_reader=lambda c: dict(machine)) for lane in ("G", "W")} == before_m)
        machine["machine"] = "m1"

        # The tools of bx.toml a lane's key holds are the ones it asks: C by `--layer C`, G by the
        # script it runs (`gate.py`), W none.
        bx_text = ('[tools.alpha]\nversion_file = "deploy/alpha.pin"\nversion_pattern = \'^ALPHA=([0-9.]+)\'\n'
                   'needed_by = ["--layer C"]\n\n'
                   '[tools.beta]\nversion_file = "deploy/beta.pin"\nversion_pattern = \'^BETA=([0-9.]+)\'\n'
                   'needed_by = ["gate.py"]\n')
        # A commit of its own first: a record of the commit before is held with another machine.
        step({"deploy/alpha.pin": "x\nALPHA=1.0\n", "deploy/beta.pin": "BETA=2.0\n"})
        tooled = step({BX_TOML: bx_text})
        # Red if a lane's key holds every tool table (the whole of `[tools.*]` hashed for each).
        expect("a tool table moves the lanes that ask it and no other",
               moved(tooled, "C") and moved(tooled, "G") and not moved(tooled, "W"),
               {lane: record(root, tooled[1], lane, env_reader=reader)["env"]["tools"] for lane in "CGW"})
        expect("a lane's key names the tools it asks and the version each holds",
               record(root, tooled[1], "C", env_reader=reader)["env"]["tools"]
               == {"alpha": {"table": {"version_file": "deploy/alpha.pin", "version_pattern": "^ALPHA=([0-9.]+)",
                                       "needed_by": ["--layer C"]}, "version": ["1.0"]}}
               and record(root, tooled[1], "W", env_reader=reader)["env"]["tools"] == {})
        bumped = step({"deploy/alpha.pin": "x\nALPHA=1.1\n"})
        # Red if the version a tool's file holds leaves the key: a bump would reuse the old tool's pass.
        expect("a tool's version moves the lanes that ask it alone",
               moved(bumped, "C") and not moved(bumped, "G") and not moved(bumped, "W"))
        # Red if `told` reads a version file as no input of the env: it would call the bump unmoved.
        expect("a tool's version file is read by the env, so told leaves it to the records",
               told(root, bumped[0], bumped[1], "C") is None)
        retold = step({BX_TOML: bx_text.replace('needed_by = ["gate.py"]', 'needed_by = ["gate.py"]\ncheck = "b"')})
        expect("another tool's table moves only the lanes that ask it",
               moved(retold, "G") and not moved(retold, "C") and not moved(retold, "W"))
        noted_bx_text = ("# what the tools are\n" + bx_text.replace("[tools.beta]", "# beta\n[tools.beta]")
                         .replace('needed_by = ["gate.py"]', 'needed_by = ["gate.py"]\ncheck = "b"'))
        noted_bx = step({BX_TOML: noted_bx_text})
        # Red if a comment in bx.toml is read as part of the table above it.
        expect("a comment in bx.toml moves no lane",
               not any(moved(noted_bx, lane) for lane in ("C", "G", "W")))
        tabled_bx = step({BX_TOML: '[platform.linux]\nos = "linux"\n\n' + noted_bx_text.replace(
            "[tools.", "[platform.linux.tools.")})
        # Red if the tools are read only at the shorthand's top level: the form of platform tables would key no tool.
        expect("the same tools written as the Linux platform's move no lane",
               not any(moved(tabled_bx, lane) for lane in ("C", "G", "W")),
               record(root, tabled_bx[1], "C", env_reader=reader)["env"]["tools"])
        refused_bx = step({BX_TOML: bx_text + "\nodd = 1.5\n"})
        # Red if a bx.toml the reader refuses keys a lane by no tool: a tool change would then move none.
        expect("a bx.toml the reader refuses keys every lane by all its tables",
               all(moved(refused_bx, lane) for lane in ("C", "G", "W"))
               and set(record(root, refused_bx[1], "W", env_reader=reader)["env"]["tools"]) == {"*"})
        step({BX_TOML: None, "deploy/alpha.pin": None, "deploy/beta.pin": None})

        # Red if explaining a lane makes again the two records its digests made.
        digest(root, dep[1], "C", env_reader=reader)
        digest(root, dep[0], "C", env_reader=reader, decls_from=dep[1])
        made, remembered = COUNTS["records"], COUNTS["records remembered"]
        text = explain(root, dep[0], dep[1], "C", env_reader=reader)
        expect("explain names the input that moved", "crates/core/src/lib.rs" in text and text.startswith("C: selected"), text)
        # Red if explain stops saying what made a moved file an input: a lane selected by a file it
        # should not read would not say which reading took it.
        expect("explain says a moved file is a source of a package the lane builds",
               any(line.startswith("    a source of the build in crates of ") and line.endswith(": crates/core/src/lib.rs")
                   for line in text.splitlines()), text)
        expect("explain reads the records the digests made", COUNTS["records"] == made
               and COUNTS["records remembered"] == remembered + 2, (made, remembered, COUNTS))
        said = explain(root, data[0], data[1], "G", env_reader=reader)
        expect("explain says which text names a moved file, and what ran that text",
               f"    named by scripts/lib/gate.py <- {RUNCI}: deploy/table.json" in said.splitlines(), said)
        said = explain(root, globbed[0], globbed[1], "G", env_reader=reader)
        expect("explain says which glob of the entry a moved file matches",
               "    matched by docs/notes/**, which the lane's entry declares: docs/notes/a.md" in said.splitlines(), said)
        said = explain(root, manifest[0], manifest[1], "R", env_reader=reader)
        expect("explain says a moved manifest is read for the graph a text asks cargo about",
               f"    read for the cargo graph, which scripts/lib/graph.py <- {RUNCI} asks about: tool/Cargo.toml"
               in said.splitlines(), said)
        held_dirs = Analysis({"unit": "definitions"}, {}, {"crates/a/tests/t.rs", "docs/x.md"}, {}, [], [], {},
                             frozenset(), {"named:crates": [["scripts/lib/conf.py", "scripts/lib/doc.py"]],
                                           "named:": [["tools/g.rs", ""]]},
                             {"scripts/lib/conf.py": "scripts/lib/other.py", "scripts/lib/doc.py": RUNCI})
        # Red if `_origin` stops naming the innermost directory that holds a path, or the reading
        # that named it: the importer whose names reached it, not the first text that reached it.
        expect("explain names the directory that holds an input and the texts that reached its reader",
               _origin(held_dirs, "crates/a/tests/t.rs", set)
               == f"under crates/, named by scripts/lib/conf.py <- scripts/lib/doc.py <- {RUNCI}"
               and _origin(held_dirs, "docs/x.md", set) == "under the whole tree, named by tools/g.rs",
               (_origin(held_dirs, "crates/a/tests/t.rs", set), _origin(held_dirs, "docs/x.md", set)))
        with tempfile.TemporaryDirectory(prefix="wz-lane-digest-explained-") as kept_said:
            EXPLAIN_STORE = Path(kept_said)
            said = explain(root, dep[0], dep[1], "C", env_reader=_one_machine)
            explain(root, outside[0], outside[1], "C", env_reader=reader)
            keep_stores()
            kept_files = sorted(Path(kept_said).rglob("*.json"))
            _EXPLAINED.clear()
            made, read = COUNTS["records"] + COUNTS["records remembered"], COUNTS["explanations read"]
            again = explain(root, dep[0], dep[1], "C", env_reader=_one_machine)
            # Red if a plan of the same two trees explains a lane again instead of reading back
            # what the last one said, or keeps what a reader the store cannot key said.
            expect("an explanation is kept by its trees and read back as said",
                   again == said and said.startswith("C: selected") and len(kept_files) == 1
                   and COUNTS["records"] + COUNTS["records remembered"] == made
                   and COUNTS["explanations read"] == read + 1, (said, again, kept_files))
            EXPLAIN_STORE = None
            _EXPLAINED.clear()
        text = explain(root, outside[0], outside[1], "C", env_reader=reader)
        expect("explain says when a lane is not selected", text.startswith("C: not selected"), text)
        sel = select(root, data[0], data[1], env_reader=reader, tables=tables)
        expect("select is digest inequality", sel == ["G", "O"], sel)

        # A base with no declaration at all, and a head that adds it and moves one source.
        bare = step({lane_decl.DECL_PATH: None})
        redeclared = step({lane_decl.DECL_PATH: _DECL_FIXTURE, "crates/core/src/inner.rs": "pub fn i() { 2; }\n"})
        try:
            lanes(root, redeclared[0], tables=tables)
        except DigestError:
            cases += 1
        else:
            raise AssertionError("lane_digest selftest: a tree with no declaration was planned on its own")
        # Red if the base stops being read with the head's entries: every lane would be selected.
        sel = select(root, redeclared[0], redeclared[1], env_reader=reader, tables=tables)
        expect("a base with no declaration selects only the lanes whose inputs differ",
               bare[1] == redeclared[0] and sel == ["C", "O", "W", "B", "P"], sel)
        expect("a lane the base does not declare is read with the head's entry",
               digest(root, redeclared[0], "G", env_reader=reader, decls_from=redeclared[1]) == d(redeclared[1], "G"))
        got_base = lanes(root, redeclared[0], tables=tables, decls_from=redeclared[1])
        expect("the base's lane set is read with the head's declaration",
               [u["id"] for u in got_base] == [u["id"] for u in lanes(root, redeclared[1], tables=tables)], got_base)
        text = explain(root, redeclared[0], redeclared[1], "G", env_reader=reader)
        expect("explain says the base was read with the head's entry",
               text.startswith("G: not selected") and "read with" in text, text)
        # Red if a base that declares the lane is read with the head's entry instead of its own.
        respec = step({lane_decl.DECL_PATH: _DECL_FIXTURE.replace(
            'class = "D"\ndecl = ["docs/notes/**"]', 'class = "E"\nreason = "r"\ndecl = ["docs/notes/**"]')})
        sel = select(root, respec[0], respec[1], env_reader=reader, tables=tables)
        expect("a lane whose entry differs between the base and the head is selected", sel == ["G", "O"], sel)
        no_r = _DECL_FIXTURE.replace('\n[[lane]]\nid = "R"\nfn = "layer_r_graph"\nclass = "D"\n', "")
        partial = step({lane_decl.DECL_PATH: no_r})
        whole = step({lane_decl.DECL_PATH: _DECL_FIXTURE})
        sel = select(root, whole[0], whole[1], env_reader=reader, tables=tables)
        expect("a lane the base's declaration has no entry for is read with the head's",
               no_r != _DECL_FIXTURE and partial[1] == whole[0] and sel == ["O"], sel)
        undeclared = step({RUNCI: _RUNCI_FIXTURE + "run_layer X layer_c_app || overall=1\n",
                           WORKFLOWS[0]: _CI_FIXTURE + "      - run: bash scripts/run-ci.sh --layer X\n"})
        try:
            lanes(root, undeclared[1], tables=tables)
        except DigestError:
            cases += 1
        else:
            raise AssertionError("lane_digest selftest: a lane with no declaration was planned")
        try:
            digest(root, undeclared[1], "X", env_reader=reader)
        except DigestError:
            cases += 1
        else:
            raise AssertionError("lane_digest selftest: a lane with no declaration was digested")
        # A lane parted at the head whose function at the base never reads the part key: the base
        # is planned whole, and every head part differs from it.
        split_tables = {"commands": {}, "packages": {}, "tools": {}, "modules": {},
                        "parted": {"B": ("FIXTURE_B_PART", ["printf", "one\ntwo\n"])}}
        parted_text = _RUNCI_FIXTURE.replace("layer_b_build() {\n", 'layer_b_build() {\n    local part="${FIXTURE_B_PART:-}"\n')
        step({RUNCI: _RUNCI_FIXTURE, WORKFLOWS[0]: _CI_FIXTURE})
        split = step({RUNCI: parted_text})
        head_ids = [u["id"] for u in lanes(root, split[1], tables=split_tables)]
        base_ids = [u["id"] for u in lanes(root, split[0], tables=split_tables, decls_from=split[1], judged=False)]
        # Red if a compared tree is planned with the judged tree's parting (it refused the base).
        expect("the head plans the lane's parts, the base that does not read the key the lane whole",
               parted_text != _RUNCI_FIXTURE and "B:one" in head_ids and "B:two" in head_ids and "B" not in head_ids
               and "B" in base_ids and not any(i.startswith("B:") for i in base_ids), (head_ids, base_ids))
        sel = select(root, split[0], split[1], env_reader=reader, tables=split_tables)
        expect("every head part of a lane the base planned whole is selected", "B:one" in sel and "B:two" in sel, sel)
        try:
            lanes(root, split[0], tables=split_tables)
            deaf = ""
        except DigestError as err:
            deaf = str(err)
        # Red if the judged tree's deaf lane is planned instead of refused.
        expect("a judged tree whose lane function never reads its part key is refused",
               "never reads its part key" in deaf, deaf)
        # A lane the head adds with a row of a planner's table (a tool it asks), then a head that
        # takes it away again while the table keeps its row.
        added_tables = {"commands": {}, "packages": {}, "tools": {"N": ["fixture-tool"]}, "modules": {}, "parted": {}}
        added = step({RUNCI: _RUNCI_FIXTURE + "run_layer N layer_c_app || overall=1\n",
                      WORKFLOWS[0]: _CI_FIXTURE + "      - run: bash scripts/run-ci.sh --layer N\n",
                      lane_decl.DECL_PATH: _DECL_FIXTURE + '\n[[lane]]\nid = "N"\nfn = "layer_c_app"\nclass = "D"\n'})
        added_head = [u["id"] for u in lanes(root, added[1], tables=added_tables)]
        try:
            added_base = [u["id"] for u in lanes(root, added[0], tables=added_tables, decls_from=added[1],
                                                 judged=False)]
        except DigestError as err:
            added_base = [str(err)]
        # Red if a compared tree is refused for a lane it does not have yet: every change that adds
        # a lane with a row of a table could then never be planned against its base.
        expect("a lane the head adds is planned there, and the base that has none of it yet is planned without it",
               "N" in added_head and "N" not in added_base and "O" in added_base, (added_head, added_base))
        removed = step({RUNCI: _RUNCI_FIXTURE, WORKFLOWS[0]: _CI_FIXTURE, lane_decl.DECL_PATH: _DECL_FIXTURE})
        try:
            lanes(root, removed[1], tables=added_tables)
            stale = ""
        except DigestError as err:
            stale = str(err)
        # Red if a judged tree that no longer has a lane is planned while a table keeps its row.
        expect("a judged tree whose dispatch table no longer has a lane a table names is refused",
               "no longer has: N" in stale, stale)
        with tempfile.TemporaryDirectory(prefix="wz-lane-digest-parts-") as kept:
            PARTS_STORE = Path(kept)
            runs = COUNTS["listed"]
            again = [[u["id"] for u in lanes(root, split[1], tables=split_tables)] for _ in range(2)]
            # Red if a tree's parts are listed again where the store holds them, or read back
            # as other parts.
            expect("a parted lane's parts are listed once a tree and read back after",
                   again[0] == again[1] == head_ids and COUNTS["listed"] == runs + 1, (again, COUNTS))
            PARTS_STORE = None
    calls = cargo_calls('cd crates && cargo test -p a --features x\necho "cargo test failed"\ncargo build --manifest-path "$ROOT/deploy/x/Cargo.toml"\n# cargo test -p commented\n')
    expect("cargo calls are read from executed lines", [(c.sub, c.packages, c.manifest, c.cwd) for c in calls]
           == [("test", ("a",), None, "crates"), ("build", (), "$ROOT/deploy/x/Cargo.toml", None)], calls)
    looped = cargo_calls('for crate in a "b"; do\n    (cd crates && cargo build -p "$crate")\ndone\n'
                         'read -r crate\ncargo build -p "${crate}"\n')
    # Red if a `for` over literal words is not expanded, or a `read` does not unbind it.
    expect("a for over literal words names each, and a read unbinds its variable",
           [(c.packages, bool(c.unresolved)) for c in looped] == [(("a", "b"), False), (("${crate}",), True)], looped)
    arrayed = cargo_calls('run() {\n    local subsets=(\n        "build -p a --features x,y"\n        \'clippy -p b --all-targets\'\n    )\n'
                          '    local s\n    for s in "${subsets[@]}"; do\n'
                          '        if [[ "$s" == clippy* ]]; then\n            (cd crates && cargo $s --quiet -- -D warnings)\n        fi\n'
                          '        echo "cargo $s"\n    done\n    cargo $s\n}\n')
    # Red if a for over an array the text binds once to literal elements does not read the call its
    # variable spells with each element, or reads one outside the loop or inside a quoted string.
    expect("a for over a literal array reads each element's call in the loop, and none outside it",
           [(c.sub, c.packages, c.cwd, bool(c.unresolved), c.features) for c in arrayed]
           == [("build", ("a",), "crates", False, ("x", "y")), ("clippy", ("b",), "crates", False, ()),
               ("?", (), None, True, None)], arrayed)
    rebound = cargo_calls('local subsets=("build -p a")\nsubsets+=("build -p $x")\n'
                          'for s in "${subsets[@]}"; do\n    cargo $s\ndone\n'
                          'local held=("build -p a $more")\nfor h in "${held[@]}"; do\n    cargo $h\ndone\n')
    # Red if an array bound again, or bound to a computed element, is read as its literal elements.
    expect("an array bound twice or to a computed element leaves its loop's calls unread",
           len(rebound) == 2 and all(c.unresolved for c in rebound), rebound)
    over = cargo_calls('for m in $list; do cargo test -p "$m"; done\n')
    expect("a for over anything else leaves its variable unread", len(over) == 1 and bool(over[0].unresolved), over)
    plain = cargo_calls('BIN=wz-a\nbuild() {\n    cargo build -p "$BIN"\n}\nR=a\nR="b"\ncargo test -p "${R}"\n'
                        'P=a\nread -r P\ncargo build -p "$P"\nQ=a\nQ="$1"\ncargo build -p "$Q"\n'
                        'S=a\necho "${S:=b}"\ncargo build -p "$S"\n')
    # Red if a variable bound only to literal words is not read as those words, or one bound any
    # other way (a read, a computed value, a default assigned in an expansion) is.
    expect("a variable a text binds only to literal words names each, and no other is read",
           [(c.packages, bool(c.unresolved)) for c in plain]
           == [(("wz-a",), False), (("a", "b"), False), (("$P",), True), (("$Q",), True), (("$S",), True)], plain)
    manifested = cargo_calls('for image in app admin; do\n    env "${vals[@]}" cargo clippy --quiet \\\n'
                             '        --manifest-path "deploy/$image/rust/Cargo.toml" -- -D warnings\ndone\n'
                             'K=tool\ncargo build --manifest-path "${K}/Cargo.toml"\n'
                             'for m in $list; do cargo build --manifest-path "deploy/$m/Cargo.toml"; done\n'
                             'cargo build --manifest-path "deploy/${image:-x}/Cargo.toml"\n')
    # Red if a manifest path a `for` over literal words or a constant decides is read as computed,
    # or one any other variable decides is read as a path.
    expect("a manifest path a for over literal words decides is read once for each word",
           [(c.sub, c.manifest, bool(c.unresolved)) for c in manifested]
           == [("clippy", "deploy/admin/rust/Cargo.toml", False), ("clippy", "deploy/app/rust/Cargo.toml", False),
               ("build", "tool/Cargo.toml", False), ("build", "deploy/$m/Cargo.toml", False),
               ("build", "deploy/${image:-x}/Cargo.toml", False)], manifested)
    refs = python_refs('import subprocess\nsubprocess.run(["cargo", "metadata", "--no-deps"])\n'
                       'subprocess.run(["cargo", f"+{tc}", "rustdoc", "-p", name])\nsubprocess.run(["cargo"] + rest)\n')
    # Red if `_cargo_argv` misreads the subcommand past a toolchain word, or calls a list with a
    # computed word constant.
    expect("an argv list says its cargo subcommand, and its words when all are constants",
           refs is not None and set(refs.cargo) == {("metadata", ("metadata", "--no-deps")), ("rustdoc", None), ("?", ())},
           refs and refs.cargo)
    how = python_refs('import subprocess\nsubprocess.run(["cargo", "build", "-p", "core", "--features", feats])\n'
                      'subprocess.run(["cargo", "test", "-p", "app", f"--target={t}", "--", *rest])\n'
                      'subprocess.run(["cargo", "build", *selection, "--features", feats])\n')
    # Red if a computed word that says only how a call builds (an option's value, a word after
    # `--`) hides the package its constants name, or one that may be any option does not.
    expect("an argv list's computed words that say how it builds leave the package its constants name",
           how is not None and how.cargo == [("build", ("build", "-p", "core")), ("test", ("test", "-p", "app", "--")),
                                             ("build", None)], how and how.cargo)
    # Red if two call sites' runs are read as one run, if a run reaches the code after a statement
    # that surely ends its block, or a branch of a test of the whole command line whose words it is
    # not given; if a path joined onto a directory the code made with tempfile names a path of the
    # tree; or if a case that may run anything is narrowed. The table is the one the Rust port's test reads, so the two readers give one answer.
    reach = json.loads((_SELF.parent / "lane_digest_run_reach.json").read_text(encoding="utf-8"))
    for case in reach["cases"]:
        if "sites" in case:
            runs = call_modes(case["sites"], "scripts/lib/x.py", py_options(case["text"]))
            refs = python_runs_refs(case["text"], runs)
        elif case.get("used") is not None:
            refs = python_refs(case["text"], None, frozenset(case["used"]))
        else:
            refs = python_refs(case["text"], None if case["given"] is None else frozenset(case["given"]))
        got_reads = None if refs is None else sorted({f for f, _ in refs.found})
        got_options = py_options(case["text"]) is not None
        expect(case["case"], (got_options, got_reads) == (case["options"], case["reads"]), (got_options, got_reads))
    expect("the reach table holds a case of each answer",
           {c["options"] for c in reach["cases"]} == {True, False} and len(reach["cases"]) >= 10, len(reach["cases"]))
    sample = 'a = "\u00fc"  # vars(x)\r\nb = f"{eval(\'y\')}"\nc = rb"globals()" "sys.modules"\nexec(z)\n'
    code = _code_of(sample)
    # Red if a plain string or a comment keeps a word of `_UNREAD_MODES`, if an f-string's field or
    # the code itself loses one, or if a text the tokenizer refuses is not searched as written.
    expect("a comment and a plain string are blanked, an f-string and the code are kept",
           (_UNREAD_MODE.findall(code), "\r" in code, _code_of("x = '\neval(y)\n"))
           == (["eval(", "exec("], False, "x = '\neval(y)\n"), code)
    rows = python_refs('import subprocess\n\n\ndef roles(home):\n    found = (("checkout", "/c"), ("cargo", home))\n'
                       '    for role, path in found:\n        print(role, path)\n    return [r for r, _ in found]\n\n\n'
                       'if ["cargo", "build"] == argv():\n    pass\n')
    # Red if `_Flow._step` takes a comparison for a call, or `_iterated` reads an unpacked pair's
    # words as a value that can still reach one.
    expect("a row of data whose first word is cargo, unpacked or compared, spawns nothing",
           rows is not None and rows.cargo == [], rows and rows.cargo)
    spawned = python_refs('import subprocess\n\n\ndef go():\n    cmd = ["cargo", "tree"]\n    subprocess.run(cmd)\n\n\n'
                          'for one in (["cargo", "doc"],):\n    subprocess.run(one)\n'
                          'base, cwd = ["cargo", "test"], "."\nsubprocess.run([*base, "--no-run"], cwd=cwd)\n\n\n'
                          'def make():\n    return ["cargo", "vendor"]\n\n\n'
                          'TABLE = {"x": ["cargo", "build"]}\nTABLE["x"].append("-q")\nsubprocess.run(["cargo", "fetch"])\n')
    # Red if a list passed to a call, or one a name, a loop, an unpacking, a return or a table
    # carries on toward one, stops being read as an argv.
    expect("an argv list that can reach a call spawns cargo, by whatever way it gets there",
           spawned is not None and sorted(spawned.cargo) == [(s, (s,)) for s in ("build", "doc", "fetch", "test", "tree", "vendor")],
           spawned and spawned.cargo)
    scoped = python_refs('import subprocess\n\n\ndef a(home):\n    found = (("cargo", home),)\n    for role, path in found:\n'
                         '        print(role, path)\n\n\ndef b(found):\n    subprocess.run(found)\n\n\n'
                         'def c():\n    global KEPT\n    KEPT = ["cargo", "fetch"]\n\n\ndef d():\n    subprocess.run(KEPT)\n')
    # Red if `_Flow.resolve` joins a parameter of one function to a local of another, or loses a
    # name a `global` hands to the module.
    expect("a name is followed in its own scope: another function's parameter is not it, a global is",
           scoped is not None and scoped.cargo == [("fetch", ("fetch",))], scoped and scoped.cargo)
    named = python_refs('import subprocess\nPKG = "core"\nsubprocess.run(["cargo", "build", "-p", PKG])\n')
    # Red if a name the module binds once to a string stops being the word it spells.
    expect("a module's string constant is a constant word of an argv list",
           named is not None and named.cargo == [("build", ("build", "-p", "core"))], named and named.cargo)
    for rebound in ('def f(PKG):\n    subprocess.run(["cargo", "build", "-p", PKG])\n',
                    'for PKG in names:\n    subprocess.run(["cargo", "build", "-p", PKG])\n',
                    'subprocess.run(["cargo", "build", "-p", PKG])\nglobals()["PKG"] = other\n'):
        got_refs = python_refs('import subprocess\nPKG = "core"\n' + rebound)
        # Red if a name bound a second time, or one a computed name can reach, is read as constant.
        expect(f"a name bound again is no constant ({rebound.split(chr(10))[0]!r})",
               got_refs is not None and got_refs.cargo == [("build", None)], got_refs and got_refs.cargo)
    helper = FIXTURE["scripts/lib/helper.py"]
    lib = python_refs(helper, None, frozenset())
    full = python_refs(helper)
    # Red if an import reads a module whole, or reads a definition its importers do not name.
    expect("a module imported for none of its definitions runs only its top level",
           lib is not None and lib.cargo == [] and full is not None and full.cargo == [("build", None)], lib)
    expect("a definition an importer names is read", python_refs(helper, None, frozenset({"build"})).cargo == [("build", None)])
    tabled = ('from typing import NamedTuple\n\n\nclass Row(NamedTuple):\n    path: str\n\n\n'
              'ROWS = {("a", "b"): Row("scripts/run-ci.sh"), "c": (Row(path="deploy/table.json"), KIND)}\n'
              'NAMES: frozenset[str] = frozenset({"docs/other.md"})\nKIND = "k"\n\n\n'
              'def parse(text):\n    return text.split()\n\n\n'
              'def check():\n    return [r for r in ROWS.values()] + list(NAMES)\n')

    def read_by(text: str, used: set[str]) -> set[str] | None:
        refs = python_refs(text, None, frozenset(used))
        return None if refs is None else {f for f, _ in refs.found if "/" in f}

    # Red if `_inert_bindings` stops leaving a table of literals for its readers, or leaves out one
    # a used definition or an importer reads.
    expect("an import that uses no reader of an inert table reads none of what it names",
           read_by(tabled, {"parse"}) == set(), read_by(tabled, {"parse"}))
    expect("a definition that reads an inert table reaches what it names",
           read_by(tabled, {"check"}) == {RUNCI, "deploy/table.json", "docs/other.md"}, read_by(tabled, {"check"}))
    expect("an importer that reads the table itself reaches what it names",
           read_by(tabled, {"ROWS"}) == {RUNCI, "deploy/table.json"}, read_by(tabled, {"ROWS"}))
    def found_by(text: str, used: set[str] | None = None, given: set[str] | None = None) -> set[str] | None:
        refs = python_refs(text, None if given is None else frozenset(given), None if used is None else frozenset(used))
        return None if refs is None else {f for f, _ in refs.found}

    pathed = ('from pathlib import Path\n\nROOT = Path(__file__).resolve().parents[2]\nCRATES = ROOT / "crates"\n'
              'LOCK: Path = ROOT / "crates" / "Cargo.lock"\nKEPT = CRATES.parents[0].parent / "kept.toml"\n\n\n'
              'def parse(text):\n    return text.split()\n\n\n'
              'def check():\n    return sorted(CRATES.iterdir())\n')
    # Red if `_path_names` or the `/` arm of `_inert_bindings` stop leaving a top-level path for
    # its readers: every importer of a config reader would read the whole of crates/.
    expect("an import that uses no reader of a top-level path reads none of what it joins",
           found_by(pathed, {"parse"}) is not None
           and not {"crates", "crates/Cargo.lock", "kept.toml"} & found_by(pathed, {"parse"}), found_by(pathed, {"parse"}))
    expect("a path taken off a top-level path is read where its name is",
           "kept.toml" in (found_by(pathed, {"KEPT"}) or set()), found_by(pathed, {"KEPT"}))
    wrapped = ('import contextlib\nimport functools\nfrom functools import lru_cache as cached\n\n\n'
               '@functools.lru_cache(maxsize=None)\ndef a():\n    return "docs/a.md"\n\n\n'
               '@cached\ndef b():\n    return "docs/b.md"\n\n\n'
               '@contextlib.contextmanager\ndef c():\n    yield "docs/c.md"\n\n\n'
               '@register\ndef d():\n    return "docs/d.md"\n\n\n'
               'def parse(text):\n    return text\n')
    # Red if a function a wrapper of the standard library decorates is read by every import, or
    # one another decorator may keep is not.
    expect("a function a standard wrapper decorates is read where its name is, any other decorated one always",
           found_by(wrapped, {"parse"}) == {"docs/d.md"} and "docs/a.md" in (found_by(wrapped, {"a"}) or set()),
           (found_by(wrapped, {"parse"}), found_by(wrapped, {"a"})))
    rebound_wrapper = wrapped + "\n\ndef e():\n    functools = None\n    return functools\n"
    # Red if a wrapper read through a name bound twice is trusted.
    expect("a wrapper read through a name bound again keeps its function read",
           "docs/a.md" in (found_by(rebound_wrapper, {"parse"}) or set()), found_by(rebound_wrapper, {"parse"}))
    kept_by = ('import functools\n\n\ndef around(fn):\n    @functools.wraps(fn)\n    def inner(*args):\n        return fn(*args)\n'
               '    return inner\n\n\n@around\ndef a():\n    return "docs/a.md"\n\n\ndef parse(text):\n    return text\n')
    # Red if a function that a decorator of the module's own only wraps is read by every import, or is not by one that names it.
    expect("a function the module's own wrapping decorator makes is read where its name is",
           found_by(kept_by, {"parse"}) == set() and "docs/a.md" in (found_by(kept_by, {"a"}) or set()),
           (found_by(kept_by, {"parse"}), found_by(kept_by, {"a"})))
    for what, old, new in (("calls what it decorates", "    return inner", "    return inner()"),
                           ("gives back what it decorates", "    return inner", "    return fn"),
                           ("does more than make one", "    @functools.wraps(fn)", "    KEPT.append(fn)\n    @functools.wraps(fn)"),
                           ("takes another argument", "around(fn)", "around(fn, more=run())"),
                           ("is decorated itself", "def around", "@register\ndef around"),
                           ("is bound twice", "@around\n", "around = register\n\n\n@around\n"),
                           ("hands what it makes on", "    @functools.wraps(fn)", "    @register\n    @functools.wraps(fn)")):
        assert old in kept_by, what
        # Red if a decorator that may run or keep what it decorates is taken for one that only wraps it.
        expect(f"a function under a decorator that {what} is read by every import",
               "docs/a.md" in (found_by(kept_by.replace(old, new, 1), {"parse"}) or set()), found_by(kept_by.replace(old, new, 1), {"parse"}))
    doors = ('import ast\n\n\ndef a(x=None):\n    return "docs/a.md"\n\n\ndef b():\n    return "docs/b.md"\n\n\n'
             'DOORS = {"a": lambda: a(), "b": (ast.parse, b)}\n\n\ndef parse(text):\n    return text\n\n\n'
             'class Row:\n    b: str\n    n: int = 0\n\n\ndef run(name):\n    return DOORS[name]\n')
    # Red if a table that names functions is read as calling them, or its reader does not reach them.
    expect("a table of functions is read where its name is",
           found_by(doors, {"parse"}) == set() and found_by(doors, {"run"}) == {"docs/a.md", "docs/b.md"},
           (found_by(doors, {"parse"}), found_by(doors, {"run"})))
    # Red if a table whose making runs code waits for a reader.
    for what, old, new in (("calls one of them", "lambda: a()", "a()"), ("gives a default by a call", "lambda: a()", "lambda x=a(): x"),
                           ("hashes a name of a module", '"b": (ast.parse, b)', "ast.parse: b")):
        expect(f"a table that {what} is read by every import",
               "docs/a.md" in (found_by(doors.replace(old, new, 1), {"parse"}) or set()), found_by(doors.replace(old, new, 1), {"parse"}))
    # Red if a class's field reaches the function of its name.
    expect("a field a class names is not the function of that name", found_by(doors, {"Row"}) == set(), found_by(doors, {"Row"}))
    expect("a definition that reads a top-level path reaches what it joins",
           "crates" in (found_by(pathed, {"check"}) or set()), found_by(pathed, {"check"}))
    expect("an importer that reads a joined path itself reaches it",
           "crates/Cargo.lock" in (found_by(pathed, {"LOCK"}) or set()), found_by(pathed, {"LOCK"}))
    for shape in ('ROOT = find_root()\n', 'ROOT = Path(".")\nROOT = Path("..")\n',
                  'ROOT = Path(".")\nPath = str\n', 'from paths import Path as P\nROOT = P(".")\n',
                  'ROOT = Path(".") / NAME\n'):
        joined = 'from pathlib import Path\n\n' + shape + 'CRATES = ROOT / "crates"\n\n\ndef parse(text):\n    return text\n'
        # Red if a name that may hold another object than a path of pathlib (an unknown call, a
        # name bound twice, a class not pathlib's, a `/` of a name) has its join wait for a reader.
        expect(f"a join of a name that may be no path of pathlib is read by every import ({shape.splitlines()[-1]!r})",
               "crates" in (found_by(joined, {"parse"}) or set()), found_by(joined, {"parse"}))
    program = ('import argparse\nfrom pathlib import Path\n\nROOT = Path(__file__).resolve().parents[2]\n'
               'CRATES = ROOT / "crates"\n\n\ndef selftest():\n    return 0\n\n\ndef check():\n'
               '    return sorted(CRATES.iterdir())\n\n\ndef main():\n    ap = argparse.ArgumentParser()\n'
               '    ap.add_argument("--check", action="store_true")\n'
               '    ap.add_argument("--selftest", action="store_true")\n    args = ap.parse_args()\n'
               '    if args.check:\n        return check()\n    return selftest()\n\n\n'
               'if __name__ == "__main__":\n    raise SystemExit(main())\n')
    # Red if `_py_reached` reads a run's top-level path where it is bound, not where it is read: a
    # selftest that joins the root with crates/ and never reads the join would read every crate.
    expect("a run reads a top-level path only in a mode that reads its name",
           found_by(program, given={"selftest"}) is not None and "crates" not in found_by(program, given={"selftest"})
           and "crates" in (found_by(program, given={"check"}) or set()),
           (found_by(program, given={"selftest"}), found_by(program, given={"check"})))
    computed_name = program.replace("def selftest():\n    return 0\n", 'def selftest():\n    return __import__(NAME)\n')
    # Red if a run that may name a value by a computed name has the value wait for a reader (the
    # other such names, `globals()` and the rest of `_UNREAD_MODES`, leave the run unread).
    expect("a run that may name a value by a computed name reads every value",
           "crates" in (found_by(computed_name, given={"selftest"}) or set()), found_by(computed_name, given={"selftest"}))
    for shape in ('ROWS = load("scripts/run-ci.sh")\n',
                  'class Other(tuple):\n    pass\n\n\nROWS = Other(["scripts/run-ci.sh"])\n',
                  'frozenset = list\nROWS = frozenset({"scripts/run-ci.sh"})\n',
                  'ROWS = {KEY: "scripts/run-ci.sh"}\n',
                  'ROWS = {**BASE, "k": "scripts/run-ci.sh"}\n',
                  'ROWS = ("scripts/run-ci.sh", OTHER.attr)\n'):
        # Red if a value whose evaluation may run code of the tree (an unknown call, a class that
        # is no record, a rebound builtin, a hashed or unpacked name, an attribute) waits for a reader.
        expect(f"a top-level value that may run code is read by every import ({shape.splitlines()[-1]!r})",
               RUNCI in (read_by("import os\n\n" + shape + "\n\ndef parse(text):\n    return text\n", {"parse"}) or set()))
    # Red if `spelled` reads only identifiers: a call of a function whose name holds a `-` would
    # leave the closure.
    expect("a function whose name holds a - is followed",
           "a-b" in function_closure({"a": "a() { a-b x; }", "a-b": "a-b() { :; }"}, {"a"}))
    gated = ('import os\n\nX = 1\n\n\ndef selftest():\n    import costly\n    return costly.CASES\n\n\n'
             'def main():\n    return selftest()\n\n\nif __name__ == "__main__":\n    main()\n')
    expect("the __main__ guard and what only it calls are not run by an import",
           python_refs(gated, None, frozenset()).imports == ["os"]
           and python_refs(gated, None, frozenset({"main"})).uses.get("costly") == frozenset({"CASES"}))
    for shape in ('\n@register\ndef hidden():\n    return build()\n',
                  '\ndef table():\n    return globals()["build"]()\n',
                  '\ndef table():\n    subprocess.run([sys.executable, __file__, "--x"])\n',
                  '\ndef __getattr__(name):\n    return build\n'):
        reach = python_refs(helper + shape, None, frozenset({"table"}))
        # Red if a definition a decorator keeps, a name computed at run time, a module that runs
        # itself or one that answers any name is narrowed: the build would leave the key.
        expect(f"a module that can reach a definition by no name its code spells is read whole ({shape.split(chr(10))[1]!r})",
               reach is not None and ("build", None) in reach.cargo, reach and reach.cargo)
    importer = python_refs('import helper\nimport other as o\nimport pkg.sub\nfrom gate import a, b\nfrom star import *\n'
                           'helper.X\nhelper.build()\nkeep(o)\n')
    # Red if a module's uses stop being its attributes, or a use that cannot be read is narrowed.
    expect("an importer uses what it reads off a module, and every name of one it passes",
           importer is not None and importer.uses == {"helper": frozenset({"X", "build"}), "other": None, "pkg": None,
                                                      "gate": frozenset({"a", "b"}), "star": None}, importer and importer.uses)

    shell = parse_shell('#!/usr/bin/env bash\nf() {\n    cat <<EOF\n}\nEOF\n    echo "}" \'{\' ${x:-}}  # }\n}\n'
                        'g() { echo one; }\n# h() {\nh ()\n{\n    case "$1" in\n    a) echo "$(echo ")")" ;;\n    esac\n}\n'
                        'function k {\n    arr=(a # )\n    b)\n}\nrun_layer X layer_x || overall=1\nf\n')
    # Red if a heredoc's `}`, a quoted brace, a case pattern's `)` or a comment moves a boundary.
    expect("the reader finds each top-level function whole",
           sorted(shell.funcs) == ["f", "g", "h", "k"] and shell.funcs["g"] == "g() { echo one; }"
           and shell.funcs["f"] == 'f() {\n    cat <<EOF\n}\nEOF\n    echo "}" \'{\' ${x:-}}\n}', shell)
    expect("the code outside the functions keeps no comment and no dispatch line", shell.top.strip() == "f", shell.top)
    # Red if the quote after `$$` opens a `$"` string, which runs on to the text's next quote.
    expect("the process id opens no string", sorted(parse_shell('f() {\n    part="$d/.part.$$"\n}\ng() {\n    echo "x"\n}\n').funcs)
           == ["f", "g"])
    for bad, says in (('f() {\n    cat <<EOF\n    no end\n}\n', "heredoc"), ('f() {\n    echo "open\n}\n', 'a " is not closed'),
                      ('f() {\n    :\n', "a { is not closed"), ('f() (\n    :\n)\n', "is not a { } group"),
                      ('f() {\n    if true; then :; done\n}\n', "done closes no do")):
        try:
            parse_shell(bad)
        except ShellParseError as err:
            # Red if the reader stops refusing a text it cannot split, or stops saying why.
            expect(f"a text the reader cannot split is refused ({says})", says in str(err), err)
        else:
            raise AssertionError(f"lane_digest selftest: {bad!r} was split")

    opts = py_options(_READER_FIXTURE)
    expect("a script's store_true and one-value options are read",
           opts is not None and opts.flags == {"--read": "read", "--audit": "audit"} and opts.valued == {"--lane"}, opts)
    where = "scripts/lib/reader.py"
    # Red if a call site's words stop deciding the modes, or a site that may pass more is narrowed.
    # Red if two call sites' options are read as one run's: each site is a run of its own.
    for site, want in (('python3 scripts/lib/reader.py --read --lane "$1"\n', frozenset({frozenset({"read"})})),
                       ('out="$(python3 -I "$ROOT/scripts/lib/reader.py" --aud 2>&1)"\n',
                        frozenset({frozenset({"audit"})})),
                       ('scripts/lib/reader.py --lane x\n', frozenset({frozenset()})),
                       ('python3 scripts/lib/reader.py\npython3 scripts/lib/reader.py --read --audit\n',
                        frozenset({frozenset(), frozenset({"read", "audit"})})),
                       ('python3 scripts/lib/reader.py "$@"\n', None),
                       ('s=scripts/lib/reader.py\npython3 "$s" --audit\n', None),
                       ('python3 scripts/lib/reader.py -ra\n', None),
                       ('echo nothing runs it\n', None),
                       ('py=""\npick() {\n    py=python3\n    [[ -x /x ]] || py=python\n}\n'
                        '"$py" -I scripts/lib/reader.py --read\n', frozenset({frozenset({"read"})})),
                       ('py="$(command -v python3)"\n"${py}" scripts/lib/reader.py --audit\n',
                        frozenset({frozenset({"audit"})})),
                       ('"$PY" scripts/lib/reader.py --read\n', None),
                       ('py=python3\nread -r py\n"$py" scripts/lib/reader.py --read\n', None),
                       ('py=python3\n[[ -x /x ]] || py=bash\n"$py" scripts/lib/reader.py --read\n', None),
                       # Red if an array a line expands, every binding of it a literal list, is not
                       # read as each list it can be, or one bound otherwise is.
                       ('local -a a=()\n[[ -x /x ]] && a=(--audit)\npython3 scripts/lib/reader.py --lane x ${a[@]+"${a[@]}"}\n',
                        frozenset({frozenset(), frozenset({"audit"})})),
                       ('a=(--audit)\na+=(--read)\npython3 scripts/lib/reader.py "${a[@]}"\n', None),
                       ('a=("$x")\npython3 scripts/lib/reader.py "${a[@]}"\n', None)):
        got_modes = call_modes(site, where, opts)
        expect(f"the modes of {site.strip()!r}", got_modes == want, got_modes)
    # Red if each line that expands an array, or each script asked of the text, reads the array's
    # bindings again: each reading is one of the whole text.
    expanding = "a=(--audit)\n" + 'python3 scripts/lib/reader.py "${a[@]}"\n' * 3 + 'echo "${a[@]}"\n'
    misses = _array_lists.cache_info().misses
    got_modes = [call_modes(expanding, p, opts) for p in (where, "scripts/lib/other.py")]
    expect("an array of a text is read once, whatever lines expand it and whatever script is asked",
           got_modes == [frozenset({frozenset({"audit"})}), None]
           and _array_lists.cache_info().misses == misses + 1,
           (got_modes, _array_lists.cache_info().misses - misses))
    expect("a script whose options cannot be read runs in every mode", call_modes("python3 x.py --audit\n", "x.py", None) is None)
    # Red if an interpreter a variable holds is not read off its bindings in the whole file: a
    # function of a library that runs a script through it would read every mode of the script.
    expect("an interpreter variable is read off the file the function is in",
           call_modes('    "$py" -I scripts/lib/reader.py --read\n', where, opts,
                      'py=python3\nf() {\n    "$py" -I scripts/lib/reader.py --read\n}\n')
           == frozenset({frozenset({"read"})})
           and call_modes('    "$py" -I scripts/lib/reader.py --read\n', where, opts) is None)
    storing = ('import argparse\n\n\ndef main():\n    ap = argparse.ArgumentParser()\n'
               '    ap.add_argument("--check", action="store_true")\n    ap.add_argument("--decl")\n'
               '    sub = ap.add_subparsers(dest="command")\n    p_ensure = sub.add_parser("ensure", help="h")\n'
               '    p_ensure.add_argument("name")\n    p_key = sub.add_parser("key")\n    p_key.add_argument("name")\n'
               '    p_key.add_argument("--long", action="store_true")\n    args = ap.parse_args()\n    if args.check:\n'
               '        print("docs/check.md")\n        return\n    if args.command == "ensure":\n'
               '        print("docs/ensure.md")\n    if args.command == "key":\n        print("docs/key.md" if args.long else "")\n\n\nmain()\n')
    stored = py_options(storing)
    expect("a subcommand whose parser sets no dest a run is decided by closes its line, one that does not does not",
           stored is not None and stored.commands == {"ensure"}, stored)
    ensured = frozenset({frozenset({_WORD_DEST + "ensure"})})
    # Red if a computed word after a closing subcommand is read as one that may be any option, or if one before it,
    # or after a subcommand that takes a deciding option, is not.
    for site, want in (('python3 scripts/lib/reader.py ensure "$1"\n', ensured),
                       ('python3 scripts/lib/reader.py --decl x ensure "$1" "$@"\n', ensured),
                       ('python3 scripts/lib/reader.py ensure --check\n', ensured),
                       ('python3 scripts/lib/reader.py "$x" ensure a\n', None),
                       ('python3 scripts/lib/reader.py --decl "$x" ensure a\n', None),
                       ('python3 scripts/lib/reader.py key "$1"\n', None)):
        got_modes = call_modes(site, where, stored)
        expect(f"the modes of a subcommand's {site.strip()!r}", got_modes == want, got_modes)
    ensured_refs = python_runs_refs(storing, ensured)
    expect("a run of a closing subcommand reaches its own branch alone",
           ensured_refs is not None and [f for f, _ in ensured_refs.found] == ["docs/ensure.md"], ensured_refs)
    # Red if a parser whose arguments are not all on the text beside it closes a line.
    for how, changed in {
            "an option of the parser a function adds": storing.replace("    args =", "    more(p_ensure)\n    args ="),
            "a group of options": storing.replace("    args =", "    p_ensure.add_argument_group().add_argument('-x')\n    args ="),
            "a positional before the subcommand": storing.replace('"--decl"', '"decl"'),
            "an option that takes a word or none": storing.replace('"--decl"', '"--decl", nargs="?"'),
            "a test of the words themselves": storing.replace("    if args.check", '    if "--x" in sys.argv:\n        pass\n'
                                                              "    if args.check").replace("import argparse", "import argparse\nimport sys"),
            "a parser a name is given twice": storing.replace("    args =", "    p_ensure = p_key\n    args ="),
            "a parser given another's arguments": storing.replace('"ensure", help="h"', '"ensure", parents=[ap]')}.items():
        opened = py_options(changed)
        expect(f"{how} leaves every subcommand open", opened is not None and not opened.commands, opened)

    moding = ('#!/usr/bin/env bash\n# lane-digest: outside X -- why\nhelp() {\n    echo "$1"\n}\ncase "${1:-}" in\n'
              '    build)\n        [[ -n "${2:-}" ]] || help\n        make_it "$2" "${3:-all}"\n'
              '        case "$2" in\n            (one|two) cat few.txt ;;\n            t*) cat glob.txt ;;\n'
              '            *) cat rest.txt ;;\n        esac\n        ;;\n    list) cat list.txt ;;\n'
              '    "$y") cat computed.txt ;;\n    *) cat other.txt ;;\nesac | sort\n')

    def run_reads(words: tuple[str, ...], text: str = moding) -> list[str]:
        return sorted(re.findall(r"cat (\w+)\.txt", run_with(text, words)))
    # Red if a run given its words reads an arm another word takes, or leaves out one its word may take.
    for words, want in ((("build", "one"), ["few"]), (("build", "three"), ["glob"]), (("build", "x"), ["rest"]),
                        (("list",), ["list"]), (("z",), ["computed", "other"]), ((), ["computed", "other"])):
        expect(f"a script run with {words!r} is read for the arms they take", run_reads(words) == want, run_reads(words))
    built = run_with(moding, ("build", "one"))
    expect("the words a script is given are put in its own code and not in its functions'",
           'make_it "one" "all"' in built and 'echo "$1"' in built and "# lane-digest: outside X -- why\n" in built
           and parse_shell(built).funcs.keys() == {"help"}, built)
    every_arm = ["computed", "few", "glob", "list", "other", "rest"]
    # Red if a script whose words are not what its call gives is read as if they were.
    for how, text in {"moves its words": moding.replace("case \"${1:-}\"", "shift\ncase \"${1:-}\""),
                      "does not split": moding + "fi\n",
                      "defines a function in a command": moding + "if true; then\n    f() {\n        :\n    }\nfi\n",
                      "runs one arm into the next": moding.replace("cat list.txt ;;", "cat list.txt ;&")}.items():
        got_reads = run_reads(("build", "one"), text)
        # The inner `case` stands in an arm of the one that is not split, and is.
        want = [w for w in every_arm if how != "runs one arm into the next" or w not in ("glob", "rest")]
        expect(f"a script that {how} is read as written", got_reads == want, got_reads)
    expect("a script given a word that is no literal is read as written", run_with(moding, ("$x",)) == moding)

    # A directory a program puts on `sys.path` is one its imports are looked for in, and is not read.
    def beside(put: str, more: str = "", base: str = "tools/bench") -> tuple[list[str], list[str]]:
        text = ("import sys\nfrom pathlib import Path\nimport os\n\nHERE = Path(__file__).resolve().parent\nROOT = HERE.parents[1]\n"
                f'LIB = ROOT / "tools" / "lib"\n{put}\nimport aid\n{more}\naid.go()\n')
        named = names_in(text, base, searched_tree, frozenset({"tools", "tools/lib", "tools/bench"}), "python",
                         used=frozenset())
        return sorted(named.imported), sorted(named.dirs)
    searched_tree = lane_graph.MemoryTree({"tools/lib/aid.py": "", "tools/lib/other.py": "", "tools/bench/run.py": ""}, {})
    # Red if the directory is keyed whole, or if the module found there is not keyed at all.
    for put in ('sys.path.insert(0, str(ROOT / "tools" / "lib"))', "sys.path.insert(0, str(LIB))",
                'sys.path.append(str(HERE.parent / "lib"))',
                'sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "lib"))'):
        expect(f"{put!r} is searched for what the text imports and not read", beside(put) == (["tools/lib/aid.py"], []), beside(put))
    # Red if a use of the directory beside the search is lost with it, or a path the text does not say from its own
    # place passes as one searched.
    for how, got_names in {"listed as well": beside("sys.path.insert(0, str(LIB))", "print(sorted(LIB.glob('*')))"),
                           "bound twice": beside("LIB = os.environ['X'] or LIB\nsys.path.insert(0, str(LIB))"),
                           "under a name of the run": beside('sys.path.insert(0, str(Path(os.environ["X"]) / "tools" / "lib"))'),
                           "given to another list": beside('NOTED = []\nNOTED.insert(0, str(LIB))\nos.listdir(NOTED[0])')}.items():
        expect(f"a directory {how} is still read whole", got_names[1] == ["tools/lib"], got_names)

    runci_reads = [f for f, _ in python_refs(_READER_FIXTURE).found if f == RUNCI]
    narrowed = python_refs(_READER_FIXTURE, frozenset({"read"}))
    # Red if `_py_reached` enters the body of a flag no call site passes, or leaves out one it does.
    expect("a mode leaves out the branch only another flag enters",
           runci_reads == [RUNCI] and narrowed is not None and not any(f == RUNCI for f, _ in narrowed.found), narrowed)
    expect("the mode that passes the flag reaches it",
           any(f == RUNCI for f, _ in python_refs(_READER_FIXTURE, frozenset({"read", "audit"})).found))
    respawn = _READER_FIXTURE.replace("    return 0\n", '    subprocess.run([sys.executable, __file__, "--audit"])\n    return 0\n')
    expect("a script that runs itself with a flag reaches that flag's branch",
           respawn != _READER_FIXTURE and any(f == RUNCI for f, _ in python_refs(respawn, frozenset({"read"})).found))
    own_list = _READER_FIXTURE.replace("import argparse\n", "import argparse\nimport sys\n").replace(
        "args = ap.parse_args()", "args = ap.parse_args(sys.argv[1:])")
    # Red if a parse handed the words after the script's name is not read as its own command line.
    expect("a script that parses the words after its name decides its options as one that parses its own",
           own_list.count("sys") == 2 and py_options(own_list) == py_options(_READER_FIXTURE)
           and not any(f == RUNCI for f, _ in python_refs(own_list, frozenset({"read"})).found))
    # Red if a parse handed its list by a parameter is read where a caller can hand it one made
    # elsewhere, or a mode no such caller is reached in is not read alone. The table is the one
    # the Rust port's test reads, so the two readers are held to one answer.
    seams = json.loads((_SELF.parent / "lane_digest_argv_seams.json").read_text(encoding="utf-8"))
    for case in seams["cases"]:
        text = seams["base"]
        for old, new in case["edit"]:
            expect(f"the edit of {case['case']!r} finds its text once", text.count(old) == 1, old)
            text = text.replace(old, new)
        refs = python_refs(text, frozenset(case["given"]))
        got_reads = None if refs is None else sorted({f for f, _ in refs.found})
        got_options = py_options(text) is not None
        expect(case["case"], (got_options, got_reads) == (case["options"], case["reads"]), (got_options, got_reads))
    expect("the seam table holds a case of each answer",
           {c["options"] for c in seams["cases"]} == {True, False} and len(seams["cases"]) >= 10, len(seams["cases"]))
    # Red if a part of a lane parted by its leg ledger reads the other parts' legs (every gate of
    # the lane would rerun on any change), or stops reading its own. The fixture's lane G becomes
    # C0, the lane `runci_plan.LEG_PARTED` names, with two legs that read different inputs.
    ledger_runci = _RUNCI_FIXTURE.replace(
        'layer_g_gate() {\n    python3 scripts/lib/gate.py || return 1\n',
        'layer_g_gate() {\n    _runci_legs_open C0 "${WZ_C0_PART:-}" || return 1\n'
        '    _runci_leg one -- python3 scripts/lib/gate.py\n'
        '    _runci_leg two -- \\\n        python3 scripts/lib/build.py\n'
        '    _runci_legs_close\n').replace("run_layer G layer_g_gate", "run_layer C0 layer_g_gate")
    ledger_files = {**FIXTURE, RUNCI: ledger_runci,
                    lane_decl.DECL_PATH: _DECL_FIXTURE.replace('id = "G"', 'id = "C0"'),
                    WORKFLOWS[0]: _CI_FIXTURE.replace("--layer G", "--layer C0")}
    expect("the ledger fixture renames lane G and parts it",
           "run_layer C0 layer_g_gate" in ledger_runci and "_runci_leg two" in ledger_runci
           and "C0" in runci_plan.LEG_PARTED)
    with Fixture() as fx2:
        plain = fx2.commit(ledger_files, lane_graph.FIXTURE_LINKS)
        table = fx2.commit({"deploy/table.json": '{"moved": 1}\n'}, None)
        core = fx2.commit({"crates/core/src/inner.rs": "pub fn i() { 3; }\n"}, None)

        def dd(rev: str, lane: str) -> str:
            return digest(fx2.root, rev, lane, env_reader=reader)

        got = [dd(plain, "C0:one") != dd(table, "C0:one"), dd(plain, "C0:two") == dd(table, "C0:two"),
               dd(table, "C0:two") != dd(core, "C0:two"), dd(table, "C0:one") == dd(core, "C0:one")]
        expect("a part's key holds its own legs' inputs and no other part's", all(got), got)
        try:
            digest(fx2.root, plain, "C0:three", env_reader=reader)
            refused = False
        except DigestError:
            refused = True
        expect("a part the ledger does not have has no digest", refused)
    # Red if a part of a test lane parted by its leg ledger reads the crate another leg tests (every
    # test of the lane would rerun on a change only one leg can see), or stops reading its own. The
    # fixture's lane C becomes C1ay, a test lane `runci_plan.LEG_PARTED` names, with a leg that
    # tests each of two crates neither of which depends on the other.
    test_runci = _RUNCI_FIXTURE.replace(
        'layer_c_app() {\n    _fixture_helper\n    (cd crates && cargo test -p app) || return 1\n',
        'layer_c_app() {\n    _runci_legs_open C1ay "${WZ_C1AY_PART:-}" "${WZ_C1AY_PART_LEGS:-}" || return 1\n'
        '    _runci_leg leaf -- cargo test -p leaf --lib g\n'
        '    _runci_leg support -- \\\n        cargo test -p support --lib h\n'
        '    wz_test_args leaf t\n'
        '    _runci_leg leaf-file -- cargo test -p leaf "${WZ_TEST_ARGS[@]}" --quiet\n'
        '    _c1ay_cargo() {\n        (cd crates && cargo "$@")\n    }\n'
        '    _runci_leg app-build -- _c1ay_cargo build -p app\n'
        '    _runci_leg app-test -- cargo test -p app --lib\n'
        '    _runci_legs_close\n').replace("run_layer C layer_c_app", "run_layer C1ay layer_c_app")
    test_files = {**FIXTURE, RUNCI: test_runci,
                  "crates/leaf/tests/t.rs": "#[test]\nfn t0() {}\n", "crates/leaf/tests/u.rs": "#[test]\nfn u() {}\n",
                  lane_decl.DECL_PATH: _DECL_FIXTURE.replace('id = "C"', 'id = "C1ay"'),
                  WORKFLOWS[0]: _CI_FIXTURE.replace("--layer C\n", "--layer C1ay\n")}
    expect("the test ledger fixture renames lane C and parts it by its legs",
           "run_layer C1ay layer_c_app" in test_runci and "_runci_leg support" in test_runci
           and "--layer C1ay\n" in test_files[WORKFLOWS[0]] and "C1ay" in runci_plan.LEG_PARTED)
    with Fixture() as fx3:
        base = fx3.commit(test_files, lane_graph.FIXTURE_LINKS)
        leaf = fx3.commit({"crates/leaf/src/lib.rs": "pub fn g() { 1; }\n"}, None)
        support = fx3.commit({"crates/support/src/lib.rs": "pub fn h() { 2; }\n"}, None)

        def dt(rev: str, lane: str) -> str:
            return digest(fx3.root, rev, lane, env_reader=reader)

        got = [dt(base, "C1ay:leaf") != dt(leaf, "C1ay:leaf"), dt(leaf, "C1ay:leaf") == dt(support, "C1ay:leaf"),
               dt(base, "C1ay:support") == dt(leaf, "C1ay:support"),
               dt(leaf, "C1ay:support") != dt(support, "C1ay:support"),
               dt(leaf, "C1ay") != dt(support, "C1ay")]
        expect("a test leg's part keys its own crate and no other leg's", all(got), got)
        # Red if a leg that names its library alone is keyed by its package's tests too.
        tests_only = fx3.commit({"crates/leaf/tests/t.rs": "#[test]\nfn t() {}\n"}, None)
        expect("a leg of the library alone is not moved by its package's tests",
               dt(support, "C1ay:leaf") == dt(tests_only, "C1ay:leaf"))
        # Red if a leg that runs one test file through `wz_test_args` is not moved by that file, or
        # is moved by another test of its package.
        other_test = fx3.commit({"crates/leaf/tests/u.rs": "#[test]\nfn u() { 1; }\n"}, None)
        got = [dt(support, "C1ay:leaf-file") != dt(tests_only, "C1ay:leaf-file"),
               dt(tests_only, "C1ay:leaf-file") == dt(other_test, "C1ay:leaf-file")]
        expect("a leg of one test file keys that file and no other test of its package", all(got), got)
        # Red if a build that links no dev-dependency is keyed by its package's dev-dependencies, or
        # a test build of the same package is not (`_compiles_dev`, `lane_graph.Ask.dev`).
        got = [dt(leaf, "C1ay:app-build") == dt(support, "C1ay:app-build"),
               dt(leaf, "C1ay:app-test") != dt(support, "C1ay:app-test")]
        expect("a plain build is not moved by a dev-dependency, a test build is", all(got), got)
        # Red if a part whose leg does not call the lane's wrapper of cargo reads the wrapper's
        # forward as a call it cannot read: every such part would be opaque, and so always selected.
        parts_opaque = {p: record(fx3.root, base, f"C1ay:{p}")["opaque"] for p in ("leaf", "support", "app-build")}
        expect("a part whose leg calls no wrapper of cargo is read, and the one that calls it builds through it",
               not any(parts_opaque.values())
               and dt(leaf, "C1ay:app-build") != dt(fx3.commit({"crates/app/src/main.rs": "fn main() { }\n"}, None),
                                                    "C1ay:app-build"), parts_opaque)
    # Red if a function no text spells is read as one that may run, or one a string spells, a word
    # that glues an expansion onto it or a program's own space may call is read as one that cannot.
    held = 'f() {\n    w() {\n        cargo "$@"\n    }\n    echo hi\n}\n'
    spaces_of = {"none": ([held], False), "string": ([held, 'g() {\n    x="w"\n    "$x" build\n}\n'], False),
                 "glued": ([held, 'g() {\n    "${p}w" build\n}\n'], False), "program": ([held], True)}
    called_of = {}
    for what, (texts, program) in spaces_of.items():
        space_x = _Space(program=program)
        space_x.texts = texts
        called_of[what] = _may_call(space_x, "w")
    expect("a function no text may call is none, one spelled, glued onto or in a program may be called",
           called_of == {"none": False, "string": True, "glued": True, "program": True}, called_of)
    # Red if a call's targets are read as fewer than it compiles: a word that may expand to any
    # (`--all-targets`) must leave them unread, a value of a flag that names none must not.
    for sub, words, want in [
            ("test", "-p x --lib --quiet", {"lib"}),
            ("test", "-p x --test it name -- --exact --lib", {"test:it"}),
            ("test", '-p x --features "$F" --manifest-path=$M --lib', {"lib"}),
            ("test", '-p x "${ARGS[@]}"', None),
            ("test", "-p x --test 'a*'", None),
            ("test", "--test=it --example ex", {"test:it", "example:ex"}),
            ("test", "-p x name", {"lib", "bins", "tests", "examples"}),
            ("clippy", "-p x --all-targets -- -D warnings", None),
            ("clippy", "-p x -- -D warnings", {"lib", "bins"}),
            ("clippy", "-p x --tests", {"tests"}),
            ("fmt", "--all", None)]:
        got_targets = _targets_of(sub, words)
        expect(f"cargo {sub} {words} compiles {want}",
               got_targets == (None if want is None else frozenset(want)), got_targets)
    # Red if the arrays `wz_test_args` sets are read as a file another statement named (a leg would
    # be keyed by the wrong test), or as one when they may hold another (a conditional statement,
    # one of another crate, one whose words are not literal), or are not read at all.
    arrays = cargo_calls(
        "wz_test_args leaf t\n"
        "_runci_leg a -- cargo test -p leaf \"${WZ_TEST_ARGS[@]}\" --quiet\n"
        "_runci_leg b -- cargo clippy -p leaf \"${WZ_TEST_TARGET[@]}\" -- -D warnings\n"
        "wz_test_args leaf u\n"
        "cargo test -p leaf \"${WZ_TEST_ARGS[@]}\"\n"
        "if [[ -n \"$x\" ]]; then\n    wz_test_args leaf v\nfi\n"
        "cargo test -p leaf \"${WZ_TEST_ARGS[@]}\"\n"
        "wz_test_args leaf w\ncargo test -p other \"${WZ_TEST_ARGS[@]}\"\n"
        "wz_test_args leaf \"$s\"\ncargo test -p leaf \"${WZ_TEST_ARGS[@]}\"\n"
        "wz_test_args leaf y\ncargo test -p leaf --lib\n")
    want_arrays = [{"testfile:t"}, {"testfile:t"}, {"testfile:u"}, {"testfile:u", "testfile:v"}, None, None,
                   {"lib"}]
    got_arrays = [None if c.targets is None else set(c.targets) for c in arrays]
    expect("the arrays of wz_test_args name the file the statements before the call may have set",
           got_arrays == want_arrays, got_arrays)
    for held, want in [(("t",), {"testfile:t"}), (("t", "u"), {"testfile:t", "testfile:u"}), (None, None)]:
        got_targets = _targets_of("test", '-p x "${WZ_TEST_ARGS[@]}"', held)
        expect(f"the arrays holding {held} compile {want}",
               got_targets == (None if want is None else frozenset(want)), got_targets)
    # Red if a call that may link its packages' dev-dependencies is read as one that does not: a
    # test or bench build, a test, example or bench target, a test profile or one not read, every
    # target, a subcommand without a default set.
    for sub, words, want in [("build", "-p x", False), ("check", "-p x --lib --release", False),
                             ("clippy", "-p x --profile=dev -- --profile test", False), ("doc", "-p x", False),
                             ("run", "-p x --bin b", False), ("test", "-p x --lib", True), ("bench", "-p x", True),
                             ("check", "-p x --tests", True), ("build", "-p x --example e", True),
                             ("check", "-p x --profile test", True), ("check", '-p x --profile "$P"', True),
                             ("clippy", "-p x --all-targets", True), ("rustc", "-p x --lib", True),
                             ("test", '-p x "${WZ_TEST_ARGS[@]}"', True)]:
        got_dev = _compiles_dev(sub, words, _targets_of(sub, words))
        expect(f"cargo {sub} {words} links dev-dependencies: {want}", got_dev == want, got_dev)
    expect("a call carries what it links into its ask",
           [c.ask().dev for c in cargo_calls("cargo build -p x\ncargo test -p x --lib\n")] == [False, True])
    # Red if a part of a lane parted by what it reads (`runci_plan.INPUT_PARTED`) reads a source of
    # its crate that no link the feature can break is in (every part would rerun on any change of
    # the crate), or stops reading one that is: a source that takes a link to an item the feature
    # gates, or a package outside the crate's closure. The fixture's lane W, which builds the whole
    # workspace, becomes C1bzr; its part `core.f` reads `a.rs`, which gates an item on `f`.
    parted_files = {**FIXTURE,
                    RUNCI: _RUNCI_FIXTURE.replace("run_layer W layer_w_workspace", "run_layer C1bzr layer_w_workspace"),
                    lane_decl.DECL_PATH: _DECL_FIXTURE.replace('id = "W"', 'id = "C1bzr"'),
                    WORKFLOWS[0]: _CI_FIXTURE.replace("--layer W", "--layer C1bzr"),
                    "crates/core/src/lib.rs": "pub mod a;\npub mod b;\n",
                    "crates/core/src/a.rs": '#[cfg(feature = "f")]\npub fn gated() {}\n',
                    "crates/core/src/b.rs": "pub fn plain() {}\n"}
    expect("the parted fixture renames lane W and C1bzr is parted by what it reads",
           "run_layer C1bzr layer_w_workspace" in parted_files[RUNCI] and "C1bzr" in runci_plan.INPUT_PARTED)
    with Fixture() as fx4:
        start = fx4.commit(parted_files, lane_graph.FIXTURE_LINKS)
        plain_b = fx4.commit({"crates/core/src/b.rs": "pub fn plain() { 1; }\n"}, None)
        linking_b = fx4.commit({"crates/core/src/b.rs": "/// See [`crate::a::gated`].\npub fn plain() { 1; }\n"}, None)
        app = fx4.commit({"crates/app/src/main.rs": "fn main() { 2; }\n"}, None)
        gating = fx4.commit({"crates/core/src/a.rs": '#[cfg(feature = "f")]\npub fn gated() { 3; }\n'}, None)

        def dp(rev: str, unit: str) -> str:
            return digest(fx4.root, rev, unit, env_reader=reader)

        got = {
            "a source with no link the feature can break moves the lane and not the part":
                dp(start, "C1bzr") != dp(plain_b, "C1bzr") and dp(start, "C1bzr:core.f") == dp(plain_b, "C1bzr:core.f"),
            "a link added to an item the feature gates moves the part":
                dp(plain_b, "C1bzr:core.f") != dp(linking_b, "C1bzr:core.f"),
            "a package outside the crate's closure moves no part of the crate":
                dp(linking_b, "C1bzr:core.f") == dp(app, "C1bzr:core.f"),
            "the source that gates the item moves the part": dp(app, "C1bzr:core.f") != dp(gating, "C1bzr:core.f"),
            "another feature's part does not read that source": dp(app, "C1bzr:core.g") == dp(gating, "C1bzr:core.g"),
        }
        expect("a part reads what its feature can break and nothing else", all(got.values()),
               [name for name, held in got.items() if not held])
        for bad in ("core", "nope.f"):
            try:
                dp(start, f"C1bzr:{bad}")
                refused = False
            except DigestError:
                refused = True
            expect(f"a part that is no <crate>.<feature> of a member has no digest ({bad})", refused)
    # The table of budgets is read by every tool, each for its own rows. The rows a unit's tools do not
    # have move it nowhere; its own, a module's it imports and a text that is no table do.
    holder8 = ("import pathlib\nTABLE = \"tool_budgets.toml\"\n\n\ndef read_table(path):\n    return path.read_text()\n\n\n"
               "def hold(script):\n    read_table(pathlib.Path(script).with_name(TABLE))\n")
    tool8 = "import pathlib, sys\nsys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))\nimport aid\nimport tool_memory\n\ntool_memory.hold(__file__)\naid.go()\n"

    def budget8(**mb: int) -> str:
        return tool_memory.render(("# budgets",), [tool_memory.Budget(f"{name}.py", held, "local")
                                                   for name, held in sorted(mb.items())])

    with Fixture() as fx8:
        tooled = {**parted_files, TOOL_HOLDER: holder8, "scripts/lib/a_tool.py": tool8, "scripts/lib/aid.py": "def go():\n    pass\n",
                  "scripts/lib/zz_tool.py": tool8, TOOL_TABLE: budget8(a_tool=8, aid=8, zz_tool=8),
                  RUNCI: parted_files[RUNCI].replace("layer_w_workspace() {\n",
                                                     "layer_w_workspace() {\n    python3 scripts/lib/a_tool.py\n")}
        at8 = fx8.commit(tooled, lane_graph.FIXTURE_LINKS)
        changes8 = {"another tool's row": budget8(a_tool=8, aid=8, zz_tool=9),
                    "a new tool's row": budget8(a_tool=8, aid=8, bb=8, zz_tool=8),
                    "its tool's row": budget8(a_tool=9, aid=8, zz_tool=8),
                    "its module's row": budget8(a_tool=8, aid=9, zz_tool=8),
                    "no table": budget8(a_tool=8, aid=8, zz_tool=8) + "x\n"}

        def moved8(base: str) -> dict[str, tuple]:
            """{the change: (whether each unit's digest moves, whether what `told` says of any is not that)}."""
            said = {}
            for what, text in changes8.items():
                head = fx8.commit({TOOL_TABLE: text}, None)
                differ = [digest(fx8.root, base, u, env_reader=reader) != digest(fx8.root, head, u, env_reader=reader)
                          for u in ("C1bzr", "C1bzr:core.f")]
                wrong = [u for u, d in zip(("C1bzr", "C1bzr:core.f"), differ) if told(fx8.root, base, head, u) not in (None, d)]
                said[what] = (differ, wrong)
                fx8.commit({TOOL_TABLE: tooled[TOOL_TABLE]}, None)
            return said

        still, moves = ([False, False], []), ([True, True], [])
        rows8 = moved8(at8)
        expect("a unit reads of the table of budgets the rows of the tools it runs and imports",
               rows8 == {"another tool's row": still, "a new tool's row": still, "its tool's row": moves,
                         "its module's row": moves, "no table": moves}, rows8)
        # Red if a unit is listed by its tools' rows where a script of it reads the others' too.
        reads_all = fx8.commit({"scripts/lib/a_tool.py": tool8 + "tool_memory.read_table(tool_memory.TABLE)\n"}, None)
        whole8 = moved8(reads_all)
        expect("a unit whose tool reads the table by itself reads it whole",
               all(said == moves for said in whole8.values()), whole8)
    with Fixture() as fx9:
        named9 = {**FIXTURE, "crates/core/src/b.rs": 'pub fn b() {}\n#[cfg(test)]\nmod t {\n'
                                                     '    const T: &str = include_str!("../../../captures/far.txt");\n}\n',
                  "captures/far.txt": "f\n",
                  RUNCI: _RUNCI_FIXTURE.replace("layer_c_app() {\n", "layer_c_app() {\n    cat crates/core/src/b.rs\n")}
        at9 = fx9.commit(named9, lane_graph.FIXTURE_LINKS)
        got9 = {u: {row[0]: row[2] for row in record(fx9.root, at9, u, env_reader=reader)["inputs"]["files"]}
                for u in ("C", "W")}
        blob9 = GitTree(fx9.root, at9).entries["crates/core/src/b.rs"].oid
        # Red if a dependency's source a lane names is listed without its test-only items, or if what
        # those name is read by a lane that does not run them; the lane that does reads it.
        expect("a dependency's source the lane names is held whole, and its tests' reads are not followed",
               got9["C"].get("crates/core/src/b.rs") == blob9
               and [("captures/far.txt" in got9[u]) for u in ("C", "W")] == [False, True],
               {u: [p for p in held if "core/src" in p or "captures" in p] for u, held in got9.items()})
    # Red if a part of a lane parted by member (`runci_plan.CRATE_PARTED`) stops reading a source of
    # its crate (a link written there would land unjudged), or reads a package outside the crate's
    # closure (every member would run on any change). The fixture's lane W becomes C1bz.
    member_files = {**parted_files,
                    RUNCI: _RUNCI_FIXTURE.replace("run_layer W layer_w_workspace", "run_layer C1bz layer_w_workspace"),
                    lane_decl.DECL_PATH: _DECL_FIXTURE.replace('id = "W"', 'id = "C1bz"'),
                    WORKFLOWS[0]: _CI_FIXTURE.replace("--layer W", "--layer C1bz")}
    expect("the member fixture renames lane W and C1bz is parted by member",
           "run_layer C1bz layer_w_workspace" in member_files[RUNCI]
           and "C1bz" in runci_plan.CRATE_PARTED and "C1bz" in runci_plan.INPUT_PARTED)
    with Fixture() as fx5:
        start = fx5.commit(member_files, lane_graph.FIXTURE_LINKS)
        plain_b = fx5.commit({"crates/core/src/b.rs": "pub fn plain() { 1; }\n"}, None)
        app = fx5.commit({"crates/app/src/main.rs": "fn main() { 2; }\n"}, None)

        def dm(rev: str, unit: str) -> str:
            return digest(fx5.root, rev, unit, env_reader=reader)

        # What a source names outside every package, by who names it: the lane's build of every
        # member reads all three, a part of one member its own and what the lane's text names.
        def outside_moves(fx: Fixture, runci: str, units: list[str], key: Callable[[str, str], str]) -> dict[str, list[str]]:
            """{who names it: the units a change of a file outside every package moves}, and of a gate
            the lane runs (`g`) and one it does not (`h`), whose ports are sources of a package; and of
            the rows of budgets of a tool the lane runs (`tool`) and one it does not (`other`), whose
            table `app`'s source names as well."""
            gates = GATE_PORTS.removesuffix("/src/gates")
            read = ('pub const READS: Reads = Reads {\n    graph: false,\n    paths: &[],\n    env: &[],\n'
                    '    outside: &[],\n};\n')
            texts = {"captures/app.txt": "a\n", "captures/core.txt": "c\n", "captures/lane.txt": "l\n",
                     "crates/app/src/main.rs": 'const A: &str = include_str!("../../../captures/app.txt");\n'
                                               f'const T: &str = include_str!("../../../{TOOL_TABLE}");\n'
                                               'fn main() {}\n',
                     "crates/core/src/b.rs": 'pub const C: &str = include_str!("../../../captures/core.txt");\n',
                     f"{gates}/Cargo.toml": '[package]\nname = "gates"\nversion = "0.1.0"\n\n[workspace]\n',
                     f"{gates}/Cargo.lock": 'version = 3\n\n[[package]]\nname = "gates"\nversion = "0.1.0"\n',
                     f"{gates}/src/main.rs": "fn main() {}\n", WZ_VERIFY: "true\n",
                     gate_port("g"): read, gate_port("h"): read,
                     TOOL_HOLDER: holder8, "scripts/lib/a_tool.py": tool8, "scripts/lib/aid.py": "def go():\n    pass\n",
                     TOOL_TABLE: budget8(a_tool=8, zz_tool=8),
                     RUNCI: runci.replace("layer_w_workspace() {\n", "layer_w_workspace() {\n    cat captures/lane.txt\n"
                                                                     "    bash scripts/wz-verify.sh g --check\n"
                                                                     "    python3 scripts/lib/a_tool.py\n")}
            named = fx.commit(texts, None)
            after = {who: fx.commit({**texts, path: text}, None) for who, path, text in (
                ("app", "captures/app.txt", "moved\n"), ("core", "captures/core.txt", "moved\n"),
                ("lane", "captures/lane.txt", "moved\n"), ("g", gate_port("g"), read + "// moved\n"),
                ("h", gate_port("h"), read + "// moved\n"), ("tool", TOOL_TABLE, budget8(a_tool=9, zz_tool=8)),
                ("other", TOOL_TABLE, budget8(a_tool=8, zz_tool=9)))}
            return {who: [u for u in units if key(named, u) != key(rev, u)] for who, rev in after.items()}

        moved = outside_moves(fx5, member_files[RUNCI], ["app", "core"], lambda rev, m: dm(rev, f"C1bz:{m}"))
        # Red if a part of one member reads what another member's source names (every part would run
        # on a change of it), or leaves out what its own closure or the lane's text names, or a gate
        # the lane runs.
        expect("a member's part reads what its closure or the lane names outside the packages, and no other member's",
               moved == {"app": ["app"], "core": ["app", "core"], "lane": ["app", "core"], "g": ["app", "core"], "h": [],
                         "tool": ["app", "core"], "other": ["app"]}, moved)
        got = {
            "a source of the crate that gates nothing moves the member's part":
                dm(start, "C1bz:core") != dm(plain_b, "C1bz:core"),
            "a package outside the crate's closure moves no part of the crate":
                dm(plain_b, "C1bz:core") == dm(app, "C1bz:core"),
        }
        expect("a member's part reads its crate's closure and nothing else", all(got.values()),
               [name for name, held in got.items() if not held])
        for bad in ("core.f", "nope"):
            try:
                dm(start, f"C1bz:{bad}")
                refused = False
            except DigestError:
                refused = True
            expect(f"a part that is no <crate> of a member has no digest ({bad})", refused)
    # Red if a unit of a lane parted by its builds (`runci_plan.VERIFY_PARTED`) stops reading what a
    # test build of its crate reads or the manifests its features are resolved from, or reads
    # another unit's crate or a dependency's tests (a change there would take every unit's
    # verdict); or if a leg of programs stops reading the packages the lane declares. The
    # fixture's lane W becomes Vasan, declaring `core`.
    verify_files = {**parted_files,
                    RUNCI: _RUNCI_FIXTURE.replace("run_layer W layer_w_workspace", "run_layer Vasan layer_w_workspace"),
                    lane_decl.DECL_PATH: _DECL_FIXTURE.replace(
                        'id = "W"\n', 'id = "Vasan"\npackages = ["crates:core"]\n'),
                    WORKFLOWS[0]: _CI_FIXTURE.replace("--layer W", "--layer Vasan"),
                    "crates/core/tests/t.rs": "#[test]\nfn t() {}\n"}
    expect("the verification fixture renames lane W, declares core and Vasan is parted by its builds",
           "run_layer Vasan layer_w_workspace" in verify_files[RUNCI]
           and 'packages = ["crates:core"]' in verify_files[lane_decl.DECL_PATH]
           and "Vasan" in runci_plan.VERIFY_PARTED and "Vasan" in runci_plan.INPUT_PARTED)
    with Fixture() as fx5b:
        start = fx5b.commit(verify_files, lane_graph.FIXTURE_LINKS)
        core = fx5b.commit({"crates/core/src/b.rs": "pub fn plain() { 1; }\n"}, None)
        tests = fx5b.commit({"crates/core/tests/t.rs": "#[test]\nfn t() { 1; }\n"}, None)
        app = fx5b.commit({"crates/app/src/main.rs": "fn main() { 2; }\n"}, None)
        manifest = fx5b.commit({"crates/app/Cargo.toml": verify_files["crates/app/Cargo.toml"] + "\n[features]\nx = []\n"},
                               None)

        def dv(rev: str, unit: str) -> str:
            return digest(fx5b.root, rev, f"Vasan:{unit}", env_reader=reader)

        got = {
            "a source of the crate moves its unit": dv(start, "u.core") != dv(core, "u.core"),
            "a dependency's source moves the unit of the crate over it": dv(start, "u.app") != dv(core, "u.app"),
            "a declared package's source moves a leg": dv(start, "programs") != dv(core, "programs"),
            "a test of the crate moves its unit": dv(core, "u.core") != dv(tests, "u.core"),
            "a dependency's test does not move the unit over it": dv(core, "u.app") == dv(tests, "u.app"),
            "a source of another unit's crate moves neither": dv(tests, "u.core") == dv(app, "u.core")
            and dv(tests, "programs") == dv(app, "programs"),
            "and it moves its own": dv(tests, "u.app") != dv(app, "u.app"),
            "a manifest moves every part": all(dv(app, p) != dv(manifest, p) for p in ("u.core", "u.app", "programs")),
        }
        expect("a unit reads a test build of its crate and the manifests, a leg the declared packages",
               all(got.values()), [name for name, held in got.items() if not held])
        # Red if a unit reads what another unit's crate names outside the packages, or leaves out
        # what its own closure or the lane's text names there.
        units5 = ["u.app", "u.core", "programs"]
        held5 = outside_moves(fx5b, verify_files[RUNCI], units5, dv)
        expect("a unit reads what its build or the lane names outside the packages, and no other unit's",
               held5 == {"app": ["u.app"], "core": units5, "lane": units5, "g": units5, "h": [], "tool": units5,
                         "other": ["u.app"]}, held5)
        for bad in ("u.nope", ".core", "u."):
            try:
                dv(start, bad)
                refused = False
            except DigestError:
                refused = True
            expect(f"a part whose crate is no member has no digest ({bad})", refused)
        bare = fx5b.commit({lane_decl.DECL_PATH: _DECL_FIXTURE.replace('id = "W"', 'id = "Vasan"')}, None)
        try:
            dv(bare, "programs")
            refused = False
        except DigestError:
            refused = True
        expect("a leg of a lane that declares no package has no digest", refused)
    # Red if a unit of a lane parted by a product (`runci_plan.PRODUCT_PARTED`) reads a model its
    # judge does not say it reads (every unit would run on any model's change), stops reading one
    # it does, or holds still when its own line of the product moves; or if the lane is not listed
    # from its product. The fixture's lane W becomes FM, whose models are two modules, B extending A.
    formal_files = {**parted_files,
                    RUNCI: _RUNCI_FIXTURE.replace("run_layer W layer_w_workspace", "run_layer FM layer_w_workspace")
                    .replace("layer_w_workspace() {\n", 'layer_w_workspace() {\n    local part="${WZ_FM_PART:-}"\n'),
                    lane_decl.DECL_PATH: _DECL_FIXTURE.replace(
                        'id = "W"\nfn = "layer_w_workspace"\nclass = "E"\n',
                        'id = "FM"\nfn = "layer_w_workspace"\nclass = "E"\ndecl = ["docs/formal/**"]\n'
                        'resources = { parallelism = 8, mem_gb = 8 }\n'),
                    WORKFLOWS[0]: _CI_FIXTURE.replace("--layer W", "--layer FM"),
                    "docs/formal/models.json": "{}\n", "docs/formal/A.tla": "a\n", "docs/formal/A.cfg": "a\n",
                    "docs/formal/B.tla": "b\n", "docs/formal/B.cfg": "b\n", "docs/formal/README.md": "r\n"}
    expect("the formal fixture renames lane W and FM is parted by a product",
           'decl = ["docs/formal/**"]' in formal_files[lane_decl.DECL_PATH] and "FM" in runci_plan.PRODUCT_PARTED
           and "FM" in runci_plan.INPUT_PARTED)
    laid_at: list[str] = []
    planned = {"A/A.cfg": ("A.tla", "A.cfg"), "B/B.cfg": ("A.tla", "B.tla", "B.cfg")}

    def lay(at: Path, commit: str, into: Path) -> Path:
        laid_at.append(commit)
        tree = GitTree(at, commit)
        product = formal_units.product({"docs/formal/models.json": [
            {"unit": unit, "kind": "run", "weight": 1, "key": "0" * 64, "scheme": formal_units.UNIT_KEY_SCHEME,
             "generator": "unavailable",
             "inputs": [{"path": f"docs/formal/{p}",
                         "sha256": hashlib.sha256((tree.text(f"docs/formal/{p}") or "").encode()).hexdigest()}
                        for p in inputs]} for unit, inputs in planned.items()]},
            formal_units.read_memory(tree.text(formal_units.MEMORY_RECORD) or formal_units.memory_text({})))
        (into / formal_units.PRODUCT_DIR).mkdir(parents=True)
        (into / formal_units.PRODUCT_DIR / formal_units.PRODUCT_FILE).write_text(json.dumps(product), encoding="utf-8")
        return into / formal_units.PRODUCT_DIR / formal_units.PRODUCT_FILE

    held_lay, formal_units.LAY = formal_units.LAY, lay
    try:
        with Fixture() as fx7:
            start = fx7.commit(formal_files, lane_graph.FIXTURE_LINKS)
            b_only = fx7.commit({"docs/formal/B.tla": "b2\n"}, None)
            a_too = fx7.commit({"docs/formal/A.tla": "a2\n"}, None)
            readme = fx7.commit({"docs/formal/README.md": "r2\n"}, None)
            app7 = fx7.commit({"crates/app/src/main.rs": "fn main() { 7; }\n"}, None)
            weighed = fx7.commit({formal_units.MEMORY_RECORD: formal_units.memory_text({
                ("docs/formal/models.json", "A/A.cfg"): formal_units.Measured("0" * 64, 2, 1, 5, 8, "1" * 40)})}, None)
            parts7 = ("api-trace", "root.A.A.cfg", "root.B.B.cfg")

            def df(rev: str, part: str | None) -> str:
                return digest(fx7.root, rev, "FM" if part is None else f"FM:{part}", env_reader=reader)

            def moved7(a: str, b: str) -> list[str | None]:
                return [p for p in (None, *parts7) if df(a, p) != df(b, p)]

            got = {
                "a model one unit reads moves the lane, the trace checker and that unit alone":
                    moved7(start, b_only) == [None, "api-trace", "root.B.B.cfg"],
                "a model both read moves both": moved7(b_only, a_too) == [None, "api-trace", "root.A.A.cfg",
                                                                             "root.B.B.cfg"],
                "a file of the models no unit reads moves no unit": moved7(a_too, readme) == [None, "api-trace"],
                "a file the lane reads elsewhere moves every unit": moved7(readme, app7) == [None, *parts7],
                "a unit's measurement moves the lane, the trace checker and that unit alone":
                    moved7(app7, weighed) == [None, "api-trace", "root.A.A.cfg"],
            }
            expect("a unit reads what its judge says it reads and nothing else of the models", all(got.values()),
                   [name for name, held in got.items() if not held])
            ids7 = [u["id"] for u in lanes(fx7.root, app7, tables={**tables, "parted": {
                "FM": ("WZ_FM_PART", ["python3", "scripts/lib/formal_units.py", "parts"])}}, only={"FM"})]
            # Red if the lane is listed by running its lister, which reads a product no checkout has.
            expect("the lane is listed from its product", ids7 == [f"FM:{p}" for p in parts7], ids7)
            # Red if a unit is planned with the lane's memory though its product says its own, or the
            # plan and the digest of a part read another memory.
            mem7 = [u["unit"]["mem_gb"] for u in lanes(fx7.root, weighed, tables={**tables, "parted": {
                "FM": ("WZ_FM_PART", ["python3", "scripts/lib/formal_units.py", "parts"])}}, only={"FM"})]
            keyed7 = [record(fx7.root, weighed, f"FM:{p}", env_reader=reader)["spec"]["unit"]["mem_gb"] for p in parts7]
            expect("a unit asks its own memory, in its plan line and its record", mem7 == keyed7 == [8, 2, 8],
                   (mem7, keyed7))
            expect("a product is laid once for each of its keys", len(laid_at) == len(set(laid_at)) == 5, laid_at)
            for bad in ("root.Gone.gone.cfg", "core.f"):
                try:
                    df(start, bad)
                    refused = False
                except DigestError:
                    refused = True
                expect(f"a part that is no unit of the product has no digest ({bad})", refused)
            fm_tables = {**tables, "parted": {"FM": ("WZ_FM_PART", ["python3", "scripts/lib/formal_units.py", "parts"])}}
            later = fx7.commit({"docs/formal/C.tla": "c\n"}, None)

            def no_bx(at: Path, commit: str, into: Path) -> Path:
                raise formal_units.Unavailable("no bx")

            def failing(at: Path, commit: str, into: Path) -> Path:
                raise formal_units.Refused("the judge failed")

            # Red if a machine with no bx refuses the plan (a hosted planner would refuse every
            # tree), or a product that fails is planned whole where a verdict is asked of it.
            formal_units.LAY = no_bx
            whole7 = [u["id"] for u in lanes(fx7.root, later, tables=fm_tables, only={"FM"})]
            expect("a lane whose product cannot be had here has no unit", whole7 == [], whole7)
            # Red if a machine with no bx that keeps the product lists other units, or keys a unit
            # otherwise, than one that has bx lay it: one input, one key.
            with tempfile.TemporaryDirectory(prefix="wz-formal-units-store-") as kept7:
                PRODUCT_STORE = Path(kept7)
                try:
                    formal_units._AT.clear()
                    formal_units.LAY = lay
                    with_bx = [(u["id"], df(app7, u["part"])) for u in
                               lanes(fx7.root, app7, tables=fm_tables, only={"FM"})]
                    formal_units._AT.clear()
                    _NARROWED.clear()
                    _NARROWED_AT.clear()
                    for made in (_RECORDS, _DIGESTS):
                        made.clear()
                    formal_units.LAY = no_bx
                    without = [(u["id"], df(app7, u["part"])) for u in
                               lanes(fx7.root, app7, tables=fm_tables, only={"FM"})]
                finally:
                    PRODUCT_STORE = None
            expect("a kept product lists and keys the units as bx's does",
                   len(with_bx) == 3 and without == with_bx, (with_bx, without))
            formal_units._AT.clear()
            formal_units._AT.clear()
            formal_units.LAY = failing
            try:
                lanes(fx7.root, later, tables=fm_tables, only={"FM"})
                refused = False
            except DigestError:
                refused = True
            expect("a product that cannot be made refuses the tree a verdict is asked of", refused)
            # Red if the units of another lane make the product, which only the judge's build makes.
            others = set(context(fx7.root, later).decls) - {"FM"}
            asked7 = len(laid_at)
            try:
                other7 = lanes(fx7.root, later, tables=fm_tables, only=others)
                untouched = True
            except DigestError:
                other7, untouched = [], False
            expect("the units of other lanes neither make nor need the product",
                   untouched and bool(others) and bool(other7) and len(laid_at) == asked7
                   and all(u["lane"] != "FM" for u in other7), (sorted(others), len(other7)))
            base7 = [u["id"] for u in lanes(fx7.root, later, tables=fm_tables, only={"FM"}, judged=False)]
            expect("and has no unit at a tree only compared", base7 == [], base7)
    finally:
        formal_units.LAY = held_lay
        formal_units._AT.clear()
    # Red if a part of a lane parted by its table of legs (`runci_plan.LEG_TABLE_PARTED`) reads
    # another leg's rows (a form's own change would run every leg), stops reading its own (a form
    # changed would land unjudged), reads another package than its leg's closure, or reads of that
    # closure what its leg's build does not compile: an optional dependency its features leave off,
    # a dependency's tests, a module they gate off. The fixture's lane W becomes C1bnl, whose entry declares a table of
    # five legs: two of core, and three of app, whose feature `x` turns on its dependency on leaf and two of which are one build.
    table_of = "scripts/lib/legs.toml"
    app_manifest, graph_lock = "crates/app/Cargo.toml", "crates/Cargo.lock"

    def legs_table(core_tokens: str, beside: str = "n::") -> str:
        return row_table.legs_text(["core|lane|x||", f"core|lane|{core_tokens}|m::|", "app|lane|x||", "app|lane|||", f"app|hook||{beside}|"])

    leg_files = {**parted_files,
                 RUNCI: _RUNCI_FIXTURE.replace("run_layer W layer_w_workspace", "run_layer C1bnl layer_w_workspace"),
                 lane_decl.DECL_PATH: _DECL_FIXTURE.replace(
                     'id = "W"\nfn = "layer_w_workspace"\nclass = "E"\n',
                     f'id = "C1bnl"\nfn = "layer_w_workspace"\nclass = "E"\nlegs = "{table_of}"\n'),
                 WORKFLOWS[0]: _CI_FIXTURE.replace("--layer W", "--layer C1bnl"),
                 app_manifest: FIXTURE[app_manifest].replace(
                     "[dev-dependencies]", 'leaf = { path = "../leaf", optional = true }\n\n[dev-dependencies]')
                 + '\n[features]\nx = ["dep:leaf"]\n',
                 graph_lock: FIXTURE[graph_lock].replace(' "core",\n "support",\n', ' "core",\n "leaf",\n "support",\n'),
                 table_of: legs_table("-default,y")}
    one_leg = {legs[0].name: part
               for part, legs in row_table.legs_by_part(row_table.legs(row_table.parse(leg_files[table_of]))).items()}
    expect("the leg fixture renames lane W, declares its table and C1bnl is parted by its legs",
           f'legs = "{table_of}"' in leg_files[lane_decl.DECL_PATH]
           and 'x = ["dep:leaf"]' in leg_files[app_manifest] and ' "leaf",\n "support"' in leg_files[graph_lock]
           and "C1bnl" in runci_plan.LEG_TABLE_PARTED
           and set(one_leg) == {"core:*:0", "core:m:::1", "app:*:2", "app:*:3"}, one_leg)
    with Fixture() as fx6:
        start = fx6.commit(leg_files, lane_graph.FIXTURE_LINKS)
        form = fx6.commit({table_of: legs_table("-default,y,z")}, None)
        app_src = fx6.commit({"crates/app/src/main.rs": "fn main() { 4; }\n"}, None)
        core_src = fx6.commit({"crates/core/src/b.rs": "pub fn plain() { 5; }\n"}, None)
        leaf_src = fx6.commit({"crates/leaf/src/lib.rs": "pub fn g() { 6; }\n"}, None)
        unit_test = "pub fn plain() { 5; }\n#[cfg(test)]\nmod t {\n    #[test]\n    fn u() { %s }\n}\n"
        core_test = fx6.commit({"crates/core/src/b.rs": unit_test % 1, "crates/core/tests/it.rs": "// 1\n"}, None)
        core_tests = fx6.commit({"crates/core/src/b.rs": unit_test % 2, "crates/core/tests/it.rs": "// 2\n"}, None)
        declared = fx6.commit({"crates/app/src/main.rs": 'fn main() {}\n#[cfg(test)]\nmod t {\n    #[test]\n    fn d() '
                                                         '{ wz_codegen_build::data_dir("crates/leaf/src"); }\n}\n'}, None)
        leaf_again = fx6.commit({"crates/leaf/src/lib.rs": "pub fn g() { 7; }\n"}, None)
        gated = fx6.commit({"crates/app/src/main.rs": '#[cfg(feature = "x")]\nmod late;\nfn main() {}\n',
                            "crates/app/src/late.rs": "// 1\n"}, None)
        gated_again = fx6.commit({"crates/app/src/late.rs": "// 2\n"}, None)
        opened = fx6.commit({"crates/app/src/main.rs": "mod late;\nfn main() {}\n"}, None)
        open_again = fx6.commit({"crates/app/src/late.rs": "// 3\n"}, None)

        def dl(rev: str, leg: str | None) -> str:
            return digest(fx6.root, rev, "C1bnl" if leg is None else f"C1bnl:{one_leg[leg]}", env_reader=reader)

        def moved(a: str, b: str) -> list[str | None]:
            return [leg for leg in (None, "core:*:0", "core:m:::1", "app:*:2", "app:*:3") if dl(a, leg) != dl(b, leg)]

        got = {
            "a change of one leg's form moves the lane and that leg's part alone":
                moved(start, form) == [None, "core:m:::1"],
            "a source of a package moves the legs of that package and none of another":
                moved(form, app_src) == [None, "app:*:2", "app:*:3"],
            "a source of a dependency moves the legs of every package whose closure holds it":
                moved(app_src, core_src) == [None, "core:*:0", "core:m:::1", "app:*:2", "app:*:3"],
            "a source of an optional dependency moves no leg whose features leave it off":
                moved(core_src, leaf_src) == [None, "core:*:0", "core:m:::1", "app:*:2"],
            "a test of a dependency moves the legs of its own package alone":
                moved(core_test, core_tests) == [None, "core:*:0", "core:m:::1"],
            "a file a leg's test declares it reads moves that leg, whatever package holds it":
                moved(declared, leaf_again) == [None, "core:*:0", "core:m:::1", "app:*:2", "app:*:3"],
            "a module a feature gates moves the legs whose form may turn that feature on":
                moved(gated, gated_again) == [None, "app:*:2"],
            "and, gated no more, every leg of its package":
                moved(gated_again, opened) == [None, "app:*:2", "app:*:3"]
                and moved(opened, open_again) == [None, "app:*:2", "app:*:3"],
        }
        expect("a leg's part reads its leg's rows and its form's build and nothing else", all(got.values()),
               [name for name, held in got.items() if not held])
        elsewhere = fx6.commit({"docs/late.md": "late\n"}, None)
        steps6 = [start, form, app_src, core_src, leaf_src, core_test, core_tests, declared, leaf_again, gated,
                  gated_again, opened, open_again, elsewhere]

        def part_at(rev: str, leg: str) -> Analysis:
            return analyse(context(fx6.root, rev), "C1bnl", one_leg[leg])

        said6 = {(a, b, leg): told(fx6.root, a, b, f"C1bnl:{one_leg[leg]}")
                 for a, b in zip(steps6, steps6[1:]) for leg in one_leg}
        # Red if a leg's part is told otherwise than its digests say, or not told where the change
        # is of another package's sources, of nothing the lane reads, or of a path it adds.
        expect("a leg whose part stands at two trees is told, as its digests say",
               all(t is None or t == (dl(a, leg) != dl(b, leg)) for (a, b, leg), t in said6.items())
               and all(said6[(app_src, core_src, leg)] is True for leg in one_leg)
               and said6[(form, app_src, "core:*:0")] is False
               and all(said6[(open_again, elsewhere, leg)] is False for leg in one_leg), said6)
        carried6 = {(rev, leg): part_at(rev, leg) for rev in steps6 for leg in one_leg}
        expect("some legs' parts are carried to a tree that changes a source they read",
               carried6[(app_src, "app:*:2")] is carried6[(core_src, "app:*:2")]
               and carried6[(core_src, "app:*:2")] is not carried6[(gated, "app:*:2")])
        _NARROWED.clear()
        _NARROWED_AT.clear()
        for cache in (_LEG_REACH, _GATED_OFF):
            cache.clear()
        # Red if a part is carried to a tree where it is not the one made afresh: past a module
        # its form gates off, a file a test declares it reads, its leg's row.
        fresh6 = []
        for (rev, leg), a in carried6.items():
            # (what each asked of the tree's paths is of the whole lane's analysis, which may be another's)
            fresh6 += [] if part_at(rev, leg)._replace(probes="") == a._replace(probes="") else [(rev[:8], leg)]
            _NARROWED_AT.clear()
        expect("a carried leg's part is the one made afresh", fresh6 == [], fresh6)
        parses = [0]
        parse_rows = row_table.parse

        def counted_rows(text: str):
            parses[0] += 1
            return parse_rows(text)

        try:
            row_table.parse = counted_rows
            _LEGS.clear()
            for leg in one_leg:
                _NARROWED.clear()
                _NARROWED_AT.clear()
                part_at(opened, leg)
        finally:
            row_table.parse = parse_rows
        # Red if each leg's part reads the table again: 1600 legs of a table of 1600 rows.
        expect("a table of legs is read once for all its parts", parses == [1], parses)
        # Red if a part keeps its key when a leg that is not its first changes, or another part's moves with it.
        retold = fx6.commit({table_of: legs_table("-default,y,z", "o::")}, None)
        expect("a change of any leg of a build moves that build's part alone", moved(elsewhere, retold) == [None, "app:*:3"], moved(elsewhere, retold))
        # Red if a table of weights moves a leg, which is dealt to no shard, or stops moving the lane.
        weighed = leg_files[RUNCI].replace("layer_w_workspace() {\n", "layer_w_workspace() {\n    cat " + LEG_WEIGHTS[0] + "\n")
        light, heavy = (fx6.commit({RUNCI: weighed, LEG_WEIGHTS[0]: f"core:*:0 {n}\n"}, None) for n in (1, 2))
        expect("a table of weights moves the lane and no leg of it", moved(light, heavy) == [None], moved(light, heavy))
        # Red if a leg reads what another leg's package names outside the packages, or leaves out
        # what its own closure or the lane's text names there.
        legs6 = list(one_leg)
        held6 = outside_moves(fx6, leg_files[RUNCI], legs6, dl)
        expect("a leg reads what its build or the lane names outside the packages, and no other leg's",
               held6 == {"app": ["app:*:2", "app:*:3"], "core": legs6, "lane": legs6, "g": legs6, "h": [], "tool": legs6,
                         "other": ["app:*:2", "app:*:3"]}, held6)
        was, mosts = [dl(opened, leg) for leg in one_leg], (_LEG_REACH.most, _GATED_OFF.most)
        try:
            for cache in (_LEG_REACH, _GATED_OFF):
                cache.clear()
                cache.most = 1
            # (no digest, record or part made before is asked again)
            for made in (_NARROWED, _NARROWED_AT, _RECORDS, _DIGESTS):
                made.clear()
            # Red if a leg's digest counts on what its readings' caches let go of.
            expect("a leg's digest is the same where no reading of another leg is held",
                   [dl(opened, leg) for leg in one_leg] == was and len(_LEG_REACH) == 1, len(_LEG_REACH))
        finally:
            _LEG_REACH.most, _GATED_OFF.most = mosts
        for bad in ("core", one_leg["core:*:0"].replace("core.", "app."), "core.000000000000", row_table.leg_part("app:n:::4")):
            try:
                digest(fx6.root, start, f"C1bnl:{bad}", env_reader=reader)
                refused = False
            except DigestError:
                refused = True
            expect(f"a part that is no build of the table has no digest ({bad})", refused)
    # The planner and the hosted workflows: what every lane runs through, and what none reads but
    # a lane that names them. The fixture's code outside the functions holds a pattern that spells
    # the workflows' directory, as run-ci.sh's annotation of a hosted red does.
    planner = ('import argparse\n\nimport plan_lib\n\n\ndef main():\n    ap = argparse.ArgumentParser()\n'
               '    ap.add_argument("--layer")\n    ap.add_argument("--part")\n'
               '    ap.add_argument("--selftest", action="store_true")\n    args = ap.parse_args()\n'
               '    if args.selftest:\n        import plan_cases\n        return plan_cases.CASES\n'
               '    plan_lib.hosted(".github/workflows/ci.yml")\n    return 0\n\n\n'
               'if __name__ == "__main__":\n    raise SystemExit(main())\n')
    plan_lib = ('def hosted(path):\n    return open(path).read()\n\n\n'
                'def census():\n    import plan_census\n    return plan_census.ROWS\n')
    hosted_runci = _RUNCI_FIXTURE.replace(
        "run_layer C layer_c_app", "layer_k_workflows() {\n    actionlint .github/workflows/ci.yml || return 1\n}\n"
        "run_layer K layer_k_workflows || overall=1\nrun_layer C layer_c_app").replace(
        'exit "$overall"', '[[ "${GITHUB_ACTIONS:-}" == "true" ]] && grep -aE \'^\\.github/workflows/[^ ]+: \' "$LOG"\n'
        'exit "$overall"')
    hosted_ci = _CI_FIXTURE + "      - run: bash scripts/run-ci.sh --layer K\n"
    hosted_files = {**FIXTURE, RUNCI: hosted_runci, WORKFLOWS[0]: hosted_ci, PLANNER: planner,
                    lane_decl.DECL_PATH: _DECL_FIXTURE + '\n[[lane]]\nid = "K"\nfn = "layer_k_workflows"\nclass = "D"\n',
                    ".github/workflows/platform.yml": "on: push\n",
                    "scripts/lib/plan_lib.py": plan_lib, "scripts/lib/plan_cases.py": "CASES = 1\n",
                    "scripts/lib/plan_census.py": "ROWS = 1\n"}
    expect("the workflow fixture's code outside the functions spells the workflows' directory in a pattern",
           "'^\\.github/workflows/" in hosted_runci and "run_layer K layer_k_workflows" in hosted_runci)
    transparent = ("C", "G", "W", "B", "R", "A", "K")
    with Fixture() as fx3:
        hrevs = [fx3.commit(hosted_files, lane_graph.FIXTURE_LINKS)]

        def hstep(files: dict[str, str | None]) -> tuple[str, str]:
            hrevs.append(fx3.commit(files, None))
            return hrevs[-2], hrevs[-1]

        def hmovers(pair: tuple[str, str]) -> list[str]:
            return sorted(lane for lane in transparent
                          if digest(fx3.root, pair[0], lane, env_reader=reader)
                          != digest(fx3.root, pair[1], lane, env_reader=reader))

        held_c = record(fx3.root, hrevs[0], "C", env_reader=reader)
        # Red if a name that follows a backslash in a quoted pattern is read as a path again.
        expect("a lane that reads no workflow holds none",
               not any(f[0].startswith(".github/") for f in held_c["inputs"]["files"]), held_c["inputs"]["files"])
        # Red if the planner's import closure is read whole, or its `--selftest` branch is entered.
        expect("a lane's key holds the planner's code its unit reaches and no other",
               {p for p, _ in held_c["spec"]["scripts"]} >= {PLANNER, "scripts/lib/plan_lib.py"}
               and not {"scripts/lib/plan_cases.py", "scripts/lib/plan_census.py"}
               & {p for p, _ in held_c["spec"]["scripts"]}, held_c["spec"]["scripts"])
        other_workflow = hstep({".github/workflows/platform.yml": "on: push\nname: moved\n"})
        expect("a workflow no lane reads moves no lane", hmovers(other_workflow) == [], hmovers(other_workflow))
        same_env = hstep({WORKFLOWS[0]: "name: fixture\n" + hosted_ci})
        expect("an edit of the hosted workflow that leaves every lane's hosted env moves only the lane "
               "that reads it", hmovers(same_env) == ["K"], hmovers(same_env))
        unreached = hstep({"scripts/lib/plan_cases.py": "CASES = 2\n", "scripts/lib/plan_census.py": "ROWS = 2\n"})
        expect("a module only another mode or an uncalled definition of the planner imports moves no lane",
               hmovers(unreached) == [], hmovers(unreached))
        reached = hstep({"scripts/lib/plan_lib.py": plan_lib.replace("open(path).read()", "open(path).read(1)")})
        # Red if the planner leaves the key: the code that runs every unit would move no lane.
        expect("the planner's code a unit runs moves every lane", hmovers(reached) == list(sorted(transparent)),
               hmovers(reached))
        lib_now = plan_lib.replace("open(path).read()", "open(path).read(1)")
        # Red if a module the planner reaches is keyed by its blob again: every edit of it, a
        # definition no unit calls included, would move every lane.
        aside = hstep({"scripts/lib/plan_lib.py": "def added():\n    return 2\n\n\n"
                       + lib_now.replace("return plan_census.ROWS", "return plan_census.ROWS + 1"),
                       PLANNER: planner.replace("return plan_cases.CASES", "return plan_cases.CASES + 1")})
        expect("an edit of a definition no unit reaches, in a module or the planner it reaches, moves no lane",
               hmovers(aside) == [], hmovers(aside))
        lib_now = "def added():\n    return 2\n\n\n" + lib_now.replace("return plan_census.ROWS", "return plan_census.ROWS + 1")
        # Red if a reached definition's signature leaves the key: what it takes is what it does.
        signed = hstep({"scripts/lib/plan_lib.py": lib_now.replace("def hosted(path):", "def hosted(path, n=1):")})
        expect("the signature of a definition a unit reaches moves every lane",
               hmovers(signed) == list(sorted(transparent)), hmovers(signed))
    quoted = "grep -aE '^\\.github/workflows/' log"
    bare = "ls \\.github/workflows"
    expect("a name after a backslash names no file in a quoted pattern and names one unquoted",
           _escaped(quoted, quoted.index(".github"), shell=True)
           and not _escaped(bare, bare.index(".github"), shell=True), (quoted, bare))
    # Red if a message that names a script is read as running it (every lane of a function
    # that says which module it needs would read that module's inputs).
    printed = ['echo "Layer X FAIL: python3 not on PATH (needed by scripts/lib/x.py)" >&2',
               'if ! ok; then echo "see scripts/lib/x.py"; fi', "true && printf '%s\\n' scripts/lib/x.py",
               '(cd crates && echo scripts/lib/x.py)']
    expect("a path an echo or a printf only prints is no name",
           all(_said(t)[t.index("scripts/")] for t in printed), [t for t in printed if not _said(t)[t.index("scripts/")]])
    # Red if a command that takes the path as an argument, or prints it to what may run it, stops
    # naming it: those read or run the file.
    taken = ["cat scripts/lib/x.txt", 'grep -q y "scripts/lib/x.txt"', "echo scripts/lib/x.sh | bash",
             'bash "$(echo scripts/lib/x.sh)"', "printf -v run %s scripts/lib/x.sh", "echo y > scripts/lib/x.txt",
             'x="$(\n  echo scripts/lib/x.sh\n)"', "echo `echo scripts/lib/x.sh`", "python3 scripts/lib/x.py --echo"]
    expect("a path a command reads, runs or prints to what may run it is a name",
           not any(_said(t)[t.index("scripts/")] for t in taken), [t for t in taken if _said(t)[t.index("scripts/")]])
    # Red if a word the shell matches against a string is read as a path it opens: the pattern of
    # a parameter expansion, of a `[[ ]]` comparison or of a `case` clause names no file.
    patterns = [('n="${entry##*/}"', "*"), ('x="${f%/scripts/lib/x.py}"', "scripts/"),
                ('y="${f//scripts\\/lib/x}"', "scripts"), ('[[ "$f" == scripts/lib/* ]] && go', "scripts/"),
                ("[[ $f != */scripts/x.sh || -z $g ]]", "*"),
                ('case "$f" in\n  scripts/lib/x.py|*.sh) go ;;\n  (*) ;;\nesac', "scripts/"),
                ('case "$f" in\n  a) go ;;\n  scripts/lib/x.py) go ;;\nesac', "scripts/")]
    expect("a pattern or a string the shell matches against is no name",
           all(_matched(t)[t.index(at)] for t, at in patterns), [t for t, at in patterns if not _matched(t)[t.index(at)]])
    # Red if the mask reaches past the pattern: a word, a test of a file, what a substitution in a
    # pattern runs, the subject of a `case` and the commands of its clauses still name what they read.
    opened = ['cat "${ROOT}/scripts/lib/x.txt"', 'bash "${X:-scripts/lib/x.sh}"', "[[ -f scripts/lib/x.txt ]]",
              '[[ $x == "$(cat scripts/lib/x.txt)" ]]', '[[ $x == y ]] && bash scripts/lib/x.sh',
              'case "$(cat scripts/lib/x.txt)" in\n  a) go ;;\nesac',
              'case "$f" in\n  a) bash scripts/lib/x.sh ;;\nesac', 'case "$f" in\n  a) go ;;\nesac\nbash scripts/lib/x.sh']
    expect("a path a command opens beside a pattern is a name",
           not any(_matched(t)[t.index("scripts/")] for t in opened),
           [t for t in opened if _matched(t)[t.index("scripts/")]])
    # A script that finds the tree from where its file is: what a variable bound so holds is that
    # directory, and a `..` after the variable climbs from there.
    anywhere = lambda at: True  # noqa: E731
    locate = ('SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"\n'
              'REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"\n'
              'python3 "$SCRIPT_DIR/lib/x.py"\n'
              'cat "${REPO_ROOT}/deploy/t.json" lib/y.txt "$OTHER/../crates/a.rs"\n'
              'ls "$REPO_ROOT/deploy"\n')
    # Red if `_LOCATED` stops reading the line that finds the file's directory, or the climb from it.
    expect("a variable bound to where its file is, or climbed to from it, holds that directory",
           _located(locate, "scripts") == {"SCRIPT_DIR": "scripts", "REPO_ROOT": "."}, _located(locate, "scripts"))
    paths = _shell_paths(locate, "scripts", anywhere)
    # Red if a word under a variable is read from the file's directory again: `$SCRIPT_DIR/..` is
    # then the directory scripts, and a lane that runs the script reads every file under it.
    expect("a word under a located variable names the path from its directory, and its `..` none",
           "scripts" not in paths and {"scripts/lib/x.py", "deploy/t.json", "crates/a.rs"} <= paths, sorted(paths))
    # CONTROL: a literal path of the script is still read from the directory of its file, and one
    # segment after a variable names no directory, as one literal segment names none.
    expect("a literal path of a script is read from its directory, one segment after a variable none",
           "scripts/lib/y.txt" in paths and "deploy" not in paths, sorted(paths))
    rebound = locate + "SCRIPT_DIR=elsewhere\n"
    paths = _shell_paths(rebound, "scripts", anywhere)
    # Red if a variable the text also binds another way, or one bound from it, keeps a directory.
    expect("a variable bound another way too, and one bound from it, hold no directory",
           _located(rebound, "scripts") == {} and "scripts/lib/x.py" not in paths and "scripts" not in paths
           and {"lib/x.py", "deploy/t.json"} <= paths, sorted(paths))
    # A variable two located lines bind to different directories, one a climb leaves the tree by,
    # and one bound from a variable no located line binds, hold no directory: each word under them
    # is read as its tails.
    unknown = ('TWICE="$(cd "$(dirname "$0")" && pwd)"\n'
               'TWICE="$(cd "$(dirname "$0")/.." && pwd)"\n'
               'ABOVE="$(cd "$(dirname "$0")/../.." && pwd)"\n'
               'FROM="$(cd "$UNSET/lib" && pwd)"\n'
               'cat "$TWICE/lib/a.txt" "$ABOVE/lib/b.txt" "$FROM/c/d.txt"\n')
    paths = _shell_paths(unknown, "scripts", anywhere)
    # Red if `_located` keeps the last of two directories or climbs above the root. The variable
    # bound from one no line binds is held off twice (its bind and the loop over `vias`).
    expect("a variable bound to two directories, above the root, or from an unknown one holds none",
           _located(unknown, "scripts") == {} and {"lib/a.txt", "lib/b.txt", "c/d.txt"} <= paths
           and not paths & {"scripts/lib/a.txt", "scripts/lib/c/d.txt", "lib/c/d.txt"}, sorted(paths))
    pattern = python_refs('import re\n\nP = re.compile(r"^\\.github/workflows/")\nQ = ".github/workflows"\n')
    expect("a python pattern names no file and a plain string does",
           pattern is not None and [f for f, _ in pattern.found if f.startswith(".github")] == [".github/workflows"],
           pattern and pattern.found)
    # Red if a directory joined onto a module's constant is read as the tree's own, or one joined
    # onto a name no line decides is left out.
    joined_refs = python_refs('import os\nROOT = "vendor/lib/"\nA = open(ROOT + "docs/")\n\n\n'
                              'def go(at):\n    return open(at + "deploy/")\n')
    expect("a path joined onto a constant is the one the two spell, and onto a parameter its own",
           joined_refs is not None and {f.rstrip("/") for f, _ in joined_refs.found} == {"vendor/lib", "vendor/lib/docs", "deploy"},
           joined_refs and joined_refs.found)
    # Red if a pattern is read as a directory, or the text it searches is not read.
    searched_refs = python_refs('import re\nimport subprocess\n\n\ndef go():\n'
                                '    for w in re.findall(r"scripts/[a-z]+", "deploy/one.toml"):\n'
                                '        subprocess.run([w])\n\n\ngo()\n')
    expect("a pattern re runs names no directory and the text it searches is read",
           searched_refs is not None
           and {f: sorted(conds) for f, _, conds in searched_refs.unread}
           == {f: [] if f == "scripts" else [("call", "subprocess", "run", 0)]
               for f in ("scripts", "deploy/one.toml", "one.toml")},
           searched_refs and (searched_refs.found, searched_refs.unread))
    # What a manifest names of a dependency: the directory of its own dependency, and its test targets by their roots.
    with Fixture() as fxd:
        deeper = fxd.commit({**FIXTURE,
            "scripts/run-ci.sh": _RUNCI_FIXTURE.replace("    _fixture_helper\n", "    _fixture_helper\n    cat crates/leaf/tests/named.rs\n"),
            "crates/core/Cargo.toml": (FIXTURE["crates/core/Cargo.toml"].replace("[dependencies]\n", '[dependencies]\nleaf = { path = "../leaf" }\n')
                                       + '\n[[test]]\nname = "core_it"\npath = "tests/deep/main.rs"\n'),
            "crates/core/tests/deep/main.rs": "mod more;\n", "crates/core/tests/deep/more.rs": "#[test]\nfn m() {}\n",
            "crates/leaf/Cargo.toml": FIXTURE["crates/leaf/Cargo.toml"] + '\n[[test]]\nname = "t"\npath = "tests/t.rs"\n',
            "crates/leaf/src/lib.rs": 'pub const R: &str = include_str!("../tests/read.txt");\n',
            "crates/leaf/tests/read.txt": "r\n", "crates/leaf/tests/t.rs": "#[test]\nfn t() {}\n",
            "crates/leaf/tests/named.rs": "#[test]\nfn n() {}\n"}, lane_graph.FIXTURE_LINKS)
        below = {f[0]: f[2] for f in record(fxd.root, deeper, "C", env_reader=reader)["inputs"]["files"]}
        # Red if a manifest that names a dependency's directory, or a test target's root, brings the tests back.
        expect("a dependency's manifest brings back no test, its own or its dependency's",
               not {"crates/core/tests/deep/main.rs", "crates/core/tests/deep/more.rs", "crates/leaf/tests/t.rs"} & set(below)
               and "crates/leaf/src/lib.rs" in below, sorted(below))
        # Red if what a compiled source reads below a tests directory, or what the lane's own text names there, is
        # left out with the rest: the lane would keep its verdict over a change of it.
        read_there = {p: fxd.commit({p: text}, None) for p, text in (("crates/leaf/tests/read.txt", "s\n"),
                                                                     ("crates/leaf/tests/named.rs", "#[test]\nfn n() {\n}\n"))}
        said = [digest(fxd.root, rev, "C", env_reader=reader) for rev in (deeper, *read_there.values())]
        expect("a test file a compiled source includes, or the lane names, is its input and moves it",
               set(read_there) <= set(below) and len(set(said)) == 3
               and not below["crates/leaf/tests/named.rs"].startswith(lane_graph.TEST_FREE), (sorted(below), said))
    # A package a lane builds only as a dependency: its tests, benches and examples, its test-only
    # modules and its test-only items are no input of the lane, unless a file the lane compiles
    # names one; a lane that builds the package's own tests reads them all.
    lib = ("pub fn f() {}\n\n#[cfg(test)]\nmod unit;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n"
           "        super::f();\n    }\n}\n")
    uses = '#[path = "../../core/tests/support.rs"]\nmod support;\n'
    tested = lib.replace("super::f();", "super::f();\n        super::f();")
    with Fixture() as fx3:
        revs3 = [fx3.commit({**FIXTURE, "crates/core/src/lib.rs": lib, "crates/core/src/unit.rs": "#[test]\nfn u() {}\n",
                             "crates/core/tests/it.rs": "#[test]\nfn it() {\n    core::f();\n}\n",
                             "crates/core/tests/support.rs": "pub fn s() {}\n", "crates/app/tests/uses.rs": uses},
                            lane_graph.FIXTURE_LINKS)]
        # Red if `names_in` reads a pattern the shell matches as a glob of the tree: `${e##*/}` would
        # name every file, and the dispatch script read whole with them.
        tree3 = _tree(fx3.root, revs3[0])
        patterned = names_in('for e in "$base"/*/; do\n    n="${e##*/}"\ndone\n[[ "$f" == crates/core/* ]] && true\n'
                             'case "$f" in\n  crates/app/*) true ;;\nesac\ncat crates/core/Cargo.toml\n',
                             "scripts", tree3, lane_graph.tree_dirs(tree3), "shell")
        expect("a shell text names what it opens and none of the patterns it matches",
               (patterned.files, patterned.scripts, patterned.dirs) == ({"crates/core/Cargo.toml"}, set(), set()),
               patterned)
        for path, text in (("crates/core/src/lib.rs", tested), ("crates/core/src/unit.rs", "#[test]\nfn u() {\n}\n"),
                           ("crates/core/tests/it.rs", "#[test]\nfn it() {}\n"),
                           ("crates/core/tests/support.rs", "pub fn s() {\n}\n"),
                           ("crates/core/src/lib.rs", tested.replace("pub fn f() {}", "pub fn f() {\n}")),
                           ("crates/app/tests/uses.rs", uses + "// moved\n")):
            revs3.append(fx3.commit({path: text}, None))

        def movers3(before: str, after: str) -> list[str]:
            return [lane for lane in ("C", "W")
                    if digest(fx3.root, before, lane, env_reader=reader) != digest(fx3.root, after, lane, env_reader=reader)]

        moved3 = [movers3(a, b) for a, b in zip(revs3, revs3[1:])]
        # Red if a dependency's test module, test-only module file or tests directory is read again.
        expect("a dependency's test code moves only the lane that builds its tests", moved3[:3] == [["W"]] * 3, moved3)
        # Red if a file a root's test names by #[path] is left out with its directory.
        expect("a dependency's test file a root names moves its lane", moved3[3] == ["C", "W"], moved3)
        expect("a dependency's code moves every lane that builds it", moved3[4] == ["C", "W"], moved3)
        expect("a root's test code moves its lane", moved3[5] == ["C", "W"], moved3)
        held3 = {f[0]: f[2] for f in record(fx3.root, revs3[0], "C", env_reader=reader)["inputs"]["files"]}
        whole3 = {f[0]: f[2] for f in record(fx3.root, revs3[0], "W", env_reader=reader)["inputs"]["files"]}
        expect("a dependency's source is listed without its test items",
               held3.get("crates/core/src/lib.rs", "").startswith(lane_graph.TEST_FREE), held3)
        expect("a dependency's test-only module and test target are no input",
               "crates/core/src/unit.rs" not in held3 and "crates/core/tests/it.rs" not in held3, sorted(held3))
        expect("a package whose tests the lane builds is read whole",
               not whole3.get("crates/core/src/lib.rs", lane_graph.TEST_FREE).startswith(lane_graph.TEST_FREE)
               and "crates/core/src/unit.rs" in whole3, sorted(whole3))
        where = (git(fx3.root, "for-each-ref").decode(), git(fx3.root, "rev-parse", "HEAD").decode())
        loose = git(fx3.root, "count-objects").decode().split()[0]
        synthetic, total = plan_for_paths(fx3.root, revs3[0], ["crates/core/tests/it.rs"], env_reader=reader,
                                          tables=tables)
        given, _ = plan_for_paths(fx3.root, revs3[0], ["crates/core/src/lib.rs"], revs3[1], env_reader=reader,
                                  tables=tables)
        # Red if `plan_for_paths` changes more than its paths, or none of them.
        expect("a line added to a dependency's test file moves the lane that builds its tests, not its dependent",
               "W" in synthetic and "C" not in synthetic and total == len(lanes(fx3.root, revs3[0], tables=tables)),
               (synthetic, total))
        expect("a path given its content at another commit moves what that change moves",
               "W" in given and "C" not in given, given)
        expect("a plan for paths moves no ref and no checkout",
               (git(fx3.root, "for-each-ref").decode(), git(fx3.root, "rev-parse", "HEAD").decode()) == where)
        # Red if a plan writes its changed tree into the repository's object store, where no ref
        # names it and nothing removes it.
        expect("a plan for paths leaves the repository's objects as they were",
               git(fx3.root, "count-objects").decode().split()[0] == loose)
        # Red if `plan_for_diff` applies the change to another tree than `rev`'s, or not at all:
        # the change of revs3[1] (test code of a dependency) on revs3[0] moves what it moved there.
        applied, total2 = plan_for_diff(fx3.root, revs3[0], revs3[0], revs3[1], env_reader=reader, tables=tables)
        landed = select(fx3.root, revs3[0], revs3[1], env_reader=reader, tables=tables)
        expect("a change applied to a tree moves what that change moves",
               applied == landed and "W" in applied and "C" not in applied and total2 == total, (applied, landed, total2))
        try:
            plan_for_diff(fx3.root, revs3[0], revs3[0], revs3[0], env_reader=reader, tables=tables)
        except DigestError:
            cases += 1
        else:
            raise AssertionError("lane_digest selftest: an empty change was planned")
        expect("a plan for a change moves no ref and no checkout",
               (git(fx3.root, "for-each-ref").decode(), git(fx3.root, "rev-parse", "HEAD").decode()) == where)
        last = analyse(context(fx3.root, revs3[-1]), "G")
        quiet = fx3.commit({"docs/other.md": "quiet\n"}, None)
        read = fx3.commit({"scripts/lib/gate.py": FIXTURE["scripts/lib/gate.py"] + "# read\n"}, None)
        added = fx3.commit({"docs/new.md": "new\n"}, None)
        carried = analyse(context(fx3.root, quiet), "G")
        # Red if an analysis is made again at a tree that changed nothing it read (`_carried`).
        expect("an analysis is carried to a tree that changed nothing it read", carried is last)
        # Red if an analysis is carried over a change to a script it read, or to the tree's paths.
        expect("an analysis is not carried over a change to what it read",
               analyse(context(fx3.root, read), "G") is not carried)
        at_read = analyse(context(fx3.root, read), "G")
        # Red if an analysis is made again at a tree that adds a path it asked nothing about
        # (`Analysis.probes`, `git_tree.Shift`).
        expect("an analysis is carried to a tree with a path it asked nothing about",
               analyse(context(fx3.root, added), "G") is at_read
               and not git_tree.asks(at_read.probes, ("at", "docs/new.md")), at_read.probes)
        # Red if a tree that adds a path makes every record of both trees.
        expect("a unit is told unmoved by a path it asked nothing about", told(fx3.root, read, added, "G") is False
               and digest(fx3.root, read, "G", env_reader=reader) == digest(fx3.root, added, "G", env_reader=reader))
        back_again = analyse(context(fx3.root, quiet), "G")
        _ANALYSIS.clear()
        # Red if an analysis made since of another tree is the only one of the lane the run holds: the
        # plans of one tree each carry that tree's.
        expect("an analysis is carried from an earlier tree of the run than the latest",
               analyse(context(fx3.root, quiet), "G") is back_again and back_again is not at_read)
        kept = {lane: digest(fx3.root, quiet, lane, env_reader=reader) for lane in ("C", "G", "W")}
        _ANALYSIS.clear()
        _LATEST.clear()
        # Red if a carried analysis gives another digest than the analysis made afresh.
        expect("a carried analysis keys the lane as a fresh one does",
               kept == {lane: digest(fx3.root, quiet, lane, env_reader=reader) for lane in ("C", "G", "W")}, kept)
        with tempfile.TemporaryDirectory(prefix="wz-lane-digest-store-") as store:
            STORE = plan_store.store("lane-digest/analyses", {plan_store.ENV: store, "WZ_ARTIFACT_ROOT": store})
            _ANALYSIS.clear()
            _LATEST.clear()
            made = analyse(context(fx3.root, quiet), "C")
            _ANALYSIS.clear()
            _LATEST.clear()
            _STORED.clear()
            back = analyse(context(fx3.root, read), "C")
            # Red if the store loses a field, or its analysis is not carried to the next tree.
            expect("a stored analysis is read back as made and carried to a tree it did not read",
                   back == made and back is not made, (back, made))
            # Red if the record of the commit asked is found only through the index of the checkout
            # that made it: another checkout of the clone, with an index of its own, reads it by name.
            STORE = plan_store.store("lane-digest/analyses",
                                     {plan_store.ENV: store, "WZ_ARTIFACT_ROOT": str(Path(store) / "other")})
            _ANALYSIS.clear()
            _LATEST.clear()
            _STORED.clear()
            stored_before = COUNTS["stored"]
            by_name = analyse(context(fx3.root, quiet), "C")
            expect("a stored analysis of the commit asked is read by its name where no index names it",
                   by_name == made and by_name is not made and COUNTS["stored"] == stored_before + 1
                   and not any((Path(store) / "other").rglob("*.json")),
                   (COUNTS["stored"] - stored_before, sorted((Path(store) / "other").rglob("*.json"))))
            STORE = plan_store.store("lane-digest/analyses", {plan_store.ENV: store, "WZ_ARTIFACT_ROOT": store})
            # Red if what two analyses hold alike is held twice.
            expect("analyses that hold the same thing hold it once",
                   all(one is other for one, other in zip(back, made)), (back, made))
            # Red if sharing what an analysis holds loses a field or changes a value.
            apart = Analysis(*copy.deepcopy(tuple(made)))
            expect("an analysis whose parts are shared is the same", _shared(apart) == made
                   and all(type(a) is type(b) for a, b in zip(_shared(apart), made)))

            # Red if an analysis read back from the store asks the tree's guard otherwise than its
            # making did: a derivation that records what it reads (`dll_lanes.py --check`) reads
            # the store's analyses as it reads those it makes.
            def guard_heard(rev: str) -> dict[str, list[str]]:
                tid = git(fx3.root, "rev-parse", f"{rev}^{{tree}}").decode().strip()
                _ANALYSIS.clear()
                _LATEST.clear()
                _STORED.clear()
                _CTX.clear()
                with git_tree.guarded(tid, git_tree.Declaration(()), record=True) as heard_by:
                    ctx_ = context(fx3.root, rev)
                    for lane_ in ("C", "G", "W"):
                        analyse(ctx_, lane_)
                return {kind: sorted(paths) for kind, paths in heard_by.asked.items()}

            asked_store = str(Path(store) / "asked")
            STORE = plan_store.store("lane-digest/analyses", {plan_store.ENV: asked_store, "WZ_ARTIFACT_ROOT": asked_store})
            made_before, stored_before = COUNTS["made"], COUNTS["stored"]
            heard_made = guard_heard(quiet)
            made_then = COUNTS["made"] - made_before
            heard_back = guard_heard(quiet)
            expect("an analysis read back asks the tree's guard what its making asked",
                   made_then == 3 and COUNTS["made"] - made_before == 3 and COUNTS["stored"] - stored_before == 3
                   and heard_back == heard_made and "scripts/lib/gate.py" in heard_made["read"],
                   (made_then, COUNTS["stored"] - stored_before, heard_made, heard_back))
            # Red if an analysis record or the probes it names holds what it asked its guard in place
            # of the name of the questions, kept apart once (`git_tree.gather`).
            shaped = str(Path(store) / "shaped")
            STORE = plan_store.store("lane-digest/analyses", {plan_store.ENV: shaped, "WZ_ARTIFACT_ROOT": shaped})
            made_before = COUNTS["made"]
            guard_heard(quiet)
            records = [json.loads(p.read_text(encoding="utf-8")) for p in STORE.rglob("*.json")
                       if "format" in p.read_text(encoding="utf-8")]
            STORE = plan_store.store("lane-digest/analyses", {plan_store.ENV: asked_store, "WZ_ARTIFACT_ROOT": asked_store})
            named = [git_tree.gathered(r["probes"]) for r in records]
            expect("an analysis record names its probes, which name what it asked its guard, and hold no question",
                   COUNTS["made"] - made_before == 3 and len(records) == 3
                   and all(a is not None and a.asked and git_tree._questions(a.asked) is not None
                           and not any(p[0] == git_tree.ASKED for p in a.rest) for a in named)
                   and not any({"questions", "asked"} & set(r) for r in records), (records, named))
            # Red if a change to a file one analysis read makes another again, or not that one.
            touched = fx3.commit({"scripts/lib/gate.py": FIXTURE["scripts/lib/gate.py"] + "# asked\n"}, None)
            _ANALYSIS.clear()
            _LATEST.clear()
            _STORED.clear()
            _CTX.clear()
            ctx_touched = context(fx3.root, touched)
            again_made = {}
            for lane_ in ("C", "G", "W"):
                before = COUNTS["made"]
                analyse(ctx_touched, lane_)
                again_made[lane_] = COUNTS["made"] - before
            fx3.commit({"scripts/lib/gate.py": FIXTURE["scripts/lib/gate.py"] + "# read\n"}, None)
            expect("a change to a file one analysis read makes that analysis again and no other",
                   again_made == {"C": 0, "G": 1, "W": 0}, again_made)
            # Red if a record of the form before what it asked was kept is taken: it would ask the
            # guard nothing, and a derivation that records what it reads would read less.
            older = _store_file("C", _entry_key(ctx_touched, "C", None)[1], None, quiet)
            doc = json.loads(older.read_text(encoding="utf-8"))
            doc.pop("format")
            older.unlink()
            older.write_text(json.dumps(doc), encoding="utf-8")
            unasked_before, made_before = COUNTS["unasked"], COUNTS["made"]
            _ANALYSIS.clear()
            _LATEST.clear()
            _STORED.clear()
            analyse(context(fx3.root, quiet), "C")
            expect("a stored analysis that does not say what it asked is made again",
                   COUNTS["unasked"] - unasked_before == 1 and COUNTS["made"] - made_before == 1,
                   (COUNTS["unasked"] - unasked_before, COUNTS["made"] - made_before))
            STORE = None
        coded = fx3.commit({"scripts/lib/gate.py": FIXTURE["scripts/lib/gate.py"] + "print('read')\n"}, None)
        fx3.commit({"scripts/lib/gate.py": FIXTURE["scripts/lib/gate.py"] + "# read\n"}, None)
        # Red if a unit is told unmoved where its analysis stands at both trees, or is made again
        # alike, but a file it lists changed, or told at all where the two say otherwise.
        unmoved = {(a, b): told(fx3.root, a, b, "G") for a, b in ((revs3[-1], quiet), (quiet, read), (read, coded))}
        keyed_g = [digest(fx3.root, rev, "G", env_reader=reader) for rev in (revs3[-1], quiet, read, coded)]
        expect("a unit whose analysis and listed files stand is unmoved without its records",
               list(unmoved.values()) == [False, False, None]
               and keyed_g[0] == keyed_g[1] == keyed_g[2] != keyed_g[3], (unmoved, keyed_g))
        noted = fx3.commit({"docs/notes/a.md": "noted\n"}, None)
        tellings = {(a, b, u): told(fx3.root, a, b, u)
                for a, b in ((added, noted), (revs3[-1], quiet), (quiet, read)) for u in ("C", "G", "O", "W")}
        # Red if a unit is told unmoved where a file its one analysis lists with its blob changed
        # (G declares docs/notes), an opaque one is not told moved by any change, or any telling
        # is not what the two records say.
        expect("a unit whose one analysis lists a changed file is told moved, as its records say",
               tellings[(added, noted, "G")] is True and tellings[(added, noted, "O")] is True and all(
                   t is None or t == (digest(fx3.root, a, u, env_reader=reader) != digest(fx3.root, b, u, env_reader=reader))
                   for (a, b, u), t in tellings.items()), tellings)
        listed_more = fx3.commit({"docs/notes/b.md": "b\n", "docs/notes/a.md": None}, None)
        # Red if an analysis is carried to a tree that adds or removes a path in a directory it
        # lists (G declares docs/notes).
        expect("an analysis is not carried to a tree that changes a directory it lists",
               not _carried(fx3.root, added, listed_more, at_read)
               and "docs/notes/b.md" in analyse(context(fx3.root, listed_more), "G").files)
        table_gone = fx3.commit({"deploy/table.json": None}, None)
        table_back = fx3.commit({"deploy/table.json": "{}\n", "crates/core/src/extra.rs": "pub fn g() {}\n"}, None)
        # Red if an analysis made where a path its text names is missing is carried to a tree that
        # adds it: the lookup that found nothing is a probe too.
        expect("an analysis is not carried to a tree that adds a path its text names",
               not _carried(fx3.root, table_gone, table_back, _analyse(context(fx3.root, table_gone), "G")))
        stood_shift = []
        for then, now in ((read, added), (added, listed_more), (read, listed_more), (table_gone, table_back)):
            for lane in ("C", "G", "O", "W"):
                was = _analyse(context(fx3.root, then), lane)
                if _carried(fx3.root, then, now, was):
                    stood_shift.append((lane, now[:8]))
                    # Red if an analysis is carried over an added or removed path to a tree where
                    # it is not the analysis made afresh (a probe a reading made and did not record).
                    expect(f"an analysis carried over a shifted path is the one made there ({lane})",
                           _analyse(context(fx3.root, now), lane)._replace(probes="")
                           == was._replace(probes=""))
        expect("some analyses are carried over a shifted path, so the case above holds something",
               len(stood_shift) >= 2, stood_shift)
        built_now = _analyse(context(fx3.root, table_back), "W")
        # Red if a lane that builds a package is carried to a tree that adds a file to it: the
        # listing of the package's directory is a probe.
        expect("a lane that builds a package is not carried to a tree that adds a file to the package",
               not _carried(fx3.root, table_gone, table_back, _analyse(context(fx3.root, table_gone), "W"))
               and "crates/core/src/extra.rs" in built_now.files | set(built_now.views), sorted(built_now.files)[:8])
        with Fixture() as fx_absent:
            preamble = _RUNCI_FIXTURE.replace("overall=0\n", "overall=0\n[ -f docs/absent.md ] && echo noted\n", 1)
            absent = fx_absent.commit({**FIXTURE, RUNCI: preamble}, lane_graph.FIXTURE_LINKS)
            present = fx_absent.commit({"docs/absent.md": "here\n"}, None)
            made_in_turn = [_analyse(context(fx_absent.root, absent), lane) for lane in ("C", "G")]
            # Red if a reading a cache keeps is not asked again by the analysis that takes it from the
            # cache (`git_tree.kept`): every lane reads the code outside the functions, and the second
            # takes its reading made by the first, which looked for a path the tree adds next.
            expect("a lane whose reading came from a cache is not carried to a tree that adds a path it named",
                   all(git_tree.asks(a.probes, ("at", "docs/absent.md"))
                       and not _carried(fx_absent.root, absent, present, a) for a in made_in_turn), made_in_turn)
        with Fixture() as fx_said, tempfile.TemporaryDirectory(prefix="wz-lane-digest-said-") as store:
            said_rs = "pub const SAID: &[&str] = &[" + ", ".join(f'"no such file {i}"' for i in range(3000)) + "];\n"
            said_at = fx_said.commit({**FIXTURE, "crates/core/src/said.rs": said_rs}, lane_graph.FIXTURE_LINKS)
            said_then = fx_said.commit({"crates/core/no such file 2999": "here\n"}, None)
            STORE = Path(store)
            said = analyse(context(fx_said.root, said_at), "W")
            said_again = _analyse(context(fx_said.root, said_at), "W")
            # Red if an analysis that takes what the packages it builds read from another's
            # reading of them (`_built`) loses what that reading asked of the tree's paths.
            expect("an analysis of packages read before asks what reading them asked", said_again == said,
                   [f for f, x, y in zip(Analysis._fields, said, said_again) if x != y])
            said_file = _store_file("W", _entry_key(context(fx_said.root, said_at), "W", None)[1], None, said_at)
            STORE = None
            # Red if an analysis holds each question its sources' strings ask of the tree's paths (9000
            # of them here, a million and a half of a real lane) in place of the name they are kept
            # under, or the questions are lost with them.
            expect("an analysis of sources of many strings is small, and what they ask is asked",
                   said_file is not None and said_file.stat().st_size < 64 << 10
                   and git_tree.asks(said.probes, ("at", "crates/core/no such file 2999"))
                   and not _carried(fx_said.root, said_at, said_then, said),
                   None if said_file is None else said_file.stat().st_size)
        # Red if analyses made side by side differ from the ones made one by one, or a lane whose
        # analysis fails is given one.
        ctx3 = context(fx3.root, noted)
        wanted3 = [(lane, None) for lane in ctx3.dispatch] + [("Nope", None)]
        held_pool = tool_memory.pool_size
        asked: list[tuple[int, int]] = []
        try:
            # The selftest's own budget has no room for a worker of a real tree's size.
            tool_memory.pool_size = lambda most, per_mb: most
            held_room = tool_memory.room_for
            tool_memory.room_for = lambda most, per_mb: most
            try:
                pools = len(POOLS)
                pooled = _make_all(ctx3, wanted3, jobs=2)
                pooled3 = _make_all(ctx3, wanted3, jobs=3)
                started = POOLS[pools:]
            finally:
                tool_memory.room_for = held_room
            tool_memory.pool_size = lambda most, per_mb: asked.append((most, per_mb)) or 1
            roomed = _make_all(ctx3, wanted3, jobs=3)
            narrow_pools = POOLS[pools + len(started):]
            # Room for no worker beside the first: one worker makes every analysis.
            tool_memory.pool_size = lambda most, per_mb: most
            held_room = tool_memory.room_for
            measured: list[tuple[int, int]] = []
            tool_memory.room_for = lambda most, per_mb: measured.append((most, per_mb)) or 0
            try:
                before = len(POOLS)
                lone = _make_all(ctx3, wanted3, jobs=3)
                lone_pools = POOLS[before:]
            finally:
                tool_memory.room_for = held_room
            dying = _forked(lambda i: tool_memory.death_signal(), 0, 2, 2)
            global _RETIRE_MB
            held_retire = _RETIRE_MB
            _RETIRE_MB = 0
            try:
                before = len(POOLS)
                retired = _forked(lambda i: os.getpid(), 0, 5, 2)
                retired_pools = POOLS[before:]
            finally:
                _RETIRE_MB = held_retire
        finally:
            tool_memory.pool_size = held_pool
        alone = [_try_analyse(ctx3, lane, part) for lane, part in wanted3]
        expect("analyses made by workers are the ones made in this process, whatever the number of "
               "workers, and a failing one is none",
               pooled == pooled3 == alone and pooled[-1] is None and any(a is not None for a in pooled)
               and started[-2:] == [2, 3], (pooled, pooled3, alone, started))
        # Red if the workers after the first started without asking the room for what each comes to
        # hold before it retires, the first's place counted (3 of 3), or more than it holds.
        expect("the workers after the first fit the room beside it",
               lone == alone and lone_pools == [1] and len(measured) == 1 and measured[0][0] == 3
               and measured[0][1] == _RETIRE_MB, (lone_pools, measured))
        # Red if a worker did not ask to end with this process: killed, it would leave them running.
        expect("each worker ends with the process that forked it",
               tool_memory.death_signal() is None or {v for v, _, _ in dying.values()} == {signal.SIGKILL},
               dying)
        # Red if a worker past its own size went on making analyses: one process making every
        # analysis of a tree keeps what each leaves behind.
        expect("a worker past its size ends after its analysis and a fresh fork takes the next",
               sorted(retired) == [0, 1, 2, 3, 4] and len({v for v, _, _ in retired.values()}) == 5
               and len(retired_pools) == 1 and retired_pools[0] >= 5, (retired, retired_pools))
        # Red if a worker's memory is not read by worker: a run's peak is then read whole, and one
        # with more workers at once cannot be told from one whose workers each grew.
        retired_pids = {v for v, _, _ in retired.values()}
        expect("each worker's memory is kept by its pid and said by worker",
               retired_pids <= set(WORKER_MB)
               and (not os.path.exists("/proc/self/status")
                    or all(WORKER_MB[p][1] > 0 and WORKER_MB[p][1] >= WORKER_MB[p][0] for p in retired_pids))
               and f"by {len(WORKER_MB)} worker(s) at most" in _memory(),
               ({p: WORKER_MB.get(p) for p in retired_pids}, _memory()))
        # Red if the workers' number were not asked of the room the tool's budget leaves, or a room
        # for one worker made the analyses in this process.
        expect("a tool whose budget has room for one worker makes its analyses in one, the same ones",
               roomed == alone and narrow_pools == [1] and asked == [(3, _WORKER_MB)],
               (roomed, POOLS, asked))
        # Red if an analysis is carried to a commit where it is not the analysis made there: each
        # step of revs3 changes one Rust source, a test body, a test module or a kept line.
        stood = []
        for then, now in zip(revs3, revs3[1:]):
            for lane in ("C", "W"):
                was = _analyse(context(fx3.root, then), lane)
                if _carried(fx3.root, then, now, was):
                    stood.append((now, lane))
                    expect(f"an analysis carried to {now[:8]} is the one made there ({lane})",
                           _analyse(context(fx3.root, now), lane) == was)
        # Red if no change of a Rust source leaves an analysis standing, so the case above holds
        # nothing.
        expect("a change of a test body carries the analyses of the lanes that build it", bool(stood), stood)
        guarded = {}
        for name, tests_dir, unmoved in (("held", "crates/core/tests", ("G",)), ("moved", "crates/core/tests", ("G", "O")),
                                         ("none", "crates/none", ("G",))):
            with contextlib.redirect_stderr(io.StringIO()) as said:
                guarded[name] = (_guard_selection(fx3.root, context(fx3.root, revs3[-1]), tests_dir=tests_dir,
                                                  unmoved=unmoved, tables=tables), said.getvalue())
        # Red if the guard finds nothing where a unit it holds unmoved moves or there is no test
        # to change, finds something where a lane builds the tests and the units stay, or stops
        # explaining a unit it finds moved.
        expect("the selection guard holds a unit unmoved by a test change, and wants tests to change",
               [n for n, _ in guarded.values()] == [0, 1, 1] and "moves O, which reads no Rust source:\nO: selected"
               in guarded["moved"][1] and "moves G" not in guarded["moved"][1] and "has none" in guarded["none"][1],
               guarded)
        recorded = {}
        for name, readers, opaque_ in (("held", ("G",), ("O",)), ("read", ("C",), ("O",)),
                                       ("blind", ("C", "G"), ("O",))):
            with contextlib.redirect_stderr(io.StringIO()) as said:
                recorded[name] = (_guard_records(fx3.root, context(fx3.root, noted), paths=("docs/notes/a.md",),
                                                 readers=readers, any_path="zz-any-change", opaque=opaque_,
                                                 tables=tables), said.getvalue())
        # Red if the record guard finds nothing where a unit that is not a reader moves, or where
        # its first reader does not move, or finds something where only the readers and the
        # opaque lanes move.
        expect("the record guard holds every unit but the records' readers unmoved by a record change",
               [n for n, _ in recorded.values()] == [0, 2, 1] and "moves G, and no lane may read them"
               in recorded["read"][1] and "does not move C" in recorded["read"][1]
               and "does not move C" in recorded["blind"][1], recorded)
        opaque3 = record(fx3.root, noted, "O", env_reader=reader)
        # Red if an opaque record's whole tree is read again for each unit, or its bytes, encoded
        # once, differ from the record's own encoding.
        expect("an opaque record's whole tree is read once and hashed as its encoding",
               opaque3["inputs"] is record(fx3.root, noted, "O", env_reader=reader)["inputs"]
               and digest_of(opaque3) == digest_of(json.loads(json.dumps(opaque3))), opaque3["opaque"])
        sources3 = _rust_sources(ctx3)
        lane_graph._SCANS.clear()
        _prescan(ctx3, 2, floor=1)
        # Red if a Rust source of a package is left unscanned by the workers, or a scan they made
        # is not the source's.
        expect("the workers' scans of every package's Rust sources are held here",
               bool(sources3) and all(lane_graph.scan_known(ctx3.tree, p)
                                      and lane_graph.scan_of(ctx3.tree, p) == lane_graph.rust_scan(ctx3.tree.text(p) or "")
                                      for p in sources3), sources3)
        with tempfile.TemporaryDirectory(prefix="wz-lane-digest-kept-") as kept_dir:
            CONTEXT_STORE = DIGEST_STORE = Path(kept_dir)
            readings = []
            writes = []
            for _ in range(2):
                _SHELLS.clear()
                _DECLS.clear()
                _HOSTED.clear()
                again = _read_context(fx3.root, noted, noted)
                readings.append((again.funcs, again.preamble, again.decls, again.hosted))
                writes.append(COUNTS["written"])
            written = COUNTS["written"]
            # Red if a kept reading of the dispatch script, the declaration or the workflows loses
            # anything, or is read again instead of read back (the second reading writes nothing).
            expect("a tree's context is kept by its texts and read back as read",
                   readings[0] == readings[1] and bool(readings[0][2]) and bool(readings[0][3])
                   and writes[1] == writes[0], (readings, writes))
            told_digest = _Digests(fx3.root, _one_machine)
            first = told_digest.of(noted, "G", None)
            told_digest.keep()
            back_digest = _Digests(fx3.root, _one_machine)
            read_before = COUNTS["digests read"]
            # Red if a kept digest is not read back by the next plan, or differs from the record's.
            expect("a digest made with one machine is kept by its trees and read back",
                   back_digest.of(noted, "G", None) == first == digest_of(record(fx3.root, noted, "G", env_reader=_one_machine))
                   and COUNTS["digests read"] == read_before + 1 and COUNTS["written"] > written, first)
            # Red if a digest read with a reader the store cannot key is kept: its answers can change
            # between runs.
            expect("a digest read with another machine is not kept",
                   _Digests(fx3.root, reader)._file((noted, ""), "G") is None)
            channel3 = _tree_env(_tree(fx3.root, noted))[0]
            held_machine = _MACHINE.pop(channel3, None)
            try:
                files_of = []
                for rustc in ("rustc 1", "rustc 1", "rustc 2"):
                    _MACHINE[channel3] = {**_one_machine(channel3), "rustc": rustc}
                    files_of.append(_Digests(fx3.root, machine_reader)._file((noted, ""), "G"))
                # Red if this machine's digests are not kept, or are kept under one name whatever
                # it reports, so a new compiler reads back a digest the old one was keyed by.
                expect("this machine's digest is kept by what it reports",
                       files_of[0] is not None and files_of[0] == files_of[1] != files_of[2], files_of)
            finally:
                _MACHINE.pop(channel3, None)
                if held_machine is not None:
                    _MACHINE[channel3] = held_machine
            CONTEXT_STORE = DIGEST_STORE = None
        # Red if the commit a plan writes holds its time, so the next plan finds no stored analysis.
        made = []
        for _ in range(2):
            with scratch_objects(fx3.root):
                made.append(diff_commit(fx3.root, revs3[0], revs3[0], revs3[1]))
        expect("the same change on the same commit is the same commit", made[0] == made[1], made)
        try:
            diff_commit(fx3.root, revs3[0], revs3[0], revs3[1])
            unscoped = False
        except RuntimeError:
            unscoped = True
        # Red if a commit made to be read can be written outside a scratch scope, into the repository.
        expect("a commit made to be read is refused outside a scratch scope", unscoped)
        with tempfile.TemporaryDirectory(prefix="wz-lane-digest-refused-") as store:
            refused = [subprocess.run([sys.executable, str(_SELF), "--root", str(fx3.root), "--rev", revs3[0],
                                       "--plan-for-diff", change], capture_output=True, text=True, check=False,
                                      env=dict(os.environ, WZ_ARTIFACT_ROOT=store, WZ_PLAN_STORE=store))
                       for change in (f"{revs3[1]}..{revs3[0]}", f"{revs3[0]}..{revs3[0]}")]
        # Red if a change that does not apply, or no change, exits 0 or prints a unit: an empty plan
        # reads as "nothing moved", which is the one answer a selector must never give by mistake.
        expect("a plan of a change that does not apply, or of none, fails and says why",
               [(done.returncode, done.stdout) for done in refused] == [(2, ""), (2, "")]
               and "does not apply" in refused[0].stderr and "no change" in refused[1].stderr,
               [(done.returncode, done.stdout, done.stderr[-400:]) for done in refused])
        # Red if the store is keyed by how the reader was started or by the process's hash seed,
        # or a plan run again in a new process analyses again: the second run loads this file
        # through `runpy`, as a profiler does, under another seed.
        with tempfile.TemporaryDirectory(prefix="wz-lane-digest-store-") as store, \
                tempfile.TemporaryDirectory(prefix="wz-lane-digest-store-out-") as products:
            runs = [_plan_in_a_new_process(fx3.root, revs3[0], revs3[1], Path(store), tables, machine, how, seed,
                                           products=Path(products))
                    for how, seed in (("import", "1"), ("runpy", "2"))]
            expect("a plan run again in a new process makes no analysis and selects the same",
                   runs[0]["made"] > 0 and runs[0]["written"] > 0 and runs[1]["made"] == 0
                   and runs[1]["stored"] > 0 and runs[0]["moved"] == runs[1]["moved"] == applied
                   and runs[0]["version"] == runs[1]["version"] == _reader_version(), runs)
            # Red if a store its trim emptied gives a plan another answer than a full one, or the
            # plan reads back what was let go: a record let go is made again, to the same value.
            # Its record trees alone: the indexes still name what was let go, which reads as none.
            emptied = [plan_store.trim(plan_store.store(str(kept.relative_to(store)),
                                                        {plan_store.ENV: store, "WZ_ARTIFACT_ROOT": products}), 0, spare=())
                       for kept in sorted(Path(store).glob("*/*")) if kept.is_dir() and not kept.parts[-2].startswith(".")]
            again = _plan_in_a_new_process(fx3.root, revs3[0], revs3[1], Path(store), tables, machine, "import", "3",
                                           products=Path(products))
            expect("a plan over a trimmed store makes its analyses again and selects the same",
                   emptied and all(n == 0 for n in emptied) and again["made"] == runs[0]["made"]
                   and again["stored"] == 0 and again["moved"] == runs[0]["moved"], (emptied, again, runs[0]))
        # Red if a name of the store is written with two contents, by two processes that plan other
        # changes, digest and explain other lanes of one commit, or the same in another order; or a
        # record tree holds a file that is no record (a trim's books, an index, a temporary file).
        with tempfile.TemporaryDirectory(prefix="wz-lane-digest-one-name-") as store, \
                tempfile.TemporaryDirectory(prefix="wz-lane-digest-one-name-out-") as products:
            contents: dict[str, set[str]] = {}
            for how in (("plan", revs3[0], revs3[1]), ("keep", revs3[0], revs3[1], ["C"]),
                        ("plan", revs3[1], revs3[2]), ("keep", revs3[0], revs3[1], ["W"]),
                        ("keep", revs3[0], revs3[1], ["W", "C"]), ("plan", revs3[0], revs3[1])):
                if how[0] == "plan":
                    _plan_in_a_new_process(fx3.root, how[1], how[2], Path(store), tables, machine, "import", "4",
                                           products=Path(products))
                else:
                    _keep_in_a_new_process(fx3.root, how[1], how[2], how[3], Path(store))
                for path in Path(store).rglob("*"):
                    rel = path.relative_to(store)
                    if path.is_file():
                        contents.setdefault(str(rel), set()).add(_sha(path.read_bytes()))
            # Beside the records the shared store holds only the trims' locks, which a copy of a
            # git directory leaves out; an index or a count is the checkout's, in its products.
            locks = sorted(name for name in contents if name.startswith(f"{plan_store.BOOKS}/"))
            twice = sorted(name for name, held in contents.items() if len(held) > 1 and name not in locks)
            stray = sorted(name for name in contents if not name.endswith(".json") and name not in locks)
            expect("a store's name holds one content whoever wrote it, and its record trees hold records alone",
                   len(contents) > 0 and not twice and not stray
                   and all(name.endswith(f"/{plan_store.LOCK}") for name in locks)
                   and any(n.startswith("lane-digest/digests/") for n in contents)
                   and any(n.startswith("lane-digest/explanations/") for n in contents)
                   and any(n.startswith("lane-digest/analyses/") for n in contents), (twice, stray))
    with tempfile.TemporaryDirectory(prefix="wz-lane-digest-reader-") as kept_dir:
        READER_STORE = Path(kept_dir)
        _reader_version.cache_clear()
        fresh = _reader_version()
        kept_file = _reader_file()
        assert kept_file is not None
        doc = json.loads(kept_file.read_text(encoding="utf-8"))
        kept_file.write_text(json.dumps({**doc, "version": "kept"}), encoding="utf-8")
        _reader_version.cache_clear()
        back = _reader_version()
        doc["files"][str(_SELF)][0] += 1
        kept_file.write_text(json.dumps({**doc, "version": "kept"}), encoding="utf-8")
        _reader_version.cache_clear()
        stale = _reader_version()
        # Red if the kept version is not read back while the files keep their size and time, or
        # is read back after one of them changed.
        expect("the reader's version is read back while its files stand, and hashed again after",
               back == "kept" and stale == fresh and str(_SELF) in doc["files"], (fresh, back, stale))
        # Red if the lines name fewer modules than the code imports: a change of the one left out would
        # read records another reader made.
        held = {Path(name) for name in doc["files"]}
        loads = {_SELF.parent / f"{name.split('.')[0]}.py" for path in held
                 for node in ast.walk(ast.parse(path.read_bytes()))
                 for name in ([alias.name for alias in node.names] if isinstance(node, ast.Import) else
                              [node.module] if isinstance(node, ast.ImportFrom) and node.module and not node.level else [])}
        expect("the reader's version is of every module its files import",
               len(held) > 5 and {path for path in loads if path.is_file()} <= held, sorted(map(str, loads - held)))
        READER_STORE = None
        _reader_version.cache_clear()
    moded = ('import argparse\n\nparser = argparse.ArgumentParser()\nparser.add_argument("--a", action="store_true")\n'
             'parser.add_argument("--b", action="store_true")\nargs, rest = parser.parse_known_args()\n'
             'if args.a:\n    print("docs/x.md")\nelif args.b:\n    print("docs/y.md")\nelse:\n    print("docs/z.md")\n')
    spawning = moded.replace('print("docs/x.md")', 'subprocess.run(["python3", "m.py", "--b"])')

    with tempfile.TemporaryDirectory(prefix="wz-lane-digest-texts-") as kept_texts:
        TEXTS_STORE = Path(kept_texts)
        asked = [(moded, None, None), (moded, frozenset({"a"}), None), (moded, None, frozenset()),
                 (spawning, frozenset({"b"}), None), ("def (", None, None)]

        def read_texts() -> list:
            python_refs.cache_clear()
            py_options.cache_clear()
            return [python_refs(*q) for q in asked] + [py_options(moded)]

        made = read_texts()
        before = COUNTS["texts made"]
        back = read_texts()
        files = [_text_file("refs", *q) for q in asked]
        # Red if a field is lost on the way through the store, a text kept is parsed again, or two
        # questions of one text (no option set and the empty one among them) share a file.
        expect("what a text reads is read back from the store as made, one file per question",
               back == made and COUNTS["texts made"] == before and made[-2] is None
               and len(set(files)) == len(files) and all(f is not None and f.is_file() for f in files),
               (back, made, files))
        doc = json.loads(files[0].read_text(encoding="utf-8"))
        files[0].write_text(json.dumps({"result": {**doc["result"], "imports": ["kept"]}}), encoding="utf-8")
        doctored = read_texts()[0]
        files[0].write_text("{", encoding="utf-8")
        unreadable = COUNTS["unreadable"]
        again = read_texts()[0]
        # Red if a kept file is not what a plan reads (it parses the text anyway), or one that
        # does not read back is taken rather than read again.
        expect("a kept reading is what a plan reads, and a file that does not read back is read again",
               doctored is not None and doctored.imports == ["kept"] and again == made[0]
               and COUNTS["unreadable"] == unreadable + 1, (doctored, again))
        questions = [((frozenset({"a"}),), ()), ((), (frozenset({"a"}),)), ((frozenset({"a"}), frozenset({"b"})), ())]

        def read_code() -> list:
            _reached_code.cache_clear()
            return [_reached_code(moded, *q) for q in questions]

        before = COUNTS["texts made"]
        code = read_code()
        once = COUNTS["texts made"] - before
        # Red if what runs and importers reach of a text is parsed for again in the next process, or
        # a run's question and an importer's share a file.
        expect("what is reached of a text is read back from the store as made",
               read_code() == code == [_read_reached_code(moded, *q) for q in questions]
               and COUNTS["texts made"] - before == once == len(questions), (code, once))
        TEXTS_STORE = None
        python_refs.cache_clear()
        py_options.cache_clear()
        _reached_code.cache_clear()
    parses = []
    for i in range(6):
        text = f"def f{i}():\n    return 1\n\n\nNAMED = 'docs/{i}.md'\n# " + "x" * (_PARSED_CHARS // 2)
        python_refs(text, None, frozenset({f"f{i}"}))
        python_refs(text, frozenset())
        parses.append(weakref.ref(_py_text(text).module))
    gc.collect()
    # Red if the parse of a text read, or a table of one module's names, is held for the life of the
    # process: the parses of this directory's tools are gigabytes.
    expect("a parse is let go once later texts are read", [m() is None for m in parses] == [True] * 5 + [False]
           and _PARSED.held <= _PARSED_CHARS, ([m() is None for m in parses], _PARSED.held))

    def moded_reads(text: str, given: frozenset[str]) -> list[str]:
        refs = python_refs(text, given)
        return sorted(p for p, _ in refs.found) if refs is not None else []

    # Red if a run given an option reaches the `else` of its test, or one given none reaches less
    # than every branch it can take, or a run that starts itself with another option is read as
    # this run alone.
    expect("a run given an option reaches its branch alone, unless the run starts another",
           [moded_reads(moded, frozenset({"a"})), moded_reads(moded, frozenset({"b"})),
            moded_reads(moded, frozenset()), moded_reads(spawning, frozenset({"a"}))]
           == [["docs/x.md"], ["docs/y.md"], ["docs/z.md"], ["docs/y.md", "docs/z.md", "m.py"]],
           [moded_reads(moded, frozenset({"a"})), moded_reads(moded, frozenset({"b"})),
            moded_reads(moded, frozenset()), moded_reads(spawning, frozenset({"a"}))])
    intermixed = moded.replace("args, rest = parser.parse_known_args()", "args = parser.parse_intermixed_args()")
    listed = intermixed.replace("parse_intermixed_args()", "parse_intermixed_args(words)")
    # Red if a command line parsed with its options and words intermixed is not read as one, or
    # a list the script builds and parses itself is read as its command line.
    expect("a command line parsed intermixed is read as one, a list the script parses is not",
           [moded_reads(intermixed, frozenset({"b"})), moded_reads(listed, frozenset({"b"}))]
           == [["docs/y.md"], ["docs/x.md", "docs/y.md", "docs/z.md"]],
           [moded_reads(intermixed, frozenset({"b"})), moded_reads(listed, frozenset({"b"}))])
    const_moded = ('import argparse\nimport subprocess\nimport sys\n\nOPT = "--p"\n\nparser = argparse.ArgumentParser()\n'
                   'parser.add_argument(OPT, action="store_true")\nparser.add_argument("--q", action="store_true")\n'
                   'args = parser.parse_args()\nif args.p:\n    print("docs/p.md")\nelif args.q:\n    print("docs/q.md")\n')
    respawned = const_moded + "subprocess.run([sys.executable, __file__, OPT])\n"
    # Red if an option a constant spells is not read as one, the constant's binding is read as a
    # run of the script with it, or a read of its name that runs the script is not.
    expect("an option a module constant spells is read as one, and its name where it is read",
           [moded_reads(const_moded, frozenset({"q"})), moded_reads(respawned, frozenset({"q"}))]
           == [["docs/q.md"], ["docs/p.md", "docs/q.md"]],
           [moded_reads(const_moded, frozenset({"q"})), moded_reads(respawned, frozenset({"q"}))])
    env_text = ('import os\n\nNAME = "CC"\nOWN = "WZ_ROOT"\n\n'
                'a = os.environ.get(NAME)\nb = os.environ.get(OWN, "")\nc = (os.environ if a else {}).get("RUSTFLAGS")\n'
                'd = dict(os.environ)\ne = os.environ["HOME"]\nos.environ["WZ_SET"] = "1"\nos.environ.update(d)\n'
                'f = "QNX_TARGET" in os.environ\ng = os.getenv("CARGO_HOME")\nh = os.environ.get("BX_GRANT_MEM_MB")\n'
                'i = os.environ.get("WZ_TOOL_MEMORY_HELD")\nj = os.environ.get("BX_ACTION")\n')
    got_env = sorted(read.rsplit(" (", 1)[0] for read in (python_refs(env_text) or PyRefs([], [], [], False, {})).environ)
    # Red if a variable the key does not hold, or the whole environment, is read and not said, or
    # a variable the key holds, one that bounds the run or a write of the environment is said.
    expect("a program's reads of the environment its key does not hold are said",
           got_env == ["reads CC of the environment", "reads HOME of the environment",
                       "reads QNX_TARGET of the environment", "reads the whole environment"], got_env)
    # Red if jobs.py, which every pool's count runs through, reads a variable by a name no constant
    # gives: a module that reaches a name by computing it (`sys.modules`) keeps no constants
    # (`_module_constants`), so its reads of WZ_JOBS and the grants read as unnamed and no program
    # that imports it has a key.
    jobs_text = (Path(__file__).resolve().parent / "jobs.py").read_text(encoding="utf-8")
    jobs_env = [(python_refs(text) or PyRefs([], [], [], False, {})).environ
                for text in (jobs_text, jobs_text + '\n_ANY = sys.modules.get("tool_memory")\n')]
    expect("jobs.py reads each variable of the environment by a constant's name, and a computed name unnames them",
           jobs_env[0] == () and any("a variable no constant names" in read for read in jobs_env[1]), jobs_env)
    # Red if a module most programs a lane captures import reads a variable their key does not hold, or
    # by a name that is computed or that a computed name elsewhere in it unnames: none of them then
    # has a key, and a plan runs each every time.
    for shared in ("tool_memory.py", "wz_config.py"):
        shared_env = (python_refs((Path(__file__).resolve().parent / shared).read_text(encoding="utf-8"))
                      or PyRefs([], [], [], False, {})).environ
        expect(f"{shared} names every variable of the environment it reads",
               not any("no constant names" in read or "BX_ACTION" in read for read in shared_env), shared_env)
    # Red if the packaging rule, run by every package build (wz_package, pico_windows_package),
    # reads its caller's whole environment where it reads a few variables of it: its reads are said
    # by line, and none of them may fall in the functions that resolve its prefixes.
    rule_text = (Path(__file__).resolve().parent / "build_normalization.py").read_text(encoding="utf-8")
    rule_lines = {n for f in ast.parse(rule_text).body if isinstance(f, ast.FunctionDef)
                  and f.name in ("resolve_prefixes", "ship_prefixes", "ship_config_dir", "ship_remap")
                  for n in range(f.lineno, (f.end_lineno or f.lineno) + 1)}
    rule_env = [read for read in (python_refs(rule_text) or PyRefs([], [], [], False, {})).environ
                if int(read.rsplit("(line ", 1)[1].rstrip(")")) in rule_lines]
    expect("the packaging rule reads each variable of the environment by its name",
           not any("whole environment" in r or "no constant names" in r for r in rule_env),
           rule_env)
    # Red if loading wz_package.py names that rule (a default, a decorator): every mode of the
    # script, those a lane captures the output of and that build nothing, would reach what the rule
    # reads of the environment and have no key.
    package_text = (Path(__file__).resolve().parent / "wz_package.py").read_text(encoding="utf-8")
    loaded = _lib_reached(ast.parse(package_text), frozenset(), package_text.splitlines())
    expect("loading wz_package.py reaches no packaging rule",
           loaded is not None and not any(isinstance(n, ast.Attribute) and n.attr == "ship_remap" for n in loaded),
           "the whole text" if loaded is None else "ship_remap")
    # A name a function binds itself is not the module's: `tool` runs a program, `f` binds or calls
    # its name. Each form is asked of a module's import (for `f`) and of a script's run.
    def reaches_tool(body: str) -> tuple[bool, bool]:
        module = ast.parse('import subprocess\n\n\ndef tool():\n    subprocess.run(["make-it"])\n\n\n' + body)
        lines_of = ast.unparse(module).splitlines()

        def made(nodes: list[ast.AST] | None) -> bool:
            return nodes is None or any(isinstance(n, ast.Constant) and n.value == "make-it" for n in nodes)

        opts = py_options(body)
        assert opts is not None
        run = ast.parse(ast.unparse(module) + "\n\nf(())\n")
        return made(_lib_reached(module, frozenset({"f"}), lines_of)), made(_py_reached(run, opts, frozenset()))

    # Red if any of these reads as a call of the module's function.
    bound_forms = {
        "a for's variable": "def f(xs):\n    for tool in xs:\n        print(tool)\n",
        "an argument": "def f(tool):\n    print(tool)\n",
        "a keyword argument and the rest": "def f(*tool, **kw):\n    print(tool, kw)\n",
        "an assignment after the read": "def f(xs):\n    while xs:\n        print(tool)\n        tool = xs\n",
        "a with": "def f(x):\n    with x as tool:\n        print(tool)\n",
        "an except": "def f(x):\n    try:\n        x()\n    except OSError as tool:\n        print(tool)\n",
        "a list comprehension": "def f(xs):\n    return [tool for tool in xs if tool]\n",
        "a set comprehension": "def f(xs):\n    return {tool for tool in xs}\n",
        "a dict comprehension": "def f(xs):\n    return {tool: tool for tool in xs}\n",
        "a generator's second loop": "def f(xs):\n    return sorted(y for tool in xs for y in tool)\n",
        "a lambda's argument": "def f(xs):\n    return sorted(xs, key=lambda tool: tool)\n",
        "a := in a comprehension": "def f(xs):\n    return [y for y in xs if (tool := y)], tool\n",
        "an import": "def f(x):\n    import json as tool\n    return tool\n",
        "a function inside": "def f(x):\n    def tool():\n        return x\n    return tool\n",
        "a function around it": "def f(tool):\n    def g():\n        return tool\n    return g\n",
        "a nonlocal": "def f(tool):\n    def g():\n        nonlocal tool\n        tool = 1\n    return g\n",
        "a match": "def f(x):\n    match x:\n        case [tool, *_]:\n            print(tool)\n",
    }
    got = {form: reaches_tool(body) for form, body in bound_forms.items()}
    for form, reached_ in got.items():
        expect(f"a name {form} binds is not the module's", reached_ == (False, False), reached_)
    # Red if a name that is the module's is taken for one a function binds: its build would be in no key.
    module_forms = {
        "a call": "def f(x):\n    tool()\n",
        "one declared global": "def f(x):\n    global tool\n    tool()\n    tool = x\n",
        "one declared global inside a function that binds it":
            "def f(tool):\n    def g():\n        global tool\n        tool()\n    return g\n",
        "a comprehension's first iterable": "def f(x):\n    return [tool for tool in tool()]\n",
        "an argument's default": "def f(x):\n    def g(tool=tool):\n        return tool\n    return g\n",
        "a read beside another function's binding": "def f(x):\n    g(x)\n    tool()\n\n\ndef g(tool):\n    return tool\n",
        "a method's call beside a method of its name":
            "def f(x):\n    class C:\n        def tool(self):\n            return 1\n\n"
            "        def g(self):\n            return tool()\n    return C\n",
        "a class's own read of a name it binds": "def f(x):\n    class C:\n        tool = tool()\n    return C\n",
        "a read after a comprehension bound it": "def f(xs):\n    ys = [tool for tool in xs]\n    return tool(), ys\n",
    }
    got = {form: reaches_tool(body) for form, body in module_forms.items()}
    for form, reached_ in got.items():
        expect(f"the module's name is read as its own: {form}", reached_ == (True, True), reached_)
    # Red if `tier_findings` lets an opaque lane gate a landing, or refuses an opaque postsubmit
    # lane or a presubmit lane whose inputs are declared.
    tiered = {lane: lane_decl.LaneDecl(lane, "layer_x", "D", "", (), (), (), "", tier)
              for lane, tier in (("P", "presubmit"), ("Q", "postsubmit"), ("R", "presubmit"))}
    got = tier_findings(tiered, {"P": ["no package a", "no package b"], "Q": ["w"], "Z": ["w"]})
    expect("an opaque lane is refused presubmit, and only that lane, with why it is opaque",
           len(got) == 1 and got[0].startswith("lane P is presubmit and opaque")
           and got[0].endswith("; no package a; no package b"), got)
    stale_tree = MemoryTree(lane_graph.FIXTURE, lane_graph.FIXTURE_LINKS)
    stale = {lane: lane_decl.LaneDecl(lane, "layer_x", "D", "", (), (), (spec,), "", tier) for lane, spec, tier in
             (("P", "crates:app", "presubmit"), ("Q", "crates:gone", "postsubmit"), ("R", "gone:*", "presubmit"))}
    got = declaration_findings(stale, stale_tree, lane_graph.workspaces(stale_tree))
    # Red if a postsubmit lane's stale declaration is passed over, as its opacity is.
    expect("a package no workspace has is refused in a lane of either tier",
           [f.split(";")[0] for f in got] == ["lane Q: package `crates:gone` is a local package of no workspace",
                                              "lane R: package `gone:*` is a local package of no workspace"], got)
    # Red if `--check` reads a lane of legs whole beside the legs, or leaves a lane or a leg unread.
    units_asked = _asked_of_lanes(["C0", "C7", "C1bnl", "C1mc"],
                                  [("C0", "a"), ("C0", "b"), ("C7", None), ("C1bnl", "core.x"), ("C1mc", None)])
    expect("a lane parted by its legs is read by them, and any other whole",
           {"C0", "C1mc"} <= set(runci_plan.LEG_PARTED) and not {"C7", "C1bnl"} & set(runci_plan.LEG_PARTED)
           and units_asked == {"C0": [("C0", "a"), ("C0", "b")], "C7": [("C7", None)], "C1bnl": [("C1bnl", None)],
                               "C1mc": [("C1mc", None)]}, units_asked)
    # Red if a program's run is not keyed by what it reads (`program_digest`): a source it does not
    # read moves its key, or a file it names, a manifest it asks cargo about, its code or its words
    # do not; or if a kept output is not read back by its key alone (`stored_output`).
    with Fixture() as fx4, tempfile.TemporaryDirectory() as kept_programs:
        PROGRAMS_STORE = Path(kept_programs)
        prog = ('import subprocess\n\nNOTES = "docs/notes/a.md"\nprint(open(NOTES).read())\n\n'
                'subprocess.run(["cargo", "metadata", "--no-deps"], check=True)\n')
        run = ["python3", "scripts/lib/q.py"]
        in_dir = 'import subprocess\n\nsubprocess.run(["cargo", "metadata"], cwd="crates/core/src", check=True)\n'
        env_prog = 'import os\n\nprint(os.environ.get("CC", ""))\n'
        base4 = fx4.commit({**FIXTURE, "scripts/lib/q.py": prog, "scripts/lib/d.py": in_dir, "scripts/lib/e.py": env_prog},
                           lane_graph.FIXTURE_LINKS)
        ctx4 = context(fx4.root, base4)

        def guarded(*programs: str) -> int:
            with contextlib.redirect_stderr(io.StringIO()):
                return _guard_programs(fx4.root, ctx4, programs=programs, source="crates/core/src/inner.rs", keyed=(), unkeyed=(),
                                       env_reader=reader)

        # Red if the guard passes a program a source line moves (one that names the directory the
        # sources are in) or one with no key, or fails one that reads the graph alone.
        expect("the program guard holds a graph reader and finds a directory reader and a builder",
               [guarded("scripts/lib/q.py"), guarded("scripts/lib/d.py"), guarded("scripts/lib/build.py"),
                guarded("scripts/lib/q.py", "scripts/lib/d.py")] == [0, 1, 1, 1],
               [guarded(p) for p in ("scripts/lib/q.py", "scripts/lib/d.py", "scripts/lib/build.py")])

        def unguarded(*commands: str) -> int:
            with contextlib.redirect_stderr(io.StringIO()):
                return _guard_programs(fx4.root, ctx4, programs=(), source="crates/core/src/inner.rs", keyed=(), unkeyed=commands,
                                       env_reader=reader)

        # Red if the guard passes a run it holds keyless that has a key, or that has none for
        # another reason than the environment it reads, or fails one that reads the environment.
        expect("the program guard holds a run that reads the environment keyless",
               [unguarded("scripts/lib/e.py"), unguarded("scripts/lib/q.py"), unguarded("scripts/lib/build.py")]
               == [0, 1, 1])

        def keyed_only(*commands: str) -> int:
            with contextlib.redirect_stderr(io.StringIO()):
                return _guard_programs(fx4.root, ctx4, programs=(), source="crates/core/src/inner.rs", keyed=commands,
                                       unkeyed=(), env_reader=reader)

        # Red if the guard finds a keyed run that reads a source, or passes one with no key.
        expect("the program guard holds a run keyed whatever it reads",
               [keyed_only("scripts/lib/d.py"), keyed_only("scripts/lib/e.py"), keyed_only("scripts/lib/build.py")]
               == [0, 1, 1])

        channel4 = _tree_env(_tree(fx4.root, base4))[0]
        held4 = _MACHINE.pop(channel4, None)
        _MACHINE[channel4] = _one_machine(channel4)
        built = ["python3", "scripts/lib/build.py"]
        try:
            with tempfile.TemporaryDirectory() as kept_keys:
                PROGRAM_KEYS_STORE = Path(kept_keys)
                read0 = COUNTS["program keys read"]
                made = [program_digest(fx4.root, base4, "scripts/lib/q.py", run),
                        program_digest(fx4.root, base4, built[1], built)]
                why = UNKEYED.pop((built[1], tuple(built), ""), None)
                back = [program_digest(fx4.root, base4, "scripts/lib/q.py", run),
                        program_digest(fx4.root, base4, built[1], built)]
                # Red if a key is not read back at the commit it was made at, reads back another
                # key than a run with no store makes, or a run with none loses why it has none.
                expect("a program's key is kept by its commit and read back with why one has none",
                       made[0] is not None and back == made == [program_digest(
                           fx4.root, base4, "scripts/lib/q.py", run, env_reader=_one_machine), None]
                       and COUNTS["program keys read"] == read0 + 2 and why
                       and UNKEYED.get((built[1], tuple(built), "")) == why, (made, back, why))
        finally:
            PROGRAM_KEYS_STORE = None
            _MACHINE.pop(channel4, None)
            if held4 is not None:
                _MACHINE[channel4] = held4

        def pd(rev: str, path: str = "scripts/lib/q.py", argv: list[str] = run, **kw) -> str | None:
            return program_digest(fx4.root, rev, path, argv, env_reader=reader, **kw)

        key = pd(base4)
        source4 = fx4.commit({"crates/core/src/inner.rs": "pub fn j() {}\n", "crates/core/src/lib.rs": "pub fn k() {}\n"})
        target4 = fx4.commit({"crates/core/tests/t.rs": "#[test]\nfn t() {}\n"})
        notes4 = fx4.commit({"docs/notes/a.md": "b\n"})
        manifest4 = fx4.commit({"tool/Cargo.toml": FIXTURE["tool/Cargo.toml"] + "\n[features]\nx = []\n"})
        code4 = fx4.commit({"scripts/lib/q.py": prog + "print(1)\n"})
        keys = [pd(rev) for rev in (source4, notes4, manifest4, code4)]
        expect("a source the program does not read leaves its key, whatever its graph discovers in it",
               key is not None and keys[0] == key, (key, keys))
        expect("a target cargo discovers that was not there moves the key of a program that asks about the graph",
               pd(target4) not in (None, key))
        expect("a file it names, a manifest of the graph it asks about and its code each move its key",
               None not in keys and len(set(keys)) == 4, keys)
        expect("its words, its variables and its directory are in its key",
               len({key, pd(base4, argv=[*run, "--x"]), pd(base4, env=["A=1"]), pd(base4, cwd="crates")}) == 4)

        def pd_in(name: str) -> str | None:
            held = os.environ.get(name)
            os.environ[name] = "lane-digest-selftest"
            try:
                return pd(base4)
            finally:
                if held is None:
                    del os.environ[name]
                else:
                    os.environ[name] = held

        # Red if a key holds what bounds the run: the id of the process that holds the planner to its
        # memory is another every plan, so no plan would read back what another one ran.
        expect("what bounds a run's memory is in no key, and the tree's own variables are",
               pd_in("WZ_TOOL_MEMORY_HELD") == key != pd_in("WZ_LANE_DIGEST_SELFTEST"), key)
        expect("a program that builds, and a path that is no python program of the tree, have no key",
               pd(base4, "scripts/lib/build.py", ["python3", "scripts/lib/build.py"]) is None
               and pd(base4, "scripts/lib/none.py") is None and pd(base4, "docs/other.md") is None)
        # Red if a program with no key is not said why, which leaves its run every plan unexplained.
        expect("a program with no key says why", [
            UNKEYED.get((p, tuple(a), "")) for p, a in (("scripts/lib/build.py", ["python3", "scripts/lib/build.py"]),
                                                       ("scripts/lib/none.py", run), ("docs/other.md", run))]
            == ["it builds core 0.1.0", "it is not in the tree", "it is no python program"],
            UNKEYED)
        held4 = _MACHINE.pop(channel4, None)
        _MACHINE[channel4] = _one_machine(channel4)
        try:
            with tempfile.TemporaryDirectory() as kept_keys:
                PROGRAM_KEYS_STORE = plan_store.store("lane-digest/program-keys",
                                                      {plan_store.ENV: kept_keys, "WZ_ARTIFACT_ROOT": kept_keys})
                revs = (base4, source4, target4, notes4)
                fresh = [program_digest(fx4.root, rev, "scripts/lib/q.py", run, env_reader=_one_machine) for rev in revs]
                kept_keys_read = []
                got = []
                for rev in revs:
                    before = COUNTS["program keys read"]
                    got.append(program_digest(fx4.root, rev, "scripts/lib/q.py", run))
                    kept_keys_read.append(COUNTS["program keys read"] - before)
                # Red if a key is not carried to a commit where nothing its record read moved (a
                # source it does not read), or is carried where a path came (a target cargo
                # discovers) or a path it read moved (a file it names).
                expect("a program's key is carried where nothing it read moved, and made anew elsewhere",
                       got == fresh and None not in got and kept_keys_read == [0, 1, 0, 0],
                       (got, fresh, kept_keys_read))
        finally:
            PROGRAM_KEYS_STORE = None
            _MACHINE.pop(channel4, None)
            if held4 is not None:
                _MACHINE[channel4] = held4
        # A gate's run through the wrapper is keyed by the wrapper, the sources of what it builds and
        # what the gate's port declares a run of it reads.
        wrapper = 'cd "$(dirname "$0")/.."\ncargo build --release -q -p support --manifest-path crates/Cargo.toml\n'
        declared = ('pub const READS: Reads = Reads {\n    graph: true,\n    paths: &["docs/notes"],\n'
                    '    env: &["WZ_NOTES"],\n    outside: &["the upstream checkout"],\n};\n')
        home = ('pub const READS: Reads = Reads {\n    graph: false,\n    paths: &[],\n    env: &["HOME"],\n'
                '    outside: &[],\n};\n')
        gates5 = fx4.commit({WZ_VERIFY: wrapper, gate_port("g"): "pub struct G;\n\n" + declared,
                             gate_port("h"): "pub struct H;\n", gate_port("e"): "pub struct E;\n\n" + home,
                             gate_port("o"): "pub struct O;\n\n" + declared.replace("    env: &[\"WZ_NOTES\"],\n", "")})
        gate_run = ["bash", WZ_VERIFY, "g"]
        gate_key = pd(gates5, WZ_VERIFY, gate_run)
        steps5 = [("crates/core/src/inner.rs", "pub fn m() {}\n"), ("docs/notes/a.md", "d\n"),
                  ("crates/support/src/lib.rs", "pub fn h() { }\n"),
                  ("tool/Cargo.toml", lane_graph.FIXTURE["tool/Cargo.toml"] + "\n[features]\ny = []\n"),
                  (gate_port("g"), "pub struct G2;\n\n" + declared), (WZ_VERIFY, wrapper + "true\n")]
        gate_keys = [pd(fx4.commit({p: t}), WZ_VERIFY, gate_run) for p, t in steps5]
        # Red if a source the gate does not read moves its key, or if a path its port declares, the
        # source of the binary, a manifest of the graph it declares, its port or the wrapper leaves it.
        expect("a gate's run is keyed by the wrapper, the binary's sources and what its port declares",
               gate_key is not None and gate_keys[0] == gate_key and None not in gate_keys
               and all(a != b for a, b in zip(gate_keys, gate_keys[1:])), (gate_key, gate_keys))
        expect("a gate run's words are in its key",
               pd(gates5, WZ_VERIFY, [*gate_run, "--x"]) not in (None, gate_key))
        no_gates = [["bash", WZ_VERIFY, "h"], ["bash", WZ_VERIFY, "none"], ["bash", WZ_VERIFY],
                    ["bash", WZ_VERIFY, "o"], ["bash", WZ_VERIFY, "e"]]
        # Red if a gate whose port declares nothing, one with no port, a wrapper run naming no gate,
        # a declaration short of the variables it reads or one reading a variable no program's key
        # holds is keyed, or is not said why: a plan would read back what reads it does not know.
        expect("a gate run with no declaration, or one reading what no key holds, has no key, and says why",
               [pd(gates5, WZ_VERIFY, a) for a in no_gates] == [None] * 5
               and [UNKEYED.get((WZ_VERIFY, tuple(a), "")) for a in no_gates]
               == ["the port of h declares no READS this reader reads", f"no gate none is in {GATE_PORTS}",
                   f"it names no gate of {GATE_PORTS}", "the port of o declares no READS this reader reads",
                   f"{gate_port('e')}: reads HOME of the environment"], UNKEYED)
        # The wrapper finds its binary through a program that is handed the whole environment.
        finds = 'import os\nprint(sorted(dict(os.environ)))\n'
        found5 = fx4.commit({"scripts/lib/finds.py": finds, WZ_VERIFY: "python3 scripts/lib/finds.py\n" + wrapper})
        found_keys = [pd(rev, WZ_VERIFY, gate_run) for rev in (found5, fx4.commit({"scripts/lib/finds.py": finds + "\n"}))]
        # Red if what that program reads of the environment leaves a gate's run without a key, if its
        # text is out of the key, or if a gate reading what no key holds is keyed behind it.
        expect("a program the wrapper finds its binary with is in the key, and its environment is not the gate's",
               None not in found_keys and found_keys[0] != found_keys[1]
               and pd(found5, WZ_VERIFY, ["bash", WZ_VERIFY, "e"]) is None, (found_keys, UNKEYED))
        # A run of a gate's selftest alone reads what the port declares of it apart, where it does.
        own = ("\npub const SELFTEST_READS: Reads = Reads {\n    graph: false,\n    paths: &[\"docs/own\"],\n"
               "    env: &[],\n    outside: &[],\n};\n")
        gates6 = fx4.commit({gate_port("s"): "pub struct S;\n\n" + declared + own, "docs/own/f.md": "o\n"})
        modes6 = [["bash", WZ_VERIFY, "s", SELFTEST], ["bash", WZ_VERIFY, "s", "--check"],
                  ["bash", WZ_VERIFY, "g", SELFTEST], ["bash", WZ_VERIFY, "s", SELFTEST, "--check"]]
        revs6 = [gates6, fx4.commit({"docs/notes/a.md": "e\n"}), fx4.commit({"docs/own/f.md": "p\n"})]
        keys6 = [[pd(rev, WZ_VERIFY, argv) for rev in revs6] for argv in modes6]
        moved6 = [(k[0] != k[1], k[1] != k[2]) for k in keys6]
        # Red if the selftest alone is keyed by what only the gate's other runs read, or not by what
        # its own declaration names; or if a run of another mode, or a port that declares no
        # selftest of its own, is keyed by the selftest's declaration.
        expect("a gate's selftest alone is keyed by its own declaration, every other run by READS",
               None not in sum(keys6, []) and moved6 == [(False, True), (True, False), (True, False), (True, False)],
               (moved6, keys6))
        shell_runs = {'bash scripts/wz-verify.sh s --selftest\n': [("s", True)],
                      'bash "scripts/wz-verify.sh" "s" "--selftest" >/dev/null\n': [("s", True)],
                      'bash scripts/wz-verify.sh s --selftest 2>&1\n': [("s", False)],
                      'bash scripts/wz-verify.sh s --selftest --check; bash scripts/wz-verify.sh g\n':
                          [("s", False), ("g", False)],
                      'x=$(bash scripts/wz-verify.sh s --selftest)\n': [("s", True)],
                      'bash scripts/wz-verify.sh s "$mode"\n': [("s", False)]}
        got_runs = {line: [(g, _selftest_alone(w.split())) for g, w in _GATE_RUN.findall(line)] for line in shell_runs}
        wrapped = {'ln -s -- "$a/wz-verify.sh" "$b"\n': ([], False), 'x || rm -f "$a/wz-verify.sh" "$b"\n': ([], False),
                   'cp scripts/wz-verify.sh other\n': ([], False),
                   'rm -f a; bash scripts/wz-verify.sh "$g"\n': ([], True),
                   'bash scripts/wz-verify.sh g; rm -f "$b"\n': (["g"], False),
                   'rm -f "$(bash scripts/wz-verify.sh "$g")"\n': ([], True),
                   'rm -f `bash scripts/wz-verify.sh g`\n': (["g"], False),
                   'mv a b && bash scripts/wz-verify.sh g\n': (["g"], False),
                   'do_rm x "$a/wz-verify.sh" "$b"\n': ([], True)}
        got_wrapped = {line: ([g for g, _ in _wrapper_runs(line)[0]], bool(_wrapper_runs(line)[1])) for line in wrapped}
        # Red if a file a command moves is read as a gate's run, or a run beside such a command, or put
        # in it, is not.
        expect("a command that moves the wrapper runs no gate, and what stands beside it does", got_wrapped == wrapped,
               got_wrapped)
        # Red if a shell line's run reads as the selftest alone where a word beside the mode (a
        # redirection's descriptor, another mode, an expansion) may run more, or not where it is.
        expect("a shell line's gate run is read with the mode its words run", got_runs == shell_runs, got_runs)
        ctx5 = context(fx4.root, gates5)
        with contextlib.redirect_stderr(io.StringIO()):
            gate_guard = [_guard_programs(fx4.root, ctx5, programs=(f"{WZ_VERIFY} {g}",), source="crates/core/src/inner.rs",
                                          keyed=(), unkeyed=(), env_reader=reader) for g in ("g", "h")]
        # Red if the guard reads a gate's run as a python program, or passes one with no key.
        expect("the program guard holds a declared gate's run and finds one with no declaration", gate_guard == [0, 1],
               gate_guard)
        store_output(key, run, "out\n")
        store_output(keys[1], run, 2)
        expect("a run's output and a failed run's exit are read back by its key, and by no other",
               stored_output(key) == "out\n" and stored_output(keys[1]) == 2 and stored_output(keys[2]) is None
               and stored_output("not a key") is None)
        PROGRAMS_STORE = None
    # Red if a function a lane defines in its body reads none of the lane's bindings, or a variable
    # bound twice is read as either value.
    scoped_text = ('layer_x() {\n    local base="a,b"\n    local feats="$base,c"\n    local twice=p\n    twice=q\n'
                   '    _neg() {\n        cargo test -p x --features "$feats"\n        cargo test -p x --features "$twice"\n'
                   '    }\n}\n')
    expect("a text's bindings made once are its constants, a binding made twice is none",
           dict(text_constants(scoped_text)) == {"base": "a,b", "feats": "a,b,c"}, text_constants(scoped_text))
    nested = dict(units(scoped_text))["_neg"]
    expect("a function defined in a body reads its features through the body's constants",
           [(c.features, c.unread_features) for c in cargo_calls(nested, text_constants(scoped_text))]
           == [(("a", "b", "c"), ""), (None, "$twice")]
           and [c.features for c in cargo_calls(nested)] == [None, None],
           cargo_calls(nested, text_constants(scoped_text)))
    # Red if a loop over the forms a lane binds from the table is not read as one build of each.
    forms_lane = ('layer_q() {\n    local -a names feats\n    _runci_forms_into names feats planes one || return 1\n'
                  '    for i in "${!feats[@]}"; do\n'
                  '        _runci_leg "b.${names[i]}" -- cargo build -p x --no-default-features --features "${feats[i]}"\n'
                  '    done\n}\n')
    forms_table = '# t\n\n"base one" = "a"\n"forms planes" = "p"\n"forms planes m" = "b"\n"forms planes n" = ""\n'
    unrolled = declared_forms(forms_lane, forms_table)
    expect("a loop over a declared set is one build of each form, on its base",
           [c.features for c in cargo_calls(unrolled)] == [("a", "b"), ("a",)]
           and '"b.m"' in unrolled and '"b.n"' in unrolled, unrolled)
    declared = forms_lane.replace("    local -a names feats\n", "    names=()\n    local -a feats=()\n")
    expect("an array declared empty before the set fills it is bound by the set alone",
           [c.features for c in cargo_calls(declared_forms(declared, forms_table))] == [("a", "b"), ("a",)],
           declared_forms(declared, forms_table))
    two = forms_lane.replace("    for i", "    _runci_forms_into names more planes || return 1\n    for i").replace(
        '"${feats[i]}"', '"${feats[i]}" --target "${more[i]}"')
    two_unrolled = declared_forms(two, forms_table)
    expect("every array the table bound is read at the loop's index",
           '"a,b" --target "b"' in two_unrolled and '"a" --target ""' in two_unrolled, two_unrolled)
    for what, table_text, lane_text in (
            ("a set the table does not hold", forms_table.replace("planes", "other"), forms_lane),
            ("an array the lane binds another way too", forms_table,
             forms_lane.replace("    done\n", "    done\n    feats=(z)\n")),
            ("an array the lane empties after the set filled it", forms_table,
             forms_lane.replace("    for i", "    feats=()\n    for i")),
            ("an array the lane binds to words before the set fills it", forms_table,
             forms_lane.replace("    _runci_forms_into", "    feats=(z)\n    _runci_forms_into"))):
        kept = declared_forms(lane_text, table_text)
        expect(f"{what} leaves the loop unread", kept == lane_text
               and [c.features_known for c in cargo_calls(kept)] == [False], kept)
    of_table = ('# t\n\n"forms arms" = "a"\n"forms arms m" = "p,q"\n"forms arms n" = "abi/r"\n'
                '"forms same" = "s"\n"forms same x" = "w"\n"forms same y" = "w"\n')
    of_lane = ('f() {\n    _runci_form_of lit arms m || return 1\n    cargo build -p x --features "$lit"\n'
               '    _runci_form_of one same "$t"\n    cargo build -p x --features "$one"\n'
               '    _runci_form_of open arms "$1" || return 1\n    cargo build -p x --features "$open"\n'
               '    _runci_form_of gone arms z\n    cargo build -p x --features "$gone"\n}\n')
    of_read = [(c.features, c.unread_features) for c in cargo_calls(declared_form_values(of_lane, [of_table]))]
    # Red if a form a lane binds is not read as its features, a member no word names is read as
    # one form where the set's forms differ, or one the set lacks as any.
    expect("a form a lane binds by its member is that form's features, and none where a word decides it",
           of_read == [(("p", "q"), ""), (("w",), ""), (None, "$1"), (None, "$gone")], of_read)
    expect("a lane reads the table that holds the set it names, and not the other",
           forms_tables_read(of_lane, {"a.toml": of_table, "b.toml": '# t\n\n"forms o" = "o"\n"forms o k" = "k"\n'})
           == {"a.toml"})
    fcalls = cargo_calls('cargo test -p wz-capi-coop --features "x y" -F z,w --no-default-features -- --features advanced\n'
                         'cargo build -p b --all-features\ncargo build -p c --features "$F"\ncargo build -p d\n'
                         "F2=m\ncargo test -p e --features=$F2\n")
    # Red if a computed value is read as known, or `--all-features` as unknown.
    expect("a call's features are known unless a value is computed",
           [c.features_known for c in fcalls] == [True, True, False, True, True], fcalls)
    # Red if a computed or an all-features value narrows a build, or words after `--` are read.
    expect("a call's features are read, and every one where they are computed or all asked",
           [(c.features, c.default) for c in fcalls] == [(("x", "y", "z", "w"), False), (None, True), (None, True),
                                                       ((), True), (("m",), True)], fcalls)
    feat_runci = _RUNCI_FIXTURE.replace(
        'exit "$overall"', 'layer_f_feat() {\n    (cd feat && cargo test -p top) || return 1\n}\n'
        'layer_f_forms() {\n    (cd feat && cargo test -p top) || return 1\n'
        '    (cd feat && cargo build -p top --no-default-features --features x) || return 1\n'
        '    (cd feat && cargo build -p top --features "$F") || return 1\n'
        '    local one=x\n'
        '    _ff_check() {\n        (cd feat && cargo check -p top --no-default-features --features "$1")\n    }\n'
        '    _ff_doc() {\n        local f="$1"\n        (cd feat && cargo clippy -p top --no-default-features --features "$f")\n    }\n'
        '    _ff_check x,x || return 1\n    _ff_doc "$one" || return 1\n'
        '    local -a tn tf\n    _runci_forms_into tn tf fset || return 1\n    for i in "${!tf[@]}"; do\n'
        '        (cd feat && cargo build -p top --no-default-features --features "${tf[i]}") || return 1\n'
        '    done\n'
        '    local lit same nope\n    _runci_form_of lit dset y || return 1\n'
        '    (cd feat && cargo build -p top --no-default-features --features "$lit") || return 1\n'
        '    _ff_arm() {\n        local got\n        _runci_form_of got dset "$1" || return 1\n'
        '        (cd feat && cargo test -p top --no-default-features --features "$got")\n    }\n'
        '    _ff_arm z || return 1\n'
        '    _runci_form_of same eset "$mystery" || return 1\n'
        '    (cd feat && cargo check -p top --no-default-features --features "$same") || return 1\n'
        '    _runci_form_of nope dset "$mystery" || return 1\n'
        '    (cd feat && cargo build -p top --no-default-features --features "$nope") || return 1\n}\n'
        'run_layer F layer_f_feat || overall=1\nrun_layer FF layer_f_forms || overall=1\nexit "$overall"')
    feat_decl = (_DECL_FIXTURE + '\n[[lane]]\nid = "F"\nfn = "layer_f_feat"\nclass = "D"\n'
                 '\n[[lane]]\nid = "FF"\nfn = "layer_f_forms"\nclass = "D"\n')
    ff_derived = ('# GENERATED\n\n"forms dset" = "d"\n"forms dset y" = "y"\n"forms dset z" = "zz"\n'
                  '"forms eset" = "e"\n"forms eset p" = "w"\n"forms eset q" = "w"\n')
    with Fixture() as fx6:
        frevs = [fx6.commit({**FIXTURE, **lane_graph.FEATURE_FIXTURE, RUNCI: feat_runci, lane_decl.DECL_PATH: feat_decl,
                             row_table.LANE_FORMS: '# t\n\n"forms fset" = "f"\n"forms fset a" = "x"\n"forms fset b" = ""\n',
                             row_table.LANE_FORMS_DERIVED: ff_derived,
                             "feat/never/src/lib.rs": "pub fn n() {}\n", "feat/deep/src/lib.rs": "pub fn d() {}\n",
                             "feat/imp/src/lib.rs": "pub fn i() {}\n"}, lane_graph.FIXTURE_LINKS)]

        def fmoved(files: dict[str, str], lane: str) -> bool:
            frevs.append(fx6.commit(files))
            return digest(fx6.root, frevs[-2], lane, env_reader=reader) != digest(fx6.root, frevs[-1], lane, env_reader=reader)
        # Red if the lane's inputs are the lock's closure (`asks` not passed to `lane_graph.inputs`).
        expect("a source of an optional dependency the lane's features leave off does not move it",
               not fmoved({"feat/never/src/lib.rs": "pub fn n2() {}\n"}, "F"))
        expect("one its features turn on does", fmoved({"feat/deep/src/lib.rs": "pub fn d2() {}\n"}, "F"))
        # Red if every member's manifest is an input of every lane (`workspace_files`).
        expect("the manifest of a member outside the closure does not move it",
               not fmoved({"feat/imp/Cargo.toml": lane_graph.FEATURE_FIXTURE["feat/imp/Cargo.toml"] + "# note\n"}, "F"))
        expect("the workspace's own manifest does",
               fmoved({"feat/Cargo.toml": lane_graph.FEATURE_FIXTURE["feat/Cargo.toml"] + "# note\n"}, "F"))
        # Red if a lane's calls are merged into one form (`_Reach.asks`), or a computed value is
        # read as no feature: each call is its own resolution of features.
        forms = sorted(((f.root, f.sub, f.keys, f.ask.features, f.ask.default, f.ask.dev)
                        for f in lane_forms(context(fx6.root, frevs[-1]), "FF")),
                       key=lambda f: (f[1], f[3] is not None, sorted(f[3] or ())))
        top = sorted({k for f in lane_forms(context(fx6.root, frevs[-1]), "FF") for k in f.keys})
        step_forms = text_forms(context(fx6.root, frevs[-1]),
                                'cd feat && cargo build -p top --features x\ncargo build -p top --features "$Q"\n'
                                "cargo fmt --all\n")
        expect("a step's cargo call is a form when its words are read, and none when they are computed",
               [(f.root, f.sub, f.ask.features) for f in step_forms] == [("feat", "build", frozenset({"x"}))],
               step_forms)
        step_unnamed = text_unnamed(context(fx6.root, frevs[-1]), 'cd feat && cargo build -p top --features "$Q"\n')
        expect("and the computed one is unnamed", [(r, s) for r, s, _ in step_unnamed] == [("feat", "build")],
               step_unnamed)
        expect("each cargo call of a lane is one form, its features and default set as it asks them, "
               "and a call whose features are computed is none",
               len(top) == 1 and [(s, fs, d, dev) for _, s, _, fs, d, dev in forms]
               == [("build", frozenset(), False, False), ("build", frozenset({"x"}), False, False),
                   ("build", frozenset({"y"}), False, False), ("check", frozenset({"w"}), False, False),
                   ("check", frozenset({"x"}), False, False),
                   ("clippy", frozenset({"x"}), False, False), ("test", frozenset(), True, True),
                   ("test", frozenset({"zz"}), False, True)]
               and all(r == "feat" for r, *_ in forms), forms)
        # Red if a call whose features alone a function's parameters decide is read before its
        # callers give them, a caller's word the lane binds once is not that value, or a loop over
        # the forms the table declares is not read as one build of each.
        # Red, too, if a form a lane binds by its member is not that form's features (`lit`, and
        # `got` through the word `_ff_arm` is given), one whose member is unread is not the list
        # every form of its set holds (`same`), or is read as any list where they differ (`nope`).
        ff_unnamed = lane_unnamed(context(fx6.root, frevs[-1]), "FF")
        expect("a function's parameter in a call's features is the word each call of it gives",
               sorted(s.split()[0] for _, s, _ in ff_unnamed) == ["build", "build"]
               and sum("$mystery" in s for _, s, _ in ff_unnamed) == 1, ff_unnamed)
        # Red if the rows of the derived table a lane reads do not move it (`forms_tables_read`).
        expect("a row of the derived table a lane reads moves it",
               fmoved({row_table.LANE_FORMS_DERIVED: ff_derived.replace('"forms dset y" = "y"', '"forms dset y" = "y2"')},
                      "FF"))
    with Fixture() as fx7:
        core_src = ('pub fn f() {}\nconst G: &str = include_str!("../../../gen/core.txt");\n'
                    '#[cfg(test)]\nmod t {\n    fn t() {}\n}\n')
        brevs = [fx7.commit({**FIXTURE, "crates/core/src/lib.rs": core_src, "gen/core.txt": "g\n",
                             "scripts/lib/runner.py": "print(1)\n"}, lane_graph.FIXTURE_LINKS)]
        app_call = Call("check", ("app",), None, False, "crates", "", (), True)
        core_call = Call("check", ("core",), None, False, "crates", "", (), True)
        lints = ["python3", "scripts/lib/runner.py", "--", "cargo", "clippy", "-p", "app"]
        plain = ["python3", "scripts/lib/runner.py", "--", "cargo", "check", "-p", "app"]

        def per_channel(channel: str | None) -> dict[str, str]:
            return {**machine, "rustc": f"rustc of {channel}"}

        def bd(rev: str, call: Call, argv: list[str] = plain, channel: str | None = None) -> str:
            return build_digest(fx7.root, rev, call, argv=argv, runner="scripts/lib/runner.py", channel=channel,
                                env_reader=per_channel)

        def bmoved(files: dict[str, str | None], call: Call) -> bool:
            brevs.append(fx7.commit(files))
            return bd(brevs[-2], call) != bd(brevs[-1], call)

        b0 = brevs[0]
        brec = build_record(fx7.root, b0, app_call, argv=plain, runner="scripts/lib/runner.py", env_reader=per_channel)
        # Red if a build's key is a lane's schema, or its record does not recompute it.
        expect("a build's record recomputes its key, under a schema word of its own",
               brec["schema"] == BUILD_SCHEMA and digest_of(brec) == bd(b0, app_call)
               and re.fullmatch(r"[0-9a-f]{64}", bd(b0, app_call)) is not None, brec.get("schema"))
        # Red if the key lists files of the tree beyond the build's closure and what it names.
        bfiles = {row[0] for row in brec["inputs"].get("files", [])}
        expect("a build's inputs are its closure and what the closure names",
               {"crates/app/src/main.rs", "crates/core/src/lib.rs", "gen/core.txt", "crates/Cargo.toml"} <= bfiles
               and not ({"crates/leaf/src/lib.rs", "tool/src/main.rs", "README.md"} & bfiles)
               and any(e.startswith("crates: core ") for e in brec["inputs"].get("lock", [])), sorted(bfiles))
        # Red if a build's key holds the machine that plans it.
        expect("a build's key holds no machine identity", "machine" not in brec["env"].get("machine", {"machine": 1}),
               brec["env"])
        # Red if two builds that differ only in their command (a lint, a subcommand) share a key.
        expect("two commands at one tree have two keys", bd(b0, app_call, lints) != bd(b0, app_call))
        # Red if a toolchain a shape names is read as the tree's pin: its compiler is not the pin's.
        expect("a build on another toolchain reads that toolchain",
               bd(b0, app_call, channel="nightly") != bd(b0, app_call))
        # Red if `named_reach` is left out: the generated file a dependency includes keeps the key.
        expect("a file the closure names outside its packages moves the build",
               bmoved({"gen/core.txt": "g2\n"}, app_call))
        # Red if a lane's analysis leaves out what its builds' closure names outside its packages.
        brevs.append(fx7.commit({"gen/core.txt": "g3\n"}))
        expect("a file the closure names outside its packages moves the lane that builds it",
               digest(fx7.root, brevs[-2], "C", env_reader=reader) != digest(fx7.root, brevs[-1], "C", env_reader=reader))
        expect("a package outside the closure does not", not bmoved({"crates/leaf/src/lib.rs": "pub fn g2() {}\n"},
                                                                  app_call))
        # What a compile alone opens of what its record lists. Red if a file a source only names is still listed, or if one it
        # includes, one its build script names or the script itself is left out; the test of the tool's lane reads the name.
        core_toml = lane_graph.FIXTURE["crates/core/Cargo.toml"]
        brevs.append(fx7.commit({
            "crates/core/Cargo.toml": core_toml.replace('version = "0.1.0"', 'version = "0.1.0"\nbuild = "build.rs"', 1) + "\n[features]\nwide = []\n",
            "crates/core/build.rs": 'fn main() { println!("cargo:rerun-if-changed=../../gen/built.txt"); let _ = "../../gen/built.txt"; }\n',
            "crates/core/src/lib.rs": core_src + 'pub const N: &str = "../../gen/said.txt";\n#[cfg(feature = "wide")]\nmod wide;\n',
            "crates/core/tests/wide_run.rs": '#![cfg(feature = "wide")]\n#[cfg(feature = "wide")]\nmod help;\n',
            "crates/core/tests/help/mod.rs": "",
            "crates/core/src/wide.rs": "pub fn w() {}\n", "gen/built.txt": "b\n", "gen/said.txt": "s\n"}))
        core_files = {row[0] for row in build_record(fx7.root, brevs[-1], core_call, argv=plain, runner="scripts/lib/runner.py",
                                                     env_reader=reader)["inputs"]["files"]}
        shut = {c: unopened(fx7.root, brevs[-1], c) for c in (core_call, core_call._replace(features=("wide",)))}
        expect("a compile opens neither a file its sources only name nor a module its features leave off",
               {"gen/said.txt", "gen/built.txt", "gen/core.txt", "crates/core/src/wide.rs"} <= core_files
               and shut[core_call] >= {"gen/said.txt", "crates/core/src/wide.rs"}, (sorted(core_files), sorted(shut[core_call])))
        # Red if the root of a target whose own `#![cfg]` is off is left out: the compiler opens it to read that line.
        expect("a compile opens the root of a test its features turn off, and no module of it",
               {"crates/core/tests/wide_run.rs", "crates/core/tests/help/mod.rs"} <= core_files
               and shut[core_call] == {"gen/said.txt", "crates/core/src/wide.rs", "crates/core/tests/help/mod.rs"}, sorted(shut[core_call]))
        expect("one with the feature on opens the module", shut[core_call._replace(features=("wide",))] == {"gen/said.txt"},
               sorted(shut[core_call._replace(features=("wide",))]))
        expect("nothing is said to be unopened of a call of no package here",
               unopened(fx7.root, brevs[-1], core_call._replace(packages=("nowhere",))) == frozenset())
        # Red if an include whose argument goes over lines, a raw string or a path attribute is not read as opened.
        expect("what a source has the compiler open is the argument of an include and the path of a module",
               _included('read(include_bytes!(\n    "../a.bin"\n)); let x = "b"; include!(concat!(env!("D"), r#"/c"#));\n'
                         '#[path = "d.rs"]\nmod d;\nconst E: &str = "e";\n') == ("../a.bin", "D", "/c", "d.rs"))
        brevs.append(fx7.commit({"crates/core/Cargo.toml": core_toml, "crates/core/build.rs": None, "crates/core/src/wide.rs": None,
                                 "crates/core/tests/wide_run.rs": None, "crates/core/tests/help/mod.rs": None,
                                 "crates/core/src/lib.rs": core_src}))
        # Red if a dependency's test-only code is an input of a build that compiles none of it, or
        # the dependency's own build does not hold it.
        brevs.append(fx7.commit({"crates/core/src/lib.rs": core_src.replace("fn t() {}", "fn t() { f(); }")}))
        expect("a dependency's test edit moves its own build and no dependent's",
               bd(brevs[-2], core_call) != bd(brevs[-1], core_call) and bd(brevs[-2], app_call) == bd(brevs[-1], app_call))
        expect("the program that runs the build moves it", bmoved({"scripts/lib/runner.py": "print(2)\n"}, app_call))
        # The key's soundness (`shape_runner`): a source that includes a file through a name the
        # static reader cannot follow gives a key that does not list it, so a change to that file
        # keeps the key, and the runner's check of the build's dep-info names it.
        import shape_runner

        brevs.append(fx7.commit({"crates/core/src/extra.rs": 'include!(env!("WZ_HIDDEN"));\n',
                                 "crates/core/src/lib.rs": core_src + "mod extra;\n", "gen/hidden.rs": "pub fn h() {}\n"}))
        brevs.append(fx7.commit({"gen/hidden.rs": "pub fn h2() {}\n"}))
        hidden = [build_record(fx7.root, rev, core_call, argv=plain, runner="scripts/lib/runner.py", env_reader=reader)
                  for rev in brevs[-2:]]
        hfiles = {row[0] for row in hidden[0]["inputs"]["files"]}
        hlinks = tuple(row[0] for row in hidden[0]["inputs"]["gitlinks"])
        base = str(fx7.root)
        depinfo = {"/t/deps/core-1.d": (f"/t/deps/libcore-1.rmeta: {base}/crates/core/src/lib.rs "
                                        f"{base}/crates/core/src/extra.rs {base}/gen/hidden.rs\n")}
        artifact = json.dumps({"reason": "compiler-artifact", "filenames": ["/t/deps/libcore-1.rmeta"]})
        left_out = shape_runner.unkeyed(shape_runner.reads_of(artifact, depinfo.get), base, frozenset(hfiles), hlinks,
                                        ["/t"], [], real=lambda p: p)
        # Red if the key holds the file (then there is no unsound key to catch), or if the check does
        # not name the file a change to which keeps the key.
        expect("a file the key leaves out keeps the key when it changes, and the build's reads name it",
               digest_of(hidden[0]) == digest_of(hidden[1]) and left_out == ["file gen/hidden.rs"],
               (digest_of(hidden[0]) == digest_of(hidden[1]), left_out))
        depinfo["/t/deps/core-1.d"] = f"/t/deps/libcore-1.rmeta: {base}/crates/core/src/lib.rs\n"
        expect("a build that read only what its key lists is sound",
               shape_runner.unkeyed(shape_runner.reads_of(artifact, depinfo.get), base, frozenset(hfiles), hlinks,
                                    ["/t"], [], real=lambda p: p) == [])
        unknown = Call("check", ("nowhere",), None, False, "crates", "", (), True)
        urec = build_record(fx7.root, brevs[-1], unknown, argv=plain, runner="scripts/lib/runner.py", env_reader=reader)
        # Red if a build this reader cannot resolve is keyed by less than the whole tree.
        expect("a build no package of the tree answers is keyed by the whole tree",
               urec["opaque"] and bmoved({"README.md": "moved\n"}, unknown), urec["opaque"])
    # A formatter in a workspace the reader cannot tell (`cd "$dir" && cargo fmt`) reads the Rust
    # sources and their configuration, not the whole tree; a `cargo` a `for` lists runs nothing.
    fmt_runci = _RUNCI_FIXTURE.replace("run_layer C layer_c_app", (
        'layer_f_format() {\n'
        '    local dir tool\n'
        '    for tool in git cargo rustfmt; do\n'
        '        command -v "$tool" >/dev/null || return 1\n'
        '    done\n'
        '    for dir in $(git ls-files "*Cargo.toml"); do\n'
        '        (cd "$(dirname "$dir")" && cargo fmt -- --check) || return 1\n'
        '    done\n'
        '}\n'
        'run_layer F layer_f_format || overall=1\n'
        'run_layer C layer_c_app'))
    fmt_decl = _DECL_FIXTURE + '\n[[lane]]\nid = "F"\nfn = "layer_f_format"\nclass = "D"\n'
    fmt_ci = _CI_FIXTURE + "      - run: bash scripts/run-ci.sh --layer F\n"
    with Fixture() as fxf:
        frevs = [fxf.commit({**FIXTURE, RUNCI: fmt_runci, lane_decl.DECL_PATH: fmt_decl, WORKFLOWS[0]: fmt_ci,
                             "rustfmt.toml": "max_width = 100\n"}, lane_graph.FIXTURE_LINKS)]

        def fmoved(change: dict[str, str]) -> bool:
            frevs.append(fxf.commit(change))
            return (digest(fxf.root, frevs[-2], "F", env_reader=reader)
                    != digest(fxf.root, frevs[-1], "F", env_reader=reader))

        frec = record(fxf.root, frevs[0], "F", env_reader=reader)
        # Red if the formatter's call is read as one this reader cannot resolve (the lane would be
        # keyed by the whole tree), or the `cargo` of the `for` list is read as a call.
        expect("a formatter in a directory not seen leaves its lane readable", frec["opaque"] == [], frec["opaque"])
        fmt_files = {row[0] for row in frec["inputs"]["files"]}
        # Red if `format_inputs` leaves out a source, a manifest or rustfmt's configuration.
        expect("a formatter's lane reads the sources, manifests and rustfmt's configuration",
               {"crates/core/src/inner.rs", "crates/core/Cargo.toml", "rustfmt.toml"} <= fmt_files, sorted(fmt_files))
        # Red if a document, a script or a data file moves the formatter's lane.
        expect("a document, a script or a data file moves no formatter's lane",
               not fmoved({"README.md": "moved\n", "docs/other.md": "moved\n", "deploy/table.json": "[]\n"}))
        expect("a Rust source moves the formatter's lane", fmoved({"crates/core/src/inner.rs": "pub fn j() {}\n"}))
        expect("rustfmt's configuration moves the formatter's lane", fmoved({"rustfmt.toml": "max_width = 99\n"}))
        fctx = context(fxf.root, frevs[-1])
        text = _origin(analyse(fctx, "F"), "rustfmt.toml", lambda: set())
        # Red if explain cannot say why a formatter's lane reads a file.
        expect("explain says a formatter reads the file", text.startswith("read by cargo fmt"), text)
    # A library a script sources at its top holds definitions as the script does: a lane reads the
    # library's top and the functions it reaches, and a positional argument its call gives is a word.
    src_lib = ("#!/usr/bin/env bash\n# the builds a lane may run\nBUILDS_READY=1\n"
               'b_package() {\n    (cd crates && cargo build -p "$1" --quiet)\n}\n'
               "b_core() {\n    (cd crates && cargo build -p core --quiet)\n}\n"
               "b_tool() {\n    cargo build --manifest-path tool/Cargo.toml --quiet\n}\n"
               'BUILDS_PYTHON=""\npick_python() {\n    BUILDS_PYTHON=python3\n}\n'
               'b_read() {\n    "$BUILDS_PYTHON" -I scripts/lib/reader.py --read\n}\n')
    src_runci = _RUNCI_FIXTURE.replace("overall=0\n", "overall=0\nsource scripts/lib/builds.sh\n", 1).replace(
        "run_layer C layer_c_app", (
            "layer_s_sourced() {\n    b_core || return 1\n    b_package leaf || return 1\n}\n"
            'layer_v_variable() {\n    local which\n    read -r which\n    b_package "$which" || return 1\n}\n'
            'layer_l_glued() {\n    local kind=ool\n    "b_t${kind}" || return 1\n}\n'
            "layer_y_python() {\n    pick_python\n    b_read || return 1\n}\n"
            "run_layer S layer_s_sourced || overall=1\n"
            "run_layer L layer_l_glued || overall=1\n"
            "run_layer Y layer_y_python || overall=1\n"
            "run_layer V layer_v_variable || overall=1\n"
            "run_layer C layer_c_app"))
    src_decl = _DECL_FIXTURE + "".join(f'\n[[lane]]\nid = "{i}"\nfn = "{f}"\nclass = "D"\n'
                                       for i, f in (("S", "layer_s_sourced"), ("V", "layer_v_variable"),
                                                    ("L", "layer_l_glued"), ("Y", "layer_y_python")))
    src_ci = _CI_FIXTURE + "".join(f"      - run: bash scripts/run-ci.sh --layer {i}\n" for i in "SVLY")
    with Fixture() as fxs:
        srevs = [fxs.commit({**FIXTURE, RUNCI: src_runci, lane_decl.DECL_PATH: src_decl, WORKFLOWS[0]: src_ci,
                             "scripts/lib/builds.sh": src_lib}, lane_graph.FIXTURE_LINKS)]

        def smoved(change: dict[str, str], lanes: str) -> str:
            srevs.append(fxs.commit(change))
            return "".join(lane for lane in lanes if digest(fxs.root, srevs[-2], lane, env_reader=reader)
                           != digest(fxs.root, srevs[-1], lane, env_reader=reader))

        crec = record(fxs.root, srevs[0], "C", env_reader=reader)
        # Red if a sourced library is read whole: its build of a positional package would make every
        # lane of the script opaque, those that call none of its functions too.
        expect("a lane that calls no function of a sourced library is not opaque for it", crec["opaque"] == [],
               crec["opaque"])
        cfiles = {row[0] for row in crec["inputs"]["files"]}
        expect("a lane builds nothing a sourced library's unreached function builds",
               "tool/src/main.rs" not in cfiles, sorted(cfiles))
        lrec = record(fxs.root, srevs[0], "L", env_reader=reader)
        lfiles = {row[0] for row in lrec["inputs"]["files"]}
        # Red if a name glued onto the start of a library's function names reaches every function
        # of the shell (the dispatch script read whole) or none it starts (the build it runs unread).
        expect("a library function a glued name starts is reached, and only such a one",
               lrec["opaque"] == [] and lrec["spec"]["runci"]["unit"] == "definitions"
               and "tool/src/main.rs" in lfiles and "crates/leaf/src/lib.rs" not in lfiles,
               (lrec["opaque"], lrec["spec"]["runci"], sorted(lfiles)))
        yrec = record(fxs.root, srevs[0], "Y", env_reader=reader)
        # Red if a library function's run of a script through an interpreter variable reads every
        # mode of the script: the mode that reads run-ci.sh would hold the file whole.
        expect("an interpreter variable a library binds is read off the library",
               yrec["opaque"] == [] and yrec["spec"]["runci"]["unit"] == "definitions", yrec["spec"]["runci"])
        srec = record(fxs.root, srevs[0], "S", env_reader=reader)
        sfiles = {row[0] for row in srec["inputs"]["files"]}
        # Red if the positional argument of the call is not read as the package the function builds.
        expect("a library function called with a literal word builds that package", srec["opaque"] == [] and
               {"crates/leaf/src/lib.rs", "crates/core/src/lib.rs"} <= sfiles and "tool/src/main.rs" not in sfiles,
               (srec["opaque"], sorted(sfiles)))
        definition = 'b() {\n    cargo build -p "$1" --target-dir "${2}"\n}'
        sites, covered = given_sites(['b leaf "$dir" || return 1\nif ! b core; then x; fi', definition], "b")
        wrapper = 'w() {\n    (cd crates && cargo "$@")\n}'
        # Red if a call's words are not read, a literal word is not put in place of its parameter or
        # a computed one is, a name handed to a command that runs it is not read as a call, words
        # that do not split are read, a forward is not read as its function's calls or one into
        # cargo's own wrapper is, forwarded words are not put in place, or a definition that moves
        # its parameters is read with its calls' words, or a call in a substitution a string holds
        # is not read while a mention in the string itself is.
        expect("a call gives its words to the positional parameters",
               sites == [["leaf", "$dir"], ["core"]] and not covered
               and given_sites(["retry b leaf"], "b") == ([["leaf"]], False)
               and given_sites(['b "leaf'], "b") == (None, False)
               and given_sites(['g() {\n    b "$@"\n}\ng core'], "b") == ([["core"]], False)
               and given_sites(['cargo() {\n    command cargo "$@"\n    b "$@"\n}'], "b") == ([], True)
               and given_sites(['out="$(b leaf 2>&1)"\necho "b core"\nx="$(echo "$(b deep)")"'], "b")
               == ([["leaf"], ["deep"]], False)
               and given_texts(wrapper, [["test", "-p", "leaf"]]) == ['w() {\n    (cd crates && cargo test -p leaf)\n}']
               and given_texts(definition, sites) == [definition.replace('"$1"', '"core"'),
                                                      definition.replace('"$1"', '"leaf"')]
               and given_texts("b() {\n    shift\n    cargo build -p \"$1\"\n}", [["leaf", "core"]])
               == ["b() {\n    shift\n    cargo build -p \"$1\"\n}"], (sites, given_texts(definition, sites)))
        vrec = record(fxs.root, srevs[0], "V", env_reader=reader)
        # Red if a positional argument no call site spells as a word is taken as resolved.
        expect("a library function called with a variable leaves its lane opaque",
               any("through a variable" in why for why in vrec["opaque"]), vrec["opaque"])
        unreached = src_lib.replace("tool/Cargo.toml --quiet", "tool/Cargo.toml --quiet --locked")
        # Red if a library is keyed by its blob: an edit to a function no lane reaches moves them all.
        expect("an edit to a library function no lane reaches moves no lane",
               smoved({"scripts/lib/builds.sh": unreached}, "CS") == "", srevs[-2:])
        reached = unreached.replace("-p core --quiet", "-p core --quiet --locked")
        expect("an edit to a library function a lane reaches moves that lane alone",
               smoved({"scripts/lib/builds.sh": reached}, "CS") == "S")
        top = reached.replace("BUILDS_READY=1", "BUILDS_READY=2")
        # Red if the library's top, which runs where it is sourced, is left out of a lane's key.
        expect("an edit to a library's top moves every lane of the script that sources it",
               smoved({"scripts/lib/builds.sh": top}, "CS") == "CS")
    # A cargo call the reader cannot read is no call it may leave out: a computed toolchain word is
    # skipped to the subcommand, a computed subcommand is unresolved, a wrapper that forwards its
    # words to cargo is read with the words each call gives it, and a wrapper of cargo itself
    # forwards what each cargo call reads where it stands.
    fw_runci = _RUNCI_FIXTURE.replace("overall=0\n", (
        "overall=0\n"
        "if [[ -n \"${FIXTURE_COLLECT:-}\" ]]; then\n"
        '    _collect() {\n        local -a args=("$@" --no-run)\n        command cargo "${args[@]}" >/dev/null\n    }\n'
        '    cargo() {\n        command cargo "$@"\n        _collect "$@"\n    }\n'
        "fi\n"), 1).replace("run_layer C layer_c_app", (
            'layer_t_toolchain() {\n    local dir chan=stable\n    for dir in $(git ls-files "*Cargo.toml"); do\n'
            '        (cd "$(dirname "$dir")" && cargo "+${chan}" fmt -- --check) || return 1\n    done\n}\n'
            'layer_k_computed() {\n    local sub\n    read -r sub\n    (cd crates && cargo "$sub" -p core) || return 1\n}\n'
            'layer_f_forward() {\n    _f_cargo() {\n        (cd crates && cargo "$@")\n    }\n'
            "    _f_leg one -- _f_cargo test -p leaf --quiet || return 1\n}\n"
            '_f_leg() {\n    shift 2\n    "$@"\n}\n'
            'layer_y_gate() {\n    local gate\n    read -r gate\n    bash scripts/wz-verify.sh "$gate" --check || return 1\n}\n'
            'layer_q_quoted() {\n    bash "scripts/run-ci.sh" --layer C || return 1\n}\n'
            'layer_u_linked() {\n    local at="$PWD/x"\n    ln -s -- "$PWD/scripts/wz-verify.sh" "$at/wz-verify.sh"\n'
            '    rm -f -- "$at/wz-verify.sh" "$at/other"\n}\n'
            "run_layer T layer_t_toolchain || overall=1\n"
            "run_layer K layer_k_computed || overall=1\n"
            "run_layer F layer_f_forward || overall=1\n"
            "run_layer Y layer_y_gate || overall=1\n"
            "run_layer Q layer_q_quoted || overall=1\n"
            "run_layer U layer_u_linked || overall=1\n"
            "run_layer C layer_c_app"))
    fw_lanes = (("T", "layer_t_toolchain"), ("K", "layer_k_computed"), ("F", "layer_f_forward"),
                ("Y", "layer_y_gate"), ("Q", "layer_q_quoted"), ("U", "layer_u_linked"))
    fw_decl = _DECL_FIXTURE + "".join(f'\n[[lane]]\nid = "{i}"\nfn = "{f}"\nclass = "D"\n' for i, f in fw_lanes)
    fw_ci = _CI_FIXTURE + "".join(f"      - run: bash scripts/run-ci.sh --layer {i}\n" for i, _ in fw_lanes)
    with Fixture() as fxw:
        wrev = fxw.commit({**FIXTURE, RUNCI: fw_runci, lane_decl.DECL_PATH: fw_decl, WORKFLOWS[0]: fw_ci,
                           "rustfmt.toml": "max_width = 100\n"}, lane_graph.FIXTURE_LINKS)
        wrec = {lane: record(fxw.root, wrev, lane, env_reader=reader) for lane in ("C", "T", "K", "F", "Y", "Q", "U")}
        wfiles = {lane: {row[0] for row in rec["inputs"]["files"]} for lane, rec in wrec.items()}
        # Red if a wrapper of cargo itself, or what it forwards to, is read as a call of its own: every
        # lane of the script would be opaque.
        expect("a wrapper of cargo itself forwards what each cargo call reads", wrec["C"]["opaque"] == [],
               wrec["C"]["opaque"])
        # Red if a computed toolchain word hides the call: the formatter would read no source at all.
        expect("a computed toolchain word is skipped to the subcommand",
               wrec["T"]["opaque"] == [] and "rustfmt.toml" in wfiles["T"], (wrec["T"]["opaque"], sorted(wfiles["T"])))
        # Red if a computed subcommand is left out of the lane's inputs instead of making it opaque.
        expect("a computed subcommand leaves its lane opaque",
               any("subcommand" in why for why in wrec["K"]["opaque"]), wrec["K"]["opaque"])
        # Red if a call of a wrapper that forwards its words to cargo is not read as that cargo call.
        expect("a wrapper that forwards its words to cargo builds what each call of it names",
               wrec["F"]["opaque"] == [] and "crates/leaf/src/lib.rs" in wfiles["F"],
               (wrec["F"]["opaque"], sorted(wfiles["F"])))
        # Red if a gate whose name a word computes is left out of the lane's inputs.
        expect("a gate a word names leaves its lane opaque", wrec["Y"]["opaque"] != [], wrec["Y"]["opaque"])
        # Red if a file a command links or removes is read as one it runs: every lane that calls a
        # script with such a line would be opaque.
        expect("a lane that links and removes the wrapper runs no gate by it", wrec["U"]["opaque"] == [],
               wrec["U"]["opaque"])
        # Red if a quoted path of the dispatch script hides a run of another lane.
        expect("a quoted run of another lane is read as one", wrec["Q"]["opaque"] != [], wrec["Q"]["opaque"])
    # A path a lane names that the path reader once read as no path: a directory written as a name
    # and a slash, a git command's pathspecs, one name under a root variable; a directory a `cd`
    # moves to, or a variable's, is no such path.
    pr_runci = _RUNCI_FIXTURE.replace("run_layer C layer_c_app", (
        "layer_d_dirs() {\n"
        "    changed=\"$(grep -rln '^// From: /' deploy/ 2>/dev/null)\"\n"
        "    listed=\"$(git ls-files --others -- docs)\"\n"
        '    ls "$ROOT/tool" >/dev/null || return 1\n'
        '    [[ -z "$changed$listed" ]]\n}\n'
        "layer_g_glob() {\n    git ls-files --cached -- '*.md' >/dev/null || return 1\n}\n"
        'layer_n_none() {\n    (cd "$ROOT/tool" && ls "$docs/" >/dev/null) || return 1\n}\n'
        "run_layer Dd layer_d_dirs || overall=1\n"
        "run_layer Dg layer_g_glob || overall=1\n"
        "run_layer Dn layer_n_none || overall=1\n"
        "run_layer C layer_c_app"))
    pr_lanes = (("Dd", "layer_d_dirs"), ("Dg", "layer_g_glob"), ("Dn", "layer_n_none"))
    pr_decl = _DECL_FIXTURE + "".join(f'\n[[lane]]\nid = "{i}"\nfn = "{f}"\nclass = "D"\n' for i, f in pr_lanes)
    pr_ci = _CI_FIXTURE + "".join(f"      - run: bash scripts/run-ci.sh --layer {i}\n" for i, _ in pr_lanes)
    with Fixture() as fxp:
        prev = fxp.commit({**FIXTURE, RUNCI: pr_runci, lane_decl.DECL_PATH: pr_decl, WORKFLOWS[0]: pr_ci},
                          lane_graph.FIXTURE_LINKS)
        prec = {lane: record(fxp.root, prev, lane, env_reader=reader) for lane in ("Dd", "Dg", "Dn")}
        pfiles = {lane: {row[0] for row in rec["inputs"]["files"]} for lane, rec in prec.items()}
        # Red if a directory a lane names as `deploy/`, as a bare git pathspec or under `$ROOT` is left
        # out of its key: a change there would hand the lane an earlier verdict.
        expect("a directory a name and a slash, a pathspec or a root variable names is read",
               {"deploy/table.json", "docs/other.md", "docs/notes/a.md", "tool/src/main.rs"} <= pfiles["Dd"],
               sorted(pfiles["Dd"]))
        # Red if a pathspec glob is not read as the files git matches, its `*` across a slash.
        expect("a pathspec glob reads the files git matches",
               {"README.md", "docs/other.md", "docs/notes/a.md"} <= pfiles["Dg"]
               and not any(p.startswith("crates/") for p in pfiles["Dg"]), sorted(pfiles["Dg"]))
        # Red if the directory a `cd` moves to, or a variable's `$docs/`, is read as one the lane reads.
        expect("a directory a cd moves to or a variable holds is no path read",
               not any(p.startswith(("tool/", "docs/")) for p in pfiles["Dn"]), sorted(pfiles["Dn"]))
    # Red if a `.` given to a git of another directory is read as the directory of the script: a
    # library's check of a checkout its caller names would put all of scripts/lib in the key.
    dot_tree = git_tree.MemoryTree({"scripts/lib/a.sh": "", "docs/x.md": ""})
    dots = {text: names_in(text + "\n", "scripts/lib", dot_tree, frozenset({"scripts", "scripts/lib", "docs"}), "shell").dirs
            for text in ('git -C "$dir" status --porcelain -- . \':(exclude)target\'', "git -C ${dir} diff HEAD -- .",
                         "git diff HEAD -- .", "git -C docs diff HEAD -- .", 'git -C "$dir" diff HEAD -- docs')}
    expect("a dot pathspec under a directory the caller gives names nothing, every other what it named",
           list(dots.values()) == [set(), set(), {"scripts/lib"}, {"scripts/lib"}, {"docs"}], dots)
    # Red if a literal that climbs out of a directory the tree does not have names the script's own (a
    # refused case a selftest spells put all of scripts/lib in the key of every unit that runs it), or
    # if one that does climb out of one, or goes on to another directory, names nothing.
    climb_tree = git_tree.MemoryTree({"scripts/lib/a.py": "", "scripts/lib/sub/b.py": "", "docs/notes/x.md": ""})
    climb_dirs = frozenset({"scripts", "scripts/lib", "scripts/lib/sub", "docs", "docs/notes"})
    climbs = {path: names_in(f'open("{path}")\n', "scripts/lib", climb_tree, climb_dirs, "python").dirs
              for path in ("docs/..", "sub/..", "sub/../..", "docs/../..", "docs/notes/..", "build/../docs")}
    expect("a literal that ends by climbing names a directory where it climbs out of one of the tree",
           climbs == {"docs/..": set(), "sub/..": {"scripts/lib"}, "sub/../..": {"scripts"}, "docs/../..": set(),
                      "docs/notes/..": {"docs"}, "build/../docs": {"docs"}}, climbs)
    expect("a pathspec glob is matched as git matches it",
           bool(pathspec_regex("*.md").fullmatch("docs/notes/a.md"))
           and bool(pathspec_regex("a[!b]c").fullmatch("axc")) and not pathspec_regex("a[!b]c").fullmatch("abc")
           and not pathspec_regex("a.md").fullmatch("aXmd"), "pathspec_regex")
    # A glob names the files it matches and not the directory before its wildcard, in a shell text,
    # through a variable of a script read whole, and in a python string; a variable used alone
    # names its whole directory.
    gl_runci = _RUNCI_FIXTURE.replace("run_layer C layer_c_app", (
        "layer_v_var() {\n    bash scripts/deploy-check.sh || return 1\n}\n"
        "layer_w_word() {\n    cat deploy/*.json >/dev/null || return 1\n}\n"
        "layer_x_whole() {\n    bash scripts/deploy-list.sh || return 1\n}\n"
        "layer_y_py() {\n    python3 scripts/lib/globber.py || return 1\n}\n"
        "run_layer Dv layer_v_var || overall=1\n"
        "run_layer Dw layer_w_word || overall=1\n"
        "run_layer Dx layer_x_whole || overall=1\n"
        "run_layer Dy layer_y_py || overall=1\n"
        "run_layer C layer_c_app"))
    gl_lanes = (("Dv", "layer_v_var"), ("Dw", "layer_w_word"), ("Dx", "layer_x_whole"), ("Dy", "layer_y_py"))
    gl_decl = _DECL_FIXTURE + "".join(f'\n[[lane]]\nid = "{i}"\nfn = "{f}"\nclass = "D"\n' for i, f in gl_lanes)
    gl_ci = _CI_FIXTURE + "".join(f"      - run: bash scripts/run-ci.sh --layer {i}\n" for i, _ in gl_lanes)
    gl_files = {
        **FIXTURE, RUNCI: gl_runci, lane_decl.DECL_PATH: gl_decl, WORKFLOWS[0]: gl_ci,
        "deploy/b.json": "{}\n", "deploy/records/r.txt": "a record\n",
        "scripts/deploy-check.sh": ('#!/usr/bin/env bash\nROOT="$(cd "$(dirname "$0")/.." && pwd)"\n'
                                    'DEPLOY_DIR="$ROOT/deploy"\nfor f in "$DEPLOY_DIR"/*.json; do\n'
                                    '    echo "${f##*/}"\n    cat "$f"\ndone\n'),
        "scripts/deploy-list.sh": ('#!/usr/bin/env bash\nROOT="$(cd "$(dirname "$0")/.." && pwd)"\n'
                                   'DEPLOY_DIR="$ROOT/deploy"\nls -R "$DEPLOY_DIR"\n'),
        "scripts/lib/globber.py": ('from pathlib import Path\n\nROOT = Path(__file__).resolve().parents[2]\n'
                                   'COMMENT = ("/*", "*/", ".*/", "**/", "*/**")\n'
                                   'for path in sorted(ROOT.glob("deploy/*.json")):\n    print(path.read_text())\n'),
    }
    with Fixture() as fxg:
        grev = fxg.commit(gl_files, lane_graph.FIXTURE_LINKS)
        gfiles = {lane: {row[0] for row in record(fxg.root, grev, lane, env_reader=reader)["inputs"]["files"]}
                  for lane, _ in gl_lanes}
        jsons = {"deploy/table.json", "deploy/b.json"}
        # Red if a glob is read as the directory before its wildcard (`_DIR_WORD`, `_PATH`), or a
        # variable's path as its assignment names it: a record written under deploy/ would move them.
        for lane, how in (("Dv", "through a variable of a script read whole"), ("Dw", "in a shell text"),
                          ("Dy", "in a python string")):
            expect(f"a glob {how} names the files it matches and not its directory",
                   jsons <= gfiles[lane] and "deploy/records/r.txt" not in gfiles[lane], (lane, sorted(gfiles[lane])))
        # Red if a word of wildcards alone (`"${f##*/}"`, a regex's `.*/`) is read as a glob, which
        # every file of the tree would match.
        for lane in ("Dv", "Dy"):
            expect("a word of wildcards alone names no file", "docs/other.md" not in gfiles[lane],
                   (lane, sorted(gfiles[lane])))
        # Red if a variable used alone stops naming the directory it holds.
        expect("a variable used alone names its whole directory", "deploy/records/r.txt" in gfiles["Dx"],
               sorted(gfiles["Dx"]))
    # A lane that asks for a test fixture is keyed by what makes that fixture and not by what its store's
    # other runs read.
    fx_bodies = {
        "Xs": "    _runci_leg a -- _runci_fixture tarball\n",
        "Xu": "    _runci_fixture_unless_named library FX_LIBRARY || return 1\n",
        "Xg": '    local arm\n    for arm in a b; do\n        _runci_fixture "arm-$arm" || return 1\n    done\n',
        "Xn": '    python3 scripts/lib/fixtures.py ensure "$(cat name)" || return 1\n',
        "Xr": "    (cd crates && cargo test -p support) || return 1\n",
        "Xb": "    (cd crates && cargo build -p support) || return 1\n",
    }
    fx_runci = _RUNCI_FIXTURE.replace("run_layer C layer_c_app", (
        '_runci_fixture() {\n    entry="$(python3 scripts/lib/fixtures.py ensure "$1")" || return 1\n}\n'
        '_runci_fixture_unless_named() {\n    [[ -n "${!2:-}" ]] && return 0\n    _runci_fixture "$1"\n}\n'
        + "".join(f"layer_{lane.lower()}_asks() {{\n{body}}}\nrun_layer {lane} layer_{lane.lower()}_asks || overall=1\n"
                  for lane, body in fx_bodies.items()) + "run_layer C layer_c_app"))
    fx_decl = _DECL_FIXTURE + "".join(f'\n[[lane]]\nid = "{lane}"\nfn = "layer_{lane.lower()}_asks"\nclass = "D"\n'
                                      for lane in fx_bodies)
    fx_ci = _CI_FIXTURE + "".join(f"      - run: bash scripts/run-ci.sh --layer {lane}\n" for lane in fx_bodies)

    def fx_row(name: str, *more: str) -> str:
        return "\n[[fixture]]\n" + "\n".join((f'name = "{name}"', *more)) + "\n"

    fx_files = {
        **FIXTURE, RUNCI: fx_runci, lane_decl.DECL_PATH: fx_decl, WORKFLOWS[0]: fx_ci,
        FIXTURES: storing.replace('"docs/check.md"', 'open("scripts/unrelated.sh").read()'),
        FIXTURE_DECL: 'schema = "wz-fixtures/1"\n'
        + fx_row("tarball", 'requires = ["pinned"]', 'recipe = ["bash", "scripts/fetch.sh"]', 'inputs = ["scripts/fetch.sh"]',
                 'sources = ["vendor/sub"]', 'products = ["target/tarball"]')
        + fx_row("pinned", 'recipe = ["bash", "scripts/pin.sh"]', 'inputs = ["scripts/pin.sh"]', 'products = ["target/pin"]')
        + "".join(fx_row(name, 'store = "cargo"', f'recipe = ["bash", "scripts/make.sh", "{mode}", "{word}"]',
                         f'inputs = [{", ".join(chr(34) + p + chr(34) for p in inputs)}]', f'products = ["target/{name}"]')
                  for name, mode, word, inputs in (("library", "package", "leaf", ("scripts/make.sh",)),
                                                   ("arm-a", "read", "a", ("scripts/make.sh", "scripts/a.txt")),
                                                   ("arm-b", "read", "b", ("scripts/make.sh", "scripts/b.txt")))),
        "scripts/make.sh": ('#!/usr/bin/env bash\nmake_package() {\n    (cd crates && cargo build -p "$1")\n}\n'
                            'case "${1:-}" in\n    package) make_package "$2" ;;\n    read) cat "docs/$2.md" ;;\n'
                            '    *) cat docs/other.md; (cd crates && cargo build -p app) ;;\nesac\n'),
        "scripts/fetch.sh": "curl x\n", "scripts/pin.sh": "echo\n", "scripts/unrelated.sh": "echo\n",
        "scripts/a.txt": "a\n", "scripts/b.txt": "b\n",
        "crates/support/tests/t.rs": '#[test]\nfn t() { wz_codegen_build::ensure_fixture(NAME); }\nconst NAME: &str = "library";\n',
    }
    with Fixture() as fxx:
        fxrev = fxx.commit(fx_files, lane_graph.FIXTURE_LINKS)
        fxrecs = {lane: record(fxx.root, fxrev, lane, env_reader=reader) for lane in fx_bodies}
        fxread = {lane: {row[0] for row in rec["inputs"]["files"]} | {row[0] for row in rec["spec"]["scripts"]}
                  | {row[0] for row in rec["inputs"]["gitlinks"]} for lane, rec in fxrecs.items()}
        makes = {"Xs": {"scripts/fetch.sh", "scripts/pin.sh", "vendor/sub"}, "Xu": {"scripts/make.sh", "crates/leaf/src/lib.rs"},
                 "Xg": {"scripts/make.sh", "scripts/a.txt", "scripts/b.txt"},
                 "Xn": {"scripts/fetch.sh", "scripts/pin.sh", "vendor/sub", "scripts/make.sh", "crates/leaf/src/lib.rs",
                        "scripts/a.txt", "scripts/b.txt"},
                 "Xr": {"scripts/make.sh", "crates/leaf/src/lib.rs"}, "Xb": set()}
        everything = set().union(*makes.values()) | {"scripts/unrelated.sh", "crates/app/src/main.rs", "docs/other.md"}
        # Red if a lane that asks for a fixture, by a leg, through a function that hands the name on, by a name
        # part of which is computed, or by a test it runs, is not keyed by what makes it, or is by what
        # another run of the store or another arm of the recipe reads.
        for lane, wanted in makes.items():
            expect(f"lane {lane} is keyed by what makes the fixtures it asks for and by no other's",
                   not fxrecs[lane]["opaque"] and fxread[lane] & everything == wanted,
                   (fxrecs[lane]["opaque"], sorted(fxread[lane] & everything)))
        # Red if a fixture the declaration does not hold, or a declaration that does not read, passes as none.
        broken_decl = fxx.commit({**fx_files, FIXTURE_DECL: 'schema = "another/1"\n'}, lane_graph.FIXTURE_LINKS)
        try:
            record(fxx.root, broken_decl, "Xs", env_reader=reader)
        except DigestError as err:
            expect("a declaration of fixtures that does not read is refused", FIXTURE_DECL in str(err), err)
        else:
            raise AssertionError("lane_digest selftest: a declaration of fixtures of another schema was read")
    expect("a variable a script binds only to a path holds that path, one it binds otherwise none",
           path_vars('D="$ROOT/deploy"\nX=out\nX=docs\nfor Y in a; do :; done\nY=deploy\nexport Z=deploy\n')
           == {"D": ["$ROOT/deploy"], "X": ["docs", "out"]}
           and path_vars('source lib.sh\nD=deploy\n') == {}, path_vars('D="$ROOT/deploy"\nX=out\nX=docs\n'))
    # A path names what a lane reads only where its value is read: one compared, matched, printed or
    # handed to a function that prints it names nothing; one opened, or handed to another module's
    # function that opens it, or a name of another module the code opens, does.
    fl_runci = _RUNCI_FIXTURE.replace("run_layer C layer_c_app", (
        "layer_f_flow() {\n    python3 scripts/lib/flow.py || return 1\n}\n"
        "run_layer Fv layer_f_flow || overall=1\n"
        "layer_z_oracle() {\n    bash scripts/oracle.sh || return 1\n}\n"
        "run_layer Zo layer_z_oracle || overall=1\n"
        "layer_z_violates() {\n    bash scripts/bad-oracle.sh || return 1\n}\n"
        "run_layer Zv layer_z_violates || overall=1\n"
        "layer_z_generates() {\n    bash scripts/generates.sh || return 1\n}\n"
        "run_layer Zg layer_z_generates || overall=1\n"
        "run_layer C layer_c_app"))
    fl_decl = _DECL_FIXTURE + "".join(f'\n[[lane]]\nid = "{lane}"\nfn = "{fn}"\nclass = "D"\n' for lane, fn in (
        ("Fv", "layer_f_flow"), ("Zo", "layer_z_oracle"), ("Zv", "layer_z_violates"), ("Zg", "layer_z_generates")))
    fl_ci = _CI_FIXTURE + "".join(f"      - run: bash scripts/run-ci.sh --layer {lane}\n" for lane in ("Fv", "Zo", "Zv", "Zg"))
    # A script that builds an upstream checkout it declares outside the repository, in the forms
    # an oracle's build script binds its directory: the environment, an `eval`, a `for` over
    # `$HOME`, an array of those, and `cd ... && pwd` and `dirname` of them.
    oracle = (
        '#!/usr/bin/env bash\n'
        '# lane-digest: outside ZH tree candidates c -- the oracle is a checkout of the upstream tag\n'
        'ROOT="$(cd "$(dirname "$0")/.." && pwd)"\n'
        'eval "$(python3 "$ROOT/scripts/lib/store.py" paths)"\n'
        'ZH=""\n'
        'if [[ -n "${ZENOHD_SRC:-}" ]]; then\n    ZH="$(cd "$ZENOHD_SRC" && pwd)"\nelse\n'
        '    candidates=()\n    [[ -f "$STORE_SRC/.key" ]] && candidates+=("$STORE_SRC")\n'
        '    for c in "$HOME"/.cargo/git/checkouts/zenoh-*/*/zenohd/Cargo.toml; do\n'
        '        [[ -f "$c" ]] && candidates+=("$(cd "$(dirname "$c")/.." && pwd)")\n    done\n'
        '    for tree in ${candidates[@]+"${candidates[@]}"}; do\n        ZH="$tree"\n    done\n'
        '    [[ -n "$ZH" ]] || ZH="$STORE_SRC"\nfi\n'
        'cargo build -p zenohd --release --manifest-path "$ZH/Cargo.toml"\n'
        '(cd "$ZH" && cargo build -p zenoh-plugin-rest)\n')
    oracle_calls = cargo_calls(oracle + 'cargo build --manifest-path "$OTHER/Cargo.toml"\n')
    # Red if a declaration that holds is read as violated, or a call under a declared name is not
    # read as building outside the repository, or one under a name nobody declared is.
    expect("a call under a declared outside name builds outside the repository, one under another does not",
           outside_names(oracle) == (frozenset({"ZH", "tree", "candidates", "c"}), ())
           and [c.outside for c in oracle_calls] == [True, True, False], (outside_names(oracle), oracle_calls))
    violations = {
        "tree": 'ZH="$ROOT/vendor/zenoh"\n', "literal": "ZH=crates/zenoh\n", "input": "read -r ZH\n",
        "default": 'ZH="${ZENOHD_SRC:-crates}"\n', "command": 'ZH="$(git rev-parse --show-toplevel)"\n',
        "form": "# lane-digest: outside ZH\n"}
    violated = {how: outside_names(oracle.replace("cargo build -p zenohd", line + "cargo build -p zenohd"))[1]
                for how, line in violations.items()}
    # Red if a binding of a declared name to the tree's own value (a variable the text binds to the
    # root, a path, input, a default, another command's output) or a declaration without its why
    # holds.
    expect("a declared outside name bound to anything but the environment or declared names violates it",
           all(len(found) == 1 for found in violated.values()) and "ZH is bound to" in violated["tree"][0], violated)
    generates = (
        '# lane-digest: builds lib core in pkg -- the generated manifest patches them in\n'
        'make() {\n    local pkg\n    pkg="$(python3 gen.py "$1")"\n    (cd "$pkg" && cargo build --release)\n'
        '    (cd "$pkg" && cargo build -p dep)\n    (cd "$other" && cargo build)\n    cargo test -p "$1"\n}\nmake lib\n')
    # Red if a call in a generated package is not read as the build of what is declared, with every
    # feature, or one that names its package, or one in another directory, is.
    expect("a call in a generated package builds the packages declared for it, and no other call does",
           generated_builds(generates) == ({"pkg": ("lib", "core")}, ())
           and [(c.packages, c.generated, c.features, c.features_known) for c in cargo_calls(generates)][:3]
           == [(("lib", "core"), "pkg", None, False), (("dep",), "", (), True), ((), "", (), True)],
           (generated_builds(generates), cargo_calls(generates)))
    rotten = {how: generated_builds(changed)[1] for how, changed in {
        "form": generates.replace(" -- the generated manifest patches them in", ""),
        "no call": generates.replace('(cd "$pkg" && cargo build --release)', "true"),
        "unbound": generates.replace('pkg="$(python3 gen.py "$1")"', "true").replace("    local pkg\n", ""),
        "twice": "# lane-digest: builds lib in pkg -- again\n" + generates}.items()}
    # Red if a declaration without its why, of a call that is gone, of a variable the text does
    # not bind or of one declared already holds.
    expect("a declaration of a generated package that says nothing of a call violates it",
           all(len(found) == 1 for found in rotten.values()), rotten)
    said = outside_names(oracle.replace("cargo build -p zenohd", 'echo "said: ZENOHD_SRC=$ZH ZH=crates"\ncargo build -p zenohd'))
    # Red if a binding spelled inside a quoted string (a message that says one) is read as one.
    expect("a binding a quoted string spells binds nothing", said[1] == (), said)
    fl_files = {
        **FIXTURE, RUNCI: fl_runci, lane_decl.DECL_PATH: fl_decl, WORKFLOWS[0]: fl_ci,
        "deploy/b.json": "{}\n", "deploy/records/r.txt": "a record\n", "deploy/row.json": "{}\n",
        "scripts/lib/flow.py": (
            'import re\nimport recs\nfrom recs import TABLE, load, show\n\n'
            'RECORDS = "deploy/records"\nPATTERN = re.compile(r"deploy/records/\\w+\\.txt")\n\n\n'
            'def say(what):\n    print("checking", what)\n\n\n'
            'def check(path):\n    if path.startswith(RECORDS) or PATTERN.match(path):\n        return True\n'
            '    say("deploy/records/r.txt")\n    return False\n\n\n'
            'check("x")\nprint(open("deploy/b.json").read())\nshow("deploy/table.json")\nload("docs/other.md")\n'
            'if TABLE == "x":\n    print(open(recs.OPENED).read())\n\n\n'
            'class Bad(Exception):\n    pass\n\n\nclass Worse(Bad):\n    pass\n\n\n'
            'if TABLE == "y":\n    raise Worse(f"no {RECORDS!r}", "deploy/records/r.txt")\n\n\n'
            'class Row:\n    pass\n\n\nROWS = [Row("deploy/row.json")]\n'),
        "scripts/lib/recs.py": (
            'TABLE = "docs/notes/a.md"\nOPENED = "tool/src/main.rs"\n\n\n'
            'def show(p):\n    print(p)\n\n\ndef load(p):\n    return open(p).read()\n'),
        "scripts/oracle.sh": oracle,
        # The call its parameter decides has the function read again, call by call.
        "scripts/generates.sh": generates.replace("lib core in", "leaf in").replace("-p dep", "-p leaf").replace(
            '    (cd "$other" && cargo build)\n', "").replace("make lib", "make support"),
        "scripts/bad-oracle.sh": oracle.replace("cargo build -p zenohd", violations["tree"] + "cargo build -p zenohd"),
    }
    read_once = PyRefs([], [("deploy/x", False)], [], False, {})
    unread_once = read_once._replace(unread=(("deploy/x", False, frozenset({("export", "X")})),))
    # Red if a path one run reads and another does not is taken as read by neither.
    expect("a path one run of a text reads is read, one no run reads waits",
           _merged_unread([read_once, unread_once]) == ()
           and _merged_unread([unread_once, unread_once]) == unread_once.unread,
           (_merged_unread([read_once, unread_once]), _merged_unread([unread_once, unread_once])))
    with Fixture() as fxf:
        frev = fxf.commit(fl_files, lane_graph.FIXTURE_LINKS)
        ffiles = {row[0] for row in record(fxf.root, frev, "Fv", env_reader=reader)["inputs"]["files"]}
        # Red if a path whose value reaches no read (`_Reads`) is read: a record kept under
        # deploy/records would move a lane that only compares a path with it, or raises an
        # exception of its own class that says it.
        expect("a path compared, matched, printed or raised names nothing the lane reads",
               not {"deploy/records/r.txt", "deploy/table.json", "docs/notes/a.md"} & ffiles, sorted(ffiles))
        # Red if a path opened, given to another module's function that opens it, a name of
        # another module the code opens, or one a class of the text keeps is left out
        # (`_resolve_reads`, `_Reads._exception`).
        expect("a path opened, here or by the function of another module it is given, or kept, is read",
               {"deploy/b.json", "docs/other.md", "tool/src/main.rs", "deploy/row.json"} <= ffiles, sorted(ffiles))
        held_out = record(fxf.root, frev, "Zo", env_reader=reader)
        try:
            record(fxf.root, frev, "Zv", env_reader=reader)
            refused = ""
        except DigestError as err:
            refused = str(err)
        # Red if a lane that runs a build of a declared outside checkout is opaque, or one that
        # runs a script whose declaration does not hold is keyed at all (opaque or not).
        expect("a declared outside build keeps its lane readable, a violated declaration refuses it",
               held_out["opaque"] == [] and "scripts/bad-oracle.sh violates its declaration" in refused,
               (held_out["opaque"], refused))
        made_in = record(fxf.root, frev, "Zg", env_reader=reader)
        made_files = {row[0] for row in made_in["inputs"]["files"]}
        # Red if the declaration is lost where the function is read again for a call its parameter
        # decides, or the lane's key holds the declared package's sources no more.
        expect("a declared build of a generated package keeps its lane readable and keyed by the package",
               made_in["opaque"] == [] and {"crates/leaf/src/lib.rs", "crates/support/src/lib.rs"} <= made_files
               and "crates/core/src/lib.rs" not in made_files, (made_in["opaque"], sorted(made_files)))
    # The tests of a module: a change confined to private module files of a test target narrows
    # the unit that runs that target's tests to those modules; anything else runs it whole.
    narrow_runci = FIXTURE[RUNCI].replace("    python3 scripts/lib/build.py || return 1\n",
                                          "    (cd crates && cargo test -p core --lib && cargo clippy -p core --all-targets)"
                                          " || return 1\n")
    t_rs = "crates/core/tests/mods/files/t.rs"
    main_rs = "crates/core/tests/mods/main.rs"
    with Fixture() as fxn:
        n0 = fxn.commit({**FIXTURE, RUNCI: narrow_runci, main_rs: "mod files;\n#[test]\nfn top() {}\n",
                         "crates/core/tests/mods/files.rs": "mod t;\n#[test]\nfn mid() {}\n",
                         t_rs: "#[test]\nfn a() {}\n"}, lane_graph.FIXTURE_LINKS)
        n1 = fxn.commit({t_rs: "#[test]\nfn a() {\n}\n"}, None)
        n2 = fxn.commit({t_rs: "#[test]\nfn a() {\n}\npub fn shared() {}\n"}, None)
        n3 = fxn.commit({t_rs: "#[test]\nfn a() {\n}\n", "crates/core/tests/mods/files.rs": "mod t;\n#[test]\nfn mid() {\n}\n"},
                        None)
        n4 = fxn.commit({main_rs: "mod files;\n#[test]\nfn top() {\n}\n"}, None)
        n5 = fxn.commit({main_rs: "mod files;\n#[test]\nfn top() {}\nfn own() -> &'static str {\n"
                                  '    include_str!("files/t.rs")\n}\n'}, None)
        n6 = fxn.commit({t_rs: "#[test]\nfn a() {}\n"}, None)
        n7 = fxn.commit({main_rs: "items!{}\nmod files;\n#[test]\nfn top() {}\n"}, None)
        n8 = fxn.commit({t_rs: "#[test]\nfn a() {\n}\n"}, None)

        def narrowed(before: str, after: str, unit: str) -> Narrowing:
            return narrow(fxn.root, before, after, unit, env_reader=reader)

        # Red if a private module file's change runs its unit whole, or narrows it to another
        # module, target or package.
        one = narrowed(n0, n1, "W")
        expect("a private test module file narrows its unit to its module's tests",
               one.tests == (("core", "mods", "files::t::"),), one)
        expect("a unit the change does not move runs nothing", narrowed(n0, n1, "C").tests == (), narrowed(n0, n1, "C"))
        # Red if a target only a build or clippy compiles is narrowed to tests no cargo test runs.
        unrun = narrowed(n0, n1, "B")
        expect("a module of a target no cargo test runs runs its unit whole",
               unrun.tests is None and "no cargo test of the unit runs" in unrun.why, unrun)
        public = narrowed(n1, n2, "W")
        expect("a module that declares a pub item runs its unit whole",
               public.tests is None and "may reach past its module at head" in public.why, public)
        # Red if a module's descendant is listed beside it: the module's prefix holds its tests.
        nested = narrowed(n0, n3, "W")
        expect("a module and its descendant narrow to the module", nested.tests == (("core", "mods", "files::"),), nested)
        rooted = narrowed(n3, n4, "W")
        expect("a target's root runs its unit whole", rooted.tests is None and "target's root" in rooted.why, rooted)
        named = narrowed(n5, n6, "W")
        expect("a module another file names runs its unit whole",
               named.tests is None and f"is named by {main_rs}" in named.why, named)
        wild = narrowed(n7, n8, "W")
        expect("a module under a root that may load modules elsewhere runs its unit whole",
               wild.tests is None and "otherwise" in wild.why, wild)
        with tempfile.TemporaryDirectory(prefix="wz-lane-digest-tests-") as store:
            shown = subprocess.run([sys.executable, str(_SELF), "--root", str(fxn.root), "--base", n0, "--head", n1,
                                    "--tests", "W"], capture_output=True, text=True, check=False,
                                   env=dict(os.environ, WZ_ARTIFACT_ROOT=store, WZ_PLAN_STORE=store))
        # Red if --tests prints the filters in another form than package|target|prefix lines.
        expect("--tests prints one package|target|prefix line per module",
               (shown.returncode, shown.stdout) == (0, "core|mods|files::t::\n"), (shown.returncode, shown.stdout,
                                                                                  shown.stderr[-400:]))
    # Red if a unit whose hosted job runs in the build image is keyed without the line its lock
    # holds (its plan line names only the lock), if a unit on the runner is keyed by the lock, or if
    # a line for another variant moves the unit.
    with Fixture() as fxi:
        imaged_ci = _CI_FIXTURE.replace("      - run: bash scripts/run-ci.sh --layer C\n", "") + (
            "  image:\n    runs-on: ubuntu-22.04\n    steps:\n      - run: echo the lock\n"
            "  cost:\n    needs: image\n    runs-on: ubuntu-22.04\n"
            "    container: ${{ " + runci_plan.IMAGE_CONTAINER + " }}\n"
            "    steps:\n      - run: bash scripts/run-ci.sh --layer C\n")
        lock = "scripts/image/image.lock"
        bx_image = f'[image]\nlock = "{lock}"\nselect = ["noble", "build"]\nrepository = "images/x"\n'
        built = f"noble build {'a' * 64} sha256:{'b' * 64}\n"
        other = f"noble reference {'c' * 64} sha256:{'d' * 64}\n"
        i0 = fxi.commit({**FIXTURE, WORKFLOWS[0]: imaged_ci, BX_TOML: bx_image, lock: "# no line\n"},
                        lane_graph.FIXTURE_LINKS)
        i1 = fxi.commit({lock: "# no line\n" + built})
        i2 = fxi.commit({lock: "# no line\n" + built + other})

        def di(rev: str, lane: str) -> str:
            return digest(fxi.root, rev, lane, env_reader=reader)

        expect("a unit in the build image is keyed by the line its lock holds", di(i0, "C") != di(i1, "C"))
        expect("a unit on the runner is not keyed by the image's lock", di(i0, "G") == di(i1, "G"))
        expect("a line for another variant does not move a unit in the image", di(i1, "C") == di(i2, "C"))
    print(f"lane_digest selftest: {cases} cases pass")
    return 0


#: A plan in a process of its own, for the selftest: (lib dir, how to load this file, root, rev,
#: start, end, tables, machine) in argv[1]; prints the moved units, the store's key and `COUNTS`.
_PLAN_IN_A_NEW_PROCESS = """
import json, runpy, sys
lib, how, root, rev, start, end, tables, machine = json.loads(sys.argv[1])
sys.path.insert(0, lib)
if how == "import":
    import lane_digest
    ns = vars(lane_digest)
else:
    ns = runpy.run_path(lib + "/lane_digest.py", run_name="lane_digest_run")
moved, _ = ns["plan_for_diff"](ns["Path"](root), rev, start, end, env_reader=lambda channel: dict(machine),
                               tables=tables)
print(json.dumps({"moved": moved, "version": ns["_reader_version"](), **ns["COUNTS"]}))
"""


def _plan_in_a_new_process(root: Path, rev: str, end: str, store: Path, tables: dict, machine: dict[str, str],
                           how: str, seed: str, products: Path | None = None) -> dict:
    """`plan_for_diff(root, rev, rev, end)` in a new python process loading this file `how`
    ("import" or "runpy"), with `store` as the plan store and the artifact root (`products`
    where given), and `seed` as its hash seed."""
    env = dict(os.environ, WZ_ARTIFACT_ROOT=str(products or store), WZ_PLAN_STORE=str(store), PYTHONHASHSEED=seed)
    arg = json.dumps([str(_SELF.parent), how, str(root), rev, rev, end, tables, machine])
    done = subprocess.run([sys.executable, "-c", _PLAN_IN_A_NEW_PROCESS, arg], capture_output=True, env=env,
                          check=False)
    if done.returncode != 0:
        raise AssertionError(f"lane_digest selftest: a plan in a new process failed: "
                             f"{done.stderr.decode(errors='replace')}")
    return json.loads(done.stdout.decode().strip().splitlines()[-1])


_KEEP_IN_A_NEW_PROCESS = """
import json, sys
lib, root, base, head, lanes = json.loads(sys.argv[1])
sys.path.insert(0, lib)
import lane_digest
at = lane_digest.Path(root)
for lane in lanes:
    lane_digest.digest(at, base, lane, env_reader=lane_digest._one_machine)
    lane_digest.explain(at, base, head, lane, env_reader=lane_digest._one_machine)
lane_digest.keep_stores()
"""


def _keep_in_a_new_process(root: Path, base: str, head: str, lanes: list[str], store: Path) -> None:
    """The digests of `lanes` at `base` and why each is selected between `base` and `head`, made
    and kept in `store` by a new python process."""
    with tempfile.TemporaryDirectory(prefix="wz-lane-digest-keep-out-") as products:
        done = subprocess.run([sys.executable, "-c", _KEEP_IN_A_NEW_PROCESS,
                               json.dumps([str(_SELF.parent), str(root), base, head, lanes])],
                              capture_output=True, env=dict(os.environ, WZ_ARTIFACT_ROOT=products,
                                                            WZ_PLAN_STORE=str(store)), check=False)
    if done.returncode != 0:
        raise AssertionError(f"lane_digest selftest: digests kept in a new process failed: "
                             f"{done.stderr.decode(errors='replace')}")


def tier_findings(decls: dict[str, lane_decl.LaneDecl], opaque: dict[str, list[str]]) -> list[str]:
    """`opaque` is {lane: why its inputs are the whole tree}. Rule 2 of the presubmit tier (docs/design/two-tier-verification.md, section 4). An opaque
    lane's inputs are the whole tree, so every change selects it, and a gate that selects lanes by
    what a change touches cannot hold it: it would run on every landing."""
    return [f"lane {lane} is presubmit and opaque (its inputs are the whole tree): declare what it "
            f"reads in {lane_decl.DECL_PATH} or make it postsubmit; {'; '.join(why)}"
            for lane, why in opaque.items() if lane in decls and decls[lane].tier == "presubmit"]


def declaration_findings(decls: dict[str, lane_decl.LaneDecl], tree, spaces: dict[str, lane_graph.Workspace],
                         ) -> list[str]:
    """What an entry of any tier names that the tree does not hold. A package no workspace has makes
    its lane opaque, which a postsubmit lane may be for a command this reader cannot read; a name
    that went stale is no such debt, and `tier_findings` says nothing of a postsubmit lane."""
    return [f"lane {lane}: {why}; its key does not hold what that stood for: correct it in {lane_decl.DECL_PATH}"
            for lane, entry in decls.items()
            for why in lane_decl.unresolved(entry, tree, lambda spec: bool(lane_graph.resolve(spaces, spec)))]


def _asked_of_lanes(lanes: list[str], units: list[tuple[str, str | None]]) -> dict[str, list[tuple[str, str | None]]]:
    """{lane: the (lane, part) whose analyses say what the lane reads}: a lane parted by its leg
    ledger (`runci_plan.LEG_PARTED`) is read by its parts among `units`, which run every leg of
    it between them, and not once more whole; any other lane whole."""
    out: dict[str, list[tuple[str, str | None]]] = {}
    for lane in lanes:
        parts = [(of, part) for of, part in units if of == lane and part is not None]
        out[lane] = parts if lane in runci_plan.LEG_PARTED and parts else [(lane, None)]
    return out


def check(root: Path) -> int:
    """Every declared lane of HEAD has a digest, read with a fixed machine so the check asks the
    tree and not this host, every entry names what HEAD holds, and no presubmit lane is opaque; prints how many lanes are opaque,
    each a debt of its entry."""
    def fixed(channel: str | None) -> dict[str, str]:
        return {"rustc": "check", "cargo": "check", "cc": "check", "python": "check", "machine": "check"}

    try:
        ctx = context(root, "HEAD")
    except DigestError as err:
        print(f"lane_digest: FAIL -- {err}", file=sys.stderr)
        return 1
    failed = 0
    opaque: dict[str, list[str]] = {}
    began, steps = time.monotonic(), []

    def step(what: str) -> None:
        # How long the check took so far, less the steps before: what its time limit is spent on.
        steps.append((what, time.monotonic() - began - sum(seconds for _, seconds in steps)))

    # The selection guard plans a change of HEAD, which reads HEAD's units: made with the lanes in
    # one pool, the parts are there to carry to the changed tree, which then makes only the
    # analyses that read what the change touched.
    try:
        units = [_split_id(u["name"]) for u in _planned(root, "HEAD")[1]]
    except (DigestError, lane_graph.GraphError, GitError):
        units = []  # the guard's own plan says why
    step("planning")
    asked = _asked_of_lanes(list(ctx.dispatch), units)
    analyse_all(ctx, [pair for pairs in asked.values() for pair in pairs] + units)
    step("analysing")
    for lane, pairs in asked.items():
        try:
            recs = [record(root, "HEAD", lane if part is None else f"{lane}:{part}", env_reader=fixed)
                    for _, part in pairs]
        except (DigestError, lane_graph.GraphError, KeyError) as err:
            print(f"lane_digest: FAIL -- lane {lane}: {err}", file=sys.stderr)
            failed += 1
            continue
        why = list(dict.fromkeys(reason for rec in recs for reason in rec["opaque"]))
        if why:
            opaque[lane] = why
    for finding in declaration_findings(ctx.decls, ctx.tree, ctx.spaces) + tier_findings(ctx.decls, opaque):
        print(f"lane_digest: FAIL -- {finding}", file=sys.stderr)
        failed += 1
    step("digesting the lanes")
    # The guards are given what they change here and by no default of theirs: a default is read by
    # whoever imports this module, and each such lane would read the records and programs named.
    failed += _guard_selection(root, ctx, tests_dir=_GUARD_TESTS, unmoved=_GUARD_UNMOVED)
    step("the selection guard")
    failed += _guard_records(root, ctx, paths=_GUARD_RECORDS, readers=_GUARD_RECORD_READERS, any_path=_GUARD_ANY,
                             opaque=tuple(opaque))
    step("the record guard")
    failed += _guard_programs(root, ctx, programs=_GUARD_PROGRAMS, source=_GUARD_SOURCE, keyed=_GUARD_KEYED,
                              unkeyed=_GUARD_UNKEYED, env_reader=fixed)
    step("the program guard")
    print(f"lane_digest: the check took {time.monotonic() - began:.1f} s: "
          + ", ".join(f"{what} {seconds:.1f}" for what, seconds in steps), file=sys.stderr)
    if failed:
        return 1
    print(f"lane_digest: OK -- {len(ctx.dispatch)} lane(s) digested at HEAD; {len(opaque)} opaque "
          f"(always selected): {' '.join(opaque) or 'none'}")
    return 0


#: The change `--check` plans at HEAD to guard the selection: a line added to each integration
#: test of one crate, which builds nothing but that crate's tests. None of these is moved by it: a
#: lint that reads python alone; the selftest of a module that imports the configuration reader,
#: whose top-level paths join the root with crates/ for readers that selftest never calls; and
#: one that asks cargo about the graph, which reads that a test is there and not what it holds.
_GUARD_TESTS = "crates/wz-session-mcu/tests"
_GUARD_UNMOVED = ("C0:python_floor_lint", "C0:doc_rows.selftest", "C0:build_normalization.selftest")
#: The programs a plan runs for a value a lane captures whose output `--check` holds kept across a
#: change to a crate's source (`_guard_programs`), each a path and the words it is given: each
#: reads the tree's declarations, or asks cargo about the graph, alone.
_GUARD_PROGRAMS = ("scripts/wz-verify.sh nostd_workspace_members",)
#: The runs `--check` holds keyed, each printing what it reads of the tree's declarations (the
#: platform declaration reads crate sources too): a plan reads each back while those stand.
_GUARD_KEYED = ("scripts/lib/wz_package.py --required-platforms", "scripts/lib/wz_package.py --lane-plan linux-x86_64-glibc",
                "scripts/lib/no_allocator_link_gate.py --zephyr-build-values",
                "scripts/lib/offline_build.py --firmware-field mcu-admin-node target",
                "scripts/lib/fuzz_seeds.py --reads pcap", "scripts/lib/wz_config.py --build-cargo-args coop",
                "scripts/lib/wz_config.py --resolve-build pico")
#: The runs `--check` holds keyless: what each prints is the machine's (its environment), which no
#: key of the tree holds.
_GUARD_UNKEYED = ("scripts/lib/wz_package.py --ready", "scripts/lib/wz_config.py --pico-config-h query")
_GUARD_SOURCE = "crates/wz-session-core/src/lib.rs"


#: The test records (`scripts/lib/test_sets.py`): a verification run commits pending files there and
#: every landing folds them, so a lane that read them would run again after each, for nothing; the
#: layers print what they ran and the judgement against the records is made outside the lanes. The
#: change `--check` plans writes a record, a removal, a pending file of each kind and a timing.
_GUARD_RECORDS = ("deploy/test-sets/C1ay.txt", "deploy/test-sets/removed.toml",
                  "deploy/test-sets/pending/C1ay.000000000000.txt",
                  "deploy/test-sets/pending/gone/C1ay.000000000000.txt",
                  "deploy/test-sets/times/C1cn.txt", "deploy/test-sets/pending/times/C1cn.000000000000.txt")
#: The units that read the records on purpose: the static legs that hold the tables' form, the
#: completeness criterion that counts a suite's recorded tests, and the paths a landing's filing of
#: them writes, each a part of C0 named by its first leg. The first must move, or the change is not one the planner sees and the guard holds nothing.
_GUARD_RECORD_READERS = ("C0:test_sets.selftest", "C0:completeness_gate.selftest",
                         "C0:derive_outputs_gate.selftest")
#: A file no unit names: the units its addition moves read the whole tree, and move for any change.
_GUARD_ANY = ".lane-digest-guard-any-change"


@_scratch_scoped
def _guard_records(root: Path, ctx: Ctx, *, paths: tuple[str, ...], readers: tuple[str, ...], any_path: str,
                   opaque: tuple[str, ...] = (), tables: dict | None = None) -> int:
    """Plans a change of `paths` at ctx's commit; the number of findings: a unit it moves that is
    not one of `readers`, is not an opaque lane, and is not moved by adding `any_path` alone (a
    reader of the whole tree), each explained; and the first of `readers` not moved."""
    try:
        changed = _paths_changed(root, ctx.tree.commit, list(paths))
        moved, _ = _plan_changed(root, ctx.tree.commit, changed, tables=tables)
        suspects = [u for u in sorted(set(moved) - set(readers)) if u.partition(":")[0] not in opaque]
        if suspects:
            # Asked of these alone: a plan of every unit would take as long again to say it of the rest.
            other = _paths_changed(root, ctx.tree.commit, [any_path])
            analyse_all(context(root, other), [_split_id(u) for u in suspects])
            anything = set(_moved(root, ctx.tree.commit, other, [{"id": u} for u in suspects], None))
            suspects = [u for u in suspects if u not in anything]
    except (DigestError, lane_graph.GraphError, GitError) as err:
        print(f"lane_digest: FAIL -- the record guard could not plan: {err}", file=sys.stderr)
        return 1
    findings = []
    if readers and readers[0] not in moved:
        findings.append(f"it does not move {readers[0]}, which reads them, so the guard holds nothing")
    for unit in suspects:
        said = explain(root, ctx.tree.commit, changed, unit, env_reader=_one_machine)
        findings.append(f"it moves {unit}, and no lane may read them:\n{said}")
    for finding in findings:
        print(f"lane_digest: FAIL -- a change of the test records ({len(paths)} file(s) under "
              f"deploy/test-sets): {finding}", file=sys.stderr)
    return len(findings)


def _guard_argv(command: str) -> tuple[str, list[str]]:
    """The program of a guarded run (a path and the words it is given) and the argv a lane runs it
    with: a shell script, as the wrapper of the gates is, under bash, and any other under python3."""
    path, *words = command.split()
    return path, ["bash" if path.endswith(".sh") else "python3", path, *words]


@_scratch_scoped
def _guard_programs(root: Path, ctx: Ctx, *, programs: tuple[str, ...], source: str, keyed: tuple[str, ...],
                    unkeyed: tuple[str, ...], env_reader: EnvReader | None = None) -> int:
    """Keys a run of each of `programs` (a path and the words it is given) at ctx's commit and at
    that commit with a line added to `source`, and each of `keyed` and `unkeyed` at ctx's
    commit; the number of findings: a program of `programs` with no key or one the line moves,
    one of `keyed` with no key, one of `unkeyed` with a key or with none for another reason than
    what it reads of the environment."""
    try:
        changed = _paths_changed(root, ctx.tree.commit, [source])
    except (DigestError, GitError) as err:
        print(f"lane_digest: FAIL -- the program guard could not change {source}: {err}", file=sys.stderr)
        return 1
    findings = 0
    for command in programs:
        path, argv = _guard_argv(command)
        try:
            recs = [program_record(root, rev, path, argv, env_reader=env_reader) for rev in (ctx.tree.commit, changed)]
        except (DigestError, lane_graph.GraphError, GitError) as err:
            recs, why = [None, None], str(err)
        else:
            why = UNKEYED.get((path, tuple(argv), ""), "this reader cannot say all it reads")
        if recs[0] is None or recs[1] is None:
            print(f"lane_digest: FAIL -- {command} has no key ({why}): a plan runs it every time",
                  file=sys.stderr)
            findings += 1
        elif recs[0] != recs[1]:
            moved = sorted({json.dumps(x) for x in recs[0]["files"]} ^ {json.dumps(x) for x in recs[1]["files"]})
            print(f"lane_digest: FAIL -- a line added to {source} moves the key of {command}, which "
                  f"reads the graph alone: a plan runs it again for every change (files that differ: "
                  f"{', '.join(json.loads(x)[0] for x in moved[:6]) or 'none'})", file=sys.stderr)
            findings += 1
    for command in (*keyed, *unkeyed):
        path, argv = _guard_argv(command)
        try:
            rec = program_record(root, ctx.tree.commit, path, argv, env_reader=env_reader)
        except (DigestError, lane_graph.GraphError, GitError) as err:
            rec, why = None, str(err)
        else:
            why = UNKEYED.get((path, tuple(argv), ""), "")
        if command in keyed:
            if rec is None:
                print(f"lane_digest: FAIL -- {command} has no key ({why or 'none said'}): a plan runs it every time",
                      file=sys.stderr)
                findings += 1
            continue
        if rec is not None:
            print(f"lane_digest: FAIL -- {command} has a key, and what it prints is this machine's: a plan "
                  f"would read back another machine's answer", file=sys.stderr)
            findings += 1
        elif "environment" not in why:
            print(f"lane_digest: FAIL -- {command} has no key for another reason than the machine it reads "
                  f"({why or 'none said'})", file=sys.stderr)
            findings += 1
    return findings


@_scratch_scoped
def _guard_selection(root: Path, ctx: Ctx, *, tests_dir: str, unmoved: tuple[str, ...], tables: dict | None = None) -> int:
    """Plans a line added to each Rust source under `tests_dir` at ctx's commit and prints what it
    moves and how long the plan took; the number of findings: no source to change, nothing moved,
    or a unit of `unmoved` moved, which it explains (`explain`)."""
    tests = sorted(p for p in ctx.tree.under(tests_dir) if p.endswith(".rs"))
    if not tests:
        print(f"lane_digest: FAIL -- the selection guard changes the integration tests under {tests_dir}, "
              f"and the tree has none: name another crate's", file=sys.stderr)
        return 1
    start = time.monotonic()
    try:
        changed = _paths_changed(root, ctx.tree.commit, tests)
        moved, total = _plan_changed(root, ctx.tree.commit, changed, tables=tables)
    except (DigestError, lane_graph.GraphError, GitError) as err:
        print(f"lane_digest: FAIL -- the selection guard could not plan: {err}", file=sys.stderr)
        return 1
    seconds = time.monotonic() - start
    findings = []
    if not moved:
        findings.append("it moves no unit, so no lane builds those tests")
    for unit in unmoved:
        if unit in moved:
            said = explain(root, ctx.tree.commit, changed, unit, env_reader=_one_machine)
            findings.append(f"it moves {unit}, which reads no Rust source:\n{said}")
    for finding in findings:
        print(f"lane_digest: FAIL -- a line added to {len(tests)} test file(s) under {tests_dir}: {finding}",
              file=sys.stderr)
    print(f"lane_digest: a line added to {len(tests)} test file(s) under {tests_dir} moves {len(moved)} of "
          f"{total} unit(s), planned in {seconds:.1f} s", file=sys.stderr)
    return len(findings)


def main() -> int:
    ap = argparse.ArgumentParser(description="RFC 0001 D(L, t): the digest a lane's verdict is keyed by")
    ap.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    ap.add_argument("--rev", default="HEAD")
    ap.add_argument("--base")
    ap.add_argument("--head", default="HEAD")
    ap.add_argument("--from", dest="source", metavar="REV")
    ap.add_argument("--decls-from", metavar="REV",
                    help="with --keyed or --digest, read a lane --rev does not declare by REV's entry")
    group = ap.add_mutually_exclusive_group()
    group.add_argument("--selftest", action="store_true")
    group.add_argument("--check", action="store_true")
    group.add_argument("--lanes", action="store_true")
    group.add_argument("--keyed", nargs="?", const="", metavar="IDS",
                       help="each unit of IDS, comma-separated, or every one, with its digest")
    group.add_argument("--digest", metavar="ID")
    group.add_argument("--digests", action="store_true")
    group.add_argument("--record", metavar="ID")
    group.add_argument("--explain", metavar="ID")
    group.add_argument("--tests", metavar="ID",
                       help="the tests of the unit the change moves (narrow): package|target|prefix lines")
    group.add_argument("--select", action="store_true")
    group.add_argument("--range", metavar="A..B", help=f"what a change of {JOB_DECL} from A to B breaks")
    group.add_argument("--plan-for-paths", nargs="+", metavar="PATH")
    ap.add_argument("--plan-for-diff", metavar="A..B",
                    help="plan the change A..B applied to --rev; with --explain, explain the unit there")
    args = ap.parse_args()
    if args.plan_for_diff and not (args.explain or args.tests) and any(
            (args.selftest, args.check, args.lanes, args.keyed is not None, args.digest, args.digests, args.record,
             args.select, args.range, args.plan_for_paths)):
        ap.error("--plan-for-diff goes alone, with --explain or with --tests")
    if args.selftest:
        with wz_jobs.fixed(2):
            return selftest()
    if args.check:
        try:
            return check(args.root)
        finally:
            print(report(), file=sys.stderr)
    if not any((args.selftest, args.check, args.lanes, args.keyed is not None, args.digest, args.digests,
                args.record, args.explain, args.tests, args.select, args.range, args.plan_for_paths,
                args.plan_for_diff)):
        ap.error("say what to do: --selftest, --check, --lanes, --keyed, --digest, --digests, --record, --explain, "
                 "--tests, --select, --range, --plan-for-paths or --plan-for-diff")
    if ((args.explain or args.tests) and not args.plan_for_diff or args.select) and not args.base:
        ap.error("--explain, --tests and --select compare two trees: give --base (or --plan-for-diff with "
                 "--explain or --tests)")
    if args.decls_from and args.keyed is None and not args.digest:
        ap.error("--decls-from says whose entries --keyed and --digest read")
    if args.source and not args.plan_for_paths:
        ap.error("--from says what --plan-for-paths changes its paths to")
    try:
        if args.lanes:
            for u in lanes(args.root, args.rev):
                print(json.dumps(u, sort_keys=True, separators=(",", ":")))
        elif args.keyed is not None:
            names = [name for name in args.keyed.split(",") if name] or None
            for u in keyed_lanes(args.root, args.rev, names, decls_from=args.decls_from):
                print(json.dumps(u, sort_keys=True, separators=(",", ":")))
            keep_stores()
        elif args.digest:
            print(digest(args.root, args.rev, args.digest, decls_from=args.decls_from))
            keep_stores()
        elif args.digests:
            for lane_id, value in digests(args.root, args.rev):
                print(lane_id, value)
        elif args.record:
            print(json.dumps({**record(args.root, args.rev, args.record),
                              "named": named_reads(args.root, args.rev, args.record)}, sort_keys=True, indent=1))
        elif args.range:
            start, sep, end = args.range.partition("..")
            if not sep or not start or not end:
                ap.error("--range takes a range A..B")
            found, asked = changed_row_findings(args.root, start, end)
            for line in found:
                print(line)
            print(f"lane_digest: {asked} job(s) whose entry of {JOB_DECL} changed, {len(found)} finding(s)")
            return 1 if found else 0
        elif args.tests:
            if args.plan_for_diff:
                start, sep, end = args.plan_for_diff.partition("..")
                if not sep or not start or not end:
                    ap.error("--plan-for-diff takes a range A..B")
                with scratch_objects(args.root):
                    base, changed = diff_commit(args.root, args.rev, start, end)
                    narrowed = narrow(args.root, base, changed, args.tests)
            else:
                narrowed = narrow(args.root, args.base, args.head, args.tests)
            for package, target, prefix in narrowed.tests or ():
                print(f"{package}|{target}|{prefix}")
            how = "runs whole" if narrowed.tests is None else f"runs {len(narrowed.tests)} module filter(s)"
            print(f"lane_digest: {args.tests} {how}: {narrowed.why}", file=sys.stderr)
        elif args.explain and args.plan_for_diff:
            start, sep, end = args.plan_for_diff.partition("..")
            if not sep or not start or not end:
                ap.error("--plan-for-diff takes a range A..B")
            with scratch_objects(args.root):
                base, changed = diff_commit(args.root, args.rev, start, end)
                print(explain(args.root, base, changed, args.explain))
        elif args.explain:
            print(explain(args.root, args.base, args.head, args.explain))
        elif args.plan_for_paths:
            moved, total = plan_for_paths(args.root, args.rev, args.plan_for_paths, args.source)
            for lane_id in moved:
                print(lane_id)
            print(f"lane_digest: a change to {len(args.plan_for_paths)} path(s) moves {len(moved)} of {total} "
                  f"unit(s)", file=sys.stderr)
        elif args.plan_for_diff:
            start, sep, end = args.plan_for_diff.partition("..")
            if not sep or not start or not end:
                ap.error("--plan-for-diff takes a range A..B")
            moved, total = plan_for_diff(args.root, args.rev, start, end)
            for lane_id in moved:
                print(lane_id)
            print(f"lane_digest: the change {args.plan_for_diff} on {args.rev} moves {len(moved)} of {total} "
                  f"unit(s)", file=sys.stderr)
        else:
            for lane_id in select(args.root, args.base, args.head):
                print(lane_id)
    except (DigestError, lane_graph.GraphError, GitError) as err:
        print(f"lane_digest: {err}", file=sys.stderr)
        return 2
    finally:
        print(report(), file=sys.stderr)
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
