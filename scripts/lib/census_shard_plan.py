#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh census_shard_plan by every
# caller of the gate. This file stays for the modules that import it until they
# are ported: lib/capability_cost_gate.py, lib/capacity_text_gate.py,
# lib/inline_copies_gate.py, lib/no_panic_gate.py, lib/nondefault_legs.py,
# lib/size_ledger_gate.py.
"""R4576 (no register item) -- which census members a hosted Layer C1cn shard examines,
which test legs a hosted Layer C1bnl shard runs, and which cases a hosted Layer C1cs shard builds.

## Why this exists

The census of `nondefault-tests-gate.sh --census` lists every member twice and is the whole
clock of a C1cn census job. It used to take the members whose position in the member list is
congruent to the shard number. Run 44778189472 measured what that does: the 44 members cost
2,389 s together, and five of them cost 1,483 s (wz-runtime-tokio 569, wz-capi-pico 348,
wz-capi-core 230, wz-session-core 174, wz-capi-c 162). A position says nothing about cost, so
the two shards read 1,047 s and 1,342 s, and run 44790303307 on a slower runner took 97 and
100 percent of the 1800 s budget. No count of shards fixes that while the split ignores cost:
by position over three shards, one shard would hold tokio, capi-pico, session-core, zenoh and
capi-c.

So the split is by measured cost. Each member has a weight in seconds
(`c1cn_census_weights.tsv`), and the members are dealt heaviest first to the least loaded
shard (longest processing time first). Every shard computes the same plan from the same tree,
so the plan is a partition: each member is examined by exactly one shard, whatever the
weights say.

## What the weights may and may not decide

They decide BALANCE only, never COVERAGE. A member with no row is planned at the median weight
and named on stderr; a row for a crate that is no member is named on stderr and ignored. Both
leave every member examined, so neither refuses. A table that drifts shows up as an unbalanced
pair of census jobs, which `job-budget-margin.sh` already reports. The census's key times are
not refreshed by hand: the census prints each one, its run files them into the layer's time
record (`test_sets.py`, deploy/test-sets/times/C1cn.txt), and the census job hands this plan
that record over the table's crate rows (`WZ_CENSUS_TIMES`, then `--weights`).

## The census's units

A member used to be dealt whole, and run 47633449680 read two members past what one job holds
alone: `wz-capi-coop` and `wz-capi-pico` were each the only member of their shard, and each was
cancelled at the 1800 s timeout after 1,625 s and 1,584 s of census with its legs still listing.
No weight splits a member, so the census is dealt in UNITS (`--units`): a member's population
(its listings at default features and with every feature) and each group of its legs that name
one feature set, which build once and so stay in one shard. Each shard lists its units and writes
them out; the verdict (`nondefault-tests-gate.sh --census-join`) reads every shard's units and
judges each member whole.

A unit weighs the sum of its keys' rows: `<crate>:population` for a population, each leg's key
(`--list-legs`) for a group of legs. A key's row is the time the layer's record holds for it, the
time its last run measured. A key with no row is one no run measured, and it takes the largest
row of its kind (a population, a leg) in its crate, else in any crate (`unit_costs`): a guess
below a unit's cost puts it in a shard that is cancelled at its timeout before the unit is
measured, and the next plan guesses again: run 48848967821 lost two of its sixteen shards to
the timeout so, their unfinished units left unmeasured. Only when no key of its kind has a row does a key take
its crate's share, the crate's row (its whole census as the table held it before units) over the
number of the crate's keys, and a crate with no row the median of the crate rows.

## The test legs of Layer C1bnl

The legs of `nondefault-tests-gate.sh --all-legs` were split the same way, by position, and run
45051019628 read its four shards at 869, 1,647, 810 and 995 s of legs, the second at 99 percent
of its 1800 s budget with every leg green: it held the 543 s `wz-capture` leg and the 227 s
`wz-runtime-tokio` one. They are planned here too, as items named by each leg's key (its
package, filter and feature CRC, `--list-legs`), over the layer's record of times
(`nondefault_legs.key_weights`), under the same rule: the weights decide the balance, never which legs run.

## The cases of Layer C1cs

`capability_cost_gate.py --shards N --shard K` calls [`plan`] itself over its size and statement
cases and `c1cs_case_weights.tsv` (`CASE_WEIGHTS`): one job read 1,114 s of its 1200 s budget
at run 45051019628.
"""

from __future__ import annotations

import argparse
import pathlib
import statistics
import sys
from collections.abc import Mapping

HERE = pathlib.Path(__file__).resolve().parent
WEIGHTS = HERE / "c1cn_census_weights.tsv"
CASE_WEIGHTS = HERE / "c1cs_case_weights.tsv"


def read_weights(text: str) -> dict[str, int]:
    weights: dict[str, int] = {}
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        fields = line.split()
        if len(fields) != 2 or not fields[1].isdigit():
            raise ValueError(f"line {number}: {raw!r} is not '<crate> <seconds>'")
        if fields[0] in weights:
            raise ValueError(f"line {number}: {fields[0]} has a second row")
        weights[fields[0]] = int(fields[1])
    return weights


def read_members(text: str) -> list[tuple[str, str]]:
    """`<crate> <tier>` lines, as `nondefault-members.sh --list-members` prints them."""
    members = []
    for raw in text.splitlines():
        fields = raw.split()
        if fields:
            members.append((fields[0], fields[1] if len(fields) > 1 else ""))
    return members


def plan(members: list[tuple[str, str]], weights: dict[str, int], shards: int,
         notes: list[str]) -> list[list[str]]:
    """The members of each shard, dealt heaviest first to the least loaded shard."""
    return _deal(costs(members, weights, notes), shards)


def costs(members: list[tuple[str, str]], weights: dict[str, int], notes: list[str]) -> dict[str, float]:
    """What `plan` weighs each member at: its row, or the median of the members' rows."""
    known = [weights[name] for name, _ in members if name in weights]
    fallback = int(statistics.median(known)) if known else 1
    cost: dict[str, float] = {}
    for name, tier in members:
        if tier == "excluded":
            cost[name] = 0  # the census only names it, it lists nothing
        elif name in weights:
            cost[name] = weights[name]
        else:
            cost[name] = fallback
            notes.append(f"{name} has no weight; planned at the median, {fallback} s")
    names = {name for name, _ in members}
    for name in sorted(set(weights) - names):
        notes.append(f"{name} has a weight but is no member; the row is ignored")
    return cost


def heaviest(cost: Mapping[str, float], shards: int) -> float:
    """What the heaviest shard carries of the items `cost` weighs, dealt to `shards` as the plans deal them."""
    return max(sum(cost[name] for name in part) for part in _deal(cost, shards))


def _deal(cost: Mapping[str, float], shards: int) -> list[list[str]]:
    """The items of each shard, heaviest first to the least loaded shard, ties by name."""
    loads = [0.0] * shards
    out: list[list[str]] = [[] for _ in range(shards)]
    for name in sorted(cost, key=lambda n: (-cost[n], n)):
        target = min(range(shards), key=lambda s: (loads[s], s))
        loads[target] += cost[name]
        out[target].append(name)
    return out


POPULATION = ":population"


def read_units(text: str) -> list[tuple[str, str, list[str]]]:
    """`<unit> <crate> <key>...` lines, as `nondefault-tests-gate.sh` prints the census's units."""
    units: list[tuple[str, str, list[str]]] = []
    seen_units: set[str] = set()
    seen_keys: set[str] = set()
    for number, raw in enumerate(text.splitlines(), 1):
        fields = raw.split()
        if not fields:
            continue
        if len(fields) < 3:
            raise ValueError(f"line {number}: {raw!r} is not '<unit> <crate> <key>...'")
        name, crate, keys = fields[0], fields[1], fields[2:]
        if name in seen_units:
            raise ValueError(f"line {number}: unit {name} is named twice")
        twice = sorted(set(keys) & seen_keys) or sorted({k for k in keys if keys.count(k) > 1})
        if twice:
            # A key weighed in two units would be paid twice and its leg listed twice.
            raise ValueError(f"line {number}: key(s) {twice} belong to a unit already")
        seen_units.add(name)
        seen_keys.update(keys)
        units.append((name, crate, keys))
    return units


def unit_costs(units: list[tuple[str, str, list[str]]], weights: dict[str, int],
               notes: list[str], narrowed: bool = False) -> dict[str, float]:
    """The cost of each census unit, the sum of its keys' rows. A key with no row is one no run has
    measured, and it takes the largest row of the keys of its kind (its crate's population, or a
    leg) in its crate, else in any crate: a guess below what a unit costs lands it in a shard that
    then runs past its budget and is cancelled before the unit is measured, so the next plan
    guesses again, while a guess above costs one shard's spare time until the unit's row is filed.
    Only when no key of its kind has a row does a key take its crate's row over the crate's number
    of keys. `narrowed` is a census of some members only, whose units leave the other crates' rows
    unread without making them stale."""
    keys_of: dict[str, list[str]] = {}
    for _name, crate, keys in units:
        keys_of.setdefault(crate, []).extend(keys)

    def kind(key: str) -> str:
        return POPULATION if key.endswith(POPULATION) else "leg"

    largest: dict[tuple[str, str], int] = {}
    widest: dict[str, int] = {}
    for crate, keys in keys_of.items():
        for key in keys:
            if key in weights:
                largest[crate, kind(key)] = max(largest.get((crate, kind(key)), 0), weights[key])
                widest[kind(key)] = max(widest.get(kind(key), 0), weights[key])
    known = [weights[crate] for crate in keys_of if crate in weights]
    fallback = int(statistics.median(known)) if known else 1
    share: dict[str, float] = {}
    for crate in sorted(keys_of):
        keys = keys_of[crate]
        unweighed = [key for key in keys if key not in weights]
        guessed = [key for key in unweighed if kind(key) not in widest]
        if guessed:
            row = weights.get(crate, fallback)
            if crate not in weights:
                notes.append(f"{crate} has no weight; its units share the median, {fallback} s")
            share[crate] = row / len(keys)
            notes.append(f"{crate}: {len(guessed)} of {len(keys)} key(s) have no row and no key of "
                         f"their kind has one; each takes {row} s / {len(keys)}")
        if len(guessed) < len(unweighed):
            notes.append(f"{crate}: {len(unweighed) - len(guessed)} of {len(keys)} key(s) have no "
                         "row; each takes the largest row of its kind, its crate's or else any")
    every_key = {key for keys in keys_of.values() for key in keys}
    for name in sorted(set(weights) - set(keys_of) - every_key) if not narrowed else []:
        notes.append(f"{name} has a weight but is no unit's crate or key; the row is ignored")

    def weight(crate: str, key: str) -> float:
        if key in weights:
            return float(weights[key])
        if (crate, kind(key)) in largest:
            return float(largest[crate, kind(key)])
        if kind(key) in widest:
            return float(widest[kind(key)])
        return share[crate]

    return {name: sum(weight(crate, key) for key in keys) for name, crate, keys in units}


def plan_units(units: list[tuple[str, str, list[str]]], weights: dict[str, int], shards: int,
               notes: list[str], narrowed: bool = False) -> list[list[str]]:
    """The census units of each shard, dealt by their cost (`unit_costs`)."""
    return _deal(unit_costs(units, weights, notes, narrowed), shards)


def selftest() -> int:
    members = read_members("a all-targets\nb all-targets\nc excluded\nd all-targets\ne all-targets\n")
    weights = read_weights("# comment\na 100\nb 60\nd 50  # trailing\nz 7\n")
    notes: list[str] = []
    parts = plan(members, weights, 2, notes)
    # A partition: every member exactly once.
    flat = sorted(n for part in parts for n in part)
    assert flat == ["a", "b", "c", "d", "e"], flat
    # Heaviest first to the least loaded, ties by name: a 100, b 60, e 60 (the median of the
    # members' weights), d 50, c 0.
    assert parts == [["a", "d"], ["b", "e", "c"]], parts
    # Red if the heaviest is of another deal than the plan's, or of what it does not weigh.
    assert [heaviest(costs(members, weights, []), n) for n in (1, 2, 9)] == [270, 150, 100]
    # The unmeasured member and the stale row are named, not refused.
    assert any(n.startswith("e has no weight") for n in notes), notes
    assert any(n.startswith("z has a weight") for n in notes), notes
    # The plan does not depend on the member order, so every shard computes the same one.
    assert plan(list(reversed(members)), weights, 2, []) == parts
    # One shard holds everything.
    assert sorted(plan(members, weights, 1, [])[0]) == flat
    # More shards than members leaves some empty and still covers all.
    assert sorted(n for p in plan(members, weights, 9, []) for n in p) == flat
    # A malformed table is refused: it would make the weights silently mean nothing.
    for bad in ("a\n", "a x\n", "a 1\na 2\n"):
        try:
            read_weights(bad)
        except ValueError:
            continue
        raise AssertionError(f"accepted {bad!r}")
    # The census's units. a:z has a row, 60, the largest of a's legs, so a:x and a:y take it too.
    # No population has a row, so each takes its crate's row over its keys: a's 100 / 4, and b, with
    # no row, the median of the crate rows (a's 100) / 2. b's leg has no leg of b with a row, so it
    # takes the largest leg of any crate, a:z's 60.
    units = read_units(
        "pop-a a a:population\n"
        "legs-a-0 a a:x a:y\n"
        "legs-a-2 a a:z\n"
        "pop-b b b:population\n"
        "legs-b-3 b b:w\n"
    )
    unit_notes: list[str] = []
    weighed = unit_costs(units, {"a": 100, "a:z": 60, "stale": 3}, unit_notes)
    assert weighed == {"pop-a": 25.0, "legs-a-0": 120.0, "legs-a-2": 60.0, "pop-b": 50.0,
                     "legs-b-3": 60.0}, weighed
    unit_parts = plan_units(units, {"a": 100, "a:z": 60, "stale": 3}, 2, [])
    assert sorted(n for p in unit_parts for n in p) == sorted(u[0] for u in units), unit_parts
    # legs-a-0 at 120, legs-a-2 and legs-b-3 at 60 to the other, pop-b at 50 to the first on the
    # tie, pop-a at 25 to the lighter second.
    assert unit_parts == [["legs-a-0", "pop-b"], ["legs-a-2", "legs-b-3", "pop-a"]], unit_parts
    assert any(n.startswith("b has no weight") for n in unit_notes), unit_notes
    assert any(n.startswith("a: 1 of 4 key(s) have no row and no key") for n in unit_notes), unit_notes
    assert any(n.startswith("a: 2 of 4 key(s) have no row; each takes the largest") for n in unit_notes), \
        unit_notes
    assert any(n.startswith("stale has a weight") for n in unit_notes), unit_notes
    # A population with a row is the largest of its kind, so a crate whose population no run
    # measured takes it, and a leg takes its own crate's largest before any other crate's.
    measured = unit_costs(units, {"a:population": 40, "a:x": 70, "b:w": 10}, [])
    assert measured == {"pop-a": 40.0, "legs-a-0": 140.0, "legs-a-2": 70.0, "pop-b": 40.0,
                        "legs-b-3": 10.0}, measured
    # A census narrowed to some members reads no other crate's row, and calls none of them stale.
    narrowed_notes: list[str] = []
    assert plan_units(units, {"a": 100, "a:z": 60, "stale": 3}, 2, narrowed_notes,
                      narrowed=True) == unit_parts
    assert not any("stale" in n for n in narrowed_notes), narrowed_notes
    # The order the units arrive in does not move the plan, so every shard computes the same one.
    assert plan_units(list(reversed(units)), {"a": 100, "a:z": 60}, 2, []) == unit_parts
    # A unit named twice, a key in two units, or a line with no key is refused: each would make the
    # partition pay or list something twice, or plan a unit that lists nothing.
    for bad in ("u a a:1\nu a a:2\n", "u a a:1\nv a a:1\n", "u a\n", "u a a:1 a:1\n"):
        try:
            read_units(bad)
        except ValueError:
            continue
        raise AssertionError(f"accepted {bad!r}")
    # The committed tables read.
    read_weights(WEIGHTS.read_text(encoding="utf-8"))
    read_weights(CASE_WEIGHTS.read_text(encoding="utf-8"))
    print("census-shard-plan selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--shards", type=int)
    parser.add_argument("--shard", type=int)
    parser.add_argument("--weights", type=pathlib.Path, default=WEIGHTS)
    parser.add_argument("--units", action="store_true",
                        help="stdin holds the census's units, not its members")
    parser.add_argument("--narrowed", action="store_true",
                        help="the units are some members' only: no row is stale for lack of one")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.shards is None or args.shard is None or not 0 <= args.shard < args.shards:
        print("census-shard-plan: FAIL -- give --shards N and --shard K with 0 <= K < N",
              file=sys.stderr)
        return 2
    try:
        weights = read_weights(args.weights.read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        print(f"census-shard-plan: FAIL -- {args.weights}: {err}", file=sys.stderr)
        return 2
    if args.units:
        try:
            units = read_units(sys.stdin.read())
        except ValueError as err:
            print(f"census-shard-plan: FAIL -- the units on stdin: {err}", file=sys.stderr)
            return 2
        if not units:
            print("census-shard-plan: FAIL -- no units on stdin", file=sys.stderr)
            return 2
        unit_notes: list[str] = []
        unit_parts = plan_units(units, weights, args.shards, unit_notes, narrowed=args.narrowed)
        for note in unit_notes:
            print(f"census-shard-plan: {note}", file=sys.stderr)
        for name in unit_parts[args.shard]:
            print(name)
        return 0
    members = read_members(sys.stdin.read())
    if not members:
        print("census-shard-plan: FAIL -- no members on stdin", file=sys.stderr)
        return 2
    notes: list[str] = []
    parts = plan(members, weights, args.shards, notes)
    for note in notes:
        print(f"census-shard-plan: {note}", file=sys.stderr)
    for name in parts[args.shard]:
        print(name)
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
