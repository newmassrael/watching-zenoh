#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3978 (no register item) — a zenohd oracle is a fact about a MACHINE, and it
was stored as a fact about one CHECKOUT.

## The defect, measured

`scripts/build-zenohd.sh` cloned, built and installed into the checkout's own
`target/` (`target/zenohd-build/`, `target/zenohd/`). A build machine of the
fleet runs this repository in several checkout slots (`~/checkouts/<key>/<n>`,
the lowest free one per run), and each slot has its own `target/`. Measured on
2026-10-30: slot 1 of a build machine held a zenohd at the pin after an
11-minute build from the pinned tag, and the next run, placed in slot 2, found
none at all (`oracle-pin-gate: ABSENT` four times, "checked NOTHING"). Every
slot, and every worktree of a developer's machine, paid the clone and the build
again, or ran its interop lanes with no oracle.

## The structure

A store per machine holds what was built, keyed by what determines it:

    <store>/zenohd/<version>/src                      the clone of the pinned tag
    <store>/zenohd/<version>/build/<oracle>           cargo's target dir, per oracle, until it is published
    <store>/zenohd/<version>/products/<oracle>-<recipe>  the installed oracle

`<recipe>` is the digest of what decides the content of an oracle directory
besides the version and the name: the toolchain the release declares, and the
steps of `zenohd_recipe.json` that make this oracle, the commands with their
features and the files each leaves. `build` runs those steps and no other
command, so a command that is not in the key makes nothing, and the text of
`build-zenohd.sh`, which picks the source and takes the lock, is in no key.
`<store>` is `$WZ_ORACLE_STORE`, else
`$XDG_CACHE_HOME/watching-zenoh/oracles`, else `~/.cache/...`: a path of the
machine and never of the tree (the CLAUDE.md rule on absolute paths).

`target/zenohd*` stays what every consumer reads (the test helpers of
wz-integration-tests, the census, the pin gate, the hosted cache steps): a real
directory, MATERIALIZED from the store by copy. It is not a link, because the
hosted job caches and archives those directories with tar, which would store a
link and not the oracle. The source tree the census and the citation gate read
is not copied: they read the store's clone where it is (`source_dir`). Only the
hosted job, whose cache keeps the tree and not the store, asks for a copy
(`materialize-source`, `target/zenohd-build/zenoh-src`). All are tree paths of
PRODUCTS, so with `WZ_ARTIFACT_ROOT` set they are materialized under that root
instead (`scripts/lib/artifact-root.sh`), and the consumers read them there
under the same rule.

## Invariants this module holds

* Only an oracle that answers with the pin is published. The answer is
  `oracle_pin_gate.inspect`'s, the same classification the gate grades with,
  so the store cannot hold what the gate would call STALE. A product is
  published by renaming a complete staging directory, so a reader sees a whole
  product or none.
* A build directory is there only while its oracle has no product. The recipe
  copies every file it names out of it, nothing kept points into it, and the
  one use it has after that is another recipe's build, which a store makes once
  in weeks; five of them held 6.7 GB beside 0.9 GB of products. A build that
  failed keeps its own, and the next one goes on from it. Publishing removes
  it, and materializing one that an earlier build left, when no build runs.
* Materializing never builds and never reaches the network. It replaces each
  file with `os.replace`, so a process already running an oracle keeps the
  inode it opened, and it writes the key file last, so an interrupted copy is
  not taken for a current one.
* One copy is written into a place of a tree at a time, under a lock beside it
  (`written_alone`), and who waited for it takes what it wrote. The lanes of one
  checkout ask side by side, each in a sandbox whose process ids begin anew, so
  no name a process makes of itself keeps two of them apart.
* A tree's copy is enough where the store holds no product: a hosted job's cache
  restores `target/zenohd*` and not the store, and an oracle restored at this
  key that answers with the pin is what a build would make again. The key is
  written last, so a copy that has it is whole.
* A product is removed by no one while a copy of it is made. A copy holds the lock of its product
  (`Layout.in_use`) shared, from the reading of its key to the last file; replacing or pruning the
  product holds it alone, and judges again once it has it. So every slot of a machine may keep one
  store.
* The population is `ensure_zenohd_at_pin.resolve`'s, which is itself asserted
  equal to `oracle_pin_gate.population`: one set of oracles in all three.

A build is `build-zenohd.sh`'s, under a lock per version
(`<store>/zenohd/<version>/.lock`), because the build is what has to be
serialized: two slots asking for the same oracle at once build it once. The
script runs itself inside the lock through `with-lock`, because no program of
every host's shell takes one: util-linux's `flock` is on Linux alone. `locked`
is that lock on every host, and the fixture store's (`fixtures.py`) too.
"""

from __future__ import annotations

import argparse
import contextlib
import os
import pathlib
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import ensure_zenohd_at_pin as ensure  # noqa: E402
import oracle_pin_gate as g  # noqa: E402
import zenohd_recipe  # noqa: E402

try:
    import fcntl
except ImportError:  # Windows, whose lock is msvcrt's (`_msvcrt_lock`)
    fcntl = None  # type: ignore[assignment]

#: What each arm that builds nothing reads of the tree (changed_gate_selftests.py), so a landing that
#: moves one of them runs it first.
ARM_READS = {
    "--selftest": ("scripts/build-zenohd.sh", "scripts/lib/zenohd_recipe.json", "scripts/lib/upstream_releases.json"),
    "--check": ("scripts/build-zenohd.sh", "scripts/lib/zenohd_recipe.json", "scripts/lib/upstream_releases.json"),
}

#: Written into every product and every materialized directory, last.
KEY_FILE = ".oracle-key"
#: The copy of the store's clone a hosted job caches (`materialize-source`).
SOURCE_VIEW = "target/zenohd-build/zenoh-src"
#: A product of another recipe that no checkout has materialized for this long
#: is removed when a newer one is published. A checkout on an older commit that
#: still wants it rebuilds it; nothing reads a product it did not ask for.
STALE_PRODUCT_DAYS = 14
#: A staging directory older than this was left by a build that died.
ORPHAN_STAGING_SECONDS = 24 * 3600

#: Exit code of `materialize` for a named oracle the store does not hold.
NOT_IN_STORE = 3

#: The digests of `build-zenohd.sh` that keyed a product while the whole script was the key, newest
#: first, and the recipe each oracle of theirs was made by. A store that holds one gives it under that
#: recipe's key and builds nothing (`adopt`). A recipe that moved is not in this table, so its oracle is
#: built. Gone when no machine has materialized one for `STALE_PRODUCT_DAYS`.
FORMERLY = ("ea99f28839aa0c50", "355d951fbcdadcbe", "c8b310f18d69ff52", "bbeab157b492d20c",
            "04beb70361011f73", "531c4e7ece3e7918", "99fa0394883585b0", "43b0975b32b6bb29")
FORMER_RECIPES = {
    "zenohd": "945c8a336dc62b52",
    "zenohd-unixpipe": "b09a45c2eb209050",
    "zenohd-vsock": "f4a3ac9a66c6964e",
    "zenohd-shm": "947ed96c8f27f8f3",
    "zenohd-stats": "f9aa47f2e8233fab",
}

#: How long a Windows waiter sleeps between two tries of a lock another process holds, whose
#: own waiting call gives up after ten.
LOCK_RETRY = 0.5


def _msvcrt_lock(handle, msvcrt, pause) -> bool:
    """Takes `handle`'s lock the way Windows gives one, on its first byte, trying again after each
    `pause` until it is free; whether another process held it. `msvcrt` is the module."""
    waited = False
    while True:
        handle.seek(0)
        try:
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
            return waited
        except PermissionError:
            pause(waited)
            waited = True


@contextlib.contextmanager
def locked(path: pathlib.Path, said: str, log, wait, shared: bool = False):
    """Holds the lock of `path` with what the host has, flock or Windows' lock of a byte, and yields
    the open file. `log` is given `said` once when another process holds it, and `wait` lets the
    seconds between two tries pass where the host's own waiting call gives up. `shared` holds it beside
    others that do; Windows' has no such form, and one waits there for another."""
    kind = None if fcntl is None else fcntl.LOCK_SH if shared else fcntl.LOCK_EX
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "a+", encoding="utf-8") as handle:
        if fcntl is None:
            import msvcrt

            def pause(waited: bool) -> None:
                if not waited:
                    log(said)
                wait(LOCK_RETRY)

            _msvcrt_lock(handle, msvcrt, pause)
            try:
                yield handle
            finally:
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
            return
        try:
            fcntl.flock(handle, kind | fcntl.LOCK_NB)
        except BlockingIOError:
            log(said)
            fcntl.flock(handle, kind)
        try:
            yield handle
        finally:
            fcntl.flock(handle, fcntl.LOCK_UN)


@contextlib.contextmanager
def tried(path: pathlib.Path):
    """Holds the lock of `path` if it is free now, and yields whether it does. A host without flock is
    told that it is not free."""
    with open(path, "a+", encoding="utf-8") as handle:
        try:
            if fcntl is not None:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            yield False
            return
        try:
            yield fcntl is not None
        finally:
            if fcntl is not None:
                fcntl.flock(handle, fcntl.LOCK_UN)


def lock_held(path: pathlib.Path) -> bool:
    """Whether another open of `path` holds its lock, asked by a selftest: flock's locks belong to an
    open file, so a second open in this process is refused while `locked` holds the first."""
    if not path.exists():
        return False
    with tried(path) as free:
        return not free


def native_argv(argv: list[str], system: str, which) -> list[str]:
    """`argv` with its program found on PATH. Windows starts a program named without a path from its
    system directory before PATH, and `bash` there is the launcher of a Linux machine the host
    may not have, which no recipe is written for. A name PATH lacks is left to be refused."""
    if system != "nt":
        return list(argv)
    return [which(argv[0]) or argv[0], *argv[1:]]


def with_lock(path: pathlib.Path, argv: list[str], log, wait, run) -> int:
    """Runs `argv` to its end while this process holds the lock of `path`; the status a shell gives
    its end. `run` is `subprocess.run`. The program is handed the lock's descriptor where the lock
    is the open file's, so a build whose holder was killed goes on holding it; Windows' is the
    process's and cannot be handed on."""
    said = f"oracle-store: another build holds {path}; waiting for it"
    with locked(path, said, log, wait) as handle:
        kept = () if fcntl is None else (handle.fileno(),)
        status = run(native_argv(argv, os.name, shutil.which), pass_fds=kept).returncode
    return status if status >= 0 else 128 - status


def store_root(env: dict[str, str] | None = None) -> pathlib.Path:
    env = os.environ if env is None else env
    explicit = env.get("WZ_ORACLE_STORE")
    if explicit:
        return pathlib.Path(explicit)
    cache = env.get("XDG_CACHE_HOME") or str(pathlib.Path(env.get("HOME", "~")) / ".cache")
    return pathlib.Path(cache).expanduser() / "watching-zenoh" / "oracles"


class Layout:
    """Every path of one version's store, derived in one place. `recipes` is each oracle's digest, by
    the oracle's name."""

    def __init__(self, store: pathlib.Path, version: str, recipes: dict[str, str]):
        self.version = version
        self.recipes = recipes
        self.base = store / "zenohd" / version

    def recipe(self, oracle: str) -> str:
        return self.recipes[pathlib.PurePosixPath(oracle).name]

    @property
    def lock(self) -> pathlib.Path:
        return self.base / ".lock"

    @property
    def source(self) -> pathlib.Path:
        return self.base / "src"

    def build(self, oracle: str) -> pathlib.Path:
        return self.base / "build" / pathlib.PurePosixPath(oracle).name

    @property
    def products(self) -> pathlib.Path:
        return self.base / "products"

    def product(self, oracle: str) -> pathlib.Path:
        return self.products / f"{pathlib.PurePosixPath(oracle).name}-{self.recipe(oracle)}"

    def in_use(self, product: pathlib.Path) -> pathlib.Path:
        """The lock of `product`, beside the products and not in it, so it outlives a replacement."""
        return self.base / "in-use" / f"{product.name}.lock"

    def key(self, oracle: str) -> str:
        return f"{self.version} {pathlib.PurePosixPath(oracle).name} {self.recipe(oracle)}\n"

    def source_key(self) -> str:
        return f"{self.version} src\n"


def layout_of_tree(env: dict[str, str] | None = None) -> tuple[Layout, list[str]]:
    """The layout `build-zenohd.sh` builds into: its `${ZENOHD_VERSION:-<pin>}`, read the same way."""
    env = os.environ if env is None else env
    script_text = g.BUILD_SCRIPT.read_text(encoding="utf-8")
    oracles = list(ensure.resolve(script_text))
    version = env.get("ZENOHD_VERSION") or g.pin(script_text)
    table, toolchain = zenohd_recipe.load(), zenohd_recipe.recorded_toolchain(version)
    recipes = {pathlib.PurePosixPath(o).name: zenohd_recipe.digest(table, o, toolchain) for o in oracles}
    return Layout(store_root(env), version, recipes), oracles


def source_dir(version: str, env: dict[str, str] | None = None) -> pathlib.Path:
    """The store's clone of `version`, for the readers of the source tree."""
    return store_root(env) / "zenohd" / version / "src"


def _read(path: pathlib.Path) -> str | None:
    try:
        return path.read_text(encoding="utf-8")
    except OSError:
        return None


def _files(directory: pathlib.Path) -> list[str]:
    return sorted(p.name for p in directory.iterdir() if p.is_file() and p.name != KEY_FILE)


def _same_file(a: pathlib.Path, b: pathlib.Path) -> bool:
    """Size and modification time: `copy2` carries both, and a write in place moves the second."""
    sa, sb = a.stat(), b.stat()
    return sa.st_size == sb.st_size and sa.st_mtime_ns == sb.st_mtime_ns


def _replace_file(src: pathlib.Path, dest_dir: pathlib.Path, name: str) -> None:
    tmp = dest_dir / f".{name}.materializing"
    shutil.copy2(src, tmp)
    os.replace(tmp, dest_dir / name)


def _write_key(directory: pathlib.Path, key: str) -> None:
    tmp = directory / f"{KEY_FILE}.{os.getpid()}"
    tmp.write_text(key, encoding="utf-8")
    os.replace(tmp, directory / KEY_FILE)


def drop_build(layout: Layout, oracle: str) -> None:
    """Remove the build directory of `oracle`, under the build's lock. It is renamed first, so one half
    removed is never taken for cargo's by a later build, and is removed by the next call."""
    place = layout.build(oracle)
    retired = place.with_name(f".retired.{place.name}")
    if place.is_dir():
        shutil.rmtree(retired, ignore_errors=True)
        os.replace(place, retired)
    shutil.rmtree(retired, ignore_errors=True)


def drop_left_build(layout: Layout, oracle: str) -> None:
    """Remove the build directory an earlier build left of an `oracle` the store holds, unless a build
    runs. A store that cannot be written keeps it."""
    place = layout.build(oracle)
    if not place.is_dir() and not place.with_name(f".retired.{place.name}").is_dir():
        return
    with contextlib.suppress(OSError), tried(layout.lock) as free:
        if free:
            drop_build(layout, oracle)


def tree_lock(place: pathlib.Path) -> pathlib.Path:
    """The lock of `place`, a directory of a tree the store fills."""
    return place.with_name(f".{place.name}.lock")


def written_alone(place: pathlib.Path, log):
    """Holds `place` for the one process that writes it."""
    return locked(tree_lock(place), f"oracle-store: {place} is being written; waiting for it", log, time.sleep)


def _say(line: str) -> None:
    print(line, file=sys.stderr, flush=True)


def copying(layout: Layout, product: pathlib.Path, log):
    """Holds `product` for a copy of it, beside other copies: nothing of it is removed meanwhile."""
    return locked(layout.in_use(product), f"oracle-store: {product.name} is being replaced; waiting for it", log,
                  time.sleep, shared=True)


def removing(layout: Layout, product: pathlib.Path, log):
    """Holds `product` alone, to replace or remove it once no copy of it is made."""
    return locked(layout.in_use(product), f"oracle-store: {product.name} is being copied; waiting for it", log,
                  time.sleep)


def materialize_oracle(root: pathlib.Path, layout: Layout, oracle: str, log=_say, put=_replace_file) -> str:
    """Make `root/oracle` the store's product. Returns CURRENT, COPIED, KEPT (the store holds none and
    the tree's own copy, whole at this key, answers at the pin) or ABSENT. `put` writes one file."""
    product = layout.product(oracle)
    key = layout.key(oracle)
    # Asked before the lock, which is a file of the store: one that holds nothing is not written.
    if _read(product / KEY_FILE) == key:
        drop_left_build(layout, oracle)
        with copying(layout, product, log):
            if _read(product / KEY_FILE) == key:
                return _copied(product, key, root / oracle, log, put)
    # The binary is asked, and not the key alone: a cache keeps what it was given under any name.
    kept = _read(root / oracle / KEY_FILE) == key and g.inspect(root, oracle, layout.version).verdict == g.MATCH
    return "KEPT" if kept else "ABSENT"


def _is_copy(product: pathlib.Path, key: str, target: pathlib.Path) -> bool:
    """Whether `target` is a whole copy of `product`, made at `key`."""
    if _read(target / KEY_FILE) != key:
        return False
    try:
        return _files(target) == (wanted := _files(product)) and all(_same_file(product / n, target / n) for n in wanted)
    except FileNotFoundError:  # another process writes it
        return False


def _copied(product: pathlib.Path, key: str, target: pathlib.Path, log, put) -> str:
    """Make `target` the `product` its caller holds. Returns CURRENT or COPIED."""
    said = "CURRENT"
    # Asked before the lock too: a tree that holds the copy may be one nothing writes.
    if not _is_copy(product, key, target):
        with written_alone(target, log):
            if not _is_copy(product, key, target):
                _copy(product, key, target, put)
                said = "COPIED"
    os.utime(product / KEY_FILE)
    return said


def _copy(product: pathlib.Path, key: str, target: pathlib.Path, put) -> None:
    """Write `product` over `target`, both held by the caller."""
    target.mkdir(parents=True, exist_ok=True)
    # The old key goes first: a copy that stops halfway must not read as current.
    (target / KEY_FILE).unlink(missing_ok=True)
    wanted = _files(product)
    for name in wanted:
        put(product / name, target, name)
    for stale in set(_files(target)) - set(wanted):
        (target / stale).unlink()
    _write_key(target, key)


def materialize_source(root: pathlib.Path, layout: Layout, log=_say) -> str:
    """Make `root/SOURCE_VIEW` the store's clone. Returns CURRENT, COPIED or ABSENT."""
    if _read(layout.source / KEY_FILE) != layout.source_key():
        return "ABSENT"
    view = root / SOURCE_VIEW
    if _read(view / KEY_FILE) == layout.source_key():
        return "CURRENT"
    with written_alone(view, log):
        if _read(view / KEY_FILE) == layout.source_key():
            return "CURRENT"
        staging = pathlib.Path(tempfile.mkdtemp(prefix=".zenoh-src.", dir=view.parent))
        shutil.copytree(layout.source, staging / "tree", symlinks=True)
        if view.exists():
            os.replace(view, staging / "retired")
        os.replace(staging / "tree", view)
        shutil.rmtree(staging, ignore_errors=True)
    return "COPIED"


def seal_source(layout: Layout) -> None:
    """Mark the store's clone complete. Called by the build, under its lock."""
    _write_key(layout.source, layout.source_key())


def publish(layout: Layout, oracle: str, staging: pathlib.Path, log=_say) -> str:
    """Move a complete staging directory into the store, if it answers at the pin.

    Returns "" on success, else the reason it was refused. Called under the
    build's lock, so no second publisher races this one.
    """
    finding = g.inspect(staging.parent, staging.name, layout.version)
    if finding.verdict != g.MATCH:
        return f"{finding.verdict}: {finding.detail}"
    _write_key(staging, layout.key(oracle))
    product = layout.product(oracle)
    with removing(layout, product, log):
        if product.exists():
            retired = layout.products / f".retired.{product.name}.{os.getpid()}"
            os.replace(product, retired)
            shutil.rmtree(retired, ignore_errors=True)
        os.replace(staging, product)
    drop_build(layout, oracle)
    prune(layout, oracle, log=log)
    return ""


def adopt(layout: Layout, oracle: str, files: list[str], toolchain: str, log=_say) -> str | None:
    """Give the store's product of a former key the key of today, when it is what today's recipe makes:
    the recipe is the one those keys' products were made by, the files are its `files`, and the router says
    this version and this toolchain, which the former keys did not name. Returns the former key, or None
    when there is nothing to take or the store has the product. The files are linked, so a checkout of an
    older commit keeps its product and nothing is held twice. The former product is held while it is read,
    and today's appears whole, by a rename, or another caller's did."""
    name = pathlib.PurePosixPath(oracle).name
    product = layout.product(oracle)
    if product.exists() or FORMER_RECIPES.get(name) != layout.recipe(oracle):
        return None
    for digest in FORMERLY:
        former = layout.products / f"{name}-{digest}"
        former_key = f"{layout.version} {name} {digest}\n"
        if _read(former / KEY_FILE) != former_key:
            continue
        with copying(layout, former, log):
            if (
                _read(former / KEY_FILE) != former_key
                or _files(former) != files
                or g.inspect(layout.products, former.name, layout.version).verdict != g.MATCH
                or built_with(former / "zenohd") != toolchain
            ):
                continue
            staging = staging_dir(layout, oracle)
            try:
                for file in files:
                    os.link(former / file, staging / file)
                _write_key(staging, layout.key(oracle))
                with removing(layout, product, log):
                    os.replace(staging, product)
            except OSError:
                shutil.rmtree(staging, ignore_errors=True)
                return None
            return digest
    return None


def built_with(binary: pathlib.Path) -> str | None:
    """The compiler `binary` says it was built with."""
    said = subprocess.run([str(binary), "--version"], capture_output=True, text=True, check=False)
    found = re.search(r"built with rustc (\S+)", said.stdout + said.stderr)
    return found.group(1) if found else None


def prune(layout: Layout, oracle: str, now: float | None = None, log=_say) -> list[str]:
    """Remove the products of other recipes nobody materialized lately, and dead staging."""
    now = time.time() if now is None else now
    name = pathlib.PurePosixPath(oracle).name
    removed: list[str] = []
    if not layout.products.is_dir():
        return removed
    current = layout.product(oracle).name
    for entry in layout.products.iterdir():
        if entry.name.startswith(".staging."):
            # Another caller's is renamed into place, or removed, at any time.
            with contextlib.suppress(FileNotFoundError):
                if now - entry.stat().st_mtime > ORPHAN_STAGING_SECONDS:
                    shutil.rmtree(entry, ignore_errors=True)
                    removed.append(entry.name)
            continue
        if entry.name == current or not entry.name.startswith(f"{name}-"):
            continue
        # `<name>-<16 hex>` only: `zenohd-` also prefixes `zenohd-shm-<recipe>`.
        if len(entry.name) != len(current):
            continue
        if not _unasked(entry, now):
            continue
        with removing(layout, entry, log):
            # A copy waited for says that a checkout still wants it.
            if _unasked(entry, now):
                shutil.rmtree(entry, ignore_errors=True)
                removed.append(entry.name)
    return removed


def _unasked(product: pathlib.Path, now: float) -> bool:
    """Whether no checkout has materialized `product` lately."""
    stamp = product / KEY_FILE
    last = stamp.stat().st_mtime if stamp.exists() else product.stat().st_mtime
    return now - last > STALE_PRODUCT_DAYS * 86400


def staging_dir(layout: Layout, oracle: str) -> pathlib.Path:
    layout.products.mkdir(parents=True, exist_ok=True)
    name = pathlib.PurePosixPath(oracle).name
    return pathlib.Path(tempfile.mkdtemp(prefix=f".staging.{name}.", dir=layout.products))


def adopt_cases(expect, base: pathlib.Path, names: list[str]) -> None:
    """What a product of a former key is taken for."""
    table = zenohd_recipe.load()
    files = zenohd_recipe.installed(table, "zenohd")
    # Red if a product a former key holds is built again, or if one that is not today's is taken.
    toolchain = "1.97.1"
    today = dict(FORMER_RECIPES)
    expect(sorted(today) == sorted(names), f"the former recipes are not the script's oracles: {names}")

    def former_store(at: str, says: str, held_files: list[str]) -> Layout:
        held = Layout(base / at, "9.9.9", today)
        product = held.products / f"zenohd-{FORMERLY[1]}"
        product.mkdir(parents=True)
        for file in held_files:
            (product / file).write_text("made")
        (product / "zenohd").write_text(f'#!/bin/sh\necho "{says}"\n')
        (product / "zenohd").chmod(0o755)
        (product / "zenoh-cargo-metadata.json").write_text(
            '{"packages": [{"name": "zenoh", "version": "9.9.9"}]}')
        _write_key(product, f"9.9.9 zenohd {FORMERLY[1]}\n")
        return held

    answer = "zenohd v9.9.9 built with rustc 1.97.1"
    held = former_store("former", answer, files)
    expect(adopt(held, "target/zenohd", files, toolchain) == FORMERLY[1], "a former key's product was not taken")
    expect(materialize_oracle(base / "adopting", held, "target/zenohd") == "COPIED"
           and _files(base / "adopting" / "target/zenohd") == files,
           "the product taken from a former key is not one a tree is given")
    expect((held.products / f"zenohd-{FORMERLY[1]}" / KEY_FILE).read_text() == f"9.9.9 zenohd {FORMERLY[1]}\n",
           "taking a product took it from the checkouts of its own key")
    expect(adopt(held, "target/zenohd", files, toolchain) is None, "a product the store has was taken again")
    for at, says, others, why in (
        ("other-rustc", "zenohd v9.9.9 built with rustc 1.90.0", files, "another toolchain's"),
        ("other-version", "zenohd v9.9.8 built with rustc 1.97.1", files, "another version's"),
        ("fewer", answer, files[1:], "a product that lacks a file"),
    ):
        expect(adopt(former_store(at, says, others), "target/zenohd", files, toolchain) is None,
               f"{why} was taken from a former key")
    changed = former_store("changed", answer, files)
    changed.recipes = {**today, "zenohd": "0" * 16}
    expect(adopt(changed, "target/zenohd", files, toolchain) is None,
           "a former product was taken for a recipe that is not its own")


def in_use_cases(expect, base: pathlib.Path) -> None:
    """Who waits for whom between a copy of a product and what replaces or removes it. A wait is told to
    `log` before it begins, so a case answers it there: it stops the caller, or ends what is waited for."""
    target = "target/zenohd"
    layout = Layout(base / "in-use", "9.9.9", {"zenohd": "0123456789abcdef"})
    other = Layout(base / "in-use", "9.9.9", {"zenohd": "fedcba9876543210"})
    product = layout.product(target)

    class Waited(Exception):
        pass

    def stop(line: str) -> None:
        raise Waited(line)

    def waits(what) -> bool:
        try:
            what()
        except Waited:
            return True
        return False

    def staged(at: Layout) -> pathlib.Path:
        made = staging_dir(at, target)
        (made / "zenohd").write_text('#!/bin/sh\necho "zenohd v9.9.9 built with rustc 1.97.1"\n')
        (made / "zenohd").chmod(0o755)
        (made / "plugin.so").write_text("so")
        return made

    def ends(holder, first=lambda: None):
        """A `log` that ends `holder` once `first` is done, so the wait it is told of is over."""
        holder.__enter__()

        def log(line: str) -> None:
            first()
            holder.__exit__(None, None, None)

        return log

    expect(publish(layout, target, staged(layout), log=stop) == "", "a product no one copies was waited for")

    # Red if a copy is made without the lock, or gives it back before its last file.
    held: list[bool] = []

    def put(src: pathlib.Path, dest_dir: pathlib.Path, name: str) -> None:
        held.append(lock_held(layout.in_use(product)))
        _replace_file(src, dest_dir, name)

    expect(materialize_oracle(base / "one", layout, target, log=stop, put=put) == "COPIED" and held == [True, True],
           f"a file was copied while its product could be removed: {held}")
    expect(not lock_held(layout.in_use(product)), "a copy kept its product's lock after it")

    # Red if two processes write one place at once, or if the one that waited writes again what the other wrote: a lane's
    # copy was removed as left over by another's, both of process id 333 in their sandboxes.
    place = base / "beside" / target

    def alone(src: pathlib.Path, dest_dir: pathlib.Path, name: str) -> None:
        held.append(lock_held(tree_lock(place)))
        _replace_file(src, dest_dir, name)

    held.clear()
    expect(materialize_oracle(base / "beside", layout, target, log=stop, put=alone) == "COPIED" and held == [True, True],
           f"a file was written while another process could write it: {held}")
    (place / KEY_FILE).unlink()
    held.clear()
    other_wrote = ends(written_alone(place, stop), lambda: _write_key(place, layout.key(target)))
    expect(materialize_oracle(base / "beside", layout, target, log=other_wrote, put=alone) == "CURRENT" and held == [],
           f"what another process wrote meanwhile was written again: {held}")
    expect(materialize_oracle(base / "beside", layout, target, log=stop) == "CURRENT", "a current copy was waited for")

    # Red if two copies wait for each other, or if what removes a product does not wait for a copy of it.
    again = staged(layout)
    with copying(layout, product, stop):
        expect(not waits(lambda: materialize_oracle(base / "two", layout, target, log=stop)),
               "a copy waited for another copy")
        expect(waits(lambda: publish(layout, target, again, log=stop)) and (product / "zenohd").is_file(),
               "a product was replaced while a copy of it was made")
    expect(publish(layout, target, again, log=stop) == "", "a product was not replaced once its copy was made")

    # Red if a copy reads a product that is being replaced, or takes one that was removed as it waited.
    with removing(layout, product, stop):
        expect(waits(lambda: materialize_oracle(base / "three", layout, target, log=stop))
               and not (base / "three" / target).exists(), "a product was copied while it was replaced")
    gone = ends(removing(layout, product, stop), lambda: shutil.rmtree(product))
    expect(materialize_oracle(base / "three", layout, target, log=gone) == "ABSENT",
           "a product removed while its copy waited was not found absent")

    # Red if an old product a copy just took is pruned, or one that nobody asks for is not.
    publish(other, target, staged(other), log=stop)
    old = other.product(target)
    past = time.time() - (STALE_PRODUCT_DAYS + 1) * 86400
    os.utime(old / KEY_FILE, (past, past))
    asked = ends(copying(other, old, stop), lambda: os.utime(old / KEY_FILE))
    expect(prune(layout, target, log=asked) == [] and old.is_dir(), "a product a copy just took was pruned")
    os.utime(old / KEY_FILE, (past, past))
    expect(prune(layout, target, log=stop) == [old.name] and not old.exists(),
           "a product nobody asks for was kept")


def selftest() -> int:
    failures: list[str] = []
    checks = 0

    def expect(ok: bool, what: str) -> None:
        nonlocal checks
        checks += 1
        if not ok:
            failures.append(what)

    with tempfile.TemporaryDirectory() as td:
        base = pathlib.Path(td)
        store = base / "store"
        root = base / "tree"
        target = "target/zenohd"

        def keyed(at: pathlib.Path, digest: str) -> Layout:
            return Layout(at, "9.9.9", {"zenohd": digest, "zenohd-shm": digest})

        layout = keyed(store, "0123456789abcdef")

        # The store root is the environment's, in order, and never the tree's.
        expect(
            store_root({"WZ_ORACLE_STORE": "/s", "XDG_CACHE_HOME": "/x"}) == pathlib.Path("/s"),
            "WZ_ORACLE_STORE did not win",
        )
        expect(
            store_root({"XDG_CACHE_HOME": "/x", "HOME": "/h"})
            == pathlib.Path("/x/watching-zenoh/oracles"),
            "XDG_CACHE_HOME was not used",
        )
        expect(
            store_root({"HOME": "/h"}) == pathlib.Path("/h/.cache/watching-zenoh/oracles"),
            "the HOME fallback is wrong",
        )

        def stage(answer: str) -> pathlib.Path:
            s = staging_dir(layout, "target/zenohd")
            b = s / "zenohd"
            b.write_text(f'#!/bin/sh\necho "{answer}"\n')
            b.chmod(0o755)
            (s / "plugin.so").write_text("so")
            return s

        # Nothing is materialized from an empty store.
        expect(
            materialize_oracle(root, layout, target) == "ABSENT",
            "an empty store materialized something",
        )

        # An oracle off the pin is refused and the store stays empty.
        off = stage("zenohd v1211779c built with rustc 1.97.1")
        expect(
            publish(layout, target, off).startswith(g.STALE), "a STALE oracle was published"
        )
        expect(not layout.product(target).exists(), "a refused oracle reached the store")
        # Gone already when the refusal failed and the oracle was published.
        shutil.rmtree(off, ignore_errors=True)
        shutil.rmtree(layout.product(target), ignore_errors=True)

        # An oracle at the pin is published, then materialized, then current.
        good = stage("zenohd v9.9.9 built with rustc 1.97.1")
        expect(publish(layout, target, good) == "", "an oracle at the pin was refused")
        expect(not good.exists(), "publishing left its staging directory behind")
        expect(
            materialize_oracle(root, layout, target) == "COPIED",
            "a published oracle was not copied",
        )
        expect(
            g.inspect(root, target, "9.9.9").verdict == g.MATCH,
            "the materialized oracle does not answer at the pin",
        )
        expect(
            materialize_oracle(root, layout, target) == "CURRENT",
            "a second materialize copied again",
        )

        # A file the product no longer has is removed; a file written in place,
        # at the same size, is restored.
        (root / target / "left-over").write_text("old")
        expect(
            materialize_oracle(root, layout, target) == "COPIED",
            "an extra file did not trigger a copy",
        )
        expect(
            not (root / target / "left-over").exists(),
            "a file the product does not have survived",
        )
        damaged = root / target / "plugin.so"
        damaged.write_text("SO")
        os.utime(damaged, ns=(damaged.stat().st_atime_ns, damaged.stat().st_mtime_ns + 10**9))
        expect(
            materialize_oracle(root, layout, target) == "COPIED",
            "a file written in place at the same size was taken for current",
        )
        expect(damaged.read_text() == "so", "a damaged file was not restored")

        # Red if a build directory outlives its product: published, or left by an earlier build, or half removed
        # by a process that died. Red too if one is taken while a build runs, or while its oracle has no product.
        def left(at: Layout, oracle: str = target) -> pathlib.Path:
            made = at.build(oracle) / "release" / "zenohd"
            made.parent.mkdir(parents=True)
            made.write_text("built")
            return at.build(oracle)

        built = left(layout)
        off = stage("zenohd v1211779c built with rustc 1.97.1")
        publish(layout, target, off)
        shutil.rmtree(off, ignore_errors=True)
        expect(built.is_dir(), "a build whose oracle was refused lost what the next one goes on from")
        beside = left(layout, "target/zenohd-shm")
        publish(layout, target, stage("zenohd v9.9.9 built with rustc 1.97.1"))
        expect(not built.exists() and beside.is_dir(), "publishing kept the build directory, or took another oracle's")
        expect(materialize_oracle(root, layout, "target/zenohd-shm") == "ABSENT" and beside.is_dir(),
               "the build directory of an oracle with no product was removed")
        left(layout)
        with locked(layout.lock, "", failures.append, failures.append):
            materialize_oracle(root, layout, target)
            expect(built.is_dir(), "a build directory was removed while a build held the lock")
        materialize_oracle(root, layout, target)
        expect(not built.exists() and not lock_held(layout.lock), "a build directory left by an earlier build was kept")
        half = left(layout).rename(built.with_name(f".retired.{built.name}"))
        materialize_oracle(root, layout, target)
        expect(not half.exists(), "a build directory half removed was kept")

        # Another recipe is another key: the materialized copy is not current for it.
        other = keyed(store, "fedcba9876543210")
        expect(
            materialize_oracle(root, other, target) == "ABSENT",
            "a product of another recipe was taken for this one",
        )

        # Red if a copy a cache restored into the tree, beside a store that holds nothing, is asked to be
        # built again, or is taken for what it is not.
        restored = base / "restored"
        shutil.copytree(root / target, restored / target)
        empty = base / "empty-store"
        bare = keyed(empty, layout.recipe(target))
        expect(materialize_oracle(restored, bare, target) == "KEPT",
               "a restored copy at the key and the pin was not kept")
        expect(not empty.exists(), "keeping the tree's copy wrote into the store")
        expect(materialize_oracle(restored, keyed(empty, other.recipe(target)), target) == "ABSENT",
               "a restored copy of another recipe was kept")
        (restored / target / "zenohd").write_text('#!/bin/sh\necho "zenohd v1211779c built with rustc 1.97.1"\n')
        expect(materialize_oracle(restored, bare, target) == "ABSENT", "a restored copy off the pin was kept")
        shutil.copy2(root / target / "zenohd", restored / target / "zenohd")
        (restored / target / KEY_FILE).unlink()
        expect(materialize_oracle(restored, bare, target) == "ABSENT", "a restored copy with no key was kept")

        # Pruning: an old product of another recipe goes, the current one and a
        # sibling oracle's whose name shares the prefix stay.
        stale = layout.products / "zenohd-fedcba9876543210"
        stale.mkdir()
        (stale / KEY_FILE).write_text(other.key(target))
        sibling = layout.products / "zenohd-shm-0123456789abcdef"
        sibling.mkdir()
        old = time.time() - (STALE_PRODUCT_DAYS + 1) * 86400
        for p in (stale / KEY_FILE, stale, sibling):
            os.utime(p, (old, old))
        removed = prune(layout, target)
        expect(removed == ["zenohd-fedcba9876543210"], f"prune removed {removed}")
        expect(
            layout.product(target).exists() and sibling.exists(),
            "prune removed the current product or a sibling oracle's",
        )

        in_use_cases(expect, base)

        adopt_cases(expect, base, [pathlib.PurePosixPath(o).name for o in layout_of_tree({})[1]])

        # The source view: absent until sealed, copied once, then current.
        layout.source.mkdir(parents=True)
        (layout.source / "Cargo.toml").write_text("[workspace]\n")
        expect(materialize_source(root, layout) == "ABSENT", "an unsealed clone was materialized")
        seal_source(layout)
        expect(materialize_source(root, layout) == "COPIED", "a sealed clone was not materialized")
        expect(
            (root / SOURCE_VIEW / "Cargo.toml").is_file(), "the source view lacks the clone's files"
        )
        expect(
            materialize_source(root, layout) == "CURRENT", "a current source view was copied again"
        )
        # Red if the one that waited for the view copies the clone again over what was copied meanwhile.
        view_key = root / SOURCE_VIEW / KEY_FILE
        view_key.unlink()
        holder = written_alone(root / SOURCE_VIEW, failures.append)
        holder.__enter__()

        def copied_meanwhile(_line: str) -> None:
            view_key.write_text(layout.source_key(), encoding="utf-8")
            holder.__exit__(None, None, None)

        expect(materialize_source(root, layout, log=copied_meanwhile) == "CURRENT",
               "a source view copied meanwhile was copied again")

        # Red if `materialize`, which every run of the local CI makes, copied the clone again: the
        # readers of the source read the store's. Red too if an asked-for copy were not made.
        tree_layout, _ = layout_of_tree({"WZ_ORACLE_STORE": str(store)})
        tree_layout.source.mkdir(parents=True)
        (tree_layout.source / "Cargo.toml").write_text("[workspace]\n")
        seal_source(tree_layout)
        for command, copied in (("materialize", False), ("materialize-source", True)):
            products = base / command
            done = subprocess.run(
                [sys.executable, __file__, command],
                env={**{k: v for k, v in os.environ.items() if k != "ZENOHD_VERSION"},
                     "WZ_ORACLE_STORE": str(store), "WZ_ARTIFACT_ROOT": str(products)},
                capture_output=True,
                text=True,
                check=False,
            )
            expect(
                done.returncode == 0 and (products / SOURCE_VIEW).exists() == copied,
                f"{command}: rc {done.returncode}, the clone copied: "
                f"{(products / SOURCE_VIEW).exists()}; {done.stderr[-300:]}",
            )

        # A command runs while the lock is held and its status is the answer; the lock is free after it.
        lock = base / "locks" / "one.lock"
        ran: list[tuple[list[str], bool]] = []

        class Ended:
            def __init__(self, status: int) -> None:
                self.returncode = status

        def run(argv: list[str], pass_fds: tuple[int, ...], status: int) -> Ended:
            ran.append((argv, lock_held(lock) and len(pass_fds) == 1))
            return Ended(status)

        said: list[str] = []
        for status, answer in ((0, 0), (7, 7), (-15, 143)):
            got = with_lock(lock, ["build", "it"], said.append, said.append,
                            lambda argv, pass_fds, status=status: run(argv, pass_fds, status))
            expect(got == answer, f"a command that ended with {status} was answered {got}")
        expect(ran == [(["build", "it"], True)] * 3, f"a command ran without the lock: {ran}")
        expect(not lock_held(lock), "the lock was left held after its command")
        expect(said == [], f"a free lock was waited for: {said}")

        # The door the build script takes, by another process: its command finds the version's lock
        # held and hands its status back.
        probe = ("import fcntl, sys\n"
                 "with open(sys.argv[1], 'a+') as f:\n"
                 "    try:\n"
                 "        fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)\n"
                 "    except BlockingIOError:\n"
                 "        sys.exit(9)\n")
        done = subprocess.run(
            [sys.executable, __file__, "with-lock", sys.executable, "-c", probe, str(tree_layout.lock)],
            env={**{k: v for k, v in os.environ.items() if k != "ZENOHD_VERSION"},
                 "WZ_ORACLE_STORE": str(store)},
            capture_output=True, text=True, check=False,
        )
        expect(done.returncode == 9, f"with-lock's command found the lock free or lost its status: "
               f"rc {done.returncode}; {done.stderr[-300:]}")

        # The lock of a host without flock: taken at once when it is free, and tried again after a
        # pause each time another process holds it, on the file's first byte.
        class Msvcrt:
            LK_NBLCK, LK_UNLCK = 2, 0

            def __init__(self, refusals: int) -> None:
                self.refusals = refusals
                self.asked: list[tuple[int, int]] = []

            def locking(self, fd: int, mode: int, nbytes: int) -> None:
                self.asked.append((mode, nbytes))
                expect(os.lseek(fd, 0, os.SEEK_CUR) == 0, "a lock was asked of another byte than the first")
                if self.refusals:
                    self.refusals -= 1
                    raise PermissionError(13, "held")

        with open(base / "windows.lock", "a+", encoding="utf-8") as handle:
            for refusals, pauses in ((0, []), (2, [False, True])):
                asked = Msvcrt(refusals)
                paused: list[bool] = []
                waited = _msvcrt_lock(handle, asked, paused.append)
                expect(waited == bool(refusals) and paused == pauses
                       and asked.asked == [(Msvcrt.LK_NBLCK, 1)] * (refusals + 1),
                       f"a lock held {refusals} time(s) was taken after {asked.asked}, pausing {paused}")

        # A program named without a path is the one on PATH where the host would start another.
        found = {"bash": "C:/Git/usr/bin/bash.exe"}.get
        expect(native_argv(["bash", "r.sh"], "nt", found) == ["C:/Git/usr/bin/bash.exe", "r.sh"],
               "Windows was left to find bash in its system directory")
        expect(native_argv(["absent", "x"], "nt", found) == ["absent", "x"],
               "a program PATH lacks was not left to be refused")
        expect(native_argv(["bash", "r.sh"], "posix", found) == ["bash", "r.sh"],
               "a POSIX host's program was renamed")

    for f in failures:
        print(f"oracle-store: selftest FAIL: {f}")
    if failures:
        return 1
    print(f"oracle-store: selftest OK ({checks} properties driven)")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(
        prog="oracle_store.py",
        description="The machine's store of built zenohd oracles (see the module docstring).",
    )
    ap.add_argument("--selftest", action="store_true", help="drive the store against a temporary one")
    ap.add_argument("--check", action="store_true", help="derive the layout of this tree and print it; reads no binary")
    sub = ap.add_subparsers(dest="command")
    p_paths = sub.add_parser("paths", help="shell assignments of one oracle's store paths")
    p_paths.add_argument("oracle")
    p_stage = sub.add_parser("stage", help="create and print a staging directory for one oracle")
    p_stage.add_argument("oracle")
    p_build = sub.add_parser("build", help="make one oracle in a staging directory by the recipe's steps")
    p_build.add_argument("oracle")
    p_build.add_argument("staging")
    p_build.add_argument("--source", required=True, help="the tree of the pinned release")
    p_build.add_argument("--toolchain", required=True, help="the channel that tree declares")
    p_pub = sub.add_parser("publish", help="publish a staging directory (under the build's lock)")
    p_pub.add_argument("oracle")
    p_pub.add_argument("staging")
    sub.add_parser(
        "materialize-source", help="copy the store's clone into target/, for a cache that keeps the tree"
    )
    sub.add_parser("seal-source", help="mark the store's clone complete (under the build's lock)")
    p_mat = sub.add_parser("materialize", help="copy what the store holds into target/; never builds")
    p_mat.add_argument("oracles", nargs="*", help="oracle dirs; all of them when none is named")
    p_lock = sub.add_parser(
        "with-lock", help="run a command while holding the lock of this tree's version; its exit status"
    )
    p_lock.add_argument("argv", nargs=argparse.REMAINDER, metavar="command")
    args = ap.parse_args()

    if args.selftest:
        return selftest()

    layout, oracles = layout_of_tree()

    if args.command == "with-lock":
        if not args.argv:
            p_lock.error("no command to run")
        return with_lock(layout.lock, args.argv, lambda line: print(line, file=sys.stderr, flush=True),
                         time.sleep, subprocess.run)

    if args.check:
        print(
            f"  oracle-store: pin {layout.version}, {len(oracles)} oracle(s); store {store_root()}"
        )
        for oracle in oracles:
            print(f"    {oracle:<24} -> products/{layout.product(oracle).name}")
        return 0

    def known(oracle: str) -> str:
        if oracle not in oracles:
            raise SystemExit(
                f"oracle-store: FAIL -- {oracle} is not an oracle this tree builds; "
                f"known: {', '.join(oracles)}"
            )
        return oracle

    if args.command == "paths":
        oracle = known(args.oracle)
        print(f"STORE_SRC={shlex.quote(str(layout.source))}")
        return 0

    if args.command == "build":
        oracle = known(args.oracle)
        places = {"toolchain": args.toolchain, "source": args.source, "build": str(layout.build(oracle))}
        try:
            zenohd_recipe.build(zenohd_recipe.load(), oracle, places, pathlib.Path(args.staging), dict(os.environ),
                                lambda line: print(line, file=sys.stderr, flush=True), subprocess.run)
        except zenohd_recipe.Unbuilt as why:
            print(f"oracle-store: FAIL -- {oracle} was not built: {why}", file=sys.stderr)
            return 1
        return 0

    if args.command == "stage":
        print(staging_dir(layout, known(args.oracle)))
        return 0

    if args.command == "publish":
        refused = publish(layout, known(args.oracle), pathlib.Path(args.staging))
        if refused:
            print(
                f"oracle-store: REFUSED {args.oracle} -- {refused}; the store keeps "
                "only an oracle that answers with the pin",
                file=sys.stderr,
            )
            return 1
        print(f"oracle-store: PUBLISHED {args.oracle} -> {layout.product(args.oracle)}")
        return 0

    if args.command == "seal-source":
        seal_source(layout)
        return 0

    if args.command == "materialize":
        named = [known(o) for o in args.oracles]
        # The materialized copies are products of the checkout, so they go where
        # the artifact root puts products (scripts/lib/artifact-root.sh): the
        # checkout itself unless WZ_ARTIFACT_ROOT is set.
        products = g.artifact_root()
        table, toolchain = zenohd_recipe.load(), zenohd_recipe.recorded_toolchain(layout.version)
        rc = 0
        for oracle in named or oracles:
            former = adopt(layout, oracle, zenohd_recipe.installed(table, oracle), toolchain)
            if former is not None:
                print(f"  oracle-store: TAKEN    {oracle} from the former key {former}")
            state = materialize_oracle(products, layout, oracle)
            print(f"  oracle-store: {state:<8} {oracle}")
            if named and state == "ABSENT":
                rc = NOT_IN_STORE
        return rc

    if args.command == "materialize-source":
        state = materialize_source(g.artifact_root(), layout)
        print(f"  oracle-store: {state:<8} {SOURCE_VIEW}")
        return NOT_IN_STORE if state == "ABSENT" else 0

    ap.print_help()
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
