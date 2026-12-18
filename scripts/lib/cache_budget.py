#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what this repository keeps in a machine's cache, how much, and
the one pruner that holds each store to it (docs/design/workstation-cache-placement.md).

Every store this repository writes under the user cache (`$XDG_CACHE_HOME` where it is absolute, else
`~/.cache`; `<cache>/watching-zenoh/<store>`) is a row of `STORES`: its byte budget, the names of its
entries, the file whose time is an entry's last use, the lock a holder of an entry takes, and why it
is kept on the machine that made it rather than at the site. A store is a cache: an entry let go is
made again, to the same bytes, so pruning costs work and changes no result.

The writer of a store calls `prune` after it writes one (`cache_budget.py prune <store>` from a
shell), sparing what it wrote; a reader marks the entry it took (`use`, or `touch` of the stamp the
row names). `prune-all` holds every store of the table at once, and `report` says what each holds.

## Last use

An entry's last use is the time of its stamp where the row names one and the entry has it (a reader
touches it: `.used` of the sce-codegen store, the fixture's completion marker, an oracle's key file),
else the newest modification time of the entry and of everything under it, so a build writing into
it is a use. The access time is not read: a file system mounted relatime keeps it a day late and
noatime not at all, and listing a directory moves it (a census of the store would). Every age is
read against the file system's own clock, the time it gives the pruner's book when a prune takes it,
so the times compared are of one clock, the one that dated the entries.

## What a prune removes

The entries of the store, least recently used first, while the store holds more than its budget,
and any entry idle longer than the row's `max_idle`; never an entry used within `MIN_IDLE` (a run that
took it may still be reading it), never one the caller spares, never a name the row's pattern does
not match, and never one whose holder has its lock. An entry is taken under its locks, each taken
without waiting (the store's lock where a writer holds one for every entry, then the entry's own),
renamed out of the store to `.gone-<name>-<pid>` (the name `tree_root.py` retires roots by), so a reader
finds it whole or not at all, and deleted once the locks are let go; a `.gone-` a prune left when it
died is deleted by the next. A budget of 0 is a store no longer written: every idle entry goes.
Where flock does not exist (Windows) nothing is removed, as whether a holder has an entry cannot be
known there.

Two prunes of one store take turns on its book, `<store>.prune.lock` beside the store's directory; one
that finds it held leaves the store to the other.

The planner's store (`plan-store`) is one of records, not entries: `plan_store.py` trims each record
tree on its writes (`plan_store.trim`) to the limits this table gives it.

`WZ_CACHE_BUDGET_<NAME>` moves one store's budget, NAME its name upper-cased with every other
character `_` (`oracles/sce-codegen` is `ORACLES_SCE_CODEGEN`), the value a count of bytes with an
optional K, M or G.

    cache_budget.py report                          every store: where, what it holds, its budget
    cache_budget.py prune <store> [--dir DIR] [--spare PATH]... [--held] [--dry-run]
    cache_budget.py prune-all [--dry-run]           every store of the table, the planner's too
    cache_budget.py --selftest

Exit 0; 2 on a usage error or a store the table does not have.
"""

from __future__ import annotations

import argparse
import contextlib
import io
import os
import re
import shutil
import stat
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

try:
    import fcntl
except ImportError:  # Windows: nothing is removed (the module docstring)
    fcntl = None  # type: ignore[assignment]

#: The directory of this repository's stores in a machine's user cache.
CACHE = "watching-zenoh"
KIB, MIB, GIB, DAY = 1 << 10, 1 << 20, 1 << 30, 86400
#: An entry used more recently than this is never removed: a run that took it may still read it.
MIN_IDLE = 6 * 3600
#: The suffix of a store's book: its prune lock, beside the store's directory, whose time is now.
BOOK = ".prune.lock"
#: The prefix an entry is renamed to when it is taken out of its store (as `tree_root.GONE`).
GONE = ".gone-"
#: The variables that move one store's budget.
BUDGET_ENV = "WZ_CACHE_BUDGET_"
#: How an entry's holder locks it: the file `<entry>.lock` beside it, or the entry itself.
LOCKS = ("beside", "self")
SHA1_OR_256 = r"[0-9a-f]{40}(?:[0-9a-f]{24})?"
#: The name of an entry of the sce-codegen and codec-gen stores: source state, recipe, toolchain.
BUILD_ENTRY = r"[0-9a-f]{40,64}-[0-9a-f]{40,64}-[0-9a-f]{40,64}-[A-Za-z0-9._+-]+"
#: The name of a tree's root (`tree_root.ROOT_NAME`, and its path-keyed predecessor).
TREE_ROOT = r"[0-9a-f]{64}|[0-9a-f]{12}"


@dataclass(frozen=True)
class Store:
    """One row: a store under the cache root and what it may hold."""

    #: The store's directory under the cache root; a `*` part stands for every directory there.
    name: str
    #: The bytes it may hold; 0 for a store no longer written.
    budget: int
    #: Why it stays on the machine that made it, and what a pruned entry costs.
    why: str
    #: The names of its entries; anything else in it is never removed.
    entry: str = r"[^.].*"
    #: How deep its entries are under its directory (2: `<kind>/<key>`).
    depth: int = 1
    #: The file in an entry whose time is its last use.
    stamp: str | None = None
    #: How a holder locks one entry (`LOCKS`), None when none does.
    lock: str | None = None
    #: A file, relative to the store's directory, a writer of every entry holds while it writes.
    store_lock: str | None = None
    #: An entry idle longer than this goes, under its budget or not.
    max_idle: int | None = None
    #: The record trees of a store of records (`plan_store.py`) with limits of their own; the budget
    #: is then the limit of each record tree not named here.
    records: tuple[tuple[str, int], ...] = ()


STORES: tuple[Store, ...] = (
    Store("size-receipts/diff", 256 * MIB,
          "the per-symbol difference of each size verdict (scripts/size-verdict.sh), a few kB, which the "
          "coordinator reads; the receipts it is read from stay at the site",
          entry=r"[0-9a-f]{12}-[0-9a-f]{12}-[A-Za-z0-9._-]+\.txt"),
    Store("size-receipts", 0,
          "no longer written: a size verdict lays the receipts it compares in its own scratch, and bx "
          "keeps each at the site as the product of its action",
          entry=SHA1_OR_256),
    Store("oracles/zenohd/*/build", 3 * GIB,
          "cargo's target of each pinned upstream oracle (scripts/build-zenohd.sh); a pruned one is built "
          "again from the clone kept beside it",
          store_lock="../.lock"),
    Store("oracles/zenohd/*/products", 1 * GIB,
          "the pinned upstream oracles a test runs, copied into each checkout that asks "
          "(scripts/lib/oracle_store.py materialize)",
          entry=r"zenohd[A-Za-z0-9-]*-[0-9a-f]{16}", stamp=".oracle-key", store_lock="../.lock"),
    Store("oracles/fixtures", 4 * GIB,
          "the test fixtures (scripts/lib/fixtures.py), linked into the checkout a test runs in",
          entry=r"[0-9a-f]{16}", depth=2, stamp=".fixture-complete", lock="beside"),
    Store("oracles/sce-codegen", 512 * MIB,
          "the sce-codegen of each SCE source state (scripts/build-sce.sh), which every regeneration and "
          "the codegen crates' build scripts run; one is an hour of one core",
          entry=BUILD_ENTRY, stamp=".used", lock="beside", max_idle=14 * DAY),
    Store("oracles/codec-gen", 256 * MIB,
          "the codec generator (scripts/build-codec-gen.sh) a landing's regeneration runs",
          entry=BUILD_ENTRY, stamp=".used", lock="beside", max_idle=14 * DAY),
    Store("ro-tree", 6 * GIB,
          "the artifact root of Layer Ero (scripts/run-ci.sh), one tree's build of the pico oracle and "
          "cargo; a lane's, made where the lane runs, and let go when it idles",
          entry=TREE_ROOT, lock="self", store_lock=".lock", max_idle=2 * DAY),
    Store("offline-build", 6 * GIB,
          "the stage of the offline build (scripts/lib/offline_build.py), one tree's sources and target",
          entry=TREE_ROOT, lock="self", store_lock=".lock", max_idle=2 * DAY),
    Store("plan-store", 256 * MIB,
          "the planner's records (scripts/lib/plan_store.py), read by every plan of a checkout of this "
          "machine; a record let go is planned again",
          records=(("lane-digest/analyses", 1 * GIB),)),
    Store("perf-receipts", 64 * MIB,
          "the readings of the performance boards by tree (scripts/lib/perf_landings.py), read back "
          "instead of measuring a tree again",
          entry=SHA1_OR_256),
    Store("rocksdb-engine", 512 * MIB,
          "the RocksDB engine the non-default test legs link (scripts/lib/rocksdb_engine.py)",
          entry=r"[0-9a-f]{64}", lock="beside"),
    Store("selftest-twice", 0,
          "no longer written: the Python selftest determinism gate keeps its runs in a temporary "
          "directory",
          entry=r"C0det"),
)


def table() -> dict[str, Store]:
    """The rows of `STORES` by name."""
    return {s.name: s for s in STORES}


def row(name: str) -> Store:
    """The row of store `name`; KeyError naming the known ones when the table has none."""
    got = table().get(name)
    if got is None:
        raise KeyError(f"no store {name!r} in the table of scripts/lib/cache_budget.py "
                       f"(known: {', '.join(sorted(table()))})")
    return got


PLAN_STORE = row("plan-store")
#: The limit of each named record tree of the planner's store, and of every other one.
PLAN_LIMITS: dict[str, int] = dict(PLAN_STORE.records)
PLAN_DEFAULT = PLAN_STORE.budget


def parse_bytes(name: str, value: str) -> int:
    """A count of bytes with an optional K, M or G; ValueError naming `name` otherwise."""
    m = re.fullmatch(r"\s*(\d+)\s*([KMG]?)\s*", value.upper())
    if m is None:
        raise ValueError(f"{name} must be a count of bytes with an optional K, M or G, got {value!r}")
    return int(m.group(1)) << {"": 0, "K": 10, "M": 20, "G": 30}[m.group(2)]


def budget_of(store: Store, env: dict[str, str] | None = None) -> int:
    """The bytes `store` may hold: its row's, or what `BUDGET_ENV` names for it."""
    name = BUDGET_ENV + re.sub(r"[^A-Z0-9]", "_", store.name.upper())
    value = (os.environ if env is None else env).get(name)
    return store.budget if value is None else parse_bytes(name, value)


def cache_root(env: dict[str, str] | None = None) -> Path | None:
    """`<cache>/watching-zenoh`; a relative XDG_CACHE_HOME is passed over, as the XDG rule says."""
    named = os.environ if env is None else env
    home = named.get("HOME", "")
    for base in (named.get("XDG_CACHE_HOME", ""), os.path.join(home, ".cache") if home else ""):
        if base and os.path.isabs(base):
            return Path(base) / CACHE
    return None


def directories(store: Store, env: dict[str, str] | None = None) -> list[Path]:
    """The directories of `store` on this machine, each its `*` part names among them."""
    root = cache_root(env)
    if root is None:
        return []
    if "*" not in store.name:
        return [root / store.name] if (root / store.name).is_dir() else []
    return sorted(p for p in root.glob(store.name) if p.is_dir())


def use(path: Path) -> None:
    """Marks `path` (an entry, or its stamp) used now; an entry another process let go is no error."""
    try:
        os.utime(path)
    except OSError:
        pass


# -- one entry ------------------------------------------------------------------------------------

@dataclass
class Entry:
    path: Path
    bytes: int
    last: float


def _disk(st: os.stat_result) -> int:
    """The blocks a file takes where the system counts them, else its size: the budget is of the disk."""
    blocks = getattr(st, "st_blocks", None)
    return st.st_size if blocks is None else blocks * 512


def _size_and_newest(path: Path) -> tuple[int, float]:
    """What `path` takes of the disk, each file once, and the newest modification time in it."""
    try:
        top = os.lstat(path)
    except OSError:
        return 0, 0.0
    seen = {(top.st_dev, top.st_ino)}
    total, newest = _disk(top), top.st_mtime
    if not stat.S_ISDIR(top.st_mode):
        return total, newest
    for here, dirs, files in os.walk(path, onerror=lambda _e: None):
        for name in dirs + files:
            try:
                st = os.lstat(os.path.join(here, name))
            except OSError:
                continue
            newest = max(newest, st.st_mtime)
            if (st.st_dev, st.st_ino) not in seen:
                seen.add((st.st_dev, st.st_ino))
                total += _disk(st)
    return total, newest


def measure(path: Path, store: Store) -> Entry:
    """`path` as an entry of `store`: its bytes and its last use (the module docstring)."""
    size, newest = _size_and_newest(path)
    if store.stamp:
        try:
            newest = os.stat(path / store.stamp).st_mtime
        except OSError:
            pass
    return Entry(path, size, newest)


def _children(directory: Path) -> list[Path]:
    """What `directory` holds, by name, but a name with a leading dot and a lock."""
    try:
        names = sorted(os.listdir(directory))
    except OSError:
        return []
    return [directory / n for n in names if not n.startswith(".") and not n.endswith(".lock")]


def parents(directory: Path, store: Store) -> list[Path]:
    """The directories of `store` in `directory` its entries are in, `depth` - 1 deep."""
    level = [directory]
    for _ in range(store.depth - 1):
        level = [p for d in level for p in _children(d) if p.is_dir() and not p.is_symlink()]
    return level


def entries(directory: Path, store: Store) -> list[Path]:
    """The entries of `store` in `directory`: the names its pattern matches, `depth` deep."""
    pattern = re.compile(store.entry)
    return [p for d in parents(directory, store) for p in _children(d) if pattern.fullmatch(p.name)]


def _flock(fd: int) -> bool:
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return True
    except OSError:
        return False


def _open_lock(path: Path) -> int | None:
    """An fd of `path` locked without waiting; None when a holder has it, -1 when there is none."""
    try:
        fd = os.open(path, os.O_RDONLY)
    except FileNotFoundError:
        return -1
    except OSError:
        return None
    if _flock(fd):
        return fd
    os.close(fd)
    return None


def _take(entry: Entry, store: Store, directory: Path, held: bool, now: float) -> Path | None:
    """Renames `entry` out of its store under its locks (the module docstring); where it went, or
    None when a holder has it or it was used since it was measured."""
    fds: list[int] = []
    beside = entry.path.with_name(entry.path.name + ".lock")
    try:
        wanted = []
        if store.store_lock and not held:
            wanted.append(directory / store.store_lock)
        if store.lock == "beside":
            wanted.append(beside)
        elif store.lock == "self":
            wanted.append(entry.path)
        for path in wanted:
            fd = _open_lock(path)
            if fd is None:
                return None
            fds.append(fd)
        again = measure(entry.path, store)
        if again.last > entry.last or now - again.last < MIN_IDLE:
            return None
        away = entry.path.with_name(f"{GONE}{entry.path.name}-{os.getpid()}")
        try:
            os.rename(entry.path, away)
        except OSError:
            return None
        if store.lock == "beside":
            try:
                beside.unlink()
            except OSError:
                pass
        return away
    finally:
        for fd in fds:
            if fd >= 0:
                os.close(fd)


def _delete(path: Path) -> None:
    """Deletes what was taken out of a store, a read-only part of it too."""
    def writable(func, p, _exc):
        try:
            os.chmod(os.path.dirname(p) or ".", 0o700)
            os.chmod(p, 0o700)
            func(p)
        except OSError:
            pass

    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path, onerror=writable)
    else:
        try:
            path.unlink()
        except OSError:
            pass


# -- one store ------------------------------------------------------------------------------------

@dataclass
class Outcome:
    """What one prune of one directory of a store found and did."""

    store: str
    directory: Path
    budget: int
    before: int
    after: int
    entries: int
    removed: list[tuple[str, int]]
    busy: bool = False
    dry: bool = False
    #: A record tree of the planner's, trimmed by its own rule, which counts no entries.
    records: bool = False

    def line(self) -> str:
        if self.busy:
            return f"cache-budget: {self.store} at {self.directory}: another prune holds it"
        said = f"cache-budget: {self.store} at {self.directory}: {_human(self.after)} of {_human(self.budget)}"
        if not self.records:
            said += f" in {self.entries - len(self.removed)} entries"
        if self.removed:
            verb = "would remove" if self.dry else "removed"
            said += f"; {verb} {len(self.removed)} ({_human(self.before - self.after)})"
        if self.records and self.dry and self.before > self.budget:
            said += "; its next trim lets go of the least recently used records"
        elif self.after > self.budget:
            said += "; over its budget: every entry left was used within six hours, spared or held"
        return said


def _human(n: int) -> str:
    for unit, size in (("GiB", GIB), ("MiB", MIB), ("KiB", KIB)):
        if n >= size:
            return f"{n / size:.1f} {unit}"
    return f"{n} B"


def prune_dir(store: Store, directory: Path, spare=(), held: bool = False, dry_run: bool = False,
              env: dict[str, str] | None = None) -> Outcome:
    """Holds `directory`, one directory of `store`, to its budget (the module docstring), sparing the
    paths `spare`; `held`: the caller holds the store's lock; `dry_run`: says what it would remove."""
    budget = budget_of(store, env)
    directory = Path(directory)
    outcome = Outcome(store.name, directory, budget, 0, 0, 0, [], dry=dry_run)
    if not directory.is_dir():
        return outcome
    if fcntl is None:
        found = [measure(p, store) for p in entries(directory, store)]
        outcome.before = outcome.after = sum(e.bytes for e in found)
        outcome.entries = len(found)
        return outcome
    gone: list[Path] = []
    fd = -1
    try:
        if dry_run:
            # A dry run writes nothing to the store, its book either: the time is a scratch file's.
            with tempfile.TemporaryFile() as scratch:
                now = os.fstat(scratch.fileno()).st_mtime
        else:
            book = directory.with_name(directory.name + BOOK)
            try:
                fd = os.open(book, os.O_RDWR | os.O_CREAT, 0o644)
            except OSError:
                outcome.busy = True
                return outcome
            if not _flock(fd):
                outcome.busy = True
                return outcome
            os.utime(book)
            now = os.stat(book).st_mtime
        for parent in [] if dry_run else parents(directory, store):
            try:
                gone.extend(parent / n for n in sorted(os.listdir(parent)) if n.startswith(GONE))
            except OSError:
                pass
        spared = {os.path.realpath(p) for p in spare}
        found = sorted((measure(p, store) for p in entries(directory, store)), key=lambda e: (e.last, e.path.name))
        total = sum(e.bytes for e in found)
        outcome.before, outcome.entries = total, len(found)
        for e in found:
            idle = now - e.last
            if idle < MIN_IDLE:
                break
            stale = store.max_idle is not None and idle > store.max_idle
            if not (stale or total > budget or budget == 0):
                break
            if os.path.realpath(e.path) in spared:
                continue
            if not dry_run:
                away = _take(e, store, directory, held, now)
                if away is None:
                    continue
                gone.append(away)
            outcome.removed.append((e.path.name, e.bytes))
            total -= e.bytes
        outcome.after = total
    finally:
        if fd >= 0:
            os.close(fd)
    for path in gone:
        _delete(path)
    return outcome


def prune(name: str, directory: Path | None = None, spare=(), held: bool = False, dry_run: bool = False,
          env: dict[str, str] | None = None) -> list[Outcome]:
    """Holds store `name` to its budget: in `directory`, else in each of its directories on this
    machine (`directories`). The planner's store is not one of entries: `prune_records` trims it."""
    store = row(name)
    if store is PLAN_STORE:
        raise ValueError(f"{name} is a store of records, which plan_store.py trims (prune_records)")
    where = [Path(directory)] if directory is not None else directories(store, env)
    return [prune_dir(store, d, spare, held, dry_run, env) for d in where]


def prune_records(dry_run: bool = False) -> list[Outcome]:
    """Trims each record tree of the planner's store this machine holds to its limit
    (`plan_store.trim`); with `dry_run`, says what each holds and trims nothing."""
    import plan_store

    outcomes: list[Outcome] = []
    for top in _children(plan_store.base()):
        for tree in _children(top):
            if not tree.is_dir():
                continue
            rel = f"{top.name}/{tree.name}"
            root = plan_store.store(rel)
            limit = plan_store.limit_of(rel)
            before, _ = _size_and_newest(root)
            after = before if dry_run else plan_store.trim(root, limit, spare=())
            outcomes.append(Outcome(f"plan-store/{rel}", root, limit, before, before if after is None else after,
                                    0, [], busy=after is None, dry=dry_run, records=True))
    return outcomes


# -- the command ----------------------------------------------------------------------------------

def parse(argv: list[str]) -> argparse.Namespace:
    """The command line (the module docstring); SystemExit on a usage error."""
    ap = argparse.ArgumentParser(prog="cache_budget.py", description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="mode", required=True)
    sub.add_parser("report", help="every store: where, what it holds, its budget")
    one = sub.add_parser("prune", help="hold one store to its budget")
    one.add_argument("store")
    one.add_argument("--dir", type=Path, help="the store's directory, in place of the cache root's")
    one.add_argument("--spare", type=Path, action="append", default=[], help="an entry never removed")
    one.add_argument("--held", action="store_true", help="the caller holds the store's lock")
    one.add_argument("--dry-run", action="store_true")
    every = sub.add_parser("prune-all", help="hold every store of the table to its budget")
    every.add_argument("--dry-run", action="store_true")
    return ap.parse_args(argv)


def prune_args(args: argparse.Namespace) -> list[Outcome]:
    """What `prune <store>` does: hold that one store to its budget."""
    return prune(args.store, args.dir, args.spare, args.held, args.dry_run)


def main(argv: list[str]) -> int:
    try:
        args = parse(argv)
    except SystemExit as e:
        return 2 if e.code else 0
    try:
        if args.mode == "prune" and args.store == PLAN_STORE.name:
            outcomes = prune_records(args.dry_run)
        elif args.mode == "prune":
            outcomes = [o for o in prune_args(args) if o.removed or o.busy or o.after > o.budget]
        else:
            dry = args.mode == "report" or args.dry_run
            outcomes = [o for s in STORES if s is not PLAN_STORE for o in prune(s.name, dry_run=dry)]
            outcomes += prune_records(dry)
        for o in outcomes:
            print(o.line())
        return 0
    except (KeyError, ValueError) as e:
        print(f"cache-budget: {e.args[0] if e.args else e}", file=sys.stderr)
        return 2


# -- selftest -------------------------------------------------------------------------------------

def _put(path: Path, size: int, at: float) -> Path:
    """A file of `size` bytes at `path`, its time and its directory's set to `at`."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"x" * size)
    os.utime(path, (at, at))
    os.utime(path.parent, (at, at))
    return path


def selftest() -> int:
    failures: list[str] = []
    checks = 0

    def expect(ok: bool, what: str, detail: object = "") -> None:
        nonlocal checks
        checks += 1
        if not ok:
            failures.append(f"{what} {detail}".rstrip())

    names = [s.name for s in STORES]
    expect(len(names) == len(set(names)), "a store is named twice", names)
    for s in STORES:
        re.compile(s.entry)
        expect(s.budget >= 0 and bool(s.why) and s.depth >= 1 and (s.lock is None or s.lock in LOCKS)
               and s.name.count("*") <= 1 and not s.name.startswith("/"), f"the row of {s.name} is not well formed")
    # Red if the planner's limits stop being this table's.
    expect(PLAN_LIMITS == {"lane-digest/analyses": 1 * GIB} and PLAN_DEFAULT == 256 * MIB,
           "the planner's limits are not the table's", (PLAN_LIMITS, PLAN_DEFAULT))
    expect(budget_of(row("oracles/sce-codegen"), {"WZ_CACHE_BUDGET_ORACLES_SCE_CODEGEN": "3M"}) == 3 * MIB
           and budget_of(row("oracles/sce-codegen"), {"WZ_CACHE_BUDGET_ORACLES_CODEC_GEN": "1"}) == 512 * MIB
           and budget_of(row("oracles/zenohd/*/build"), {"WZ_CACHE_BUDGET_ORACLES_ZENOHD___BUILD": "2K"}) == 2 * KIB,
           "a budget is not moved by its own variable alone")
    for bad in ("", "-1", "2T", "x"):
        try:
            budget_of(row("ro-tree"), {"WZ_CACHE_BUDGET_RO_TREE": bad})
            expect(False, f"a budget {bad!r} was accepted")
        except ValueError:
            pass
    expect(cache_root({"XDG_CACHE_HOME": "/x", "HOME": "/h"}) == Path("/x/watching-zenoh")
           and cache_root({"XDG_CACHE_HOME": "rel", "HOME": "/h"}) == Path("/h/.cache/watching-zenoh")
           and cache_root({"HOME": ""}) is None, "the cache root is not the XDG rule's")

    with tempfile.TemporaryDirectory(prefix="wz-cache-budget-") as tmp:
        base = Path(tmp)
        clock = base / "clock"
        clock.write_text("")
        now = os.stat(clock).st_mtime
        hour = 3600.0

        def entry(d: Path, name: str, used: float, size: int = 256 * KIB) -> Path:
            """An entry with a payload and a stamp, both of the time it was used."""
            p = d / name
            _put(p / "payload", size, now - used)
            _put(p / ".used", 0, now - used)
            return p

        # Five entries of 256 KiB: the budget holds three and a block or two of each directory, not four.
        d = base / "stamped"
        stamped = Store("t/stamped", 900 * KIB, "test", entry=r"e[0-9]", stamp=".used", lock="beside")
        oldest, old, mid, new, fresh = (entry(d, f"e{i}", h * hour) for i, h in enumerate((40, 30, 20, 10, 1), 1))
        stranger = _put(d / "not-an-entry" / "f", 64 * KIB, now - 90 * hour).parent
        (d / "e2.lock").write_text("")
        got = prune_dir(stamped, d, spare=[oldest])
        # Red if the order is not the last use, the spared entry goes, or a prune stops short of the budget.
        expect([n for n, _ in got.removed] == ["e2", "e3"] and oldest.exists() and not old.exists()
               and not mid.exists() and new.exists() and fresh.exists() and stranger.exists(),
               "a store over its budget does not let go of the least recently used first, sparing what it is told",
               got.removed)
        expect(not (d / "e2.lock").exists() and got.after <= 900 * KIB,
               "an entry taken leaves its lock, or the store is not within its budget", got.after)
        expect(not any(p.name.startswith(GONE) for p in d.iterdir()), "an entry taken out was not deleted")

        # A holder's lock keeps its entry; an entry used within MIN_IDLE stays over the budget.
        d = base / "held"
        retired = Store("t/held", 0, "test", entry=r"e[0-9]", stamp=".used", lock="beside")
        locked, young = entry(d, "e1", 50 * hour), entry(d, "e2", 5 * hour)
        (d / "e1.lock").write_text("")
        holder = os.open(d / "e1.lock", os.O_RDONLY)
        fcntl.flock(holder, fcntl.LOCK_EX)
        got = prune_dir(retired, d)
        expect(locked.exists() and young.exists() and got.removed == [],
               "an entry a holder locks, or one used within six hours, was removed", got.removed)
        expect("over its budget" in got.line(), "a store left over its budget does not say so", got.line())
        os.close(holder)
        got = prune_dir(retired, d)
        # Red if a store of budget 0 keeps an idle entry.
        expect(not locked.exists() and young.exists(), "a store of budget 0 kept an idle entry", got.removed)

        # The stamp decides an entry's last use; without one the newest time in the entry does.
        d = base / "stamps"
        by_stamp = entry(d, "e1", 30 * hour)
        os.utime(by_stamp / "payload", (now - hour, now - hour))
        bare = _put(d / "e2" / "deep" / "f", 64 * KIB, now - 40 * hour).parent.parent
        _put(bare / "deep" / "g", 0, now - 40 * hour)
        os.utime(bare / "deep" / "g", (now - 2 * hour, now - 2 * hour))
        os.utime(bare, (now - 40 * hour, now - 40 * hour))
        got = prune_dir(Store("t/stamps", 1, "test", entry=r"e[0-9]", stamp=".used"), d)
        expect(not by_stamp.exists() and bare.exists(),
               "an entry's stamp does not decide its last use, or a write deep in an unstamped one is no use",
               got.removed)

        # An entry idle past max_idle goes under the budget; a newer one stays.
        d = base / "idle"
        stale, kept = entry(d, "e1", 3 * DAY), entry(d, "e2", 1 * DAY)
        prune_dir(Store("t/idle", GIB, "test", entry=r"e[0-9]", stamp=".used", max_idle=2 * DAY), d)
        expect(not stale.exists() and kept.exists(), "max_idle does not retire an idle entry under the budget")

        # A dry run says and removes nothing; a store another prune holds is left to it.
        d = base / "dry"
        dry = Store("t/dry", 1, "test", entry=r"e[0-9]")
        a = _put(d / "e1" / "f", 64 * KIB, now - 50 * hour).parent
        got = prune_dir(dry, d, dry_run=True)
        expect(a.exists() and [n for n, _ in got.removed] == ["e1"] and "would remove 1" in got.line()
               and not (base / ("dry" + BOOK)).exists(),
               "a dry run removed or wrote, or did not say what it would", got.line())
        prune_dir(Store("t/dry", GIB, "test", entry=r"e[0-9]"), d)
        other = os.open(base / ("dry" + BOOK), os.O_RDWR)
        fcntl.flock(other, fcntl.LOCK_EX)
        got = prune_dir(dry, d)
        expect(got.busy and a.exists(), "a prune did not leave a store another prune holds")
        os.close(other)

        # The store's lock, and an entry locked as itself (tree_root's protocol), with a `.gone-` left.
        d = base / "roots"
        roots = Store("t/roots", 1, "test", entry=r"[0-9a-f]{64}", lock="self", store_lock=".lock")
        r1, r2 = (_put(d / (c * 64) / "f", 64 * KIB, now - 50 * hour).parent for c in "ab")
        (d / ".lock").write_text("")
        left = _put(d / f"{GONE}{'c' * 64}-1" / "f", 8, now).parent
        held_store = os.open(d / ".lock", os.O_RDONLY)
        fcntl.flock(held_store, fcntl.LOCK_EX)
        got = prune_dir(roots, d)
        expect(r1.exists() and r2.exists() and got.removed == [] and not left.exists(),
               "an entry was taken while the store's lock was held, or a left `.gone-` stayed")
        got = prune_dir(roots, d, held=True, spare=[r2])
        expect(not r1.exists() and r2.exists(), "a caller holding the store's lock cannot prune it", got.removed)
        os.close(held_store)
        root_fd = os.open(r2, os.O_RDONLY)
        fcntl.flock(root_fd, fcntl.LOCK_EX)
        prune_dir(roots, d)
        expect(r2.exists(), "a root its run locks was removed")
        os.close(root_fd)

        # Entries two deep, a read-only one among them, by the command line and by the table's row.
        d = base / "deep"
        ro = _put(d / "kind" / ("1" * 16) / "f", 64 * KIB, now - 50 * hour).parent
        keep = _put(d / "kind" / ("2" * 16) / "f", 64 * KIB, now - 60 * hour).parent
        (ro / "f").chmod(0o444)
        ro.chmod(0o555)
        got = prune_args(parse(["prune", "oracles/fixtures", "--dir", str(d), "--spare", str(keep)]))
        expect([o.removed for o in got] == [[]] and ro.exists() and keep.exists(),
               "a store within its budget lost an entry by the command line", got)
        got = prune_dir(row("oracles/fixtures"), d, spare=[keep], env={"WZ_CACHE_BUDGET_ORACLES_FIXTURES": "1"})
        expect(not ro.exists() and keep.exists() and not any((d / "kind").glob(GONE + "*")),
               "a read-only entry two deep was not removed", got.removed)
        for name, said in (("no-such-store", "no store 'no-such-store'"), ("plan-store", "a store of records")):
            try:
                prune_args(parse(["prune", name]))
                refused = ""
            except (KeyError, ValueError) as e:
                refused = str(e.args[0])
            expect(said in refused, f"a prune of {name} was not refused by name", refused)
        with contextlib.redirect_stderr(io.StringIO()):
            try:
                parse(["prune"])
                usage = False
            except SystemExit:
                usage = True
        expect(usage, "a prune that names no store was taken")

    for what in failures:
        print(f"cache_budget selftest FAIL: {what}", file=sys.stderr)
    if failures:
        return 1
    print(f"cache_budget selftest: {checks} checks pass")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if sys.argv[1:] == ["--selftest"]:
        sys.exit(selftest())
    sys.exit(main(sys.argv[1:]))
