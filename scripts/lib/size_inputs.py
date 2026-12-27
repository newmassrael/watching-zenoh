#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a commit as the images of the size verdict read it.

## The defect

An image is a bx product (scripts/lib/size_image.py), keyed by what the paths of the measured tree
that bx.toml names hold: whole directories, `crates`, `deploy` and `scripts` among them. So a commit
that moved a test, a crate no image links or a row of the size register was a product of its own, and
the fleet built an image whose bytes it held already.

## What is given in the commit's place

`scripts/size-verdict.sh` names to bx the commit this prints and not the one it measures: a
projection (`derive_inputs.Projection`), whose tree holds

- of the packages, what a build of those `BUILT` with any of their features compiles, by the package graph
  of the commit (`lane_graph.inputs`, `lane_graph.test_free`), so a base with other crates is
  projected on its own;
- of every other Rust source below `crates`, one that does not compile, `UNREAD`: cargo looks every
  member's targets up by their presence, and a build that reaches one that was left out fails there
  by name and gives no image;
- every manifest, lock and cargo configuration, and every other file below `crates`: what resolves an
  image's configuration reads some of them, and few landings move one;
- of the modules of scripts/lib, those `PROGRAMS` import;
- of the rest, all but `LEFT_OUT` and what is below `LEFT_OUT_DIRS`, whose files are not there: a program that
  reads one fails. Of the documents the ABI registers stay (`KEPT_DIRS`), which the packager of the shipped image
  reads: bx.toml's actions lay no other in the tree an image is built in, so a build that read one would have had
  none before.

Two commits that differ in nothing an image is built from hold one content at the paths bx.toml names, and
so one product. The objects are written in the clone, where bx reads the source from, and no ref names
them: `git gc` lets go of a projection, and one that is asked again is written again.

    python3 scripts/lib/size_inputs.py --commit <rev>     print the projection's commit
    python3 scripts/lib/size_inputs.py --selftest
"""

from __future__ import annotations

import posixpath
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import derive_inputs  # noqa: E402
import decl_toml  # noqa: E402
import derived_merge  # noqa: E402
import git_tree  # noqa: E402
import lane_graph  # noqa: E402

#: The package whose features every image names.
PACKAGE = "wz-capi-pico"
#: The packages whose artifacts a build of an image asks cargo for, those that the commit has: the library the
#: package is linked as, the library beside it in the split form, and the program that lays a library's code out.
BUILT = (PACKAGE, "wz-capi-pico-lib", "wz-capi-pico-ext", "wz-cdylib-build")
#: What a Rust source no image compiles holds in a projection.
UNREAD = b'compile_error!("no image of the size verdict was thought to compile this file (scripts/lib/size_inputs.py)");\n'
#: The modules of scripts/lib an image's build starts from: size_image.py's programs, the generator the
#: kconfig profiles are resolved by, and what a script of the build runs.
PROGRAMS = ("capability_cost_gate", "pico_windows_package", "capi_library_build", "artifact_root", "wz_config")
LIB = "scripts/lib/"
#: The files beside the packages and the modules that a landing moves often and no build reads: the size
#: register and its steps, the records of tests and of main's runs, the tables of other gates, the
#: scripts of the CI and of the landing, the budgets no tool is held to in a build, and the C11 lane.
LEFT_OUT = (
    "deploy/size_register.toml", "deploy/fact_owners.json", "deploy/ssot_census.toml", "deploy/gate-landings.toml",
    "deploy/neutral-basis-owed.toml", "deploy/stack_call_contracts.json",
    "scripts/run-ci.sh", "scripts/land.sh", "scripts/postsubmit.sh", "scripts/verify.sh", "scripts/wz-verify.sh",
    "scripts/file-round.sh", "scripts/size-verdict.sh", "scripts/lib/tool_budgets.toml",
    "scripts/c11-lane.sh",
)
#: And the directories of such files, each with its last slash, the documents among them. A path is compared with
#: these and none of them is opened, which a reader of this module can see (lane_digest.py): who runs it is not
#: keyed by them.
LEFT_OUT_DIRS = ("deploy/size-steps/", "deploy/test-sets/", "deploy/hosted-read/", "deploy/capi-pico-differential/",
                 "deploy/c11/", "docs/")
#: What of those a build reads all the same: the numbers of the C ABIs, which the headers and the notes of the
#: shipped image state (`capi_headers.Numbers`; bx.toml's size-ship names the directory).
KEPT_DIRS = ("docs/abi/",)


def modules(tree: git_tree.GitTree, names: tuple[str, ...]) -> set[str]:
    """The paths of the modules of `tree`'s scripts/lib that `names` import, at any depth, they among them."""
    seen: set[str] = set()
    todo = list(names)
    while todo:
        path = f"{LIB}{todo.pop()}.py"
        if path not in seen and path in tree.entries:
            seen.add(path)
            todo += derived_merge._imported(tree.text(path) or "")
    return seen


def compiled(tree: git_tree.GitTree) -> set[str]:
    """The tracked files a build of the packages `BUILT` reads of those it compiles, whatever their features."""
    spaces = lane_graph.workspaces(tree)
    found = {root: keys for root, ws in spaces.items() if (keys := ws.find(PACKAGE)) and ws.packages[keys[0]].member}
    if len(found) != 1:
        raise ValueError(f"{PACKAGE} is a member of {len(found)} workspace(s) that read, not of one")
    root, = found
    keys = [key for name in BUILT for key in spaces[root].find(name) if spaces[root].packages[key].member]
    ask = {key: lane_graph.Ask(None, True, None, dev=False) for key in keys}
    paths, _links, _lock = lane_graph.inputs(tree, spaces[root], keys, ask)
    unread, _views = lane_graph.test_free(tree, {root: spaces[root]}, {root: set(keys)}, paths, {root: ask})
    return paths - unread


def project(tree: git_tree.GitTree) -> derive_inputs.Projection:
    """The projection of `tree`'s commit (module docstring), its tree id computed, nothing written."""
    builds, programs = compiled(tree), modules(tree, PROGRAMS)
    unread = git_tree.blob_id(UNREAD)
    entries: dict[str, git_tree.Entry] = {}
    for path, entry in tree.entries.items():
        if entry.mode in derive_inputs.KEPT_MODES or path in builds or lane_graph.graph_file(path):
            entries[path] = entry
        elif path.startswith("crates/"):
            entries[path] = git_tree.Entry(entry.mode, "blob", unread) if path.endswith(".rs") else entry
        elif path.startswith(LIB) and posixpath.dirname(path) + "/" == LIB and path.endswith(".py"):
            if path in programs:
                entries[path] = entry
        elif path.startswith(KEPT_DIRS) or (path not in LEFT_OUT and not path.startswith(LEFT_OUT_DIRS)):
            entries[path] = entry
    return derive_inputs.Projection(tree.commit, git_tree._tree_id(entries), entries)


# -- selftest ---------------------------------------------------------------------------------------


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"size_inputs selftest: {name} FAILED {detail}")
        cases += 1

    def package(name: str, deps: str = "") -> str:
        return f'[package]\nname = "{name}"\nversion = "0.1.0"\n{deps}'

    def locked(name: str, deps: str = "") -> str:
        return f'[[package]]\nname = "{name}"\nversion = "0.1.0"\n{deps}'

    base = {
        "Cargo.toml": '[workspace]\nmembers = ["crates/a", "crates/b", "crates/linked", "crates/pico"]\n',
        "Cargo.lock": "version = 4\n\n" + "\n".join((locked("a"), locked("b"), locked(PACKAGE, 'dependencies = [\n "a",\n]\n'),
                                                      locked("wz-capi-pico-lib", 'dependencies = [\n "wz-capi-pico",\n]\n'))),
        "crates/pico/Cargo.toml": package(PACKAGE, '[dependencies]\na = { path = "../a", optional = true }\n'),
        "crates/pico/src/lib.rs": "pub fn door() {}\n",
        "crates/pico/tests/doors.rs": "fn t() {}\n",
        "crates/linked/Cargo.toml": package("wz-capi-pico-lib", '[dependencies]\nabi = { package = "wz-capi-pico", path = "../pico" }\n'),
        "crates/linked/build.rs": "fn main() {}\n",
        "crates/linked/src/lib.rs": "pub fn linked() {}\n",
        "crates/a/Cargo.toml": package("a"),
        "crates/a/src/lib.rs": "#[cfg(test)]\nmod proof;\nmod kept;\n",
        "crates/a/src/kept.rs": "fn k() {}\n",
        "crates/a/src/proof.rs": "fn p() {}\n",
        "crates/b/Cargo.toml": package("b"),
        "crates/b/src/lib.rs": "fn b() {}\n",
        "crates/b/DEFAULT.json5": "{}\n",
        "scripts/lib/capability_cost_gate.py": "def late():\n    import reached\n",
        "scripts/lib/reached.py": "ONE = 1\n",
        "scripts/lib/other.py": "TWO = 2\n",
        "scripts/provision-kconfiglib.sh": "true\n",
        "deploy/wz-config.toml": "[base]\n",
        "deploy/size-steps/register/s.toml": 'title = "x"\n',
        "scripts/c11-lane.sh": "true\n",
        "deploy/c11/footprint.tsv": "a\t1\n",
        "docs/guide.md": "read by no build\n",
        "docs/abi/capi-pico/register.toml": "revision = 1\n",
    }
    unasked = {"scripts/lib/other.py", "deploy/size-steps/register/s.toml", "scripts/c11-lane.sh",
               "deploy/c11/footprint.tsv", "docs/guide.md"}

    def of(changed: dict[str, str | None]) -> derive_inputs.Projection:
        files = {path: text for path, text in {**base, **changed}.items() if text is not None}
        return project(git_tree.MemoryTree(files))

    whole = of({})
    held = {path: entry.oid for path, entry in whole.entries.items()}
    expect("a source no image compiles is there and does not compile",
           {p for p, oid in held.items() if oid == git_tree.blob_id(UNREAD)}
           == {"crates/pico/tests/doors.rs", "crates/a/src/proof.rs", "crates/b/src/lib.rs"}, held)
    # Red if a register the packager reads is left out with the other documents.
    expect("what no build reads is not there, so a program of the image that reads one fails",
           set(base) - set(held) == unasked, set(base) - set(held))
    # Red if a change of what no image is built from is a product of its own.
    for path in ("crates/pico/tests/doors.rs", "crates/a/src/proof.rs", "crates/b/src/lib.rs", *sorted(unasked)):
        expect(f"a change of {path} is no other product", of({path: base[path] + "\n"}).tree == whole.tree)
    # Red if an image is taken for another's: what it is built from moved.
    for path in ("Cargo.toml", "Cargo.lock", "crates/pico/src/lib.rs", "crates/linked/build.rs", "crates/linked/src/lib.rs",
                 "crates/a/src/lib.rs", "crates/a/src/kept.rs",
                 "crates/b/Cargo.toml", "crates/b/DEFAULT.json5", "scripts/lib/capability_cost_gate.py", "scripts/lib/reached.py",
                 "scripts/provision-kconfiglib.sh", "deploy/wz-config.toml",
                 "docs/abi/capi-pico/register.toml"):
        expect(f"a change of {path} is another product", of({path: base[path] + "\n"}).tree != whole.tree)
    expect("a target of a package no image links is another product: cargo looks for it",
           of({"crates/b/src/main.rs": "fn main() {}\n"}).tree != whole.tree)
    try:
        of({"crates/pico/Cargo.toml": None})
        expect("a tree without the package is refused", False)
    except ValueError as err:
        expect("a tree without the package is refused", PACKAGE in str(err), err)
    # Red if an action lays a document that is left out here: two images that differ in it would be one product.
    actions = decl_toml.read_decl_toml((Path(__file__).resolve().parents[2] / "bx.toml").read_text(encoding="utf-8"))["actions"]
    laid = {path for name, action in actions.items() if name.startswith("size-")
            for source in action.get("sources", ()) if source["name"] == "measured" for path in source["paths"]}
    expect("CONTROL: the images' actions name what they lay", {"crates", "scripts"} <= laid, laid)
    expect("each document an image's action lays is kept",
           {path for path in laid if path.partition("/")[0] == "docs"} == {path.rstrip("/") for path in KEPT_DIRS}, laid)
    print(f"size_inputs selftest: {cases} cases ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) == 2 and argv[0] == "--commit":
        root = git_tree.top_of(Path.cwd())
        try:
            print(derive_inputs.write(root, project(git_tree.GitTree(root, argv[1])), UNREAD))
        except (git_tree.GitError, ValueError) as err:
            print(f"size-inputs: {err}", file=sys.stderr)
            return 2
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
