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
  place and never moved, because a CMake build records its own absolute paths. A build that adds an
  entry lets go of those used least recently past the store's limit (`trim`): a key no tree asks for
  any more is asked for by none again, and one let go is built again.
* ENSURE: compute the key, build the entry when the store does not hold it, and link each
  product into the tree (the artifact root, scripts/lib/artifact-root.sh) at the path the
  consumers already read. A fixture that cannot be made is an error with its reason, which the
  test or lane asking for it reports as its failure: never a skip.

The Rust door the tests go through (wz_codegen_build::ensure_fixture) and the lanes run this
same program, so a lane and a single test see one product under one key.
"""

from __future__ import annotations

import argparse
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
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Protocol

sys.path.insert(0, str(Path(__file__).resolve().parent))
import artifact_root  # noqa: E402
import oracle_store  # noqa: E402
import plan_store  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402
from jobserver import without_jobserver  # noqa: E402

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
#: The name of the store's limit in `plan_store.LIMITS`.
LIMIT = "fixtures"
#: An entry used within this many seconds is not let go of: a test may be reading it through its tree's
#: links, which hold no lock. An unfinished one is not either, since its build may still run.
IN_USE_SECS = 86400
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
#: A recipe that reaches past the machine (a download, a clone) says so with `fetches = true`: it
#: cannot run inside a network fixture, whose stack reaches nothing past itself, and a recipe that
#: builds from the tree and its submodules can. The declaration is held to the recipe's own text
#: and the scripts it runs, its script inputs (`fetch_problem`), so neither side can say one
#: thing while the scripts do another.
FLAGS = ("fetches",)
#: A line of a recipe script that reaches past the machine: a command, not a message naming one.
FETCH_COMMAND = re.compile(
    r"^[ \t]*(?:if[ \t]+(?:![ \t]+)?)?(?:curl|wget|git(?:[ \t]+-C[ \t]+\S+)?[ \t]+(?:clone|fetch))\b", re.M)


#: What `--check` reads of the tree, so a landing that moves one of them runs it first
#: (scripts/lib/changed_gate_selftests.py): a test's door is judged wherever the test is. Of the
#: scripts it opens the recipes' inputs and the network program, by name: the others say nothing to it.
ARM_READS = {
    "--check": (
        "**/*.rs",
        "scripts/lib/fixtures.toml",
        "scripts/build-sce.sh",
        "scripts/build-wz-fixture.sh",
        "scripts/build-zenoh-pico-cli.sh",
        "scripts/build-zenohd.sh",
        "scripts/install-mbedtls.sh",
        "scripts/install-rust-toolchain.sh",
        "scripts/install-zenoh-c-arm.sh",
        "scripts/install-zenoh-c.sh",
        "scripts/lib/artifact-root.sh",
        "scripts/lib/decl_toml.py",
        "scripts/lib/ensure_zenohd_at_pin.py",
        "scripts/lib/lane-forms.sh",
        "scripts/lib/lane_forms.py",
        "scripts/lib/netns-topology.sh",
        "scripts/lib/oracle_pin_gate.py",
        "scripts/lib/oracle_store.py",
        "scripts/lib/row_table.py",
        "scripts/lib/sce-codegen-oracle.sh",
        "scripts/lib/sce-codegen-store.sh",
        "scripts/lib/upstream_release_distance.py",
        "scripts/lib/vendored-oracle.sh",
        "scripts/lib/wz-builds.sh",
        "scripts/lib/wz_config.py",
        "scripts/lib/wz_package.py",
        "scripts/lib/zenoh-c-oracle-arm.sh",
        "scripts/lib/zenohd_recipe.py",
        "scripts/pico-additional-forms.sh",
        "scripts/zenoh-c-opaque-tables.sh",
        ".gitmodules",
    ),
}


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
    fetches: bool = False


def _relative(path: str, what: str) -> str:
    p = Path(path)
    # The declaration's own components, below its anchor (none for a relative path).
    if not path or p.is_absolute() or ".." in p.relative_to(p.anchor).parts:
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
        extra = set(table) - set(FIELDS) - set(FLAGS)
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
        fetches = table.get("fetches", False)
        if not isinstance(fetches, bool):
            raise FixtureError(f"fixture {name!r}: fetches must be true or false")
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
        out[name] = Fixture(name=name, store=store, fetches=fetches, **lists)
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
#: The network a lane runs every test in, which a door leaves for its own (NETNS_BASE_NETWORK of
#: NETWORK_PROGRAM, BASE_NETWORK of the Rust door).
BASE_NETWORK = "isolated"
#: How a test names the network it runs in (`wz_codegen_build::enter_network`).
#: The call a door is, as a reader that lists candidate files before it parses them searches for it.
NETWORK_CALL = "enter_network"
NETWORK_USE = re.compile(r'enter_network\(\s*"([^"]*)"')
#: A door as a test states it: the network, then the test by the function it is.
NETWORK_DOOR = re.compile(
    r'enter_network\(\s*"([^"]*)"\s*,\s*&\s*(?:[\w:]+::)?libtest_name!\(\s*(\w+)\s*\)')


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


@dataclass(frozen=True)
class NetworkDoor:
    """One test's door to a network, read from the source of the test."""

    network: str
    #: The source, a path of the tree under `crates/<crate>/`.
    path: str
    #: The test's function, which the door names (`libtest_name!`).
    test: str

    @property
    def crate(self) -> str:
        return self.path.split("/")[1]

    @property
    def stem(self) -> str:
        return Path(self.path).stem

    @property
    def module(self) -> str | None:
        """The module path of a library source (`src/a/b.rs` is `a::b`), by which a library
        test's name begins; None for a source of an integration test target."""
        parts = self.path.split("/")
        if len(parts) < 4 or parts[2] != "src":
            return None
        module = parts[3:]
        module[-1] = module[-1].removesuffix(".rs")
        if module[-1] in ("lib", "main", "mod"):
            module.pop()
        return "::".join(module)


def _code(text: str) -> str:
    """`text` without its comment lines, where a door written as an example enters nothing."""
    return "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))


def network_sources(checkout: Path, paths) -> dict[str, str]:
    """The code of the Rust files among `paths` that name the door, by path."""
    sources = {}
    for rel in sorted(paths):
        if not rel.endswith(".rs"):
            continue
        try:
            text = (checkout / rel).read_text(encoding="utf-8")
        except OSError:
            continue
        if NETWORK_CALL in text:
            sources[rel] = _code(text)
    return sources


def network_uses(sources: dict[str, str]) -> dict[str, list[str]]:
    """The networks the Rust files of `sources` enter, by name."""
    uses: dict[str, list[str]] = {}
    for rel, text in sources.items():
        for name in NETWORK_USE.findall(text):
            uses.setdefault(name, []).append(rel)
    return uses


def doors_in(texts: dict[str, str]) -> list[NetworkDoor]:
    """The doors the Rust sources `texts` (by path under `crates/`) hold, each with the test it
    lets in: what a lane that runs one of those tests asks of a machine (a stack of its own,
    scripts/lib/runci_plan.py). The texts are any tree's: a commit's, the index's, a checkout's."""
    return [NetworkDoor(network, rel, test)
            for rel, text in sorted(texts.items()) if rel.startswith("crates/") and rel.endswith(".rs")
            for network, test in NETWORK_DOOR.findall(_code(text))]


def network_doors(checkout: Path, paths) -> list[NetworkDoor]:
    """`doors_in` of the files among `paths` as the checkout holds them."""
    return doors_in({rel: (checkout / rel).read_text(encoding="utf-8")
                     for rel in paths if rel.endswith(".rs") and (checkout / rel).is_file()})


def door_problems(sources: dict[str, str]) -> list[str]:
    """A door that does not name its test by `libtest_name!`, as one inside a macro that is given the
    test does not: no reader can tell which test a lane must give a stack of its own."""
    problems = []
    for rel, text in sources.items():
        unnamed = len(NETWORK_USE.findall(text)) - len(NETWORK_DOOR.findall(text))
        if unnamed:
            problems.append(f"{rel}: {unnamed} enter_network call(s) name no test by libtest_name!, "
                            "so the lane that runs it cannot be told it needs a network stack")
    return problems


@dataclass(frozen=True)
class Captured:
    """What a program the store asked a question of answered."""

    returncode: int
    stdout: str
    stderr: str


class Host(Protocol):
    """The facts the store reads from the machine: the programs it runs (a recipe, the command
    that locates a product, git, a tool asked its version) and the clock its log reads. What
    judges them takes a host, so the selftest hands the judgement a host of its own and runs no
    program and reads no clock (docs/deterministic-tests.md section 10); `SystemHost` is the
    machine's, and only `main` makes one."""

    def run(self, argv: list[str], cwd: Path, env: dict[str, str], out) -> int:
        """Runs a program to its end with no input, its output to `out`; its exit status.
        Raises OSError when it cannot start."""

    def capture(self, argv: list[str], cwd: Path | None = None, env: dict[str, str] | None = None,
                timeout: float | None = None) -> Captured:
        """Runs a program to its end with no input and keeps its output. Raises OSError when it
        cannot start or does not end within `timeout` seconds."""

    def now(self) -> float:
        """Seconds on a clock that only moves forward, for a log to say how long a build took."""

    def wait(self, seconds: float) -> None:
        """Lets `seconds` pass, between two tries of a lock another process holds."""


def child_env(env: dict[str, str] | None) -> dict[str, str]:
    """What a program is started with: `env`, else this process's, without a jobserver it is not handed. A test
    asks for its fixture under a cargo that names one, and the recipe's cargo is not that one's child."""
    return without_jobserver(os.environ if env is None else env)


class SystemHost:
    """The machine's programs and clock."""

    def run(self, argv: list[str], cwd: Path, env: dict[str, str], out) -> int:
        return subprocess.run(oracle_store.native_argv(argv, os.name, shutil.which), cwd=cwd, env=child_env(env),
                              stdin=subprocess.DEVNULL, stdout=out, stderr=out).returncode

    def capture(self, argv: list[str], cwd: Path | None = None, env: dict[str, str] | None = None,
                timeout: float | None = None) -> Captured:
        try:
            run = subprocess.run(oracle_store.native_argv(argv, os.name, shutil.which), cwd=cwd, env=child_env(env),
                                 stdin=subprocess.DEVNULL, capture_output=True, text=True,
                                 timeout=timeout)
        except subprocess.TimeoutExpired as e:
            raise OSError(f"no end within {timeout}s") from e
        return Captured(run.returncode, run.stdout, run.stderr)

    def now(self) -> float:
        return time.monotonic()

    def wait(self, seconds: float) -> None:
        time.sleep(seconds)


def store_root(environ: dict[str, str]) -> Path:
    return oracle_store.store_root(environ) / "fixtures"


def source_token(checkout: Path, rel: str, host: Host) -> str:
    """The source state of a submodule, by the shell library's one construction of it."""
    try:
        run = host.capture(["bash", "-c", 'source "$1" && vendored_oracle_git_token "$2"', "fixtures",
                            str(VENDORED_ORACLE), str(checkout / rel)])
    except OSError as e:
        raise FixtureError(f"the source state of {rel} cannot be read: bash did not run: {e}") from e
    token = run.stdout.strip()
    if run.returncode != 0 or not token:
        raise FixtureError(
            f"the source state of {rel} cannot be read: it is not a git checkout here, or git "
            "is missing (git submodule update --init " + rel + ")"
        )
    return token


def tool_line(command: str, environ: dict[str, str], host: Host) -> str:
    """The first line a tool prints about itself; it names the program a recipe runs."""
    try:
        run = host.capture(shlex.split(command), env={k: environ[k] for k in BASE_ENV if k in environ},
                           timeout=60)
    except OSError as e:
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


def manifest_of(fx: Fixture, checkout: Path, environ: dict[str, str], host: Host,
                fixtures: dict[str, Fixture] | None = None) -> dict:
    manifest = {
        "format": KEY_FORMAT,
        "fixture": fx.name,
        "recipe": list(fx.recipe),
        "inputs": {p: file_digest(checkout / p) for p in fx.inputs},
        "sources": {s: source_token(checkout, s, host) for s in fx.sources},
        "tools": {t: tool_line(t, environ, host) for t in fx.tools},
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
            r: key_of(manifest_of(fixtures[r], checkout, environ, host, fixtures)) for r in fx.requires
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


def locked(path: Path, log, host: Host):
    """Holds the lock of `path` (`oracle_store.locked`), the one build at a time of what it names."""
    return oracle_store.locked(
        path, f"fixtures: another process holds {path.name}; waiting for its build", log, host.wait)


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
          key: str, log, out, host: Host, fixtures: dict[str, Fixture] | None = None) -> None:
    if entry.exists():
        log(f"fixtures: {entry} was left unfinished by an earlier build; starting it over")
        _rmtree(entry)
    entry.mkdir(parents=True)
    _write(entry / MANIFEST, json.dumps(manifest, indent=2, sort_keys=True) + "\n")
    log(f"fixtures: building {fx.name} (key {key}) into {entry}")
    started = host.now()
    staged = stage_requirements(fx, fixtures or {}, manifest, entry, environ)
    try:
        rc = host.run(list(fx.recipe), checkout, recipe_env(fx, environ, entry), out)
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
    log(f"fixtures: built {fx.name} (key {key}) in {host.now() - started:.0f}s")


def _other_worktrees(checkout: Path, host: Host) -> list[Path] | None:
    """The other worktrees of the checkout's repository; None where git cannot list them."""
    try:
        run = host.capture(["git", "-C", str(checkout), "worktree", "list", "--porcelain"])
    except OSError:
        return None
    if run.returncode != 0:
        return None
    mine = checkout.resolve()
    trees = [Path(line[len("worktree "):]) for line in run.stdout.splitlines()
             if line.startswith("worktree ")]
    return [t for t in trees if t.resolve() != mine]


def _claimant(dest: Path, rel: str, checkout: Path, environ: dict[str, str], host: Host) -> str | None:
    """Why the product at `dest` (not a link) may be another tree's, or None when it is this one's.

    A worktree's `target` can be a link into a build directory, and two worktrees can name one:
    then a directory one of them built is at the other's path too, and removing it would remove
    the work of a session running there. So a directory is this tree's only where no other
    worktree of the repository reads the same directory at the same tree path. Under
    WZ_ARTIFACT_ROOT the caller named the root, and what is under it is the caller's."""
    if environ.get("WZ_ARTIFACT_ROOT"):
        return None
    others = _other_worktrees(checkout, host)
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


def materialize(fx: Fixture, entry: Path, checkout: Path, environ: dict[str, str], host: Host) -> list[str]:
    """Link each product into the tree at the path its consumers read; returns those relinked.

    A product that is not a link (a build a direct run of the recipe left, from before the store)
    is removed first, and only when it is this tree's (`_claimant`). Every product is judged
    before any is touched, so a refusal leaves the tree as it found it."""
    for rel in fx.products:
        dest = artifact_root.artifact(rel, environ, checkout)
        if dest.exists() and not dest.is_symlink():
            claim = _claimant(dest, rel, checkout, environ, host)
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


def ensure_in_tree(fx: Fixture, checkout: Path, environ: dict[str, str], log, out, host: Host) -> Path:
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
        with locked(lock, log, host):
            rc = host.run(list(fx.recipe), checkout, env, out)
    except OSError as e:
        raise FixtureError(f"the recipe of {fx.name} ({' '.join(fx.recipe)}) did not start: {e}") from e
    if rc != 0:
        why = f"the recipe of {fx.name} ({' '.join(fx.recipe)}) exited {rc}; its output is above"
        if environ.get(NET_FIXTURE_ENV) and fx.fetches:
            why += "; " + _unreachable(fx.name, environ[NET_FIXTURE_ENV])
        raise FixtureError(why)
    if fx.locate:
        return _located(fx, checkout, environ, log, host)
    paths = [artifact_root.artifact(p, environ, checkout) for p in fx.products]
    missing = [p for p, path in zip(fx.products, paths) if not _present(path)]
    if missing:
        raise FixtureError(
            f"the recipe of {fx.name} exited 0 and the tree lacks {missing}: the declaration "
            "(scripts/lib/fixtures.toml) and the recipe disagree"
        )
    log(f"fixtures: {fx.name} is in the tree, from the {fx.store} store")
    return paths[0]


def _located(fx: Fixture, checkout: Path, environ: dict[str, str], log, host: Host) -> Path:
    """The product a located fixture's `locate` command names, held to existing."""
    try:
        run = host.capture(list(fx.locate), cwd=checkout, env=environ)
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


def ensure(name: str, host: Host, checkout: Path = CHECKOUT, environ: dict[str, str] | None = None,
           decl: Path = DECL, log=_stderr_log, out=None) -> Path:
    """The store entry of fixture `name` for this tree's inputs, built if the store lacks it, with
    its products linked into the tree. Raises FixtureError with the reason it could not be."""
    environ = dict(os.environ) if environ is None else environ
    fixtures = load(decl)
    if name not in fixtures:
        raise FixtureError(f"no fixture is named {name!r}; {decl} declares {sorted(fixtures)}")
    fx = fixtures[name]
    for needed in _requirement_order(name, fixtures, ()):
        _ensure_one(fixtures[needed], checkout, environ, log, out, host, fixtures)
    return _ensure_one(fx, checkout, environ, log, out, host, fixtures)


def fetch_problem(fx: Fixture, scripts: dict[str, str]) -> str | None:
    """What is wrong between `fx`'s `fetches` and the text of the scripts its recipe runs (its
    script inputs, path to text: the recipe and every script it sources or runs)."""
    fetching = [(path, line.group(0).strip()) for path, text in sorted(scripts.items())
                for line in [FETCH_COMMAND.search(text)] if line]
    if fetching and not fx.fetches:
        path, line = fetching[0]
        return (f"{fx.name}: its recipe reaches past the machine ({path}: {line}) and the fixture "
                "does not declare `fetches = true`")
    if fx.fetches and not fetching:
        return (f"{fx.name}: declares `fetches = true` and no script its recipe runs "
                f"({', '.join(sorted(scripts)) or 'none'}) runs curl, wget, git clone or git fetch")
    return None


def _unreachable(name: str, network: str) -> str:
    """Why a fixture whose recipe fetches cannot be made from inside `network`, and where it is
    made instead."""
    where = (f"the lane runs every test in the {BASE_NETWORK} network: make {name} before its tests, "
             f"with a leg of the lane that ensures it (`_runci_fixture {name}`)"
             if network == BASE_NETWORK else
             f"name {name} among the fixtures of the test's enter_network call, which makes them "
             "before the network is built")
    return (f"its recipe fetches (`fetches` of scripts/lib/fixtures.toml), and this process runs "
            f"in the {network} network, which reaches nothing past its stack: {where}")


def _bytes_of(entry: Path) -> int:
    total = 0
    for top, _, names in os.walk(entry):
        for name in names:
            try:
                st = os.lstat(os.path.join(top, name))
            except OSError:
                continue
            total += st.st_size if getattr(st, "st_blocks", None) is None else st.st_blocks * 512
    return total


def _used_ns(entry: Path) -> int | None:
    """When `entry` was last used: its marker's time, or for one no build finished its manifest's."""
    for name in (COMPLETE, MANIFEST):
        try:
            return (entry / name).stat().st_mtime_ns
        except OSError:
            continue
    return None


def trim(root: Path, now_ns: int, limit: int) -> list[str]:
    """Let go of the entries of the store at `root` used least recently while it holds more than `limit`
    bytes (`plan_store.let_go`), and of those a build left unfinished; none in use (`IN_USE_SECS`) or whose
    lock is held. The entries removed. `now_ns` is of the clock that dated the entries."""
    removed: list[str] = []

    def remove(path: str, used: int) -> bool:
        entry = Path(path)
        with oracle_store.tried(entry.with_name(f"{entry.name}.lock")) as free:
            if not free or _used_ns(entry) != used:
                return False
            # Renamed first, so what is half removed is no entry: a tree that asks for the key builds it.
            gone = entry.with_name(f".gone.{entry.name}")
            if gone.exists():
                _rmtree(gone)
            os.replace(entry, gone)
        _rmtree(gone)
        removed.append(f"{entry.parent.name}/{entry.name}")
        return True

    records, total = [], 0
    for entry in sorted(root.glob("*/*")):
        if not entry.is_dir():
            continue
        if entry.name.startswith(".gone."):
            _rmtree(entry)
            continue
        size, used = _bytes_of(entry), _used_ns(entry)
        total += size
        if used is None or now_ns - used < IN_USE_SECS * 10**9:
            continue
        if not (entry / COMPLETE).exists() and remove(str(entry), used):
            total -= size
            continue
        records.append((used, size, str(entry)))
    plan_store.let_go(records, total, limit, remove)
    return removed


def _ensure_one(fx: Fixture, checkout: Path, environ: dict[str, str], log, out, host: Host,
                fixtures: dict[str, Fixture]) -> Path:
    if fx.store in SELF_KEPT:
        return ensure_in_tree(fx, checkout, environ, log, sys.stderr if out is None else out, host)
    manifest = manifest_of(fx, checkout, environ, host, fixtures)
    key = key_of(manifest)
    base = store_root(environ) / fx.name
    entry = base / key
    with locked(base / f"{key}.lock", log, host):
        if _read(entry / COMPLETE) == key:
            log(f"fixtures: {fx.name} (key {key}) is in the store at {entry}")
        elif environ.get(NET_FIXTURE_ENV) and fx.fetches:
            raise FixtureError(f"{fx.name} (key {key}) is not in the store, and "
                               + _unreachable(fx.name, environ[NET_FIXTURE_ENV]))
        else:
            build(fx, checkout, environ, entry, manifest, key, log, sys.stderr if out is None else out,
                  host, fixtures)
            try:
                gone = trim(store_root(environ), (entry / COMPLETE).stat().st_mtime_ns,
                            plan_store.limit_of(LIMIT, environ))
            except OSError as e:
                log(f"fixtures: the store was not trimmed: {e}")
            else:
                if gone:
                    log(f"fixtures: let go of {', '.join(gone)}, used least recently")
        linked = materialize(fx, entry, checkout, environ, host)
        if linked:
            log(f"fixtures: linked {len(linked)} product(s) of {fx.name} into the tree")
        # The marker's time is the entry's last use, which `trim` reads.
        os.utime(entry / COMPLETE)
    return entry


def script_inputs(fx: Fixture) -> list[str]:
    """The inputs of a fixture whose text `check` reads: its recipe and the scripts that one runs."""
    return [path for path in fx.inputs if path.endswith((".sh", ".py"))]


def check(host: Host, decl: Path = DECL, checkout: Path = CHECKOUT) -> list[str]:
    """What is wrong with the declaration against the tree; reads no store and builds nothing."""
    try:
        fixtures = load(decl)
        networks = load_networks(decl)
    except (OSError, FixtureError) as e:
        return [str(e)]
    problems = []
    try:
        listed = host.capture(["git", "-C", str(checkout), "ls-files", "-z"])
    except OSError as e:
        return [f"git did not list the tracked files of {checkout}: {e}"]
    if listed.returncode != 0:
        return [f"git did not list the tracked files of {checkout}: {listed.stderr.strip()}"]
    tracked = set(listed.stdout.split("\0"))
    program = checkout / NETWORK_PROGRAM
    sources = network_sources(checkout, tracked)
    problems += network_problems(networks,
                                 program.read_text(encoding="utf-8") if program.is_file() else "",
                                 network_uses(sources))
    problems += door_problems(sources)
    gitmodules = (checkout / ".gitmodules").read_text(encoding="utf-8") if (checkout / ".gitmodules").is_file() else ""
    for fx in fixtures.values():
        for path in fx.inputs:
            if path not in tracked:
                problems.append(f"{fx.name}: input {path} is not a tracked file")
        script = next((w for w in fx.recipe if w.endswith((".sh", ".py"))), None)
        if script and script not in fx.inputs:
            problems.append(f"{fx.name}: its recipe runs {script}, which is not one of its inputs")
        fetch = fetch_problem(fx, {path: (checkout / path).read_text(encoding="utf-8")
                                   for path in script_inputs(fx) if (checkout / path).is_file()})
        if fetch:
            problems.append(fetch)
        for read in sorted({m for w in fx.locate for m in re.findall(r"scripts/[\w./-]+\.(?:sh|py)", w)}):
            if read not in fx.inputs:
                problems.append(f"{fx.name}: its locate command reads {read}, which is not one of "
                                "its inputs")
        for source in fx.sources:
            if f"path = {source}\n" not in gitmodules + "\n":
                problems.append(f"{fx.name}: source {source} is not a submodule of .gitmodules")
        for product in fx.products:
            if not product.startswith("target/"):
                problems.append(f"{fx.name}: product {product} is not under target/, "
                                "the tree's products")
    return problems


# ---- selftest ----------------------------------------------------------------------------------

_DECL = """schema = "wz-fixtures/1"

[[fixture]]
name = "fx"
recipe = ["bash", "recipe.sh"]
inputs = ["recipe.sh", "recipe-input.txt"]
sources = ["vendor/sub"]
tools = ["bash --version"]
env = ["FX_FAIL", "FX_SLEEP", "FX_SKIP_PRODUCT"]
passes = ["FX_PASS"]
products = ["target/fx-out", "target/fx-made"]
"""


class _SelftestHost:
    """The machine the selftest hands the store: its programs are the selftest's functions and its
    clock stands still. `bash <script>` runs the recipe or answers the locate command registered
    under the script's name, `bash -c` with the shell library's token function reads a source
    state as the digest of the files under it (equal trees, equal states; an edit moves it), and
    `git worktree list` names the worktrees set for a checkout (a checkout in `unlisted` is one
    git cannot list)."""

    def __init__(self) -> None:
        self.recipes: dict[str, object] = {}
        self.locators: dict[str, object] = {}
        self.worktrees: dict[Path, list[Path]] = {}
        self.unlisted: set[Path] = set()
        self.runs: list[str] = []
        self.waited: list[float] = []

    def run(self, argv: list[str], cwd: Path, env: dict[str, str], out) -> int:
        if argv[:1] != ["bash"] or len(argv) != 2 or argv[1] not in self.recipes:
            raise OSError(f"no program {argv}")
        self.runs.append(argv[1])
        return self.recipes[argv[1]](Path(cwd), env)

    def capture(self, argv: list[str], cwd: Path | None = None, env: dict[str, str] | None = None,
                timeout: float | None = None) -> Captured:
        if argv == ["bash", "--version"]:
            return Captured(0, "GNU bash, version 5 (selftest)\n", "")
        if argv[:2] == ["bash", "-c"] and "vendored_oracle_git_token" in argv[2] \
                and argv[4] == str(VENDORED_ORACLE):
            tree = Path(argv[5])
            if not tree.is_dir():
                return Captured(1, "", f"{tree}: not a git checkout")
            digest = hashlib.sha256()
            for f in sorted(p for p in tree.rglob("*") if p.is_file()):
                digest.update(str(f.relative_to(tree)).encode() + b"\0" + f.read_bytes())
            return Captured(0, digest.hexdigest()[:12] + "\n", "")
        if argv[:1] == ["bash"] and len(argv) == 2 and argv[1] in self.locators:
            return self.locators[argv[1]](Path(cwd), env or {})
        if argv[:1] == ["git"] and argv[3:] == ["worktree", "list", "--porcelain"]:
            checkout = Path(argv[2])
            if checkout in self.unlisted:
                return Captured(128, "", "fatal: not a git repository")
            trees = self.worktrees.get(checkout, [checkout])
            return Captured(0, "".join(f"worktree {t}\nHEAD 0\n\n" for t in trees), "")
        raise OSError(f"no program {argv}")

    def now(self) -> float:
        return 0.0

    def wait(self, seconds: float) -> None:
        self.waited.append(seconds)


def selftest() -> int:
    failures: list[str] = []
    checks = 0

    def expect(ok: bool, what: str) -> None:
        nonlocal checks
        checks += 1
        if not ok:
            failures.append(what)

    expect(child_env({"MAKEFLAGS": " -j --jobserver-auth=3,4", "CARGO_MAKEFLAGS": "x", "PATH": "/bin"}) == {"PATH": "/bin"},
           "a recipe is told of a jobserver whose descriptors it is not handed")
    quiet = open(os.devnull, "w", encoding="utf-8")
    messages: list[str] = []
    host = _SelftestHost()
    # Whether the lock of the build a recipe runs in was held by the ensure that ran it.
    under_lock: list[bool] = []

    def fx_recipe(cwd: Path, env: dict[str, str]) -> int:
        entry = Path(env["WZ_ARTIFACT_ROOT"])
        under_lock.append(oracle_store.lock_held(entry.parent / f"{entry.name}.lock"))
        if env.get("FX_FAIL"):
            return 7
        (entry / "target" / "fx-out").mkdir(parents=True, exist_ok=True)
        made = (cwd / "recipe-input.txt").read_text()
        (entry / "target" / "fx-out" / "made").write_text(made)
        if not env.get("FX_SKIP_PRODUCT"):
            (entry / "target" / "fx-made").write_text(made)
        (entry / "passed").write_text(env.get("FX_PASS", "") + "\n")
        (entry / "unnamed").write_text(env.get("FX_UNNAMED", "") + "\n")
        return 0

    def oracle_recipe(cwd: Path, env: dict[str, str]) -> int:
        if env.get("FX_FAIL"):
            return 6
        if env.get("FX_SKIP_PRODUCT"):
            return 0
        root = Path(env.get("WZ_ARTIFACT_ROOT") or cwd)
        (root / "target" / "or").mkdir(parents=True, exist_ok=True)
        (root / "target" / "or" / "bin").write_text(env["WZ_FIXTURE_RECIPE"] + "\n")
        (root / "target" / "or" / "offline").write_text(env.get("CARGO_NET_OFFLINE", "") + "\n")
        return 0

    def turns_recipe(cwd: Path, env: dict[str, str]) -> int:
        under_lock.append(oracle_store.lock_held(artifact_root.artifact("target/fixture-locks/tn.lock", env, cwd)))
        (cwd / "target" / "tn").mkdir(parents=True, exist_ok=True)
        (cwd / "target" / "tn" / "bin").write_text("t\n")
        return 0

    def kept_recipe(cwd: Path, env: dict[str, str]) -> int:
        if not env.get("FX_SKIP_PRODUCT"):
            Path(env["FX_KEPT"]).mkdir(parents=True, exist_ok=True)
            (Path(env["FX_KEPT"]) / "bin").write_text("k\n")
        return 0

    def derive_recipe(cwd: Path, env: dict[str, str]) -> int:
        root = Path(env["WZ_ARTIFACT_ROOT"])
        (root / "target" / "dv").mkdir(parents=True, exist_ok=True)
        (root / "target" / "dv" / "from").write_text((root / "target" / "fx-made").read_text())
        return 0

    host.recipes.update({"recipe.sh": fx_recipe, "oracle.sh": oracle_recipe, "turns.sh": turns_recipe,
                         "kept.sh": kept_recipe, "derive.sh": derive_recipe})
    host.locators["locate.sh"] = lambda cwd, env: Captured(0, f"{env.get('FX_KEPT', '')}/bin\n", "")

    with tempfile.TemporaryDirectory() as td, quiet:
        base = Path(td)
        tree = base / "tree"
        sub = tree / "vendor" / "sub"
        sub.mkdir(parents=True)
        (tree / "recipe.sh").write_text("the fx recipe\n")
        (tree / "recipe-input.txt").write_text("one\n")
        decl = tree / "fixtures.toml"
        decl.write_text(_DECL)
        (sub / "f.c").write_text("int f;\n")
        env = {"WZ_ORACLE_STORE": str(base / "store")}

        def n_runs() -> int:
            return len(host.runs)

        def go(environ: dict[str, str]) -> Path:
            return ensure("fx", host, tree, environ, decl, log=messages.append, out=quiet)

        # The declaration's refusals, each by name.
        for bad, what in (
            (_DECL.replace('"wz-fixtures/1"', '"wz-fixtures/0"'), "another schema"),
            (_DECL.replace('name = "fx"', 'name = "fx"\nextra = "x"'), "an undefined key"),
            (_DECL.replace('products = ["target/fx-out", "target/fx-made"]', 'products = []'), "no product"),
            (_DECL.replace('"target/fx-made"', '"/abs"'), "an absolute product"),
            (_DECL + _DECL.split("\n", 2)[2], "a fixture declared twice"),
            (_DECL.replace('passes = ["FX_PASS"]', 'passes = ["FX_FAIL"]'), "a variable both keyed and passed"),
        ):
            try:
                parse(bad)
                expect(False, f"a declaration with {what} was accepted")
            except FixtureError:
                expect(True, "")

        # A miss: the recipe runs once, under the lock of its key, the entry is complete, its
        # products are linked. A variable the fixture passes reaches the recipe, and one it names
        # nowhere does not.
        entry = go({**env, "FX_PASS": "carried", "FX_UNNAMED": "leaked"})
        expect(_read(entry / "passed") == "carried", "a variable the fixture passes did not reach the recipe")
        expect(_read(entry / "unnamed") == "", "a variable the fixture names nowhere reached the recipe")
        expect(n_runs() == 1, f"a miss ran the recipe {n_runs()} time(s), not once")
        expect(under_lock == [True], "a recipe ran while the lock of its key was free, so two "
               "ensures of one key could both build it")
        expect(not oracle_store.lock_held(entry.parent / f"{entry.name}.lock"), "an ensure left its key locked")
        expect(_read(entry / COMPLETE) == entry.name, "a built entry is not marked complete")
        made = tree / "target" / "fx-made"
        expect(made.is_symlink() and made.read_text() == "one\n",
               "a product was not linked into the tree with the recipe's content")
        expect(json.loads((entry / MANIFEST).read_text())["fixture"] == "fx",
               "the entry does not keep the manifest its key was made from")

        # A hit: nothing runs, and a link the tree lost is made again. A passed variable keys
        # nothing, so another value of it is the same entry. The completeness is read under the
        # key's lock, so an ensure that waited for another's build finds that build here.
        made.unlink()
        expect(go(env) == entry and n_runs() == 1, "a hit ran the recipe again")
        expect(go({**env, "FX_PASS": "another"}) == entry and n_runs() == 1,
               "another value of a passed variable moved the key")
        expect(made.is_symlink(), "a hit did not link a product the tree lacked")
        expect(host.waited == [], f"an ensure no other process contended waited {host.waited} on its host")

        # Another tree with the same inputs reuses the entry.
        other = base / "other"
        shutil.copytree(tree, other, symlinks=True, ignore=shutil.ignore_patterns("target"))
        expect(ensure("fx", host, other, env, other / "fixtures.toml", log=messages.append, out=quiet)
               == entry and n_runs() == 1, "a second tree with equal inputs built again")

        # Red if the store grows past its limit, or lets go of an entry in use, of one another process holds, or of
        # one used after another it keeps; or if what no build finished, or no trim finished removing, stays.
        shelf = base / "shelf"
        day = IN_USE_SECS * 10**9
        now = 40 * day

        def shelved(name: str, days: float, marker: str = COMPLETE) -> Path:
            made_entry = shelf / name
            (made_entry / "target").mkdir(parents=True)
            (made_entry / "target" / "b").write_bytes(b"x" * 40000)
            (made_entry / marker).write_text("k")
            os.utime(made_entry / marker, ns=(now - int(days * day), now - int(days * day)))
            return made_entry

        def left() -> list[str]:
            return sorted(p.relative_to(shelf).as_posix() for p in shelf.glob("*/*") if p.is_dir())

        for name, days in (("a/k1", 9), ("a/k2", 3), ("b/k3", 20), ("b/k4", 5), ("a/k5", 0.5)):
            shelved(name, days)
        shelved("a/dead", 2, MANIFEST)
        shelved("a/building", 0.1, MANIFEST)
        shelved("a/.gone.k0", 30)
        each = _bytes_of(shelf / "a/k1")
        everything = trim(shelf, now, 100 * each)
        expect(everything == ["a/dead"] and left() == ["a/building", "a/k1", "a/k2", "a/k5", "b/k3", "b/k4"],
               f"under its limit the store let go of {everything} and holds {left()}")
        with oracle_store.locked(shelf / "b" / "k3.lock", "", messages.append, host.wait):
            gone = trim(shelf, now, 5 * each)
        expect(gone == ["a/k1", "b/k4"] and left() == ["a/building", "a/k2", "a/k5", "b/k3"],
               f"past its limit the store let go of {gone} and holds {left()}")
        # A test that takes an entry after it was listed marks it used: red if it is let go of all the same.
        choose = plan_store.let_go

        def used_since(records, total, limit, remove):
            os.utime(shelf / "b" / "k3" / COMPLETE, ns=(now, now))
            return choose(records, total, limit, remove)

        plan_store.let_go = used_since
        try:
            gone = trim(shelf, now, 2 * each)
        finally:
            plan_store.let_go = choose
        expect(gone == ["a/k2"] and (shelf / "b" / "k3").is_dir(), f"an entry used since it was listed went: {gone}")
        shelved("a/k2", 3)
        os.utime(shelf / "b" / "k3" / COMPLETE, ns=(now - 20 * day, now - 20 * day))
        expect(trim(shelf, now, 0) == ["b/k3", "a/k2"] and left() == ["a/building", "a/k5"],
               f"with no room the store holds {left()}, which are not the entries in use")

        # An artifact root is honoured: the link is under it, nothing in the tree.
        root = base / "artifacts"
        tree2 = base / "tree2"
        shutil.copytree(tree, tree2, symlinks=True, ignore=shutil.ignore_patterns("target"))
        ensure("fx", host, tree2, {**env, "WZ_ARTIFACT_ROOT": str(root)}, tree2 / "fixtures.toml",
               log=messages.append, out=quiet)
        expect((root / "target" / "fx-made").is_symlink() and not (tree2 / "target").exists(),
               "under WZ_ARTIFACT_ROOT a product was not linked under the root alone")

        # A directory a direct run left in the tree is replaced by the link.
        made.unlink()
        made.mkdir()
        (made / "old").write_text("old")
        go(env)
        expect(made.is_symlink(), "a directory left in the tree was not replaced by the link")

        # Inside a network fixture a hit is served as anywhere, and a miss of a fixture whose recipe
        # fetches is refused with the call that makes it before the network: the network reaches
        # nothing past its stack.
        decl.write_text(_DECL.replace('name = "fx"', 'name = "fx"\nfetches = true'))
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
        # In the base network every test of a lane runs in there is no door to name: the miss is
        # refused with the lane's leg that makes the fixture first.
        try:
            go({**env, NET_FIXTURE_ENV: BASE_NETWORK})
            expect(False, "a miss inside the base network was built there")
        except FixtureError as e:
            expect("_runci_fixture" in str(e) and "enter_network" not in str(e),
                   f"a miss inside the base network does not name the lane's leg: {e}")
        expect(n_runs() == 1, "a miss inside the base network ran the recipe")
        decl.write_text(_DECL)

        # Each input moves the key: a tracked input, the submodule's state, a declared variable.
        (tree / "recipe-input.txt").write_text("two\n")
        second = go(env)
        expect(second != entry and n_runs() == 2 and made.read_text() == "two\n",
               "an edited input was served from the old entry")
        (sub / "f.c").write_text("int g;\n")
        third = go(env)
        expect(third not in (entry, second) and n_runs() == 3,
               "a change in the submodule did not move the key")
        fourth = go({**env, "FX_SLEEP": "0.0"})
        expect(fourth != third and n_runs() == 4, "a declared variable did not move the key")

        # A source whose state cannot be read is refused by name, and nothing runs.
        shutil.rmtree(other / "vendor")
        try:
            ensure("fx", host, other, env, other / "fixtures.toml", log=messages.append, out=quiet)
            expect(False, "a fixture whose source state cannot be read was ensured")
        except FixtureError as e:
            expect("vendor/sub" in str(e), f"the unreadable source is not named: {e}")
        expect(n_runs() == 4, "a fixture whose source state cannot be read ran its recipe")

        # A recipe that fails publishes nothing, says why, and the next ensure starts over.
        failing = {**env, "FX_FAIL": "1"}
        try:
            go(failing)
            expect(False, "a failing recipe raised nothing")
        except FixtureError as e:
            expect("exited 7" in str(e), f"a failing recipe's error does not say how it ended: {e}")
        broken = store_root(env) / "fx" / key_of(manifest_of(load(decl)["fx"], tree, failing, host))
        expect(broken.is_dir() and _read(broken / COMPLETE) is None,
               "a failed build left an entry marked complete")
        before = n_runs()
        try:
            go(failing)
        except FixtureError:
            pass
        expect(n_runs() == before + 1, "an unfinished entry was taken for a built one")

        # A build that adds an entry trims.
        grown = {**env, "WZ_ORACLE_STORE": str(base / "grown"), plan_store.LIMIT_ENV + "FIXTURES": "1"}
        old_entry = go(grown)
        os.utime(old_entry / COMPLETE, (1000, 1000))
        (tree / "recipe-input.txt").write_text("grown\n")
        new_entry = go(grown)
        expect(new_entry.is_dir() and not old_entry.exists() and "let go of" in messages[-2] + messages[-1],
               f"a build past the limit kept the entry used least recently: {messages[-3:]}")
        (tree / "recipe-input.txt").write_text("two\n")
        go(env)

        # A recipe that exits 0 without a declared product has failed, by name.
        try:
            go({**env, "FX_SKIP_PRODUCT": "1"})
            expect(False, "a recipe that did not make a product passed")
        except FixtureError as e:
            expect("target/fx-made" in str(e), f"the missing product is not named: {e}")
        expect(all(under_lock), "a failing recipe ran while the lock of its key was free")

        # A fixture kept in the oracle store: its recipe runs in the tree, every time, and the tree is
        # held to its products; a key of this store would be a second one, so none is taken.
        (tree / "oracle.sh").write_text("the oracle recipe\n")
        odecl = tree / "oracle.toml"
        odecl.write_text('schema = "wz-fixtures/1"\n\n[[fixture]]\nname = "or"\nstore = "oracle"\n'
                         'recipe = ["bash", "oracle.sh"]\ninputs = ["oracle.sh"]\n'
                         'products = ["target/or/bin"]\n')
        before = n_runs()
        got = ensure("or", host, tree, env, odecl, log=messages.append, out=quiet)
        expect(got == tree / "target" / "or" / "bin" and got.read_text() == "or\n",
               "an oracle-store fixture's recipe did not run in the tree with its name")
        ensure("or", host, tree, env, odecl, log=messages.append, out=quiet)
        expect(n_runs() == before + 2, "an oracle-store fixture's recipe was not run on each ensure")
        offline = tree / "target" / "or" / "offline"
        expect(offline.read_text() == "\n", "a recipe outside any network was told to stay offline")
        ensure("or", host, tree, {**env, NET_FIXTURE_ENV: "multicast-loopback"}, odecl,
               log=messages.append, out=quiet)
        expect(offline.read_text() == "true\n",
               "a self-kept recipe inside a network fixture was not told to keep cargo offline")
        (tree / "target" / "or" / "bin").unlink()
        try:
            ensure("or", host, tree, {**env, "FX_SKIP_PRODUCT": "1"}, odecl, log=messages.append, out=quiet)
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

        # An in-tree fixture's recipe runs under the lock of its artifact root, so two ensures of it
        # at once take turns and one never removes what the other is writing.
        (tree / "turns.sh").write_text("the turns recipe\n")
        tdecl = tree / "turns.toml"
        tdecl.write_text('schema = "wz-fixtures/1"\n\n[[fixture]]\nname = "tn"\nstore = "cargo"\n'
                         'recipe = ["bash", "turns.sh"]\ninputs = ["turns.sh"]\n'
                         'products = ["target/tn/bin"]\n')
        under_lock.clear()
        ensure("tn", host, tree, env, tdecl, log=messages.append, out=quiet)
        expect(under_lock == [True], "an in-tree recipe ran while the lock of its artifact root was free")

        # A fixture whose recipe keeps its product where the declaration cannot name it is located
        # by the command its consumers use, in either store whose recipe keeps its product; one
        # whose command names a missing file has failed, by name.
        (tree / "kept.sh").write_text("the kept recipe\n")
        (tree / "locate.sh").write_text("the locate command\n")
        kdecl = tree / "kept.toml"
        kdecl.write_text('schema = "wz-fixtures/1"\n\n[[fixture]]\nname = "kp"\nstore = "oracle"\n'
                         'recipe = ["bash", "kept.sh"]\ninputs = ["kept.sh", "locate.sh"]\n'
                         'locate = ["bash", "locate.sh"]\n')
        kept = base / "kept-store"
        got = ensure("kp", host, tree, {**env, "FX_KEPT": str(kept)}, kdecl, log=messages.append, out=quiet)
        expect(got == kept / "bin", f"a located fixture returned {got}, not where its command said")
        cdecl = tree / "kept-cargo.toml"
        cdecl.write_text(kdecl.read_text().replace('store = "oracle"', 'store = "cargo"'))
        (kept / "bin").unlink()
        got = ensure("kp", host, tree, {**env, "FX_KEPT": str(kept)}, cdecl, log=messages.append, out=quiet)
        expect(got == kept / "bin", f"a located cargo fixture returned {got}, not where its command said")
        try:
            (kept / "bin").unlink()
            ensure("kp", host, tree, {**env, "FX_KEPT": str(kept), "FX_SKIP_PRODUCT": "1"}, kdecl,
                   log=messages.append, out=quiet)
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

        # Each door is read with the test it names and where that test is: a library test by its
        # module path, an integration test by its file. A door in a comment enters nothing, and
        # one that names its test some other way is refused by name.
        doors_tree = base / "doors"
        for rel, text in (
            ("crates/c/src/a/b.rs", '/// enter_network("multicast-loopback", &libtest_name!(example), &[])\n'
                                    'fn t() {\n    if enter_network(\n        "multicast-loopback",\n'
                                    '        &libtest_name!(in_lib),\n        &[],\n    ) {}\n}\n'),
            ("crates/c/src/a/mod.rs", 'fn u() { enter_network("raw-ethernet", &wz_codegen_build::libtest_name!(in_mod), &[]); }\n'),
            ("crates/c/tests/it/files/f.rs", 'fn v() { enter_network("multicast-loopback", &libtest_name!(in_file), &[]); }\n'),
            ("crates/c/src/x.rs", 'fn w() { enter_network("multicast-loopback", &name, &[]); }\n'),
            ("crates/c/src/y.rs", 'macro_rules! door {\n    ($test:ident) => {\n'
                                  '        enter_network("raw-ethernet", &libtest_name!($test), &[])\n    };\n}\n'),
        ):
            (doors_tree / rel).parent.mkdir(parents=True, exist_ok=True)
            (doors_tree / rel).write_text(text)
        listed = {"crates/c/src/a/b.rs", "crates/c/src/a/mod.rs", "crates/c/tests/it/files/f.rs",
                  "crates/c/src/x.rs", "crates/c/src/y.rs"}
        read_doors = {(d.network, d.test, d.crate, d.module, d.stem)
                      for d in network_doors(doors_tree, listed)}
        expect(read_doors == {("multicast-loopback", "in_lib", "c", "a::b", "b"),
                              ("raw-ethernet", "in_mod", "c", "a", "mod"),
                              ("multicast-loopback", "in_file", "c", None, "f")},
               f"the doors were read as {sorted(read_doors, key=str)}")
        sources = network_sources(doors_tree, listed)
        expect(network_uses(sources) == {"multicast-loopback": ["crates/c/src/a/b.rs", "crates/c/src/x.rs",
                                                                "crates/c/tests/it/files/f.rs"],
                                         "raw-ethernet": ["crates/c/src/a/mod.rs", "crates/c/src/y.rs"]},
               f"the networks entered were read as {network_uses(sources)}")
        found = door_problems(sources)
        expect([p.split(":")[0] for p in found] == ["crates/c/src/x.rs", "crates/c/src/y.rs"],
               f"the doors that name no test were not the ones refused: {found}")

        # A fixture's requirements are made first, each once, in order; a requirement that is not
        # declared, or two fixtures that require each other, are refused by name.
        rdecl = tree / "requires.toml"
        rdecl.write_text(odecl.read_text().replace('store = "oracle"', 'store = "cargo"\nrequires = ["fx"]')
                         + "\n" + _DECL.split("\n", 2)[2])
        made.unlink()
        before = n_runs()
        ensure("or", host, tree, env, rdecl, log=messages.append, out=quiet)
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
        (tree / "derive.sh").write_text("the derive recipe\n")
        ddecl = tree / "derive.toml"
        ddecl.write_text(_DECL + '\n[[fixture]]\nname = "dv"\nrequires = ["fx"]\n'
                         'recipe = ["bash", "derive.sh"]\ninputs = ["derive.sh"]\n'
                         'products = ["target/dv"]\n')
        try:
            dv = ensure("dv", host, tree, env, ddecl, log=messages.append, out=quiet)
        except FixtureError as e:
            dv = base / "unbuilt"
            expect(False, f"a fixture built from another's products was not made: {e}")
        expect(_read(dv / "target" / "dv" / "from") == _read(tree / "recipe-input.txt"),
               "a requiring recipe did not read its requirement's product at its path")
        expect(not (dv / "target" / "fx-made").is_symlink() and not (dv / "target" / "fx-out").exists(),
               "a requiring entry kept a link into its requirement's entry")
        fx_key = key_of(manifest_of(load(ddecl)["fx"], tree, env, host))
        expect(json.loads(_read(dv / MANIFEST) or "{}").get("requires") == {"fx": fx_key},
               "a requiring fixture's key does not carry its requirement's key")
        (tree / "recipe-input.txt").write_text("three\n")
        try:
            dv2 = ensure("dv", host, tree, env, ddecl, log=messages.append, out=quiet)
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
        # nothing in it or beside it is touched. Where git cannot list the worktrees, no other tree
        # is ruled out, and that is refused too. Once no other tree reads it, it is replaced.
        mine = base / "mine"
        mine.mkdir()
        for name in ("recipe.sh", "recipe-input.txt", "fixtures.toml"):
            shutil.copy(tree / name, mine / name)
        shutil.copytree(sub, mine / "vendor" / "sub", symlinks=True)
        peer = base / "peer"
        peer.mkdir()
        host.worktrees[mine] = [mine, peer]
        shared = base / "shared-target"
        (shared / "fx-made").mkdir(parents=True)
        (shared / "fx-made" / "work").write_text("a session's build")
        (mine / "target").symlink_to(shared)
        (peer / "target").symlink_to(shared)
        try:
            ensure("fx", host, mine, env, mine / "fixtures.toml", log=messages.append, out=quiet)
            expect(False, "a directory another worktree reads was replaced")
        except FixtureError as e:
            expect(str(peer) in str(e), f"the refusal does not name the tree that reads it: {e}")
        expect((shared / "fx-made" / "work").read_text() == "a session's build"
               and not (shared / "fx-made").is_symlink(),
               "a refused ensure touched the directory another worktree reads")
        expect(not (shared / "fx-out").exists(),
               "a refused ensure linked a product before it judged them all")
        (peer / "target").unlink()
        host.unlisted.add(mine)
        try:
            ensure("fx", host, mine, env, mine / "fixtures.toml", log=messages.append, out=quiet)
            expect(False, "a directory was replaced where git could not list the other worktrees")
        except FixtureError as e:
            expect("cannot list the worktrees" in str(e), f"the unlisted worktrees are not the reason: {e}")
        host.unlisted.clear()
        ensure("fx", host, mine, env, mine / "fixtures.toml", log=messages.append, out=quiet)
        expect((shared / "fx-made").is_symlink(),
               "a directory no other worktree reads was not replaced by the link")

        # A recipe that builds from the tree alone runs inside a network as anywhere: a miss in the
        # base network every test of a lane runs in is built there.
        (tree / "recipe-input.txt").write_text("offline\n")
        before = n_runs()
        built = go({**env, NET_FIXTURE_ENV: BASE_NETWORK})
        expect(n_runs() == before + 1 and _read(built / COMPLETE) == built.name,
               "a miss of a fixture that fetches nothing was refused inside the base network")
        # A self-kept recipe that fetches and fails inside a network says why.
        odecl.write_text(odecl.read_text().replace('name = "or"', 'name = "or"\nfetches = true'))
        try:
            ensure("or", host, tree, {**env, NET_FIXTURE_ENV: BASE_NETWORK, "FX_FAIL": "1"},
                   odecl, log=messages.append, out=quiet)
            expect(False, "a failing self-kept recipe passed")
        except FixtureError as e:
            expect("fetches" in str(e) and "_runci_fixture or" in str(e),
                   f"a fetching recipe that failed inside a network does not say why: {e}")
        # The declaration is held to the recipe's text both ways, and a message naming a fetch is
        # not one.
        quiet_fx = Fixture(name="q", store="fixtures", requires=(), recipe=("bash", "q.sh"), inputs=(),
                           sources=(), tools=(), env=(), passes=(), products=("target/q",))
        loud_fx = replace(quiet_fx, fetches=True)
        clone = "set -e\nif ! curl -sSLf https://example.invalid/x -o x; then exit 1; fi\n"
        told = 'say "  git clone --depth 1 <the source>"\n'
        expect(fetch_problem(quiet_fx, {"q.sh": clone}) is not None,
               "a recipe that downloads passed undeclared")
        expect(fetch_problem(quiet_fx, {"q.sh": told, "lib/get.sh": clone}) is not None,
               "a recipe that downloads through a script it runs passed undeclared")
        expect(fetch_problem(loud_fx, {"q.sh": told}) is not None,
               "a declared fetch whose recipe only names one in a message passed")
        expect(fetch_problem(loud_fx, {"q.sh": clone}) is None and fetch_problem(quiet_fx, {"q.sh": told}) is None,
               "a declaration that matches its recipe was refused")
        expect(fetch_problem(quiet_fx, {"q.sh": "  git -C src fetch --depth 1 origin v1\n"}) is not None,
               "a git fetch in another directory was not read as a fetch")
        try:
            parse(_DECL.replace('name = "fx"', 'name = "fx"\nfetches = "yes"'))
            expect(False, "a fetches that is not true or false was accepted")
        except FixtureError as e:
            expect("fetches" in str(e), f"the bad fetches is not named: {e}")

        # The scripts the check declares it reads are the ones it opens. Turned red by a glob over
        # every script, which runs the check where a script no fixture names changes, or by an
        # input of a fixture left out of the table.
        opened = {path for fx in load().values() for path in script_inputs(fx)} | {NETWORK_PROGRAM}
        said = {glob for glob in ARM_READS["--check"] if glob.endswith((".sh", ".py"))}
        expect(said == opened, f"ARM_READS and the scripts the check opens differ: {sorted(said ^ opened)}")

        # An unknown fixture is refused by name.
        try:
            ensure("absent", host, tree, env, decl, log=messages.append, out=quiet)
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
    host = SystemHost()
    if args.check:
        problems = check(host, args.decl, args.checkout)
        for p in problems:
            print(f"fixtures: FAIL {p}")
        if problems:
            return 1
        print(f"fixtures: OK ({len(load(args.decl))} fixture(s) declared, each held to the tree)")
        return 0
    try:
        if args.command == "ensure":
            print(ensure(args.name, host, args.checkout, decl=args.decl))
            return 0
        if args.command == "key":
            fx = load(args.decl).get(args.name)
            if fx is None:
                raise FixtureError(f"no fixture is named {args.name!r}")
            if fx.store in SELF_KEPT:
                raise FixtureError(f"{fx.name} is kept in the {fx.store} store, which keys it itself")
            manifest = manifest_of(fx, args.checkout, dict(os.environ), host, load(args.decl))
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
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
