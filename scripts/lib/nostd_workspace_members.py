#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R2940 (no register item) — the workspace members that force
`sce-rust-runtime/no_std`, or the cooperative C library's lent-only receive,
derived.

`sce-rust-runtime`'s `no_std` and `http-send` are mutually exclusive (a
`compile_error!` in the runtime), and `wz-runtime-tokio` pulls `http-send`.
So any workspace member whose own dependency declarations switch `no_std` on
cannot share a feature-unified graph with the rest: `cargo test --workspace`
(Layer C1) and `cargo clippy --workspace` (Layer C2) must exclude it, and it is
built and tested on its own lane instead.

Those two lanes used to carry the excluded set as a hand-written list, twice.
R2916 gave `wz-runtime-zephyr` a `wz-session-core` dependency with `no_std` on,
nobody added it to either list, and C1 stopped compiling at all (hosted run
36338677128, and at HEAD). This derives the set from the resolved feature graph
instead: a member is in it when its OWN build -- `cargo tree -p <member>`, its
default features and its dev-dependencies, which is what the workspace lanes
unify -- enables `sce-rust-runtime feature "no_std"`.

The cooperative engine's C library is the second kind (docs/c-abi-engine-and-
memory.md, P1): `wz-capi-pico`'s default build names `os-host`, which
switches `wz-session-core/rx-lent-only` on, and `wz-runtime-tokio` refuses to
be built in a graph that has it (a const assertion in its `lib.rs`). A member
whose own build enables `wz-session-core feature "rx-lent-only"` is excluded by
the same per-member rule, and tested on its own lane (Layer C1pc).

The first cut read the whole workspace's inverted tree and took every member
under the no_std node. That answered 18 where the lanes need 4: a member that
merely DEPENDS on a no_std-forcing crate appears under the node in the unified
graph without forcing anything in its own build (`wz`, `wz-ap-demo`,
`wz-integration-tests` build in C1 today). The predicate is per member.

Usage:
    nostd_workspace_members.py            print the members, one per line
    nostd_workspace_members.py --selftest check the parser on fixed trees

Exit 0 with the set printed (it may be empty), 2 when cargo cannot answer.
The count goes to stderr, so a lane shows what it excluded.
"""

import concurrent.futures
import json
import os
import re
import subprocess
import sys
from pathlib import Path

# The workspace, named by its manifest: cargo reads the graph from it, and a reader of what this
# program reads (`lane_digest.program_digest`) sees that manifest and not every file below it.
# Cargo runs in the manifest's directory, where it finds the workspace's cargo configuration.
MANIFEST = Path(__file__).resolve().parents[2] / "crates/Cargo.toml"
TARGET = "sce-rust-runtime"
FEATURE_NODE = f'{TARGET} feature "no_std"'
# The second exclusive feature: the cooperative C library's lent-only receive, which the tokio
# engine's runtime refuses to share a graph with.
LENT_TARGET = "wz-session-core"
LENT_NODE = f'{LENT_TARGET} feature "rx-lent-only"'
# Each (package the tree is inverted at, the feature node that excludes a member).
EXCLUSIVE = ((TARGET, FEATURE_NODE), (LENT_TARGET, LENT_NODE))
# `cargo tree --prefix depth`: the depth, then the node text.
LINE = re.compile(r"^(\d+)(.*)$")


def enables_node(tree: str, node: str) -> bool:
    """Whether one member's inverted tree has the feature node `node`."""
    for raw in tree.splitlines():
        m = LINE.match(raw)
        if m and m.group(2).strip() == node:
            return True
    return False


def asked(member: str, target: str, reach: dict) -> bool:
    """Whether `member`'s tree of `target` can hold anything: a target outside a member's closure
    (`reach`, `closures`) has an empty tree, which no run is needed to say."""
    return member not in reach or target in reach[member]


def found_members(members: list, tree, reach: dict | None = None) -> list:
    """The members whose own build switches on a feature the workspace graph cannot hold, each
    member's tree of a target read with `tree(member, target)`. The trees are read in the order a
    run after another reads them, a target's tree only when the one before it found nothing, so
    the answer, and the failure that stops it, are that order's."""
    reach = reach or {}
    return [m for m in members
            if any(enables_node(tree(m, target), node)
                   for target, node in EXCLUSIVE if asked(m, target, reach))]


def found_side_by_side(members: list, reach: dict, jobs: int = 0) -> list:
    """`found_members` of cargo's trees, started side by side. Each member's tree of each target is
    one cargo run of about a third of a second, and the workspace asks for two hundred and more,
    so every tree a run in order could read is started at once (`jobs` at a time, at most 16:
    cargo serializes much of each run, and more gained under a tenth) and read in that order."""
    pool = concurrent.futures.ThreadPoolExecutor(max_workers=jobs or min(16, os.cpu_count() or 1))
    try:
        trees = {(m, target): pool.submit(member_tree, m, target)
                 for m in members for target, _ in EXCLUSIVE if asked(m, target, reach)}
        return found_members(members, lambda m, target: trees[(m, target)].result(), reach)
    finally:
        pool.shutdown(wait=True, cancel_futures=True)


def workspace_graph() -> dict:
    """The workspace's resolved graph, every member, feature and platform at once."""
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1"],
        cwd=MANIFEST.parent,
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(out)


def workspace_members(meta: dict) -> list:
    ids = set(meta["workspace_members"])
    return sorted(pkg["name"] for pkg in meta["packages"] if pkg["id"] in ids)


def closures(meta: dict) -> dict:
    """Each workspace member's closure, by package name, in the resolved graph (`workspace_graph`):
    it holds each member's own graph, so a target outside a member's closure is in no tree of
    that member."""
    names = {p["id"]: p["name"] for p in meta["packages"]}
    deps = {n["id"]: [d["pkg"] for d in n["deps"]] for n in meta["resolve"]["nodes"]}
    out = {}
    for member in meta["workspace_members"]:
        seen = {member}
        stack = [member]
        while stack:
            for dep in deps.get(stack.pop(), ()):
                if dep not in seen:
                    seen.add(dep)
                    stack.append(dep)
        out[names[member]] = {names[i] for i in seen}
    return out


def member_tree(member: str, target: str = TARGET) -> str:
    """`member`'s own build, inverted at `target`; empty when it does not
    depend on it at all (cargo then prints a warning and nothing)."""
    done = subprocess.run(
        [
            "cargo", "tree", "-p", member, "-e", "features", "-i", target,
            "--prefix", "depth",
        ],
        cwd=MANIFEST.parent,
        capture_output=True,
        text=True,
    )
    if done.returncode != 0:
        # `-i` names a package this member's graph does not contain.
        if "did not match any packages" in done.stderr:
            return ""
        raise subprocess.CalledProcessError(done.returncode, done.args, done.stdout, done.stderr)
    return done.stdout


def selftest() -> int:
    forcing = "\n".join([
        "0sce-rust-runtime v0.1.0 (/x/runtime)",
        '1sce-rust-runtime feature "default"',
        "2wz-session-core v0.1.0 (/x/wz-session-core)",
        '1sce-rust-runtime feature "no_std"',
        '2wz-session-core feature "no_std"',
        "3wz-runtime-zephyr v0.1.0 (/x/wz-runtime-zephyr)",
    ])
    std_only = "\n".join([
        "0sce-rust-runtime v0.1.0 (/x/runtime)",
        '1sce-rust-runtime feature "http-send"',
        "2wz-runtime-tokio v0.1.0 (/x/wz-runtime-tokio)",
    ])
    # A feature merely NAMED in a line (a dependent's "no_std" of another
    # crate) is not the runtime's own no_std node.
    other_no_std = "\n".join([
        "0sce-rust-runtime v0.1.0 (/x/runtime)",
        '1wz-session-core feature "no_std"',
    ])
    lent = "\n".join([
        "0wz-session-core v0.1.0 (/x/wz-session-core)",
        '1wz-session-core feature "rx-lent-only"',
        '2wz-capi-pico feature "os-host"',
        '3wz-capi-pico feature "default"',
        "4wz-capi-pico v0.1.0 (/x/wz-capi-pico)",
    ])
    owned = "\n".join([
        "0wz-session-core v0.1.0 (/x/wz-session-core)",
        '1wz-session-core feature "default"',
        "2wz-runtime-tokio v0.1.0 (/x/wz-runtime-tokio)",
    ])
    # The lent-only feature of another crate (`wz-capi-coop`'s `tx-lend-only` style) is not the
    # session core's receive selector.
    other_lent = "\n".join([
        "0wz-session-core v0.1.0 (/x/wz-session-core)",
        '1wz-capi-coop feature "rx-lent-only"',
    ])
    cases = [
        (forcing, FEATURE_NODE, True, "a member whose build switches the runtime's no_std on"),
        (std_only, FEATURE_NODE, False, "a member whose build is std"),
        (other_no_std, FEATURE_NODE, False, "another crate's no_std feature"),
        ("", FEATURE_NODE, False, "a member that does not depend on the runtime"),
        (lent, LENT_NODE, True, "a member whose default build names the cooperative engine"),
        (owned, LENT_NODE, False, "a member whose session core keeps the owned receive"),
        (other_lent, LENT_NODE, False, "another crate's feature of the same name"),
        ("", LENT_NODE, False, "a member that does not depend on the session core"),
        (lent, FEATURE_NODE, False, "the lent-only receive is not the runtime's no_std"),
    ]
    for tree, node, want, what in cases:
        if enables_node(tree, node) != want:
            print(f"selftest FAIL: {what}: answered {not want}", file=sys.stderr)
            return 1
    if [target for target, _ in EXCLUSIVE] != [TARGET, LENT_TARGET]:
        print("selftest FAIL: the excluded features are the runtime's no_std and the session "
              "core's lent-only receive", file=sys.stderr)
        return 1
    # Red if the members named are not those a run one after another names, or a tree that run
    # never reads (the second target of a member the first already excludes) is read, so that its
    # failure stops the answer.
    trees = {("a", TARGET): forcing, ("b", TARGET): std_only, ("b", LENT_TARGET): lent,
             ("c", TARGET): "", ("c", LENT_TARGET): owned}

    def tree(member: str, target: str) -> str:
        if (member, target) not in trees:
            raise subprocess.CalledProcessError(101, ["cargo", "tree", "-p", member])
        return trees[(member, target)]

    if found_members(["a", "b", "c"], tree) != ["a", "b"]:
        print("selftest FAIL: the members named are not a serial run's", file=sys.stderr)
        return 1
    try:
        found_members(["a", "b", "c", "d"], tree)
    except subprocess.CalledProcessError:
        pass
    else:
        print("selftest FAIL: a member's tree that fails is not a failure", file=sys.stderr)
        return 1
    # Red if the members are not the workspace's alone, a member's closure is not read off the
    # resolved graph (a dependency of a dependency is in it, a package nothing reaches is not), or
    # a tree outside it is asked for.
    meta = {"packages": [{"id": i, "name": i} for i in ("b", "a", "x", "y", TARGET)],
            "workspace_members": ["a", "b"],
            "resolve": {"nodes": [{"id": "a", "deps": [{"pkg": "x"}]}, {"id": "x", "deps": [{"pkg": TARGET}]},
                                  {"id": "b", "deps": [{"pkg": "y"}]}, {"id": "y", "deps": []},
                                  {"id": TARGET, "deps": []}]}}
    reach = closures(meta)
    if workspace_members(meta) != ["a", "b"] or reach != {"a": {"a", "x", TARGET}, "b": {"b", "y"}}:
        print(f"selftest FAIL: the closures read {reach}", file=sys.stderr)
        return 1
    # "d" reaches neither target, and its trees fail when asked for.
    try:
        inside = found_members(["a", "b", "c", "d"], tree,
                               {"b": {"b", LENT_TARGET}, "a": {TARGET}, "d": {"d"}})
    except subprocess.CalledProcessError:
        inside = None
    if inside != ["a", "b"]:
        print("selftest FAIL: a tree outside a member's closure was asked for", file=sys.stderr)
        return 1
    print(f"nostd-workspace-members: selftest OK ({len(cases)} cases)")
    return 0


def main() -> int:
    if sys.argv[1:] == ["--selftest"]:
        return selftest()
    if sys.argv[1:]:
        print(f"unknown argument {sys.argv[1]!r}; expected none or --selftest", file=sys.stderr)
        return 2
    try:
        meta = workspace_graph()
        found = found_side_by_side(workspace_members(meta), closures(meta))
    except (subprocess.CalledProcessError, FileNotFoundError, KeyError, ValueError) as e:
        print(f"nostd-workspace-members: cargo could not answer: {e}", file=sys.stderr)
        return 2
    for name in found:
        print(name)
    print(
        f"nostd-workspace-members: {len(found)} member(s) force {TARGET}/no_std or "
        f"{LENT_TARGET}/rx-lent-only: "
        + (" ".join(found) or "none"),
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
