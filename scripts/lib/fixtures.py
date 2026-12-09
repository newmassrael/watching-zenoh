#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R5007 (no register item) -- the test fixtures: built once per machine, keyed by their inputs,
and made present by the test that needs one.

A test of this tree that talks to a foreign oracle (the zenoh-pico CLI, a zenoh-pico library
built with CMake) used to find it at a path of the tree and, when it was not there, panic with
"run scripts/build-zenoh-pico-cli.sh first"; the lane that owned the test built it in a step of
its own, and declined when the step had not run. So one test could not be run by name without
the lane, and a worktree built again what another worktree of the same machine had already built
from the same source. docs/design/test-fixtures.md says what replaced that; this file is it:

* The DECLARATION (scripts/lib/fixtures.toml): each fixture's recipe, the inputs that decide what
  the recipe makes (tracked files, submodule source states, the tools it runs, the variables it
  reads), and the products a tree reads.
* The KEY: the digest of a manifest of those inputs, nothing else. Two trees whose inputs are
  equal have the same key and share one build; an input that moves is a new key, so a stale
  product is never found under the key a tree asks for.
* The STORE: <oracle store>/fixtures/<name>/<key>/ on the machine (the store root is
  oracle_store.store_root, WZ_ORACLE_STORE else the user's cache directory). An entry is built
  in place, under a lock of its key, by the recipe run with WZ_ARTIFACT_ROOT at the entry, and
  is complete when its marker holds its key; the marker is written last, so an entry a build
  left unfinished is never read and is started over by the next build of that key. Built in
  place and never moved, because a CMake build records its own absolute paths.
* ENSURE: compute the key, build the entry when the store does not hold it, and link each
  product into the tree (the artifact root, scripts/lib/artifact-root.sh) at the path the
  consumers already read. A fixture that cannot be made is an error with its reason, which the
  test or lane asking for it reports as its failure: never a skip.

The Rust door the tests go through (wz_codegen_build::ensure_fixture) and the lanes run this
same program, so a lane and a single test see one product under one key.
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import json
import os
import re
import platform
import shlex
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import artifact_root  # noqa: E402
import oracle_store  # noqa: E402
from wz_config import read_decl_toml  # noqa: E402

#: The checkout this file belongs to.
CHECKOUT = Path(__file__).resolve().parents[2]
#: The declaration.
DECL = Path(__file__).resolve().parent / "fixtures.toml"
#: The shell library whose source-state token keys a submodule (one implementation of it).
VENDORED_ORACLE = Path(__file__).resolve().parent / "vendored-oracle.sh"
SCHEMA = "wz-fixtures/1"
#: Moves every key when the way a recipe is run changes what it makes.
KEY_FORMAT = 1
KEY_LEN = 16
#: Holds the key of a complete entry; written last.
COMPLETE = ".fixture-complete"
#: The manifest the key is the digest of, kept in the entry to explain it.
MANIFEST = "fixture.json"
#: The variables a recipe sees besides those its fixture names.
BASE_ENV = ("PATH", "HOME", "LANG", "LC_ALL", "TMPDIR", "USER", "LOGNAME")
FIELDS = ("name", "store", "requires", "recipe", "inputs", "sources", "tools", "env", "passes",
          "products", "locate")
#: Where a fixture's product is kept. `fixtures`: this program's store, under the key of its inputs.
#: `oracle`: the zenohd oracle store (scripts/lib/oracle_store.py), which its recipe, build-zenohd.sh,
#: reads and fills itself under a lock and a key of its own (the pinned version and the recipe's
#: digest) and copies into the tree: copied and not linked, because the hosted jobs cache and archive
#: those directories with tar. Ensuring such a fixture runs its recipe in the tree and holds the tree
#: to its products; a second key over the same build would be a second statement of what decides it.
#: `cargo`: a build of this tree's own programs (scripts/build-wz-fixture.sh), kept where the lanes
#: that build it keep it, a cargo target directory, whose fingerprint is the key and whose lock
#: serializes two builds; ensuring it runs its recipe in the tree like an `oracle` one.
STORES = ("fixtures", "oracle", "cargo")
#: The stores whose recipe keeps the product itself and puts it in the tree.
SELF_KEPT = ("oracle", "cargo")
REQUIRED = ("name", "recipe", "inputs")


class FixtureError(Exception):
    """A fixture that could not be made or read, with the reason."""


@dataclass(frozen=True)
class Fixture:
    name: str
    store: str
    requires: tuple[str, ...]
    recipe: tuple[str, ...]
    inputs: tuple[str, ...]
    sources: tuple[str, ...]
    tools: tuple[str, ...]
    env: tuple[str, ...]
    passes: tuple[str, ...]
    products: tuple[str, ...]
    # A command that prints where the product is, for a fixture whose recipe keeps it somewhere the
    # declaration cannot name (the oracle store's entry; a cargo build whose directory is named by
    # the caller's choices): the resolver its consumers ask, so the fixture and they read one place.
    locate: tuple[str, ...] = ()


def _relative(path: str, what: str) -> str:
    p = Path(path)
    if not path or p.is_absolute() or ".." in p.parts:
        raise FixtureError(f"{what} {path!r} is not a path relative to the checkout")
    return path


def parse(text: str) -> dict[str, Fixture]:
    """The declaration's fixtures by name; a shape it does not define is refused by name."""
    try:
        doc = read_decl_toml(text)
    except ValueError as e:
        raise FixtureError(f"the declaration does not parse: {e}") from e
    if doc.get("schema") != SCHEMA:
        raise FixtureError(f"the declaration's schema is {doc.get('schema')!r}, not {SCHEMA!r}")
    unknown = set(doc) - {"schema", "fixture", "network"}
    if unknown:
        raise FixtureError(f"the declaration has keys it does not define: {sorted(unknown)}")
    out: dict[str, Fixture] = {}
    owner: dict[str, str] = {}
    _networks(doc)
    for table in doc.get("fixture", []):
        name = table.get("name")
        extra = set(table) - set(FIELDS)
        if extra:
            raise FixtureError(f"fixture {name!r} has keys the declaration does not define: {sorted(extra)}")
        missing = [f for f in REQUIRED if f not in table]
        if missing:
            raise FixtureError(f"fixture {name!r} lacks {missing}")
        if not isinstance(name, str) or not name:
            raise FixtureError(f"a fixture's name must be a non-empty string, got {name!r}")
        if name in out:
            raise FixtureError(f"fixture {name!r} is declared twice")
        store = table.get("store", "fixtures")
        if store not in STORES:
            raise FixtureError(f"fixture {name!r}: store {store!r} is not one of {list(STORES)}")
        lists = {}
        for field in FIELDS[2:]:
            value = table.get(field, [])
            if not isinstance(value, list) or not all(isinstance(v, str) and v for v in value):
                raise FixtureError(f"fixture {name!r}: {field} must be a list of non-empty strings")
            lists[field] = tuple(value)
        if not lists["recipe"]:
            raise FixtureError(f"fixture {name!r} has an empty recipe")
        if lists["locate"] and store not in SELF_KEPT:
            raise FixtureError(f"fixture {name!r}: only a fixture whose recipe keeps its product "
                               f"({' or '.join(SELF_KEPT)} store) is located by a command; this "
                               "store keeps it at its declared paths")
        if lists["locate"] and lists["products"]:
            raise FixtureError(f"fixture {name!r} names both products and a locate command: its "
                               "product is in one place")
        if not lists["products"] and not lists["locate"]:
            raise FixtureError(f"fixture {name!r} has no product")
        if store in SELF_KEPT and (lists["sources"] or lists["tools"] or lists["env"]
                                   or lists["passes"]):
            raise FixtureError(
                f"fixture {name!r} is kept in the {store} store, whose key is its own and whose "
                "recipe sees the caller's environment: sources, tools, env and passes would say "
                "nothing"
            )
        both = sorted(set(lists["env"]) & set(lists["passes"]))
        if both:
            raise FixtureError(
                f"fixture {name!r} names {both} in both env and passes: a variable either decides "
                "the product, and keys it, or only carries the recipe to bytes its inputs key"
            )
        for field in ("inputs", "sources", "products"):
            for path in lists[field]:
                _relative(path, f"fixture {name!r}: {field[:-1]}")
        for product in lists["products"]:
            if product in owner:
                raise FixtureError(f"{product} is a product of both {owner[product]!r} and {name!r}")
            owner[product] = name
        out[name] = Fixture(name=name, store=store, **lists)
    for fx in out.values():
        for needed in fx.requires:
            if needed not in out:
                raise FixtureError(f"fixture {fx.name!r} requires {needed!r}, which is not declared")
    for fx in out.values():
        _requirement_order(fx.name, out, ())
    for fx in out.values():
        for needed in fx.requires:
            if fx.store not in SELF_KEPT and out[needed].store in SELF_KEPT:
                raise FixtureError(
                    f"fixture {fx.name!r} is keyed by its requirements' keys, and {needed!r} is "
                    f"kept in the {out[needed].store} store, which gives it none"
                )
    return out


def _requirement_order(name: str, fixtures: dict[str, Fixture], path: tuple[str, ...]) -> list[str]:
    """The fixtures `name` requires, each before what requires it; a cycle is refused by name."""
    if name in path:
        raise FixtureError(f"the fixtures require each other: {' -> '.join(path + (name,))}")
    order: list[str] = []
    for needed in fixtures[name].requires:
        for each in _requirement_order(needed, fixtures, path + (name,)) + [needed]:
            if each not in order:
                order.append(each)
    return order


def load(decl: Path = DECL) -> dict[str, Fixture]:
    return parse(decl.read_text(encoding="utf-8"))


#: The program that builds a declared network, and the prefix of the function that builds each.
NETWORK_PROGRAM = "scripts/lib/netns-topology.sh"
# Set in a process that runs inside a network fixture (`netns_fixture_exec`); the Rust door's
# `NET_FIXTURE_ENV` names the same variable.
NET_FIXTURE_ENV = "WZ_NET_FIXTURE"
NETWORK_SETUP_PREFIX = "netns_net_"
#: How a test names the network it runs in (`wz_codegen_build::enter_network`).
NETWORK_USE = re.compile(r'enter_network\(\s*"([^"]*)"')


def _networks(doc: dict) -> tuple[str, ...]:
    """The declaration's networks by name. A network is a fresh network stack a test runs in,
    built for each run by `netns_net_<name>` of NETWORK_PROGRAM; it is not kept, so it has a name
    and nothing else."""
    names: list[str] = []
    for table in doc.get("network", []):
        extra = set(table) - {"name"}
        if extra:
            raise FixtureError(f"network {table.get('name')!r} has keys the declaration does not "
                               f"define: {sorted(extra)}")
        name = table.get("name")
        if not isinstance(name, str) or not re.fullmatch(r"[a-z][a-z0-9-]*", name):
            raise FixtureError(f"a network's name must be lower-case words joined by '-', got {name!r}")
        if name in names:
            raise FixtureError(f"network {name!r} is declared twice")
        names.append(name)
    return tuple(names)


def load_networks(decl: Path = DECL) -> tuple[str, ...]:
    try:
        doc = read_decl_toml(decl.read_text(encoding="utf-8"))
    except ValueError as e:
        raise FixtureError(f"the declaration does not parse: {e}") from e
    return _networks(doc)


def network_problems(networks: tuple[str, ...], program_text: str,
                     uses: dict[str, list[str]]) -> list[str]:
    """What is wrong between the declared networks, the functions that build them, and the
    networks the tests enter (`uses`: a network's name to the files that enter it)."""
    problems = []
    for name in networks:
        setup = NETWORK_SETUP_PREFIX + name.replace("-", "_")
        if not re.search(rf"^{setup}\(\)", program_text, re.M):
            problems.append(f"network {name}: {NETWORK_PROGRAM} defines no {setup}() to build it")
    for name, files in sorted(uses.items()):
        if name not in networks:
            problems.append(f"{', '.join(sorted(files))}: enters network {name!r}, which "
                            "scripts/lib/fixtures.toml does not declare")
    return problems


def network_uses(checkout: Path, tracked: set[str]) -> dict[str, list[str]]:
    """The networks the tracked Rust files enter, by name."""
    uses: dict[str, list[str]] = {}
    for rel in sorted(tracked):
        if not rel.endswith(".rs"):
            continue
        try:
            text = (checkout / rel).read_text(encoding="utf-8")
        except OSError:
            continue
        for name in NETWORK_USE.findall(text):
            uses.setdefault(name, []).append(rel)
    return uses


def store_root(environ: dict[str, str]) -> Path:
    return oracle_store.store_root(environ) / "fixtures"


def source_token(checkout: Path, rel: str) -> str:
    """The source state of a submodule, by the shell library's one construction of it."""
    run = subprocess.run(
        ["bash", "-c", 'source "$1" && vendored_oracle_git_token "$2"', "fixtures",
         str(VENDORED_ORACLE), str(checkout / rel)],
        capture_output=True, text=True,
    )
    token = run.stdout.strip()
    if run.returncode != 0 or not token:
        raise FixtureError(
            f"the source state of {rel} cannot be read: it is not a git checkout here, or git "
            "is missing (git submodule update --init " + rel + ")"
        )
    return token


def tool_line(command: str, environ: dict[str, str]) -> str:
    """The first line a tool prints about itself; it names the program a recipe runs."""
    try:
        run = subprocess.run(shlex.split(command), capture_output=True, text=True, timeout=60,
                             env={k: environ[k] for k in BASE_ENV if k in environ},
                             stdin=subprocess.DEVNULL)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise FixtureError(f"`{command}` did not run: {e}") from e
    lines = [line.strip() for line in (run.stdout + "\n" + run.stderr).splitlines() if line.strip()]
    if run.returncode != 0 or not lines:
        raise FixtureError(f"`{command}` exited {run.returncode} and named no program")
    return lines[0]


def file_digest(path: Path) -> str:
    try:
        return hashlib.sha256(path.read_bytes()).hexdigest()
    except OSError as e:
        raise FixtureError(f"input {path} cannot be read: {e}") from e


def manifest_of(fx: Fixture, checkout: Path, environ: dict[str, str],
                fixtures: dict[str, Fixture] | None = None) -> dict:
    manifest = {
        "format": KEY_FORMAT,
        "fixture": fx.name,
        "recipe": list(fx.recipe),
        "inputs": {p: file_digest(checkout / p) for p in fx.inputs},
        "sources": {s: source_token(checkout, s) for s in fx.sources},
        "tools": {t: tool_line(t, environ) for t in fx.tools},
        "env": {v: environ.get(v) for v in fx.env},
        "machine": platform.machine(),
        "system": platform.system(),
    }
    # A product built from another fixture's products is keyed by that fixture's key, as an
    # action is by its inputs' digests: a change that moves the requirement moves this one too.
    if fx.requires:
        if fixtures is None:
            raise FixtureError(f"{fx.name} requires {list(fx.requires)}, whose declarations were not given")
        manifest["requires"] = {
            r: key_of(manifest_of(fixtures[r], checkout, environ, fixtures)) for r in fx.requires
        }
    return manifest


def key_of(manifest: dict) -> str:
    text = json.dumps(manifest, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(text.encode("utf-8")).hexdigest()[:KEY_LEN]


def recipe_env(fx: Fixture, environ: dict[str, str], entry: Path) -> dict[str, str]:
    env = {k: environ[k] for k in BASE_ENV if k in environ}
    env.update({k: environ[k] for k in fx.env + fx.passes if k in environ})
    env["WZ_ARTIFACT_ROOT"] = str(entry)
    env["WZ_FIXTURE_RECIPE"] = fx.name
    return env


def _read(path: Path) -> str | None:
    try:
        return path.read_text(encoding="utf-8").strip()
    except OSError:
        return None


def _write(path: Path, text: str) -> None:
    tmp = path.with_name(f".{path.name}.{os.getpid()}")
    tmp.write_text(text, encoding="utf-8")
    os.replace(tmp, path)


def _rmtree(path: Path) -> None:
    def writable(func, p, _exc):
        os.chmod(os.path.dirname(p), stat.S_IRWXU)
        if os.path.lexists(p) and not os.path.islink(p):
            os.chmod(p, stat.S_IRWXU)
        func(p)

    shutil.rmtree(path, onerror=writable)


@contextlib.contextmanager
def locked(path: Path, log):
    import fcntl  # POSIX only, and nothing outside POSIX builds a fixture.

    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "a+", encoding="utf-8") as handle:
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            log(f"fixtures: another process holds {path.name}; waiting for its build")
            fcntl.flock(handle, fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(handle, fcntl.LOCK_UN)


def stage_requirements(fx: Fixture, fixtures: dict[str, Fixture], manifest: dict, entry: Path,
                       environ: dict[str, str]) -> list[Path]:
    """Link each requirement's products into `entry` at the paths the recipe reads them by (its
    artifact root is the entry), from the requirement entries its key names; returns the links.
    The requirements are made before this one (`ensure`), so an incomplete one is refused."""
    staged = []
    for needed, needed_key in manifest.get("requires", {}).items():
        source = store_root(environ) / needed / needed_key
        if _read(source / COMPLETE) != needed_key:
            raise FixtureError(f"{fx.name} requires {needed} (key {needed_key}), and {source} is "
                               "not a complete entry")
        for rel in fixtures[needed].products:
            link = entry / rel
            link.parent.mkdir(parents=True, exist_ok=True)
            os.symlink(source / rel, link)
            staged.append(link)
    return staged


def build(fx: Fixture, checkout: Path, environ: dict[str, str], entry: Path, manifest: dict,
          key: str, log, out, fixtures: dict[str, Fixture] | None = None) -> None:
    if entry.exists():
        log(f"fixtures: {entry} was left unfinished by an earlier build; starting it over")
        _rmtree(entry)
    entry.mkdir(parents=True)
    _write(entry / MANIFEST, json.dumps(manifest, indent=2, sort_keys=True) + "\n")
    log(f"fixtures: building {fx.name} (key {key}) into {entry}")
    started = time.monotonic()
    staged = stage_requirements(fx, fixtures or {}, manifest, entry, environ)
    try:
        rc = subprocess.run(list(fx.recipe), cwd=checkout, env=recipe_env(fx, environ, entry),
                            stdin=subprocess.DEVNULL, stdout=out, stderr=out).returncode
    except OSError as e:
        raise FixtureError(f"the recipe of {fx.name} ({' '.join(fx.recipe)}) did not start: {e}") from e
    finally:
        # The entry keeps its own products only: a link into another entry would outlive a prune
        # of that one.
        for link in staged:
            if link.is_symlink():
                link.unlink()
    if rc != 0:
        raise FixtureError(
            f"the recipe of {fx.name} ({' '.join(fx.recipe)}) exited {rc}; its output is above. "
            f"Nothing was published: the next ensure of key {key} starts it over"
        )
    missing = [p for p in fx.products if not (entry / p).exists()]
    if missing:
        raise FixtureError(
            f"the recipe of {fx.name} exited 0 and did not make {missing}: the declaration "
            "(scripts/lib/fixtures.toml) and the recipe disagree"
        )
    _write(entry / COMPLETE, key + "\n")
    log(f"fixtures: built {fx.name} (key {key}) in {time.monotonic() - started:.0f}s")


def _other_worktrees(checkout: Path) -> list[Path] | None:
    """The other worktrees of the checkout's repository; None where git cannot list them."""
    run = subprocess.run(["git", "-C", str(checkout), "worktree", "list", "--porcelain"],
                         capture_output=True, text=True)
    if run.returncode != 0:
        return None
    mine = checkout.resolve()
    trees = [Path(line[len("worktree "):]) for line in run.stdout.splitlines()
             if line.startswith("worktree ")]
    return [t for t in trees if t.resolve() != mine]


def _claimant(dest: Path, rel: str, checkout: Path, environ: dict[str, str]) -> str | None:
    """Why the product at `dest` (not a link) may be another tree's, or None when it is this one's.

    A worktree's `target` can be a link into a build directory, and two worktrees can name one:
    then a directory one of them built is at the other's path too, and removing it would remove
    the work of a session running there. So a directory is this tree's only where no other
    worktree of the repository reads the same directory at the same tree path. Under
    WZ_ARTIFACT_ROOT the caller named the root, and what is under it is the caller's."""
    if environ.get("WZ_ARTIFACT_ROOT"):
        return None
    others = _other_worktrees(checkout)
    if others is None:
        return f"git cannot list the worktrees of {checkout}, so no other tree can be ruled out"
    real = dest.resolve()
    for other in others:
        try:
            if (other / rel).resolve() == real:
                return f"the worktree {other} reads the same directory at its own {rel}"
        except OSError:
            continue
    return None


def materialize(fx: Fixture, entry: Path, checkout: Path, environ: dict[str, str]) -> list[str]:
    """Link each product into the tree at the path its consumers read; returns those relinked.

    A product that is not a link (a build a direct run of the recipe left, from before the store)
    is removed first, and only when it is this tree's (`_claimant`). Every product is judged
    before any is touched, so a refusal leaves the tree as it found it."""
    for rel in fx.products:
        dest = artifact_root.artifact(rel, environ, checkout)
        if dest.exists() and not dest.is_symlink():
            claim = _claimant(dest, rel, checkout, environ)
            if claim is not None:
                raise FixtureError(
                    f"{dest} is a build that is not a link of the fixture store, and {claim}. "
                    "Nothing was removed: remove it from the tree that owns it"
                )
    moved = []
    for rel in fx.products:
        dest = artifact_root.artifact(rel, environ, checkout)
        src = entry / rel
        if dest.is_symlink() and os.readlink(dest) == str(src):
            continue
        dest.parent.mkdir(parents=True, exist_ok=True)
        if dest.is_symlink() or dest.is_file():
            dest.unlink()
        elif dest.is_dir():
            retired = dest.with_name(f".{dest.name}.retired.{os.getpid()}")
            os.replace(dest, retired)
            _rmtree(retired)
        tmp = dest.with_name(f".{dest.name}.link.{os.getpid()}")
        if tmp.is_symlink() or tmp.exists():
            tmp.unlink()
        os.symlink(src, tmp)
        os.replace(tmp, dest)
        moved.append(rel)
    return moved


def _stderr_log(message: str) -> None:
    print(message, file=sys.stderr, flush=True)


def _present(path: Path) -> bool:
    return path.exists() or (os.name == "nt" and path.with_name(path.name + ".exe").exists())


def ensure_in_tree(fx: Fixture, checkout: Path, environ: dict[str, str], log, out) -> Path:
    """A fixture whose recipe keeps the product itself (`SELF_KEPT`): the oracle store's recipe
    copies the store's product into the tree, or builds it there under the store's lock first;
    cargo's builds it in the target directory the lanes read, or finds it fresh there. It sees the
    caller's whole environment, as a direct call would; that store keys what in it decides the
    product."""
    env = {**environ, "WZ_FIXTURE_RECIPE": fx.name}
    # Inside a network fixture nothing outside the stack is reached, so cargo is told so and says
    # which crate it would have fetched, rather than timing out on the registry.
    if environ.get(NET_FIXTURE_ENV):
        env["CARGO_NET_OFFLINE"] = "true"
    # A recipe that replaces its products in the tree (removes, then copies) must not run twice at
    # once over the same paths, so its runs over one artifact root take turns.
    lock = artifact_root.artifact(f"target/fixture-locks/{fx.name}.lock", environ, checkout)
    try:
        with locked(lock, log):
            rc = subprocess.run(list(fx.recipe), cwd=checkout, env=env, stdin=subprocess.DEVNULL,
                                stdout=out, stderr=out).returncode
    except OSError as e:
        raise FixtureError(f"the recipe of {fx.name} ({' '.join(fx.recipe)}) did not start: {e}") from e
    if rc != 0:
        raise FixtureError(f"the recipe of {fx.name} ({' '.join(fx.recipe)}) exited {rc}; its output is above")
    if fx.locate:
        return _located(fx, checkout, environ, log)
    paths = [artifact_root.artifact(p, environ, checkout) for p in fx.products]
    missing = [p for p, path in zip(fx.products, paths) if not _present(path)]
    if missing:
        raise FixtureError(
            f"the recipe of {fx.name} exited 0 and the tree lacks {missing}: the declaration "
            "(scripts/lib/fixtures.toml) and the recipe disagree"
        )
    log(f"fixtures: {fx.name} is in the tree, from the {fx.store} store")
    return paths[0]


def _located(fx: Fixture, checkout: Path, environ: dict[str, str], log) -> Path:
    """The product a located fixture's `locate` command names, held to existing."""
    try:
        run = subprocess.run(list(fx.locate), cwd=checkout, env=environ, stdin=subprocess.DEVNULL,
                             capture_output=True, text=True)
    except OSError as e:
        raise FixtureError(f"the locate command of {fx.name} did not start: {e}") from e
    lines = run.stdout.strip().splitlines()
    if run.returncode != 0 or not lines:
        raise FixtureError(f"the locate command of {fx.name} ({' '.join(fx.locate)}) exited "
                           f"{run.returncode} and named no product: {run.stderr.strip()}")
    path = Path(lines[-1])
    if not path.is_absolute():
        path = checkout / path
    if not _present(path):
        raise FixtureError(f"the recipe of {fx.name} exited 0 and its product is not at {path}, "
                           "where its locate command says it is")
    log(f"fixtures: {fx.name} is at {path}, from the {fx.store} store")
    return path


def ensure(name: str, checkout: Path = CHECKOUT, environ: dict[str, str] | None = None,
           decl: Path = DECL, log=_stderr_log, out=None) -> Path:
    """The store entry of fixture `name` for this tree's inputs, built if the store lacks it, with
    its products linked into the tree. Raises FixtureError with the reason it could not be."""
    environ = dict(os.environ) if environ is None else environ
    fixtures = load(decl)
    if name not in fixtures:
        raise FixtureError(f"no fixture is named {name!r}; {decl} declares {sorted(fixtures)}")
    fx = fixtures[name]
    for needed in _requirement_order(name, fixtures, ()):
        _ensure_one(fixtures[needed], checkout, environ, log, out, fixtures)
    return _ensure_one(fx, checkout, environ, log, out, fixtures)


def _ensure_one(fx: Fixture, checkout: Path, environ: dict[str, str], log, out,
                fixtures: dict[str, Fixture]) -> Path:
    if fx.store in SELF_KEPT:
        return ensure_in_tree(fx, checkout, environ, log, sys.stderr if out is None else out)
    manifest = manifest_of(fx, checkout, environ, fixtures)
    key = key_of(manifest)
    base = store_root(environ) / fx.name
    entry = base / key
    with locked(base / f"{key}.lock", log):
        if _read(entry / COMPLETE) == key:
            log(f"fixtures: {fx.name} (key {key}) is in the store at {entry}")
        elif environ.get(NET_FIXTURE_ENV):
            raise FixtureError(
                f"{fx.name} (key {key}) is not in the store, and this process runs in the "
                f"{environ[NET_FIXTURE_ENV]} network, which reaches nothing a recipe fetches: name "
                f"{fx.name} among the fixtures of the test's enter_network call, which makes them "
                "before the network is built"
            )
        else:
            build(fx, checkout, environ, entry, manifest, key, log, sys.stderr if out is None else out,
                  fixtures)
        linked = materialize(fx, entry, checkout, environ)
        if linked:
            log(f"fixtures: linked {len(linked)} product(s) of {fx.name} into the tree")
        # The marker's time is the entry's last use, for a prune to read.
        os.utime(entry / COMPLETE)
    return entry


def check(decl: Path = DECL, checkout: Path = CHECKOUT) -> list[str]:
    """What is wrong with the declaration against the tree; reads no store and builds nothing."""
    try:
        fixtures = load(decl)
        networks = load_networks(decl)
    except (OSError, FixtureError) as e:
        return [str(e)]
    problems = []
    tracked = set(subprocess.run(["git", "-C", str(checkout), "ls-files", "-z"], capture_output=True,
                                 text=True).stdout.split("\0"))
    program = checkout / NETWORK_PROGRAM
    problems += network_problems(networks,
                                 program.read_text(encoding="utf-8") if program.is_file() else "",
                                 network_uses(checkout, tracked))
    gitmodules = (checkout / ".gitmodules").read_text(encoding="utf-8") if (checkout / ".gitmodules").is_file() else ""
    for fx in fixtures.values():
        for path in fx.inputs:
            if path not in tracked:
                problems.append(f"{fx.name}: input {path} is not a tracked file")
        script = next((w for w in fx.recipe if w.endswith((".sh", ".py"))), None)
        if script and script not in fx.inputs:
            problems.append(f"{fx.name}: its recipe runs {script}, which is not one of its inputs")
        for read in sorted({m for w in fx.locate for m in re.findall(r"scripts/[\w./-]+\.(?:sh|py)", w)}):
            if read not in fx.inputs:
                problems.append(f"{fx.name}: its locate command reads {read}, which is not one of "
                                "its inputs")
        for source in fx.sources:
            if f"path = {source}\n" not in gitmodules + "\n":
                problems.append(f"{fx.name}: source {source} is not a submodule of .gitmodules")
        for product in fx.products:
            if not product.startswith(("target/", "crates/target/")):
                problems.append(f"{fx.name}: product {product} is not under target/ or "
                                "crates/target/, the tree's products")
    return problems


# ---- selftest ----------------------------------------------------------------------------------

_RECIPE = """#!/usr/bin/env bash
set -euo pipefail
echo run >>"$FX_RUNS"
[[ -z "${FX_FAIL:-}" ]] || exit 7
sleep "${FX_SLEEP:-0}"
mkdir -p "$WZ_ARTIFACT_ROOT/target/fx-out"
cat recipe-input.txt >"$WZ_ARTIFACT_ROOT/target/fx-out/made"
[[ -n "${FX_SKIP_PRODUCT:-}" ]] || cp "$WZ_ARTIFACT_ROOT/target/fx-out/made" "$WZ_ARTIFACT_ROOT/target/fx-made"
printf '%s\n' "${FX_PASS:-}" >"$WZ_ARTIFACT_ROOT/passed"
printf '%s\n' "${FX_UNNAMED:-}" >"$WZ_ARTIFACT_ROOT/unnamed"
"""

_DECL = """schema = "wz-fixtures/1"

[[fixture]]
name = "fx"
recipe = ["bash", "recipe.sh"]
inputs = ["recipe.sh", "recipe-input.txt"]
sources = ["vendor/sub"]
tools = ["bash --version"]
env = ["FX_FAIL", "FX_SLEEP", "FX_RUNS", "FX_SKIP_PRODUCT"]
passes = ["FX_PASS"]
products = ["target/fx-out", "target/fx-made"]
"""


def selftest() -> int:
    failures: list[str] = []
    checks = 0

    def expect(ok: bool, what: str) -> None:
        nonlocal checks
        checks += 1
        if not ok:
            failures.append(what)

    def git(cwd: Path, *args: str) -> None:
        subprocess.run(["git", "-C", str(cwd), *args], check=True, capture_output=True,
                       env={**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t",
                            "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"})

    quiet = open(os.devnull, "w", encoding="utf-8")
    messages: list[str] = []
    with tempfile.TemporaryDirectory() as td, quiet:
        base = Path(td)
        tree = base / "tree"
        sub = tree / "vendor" / "sub"
        sub.mkdir(parents=True)
        (tree / "recipe.sh").write_text(_RECIPE)
        (tree / "recipe-input.txt").write_text("one\n")
        decl = tree / "fixtures.toml"
        decl.write_text(_DECL)
        git(tree, "init", "-q")
        git(sub, "init", "-q")
        (sub / "f.c").write_text("int f;\n")
        git(sub, "add", "f.c")
        git(sub, "commit", "-q", "-m", "s")
        runs = base / "runs"
        env = {**{k: os.environ[k] for k in BASE_ENV if k in os.environ},
               "WZ_ORACLE_STORE": str(base / "store"), "FX_RUNS": str(runs)}

        def n_runs() -> int:
            return len(runs.read_text().splitlines()) if runs.exists() else 0

        def go(environ: dict[str, str]) -> Path:
            return ensure("fx", tree, environ, decl, log=messages.append, out=quiet)

        # The declaration's refusals, each by name.
        for bad, what in (
            (_DECL.replace('"wz-fixtures/1"', '"wz-fixtures/0"'), "another schema"),
            (_DECL.replace('name = "fx"', 'name = "fx"\nextra = "x"'), "an undefined key"),
            (_DECL.replace('products = ["target/fx-out", "target/fx-made"]', 'products = []'), "no product"),
            (_DECL.replace('"target/fx-made"', '"/abs"'), "an absolute product"),
            (_DECL + _DECL.split("\n", 2)[2], "a fixture declared twice"),
            (_DECL.replace('passes = ["FX_PASS"]', 'passes = ["FX_RUNS"]'), "a variable both keyed and passed"),
        ):
            try:
                parse(bad)
                expect(False, f"a declaration with {what} was accepted")
            except FixtureError:
                expect(True, "")

        # A miss: the recipe runs once, the entry is complete, its products are linked. A variable
        # the fixture passes reaches the recipe, and one it names nowhere does not.
        entry = go({**env, "FX_PASS": "carried", "FX_UNNAMED": "leaked"})
        expect(_read(entry / "passed") == "carried", "a variable the fixture passes did not reach the recipe")
        expect(_read(entry / "unnamed") == "", "a variable the fixture names nowhere reached the recipe")
        expect(n_runs() == 1, f"a miss ran the recipe {n_runs()} time(s), not once")
        expect(_read(entry / COMPLETE) == entry.name, "a built entry is not marked complete")
        made = tree / "target" / "fx-made"
        expect(made.is_symlink() and made.read_text() == "one\n",
               "a product was not linked into the tree with the recipe's content")
        expect(json.loads((entry / MANIFEST).read_text())["fixture"] == "fx",
               "the entry does not keep the manifest its key was made from")

        # A hit: nothing runs, and a link the tree lost is made again. A passed variable keys
        # nothing, so another value of it is the same entry.
        made.unlink()
        expect(go(env) == entry and n_runs() == 1, "a hit ran the recipe again")
        expect(go({**env, "FX_PASS": "another"}) == entry and n_runs() == 1,
               "another value of a passed variable moved the key")
        expect(made.is_symlink(), "a hit did not link a product the tree lacked")

        # Another tree with the same inputs reuses the entry.
        other = base / "other"
        shutil.copytree(tree, other, symlinks=True, ignore=shutil.ignore_patterns("target"))
        expect(ensure("fx", other, env, other / "fixtures.toml", log=messages.append, out=quiet) == entry
               and n_runs() == 1, "a second tree with equal inputs built again")

        # An artifact root is honoured: the link is under it, nothing in the tree.
        root = base / "artifacts"
        tree2 = base / "tree2"
        shutil.copytree(tree, tree2, symlinks=True, ignore=shutil.ignore_patterns("target"))
        ensure("fx", tree2, {**env, "WZ_ARTIFACT_ROOT": str(root)}, tree2 / "fixtures.toml",
               log=messages.append, out=quiet)
        expect((root / "target" / "fx-made").is_symlink() and not (tree2 / "target").exists(),
               "under WZ_ARTIFACT_ROOT a product was not linked under the root alone")

        # A directory a direct run left in the tree is replaced by the link.
        made.unlink()
        made.mkdir()
        (made / "old").write_text("old")
        go(env)
        expect(made.is_symlink(), "a directory left in the tree was not replaced by the link")

        # Inside a network fixture a hit is served as anywhere, and a miss is refused with the call
        # that makes the fixture before the network: the network reaches nothing a recipe fetches.
        in_net = {**env, NET_FIXTURE_ENV: "multicast-loopback"}
        expect(go(in_net) == entry and n_runs() == 1, "a hit inside a network fixture was not served")
        (tree / "recipe-input.txt").write_text("net\n")
        try:
            go(in_net)
            expect(False, "a miss inside a network fixture was built there")
        except FixtureError as e:
            expect("enter_network" in str(e) and "multicast-loopback" in str(e),
                   f"a miss inside a network does not name the network and the door's fixtures: {e}")
        expect(n_runs() == 1, "a miss inside a network fixture ran the recipe")

        # Each input moves the key: a tracked input, the submodule's state, a declared variable.
        (tree / "recipe-input.txt").write_text("two\n")
        second = go(env)
        expect(second != entry and n_runs() == 2 and made.read_text() == "two\n",
               "an edited input was served from the old entry")
        (sub / "f.c").write_text("int g;\n")
        third = go(env)
        expect(third not in (entry, second) and n_runs() == 3,
               "an uncommitted change in the submodule did not move the key")
        fourth = go({**env, "FX_SLEEP": "0.0"})
        expect(fourth != third and n_runs() == 4, "a declared variable did not move the key")

        # A recipe that fails publishes nothing, says why, and the next ensure starts over.
        failing = {**env, "FX_FAIL": "1"}
        try:
            go(failing)
            expect(False, "a failing recipe raised nothing")
        except FixtureError as e:
            expect("exited 7" in str(e), f"a failing recipe's error does not say how it ended: {e}")
        broken = store_root(env) / "fx" / key_of(manifest_of(load(decl)["fx"], tree, failing))
        expect(broken.is_dir() and _read(broken / COMPLETE) is None,
               "a failed build left an entry marked complete")
        before = n_runs()
        try:
            go(failing)
        except FixtureError:
            pass
        expect(n_runs() == before + 1, "an unfinished entry was taken for a built one")

        # A recipe that exits 0 without a declared product has failed, by name.
        try:
            go({**env, "FX_SKIP_PRODUCT": "1"})
            expect(False, "a recipe that did not make a product passed")
        except FixtureError as e:
            expect("target/fx-made" in str(e), f"the missing product is not named: {e}")

        # Two processes asking for one key at once: one builds, the other waits and reuses it.
        concurrent = {**env, "FX_SLEEP": "1"}
        before = n_runs()
        argv = [sys.executable, str(Path(__file__).resolve()), "--decl", str(decl), "--checkout",
                str(tree), "ensure", "fx"]
        procs = [subprocess.Popen(argv, env=concurrent, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, text=True) for _ in range(2)]
        paths = [p.communicate(timeout=120)[0].strip() for p in procs]
        expect(all(p.returncode == 0 for p in procs), "a concurrent ensure failed")
        expect(n_runs() == before + 1, f"two concurrent ensures ran the recipe {n_runs() - before} times")
        expect(len(set(paths)) == 1 and paths[0], f"two concurrent ensures named different entries: {paths}")

        # A fixture kept in the oracle store: its recipe runs in the tree, every time, and the tree is
        # held to its products; a key of this store would be a second one, so none is taken.
        (tree / "oracle.sh").write_text(
            'echo run >>"$FX_RUNS"\n[[ -n "${FX_SKIP_PRODUCT:-}" ]] && exit 0\n'
            'r="${WZ_ARTIFACT_ROOT:-.}"\nmkdir -p "$r/target/or"\n'
            'echo "$WZ_FIXTURE_RECIPE" >"$r/target/or/bin"\n'
            'echo "${CARGO_NET_OFFLINE:-}" >"$r/target/or/offline"\n'
        )
        odecl = tree / "oracle.toml"
        odecl.write_text('schema = "wz-fixtures/1"\n\n[[fixture]]\nname = "or"\nstore = "oracle"\n'
                         'recipe = ["bash", "oracle.sh"]\ninputs = ["oracle.sh"]\n'
                         'products = ["target/or/bin"]\n')
        before = n_runs()
        got = ensure("or", tree, env, odecl, log=messages.append, out=quiet)
        expect(got == tree / "target" / "or" / "bin" and got.read_text() == "or\n",
               "an oracle-store fixture's recipe did not run in the tree with its name")
        ensure("or", tree, env, odecl, log=messages.append, out=quiet)
        expect(n_runs() == before + 2, "an oracle-store fixture's recipe was not run on each ensure")
        offline = tree / "target" / "or" / "offline"
        expect(offline.read_text() == "\n", "a recipe outside any network was told to stay offline")
        ensure("or", tree, {**env, NET_FIXTURE_ENV: "multicast-loopback"}, odecl, log=messages.append,
               out=quiet)
        expect(offline.read_text() == "true\n",
               "a self-kept recipe inside a network fixture was not told to keep cargo offline")
        (tree / "target" / "or" / "bin").unlink()
        try:
            ensure("or", tree, {**env, "FX_SKIP_PRODUCT": "1"}, odecl, log=messages.append, out=quiet)
            expect(False, "an oracle-store recipe that left no product passed")
        except FixtureError as e:
            expect("target/or/bin" in str(e), f"the missing product is not named: {e}")
        try:
            parse(odecl.read_text().replace('products', 'env = ["X"]\nproducts'))
            expect(False, "an oracle-store fixture with a key input of this store was accepted")
        except FixtureError:
            expect(True, "")
        try:
            parse(odecl.read_text().replace('products', 'passes = ["X"]\nproducts'))
            expect(False, "an oracle-store fixture that passes a variable was accepted")
        except FixtureError:
            expect(True, "")

        # Two processes ensuring one in-tree fixture at once: its recipe runs take turns, so one
        # never removes what the other is writing.
        (tree / "turns.sh").write_text(
            'echo start >>"$FX_RUNS"\nsleep 1\necho end >>"$FX_RUNS"\n'
            'mkdir -p target/tn\necho t >target/tn/bin\n'
        )
        tdecl = tree / "turns.toml"
        tdecl.write_text('schema = "wz-fixtures/1"\n\n[[fixture]]\nname = "tn"\nstore = "cargo"\n'
                         'recipe = ["bash", "turns.sh"]\ninputs = ["turns.sh"]\n'
                         'products = ["target/tn/bin"]\n')
        mark = n_runs()
        targv = [sys.executable, str(Path(__file__).resolve()), "--decl", str(tdecl), "--checkout",
                 str(tree), "ensure", "tn"]
        tprocs = [subprocess.Popen(targv, env=env, stdout=subprocess.DEVNULL,
                                   stderr=subprocess.DEVNULL) for _ in range(2)]
        for p in tprocs:
            p.wait(timeout=120)
        order = runs.read_text().splitlines()[mark:]
        expect(all(p.returncode == 0 for p in tprocs) and order == ["start", "end", "start", "end"],
               f"two in-tree recipe runs overlapped: {order}")

        # A fixture whose recipe keeps its product where the declaration cannot name it is located
        # by the command its consumers use, in either store whose recipe keeps its product; one
        # whose command names a missing file has failed, by name.
        (tree / "kept.sh").write_text('mkdir -p "$FX_KEPT"\necho k >"$FX_KEPT/bin"\n')
        kdecl = tree / "kept.toml"
        kdecl.write_text('schema = "wz-fixtures/1"\n\n[[fixture]]\nname = "kp"\nstore = "oracle"\n'
                         'recipe = ["bash", "kept.sh"]\ninputs = ["kept.sh"]\n'
                         'locate = ["bash", "-c", "echo \\"$FX_KEPT/bin\\""]\n')
        kept = base / "kept-store"
        got = ensure("kp", tree, {**env, "FX_KEPT": str(kept)}, kdecl, log=messages.append, out=quiet)
        expect(got == kept / "bin", f"a located fixture returned {got}, not where its command said")
        cdecl = tree / "kept-cargo.toml"
        cdecl.write_text(kdecl.read_text().replace('store = "oracle"', 'store = "cargo"'))
        (kept / "bin").unlink()
        got = ensure("kp", tree, {**env, "FX_KEPT": str(kept)}, cdecl, log=messages.append, out=quiet)
        expect(got == kept / "bin", f"a located cargo fixture returned {got}, not where its command said")
        try:
            (kept / "bin").unlink()
            (tree / "kept.sh").write_text("true\n")
            ensure("kp", tree, {**env, "FX_KEPT": str(kept)}, kdecl, log=messages.append, out=quiet)
            expect(False, "a located fixture whose product is absent passed")
        except FixtureError as e:
            expect("where its locate command says" in str(e), f"the absent located product is not named: {e}")
        for bad, what in (
            (kdecl.read_text().replace('store = "oracle"', 'store = "fixtures"'), "a located fixture in the store that keeps its products at their paths"),
            (kdecl.read_text().replace('locate =', 'products = ["target/x"]\nlocate ='), "both products and locate"),
        ):
            try:
                parse(bad)
                expect(False, f"a declaration with {what} was accepted")
            except FixtureError:
                expect(True, "")

        # A network is declared by name alone, once; a test may enter only a declared one, and a
        # declared one is built by its function.
        net_decl = 'schema = "wz-fixtures/1"\n\n[[network]]\nname = "multicast-loopback"\n'
        expect(_networks(read_decl_toml(net_decl)) == ("multicast-loopback",), "a declared network was not read")
        for bad, what in (
            (net_decl + '\n[[network]]\nname = "multicast-loopback"\n', "a network declared twice"),
            (net_decl.replace('name = "multicast-loopback"', 'name = "Multicast loopback"'), "a network named with spaces"),
            (net_decl + 'setup = "x"\n', "a network with a key the declaration does not define"),
        ):
            try:
                parse(bad)
                expect(False, f"a declaration with {what} was accepted")
            except FixtureError:
                expect(True, "")
        program_text = "netns_net_multicast_loopback() {\n    :\n}\n"
        expect(network_problems(("multicast-loopback",), program_text,
                                {"multicast-loopback": ["a.rs"]}) == [],
               "a declared, built and entered network was refused")
        expect(any("defines no netns_net_raw_ethernet" in p for p in
                   network_problems(("raw-ethernet",), program_text, {})),
               "a network no function builds was accepted")
        expect(any("does not declare" in p for p in
                   network_problems(("multicast-loopback",), program_text, {"raw-ethernet": ["b.rs"]})),
               "a test entering an undeclared network was accepted")

        # A fixture's requirements are made first, each once, in order; a requirement that is not
        # declared, or two fixtures that require each other, are refused by name.
        rdecl = tree / "requires.toml"
        rdecl.write_text(odecl.read_text().replace('store = "oracle"', 'store = "cargo"\nrequires = ["fx"]')
                         + "\n" + _DECL.split("\n", 2)[2])
        made.unlink()
        before = n_runs()
        ensure("or", tree, env, rdecl, log=messages.append, out=quiet)
        expect(made.is_symlink() and n_runs() == before + 1,
               "a required fixture was not made before the fixture that requires it")
        for bad, what in (
            (rdecl.read_text().replace('requires = ["fx"]', 'requires = ["absent"]'), "an undeclared requirement"),
            (rdecl.read_text().replace('name = "fx"', 'name = "fx"\nrequires = ["or"]'), "a cycle"),
        ):
            try:
                parse(bad)
                expect(False, f"a declaration with {what} was accepted")
            except FixtureError as e:
                expect("absent" in str(e) or "->" in str(e), f"{what} is not named: {e}")

        # A store fixture built from another's products: the recipe reads them at their own paths
        # under its entry, the entry keeps none of them afterwards, and the requirement's key is in
        # its key, so an input of the requirement moves both.
        (tree / "derive.sh").write_text(
            'echo run >>"$FX_RUNS"\nmkdir -p "$WZ_ARTIFACT_ROOT/target/dv"\n'
            'cat "$WZ_ARTIFACT_ROOT/target/fx-made" >"$WZ_ARTIFACT_ROOT/target/dv/from"\n'
        )
        ddecl = tree / "derive.toml"
        ddecl.write_text(_DECL + '\n[[fixture]]\nname = "dv"\nrequires = ["fx"]\n'
                         'recipe = ["bash", "derive.sh"]\ninputs = ["derive.sh"]\n'
                         'products = ["target/dv"]\n')
        try:
            dv = ensure("dv", tree, env, ddecl, log=messages.append, out=quiet)
        except FixtureError as e:
            dv = base / "unbuilt"
            expect(False, f"a fixture built from another's products was not made: {e}")
        expect(_read(dv / "target" / "dv" / "from") == _read(tree / "recipe-input.txt"),
               "a requiring recipe did not read its requirement's product at its path")
        expect(not (dv / "target" / "fx-made").is_symlink() and not (dv / "target" / "fx-out").exists(),
               "a requiring entry kept a link into its requirement's entry")
        fx_key = key_of(manifest_of(load(ddecl)["fx"], tree, env))
        expect(json.loads(_read(dv / MANIFEST) or "{}").get("requires") == {"fx": fx_key},
               "a requiring fixture's key does not carry its requirement's key")
        (tree / "recipe-input.txt").write_text("three\n")
        try:
            dv2 = ensure("dv", tree, env, ddecl, log=messages.append, out=quiet)
        except FixtureError as e:
            dv2 = dv
            expect(False, f"a fixture built from another's products was not made again: {e}")
        expect(dv2 != dv and _read(dv2 / "target" / "dv" / "from") == "three",
               "an input of the requirement did not move the key of what requires it")
        try:
            parse(ddecl.read_text() + '\n[[fixture]]\nname = "cg"\nstore = "cargo"\n'
                  'recipe = ["bash", "derive.sh"]\ninputs = ["derive.sh"]\nproducts = ["target/cg"]\n'
                  '\n[[fixture]]\nname = "kx"\nrequires = ["cg"]\nrecipe = ["bash", "derive.sh"]\n'
                  'inputs = ["derive.sh"]\nproducts = ["target/kx"]\n')
            expect(False, "a store fixture requiring a fixture its store does not key was accepted")
        except FixtureError as e:
            expect("gives it none" in str(e), f"the unkeyable requirement is not named: {e}")

        # A directory at a product's path that another worktree of the repository reads at its own
        # path (both trees' `target` link one build directory) is that tree's too: refused, and
        # nothing in it or beside it is touched. Once no other tree reads it, it is replaced.
        mine = base / "mine"
        mine.mkdir()
        for name in ("recipe.sh", "recipe-input.txt", "fixtures.toml"):
            shutil.copy(tree / name, mine / name)
        shutil.copytree(sub, mine / "vendor" / "sub", symlinks=True)
        git(mine, "init", "-q")
        git(mine, "add", "recipe.sh")
        git(mine, "commit", "-q", "-m", "m")
        peer = base / "peer"
        git(mine, "worktree", "add", "-q", "-b", "peer", str(peer))
        shared = base / "shared-target"
        (shared / "fx-made").mkdir(parents=True)
        (shared / "fx-made" / "work").write_text("a session's build")
        (mine / "target").symlink_to(shared)
        (peer / "target").symlink_to(shared)
        try:
            ensure("fx", mine, env, mine / "fixtures.toml", log=messages.append, out=quiet)
            expect(False, "a directory another worktree reads was replaced")
        except FixtureError as e:
            expect(str(peer) in str(e), f"the refusal does not name the tree that reads it: {e}")
        expect((shared / "fx-made" / "work").read_text() == "a session's build"
               and not (shared / "fx-made").is_symlink(),
               "a refused ensure touched the directory another worktree reads")
        expect(not (shared / "fx-out").exists(),
               "a refused ensure linked a product before it judged them all")
        (peer / "target").unlink()
        ensure("fx", mine, env, mine / "fixtures.toml", log=messages.append, out=quiet)
        expect((shared / "fx-made").is_symlink(),
               "a directory no other worktree reads was not replaced by the link")

        # An unknown fixture is refused by name.
        try:
            ensure("absent", tree, env, decl, log=messages.append, out=quiet)
            expect(False, "an undeclared fixture was ensured")
        except FixtureError as e:
            expect("absent" in str(e), "the refusal does not name the fixture asked for")

    for f in failures:
        print(f"fixtures: selftest FAIL: {f}")
    if failures:
        return 1
    print(f"fixtures: selftest OK ({checks} properties driven)")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(prog="fixtures.py", description=__doc__.split("\n\n")[0])
    ap.add_argument("--selftest", action="store_true", help="drive the store against a temporary one")
    ap.add_argument("--check", action="store_true", help="hold the declaration to the tree")
    ap.add_argument("--decl", type=Path, default=DECL, help=argparse.SUPPRESS)
    ap.add_argument("--checkout", type=Path, default=CHECKOUT, help=argparse.SUPPRESS)
    sub = ap.add_subparsers(dest="command")
    p_ensure = sub.add_parser("ensure", help="make a fixture present in this tree; prints its entry")
    p_ensure.add_argument("name")
    p_key = sub.add_parser("key", help="print a fixture's key and the manifest it is the digest of")
    p_key.add_argument("name")
    args = ap.parse_args()

    if args.selftest:
        return selftest()
    if args.check:
        problems = check(args.decl, args.checkout)
        for p in problems:
            print(f"fixtures: FAIL {p}")
        if problems:
            return 1
        print(f"fixtures: OK ({len(load(args.decl))} fixture(s) declared, each held to the tree)")
        return 0
    try:
        if args.command == "ensure":
            print(ensure(args.name, args.checkout, decl=args.decl))
            return 0
        if args.command == "key":
            fx = load(args.decl).get(args.name)
            if fx is None:
                raise FixtureError(f"no fixture is named {args.name!r}")
            if fx.store in SELF_KEPT:
                raise FixtureError(f"{fx.name} is kept in the {fx.store} store, which keys it itself")
            manifest = manifest_of(fx, args.checkout, dict(os.environ), load(args.decl))
            print(key_of(manifest))
            print(json.dumps(manifest, indent=2, sort_keys=True))
            return 0
    except FixtureError as e:
        # On both streams: standard output is the answer a caller reads (the Rust door reads the
        # reason there), standard error the log a person reads.
        print(f"fixtures: FAIL {e}", flush=True)
        print(f"fixtures: FAIL {e}", file=sys.stderr)
        return 1
    ap.print_help()
    return 2


if __name__ == "__main__":
    sys.exit(main())
