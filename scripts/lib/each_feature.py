#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) — Layer C1ef: every member of the workspace that declares
features compiles with each of them turned on alone, over its default set and over none.

The largest sets (C1bf) turn every feature on and the reduced ones (C1cf, C1bzr) turn the default
or one feature off, so no lane compiled a member with ONE capability over its default set: a
feature whose code reads an item another feature gates compiled in every set a lane built, since
each set that held the one held the other, and failed in the first program that asked for it
alone. That is `cargo hack check --each-feature`; this lane builds each feature twice, once over
the default set (`--features F`) and once over nothing (`--no-default-features --features F`), so
neither what the default brings nor what it leaves out hides an item the feature reads.

The population is read from the manifests' text, not from cargo: the planner lists the parts in
an export of the tree with no submodule, where cargo cannot load the workspace, and a hand list
would leave out the next member or feature. A member is every directory `[workspace] members`
names (a glob resolved against the directories that hold a manifest, `exclude` taken out); its
features are its `[features]` table's keys, `default` not among them. An optional dependency is
a feature only where the table names it: `--each-feature` does not take the dependencies (cargo
hack's `--optional-deps` does), and one the table does not name is a dependency, not a capability.

A build is judged once per FORM, not per feature: what the build compiles is the closure the
feature turns on (with the default set, over it), the member's own features that its sources read
(`feature = "F"` as a cfg writes it, or the `CARGO_FEATURE_` variable of the feature's name in its
build script) and every
dependency and dependency feature the closure enables. Two features with one form compile the same
code, so the second is folded into the first: an alias of another feature, a feature that only
turns dependencies on that another already turns on, and, over the default set, a feature the
default already holds (the default build is the other lanes'). A feature's own name counts only
where a source reads it, which is the one fact the manifest alone does not hold.

    each_feature.py parts            the members that declare a feature, by package name, a line each
    each_feature.py forms PACKAGE    the cargo arguments of each form of PACKAGE, a line each, then
                                     the features folded into it after a tab
    each_feature.py --selftest
"""

from __future__ import annotations

import re
import sys
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lane_graph  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
CRATES = REPO / "crates"


def workspace_manifests(crates: Path = CRATES) -> list[Path]:
    """The manifests of the workspace's members, in the order `[workspace] members` names them."""
    doc = lane_graph.read_toml((crates / "Cargo.toml").read_text(encoding="utf-8"))
    workspace = doc.get("workspace") or {}
    excluded = {(crates / e).resolve() for e in workspace.get("exclude") or []}
    found: list[Path] = []
    for name in workspace.get("members") or []:
        dirs = sorted(crates.glob(name)) if any(c in name for c in "*?[") else [crates / name]
        for directory in dirs:
            manifest = directory / "Cargo.toml"
            if manifest.is_file() and directory.resolve() not in excluded and manifest not in found:
                found.append(manifest)
    if "package" in doc:
        found.append(crates / "Cargo.toml")
    return found


# A feature as a cfg reads it, and as cargo hands it to a build script.
FEATURE_READ = re.compile(r'feature\s*=\s*"([A-Za-z0-9_-]+)"')
BUILD_ENV_READ = re.compile(r"CARGO_FEATURE_([A-Z0-9_]+)")


class Member(NamedTuple):
    #: the `[features]` table, in the manifest's order
    table: dict[str, tuple[str, ...]]
    #: each dependency by the name the manifest calls it, and whether it is optional
    optional: dict[str, bool]
    #: the member's own features its sources read
    read: frozenset[str]


def features_of(manifest_text: str, workspace_text: str, where: str) -> tuple[str, Member]:
    """The package's name and its feature model. SystemExit for a manifest that does not read as a
    package."""
    doc = lane_graph.read_toml(manifest_text)
    name = (doc.get("package") or {}).get("name")
    model = lane_graph.feature_model(manifest_text, workspace_text)
    if model is None or not isinstance(name, str):
        raise SystemExit(f"each-feature: {where}: the manifest does not read as a package")
    optional: dict[str, bool] = {}
    for dep in model.deps:
        optional[dep.name] = optional.get(dep.name, True) and dep.optional
    return name, Member(dict(model.features), optional, frozenset())


def sources_read(directory: Path, table: dict[str, tuple[str, ...]]) -> frozenset[str]:
    """The features of `table` the Rust sources under `directory` name, as a cfg or a build
    script's environment does."""
    by_env = {f.upper().replace("-", "_"): f for f in table}
    read: set[str] = set()
    for path in directory.rglob("*.rs"):
        if "target" in path.relative_to(directory).parts:
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        read.update(m.group(1) for m in FEATURE_READ.finditer(text) if m.group(1) in table)
        read.update(by_env[m.group(1)] for m in BUILD_ENV_READ.finditer(text) if m.group(1) in by_env)
    return frozenset(read)


def members(crates: Path = CRATES) -> dict[str, Member]:
    """Each member that declares a feature, by package name, with its model."""
    workspace_text = (crates / "Cargo.toml").read_text(encoding="utf-8")
    out: dict[str, Member] = {}
    for manifest in workspace_manifests(crates):
        name, member = features_of(manifest.read_text(encoding="utf-8"), workspace_text,
                                   str(manifest))
        if name in out:
            raise SystemExit(f"each-feature: two members are named {name}")
        if any(f != "default" for f in member.table):
            out[name] = member._replace(read=sources_read(manifest.parent, member.table))
    return out


def form_of(member: Member, asked: list[str]) -> frozenset[tuple[str, ...]]:
    """What a build that asks `asked` compiles: the read features of the closure, and each
    dependency and dependency feature it turns on (a weak one only where the dependency is on)."""
    own: set[str] = set()
    deps: set[str] = set()
    weak: set[tuple[str, str]] = set()
    strong: set[tuple[str, str]] = set()
    todo = list(asked)
    while todo:
        value = todo.pop()
        if value in member.table:
            if value not in own:
                own.add(value)
                todo.extend(member.table[value])
        elif value.startswith("dep:"):
            deps.add(value[len("dep:"):])
        elif "/" in value:
            dep, feature = value.split("/", 1)
            if dep.endswith("?"):
                weak.add((dep[:-1], feature))
            else:
                deps.add(dep)
                strong.add((dep, feature))
        else:
            deps.add(value)
    on = {d for d in deps if d in member.optional} | {d for d, opt in member.optional.items() if not opt}
    strong |= {w for w in weak if w[0] in on}
    return frozenset({("feature", f) for f in own if f in member.read}
                     | {("dep", d) for d in deps if member.optional.get(d, False)}
                     | {("dep-feature", d, f) for d, f in strong})


def forms(member: Member) -> list[tuple[str, list[str]]]:
    """The cargo arguments of each form and the features folded into it: every feature over the
    default set (one the default already holds folds into the default build, which is not this
    lane's), then over none, the first feature of each form in the manifest's order its name."""
    features = [f for f in member.table if f != "default"]
    out: list[tuple[str, list[str]]] = []
    for base, args in ((["default"] if "default" in member.table else [], "--features"),
                       ([], "--no-default-features --features")):
        # The base itself is the default build or the bare one, C1cf's: a feature that adds
        # nothing to it is folded into it and built by neither form here.
        seen: dict[frozenset, int] = {form_of(member, base): -1}
        for feature in features:
            form = form_of(member, base + [feature])
            if form in seen:
                if seen[form] >= 0:
                    out[seen[form]][1].append(feature)
                continue
            seen[form] = len(out)
            out.append((f"{args} {feature}", []))
    return out


def selftest() -> int:
    import tempfile

    failures: list[str] = []

    def expect(what: str, ok: bool) -> None:
        if not ok:
            failures.append(what)

    with tempfile.TemporaryDirectory() as tmp:
        crates = Path(tmp)
        (crates / "Cargo.toml").write_text(
            '[workspace]\nmembers = ["a", "b*", "gone"]\nexclude = ["b-out"]\n'
            '[workspace.dependencies]\nx = "1"\n', encoding="utf-8")
        for directory, text in (
            ("a", '[package]\nname = "pa"\n[features]\ndefault = ["f"]\nf = []\ng = ["dep:x"]\n'
                  'alias = ["g"]\nread-alias = ["g"]\nweak = ["x?/s"]\nstrong = ["x/s"]\n'
                  'nothing = []\nenv = []\n'
                  '[dependencies]\nx = { workspace = true, optional = true }\n'
                  'y = { version = "1", optional = true }\n'),
            ("b1", '[package]\nname = "pb"\n'),
            ("b2", '[package]\nname = "pc"\n[features]\nh = []\n'),
            ("b-out", '[package]\nname = "pd"\n[features]\ni = []\n'),
        ):
            (crates / directory).mkdir()
            (crates / directory / "Cargo.toml").write_text(text, encoding="utf-8")
        (crates / "a" / "src").mkdir()
        (crates / "a" / "src" / "lib.rs").write_text(
            '#[cfg(feature = "f")]\nmod f;\n#[cfg(feature = "g")]\nmod g;\n'
            '#[cfg(feature = "read-alias")]\nmod r;\n', encoding="utf-8")
        (crates / "a" / "build.rs").write_text('fn main() { std::env::var("CARGO_FEATURE_ENV"); }\n',
                                               encoding="utf-8")
        (crates / "b2" / "h.rs").write_text('#[cfg(feature = "h")]\nfn h() {}\n', encoding="utf-8")
        found = members(crates)
        expect("a member with no feature is no part", "pb" not in found)
        expect("a glob member is read", "pc" in found)
        expect("an excluded member is no part", "pd" not in found)
        expect("a member is named by its package, not its directory", "a" not in found)
        expect("the parts are in the order the members are named", list(found) == ["pa", "pc"])
        a = found["pa"]
        # Turned red by a reading that misses a cfg or a build script's environment.
        expect("the features the sources read are read", a.read == {"f", "g", "read-alias", "env"})
        got = {args: folded for args, folded in forms(a)}
        # Turned red by keeping a feature's own name where no source reads it (alias would stand).
        expect("an alias no source reads folds into the feature it names",
               got.get("--features g") == ["alias"]
               and got.get("--no-default-features --features g") == ["alias"])
        expect("an alias a source reads is a form of its own",
               "--features read-alias" in got and "--no-default-features --features read-alias" in got)
        expect("a feature the default holds is no form over the default",
               "--features f" not in got and "--no-default-features --features f" in got)
        expect("a feature that adds nothing is no form over either base",
               not any(k.endswith(" nothing") for k in got))
        expect("a weak dependency feature with its dependency off adds nothing",
               not any(k.endswith(" weak") for k in got))
        expect("a strong dependency feature turns its dependency on",
               "--features strong" in got and form_of(a, ["strong"]) != form_of(a, ["g"]))
        expect("a feature a build script reads is a form", "--features env" in got)
        expect("the forms come over the default first, in the manifest's order",
               [k for k in got][:4] == ["--features g", "--features read-alias", "--features strong",
                                        "--features env"])
    try:
        features_of("[features]\nf = []\n", "", "x/Cargo.toml")
        expect("a manifest with no package is refused", False)
    except SystemExit as e:
        expect("a refused manifest names itself", "x/Cargo.toml" in str(e))
    for line in failures:
        print(f"  each-feature selftest FAIL: {line}", file=sys.stderr)
    if failures:
        return 1
    print("  each-feature selftest: ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["parts"]:
        for name in members():
            print(name)
        return 0
    if len(argv) == 2 and argv[0] == "forms":
        found = members()
        if argv[1] not in found:
            print(f"each-feature: {argv[1]} is no member that declares a feature", file=sys.stderr)
            return 1
        for args, folded in forms(found[argv[1]]):
            print(f"{args}\t{' '.join(folded)}".rstrip("\t"))
        return 0
    print("usage: each_feature.py parts | forms PACKAGE | --selftest", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
