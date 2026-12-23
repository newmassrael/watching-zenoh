#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh doc_feature_sets by every
# caller of the gate. This file stays for the modules that import it until they
# are ported: lib/reduced_docs_gate.py, lib/reduced_points_gate.py.
"""R3768 (no register item) -- which feature configurations Layers C1bz and C1bzr document a crate
under. The reduced configurations (C1bzr) are R3802's.

THE PROBLEM. C1bz documents a crate with every feature on, because a module behind a feature that
is off is not compiled and its doc links are never checked. That is right for a crate whose
features are compatible and wrong for one that refuses a combination: `wz` stops, by
`compile_error!`, when the AP runtime meets an MCU platform, when the two RTOS platforms meet, and
when the two C ABIs meet. `--all-features` on it ends at the first refusal, so its four refusals
were carried as a budget of four, a number no edit to a doc could move and that said nothing about
the docs.

THE STRUCTURE. A crate that cannot hold every feature at once says so in its manifest, under
`[package.metadata.wz-docs]`, as a list of sets. A set names the features it gives up (`except`)
and holds every other feature of the crate, with one rule that makes "gives up" mean what it says:
a feature that REACHES a given-up feature through the manifest's own implications is given up
with it. Without the rule a preset that implies a given-up platform would bring the platform back
in through the front. Cargo has no spelling for "every feature but these", so the set is computed
and handed to `--features`.

THE GUARD. A set is a claim about coverage, and an unchecked claim is the failure this lane
exists to prevent. The sets of a crate must together hold every feature the crate has; one that
lies in no set has docs nobody builds, and the script refuses the manifest and names it. The one
legitimate way to lie in no set is to BE the refused combination: an aggregate such as `wz`'s
`domain-api`, which turns on both C ABIs, can be enabled by no build and is documented through its
members. Such a feature is named under `refused`, and the check runs both ways: a feature in no set
and not named is a hole, and one named but held by a set is a stale entry.

A crate with no `[package.metadata.wz-docs]` is documented once, under `--all-features`, which is
what the lane always did.

THE TARGETS. The same sets are the configurations the lanes that build a crate's TARGETS use: Layer
C1bf and pre-push gate 7 clippy each one, the reduced points clippy each one without a feature, and
the test census of `nondefault-tests-gate.sh` lists the tests each one builds. A set builds every
target unless it declares `clippy-targets`, a list of cargo target selectors. That is for a set
whose test targets cannot be built on its own configuration: a dev-dependency follows its own
features and not the crate's, or the tests name the heap the set gives up. The manifest says why
beside the declaration, and the declaration is read here, so every one of those lanes builds the
targets one statement names. The census lists a narrowed set's tests only through the selectors
that build a target in test mode (`--tests`, `--benches`): a set narrowed to its library builds
no test, lists none, and adds nothing to the census.

THE OTHER DIRECTION. Those sets are the LARGEST configurations, and a doc link can only break in a
smaller one: a link from an item that is compiled to an item that is not. `slot_plane`'s docs
linked `slot_group`, which needs `transport-multicast`; the crate root's linked `connect_manager`,
which needs `dial`. Both resolved with every feature on and failed in a build without that one.

The REDUCED configurations find that class by giving up one feature at a time. For every set
above and every feature `g` it holds, the set without `g` (and without what reaches `g`, by the
same rule) is a configuration in which every item whose cfg does not need `g` is still compiled
and every item that needs `g` is gone. A link from the first kind to the second fails there and
nowhere else, whatever else the referring item's cfg asks for, because everything else is on.
That is what makes giving one up the right family rather than turning one on: a build with one
feature over a bare crate does not compile a referrer gated on two.

A configuration matters only through what it changes, so two that compile the same items of the
crate are one. Which items the crate compiles depends on the features its own sources and build
script name (a `feature = "x"` cfg, or the variable cargo gives a build script for a feature),
so a configuration is identified by that set,
and one with the identity of a largest set measures nothing the largest set has not. The scan
over-reads (a name in a comment counts), which costs a build and never a configuration.

A largest set can still hold a feature it cannot stand without. A set that gives up one side of
a selector is the other side: `wz-runtime-coop`'s heap set gives up `session-slot`, so `alloc`
is the one form of the task pool its runtime has, and that set without `alloc` is a runtime with
no task pool, which the crate refuses by `compile_error!`. Such a build documents nothing, and
what giving the feature up compiles is the other set's to measure (the slot set holds `alloc`
and gives it up in a reduction of its own). The set names it under `keeps`, and no reduction of
the set gives up a feature it keeps, nor a feature one it keeps reaches, which would take the
kept one with it. So a set that names what it keeps is asked for no configuration its crate
refuses for the want of it.

The rest of what a crate refuses it states in its sources, as a guard: a `compile_error!` under a
`cfg` (`#[cfg(all(feature = "a", not(feature = "b")))] compile_error!(..)`), its own or one of a
workspace crate its build reaches. Giving up `g` can leave a feature a guard refuses without `g`:
`wz-capi-c`'s TLS links reach `tls-material-at-link` and `tls-empty-roots-refused`, so giving
up the first takes the links with it, and its guard then refuses the second with no link to
read it; giving up the feature that hands a dependency its lock leaves the dependency's features
that take the lock. Such a configuration is no build and its docs are never read, so a reduction
reads the guards and gives up, with `g`, the least that leaves none of them firing. For a guard
that fires, the features it names that are on are switched off, a feature of the set's crate by
giving it up and a dependency's by giving up every feature of the set that turns it on (through
the manifests, the dependencies' declarations and their default features); of the ways that stop
the guard, the one that gives up the fewest features is taken, then the one first in the
manifest's order, and the next guard is read on what is left. A reduction that no way rescues,
or that only giving up a feature the set keeps does, is no build and is not listed. So the
guards are the crate's own statement of what it refuses, read where they are written, and no
list beside them repeats them.

A guard is read without a target: one that names one (`unix`, `target_os = ".."`, a `cfg` the
build sets) fires only where its features alone decide that it fires, since the configurations
are the same on every host that plans them; and a dependency declared for a target is followed
whatever the target, as a host build takes them all.

What this does not reach, stated: a guard a macro expands, or one in a build dependency, is not
read, and a configuration it refuses is reported refused by the lanes that build it. And a link
into a DEPENDENCY's item that a forwarded feature
(`dep/x`) gates, when the crate names no cfg of its own on that feature. Telling those apart
would make a forwarded feature part of the identity, and measured when this was written that is
1188 configurations across the workspace instead of 525, `wz` alone 587 instead of 25. The links a dependency's own
docs carry are measured in the dependency; the residue is a crate's links INTO it.

Usage:
    doc_feature_sets.py <crate>            one line per largest set: `<label> <cargo argument>...`
    doc_feature_sets.py --reduced <crate>  the same, one line per reduced configuration
    doc_feature_sets.py --clippy <crate>   one line per largest set: `<label>`, the target
                                           selectors it builds, then its cargo arguments
    doc_feature_sets.py --tests <crate>    one line per largest set: `<label>`, then the
                                           `cargo test` arguments that list its tests; the label
                                           alone for a set whose targets build no test
    doc_feature_sets.py --selftest
Exit: 0 sets printed; 1 usage or the workspace could not be read; 2 the manifest is wrong.
"""

from __future__ import annotations

import functools
import json
import re
import subprocess
import sys
from collections import deque
from collections.abc import Callable
from itertools import combinations
from pathlib import Path

ALL_FEATURES = "--all-features"
NO_DEFAULT_FEATURES = "--no-default-features"
METADATA_KEY = "wz-docs"
TARGETS_KEY = "clippy-targets"
KEEPS_KEY = "keeps"
ALL_TARGETS = "--all-targets"
# The cargo target selectors a set may narrow its targets to.
TARGET_SELECTORS = (ALL_TARGETS, "--lib", "--bins", "--tests", "--examples", "--benches")
# The selectors that build a target in test mode, so `cargo test --list` lists what they build.
# `--lib`, `--bins` and `--examples` build a target as it is packaged, with no test compiled in it.
TEST_SELECTORS = ("--tests", "--benches")
# The cargo targets `cargo doc` documents.
DOCUMENTED_KINDS = {"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro", "bin"}
CFG_FEATURE = re.compile(r'feature\s*=\s*"([^"]+)"')
BUILD_SCRIPT_FEATURE = re.compile(r"CARGO_FEATURE_([A-Z0-9_]+)")
# Where a guard starts: an outer `cfg` at the start of a line.
GUARD_CFG = re.compile(r"^[ \t]*#\[cfg\(", re.M)
# The spellings of the macro a guard's `cfg` gates.
GUARD_CALLS = (
    "compile_error!",
    "::core::compile_error!",
    "core::compile_error!",
    "::std::compile_error!",
    "std::compile_error!",
)
CFG_TOKEN = re.compile(r'\s*(?:([A-Za-z_][A-Za-z0-9_]*)|("(?:[^"\\]|\\.)*")|([(),=]))')
LINE_COMMENT = re.compile(r"//[^\n]*")
OUTER_ATTRIBUTE = re.compile(r"#\[")
INNER_CFG = re.compile(r"^[ \t]*#!\[cfg\(", re.M)
DECLARATION = re.compile(r"(?:pub(?:\([^)\n]*\))?[ \t]+)?mod[ \t]+([A-Za-z_][A-Za-z0-9_]*)[ \t]*;")
LINE_START = re.compile(r"^", re.M)
PATH_ATTRIBUTE = re.compile(r'path\s*=\s*"([^"]+)"')
# The cargo targets a dependency's build compiles.
LIBRARY_KINDS = {"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"}
# The most features of one guard whose every combination is tried; a guard naming more is
# stopped by switching all of them off.
GUARD_FEATURES_TRIED = 10


class ManifestError(Exception):
    """The sets a manifest declares do not describe a documentable crate."""


def implied_features(features: dict[str, list[str]], name: str) -> set[str]:
    """`name` and every feature of the same crate it turns on, through the manifest.

    An entry is another feature of this crate only when it is a bare name that the map holds.
    `dep:x`, `x/f` and `x?/f` reach into a dependency and cannot turn on a feature of this crate.
    """
    seen: set[str] = set()
    stack = [name]
    while stack:
        current = stack.pop()
        if current in seen:
            continue
        seen.add(current)
        for entry in features.get(current, []):
            if entry in features:
                stack.append(entry)
    return seen


def feature_set(features: dict[str, list[str]], except_: list[str]) -> list[str]:
    """Every feature that does not reach one of `except_`, in the manifest's order."""
    unknown = [e for e in except_ if e not in features]
    if unknown:
        raise ManifestError(
            f"a set gives up {unknown}, which the crate does not have as a feature"
        )
    given_up = set(except_)
    return [
        name
        for name in features
        if not (implied_features(features, name) & given_up)
    ]


def entry_targets(entry: dict) -> list[str]:
    """The target selectors a declared set builds: its `clippy-targets`, or every target."""
    if TARGETS_KEY not in entry:
        return [ALL_TARGETS]
    targets = entry[TARGETS_KEY]
    if (
        not isinstance(targets, list)
        or not targets
        or any(t not in TARGET_SELECTORS for t in targets)
        or len(set(targets)) != len(targets)
        or (ALL_TARGETS in targets and len(targets) > 1)
    ):
        raise ManifestError(
            f"the set {entry.get('name')!r} declares {TARGETS_KEY} {targets!r}; want a non-empty "
            f"list of distinct selectors from {list(TARGET_SELECTORS)}, {ALL_TARGETS} alone"
        )
    return list(targets)


def entry_keeps(entry: dict, members: list[str]) -> list[str]:
    """The features a declared set keeps in every reduction: its `keeps`, or none."""
    keeps = entry.get(KEEPS_KEY, [])
    if (
        not isinstance(keeps, list)
        or any(not isinstance(k, str) or k not in members for k in keeps)
        or len(set(keeps)) != len(keeps)
    ):
        raise ManifestError(
            f"the set {entry.get('name')!r} declares {KEEPS_KEY} {keeps!r}; want a list of "
            "distinct features the set holds"
        )
    return list(keeps)


def documentation_sets(package: dict) -> list[tuple[str, list[str]]]:
    """`[(set name, [feature, ...])]` for a package, or `[]` when it documents once."""
    config = (package.get("metadata") or {}).get(METADATA_KEY)
    if config is None:
        return []
    features: dict[str, list[str]] = package["features"]
    declared = config.get("feature-sets")
    if not declared:
        raise ManifestError(f"[package.metadata.{METADATA_KEY}] declares no feature-sets")

    sets: list[tuple[str, list[str]]] = []
    names: set[str] = set()
    for entry in declared:
        name = entry.get("name")
        if not name or name in names:
            raise ManifestError(f"a feature set is unnamed or named twice: {name!r}")
        names.add(name)
        entry_targets(entry)
        members = feature_set(features, list(entry.get("except", [])))
        entry_keeps(entry, members)
        sets.append((name, members))

    # A feature in no set is either named as refused or is a hole. Both directions are checked,
    # as the budget of this lane is: a refusal that a set now holds is stale, and says so.
    refused = list(config.get("refused", []))
    covered = set().union(*(set(members) for _, members in sets))
    missing = [name for name in features if name not in covered]
    holes = [name for name in missing if name not in refused]
    if holes:
        raise ManifestError(
            f"{len(holes)} feature(s) lie in no set and are not named in `refused`, so their "
            f"docs are built by nobody: {holes[:12]}{' ...' if len(holes) > 12 else ''}"
        )
    stale = [name for name in refused if name not in missing]
    if stale:
        raise ManifestError(
            f"`refused` names {stale}, which a set holds or the crate lacks; drop them"
        )
    return sets


def largest_sets(package: dict) -> list[tuple[str, list[str]]]:
    """The declared sets, or the one set of every feature when the crate declares none."""
    return documentation_sets(package) or [("all", list(package["features"]))]


def features_argument(members: list[str]) -> list[str]:
    """Cargo arguments that enable exactly `members`.

    `--no-default-features`, because `default` is a feature like any other here: a set that gives
    it up (it reaches a given-up feature) must not get it back from cargo.
    """
    return [NO_DEFAULT_FEATURES, f"--features={','.join(members)}"]


def cargo_arguments(package: dict) -> list[tuple[str, list[str]]]:
    """`[(label, cargo arguments)]`, one per largest configuration of the crate."""
    sets = documentation_sets(package)
    if not sets:
        return [("all", [ALL_FEATURES])]
    return [(name, features_argument(members)) for name, members in sets]


def declared_targets(package: dict) -> dict[str, list[str]]:
    """`set name -> target selectors` for every largest set of the package: `all` and every
    target for a crate that declares no set."""
    if not documentation_sets(package):
        return {"all": [ALL_TARGETS]}
    entries = package["metadata"][METADATA_KEY]["feature-sets"]
    return {entry["name"]: entry_targets(entry) for entry in entries}


def declared_keeps(package: dict) -> dict[str, list[str]]:
    """`set name -> features every reduction of it keeps` for every largest set of the package:
    none for `all` when the crate declares no set."""
    sets = documentation_sets(package)
    if not sets:
        return {"all": []}
    entries = package["metadata"][METADATA_KEY]["feature-sets"]
    return {
        entry["name"]: entry_keeps(entry, members)
        for entry, (_, members) in zip(entries, sets)
    }


def clippy_arguments(package: dict) -> list[tuple[str, list[str]]]:
    """`[(label, cargo arguments)]` a lane that builds each largest configuration's targets runs:
    the target selectors the set declares, then its features."""
    targets = declared_targets(package)
    return [(label, targets[label] + args) for label, args in cargo_arguments(package)]


def test_selectors(targets: list[str]) -> list[str] | None:
    """The `cargo test` selectors that list the tests a set's `targets` build: none for every
    target (`cargo test`'s own, as the census always listed), the test-mode selectors of a
    narrowed set, and `None` for a set whose targets build no test."""
    if targets == [ALL_TARGETS]:
        return []
    return [t for t in targets if t in TEST_SELECTORS] or None


def test_arguments(package: dict) -> list[tuple[str, list[str] | None]]:
    """`[(label, cargo test arguments)]`, one per largest configuration; `None` for a set that
    builds no test, which the census reads as a set with nothing to list."""
    targets = declared_targets(package)
    listed: list[tuple[str, list[str] | None]] = []
    for label, args in cargo_arguments(package):
        selectors = test_selectors(targets[label])
        listed.append((label, None if selectors is None else selectors + args))
    return listed


def documented_sources(package: dict) -> list[Path]:
    """The Rust sources of the targets `cargo doc` documents, and the build script."""
    files: set[Path] = set()
    for target in package["targets"]:
        src = Path(target["src_path"])
        if "custom-build" in target["kind"]:
            files.add(src)
        elif DOCUMENTED_KINDS & set(target["kind"]):
            files.update(src.parent.rglob("*.rs"))
    return sorted(files)


def named_features(features: dict[str, list[str]], texts: list[str]) -> set[str]:
    """The features of `features` that the source `texts` name, as a cfg or as a build script's
    `CARGO_FEATURE_` variable."""
    by_env = {name.upper().replace("-", "_"): name for name in features}
    named: set[str] = set()
    for text in texts:
        named.update(n for n in CFG_FEATURE.findall(text) if n in features)
        named.update(by_env[n] for n in BUILD_SCRIPT_FEATURE.findall(text) if n in by_env)
    return named


Predicate = tuple


def parse_cfg(text: str) -> Predicate:
    """A `cfg` predicate as a tree: `("feature", name)`, `("other", text)` for every other
    option, `("all", args)`, `("any", args)` and `("not", (arg,))`. ValueError when it is none."""
    source = LINE_COMMENT.sub("", text).strip()
    tokens: list[tuple[str, str]] = []
    position = 0
    while position < len(source):
        match = CFG_TOKEN.match(source, position)
        if match is None or match.end() == position:
            raise ValueError(f"cannot read the cfg {text.strip()!r}")
        word, literal, punct = match.groups()
        if word is not None:
            tokens.append(("word", word))
        elif literal is not None:
            tokens.append(("text", literal[1:-1]))
        else:
            tokens.append(("punct", punct))
        position = match.end()

    def take(at: int) -> tuple[Predicate, int]:
        kind, value = tokens[at]
        if kind != "word":
            raise ValueError(f"cannot read the cfg {text.strip()!r}")
        following = tokens[at + 1] if at + 1 < len(tokens) else None
        if following == ("punct", "("):
            args: list[Predicate] = []
            at += 2
            while tokens[at] != ("punct", ")"):
                arg, at = take(at)
                args.append(arg)
                if tokens[at] == ("punct", ","):
                    at += 1
                elif tokens[at] != ("punct", ")"):
                    raise ValueError(f"cannot read the cfg {text.strip()!r}")
            if value in ("all", "any"):
                return (value, tuple(args)), at + 1
            if value == "not" and len(args) == 1:
                return ("not", (args[0],)), at + 1
            raise ValueError(f"cannot read the cfg {text.strip()!r}")
        if following == ("punct", "="):
            literal = tokens[at + 2]
            if literal[0] != "text":
                raise ValueError(f"cannot read the cfg {text.strip()!r}")
            if value == "feature":
                return ("feature", literal[1]), at + 3
            return ("other", f'{value} = "{literal[1]}"'), at + 3
        return ("other", value), at + 1

    try:
        predicate, end = take(0)
    except IndexError:
        raise ValueError(f"cannot read the cfg {text.strip()!r}") from None
    if end != len(tokens):
        raise ValueError(f"cannot read the cfg {text.strip()!r}")
    return predicate


def evaluate(predicate: Predicate, on: set[str]) -> bool | None:
    """Whether `predicate` holds where the features `on` are: `None` where an option that is no
    feature decides it, which a build that names no target cannot tell."""
    kind, value = predicate
    if kind == "feature":
        return value in on
    if kind == "other":
        return None
    values = [evaluate(arg, on) for arg in value]
    if kind == "not":
        return None if values[0] is None else not values[0]
    if kind == "all":
        if False in values:
            return False
        return None if None in values else True
    if True in values:
        return True
    return None if None in values else False


def predicate_features(predicate: Predicate) -> set[str]:
    """Every feature `predicate` names."""
    kind, value = predicate
    if kind == "feature":
        return {value}
    if kind == "other":
        return set()
    return set().union(*(predicate_features(arg) for arg in value))


def closing_parenthesis(text: str, opening: int) -> int | None:
    """Where the parenthesis at `opening` closes, past the string literals between."""
    depth = 0
    at = opening
    while at < len(text):
        char = text[at]
        if char == '"':
            at += 1
            while at < len(text) and text[at] != '"':
                at += 2 if text[at] == "\\" else 1
        elif char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth == 0:
                return at
        at += 1
    return None


def guards(text: str) -> list[Predicate]:
    """The `cfg` of every guard `text` holds: a `#[cfg(..)]` whose item is `compile_error!`,
    with only blanks and line comments between."""
    found: list[Predicate] = []
    for match in GUARD_CFG.finditer(text):
        opening = match.end() - 1
        closing = closing_parenthesis(text, opening)
        if closing is None or text[closing + 1 : closing + 2] != "]":
            continue
        after = closing + 2
        while True:
            stripped = len(text) - len(text[after:].lstrip())
            if text.startswith("//", stripped):
                newline = text.find("\n", stripped)
                after = len(text) if newline < 0 else newline
                continue
            after = stripped
            break
        if text.startswith(GUARD_CALLS, after):
            found.append(parse_cfg(text[opening + 1 : closing]))
    return found


def attribute_end(text: str, start: int) -> int | None:
    """Where the attribute that opens at `start` (its `#`) ends, past its `]`."""
    depth = 0
    at = start + 1
    while at < len(text):
        char = text[at]
        if char == '"':
            at += 1
            while at < len(text) and text[at] != '"':
                at += 2 if text[at] == "\\" else 1
        elif char in "([":
            depth += 1
        elif char in ")]":
            depth -= 1
            if depth == 0:
                return at + 1 if char == "]" else None
        at += 1
    return None


def attribute_spans(text: str) -> dict[int, tuple[int, str]]:
    """`{where an outer attribute ends: (where it starts, what its brackets hold)}`."""
    spans: dict[int, tuple[int, str]] = {}
    for match in OUTER_ATTRIBUTE.finditer(text):
        start = match.end() - 2
        end = attribute_end(text, start)
        if end is not None:
            spans[end] = (start, text[start + 2 : end - 1])
    return spans


def attributes_above(text: str, spans: dict[int, tuple[int, str]], at: int) -> list[str]:
    """What the brackets of each attribute of the item at `at` hold, nearest first: the
    attributes directly above it, comments and blanks between."""
    found: list[str] = []
    while True:
        end = at
        while end > 0 and text[end - 1] in " \t\r\n":
            end -= 1
        line_start = text.rfind("\n", 0, end) + 1
        if text[line_start:end].lstrip().startswith("//"):
            at = line_start
            continue
        if end not in spans:
            return found
        start, inner = spans[end]
        found.append(inner)
        at = start


def module_declarations(text: str) -> list[tuple[int, str]]:
    """`(where it starts, x)` of every `mod x;` that starts its line, or follows attributes
    that do."""
    found: list[tuple[int, str]] = []
    for line in LINE_START.finditer(text):
        at = line.start()
        while text.startswith((" ", "\t"), at):
            at += 1
        while text.startswith("#[", at):
            end = attribute_end(text, at)
            if end is None:
                break
            at = end
            while text.startswith((" ", "\t"), at):
                at += 1
        declaration = DECLARATION.match(text, at)
        if declaration is not None:
            found.append((at, declaration.group(1)))
    return found


def cfg_of(inner: str) -> Predicate | None:
    """The predicate of an attribute that is a `cfg`, from what its brackets hold."""
    stripped = inner.strip()
    if stripped.startswith("cfg") and stripped[3:].lstrip().startswith("("):
        opening = stripped.index("(")
        closing = closing_parenthesis(stripped, opening)
        if closing is not None and not stripped[closing + 1 :].strip():
            return parse_cfg(stripped[opening + 1 : closing])
    return None


def path_of(inner: str) -> str | None:
    """The file a `path = ".."` attribute names."""
    match = PATH_ATTRIBUTE.fullmatch(inner.strip())
    return match.group(1) if match else None


def module_guards(read: Callable[[Path], str | None], root: Path) -> list[Predicate]:
    """The guards of the module tree under `root`, each under the `cfg` of every module it is
    in (an outer `#[cfg]` on a `mod x;`, an inner `#![cfg]` of the file): a guard in a module
    a build leaves out fires in none of its builds. A module's file is found as rustc finds it,
    `#[path]` first."""
    found: list[Predicate] = []
    seen: set[Path] = set()
    work: list[tuple[Path, list[Predicate], bool]] = [(root, [], True)]
    while work:
        path, gate, owns_directory = work.pop()
        if path in seen:
            continue
        seen.add(path)
        text = read(path)
        if text is None:
            continue
        for match in INNER_CFG.finditer(text):
            closing = closing_parenthesis(text, match.end() - 1)
            if closing is not None:
                gate = [*gate, parse_cfg(text[match.end() : closing])]
        found.extend(("all", (*gate, guard)) for guard in guards(text))
        spans = attribute_spans(text)
        directory = path.parent if owns_directory else path.parent / path.stem
        for at, name in module_declarations(text):
            above = attributes_above(text, spans, at)
            cfgs = [p for p in (cfg_of(inner) for inner in above) if p is not None]
            named = [p for p in (path_of(inner) for inner in above) if p is not None]
            inner_gate = [*gate, *cfgs]
            if named:
                work.append((path.parent / named[0], inner_gate, True))
                continue
            work.append((directory / name / "mod.rs", inner_gate, True))
            work.append((directory / f"{name}.rs", inner_gate, False))
    return found


def read_file(path: Path) -> str | None:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None


def tree_guards(package: dict, built: bool) -> list[Predicate]:
    """The guards a build compiles of `package`: its library's, and its binaries' when it is the
    package built (`built`), as the disk holds them."""
    kinds = DOCUMENTED_KINDS if built else LIBRARY_KINDS
    found: list[Predicate] = []
    for target in package["targets"]:
        if kinds & set(target["kind"]):
            found.extend(module_guards(read_file, Path(target["src_path"])))
    return found


class Workspace:
    """The workspace members a build of one of them compiles, with the features each gets, and
    the guards each states.

    `packages` are `cargo metadata --no-deps`'s; `guards_of(package, built)` gives the guards a
    build compiles of a package, `built` where it is the package built and not a dependency. A
    dependency that is not a member compiles nothing a guard here reads, and is not followed.
    """

    def __init__(
        self, packages: list[dict], guards_of: Callable[[dict, bool], list[Predicate]]
    ) -> None:
        self.packages = {package["name"]: package for package in packages}
        self._guards_of = guards_of
        self._guards: dict[tuple[str, bool], list[Predicate]] = {}
        self._dependencies: dict[str, dict[str, list[dict]]] = {}

    def guards(self, name: str, built: bool) -> list[Predicate]:
        """The guards of member `name`, in the order its sources hold them."""
        if (name, built) not in self._guards:
            try:
                self._guards[(name, built)] = self._guards_of(self.packages[name], built)
            except ValueError as error:
                raise ManifestError(f"{name}: {error}") from error
        return self._guards[(name, built)]

    def dependencies(self, name: str) -> dict[str, list[dict]]:
        """Member `name`'s normal dependencies by the name its features use for them. One
        declared for a target is taken unless its `cfg` holds on none."""
        if name not in self._dependencies:
            by_key: dict[str, list[dict]] = {}
            for dependency in self.packages[name].get("dependencies", []):
                if dependency.get("kind") is not None:
                    continue
                target = dependency.get("target")
                if target and target.startswith("cfg(") and target.endswith(")"):
                    if evaluate(parse_cfg(target[4:-1]), set()) is False:
                        continue
                key = dependency.get("rename") or dependency["name"]
                by_key.setdefault(key, []).append(dependency)
            self._dependencies[name] = by_key
        return self._dependencies[name]

    def activation(
        self, root: str, features: list[str], weak: dict[str, set[str]] | None = None
    ) -> tuple[dict[str, set[str]], dict[str, set[str]]]:
        """`({member: its features on}, {member: the dependencies it enables})` for a build of
        `root` with exactly `features`. A `dep?/x` turns `x` on where the dependency is enabled,
        or where `weak` holds it enabled: a build of one feature asked what it contributes to a
        build `weak` describes."""
        on: dict[str, set[str]] = {}
        enabled: dict[str, set[str]] = {}
        waiting: dict[tuple[str, str], list[str]] = {}
        work: deque[tuple[str, ...]] = deque()

        def start(name: str) -> None:
            if name in on:
                return
            on[name] = set()
            enabled[name] = set()
            for key, declared in self.dependencies(name).items():
                if not all(dependency.get("optional") for dependency in declared):
                    work.append(("dependency", name, key))

        start(root)
        work.extend(("feature", root, feature) for feature in features)
        while work:
            step = work.popleft()
            if step[0] == "feature":
                _, name, feature = step
                own = self.packages[name]["features"]
                if feature not in own or feature in on[name]:
                    continue
                on[name].add(feature)
                for entry in own[feature]:
                    if entry.startswith("dep:"):
                        work.append(("dependency", name, entry[4:]))
                    elif "/" in entry:
                        key, inner = entry.split("/", 1)
                        if key.endswith("?"):
                            key = key[:-1]
                            if key in enabled[name] or key in (weak or {}).get(name, set()):
                                work.append(("dependency", name, key))
                                work.append(("inner", name, key, inner))
                            else:
                                waiting.setdefault((name, key), []).append(inner)
                        else:
                            work.append(("dependency", name, key))
                            work.append(("inner", name, key, inner))
                    elif entry in own:
                        work.append(("feature", name, entry))
                    else:
                        work.append(("dependency", name, entry))
            elif step[0] == "dependency":
                _, name, key = step
                declared = self.dependencies(name).get(key, [])
                if not declared or key in enabled[name]:
                    continue
                enabled[name].add(key)
                for dependency in declared:
                    member = dependency["name"]
                    if member not in self.packages:
                        continue
                    start(member)
                    if dependency.get("uses_default_features", True):
                        work.append(("feature", member, "default"))
                    work.extend(("feature", member, f) for f in dependency.get("features", []))
                for inner in waiting.pop((name, key), []):
                    work.append(("inner", name, key, inner))
            else:
                _, name, key, inner = step
                for dependency in self.dependencies(name).get(key, []):
                    if dependency["name"] in self.packages:
                        start(dependency["name"])
                        work.append(("feature", dependency["name"], inner))
        return on, enabled

    def settle(self, root: str, kept: list[str], keeps: set[str]) -> list[str] | None:
        """`kept` less the least that leaves no guard of the build firing, or `None` when no
        giving up that spares `keeps` does (the module docstring says which is the least)."""
        order = {name: index for index, name in enumerate(self.packages[root]["features"])}
        dead: set[frozenset[str]] = set()

        def walk(current: list[str]) -> list[str] | None:
            if frozenset(current) in dead:
                return None
            on, enabled = self.activation(root, current)
            firing = [
                (name, guard)
                for name in sorted(on)
                for guard in self.guards(name, name == root)
                if evaluate(guard, on[name]) is True
            ]
            if not firing:
                return current
            base, _ = self.activation(root, [], enabled)

            def switchable(name: str, guard: Predicate) -> list[str]:
                return sorted(
                    f
                    for f in predicate_features(guard)
                    if f in on[name] and f not in base.get(name, set())
                )

            if any(not switchable(name, guard) for name, guard in firing):
                dead.add(frozenset(current))
                return None
            name, guard = firing[0]
            atoms = switchable(name, guard)
            singles = {f: self.activation(root, [f], enabled)[0] for f in current}
            if len(atoms) > GUARD_FEATURES_TRIED:
                choices = [tuple(atoms)]
            else:
                choices = [c for size in range(1, len(atoms) + 1) for c in combinations(atoms, size)]
            options: dict[frozenset[str], list[str]] = {}
            for chosen in choices:
                removal = frozenset(
                    f for f in current if any(a in singles[f].get(name, set()) for a in chosen)
                )
                if not removal or removal & keeps or removal in options:
                    continue
                rest = [f for f in current if f not in removal]
                after, _ = self.activation(root, rest)
                if name in after and evaluate(guard, after[name]) is True:
                    continue
                options[removal] = rest
            for removal in sorted(options, key=lambda r: (len(r), sorted(order[f] for f in r))):
                settled = walk(options[removal])
                if settled is not None:
                    return settled
            dead.add(frozenset(current))
            return None

        return walk(list(kept))



def reduced_points(
    package: dict, named: set[str], workspace: Workspace
) -> list[tuple[str, str, list[str], list[str]]]:
    """`[(label, largest set, given up, kept)]`: every largest set without one feature it holds,
    one per distinct compiled crate.

    `named` is what decides which items the crate compiles; a reduced set whose named features are
    those of a largest set, or of a reduced set already listed, is dropped. `given up` names every
    feature whose giving up compiles that crate: the one in the label, then those whose reduced
    set was dropped as its duplicate. A reader that asks "which configuration gives up `g`" finds
    `g` there even when another feature's label stands for it.

    A reduction that would leave out a feature its set keeps (`keeps`) is not listed: the set
    without that feature is no build, and the other set's reductions measure what it compiles.
    `kept` is what is left once the guards of `workspace` are settled (`Workspace.settle`), and
    a reduction they leave no build of is not listed either.
    """
    features: dict[str, list[str]] = package["features"]
    largest = largest_sets(package)
    keeps = declared_keeps(package)

    def identity(members: list[str]) -> frozenset[str]:
        return frozenset(named.intersection(members))

    largest_identities = {identity(members) for _, members in largest}
    by_identity: dict[frozenset[str], tuple[str, str, list[str], list[str]]] = {}
    reduced: list[tuple[str, str, list[str], list[str]]] = []
    for set_name, members in largest:
        for given_up in members:
            if given_up not in named:
                continue
            kept = [f for f in members if given_up not in implied_features(features, f)]
            if not set(keeps[set_name]).issubset(kept):
                continue
            settled = workspace.settle(package["name"], kept, set(keeps[set_name]))
            if settled is None:
                continue
            kept = settled
            key = identity(kept)
            if key in largest_identities:
                continue
            if key in by_identity:
                aliases = by_identity[key][2]
                if given_up not in aliases:
                    aliases.append(given_up)
                continue
            point = (f"{set_name}-without-{given_up}", set_name, [given_up], kept)
            by_identity[key] = point
            reduced.append(point)
    return reduced


def reduced_sets(
    package: dict, named: set[str], workspace: Workspace
) -> list[tuple[str, list[str]]]:
    """Every largest set without one feature it holds, one per distinct compiled crate:
    `reduced_points` without the provenance."""
    return [(label, kept) for label, _, _, kept in reduced_points(package, named, workspace)]


def read_sources(package: dict) -> list[str]:
    """The texts of `documented_sources(package)`, as the disk holds them."""
    return [
        path.read_text(encoding="utf-8", errors="replace")
        for path in documented_sources(package)
    ]


def reduced_arguments(package: dict) -> list[tuple[str, list[str]]]:
    """`[(label, cargo arguments)]`, one per reduced configuration of the crate."""
    named = named_features(package["features"], read_sources(package))
    return [
        (name, features_argument(kept))
        for name, kept in reduced_sets(package, named, tree_workspace())
    ]


@functools.cache
def workspace_packages() -> tuple[dict, ...]:
    """Every workspace member, as `cargo metadata --no-deps` describes it."""
    crates_dir = Path(__file__).resolve().parents[2] / "crates"
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=crates_dir,
        capture_output=True,
        text=True,
        check=False,
    )
    if out.returncode != 0:
        print(f"doc-feature-sets: cargo metadata failed: {out.stderr.strip()}", file=sys.stderr)
        raise SystemExit(1)
    return tuple(json.loads(out.stdout)["packages"])


@functools.cache
def tree_workspace() -> Workspace:
    """The workspace of this tree, its guards read from the disk."""
    return Workspace(list(workspace_packages()), tree_guards)


def workspace_package(crate: str) -> dict:
    for package in workspace_packages():
        if package["name"] == crate:
            return package
    print(f"doc-feature-sets: {crate} is not a workspace member", file=sys.stderr)
    raise SystemExit(1)


def selftest_guards() -> None:
    """The guards: how a `cfg` is read, which items are guards, and what a reduction gives up
    with its feature so that none fires."""
    assert parse_cfg('all(feature = "a", not(any(unix, target_os = "linux")),)') == (
        "all",
        (
            ("feature", "a"),
            ("not", (("any", (("other", "unix"), ("other", 'target_os = "linux"'))),)),
        ),
    )
    on = {"a"}
    assert evaluate(parse_cfg('all(feature = "a", not(feature = "b"))'), on) is True
    assert evaluate(parse_cfg('all(feature = "a", not(target_os = "linux"))'), on) is None
    assert evaluate(parse_cfg('any(feature = "a", unix)'), on) is True
    assert evaluate(parse_cfg('all(feature = "b", unix)'), on) is False
    assert evaluate(parse_cfg("any()"), on) is False and evaluate(parse_cfg("all()"), on) is True
    for bad in ('all(feature = "a"', "feature =", 'nope(feature = "a")', "not(unix, windows)", "all() b"):
        try:
            parse_cfg(bad)
        except ValueError:
            pass
        else:
            raise AssertionError(f"read the cfg {bad!r}")

    # A guard is a cfg whose item is `compile_error!`, comments between; a cfg of another item,
    # one in a doc comment and a macro's name inside a string are not.
    text = "\n".join(
        [
            "#[cfg(all(",
            '    feature = "mat", // the policies',
            '    not(any(feature = "tls", feature = "quic"))',
            "))]",
            "// why it is refused",
            'compile_error!("refused");',
            '#[cfg(feature = "tls")]',
            "mod tls;",
            '/// #[cfg(feature = "doc")] compile_error!("in a doc comment");',
            '    #[cfg(feature = "inner")]',
            '    ::core::compile_error!("indented, by path");',
            '#[cfg(feature = "s")] const S: &str = "compile_error!(";',
        ]
    )
    found = guards(text)
    assert found == [
        parse_cfg('all(feature = "mat", not(any(feature = "tls", feature = "quic")))'),
        ("feature", "inner"),
    ], found

    # A guard is read under the cfg of every module it is in, its file found as rustc finds it;
    # a file no module declares is not read.
    tree = {
        Path("c/src/lib.rs"): "\n".join(
            [
                '#[cfg(feature = "posix")]',
                "mod posix;",
                "#[cfg(windows)] mod win;",
                '#[cfg(feature = "x")]',
                "// the odd one",
                '#[path = "other/odd.rs"]',
                "pub(crate) mod odd;",
                "mod plain;",
                '#[cfg(feature = "a")]',
                'compile_error!("root");',
            ]
        ),
        Path("c/src/posix.rs"): "mod inner;\n",
        Path("c/src/posix/inner.rs"): '#[cfg(not(feature = "alloc"))]\ncompile_error!("inner");\n',
        Path("c/src/win/mod.rs"): '#[cfg(not(feature = "alloc"))]\ncompile_error!("win");\n',
        Path("c/src/other/odd.rs"): '#![cfg(feature = "y")]\n#[cfg(feature = "b")]\ncompile_error!("odd");\n',
        Path("c/src/plain.rs"): "// nothing\n",
        Path("c/src/orphan.rs"): '#[cfg(feature = "b")]\ncompile_error!("orphan");\n',
    }
    walked = module_guards(tree.get, Path("c/src/lib.rs"))
    expected = [
        ("all", (("feature", "a"),)),
        ("all", (("feature", "posix"), ("not", (("feature", "alloc"),)))),
        ("all", (("other", "windows"), ("not", (("feature", "alloc"),)))),
        ("all", (("feature", "x"), ("feature", "y"), ("feature", "b"))),
    ]
    assert sorted(map(repr, walked)) == sorted(map(repr, expected)), walked
    # Without `alloc` the posix module's guard fires and the Windows module's does not.
    assert [evaluate(p, {"posix"}) for p in expected[1:3]] == [True, None]

    # Giving up `mat` takes the links that reach it, and the guard then refuses `roots` with no
    # link to read it: `roots` is given up with it. Giving up `roots` is the same build.
    tls_features = {
        "link": [],
        "tls": ["mat", "roots"],
        "quic": ["mat", "roots"],
        "mat": [],
        "roots": [],
        "other": [],
    }
    tls_crate = {"name": "tls-crate", "features": tls_features}
    tls_guard = "\n".join(
        [
            '#[cfg(all(any(feature = "mat", feature = "roots"), not(any(feature = "tls", '
            'feature = "quic"))))]',
            'compile_error!("a TLS policy with no TLS link");',
        ]
    )
    guarded = Workspace([tls_crate], lambda p, built: guards(tls_guard))
    points = reduced_points(tls_crate, set(tls_features), guarded)
    assert [(label, given, kept) for label, _, given, kept in points] == [
        ("all-without-link", ["link"], ["tls", "quic", "mat", "roots", "other"]),
        ("all-without-tls", ["tls"], ["link", "quic", "mat", "roots", "other"]),
        ("all-without-quic", ["quic"], ["link", "tls", "mat", "roots", "other"]),
        ("all-without-mat", ["mat", "roots"], ["link", "other"]),
        ("all-without-other", ["other"], ["link", "tls", "quic", "mat", "roots"]),
    ], points

    # A dependency's guard: giving up `lock` takes the clock's `sync`, and `ring` and `hlc`
    # then take a lock the clock has not. Switching `ring` off gives up `events` alone, which
    # also leaves the clock out, so `hlc`'s weak `clock?/hlc` turns nothing on: the fewest.
    abi = {
        "name": "abi",
        "features": {
            "lock": ["clock?/sync"],
            "events": ["dep:clock", "clock/ring"],
            "hlc": ["clock?/hlc"],
            "default": ["lock", "events"],
            "quiet": [],
        },
        "dependencies": [
            {
                "name": "clock",
                "rename": None,
                "kind": None,
                "optional": True,
                "uses_default_features": False,
                "features": [],
                "target": None,
            }
        ],
    }
    clock = {"name": "clock", "features": {"sync": [], "ring": [], "hlc": [], "std": []}}
    clock_guard = "\n".join(
        [
            '#[cfg(all(any(feature = "ring", feature = "hlc"), not(any(feature = "std", '
            'feature = "sync"))))]',
            'compile_error!("takes the lock");',
        ]
    )
    sources = {"clock": clock_guard}
    graph = Workspace([abi, clock], lambda p, built: guards(sources.get(p["name"], "")))
    on, _ = graph.activation("abi", ["events", "hlc"])
    assert on == {"abi": {"events", "hlc"}, "clock": {"ring", "hlc"}}, on
    on, _ = graph.activation("abi", ["hlc"])
    assert on == {"abi": {"hlc"}}, on
    without_lock = dict(reduced_sets(abi, {"lock", "events", "hlc", "quiet"}, graph))
    assert without_lock["all-without-lock"] == ["hlc", "quiet"], without_lock
    unchecked = dict(
        reduced_sets(abi, {"lock", "events", "hlc", "quiet"}, Workspace([abi], lambda p, built: []))
    )
    assert unchecked["all-without-lock"] == ["events", "hlc", "quiet"], unchecked

    # A dependency declared for a target is followed unless its cfg holds on none.
    edges = {
        "name": "edges",
        "features": {},
        "dependencies": [
            {"name": "clock", "kind": None, "optional": False, "features": ["ring"],
             "uses_default_features": False, "target": "cfg(unix)"},
            {"name": "clock", "rename": "never", "kind": None, "optional": False,
             "features": ["hlc"], "uses_default_features": False, "target": "cfg(any())"},
            {"name": "clock", "rename": "tests", "kind": "dev", "optional": False,
             "features": ["std"], "uses_default_features": False, "target": None},
        ],
    }
    on, _ = Workspace([edges, clock], lambda p, built: []).activation("edges", [])
    assert on == {"edges": set(), "clock": {"ring"}}, on

    # A reduction a guard refuses whatever is given up is no build; nor is one only giving up a
    # kept feature rescues. A guard a target decides refuses nothing here.
    systems = {
        "name": "systems",
        "features": {"os": [], "zephyr": [], "extra": []},
        "metadata": {
            METADATA_KEY: {
                "feature-sets": [
                    {"name": "host", "except": ["zephyr"]},
                    {"name": "image", "except": ["os"]},
                ]
            }
        },
    }
    no_system = '#[cfg(not(any(feature = "os", feature = "zephyr")))]\ncompile_error!("none");'
    labels = [
        label
        for label, _ in reduced_sets(
            systems, {"os", "zephyr", "extra"}, Workspace([systems], lambda p, built: guards(no_system))
        )
    ]
    assert labels == ["host-without-extra", "image-without-extra"], labels

    def kept_a(keeps: list[str], guard: str) -> list[str]:
        package = {
            "name": "kept",
            "features": {"a": [], "b": [], "c": []},
            "metadata": {METADATA_KEY: {"feature-sets": [
                {"name": "all", "except": [], KEEPS_KEY: keeps},
            ]}},
        }
        sets = reduced_sets(
            package, {"a", "b", "c"}, Workspace([package], lambda p, built: guards(guard))
        )
        return [f"{label}={','.join(kept)}" for label, kept in sets]

    needs_b = '#[cfg(all(feature = "a", not(feature = "b")))]\ncompile_error!("a needs b");'
    assert kept_a(["a"], needs_b) == ["all-without-c=a,b"], kept_a(["a"], needs_b)
    assert kept_a([], needs_b) == ["all-without-a=b,c", "all-without-b=c", "all-without-c=a,b"], (
        kept_a([], needs_b)
    )
    on_linux = '#[cfg(all(feature = "a", not(target_os = "linux")))]\ncompile_error!("x");'
    assert kept_a([], on_linux) == ["all-without-a=b,c", "all-without-b=a,c", "all-without-c=a,b"]


def selftest() -> int:
    features = {
        "default": [],
        "tokio": ["dep:tokio"],
        "mcu-a": [],
        "mcu-b": [],
        "ap-preset": ["tokio", "extra"],
        "mcu-preset": ["mcu-a"],
        "mixed-preset": ["tokio", "mcu-a"],
        "extra": ["dep:x", "x/feat"],
    }

    # A set holds what does not reach a given-up feature, and the implication rule is real:
    # `ap-preset` and `mixed-preset` reach `tokio`.
    ap = feature_set(features, ["mcu-a", "mcu-b"])
    assert "tokio" in ap and "ap-preset" in ap and "extra" in ap, ap
    assert "mcu-a" not in ap and "mixed-preset" not in ap and "mcu-preset" not in ap, ap
    mcu = feature_set(features, ["tokio"])
    assert "mcu-preset" in mcu and "mcu-a" in mcu and "mcu-b" in mcu, mcu
    assert "ap-preset" not in mcu and "mixed-preset" not in mcu and "tokio" not in mcu, mcu

    # An entry that reaches into a dependency does not imply a feature of this crate.
    assert implied_features(features, "extra") == {"extra"}

    package = {
        "features": features,
        "metadata": {
            METADATA_KEY: {
                "feature-sets": [
                    {"name": "ap", "except": ["mcu-a", "mcu-b"]},
                    {"name": "mcu", "except": ["tokio"]},
                ]
            }
        },
    }
    # `mixed-preset` reaches both sides: it is in no set, and the manifest is refused.
    try:
        documentation_sets(package)
    except ManifestError as error:
        assert "mixed-preset" in str(error), error
    else:
        raise AssertionError("a feature in no set was accepted")

    # Naming it as refused accepts the manifest; naming one a set holds is a stale entry.
    config = package["metadata"][METADATA_KEY]
    config["refused"] = ["mixed-preset"]
    sets = documentation_sets(package)
    assert [name for name, _ in sets] == ["ap", "mcu"], sets
    config["refused"] = ["mixed-preset", "extra"]
    try:
        documentation_sets(package)
    except ManifestError as error:
        assert "extra" in str(error), error
    else:
        raise AssertionError("a stale refused entry was accepted")
    config["refused"] = ["mixed-preset"]
    arguments = cargo_arguments(package)
    assert [label for label, _ in arguments] == ["ap", "mcu"], arguments
    assert all(
        args[0] == NO_DEFAULT_FEATURES and args[1].startswith("--features=")
        for _, args in arguments
    ), arguments

    # No metadata is one build with every feature, as before.
    assert cargo_arguments({"features": features}) == [("all", [ALL_FEATURES])]
    assert clippy_arguments({"features": features}) == [("all", [ALL_TARGETS, ALL_FEATURES])]
    assert test_arguments({"features": features}) == [("all", [ALL_FEATURES])]

    # The targets. A set that declares none builds every target and its tests are listed with
    # `cargo test`'s own targets; one narrowed to its library builds no test and lists none; one
    # that names a test-mode selector lists through that selector alone.
    def targeted(lean: object) -> dict:
        return {
            "features": {"alloc": [], "slot": [], "tls": []},
            "metadata": {
                METADATA_KEY: {
                    "feature-sets": [
                        {"name": "heap", "except": ["slot"]},
                        {"name": "lean", "except": ["alloc"], TARGETS_KEY: lean},
                    ]
                }
            },
        }

    heap_features = [NO_DEFAULT_FEATURES, "--features=alloc,tls"]
    lean_features = [NO_DEFAULT_FEATURES, "--features=slot,tls"]
    lib_only = targeted(["--lib"])
    assert declared_targets(lib_only) == {"heap": [ALL_TARGETS], "lean": ["--lib"]}
    assert clippy_arguments(lib_only) == [
        ("heap", [ALL_TARGETS, *heap_features]),
        ("lean", ["--lib", *lean_features]),
    ], clippy_arguments(lib_only)
    assert test_arguments(lib_only) == [("heap", heap_features), ("lean", None)], (
        test_arguments(lib_only)
    )
    with_tests = targeted(["--lib", "--tests"])
    assert test_arguments(with_tests)[1] == ("lean", ["--tests", *lean_features]), (
        test_arguments(with_tests)
    )
    assert test_arguments(targeted(["--bins", "--examples"]))[1] == ("lean", None)
    assert test_arguments(targeted([ALL_TARGETS]))[1] == ("lean", lean_features)
    # A declaration that is not a list of distinct known selectors, or that pairs
    # `--all-targets` with another, is refused by every reader of the sets, by the set's name.
    for bad in ([], ["--lob"], ["--lib", "--lib"], [ALL_TARGETS, "--lib"], "--lib"):
        for reader in (documentation_sets, clippy_arguments, test_arguments):
            try:
                reader(targeted(bad))
            except ManifestError as error:
                assert "'lean'" in str(error) and TARGETS_KEY in str(error), error
            else:
                raise AssertionError(f"{reader.__name__} accepted {TARGETS_KEY} {bad!r}")

    # The reduced configurations. `slot` and `group` are named by the sources, `group` needs
    # `slot`, and `preset` and `forward` are named by none.
    reduce = {
        "default": ["slot"],
        "slot": [],
        "group": ["slot"],
        "preset": ["group"],
        "forward": ["dep:x", "x/feat"],
    }
    texts = [
        '#[cfg(feature = "slot")] mod a;',
        '#[cfg(all(feature = "group", not(feature = "nope")))] mod b;',
    ]
    named = named_features(reduce, texts)
    assert named == {"slot", "group"}, named
    # A build script's variable names the feature it spells.
    assert named_features(reduce, ['env::var("CARGO_FEATURE_FORWARD")']) == {"forward"}

    def unguarded(package: dict) -> Workspace:
        return Workspace([package], lambda p, built: [])

    lone = {"name": "lone", "features": reduce}
    sets = reduced_sets(lone, named, unguarded(lone))
    assert [label for label, _ in sets] == ["all-without-slot", "all-without-group"], sets
    # Giving up `slot` gives up everything that reaches it, `default` included, and cargo is
    # told so: `default` must not come back.
    without_slot = dict(sets)["all-without-slot"]
    assert without_slot == ["forward"], without_slot
    assert features_argument(without_slot) == [NO_DEFAULT_FEATURES, "--features=forward"]
    assert dict(sets)["all-without-group"] == ["default", "slot", "forward"], sets
    # A feature the sources do not name compiles no other item; with no name at all there is
    # nothing to give up.
    assert reduced_sets(lone, set(), unguarded(lone)) == []

    # Two largest sets whose reduced forms compile the same items are measured once, and a
    # reduced form equal to a largest set is not measured again.
    twin = {
        "name": "twin",
        "features": {"a": [], "b": [], "c": []},
        "metadata": {
            METADATA_KEY: {
                "feature-sets": [
                    {"name": "no-a", "except": ["a"]},
                    {"name": "no-b", "except": ["b"]},
                ]
            }
        },
    }
    labels = [label for label, _ in reduced_sets(twin, {"a", "b", "c"}, unguarded(twin))]
    assert labels == ["no-a-without-b", "no-a-without-c", "no-b-without-c"], labels
    # `no-b` without `a` keeps `c` alone, as `no-a` without `b` does: the dropped duplicate's
    # given-up feature is listed on the point that stands for it.
    points = reduced_points(twin, {"a", "b", "c"}, unguarded(twin))
    assert [(set_name, given) for _, set_name, given, _ in points] == [
        ("no-a", ["b", "a"]),
        ("no-a", ["c"]),
        ("no-b", ["c"]),
    ], points
    labels = [label for label, _ in reduced_sets(twin, {"a", "b"}, unguarded(twin))]
    assert labels == ["no-a-without-b"], labels
    # `no-b` without `a` compiles what `no-a` compiles when only `a` is named.
    assert reduced_sets(twin, {"a"}, unguarded(twin)) == []

    # A set that keeps a feature lists no reduction without it: `heap` keeps `alloc`, the one
    # form of `runtime` it holds, so neither `alloc` nor `runtime`, which `alloc` reaches, is
    # given up in it. The slot set gives both up, and the build without `runtime` is listed there.
    def selector(keeps: object) -> dict:
        return {
            "name": "selector",
            "features": {"runtime": [], "alloc": ["runtime"], "slot": ["runtime"], "tls": []},
            "metadata": {
                METADATA_KEY: {
                    "feature-sets": [
                        {"name": "heap", "except": ["slot"], KEEPS_KEY: keeps},
                        {"name": "slot", "except": []},
                    ]
                }
            },
        }

    every = {"runtime", "alloc", "slot", "tls"}
    heap_keeps = selector(["alloc"])
    kept_labels = [label for label, _ in reduced_sets(heap_keeps, every, unguarded(heap_keeps))]
    assert kept_labels == [
        "heap-without-tls",
        "slot-without-runtime",
        "slot-without-alloc",
        "slot-without-tls",
    ], kept_labels
    assert declared_keeps(selector(["alloc"])) == {"heap": ["alloc"], "slot": []}
    assert declared_keeps({"features": features}) == {"all": []}
    # Without the declaration the heap set is asked for a runtime with no form of it.
    free = selector([])
    free_labels = [label for label, _ in reduced_sets(free, every, unguarded(free))]
    assert free_labels[:2] == ["heap-without-runtime", "heap-without-alloc"], free_labels
    # A kept feature the set gives up, one the crate lacks, or a repeated one is refused.
    for bad in (["slot"], ["nope"], ["alloc", "alloc"], "alloc"):
        try:
            documentation_sets(selector(bad))
        except ManifestError as error:
            assert "'heap'" in str(error) and KEEPS_KEY in str(error), error
        else:
            raise AssertionError(f"accepted {KEEPS_KEY} {bad!r}")

    # A set that gives up a feature the crate lacks, an unnamed set and a repeated one are refused.
    for bad in (
        [{"name": "x", "except": ["nope"]}],
        [{"except": []}],
        [{"name": "x"}, {"name": "x"}],
        [],
    ):
        broken = {"features": features, "metadata": {METADATA_KEY: {"feature-sets": bad}}}
        try:
            documentation_sets(broken)
        except ManifestError:
            pass
        else:
            raise AssertionError(f"accepted {bad}")

    selftest_guards()
    print("doc-feature-sets selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    modes = {
        "--reduced": reduced_arguments,
        "--clippy": clippy_arguments,
        "--tests": test_arguments,
    }
    configurations = cargo_arguments
    if argv[:1] and argv[0] in modes:
        configurations = modes[argv[0]]
        argv = argv[1:]
    if len(argv) != 1 or argv[0].startswith("-"):
        print(__doc__, file=sys.stderr)
        return 1
    try:
        for label, arguments in configurations(workspace_package(argv[0])):
            print(" ".join([label, *(arguments or [])]))
    except ManifestError as error:
        print(f"doc-feature-sets: {argv[0]}: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
