#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R2313 (no register item) - an inventory `reason` may not outlive the code it cites.

The citation is `no register item` for the reason `config_key_fixture_gate.py`
and `debt_plane_census.py` give for theirs: the item this closes --
unregistered open-debt item 47 -- lives in the operator's register file
outside this repository, not under the store's `debt-` prefix, so there is no
id here for `--emit` to resolve. The item is named in prose throughout.

## What item 47 said, and what measuring it found

Item 47 is the oldest unpaid entry in that register: "nobody measures that a
reason outlives the code it cites". It names THREE shapes and is explicit that
only the first is mechanizable:

  1. the citation points at a path or symbol that no longer exists;
  2. the citation resolves but the MECHANISM described is wrong -- its example
     is `hat/router/token.rs:127`, which existed and was a propagation path;
  3. the clause is true UPSTREAM but describes a state wz's structure cannot
     reach at all.

Shapes 2 and 3 are out of reach of any path checker, which the item says in so
many words, and it calls shape 1 "a lower bound, not a proof". This gate is
that lower bound, built and measured rather than sketched.

MEASURED when this gate was written: 999 citations across 144 of 312 inventory
rows. 382 resolve to exactly one tracked file and NONE of them points past that
file's end. 513 name a path this repository's history has never contained --
upstream zenoh and zenoh-pico, cited correctly. 0 name a path git once had and
no longer has. So shape 1 is CLEAN today, and item 47's fear of eight rounds of
accumulating rot is, for that shape, not what the tree actually holds.

A gate that finds nothing today is still worth its keep here, for the reason
the item itself gives: nobody was measuring, so nobody could have known. What
makes it non-vacuous is the POPULATION -- 999 citations, and zero of them is a
FAILURE, not a pass.

## The third rule, which is the one with something to catch

A citation nobody can resolve can never go red. `lib.rs:389` names 49 tracked
files; there is no reading of it that a checker can verify, and it will keep
looking like a fact forever. That is item 47's complaint wearing different
clothes, and 104 citations are in that state.

Fixing 104 store reasons is not this round's work and would be a worse use of
it than the ratchet: the count is BASELINED, and a push that raises it reds.
Above the baseline is a citation this change made unverifiable; below it, the
baseline moves down in the same commit. The baseline is DECLARED and the
population is DERIVED, which is the split R2301 settled.
"""

from __future__ import annotations

import collections
import fnmatch
import json
import os
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import inventory_edits  # noqa: E402

# DECLARED, not derived: how many citations currently name a path that matches
# more than one tracked file. Lower it in the same commit that resolves one.
#
# `WZ_REASON_AMBIGUOUS_BASELINE` replaces the BASELINE and nothing else, so the
# selftest's one-row fixtures can drive the other three rules without the
# ratchet firing on a population of one. It cannot loosen a real run: the count
# it is compared against is still derived from the inventory.
#
# R2333 — 104 -> 103, the same pre-existing move `depth_axis_census.py`'s
# citation pins record and for the same cause: R2332 re-cited the
# `transport-stats` atom's reason and moved neither ratchet. Both caught it on
# the next run, which is the mechanism working; the baselines move here because
# this is the commit that publishes that one.
#
# 103 -> 102 (ledger `Round 2418`), and this round ADOPTS the fall rather than
# claiming it. The distinction is the whole of the note, because the failure
# message above says "the baseline moves down in the same commit", which
# presumes the commit is the one that resolved a citation. This one is not.
#
# ATTRIBUTED BY MEASUREMENT, not by proximity. The gate reads the inventory
# through `mnemosyne-cli`, and it accepts a fixture (`WZ_REASON_INVENTORY`), so
# the previous store could be scored directly: a fixture built from the
# inventory at `e911d23c` — the tip before R2417 — yields the IDENTICAL row,
# 948 citations / 348 unique / 102 ambiguous / 498 foreign. The fall therefore
# predates R2417 and every commit in this session.
#
# R2417 WAS THE OBVIOUS SUSPECT AND WAS CLEARED. That round replaced the whole
# `transport-multicast` reason and added nine anchored upstream citations, which
# is exactly the shape that moved this ratchet at R2332. Scored with this file's
# own `CITE` pattern against the suffix index, that atom's reason resolves 4
# unique / 0 ambiguous / 0 foreign BEFORE and AFTER — it does not contribute to
# this population at all, in either version.
#
# WHY IT COULD NOT BE SEEN. Layer C0 is fail-fast and was dying at leg 90 on
# `depth_axis_census`; this gate is leg 110. R2417 repaired that census's pins,
# C0 now reaches 110 of 156, and the first thing the twenty newly-reachable legs
# did was surface this. That is the fail-fast lesson landing on its own author:
# clearing the first red REPLACES the subject, and the next red appearing is not
# a regression. Read `reached N of M`; the exit code was 1 on both sides.
AMBIGUOUS_BASELINE = 102


def ambiguous_baseline() -> int:
    override = os.environ.get("WZ_REASON_AMBIGUOUS_BASELINE")
    return int(override) if override else AMBIGUOUS_BASELINE

# A file:line citation. The extensions are the ones the corpus actually uses;
# widening the list widens the population, which is the safe direction.
CITE = re.compile(
    r"([A-Za-z0-9_./-]+\.(?:rs|py|sh|c|h|toml|json5|yaml|yml)):(\d+)(?:-(\d+))?"
)


class InventoryUnreadable(Exception):
    """`mnemosyne-cli` could not be run, or answered with an error.

    A distinct type because the CALLER decides what an unreadable store means,
    and the answer differs by job -- see `main`.
    """


def inventory() -> list[dict]:
    """The store's inventory rows, or a fixture when one is named."""
    fixture = os.environ.get("WZ_REASON_INVENTORY")
    if fixture:
        with open(fixture, encoding="utf-8") as fh:
            return json.load(fh)
    try:
        run = subprocess.run(
            ["mnemosyne-cli", "query", "--list-inventory", "--json"],
            capture_output=True,
            text=True,
        )
    except OSError as exc:
        # The tool is not on PATH at all. Until R2324 this raised
        # `FileNotFoundError` out of the gate, which is a CRASH rather than a
        # verdict: `subprocess.run` never returns, so the `returncode` guard
        # below could not see it.
        raise InventoryUnreadable(str(exc)) from exc
    if run.returncode != 0:
        raise InventoryUnreadable(
            f"mnemosyne-cli exited {run.returncode}: {run.stderr[:400]}"
        )
    return json.loads(run.stdout)


def filed_inventory(root: Path) -> tuple[list[dict], list[str]]:
    """The rows this tree will have once its landing filed the edits it carries (`inventory_edits.py`), and
    what the filing would refuse of them: a commit that deletes a line repairs the reason that cites it
    in such a file, since no commit of an item writes the store. A named fixture is graded as it is."""
    rows = inventory()
    if os.environ.get("WZ_REASON_INVENTORY"):
        return rows, []
    return inventory_edits.as_filed(rows, root)


def suffix_index(
    paths: list[str], whole_only: frozenset[str] | set[str] = frozenset()
) -> dict[str, set[str]]:
    """Every `/`-boundary suffix of every path, to the paths carrying it.

    Citations are written as SUFFIXES (`interceptor/access_control.rs`), never
    repo-relative, so resolving one means asking which tracked files end that
    way -- and how MANY, which is the whole of rule 3.

    A path in `whole_only` is indexed under its FULL path alone: see `family_derived`.
    """
    idx: dict[str, set[str]] = collections.defaultdict(set)
    for path in paths:
        if not path:
            continue
        if path in whole_only:
            idx[path].add(path)
            continue
        parts = path.split("/")
        for i in range(len(parts)):
            idx["/".join(parts[i:])].add(path)
    return idx


#: The notice a file of the zenoh compatibility family carries when it is upstream's file with a
#: header changed (the family carries upstream's package names; the family notice gate requires it).
DERIVED_FROM_UPSTREAM = re.compile(r"Derived from zenoh[\w-]* \d")


def family_derived(paths: list[str]) -> set[str]:
    """The tracked files that are upstream's own files, carried under the family's names.

    R3699. A citation that names the end of a path of the family is, in every reason of this store, upstream's
    file of that name: reasons cite upstream by the end of its path. The family keeps a file of the
    same name under `crates/wz-zenoh*/src/`, and before it was indexed under every suffix, so the
    day a family file took a name upstream also has, every citation of upstream's file turned into
    a citation of wz's (a line past the end of a 23-line file, or worse, a line inside one). Such a
    file is indexed under its full path only: `crates/wz-zenoh/src/api/session.rs:5` still names
    it, and the same name without the crate's directories names upstream's, as it always did.
    """
    out: set[str] = set()
    for path in paths:
        if not (path.startswith("crates/wz-zenoh") and path.endswith(".rs")):
            continue
        try:
            with open(path, encoding="utf-8", errors="replace") as fh:
                head = "".join(line for _, line in zip(range(40), fh))
        except OSError:
            continue
        if DERIVED_FROM_UPSTREAM.search(head):
            out.add(path)
    return out


def family_gone(ever: list[str], tracked: list[str]) -> set[str]:
    """The files the family's crates had and have no longer, indexed as `family_derived` indexes the
    ones they have: a citation of upstream's file by the end of its path does not turn into one of
    wz's the day the family's file of that name goes. Whether such a file was derived is not read:
    the clone this runs on may hold no blob of the past."""
    now = set(tracked)
    return {
        path for path in ever
        if path.startswith("crates/wz-zenoh") and path.endswith(".rs") and path not in now
    }


def git_paths(args: list[str]) -> list[str]:
    return subprocess.run(
        ["git", *args], capture_output=True, text=True, check=True
    ).stdout.split()


# Trees of other projects' code kept in this repository (`third-party/`, copies a platform
# build carries). A citation into one is upstream's, as one into the upstream checkout is, so
# its paths are neither wz's code now nor wz's code dropped.
FOREIGN_TREES = ("third-party/",)


def wz_paths(paths: list[str]) -> list[str]:
    return [p for p in paths if not p.startswith(FOREIGN_TREES)]


# Open-debt item 674 -- an inventory row's `source` names where its feature
# lives, and a source naming an in-tree path that is gone was graded by nothing:
# this gate read `reason` only, and the upstream gates skip the store. Twelve
# rows pointed at files that had moved (measured on 2026-09-21: 68 in-tree
# sources, 12 not on disk). A source token is IN-TREE when its first component
# is a top-level directory of this tree's tracked files; anything else (an
# upstream path, a plugin's name) is not this arm's to grade. A token with a
# glob character names a FAMILY (`sources/codecs/undecl_*.scxml`) and holds when
# at least one tracked file matches it; a plain token holds when it is a tracked
# file or a directory holding one.
SOURCE_TOKEN = re.compile(r"(?<![\w./*-])([A-Za-z0-9_.-]+/[A-Za-z0-9_./*?\[\]-]+)")
GLOB_CHARS = re.compile(r"[*?\[]")

#: The fewest in-tree source tokens a run may find before it refuses to grade:
#: zero means the reader of `source` lost its subject. `WZ_REASON_SOURCE_FLOOR`
#: replaces it for the selftest's fixtures, whose rows carry no source.
SOURCE_FLOOR = 1


def source_floor() -> int:
    override = os.environ.get("WZ_REASON_SOURCE_FLOOR")
    return int(override) if override else SOURCE_FLOOR


def source_findings(
    rows: list[dict], tracked: list[str], ever: dict[str, set[str]]
) -> tuple[list[str], int]:
    """Findings for every in-tree `source` token that names nothing tracked, and
    how many in-tree tokens were graded."""
    files = set(tracked)
    dirs: set[str] = set()
    for path in tracked:
        parts = path.split("/")
        for i in range(1, len(parts)):
            dirs.add("/".join(parts[:i]))
    top = {p.split("/", 1)[0] for p in tracked if "/" in p}
    findings: list[str] = []
    graded = 0
    for row in rows:
        for m in SOURCE_TOKEN.finditer(row.get("source") or ""):
            token = m.group(1).rstrip(".,;:)")
            if token.split("/", 1)[0] not in top:
                continue
            # Inside a submodule: the index holds the submodule as one entry, so
            # its files are another repository's and not graded here.
            parts = token.split("/")
            if any("/".join(parts[:i]) in files for i in range(1, len(parts))):
                continue
            graded += 1
            if GLOB_CHARS.search(token):
                if not any(fnmatch.fnmatchcase(p, token) for p in tracked):
                    findings.append(
                        f"{row['id']}: source family `{token}` matches no tracked "
                        f"file. Re-point the row's source at where its feature lives now"
                    )
                continue
            plain = token.rstrip("/")
            if plain in files or plain in dirs:
                continue
            had = " (this tree HAD it and dropped or moved it)" if plain in ever else ""
            findings.append(
                f"{row['id']}: source `{token}` is not a tracked file or directory"
                f"{had}. Re-point the row's source at where its feature lives now"
            )
    return findings, graded


def audit(root: Path = Path(".")) -> tuple[list[str], dict[str, int]]:
    rows, refused = filed_inventory(root)
    tracked = wz_paths(git_paths(["ls-files"]))
    derived = family_derived(tracked)
    now = suffix_index(tracked, derived)
    # Every path the history of the tree being graded has ever ADDED, DELETED or
    # RENAMED. A citation whose path is here but not in `now` is one wz used to
    # carry and dropped; a path in neither is upstream's, cited correctly.
    #
    # HEAD's history and not `--all`: the other refs of a clone are not this tree's
    # past. On a machine where several sessions share one repository they include
    # every session's unpushed branch and stash, and a file one of them added (a
    # vendored copy, a crate's first slice) turned a correct upstream citation red
    # on every other session's push, by what that machine happened to hold.
    #
    # `--no-renames`: a rename is the deletion of one name and the addition of the
    # other, so both names are in the set, as the path's first addition put the old
    # one there already. Telling a rename from a pair reads the contents of the two
    # blobs, and the hosted job's clone carries no blob of the past (`gate-provenance`
    # checks out with `filter: blob:none`): with renames found, this one read would
    # fetch blobs of the whole history, one batch per commit.
    past = wz_paths(
        git_paths([
            "log", "HEAD", "--pretty=format:", "--name-only", "--no-renames",
            "--diff-filter=AD",
        ])
    )
    ever = suffix_index(past, derived | family_gone(past, tracked))

    findings, graded = source_findings(rows, tracked, ever)
    findings = refused + findings
    counts = {"total": 0, "unique": 0, "ambiguous": 0, "foreign": 0, "sources": graded}
    for row in rows:
        for m in CITE.finditer(row.get("reason") or ""):
            path, lo, hi = m.group(1), int(m.group(2)), m.group(3)
            counts["total"] += 1
            hits = now.get(path)
            if not hits:
                counts["foreign"] += 1
                if path in ever:
                    findings.append(
                        f"{row['id']}: `{path}:{lo}` names a path this repository "
                        f"HAD and no longer has. The reason has outlived the code "
                        f"it cites -- re-read what it claims and re-cite it, or "
                        f"drop the clause"
                    )
                continue
            if len(hits) > 1:
                counts["ambiguous"] += 1
                continue
            counts["unique"] += 1
            real = next(iter(hits))
            try:
                with open(real, "rb") as fh:
                    length = sum(1 for _ in fh)
            except OSError as exc:
                findings.append(f"{row['id']}: `{real}` is tracked but unreadable ({exc})")
                continue
            top = int(hi) if hi else lo
            if top > length:
                findings.append(
                    f"{row['id']}: `{path}:{top}` points past the end of {real}, "
                    f"which has {length} lines. The file survived and the line did "
                    f"not -- re-read it and re-cite"
                )
    return findings, counts


def main() -> int:
    if "--selftest" in sys.argv[1:]:
        return selftest()
    # THIS GATE'S ONLY INPUT IS THE STORE, and Layer C0 runs on TWO hosted jobs
    # -- one that deliberately does not provision `mnemosyne-cli` (the install
    # was split out to Layers A+B for its ~88s) and one that does and sets
    # `WZ_C0_REQUIRE`. So an absent tool is a SKIP where nothing provisions it
    # and a FAIL where something does, which is this tree's own arming idiom
    # (`gate_provenance_lint`, WZ_A3_REQUIRE / WZ_A5_REQUIRE): a lane that
    # skips where its input IS provisioned is a provisioning regression wearing
    # a green badge.
    #
    # Unlike `gate_provenance_lint` there is no shape half to keep running --
    # every finding here is about an inventory row -- so the skip covers the
    # whole gate, and the armed run is what grades it. Before R2324 this path
    # was an uncaught `FileNotFoundError`, which reddened the unarmed job on
    # every hosted run; it was invisible while a count guard failed earlier in
    # the same layer, and surfaced the moment R2323 fixed that.
    try:
        findings, counts = audit()
    except InventoryUnreadable as exc:
        if os.environ.get("WZ_C0_REQUIRE"):
            print(
                f"reason-citation: FAIL -- required (WZ_C0_REQUIRE set) but the "
                f"store inventory cannot be read ({exc}). A gate that cannot "
                f"read its input must not pass where that input is provisioned.",
                file=sys.stderr,
            )
            return 1
        # STDERR for the reason `gate_provenance_lint` records: run-ci discards
        # this gate's stdout, so a skip announced there is a skip nobody sees.
        print(
            f"reason-citation: SKIPPED -- the store inventory is unreadable "
            f"here ({exc}); the hosted job that provisions mnemosyne-cli runs "
            f"this gate under WZ_C0_REQUIRE",
            file=sys.stderr,
        )
        return 0

    if counts["total"] == 0:
        print(
            "reason-citation: FAIL - no inventory reason carries a file:line "
            "citation at all, so this gate lost its subject. A population of "
            "zero must not read as a pass.",
            file=sys.stderr,
        )
        return 1

    print(
        f"reason-citation: {counts['total']} citation(s) -- "
        f"{counts['unique']} resolve to one tracked file, "
        f"{counts['ambiguous']} ambiguous, {counts['foreign']} foreign to this tree; "
        f"{counts['sources']} in-tree source path(s) graded"
    )
    if counts["sources"] < source_floor():
        findings.append(
            f"{counts['sources']} in-tree source path(s) graded, under the floor of "
            f"{source_floor()}: the reader of `source` lost its subject, and a "
            f"population of zero must not read as a pass"
        )

    baseline = ambiguous_baseline()
    if counts["ambiguous"] > baseline:
        findings.append(
            f"{counts['ambiguous']} citation(s) name a path matching more than one "
            f"tracked file, above the baseline of {baseline}. A citation nobody "
            f"can resolve can never go red, which is the defect this gate is for. "
            f"Write enough of the path to be unique -- do NOT raise the baseline"
        )
    elif counts["ambiguous"] < baseline:
        findings.append(
            f"{counts['ambiguous']} ambiguous citation(s), BELOW the baseline of "
            f"{baseline}. Lower AMBIGUOUS_BASELINE to {counts['ambiguous']} in "
            f"this same commit, or the ratchet stops holding the ground you just "
            f"took"
        )

    if findings:
        print("reason-citation: FAIL", file=sys.stderr)
        for f in findings:
            print(f"  - {f}", file=sys.stderr)
        return 1
    print("reason-citation: ok - every resolvable citation still points at code")
    return 0


# A reason citation that resolves to one live line, for the source arms: each
# needs one so the reason arm passes and only the source arm is under test.
_LIVE = "see scripts/lib/debt_plane_census.py:1"

# Each fixture is a shape the gate must tell apart. `want` is the substring the
# output has to carry; None means the arm must pass.
SELFTEST: tuple[tuple[str, list[dict], int, str | None], ...] = (
    # The cited file is a LONG-TRACKED sibling, deliberately not this gate:
    # `git ls-files` cannot see a file the round has not added yet, so a
    # fixture citing itself fails for a reason that has nothing to do with the
    # rule under test. That is how the first draft of these arms failed.
    (
        "a citation into a live file at a live line passes",
        [{"id": "ok", "reason": "see scripts/lib/debt_plane_census.py:1"}],
        0,
        None,
    ),
    (
        "a citation past the end of a live file fails",
        [{"id": "past", "reason": "see scripts/lib/debt_plane_census.py:999999"}],
        1,
        "points past the end of",
    ),
    (
        "a citation into a path this tree never had is FOREIGN, not a finding",
        [{"id": "up", "reason": "see net/routing/dispatcher/queries.rs:1464"}],
        0,
        None,
    ),
    # THE RULE WITH NOTHING REAL TO CATCH, walked anyway. Nought of the 999
    # live citations names a deleted path, so without this arm rule 2 would
    # never execute and could not be told from one that always passes.
    # `wz-ap-demo/src/link_driver.rs` is a real deletion in this history.
    (
        "a citation into a path wz DELETED is a finding",
        [{"id": "dead", "reason": "see wz-ap-demo/src/link_driver.rs:40"}],
        1,
        "no longer has",
    ),
    # A name the history moved a file away from is one wz HAD as well, read with rename detection
    # off (the move is a deletion and an addition). `wz-capi-core/src/caller_span.rs` moved to
    # `wz-platform` in this history.
    (
        "a citation into a path wz RENAMED away is a finding",
        [{"id": "moved", "reason": "see wz-capi-core/src/caller_span.rs:1"}],
        1,
        "no longer has",
    ),
    # R3699: the family keeps files under names upstream also has. A citation by the END of upstream's
    # path is upstream's, whatever the family file of that name holds; one by the family file's
    # own path is still about it.
    (
        "a citation of upstream's file whose name a family file also ends is FOREIGN",
        # Written in two literals so that this line is not itself a root-less citation of upstream's
        # file, which the anchor gate would count against its budget.
        [{"id": "fam-up", "reason": "see api/" "session.rs:1374"}],
        0,
        None,
    ),
    (
        "a citation by the full path of a family file still resolves, and fails past its end",
        [{"id": "fam-own", "reason": "see crates/wz-zenoh/src/api/session.rs:999999"}],
        1,
        "points past the end of",
    ),
    # `crates/wz-zenoh-ext/tests/querying_subscriber.rs` is a real deletion in this history, of a
    # name upstream's `src/` has too.
    (
        "a citation of upstream's file whose name a family file HAD is FOREIGN",
        [{"id": "gone-up", "reason": "see querying_subscriber" ".rs:465"}],
        0,
        None,
    ),
    (
        "a citation by the full path of a family file that is gone is a finding",
        [{"id": "gone-own", "reason": "see crates/wz-zenoh-ext/tests/querying_subscriber.rs:1"}],
        1,
        "no longer has",
    ),
    (
        "no citation anywhere is a FAILURE, not a pass",
        [{"id": "bare", "reason": "no citation here at all"}],
        1,
        "lost its subject",
    ),
    (
        "an ambiguous suffix is counted, never resolved",
        [{"id": "amb", "reason": "see lib.rs:1 and lib.rs:2"}],
        1,
        "above the baseline of 1",
    ),
    (
        "the ratchet reds when the count FALLS below its baseline",
        [{"id": "one", "reason": "see lib.rs:1"}],
        1,
        "BELOW the baseline",
    ),
    # --- the `source` arm (open-debt item 674) ---
    (
        "a source naming a tracked file holds",
        [{"id": "s-file", "reason": _LIVE, "source": "scripts/lib/debt_plane_census.py"}],
        0,
        None,
    ),
    (
        "a source naming a tracked directory holds",
        [{"id": "s-dir", "reason": _LIVE, "source": "crates/wz-runtime-tokio/src/session at R9"}],
        0,
        None,
    ),
    (
        "a source family with a tracked member holds",
        [{"id": "s-fam", "reason": _LIVE, "source": "sources/codecs/undecl_*.scxml"}],
        0,
        None,
    ),
    (
        "a source family with no member is a finding",
        [{"id": "s-nofam", "reason": _LIVE, "source": "sources/codecs/nosuch_*.scxml"}],
        1,
        "matches no tracked file",
    ),
    (
        "a source naming a path this tree dropped is a finding",
        [{"id": "s-dead", "reason": _LIVE, "source": "crates/wz-ap-demo/src/link_driver.rs"}],
        1,
        "HAD it",
    ),
    (
        "an upstream source is not this arm's to grade",
        # Written in two literals, as the family arm above is, so that this fixture is not itself a
        # bare citation of upstream's file, which the anchor gate would count against its budget.
        [{"id": "s-up", "reason": _LIVE, "source": "zenoh/src/net/routing/dispatcher/" "queries.rs"}],
        0,
        None,
    ),
    (
        "no in-tree source at all is a FAILURE under a floor of one",
        [{"id": "s-none", "reason": _LIVE, "source": "zenoh-acl plugin"}],
        1,
        "in-tree source path(s) graded, under the floor",
    ),
)

# The source arm's floor per fixture: zero for every arm but the one that tests
# the floor, so the reason arms are not failed by rows that carry no source.
SELFTEST_SOURCE_FLOOR = {
    "no in-tree source at all is a FAILURE under a floor of one": "1",
}

# Each arm declares the ambiguity baseline it is judged against, so the ratchet
# is exercised in BOTH directions instead of being switched off for the others.
SELFTEST_BASELINE = {
    "an ambiguous suffix is counted, never resolved": "1",
    "the ratchet reds when the count FALLS below its baseline": "2",
}


def edits_failures() -> list[str]:
    """What fails of the arms on a tree that carries edits of the inventory: `audit` itself, over one row
    whose citation is past the end of a live file."""
    import tempfile
    from unittest import mock

    gone = "scripts/lib/debt_plane_census.py:999999"
    text = ("[[inventory_set]]\nid = \"debt-x\"\nreason_old = '''{}'''\nreason_new = '''debt_plane_census.py:1'''\n"
            "[[inventory_add]]\nid = \"debt-y\"\nstatus = \"active\"\nreason = '''see {}'''\n")
    arms = [
        ("CONTROL: with no edits the citation is a finding", None, ["debt-x: `"]),
        # Red when the reason is graded as the store still holds it.
        ("an edit that takes the citation out repairs it", text.format(gone, _LIVE), []),
        # Red when a new entry is not graded before it is filed.
        ("a new entry's citation is graded", text.format(gone, gone), ["debt-y: `"]),
        ("an edit the filing would refuse is a finding", text.format("no such text", _LIVE),
         ["{path}:3 (reason_old): ", "debt-x: `"]),
    ]
    failed: list[str] = []
    rows = [{"id": "debt-x", "status": "active", "reason": f"see {gone}", "source": None}]
    with tempfile.TemporaryDirectory() as tmp, mock.patch.dict(os.environ), \
            mock.patch(f"{__name__}.inventory", lambda: rows):
        os.environ.pop("WZ_REASON_INVENTORY", None)
        path = Path(tmp, inventory_edits.FOLDER, f"x{inventory_edits.SUFFIX}")
        path.parent.mkdir(parents=True)
        for label, edits, want in arms:
            if edits is not None:
                path.write_text(edits, encoding="utf-8")
            found, _ = audit(Path(tmp))
            ok = len(found) == len(want) and all(
                f.startswith(w.format(path=path)) for f, w in zip(found, want))
            print(f"  {'ok  ' if ok else 'FAIL'}  {label}" + ("" if ok else f": {found}"))
            failed += [] if ok else [label]
    return failed


def selftest() -> int:
    import tempfile

    failures = len(edits_failures())
    for label, rows, want_rc, want_text in SELFTEST:
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as fh:
            json.dump(rows, fh)
            fixture = fh.name
        env = dict(os.environ)
        env["WZ_REASON_INVENTORY"] = fixture
        env["WZ_REASON_AMBIGUOUS_BASELINE"] = SELFTEST_BASELINE.get(label, "0")
        env["WZ_REASON_SOURCE_FLOOR"] = SELFTEST_SOURCE_FLOOR.get(label, "0")
        run = subprocess.run(
            [sys.executable, __file__], capture_output=True, text=True, env=env
        )
        got = run.stdout + run.stderr
        ok = run.returncode == want_rc and (want_text is None or want_text in got)
        if ok:
            print(f"  ok    {label}  (rc={run.returncode})")
        else:
            failures += 1
            print(f"  FAIL  {label}")
            print(f"        want rc={want_rc} and {want_text!r}; got rc={run.returncode}")
            for line in got.splitlines():
                print(f"        | {line}")
        os.unlink(fixture)
    arms = len(SELFTEST) + 4
    print(f"reason-citation selftest: {arms - failures}/{arms} arm(s) pass")
    return 1 if failures else 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
