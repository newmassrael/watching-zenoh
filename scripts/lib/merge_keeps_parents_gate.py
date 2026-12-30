#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4392 (no register item) -- a merge carries its parents' work and its conflict resolution, and
nothing else (pre-push gate 0m, and Check 17 of the commit hook).

The citation is the round that moved every landing onto the queue (`bx --land`), whose
integrator merges each item onto main; the register item of this gate lives in the operator's
notes, which have no store id.

## The defect

A merge of main into an integration branch was resolved by taking the branch's side of regions
git had merged cleanly: five landed commits of `scripts/run-ci.sh` and part of about twenty-five
crate commits were gone from the tree the next landing carried, and no gate saw it. git records a
merge as a tree and its parents, and nothing in it says the tree holds what the parents brought: a
resolution that drops a side's change is a commit like any other (an "evil merge").

## The rule

A merge M of parents P1 and P2 is compared with git's own merge of the same parents, made again
(`git merge-tree --write-tree P1 P2`, the tree `git show --remerge-diff` compares with): the
re-merge R holds every change either side made that git could merge, and conflict markers where it
could not. Then:

  * a file git merged cleanly is, in M, what it is in R; any other content dropped, changed or
    added something no conflict asked for;
  * in a file with conflict markers, M differs from R only inside the marked regions, whose
    replacement is the resolution;
  * a file whose conflict is not of lines (modified on one side and removed on the other, a
    rename against a rename, a binary) is the resolution as a whole;
  * a file the landing derives (`derived_merge.landing_derived`, read from this checkout's
    bx.toml) is not compared: every landing writes it again, whole and from other files alone, so
    no side of it a merge kept or dropped is in what lands. A derive output that keeps what it
    held (the store, a test record, an ABI register) is not one, and is compared like any file.

R is made as `git merge` makes it, so a merge driver `.gitattributes` names (`merge=wz-derived`,
`wz-row-table`, `wz-ratchet-table`) does in R what it did in M: the re-merge runs with a git
directory of its own whose HEAD is P1 (refs and config are the clone's, through `GIT_COMMON_DIR`),
the attributes of P1's tree (`--attr-source`), and `GITHEAD_<P2>` in its environment, which is how
a driver learns the one commit merged. It reads the clone's objects and writes its own (R, the
tree of the attributes, what a driver writes) to a directory of this process's
(`git_tree.scratch_objects`), removed when the verdict is made: the gate runs on every merge a
push carries, and a tree nothing names would stay in the clone until a prune.

R is the same in every clone, the landing queue's integrator's among them, so a range that passes
here passes where the queue judges it. What else of a clone shapes a merge is pinned:

  * the drivers `[land.merge.<name>]` of this checkout's bx.toml declares are registered and
    named for their paths after P1's own attributes, as the integrator's `info/attributes` names
    them over every tree it merges; a merge made before a driver existed is judged with it, so a
    conflict the driver resolves is no conflict, and an edit there is an adaptation;
  * the conflict style is git's default (`merge`), whose regions hold only the lines the two
    sides do not agree on: `diff3` and `zdiff3` regions also hold lines both sides carry alike,
    and an edit of those is an adaptation too; the diff algorithm is merge-ort's own
    (`histogram`), which sets where the regions fall.

Both are set through the environment's configuration (`GIT_CONFIG_COUNT`), which outranks the
clone's files and reaches the drivers' own `git merge-file`. A file the driver derives
from the merged tree (a `Cargo.lock`, a file `wz_config.py` generates) is then, in R, what the
driver wrote, and a merge that carries it passes; a merge that carries git's text merge of it
instead is refused like any other change. The drivers are the ones the clone registers (`git
config merge.<name>.driver`), run from this checkout, as `git merge` runs them; a refused path whose
driver the clone does not register says so, and the refusal shows what the drivers printed.

Both parents are held at once: a dropped hunk of either side is a difference from R. The policy
that follows (`COMMIT_FORMAT.md`, 3b): a merge carries no change but its conflict resolution, and
a fix the merged tree needs (a generic one side's new caller lacks) is a commit of its own after
the merge.

A merge is a commit, so what it carries never changes, and a range does not make again a merge that
an earlier range of this clone was held to by the same rule: the clone's `KEPT_MERGES` names each
merge that passed, under the digest of this program, the drivers declared, each one's program and the files
not compared (`rule_of`). A driver that drops a line drops it in the merge and in the re-merge alike, so a
pass says as much as the driver it was made with, and a later one is asked again (2026-12-24: a branch's
older lock driver passed two merges here that main's refused on the candidate). What a driver's program
imports is not in the digest. A refusal is
never kept, nor a pass where a driver refused a path (`REFUSED_WORD`), since that can be a tool this
machine lacks. --check reads every merge again.

A refusal names the file, the lines of R the merge does not keep, and the commits of each parent
since the merge base that brought those lines. A merge of more than two parents is not judged,
and says so.

## A merge being committed

Refused where it is pushed, a merge has to be made again with all that was built on it. `--pending`
gives the same judgment (`judge`) where the merge is made: the commit hook asks it of the tree of the
index, whose parents are HEAD and MERGE_HEAD, and the refusal says how to commit the resolution
alone and the rest after it with nothing written again. An amended merge names no MERGE_HEAD to the
hook, and a merge git concludes by itself runs no such hook, so where HEAD is a merge the commit
after it asks the same of HEAD.

## Interface

    judge(root, merge) -> Verdict                    one merge, against its re-merge
    merges(root, rev_range) -> [sha]                 the merges of a range, oldest first

  python3 scripts/lib/merge_keeps_parents_gate.py --range <base>..<tip>
  python3 scripts/lib/merge_keeps_parents_gate.py --pending <tree>
                                                               the merge a commit of <tree> concludes, or
                                                               HEAD where it is one
  python3 scripts/lib/merge_keeps_parents_gate.py --check      the last CHECKED merges of
                                                               origin/main, each judged and timed
  python3 scripts/lib/merge_keeps_parents_gate.py --selftest

Exit codes: 0 no merge carries a change outside its resolution; 1 one does; 2 usage or git
failed.
"""

from __future__ import annotations

import contextlib
import hashlib
import io
import os
import re
import shlex
import signal
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from pathlib import Path
from typing import TypeVar

sys.path.insert(0, str(Path(__file__).resolve().parent))

from derived_merge import landing_derived  # noqa: E402
from git_tree import (  # noqa: E402
    FIXTURE_COMMIT_ENV,
    Fixture,
    GitError,
    common_dir_of,
    git,
    links_beside,
    repo_env,
    scratch_objects,
    top_of,
)
from decl_toml import read_decl_toml  # noqa: E402

T = TypeVar("T")

EXIT_OK, EXIT_FAIL, EXIT_USAGE = 0, 1, 2
REPO_ROOT = Path(__file__).resolve().parents[2]
#: How many commits a finding names for one parent, and how many it reads to find them.
COMMITS_SHOWN = 8
COMMITS_READ = 200
#: How many lines of a finding are shown.
LINES_SHOWN = 6
#: How many of origin/main's merges `--check` judges.
CHECKED = 20
#: The file of the clone's common git directory that names the merges a range was held to (`keep`), one
#: `<rule_of> <sha>` a line.
KEPT_MERGES = "wz-merges-held"
#: A program of the checkout a merge driver's command runs.
DRIVER_PROGRAM = re.compile(r"\bscripts/[\w./-]+")
#: What a driver of this repository says where it refuses a path.
REFUSED_WORD = re.compile(r"\bFAIL\b")
HUNK = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
#: A conflict marker opening or closing a region, its run of characters caught: git writes an inner
#: conflict (one inside a recursive merge's virtual base) with a longer run than the region around
#: it, and the two close apart.
OPEN = re.compile(r"^(<{7,})( |$)")
CLOSE = re.compile(r"^(>{7,})( |$)")
#: The values of the `merge` attribute that name no driver of the clone's: git's own merges, and
#: what check-attr says of a path that sets the attribute without a value, unsets it or says nothing.
BUILTIN_MERGES = frozenset({"set", "unset", "unspecified", "text", "binary", "union"})
#: The configuration every re-merge runs under, whatever the clone sets (the module's docstring).
PINNED_CONFIG = (("merge.conflictStyle", "merge"), ("diff.algorithm", "histogram"))
#: The landing queue's merge drivers, in bx.toml.
BX_TOML = "bx.toml"
#: The prefix of the name a driver of `[land.merge.<name>]` is registered under for a re-merge.
LAND_DRIVER_PREFIX = "wz-land-"
LAND_HEADER = re.compile(r"^\[land\.merge\.([A-Za-z0-9_-]+)\]$", re.M)
#: How long a session ended past its seconds is given to end of itself once asked (end_group).
END_GRACE = 2.0
POLICY = ("A merge carries its conflict resolution and nothing else; a fix the merged tree needs is "
          "a commit of its own right after the merge, with its own subject.")


def pending_fix_lines(v: Verdict) -> list[str]:
    """How to commit a refused merge that is not committed yet: each file git merged put back as git's
    merge has it, the merge committed, and what was staged brought back as the next commit. The merge
    command is told the commit merged as `git merge` tells a driver."""
    p2 = v.parents[1]
    of = {kind: " ".join(shlex.quote(f.path) for f in v.findings if f.kind == kind)
          for kind in ("clean", "removed", "added", "conflicted")}
    again = f'"$(GITHEAD_{p2}={p2} git merge-tree --write-tree --no-messages HEAD {p2} | head -n 1)"'
    out = ["commit the conflict resolution alone; what else the merged tree needs is the next commit:"]
    if of["clean"] or of["removed"]:
        out.append(f"    git checkout {again} -- {' '.join(filter(None, (of['clean'], of['removed'])))}")
    if of["added"]:
        out.append(f"    git rm -q --cached -- {of['added']}")
    if of["conflicted"]:
        out.append("    # by hand, outside the conflict regions: each dropped line back, each added one out")
        out.append(f"    git add -- {of['conflicted']}")
    out.append("    git commit    # the merge")
    kept = " ".join(filter(None, (of["clean"], of["added"], of["conflicted"])))
    if kept:
        out.append(f"    git checkout {v.pending} -- {kept}")
    if of["removed"]:
        out.append(f"    git rm -q -- {of['removed']}")
    out.append("    git commit    # the rest, with a subject of its own")
    return out


def fix_lines(v: Verdict) -> list[str]:
    """How to repair a refused merge: made again, then its adaptation as a commit of its own.
    `git reset --soft` keeps the refused tree, so it repairs nothing."""
    if v.pending:
        return pending_fix_lines(v)
    p1, p2, m = v.parents[0][:12], v.parents[1][:12], v.merge[:12]
    files = " ".join(f.path for f in v.findings)
    return [f"to repair {m}: merge again and resolve only the conflicts, then commit what else the "
            "merged tree needs on top:",
            f"    git switch -c <branch> {p1} && git merge {p2}    (resolve the conflicts; commit)",
            f"    git checkout {m} -- {files}",
            "    git commit    (the adaptation, with a subject of its own; review that it drops nothing)",
            "  and rebuild what was on top of the merge onto the new one; git reset --soft keeps the "
            "refused tree and repairs nothing"]


@dataclass
class Finding:
    """A file whose content in the merge is not the re-merge's outside a conflict region."""

    path: str
    #: what it is: "clean" (git merged it), "conflicted" (outside the marked regions), "added" or
    #: "removed" (the path itself)
    kind: str
    #: lines of the re-merge the merge does not keep, and lines the merge holds the re-merge lacks
    dropped: list[str] = field(default_factory=list)
    added: list[str] = field(default_factory=list)
    #: "parent N: <sha> <subject> [Change-Id]" of the commits that brought the dropped lines
    commits: list[str] = field(default_factory=list)
    #: the merge driver P1's attributes name for the path that this clone does not register, so
    #: the re-merge gave it git's text merge
    undriven: str | None = None


@dataclass
class Verdict:
    merge: str
    parents: list[str]
    #: the re-merge's tree, whose objects last as long as the `scratch_objects` scope it was made in
    remerge: str | None = None
    findings: list[Finding] = field(default_factory=list)
    #: the files that differ from the re-merge and were not compared: the landing derives them
    derived: list[str] = field(default_factory=list)
    #: why the merge was not judged, when it was not
    unjudged: str | None = None
    #: the tree of a merge that is not committed yet, whose `merge` lasts as long as its judgment
    pending: str = ""
    seconds: float = 0.0
    #: what the re-merge's drivers printed
    said: list[str] = field(default_factory=list)


def _out(root: Path, *args: str) -> str:
    return git(root, *args).decode("utf-8", "replace")


#: The landing queue's merge drivers: each `[land.merge.<name>]`'s paths and its driver's command.
LandMerges = dict[str, tuple[tuple[str, ...], str]]


def land_merges(bx_text: str) -> LandMerges:
    """Each `[land.merge.<name>]` of a bx.toml text, its paths and its driver's command;
    ValueError where one does not read as a list of paths and a command."""
    out: LandMerges = {}
    for head in LAND_HEADER.finditer(bx_text):
        name = head.group(1)
        section = re.search(rf"(?ms)^\[land\.merge\.{re.escape(name)}\]$.*?(?=^\[|\Z)", bx_text[head.start():])
        decl = read_decl_toml(section.group(0) if section else "").get("land", {}).get("merge", {}).get(name, {})
        paths, driver = decl.get("paths"), decl.get("driver")
        if not isinstance(paths, list) or not all(isinstance(p, str) and p for p in paths):
            raise ValueError(f"[land.merge.{name}] paths is no list of paths")
        if not isinstance(driver, str) or not driver:
            raise ValueError(f"[land.merge.{name}] declares no driver")
        out[name] = (tuple(paths), driver)
    return out


def _checkout_declares(root: Path, read: Callable[[str], T]) -> T:
    """What `read` reads of bx.toml of `root`'s checkout, of an empty text where it has none."""
    top = top_of(root)
    try:
        text = (top / BX_TOML).read_text(encoding="utf-8")
    except FileNotFoundError:
        text = ""
    try:
        return read(text)
    except ValueError as err:
        raise GitError(f"{top / BX_TOML}: {err}") from err


def checkout_land_merges(root: Path) -> LandMerges:
    """The landing queue's drivers bx.toml of `root`'s checkout declares; none where it has none."""
    return _checkout_declares(root, land_merges)


def pinned_config(env: dict[str, str], land: LandMerges) -> dict[str, str]:
    """`env` with PINNED_CONFIG and the registration of each driver of `land` added to the
    environment's configuration, after what it held, so they outrank it and every file."""
    pairs = [*PINNED_CONFIG,
             *((f"merge.{LAND_DRIVER_PREFIX}{name}.driver", driver) for name, (_, driver) in sorted(land.items()))]
    held = env.get("GIT_CONFIG_COUNT", "")
    count = int(held) if held.isdigit() else 0
    out = dict(env)
    for n, (key, value) in enumerate(pairs, count):
        out[f"GIT_CONFIG_KEY_{n}"] = key
        out[f"GIT_CONFIG_VALUE_{n}"] = value
    out["GIT_CONFIG_COUNT"] = str(count + len(pairs))
    return out


@contextlib.contextmanager
def as_git_merge(root: Path, p1: str, p2: str, land: LandMerges) -> Iterator[dict[str, str]]:
    """The environment `git merge p2` gives its drivers in a checkout at `p1`: a git directory
    holding only a HEAD at `p1`, whose objects, refs and config are the clone's (`GIT_COMMON_DIR`),
    a work tree of links to this checkout's files (links_beside), where the drivers' programs are, and
    `GITHEAD_<p2>`; under the configuration every clone re-merges with (pinned_config). The
    re-merge runs in that work tree, where git writes the three files it hands a driver
    (`.merge_file_XXXXXX`): a re-merge killed while a driver runs leaves them in the scope's
    directory, which goes with the scope, and never in the checkout, whose HEAD, index and files
    are not touched. The objects it writes go to the scope's directory (scratch_objects)."""
    top = top_of(root)
    common = str(common_dir_of(root))
    with scratch_objects(root), tempfile.TemporaryDirectory(prefix="wz-remerge-") as scratch:
        gitdir, tree = Path(scratch, "git"), Path(scratch, "tree")
        gitdir.mkdir()
        (gitdir / "HEAD").write_text(p1 + "\n", encoding="ascii")
        links_beside(top, tree)
        yield pinned_config({**repo_env(root), "GIT_DIR": str(gitdir), "GIT_COMMON_DIR": common,
                             "GIT_WORK_TREE": str(tree), f"GITHEAD_{p2}": p2}, land)


class TookTooLong(GitError):
    """A command was ended, with all it started, past the seconds it was given."""


def end_group(run: subprocess.Popen) -> None:
    """End a process that leads a session of its own, and everything it started there: asked
    first (SIGTERM), so git removes the files it hands a driver and a re-merge the scope it made,
    then killed, with whatever of the session still runs, past END_GRACE seconds."""
    with contextlib.suppress(ProcessLookupError):
        os.killpg(run.pid, signal.SIGTERM)
    with contextlib.suppress(subprocess.TimeoutExpired):
        run.wait(timeout=END_GRACE)
    with contextlib.suppress(ProcessLookupError):
        os.killpg(run.pid, signal.SIGKILL)
    run.wait()



def run_within(args: list[str], within: float, cwd: str, env: dict[str, str]) -> subprocess.CompletedProcess:
    """`args` run for at most `within` seconds; TookTooLong past them."""
    with subprocess.Popen(args, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, start_new_session=True) as run:
        try:
            out, err = run.communicate(timeout=within)
        except subprocess.TimeoutExpired:
            raise TookTooLong(f"{' '.join(args[:3])} did not end in {within:.0f} s") from None
        finally:
            if run.poll() is None:
                end_group(run)
    return subprocess.CompletedProcess(args, run.returncode, out, err)


def _run(env: dict[str, str], *args: str, stdin: bytes | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(["git", *args], cwd=env["GIT_WORK_TREE"], input=stdin, capture_output=True,
                          env=env, check=False)


def _ok(env: dict[str, str], *args: str, stdin: bytes | None = None) -> bytes:
    done = _run(env, *args, stdin=stdin)
    if done.returncode != 0:
        raise GitError(f"git {' '.join(args)} failed (rc={done.returncode}): "
                       f"{done.stderr.decode('utf-8', 'replace').strip()}")
    return done.stdout


def attr_source(env: dict[str, str], p1: str, land: LandMerges) -> str:
    """The tree a re-merge reads its attributes from: `p1`'s, its .gitattributes followed by a line
    naming each driver of `land` for each of its paths, so those win where both name a path, as
    the integrator's `info/attributes` does; `p1` itself where `land` is empty. The tree is read
    for its .gitattributes alone, so its other entries are named and not checked (`--missing`): a
    partial clone (`filter: blob:none`) holds no blob of P1's it has not read."""
    if not land:
        return p1
    own = _run(env, "cat-file", "blob", f"{p1}:.gitattributes")
    text = own.stdout if own.returncode == 0 else b""
    if text and not text.endswith(b"\n"):
        text += b"\n"
    text += "".join(f"{path} merge={LAND_DRIVER_PREFIX}{name}\n"
                    for name, (paths, _) in sorted(land.items()) for path in paths).encode("utf-8")
    blob = _ok(env, "hash-object", "-w", "--stdin", stdin=text).strip()
    entries = [e for e in _ok(env, "ls-tree", "-z", f"{p1}^{{tree}}").split(b"\0")
               if e and e.split(b"\t", 1)[1] != b".gitattributes"]
    entries.append(b"100644 blob " + blob + b"\t.gitattributes")
    return _ok(env, "mktree", "-z", "--missing", stdin=b"\0".join(entries) + b"\0").decode("ascii").strip()


def remerge(env: dict[str, str], attrs: str, p1: str, p2: str,
            within: float | None = None) -> tuple[str, set[str], list[str]]:
    """git's merge of `p1` and `p2` made again in `env` (as_git_merge), with the attributes of
    the tree `attrs` (attr_source): its tree, the paths it left in conflict and what its drivers
    printed. TookTooLong where it is given `within` seconds and takes more."""
    args = [f"--attr-source={attrs}", "merge-tree", "--write-tree", "--name-only", "-z", p1, p2]
    done = _run(env, *args) if within is None else run_within(["git", *args], within, env["GIT_WORK_TREE"], env)
    said = [ln for ln in done.stderr.decode("utf-8", "replace").splitlines() if ln.strip()]
    if done.returncode not in (0, 1):
        raise GitError(f"git merge-tree {p1} {p2} failed (rc={done.returncode}): "
                       f"{said[-1] if said else 'no word from git'}")
    words = done.stdout.decode("utf-8", "surrogateescape").split("\0")
    conflicted: set[str] = set()
    for word in words[1:]:
        if not word:
            break
        conflicted.add(word)
    return words[0].strip(), conflicted if done.returncode == 1 else set(), said


def undriven(env: dict[str, str], attrs: str, paths: list[str]) -> dict[str, str]:
    """Each of `paths` whose `merge` attribute in the tree `attrs` names a driver this clone does
    not register (`merge.<name>.driver`), with the name: git merged it as text, here and in a
    `git merge` of this clone, where the clone that made the merge may have run the driver."""
    if not paths:
        return {}
    done = _run(env, "check-attr", f"--source={attrs}", "-z", "--stdin", "merge",
                stdin="\0".join(paths).encode("utf-8", "surrogateescape") + b"\0")
    if done.returncode != 0:
        raise GitError(f"git check-attr merge failed (rc={done.returncode}): "
                       f"{done.stderr.decode('utf-8', 'replace').strip()}")
    words = done.stdout.decode("utf-8", "surrogateescape").split("\0")
    named = {words[i]: words[i + 2] for i in range(0, len(words) - 2, 3)}
    listed = _run(env, "config", "--name-only", "--get-regexp", r"^merge\..*\.driver$")
    registered = {ln[len("merge."):-len(".driver")] for ln in listed.stdout.decode("utf-8", "replace").split()}
    return {path: name for path, name in named.items()
            if name not in BUILTIN_MERGES and name not in registered}


def regions(text: str) -> list[tuple[int, int]]:
    """The 1-based line spans, markers included, of the outermost conflict regions of `text`.

    A region closes at the first closing marker of its opening marker's length. A recursive merge's
    virtual base can hold an inner region cut short (its opening marker and no closing one), and a
    count of every marker would leave the outer region open to the end of the file. The `|||||||`
    and `=======` markers inside a region bound nothing this reads, so whatever their length they
    move no span."""
    out: list[tuple[int, int]] = []
    width, start = 0, 0
    for n, line in enumerate(text.split("\n"), 1):
        if not width:
            opened = OPEN.match(line)
            if opened:
                width, start = len(opened.group(1)), n
            continue
        closed = CLOSE.match(line)
        if closed and len(closed.group(1)) == width:
            out.append((start, n))
            width = 0
    return out


def lost_blocks(remerged: str, merged: str) -> tuple[list[str], list[str]]:
    """What a resolution in a file with conflict markers changed outside them: the file the
    re-merge wrote is its clean blocks with a conflict region between each two, and the merge must
    hold every clean block, whole and in order, with anything at all where each region was. The
    blocks are matched first to last, each at its earliest place after the one before (the first at
    the start, the last at the end), which finds a match whenever there is one. Returns the lines
    of the blocks not held, and the lines of the merge around them that are neither theirs nor a
    side's line of a region."""
    lines, held = remerged.split("\n"), merged.split("\n")
    blocks: list[list[str]] = []
    inside: set[str] = set()
    last = 0
    for start, end in regions(remerged):
        blocks.append(lines[last:start - 1])
        inside.update(lines[start - 1:end])
        last = end
    blocks.append(lines[last:])
    places: dict[str, list[int]] = {}
    for i, line in enumerate(held):
        places.setdefault(line, []).append(i)

    def find(block: list[str], at: int) -> int | None:
        if not block:
            return at
        for i in places.get(block[0], ()):
            if i >= at and held[i:i + len(block)] == block:
                return i
        return None

    dropped: list[str] = []
    added: list[str] = []
    at = 0
    for n, block in enumerate(blocks):
        first, final = n == 0, n == len(blocks) - 1
        if first:
            found = 0 if held[:len(block)] == block else None
        elif final:
            tail = len(held) - len(block)
            found = tail if tail >= at and held[tail:] == block else None
        else:
            found = find(block, at)
        if found is None:
            # The block is not held whole: the lines of it the rest of the merge lacks are lost,
            # and the search goes on after the place a later block is found, or at the end.
            later = len(held)
            for nxt in blocks[n + 1:]:
                spot = find(nxt, at) if nxt else None
                if spot is not None:
                    later = spot
                    break
            span = held[at:later]
            dropped += [ln for ln in block if ln not in span]
            added += [ln for ln in span if ln not in block and ln not in inside]
            at = later
            continue
        at = found + len(block)
    return dropped, added


def hunks(root: Path, a: str, b: str, path: str) -> list[tuple[int, int, list[str], list[str]]]:
    """(start, length on `a`'s side, lines removed, lines added) of each hunk of `git diff -U0`."""
    text = _out(root, "diff", "-U0", "--no-color", "--no-ext-diff", "--no-renames", "--minimal",
                a, b, "--", path)
    out: list[tuple[int, int, list[str], list[str]]] = []
    for line in text.split("\n"):
        m = HUNK.match(line)
        if m:
            out.append((int(m[1]), 1 if m[2] is None else int(m[2]), [], []))
        elif out and line.startswith("-") and not line.startswith("--- "):
            out[-1][2].append(line[1:])
        elif out and line.startswith("+") and not line.startswith("+++ "):
            out[-1][3].append(line[1:])
    return out


def _blob(root: Path, rev: str, path: str) -> str | None:
    try:
        return _out(root, "cat-file", "blob", f"{rev}:{path}")
    except GitError:
        return None


def _bringers(root: Path, parents: list[str], bases: list[str], path: str, lines: set[str]) -> list[str]:
    """The commits of each parent since the bases whose own change to `path` added one of
    `lines`, newest first."""
    out: list[str] = []
    wanted = {ln for ln in lines if ln.strip()}
    fmt = "%H%x09%h %s%x09%(trailers:key=Change-Id,valueonly,separator=%x20)"
    for k, parent in enumerate(parents):
        found = 0
        log = _out(root, "log", f"--max-count={COMMITS_READ}", "--no-merges", f"--format={fmt}", parent,
                   *[f"^{b}" for b in bases], "--", path)
        for row in log.splitlines():
            sha, head, cid = (row.split("\t") + ["", ""])[:3]
            added = {ln[1:] for ln in _out(root, "show", "-U0", "--format=", "--no-color", sha, "--", path).split("\n")
                     if ln.startswith("+") and not ln.startswith("+++ ")}
            if wanted & added:
                out.append(f"parent {k + 1}: {head}" + (f" [{cid.strip()}]" if cid.strip() else ""))
                found += 1
                if found == COMMITS_SHOWN:
                    break
    return out


def judge(root: Path, merge: str, clock: Callable[[], float] = time.monotonic,
          land: LandMerges | None = None, derived: frozenset[str] | None = None) -> Verdict:
    """One merge against its re-merge, with the drivers `land` declares, the files `derived` that
    the landing derives not compared (each the checkout's bx.toml's where it is None)."""
    started = clock()
    parents = _out(root, "rev-list", "--parents", "-n", "1", merge).split()[1:]
    verdict = Verdict(merge, parents)
    if len(parents) != 2:
        verdict.unjudged = (f"a merge of {len(parents)} parents; git re-merges two"
                            if len(parents) > 2 else "not a merge")
        return verdict
    if land is None:
        land = checkout_land_merges(root)
    if derived is None:
        derived = _checkout_declares(root, landing_derived)
    bases = _out(root, "merge-base", "--all", *parents).split()
    # The re-merge's objects are read until the verdict is made and are gone after it, unless the
    # caller holds a scope of its own: a re-merge is made to be compared, and nothing names it.
    with scratch_objects(root):
        with as_git_merge(root, *parents, land) as env:
            attrs = attr_source(env, parents[0], land)
            tree, conflicted, verdict.said = remerge(env, attrs, *parents)
            changed = [p for p in _out(root, "diff", "--name-only", "-z", "--no-renames", tree, merge).split("\0") if p]
            verdict.derived = [p for p in changed if p in derived]
            paths = [p for p in changed if p not in derived]
            textual = undriven(env, attrs, paths)
        verdict.remerge = tree
        for path in paths:
            theirs, ours = _blob(root, tree, path), _blob(root, merge, path)
            if path in conflicted:
                if theirs is None or ours is None or not regions(theirs):
                    continue
                dropped, added = lost_blocks(theirs, ours)
                if not dropped and not added:
                    continue
                finding = Finding(path, "conflicted")
                outside = [(0, 0, dropped, added)]
            elif theirs is None or ours is None:
                kind = "added" if theirs is None else "removed"
                finding = Finding(path, kind)
                outside = [(1, 0, (theirs or "").split("\n"), [])] if theirs is not None else []
            else:
                finding = Finding(path, "clean")
                outside = hunks(root, tree, merge, path)
                if not outside:
                    # A mode, not the lines.
                    finding.added.append("(the file's mode)")
            for _, _, minus, plus in outside:
                finding.dropped += minus
                finding.added += plus
            if finding.dropped:
                finding.commits = _bringers(root, parents, bases, path, set(finding.dropped))
            finding.undriven = textual.get(path)
            verdict.findings.append(finding)
    verdict.seconds = clock() - started
    return verdict


def merges(root: Path, rev_range: str) -> list[str]:
    return _out(root, "rev-list", "--merges", "--reverse", rev_range).split()


def _shown(lines: list[str]) -> str:
    head = "; ".join(ln.strip()[:60] for ln in lines[:LINES_SHOWN])
    return head + (f"; and {len(lines) - LINES_SHOWN} more" if len(lines) > LINES_SHOWN else "")


def refusal_lines(v: Verdict) -> list[str]:
    out: list[str] = []
    for f in v.findings:
        where = {"clean": "a file git merged without conflict",
                 "conflicted": "outside the conflict regions of the file",
                 "added": "a file git's merge does not have",
                 "removed": "a file git's merge keeps"}[f.kind]
        name = "the merge being committed" if v.pending else f"merge {v.merge[:12]}"
        out.append(f"{name} of {v.parents[0][:12]} and {v.parents[1][:12]}: {f.path}: "
                   f"{where}: it drops {len(f.dropped)} and adds {len(f.added)} line(s) against the "
                   f"re-merge {str(v.remerge)[:12]}")
        if f.dropped:
            out.append(f"    dropped: {_shown(f.dropped)}")
        if f.added:
            out.append(f"    added:   {_shown(f.added)}")
        for c in f.commits:
            out.append(f"    brought by {c}")
        if f.undriven:
            out.append(f"    the re-merge gave it git's text merge: its attributes name the merge driver "
                       f"{f.undriven}, which this clone does not register (git config merge.{f.undriven}.driver)")
    if v.findings:
        # A path a driver refused has git's text merge in the re-merge: its words first.
        for line in sorted(v.said, key=lambda ln: REFUSED_WORD.search(ln) is None)[:LINES_SHOWN]:
            out.append(f"    the re-merge's drivers said: {line.strip()}")
        if len(v.said) > LINES_SHOWN:
            out.append(f"    the re-merge's drivers said {len(v.said) - LINES_SHOWN} more line(s)")
        out += fix_lines(v)
    return out


def rule_of(root: Path, land: LandMerges, derived: frozenset[str]) -> str:
    """The digest of what a merge is held to: this program and the git reads under it, the drivers
    declared, their programs in `root`'s checkout and the files not compared."""
    digest = hashlib.sha256(repr((sorted(land.items()), sorted(derived))).encode("utf-8"))
    top = top_of(root)
    programs = sorted({top / p for _, driver in land.values() for p in DRIVER_PROGRAM.findall(driver)})
    for source in (Path(__file__).resolve(), Path(__file__).resolve().with_name("git_tree.py"), *programs):
        digest.update(source.read_bytes() if source.is_file() else b"")
    return digest.hexdigest()[:32]


def held_before(store: Path, rule: str) -> set[str]:
    """The merges `store` names as held to `rule` (`keep`)."""
    try:
        lines = store.read_text(encoding="ascii", errors="replace").splitlines()
    except OSError:
        return set()
    return {merge for by, _, merge in (line.partition(" ") for line in lines) if by == rule}


def keep(store: Path, rule: str, verdict: Verdict) -> None:
    """Name the verdict's merge in `store` where it passed and the re-merge is what any machine makes.
    Ended before another merge is read, so a range cut short has kept what it read."""
    if verdict.findings or verdict.unjudged or any(REFUSED_WORD.search(line) for line in verdict.said):
        return
    try:
        with store.open("a", encoding="ascii") as out:
            out.write(f"{rule} {verdict.merge}\n")
    except OSError as err:
        print(f"  merge gate: {verdict.merge[:12]} passed and is not kept: {err}", file=sys.stderr)


def run_range(root: Path, rev_range: str, clock: Callable[[], float] = time.monotonic) -> int:
    return run_merges(root, lambda: merges(root, rev_range), rev_range, clock)


def judge_pending(root: Path, tree: str, heads: list[str], clock: Callable[[], float] = time.monotonic) -> Verdict:
    """The merge of HEAD and `heads` a commit of `tree` would make, judged as that commit, which no
    ref names and which goes with the judgment."""
    with scratch_objects(root):
        parents = [word for head in ("HEAD", *heads) for word in ("-p", head)]
        # Its author and dates are read by nothing.
        merge = git(root, "commit-tree", tree, "-m", "pending", *parents, env=FIXTURE_COMMIT_ENV).decode().strip()
        verdict = judge(root, merge, clock)
    verdict.pending = tree
    return verdict


def run_pending(root: Path, tree: str, clock: Callable[[], float] = time.monotonic) -> int:
    """The merge a commit of `tree` concludes in the checkout at `root`, or HEAD where it is a merge."""
    try:
        concluded = Path(root, _out(root, "rev-parse", "--git-path", "MERGE_HEAD").strip())
        if not concluded.is_file():
            head = _out(root, "rev-list", "--parents", "-n", "1", "HEAD").split()
            return run_merges(root, lambda: head[:1] if len(head) > 2 else [], "HEAD", clock)
        verdict = judge_pending(root, tree, concluded.read_text(encoding="ascii").split(), clock)
    except GitError as err:
        print(f"merge gate: {err}", file=sys.stderr)
        return EXIT_USAGE
    if verdict.unjudged:
        print(f"  merge gate: the merge being committed is not judged: {verdict.unjudged}", file=sys.stderr)
    for line in refusal_lines(verdict):
        print(f"  {line}", file=sys.stderr)
    if verdict.findings:
        print(f"merge gate FAIL: the merge being committed carries a change outside its conflict resolution "
              f"({verdict.seconds:.1f} s). {POLICY}", file=sys.stderr)
        return EXIT_FAIL
    return EXIT_OK


def run_merges(root: Path, listed: Callable[[], list[str]], named: str, clock: Callable[[], float]) -> int:
    """The merges `listed` gives, each judged unless this clone held it to the rule before."""
    started = clock()
    verdicts: list[Verdict] = []
    try:
        land = checkout_land_merges(root)
        derived = _checkout_declares(root, landing_derived)
        found = listed()
        store = common_dir_of(root) / KEPT_MERGES
        rule = rule_of(root, land, derived)
        before = held_before(store, rule).intersection(found)
        for merge in found:
            if merge not in before:
                verdicts.append(judge(root, merge, clock, land, derived))
                keep(store, rule, verdicts[-1])
    except GitError as err:
        print(f"merge gate: {err}", file=sys.stderr)
        return EXIT_USAGE
    refused = [v for v in verdicts if v.findings]
    for v in verdicts:
        if v.unjudged:
            print(f"  merge gate: {v.merge[:12]} not judged: {v.unjudged}", file=sys.stderr)
        if v.derived:
            print(f"  merge gate: {v.merge[:12]}: not compared, the landing derives them: {', '.join(v.derived)}")
        for line in refusal_lines(v):
            print(f"  {line}", file=sys.stderr)
    took = clock() - started
    if refused:
        print(f"merge gate FAIL: {len(refused)} of {len(found)} merge(s) of {named} carry a change "
              f"outside their conflict resolution ({took:.1f} s). {POLICY}", file=sys.stderr)
        return EXIT_FAIL
    read = f"; {len(before)} of them held to it before, not made again" if before else ""
    print(f"  merge gate: {len(found)} merge(s) of {named}, each its parents' re-merge and its "
          f"resolution ({took:.1f} s{read})")
    return EXIT_OK


def run_check(root: Path) -> int:
    """The last CHECKED merges of origin/main, each judged and timed: a survey of what the rule
    says of the history the gate came after."""
    try:
        found = _out(root, "rev-list", "--merges", f"--max-count={CHECKED}", "origin/main").split()
    except GitError as err:
        print(f"merge gate: {err}", file=sys.stderr)
        return EXIT_USAGE
    try:
        land = checkout_land_merges(root)
    except GitError as err:
        print(f"merge gate: {err}", file=sys.stderr)
        return EXIT_USAGE
    refused = 0
    for m in found:
        v = judge(root, m, land=land)
        subject = _out(root, "log", "-1", "--format=%s", m).strip()[:60]
        state = "unjudged" if v.unjudged else ("REFUSED" if v.findings else "ok")
        print(f"  {m[:12]} {state:8} {v.seconds:5.1f} s  {subject}")
        for line in refusal_lines(v):
            print(f"      {line}")
        refused += bool(v.findings)
    print(f"merge gate check: {len(found)} merge(s) of origin/main, {refused} refused")
    return EXIT_FAIL if refused else EXIT_OK


#: The header the commit hook gives the check that asks `--pending`, and what is over the section the
#: check reads its place in the history from.
HOOK_CHECK, HOOK_PLACE = "# ─── Check 17:", "# ─── Where this commit stands to a merge "


def pending_arms(expect: Callable[..., None]) -> None:
    """The commit hook's own words, from HOOK_PLACE to the check after HOOK_CHECK, made the hook of a
    fixture repository in which `git merge` and `git commit` are run as an author runs them."""
    hook = (REPO_ROOT / ".githooks/pre-commit").read_text(encoding="utf-8")
    start, asks = hook.find(HOOK_PLACE), hook.find(HOOK_CHECK)
    ends = hook.find("\n# ─── ", asks + 1)
    expect("the commit hook reads where the commit stands to a merge, then asks this gate", 0 <= start < asks < ends,
           (start, asks, ends))
    if not 0 <= start < asks < ends:
        return
    body = [f"line {n}\n" for n in range(1, 21)]

    def text(**lines: str) -> str:
        return "".join(lines.get(f"n{n}", line.rstrip("\n")) + "\n" for n, line in enumerate(body, 1))

    # gen.txt is in.txt's count of lines, its first and its last, which this driver reads of the merged tree; a
    # side alone has another first or last, so no text merge of gen.txt holds the three.
    def gen(count: int, first: str, last: str) -> str:
        return f"{count}\n{first}\n{last}\n"

    with Fixture() as fx:
        root = fx.root
        # Its nested merge writes to the fixture's store, which goes with it.
        driver = ('c=$(env | sed -n "s/^GITHEAD_\\([0-9a-f]*\\)=.*/\\1/p")\n[ -n "$c" ] || exit 1\n'
                  '[ -z "$FX_NESTED" ] || exit 0\n'
                  't=$(FX_NESTED=1 git merge-tree --write-tree --name-only HEAD "$c" | head -n 1)\n'
                  'git cat-file blob "$t:in.txt" | awk \'NR == 1 { first = $0 } { last = $0 } END { print NR; print first; print last }\' > "$2"\n')
        env = {**repo_env(root), **FIXTURE_COMMIT_ENV}

        def run(*args: str) -> tuple[int, str]:
            done = subprocess.run(args, cwd=root, env=env, capture_output=True, text=True, check=False)
            return done.returncode, done.stdout + done.stderr

        def names(rev: str) -> list[str]:
            return _out(root, "show", "--format=", "--name-only", "--diff-merges=first-parent", rev).split()

        base = fx.commit({".gitattributes": "gen.txt merge=fx-count\n", "a.txt": text(), "b.txt": text(), "c.txt": text(),
                          "d.txt": text(), "in.txt": text(), "gen.txt": gen(20, "line 1", "line 20")})
        ours = fx.commit({"b.txt": text(n2="ours"), "c.txt": text(n3="ours"), "in.txt": text() + "ours\n",
                          "gen.txt": gen(21, "line 1", "ours")})
        git(root, "reset", "-q", "--hard", base)
        theirs = fx.commit({"b.txt": text(n15="theirs"), "c.txt": text(n3="theirs", n18="theirs too"),
                            "d.txt": text(n9="theirs"), "in.txt": "theirs\n" + text(),
                            "gen.txt": gen(21, "theirs", "line 20")})
        script = root / ".git" / "fx-count.sh"
        script.write_text(driver, encoding="utf-8")
        git(root, "config", "merge.fx-count.driver", f"sh {script} %O %A %B")
        hooks = root / ".git" / "fx-hooks"
        hooks.mkdir()
        (hooks / "pre-commit").write_text("#!/usr/bin/env bash\nset -euo pipefail\n" + hook[start:ends] + "\n",
                                          encoding="utf-8")
        (hooks / "pre-commit").chmod(0o755)
        (root / "scripts").symlink_to(REPO_ROOT / "scripts", target_is_directory=True)
        git(root, "config", "core.hooksPath", str(hooks))
        resolution = text(n3="ours and theirs", n18="theirs too")

        def merging() -> None:
            git(root, "reset", "-q", "--hard", ours)
            rc, said = run("git", "merge", "--no-edit", theirs)
            expect("CONTROL: the two sides conflict on c.txt alone", rc == 1 and _out(
                root, "diff", "--name-only", "--diff-filter=U").split() == ["c.txt"], said)
            (root / "c.txt").write_text(resolution, encoding="utf-8")
            git(root, "add", "c.txt")

        merging()
        held = _out(root, "count-objects").split()[0]
        rc, said = run("git", "commit", "-q", "--no-edit")
        # Red when a merge that is its resolution alone is refused, a derived file's among them.
        expect("a merge that carries its conflict resolution alone is committed",
               rc == 0 and len(_out(root, "rev-list", "--parents", "-n", "1", "HEAD").split()) == 3, said)
        merged = _out(root, "rev-parse", "HEAD").strip()
        expect("CONTROL: the merge's gen.txt is the driver's", _blob(root, merged, "gen.txt") == gen(22, "theirs", "ours"),
               _blob(root, merged, "gen.txt"))
        expect("judging it leaves no object but the commit's and its trees'",
               int(_out(root, "count-objects").split()[0]) - int(held) == 2, (held, _out(root, "count-objects")))

        # Every way a merge carries more than its resolution, at once: a file git merged, one it derived, one
        # neither side has, one git's merge keeps, and a line beside the conflict of the file it left.
        merging()
        for path, now in (("b.txt", text(n2="ours", n7="a fix", n15="theirs")), ("gen.txt", gen(99, "theirs", "ours")), ("new file.txt", "new\n"),
                          ("c.txt", text(n3="ours and theirs", n10="a fix", n18="theirs too"))):
            (root / path).write_text(now, encoding="utf-8")
            git(root, "add", "--", path)
        git(root, "rm", "-q", "-f", "--", "d.txt")
        wanted = _out(root, "write-tree").strip()
        rc, said = run("git", "commit", "-q", "--no-edit")
        # Red when the merge is committed with what it adds, or a file is not named.
        expect("a merge that carries more than its resolution is refused where it is committed",
               rc != 0 and _out(root, "rev-parse", "HEAD").strip() == ours
               and all(f"{theirs[:12]}: {name}: " in said for name in ("b.txt", "c.txt", "d.txt", "gen.txt", "new file.txt"))
               and "a.txt: " not in said and "in.txt: " not in said, said)
        lines = [ln.strip() for ln in said.splitlines()]
        steps = lines[lines.index("commit the conflict resolution alone; what else the merged tree needs is the next commit:") + 1:]
        steps = steps[:max(n for n, ln in enumerate(steps) if ln.startswith("git commit")) + 1]
        by_hand = "sed -i 's/^a fix$/line 10/' c.txt"
        done = subprocess.run(["bash", "-e"], input="\n".join(
            by_hand if ln.startswith("# by hand") else ln.replace("git commit ", "git commit -q -m x ") for ln in steps),
            cwd=root, env=env, capture_output=True, text=True, check=False)
        tip = _out(root, "rev-parse", "HEAD^{tree}").strip()
        # Red when a step the refusal prints fails, leaves the merge refused, or loses what was staged.
        expect("the steps it prints commit the resolution, then the rest, and lose nothing",
               done.returncode == 0 and tip == wanted
               and _out(root, "rev-parse", "HEAD^^{tree}").strip() == _out(root, "rev-parse", f"{merged}^{{tree}}").strip()
               and _out(root, "rev-parse", "HEAD^^2").strip() == theirs, (steps, done.stdout + done.stderr, tip, wanted))

        # An amended merge asks the hook with no MERGE_HEAD, so the commit after it is the one refused.
        def amended(change: str) -> tuple[int, str]:
            git(root, "reset", "-q", "--hard", merged)
            if change:
                (root / "a.txt").write_text(change, encoding="utf-8")
                git(root, "add", "a.txt")
                git(root, "commit", "-q", "--amend", "--no-edit", "--no-verify", env=FIXTURE_COMMIT_ENV)
            (root / "after.txt").write_text("after\n", encoding="utf-8")
            git(root, "add", "after.txt")
            return run("git", "commit", "-q", "-m", "after")

        rc, said = amended(text(n4="a fix"))
        expect("the commit after a merge amended with a change is refused, and says how to make the merge again",
               rc != 0 and "a.txt: a file git merged without conflict" in said and f"git switch -c <branch> {ours[:12]}" in said, said)
        rc, said = amended("")
        expect("CONTROL: the commit after a merge of its resolution alone is made", rc == 0 and names("HEAD") == ["after.txt"], said)
        (root / "after.txt").write_text("again\n", encoding="utf-8")
        git(root, "add", "after.txt")
        rc, said = run("git", "commit", "-q", "-m", "again")
        expect("a commit that stands on no merge is asked nothing", rc == 0 and "merge gate" not in said, said)

        # A merge of three is not judged, and is said so.
        git(root, "reset", "-q", "--hard", base)
        thirds = []
        for n in (1, 2):
            thirds.append(fx.commit({f"third{n}.txt": "x\n"}))
            git(root, "reset", "-q", "--hard", base)
        fx.commit({"mine.txt": "x\n"})
        rc, said = run("git", "merge", "-q", "--no-commit", *thirds)
        rc, said = run("git", "commit", "-q", "-m", "three")
        expect("a merge of three parents is committed, and said not to be judged",
               rc == 0 and "is not judged: a merge of 3 parents" in said, said)


def selftest() -> int:
    failures: list[str] = []

    def expect(name: str, ok: bool, detail: object = "") -> None:
        print(f"  selftest -- {name}: {'ok' if ok else 'FAIL ' + str(detail)}")
        if not ok:
            failures.append(name)

    # The judge times each merge it re-runs; the selftest hands it a clock that stands still, so
    # what it reads of the host is git alone.
    def still() -> float:
        return 0.0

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
            return git(root, *args, env=FIXTURE_COMMIT_ENV).decode().strip()

        base = fx.commit({"a.txt": body, "b.txt": body, "c.txt": body, "d.txt": body, "f.txt": body})
        mine = fx.commit({"a.txt": edit(body, 2, "main"), "c.txt": edit(body, 3, "main"),
                          "d.txt": None, "e.txt": body, "f.txt": edit(body, 4, "main")})
        at(base)
        item = fx.commit({"b.txt": edit(body, 2, "item"), "c.txt": edit(body, 15, "item"),
                          "d.txt": edit(body, 9, "item"), "f.txt": None})
        both_c = edit(edit(body, 3, "main"), 15, "item")
        at(mine)
        clean_tree = fx.commit({"b.txt": edit(body, 2, "item"), "c.txt": both_c,
                                "e.txt": edit(body, 9, "item"), "f.txt": None})
        clean = merge_of(clean_tree, mine, item)
        v = judge(root, clean, still)
        expect("a merge that is git's own, a rename and a removal resolved, is clean",
               v.findings == [] and v.unjudged is None, refusal_lines(v))

        # Red when a side's change git merged cleanly is dropped and not refused, in either direction.
        v = judge(root, merge_of(item, mine, item), still)
        got = sorted(f.path for f in v.findings)
        expect("taking the item's tree drops the first parent's changes", "a.txt" in got and "c.txt" in got, got)
        lines = refusal_lines(v)
        expect("the refusal names the file, the lines and the first parent's commit that brought them",
               any("a.txt" in ln and "drops 1" in ln for ln in lines)
               and any(ln.strip() == f"brought by parent 1: {mine[:7]} fixture" for ln in lines), lines)
        expect("the refusal says how to merge again and carry the rest in a commit of its own",
               any(ln.strip().startswith(f"git switch -c <branch> {mine[:12]} && git merge {item[:12]}")
                   for ln in lines)
               and any(ln.strip().startswith("git checkout ") and "a.txt" in ln for ln in lines), lines)
        v = judge(root, merge_of(mine, mine, item), still)
        expect("taking the first parent's tree drops the item's changes",
               {"b.txt", "c.txt"} <= {f.path for f in v.findings}, refusal_lines(v))

        # Red when a merge that carries a change of its own passes.
        at(clean_tree)
        v = judge(root, merge_of(fx.commit({"b.txt": edit(edit(body, 2, "item"), 7, "a fix")}), mine, item), still)
        expect("a change of the merge's own in a clean file is refused",
               [(f.path, f.kind, f.added) for f in v.findings] == [("b.txt", "clean", ["a fix"])],
               refusal_lines(v))

        # Red when the resolution of a true conflict is refused, or a change beside it is not.
        at(base)
        p2 = fx.commit({"c.txt": edit(body, 3, "main")})
        at(base)
        i2 = fx.commit({"c.txt": edit(edit(body, 3, "item"), 18, "item too")})
        at(p2)
        resolved = fx.commit({"c.txt": edit(edit(body, 3, "main and item"), 18, "item too")})
        v = judge(root, merge_of(resolved, p2, i2), still)
        expect("a true conflict resolved by hand passes", v.findings == [], refusal_lines(v))
        at(p2)
        lossy = fx.commit({"c.txt": edit(body, 3, "main and item")})
        v = judge(root, merge_of(lossy, p2, i2), still)
        expect("a resolution that also drops a clean hunk of the same file is refused",
               [(f.path, f.kind, f.dropped) for f in v.findings] == [("c.txt", "conflicted", ["item too"])],
               refusal_lines(v))

        # Red when a re-merge leaves its objects in the clone: this one writes a blob with conflict
        # markers and a tree no commit holds, and the gate re-merges every merge a push carries.
        def present(oid: str) -> bool:
            try:
                git(root, "cat-file", "-e", oid)
            except GitError:
                return False
            return True

        lossy_merge = merge_of(lossy, p2, i2)
        held = git(root, "count-objects").split()[0]
        v = judge(root, lossy_merge, still)
        expect("a re-merge leaves no object in the clone",
               git(root, "count-objects").split()[0] == held and v.remerge is not None
               and not present(v.remerge), (held, git(root, "count-objects"), v.remerge))
        with scratch_objects(root):
            v = judge(root, lossy_merge, still)
            kept = present(str(v.remerge)) and regions(_blob(root, str(v.remerge), "c.txt") or "") != []
        expect("CONTROL: in a scope its caller holds, the re-merge is read after the verdict", kept, v.remerge)

        # Red when a conflict that is not of lines is not left to its resolution.
        at(base)
        p3 = fx.commit({"a.txt": edit(body, 5, "main")})
        at(base)
        i3 = fx.commit({"a.txt": None})
        for kept in (p3, i3):
            v = judge(root, merge_of(kept, p3, i3), still)
            expect(f"a modify/remove conflict resolved by {'keeping' if kept == p3 else 'removing'} passes",
                   v.findings == [], refusal_lines(v))

        # Red when a range is not read for its merges, or a clean range is refused.
        rc = run_range(root, f"{mine}..{merge_of(item, mine, item)}", still)
        expect("a range holding a dropping merge is refused", rc == EXIT_FAIL, rc)
        expect("a range of clean merges passes", run_range(root, f"{mine}..{clean}", still) == EXIT_OK)
        expect("a range without merges passes", run_range(root, f"{base}..{mine}", still) == EXIT_OK)
        # What it says is held here and not printed: it names this fixture's directory, which each run
        # of the selftest makes anew.
        with contextlib.redirect_stderr(io.StringIO()) as refused:
            rc = run_range(root, "nosuch..alsonot", still)
        expect("a range git cannot read is usage, and is named", rc == EXIT_USAGE
               and "nosuch..alsonot" in refused.getvalue(), refused.getvalue())
        v = judge(root, mine, still)
        expect("a commit that is no merge is not judged", v.unjudged == "not a merge" and v.findings == [])

    pending_arms(expect)

    # A file a merge driver derives from the merged tree. gen.txt is in.txt's line count and last
    # line; when one side appends a line and the other prepends one, git's text merge of gen.txt is
    # clean and stale (each side's count moved to the same number), and only the merged tree says
    # the count. The driver derives it as derived_merge.py does: the one commit merged from
    # GITHEAD_<commit>, the merged tree from `git merge-tree HEAD <commit>`, and git's text merge
    # when there is no one commit; its nested merge keeps our copy.
    def gen(lines: list[str]) -> str:
        return f"count {len(lines)}\npad\npad\npad\ntail {lines[-1]}\n"

    with Fixture() as fx:
        root = fx.root
        driver = root / ".git" / "fx-derive.sh"
        driver.write_text(
            'if [ -n "$FX_NESTED" ]; then exit 0; fi\n'
            'c=$(env | sed -n "s/^GITHEAD_\\([0-9a-f]*\\)=.*/\\1/p")\n'
            'if [ -z "$c" ]; then git merge-file -q "$2" "$1" "$3"; exit 0; fi\n'
            't=$(FX_NESTED=1 git merge-tree --write-tree --name-only HEAD "$c" | head -n 1)\n'
            'echo "fx-derived: gen.txt derived from HEAD and $c" >&2\n'
            'n=$(git cat-file blob "$t:in.txt" | wc -l | tr -d " ")\n'
            'last=$(git cat-file blob "$t:in.txt" | tail -n 1)\n'
            'printf "count %s\\npad\\npad\\npad\\ntail %s\\n" "$n" "$last" > "$2"\n', encoding="utf-8")
        registration = f"sh {driver} %O %A %B"
        git(root, "config", "merge.fx-derived.driver", registration)

        def at(rev: str) -> None:
            git(root, "reset", "-q", "--hard", rev)

        def merge_of(tree_from: str, *parents: str) -> str:
            args = ["commit-tree", f"{tree_from}^{{tree}}", "-m", "merge"]
            for p in parents:
                args += ["-p", p]
            return git(root, *args, env=FIXTURE_COMMIT_ENV).decode().strip()

        lines = ["a", "k1", "k2", "k3", "e"]
        joined = "".join(f"{ln}\n" for ln in lines)
        dbase = fx.commit({"in.txt": joined, "gen.txt": gen(lines), "note.txt": body})
        # The attribute is P1's alone, so the checkout (left at the base) does not declare it.
        d1 = fx.commit({".gitattributes": "gen.txt merge=fx-derived\n", "in.txt": joined + "y\n",
                        "gen.txt": gen(lines + ["y"])})
        at(dbase)
        d2 = fx.commit({"in.txt": "z\n" + joined, "gen.txt": gen(["z"] + lines)})
        merged = ["z"] + lines + ["y"]
        at(d1)
        derived = fx.commit({"in.txt": "".join(f"{ln}\n" for ln in merged), "gen.txt": gen(merged)})
        at(d1)
        stale = fx.commit({"in.txt": "".join(f"{ln}\n" for ln in merged),
                           "gen.txt": gen(lines + ["y"])})
        at(derived)
        beside = fx.commit({"note.txt": edit(body, 7, "a fix")})
        good, old, bad = (merge_of(t, d1, d2) for t in (derived, stale, beside))
        # The checkout is at neither parent: the re-merge's HEAD is P1 all the same.
        at(dbase)

        # Red when the re-merge runs no driver, or one without GITHEAD_<P2>, HEAD at P1 or P1's
        # attributes: each leaves gen.txt git's stale text merge, which the merge does not hold.
        with scratch_objects(root):
            v = judge(root, good, still)
            derivation = _blob(root, str(v.remerge), "gen.txt")
        expect("a merge that carries what the driver derives from the merged tree passes",
               v.findings == [] and v.unjudged is None, refusal_lines(v))
        expect("the re-merge's gen.txt is the driver's derivation", derivation == gen(merged), derivation)
        head = git(root, "rev-parse", "HEAD").decode().strip()
        expect("the checkout's HEAD is left where it was", head == dbase, head)

        # Red when a merge that carries git's text merge of a derived file passes.
        v = judge(root, old, still)
        lines_old = refusal_lines(v)
        expect("a merge that carries git's text merge of a derived file is refused",
               [(f.path, f.kind, f.dropped, f.added) for f in v.findings]
               == [("gen.txt", "clean", ["count 7"], ["count 6"])], lines_old)
        expect("the refusal shows what the re-merge's drivers printed",
               any("the re-merge's drivers said: fx-derived: gen.txt derived from HEAD and " + d2 in ln
                   for ln in lines_old), lines_old)

        # Red when running the drivers lets a change beside the derivation through.
        v = judge(root, bad, still)
        expect("a change outside the conflicts of a file no driver derives is still refused",
               [(f.path, f.kind, f.added) for f in v.findings] == [("note.txt", "clean", ["a fix"])],
               refusal_lines(v))

        # Red when a path whose driver this clone does not register is refused without saying so.
        git(root, "config", "--unset", "merge.fx-derived.driver")
        v = judge(root, good, still)
        got = [(f.path, f.undriven) for f in v.findings]
        expect("without the driver registered the derived merge is refused, naming the driver",
               got == [("gen.txt", "fx-derived")]
               and any("merge driver fx-derived, which this clone does not register" in ln
                       for ln in refusal_lines(v)), refusal_lines(v))
        git(root, "config", "merge.fx-derived.driver", registration)
        v = judge(root, bad, still)
        expect("CONTROL: a path whose driver is registered is named for no driver",
               [f.undriven for f in v.findings] == [None], refusal_lines(v))

    # A table merged by its rows (row_table.py), registered as the landing queue's integrator
    # registers it, on a history with two merge bases. git merges the two bases first, and hands
    # the driver the size of the markers that inner merge writes (%L, two more than the outer
    # merge's); a row both bases changed differently is left as git's text merge in the virtual
    # base. This clone merges in the diff3 style, which would show that base as the ancestor part
    # of the outer conflict; the re-merge's pinned style shows no ancestor part, so the inner
    # region never reaches R. Red when the clone's style reaches the re-merge.
    def rows_text(first: str, last: str = "0") -> str:
        values = {"a": first, "h": last}
        return "# t\n\n" + "".join(f'"{k}" = "{values.get(k, "0")}"\n' for k in "abcdefgh")

    declared = land_merges((REPO_ROOT / BX_TOML).read_text(encoding="utf-8")).get("row-table")
    expect("bx.toml declares the driver of the row tables", declared is not None)
    registered = declared[1] if declared else ""
    with Fixture() as fx:
        root = fx.root
        lib = (REPO_ROOT / "scripts" / "lib").as_posix()
        git(root, "config", "merge.fx-rows.driver", registered.replace("scripts/lib/", f"{lib}/"))
        git(root, "config", "merge.conflictStyle", "diff3")

        def at(rev: str) -> None:
            git(root, "reset", "-q", "--hard", rev)

        def merge_of(tree_from: str, *parents: str) -> str:
            args = ["commit-tree", f"{tree_from}^{{tree}}", "-m", "merge"]
            for p in parents:
                args += ["-p", p]
            return git(root, *args, env=FIXTURE_COMMIT_ENV).decode().strip()

        tbase = fx.commit({".gitattributes": "t.toml merge=fx-rows\n", "t.toml": rows_text("0")})
        x = fx.commit({"t.toml": rows_text("x")})
        at(tbase)
        y = fx.commit({"t.toml": rows_text("y")})
        at(x)
        m1 = merge_of(fx.commit({"t.toml": rows_text("m1")}), x, y)
        at(y)
        m2 = merge_of(fx.commit({"t.toml": rows_text("m2")}), y, x)
        at(m1)
        inside = merge_of(fx.commit({"t.toml": rows_text("both")}), m1, m2)
        at(m1)
        beside = merge_of(fx.commit({"t.toml": rows_text("both", "a fix")}), m1, m2)
        at(tbase)
        with scratch_objects(root):
            v = judge(root, inside, still)
            remerged = _blob(root, str(v.remerge), "t.toml") or ""
        expect("a resolution inside the region a row driver left over two merge bases passes",
               v.findings == [] and v.unjudged is None, refusal_lines(v))
        widths = sorted({len(m.group(1)) for m in re.finditer(r"^(<{7,}|>{7,})", remerged, re.M)})
        expect("the re-merge shows no ancestor part, though the clone merges in the diff3 style",
               widths == [7], widths)
        v = judge(root, beside, still)
        expect("CONTROL: a change of a clean row beside that region is still refused",
               [(f.path, f.dropped) for f in v.findings] == [("t.toml", ['"h" = "0"'])]
               and '"h" = "a fix"' in v.findings[0].added, refusal_lines(v))

    # What a clone's own configuration would change in a re-merge is pinned. This clone merges in
    # the diff3 style, whose region holds the lines both sides carry alike between their changes;
    # git's default style leaves them outside, a region on each side (git joins two regions
    # three lines apart or fewer, so four lie between). Red when the clone's style reaches the
    # re-merge: an edit of a shared line then reads as part of the resolution.
    with Fixture() as fx:
        root = fx.root
        git(root, "config", "merge.conflictStyle", "diff3")

        def at(rev: str) -> None:
            git(root, "reset", "-q", "--hard", rev)

        def merge_of(tree_from: str, *parents: str) -> str:
            args = ["commit-tree", f"{tree_from}^{{tree}}", "-m", "merge"]
            for p in parents:
                args += ["-p", p]
            return git(root, *args, env=FIXTURE_COMMIT_ENV).decode().strip()

        def sides(first: str, shared: str, last: str) -> str:
            text = edit(edit(body, 5, first), 10, last)
            for n in range(6, 10):
                text = edit(text, n, shared if n == 7 else f"both {n}")
            return text

        base = fx.commit({"s.txt": body})
        ours = fx.commit({"s.txt": sides("ours 5", "both 7", "ours 10")})
        at(base)
        theirs = fx.commit({"s.txt": sides("theirs 5", "both 7", "theirs 10")})
        at(ours)
        kept = merge_of(fx.commit({"s.txt": sides("ours 5", "both 7", "theirs 10")}), ours, theirs)
        at(ours)
        shared = merge_of(fx.commit({"s.txt": sides("ours 5", "a fix", "theirs 10")}), ours, theirs)
        v = judge(root, shared, still)
        expect("an edit of a line both sides carry alike is refused, though the clone's diff3 region holds it",
               [(f.path, f.kind, f.dropped, f.added) for f in v.findings]
               == [("s.txt", "conflicted", ["both 7"], ["a fix"])], refusal_lines(v))
        v = judge(root, kept, still)
        expect("CONTROL: the two regions resolved and the shared line kept passes", v.findings == [],
               refusal_lines(v))

        # The landing queue's drivers are named for their paths over P1's attributes. The driver
        # takes their side, so where it runs t.txt merges clean; P1's tree names no driver, so
        # without the declaration git leaves its text conflict, whose region holds the edit. Red
        # when the declaration does not reach the re-merge: the edit then reads as a resolution.
        driver = root / ".git" / "fx-take-theirs.sh"
        driver.write_text('cp "$3" "$2"\n', encoding="utf-8")
        land = {"fx-theirs": (("t.txt",), f"sh {driver.as_posix()} %O %A %B")}
        at(base)
        tbase = fx.commit({"t.txt": body})
        tours = fx.commit({"t.txt": edit(body, 3, "ours 3")})
        at(tbase)
        ttheirs = fx.commit({"t.txt": edit(edit(body, 3, "theirs 3"), 4, "theirs 4")})
        at(tours)
        fixed = merge_of(fx.commit({"t.txt": edit(edit(body, 3, "theirs 3"), 4, "a fix")}), tours, ttheirs)
        v = judge(root, fixed, still, {})
        expect("CONTROL: with no declaration the edit is inside git's text conflict and passes",
               v.findings == [], refusal_lines(v))
        held = git(root, "count-objects").split()[0]
        v = judge(root, fixed, still, land)
        # Red when the tree of the attributes the declaration adds to P1's stays in the clone.
        expect("the tree of the declared attributes leaves no object in the clone",
               git(root, "count-objects").split()[0] == held, (held, git(root, "count-objects")))
        expect("with the landing queue's driver the same edit is outside every conflict and refused",
               [(f.path, f.kind, f.dropped, f.added) for f in v.findings]
               == [("t.txt", "clean", ["theirs 4"], ["a fix"])], refusal_lines(v))
        at(tours)
        took = merge_of(ttheirs, tours, ttheirs)
        v = judge(root, took, still, land)
        expect("CONTROL: the driver's own merge passes under the declaration", v.findings == [],
               refusal_lines(v))

        # A clone that lacks a blob of P1 (a partial clone) still gets the attributes' tree, which
        # names P1's entries and is read for its .gitattributes alone. Red where it is checked whole.
        gone = fx.commit({"t.txt": edit(body, 7, "absent here")})
        blob = git(root, "rev-parse", f"{gone}:t.txt").decode().strip()
        (root / ".git" / "objects" / blob[:2] / blob[2:]).unlink()
        with as_git_merge(root, gone, gone, land) as env:
            try:
                tree = attr_source(env, gone, land)
                attrs = git(root, "cat-file", "blob", f"{tree}:.gitattributes").decode()
                ok, detail = f"t.txt merge={LAND_DRIVER_PREFIX}fx-theirs" in attrs, attrs
            except GitError as e:
                ok, detail = False, e
        expect("a P1 whose blob the clone lacks still gets the tree of its attributes", ok, detail)

    # A file the landing derives, as bx.toml of the checkout declares it, and a file a derive action
    # reads as well as writes, which no landing brings a dropped line of back.
    declares = ('[actions.view]\nrun = "v"\ninputs = ["register.txt"]\noutputs = ["docs/view.md"]\n\n'
                '[actions.record]\nrun = "r"\ninputs = ["record.txt"]\noutputs = ["record.txt"]\n\n'
                '[land]\nderive = ["view", "record"]\n')
    with Fixture() as fx:
        root = fx.root

        def at(rev: str) -> None:
            git(root, "reset", "-q", "--hard", rev)

        def merge_of(tree_from: str, *parents: str) -> str:
            args = ["commit-tree", f"{tree_from}^{{tree}}", "-m", "merge"]
            for p in parents:
                args += ["-p", p]
            return git(root, *args, env=FIXTURE_COMMIT_ENV).decode().strip()

        base = fx.commit({"bx.toml": declares, "docs/view.md": body, "record.txt": body, "b.txt": body})
        ours = fx.commit({"docs/view.md": edit(body, 2, "main"), "record.txt": edit(body, 2, "main")})
        at(base)
        theirs = fx.commit({"docs/view.md": edit(body, 15, "item"), "record.txt": edit(body, 15, "item"),
                            "b.txt": edit(body, 2, "item")})
        both = edit(edit(body, 2, "main"), 15, "item")
        at(ours)
        kept = fx.commit({"record.txt": both, "b.txt": edit(body, 2, "item")})
        beside = fx.commit({"b.txt": edit(edit(body, 2, "item"), 7, "a fix")})
        at(kept)
        dropped = fx.commit({"record.txt": edit(body, 15, "item")})
        one, two, three = (merge_of(t, ours, theirs) for t in (kept, beside, dropped))
        v = judge(root, one, still)
        # Red when a difference in a file the landing derives refuses the merge.
        expect("a merge that differs only in a file the landing derives passes, and says so",
               v.findings == [] and v.derived == ["docs/view.md"], (v.derived, refusal_lines(v)))
        expect("a range of it passes", run_range(root, f"{ours}..{one}", still) == EXIT_OK)
        v = judge(root, two, still)
        # Red when a derived file among a merge's differences lets the others through.
        expect("another file changed beside it is refused, and the derived one is not named",
               [f.path for f in v.findings] == ["b.txt"] and v.derived == ["docs/view.md"], refusal_lines(v))
        expect("a range of it is refused", run_range(root, f"{ours}..{two}", still) == EXIT_FAIL)
        v = judge(root, three, still)
        # Red when every derive output is left out: the record's dropped line is in no landing.
        expect("a derive output its action also reads is still compared",
               [(f.path, f.dropped) for f in v.findings] == [("record.txt", ["main"])], refusal_lines(v))
        v = judge(root, one, still, derived=frozenset())
        expect("CONTROL: the derived file differs from the re-merge", [f.path for f in v.findings] == ["docs/view.md"],
               refusal_lines(v))

    # A merge a range was held to is not made again for the next range that carries it: its driver
    # says in a file each time it runs, and on stderr what `aside/says` holds.
    with Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-merge-kept-test-") as aside:
        root, ran, says = fx.root, Path(aside, "ran"), Path(aside, "says")
        says.write_text("the driver's words", encoding="utf-8")
        git(root, "config", "merge.fx-kept.driver",
            f'echo x >>"{ran}"; cat "{says}" >&2; git merge-file -q %A %O %B')
        kbase = fx.commit({".gitattributes": "k.txt merge=fx-kept\n", "k.txt": body})
        kours = fx.commit({"k.txt": edit(body, 2, "ours")})
        git(root, "reset", "-q", "--hard", kbase)
        ktheirs = fx.commit({"k.txt": edit(body, 15, "theirs")})
        both = edit(edit(body, 2, "ours"), 15, "theirs")
        git(root, "reset", "-q", "--hard", kours)

        def merge_to(text: str, message: str) -> str:
            tree = fx.commit({"k.txt": text})
            git(root, "reset", "-q", "--hard", kours)
            return git(root, "commit-tree", f"{tree}^{{tree}}", "-m", message, "-p", kours, "-p", ktheirs,
                       env=FIXTURE_COMMIT_ENV).decode().strip()

        def told(merge: str) -> tuple[int, int, bool]:
            """The status of a range of `merge` alone, how many re-merges it made, and whether it says
            that it made none."""
            ran.unlink(missing_ok=True)
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                status = run_range(root, f"{kours}..{merge}", still)
            return status, len(ran.read_text(encoding="utf-8").split()) if ran.exists() else 0, \
                "1 of them held to it before" in out.getvalue()

        clean, carries = merge_to(both, "clean"), merge_to(edit(both, 9, "a fix"), "carries")
        got = [told(clean), told(clean)]
        # Red when a range makes again a merge an earlier one held to the same rule.
        expect("a merge is made again for the first range that carries it and not for the next, which says so",
               got == [(EXIT_OK, 1, False), (EXIT_OK, 0, True)], got)
        # Red when a refusal is kept, or a merge the store does not name is taken for one it does.
        got = [told(carries), told(carries)]
        expect("a refused merge is refused each time it is read", got == [(EXIT_FAIL, 1, False)] * 2, got)
        (root / "bx.toml").write_text('[land.merge.x]\npaths  = ["other.txt"]\ndriver = "true"\n', encoding="utf-8")
        got = told(clean)
        expect("another declaration of the merges reads it again", got == (EXIT_OK, 1, False), got)
        (root / "scripts").mkdir()
        (root / "bx.toml").write_text('[land.merge.x]\npaths  = ["other.txt"]\ndriver = "sh scripts/x.sh %A"\n', encoding="utf-8")
        got = []
        for program in ("true\n", "true\n", "false\n"):
            (root / "scripts/x.sh").write_text(program, encoding="utf-8")
            got.append(told(clean))
        # Red when a merge an older program of a driver passed is not asked of the program now declared.
        expect("a merge is read again where a declared driver's program changed, and not before",
               got == [(EXIT_OK, 1, False), (EXIT_OK, 0, True), (EXIT_OK, 1, False)], got)
        (root / "bx.toml").unlink()
        says.write_text("fx: FAIL k.txt: a tool is missing", encoding="utf-8")
        refuses = merge_to(both, "the driver refuses")
        # Red when a re-merge a driver refused in, which another machine may not repeat, is kept.
        got = [told(refuses), told(refuses)]
        expect("a merge whose driver refused is read again", got == [(EXIT_OK, 1, False)] * 2, got)
        v = judge(root, merge_to(edit(both, 9, "a fix"), "carries too"), still)
        v.said = [f"line {n}" for n in range(LINES_SHOWN)] + v.said
        # Red when the words of the driver that failed are among the lines a refusal leaves out.
        expect("a refusal shows first what a driver that refused said",
               any(": FAIL k.txt: a tool is missing" in ln for ln in refusal_lines(v)), refusal_lines(v))

    # bx.toml read as the landing queue reads it: each table's paths and driver; a table without
    # either is refused rather than skipped.
    text = ('[land]\nx = 1\n\n[land.merge.a]\npaths  = [\n    "p",\n    "q",\n]\ndriver = "da %O"\n\n'
            '[land.merge.b]\npaths  = ["r"]\ndriver = "db"\n\n[other]\ny = 2\n')
    got = land_merges(text)
    expect("every [land.merge.<name>] is read with its paths and driver",
           got == {"a": (("p", "q"), "da %O"), "b": (("r",), "db")}, got)
    for bad in ('[land.merge.c]\npaths  = ["r"]\n', '[land.merge.c]\ndriver = "dc"\n'):
        try:
            land_merges(bad)
            refused = False
        except ValueError:
            refused = True
        expect(f"a table missing its {'driver' if 'paths' in bad else 'paths'} is refused", refused)
    env = pinned_config({"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "k.a", "GIT_CONFIG_VALUE_0": "v"},
                        {"x": (("p",), "dx")})
    expect("the pins and the drivers follow the configuration the environment held",
           env["GIT_CONFIG_COUNT"] == str(1 + len(PINNED_CONFIG) + 1)
           and env["GIT_CONFIG_KEY_0"] == "k.a"
           and env[f"GIT_CONFIG_KEY_{len(PINNED_CONFIG) + 1}"] == f"merge.{LAND_DRIVER_PREFIX}x.driver"
           and env[f"GIT_CONFIG_VALUE_{len(PINNED_CONFIG) + 1}"] == "dx", env)

    # Red when a region is bounded by a marker of another length. The first text is what a
    # re-merge writes where a side is itself a recursive merge: the diff3 base is a virtual one
    # that holds an inner region cut short, a nine-character opening marker and no closing one.
    cut = ["keep 1", "<<<<<<< ours", "ours", "||||||| merged common ancestors",
           "<<<<<<<<< Temporary merge branch 1", "=======", "theirs", ">>>>>>> theirs", "keep 2",
           "<<<<<<< ours", "second", "=======", "other", ">>>>>>> theirs", "keep 3"]
    got = regions("\n".join(cut))
    expect("a region whose virtual base holds an inner region cut short closes at its own marker",
           got == [(2, 8), (10, 14)], got)
    resolved = ["keep 1", "resolved", "keep 2", "second", "keep 3"]
    lost = lost_blocks("\n".join(cut), "\n".join(resolved))
    expect("its resolution keeps every clean block", lost == ([], []), lost)
    expect("a resolution that drops the clean line between the regions is still refused",
           lost_blocks("\n".join(cut), "\n".join(["keep 1", "resolved", "second", "keep 3"]))[0]
           == ["keep 2"])
    # The CONTROL: markers of one length, and an inner region closed whole, as git writes them.
    plain = ["keep 1", "<<<<<<< ours", "ours", "=======", "theirs", ">>>>>>> theirs", "keep 2",
             "<<<<<<< ours", "|||||||  base", "<<<<<<<<< inner", "=========", ">>>>>>>>> inner",
             "=======", "theirs", ">>>>>>> theirs"]
    got = regions("\n".join(plain))
    expect("CONTROL: regions of one marker length, an inner region whole, are found as before",
           got == [(2, 6), (8, 15)], got)

    # A re-merge killed while a merge driver runs, as a landing preflight kills one past its seconds
    # and a gate it ends early: git is gone before it removes the three files it hands the driver
    # (`.merge_file_XXXXXX`), which it writes where it runs. Red when that is the checkout, or when
    # the re-merge's scratch outlives its scope.
    with Fixture() as fx, tempfile.TemporaryDirectory(prefix="wz-remerge-test-") as aside:
        root, aside_dir = fx.root, Path(aside)
        ran = aside_dir / "ran"
        driver = aside_dir / "driver.sh"
        git(root, "config", "merge.fx-driver.driver", f"sh {driver} %O %A %B")
        kbase = fx.commit({".gitattributes": "k.txt merge=fx-driver\n", "k.txt": body})
        kours = fx.commit({"k.txt": edit(body, 2, "ours")})
        git(root, "reset", "-q", "--hard", kbase)
        ktheirs = fx.commit({"k.txt": edit(body, 15, "theirs")})
        git(root, "reset", "-q", "--hard", kours)
        kmerged = fx.commit({"k.txt": edit(edit(body, 2, "ours"), 15, "theirs")})
        git(root, "reset", "-q", "--hard", kours)
        kmerge = git(root, "commit-tree", f"{kmerged}^{{tree}}", "-m", "merge", "-p", kours, "-p", ktheirs,
                     env=FIXTURE_COMMIT_ENV).decode().strip()

        def leftovers() -> list[str]:
            return sorted(p.name for p in root.iterdir() if p.name.startswith(".merge_file_"))

        driver.write_text(f': > "{ran}"\nkill -KILL 0\n', encoding="utf-8")
        with as_git_merge(root, kours, ktheirs, {}) as env:
            where = Path(env["GIT_WORK_TREE"])
            try:
                remerge(env, kours, kours, ktheirs, within=60.0)
                said = "the re-merge ended of itself"
            except GitError as err:
                said = str(err)
        expect("CONTROL: the re-merge was killed while its driver ran", ran.is_file() and "rc=-9" in said, said)
        expect("a re-merge killed while its driver runs leaves no file of git's in the checkout",
               leftovers() == [], leftovers())
        expect("the re-merge runs outside the checkout and its scratch goes with its scope",
               not where.exists() and root not in (where, *where.parents), where)

        # The gate itself ended from outside while its driver runs (a preflight ending what still
        # runs): asked first, it removes its scratch on the way out. Red when SIGTERM ends it at once.
        ran.unlink()
        driver.write_text(f': > "{ran}"\nexec sleep 60\n', encoding="utf-8")
        scratch = aside_dir / "tmp"
        scratch.mkdir()
        argv = [sys.executable, "-I", "-B", str(Path(__file__).resolve()), "--range", f"{kbase}..{kmerge}"]
        with subprocess.Popen(argv, cwd=root, env={**os.environ, "TMPDIR": str(scratch)},
                              stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                              start_new_session=True) as run:
            # A guard against a hang, never a verdict: the driver starts in well under a second.
            deadline = time.monotonic() + 60
            while not ran.exists() and run.poll() is None and time.monotonic() < deadline:
                time.sleep(0.01)
            started = ran.exists()
            end_group(run)
        kept = sorted(p.name for p in scratch.iterdir())
        expect("CONTROL: the gate was ended while its re-merge's driver ran", started, run.returncode)
        expect("a gate ended while its driver runs leaves neither its scratch nor git's files",
               kept == [] and leftovers() == [], (kept, leftovers()))

    # A group ended past its seconds is asked to end before it is killed, so what it made it can
    # remove. Red when end_group kills at once.
    with tempfile.TemporaryDirectory(prefix="wz-end-group-test-") as aside:
        ready, asked = Path(aside, "ready"), Path(aside, "asked")
        script = f'trap \': > "{asked}"; exit 0\' TERM; sleep 60 & : > "{ready}"; wait'
        with subprocess.Popen(["sh", "-c", script], start_new_session=True) as run:
            deadline = time.monotonic() + 60
            while not ready.exists() and run.poll() is None and time.monotonic() < deadline:
                time.sleep(0.01)
            end_group(run)
        expect("an ended group is asked first: its trap of SIGTERM ran", ready.exists() and asked.exists(),
               (ready.exists(), asked.exists(), run.returncode))

    # The repository's own history, where this clone holds it: the merge the gate was written for,
    # and four merges that resolved true conflicts and also changed lines git had merged cleanly to
    # fit one side's new code (a generic parameter, a type), a fix that is a commit after the merge.
    history = {"d9332d5d5028c76446e81d08df55428c4448c60d": "dropped", "efd3c1b0c5": "carried",
               "cf51aede9a": "carried", "2180e65caeb9": "carried", "0965b24814b5": "carried"}
    for rev, want in history.items():
        try:
            git(REPO_ROOT, "cat-file", "-e", f"{rev}^{{commit}}")
        except GitError:
            print(f"  selftest -- {rev[:10]} is not in this clone; its case is not judged here")
            continue
        v = judge(REPO_ROOT, rev, still)
        got = "refused" if v.findings else "ok"
        detail = got
        if want == "carried":
            expect(f"{rev[:10]}, a resolution that carries a fix outside its conflicts, is refused "
                   f"({detail})", got == "refused" and all(f.added for f in v.findings),
                   refusal_lines(v))
            continue
        lines = refusal_lines(v)
        # By its Change-Id: git abbreviates the hash to a length that grows with the clone's
        # objects, so a prefix of it is named in one clone and not in another.
        expect(f"{rev[:10]} is refused for scripts/run-ci.sh, naming the dropped landed commit ({detail})",
               any(f.path == "scripts/run-ci.sh" for f in v.findings)
               and any("I6c52b5c7d6d329be007b0bc3792c825554208517" in ln for ln in lines), lines)

    print(f"merge gate selftest: {'OK' if not failures else 'FAILED: ' + ', '.join(failures)}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return run_check(REPO_ROOT)
    if len(argv) == 2 and argv[0] == "--range" and ".." in argv[1]:
        return run_range(Path.cwd(), argv[1])
    if len(argv) == 2 and argv[0] == "--pending" and argv[1]:
        return run_pending(Path.cwd(), argv[1])
    print("usage: merge_keeps_parents_gate.py --range <base>..<tip> | --pending <tree> | --check | --selftest",
          file=sys.stderr)
    return EXIT_USAGE


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
