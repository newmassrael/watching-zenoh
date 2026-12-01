#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4802 (no register item) -- the legs of `nondefault-tests-gate.sh` as BUILD KEYS: what cargo
compiles for a leg, so that a key is compiled once and its legs run on what it built.

The design is `docs/design/nondefault-build-once.md`. The gate keeps the tables and the row
checks, one spelling of a leg; it hands this module one record per leg it runs
(`emit_leg_records`), and this module plans them.

## A build key

What cargo compiles for a leg is fixed by its package, `--no-default-features` or not, its
feature SET (the order a row spells it in changes nothing cargo builds) and the `@env` words
it builds in, on the gate's one profile and host. Legs that agree on those share one build; the
filter only selects among what it built. A key's TARGETS are the union of its legs': every test
target when a leg names none (`cargo test`'s default selection), else exactly the targets its
legs name. Its id is the package and the CRC of that spelling, so it does not move when rows do.

## Shards take keys

`WZ_LEGS_SHARDS` jobs split the KEYS, dealt by `census_shard_plan.plan` (heaviest first to the
least loaded shard), so no key is compiled by two shards. A key's weight is the sum of its legs'
weights in `c1bnl_leg_weights.tsv`; a leg with no row weighs the median of those that have one,
and is named. Every shard computes the same plan from the same records.

## What `plan` refuses

Its own plan, when a leg is in no key or in two, when a leg disagrees with its key on what cargo
builds, or when a key's targets miss a leg's target: each would run a leg on a build that is not
its own.
"""

from __future__ import annotations

import argparse
import shlex
import statistics
import sys
import zlib
from dataclasses import dataclass
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import census_shard_plan  # noqa: E402  (a sibling: the one rule that deals items to shards)

#: The fields of a record, as `emit_leg_records` writes them.
FIELDS = ("idx", "key", "scope", "pkg", "env", "features", "filter", "skips", "label")
#: What joins the arguments of one field.
US = "\x1f"
#: The profile and host every key of this gate is built for, written into the key so a leg on
#: another one would be another key.
PROFILE = "test"
HOST = "host"


@dataclass(frozen=True)
class Leg:
    idx: int
    key: str
    scope: str
    pkg: str
    env: tuple[str, ...]
    features: tuple[str, ...]
    filter: tuple[str, ...]
    skips: tuple[str, ...]
    label: str


@dataclass(frozen=True)
class Spelling:
    """What cargo compiles for a leg, its targets aside."""

    pkg: str
    no_default: bool
    features: tuple[str, ...]
    env: tuple[str, ...]


@dataclass(frozen=True)
class Key:
    id: str
    spelling: Spelling
    targets: tuple[str, ...] | None
    legs: tuple[Leg, ...]


def parse_records(text: str) -> list[Leg]:
    legs: list[Leg] = []
    for number, line in enumerate(text.splitlines(), 1):
        if not line:
            continue
        fields = line.split("\t")
        if len(fields) != len(FIELDS):
            raise ValueError(f"record {number} has {len(fields)} fields, not {len(FIELDS)}")

        def args(field: str) -> tuple[str, ...]:
            return tuple(field.split(US)) if field else ()

        legs.append(Leg(int(fields[0]), fields[1], fields[2], fields[3], args(fields[4]),
                        args(fields[5]), args(fields[6]), args(fields[7]), fields[8]))
    return legs


def spelling(leg: Leg) -> Spelling:
    no_default = False
    names: set[str] = set()
    words = list(leg.features)
    while words:
        word = words.pop(0)
        if word == "--no-default-features":
            no_default = True
        elif word == "--features" and words:
            names.update(n for n in words.pop(0).split(",") if n)
        else:
            raise ValueError(f"leg {leg.key}: feature argument {word!r} is none this plan knows")
    return Spelling(leg.pkg, no_default, tuple(sorted(names)), tuple(sorted(leg.env)))


def key_id(s: Spelling) -> str:
    canon = "\n".join((s.pkg, "no-default" if s.no_default else "default", ",".join(s.features),
                       " ".join(s.env), PROFILE, HOST))
    return f"{s.pkg}:{zlib.crc32(canon.encode()):08x}"


def leg_target(leg: Leg) -> str | None:
    """The test target a leg names (`--test <target>` first in its filter), or None for all."""
    if leg.filter and leg.filter[0] == "--test":
        if len(leg.filter) < 2:
            raise ValueError(f"leg {leg.key}: --test names no target")
        return leg.filter[1]
    return None


def group(legs: list[Leg]) -> list[Key]:
    by: dict[Spelling, list[Leg]] = {}
    for leg in legs:
        by.setdefault(spelling(leg), []).append(leg)
    keys = []
    for s, members in by.items():
        named = [leg_target(leg) for leg in members]
        targets = None if None in named else tuple(sorted({t for t in named if t is not None}))
        keys.append(Key(key_id(s), s, targets, tuple(sorted(members, key=lambda leg: leg.idx))))
    ids = [k.id for k in keys]
    if len(set(ids)) != len(ids):
        raise ValueError("two build keys share an id: the CRC of their spellings collides")
    return sorted(keys, key=lambda k: k.id)


def check_plan(legs: list[Leg], keys: list[Key]) -> list[str]:
    problems = []
    seen: dict[int, str] = {}
    for key in keys:
        for leg in key.legs:
            if leg.idx in seen:
                problems.append(f"leg {leg.key} is in key {seen[leg.idx]} and in key {key.id}")
            seen[leg.idx] = key.id
            if spelling(leg) != key.spelling:
                problems.append(f"leg {leg.key} builds otherwise than its key {key.id}")
            target = leg_target(leg)
            if key.targets is not None and (target is None or target not in key.targets):
                problems.append(f"key {key.id} does not build the target of leg {leg.key}")
    for leg in legs:
        if leg.idx not in seen:
            problems.append(f"leg {leg.key} is in no key")
    return problems


def build_argv(key: Key) -> list[str]:
    s = key.spelling
    argv = ["test", "-p", s.pkg]
    if s.no_default:
        argv.append("--no-default-features")
    if s.features:
        argv += ["--features", ",".join(s.features)]
    for target in key.targets or ():
        argv += ["--test", target]
    return argv + ["--no-run", "--message-format=json-render-diagnostics"]


def leg_argv(leg: Leg) -> list[str]:
    """The `cargo test` arguments of a leg, as the gate's run loop spelled them."""
    argv = ["test", "-p", leg.pkg, *leg.features, *leg.filter, "--quiet"]
    if leg.skips:
        argv += ["--", *leg.skips]
    return argv


def shown(env: tuple[str, ...], argv: list[str]) -> str:
    head = f"env {' '.join(env)} " if env else ""
    return head + "cargo " + shlex.join(argv)


def key_weights(keys: list[Key], leg_weights: dict[str, int],
                notes: list[str]) -> dict[str, int]:
    known = [leg_weights[leg.key] for k in keys for leg in k.legs if leg.key in leg_weights]
    fallback = int(statistics.median(known)) if known else 1
    weights = {}
    for key in keys:
        total = 0
        for leg in key.legs:
            if leg.key in leg_weights:
                total += leg_weights[leg.key]
            else:
                total += fallback
                notes.append(f"{leg.key} has no weight; planned at the median, {fallback} s")
        weights[key.id] = total
    return weights


def deal(keys: list[Key], weights: dict[str, int], shards: int) -> dict[str, int]:
    """The shard of each key."""
    parts = census_shard_plan.plan([(k.id, "all-targets") for k in keys], weights, shards, [])
    return {kid: shard for shard, part in enumerate(parts) for kid in part}


def build_order(keys: list[Key], weights: dict[str, int]) -> list[Key]:
    """A shard's keys in the order it builds them: a package's keys together, since they share
    most units, the heaviest package first and its heaviest key first."""
    per_pkg: dict[str, int] = {}
    for key in keys:
        per_pkg[key.spelling.pkg] = per_pkg.get(key.spelling.pkg, 0) + weights[key.id]
    return sorted(keys, key=lambda k: (-per_pkg[k.spelling.pkg], k.spelling.pkg,
                                       -weights[k.id], k.id))


def plan_lines(legs: list[Leg], keys: list[Key], owner: dict[str, int],
               weights: dict[str, int], shards: int) -> list[str]:
    lines = []
    for shard in range(shards):
        mine = [k for k in keys if owner[k.id] == shard]
        for position, key in enumerate(build_order(mine, weights)):
            targets = "*" if key.targets is None else ",".join(key.targets)
            lines.append("\t".join(("key", key.id, str(shard), str(position),
                                    shown(key.spelling.env, build_argv(key)), targets)))
    of_leg = {leg.idx: key.id for key in keys for leg in key.legs}
    for leg in sorted(legs, key=lambda leg: leg.idx):
        lines.append("\t".join(("leg", leg.key, of_leg[leg.idx], leg.scope, leg.label,
                                shown(leg.env, leg_argv(leg)))))
    return lines


def planned(records: Path, weights_file: Path, shards: int,
            notes: list[str]) -> tuple[list[Leg], list[Key], dict[str, int], dict[str, int]]:
    legs = parse_records(records.read_text(encoding="utf-8"))
    if not legs:
        raise ValueError("no leg to plan")
    keys = group(legs)
    problems = check_plan(legs, keys)
    if problems:
        raise ValueError("the plan is refused: " + "; ".join(problems))
    weights = key_weights(keys, census_shard_plan.read_weights(
        weights_file.read_text(encoding="utf-8")), notes)
    return legs, keys, weights, deal(keys, weights, shards)


def selftest() -> int:
    def rec(idx, key, pkg, feats, filt="", env="", skips="", scope="hook"):
        return "\t".join((str(idx), key, scope, pkg, env, feats, filt, skips, f"label {key}"))

    text = "\n".join((
        rec(0, "a:*:1", "a", US.join(("--features", "x,y"))),
        rec(1, "a:m:::2", "a", US.join(("--features", "y,x")), "m::", skips=US.join(("--skip", "t"))),
        rec(2, "a:--test=f:3", "a", US.join(("--features", "x")), US.join(("--test", "f"))),
        rec(3, "a:--test=g:3", "a", US.join(("--features", "x")), US.join(("--test", "it", "files::g::"))),
        rec(4, "a:*:4", "a", US.join(("--features", "x")), env="WZ_A=off"),
        rec(5, "b:*:5", "b", US.join(("--no-default-features", "--features", "z"))),
    )) + "\n"
    legs = parse_records(text)
    assert [leg.idx for leg in legs] == [0, 1, 2, 3, 4, 5], legs
    keys = group(legs)
    # A feature set spelled in two orders is one build; an env word makes another.
    assert len(keys) == 4, keys
    by_first = {k.legs[0].idx: k for k in keys}
    assert [leg.idx for leg in by_first[0].legs] == [0, 1] and by_first[0].targets is None
    # Legs that each name a target build exactly the union of the targets.
    assert by_first[2].targets == ("f", "it"), by_first[2]
    assert by_first[4].spelling.env == ("WZ_A=off",) and by_first[4].id != by_first[2].id
    assert by_first[5].spelling.no_default and by_first[5].spelling.features == ("z",)
    assert not check_plan(legs, keys)
    # The plan refuses a leg in no key, a leg on another key's build, and a target not built.
    assert any("in no key" in p for p in check_plan(legs, keys[1:])), check_plan(legs, keys[1:])
    stray = Key(by_first[2].id, by_first[2].spelling, ("f",), by_first[2].legs)
    assert any("does not build the target" in p
               for p in check_plan(legs, [stray] + [k for k in keys if k is not by_first[2]]))
    moved = Key(by_first[5].id, by_first[5].spelling, None, by_first[5].legs + (legs[0],))
    problems = check_plan(legs, [moved] + [k for k in keys if k is not by_first[5]])
    assert any("builds otherwise" in p for p in problems), problems
    assert any("is in key" in p for p in problems), problems
    # The build and the legs are spelled as cargo is called.
    assert build_argv(by_first[0]) == ["test", "-p", "a", "--features", "x,y", "--no-run",
                                       "--message-format=json-render-diagnostics"]
    assert build_argv(by_first[2])[3:7] == ["x", "--test", "f", "--test"], build_argv(by_first[2])
    assert leg_argv(legs[1]) == ["test", "-p", "a", "--features", "y,x", "m::", "--quiet",
                                 "--", "--skip", "t"]
    assert shown(legs[4].env, leg_argv(legs[4])) == "env WZ_A=off cargo test -p a --features x --quiet"
    # A key weighs its legs; an unweighed leg weighs the median and is named.
    notes: list[str] = []
    weights = key_weights(keys, {"a:*:1": 10, "a:m:::2": 30, "a:--test=f:3": 4, "b:*:5": 6}, notes)
    assert weights[by_first[0].id] == 40 and weights[by_first[4].id] == 8, weights
    assert sorted(notes) == ["a:*:4 has no weight; planned at the median, 8 s",
                             "a:--test=g:3 has no weight; planned at the median, 8 s"], notes
    # Shards take whole keys, every key once, the same whatever the order of the keys.
    for shards in (1, 2, 3, 9):
        owner = deal(keys, weights, shards)
        assert sorted(owner) == sorted(k.id for k in keys) and owner == deal(keys[::-1], weights, shards)
    # A shard builds a package's keys together, the heavier package first.
    order = build_order(keys, weights)
    assert [k.spelling.pkg for k in order] == ["a", "a", "a", "b"], order
    assert order[0] is by_first[0], order
    # The leg lines are the legs' keys in table order, as --list-legs prints them.
    lines = plan_lines(legs, keys, deal(keys, weights, 2), weights, 2)
    assert [ln.split("\t")[1] for ln in lines if ln.startswith("leg\t")] == [leg.key for leg in legs]
    assert sum(ln.startswith("key\t") for ln in lines) == 4, lines
    # A record of the wrong shape and a feature argument the plan does not know are refused.
    for bad in ("1\t2\n", rec(0, "c", "c", "--all-features") + "\n"):
        try:
            group(parse_records(bad))
        except ValueError:
            continue
        raise AssertionError(f"accepted {bad!r}")
    print("nondefault-legs selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--selftest", action="store_true")
    sub = parser.add_subparsers(dest="mode")
    for mode in ("plan", "shard"):
        p = sub.add_parser(mode)
        p.add_argument("--records", type=Path, required=True)
        p.add_argument("--shards", type=int, default=1)
        p.add_argument("--shard", type=int, default=0)
        p.add_argument("--weights", type=Path, required=True)
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.mode is None:
        parser.error("give --selftest or a mode")
    if args.shards < 1 or not 0 <= args.shard < args.shards:
        print("nondefault-tests: FAIL -- the shard is not one of a positive count", file=sys.stderr)
        return 2
    notes: list[str] = []
    try:
        legs, keys, weights, owner = planned(args.records, args.weights, args.shards, notes)
    except (OSError, ValueError) as err:
        print(f"nondefault-tests: FAIL -- {err}", file=sys.stderr)
        return 1
    for note in notes:
        print(f"nondefault-legs: {note}", file=sys.stderr)
    if args.mode == "plan":
        print("\n".join(plan_lines(legs, keys, owner, weights, args.shards)))
        return 0
    mine = sorted(leg.idx for k in keys if owner[k.id] == args.shard for leg in k.legs)
    print("\n".join(str(i) for i in mine))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
