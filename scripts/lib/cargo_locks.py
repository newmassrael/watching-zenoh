#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- each Cargo.lock that manifests of another workspace move, made again
from them.

    cargo_locks.py --write [LOCK ...] [--but LOCK ...]
                                 writes each such lock its manifests give another text: what the landing
                                 queue derives on a candidate, and what a commit that changes a dependency
                                 runs; the locks named, or all but those
    cargo_locks.py --check       names them and writes nothing, read as the landing's actions read them: each
                                 action's in a copy that holds the inputs bx.toml declares for it alone
    cargo_locks.py --selftest

## Which locks

A workspace whose packages are all under its own directory has a lock no other item can leave behind:
an item that moves such a manifest moves the lock with it (the pre-commit hook), and two that do meet
in the lock, where the merge driver resolves it again (derived_merge.py). A workspace that builds a
path package from elsewhere has no such guard. One item takes a dependency out of a crate and moves
the locks it finds; another brings a workspace that builds the crate, its lock as it was before. The
two share no path, so they merge without a word, and the lock that lands is not the lock of its
manifests. Those locks are the ones written here (`locks`).

## Which action writes which

The generated code is built by a program with such a lock, xtask's, so the action that generates it runs
after the one that writes that lock, and is called by all that calls it. xtask reads a dozen of the
manifests, so its lock is an action's of its own (bx.toml, xtask-lock) and the rest another's
(cargo-locks): a manifest xtask does not read generates no code again.

## What may change

A lock is a function of its last copy and of the manifests, and a derive picks no version. It resolves
with the packages the last copy pins and no others, by the body the merge driver resolves with
(lock_resolve.CrateHost), offline. So a package no manifest asks for any more leaves, and an edge
between packages that are there comes or goes. A manifest that asks for a package the lock does not pin
is refused by name: which version it is, is the commit's to say.

A crate the lock pins by checksum and this machine lacks is downloaded, as the driver does, and read
only if it has that checksum. No other byte comes from outside the tree.

## What it reads

The manifests alone, with the cargo configuration and the toolchain pin above them. cargo wants a
target's source to exist and never reads it to resolve, so each is there as an empty file named by what
its manifest says (`places`). So an item that moves no manifest calls no derive.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import functools
import os
import pathlib
import posixpath
import re
import shutil
import subprocess
import sys
from typing import Callable, Iterable

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import lock_resolve  # noqa: E402 -- after the path insert
import pinning_layout  # noqa: E402
from bx_patterns import covered, files_covered  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402
from own_scratch import in_scratch  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
WRITE_RUN = "python3 -I scripts/lib/cargo_locks.py --write"
MANIFEST = "Cargo.toml"
#: What cargo reads beside the manifests, in the directory of each and in those above it.
BESIDE = (".cargo/config.toml", "rust-toolchain.toml", "rust-toolchain")
#: No directory of the tree's own packages: what a build or another tool writes.
SKIPPED = frozenset({".git", "target", "node_modules"})
_PATH = re.compile(r'\bpath\s*=\s*"([^"\\]+)"')
_MEMBERS = re.compile(r"^members\s*=\s*\[(.*?)\]", re.MULTILINE | re.DOTALL)
_WORKSPACE = re.compile(r"^\[workspace[\].]", re.MULTILINE)
_HEADER = re.compile(r"^\s*\[+\s*([^\]]+?)\s*\]")
#: A dependency a package takes from its workspace's table, by its name.
_INHERITED = re.compile(r"^\s*([\w-]+)\s*(?:\.\s*workspace\s*=\s*true|=\s*\{[^}]*\bworkspace\s*=\s*true)", re.MULTILINE)
_TARGET = re.compile(r"\[\[(bin|test|example|bench)\]\]|\[")
_PLACES = {"bin": "src/bin", "test": "tests", "example": "examples", "bench": "benches"}


def chosen(found: Iterable[str], only: Iterable[str] = (), but: Iterable[str] = ()) -> list[str]:
    """The locks of `found` that `--write` is asked for: those of `only`, or all, less those of `but`."""
    only, but = set(only), set(but)
    return [lock for lock in found if (not only or lock in only) and lock not in but]


def parts(run: str) -> tuple[list[str], list[str]] | None:
    """The locks an action whose command is `run` names and those it leaves out; None where it writes none."""
    words = run.split()
    said = words[len(WRITE_RUN.split()):]
    if words[:len(WRITE_RUN.split())] != WRITE_RUN.split() or any(w.startswith("-") and w != "--but" for w in said):
        return None
    given = _parser().parse_args(["--write", *said])
    return given.locks, given.but


def _above(at: str) -> list[str]:
    """The directory `at` and each above it, up to the root of the tree."""
    out = [at]
    while at != ".":
        at = posixpath.dirname(at) or "."
        out.append(at)
    return out


def _with_no_tests(manifest: str) -> str:
    """A manifest without its tables of development dependencies."""
    out, left_out = [], False
    for line in manifest.split("\n"):
        if header := _HEADER.match(line):
            left_out = "dev-dependencies" in header.group(1).split(".")
        if not left_out:
            out.append(line)
    return "\n".join(out)


@functools.lru_cache(maxsize=8)
def _table_paths(manifest: str) -> dict[str, str]:
    """The path of each package a manifest names in an entry with one, by the entry's name."""
    return dict(re.findall(r'^\s*([\w-]+)\s*=\s*\{[^}]*?\bpath\s*=\s*"([^"\\]+)"', manifest, re.MULTILINE))


def _of_workspace(manifest: str, workspace: str) -> list[str]:
    """The paths of the packages `manifest` takes by name from the table of its workspace, whose manifest
    is `workspace`."""
    paths = _table_paths(workspace)
    return [paths[name] for name in _INHERITED.findall(manifest) if name in paths]


def reached(root: pathlib.Path, workspace: str, looked: bool = False) -> set[str]:
    """The directory of each manifest the lock of the workspace at `workspace` is resolved by: its members,
    the path packages they lead to, and the workspace a package takes its fields from. A pinning
    repository's workspace finds wz under its own root, which is this tree (pinning_layout).

    A package that is no member is taken with no development dependency, which no lock but its own
    workspace's holds. cargo opens the manifest of one all the same where it is there, and those it leads to:
    `looked` is with them, what a run of cargo in the tree itself looks at."""
    wz = f"{posixpath.normpath(posixpath.join(workspace, pinning_layout.WZ))}/"
    pinning = pinning_layout.needs_layout(root / workspace)

    def there(at: str) -> str | None:
        at = posixpath.normpath(at)
        if pinning and f"{at}/".startswith(wz):
            at = f"{at}/"[len(wz):].rstrip("/") or "."
        return at if not at.startswith("..") and (root / at / MANIFEST).is_file() else None

    found: set[str] = set()
    tables: set[str] = set()
    todo = [workspace]
    while todo:
        at = todo.pop()
        if at in found:
            continue
        found.add(at)
        text = (root / at / MANIFEST).read_text(encoding="utf-8")
        if not looked and at != workspace and not at.startswith(f"{workspace}/"):
            text = _with_no_tests(text)
        named = [posixpath.join(at, path) for path in _PATH.findall(text)]
        if at == workspace and (members := _MEMBERS.search(text)):
            for glob in re.findall(r'"([^"]+)"', members.group(1)):
                if posixpath.normpath(glob) != ".":
                    named += [p.relative_to(root).as_posix() for p in (root / at).glob(glob)]
        if not _WORKSPACE.search(text):
            for up in _above(at)[1:]:
                if there(up) and _WORKSPACE.search(table := (root / up / MANIFEST).read_text(encoding="utf-8")):
                    # Read for its fields alone: what else it names, its patches among it, is its own members'.
                    tables.add(up)
                    named += [posixpath.join(up, path) for path in _of_workspace(text, table)]
                    break
        todo += [path for name in named if (path := there(name)) is not None]
    return found | tables


def undeclared(root: pathlib.Path, inputs: Iterable[str], dirs: Iterable[str]) -> list[str]:
    """The manifests of `dirs` no pattern of `inputs` covers, and the files cargo reads beside them."""
    held = list(inputs)
    beside = {posixpath.normpath(posixpath.join(up, name)) for at in dirs for up in _above(at) for name in BESIDE}
    asked = {posixpath.normpath(posixpath.join(at, MANIFEST)) for at in dirs}
    return sorted(path for path in asked | {path for path in beside if (root / path).is_file()}
                  if not covered(held, path))


def undeclared_findings(root: pathlib.Path, actions: dict, every: dict[str, set[str]]) -> list[str]:
    """What the actions that write the locks `every` do not declare of what each is resolved by."""
    return sorted({f"[actions.{name}] inputs: {path} is not among them, and {lock} is resolved by it"
                   for name, taken in shared_out(actions, every)[0].items() for lock in taken
                   for path in undeclared(root, actions[name].get("inputs") or [], every[lock])})


def _tracked_locks(root: pathlib.Path) -> list[str]:
    """Every Cargo.lock of the tree, a submodule's left out: read of git in a checkout, and of the
    directories in the copy an action runs in, which is no checkout and holds the action's inputs alone."""
    if (root / ".git").exists():
        said = subprocess.run(["git", "-C", str(root), "ls-files", "-z", f":(glob)**/{lock_resolve.LOCK}"],
                              capture_output=True, text=True, check=True).stdout
        return sorted(path for path in said.split("\0") if path)
    out = []
    for at, below, files in os.walk(root):
        below[:] = sorted(d for d in below if d not in SKIPPED)
        rel = pathlib.Path(at).relative_to(root)
        if lock_resolve.LOCK in files and rel.parts[:1] != ("vendor",):
            out.append((rel / lock_resolve.LOCK).as_posix())
    return sorted(out)


def locks(root: pathlib.Path = ROOT) -> dict[str, set[str]]:
    """Each lock whose workspace reads a manifest outside its own directory, with what it reads."""
    out = {}
    for lock in _tracked_locks(root):
        workspace = posixpath.dirname(lock) or "."
        if workspace == ".":
            continue
        read = reached(root, workspace)
        if any(at != workspace and not at.startswith(f"{workspace}/") for at in read):
            out[lock] = read
    return out


def places(manifest: str) -> set[str]:
    """Where cargo looks for the targets of the package `manifest` declares: a library, what each target that
    names no path is found by, and a build script where one is needed."""
    out = {"src/lib.rs"}
    package = re.search(r'^name\s*=\s*"([^"]+)"', manifest, re.MULTILINE)
    named: list[tuple[str, str]] = []
    kind = ""
    for line in manifest.split("\n"):
        if header := _TARGET.match(line.strip()):
            kind = header.group(1) or ""
        elif kind and (name := re.match(r'\s*name\s*=\s*"([^"]+)"', line)):
            named.append((kind, name.group(1)))
        elif name := re.match(r'\s*default-run\s*=\s*"([^"]+)"', line):
            named.append(("bin", name.group(1)))
        elif re.match(r"\s*links\s*=", line):
            out.add("build.rs")
    for kind, name in named:
        main = kind == "bin" and package is not None and name == package.group(1)
        out.add("src/main.rs" if main else f"{_PLACES[kind]}/{name}.rs")
    return out


def lay_out(root: pathlib.Path, dirs: set[str], tree: pathlib.Path) -> None:
    """The manifests of `dirs` at `tree` as they lie in `root`, with what cargo reads beside them and an
    empty file for each target."""
    files = {posixpath.join(at, MANIFEST) for at in dirs}
    files |= {path for at in dirs for up in _above(at) for name in BESIDE
              if (root / (path := posixpath.join(up, name))).is_file()}
    for path in files:
        (tree / path).parent.mkdir(parents=True, exist_ok=True)
        (tree / path).write_bytes((root / path).read_bytes())
    for at in dirs:
        for place in places((root / at / MANIFEST).read_text(encoding="utf-8")):
            (tree / at / place).parent.mkdir(parents=True, exist_ok=True)
            (tree / at / place).touch()


def resolved(root: pathlib.Path, lock: str, dirs: set[str], env: dict | None = None) -> str:
    """The text of `lock` its manifests give, from the packages it pins; lock_resolve.Refused where they do
    not give one."""
    host = lock_resolve.CrateHost(env)
    old = (root / lock).read_bytes().decode("utf-8")
    crates = [p for p in lock_resolve.parse_lock(old).packages.values() if p.source is not None]
    foreign = sorted({f"{p.name} v{p.version}" for p in crates
                      if p.source != lock_resolve.CRATES_IO or p.checksum is None})
    if foreign:
        raise lock_resolve.Refused(f"it pins {', '.join(foreign)}, which crates.io does not give by a checksum")
    with in_scratch("lock") as made:
        tree = made / "tree"
        lay_out(root, dirs, tree)
        kept = host._crates_kept(made)
        shapes = host._shapes(kept, crates)
        lacking = [p for p in crates if p.key not in shapes]
        said = ""
        if lacking:
            said = _download(root, lock, dirs, made / "fetched", host)
            shapes.update(host._shapes(kept, lacking))
            lacking = [p for p in lacking if p.key not in shapes]
        pinned = host._pin(made, [p for p in crates if p.key in shapes], shapes)
        try:
            return host.resolve(tree, lock, old, pinned)
        except lock_resolve.Refused as err:
            if not lacking:
                raise
            # A package the manifests ask for no more may be lacking and is no matter; here one was asked for.
            named = ", ".join(f"{p.name} v{p.version}" for p in lacking)
            raise lock_resolve.Refused(f"{err} (not on this machine, and not fetched: {named}: {said})") from None


def _download(root: pathlib.Path, lock: str, dirs: set[str], tree: pathlib.Path, host) -> str:
    """The crates of `lock` downloaded into this machine's cache, and what cargo said where it did not end."""
    lay_out(root, dirs, tree)
    (tree / lock).write_bytes((root / lock).read_bytes())
    workspace = posixpath.dirname(lock)
    lock_resolve.lay_out_in_place(tree, workspace)
    run = subprocess.run(["cargo", "fetch", "--manifest-path", str(tree / workspace / MANIFEST)],
                         cwd=tree / workspace, env=host._foreign_env(), capture_output=True, text=True, check=False)
    if run.returncode == 0:
        return "cargo fetched what the manifests ask for"
    return lock_resolve.cargo_said(run.stderr, ((str(tree), "<tree>"),), host._home())


def side_by_side(one: Callable[[str], object], found: Iterable[str]) -> list:
    """`one` of each of `found`, a cargo for each core at once."""
    with concurrent.futures.ThreadPoolExecutor(max_workers=os.cpu_count() or 1) as pool:
        return list(pool.map(one, found))


def judged(root: pathlib.Path, env: dict | None = None, over: Callable = map, only: Iterable[str] = (),
           but: Iterable[str] = ()) -> tuple[int, dict[str, str], dict[str, str]]:
    """How many locks were resolved, the text of each that is another than the tree's, and why each that
    did not resolve did not; `over` is how they are gone over (`side_by_side`, or in order), and `only` and
    `but` which of them are (`chosen`)."""
    every = locks(root)
    found = {lock: every[lock] for lock in chosen(every, only, but)}
    moved: dict[str, str] = {}
    refused: dict[str, str] = {}

    def one(lock: str) -> tuple[str | None, str]:
        try:
            return resolved(root, lock, found[lock], env), ""
        except (lock_resolve.Refused, lock_resolve.Malformed) as err:
            return None, str(err)

    for lock, (text, why) in zip(found, over(one, found)):
        if text is None:
            refused[lock] = why
        elif text.encode("utf-8") != (root / lock).read_bytes():
            moved[lock] = text
    return len(found), moved, refused


def _packages(text: str) -> set[str]:
    return {f"{name} v{version}" for name, version, _ in lock_resolve.parse_lock(text).packages}


def run(write: bool, root: pathlib.Path = ROOT, env: dict | None = None, over: Callable = map,
        only: Iterable[str] = (), but: Iterable[str] = ()) -> int:
    # A name the landing moves no lock by is a mistake, and passing over it would say its lock is written.
    unknown = sorted(set(only) - set(locks(root)))
    if unknown:
        print(f"cargo-locks: FAIL -- no lock that manifests outside its directory move: {', '.join(unknown)}",
              file=sys.stderr)
        return 1
    asked, moved, refused = judged(root, env, over, only, but)
    if refused:
        # Nothing is written: a derive that fails returns the item, and half of its locks help no one.
        print("cargo-locks: FAIL -- the manifests ask for what these locks do not pin, and a version is a "
              "commit's to choose:", file=sys.stderr)
        for lock, why in refused.items():
            print(f"  - {lock}: {why}", file=sys.stderr)
        print("  Resolve each in its own directory (cargo update --workspace) and commit the lock.", file=sys.stderr)
        return 1
    for lock, text in moved.items():
        gone = sorted(_packages((root / lock).read_text(encoding="utf-8")) - _packages(text))
        what = f"{len(gone)} package(s) leave: {', '.join(gone)}" if gone else "the edges between its packages"
        print(f"cargo-locks: {lock}: {'written' if write else 'is behind its manifests'} ({what})")
        if write:
            (root / lock).write_bytes(text.encode("utf-8"))
    print(f"cargo-locks: {asked} lock(s) that manifests outside their directory move, {len(moved)} behind them")
    if moved and not write:
        print("cargo-locks: FAIL -- python3 scripts/lib/cargo_locks.py --write writes them", file=sys.stderr)
        return 1
    return 0


def shared_out(actions: dict, found: Iterable[str]) -> tuple[dict[str, list[str]], list[str]]:
    """The locks of `found` each action of bx.toml that writes locks takes, by its name, and what is wrong
    with it: a lock two take is written twice, one none takes lands behind its manifests, and an action that
    takes none names a lock that is gone."""
    found = list(found)
    out = {name: chosen(found, *asked) for name, action in sorted(actions.items()) if isinstance(action, dict)
           and (asked := parts(str(action.get("run") or ""))) is not None}
    wrong = []
    for lock in found:
        by = [f"[actions.{name}]" for name, taken in out.items() if lock in taken]
        if len(by) != 1:
            wrong.append(f"{lock}: {' and '.join(by) + ' each write it' if by else 'no action of bx.toml writes it'}")
    wrong += [f"[actions.{name}] writes none of them" for name, taken in out.items() if not taken]
    return out, wrong


def check(root: pathlib.Path = ROOT) -> int:
    """The locks of the tree, each judged in a copy of the inputs the landing's action that writes it
    declares, where a file the declaration misses is not there either."""
    decl = read_decl_toml((root / "bx.toml").read_text(encoding="utf-8"))
    actions = decl.get("actions") or {}
    every = locks(root)
    by, wrong = shared_out(actions, every)
    if wrong:
        print("cargo-locks: FAIL -- each lock is one action's to write:\n  - " + "\n  - ".join(wrong), file=sys.stderr)
        return 1
    if lost := undeclared_findings(root, actions, every):
        print("cargo-locks: FAIL -- the landing's action would judge other manifests than the tree's:\n  - "
              + "\n  - ".join(lost), file=sys.stderr)
        return 1
    return max((_check_one(root, name, actions[name].get("inputs") or [], {lock: every[lock] for lock in taken})
                for name, taken in by.items()), default=0)


def _check_one(root: pathlib.Path, action: str, inputs: list[str], want: dict[str, set[str]]) -> int:
    """The locks `want`, what `action` writes, judged in a copy of its `inputs`."""
    with in_scratch("alone") as made:
        copy = made / "tree"
        for rel in {rel for pattern in inputs for rel in files_covered(root, pattern)}:
            (copy / rel).parent.mkdir(parents=True, exist_ok=True)
            (copy / rel).write_bytes((root / rel).read_bytes())
        print(f"[actions.{action}]", end=" ", flush=True)
        return run(False, copy, over=side_by_side, only=want)


def selftest() -> int:
    import hashlib
    import json

    cases = 0

    def expect(what: str, holds: bool, got: object = "") -> None:
        nonlocal cases
        cases += 1
        if not holds:
            raise AssertionError(f"cargo-locks selftest: {what}: {got!r}")

    # Red if a target with no path of its own is looked for where nothing is, or a build script is left out.
    expect("each target is where cargo looks for it",
           places('[package]\nname = "p"\ndefault-run = "q"\nlinks = "z"\n[[bin]]\nname = "p"\n[[bin]]\nname = "q"\n'
                  '[[test]]\nname = "t"\n[dependencies]\nname = "1"\n')
           == {"src/lib.rs", "src/main.rs", "src/bin/q.rs", "tests/t.rs", "build.rs"})

    # Red if a lock is left to no action, or written by two, and nobody says so.
    one, rest = f"{WRITE_RUN} a/Cargo.lock", f"{WRITE_RUN} --but a/Cargo.lock"
    found = ["a/Cargo.lock", "b/Cargo.lock"]
    expect("an action's command says which locks it writes",
           (parts(one), parts(rest), parts(WRITE_RUN), parts("bash x.sh"), parts(f"{WRITE_RUN} --check"))
           == ((["a/Cargo.lock"], []), ([], ["a/Cargo.lock"]), ([], []), None, None))
    expect("two actions share the locks out", shared_out({"a": {"run": one}, "r": {"run": rest}, "o": {"run": "x"}}, found)
           == ({"a": ["a/Cargo.lock"], "r": ["b/Cargo.lock"]}, []))
    expect("a lock two actions write is named", shared_out({"a": {"run": one}, "r": {"run": WRITE_RUN}}, found)[1]
           == ["a/Cargo.lock: [actions.a] and [actions.r] each write it"])
    expect("an action that writes no lock is named", shared_out({"a": {"run": one}, "r": {"run": rest}}, found[1:])[1]
           == ["[actions.a] writes none of them"])
    expect("a lock no action writes is named", shared_out({"a": {"run": one}}, found)[1]
           == ["b/Cargo.lock: no action of bx.toml writes it"])

    with in_scratch("selftest") as made:
        home, root = made / "home", made / "repo"
        env = {**os.environ, "HOME": str(home), "CARGO_HOME": str(home / "cargo"), "XDG_CACHE_HOME": str(home / "cache"),
               "CARGO_NET_OFFLINE": "true"}
        for name in ("RUSTUP_HOME",):
            env[name] = os.environ.get(name) or str(pathlib.Path.home() / ".rustup")
        downloads = home / "cargo/registry/cache/crates"
        downloads.mkdir(parents=True)
        sums = {}
        for name in ("used", "gone"):
            data = lock_resolve.crate_archive(name, "1.0.0")
            (downloads / f"{name}-1.0.0.crate").write_bytes(data)
            sums[name] = hashlib.sha256(data).hexdigest()

        def tree(files: dict[str, str]) -> None:
            for path, text in files.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text, encoding="utf-8")

        def package(name: str, *deps: str) -> str:
            return f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\n' + "\n".join(deps)

        def entry(name: str, version: str, *deps: str) -> str:
            pinned = (f'source = "{lock_resolve.CRATES_IO}"\nchecksum = "{sums[name]}"\n' if name in sums else "")
            named = "dependencies = [\n" + "".join(f" {json.dumps(d)},\n" for d in deps) + "]\n" if deps else ""
            return f'\n[[package]]\nname = "{name}"\nversion = "{version}"\n{pinned}{named}'

        head = "\n".join(lock_resolve.HEADER) + "\nversion = 4\n"
        tree({"Cargo.toml": '[workspace]\nmembers = ["crates/*"]\nresolver = "2"\n', "Cargo.lock": head,
              "crates/part/Cargo.toml": package("part", 'used = "1"'),
              "away/Cargo.toml": package("away", 'part = { path = "../crates/part" }') + "\n[workspace]\n",
              "away/Cargo.lock": head + entry("away", "0.1.0", "part") + entry("gone", "1.0.0")
              + entry("part", "0.1.0", "gone", "used") + entry("used", "1.0.0"),
              "alone/Cargo.toml": package("alone", 'gone = "1"') + "\n[workspace]\n", "alone/Cargo.lock": head})
        # Red if a lock its own items keep is written here, or one that another workspace's manifest moves is not.
        expect("a lock is taken where its workspace reads a manifest from elsewhere",
               locks(root) == {"away/Cargo.lock": {"away", "crates/part", "."}}, locks(root))
        # Red if a crate of tests a package outside the workspace names is asked for by its lock, or is not said
        # to be looked at; if a member's own is left out; or if one a workspace's table names is not followed.
        tree({"Cargo.toml": '[workspace]\nmembers = ["crates/*"]\nresolver = "2"\n[workspace.dependencies]\n'
                            'held = { path = "crates/held" }\nother = { path = "crates/other" }\n'
                            '[patch.crates-io]\nused = { path = "third" }\n',
              "away2/Cargo.toml": package("away2", 'part2 = { path = "../crates/part2" }')
              + '\n[dev-dependencies]\nmine = { path = "../crates/mine" }\n[workspace]\n',
              "crates/part2/Cargo.toml": package("part2", "held.workspace = true")
              + '\n[target.\'cfg(unix)\'.dev-dependencies]\ntests = { path = "../tests" }\n[lints]\nworkspace = true\n',
              "third/Cargo.toml": package("used"),
              **{f"crates/{name}/Cargo.toml": package(name) for name in ("held", "other", "mine", "tests")}})
        by = {"away2", ".", "crates/part2", "crates/held", "crates/mine"}
        expect("a lock is resolved by no development dependency of a package outside its workspace",
               reached(root, "away2") == by, reached(root, "away2"))
        expect("and cargo looks at one in the tree", reached(root, "away2", looked=True) == by | {"crates/tests"},
               reached(root, "away2", looked=True))
        # Red if a manifest an action does not declare is not named, or one a pattern covers is.
        act = {"a": {"run": f"{WRITE_RUN} away2/Cargo.lock", "inputs": ["Cargo.toml", "away2/**", "crates/*2/Cargo.toml"]}}
        expect("a manifest an action does not declare is named", undeclared_findings(root, act, {"away2/Cargo.lock": by})
               == [f"[actions.a] inputs: crates/{name}/Cargo.toml is not among them, and away2/Cargo.lock is resolved by it"
                   for name in ("held", "mine")], undeclared_findings(root, act, {"away2/Cargo.lock": by}))
        for path in ("Cargo.toml", "away2", "third", *(f"crates/{n}" for n in ("part2", "held", "other", "mine", "tests"))):
            (shutil.rmtree if (root / path).is_dir() else pathlib.Path.unlink)(root / path)
        tree({"Cargo.toml": '[workspace]\nmembers = ["crates/*"]\nresolver = "2"\n'})
        whole = head + entry("away", "0.1.0", "part") + entry("part", "0.1.0", "used") + entry("used", "1.0.0")
        asked, moved, refused = judged(root, env)
        # Red if a package no manifest asks for stays, or anything else of the lock moves.
        expect("a package a crate no longer asks for leaves the lock",
               (asked, moved, refused) == (1, {"away/Cargo.lock": whole}, {}), (asked, moved, refused))
        # Red if a lock left out is judged, or one named that is none of these passes for written.
        expect("a lock left out is not judged", judged(root, env, but=["away/Cargo.lock"]) == (0, {}, {}))
        expect("a name that is no such lock is refused", run(True, root, env, only=["alone/Cargo.lock"]) == 1)
        expect("--check names it and writes nothing", run(False, root, env) == 1
               and "gone" in (root / "away/Cargo.lock").read_text(encoding="utf-8"))
        expect("--write writes it", run(True, root, env) == 0
               and (root / "away/Cargo.lock").read_text(encoding="utf-8") == whole)
        # Red if a lock of its manifests is written again in other bytes.
        expect("a lock that is its manifests' stays as it is", judged(root, env) == (1, {}, {}), judged(root, env))
        # Red if a derive takes a version the lock does not pin because this machine happens to hold it.
        tree({"crates/part/Cargo.toml": package("part", 'used = "1"', 'gone = "1"')})
        asked, moved, refused = judged(root, env)
        expect("a package the lock does not pin is refused by name, though the machine holds it",
               not moved and "needs" in refused.get("away/Cargo.lock", "") and "gone" in refused["away/Cargo.lock"],
               (moved, refused))
        expect("and nothing is written", run(True, root, env) == 1
               and (root / "away/Cargo.lock").read_text(encoding="utf-8") == whole)
    print(f"cargo-locks selftest: {cases} cases pass")
    return 0


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="the locks that manifests of another workspace move")
    mode = parser.add_mutually_exclusive_group(required=True)
    for name in ("--write", "--check", "--selftest"):
        mode.add_argument(name, action="store_true")
    parser.add_argument("locks", nargs="*", metavar="LOCK", help="--write: these locks, and not every one")
    parser.add_argument("--but", action="append", default=[], metavar="LOCK", help="--write: every lock but this one")
    return parser


def main(argv: list[str]) -> int:
    given = _parser().parse_args(argv)
    if not given.write and (given.locks or given.but):
        print("cargo-locks: a lock is named to --write alone", file=sys.stderr)
        return 2
    if given.selftest:
        return selftest()
    return run(True, over=side_by_side, only=given.locks, but=given.but) if given.write else check()


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
