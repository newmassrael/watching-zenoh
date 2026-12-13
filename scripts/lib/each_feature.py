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

A build a member's code refuses by design (a `compile_error!`: a library that needs one of two
engines named, a pool form a runtime needs, two systems named at once) is no defect, and the
manifest states it, each with the words of the refusal, so a form is built as one that is a build:

    [[package.metadata.wz.each-feature.needs]]
    when = ["runtime"]              # a build that holds one of these (every build, left out)
    one-of = ["session-slot", "alloc"]   # names one of these: the first is what a form takes
    says = "needs a form of the task pool"

    [[package.metadata.wz.each-feature.excludes]]
    together = ["os-host", "os-zephyr"]  # no build holds two of these
    says = "each name the system the library is for"

    [[package.metadata.wz.each-feature.refused]]
    features = ["os-zephyr"]        # no build this lane makes holds one of these (a target's own)
    says = "WZ_TICKS_PER_SEC is not set"

A name is a feature of the member or `dependency/feature` of a dependency it names. A form that
leaves a need unmet takes the first feature of it that breaks no exclusion; a feature an exclusion
keeps out of the default set has no form over it (its form over none is built), and a feature
whose own build breaks an exclusion or holds a refused name (an aggregate of alternatives) has no
form at all. The declarations
are held to the code both ways: each one's refused build (`refusals`) is built too, and must fail
with its words, so a declaration whose refusal the code no longer makes fails, as a refusal no
declaration states fails in the form that meets it.

    each_feature.py parts            the members that declare a feature, by package name, a line each
    each_feature.py forms PACKAGE    the cargo arguments of each form of PACKAGE, a line each, then
                                     the features folded into it after a tab
    each_feature.py refusals PACKAGE the cargo arguments of each build PACKAGE declares refused, a
                                     line each, then the words of its refusal after a tab
    each_feature.py --check          every member's declarations read, and each shows its refusal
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
# The workspace's directory: its manifest is the repository root's.
WORKSPACE = REPO


def workspace_manifests(crates: Path = WORKSPACE) -> list[Path]:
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


class Needs(NamedTuple):
    #: the names a build that holds one of makes the need; empty for every build
    when: tuple[str, ...]
    #: the names one of which meets it, the first the one a form that meets none takes
    one_of: tuple[str, ...]
    #: the words of the refusal of a build that meets none
    says: str


class Excludes(NamedTuple):
    #: the names no build holds two of
    together: tuple[str, ...]
    #: the words of the refusal of a build that holds two
    says: str


class Refused(NamedTuple):
    #: the names no build of the lane holds one of
    features: tuple[str, ...]
    #: the words of the refusal of a build that holds one
    says: str



class Member(NamedTuple):
    #: the `[features]` table, in the manifest's order
    table: dict[str, tuple[str, ...]]
    #: each dependency by the name the manifest calls it, and whether it is optional
    optional: dict[str, bool]
    #: the member's own features its sources read
    read: frozenset[str]
    #: the builds the manifest declares its code refuses
    needs: tuple[Needs, ...] = ()
    excludes: tuple[Excludes, ...] = ()
    refused: tuple[Refused, ...] = ()


DECLARED = "[package.metadata.wz.each-feature]"


def declarations_of(doc: dict, table: dict[str, tuple[str, ...]], deps: dict[str, bool],
                    where: str) -> tuple[tuple[Needs, ...], tuple[Excludes, ...], tuple[Refused, ...]]:
    """The refused builds `doc` declares. SystemExit for a declaration that does not read as one."""

    def fail(what: str):
        raise SystemExit(f"each-feature: {where}: {DECLARED} {what}")

    metadata = (doc.get("package") or {}).get("metadata") or {}
    declared = (metadata.get("wz") or {}).get("each-feature") if isinstance(metadata, dict) else None
    if declared is None:
        return (), (), ()
    if not isinstance(declared, dict) or set(declared) - {"needs", "excludes", "refused"}:
        fail("holds `needs`, `excludes` and `refused` alone")

    def entries(key: str, keys: set[str]) -> list[dict]:
        value = declared.get(key, [])
        if not isinstance(value, list) or not all(isinstance(e, dict) for e in value):
            fail(f"`{key}` is no array of tables")
        for entry in value:
            if set(entry) - keys:
                fail(f"`{key}` holds {', '.join(sorted(set(entry) - keys))}, which it does not read")
        return value

    def names(entry: dict, key: str, least: int) -> tuple[str, ...]:
        value = entry.get(key, [])
        if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
            fail(f"`{key}` is no array of names")
        if len(value) < least:
            fail(f"`{key}` names fewer than {least}")
        for v in value:
            if v == "default" or (v not in table and not ("/" in v and v.split("/", 1)[0] in deps)):
                fail(f"`{key}` names {v}, a feature of neither the package nor a dependency")
        return tuple(value)

    def says(entry: dict) -> str:
        value = entry.get("says")
        if not isinstance(value, str) or not value.strip():
            fail("holds an entry with no `says`, the words of its refusal")
        return value

    needs = tuple(Needs(names(e, "when", 0), names(e, "one-of", 1), says(e))
                  for e in entries("needs", {"when", "one-of", "says"}))
    excludes = tuple(Excludes(names(e, "together", 2), says(e))
                     for e in entries("excludes", {"together", "says"}))
    refused = tuple(Refused(names(e, "features", 1), says(e))
                    for e in entries("refused", {"features", "says"}))
    return needs, excludes, refused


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
    table = dict(model.features)
    needs, excludes, refused = declarations_of(doc, table, optional, where)
    return name, Member(table, optional, frozenset(), needs, excludes, refused)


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


def members(crates: Path = WORKSPACE) -> dict[str, Member]:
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


def closure(member: Member, asked: list[str]) -> tuple[set[str], set[str], set[tuple[str, str]]]:
    """The member's own features a build that asks `asked` turns on, the dependencies, and each
    dependency feature (a weak one only where the dependency is on)."""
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
    return own, deps, strong


def form_of(member: Member, asked: list[str]) -> frozenset[tuple[str, ...]]:
    """What a build that asks `asked` compiles: the read features of the closure, and each
    dependency and dependency feature it turns on."""
    own, deps, strong = closure(member, asked)
    return frozenset({("feature", f) for f in own if f in member.read}
                     | {("dep", d) for d in deps if member.optional.get(d, False)}
                     | {("dep-feature", d, f) for d, f in strong})


def holds(member: Member, asked: list[str]) -> set[str]:
    """Every name a build that asks `asked` holds: its own features and each `dependency/feature`."""
    own, _, strong = closure(member, asked)
    return own | {f"{d}/{f}" for d, f in strong}


def _broken(member: Member, held: set[str], shown: Needs | Excludes | Refused | None) -> bool:
    return any(rule is not shown and sum(f in held for f in rule.together) > 1
               for rule in member.excludes) or any(
        rule is not shown and any(f in held for f in rule.features) for rule in member.refused)


def _unmet(member: Member, held: set[str], shown: Needs | Excludes | Refused | None) -> list[Needs]:
    return [rule for rule in member.needs
            if rule is not shown and (not rule.when or any(f in held for f in rule.when))
            and not any(f in held for f in rule.one_of)]


def complete(member: Member, asked: list[str],
             shown: Needs | Excludes | Refused | None = None) -> list[str] | None:
    """`asked` with what each need it leaves unmet takes: the first name of the need that breaks no
    exclusion (and, where `shown` is a need, leaves it unmet). None where an exclusion is broken
    or a need has no such name. `shown` is the declaration whose refusal the build is to show,
    which the completion leaves as it is, and a need only what it leaves out meets stays unmet
    beside it (its refusal is made too)."""
    asked = list(asked)
    left: list[Needs] = []
    for _ in range(len(member.needs) + 1):
        held = holds(member, asked)
        if _broken(member, held, shown):
            return None
        unmet = [rule for rule in _unmet(member, held, shown) if rule not in left]
        if not unmet:
            return asked
        for name in unmet[0].one_of:
            trial = holds(member, asked + [name])
            if not _broken(member, trial, shown) and not (
                    isinstance(shown, Needs) and any(f in trial for f in shown.one_of)):
                asked.append(name)
                break
        else:
            if shown is None:
                return None
            left.append(unmet[0])
    return None


def _args(base: str, asked: list[str]) -> str:
    return f"{base} --features {','.join(asked)}" if asked else base


def forms(member: Member) -> list[tuple[str, list[str]]]:
    """The cargo arguments of each form and the features folded into it: every feature over the
    default set (one the default already holds folds into the default build, which is not this
    lane's), then over none, the first feature of each form in the manifest's order its name, and
    after it what the declared needs of its build take."""
    features = [f for f in member.table if f != "default"]
    out: list[tuple[str, list[str]]] = []
    for base, args in ((["default"] if "default" in member.table else [], ""),
                       ([], "--no-default-features")):
        # The base itself is the default build or the smallest one that is a build, C1cf's: a
        # feature that adds nothing to it is folded into it and built by neither form here.
        seen: dict[frozenset, int] = {form_of(member, complete(member, base) or base): -1}
        for feature in features:
            asked = complete(member, base + [feature])
            if asked is None:
                if base or _broken(member, holds(member, [feature]), None):
                    # Refused beside the default set by a declaration, whose form over none is
                    # built, or refused by its own build, which the declaration's refusal shows.
                    continue
                # A need no name meets: the form is built as it is, and fails.
                asked = [feature]
            form = form_of(member, asked)
            if form in seen:
                if seen[form] >= 0:
                    out[seen[form]][1].append(feature)
                continue
            seen[form] = len(out)
            out.append((_args(args, asked[len(base):]).strip(), []))
    return out


def refusals(member: Member, where: str) -> list[tuple[str, str]]:
    """The cargo arguments of the build each declaration refuses, with the words of its refusal: a
    need's first `when` (or nothing) and an exclusion's first two names, over none, with what the
    other needs take. SystemExit for a declaration no build shows."""
    out: list[tuple[str, str]] = []
    for rule in (*member.needs, *member.excludes, *member.refused):
        start = (list(rule.when[:1]) if isinstance(rule, Needs) else
                 list(rule.together[:2]) if isinstance(rule, Excludes) else list(rule.features[:1]))
        asked = complete(member, start, rule)
        held = holds(member, asked) if asked is not None else set()
        if asked is None or (isinstance(rule, Needs) and any(f in held for f in rule.one_of)):
            raise SystemExit(f"each-feature: {where}: {DECLARED} no build of {start or 'none'} shows "
                             f"the refusal \"{rule.says}\": it meets its own declaration or "
                             "another one breaks it")
        out.append((_args("--no-default-features", asked), rule.says))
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
            '[workspace]\nmembers = ["a", "b*", "gone", "e"]\nexclude = ["b-out"]\n'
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
            ("e", '[package]\nname = "pe"\n[features]\ndefault = ["host"]\nhost = []\nzephyr = []\n'
                  'rt = []\nheap = []\nslot = []\npeer = ["rt"]\nlone = []\nboard = []\n'
                  'every = ["host", "zephyr"]\n'
                  '[[package.metadata.wz.each-feature.needs]]\none-of = ["host", "zephyr"]\n'
                  'says = "names a system"\n'
                  '[[package.metadata.wz.each-feature.needs]]\nwhen = ["rt"]\none-of = ["slot", "heap"]\n'
                  'says = "needs a pool"\n'
                  '[[package.metadata.wz.each-feature.excludes]]\ntogether = ["host", "zephyr"]\n'
                  'says = "names one system"\n'
                  '[[package.metadata.wz.each-feature.refused]]\nfeatures = ["board"]\n'
                  'says = "set by the board"\n'),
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
        (crates / "e" / "lib.rs").write_text(
            "".join(f'#[cfg(feature = "{f}")]\nmod m{i};\n'
                    for i, f in enumerate(("host", "zephyr", "rt", "heap", "slot", "peer", "lone",
                                           "board", "every")))
            , encoding="utf-8")
        found = members(crates)
        expect("a member with no feature is no part", "pb" not in found)
        expect("a glob member is read", "pc" in found)
        expect("an excluded member is no part", "pd" not in found)
        expect("a member is named by its package, not its directory", "a" not in found)
        expect("the parts are in the order the members are named", list(found) == ["pa", "pc", "pe"])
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
        expect("a member that declares nothing refuses nothing", refusals(a, "pa") == [])
        e = found["pe"]
        shaped = [args for args, _ in forms(e)]
        # Turned red by a form that is not completed by the declared needs, or by their order.
        expect("a form over none takes the first name of each need it leaves unmet",
               "--no-default-features --features peer,host,slot" in shaped
               and "--no-default-features --features lone,host" in shaped)
        expect("a form over the default takes what the default does not meet",
               "--features peer,slot" in shaped)
        expect("a feature that meets a need is a form with nothing taken",
               "--no-default-features --features zephyr" in shaped)
        # Turned red by building a form the declarations refuse beside the default set.
        expect("a feature an exclusion keeps out of the default set has no form over it",
               not any(a.startswith("--features zephyr") for a in shaped))
        expect("a feature the completed bare build holds folds into it",
               not any(a.startswith("--no-default-features --features host") for a in shaped))
        shown = dict(refusals(e, "pe"))
        # Turned red by a refused build that meets its own declaration or breaks another one.
        expect("a need of every build is shown by the bare build", shown.get("--no-default-features")
               == "names a system")
        expect("a need is shown by its first `when`, the other needs met",
               shown.get("--no-default-features --features rt,host") == "needs a pool")
        expect("an exclusion is shown by its first two names together",
               shown.get("--no-default-features --features host,zephyr") == "names one system")
        expect("a refused name is shown by its build, the needs met",
               shown.get("--no-default-features --features board,host") == "set by the board")
        # Turned red by building a feature whose own build a declaration refuses.
        expect("a refused name has no form", not any("board" in a for a in shaped))
        expect("an aggregate that breaks an exclusion by itself has no form",
               not any("every" in a for a in shaped))
    pe_text = '[package]\nname = "pe"\n[features]\nf = []\ng = []\n'
    for what, extra, says in (
            ("a name of no feature", 'one-of = ["nope"]\nsays = "x"\n', "names nope"),
            ("a key it does not read", 'one-of = ["f"]\nsays = "x"\nwhy = 1\n', "why"),
            ("an entry with no words", 'one-of = ["f"]\n', "no `says`"),
    ):
        try:
            features_of(pe_text + '[[package.metadata.wz.each-feature.needs]]\n' + extra, "", "e/Cargo.toml")
            expect(f"a declaration with {what} is refused", False)
        except SystemExit as err:
            expect(f"a declaration with {what} is refused by name", says in str(err))
    _, own_need = features_of(pe_text + '[[package.metadata.wz.each-feature.needs]]\nwhen = ["f"]\n'
                              'one-of = ["f"]\nsays = "x"\n', "", "e/Cargo.toml")
    try:
        refusals(own_need, "pe")
        expect("a need its own `when` meets is refused", False)
    except SystemExit as err:
        expect("a need its own `when` meets is refused with its words", '"x"' in str(err))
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
    if argv == ["--check"]:
        found = members()
        declared = 0
        for name, member in found.items():
            forms(member)
            for args, says in refusals(member, name):
                print(f"  each-feature check: {name} refuses {args}: \"{says}\"")
                declared += 1
        print(f"  each-feature check: {len(found)} members, {declared} refused builds declared: ok")
        return 0
    if len(argv) == 2 and argv[0] in ("forms", "refusals"):
        found = members()
        if argv[1] not in found:
            print(f"each-feature: {argv[1]} is no member that declares a feature", file=sys.stderr)
            return 1
        if argv[0] == "refusals":
            for args, says in refusals(found[argv[1]], argv[1]):
                print(f"{args}\t{says}")
            return 0
        for args, folded in forms(found[argv[1]]):
            print(f"{args}\t{' '.join(folded)}".rstrip("\t"))
        return 0
    print("usage: each_feature.py parts | forms PACKAGE | refusals PACKAGE | --check | --selftest",
          file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
