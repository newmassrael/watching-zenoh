#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4654 (no register item) -- the cargo package graph of a tree, read from its manifests and lock
files, for the closure RFC 0001 keys a lane by.

RFC 0001 (`docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md`,
sections 4.3 and 5.3) puts into a lane's key the files of every package its cargo calls build:
the package, everything reachable from it by normal and build edges, and its own dev-dependencies
with their closure when the call compiles a target that links them (a test, example or bench, or a
test build), but not a dependency's dev-dependencies (cargo does not build those for a dependent). This module computes that set for a commit's tree without a checkout, a network or a
build.

## Why the lock file and not `cargo metadata`

A digest is asked of trees that are not checked out (a base, a speculative candidate), and
`cargo metadata` needs a checkout and, for a resolve, the registry sources. A `Cargo.lock` is
cargo's own resolve written down: it holds every package of the workspace and its dependencies,
resolved over every feature and every target, so it is a SUPERSET of what any one call builds.
Reading it over-approximates a lane's closure (a selection costs more, a pass is never reused for
a change it could not see) and never under-approximates it. Feature-set precision, what
`cargo tree -p <p> --features <f>` would add, is read from the manifests (`feature_closure`): the
features a build asks turn on the optional edges cargo would build and no other, read to stay
wider than cargo wherever a manifest or a feature is not one this reader follows.

The lock does not say an edge's kind. A local package's manifest does, and it is read
conservatively: an edge is dev-only only when the dependency is a key of a `dev-dependencies`
table and its name appears nowhere else in the manifest. A manifest shape this reader does not
follow therefore makes an edge normal (wider), never dev (narrower).

## Workspaces

Every tracked `Cargo.lock` beside a `Cargo.toml` is a workspace root: `crates/`, `xtask/`,
`oracles/`, each image under `deploy/`, ... A lock package without a `source` is local: its
directory is the tracked manifest of that name the workspace's members, its path dependencies or its
`[patch]` reach; one that lives in a submodule (`vendor/sce/...`) is that submodule's gitlink.
A pinning repository's workspace that this tree carries without its wz (`pinning_layout.py`) is
read as cargo reads it laid out: a path under its `wz/` is that path of this tree.

## Interface

    workspaces(tree) -> dict[str, Workspace]       keyed by root directory ("crates", ...)
    Workspace.packages {key: Package}, .members [key], .find(name) -> [key]
    closure(ws, keys) -> set[key]                  RFC 0001 4.3: normal and build transitive,
                                                   the roots' own dev edges one step
    reverse_closure(ws, keys) -> set[key]          RFC 0001 5.3: the packages a change reaches
    owners_in(spaces)(path) -> [(ws_root, key)]    the local packages a tracked path belongs to
    inputs(tree, ws, keys) -> (paths, gitlinks, lock_entries)
                                                   what the closure of `keys` reads: every tracked
                                                   file of its local packages, the submodule pins
                                                   of those in submodules, the lock entry of each
                                                   package, and the workspace's own files
                                                   (`workspace_files`); with each key's
                                                   features asked (`Ask`), of the closure
                                                   those features build (`feature_closure`)
    manifest_inputs(tree) -> (paths, gitlinks)     what a call that reads the graph and builds
                                                   nothing (`cargo metadata`) reads: every
                                                   manifest, lock, pin and cargo config, and the
                                                   paths that decide each package's targets
    loaded(tree, ws, built) -> Loaded(read, looked, listed, links)
                                                   what any cargo call of the workspace touches of
                                                   the packages it loads: the manifests it reads,
                                                   and the directories whose files decide their
                                                   targets, which it asks the status of alone; and
                                                   of each package it builds that has a build script
                                                   (`built`, its lock entries), the status of every
                                                   file, the names above it and `.gitmodules`
    lock_entry(package) -> str                     a package as a build's lock entries name it
    graph_file(path) -> bool                       whether cargo reads what that path holds when
                                                   it reads the graph, and not only that it is there
    resolve(spaces, spec) -> [(ws_root, key)]      a `lanes.toml` package spec or a cargo `-p`
    product_package(spaces, name) -> [(ws_root, key)]
                                                   the package of wz's own workspace by that name
    named_reach(tree, spaces, paths, views) -> (paths, gitlinks)
                                                   what a build's inputs name outside themselves:
                                                   the files below a place a source's string
                                                   literal or a manifest's string names (an
                                                   `include!` of generated code, a build script
                                                   elsewhere), followed until nothing new is
                                                   named; a package directory a manifest names is
                                                   an edge, not a read
    test_free(tree, spaces, builds, paths, asks) -> (left_out, {path: listed_as})
                                                   of a closure's inputs, what a package built
                                                   only as a dependency does not compile: its
                                                   tests, benches, examples and test-only modules
                                                   left out, its other sources listed without
                                                   their test-only items (`rust_scan`); and of a
                                                   package built itself, the tests, benches and
                                                   examples no build of it names (`untargeted`)
    gated_off(tree, files, features, named[, roots]) -> paths
                                                   of a package's sources, those a `cfg` of a
                                                   feature a build does not turn on keeps out of it;
                                                   with its targets' roots, those never opened
    target_roots(tree, directory) -> paths         the root of every target of a package
    rust_scan(text) -> RustScan                    a Rust source's test-only items, `mod`
                                                   declarations, their `cfg`s and string literals
    scan_of(tree, path) -> RustScan                `rust_scan` of a commit's blob, made once and
                                                   kept in the store
    scan_known(tree, path) -> bool                 whether `scan_of` would read it, not make it
    reads_alike(old, new, path, viewed) -> bool    whether `test_free` reads a source of two
                                                   trees alike
    know_scan(tree, path, scan)                    holds a scan another process made
    shape(tree) -> str                             a name for a commit's paths, which two commits
                                                   with the same paths share
    tree_dirs(tree) -> frozenset[str]              every directory of a commit's paths

  python3 scripts/lib/lane_graph.py --selftest
  python3 scripts/lib/lane_graph.py --check      the both-ways check on this tree (see `check`)
"""

from __future__ import annotations

import functools
import hashlib
import json
import posixpath
import re
import sys
import tempfile
from collections.abc import Callable, Iterable
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import plan_store  # noqa: E402
import git_tree  # noqa: E402
import pinning_layout  # noqa: E402
from git_tree import GitTree, MemoryTree, glob_regex  # noqa: E402


class GraphError(ValueError):
    """The tree's manifests and locks cannot be read as a package graph; the message says where."""


class Package(NamedTuple):
    key: str
    name: str
    version: str
    source: str
    checksum: str
    #: the tracked directories of a local package (more than one only when two manifests of the
    #: name are both reached; the union is kept rather than a guess)
    dirs: tuple[str, ...]
    #: the submodule gitlinks a local package in a submodule lives in
    gitlinks: tuple[str, ...]
    member: bool


class Workspace(NamedTuple):
    root: str
    packages: dict[str, Package]
    #: key -> keys of every lock dependency
    edges: dict[str, frozenset[str]]
    #: key -> keys of the edges that are dev-only (members only)
    dev_only: dict[str, frozenset[str]]
    members: tuple[str, ...]
    #: the manifests every cargo call of this workspace loads
    manifests: tuple[str, ...]

    def find(self, name: str) -> list[str]:
        return sorted(k for k, p in self.packages.items() if p.name == name)


# -- the lock file -------------------------------------------------------------------------------

_LOCK_FIELD = re.compile(r'^(name|version|source|checksum)\s*=\s*"([^"]*)"$')


def parse_lock(text: str, where: str) -> list[dict]:
    """The `[[package]]` tables of a Cargo.lock (versions 1 to 4) as dicts with `dependencies`."""
    out: list[dict] = []
    cur: dict | None = None
    in_deps = False
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if in_deps:
            if line == "]":
                in_deps = False
                continue
            m = re.fullmatch(r'"([^"]+)",?', line)
            if m is None:
                raise GraphError(f"{where}:{number}: not a dependency line: {line!r}")
            assert cur is not None
            cur["dependencies"].append(m.group(1))
            continue
        if not line or line.startswith("#"):
            continue
        if line == "[[package]]":
            cur = {"dependencies": []}
            out.append(cur)
            continue
        if line.startswith("["):
            cur = None
            continue
        if cur is None:
            continue
        if line == "dependencies = [":
            in_deps = True
            continue
        inline = re.fullmatch(r"dependencies\s*=\s*\[(.*)\]", line)
        if inline:
            cur["dependencies"].extend(re.findall(r'"([^"]+)"', inline.group(1)))
            continue
        m = _LOCK_FIELD.match(line)
        if m:
            cur[m.group(1)] = m.group(2)
    for p in out:
        if "name" not in p or "version" not in p:
            raise GraphError(f"{where}: a [[package]] without a name and a version: {p}")
    return out


def _key(p: dict) -> str:
    return f"{p['name']} {p['version']} {p.get('source', '')}".rstrip()


def _dep_target(dep: str, by_name: dict[str, list[dict]], where: str) -> dict:
    """The lock package a dependency string ("name", "name ver", "name ver (source)") names, read
    the way cargo decodes it (`resolver/encode.rs`, `lookup_id`): cargo writes the version only
    when the name has more than one, and the source only when the name and version have more
    than one, except that a path package never carries a source. So a string without a source
    names the one path (sourceless) package of its name and version, or else the only package."""
    m = re.fullmatch(r"(\S+)(?: (\S+))?(?: \((.+)\))?", dep)
    if m is None:
        raise GraphError(f"{where}: dependency {dep!r} is not `name [version [(source)]]`")
    name, version, source = m.groups()
    cands = by_name.get(name, [])
    if version is None:
        if len({p["version"] for p in cands}) != 1:
            raise GraphError(f"{where}: dependency {dep!r} names no single version of the lock")
    else:
        cands = [p for p in cands if p["version"] == version]
    if source is not None:
        cands = [p for p in cands if p.get("source", "") == source]
    elif len(cands) > 1:
        cands = [p for p in cands if not p.get("source")]
    if len(cands) != 1:
        raise GraphError(f"{where}: dependency {dep!r} names {len(cands)} package(s) of the lock")
    return cands[0]


# -- manifests -----------------------------------------------------------------------------------

_SECTION = re.compile(r"^\s*\[([^\[\]]+)\]\s*(?:#.*)?$")
_ARRAY_SECTION = re.compile(r"^\s*\[\[([^\[\]]+)\]\]\s*(?:#.*)?$")


def _sections(text: str) -> list[tuple[str, str]]:
    """(header, body) of every table of a manifest; the text before the first header is ("", ...)."""
    out: list[tuple[str, list[str]]] = [("", [])]
    for line in text.splitlines():
        array = _ARRAY_SECTION.match(line)
        m = _SECTION.match(line)
        if array:
            # `[[bin]]`, `[[test]]`: a table of its own, never a dependency table.
            out.append((f"[{array.group(1).strip()}]", []))
        elif m:
            out.append((m.group(1).strip(), []))
        else:
            out[-1][1].append(line)
    return [(h, "\n".join(b)) for h, b in out]


def package_name(text: str) -> str | None:
    """The `name` of a manifest's `[package]` table, or None for a virtual manifest."""
    for header, body in _sections(text):
        if header == "package":
            m = re.search(r'(?m)^\s*name\s*=\s*"([^"]+)"', body)
            return m.group(1) if m else None
    return None


def _dep_kind(header: str) -> tuple[str, str | None] | None:
    """("normal" | "dev" | "build", key-or-None) for a dependency table header, else None.
    `[dependencies.foo]` names its one key; `[target.'cfg(x)'.dev-dependencies]` is dev."""
    m = re.fullmatch(r"(?:target\.(?:'[^']*'|\"[^\"]*\"|[^.]+)\.)?(dependencies|dev-dependencies|build-dependencies)(?:\.([A-Za-z0-9_-]+))?", header)
    if m is None:
        return None
    kind = {"dependencies": "normal", "dev-dependencies": "dev", "build-dependencies": "build"}[m.group(1)]
    return kind, m.group(2)


def _token(name: str) -> re.Pattern[str]:
    return re.compile(rf"(?<![A-Za-z0-9_-]){re.escape(name)}(?![A-Za-z0-9_-])")


def dev_only_names(text: str) -> set[str]:
    """The dependency names of a manifest that are dev-only, read conservatively (see the module
    docstring): a key of a dev table, whose name and whose `package = ...` name appear in no
    other table of the manifest."""
    dev: dict[str, str] = {}
    other_text: list[str] = []
    for header, body in _sections(text):
        kind = _dep_kind(header)
        if kind is None or kind[0] != "dev":
            other_text.append(header + "\n" + body)
            continue
        if kind[1] is not None:
            m = re.search(r'(?m)^\s*package\s*=\s*"([^"]+)"', body)
            dev[kind[1]] = m.group(1) if m else kind[1]
            continue
        for line in body.splitlines():
            m = re.match(r'^\s*([A-Za-z0-9_-]+)(?:\.workspace)?\s*=', line)
            if m is None:
                continue
            renamed = re.search(r'\bpackage\s*=\s*"([^"]+)"', line)
            dev[m.group(1)] = renamed.group(1) if renamed else m.group(1)
    rest = "\n".join(other_text)
    return {real for key, real in dev.items() if not _token(key).search(rest) and not _token(real).search(rest)}


def _path_refs(text: str, manifest_dir: str) -> set[str]:
    out: set[str] = set()
    for rel in re.findall(r'\bpath\s*=\s*"([^"]+)"', text):
        out.add(posixpath.normpath(posixpath.join(manifest_dir, rel)) if manifest_dir else posixpath.normpath(rel))
    return out


def _wz_laid_out(root: str, manifests: dict[str, str], gitlinks: dict[str, str]) -> str | None:
    """Where the workspace at `root` holds wz when this tree carries it without one
    (`pinning_layout.needs_layout`): cargo reads it only laid out, with this tree at that
    directory. None for every other workspace. Whether the tree holds a wz there is read from its
    manifests and gitlinks alone, the inputs a reading of the graph is keyed by (`_read_graph`)."""
    if pinning_layout.EXCLUDES_WZ.search(manifests[root]) is None:
        return None
    wz = posixpath.join(root, pinning_layout.WZ) if root else pinning_layout.WZ
    if any(_under(d, wz) for d in manifests) or any(_under(g, wz) for g in gitlinks):
        return None
    return wz


def _laid_out(ref: str, wz: str | None) -> str:
    """`ref`, a path a manifest names, as the tree path cargo reads when wz lies at `wz`."""
    if wz is None or not _under(ref, wz):
        return ref
    return ref[len(wz) + 1:] if ref != wz else ""


def _excluded(text: str, root: str) -> set[str]:
    """The directories `[workspace] exclude` names, from the tree's root. cargo makes no package
    under one a member, whether a member's path dependency reaches it or not."""
    for header, body in _sections(text):
        if header != "workspace":
            continue
        m = re.search(r"(?ms)^\s*exclude\s*=\s*\[(.*?)\]", body)
        if m is None:
            return set()
        names: list[str] = []
        for line in m.group(1).splitlines():
            names.extend(re.findall(r'"([^"]+)"', line.split("#", 1)[0]))
        return {posixpath.normpath(posixpath.join(root, name)) if root else posixpath.normpath(name)
                for name in names}
    return set()


def _members(text: str, root: str, manifest_dirs: set[str]) -> set[str]:
    """The member directories `[workspace] members` names (globs resolved against the manifests)."""
    for header, body in _sections(text):
        if header != "workspace":
            continue
        m = re.search(r"(?ms)^\s*members\s*=\s*\[(.*?)\]", body)
        if m is None:
            return set()
        names: list[str] = []
        for line in m.group(1).splitlines():
            line = line.split("#", 1)[0]
            names.extend(re.findall(r'"([^"]+)"', line))
        out: set[str] = set()
        for name in names:
            rx = glob_regex(posixpath.normpath(posixpath.join(root, name)) if root else name)
            out.update(d for d in manifest_dirs if rx.fullmatch(d))
        return out
    return set()


# -- the workspaces of a tree --------------------------------------------------------------------

_SPACES: dict[str, tuple[dict[str, Workspace], dict[str, str]]] = {}
#: The same readings by what they read (`_read`).
_SPACES_BY_CONTENT: dict[tuple, tuple[dict[str, Workspace], dict[str, str]]] = {}


def _dir_of(path: str) -> str:
    return posixpath.dirname(path)


def _under(path: str, directory: str) -> bool:
    return directory == "" or path == directory or path.startswith(directory + "/")


def workspaces(tree) -> dict[str, Workspace]:
    """Every workspace of `tree` (a GitTree or a WorkTree) that reads as a graph. One that does
    not is left out and named by `broken(tree)`: a lane that builds in it then resolves no
    package and is opaque (always selected), which is the safe reading; `check` fails on it."""
    return _read(tree)[0]


def broken(tree) -> dict[str, str]:
    """{workspace root: why its manifests and lock do not read as a graph}."""
    return _read(tree)[1]


#: What a reading of the workspaces asks of a tree's paths: its manifests, locks and gitlinks.
_GRAPH_TABLE = ("match", r"(?:.*/)?Cargo\.(?:toml|lock)")


def _read(tree) -> tuple[dict[str, Workspace], dict[str, str]]:
    git_tree.probe(_GRAPH_TABLE, git_tree.LINKS)
    with git_tree.unrecorded():
        return _read_graph(tree)


def _read_graph(tree) -> tuple[dict[str, Workspace], dict[str, str]]:
    cache_key = getattr(tree, "commit", None)
    if cache_key is not None and cache_key in _SPACES:
        return _SPACES[cache_key]
    # What the graph reads of a tree: its manifests and locks, and its gitlinks (`_workspace` asks
    # the paths only which locks there are). Two commits that agree on those (a base and a change
    # to sources) share one reading, here and in the store.
    content = None
    if cache_key is not None:
        content = (tuple(sorted((p, e.oid) for p, e in tree.entries.items()
                                if posixpath.basename(p) in ("Cargo.toml", "Cargo.lock"))),
                   tuple(sorted(tree.gitlinks().items())))
        if content not in _SPACES_BY_CONTENT:
            stored = _stored_spaces(content)
            if stored is not None:
                _SPACES_BY_CONTENT[content] = stored
        if content in _SPACES_BY_CONTENT:
            _SPACES[cache_key] = _SPACES_BY_CONTENT[content]
            return _SPACES[cache_key]
    manifests = {_dir_of(p): tree.text(p) or "" for p in tree.entries if posixpath.basename(p) == "Cargo.toml"}
    names = {d: package_name(t) for d, t in manifests.items()}
    gitlinks = tree.gitlinks()
    roots = sorted(_dir_of(p) for p in tree.entries
                   if posixpath.basename(p) == "Cargo.lock" and _dir_of(p) in manifests)
    out: dict[str, Workspace] = {}
    bad: dict[str, str] = {}
    for root in roots:
        try:
            out[root] = _workspace(tree, root, manifests, names, gitlinks)
        except GraphError as err:
            bad[root] = str(err)
    if cache_key is not None:
        _SPACES[cache_key] = _SPACES_BY_CONTENT[content] = (out, bad)
        _store_spaces(content, out, bad)
    return out, bad


#: Where readings of the graph are kept between runs, one file per what they read (`_read`), in
#: the clone's plan store (`plan_store.py`); None keeps them in this process only. The reader's
#: code is the key's other half (`_scanner_version`).
SPACES_STORE: Path | None = plan_store.store("lane-digest/spaces")


def _spaces_file(content: tuple) -> Path | None:
    if SPACES_STORE is None:
        return None
    name = hashlib.sha256(json.dumps(content).encode("utf-8", "surrogateescape")).hexdigest()
    return SPACES_STORE / _scanner_version() / f"{name}.json"


def _stored_spaces(content: tuple) -> tuple[dict[str, Workspace], dict[str, str]] | None:
    path = _spaces_file(content)
    if path is None:
        return None
    try:
        doc = json.loads(plan_store.read_text(path))
        spaces = {
            root: Workspace(w["root"],
                            {k: Package(p[0], p[1], p[2], p[3], p[4], tuple(p[5]), tuple(p[6]), p[7])
                             for k, p in w["packages"].items()},
                            {k: frozenset(v) for k, v in w["edges"].items()},
                            {k: frozenset(v) for k, v in w["dev_only"].items()},
                            tuple(w["members"]), tuple(w["manifests"]))
            for root, w in doc["spaces"].items()}
        return spaces, dict(doc["broken"])
    except (OSError, ValueError, KeyError, TypeError, IndexError):
        return None


def _store_spaces(content: tuple, spaces: dict[str, Workspace], broken: dict[str, str]) -> None:
    path = _spaces_file(content)
    if path is None:
        return
    doc = {"spaces": {root: {"root": w.root, "packages": {k: list(p) for k, p in w.packages.items()},
                             "edges": {k: sorted(v) for k, v in w.edges.items()},
                             "dev_only": {k: sorted(v) for k, v in w.dev_only.items()},
                             "members": list(w.members), "manifests": list(w.manifests)}
                      for root, w in spaces.items()},
           "broken": broken}
    try:
        plan_store.write_text(path, json.dumps(doc))
    except OSError:
        # The store saves work; a run that cannot write it reads the graph itself next time.
        pass


def _workspace(tree, root: str, manifests: dict[str, str], names: dict[str, str | None],
               gitlinks: dict[str, str]) -> Workspace:
    lock_path = f"{root}/Cargo.lock" if root else "Cargo.lock"
    lock = parse_lock(tree.text(lock_path) or "", lock_path)
    # Other workspace roots below this one are not part of it.
    nested = [d for d in manifests if d != root and _under(d, root)
              and (f"{d}/Cargo.lock" in tree.entries)]
    excluded = _excluded(manifests[root], root)

    def inside(d: str) -> bool:
        return (_under(d, root) and not any(_under(d, n) for n in nested)
                and not any(_under(d, x) for x in excluded))

    wz = _wz_laid_out(root, manifests, gitlinks)
    member_dirs = _members(manifests[root], root, set(manifests)) | ({root} if names.get(root) else set())
    reached: set[str] = set(member_dirs)
    frontier = [d for d in manifests if inside(d)]
    seen: set[str] = set()
    while frontier:
        d = frontier.pop()
        if d in seen:
            continue
        seen.add(d)
        for ref in _path_refs(manifests.get(d, ""), d):
            ref = _laid_out(ref, wz)
            reached.add(ref)
            if ref in manifests:
                frontier.append(ref)
    reached |= {d for d in manifests if inside(d)}
    submodules = sorted({g for g in gitlinks for ref in reached if _under(ref, g)})

    by_name: dict[str, list[dict]] = {}
    for p in lock:
        by_name.setdefault(p["name"], []).append(p)
    packages: dict[str, Package] = {}
    for p in lock:
        key = _key(p)
        if p.get("source"):
            packages[key] = Package(key, p["name"], p["version"], p["source"], p.get("checksum", ""), (), (), False)
            continue
        dirs = tuple(sorted(d for d in reached if names.get(d) == p["name"]))
        if dirs:
            member = any(inside(d) for d in dirs)
            packages[key] = Package(key, p["name"], p["version"], "", "", dirs, (), member)
        elif submodules:
            packages[key] = Package(key, p["name"], p["version"], "", "", (), tuple(submodules), False)
        else:
            raise GraphError(f"{lock_path}: local package {p['name']} has no manifest the workspace reaches")
    edges: dict[str, frozenset[str]] = {}
    dev_only: dict[str, frozenset[str]] = {}
    for p in lock:
        key = _key(p)
        targets = [_dep_target(d, by_name, f"{lock_path}: {p['name']}") for d in p["dependencies"]]
        edges[key] = frozenset(_key(t) for t in targets)
        pkg = packages[key]
        if pkg.member:
            dev_names = dev_only_names(manifests[pkg.dirs[0]])
            dev_only[key] = frozenset(_key(t) for t in targets if t["name"] in dev_names)
        else:
            dev_only[key] = frozenset()
    members = tuple(sorted(k for k, p in packages.items() if p.member))
    loaded = sorted({f"{d}/Cargo.toml" if d else "Cargo.toml" for k in members for d in packages[k].dirs}
                    | {f"{root}/Cargo.toml" if root else "Cargo.toml"})
    return Workspace(root, packages, edges, dev_only, members, tuple(loaded))


def closure(ws: Workspace, keys) -> set[str]:
    """RFC 0001 4.3: the roots, everything reachable by normal and build edges, and the roots' own
    dev-only edges one step (each with its own normal closure); a reached package's dev-only edges
    are not followed."""
    out: set[str] = set()
    stack: list[str] = []
    for k in keys:
        out.add(k)
        stack.extend(ws.edges[k])
    while stack:
        k = stack.pop()
        if k in out:
            continue
        out.add(k)
        stack.extend(ws.edges[k] - ws.dev_only[k])
    return out


def reverse_closure(ws: Workspace, keys) -> set[str]:
    """RFC 0001 5.3: the packages whose closure holds one of `keys`: normal and build dependents
    transitively, a dev dependent one step (its tests, not its dependents)."""
    normal_rev: dict[str, set[str]] = {}
    dev_rev: dict[str, set[str]] = {}
    for src, dsts in ws.edges.items():
        for dst in dsts:
            (dev_rev if dst in ws.dev_only[src] else normal_rev).setdefault(dst, set()).add(src)
    out: set[str] = set(keys)
    stack = list(keys)
    while stack:
        k = stack.pop()
        for dependent in normal_rev.get(k, ()):
            if dependent not in out:
                out.add(dependent)
                stack.append(dependent)
    for k in list(out):
        out.update(dev_rev.get(k, ()))
    return out


# -- features: what of the closure a build with its features compiles ---------------------------------
#
# The lock is resolved over every feature, so an optional dependency is an edge of the lock whether
# a build turns it on or not. A cargo call that names its features (or none, which is the default
# set) builds only the optional dependencies those features reach, as cargo's feature resolution
# does: each package's `[features]` read from its manifest, a dependency's own `features` and
# `default-features`, an optional dependency's implicit feature, `dep:x`, `x/f` and `x?/f`, and
# the features of one package unified over every way the build reaches it. It is read to stay
# wider than cargo, never narrower: features unify across the whole build (cargo's resolver 2
# keeps build and dev dependencies apart), every target's dependencies count, a manifest this
# reader cannot read, a feature it does not find, a lock edge no dependency of the manifest names
# and a package that is not a local one with a manifest are built with every feature and every
# edge, and the result is held inside `closure`.


class TomlError(ValueError):
    """A manifest shape the reader below does not read; the package is then built with everything."""


_TOML_BARE = re.compile(r"[A-Za-z0-9_-]+")
_TOML_ATOM = re.compile(r"[A-Za-z0-9_.:+-]+")
_TOML_ESC = {"b": "\b", "t": "\t", "n": "\n", "f": "\f", "r": "\r", '"': '"', "\\": "\\"}


def read_toml(text: str) -> dict:
    """A cargo manifest as nested dicts, lists and scalars (numbers, dates and the like as their
    text). It reads the TOML a manifest is written in: `[table]` and `[[array]]` headers, dotted
    and quoted keys, basic, literal and multi-line strings, arrays over lines with comments and a
    trailing comma, inline tables and booleans. Anything else raises `TomlError`."""
    root: dict = {}
    cur = root
    #: the tables a `[header]` opened, by identity: a second header of one is no TOML
    opened: set[int] = set()
    i, n = 0, len(text)

    def fail(what: str):
        raise TomlError(f"line {text.count(chr(10), 0, i) + 1}: {what}")

    def skip(newlines: bool) -> None:
        nonlocal i
        while i < n:
            c = text[i]
            if c in " \t\r" or (newlines and c == "\n"):
                i += 1
            elif c == "#":
                while i < n and text[i] != "\n":
                    i += 1
            else:
                break

    def string() -> str:
        nonlocal i
        if text.startswith('"""', i) or text.startswith("'''", i):
            quote = text[i:i + 3]
            i += 3
            if text.startswith("\r\n", i):
                i += 2
            elif text.startswith("\n", i):
                i += 1
            end = text.find(quote, i)
            if end < 0:
                fail("an unclosed multi-line string")
            while text.startswith(quote[0], end + 3):
                end += 1
            body = text[i:end]
            i = end + 3
            if quote == "'''":
                return body
            if "\\" in body:
                fail("an escape in a multi-line string")
            return body
        quote = text[i]
        i += 1
        out: list[str] = []
        while True:
            if i >= n or text[i] == "\n":
                fail("an unclosed string")
            c = text[i]
            if c == quote:
                i += 1
                return "".join(out)
            if c == "\\" and quote == '"':
                e = text[i + 1:i + 2]
                if e not in _TOML_ESC:
                    fail("an escape this reader does not read")
                out.append(_TOML_ESC[e])
                i += 2
                continue
            out.append(c)
            i += 1

    def key() -> list[str]:
        nonlocal i
        parts: list[str] = []
        while True:
            skip(False)
            if i < n and text[i] in "\"'":
                parts.append(string())
            else:
                m = _TOML_BARE.match(text, i)
                if m is None:
                    fail("no key")
                parts.append(m.group(0))
                i = m.end()
            skip(False)
            if i < n and text[i] == ".":
                i += 1
                continue
            return parts

    def put(table: dict, parts: list[str], value) -> None:
        for p in parts[:-1]:
            nxt = table.setdefault(p, {})
            if not isinstance(nxt, dict):
                fail(f"key {p!r} is not a table")
            table = nxt
        if parts[-1] in table:
            fail(f"key {parts[-1]!r} given twice")
        table[parts[-1]] = value

    def value():
        nonlocal i
        skip(False)
        if i >= n:
            fail("no value")
        c = text[i]
        if c in "\"'":
            return string()
        if c == "[":
            i += 1
            items = []
            while True:
                skip(True)
                if i < n and text[i] == "]":
                    i += 1
                    return items
                items.append(value())
                skip(True)
                if i < n and text[i] == ",":
                    i += 1
                elif i < n and text[i] == "]":
                    i += 1
                    return items
                else:
                    fail("an array item not followed by , or ]")
        if c == "{":
            i += 1
            table: dict = {}
            skip(False)
            if i < n and text[i] == "}":
                i += 1
                return table
            while True:
                parts = key()
                if i >= n or text[i] != "=":
                    fail("an inline key without =")
                i += 1
                put(table, parts, value())
                skip(False)
                if i < n and text[i] == ",":
                    i += 1
                elif i < n and text[i] == "}":
                    i += 1
                    return table
                else:
                    fail("an inline item not followed by , or }")
        m = _TOML_ATOM.match(text, i)
        if m is None:
            fail("a value this reader does not read")
        i = m.end()
        word = m.group(0)
        return {"true": True, "false": False}.get(word, word)

    while True:
        skip(True)
        if i >= n:
            return root
        if text[i] == "[":
            array = text.startswith("[[", i)
            i += 2 if array else 1
            parts = key()
            if not text.startswith("]]" if array else "]", i):
                fail("an unclosed header")
            i += 2 if array else 1
            table = root
            for p in parts[:-1]:
                nxt = table.setdefault(p, {})
                if isinstance(nxt, list):
                    nxt = nxt[-1]
                if not isinstance(nxt, dict):
                    fail(f"header part {p!r} is not a table")
                table = nxt
            if array:
                seq = table.setdefault(parts[-1], [])
                if not isinstance(seq, list):
                    fail(f"{parts[-1]!r} is not an array of tables")
                seq.append({})
                cur = seq[-1]
            else:
                nxt = table.setdefault(parts[-1], {})
                if not isinstance(nxt, dict):
                    fail(f"header {parts[-1]!r} is not a table")
                if id(nxt) in opened:
                    fail(f"the table {'.'.join(parts)!r} given twice")
                opened.add(id(nxt))
                cur = nxt
        else:
            parts = key()
            if i >= n or text[i] != "=":
                fail("a key without =")
            i += 1
            put(cur, parts, value())
        skip(False)
        if i < n and text[i] != "\n":
            fail("more after a line's item")


class Dep(NamedTuple):
    #: the name the manifest and its features call it by
    name: str
    #: the package it is
    package: str
    kind: str
    optional: bool
    default: bool
    features: tuple[str, ...]
    #: the `[target.<spec>]` it is declared under, None for every target
    target: str | None = None


class FeatureModel(NamedTuple):
    features: dict[str, tuple[str, ...]]
    deps: tuple[Dep, ...]
    #: Of `deps` by name: all, the optional ones, the optional ones that are a feature of their own name, and those
    #: every build takes. Said with the model, since a build's feature sets ask them at each package it comes back to.
    names: frozenset[str]
    optional: frozenset[str]
    implicit: frozenset[str]
    always: frozenset[str]


def _model_of(features: dict[str, tuple[str, ...]], deps: tuple[Dep, ...]) -> FeatureModel:
    optional = frozenset(d.name for d in deps if d.optional)
    explicit = {item[4:] for items in features.values() for item in items if item.startswith("dep:")}
    return FeatureModel(features, deps, frozenset(d.name for d in deps), optional, optional - explicit,
                        frozenset(d.name for d in deps if not d.optional))


_DEP_TABLES = (("normal", "dependencies"), ("dev", "dev-dependencies"), ("dev", "dev_dependencies"),
               ("build", "build-dependencies"), ("build", "build_dependencies"))


def _strings(value) -> tuple[str, ...]:
    if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
        raise TomlError("not an array of strings")
    return tuple(value)


def _flag(value, default: bool) -> bool:
    if value is None:
        return default
    if not isinstance(value, bool):
        raise TomlError("not a boolean")
    return value


#: `feature_model` of the manifests read last, up to 64 MB of them and their models: a build of
#: every workspace reads them all (709 of them, 21 MB), in one order, so a cache that held fewer
#: would hold none of those it is asked next.
_MODELS = git_tree.Bounded(64 << 20, lambda key, model: git_tree.held_bytes((key[0], model)))


def feature_model(text: str, workspace_text: str) -> FeatureModel | None:
    """The features and dependencies of a package's manifest, the workspace's `[workspace.
    dependencies]` filled in; None for a manifest this reader does not read. A text is kept read:
    each leg of Layer C1bnl asks the manifests of its package's closure (`feature_closure`)."""
    return _MODELS.take((text, workspace_text), lambda: _read_feature_model(text, workspace_text))


def _read_feature_model(text: str, workspace_text: str) -> FeatureModel | None:
    try:
        doc = read_toml(text)
        inherited = (read_toml(workspace_text).get("workspace") or {}).get("dependencies") or {}
        raw = doc.get("features") or {}
        if not isinstance(raw, dict):
            return None
        features = {str(k): _strings(v) for k, v in raw.items()}
        tables = [(kind, doc.get(name), None) for kind, name in _DEP_TABLES]
        targets = doc.get("target") or {}
        if not isinstance(targets, dict):
            return None
        for target, spec in targets.items():
            if not isinstance(spec, dict):
                return None
            tables += [(kind, spec.get(name), target) for kind, name in _DEP_TABLES]
        deps: list[Dep] = []
        for kind, table, target in tables:
            if table is None:
                continue
            if not isinstance(table, dict):
                return None
            for name, spec in table.items():
                if isinstance(spec, str):
                    deps.append(Dep(name, name, kind, False, True, (), target))
                    continue
                if not isinstance(spec, dict):
                    return None
                own = spec
                if spec.get("workspace") is True:
                    base = inherited.get(name)
                    if base is None:
                        return None
                    base = {"version": base} if isinstance(base, str) else base
                    if not isinstance(base, dict):
                        return None
                    own = dict(base, **{k: v for k, v in spec.items() if k not in ("features", "workspace")})
                    own["features"] = list(_strings(base.get("features", []))) + list(_strings(spec.get("features", [])))
                default = _flag(own.get("default-features", own.get("default_features")), True)
                package = own.get("package", name)
                if not isinstance(package, str):
                    return None
                deps.append(Dep(name, package, kind, _flag(own.get("optional"), False), default,
                                _strings(own.get("features", [])), target))
        return _model_of(features, tuple(deps))
    except TomlError:
        return None


class Ask(NamedTuple):
    """What a build asks of a package it names: its features (None for every one), whether with
    the default set, the targets of the package it compiles (`TARGET_KINDS` and
    `<kind>:<name>`; None for every one), and whether it compiles one that links the package's
    dev-dependencies (a test or bench build of any target, a test, example or bench target): a
    build that does not compiles neither those dependencies nor the package's test-only code."""
    features: frozenset[str] | None
    default: bool
    targets: frozenset[str] | None = None
    dev: bool = True


#: A package built with every feature: what a call this reader does not read the features of asks.
EVERY_FEATURE = Ask(None, True)


def merge_asks(a: Ask, b: Ask) -> Ask:
    """One ask for a package two builds name: their union, which builds no less than either."""
    feats = None if a.features is None or b.features is None else a.features | b.features
    targets = None if a.targets is None or b.targets is None else a.targets | b.targets
    return Ask(feats, a.default or b.default, targets, a.dev or b.dev)


def _enabled(m: FeatureModel, asked: set[str], default: bool, every: bool) -> dict[str, set[str]] | None:
    """{dependency name: the features asked of it} of every dependency a package's features turn
    on, the optional ones among them; None where a feature is not one this reader finds."""
    names, implicit = m.names, m.implicit
    out: dict[str, set[str]] = {name: set() for name in m.always}
    stack = list(asked)
    if default and "default" in m.features:
        stack.append("default")
    if every:
        stack.extend(m.features)
        stack.extend(f"dep:{d}" for d in m.optional)
    seen: set[str] = set()
    weak: list[tuple[str, str]] = []
    while stack:
        f = stack.pop()
        if f in seen:
            continue
        seen.add(f)
        if f.startswith("dep:"):
            if f[4:] not in names:
                return None
            out.setdefault(f[4:], set())
        elif "/" in f:
            dep, feat = f.split("/", 1)
            if dep.endswith("?"):
                if dep[:-1] not in names:
                    return None
                weak.append((dep[:-1], feat))
            elif dep in names:
                out.setdefault(dep, set()).add(feat)
            else:
                return None
        elif f in m.features:
            stack.extend(m.features[f])
        elif f in implicit:
            out.setdefault(f, set())
        elif f != "default":
            return None
    for dep, feat in weak:
        if dep in out:
            out[dep].add(feat)
    return out


def _features_on(m: FeatureModel, asked: set[str], default: bool) -> frozenset[str]:
    """Every feature of a package a build that asks these of it may turn on, a dependency's name
    among them where it may be the feature that dependency implies."""
    on: set[str] = set()
    stack = [*asked, "default"] if default else list(asked)
    while stack:
        f = stack.pop()
        if f in on:
            continue
        on.add(f)
        stack.extend(m.features.get(f, ()))
        if "/" in f:
            stack.append(f.split("/", 1)[0].rstrip("?"))
    return frozenset(on)


def feature_closure(tree, ws: Workspace, asks: dict[str, Ask]) -> set[str]:
    """The packages a build of `asks` (key -> what is asked of it) compiles (see the section above),
    never more than `closure` of its keys. A key's dev-dependencies are built only when its ask
    compiles a target that links them (`Ask.dev`)."""
    return set(feature_sets(tree, ws, asks))


def _by_member(ws: Workspace, asks: dict[str, Ask], model) -> dict[str, set[str]]:
    """The features each package a build names is asked, with `<member>/<feature>` of a member the
    build names read as cargo reads it: the feature of that member alone. A package that depends on
    the member keeps the word, which asks no more than the member already is; one that does not is
    asked nothing by it, where `_enabled` would find no such dependency and build it whole."""
    named: dict[str, list[str]] = {}
    for key in asks:
        named.setdefault(ws.packages[key].name, []).append(key)
    out = {key: set(a.features or ()) for key, a in asks.items()}
    for key, a in asks.items():
        for f in a.features or ():
            member, slash, feature = f.partition("/")
            if not slash or member not in named:
                continue
            for k in named[member]:
                out[k].add(feature)
            m = model(key)
            if m is not None and all(d.name != member for d in m.deps):
                out[key].discard(f)
    return out


def feature_sets(tree, ws: Workspace, asks: dict[str, Ask], models: dict[str, "FeatureModel | None"] | None = None
                 ) -> dict[str, frozenset[str] | None]:
    """{package: every feature of it the build may turn on} of the packages `feature_closure`
    names; None for a package asked for every one, or whose features this reader does not read.
    `models` keeps what each manifest says for the next call over the same tree and workspace."""
    root_manifest = f"{ws.root}/Cargo.toml" if ws.root else "Cargo.toml"
    workspace_text = tree.text(root_manifest) or ""
    models = {} if models is None else models

    def model(key: str) -> FeatureModel | None:
        if key not in models:
            p = ws.packages[key]
            text = tree.text(f"{p.dirs[0]}/Cargo.toml" if p.dirs[0] else "Cargo.toml") \
                if not p.source and len(p.dirs) == 1 and not p.gitlinks else None
            models[key] = feature_model(text, workspace_text) if text is not None else None
        return models[key]

    roots = {k for k, a in asks.items() if a.dev}
    feats: dict[str, set[str]] = {}
    default: dict[str, bool] = {}
    every: set[str] = set()
    work: list[str] = []

    def ask(key: str, features, with_default: bool, all_: bool) -> None:
        changed = key not in feats
        if changed:
            feats[key], default[key] = set(), False
        if all_ and key not in every:
            every.add(key)
            changed = True
        if not set(features) <= feats[key]:
            feats[key] |= set(features)
            changed = True
        if with_default and not default[key]:
            default[key] = True
            changed = True
        if changed:
            work.append(key)

    of_member = _by_member(ws, asks, model)
    for key, a in sorted(asks.items()):
        ask(key, of_member[key], a.default, a.features is None)
    while work:
        key = work.pop()
        followed = ws.edges[key] if key in roots else ws.edges[key] - ws.dev_only[key]
        m = model(key)
        on = _enabled(m, feats[key], default[key], key in every) if m is not None else None
        if on is None:
            for t in sorted(followed):
                ask(t, (), True, True)
            continue
        by_name: dict[str, list[str]] = {}
        for t in ws.edges[key]:
            by_name.setdefault(ws.packages[t].name, []).append(t)
        named: set[str] = set()
        for d in m.deps:
            targets = by_name.get(d.package, [])
            named.update(targets)
            if (d.kind == "dev" and key not in roots) or d.name not in on:
                continue
            for t in sorted(targets):
                ask(t, set(d.features) | on[d.name], d.default, False)
        # A lock edge no dependency of the manifest names is read as built, whole.
        for t in sorted(followed - named):
            ask(t, (), True, True)
    sets: dict[str, frozenset[str] | None] = {}
    for key in set(feats) & closure(ws, asks):
        m = model(key)
        read = m is not None and key not in every and _enabled(m, feats[key], default[key], False) is not None
        sets[key] = _features_on(m, feats[key], default[key]) if read else None
    return sets


def workspace_files(tree, ws: Workspace) -> list[str]:
    """What every cargo call of the workspace reads besides packages: the manifest of the root (its
    members, `[workspace.dependencies]`, `[patch]` and profiles), the toolchain pin, and the cargo
    configuration of the root and of each directory above it. A member's manifest outside a build's
    closure is not read for it: it moves the build only through the lock, whose entries for the
    closure are keyed, or by not parsing, which fails every call of the workspace and which a plan
    checks once for the whole workspace (`cargo metadata --no-deps`) and answers by running
    every lane."""
    root_manifest = f"{ws.root}/Cargo.toml" if ws.root else "Cargo.toml"
    out = {root_manifest} if root_manifest in tree.entries else set()
    for name in ("rust-toolchain.toml", "rust-toolchain"):
        for base in {"", ws.root}:
            path = f"{base}/{name}" if base else name
            if path in tree.entries:
                out.add(path)
    parts = ws.root.split("/") if ws.root else []
    for i in range(len(parts) + 1):
        base = "/".join(parts[:i])
        out.update(tree.under(f"{base}/.cargo" if base else ".cargo"))
    return sorted(out)


#: Below a package's directory, what decides the targets cargo discovers there, which `cargo
#: metadata` lists: their presence, so the files themselves are the over-approximation. A root is
#: looked for by its name; a directory is listed, and `main.rs` looked for in each one below it.
_TARGET_ROOTS = ("build.rs", "src/lib.rs", "src/main.rs")
_TARGET_DIRS = ("src/bin", "examples", "tests", "benches")
_DISCOVERED = (*_TARGET_ROOTS, *_TARGET_DIRS)

#: The paths `graph_file` holds, as a probe of a tree's paths (`git_tree.probe`).
_GRAPH_FILES = ("match", r"(?:.*/)?(?:Cargo\.toml|Cargo\.lock|rust-toolchain|rust-toolchain\.toml)|(?:.*/)?\.cargo/.*")


def graph_file(path: str) -> bool:
    """Whether cargo reads what `path` holds when it reads the package graph: a manifest, a lock,
    a toolchain pin or a cargo configuration. Of the other paths `manifest_inputs` gives it reads
    only whether they are there."""
    return (posixpath.basename(path) in ("Cargo.toml", "Cargo.lock", "rust-toolchain", "rust-toolchain.toml")
            or "/.cargo/" in f"/{path}")


def manifest_inputs(tree) -> tuple[set[str], dict[str, str]]:
    """What a cargo call that reads the package graph and builds nothing (`cargo metadata`,
    `cargo tree`) reads when the caller cannot tell which workspace it asks: every tracked
    manifest, lock, toolchain pin and cargo configuration, the paths below each manifest's
    directory that decide the targets cargo discovers, and every submodule gitlink (a path
    dependency can load a manifest inside one). (tracked paths, {gitlink: commit})."""
    links = tree.gitlinks()
    paths: set[str] = set()
    discovered: set[str] = set()
    with git_tree.unrecorded():
        for p in tree.entries:
            if p in links:
                continue
            if graph_file(p):
                paths.add(p)
            if posixpath.basename(p) == "Cargo.toml":
                d = _dir_of(p)
                discovered.update(f"{d}/{rel}" if d else rel for rel in _DISCOVERED)
        for p in tree.entries:
            if p in links:
                continue
            parts = p.split("/")
            if any("/".join(parts[:i]) in discovered for i in range(1, len(parts) + 1)):
                paths.add(p)
    # What it asked: the graph's files, and each discovered place and what is below it.
    git_tree.probe(_GRAPH_FILES, *(("at", d) for d in discovered), *(("under", d) for d in discovered))
    return paths, dict(links)


def lock_entry(p: Package) -> str:
    """`p` as the lock entries of a build's listing name it: `name version source checksum`."""
    return f"{p.name} {p.version} {p.source} {p.checksum}".rstrip()


def runs_build_script(tree, p: Package) -> bool:
    """Whether a build of `p` runs a build script: its manifest's `build`, or a `build.rs` beside
    a manifest that names none. A package whose manifest the tree does not hold (one in a
    submodule), or whose manifest does not read, is taken to run one."""
    if not p.dirs:
        return True
    for d in p.dirs:
        try:
            build = read_toml(tree.text(_join(d, "Cargo.toml")) or "").get("package", {}).get("build")
        except TomlError:
            return True
        if build is not False and (build not in (None, True) or _join(d, "build.rs") in tree.entries):
            return True
    return False


class Loaded(NamedTuple):
    """What cargo touches of the packages it loads (`loaded`): the tracked paths it reads, the directories
    whose files it only asks the status of, those whose names it lists, and the submodules it reads in."""

    read: set[str]
    looked: set[str]
    listed: set[str]
    links: set[str]


def loaded(tree, ws: Workspace, built: Iterable[str] = ()) -> Loaded:
    """What every cargo call of the workspace touches of the packages it loads, those it builds or
    not. A run in a copy of the tree that holds only what it is given needs all of these, where a key
    needs only `workspace_files`: it reads the manifest of each local package and of each directory
    above it, where it looks for its workspace, and the lock; and the manifest of each package one of those
    names by a path, whatever its table and whether a feature turns it on, and of each one of these names in
    its turn, held by the lock or not. And it looks up, by a question of their
    status and never by what they hold, what decides the package's targets (`_DISCOVERED`) and its
    readme.

    Of each local package the call builds (`built`, by `lock_entry`) that runs a build script
    (`runs_build_script`), cargo touches more on a build whose script has not run yet, which every
    form that builds the script in its own features is: it lists the package's files through the
    repository, so it lists each directory from the root of the tree down to the package's, asks the
    time of every file of the package's whole directory, and reads the repository's `.gitmodules`.
    What the build compiles of them is the build's own listing to give."""
    dirs = {d for p in ws.packages.values() for d in p.dirs}
    read = {_join(ws.root, "Cargo.lock")}
    looked: set[str] = set()
    listed: set[str] = set()
    wanted = set(built)
    for p in ws.packages.values():
        if p.source or lock_entry(p) not in wanted or not runs_build_script(tree, p):
            continue
        for d in (*p.dirs, *p.gitlinks):
            parts = d.split("/")
            listed.update("/".join(parts[:i]) for i in range(len(parts)))
        for d in p.dirs:
            looked.update(_dirs_at(tree, d))
        read.add(".gitmodules")
    named: set[str] = set()
    follow = [ws.root, *dirs]
    while follow:
        d = follow.pop()
        parts = d.split("/") if d else []
        for above in ("/".join(parts[:i]) for i in range(len(parts) + 1)):
            manifest = _join(above, "Cargo.toml")
            if manifest in read or manifest not in tree.entries:
                continue
            read.add(manifest)
            for ref in _path_refs(tree.text(manifest) or "", above) - named:
                named.add(ref)
                if _join(ref, "Cargo.toml") in tree.entries:
                    dirs.add(ref)
                    follow.append(ref)
    # A submodule's files are not the tree's, so a manifest in one is read as its commit.
    links = {g for g in tree.gitlinks() if any(_under(d, g) for d in named)}
    for d in dirs:
        looked.add(d)
        if tree.under(_join(d, "src")):
            looked.add(_join(d, "src"))
        for place in (_join(d, rel) for rel in _TARGET_DIRS):
            below = [p[len(place) + 1:].split("/") for p in tree.under(place) if p != place]
            if below:
                looked.add(place)
                looked.update(f"{place}/{rest[0]}" for rest in below if len(rest) > 1)
    return Loaded({p for p in read if p in tree.entries}, looked, listed - looked, links)


def _dirs_at(tree, d: str) -> set[str]:
    """`d` and every directory below it that holds a path of the tree."""
    out = {d}
    for path in tree.under(d):
        parts = path[len(d) + 1 if d else 0:].split("/")
        out.update(_join(d, "/".join(parts[:i])) for i in range(1, len(parts)))
    return out


#: The files rustfmt reads beside the sources it formats: its configuration, looked for in each
#: source's directories, and the toolchain pin that chooses which rustfmt formats.
FORMAT_CONFIGS = frozenset({"rustfmt.toml", ".rustfmt.toml", "rust-toolchain", "rust-toolchain.toml"})


#: The paths `format_file` holds, as a probe of a tree's paths (`git_tree.probe`).
_FORMAT_FILES = ("match", r".*\.rs|(?:.*/)?(?:Cargo\.toml|rustfmt\.toml|\.rustfmt\.toml|rust-toolchain|rust-toolchain\.toml)")


def format_file(path: str) -> bool:
    """Whether `path` is a file `cargo fmt` reads: a Rust source, a manifest (the targets it
    follows `mod` items from, and each source's edition) or a file of `FORMAT_CONFIGS`."""
    name = posixpath.basename(path)
    return path.endswith(".rs") or name == "Cargo.toml" or name in FORMAT_CONFIGS


def format_inputs(tree) -> tuple[set[str], dict[str, str]]:
    """What `cargo fmt` reads when the caller cannot tell which workspace it formats: every
    tracked file `format_file` holds, and every submodule gitlink (a workspace's members can be
    inside one). A document, a script or a data file formats nothing, so none moves it.
    (tracked paths, {gitlink: commit})."""
    links = tree.gitlinks()
    git_tree.probe(_FORMAT_FILES)
    with git_tree.unrecorded():
        return {p for p in tree.entries if p not in links and format_file(p)}, dict(links)


def inputs(tree, ws: Workspace, keys, asks: dict[str, Ask] | None = None
           ) -> tuple[set[str], dict[str, str], list[str]]:
    """What the closure of `keys` reads (see the module docstring): (tracked paths, {gitlink:
    commit}, lock entries as `name version source checksum` lines). With `asks` (each key's
    features), the closure a build of those features compiles (`feature_closure`)."""
    paths: set[str] = set(workspace_files(tree, ws))
    links: dict[str, str] = {}
    lock_entries: list[str] = []
    all_links = tree.gitlinks()
    reached = closure(ws, keys) if asks is None else feature_closure(tree, ws, asks)
    for k in sorted(reached):
        p = ws.packages[k]
        lock_entries.append(lock_entry(p))
        for d in p.dirs:
            for path in tree.under(d):
                if path in all_links:
                    links[path] = all_links[path]
                else:
                    paths.add(path)
        for g in p.gitlinks:
            links[g] = all_links[g]
    return paths, links, lock_entries


# -- what a build of a package as a dependency compiles ----------------------------------------------
#
# A package a lane builds only as another package's dependency is compiled without `test`: no file
# below its `tests`, `benches` and `examples` is a target of that build, no module a test-only
# `mod` declares is loaded, and no item a test-only `cfg` guards is compiled. `test_free` leaves
# those out of the lane's inputs, so a change to a dependency's test code moves only the lanes
# that build that package's own tests. A file a kept file may name (a string literal, which is how
# `#[path]`, `include_str!` and `CARGO_MANIFEST_DIR` reach a file, or a `mod`) stays.

#: Below a package's directory, the targets a build of the package as a dependency never compiles.
TEST_DIRS = ("tests", "benches", "examples")
#: What a file read without its test-only items is listed with in place of its blob: this prefix
#: and the sha256 of that text.
TEST_FREE = "sha256-without-test-items:"


#: What a `cfg` asks of a package's features: sets of them, one of which must be on whole. `((),)`
#: asks nothing.
Needs = tuple[tuple[str, ...], ...]


class RustScan(NamedTuple):
    """What one Rust source holds for a build that is not its package's test build."""

    #: sha256 of the text without its test-only items; None when it has none
    free: str | None
    #: (name, `#[path]` literal) of each `mod name;` that is a test-only item
    test_mods: tuple[tuple[str, str | None], ...]
    #: the name of each `mod name;` outside the test-only items
    mods: tuple[str, ...]
    #: the string literals outside the test-only items
    kept_strings: tuple[str, ...]
    #: every string literal
    strings: tuple[str, ...]
    #: the tree path of each `data("..")` and `data_dir("..")` call, which names a file the test
    #: reads at run time from the tree's root (`wz_codegen_build::data`)
    data: tuple[str, ...] = ()
    #: those outside the test-only items
    kept_data: tuple[str, ...] = ()
    #: whether nothing the text declares reaches past its module and its descendants
    #: (`_private_module`): a change of it moves only what that module's tests compile
    private: bool = False
    #: whether every module the text loads is found where its name says (`_plain_mods`)
    plain_mods: bool = False
    #: what the `#![cfg]` of the text asks of its package's features (`_module_cfgs`)
    own_cfg: Needs = ((),)
    #: (name, what its `#[cfg]` asks) of each `mod name;`, in order
    mod_cfgs: tuple[tuple[str, Needs], ...] = ()


#: The tokens `rust_scan` reads: punctuation, string literals (plain, prefixed and raw), the
#: identifiers a test-only `cfg`, a `#[path]` and a `mod` declaration are made of, and a name a
#: `!` follows; comments, character literals and lifetimes are passed over whole, every other
#: identifier unread.
_RUST_MARK = re.compile(
    r"//|/\*|\"|'"
    r"|(?<![A-Za-z0-9_])(?:[bc]\"|(?:r|br|cr)#*\"|b')"
    r"|(?<![A-Za-z0-9_])(?:cfg|test|all|pub|path|macro_rules|mod|data|data_dir)(?![A-Za-z0-9_])"
    r"|(?<![A-Za-z0-9_])[A-Za-z_][A-Za-z0-9_]*(?=[ \t\r\n]*!)"
    r"|[{}()\[\];,#!]")
_BLOCK_MARK = re.compile(r"/\*|\*/")
_STRING_END = re.compile(r'(?:[^"\\]|\\.)*"', re.S)
_CHAR = re.compile(r"'(?:[^'\\\n]|\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]*\}|.))'")
_MOD_NAME = re.compile(r"[ \t\r\n]*([A-Za-z_][A-Za-z0-9_]*)")
_PUNCT = frozenset("{}()[];,#!")
_OPENS = ("(", "{", "[")
_CLOSES = (")", "}", "]")

Token = tuple[str, str, int, int]


def _push_string(text: str, out: list[Token], start: int, body: int) -> int:
    """Appends the string whose body starts at `body`, after its opening quote; its end."""
    m = _STRING_END.match(text, body)
    end = len(text) if m is None else m.end()
    out.append(("s", text[body:end - 1] if m is not None else text[body:], start, end))
    return end


#: `_RUST_MARK` with every identifier read: what `_private_module` reads.
_RUST_ALL_MARK = re.compile(
    r"//|/\*|\"|'"
    r"|(?<![A-Za-z0-9_])(?:[bc]\"|(?:r|br|cr)#*\"|b')"
    r"|(?<![A-Za-z0-9_])[A-Za-z_][A-Za-z0-9_]*"
    r"|[{}()\[\];,#!]")


def _rust_tokens(text: str, marks: re.Pattern[str] = _RUST_MARK) -> list[Token]:
    """(kind, value, start, end) of each token `marks` names: "p" punctuation, "i" an
    identifier, "s" a string literal's body as written."""
    out: list[Token] = []
    n = len(text)
    pos = 0
    while True:
        m = marks.search(text, pos)
        if m is None:
            break
        word, start, pos = m.group(0), m.start(), m.end()
        if word == "//":
            nl = text.find("\n", pos)
            pos = n if nl < 0 else nl
        elif word == "/*":
            depth = 1
            while depth:
                mark = _BLOCK_MARK.search(text, pos)
                if mark is None:
                    pos = n
                    break
                depth += 1 if mark.group(0) == "/*" else -1
                pos = mark.end()
        elif word == '"':
            pos = _push_string(text, out, start, pos)
        elif word == "'":
            c = _CHAR.match(text, start)
            if c is not None:
                pos = c.end()
        elif word in ('b"', 'c"'):
            pos = _push_string(text, out, start, pos)
        elif word.endswith('"'):
            close = '"' + "#" * word.count("#")
            e = text.find(close, pos)
            out.append(("s", text[pos:n if e < 0 else e], start, n if e < 0 else e + len(close)))
            pos = n if e < 0 else e + len(close)
        elif word == "b'":
            c = _CHAR.match(text, start + 1)
            pos = start + 1 if c is None else c.end()
        elif word == "mod":
            out.append(("i", word, start, pos))
            name = _MOD_NAME.match(text, pos)
            if name is not None:
                out.append(("i", name.group(1), name.start(1), name.end(1)))
                pos = name.end()
        elif word in _PUNCT:
            out.append(("p", word, start, pos))
        else:
            out.append(("i", word, start, pos))
    return out


def _is(tok: Token, kind: str, value: str) -> bool:
    return tok[0] == kind and tok[1] == value


def _closing(toks: list[Token], i: int) -> int | None:
    """The index of the bracket that closes the one at `i`."""
    depth = 0
    for j in range(i, len(toks)):
        kind, value = toks[j][0], toks[j][1]
        if kind == "p" and value in _OPENS:
            depth += 1
        elif kind == "p" and value in _CLOSES:
            depth -= 1
            if depth == 0:
                return j
    return None


def _only_test(arg: list[Token]) -> bool:
    return len(arg) == 1 and _is(arg[0], "i", "test")


def _test_only(pred: list[Token]) -> bool:
    """Whether a `cfg` predicate holds only where `test` does: `test`, or an `all(..)` with
    `test` as one of its arguments."""
    if _only_test(pred):
        return True
    last = len(pred) - 1
    if len(pred) < 3 or not _is(pred[0], "i", "all") or not _is(pred[1], "p", "(") or not _is(pred[last], "p", ")"):
        return False
    depth, start, found = 0, 2, False
    for j in range(2, last):
        kind, value = pred[j][0], pred[j][1]
        if kind == "p" and value in _OPENS:
            depth += 1
        elif kind == "p" and value in _CLOSES:
            depth -= 1
            if depth < 0:
                return False
        elif depth == 0 and kind == "p" and value == ",":
            found = found or _only_test(pred[start:j])
            start = j + 1
    return found or _only_test(pred[start:last])


def _mod_decl(words: list[Token]) -> str | None:
    """The name of the module an item declares without a body (`pub(crate) mod name;`)."""
    k = 0
    if words and _is(words[0], "i", "pub"):
        k = 1
        if len(words) > 1 and _is(words[1], "p", "("):
            close = _closing(words, 1)
            if close is None:
                return None
            k = close + 1
    if (len(words) == k + 3 and _is(words[k], "i", "mod") and words[k + 1][0] == "i"
            and _is(words[k + 2], "p", ";")):
        return words[k + 1][1]
    return None


def _test_item(toks: list[Token], i: int) -> tuple[int, int, tuple[str, str | None] | None] | None:
    """The test-only item the attribute at `i` opens: (the index after it, the offset its text
    ends at, the module it declares without a body with its `#[path]`). An item ends at a `;` or
    `,` outside its brackets, at the `}` that closes its first brace, or before a bracket it did
    not open, which is never past its end; an item that does not end there is not stripped."""
    n = len(toks)
    if not (i + 3 < n and _is(toks[i + 1], "p", "[") and _is(toks[i + 2], "i", "cfg")
            and _is(toks[i + 3], "p", "(")):
        return None
    close = _closing(toks, i + 3)
    if close is None or close + 1 >= n or not _is(toks[close + 1], "p", "]") or not _test_only(toks[i + 4:close]):
        return None
    j = close + 2
    path: str | None = None
    while j + 1 < n and _is(toks[j], "p", "#") and _is(toks[j + 1], "p", "["):
        end = _closing(toks, j + 1)
        if end is None:
            return None
        if end == j + 4 and _is(toks[j + 2], "i", "path") and toks[j + 3][0] == "s":
            path = toks[j + 3][1]
        j = end + 1
    start = j

    def done(nxt: int, end: int) -> tuple[int, int, tuple[str, str | None] | None]:
        name = _mod_decl(toks[start:nxt])
        return nxt, end, (None if name is None else (name, path))

    depth = 0
    while j < n:
        kind, value, s, e = toks[j]
        if kind == "p" and value in _OPENS:
            depth += 1
        elif kind == "p" and value in _CLOSES:
            if depth == 0:
                return done(j, s)
            depth -= 1
            if depth == 0 and value == "}":
                return done(j + 1, e)
        elif kind == "p" and depth == 0 and value == ";":
            return done(j + 1, e)
        elif kind == "p" and depth == 0 and value == ",":
            return done(j, s)
        j += 1
    return None


def _rust_parts(text: str) -> tuple[str | None, RustScan]:
    """The text without its test-only items (None when it has none), and what `RustScan` lists
    but `free`. An attribute inside a macro's tokens is never read: a macro expands in its caller,
    where `test` may hold."""
    toks = _rust_tokens(text)
    gone = [False] * len(toks)
    spans: list[tuple[int, int]] = []
    test_mods: list[tuple[str, str | None]] = []
    stack: list[bool] = []
    i = 0
    while i < len(toks):
        kind, value, start, _end = toks[i]
        if kind == "p" and value in _OPENS:
            invoked = i >= 2 and _is(toks[i - 1], "p", "!") and toks[i - 2][0] == "i"
            defined = (i >= 3 and toks[i - 1][0] == "i" and _is(toks[i - 2], "p", "!")
                       and _is(toks[i - 3], "i", "macro_rules"))
            stack.append(invoked or defined)
        elif kind == "p" and value in _CLOSES:
            if stack:
                stack.pop()
        elif kind == "p" and value == "#" and not any(stack):
            item = _test_item(toks, i)
            if item is not None:
                nxt, end, decl = item
                spans.append((start, end))
                gone[i:nxt] = [True] * (nxt - i)
                if decl is not None:
                    test_mods.append(decl)
                i = nxt
                continue
        i += 1
    strings: list[str] = []
    kept_strings: list[str] = []
    mods: list[str] = []
    data: list[str] = []
    kept_data: list[str] = []
    for k, (kind, value, _s, _e) in enumerate(toks):
        if kind == "s":
            strings.append(value)
            if not gone[k]:
                kept_strings.append(value)
        if (not gone[k] and kind == "i" and value == "mod" and k + 2 < len(toks) and toks[k + 1][0] == "i"
                and _is(toks[k + 2], "p", ";")):
            mods.append(toks[k + 1][1])
        if (kind == "i" and value in ("data", "data_dir") and k + 3 < len(toks) and _is(toks[k + 1], "p", "(")
                and toks[k + 2][0] == "s" and _is(toks[k + 3], "p", ")")
                and not text[:toks[k][2]].rstrip().endswith(".")):
            data.append(toks[k + 2][1])
            if not gone[k]:
                kept_data.append(toks[k + 2][1])
    kept: str | None = None
    if spans:
        parts: list[str] = []
        at = 0
        for s, e in spans:
            parts.append(text[at:s])
            at = e
        parts.append(text[at:])
        kept = "".join(parts)
    return kept, RustScan(None, tuple(test_mods), tuple(mods), tuple(kept_strings), tuple(strings),
                          tuple(data), tuple(kept_data))


#: Words whose item reaches past its module whatever its place: a visible item, an implementation
#: (method resolution and trait coherence read every one of the crate), an exported macro or one
#: a `mod` carries out of its module, an external crate or block, an assembly item.
_REACHING_WORDS = frozenset({"pub", "impl", "macro_export", "macro_use", "extern", "global_asm"})
#: The attributes whose item stays in its module: a test's, a lint's, a `cfg`, documentation, an
#: inline or call-site hint, a `#[path]`. Any other (a proc-macro attribute, `no_mangle`,
#: `export_name`, `used`, `cfg_attr`, which may carry any) may reach past it.
_LOCAL_ATTRIBUTES = frozenset({"test", "ignore", "should_panic", "cfg", "allow", "warn", "deny", "forbid",
                               "expect", "doc", "inline", "cold", "track_caller", "must_use", "path",
                               "derive"})
#: The derives of the standard library: each implements its trait for the type it marks alone.
_STD_DERIVES = frozenset({"Debug", "Clone", "Copy", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Default"})


def _private_module(text: str) -> bool:
    """Whether nothing a Rust module's text declares reaches past the module and its
    descendants, by Rust's privacy rule: no word of `_REACHING_WORDS`, every attribute one of
    `_LOCAL_ATTRIBUTES` (a `derive` of `_STD_DERIVES` only), and no macro invoked where an item
    stands (at the top of the text or of an inline `mod`), whose expansion may declare anything; a
    `macro_rules!` definition reaches only the text after it and the module's children."""
    toks = _rust_tokens(text, _RUST_ALL_MARK)
    stack: list[bool] = []  # per open bracket: whether it is an inline module's body
    for i, (kind, value, _s, _e) in enumerate(toks):
        if kind == "i" and value in _REACHING_WORDS:
            return False
        if kind == "p" and value in _OPENS:
            stack.append(value == "{" and i >= 2 and toks[i - 1][0] == "i" and _is(toks[i - 2], "i", "mod"))
        elif kind == "p" and value in _CLOSES:
            if stack:
                stack.pop()
        elif kind == "p" and value == "#":
            at = i + 2 if i + 1 < len(toks) and _is(toks[i + 1], "p", "!") else i + 1
            if at < len(toks) and _is(toks[at], "p", "["):
                close = _closing(toks, at)
                inner = toks[at + 1:close] if close is not None else toks[at + 1:]
                path = []
                for tok in inner:
                    if tok[0] != "i":
                        break
                    path.append(tok[1])
                name = "::".join(path)
                if name not in _LOCAL_ATTRIBUTES:
                    return False
                if name == "derive" and not all(t[1] in _STD_DERIVES for t in inner[1:] if t[0] == "i"):
                    return False
        elif kind == "p" and value == "!" and i >= 1 and toks[i - 1][0] == "i" and all(stack):
            if toks[i - 1][1] != "macro_rules":
                return False
    return True


def _plain_mods(text: str) -> bool:
    """Whether the modules a Rust text loads are its `mod name;` items at its top, each found
    where its name says: no `mod name;` inside a bracket (an inline module's is found under that
    module's name), no `#[path]` or `#[macro_use]`, and no macro invoked where an item stands,
    whose expansion may declare a module."""
    toks = _rust_tokens(text, _RUST_ALL_MARK)
    stack: list[bool] = []  # per open bracket: whether it is an inline module's body
    for i, (kind, value, _s, _e) in enumerate(toks):
        if kind == "p" and value in _OPENS:
            stack.append(value == "{" and i >= 2 and toks[i - 1][0] == "i" and _is(toks[i - 2], "i", "mod"))
        elif kind == "p" and value in _CLOSES:
            if stack:
                stack.pop()
        elif (kind == "i" and value == "mod" and stack and i + 2 < len(toks) and toks[i + 1][0] == "i"
              and _is(toks[i + 2], "p", ";")):
            return False
        elif kind == "p" and value == "#":
            at = i + 2 if i + 1 < len(toks) and _is(toks[i + 1], "p", "!") else i + 1
            if (at + 1 < len(toks) and _is(toks[at], "p", "[") and toks[at + 1][0] == "i"
                    and toks[at + 1][1] in ("path", "macro_use")):
                return False
        elif kind == "p" and value == "!" and i >= 1 and toks[i - 1][0] == "i" and all(stack):
            if toks[i - 1][1] != "macro_rules":
                return False
    return True


#: A `cfg` that comes to more sets of features than this is read as asking nothing.
_NEEDS_MOST = 64


def _all_needs(parts: list[Needs]) -> Needs:
    """What every one of `parts` asks together."""
    out: set[tuple[str, ...]] = {()}
    for part in parts:
        out = {tuple(sorted({*a, *b})) for a in out for b in part}
        if len(out) > _NEEDS_MOST:
            return ((),)
    return tuple(sorted(out))


def _cfg_needs(pred: list[Token]) -> Needs:
    """What a `cfg` predicate asks of the features: `feature = ".."`, and `all` and `any` of what
    this reads. Any other predicate (`not`, `test`, a target's) asks nothing, since it holds in
    some build whatever the features."""
    if len(pred) == 2 and _is(pred[0], "i", "feature") and pred[1][0] == "s":
        return ((pred[1][1],),)
    if len(pred) < 3 or pred[0][0] != "i" or pred[0][1] not in ("all", "any") or not _is(pred[1], "p", "("):
        return ((),)
    last = len(pred) - 1
    if _closing(pred, 1) != last:
        return ((),)
    parts: list[Needs] = []
    depth, start = 0, 2
    for j in range(2, last + 1):
        kind, value = pred[j][0], pred[j][1]
        if j == last or (depth == 0 and kind == "p" and value == ","):
            if j > start:
                parts.append(_cfg_needs(pred[start:j]))
            start = j + 1
        elif kind == "p" and value in _OPENS:
            depth += 1
        elif kind == "p" and value in _CLOSES:
            depth -= 1
    if pred[0][1] == "all":
        return _all_needs(parts)
    return tuple(sorted({alt for part in parts for alt in part}))


def _module_cfgs(text: str) -> tuple[Needs, tuple[tuple[str, Needs], ...]]:
    """(what the `#![cfg]`s at the top of a Rust text ask of its package's features, the name of
    each `mod name;` and what the `#[cfg]`s on it ask). A `mod` inside a bracket (an inline
    module's, a macro's) asks nothing here, and neither does one with a `#[path]`, whose file its
    name does not say."""
    toks = _rust_tokens(text, _RUST_ALL_MARK)
    own: list[Needs] = []
    mods: list[tuple[str, Needs]] = []
    depth = 0
    i = 0
    while i < len(toks):
        kind, value = toks[i][0], toks[i][1]
        if kind == "p" and value in _OPENS:
            depth += 1
        elif kind == "p" and value in _CLOSES:
            depth -= 1
        elif kind == "p" and value == "#":
            asked: list[Needs] = []
            placed = False
            j = i
            while j < len(toks) and _is(toks[j], "p", "#"):
                inner = j + 1 < len(toks) and _is(toks[j + 1], "p", "!")
                at = j + 2 if inner else j + 1
                close = _closing(toks, at) if at < len(toks) and _is(toks[at], "p", "[") else None
                if close is None:
                    break
                if (_is(toks[at + 1], "i", "cfg") and at + 2 < close and _is(toks[at + 2], "p", "(")
                        and _closing(toks, at + 2) == close - 1):
                    needs = _cfg_needs(toks[at + 3:close - 1])
                    if not inner:
                        asked.append(needs)
                    elif depth == 0:
                        own.append(needs)
                placed = placed or _is(toks[at + 1], "i", "path")
                j = close + 1
            end = next((k for k in range(j, min(j + 12, len(toks))) if _is(toks[k], "p", ";")), None)
            name = _mod_decl(toks[j:end + 1]) if end is not None else None
            if name is not None:
                mods.append((name, _all_needs(asked) if depth == 0 and not placed else ((),)))
                j = end + 1
            i = max(j, i + 1)
            continue
        elif (kind == "i" and value == "mod" and i + 2 < len(toks) and toks[i + 1][0] == "i"
              and _is(toks[i + 2], "p", ";")):
            mods.append((toks[i + 1][1], ((),)))
        i += 1
    return _all_needs(own), tuple(mods)


def without_test_items(text: str) -> str | None:
    """The Rust text without its test-only items; None when it has none."""
    return _rust_parts(text)[0]


def rust_scan(text: str) -> RustScan:
    """What a Rust text holds for a build that is not its package's test build."""
    kept, scan = _rust_parts(text)
    own_cfg, mod_cfgs = _module_cfgs(text)
    return scan._replace(own_cfg=own_cfg, mod_cfgs=mod_cfgs,
                         free=None if kept is None else hashlib.sha256(kept.encode("utf-8")).hexdigest(),
                         private=_private_module(text), plain_mods=_plain_mods(text))


def _join(base: str, rel: str) -> str:
    return f"{base}/{rel}" if base else rel


def _norm(path: str) -> str | None:
    """`path` with its `.` and `..` segments resolved; None when it leaves the tree or is its
    root."""
    out: list[str] = []
    for s in path.split("/"):
        if s in ("", "."):
            continue
        if s == "..":
            if not out:
                return None
            out.pop()
        else:
            out.append(s)
    return "/".join(out) if out else None


def _held(path: str, places: set[str] | frozenset[str]) -> bool:
    """Whether `path` is one of `places` or below one."""
    while True:
        if path in places:
            return True
        if "/" not in path:
            return False
        path = path.rsplit("/", 1)[0]


def _mod_places(path: str, name: str, lit: str | None) -> list[str]:
    """Where the module a `mod name;` of the source `path` declares may live: beside the source
    or in the directory named after it (which of the two depends on how the source is reached), as
    `name.rs` or a directory `name`, or where its `#[path]` literal says."""
    out: list[str] = []
    stem = path[:-3] if path.endswith(".rs") else path
    for base in (posixpath.dirname(path), stem):
        if lit is not None:
            c = _norm(_join(base, lit))
            if c is not None:
                out.append(c)
        else:
            out += [_join(base, f"{name}.rs"), _join(base, name)]
    return out


#: A format placeholder (`{}`, `{name}`) of a string literal.
_PLACEHOLDER = re.compile(r"\{[^{}]*\}")


def _string_places(path: str, owner: str, value: str, out: set[str]) -> None:
    """The paths a string literal of the source `path` may name, into `out`: each part of it
    between placeholders, relative to the source's directory, to its package's directory
    (`CARGO_MANIFEST_DIR`) and to the directory named after the source."""
    if len(value) > 400 or "\n" in value:
        return
    bases = [posixpath.dirname(path), owner]
    if path.endswith(".rs"):
        bases.append(path[:-3])
    for piece in _PLACEHOLDER.split(value):
        rel = piece.strip(" \t").lstrip("/")
        if all(s in ("", ".", "..") for s in rel.split("/")):
            continue
        for base in bases:
            c = _norm(_join(base, rel))
            if c is not None:
                out.add(c)


_MANIFEST_MARK = re.compile(r"[#\"']")


def _manifest_strings(text: str) -> list[str]:
    """The strings of a manifest, basic and literal, outside its comments."""
    out: list[str] = []
    n = len(text)
    pos = 0
    while True:
        m = _MANIFEST_MARK.search(text, pos)
        if m is None:
            break
        mark, start = m.group(0), m.start()
        if mark == "#":
            nl = text.find("\n", start)
            pos = n if nl < 0 else nl
        elif mark == '"':
            e = _STRING_END.match(text, start + 1)
            if e is None:
                out.append(text[start + 1:])
                break
            out.append(text[start + 1:e.end() - 1])
            pos = e.end()
        else:
            q = text.find("'", start + 1)
            if q < 0:
                out.append(text[start + 1:])
                break
            out.append(text[start + 1:q])
            pos = q + 1
    return out


#: Scans by blob, of trees that are commits (a checkout's file is not its index blob).
_SCANS: dict[str, RustScan] = {}
#: The places of a kept file the tree has (`_places`) and those that name a file (`_named_files`),
#: by its blob, how it is read and the tree's paths (`shape`), each with what making it asked of
#: the tree's paths (`git_tree.kept`). The places the tree has not, a thousand for each it has,
#: are no more kept than said.
_PLACES: dict[tuple, tuple[frozenset[str], tuple]] = {}
_NAMED: dict[tuple, tuple[tuple[tuple[str, str | None], ...], tuple]] = {}
#: The directories `named_reach` takes for edges of the graph, each set as one object.
_GRAPH_DIRS = git_tree.Bounded(4 << 20, lambda _key, dirs: git_tree.held_bytes(dirs))
_DIRS: dict[str, frozenset[str]] = {}
_SHAPES: dict[str, str] = {}

#: Where scans are kept between runs, one file per blob, in the clone's plan store
#: (`plan_store.py`); None keeps them in this process only. A blob names its text, and the
#: scanner's own code is the key's other half (`_scanner_version`).
SCAN_STORE: Path | None = plan_store.store("lane-digest/rust-scan")


@functools.lru_cache(maxsize=None)
def _scanner_version() -> str:
    return hashlib.sha256(Path(__file__).read_bytes()).hexdigest()[:16]


def _needs(stored: list[list[str]]) -> Needs:
    return tuple(tuple(alt) for alt in stored)


def _stored_scan(oid: str) -> RustScan | None:
    if SCAN_STORE is None:
        return None
    try:
        doc = json.loads(plan_store.read_text(SCAN_STORE / _scanner_version() / oid[:2] / f"{oid}.json"))
        return RustScan(doc["free"], tuple((n, p) for n, p in doc["test_mods"]), tuple(doc["mods"]),
                        tuple(doc["kept_strings"]), tuple(doc["strings"]), tuple(doc["data"]),
                        tuple(doc["kept_data"]), bool(doc["private"]), bool(doc["plain_mods"]),
                        _needs(doc["own_cfg"]), tuple((n, _needs(asks)) for n, asks in doc["mod_cfgs"]))
    except (OSError, ValueError, KeyError, TypeError):
        return None


def _store_scan(oid: str, scan: RustScan) -> None:
    if SCAN_STORE is None:
        return
    path = SCAN_STORE / _scanner_version() / oid[:2] / f"{oid}.json"
    try:
        plan_store.write_text(path, json.dumps(scan._asdict()))
    except OSError:
        # The store saves work; a run that cannot write it scans the blob itself next time.
        pass


def _scan_of(tree, path: str) -> RustScan:
    entry = tree.entries.get(path)
    cached = entry is not None and getattr(tree, "commit", None) is not None
    if cached and entry.oid in _SCANS:
        # A scan of the blob is a read of the path, made here or not (`git_tree.ask`).
        git_tree.ask(tree, "read", path)
        return _SCANS[entry.oid]
    scan = _stored_scan(entry.oid) if cached else None
    if scan is None:
        scan = rust_scan(tree.text(path) or "")
        if cached:
            _store_scan(entry.oid, scan)
    else:
        git_tree.ask(tree, "read", path)
    if cached:
        _SCANS[entry.oid] = scan
    return scan


def scan_known(tree, path: str) -> bool:
    """Whether the scan of a Rust source of a tree that is a commit is in this process, read from
    the store into it if it is there: what `scan_of` of it would not make."""
    entry = tree.entries.get(path)
    if entry is None or getattr(tree, "commit", None) is None:
        return False
    if entry.oid not in _SCANS:
        stored = _stored_scan(entry.oid)
        if stored is None:
            return False
        _SCANS[entry.oid] = stored
    return True


def scan_of(tree, path: str) -> RustScan:
    """The scan of a Rust source (`rust_scan`), made once per blob and kept in the store."""
    return _scan_of(tree, path)


def know_scan(tree, path: str, scan: RustScan) -> None:
    """Holds a scan another process made of a Rust source of a tree that is a commit, as
    `scan_of` of it in this process would."""
    entry = tree.entries.get(path)
    if entry is not None and getattr(tree, "commit", None) is not None:
        _SCANS[entry.oid] = scan


def shape(tree) -> str:
    """A name for the paths of a tree that is a commit: two trees with the same paths share it."""
    commit = tree.commit
    if commit not in _SHAPES:
        # A name for a cache, no answer a reading takes: no probe.
        with git_tree.unrecorded():
            _SHAPES[commit] = hashlib.sha256("\0".join(sorted(tree.entries)).encode("utf-8", "surrogateescape")).hexdigest()
    return _SHAPES[commit]


def tree_dirs(tree) -> frozenset[str]:
    """Every directory that holds a path of a tree that is a commit, once per `shape`."""
    name = shape(tree)
    if name not in _DIRS:
        dirs: set[str] = set()
        # Made from every path; what a reading asks of it is each membership (`git_tree.Dirs`).
        with git_tree.unrecorded():
            for p in tree.entries:
                parts = p.split("/")[:-1]
                for i in range(1, len(parts) + 1):
                    dirs.add("/".join(parts[:i]))
        _DIRS[name] = git_tree.Dirs(dirs)
    return _DIRS[name]


def _owner(path: str, level: dict[str, int]) -> str | None:
    """The deepest package directory holding `path`."""
    while "/" in path:
        path = path.rsplit("/", 1)[0]
        if path in level:
            return path
    return "" if "" in level else None


def _places(tree, path: str, owner: str | None, narrowed: bool) -> frozenset[str]:
    """What a kept file of a lane's inputs may name of the files `test_free` leaves out: the
    strings of a source (of one a dependency's build compiles, those outside its test-only items)
    and its `mod` declarations, and the strings of a dependency's manifest. Only the places the
    tree has are kept, which no left-out file or its directory can differ from."""
    commit = getattr(tree, "commit", None)
    entry = tree.entries.get(path)
    if commit is None or entry is None:
        return frozenset(_raw_places(tree, path, owner, narrowed))
    key = (shape(tree), entry.oid, path, owner, narrowed)

    def make() -> frozenset[str]:
        dirs = tree_dirs(tree)
        return frozenset(p for p in _raw_places(tree, path, owner, narrowed) if p in tree.entries or p in dirs)

    return git_tree.kept(_PLACES, key, make)


def _named_files(tree, path: str, owner: str | None, narrowed: bool, links: tuple[str, ...],
                 without: frozenset[str] = frozenset()) -> tuple[tuple[str, str | None, bool], ...]:
    """Each place of a file (`_raw_places`) not in `without` that names something of the tree, a
    tracked path at or below it or a gitlink of `links` it is or is inside of, sorted: (the
    place, that gitlink or None, whether a declared run-time read alone names it)."""
    def make() -> tuple[tuple[str, str | None, bool], ...]:
        out = []
        compiled = _raw_places(tree, path, owner, narrowed, declared=False)
        for place in sorted(compiled | _raw_places(tree, path, owner, narrowed)):
            if place in without:
                continue
            link = next((g for g in links if place == g or place.startswith(g + "/")), None)
            if link is not None or place in tree.entries or tree.under(place):
                out.append((place, link, place not in compiled))
        return tuple(out)

    entry = tree.entries.get(path)
    if getattr(tree, "commit", None) is None or entry is None:
        return make()
    return git_tree.kept(_NAMED, (shape(tree), links, entry.oid, path, owner, narrowed, without), make)


def _raw_places(tree, path: str, owner: str | None, narrowed: bool, declared: bool = True) -> set[str]:
    """The places `path` names, without the ones its declared run-time reads name where not `declared`."""
    base = posixpath.dirname(path) if owner is None else owner
    out: set[str] = set()
    if path.endswith(".rs"):
        scan = _scan_of(tree, path)
        for s in scan.kept_strings if narrowed else scan.strings:
            _string_places(path, base, s, out)
        # A declared run-time read is written from the tree's root, not from the source.
        for s in (scan.kept_data if narrowed else scan.data) if declared else ():
            c = _norm(s)
            if c is not None:
                out.add(c)
        if narrowed:
            for name in scan.mods:
                out.update(_mod_places(path, name, None))
    elif narrowed and posixpath.basename(path) == "Cargo.toml":
        text = tree.text(path) or ""
        for s in _manifest_strings(text):
            _string_places(path, base, s, out)
        out -= _target_roots(text, base)
    elif path.endswith(".py"):
        out.update(_join(posixpath.dirname(path), f"{name}.py") for name in _python_imports(tree.text(path) or ""))
    return out


def _target_roots(text: str, d: str) -> set[str]:
    """The roots below its own directory `d` that a manifest gives its tests, examples and benches and nothing
    else: whether a build compiles such a target is its call's to say (`Ask.targets`, `test_free`), not the
    manifest's, so naming one there reads no file. A root elsewhere is in no package's files, and stays named."""
    tables = {f"[{one}]" for one, _ in TARGET_TABLES.values()}
    roots: set[str] = set()
    others: set[str] = set()
    for header, body in _sections(text):
        for s in _manifest_strings(body):
            _string_places(_join(d, "Cargo.toml"), d, s, roots if header in tables else others)
    return {p for p in roots - others if _held(p, {d})}


_PYTHON_IMPORT = re.compile(r"[ \t]*(from|import)[ \t]+(.*)")
_PYTHON_NAME = re.compile(r"[ \t]*([A-Za-z_][A-Za-z0-9_]*)")


def _python_imports(text: str) -> list[str]:
    """The top-level modules the lines of a Python text import, at any depth of it. A line of a
    string that reads as an import is taken as one."""
    out: list[str] = []
    for line in text.split("\n"):
        m = _PYTHON_IMPORT.match(line)
        if m is None or (m.group(1) == "from" and " import" not in m.group(2)):
            continue
        for part in [m.group(2)] if m.group(1) == "from" else m.group(2).split(","):
            name = _PYTHON_NAME.match(part)
            if name is not None:
                out.append(name.group(1))
    return out


# -- what a build compiles of a package it names -------------------------------------------------
#
# A call that names targets (`--lib`, `--test it`, `--bins`) compiles no other target of the
# package it names, and one that names none compiles its subcommand's own set: `cargo test` the
# library, binaries, tests and examples, `cargo build`, `check`, `clippy` and `doc` the
# library and binaries (`Ask.targets`). Of such a package, `test_free` leaves out the files
# below `tests`, `examples` and `benches` that belong to a target no build of it compiles. A
# file a kept file names (a `mod`, a `#[path]`, a string, a declared run-time read) is kept, so
# a test module two targets share stays with the one compiled. Sources outside those directories
# are kept whole: the library and the binaries share them.

#: Each kind of target a package keeps in a directory of that name: the manifest's table of one
#: target of the kind, and the `[package]` key that turns finding them off.
TARGET_TABLES: dict[str, tuple[str, str]] = {
    "tests": ("test", "autotests"),
    "examples": ("example", "autoexamples"),
    "benches": ("bench", "autobenches"),
}
#: Every kind a call may name: the library and the binaries besides those of `TARGET_TABLES`; one
#: target is `<table>:<name>` (`test:it`, `bin:demo`).
TARGET_KINDS = ("lib", "bins", *TARGET_TABLES)


def package_targets(text: str) -> tuple[dict[str, tuple[bool, dict[str, str | None]]], list[str]]:
    """Of a manifest: for each kind of `TARGET_TABLES`, whether cargo finds targets of the kind
    itself and {name: the `path` given, or None} of each target of the kind it declares; and the
    `path` of its `[lib]` and of each `[[bin]]` that gives one."""
    kinds: dict[str, tuple[bool, dict[str, str | None]]] = {k: (True, {}) for k in TARGET_TABLES}
    tables = {f"[{one}]": kind for kind, (one, _) in TARGET_TABLES.items()}
    shared: list[str] = []
    for header, body in _sections(text):
        path = re.search(r'(?m)^\s*path\s*=\s*"([^"]+)"', body)
        if header == "package":
            for kind, (_, flag) in TARGET_TABLES.items():
                m = re.search(rf"(?m)^\s*{flag}\s*=\s*(true|false)\b", body)
                if m:
                    kinds[kind] = (m.group(1) == "true", kinds[kind][1])
        elif header in tables:
            name = re.search(r'(?m)^\s*name\s*=\s*"([^"]+)"', body)
            if name:
                kinds[tables[header]][1][name.group(1)] = path.group(1) if path else None
        elif header in ("lib", "[bin]") and path:
            shared.append(path.group(1))
    return kinds, shared


def _root_places(d: str, path: str) -> tuple[str, ...]:
    """The places a target whose root is `path` (from its package directory `d`) is made of: the
    root, and the directory of a root named `main.rs`; none for a path that leaves the tree."""
    root = _norm(_join(d, path))
    if root is None:
        return ()
    return (root, posixpath.dirname(root)) if posixpath.basename(root) == "main.rs" else (root,)


def _kind_targets(files: list[str], d: str, kind: str, auto: bool,
                  declared: dict[str, str | None]) -> dict[str, tuple[str, ...]]:
    """{name: its places} of each target of `kind` of the package in `d`, whose files are
    `files`: those cargo finds (`<kind>/<name>.rs`, `<kind>/<name>/main.rs`) unless it is told
    not to, and those the manifest declares, at the path it gives or where cargo looks."""
    base = _join(d, kind) + "/"
    found: dict[str, tuple[str, ...]] = {}
    for p in files:
        if not p.startswith(base):
            continue
        rest = p[len(base):].split("/")
        if len(rest) == 1 and rest[0].endswith(".rs"):
            found.setdefault(rest[0][:-3], (p,))
        elif len(rest) == 2 and rest[1] == "main.rs":
            found[rest[0]] = (p, base + rest[0])
    out = dict(found) if auto else {}
    for name, path in declared.items():
        if path is None:
            out[name] = found.get(name, (base + name + ".rs", base + name))
        else:
            out[name] = _root_places(d, path)
    # A target the manifest declares at a root cargo would find is that target under the declared
    # name, not a second one: cargo infers no target at a path a table names.
    named_roots = {out[name][0] for name in declared if out.get(name)}
    return {name: places for name, places in out.items()
            if name in declared or not places or places[0] not in named_roots}


def _test_file_target(files: list[str], d: str, tests: dict[str, tuple[str, ...]], name: str) -> str | None:
    """The test target `wz_test_args <crate> <name>` (scripts/lib/test_target.sh) names of the
    package in `d`, whose files are `files` and whose test targets are `tests`: the target whose
    root is the file `tests/<name>.rs`, else the first, by name, of the directory targets whose
    directory holds `files/<name>.rs`, whatever name the manifest gives them; None when that is no
    target of the package."""
    own = _join(d, "tests") + "/" + name + ".rs"
    if own in files:
        return next((t for t, places in sorted(tests.items()) if places[:1] == (own,)), None)
    for target, places in sorted(tests.items()):
        if any(f"{place}/files/{name}.rs" in files for place in places[1:]):
            return target
    return None


def untargeted(tree, d: str, files: list[str], targets: frozenset[str]) -> set[str]:
    """Of `files`, the files of the package in `d`, those below `tests`, `examples` and
    `benches` that belong to no target of `targets` (`Ask.targets`): a whole directory whose kind
    has no target named, else the places of each target of the kind not named. A place that holds
    a target named, or the library's or a binary's declared root, is never left out. A
    `testfile:<name>` is the test target `_test_file_target` finds, or every test when it finds
    none."""
    kinds, shared = package_targets(tree.text(_join(d, "Cargo.toml")) or "")
    found = {kind: _kind_targets(files, d, kind, auto, declared) for kind, (auto, declared) in kinds.items()}
    resolved: set[str] = set()
    for t in targets:
        if t.startswith("testfile:"):
            target = _test_file_target(files, d, found["tests"], t.split(":", 1)[1])
            resolved.add("tests" if target is None else f"{TARGET_TABLES['tests'][0]}:{target}")
        else:
            resolved.add(t)
    targets = frozenset(resolved)
    keep: set[str] = {p for path in shared for p in _root_places(d, path)}
    for kind, (one, _) in TARGET_TABLES.items():
        for name, places in found[kind].items():
            if kind in targets or f"{one}:{name}" in targets:
                keep.update(places)
    out: set[str] = set()
    for kind, (one, _) in TARGET_TABLES.items():
        if kind in targets:
            continue
        base = _join(d, kind) + "/"
        named = {t.split(":", 1)[1] for t in targets if t.startswith(one + ":")}
        if named:
            drop = {pl for name, places in found[kind].items() if name not in named for pl in places}
            out.update(p for p in files if p.startswith(base) and _held(p, drop))
        else:
            out.update(p for p in files if p.startswith(base))
    return {p for p in out if not _held(p, keep)}


def package_targets_of(tree, d: str) -> tuple[dict[str, dict[str, tuple[str, ...]]], set[str]]:
    """Of the package in `d`: {kind: {name: its places}} of each target kind of `TARGET_TABLES`
    (`_kind_targets`), and the root of every target, those of the library and the binaries a
    manifest gives a `path` too."""
    files = tree.under(d)
    kinds, shared = package_targets(tree.text(_join(d, "Cargo.toml")) or "")
    found = {kind: _kind_targets(files, d, kind, auto, declared) for kind, (auto, declared) in kinds.items()}
    roots = {places[0] for targets in found.values() for places in targets.values() if places}
    roots.update(p for path in shared for p in _root_places(d, path)[:1])
    return found, roots


_MOD_SEGMENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")


def module_of(tree, root: str, path: str) -> tuple[str, ...] | str | None:
    """The module names, from the crate root `root` (whose children are beside it) to the Rust
    source `path`, under which the crate loads it; None when it does not load it, and a reason
    when this reader cannot tell where it does: a source on the way whose modules are not
    `plain_mods`, or a module declared and found in two places or none. Each source on the way
    is plain, so a module it does not declare is one it does not load."""
    if path == root:
        return "it is the crate's root"
    base = posixpath.dirname(root)
    prefix = base + "/" if base else ""
    if not path.startswith(prefix) or not path.endswith(".rs"):
        return None
    names = path[len(prefix):-3].split("/")
    if names[-1] == "mod":
        names.pop()
    if not names or not all(_MOD_SEGMENT.fullmatch(n) for n in names):
        return None
    at = root
    for k, name in enumerate(names):
        scan = _scan_of(tree, at)
        if not scan.plain_mods:
            return f"{at} may load a module elsewhere than its name says"
        if name not in scan.mods and (name, None) not in scan.test_mods:
            return None
        stem = prefix + "/".join(names[:k + 1])
        found = [p for p in (stem + ".rs", stem + "/mod.rs") if p in tree.entries]
        if len(found) != 1:
            return f"{at} declares module {name}, found in {len(found)} places"
        at = found[0]
    return tuple(names) if at == path else None


def test_free(tree, spaces: dict[str, Workspace], builds: dict[str, set[str]],
              paths: set[str], asks: dict[str, dict[str, Ask]] | None = None) -> tuple[set[str], dict[str, str]]:
    """Of `paths`, the inputs of the closure of `builds` ({workspace root: root keys}), what a
    lane reads of a package it builds only as a dependency (see the section above): (the paths
    left out, {path: what it is listed with in place of its blob}). A package that is a root in
    any workspace is read whole but for the targets no build of it compiles (`asks`, each root
    key's `Ask`; a key without one compiles every target), and one whose every build compiles no
    target that links its dev-dependencies (`Ask.dev`) is read as a dependency is, since none
    compiles its test-only code; a file whose deepest package is outside the closure is read
    whole."""
    level: dict[str, int] = {}
    for ws in spaces.values():
        for p in ws.packages.values():
            for d in p.dirs:
                level.setdefault(d, 0)
    for root, keys in builds.items():
        ws = spaces[root]
        held = (asks or {}).get(root, {})
        for k in closure(ws, keys):
            tested = k in keys and (k not in held or held[k].dev)
            for d in ws.packages[k].dirs:
                level[d] = max(level.get(d, 0), 2 if tested else 1)
    owners = {p: _owner(p, level) for p in paths}
    deps: dict[str, list[str]] = {}
    for p in sorted(paths):
        o = owners[p]
        if o is not None and level[o] == 1:
            deps.setdefault(o, []).append(p)
    dropped: set[str] = set()
    for d, files in deps.items():
        test_dirs = tuple(_join(d, t) + "/" for t in TEST_DIRS)
        targets: set[str] = set()
        for p in files:
            if p.startswith(test_dirs):
                dropped.add(p)
            elif p.endswith(".rs"):
                for name, lit in _scan_of(tree, p).test_mods:
                    targets.update(_mod_places(p, name, lit))
        dropped.update(p for p in files if _held(p, targets))
    # A package the lane builds itself compiles the targets its builds name (the section above);
    # one any build names with no target listed compiles every one.
    chosen: dict[str, frozenset[str] | None] = {}
    for root, keys in builds.items():
        held = (asks or {}).get(root, {})
        for k in keys:
            got = held[k].targets if k in held else None
            for d in spaces[root].packages[k].dirs:
                was = chosen.get(d, got)
                chosen[d] = None if was is None or got is None else was | got
    narrowed: dict[str, list[str]] = {}
    for p in sorted(paths):
        o = owners[p]
        if o is not None and level[o] == 2 and chosen.get(o) is not None:
            narrowed.setdefault(o, []).append(p)
    for d, files in narrowed.items():
        dropped |= untargeted(tree, d, files, chosen[d])
    graph_dirs = _graph_dirs(level)
    kept = sorted(p for p in paths if p not in dropped)
    while kept and dropped:
        found: set[str] = set()
        for p in kept:
            o = owners[p]
            places = _places(tree, p, o, o is not None and level[o] == 1)
            found |= places - graph_dirs if posixpath.basename(p) == "Cargo.toml" else places
            # A kept source of a narrowed package loads every module it declares, its tests'
            # included: the build compiles that source's tests.
            if o in narrowed and p.endswith(".rs"):
                scan = _scan_of(tree, p)
                for name in scan.mods:
                    found.update(_mod_places(p, name, None))
                for name, lit in scan.test_mods:
                    found.update(_mod_places(p, name, lit))
        back = {q for q in dropped if _held(q, found)}
        dropped -= back
        kept = sorted(back)
    views: dict[str, str] = {}
    for files in deps.values():
        for p in files:
            if p not in dropped and p.endswith(".rs"):
                free = _scan_of(tree, p).free
                if free is not None:
                    views[p] = TEST_FREE + free
    return dropped, views

def _graph_dirs(packages: Iterable[str]) -> frozenset[str]:
    """The directories of `packages` and those above them. A manifest's string that names one is a member or a path
    dependency: an edge of the graph the lock holds, not a file the build reads."""
    return frozenset("/".join(d.split("/")[:i]) for d in packages for i in range(1, d.count("/") + 2))


def named_reach(tree, spaces: dict[str, Workspace], paths: set[str], views: dict[str, str]
                ) -> tuple[set[str], dict[str, str]]:
    """What the inputs `paths` of a build name outside themselves: every tracked file below a
    place a Rust source's string literal or a manifest's string may name, or a module a Python
    script imports from its own directory (`_raw_places`), and what those files name in turn,
    until nothing new is named. A source `views` lists without its
    test-only items is a dependency's, read for its kept literals and `mod`s. So is a source that
    only a declared run-time read names, which the run reads as text or hands to a build of its
    own, and a source that such a source or a dependency's names: whoever runs their tests builds
    them by a call of its own. Any other source is read for every literal, as a build of its tests
    compiles them. This is how
    `include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../x/", ..))`, an `include_str!` and a
    manifest's `build = ".."` reach a file no package holds. A manifest's string that names a
    package directory is an edge of the graph, not a read. A place inside a submodule is its
    gitlink. (the tracked paths not in `paths`, {gitlink: commit})."""
    level = {d: 0 for ws in spaces.values() for p in ws.packages.values() for d in p.dirs}
    graph_dirs = _graph_dirs(level)
    # One object for the directories every build of a tree asks about: `_named_files` keys by them.
    graph_dirs = _GRAPH_DIRS.take(graph_dirs, lambda: graph_dirs)
    gitlinks = tree.gitlinks()
    submodules = tuple(gitlinks)
    held = set(paths)
    found: set[str] = set()
    links: dict[str, str] = {}
    # Of `found`, the sources no build of this one compiles with their tests; each place followed,
    # and whether so. One named both ways is followed again, its test-only items read then.
    untested: set[str] = set()
    followed: dict[str, bool] = {}
    queue = sorted(paths, reverse=True)
    while queue:
        path = queue.pop()
        manifest = posixpath.basename(path) == "Cargo.toml"
        if not (manifest or path.endswith((".rs", ".py"))):
            continue
        narrowed = path in views or path in untested
        for place, link, at_run in _named_files(tree, path, _owner(path, level), manifest or narrowed, submodules,
                                                graph_dirs if manifest else frozenset()):
            apart = at_run or narrowed
            if place in followed and (apart or not followed[place]):
                continue
            followed[place] = apart
            if link is not None:
                links[link] = gitlinks[link]
                continue
            for named in [place] if place in tree.entries else tree.under(place):
                if named in gitlinks:
                    links[named] = gitlinks[named]
                elif named not in held:
                    held.add(named)
                    found.add(named)
                    queue.append(named)
                    if apart:
                        untested.add(named)
                elif named in untested and not apart:
                    untested.remove(named)
                    queue.append(named)
    return found, links


# -- what a build's features leave out of a package -----------------------------------------------
#
# A module under a `cfg` the build's features do not meet is not compiled, so a change to its file
# moves nothing of that build; and a file that opens with such a `#![cfg]` is compiled to nothing
# but that line. `gated_off` names those files of one package. It errs to keeping: the features it
# is given are those a build may turn on (`feature_sets`), never fewer than it does, so a `cfg` is
# off only where every way to meet it needs a feature no edge of the build asks for; and a file a
# kept source loads by another `mod`, or that any source names, is kept. A `mod` a macro's
# expansion alone spells is not seen, so this is a selection, not a proof.


def _needs_met(needs: Needs, features: frozenset[str]) -> bool:
    return any(features.issuperset(alt) for alt in needs)


def package_sources(spaces: dict[str, Workspace], root: str, keys, paths) -> dict[str, list[str]]:
    """{package: the Rust sources of `paths` it holds, a package below it apart} of the local
    packages `keys` of the workspace `root`."""
    level = {d: 0 for ws in spaces.values() for p in ws.packages.values() for d in p.dirs}
    by_dir = {p.dirs[0]: k for k in keys for p in (spaces[root].packages[k],) if not p.source and len(p.dirs) == 1}
    out: dict[str, list[str]] = {}
    for path in sorted(paths):
        key = by_dir.get(_owner(path, level)) if path.endswith(".rs") else None
        if key is not None:
            out.setdefault(key, []).append(path)
    return out


def cfg_features(tree, files: list[str]) -> frozenset[str]:
    """The features a `cfg` of a module of one of these sources asks for."""
    out: set[str] = set()
    for p in files:
        scan = _scan_of(tree, p)
        for needs in (scan.own_cfg, *(needs for _, needs in scan.mod_cfgs)):
            out.update(f for alt in needs for f in alt)
    return frozenset(out)


def target_roots(tree, d: str) -> frozenset[str]:
    """The root of every target of the package in `d`: those `package_targets_of` finds, and the library's, the
    binaries' and the build script's where cargo looks for them or the manifest says."""
    _, roots = package_targets_of(tree, d)
    text = tree.text(_join(d, "Cargo.toml")) or ""
    for header, body in _sections(text):
        m = re.search(r'(?m)^\s*build\s*=\s*"([^"]+)"', body) if header == "package" else None
        if m:
            roots.update(_root_places(d, m.group(1))[:1])
    base = _join(d, "src") + "/"
    own = re.compile(re.escape(_join(d, "")) + r"(build|src/(lib|main|bin/[^/]+|bin/[^/]+/main))\.rs")
    roots.update(p for p in (_join(d, "build.rs"), *tree.under(base[:-1])) if own.fullmatch(p) and p in tree.entries)
    return frozenset(roots)


def gated_off(tree, files: list[str], features: frozenset[str], named: set[str] | frozenset[str],
              roots: frozenset[str] | None = None) -> set[str]:
    """Of `files`, the Rust sources of one package a build reads, those it does not compile when
    its features are among `features` (the section above), but the ones in `named`.

    With `roots`, the targets' (`target_roots`), those the compiler opens none of. That is fewer: a `#![cfg]` is read in
    the file that holds it, so the root of a target and a module that a compiled source loads are opened whatever
    they ask; what such a file loads is not."""
    held = set(files)
    scans = {p: _scan_of(tree, p) for p in files}
    closed = {p for p in files if not _needs_met(scans[p].own_cfg, features)}
    off = set(closed) if roots is None else set()
    for p in files:
        for name, needs in scans[p].mod_cfgs:
            if _needs_met(needs, features):
                continue
            # Beside the source or in the directory named after it: where its file is found. In
            # both, or in neither, nothing says which it loads.
            stems = [s for s in dict.fromkeys((_join(posixpath.dirname(p), name), f"{p[:-3]}/{name}"))
                     if f"{s}.rs" in held or f"{s}/mod.rs" in held]
            if len(stems) == 1:
                off.update(q for q in files if q == stems[0] + ".rs" or q.startswith(stems[0] + "/"))
    off.difference_update(set(named) | (roots or set()))
    work = [p for p in files if p not in off and (roots is None or p not in closed)]
    while work:
        p = work.pop()
        for name, needs in scans[p].mod_cfgs:
            if not _needs_met(needs, features):
                continue
            for base in (posixpath.dirname(p), p[:-3]):
                stem = _join(base, name)
                for q in (f"{stem}.rs", f"{stem}/mod.rs"):
                    if q in off and (roots is not None or q not in closed):
                        off.discard(q)
                        if q not in closed:
                            work.append(q)
    return off


def named_sources(tree, spaces: dict[str, Workspace], paths, views: dict[str, str]) -> set[str]:
    """The Rust sources the Rust sources `paths` of a build name: each a string literal's path
    ends at, and each below a run-time read one declares (`views` as in `named_reach`)."""
    level = {d: 0 for ws in spaces.values() for p in ws.packages.values() for d in p.dirs}
    places: set[str] = set()
    out: set[str] = set()
    for path in paths:
        if not path.endswith(".rs"):
            continue
        scan = _scan_of(tree, path)
        owner = _owner(path, level)
        for s in scan.kept_strings if path in views else scan.strings:
            if s.endswith(".rs"):
                _string_places(path, posixpath.dirname(path) if owner is None else owner, s, places)
        for s in scan.kept_data if path in views else scan.data:
            c = _norm(s)
            if c is not None:
                out.update([c] if c in tree.entries else tree.under(c))
    out.update(p for p in places if p in tree.entries)
    return {p for p in out if p.endswith(".rs")}


def reads_alike(old, new, path: str, viewed: bool) -> bool:
    """Whether `test_free` reads the Rust source `path` of two trees that are commits, with the
    same paths and graph, alike: it reads a source only through its scan, and of `free` only
    whether there is one, but for a source it lists with a view (`viewed`, at `old`), whose view
    is `free` itself."""
    was, now = _scan_of(old, path), _scan_of(new, path)
    if was._replace(free=None) != now._replace(free=None):
        return False
    return was.free == now.free if viewed else (was.free is None) == (now.free is None)


def owners_in(spaces: dict[str, Workspace]) -> Callable[[str], list[tuple[str, str]]]:
    """What gives the local packages a tracked path belongs to: the deepest package directory holding
    it, in every workspace that has that package; a path in a submodule belongs to the packages there.
    The directories are listed once, for as many paths as are asked."""
    homes: list[dict[str, list[tuple[str, str]]]] = []
    for root, ws in spaces.items():
        held: dict[str, list[tuple[str, str]]] = {}
        for k, p in ws.packages.items():
            for d in {*p.dirs, *p.gitlinks}:
                held.setdefault(d, []).append((root, k))
        homes.append(held)

    def owners(path: str) -> list[tuple[str, str]]:
        out: list[tuple[str, str]] = []
        for held in homes:
            at = path
            while at and at not in held:
                at = at.rpartition("/")[0]
            out += held.get(at, ())
        return sorted(out)

    return owners


def resolve(spaces: dict[str, Workspace], spec: str) -> list[tuple[str, str]]:
    """The (workspace, key) pairs a package spec names: "<ws>:*" every member of <ws>, "<ws>:<name>"
    the local package of that name there, "<name>" the package where it is a member (in every such
    workspace), or else every workspace where it is local. <ws> is the workspace's root directory,
    "." the tree's root. Empty when nothing matches."""
    ws_name, name = (spec.split(":", 1) if ":" in spec else (None, spec))
    if ws_name is not None:
        ws_name = "" if ws_name == "." else ws_name
        ws = spaces.get(ws_name)
        if ws is None:
            return []
        if name == "*":
            return [(ws_name, k) for k in ws.members]
        return [(ws_name, k) for k in ws.find(name) if not ws.packages[k].source]
    local = [(r, k) for r, ws in spaces.items() for k in ws.find(name) if not ws.packages[k].source]
    members = [(r, k) for r, k in local if spaces[r].packages[k].member]
    return sorted(members or local)


def product_package(spaces: dict[str, Workspace], name: str) -> list[tuple[str, str]]:
    """The (workspace, key) pairs of the local package `name` of wz's own workspace: the one at the
    tree's root, or `crates/` in a tree from before it was rooted there, which a plan still reads as
    the base of a branch."""
    return resolve(spaces, f"{'.' if '' in spaces else 'crates'}:{name}")


# -- the selftest and the check ------------------------------------------------------------------

#: A small workspace in which every rule has a case. `app` depends on `core` and dev-depends on
#: `support`; `core` depends on a registry crate and a crate in the submodule `vendor/sub`, and
#: dev-depends on `leaf`; `leaf` depends on another registry crate. `tool` is a second
#: workspace with its own lock that path-depends on `core`.
FIXTURE: dict[str, str] = {
    "crates/Cargo.toml": '[workspace]\nresolver = "2"\nmembers = [\n    # the members\n    "app", "core",\n    "leaf",\n    "support",\n]\n',
    "crates/app/Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\n\n[dependencies]\ncore = { path = "../core" }\n\n[dev-dependencies]\nsupport = { path = "../support" }\n',
    "crates/app/src/main.rs": "fn main() {}\n",
    "crates/core/Cargo.toml": '[package]\nname = "core"\nversion = "0.1.0"\n\n[dependencies]\nregdep = "1"\nsubcrate = { path = "../../vendor/sub/subcrate" }\n\n[target.\'cfg(unix)\'.dev-dependencies]\nleaf = { path = "../leaf" }\n',
    "crates/core/src/lib.rs": "pub fn f() {}\n",
    "crates/leaf/Cargo.toml": '[package]\nname = "leaf"\nversion = "0.1.0"\n\n[dependencies]\nother = "2"\n',
    "crates/leaf/src/lib.rs": "pub fn g() {}\n",
    "crates/support/Cargo.toml": '[package]\nname = "support"\nversion = "0.1.0"\n',
    "crates/support/src/lib.rs": "pub fn h() {}\n",
    "crates/Cargo.lock": (
        "version = 3\n\n"
        '[[package]]\nname = "app"\nversion = "0.1.0"\ndependencies = [\n "core",\n "support",\n]\n\n'
        '[[package]]\nname = "core"\nversion = "0.1.0"\ndependencies = [\n "leaf",\n "regdep",\n "subcrate",\n]\n\n'
        '[[package]]\nname = "leaf"\nversion = "0.1.0"\ndependencies = [\n "other",\n]\n\n'
        '[[package]]\nname = "other"\nversion = "2.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "aa"\n\n'
        '[[package]]\nname = "regdep"\nversion = "1.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "bb"\n\n'
        '[[package]]\nname = "subcrate"\nversion = "0.1.0"\n\n'
        '[[package]]\nname = "support"\nversion = "0.1.0"\n'
    ),
    "tool/Cargo.toml": '[package]\nname = "tool"\nversion = "0.1.0"\n\n[dependencies]\ncore = { path = "../crates/core" }\n',
    "tool/src/main.rs": "fn main() {}\n",
    "tool/Cargo.lock": (
        "version = 3\n\n"
        '[[package]]\nname = "core"\nversion = "0.1.0"\ndependencies = [\n "leaf",\n "regdep",\n "subcrate",\n]\n\n'
        '[[package]]\nname = "leaf"\nversion = "0.1.0"\ndependencies = [\n "other",\n]\n\n'
        '[[package]]\nname = "other"\nversion = "2.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "aa"\n\n'
        '[[package]]\nname = "regdep"\nversion = "1.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "bb"\n\n'
        '[[package]]\nname = "subcrate"\nversion = "0.1.0"\n\n'
        '[[package]]\nname = "tool"\nversion = "0.1.0"\ndependencies = [\n "core",\n]\n'
    ),
    "rust-toolchain.toml": '[toolchain]\nchannel = "1.0.0"\n',
    ".cargo/config.toml": "[build]\n",
    "README.md": "fixture\n",
}
FIXTURE_LINKS = {"vendor/sub": "1" * 40}

#: A workspace whose packages are reached through features (`feature_closure`).
FEATURE_FIXTURE: dict[str, str] = {
    "feat/Cargo.toml": '[workspace]\nmembers = ["top", "mid", "deep", "never", "weak", "imp"]\n\n'
                       '[workspace.dependencies]\ndeep = { path = "deep", default-features = false }\n',
    "feat/top/Cargo.toml": ('[package]\nname = "top"\nversion = "0.1.0"\ndescription = """\nA top.\n"""\n\n'
                            '[dependencies]\nmid = { path = "../mid", features = ["x"] }\n'
                            "opt = { path = '../never', optional = true, package = \"never\" }\n\n"
                            '[features]\ndefault = []\nextra = ["dep:opt"]\n'),
    "feat/mid/Cargo.toml": ('[package]\nname = "mid"\nversion = "0.1.0"\n\n'
                            '[dependencies]\ndeep = { workspace = true, optional = true }\n'
                            'weak = { path = "../weak", optional = true }\n'
                            'imp = { path = "../imp", optional = true }\n\n'
                            '[dev-dependencies.never]\npath = "../never"\n\n'
                            '[features]\nx = ["dep:deep", "deep/d"]\nw = ["weak?/z", "dep:weak2"]\n'
                            'v = ["weak?/z"]\n'),
    "feat/deep/Cargo.toml": '[package]\nname = "deep"\nversion = "0.1.0"\n\n[features]\nd = []\n',
    "feat/never/Cargo.toml": '[package]\nname = "never"\nversion = "0.1.0"\n',
    "feat/weak/Cargo.toml": '[package]\nname = "weak"\nversion = "0.1.0"\n\n[features]\nz = []\n',
    "feat/imp/Cargo.toml": '[package]\nname = "imp"\nversion = "0.1.0"\n',
    "feat/Cargo.lock": (
        "version = 3\n\n"
        '[[package]]\nname = "deep"\nversion = "0.1.0"\n\n'
        '[[package]]\nname = "imp"\nversion = "0.1.0"\n\n'
        '[[package]]\nname = "mid"\nversion = "0.1.0"\ndependencies = [\n "deep",\n "imp",\n "never",\n "weak",\n]\n\n'
        '[[package]]\nname = "never"\nversion = "0.1.0"\n\n'
        '[[package]]\nname = "top"\nversion = "0.1.0"\ndependencies = [\n "mid",\n "never",\n]\n\n'
        '[[package]]\nname = "weak"\nversion = "0.1.0"\n'
    ),
}


def selftest() -> int:
    global SCAN_STORE, SPACES_STORE
    # The selftest's blobs are its own; it keeps no scan of them beyond the process but where a
    # case says so.
    SCAN_STORE = SPACES_STORE = None
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"lane_graph selftest: {name} FAILED {detail}")
        cases += 1

    # Red if a manifest, a lock, a pin or a cargo configuration is read for its presence alone, or
    # a path that only decides target discovery for what it holds.
    held = ["crates/Cargo.toml", "crates/Cargo.lock", "rust-toolchain.toml", "crates/.cargo/config.toml",
            "crates/core/src/lib.rs", "crates/core/tests/t.rs", "crates/core/build.rs"]
    expect("graph_file reads manifests, locks, pins and cargo configurations",
           [graph_file(p) for p in held] == [True, True, True, True, False, False, False],
           [graph_file(p) for p in held])

    tree = MemoryTree(FIXTURE, FIXTURE_LINKS)
    spaces = workspaces(tree)
    expect("every lock beside a manifest is a workspace", sorted(spaces) == ["crates", "tool"], sorted(spaces))
    with tempfile.TemporaryDirectory(prefix="wz-lane-graph-spaces-") as kept:
        SPACES_STORE = Path(kept)
        _SPACES.clear()
        _SPACES_BY_CONTENT.clear()
        made = _read(tree)
        _SPACES.clear()
        _SPACES_BY_CONTENT.clear()
        back = _read(tree)
        # Red if the store loses a field of a workspace, or a reading is not read back from it.
        expect("a reading of the graph is stored and read back as made",
               back == made and back is not made and back[0] == spaces, (back, made))
        SPACES_STORE = None
    ws = spaces["crates"]
    names = lambda keys: sorted(ws.packages[k].name for k in keys)  # noqa: E731
    app = ws.find("app")
    # Red if the root's dev edge is dropped (`closure` stops adding the roots' edges whole).
    expect("a root's dev dependency is in its closure", "support" in names(closure(ws, app)), names(closure(ws, app)))
    # Red if `closure` follows a reached package's dev-only edges (`- ws.dev_only[k]`).
    expect("a dependency's dev dependency is not", "leaf" not in names(closure(ws, app)) and "other" not in names(closure(ws, app)), names(closure(ws, app)))
    expect("normal edges are transitive into the registry and a submodule",
           {"core", "regdep", "subcrate"} <= set(names(closure(ws, app))), names(closure(ws, app)))
    # Red if a target-specific dev table is read as normal (`_dep_kind`'s target prefix).
    expect("a target's dev table is dev", ws.dev_only[ws.find("core")[0]] == frozenset(ws.find("leaf")), ws.dev_only)
    expect("a registry package is no member", not ws.packages[ws.find("regdep")[0]].member)
    sub = ws.packages[ws.find("subcrate")[0]]
    expect("a package in a submodule is its gitlink", sub.gitlinks == ("vendor/sub",) and sub.dirs == (), sub)
    rev_core = names(reverse_closure(ws, ws.find("core")))
    expect("a change to core reaches app", rev_core == ["app", "core"], rev_core)
    # Red if dev dependents are followed transitively in `reverse_closure`.
    rev_support = names(reverse_closure(ws, ws.find("support")))
    expect("a dev dependent is reached one step", rev_support == ["app", "support"], rev_support)
    rev_leaf = names(reverse_closure(ws, ws.find("leaf")))
    expect("a dev edge does not carry a change past its dependent", rev_leaf == ["core", "leaf"], rev_leaf)
    expect("a leaf no one depends on stays alone", names(reverse_closure(ws, app)) == ["app"])
    paths, links, lock = inputs(tree, ws, app)
    # Red if a build that compiles no target linking dev-dependencies still builds them, or a test
    # build stops (`Ask.dev` in `feature_closure`, `merge_asks`).
    plain_ask = Ask(frozenset(), True, frozenset({"lib", "bins"}), False)
    tested_ask = Ask(frozenset(), True, frozenset({"lib"}), True)
    plain = names(feature_closure(tree, ws, {app[0]: plain_ask}))
    tested = names(feature_closure(tree, ws, {app[0]: tested_ask}))
    expect("a build that links no dev-dependency builds none", "support" not in plain and "core" in plain, plain)
    expect("a test build builds its dev-dependencies", "support" in tested, tested)
    expect("two builds of which one links them link them", merge_asks(plain_ask, tested_ask).dev
           and not merge_asks(plain_ask, plain_ask).dev)
    expect("the closure's files are inputs", "crates/core/src/lib.rs" in paths and "crates/support/src/lib.rs" in paths, sorted(paths))
    expect("a file outside the closure is not", "crates/leaf/src/lib.rs" not in paths and "README.md" not in paths)
    expect("the workspace's own files are inputs", {"crates/Cargo.toml", "rust-toolchain.toml", ".cargo/config.toml"} <= paths)
    # Red if a member's manifest outside the closure is read again (`workspace_files` holding
    # every member's): its edit would move every lane of the workspace.
    expect("a member's manifest outside the closure is not", "crates/leaf/Cargo.toml" not in paths, sorted(paths))
    expect("the submodule pin is an input", links == {"vendor/sub": "1" * 40}, links)
    # Red if the lock is hashed whole instead of projected onto the closure.
    expect("the lock is projected onto the closure", any(e.startswith("regdep 1.0.0") for e in lock) and not any(e.startswith("other ") for e in lock), lock)
    owners = owners_in(spaces)
    expect("a path belongs to its package in each workspace", owners("crates/core/src/lib.rs") == [("crates", ws.find("core")[0]), ("tool", spaces["tool"].find("core")[0])], owners("crates/core/src/lib.rs"))
    # Red if a directory whose name only begins as a package's does is taken for it.
    expect("a path beside a package's directory is not the package's", owners("crates/core-more/src/lib.rs") == owners("crates/none.rs"), owners("crates/core-more/src/lib.rs"))
    expect("a package spec resolves where it is a member", resolve(spaces, "core") == [("crates", ws.find("core")[0])], resolve(spaces, "core"))
    expect("<ws>:* is every member", sorted(ws.packages[k].name for _, k in resolve(spaces, "crates:*")) == ["app", "core", "leaf", "support"])
    expect("no fixture workspace is broken", broken(tree) == {}, broken(tree))
    graph_paths, graph_links = manifest_inputs(tree)
    # Red if `manifest_inputs` drops a workspace's manifest or lock, the pins, or the files
    # that decide a target.
    expect("a graph read reads every manifest, lock, pin and config, and what decides a target",
           {"crates/Cargo.toml", "crates/Cargo.lock", "crates/core/Cargo.toml", "tool/Cargo.toml",
            "tool/Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "crates/app/src/main.rs",
            "crates/core/src/lib.rs", "tool/src/main.rs"} <= graph_paths
           and graph_links == {"vendor/sub": "1" * 40}, sorted(graph_paths))
    expect("and no other file", "README.md" not in graph_paths, sorted(graph_paths))
    # What cargo touches of the packages it loads, built or not. Red if a package's manifest, a root
    # it looks for, the manifest above a workspace of its own, or the list of a directory of targets
    # is left out, if a path the tree lacks is named, or if a source no manifest reading opens is.
    with_targets = MemoryTree({**FIXTURE, "Cargo.toml": "[workspace]\n", "crates/leaf/tests/t.rs": "",
                               "crates/leaf/tests/big/main.rs": "", "crates/leaf/tests/big/part.rs": ""}, FIXTURE_LINKS)
    touched = loaded(with_targets, workspaces(with_targets)["crates"])
    expect("a load reads every local package's manifest, and what decides its targets it only looks at",
           {"Cargo.toml", "crates/Cargo.toml", "crates/Cargo.lock", "crates/leaf/Cargo.toml"} <= touched.read
           and all(posixpath.basename(p) in ("Cargo.toml", "Cargo.lock") for p in touched.read)
           and touched.read <= set(with_targets.entries)
           and {"crates/leaf", "crates/leaf/src", "crates/leaf/tests", "crates/leaf/tests/big", "crates/app/src"} <= touched.looked
           and not {"", "crates", "tool", "tool/src"} & touched.looked and touched.listed == set(), touched)
    # A package a manifest names by a path is read though the lock holds no such package, and so is one it names in
    # turn, each with what decides its targets, and what lies in a submodule is read as its commit, locked or not. Red
    # if one is left out: a run in a copy that lacks it is no verdict; or if a submodule no manifest names is taken.
    named = MemoryTree({**FIXTURE, "crates/leaf/Cargo.toml": FIXTURE["crates/leaf/Cargo.toml"]
                        + 'extra = { path = "../../extra/more", optional = true }\nheld = { path = "../../vendor/held/in", optional = true }\n',
                        "extra/more/Cargo.toml": '[package]\nname = "extra"\n\n[dependencies]\ndeep = { path = "../deep" }\n',
                        "extra/deep/Cargo.toml": '[package]\nname = "deep"\n\n[dev-dependencies]\nmore = { path = "../more" }\n',
                        "extra/deep/src/lib.rs": "", "extra/apart/Cargo.toml": '[package]\nname = "apart"\n'}, {**FIXTURE_LINKS, "vendor/held": "2" * 40, "vendor/apart": "3" * 40})
    touched = loaded(named, workspaces(named)["crates"])
    expect("a load follows the paths of each manifest it reads",
           {"extra/more/Cargo.toml", "extra/deep/Cargo.toml"} <= touched.read
           and {"extra/more", "extra/deep", "extra/deep/src"} <= touched.looked
           and "extra/apart/Cargo.toml" not in touched.read and "extra/deep/src/lib.rs" not in touched.read
           and touched.links == {"vendor/sub", "vendor/held"}, touched)
    # A build that runs a build script it has not run yet touches more of that package. Red if one
    # with a script is not looked at whole with every directory above it listed and
    # `.gitmodules` read, if one the build does not compile is, if `build = false` is read as a
    # script, or if a package in a submodule, whose manifest the tree lacks, is read as none. Red too
    # if a file that is only looked at is read: an edit of it would be another build of all above it.
    scripted_tree = MemoryTree({**FIXTURE, "crates/core/build.rs": "fn main() {}\n", ".gitmodules": "",
                                "crates/leaf/build.rs": "fn main() {}\n", "crates/leaf/src/more.rs": "",
                                "crates/core/src/deep/more.rs": "", "crates/leaf/src/deep/more.rs": "",
                                "crates/support/Cargo.toml": FIXTURE["crates/support/Cargo.toml"] + "build = false\n",
                                "crates/support/build.rs": "fn main() {}\n"}, FIXTURE_LINKS)
    sws = workspaces(scripted_tree)["crates"]
    core_key, leaf_key, support_key, sub_key = (sws.find(n)[0] for n in ("core", "leaf", "support", "subcrate"))
    touched = loaded(scripted_tree, sws, [lock_entry(sws.packages[core_key])])
    expect("a built package with a build script is looked at whole, and listed from the root down",
           ".gitmodules" in touched.read and {"", "crates"} <= touched.listed
           and {"crates/core", "crates/core/src", "crates/core/src/deep"} <= touched.looked
           and "crates/leaf/src/deep" not in touched.looked
           and not {"crates/core/build.rs", "crates/core/src/lib.rs"} & touched.read, touched)
    expect("whether a package runs a build script is its manifest's and its build.rs's",
           runs_build_script(scripted_tree, sws.packages[core_key])
           and not runs_build_script(scripted_tree, sws.packages[support_key])
           and runs_build_script(scripted_tree, sws.packages[sub_key])
           and not runs_build_script(with_targets, workspaces(with_targets)["crates"].packages[core_key]))
    touched = loaded(scripted_tree, sws, [lock_entry(sws.packages[sub_key])])
    expect("a package in a submodule lists the directories above it and reads .gitmodules",
           ".gitmodules" in touched.read and {"", "vendor"} <= touched.listed
           and "crates/core/src/deep" not in touched.looked, touched)
    touched = loaded(scripted_tree, sws)
    expect("a build that names no package looks at none whole",
           ".gitmodules" not in touched.read and "" not in touched.listed
           and "crates/core/src/deep" not in touched.looked, touched)
    bad_tree = MemoryTree({**FIXTURE, "tool/Cargo.lock": FIXTURE["tool/Cargo.lock"] + '\n[[package]]\nname = "ghost"\nversion = "0.1.0"\ndependencies = [\n "nowhere",\n]\n'}, FIXTURE_LINKS)
    # Red if a workspace that does not read is dropped silently or fails the others.
    expect("a lock whose dependency names no package of it breaks its own workspace only",
           sorted(workspaces(bad_tree)) == ["crates"] and "tool" in broken(bad_tree), broken(bad_tree))
    expect("an unknown package resolves to nothing", resolve(spaces, "nope") == [] and resolve(spaces, "nows:app") == [])
    # A pinning repository's workspace carried without its wz (`pinning_layout.py`): its library
    # reaches `core` through `../wz/crates/core`, which cargo reads with this tree at `pin/wz`.
    pinned = {
        "pin/Cargo.toml": '[workspace]\nmembers = ["library"]\nexclude = ["wz"]\nresolver = "2"\n',
        "pin/library/Cargo.toml": '[package]\nname = "pinned"\nversion = "0.1.0"\n\n[dependencies]\ncore = { path = "../wz/crates/core" }\n',
        "pin/library/src/lib.rs": "\n",
        "pin/Cargo.lock": FIXTURE["tool/Cargo.lock"].replace('name = "tool"', 'name = "pinned"'),
    }
    pin_tree = MemoryTree({**FIXTURE, **pinned}, FIXTURE_LINKS)
    pin = workspaces(pin_tree).get("pin")
    # Red if a path under the workspace's wz is read as a path of the tree (`_laid_out`): no
    # manifest lies there, and the workspace breaks on its first local package.
    expect("a workspace carried without its wz reads wz's packages where this tree holds them",
           pin is not None and [pin.packages[k].dirs for k in pin.find("core")] == [("crates/core",)]
           and [pin.packages[k].gitlinks for k in pin.find("subcrate")] == [("vendor/sub",)]
           and [pin.packages[k].member for k in pin.find("pinned")] == [True], broken(pin_tree))
    # Red if a workspace that does not exclude wz is laid out too: cargo reads its paths in place.
    in_place = MemoryTree({**FIXTURE, **pinned, "pin/Cargo.toml": '[workspace]\nmembers = ["library"]\n'}, FIXTURE_LINKS)
    expect("a workspace that does not exclude wz reads its paths where they are",
           "pin" in broken(in_place) and "core" in broken(in_place)["pin"], broken(in_place))
    # Red if a workspace that carries its wz is laid out over it (`_wz_laid_out`).
    carried = MemoryTree({**FIXTURE, **pinned, "pin/wz/crates/core/Cargo.toml": FIXTURE["crates/core/Cargo.toml"]
                          .replace("../../vendor", "../../../../vendor").replace("../leaf", "../../../../crates/leaf")},
                         FIXTURE_LINKS)
    held_core = workspaces(carried).get("pin")
    expect("a workspace that carries its wz reads the one it carries",
           held_core is not None and [held_core.packages[k].dirs for k in held_core.find("core")] == [("pin/wz/crates/core",)],
           broken(carried))
    # A workspace at the root of the tree patches a crate with a copy in a directory it excludes:
    # cargo makes the copy no member. Red if `exclude` is not read (`_excluded`), which leaves the
    # copy inside the root and a member like the crates.
    rooted = {
        "Cargo.toml": ('[workspace]\nmembers = ["crates/a"]\nexclude = [\n    "third", # copies\n]\n\n'
                       '[patch.crates-io]\nx = { path = "third/x" }\n'),
        "Cargo.lock": ('version = 3\n\n[[package]]\nname = "a"\nversion = "0.1.0"\ndependencies = [\n "x",\n]\n\n'
                       '[[package]]\nname = "x"\nversion = "1.0.0"\n'),
        "crates/a/Cargo.toml": '[package]\nname = "a"\nversion = "0.1.0"\n\n[dependencies]\nx = "1"\n',
        "crates/a/src/lib.rs": "\n",
        "third/x/Cargo.toml": '[package]\nname = "x"\nversion = "1.0.0"\n',
        "third/x/src/lib.rs": "\n",
    }
    root_ws = workspaces(MemoryTree(rooted, {})).get("")
    expect("a root workspace's excluded patch copy is reached and is no member",
           root_ws is not None and root_ws.members == tuple(root_ws.find("a"))
           and [root_ws.packages[k].dirs for k in root_ws.find("x")] == [("third/x",)],
           root_ws)
    # Red if a spec cannot name the workspace at the tree's root, which leaves every lane that
    # declares its packages there opaque, or if a tree whose workspace is in crates/ has no product.
    root_spaces = workspaces(MemoryTree(rooted, {}))
    at_root = [("", root_spaces[""].find("a")[0])]
    expect("a spec of . names the workspace at the tree's root", resolve(root_spaces, ".:*") == at_root
           and resolve(root_spaces, ".:a") == at_root and resolve(root_spaces, ".:gone") == [], resolve(root_spaces, ".:*"))
    expect("a tree with no root workspace has none at .", resolve(spaces, ".:*") == [], resolve(spaces, ".:*"))
    expect("the product's package is the root workspace's, or that of crates/ where the root has none",
           product_package(root_spaces, "a") == at_root
           and product_package(spaces, "core") == [("crates", ws.find("core")[0])]
           and product_package(spaces, "tool") == [], product_package(spaces, "core"))
    unexcluded = workspaces(MemoryTree({**rooted, "Cargo.toml": rooted["Cargo.toml"].replace(
        'exclude = [\n    "third", # copies\n]\n', "")}, {})).get("")
    expect("without the exclude the copy under the root is a member",
           unexcluded is not None and sorted(unexcluded.packages[k].name for k in unexcluded.members) == ["a", "x"],
           unexcluded)

    ftree = MemoryTree(FEATURE_FIXTURE)
    fws = workspaces(ftree)["feat"]
    top = fws.find("top")[0]

    def built(features, default=True) -> list[str]:
        return sorted(fws.packages[k].name for k in feature_closure(ftree, fws, {top: Ask(features, default)}))
    # Red if an optional dependency no feature turns on is built (the lock's closure), or one a
    # dependency's own features turn on is not.
    expect("the default set builds what a dependency's features turn on and no other optional one",
           built(frozenset()) == ["deep", "mid", "top"], built(frozenset()))
    expect("a feature that turns on a renamed optional dependency builds it",
           built(frozenset({"extra"})) == ["deep", "mid", "never", "top"], built(frozenset({"extra"})))
    expect("every feature builds every optional dependency of the package asked",
           built(None) == ["deep", "mid", "never", "top"], built(None))
    # Red if `x?/f` turns on x.
    expect("a weak feature of a dependency no one turns on builds nothing",
           built(frozenset({"mid/v"})) == ["deep", "mid", "top"], built(frozenset({"mid/v"})))
    expect("an optional dependency's implicit feature builds it",
           built(frozenset({"mid/imp"})) == ["deep", "imp", "mid", "top"], built(frozenset({"mid/imp"})))
    # Red if a feature this reader does not find narrows anything: `w` names a dependency
    # mid does not have, so mid is built whole.
    expect("a feature that names no dependency builds the package with everything but its dev edges",
           built(frozenset({"mid/w"})) == ["deep", "imp", "mid", "top", "weak"], built(frozenset({"mid/w"})))
    expect("a feature the package does not have builds it with everything",
           "never" in built(frozenset({"nope"})), built(frozenset({"nope"})))
    def turned_on(features) -> dict[str, frozenset[str] | None]:
        sets = feature_sets(ftree, fws, {top: Ask(features, True)})
        return {fws.packages[k].name: on for k, on in sets.items()}
    # Red if a feature the build turns on is missed (a module it compiles would be left out of
    # its key), or a package whose features are not read is said to have none.
    expect("the features a build turns on of a package hold what those turn on",
           {"default", "mid/v"} <= turned_on(frozenset({"mid/v"}))["top"] and "v" in turned_on(frozenset({"mid/v"}))["mid"],
           turned_on(frozenset({"mid/v"})))
    expect("a package asked for every feature has no set", turned_on(None)["top"] is None, turned_on(None))
    expect("nor has one whose features this reader does not read", turned_on(frozenset({"nope"}))["top"] is None,
           turned_on(frozenset({"nope"})))

    def of_a_workspace(features) -> dict[str, frozenset[str] | None]:
        sets = feature_sets(ftree, fws, {k: Ask(features, True) for k in fws.members})
        return {fws.packages[k].name: on for k, on in sets.items()}
    # Red if `--workspace --features weak/z` asks every member for a dependency `weak` it does not
    # have, which builds each whole and leaves it no set, or does not ask the member for the feature.
    plain, asked_one = of_a_workspace(frozenset()), of_a_workspace(frozenset({"weak/z"}))
    expect("a member's feature asked of a whole workspace is that member's alone",
           {n for n in plain if plain[n] != asked_one[n]} == {"weak", "mid"} and "z" in (asked_one["weak"] or ())
           and None not in asked_one.values(), asked_one)
    model = feature_model(FEATURE_FIXTURE["feat/mid/Cargo.toml"], FEATURE_FIXTURE["feat/Cargo.toml"])
    read_models = [0]

    def counted_model(text: str, workspace_text: str) -> FeatureModel | None:
        read_models[0] += 1
        return unread_model(text, workspace_text)

    unread_model, globals()["_read_feature_model"] = _read_feature_model, counted_model
    try:
        _MODELS.clear()
        many_models = [f'[package]\nname = "p{i}"\n[features]\n' + "".join(f"f{j} = []\n" for j in range(150))
                       for i in range(700)]
        for text in many_models * 2:
            feature_model(text, "")
    finally:
        globals()["_read_feature_model"] = unread_model
        _MODELS.clear()
    # Red if the manifests of a build of every workspace (700 here, 20 MB of models) push each other
    # out: each leg of the next one reads them all again.
    expect("the manifests of a build of every workspace are read once", read_models == [700], read_models)
    deep_dep = next(d for d in model.deps if d.name == "deep")
    expect("a dependency the workspace declares takes its default-features from there",
           deep_dep.optional and not deep_dep.default, deep_dep)
    expect("a dependency table of its own is read", any(d.name == "never" and d.kind == "dev" for d in model.deps),
           model.deps)
    paths, _, lock = inputs(ftree, fws, [top], {top: Ask(frozenset(), True)})
    expect("a build's inputs leave out the optional dependency it does not turn on",
           "feat/never/Cargo.toml" not in paths and "feat/deep/Cargo.toml" in paths
           and not any(e.startswith("never ") for e in lock), (sorted(paths), lock))
    broken_top = FEATURE_FIXTURE["feat/top/Cargo.toml"] + "bad = { path = \n"
    btree = MemoryTree({**FEATURE_FIXTURE, "feat/top/Cargo.toml": broken_top})
    bws = workspaces(btree)["feat"]
    got = sorted(bws.packages[k].name for k in feature_closure(btree, bws, {top: Ask(frozenset(), True)}))
    expect("a manifest this reader cannot read builds its package with everything",
           got == sorted(bws.packages[k].name for k in closure(bws, [top])), got)
    for text, want in (('a = "x"\nb.c = [\n  "1", # c\n  "2",\n]\n[t]\nd = { e = true, f = [\'g\'] }\n',
                        {"a": "x", "b": {"c": ["1", "2"]}, "t": {"d": {"e": True, "f": ["g"]}}}),
                       ("[[bin]]\nname = 'a'\n[[bin]]\nname = 'b'\n", {"bin": [{"name": "a"}, {"name": "b"}]}),
                       ("[a.b]\nc = 1\n[a]\nd = 2\n", {"a": {"b": {"c": "1"}, "d": "2"}}),
                       ("[[t]]\n[t.u]\nc = 1\n[[t]]\n[t.u]\nc = 2\n", {"t": [{"u": {"c": "1"}}, {"u": {"c": "2"}}]}),
                       ('s = """\nl1\nl2"""\nn = 1979-05-27\n', {"s": "l1\nl2", "n": "1979-05-27"})):
        expect(f"read_toml reads {text!r}", read_toml(text) == want, read_toml(text))
    for text in ('a = { b = 1\n', 'a = "x\n', "a = 1 2\n", 'a = "\\q"\n', "a = 1\na = 2\n", "[a]\nb = 1\n[c]\n[a]\nd = 1\n"):
        try:
            read_toml(text)
        except TomlError:
            cases += 1
        else:
            raise AssertionError(f"lane_graph selftest: read_toml read {text!r}")
    for text, what in (
        ('[[package]]\nname = "a"\nversion = "1"\ndependencies = [\n  bad\n]\n', "a dependency line that is no string"),
        ('[[package]]\nname = "a"\n', "a package without a version"),
    ):
        try:
            parse_lock(text, "fixture")
        except GraphError:
            cases += 1
        else:
            raise AssertionError(f"lane_graph selftest: {what} was read")
    by = {"a": [{"name": "a", "version": "1"}, {"name": "a", "version": "2"}]}
    try:
        _dep_target("a", by, "fixture")
    except GraphError:
        cases += 1
    else:
        raise AssertionError("lane_graph selftest: an ambiguous dependency was resolved")
    expect("a versioned dependency picks its version", _dep_target("a 2", by, "fixture")["version"] == "2")
    reg = "registry+https://github.com/rust-lang/crates.io-index"
    git_src = "git+https://example.invalid/b?branch=main#0123"
    twins = {"b": [{"name": "b", "version": "1"}, {"name": "b", "version": "1", "source": reg}]}
    # Red if a sourceless string between a path and a registry twin is called ambiguous: cargo
    # never writes a path package's source.
    expect("a sourceless dependency of a path and a registry twin is the path one",
           "source" not in _dep_target("b 1", twins, "fixture"))
    expect("a sourced dependency picks its source", _dep_target(f"b 1 ({reg})", twins, "fixture").get("source") == reg)
    sourced = {"b": [{"name": "b", "version": "1", "source": git_src}, {"name": "b", "version": "1", "source": reg}]}
    expect("a git and a registry twin are told apart by source",
           _dep_target(f"b 1 ({git_src})", sourced, "fixture").get("source") == git_src)
    for dep, space, what in (("b 1", sourced, "a sourceless dependency of two sourced twins"),
                             ("b", {"b": by["a"]}, "a versionless dependency of two versions"),
                             (f"b 1 ({reg})", {"b": [twins["b"][0]]}, "a source the lock does not have")):
        try:
            _dep_target(dep, space, "fixture")
        except GraphError:
            cases += 1
        else:
            raise AssertionError(f"lane_graph selftest: {what} was resolved")
    # The conservative kind reading: a name seen outside the dev table is normal.
    manifest = '[dependencies]\nx = { path = "x" }\n\n[dev-dependencies]\nx = { path = "x" }\ny = "1"\nz2 = { package = "zed", version = "1" }\n'
    expect("dev-only names are read conservatively", dev_only_names(manifest) == {"y", "zed"}, dev_only_names(manifest))
    # Red if an array table after a dev table is read as part of it (`_ARRAY_SECTION`).
    binned = manifest + '\n[[bin]]\nname = "tool"\n\n[dependencies.y]\nversion = "1"\n'
    expect("an array table ends a dev table, and a table-form dependency is normal", dev_only_names(binned) == {"zed"}, dev_only_names(binned))
    # What a dependency's build compiles of a Rust source (`rust_scan`).
    # Red if a test module, or an item whose cfg is an all(..) holding test, is kept.
    stripped = without_test_items("pub fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() { let _ = '}'; }\n}\n"
                                  "#[cfg(all(test, feature = \"x\"))]\nfn g() {}\npub fn h() {}\n")
    expect("a test module and a test-only all(..) item are stripped", stripped == "pub fn f() {}\n\n\npub fn h() {}\n", stripped)
    for text in ("#[cfg(any(test, feature = \"x\"))]\nfn a() {}\n", "#[cfg(not(test))]\nfn a() {}\n",
                 "#[cfg(all(not(test), unix))]\nfn a() {}\n", "#[cfg(all(any(test, unix), feature = \"x\"))]\nfn a() {}\n",
                 "#[cfg(test_utils)]\nfn a() {}\n", "#[cfg(feature = \"test\")]\nfn a() {}\n",
                 "// #[cfg(test)] mod x;\nfn a() {}\n", "/* outer /* #[cfg(test)] */ mod y; */\nfn a() {}\n",
                 "const S: &str = \"#[cfg(test)] mod x;\";\n", "const R: &str = r#\"a \" #[cfg(test)] mod x;\"#;\n",
                 # Red if an attribute inside a macro's tokens is stripped: it expands in its caller.
                 "macro_rules! m { () => { #[cfg(test)] mod t {} } }\n", "m! { #[cfg(test)] fn a() {} }\n"):
        expect(f"nothing a build without test compiles is stripped from {text!r}", without_test_items(text) is None,
               without_test_items(text))
    for text, kept in (("struct S { #[cfg(test)] a: [u8; 2], b: u8 }\n", "struct S { , b: u8 }\n"),
                       ("struct S { a: u8, #[cfg(test)] b: u8 }\n", "struct S { a: u8, }\n"),
                       ("#[cfg(test)]\nuse a::b;\nfn c<'a>(x: &'a u8) {}\n", "\nfn c<'a>(x: &'a u8) {}\n"),
                       ("#[cfg(test)]\n#[path = \"t.rs\"]\npub(crate) mod t;\nmod k;\n", "\nmod k;\n"),
                       ("fn f() { #[cfg(test)] { a(); } b(); }\n", "fn f() {  b(); }\n")):
        # Red if `_test_item` ends an item past its end or keeps part of it.
        expect(f"a test-only item of {text!r} ends where it ends", without_test_items(text) == kept, without_test_items(text))
    listed = ("#[cfg(test)]\n#[path = \"t.rs\"]\npub(crate) mod t;\n#[cfg(test)]\nmod unit;\nmod k;\n#[cfg(test)]\n"
              "mod inline { const A: &str = \"tests/a\"; }\n"
              "const B: &str = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/tests/b\");\n")
    scan = rust_scan(listed)
    expect("a test-only mod is listed with its #[path], a kept one by name",
           scan.test_mods == (("t", "t.rs"), ("unit", None)) and scan.mods == ("k",), scan)
    expect("the strings outside the test-only items are the kept ones",
           scan.kept_strings == ("CARGO_MANIFEST_DIR", "/tests/b") and len(scan.strings) == 4, scan)
    declared = rust_scan('fn f(s: S) { data("docs/a.md"); s.data("no"); data(x); wz_codegen_build::data_dir("d"); }\n'
                         '#[cfg(test)]\nmod t { fn g() { data("docs/t.md"); } }\n')
    # Red if a declaration is missed, a method's literal or a value is read as one, or a test-only
    # declaration counts as kept.
    expect("a declaration of a run-time read is listed, a test-only one apart",
           declared.data == ("docs/a.md", "d", "docs/t.md") and declared.kept_data == ("docs/a.md", "d"),
           declared)
    expect("a stripped text is hashed, an untouched one is not",
           scan.free == hashlib.sha256((without_test_items(listed) or "").encode()).hexdigest()
           and rust_scan("fn a() {}\n").free is None, scan.free)
    literals = rust_scan("const A: char = '\"';\nconst B: u8 = b'\\'';\nconst C: &[u8] = br##\"x\"#y\"##;\n"
                         "const D: char = '\\u{1F600}';\nfn e<'a>() -> &'a str { \"q\\\"r\" }\n")
    # Red if a character literal, a byte literal or a raw string's quote is read as a string's.
    expect("literals are read as rustc reads them", literals.strings == ("x\"#y", "q\\\"r"), literals.strings)
    # Red if a module whose items may reach past it is read as private (a change of it would move
    # only its own tests), or one whose items cannot is not.
    for text, want in [
        ('#[test]\nfn t() { assert_eq!(f(), vec![1]); }\nfn f() -> Vec<u8> { vec![1] }\n', True),
        ('#![allow(dead_code)]\nuse super::*;\nmod inner { #[test]\n#[should_panic(expected = "x")]\nfn t() {} }\n', True),
        ('macro_rules! m { () => {} }\n#[derive(Debug, Clone)]\nstruct S;\nconst P: &str = "pub impl";\n', True),
        ('// pub fn hidden() {}\n#[cfg(test)]\n#[path = "x.rs"]\nmod x;\n', True),
        ("pub fn helper() {}\n", False),
        ("pub(crate) fn helper() {}\n", False),
        ("struct S;\nimpl S { fn f(&self) {} }\n", False),
        ("struct S;\nimpl Clone for S { fn clone(&self) -> S { S } }\n", False),
        ("#[macro_export]\nmacro_rules! m { () => {} }\n", False),
        ("#[macro_use]\nmod m;\n", False),
        ("define_items!{ a }\nfn f() {}\n", False),
        ("mod inner { define_items!{ a } }\n", False),
        ("#[tokio::test]\nasync fn t() {}\n", False),
        ("#[no_mangle]\nfn f() {}\n", False),
        ("#[cfg_attr(test, derive(Debug))]\nstruct S;\n", False),
        ('#[derive(serde::Serialize)]\nstruct S;\n', False),
        ("extern crate alloc;\n", False),
    ]:
        got_private = rust_scan(text).private
        expect(f"{text!r} is private: {want}", got_private == want, got_private)
    # Red if a text that may load a module elsewhere than its name says is read as plain (the
    # module path of a file under it would be read from a place it does not load), or one that
    # cannot is not.
    for text, want in [
        ("mod a;\npub mod b;\n#[cfg(test)]\nmod c;\nmod d { fn f() {} }\nfn g() { m!(); }\n", True),
        ("macro_rules! m { () => {} }\nmod a;\n", True),
        ("mod d { mod a; }\n", False),
        ('#[path = "x.rs"]\nmod a;\n', False),
        ("#[macro_use]\nmod a;\n", False),
        ("mods!{ a }\n", False),
        ('include!("more.rs");\n', False),
    ]:
        got_plain = rust_scan(text).plain_mods
        expect(f"{text!r} loads its modules where their names say: {want}", got_plain == want, got_plain)
    # Red if a `cfg` is read as asking for a feature it does not need (a file a build compiles
    # would be left out of its key), or one it needs is not read.
    none: Needs = ((),)
    for text, want in [
        ('#[cfg(feature = "x")]\nmod a;\nmod b;\n', (none, (("a", (("x",),)), ("b", none)))),
        ('#![cfg(feature = "x")]\n#![allow(dead_code)]\npub mod a;\n', ((("x",),), (("a", none),))),
        ('#[cfg(any(feature = "x", all(feature = "y", feature = "z")))]\npub(crate) mod a;\n',
         (none, (("a", (("x",), ("y", "z"))),))),
        ('#[cfg(feature = "x")]\n#[cfg(feature = "y")]\nmod a;\n', (none, (("a", (("x", "y"),)),))),
        ('#[cfg(all(test, feature = "x"))]\nmod a;\n', (none, (("a", (("x",),)),))),
        ('#[cfg(any(test, feature = "x"))]\nmod a;\n', (none, (("a", ((), ("x",))),))),
        ('#[cfg(not(feature = "x"))]\nmod a;\n#[cfg(unix)]\nmod b;\n', (none, (("a", none), ("b", none)))),
        ('#[cfg(target_os = "linux")]\nmod a;\n', (none, (("a", none),))),
        ('#[cfg(feature = "x")]\n#[path = "y.rs"]\nmod a;\n', (none, (("a", none),))),
        ('#[cfg(feature = "x")]\nfn f() {}\nmod a;\n', (none, (("a", none),))),
        ('#[cfg(feature = "x")]\nmod m { mod a; }\n', (none, (("a", none),))),
        ('mod m { #![cfg(feature = "x")]\n#[cfg(feature = "x")]\nmod a; }\n', (none, (("a", none),))),
        ('// #[cfg(feature = "x")]\nmod a;\n', (none, (("a", none),))),
        ('cfg_if! { if #[cfg(feature = "x")] { mod a; } }\n', (none, (("a", none),))),
        ("#![cfg(any())]\n", ((), ())),
    ]:
        scan = rust_scan(text)
        expect(f"what the cfgs of {text!r} ask", (scan.own_cfg, scan.mod_cfgs) == want, (scan.own_cfg, scan.mod_cfgs))
    gated_tree = MemoryTree({
        "g/src/lib.rs": '#[cfg(feature = "x")]\nmod a;\nmod b;\n#[cfg(feature = "x")]\nmod twice;\n'
                        '#[cfg(feature = "x")]\nmod kept;\n#[cfg(feature = "x")]\nmod said;\n',
        "g/src/a.rs": "mod inner;\n", "g/src/a/inner.rs": "",
        "g/src/b.rs": '#[cfg(feature = "y")]\nmod deep;\n#[cfg(feature = "x")]\nmod only;\n',
        "g/src/b/deep.rs": "", "g/src/b/only.rs": "",
        "g/src/twice.rs": "", "g/src/lib/twice.rs": "",
        "g/src/kept.rs": "", "g/src/said.rs": "", "g/src/again.rs": "mod kept;\n",
        "g/tests/it.rs": '#![cfg(all(feature = "x", feature = "y"))]\n',
    })
    gated_files = sorted(gated_tree.entries)
    # Red if a module the features do not turn on, or one below it, is kept; or one they turn
    # on, one another source loads (kept.rs), one found in two places, or one a source names, is
    # left out.
    for features, want in [
        (frozenset(), {"g/src/a.rs", "g/src/a/inner.rs", "g/src/b/deep.rs", "g/src/b/only.rs", "g/tests/it.rs"}),
        (frozenset({"x"}), {"g/src/b/deep.rs", "g/tests/it.rs"}),
        (frozenset({"y"}), {"g/src/a.rs", "g/src/a/inner.rs", "g/src/b/only.rs", "g/tests/it.rs"}),
        (frozenset({"x", "y"}), set()),
    ]:
        got_off = gated_off(gated_tree, gated_files, features, {"g/src/said.rs"})
        expect(f"the sources {sorted(features)} leaves out", got_off == want, sorted(got_off))
    opened_tree = MemoryTree({
        "o/Cargo.toml": '[package]\nname = "o"\nbuild = "gen/make.rs"\n[[test]]\nname = "far"\npath = "far/root.rs"\n',
        "o/gen/make.rs": '#![cfg(feature = "x")]\n', "o/far/root.rs": '#![cfg(feature = "x")]\n',
        "o/src/lib.rs": '#[cfg(feature = "x")]\nmod bin;\n#[cfg(feature = "x")]\nmod gone;\nmod shut;\n'
                        '#[cfg(feature = "x")]\nmod both;\n',
        "o/src/bin.rs": "", "o/src/bin/tool.rs": "", "o/src/bin/big/main.rs": "", "o/src/bin/big/part.rs": "",
        "o/src/gone.rs": '#![cfg(feature = "x")]\nmod under;\n', "o/src/gone/under.rs": "",
        "o/src/shut.rs": '#![cfg(feature = "x")]\n#[cfg(feature = "x")]\nmod deep;\nmod both;\n',
        "o/src/shut/deep.rs": "", "o/src/both.rs": "",
        "o/tests/it.rs": '#![cfg(feature = "x")]\n#[cfg(feature = "x")]\nmod help;\n', "o/tests/help/mod.rs": "",
        "o/tests/dir/main.rs": '#![cfg(feature = "x")]\n', "o/examples/e.rs": '#![cfg(feature = "x")]\n',
        "o/benches/b.rs": '#![cfg(feature = "x")]\n',
    })
    o_roots = target_roots(opened_tree, "o")
    # Red if a kind of target has a root that is not one, or a file of a target that is not its root is.
    expect("the roots of a package's targets", o_roots == {
        "o/gen/make.rs", "o/far/root.rs", "o/src/lib.rs", "o/src/bin/tool.rs", "o/src/bin/big/main.rs",
        "o/tests/it.rs", "o/tests/dir/main.rs", "o/examples/e.rs", "o/benches/b.rs"}, sorted(o_roots))
    o_files = sorted(p for p in opened_tree.entries if p.endswith(".rs"))
    for features, want in [
        (frozenset(), {"o/src/bin.rs", "o/src/bin/big/part.rs", "o/src/gone.rs", "o/src/gone/under.rs", "o/src/shut/deep.rs",
                       "o/src/both.rs", "o/tests/help/mod.rs"}),
        (frozenset({"x"}), set()),
    ]:
        got_off = gated_off(opened_tree, o_files, features, frozenset(), o_roots)
        # Red if a root or a loaded module that a `#![cfg]` of its own turns off is said not to be opened, or if
        # what such a file loads, or a module no kept source loads, is said to be.
        expect(f"the sources a compile with {sorted(features)} opens none of", got_off == want, sorted(got_off))
    modules = MemoryTree({
        "t/it/main.rs": "mod files;\nmod gone;\n",
        "t/it/files.rs": "mod t;\nmod both;\nmod none;\n",
        "t/it/files/t.rs": "#[test]\nfn a() {}\n",
        "t/it/files/u.rs": "#[test]\nfn b() {}\n",
        "t/it/files/both.rs": "", "t/it/files/both/mod.rs": "",
        "t/it/other/x.rs": "",
        "t/one.rs": "mod common;\n", "t/common/mod.rs": "fn c() {}\n",
        "t/wild.rs": "items!{}\nmod common;\n",
    })
    # Red if a module path is read from a file no `mod` on the way loads, or a module found in two
    # places, or below a text that may load it elsewhere, is read as one place.
    for root, path, want in [
        ("t/it/main.rs", "t/it/files/t.rs", ("files", "t")),
        ("t/it/main.rs", "t/it/files.rs", ("files",)),
        ("t/it/main.rs", "t/it/files/u.rs", None),
        ("t/it/main.rs", "t/it/other/x.rs", None),
        ("t/it/main.rs", "t/it/files/both.rs", "t/it/files.rs declares module both, found in 2 places"),
        ("t/it/main.rs", "t/it/main.rs", "it is the crate's root"),
        ("t/one.rs", "t/common/mod.rs", ("common",)),
        ("t/one.rs", "t/it/files/t.rs", None),
        ("t/wild.rs", "t/common/mod.rs", "t/wild.rs may load a module elsewhere than its name says"),
    ]:
        got_module = module_of(modules, root, path)
        expect(f"{path} under {root} is module {want}", got_module == want, got_module)
    with tempfile.TemporaryDirectory(prefix="wz-lane-graph-scans-") as store:
        SCAN_STORE = Path(store)
        source = "#[cfg(test)]\nmod unit;\nmod kept;\nconst P: &str = \"data/x.bin\";\n"
        files = {"src/lib.rs": source}
        tree = MemoryTree(files)
        made = _scan_of(tree, "src/lib.rs")
        _SCANS.clear()
        # Red if the store writes no scan of the blob, or reads one back without a field of it.
        expect("a stored scan is read back as made", _scan_of(tree, "src/lib.rs") == made == rust_scan(source)
               and any(Path(store).rglob(f"{tree.entries['src/lib.rs'].oid}.json")), made)
        _SCANS.clear()
        # Red if a scan the store holds is not known, or one it does not hold is.
        expect("a scan in the store is known; one nowhere is not",
               scan_known(tree, "src/lib.rs") and not scan_known(tree, "src/none.rs"))
        body = "mod kept;\n#[cfg(test)]\nmod t {\n    fn t() {}\n}\n"
        files = {**files, "src/a.rs": body, "src/b.rs": "fn f() {}\n"}
        first = MemoryTree(files)
        commits: dict[str, MemoryTree] = {}
        # Each change is the next commit of the one before, as a repository's would be.
        for name, change in (
            ("body", {"src/a.rs": body.replace("fn t() {}", "fn t() { f(); }")}),
            ("kept line", {"src/a.rs": "fn g() {}\n" + body}),
            ("mod", {"src/a.rs": "mod other;\n" + body}),
            ("string", {"src/b.rs": 'fn f() { g("x"); }\n'}),
            ("plain", {"src/b.rs": "fn f() { g(); }\n"}),
            ("test item", {"src/b.rs": "fn f() {}\n#[cfg(test)]\nmod t {}\n"})):
            files = {**files, **change}
            commits[name] = MemoryTree(files)
        # Red if a test body or a kept line reads apart where no view lists the source, a kept line
        # reads alike where a view does, or a new module, string or test item reads alike.
        alikes = [reads_alike(first, commits[name], path, viewed) for name, path, viewed in (
            ("body", "src/a.rs", False), ("body", "src/a.rs", True), ("kept line", "src/a.rs", False),
            ("kept line", "src/a.rs", True), ("mod", "src/a.rs", False), ("string", "src/b.rs", False),
            ("plain", "src/b.rs", True), ("test item", "src/b.rs", False))]
        expect("a source reads alike where its scan does, and its free text where viewed",
               alikes == [True, True, True, False, False, False, True, False], alikes)
        SCAN_STORE = None
        _SCANS.clear()
        other = rust_scan("mod elsewhere;\n")
        know_scan(tree, "src/lib.rs", other)
        # Red if a scan another process made is not held as this one's.
        expect("a scan another process made is held", scan_known(tree, "src/lib.rs")
               and scan_of(tree, "src/lib.rs") is other, scan_of(tree, "src/lib.rs"))
        _SCANS.clear()
    reach_files = {
        "w/Cargo.toml": '[workspace]\nmembers = ["gen", "dep", "lone"]\n',
        "w/lone/Cargo.toml": '[package]\nname = "lone"\nversion = "0.1.0"\n',
        "w/lone/src/lib.rs": "pub fn l() {}\n",
        "w/gen/Cargo.toml": '[package]\nname = "gen"\nversion = "0.1.0"\n\n[dependencies]\ndep = { path = "../dep" }\n',
        "w/gen/src/lib.rs": ('include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/gen/", "table.rs"));\n'
                             'const S: &str = include_str!("../../../share/data.txt");\n'
                             'fn d(x: X) { wz_codegen_build::data("share/declared.txt"); x.data("share/method.txt"); }\n'
                             'fn s() { wz_codegen_build::data("tool/run.py"); }\n'
                             'fn t() { wz_codegen_build::data_dir("apart"); wz_codegen_build::data("both/late.rs"); }\n'),
        "w/gen/src/z.rs": 'include!("../../../both/late.rs");\n',
        "apart/x/src/lib.rs": ('const K: &str = include_str!("../kept.txt");\ninclude!("../../../next/n.rs");\n'
                               '#[cfg(test)]\nmod t {\n    fn d() { data_dir("far/lib"); }\n}\n'),
        "apart/x/kept.txt": "", "far/lib/f.txt": "", "far/next.txt": "", "far/late.txt": "",
        "next/n.rs": '#[cfg(test)]\nconst N: &str = include_str!("../far/next.txt");\n',
        "both/late.rs": '#[cfg(test)]\nconst L: &str = include_str!("../far/late.txt");\n',
        "tool/run.py": ("import json, one as o\nfrom two import f\nfrom . import five\n"
                        "def g():\n    import three.sub\n# import four\n"),
        "tool/one.py": "import deep\n", "tool/two.py": "", "tool/three.py": "", "tool/four.py": "",
        "tool/five.py": "", "tool/deep.py": "", "other/one.py": "",
        "w/dep/Cargo.toml": '[package]\nname = "dep"\nversion = "0.1.0"\nbuild = "../../build/dep.rs"\n',
        "w/dep/src/lib.rs": ('pub fn f() {}\nconst V: &str = include_str!("../../../vendor/sub/v.txt");\n'
                             '#[cfg(test)]\nmod t {\n    const T: &str = include_str!("../../../share/test-only.txt");\n'
                             '    fn d() { data_dir("share/dep-tests"); }\n}\n'),
        "w/Cargo.lock": ('version = 3\n\n[[package]]\nname = "dep"\nversion = "0.1.0"\n\n'
                         '[[package]]\nname = "lone"\nversion = "0.1.0"\n\n'
                         '[[package]]\nname = "gen"\nversion = "0.1.0"\ndependencies = [\n "dep",\n]\n'),
        "out/gen/table.rs": 'include!("more.rs");\n',
        "out/gen/more.rs": "pub const M: u8 = 1;\n",
        "out/other/x.rs": "pub const X: u8 = 2;\n",
        "build/dep.rs": "fn main() {}\n",
        "share/data.txt": "d\n",
        "share/test-only.txt": "t\n",
        "share/declared.txt": "r\n",
        "share/method.txt": "m\n",
        "share/dep-tests/one.txt": "1\n",
    }
    tree = MemoryTree(reach_files, {"vendor/sub": "2" * 40})
    spaces = workspaces(tree)
    ws = spaces["w"]
    gen, dep = ws.find("gen"), ws.find("dep")
    paths, _links, _lock = inputs(tree, ws, gen, {gen[0]: Ask(frozenset(), True)})
    dropped, views = test_free(tree, spaces, {"w": set(gen)}, paths)
    files, links = named_reach(tree, spaces, paths - dropped, views)
    # Red if a closure's string literals are not followed out of its packages (the generated
    # sources an `include!` names), or a file such a file names is not followed in turn.
    expect("what a closure names outside itself is reached, transitively",
           {"out/gen/table.rs", "out/gen/more.rs", "share/data.txt"} <= files, sorted(files))
    # Red if a dependency's manifest strings are not read: its build script lies outside it.
    expect("a dependency's manifest names its build script outside the package",
           "build/dep.rs" in files, sorted(files))
    # Red if a dependency's test-only literal is followed, or a file nothing names is reached.
    expect("a dependency's test-only literal and an unnamed file are not reached",
           "share/test-only.txt" not in files and "out/other/x.rs" not in files, sorted(files))
    # Red if a declared run-time read is resolved from the source and not the tree's root, or a
    # method of the same name is read as a declaration.
    expect("a declared run-time read is reached from the tree's root, a method's literal is not",
           "share/declared.txt" in files and "share/method.txt" not in files, sorted(files))
    # Red if a declared script's imports are not followed (a module it runs could change and the
    # test stay judged), or a module it does not import, or one of another directory, is read.
    expect("a declared script's imports are reached, transitively",
           {p for p in files if p.endswith(".py")} == {f"tool/{n}.py" for n in ("run", "one", "two", "three", "deep")},
           sorted(files))
    # Red if a dependency's test-only declaration is followed when its tests are not built.
    expect("a dependency's test-only declaration is not reached",
           "share/dep-tests/one.txt" not in files, sorted(files))
    # Red if a source a test reads at run time, or one such a source names, is read as if its tests
    # were built here (every test that reads a directory of crates would read what each one's tests
    # name), or is not read at all.
    expect("a source read at run time is followed outside its test-only items",
           {"apart/x/src/lib.rs", "apart/x/kept.txt", "next/n.rs"} <= files
           and not files & {"far/lib/f.txt", "far/next.txt"}, sorted(files))
    # Red if a source the build includes, and a run-time read named before it did, keeps the narrower reading.
    expect("a source the build compiles is read whole, whatever else reads it at run time",
           {"both/late.rs", "far/late.txt"} <= files, sorted(files))
    # Red if a manifest's member or path dependency is read as a file the build reads: the
    # workspace manifest names every member, and none of them is in this build.
    expect("a member a manifest names is no read", not any(p.startswith("w/lone/") for p in files),
           sorted(files))
    # Red if a place inside a submodule is dropped for not being in the tree's table.
    expect("a place inside a submodule is its gitlink", links == {"vendor/sub": "2" * 40}, links)
    # Red if what the closure holds itself is reported again.
    expect("the closure's own files are not reported", not (files & paths), sorted(files & paths))
    chain = MemoryTree({
        "c/Cargo.toml": '[workspace]\nmembers = ["x", "y", "z"]\n',
        "c/Cargo.lock": ('version = 3\n\n[[package]]\nname = "x"\nversion = "0.1.0"\ndependencies = [\n "y",\n]\n\n'
                         '[[package]]\nname = "y"\nversion = "0.1.0"\ndependencies = [\n "z",\n]\n\n'
                         '[[package]]\nname = "z"\nversion = "0.1.0"\n'),
        "c/x/Cargo.toml": '[package]\nname = "x"\nversion = "0.1.0"\n\n[dependencies]\ny = { path = "../y" }\n',
        "c/x/src/lib.rs": "",
        "c/y/Cargo.toml": ('[package]\nname = "y"\nversion = "0.1.0"\n\n[dependencies]\nz = { path = "../z" }\n\n'
                           '[[test]]\nname = "yt"\npath = "tests/yt/main.rs"\n\n[[example]]\nname = "far"\npath = "../../far.rs"\n'),
        "c/y/src/lib.rs": "", "c/y/tests/yt/main.rs": "mod one;\n", "c/y/tests/yt/one.rs": "",
        "c/z/Cargo.toml": '[package]\nname = "z"\nversion = "0.1.0"\nbuild = "tests/build.rs"\n',
        "c/z/src/lib.rs": 'const D: &str = include_str!("../tests/d.txt");\n',
        "c/z/tests/build.rs": "mod helper;\nfn main() {}\n", "c/z/tests/helper.rs": "", "c/z/tests/d.txt": "d\n",
        "c/z/tests/zt.rs": "", "far.rs": "",
    }, {})
    cspaces = workspaces(chain)
    ckey = cspaces["c"].find("x")
    cpaths, _cl, _ck = inputs(chain, cspaces["c"], ckey, {ckey[0]: Ask(frozenset(), True)})
    cdropped, cviews = test_free(chain, cspaces, {"c": set(ckey)}, cpaths)
    cnamed, _cn = named_reach(chain, cspaces, cpaths - cdropped, cviews)
    # Red if a path dependency, or a test target, a kept manifest names is read as the files below it: every test of
    # the closure below its first package would come back.
    expect("a dependency's tests stay out whatever manifest names their package or their root",
           cdropped == {"c/y/tests/yt/main.rs", "c/y/tests/yt/one.rs", "c/z/tests/zt.rs"} and not cdropped & cnamed,
           (sorted(cdropped), sorted(cnamed)))
    # Red if a build script or a file a source includes is left out for lying below `tests`.
    expect("a build script below tests, its module and an included file there stay in",
           {"c/z/tests/build.rs", "c/z/tests/helper.rs", "c/z/tests/d.txt"} <= cpaths - cdropped, sorted(cdropped))
    expect("a target's root outside every package is still named", "far.rs" in cnamed, sorted(cnamed))
    dep_paths, _l, _k = inputs(tree, ws, dep, {dep[0]: Ask(frozenset(), True)})
    dep_files, _dl = named_reach(tree, spaces, dep_paths, {})
    # Red if a package whose own tests are built is read narrowed: its test-only literal counts.
    expect("a package built with its tests reaches what its tests name",
           "share/test-only.txt" in dep_files and "share/dep-tests/one.txt" in dep_files, sorted(dep_files))
    # What a manifest names of a test: its root in the package is the target's, not a file read there; one
    # elsewhere, or one the library or the build script is made of too, stays named.
    roots = _target_roots('[package]\nname = "p"\nbuild = "tests/gen.rs"\n\n[lib]\npath = "tests/both.rs"\n\n'
                          '[[test]]\nname = "it"\npath = "tests/it/main.rs"\n\n[[bench]]\npath = "tests/both.rs"\n\n'
                          '[[example]]\npath = "../q/ex.rs"\n', "w/p")
    expect("a manifest's test roots below its package are no reads of it, and nothing else it names is",
           roots & {"w/p/tests/it/main.rs", "w/p/tests/gen.rs", "w/p/tests/both.rs", "w/q/ex.rs"} == {"w/p/tests/it/main.rs"}, roots)
    # A package a lane builds itself is read for the targets its builds compile (`untargeted`).
    target_files = {
        "t/Cargo.toml": '[workspace]\nmembers = ["tgt"]\n',
        "t/Cargo.lock": 'version = 3\n\n[[package]]\nname = "tgt"\nversion = "0.1.0"\n',
        "t/tgt/Cargo.toml": ('[package]\nname = "tgt"\nversion = "0.1.0"\n\n'
                             '[[test]]\nname = "it"\npath = "tests/it/main.rs"\n'),
        "t/tgt/src/lib.rs": "pub fn f() {}\n",
        "t/tgt/tests/a.rs": "mod common;\n#[test]\nfn a() {}\n",
        "t/tgt/tests/common.rs": "pub fn c() {}\n",
        "t/tgt/tests/b.rs": '#[test]\nfn b() { wz_codegen_build::data("t/tgt/tests/it/files/fixture.txt"); }\n',
        "t/tgt/tests/helper/mod.rs": "pub fn h() {}\n",
        "t/tgt/tests/it/main.rs": "mod files;\n",
        "t/tgt/tests/it/files/mod.rs": "#[test]\nfn i() {}\n",
        "t/tgt/tests/it/files/merged.rs": "#[test]\nfn m() {}\n",
        "t/tgt/tests/it/files/fixture.txt": "f\n",
        "t/tgt/examples/ex.rs": "fn main() {}\n",
        "t/tgt/benches/bn.rs": "fn main() {}\n",
    }
    ttree = MemoryTree(target_files, {})
    tspaces = workspaces(ttree)
    tkey = tspaces["t"].find("tgt")[0]
    tpaths, _tl, _tk = inputs(ttree, tspaces["t"], [tkey], {tkey: Ask(frozenset(), True)})
    own = {p for p in tpaths if p.startswith("t/tgt/") and p.split("/")[2] in TARGET_TABLES}

    def left_out(*asked: frozenset[str] | None) -> set[str]:
        merged = None
        for t in asked:
            a = Ask(frozenset(), True, t)
            merged = a if merged is None else merge_asks(merged, a)
        held = {} if merged is None else {"t": {tkey: merged}}
        return test_free(ttree, tspaces, {"t": {tkey}}, tpaths, held)[0]

    # Red if a root whose every build links no dev-dependency is read with its test-only code, or
    # one a test build names is read without it (`Ask.dev` in `test_free`).
    unit_files = {
        "u/Cargo.toml": '[workspace]\nmembers = ["uu"]\n',
        "u/Cargo.lock": 'version = 3\n\n[[package]]\nname = "uu"\nversion = "0.1.0"\n',
        "u/uu/Cargo.toml": '[package]\nname = "uu"\nversion = "0.1.0"\n',
        "u/uu/src/lib.rs": "pub fn f() {}\n#[cfg(test)]\nmod tests;\n",
        "u/uu/src/tests.rs": "#[test]\nfn t() {}\n",
        "u/uu/tests/a.rs": "#[test]\nfn a() {}\n",
    }
    utree = MemoryTree(unit_files, {})
    uspaces = workspaces(utree)
    ukey = uspaces["u"].find("uu")[0]
    upaths, _ul, _uk = inputs(utree, uspaces["u"], [ukey], {ukey: Ask(frozenset(), True)})

    def unit_read(*dev: bool) -> tuple[set[str], dict[str, str]]:
        held = {"u": {ukey: Ask(frozenset(), True, frozenset({"lib", "bins"}), dev[0])}}
        for d in dev[1:]:
            held["u"][ukey] = merge_asks(held["u"][ukey], Ask(frozenset(), True, frozenset({"lib"}), d))
        return test_free(utree, uspaces, {"u": {ukey}}, upaths, held)

    plain_out, plain_views = unit_read(False)
    expect("a build that links no dev-dependency reads none of its package's test code",
           {"u/uu/src/tests.rs", "u/uu/tests/a.rs"} <= plain_out
           and plain_views.get("u/uu/src/lib.rs", "").startswith(TEST_FREE), (sorted(plain_out), plain_views))
    test_out, test_views = unit_read(False, True)
    expect("a test build of the same package reads its unit tests",
           "u/uu/src/tests.rs" not in test_out and "u/uu/src/lib.rs" not in test_views, (sorted(test_out), test_views))
    # Red if a build that names its library alone keeps a test, an example or a bench.
    expect("a build of the library alone reads none of its tests, examples or benches",
           left_out(frozenset({"lib"})) == own, sorted(left_out(frozenset({"lib"}))))
    # Red if a test target loses a module another target is the root of (`mod common;`), or a
    # shared module directory, or keeps another target.
    one = left_out(frozenset({"lib", "test:a"}))
    expect("a build of one test keeps its modules and drops the other targets",
           one == own - {"t/tgt/tests/a.rs", "t/tgt/tests/common.rs", "t/tgt/tests/helper/mod.rs"}, sorted(one))
    # Red if a declared target's directory is not its own, or a file another target's directory
    # holds is dropped though the target compiled declares it.
    # Red if a target the manifest names at a root cargo would find is read as two, or a file of a
    # target is looked up by the name of the place that holds it rather than by the target's places.
    kfiles = ["t/k/tests/it/main.rs", "t/k/tests/it/files/m.rs", "t/k/tests/one.rs", "t/k/tests/two.rs"]
    named = _kind_targets(kfiles, "t/k", "tests", True, {"k_it": "tests/it/main.rs", "k_one": "tests/one.rs"})
    expect("a declared root is one target, under its declared name",
           sorted(named) == ["k_it", "k_one", "two"], sorted(named))
    expect("a file is found in its target by the target's places, under the declared name",
           [_test_file_target(kfiles, "t/k", named, n) for n in ("m", "one", "two", "it")]
           == ["k_it", "k_one", "two", None], [_test_file_target(kfiles, "t/k", named, n) for n in ("m", "one", "two", "it")])
    it = left_out(frozenset({"test:it"}))
    expect("a declared target keeps its directory, and no other target",
           "t/tgt/tests/it/files/mod.rs" not in it and "t/tgt/tests/a.rs" in it, sorted(it))
    b = left_out(frozenset({"test:b"}))
    expect("a file a compiled target declares is kept below another target",
           "t/tgt/tests/it/files/fixture.txt" not in b and "t/tgt/tests/it/main.rs" in b, sorted(b))
    # Red if a subcommand's own set is not what is kept, or a build that names no target, or two
    # builds of which one names none, read less than the whole package.
    # Red if the file `wz_test_args` names is not read as the target that compiles it: its own
    # target, the merged target whose `files` hold it, or, when no target holds it, every test.
    expect("a test file of its own is its target",
           left_out(frozenset({"lib", "testfile:a"})) == one, sorted(left_out(frozenset({"lib", "testfile:a"}))))
    expect("a file of a merged target is that target", left_out(frozenset({"testfile:merged"})) == it)
    expect("a test file no target holds keeps every test",
           left_out(frozenset({"testfile:nope"})) == left_out(frozenset({"tests"})))
    expect("cargo test's own set drops the benches alone",
           left_out(frozenset({"lib", "bins", "tests", "examples"})) == {"t/tgt/benches/bn.rs"})
    expect("a build with every target, or merged with one, reads the whole package",
           left_out() == set() and left_out(frozenset({"lib"}), None) == set())
    expect("two builds read the targets of both",
           left_out(frozenset({"test:a"}), frozenset({"examples"})) == own - {
               "t/tgt/tests/a.rs", "t/tgt/tests/common.rs", "t/tgt/tests/helper/mod.rs", "t/tgt/examples/ex.rs"})
    kinds, shared = package_targets('[package]\nname = "x"\nautotests = false\n\n[lib]\npath = "lib.rs"\n\n'
                                    '[[bench]]\nname = "speed"\npath = "perf/speed.rs"\n')
    expect("a manifest's target tables are read", kinds["tests"] == (False, {}) and
           kinds["benches"] == (True, {"speed": "perf/speed.rs"}) and shared == ["lib.rs"], (kinds, shared))
    print(f"lane_graph selftest: {cases} cases pass")
    return 0


def check(root: Path) -> int:
    """This tree's graph, both ways, the way Layer C0d holds the doc-link expansion: a real edge
    widens (a change to `wz-session-core` reaches `wz-runtime-tokio`) and a leaf stays alone
    (`wz-ap-demo` is no crate's dependency). A reader that returned its input, or the workspace, fails
    one of the two."""
    tree = GitTree(root, "HEAD")
    spaces = workspaces(tree)
    for where, why in sorted(broken(tree).items()):
        print(f"lane_graph: FAIL -- workspace {where} does not read as a package graph: {why}", file=sys.stderr)
    if broken(tree):
        return 1
    ws = spaces.get("")
    if ws is None:
        print("lane_graph: FAIL -- no workspace with a Cargo.lock at the root of this tree", file=sys.stderr)
        return 1
    session = ws.find("wz-session-core")
    demo = ws.find("wz-ap-demo")
    if not session or not demo:
        print("lane_graph: FAIL -- wz-session-core or wz-ap-demo is not a package of the root workspace",
              file=sys.stderr)
        return 1
    widened = {ws.packages[k].name for k in reverse_closure(ws, session)}
    alone = {ws.packages[k].name for k in reverse_closure(ws, demo)}
    bad = []
    if "wz-runtime-tokio" not in widened:
        bad.append("a change to wz-session-core does not reach wz-runtime-tokio")
    if alone != {"wz-ap-demo"}:
        bad.append(f"a change to wz-ap-demo reaches {sorted(alone - {'wz-ap-demo'})}")
    for b in bad:
        print(f"lane_graph: FAIL -- {b}", file=sys.stderr)
    if bad:
        return 1
    total = sum(len(w.packages) for w in spaces.values())
    print(f"lane_graph: OK -- {len(spaces)} workspace(s), {total} package(s); wz-session-core reaches "
          f"{len(widened)} package(s) including wz-runtime-tokio, wz-ap-demo reaches itself alone")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check(Path(__file__).resolve().parents[2])
    print("usage: lane_graph.py --selftest | --check", file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
