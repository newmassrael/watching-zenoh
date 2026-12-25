#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3009 (no register item) -- the cargo workspaces this repository builds, as
ONE definition for the gates that ask what a build pulls.

## Why this exists

This repository builds packages of three cargo workspaces, not one: `crates/`
(the wz stack), `xtask/` (the codegen driver) and SCE's own, of which
`scripts/build-sce.sh` builds the generator `sce-build` and nothing else. Every
gate that read `cargo metadata` read `crates/` alone, and that was exact for as
long as the codegen toolchain sat inside `crates/`'s own closure, because the
forge runtime's build script pulled it there.

The SCE pin of R3009 took the toolchain out of that build script. `libxml` and
`sce-build` then left the `crates/` graph and live only in SCE's, and three gates
changed behaviour without a line of theirs changing:

* `apt_package_census.py`'s shortfall arm found no build script probing
  pkg-config and reported an EMPTY population;
* `prose_build_closure_gate.py` lost the vocabulary its denials resolve
  against (`libxml` was no longer a build-time package it could see), so every
  denial of the toolchain went unadjudicated and its floor read zero;
* `prose_dep_graph_gate.py` could no longer resolve a sentence naming
  `sce-build`, which exists, because it looked only where it no longer is.

Each of those is the same defect: the question was about THIS REPOSITORY's
builds and the answer was read from one of its workspaces. A new workspace is
added here, once, and every reader sees it.

## What it offers

`metadata(name)` is one workspace's `cargo metadata --all-features`, cached.
`merged_active()` is a metadata-shaped document over all of them, each
workspace first cut to the packages ITS build activates (the feature
unification differs between workspaces, so activation must be decided inside
each before the packages are unioned, never after).
"""

from __future__ import annotations

import functools
import json
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cargo_activation  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]

# name -> manifest. The ONE place the list is written, `cargo_workspaces.rs` its port.
MANIFESTS: dict[str, Path] = {
    # The wz stack: its packages are under `crates/`, its manifest is the root's.
    "crates": ROOT / "Cargo.toml",
    "xtask": ROOT / "xtask" / "Cargo.toml",
    "sce": ROOT / "vendor" / "sce" / "Cargo.toml",
}

# A workspace this repository builds ONE package of: its other members, and what only they reach,
# are no build of this repository.
BUILT_PACKAGE: dict[str, str] = {
    "sce": "sce-build",  # scripts/build-sce.sh
}


def built_part(meta: dict, package: str) -> dict:
    """`meta` with `package` as its one member, which is where `cargo_activation` starts, and with the
    packages it reaches alone: a name only another member pulls in is none of this repository's."""
    members = set(meta["workspace_members"])
    kept = [p["id"] for p in meta["packages"] if p["id"] in members and p["name"] == package]
    if not kept:
        raise RuntimeError(f"no member of the workspace is `{package}`, the package built from it")
    pulled = {node["id"]: [dep["pkg"] for dep in node["deps"]] for node in meta["resolve"]["nodes"]}
    reached, todo = set(kept), list(kept)
    while todo:
        for dep in pulled[todo.pop()]:
            if dep not in reached:
                reached.add(dep)
                todo.append(dep)
    return {**meta, "workspace_members": kept,
            "packages": [p for p in meta["packages"] if p["id"] in reached],
            "resolve": {**meta["resolve"], "nodes": [n for n in meta["resolve"]["nodes"] if n["id"] in reached]}}


@functools.lru_cache(maxsize=None)
def metadata(name: str) -> dict:
    """`cargo metadata --all-features` of workspace `name`.

    All features because the callers' questions are about what ANY build may
    demand or pull, and a denial has to hold under every feature selection.
    """
    proc = subprocess.run(
        [
            "cargo", "metadata", "--all-features", "--format-version", "1",
            "--manifest-path", str(MANIFESTS[name]),
        ],
        capture_output=True, text=True, check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"`cargo metadata` failed for the `{name}` workspace "
            f"(rc={proc.returncode}): {proc.stderr[:400]}"
        )
    meta = json.loads(proc.stdout)
    return built_part(meta, BUILT_PACKAGE[name]) if name in BUILT_PACKAGE else meta


def merged_active() -> dict:
    """One metadata-shaped document: the packages every workspace's build
    ACTIVATES, unioned by package id, and every workspace's members.

    Only `packages` and `workspace_members` are meaningful in the result. The
    `resolve` section is deliberately dropped: it is per-workspace feature
    unification, and a union of two unifications describes no build.
    """
    packages: dict[str, dict] = {}
    members: list[str] = []
    for name in MANIFESTS:
        meta = metadata(name)
        active = cargo_activation.activated_packages(meta)
        for pkg in meta["packages"]:
            if pkg["id"] in active:
                packages.setdefault(pkg["id"], pkg)
        members.extend(m for m in meta["workspace_members"] if m not in members)
    return {"packages": list(packages.values()), "workspace_members": members}


def selftest() -> int:
    """Every declared workspace resolves, and the merge sees what only one of
    them carries: `xtask` as a member, and a package present in SCE's graph and
    absent from `crates`. Of SCE's workspace it sees the generator's part alone."""
    names = {n: {p["name"] for p in metadata(n)["packages"]} for n in MANIFESTS}
    merged = merged_active()
    merged_names = {p["name"] for p in merged["packages"]}
    member_names = {
        p["name"] for p in merged["packages"] if p["id"] in set(merged["workspace_members"])
    }
    only_sce = (names["sce"] - names["crates"]) & merged_names
    failures: list[str] = []
    if not only_sce:
        failures.append(
            "no package only the `sce` workspace carries survived the merge's activation cut, so "
            "the merge would be indistinguishable from reading `crates` alone"
        )
    if "xtask" not in member_names:
        failures.append("the merge lost `xtask` as a member")
    # Hand-written: which package of SCE's workspace a build of this repository makes.
    of_sce = {n for n in member_names if n.startswith("sce-")}
    if of_sce != {"sce-build"}:
        failures.append(f"the members taken from SCE's workspace are {sorted(of_sce)}")

    whole = {
        "packages": [{"id": i, "name": i.split(" ")[0]} for i in ("gen 1", "other 1", "dep 1", "far 1", "side 1")],
        "workspace_members": ["gen 1", "other 1"],
        "resolve": {"nodes": [{"id": i, "deps": [{"pkg": d} for d in deps]} for i, deps in (
            ("gen 1", ["dep 1"]), ("other 1", ["dep 1", "side 1"]), ("dep 1", ["far 1"]),
            ("far 1", []), ("side 1", []))]},
    }
    cut = built_part(whole, "gen")
    if cut["workspace_members"] != ["gen 1"]:
        failures.append("a workspace cut to one package kept another member")
    if not ([p["name"] for p in cut["packages"]] == ["gen", "dep", "far"]
            and [n["id"] for n in cut["resolve"]["nodes"]] == ["gen 1", "dep 1", "far 1"]):
        failures.append(f"a workspace cut to one package holds {cut['packages']}, {cut['resolve']}")
    for absent in ("gone", "dep"):
        try:
            built_part(whole, absent)
            failures.append(f"`{absent}`, no member, was taken as the package built")
        except RuntimeError as refusal:
            if f"`{absent}`" not in str(refusal):
                failures.append(f"the refusal does not name `{absent}`: {refusal}")
    for what in failures:
        print(f"cargo-workspaces: SELFTEST FAIL -- {what}")
    if failures:
        return 1
    print(
        f"cargo-workspaces: selftest OK -- {len(MANIFESTS)} workspace(s), "
        f"{len(only_sce)} package(s) only the generator's build carries, all reachable "
        f"through the merged document"
    )
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    print("usage: cargo_workspaces.py --selftest")
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
