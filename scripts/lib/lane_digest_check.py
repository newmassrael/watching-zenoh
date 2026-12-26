#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4654 (no register item) -- what Layer C0ld holds of the lane reader (`lane_digest.py`) over this repository.

    python3 scripts/lib/lane_digest_check.py --check
        Every declared lane of HEAD has a digest and names what HEAD holds, and no presubmit lane is
        opaque. A line added to one crate's tests moves some unit and none of `UNMOVED`; a change of
        the test records moves no unit but `RECORD_READERS`; each program of `PROGRAMS` and `KEYED`
        has a key and none of `UNKEYED` has one. Each unit that moves and may not is explained. Prints
        the check's seconds and where they went.
    python3 scripts/lib/lane_digest_check.py --check --only UNIT,...
        The last two alone, the records' asked of those units: minutes where the whole is an hour.

A module of its own, imported by none: the reader counts what a module names for each unit that reads
the module, and many read `lane_digest.py` whole. The records and programs this check names would be
read by each of them, and every landing that files a record would ask them all again. The guards and
their fixtures are `lane_digest.py`'s.
"""

from __future__ import annotations

import argparse
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lane_digest  # noqa: E402

#: The change this check plans at HEAD to guard the selection: a line added to each integration
#: test of one crate, which builds nothing but that crate's tests. None of these is moved by it: a
#: lint that reads python alone; the selftest of a module that imports the configuration reader,
#: whose top-level paths join the root with crates/ for readers that selftest never calls; and
#: one that asks cargo about the graph, which reads that a test is there and not what it holds.
TESTS = "crates/wz-session-mcu/tests"
UNMOVED = ("C0:python_floor_lint", "C0:doc_rows.selftest", "C0:build_normalization.selftest")
#: The programs a plan runs for a value a lane captures whose output this check holds kept across a
#: change to a crate's source (`lane_digest._guard_programs`), each a path and the words it is given: each
#: reads the tree's declarations, or asks cargo about the graph, alone.
PROGRAMS = ("scripts/wz-verify.sh nostd_workspace_members",)
#: The runs this check holds keyed, each printing what it reads of the tree's declarations (the
#: platform declaration reads crate sources too): a plan reads each back while those stand.
KEYED = ("scripts/lib/wz_package.py --required-platforms", "scripts/lib/wz_package.py --lane-plan linux-x86_64-glibc",
                "scripts/lib/no_allocator_link_gate.py --zephyr-build-values",
                "scripts/lib/offline_build.py --firmware-field mcu-admin-node target",
                "scripts/lib/fuzz_seeds.py --reads pcap", "scripts/lib/wz_config.py --build-cargo-args coop",
                "scripts/lib/wz_config.py --resolve-build pico")
#: The runs this check holds keyless: what each prints is the machine's (its environment), which no
#: key of the tree holds.
UNKEYED = ("scripts/lib/wz_package.py --ready", "scripts/lib/wz_config.py --pico-config-h query")
SOURCE = "crates/wz-session-core/src/lib.rs"


#: The test records (`scripts/lib/test_sets.py`): a verification run commits pending files there and
#: every landing folds them, so a lane that read them would run again after each, for nothing; the
#: layers print what they ran and the judgement against the records is made outside the lanes. The
#: change this check plans writes a record, a removal, a pending file of each kind and a timing.
RECORDS = ("deploy/test-sets/C1ay.txt", "deploy/test-sets/removed.toml",
                  "deploy/test-sets/pending/C1ay.000000000000.txt",
                  "deploy/test-sets/pending/gone/C1ay.000000000000.txt",
                  "deploy/test-sets/times/C1cn.txt", "deploy/test-sets/pending/times/C1cn.000000000000.txt",
                  "deploy/test-sets/times/C1bnl.txt", "deploy/test-sets/pending/times/C1bnl.000000000000.txt")
#: The units that read the records on purpose: the static legs that hold the tables' form, the
#: completeness criterion that counts a suite's recorded tests, and the paths a landing's filing of
#: them writes, each a part of C0 named by its first leg; the part whose gate lists deploy/ for its
#: Kconfig files; the selftests of the landing's preflight and of what makes ready for it, which hand
#: git the paths each gate of a tip judges by; and the lane of this check, which plans a change of
#: them. The first must move, or the change is not one the planner sees and the guard holds nothing.
RECORD_READERS = ("C0:test_sets.selftest", "C0:completeness_gate.selftest",
                  "C0:derive_outputs_gate.selftest", "C0:ssot_config_default_gate.selftest",
                  "C0:land_preflight.selftest", "C0:land_making.selftest", "C0ld")
#: A file no unit names: the units its addition moves read the whole tree, and move for any change.
ANY = ".lane-digest-guard-any-change"


def _fixed(channel: str | None) -> dict[str, str]:
    return {"rustc": "check", "cargo": "check", "cc": "check", "python": "check", "machine": "check"}


def _programs(root: Path, ctx: lane_digest.Ctx) -> int:
    return lane_digest._guard_programs(root, ctx, programs=PROGRAMS, source=SOURCE, keyed=KEYED, unkeyed=UNKEYED,
                                       env_reader=_fixed)


def check_only(root: Path, units: tuple[str, ...]) -> int:
    """The record guard asked of `units` and the program guard."""
    try:
        ctx = lane_digest.context(root, "HEAD")
    except lane_digest.DigestError as err:
        print(f"lane_digest: FAIL -- {err}", file=sys.stderr)
        return 1
    failed = lane_digest._guard_records(root, ctx, paths=RECORDS, readers=RECORD_READERS, any_path=ANY, only=units)
    failed += _programs(root, ctx)
    print(f"lane_digest: {len(units)} unit(s) and {len(PROGRAMS + KEYED + UNKEYED)} program(s) asked, {failed} finding(s); "
          "no other unit was asked")
    return 1 if failed else 0


def check(root: Path) -> int:
    """Every declared lane of HEAD has a digest, read with a fixed machine so the check asks the
    tree and not this host, every entry names what HEAD holds, and no presubmit lane is opaque; prints how many lanes are opaque,
    each a debt of its entry."""
    try:
        ctx = lane_digest.context(root, "HEAD")
    except lane_digest.DigestError as err:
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
        units = [lane_digest._split_id(u["name"]) for u in lane_digest._planned(root, "HEAD")[1]]
    except (lane_digest.DigestError, lane_digest.lane_graph.GraphError, lane_digest.GitError):
        units = []  # the guard's own plan says why
    step("planning")
    asked = lane_digest._asked_of_lanes(list(ctx.dispatch), units)
    lane_digest.analyse_all(ctx, [pair for pairs in asked.values() for pair in pairs] + units)
    step("analysing")
    for lane, pairs in asked.items():
        try:
            recs = [lane_digest.record(root, "HEAD", lane if part is None else f"{lane}:{part}", env_reader=_fixed)
                    for _, part in pairs]
        except (lane_digest.DigestError, lane_digest.lane_graph.GraphError, KeyError) as err:
            print(f"lane_digest: FAIL -- lane {lane}: {err}", file=sys.stderr)
            failed += 1
            continue
        why = list(dict.fromkeys(reason for rec in recs for reason in rec["opaque"]))
        if why:
            opaque[lane] = why
    for finding in (lane_digest.declaration_findings(ctx.decls, ctx.tree, ctx.spaces)
                    + lane_digest.tier_findings(ctx.decls, opaque)):
        print(f"lane_digest: FAIL -- {finding}", file=sys.stderr)
        failed += 1
    step("digesting the lanes")
    failed += lane_digest._guard_selection(root, ctx, tests_dir=TESTS, unmoved=UNMOVED)
    step("the selection guard")
    failed += lane_digest._guard_records(root, ctx, paths=RECORDS, readers=RECORD_READERS, any_path=ANY,
                                         opaque=tuple(opaque))
    step("the record guard")
    failed += _programs(root, ctx)
    step("the program guard")
    print(f"lane_digest: the check took {time.monotonic() - began:.1f} s: "
          + ", ".join(f"{what} {seconds:.1f}" for what, seconds in steps), file=sys.stderr)
    if failed:
        return 1
    print(f"lane_digest: OK -- {len(ctx.dispatch)} lane(s) digested at HEAD; {len(opaque)} opaque "
          f"(always selected): {' '.join(opaque) or 'none'}")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="what Layer C0ld holds of the lane reader over this repository")
    ap.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    ap.add_argument("--check", action="store_true", required=True)
    ap.add_argument("--only", metavar="UNIT,...")
    args = ap.parse_args()
    only = tuple(unit for unit in (args.only or "").split(",") if unit)
    if args.only is not None and not only:
        ap.error("--only names no unit")
    try:
        return check_only(args.root, only) if only else check(args.root)
    finally:
        print(lane_digest.report(), file=sys.stderr)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
