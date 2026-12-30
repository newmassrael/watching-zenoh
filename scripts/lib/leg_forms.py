# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the feature forms a change has to be compiled in,
read from the table of legs: the mode `forms` of `nondefault_legs.py`.

    nondefault_legs.py forms --range <base>..<tip>    what the commits since the merge base changed
    nondefault_legs.py forms <file>...                every line of the files, as HEAD holds them, and
                                                      no use elsewhere: what changed is not known
    leg_forms.py --selftest                           the reading, over a fixture repository

Each line that is no comment is one command; run them all. The order is by how many conditions a
form is the first to answer, so a run cut short has read the most it could.

## Why

No lane runs before a landing (docs/design/two-tier-verification.md, section 11), so what a change
is compiled in is what its author runs. A form picked by hand misses the one that counts: a method
that no form its author built used was removed, and its one use stood under a cfg the crate's build
script sets for two features together, which none of those forms turned on.

## What a change asks

Conditions: the cfg predicates one place in a crate stands under, those of the attributes around it
and of the `mod` items its file is reached by. A change asks for the condition of:

* every line of code it adds or changes, and the code on either side of one it removes;
* every place that stands under other predicates than before, in the forms that tell the two apart. A
  predicate put on a line takes the line out of the forms that do not hold it, and the form that no
  longer compiles is one of those: such a place asks for what it stood under and not what it stands
  under now, and one a predicate was taken off for the reverse. A removed line stands under nothing
  that holds, so it asks for all it stood under. The lines are paired by their text without
  attributes, so an indented line, or one with its attribute on it, is the same place;
* every use, in its package, of an item or an import taken out of some forms so, in those forms; where the import is a
  trait's, every call of one of its functions, since a call through a trait names it nowhere (`of_traits`);
* every place that writes out a struct the change gives a field, in its own package or a dependent's: it no longer compiles as it
  stands, so it is taken for a line the change touches (`grown`, `written_out`);
* every use of an item whose interface it changes or removes: the signature of a function, a
  constant, a static, a type alias or a module, and the whole of a struct, an enum, a union, a trait
  or a macro, the attributes on it among them. A use is read by name, where the item can be named:
  its module and those below, its package (`pub(..)`), or every package that depends on it (`pub`),
  one of another workspace that builds it by its path among them;
  a function's, where the name is called or is the end of a path. So a public name many items
  share asks for more than the change needs.

A line that compiles wherever it stands may break where it does not, so a change also asks for the
forms that hold one side of a thing and leave the other off, where the change could have made it so:

* a name made or read on a line it touches (an item, a field or an import of the package), in the
  forms that make it and read it nowhere, which the compiler warns of, and in those that read it and
  do not make it (`one_sided`). What stood so before the change asks for nothing;
* a call of a function where it touches either, in the forms that hold an argument and leave its
  parameter off, and the reverse (`uneven`);
* a function it touches, in the forms that hold each cfg attribute inside it and in those that leave
  it off: a match with one arm left, a binding nothing reads (`Words.inside`);
* a feature a cfg on a line it changes names, or whose line of a manifest it changes, on and off; and, where such a
  one turns on a feature of another package, by an item the change wrote into its line or that a cfg the change wrote
  there names too, the forms that hold the other package's and leave its own off (`switches`): some other feature
  turned that one on, so what the dependency then has is missing from the code that names it under a cfg of its own.

The legs whose filter names the changed module are not the answer: they say where its tests run,
and the use that breaks stands in another module, under a cfg the module itself does not name.

## What answers it

The plain build of each package that holds a condition, each configuration Layer C1bf clippies it in
(`planned_forms`: the largest sets of features it can hold at once), and each leg of that package; and, for a
condition none of those answers, the same of every package that depends on it, which builds it with
features no leg of its own names together. A form's
features are `lane_graph.feature_sets`'s, in each package it builds, which may hold more than cargo
turns on and never less. A cfg that is no feature is the target's (`rustc --print cfg`) or the build
script's, and the script itself says it: `rustc` compiles it and it is run with the features, the
environment words and the dependencies' statements (`DEP_*`) of the form, as cargo runs it. A form
answers a condition of another package than its own only outside that package's tests and the targets
beside its library, which no dependent compiles.

The plain build of each changed package and its configurations of Layer C1bf are always taken, since what
two features do to each other's types is no cfg's to say. Nor is what a change does to a dependent that names
none of it: a type that gains a destructor ends each const fn that returns one, where a feature of each package is
on. So the configurations of the dependents that hold most of the pairs of such features are always taken too
(`widest`), and the one with the most features of the changed packages is asked for ahead of them, as is that of a
changed package that depends on another. Before any of these come
the fewest forms that hold every line the change touches; after them the forms of the features the change switches, those of the places taken out of some forms or put into others and of the sides left off, then those of the rest: each time the form that answers the most
conditions still open, the fewest tokens among equals, until none answers one.

## What is said and not decided

* NO FORM: a condition no form answers, with its place: a target's, or a combination no leg builds.
* UNKNOWN: one whose cfgs no form could read, for the build script behind it is UNREAD: it refused the
  form, or it needs more than rustc. One with build dependencies is compiled without them, with the cfg
  `SCRIPT_ALONE` on, under whose absence it holds what needs them (a file they write for the build):
  never a cfg, or a word to a dependent, which would then be missed. The selftest holds every script of
  this tree that states a cfg to that, and to an answer in each configuration Layer C1bf builds it in. One that states
  neither is not compiled: it says nothing of a form.
  Every form that may answer an UNKNOWN is asked for, ahead of all but those of the lines (WIDE): what is
  not known is the last thing to leave past a cut.
* UNPLACED: a changed source no target's modules load.
* BOARD: a package that is only a board's image: a `staticlib` alone, whose target in
  `deploy/crate_layers.toml` is not the host's. Its build takes the target and the values its board
  hands it, so no clippy of the host compiles it, whatever the change; its own lane builds it.
* APART: a package cargo builds on no host as it stands (`unbuilt`): one of a workspace it reads only with wz laid out under
  it, or a library without `std` that is a linked file alone and whose workspace unwinds. A form of one is red whatever the
  change, and says nothing of it; the program that lays it out, or gives it its profile, builds it.

A combination no build can have is asked of none: predicates that exclude each other, or that a
feature of the package implies away.

A name is read by its spelling: two items of one name are one, a use in a macro's expansion is none,
and a `pub` item left without a use is not asked for, since another package may use it. Whether a form
compiles is the compiler's to say.

## Ranked, and cut where the queue's tip is judged

The forms are printed in one order across every workspace the change reaches: the pico library as it ships on each
platform (`SHIPPED`), wherever the change reaches it, for what breaks at another width is on no line; those that hold the lines it touches,
as few as hold them all, so that each such line is compiled before the cut; those that may hold what is UNKNOWN; and
then (`ranked`) the widest of the changed packages' dependents; the forms of the features it
switches; those of the places whose predicates the change moved and of the sides left off, both by how many conditions
each was the first to answer, most first; what is always taken of each changed package; then the others, by the
same count. The features, the moved places and the sides come before the plain builds because their author built the form he wrote them
for, and because the plain builds of a landing of many packages reach a cut alone. `--first N` prints
the forms up to the cut, with the name of each form past it, and `--after N` those past it; `--units`
prints them as the units of bx.toml's `[checks.land-forms]`, one JSON line a form, each run by
`shape_runner.py` (the runner of `[checks.preflight]`).

No form is compiled on a landing's way but the plain builds of what it changed (`land_compiles.py`). Every form a landing asked for is compiled after it, with every other
form of main (`postsubmit_forms.py`), which names the landings since one that does not compile last did. While an item waits, the first `LAND_FIRST` forms of the queue's tip are compiled
beside the queue (`queue_forms.py`, `judged_span`), and a red there is told and holds nothing. Both are compile
checks, not a run of a lane.

A form is linted, every warning refused, where a lane lints a package of its workspace, which the
scripts' own clippy calls say (`linted`), and only compiled elsewhere (`cargo check`): a lint no lane
asks for is no reason to return a landing or to call main red.

Each unit says what it reads (`inputs`), so a form compiled at one commit is not compiled again at
another whose files for it are the same: a candidate judged again after the queue split its prefix
compiles the forms the split changed. A file the inputs leave out cannot pass a stale verdict: bx
runs the unit in a copy that holds the inputs alone, and a read past them makes the run unmeasured
and runs the unit once more over the whole tree, keyed by nothing (bx RFC 0020, 5.2).
"""

from __future__ import annotations

import base64
import binascii
import bisect
import collections
import contextlib
import difflib
import functools
import hashlib
import io
import itertools
import json
import lzma
import operator
import os
import posixpath
import re
import subprocess
import sys
import tempfile
import zlib
from dataclasses import dataclass, field, replace
from pathlib import Path, PurePosixPath
from typing import Callable, Iterable, Iterator, Mapping, NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lane_graph  # noqa: E402 -- after the path insert
import platform_surface_matrix as surface  # noqa: E402 -- the reader of cfg attributes and modules
import row_table  # noqa: E402 -- the table of legs
from first_error import first_error  # noqa: E402
import shape_runner  # noqa: E402 -- the runner of a form's unit, and how it says a first error
import git_tree  # noqa: E402 -- the trees of commits
from git_tree import Entry, Fixture, GitError, GitTree, MemoryTree, git  # noqa: E402

DEFINES = re.compile(r"\b(fn|struct|enum|union|trait|type|const|static|mod|macro_rules!)\s+"
                     r"(?:mut\s+)?(?:r#)?([A-Za-z_]\w*)")
#: What follows const in a const fn, and no item's name.
NO_NAME = frozenset({"_", "fn", "unsafe", "extern", "async"})
#: The items whose body is their interface: a change inside one changes what its uses compile to.
WHOLE = frozenset({"struct", "enum", "union", "trait", "macro_rules!"})
BLOCK = re.compile(r"\b((?:impl\b|trait\s)[^{};]*)\{")
IMPL_FOR = re.compile(r"\bfor\s+(?!<)")
HUNK = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")
#: What the caller says a slot of its forms holds in memory, in GiB, where the slots are no disk's
#: (`shape_runner.PLACE_ENV` names a tmpfs): bytes written there are the run's own, so each form asks
#: for its slot's beside the compiler's. For a measurement alone: a unit that names its memory is one bx
#: reads none of its measurements of, so no other caller sets it.
SLOT_GB_ENV = "WZ_FORM_SLOT_GB"
#: The compiler's part of that request: nine in ten of the forms of six hours' landings held less
#: (486 units, 2026-12-24: the median 1,148 MB, nine in ten below 1,562).
FORM_MEM_GB = 1.6
#: How many forms of the queue's tip are compiled while its items wait; the rest compile
#: right after the landing. Measured 2026-12-19: changes asked for 1, 5, 92 and 233 forms.
LAND_FIRST = 30
#: The library a C program is given, the program that checks it as it ships, and the platforms it ships on, by their rows
#: of deploy/wz-config.toml. No line of a change says that one of them breaks: a layout a 32-bit target alone lays out was
#: refused by its own assertion in every build of that width, and by none of the forms of this host (2026-12-25). So
#: they are asked for ahead of all, whatever line the change moves, wherever it reaches the library.
SHIPPED_LIBRARY = "wz-capi-pico-lib"
SHIPPED_PROGRAM = "scripts/lib/pico_windows_package.py"
SHIPPED = ("linux-x86-glibc", "windows-x86-msvc", "linux-x86_64-glibc", "windows-x86_64-msvc")
#: The package behind the library a C program compiled against zenoh-pico's own build of its header is linked to, the
#: build of it that is so (`scripts/lib/wz-builds.sh`), and the row of `row_table.LANE_FORMS_DERIVED` that says its
#: features. No row of the legs' table names that set, so no form did: two imports that every build but one with the
#: publishers' settings leaves unused stood on main for four hours (2026-12-25), until a lane that links it was run.
REFERENCE_PACKAGE = "wz-capi-pico"
REFERENCE_BUILD = "pico_build_coop_reference"
REFERENCE_ROW = ("pico-header-arms", "reference")
#: What part of what the dependents of a changed package build together its widest forms are taken to hold, and no more:
#: a pair of a feature of a dependent and one of the package is held by the forms that turn both on. Of the 71 dependents
#: of the session core at 74feb83c2f1 six of the 98 forms hold 93 in 100, the one with most of its features 27, and the
#: next hold a hundredth each.
WIDE_SHARE = 0.9
#: The packages that read a value `west build` hands an image, and which: what builds one of them in a configuration of
#: Layer C1bf is given the lane's stand-in (`ZEPHYR_BUILD_VALUES` of no_allocator_link_gate.py). The selftest holds the list.
VALUE_READERS = {"freertos-sys": ("WZ_FREERTOS_CONFIG",), "wz-runtime-zephyr": ("WZ_TICKS_PER_SEC",)}
#: The table that states the target of each image (`[[form]]`, `target`).
LAYERS = "deploy/crate_layers.toml"
#: The attribute of a crate that is without `std` in every build of it.
NO_STD = re.compile(r"(?m)^\s*#!\[\s*no_std\s*\]")
#: The set of checks a form is a unit of (bx.toml).
LAND_SET = "land-forms"
#: The prefix of a form's unit id: in the set's plan and as a row of deploy/red-lanes.json.
FORM_UNIT = "form"
#: That of a `plain` form's.
COMPILE_UNIT = "compile"
#: The most bytes the units take as arguments before they are packed, and in one argument. Linux refuses a command whose
#: arguments and environment pass 2 MB (ARG_MAX), half of which is left to the environment and the programs bx hands them
#: on to, and one argument of 128 KB (MAX_ARG_STRLEN). On 2026-12-25 a landing asked for 210 forms, 3.0 MB of units, and
#: none was compiled; packed they are 41 KB, and every form of the tree, 16.4 MB, is 118 KB.
WORDS_MAX, WORD_MAX = 1 << 20, 100_000
#: What the first word of packed units starts with, as no JSON object does.
PACKED = "xz:"
#: The preset that packs them: it holds some 10 MB, where the default holds 94 to pack a third smaller.
PRESET = 1
#: A word of a source, and what follows the name of a function where it is called or named with its types.
#: The characters a path pattern of bx reads as its own, or refuses.
NOT_SPELLED = frozenset("[]{}\\*?\n")
#: bx's pattern for the names of the tree's root directory, and what stands before a pattern of names whose
#: files a unit may also ask the status of and not open (bx RFC 0020, 4.2).
ROOT_LISTING = "./"
LOOK = "look:"

WORD = re.compile(r"\w+")
CALLED = re.compile(r"\s*(?:\(|::\s*<)")


class Unread(ValueError):
    """A build script this reader cannot run; the message says why."""


class Change(NamedTuple):
    """The lines of one source a change removed (of the base) and added (of the tip), and the
    lines of the tip beside a removal."""
    old: frozenset[int]
    new: frozenset[int]
    beside: frozenset[int] = frozenset()


@dataclass(frozen=True)
class Condition:
    """The predicates a place stands under, in the package of the directory; own when only a build
    of that package's tests or of a target beside its library compiles it."""
    package: str
    own: bool
    trees: frozenset[tuple]


@dataclass(frozen=True)
class Form:
    root: str
    key: str
    package: str
    tokens: tuple[str, ...]
    legs: tuple[str, ...] = ()
    #: whether a lane lints the form's workspace (`linted`)
    lint: bool = True
    #: of a configuration of Layer C1bf (`planned_forms`): its label there, and its targets and features as cargo's words
    label: str = ""
    words: tuple[str, ...] = ()
    #: the words of the program that makes the build, where cargo's words are its to say (`shipped_forms`)
    run: tuple[str, ...] = ()
    #: the package's library and programs alone, by its default features or, of a `label`, by `words` (`land_compiles.py`)
    plain: bool = False

    @property
    def default(self) -> bool:
        return "-default" not in self.tokens

    @property
    def env(self) -> tuple[str, ...]:
        return tuple(t[len("@env:"):] for t in self.tokens if t.startswith("@env:"))

    @property
    def features(self) -> tuple[str, ...]:
        return tuple(t for t in self.tokens if t != "-default" and not t.startswith("@"))

    def cargo(self) -> list[str]:
        """The words after `cargo` of the form's clippy, or of its check where no lane lints its workspace."""
        manifest = f"{self.root}/Cargo.toml" if self.root else "Cargo.toml"
        if self.plain:
            return [self.verb, "--manifest-path", manifest, "-p", self.package, *self.words]
        if self.words:
            return ([self.verb, "--manifest-path", manifest, "-p", self.package, *self.words]
                    + (["--", "-D", "warnings"] if self.lint else []))
        return ([self.verb, "--manifest-path", manifest, "-p", self.package]
                + ([] if self.default else ["--no-default-features"])
                + (["--features", ",".join(self.features)] if self.features else [])
                + ["--all-targets"] + (["--", "-D", "warnings"] if self.lint else []))

    @property
    def tests(self) -> bool:
        """Whether it builds the package's tests and the targets beside its library."""
        return not self.plain and (not self.words or "--all-targets" in self.words)

    def ask(self) -> lane_graph.Ask:
        """What its build asks of its package."""
        if self.plain:
            tests = "test" in self.words
            return lane_graph.Ask(frozenset(self.features), self.default, frozenset({"lib"} if tests else {"lib", "bins"}), tests)
        targets = (None, True) if self.tests else (frozenset({"lib"}), False)
        return lane_graph.Ask(frozenset(self.features), self.default, *targets)

    @property
    def verb(self) -> str:
        return "clippy" if self.lint else "check"

    def command(self) -> str:
        if self.run:
            return f"bx -- {' '.join(self.run)}"
        env = f"env {' '.join(self.env)} " if self.env else ""
        return f"bx -- {env}cargo {' '.join(self.cargo())}"

    def unit_id(self) -> str:
        """The form's name as a unit of `LAND_SET` and as a row of deploy/red-lanes.json: its
        package and the CRC of its command, so two forms of one package never share it. A `plain` one is of another set
        and named there by its package, and by its label where it has one."""
        if self.plain:
            return f"{COMPILE_UNIT}:{self.package}" + (f".{self.label}" if self.label else "")
        return f"{FORM_UNIT}:{self.package}.{zlib.crc32(self.command().encode()):08x}"


# -- what a change touches --------------------------------------------------------------------------


def changes(diff: str) -> dict[str, Change]:
    """{path: its changed lines} of the Rust sources of a "git diff -U0 --no-renames"."""
    out: dict[str, Change] = {}
    old: set[int] = set()
    new: set[int] = set()
    beside: set[int] = set()
    path = None

    def keep() -> None:
        if path is not None and path.endswith(".rs"):
            out[path] = Change(frozenset(old), frozenset(new), frozenset(beside))

    for line in diff.splitlines():
        if line.startswith("diff --git "):
            keep()
            path, old, new, beside = None, set(), set(), set()
        elif line.startswith("--- a/"):
            path = line[6:].split("\t")[0]
        elif line.startswith("+++ b/"):
            path = line[6:].split("\t")[0]
        else:
            m = HUNK.match(line)
            if m:
                a, b, c, d = (int(g) if g is not None else 1 for g in m.groups())
                old.update(range(a, a + b))
                new.update(range(c, c + d))
                if not d:
                    beside.update((c, c + 1))
    keep()
    return out


class Defined(NamedTuple):
    """An item of a source: what its uses read of it lies on the lines first to last."""
    name: str
    function: bool
    #: where a use of it can stand: "pub" in every dependent, "crate" in its package, "" in its
    #: module and the ones below
    reach: str
    first: int
    last: int
    #: where its name stands in the source
    at: int = -1


def definitions(src: surface.SourceFile, tests_too: bool = False) -> list[Defined]:
    """The items of a source a place elsewhere can name. Left out: an item of a test module, which
    its own file alone names (`tests_too` keeps it), and a method of an impl of a trait, whose name is
    the trait's."""
    masked = src.masked
    bodies = [(m.start(), m.end() - 1, surface._close_bracket(masked, m.end() - 1), m.group(1))
              for m in BLOCK.finditer(masked)]
    tests = [] if tests_too else [s.span for s in src.sites if s.tree == ("id", "test")]
    out: list[Defined] = []
    for m in DEFINES.finditer(masked):
        kind, name = m.groups()
        if name in NO_NAME or any(a <= m.start() < b for a, b in tests):
            continue
        within = [(start, head) for start, a, b, head in bodies if a < m.start() < b]
        head_at, head = max(within, default=(0, ""))
        if head.startswith("impl") and IMPL_FOR.search(head):
            continue
        line = masked.rfind("\n", 0, m.start()) + 1
        said = masked[line:m.start()]
        if head and not head.startswith("impl"):
            # A trait's item is as visible as the trait.
            said = masked[masked.rfind("\n", 0, head_at) + 1:head_at] + head
        if re.search(r"\bpub\s*\(", said):
            reach = "crate"
        else:
            reach = "pub" if kind == "macro_rules!" or re.search(r"\bpub\b", said) else ""
        start = surface._attr_run_start(masked, line)
        while start < len(masked) and masked[start].isspace():
            start += 1
        if kind in WHOLE:
            end = surface.item_span(masked, line)[1]
        else:
            depth, end = 0, len(masked)
            for i in range(m.end(), len(masked)):
                c = masked[i]
                if c in "([":
                    depth += 1
                elif c in ")]":
                    depth -= 1
                elif c in "{;" and depth <= 0:
                    end = i
                    break
        first = masked.count("\n", 0, start) + 1
        out.append(Defined(name, kind == "fn", reach, first, first + masked.count("\n", start, end), m.start(2)))
    return out


class Use(NamedTuple):
    """Where the uses of a changed item are looked for: in the sources under the path prefix."""
    name: str
    #: whether the item is a function, whose name alone is no use: `name(`, `name::<` or `::name` is
    function: bool
    prefix: str
    #: whether the packages that depend on the item's may name it
    dependents: bool


def uses_of(src: surface.SourceFile, path: str, package: str, lines: frozenset[int], more=lambda _src: []) -> set[Use]:
    """What has to be looked for of the items of a source whose interface holds one of the lines, those
    `more` finds in it among them."""
    out: set[Use] = set()
    for item in [*definitions(src), *more(src)]:
        if not any(item.first <= n <= item.last for n in lines):
            continue
        if item.reach:
            out.add(Use(item.name, item.function, f"{package}/" if package else "", item.reach == "pub"))
        else:
            stem = path[:-len(".rs")]
            below = posixpath.dirname(path) if posixpath.basename(path) in ("lib.rs", "main.rs", "mod.rs") else stem
            out.add(Use(item.name, item.function, path, False))
            out.add(Use(item.name, item.function, f"{below}/", False))
    return out


class Names:
    """The items looked for in one source, found in one pass over its words: a range of some tens of
    commits looks for some hundreds of names, and a pattern that tries each at every place reads for
    minutes."""

    def __init__(self, uses: Iterable[Use]) -> None:
        self.calls: set[str] = set()
        self.words: set[str] = set()
        for u in uses:
            (self.calls if u.function else self.words).add(u.name)

    def places(self, text: str) -> Iterator[int]:
        if (self.calls | self.words).isdisjoint(WORD.findall(text)):
            return
        for m in WORD.finditer(text):
            name = m.group()
            if name in self.calls:
                at = m.start()
                while at and text[at - 1].isspace():
                    at -= 1
                if text.startswith("::", at - 2, at):
                    yield at - 2
                    continue
                if CALLED.match(text, m.end()):
                    yield m.start()
                    continue
            if name in self.words:
                yield m.start()


#: An attribute, up to the bracket that opens it.
ATTRIBUTE = re.compile(r"#!?\s*\[")
#: An import, its visibility and what it names; and the names a list of them binds.
IMPORT = re.compile(r"^[ \t]*(pub(?:\s*\([^)]*\))?\s+)?use\s+([^;]+);", re.M)
BOUND = re.compile(r"(\w+)\s*(?=[,}]|$)")
#: The name of a trait.
TRAIT = re.compile(r"\btrait\s+(\w+)")
#: How many different atoms of a condition are tried in every combination; one of more is asked as it is.
ATOMS = 12


def imports(src: surface.SourceFile) -> list[Defined]:
    """The names the imports of a source bind, as items of it. A glob binds names it does not say."""
    out = []
    for m in IMPORT.finditer(src.masked):
        said = m.group(1) or ""
        reach = "" if not said else "crate" if "(" in said else "pub"
        first = src.masked.count("\n", 0, m.start(2)) + 1
        last = first + src.masked.count("\n", m.start(2), m.end())
        out += [Defined(name, False, reach, first, last) for name in BOUND.findall(m.group(2))
                if name not in ("_", "self", "super", "crate")]
    return out


def of_traits(sources: Sources, dirs: Iterable[str], uses: set[Use]) -> set[Use]:
    """The items of the traits the imports `uses` name, looked for where each import is seen: what is called through a trait names
    it nowhere, and stops compiling where the import is taken away. A trait is read in the first of `dirs` that has it."""
    out: set[Use] = set()
    names = {u.name for u in uses}
    for d in dirs:
        for name in sorted(names & set(sources.traits(d))):
            path = sources.traits(d)[name]
            masked = sources.source(path).masked
            for m in TRAIT.finditer(masked):
                block = BLOCK.match(masked, m.start()) if m.group(1) == name else None
                if block:
                    body = masked[block.end():surface._close_bracket(masked, block.end() - 1)]
                    held = {n for kind, n in DEFINES.findall(body) if kind == "fn" and n not in NO_NAME}
                    out |= {Use(n, True, u.prefix, u.dependents) for u in uses if u.name == name for n in held}
                    names.discard(name)
            for read in filter(None, (sources, sources.like)):
                read.drop(path)
    return out


def written_out(masked: str, name: str) -> Iterator[int]:
    """Where a struct is written out field by field in a source: with no `..` that gives the fields it does not say."""
    for m in re.finditer(rf"\b{re.escape(name)}(?=\s*\{{)", masked):
        head = masked[:m.start()].rstrip()
        body = masked[masked.index("{", m.end()):surface._close_bracket(masked, masked.index("{", m.end()))]
        if not re.search(r"(?:\b(?:struct|impl|for|trait|enum|union|mod|dyn)|->)$", head[-10:]) and not re.search(r"\.\.\s*(?:\w|\}|<)", body):
            yield m.start()


def grown(before: surface.SourceFile, after: surface.SourceFile, change: Change) -> set[str]:
    """The structs of a source that others may name and that the change gave a field: every place that writes one out has to say it."""
    was = {item.name: item for item in definitions(before) if item.reach}

    def fields(src: surface.SourceFile, item: Defined) -> dict[str, int]:
        """The fields of a struct with braces, each with its line."""
        at = src.masked.find("{", item.at)
        end = src.masked.find(";", item.at)
        if at < 0 or 0 <= end < at:
            return {}
        body = src.masked[at + 1:surface._close_bracket(src.masked, at)]
        first = src.masked.count("\n", 0, at + 1) + 1
        return {m.group(2): first + body.count("\n", 0, m.start(2)) for m in FIELD.finditer(body)}

    out: set[str] = set()
    for item in definitions(after):
        if item.name in was and item.reach and re.search(r"\bstruct\s+$", after.masked[:item.at][-40:]):
            held = fields(before, was[item.name])
            if held and any(name not in held and line in change.new for name, line in fields(after, item).items()):
                out.add(item.name)
    return out


def standing(src: surface.SourceFile) -> list[tuple[str, frozenset[tuple]]]:
    """Of each line of a source, its code without its attributes ("" where no word is left) and the
    predicates of the attributes around that code."""
    text = src.masked
    for m in ATTRIBUTE.finditer(src.masked):
        end = surface._close_bracket(src.masked, m.end() - 1)
        text = text[:m.start()] + re.sub(r"[^\n]", " ", text[m.start():end]) + text[end:]
    codes: list[str] = []
    places: list[int] = []
    pos = 0
    for line in text.split("\n"):
        codes.append(line.strip() if WORD.search(line) else "")
        places.append(pos + len(line) - len(line.lstrip()))
        pos += len(line) + 1
    under: list[set[tuple]] = [set() for _ in codes]
    for site in src.sites:
        for i in range(bisect.bisect_left(places, site.span[0]), bisect.bisect_left(places, site.span[1])):
            under[i].add(site.tree)
    return [(code, frozenset(trees)) for code, trees in zip(codes, under)]


def none_of(trees: frozenset[tuple]) -> tuple:
    """The predicate that holds where not all of the trees do."""
    if len(trees) > 1:
        return ("not", (("all", tuple(sorted(trees, key=repr))),))
    (tree,) = trees
    return tree[1][0] if tree[0] == "not" else ("not", (tree,))


@dataclass
class Moved:
    """The places of one source whose predicates a change moved."""
    #: the predicates that tell a form of before from one of after, with a line of the tip
    asks: dict[frozenset[tuple], int] = field(default_factory=dict)
    #: those a line that is gone stood under, with the line of the tip it would stand before
    gone: dict[frozenset[tuple], int] = field(default_factory=dict)
    #: for what a place was taken out of the forms of, the lines of the base so taken
    lost: dict[tuple, set[int]] = field(default_factory=dict)


def moved_places(before: surface.SourceFile, after: surface.SourceFile, change: Change) -> Moved:
    """The places of a source that stand under other predicates than before the change. What it did not
    touch pairs in order; what it did pairs, between two such lines, by its code."""
    old, new = standing(before), standing(after)
    out = Moved()

    def pair(i: int, j: int) -> None:
        was, now = old[i - 1][1], new[j - 1][1]
        if was == now or not new[j - 1][0]:
            return
        if now - was:
            out.asks.setdefault(was | {none_of(now - was)}, j)
            out.lost.setdefault(none_of(now - was), set()).add(i)
        if was - now:
            out.asks.setdefault(now | {none_of(was - now)}, j)

    i = j = 1
    while True:
        was, now = [], []
        while i <= len(old) and i in change.old:
            was.append(i)
            i += 1
        while j <= len(new) and j in change.new:
            now.append(j)
            j += 1
        was, now = [n for n in was if old[n - 1][0]], [n for n in now if new[n - 1][0]]
        kept: set[int] = set()
        if was and now:
            same = difflib.SequenceMatcher(None, [old[n - 1][0] for n in was], [new[n - 1][0] for n in now], False)
            for block in same.get_matching_blocks():
                for k in range(block.size):
                    kept.add(was[block.a + k])
                    pair(was[block.a + k], now[block.b + k])
        for n in was:
            if n not in kept:
                out.gone.setdefault(old[n - 1][1], min(j, len(new)))
        if i > len(old) or j > len(new):
            return out
        pair(i, j)
        i, j = i + 1, j + 1


def atoms(tree: tuple) -> Iterator[tuple]:
    if tree[0] in ("all", "any", "not"):
        for inner in tree[1]:
            yield from atoms(inner)
    else:
        yield tree


@functools.lru_cache(maxsize=1 << 16)
def possible(trees: frozenset[tuple], implied: frozenset[tuple[str, str]]) -> bool:
    """Whether some build has all of the predicates hold, where a feature on turns on those implied
    (each pair, the feature and one it implies)."""
    names = sorted({a for t in trees for a in atoms(t)}, key=repr)
    if len(names) > ATOMS:
        return True
    at = {a: i for i, a in enumerate(names)}
    rules = [(at["kv", "feature", a], at["kv", "feature", b]) for a, b in implied
             if ("kv", "feature", a) in at and ("kv", "feature", b) in at]
    for values in itertools.product((False, True), repeat=len(names)):
        if any(values[a] and not values[b] for a, b in rules):
            continue
        if all(truth(t, lambda n, v: values[at[("id", n) if v is None else ("kv", n, v)]]) for t in trees):
            return True
    return False


def implications(tree, d: str) -> frozenset[tuple[str, str]]:
    """Each feature of the package in d with every other one of the package it turns on."""
    try:
        features = lane_graph.read_toml(tree.text(f"{d}/Cargo.toml" if d else "Cargo.toml") or "").get("features") or {}
    except ValueError:
        return frozenset()
    out: set[tuple[str, str]] = set()
    for name in features:
        work, seen = [name], {name}
        while work:
            for item in features.get(work.pop()) or ():
                if item in features and item not in seen:
                    seen.add(item)
                    work.append(item)
        out |= {(name, other) for other in seen - {name}}
    return frozenset(out)


class Sources:
    """The Rust sources of one tree, each read and masked once for as long as its package is asked
    of (`forget`), and the modules of its packages."""

    def __init__(self, tree, like: "Sources | None" = None) -> None:
        self.tree = tree
        self._read: dict[str, surface.SourceFile] = {}
        self._words: dict[str, Words] = {}
        self._traits: dict[str, dict[str, str]] = {}
        #: the sources of a tree that shares files with this one, read there once for both
        self.like = like

    def has(self, path: str) -> bool:
        return posixpath.normpath(path) in self.tree.entries

    def source(self, path: str) -> surface.SourceFile:
        path = posixpath.normpath(path)
        if path not in self._read and self.shares(path):
            return self.like.source(path)
        if path not in self._read:
            self._read[path] = surface.source(self.tree.text(path) or "", PurePosixPath(path))  # type: ignore[arg-type]
        return self._read[path]

    def shares(self, path: str) -> bool:
        mine = self.tree.entries.get(path)
        return self.like is not None and mine is not None and self.like.tree.entries.get(path) == mine

    def words(self, path: str) -> Words:
        path = posixpath.normpath(path)
        if self.shares(path):
            return self.like.words(path)
        if path not in self._words:
            self._words[path] = Words(self.source(path))
        return self._words[path]

    def forget(self, d: str) -> None:
        """Let go of the sources of the package in d: a range that reaches every package of the tree
        otherwise ends holding the text of all of them."""
        self._read = {p: s for p, s in self._read.items() if d and not p.startswith(f"{d}/")}
        self._words = {p: s for p, s in self._words.items() if d and not p.startswith(f"{d}/")}

    def drop(self, path: str) -> None:
        """Let go of one source."""
        self._read.pop(path, None)
        self._words.pop(path, None)

    def traits(self, d: str) -> dict[str, str]:
        """The traits the package in d says, each with its source."""
        if d not in self._traits:
            self._traits[d] = {m.group(1): p for p in self.tree.under(d) if p.endswith(".rs")
                               for m in TRAIT.finditer(self.tree.text(p) or "")}
        return self._traits[d]

    def placed(self, d: str, besides: bool = True) -> list[tuple[str, bool, tuple[tuple, ...]]]:
        """(source, whether a target beside the library loads it, the predicates its modules are
        under) of every source a target of the package in d loads; without `besides` the targets beside
        the library are not read."""
        out: list[tuple[str, bool, tuple[tuple, ...]]] = []
        prefix = f"{d}/" if d else ""
        lib = f"{prefix}src/lib.rs"
        roots = {p for p in lane_graph.package_targets_of(self.tree, d)[1] if self.has(p)}
        roots |= {p for p in self.tree.under(d) if p in (lib, f"{prefix}src/main.rs")
                  or re.fullmatch(re.escape(prefix) + r"src/bin/(?:[^/]+\.rs|[^/]+/main\.rs)", p)}
        for root in sorted(roots):
            beside = root != lib and not (lib not in roots and "/src/" in root)
            if beside and not besides:
                continue
            files, _ = surface.walk(PurePosixPath(root), lambda p: self.source(str(p)),  # type: ignore[arg-type]
                                    lambda p: self.has(str(p)))
            out += [(str(src.path), beside, ctx) for src, ctx in files]
        return out


def spoken(src: surface.SourceFile, lines: frozenset[int]) -> set[str]:
    """The words of some lines of a source, and of what an attribute on one of them gates."""
    rows = src.masked.split("\n")
    out = {w for n in lines if 1 <= n <= len(rows) for w in WORD.findall(rows[n - 1])}
    at = 0
    for n, row in enumerate(rows, 1):
        if n in lines:
            out |= around(src.masked, at + len(row))
        at += len(row) + 1
    for s in src.sites:
        if s.line in lines and not s.inner:
            out.update(WORD.findall(src.masked, *s.span))
    return out


def conditions(tree, sources: Sources, dirs: Iterable[str], uses: set[Use], touched: dict[str, frozenset[int]],
               shifts: dict[str, Moved], lost: dict[str, dict[tuple, set[Use]]],
               before: Sources | None = None, changed: Mapping[str, Change] | None = None,
               wider: Iterable[Use] = ()) -> tuple[dict[Condition, str], set[str], set[Condition], set[Condition]]:
    """{condition: the first place that asks for it} of the touched lines and of the uses looked for
    in the packages of dirs, the touched sources a target of theirs loads, the conditions the places
    whose predicates moved alone ask for, and those the touched lines stand under: shifts by source, and by package the uses of what was taken
    out of the forms of a predicate (`Moved.lost`), or that a side of them left off asks for (`one_sided`,
    `Words.inside`) of what the sources of `before` became by `changed`. A place that writes out one of the structs `wider`
    (`grown`) is taken for a line the change touches, since it no longer compiles as it stands."""
    out: dict[Condition, str] = {}
    late: dict[Condition, str] = {}
    reached: set[str] = set()
    lines: set[Condition] = set()

    def names(path: str) -> Names:
        return Names(u for u in uses if u.dependents or path.startswith(u.prefix))

    def written(path: str, text: str) -> set[int]:
        return {at for u in wider if (u.dependents or path.startswith(u.prefix)) and u.name in text for at in written_out(text, u.name)}

    def holds(path: str) -> bool:
        if path in touched or not path.endswith(".rs"):
            return path in touched
        text = tree.text(path) or ""
        return any(True for _ in names(path).places(text)) or bool(written(path, text))

    for d in sorted(dirs):
        gone = {lack: found for lack, found in lost.get(d, {}).items() if found}

        def lacking(path: str) -> Iterator[tuple[tuple, Names]]:
            for lack, found in gone.items():
                here = [u for u in found if path.startswith(u.prefix)]
                if here:
                    yield lack, Names(here)

        def reads(path: str) -> bool:
            return bool(gone) and path.endswith(".rs") \
                and any(True for _, n in lacking(path) for _ in n.places(tree.text(path) or ""))

        wanted = {p for p in tree.under(d) if holds(p) or reads(p)}
        if not wanted:
            continue
        implied = implications(tree, d)
        placed = sources.placed(d)

        def off(beside: bool, trees: frozenset[tuple], place: str) -> None:
            if possible(trees, implied):
                late.setdefault(Condition(d, beside, trees), place)

        if before is not None:
            names_of: set[str] = set()
            for path, change in (changed or {}).items():
                if path.startswith(f"{d}/" if d else ""):
                    names_of |= spoken(sources.source(path), change.new) if path in tree.entries else set()
                    names_of |= spoken(before.source(path), change.old) if before.has(path) else set()
            if names_of:
                before_placed = before.placed(d) if before.has(f"{d}/Cargo.toml" if d else "Cargo.toml") else []
                stood = named(before_placed, before.words, frozenset(names_of))
                for beside, trees, place in one_sided(named(placed, sources.words, frozenset(names_of)), stood):
                    off(beside, trees, place)
                was_uneven = uneven(before_placed, before.words, frozenset(names_of))
                for (beside, trees), place in uneven(placed, sources.words, frozenset(names_of)).items():
                    if (beside, trees) not in was_uneven:
                        off(beside, trees, place)
            before.forget(d)
        for path, beside, ctx in placed:
            if path not in wanted:
                continue
            if before is not None and path in touched:
                said = sources.words(path)
                for n in touched[path]:
                    line = said.src.masked[said.starts[n - 1]:said.starts[n] if n < len(said.starts) else None] \
                        if 1 <= n <= len(said.starts) else ""
                    # Either end of a line's code: a function's first line holds its start, its last its end.
                    ends = {len(line) - len(line.lstrip()), len(line.rstrip()) - 1} if line.strip() else set()
                    for around, own in {held for at in ends for held in said.inside(said.starts[n - 1] + at)}:
                        for side in (own, none_of(frozenset({own}))):
                            off(beside, around | {side} | frozenset(ctx), f"{path}:{n}")
            src = sources.source(path)
            starts = [0] + [m.end() for m in re.finditer("\n", src.masked)]
            spots = set(names(path).places(src.masked))
            led = written(path, src.masked)
            if path in touched:
                reached.add(path)
                gates = {s.line: s.span[0] for s in src.sites}
                for n in touched[path]:
                    if not 1 <= n <= len(starts):
                        continue
                    end = starts[n] - 1 if n < len(starts) else len(src.masked)
                    code = src.masked[starts[n - 1]:end]
                    if code.strip():
                        led.add(starts[n - 1] + len(code) - len(code.lstrip()))
                    if n in gates:
                        led.add(gates[n])
            for pos in sorted(spots | led):
                asks_here = Condition(d, beside, frozenset((*ctx, *surface.context_at(src.sites, pos))))
                out.setdefault(asks_here, f"{path}:{bisect.bisect_right(starts, pos)}")
                if pos in led:
                    lines.add(asks_here)
            shift = shifts.get(path, Moved())
            for held, into in ((shift.gone, out), (shift.asks, late)):
                for asks, line in held.items():
                    if possible(trees := frozenset((*ctx, *asks)), implied):
                        into.setdefault(Condition(d, beside, trees), f"{path}:{line}")
            for lack, found in lacking(path):
                for pos in found.places(src.masked):
                    trees = frozenset((*ctx, *surface.context_at(src.sites, pos), lack))
                    if possible(trees, implied):
                        late.setdefault(Condition(d, beside, trees), f"{path}:{bisect.bisect_right(starts, pos)}")
        sources.forget(d)
    apart = set(late) - set(out)
    return {**late, **out}, reached, apart, lines


# -- the features a change switches -----------------------------------------------------------------------


#: A feature a cfg names; and the name of the atom that says a feature of another package of the build is on, whose
#: value is that package's key and the feature.
CFG_FEATURE = re.compile(r'\bfeature\s*=\s*"([^"]+)"')
OF_ANOTHER = "dep-feature"


def cfg_features(src: surface.SourceFile, lines: frozenset[int]) -> set[str]:
    """The features the cfgs on some lines of a source name; a comment names none."""
    starts = [0] + [m.end() for m in re.finditer("\n", src.text)]
    return {m.group(1) for m in CFG_FEATURE.finditer(src.text)
            if bisect.bisect_right(starts, m.start()) in lines and src.masked.startswith("feature", m.start())}


def moved_features(tip, base, d: str) -> dict[str, set[str]]:
    """The features of the package in d whose lines of its manifest the change wrote, each with the items it added."""
    path = f"{d}/Cargo.toml" if d else "Cargo.toml"
    if tip.entries.get(path) == base.entries.get(path):
        return {}
    try:
        now, was = (lane_graph.read_toml(tree.text(path) or "").get("features") or {} for tree in (tip, base))
    except ValueError:
        return {}
    return {name: set(items) - set(was.get(name) or ()) for name, items in now.items() if was.get(name) != items}


def switches(reader: "Reader", keys: Iterable[str], named: Mapping[str, Mapping[str, set[str]]]) -> dict[Condition, str]:
    """The conditions of the features `named`, by package, each with the items the change added to its line: each on and
    off, and for each one of another package it turns on by such an item, or that is named too, that one on where it is
    off. A feature no cfg of its package's sources names is asked for nothing: the package is
    the same code with it and without."""
    packages = reader.ws.packages
    out: dict[Condition, str] = {}
    for key in sorted(keys):
        d, held = packages[key].dirs[0], reader.package(key)
        place = f"{d}/Cargo.toml" if d else "Cargo.toml"
        if held is None or held.model is None:
            continue
        own = named.get(key, {})
        asked: dict[str, list[frozenset[tuple]]] = {}
        for name, items in held.model.features.items():
            if name not in own:
                continue
            on, off = ("kv", "feature", name), ("not", (("kv", "feature", name),))
            asked[name] = [frozenset({on}), frozenset({off})]
            for item in items:
                dep, slash, feature = item.partition("/")
                if not slash:
                    continue
                called = {x.package for x in held.model.deps if x.name == dep.removesuffix("?")}
                for other in sorted(k for k in reader.ws.edges[key] if packages[k].name in called):
                    if item in own[name] or feature in named.get(other, ()):
                        asked[name].append(frozenset({off, ("kv", OF_ANOTHER, f"{other}/{feature}")}))
        if asked:
            said = {m.group(1) for path in reader.tree.under(d) if path.endswith(".rs")
                    for m in CFG_FEATURE.finditer(reader.tree.text(path) or "")}
            out.update((Condition(d, False, trees), f"{place}: {name}") for name, every in asked.items() if name in said
                       for trees in every)
    return out


# -- where a name is on and its other side is off ---------------------------------------------------------


#: A field of a struct: its visibility and its name, before one colon.
FIELD = re.compile(r"(?<![\w:.])(pub(?:\s*\([^)]*\))?\s+)?(?:r#)?([A-Za-z_]\w*)\s*:(?!:)")
#: One place a name stands: whether only a build of the package's tests, or a target beside its library,
#: compiles it, and the predicates it stands under.
Spot = tuple[bool, frozenset[tuple]]


@dataclass
class Named:
    """Where one name is made and where it is read, in one package."""
    made: dict[Spot, str] = field(default_factory=dict)
    read: dict[Spot, str] = field(default_factory=dict)
    #: whether a place outside the package may read it, which no source of the package says
    outside: bool = False


class Words:
    """What a source says of its names and its places, read once however many ask."""

    def __init__(self, src: surface.SourceFile) -> None:
        self.src = src
        self.words = frozenset(WORD.findall(src.masked))
        self.starts = [0] + [m.end() for m in re.finditer("\n", src.masked)]
        self._made: tuple[dict[int, Defined], dict[int, bool], list[tuple[int, int, bool]]] | None = None
        self._functions: dict[int, int] | None = None
        self._sites = sorted(src.sites, key=lambda s: s.span)
        self._spans: dict[int, tuple[int, int]] = {}
        # The predicates of each stretch between two ends of an attribute's reach: a name many places
        # hold is asked of at each of them.
        ends = sorted({0, *(p for s in src.sites for p in s.span)})
        self._ends = ends
        self._under: list[frozenset[tuple]] = []
        opens: dict[int, list[tuple]] = {}
        closes: dict[int, list[tuple]] = {}
        for s in src.sites:
            opens.setdefault(s.span[0], []).append(s.tree)
            closes.setdefault(s.span[1], []).append(s.tree)
        on: collections.Counter = collections.Counter()
        for p in ends:
            on.update(opens.get(p, ()))
            on.subtract(closes.get(p, ()))
            self._under.append(frozenset(tree for tree, n in on.items() if n > 0))

    def under(self, pos: int) -> frozenset[tuple]:
        """`surface.context_at` of a place, as a set."""
        return self._under[bisect.bisect_right(self._ends, pos) - 1]

    def line(self, pos: int) -> int:
        return bisect.bisect_right(self.starts, pos)

    def functions(self) -> dict[int, int]:
        """Of each function, where its name stands and where its `fn` does, in their order."""
        if self._functions is None:
            self._functions = {m.start(2): m.start() for m in DEFINES.finditer(self.src.masked) if m.group(1) == "fn"}
        return self._functions

    def sites_from(self, pos: int) -> Iterator[surface.Site]:
        """The attributes whose reach starts after a place, in their order."""
        return iter(self._sites[bisect.bisect_right(self._sites, pos, key=lambda s: s.span[0]):])

    def inside(self, pos: int) -> list[tuple[frozenset[tuple], tuple]]:
        """(the predicates around it, its own) of every cfg attribute in the function a place stands in:
        what is left of a function where an arm or a statement of it is off is code no line of it shows."""
        masked = self.src.masked
        heads = list(self.functions().values())
        for at in reversed(heads[:bisect.bisect_right(heads, pos)]):
            if at not in self._spans:
                self._spans[at] = surface.item_span(masked, at)
            start, end = self._spans[at]
            if start <= pos < end:
                return [(self.under(s.span[0]) - {s.tree}, s.tree)
                        for s in itertools.takewhile(lambda s: s.span[0] < end, self.sites_from(start)) if not s.inner]
            # A function whose line starts at the margin is in nothing, so no function before it holds the place.
            if not masked[self.starts[self.line(at) - 1]].isspace():
                break
        return []

    def made(self) -> tuple[dict[int, Defined], dict[int, bool], list[tuple[int, int, bool]]]:
        """The items by where their names stand, the fields by theirs with whether they are `pub`, and
        the import statements as (start, end, whether another source can name what they bind)."""
        if self._made is None:
            masked = self.src.masked
            fields: dict[int, bool] = {}
            for m in DEFINES.finditer(masked):
                if m.group(1) != "struct":
                    continue
                start, end = surface.item_span(masked, m.start())
                body = masked.find("{", start, end)
                for f in FIELD.finditer(masked, body + 1, end) if body >= 0 else ():
                    depth = masked.count("{", body + 1, f.start()) - masked.count("}", body + 1, f.start())
                    if depth == 0:
                        fields[f.start(2)] = (f.group(1) or "").strip() == "pub"
            self._made = ({d.at: d for d in definitions(self.src, tests_too=True)}, fields,
                          [(m.start(2), m.end(2), bool(m.group(1))) for m in IMPORT.finditer(masked)])
        return self._made


def below(path: str) -> str:
    """The directory the modules a source declares lie in."""
    stem = posixpath.dirname(path) if posixpath.basename(path) in ("lib.rs", "main.rs", "mod.rs") else path[:-len(".rs")]
    return f"{stem}/"


def named(placed: Iterable[tuple[str, bool, tuple[tuple, ...]]], words_of, names: frozenset[str]
          ) -> dict[tuple[str, str], Named]:
    """{(what the name is of, the name): where it is made and read} of the names asked for, in the placed
    sources of a package: an item or a field of the package ("item", "field"), or an import, which is of
    its own source and of the ones below that take all of it (the source's path). Read by name, so two
    items of one name are one, and a name something always reads is never without a use."""
    out: dict[tuple[str, str], Named] = {}
    plain: dict[str, dict[str, dict[Spot, str]]] = {}
    kinds: dict[str, set[bool]] = {}
    called: dict[str, dict[Spot, str]] = {}
    loose: dict[str, dict[Spot, str]] = {}
    globs: dict[str, bool] = {}

    def of(kind: str, name: str) -> Named:
        return out.setdefault((kind, name), Named())

    for path, beside, ctx in placed:
        said = words_of(path)
        masked = said.src.masked
        globs[path] = "super::*" in masked
        if names.isdisjoint(said.words):
            continue
        items, fields, imported = said.made()
        for m in WORD.finditer(masked):
            name, pos = m.group(), m.start()
            if name not in names:
                continue
            spot = (beside, said.under(pos) | frozenset(ctx))
            place = f"{path}:{said.line(pos)}"
            if pos in items:
                item = of("item", name)
                item.made.setdefault(spot, place)
                item.outside |= items[pos].reach == "pub"
                kinds.setdefault(name, set()).add(items[pos].function)
                continue
            if pos in fields:
                of("field", name).made.setdefault(spot, place)
                of("field", name).outside |= fields[pos]
                continue
            taken = next(((a, b, pub) for a, b, pub in imported if a <= pos < b), None)
            if taken:
                if BOUND.match(masked, pos, taken[1]):
                    of(path, name).made.setdefault(spot, place)
                    of(path, name).outside |= taken[2]
                called.setdefault(name, {}).setdefault(spot, place)
                loose.setdefault(name, {}).setdefault(spot, place)
                continue
            before = masked[max(0, pos - 64):pos].rstrip()[-2:]
            dotted = before.endswith(".") and before != ".."
            is_called = bool(CALLED.match(masked, m.end()))
            if dotted and not is_called:
                of("field", name).read.setdefault(spot, place)
                continue
            if is_called or before == "::":
                called.setdefault(name, {}).setdefault(spot, place)
            loose.setdefault(name, {}).setdefault(spot, place)
            if not dotted and before != "::":
                plain.setdefault(path, {}).setdefault(name, {}).setdefault(spot, place)
    for (kind, name), got in out.items():
        if kind == "item":
            got.read.update((called if kinds[name] == {True} else loose).get(name, {}))
        elif kind != "field":
            for path, reads in plain.items():
                if path == kind or (globs[path] and path.startswith(below(kind))):
                    got.read.update(reads.get(name, {}))
    return {key: got for key, got in out.items() if got.made}


def one_sided(now: Mapping[tuple[str, str], Named], was: Mapping[tuple[str, str], Named]
              ) -> Iterator[tuple[bool, frozenset[tuple], str]]:
    """The conditions, with a place, in which a name is on one side alone where the change could have
    made it so: made and read nowhere, which the compiler warns of, and read and not made. A side that
    is on wherever the other is asks for nothing, and neither does what stood so before."""
    for key, name in sorted(now.items()):
        old = was.get(key, Named())
        for here, there, had_here, had_there, warned in ((name.made, name.read, old.made, old.read, True),
                                                         (name.read, name.made, old.read, old.made, False)):
            if warned and name.outside:
                continue
            for (beside, trees), place in here.items():
                if not there:
                    # Every form that holds it says so, and a line of the change, its last use gone or
                    # the item itself, asks one.
                    continue
                others = {other for apart_too, other in there if beside or not apart_too}
                if any(other <= trees for other in others):
                    continue
                if (beside, trees) in had_here and had_there and set(had_there) <= set(there):
                    continue
                yield beside, trees | {none_of(other) for other in others}, place


#: What opens and what closes a list, in the masked text of a source.
OPENS, CLOSES = frozenset("([{"), frozenset(")]}")


def around(masked: str, pos: int) -> set[str]:
    """The names of the calls, and of the function whose parameters, whose lists a place stands in."""
    out: set[str] = set()
    depth = 0
    for i in range(pos - 1, -1, -1):
        c = masked[i]
        if c in CLOSES:
            depth += 1
        elif c in OPENS:
            if depth:
                depth -= 1
            elif c == "{":
                break
            elif c == "(" and (m := re.search(r"(\w+)\s*(?:(?:::\s*)?<[^()]*>\s*)?$", masked[max(0, i - 256):i])):
                out.add(m.group(1))
        elif c == ";" and not depth:
            break
    return out


def parts(said: Words, pos: int) -> collections.Counter | None:
    """The predicates of the attributes on the parameters, or the arguments, of the list that follows a
    name, one for each part that has any; None where no list follows it."""
    masked = said.src.masked
    m = re.compile(r"\w+\s*").match(masked, pos)
    at = m.end() if m else pos
    generic = re.compile(r"(?:::\s*)?<").match(masked, at)
    if generic:
        depth, at = 1, generic.end()
        while at < len(masked) and depth:
            depth += (masked[at] == "<") - (masked[at] == ">" and masked[at - 1] not in "-=")
            at += 1
        while at < len(masked) and masked[at].isspace():
            at += 1
    if at >= len(masked) or masked[at] != "(":
        return None
    end = surface._close_bracket(masked, at)
    out: collections.Counter = collections.Counter()
    for s in said.sites_from(at):
        if s.span[0] >= end:
            break
        text = masked[at + 1:s.span[0]]
        if not s.inner and sum(c in OPENS for c in text) == sum(c in CLOSES for c in text):
            out[s.tree] += 1
    return out


def uneven(placed: Iterable[tuple[str, bool, tuple[tuple, ...]]], words_of, names: frozenset[str]) -> dict[Spot, str]:
    """The conditions, with a place, in which a call of a function named hands it more or fewer arguments
    than it takes: one of the two has a part under a predicate the other has no part under. A call that
    agrees with one function of the name is that one's."""
    made: dict[str, list[tuple[frozenset[tuple], collections.Counter]]] = {}
    calls: dict[str, list[tuple[bool, frozenset[tuple], collections.Counter, str]]] = {}
    for path, beside, ctx in placed:
        said = words_of(path)
        if names.isdisjoint(said.words):
            continue
        functions = said.functions()
        for m in WORD.finditer(said.src.masked):
            name, pos = m.group(), m.start()
            if name not in names or not (pos in functions or CALLED.match(said.src.masked, m.end())):
                continue
            held = parts(said, pos)
            if held is None:
                continue
            under = said.under(pos) | frozenset(ctx)
            if pos in functions:
                made.setdefault(name, []).append((under, held))
            else:
                calls.setdefault(name, []).append((beside, under, held, f"{path}:{said.line(pos)}"))
    out: dict[Spot, str] = {}
    for name, given in calls.items():
        for beside, under, handed, place in given:
            if any(handed == takes for _, takes in made.get(name, ())):
                continue
            for where, takes in made.get(name, ()):
                more, fewer = takes - handed, handed - takes
                for one, other in ((more, fewer), (fewer, more)):
                    for tree in one:
                        trees = under | where | {tree} | {none_of(frozenset({lack})) for lack in other}
                        out.setdefault((beside, trees), place)
    return out


# -- what a form compiles ------------------------------------------------------------------------------


def truth(tree: tuple, atom) -> bool | None:
    """Whether a predicate holds, None where an atom that decides it is unknown."""
    tag = tree[0]
    if tag == "not":
        inner = truth(tree[1][0], atom)
        return None if inner is None else not inner
    if tag in ("all", "any"):
        values = [truth(a, atom) for a in tree[1]]
        decides = tag == "any"
        if decides in values:
            return decides
        return None if None in values else not decides
    return atom(tree[1], tree[2] if tag == "kv" else None)


#: The cfg a build script with build dependencies is compiled with here, by rustc and without them, and the
#: predicate of what it leaves out then.
SCRIPT_ALONE = "wz_script_alone"
APART = ("not", (("id", SCRIPT_ALONE),))
#: What a build script prints that decides a form: a cfg it sets, or a word to the scripts of its dependents.
STATES = re.compile(r"cargo::?(?!rerun-|warning|error|rustc-(?!cfg))[A-Za-z]")



def word_of(links: str) -> str:
    """What starts the name of each variable cargo gives a script for what the script of a dependency said."""
    return f"DEP_{links.upper().replace('-', '_')}_"


#: A file a build script takes in when it is compiled.
INCLUDED = re.compile(r'\binclude(?:_str|_bytes)?!\(\s*"([^"]+)"\s*\)')


class Programs(NamedTuple):
    """Build scripts compiled, each a file of `at` named by all it was compiled from, and what each said, by that name
    and what it was given."""
    at: Path
    said: dict[tuple, tuple[int, str, str]]


#: Those of `asked_once`, None outside it.
_PROGRAMS: Programs | None = None


@contextlib.contextmanager
def asked_once() -> Iterator[Programs]:
    """A scope in which a build script of one content is compiled once and run once for what it is given, whatever tree
    it is of: a selftest asks the same few of some hundred trees."""
    global _PROGRAMS
    before = _PROGRAMS
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as at:
        _PROGRAMS = Programs(Path(at), {})
        try:
            yield _PROGRAMS
        finally:
            _PROGRAMS = before


@dataclass
class Scripts:
    """The build scripts of one tree, each compiled once and run once for what it is given."""
    tree: object
    sources: Sources
    work: Path
    target: frozenset[str]
    host: str
    #: Of each script its program, its package's directory and the name of what it was compiled from, or None for one that
    #: says nothing of a form
    _built: dict[str, tuple[Path, Path, str] | None | Unread] = field(default_factory=dict)
    _words: dict[str, frozenset[str]] = field(default_factory=dict)
    _sets: dict[str, bool] = field(default_factory=dict)
    _ran: dict[tuple, tuple[frozenset[str], dict[str, str]] | Unread] = field(default_factory=dict)

    def files(self, d: str) -> list[tuple[surface.SourceFile, tuple]]:
        return surface.walk(PurePosixPath(f"{d}/build.rs"), lambda p: self.sources.source(str(p)),  # type: ignore[arg-type]
                            lambda p: self.sources.has(str(p)))[0]

    def reads_word(self, d: str, word: str) -> bool:
        """Whether a script names a variable that starts so, whole or by the start of its name."""
        if d not in self._words:
            self._words[d] = frozenset(m for src, _ in self.files(d)
                                       for m in re.findall(r"\bDEP_\w*", re.sub(r"(?m)^\s*//.*$", "", src.text)))
        return any(m.startswith(word) or word.startswith(m) for m in self._words[d])

    def sets_cfg(self, d: str) -> bool:
        """Whether a script may set a cfg. One whose text prints none sets none, whether or not it can be run here."""
        if d not in self._sets:
            texts = [src.text for src, _ in self.files(d)]
            beside = {posixpath.normpath(posixpath.join(posixpath.dirname(str(src.path)), name))
                      for src, _ in self.files(d) for name in INCLUDED.findall(src.text)}
            texts += [self.sources.source(path).text for path in sorted(beside) if self.sources.has(path)]
            self._sets[d] = any("rustc-cfg" in text for text in texts)
        return self._sets[d]

    def build(self, d: str, build_deps: bool) -> tuple[Path, Path, str] | None:
        if d not in self._built:
            try:
                self._built[d] = self._build(d, build_deps)
            except Unread as err:
                self._built[d] = err
        got = self._built[d]
        if isinstance(got, Unread):
            raise got
        return got

    def _build(self, d: str, build_deps: bool) -> tuple[Path, Path, str] | None:
        root = f"{d}/build.rs"
        files = self.files(d)
        for src, ctx in files if build_deps else ():
            spans = [(0, len(src.text))] if APART in ctx else [s.span for s in src.sites if s.tree == APART]
            if any(STATES.search(src.text, *span) for span in spans):
                raise Unread(f"{src.path} states a cfg, or a word to a dependent, only where {SCRIPT_ALONE} is off")
        if build_deps and not any(STATES.search(src.text) for src, _ in files):
            return None
        apart = ["--cfg", SCRIPT_ALONE] if build_deps else []
        home = self.work / str(len(self._built))
        # Its package's manifest too, which a script may read for what it states.
        texts = {f"{d}/Cargo.toml": self.sources.tree.text(f"{d}/Cargo.toml") or ""}
        for src, _ctx in files:
            texts[str(src.path)] = src.text
            for name in INCLUDED.findall(src.text):
                path = posixpath.normpath(posixpath.join(posixpath.dirname(str(src.path)), name))
                if self.sources.has(path):
                    texts[path] = self.sources.tree.text(path) or ""
        for path, text in texts.items():
            (home / path).parent.mkdir(parents=True, exist_ok=True)
            (home / path).write_text(text, encoding="utf-8")
        program = home / "build-script"
        (home / "out").mkdir(parents=True, exist_ok=True)
        of = hashlib.sha256(json.dumps([root, apart, texts], sort_keys=True).encode("utf-8", "surrogateescape")).hexdigest()
        if _PROGRAMS is not None and (_PROGRAMS.at / of).exists():
            os.link(_PROGRAMS.at / of, program)
            return program, home / d, of
        try:
            done = subprocess.run(["rustc", "--edition", "2021", "--cap-lints", "allow", "--crate-name",
                                   "build_script_build", *apart, "-o", str(program), str(home / root)],
                                  capture_output=True, text=True, check=False)
        except OSError as err:
            raise Unread(f"rustc did not start: {err}") from err
        if done.returncode:
            said = next((x for x in done.stderr.splitlines() if x.startswith("error")), "rustc failed")
            raise Unread(f"rustc alone does not build it{', without its build dependencies' if build_deps else ''}: {said}")
        if _PROGRAMS is not None:
            os.link(program, _PROGRAMS.at / of)
        return program, home / d, of

    def run(self, d: str, build_deps: bool, features: frozenset[str], env: tuple[str, ...],
            stated: tuple[tuple[str, str], ...]) -> tuple[frozenset[str], dict[str, str]]:
        """The cfgs a script sets, and its statements to the packages that depend on it."""
        # The features by a digest of them: a set of every form's stood here once a form and a script.
        key = (d, hashlib.sha256("\0".join(sorted(features)).encode()).digest(), env, stated)
        if key not in self._ran:
            try:
                self._ran[key] = self._run(d, build_deps, features, env, stated)
            except Unread as err:
                self._ran[key] = err
        got = self._ran[key]
        if isinstance(got, Unread):
            raise got
        return got

    def _run(self, d: str, build_deps: bool, features: frozenset[str], env: tuple[str, ...],
             stated: tuple[tuple[str, str], ...]) -> tuple[frozenset[str], dict[str, str]]:
        built = self.build(d, build_deps)
        if built is None:
            return frozenset(), {}
        program, home, of = built
        given = {k: os.environ[k] for k in ("PATH", "HOME") if k in os.environ}
        given.update({"CARGO_MANIFEST_DIR": str(home), "OUT_DIR": str(program.parent / "out"), "PROFILE": "debug",
                      "TARGET": self.host, "HOST": self.host, "CARGO_PKG_VERSION": "0.0.0", "CARGO_PKG_NAME": home.name})
        values: dict[str, list[str]] = {}
        for line in self.target:
            name, eq, value = line.partition("=")
            values.setdefault(name, []).extend([value.strip('"')] if eq else [])
        given.update({f"CARGO_CFG_{k.upper()}": ",".join(sorted(v)) for k, v in values.items()})
        given.update({f"CARGO_FEATURE_{f.upper().replace('-', '_')}": "1" for f in features
                      if "/" not in f and ":" not in f})
        given.update(stated)
        given.update(tuple(w.split("=", 1)) for w in env)  # type: ignore[arg-type]
        # Where it stands is no part of what it was given: what it finds there is what it was compiled from.
        key = (of, *sorted((k, v) for k, v in given.items() if k not in ("CARGO_MANIFEST_DIR", "OUT_DIR")))
        if _PROGRAMS is not None and key in _PROGRAMS.said:
            status, out, err = _PROGRAMS.said[key]
        else:
            done = subprocess.run([str(program)], cwd=home, env=given, capture_output=True, text=True, check=False)
            status, out, err = done.returncode, done.stdout, done.stderr
            if _PROGRAMS is not None:
                _PROGRAMS.said[key] = status, out, err
        if status:
            said = next((x for x in err.splitlines() if x.strip() and not x.startswith("thread ")), f"exit {status}")
            raise Unread(f"it refused the form: {said.strip()[:160]}")
        cfgs: set[str] = set()
        says: dict[str, str] = {}
        for line in out.splitlines():
            m = re.match(r"cargo::?(?:metadata=)?([A-Za-z0-9_-]+)=(.*)$", line)
            if m and m.group(1) == "rustc-cfg":
                cfgs.add(m.group(2).strip())
            elif m and not m.group(1).startswith(("rustc-", "rerun-", "warning")):
                says[m.group(1)] = m.group(2)
        return frozenset(cfgs), says


class Package(NamedTuple):
    d: str
    links: str | None
    script: bool
    build_deps: bool
    model: lane_graph.FeatureModel | None

    def own(self, features: frozenset[str]) -> frozenset[str]:
        """Those of the names a build may turn on (`lane_graph._features_on`) that are features of the package, which are
        the ones cargo tells its script: the manifest's, and one an optional dependency implies. An item `a/b` names the
        dependency `a`, which is no feature where it is always there."""
        if self.model is None:
            return features
        named = {item[4:] for items in self.model.features.values() for item in items if item.startswith("dep:")}
        implied = {d.name for d in self.model.deps if d.optional} - named
        return frozenset(f for f in features if f in self.model.features or f in implied)

    def needs(self, features: frozenset[str]) -> frozenset[str]:
        """The packages of the normal dependencies a build with these features turns on, whose
        statements cargo hands its build script: an optional one is none where only another package
        of the build asks for it, and an item of it with a `?` turns nothing on."""
        if self.model is None:
            return frozenset()
        on = lane_graph._enabled(self.model, set(self.own(features)), False, False)
        return frozenset(d.package for d in self.model.deps if d.kind == "normal" and (on is None or d.name in on))


class Reader:
    """What each form compiles each package of one workspace with."""

    def __init__(self, tree, ws: lane_graph.Workspace, scripts: Scripts) -> None:
        self.tree, self.ws, self.scripts = tree, ws, scripts
        self.unread: dict[str, str] = {}
        self._packages: dict[str, Package | None] = {}
        self._models: dict[str, lane_graph.FeatureModel | None] = {}
        # Of the form asked last alone: the forms are asked one after another, and some thousands of
        # them each name the features of every package they build.
        self._sets: tuple[Form | None, dict[str, frozenset[str] | None]] = (None, {})

    def package(self, key: str) -> Package | None:
        if key not in self._packages:
            p = self.ws.packages[key]
            made = None
            if not p.source and len(p.dirs) == 1 and not p.gitlinks:
                d = p.dirs[0]
                doc = lane_graph.read_toml(self.tree.text(f"{d}/Cargo.toml") or "")
                top = f"{self.ws.root}/Cargo.toml" if self.ws.root else "Cargo.toml"
                model = lane_graph.feature_model(self.tree.text(f"{d}/Cargo.toml") or "", self.tree.text(top) or "")
                made = Package(d, (doc.get("package") or {}).get("links"), f"{d}/build.rs" in self.tree.entries,
                               bool(doc.get("build-dependencies")), model)
            self._packages[key] = made
        return self._packages[key]

    def sets(self, form: Form) -> dict[str, frozenset[str] | None]:
        if self._sets[0] != form:
            self._sets = form, lane_graph.feature_sets(
                self.tree, self.ws, {form.key: form.ask()}, self._models)
        return self._sets[1]

    def script(self, form: Form, key: str) -> tuple[frozenset[str], dict[str, str]]:
        """What the build script of a package says in a form; Unread where it cannot be asked."""
        p = self.package(key)
        if p is None or not p.script:
            return frozenset(), {}
        stated = self.stated(form, key)
        return self.scripts.run(p.d, p.build_deps, p.own(self.sets(form)[key] or frozenset()), form.env, stated)

    def stated(self, form: Form, key: str) -> tuple[tuple[str, str], ...]:
        """What the packages a package depends on state to its build script in a form; Unread where one
        it reads cannot be asked."""
        p = self.package(key)
        features = self.sets(form).get(key)
        if p is None or not p.script:
            return ()
        if features is None:
            raise Unread("its features are not read")
        stated: dict[str, str] = {}
        needs = p.needs(features)
        for dep in sorted(self.ws.edges[key]):
            q = self.package(dep) if dep in self.sets(form) and self.ws.packages[dep].name in needs else None
            if q is None or not q.links or not q.script:
                continue
            try:
                for name, value in self.script(form, dep)[1].items():
                    stated[f"{word_of(q.links)}{name.upper().replace('-', '_')}"] = value
            except Unread as err:
                if self.scripts.reads_word(p.d, word_of(q.links)):
                    raise Unread(f"a statement of {q.d} is not read: {err}") from err
        return tuple(sorted(stated.items()))

    def answers(self, form: Form, key: str, asked: Iterable[Condition]) -> tuple[set[Condition], set[Condition]]:
        """The conditions of the package key a form answers, and those it leaves unknown."""
        sets = self.sets(form)
        if key not in sets:
            return set(), set()
        features = sets[key]
        own = key == form.key
        p = self.package(key)
        try:
            cfgs: frozenset[str] | None = self.script(form, key)[0] \
                if p is not None and p.script and self.scripts.sets_cfg(p.d) else frozenset()
        except Unread as err:
            cfgs = None
            self.unread.setdefault(self.ws.packages[key].dirs[0], str(err))
        yes: set[Condition] = set()
        unknown: set[Condition] = set()
        for asked_one in asked:
            got = []
            for test in (False, True) if own and form.tests else (False,):
                if asked_one.own and not (own and form.tests):
                    continue

                def atom(name: str, value: str | None) -> bool | None:
                    if name == "feature":
                        return None if features is None else value in features
                    if name == OF_ANOTHER:
                        other, _, feature = (value or "").rpartition("/")
                        there = sets.get(other, frozenset())
                        return None if there is None else feature in there
                    if value is None and name in ("test", "debug_assertions"):
                        return test if name == "test" else True
                    word = name if value is None else f'{name}="{value}"'
                    if word in self.scripts.target:
                        return True
                    if name.startswith("target_") or name in ("unix", "windows", "doc", "docsrs", "miri", "panic"):
                        return False
                    return None if cfgs is None else word in cfgs

                values = [truth(t, atom) for t in asked_one.trees]
                got.append(False if False in values else None if None in values else True)
            if True in got:
                yes.add(asked_one)
            elif None in got:
                unknown.add(asked_one)
        return yes, unknown


def bits(some: Iterable[Condition], at: Mapping[Condition, int]) -> int:
    """Conditions as a number, each the bit of its place in `at`: a landing asks some thousands of them of a
    thousand forms, and a set a form of what it answers is as many tables."""
    row = bytearray(len(at) // 8 + 1)
    for c in some:
        row[at[c] >> 3] |= 1 << (at[c] & 7)
    return int.from_bytes(row, "little")


def cover(asked: int, answers: dict[Form, int], first: Iterable[Form], *parts: int, rest: bool = True) -> list[tuple[Form, int]]:
    """The forms taken, of conditions as `bits` says them, each with the conditions it was the first to answer: first whatever they
    answer, then for each of parts the one that answers the most of it still open until none answers one, then, for the
    `rest`, the one that answers the most still open; the most of all still open, then the fewest tokens, among equals."""
    left = asked
    taken: list[tuple[Form, int]] = []
    for form in first:
        got = answers.get(form, 0) & left
        left &= ~got
        taken.append((form, got.bit_count()))
    for part in (*parts, asked) if rest else parts:
        while left & part:
            best = min(answers, key=lambda f: (-(answers[f] & left & part).bit_count(), -(answers[f] & left).bit_count(),
                                               len(f.tokens), f.package, f.tokens), default=None)
            if best is None or not answers[best] & left & part:
                break
            taken.append((best, (answers[best] & left).bit_count()))
            left &= ~answers[best]
    return taken


def widest(tree, ws: lane_graph.Workspace, keys: set[str], some: Iterable[Form], taken: Iterable[Form],
           models: dict, most: int = sys.maxsize) -> list[Form]:
    """Of the forms `some`, those that build the dependents of the packages `keys` with most of the features either
    has: first the one that turns on the most features of `keys`, then each time the one that holds the most pairs of a
    feature of a dependent and one of `keys` that none before it, nor one of `taken`, holds, up to `WIDE_SHARE` of all, and no more than `most`.
    What a change does to a type (a destructor, a trait it is no longer of) breaks a dependent that names none of what
    changed, and only where the features of both are on: no condition of the change says which."""
    above = {p: sorted(lane_graph.reverse_closure(ws, {p}) - {p}) for p in sorted(keys)}
    met = set(above).union(*above.values())
    seen: dict[str, dict[str, int]] = {}

    def on(features: frozenset[str] | None, key: str) -> int:
        """The features of a package as bits, the lowest its being built; that alone where they are not read."""
        at, row = seen.setdefault(key, {}), 1
        for feature in sorted(features or ()):
            row |= 1 << at.setdefault(feature, len(at) + 1)
        return row

    rows = {}
    for form in dict.fromkeys((*some, *taken)):
        sets = lane_graph.feature_sets(tree, ws, {form.key: form.ask()}, models)
        rows[form] = {k: on(sets[k], k) for k in sorted(met & set(sets))}

    def pairs(row: dict[str, int]) -> int:
        """The pairs a form holds, as bits."""
        out = at = 0
        for p, up in above.items():
            wide = len(seen.get(p, ())) + 1
            for k in up:
                if p in row and k in row:
                    block = 0
                    for n in range(row[k].bit_length()):
                        if row[k] >> n & 1:
                            block |= row[p] << n * wide
                    out |= block << at
                at += wide * (len(seen.get(k, ())) + 1)
        return out

    held = {form: pairs(row) for form, row in rows.items()}
    left = functools.reduce(operator.or_, held.values(), 0)
    left &= ~functools.reduce(operator.or_, (held[form] for form in taken), 0)
    pairs_in_all = left.bit_count()
    out: list[Form] = []

    def gain(form: Form) -> tuple:
        features = 0 if out else sum(rows[form][p].bit_count() for p in above if p in rows[form])
        return -features, -(held[form] & left).bit_count(), len(form.tokens), form.package, form.tokens

    while len(out) < most and left.bit_count() > (1 - WIDE_SHARE) * pairs_in_all:
        best = min((form for form in dict.fromkeys(some) if held[form] & left), key=gain, default=None)
        if best is None:
            break
        out.append(best)
        left &= ~held[best]
    return out


def ranked(taken: list[tuple[Form, int]], first: set[Form], *early: set[Form]) -> list[tuple[Form, int]]:
    """The forms of every workspace in one order: those of each of `early` (taken for the features the change
    switches, then for the places whose predicates moved), then those of `first` (each changed package's plain build and its configurations of Layer C1bf) as they stand,
    then the rest, by how many conditions each was the first to answer, most first; among equal
    counts the order they were taken in."""
    def most(part: list[tuple[Form, int]]) -> list[tuple[Form, int]]:
        return sorted(part, key=lambda t: -t[1])

    out: list[tuple[Form, int]] = []
    late = list(taken)
    for part in early:
        out += most([t for t in late if t[0] in part])
        late = [t for t in late if t[0] not in part]
    return out + [t for t in late if t[0] in first] + most([t for t in late if t[0] not in first])


@dataclass
class Report:
    forms: list[tuple[Form, int]]
    asked: dict[Condition, str]
    names: set[str]
    #: a condition no form answers, its place, and whether a form left it unknown
    open: list[tuple[Condition, str, bool]]
    unread: dict[str, str]
    unplaced: list[str]
    tried: int
    #: a changed package no form of the host compiles, by its directory, and what is said of it
    boards: dict[str, tuple[str, str]] = field(default_factory=dict)
    #: how many of the forms, the first by rank, are those taken for the lines the change touches, and how many right after
    #: them those that may hold what is UNKNOWN
    led: int = 0
    wide: int = 0
    #: how many stand before all of those: the builds the library ships in, where the change reaches it
    shipped: int = 0
    #: how many of the forms after those are the widest of the changed packages' dependents, two a workspace at most: of all,
    #: and of those that did not change
    #: (`widest`), and how many such there are in all
    ahead: int = 0
    above: int = 0
    #: how many after them were taken for a feature the change switches, and how many of those after these for a place
    #: whose predicates moved
    switched: int = 0
    apart: int = 0
    #: beside those: after the builds `made` that `forms` was given, the form that holds the most conditions none of them holds, then
    #: the one that holds the most still open, each with how many
    beyond: list[tuple[Form, int]] = field(default_factory=list)

    def tiers(self) -> list[tuple[int, str, str]]:
        """The parts the order starts with: how many forms, what they were taken for, and what is said of one the cut leaves
        out."""
        return [(self.shipped, "the library as it ships on each platform", "the library as it ships"),
                (self.led, "for the lines it touches", "for a line it touches"),
                (self.wide, "for what is UNKNOWN", "which may hold what is UNKNOWN"),
                (self.ahead, f"the widest of the {self.above} its dependents are built in", "the widest of its dependents"),
                (self.switched, "for the features it switches", "for a feature it switches"),
                (self.apart, "for the places that moved and the sides left off", "for a place that moved or a side left off")]

    def part(self, first: int | None = None, after: int | None = None) -> list[tuple[int, Form, int]]:
        """The forms up to the cut `first`, or past the cut `after` (neither: every form), each with
        its rank (from 1) and the conditions it was the first to answer."""
        numbered = [(i + 1, form, count) for i, (form, count) in enumerate(self.forms)]
        if first is not None:
            return numbered[:first]
        if after is not None:
            return numbered[after:]
        return numbered

    def lines(self, first: int | None = None, after: int | None = None) -> list[str]:
        shown = self.part(first, after)
        out = [f"# {len(self.asked)} condition(s) of the change, {len(self.names)} name(s) it redefines; "
               f"{len(self.forms)} of {self.tried} form(s)"
               + "".join(f", the {'next' if n else 'first'} {count} {what}"
                         for n, (count, what, _) in enumerate(t for t in self.tiers() if t[0]))
               + (f", ranks {shown[0][0]} to {shown[-1][0]} shown" if shown and len(shown) < len(self.forms)
                  else ", none past the cut" if not shown and self.forms else "")]
        for rank, form, count in shown:
            out += [f"# {rank}. {held_by(form)}: {count} condition(s)", form.command()]
        if first is not None:
            whose = [f", {said}" for count, _, said in self.tiers() for _ in range(count)]
            out += [f"# CUT {rank}. {form.unit_id()}{''.join(whose[rank - 1:rank])}: {form.command()}"
                    for rank, form, _ in self.part(after=first)]
        for asked, place, unknown in self.open:
            said = " and ".join(sorted(map(surface.render, asked.trees))) or "no predicate"
            out.append(f"# {'UNKNOWN' if unknown else 'NO FORM'} {place}: {said}")
        out += [f"# UNREAD {d}/build.rs: {why}" for d, why in sorted(self.unread.items())]
        if self.wide:
            out.append(f"# WIDE {self.wide} form(s) are asked for ahead of the rest since each may answer what is UNKNOWN")
        out += [f"# UNPLACED {p}: no target's modules load it" for p in self.unplaced]
        out += [f"# {said[0]} {d}: {said[1]}" for d, said in sorted(self.boards.items())]
        return out


def held_by(form: Form) -> str:
    """What a form stands for: the legs that build it, the configuration of Layer C1bf, or the plain build."""
    if form.run:
        return f"the shipped library on {form.run[-1]}"
    if form.label:
        return f"Layer C1bf's {form.package} {form.label}"
    if not form.legs:
        return "the plain build"
    return f"leg {form.legs[0]}" + (f" and {len(form.legs) - 1} more" if len(form.legs) > 1 else "")


def patterns(entries: Iterable[str], taken: set[str], links: set[str], listed: set[str],
             looked: set[str] = frozenset()) -> list[str]:
    """`taken` files, `links` submodules, the names in the directories `listed` and those in the
    directories `looked`, whose files are asked their status too, of a tree whose
    paths are `entries`, as bx's input patterns (bx RFC 0020, 4.2): `<dir>/**` for the highest
    directory all of whose paths are given, which lists it too, a path for a file beside one that is
    not, `<dir>/` for the names alone, and `look:<dir>/`, or `look:<dir>/**/` for the highest
    directory of which every one below is looked at. Every pattern is made of paths of the tree. Unread for a
    path no pattern spells."""
    given = taken | links
    partial = {""}
    for path in set(entries) - given:
        parts = path.split("/")
        partial.update("/".join(parts[:i]) for i in range(1, len(parts)))
    whole: set[str] = set()
    out: set[str] = set()
    for path in given:
        parts = path.split("/")
        above = ("/".join(parts[:i]) for i in range(1, len(parts) + (path in links)))
        top = next((d for d in above if d not in partial), None)
        if top is None:
            out.add(path)
        else:
            whole.add(top)

    def within(d: str, tops: set[str]) -> bool:
        parts = d.split("/")
        return any("/".join(parts[:i]) in tops for i in range(1, len(parts) + 1))

    named = {d for d in listed - looked if not within(d, whole)}
    asked = {d for d in looked if not within(d, whole)}
    dirs = {"/".join(parts[:i]) for parts in (p.split("/") for p in entries) for i in range(1, len(parts))}
    unasked = {"/".join(parts[:i]) for parts in (d.split("/") for d in dirs - asked if not within(d, whole))
               for i in range(1, len(parts) + 1)}
    deep = {d for d in asked & {posixpath.dirname(x) for x in dirs} if d and d not in unasked}
    deep = {d for d in deep if not within(posixpath.dirname(d), deep)}
    out |= {_listing(d) for d in named} | {LOOK + _listing(d) for d in asked if not within(d, deep)}
    odd = next((p for p in sorted(out | whole | deep) if not NOT_SPELLED.isdisjoint(p)), None)
    if odd is not None:
        raise Unread(f"the name of {odd!r} has a character no pattern of bx spells")
    return sorted(out | {f"{d}/**" for d in whole} | {f"{LOOK}{d}/**/" for d in deep})


def _listing(d: str) -> str:
    return f"{d}/" if d else ROOT_LISTING


class Reads(NamedTuple):
    """What a form's compile reads of a tree, by path: what a file holds, a submodule's commit, the names
    in a directory, and the names below one that is only looked at. `lock` is the lock's entries of what it builds, and
    `budget` the rows of the table of the tools' memory that hold its runner.

    `beside` are files its run is given and `beside_dirs` directories whose names it is, of which its verdict is not: they are in its
    patterns and in no key (`reads`)."""

    files: set[str]
    links: set[str]
    listed: set[str]
    looked: set[str]
    lock: tuple[str, ...] = ()
    budget: str = ""
    beside: frozenset[str] = frozenset()
    beside_dirs: frozenset[str] = frozenset()


def reads(form: Form, tree: GitTree) -> Reads:
    """What the form's unit reads of `tree`, the one derivation its bx patterns (`inputs`) and its key
    (`read_key`) are both made of: the listing `lane_digest` keys
    the same build by (`build_record`), what cargo touches of the packages it loads
    (`lane_graph.loaded`), and the runner's own files. A file cargo only looks at is given by its
    name: a copy shows it empty and of one time, so what it holds cannot reach the verdict, and an open
    of it leaves the run unmeasured. Unread where that listing is the whole tree or cannot be made.

    Of that listing it is given what its compile opens alone (`lane_digest.unopened`): the module of a feature it leaves
    off is not there, nor a script a test names, so one left out by mistake is an error of the compile that names it.

    Four things its run needs do not decide its verdict, and its key holds none (`Reads.beside`): the manifest of a package it does not
    build, which cargo reads to learn the workspace, and which each form of that package is judged by; the lock's entries of
    the others; the memory of the other tools, where its runner's own may have stopped it; and the names beside the runner,
    where Python looks for what it imports. One change of any of them moved every form."""
    if form.run:
        raise Unread("its program reads the whole tree")
    import lane_digest  # noqa: PLC0415 -- the reader of a build's inputs, for units alone
    import preflight_shapes  # noqa: PLC0415
    import tool_memory  # noqa: PLC0415

    call = lane_digest.Call(form.verb, (form.package,), posixpath.join(form.root, "Cargo.toml"), False, None, "",
                            form.features, form.default)
    if form.plain:
        asked = form.ask()
        call = call._replace(targets=asked.targets, dev=asked.dev)
    try:
        # The toolchain of the machine is bx's to key, by the unit's platform.
        record = lane_digest.build_record(tree.root, tree.commit, call, argv=[], runner=preflight_shapes.RUNNER,
                                          env_reader=lambda _channel: {})
        space = lane_digest.context(tree.root, tree.commit).spaces[form.root]
        unopened = lane_digest.unopened(tree.root, tree.commit, call)
    except (lane_digest.DigestError, lane_graph.GraphError, KeyError) as err:
        raise Unread(f"its build is not read: {err}") from err
    if record["opaque"]:
        raise Unread("; ".join(record["opaque"]))
    # The record's lock entries of this workspace name the packages the form builds.
    mine = f"{form.root}: "
    mine_lock = record["inputs"]["lock"]
    built = [e[len(mine):] for e in mine_lock if e.startswith(mine)]
    loaded, looked, listed, links = lane_graph.loaded(tree, space, built)
    files = {row[0] for row in record["inputs"]["files"]} - unopened
    lock = posixpath.join(form.root, "Cargo.lock")
    beside = {p for p in loaded - files if p == lock or posixpath.basename(p) == "Cargo.toml"}
    files = (files | loaded) - beside - {lock}
    # Python lists the runner's directory to find what it imports.
    place = posixpath.dirname(preflight_shapes.RUNNER)
    files |= {p for p in (preflight_shapes.RUNNER, shape_runner.BUILD_EVIDENCE, f"{place}/tool_memory.py") if p in tree.entries}
    table = f"{place}/{tool_memory.TABLE}"
    beside |= {table} & (tree.entries.keys() - files)
    return Reads(files, links | {row[0] for row in record["inputs"]["gitlinks"]}, listed, looked, tuple(sorted(mine_lock)),
                 lane_digest._tool_rows(tree, (preflight_shapes.RUNNER,)), frozenset(beside), frozenset({place} - listed))


def inputs(form: Form, tree: GitTree) -> list[str]:
    """What the form's unit reads of `tree` (`reads`) as bx's input patterns."""
    read = reads(form, tree)
    return patterns(tree.entries, read.files | read.beside, read.links, read.listed | read.beside_dirs, read.looked)


class Below:
    """The names below the directories of a tree's paths. A key holds those of some five hundred directories, most of them the
    same for every form, and a tree has a thousand forms: the paths are sorted once, and each directory is read once."""

    def __init__(self, paths: Iterable[str]) -> None:
        self._paths = sorted(paths)
        self._held: dict[tuple[str, bool], list[str]] = {}

    def __call__(self, d: str, deep: bool) -> list[str]:
        """The names in `d`, or with `deep` every path below it, sorted."""
        if (d, deep) not in self._held:
            at = f"{d}/" if d else ""
            first = bisect.bisect_left(self._paths, at)
            rest = [p[len(at):] for p in itertools.takewhile(lambda p: p.startswith(at), itertools.islice(self._paths, first, None))]
            self._held[d, deep] = rest if deep else sorted({p.split("/", 1)[0] for p in rest})
        return self._held[d, deep]


#: `Below` of the trees read last, by commit.
_BELOW = git_tree.Bounded(2, lambda _commit, _below: 1)


def key_of(command: str, read: Reads, entries: Mapping[str, object], below: Below | None = None) -> str:
    """The digest of a command and of all it reads of a tree's `entries`: two trees that give one are the same
    to the compile. `below` is those of `entries`, where the caller has them. What each part holds:

    | part | what it is of |
    |---|---|
    | the command | the package, its features, whether its defaults are on, and its `env` words |
    | files | the mode and bytes of each source of the packages the form builds, of what their code names outside them (an `include!`, a generated source), of each `build.rs` and of what lies in the directory of a package that has one, of every local manifest up to the root, of `Cargo.lock`, of the toolchain pin and cargo's configuration, and of the runner |
    | links | the commit of each submodule a built package lies in |
    | lock | the lock's entry of each package the form builds |
    | budget | the rows of the tools' memory table that hold the program that runs the form |
    | listed | the names in each directory a build script's package is listed from, and in the runner's |
    | looked | every name below each directory whose files are asked for their time or their being there |

    What it leaves out is the machine's: the C compiler, and a cargo configuration in the home. A run that
    read past them is said so by bx, which then judges the unit over the whole tree: that verdict is of
    `tree_key`, and of no key of these."""
    below = below or Below(entries)
    held = {p: entries.get(p) for p in read.files | read.links}
    rows = [["command", command],
            ["files", sorted([p, e.mode, e.oid] for p, e in held.items() if e is not None and p in read.files)],
            ["links", sorted([p, e.oid] for p, e in held.items() if e is not None and p in read.links)],
            ["lock", list(read.lock)],
            ["budget", read.budget],
            ["listed", [[d, below(d, False)] for d in sorted(read.listed)]],
            ["looked", [[d, below(d, True)] for d in sorted(read.looked)]]]
    return hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode("utf-8")).hexdigest()


def read_key(form: Form, tree: GitTree) -> str:
    """The key of the form's compile at `tree` (`key_of` of its `reads`), or of the whole tree where what it
    reads cannot be said."""
    try:
        return key_of(form.command(), reads(form, tree), tree.entries, _BELOW.take(tree.commit, lambda: Below(tree.entries)))
    except Unread:
        return tree_key(form, tree)


def tree_key(form: Form, tree: GitTree) -> str:
    """The key of a verdict of the form that is of every file of `tree`."""
    return hashlib.sha256(f"{form.command()}\0{tree.tree}".encode()).hexdigest()


def form_mem_gb(env: Mapping[str, str]) -> float | None:
    """The memory a form's unit asks for by name: the compiler's and its slot's where `SLOT_GB_ENV` says
    one, else None. bx learns each form's own from its runs, and they differ sevenfold (1.1 GB the
    median, 8 GB the most, one crate's), so a number written here is too small for one or too large for
    the rest."""
    said = env.get(SLOT_GB_ENV)
    if not said:
        return None
    try:
        slot = float(said)
    except ValueError:
        slot = -1.0
    if not 0 <= slot < float("inf"):
        raise ValueError(f"{SLOT_GB_ENV} takes a number of GiB, and was given {said!r}")
    return FORM_MEM_GB + slot


def unit(form: Form, tree: GitTree) -> dict:
    """The form as a unit of `LAND_SET` at `tree`: run by the runner of `[checks.preflight]`, which
    prints the compiler's first error of a failed build, and keyed by its `inputs`. It builds into a slot
    named by its package (`shape_runner.slot`), so it excludes no other form, and how many run at once is
    the machine's memory and cores to say. One whose inputs cannot be said is keyed by the whole tree, as
    bx keys a unit that declares none."""
    import preflight_shapes  # noqa: PLC0415 -- the planner is read only where units are printed

    if form.run:
        # Its program reads the profile, the declaration and the build of every platform, so it is keyed by the whole tree.
        return {"name": form.unit_id(), "argv": list(form.run)}
    argv = [*preflight_shapes.RUN, "--slot", form.package, "--cwd", "."]
    for word in form.env:
        argv += ["--env", word]
    out = {"name": form.unit_id(), "argv": argv + ["--", "cargo", *form.cargo()],
           "env": [shape_runner.PLACE_ENV, shape_runner.SLOTS_ENV],
           "unmeasured_status": list(preflight_shapes.UNMEASURED_STATUSES)}
    asked = form_mem_gb(os.environ)
    if asked is not None:
        out["mem_gb"] = asked
    try:
        out["inputs"] = inputs(form, tree)
    except Unread as err:
        print(f"land-forms: {form.unit_id()} is keyed by the whole tree: {err}", file=sys.stderr)
    return out


@functools.lru_cache(maxsize=None)
def rustc(*args: str) -> str:
    """What the compiler says of itself, asked once a process."""
    try:
        done = subprocess.run(["rustc", *args], capture_output=True, text=True, check=False)
    except OSError as err:
        raise Unread(f"rustc did not start: {err}") from err
    if done.returncode:
        raise Unread(f"rustc {' '.join(args)} failed: {done.stderr.strip()[:160]}")
    return done.stdout


def board_images(tip, host: str) -> dict[str, str]:
    """The packages that are only an image of another target than the host, by directory: each a
    `staticlib` alone, or a program with no library at all, so it has the program's panic handler
    and entry, which no build of the host links."""
    out: dict[str, str] = {}
    for row in lane_graph.read_toml(tip.text(LAYERS) or "").get("form") or ():
        manifest, target = row.get("manifest"), row.get("target")
        if manifest and target and target != host:
            home = posixpath.dirname(manifest)
            lib = lane_graph.read_toml(tip.text(manifest) or "").get("lib")
            program = lib is None and tip.text(f"{home}/src/lib.rs") is None
            if program or (lib or {}).get("crate-type") == ["staticlib"]:
                out[home] = target
    return out


def unbuilt(tip, spaces: Mapping[str, lane_graph.Workspace], host: str) -> dict[str, tuple[str, str]]:
    """The packages of `spaces` that no form is asked of, by directory, each with the word it is told under and why: a
    board's image (`board_images`), one of a workspace cargo reads only once wz is laid out under it, and a library
    without `std` that is a linked file alone, where the workspace's own profile unwinds, which a stable compiler refuses."""
    out = {d: ("BOARD", f"an image of {target} alone, which its board's build compiles") for d, target in board_images(tip, host).items()}
    homes = {posixpath.dirname(p): "" for p in tip.entries if posixpath.basename(p) == "Cargo.toml"}
    for root, space in spaces.items():
        text = tip.text(posixpath.join(root, "Cargo.toml")) or ""
        members = [d for key in space.members for d in space.packages[key].dirs]
        if lane_graph._wz_laid_out(root, {**homes, root: text}, tip.gitlinks()) is not None:
            out.update((d, ("APART", "cargo reads its workspace only with wz laid out under it")) for d in members)
            continue
        linked = [(d, lib) for d in members if d not in out and "crate-type" in (of := tip.text(posixpath.join(d, "Cargo.toml")) or "")
                  and set((lib := lane_graph.read_toml(of).get("lib") or {}).get("crate-type") or ("lib",)) <= {"cdylib", "staticlib"}]
        bare = [d for d, lib in linked if NO_STD.search(tip.text(posixpath.join(d, lib.get("path", "src/lib.rs"))) or "")]
        if bare and ((lane_graph.read_toml(text).get("profile") or {}).get("dev") or {}).get("panic") != "abort":
            out.update((d, ("APART", "a library without `std` whose workspace unwinds, which no stable build is")) for d in bare)
    return out


def linted(tree, spaces) -> frozenset[str]:
    """The workspaces of which a lane lints a package: those the clippy calls of the scripts build in. A form of
    another is asked to compile and no more, since its lint is no lane's word and the code is held to none. Every
    workspace where no call was read: a form is then asked more than a lane asks, and never less."""
    import lane_digest  # noqa: PLC0415 -- the reader of a script's cargo calls

    def told(text: str) -> str:
        """The functions of a script that name clippy, under what it assigns outside any."""
        parts = [p for p in re.split(r"(?m)^\}$", text) if "clippy" in p]
        return "\n".join([*re.findall(r"(?m)^\w+=.*$", text), *parts])

    def at(path: str) -> str | None:
        """The workspace `path` is a directory of."""
        return max((r for r in spaces if not r or path == r or path.startswith(r + "/")), key=len, default=None)

    out: set[str | None] = set()
    for path in sorted(tree.entries):
        if not (path.startswith("scripts/") and path.endswith(".sh")) or "clippy" not in (text := tree.text(path) or ""):
            continue
        for call in lane_digest.cargo_calls(told(text)):
            if call.sub != "clippy":
                continue
            cwd = lane_digest._clean_path(call.cwd or ".")
            if call.manifest is not None:
                manifest = lane_digest._clean_path(call.manifest)
                # Given from the root, from the directory its line enters, or from the one a helper does.
                tried = [posixpath.normpath(f"{d}/{manifest}") for d in (cwd, ".", "crates") if d and manifest]
                out.add(next((at(posixpath.dirname(m)) for m in tried if m in tree.entries), None))
            elif call.packages:
                out |= {root for name in call.packages for root, _ in lane_graph.resolve(spaces, name)}
            elif cwd is not None:
                out.add(at("" if cwd == "." else cwd))
    return frozenset(r for r in out if r is not None) or frozenset(spaces)


def planned_forms(tree, spaces, root: str, keys: Iterable[str], lint: bool) -> dict[str, list[Form]]:
    """The configurations Layer C1bf clippies each package of `keys` in beside its plain build, as that lane's planner
    deals them (`form_coverage_gate.planned`): the largest sets of features it can hold at once, and its library alone. A
    package whose manifest does not say them is asked for every feature, which it then has to compile with."""
    import form_coverage_gate as coverage  # noqa: PLC0415 -- read where forms are asked for alone
    from no_allocator_link_gate import ZEPHYR_BUILD_VALUES  # noqa: PLC0415

    space = spaces[root]
    if root != coverage.PLAN_ROOT:
        return {}
    readers = [(lane_graph.reverse_closure(space, set(space.find(name))), read) for name, read in VALUE_READERS.items()]
    out: dict[str, list[Form]] = {}
    for key in sorted(set(keys) & set(space.members)):
        p = space.packages[key]
        got = coverage.planned(tree, p)
        given = {name for above, read in readers if key in above for name in read}
        env = tuple(f"@env:{name}={value}" for name, value in ZEPHYR_BUILD_VALUES if name in given)
        for label, words in got.clippied or [("all", ["--all-targets", "--all-features"])]:
            if label == coverage.DEFAULT_LABEL or not got.features and "--all-features" in words and got.clippied:
                continue
            named = next((w.split("=", 1)[1].split(",") for w in words if w.startswith("--features=")), [])
            on = got.features if "--all-features" in words else [f for f in named if f]
            bare = {"--all-features", "--no-default-features"} & set(words)
            out.setdefault(key, []).append(Form(root, key, p.name, (*env, *(["-default"] if bare else []), *on), (), lint,
                                                label, tuple(words)))
    return out


def reference_tokens(tree) -> tuple[str, ...]:
    """The features of `REFERENCE_PACKAGE` in the build a C program of zenoh-pico's own header is linked to, as a form
    holds them; none in a tree that has no such table. The row names them as the library's package does, through its
    dependency."""
    text = tree.text(row_table.LANE_FORMS_DERIVED)
    if text is None:
        return ()
    return ("-default", *(name.split("/", 1)[1] for name in row_table.form(row_table.parse(text), *REFERENCE_ROW).split(",")))


def forms_of(tree, spaces, root: str, keys: Iterable[str], listed, lint: bool
             ) -> tuple[dict[str, Form], dict[str, list[Form]], list[Form]]:
    """The plain build of each package of `keys` in the workspace `root`, its configurations of Layer C1bf
    (`planned_forms`), and all its forms: those and one for each feature set its legs name, and the reference build
    (`reference_tokens`) of the package that has one; `lint` says whether a lane lints that workspace."""
    packages, keys = spaces[root].packages, set(keys)
    plain = {k: Form(root, k, packages[k].name, (), (), lint) for k in sorted(keys)}
    legs_of: dict[tuple[str, tuple[str, ...]], list[str]] = {}
    # Once a package: the legs name each of a few many times, and to find one reads every package of every lock.
    of_package = {name: [k for r, k in lane_graph.resolve(spaces, name) if r == root and k in keys]
                  for name in {leg.package for leg in listed if leg.tokens}}
    for leg in listed:
        for k in of_package[leg.package] if leg.tokens else ():
            legs_of.setdefault((k, leg.tokens), []).append(leg.name)
    for k in sorted(keys):
        if packages[k].name == REFERENCE_PACKAGE and (tokens := reference_tokens(tree)):
            legs_of.setdefault((k, tokens), []).append(REFERENCE_BUILD)
    largest = planned_forms(tree, spaces, root, keys, lint)
    return plain, largest, [*plain.values(), *itertools.chain(*largest.values()),
                            *(Form(root, k, packages[k].name, tokens, tuple(legs), lint)
                              for (k, tokens), legs in legs_of.items())]


def every_form(tree) -> list[Form]:
    """Every form of the tree: `forms_of` each package the host builds, once a command."""
    spaces = lane_graph.workspaces(tree)
    host = next(x[6:] for x in rustc("-vV").splitlines() if x.startswith("host: "))
    images = unbuilt(tree, spaces, host)
    listed = row_table.legs(row_table.parse(tree.text(row_table.LEGS_TABLE) or ""))
    lints = linted(tree, spaces)
    out: dict[str, Form] = {}
    for root, space in sorted(spaces.items()):
        keys = {k for k, p in space.packages.items() if p.member and len(p.dirs) == 1 and p.dirs[0] not in images}
        for form in forms_of(tree, spaces, root, keys, listed, root in lints)[2]:
            out.setdefault(form.unit_id(), form)
        for form in shipped_forms(tree, root, space):
            out.setdefault(form.unit_id(), form)
    return list(out.values())


def shipped_forms(tree, root: str, space: lane_graph.Workspace) -> list[Form]:
    """The library as each platform it ships on is given it (`SHIPPED`), where the workspace has it and the tree's own
    program checks it so. That program resolves the release profile and composes the build as the packager does, so neither
    is said here."""
    if "--type-check-shipped" not in (tree.text(SHIPPED_PROGRAM) or ""):
        return []
    return [Form(root, key, SHIPPED_LIBRARY, (), lint=False, run=("python3", SHIPPED_PROGRAM, "--type-check-shipped", platform))
            for key in space.find(SHIPPED_LIBRARY) if space.packages[key].member for platform in SHIPPED]


def forms(tip, base, changed: dict[str, Change], legs_text: str, made: Iterable[Form] = ()) -> Report:
    """The forms a change asks for. base is the tree the removed lines are read from, None for
    files whose every line is asked for and no use of their items. `made` are builds the caller makes whatever is asked
    for here: `Report.beyond` is what to compile after them."""
    spaces = lane_graph.workspaces(tip)
    sources = Sources(tip)
    before = Sources(base, sources) if base is not None else None
    touched: dict[str, frozenset[int]] = {}
    uses: set[Use] = set()
    shifts: dict[str, Moved] = {}
    lost: dict[str, dict[tuple, set[Use]]] = {}
    at: dict[str, set[str]] = {}
    beyond_root: dict[str, set[str]] = {}
    wider: set[Use] = set()
    named: dict[str, dict[str, dict[str, set[str]]]] = {}
    for root, ws in spaces.items() if base is not None else ():
        for key, p in ws.packages.items():
            # A package no source of which moved is one of the change's by its features alone.
            if p.member and len(p.dirs) == 1 and (switched := moved_features(tip, base, p.dirs[0])):
                named.setdefault(root, {})[key] = switched
                at.setdefault(root, set()).add(key)
    owners = lane_graph.owners_in(spaces)
    for path, change in sorted(changed.items()):
        shift = Moved()
        said = cfg_features(sources.source(path), change.new) if path in tip.entries else set()
        if before is not None and before.has(path):
            said |= cfg_features(before.source(path), change.old)
        if before is not None and before.has(path) and path in tip.entries:
            shift = moved_places(before.source(path), sources.source(path), change)
            shifts[path] = shift
        for root, key in owners(path):
            if not spaces[root].packages[key].member:
                beyond_root.setdefault(root, set()).add(key)
                continue
            at.setdefault(root, set()).add(key)
            here = named.setdefault(root, {}).setdefault(key, {})
            for name in said:
                here.setdefault(name, set())
            # An item a change adds has no use it did not write, and that use is a line of its own.
            home = spaces[root].packages[key].dirs[0]
            if before is not None and before.has(path):
                uses |= uses_of(before.source(path), path, home, change.old)
                if path in tip.entries:
                    reach = {item.name: item.reach for item in definitions(sources.source(path))}
                    wider |= {Use(name, False, f"{home}/" if home else "", reach[name] == "pub")
                              for name in grown(before.source(path), sources.source(path), change)}
                for lack, lines in shift.lost.items():
                    found = uses_of(before.source(path), path, home, frozenset(lines), imports)
                    below = lane_graph.closure(spaces[root], {key}) - {key}
                    found |= of_traits(before, (home, *(spaces[root].packages[k].dirs[0] for k in sorted(below)
                                                        if spaces[root].packages[k].member)), found)
                    lost.setdefault(home, {}).setdefault(lack, set()).update(found)
                    # A dependent cannot name the feature that took the item away: it is asked as it stands.
                    uses |= {u for u in found if u.dependents}
        if path in tip.entries:
            touched[path] = change.new | change.beside
        # Each is read again with its package: held until then, a landing's sources stand in memory together.
        sources.drop(path)
        if before is not None:
            before.drop(path)
    made = tuple(made)
    asked_all: dict[Condition, str] = {}
    report = Report([], asked_all, {u.name for u in uses}, [], {}, [], 0)
    reached: set[str] = set()
    firsts: set[Form] = set()
    first_above: set[Form] = set()
    shipped: list[Form] = []
    # The forms that hold the lines the change touches, each with how many conditions of them it answers, and those that may
    # hold what no form was seen to, first the fewest that may hold all of it.
    led: list[tuple[Form, int]] = []
    doubting: list[Form] = []
    # The forms taken for a feature the change switches, and those for a place that moved or a side left off.
    early: tuple[set[Form], set[Form]] = set(), set()
    if not at:
        report.unplaced = sorted(touched)
        return report
    listed = row_table.legs(row_table.parse(legs_text))
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        host = next(x[6:] for x in rustc("-vV").splitlines() if x.startswith("host: "))
        scripts = Scripts(tip, sources, Path(work), frozenset(rustc("--print", "cfg").split("\n")) - {""}, host)
        images = unbuilt(tip, spaces, host)
        lints = linted(tip, spaces)
        # A package of another workspace that builds a changed one by its path is asked for its uses of what
        # the change took or moved, and for nothing else: no line of its own changed.
        if any(u.dependents for u in (*uses, *wider)):
            for root in beyond_root:
                at.setdefault(root, set())
        for root, keys in sorted(at.items()):
            ws = spaces[root]
            boards = {k: ws.packages[k].dirs[0] for k in keys if ws.packages[k].dirs[0] in images}
            report.boards.update((d, images[d]) for d in boards.values())
            keys = keys - set(boards)
            local = {k: ws.packages[k].dirs[0] for k in lane_graph.reverse_closure(ws, keys | beyond_root.get(root, set()))
                     if ws.packages[k].member and len(ws.packages[k].dirs) == 1 and ws.packages[k].dirs[0] not in images}
            if any(ws.packages[k].name == SHIPPED_LIBRARY for k in local):
                shipped += shipped_forms(tip, root, ws)
            asked, got, apart, lines = conditions(tip, sources, local.values(), uses, touched, shifts, lost, before, changed, wider)
            reached |= got
            reader = Reader(tip, ws, scripts)
            turned = switches(reader, local, named.get(root, {}))
            asked = {**turned, **asked}
            asked_all.update(asked)
            by_dir: dict[str, set[Condition]] = {}
            for c in asked:
                by_dir.setdefault(c.package, set()).add(c)
            held = {k: by_dir[d] for k, d in local.items() if d in by_dir}
            plain, largest, every = forms_of(tip, spaces, root, set(local) | keys, listed, root in lints)
            place = {c: n for n, c in enumerate(asked)}
            every_one, asked_early = bits(asked, place), [bits(turned, place), bits(apart, place)]
            answers: dict[Form, int] = {}
            doubts: dict[Form, int] = {}

            def ask(some: list[Form], of: dict[str, set[Condition]]) -> list[Condition]:
                """Asks some forms the conditions of each package; those no form asked so far answers."""
                for form in some:
                    answers[form] = 0
                    for k, conds in of.items():
                        yes, unsure = reader.answers(form, k, conds)
                        answers[form] |= bits(yes, place)
                        doubts[form] = doubts.get(form, 0) | bits(unsure, place)
                answered = functools.reduce(operator.or_, answers.values(), 0)
                return [c for c, n in place.items() if not answered >> n & 1]

            tried = [form for form in every if form.key in held or form.key in keys]
            left = ask(tried, held)
            # A package that only depends on a changed one builds it with features no form of its own
            # names together: what none of those answers is asked of the forms of every such package.
            if left:
                beyond = [form for form in every if form not in answers]
                still = set(left)
                left = ask(beyond, {k: conds & still for k, conds in held.items()})
                tried += beyond
            if whole := [form for form in made if form.root == root]:
                held_there = functools.reduce(operator.or_, (bits(reader.answers(form, k, conds)[0], place)
                                                             for form in whole for k, conds in held.items()), 0)
                report.beyond += cover(every_one & ~held_there, answers, ())
            always = [form for k in sorted(keys) for form in (plain[k], *largest.get(k, ()))]
            firsts |= set(always)
            # The lines first, with the fewest forms that hold them all, and before the cut: a landing's one call that no
            # longer compiled stood in the 58th of 63 forms, taken for it alone, and the cut left it unsaid for six hours.
            touched_at = bits(lines, place)
            mine = [form for form, _ in cover(every_one, answers, (), touched_at, rest=False)]
            led += [(form, (answers[form] & touched_at).bit_count()) for form in mine]
            taken = cover(every_one, answers, dict.fromkeys((*mine, *always)), *asked_early)
            for form, _ in taken:
                for n, part in enumerate(asked_early):
                    if answers.get(form, 0) & part:
                        early[n].add(form)
                        asked_early[n] = part & ~answers[form]
            # What no form answers and one may: every one that may is asked for, ahead of all but the lines. A word in the
            # output alone was read by nobody for eight days (2026-12-17 to 2026-12-25).
            open_at, chosen = bits(left, place), {form for form, _ in taken}
            may = {form: held_open for form in tried if (held_open := doubts.get(form, 0) & open_at)}
            doubting += dict.fromkeys((*(form for form, _ in cover(open_at, may, ())), *may))
            wide = [(form, 0) for form in may if form not in chosen]
            # A dependent compiles the library of a package, and no other target of it.
            opened = {k for k in keys if any(p == f"{d}/Cargo.toml" or p.startswith(f"{d}/src/") for d in ws.packages[k].dirs
                                             for p in changed)}
            above = widest(tip, ws, opened, [f for k, some in largest.items() if k not in opened for f in some], always,
                           reader._models) if opened else []
            # A changed package may be a dependent of another, and its own build with the most of both on is where the two meet.
            meets = widest(tip, ws, opened, [f for some in largest.values() for f in some], (), reader._models, 1) if opened else []
            first_above.update((*meets, *above[:1]))
            chosen |= {form for form, _ in wide}
            report.forms += taken + wide + [(form, 0) for form in above if form not in chosen]
            report.above += len({*meets, *above})
            doubted = functools.reduce(operator.or_, doubts.values(), 0)
            report.open += [(c, asked[c], bool(doubted >> place[c] & 1)) for c in sorted(left, key=lambda c: asked[c])]
            report.unread.update(reader.unread)
            report.tried += len(tried)
    report.unplaced = sorted(p for p in touched if p not in reached
                             and not any(p.startswith(f"{d}/") for d in report.boards))
    counts = dict(report.forms)
    front = list(dict.fromkeys((*(form for form, _ in sorted(led, key=lambda t: -t[1])), *doubting)))
    report.led, report.wide, report.shipped = len(led), len(front) - len(led), len(shipped)
    report.forms = [(form, 0) for form in shipped] + [(form, counts[form]) for form in front] \
        + ranked([t for t in report.forms if t[0] not in set(front)], firsts, first_above, *early)
    before_them = set(front)
    report.ahead = len(first_above - before_them)
    before_them |= first_above
    report.switched, report.apart = len(early[0] - before_them), len(early[1] - early[0] - before_them)
    # Each workspace's order counts down, so the whole does.
    report.beyond.sort(key=lambda t: -t[1])
    return report


class Users(NamedTuple):
    """The legs of the packages that use a changed one, each with the changed place it is asked for."""
    #: those that name, by its own name, a feature the place is under
    named: dict[str, str]
    #: the others that turn the place on
    others: dict[str, str]


def users(tip, changed: dict[str, Change], listed: Iterable[row_table.Leg]) -> Users:
    """The legs that compile a changed line of another package under a feature their package's plain build leaves off.
    A change of what a function does alone breaks no compile, and the legs of its own package can all pass: on 2026-12-24
    one landed that turned a leg of the cooperative C library red, whose feature turned on, two packages below, the
    module that changed.
    Of the legs of one package for one place those that turn on the least are asked for, since each other builds that
    place among more; and first those whose own words name a feature the place is under."""
    spaces, sources = lane_graph.workspaces(tip), Sources(tip)
    under: dict[tuple[str, str], dict[frozenset[tuple], str]] = {}
    homes: dict[tuple[str, str], list[str]] = {}
    owners = lane_graph.owners_in(spaces)
    for path in sorted(p for p in changed if p in tip.entries):
        for root, key in owners(path):
            if spaces[root].packages[key].member and len(spaces[root].packages[key].dirs) == 1:
                homes.setdefault((root, key), []).append(path)
    for (root, key), paths in homes.items():
        # What a target beside the library loads, no other package builds.
        for path, _, ctx in sources.placed(spaces[root].packages[key].dirs[0], besides=False):
            if path not in paths:
                continue
            src = sources.source(path)
            starts = [0] + [m.end() for m in re.finditer("\n", src.masked)]
            for n in sorted(changed[path].new | changed[path].beside):
                code = src.masked[starts[n - 1]:starts[n] if n < len(starts) else None] if 1 <= n <= len(starts) else ""
                if not code.strip():
                    continue
                trees = frozenset((*ctx, *surface.context_at(src.sites, starts[n - 1] + len(code) - len(code.lstrip()))))
                if any(a[:2] == ("kv", "feature") for t in trees for a in atoms(t)):
                    under.setdefault((root, key), {}).setdefault(trees, f"{path}:{n}")
        sources.forget(spaces[root].packages[key].dirs[0])

    def holds(trees: frozenset[tuple], features: frozenset[str] | None) -> bool:
        """Whether a build of these features may compile the place: what is no feature is not read."""
        def atom(name: str, value: str | None) -> bool | None:
            if name == "feature":
                return None if features is None else value in features
            return False if name == "test" and value is None else None
        return not any(truth(t, atom) is False for t in trees)

    named: dict[str, str] = {}
    others: dict[str, str] = {}
    listed = list(listed)
    for root in sorted({r for r, _ in under}):
        ws, models = spaces[root], {}
        of = {key: trees for (r, key), trees in under.items() if r == root}

        def built(key: str, form: Form) -> dict[str, frozenset[str] | None]:
            ask = lane_graph.Ask(frozenset(form.features), form.default)
            sets = lane_graph.feature_sets(tip, ws, {key: ask}, models)
            return {k: sets[k] for k in (key, *of) if k in sets}

        asked: dict[str, list[tuple[row_table.Leg, Form]]] = {}
        reach = lane_graph.reverse_closure(ws, set(of))
        for leg in listed:
            for r, key in lane_graph.resolve(spaces, leg.package):
                if r == root and key in reach and leg.tokens:
                    asked.setdefault(key, []).append((leg, Form(root, key, ws.packages[key].name, leg.tokens, (), False)))
        for key, legs in asked.items():
            plain, builds = built(key, Form(root, key, ws.packages[key].name, (), (), False)), {}
            for changed_key, places in of.items():
                if changed_key == key:
                    continue
                for trees, place in places.items():
                    if changed_key in plain and holds(trees, plain[changed_key]):
                        continue
                    on: list[tuple[row_table.Leg, frozenset[str]]] = []
                    for leg, form in legs:
                        if leg.tokens not in builds:
                            builds[leg.tokens] = built(key, form)
                        sets = builds[leg.tokens]
                        if changed_key in sets and holds(trees, sets[changed_key]):
                            on.append((leg, sets.get(key) or frozenset()))
                    words = {a[2] for t in trees for a in atoms(t) if a[:2] == ("kv", "feature")}
                    by_name = [(leg, has) for leg, has in on if {t.rpartition("/")[2] for t in leg.tokens} & words]
                    for some, into in ((by_name, named), (on, others)):
                        for leg, has in some:
                            if not any(less < has for _, less in some):
                                into.setdefault(leg.name, place)
    return Users(named, {name: place for name, place in others.items() if name not in named})


def of_range(root: Path, span: str) -> tuple[GitTree, GitTree, dict[str, Change]]:
    """The tip, the merge base and the changed lines of `<base>..<tip>`."""
    ends = span.split("..")
    if len(ends) != 2 or not all(ends):
        raise ValueError(f"{span!r} is no <base>..<tip>")
    tip = GitTree(root, ends[1])
    base = GitTree(root, git(root, "merge-base", ends[0], ends[1]).decode().strip())
    diff = git(root, "diff", "-U0", "--no-renames", "--no-ext-diff", "--no-color", base.commit, tip.commit, "--", "*.rs")
    return tip, base, changes(diff.decode("utf-8", "replace"))


def of_files(root: Path, paths: list[str]) -> tuple[GitTree, None, dict[str, Change]]:
    """HEAD's tree, and every line of the named sources of it."""
    tip = GitTree(root, "HEAD")
    out: dict[str, Change] = {}
    for path in paths:
        text = tip.text(path) if path.endswith(".rs") else None
        if text is None:
            raise ValueError(f"{path} is no Rust source of HEAD, named from the root of the repository")
        out[path] = Change(frozenset(), frozenset(range(1, text.count("\n") + 2)))
    return tip, None, out


def tests_of(leg: row_table.Leg) -> str:
    """The `cargo test` of the build a leg is of, every test of the package."""
    form = Form("crates", "", leg.package, leg.tokens)
    env = f"env {' '.join(form.env)} " if form.env else ""
    words = (["test", "--manifest-path", "crates/Cargo.toml", "-p", form.package] + ([] if form.default else ["--no-default-features"])
             + (["--features", ",".join(form.features)] if form.features else []))
    return f"bx -- {env}cargo {' '.join(words)}"


def command_of(tree, unit: str) -> list[str]:
    """What a unit judged after a landing, named by a digest, builds: the command of a form, or of a build of legs its command and
    the filter of each leg; none for a name the tree has no such unit of."""
    set_of, _, name = unit.partition(":")
    listed = row_table.legs(row_table.parse(tree.text(row_table.LEGS_TABLE) or ""))
    if set_of != FORM_UNIT:
        of = row_table.legs_by_part(listed).get(name, [])
        return [tests_of(of[0]), *(f"  {leg.name}: {leg.filter or 'every test'}" for leg in of)] if of else []
    spaces = lane_graph.workspaces(tree)
    lints = linted(tree, spaces)
    package = name.rpartition(".")[0]
    for root, space in sorted(spaces.items()):
        keys = {k for k, p in space.packages.items() if p.member and p.name == package}
        for form in (*forms_of(tree, spaces, root, keys, listed, root in lints)[2], *shipped_forms(tree, root, space)):
            if form.unit_id() == unit:
                return [form.command()]
    return []


def main(root: Path, span: str | None, paths: list[str], first: int | None = None, after: int | None = None,
         units: bool = False) -> int:
    """The mode `forms`: the forms of a range or of files, those up to the cut `first` or past the cut
    `after`, as commands or (`units`) as the units of `LAND_SET`, the report then on stderr."""
    if (span is None) == (not paths):
        print("leg-forms: give --range <base>..<tip> or files, and not both", file=sys.stderr)
        return 2
    if first is not None and after is not None:
        print("leg-forms: give --first or --after, and not both", file=sys.stderr)
        return 2
    try:
        tip, base, changed = of_range(root, span) if span is not None else of_files(root, paths)
        report = forms(tip, base, changed, tip.text(row_table.LEGS_TABLE) or "")
    except (GitError, Unread, ValueError) as err:
        print(f"leg-forms: {err}", file=sys.stderr)
        return 2
    if units:
        for _, form, _ in report.part(first, after):
            print(json.dumps(unit(form, tip), sort_keys=True))
    print("\n".join(report.lines(first, after)), file=sys.stderr if units else sys.stdout)
    return 0


# -- the landing's compile -------------------------------------------------------------------------


class Ran(NamedTuple):
    """What a run of the set said: bx's status (0 every unit passed, 1 a unit failed, 2 none failed
    and one was not measured, anything else no verdict), its results lines by unit, and the whole
    output bx kept of each unit that did not pass, by the log file's name."""
    status: int
    results: dict[str, dict]
    logs: dict[str, str]


def unit_words(units: list[dict]) -> list[str]:
    """The arguments that hand `units` to the set's plan (`plan_units`): a JSON object each, or where those
    would not fit a command line (`WORDS_MAX`) all of them packed, in words the kernel takes (`WORD_MAX`). Few are
    not packed: the plan is the judged commit's own, and one from before it could read them packed cannot."""
    plain = [json.dumps(u, sort_keys=True) for u in units]
    if sum(len(w.encode()) + 1 for w in plain) <= WORDS_MAX and all(len(w.encode()) < WORD_MAX for w in plain):
        return plain
    packed = PACKED + base64.b64encode(lzma.compress(json.dumps(units, sort_keys=True).encode(), preset=PRESET)).decode()
    return [packed[n:n + WORD_MAX] for n in range(0, len(packed), WORD_MAX)]


def plan_units(words: list[str], *prefixes: str) -> list[dict]:
    """The units, each `<prefix>:<name>` of one of `prefixes` (none named: a form's), given to a set's plan as its arguments (`nondefault_legs.py form-units`), as
    `unit_words` writes them. The plan runs confined (bx RFC 0066), so what it plans is
    handed to it as arguments, the one way a value reaches it; ValueError for one that is no unit."""
    if words and words[0].startswith(PACKED):
        try:
            told = json.loads(lzma.decompress(base64.b64decode("".join(words)[len(PACKED):], validate=True)))
        except (lzma.LZMAError, binascii.Error) as err:
            raise ValueError(f"the packed units do not unpack: {err}") from err
    else:
        told = [json.loads(word) for word in words]
    for got in told:
        if not (isinstance(got, dict) and isinstance(got.get("name"), str)
                and str(got["name"]).startswith(tuple(f"{prefix}:" for prefix in prefixes or (FORM_UNIT,))) and isinstance(got.get("argv"), list)):
            raise ValueError(f"{json.dumps(got)[:80]!r} is no unit of a form")
    return told


def log_of(name: str, logs: dict[str, str]) -> str:
    """The output bx kept of the unit `name` (`<machine>-<unit>.log`), whichever of the spellings of
    its name a file system took; "" when it kept none."""
    spellings = {name, name.replace(":", "_"), name.replace(":", "-")}
    for file_name, text in sorted(logs.items()):
        if any(file_name.endswith(f"{s}.log") for s in spellings):
            return text
    return ""


def error_of(name: str, ran: Ran) -> str:
    """The compiler's first error of the unit `name`: what its runner said last, which the unit's results line carries
    (`tail`), else out of its whole output, which bx keeps in a file only where it cut its report; "" when neither
    holds one. A unit judged twice, first over its inputs alone, may keep only the file of the first run, whose error
    is of a file it was not given."""
    tail = ran.results.get(name, {}).get("tail")
    said = [str(x) for x in tail] if isinstance(tail, list) else []
    last = [x.removeprefix(shape_runner.FIRST_SAID) for x in said if x.startswith(shape_runner.FIRST_SAID)]
    return last[-1] if last else first_error(log_of(name, ran.logs)) or first_error("\n".join(said))


def rows_of(text: str) -> list[dict]:
    """The units' lines of a results file, which bx writes one a unit as it ends."""
    out = []
    for line in text.splitlines():
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if isinstance(row, dict) and isinstance(row.get("name"), str):
            out.append(row)
    return out


#: How often the results of a run are read while it goes.
HEAR_SECS = 2.0


#: The set the forms are judged in, and the command that prints the units it is given.
FORMS_DOOR = (LAND_SET, "scripts/lib/nondefault_legs.py", "form-units")


def bx_run(root: Path, tip: str, units: list[dict], heard: Callable[[dict], None] = lambda _row: None,
           door: tuple[str, str, str] = FORMS_DOOR) -> Ran:
    """The units judged by one `bx --checks` call at the commit `tip`, in the fleet, in the set of `door`; `heard` is told of each as it ends,
    once: a run of thirty forms goes on for an hour after the first of them failed."""
    with tempfile.TemporaryDirectory(prefix="wz-land-forms-") as work:
        results, kept = Path(work) / "results.jsonl", Path(work) / "units"
        argv = ["bx", "--checks", door[0], "--at", tip, "--results", str(results), "--", "python3", "-I", *door[1:], *unit_words(units)]
        try:
            run = subprocess.Popen(argv, cwd=root, env={**os.environ, "BX_UNIT_OUTPUT_DIR": str(kept)})
        except OSError as err:
            print(f"land-forms: bx did not start: {err}", file=sys.stderr)
            return Ran(2, {}, {})
        rows: dict[str, dict] = {}
        read = 0
        with run:
            status = None
            while status is None:
                try:
                    status = run.wait(HEAR_SECS)
                except subprocess.TimeoutExpired:
                    pass
                if not results.is_file():
                    continue
                with open(results, "rb") as said:
                    said.seek(read)
                    more = said.read()
                if status is None:
                    more = more[:more.rfind(b"\n") + 1]
                read += len(more)
                for row in rows_of(more.decode("utf-8", errors="replace")):
                    new = row["name"] not in rows
                    rows[row["name"]] = row
                    if new:
                        heard(row)
        logs = {p.name: p.read_text(encoding="utf-8", errors="replace") for p in kept.rglob("*.log")} \
            if kept.is_dir() else {}
    return Ran(status, rows, logs)


def failed(chosen: list[tuple[int, Form, int]], ran: Ran) -> list[tuple[int, Form, str]]:
    """The forms the run failed, each with its rank and the compiler's first error: a unit whose
    results line exits other than 0 and other than the statuses it said measure nothing. A line with
    no exit is a unit bx did not run (`"state": "not-measured"`, `"exit": null`: no machine started it
    within the set's bound): it says nothing of the form, so it is no failure, and the set's status
    leaves the landing unjudged."""
    import preflight_shapes  # noqa: PLC0415 -- as in `unit`

    out = []
    for rank, form, _ in chosen:
        row = ran.results.get(form.unit_id())
        status = None if row is None else row.get("exit")
        if not isinstance(status, int) or isinstance(status, bool) \
                or status in (0, *preflight_shapes.UNMEASURED_STATUSES):
            continue
        out.append((rank, form, error_of(form.unit_id(), ran)))
    return out


class Judged(NamedTuple):
    """What the compile of a span's first forms said: the forms asked, those that failed (`failed`), and those the run
    said nothing of. The status is 0 where every one compiled (or none is asked), 1 where one did not, and 2 for
    no verdict (the forms could not be read, or the set measured nothing it was asked)."""
    status: int
    chosen: list[tuple[int, Form, int]] = []
    broke: list[tuple[int, Form, str]] = []
    unmeasured: list[Form] = []


def judged_span(root: Path, span: str, first: int, run=bx_run, fails: Callable[[Form, str], None] = lambda _form, _error: None
                ) -> Judged:
    """The first `first` forms of `span` (`<where it starts>..<the commit judged>`) compiled at the commit judged;
    each that fails is said with its rank, its command and the compiler's first error, and to `fails` as it ends.
    `queue_forms.py` asks whose a red one is."""
    try:
        tip, base, changed = of_range(root, span)
        report = forms(tip, base, changed, tip.text(row_table.LEGS_TABLE) or "")
    except (GitError, Unread, ValueError) as err:
        print(f"land-forms: the forms of {span} could not be read: {err}", file=sys.stderr)
        return Judged(2)
    chosen = report.part(first=first)
    later = len(report.part(after=first))
    for line in report.lines(first=first):
        print(f"land-forms: {line}")
    if later:
        print(f"land-forms: {later} form(s) past the first {first} compile after the landing "
              "(postsubmit_forms.py); a red there names the items landed since it last passed")
    if not chosen:
        print(f"land-forms: {span} asks for no form: it changes no Rust source a package builds")
        return Judged(0)

    def heard(row: dict) -> None:
        for _, form, error in failed(chosen, Ran(1, {row["name"]: row}, {})):
            fails(form, error)

    ran = run(root, tip.commit, [unit(form, tip) for _, form, _ in chosen], heard)
    broke = failed(chosen, ran)
    red = {form.unit_id() for _, form, _ in broke}
    unmeasured = [form for _, form, _ in chosen
                  if form.unit_id() not in red and ran.results.get(form.unit_id(), {}).get("exit") != 0]
    got = Judged(1 if broke else 2 if ran.status != 0 else 0, chosen, broke, unmeasured)
    for rank, form, error in broke:
        print(f"land-forms: FAIL form {rank} of {len(report.forms)}, {form.unit_id()} ({held_by(form)})",
              file=sys.stderr)
        print(f"  command: {form.command()}", file=sys.stderr)
        print(f"  first error: {error or 'none printed; the unit whole output is in the run above'}",
              file=sys.stderr)
    if got.status == 2:
        print(f"land-forms: the set ended {ran.status} with no form failed: not every form was measured, "
              f"so the span is not judged", file=sys.stderr)
    if got.status == 0:
        print(f"land-forms: the {len(chosen)} form(s) up to rank {chosen[-1][0]} compile at {tip.commit[:12]}")
    return got


# -- the selftest ----------------------------------------------------------------------------------------

#: The change that landed broken, in small: `GroupPump::read_to_bound` is used once, by the engine's
#: reader, under a cfg the build script sets for `team` where the core it stands on says it waits.
FIXTURE = {
    "w/Cargo.toml": '[workspace]\nmembers = ["core", "engine", "app", "tool"]\n',
    "w/Cargo.lock": ('version = 3\n\n[[package]]\nname = "app"\nversion = "0.1.0"\ndependencies = [\n "engine",\n]\n\n'
                     '[[package]]\nname = "core"\nversion = "0.1.0"\n\n'
                     '[[package]]\nname = "engine"\nversion = "0.1.0"\ndependencies = [\n "core",\n]\n\n'
                     '[[package]]\nname = "tool"\nversion = "0.1.0"\n'),
    "w/core/Cargo.toml": '[package]\nname = "core"\nversion = "0.1.0"\nlinks = "core"\n\n[features]\nwaits = []\n',
    "w/core/build.rs": 'fn main() {\n    let on = std::env::var_os("CARGO_FEATURE_WAITS").is_some();\n'
                       '    println!("cargo:waits={}", u8::from(on));\n}\n',
    "w/core/src/lib.rs": "pub struct Clock;\nimpl Clone for Clock {\n    fn clone(&self) -> Self {\n        Clock\n    }\n}\n",
    "w/engine/Cargo.toml": ('[package]\nname = "engine"\nversion = "0.1.0"\n\n[dependencies]\ncore = { path = "../core" }\n\n'
                            '[features]\ndefault = ["std"]\nstd = []\ngroup = []\nteam = ["core/waits"]\n'
                            'spare = []\nlone = []\n'),
    "w/engine/build.rs": '#[path = "src/said.rs"]\nmod said;\n\nfn main() {\n'
                         '    println!("cargo:rustc-check-cfg=cfg(owners)");\n'
                         '    let waits = std::env::var("DEP_CORE_WAITS").is_ok_and(|x| x == "1");\n'
                         '    let off = std::env::var("ENGINE_LOCKS").is_ok_and(|x| x == "off");\n'
                         '    if said::set("CARGO_FEATURE_TEAM") && waits && !off {\n'
                         '        println!("cargo:rustc-cfg=owners");\n    }\n}\n',
    "w/engine/src/said.rs": "pub fn set(name: &str) -> bool {\n    std::env::var_os(name).is_some()\n}\n",
    "w/engine/src/lib.rs": '#[cfg(feature = "group")]\nmod group;\nmod reader;\n',
    "w/engine/src/group.rs": ("pub(super) struct Pump;\n\nimpl Pump {\n    pub(super) fn turn(&self) {}\n"
                              "    // Whether the last step read to its bound.\n"
                              "    pub(super) fn read_to_bound(&self) -> bool {\n        note()\n    }\n}\n\n"
                              "fn note() -> bool {\n    true\n}\n\n#[cfg(test)]\nmod tests {\n"
                              "    #[test]\n    fn turns() {}\n}\n"),
    "w/engine/src/reader.rs": ("pub fn read() {}\n\nfn note() {}\n\n#[cfg(owners)]\nfn own_pass() {\n"
                               '    #[cfg(feature = "group")]\n    {\n        super::group::Pump.read_to_bound();\n    }\n}\n\n'
                               '#[cfg(not(owners))]\nfn alone() {\n    note();\n}\n\n'
                               '#[cfg(all(feature = "spare", feature = "lone"))]\nfn both() {}\n'),
    "w/app/Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\n\n[dependencies]\nengine = { path = "../engine" }\n',
    "w/app/src/lib.rs": "pub fn run() {\n    engine::read();\n}\n",
    "w/tool/Cargo.toml": '[package]\nname = "tool"\nversion = "0.1.0"\n\n[build-dependencies]\ncc = "1"\n\n[features]\nx = []\n',
    "w/tool/build.rs": ('fn main() {\n    if std::env::var_os("CARGO_FEATURE_X").is_some() {\n'
                        '        println!("cargo:rustc-cfg=made");\n    }\n    cc::Build::new();\n}\n'),
    "w/tool/src/lib.rs": "#[cfg(made)]\npub fn made() {}\n\npub fn plain() {}\n",
}


def widest_cases() -> None:
    # What a change does to a type is seen by no condition of it, only by a build of what depends on the package, in the
    # features of both: on 2026-12-25 a type gained a destructor, and a const fn of a dependent that returned one stopped
    # compiling where a feature of each was on.
    above = MemoryTree({**FIXTURE, "w/app/Cargo.toml": FIXTURE["w/app/Cargo.toml"] + '\n[features]\nlog = []\nold = ["engine/group", "engine/spare", "engine/lone"]\nteam = ["engine/team"]\n'})
    space = lane_graph.workspaces(above)["w"]
    key_of = {p.name: k for k, p in space.packages.items()}
    engine, on_app = Form("w", key_of["engine"], "engine", ("group", "team")), {
        named: Form("w", key_of["app"], "app", tuple(named)) for named in (("log", "team"), ("log",), ("old",), ("team",))}

    def over(taken_first: list[Form], *some: tuple[str, ...]) -> list[tuple[str, ...]]:
        return [form.tokens for form in widest(above, space, {key_of["core"]}, [on_app[x] for x in some], taken_first, {})]

    # Red if the form with the changed package's features is not first, if one that holds nothing more is asked for, or if
    # one whose pairs no other holds is not.
    assert over([], *on_app) == [("log", "team"), ("old",)], over([], *on_app)
    assert over([on_app[("log", "team")]], ("log",), ("team",)) == [], "what is compiled anyway is asked for again"
    # A package nothing depends on has no dependent to break. Red if its own forms are taken for one's.
    assert widest(above, space, {key_of["app"]}, [engine], [], {}) == []


def broken_unseen_cases(asked: Callable[[dict, dict], Report], legs: str) -> None:
    """The shapes of two landings that broke forms their authors had not built, on 2026-12-26: one that nothing asked for, and
    one that stood in the eightieth place."""
    lib, group, app = "w/engine/src/lib.rs", "w/engine/src/group.rs", "w/app/tests/it.rs"

    def moved(was: dict[str, str], now: dict[str, str]) -> dict[str, Change]:
        """The lines two sets of sources differ in, read as those of a diff."""
        out = {}
        for path in now:
            old, new = was[path].split("\n"), now[path].split("\n")
            ops = [op for op in difflib.SequenceMatcher(None, old, new, False).get_opcodes() if op[0] != "equal"]
            out[path] = Change(frozenset(n + 1 for _, a, b, _, _ in ops for n in range(a, b)),
                               frozenset(n + 1 for _, _, _, c, d in ops for n in range(c, d)))
        return out

    def over(was: dict[str, str], now: dict[str, str]) -> Report:
        stood = {**FIXTURE, **was}
        return forms(MemoryTree({**stood, **now}), MemoryTree(stood), moved(was, now), legs)

    # An import of a trait is taken out of the build of one cfg, and what is called through it there names the trait nowhere.
    # Red if the form of the call is not asked for, or if a trait that is imported still asks for one.
    acts = ("pub(super) trait Acts {\n    fn place_of(&self) -> bool;\n}\n\nimpl Acts for u8 {\n    fn place_of(&self) -> bool {\n        true\n    }\n}\n")
    calls = '\n#[cfg(all(feature = "team", feature = "group"))]\nfn called() {\n    let _ = 1u8.place_of();\n}\n'
    was = {lib: FIXTURE[lib] + '#[cfg(feature = "group")]\nuse group::Acts;\n' + calls, group: FIXTURE[group] + acts}
    now = {lib: was[lib].replace('#[cfg(feature = "group")]\nuse', '#[cfg(all(feature = "group", not(owners)))]\nuse')}
    report = over(was, now)
    at_call = [c for c, place in report.asked.items() if place.startswith(f"{lib}:") and any("team" in repr(t) for t in c.trees)]
    assert at_call and ("group", "team") in [form.tokens for form, _ in report.forms], report.lines()

    # A struct others write out gains a field: each place that does is one the change breaks, whoever's it is. Red if a test
    # of a dependent that writes it out is asked for behind what else the change moved, or if one that takes the rest from
    # another value, or that a struct without the new field has, is taken for one.
    conf = "\npub struct Conf {\n    pub at: u8,\n}\n"
    grown_now = conf.replace("    pub at: u8,\n", "    pub at: u8,\n    pub south: u8,\n")
    writes = '#[cfg(feature = "deep")]\n#[test]\nfn it() {\n    let _ = engine::Conf { at: 1 };\n}\n'
    on_app = {"w/app/Cargo.toml": FIXTURE["w/app/Cargo.toml"] + "\n[features]\ndeep = []\n"}
    for body, led in ((writes, True), (writes.replace("at: 1 ", "at: 1, ..it() "), False)):
        stood = {**FIXTURE, **on_app, lib: FIXTURE[lib] + conf, app: body}
        report = forms(MemoryTree({**stood, lib: FIXTURE[lib] + grown_now}), MemoryTree(stood),
                       moved({lib: stood[lib]}, {lib: FIXTURE[lib] + grown_now}), row_table.legs_text([*LEGS_OF_FIXTURE, "app|hook|deep||"]))
        front = [(form.package, form.tokens) for form, _ in report.forms[:report.led]]
        assert (("app", ("deep",)) in front) == led, (led, report.lines())
    src = surface.source("pub struct A {\n    pub a: u8,\n}\npub struct B(u8);\nstruct C {\n    c: u8,\n}\n", PurePosixPath("a.rs"))
    then = surface.source("pub struct A {\n    pub b: u8,\n    pub a: u8,\n}\npub struct B(u8);\nstruct C {\n    c: u8, d: u8,\n}\n", PurePosixPath("a.rs"))
    assert grown(src, then, Change(frozenset(), frozenset({2}))) == {"A"} and not grown(src, src, Change(frozenset(), frozenset({2})))
    assert list(written_out("impl A { fn x() -> A { A { a: 1 } } }", "A")) == [23]

    # What is compiled past the builds a caller makes itself: first the form that holds the most of what none of those does. Red
    # if one of theirs is asked for again, if the order is by all a form holds, or if a form that holds nothing more is named.
    was = {lib: FIXTURE[lib]}
    now = {lib: was[lib] + "pub fn a() {}\n" + "".join(f'#[cfg(feature = "{on}")]\npub fn {name}() {{}}\n'
                                                       for on, name in (("group", "b"), ("spare", "c"), ("spare", "d")))
           + '#[cfg(all(feature = "spare", not(feature = "group")))]\npub fn e() {}\n'}
    stood, tree = MemoryTree({**FIXTURE, **was}), MemoryTree({**FIXTURE, **now})

    def beyond(*made: Form) -> list[tuple[str, tuple[str, ...]]]:
        report = forms(tree, stood, moved(was, now), legs, made)
        assert [n for _, n in report.beyond] == sorted((n for _, n in report.beyond), reverse=True), report.beyond
        return [(form.package, form.tokens) for form, n in report.beyond if n]

    key = next(k for k, p in lane_graph.workspaces(tree)["w"].packages.items() if p.name == "engine")
    own, spared = Form("w", key, "engine", (), plain=True), Form("w", key, "engine", ("spare",), plain=True)
    assert not beyond() and not forms(tree, stood, moved(was, now), legs, [replace(own, root="x")]).beyond
    assert beyond(own)[:2] == [("engine", ("spare",)), ("engine", ("group",))], beyond(own)
    assert beyond(own, spared)[0] == ("engine", ("group",)) and ("engine", ("spare",)) not in beyond(own, spared), beyond(own, spared)


#: The legs of the package of `FIXTURE`.
LEGS_OF_FIXTURE = ("engine|hook|group|group::|", "engine|hook|team|reader::|", "engine|hook|group,team|host::|", "engine|hook|spare||",
                   "engine|hook|@env:ENGINE_LOCKS=off,team||", "engine|hook|-default,lone||", "tool|hook|x||")


@asked_once()
def selftest() -> None:
    legs = row_table.legs_text(LEGS_OF_FIXTURE)
    before = MemoryTree(FIXTURE)
    group, reader = "w/engine/src/group.rs", "w/engine/src/reader.rs"

    def line_of(tree: MemoryTree, path: str, text: str) -> int:
        return (tree.text(path) or "").split("\n").index(text) + 1

    def asked(files: dict[str, str], changed: dict[str, Change]) -> Report:
        return forms(MemoryTree({**FIXTURE, **files}), before, changed, legs)

    def taken(report: Report) -> list[tuple[str, tuple[str, ...]]]:
        return [(form.package, form.tokens) for form, _ in report.forms]

    # No source a change names is held where its packages are asked. Red if either tree's is not let go: the
    # derivation then grows with the landing, and one of ten items passed the tool's memory.
    held: list[tuple[int, int]] = []
    ask_all, two = conditions, {path: FIXTURE[path] + "\npub fn more() {}\n" for path in (group, reader)}

    def asking(*given):
        held.append((len(given[1]._read), len(given[7]._read)))
        return ask_all(*given)

    globals()["conditions"] = asking
    try:
        more = Change(frozenset({1}), frozenset({1}))
        assert asked(two, {path: more for path in two}).asked and held and set(held) == {(0, 0)}, held
    finally:
        globals()["conditions"] = ask_all

    broken_unseen_cases(asked, legs)

    # A diff is read as the lines of each side, and as the neighbours of a removal.
    read = changes("diff --git a/a.rs b/a.rs\nindex 1..2\n--- a/a.rs\n+++ b/a.rs\n@@ -4,2 +3,0 @@ fn x\n-a\n-b\n"
                   "@@ -9 +8,2 @@\n-c\n+d\n+e\ndiff --git a/b.py b/b.py\n--- a/b.py\n+++ b/b.py\n@@ -1 +1 @@\n-a\n+b\n"
                   "diff --git a/n.rs b/n.rs\nnew file mode 100644\n--- /dev/null\n+++ b/n.rs\n@@ -0,0 +1,2 @@\n+a\n+b\n")
    assert read == {"a.rs": Change(frozenset({4, 5, 9}), frozenset({8, 9}), frozenset({3, 4})),
                    "n.rs": Change(frozenset(), frozenset({1, 2}))}, read

    # The method is gone and its use is not: the form of both features is asked for, though no line
    # of the reader moved. Red if a removed item's uses are not looked for, or if the cfg of the
    # build script, or the statement of the core it reads, is not its own answer.
    text = FIXTURE[group]
    gone = text.replace("    pub(super) fn read_to_bound(&self) -> bool {\n        note()\n    }\n", "")
    at = line_of(before, group, "    pub(super) fn read_to_bound(&self) -> bool {")
    removed = {group: Change(frozenset({at, at + 1, at + 2}), frozenset(), frozenset({at - 1, at}))}
    report = asked({group: gone}, removed)
    assert taken(report) == [("engine", ("group", "team")), ("engine", ())], report.lines()
    assert report.names == {"read_to_bound"} and not report.open and not report.unread, report.lines()
    # Its words, since a command written out is read as one of this workspace's (prose_feature_gate).
    assert ["bx", "--", "cargo", "clippy", "--manifest-path", "w/Cargo.toml", "-p", "engine", "--features", "group,team",
            "--all-targets", "--", "-D", "warnings"] in [x.split() for x in report.lines()], report.lines()
    # With no leg of the two together the use is said, not passed over.
    few = row_table.legs_text(["engine|hook|group|group::|", "engine|hook|team|reader::|"])
    report = forms(MemoryTree({**FIXTURE, group: gone}), before, removed, few)
    assert [(place.rsplit(":", 1)[0], unknown) for _, place, unknown in report.open] == [(reader, False)], report.lines()
    assert any(x.startswith(f"# NO FORM {reader}:") and "owners" in x for x in report.lines()), report.lines()

    # A private function's name in another module is another function; its body is no interface.
    at = line_of(before, group, "fn note() -> bool {")
    report = asked({group: text.replace("fn note() -> bool {", "fn note() -> u8 {")},
                   {group: Change(frozenset({at}), frozenset({at}))})
    assert report.names == {"note"} and {c.package for c in report.asked} == {"w/engine"} \
        and all(place.startswith(f"{group}:") for place in report.asked.values()), report.lines()
    report = asked({group: text.replace("    true\n", "    false\n")},
                   {group: Change(frozenset({at + 1}), frozenset({at + 1}))})
    assert not report.names and taken(report) == [("engine", ("group",)), ("engine", ())], report.lines()

    # A public function is named in the packages that depend on it, where it is called.
    report = asked({reader: FIXTURE[reader].replace("pub fn read() {}", "pub fn read() -> u8 { 0 }")},
                   {reader: Change(frozenset({1}), frozenset({1}))})
    assert {c.package for c in report.asked} == {"w/engine", "w/app"} \
        and taken(report) == [("app", ()), ("engine", ())], report.lines()

    # So is it in a package of another workspace that builds this one by its path, in its tests too; one that takes
    # nothing of what changed is asked for nothing. Red if the uses stop at the workspace's edge, if a package beyond it is
    # built for a change it cannot see, or if one whose own line changed beside it is asked for its uses alone.
    test = "beyond/tests/it.rs"
    apart = {**FIXTURE, "beyond/Cargo.toml": '[workspace]\n\n[package]\nname = "beyond"\nversion = "0.1.0"\n\n'
                                             '[dependencies]\nengine = { path = "../w/engine" }\n',
             "beyond/Cargo.lock": ('version = 3\n\n[[package]]\nname = "beyond"\nversion = "0.1.0"\ndependencies = [\n "engine",\n]\n\n'
                                   '[[package]]\nname = "core"\nversion = "0.1.0"\n\n'
                                   '[[package]]\nname = "engine"\nversion = "0.1.0"\ndependencies = [\n "core",\n]\n'),
             "beyond/src/lib.rs": "", test: "#[test]\nfn it() {\n    engine::read();\n}\n"}
    of_read = {reader: Change(frozenset({1}), frozenset({1}))}
    typed_read = {reader: FIXTURE[reader].replace("pub fn read() {}", "pub fn read() -> u8 { 0 }")}
    said_note = {reader: FIXTURE[reader].replace("fn note() {}", "fn note() { read() }")}
    of_note = {reader: Change(frozenset({3}), frozenset({3}))}
    of_test = {test: Change(frozenset(), frozenset({2}))}
    for files, moved, want in ((typed_read, of_read, True), (said_note, of_note, False), (typed_read, {**of_read, **of_test}, True)):
        report = forms(MemoryTree({**apart, **files}), MemoryTree(apart), moved, legs)
        assert {form.package for form, _ in report.forms if form.root == "beyond"} == ({"beyond"} if want else set()) \
            and any(c.package == "beyond" for c in report.asked) == want and ("engine", ()) in taken(report), (moved, report.lines())

    # A method of an implemented trait, and an item of a test module, are no names to look for.
    src = Sources(before)
    assert [d.name for d in definitions(src.source("w/core/src/lib.rs"))] == ["Clock"]
    assert [(d.name, d.reach) for d in definitions(src.source(group))] == [
        ("Pump", "crate"), ("turn", "crate"), ("read_to_bound", "crate"), ("note", "")]

    # A comment asks for nothing but the plain build.
    at = line_of(before, group, "    // Whether the last step read to its bound.")
    report = asked({group: text.replace("read to its bound", "read all it may")},
                   {group: Change(frozenset({at}), frozenset({at}))})
    assert not report.asked and taken(report) == [("engine", ())], report.lines()

    # What a leg's environment keeps the build script from setting is answered by that leg, and a
    # build without the default set is spelled so.
    whole = forms(before, None, {reader: Change(frozenset(), frozenset(range(1, 30)))}, legs)
    assert ("engine", ("group", "team")) in taken(whole), whole.lines()
    locked = Form("w", "", "engine", ("@env:ENGINE_LOCKS=off", "team"))
    words = locked.command().split()
    assert words[:6] == ["bx", "--", "env", "ENGINE_LOCKS=off", "cargo", "clippy"] \
        and words[words.index("--features") + 1] == "team", words
    assert " --no-default-features --features lone " in Form("w", "", "engine", ("-default", "lone")).command()
    # Red if a form no lane lints is held to a lint: a red the lanes do not say.
    bare = Form("w", "", "engine", ("team",), lint=False)
    assert bare.cargo() == ["check", "--manifest-path", "w/Cargo.toml", "-p", "engine", "--features", "team",
                            "--all-targets"], bare.cargo()
    # Which workspaces a lane lints: by its manifest, one a loop or a variable names, the directory it enters,
    # or a package's name; a call in a comment, or of another subcommand, lints nothing. Red if one is missed.
    homes = {r: f'[workspace]\n\n[package]\nname = "{n}"\nversion = "0.1.0"\n' for r, n in
             (("a", "pa"), ("b", "pb"), ("c", "pc"), ("d", "pd"), ("e", "pe"), ("f", "pf"))}
    lock = 'version = 3\n\n[[package]]\nname = "{}"\nversion = "0.1.0"\n'
    trees = {f"{r}/Cargo.toml": text for r, text in homes.items()} | {f"{r}/Cargo.lock": lock.format(f"p{r}") for r in homes}
    said = ("home=\"$repo_root/b\"\no() {\n    true\n}\nl() {\n    cargo clippy --manifest-path a/Cargo.toml -- -D warnings\n"
            "    cargo clippy --manifest-path \"$home/Cargo.toml\"\n    (cd c && cargo clippy --workspace)\n"
            "    cargo clippy -p pd\n    cargo test --manifest-path e/Cargo.toml\n"
            "    # cargo clippy --manifest-path f/Cargo.toml\n}\n")
    asked_of = MemoryTree({**trees, "scripts/x.sh": said, "docs/y.sh": "cargo clippy --manifest-path f/Cargo.toml\n"})
    lints = linted(asked_of, lane_graph.workspaces(asked_of))
    assert lints == {"a", "b", "c", "d"}, lints
    trees |= {f"{r}/src/lib.rs": "pub fn f() {}\n" for r in homes}
    pe = row_table.legs_text(["pe|hook|x||"])
    built = MemoryTree({**trees, "scripts/x.sh": said, row_table.LEGS_TABLE: pe})
    for some in (every_form(built), [f for _, f, _ in forms(built, None, {
            f"{r}/src/lib.rs": Change(frozenset(), frozenset({1})) for r in homes}, pe).part()]):
        # Red if the forms of the tier, or a landing's, are held to a lint no lane asks for, or spared one.
        assert {(f.root, f.verb) for f in some} == {(r, "clippy" if r in lints else "check") for r in homes}, some
    assert ("x",) in {f.tokens for f in every_form(built)}
    # Red if a unit named by a digest is not told by the command it builds, or a name the tree has no unit of by some command.
    for form in every_form(built):
        assert command_of(built, form.unit_id()) == [form.command()], form
    rows = ["pe|hook|-default,@env:WZ_A=1,x|t::|", "pe|lane|@env:WZ_A=1,-default,x||", "pe|hook|x|t::|"]
    legs_tree = MemoryTree({**trees, row_table.LEGS_TABLE: row_table.legs_text(rows)})
    names = list(row_table.legs_by_part(row_table.legs(row_table.parse(row_table.legs_text(rows)))))
    told = [command_of(legs_tree, f"C1bnl:{name}") for name in names]
    of_pe, with_x = ["test", "--manifest-path", "crates/Cargo.toml", "-p", "pe"], ["--features", "x"]
    assert [t[0].split() for t in told] == [["bx", "--", "env", "WZ_A=1", "cargo", *of_pe, "--no-default-features", *with_x],
                                            ["bx", "--", "cargo", *of_pe, *with_x]], told
    assert [line.rpartition(": ")[2] for line in told[0][1:]] == ["every test", "t::"], told
    assert not any(command_of(legs_tree, gone) for gone in ("C1bnl:pe.000000000000", "form:pe.00000000", "form:gone.00000000", "C0"))
    # Red if a tree whose lints were not read asks less than a lane does.
    unlinted = MemoryTree(trees)
    assert linted(unlinted, lane_graph.workspaces(unlinted)) == set(homes)
    ours = GitTree(Path(__file__).resolve().parents[2], "HEAD")
    # Red if a script of this tree says its lint in a way the reader does not follow: it then answers every workspace,
    # and with them one put beside this tree's that no script can name.
    none = {"none/Cargo.toml": homes["a"].replace("pa", "of-no-lane"), "none/Cargo.lock": lock.format("of-no-lane")}
    lints = linted(ours, {**lane_graph.workspaces(ours), **lane_graph.workspaces(MemoryTree(none))})
    assert {"", "crates/wz-fuzz", "deploy/host-slot-node"} <= lints and "none" not in lints, lints
    # Red if a build script of this tree that states a cfg, or a word another reads, is one no form can be asked of. The
    # session core's was, from 2026-12-17 to 2026-12-25: 196 conditions of one landing were UNKNOWN, and it broke a form
    # no one compiled.
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        sources, asked_of, refused = Sources(ours), 0, []
        scripts = Scripts(ours, sources, Path(work), frozenset({"unix"}), "host")
        scripted = {d: lane_graph.read_toml(ours.text(f"{d}/Cargo.toml") or "")
                    for d in {p.dirs[0] for ws in lane_graph.workspaces(ours).values() for p in ws.packages.values()
                              if p.member and len(p.dirs) == 1} if f"{d}/build.rs" in ours.entries}
        for d, manifest in sorted(scripted.items()):
            links = manifest["package"].get("links")
            if re.search(r'"cargo::?rustc-cfg=', ours.text(f"{d}/build.rs") or "") \
                    or links and any(scripts.reads_word(other, word_of(links)) for other in scripted if other != d):
                asked_of += 1
                try:
                    scripts.build(d, bool(manifest.get("build-dependencies")))
                except Unread as err:
                    refused.append(f"{d}/build.rs: {err}")
    assert asked_of > 5 and not refused, (asked_of, refused)
    # Red if one that sets a cfg refuses the plain build of its package, or a configuration Layer C1bf builds: the access
    # point's was told of a feature no manifest has, and answered no form that asked a dependency's.
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        spaces, asked_of = lane_graph.workspaces(ours), 0
        scripts = Scripts(ours, Sources(ours), Path(work), frozenset(rustc("--print", "cfg").split("\n")) - {""}, "host")
        readers = {root: Reader(ours, space, scripts) for root, space in spaces.items()}
        for form in every_form(ours):
            d = spaces[form.root].packages[form.key].dirs[0]
            if f"{d}/build.rs" in ours.entries and not form.run and (form.label or not form.tokens) and scripts.sets_cfg(d):
                asked_of += 1
                try:
                    readers[form.root].script(form, form.key)
                except Unread as err:
                    refused.append(f"{d}/build.rs in {held_by(form)}: {err}")
    assert asked_of > 20 and not refused, (asked_of, refused)
    # Red if a package comes to read a stand-in, or stops: its configurations are then built without it, or beside one.
    from no_allocator_link_gate import ZEPHYR_BUILD_VALUES  # noqa: PLC0415
    quoted = re.compile(rf'(?m)^(?!\s*//).*"({"|".join(name for name, _ in ZEPHYR_BUILD_VALUES)})"')
    members = {p.dirs[0]: p.name for p in lane_graph.workspaces(ours)[""].packages.values() if p.member and len(p.dirs) == 1}
    read_by: dict[str, set[str]] = {}
    for d, name in members.items():
        for path in ours.under(d):
            if path.endswith(".rs"):
                for value in quoted.findall(ours.text(path) or ""):
                    read_by.setdefault(name, set()).add(value)
    assert read_by == {name: set(values) for name, values in VALUE_READERS.items()}, read_by

    # The configurations Layer C1bf clippies, of the workspace it reads, which is the root's. Red if a set, a member's
    # every feature or a library alone is no form, if one that builds the library alone answers for a test, if a landing
    # does not ask for those of a package it changes, or if a manifest that states no set that reads is passed over.
    sets_of = ('\n[lib]\ncrate-type = ["cdylib"]\n\n[package.metadata.wz-docs]\nfeature-sets = [\n'
               '    { name = "most", except = ["lone"] },\n    { name = "image", except = ["std"], clippy-targets = ["--lib"] },\n]\n')
    at_root = {**{path.removeprefix("w/"): text for path, text in FIXTURE.items()}, row_table.LEGS_TABLE: legs}
    at_root["engine/Cargo.toml"] += sets_of
    rooted = MemoryTree(at_root)

    def largest_of(tree: MemoryTree) -> dict[tuple[str, str], str]:
        return {(f.package, f.label): " ".join(f.cargo()[f.cargo().index("-p") + 2:]) for f in every_form(tree) if f.label}

    assert largest_of(rooted) == {
        ("core", "all"): "--all-targets --all-features -- -D warnings", ("tool", "all"): "--all-targets --all-features -- -D warnings",
        ("engine", "most"): "--all-targets --no-default-features --features=default,std,group,team,spare -- -D warnings",
        ("engine", "image"): "--lib --no-default-features --features=group,team,spare,lone -- -D warnings",
        ("engine", "library"): "--lib -- -D warnings"}, largest_of(rooted)
    at_reader = "engine/src/reader.rs"
    test_line = len(at_root[at_reader].split("\n"))
    grown = MemoryTree({**at_root, at_reader: at_root[at_reader] + '#[cfg(all(test, feature = "spare", feature = "lone"))]\nfn t() {}\n'})
    both = at_root[at_reader].split("\n").index("fn both() {}") + 1
    root_legs = row_table.legs_text(["engine|hook|group||"])
    report = forms(grown, rooted, {at_reader: Change(frozenset(), frozenset({both, test_line + 1}))}, root_legs)
    first = [(f.package, f.label or f.tokens) for f, _ in report.forms][:4]
    assert first == [("engine", "image"), ("engine", ()), ("engine", "most"), ("engine", "library")], report.lines()
    # `both` compiles in the image alone, and its test in none that is asked: the image builds no test.
    assert [place for _, place, _ in report.open] == [f"{at_reader}:{test_line + 1}"], report.lines()
    assert any("Layer C1bf's engine image" in x for x in report.lines()), report.lines()
    # A package that changed and is built over another that did meets it in its own build with the most of both on, which is
    # asked for ahead. Red if it waits behind the places that moved, as that of a dependent nobody changed does not.
    note = Change(frozenset({3}), frozenset({3}))
    report = forms(rooted, rooted, {"core/src/lib.rs": Change(frozenset({1}), frozenset({1})), at_reader: note}, root_legs)
    ahead = [(f.package, f.label) for f, _ in report.forms[report.led + report.wide:][:report.ahead]]
    assert ahead == [("engine", "most")] and report.above == 1, report.lines()
    holed = MemoryTree({**at_root, "engine/Cargo.toml": at_root["engine/Cargo.toml"].replace('["lone"]', '["lone", "group"]')
                        .replace('["std"]', '["std", "group"]')})
    assert largest_of(holed)[("engine", "all")] == "--all-targets --all-features -- -D warnings"
    each = next(f for f in every_form(holed) if f.package == "engine" and f.label)
    assert set(each.features) == {"default", "std", "group", "team", "spare", "lone"} and not each.default, each
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        spaces = lane_graph.workspaces(before)
        key = spaces["w"].find("engine")[0]
        reading = Reader(before, spaces["w"], Scripts(before, Sources(before), Path(work), frozenset({"unix"}), "host"))
        said = {tokens: reading.script(Form("w", key, "engine", tokens), key)[0]
                for tokens in ((), ("team",), ("@env:ENGINE_LOCKS=off", "team"))}
    assert said == {(): frozenset(), ("team",): frozenset({"owners"}),
                    ("@env:ENGINE_LOCKS=off", "team"): frozenset()}, said
    # Of another tree with the same scripts nothing is compiled or run again; a feature runs both again, and a text of the
    # one script compiles and runs that one. Red if a script is told by less than it was compiled from and given.
    def told_once(tree: MemoryTree, tokens: tuple[str, ...]) -> frozenset[str]:
        with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
            space = lane_graph.workspaces(tree)["w"]
            key = space.find("engine")[0]
            reading = Reader(tree, space, Scripts(tree, Sources(tree), Path(work), frozenset({"unix"}), "host"))
            return reading.script(Form("w", key, "engine", tokens), key)[0]

    other = MemoryTree({**FIXTURE, "w/engine/src/said.rs": FIXTURE["w/engine/src/said.rs"].replace("is_some", "is_none")})
    counted = []
    with asked_once() as programs:
        for tree, tokens in ((before, ("team",)), (MemoryTree({**FIXTURE, "w/x.txt": ""}), ("team",)), (before, ()), (other, ("team",))):
            counted.append((told_once(tree, tokens), len(list(programs.at.iterdir())), len(programs.said)))
    owned = frozenset({"owners"})
    assert counted == [(owned, 2, 2), (owned, 2, 2), (frozenset(), 2, 4), (frozenset(), 3, 5)], counted
    # An optional dependency another package of the build asks for states nothing to this one's
    # script, though a `?` item of this one's names it.
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        weak = MemoryTree({**FIXTURE,
                           "w/engine/Cargo.toml": (FIXTURE["w/engine/Cargo.toml"]
                                                   .replace('core = { path = "../core" }',
                                                            'core = { path = "../core", optional = true }\n'
                                                            'app = { path = "../app" }')
                                                   .replace('team = ["core/waits"]',
                                                            'team = ["core?/waits"]\nown = ["dep:core"]')),
                           "w/app/Cargo.toml": FIXTURE["w/app/Cargo.toml"].replace(
                               'engine = { path = "../engine" }', 'core = { path = "../core", features = ["waits"] }'),
                           "w/Cargo.lock": (FIXTURE["w/Cargo.lock"]
                                            .replace(' "core",\n', ' "app",\n "core",\n')
                                            .replace(' "engine",\n', ' "core",\n'))})
        space = lane_graph.workspaces(weak)["w"]
        key = space.find("engine")[0]
        reading = Reader(weak, space, Scripts(weak, Sources(weak), Path(work), frozenset({"unix"}), "host"))
        said = {tokens: reading.script(Form("w", key, "engine", tokens), key)[0] for tokens in (("team",), ("own", "team"))}
        assert space.find("core")[0] in reading.sets(Form("w", key, "engine", ("team",)))
    assert said == {("team",): frozenset(), ("own", "team"): frozenset({"owners"})}, said
    # A dependency whose script is not read leaves the cfgs of a script that reads its word unknown, and those of one
    # that names no word of it known. Red if the first is taken as read, or the second as unknown.
    core_apart = {"w/core/Cargo.toml": FIXTURE["w/core/Cargo.toml"].replace("[features]", '[build-dependencies]\ncc = "1"\n\n[features]'),
                  "w/core/build.rs": FIXTURE["w/core/build.rs"].replace("fn main() {\n", "fn main() {\n    cc::Build::new();\n")}
    engine_script = FIXTURE["w/engine/build.rs"]
    for script, want in ((engine_script, None), (engine_script.replace('"DEP_CORE_WAITS"', 'format!("DEP_{}", "CORE_WAITS")'), None),
                         (engine_script.replace('"DEP_CORE_WAITS"', '"DEP_COREX_WAITS"') + "    // DEP_<LINKS>_<KEY>\n", frozenset())):
        with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
            unsaid = MemoryTree({**FIXTURE, **core_apart, "w/engine/build.rs": script})
            space = lane_graph.workspaces(unsaid)["w"]
            key = space.find("engine")[0]
            reading = Reader(unsaid, space, Scripts(unsaid, Sources(unsaid), Path(work), frozenset({"unix"}), "host"))
            try:
                got_cfgs = reading.script(Form("w", key, "engine", ("team",)), key)[0]
            except Unread as err:
                assert "a statement of w/core is not read" in str(err), err
                got_cfgs = None
        assert got_cfgs == want, (script, got_cfgs)
    # The pair no leg builds is said of the whole file.
    assert any("NO FORM" in x and "lone" in x and "spare" in x for x in whole.lines()), whole.lines()

    # The landing that broke, in small. An import was put under a feature while a reader under none
    # stood beside it: each line the change wrote compiles in every form that holds the feature, and the
    # build without it is the one that breaks. Red if a line taken out of a form does not ask for it.
    lib, step = "w/engine/src/lib.rs", "w/engine/src/step.rs"
    std, free = ("kv", "feature", "std"), ("not", (("kv", "feature", "std"),))
    bare = ("engine", ("-default", "lone"))
    use, reads = "use core::Clock;\n", "\nfn reads(_: Clock) {}\n"

    def step_of(was: str, now: str, change: Change, more: dict[str, str] | None = None, rows: str = legs) -> Report:
        files = {**FIXTURE, lib: FIXTURE[lib] + "mod step;\n", **(more or {})}
        return forms(MemoryTree({**files, step: now}), MemoryTree({**files, step: was}), {step: change}, rows)

    def trees_of(report: Report) -> set[frozenset[tuple]]:
        return {c.trees for c in report.asked}

    under = '#[cfg(feature = "std")]\n'
    report = step_of(use + reads, under + use + reads, Change(frozenset(), frozenset({1})))
    assert taken(report) == [("engine", ()), bare] and not report.open, report.lines()
    # The line of the attribute itself stands under nothing.
    assert trees_of(report) == {frozenset(), frozenset({std}), frozenset({free})}, report.lines()
    assert (report.led, report.switched, report.apart) == (1, 1, 0) \
        and report.lines()[0].endswith(", the first 1 for the lines it touches, the next 1 for the features it switches"), report.lines()
    # A form that holds a line and leaves the feature out too is the feature's as well. Red if the side is asked for again.
    two = row_table.legs_text(["engine|hook|-default,spare||", "engine|hook|-default,lone||"])
    more = "".join(f'\n#[cfg(feature = "{name}")]\nfn {name}() {{}}\n' for name in ("lone", "spare"))
    report = step_of(use + reads, under + use + reads + more, Change(frozenset(), frozenset({1, 7, 10})), None, two)
    assert (report.led, report.switched) == (3, 0) and len(report.forms) == 3, report.lines()
    # A cfg taken away asks for its feature while another place names it still.
    report = step_of(under + "fn a() {}\n" + under + "fn b() {}\n", under + "fn b() {}\n", Change(frozenset({1, 2}), frozenset()))
    assert (report.led, report.switched) == (0, 2) and bare in taken(report), report.lines()
    # A predicate taken off puts the line into the forms that did not hold it.
    report = step_of(under + use + reads, use + reads, Change(frozenset({1}), frozenset(), frozenset({0, 1})))
    assert taken(report) == [bare, ("engine", ())] and frozenset({free}) in trees_of(report), report.lines()
    assert (report.led, report.apart) == (1, 0), report.lines()
    # One changed for another asks for both sides, and the side no leg builds is said.
    spare = ("kv", "feature", "spare")
    report = step_of(under + use, under.replace("std", "spare") + use, Change(frozenset({1}), frozenset({1})))
    assert {frozenset({std, ("not", (spare,))}), frozenset({spare, free})} <= trees_of(report), report.lines()
    assert [c.trees for c, _, _ in report.open] == [frozenset({spare, free})], report.lines()
    # A line that is gone asks for the forms it stood in, whatever is left beside it.
    on_group = '#[cfg(feature = "group")]\n'
    report = step_of(on_group + use + reads, reads[1:], Change(frozenset({1, 2, 3}), frozenset(), frozenset({0, 1})))
    assert taken(report) == [("engine", ()), ("engine", ("group",))] and not report.apart, report.lines()

    # A dependency's item under one feature and its use under the user's own, which turns that one on: a landing wrote
    # both, compiled wherever both or neither held, and broke where some other feature of the user turned the
    # dependency's on. Red if that form is not asked for first, or is where the change wrote neither side.
    core_lib, manifest = "w/core/src/lib.rs", "w/engine/Cargo.toml"
    item = '\npub struct Order {\n    #[cfg(feature = "waits")]\n    pub node: u8,\n}\n'
    maker = ('\npub fn order(_node: u8) -> core::Order {\n    core::Order {\n        #[cfg(feature = "asks")]\n'
             "        node: _node,\n    }\n}\n")
    was = {**FIXTURE, manifest: FIXTURE[manifest] + 'asks = []\ngate = ["core/waits"]\n'}
    now = {**was, manifest: FIXTURE[manifest] + 'asks = ["core/waits"]\ngate = ["core/waits"]\n',
           core_lib: FIXTURE[core_lib] + item, reader: FIXTURE[reader] + maker}
    both = {path: Change(frozenset(), frozenset(range(FIXTURE[path].count("\n") + 1, now[path].count("\n") + 1)))
            for path in (core_lib, reader)}
    doors = row_table.legs_text(["engine|hook|asks||", "engine|hook|gate||", "engine|hook|spare||"])
    report = forms(MemoryTree(now), MemoryTree(was), both, doors)

    def pairs(report: Report) -> list[str]:
        return [" and ".join(sorted(map(surface.render, trees))) for trees in trees_of(report) if OF_ANOTHER in repr(trees)]

    gate = ("engine", ("gate",))
    assert pairs(report) == [f'{OF_ANOTHER} = "core 0.1.0/waits" and not(feature = "asks")'], pairs(report)
    assert gate in taken(report)[:report.led + report.switched] and not report.open, report.lines()
    # The same with the manifest as it stood: the cfgs the change wrote name both sides.
    report = forms(MemoryTree(now), MemoryTree({**was, manifest: now[manifest]}), both, doors)
    assert gate in taken(report)[:report.led + report.switched], report.lines()
    # The dependency's item stood already, and the change turned it on by the user's own feature.
    report = forms(MemoryTree(now), MemoryTree({**was, core_lib: now[core_lib]}), {reader: both[reader]}, doors)
    assert pairs(report) and gate in taken(report)[:report.led + report.switched], report.lines()
    # One side written alone, a line that turned the dependency's on before, and a feature no source names, ask for no
    # such form.
    for what, before_it, after_it, moved in (
            ("another item of the line", now, {**now, manifest: now[manifest].replace("asks = [", 'asks = ["spare", ')}, {}),
            ("the dependency's side alone", {**now, core_lib: FIXTURE[core_lib]}, now, {core_lib: both[core_lib]}),
            ("a feature no cfg names", was, {**was, manifest: now[manifest]}, {})):
        report = forms(MemoryTree(after_it), MemoryTree(before_it), moved, doors)
        assert not pairs(report), (what, report.lines())
    # A landing of manifests alone asks for the build of what it changed. Red if one with no source asks for nothing.
    assert taken(report) == [("engine", ())], report.lines()
    # A cfg is read where the compiler reads one. Red if a comment names a feature, or a line beside the change does.
    text = '// feature = "said"\n#[cfg(all(\n    feature = "a",\n    feature = "b"))]\nfn f() {}\n'
    assert cfg_features(surface.source(text, PurePosixPath("a.rs")), frozenset({1, 3})) == {"a"}

    # The use that breaks may stand elsewhere, under predicates of its own: it is asked for in the
    # forms the item was taken out of. A use under the same predicate as the item is in none of them.
    # Red if the uses are asked for as they stand, which a form that holds both features answers.
    use_it = "\n#[cfg(feature = \"spare\")]\nfn far() {\n    super::step::near();\n}\n"
    near = "pub(super) fn near() {}\n"
    alone = row_table.legs_text(["engine|hook|spare||", "engine|hook|-default,spare||", "engine|hook|-default,lone||"])
    report = step_of(near, under + near, Change(frozenset(), frozenset({1})), {reader: FIXTURE[reader] + use_it}, alone)
    assert frozenset({spare, free}) in trees_of(report) and ("engine", ("-default", "spare")) in taken(report), report.lines()
    held_too = use_it.replace('feature = "spare"', 'all(feature = "spare", feature = "std")')
    report = step_of(near, under + near, Change(frozenset(), frozenset({1})), {reader: FIXTURE[reader] + held_too}, alone)
    # The one use under `spare` leaves the item without one in the builds of `std` that leave `spare` off.
    alone_in_std = frozenset({std, ("not", (("all", (spare, std)),))})
    assert trees_of(report) == {frozenset(), frozenset({std}), frozenset({free}), alone_in_std} and not report.open, report.lines()

    # A side left off. Each case is a landing whose every changed line compiled in the forms taken, and
    # which broke in a form that holds one side of a name, or of a function, and leaves the other off:
    # red if the line alone is asked for, since the plain build answers each.
    def turned(was: str, now: str, more: dict[str, str] | None = None) -> Report:
        rows = difflib.SequenceMatcher(None, was.split("\n"), now.split("\n"), False).get_opcodes()
        old = frozenset(n + 1 for tag, a, b, _, _ in rows if tag != "equal" for n in range(a, b))
        new = frozenset(n + 1 for tag, _, _, a, b in rows if tag != "equal" for n in range(a, b))
        return step_of(was, now, Change(old, new), more)

    walk = '\n#[cfg(feature = "std")]\nfn walk() {\n    super::step::next_token();\n}\n'
    field_of = "pub(super) struct Facts {{\n    hat: bool,\n    row: u8,\n}}\n\npub(super) fn row(f: &Facts) -> u8 {{\n    {}\n}}\n"
    hat = '\n#[cfg(feature = "std")]\nfn hat(f: &super::step::Facts) -> bool {\n    f.hat\n}\n'
    counted = "\nfn counts() {\n    waits();\n}\n"
    for what, was, now, more in (
            # Two functions of a lexer, used by the rows' reader alone, which a build may leave out.
            ("an item whose uses are all off", "", "pub(super) fn next_token() {}\n", {reader: FIXTURE[reader] + walk}),
            # An import kept while the last use of it that every build held went.
            ("an import whose uses are all off", use + under + "fn some(_: Clock) {}\n" + reads,
             use + under + "fn some(_: Clock) {}\n", None),
            ("an import added for a use some builds hold", "", use + under + "fn some(_: Clock) {}\n", None),
            # A field left when the one read of it that every build held went.
            ("a field whose reads are all off", field_of.format("f.row + u8::from(f.hat)"), field_of.format("f.row"),
             {reader: FIXTURE[reader] + hat}),
            # A use every build holds of an item some leave out.
            ("a use whose item is off", under + "fn waits() {}\n", under + "fn waits() {}\n" + counted, None),
            ("a use whose import is off", under + use, under + use + reads, None)):
        report = turned(was, now, more)
        assert bare in taken(report) and not report.open, (what, report.lines())
        assert any(none_of(frozenset({std})) in trees for trees in trees_of(report)), (what, report.lines())
    # A parameter put under more than the argument one caller hands it: the lines the change wrote compile
    # wherever they stand, and the call stands in another source. Red if a call is not read against
    # what it calls, or if a part of another list within either is taken for one of its own.
    takes = "pub(super) fn sink(\n    {}\n    row: u8,\n    many: (u8, u8),\n) {{\n}}\n"
    of_spare, of_either = '#[cfg(feature = "spare")]', '#[cfg(any(feature = "spare", feature = "lone"))]'
    hands = ('\n#[cfg(feature = "lone")]\nfn waiting() {{\n    super::step::sink::<>(\n        {}\n        0,\n'
             "        pair(\n            {}\n            1,\n            2,\n        ),\n    );\n}}\n")
    lone, either = ("kv", "feature", "lone"), ("any", (spare, ("kv", "feature", "lone")))
    report = turned(takes.format(of_spare), takes.format(of_either), {reader: FIXTURE[reader] + hands.format(of_spare, "")})
    assert frozenset({lone, either, ("not", (spare,))}) in trees_of(report) and bare in taken(report), report.lines()
    # The same of the call, whose name is on no line the change wrote.
    call = "pub(super) fn sink(\n    {}\n    row: u8,\n    many: (u8, u8),\n) {{\n}}\n".format(of_either)
    report = turned(call + hands.format(of_either, "").replace("super::step::", ""),
                    call + hands.format(of_spare, "").replace("super::step::", ""))
    assert frozenset({lone, either, ("not", (spare,))}) in trees_of(report), report.lines()
    # An argument put under more than its parameter; and a call as uneven before the change as after it.
    report = turned(takes.format(of_either), takes.format(of_spare), {reader: FIXTURE[reader] + hands.format(of_either, "")})
    assert frozenset({lone, either, ("not", (spare,))}) in trees_of(report), report.lines()
    report = turned(takes.format(of_either), takes.format(of_either).replace("row: u8", "row: u16"),
                    {reader: FIXTURE[reader] + hands.format(of_spare, "")})
    assert not any({lone, either} <= trees for trees in trees_of(report)), report.lines()
    # A call that agrees asks for nothing, nor does one whose inner call has a part of its own.
    # A second function of the name takes other parts: the call is the first one's.
    for inner, beside in (("", ""), ('#[cfg(feature = "std")]', ""), ("", "\nmod other {\n    fn sink(row: u8) {}\n}\n")):
        report = turned(takes.format(of_spare), takes.format(of_either) + beside,
                        {reader: FIXTURE[reader] + hands.format(of_either, inner)})
        assert not any({lone, either} <= trees or {lone, std} <= trees for trees in trees_of(report)), report.lines()

    # What a build always holds the other side of asks for nothing, and neither does what another
    # package may read, or what stood so before the change.
    for what, was, now, more in (
            ("an item every build reads", "", "fn near() {}\n\nfn far() {\n    near();\n}\n", None),
            ("a public item", "", "pub fn next_token() {}\n", {reader: FIXTURE[reader] + walk})):
        report = turned(was, now, more)
        assert not any(free in trees for trees in trees_of(report)) and taken(report) == [("engine", ())], (what, report.lines())
    # The line of the cfg is left out of the change: it asks for both sides of its feature by itself.
    stood = "pub(super) fn next_token() {}\n"
    report = step_of(stood, stood + "\n" + under + "fn again() {\n    next_token();\n}\n", Change(frozenset(), frozenset({4, 5, 6})),
                     {reader: FIXTURE[reader] + walk})
    assert not any(free in trees for trees in trees_of(report)) and taken(report) == [("engine", ())], report.lines()

    # An arm of a match one build leaves out: the function reads otherwise there, and no form of the
    # changed package leaves it out, only one of a package that depends on it. Red if the arm is asked
    # for on alone, or if the forms of the dependents are not asked.
    core = "w/core/src/lib.rs"
    arm = ("\nfn body(on: bool) -> u8 {\n    match on {\n        true => 1,\n"
           '        #[cfg(not(feature = "waits"))]\n        false => 0,\n    }\n}\n')
    changed_core = {core: Change(frozenset(), frozenset(range(7, 16)))}
    report = asked({core: FIXTURE[core] + arm}, changed_core)
    waits = ("kv", "feature", "waits")
    assert frozenset({waits}) in trees_of(report) and not report.open, report.lines()
    assert taken(report) == [("core", ()), ("engine", ("team",))], report.lines()
    # The line a function starts on is a line of the function: its type changed, its arms were not.
    typed = {k: v.replace("fn body(on: bool)", "pub(crate) fn body(on: bool)") for k, v in {core: FIXTURE[core] + arm}.items()}
    report = forms(MemoryTree({**FIXTURE, **typed}), MemoryTree({**FIXTURE, core: FIXTURE[core] + arm}),
                   {core: Change(frozenset({8}), frozenset({8}))}, legs)
    assert ("engine", ("team",)) in taken(report), report.lines()
    # The forms of the dependents are asked for what the package's own leave open, and for no more.
    report = asked({core: FIXTURE[core] + "\nfn far() {}\n"}, {core: Change(frozenset(), frozenset({7, 8}))})
    assert taken(report) == [("core", ())] and report.tried == 1, report.lines()

    # A line is the same place when it is indented or its attribute stands on it, and a line moved
    # past the lines between two edits is not looked for: it is one gone and one new.
    def shift_of(was: str, now: str, change: Change) -> Moved:
        return moved_places(surface.source(was, PurePosixPath("a.rs")), surface.source(now, PurePosixPath("a.rs")), change)

    for now, change in (('fn a() {\n    #[cfg(feature = "std")]\n    {\n        b();\n    }\n}\n',
                         Change(frozenset({2}), frozenset({2, 3, 4, 5}))),
                        ('fn a() {\n    #[cfg(feature = "std")] b();\n}\n', Change(frozenset({2}), frozenset({2})))):
        shift = shift_of("fn a() {\n    b();\n}\n", now, change)
        assert set(shift.asks) == {frozenset({free})} and shift.lost == {free: {2}}, (now, shift)
    assert not shift_of("fn a() {\n    b();\n}\n", "fn a() {\n    c();\n    b();\n}\n",
                        Change(frozenset(), frozenset({2}))).asks
    assert none_of(frozenset({free})) == std and none_of(frozenset({std, spare})) == ("not", (("all", (spare, std)),))
    bound = "use a::{b::C, d as E, self};\npub(crate) use f::g;\npub use h::*;\n"
    assert [(d.name, d.reach, d.first) for d in imports(surface.source(bound, PurePosixPath("a.rs")))] \
        == [("C", "", 1), ("E", "", 1), ("g", "crate", 2)]

    # What no build holds is asked of none: predicates that exclude each other, and a feature off
    # beside one that turns it on.
    assert possible(frozenset({spare, free}), frozenset()) and not possible(frozenset({std, free}), frozenset())
    assert not possible(frozenset({spare, free}), frozenset({("spare", "std")}))
    assert ("team", "std") in implications(
        MemoryTree({"e/Cargo.toml": '[features]\nstd = []\nmid = ["std"]\nteam = ["core/waits", "mid"]\n'}), "e")

    # A build script that needs more than rustc leaves its cfgs unknown, and says so; one that keeps what needs its
    # build dependencies apart is read, and one that keeps a cfg apart with it is not. Red if the first or the last
    # passes for a script that sets no cfg: a change is then asked for none of the forms it breaks in.
    tool = "w/tool/src/lib.rs"

    def of_script(script: str) -> tuple[list[tuple[str, bool]], dict[str, str], list]:
        at = {**FIXTURE, "w/tool/build.rs": script}
        got = forms(MemoryTree(at), None, {tool: Change(frozenset(), frozenset({2, 4}))}, legs)
        return [(place, unknown) for _, place, unknown in got.open], got.unread, taken(got)

    left_open, unread_as, chosen = of_script(FIXTURE["w/tool/build.rs"])
    assert left_open == [(f"{tool}:2", True)] and "without its build dependencies" in unread_as["w/tool"], unread_as
    # Red if what is unknown is a word alone: each form that may hold the cfg is asked for, one that cannot is not, and
    # one that a known condition already took is asked for once.
    assert chosen == [("tool", ()), ("tool", ("x",))], chosen
    marked = FIXTURE["w/tool/build.rs"].replace("    cc::", f"    #[cfg(not({SCRIPT_ALONE}))]\n    cc::")
    left_open, unread_as, chosen = of_script(marked)
    assert (left_open, unread_as) == ([], {}) and ("tool", ("x",)) in chosen, (left_open, unread_as, chosen)
    # One that states nothing of a form is no hole, whatever it needs; a cfg it does not set is off.
    left_open, unread_as, _ = of_script("fn main() {\n    cc::Build::new();\n}\n")
    assert (left_open, unread_as) == ([(f"{tool}:2", False)], {}), (left_open, unread_as)
    # Its package's manifest is where a script of cargo's finds it.
    left_open, unread_as, _ = of_script('fn main() {\n    let at = std::env::var("CARGO_MANIFEST_DIR").unwrap() + "/Cargo.toml";\n'
                                        '    if std::fs::read_to_string(at).unwrap().contains("tool") {\n'
                                        '        println!("cargo:rustc-cfg=made");\n    }\n}\n')
    assert (left_open, unread_as) == ([], {}), (left_open, unread_as)
    # Nor is a file it takes in as text, on which its compile fails alone.
    left_open, unread_as, _ = of_script('const SAID: &str = include_str!("src/lib.rs");\n\nfn main() {\n'
                                        '    if SAID.contains("plain") {\n        println!("cargo:rustc-cfg=made");\n    }\n}\n')
    assert (left_open, unread_as) == ([], {}), (left_open, unread_as)
    for word in ("rustc-cfg=late", "waits=1", ":metadata=waits=1"):
        hidden = marked + f'#[cfg(not({SCRIPT_ALONE}))]\nfn late() {{\n    println!("cargo:{word}");\n}}\n'
        left_open, unread_as, _ = of_script(hidden)
        assert left_open == [(f"{tool}:2", True)] and "states a cfg" in unread_as["w/tool"], (word, unread_as)
    assert not STATES.search('"cargo:rerun-if-changed=a" "cargo:rustc-env=A=1" "cargo::rustc-check-cfg=cfg(a)" "cargo:warning=a"')

    # One that sets no cfg leaves none unknown, though it cannot be asked: what it states is another script's to miss.
    left_open, unread_as, _ = of_script('fn main() {\n    println!("cargo:include=x");\n    cc::Build::new();\n}\n')
    assert (left_open, unread_as) == ([(f"{tool}:2", False)], {}), (left_open, unread_as)
    # A script is told the features cargo tells it: those of the manifest, and one an optional dependency implies. An item
    # that names a dependency names no feature. Red if it is told of more: this one refuses a form then, as cargo's own
    # users do, and every cfg it sets goes unknown.
    strict = ('fn main() {\n    println!("cargo:rustc-check-cfg=cfg(made)");\n    for (name, _) in std::env::vars() {\n'
              '        if let Some(f) = name.strip_prefix("CARGO_FEATURE_") {\n            assert!(["X", "APP"].contains(&f), "{name}");\n'
              '            if f == "APP" {\n                println!("cargo:rustc-cfg=made");\n            }\n        }\n    }\n}\n')
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        told = MemoryTree({**FIXTURE, "w/tool/build.rs": strict, "w/tool/Cargo.toml": (
            '[package]\nname = "tool"\nversion = "0.1.0"\n\n[dependencies]\nengine = { path = "../engine" }\n'
            'app = { path = "../app", optional = true }\n\n[features]\nx = ["engine/team", "app/none"]\n'),
            "w/Cargo.lock": FIXTURE["w/Cargo.lock"] + 'dependencies = [\n "app",\n "engine",\n]\n'})
        space = lane_graph.workspaces(told)["w"]
        key = space.find("tool")[0]
        reading = Reader(told, space, Scripts(told, Sources(told), Path(work), frozenset({"unix"}), "host"))
        x_on = Form("w", key, "tool", ("x",))
        assert {"x", "engine", "app"} <= (reading.sets(x_on)[key] or set()), reading.sets(x_on)
        assert (reading.script(Form("w", key, "tool", ()), key)[0], reading.script(x_on, key)[0]) == (frozenset(), {"made"})

    # What a landing broke and nobody was told of for six hours: a changed call stood under a feature and a cfg a build
    # script sets, in a form taken for that line alone, and more forms than the cut were taken for the sides of the cfgs
    # beside it. Here a function under as many cfgs changes with a line one leg of the two compiles, and another under a
    # cfg whose script cannot be asked. Red if a changed line some form holds is in none up to the cut, or if a form that
    # may hold one stands past it.
    names = [f"n{n}" for n in range(LAND_FIRST + 6)]
    many_cfgs = "pub fn many() {\n    let _ = 1;\n" + "".join(f'    #[cfg(feature = "{n}")]\n    let _ = 2;\n' for n in names) + "}\n"
    wide_lib = "w/engine/src/lib.rs"
    stood = {**FIXTURE, "w/engine/Cargo.toml": FIXTURE["w/engine/Cargo.toml"] + "".join(f"{n} = []\n" for n in names),
             wide_lib: FIXTURE[wide_lib] + many_cfgs}
    turned_to = {**stood, wide_lib: stood[wide_lib].replace("pub fn many() {\n    let _ = 1;", "pub fn many() {\n    let _ = 3;"),
                 reader: FIXTURE[reader].replace("Pump.read_to_bound();", "Pump.read_to_bound(); // now"),
                 tool: FIXTURE[tool].replace("pub fn made() {}", "pub fn made() { }")}
    moved = {path: Change(frozenset({at}), frozenset({at})) for path, at in (
        (wide_lib, stood[wide_lib].split("\n").index("pub fn many() {") + 1), (tool, 2),
        (reader, FIXTURE[reader].split("\n").index("        super::group::Pump.read_to_bound();") + 1))}
    crowd_legs = row_table.legs_text([*(f"engine|hook|{n}||" for n in names), "engine|hook|group,team||", "tool|hook|x||"])
    report = forms(MemoryTree(turned_to), MemoryTree(stood), moved, crowd_legs)
    assert len(report.forms) > LAND_FIRST + 2 and report.apart > LAND_FIRST, report.lines()
    cut_here = {(form.package, form.tokens) for _, form, _ in report.part(first=LAND_FIRST)}
    assert {("engine", ("group", "team")), ("tool", ("x",))} <= cut_here, report.lines(first=LAND_FIRST)
    # The same of each line, asked of the forms and not of the order.
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work:
        now_tree = MemoryTree(turned_to)
        space = lane_graph.workspaces(now_tree)["w"]
        reading = Reader(now_tree, space, Scripts(now_tree, Sources(now_tree), Path(work), frozenset({"unix"}), "host"))
        up_to = [form for _, form, _ in report.part(first=LAND_FIRST)]
        for name, trees in (("engine", ()), ("engine", (("id", "owners"), ("kv", "feature", "group"))), ("tool", (("id", "made"),))):
            line_at = Condition(f"w/{name}", False, frozenset(trees))
            answers = [reading.answers(form, space.find(name)[0], [line_at]) for form in up_to]
            assert line_at in report.asked and any(line_at in part for got_of in answers for part in got_of), (line_at, report.lines())

    # The library as it ships is asked for on every platform, ahead of all, by a change that reaches it on whatever line:
    # a layout that breaks at one width is on no line of the change. Red if a platform is left out, if a line's own forms
    # push one past the cut, or if a change that does not reach the library asks for it.
    ships = {**turned_to, "w/ship/Cargo.toml": f'[package]\nname = "{SHIPPED_LIBRARY}"\nversion = "0.1.0"\n\n[dependencies]\nengine = {{ path = "../engine" }}\n',
             "w/ship/src/lib.rs": "pub fn it() {\n    engine::read();\n}\n", SHIPPED_PROGRAM: "# --type-check-shipped\n",
             "w/Cargo.toml": FIXTURE["w/Cargo.toml"].replace('"tool"', '"tool", "ship"'),
             "w/Cargo.lock": FIXTURE["w/Cargo.lock"] + f'\n[[package]]\nname = "{SHIPPED_LIBRARY}"\nversion = "0.1.0"\ndependencies = [\n "engine",\n]\n'}
    of_engine = {wide_lib: moved[wide_lib]}
    report = forms(MemoryTree(ships), MemoryTree({**ships, wide_lib: stood[wide_lib]}), of_engine, crowd_legs)
    at_front = [form.run[-1:] for form, _ in report.forms[:len(SHIPPED) + 1]]
    assert at_front == [*((p,) for p in SHIPPED), ()] and report.shipped == len(SHIPPED) and len(report.forms) > LAND_FIRST, report.lines()
    assert f"bx -- python3 {SHIPPED_PROGRAM} --type-check-shipped {SHIPPED[0]}" in report.lines(first=LAND_FIRST), report.lines()
    assert {f.run for f in every_form(MemoryTree({**ships, row_table.LEGS_TABLE: crowd_legs})) if f.run} == {f.run for f, _ in report.forms if f.run}
    of_tool = forms(MemoryTree(ships), MemoryTree({**ships, tool: stood[tool]}), {tool: moved[tool]}, crowd_legs)
    assert of_tool.forms and not of_tool.shipped and not any(form.run for form, _ in of_tool.forms), of_tool.lines()
    # The build a C program of zenoh-pico's own header links is a form of its package. Red if it is left out of every
    # form, or held to other features than its row says.
    arms = '# arms\n\n"forms pico-header-arms" = "the arms"\n"forms pico-header-arms reference" = "abi/std,abi/team"\n'
    arm = {path.replace("w/engine/", "w/pico/"): text for path, text in FIXTURE.items() if path.startswith("w/engine/")}
    arm["w/pico/Cargo.toml"] = arm["w/pico/Cargo.toml"].replace('name = "engine"', f'name = "{REFERENCE_PACKAGE}"')
    arm = {**FIXTURE, **arm, row_table.LEGS_TABLE: legs, "w/Cargo.toml": FIXTURE["w/Cargo.toml"].replace('"tool"', '"tool", "pico"'),
           "w/Cargo.lock": FIXTURE["w/Cargo.lock"] + f'\n[[package]]\nname = "{REFERENCE_PACKAGE}"\nversion = "0.1.0"\n'}
    of_arm = [f for f in every_form(MemoryTree({**arm, row_table.LANE_FORMS_DERIVED: arms})) if REFERENCE_BUILD in f.legs]
    assert [(f.package, f.tokens) for f in of_arm] == [(REFERENCE_PACKAGE, ("-default", "std", "team"))], of_arm
    assert held_by(of_arm[0]) == f"leg {REFERENCE_BUILD}", held_by(of_arm[0])
    assert not [f for f in every_form(MemoryTree(arm)) if REFERENCE_BUILD in f.legs]
    # Red if this tree's table, its package or its build is no longer the one named here.
    of_arm = [f for f in every_form(ours) if REFERENCE_BUILD in f.legs]
    assert len(of_arm) == 1 and "multi-thread" in of_arm[0].features and f"{REFERENCE_BUILD}()" in (ours.text("scripts/lib/wz-builds.sh") or ""), of_arm
    # A tree whose program cannot check it so has no such form to fail.
    assert not shipped_forms(MemoryTree({**ships, SHIPPED_PROGRAM: ""}), "w", lane_graph.workspaces(MemoryTree(ships))["w"])
    # Red if this tree has no such build, one is of no platform of the declaration, or its target is not installed with the
    # pinned toolchain: a unit then ends with no compile at all.
    here = shipped_forms(ours, "", lane_graph.workspaces(ours)[""])
    rows = {p["id"]: p["triple"] for p in lane_graph.read_toml(ours.text("deploy/wz-config.toml") or "")["platform"]}
    pinned = lane_graph.read_toml(ours.text("rust-toolchain.toml") or "")["toolchain"]["targets"]
    host_triple = next(x[6:] for x in rustc("-vV").splitlines() if x.startswith("host: "))
    assert [f.run[-1] for f in here] == list(SHIPPED) and {rows[p] for p in SHIPPED} <= {*pinned, host_triple}, (here, rows)
    with Fixture() as repo:
        repo.commit({"a": ""})
        assert unit(here[0], GitTree(repo.root, "HEAD")) == {"name": here[0].unit_id(), "argv": list(here[0].run)}
        assert read_key(here[0], GitTree(repo.root, "HEAD")) == tree_key(here[0], GitTree(repo.root, "HEAD"))

    # A source no module loads is named.
    stray = "w/engine/src/stray.rs"
    report = forms(MemoryTree({**FIXTURE, stray: "fn x() {}\n"}), before, {stray: Change(frozenset(), frozenset({1}))}, legs)
    assert report.unplaced == [stray], report.lines()

    # An image of a board is asked of no form of the host, which can compile none of it, and is said.
    # The same crate as a program of the host, or with a library of the host beside it, is asked for.
    image = "deploy/f/rust/src/lib.rs"
    row = '[[form]]\nname = "f"\npackage = "f"\nmanifest = "deploy/f/rust/Cargo.toml"\ntarget = "{}"\n'
    crate = {image: "pub fn a() {}\n", LAYERS: row.format("none-none-none"),
             "deploy/f/rust/Cargo.lock": 'version = 3\n\n[[package]]\nname = "f"\nversion = "0.1.0"\n',
             "deploy/f/rust/Cargo.toml": ('[package]\nname = "f"\nversion = "0.1.0"\n\n[lib]\n'
                                          'crate-type = ["staticlib"]\n\n[workspace]\n')}
    line = {image: Change(frozenset(), frozenset({1}))}
    host = next(x[6:] for x in rustc("-vV").splitlines() if x.startswith("host: "))
    for other, board in (({}, True), ({LAYERS: row.format(host)}, False), ({LAYERS: ""}, False),
                         ({"deploy/f/rust/Cargo.toml": crate["deploy/f/rust/Cargo.toml"].replace(
                             '["staticlib"]', '["staticlib", "rlib"]')}, False)):
        report = forms(MemoryTree({**FIXTURE, **crate, **other}), before, line, legs)
        assert (taken(report) == []) == board and bool(report.boards) == board and not report.unplaced, report.lines()
        assert any(x.startswith("# BOARD deploy/f/rust: ") for x in report.lines()) == board, report.lines()
    # A program of a board with no library is its image alone too.
    program = {k: v for k, v in crate.items() if k != image}
    program["deploy/f/rust/src/main.rs"] = "fn main() {}\n"
    program["deploy/f/rust/Cargo.toml"] = ('[package]\nname = "f"\nversion = "0.1.0"\n\n[[bin]]\n'
                                           'name = "f"\npath = "src/main.rs"\n\n[workspace]\n')
    report = forms(MemoryTree({**FIXTURE, **program}), before,
                   {"deploy/f/rust/src/main.rs": Change(frozenset(), frozenset({1}))}, legs)
    assert taken(report) == [] and report.boards and not report.unplaced, report.lines()

    # What cargo builds on no host as it stands is asked of no form, by a change or by a turn of every form, and is said; the
    # same crate one step nearer to what a host builds is. Red if a form of either is asked for: it fails whatever the
    # change, as those of the pinning repository's example and of the sanitizer's probe did (2026-12-26).
    alone = {"p/Cargo.lock": 'version = 3\n\n[[package]]\nname = "p"\nversion = "0.1.0"\n', "p/src/lib.rs": "#![no_std]\npub fn a() {}\n",
             "p/Cargo.toml": '[package]\nname = "p"\nversion = "0.1.0"\n\n[lib]\ncrate-type = ["cdylib"]\n\n[workspace]\n'}
    laid = {"q/Cargo.toml": '[workspace]\nmembers = ["l"]\nexclude = ["wz"]\n', "q/l/src/lib.rs": "pub fn a() {}\n",
            "q/Cargo.lock": alone["p/Cargo.lock"].replace('"p"', '"q"'), "q/l/Cargo.toml": '[package]\nname = "q"\nversion = "0.1.0"\n'}
    probe = alone["p/Cargo.toml"]
    for files, home, other, said in (
            (alone, "p", {}, True), (alone, "p", {"p/src/lib.rs": '#![cfg_attr(panic = "abort", no_std)]\npub fn a() {}\n'}, False),
            (alone, "p", {"p/src/lib.rs": "//! #![no_std]\npub fn a() {}\n"}, False),
            (alone, "p", {"p/Cargo.toml": probe.replace('["cdylib"]', '["cdylib", "rlib"]')}, False),
            (alone, "p", {"p/Cargo.toml": probe.replace('crate-type = ["cdylib"]', "")}, False),
            (alone, "p", {"p/Cargo.toml": probe + '\n[profile.dev]\npanic = "abort"\n'}, False),
            (laid, "q/l", {}, True), (laid, "q/l", {"q/Cargo.toml": '[workspace]\nmembers = ["l"]\n'}, False)):
        tree, at_line = MemoryTree({**FIXTURE, row_table.LEGS_TABLE: legs, **files, **other}), f"{home}/src/lib.rs"
        report = forms(tree, before, {at_line: Change(frozenset(), frozenset({2 if home == "p" else 1}))}, legs)
        assert (taken(report) == []) == said == any(x.startswith(f"# APART {home}: ") for x in report.lines()), (home, other, report.lines())
        assert not report.unplaced and said != any(f.package == home[0] for f in every_form(tree)), (home, other, report.lines())
    held_apart = {d for d, (word, _) in unbuilt(ours, lane_graph.workspaces(ours), host).items() if word == "APART"}
    assert held_apart == {"crates/wz-msvc-asan-probe", "examples/pinned-library/library"}, held_apart

    # The same of commits: the range starts where the tip left the base, so what the base gained
    # since is no change of the tip's; and a file's own lines, with no use of its items.
    with Fixture() as repo:
        start = repo.commit({**FIXTURE, row_table.LEGS_TABLE: legs})
        later = repo.commit({"w/app/src/lib.rs": "pub fn run() {}\n"})
        git(repo.root, "checkout", "-q", "--detach", start)
        tip = repo.commit({group: gone})

        def said(*args) -> tuple[int, list[str]]:
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                status = main(repo.root, *args)
            return status, (out.getvalue() or err.getvalue()).splitlines()

        status, lines = said(f"{later}..{tip}", [])
        assert status == 0 and any("--features group,team " in x for x in lines) \
            and not any("-p app " in x for x in lines), lines
        status, lines = said(None, [group])
        assert status == 0 and any(" -p engine --features group " in x for x in lines) \
            and not any("--features group,team " in x for x in lines), lines
        for wrong in ((None, []), (f"{start}..{tip}", [group]), (tip, []), (None, ["w/gone.rs"]), (None, ["w/Cargo.toml"])):
            assert said(*wrong)[0] == 2, wrong

        # The cut: --first N prints the ranks up to N, --after N the ranks past it, and --units each as
        # a unit of the set, the report then on stderr. Red if the two parts overlap or leave a form out.
        whole_lines = said(f"{later}..{tip}", [])[1]
        commands = [x for x in whole_lines if x.startswith("bx -- ")]
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            assert main(repo.root, f"{later}..{tip}", [], first=1, units=True) == 0
        planned = [json.loads(x) for x in out.getvalue().splitlines()]
        argv = planned[0]["argv"] if len(planned) == 1 else []
        assert argv and argv[argv.index("cargo") + 1:] == commands[0].split()[3:], planned
        assert "ranks 1 to 1 shown" in err.getvalue(), err.getvalue()
        with contextlib.redirect_stdout(io.StringIO()) as rest:
            assert main(repo.root, f"{later}..{tip}", [], after=1) == 0
        assert [x for x in rest.getvalue().splitlines() if x.startswith("bx -- ")] == commands[1:], rest.getvalue()
        with contextlib.redirect_stderr(io.StringIO()):
            assert said(f"{later}..{tip}", [])[0] == 0 and main(repo.root, f"{later}..{tip}", [], first=1, after=1) == 2

        # The compile of a span, over a run that stands in for the fleet: the pair
        # of features that left the use behind fails, and is said with that form, its
        # command and the compiler's first error. Red if a failed form passes, if a form a run did
        # not measure reads as a pass, or if the first error is not the one the compiler printed.
        pair = next(f for _, f, _ in forms(MemoryTree({**FIXTURE, group: gone}), before, removed, legs).part()
                    if f.tokens == ("group", "team"))
        error = ("error[E0599]: no method named `read_to_bound` found for struct `Pump` in the current scope\n"
                 "  --> w/engine/src/reader.rs:9:31\n")

        def run_of(exits: dict[str, int], status: int):
            def run(_root: Path, commit: str, units_: list[dict], heard=lambda _row: None) -> Ran:
                assert commit == tip and units_, (commit, units_)
                names = [u["name"] for u in units_]
                for n in names:
                    heard({"name": n, "exit": exits.get(n, 0), "tail": error.splitlines()})
                return Ran(status, {n: {"name": n, "exit": exits.get(n, 0)} for n in names},
                           {f"host-{n.replace(':', '_')}.log": f"FAIL\n{error}" for n in names if exits.get(n, 0)})
            return run

        def judged(run, first=LAND_FIRST) -> tuple[int, str]:
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                status = judged_span(repo.root, f"{later}..{tip}", first, run).status
            return status, out.getvalue() + err.getvalue()

        status, text = judged(run_of({pair.unit_id(): 1}, 1))
        assert status == 1 and f"command: {pair.command()}" in text and pair.unit_id() in text \
            and "first error: error[E0599]: no method named `read_to_bound` found for struct `Pump` in the " \
                "current scope --> w/engine/src/reader.rs:9:31" in text, text
        # Red if a form that failed is said only when the last of its run ended, or one that passed is.
        said_early: list[tuple[str, str]] = []
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            judged_span(repo.root, f"{later}..{tip}", LAND_FIRST, run_of({pair.unit_id(): 1}, 1),
                        lambda form, why: said_early.append((form.unit_id(), why)))
        assert [n for n, _ in said_early] == [pair.unit_id()] and said_early[0][1].startswith("error[E0599]"), said_early
        assert judged(run_of({}, 0))[0] == 0
        assert judged(run_of({pair.unit_id(): 3}, 2))[0] == 2
        assert judged(run_of({}, 2))[0] == 2
        # A unit no machine started (bx writes `"exit": null`) is not a failed form: the span is
        # left unjudged. Red if it reads as a compile error.
        status, text = judged(run_of({pair.unit_id(): None}, 2))
        assert status == 2 and "FAIL form" not in text, text
        status, text = judged(run_of({}, 0), first=1)
        assert status == 0 and "past the first 1 compile after the landing" in text, text
        with contextlib.redirect_stdout(io.StringIO()):
            assert judged_span(repo.root, f"{tip}..{tip}", LAND_FIRST, run_of({}, 9)).status == 0

    # A run tells of a unit while the next still goes: the program here ends its second one only once the first was heard.
    with tempfile.TemporaryDirectory(prefix="wz-leg-forms-") as work, contextlib.redirect_stderr(io.StringIO()):
        fake = Path(work, "bx")
        fake.write_text('#!/bin/sh\nwhile [ "$1" != --results ]; do shift; done\n'
                        'printf \'%s\\n%s\' \'{"name": "one", "exit": 1}\' \'{"name": "tw\' >"$2"\nn=0\n'
                        f'until [ -e "{work}/heard" ]; do n=$((n + 1)); [ $n -lt 600 ] || exit 9; sleep 0.1; done\n'
                        'printf \'%s\\n%s\\n\' \'o", "exit": 0}\' \'{"end": {"exit": 1}}\' >>"$2"\nexit 1\n', encoding="utf-8")
        fake.chmod(0o755)
        told_of: list[str] = []

        def hears(row: dict) -> None:
            told_of.append(row["name"])
            Path(work, "heard").touch()

        path = os.environ["PATH"]
        os.environ["PATH"] = f"{work}{os.pathsep}{path}"
        try:
            got = bx_run(Path(work), "c", [{"name": "x"}], hears)
        finally:
            os.environ["PATH"] = path
        # Red if a unit is told of only at the end, twice, or by half a line.
        assert (got.status, told_of, {n: r["exit"] for n, r in got.results.items()}) == (1, ["one", "two"], {"one": 1, "two": 0}), (got, told_of)

    # More units than a command line takes reach the plan, by a program the kernel starts with the words. Red if they are
    # handed over as they are, if one is lost, or if few are packed, which a plan of an older commit cannot read.
    crowd_units = [{"name": f"{FORM_UNIT}:p{n}.0a1b2c3d", "argv": ["x"], "inputs": [f"w/p{n % 90}/src/{f}.rs" for f in range(300)]}
                   for n in range(500)]
    plain_bytes = sum(len(json.dumps(u, sort_keys=True)) + 1 for u in crowd_units)
    for many_units in (crowd_units, crowd_units[:1], [{**crowd_units[0], "inputs": [f"{n}.rs" for n in range(20000)]}]):
        words = unit_words(many_units)
        ran = subprocess.run([sys.executable, "-c", "import sys; print(len(sys.argv) - 1)", *words], capture_output=True, text=True,
                             check=False)
        assert (ran.returncode, ran.stdout) == (0, f"{len(words)}\n") and plan_units(words) == many_units, (len(words), ran)
    assert plain_bytes > 2 << 20 and unit_words(crowd_units[:3]) == [json.dumps(u, sort_keys=True) for u in crowd_units[:3]], plain_bytes
    packed = unit_words(crowd_units)
    for broken in (packed[0][:-9], PACKED + "?", PACKED + "bm9uZQ==", PACKED + base64.b64encode(lzma.compress(b'[{"name": "x"}]', preset=PRESET)).decode(), '{"name": "x"}'):
        try:
            plan_units([broken])
        except ValueError:
            continue
        raise AssertionError(f"{broken[:40]!r} was read as units")
    del crowd_units, many_units, words, packed

    # Ranked: the plain builds of the changed packages first, then by the conditions each was the
    # first to answer, across workspaces; equal counts keep the order they were taken in. Red if a
    # workspace's forms are kept together ahead of another's that answer more.
    p1, p2 = Form("w", "k", "a", ()), Form("v", "k", "b", ())
    x1, x2, y1 = Form("w", "k", "a", ("x",)), Form("w", "k", "a", ("x2",)), Form("v", "k", "b", ("y",))
    assert ranked([(p1, 0), (x1, 4), (x2, 1), (p2, 2), (y1, 3)], {p1, p2}) == [(p1, 0), (p2, 2), (x1, 4), (y1, 3), (x2, 1)]
    # The forms of the moved places come before the plain builds and before one that answers more, and
    # the cover takes them before the rest. Red if either order is by the counts alone, or if the
    # plain builds of many packages push such a form past a cut.
    assert ranked([(p1, 0), (x1, 4), (x2, 1), (p2, 2), (y1, 3)], {p1, p2}, {x2}) == [(x2, 1), (p1, 0), (p2, 2), (x1, 4), (y1, 3)]
    crowd = [(Form("w", str(n), f"p{n}", ()), 9) for n in range(LAND_FIRST)]
    full = Report(ranked([*crowd, (x2, 1)], {form for form, _ in crowd}, {x2}), {}, set(), [], {}, [], 9, apart=1)
    assert x2 in [form for _, form, _ in full.part(first=LAND_FIRST)] and len(full.part(first=LAND_FIRST)) == LAND_FIRST
    many = {Condition("w", False, frozenset({("id", str(n))})) for n in range(3)}
    one = Condition("w", False, frozenset({("id", "one")}))
    at = {c: n for n, c in enumerate([*many, one])}
    assert cover(bits(at, at), {x1: bits(many, at), x2: bits({one}, at)}, [], bits({one}, at)) == [(x2, 1), (x1, 3)]
    widest_cases()
    front = Report(ranked([(p1, 0), (x1, 4), (x2, 1), (y1, 0)], {p1}, {y1}, {x2}), {}, set(), [], {}, [], 9, ahead=1, above=2, apart=1)
    assert [f for f, _ in front.forms] == [y1, x2, p1, x1] and "the first 1 the widest of the 2 its dependents" in front.lines()[0] \
        and "the next 1 for the places that moved" in front.lines()[0], front.lines()
    assert [x.split(": ")[0].split(", ")[-1] for x in front.lines(first=0) if x.startswith("# CUT ")][:2] \
        == ["the widest of its dependents", "for a place that moved or a side left off"], front.lines(first=0)
    cut = Report([(p1, 0), (x1, 4), (y1, 3)], {}, set(), [], {}, [], 9)
    assert [r for r, _, _ in cut.part(first=2)] == [1, 2] and [r for r, _, _ in cut.part(after=2)] == [3]
    # A cut holds whatever stands past it, and names the forms of moved places it leaves out. Red if
    # the cut moves for them, if one goes unsaid, or if a form of the rest is said for one.
    short = Report([(x1, 4), (y1, 3), (p1, 0)], {}, set(), [], {}, [], 9, apart=2)
    assert [r for r, _, _ in short.part(first=1)] == [1] and [r for r, _, _ in short.part(after=1)] == [2, 3]
    assert [x for x in short.lines(first=1) if x.startswith("# CUT ")] \
        == [f"# CUT 2. {y1.unit_id()}, for a place that moved or a side left off: {y1.command()}",
            f"# CUT 3. {p1.unit_id()}: {p1.command()}"], short.lines(first=1)
    assert not any("# CUT " in x for x in short.lines(first=3) + short.lines()), short.lines(first=3)
    assert cut.part(after=3) == [] and cut.lines(after=3)[0].endswith(", none past the cut"), cut.lines(after=3)
    assert cut.lines(first=2)[0].endswith(", ranks 1 to 2 shown") and cut.lines()[0].endswith("3 of 9 form(s)")

    # A form's unit: its id is a row's unit of deploy/red-lanes.json, its argv the runner's around the
    # form's cargo words, and a form's environment words reach the runner.
    with contextlib.redirect_stderr(io.StringIO()) as why, Fixture() as bare:
        bare.commit(FIXTURE)
        locked_unit = unit(locked, GitTree(bare.root, "HEAD"))
    # A tree whose builds are not read gives no inputs, and says so: bx keys the unit by the whole tree.
    assert "inputs" not in locked_unit and f"{locked.unit_id()} is keyed by the whole tree: " in why.getvalue()
    assert re.fullmatch(r"form:engine\.[0-9a-f]{8}", locked.unit_id()) and locked_unit["name"] == locked.unit_id()
    assert locked_unit["argv"][:9] == ["python3", "-I", "scripts/lib/shape_runner.py", "--slot", "engine", "--cwd", ".",
                                       "--env", "ENGINE_LOCKS=off"]
    assert locked_unit["argv"][9:] == ["--", "cargo", *locked.cargo()], locked_unit
    # Red if a form excludes the others while it has a target directory to itself, or shares one with them
    # and excludes none: they would wait for cargo's lock on machines given to them.
    assert "exclusive" not in locked_unit and shape_runner.parse(locked_unit["argv"][3:])[4] == "engine", locked_unit
    # Red if a form names its memory where bx has measured it, the bytes of a slot in memory are asked of
    # no one, or a word that is no number is read as none.
    assert SLOT_GB_ENV in os.environ or "mem_gb" not in locked_unit, locked_unit
    assert (form_mem_gb({}), form_mem_gb({SLOT_GB_ENV: "2.5"})) == (None, FORM_MEM_GB + 2.5)
    for word in ("much", "-1", "inf", "nan"):
        try:
            form_mem_gb({SLOT_GB_ENV: word})
            raise AssertionError(word)
        except ValueError as err:
            assert SLOT_GB_ENV in str(err)
    assert locked.unit_id() != Form("w", "", "engine", ("team",)).unit_id()
    assert first_error("warning: x\nerror: could not compile `engine`\n") == "error: could not compile `engine`"
    said_last = f"{shape_runner.FIRST_SAID}error[E0425]: no `x` --> a:1:2"
    short = Ran(1, {"u": {"exit": 1, "tail": ["error: could not compile `w`", said_last]}, "v": {"exit": 1}}, {})
    # Red if a unit whose output bx did not cut, and so wrote no file of, says no error: its red would be no verdict.
    assert error_of("v", short) == "" and error_of("u", short) == "error[E0425]: no `x` --> a:1:2"
    # Red if the file a first run left, over the unit's inputs alone, speaks for the run that judged it.
    assert error_of("u", short._replace(logs={"h-u.log": "error: a\n"})) == "error[E0425]: no `x` --> a:1:2"
    # Red if a unit whose runner said none, as one ended for its memory, has no error where its output holds one.
    cut = short._replace(results={"u": {"exit": 1, "tail": ["error: b"]}})
    assert (error_of("u", cut), error_of("u", cut._replace(logs={"h-u.log": "error: a\n"}))) == ("error: b", "error: a")
    assert first_error("PASS\n") == "" and plan_units([json.dumps(locked_unit)]) == [locked_unit]
    # The patterns: the highest directory given whole, a file beside one that is not, the names alone
    # of a directory, a submodule. Red if a directory with a path left out is given whole, if one
    # given whole is listed again, or if a name bx reads as a pattern is written as one.
    held = ["a/b/c.rs", "a/b/d.rs", "a/e.rs", "f/g.rs", "f/h.rs", "v/sub", "top"]
    assert patterns(held, {"a/b/c.rs", "a/b/d.rs", "f/g.rs", "top"}, {"v/sub"}, {"f", "a/b"}) \
        == ["a/b/**", "f/", "f/g.rs", "top", "v/**"]
    assert patterns([*held, "v/x"], set(), {"v/sub"}, set()) == ["v/sub/**"]
    # Red if the root's names are spelled as anything but bx's root listing.
    assert patterns(held, set(), set(), {""}) == [ROOT_LISTING]
    # What is only looked at: each directory by its name, the highest whose every directory is looked at with all
    # below it, none under one given whole, and one listed as well once. Red if a directory nobody looks at is
    # given with the one above it, or a file looked at is given by what it holds.
    assert patterns(held, {"f/g.rs"}, {"v/sub"}, {"a", ""}, {"a/b", "f"}) == [ROOT_LISTING, "a/", "f/g.rs", "look:a/b/", "look:f/", "v/**"]
    assert patterns(held, set(), set(), {"a"}, {"a", "a/b", ""}) == ["look:./", "look:a/**/"]
    assert patterns([*held, "a/b/d/e.rs"], set(), set(), set(), {"a", "a/b"}) == ["look:a/", "look:a/b/"]
    assert patterns(held, {"a/b/c.rs", "a/b/d.rs"}, set(), set(), {"a", "a/b"}) == ["a/b/**", "look:a/**/"]
    for name in ("a/[b].rs", "a/*"):
        try:
            patterns([name, "a/z"], {name}, set(), set())
            raise AssertionError(name)
        except Unread:
            pass

    # What a unit is keyed by: the sources of the packages its form builds move it; of another package
    # of the workspace, only what cargo touches to load it does: its manifest, its target roots and
    # the names in its directories of targets. Red if a dependency's source is left out of the inputs,
    # if a package it does not build is whole in them, or if a pattern names no path.
    with Fixture() as repo:
        def keyed(files: dict[str, str | None], form: Form = Form("w", "", "app", ())) -> dict[str, str]:
            repo.commit(files)
            tree = GitTree(repo.root, "HEAD")
            given = unit(form, tree)["inputs"]
            got: dict[str, str] = {}
            for p in given:
                listing = p.removeprefix(LOOK)
                if listing.endswith("/"):
                    # The names in each directory the pattern gives, and nothing of what they hold.
                    base = "" if listing == ROOT_LISTING else listing.removesuffix("**/")
                    deep = listing.endswith("/**/")
                    rest = [e[len(base):].split("/") for e in tree.entries if e.startswith(base)]
                    rows = {base + "/".join(r[:i]): "" for r in rest for i in range(1, len(r) + 1 if deep else 2)}
                else:
                    base = p[:-len("**")] if p.endswith("/**") else ""
                    rows = {e: tree.entries[e].oid for e in tree.entries if e == p or (base and e.startswith(base))}
                assert rows, f"{p} names no path of the tree"
                got.update({f"{p} {e}": oid for e, oid in rows.items()})
            # The key a kept verdict is read by is of the same reads, so it is part of what is compared.
            return {**got, "key": read_key(form, tree)}

        first = keyed({**FIXTURE, "scripts/run-ci.sh": "", ".github/workflows/ci.yml": "jobs: {}\n",
                       "scripts/lib/shape_runner.py": "", "rust-toolchain.toml": "",
                       "w/core/src/more.rs": "", "w/tool/src/more.rs": "", "w/tool/tests/t.rs": "", "docs/x.md": ""})
        # Red if a file cargo only looks up of a package the form does not build moves it by what it holds.
        assert keyed({"w/tool/src/more.rs": "pub fn n() {}\n", "w/tool/tests/t.rs": "\n", "w/tool/src/lib.rs": "pub fn m() {}\n",
                      "docs/x.md": "y"}) == first
        words = {"w/app/src/lib.rs": 'pub const W: &str = include_str!("../../../docs/x.md");\n'}
        other = FIXTURE["w/Cargo.lock"] + '\n[[package]]\nname = "apart"\nversion = "0.1.0"\nsource = "registry+https://x"\nchecksum = "1"\n'
        budgets = '[tool."shape_runner.py"]\nmem_mb = 1\nwhere = "local"\n'
        first = keyed({"scripts/lib/tool_budgets.toml": budgets})
        # Each is given to the run, which needs it, and is in no key, since no verdict is of it. Red if the patterns lose one, or if
        # one change of a manifest, of the lock or of the scripts moves every form again.
        for what, moved in (
                ("the manifest of a member it does not build", {"w/tool/Cargo.toml": FIXTURE["w/tool/Cargo.toml"] + "y = []\n"}),
                ("the lock's entry of a package it does not build", {"w/Cargo.lock": other}),
                ("the memory of another tool", {"scripts/lib/tool_budgets.toml": budgets + '\n[tool."z.py"]\nmem_mb = 1\nwhere = "local"\n'}),
                ("the name of another script", {"scripts/lib/another.py": ""})):
            after = keyed(moved)
            assert after != first and after["key"] == first["key"], f"{what}: {after == first}, {after['key'] == first['key']}"
            first = after
        # The compile opens neither a module of a feature the form leaves off nor a file a test only names. Red if one moves the form,
        # or if the form that turns the feature on does not hold it.
        held, named = "w/engine/src/group.rs", {"w/app/tests/t.rs": 'const S: &str = "../../scripts/lib/another.py";\n'}
        group = Form("w", "", "engine", ("group",))
        first, with_group = keyed(named), keyed({}, group)
        unopened = keyed({held: FIXTURE[held] + "\n", "scripts/lib/another.py": "pass\n"})
        assert unopened == first, sorted(set(unopened.items()) ^ set(first.items()))
        assert keyed({}, group)["key"] != with_group["key"]
        # Each line is an input the key must hold. Red if one is left out of the patterns or of the key.
        for what, moved in (
                ("a dependency's source", {"w/core/src/more.rs": "pub fn n() {}\n"}),
                ("a new source", {"w/engine/src/new.rs": ""}),
                ("its own source", {"w/app/src/lib.rs": ""}),
                ("the manifest of a package it builds", {"w/core/Cargo.toml": FIXTURE["w/core/Cargo.toml"] + "\n"}),
                ("the names of a member's targets", {"w/tool/tests/u.rs": ""}),
                ("the lock's entry of a package it builds", {"w/Cargo.lock": other.replace('name = "core"\nversion = "0.1.0"', 'name = "core"\nversion = "0.1.1"')}),
                ("the runner", {"scripts/lib/shape_runner.py": "pass\n"}),
                ("the runner's memory", {"scripts/lib/tool_budgets.toml": budgets.replace("= 1", "= 2")}),
                ("the toolchain pin", {"rust-toolchain.toml": "\n"}),
                ("cargo's configuration", {".cargo/config.toml": "[env]\nA = '1'\n"}),
                ("a build script", {"w/core/build.rs": FIXTURE["w/core/build.rs"] + "\n"}),
                ("a file a build script reads", {"w/core/table.txt": "1\n"}),
                ("what that file holds", {"w/core/table.txt": "2\n"}),
                ("a source that names a file", words),
                ("the file it names", {"docs/x.md": "z"}),
                ("a member's kind", {"w/tool/src/lib.rs": None, "w/tool/src/main.rs": "fn main() {}\n"})):
            after = keyed(moved)
            for part in ("patterns", "key"):
                a, b = ((x["key"] if part == "key" else {k: v for k, v in x.items() if k != "key"}) for x in (first, after))
                assert a != b, f"{what} does not move the {part}"
            first = after
        # The packages with a build script the form builds (engine, core), as cargo reads them before
        # the script has run: the names from the root down, the whole package and the repository's
        # submodule list. Red if `lane_graph.loaded` leaves one out, or reads a package with a build
        # script the form does not build (tool, given one here) whole. The form's own package (app) is
        # whole by its sources already, and of engine the module of a feature left off is only looked at.
        repo.commit({".gitmodules": "", "w/tool/build.rs": "fn main() {}\n"})
        scripted = unit(Form("w", "", "app", ()), GitTree(repo.root, "HEAD"))["inputs"]
        assert {ROOT_LISTING, "w/", "w/core/**", "w/engine/src/lib.rs", f"{LOOK}w/engine/**/", ".gitmodules"} <= set(scripted), scripted
        assert held not in scripted, scripted
        assert "w/tool/**" not in scripted, scripted
        # Red if what cargo only looks at is given as names alone: the copy would refuse the look.
        assert f"{LOOK}w/tool/**/" in scripted, scripted
        # A package the workspace holds names, for a feature of its own, one the lock does not: cargo opens it. Red if
        # its manifest or the submodule it lies in is not given: the run is then no verdict of the form's.
        repo.commit({"w/tool/Cargo.toml": FIXTURE["w/tool/Cargo.toml"]
                     + '\n[dependencies]\nfar = { path = "../../far", optional = true }\nsub = { path = "../../sub/in", optional = true }\n',
                     "far/Cargo.toml": '[package]\nname = "far"\n', "far/src/lib.rs": ""}, {"sub": "1" * 40})
        beside = unit(Form("w", "", "app", ()), GitTree(repo.root, "HEAD"))["inputs"]
        assert {"far/Cargo.toml", "sub/**"} <= set(beside) and "far/**" not in beside, beside

    # The legs of the packages that use a changed one: the body of a module under a feature changed, and no name or cfg.
    held_at, core_at = "w/core/src/held.rs", "w/core/src/lib.rs"
    engine_with = 'spare = []\nlone = []\nwaits = ["core/waits"]\nwide = ["waits", "group"]\n'
    using = {**FIXTURE, core_at: '#[cfg(feature = "waits")]\nmod held;\n#[cfg(not(feature = "waits"))]\nfn never() {}\npub fn free() {}\n',
             held_at: "pub fn turn() -> u8 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    fn turns() {}\n}\n",
             "w/engine/Cargo.toml": FIXTURE["w/engine/Cargo.toml"].replace("spare = []\nlone = []\n", engine_with),
             "w/app/Cargo.toml": FIXTURE["w/app/Cargo.toml"] + '\n[features]\nwaits = ["engine/waits"]\n'}
    listed = row_table.legs(row_table.parse(row_table.legs_text(
        ["engine|hook|waits||", "engine|hook|group,waits||", "engine|hook|wide||", "engine|hook|team||", "engine|hook|group,team||",
         "engine|hook|group||", "app|hook|waits||", "app|hook|||", "core|hook|waits||", "tool|hook|x||"])))

    def users_at(path: str, change: Change, more: dict[str, str] | None = None) -> tuple[dict, dict]:
        found = users(MemoryTree({**using, **(more or {})}), {path: change}, listed)
        by_name = {leg.name: (leg.package, *leg.tokens) for leg in listed}
        return tuple({by_name[name]: place for name, place in part.items()} for part in found)  # type: ignore[return-value]

    body = Change(frozenset({2}), frozenset({2}))
    at_body = f"{held_at}:2"
    # Red if a leg two packages up is missed, one of another name is taken for one that names the feature, or one is asked for
    # that builds the place among more than another, that leaves the feature off, or that is the changed package's own.
    want_users = ({("engine", "waits"): at_body, ("app", "waits"): at_body}, {("engine", "team"): at_body})
    assert users_at(held_at, body) == want_users, users_at(held_at, body)
    # A line that went is looked for where it stood.
    assert users_at(held_at, Change(frozenset({2}), frozenset(), frozenset({2}))) == want_users
    # What the plain build of the user holds is its own leg's to say; the features around the line may be its default ones.
    plain_on = using["w/engine/Cargo.toml"].replace('default = ["std"]', 'default = ["std", "waits"]')
    assert users_at(held_at, body, {"w/engine/Cargo.toml": plain_on}) == ({}, {})
    # No other package compiles a test, a line under no feature is in every build, a side left off is in the plain one, a
    # blank line is no code, and a file no target loads or that is gone is no source.
    for what, path, lines, more in (("a test", held_at, {7}, None), ("a line under no feature", core_at, {5}, None),
                                    ("a side left off", core_at, {4}, None), ("a blank line", held_at, {4}, None),
                                    ("a line past the end", held_at, {99}, None), ("a file not loaded", "w/core/src/lost.rs", {1},
                                                                                  {"w/core/src/lost.rs": "fn lost() {}\n"}),
                                    ("a file that is gone", "w/core/src/gone.rs", {1}, None),
                                    ("a package no one uses", "w/tool/src/lib.rs", {2}, {"w/tool/src/lib.rs": '#[cfg(feature = "x")]\nfn x() {}\n'})):
        assert users_at(path, Change(frozenset(), frozenset(lines)), more) == ({}, {}), what

    # Each part of a key is of what it says: red if one is dropped, or if the names of a listing hold more than
    # names or fewer than its own.
    at = {"a.rs": Entry("100644", "blob", "1"), "sub": Entry("160000", "commit", "2"),
          "d/x": Entry("100644", "blob", "3"), "d/e/y": Entry("100644", "blob", "4")}
    seen = Reads({"a.rs", "gone.rs"}, {"sub"}, {"d"}, {"d"})
    names = Reads(set(), set(), {"d"}, set())
    base = key_of("c", seen, at)
    # Red if a name beside a directory whose own begins as its does is taken for one below it, or the order is not the names'.
    under = Below(["d.x", "d/e/y", "d/e.z", "d/x", "d0/q", "da", "a"])
    assert (under("d", True), under("d", False), under("", False), under("no", True)) == (
        ["e.z", "e/y", "x"], ["e", "e.z", "x"], ["a", "d", "d.x", "d0", "da"], []), under("d", True)
    for what, key in (("the command", key_of("c2", seen, at)),
                      ("a file's bytes", key_of("c", seen, {**at, "a.rs": Entry("100644", "blob", "9")})),
                      ("a file's mode", key_of("c", seen, {**at, "a.rs": Entry("100755", "blob", "1")})),
                      ("a file that was not there", key_of("c", seen, {**at, "gone.rs": Entry("100644", "blob", "1")})),
                      ("a submodule's commit", key_of("c", seen, {**at, "sub": Entry("160000", "commit", "9")})),
                      ("a name below a directory looked at", key_of("c", seen, {**at, "d/e/z": Entry("100644", "blob", "5")}))):
        assert key != base, f"{what} does not move the key"
    assert key_of("c", names, {**at, "d/z": Entry("100644", "blob", "5")}) != key_of("c", names, at)
    assert key_of("c", names, {**at, "d/e/z": Entry("100644", "blob", "5")}) == key_of("c", names, at)
    assert key_of("c", seen, {**at, "d/x": Entry("100644", "blob", "9"), "b.rs": Entry("100644", "blob", "7")}) == base

    # The forms that answer more come first, and the fewest tokens among equals.
    a, b, c = (Condition("d", False, frozenset({("id", x)})) for x in "abc")
    one, two, three = (Form("w", "k", "p", t) for t in (("x",), ("x", "y"), ("z",)))
    at = {c: n for n, c in enumerate((a, b, c))}
    assert cover(bits(at, at), {one: bits({a}, at), two: bits({a, b}, at), three: bits({c}, at)}, []) == [(two, 2), (three, 1)]
    assert cover(bits({a}, at), {two: bits({a}, at), one: bits({a}, at)}, []) == [(one, 1)]
    # A predicate an unknown atom decides is unknown, and one it does not is not.
    atoms = {"t": True, "f": False}.get
    assert truth(("any", (("id", "t"), ("id", "u"))), lambda n, v: atoms(n)) is True
    assert truth(("all", (("id", "t"), ("id", "u"))), lambda n, v: atoms(n)) is None
    assert truth(("not", (("id", "u"),)), lambda n, v: atoms(n)) is None


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if sys.argv[1:] != ["--selftest"]:
        print("usage: leg_forms.py --selftest; `nondefault_legs.py forms` asks for a change's forms", file=sys.stderr)
        sys.exit(2)
    selftest()
    print("leg-forms selftest: OK")
