#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The tokio engine's exit, held as a ratchet over the workspace's manifests: what still depends on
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

This is a reading of what the manifests name, not of what a build compiles: `wz-capi-c` depends on
`wz-capi-core` without a feature, so every build of it compiles the tokio engine, and the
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
                  "wz-capi-c": {...}, "zenoh": {...}}}

Every list sorted, with no repeat. A row at no member or no feature is locked there.

## The rules of --check

    a member, or a kind of a member, the reading has and the table
    does not                                                       FAIL (grew)
    a feature in a list of the reading and not in the table's      FAIL (grew)
    a row of the table the reading no longer has                   FAIL (fell: write the table
                                                                   with --fill in that commit)
    a library the workspace has no package for                     FAIL
    a reading with no workspace member                             FAIL
    a malformed table                                              FAIL

A fall fails as a growth does, so the table is always the reading: the commit that removes a
dependency writes its row out, and a later commit cannot add it back without a row that review
reads.

## Modes

    --selftest          every rule driven through a fixture that breaks it, and a clean one
    --check             read this tree's manifests and judge them against the table
    --fill              print the table the manifests write, to commit

`--metadata PATH` reads a saved `cargo metadata --no-deps --format-version 1` document in
place of running cargo; `--table PATH` reads another table than the committed one.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TABLE = Path("deploy/tokio_exit_ratchet.json")
SCHEMA = "wz-tokio-exit-ratchet/1"
# The tokio engine's two crates (A1, A2).
TARGETS = ("wz-capi-core", "wz-runtime-tokio")
# The libraries whose features A6 counts, by package name (`zenoh` is crates/wz-zenoh's package).
LIBRARIES = ("wz-capi-pico", "wz-capi-c", "zenoh")
KINDS = ("normal", "build", "dev")
# The two lists of a library's features: those that turn the engine on, and those that only hand a
# feature on to it by the weak form.
LISTS = ("activate", "forward")
TABLE_KEYS = {"about", "schema", "dependents", "features"}
ABOUT = ("The tokio engine's exit (docs/design/tokio-engine-exit.md, section 0, A1, A2, A6): the "
         "workspace members that depend on its two crates, and the features of the three libraries "
         "that reach them, read off the manifests. Held by scripts/lib/tokio_exit_ratchet.py; "
         "written with its --fill.")


class Malformed(ValueError):
    """A table or a reading that cannot be judged."""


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


def reading(ws: dict[str, Package]) -> dict:
    """The table the manifests write."""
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
    return {"about": ABOUT, "schema": SCHEMA, "dependents": dependents, "features": features}


def _sorted_unique(value: object, order: tuple[str, ...] | None = None) -> bool:
    if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
        return False
    key = order.index if order is not None else None
    if order is not None and not all(v in order for v in value):
        return False
    return value == sorted(set(value), key=key)


def parse_table(text: str) -> dict:
    try:
        table = json.loads(text)
    except json.JSONDecodeError as err:
        raise Malformed(f"the table is not JSON: {err}") from None
    if not isinstance(table, dict) or set(table) != TABLE_KEYS:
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
    parser.add_argument("--metadata", type=Path)
    parser.add_argument("--table", type=Path, default=ROOT / TABLE)
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        meta = (json.loads(args.metadata.read_text(encoding="utf-8")) if args.metadata
                else cargo_metadata())
        ws = read_workspace(meta)
        read = reading(ws)
        if args.fill:
            sys.stdout.write(render(read))
            return 0
        lines = judge(args.table.read_text(encoding="utf-8"), read)
    except (Malformed, OSError) as err:
        print(f"tokio_exit_ratchet: FAIL {err}")
        return 1
    for line in lines:
        print(f"tokio_exit_ratchet: {line}")
    for line in summary(ws, read):
        print(f"tokio_exit_ratchet:{line}")
    print(f"tokio_exit_ratchet: {'FAIL' if lines else 'PASS'}")
    return 1 if lines else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
