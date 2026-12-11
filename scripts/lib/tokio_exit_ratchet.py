#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the tokio engine's exit, held as a ratchet over the workspace's manifests: what still depends on
the tokio engine may only fall, and a row that reached nothing stays there.

## The target

docs/design/tokio-engine-exit.md, section 0. The C libraries and the Rust API run on one engine, the
cooperative one, and the tokio engine's two crates leave the workspace: `wz-capi-core` (A1) and
`wz-runtime-tokio` (A2, all but the thin driver of that note's section 2.5, a crate of its own). On
the way, no feature of the three libraries reaches either crate (A6). Each step of that note's
section 3 moves rows of this table down, and writes the table in the same commit.

## The reading

The workspace's own manifests, as `cargo metadata --no-deps` reports them (it reads them as cargo
does, and resolves nothing, so it needs no registry). Two kinds of row:

- **dependents**: for each of the two crates, every other workspace member whose manifest declares
  a dependency on it, with the kinds it declares (`normal`, `build`, `dev`), optional or not,
  under any target. A1 and A2 are both of these at no member.
- **features**: for each of the three libraries (`wz-capi-pico`, `wz-capi-c`, and `zenoh`, the
  package of `crates/wz-zenoh`), the features whose definition reaches either crate, in two lists:
  `activate`, the features that turn the tokio engine on or turn on a feature of it, and `forward`,
  the features that reach it only by the weak form `<it>?/<feature>`, which hands a feature on
  when something else turned the engine on. A6 is all six lists empty.

A feature activates a crate when an entry of its definition, followed through the manifests:

    names the crate itself: `dep:<it>`, `<it>` or `<it>/<feature>`
    names another feature of the same package that activates it
    turns on an optional dependency on a member that reaches the crate
      without any feature (a non-optional dependency of its own, normal
      or build, on it or on such a member), or with the features that
      declaration and the entry give it
    names a feature of a member that activates it

A feature forwards when it does not activate, and does by the same rules once the weak form
`<it>?/<feature>` counts as naming the crate. A forward activates nothing alone (cargo's rule, which
`cargo_activation.py` holds for the lock), so it is no tokio-only capability; it is a line of the
library's manifest that names the tokio engine, and it goes in the step that deletes the dependency.
The activate list is the work: each of its features is a capability that has no other engine yet.
A dependency is matched by the name the manifest spells (its rename when it has one), as its
features say it.

This is a reading of what the manifests name, not of what a build compiles: a member that depends
on one of the two crates without a feature compiles the tokio engine in every build, and the
dependents row says so. The features row counts what must move off the tokio engine before that
dependency can go, which is the work A6 measures. `cargo tree` per feature would answer a
different question (what one build pulls in) at the cost of a resolve for each of some two hundred
features.

## The table

`deploy/tokio_exit_ratchet.json`, schema `wz-tokio-exit-ratchet/1`:

    {"about": ..., "schema": ...,
     "dependents": {"wz-capi-core": {"<member>": ["<kind>", ...], ...},
                    "wz-runtime-tokio": {...}},
     "features": {"wz-capi-pico": {"activate": ["<feature>", ...], "forward": [...]},
                  "wz-capi-c": {...}, "zenoh": {...}},
     "router_reach": ["<preset>", ...]}

Every list sorted, with no repeat. A row at no member or no feature is locked there.

## The router's reach

The router left the tokio engine for `wz-router-core`, behind its `router` feature, which turns on
`std` (docs/design/t5-router-on-coop.md). No preset of the pico C library and no MCU image carries
it: `router_reach` is the presets whose build turns that feature on, and it is held empty. The presets
are the pico C library's three that ship without the tokio engine (`ROUTER_FREE_CASES`, built as
`capability_cost_gate.py` builds them: its artifact crate, its features or its default), and every
MCU image's own workspace under `deploy/` (`MCU_IMAGES`, globs, so an image added there is read
without a row here), read from its directory so that its configured target is the build's. Whether
a build turns the feature on is cargo's answer (`feature_closure.closure_by_package`), not a second
resolver: unlike the features rows, this needs the dependency graph resolved, which is why it is not
read off `cargo metadata --no-deps`. It is read `--locked`: a gate does not write the tree it
judges, so an image whose lockfile its manifests have moved past is a FAIL to write the lockfile, not
a lockfile written, and the FAIL names the command that writes them all (`REFRESH_LOCKS`). A preset that reaches the router is a growth; the list only falls, and is empty.

## The rules of --check

    a member, or a kind of a member, the reading has and the table
    does not                                                       FAIL (grew)
    a feature in a list of the reading and not in the table's      FAIL (grew)
    a preset whose build turns on wz-router-core/router that the
    table's router_reach does not name                             FAIL (grew)
    no preset to read the router's reach of                        FAIL
    a row of the table the reading no longer has                   FAIL (fell: write the table
                                                                   with --fill in that commit)
    a library the workspace has no package for                     FAIL
    a reading with no workspace member                             FAIL
    a malformed table                                              FAIL

A fall fails as a growth does, so the table is always the reading: the commit that removes a
dependency writes its row out, and a later commit cannot add it back without a row that review
reads.

## Merging the table

Two branches that each move rows meet in the table, and a text merge of it conflicts wherever
their rows sit near each other. Writing the table again with --fill is no merge: it would take in,
unseen, every row the merged manifests grew. The table is merged as what it is, sets of rows,
value by value:

    a value only one side changed takes that side; both sides alike, either
    an object merges key by key, a key one side removed is removed
    a list of names merges as a set: (ours | theirs) - (the ancestor's names
      either side removed); a member left with no kind leaves its row
    any other value both sides changed differently (`about`) is refused
    a copy that is not JSON or not of schema wz-tokio-exit-ratchet/1 (or no
      ancestor) is refused
    a merge whose rows make no table (a feature in both lists) is refused

The merge reads the copies by their shape, not by this program's list of keys. git runs the
driver from one side's tree, so the program that merges can be older or newer than the copy
that brought a key (`router_reach` reached branches' copies before the program on main knew
it); such a key merges as its side wrote it, its lists held to sorted names with no repeat.

The result is written in the form --fill writes. A refused merge leaves git's text merge of the
three copies, conflict markers and all, and exits 1, so the path stays unmerged as it would with
no driver. The merge judges no manifest: --check on the merged tree does, and a row the merge
kept that the merged manifests no longer write, or one they write that neither side had, fails
there, where review reads it.

`--merge` is a git merge driver (`%O %A %B`), declared for the table in `.gitattributes` as
`merge=wz-ratchet-table`. git config keeps a driver's command, so each clone registers it once:

    git config merge.wz-ratchet-table.driver \
      'python3 scripts/lib/tokio_exit_ratchet.py --merge %O %A %B --marker-size=%L || { [ $? -eq 2 ] && git merge-file --marker-size=%L %A %O %B; }'

%L is the size of the conflict markers git asks the merge for: two more than the outer merge's
where git first merges a history's two merge bases into one, so that inner merge's conflicts stay
inside the outer conflict's ancestor part. A text merge this driver leaves is written at that size.

git runs the program of our side's tree, and a branch made before --merge or --marker-size existed
has one whose argument parser refuses it with status 2 and writes nothing: the second half then gives that
merge git's text merge, as before, where the plain command would leave a conflict with no
markers in a file that text merges cleanly. --merge itself ends 0 or 1, never 2. A clone that
has not registered the driver falls back to git's text merge, as before. The landing queue's
integrator installs the driver from `[land.merge.ratchet-table]` of bx.toml.

## Modes

    --selftest          every rule driven through a fixture that breaks it, and a clean one
    --check             read this tree's manifests and judge them against the table
    --fill              print the table the manifests write, to commit
    --merge O A B       merge the ancestor's, our and their copy of the table into A; a text
                        merge it leaves has markers of --marker-size=N characters (7)

`--metadata PATH` reads a saved `cargo metadata --no-deps --format-version 1` document in
place of running cargo; `--table PATH` reads another table than the committed one.
"""

from __future__ import annotations

import argparse
import functools
import json
import subprocess
import sys
import tempfile
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

ROOT = Path(__file__).resolve().parents[2]
TABLE = Path("deploy/tokio_exit_ratchet.json")
# The size of a conflict marker where git asks for none other (its `conflict-marker-size`).
MARKER_SIZE = 7
SCHEMA = "wz-tokio-exit-ratchet/1"
# The tokio engine's two crates (A1, A2).
TARGETS = ("wz-capi-core", "wz-runtime-tokio")
# The libraries whose features A6 counts, by package name (`zenoh` is crates/wz-zenoh's package).
LIBRARIES = ("wz-capi-pico", "wz-capi-c", "zenoh")
KINDS = ("normal", "build", "dev")
# The two lists of a library's features: those that turn the engine on, and those that only hand a
# feature on to it by the weak form.
LISTS = ("activate", "forward")
TABLE_KEYS = {"about", "schema", "dependents", "features", "router_reach"}
ABOUT = ("The tokio engine's exit (docs/design/tokio-engine-exit.md, section 0, A1, A2, A6): the "
         "workspace members that depend on its two crates, and the features of the three libraries "
         "that reach them, read off the manifests; and the presets of the pico C library and the "
         "MCU images whose build turns on the router (router_reach, held empty). Held by "
         "scripts/lib/tokio_exit_ratchet.py; written with its --fill.")
# The router's feature, which needs `std`, by package and name.
ROUTER = ("wz-router-core", "router")
# The pico C library's presets that ship without the tokio engine, by `capability_cost_gate`'s case
# id: the cooperative client without `std`, the crate's default, and the twin of the Windows
# library without `std`.
ROUTER_FREE_CASES = ("pico-client-coop-nostd", "pico-default", "pico-api-coop-nostd")
# The MCU images, each a workspace of its own, as globs from the repository root.
MCU_IMAGES = ("deploy/mcu-*/Cargo.toml", "deploy/zephyr-*/rust/Cargo.toml")
# The one command that writes the images' lockfiles as cargo resolves them, which a reading that
# found one stale names: a change to a dependency of a path crate the images build moves them all.
REFRESH_LOCKS = "bash scripts/refresh-image-locks.sh"


class Malformed(ValueError):
    """A table or a reading that cannot be judged."""


class Refused(ValueError):
    """Three copies of the table that do not merge by their rows."""


@dataclass(frozen=True)
class Dep:
    package: str
    spelled: str
    optional: bool
    kind: str
    features: tuple[str, ...]
    default: bool


@dataclass(frozen=True)
class Package:
    name: str
    deps: tuple[Dep, ...]
    features: dict[str, tuple[str, ...]]


@dataclass(frozen=True)
class Build:
    """One preset's build, as `feature_closure.closure_by_package` takes it."""
    package: str | None
    features: tuple[str, ...]
    no_default: bool
    workspace: Path


def presets() -> dict[str, Build]:
    """The builds whose router reach is held, by preset name: the pico cases as the size gate
    builds them, then each MCU image from its own directory."""
    import capability_cost_gate as sizes  # the one definition of the pico cases' builds

    out: dict[str, Build] = {}
    for case_id in ROUTER_FREE_CASES:
        case = next((c for c in sizes.CASES if c.id == case_id), None)
        if case is None:
            raise Malformed(f"the size gate has no case {case_id}: its router reach cannot be read")
        try:
            listed = sizes.feature_list(case)
        except sizes.wz_config.PresetError as err:
            raise Malformed(f"the features of {case_id} do not resolve, so its router reach "
                            f"cannot be read: {err}") from None
        features = (() if listed is None else
                    tuple(f for f in sizes.artifact_features(case.package, listed).split(",") if f))
        out[case_id] = Build(sizes.artifact_package(case.package), features, listed is not None,
                             sizes.CRATES)
    for pattern in MCU_IMAGES:
        for manifest in sorted(ROOT.glob(pattern)):
            image = manifest.parent.relative_to(ROOT).as_posix()
            out[image] = Build(None, (), False, manifest.parent)
    return out


def router_reach(builds: dict[str, Build],
                 closure_of: Callable[[Build], Mapping[str, frozenset[str]]]) -> list[str]:
    """The presets whose build turns on the router's feature, sorted."""
    if not builds:
        raise Malformed("no preset to read the router's reach of: a reading of nothing reads clean")
    package, feature = ROUTER
    return sorted(name for name, build in builds.items()
                  if feature in closure_of(build).get(package, frozenset()))


def cargo_closure(build: Build) -> Mapping[str, frozenset[str]]:
    """What cargo turns on in each wz package of `build`, read with the lockfile as it is: a stale
    one fails the reading rather than being rewritten by it."""
    import feature_closure  # the one asker of cargo for a build's features

    return read_closure(build, feature_closure.closure_by_package)


def read_closure(build: Build, ask: Callable[..., Mapping[str, frozenset[str]]]
                 ) -> Mapping[str, frozenset[str]]:
    """`build`'s closure as `ask` (`feature_closure.closure_by_package`) answers it, its failures
    said as this gate says them."""
    import feature_closure  # its failures' types

    try:
        return ask(build.package, build.features, no_default=build.no_default,
                   workspace=build.workspace, locked=True)
    except feature_closure.StaleLock as err:
        where = (build.workspace.relative_to(ROOT).as_posix()
                 if build.workspace.is_relative_to(ROOT) else build.workspace)
        raise Malformed(f"the lockfile of {where} is behind its manifests, and a gate "
                        f"does not write it: run `{REFRESH_LOCKS}` and commit the lockfiles it "
                        f"writes\n{err}") from None
    except RuntimeError as err:
        raise Malformed(str(err)) from None


def read_workspace(meta: dict) -> dict[str, Package]:
    """The workspace members of a `cargo metadata --no-deps` document, by package name."""
    members = set(meta.get("workspace_members") or [])
    out: dict[str, Package] = {}
    for pkg in meta.get("packages") or []:
        if pkg.get("id") not in members:
            continue
        deps = tuple(
            Dep(package=d["name"], spelled=d.get("rename") or d["name"],
                optional=bool(d.get("optional")), kind=d.get("kind") or "normal",
                features=tuple(d.get("features") or ()),
                default=bool(d.get("uses_default_features", True)))
            for d in pkg.get("dependencies") or [])
        feats = {k: tuple(v) for k, v in (pkg.get("features") or {}).items()}
        out[pkg["name"]] = Package(pkg["name"], deps, feats)
    if not out:
        raise Malformed("the metadata names no workspace member: a reading of nothing reads clean")
    return out


class Reach:
    """Which features and members reach the targets, memoised; a cycle reaches nothing new."""

    def __init__(self, ws: dict[str, Package], weak: bool) -> None:
        self.ws = ws
        self.weak = weak
        self.targets = set(TARGETS)
        self._feature: dict[tuple[str, str], bool] = {}
        self._always: dict[str, bool] = {}

    def always(self, name: str) -> bool:
        """Whether member `name` reaches a target with no feature on."""
        if name in self._always:
            return self._always[name]
        self._always[name] = False
        pkg = self.ws[name]
        hit = False
        for dep in pkg.deps:
            if dep.optional or dep.kind == "dev":
                continue
            if self._dep_with(dep, ()):
                hit = True
                break
        self._always[name] = hit
        return hit

    def _dep_with(self, dep: Dep, entry_features: tuple[str, ...]) -> bool:
        """Whether turning on `dep` with the given features of it reaches a target."""
        if dep.package in self.targets:
            return True
        if dep.package not in self.ws:
            return False
        if self.always(dep.package):
            return True
        target = self.ws[dep.package]
        on = list(dep.features) + list(entry_features)
        if dep.default and "default" in target.features:
            on.append("default")
        return any(self.feature(dep.package, f) for f in on)

    def _entry(self, pkg: Package, entry: str) -> bool:
        if entry.startswith("dep:"):
            name, sub, activates = entry[4:], (), True
        elif "/" in entry:
            left, feature = entry.split("/", 1)
            if left.endswith("?") and not self.weak:
                return False
            name, sub, activates = left.rstrip("?"), (feature,), not left.endswith("?")
        elif entry in pkg.features:
            return self.feature(pkg.name, entry)
        else:
            name, sub, activates = entry, (), True
        for dep in pkg.deps:
            if dep.spelled != name:
                continue
            if dep.package in self.targets:
                return True
            if dep.package not in self.ws:
                continue
            if any(self.feature(dep.package, f) for f in sub):
                return True
            if activates and dep.optional and self._dep_with(dep, ()):
                return True
        return False

    def feature(self, name: str, feature: str) -> bool:
        key = (name, feature)
        if key in self._feature:
            return self._feature[key]
        self._feature[key] = False
        pkg = self.ws[name]
        hit = any(self._entry(pkg, e) for e in pkg.features.get(feature, ()))
        self._feature[key] = hit
        return hit


def reading(ws: dict[str, Package], reach: list[str] | None = None) -> dict:
    """The table the manifests write, with `reach` the presets that reach the router (none when
    it is not given)."""
    missing = [lib for lib in LIBRARIES if lib not in ws]
    if missing:
        raise Malformed(f"the workspace has no package for {', '.join(missing)}: the library's row "
                        "cannot be read, and an unread row is not an empty one")
    strong, weak = Reach(ws, weak=False), Reach(ws, weak=True)
    dependents: dict[str, dict[str, list[str]]] = {}
    for target in TARGETS:
        rows: dict[str, list[str]] = {}
        for name, pkg in ws.items():
            if name == target:
                continue
            kinds = sorted({d.kind for d in pkg.deps if d.package == target}, key=KINDS.index)
            if kinds:
                rows[name] = kinds
        dependents[target] = dict(sorted(rows.items()))
    features = {}
    for lib in LIBRARIES:
        activate = sorted(f for f in ws[lib].features if strong.feature(lib, f))
        forward = sorted(f for f in ws[lib].features
                         if weak.feature(lib, f) and f not in activate)
        features[lib] = {"activate": activate, "forward": forward}
    return {"about": ABOUT, "schema": SCHEMA, "dependents": dependents, "features": features,
            "router_reach": list(reach or [])}


def _sorted_unique(value: object, order: tuple[str, ...] | None = None) -> bool:
    if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
        return False
    key = order.index if order is not None else None
    if order is not None and not all(v in order for v in value):
        return False
    return value == sorted(set(value), key=key)


def parse_table(text: str, more_keys: bool = False) -> dict:
    """The table, its shape checked; `more_keys` admits keys besides this program's, as a merge
    meets the copy of a program that knows more."""
    try:
        table = json.loads(text)
    except json.JSONDecodeError as err:
        raise Malformed(f"the table is not JSON: {err}") from None
    if not isinstance(table, dict) or not (
            TABLE_KEYS <= set(table) if more_keys else TABLE_KEYS == set(table)):
        raise Malformed(f"the table's keys are not {sorted(TABLE_KEYS)}")
    if table["schema"] != SCHEMA:
        raise Malformed(f"the table's schema is {table['schema']!r}, not {SCHEMA!r}")
    dependents, features = table["dependents"], table["features"]
    if not isinstance(dependents, dict) or sorted(dependents) != sorted(TARGETS):
        raise Malformed(f"`dependents` names other crates than {list(TARGETS)}")
    for target, rows in dependents.items():
        if not isinstance(rows, dict) or list(rows) != sorted(rows):
            raise Malformed(f"`dependents.{target}` is not an object sorted by member")
        for member, kinds in rows.items():
            if not kinds or not _sorted_unique(kinds, KINDS):
                raise Malformed(f"`dependents.{target}.{member}` is not a list of kinds in the "
                                f"order {list(KINDS)}")
    if not isinstance(features, dict) or sorted(features) != sorted(LIBRARIES):
        raise Malformed(f"`features` names other libraries than {list(LIBRARIES)}")
    for lib, lists in features.items():
        if not isinstance(lists, dict) or sorted(lists) != sorted(LISTS):
            raise Malformed(f"`features.{lib}` is not an object of {list(LISTS)}")
        for which, names in lists.items():
            if not _sorted_unique(names):
                raise Malformed(f"`features.{lib}.{which}` is not a sorted list of feature names")
        if set(lists["activate"]) & set(lists["forward"]):
            raise Malformed(f"`features.{lib}` holds a feature in both lists")
    if not _sorted_unique(table["router_reach"]):
        raise Malformed("`router_reach` is not a sorted list of preset names")
    return table


def judge(table_text: str, read: dict) -> list[str]:
    """The FAIL lines of a reading against a table; none when it holds."""
    table = parse_table(table_text)
    out: list[str] = []
    for target in TARGETS:
        have, held = read["dependents"][target], table["dependents"][target]
        for member in sorted(set(have) | set(held)):
            now, was = set(have.get(member, ())), set(held.get(member, ()))
            for kind in sorted(now - was, key=KINDS.index):
                out.append(f"FAIL grew: {member} depends on {target} ({kind}), and the table "
                           "has no such row")
            for kind in sorted(was - now, key=KINDS.index):
                out.append(f"FAIL fell: {member} no longer depends on {target} ({kind}); write "
                           "the table with --fill in the commit that moved it")
    for lib in LIBRARIES:
        for which in LISTS:
            now, was = set(read["features"][lib][which]), set(table["features"][lib][which])
            for f in sorted(now - was):
                out.append(f"FAIL grew: feature {lib}/{f} is in {which}, and the table's "
                           f"{which} list has no such row")
            for f in sorted(was - now):
                out.append(f"FAIL fell: feature {lib}/{f} is no longer in {which}; write the "
                           "table with --fill in the commit that moved it")
    now, was = set(read["router_reach"]), set(table["router_reach"])
    package, feature = ROUTER
    for name in sorted(now - was):
        out.append(f"FAIL grew: preset {name} turns on {package}/{feature}, which needs std, and "
                   "the table's router_reach has no such row")
    for name in sorted(was - now):
        out.append(f"FAIL fell: preset {name} no longer turns on {package}/{feature}; write the "
                   "table with --fill in the commit that moved it")
    return out


def summary(ws: dict[str, Package], read: dict) -> list[str]:
    lines = []
    for target in TARGETS:
        rows = read["dependents"][target]
        lines.append(f"  members on {target}: {len(rows)}"
                     + (" (locked)" if not rows else ""))
    for lib in LIBRARIES:
        total = len(ws[lib].features)
        for which in LISTS:
            n = len(read["features"][lib][which])
            verb = "activate" if which == "activate" else "forward to"
            lines.append(f"  features of {lib} that {verb} the tokio engine: {n}/{total}"
                         + (" (locked)" if not n else ""))
    reach = read["router_reach"]
    lines.append(f"  presets that turn on {'/'.join(ROUTER)}: {len(reach)}"
                 + (" (locked)" if not reach else ""))
    return lines


def cargo_metadata() -> dict:
    proc = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline",
         "--manifest-path", str(ROOT / "crates" / "Cargo.toml")],
        cwd=ROOT, capture_output=True, text=True)
    if proc.returncode != 0:
        raise Malformed("`cargo metadata` failed, so the manifests have no reading:\n"
                        + proc.stderr.strip())
    return json.loads(proc.stdout)


def render(table: dict) -> str:
    return json.dumps(table, indent=2) + "\n"


def _three_way(base: set, ours: set, theirs: set) -> set:
    return (ours | theirs) - ((base - ours) | (base - theirs))


# A key or a value a copy does not hold.
_ABSENT = object()


def _merge(path: tuple[str, ...], base, ours, theirs):
    """The three-way merge of one value of the table, by its shape: an object per key, a list of
    names as a set, anything else as one value that only one side may change."""
    if ours == theirs or theirs == base:
        return ours
    if ours == base:
        return theirs
    present = [v for v in (base, ours, theirs) if v is not _ABSENT]
    if all(isinstance(v, list) for v in present):
        if not all(isinstance(n, str) for v in present for n in v):
            raise Refused(f"`{'.'.join(path)}` holds other than names, and both sides changed it")
        rows = _three_way(*(set() if v is _ABSENT else set(v) for v in (base, ours, theirs)))
        # A member's kinds are written in their own order; every other list, sorted.
        if len(path) == 3 and path[0] == "dependents":
            if not rows <= set(KINDS):
                raise Refused(f"`{'.'.join(path)}` holds a kind other than {list(KINDS)}")
            merged = sorted(rows, key=KINDS.index)
        else:
            merged = sorted(rows)
        # A member row one side removed is a key it removed, not an empty list it wrote.
        if not merged and _ABSENT in (ours, theirs):
            return _ABSENT
        return merged
    if all(isinstance(v, dict) for v in present):
        b, o, t = ({} if v is _ABSENT else v for v in (base, ours, theirs))
        keys = list(o) + [k for k in t if k not in o]
        # An object written sorted by key on both sides stays so; any other keeps our order,
        # with their new keys after, where --fill writes a key it gained.
        if list(o) == sorted(o) and list(t) == sorted(t):
            keys.sort()
        out = {}
        for key in keys:
            value = _merge(path + (key,), b.get(key, _ABSENT), o.get(key, _ABSENT),
                           t.get(key, _ABSENT))
            if value is not _ABSENT:
                out[key] = value
        if not out and _ABSENT in (ours, theirs):
            return _ABSENT
        return out
    raise Refused(f"`{'.'.join(path)}` was changed on both sides, differently")


def _names_canonical(path: str, value) -> None:
    """Every list a key this program does not know holds is sorted, with no repeat."""
    if isinstance(value, dict):
        for key, inner in value.items():
            _names_canonical(f"{path}.{key}", inner)
    elif isinstance(value, list) and not _sorted_unique(value):
        raise Malformed(f"`{path}` is not a sorted list of names")


def merge_tables(base_text: str, ours_text: str, theirs_text: str) -> str:
    """The table three copies merge to, in the form --fill writes; `Refused` when they do not.

    The merge reads the copies by their shape and not by this program's list of keys: git runs
    the driver from one side's tree, so the program that merges may be older or newer than the
    copy that brought a key, and a key one side added merges as that side wrote it."""
    sides = []
    for which, text in (("the ancestor's", base_text), ("our", ours_text),
                        ("their", theirs_text)):
        try:
            table = json.loads(text)
        except json.JSONDecodeError as err:
            raise Refused(f"{which} copy is not JSON: {err}") from None
        if not isinstance(table, dict) or table.get("schema") != SCHEMA:
            raise Refused(f"{which} copy is no table of schema {SCHEMA!r}, the one this program "
                          "merges")
        sides.append(table)
    merged = _merge((), *sides)
    if merged is _ABSENT:
        raise Refused("the merge leaves no table")
    text = render(merged)
    try:
        parse_table(text, more_keys=True)
        for key in sorted(set(merged) - TABLE_KEYS):
            _names_canonical(key, merged[key])
    except Malformed as err:
        raise Refused(f"the merged rows make no table: {err}") from None
    return text


def git_text_merge(label: str, base: Path, ours: Path, theirs: Path, marker_size: int = MARKER_SIZE) -> None:
    """git's text merge of the three copies, written into `ours` with its conflict markers,
    `marker_size` characters long (git's %L)."""
    try:
        subprocess.run(["git", "merge-file", "-q", f"--marker-size={marker_size}",
                        "-L", f"{label} (ours)", "-L", f"{label} (ancestor)",
                        "-L", f"{label} (theirs)", str(ours), str(base), str(theirs)],
                       check=False, capture_output=True)
    except OSError:
        pass


def merge_files(base: Path, ours: Path, theirs: Path,
                text_merge: Callable[[str, Path, Path, Path], None]) -> tuple[int, str | None]:
    """A git merge driver's work: the merge written into `ours` and 0, or the text merge of the
    three copies (`text_merge`, git's as `git_text_merge` makes it) written there and 1 with the
    reason the rows did not merge."""
    try:
        texts = [p.read_bytes().decode("utf-8") for p in (base, ours, theirs)]
        merged = merge_tables(*texts)
    except (Refused, OSError, UnicodeDecodeError) as err:
        label = str(TABLE)
        text_merge(label, base, ours, theirs)
        return 1, (f"the rows of {label} do not merge, so it is left as git's text merge "
                   f"of the three copies: {err}")
    # Bytes, so no platform turns the table's line ends into its own.
    ours.write_bytes(merged.encode("utf-8"))
    return 0, None


# --- selftest -------------------------------------------------------------------------------------


def _pkg(name: str, deps: list[dict] | None = None, features: dict | None = None) -> dict:
    return {"name": name, "id": f"path+file:///w/{name}#0.1.0",
            "dependencies": [dict({"rename": None, "optional": False, "kind": None,
                                   "features": [], "uses_default_features": True}, **d)
                             for d in deps or []],
            "features": features or {}}


def _meta(*pkgs: dict) -> dict:
    return {"packages": list(pkgs), "workspace_members": [p["id"] for p in pkgs]}


def _fixture(**over: dict) -> dict:
    """A workspace that holds every shape of reach once; `over` replaces a package by name."""
    pkgs = {
        "wz-runtime-tokio": _pkg("wz-runtime-tokio", features={"rt-x": [], "default": []}),
        "wz-capi-core": _pkg("wz-capi-core", [{"name": "wz-runtime-tokio"}],
                             features={"core-x": ["wz-runtime-tokio/rt-x"]}),
        # A member with no dependency on the engine whose one feature forwards to it.
        "mid": _pkg("mid", [{"name": "wz-runtime-tokio", "optional": True}],
                    features={"via": ["dep:wz-runtime-tokio"], "plain": []}),
        # A member that depends on the engine without any feature.
        "always": _pkg("always", [{"name": "wz-capi-core"}], features={"quiet": []}),
        "wz-capi-pico": _pkg("wz-capi-pico", [
            {"name": "wz-capi-core", "optional": True},
            {"name": "mid"},
            {"name": "always", "optional": True},
            {"name": "serde"},
        ], features={
            "engine-tokio": ["dep:wz-capi-core"],          # names the crate
            "chain": ["engine-tokio"],                     # through its own feature
            "through-mid": ["mid/via"],                    # through a member's feature
            "mid-plain": ["mid/plain"],                    # a member's feature that does not
            "opt-always": ["dep:always"],                  # an optional member that always reaches
            "weak": ["wz-capi-core?/core-x"],              # the weak form
            "weak-via-mid": ["mid?/via"],                  # the weak form into a member's feature
            "loop-a": ["loop-b"], "loop-b": ["loop-a"],    # a cycle reaches nothing
            "serde-only": ["serde/std"],                   # an external crate
            "clean": [],
        }),
        "wz-capi-c": _pkg("wz-capi-c", [
            {"name": "wz-runtime-tokio", "rename": "rt"},
            {"name": "always", "kind": "dev"},
        ], features={"renamed": ["rt/rt-x"], "none": []}),
        "zenoh": _pkg("zenoh", [{"name": "always", "optional": True,
                                 "features": ["quiet"]}],
                      features={"bare-optional": ["always"], "none": []}),
    }
    pkgs.update(over)
    return _meta(*pkgs.values())


def selftest() -> int:
    failures: list[str] = []
    cases = 0

    def expect(label: str, ok: bool) -> None:
        nonlocal cases
        cases += 1
        if not ok:
            failures.append(label)

    ws = read_workspace(_fixture())
    read = reading(ws)
    feats = read["features"]
    expect("every shape that activates is read as activating, and no other",
           feats["wz-capi-pico"]["activate"] == ["chain", "engine-tokio", "opt-always",
                                                 "through-mid"])
    expect("the weak form forwards and does not activate",
           feats["wz-capi-pico"]["forward"] == ["weak", "weak-via-mid"])
    expect("a renamed dependency is matched by the name the manifest spells",
           feats["wz-capi-c"] == {"activate": ["renamed"], "forward": []})
    expect("a bare entry that turns on an optional member that always reaches, activates",
           feats["zenoh"] == {"activate": ["bare-optional"], "forward": []})
    expect("dependents are every member that declares the crate, with its kinds",
           read["dependents"] == {
               "wz-capi-core": {"always": ["normal"], "wz-capi-pico": ["normal"]},
               "wz-runtime-tokio": {"mid": ["normal"], "wz-capi-c": ["normal"],
                                    "wz-capi-core": ["normal"]}})
    clean = render(read)
    expect("the table a reading writes holds against that reading", judge(clean, read) == [])
    expect("the table a reading writes parses back to it", parse_table(clean) == read)

    def fails_with(meta: dict, word: str) -> bool:
        lines = judge(clean, reading(read_workspace(meta)))
        return bool(lines) and all(line.startswith("FAIL ") for line in lines) and any(
            word in line for line in lines)

    seeded_member = _fixture(newcomer=_pkg("newcomer", [{"name": "wz-runtime-tokio"}]))
    expect("a new member on the engine fails as a growth",
           fails_with(seeded_member, "grew: newcomer depends on wz-runtime-tokio (normal)"))
    seeded_kind = _fixture(**{"mid": _pkg("mid", [
        {"name": "wz-runtime-tokio", "optional": True},
        {"name": "wz-runtime-tokio", "kind": "dev"}],
        features={"via": ["dep:wz-runtime-tokio"], "plain": []})})
    expect("a new kind of an existing member fails as a growth",
           fails_with(seeded_kind, "grew: mid depends on wz-runtime-tokio (dev)"))
    seeded_feature = _fixture(**{"wz-capi-c": _pkg("wz-capi-c", [
        {"name": "wz-runtime-tokio", "rename": "rt"},
        {"name": "always", "kind": "dev"}],
        features={"renamed": ["rt/rt-x"], "none": ["rt/rt-x"]})})
    expect("a library feature that starts activating fails as a growth",
           fails_with(seeded_feature, "grew: feature wz-capi-c/none is in activate"))
    pico = next(p for p in _fixture()["packages"] if p["name"] == "wz-capi-pico")
    hardened = _pkg("wz-capi-pico", pico["dependencies"],
                    dict(pico["features"], weak=["wz-capi-core/core-x"]))
    expect("a forward that starts activating fails in both lists",
           fails_with(_fixture(**{"wz-capi-pico": hardened}),
                      "grew: feature wz-capi-pico/weak is in activate")
           and fails_with(_fixture(**{"wz-capi-pico": hardened}),
                          "fell: feature wz-capi-pico/weak is no longer in forward"))
    seeded_fall = _fixture(**{"zenoh": _pkg("zenoh", [{"name": "always", "optional": True}],
                                            features={"bare-optional": [], "none": []})})
    expect("a feature that stops reaching fails until the table is written",
           fails_with(seeded_fall, "fell: feature zenoh/bare-optional is no longer in activate"))
    seeded_drop = _fixture(**{"always": _pkg("always", features={"quiet": []})})
    expect("a member that stops depending fails until the table is written",
           fails_with(seeded_drop, "fell: always no longer depends on wz-capi-core (normal)"))
    expect("a dev dependency on a member that reaches does not make a feature reach",
           "none" not in feats["wz-capi-c"]["activate"])

    def refused(text: str) -> bool:
        try:
            judge(text, read)
        except Malformed:
            return True
        return False

    bad = json.loads(clean)
    bad["schema"] = "wz-tokio-exit-ratchet/0"
    expect("a table of another schema is refused", refused(json.dumps(bad)))
    bad = json.loads(clean)
    bad["features"]["wz-capi-pico"]["activate"].reverse()
    expect("an unsorted row is refused", refused(json.dumps(bad)))
    bad = json.loads(clean)
    bad["features"]["zenoh"]["forward"] = ["bare-optional"]
    expect("a feature in both lists is refused", refused(json.dumps(bad)))
    bad = json.loads(clean)
    bad["features"]["zenoh"] = ["bare-optional"]
    expect("a library row that is not the two lists is refused", refused(json.dumps(bad)))
    bad = json.loads(clean)
    bad["features"]["wz-extra"] = {"activate": [], "forward": []}
    expect("a table naming another library is refused", refused(json.dumps(bad)))
    bad = json.loads(clean)
    bad["dependents"]["always"] = {}
    expect("a table naming another crate is refused", refused(json.dumps(bad)))
    bad = json.loads(clean)
    bad["dependents"]["wz-capi-core"]["always"] = ["dev", "normal"]
    expect("kinds out of their order are refused", refused(json.dumps(bad)))
    bad = json.loads(clean)
    bad["dependents"]["wz-capi-core"]["always"] = []
    expect("a member row with no kind is refused", refused(json.dumps(bad)))
    expect("a table that is not JSON is refused", refused("{"))

    def unreadable(meta: dict) -> bool:
        try:
            reading(read_workspace(meta))
        except Malformed:
            return True
        return False

    no_zenoh = _fixture()
    no_zenoh["packages"] = [p for p in no_zenoh["packages"] if p["name"] != "zenoh"]
    no_zenoh["workspace_members"] = [p["id"] for p in no_zenoh["packages"]]
    expect("a library the workspace lacks is refused, not read as empty", unreadable(no_zenoh))
    expect("a workspace with no member is refused", unreadable({"packages": [],
                                                                "workspace_members": []}))
    outsider = _fixture()
    outsider["workspace_members"] = [i for i in outsider["workspace_members"]
                                     if "newcomer" not in i and "/always#" not in i]
    expect("a package outside the workspace is not a member",
           "always" not in reading(read_workspace(outsider))["dependents"]["wz-capi-core"])

    # The router's reach, over builds and a closure of the fixture's own: the reading of a control
    # that reaches nothing is held by the table it writes, and one preset that turns the router on
    # reds it.
    router_pkg, router_feature = ROUTER
    builds = {"pico-a": Build("lib", ("abi/x",), True, Path("/w")),
              "pico-b": Build("lib", (), False, Path("/w")),
              "deploy/mcu-z": Build(None, (), False, Path("/w/deploy/mcu-z"))}

    def closure_where(on: set[str]):
        def closure_of(build: Build) -> Mapping[str, frozenset[str]]:
            name = next(n for n, b in builds.items() if b == build)
            seen = {"wz-session-core": frozenset({router_feature})}
            if name in on:
                seen[router_pkg] = frozenset({router_feature, "std"})
            else:
                seen[router_pkg] = frozenset({"routing-peer"})
            return seen
        return closure_of

    quiet = router_reach(builds, closure_where(set()))
    expect("no preset reaches the router when none turns its feature on, and a feature of the same "
           "name in another package is not it", quiet == [])
    held = render(reading(ws, quiet))
    expect("the router's reach a reading writes holds against that reading",
           judge(held, reading(ws, quiet)) == [])
    reached = reading(ws, router_reach(builds, closure_where({"deploy/mcu-z"})))
    lines = judge(held, reached)
    expect("a preset that turns the router on fails as a growth",
           bool(lines) and all(line.startswith("FAIL grew: preset deploy/mcu-z turns on "
                                               f"{router_pkg}/{router_feature}")
                               for line in lines))
    expect("a preset that stops reaching the router fails until the table is written",
           any("fell: preset deploy/mcu-z no longer turns on" in line
               for line in judge(render(reached), reading(ws, quiet))))
    try:
        router_reach({}, closure_where(set()))
        empty_refused = False
    except Malformed:
        empty_refused = True
    expect("no preset to read is refused, not read as no reach", empty_refused)
    bad = json.loads(held)
    bad["router_reach"] = ["b", "a"]
    expect("an unsorted router_reach is refused", refused(json.dumps(bad)))
    bad = json.loads(held)
    del bad["router_reach"]
    expect("a table without router_reach is refused", refused(json.dumps(bad)))

    import feature_closure

    def failed_reading(raised: Exception) -> str:
        def ask(*_args, **_kwargs):
            raise raised
        try:
            read_closure(builds["deploy/mcu-z"], ask)
            return ""
        except Malformed as err:
            return str(err)

    stale = failed_reading(feature_closure.StaleLock("cannot update the lock file"))
    expect("a stale lockfile fails the reading and names the command that writes the lockfiles",
           REFRESH_LOCKS in stale and "cannot update the lock file" in stale)
    other = failed_reading(RuntimeError("no such package"))
    expect("another failure of cargo fails the reading without sending one to write lockfiles",
           "no such package" in other and REFRESH_LOCKS not in other)

    # The merge, on copies of the clean table each side edits as --fill would write them.
    def side(edit) -> str:
        table = json.loads(clean)
        edit(table)
        return render(table)

    def merges(base: str, ours: str, theirs: str) -> str | None:
        try:
            return merge_tables(base, ours, theirs)
        except Refused:
            return None

    def add_member(t: dict) -> None:
        t["dependents"]["wz-runtime-tokio"] = dict(sorted(
            dict(t["dependents"]["wz-runtime-tokio"], newcomer=["normal"]).items()))

    def add_feature(t: dict) -> None:
        t["features"]["zenoh"]["forward"] = ["late"]

    def both_added(t: dict) -> None:
        add_member(t)
        add_feature(t)

    expect("a row each side added lands, both of them",
           merges(clean, side(add_member), side(add_feature)) == side(both_added))

    def drop_chain(t: dict) -> None:
        t["features"]["wz-capi-pico"]["activate"] = ["engine-tokio", "opt-always",
                                                     "through-mid"]

    def drop_member(t: dict) -> None:
        del t["dependents"]["wz-capi-core"]["always"]

    def dropped(t: dict) -> None:
        drop_chain(t)
        drop_member(t)

    expect("a row one side removed stays removed, whichever side removed it",
           merges(clean, side(drop_chain), side(drop_member)) == side(dropped)
           and merges(clean, side(drop_member), side(drop_chain)) == side(dropped))

    def add_kind(t: dict) -> None:
        t["dependents"]["wz-runtime-tokio"]["mid"] = ["normal", "dev"]

    def kind_and_drop(t: dict) -> None:
        add_kind(t)
        drop_member(t)

    expect("a member whose last kind one side removed leaves its row, and a kind the other "
           "side added keeps the order of kinds",
           merges(clean, side(add_kind), side(drop_member)) == side(kind_and_drop))
    expect("a row both sides added lands once",
           merges(clean, side(add_feature), side(add_feature)) == side(add_feature))

    def about(text: str):
        def edit(t: dict) -> None:
            t["about"] = text
        return edit

    expect("a scalar both sides changed differently is refused",
           merges(clean, side(about("ours")), side(about("theirs"))) is None)
    expect("a scalar one side changed takes that side",
           merges(clean, clean, side(about("theirs"))) == side(about("theirs"))
           and merges(clean, side(about("ours")), clean) == side(about("ours")))

    def to_activate(t: dict) -> None:
        t["features"]["zenoh"]["activate"] = ["bare-optional", "late"]

    expect("rows that put one feature in both lists are refused",
           merges(clean, side(add_feature), side(to_activate)) is None)
    other_schema = json.loads(clean)
    other_schema["schema"] = "wz-tokio-exit-ratchet/2"
    expect("a copy of another schema is refused, not merged by a reader of this one",
           merges(clean, clean, json.dumps(other_schema)) is None)
    expect("no ancestor (both sides added the file) is refused", merges("", clean, clean) is None)
    expect("a merge in which nothing moved writes the same bytes",
           merges(clean, clean, clean) == clean)
    expect("a merge is written in the form --fill writes, whatever form a side was in",
           merges(clean, json.dumps(json.loads(clean)), side(add_feature))
           == render(json.loads(side(add_feature))) == side(add_feature))

    # The merges of 2026-12-06 that git made with no text conflict and a first form of this
    # driver refused: it read each copy by its own program's list of keys, and the copies were
    # written by programs that knew different keys. Our side's program knew `router_reach`, and
    # the ancestor's and their side's did not: our side rewrote `about` and added that key;
    # their side moved features of wz-capi-c from activate to forward, and in the last three also
    # stopped wz-capi-pico depending on wz-capi-core and emptied its two lists. Each merge's
    # result is the one the text merge and the committed merge hold.
    replayed = (
        ("341e848227", ("identity-make", "transport_serial", "transport_tls",
                        "transport_unixpipe", "transport_vsock", "transport_ws"), False),
        ("6e6caa5938", ("transport_multilink",), False),
        ("85870e5a3f", ("interest-answer", "interest-future", "peer"), False),
        ("84fd085fd0", ("interest-answer", "interest-future", "peer"), False),
        ("db543c60de", ("advanced", "advanced-periodic-at-declare", "auth_pubkey", "group",
                        "interceptors", "scout", "scout-wildcard-ask",
                        "transport_unixsock-stream", "zenoh-c-shared-memory"), True),
        ("c93df42011", ("advanced", "advanced-periodic-at-declare", "auth_pubkey", "group",
                        "interceptors", "scout", "scout-wildcard-ask",
                        "transport_unixsock-stream", "zenoh-c-shared-memory"), True),
        ("0c71296a2b", ("advanced", "advanced-periodic-at-declare", "auth_pubkey", "group",
                        "interceptors", "scout", "scout-wildcard-ask",
                        "transport_unixsock-stream", "zenoh-c-shared-memory"), True),
    )
    def knows_more(t: dict) -> None:
        t["about"] = "the table, and the presets that turn the router on"
        t["router_reach"] = []

    for merge, moved, pico_leaves in replayed:
        def case_base(t: dict, moved=moved) -> None:
            del t["router_reach"]
            t["features"]["wz-capi-c"]["activate"] = sorted({"renamed", *moved})

        def ours_case(t: dict) -> None:
            case_base(t)
            knows_more(t)

        def theirs_case(t: dict, moved=moved, pico_leaves=pico_leaves) -> None:
            del t["router_reach"]
            t["features"]["wz-capi-c"] = {"activate": ["renamed"], "forward": sorted(moved)}
            if pico_leaves:
                del t["dependents"]["wz-capi-core"]["wz-capi-pico"]
                t["features"]["wz-capi-pico"] = {"activate": [], "forward": []}

        def merged_case(t: dict) -> None:
            theirs_case(t)
            knows_more(t)

        expect(f"merge {merge}: a key only our side's copy holds merges as it wrote it, and "
               "their moved rows land",
               merges(side(case_base), side(ours_case), side(theirs_case))
               == side(merged_case))
    swapped = merges(side(case_base), side(theirs_case), side(ours_case))
    expect("a key only their side's copy holds lands after ours, where --fill writes it",
           swapped == side(merged_case)
           and list(json.loads(swapped or "{}"))[-1:] == ["router_reach"])

    def reach_named(*names: str):
        def edit(t: dict) -> None:
            knows_more(t)
            t["router_reach"] = list(names)
        return edit

    expect("a list under a key this program does not know merges as a set of names",
           json.loads(merges(side(reach_named()), side(reach_named("a")),
                             side(reach_named("b"))) or "{}").get("router_reach") == ["a", "b"]
           and json.loads(merges(side(reach_named("a", "b")), side(reach_named("a")),
                                 side(reach_named("b"))) or "{}").get("router_reach") == [])

    # A key no program here knows yet, as a branch's newer program would write it.
    def later(*names: str):
        def edit(t: dict) -> None:
            t["later_rows"] = list(names)
        return edit

    expect("a key this program does not know merges as a set of names, after ours",
           list(json.loads(merges(clean, side(later("a")), side(later("b"))) or "{}").items())[-1:]
           == [("later_rows", ["a", "b"])]
           and merges(clean, side(later("a")), clean) == side(later("a")))
    expect("a key this program does not know is still held to sorted names with no repeat",
           merges(clean, side(later("b", "a")), clean) is None)

    # git's text merge is the host's; the driver is handed one that notes what it was asked.
    asked: list[tuple] = []

    def text_merge(label: str, base: Path, ours: Path, theirs: Path) -> None:
        asked.append((label, base, ours, theirs))
        ours.write_text("<<<<<<< the text merge\n", encoding="utf-8")

    with tempfile.TemporaryDirectory() as tmp:
        base_p, ours_p, theirs_p = (Path(tmp) / n for n in ("O", "A", "B"))
        base_p.write_text(clean, encoding="utf-8")
        ours_p.write_text(side(add_member), encoding="utf-8")
        theirs_p.write_text(side(add_feature), encoding="utf-8")
        status, why = merge_files(base_p, ours_p, theirs_p, text_merge)
        expect("the driver writes the merge into its second copy and exits 0",
               status == 0 and why is None and asked == []
               and ours_p.read_bytes() == side(both_added).encode("utf-8"))
        ours_p.write_text(side(about("ours")), encoding="utf-8")
        theirs_p.write_text(side(about("theirs")), encoding="utf-8")
        status, why = merge_files(base_p, ours_p, theirs_p, text_merge)
        # Red if a refused merge writes rows, or leaves the copy as it was rather than the text
        # merge of the three, ancestor second as git merge-file takes them.
        expect("a refused merge exits 1 and leaves the text merge of the three copies",
               status == 1 and why is not None and "`about`" in why
               and asked == [(str(TABLE), base_p, ours_p, theirs_p)]
               and ours_p.read_text(encoding="utf-8") == "<<<<<<< the text merge\n")
        # Red if git's text merge is not written at the marker size git asked the driver for
        # (%L): the inner merge of a history's two merge bases asks for markers two longer than
        # the outer merge's, and its conflicts stay inside the outer region only at that size.
        for size in (MARKER_SIZE, MARKER_SIZE + 2):
            for p, text in ((base_p, "x\n0\ny\n"), (ours_p, "x\n1\ny\n"), (theirs_p, "x\n2\ny\n")):
                p.write_text(text, encoding="utf-8")
            git_text_merge(str(TABLE), base_p, ours_p, theirs_p, size)
            got = sorted({len(line.split(" ")[0]) for line in ours_p.read_text(encoding="utf-8").splitlines()
                          if line[:1] in "<>" and line})
            expect(f"git's text merge leaves markers of the {size} characters asked for", got == [size])

    if failures:
        for label in failures:
            print(f"tokio_exit_ratchet selftest: FAIL {label}")
        return 1
    print(f"tokio_exit_ratchet selftest: {cases} cases pass")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--fill", action="store_true")
    mode.add_argument("--merge", nargs=3, type=Path, metavar=("BASE", "OURS", "THEIRS"))
    parser.add_argument("--metadata", type=Path)
    parser.add_argument("--table", type=Path, default=ROOT / TABLE)
    parser.add_argument("--marker-size", type=int, default=MARKER_SIZE, metavar="N",
                        help="the size of the conflict markers git asks the merge for (%%L)")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.merge:
        status, why = merge_files(*args.merge, functools.partial(git_text_merge, marker_size=args.marker_size))
        if why:
            print(f"tokio_exit_ratchet: FAIL {why}", file=sys.stderr)
        return status
    try:
        meta = (json.loads(args.metadata.read_text(encoding="utf-8")) if args.metadata
                else cargo_metadata())
        ws = read_workspace(meta)
        read = reading(ws, router_reach(presets(), cargo_closure))
        if args.fill:
            sys.stdout.write(render(read))
            return 0
        lines = judge(args.table.read_text(encoding="utf-8"), read)
    except (Malformed, OSError, ImportError) as err:
        print(f"tokio_exit_ratchet: FAIL {err}")
        return 1
    for line in lines:
        print(f"tokio_exit_ratchet: {line}")
    for line in summary(ws, read):
        print(f"tokio_exit_ratchet:{line}")
    print(f"tokio_exit_ratchet: {'FAIL' if lines else 'PASS'}")
    return 1 if lines else 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
