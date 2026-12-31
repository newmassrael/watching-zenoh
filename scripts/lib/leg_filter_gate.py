#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a leg's test filter names a test the leg's build compiles, and
each test is run by a leg.

## The defect

A leg runs `cargo test` with a filter, and the filter is a name: when the test it named is
removed or renamed, the filter stays and selects nothing. Nothing read that before the leg ran:
the leg's judge (`scripts/lib/test_legs.py`) refuses a leg that lists no test, but only when the
leg runs, and a leg of the non-default table runs at night. A refactor that dropped the tests of a
feature left a leg of the table filtering on a module that no longer held one, and the first word
of it was the night's `lists no test`.

The test can also be there and out of the leg's build: a module put under a new feature
(`#[cfg(feature = "push")] mod reader_room;`) leaves every leg that builds without the default set
and does not name the feature with the filter it had and no test.

## What is read

The legs are those of the non-default table (`scripts/lib/nondefault_test_legs.toml`; a `--test=`
or `--test-target=` filter selects the tests of that file or target, no filter those of the package) and
every `_runci_guarded_test` call of `scripts/run-ci.sh` whose `cargo test` names its package and a
filter in literal words: the words before `--` that are no option's value, and those after it.
A call is read as the lanes' digest reads a lane's text (`lane_digest`): a loop over the lane forms a
set of `FORM_TABLES` holds is a call for each form, one over words it spells a call for each word, a
variable its function gives one plain value is that value, and `WZ_TEST_ARGS` is the file of the
`wz_test_args` before it. A call that names several packages builds each with what the others ask of it,
and one of `--workspace` names every member but those it excludes and those the shell computes from the
rule of `APART`, which is read here from the features that module states. An array that takes each word of a
list behind `--skip` for one part of a sweep and bare for the other (`_parting_arrays`) parts one call into
two that together run what the call does without it, whatever the list holds, and is read as no word; that
each part is run is its lane's gate's to hold (`layer_e_oracle_scope_gate.halves_unrun`). Any other word the
shell computes is not read: the count of such filters is printed, and a leg with one is taken to run no test. The tests are read from the sources (`rust_tests`, over `lane_graph`'s tokens of a Rust text): from each root of the
targets the leg selects (all of the package's when its words select none this reader reads), every
module its `mod` items load, and in each the functions a test attribute marks. A filter selects
a test when libtest would: the test's path holds it (equals it under `--exact`). An identifier a macro invoked where an item
stands is given, and a module path where such a macro stands, so a test a macro defines is not read
as missing; an identifier so given may name a module the macro makes, so a filter that ends at it
with `::` selects too; a module that holds no test and invokes no macro names nothing.

Each is read with what the `cfg`s on it and on the modules that hold it ask of the package's features
(`lane_graph.Needs`; a target's `required-features` too), and the leg with the features its build may
turn on: those it names and the default set unless it refuses it, what those turn on, and what the
packages its build reaches turn on of its package (`lane_graph.feature_sets`, which is never narrower
than cargo). A test whose needs those features do not meet is in no build of the leg.

A filter that names nothing of the targets its leg selects is a finding, with the leg and the
filter, and so is one whose every test is out of the leg's build, with what the nearest of them asks
(`!room`, a feature the build is to be without); of a call in a loop, where that is so in every form.
What this does not see: a `cfg` that asks for no feature (a build script's, the target's)
and leaves the named test out (the judge reads that when the leg runs), a leg whose build does not
compile, and a test a macro names by an identifier it computes. A leg whose features the shell
computes, or whose package no workspace of the tree reads, is read without them and counted.

## The tests no leg runs

A test behind a non-default feature runs only where a leg turns the feature on, and one that landed
with no such leg was named first by the night's census, which builds every package twice
(`nondefault-tests-census.sh`). The other direction of the same reading builds nothing: of
each package of the legs' workspace, every test the sources spell in the library, the binaries and
the test targets is one a leg of the table or a call of `run-ci.sh` selects in a build that meets its
needs, and is not one that leg hands off, or is a row of the census's `SKIPS`. A test the census
lists is the table's to run, and a lane's call is no leg of it. The `cfg`s of the target are read here as the legs'
hosts answer them (`_host_needs`), so a test of another system asks for no leg.

A test of a build WITHOUT a feature (`not(feature = ..)`) is one of them where the default build has
the feature or lacks another the test asks for: the census lists none of these, since its two builds
are the default and every feature, so a leg or a lane that leaves the feature off is all that runs it.

A test of the default build is owed the same: Layer C1 runs the default build of every member in ONE
build, where a member has the features the others ask of it, so a test of a build without one of those
is in no run of it.

A test `#[ignore]` marks runs only where a call asks for the ignored tests, and no leg of the table
does. One a person reads (`measurement`, `for their figures`), one a job of another system runs (`the
Platform .. job`), one a command of `bx.toml` that names it runs (`run by bx <command>`) and one that
is another test's child process (`the child run of <test>`) say so in the reason they are ignored for,
and are owed no leg. Where a call's features or its program are
the shell's to compute, a test is taken as run by it only if its reason names the call's layer.

## The form that ships

A leg turns on the few features its tests are about, so what two of them make of each other was read by no
leg: the engine's tests ran whole in no form its library ships in, and the first run in those forms
(2026-12-28) found a socket of UDP read as one of TCP. So the engine's tests are run whole in each: of each
profile `SHIPPED` holds, the features its library turns on of `ENGINE` are those of a leg of the table that
runs every test of `WHOLE`, `BESIDE` apart. A profile that turns another on asks the leg for it. The features
of the packages below the engine are not held: a leg builds those with what the engine asks of them.

The fuzz targets of the C interface are built in that form too, by a package whose features each forward to
the library's of that name (`fuzz_seeds.RESOLVED_PACKAGES`). A profile that turns on a feature no row of it
forwards leaves those targets unbuilt, which the first build of them would say: of the profile they
take (`verify_plan.LIBRARY_PROFILE`) each feature is a row.

The census stays the judge of what this cannot read, and this never says more is run than it can
show: a `cfg` a build script answers is taken as met, a leg's features are never read narrower than
cargo's, so a feature one may turn on is not shown to be off, and a test a macro makes under a name
of its own is not read.

## Who answers for one

A test without a leg is the fact of a tree, and most trees that land are merges nobody read before:
one item adds a test, another takes the feature from the leg that would have run it, and neither is
short of a leg alone. Asked of the merged tree by the hook of the push, that returned a batch of
twenty items for tests that stood in items of others. So it is asked in two places, each of what it
can say:

* before an item is submitted (`land_preflight.py`, gate `legs`), `--range` asks what the item
  itself adds: a test with no leg or a filter that selects none, each only where the commit the item
  left main at does not say the same. It reads the packages the item can give or take a leg, and of
  that commit only what the item changed and those with something left;
* at night the census has `--owed` read the tree: each test no leg runs is owed one, counted and not
  refused, since no item brought it. The list is kept as the artifact `tests-owed-a-leg` of the night
  (docs/agent-reference.md, "The tests owed a leg").

The list is a function of the tree and nothing else, so no file of the tree holds it: a landing that
wrote one read every source of the workspace for every candidate, and refused none by it.

  python3 scripts/lib/leg_filter_gate.py --check               the filters of the checkout
  python3 scripts/lib/leg_filter_gate.py --range BASE..TIP     what the commits of BASE..TIP add, read from git
  python3 scripts/lib/leg_filter_gate.py --owed                each test of the checkout owed a leg
  python3 scripts/lib/leg_filter_gate.py --selftest
"""

from __future__ import annotations

import argparse
import contextlib
import io
import posixpath
import re
import shlex
import sys
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))

import fuzz_seeds  # noqa: E402 -- after the path insert
import jobs as wz_jobs  # noqa: E402
import lane_digest  # noqa: E402
import lane_graph  # noqa: E402
import row_table  # noqa: E402
import tool_memory  # noqa: E402
import verify_plan  # noqa: E402
from git_tree import GitTree, MemoryTree, WorkTree  # noqa: E402

RUNCI = "scripts/run-ci.sh"
LEGS_TABLE = row_table.LEGS_TABLE
#: The census's script, whose `SKIPS` names each test no leg of the table is to run, with why.
CENSUS = "scripts/lib/nondefault-tests-gate.sh"
#: The script that names the packages the census lists, whose `excluded` are those no build with every
#: feature on is made of, and so those the census does not list.
FEATURES = "scripts/lib/nondefault-members.sh"
BX_TOML = "bx.toml"
#: The tables a lane's feature lists are written in, which `_runci_forms_into` and `_runci_form_of` read.
FORM_TABLES = ("scripts/lib/lane_forms.toml", "scripts/lib/lane_forms_derived.toml")
#: The package of the C interface of the library that ships, and the set of `row_table.LANE_FORMS_DERIVED` that holds the
#: features of each profile a package of it is built from.
LIBRARY, SHIPPED = "wz-capi-pico", "pico-shipped"
#: The package of the engine under that interface, and the filter that selects its suite.
ENGINE, WHOLE = "wz-capi-coop", "tests::"
#: The profile of `SHIPPED` the fuzz targets of that interface are built in.
FUZZED = Path(verify_plan.LIBRARY_PROFILE).stem
#: The features a leg of the engine turns on that say nothing of the form its library ships in: its tests stand on `std`.
BESIDE = frozenset({"std", "default"})
#: Where the packages a leg tests are: the workspace the legs' cargo runs in. Its Rust sources and
#: manifests are what this gate reads (`decl` of Layer C0s in `scripts/lib/lanes.toml`).
CRATES = "crates"

#: cargo's options that take the next word (or the one after their `=`) as a value.
_CARGO_VALUES = frozenset({"-p", "--package", "--features", "-F", "--manifest-path", "--target", "--target-dir",
                           "--profile", "--message-format", "-j", "--jobs", "--config", "--color", "-Z",
                           "--exclude", "--test", "--bin", "--example", "--bench"})
#: libtest's options that take a value.
_LIBTEST_VALUES = frozenset({"--skip", "--test-threads", "--format", "--logfile", "--color", "--shuffle-seed",
                             "-Z", "--report-time"})
#: A redirection: what follows it is no argument of the command.
_REDIRECT = re.compile(r"[0-9]*(?:[<>]|&>)")
#: The words that end a shell command.
_ENDS = frozenset({"||", "&&", ";", "|", "&", ")", ";;"})


#: What asks nothing of a package's features.
_ANY: lane_graph.Needs = ((),)
#: A name a filter may select, with what the `cfg`s over it ask.
Item = tuple[str, lane_graph.Needs]


def _both(a: lane_graph.Needs, b: lane_graph.Needs) -> lane_graph.Needs:
    """What `a` and `b` ask together."""
    if a == _ANY or a == b:
        return b
    return a if b == _ANY else lane_graph._all_needs([a, b])


#: No build has it, as `cfg(any())` says.
_NEVER: lane_graph.Needs = ()
#: What the legs' hosts, 64-bit Linux, answer of a target's `cfg`: each value they have. An
#: architecture is not here, since the fleet has two.
_HOST = {"target_os": {"linux"}, "target_family": {"unix"}, "target_pointer_width": {"64"},
         "target_endian": {"little"}, "target_env": {"gnu"}}
#: The words of a `cfg` the hosts answer yes, and no.
_HOST_IS = frozenset({"unix", "test", "debug_assertions"})
_HOST_IS_NOT = frozenset({"windows", "miri", "loom"})


def _host_answer(pred: list) -> bool | None:
    """What the legs' hosts answer of a `cfg` predicate that asks for no feature; None where only
    the build knows."""
    if len(pred) == 1 and pred[0][0] == "i":
        return True if pred[0][1] in _HOST_IS else False if pred[0][1] in _HOST_IS_NOT else None
    words = [t for t in pred if not lane_graph._is(t, "p", "=")]
    if len(words) == 2 and words[0][0] == "i" and words[1][0] == "s" and words[0][1] in _HOST:
        return words[1][1] in _HOST[words[0][1]]
    inner = _arguments(pred)
    if inner is None:
        return None
    said = [_host_answer(p) for p in inner]
    if pred[0][1] == "not":
        return None if len(said) != 1 or said[0] is None else not said[0]
    ends = pred[0][1] == "any"
    return ends if ends in said else None if None in said else not ends


def _arguments(pred: list) -> list[list] | None:
    """The predicates `all`, `any` or `not` holds; None for another predicate."""
    if len(pred) < 3 or pred[0][0] != "i" or pred[0][1] not in ("all", "any", "not") \
            or not lane_graph._is(pred[1], "p", "(") or lane_graph._closing(pred, 1) != len(pred) - 1:
        return None
    out: list[list] = [[]]
    depth = 0
    for tok in pred[2:-1]:
        if tok[0] == "p" and tok[1] == "," and depth == 0:
            out.append([])
            continue
        if tok[0] == "p":
            depth += (tok[1] in lane_graph._OPENS) - (tok[1] in lane_graph._CLOSES)
        out[-1].append(tok)
    return [p for p in out if p]


#: Before the name of a feature a build is to be without.
_WITHOUT = "!"


def _host_needs(pred: list, holds: bool = True) -> lane_graph.Needs:
    """`lane_graph._cfg_needs` on the legs' hosts, of `pred` or, without `holds`, of its `not`: a
    predicate they answer no is met by no build, and a feature a build is to be without is asked
    under `_WITHOUT`."""
    said = _host_answer(pred)
    if said is not None:
        return _ANY if said is holds else _NEVER
    inner = _arguments(pred)
    if inner is None:
        (alt,) = lane_graph._cfg_needs(pred)
        return (alt if holds else tuple(_WITHOUT + f for f in alt),)
    if pred[0][1] == "not":
        return _host_needs(inner[0], not holds) if len(inner) == 1 else _ANY
    parts = [_host_needs(p, holds) for p in inner]
    if (pred[0][1] == "all") is holds:
        return lane_graph._all_needs(parts)
    return tuple(sorted({alt for part in parts for alt in part}))


def _has(asks: lane_graph.Needs, features: frozenset[str]) -> bool:
    """Whether a build whose package may have `features` on is shown to hold what `asks` is asked of: every
    feature of one alternative on, and none it is to be without. `features` may name one the build leaves
    off, so a build may hold what this does not show. A feature a target asks of a dependency (`base/room`)
    is not read."""
    return any(all(f[len(_WITHOUT):] not in features if f.startswith(_WITHOUT) else "/" in f or f in features
                   for f in alt) for alt in asks)


def _in_some_build(asks: lane_graph.Needs) -> bool:
    """Whether some alternative of `asks` does not ask for one feature both on and off."""
    return any(not any(_WITHOUT + f in alt for f in alt) for alt in asks)


def _in_every_feature(asks: lane_graph.Needs) -> bool:
    """Whether a build with every feature on meets `asks`: the census lists no other test."""
    return any(not any(f.startswith(_WITHOUT) for f in alt) for alt in asks)


class RustTests(NamedTuple):
    """The tests a Rust text defines and the modules it declares, by their paths inside it, each
    with what the `cfg`s of the text ask of the package's features over it."""

    #: the path of each function a test attribute marks (`_TEST_ATTRIBUTES`), through the
    #: inline modules that hold it (`tests::a`)
    tests: tuple[Item, ...]
    #: those of `tests` that `#[ignore]` marks on the legs' hosts, which only a run that asks for them runs,
    #: each with the reason it states
    ignored: tuple[tuple[Item, str], ...]
    #: (the inline modules that hold it, its name, its `#[path]` literal, what is asked) of each
    #: `mod name;`
    decls: tuple[tuple[tuple[str, ...], str, str | None, lane_graph.Needs], ...]
    #: the path of each identifier a macro invoked where an item stands is given: a test such a
    #: macro defines is named by one of them
    made: tuple[Item, ...]
    #: the path of the module (`""` the text's own) of each macro invoked where an item stands,
    #: which may define a test under a name its text does not spell
    macros: tuple[Item, ...]


#: The last segment of an attribute that makes a function a test: libtest's, an async runtime's
#: (`tokio::test`) and a test-case framework's.
_TEST_ATTRIBUTES = frozenset({"test", "rstest", "test_case"})
#: The stack entry of a `macro_rules!` body.
_TEMPLATE = "<macro_rules>"


def rust_tests(text: str) -> RustTests:
    """The tests a Rust text defines (each function a test attribute marks, inside a macro's
    tokens too, where such a macro passes it through) and the modules it declares, each by its path
    through the inline modules that hold it and with what the `cfg`s over it ask on the legs' hosts
    (`_host_needs`)."""
    toks = lane_graph._rust_tokens(text, lane_graph._RUST_ALL_MARK)
    # Per open bracket: the inline module whose body it is, `_TEMPLATE` for a `macro_rules!` body
    # (whose items are made where the macro is invoked), else None.
    stack: list[str | None] = []
    # What is asked of every item of the text, then of every one inside each open bracket.
    asked: list[lane_graph.Needs] = [_ANY]
    template = False
    attrs: list[str] = []
    needs = _ANY
    path: str | None = None
    opens: tuple[str, lane_graph.Needs] | None = None
    tests: list[Item] = []
    ignored: list[tuple[Item, str]] = []
    why: str | None = None
    macros: list[Item] = []
    decls: list[tuple[tuple[str, ...], str, str | None, lane_graph.Needs]] = []
    made: list[Item] = []

    def held() -> tuple[str, ...]:
        """The inline modules that hold the token."""
        return tuple(s for s in stack if s is not None and s is not _TEMPLATE)

    n = len(toks)
    i = 0
    while i < n:
        kind, value = toks[i][0], toks[i][1]
        if _TEMPLATE in stack:
            if kind == "p" and value in lane_graph._OPENS:
                stack.append(None)
                asked.append(asked[-1])
            elif kind == "p" and value in lane_graph._CLOSES and stack:
                stack.pop()
                asked.pop()
            i += 1
            continue
        if kind == "i" and value == "macro_rules":
            template = True
        if kind == "p" and value == "#":
            whole = i + 1 < n and lane_graph._is(toks[i + 1], "p", "!")
            at = i + 2 if whole else i + 1
            if at < n and lane_graph._is(toks[at], "p", "["):
                close = lane_graph._closing(toks, at)
                inner = toks[at + 1:close] if close is not None else toks[at + 1:]
                names: list[str] = []
                for tok in inner:
                    if tok[0] != "i":
                        break
                    names.append(tok[1])
                if names == ["cfg"] and len(inner) > 3 and lane_graph._is(inner[1], "p", "("):
                    asks = _host_needs(inner[2:-1])
                    # An inner attribute is of the module it stands in.
                    if whole:
                        asked[-1] = _both(asked[-1], asks)
                    else:
                        needs = _both(needs, asks)
                attrs.append("::".join(names))
                said = _ignores(inner)
                why = why if said is None else said
                if names == ["path"] and len(inner) > 1 and inner[1][0] == "s":
                    path = inner[1][1]
                i = n if close is None else close + 1
                continue
        if kind == "i" and value == "mod" and i + 2 < n and toks[i + 1][0] == "i":
            name = toks[i + 1][1]
            if lane_graph._is(toks[i + 2], "p", ";"):
                decls.append((held(), name, path, _both(asked[-1], needs)))
            elif lane_graph._is(toks[i + 2], "p", "{"):
                opens = (name, needs)
            attrs, path, needs, why = [], None, _ANY, None
            i += 2
            continue
        if kind == "i" and value == "fn" and i + 1 < n and toks[i + 1][0] == "i":
            if any(a.rsplit("::", 1)[-1] in _TEST_ATTRIBUTES for a in attrs):
                tests.append(("::".join((*held(), toks[i + 1][1])), _both(asked[-1], needs)))
                if why is not None:
                    ignored.append((tests[-1], why))
            attrs, path, needs, why = [], None, _ANY, None
            i += 2
            continue
        if (kind == "p" and value == "!" and i >= 1 and toks[i - 1][0] == "i" and toks[i - 1][1] != "macro_rules"
                and i + 1 < n and toks[i + 1][0] == "p" and toks[i + 1][1] in lane_graph._OPENS):
            close = lane_graph._closing(toks, i + 1)
            if close is not None and all(s is not None for s in stack):
                asks = _both(asked[-1], needs)
                inside = held()
                macros.append(("::".join(inside), asks))
                made.extend(("::".join((*inside, t[1])), asks) for t in toks[i + 2:close] if t[0] == "i")
        # A brace or a semicolon ends an item, and the attributes before it are that item's; the
        # parentheses of `pub(crate)` or of a where clause end none.
        if kind == "p" and value in lane_graph._OPENS:
            name, of = opens if opens is not None and value == "{" else (None, needs)
            stack.append(_TEMPLATE if template else name)
            asked.append(_both(asked[-1], of))
            opens, template = None, False
            if value == "{":
                attrs, path, needs, why = [], None, _ANY, None
        elif kind == "p" and value in lane_graph._CLOSES:
            if stack:
                stack.pop()
                asked.pop()
            if value == "}":
                attrs, path, needs, why = [], None, _ANY, None
        elif kind == "p" and value == ";":
            attrs, path, needs, why, template = [], None, _ANY, None, False
        i += 1
    return RustTests(tuple(tests), tuple(ignored), tuple(decls), tuple(made), tuple(macros))


def _ignores(attribute: list) -> str | None:
    """The reason an attribute of these tokens gives a test for being ignored on the legs' hosts (`""` for
    none stated), None where it ignores none there: `ignore`, or a `cfg_attr` of it whose condition they
    answer yes."""
    inner = attribute
    if len(inner) > 3 and lane_graph._is(inner[0], "i", "cfg_attr"):
        depth = 0
        for k, tok in enumerate(inner[2:-1], 2):
            if tok[0] == "p":
                depth += (tok[1] in lane_graph._OPENS) - (tok[1] in lane_graph._CLOSES)
            if depth == 0 and lane_graph._is(tok, "p", ","):
                if _host_answer(inner[2:k]) is not True:
                    return None
                inner = inner[k + 1:-1]
                break
    if not inner or not lane_graph._is(inner[0], "i", "ignore"):
        return None
    return next((tok[1] for tok in inner if tok[0] == "s"), "")


#: What a worker of this tool's pool is taken to hold where the first held less, in MB: the most one
#: held of a pool that read every package (2026-12-24, 8 workers).
_WORKER_MB = 128
#: The sources one worker reads before it asks for more.
_SOURCES = 24


#: Who makes the parts of a reading: `work(i)` for each i below a count, in their order.
Run = Callable[[Callable[[int], object], int], list]


def in_turn(work: Callable[[int], object], n: int) -> list:
    """Each part here, after the one before it."""
    return [work(i) for i in range(n)]


def side_by_side(work: Callable[[int], object], n: int) -> list:
    """The parts in forks of this process, as many as its cores and the memory left take. One a worker did
    not make is made here, where what it raises is seen."""
    most = wz_jobs.cores()
    made: dict[int, wz_jobs.Made] = {}
    if most > 1 and n > 1:
        def room(more: int, pids: list[int]) -> int:
            return tool_memory.room_for(more, max([_WORKER_MB, *(tool_memory.pss_mb(p) for p in pids)]))

        made, _ = wz_jobs.forked(lambda i: (work(i),), 0, n, min(most, n), room=room)
    return [made[i][0][0] if i in made and made[i][0] is not None else work(i) for i in range(n)]


class Texts(dict):
    """{path: what `rust_tests` reads of it}."""


def read_texts(tree, dirs: Iterable[str], texts: Texts, run: Run) -> None:
    """Has `texts` hold every Rust source below `dirs`: one it holds already is not read again."""
    paths = sorted({p for d in dirs for p in tree.under(d) if p.endswith(".rs")} - texts.keys())
    parts = [paths[i::max(1, len(paths) // _SOURCES)] for i in range(max(1, len(paths) // _SOURCES))]

    def work(i: int) -> list[tuple]:
        return [tuple(rust_tests(tree.text(p) or "")) for p in parts[i]]

    for part, made in zip(parts, run(work, len(parts))):
        texts.update((p, RustTests(*read)) for p, read in zip(part, made))


class Names(NamedTuple):
    """What a filter may select in some targets of a package, with what the `cfg`s over it ask."""

    tests: frozenset[Item]
    #: those of `tests` only a run that asks for the ignored ones runs, each with the reason it states
    ignored: frozenset[tuple[Item, str]]
    #: the path of each identifier a macro invoked where an item stands is given
    made: frozenset[Item]
    #: the path of each module in which a macro is invoked where an item stands
    macros: frozenset[Item]

    def selected(self, filt: str, exact: bool) -> Iterable[lane_graph.Needs]:
        """What is asked of each name `filt` selects."""
        if exact:
            yield from (asks for t, asks in self.tests if t == filt)
            yield from (asks for m, asks in self.made if m == filt)
            return
        # A macro's tests are under its module, by names its text may not spell, and under a module
        # it makes of an identifier it is given (a closure family's `tests: <name>`).
        yield from (asks for t, asks in self.tests if filt in t)
        yield from (asks for m, asks in self.made if filt in m + "::")
        yield from (asks for m, asks in self.macros if filt in (m + "::" if m else ""))


class Leg(NamedTuple):
    """One leg's filters: where it is, its package, the targets it selects (None for every one)
    and its literal filters."""

    where: str
    package: str
    targets: frozenset[str] | None
    filters: tuple[str, ...]
    exact: bool
    #: the tests it leaves to another leg
    handed: frozenset[str]
    #: the features its build names and whether it builds the default set; None where they are not read
    asks: tuple[frozenset[str], bool] | None
    #: the words of the tests it skips
    skips: tuple[str, ...] = ()
    #: whether a filter of it is computed, so that which tests it runs is not read
    computed: bool = False
    #: whether it runs the tests `#[ignore]` marks, and whether it runs the others
    ignored: bool = False
    others: bool = True
    #: the packages its command builds together, whose features cargo resolves as one; none for its own alone
    beside: frozenset[str] = frozenset()
    #: of a call of every member (`EVERY`): the packages it leaves out by name, and whether it leaves out
    #: those the shell computes (`APART`)
    without: frozenset[str] = frozenset()
    apart: bool = False


def package_dirs(tree) -> dict[str, list[str]]:
    """{package name: the directories under `CRATES` whose manifest declares it}."""
    out: dict[str, list[str]] = {}
    for path in tree.under(CRATES):
        if posixpath.basename(path) != "Cargo.toml":
            continue
        name = lane_graph.package_name(tree.text(path) or "")
        if name:
            out.setdefault(name, []).append(posixpath.dirname(path))
    return out


def target_roots(tree, d: str, targets: frozenset[str] | None) -> list[str]:
    """The roots of the targets of the package in `d` that `targets` selects: `lib`, `bins`, a kind
    of `lane_graph.TARGET_TABLES`, `<table>:<name>` of one target or `root:<path below d>` of the one
    whose root that is; None selects every one."""
    found, _ = lane_graph.package_targets_of(tree, d)
    manifest = tree.text(posixpath.join(d, "Cargo.toml")) or ""
    section = re.search(r"(?ms)^\[lib\][ \t]*$(.*?)(?=^\[|\Z)", manifest)
    declared = re.search(r'(?m)^\s*path\s*=\s*"([^"]+)"', section.group(1)) if section else None
    lib = [posixpath.normpath(posixpath.join(d, declared.group(1) if declared else "src/lib.rs"))]
    if targets == TESTED and section and re.search(r"(?m)^\s*test\s*=\s*false\b", section.group(1)):
        lib = []
    named_bins = bin_targets(tree, d)
    groups: dict[str, list[str]] = {"lib": lib, "bins": sorted(named_bins.values())}
    groups.update({f"bin:{name}": [root] for name, root in named_bins.items()})
    for kind, (one, _) in lane_graph.TARGET_TABLES.items():
        groups[kind] = [places[0] for places in found[kind].values() if places]
        for name, places in found[kind].items():
            if places:
                groups[f"{one}:{name}"] = [places[0]]
    groups.update({f"root:{posixpath.relpath(r, d)}": [r] for roots in list(groups.values()) for r in roots})
    chosen = groups.keys() if targets is None else targets
    return sorted({root for key in chosen for root in groups.get(key, [])})


def bin_targets(tree, d: str) -> dict[str, str]:
    """{name: root} of the binaries of the package in `d`, as cargo finds them: `src/main.rs` under
    the package's name and `src/bin/<name>.rs` or `src/bin/<name>/main.rs` unless `autobins` is
    false, and each `[[bin]]` the manifest gives, at its `path` or where its name places it."""
    manifest = tree.text(posixpath.join(d, "Cargo.toml")) or ""
    package = lane_graph.package_name(manifest) or ""
    out: dict[str, str] = {}
    if not re.search(r"(?m)^\s*autobins\s*=\s*false\b", manifest):
        main = posixpath.join(d, "src/main.rs")
        if main in tree.entries:
            out[package] = main
        for p in tree.under(posixpath.join(d, "src/bin")):
            m = re.fullmatch(re.escape(posixpath.join(d, "src/bin")) + r"/(?:([^/]+)\.rs|([^/]+)/main\.rs)", p)
            if m:
                out[m.group(1) or m.group(2)] = p
    for body in re.findall(r"(?ms)^\[\[bin\]\][ \t]*$(.*?)(?=^\[|\Z)", manifest):
        name = re.search(r'(?m)^\s*name\s*=\s*"([^"]+)"', body)
        path = re.search(r'(?m)^\s*path\s*=\s*"([^"]+)"', body)
        if name is None:
            continue
        if path is not None:
            out[name.group(1)] = posixpath.normpath(posixpath.join(d, path.group(1)))
        elif name.group(1) not in out:
            for cand in ("src/main.rs", f"src/bin/{name.group(1)}.rs", f"src/bin/{name.group(1)}/main.rs"):
                if posixpath.join(d, cand) in tree.entries and (cand != "src/main.rs" or name.group(1) == package):
                    out[name.group(1)] = posixpath.join(d, cand)
                    break
    return out


def required_features(tree, d: str) -> dict[str, lane_graph.Needs]:
    """{root: what its `required-features` ask} of the targets of the package in `d` that state
    them: cargo leaves such a target out of a build without them."""
    try:
        doc = lane_graph.read_toml(tree.text(posixpath.join(d, "Cargo.toml")) or "")
    except lane_graph.TomlError:
        return {}
    roots = {f"bin:{name}": root for name, root in bin_targets(tree, d).items()}
    found, _ = lane_graph.package_targets_of(tree, d)
    for kind, (one, _) in lane_graph.TARGET_TABLES.items():
        roots.update({f"{one}:{name}": places[0] for name, places in found[kind].items() if places})
    out: dict[str, lane_graph.Needs] = {}
    for one in ("bin", *(one for one, _ in lane_graph.TARGET_TABLES.values())):
        for spec in doc.get(one) or ():
            root = roots.get(f"{one}:{spec.get('name')}")
            if root is not None and spec.get("required-features"):
                out[root] = (tuple(sorted(spec["required-features"])),)
    return out


def crate_names(tree, roots: dict[str, lane_graph.Needs], texts: Texts) -> Names:
    """The tests, modules and macro-given names of the crates whose roots are `roots`, each from
    its root through every module a `mod` item loads, with what is asked on the way: `roots` gives
    what its target asks. `texts` keeps each text read, as the targets of a package share modules and
    its legs select them apart."""
    tests: set[Item] = set()
    ignored: set[tuple[Item, str]] = set()
    made: set[Item] = set()
    macros: set[Item] = set()
    for root, target_asks in roots.items():
        queue: list[tuple[str, tuple[str, ...], bool, lane_graph.Needs]] = [(root, (), True, target_asks)]
        seen: set[tuple[str, tuple[str, ...], lane_graph.Needs]] = set()
        while queue:
            path, prefix, mod_rs, over = queue.pop()
            if (path, prefix, over) in seen or path not in tree.entries:
                continue
            seen.add((path, prefix, over))
            if path not in texts:
                texts[path] = rust_tests(tree.text(path) or "")
            found = texts[path]
            head = "::".join(prefix)

            def full(name: str) -> str:
                return f"{head}::{name}" if head else name

            tests.update((full(t), _both(over, asks)) for t, asks in found.tests)
            ignored.update(((full(t), _both(over, asks)), said) for (t, asks), said in found.ignored)
            made.update((full(m), _both(over, asks)) for m, asks in found.made)
            macros.update((full(m) if m else head, _both(over, asks)) for m, asks in found.macros)
            children = posixpath.dirname(path) if mod_rs else path[:-3]
            for inner, name, lit, asks in found.decls:
                asks = _both(over, asks)
                base = posixpath.join(children, *inner)
                if lit is not None:
                    at = posixpath.dirname(path) if not inner else base
                    child = posixpath.normpath(posixpath.join(at, lit))
                    queue.append((child, (*prefix, *inner, name), True, asks))
                    continue
                for child, child_mod_rs in ((posixpath.join(base, f"{name}.rs"), False),
                                            (posixpath.join(base, name, "mod.rs"), True)):
                    if child in tree.entries:
                        queue.append((child, (*prefix, *inner, name), child_mod_rs, asks))
                        break
    return Names(frozenset(tests), frozenset(ignored), frozenset(made), frozenset(macros))


def table_legs(tree, dirs: dict[str, list[str]]) -> list[Leg]:
    """The legs of the non-default table, a package's directories in `dirs`. The test file a filter
    names is a target of its own or a module of a merged one (`scripts/lib/test_target.sh`)."""
    out: list[Leg] = []
    for leg in row_table.legs(row_table.parse(tree.text(LEGS_TABLE) or "")):
        targets: frozenset[str] | None = None
        filt = leg.filter
        kind, eq, name = filt.partition("=")
        if eq and kind == "--test-target":
            targets, filt = frozenset({f"test:{name}"}), ""
        elif eq and kind == "--test":
            targets, filt = _of_file(tree, dirs, leg.package, name)
        asks = (frozenset(t for t in leg.tokens if t != "-default" and not t.startswith("@")),
                "-default" not in leg.tokens)
        out.append(Leg(f"{LEGS_TABLE} leg {leg.name}", leg.package, targets, (filt,), False,
                       frozenset(h.strip() for h in leg.handoff.split(",") if h.strip()), asks))
    return out


def _commands(text: str) -> Iterable[tuple[int, str]]:
    """(line number, text) of each logical line of a shell text, its continuations joined."""
    lines = text.split("\n")
    i = 0
    while i < len(lines):
        start, line = i + 1, lines[i]
        while line.endswith("\\") and i + 1 < len(lines):
            i += 1
            line = line[:-1] + " " + lines[i].strip()
        yield start, line
        i += 1


_LOCAL_ARRAY = re.compile(r"\blocal\s+-a\s+")
#: A `for` whose words and `do` are on its line, and the one word that is every element of an array.
_FOR_WORDS = re.compile(r"^\s*for\s+([A-Za-z_]\w*)\s+in\s+(.*?)\s*;\s*do\s*$")
_WHOLE_ARRAY = re.compile(r'"\$\{([A-Za-z_]\w*)\[@\]\}"')

#: What an array that parts a sweep in two is given for each word of a list: the word, behind `--skip` for one part.
_PARTS = re.compile(r'(?m)^[ \t]*\[\[ [^\n]* \]\] \|\| ([A-Za-z_]\w*)\+=\(--skip\)\n[ \t]*\1\+=\("\$\w+"\)$')

#: The package of a call of every member of the workspace.
EVERY = "*"
#: The package of a call that runs a test program by its path, which this does not read.
PROGRAM = ""
#: The program that names the members such a call leaves out for the shell, and how it states each feature
#: that puts a member among them: one whose own build turns the feature of the package on.
APART = "tools/wz-verify/wz-verify/src/gates/nostd_workspace_members.rs"
_APART_FEATURE = re.compile(r'(?m)^const \w+: &str = "(\S+) feature \\"([^"\\]+)\\"";')

#: The command that runs one test call under the lanes' judge, and that word with the line it stands on.
_GUARDED = "_runci_guarded_test"
_CALL = re.compile(re.escape(_GUARDED) + r":(\d+) ")
#: The statement that writes a test file's target and filter (`wz_test_args`, scripts/lib/test_target.sh),
#: the word a call names them by, and the variable that holds what the paths of the file's tests start with.
_TEST_FILE = "wz_test_args"
_TEST_FILE_WORD = "${WZ_TEST_ARGS[@]}"
_TEST_FILE_PREFIX = "WZ_TEST_PREFIX"
#: A shell function's first line and its last, as run-ci.sh writes them.
_FUNCTION = re.compile(r"(?:function )?[A-Za-z_][\w-]*\(\) \{")
_FUNCTION_END = "}"


def _words(command: str) -> list[str] | None:
    """The words of the first command of a shell text, up to a redirection; None where they are not read."""
    lexer = shlex.shlex(command, posix=True, punctuation_chars=";&|()")
    lexer.whitespace_split = True
    words: list[str] = []
    try:
        # What stands after the command may not read as words of its own: the quote that closes the
        # substitution the command is in opens one there.
        for word in lexer:
            if word in _ENDS or _REDIRECT.match(word):
                break
            words.append(word)
    except ValueError:
        return None
    return words


def _functions(text: str) -> Iterable[str]:
    """The functions of a shell text, and what stands between them, each a text of its commands: a
    continuation joined, no comment, and each test call with the line it stands on (`_CALL`)."""
    held: list[str] = []
    for line_no, line in _commands(text):
        if line.lstrip().startswith("#"):
            continue
        if _FUNCTION.match(line) and held:
            yield "\n".join(held)
            held = []
        held.append(line.replace(f"{_GUARDED} ", f"{_GUARDED}:{line_no} ", 1))
        if line == _FUNCTION_END:
            yield "\n".join(held)
            held = []
    yield "\n".join(held)


def _loops(function: str) -> str:
    """The text of a function (`_functions`) with each `for` over words it spells, or over an array it binds
    to such words, unrolled: its body once for each, the word in its variable's place. One whose body
    binds the variable again is left as it is."""
    arrays = lane_digest._literal_arrays(_LOCAL_ARRAY.sub("local ", function).split("\n"))
    lines = function.split("\n")
    at = 0
    while at < len(lines):
        loop = _FOR_WORDS.match(lines[at])
        at += 1
        if loop is None:
            continue
        whole = _WHOLE_ARRAY.fullmatch(loop.group(2))
        words = arrays.get(whole.group(1)) if whole else lane_digest._shell_words(loop.group(2)) \
            if not any(c in loop.group(2) for c in "$`*?[") else None
        end, depth = at, 1
        while end < len(lines) and depth:
            depth += len(lane_digest._DO.findall(lines[end])) - len(lane_digest._DONE.findall(lines[end]))
            end += 1
        body, name = lines[at:end - 1], loop.group(1)
        bound = re.compile(rf"\b(?:for|read|local|mapfile|readarray)\s(?:[^\n]*\s)?{name}\b|(?:^|[\s;]){name}\+?=")
        if depth or words is None or any(c in word for word in words for c in "\"\\$`\n") or any(map(bound.search, body)):
            continue
        use = re.compile(rf"\$(?:{name}\b|\{{{name}\}})")
        lines[at - 1:end] = [use.sub(lambda _: word, line) for word in words for line in body]
        at -= 1
    return "\n".join(lines)


def _parting_arrays(function: str) -> frozenset[str]:
    """The arrays of a function (`_functions`) that part a sweep in two (`_PARTS`): of each word of a list, one part
    runs the tests it selects and the other those it does not. One bound or added to anywhere else is none, since
    what else it holds would be a filter of both."""
    return frozenset(name for name in _PARTS.findall(function)
                     if re.search(rf"(?<![\w$]){name}=\(\)", function)
                     and len(re.findall(rf"(?<![\w$]){name}(?:\[[^\]]*\])?\+?=", function)) == 3)


def guarded_legs(tree, dirs: dict[str, list[str]]) -> tuple[list[Leg], int]:
    """The legs of run-ci.sh's `_runci_guarded_test` calls whose package is a literal word, a package's
    directories in `dirs`, and the number of filters this reader cannot read (a computed word, or a call
    whose package is). A call in a loop over the lane forms a set of `FORM_TABLES` holds is a leg for each
    form, a variable its function gives one plain value is that value, an array it gives one list of literal
    words is those words, and `WZ_TEST_ARGS` is the file of the
    last `wz_test_args` before it, as the lanes' digest reads them (`lane_digest`)."""
    out: list[Leg] = []
    unread = 0
    tables = [text for text in map(tree.text, FORM_TABLES) if text is not None]
    for function in _functions(tree.text(RUNCI) or ""):
        if f"{_GUARDED}:" not in function:
            continue
        function = lane_digest.declared_form_values(_loops(lane_digest.declared_forms(function, tables)), tables)
        given = dict(lane_digest.text_constants(function))
        # The digest reads an array declared without the `-a` its assignment makes needless.
        bound = lane_digest._literal_arrays(_LOCAL_ARRAY.sub("local ", function).split("\n"))
        arrays = {f"${{{name}[@]}}": held for name, held in {**bound, **dict.fromkeys(_parting_arrays(function), [])}.items()}
        test_file: list[str] | None = None
        for line in function.split("\n"):
            at = line.find(f"{_TEST_FILE} ")
            if at >= 0 and not line[:at].strip():
                said = [lane_digest._expand(w, given) for w in (_words(line) or ())[1:]]
                test_file = said if 2 <= len(said) <= 3 and not any("$" in w for w in said) else None
                given.pop(_TEST_FILE_PREFIX, None)
                if test_file is not None:
                    given[_TEST_FILE_PREFIX] = _of_file(tree, dirs, *test_file[:2])[1]
                continue
            call = _CALL.search(line)
            if call is None:
                continue
            words = _words(line[call.start():])
            if words is None:
                unread += 1
                continue
            words = [lane_digest._expand(w, given) for word in words[1:] for w in arrays.get(word, (word,))]
            c = next((k for k in range(1, len(words) - 1) if words[k:k + 2] == ["cargo", "test"]), None)
            if c is None:
                if "--ignored" in words:
                    named = tuple(w for w in words[1:] if "$" not in w and not w.startswith("-"))
                    out.append(Leg(f"{RUNCI}:{call.group(1)} ({words[0]})", PROGRAM, None, named, False, frozenset(), None,
                                   ignored=True, others=False))
                continue
            legs = _read_call(tree, dirs, f"{RUNCI}:{call.group(1)} ({words[0]})", words[c + 2:], test_file)
            out.extend(legs)
            unread += sum(1 for w in legs[0].filters if "$" in w) if legs else 1
    return [leg._replace(filters=tuple(f for f in leg.filters if "$" not in f), computed=any("$" in f for f in leg.filters))
            for leg in out], unread


def _of_file(tree, dirs: dict[str, list[str]], package: str, name: str) -> tuple[frozenset[str], str]:
    """The target that holds the test file `name` of `package` and what the paths of its tests start with:
    a target of its own, or a module of a merged one (`scripts/lib/test_target.sh`)."""
    if any(posixpath.join(d, f"tests/{name}.rs") in tree.entries for d in dirs.get(package, ())):
        return frozenset({f"root:tests/{name}.rs"}), ""
    return frozenset({"tests"}), f"files::{name}::"


def _read_call(tree, dirs: dict[str, list[str]], where: str, args: list[str], test_file: list[str] | None) -> list[Leg]:
    """The leg of each package a `cargo test` call's arguments name, `test_file` the words `wz_test_args` was
    given before it, or the one of every member (`EVERY`); none when a package is no literal word, or where
    every member is of another workspace, which the call names by its manifest."""
    packages: list[str] = []
    without: list[str] = []
    every = elsewhere = apart = ignored = False
    others = True
    targets: set[str] = set()
    filters: list[str] = []
    skips: list[str] = []
    features: set[str] = set()
    default = read = True
    exact = False
    of_file = ""
    i = 0
    after = False
    while i < len(args):
        w = args[i]
        if not after and w == "--":
            after = True
        elif not after:
            flag, eq, value = w.partition("=")
            if flag in _CARGO_VALUES:
                if not eq:
                    value = args[i + 1] if i + 1 < len(args) else ""
                    i += 1
                if flag in ("-p", "--package"):
                    packages.append(value)
                elif flag == "--exclude":
                    without.append(value)
                elif flag == "--manifest-path":
                    elsewhere = True
                elif flag in ("--features", "-F"):
                    features.update(value.replace(",", " ").split())
                    read = read and "$" not in value
                elif flag in ("--test", "--bin", "--example", "--bench"):
                    targets.add(f"{flag[2:]}:{value}")
                    read = read and "$" not in value
            elif w == _TEST_FILE_WORD and test_file is not None:
                at, inside = _of_file(tree, dirs, *test_file[:2])
                targets |= at
                of_file = inside + "".join(test_file[2:])
                filters.extend([of_file] if of_file else [])
            elif w in ("--lib", "--bins", "--tests", "--examples", "--benches"):
                targets.add(w[2:])
            elif w == "--no-default-features":
                default = False
            elif w in ("--workspace", "--all"):
                every = True
            elif every and w.startswith("$"):
                apart = True
            elif w == "--all-targets" or "$" in w and w.startswith("-") or "WZ_TEST_ARGS" in w:
                targets.add("*")
                read = read and "$" not in w
            elif w == "--all-features":
                read = False
            elif not w.startswith("-"):
                filters.append(w)
                read = read and "$" not in w
        else:
            flag, eq, value = w.partition("=")
            if flag in _LIBTEST_VALUES:
                value = value if eq else args[i + 1] if i + 1 < len(args) else ""
                i += 0 if eq else 1
                if flag == "--skip":
                    skips.append(value)
            elif w == "--exact":
                exact = True
            elif w in ("--ignored", "--include-ignored"):
                ignored, others = True, w == "--include-ignored"
            elif not w.startswith("-"):
                filters.append(w)
        i += 1
    # The path of a file's module is no test's whole name, so it selects none beside the names of a call that
    # asks for them exactly.
    if exact and len(filters) > 1:
        filters = [f for f in filters if f != of_file or not f.endswith("::")]
    # A word the shell computes may name a feature or a target, and every feature is named by no word.
    asks = (frozenset(features), default) if read else None
    if every:
        packages = [EVERY]
    if every and elsewhere or any("$" in word for word in (*packages, *without)):
        return []
    beside = frozenset(packages) if len(packages) > 1 else frozenset()
    return [Leg(where, package, None if not targets or "*" in targets else frozenset(targets), tuple(filters), exact,
                frozenset(), asks, tuple(skips), ignored=ignored, others=others, beside=beside,
                without=frozenset(without), apart=apart) for package in packages]


class Made(NamedTuple):
    """What a build of some packages may turn on."""

    #: the features of each of them, None for one whose features are not read
    features: dict[str, frozenset[str] | None]
    #: whether it turns on a feature that puts a member apart (`APART`)
    apart: bool


#: The packages a command builds together, the features it names and whether it builds the default sets.
BuildOf = tuple[frozenset[str], tuple[frozenset[str], bool]]


class Built:
    """The features of its package a leg's build may turn on."""

    def __init__(self, tree) -> None:
        self.tree = tree
        self.spaces = lane_graph.workspaces(tree)
        self.known: dict[BuildOf, Made] = {}
        #: (package, feature) of each feature that puts a member apart
        self.apart: frozenset[tuple[str, str]] = frozenset(_APART_FEATURE.findall(tree.text(APART) or ""))

    def beside(self, packages: set[str]) -> list[str]:
        """The names of the packages of each workspace that holds one of `packages`."""
        held = [{ws.packages[k].name for k in ws.members} for ws in self.spaces.values()]
        return sorted({name for names in held if names & packages for name in names})

    def features(self, leg: Leg) -> frozenset[str] | None:
        """None where they are not read, and every `cfg` is then taken as met."""
        return None if leg.asks is None else self._made(leg).features.get(leg.package)

    def _made(self, leg: Leg) -> Made:
        key = _build_of(leg)
        if key not in self.known:
            self.known[key] = self._read(*key)
        return self.known[key]

    def members(self, leg: Leg, packages: set[str]) -> list[Leg]:
        """The legs of a call of every member of the workspace that holds one of `packages`, one a member it
        builds; `leg` alone for any other."""
        if leg.package != EVERY:
            return [leg]
        built = frozenset(p for p in self.beside(packages) if p not in leg.without
                          and not (leg.apart and self._made(_plain(p)).apart))
        return [leg._replace(package=p, beside=built) for p in sorted(built)]

    def know(self, legs: Iterable[Leg], run: Run) -> None:
        """Has `run` read the features of the builds of `legs`, for `features` to answer from."""
        keys = sorted({_build_of(leg) for leg in legs if leg.asks is not None} - self.known.keys(),
                      key=lambda key: (sorted(key[0]), sorted(key[1][0]), key[1][1]))
        parts = [keys[i:i + 8] for i in range(0, len(keys), 8)]
        for part, made in zip(parts, run(lambda i: [self._read(*key) for key in parts[i]], len(parts))):
            self.known.update(zip(part, made))

    def _read(self, packages: frozenset[str], asks: tuple[frozenset[str], bool]) -> Made:
        found = [[(root, key) for root, ws in self.spaces.items() for key in ws.find(package) if key in ws.members]
                 for package in sorted(packages)]
        if any(len(one) != 1 for one in found) or len({one[0][0] for one in found}) != 1:
            return Made({}, False)
        ws = self.spaces[found[0][0][0]]
        keys = {ws.packages[one[0][1]].name: one[0][1] for one in found}
        sets = lane_graph.feature_sets(self.tree, ws, {key: lane_graph.Ask(*asks) for key in keys.values()})
        return Made({name: sets.get(key) for name, key in keys.items()},
                    any((ws.packages[key].name, feature) in self.apart for key, on in sets.items() for feature in on or ()))


class Verdict(NamedTuple):
    #: each filter that names nothing, and each whose every test is out of its leg's build
    findings: list[str]
    #: the number of filters read
    read: int
    #: the number of filters the shell computes
    computed: int
    #: the number of legs read without the features of their build
    unbuilt: int
    #: (package, test, the least it asks) of each test only a feature build compiles that no leg selects
    unclaimed: list[tuple[str, str, str]]
    #: the number of tests only a feature build compiles
    gated: int


#: The targets whose tests `cargo test` runs: the library, the binaries and the test targets.
TESTED = frozenset({"lib", "bins", "tests"})


def skipped(tree) -> frozenset[tuple[str, str]]:
    """(package, test) of each row of the census's `SKIPS`."""
    rows = re.search(r"(?ms)^SKIPS=\($(.*?)^\)$", tree.text(CENSUS) or "")
    return frozenset(re.findall(r'(?m)^[ \t]*"([^|"\n]+)\|([^|"\n]+)\|', rows.group(1))) if rows else frozenset()


def unlisted(tree) -> frozenset[str]:
    """The packages no build with every feature on is made of, whose tests the census lists none of."""
    apart = re.search(r'(?m)^excluded="([^"]*)"', tree.text(FEATURES) or "")
    return frozenset(apart.group(1).split()) if apart else frozenset()


def _build_of(leg: Leg) -> BuildOf:
    """What the command of `leg`, whose features are read, builds."""
    return leg.beside or frozenset({leg.package}), leg.asks or (frozenset(), True)


def _plain(package: str) -> Leg:
    """The build of `package` with its default features, as a leg that names no test."""
    return Leg("", package, None, (), False, frozenset(), (frozenset(), True))


def _package_names(tree, dirs: list[str], targets: frozenset[str] | None, texts: Texts) -> Names:
    """What a filter may select in `targets` of the package in `dirs`."""
    roots: dict[str, lane_graph.Needs] = {}
    for d in dirs:
        asked = required_features(tree, d)
        roots.update({r: asked.get(r, _ANY) for r in target_roots(tree, d, targets)})
    return crate_names(tree, roots, texts)


def _selects(leg: Leg, test: str) -> bool:
    """Whether `leg` runs `test`, where its build has it."""
    if test in leg.handed or leg.computed or any(s in test for s in leg.skips):
        return False
    return not leg.filters or any(f == test if leg.exact else f in test for f in leg.filters)


#: What an ignored test says of itself that asks for no leg: that its output is read by a person and judges nothing,
#: that a job of another system runs it, or whose child process it is.
_READ_BY_HAND = re.compile(r"\b(?:measurement|for their figures)\b")
_ANOTHER_SYSTEMS = re.compile(r"\bthe Platform \w+ job\b")
_CHILD_OF = re.compile(r"\bthe child run of (\w+)")
#: The command of `bx.toml` an ignored test says runs it, on a machine that has what the legs' hosts lack.
_BX_COMMAND = re.compile(r"\brun by bx ([\w.-]+)")
#: The layer an ignored test says runs it.
_SAID_LAYER = re.compile(r"\bLayer (\w+)")


def _commands_of(tree) -> dict[str, str]:
    """What each command of `bx.toml` runs."""
    held = lane_graph.read_toml(tree.text(BX_TOML) or "").get("commands") or {}
    return {name: str(command.get("run") or "") for name, command in held.items() if isinstance(command, dict)}


def _asks_no_leg(test: str, reason: str, functions: frozenset[str], commands: dict[str, str]) -> bool:
    """Whether `test`, ignored for `reason`, is owed no leg, `functions` the names of the package's tests
    and `commands` those of `bx.toml`: the command a reason names has to name the test."""
    child, command = _CHILD_OF.search(reason), _BX_COMMAND.search(reason)
    return bool(_READ_BY_HAND.search(reason) or _ANOTHER_SYSTEMS.search(reason) or child and child.group(1) in functions
                or command and test.rpartition("::")[2] in commands.get(command.group(1), "").split())


def _said_to_run(leg: Leg, reason: str) -> bool:
    """Whether `reason` names the layer of a lane's call as what runs its test (the label starts with it)."""
    return any(f"({layer} " in leg.where for layer in _SAID_LAYER.findall(reason))


def unclaimed(tree, dirs: dict[str, list[str]], table: list[Leg], calls: list[Leg], built: "Built",
              names: dict[tuple[str, frozenset[str] | None], Names], texts: Texts,
              only: frozenset[str] | None) -> tuple[list[tuple[str, str, str]], int]:
    """(package, test, the least it asks) of each test no leg runs, of each package of the legs' workspace,
    `only` those named where it names any, and how many only a feature build compiles. A leg of the table
    runs a test that is not ignored, and so may a call of `run-ci.sh` whose features are read. One the census
    lists, since a build with every feature on has it and the default build has not, is a leg of the table's
    to run, or a row of `SKIPS`. An ignored one is a call's that asks for the ignored tests; where the
    features of that call are not read, or the program it runs, the test has to say its layer runs it."""
    listless = unlisted(tree)
    legs: dict[str, list[tuple[Leg, bool]]] = {}
    for leg, lane in (*((leg, False) for leg in table), *((leg, True) for leg in calls)):
        legs.setdefault(leg.package, []).append((leg, lane))
    excused = skipped(tree)
    commands = _commands_of(tree)
    out: dict[tuple[str, str], str] = {}
    gated = 0
    for package in built.beside({leg.package for leg in table}):
        default = built.features(_plain(package))
        if package not in dirs or default is None or not (only is None or package in only):
            continue
        of = _package_names(tree, dirs[package], TESTED, texts)
        ignored = {test: "" for test, _ in of.ignored} | {test: why for test, why in of.ignored if why}
        functions = frozenset(t.rpartition("::")[2] for t, asks in of.tests if (t, asks) not in ignored)
        tests = {(t, asks) for t, asks in of.tests if _in_some_build(asks)
                 and not _asks_no_leg(t, ignored.get((t, asks), ""), functions, commands)}
        only_with = {test for test in tests if not _has(test[1], default)}
        gated += len({t for t, _ in only_with})
        listed = {(t, asks) for t, asks in only_with - ignored.keys() if package not in listless and _in_every_feature(asks)}
        for leg, lane in (*legs.get(package, ()), *legs.get(PROGRAM, ())):
            features = built.features(leg)
            key = (package, leg.targets)
            if leg.targets is not None and key not in names:
                names[key] = _package_names(tree, dirs[package], leg.targets, texts)
            here = tests if leg.targets is None else tests & names[key].tests
            if lane:
                here = here - listed
            tests -= {test for test in here if _selects(leg, test[0]) and (leg.ignored if test in ignored else leg.others)
                      and (_has(test[1], features) if features is not None
                           else not lane or test in ignored and _said_to_run(leg, ignored[test]))}
        for test, asks in sorted(tests):
            if (package, test) not in excused:
                least = min(asks, key=lambda alt: (len(alt), alt)) or ("no feature",)
                out.setdefault((package, test), ", ".join((*least, *(("--ignored",) if (test, asks) in ignored else ()))))
    return [(*at, asks) for at, asks in sorted(out.items())], gated


def _wants_a_leg(package: str, test: str, asks: str) -> str:
    return f"{package}'s {test} asks for {asks}, and no leg of {LEGS_TABLE} or call of {RUNCI} runs it so"


def moved_packages(base, tip) -> frozenset[str] | None:
    """The packages whose tests the change from `base` to `tip` can give or take a leg: those whose sources
    it moves, and those of each leg, lane, excuse and census it adds or takes away. None for every one, where
    it moves a manifest or a lock: a leg's features are read through the packages its build reaches."""
    before, after = base.entries, tip.entries
    paths = {p for p in before.keys() | after.keys() if before.get(p) != after.get(p)}
    if APART in paths or BX_TOML in paths and _commands_of(base) != _commands_of(tip) or any(posixpath.basename(p) in ("Cargo.toml", "Cargo.lock") for p in paths):
        return None
    at = package_dirs(tip)
    out = {package for package, dirs in at.items() for d in dirs
           if any(p.startswith(d + "/") and p.endswith(".rs") for p in paths)}
    if LEGS_TABLE in paths:
        out |= {leg.package for leg in set(table_legs(base, at)) ^ set(table_legs(tip, at))}
    if paths & {RUNCI, *FORM_TABLES}:
        # A call that only moved in the script is the call it was.
        calls = [{leg._replace(where="") for leg in guarded_legs(tree, at)[0]} for tree in (base, tip)]
        out |= {leg.package for leg in calls[0] ^ calls[1]}
        if out & {EVERY, PROGRAM}:
            return None
    if CENSUS in paths:
        out |= {package for package, _ in skipped(base) ^ skipped(tip)}
    if FEATURES in paths:
        out |= unlisted(base) ^ unlisted(tip)
    return frozenset(out)


def findings(tree, only: frozenset[str] | None = None, run: Run = in_turn, built: Built | None = None,
             texts: Texts | None = None) -> Verdict:
    """The verdict of `tree`, of the packages `only` names where it names any, its parts read by `run`. `built` and
    `texts` hold what is read of it already, and are given the rest."""
    dirs = package_dirs(tree)
    guarded, unread = guarded_legs(tree, dirs)
    built = Built(tree) if built is None else built
    texts = Texts() if texts is None else texts
    out: list[str] = []
    # What is wrong of each filter by the call it is of, and the filters of a call one of its builds holds a
    # test for: a lane may pass over a form of a loop, so a call selects nothing where it does in no form.
    empty: dict[tuple[str, int], str] = {}
    held: set[tuple[str, int]] = set()
    read = unbuilt = 0
    names: dict[tuple[str, frozenset[str] | None], Names] = {}
    table = table_legs(tree, dirs)
    home = {leg.package for leg in table}
    # Which members a call of every one leaves out is read from each member's own build.
    whole = any(leg.apart for leg in guarded)
    built.know([_plain(package) for package in dirs if whole or only is None or package in only], run)
    guarded = [one for leg in guarded for one in built.members(leg, home)]
    ran = [leg for leg in table + guarded if only is None or leg.package in only]
    built.know(ran, run)
    read_of = {leg.package for leg in ran} | set(built.beside(home))
    read_texts(tree, [d for package in sorted(read_of & dirs.keys()) if only is None or package in only
                      for d in dirs[package]], texts, run)
    for leg in table + guarded:
        if not leg.filters or leg.package == PROGRAM or not (only is None or leg.package in only):
            continue
        if leg.package not in dirs:
            out.append(f"{leg.where}: its package {leg.package} is no package of the tree")
            continue
        key = (leg.package, leg.targets)
        if key not in names:
            names[key] = _package_names(tree, dirs[leg.package], leg.targets, texts)
        features = built.features(leg)
        unbuilt += features is None
        place = _CALL_LINE.match(leg.where)
        for nth, filt in enumerate(leg.filters):
            read += 1
            at = (place.group(0) if place else leg.where, nth)
            selected = set(names[key].selected(filt, leg.exact))
            if any(features is None or _has(asks, features) for asks in selected):
                held.add(at)
                continue
            how = "exactly " if leg.exact else ""
            of = "every target" if leg.targets is None else ", ".join(sorted(leg.targets))
            if not selected:
                empty.setdefault(at, f"{leg.where}: the filter {filt!r} {how}names no test or module of {leg.package} "
                                     f"({of}): the leg would list no test")
                continue
            # `cfg(any())` is met by no build, so it has no nearest set.
            missing = min((sorted(f for f in alt if not _has(((f,),), features)) for asks in selected for alt in asks),
                          key=lambda lacks: (len(lacks), lacks), default=["what no build has"])
            empty.setdefault(at, f"{leg.where}: every test of {leg.package} ({of}) the filter {filt!r} {how}names is "
                                 f"behind a feature the leg does not build (the nearest asks {', '.join(missing)}): the "
                                 "leg would list no test")
    out.extend(said for at, said in empty.items() if at not in held)
    if whole and not built.apart:
        out.append(f"{RUNCI}: a call of every member leaves out what the shell computes, and {APART} states no feature "
                   "that puts a member apart: which members the call tests is not read")
    left, gated = unclaimed(tree, dirs, table, guarded, built, names, texts, only)
    return Verdict(out, read, unread, unbuilt, left, gated)


def ships_unrun(tree) -> list[str]:
    """What is wrong of each profile `LIBRARY` ships in that no leg of the table runs the whole tests of `ENGINE` in."""
    dirs = package_dirs(tree)
    if not {LIBRARY, ENGINE} <= dirs.keys():
        return []
    try:
        ships = row_table.forms(row_table.parse(tree.text(row_table.LANE_FORMS_DERIVED) or ""), SHIPPED)
    except row_table.Malformed as said:
        return [f"{row_table.LANE_FORMS_DERIVED}: {said}: which features {LIBRARY} ships with is not read"]
    space = next(((ws, ws.find(LIBRARY)[0], ws.find(ENGINE)[0]) for ws in lane_graph.workspaces(tree).values()
                  if len(ws.find(LIBRARY)) == len(ws.find(ENGINE)) == 1), None)
    if space is None:
        return [f"{LIBRARY} and {ENGINE} are in no one workspace: which form the engine ships in is not read"]
    ws, library, engine = space
    root = f"{ws.root}/Cargo.toml" if ws.root else "Cargo.toml"
    model = lane_graph.feature_model(tree.text(f"{dirs[ENGINE][0]}/Cargo.toml") or "", tree.text(root) or "")
    own = frozenset(model.features) - BESIDE if model is not None else frozenset()

    def on(key: str, features: Iterable[str], default: bool, dev: bool) -> frozenset[str]:
        ask = lane_graph.Ask(frozenset(features), default, frozenset({"lib"}), dev)
        return own & (lane_graph.feature_sets(tree, ws, {key: ask}).get(engine) or frozenset())

    whole = [(leg.where.rpartition(" ")[2], on(engine, *leg.asks, True)) for leg in table_legs(tree, dirs)
             if leg.package == ENGINE and leg.targets is None and leg.filters in (("",), (WHOLE,)) and leg.asks is not None]
    out: list[str] = []
    for profile, features in ships:
        form = on(library, features.split(","), False, False)
        if not form:
            out.append(f"{LIBRARY} turns no feature of {ENGINE} on in {profile}: the form it ships in is not read")
            continue
        name, near = min(whole, key=lambda leg: (len(leg[1] ^ form), leg[0]), default=("", frozenset()))
        if near == form:
            continue
        which = (f"the nearest, {name}, " + " and ".join(
            f"{word} {', '.join(sorted(names))}" for word, names in (("lacks", form - near), ("has", near - form)) if names)
            if name else f"it ships with {', '.join(sorted(form))}")
        out.append(f"no leg of {LEGS_TABLE} runs the tests of {ENGINE} (`{WHOLE}`) in the form {profile} ships in: {which}")
    return out


def ships_unfuzzed(tree) -> list[str]:
    """What is wrong of each package the fuzz targets of `LIBRARY` are in, by the features of the profile `FUZZED` it is
    built with: a feature none of its rows forwards leaves its targets unbuilt."""
    if LIBRARY not in package_dirs(tree):
        return []
    try:
        wanted = row_table.form(row_table.parse(tree.text(row_table.LANE_FORMS_DERIVED) or ""), SHIPPED, FUZZED).split(",")
    except row_table.Malformed as said:
        return [f"{row_table.LANE_FORMS_DERIVED}: {said}: which features the fuzz targets are built with is not read"]
    out: list[str] = []
    for package, manifest in fuzz_seeds.RESOLVED_PACKAGES.items():
        try:
            rows = fuzz_seeds.forwarded(tree.text(manifest) or "")
        except fuzz_seeds.FeatureError as said:
            out.append(f"{manifest}: {said}: which features {package} forwards is not read")
            continue
        missing = [name for name in wanted if name not in rows]
        if missing:
            out.append(f"{manifest}: no row forwards {', '.join(missing)}, which {FUZZED} turns on: the fuzz targets of {package} "
                       f"do not build; add `<name> = [\"{LIBRARY}/<name>\"]` for each, and name it in `default`")
    return out


def _say(seen: Verdict, said: list[str], of: str = "") -> int:
    """Prints what a reading found wrong and what it read; 1 where it found anything."""
    for line in said:
        print(f"leg-filter: FAIL -- {line}")
    print(f"leg-filter: {seen.read} filter(s) read, {len(seen.findings)} select no test, {seen.computed} computed "
          f"by the shell and not read, {seen.unbuilt} leg(s) read without the features of their build")
    print(f"leg-filter: {seen.gated} test(s) only a feature build compiles, {len(seen.unclaimed)} selected by no leg{of}")
    return 1 if said else 0


def check(tree, run: Run = in_turn) -> int:
    """Whether each leg's filter selects a test, a leg runs the engine in each form that ships and the fuzz targets build in
    theirs. How many tests no leg runs is said and refuses nothing."""
    seen = findings(tree, run=run)
    why = _unread(tree, seen)
    return _say(seen, [*([why] if why is not None else []), *seen.findings, *ships_unrun(tree), *ships_unfuzzed(tree)])


#: The line of a call of run-ci.sh in what is found of it, which any change above the call moves.
_CALL_LINE = re.compile("^" + re.escape(RUNCI) + r":\d+ ")


def added(base, tip, run: Run = in_turn) -> int:
    """Whether the change from `base` to `tip` brings no test without a leg, no filter that selects none, no form that
    ships with no leg of the engine's tests and no feature of one the fuzz targets are not built with.
    What `base` says already is no finding of the change: it is read only of the packages `tip` leaves something
    of, and of them only the sources the change moves, the others being what they are in `tip`."""
    moved = moved_packages(base, tip)
    built, texts = Built(tip), Texts()
    seen = findings(tip, moved, run, built, texts)
    left, wrong = seen.unclaimed, seen.findings
    if left or wrong:
        same = Texts()
        same.update((path, read) for path, read in texts.items() if base.entries.get(path) == tip.entries[path])
        # Where every package is moved the features of a build may be too: a manifest is what says them.
        stood = findings(base, moved if wrong else frozenset(package for package, _, _ in left), run,
                         Built(base) if moved is None else built, same)
        had = {at[:2] for at in stood.unclaimed}
        left = [at for at in left if at[:2] not in had]
        found = {_CALL_LINE.sub("", line) for line in stood.findings}
        wrong = [line for line in wrong if _CALL_LINE.sub("", line) not in found]
    ships: list[str] = []
    for of_form in (ships_unrun, ships_unfuzzed):
        new = of_form(tip)
        if new:
            stood_ships = of_form(base)
            ships += [line for line in new if line not in stood_ships]
    return _say(seen, [*wrong, *ships, *(f"{_wants_a_leg(*at)}: widen a leg's features or filter, add a leg, or name it in SKIPS of "
                                 f"{CENSUS} with what runs it" for at in left)],
                "" if moved is None else f", of {len(moved)} package(s) the change moves")


def _unread(tree, seen: Verdict) -> str | None:
    """Why `seen` says nothing of `tree`, or None. A workspace that is not read has no test behind a feature
    and so none without a leg, which would pass any table and file an empty one."""
    if seen.gated:
        return None
    return (f"no test of {CRATES}/ that only a feature build compiles was read"
            + "".join(f"; the workspace at {at or '.'}: {why}" for at, why in sorted(lane_graph.broken(tree).items())))


def tell_owed(tree, run: Run = in_turn) -> int:
    """Prints `<package> <test> asks <features>` of each test of `tree` owed a leg. One whose tests cannot be
    read has no list, and says why."""
    seen = findings(tree, run=run)
    why = _unread(tree, seen)
    if why is not None:
        print(f"leg-filter: FAIL -- {why}", file=sys.stderr)
        return 1
    for package, test, asks in seen.unclaimed:
        print(f"{package} {test} asks {asks}")
    return 0


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"leg-filter selftest: {name} FAILED {detail}")
        cases += 1

    # The reader of a text: which functions are tests and where, which modules it declares.
    text = ('#![allow(dead_code)]\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn a() {}\n'
            '    #[tokio::test(flavor = "multi_thread")]\n    async fn b() {}\n    #[cfg(all(test, feature = "x"))]\n'
            '    #[test]\n    pub(crate) fn c() {}\n    fn helper() {}\n    #[path = "far/d.rs"]\n    mod d;\n'
            '    proptest! {\n        #[test]\n        fn e(x in 0..1u8) {}\n    }\n}\n#[test]\nfn f() {}\n'
            'macro_rules! m { ($n:ident) => { #[test] fn $n() {} } }\nm!(g);\nstruct S;\nimpl S { #[inline] fn h() {} }\n'
            '#[cfg(feature = "y")]\nmod t;\n#[cfg(feature = "z")]\nmod u {\n    #![cfg(not(feature = "w"))]\n'
            '    #[cfg(any(feature = "p", feature = "q"))]\n    #[test]\n    pub(super) fn i() {}\n    m!(j);\n}\n'
            '#[test]\nfn k() {}\n')
    read = rust_tests(text)
    # Red if an attribute's parentheses, an async test, a `pub(crate)` or a macro's braces hide a test,
    # or a function no test attribute marks reads as one.
    expect("the tests of a text are each function a test attribute marks, by its module path",
           sorted(t for t, _ in read.tests) == ["f", "k", "tests::a", "tests::b", "tests::c", "tests::e", "u::i"],
           read.tests)
    expect("a module declaration is read with its module, its path literal and what its cfg asks",
           read.decls == ((("tests",), "d", "far/d.rs", _ANY), ((), "t", None, (("y",),))), read.decls)
    macros, made = {m for m, _ in read.macros}, {m for m, _ in read.made}
    expect("an item macro's module and the identifiers it is given are read",
           ("" in macros and "g" in made and "tests" in macros), (macros, made))
    # Red if a cfg is read as of the item before or after its own, if a module's is not of what it
    # holds, or if one that asks for no feature (`test`, `not(..)`) is read as asking.
    asked = {**dict(read.tests), **dict(read.made)}
    expect("each test is read with what the cfgs on it and on its modules ask",
           [asked[t] for t in ("tests::a", "tests::b", "tests::c", "u::i", "u::j", "k")]
           == [_ANY, _ANY, (("x",),), (("!w", "p", "z"), ("!w", "q", "z")), (("!w", "z"),), _ANY], asked)
    # Red if an inner attribute is read as of the next item, or as of nothing.
    whole = rust_tests('#![cfg(all(unix, feature = "x"))]\nuse a::b;\n#[test]\nfn a() {}\n')
    expect("a text's own cfg is asked of every test of it", whole.tests == (("a", (("x",),)),), whole.tests)

    legs = ('# the header\n\n"core:--test=t:00000003" = "core|hook|--test=t|"\n"core:--test=t:00000003 x" = ""\n'
            '"core:files::t:::00000001" = "core|hook|files::t::|"\n"core:files::t:::00000001 x" = ""\n'
            '"core:gone:::00000002" = "core|hook|gone::|"\n"core:gone:::00000002 x" = ""\n')
    runci = ('layer_x() {\n    _runci_guarded_test "X one" \\\n        cargo test -p core --test it -- files::t::a --exact\n'
             '    _runci_guarded_test "X lib" cargo test -p core --lib -- unit::b || return 1\n'
             '    _runci_guarded_test "X made" cargo test -p core --lib -- case_c\n'
             '    _runci_guarded_test "X wrong target" cargo test -p core --lib -- files::t::\n'
             '    _runci_guarded_test "X computed" cargo test -p core --features "$f" -- "$name"\n'
             '    _runci_guarded_test "X gone" cargo test -p core -- removed_test\n'
             '    _runci_guarded_test "X bin" cargo test -p core --bin core tool::tests::c >"$log" 2>&1 && return 0\n'
             '    _runci_guarded_test "X exact" cargo test -p core --test it -- files::t --exact\n'
             '    _runci_guarded_test "X made module" cargo test -p core --lib -- family_tests::\n}\n')
    files = {
        "crates/core/Cargo.toml": '[package]\nname = "core"\nversion = "0.1.0"\n',
        "crates/core/src/lib.rs": ("mod unit;\nmacro_rules! case { ($n:ident) => { #[test] fn $n() {} } }\ncase!(case_c);\n"
                                   "macro_rules! family { (tests: $t:ident) => { mod $t { #[test] fn one() {} } } }\n"
                                   "family!(tests: family_tests);\n"),
        "crates/core/src/main.rs": "mod tool;\n",
        "crates/core/src/tool.rs": "#[cfg(all(test, feature = \"x\"))]\nmod tests {\n    #[test]\n    fn c() {}\n}\n",
        # An expression macro's words name no test: `removed_test` stays gone.
        "crates/core/src/unit.rs": ("#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {}\n}\n#[tokio::test]\nasync fn b() {}\n"
                                    "fn helper(removed_test: u8) {\n    println!(\"{}\", removed_test);\n}\n"),
        "crates/core/tests/it/main.rs": "mod files;\n",
        "crates/core/tests/it/files/mod.rs": "mod t;\n",
        "crates/core/tests/it/files/t.rs": "#[test]\nfn a() {}\n",
        LEGS_TABLE: legs,
        RUNCI: runci,
    }
    tree = MemoryTree(files)
    found, read, unread, *_ = findings(tree)
    # Red if a filter whose test is gone reads as one that names a test, or one whose test is
    # defined (in an integration target, an inline module, an async test, a macro) reads as gone.
    expect("each filter that names nothing is a finding, and only those", sorted(found) == sorted([
        f"{LEGS_TABLE} leg core:gone:::00000002: the filter 'gone::' names no test or module of core (every "
        "target): the leg would list no test",
        f"{RUNCI}:6 (X wrong target): the filter 'files::t::' names no test or module of core (lib): the leg "
        "would list no test",
        f"{RUNCI}:8 (X gone): the filter 'removed_test' names no test or module of core (every target): the "
        "leg would list no test",
        f"{RUNCI}:10 (X exact): the filter 'files::t' exactly names no test or module of core (test:it): the "
        "leg would list no test",
    ]), found)
    expect("a computed filter is counted and not read", (read, unread) == (11, 1), (read, unread))
    # Red if a module a macro makes of an identifier it is given reads as missing under its `::`.
    expect("a filter that ends at a module a macro makes selects its tests",
           not any("family_tests" in f for f in found), found)
    expect("a test the tree still defines selects its filter",
           not any("files::t::'" in f and "leg core:files" in f for f in found), found)
    # Red if a test removed from the tree is still read as there: the fixture without it.
    gone = MemoryTree({**files, "crates/core/tests/it/files/t.rs": "fn helper() {}\n"})
    after = findings(gone).findings
    expect("removing a test turns its filters red",
           any("leg core:files::t:::00000001" in f for f in after) and any("(X one)" in f for f in after), after)

    # A package a workspace reads, so a leg's features are known: `push` is on by default and by
    # `put`, and the gated modules hold every test their filters name.
    manifest = ('[package]\nname = "gate"\nversion = "0.1.0"\n\n[features]\ndefault = ["push"]\npush = []\nput = ["push"]\n'
                'room = []\n\n[dependencies]\nbase = { path = "../base" }\n\n[[test]]\nname = "asks"\npath = "tests/asks.rs"\n'
                'required-features = ["room"]\n')
    built = {
        "crates/Cargo.toml": '[workspace]\nmembers = ["gate", "base"]\n',
        "crates/Cargo.lock": ('version = 3\n\n[[package]]\nname = "base"\nversion = "0.1.0"\n\n[[package]]\nname = "gate"\n'
                              'version = "0.1.0"\ndependencies = [\n "base",\n]\n'),
        "crates/base/Cargo.toml": '[package]\nname = "base"\nversion = "0.1.0"\n',
        "crates/base/src/lib.rs": "",
        "crates/gate/Cargo.toml": manifest,
        "crates/gate/src/lib.rs": "#[cfg(test)]\nmod tests;\n",
        "crates/gate/src/tests.rs": ('#[cfg(feature = "push")]\nmod reader_room;\nmod split {\n    #[cfg(feature = "room")]\n'
                                     '    #[test]\n    fn a() {}\n    #[cfg(feature = "push")]\n    #[test]\n    fn b() {}\n}\n'),
        "crates/gate/src/tests/reader_room.rs": "#[test]\nfn a() {}\n",
        "crates/gate/tests/asks.rs": "#[test]\nfn a() {}\n",
        "crates/gate/tests/held.rs": '#![cfg(feature = "room")]\n#[test]\nfn a() {}\n',
        "crates/gate/tests/it/main.rs": "mod files;\n",
        "crates/gate/tests/it/files/mod.rs": '#[cfg(feature = "push")]\nmod put;\n',
        "crates/gate/tests/it/files/put.rs": "#[test]\nfn a() {}\n",
    }

    def of(rows: list[str], calls: str = "") -> Verdict:
        return findings(MemoryTree({**built, LEGS_TABLE: row_table.legs_text(rows), RUNCI: calls}))

    out = of(["gate|hook|-default|tests::reader_room::", "gate|hook|-default,room|tests::reader_room::",
              "gate|hook|-default,push|tests::reader_room::", "gate|hook|-default,put|tests::reader_room::",
              "gate|hook|room|tests::reader_room::", "gate|hook|-default|tests::split::", "gate|hook|-default,room|tests::split::",
              "gate|hook|-default|--test=put", "gate|hook|room|--test=put", "gate|hook|-default|--test=held",
              "gate|hook|room|--test=held", "gate|hook|push|--test-target=asks", "gate|hook|room|--test-target=asks",
              "gate|hook|@env:WZ_A=b,-default|"])
    behind = ("every test of gate ({}) the filter {!r} names is behind a feature the leg does not build (the nearest "
              "asks {}): the leg would list no test")
    # Red if a leg without the default set passes a filter whose every test asks for a feature of that set
    # (the two `reader_room` rows), if one that names the feature, or one that turns it on, is refused,
    # or if a filter that keeps one test is. The table's rows are sorted, so the names carry their places.
    expect("a filter whose every test is behind a feature the leg does not build is a finding", sorted(out.findings) == sorted([
        f"{LEGS_TABLE} leg gate:tests::reader_room:::0: " + behind.format("every target", "tests::reader_room::", "push"),
        f"{LEGS_TABLE} leg gate:tests::reader_room:::1: " + behind.format("every target", "tests::reader_room::", "push"),
        f"{LEGS_TABLE} leg gate:tests::split:::5: " + behind.format("every target", "tests::split::", "push"),
        f"{LEGS_TABLE} leg gate:--test=put:7: " + behind.format("tests", "files::put::", "push"),
        f"{LEGS_TABLE} leg gate:--test=held:9: " + behind.format("root:tests/held.rs", "", "room"),
        f"{LEGS_TABLE} leg gate:--test-target=asks:11: " + behind.format("test:asks", "", "room"),
        f"{LEGS_TABLE} leg gate:*:13: " + behind.format("every target", "", "push"),
    ]), "\n".join(out.findings))
    expect("the features of every leg of a package a workspace reads are read", out.unbuilt == 0, out.unbuilt)
    calls = ('layer_x() {\n    _runci_guarded_test "a" cargo test -p gate --no-default-features --lib -- reader_room::\n'
             '    _runci_guarded_test "b" cargo test -p gate --no-default-features --features "room,put" --lib -- reader_room::\n'
             '    _runci_guarded_test "c" cargo test -p gate --no-default-features --features "$f" --lib -- reader_room::\n'
             '    _runci_guarded_test "d" cargo test -p gate --no-default-features --all-features --lib -- reader_room::\n'
             '    _runci_guarded_test "e" cargo test -p gate --lib -- reader_room::\n}\n')
    out = of([], calls)
    # Red if a call's feature words are read into its filters, or a computed one is taken for none.
    expect("a call is read with the features it names, and one that computes them without", (out.findings, out.unbuilt) == (
        [f"{RUNCI}:2 (a): " + behind.format("lib", "reader_room::", "push")], 2), out)

    # The form that ships: its library turns `push` and `room` on of the engine by its own `peer`, and the engine's `push`
    # turns `queue` on.
    engine = ('[package]\nname = "wz-capi-coop"\nversion = "0.1.0"\n\n[features]\ndefault = ["std", "extra"]\nstd = []\nextra = []\n'
              'queue = []\npush = ["queue"]\nroom = []\n')
    interface = ('[package]\nname = "wz-capi-pico"\nversion = "0.1.0"\n\n[features]\npeer = ["wz-capi-coop/room"]\n\n[dependencies]\n'
                 'wz-capi-coop = { path = "../wz-capi-coop", default-features = false, features = ["push"] }\n')
    shipping = {"crates/Cargo.toml": '[workspace]\nmembers = ["wz-capi-coop", "wz-capi-pico"]\n',
                "crates/Cargo.lock": ('version = 3\n\n[[package]]\nname = "wz-capi-coop"\nversion = "0.1.0"\n\n[[package]]\n'
                                      'name = "wz-capi-pico"\nversion = "0.1.0"\ndependencies = [\n "wz-capi-coop",\n]\n'),
                "crates/wz-capi-coop/Cargo.toml": engine, "crates/wz-capi-coop/src/lib.rs": "",
                "crates/wz-capi-pico/Cargo.toml": interface, "crates/wz-capi-pico/src/lib.rs": "",
                row_table.LANE_FORMS_DERIVED: ('# the header\n\n# those that ship\n"forms pico-shipped" = "each"\n'
                                               '"forms pico-shipped host" = "peer"\n')}

    def ships(*rows: str, **files: str) -> list[str]:
        moved_files = {"engine": "crates/wz-capi-coop/Cargo.toml", "table": row_table.LANE_FORMS_DERIVED}
        return ships_unrun(MemoryTree({**shipping, LEGS_TABLE: row_table.legs_text(list(rows)),
                                       **{moved_files[name]: text for name, text in files.items()}}))

    form = "wz-capi-coop|lane|-default,push,room,std|tests::|"
    # Red if a leg is held to the names it states and not to what they turn on, or if `std` is held against it.
    expect("a leg in the form that ships passes, whatever of it it names", (ships(form), ships(
        "wz-capi-coop|lane|-default,push,queue,room,std|tests::|")) == ([], []), ships(form))
    # Red if a leg of some of the tests, or of another package, is taken for one of them all.
    none = ships("wz-capi-coop|lane|-default,push,room,std|tests::put::|", "wz-capi-pico|lane|peer|tests::|")
    expect("a form no leg runs the whole tests in is named by its profile", none == [
        f"no leg of {LEGS_TABLE} runs the tests of wz-capi-coop (`tests::`) in the form host ships in: "
        "it ships with push, queue, room"], none)
    # Red if a feature the leg lacks, or one it has beside, is let past: each hides what the form that ships makes of it.
    near = ships("wz-capi-coop|lane|push|tests::|")
    expect("the nearest leg is named with what it lacks and what it has beside", len(near) == 1 and near[0].endswith(
        "the nearest, wz-capi-coop:tests:::0, lacks room and has extra"), near)
    # Red if a tree whose forms are not read passes.
    unread_ships = ships(form, table='# the header\n\n# another set\n"forms other" = "each"\n"forms other host" = "peer"\n')
    expect("a table that does not say what ships is a finding", len(unread_ships) == 1 and "'pico-shipped'" in unread_ships[0], unread_ships)
    expect("an engine the library turns nothing on of is a finding", len(
        ships(form, engine='[package]\nname = "wz-capi-coop"\nversion = "0.1.0"\n')) == 1)
    expect("a tree without the library ships nothing", ships_unrun(MemoryTree(built)) == [])

    # The fuzz targets of the library are built with the profile `FUZZED`, each of whose features a row of theirs forwards.
    (fuzzed, rows_at), = fuzz_seeds.RESOLVED_PACKAGES.items()
    taken = ('# the header\n\n# those that ship\n"forms pico-shipped" = "each"\n'
             f'"forms pico-shipped {FUZZED}" = "peer,push"\n"forms pico-shipped other" = "alone"\n')

    def fuzz_files(rows: str, table: str = taken) -> dict[str, str]:
        return {**shipping, "crates/wz-capi-pico/Cargo.toml": interface.replace("peer =", "push = []\npeer ="),
                row_table.LANE_FORMS_DERIVED: table, rows_at: f'[package]\nname = "{fuzzed}"\n\n[features]\n{rows}'}

    def fuzz_of(rows: str) -> list[str]:
        return ships_unfuzzed(MemoryTree(fuzz_files(rows)))

    forwards = 'default = ["peer", "push"]\npeer = ["wz-capi-pico/peer"]\npush = ["wz-capi-pico/push"]\n'
    misses = 'default = ["peer"]\npeer = ["wz-capi-pico/peer"]\n'
    expect("a profile whose every feature the fuzz package forwards passes, whatever another ships with",
           fuzz_of(forwards) == [], fuzz_of(forwards))
    # Red if a feature the profile turns on and no row forwards is let past.
    unfuzzed = fuzz_of(misses)
    expect("a feature of the profile no row forwards is named", len(unfuzzed) == 1 and unfuzzed[0].startswith(
        f"{rows_at}: no row forwards push, which {FUZZED} turns on"), unfuzzed)
    # Red if a manifest that is gone, one that is not read, or a profile the table does not hold, passes.
    expect("a fuzz package that is not read is a finding", (
        len(ships_unfuzzed(MemoryTree({**shipping, row_table.LANE_FORMS_DERIVED: taken}))),
        len(fuzz_of('peer = "x"\n')), len(ships_unfuzzed(MemoryTree(shipping)))) == (1, 1, 1))
    expect("a tree without the library has no fuzz target of it", ships_unfuzzed(MemoryTree(built)) == [])

    # The tests no leg selects: `room` is off by default, `push` is on.
    apart = {"crates/gate/src/apart.rs": ('#[cfg(all(test, windows, feature = "room"))]\nmod other_host {\n    #[test]\n    fn a() {}\n}\n'
                                          '#[cfg(all(test, unix, feature = "room", not(feature = "put")))]\nmod without {\n    #[test]\n'
                                          '    fn a() {}\n}\n#[cfg(all(test, not(any(windows, not(feature = "put")))))]\nmod turned {\n'
                                          '    #[test]\n    fn a() {}\n}\n'),
             "crates/gate/src/lib.rs": "mod apart;\n#[cfg(test)]\nmod tests;\n"}

    #: the call that runs the default build of every member
    every = '    _runci_guarded_test "every" cargo test --workspace\n'

    def left(rows: list[str], calls: str = "", more: dict[str, str] | None = None) -> list[tuple[str, str, str]]:
        return findings(MemoryTree({**built, **apart, LEGS_TABLE: row_table.legs_text(["base|hook||", *rows]),
                                    RUNCI: calls + every, **(more or {})})).unclaimed

    room = [("gate", "a", "room"), ("gate", "tests::split::a", "room")]
    without, turned = ("gate", "apart::without::a", "!put, room"), ("gate", "apart::turned::a", "put")
    # Red if a test the default build has is asked for a leg, if one of another system is, if a `not` over
    # a `not` is not read as what it holds, or if a target's `required-features` ask nothing.
    expect("each test only a feature build compiles is named with what it asks while no leg selects it",
           left([]) == sorted([*room, turned, without]), left([]))
    # Red if a leg is taken to select what its filter, its build or its handoff leaves out. Two targets'
    # tests of one name are one name here, as they are to the census.
    expect("a leg claims what it selects in its build and nothing else",
           (left(["gate|hook|room|"]), left(["gate|hook|room|tests::", "gate|hook|room|--test=held", "gate|hook|push|apart::"]),
            left(["gate|hook|room,put||tests::split::a"]))
           == ([turned], [turned, without], [without, ("gate", "tests::split::a", "room")]),
           (left(["gate|hook|room|"]), left(["gate|hook|room|tests::", "gate|hook|room|--test=held", "gate|hook|push|apart::"]),
            left(["gate|hook|room,put||tests::split::a"])))
    call = '    _runci_guarded_test "a" cargo test -p gate --features {} --lib\n'
    # Red if the census's own population is left to a lane, or if what it cannot list is asked of the table
    # where a lane names its features, or if a lane whose features are computed is taken to run it.
    expect("a test no build with every feature has may be a lane's, and one the census lists may not",
           (left([], call.format("room")), left([], call.format('"$f"'))) == (sorted([*room, turned]), left([])),
           (left([], call.format("room")), left([], call.format('"$f"'))))
    expect("a package with no build of every feature may be a lane's whole",
           left([], call.format("room,put"), {FEATURES: 'excluded="gate"\n'}) == [("gate", "a", "room"), without],
           left([], call.format("room,put"), {FEATURES: 'excluded="gate"\n'}))
    # A test of a build without a feature: `push` is in the default set, so no default build has it.
    off = {"crates/gate/src/apart.rs": ('#[cfg(all(test, not(feature = "push")))]\nmod off {\n    #[test]\n    fn a() {}\n}\n'
                                        '#[cfg(all(feature = "push", not(feature = "push")))]\n#[test]\nfn never() {}\n')}
    quiet = ("gate", "apart::off::a", "!push")
    # Red if a build that has the feature is taken to hold the test, if one without is not, or if a test no
    # build has is asked for a leg.
    expect("a test of a build without a feature is owed a leg that leaves it off",
           ([at for at in left(["gate|hook|room|"], "", off) if at not in room], left(["gate|hook|-default,room|"], "", off))
           == ([quiet], []), (left(["gate|hook|room|"], "", off), left(["gate|hook|-default,room|"], "", off)))
    # Every test of a member, whatever build has it. Red if a test of the default build is owed nothing where no
    # call runs that build, if a call of every member runs one it leaves out, by name or by what the shell
    # computes from `APART`, or if one of another workspace is taken for this one's.
    default = [("gate", "files::put::a", "push"), ("gate", "tests::reader_room::a", "push"), ("gate", "tests::split::b", "push")]
    puts_apart = {APART: 'const HELD: &str = "gate feature \\"push\\"";\n'}

    def bare(calls: str, more: dict[str, str] | None = None) -> Verdict:
        return findings(MemoryTree({**built, LEGS_TABLE: row_table.legs_text(["base|hook||", "gate|hook|room|--test-target=asks",
                                                                               "gate|hook|room|tests::split::a"]),
                                    RUNCI: calls, **(more or {})}))

    of_every = {
        "none": bare("").unclaimed, "every": bare(every).unclaimed,
        "without": bare(every.replace("\n", " --exclude gate\n")).unclaimed,
        "listed": bare('f() {\n    local -a out=(--exclude gate)\n' + every.replace("\n", ' "${out[@]}"\n') + "}\n").unclaimed,
        "computed": bare(every.replace("\n", ' "${out[@]}"\n'), puts_apart).unclaimed,
        "computed, none apart": bare(every.replace("\n", ' "${out[@]}"\n'), {APART: 'const HELD: &str = "gate feature \\"room\\"";\n'}
                                     ).unclaimed,
        "elsewhere": bare(every.replace("\n", " --manifest-path ../far/Cargo.toml\n")).unclaimed}
    expect("a test of the default build is owed a leg where no call builds its member so",
           list(of_every.values()) == [default, [], default, default, default, [], default], of_every)
    expect("a call that leaves out what the shell computes is refused where nothing states what puts a member apart",
           [any("which members the call tests is not read" in f for f in bare(every.replace("\n", ' "${out[@]}"\n'), more).findings)
            for more in ({}, puts_apart)] == [True, False])
    # What the shared build of several packages turns on. Red if each is read as built alone: `base` gives the
    # other no feature by itself.
    joint = {"crates/base/Cargo.toml": '[package]\nname = "base"\nversion = "0.1.0"\n\n[features]\nwide = []\n',
             "crates/base/src/lib.rs": '#[cfg(feature = "wide")]\n#[test]\nfn w() {}\n#[cfg(not(feature = "wide"))]\n#[test]\nfn n() {}\n',
             "crates/gate/Cargo.toml": manifest.replace('path = "../base" }', 'path = "../base", features = ["wide"] }')}
    narrow, both = '    _runci_guarded_test "n" cargo test -p base\n', '    _runci_guarded_test "n" cargo test -p base -p gate\n'
    of_base = [[at for at in findings(MemoryTree({**built, **joint, LEGS_TABLE: row_table.legs_text(["gate|hook|room|"]),
                                                 RUNCI: calls, FEATURES: 'excluded="base"\n'})).unclaimed if at[0] == "base"]
               for calls in (narrow, both, every, narrow + every)]
    expect("packages built together have the features each asks of the others",
           of_base == [[("base", "w", "wide")], [("base", "n", "!wide")], [("base", "n", "!wide")], []], of_base)

    # The tests `#[ignore]` marks.
    marked = ('#[cfg(test)]\nmod tests;\n#[test]\n#[ignore = "needs a route (Layer Q runs it)"]\nfn route() {}\n'
              '#[test]\n#[ignore]\nfn silent() {}\n#[test]\n#[cfg_attr(unix, ignore = "a slow one")]\nfn unix_only() {}\n'
              '#[test]\n#[cfg_attr(windows, ignore)]\nfn not_there() {}\n'
              '#[test]\n#[ignore = "a measurement printed for reading"]\nfn figures() {}\n'
              '#[test]\n#[ignore = "run by the Platform interop job"]\nfn far() {}\n#[test]\nfn parent() {}\n'
              '#[test]\n#[ignore = "the child run of parent"]\nfn child() {}\n'
              '#[test]\n#[ignore = "the child run of nobody"]\nfn orphan() {}\n'
              '#[test]\n#[ignore = "run by bx far-off"]\nfn elsewhere() {}\n'
              '#[test]\n#[ignore = "run by bx far-off"]\nfn elsewhere_not() {}\n')

    def ignored(calls: str, rows: tuple[str, ...] = ()) -> list[str]:
        return [test for _, test, _ in findings(MemoryTree({
            **built, "crates/gate/src/lib.rs": marked, LEGS_TABLE: row_table.legs_text(["base|hook||", *rows]),
            BX_TOML: '[commands.far-off]\nrun = "cargo test -p gate elsewhere -- --ignored"\n',
            RUNCI: "layer_q() {\n" + every + calls + "}\n"})).unclaimed if "::" not in test and test != "a"]

    asks_for = '    _runci_guarded_test "Q one" cargo test -p gate {} -- {}\n'
    of_ignored = [ignored(""), ignored("", ("gate|hook|room|",)), ignored(asks_for.format("--lib", "--ignored")),
                  ignored(asks_for.format("--lib", "--include-ignored silent")), ignored(asks_for.format("--lib", "silent")),
                  ignored(asks_for.format('--features "$f" --lib', "--ignored")),
                  ignored('    _runci_guarded_test "Q program" "${runner[@]}" "$bin" r --ignored\n')]
    owes_leg = ["elsewhere_not", "orphan", "route", "silent", "unix_only"]
    # Red if a leg that does not ask for the ignored tests is taken to run one, if one ignored on another host is
    # asked for, if one that says who runs it (a person, another system's job, its parent, a command) is, if a
    # child of no test or one its command does not name is not, or if a call whose features or program are not read is taken for more than the test that names its layer.
    expect("an ignored test is owed a call that asks for it, unless it says what else runs it",
           of_ignored == [owes_leg, owes_leg, [], ["elsewhere_not", "orphan", "route", "unix_only"], owes_leg,
                          *[["elsewhere_not", "orphan", "silent", "unix_only"]] * 2], of_ignored)
    expect("an ignored test's row says so", ("gate", "silent", "no feature, --ignored") in findings(MemoryTree({
        **built, "crates/gate/src/lib.rs": marked, LEGS_TABLE: row_table.legs_text(["base|hook||"]), RUNCI: every})).unclaimed)
    # Red if a call of the ignored tests alone is taken to run the others.
    expect("a call that asks for the ignored tests alone runs no other",
           len(bare('    _runci_guarded_test "i" cargo test -p gate -- --ignored\n').unclaimed) == len(default))
    # A lane's calls, read as the lane makes them.
    lane = ('layer_x() {\n    local -a names feats\n    local base="put"\n    local wide="$base,room"\n'
            '    _runci_forms_into names feats planes || return 1\n    wz_test_args gate held\n    for i in "${!feats[@]}"; do\n'
            '        _runci_guarded_test "of ${names[i]}" cargo test -p gate --no-default-features --features "${feats[i]}" --lib\n'
            '    done\n    _runci_guarded_test "file" cargo test -p gate --features "$wide" "${WZ_TEST_ARGS[@]}" -- --skip b\n'
            '    out="$(_runci_guarded_test "held" cargo test -p gate --lib a 2>&1)" || { echo "$out"; return 1; }\n'
            '    wz_test_args gate put\n'
            '    _runci_guarded_test "exact" cargo test -p gate "${WZ_TEST_ARGS[@]}" -- --exact "${WZ_TEST_PREFIX}a"\n'
            '    _runci_guarded_test "one of" cargo test -p gate --lib -- "$name"\n}\n'
            'layer_y() {\n    _runci_guarded_test "apart" cargo test -p gate --features "$wide" "${WZ_TEST_ARGS[@]}"\n}\n')
    forms_table = '# t\n\n"forms planes" = "p"\n"forms planes m" = "put"\n"forms planes n" = ""\n'
    shaped = MemoryTree({**built, RUNCI: lane, FORM_TABLES[0]: forms_table})
    legs_read, computed = guarded_legs(shaped, package_dirs(shaped))
    line = {name: next(n for n, text in enumerate(lane.split("\n"), 1) if f'"{name}"' in text)
            for name in ("file", "held", "exact", "one of", "apart")}
    held_file = frozenset({"root:tests/held.rs"})
    # Red if a form of a loop is read as none, if a variable of one value is taken for a computed word or is
    # read in another function, if a test file's target or a call inside a substitution is lost, if the path of a
    # file's module is asked for exactly, or if a computed filter is read as none.
    expect("a lane's call is read with its forms, its variables and its test file", legs_read == [
        Leg(f"{RUNCI}:8 (of m)", "gate", frozenset({"lib"}), (), False, frozenset(), (frozenset({"put"}), False)),
        Leg(f"{RUNCI}:8 (of n)", "gate", frozenset({"lib"}), (), False, frozenset(), (frozenset(), False)),
        Leg(f"{RUNCI}:{line['file']} (file)", "gate", held_file, (), False, frozenset(), (frozenset({"put", "room"}), True), ("b",)),
        Leg(f"{RUNCI}:{line['held']} (held)", "gate", frozenset({"lib"}), ("a",), False, frozenset(), (frozenset(), True)),
        Leg(f"{RUNCI}:{line['exact']} (exact)", "gate", frozenset({"tests"}), ("files::put::a",), True, frozenset(),
            (frozenset(), True)),
        Leg(f"{RUNCI}:{line['one of']} (one of)", "gate", frozenset({"lib"}), (), False, frozenset(), (frozenset(), True),
            (), True),
        Leg(f"{RUNCI}:{line['apart']} (apart)", "gate", None, (), False, frozenset(), None)] and computed == 1, legs_read)
    expect("a call whose filter is computed, or that skips a test, is not taken to run it",
           [_selects(leg, "b") for leg in legs_read[2:]] == [False, False, False, False, True], legs_read)
    # A sweep run in two parts. Red if its list is taken for a filter nothing reads, if another array the shell
    # makes is read as none, or if what a part skips beside the list is taken to run.
    parts = ('layer_x() {\n    _x_sweep() {\n        local part="$1"\n        local -a of_part=()\n        while read -r word; do\n'
             '            [[ "$part" == first ]] || of_part+=(--skip)\n            of_part+=("$word")\n        done <<<"$words"\n'
             '        out="$(_runci_guarded_test "sweep" cargo test -p gate -- --ignored "${of_part[@]}" --skip route)" || return 1\n'
             '    }\n' + every + '}\n')
    swept = {of: [test for _, test, _ in findings(MemoryTree({
        **built, "crates/gate/src/lib.rs": marked, LEGS_TABLE: row_table.legs_text(["base|hook||"]), RUNCI: text})).unclaimed
        if test in owes_leg] for of, text in {
            "parted": parts, "added to": parts.replace("        done <", '        done; of_part+=(silent) <'),
            "bare": parts.replace('[[ "$part" == first ]] || of_part+=(--skip)', ":")}.items()}
    expect("a sweep run in two parts by one list runs what it runs whole",
           swept == {"parted": ["route"], "added to": owes_leg, "bare": owes_leg}, swept)
    # Red if a form its lane passes over is a finding, or if a call no form of which lists a test is none.
    passed = lane.replace(' --lib\n    done', ' --lib -- reader_room::\n    done')
    none = forms_table.replace('"put"', '"room"')
    found = [findings(MemoryTree({**built, LEGS_TABLE: row_table.legs_text(["base|hook||"]), RUNCI: passed, FORM_TABLES[0]: said})
                      ).findings for said in (forms_table, none)]
    expect("a call in a loop selects nothing where it does in no form",
           [[f for f in said if RUNCI in f] for said in found] == [
               [], [f"{RUNCI}:8 (of m): " + behind.format("lib", "reader_room::", "push")]], found)
    # Red if a row of the census's excuses is not read, or is read for another package.
    skips = 'SKIPS=(\n    # why\n    "gate|tests::split::a|\\\nrun elsewhere"\n    "base|a|run elsewhere"\n)\n'
    expect("a row of the census's SKIPS excuses its own package's test",
           left([], "", {CENSUS: skips}) == sorted([room[0], turned, without]), left([], "", {CENSUS: skips}))
    held = MemoryTree({**built, **apart, LEGS_TABLE: row_table.legs_text(["base|hook||"]), RUNCI: every})

    def beside(files: dict[str, str]) -> MemoryTree:
        return MemoryTree({**{p: held.text(p) or "" for p in held.entries}, **files})

    # Red if a change is read of a package it cannot give or take a leg, or not of one it can: the package of
    # the source, of the leg, of the lane's call and not of one that moved in the script, of the excuse, of the
    # census's list, and every one of a manifest.
    moves = [moved_packages(held, tip) for tip in (
        held, beside({"crates/gate/src/tests.rs": "#[test]\nfn a() {}\n"}), beside({"docs/read.md": ""}),
        beside({LEGS_TABLE: row_table.legs_text(["base|hook||", "gate|hook|room|"])}),
        beside({RUNCI: call.format("room") + every}), beside({CENSUS: skips}), beside({FEATURES: 'excluded="base"\n'}),
        beside({"crates/base/Cargo.toml": '[package]\nname = "base"\nversion = "0.2.0"\n'}))]
    gate, base_only = frozenset({"gate"}), frozenset({"base"})
    expect("a change is read of the packages it can give or take a leg",
           moves == [frozenset(), gate, frozenset(), gate, gate, gate | base_only, base_only, None], moves)
    expect("a call that only moved in the script moves no package",
           moved_packages(beside({RUNCI: call.format("room")}), beside({RUNCI: "\n" + call.format("room")})) == frozenset())
    expect("a call of every member that comes or goes moves every package", moved_packages(held, beside({RUNCI: ""})) is None)
    expect("a package the change does not move is not judged", findings(held, base_only).unclaimed == [])

    # What an item adds, from its two trees. Red if what the commit it left main at says already is found of it, if
    # a test without a leg or a leg that selects none is let past, if a test whose leg it took is, or if what it
    # moved is taken to stand in main as it stands in the item.
    def item(files: dict[str, str], stood: dict[str, str] | None = None) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = added(beside(stood or {}), beside({**(stood or {}), **files}))
        return code, out.getvalue()

    bare = '#[cfg(feature = "room")]\n#[test]\nfn b() {}\n'
    gone = every + call.format("room").rstrip("\n") + " -- not_there\n"
    asked_of = {"a test with no leg": item({"crates/gate/src/tests/reader_room.rs": bare}),
                "a source and no test": item({"crates/base/src/lib.rs": "#[test]\nfn a() {}\n"}),
                "a test main owes a leg, in a source the item moves": item(
                    {"crates/gate/src/tests/reader_room.rs": "\n" + bare}, {"crates/gate/src/tests/reader_room.rs": bare}),
                "a feature its test did not ask for before": item(
                    {"crates/gate/src/tests/reader_room.rs": bare},
                    {"crates/gate/src/tests/reader_room.rs": bare.partition("\n")[2]}),
                "a leg that selects none": item({RUNCI: gone}),
                "a leg main has that selects none, moved": item({RUNCI: "\n" + gone}, {RUNCI: gone}),
                "a leg taken": item({LEGS_TABLE: row_table.legs_text(["base|hook||"])},
                                    {LEGS_TABLE: row_table.legs_text(["base|hook||", "gate|hook|room,put|"])})}
    expect("an item is refused for what it adds and for nothing main says already",
           [code for code, _ in asked_of.values()] == [1, 0, 0, 1, 1, 0, 1], asked_of)
    ships_tree = {**shipping, RUNCI: "", CENSUS: "", "crates/wz-capi-coop/src/lib.rs": '#[cfg(feature = "room")]\n#[test]\nfn a() {}\n'}
    turned_on = {"crates/wz-capi-pico/Cargo.toml": interface.replace('"push"]', '"push", "extra"]')}

    def ship_item(stood: str) -> int:
        base = {**ships_tree, LEGS_TABLE: row_table.legs_text([stood, "wz-capi-coop|hook|room||"])}
        with contextlib.redirect_stdout(io.StringIO()):
            return added(MemoryTree(base), MemoryTree({**base, **turned_on}))

    # Red if a change of what ships is let past with no leg of its form.
    expect("an item that turns a feature on in what ships owes the engine a leg", ship_item(form) == 1)

    def fuzz_item(rows: str, stood: str = taken.replace("peer,push", "peer")) -> tuple[int, str]:
        legs = row_table.legs_text([form, "wz-capi-coop|hook|room||"])
        base, tip = (MemoryTree({**ships_tree, LEGS_TABLE: legs, **fuzz_files(of, table)})
                     for of, table in ((misses, stood), (rows, taken)))
        with contextlib.redirect_stdout(io.StringIO()) as said:
            return added(base, tip), said.getvalue()

    owed_rows = [fuzz_item(misses), fuzz_item(forwards), fuzz_item(misses, taken)]
    # Red if a feature turned on in the profile is let past with no row of the fuzz package, or if one main lacks is
    # found of the item after it.
    expect("an item that turns a feature on in the profile the fuzz targets take owes them its row",
           [code for code, _ in owed_rows] == [1, 0, 0], owed_rows)
    expect("what main says already is not named beside what the item adds",
           asked_of["a test with no leg"][1].count("FAIL") == 1, asked_of["a test with no leg"][1])
    # The list the night keeps. Red if a test without a leg is left out of it, if one with a leg is in it, or if a
    # workspace that is not read gives an empty one.
    def list_of(tree) -> tuple[int, list[str], str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = tell_owed(tree)
        return code, out.getvalue().splitlines(), err.getvalue()

    owing = list_of(held)
    expect("the night's list has a line for each test no leg runs and none for another",
           (owing[0], owing[1], owing[2]) == (0, [f"{package} {test} asks {asks}" for package, test, asks in
                                                  findings(held).unclaimed], "")
           and "gate tests::split::a asks room" in owing[1], owing)
    lost = beside({"crates/Cargo.lock": built["crates/Cargo.lock"] + '\n[[package]]\nname = "far"\nversion = "0.1.0"\n',
                   "crates/base/Cargo.toml": built["crates/base/Cargo.toml"]
                   + '\n[dependencies]\nfar = { path = "../../vendor/far" }\n'})
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = check(lost)
    refused = list_of(lost)
    expect("a workspace that is not read has no list and passes no check, with why", (code, refused[:2]) == (1, (1, [])) and all(
        "far has no manifest the workspace reaches" in said for said in (refused[2], out.getvalue())), (refused, out.getvalue()))

    # Red if what is read depends on the order its parts are read in, as they are by more than one process.
    def backwards(work: Callable[[int], object], n: int) -> list:
        made = {i: work(i) for i in reversed(range(n))}
        return [made[i] for i in range(n)]

    expect("a tree reads the same in whatever order its parts are read",
           findings(held, run=backwards) == findings(held), findings(held, run=backwards))
    print(f"leg-filter selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--range", metavar="BASE..TIP", help="judge what the commits of BASE..TIP add")
    mode.add_argument("--owed", action="store_true", help="print each test of the checkout owed a leg")
    mode.add_argument("--selftest", action="store_true")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.range:
        base, sep, tip = args.range.partition("..")
        if not (base and sep and tip):
            parser.error("--range takes BASE..TIP")
        return added(GitTree(args.root, base), GitTree(args.root, tip), side_by_side)
    if args.owed:
        return tell_owed(WorkTree(args.root), side_by_side)
    return check(WorkTree(args.root), side_by_side)


if __name__ == "__main__":
    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
