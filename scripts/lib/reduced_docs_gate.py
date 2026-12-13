#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The gate is its port, run as scripts/wz-verify.sh reduced_docs_gate by every
# caller of the gate. This file stays for measure, weights and ledger --write,
# which build or write, a driver's work the port refuses, and for the modules
# that import it until they are ported: lib/reduced_points_gate.py.
"""R3802 (no register item) — Layer C1bzr: every crate's docs build in its REDUCED configurations,
or spend exactly the ledger.

WHAT IS MEASURED. `doc_feature_sets.py --reduced` names the configurations: each largest set of a
crate without one feature it holds. Its docstring says why that family finds the links that
resolve with every feature on and break without one. This script documents each configuration
with `cargo doc --message-format=short` and reads every rustdoc and rustc error with its place.

WHAT A FINDING IS. One defect shows up in every configuration that gives up the feature it needs,
so a finding is counted once, by where it is: `(crate, file, message)`, with the number of
distinct positions in that file carrying that message. The line and column are not part of the
key, so an edit above a finding does not move the ledger; they are printed with every finding,
with the configurations it was seen in, so a reader can go straight to it.

WHAT A REFUSAL IS. Some reduced configurations are ones a crate turns away on purpose, with a
`compile_error!` guard: `wz-session-core` refuses the lifecycle verbs without a secure channel,
`wz-runtime-coop` a runtime with no task pool. No consumer can build such a configuration, so it
has no docs to break, and the errors after the guard's own follow from it. A configuration whose
errors include a guard firing is recorded as that guard alone, `refused: <its message>`. Those
ledger lines are the crates' design, not debt: one moves when a guard or a feature set does, and
the commit that moves it says which. Whether an error is a guard is read from the source at the
place rustc points to, not from the wording.

THE LEDGER. When the lane was written its measurement of 532 configurations found 597 findings
at 741 places, 477 of them in `wz-session-core` and `wz-runtime-tokio`. They are carried in `reduced_docs_ledger.txt` with a count each, the
way C1bz began with 631 and the T1 orphans are carried: never silenced, and checked in BOTH
directions. A count above the ledger is a regression. A count below it, or a ledger line nothing
measured, is a stale ledger, and the fix is to lower the line in the commit that earned it.

SHARDS. Every configuration costs a `cargo doc`, several hundred of them, so hosted CI splits
them, and a shard takes a crate's configurations TOGETHER (`deal`). Each `cargo doc` of a crate
checks the crate's dependencies first, and those checks are kept in the shard's target: a second
configuration of the crate reuses every dependency whose features it does not change. Dealt one
configuration in turn to each shard (`k % shards`, as this lane first did), every shard documented
every crate and checked every crate's dependencies again, ten times over; dealt by crate, a crate's
dependencies are checked in the one shard (or the few, for a crate heavier than a shard's share)
that documents it. A crate weighs its configurations at its measured seconds per configuration
(`c1bzr_crate_weights.tsv`, refreshed from a run's own `C1bzr: <crate>, <n> configuration(s),
<s>s` lines with `weights`); the crates are laid end to end heaviest first and the line is cut into
equal lengths, one per shard, so a crate is split only where a cut falls through it and no shard
carries more than its share and one configuration. Dealt whole, heaviest first to the least
loaded shard, the last crates of the deal left shards a crate's weight apart, and the heaviest
shard of a sixteen-shard night was cancelled at the limit. Every shard
computes the same deal from the same tree, so the shards are a partition whatever the weights say:
they decide the balance, never which configurations are measured. A shard can judge the rising
direction alone. Only the union of every shard can judge the falling one, so each shard writes
what it measured and `settle` reads them all, and refuses a set of files that is not exactly one
of each shard of one partition, dealt alike: a shard that did not run must never read as a shard
that found nothing.

Usage:
    reduced_docs_gate.py measure --out FILE [--shard I --shards N] [--only "CRATE ..."]
                                             [--without FEATURE]
    reduced_docs_gate.py parts              the parts of the lane, `<crate>.<feature>` a line: each
                                             feature some reduced configuration of the crate gives
                                             up; `--only CRATE --without FEATURE` measures the part.
                                             Read from the manifests' text, not cargo: the planner
                                             lists them in an export with no submodule, and
                                             `measure` fails where the two readings part
    reduced_docs_gate.py parts --members    the parts of Layer C1bz, a member a line, read alike: a
                                             part documents the member in every set it declares
    reduced_docs_gate.py settle FILE...
    reduced_docs_gate.py weights LOG...     write `c1bzr_crate_weights.tsv` from the per-crate lines
                                             of a run's shard logs
    reduced_docs_gate.py ledger [--write] FILE...
                                             print the ledger the files measured, or write it
                                             under the ledger's header (the settle job's
                                             artifacts, from `gh run download`, are such files)
    reduced_docs_gate.py --selftest
Exit: 0 at the ledger; 1 above it, below it, or the input could not be read.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from collections import defaultdict
from collections.abc import Iterable
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import doc_feature_sets  # noqa: E402
import lane_graph  # noqa: E402
from no_allocator_link_gate import ZEPHYR_BUILD_VALUES  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
# The workspace's directory: its manifest is the repository root's, and cargo names a source in
# a diagnostic by its path from there.
WORKSPACE = REPO
LEDGER = Path(__file__).resolve().parent / "reduced_docs_ledger.txt"
WEIGHTS = Path(__file__).resolve().parent / "c1bzr_crate_weights.tsv"
# `  C1bzr: wz-session-core, 40 configuration(s), 308s`, after a hosted log's timestamp or not.
CRATE_LINE = re.compile(r"C1bzr: (?P<crate>\S+), (?P<count>\d+) configuration\(s\), (?P<seconds>\d+)s\s*$")

# `crates/wz-workload/src/mutation.rs:6:76: error: unresolved link to ...`
PLACED = re.compile(r"^(?P<path>[^\s:][^:]*):(?P<line>\d+):(?P<col>\d+): (?P<message>error.*)$")
UNPLACED = re.compile(r"^(?P<message>error(\[E\d+\])?: .*)$")
# The per-crate summary cargo prints after the findings, one per failing crate, not a finding.
SUMMARY = re.compile(r"^error: could not (document|compile) `")
NOWHERE = "-"
GUARD = "compile_error!"
REFUSED = "refused: "

Key = tuple[str, str, str]


def parse_findings(output: str) -> list[tuple[str, str, str]]:
    """`[(path, "line:col", message)]` of every error cargo printed."""
    found = []
    for line in output.splitlines():
        placed = PLACED.match(line)
        if placed:
            position = f"{placed['line']}:{placed['col']}"
            found.append((placed["path"], position, placed["message"]))
            continue
        unplaced = UNPLACED.match(line)
        if unplaced and not SUMMARY.match(line):
            found.append((NOWHERE, NOWHERE, unplaced["message"]))
    return found


def document(crate: str, arguments: list[str]) -> list[tuple[str, str, str]]:
    """The findings of one `cargo doc` of `crate`; a failure with none readable is one itself.

    A configuration that is a Zephyr image's (`wz-capi-pico` without `std` keeps only
    `os-zephyr`) reads values `west build` passes from Kconfig, a tick rate among them, and is
    documented with the stand-ins the no-allocator census builds those images with: they set
    constants, and no item or link of the docs depends on them."""
    out = subprocess.run(
        ["cargo", "doc", "-p", crate, "--no-deps", "--quiet", "--message-format=short", *arguments],
        cwd=WORKSPACE,
        env={**os.environ, **dict(ZEPHYR_BUILD_VALUES)},
        capture_output=True,
        text=True,
        check=False,
    )
    found = parse_findings(out.stdout + out.stderr)
    if out.returncode != 0 and not found:
        # "Could not read what failed" must never print as "measured clean".
        found.append((NOWHERE, NOWHERE, f"error: cargo doc exited {out.returncode} with no error it could read"))
    return refusals(found, WORKSPACE) or found


def refusals(found: list[tuple[str, str, str]], root: Path) -> list[tuple[str, str, str]]:
    """The findings that are a `compile_error!` guard firing, as `refused:` findings.

    A configuration a guard turns away is one no consumer can build, so it has no docs to break:
    what else it reports follows from the refusal and is not counted. The guard itself is."""
    guards = []
    for path, position, message in found:
        if path == NOWHERE:
            continue
        line, column = (int(n) for n in position.split(":"))
        try:
            text = (root / path).read_text(encoding="utf-8").splitlines()[line - 1]
        except (OSError, UnicodeDecodeError, IndexError):
            continue
        if text[column - 1 :].startswith(GUARD):
            guards.append((path, position, REFUSED + message.removeprefix("error: ")))
    return guards


def workspace_packages() -> list[dict]:
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=WORKSPACE,
        capture_output=True,
        text=True,
        check=False,
    )
    if out.returncode != 0:
        raise SystemExit(f"reduced-docs: cargo metadata failed: {out.stderr.strip()}")
    packages = sorted(json.loads(out.stdout)["packages"], key=lambda p: p["name"])
    if not packages:
        raise SystemExit("reduced-docs: cargo metadata listed no workspace member")
    return packages


def workspace_manifests(crates: Path = WORKSPACE) -> list[Path]:
    """The manifests of the workspace's members, as `[workspace] members` names them (a glob
    resolved against the directories that hold a manifest), read from the text alone."""
    doc = lane_graph.read_toml((crates / "Cargo.toml").read_text(encoding="utf-8"))
    workspace = doc.get("workspace") or {}
    names = workspace.get("members") or []
    excluded = {(crates / e).resolve() for e in workspace.get("exclude") or []}
    found: set[Path] = set()
    for name in names:
        for directory in sorted(crates.glob(name)) if any(c in name for c in "*?[") else [crates / name]:
            manifest = directory / "Cargo.toml"
            if manifest.is_file() and directory.resolve() not in excluded:
                found.add(manifest)
    if "package" in doc:
        found.add(crates / "Cargo.toml")
    return sorted(found)


def _bin_sources(root: Path, package: dict, doc: dict) -> list[str]:
    """The sources of the package's binaries: each `[[bin]]` and, unless `autobins = false`, the
    ones cargo finds (`src/main.rs`, `src/bin/*.rs`, `src/bin/*/main.rs`)."""
    out: list[str] = []
    for entry in doc.get("bin") or []:
        name = entry.get("name", "")
        path = entry.get("path")
        if path is None:
            path = "src/main.rs" if name == package.get("name") and (root / "src/main.rs").is_file() else (
                f"src/bin/{name}.rs" if (root / f"src/bin/{name}.rs").is_file() else f"src/bin/{name}/main.rs")
        out.append(str(root / path))
    if package.get("autobins", True):
        auto = [root / "src/main.rs"] if (root / "src/main.rs").is_file() else []
        bin_dir = root / "src/bin"
        if bin_dir.is_dir():
            auto += sorted(bin_dir.glob("*.rs")) + sorted(p for p in bin_dir.glob("*/main.rs"))
        out += [str(p) for p in auto if str(p) not in out]
    return out


def manifest_package(manifest: Path, workspace_text: str) -> dict:
    """A member as `cargo metadata --no-deps` describes it, as far as the lane reads it (its
    name, features, `[package.metadata]`, dependencies and the targets `cargo doc` documents),
    from the manifest's text: the planner lists the parts in an export of the tree that has no submodule,
    where cargo cannot load the workspace. An optional dependency no feature names as `dep:`
    is a feature of its own name, as cargo makes it."""
    root = manifest.parent
    doc = lane_graph.read_toml(manifest.read_text(encoding="utf-8"))
    package = doc.get("package") or {}
    model = lane_graph.feature_model(manifest.read_text(encoding="utf-8"), workspace_text)
    if model is None or not isinstance(package.get("name"), str):
        raise SystemExit(f"reduced-docs: {manifest}: the manifest does not read as a package")
    features = {name: list(values) for name, values in model.features.items()}
    named_deps = {v[len("dep:"):] for values in features.values() for v in values if v.startswith("dep:")}
    for dep in model.deps:
        if dep.optional and dep.name not in named_deps and dep.name not in features:
            features[dep.name] = [f"dep:{dep.name}"]
    # In name order, as cargo lists them: the least giving-up among several is the first in it.
    features = dict(sorted(features.items()))
    targets: list[dict] = []
    lib = doc.get("lib") or {}
    lib_path = lib.get("path", "src/lib.rs")
    if "lib" in doc or (root / lib_path).is_file():
        kinds = ["proc-macro"] if lib.get("proc-macro") or lib.get("proc_macro") else list(
            lib.get("crate-type") or lib.get("crate_type") or ["lib"])
        targets.append({"kind": kinds, "src_path": str(root / lib_path)})
    targets += [{"kind": ["bin"], "src_path": src} for src in _bin_sources(root, package, doc)]
    build = package.get("build")
    if isinstance(build, str):
        targets.append({"kind": ["custom-build"], "src_path": str(root / build)})
    elif build is None and (root / "build.rs").is_file():
        targets.append({"kind": ["custom-build"], "src_path": str(root / "build.rs")})
    dependencies = [
        {"name": dep.package, "rename": dep.name if dep.name != dep.package else None,
         "kind": None if dep.kind == "normal" else dep.kind, "optional": dep.optional,
         "uses_default_features": dep.default, "features": list(dep.features), "target": dep.target}
        for dep in model.deps]
    return {"name": package["name"], "features": features, "metadata": package.get("metadata"),
            "targets": targets, "dependencies": dependencies, "manifest_path": str(manifest)}


def manifest_packages(crates: Path = WORKSPACE) -> list[dict]:
    """Every member, read as `manifest_package` reads one, in name order."""
    workspace_text = (crates / "Cargo.toml").read_text(encoding="utf-8")
    return sorted((manifest_package(m, workspace_text) for m in workspace_manifests(crates)),
                  key=lambda p: p["name"])


def manifest_disagreements(cargo: list[dict], read: list[dict]) -> list[str]:
    """Where the manifests' reading (`manifest_packages`) and `cargo metadata` describe the
    members apart, in what the parts are made of: the members, their features, their
    `[package.metadata]`, their dependencies on each other and the sources `cargo doc`
    documents. A part the planner lists from
    the one and the lane measures from the other must be the same configurations."""
    by_cargo = {p["name"]: p for p in cargo}
    by_text = {p["name"]: p for p in read}
    members = set(by_cargo) & set(by_text)

    def on_members(package: dict) -> list[tuple]:
        return sorted(
            (d["name"], d.get("rename") or "", bool(d["optional"]), bool(d["uses_default_features"]),
             tuple(sorted(d["features"])), bool(d.get("target")))
            for d in package.get("dependencies", []) if d.get("kind") is None and d["name"] in members)

    out = [f"{name}: a member by {'cargo' if name in by_cargo else 'its manifest'} alone"
           for name in sorted(set(by_cargo) ^ set(by_text))]
    for name in sorted(members):
        c, t = by_cargo[name], by_text[name]
        if c["features"] != t["features"]:
            out.append(f"{name}: features differ")
        if (c.get("metadata") or None) != (t.get("metadata") or None):
            out.append(f"{name}: [package.metadata] differs")
        if on_members(c) != on_members(t):
            out.append(f"{name}: the dependencies on members differ")
        if doc_feature_sets.documented_sources(c) != doc_feature_sets.documented_sources(t):
            out.append(f"{name}: the documented sources differ")
    return out


def configurations(packages: list[dict]) -> list[tuple[str, str, list[str]]]:
    """`[(crate, label, cargo arguments)]` for the whole workspace, in the fixed shard order."""
    listed = []
    for package in packages:
        try:
            reduced = doc_feature_sets.reduced_arguments(package)
        except doc_feature_sets.ManifestError as error:
            raise SystemExit(f"reduced-docs: {package['name']}: {error}")
        listed.extend((package["name"], label, arguments) for label, arguments in reduced)
    return listed


def workspace_of(packages: list[dict]) -> doc_feature_sets.Workspace:
    """The workspace `packages` describe, its guards read from the disk: what settles a reduced
    configuration reads alike from cargo and from the manifests (`manifest_disagreements`)."""
    return doc_feature_sets.Workspace(packages, doc_feature_sets.tree_guards)


def given_up(package: dict, workspace: doc_feature_sets.Workspace) -> dict[str, list[str]]:
    """Each reduced configuration of the crate, by its label, and the features whose giving up
    compiles it (`doc_feature_sets.reduced_points`): the one in the label first."""
    texts = [path.read_text(encoding="utf-8", errors="replace")
             for path in doc_feature_sets.documented_sources(package)]
    named = doc_feature_sets.named_features(package["features"], texts)
    reduced = doc_feature_sets.reduced_points(package, named, workspace)
    return {label: given for label, _, given, _ in reduced}


def part_names(crate: str, given: dict[str, list[str]]) -> list[str]:
    """The parts of one crate, `<crate>.<feature>`: each feature one of its reduced configurations
    gives up, in name order. A part measures every configuration that gives its feature up."""
    return [f"{crate}.{feature}" for feature in sorted({f for features in given.values() for f in features})]


def member_parts(packages: list[dict]) -> list[str]:
    """The parts of Layer C1bz, `<crate>`: each member once, in name order."""
    return sorted({package["name"] for package in packages})


def read_weights(text: str) -> dict[str, float]:
    """`<crate> <seconds per configuration>` lines; `#` starts a comment."""
    weights: dict[str, float] = {}
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        fields = line.split()
        try:
            crate, rate = fields[0], float(fields[1])
        except (IndexError, ValueError):
            raise ValueError(f"line {number}: {raw!r} is not '<crate> <seconds per configuration>'")
        if len(fields) != 2 or rate < 0 or crate in weights:
            raise ValueError(f"line {number}: {raw!r} is malformed or repeats a crate")
        weights[crate] = rate
    return weights


def deal(crates: list[str], shards: int, rates: dict[str, float]) -> list[int]:
    """The shard of each configuration, given the crate of each in the workspace's fixed order.

    The crates are laid end to end, heaviest first (ties by name), each its configurations in
    their order, and the line is cut into `shards` equal lengths: a configuration goes to the
    shard its middle falls in. A crate's configurations stay together but where a cut falls
    through them, so a shard's dependencies are checked for few crates, and no shard carries
    more than its share and one configuration (half of one at either cut). A crate with no rate weighs the median
    rate, and no crate weighs under a second per configuration. The arithmetic is in whole
    milliseconds, so the port computes the same deal; the result depends on the list and the
    rates alone."""
    if shards < 1:
        raise ValueError("a deal needs at least one shard")
    known = sorted(rates.values())
    median = known[len(known) // 2] if known else 1.0
    members: dict[str, list[int]] = {}
    for index, crate in enumerate(crates):
        members.setdefault(crate, []).append(index)
    # A floor of a second: no `cargo doc` is free, and a weightless crate would sit on no length.
    rate = {crate: int(max(rates.get(crate, median), 1.0) * 1000 + 0.5) for crate in members}
    whole = sum(len(indices) * rate[crate] for crate, indices in members.items())
    owner = [0] * len(crates)
    laid = 0
    for crate in sorted(members, key=lambda c: (-len(members[c]) * rate[c], c)):
        for index in members[crate]:
            # The middle `laid + rate / 2` over the share `whole / shards`, kept whole by doubling.
            owner[index] = min(shards - 1, (2 * laid + rate[crate]) * shards // (2 * whole))
            laid += rate[crate]
    return owner


def crate_rates(lines: Iterable[str]) -> dict[str, float]:
    """Seconds per configuration of each crate, summed over every per-crate line of the logs."""
    counted: dict[str, list[float]] = {}
    for line in lines:
        found = CRATE_LINE.search(line)
        if found:
            tally = counted.setdefault(found["crate"], [0, 0.0])
            tally[0] += int(found["count"])
            tally[1] += int(found["seconds"])
    return {crate: round(seconds / count, 1) for crate, (count, seconds) in counted.items() if count}


class Measured:
    """Findings by key: the positions each was seen at, and the configurations."""

    def __init__(self) -> None:
        self.positions: dict[Key, set[str]] = defaultdict(set)
        self.seen_in: dict[Key, set[str]] = defaultdict(set)

    def add(self, crate: str, label: str, found: list[tuple[str, str, str]]) -> None:
        for path, position, message in found:
            key = (crate, path, message)
            self.positions[key].add(position)
            self.seen_in[key].add(label)

    def counts(self) -> dict[Key, int]:
        return {key: len(positions) for key, positions in self.positions.items()}

    def to_json(self) -> list[dict]:
        return [
            {
                "crate": crate,
                "path": path,
                "message": message,
                "positions": sorted(self.positions[(crate, path, message)]),
                "configurations": sorted(self.seen_in[(crate, path, message)]),
            }
            for crate, path, message in sorted(self.positions)
        ]

    @classmethod
    def from_json(cls, rows: list[dict]) -> "Measured":
        measured = cls()
        for row in rows:
            key = (row["crate"], row["path"], row["message"])
            measured.positions[key].update(row["positions"])
            measured.seen_in[key].update(row["configurations"])
        return measured


def read_ledger(text: str) -> dict[Key, int]:
    """`crate<TAB>path<TAB>count<TAB>message` per line; `#` lines and blank lines are prose."""
    ledger: dict[Key, int] = {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) != 4 or not fields[2].isdigit() or int(fields[2]) < 1:
            raise ValueError(f"ledger line {number} is not crate<TAB>path<TAB>count<TAB>message")
        key = (fields[0], fields[1], fields[3])
        if key in ledger:
            raise ValueError(f"ledger line {number} repeats {key}")
        ledger[key] = int(fields[2])
    return ledger


def format_ledger(counts: dict[Key, int]) -> str:
    return "".join(
        f"{crate}\t{path}\t{counts[(crate, path, message)]}\t{message}\n"
        for crate, path, message in sorted(counts)
    )


def describe(measured: Measured, key: Key) -> str:
    crate, path, message = key
    places = ", ".join(sorted(measured.positions[key]))
    configs = sorted(measured.seen_in[key])
    shown = ", ".join(configs[:4]) + (f" and {len(configs) - 4} more" if len(configs) > 4 else "")
    return f"{crate} {path} [{places}] {message}\n      in {shown}"


def rising(measured: Measured, ledger: dict[Key, int]) -> list[str]:
    """A finding the ledger does not carry, or carries fewer of."""
    problems = []
    for key, count in sorted(measured.counts().items()):
        allowed = ledger.get(key, 0)
        if count > allowed:
            problems.append(f"{count} where the ledger carries {allowed}: {describe(measured, key)}")
    return problems


def falling(measured: Measured, ledger: dict[Key, int]) -> list[str]:
    """A ledger line above what the whole partition measured: lower it or drop it."""
    counts = measured.counts()
    problems = []
    for key, allowed in sorted(ledger.items()):
        count = counts.get(key, 0)
        if count < allowed:
            crate, path, message = key
            problems.append(f"the ledger carries {allowed}, measured {count}: {crate} {path} {message}")
    return problems


def measure(args: argparse.Namespace) -> int:
    if args.shards < 1 or not 0 <= args.shard < args.shards:
        print(f"reduced-docs FAIL: shard {args.shard} of {args.shards} is not a shard", file=sys.stderr)
        return 1
    packages = workspace_packages()
    members = {p["name"] for p in packages}
    only = set(args.only.split()) if args.only else None
    if only is not None:
        unknown = sorted(only - members)
        if unknown or not only:
            print(f"reduced-docs FAIL: --only names {unknown or 'nothing'}, not workspace members", file=sys.stderr)
            return 1
    # The planner lists the parts from the manifests' text (`parts`); a reading that drifts
    # from cargo's would run configurations no part names, or name a part no run measures.
    drift = manifest_disagreements(packages, manifest_packages())
    for problem in drift:
        print(f"  C1bzr FAIL: the manifests read apart from cargo metadata: {problem}", file=sys.stderr)
    if drift:
        return 1
    listed = configurations(packages)
    # A part (`parts`): of one crate, the configurations that give one feature up.
    without: set[str] | None = None
    if args.without is not None:
        if only is None or len(only) != 1:
            print("reduced-docs FAIL: --without gives up a feature of one crate; --only names that crate",
                  file=sys.stderr)
            return 1
        (crate,) = only
        given = given_up(next(p for p in packages if p["name"] == crate), workspace_of(packages))
        without = {label for label, features in given.items() if args.without in features}
        if not without:
            print(f"reduced-docs FAIL: no reduced configuration of {crate} gives up {args.without}", file=sys.stderr)
            return 1
    try:
        rates = read_weights(WEIGHTS.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        print(f"reduced-docs FAIL: {WEIGHTS.name}: {error}", file=sys.stderr)
        return 1
    owner = deal([crate for crate, _, _ in listed], args.shards, rates)
    # Settle refuses shards whose deals differ: their counts could add up and still overlap.
    dealt = hashlib.sha256(",".join(map(str, owner)).encode()).hexdigest()[:16]

    measured = Measured()
    mine = 0
    # Per crate: configurations measured and seconds spent, printed so a shard's clock is legible.
    spent: dict[str, list[float]] = {}
    # The same clock a configuration at a time, beside the findings: a shard cancelled at its
    # limit prints no per-crate line, and without these its crates would keep their old rates in
    # `weights` run after run, the very crates that made it slow. The job prints this file when
    # the findings are absent, in the line `weights` reads.
    with Path(args.out).with_suffix(".clock").open("w", encoding="utf-8") as clock:
        for index, (crate, label, arguments) in enumerate(listed):
            if owner[index] != args.shard or (only is not None and crate not in only):
                continue
            if without is not None and label not in without:
                continue
            mine += 1
            start = time.monotonic()
            measured.add(crate, label, document(crate, arguments))
            took = time.monotonic() - start
            tally = spent.setdefault(crate, [0, 0.0])
            tally[0] += 1
            tally[1] += took
            clock.write(f"  C1bzr: {crate}, 1 configuration(s), {took:.0f}s\n")
            clock.flush()
    for crate, (count, seconds) in spent.items():
        print(f"  C1bzr: {crate}, {count} configuration(s), {seconds:.0f}s")
    print(f"  C1bzr: shard {args.shard} of {args.shards}: {mine} of {len(listed)} configuration(s)")

    Path(args.out).write_text(
        json.dumps(
            {
                "shards": args.shards,
                "shard": args.shard,
                "only": sorted(only) if only is not None else None,
                "without": args.without,
                "total": len(listed),
                "measured": mine,
                "deal": dealt,
                "findings": measured.to_json(),
            },
            indent=1,
        )
        + "\n",
        encoding="utf-8",
    )
    if mine == 0 and only is not None:
        print("  C1bzr FAIL: --only selected no configuration", file=sys.stderr)
        return 1

    problems = rising(measured, read_ledger(LEDGER.read_text(encoding="utf-8")))
    for problem in problems:
        print(f"  C1bzr FAIL: {problem}")
    return 1 if problems else 0


def load_partition(paths: list[str]) -> tuple[Measured, int, int]:
    """The union of one complete partition's shard files: `(measured, total, configurations)`."""
    shards: dict[int, dict] = {}
    for path in paths:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
        if data.get("only") is not None:
            raise ValueError(f"{path} measured a subset; only the whole workspace settles")
        if data["shard"] in shards:
            raise ValueError(f"{path} repeats shard {data['shard']}")
        shards[data["shard"]] = data
    counts = {d["shards"] for d in shards.values()}
    totals = {d["total"] for d in shards.values()}
    deals = {d.get("deal") for d in shards.values()}
    if len(counts) != 1 or len(totals) != 1 or len(deals) != 1:
        raise ValueError(f"the files are of different partitions: shards {counts}, totals {totals}, deals {deals}")
    (count,) = counts
    (total,) = totals
    if sorted(shards) != list(range(count)):
        raise ValueError(f"shards {sorted(shards)} are not every shard of {count}")
    done = sum(d["measured"] for d in shards.values())
    if done != total:
        raise ValueError(f"the shards measured {done} of {total} configurations")
    measured = Measured()
    for data in shards.values():
        other = Measured.from_json(data["findings"])
        for key, positions in other.positions.items():
            measured.positions[key] |= positions
            measured.seen_in[key] |= other.seen_in[key]
    return measured, total, count


def settle(paths: list[str]) -> int:
    try:
        measured, total, count = load_partition(paths)
        ledger = read_ledger(LEDGER.read_text(encoding="utf-8"))
    except (OSError, ValueError, KeyError) as error:
        print(f"  C1bzr FAIL: {error}", file=sys.stderr)
        return 1
    problems = rising(measured, ledger) + falling(measured, ledger)
    for problem in problems:
        print(f"  C1bzr FAIL: {problem}")
    if problems:
        return 1
    print(
        f"  C1bzr: {total} reduced configuration(s) over {count} shard(s) document with exactly "
        f"the ledger's {len(ledger)} finding(s) at {sum(ledger.values())} place(s)"
    )
    return 0


def selftest() -> int:
    output = "\n".join(
        [
            "wz-x/src/a.rs:6:76: error: unresolved link to `A`: no item named `A` in scope",
            "wz-x/src/a.rs:28:7: error: unresolved link to `A`: no item named `A` in scope",
            "wz-x/src/b.rs:3:1: error[E0433]: cannot find `rt` in `wz`",
            "wz-x/src/b.rs:4:1: warning: unused import",
            "error[E0463]: can't find crate for `std`",
            "error: could not document `wz-x`",
            "error: could not compile `wz-x` (lib) due to 2 previous errors",
        ]
    )
    found = parse_findings(output)
    assert [f[0] for f in found] == ["wz-x/src/a.rs", "wz-x/src/a.rs", "wz-x/src/b.rs", NOWHERE], found
    assert found[2][2] == "error[E0433]: cannot find `rt` in `wz`", found

    # One defect in two configurations is one finding, counted by its distinct positions.
    measured = Measured()
    measured.add("wz-x", "all-without-a", found)
    measured.add("wz-x", "all-without-b", found[:2])
    counts = measured.counts()
    link = ("wz-x", "wz-x/src/a.rs", "error: unresolved link to `A`: no item named `A` in scope")
    assert counts[link] == 2, counts
    assert measured.seen_in[link] == {"all-without-a", "all-without-b"}

    # Both directions against a ledger, and the ledger's own shape.
    ledger = read_ledger("# prose\n\n" + format_ledger(counts))
    assert ledger == counts and not rising(measured, ledger) and not falling(measured, ledger)
    lower = dict(ledger)
    lower[link] = 1
    assert len(rising(measured, lower)) == 1 and not falling(measured, lower)
    stale = dict(ledger)
    stale[("wz-x", "wz-x/src/gone.rs", "error: x")] = 1
    assert not rising(measured, stale) and len(falling(measured, stale)) == 1
    for bad in ("a\tb\tc\n", "a\tb\t0\tm\n", "a\tb\t1\tm\na\tb\t2\tm\n"):
        try:
            read_ledger(bad)
        except ValueError:
            pass
        else:
            raise AssertionError(f"accepted ledger {bad!r}")

    # A guard firing replaces what the configuration reports; an error at any other place does not.
    with tempfile.TemporaryDirectory() as scratch:
        guarded = Path(scratch) / "wz-x" / "src"
        guarded.mkdir(parents=True)
        (guarded / "lib.rs").write_text('#[cfg(not(feature = "a"))]\ncompile_error!(\n    "no a"\n);\n')
        after = [
            ("wz-x/src/lib.rs", "2:1", "error: wz-x: needs `a`"),
            ("wz-x/src/b.rs", "9:9", "error[E0433]: cannot find `alloc`"),
            ("wz-x/src/lib.rs", "3:5", "error: not a guard"),
        ]
        assert refusals(after, Path(scratch)) == [("wz-x/src/lib.rs", "2:1", "refused: wz-x: needs `a`")]
        assert refusals(after[1:], Path(scratch)) == []
        assert refusals([(NOWHERE, NOWHERE, "error: x")], Path(scratch)) == []

    # The deal: the crates laid heaviest first and cut into equal lengths, a crate in contiguous
    # runs, every index dealt once, no shard past its share by more than one configuration.
    assert deal(["a"] * 4 + ["b"] * 4 + ["c"] * 2, 2, {"a": 1, "b": 1, "c": 1}) == [0] * 5 + [1] * 5
    assert deal(["h"] * 6 + ["l"] * 2, 2, {"h": 1, "l": 1}) == [0] * 4 + [1] * 4
    assert deal(["x", "y"], 2, {}) == [0, 1]
    assert deal(["z"] * 4 + ["w"] * 4, 2, {"z": 0, "w": 0}) == [1] * 4 + [0] * 4
    # One configuration's middle is the middle of the line.
    assert deal(["a"], 3, {"a": 5}) == [1]
    mixed = ["p"] * 30 + ["q"] * 7 + ["r"] * 2 + ["s"] * 11
    weights = {"p": 9, "q": 2, "r": 40, "s": 3}
    owner = deal(mixed, 4, weights)
    assert owner == deal(mixed, 4, weights) and set(owner) <= set(range(4)), owner
    # `p` heaviest, cut twice; `r` across the last cut; `s` and `q` whole on the last shard.
    assert owner == [0] * 11 + [1] * 11 + [2] * 8 + [3] * 7 + [2, 3] + [3] * 11, owner
    loads = [sum(weights[c] for c, s in zip(mixed, owner) if s == shard) for shard in range(4)]
    assert max(loads) <= sum(weights[c] for c in mixed) / 4 + max(weights.values()), loads
    for crate in "pqrs":
        runs = [owner[i] for i, c in enumerate(mixed) if c == crate]
        blocks = [shard for i, shard in enumerate(runs) if i == 0 or runs[i - 1] != shard]
        assert len(blocks) == len(set(blocks)), (crate, runs)
    try:
        deal(["a"], 0, {})
    except ValueError:
        pass
    else:
        raise AssertionError("dealt to no shard")
    assert read_weights("# rates\nwz 7.5\n\nzenoh 2  # cheap\n") == {"wz": 7.5, "zenoh": 2.0}
    for bad in ("wz\n", "wz x\n", "wz 1 2\n", "wz -1\n", "wz 1\nwz 2\n"):
        try:
            read_weights(bad)
        except ValueError:
            pass
        else:
            raise AssertionError(f"accepted weights {bad!r}")
    logged = [
        "2026-12-02T00:11:48.5874461Z   C1bzr: wz, 2 configuration(s), 91s",
        "  C1bzr: wz, 3 configuration(s), 9s",
        "  C1bzr: zenoh, 0 configuration(s), 0s",
        "  C1bzr: shard 0 of 10: 132 of 1313 configuration(s)",
    ]
    assert crate_rates(logged) == {"wz": 20.0}, crate_rates(logged)

    # Shards that dealt differently are not one partition, even when their counts add up.
    with tempfile.TemporaryDirectory() as scratch:
        files = []
        for shard, dealt in ((0, "d1"), (1, "d2")):
            path = Path(scratch) / f"shard-{shard}.json"
            body = {"shards": 2, "shard": shard, "only": None, "total": 2, "measured": 1, "deal": dealt}
            path.write_text(json.dumps({**body, "findings": Measured().to_json()}))
            files.append(str(path))
        try:
            load_partition(files)
        except ValueError:
            pass
        else:
            raise AssertionError("settled two deals as one partition")
        Path(files[1]).write_text(Path(files[1]).read_text().replace('"d2"', '"d1"'))
        assert load_partition(files)[1:] == (2, 2)

    # A JSON round trip keeps everything settle reads.
    again = Measured.from_json(json.loads(json.dumps(measured.to_json())))
    assert again.counts() == counts and again.seen_in == measured.seen_in

    # Red if the manifests' reading leaves a member out or in against `members`/`exclude`, loses
    # an optional dependency's own feature or makes one a `dep:` already names, or reads the
    # targets `cargo doc` documents apart from cargo's layout.
    with tempfile.TemporaryDirectory() as scratch:
        crates = Path(scratch) / "crates"
        written = {
            "Cargo.toml": '[workspace]\nmembers = ["a", "b*"]\nexclude = ["bx"]\n\n'
                          '[workspace.dependencies]\nw = "1"\n',
            "a/Cargo.toml": '[package]\nname = "a"\n\n[features]\nf = ["dep:x"]\ng = []\n\n'
                            '[dependencies]\nx = { version = "1", optional = true }\n'
                            'y = { version = "1", optional = true }\nw = { workspace = true, optional = true }\n\n'
                            '[lib]\ncrate-type = ["cdylib"]\n\n[package.metadata.wz-docs]\nfeature-sets = []\n',
            "a/src/lib.rs": "", "a/src/bin/tool.rs": "", "a/build.rs": "",
            "b1/Cargo.toml": '[package]\nname = "b1"\nautobins = false\n', "b1/src/main.rs": "",
            "bx/Cargo.toml": '[package]\nname = "bx"\n',
        }
        for rel, text in written.items():
            (crates / rel).parent.mkdir(parents=True, exist_ok=True)
            (crates / rel).write_text(text, encoding="utf-8")
        read = {p["name"]: p for p in manifest_packages(crates)}
        assert sorted(read) == ["a", "b1"], sorted(read)
        a = read["a"]
        assert a["features"] == {"f": ["dep:x"], "g": [], "y": ["dep:y"], "w": ["dep:w"]}, a["features"]
        assert a["metadata"] == {"wz-docs": {"feature-sets": []}}, a["metadata"]
        kinds = sorted((t["kind"][0], Path(t["src_path"]).relative_to(crates).as_posix()) for t in a["targets"])
        assert kinds == [("bin", "a/src/bin/tool.rs"), ("cdylib", "a/src/lib.rs"), ("custom-build", "a/build.rs")], kinds
        assert read["b1"]["targets"] == [], read["b1"]["targets"]
        # The same members read by cargo agree; one feature apart is named.
        assert manifest_disagreements(list(read.values()), list(read.values())) == []
        apart = [dict(a, features={**a["features"], "y": []}), read["b1"]]
        assert manifest_disagreements(apart, list(read.values())) == ["a: features differ"]
        assert manifest_disagreements([a], list(read.values())) == ["b1: a member by its manifest alone"]

    # A part is a crate and one feature some configuration gives up, aliases included, once each.
    given = {"slot-without-a": ["a", "c"], "slot-without-b": ["b"], "heap-without-a": ["a"]}
    assert part_names("wz-x", given) == ["wz-x.a", "wz-x.b", "wz-x.c"], part_names("wz-x", given)
    assert part_names("wz-x", {}) == []
    # A part of Layer C1bz is a member, once each, whatever its features.
    assert member_parts([{"name": "wz-y"}, {"name": "wz-x"}, {"name": "wz-y"}]) == ["wz-x", "wz-y"]

    print("reduced-docs selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    parser = argparse.ArgumentParser(prog="reduced_docs_gate.py")
    commands = parser.add_subparsers(dest="command", required=True)
    m = commands.add_parser("measure")
    m.add_argument("--out", required=True)
    m.add_argument("--shard", type=int, default=0)
    m.add_argument("--shards", type=int, default=1)
    m.add_argument("--only")
    m.add_argument("--without")
    p = commands.add_parser("parts")
    p.add_argument("--members", action="store_true")
    s = commands.add_parser("settle")
    s.add_argument("files", nargs="+")
    w = commands.add_parser("weights")
    w.add_argument("logs", nargs="+")
    led = commands.add_parser("ledger")
    led.add_argument("--write", action="store_true")
    led.add_argument("files", nargs="+")
    args = parser.parse_args(argv)
    if args.command == "measure":
        return measure(args)
    if args.command == "parts" and args.members:
        for name in member_parts(manifest_packages()):
            print(name)
        return 0
    if args.command == "parts":
        packages = manifest_packages()
        workspace = workspace_of(packages)
        for package in packages:
            for name in part_names(package["name"], given_up(package, workspace)):
                print(name)
        return 0
    if args.command == "settle":
        return settle(args.files)
    if args.command == "weights":
        fresh = crate_rates(
            line for log in args.logs for line in Path(log).read_text(encoding="utf-8", errors="replace").splitlines()
        )
        if not fresh:
            print("reduced-docs: the logs print no per-crate line", file=sys.stderr)
            return 1
        text = WEIGHTS.read_text(encoding="utf-8")
        # A crate the logs do not print (its shard was cancelled) keeps the rate it had.
        rates = {**read_weights(text), **fresh}
        header = [line for line in text.splitlines(keepends=True) if line.startswith("#")]
        body = "".join(f"{crate} {rate}\n" for crate, rate in sorted(rates.items()))
        WEIGHTS.write_text("".join(header) + body, encoding="utf-8")
        print(f"reduced-docs: {WEIGHTS.name}: {len(fresh)} of {len(rates)} crate(s) measured")
        return 0
    try:
        measured, _, _ = load_partition(args.files)
    except (OSError, ValueError, KeyError) as error:
        print(f"reduced-docs: {error}", file=sys.stderr)
        return 1
    lines = format_ledger(measured.counts())
    if not args.write:
        sys.stdout.write(lines)
        return 0
    # The header is prose a person wrote; only the findings are what was measured.
    header = [line for line in LEDGER.read_text(encoding="utf-8").splitlines(keepends=True) if line.startswith("#")]
    LEDGER.write_text("".join(header) + lines, encoding="utf-8")
    print(f"reduced-docs: {LEDGER.name}: {len(measured.counts())} finding line(s) written")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
