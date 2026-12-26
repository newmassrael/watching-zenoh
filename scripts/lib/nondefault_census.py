#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the verdict of `nondefault-tests-census.sh`: a test that only a feature
build reaches, that no leg of the non-default table runs, no row of its SKIPS excuses and the sources do not
say is owed a leg is a finding.

    nondefault_census.py --join DIR --legs FILE --skips FILE --owed FILE    the verdict over DIR
    nondefault_census.py --populations DIR --skips FILE    the rows of SKIPS alone, over DIR's populations
    nondefault_census.py --selftest

That script lists what each member holds and calls this module, which builds and runs nothing. It reads:

    DIR/members.<shard>       the member set each shard of the census read, a line `<crate> <tier>` each
    DIR/units/pop-<crate>/    a crate's population: `d`, its tests at default features, `a`, its tests with its
                              features, and `status`, written last, `ok` or `fail`
    DIR/legs/*.names          what each leg listed when Layer C1bnl ran it (`nondefault_legs.py`, "The names a
                              run listed")
    --legs, --skips           the table's legs, `<key>|<package>|<scope>|<features>|<filter>|<handoffs>`, and the
                              SKIPS rows, `<package>|<test>|<why>`, as the script reads them
    --owed                    `<package> <test> ...` lines, what `leg_filter_gate.py --owed` prints

A crate's tests in question are those of `a` that `d` lacks. What nobody read is never a pass and never a
claim that nothing runs a test: a population that did not arrive, and a test in no leg heard while the names of
a leg of its crate did not arrive, are said to be not judged, and are red. A crate each of whose tests some leg
heard runs is judged whatever the others came to.
"""

from __future__ import annotations

import argparse
import sys
import tempfile
from collections.abc import Iterable
from pathlib import Path
from typing import NamedTuple

FAIL = "nondefault-tests: FAIL -- "
#: The tiers of the member set (`nondefault-features-gate.sh --list-members`) with no population, and why.
#: A `lib-only` member's legs still run: what is not checked is that no test of it is claimed by none.
UNLISTED = {
    "excluded": "gate 7 excludes it from all-features",
    "lib-only": "gate 7 checks it lib-only (its tests do not build with every feature on), so its feature-only "
                "tests are not derived",
}


class Unread(Exception):
    """What the shards handed on is no one census."""


class Population(NamedTuple):
    #: `ok`, `fail` for one whose crate did not list, None for one that did not arrive.
    status: str | None
    default: frozenset[str] = frozenset()
    every: frozenset[str] = frozenset()

    @property
    def only(self) -> frozenset[str]:
        """The tests only a feature build reaches."""
        return self.every - self.default


class Leg(NamedTuple):
    key: str
    package: str
    #: The tests it hands to another leg of its package.
    hands: tuple[str, ...]


class Verdict(NamedTuple):
    out: list[str]
    err: list[str]


def read_legs(text: str) -> list[Leg]:
    legs = []
    for line in text.splitlines():
        key, package, _scope, _features, _filter, hands = line.split("|")
        legs.append(Leg(key, package, tuple(h for h in "".join(hands.split()).split(",") if h)))
    return legs


def read_skips(text: str) -> list[tuple[str, str]]:
    return [(package, test) for package, test, _why in (line.split("|", 2) for line in text.splitlines() if line)]


def read_names(texts: Iterable[str]) -> dict[str, set[str]]:
    """The tests each leg listed, by its key. A block without its last line, or with another count of tests than
    that line states, was cut, and its leg is not heard."""
    heard: dict[str, set[str]] = {}
    for text in texts:
        key, names = None, []
        for line in text.splitlines():
            word, _, rest = line.partition(" ")
            if word == "leg":
                key, names = rest, []
            elif word == "test" and key is not None:
                names.append(rest)
            else:
                if word == "end" and key is not None and rest == f"{key} {len(names)}":
                    heard.setdefault(key, set()).update(names)
                key = None
    return heard


def read_members(at: Path) -> dict[str, str]:
    """The tier of each member, which every shard read alike."""
    files = sorted(at.glob("members.*"))
    if not files:
        raise Unread(f"{at} holds no census shard's units (no members.* file): no shard handed anything on, so no "
                     "member is judged.")
    first, *others = [(f.name, f.read_text(encoding="utf-8")) for f in files]
    for name, text in others:
        if text != first[1]:
            raise Unread(f"the census shards read different member sets ({first[0]}, {name}): their units are no "
                         "partition of one census.")
    return {crate: tier for crate, tier in (line.split() for line in first[1].splitlines() if line.strip())}


def read_populations(at: Path, members: dict[str, str]) -> dict[str, Population]:
    def tests(path: Path) -> frozenset[str]:
        return frozenset(line for line in path.read_text(encoding="utf-8").splitlines() if line)

    held = {}
    for crate in (c for c, tier in members.items() if tier not in UNLISTED):
        unit = at / "units" / f"pop-{crate}"
        status = (unit / "status").read_text(encoding="utf-8").strip() if (unit / "status").is_file() else None
        held[crate] = Population("ok", tests(unit / "d"), tests(unit / "a")) if status == "ok" else Population(status)
    return held


def judge_skips(populations: dict[str, Population], skips: list[tuple[str, str]]) -> list[str]:
    """What is wrong with the rows of SKIPS. A population that did not list or arrive is refused where that is
    said, and its crate's rows are not reported a second time."""
    err = []
    for package, test in skips:
        held = populations.get(package)
        if held is None:
            err.append(f"{FAIL}SKIPS names {package} {test}, but the census never examined that package, so nothing "
                       "checked the row is still true. Drop it, or make the package a member.")
        elif held.status == "ok" and test not in held.every:
            err.append(f"{FAIL}SKIPS names {package} {test}, which no longer exists at --all-features. A renamed or "
                       "deleted test must not leave its excuse behind. Drop the row.")
        elif held.status == "ok" and not held.only:
            err.append(f"{FAIL}SKIPS names {package} {test}, and no test of that package needs a feature build. "
                       "Drop the row.")
    return err


def judge_crate(crate: str, held: Population, legs: list[Leg], heard: dict[str, set[str]], skipped: set[str],
                owed: set[str]) -> Verdict:
    """The verdict of one crate whose population listed, `legs` being its own.

    What a leg RUNS is what it listed: claiming the whole crate because it has a leg is the trap, since each leg
    builds its own feature set and names its own filter. The legs of both scopes count: a `lane` leg runs a test
    too, just not in front of every push."""
    only = held.only
    if not only:
        return Verdict([f"  census: {crate} 0 only-with-features"], [])
    out, err = [], []
    unheard = [leg.key for leg in legs if leg.key not in heard]
    runs = only & {test for leg in legs for test in heard.get(leg.key, ())}
    # A handoff is a claim that another leg runs the test: a name no leg runs was dropped, not moved.
    for test in sorted({h for leg in legs for h in leg.hands} - runs):
        if unheard:
            err.append(f"{FAIL}{crate} hands off {test}, which no leg heard runs")
        else:
            err.append(f"{FAIL}{crate} hands off {test}, but no other leg RUNS it. A handoff may move a test between "
                       "legs; it may not remove it. Point a leg at it, or make it a SKIPS row with a reason.")
    excused = only & skipped
    left = only - runs - excused
    # A test the sources say is owed a leg is counted as owed: no landing was refused for it, and what is left
    # for the census to say is a test nobody has named.
    owing = left & owed
    rest = sorted(left - owing)
    if not rest:
        out.append(f"  census: {crate} {len(only)} only-with-features -- {len(runs)} run by a leg"
                   + (f", {len(excused)} skipped by name" if excused else "")
                   + (f", {len(owing)} owed a leg" if owing else ""))
    elif unheard:
        err.append(f"{FAIL}{crate} is not judged: of its {len(only)} test(s) only a feature build reaches, "
                   f"{len(rest)} are in no leg heard, and the names of {len(unheard)} leg(s) of it did not arrive, so "
                   f"which leg runs them is not known: {' '.join(unheard)}")
        err += [f"    unknown: {test}" for test in rest]
    else:
        err.append(f"{FAIL}{crate} has {len(only)} test(s) only a feature build reaches; legs run {len(runs)}, SKIPS "
                   f"excuses {len(excused)} and {len(owing)} are owed a leg, leaving {len(rest)} claimed by NOTHING. "
                   "Widen a leg's feature list, add a leg, or write a SKIPS row saying why not.")
        # Every name: a test that joins a list already red is seen by nobody where the list is cut.
        err += [f"    unclaimed: {test}" for test in rest]
    return Verdict(out, err)


def judge(members: dict[str, str], populations: dict[str, Population], legs: list[Leg], heard: dict[str, set[str]],
          skips: list[tuple[str, str]], owed: set[tuple[str, str]]) -> Verdict:
    """The verdict of the census: what it says, and its findings, none for a pass."""
    out, err = [], []
    missing = [f"pop-{crate}" for crate, held in populations.items() if held.status is None]
    out.append(f"  census: the join received {len(populations) - len(missing)} of {len(populations)} unit(s) and the "
               f"names of {len({leg.key for leg in legs} & heard.keys())} of {len(legs)} leg(s)")
    if missing:
        err.append(f"{FAIL}the census join received {len(populations) - len(missing)} of {len(populations)} unit(s); "
                   f"missing: {' '.join(missing)}. A unit that did not arrive was judged by nobody: its shard was "
                   "cancelled or failed before it wrote the unit, and its log says which.")
    for crate, tier in members.items():
        held = populations.get(crate)
        if held is None:
            out.append(f"  census: {crate} SKIPPED -- {UNLISTED[tier]}")
        elif held.status is None:
            err.append(f"{FAIL}{crate} is not judged: its population did not arrive (named above).")
        elif held.status != "ok":
            err.append(f"{FAIL}{crate} is not judged: its population did not list (its shard said why).")
        else:
            said = judge_crate(crate, held, [leg for leg in legs if leg.package == crate], heard,
                               {test for package, test in skips if package == crate},
                               {test for package, test in owed if package == crate})
            out += said.out
            err += said.err
    crates = [held for held in populations.values() if held.only]
    # A population of zero would make every check above vacuously green.
    if not crates:
        err.append(f"{FAIL}no crate has a test that only a feature build reaches. Either the derivation is dead or "
                   "this workspace stopped gating tests on features; both make this census report a clean tree while "
                   "measuring nothing.")
    err += judge_skips(populations, skips)
    out.append(f"  census: {len(crates)} crate(s) carry {sum(len(held.only) for held in crates)} test(s) only a "
               "feature build reaches")
    return Verdict(out, err)


def selftest() -> int:
    legs = read_legs("a:*:1|a|hook|x||\na:m:::2|a|lane|y|m::|m::moved, m::gone\nb:*:3|b|hook|||\n")
    assert legs[1] == Leg("a:m:::2", "a", ("m::moved", "m::gone")), legs
    skips = read_skips("a|m::skipped|a reason | with a bar\n")
    assert skips == [("a", "m::skipped")], skips
    names = read_names(["leg a:*:1\ntest m::one\ntest src/lib.rs - f (line 3)\nend a:*:1 2\nleg a:m:::2\nend a:m:::2 0\n",
                        "leg b:*:3\ntest n::t\n"])
    # Red if a block with no last line is heard, a leg that lists nothing is not, or a name is cut at a space.
    assert names == {"a:*:1": {"m::one", "src/lib.rs - f (line 3)"}, "a:m:::2": set()}, names
    # Red if a block whose count is not its tests, or that another block cut into, is heard.
    assert read_names(["leg k\ntest t\nend k 2\n", "leg k\ntest t\nleg j\nend k 1\n", "test t\nend k 1\n"]) == {}
    # A shard's blocks and another's of the same leg are one leg's.
    assert read_names(["leg k\ntest t\nend k 1\n", "leg k\ntest u\nend k 1\n"]) == {"k": {"t", "u"}}

    members = {"a": "all-targets", "b": "all-targets", "out": "excluded", "lib": "lib-only"}
    held = {"a": Population("ok", frozenset({"d"}), frozenset({"d", "m::one", "m::moved", "m::skipped", "m::owed"})),
            "b": Population("ok", frozenset({"n::t"}), frozenset({"n::t"}))}
    rows = read_legs("a:*:1|a|hook|x||\na:m:::2|a|lane|y|m::|m::moved\nb:*:3|b|hook|||\n")
    heard = {"a:*:1": {"d", "m::one", "m::moved"}, "a:m:::2": {"m::one"}, "b:*:3": {"n::t"}}
    owed = {("a", "m::owed"), ("b", "m::one")}

    def judged(**other) -> Verdict:
        given = {"members": members, "populations": held, "legs": rows, "heard": heard, "skips": skips, "owed": owed}
        return judge(**{**given, **other})

    good = judged()
    assert good.err == [], good.err
    assert good.out == [
        "  census: the join received 2 of 2 unit(s) and the names of 3 of 3 leg(s)",
        "  census: a 4 only-with-features -- 2 run by a leg, 1 skipped by name, 1 owed a leg",
        "  census: b 0 only-with-features",
        f"  census: out SKIPPED -- {UNLISTED['excluded']}", f"  census: lib SKIPPED -- {UNLISTED['lib-only']}",
        "  census: 1 crate(s) carry 4 test(s) only a feature build reaches"], good.out

    def one(verdict: Verdict, *words: str) -> None:
        assert len(verdict.err) == len(words) and all(w in e for w, e in zip(words, verdict.err)), (words, verdict.err)

    # Red if a test of a crate that has legs is taken as run by them though none lists it.
    one(judged(owed=set()), "1 claimed by NOTHING", "    unclaimed: m::owed")
    # Red if a leg's test of another package's name, or a default test, is counted as run.
    one(judged(heard={**heard, "a:*:1": {"d", "m::moved"}, "a:m:::2": set(), "b:*:3": {"m::one"}}),
        "legs run 1", "    unclaimed: m::one")
    # A leg not heard: red if what no other leg runs is said to be run by nothing, or passes, and if a crate
    # the other legs cover is refused for it.
    lost = {key: tests for key, tests in heard.items() if key != "a:*:1"}
    one(judged(heard=lost), "hands off m::moved, which no leg heard runs",
        "of its 4 test(s) only a feature build reaches, 1 are in no leg heard, and the names of 1 leg(s)",
        "    unknown: m::moved")
    one(judged(heard={key: tests for key, tests in heard.items() if key != "a:m:::2"}))
    # A test handed to a leg that does not run it: red if it is a pass, or only unclaimed.
    one(judged(heard={**heard, "a:*:1": {"m::one"}}), "but no other leg RUNS it", "1 claimed by NOTHING",
        "    unclaimed: m::moved")
    # A population that did not arrive or list: red if its crate passes, or its SKIPS row is reported too.
    one(judged(populations={**held, "a": Population(None)}), "missing: pop-a.", "did not arrive (named above)",
        "no crate has a test")
    one(judged(populations={**held, "a": Population("fail")}), "did not list (its shard said why)", "no crate has a test")
    # A row of SKIPS nothing checks: red if one of a test that is gone, of a crate with nothing to excuse, or of a
    # crate the census does not list is kept.
    one(judged(skips=[*skips, ("a", "m::renamed"), ("b", "n::t"), ("lib", "x"), ("far", "y")]),
        "m::renamed, which no longer exists", "b n::t, and no test of that package needs", "lib x, but the census never",
        "far y, but the census never")

    with tempfile.TemporaryDirectory() as scratch:
        at = Path(scratch)
        for shard in (0, 1):
            (at / f"members.{shard}").write_text("a all-targets\nb all-targets\nc all-targets\nout excluded\n", encoding="utf-8")
        for crate, status in (("a", "ok"), ("b", "fail"), ("c", None)):
            unit = at / "units" / f"pop-{crate}"
            unit.mkdir(parents=True)
            (unit / "d").write_text("t\n", encoding="utf-8")
            (unit / "a").write_text("t\nu v\n", encoding="utf-8")
            if status:
                (unit / "status").write_text(f"{status}\n", encoding="utf-8")
        found = read_populations(at, read_members(at))
        # Red if a crate cut before its status, or one that did not list, is read by the lists it left.
        assert found == {"a": Population("ok", frozenset({"t"}), frozenset({"t", "u v"})), "b": Population("fail"),
                         "c": Population(None)}, found
        (at / "legs").mkdir()
        (at / "legs" / "shard-0-of-1.names").write_text("leg a:*:1\ntest u v\nend a:*:1 1\n", encoding="utf-8")
        files = {"legs": "a:*:1|a|hook|||\n", "skips": "", "owed": ""}
        for name, text in files.items():
            (at / name).with_suffix(".txt").write_text(text, encoding="utf-8")
        given = [word for name in files for word in (f"--{name}", str(at / f"{name}.txt"))]
        said = join(at, *(at / f"{name}.txt" for name in files))
        assert "  census: a 1 only-with-features -- 1 run by a leg" in said.out and len(said.err) == 3, said
        read = arguments().parse_args(["--join", str(at), *given])
        assert (read.join, read.legs) == (at, at / "legs.txt"), read
        (at / "members.1").write_text("a all-targets\n", encoding="utf-8")
        for why, broken in (("different member sets", at), ("holds no census shard's units", at / "none")):
            try:
                raise AssertionError(read_members(broken))
            except Unread as err:
                assert why in str(err), err
    print("nondefault-census selftest: OK")
    return 0


def join(at: Path, legs: Path, skips: Path, owed: Path) -> Verdict:
    """The verdict over what the shards of the census and the legs' runs left under `at`."""
    members = read_members(at)
    names = [f.read_text(encoding="utf-8") for f in sorted((at / "legs").glob("*.names"))]
    rows = [line.split()[:2] for line in owed.read_text(encoding="utf-8").splitlines()]
    return judge(members, read_populations(at, members), read_legs(legs.read_text(encoding="utf-8")), read_names(names),
                 read_skips(skips.read_text(encoding="utf-8")), {(r[0], r[1]) for r in rows if len(r) == 2})


def arguments() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--join", type=Path, metavar="DIR")
    mode.add_argument("--populations", type=Path, metavar="DIR")
    mode.add_argument("--selftest", action="store_true")
    for name in ("legs", "skips", "owed"):
        parser.add_argument(f"--{name}", type=Path, metavar="FILE")
    return parser


def main(argv: list[str]) -> int:
    parser = arguments()
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.skips is None or args.join is not None and None in (args.legs, args.owed):
        parser.error("--join takes --legs, --skips and --owed; --populations takes --skips")
    try:
        if args.join is not None:
            said = join(args.join, args.legs, args.skips, args.owed)
        else:
            members = read_members(args.populations)
            said = Verdict([], judge_skips(read_populations(args.populations, members),
                                           read_skips(args.skips.read_text(encoding="utf-8"))))
    except (OSError, ValueError, Unread) as err:
        said = Verdict([], [f"{FAIL}{err}"])
    for line in said.out:
        print(line)
    sys.stdout.flush()
    for line in said.err:
        print(line, file=sys.stderr)
    return 1 if said.err else 0


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory  # noqa: E402  (a sibling: the budget of the run)

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
