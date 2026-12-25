#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the merge of the files this tree derives: every Cargo.lock, the files
scripts/lib/wz_config.py generates from deploy/wz-config.toml, the package fixtures
scripts/lib/wz_package.py writes from it, and the files the landing derives.

## Why a derived file has a merge of its own

A derived file is a function of other files. cargo writes a workspace's Cargo.lock from its
manifests and the lock it found; wz_config.py writes its files from the declaration. Two branches
that each add a dependency, or each add a capability, meet in the derived file as a text conflict
though their inputs merge cleanly, and a text merge that does succeed can still give a file the
merged inputs do not derive: a lock that keeps a package no manifest asks for any more, or one that
lacks the dependency a manifest one side edited gained. Neither side's copy is the merge either:
each lacks what the other side's inputs added. The merge of a derived file is what its deriver
makes of the merged inputs.

## A Cargo.lock

The merge has two stages.

1. The three copies are merged as what they are, a set of packages, each a name, a version, a
   source, a checksum and the packages it depends on (`merge_locks`):
   * a package one side added or removed is added or removed; a package's dependencies merge as a
     set, the ancestor's less what either side removed plus what either added;
   * a package both sides moved to other versions, to versions that differ, is refused, and so is
     one package with two checksums and a lock format both sides changed differently;
   * a package the merge depends on that one side removed comes back with what it needs, and a
     package no package of the merge depends on any more leaves, with what only it needed, unless
     it is a root (a workspace member, which no package depends on);
   * the result is written in cargo's own encoding, so a lock cargo would not rewrite is written
     byte for byte as cargo writes it.
   This carries what each side changed in the lock alone: a version one side moved with
   `cargo update -p` is in no manifest, and a resolution that started from either side's lock
   would keep that side's version wherever it still satisfies the manifests.
2. cargo then resolves the workspace of the merged tree, offline, starting from that lock
   (`cargo metadata --offline`, which writes the lock a build of the merged tree would write: what
   is locked stays, and only what the merged manifests ask for moves). Stage 1 sees the lock only:
   a path package's dependencies are its manifest's, and a manifest one side edited reaches this
   lock on that side only when the side's workspace reaches the package. In the replay below one
   merge is exactly that, and stage 1 alone misses the dependency the edit added.

Stage 2 takes its inputs in two steps, as a hermetic build does, so the merge is a function of the
two commits and never of what the machine that runs it downloaded before:

* the crates: exactly the packages the copies of the lock name that the merge's commits hold (ours,
  theirs and each merge base's), in one directory of the merge's own (`fetch`). Of a crate cargo
  resolves by its manifest alone, so a crate of crates.io is there as its manifest and an empty file
  at each place a target of it has (`crate_shape`), and that is kept by the checksum its lock holds
  (`CRATES_KEPT`): the .crate is read from the machine's download cache once, its digest held to the
  checksum, and a crate that cache lacks is downloaded there first (`cargo fetch` of the copies). A
  lock that names a package of another source, a git remote, is vendored whole
  (`cargo vendor --locked`);
* the resolution: `cargo metadata --offline` with a download cache of its own, empty, and each
  source the locks use replaced by that directory, so the crates the locks pin are the only ones
  it can take.

Neither reads more of a tree than its manifests, so of a tree only what `LOCK_READS` names is
written out, and each Rust source as an empty file: cargo finds a package's targets by the names.
Writing four whole trees and unpacking every crate took 10 to 33 s for each merge of a lock, where the
resolution takes under one, and a landing makes such a merge for each item that moves a lock.

The resolution never reaches the network; the fetch takes only what a committed lock pins by
checksum. A merged workspace that needs a crate no copy of the lock pins (a manifest asks for a
version none holds) is the one conflict left to a person, and is refused with the crate named,
`offline resolution needs <crate>, which no lock of the merge pins`. A fetch that did not give a
crate is refused as that, `fetch failed: <crate>`, with cargo's own lines. A side whose lock its own
manifests move merges by what it pins; where the copies are vendored it is refused as
`fetch failed: the <side> copy of <lock> is not the lock of its own manifests`.

## A generated file

A generated file is written by one generator of the table (`GENERATORS`, `generator_of`): the
package fixtures under deploy/fixtures/manifests (each synthetic package and the corpus's index)
by scripts/lib/wz_package.py --write-fixtures, every other one by scripts/lib/wz_config.py --write,
which writes the fixtures too. The merged tree's own generator writes it there, and the merge of
the path is the file it wrote. A path the merged declaration no longer generates is refused:
neither side's copy is the merge. A fixture's bytes need not be UTF-8 (a synthetic library), and
are carried as they are.

git runs the driver once for each path, and one run of a generator writes every path of the
merge it writes (a switch moves each fixture's config.h and manifest). So the merge's first path
derives them all: the nested merge names to the driver the paths git hands it (`ASKED`), each
generator those paths need runs once, in the table's order, a run of wz_config.py standing for
wz_package.py's, and what they wrote is kept in the git directory (`KEPT`), named by our HEAD,
the commit merged and the drivers and attributes, where the merge's other paths read it with no
tree written out and no generator run. The next merge's derivations replace it.

A generated Rust file is then what rustfmt makes of those bytes, with the edition the merged
tree's `scripts/lib/rust-fmt-scope.sh` resolves for it: the stage every commit of a regenerated
file passes (the pre-commit hook grades the staged bytes with that edition and refuses any it would
format). A generator whose layout drifts from rustfmt's on one line would otherwise give a merge no
commit can carry, and a regeneration that does carry it would differ from the merge. A Rust file in
no package of a workspace is not graded there, so it is not formatted here either.

## A file the landing derives

The landing queue's integrator runs the derive actions of bx.toml's `[land] derive` on every
candidate. A file one of them writes whole, on every landing and from other files alone
(`landing_derived`; the size register's view is one), is what the landing writes there whatever a
merge left in it. Where no build or check reads a branch's copy (the view), its merge is our copy,
with or without a merged tree to derive from: two branches that each carry a copy of their own
never conflict in it.

The generated files are such files too: `[actions.wz-config-write]` (`GENERATE_ACTION`,
`generation`) runs the generator on each candidate that changes what it reads, and the landing
commits what it writes, so main never holds a generated file its declaration does not give. A
build of the merged tree reads them before any landing does, so they are still derived here from
the merged tree; where this merge cannot derive one (no one commit merged, or an input of the
generator unmerged) it is our copy, which the landing writes again, and never a conflict. A
generator that refuses the merged tree still refuses the path: that is a conflict of the merged
declaration, and the landing's run would refuse it too.

`landing_derived` reads which files those are from bx.toml alone, and is the one place that says
it: gate 0m (merge_keeps_parents_gate.py) judges no such file either. A derive that folds what a
branch brought into a file that keeps what it held (the store, a test record, an ABI register)
reads the file it writes, or has a `when`, and what a merge drops there no landing brings back: its
outputs are not among them.

## Where the merged tree comes from

git runs a merge driver on the three copies of one path while the merge is still in memory, so the
merged tree does not exist yet. `git merge` names the commit it merges in the environment of every
program it runs (`GITHEAD_<commit>`); with it the driver asks `git merge-tree --write-tree HEAD
<commit>` for the merged tree, writes it out into a scratch directory (each submodule as this
checkout holds it at the merged commit) and derives there. That nested merge runs the drivers of
the tree again, but this one's paths keep our copy, because a derived file's copy in the nested tree
is never read: the merge that asked for the tree derives it. The shell does that, in the place of
each registered command that runs this driver (`OWN_COMMAND`); one whose spelling that does not
match runs, and `WZ_DERIVED_MERGE_NESTED` tells it to keep our copy. The nested merge runs in a
scratch work tree of links to the checkout (`git_tree.links_beside`), where git writes the three
files it hands each driver, so a merge ended while a driver runs leaves them in a scratch directory
and never in the checkout.

Every scratch directory lies under one parent of the system's temporary directory and is named by
the process that made it (`SCRATCH_PARENT`). A run ended by SIGTERM, SIGHUP or SIGINT, as a hook's or
the queue's timeout ends one, unwinds and takes its own away (`_exit_on_signals`); one ended by
SIGKILL cannot, and the next run takes away the directories of every run that no longer lives
(`sweep_scratch`).

Where a history has two merge bases, git first merges those into the ancestor, by the same driver and
under the same `GITHEAD_<commit>`, and asks that inner merge for markers longer than the outer one's
(%L). What the merged tree derives is not an ancestor of its sides: given as one, it made git take
their lock whole wherever ours was already the merge, and a dependency our side added left with no
word (2026-12-24). So the inner merge has no one commit merged either.

When there is no one commit merged (a pick, a rebase, an octopus merge, the merge of two merge
bases) or the merge leaves a path the derivation reads unmerged, there is no merged tree to derive from: a lock is merged by stage 1
alone and a generated file by git's text merge (our copy where the landing derives it, above), and
the reason is printed. Nothing is derived from inputs no one has merged yet. A path the derivation
reads is one of the generator action's inputs (`generation`) for a generated file, and one cargo
reads to resolve (`LOCK_READS`) for a lock; with no generator action declared every path is one.
Another unmerged path (a source both sides changed) leaves the derivation as it is: what it derives
does not read that path, so the resolution of its conflict moves no derived byte, and the derived
files no longer meet as a second conflict beside it.

## The driver

`--merge O A B P` is a git merge driver (`%O %A %B %P`): the ancestor's, our and their copy, and
the path, which says what the file is (a `Cargo.lock`, a file the landing derives, or a file
wz_config.py generates). The merge is written into A and the exit is 0. A refused merge leaves git's text merge of the three
copies in A, conflict markers and all, prints the reason as the last line on stderr and exits 1,
so the path stays unmerged as it would with no driver. --merge ends 0 or 1, never 2.

`.gitattributes` names the driver `wz-derived` for these paths; git config keeps a driver's
command, so each clone registers it once
with `python3 scripts/lib/merge_drivers.py --install`, which registers each merge bx.toml
declares: its command, then
`|| { [ $? -eq 2 ] && git merge-file --marker-size=%L %A %O %B; }`.

%L is the size of the conflict markers git asks the merge for: two more than the outer merge's
where git first merges a history's two merge bases into one, so that inner merge's conflicts stay
inside the outer conflict's ancestor part. A text merge this driver leaves is written at that size.

git runs the program of our side's tree, and where that tree predates this program or its
--marker-size python exits 2: the second half then gives that merge git's text merge. The landing queue's integrator installs
the driver from `[land.merge.derived]` of bx.toml, which lists the paths one by one, since a path
pattern there may not cover a path another merge covers. --check holds both lists to the files
this tree derives, read off git and the declaration, so a new workspace or a new generated file is
not left to git's text merge unseen.

## The tools of a generator

A generator may fail without a program that is neither python, git nor the account's Rust: both
resolve a library's build with the pinned kconfiglib, and an integrator's account that lacked it
returned every item whose generated files met another's as a conflict. `GENERATORS` names the
tools of bx.toml each one fails without. bx builds a tool in the integrator's account when its
`needed_by` names a hook, before each git command that may run the hook, so --check holds the tool
that gives the hooks each such program (`HOOK_TOOLS`) to a hook `git merge` runs, where the drivers
run, to pre-push, whose gate 0m makes a pushed merge again at the pins of the pushed tree, and to the
version the runs' tool pins. The other way round, a tool whose `needed_by` names a generator's
script is one `GENERATORS` gives it. A tool a generator comes to call that neither names is found by
neither: its first run without it says so.

The generator a merge runs is the merged tree's, and it looks for a tool where the code and the
bx.toml of that tree say. A tree older than the hooks' entry does not look there, and the
integrator's account holds that entry alone: gate 0m, which makes the merges of a branch again,
would refuse there a merge that passes where it was made. So the driver gives each generator the
modules of its tools (PYTHONPATH), from the places this checkout's bx.toml names, at the version
the merged tree pins (`GitHost._tool_modules`).

A hook's PATH begins with the directory of each tool named for it, so a tool whose directory holds a
python has every script the hooks call run by that python: a venv named so had pre-commit end on a
module the account's python3 has and the venv's does not. --check refuses such a tool
(`hook_path_findings`), by its `path` anywhere and by what stands beside it where the machine holds
it, and names the modules the hooks' scripts would lose.

## Interface

    Malformed                       a ValueError: a text that is no lock this merge reads
    Refused                         a ValueError: copies that do not merge, or a merged tree that
                                    does not derive
    parse_lock(text) -> Lock        Lock(version, packages), each Package(name, version, source,
                                    checksum, deps); an empty text is the empty lock
    render_lock(lock) -> str        cargo's encoding of the lock
    merge_locks(base, ours, theirs) -> Lock
    merge_path(path, base, ours, theirs, host) -> Outcome
                                    the merge of one derived path, with the host giving git,
                                    cargo's fetch and resolution and the merged tree's
                                    generator (GitHost)
    landing_derived(bx_text) -> frozenset[str]
                                    the files every landing derives whole from other files
    generation(bx_text) -> (inputs, outputs) | None
                                    what the landing's derive of the generated files reads and
                                    writes, where [land] derive names it
    derived_paths(root) -> set[str] every tracked Cargo.lock, every generated file and every file
                                    the landing derives
    GENERATORS, generator_of(path) -> Generator
                                    the programs that write the generated files, and the one
                                    whose run writes a path
    generated_paths(root) -> {path: generator name}
                                    every generated file, by the program that writes it

    python3 scripts/lib/derived_merge.py --selftest
    python3 scripts/lib/derived_merge.py --check       .gitattributes and [land.merge.derived]
                                                       name exactly the files this tree derives,
                                                       the table gives each generated file to
                                                       the program that writes it, and bx.toml
                                                       gives the integrator each tool the table
                                                       names, and the landing derives exactly the
                                                       generated files from what their generator
                                                       reads (generation_findings)
    python3 scripts/lib/derived_merge.py --merge O A B P [--marker-size=N]
                                                       a text merge left with markers of N
                                                       characters (7)

## The replay

`scripts/lib/derived_merge_replay.json` holds every merge of this repository's history whose two
parents both changed one Cargo.lock, read when this program was written: the packages of the four
copies (the ancestor's, both parents' and the one the person committed), each copy as indexes into
one pool of packages and a checksum as a digest of its text, which is all a merge compares.
--selftest merges each by stage 1 and holds it to its recorded verdict: the person's lock, or,
where it is not, the reason. Stage 2 needs cargo and each merge's tree, so its outcome is a
measurement recorded with the case (`cargo`), not part of the selftest: cargo run on the tree the
person committed with stage 1's lock in place of the person's, read as `same` (the person's lock),
`same as cargo on the person's tree` (the lock cargo writes there from the person's own lock too,
which the person committed stale) or a refusal cargo gives the person's own tree as well.
"""

from __future__ import annotations

import argparse
import ast
import contextlib
import functools
import hashlib
import importlib
import io
import json
import os
import pathlib
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tarfile
import tempfile
from dataclasses import dataclass
from typing import Iterator

# `tomllib` is stdlib from 3.11 and the floor is 3.10: the floor's TOML reader is a sibling, and a
# merge driver is run as `python3 scripts/lib/derived_merge.py`, so its directory is put first.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from git_tree import (FIXTURE_COMMIT_ENV, Fixture, clean_env, env_alternates, git, glob_regex,  # noqa: E402
                      links_beside, object_dirs_env)
import pinning_layout  # noqa: E402  (a workspace that holds wz under its root, laid out in a tree)
from wz_config import (BX_PLATFORM, KCONFIG_HOOK_TOOL, KCONFIG_TOOL, read_decl_toml, tool_entry,  # noqa: E402
                       tool_prefix, venv_sites)

#: What `--check` reads of the tree (changed_gate_selftests.py).
ARM_READS = {
    "--check": ("bx.toml", "mnemosyne.toml", ".gitattributes", ".gitmodules", ".githooks/**", "scripts/**",
                "configs/**", "deploy/**", "vendor/zenoh-pico", "crates/wz-capi-core/src/lib.rs",
                "crates/wz-capi-pico/src/lib.rs", "crates/wz-session-core/src/static_key_ids/fixture.json",
                "crates/wz-zenoh/Cargo.toml", "crates/wz-zenoh/DEFAULT_CONFIG.json5"),
}

ROOT = pathlib.Path(__file__).resolve().parents[2]

LOCK = "Cargo.lock"
#: The generators whose files this merge derives, from the root of a tree.
WZ_CONFIG = "scripts/lib/wz_config.py"
WZ_PACKAGE = "scripts/lib/wz_package.py"
#: Where wz_package.py writes its corpus of package fixtures, from the root of a tree.
FIXTURES = "deploy/fixtures/manifests"
#: Which Rust sources the commit hook formats and with which edition, from the root of a tree.
FMT_SCOPE = "scripts/lib/rust-fmt-scope.sh"
#: The name .gitattributes gives the driver.
DRIVER = "wz-derived"
#: The landing queue's declaration of the driver: `[land.merge.<BX_MERGE>]` of bx.toml.
BX_TOML = "bx.toml"
BX_MERGE = "derived"
BX_DRIVER = "python3 scripts/lib/derived_merge.py --merge %O %A %B %P --marker-size=%L"
#: The landing's derive of the generated files, `[actions.<GENERATE_ACTION>]` of bx.toml: its inputs
#: are what the generator reads of a tree and its outputs every file it writes (`generation_findings`).
GENERATE_ACTION = "wz-config-write"
GENERATE_RUN = f"python3 -I {WZ_CONFIG} --write"
#: What cargo reads of a merged tree to resolve a lock (`cargo metadata --offline`): a manifest, a
#: lock, a configuration, a toolchain pin and the submodules' table. An unmerged path none of these
#: covers moves nothing the resolution reads.
LOCK_READS = ("**/Cargo.toml", "**/Cargo.lock", "**/.cargo/**", "**/rust-toolchain", "**/rust-toolchain.toml",
              ".gitmodules")
#: The source a lock names for a crate of crates.io.
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
#: The directory of the user's cache that holds, by its checksum, what cargo resolves a crate by.
CRATES_KEPT = "wz-crate-shapes"
#: Where cargo looks for a target of a crate that gives it no path.
_TARGET_PLACE = re.compile(r"src/(?:lib|main)\.rs|build\.rs|src/bin/[^/]+(?:/main)?\.rs")
#: A registered command that runs this driver, whatever it wraps it in.
OWN_COMMAND = re.compile(r"derived_merge\.py['\"]?\s+--merge\b")
#: The size of a conflict marker where git asks for none other (its `conflict-marker-size`).
MARKER_SIZE = 7
#: Set by the driver for the merge it asks git for, so its own runs there keep our copy.
NESTED = "WZ_DERIVED_MERGE_NESTED"
#: Set by the driver for that merge too: the file its runs there name their paths in, the paths
#: of the merge git hands the driver.
ASKED = "WZ_DERIVED_MERGE_ASKED"
#: The directory of the git directory one merge's derivations are kept in while git merges its
#: paths one driver run at a time; the next merge's replaces it.
KEPT = "wz-derived-merge"
REPLAY = "scripts/lib/derived_merge_replay.json"
#: A replay case's verdict: the person's lock, another lock, or a refusal.
VERDICTS = ("same", "differs", "refused")

HEADER = ("# This file is automatically @generated by Cargo.", "# It is not intended for manual editing.")
#: git's variables that name a repository or one of its objects; a git run in a submodule must not
#: inherit them. GIT_ATTR_SOURCE is the tree a re-merge reads attributes from (`git --attr-source`,
#: merge_keeps_parents_gate.py), which no submodule holds.
_REPO_VARS = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY",
              "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_PREFIX", "GIT_NAMESPACE", "GIT_ATTR_SOURCE")


#: The one parent of every scratch directory this program makes, in the system's temporary
#: directory, one for each user so that no user's directory blocks another's. A directory under it is
#: named by the process that made it (`_owner_tag`): a run that a SIGKILL or a lost terminal ended
#: runs no `finally`, and the next run tells its directories from a live run's by that name.
SCRATCH_PARENT = "wz-derived"
#: The signals a hook's or the landing queue's timeout ends a run with: each is raised as
#: `SystemExit` (`_exit_on_signals`), so the `finally` of every scratch directory runs.
ENDING_SIGNALS = ("SIGTERM", "SIGHUP", "SIGINT")
_SCRATCH_NAME = re.compile(r"(\d+)-(\d+|x)-")
_swept: list[pathlib.Path] = []


def scratch_parent() -> pathlib.Path:
    uid = getattr(os, "getuid", None)
    name = SCRATCH_PARENT if uid is None else f"{SCRATCH_PARENT}-{uid()}"
    return pathlib.Path(tempfile.gettempdir()) / name


def _process_start(pid: int) -> str | None:
    """When process `pid` started, as field 22 of /proc/<pid>/stat (clock ticks since boot), which a
    later process given the same pid does not share; None when no process has the pid; "" when it
    lives and the system does not say when it started. A system that cannot be asked keeps it."""
    try:
        text = pathlib.Path(f"/proc/{pid}/stat").read_text(encoding="ascii", errors="replace")
    except FileNotFoundError:
        if pathlib.Path("/proc/self/stat").is_file():
            return None
    except OSError:
        return ""
    else:
        # The command's name, field 2, is in parentheses and may hold spaces or parentheses itself.
        fields = text[text.rfind(")") + 1:].split()
        return fields[19] if len(fields) > 19 else ""
    if os.name == "nt":
        # os.kill there ends the process it names whatever the signal.
        return ""
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return None
    except OSError:
        return ""
    return ""


def _owner_tag(pid: int) -> str:
    return f"{pid}-{_process_start(pid) or 'x'}"


def _lives(pid: int, start: str) -> bool:
    now = _process_start(pid)
    if now is None:
        return False
    return start == "x" or now == "" or now == start


def sweep_scratch(parent: pathlib.Path) -> list[pathlib.Path]:
    """Take away every directory under `parent` whose process no longer runs: the pid it is named by
    names no process, or one that started at another time. The directories taken away."""
    gone: list[pathlib.Path] = []
    if not parent.is_dir():
        return gone
    for entry in sorted(parent.iterdir()):
        named = _SCRATCH_NAME.match(entry.name)
        if named is None or _lives(int(named.group(1)), named.group(2)):
            continue
        shutil.rmtree(entry, ignore_errors=True)
        gone.append(entry)
    return gone


def scratch_dir(prefix: str, parent: pathlib.Path | None = None) -> pathlib.Path:
    """A new directory of this process under `parent` (`scratch_parent()`), for the caller to take
    away. The first of a process's directories takes away the ones dead runs left there."""
    parent = scratch_parent() if parent is None else parent
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    if parent not in _swept:
        _swept.append(parent)
        sweep_scratch(parent)
    return pathlib.Path(tempfile.mkdtemp(prefix=f"{_owner_tag(os.getpid())}-{prefix}-", dir=parent))


@contextlib.contextmanager
def in_scratch(prefix: str, parent: pathlib.Path | None = None) -> Iterator[pathlib.Path]:
    """A directory of this process (`scratch_dir`), taken away when the block ends, a signal of
    `ENDING_SIGNALS` included once `_exit_on_signals` turned it into `SystemExit`."""
    made = scratch_dir(prefix, parent)
    try:
        yield made
    finally:
        shutil.rmtree(made, ignore_errors=True)


def _exit_on_signals() -> None:
    """Raise each signal of `ENDING_SIGNALS` as `SystemExit` with the shell's status for it, so the
    run unwinds through its `finally` blocks; a signal the system lacks is passed over."""
    def ended(signum: int, _frame: object) -> None:
        raise SystemExit(128 + signum)

    for name in ENDING_SIGNALS:
        number = getattr(signal, name, None)
        if number is not None:
            signal.signal(number, ended)


@dataclass(frozen=True)
class Generator:
    """A program of the merged tree that writes derived files: `argv` from the root of a tree, the
    paths it writes (`writes`, globs; empty for every derived file no other generator's globs
    match), the generators a run of it runs too (`covers`), and the tools of bx.toml a run of it
    fails without (`tools`, `tool_findings`)."""
    name: str
    argv: tuple[str, ...]
    writes: tuple[str, ...] = ()
    covers: tuple[str, ...] = ()
    tools: tuple[str, ...] = ()


#: The generators, in the order a merge runs them. wz_config.py --write writes the package
#: fixtures after its own files (`write_package_fixtures`), so a merge that runs it does not run
#: wz_package.py again.
GENERATORS = (
    Generator("wz_config", (WZ_CONFIG, "--write"), covers=("wz_package",), tools=(KCONFIG_TOOL,)),
    Generator("wz_package", (WZ_PACKAGE, "--write-fixtures"), (f"{FIXTURES}/synthetic/**", f"{FIXTURES}/index.json"),
              tools=(KCONFIG_TOOL,)),
)

#: The entry of bx.toml that gives the repository's hooks what a generator's tool gives its runs, where
#: it is another one: a hook's tool heads the hook's PATH, and a run's does not.
HOOK_TOOLS = {KCONFIG_TOOL: KCONFIG_HOOK_TOOL}
#: The name of an interpreter a hook's script would run by, were it first on the hook's PATH.
PYTHON = re.compile(r"python[0-9.]*")

#: Where git finds the repository's hooks (`core.hooksPath`), from the root of a tree.
HOOKS_DIR = ".githooks"
#: The hooks a `git merge` runs (githooks(5)). bx gives a git command the tools of the hooks it runs
#: before the command starts, so a tool one of these names is there when the merge runs its drivers.
MERGE_HOOKS = ("pre-merge-commit", "prepare-commit-msg", "commit-msg", "post-merge")
#: The hook whose gate 0m makes a pushed merge again with the drivers, on the pushed tree's pins.
PUSH_HOOK = "pre-push"


def generator_of(path: str) -> Generator:
    """The generator whose run writes `path`."""
    for generator in GENERATORS:
        if any(glob_regex(pattern).fullmatch(path) for pattern in generator.writes):
            return generator
    return next(g for g in GENERATORS if not g.writes)


def generators_to_run(paths: list[str]) -> list[Generator]:
    """The generators a merge of `paths` runs, each once, in the table's order; one another
    generator covers only where that one fails (GitHost._derive)."""
    names = {generator_of(p).name for p in paths}
    return [g for g in GENERATORS if g.name in names]


class Malformed(ValueError):
    pass


class Refused(ValueError):
    pass


# --- a lock ---------------------------------------------------------------------------------------

#: A package's identity in a lock: (name, version, source or None).
Key = tuple


@dataclass(frozen=True)
class Package:
    name: str
    version: str
    source: str | None
    checksum: str | None
    #: The Keys it depends on, in key order.
    deps: tuple

    @property
    def key(self) -> Key:
        return (self.name, self.version, self.source)


@dataclass(frozen=True)
class Lock:
    version: int | None
    #: Key -> Package.
    packages: dict


def _key_order(k: Key) -> tuple:
    return (k[0], k[1], k[2] or "")


def _semver(v: str) -> tuple:
    """The order cargo sorts a package's versions in: semver's, a pre-release before its release."""
    m = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?", v)
    if m is None:
        raise Malformed(f"the version {v!r} is no semver version")
    pre = m.group(4)
    ids = () if pre is None else tuple((0, int(x), "") if x.isdigit() else (1, 0, x) for x in pre.split("."))
    return (int(m.group(1)), int(m.group(2)), int(m.group(3)), 0 if pre is not None else 1, ids)


def parse_lock(text: str) -> Lock:
    """The packages of a Cargo.lock, each dependency resolved to the key of the package it names.
    An empty text is the empty lock: git gives an empty ancestor for a path both sides added."""
    if not text.strip():
        return Lock(None, {})
    try:
        doc = read_decl_toml(text)
    except ValueError as err:
        raise Malformed(f"no TOML this merge reads: {err}") from None
    extra = set(doc) - {"version", "package"}
    if extra:
        raise Malformed(f"tables this merge does not know: {sorted(extra)}")
    version = doc.get("version")
    if not isinstance(version, int):
        raise Malformed("no lock format version (a format older than 3, which this merge does not write)")
    raw = doc.get("package", [])
    by_name: dict[str, list[dict]] = {}
    for p in raw:
        unknown = set(p) - {"name", "version", "source", "checksum", "dependencies"}
        if unknown:
            raise Malformed(f"fields this merge does not know of {p.get('name')}: {sorted(unknown)}")
        by_name.setdefault(p["name"], []).append(p)

    def resolve(spec: str) -> Key:
        m = re.fullmatch(r"(\S+)(?: (\S+))?(?: \((.+)\))?", spec)
        if m is None:
            raise Malformed(f"the dependency {spec!r} names no package")
        name, version, source = m.groups()
        found = [p for p in by_name.get(name, [])
                 if (version is None or p["version"] == version) and (source is None or p.get("source") == source)]
        if len(found) > 1 and source is None:
            # cargo writes no source for the one package of a name and version that has none
            found = [p for p in found if p.get("source") is None]
        if len(found) != 1:
            raise Malformed(f"the dependency {spec!r} names {len(found)} packages")
        return (found[0]["name"], found[0]["version"], found[0].get("source"))

    packages: dict[Key, Package] = {}
    for p in raw:
        key = (p["name"], p["version"], p.get("source"))
        if key in packages:
            raise Malformed(f"the package {key} is there twice")
        deps = tuple(sorted({resolve(d) for d in p.get("dependencies", [])}, key=_key_order))
        packages[key] = Package(p["name"], p["version"], p.get("source"), p.get("checksum"), deps)
    return Lock(version, packages)


def _quote(s: str) -> str:
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def render_lock(lock: Lock) -> str:
    """The lock in cargo's encoding: packages in cargo's order, and each dependency named by as
    little as tells it apart (its name, its name and version, or those and its source)."""
    if lock.version is None:
        raise Malformed("a lock with no format version")
    versions: dict[str, dict[str, set]] = {}
    for name, version, source in lock.packages:
        versions.setdefault(name, {}).setdefault(version, set()).add(source)

    def named(k: Key) -> tuple:
        name, version, source = k
        if len(versions[name][version]) > 1:
            return (name, version, source)
        return (name, None, None) if len(versions[name]) == 1 else (name, version, None)

    def spelt(e: tuple) -> str:
        name, version, source = e
        return name + (f" {version}" if version is not None else "") + (f" ({source})" if source is not None else "")

    def spelt_order(e: tuple) -> tuple:
        name, version, source = e
        return (name, (0, "") if version is None else (1, version), (0, "") if source is None else (1, source))

    lines = [*HEADER, f"version = {lock.version}"]
    order = sorted(lock.packages, key=lambda k: (k[0], _semver(k[1]), (0, "") if k[2] is None else (1, k[2])))
    for k in order:
        p = lock.packages[k]
        lines += ["", "[[package]]", f"name = {_quote(p.name)}", f"version = {_quote(p.version)}"]
        if p.source is not None:
            lines.append(f"source = {_quote(p.source)}")
        if p.checksum is not None:
            lines.append(f"checksum = {_quote(p.checksum)}")
        if p.deps:
            lines.append("dependencies = [")
            lines += [f" {_quote(spelt(e))}," for e in sorted((named(d) for d in p.deps), key=spelt_order)]
            lines.append("]")
    return "\n".join(lines) + "\n"


def merge_locks(base: Lock, ours: Lock, theirs: Lock) -> Lock:
    """Stage 1: the three locks merged as sets of packages (the module's docstring has the rules)."""
    anc, mine, yours = base.packages, ours.packages, theirs.packages
    if ours.version != theirs.version and base.version not in (ours.version, theirs.version):
        raise Refused(f"the lock format was changed on both sides, to {ours.version} and {theirs.version}")
    version = theirs.version if ours.version == base.version else ours.version
    for name in sorted({k[0] for k in (*anc, *mine, *yours)}):
        was = {k for k in anc if k[0] == name}
        moved_mine = {k for k in mine if k[0] == name} - was
        moved_yours = {k for k in yours if k[0] == name} - was
        if moved_mine and moved_yours and moved_mine != moved_yours:
            raise Refused(f"the package {name} was moved on both sides, to other versions: ours "
                          f"{sorted(k[1] for k in moved_mine)}, theirs {sorted(k[1] for k in moved_yours)}")
    kept = {k for k in (*anc, *mine, *yours)
            if (k in mine and k in yours) or (k in mine and k not in anc) or (k in yours and k not in anc)}
    merged: dict[Key, Package] = {}
    for k in kept:
        o, a, b = anc.get(k), mine.get(k), yours.get(k)
        sums = {p.checksum for p in (o, a, b) if p is not None}
        if len(sums) > 1:
            raise Refused(f"the package {k[0]} {k[1]} has two checksums")
        if a is not None and b is not None:
            was_deps = set(o.deps) if o is not None else set()
            deps = (was_deps & set(a.deps) & set(b.deps)) | (set(a.deps) - was_deps) | (set(b.deps) - was_deps)
            side = a
        else:
            side = a if a is not None else b
            deps = set(side.deps)
        merged[k] = Package(side.name, side.version, side.source, side.checksum,
                            tuple(sorted(deps, key=_key_order)))
    # A dependency of the merge that a side removed comes back, with what it needs.
    todo = [d for p in merged.values() for d in p.deps if d not in merged]
    while todo:
        d = todo.pop()
        if d in merged:
            continue
        back = yours.get(d) or mine.get(d) or anc.get(d)
        if back is None:
            raise Refused(f"the merge depends on {d[0]} {d[1]}, which no copy holds")
        merged[d] = back
        todo += [x for x in back.deps if x not in merged]
    # A package no package of the merge depends on leaves, as cargo drops it, unless it is a root
    # on some side that holds it (a workspace member: no package depends on it).
    held = [{d for p in side.values() for d in p.deps} for side in (anc, mine, yours)]
    while True:
        used = {d for p in merged.values() for d in p.deps}
        gone = [k for k in merged
                if k not in used and all(k in h for side, h in zip((anc, mine, yours), held) if k in side)]
        if not gone:
            break
        for k in gone:
            del merged[k]
    return Lock(version, merged)


def merge_lock_texts(base: str, ours: str, theirs: str) -> str:
    copies = []
    for which, text in (("ancestor's", base), ("our", ours), ("their", theirs)):
        try:
            copies.append(parse_lock(text))
        except Malformed as err:
            raise Refused(f"the {which} copy is no lock this merge reads: {err}") from None
    if copies[1].version is None or copies[2].version is None:
        raise Refused("one side's copy is empty")
    return render_lock(merge_locks(*copies))


# --- what cargo says ------------------------------------------------------------------------------

#: cargo's sentences that name what an offline resolution lacked.
_NEEDS = (
    re.compile(r"no matching package named `([^`]+)` found"),
    re.compile(r"failed to download `([^`]+)`"),
    re.compile(r"failed to select a version for the requirement `([^`]+)`"),
    re.compile(r"failed to get `([^`]+)` as a dependency"),
)
#: cargo's sentences that name a crate a fetch did not get: by its name and version, by the
#: registry's URL of it (crates.io's `.../crates/<name>/<version>/download`, or a template's
#: `.../<name>-<version>.crate`), or the dependency whose source did not load.
_FETCH_FAILED = (
    re.compile(r"failed to download `([^`]+)`"),
    re.compile(r"failed to download from `[^`]*/crates/([^/`]+)/([^/`]+)/download`"),
    re.compile(r"failed to download from `[^`]*/([^/`]+?)-(\d+\.\d+\.\d+[^/`]*)\.crate`"),
    re.compile(r"failed to get `([^`]+)` as a dependency"),
    re.compile(r"failed to load source for dependency `([^`]+)`"),
)
#: cargo's sentence for a lock its workspace's manifests would change, under --locked (the older
#: words, then those of cargo 1.85 on), with the lock's path.
_STALE = re.compile(r"(?:the lock file (\S+) needs to be updated but|cannot update the lock file (\S+) because)"
                    r" --locked was passed")
#: The most of cargo's words a refusal carries.
_DETAIL = 600
#: cargo's progress lines, a verb set right: not part of what went wrong.
_PROGRESS = re.compile(r"^\s+(?:Locking|Adding|Updating|Removing|Downgrading|Downloading|Downloaded|Unchanged"
                       r"|Vendoring)\b")


def scrub(text: str, places: tuple = (), home: str = "") -> str:
    """A machine's paths out of a line that may be read on the public remote: each scratch place
    `(path, name)` by its name (the merged tree is `<merged tree>`), and the home directory `~`."""
    for path, name in places:
        if path:
            text = text.replace(path, name)
    if home and home != "/":
        text = text.replace(home, "~")
    return text


def _cargo_said(stderr: str, places: tuple, home: str) -> str:
    """What cargo said went wrong, on one line, its paths scrubbed."""
    lines = [scrub(line.rstrip(), places, home) for line in stderr.splitlines()]
    lines = [line for line in lines if line.strip() and not _PROGRESS.match(line)]
    first = next((i for i, line in enumerate(lines) if line.startswith("error")), 0)
    said = [line.strip() for line in lines[first:] if not line.strip().startswith(("note:", "help:"))]
    # cargo's first line says what failed and its last the deepest cause; a long chain between
    # them is cut from the middle.
    detail = " | ".join(said) or "no word from cargo"
    if len(detail) > _DETAIL:
        tail: list[str] = []
        while said[1:] and len(" | ".join([said[0], "...", *tail, said[-1]])) <= _DETAIL:
            tail.insert(0, said.pop())
        detail = " | ".join([said[0], "...", *tail])[:_DETAIL]
    return detail


def _named(stderr: str, patterns: tuple) -> list[str]:
    """The crates cargo's sentences name, each once, in the order the patterns find them."""
    named: list[str] = []
    for pattern in patterns:
        for m in pattern.finditer(stderr):
            crate = " v".join(m.groups())
            if crate not in named:
                named.append(crate)
    return named


def cargo_refusal(stderr: str, workspace: str, places: tuple = (), home: str = "") -> str:
    """Why cargo did not resolve the merged workspace from the crates the merge's locks pin, on one
    line, naming each crate it needed and found none of."""
    detail = _cargo_said(stderr, places, home)
    needs = _named(stderr, _NEEDS)
    if needs:
        return (f"offline resolution needs {', '.join(needs)}, which no lock of the merge pins "
                f"(cargo metadata --offline in {workspace}): {detail}")
    return f"cargo metadata --offline in {workspace} did not resolve the merged workspace: {detail}"


def fetch_refusal(stderr: str, workspace: str, places: tuple = (), home: str = "") -> str:
    """Why the crates the merge's locks pin were not fetched, on one line: a side's lock its own
    manifests move, or the crates the registry or a git remote did not give, by name."""
    detail = _cargo_said(stderr, places, home)
    what = f"cargo vendor --locked of the merge's copies of {workspace}/{LOCK}"
    stale = _STALE.search(stderr)
    if stale is not None:
        lock = stale.group(1) or stale.group(2)
        sides = [name[1:-len(" tree>")] for path, name in places
                 if path and name.endswith(" tree>") and lock.startswith(f"{path}/")]
        side = f"the {sides[0]} copy" if sides else "a copy"
        return (f"fetch failed: {side} of {workspace}/{LOCK} is not the lock of its own manifests, so it pins "
                f"no crates to fetch ({what}): {detail}")
    failed = _named(stderr, _FETCH_FAILED)
    if failed:
        return f"fetch failed: {', '.join(failed)} ({what}): {detail}"
    return f"fetch failed ({what}): {detail}"


# --- the merge of one path ------------------------------------------------------------------------


@dataclass
class Outcome:
    #: What A holds after the merge; None leaves git's text merge of the three copies there.
    text: str | None
    #: Why the path stays unmerged.
    refused: str | None = None
    #: What the merge could not do, printed when it ends.
    note: str | None = None


def merge_path(path: str, base: str, ours: str, theirs: str, host) -> Outcome:
    """The merge of one derived path (the module's docstring has the stages). `host` gives what
    the merge asks of git, cargo and the merged tree's generator: GitHost's methods."""
    is_lock = pathlib.PurePosixPath(path).name == LOCK
    if host.nested():
        return Outcome(ours)
    try:
        landing = host.landing_derived()
        made = host.generation()
    except Refused as err:
        return Outcome(None, refused=str(err))
    generated = made is not None and path in made[1]
    if path in landing and not generated:
        return Outcome(ours, note=f"{path}: our copy, since the landing derives the file again")
    # A generated file the landing writes again: where it cannot be derived here it is our copy.
    kept = path in landing
    reads = LOCK_READS if is_lock else (None if made is None else made[0])
    start = None
    if is_lock:
        try:
            start = merge_lock_texts(base, ours, theirs)
        except (Refused, Malformed) as err:
            return Outcome(None, refused=str(err))
    commit = host.theirs()
    why = None
    tree = None
    try:
        if commit is None:
            why = ("no one commit is merged (a pick, a rebase, an octopus merge, or the merge of a history's two "
                   "merge bases), so there is no merged tree")
        else:
            # What a lock is resolved by is a handful of manifests: a table's driver, which can take as
            # long as the resolution, is run for the merge itself and not again for this one.
            tree, unmerged = host.merged_tree(commit, LOCK_READS if is_lock else None)
            read = unmerged if reads is None else [p for p in unmerged if _covered(list(reads), p)]
            if read:
                shown = ", ".join(read[:3]) + (", ..." if len(read) > 3 else "")
                why = f"the merge leaves {len(read)} path(s) it derives from unmerged ({shown})"
        if why is not None:
            if is_lock:
                return Outcome(start, note=f"{path}: the lock merged by its packages, not resolved by cargo: {why}")
            if kept:
                return Outcome(ours, note=f"{path}: our copy, which the landing derives again: {why}")
            return Outcome(None, note=f"{path}: git's text merge, not generated: {why}")
        with host.materialize(tree, LOCK_READS if is_lock else None) as root:
            if is_lock:
                # Fetched first, by the locks the merge's commits hold, and resolved after with no
                # crate but those: the merge is the trees', whatever this machine downloaded before.
                sides = [("ours", "HEAD"), ("theirs", commit), *(("ancestor", b) for b in host.merge_bases(commit))]
                text = host.resolve(root, path, start, host.fetch(root, path, sides))
            else:
                text = host.generate(root, path)
                if path.endswith(".rs"):
                    text = host.rustfmt(root, tree, path, text)
    except Refused as err:
        return Outcome(None, refused=str(err))
    return Outcome(text)


def lay_out_in_place(tree: pathlib.Path, workspace: str) -> None:
    """A pinning repository's workspace of `tree` (`pinning_layout`) with wz under its root, a link to
    `tree` itself, so that cargo reads its lock as the repository's own build does; any other
    workspace as it is."""
    directory = tree / workspace
    if pinning_layout.needs_layout(directory):
        pinning_layout.link_wz(directory, tree)


def _read_json(path: pathlib.Path) -> dict | None:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def _keep(path: pathlib.Path, data: bytes) -> None:
    """`data` written at `path` whole or not at all: a driver ended while it writes leaves the
    merge's next path to derive it again, never to read half of it."""
    path.parent.mkdir(parents=True, exist_ok=True)
    part = path.with_name(f".{path.name}.{os.getpid()}")
    part.write_bytes(data)
    os.replace(part, path)


def _touch(root: pathlib.Path, paths: list[str]) -> None:
    """An empty file at each of `paths` under `root`."""
    for directory in sorted({os.path.dirname(path) for path in paths}):
        (root / directory).mkdir(parents=True, exist_ok=True)
    for path in paths:
        (root / path).touch()


def crate_shape(names: list[str], manifest: str) -> list[str]:
    """The files of a crate, of its files' `names`, by which cargo finds the targets of its `manifest`:
    those at the places a target has with no path of its own, and those the manifest gives as one."""
    told = set(re.findall(r'(?m)^path = "([^"\\]+)"$', manifest))
    return sorted(n for n in names if (n in told or _TARGET_PLACE.fullmatch(n))
                  and not n.startswith("/") and ".." not in n.split("/"))


def _keep_crate(at: pathlib.Path, package: Package, data: bytes) -> pathlib.Path | None:
    """`at`, the shape of the crate whose .crate is `data`, made whole or not at all; None where the
    archive has no manifest."""
    top = f"{package.name}-{package.version}/"
    names: list[str] = []
    manifest = None
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
        for member in tar:
            name = member.name.removeprefix(top)
            if member.isfile():
                names.append(name)
                if name == "Cargo.toml":
                    manifest = tar.extractfile(member).read()
    if manifest is None:
        return None
    part = pathlib.Path(tempfile.mkdtemp(prefix=".part-", dir=at.parent))
    try:
        (part / "Cargo.toml").write_bytes(manifest)
        _touch(part, crate_shape(names, manifest.decode("utf-8")))
        (part / ".cargo-checksum.json").write_text(json.dumps({"files": {}, "package": package.checksum}),
                                                   encoding="utf-8")
        with contextlib.suppress(OSError):
            # Another merge may have kept it in between: its own is the same.
            part.rename(at)
    finally:
        shutil.rmtree(part, ignore_errors=True)
    return at if at.is_dir() else None


def _held(entry: pathlib.Path | None, key: str, data: bytes) -> dict:
    """A derived file's bytes, kept under `entry` by the digest of `key`, or held in the answer."""
    if entry is None:
        return {"data": data}
    name = hashlib.sha256(key.encode("utf-8")).hexdigest()[:32]
    _keep(entry / "texts" / name, data)
    return {"file": name}


def _taken(held: dict, entry: pathlib.Path | None) -> str:
    """What _held kept, as merge_path's text (bytes that are no UTF-8 kept as they are), or the
    refusal kept in its place."""
    if "refused" in held:
        raise Refused(held["refused"])
    data = held["data"] if "data" in held else (entry / "texts" / held["file"]).read_bytes()
    return data.decode("utf-8", "surrogateescape")


class CrateHost:
    """How a lock is resolved from the crates locks pin and no others: the shapes of crates kept by
    checksum, a directory of them as the one source cargo sees, and the resolution (the module's
    docstring, "A lock"). It asks nothing of git, so a tree that is no checkout is resolved too
    (cargo_locks.py)."""

    def __init__(self, env: dict | None = None) -> None:
        self.env = dict(os.environ if env is None else env)
        self.missing: list[str] = []

    def _ready(self, root: pathlib.Path) -> None:
        """The tree at `root` is there."""

    def _foreign_env(self) -> dict:
        """The environment of a program that is not this repository's git: no variable naming
        this repository, and none naming the nested merge."""
        return {k: v for k, v in self.env.items() if k not in _REPO_VARS and k not in (NESTED, ASKED)}

    def _home(self) -> str:
        return self.env.get("HOME") or os.path.expanduser("~")

    def _crates_kept(self, scratch: pathlib.Path) -> pathlib.Path:
        """Where this user's shapes of crates are kept from one merge to the next; in `scratch`, for this
        merge alone, where the user's cache takes none."""
        kept = pathlib.Path(self.env.get("XDG_CACHE_HOME") or pathlib.Path(self._home()) / ".cache") / CRATES_KEPT
        with contextlib.suppress(OSError):
            kept.mkdir(parents=True, exist_ok=True)
        if not os.access(kept, os.W_OK):
            kept = scratch / CRATES_KEPT
            kept.mkdir()
        return kept

    def _shapes(self, kept: pathlib.Path, crates: list) -> dict:
        """The directory in `kept` of each of `crates` (Key -> path): there already by its checksum, or
        made of its .crate in cargo's download cache; none for one neither holds."""
        downloads = pathlib.Path(self.env.get("CARGO_HOME") or pathlib.Path(self._home()) / ".cargo") / "registry/cache"

        def shape(package: Package) -> pathlib.Path | None:
            at = kept / package.checksum
            if at.is_dir():
                return at
            for registry in sorted(downloads.glob("*")):
                try:
                    data = (registry / f"{package.name}-{package.version}.crate").read_bytes()
                except OSError:
                    continue
                if hashlib.sha256(data).hexdigest() == package.checksum:
                    return _keep_crate(at, package, data)
            return None

        return {p.key: at for p in crates if (at := shape(p)) is not None}

    def _pin(self, scratch: pathlib.Path, crates: list, shapes: dict) -> pathlib.Path:
        """The configuration that has cargo take crates.io's crates from a directory of `scratch` that
        holds the shape of each of `crates` and nothing else."""
        pinned = scratch / "pinned"
        pinned.mkdir()
        for package in crates:
            (pinned / f"{package.name}-{package.version}").symlink_to(shapes[package.key], target_is_directory=True)
        config = scratch / "pinned.toml"
        config.write_text(f'[source.crates-io]\nreplace-with = "pinned"\n\n[source.pinned]\n'
                          f"directory = {json.dumps(str(pinned))}\n", encoding="utf-8")
        return config

    def resolve(self, root: pathlib.Path, path: str, start: str, pinned: pathlib.Path | None) -> str:
        self._ready(root)
        lock = root / path
        workspace = pathlib.PurePosixPath(path).parent.as_posix()
        lock.write_bytes(start.encode("utf-8"))
        # A download cache of its own, empty: the fetched crates are the only ones cargo sees, so
        # what this machine downloaded for anything else cannot become part of the merge.
        home = root.parent / "cargo-home"
        home.mkdir(exist_ok=True)
        config = [] if pinned is None else ["--config", str(pinned)]
        lay_out_in_place(root, workspace)
        run = subprocess.run(["cargo", "metadata", "--offline", "--format-version", "1", *config,
                              "--manifest-path", str(lock.parent / "Cargo.toml")],
                             cwd=lock.parent, env={**self._foreign_env(), "CARGO_HOME": str(home)},
                             stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True, check=False)
        if run.returncode != 0:
            places = ((str(root.parent / "pinned"), "<pinned crates>"), (str(root), "<merged tree>"))
            why = cargo_refusal(run.stderr, workspace, places, os.path.expanduser("~"))
            if self.missing:
                why += f" (submodules not here at the merged commit: {', '.join(self.missing)})"
            raise Refused(why)
        text = lock.read_bytes().decode("utf-8")
        try:
            parse_lock(text)
        except Malformed as err:
            raise Refused(f"cargo wrote a lock this merge does not read: {err}") from None
        return text


class GitHost(CrateHost):
    """What merge_path asks of the machine, through git, cargo and the merged tree's generator:

        nested() -> bool                    this run is inside the merge the driver asked for
        landing_derived() -> frozenset[str] the files the checkout's landing derives
        generation() -> (inputs, outputs) | None
                                            what the checkout's landing derive of the generated
                                            files reads and writes (`generation`)
        theirs() -> str | None              the one commit `git merge` merges
        merged_tree(commit, reads) -> (tree, unmerged paths)
                                            git's merge of HEAD and the commit, made in a
                                            scratch work tree of links to the checkout; with
                                            `reads`, a path it leaves out that both sides
                                            changed and a driver merges is our copy
        merge_bases(commit) -> [commit]     the merge bases of HEAD and the commit
        materialize(tree, reads)            a context: the tree written out, its root; with `reads`,
                                            what those globs name of it (`_write_reads`)
        fetch(root, path, sides) -> Path | None
                                            the crates each side's (name, commit) copy of the lock
                                            pins, fetched into the scratch beside root, and the
                                            cargo configuration that sources them from there
        resolve(root, path, start, pinned) -> str
                                            the lock cargo writes in the merged workspace from
                                            the fetched crates alone
        generate(root, path) -> str         the file the merged tree's generator of the path
                                            (generator_of) writes; the generators a merge
                                            needs run once, on its first path, and what they
                                            wrote is kept for its other paths (KEPT)
        rustfmt(root, tree, path, text) -> str
                                            a generated Rust file's bytes as the commit hook
                                            would carry them
        text_merge(base, ours, theirs, label) -> int
                                            git's text merge into ours, its markers
                                            `marker_size` characters long, and its status
    """

    def __init__(self, env: dict | None = None, marker_size: int = MARKER_SIZE) -> None:
        super().__init__(env)
        self.marker_size = marker_size
        self.top = pathlib.Path(self._git("rev-parse", "--show-toplevel", cwd=pathlib.Path.cwd()).strip())

    def _git(self, *args: str, cwd: pathlib.Path | None = None, env: dict | None = None,
             given: str | None = None) -> str:
        run = subprocess.run(["git", *args], cwd=self.top if cwd is None else cwd, input=given,
                             env=self.env if env is None else env, capture_output=True, text=True, check=False)
        if run.returncode != 0:
            said = [line for line in run.stderr.splitlines() if line.strip()]
            raise Refused(f"git {' '.join(args[:2])} failed (status {run.returncode}): "
                          f"{said[-1] if said else 'no word from git'}")
        return run.stdout

    def nested(self) -> bool:
        return self.env.get(NESTED) == "1"

    def note_asked(self, path: str) -> None:
        """In the merge the driver asked for, name `path` to the driver that asked (ASKED)."""
        asked = self.env.get(ASKED)
        if asked:
            with open(asked, "a", encoding="utf-8") as out:
                out.write(path + "\0")

    def landing_derived(self) -> frozenset[str]:
        try:
            return landing_derived((self.top / BX_TOML).read_text(encoding="utf-8"))
        except FileNotFoundError:
            return frozenset()
        except ValueError as err:
            raise Refused(f"{BX_TOML} does not say what the landing derives: {err}") from None

    def generation(self) -> tuple[list[str], frozenset[str]] | None:
        try:
            return generation((self.top / BX_TOML).read_text(encoding="utf-8"))
        except FileNotFoundError:
            return None
        except ValueError as err:
            raise Refused(f"{BX_TOML} does not say what the landing generates: {err}") from None

    def theirs(self) -> str | None:
        # git merges a history's two merge bases into the ancestor it hands the merge, with this driver
        # and the merge's own GITHEAD, its markers longer than the outer merge's. What the merged tree
        # derives is no ancestor: where our copy is that already, git finds ours unchanged and takes theirs.
        if self.marker_size > MARKER_SIZE:
            return None
        heads = sorted(k[len("GITHEAD_"):] for k in self.env if k.startswith("GITHEAD_"))
        heads = [h for h in heads if re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", h)]
        if len(heads) != 1:
            return None
        try:
            self._git("cat-file", "-e", f"{heads[0]}^{{commit}}")
        except Refused:
            return None
        return heads[0]

    def _kept_entry(self, commit: str) -> pathlib.Path:
        """Where this merge's derivations are kept: a directory of the git directory named by what
        the merge is (our HEAD, the commit merged, the drivers and the attributes that name them)."""
        gitdir = pathlib.Path(self._git("rev-parse", "--absolute-git-dir").strip())
        digest = hashlib.sha256()
        drivers = subprocess.run(["git", "config", "--get-regexp", r"^merge\."], cwd=self.top, env=self.env,
                                 capture_output=True, text=True, check=False).stdout
        for part in (self._git("rev-parse", "--verify", "HEAD^{commit}").strip(), commit,
                     self.env.get("GIT_ATTR_SOURCE", ""), drivers):
            digest.update(part.encode("utf-8") + b"\0")
        attributes = self.top / ".gitattributes"
        digest.update(attributes.read_bytes() if attributes.is_file() else b"")
        return gitdir / KEPT / digest.hexdigest()[:32]

    def _drivers(self) -> list[tuple[str, str]]:
        """Each merge driver git's configuration registers, by its name, with its command."""
        listed = subprocess.run(["git", "config", "-z", "--get-regexp", r"^merge\..*\.driver$"], cwd=self.top,
                                env=self.env, capture_output=True, text=True, check=False).stdout
        pairs = [entry.split("\n", 1) for entry in listed.split("\0") if "\n" in entry]
        return [(key[len("merge."):-len(".driver")], command) for key, command in pairs]

    def _keep_objects(self, entry: pathlib.Path) -> None:
        """Every object a git this driver runs writes from here on (the merged tree it asks for)
        written in `entry`, and read there before the objects it read so far: no ref names them,
        and the next merge's entry takes them away with this one."""
        objects = entry / "objects"
        if self.env.get("GIT_OBJECT_DIRECTORY") == str(objects):
            return
        reads = [self._git("rev-parse", "--path-format=absolute", "--git-path", "objects").strip(),
                 *env_alternates(self.env)]
        objects.mkdir(parents=True, exist_ok=True)
        self.env = {**self.env, **object_dirs_env(objects, reads)}

    def _unread(self, commit: str, reads: tuple[str, ...]) -> list[str]:
        """The words that have git run no driver whose paths `reads` leaves out in the merge asked for:
        such a path is our copy there, which nothing that reads only `reads` can see."""
        listed = {p for at in ("HEAD", commit)
                  for p in self._git("ls-tree", "-r", "-z", "--name-only", at).split("\0") if p}
        read = [p for p in sorted(listed) if _covered(list(reads), p)]
        words = self._git("check-attr", "-z", "--stdin", "merge", given="".join(p + "\0" for p in read)).split("\0")
        used = set(words[2::3])
        return [word for name, _ in self._drivers() if name not in used
                for word in ("-c", f"merge.{name}.driver=true")]

    def merged_tree(self, commit: str, reads: tuple[str, ...] | None = None) -> tuple[str, list[str]]:
        entry = self._kept_entry(commit)
        self.__dict__["_entry"] = entry
        self._keep_objects(entry)
        whole, part = entry / "merged.json", entry / "merged-in-part.json"
        held = _read_json(whole) or (_read_json(part) if reads is not None else None)
        if held is not None and (reads is None or held.get("reads") in (None, list(reads))):
            return held["tree"], held["unmerged"]
        gitdir = self._git("rev-parse", "--absolute-git-dir").strip()
        with in_scratch("merge") as made:
            tree = made / "tree"
            links_beside(self.top, tree)
            asked = made / "asked"
            # What this driver answers there (`nested`, `note_asked`), by the shell git runs a driver
            # with: a start of python for each path costs as much as deriving them all.
            named_there = f"printf '%%s\\0' %P >>{shlex.quote(str(asked))}"
            own = [word for name, command in self._drivers() if OWN_COMMAND.search(command)
                   for word in ("-c", f"merge.{name}.driver={named_there}")]
            # Before the driver's own, which names what it is asked for whatever `reads` holds.
            own = [*(self._unread(commit, reads) if reads is not None else []), *own]
            run = subprocess.run(["git", *own, "merge-tree", "--write-tree", "--name-only", "--no-messages", "-z",
                                  "HEAD", commit], cwd=tree,
                                 env={**self.env, "GIT_DIR": gitdir, "GIT_WORK_TREE": str(tree), NESTED: "1",
                                      ASKED: str(asked)},
                                 capture_output=True, text=True, check=False)
            named = sorted({p for p in asked.read_text(encoding="utf-8").split("\0") if p}) if asked.is_file() else []
        if run.returncode not in (0, 1):
            said = [line for line in run.stderr.splitlines() if line.strip()]
            raise Refused(f"git merge-tree HEAD {commit[:10]} failed (status {run.returncode}): "
                          f"{said[-1] if said else 'no word from git'}")
        fields = run.stdout.split("\0")
        unmerged: list[str] = []
        for name in fields[1:]:
            if not name:
                break
            unmerged.append(name)
        if entry.parent.is_dir():
            for other in entry.parent.iterdir():
                if other != entry:
                    shutil.rmtree(other, ignore_errors=True)
        _keep(whole if reads is None else part,
              json.dumps({"tree": fields[0], "unmerged": unmerged, "asked": named, "reads": reads}).encode())
        return fields[0], unmerged

    def merge_bases(self, commit: str) -> list[str]:
        run = subprocess.run(["git", "merge-base", "--all", "HEAD", commit], cwd=self.top, env=self.env,
                             capture_output=True, text=True, check=False)
        # Status 1 with nothing said is histories with no base in common.
        if run.returncode not in (0, 1) or (run.returncode == 1 and run.stderr.strip()):
            said = [line for line in run.stderr.splitlines() if line.strip()]
            raise Refused(f"git merge-base HEAD {commit[:10]} failed (status {run.returncode}): "
                          f"{said[-1] if said else 'no word from git'}")
        return run.stdout.split()

    @contextlib.contextmanager
    def materialize(self, tree: str, reads: tuple[str, ...] | None = None) -> Iterator[pathlib.Path]:
        """The root the tree is written out at, written when a method first reads it (_ready), so
        a path whose derivation is kept writes out nothing."""
        made = scratch_dir("tree")
        roots = self.__dict__.setdefault("_roots", {})
        root = made / "tree"
        roots[root] = [tree, False, reads]
        try:
            yield root
        finally:
            roots.pop(root, None)
            shutil.rmtree(made, ignore_errors=True)

    def _ready(self, root: pathlib.Path) -> None:
        held = self.__dict__.get("_roots", {}).get(root)
        if held is not None and not held[1]:
            self.missing = self._write_tree(held[0], root, held[2])
            held[1] = True

    def _write_tree(self, tree: str, root: pathlib.Path, reads: tuple[str, ...] | None = None) -> list[str]:
        """The tree written out at root, each submodule as _submodule gives it; the submodules it
        could not give. With `reads`, only the files those globs name, and each other Rust source as an
        empty file, by which cargo finds a package's targets."""
        env = {**self.env, "GIT_INDEX_FILE": str(root.parent / f"index-{root.name}")}
        entries = [entry.split("\t", 1) for entry in self._git("ls-tree", "-r", "-z", tree).split("\0") if entry]
        self._git("read-tree", tree, env=env)
        if reads is None:
            self._git("checkout-index", "--all", f"--prefix={root}/", env=env)
        else:
            read = re.compile("|".join(f"(?:{glob_regex(glob).pattern})" for glob in reads))
            files = [path for meta, path in entries if not meta.startswith("160000")]
            taken = {path for path in files if read.fullmatch(path)}
            self._git("checkout-index", "-z", "--stdin", f"--prefix={root}/", env=env,
                      given="".join(f"{path}\0" for path in sorted(taken)))
            _touch(root, [path for path in files if path.endswith(".rs") and path not in taken])
        missing: list[str] = []
        for meta, sub_path in entries:
            mode, _kind, oid = meta.split()
            if mode == "160000" and not self._submodule(root, sub_path, oid):
                missing.append(sub_path)
        return missing

    def _submodule(self, root: pathlib.Path, sub_path: str, oid: str) -> bool:
        """A submodule of a tree written out, as this checkout holds it at the tree's commit: a link
        to this checkout's copy when it is at that commit, the commit written out of the
        submodule's own objects when it is not, and nothing (False, named when cargo fails)
        otherwise."""
        here = self.top / sub_path
        target = root / sub_path
        if target.is_dir() and not any(target.iterdir()):
            target.rmdir()
        if not (here / ".git").exists():
            return False
        env = self._foreign_env()
        try:
            head = self._git("rev-parse", "HEAD", cwd=here, env=env).strip()
            if head == oid:
                target.parent.mkdir(parents=True, exist_ok=True)
                target.symlink_to(here, target_is_directory=True)
                return True
            self._git("cat-file", "-e", f"{oid}^{{commit}}", cwd=here, env=env)
            index = {**env, "GIT_INDEX_FILE": str(root.parent / f"index-{oid}")}
            self._git("read-tree", oid, cwd=here, env=index)
            self._git("checkout-index", "--all", f"--prefix={target}/", cwd=here, env=index)
        except Refused:
            return False
        return True

    def fetch(self, root: pathlib.Path, path: str, sides: list) -> pathlib.Path | None:
        """The crates the sides' copies of the lock pin, in one directory beside root, and the
        configuration that has cargo take the locks' sources from there; None where no copy pins a
        crate of any source. The module's docstring says how each source's are had."""
        blobs: dict[str, tuple[str, str]] = {}
        for side, commit in sides:
            blob = subprocess.run(["git", "rev-parse", "--verify", "-q", f"{commit}:{path}"], cwd=self.top,
                                  env=self.env, capture_output=True, text=True, check=False).stdout.strip()
            # A side with no copy (a lock both sides added) pins nothing; a copy another side holds
            # too pins what that side's does.
            if blob:
                blobs.setdefault(blob, (side, commit))
        pins: dict[Key, Package] = {}
        for blob in blobs:
            try:
                held = parse_lock(self._git("cat-file", "blob", blob))
            except Malformed as err:
                raise Refused(f"the {blobs[blob][0]} copy is no lock this merge reads: {err}") from None
            pins.update((key, package) for key, package in held.packages.items() if package.source is not None)
        if not pins:
            return None
        if any(p.source != CRATES_IO or p.checksum is None for p in pins.values()):
            return self._vendored(root, path, list(blobs.values()))
        crates = list(pins.values())
        kept = self._crates_kept(root.parent)
        shapes = self._shapes(kept, crates)
        lacking = [p for p in crates if p.key not in shapes]
        said = ""
        if lacking:
            # A copy cargo cannot fetch by is no matter where the others' downloads give its crates.
            said = self._download(root, path, list(blobs.values()))
            shapes.update(self._shapes(kept, lacking))
            lacking = [p for p in lacking if p.key not in shapes]
        if lacking:
            workspace = pathlib.PurePosixPath(path).parent.as_posix()
            named = ", ".join(f"{p.name} v{p.version}" for p in lacking)
            raise Refused(f"fetch failed: {named} (cargo fetch of the merge's copies of {workspace}/{LOCK}): "
                          f"{said or 'cargo said nothing, and its download cache holds no such crate'}")
        return self._pin(root.parent, crates, shapes)

    def _side_trees(self, root: pathlib.Path, path: str, sides: list) -> tuple[list, list, list]:
        """The tree of each side's commit written out beside root as far as cargo reads it: the manifests
        of the lock's workspace there, (path, name) of each tree, and the submodules not here."""
        workspace = pathlib.PurePosixPath(path).parent.as_posix()
        manifests: list[pathlib.Path] = []
        places: list[tuple[str, str]] = []
        missing: list[str] = []
        for number, (side, commit) in enumerate(sides):
            tree = root.parent / f"side-{number}"
            missing += [f"{side}: {sub}" for sub in self._write_tree(f"{commit}^{{tree}}", tree, LOCK_READS)]
            lay_out_in_place(tree, workspace)
            manifests.append(tree / workspace / "Cargo.toml")
            places.append((str(tree), f"<{side} tree>"))
        return manifests, places, missing

    def _download(self, root: pathlib.Path, path: str, sides: list) -> str:
        """The crates of each side's copy of the lock downloaded into this machine's cache, and what cargo
        said of those it did not get, on one line."""
        manifests, places, _missing = self._side_trees(root, path, sides)
        said: list[str] = []
        for manifest in manifests:
            run = subprocess.run(["cargo", "fetch", "--manifest-path", str(manifest)], cwd=manifest.parent,
                                 env=self._foreign_env(), capture_output=True, text=True, check=False)
            if run.returncode != 0:
                said.append(_cargo_said(run.stderr, tuple(places), self._home()))
        return " | ".join(said)

    def _vendored(self, root: pathlib.Path, path: str, sides: list) -> pathlib.Path | None:
        """The crates of the sides' copies of the lock, each copy in its own commit's tree, where its
        manifests are the ones it locks: `cargo vendor --locked` takes exactly the packages a lock names,
        each checked against the checksum the lock holds, from this machine's download cache first, with no
        network, and from the registries and git remotes when the cache lacks one."""
        scratch = root.parent
        workspace = pathlib.PurePosixPath(path).parent.as_posix()
        pinned = scratch / "pinned"
        manifests, trees, missing = self._side_trees(root, path, sides)
        places = [(str(pinned), "<pinned crates>"), *trees]
        command = ["vendor", "--locked", "--respect-source-config", "--manifest-path", str(manifests[0])]
        for manifest in manifests[1:]:
            command += ["--sync", str(manifest)]

        def vendor(*network: str) -> subprocess.CompletedProcess:
            return subprocess.run(["cargo", *network, *command, str(pinned)], cwd=manifests[0].parent,
                                  env=self._foreign_env(), capture_output=True, text=True, check=False)

        run = vendor("--offline")
        if run.returncode != 0:
            run = vendor()
        if run.returncode != 0:
            why = fetch_refusal(run.stderr, workspace, tuple(places), os.path.expanduser("~"))
            if missing:
                why += f" (submodules not here at their commits: {', '.join(missing)})"
            raise Refused(why)
        if not run.stdout.strip():
            return None
        config = scratch / "pinned.toml"
        config.write_text(run.stdout, encoding="utf-8")
        return config

    def generate(self, root: pathlib.Path, path: str) -> str:
        made = self._made(root)
        if made is None or path not in made["paths"]:
            # A path the merge's own run did not name to the driver: derived here, for it alone.
            made = self._derive(root, [path], None)
        return _taken(made["paths"][path], self.__dict__.get("_entry"))

    def _made(self, root: pathlib.Path) -> dict | None:
        """What the generators wrote for every path of this merge git hands the driver, derived on
        the merge's first such path and kept for the others; None outside a kept merge."""
        entry = self.__dict__.get("_entry")
        if entry is None:
            return None
        made = _read_json(entry / "made.json")
        if made is not None:
            return made
        merged = _read_json(entry / "merged.json") or {}
        try:
            landing = self.landing_derived()
            made = self.generation()
        except Refused:
            landing, made = frozenset(), None
        kept = landing - (made[1] if made is not None else frozenset())
        paths = [p for p in merged.get("asked", [])
                 if pathlib.PurePosixPath(p).name != LOCK and p not in kept]
        if not paths:
            return None
        made = self._derive(root, paths, entry)
        _keep(entry / "made.json", json.dumps(made).encode("utf-8"))
        return made

    def _derive(self, root: pathlib.Path, paths: list[str], entry: pathlib.Path | None) -> dict:
        """Each generator `paths` need run once in the merged tree, and what it wrote at each path:
        kept in `entry` where there is one, held in the answer where not. A generated Rust file is
        formatted here too, so a kept merge formats each once."""
        self._ready(root)
        # What a run does not write again is no file of the merged declaration.
        for path in paths:
            (root / path).unlink(missing_ok=True)
        refused: dict[str, str] = {}
        done: set[str] = set()
        for generator in generators_to_run(paths):
            if generator.name in done:
                continue
            why = self._run(root, generator)
            if why is None:
                done |= {generator.name, *generator.covers}
            else:
                refused[generator.name] = why
        made: dict = {"paths": {}, "fmt": {}}
        tree = self.__dict__.get("_roots", {}).get(root, [None])[0]
        for path in paths:
            name = generator_of(path).name
            target = root / path
            if name not in done:
                made["paths"][path] = {"refused": refused.get(name, f"no generator ran for {path}")}
            elif not target.is_file():
                made["paths"][path] = {"refused": f"the merged declaration generates no {path}, so neither "
                                                  f"side's copy is the merge"}
            else:
                data = target.read_bytes()
                made["paths"][path] = _held(entry, path, data)
                if path.endswith(".rs") and entry is not None and tree is not None:
                    text = data.decode("utf-8", "surrogateescape")
                    try:
                        laid = _held(entry, "fmt:" + path,
                                     self._format(root, tree, path, text).encode("utf-8", "surrogateescape"))
                    except Refused as err:
                        laid = {"refused": str(err)}
                    made["fmt"][path] = {**laid, "from": hashlib.sha256(data).hexdigest()}
        return made

    def _tool_modules(self, root: pathlib.Path, generator: Generator) -> list[str]:
        """Where this machine keeps the modules of `generator`'s tools, at the version the merged tree
        at `root` pins: in the runs' entry of this checkout's bx.toml or the hooks' (HOOK_TOOLS). The
        merged tree's own generator looks where its own code and bx.toml say, and those of a tree older
        than an entry do not name it. A place that does not read gives nothing: the generator says
        what it lacks."""
        found: list[str] = []
        with contextlib.suppress(OSError, ValueError):
            bx_text = (self.top / BX_TOML).read_text(encoding="utf-8")
            for tool in generator.tools:
                for name in (tool, HOOK_TOOLS.get(tool, tool)):
                    entry = tool_entry(bx_text, name)
                    if entry is not None:
                        venv = tool_prefix(entry, lambda path: (root / path).read_text(encoding="utf-8"))
                        found += [str(site) for site in venv_sites(venv)]
        return found

    def _run(self, root: pathlib.Path, generator: Generator) -> str | None:
        """A generator run in the merged tree: None, or why it did not write."""
        script = root / generator.argv[0]
        if not script.is_file():
            return f"the merged tree has no {generator.argv[0]}"
        env = self._foreign_env()
        given = [*self._tool_modules(root, generator), *filter(None, [env.get("PYTHONPATH")])]
        if given:
            env["PYTHONPATH"] = os.pathsep.join(given)
        run = subprocess.run([sys.executable, str(script), *generator.argv[1:]], cwd=root, env=env,
                             capture_output=True, text=True, check=False)
        if run.returncode == 0:
            return None
        said = [scrub(line, ((str(root), "<merged tree>"),), os.path.expanduser("~"))
                for line in (run.stdout + run.stderr).splitlines() if line.strip()]
        return (f"the merged tree's {' '.join(generator.argv)} failed (status {run.returncode}): "
                f"{said[-1] if said else 'no word from it'}")

    def rustfmt(self, root: pathlib.Path, tree: str, path: str, text: str) -> str:
        entry = self.__dict__.get("_entry")
        made = _read_json(entry / "made.json") if entry is not None else None
        laid = (made or {}).get("fmt", {}).get(path)
        if laid is not None and laid["from"] == hashlib.sha256(text.encode("utf-8", "surrogateescape")).hexdigest():
            return _taken(laid, entry)
        self._ready(root)
        return self._format(root, tree, path, text)

    def _format(self, root: pathlib.Path, tree: str, path: str, text: str) -> str:
        scope = root / FMT_SCOPE
        if not scope.is_file():
            raise Refused(f"the merged tree has no {FMT_SCOPE}, so the edition {path} is formatted with is unknown")
        # The hook's own reading of the tree: the package and workspace of the path, then its
        # edition, or `-` where the hook grades no file of that place.
        script = ('. "$1" && wz_fmt_scope_load "$2:" derived_merge || exit 1; '
                  'place="$(wz_fmt_place "$3")"; [ -n "$place" ] || { printf -; exit 0; }; '
                  'tab="$(printf \'\\t\')"; pkg="${place%%"$tab"*}"; ws="${place#*"$tab"}"; '
                  'wz_fmt_edition "$2:" "$pkg" "$ws"')
        run = subprocess.run(["bash", "-c", script, "derived_merge", str(scope), tree, path], cwd=self.top,
                             env=self.env, capture_output=True, text=True, check=False)
        if run.returncode != 0:
            said = [line for line in run.stderr.splitlines() if line.strip()]
            raise Refused(f"no edition resolves for {path} in the merged tree: {said[-1] if said else 'no word'}")
        edition = run.stdout.strip()
        if edition == "-":
            return text
        try:
            done = subprocess.run(["rustfmt", "--edition", edition], input=text, cwd=root,
                                  env=self._foreign_env(), capture_output=True, text=True, check=False)
        except FileNotFoundError:
            raise Refused(f"rustfmt is not on PATH, so {path} cannot be given as a commit of it carries it") from None
        if done.returncode != 0:
            said = [line for line in done.stderr.splitlines() if line.strip()]
            raise Refused(f"rustfmt refused the merged tree's {path}: {said[-1] if said else 'no word'}")
        return done.stdout

    def text_merge(self, base: pathlib.Path, ours: pathlib.Path, theirs: pathlib.Path, label: str) -> int:
        run = subprocess.run(["git", "merge-file", "-q", f"--marker-size={self.marker_size}",
                              "-L", f"{label} (ours)", "-L", f"{label} (ancestor)",
                              "-L", f"{label} (theirs)", str(ours), str(base), str(theirs)],
                             env=self._foreign_env(), capture_output=True, check=False)
        return run.returncode


def merge_files(base: pathlib.Path, ours: pathlib.Path, theirs: pathlib.Path, path: str, host) -> int:
    """A git merge driver's work: the merge written into `ours` and 0, or git's text merge written
    there and 1 with the reason printed last."""
    try:
        # A generated file may be no UTF-8 (a package fixture's library): its bytes are carried.
        texts = [p.read_bytes().decode("utf-8", "surrogateescape") for p in (base, ours, theirs)]
    except OSError as err:
        out = Outcome(None, refused=f"a copy is not readable: {err}")
    else:
        out = merge_path(path, *texts, host)
    if out.text is not None:
        # Bytes, so no platform turns the file's line ends into its own.
        ours.write_bytes(out.text.encode("utf-8", "surrogateescape"))
        if out.note:
            print(f"derived_merge: {out.note}", file=sys.stderr)
        return 0
    status = host.text_merge(base, ours, theirs, path)
    if out.note:
        print(f"derived_merge: {out.note}", file=sys.stderr)
    if out.refused is not None:
        print(f"derived_merge: FAIL {path}: {out.refused}; git's text merge is left in it", file=sys.stderr)
        return 1
    return 0 if status == 0 else 1


# --- the check ------------------------------------------------------------------------------------


def _tracked(root: pathlib.Path) -> list[str]:
    listed = subprocess.run(["git", "-C", str(root), "ls-files", "-z"], capture_output=True, text=True, check=True)
    return [p for p in listed.stdout.split("\0") if p]


def bx_section(bx_text: str, name: str) -> str:
    """The lines of bx.toml's table `[name]` up to the next header, or an empty text: the floor's
    reader refuses shapes other tables of the file hold."""
    m = re.search(rf"(?ms)^\[{re.escape(name)}\]$.*?(?=^\[|\Z)", bx_text)
    return "" if m is None else m.group(0)


def _strings(table: dict, key: str, name: str) -> list[str]:
    value = table.get(key, [])
    if not isinstance(value, list) or not all(isinstance(v, str) and v for v in value):
        raise ValueError(f"[{name}] {key} is no list of strings")
    return value


def _covered(patterns: list[str], path: str) -> bool:
    """Whether one of `patterns` covers `path`: what it matches and what is under it, as bx reads one."""
    parts = path.split("/")
    above = ["/".join(parts[:n]) for n in range(1, len(parts) + 1)]
    return any(glob_regex(p).fullmatch(a) for p in patterns for a in above)


def landing_actions(bx_text: str) -> list[tuple[list[str], list[str]]]:
    """The (inputs, outputs) of each action `[land] derive` names that runs on every landing (it has
    no `when`) and declares its inputs, of a bx.toml text. ValueError where the tables do not read so."""
    out: list[tuple[list[str], list[str]]] = []
    for action in _strings(read_decl_toml(bx_section(bx_text, "land")).get("land", {}), "derive", "land"):
        name = f"actions.{action}"
        table = read_decl_toml(bx_section(bx_text, name)).get("actions", {}).get(action, {})
        inputs = _strings(table, "inputs", name)
        if inputs and not _strings(table, "when", name):
            out.append((inputs, _strings(table, "outputs", name)))
    return out


def landing_derived(bx_text: str) -> frozenset[str]:
    """The files every landing writes whole from other files, of a bx.toml text: each output that
    is one path of an action `landing_actions` gives, none of whose inputs covers it."""
    return frozenset(path for inputs, outputs in landing_actions(bx_text) for path in outputs
                     if "*" not in path and "?" not in path and not _covered(inputs, path))


def generation(bx_text: str) -> tuple[list[str], frozenset[str]] | None:
    """The inputs and the outputs of the landing's derive of the generated files, of a bx.toml text:
    `[actions.<GENERATE_ACTION>]` where `[land] derive` names it, None where it does not. ValueError
    where the tables do not read so."""
    if GENERATE_ACTION not in _strings(read_decl_toml(bx_section(bx_text, "land")).get("land", {}), "derive", "land"):
        return None
    name = f"actions.{GENERATE_ACTION}"
    table = read_decl_toml(bx_section(bx_text, name)).get("actions", {}).get(GENERATE_ACTION, {})
    return _strings(table, "inputs", name), frozenset(_strings(table, "outputs", name))


def landing_writes(actions: list[tuple[list[str], list[str]]], path: str) -> bool:
    """Whether one of `actions` (`landing_actions`) writes `path`, under a pattern of its outputs or
    by name, and reads it under none of its inputs: a conflict there the landing queue settles by
    running the action on the candidate (bx RFC 0024, 4.5a)."""
    return any(_covered(outputs, path) and not _covered(inputs, path) for inputs, outputs in actions)


def derived_paths(root: pathlib.Path = ROOT, generated: dict[str, str] | None = None) -> set[str]:
    """Every tracked Cargo.lock, every file a generator writes (`generated`, or generated_paths)
    and every file the landing derives, from the root."""
    locks = {p for p in _tracked(root) if pathlib.PurePosixPath(p).name == LOCK}
    if generated is None:
        generated = generated_paths(root)
    return locks | set(generated) | landing_derived((root / BX_TOML).read_text(encoding="utf-8"))


def generated_paths(root: pathlib.Path = ROOT) -> dict[str, str]:
    """Every file a generator of the table writes, from the root, and the generator's name: the
    declaration's generated files (wz_config.py) and the package fixtures (wz_package.py)."""
    sys.path.insert(0, str(root / "scripts" / "lib"))
    import wz_config  # noqa: E402  (siblings: the generators whose files these are)
    import wz_package  # noqa: E402
    decl = wz_config.load_decl()
    out = {path.relative_to(wz_config.ROOT).as_posix(): "wz_config"
           for path, _text in wz_config.generated_files(decl).values()}
    corpus = wz_package.FIXTURES.relative_to(wz_package.ROOT).as_posix()
    for case in wz_package.fixture_corpus(decl):
        for name in case["files"]:
            out[f"{corpus}/{case['path']}/{name}"] = "wz_package"
    out[f"{corpus}/{wz_package.FIXTURE_INDEX}"] = "wz_package"
    return out


def attributed_paths(root: pathlib.Path, paths: set[str]) -> set[str]:
    """The paths, tracked or among `paths`, that .gitattributes gives `merge=wz-derived`, as git
    itself reads them."""
    names = sorted(set(_tracked(root)) | paths)
    run = subprocess.run(["git", "-C", str(root), "check-attr", "-z", "--stdin", "merge"],
                         input="\0".join(names) + "\0", capture_output=True, text=True, check=True)
    fields = run.stdout.split("\0")
    return {fields[i] for i in range(0, len(fields) - 2, 3) if fields[i + 2] == DRIVER}


def declaration_findings(derived: set[str], attributed: set[str], bx: dict) -> list[str]:
    """Where .gitattributes or [land.merge.derived] of bx.toml does not name exactly the derived
    files."""
    out: list[str] = []
    for p in sorted(derived - attributed):
        out.append(f"{p}: a derived file .gitattributes does not give merge={DRIVER}")
    for p in sorted(attributed - derived):
        out.append(f"{p}: .gitattributes gives it merge={DRIVER}, but it is no Cargo.lock, no file "
                   f"a generator writes and no file the landing derives")
    decl = bx.get("land", {}).get("merge", {}).get(BX_MERGE)
    if not isinstance(decl, dict):
        out.append(f"{BX_TOML}: no [land.merge.{BX_MERGE}], so the landing queue merges the derived files as text")
        return out
    if decl.get("driver") != BX_DRIVER:
        out.append(f"{BX_TOML}: [land.merge.{BX_MERGE}] driver is {decl.get('driver')!r}, not {BX_DRIVER!r}")
    paths = decl.get("paths")
    if not isinstance(paths, list) or not all(isinstance(p, str) for p in paths):
        out.append(f"{BX_TOML}: [land.merge.{BX_MERGE}] paths is no list of paths")
        return out
    for p in sorted({p for p in paths if paths.count(p) > 1}):
        out.append(f"{BX_TOML}: [land.merge.{BX_MERGE}] names {p} twice")
    for p in sorted(derived - set(paths)):
        out.append(f"{p}: a derived file [land.merge.{BX_MERGE}] of {BX_TOML} does not name")
    for p in sorted(set(paths) - derived):
        out.append(f"{p}: [land.merge.{BX_MERGE}] of {BX_TOML} names it, but it is no Cargo.lock, no "
                   f"file a generator writes and no file the landing derives")
    return out


def merge_table(bx_text: str) -> dict:
    """bx.toml read as far as `[land.merge.<BX_MERGE>]`."""
    return read_decl_toml(bx_section(bx_text, f"land.merge.{BX_MERGE}"))


def generator_findings(generated: dict[str, str]) -> list[str]:
    """Where the table's globs (generator_of) name another generator for a file than the one that
    writes it, so a merge of the file would run a program that does not write it."""
    return [f"{p}: {name} writes it, but GENERATORS gives it to {generator_of(p).name}"
            for p, name in sorted(generated.items()) if generator_of(p).name != name]


def tool_names(bx_text: str) -> list[str]:
    """Every tool a bx.toml text declares for the platform the integrator runs on."""
    return re.findall(rf"(?m)^\[(?:platform\.{re.escape(BX_PLATFORM)}\.)?tools\.([^\].]+)\]$", bx_text)


def tool_findings(bx_text: str, hooks: frozenset[str]) -> list[str]:
    """Where the integrator's account may lack a tool the driver's generators fail without (the
    module's docstring, "The tools of a generator"). `hooks` are the hooks the tree has. ValueError
    where a tool's table does not read."""
    needed = {name: frozenset(_strings(tool_entry(bx_text, name) or {}, "needed_by", f"tools.{name}"))
              for name in tool_names(bx_text)}
    out: list[str] = []
    for generator in GENERATORS:
        script = pathlib.PurePosixPath(generator.argv[0]).name
        for name in sorted(set(generator.tools) - set(needed)):
            out.append(f"{BX_TOML}: {script} fails without {name}, and no [tools.{name}] declares it")
        for name in sorted(set(generator.tools) & set(needed)):
            if script not in needed[name]:
                out.append(f"{BX_TOML}: {script} fails without {name}, and needed_by of [tools.{name}] does not "
                           f"name {script}")
        for name in sorted(n for n, by in needed.items() if script in by and n not in generator.tools):
            out.append(f"{BX_TOML}: needed_by of [tools.{name}] names {script}, and GENERATORS gives "
                       f"{generator.name} no such tool")
    for run in sorted({t for g in GENERATORS for t in g.tools} & set(needed)):
        name = HOOK_TOOLS.get(run, run)
        if name not in needed:
            out.append(f"{BX_TOML}: no [tools.{name}] gives the hooks what [tools.{run}] gives a run, so the landing "
                       f"queue's integrator merges the generated files without it")
            continue
        ran, hooked = tool_entry(bx_text, run) or {}, tool_entry(bx_text, name) or {}
        for key in ("version_file", "version_pattern"):
            if ran.get(key) != hooked.get(key):
                out.append(f"{BX_TOML}: {key} of [tools.{name}] is not that of [tools.{run}], so a merge may derive by "
                           f"another version than a run")
        for what, names in (("git merge runs the merge drivers with", MERGE_HOOKS),
                            ("gate 0m makes a merge again in", (PUSH_HOOK,))):
            here = [f"{HOOKS_DIR}/{h}" for h in names if h in hooks]
            if not needed[name] & set(here):
                out.append(f"{BX_TOML}: needed_by of [tools.{name}] names no hook {what} "
                           f"({', '.join(here) or f'{HOOKS_DIR} has none'}), so the landing queue's integrator is "
                           f"not given it there, and a merge of the generated files fails")
    return out


def hook_scripts(root: pathlib.Path) -> list[str]:
    """The python scripts of scripts/lib the tree's hooks call, by their module names."""
    return sorted({m for hook in hooks_here(root)
                   for line in (root / HOOKS_DIR / hook).read_text(encoding="utf-8").splitlines()
                   if not line.lstrip().startswith("#") for m in re.findall(r"\bscripts/lib/(\w+)\.py\b", line)})


@functools.lru_cache(maxsize=None)
def _imported(text: str) -> tuple[str, ...]:
    """The modules the python source `text` imports, by the first part of their names."""
    out: list[str] = []
    for node in ast.walk(ast.parse(text)):
        if isinstance(node, ast.Import):
            out += [a.name.partition(".")[0] for a in node.names]
        elif isinstance(node, ast.ImportFrom) and node.module and not node.level:
            out.append(node.module.partition(".")[0])
    return tuple(out)


def import_closure(root: pathlib.Path, names: list[str]) -> tuple[set[str], set[str]]:
    """The scripts of scripts/lib the scripts `names` import, at any depth, they among them, and the
    names they import that are no script there. An import inside a function counts: a run may take
    that path."""
    lib, seen, inside, outside = root / "scripts" / "lib", set(), set(), set()
    todo = list(names)
    while todo:
        name = todo.pop()
        if name in seen:
            continue
        seen.add(name)
        source = lib / f"{name}.py"
        if not source.is_file():
            outside.add(name)
            continue
        inside.add(name)
        todo += _imported(source.read_text(encoding="utf-8"))
    return inside, outside


def hook_modules(root: pathlib.Path) -> list[str]:
    """The modules the tree's hooks need beyond python's own: what the scripts they call import, at
    any depth, that neither python nor a script of the tree gives."""
    ours = {p.stem for p in (root / "scripts").rglob("*.py")}
    _inside, outside = import_closure(root, hook_scripts(root))
    return sorted(n for n in outside if n not in sys.stdlib_module_names and n not in ours)


def _input_files(root: pathlib.Path, pattern: str) -> Iterator[str]:
    """Each file under `root` a pattern of an action's inputs covers, by its path there: walked from
    the part of the pattern before its first wildcard, into no directory the pattern's next part does not
    match, git's own directories left out."""
    parts = pattern.split("/")
    static: list[str] = []
    for part in parts:
        if any(c in part for c in "*?["):
            break
        static.append(part)
    base = root.joinpath(*static)
    if base.is_file():
        if _covered([pattern], "/".join(static)):
            yield "/".join(static)
        return
    for here, dirs, names in os.walk(base):
        # The part a directory below here stands for: none once the pattern ended, whose match covers what
        # is under it, or from its first `**` on, which any directory may be.
        ahead = parts[:parts.index("**")] if "**" in parts else parts
        depth = len(static) + len(pathlib.Path(here).relative_to(base).parts)
        fits = glob_regex(ahead[depth]) if depth < len(ahead) else None
        dirs[:] = [d for d in dirs if d != ".git" and d != "__pycache__" and (fits is None or fits.fullmatch(d))]
        for name in names:
            rel = pathlib.Path(here, name).relative_to(root).as_posix()
            if name != ".git" and _covered([pattern], rel):
                yield rel


def inputs_alone_findings(bx_text: str, root: pathlib.Path) -> list[str]:
    """Where the landing's derive of the generated files does not run as bx runs a kept action: in a
    copy of `root` that holds its declared inputs alone, its command ends in an error, or writes a
    generated file other than the one `root` holds. A directory that holds only outputs is not in
    such a copy, so a generator that writes into it without making it fails there and nowhere else."""
    made = generation(bx_text)
    if made is None:
        return []
    inputs, outputs = made
    with in_scratch("alone") as copy:
        for pattern in inputs:
            for rel in _input_files(root, pattern):
                (copy / rel).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(root / rel, copy / rel)
        done = subprocess.run([sys.executable, *shlex.split(GENERATE_RUN)[1:]], cwd=copy, capture_output=True,
                              text=True, check=False)
        if done.returncode != 0:
            said = (done.stdout + done.stderr).strip().splitlines()[-3:]
            return [f"[actions.{GENERATE_ACTION}] ends in {done.returncode} in a copy that holds its inputs alone: "
                    + " / ".join(said)]
        return [f"{path}: [actions.{GENERATE_ACTION}] writes it otherwise in a copy that holds its inputs alone"
                for path in sorted(outputs)
                if not (copy / path).is_file() or (copy / path).read_bytes() != (root / path).read_bytes()]


def generation_findings(bx_text: str, root: pathlib.Path, generated: dict[str, str]) -> list[str]:
    """Where `[actions.<GENERATE_ACTION>]` of a bx.toml text is not the landing's derive of exactly
    the files of `generated` (generated_paths): [land] derive does not name it, its command is not
    the generator's, it is kept by no key, it waits on a `when`, an output is no generated file or a
    generated file no output, an input covers an output (the landing would then not write it whole,
    and a merge would not leave it to the landing), or the generator imports a script of
    scripts/lib its inputs do not name (bx refuses a cached run that reads outside them). ValueError
    where the tables do not read so."""
    made = generation(bx_text)
    name = f"[actions.{GENERATE_ACTION}]"
    if made is None:
        return [f"{BX_TOML}: [land] derive does not name {GENERATE_ACTION}, so no landing writes the generated "
                f"files again and a merge that cannot derive one leaves it as a conflict"]
    inputs, outputs = made
    table = read_decl_toml(bx_section(bx_text, f"actions.{GENERATE_ACTION}")).get("actions", {}).get(GENERATE_ACTION, {})
    out: list[str] = []
    if table.get("run") != GENERATE_RUN:
        out.append(f"{BX_TOML}: {name} run is {table.get('run')!r}, not {GENERATE_RUN!r}")
    if table.get("cache") is not True:
        out.append(f"{BX_TOML}: {name} is not cached, so no key serves it to the actions whose inputs meet its "
                   f"outputs")
    if table.get("when"):
        out.append(f"{BX_TOML}: {name} has a `when`, so a candidate that changes only what the generator reads is "
                   f"landed with the generated files it carries")
    for p in sorted(set(generated) - outputs):
        out.append(f"{p}: a generated file {name} of {BX_TOML} does not name among its outputs")
    for p in sorted(outputs - set(generated)):
        out.append(f"{p}: {name} of {BX_TOML} names it among its outputs, but the generator writes no such file")
    for p in sorted(p for p in outputs if _covered(inputs, p)):
        out.append(f"{p}: an input of {name} of {BX_TOML} covers this output, so the landing does not derive it "
                   f"whole")
    scripts, _outside = import_closure(root, sorted({pathlib.PurePosixPath(g.argv[0]).stem for g in GENERATORS}))
    for script in sorted(scripts):
        path = f"scripts/lib/{script}.py"
        if not _covered(inputs, path):
            out.append(f"{path}: the generator imports it, and no input of {name} of {BX_TOML} names it, so the "
                       f"landing's run of the generator is refused for reading it")
    return out


def python_lacks(python: pathlib.Path, modules: list[str]) -> list[str]:
    """Those of `modules` the interpreter `python` does not find."""
    asks = "import importlib.util as u, sys; print(*[m for m in sys.argv[1:] if u.find_spec(m) is None])"
    run = subprocess.run([str(python), "-I", "-c", asks, *modules], capture_output=True, text=True, check=False)
    return run.stdout.split() if run.returncode == 0 else list(modules)


def hook_path_findings(bx_text: str, root: pathlib.Path) -> list[str]:
    """Where a tool bx puts first on a hook's PATH (the directory of its `path`) brings a python the
    hook's scripts would run by: by the name of its `path`, and by what stands beside it on a machine
    that holds the tool."""
    out: list[str] = []
    for name in tool_names(bx_text):
        entry = tool_entry(bx_text, name) or {}
        if not any(by.startswith(f"{HOOKS_DIR}/") for by in _strings(entry, "needed_by", f"tools.{name}")):
            continue
        path = entry.get("path")
        if not isinstance(path, str):
            raise ValueError(f"[tools.{name}] has no path")
        place = tool_prefix({**entry, "prefix_link": path}, lambda p: (root / p).read_text(encoding="utf-8")).parent
        beside = sorted(p for p in place.iterdir() if PYTHON.fullmatch(p.name) and os.access(p, os.X_OK)) \
            if place.is_dir() else []
        if not beside and not PYTHON.fullmatch(pathlib.PurePosixPath(path).name):
            continue
        modules = hook_modules(root)
        lacks = python_lacks(beside[0], modules) if beside else modules
        out.append(f"{BX_TOML}: [tools.{name}] is named for a hook and its path {path} puts a python first on the "
                   f"hook's PATH, so every script the hooks call runs by it"
                   + (f", and it {'has' if beside else 'is declared with'} no {', '.join(lacks)}, which they import"
                      if lacks else ""))
    return out


def hooks_here(root: pathlib.Path) -> frozenset[str]:
    """The hooks of the tree at `root` git would run: the executable files of its hooks directory."""
    place = root / HOOKS_DIR
    return frozenset(p.name for p in place.iterdir() if p.is_file() and os.access(p, os.X_OK)) \
        if place.is_dir() else frozenset()


def check(root: pathlib.Path = ROOT) -> list[str]:
    try:
        generated = generated_paths(root)
        derived = derived_paths(root, generated)
    except ValueError as err:
        return [f"what this tree derives does not read: {err}"]
    try:
        bx_text = (root / BX_TOML).read_text(encoding="utf-8")
        bx = merge_table(bx_text)
    except ValueError as err:
        return [f"{BX_TOML}: [land.merge.{BX_MERGE}] does not read: {err}"]
    try:
        tools = tool_findings(bx_text, hooks_here(root)) + hook_path_findings(bx_text, root)
    except ValueError as err:
        tools = [f"{BX_TOML}: the tools of the generators and the hooks do not read: {err}"]
    try:
        landing = generation_findings(bx_text, root, generated)
    except ValueError as err:
        landing = [f"{BX_TOML}: [actions.{GENERATE_ACTION}] does not read: {err}"]
    return (generator_findings(generated) + declaration_findings(derived, attributed_paths(root, derived), bx)
            + tools + landing)


# --- the replay -----------------------------------------------------------------------------------


@dataclass
class Replayed:
    counts: dict
    mismatches: list


def replay_locks(data: dict) -> dict:
    """The copies of the replay, by name, each a Lock of the pool's packages."""
    sources = data["sources"]
    keys = [(name, version, None if source is None else sources[source]) for name, version, source in data["keys"]]
    pool = [Package(*keys[key], checksum, tuple(sorted((keys[d] for d in deps), key=_key_order)))
            for key, checksum, deps in data["packages"]]
    locks: dict[str, Lock] = {}
    for name, copy in data["copies"].items():
        # A copy is the copy it names less the packages it drops, with the ones it adds.
        packages = dict(locks[copy["from"]].packages) if copy["from"] is not None else {}
        for i in copy["drop"]:
            del packages[pool[i].key]
        for i in copy["add"]:
            packages[pool[i].key] = pool[i]
        locks[name] = Lock(copy["version"], packages)
    return locks


def replay(data: dict) -> Replayed:
    """Each case merged by stage 1 and judged against the person's lock."""
    locks = replay_locks(data)
    counts = dict.fromkeys(VERDICTS, 0)
    mismatches: list[str] = []
    for case in data["cases"]:
        try:
            merged = merge_locks(locks[case["ancestor"]], locks[case["ours"]], locks[case["theirs"]])
        except Refused as err:
            verdict, detail = "refused", str(err)
        else:
            human = locks[case["human"]]
            verdict = "same" if merged == human else "differs"
            detail = (f"only merged: {sorted(set(merged.packages.items()) - set(human.packages.items()))[:3]}; "
                      f"only the person's: {sorted(set(human.packages.items()) - set(merged.packages.items()))[:3]}")
        if case["verdict"] != verdict:
            mismatches.append(f"{case['merge']} {case['path']}: {verdict}, recorded {case['verdict']}: {detail}")
        counts[verdict] += 1
    return Replayed(counts, mismatches)


# --- selftest -------------------------------------------------------------------------------------


class _Host:
    """A host of fixtures for merge_path: what it was asked, and the answers it was given."""

    def __init__(self, *, nested: bool = False, theirs: str | None = "c0ffee", unmerged: tuple = (),
                 bases: tuple = ("ba5e",), fetched: pathlib.Path | Exception | None = pathlib.Path("pinned.toml"),
                 resolved: str | Exception = "", generated: str | Exception = "",
                 formatted: str | Exception | None = None,
                 landing: frozenset[str] | Exception = frozenset(),
                 generation: tuple[list[str], frozenset[str]] | None = None) -> None:
        self._landing, self._generation = landing, generation
        self._nested, self._theirs, self._unmerged = nested, theirs, list(unmerged)
        self._bases, self._fetched = list(bases), fetched
        self._resolved, self._generated, self._formatted = resolved, generated, formatted
        self.asked: list[tuple] = []

    def nested(self) -> bool:
        return self._nested

    def landing_derived(self) -> frozenset[str]:
        if isinstance(self._landing, Exception):
            raise self._landing
        return self._landing

    def generation(self) -> tuple[list[str], frozenset[str]] | None:
        return self._generation

    def theirs(self) -> str | None:
        return self._theirs

    def merged_tree(self, commit: str, reads: tuple[str, ...] | None = None) -> tuple[str, list[str]]:
        self.asked.append(("merged_tree", commit, reads))
        return "tree-of-" + commit, self._unmerged

    def merge_bases(self, commit: str) -> list[str]:
        self.asked.append(("merge_bases", commit))
        return self._bases

    @contextlib.contextmanager
    def materialize(self, tree: str, reads: tuple[str, ...] | None = None) -> Iterator[pathlib.Path]:
        self.asked.append(("materialize", tree, reads))
        yield pathlib.Path("merged")

    def fetch(self, root: pathlib.Path, path: str, sides: list) -> pathlib.Path | None:
        self.asked.append(("fetch", path, sides))
        if isinstance(self._fetched, Exception):
            raise self._fetched
        return self._fetched

    def resolve(self, root: pathlib.Path, path: str, start: str, pinned: pathlib.Path | None) -> str:
        self.asked.append(("resolve", path, start, pinned))
        if isinstance(self._resolved, Exception):
            raise self._resolved
        return self._resolved

    def generate(self, root: pathlib.Path, path: str) -> str:
        self.asked.append(("generate", path))
        if isinstance(self._generated, Exception):
            raise self._generated
        return self._generated

    def rustfmt(self, root: pathlib.Path, tree: str, path: str, text: str) -> str:
        self.asked.append(("rustfmt", path, text))
        if isinstance(self._formatted, Exception):
            raise self._formatted
        return text if self._formatted is None else self._formatted


def _rustfmt_case(expect) -> bool:
    """The driver's Rust file held to what a commit of the regenerated file carries, with the real
    rustfmt and the real scope of the hook, on a workspace of one package whose edition is the
    workspace's. False where rustfmt is not on PATH, so the case did not run."""
    if shutil.which("rustfmt") is None:
        return False
    with in_scratch("fmt") as top:
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update({"GIT_DIR": str(top / ".git"), "GIT_WORK_TREE": str(top)})
        files = {
            "Cargo.toml": '[workspace]\nmembers = ["a"]\n\n[workspace.package]\nedition = "2021"\n',
            "a/Cargo.toml": '[package]\nname = "a"\nversion = "0.1.0"\nedition.workspace = true\n',
            "a/src/lib.rs": "",
            FMT_SCOPE: (ROOT / FMT_SCOPE).read_text(encoding="utf-8"),
        }
        for name, text in files.items():
            (top / name).parent.mkdir(parents=True, exist_ok=True)
            (top / name).write_text(text, encoding="utf-8")
        for args in (["init", "-q"], ["add", "-A"]):
            subprocess.run(["git", *args], cwd=top, env=env, check=True, capture_output=True)
        tree = subprocess.run(["git", "write-tree"], cwd=top, env=env, check=True, capture_output=True,
                              text=True).stdout.strip()
        host = GitHost.__new__(GitHost)
        host.env, host.top, host.marker_size, host.missing = env, top, MARKER_SIZE, []
        field = "querier_matching_includes: Bound::inside(QuerierMatchingIncludes::of_original(original)),"
        wide = f"impl P {{\n    fn f() -> P {{\n        P {{\n            {field}\n        }}\n    }}\n}}\n"
        laid = host.rustfmt(top, tree, "a/src/lib.rs", wide)
        graded = subprocess.run(["rustfmt", "--check", "--edition", "2021"], input=laid, cwd=top,
                                capture_output=True, text=True, check=False)
        # Red if the driver gives a generated Rust file bytes the commit hook would format.
        expect("a generated Rust line wider than rustfmt keeps is merged as a commit carries it",
               laid != wide and graded.returncode == 0 and not graded.stdout, (laid, graded.stdout))
        # Red if the driver changes what a regeneration already gives in rustfmt's layout: the
        # driver's file is the regeneration's then.
        expect("a generated Rust file in rustfmt's layout is merged as its regeneration writes it",
               host.rustfmt(top, tree, "a/src/lib.rs", laid) == laid)
        # Red if a file of no package is formatted, which the hook does not grade.
        expect("a Rust file of no package is merged as generated",
               host.rustfmt(top, tree, "loose.rs", wide) == wide)
    return True


def _crate(name: str, version: str, source: str = "") -> bytes:
    """A .crate as a registry serves it: the package gzipped in a tar under `<name>-<version>/`."""
    held = io.BytesIO()
    with tarfile.open(fileobj=held, mode="w:gz") as tar:
        for member, text in (("Cargo.toml", f'[package]\nname = "{name}"\nversion = "{version}"\nedition = "2021"\n'),
                             ("src/lib.rs", source)):
            data = text.encode("utf-8")
            info = tarfile.TarInfo(f"{name}-{version}/{member}")
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
    return held.getvalue()


def _cargo_case(expect) -> bool:
    """The driver's lock against the real cargo and git, with no network: a registry on disk (a git
    index and its crates under file://) stands in for crates.io, a git repository on disk for a git
    dependency, and each machine's download cache is a CARGO_HOME of the case's own. The sides'
    locks are the ones cargo writes for their manifests, in a cache of their author's. False where
    cargo is not on PATH, so the cases did not run."""
    if shutil.which("cargo") is None:
        return False
    with in_scratch("cargo") as top:
        env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "CARGO"))}
        env.update({"GIT_AUTHOR_NAME": "wz", "GIT_AUTHOR_EMAIL": "wz@example.invalid",
                    "GIT_COMMITTER_NAME": "wz", "GIT_COMMITTER_EMAIL": "wz@example.invalid",
                    "XDG_CACHE_HOME": str(top / "kept")})

        def run(cwd: pathlib.Path, *args: str, home: pathlib.Path | None = None) -> str:
            done = subprocess.run(list(args), cwd=cwd, capture_output=True, text=True, check=False,
                                  env=env if home is None else {**env, "CARGO_HOME": str(home)})
            if done.returncode != 0:
                raise AssertionError(f"derived_merge selftest: the fixture's {' '.join(args[:2])} failed: "
                                     f"{done.stderr.strip()[-600:]}")
            return done.stdout

        def files(at: pathlib.Path, texts: dict) -> None:
            for name, text in texts.items():
                (at / name).parent.mkdir(parents=True, exist_ok=True)
                (at / name).write_text(text, encoding="utf-8")

        def manifest(name: str, version: str = "0.1.0", deps: str = "") -> str:
            return f'[package]\nname = "{name}"\nversion = "{version}"\nedition = "2021"\n\n[dependencies]\n{deps}'

        registry = top / "registry"
        index, dl = registry / "index", registry / "dl"
        dl.mkdir(parents=True)
        for name in ("wzfx-a", "wzfx-b", "wzfx-p"):
            data = _crate(name, "1.0.0")
            (dl / f"{name}-1.0.0.crate").write_bytes(data)
            entry = {"name": name, "vers": "1.0.0", "deps": [], "cksum": hashlib.sha256(data).hexdigest(),
                     "features": {}, "yanked": False}
            files(index, {f"{name[:2]}/{name[2:4]}/{name}": json.dumps(entry) + "\n"})
        files(index, {"config.json": json.dumps({"dl": dl.as_uri() + "/{crate}-{version}.crate"}) + "\n"})
        gitdep = top / "gitdep"
        files(gitdep, {"Cargo.toml": manifest("wzfx-g"), "src/lib.rs": ""})
        for at in (index, gitdep):
            run(at, "git", "init", "-q")
            run(at, "git", "add", "-A")
            run(at, "git", "commit", "-q", "-m", "fixture")

        def home(name: str) -> pathlib.Path:
            at = top / name
            files(at, {"config.toml": f'[source.crates-io]\nreplace-with = "fixture"\n\n'
                                      f'[source.fixture]\nregistry = "{index.as_uri()}"\n'})
            return at

        author = home("author")
        repo = top / "repo"
        repo.mkdir()
        run(repo, "git", "init", "-q")
        run(repo, "git", "config", "merge.wz-derived.driver",
            f"{shlex.quote(sys.executable)} {shlex.quote(str(pathlib.Path(__file__).resolve()))} --merge %O %A %B %P")

        def commit(texts: dict, lock: bool = True, at: pathlib.Path = repo) -> str:
            files(at, texts)
            if lock:
                run(at / "ws", "cargo", "generate-lockfile", home=author)
            run(at, "git", "add", "-A")
            run(at, "git", "commit", "-q", "-m", "fixture")
            return run(at, "git", "rev-parse", "HEAD").strip()

        # The workspace patches a crate of the registry with a copy in the tree, as crates/ does.
        ws = '[workspace]\nmembers = [{}]\nresolver = "2"\n\n[patch.crates-io]\nwzfx-p = {{ path = "../patched" }}\n'
        base = commit({".gitattributes": "ws/Cargo.lock merge=wz-derived\n",
                       "ws/Cargo.toml": ws.format('"app"'),
                       "ws/app/Cargo.toml": manifest("app", deps='wzfx-p = "1"\n'), "ws/app/src/lib.rs": "",
                       "patched/Cargo.toml": manifest("wzfx-p", "1.0.0"), "patched/src/lib.rs": "",
                       "extra/Cargo.toml": manifest("extra"), "extra/src/lib.rs": ""})
        theirs = commit({"ws/Cargo.toml": ws.format('"app", "tool"'),
                         "ws/tool/Cargo.toml": manifest("tool", deps='wzfx-b = "1"\n'), "ws/tool/src/lib.rs": ""})
        run(repo, "git", "checkout", "-q", base)
        unpinned = commit({"ws/Cargo.toml": ws.format('"app", "tool"'),
                           "ws/tool/Cargo.toml": manifest("tool", deps='extra = { path = "../../extra" }\n'),
                           "ws/tool/src/lib.rs": ""})
        run(repo, "git", "checkout", "-q", base)
        stale = commit({"ws/Cargo.toml": ws.format('"app", "tool"'),
                        "ws/tool/Cargo.toml": manifest("tool", deps='wzfx-b = "1"\n'), "ws/tool/src/lib.rs": ""},
                       lock=False)
        run(repo, "git", "checkout", "-q", base)
        # Ours pins a registry crate and a git one the other side never had; its edit of extra/,
        # which its workspace does not reach, asks for a crate its lock therefore does not pin.
        commit({"ws/app/Cargo.toml": manifest("app", deps=f'wzfx-p = "1"\nwzfx-a = "1"\n'
                                                           f'wzfx-g = {{ git = "{gitdep.as_uri()}" }}\n'),
                "extra/Cargo.toml": manifest("extra", deps='wzfx-b = "1"\n')})

        def merge(other: str, cache: pathlib.Path, at: pathlib.Path = repo) -> tuple[Outcome, str]:
            host = GitHost.__new__(GitHost)
            host.env = {**env, "CARGO_HOME": str(cache), "XDG_CACHE_HOME": str(cache / "kept"),
                        f"GITHEAD_{other}": "theirs"}
            host.top, host.marker_size, host.missing = at, MARKER_SIZE, []
            shared = run(at, "git", "merge-base", "HEAD", other).strip()
            texts = [run(at, "git", "show", f"{rev}:ws/Cargo.lock") for rev in (shared, "HEAD", other)]
            return merge_path("ws/Cargo.lock", *texts, host), merge_lock_texts(*texts)

        cold = home("machine")
        out, stage1 = merge(theirs, cold)
        # Red if the crates the sides' locks pin are not fetched before the offline resolution:
        # this machine has downloaded none of them, as a machine that never built ours' tree.
        expect("a lock whose pinned crates the machine has not downloaded resolves once they are fetched",
               out == Outcome(stage1) and 'name = "wzfx-g"' in stage1 and 'name = "wzfx-b"' in stage1, out)
        aside = top / "aside"
        aside.mkdir()
        for at in (registry, gitdep):
            at.rename(aside / at.name)
        out, _ = merge(theirs, cold)
        # Red if a fetch the cache already holds reaches for the registry.
        expect("crates the cache holds are fetched with the registry and the git remote gone",
               out == Outcome(stage1), out)
        for at in (registry, gitdep):
            (aside / at.name).rename(at)
        out, _ = merge(unpinned, cold)
        # Red if the resolution takes a crate from the machine's cache that no lock of the merge
        # pins: the cache holds wzfx-b, fetched for their side above.
        expect("a crate no lock of the merge pins is refused though the machine holds it",
               (out.refused or "").startswith("offline resolution needs wzfx-b"), out)
        (dl / "wzfx-a-1.0.0.crate").rename(aside / "wzfx-a-1.0.0.crate")
        out, _ = merge(theirs, home("machine-2"))
        # Red if a fetch the registry fails is taken for a resolution that needs the crate.
        expect("a pinned crate the registry does not serve is a fetch that failed, named",
               (out.refused or "").startswith("fetch failed: wzfx-a v1.0.0"), out)
        (aside / "wzfx-a-1.0.0.crate").rename(dl / "wzfx-a-1.0.0.crate")
        out, _ = merge(stale, home("machine-3"))
        # Red if a side whose lock its own manifests move is fetched by what cargo would choose now.
        expect("a side's lock its own manifests do not hold is refused, named",
               (out.refused or "").startswith("fetch failed: the theirs copy of ws/Cargo.lock"), out)

        # Locks of crates.io's crates alone, which are kept by their checksums and vendored by no one.
        plain = top / "plain"
        plain.mkdir()
        run(plain, "git", "init", "-q")
        run(plain, "git", "config", "merge.wz-derived.driver",
            f"{shlex.quote(sys.executable)} {shlex.quote(str(pathlib.Path(__file__).resolve()))} --merge %O %A %B %P")
        two = '[workspace]\nmembers = ["app", "tool"]\nresolver = "2"\n'
        shared = commit({".gitattributes": "ws/Cargo.lock merge=wz-derived\n", "ws/Cargo.toml": two,
                         **{f"{at}/Cargo.toml": manifest(at.rsplit("/", 1)[-1]) for at in ("ws/app", "ws/tool", "extra")},
                         **{f"{at}/src/lib.rs": "" for at in ("ws/app", "ws/tool", "extra")}}, at=plain)

        def their(deps: str, lock: bool = True) -> str:
            run(plain, "git", "checkout", "-q", shared)
            return commit({"ws/tool/Cargo.toml": manifest("tool", deps=deps)}, lock, plain)

        adds, reaches = their('wzfx-b = "1"\n'), their('extra = { path = "../../extra" }\n')
        behind, wants = their('wzfx-a = "1"\n', False), their('wzfx-b = "1"\n', False)
        run(plain, "git", "checkout", "-q", shared)
        commit({"ws/app/Cargo.toml": manifest("app", deps='wzfx-a = "1"\n'),
                "extra/Cargo.toml": manifest("extra", deps='wzfx-b = "1"\n')}, at=plain)
        warm = home("plain-1")
        out, stage1 = merge(adds, warm, plain)
        # Red if a crate this machine has not downloaded is not, or cargo finds no target in its shape.
        expect("a lock of crates.io's crates resolves on a machine that has downloaded none",
               out == Outcome(stage1) and 'name = "wzfx-a"' in stage1 and 'name = "wzfx-b"' in stage1, out)
        shutil.rmtree(warm / "registry")
        registry.rename(aside / registry.name)
        out, _ = merge(adds, warm, plain)
        # Red if a crate's shape is made again for each merge, or a kept one is not looked for first.
        expect("and again by what was kept, with the downloads and the registry gone", out == Outcome(stage1), out)
        (aside / registry.name).rename(registry)
        out, _ = merge(reaches, warm, plain)
        # Red if the resolution is given a crate the machine keeps that no lock of the merge pins.
        expect("a crate no lock of the merge pins is refused though its shape is kept",
               (out.refused or "").startswith("offline resolution needs wzfx-b"), out)
        # Red if what a side's stale lock gives depends on what the machine holds.
        for name, other, holds in (("asks for a pinned crate merges", behind, lambda o: (o.text or "").count(' "wzfx-a",\n') == 2),
                                   ("asks for one no copy pins is refused", wants, lambda o: (o.refused or "").startswith(
                                       "offline resolution needs wzfx-b"))):
            got = [merge(other, cache, plain)[0] for cache in (warm, home(f"plain-{other[:7]}"))]
            expect(f"a side whose lock its manifests move and that {name}, on any machine",
                   holds(got[0]) and got[0] == got[1], got)
        (dl / "wzfx-a-1.0.0.crate").rename(aside / "wzfx-a-1.0.0.crate")
        out, _ = merge(adds, home("plain-3"), plain)
        expect("a crate of crates.io the registry does not serve is a fetch that failed, named",
               (out.refused or "").startswith("fetch failed: wzfx-a v1.0.0 (cargo fetch"), out)
        (aside / "wzfx-a-1.0.0.crate").rename(dl / "wzfx-a-1.0.0.crate")
        bare = home("plain-4")
        (bare / "kept").write_text("", encoding="utf-8")
        out, _ = merge(adds, bare, plain)
        # Red if a user's cache that takes nothing ends the merge.
        expect("a lock resolves where nothing can be kept", out == Outcome(stage1), out)
        # A download cache whose file is not the crate the lock pins.
        host = GitHost.__new__(GitHost)
        host.env, kept = {**env, "CARGO_HOME": str(top / "forged")}, top / "forged-kept"
        kept.mkdir()
        cached = top / "forged/registry/cache/any/wzfx-a-1.0.0.crate"
        cached.parent.mkdir(parents=True)
        cached.write_bytes(_crate("wzfx-a", "1.0.0", "// another\n"))
        real = (dl / "wzfx-a-1.0.0.crate").read_bytes()
        pinned = Package("wzfx-a", "1.0.0", CRATES_IO, hashlib.sha256(real).hexdigest(), ())
        # Red if a crate is taken by its name and version, and not by the checksum the lock holds.
        expect("a download that is not the crate its lock pins is not taken",
               host._shapes(kept, [pinned]) == {} and not any(kept.iterdir()))
        cached.write_bytes(real)
        expect("CONTROL: the crate it pins is", list(host._shapes(kept, [pinned])) == [pinned.key])

        # A pinning repository's workspace, which excludes wz and does not carry it (pinning_layout):
        # its lock resolves only with wz laid out under its root, here a link to the tree's root.
        pin = top / "pinning"
        pin.mkdir()
        run(pin, "git", "init", "-q")
        run(pin, "git", "config", "merge.wz-derived.driver",
            f"{shlex.quote(sys.executable)} {shlex.quote(str(pathlib.Path(__file__).resolve()))} --merge %O %A %B %P")

        def library(*names: str) -> str:
            return manifest("library", deps="".join(f'{n} = {{ path = "../{pinning_layout.WZ}/crates/{n}" }}\n'
                                                    for n in names))

        def pin_commit(texts: dict) -> str:
            files(pin, texts)
            link = pinning_layout.link_wz(pin / "ex", pin)
            try:
                run(pin / "ex", "cargo", "generate-lockfile", "--offline", home=author)
            finally:
                link.unlink()
            run(pin, "git", "add", "-A")
            run(pin, "git", "commit", "-q", "-m", "fixture")
            return run(pin, "git", "rev-parse", "HEAD").strip()

        crates = {f"crates/{n}/{f}": (manifest(n) if f == "Cargo.toml" else "")
                  for n in ("wzfx-core", "wzfx-left", "wzfx-right") for f in ("Cargo.toml", "src/lib.rs")}
        pin_base = pin_commit({".gitattributes": "ex/Cargo.lock merge=wz-derived\n",
                               "ex/Cargo.toml": f'[workspace]\nmembers = ["library"]\n'
                                                f'exclude = ["{pinning_layout.WZ}"]\nresolver = "2"\n',
                               "ex/library/Cargo.toml": library("wzfx-core"), "ex/library/src/lib.rs": "",
                               **crates})
        pin_theirs = pin_commit({"crates/wzfx-core/Cargo.toml": manifest(
            "wzfx-core", deps='wzfx-right = { path = "../wzfx-right" }\n')})
        run(pin, "git", "checkout", "-q", pin_base)
        pin_commit({"ex/library/Cargo.toml": library("wzfx-core", "wzfx-left")})
        host = GitHost.__new__(GitHost)
        host.env = {**env, "CARGO_HOME": str(home("machine-4")), f"GITHEAD_{pin_theirs}": "theirs"}
        host.top, host.marker_size, host.missing = pin, MARKER_SIZE, []
        texts = [run(pin, "git", "show", f"{rev}:ex/Cargo.lock") for rev in (pin_base, "HEAD", pin_theirs)]
        out = merge_path("ex/Cargo.lock", *texts, host)
        # Red if the merged tree's pinning workspace is resolved without wz under its root: cargo
        # finds no ../wz/crates and the merge is refused.
        expect("a pinning workspace's lock resolves with wz laid out under its root in the merged tree",
               out.text is not None and 'name = "wzfx-left"' in out.text and 'name = "wzfx-right"' in out.text,
               out)

        # Two sides that merged one another's first commit, so the merge has two bases; git merges those
        # by the driver too. Our lock is already the merge, for their second commit moves no lock.
        cross = top / "cross"
        cross.mkdir()
        run(cross, "git", "init", "-q")
        run(cross, "git", "config", "merge.wz-derived.driver",
            f"{shlex.quote(sys.executable)} {shlex.quote(str(pathlib.Path(__file__).resolve()))} --merge "
            "%O %A %B %P --marker-size=%L")

        def cross_commit(texts: dict) -> str:
            files(cross, texts)
            run(cross / "ws", "cargo", "generate-lockfile", "--offline", home=author)
            run(cross, "git", "add", "-A")
            run(cross, "git", "commit", "-q", "-m", "fixture")
            return run(cross, "git", "rev-parse", "HEAD").strip()

        def needs(*names: str) -> str:
            return "".join(f'{n} = {{ path = "../{n}" }}\n' for n in names)

        root = cross_commit({".gitattributes": "ws/Cargo.lock merge=wz-derived\n",
                             "ws/Cargo.toml": '[workspace]\nmembers = ["left", "right", "one", "two", "three"]\n'
                                              'resolver = "2"\n',
                             **{f"ws/{n}/{f}": (manifest(n) if f == "Cargo.toml" else "")
                                for n in ("left", "right", "one", "two", "three")
                                for f in ("Cargo.toml", "src/lib.rs")}})
        first = cross_commit({"ws/left/Cargo.toml": manifest("left", deps=needs("one"))})
        run(cross, "git", "checkout", "-q", root)
        second = cross_commit({"ws/right/Cargo.toml": manifest("right", deps=needs("two"))})
        run(cross, "git", "merge", "-q", "-m", "fixture", first, home=author)
        yours = cross_commit({"ws/right/src/lib.rs": "// moved\n"})
        run(cross, "git", "checkout", "-q", first)
        run(cross, "git", "merge", "-q", "-m", "fixture", second, home=author)
        cross_commit({"ws/left/Cargo.toml": manifest("left", deps=needs("one", "three"))})
        mine = run(cross, "git", "show", "HEAD:ws/Cargo.lock")
        run(cross, "git", "merge", "-q", "-m", "fixture", yours, home=author)
        merged = run(cross, "git", "show", "HEAD:ws/Cargo.lock")
        # Red if the driver gives the merge of the two bases the lock of the merge itself: git then finds
        # our lock unchanged, takes theirs, and the dependency our side added is gone.
        expect("a dependency our side added holds where the history has two merge bases",
               ' "three",\n' in mine and merged == mine,
               merged)
    return True


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"derived_merge selftest: {name} FAILED {detail}")
        cases += 1

    reg = "registry+https://github.com/rust-lang/crates.io-index"
    other = "git+https://example.org/x?rev=1#1"
    # cargo's encoding: a dependency of one version of its name is its name, of two versions its
    # name and version, of one name and version from two sources all three.
    text = "\n".join([
        *HEADER, "version = 4", "",
        "[[package]]", 'name = "app"', 'version = "0.1.0"', "dependencies = [",
        ' "log",', ' "syn 1.0.109",', ' "syn 2.0.1",', ' "util 0.2.0",',
        f' "util 0.2.0 ({reg})",', "]", "",
        "[[package]]", 'name = "log"', 'version = "0.4.20"', f'source = "{reg}"', 'checksum = "aa"', "",
        "[[package]]", 'name = "syn"', 'version = "1.0.109"', f'source = "{reg}"', 'checksum = "bb"', "",
        "[[package]]", 'name = "syn"', 'version = "2.0.1"', f'source = "{reg}"', 'checksum = "cc"', "",
        "[[package]]", 'name = "util"', 'version = "0.2.0"', "",
        "[[package]]", 'name = "util"', 'version = "0.2.0"', f'source = "{reg}"', 'checksum = "dd"', "",
    ])
    lock = parse_lock(text)
    app = lock.packages[("app", "0.1.0", None)]
    # Red if a dependency is resolved to another package than the one its spelling names.
    expect("each spelling of a dependency names its package", set(app.deps) == {
        ("log", "0.4.20", reg), ("syn", "1.0.109", reg), ("syn", "2.0.1", reg), ("util", "0.2.0", None),
        ("util", "0.2.0", reg)}, app.deps)
    # Red if render writes another text than the one cargo wrote.
    expect("render writes cargo's text back", render_lock(lock) == text, render_lock(lock))
    pre = parse_lock("\n".join([*HEADER, "version = 3", "", "[[package]]", 'name = "x"', 'version = "1.0.0"', "",
                                "[[package]]", 'name = "x"', 'version = "1.0.0-rc.2"', "",
                                "[[package]]", 'name = "x"', 'version = "1.0.0-rc.10"', ""]))
    # Red if versions sort as text: cargo puts a pre-release before its release, rc.2 before rc.10.
    expect("versions in semver's order", render_lock(pre).index('"1.0.0-rc.2"') < render_lock(pre).index('"1.0.0-rc.10"')
           < render_lock(pre).index('"1.0.0"\n'), render_lock(pre))
    expect("an empty text is the empty lock", parse_lock("") == Lock(None, {}))
    # The floor has no `tomllib`; where the interpreter has one, the lock this merge reads must be
    # the document TOML reads, this workspace's own lock included.
    try:
        stdlib_toml = importlib.import_module("tomllib")
    except ImportError:
        stdlib_toml = None
    if stdlib_toml is not None:
        for name, lock_text in (("the fixture", text),
                                (LOCK, (ROOT / LOCK).read_text(encoding="utf-8"))):
            expect(f"{name} reads as tomllib reads it",
                   read_decl_toml(lock_text) == stdlib_toml.loads(lock_text))
    bx_text = ('[a]\nx = { y = "z" }\n\n[land.merge.derived]\npaths  = [\n    "p",\n    "q",\n]\n'
               'driver = "d"\n\n[[after]]\nv = 1.5\n')
    # Red if the table is read past its own lines, into shapes of the file the reader refuses.
    expect("the merge table is read alone", merge_table(bx_text)
           == {"land": {"merge": {"derived": {"paths": ["p", "q"], "driver": "d"}}}}, merge_table(bx_text))
    expect("a bx.toml with no merge table reads as none", merge_table("[a]\nx = 1\n") == {})
    for name, bad, word in (
        ("a table this merge does not know", "version = 3\n[metadata]\nx = 1\n", "tables"),
        ("a lock of no format version", '[[package]]\nname = "x"\nversion = "1.0.0"\n', "format version"),
        ("a dependency of no package", 'version = 3\n[[package]]\nname = "x"\nversion = "1.0.0"\ndependencies = ["y"]\n', "names 0"),
        ("a package twice", 'version = 3\n[[package]]\nname = "x"\nversion = "1.0.0"\n[[package]]\nname = "x"\nversion = "1.0.0"\n', "twice"),
        ("no TOML", "version = = 3\n", "no TOML"),
    ):
        try:
            parse_lock(bad)
        except Malformed as err:
            expect(f"refused: {name}", word in str(err), err)
        else:
            expect(f"refused: {name}", False, "it was read")

    def pkg(name: str, version: str = "1.0.0", deps: tuple = (), source: str | None = reg,
            checksum: str | None = "s") -> Package:
        return Package(name, version, source, None if source is None else checksum + name + version,
                       tuple(sorted(deps, key=_key_order)))

    def k(name: str, version: str = "1.0.0", source: str | None = reg) -> Key:
        return (name, version, source)

    def lk(*packages: Package, version: int = 4) -> Lock:
        return Lock(version, {p.key: p for p in packages})

    def refused(name: str, word: str, *locks: Lock) -> None:
        try:
            merge_locks(*locks)
        except Refused as err:
            expect(f"refused: {name}", word in str(err), err)
        else:
            expect(f"refused: {name}", False, "it merged")

    root_o = pkg("ws", "0.1.0", (k("a"),), source=None)
    base = lk(root_o, pkg("a"))
    ours = lk(pkg("ws", "0.1.0", (k("a"), k("b")), source=None), pkg("a"), pkg("b"))
    theirs = lk(pkg("ws", "0.1.0", (k("a"), k("c")), source=None), pkg("a"), pkg("c", deps=(k("d"),)), pkg("d"))
    # Red if a package or an edge one side added is lost.
    expect("packages and edges both sides add merge", merge_locks(base, ours, theirs) == lk(
        pkg("ws", "0.1.0", (k("a"), k("b"), k("c")), source=None), pkg("a"), pkg("b"),
        pkg("c", deps=(k("d"),)), pkg("d")), merge_locks(base, ours, theirs))
    dropped = lk(pkg("ws", "0.1.0", (), source=None))
    # Red if a dependency one side removed comes back, or the package only it used stays.
    expect("an edge one side removed goes, and the package with it", merge_locks(base, base, dropped) == dropped,
           merge_locks(base, base, dropped))
    bumped = lk(pkg("ws", "0.1.0", (k("a", "1.1.0"),), source=None), pkg("a", "1.1.0"))
    expect("a version one side moved is moved", merge_locks(base, bumped, ours) == lk(
        pkg("ws", "0.1.0", (k("a", "1.1.0"), k("b")), source=None), pkg("a", "1.1.0"), pkg("b")),
        merge_locks(base, bumped, ours))
    expect("a version both sides moved alike is moved once", merge_locks(base, bumped, bumped) == bumped)
    other_bump = lk(pkg("ws", "0.1.0", (k("a", "1.2.0"),), source=None), pkg("a", "1.2.0"))
    # Red if two versions both sides chose are kept side by side or one is taken.
    refused("a package both sides moved to other versions", "moved on both sides", base, bumped, other_bump)
    resummed = lk(root_o, pkg("a", checksum="t"))
    refused("one package with two checksums", "two checksums", base, base, resummed)
    refused("a lock format both sides changed differently", "format", base, lk(root_o, pkg("a"), version=3),
            lk(root_o, pkg("a"), version=5))
    expect("a format one side changed is that side's", merge_locks(base, base, lk(root_o, pkg("a"), version=5)).version == 5)
    # Their side drops the only user of a package ours added: the package goes too, as cargo
    # drops it (the replay's merge of a lock whose person kept such a package).
    user = lk(pkg("ws", "0.1.0", (k("net", source=None),), source=None), pkg("net", deps=(), source=None))
    ours_user = lk(pkg("ws", "0.1.0", (k("net", source=None),), source=None),
                   pkg("net", deps=(k("dest", source=None),), source=None), pkg("dest", source=None))
    no_user = lk(pkg("ws", "0.1.0", (), source=None))
    expect("a package whose one user the other side removed leaves", merge_locks(user, ours_user, no_user) == no_user,
           merge_locks(user, ours_user, no_user))
    # Ours stops using a package; theirs starts using it from another package: it comes back.
    shared = lk(pkg("ws", "0.1.0", (k("p", source=None), k("q", source=None)), source=None),
                pkg("p", deps=(k("z"),), source=None), pkg("q", source=None), pkg("z"))
    ours_drop = lk(pkg("ws", "0.1.0", (k("p", source=None), k("q", source=None)), source=None),
                   pkg("p", source=None), pkg("q", source=None))
    theirs_use = lk(pkg("ws", "0.1.0", (k("p", source=None), k("q", source=None)), source=None),
                    pkg("p", deps=(k("z"),), source=None), pkg("q", deps=(k("z"),), source=None), pkg("z"))
    expect("a package one side dropped that the merge depends on comes back",
           merge_locks(shared, ours_drop, theirs_use) == lk(
               pkg("ws", "0.1.0", (k("p", source=None), k("q", source=None)), source=None),
               pkg("p", source=None), pkg("q", deps=(k("z"),), source=None), pkg("z")),
           merge_locks(shared, ours_drop, theirs_use))
    member = lk(root_o, pkg("a"), pkg("tool", "0.1.0", source=None))
    # Red if a workspace member, which nothing depends on, is taken for an orphan.
    expect("a root one side added stays", merge_locks(base, member, theirs).packages.get(k("tool", "0.1.0", None))
           is not None, merge_locks(base, member, theirs))
    added = lk(pkg("ws", "0.1.0", (k("a"),), source=None), pkg("a"))
    expect("a lock both sides added merges from an empty ancestor", merge_lock_texts("", render_lock(added),
           render_lock(added)) == render_lock(added))
    try:
        merge_lock_texts(render_lock(base), "x = [", render_lock(base))
    except Refused as err:
        expect("refused: a copy that is no lock", "our copy" in str(err), err)
    else:
        expect("refused: a copy that is no lock", False, "it merged")

    names = ["Cargo.toml", "src/lib.rs", "src/inner.rs", "src/bin/one.rs", "src/bin/two/main.rs", "src/bin/two/x.rs",
             "build.rs", "lib/other.rs", "tests/it.rs", "../out.rs"]
    # Red if a target cargo looks for has no file in the crate's shape, or the whole crate is kept.
    expect("a crate's shape is its targets' files", crate_shape(names, '[lib]\npath = "lib/other.rs"\n[[bin]]\n'
                                                                       'path = "../out.rs"\n[[bin]]\npath = "gone.rs"\n')
           == ["build.rs", "lib/other.rs", "src/bin/one.rs", "src/bin/two/main.rs", "src/lib.rs"])

    # The driver's stages, on a host of fixtures.
    b_text, o_text, t_text = render_lock(base), render_lock(ours), render_lock(theirs)
    stage1 = merge_lock_texts(b_text, o_text, t_text)
    host = _Host(resolved="cargo's lock")
    out = merge_path("crates/Cargo.lock", b_text, o_text, t_text, host)
    # Red if cargo does not start from stage 1's lock, or its lock is not the merge, or it resolves
    # before the crates are fetched by every copy of the lock the merge's commits hold, or from
    # other crates than those.
    sides = [("ours", "HEAD"), ("theirs", "c0ffee"), ("ancestor", "ba5e")]
    expect("a lock is what cargo resolves from stage 1's, from the crates the copies pin", out == Outcome("cargo's lock")
           and host.asked == [("merged_tree", "c0ffee", LOCK_READS), ("materialize", "tree-of-c0ffee", LOCK_READS),
                              ("merge_bases", "c0ffee"), ("fetch", "crates/Cargo.lock", sides),
                              ("resolve", "crates/Cargo.lock", stage1, pathlib.Path("pinned.toml"))],
           (out, host.asked))
    host = _Host(bases=("ba5e", "ba5e2"))
    merge_path("crates/Cargo.lock", b_text, o_text, t_text, host)
    # Red if a merge of two bases (a criss-cross history) fetches by one of them only.
    expect("each merge base's copy is fetched by", ("fetch", "crates/Cargo.lock", [
        ("ours", "HEAD"), ("theirs", "c0ffee"), ("ancestor", "ba5e"), ("ancestor", "ba5e2")]) in host.asked, host.asked)
    host = _Host(fetched=None)
    merge_path("crates/Cargo.lock", b_text, o_text, t_text, host)
    expect("copies that pin no crate resolve with no configuration of fetched crates",
           host.asked[-1] == ("resolve", "crates/Cargo.lock", stage1, None), host.asked)
    failed = Refused("fetch failed: serde v1.0.0 (cargo vendor --locked of the merge's copies of crates/Cargo.lock): x")
    host = _Host(fetched=failed)
    out = merge_path("crates/Cargo.lock", b_text, o_text, t_text, host)
    # Red if a fetch that failed is resolved past, or reported as a resolution that needs a crate.
    expect("a fetch that failed refuses the path as that, before any resolution",
           out == Outcome(None, refused=str(failed)) and all(a[0] != "resolve" for a in host.asked), (out, host.asked))
    out = merge_path("crates/Cargo.lock", b_text, o_text, t_text, _Host(nested=True))
    expect("the nested merge keeps our copy", out == Outcome(o_text), out)
    host = _Host(theirs=None)
    out = merge_path("crates/Cargo.lock", b_text, o_text, t_text, host)
    expect("with no commit merged a lock is stage 1's", out.text == stage1 and "no one commit" in (out.note or "")
           and host.asked == [], (out, host.asked))
    host = _Host(unmerged=("crates/a/Cargo.toml", "crates/b/Cargo.toml", ".cargo/config.toml", "Cargo.toml", "src/a.rs"))
    out = merge_path("crates/Cargo.lock", b_text, o_text, t_text, host)
    # Red if cargo runs on a tree whose manifests no one merged.
    expect("with a manifest unmerged a lock is stage 1's", out.text == stage1
           and "4 path(s) it derives from unmerged" in (out.note or "") and ", ..." in (out.note or "")
           and "src/a.rs" not in (out.note or "") and host.asked == [("merged_tree", "c0ffee", LOCK_READS)], (out, host.asked))
    host = _Host(unmerged=("src/a.rs", "crates/x/build.rs"), resolved="cargo's lock")
    out = merge_path("crates/Cargo.lock", b_text, o_text, t_text, host)
    # Red if a source both sides changed, which the resolution does not read, keeps the lock from cargo.
    expect("with only sources unmerged a lock is what cargo resolves", out == Outcome("cargo's lock")
           and host.asked[-1][0] == "resolve", (out, host.asked))
    needs = Refused("offline resolution needs serde v1.0.0 (cargo metadata --offline in crates): x")
    out = merge_path("crates/Cargo.lock", b_text, o_text, t_text, _Host(resolved=needs))
    expect("a resolution cargo refuses refuses the path", out == Outcome(None, refused=str(needs)), out)
    out = merge_path("crates/Cargo.lock", b_text, render_lock(bumped), render_lock(other_bump), _Host())
    expect("a lock stage 1 refuses is refused before any tree", out.text is None and "moved on both sides" in
           (out.refused or ""), out)
    host = _Host(generated="the merged declaration's file")
    out = merge_path("deploy/Kconfig.limits", "b", "o", "t", host)
    # Red if a generated file is merged as text when its merged tree is known, or fetches crates.
    expect("a generated file is what the merged tree generates", out == Outcome("the merged declaration's file")
           and host.asked[-1] == ("generate", "deploy/Kconfig.limits")
           and all(a[0] not in ("merge_bases", "fetch") for a in host.asked), (out, host.asked))
    out = merge_path("deploy/Kconfig.limits", "b", "o", "t", _Host(theirs=None))
    expect("with no commit merged a generated file is git's text merge", out.text is None and out.refused is None
           and "no one commit" in (out.note or ""), out)
    gone = Refused("the merged declaration generates no deploy/x, so neither side's copy is the merge")
    out = merge_path("deploy/x", "b", "o", "t", _Host(generated=gone))
    expect("a file the merged declaration no longer generates is refused", out.refused == str(gone), out)
    rs = "crates/x/src/policy_generated.rs"
    host = _Host(generated="as generated", formatted="as rustfmt lays it out")
    out = merge_path(rs, "b", "o", "t", host)
    # Red if a generated Rust file is merged as the generator wrote it, not as a commit carries it.
    expect("a generated Rust file is the generated bytes as rustfmt lays them out",
           out == Outcome("as rustfmt lays it out") and host.asked[-1] == ("rustfmt", rs, "as generated"),
           (out, host.asked))
    host = _Host(generated="kconfig")
    merge_path("deploy/Kconfig.limits", "b", "o", "t", host)
    expect("a generated file that is not Rust is not formatted", all(a[0] != "rustfmt" for a in host.asked),
           host.asked)
    no_fmt = Refused(f"rustfmt is not on PATH, so {rs} cannot be given as a commit of it carries it")
    out = merge_path(rs, "b", "o", "t", _Host(generated="g", formatted=no_fmt))
    expect("a generated Rust file rustfmt cannot lay out is refused", out.refused == str(no_fmt), out)

    view = "docs/view.md"
    host = _Host(landing=frozenset({view}))
    out = merge_path(view, "b", "o", "t", host)
    # Red if a file the landing derives is generated by wz_config.py, or left to git's text merge.
    expect("a file the landing derives is our copy, and no tree is merged for it",
           out.text == "o" and view in (out.note or "") and host.asked == [], (out, host.asked))
    out = merge_path("deploy/Kconfig.limits", "b", "o", "t", _Host(landing=frozenset({view}), generated="g"))
    expect("another path is not our copy for it", out == Outcome("g"), out)
    out = merge_path(view, "b", "o", "t", _Host(landing=Refused("bx.toml does not say")))
    expect("a bx.toml that does not say what the landing derives refuses the path",
           out == Outcome(None, refused="bx.toml does not say"), out)

    # A generated file the landing derives again, its generator's inputs named by its action.
    kconfig = "deploy/Kconfig.limits"
    gen = (["deploy/wz-config.toml", "scripts/lib/**"], frozenset({kconfig}))
    host = _Host(generation=gen, landing=frozenset({kconfig}), unmerged=("crates/x/src/engine.rs", "docs/a.md"),
                 generated="g")
    out = merge_path(kconfig, "b", "o", "t", host)
    # Red if a conflict in a file the generator does not read keeps a generated file from the merged tree.
    expect("a source unmerged beside it leaves a generated file to the merged tree",
           out == Outcome("g") and host.asked[-1] == ("generate", kconfig), (out, host.asked))
    host = _Host(generation=gen, landing=frozenset({kconfig}),
                 unmerged=("crates/x/src/engine.rs", "deploy/wz-config.toml"), generated="g")
    out = merge_path(kconfig, "b", "o", "t", host)
    # Red if a generated file the landing derives again is left as a conflict, or generated from a
    # declaration no one merged.
    expect("with its declaration unmerged a generated file the landing derives is our copy",
           out.text == "o" and out.refused is None
           and "1 path(s) it derives from unmerged (deploy/wz-config.toml)" in (out.note or "")
           and all(a[0] != "generate" for a in host.asked), (out, host.asked))
    out = merge_path(kconfig, "b", "o", "t", _Host(generation=gen, unmerged=("deploy/wz-config.toml",), generated="g"))
    expect("with its declaration unmerged one the landing does not derive is git's text merge",
           out.text is None and out.refused is None and "git's text merge" in (out.note or ""), out)
    out = merge_path(kconfig, "b", "o", "t", _Host(generation=gen, landing=frozenset({kconfig}), theirs=None))
    expect("with no commit merged a generated file the landing derives is our copy",
           out.text == "o" and "no one commit" in (out.note or ""), out)
    out = merge_path(kconfig, "b", "o", "t", _Host(generation=gen, landing=frozenset({kconfig}), generated=gone))
    # Red if a merged declaration its generator refuses is hidden behind our copy.
    expect("a generator that refuses the merged tree refuses a file the landing derives too",
           out == Outcome(None, refused=str(gone)), out)
    out = merge_path(kconfig, "b", "o", "t", _Host(unmerged=("crates/x/src/engine.rs",), generated="g"))
    # Red if a tree that declares no generator action trusts an unmerged path it cannot judge.
    expect("with no generator action every unmerged path keeps a generated file from the merged tree",
           out.text is None and "1 path(s)" in (out.note or ""), out)
    host = _Host(generation=gen, landing=frozenset({kconfig, view}))
    out = merge_path(view, "b", "o", "t", host)
    expect("a file the landing derives and no generator writes is our copy beside them",
           out.text == "o" and host.asked == [], (out, host.asked))

    # What the landing derives, read off bx.toml.
    def landed(derive: str = '["view"]', inputs: str = '["deploy/register.toml"]', rest: str = "",
               outputs: str = f'["{view}"]') -> str:
        return (f'[actions.view]\nrun = "x"\ninputs = {inputs}\noutputs = {outputs}\n{rest}\n'
                f'[view]\nshared = [".debug"]\n\n[land]\nref = "main"\nderive = {derive}\nwindow_max = 1\n\n[land.merge.x]\n')

    expect("a file a landing writes whole from others is derived by it", landing_derived(landed()) == {view},
           landing_derived(landed()))
    for what, bx_text in {
            "an action [land] does not name": landed(derive='["other"]'),
            "an action held by a `when`": landed(rest='when = ["docs/pending/*.toml"]\n'),
            "an action that reads its output": landed(inputs=f'["conf/**", "{view}"]'),
            "an action that reads a directory over its output": landed(inputs='["docs"]'),
            "an action that reads a pattern over its output": landed(inputs='["**/*.md"]'),
            "an action that declares no input": landed(inputs="[]"),
            "a pattern": landed(outputs='["docs/*.md"]'),
            "no [land]": "[actions.view]\n"}.items():
        # Red if a file whose lost lines no landing brings back is read as one the landing derives.
        expect(f"{what} derives no file of a landing", landing_derived(bx_text) == frozenset(),
               landing_derived(bx_text))
    generated = landing_actions(landed(inputs='["sources/**", "gen/kept.toml"]', outputs='["gen/**"]'))
    # Red if a conflict in a file the landing writes is the author's, or one in a file it reads is not.
    expect("a file under an output pattern is the landing's, and not one the action reads",
           [landing_writes(generated, p) for p in ("gen/a/b.rs", "gen/kept.toml", "sources/a.scxml", "other.rs")]
           == [True, False, False, False])
    expect("a file an action held by a `when` writes is not the landing's",
           not landing_writes(landing_actions(landed(rest='when = ["docs/pending/*.toml"]\n')), view))
    try:
        landing_derived(landed(derive='"view"'))
        refused_shape = False
    except ValueError:
        refused_shape = True
    expect("a [land] derive that is no list is refused", refused_shape)
    here = landing_derived((ROOT / BX_TOML).read_text(encoding="utf-8"))
    made_here = generation((ROOT / BX_TOML).read_text(encoding="utf-8"))
    made_files = made_here[1] if made_here is not None else frozenset()
    # Red if a file another lane's content accumulates in is left to the landing.
    expect("this repository's landing derives the size view and the generated files, and no store, record or "
           "register",
           "docs/size/README.md" in here and made_files and made_files <= here
           and not any(p.startswith(("docs/.atomic/", "docs/abi/")) or p.split("/")[0] == "deploy"
                       for p in here - made_files),
           sorted(here - made_files))

    # The landing's derive of the generated files, read off bx.toml and held to the generator.
    gen_bx = (f'[actions.{GENERATE_ACTION}]\nrun = "{GENERATE_RUN}"\n'
              'inputs = ["decl.toml", "scripts/lib/wz_config.py", "scripts/lib/wz_package.py"]\n'
              'outputs = ["gen/a.rs", "gen/b.h"]\ncache = true\n\n'
              f'[land]\nref = "main"\nderive = ["{GENERATE_ACTION}"]\nwindow_max = 1\n\n[land.merge.x]\n')
    other_bx = gen_bx.replace(f'derive = ["{GENERATE_ACTION}"]', 'derive = ["other"]')
    expect("the landing's derive of the generated files reads off bx.toml", generation(gen_bx) == (
        ["decl.toml", "scripts/lib/wz_config.py", "scripts/lib/wz_package.py"], frozenset({"gen/a.rs", "gen/b.h"})),
        generation(gen_bx))
    expect("an action [land] does not name generates nothing at a landing", generation(other_bx) is None)
    expect("the generated files are files the landing derives", landing_derived(gen_bx) == {"gen/a.rs", "gen/b.h"},
           landing_derived(gen_bx))
    with in_scratch("gen") as held:
        lib = pathlib.Path(held, "scripts", "lib")
        lib.mkdir(parents=True)
        (lib / "wz_config.py").write_text("import json\nimport wz_package\n\n\ndef f():\n    from row_table import x\n",
                                          encoding="utf-8")
        (lib / "wz_package.py").write_text("", encoding="utf-8")
        (lib / "row_table.py").write_text("", encoding="utf-8")
        top, both = pathlib.Path(held), {"gen/a.rs": "wz_config", "gen/b.h": "wz_package"}
        whole_bx = gen_bx.replace('"scripts/lib/wz_package.py"]', '"scripts/lib/wz_package.py", "scripts/lib/row_table.py"]')
        expect("a derive of exactly the generated files, reading every script the generator imports, passes",
               generation_findings(whole_bx, top, both) == [], generation_findings(whole_bx, top, both))
        found = generation_findings(gen_bx, top, {"gen/a.rs": "wz_config", "gen/c.toml": "wz_config"})
        # Red if a script the generator imports inside a function is left out of what its run may read.
        expect("a script the generator imports and no input names is a finding",
               any(f.startswith("scripts/lib/row_table.py: the generator imports it") for f in found), found)
        expect("a generated file no output names, and an output the generator does not write, are findings",
               any(f.startswith("gen/c.toml: a generated file") for f in found)
               and any(f.startswith("gen/b.h: [actions.") for f in found), found)
        found = generation_findings(whole_bx.replace("cache = true\n", 'when = ["x/*.toml"]\n')
                                    .replace('"decl.toml"', '"gen/**"').replace(GENERATE_RUN, "x"), top, both)
        # Red if the landing's derive could be served by no key, wait on a pending file, read what it
        # writes or run another command.
        expect("an uncached derive, one held by a `when`, one that reads an output and another command are findings",
               [any(w in f for f in found) for w in ("is not cached", "has a `when`", "gen/a.rs: an input of",
                                                     "run is 'x'")] == [True] * 4, found)
        found = generation_findings(other_bx, top, both)
        expect("a [land] that does not derive the generated files is a finding",
               len(found) == 1 and "does not name " + GENERATE_ACTION in found[0], found)

    with in_scratch("inputs") as top:
        for rel in ("a/b/c.txt", "a/b/d/c.txt", "a/x/c.txt", "a/c.txt", "e/a/b/c.txt", "a/.git/c.txt"):
            (top / rel).parent.mkdir(parents=True, exist_ok=True)
            (top / rel).write_text(rel, encoding="utf-8")
        listed = {pattern: sorted(_input_files(top, pattern))
                  for pattern in ("a/*/c.txt", "a/b*", "a/**/c.txt", "a/?/d", "a/x", "a/c.txt", "a/z/*")}
        # Red if the walk leaves out a directory a pattern reaches: below its match, or below its `**`.
        expect("an input pattern lists what it covers, below its match and below its double star too",
               listed == {"a/*/c.txt": ["a/b/c.txt", "a/x/c.txt"], "a/b*": ["a/b/c.txt", "a/b/d/c.txt"],
                          "a/**/c.txt": ["a/b/c.txt", "a/b/d/c.txt", "a/c.txt", "a/x/c.txt"],
                          "a/?/d": ["a/b/d/c.txt"], "a/x": ["a/x/c.txt"], "a/c.txt": ["a/c.txt"], "a/z/*": []}, listed)

    # The landing's derive as bx runs a kept action, on this tree: a copy that holds its inputs alone.
    if (ROOT / "vendor" / "zenoh-pico" / "include" / "zenoh-pico" / "config.h.in").is_file():
        alone = inputs_alone_findings((ROOT / BX_TOML).read_text(encoding="utf-8"), ROOT)
        # Red if the generator writes into a directory it does not make, which only such a copy lacks.
        expect("the landing's derive of the generated files writes them in a copy that holds its inputs alone",
               alone == [], alone)
    else:
        print("  derived_merge selftest: vendor/zenoh-pico is not checked out; the derive is not run on its inputs alone")

    # git's own merge, with the driver registered: two branches whose copies of the view differ.
    with Fixture() as fx:
        git(fx.root, "config", f"merge.{DRIVER}.driver",
            f"{shlex.quote(sys.executable)} {shlex.quote(str(ROOT / 'scripts/lib/derived_merge.py'))} "
            "--merge %O %A %B %P --marker-size=%L")

        def branches(attributes: str) -> str:
            start = fx.commit({".gitattributes": attributes, BX_TOML: landed(), view: "view 0\n", "a.txt": "0\n"})
            theirs = fx.commit({view: "view theirs\n", "a.txt": "theirs\n"})
            git(fx.root, "reset", "-q", "--hard", start)
            fx.commit({view: "view ours\n", "a.txt": "ours\n"})
            subprocess.run(["git", "merge", "-q", "--no-edit", theirs], cwd=fx.root,
                           env={**clean_env(), **FIXTURE_COMMIT_ENV}, capture_output=True, check=False)
            left = git(fx.root, "diff", "--name-only", "--diff-filter=U").decode().split()
            git(fx.root, "merge", "--abort")
            return " ".join(left)

        left = branches(f"{view} merge={DRIVER}\n")
        # Red if the view conflicts where the driver owns it, another path's conflict among the rest.
        expect("git's merge leaves no conflict in the view beside another path's", left == "a.txt", left)
        left = branches("")
        expect("CONTROL: without the driver the view conflicts too", left == f"a.txt {view}", left)

    # cargo's words, as an offline resolution gives them.
    missing = ("error: no matching package named `zzz` found\nlocation searched: crates.io index\n"
               "required by package `a v0.1.0 (/scratch/wz-derived-1/tree/a)`\n"
               "note: offline mode (via `--offline`) can sometimes cause surprising resolution failures\n"
               "help: if this error is too confusing you may wish to retry without `--offline`\n")
    said = cargo_refusal(missing, "deploy/a", (("/scratch/wz-derived-1/tree", "<merged tree>"),), "/home/someone")
    # Red if the crate is not named, or a machine's path reaches the sentence.
    expect("a package the index lacks is named", said.startswith("offline resolution needs zzz, which no lock of "
           "the merge pins (cargo metadata --offline in deploy/a): error: no matching package") and "/scratch" not in said
           and "<merged tree>/a" in said and "note:" not in said, said)
    undownloaded = ("     Locking 1 package to highest compatible version\n      Adding serde v1.0.0 (available: v1.0.229)\n"
                    "error: failed to download `serde v1.0.0`\n\nCaused by:\n"
                    "  attempting to make an HTTP request, but --offline was specified\n")
    said = cargo_refusal(undownloaded, "crates", (("/scratch/t", "<merged tree>"),), "/home/someone")
    expect("a crate not downloaded is named", said == "offline resolution needs serde v1.0.0, which no lock of the "
           "merge pins (cargo metadata --offline in crates): error: failed to download `serde v1.0.0` | Caused by: | "
           "attempting to make an HTTP request, but --offline was specified", said)
    vendored = ("error: failed to select a version for the requirement `zzz = \"^1.1\"`\n"
                "candidate versions found which didn't match: 1.0.0\n"
                "location searched: directory source `/scratch/p` (which is replacing registry `crates-io`)\n")
    said = cargo_refusal(vendored, "crates", (("/scratch/p", "<pinned crates>"), ("/scratch/t", "<merged tree>")))
    # Red if a version the fetched crates do not hold is not named, or the scratch path shows.
    expect("a version no lock pins is named", said.startswith('offline resolution needs zzz = "^1.1", which no lock')
           and "directory source `<pinned crates>`" in said, said)
    # cargo's words, as the fetch gives them.
    places = (("/scratch/p", "<pinned crates>"), ("/scratch/side-0", "<ours tree>"), ("/scratch/side-1", "<theirs tree>"))
    said = fetch_refusal("error: failed to sync\n\nCaused by:\n  failed to download packages\n\nCaused by:\n"
                         "  failed to download from `https://static.crates.io/crates/flate2/1.1.2/download`\n\n"
                         "Caused by:\n  [6] Couldn't resolve host name\n", "crates", places)
    # Red if a download the registry did not give is not named, or is told as a resolution.
    expect("a crate the registry did not give is a fetch that failed, named", said.startswith(
        "fetch failed: flate2 v1.1.2 (cargo vendor --locked of the merge's copies of crates/Cargo.lock): "
        "error: failed to sync") and "offline resolution" not in said, said)
    said = fetch_refusal("error: failed to download from `file:///r/dl/wzfx-a-1.0.0.crate`\n", "ws", places)
    expect("a crate a template URL names is named", said.startswith("fetch failed: wzfx-a v1.0.0 ("), said)
    said = fetch_refusal("error: failed to sync\n\nCaused by:\n  the lock file /scratch/side-1/ws/Cargo.lock needs to "
                         "be updated but --locked was passed to prevent this\n", "ws", places)
    # Red if a side's stale lock is fetched past, or not told apart from a download that failed.
    expect("a side's lock its manifests move is named by its side", said.startswith(
        "fetch failed: the theirs copy of ws/Cargo.lock is not the lock of its own manifests")
        and "<theirs tree>/ws/Cargo.lock" in said, said)
    said = fetch_refusal("error: failed to sync\n\nCaused by:\n  cannot update the lock file /scratch/side-0/ws/Cargo.lock "
                         "because --locked was passed to prevent this\n  help: to generate the lock file\n", "ws", places)
    expect("a side's stale lock in cargo's newer words is named by its side", said.startswith(
        "fetch failed: the ours copy of ws/Cargo.lock is not the lock") and "help:" not in said, said)
    said = fetch_refusal("error: failed to sync\n\nCaused by:\n  something else\n", "ws", places)
    expect("a fetch that failed naming no crate says so", said.startswith("fetch failed (cargo vendor"), said)
    chain = "error: failed to load manifest for workspace member\n" + "Caused by:\n  load x\n" * 40 + "Caused by:\n  the deepest cause\n"
    said = cargo_refusal(chain, "crates")
    # Red if a long chain loses its last line, the deepest cause.
    expect("a long chain keeps its first and last lines", said.endswith("the deepest cause") and len(said) < 700
           and "error: failed to load manifest for workspace member | ... | " in said, said)
    said = cargo_refusal("error: failed to parse manifest at `/home/someone/x/Cargo.toml`\n", "crates", (), "/home/someone")
    expect("another failure is no offline need", said.startswith("cargo metadata --offline in crates did not resolve")
           and "~/x/Cargo.toml" in said, said)

    # The declarations, held to the derived files.
    derived = {"crates/Cargo.lock", "deploy/Kconfig"}
    good_bx = {"land": {"merge": {BX_MERGE: {"paths": sorted(derived), "driver": BX_DRIVER}}}}
    expect("declarations that name the derived files pass", declaration_findings(derived, derived, good_bx) == [])
    found = declaration_findings(derived, {"crates/Cargo.lock", "README.md"}, {"land": {"merge": {BX_MERGE: {
        "paths": ["crates/Cargo.lock", "crates/Cargo.lock", "x"], "driver": "python3 other.py"}}}})
    for word in ("deploy/Kconfig: a derived file .gitattributes", "README.md: .gitattributes gives it",
                 "driver is 'python3 other.py'", "names crates/Cargo.lock twice",
                 "deploy/Kconfig: a derived file [land.merge", "x: [land.merge"):
        # Red if a declaration that misses, adds or doubles a path, or names another driver, passes.
        expect(f"finding: {word}", any(word in f for f in found), found)
    expect("no [land.merge.derived] is a finding", any("no [land.merge" in f for f in declaration_findings(derived, derived, {})))

    replayed = replay(json.loads((ROOT / REPLAY).read_text(encoding="utf-8")))
    for line in replayed.mismatches:
        print(f"derived_merge selftest: replay {line}")
    # Red if a merge of the replay comes out other than its recorded verdict.
    expect("every replayed merge has its recorded verdict", not replayed.mismatches, len(replayed.mismatches))
    expect("the replay has its cases", sum(replayed.counts.values()) > 100, replayed.counts)
    # Red if a git run in a submodule, or cargo, inherits a variable naming this repository or one
    # of its objects, or loses one that names neither.
    host = GitHost.__new__(GitHost)
    host.env = {"GIT_ATTR_SOURCE": "0" * 40, "GIT_DIR": "/repo/.git", NESTED: "1", "PATH": "/bin"}
    expect("a foreign program's environment names no repository, tree or nested merge",
           host._foreign_env() == {"PATH": "/bin"}, host._foreign_env())
    # Red if git's text merge is not written at the marker size git asked the driver for (%L):
    # the inner merge of a history's two merge bases asks for markers two longer than the outer
    # merge's, and its conflicts stay inside the outer region only at that size.
    host.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    with in_scratch("markers") as held:
        for size in (MARKER_SIZE, MARKER_SIZE + 2):
            host.marker_size = size
            o, a, b = (pathlib.Path(held, name) for name in ("o", "a", "b"))
            for p, text in ((o, "x\n0\ny\n"), (a, "x\n1\ny\n"), (b, "x\n2\ny\n")):
                p.write_bytes(text.encode("utf-8"))
            status = host.text_merge(o, a, b, "deploy/x")
            got = sorted({len(run) for run in re.findall(r"^(<+|>+) ", a.read_text(encoding="utf-8"), re.M)})
            expect(f"git's text merge leaves markers of the {size} characters asked for",
                   status == 1 and got == [size], (status, got))
    # Red if the merge the driver asks git for runs in the checkout: git writes the three copies it
    # hands a driver where it runs (`.merge_file_XXXXXX`), and a merge ended while a driver runs
    # leaves them there. Red too if that merge loses the checkout's attributes, which git does not
    # read through a link.
    with Fixture() as fx, in_scratch("nested") as held:
        seen = pathlib.Path(held, "cwd")
        start = fx.commit({".gitattributes": "k.txt merge=fx-nested\n", "k.txt": "0\n"})
        other = fx.commit({"k.txt": "theirs\n"})
        git(fx.root, "reset", "-q", "--hard", start)
        fx.commit({"k.txt": "ours\n"})
        host = GitHost.__new__(GitHost)
        host.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        host.marker_size, host.missing, host.top = MARKER_SIZE, [], fx.root
        checkout = pathlib.Path(os.path.realpath(fx.root))

        def left() -> list[str]:
            return sorted(p.name for p in checkout.iterdir() if p.name.startswith(".merge_file_"))

        git(fx.root, "config", "merge.fx-nested.driver", f"pwd -P > {shlex.quote(str(seen))}; echo merged > %A")
        _tree, unmerged = host.merged_tree(other)
        where = pathlib.Path(seen.read_text(encoding="utf-8").strip()) if seen.exists() else None
        expect("the nested merge runs the driver the checkout's attributes name", unmerged == [] and where is not None,
               (unmerged, where))
        expect("the nested merge runs outside the checkout, in a scope gone after it",
               where is not None and checkout not in (where, *where.parents) and not where.exists(), where)
        # Red if the merge asked for a lock runs a driver of no path the lock is resolved by, leaves out
        # one of a manifest, or is taken for the whole merge by what derives from more.
        ran = pathlib.Path(held, "ran")
        git(fx.root, "config", "merge.fx-nested.driver", f"echo table >> {shlex.quote(str(ran))}; echo merged > %A")
        git(fx.root, "config", "merge.fx-manifest.driver", f"echo manifest >> {shlex.quote(str(ran))}; echo both > %A")
        first = fx.commit({".gitattributes": "k.txt merge=fx-nested\nCargo.toml merge=fx-manifest\n",
                           "k.txt": "0\n", "Cargo.toml": "0\n"})
        beside = fx.commit({"k.txt": "theirs\n", "Cargo.toml": "theirs\n"})
        git(fx.root, "reset", "-q", "--hard", first)
        fx.commit({"k.txt": "ours\n", "Cargo.toml": "ours\n"})
        got = []
        for reads in (LOCK_READS, LOCK_READS, None, LOCK_READS):
            ran.write_text("", encoding="utf-8")
            tree, unmerged = host.merged_tree(beside, reads)
            got.append((sorted(ran.read_text(encoding="utf-8").split()), unmerged,
                        [host._git("cat-file", "blob", f"{tree}:{p}").strip() for p in ("k.txt", "Cargo.toml")]))
        expect("a lock's merge runs the drivers of the manifests alone, once",
               got[:2] == [(["manifest"], [], ["ours", "both"]), ([], [], ["ours", "both"])], got)
        expect("what derives from more than a lock has every driver run, and a lock takes that merge too",
               got[2:] == [(["manifest", "table"], [], ["merged", "both"]), ([], [], ["merged", "both"])], got)
        git(fx.root, "reset", "-q", "--hard", start)
        fx.commit({"k.txt": "ours\n"})
        seen.unlink(missing_ok=True)
        git(fx.root, "config", "merge.fx-nested.driver", f"pwd -P > {shlex.quote(str(seen))}; kill -KILL $PPID")
        try:
            host.merged_tree(other)
            ended = False
        except Refused:
            ended = True
        where = pathlib.Path(seen.read_text(encoding="utf-8").strip()) if seen.exists() else None
        expect("a nested merge killed while its driver runs is refused and leaves no file in the checkout",
               ended and where is not None and left() == [] and not where.exists(), (ended, where, left()))
    # The generator table: the package fixtures are wz_package.py's, every other generated file
    # wz_config.py's, whose --write writes the fixtures too.
    corpus = f"{FIXTURES}/synthetic/host-library-and-executable/include/zenoh-pico/config.h"
    # Red if a fixture's merge runs a program that does not write it, or a run of wz_config.py is
    # followed by a second run of the fixtures.
    expect("a package fixture and the corpus's index are wz_package.py's, other files wz_config.py's",
           [generator_of(p).name for p in (corpus, f"{FIXTURES}/index.json", "deploy/Kconfig",
                                            f"{FIXTURES}/measured/x.json")]
           == ["wz_package", "wz_package", "wz_config", "wz_config"])
    expect("a merge runs each generator its paths need once, in the table's order",
           [g.name for g in generators_to_run([corpus, "deploy/Kconfig", corpus])] == ["wz_config", "wz_package"])
    # Red if --check passes a table that gives a generated file to a program that does not write it.
    expect("a file the table gives to another generator than its writer is named",
           generator_findings({corpus: "wz_config", "deploy/Kconfig": "wz_config"})
           == [f"{corpus}: wz_config writes it, but GENERATORS gives it to wz_package"])

    both = ["wz_config.py", "wz_package.py"]

    def tools_bx(name: str = KCONFIG_TOOL, hook: str = KCONFIG_HOOK_TOOL, runs: list[str] | None = None,
                 by: list[str] | None = None, pin: str = "pin.txt") -> str:
        head = f"[platform.{BX_PLATFORM}.tools."
        named = [".githooks/commit-msg", ".githooks/pre-push"] if by is None else by
        return (f"{head}zig]\nneeded_by = [\"abi-file\"]\n\n"
                f"{head}{name}]\nversion_file = \"pin.txt\"\nneeded_by = {json.dumps(both if runs is None else runs)}\n\n"
                f"{head}{hook}]\nversion_file = \"{pin}\"\nneeded_by = {json.dumps(named)}\n\n"
                "[land]\nremote = \"origin\"\n")

    here = frozenset({"commit-msg", "pre-commit", "pre-push"})
    expect("a tool named for the generators, the merge's hook and the push's has no finding",
           tool_findings(tools_bx(), here) == [], tool_findings(tools_bx(), here))
    for name, bx_tools_text, hooks, words in (
        # The state the integrator returned items in: the runs given the tool, the hooks not.
        ("no tool for the hooks", tools_bx(hook="other"), here, [f"no [tools.{KCONFIG_HOOK_TOOL}] gives the hooks"]),
        ("a tool no hook of a merge is given", tools_bx(by=[".githooks/pre-push"]), here,
         ["git merge runs the merge drivers with (.githooks/commit-msg)"]),
        ("a tool the push's hook is not given", tools_bx(by=[".githooks/commit-msg"]),
         here, ["gate 0m makes a merge again in (.githooks/pre-push)"]),
        # A hook git does not find is one it never runs, so bx gives its tools to no command.
        ("a hook named that the tree does not have", tools_bx(), frozenset({"pre-push"}), [".githooks has none"]),
        ("a pre-commit hook, which git merge does not run",
         tools_bx(by=[".githooks/pre-commit", ".githooks/pre-push"]), here,
         ["git merge runs the merge drivers with"]),
        ("the hooks' tool at another pin", tools_bx(pin="other.txt"), here,
         [f"version_file of [tools.{KCONFIG_HOOK_TOOL}] is not that of [tools.{KCONFIG_TOOL}]"]),
        ("a generator the tool does not name", tools_bx(runs=["wz_config.py"]), here, ["does not name wz_package.py"]),
        ("a tool no table declares", tools_bx(name="other", runs=["x.py"]), here,
         [f"wz_config.py fails without {KCONFIG_TOOL}", f"wz_package.py fails without {KCONFIG_TOOL}"]),
        ("a tool for a generator the table does not give it",
         tools_bx() + '\n[tools.more]\nneeded_by = ["wz_package.py"]\n', here,
         ["[tools.more] names wz_package.py, and GENERATORS gives"]),
    ):
        got = tool_findings(bx_tools_text, hooks)
        expect(f"found: {name}", len(got) == len(words) and all(w in g for w, g in zip(words, got)), got)
    with in_scratch("hooks") as held:
        place = pathlib.Path(held, HOOKS_DIR)
        expect("a tree with no hooks directory has no hook", hooks_here(pathlib.Path(held)) == frozenset())
        place.mkdir()
        for name, mode in (("commit-msg", 0o755), ("pre-push", 0o644)):
            (place / name).write_text("", encoding="utf-8")
            (place / name).chmod(mode)
        # Red if a file git would not run counts as a hook.
        expect("a hook git does not run is none", hooks_here(pathlib.Path(held)) == frozenset({"commit-msg"}))
    with in_scratch("path") as held:
        tree, tools = pathlib.Path(held, "tree"), pathlib.Path(held, "tools")
        for name, text in ((f"{HOOKS_DIR}/pre-commit", "# scripts/lib/said.py\npython3 -I scripts/lib/a.py --check\n"),
                           ("scripts/lib/a.py", "import os\nimport b\n"), ("scripts/lib/said.py", "import never\n"),
                           ("scripts/lib/b.py", "def f():\n    import wz_no_such_module\n    from sub import x\n"),
                           ("scripts/other/sub.py", ""), ("pin.txt", "v==1.2\n")):
            (tree / name).parent.mkdir(parents=True, exist_ok=True)
            (tree / name).write_text(text, encoding="utf-8")
        (tree / HOOKS_DIR / "pre-commit").chmod(0o755)
        # Red if an import inside a function, or one of an imported script, is not read, or if a
        # script a hook's comment names counts as one it calls.
        expect("the modules of the hooks' scripts", hook_modules(tree) == ["wz_no_such_module"], hook_modules(tree))

        def path_bx(path: str, by: str) -> str:
            return (f"[platform.{BX_PLATFORM}.tools.t]\nversion_file = \"pin.txt\"\nversion_pattern = 'v==([0-9.]+)'\n"
                    f"path = \"{tools}/{path}\"\nneeded_by = [\"{by}\"]\n")

        # The state pre-commit ended on "No module named 'yaml'" in: a venv's python named for a hook.
        got = hook_path_findings(path_bx("{version}/bin/python", ".githooks/pre-commit"), tree)
        expect("a hook's tool that is a python is refused before any machine holds it, with the modules it loses",
               len(got) == 1 and "is declared with no wz_no_such_module" in got[0], got)
        expect("a run's tool may be a python",
               hook_path_findings(path_bx("{version}/bin/python", "gate.py"), tree) == [])
        beside = path_bx("{version}/bin/tool", ".githooks/pre-commit")
        expect("a hook's tool of another name is not refused unseen", hook_path_findings(beside, tree) == [])
        (tools / "1.2" / "bin").mkdir(parents=True)
        (tools / "1.2" / "bin" / "tool").write_text("", encoding="utf-8")
        expect("a hook's tool alone in its directory has no finding", hook_path_findings(beside, tree) == [])
        (tools / "1.2" / "bin" / "python3").symlink_to(sys.executable)
        got = hook_path_findings(beside, tree)
        # Red if what stands beside the tool on the machine is not looked at.
        expect("a python beside a hook's tool is found where the machine holds it",
               len(got) == 1 and "it has no wz_no_such_module" in got[0], got)
        expect("a module the interpreter has is not among those it lacks",
               python_lacks(pathlib.Path(sys.executable), ["json", "wz_no_such_module"]) == ["wz_no_such_module"])

        # The install of the hooks' kconfiglib over a venv made with nothing in it: the program
        # bx.toml names is there, alone in its directory, and runs the venv's python with the arguments
        # it is given, through the link a machine reaches it by.
        entry = tool_entry((ROOT / BX_TOML).read_text(encoding="utf-8"), KCONFIG_HOOK_TOOL) or {}
        scripts, prefix = pathlib.Path(held, "install", "scripts"), pathlib.Path(held, "prefix")
        scripts.mkdir(parents=True)
        shutil.copy(ROOT / "scripts/provision-kconfiglib-hooks.sh", scripts)
        (scripts / "provision-kconfiglib.sh").write_text(
            f'{shlex.quote(sys.executable)} -m venv --without-pip "$KCONFIG_PREFIX"\n', encoding="utf-8")
        subprocess.run(["bash", str(scripts / "provision-kconfiglib-hooks.sh")], check=True,
                       env={**os.environ, "KCONFIG_PREFIX": str(prefix)})
        link = pathlib.Path(held, "link")
        link.symlink_to(prefix, target_is_directory=True)
        door = link / str(entry.get("path", "")).removeprefix(str(entry.get("prefix_link")) + "/")
        expect("the hooks' kconfiglib stands alone in the directory its path names",
               door.is_file() and [p.name for p in door.parent.iterdir()] == [door.name], door)
        said = subprocess.run([str(door), "-I", "-c", "import os, sys; print(os.path.realpath(sys.prefix), sys.argv[1])",
                               "a b"], capture_output=True, text=True, check=False)
        expect("and runs the venv's python", (said.returncode, said.stdout) == (0, f"{prefix.resolve()} a b\n"), said)
        # The fault of a venv's bin there, and its absence at the door.
        expect("a hook's PATH headed by the venv's bin finds its python, headed by the door none",
               shutil.which("python3", path=str(link / "bin")) is not None
               and shutil.which("python3", path=str(door.parent)) is None)

    # git's own merge of two branches that each turn on a switch and write the package fixtures
    # again: the generators are the fixture's, each run counted.
    package = '''import os, pathlib
root = pathlib.Path(__file__).resolve().parents[2]


def write_fixtures():
    on = sorted(p.name for p in (root / "switches").iterdir())
    for case in ("one", "two"):
        place = root / "deploy/fixtures/manifests/synthetic" / case
        place.mkdir(parents=True, exist_ok=True)
        (place / "config.h").write_text("".join(f"#define {n} 1\\n" for n in on))
        (place / "lib.so").write_bytes(b"\\x7fELF\\xff\\xfe" + ",".join(on).encode())
    (root / "deploy/fixtures/manifests/index.json").write_text("[1, 2]\\n")


if __name__ == "__main__":
    with open(os.environ["FX_RUNS"], "a") as runs:
        runs.write("wz_package\\n")
    write_fixtures()
'''
    config = '''import os, pathlib, sys
sys.path.insert(0, str(pathlib.Path(__file__).parent))
import wz_package
root = pathlib.Path(__file__).resolve().parents[2]
with open(os.environ["FX_RUNS"], "a") as runs:
    runs.write("wz_config\\n")
(root / "gen").mkdir(exist_ok=True)
(root / "gen/kconfig.out").write_text("".join(sorted(p.name + "\\n" for p in (root / "kconfig").iterdir())))
wz_package.write_fixtures()
'''
    with Fixture() as fx, in_scratch("fixtures") as held:
        runs = pathlib.Path(held, "runs")
        env = {**clean_env(), **FIXTURE_COMMIT_ENV, "FX_RUNS": str(runs), "PYTHONDONTWRITEBYTECODE": "1"}
        derived = [f"{FIXTURES}/synthetic/{c}/{n}" for c in ("one", "two") for n in ("config.h", "lib.so")]

        def commit(files: dict[str, str]) -> str:
            """A commit of `files` with what the fixture's wz_config.py writes for them, as a branch
            that turns a switch on commits it."""
            for name, text in files.items():
                (fx.root / name).parent.mkdir(parents=True, exist_ok=True)
                (fx.root / name).write_text(text, encoding="utf-8")
            subprocess.run([sys.executable, str(fx.root / WZ_CONFIG)], cwd=fx.root, env=env, check=True)
            git(fx.root, "add", "-A")
            return fx.commit({})

        def branches(ours: str, theirs: str, kconfig: bool, also: dict[str, str] | None = None) -> str:
            """Ours checked out and theirs committed, each a switch of its own on, and with `kconfig` a
            file only wz_config.py writes moved by both, from a start that holds `also` too; theirs'
            commit."""
            start = commit({".gitattributes": f"{FIXTURES}/synthetic/** -text merge={DRIVER}\n"
                                              f"{FIXTURES}/index.json merge={DRIVER}\ngen/kconfig.out merge={DRIVER}\n",
                            WZ_PACKAGE: package, WZ_CONFIG: config, "switches/base": "", "kconfig/k0": "",
                            **(also or {})})
            other = commit({f"switches/{theirs}": "", **({f"kconfig/{theirs}": ""} if kconfig else {})})
            git(fx.root, "reset", "-q", "--hard", start)
            commit({f"switches/{ours}": "", **({f"kconfig/{ours}": ""} if kconfig else {})})
            return other

        def merged(other: str) -> tuple[int, list[str], list[str]]:
            runs.unlink(missing_ok=True)
            done = subprocess.run(["git", "-c", "core.hooksPath=/dev/null", "merge", "-q", "--no-edit", other],
                                  cwd=fx.root, env=env, capture_output=True, check=False)
            left = git(fx.root, "diff", "--name-only", "--diff-filter=U").decode().split()
            ran = runs.read_text(encoding="utf-8").split() if runs.is_file() else []
            return done.returncode, left, ran

        other = branches("sb", "sa", kconfig=False)
        status, left, ran = merged(other)
        git(fx.root, "merge", "--abort")
        # Red unless two branches that each write the fixtures again meet in them as a conflict
        # where no driver merges them: the case this merge is for.
        expect("with no driver registered the fixtures two switches wrote again conflict",
               status != 0 and set(derived) <= set(left), (status, left))
        git(fx.root, "config", f"merge.{DRIVER}.driver",
            f"{shlex.quote(sys.executable)} {shlex.quote(str(ROOT / 'scripts/lib/derived_merge.py'))} "
            "--merge %O %A %B %P --marker-size=%L")
        status, left, ran = merged(other)
        subprocess.run([sys.executable, str(fx.root / WZ_PACKAGE)], cwd=fx.root,
                       env={**env, "FX_RUNS": str(pathlib.Path(held, "again"))}, check=True)
        again = git(fx.root, "status", "--porcelain").decode()
        # Red if the driver leaves the fixtures to git's text merge, writes them other than the
        # merged tree's generator, or runs it once for each fixture.
        expect("the fixtures merge as the merged tree's wz_package.py writes them, with one run of it",
               status == 0 and left == [] and again == "" and ran == ["wz_package"], (status, left, again, ran))
        kept = [json.loads(p.read_text(encoding="utf-8"))["tree"] for p in (fx.root / ".git" / KEPT).glob("*/merged.json")]
        own = [subprocess.run(["git", "-C", str(fx.root), "cat-file", "-e", t], env=clean_env(), capture_output=True,
                              check=False).returncode == 0 for t in kept]
        beside = [(p.parent / "objects" / t[:2] / t[2:]).is_file()
                  for t, p in zip(kept, (fx.root / ".git" / KEPT).glob("*/merged.json"))]
        # Red if the merged tree the driver asks git for lands in the repository's object store.
        expect("the merged tree a driver asks for is kept with its entry, not in the repository's objects",
               len(kept) == 1 and own == [False] and beside == [True], (kept, own, beside))
        other = branches("sd", "sc", kconfig=True)
        # The driver as a clone registers it, each start of it in a nested merge told of in a file.
        nested = pathlib.Path(held, "nested")
        command = git(fx.root, "config", f"merge.{DRIVER}.driver").decode().strip()
        git(fx.root, "config", f"merge.{DRIVER}.driver",
            f'if [ -n "${NESTED}" ]; then echo %P >>{shlex.quote(str(nested))}; fi; {command}')
        status, left, ran = merged(other)
        named = nested.read_text(encoding="utf-8").split() if nested.is_file() else []
        git(fx.root, "config", f"merge.{DRIVER}.driver", command)
        subprocess.run([sys.executable, str(fx.root / WZ_CONFIG)], cwd=fx.root,
                       env={**env, "FX_RUNS": str(pathlib.Path(held, "again"))}, check=True)
        again = git(fx.root, "status", "--porcelain").decode()
        kept = sorted(p.name for p in (fx.root / ".git" / KEPT).iterdir())
        expect("the merge the driver asked for starts this driver for no path", named == [], named)
        # Red if a merge that needs wz_config.py runs wz_package.py again after it, or keeps the
        # derivations of an earlier merge beside its own.
        expect("a merge that needs both generators runs wz_config.py once, which writes the fixtures",
               status == 0 and left == [] and again == "" and ran == ["wz_config"] and len(kept) == 1,
               (status, left, again, ran, kept))
        # A merged tree whose generator imports the pinned kconfiglib and looks for it nowhere else, as a
        # tree does that is older than the hooks' entry of the tool, on a machine that holds that entry
        # alone: the landing queue's integrator.
        home = pathlib.Path(held, "home")
        site = home / "hooks-tool" / "9.1" / "lib" / "python3.x" / "site-packages"
        site.mkdir(parents=True)
        (site / "kconfiglib.py").write_text("", encoding="utf-8")
        places = "".join(f"[platform.{BX_PLATFORM}.tools.{name}]\nversion_file = \"pin.txt\"\n"
                         f"version_pattern = 'k==([0-9.]+)'\nprefix_link = \"~/{place}/{{version}}\"\n"
                         for name, place in ((KCONFIG_TOOL, "runs-tool"), (KCONFIG_HOOK_TOOL, "hooks-tool")))
        package = "import kconfiglib\n" + package
        env["HOME"] = str(home)
        for what, pin, on, derives in (("finds the hooks' kconfiglib", "9.1", ("sf", "se"), True),
                                       ("is given no other version than its own pin", "9.2", ("sh", "sg"), False)):
            git(fx.root, "reset", "-q", "--hard")
            env["PYTHONPATH"] = str(site)
            other = branches(*on, kconfig=False, also={"pin.txt": f"k=={pin}\n", BX_TOML: places})
            del env["PYTHONPATH"]
            status, left, ran = merged(other)
            expect(f"a merged tree's generator {what}", (status == 0 and left == [] and ran == ["wz_package"])
                   if derives else (status != 0 and set(derived) <= set(left)), (status, left, ran))
    # Scratch directories: a run a signal ends takes its own away, and the next run takes away the
    # ones a run left that no `finally` ended, and none of a live run.
    expect("every scratch directory lies under one parent of the system's temporary directory",
           scratch_parent().parent == pathlib.Path(tempfile.gettempdir())
           and scratch_parent().name.startswith(SCRATCH_PARENT), scratch_parent())
    if os.name != "nt":
        with in_scratch("selftest") as held:
            parent = held / "parent"

            def run_held(code: str) -> tuple[subprocess.Popen[str], pathlib.Path]:
                child = subprocess.Popen(
                    [sys.executable, "-I", "-c",
                     f"import sys, time\nsys.path.insert(0, {str(pathlib.Path(__file__).resolve().parent)!r})\n"
                     f"import derived_merge as d\n{code}"
                     f"with d.in_scratch('child', d.pathlib.Path({str(parent)!r})) as made:\n"
                     "    print(made, flush=True)\n    time.sleep(60)\n"],
                    stdout=subprocess.PIPE, text=True)
                assert child.stdout is not None
                return child, pathlib.Path(child.stdout.readline().strip())

            ended, made = run_held("d._exit_on_signals()\n")
            existed = made.is_dir()
            ended.send_signal(signal.SIGTERM)
            status = ended.wait(timeout=30)
            # Red if a SIGTERM ends the run without its `finally` (`_exit_on_signals` not asked).
            expect("a run SIGTERM ends takes its scratch directory away", existed and not made.exists()
                   and status == 128 + signal.SIGTERM, (existed, made.exists(), status))
            killed, left = run_held("")
            killed.send_signal(signal.SIGKILL)
            killed.wait(timeout=30)
            for child in (ended, killed):
                assert child.stdout is not None
                child.stdout.close()
            expect("CONTROL: a run SIGKILL ends leaves its scratch directory", left.is_dir(), left)
            mine = scratch_dir("live", parent)
            stranger = parent / "named-by-no-run"
            stranger.mkdir()
            start = _process_start(os.getpid())
            earlier = parent / f"{os.getpid()}-{int(start) + 1 if start else 'x'}-earlier"
            earlier.mkdir()
            gone = sweep_scratch(parent)
            # Red if the sweep passes over a directory whose process is gone.
            expect("the next run takes away the directory a dead run left", not left.exists(), gone)
            # Red if the sweep takes a live run's directory, or one no run's name gives.
            expect("a live run's scratch directory is kept", mine.is_dir() and stranger.is_dir(), gone)
            if start:
                # Red if a pid is read as the same run whatever process now has it.
                expect("a directory of an earlier process with this pid is taken away", not earlier.exists(),
                       gone)
    if not _rustfmt_case(expect):
        print("derived_merge selftest: rustfmt is not on PATH: the cases of the real rustfmt did not run")
    if not _cargo_case(expect):
        print("derived_merge selftest: cargo is not on PATH: the cases of the real cargo did not run")
    print("derived_merge selftest: replay: " + ", ".join(f"{replayed.counts[v]} {v}" for v in VERDICTS))
    print(f"derived_merge selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--merge", nargs=4, type=pathlib.Path, metavar=("O", "A", "B", "P"),
                      help="the ancestor's, our and their copy, and the path")
    parser.add_argument("--marker-size", type=int, default=MARKER_SIZE, metavar="N",
                        help="the size of the conflict markers git asks the merge for (%%L)")
    args = parser.parse_args(argv)
    _exit_on_signals()
    if args.selftest:
        return selftest()
    if args.merge:
        base, ours, theirs, path = args.merge
        try:
            host = GitHost(marker_size=args.marker_size)
        except Refused as err:
            print(f"derived_merge: FAIL {path.as_posix()}: {err}", file=sys.stderr)
            return 1
        if host.nested():
            host.note_asked(path.as_posix())
        return merge_files(base, ours, theirs, path.as_posix(), host)
    findings = check()
    for line in findings:
        print(f"derived_merge: FAIL {line}")
    if findings:
        return 1
    print("derived_merge: PASS -- .gitattributes and [land.merge.derived] name every derived file, the landing "
          "derives the generated files from what their generator reads, and the "
          "integrator is given every tool the generators fail without")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
