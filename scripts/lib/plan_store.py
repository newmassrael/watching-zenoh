#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4654 (no register item) -- where the planner keeps what it read, for every checkout of a machine.

The planner (`lane_digest.py`, `lane_graph.py`, `preflight_shapes.py`) keeps each analysis,
digest, listing and reading it makes, keyed by the content it read and the reader's code: a record
under a key is the record any checkout would make for it. So the records are a cache of the
machine's, in its user cache (`$XDG_CACHE_HOME`, else `~/.cache`; `<cache>/watching-zenoh/
plan-store/<rel>`), tagged as one (`CACHEDIR.TAG`): every clone, worktree and unpacked tree of the
machine reads back what another planned, and a products directory (`WZ_ARTIFACT_ROOT`,
`artifact_root.py`), one checkout's, would start each with none.

Not in a git directory: what a command writes there is the repository's, and bx carries it back
from the machine a run went to (bx RFC 0029, 4.3), so a judging that wrote its records there sent
tens of thousands of files back to the tree it came from, and refused them all where they met a
file of the tree. A cache is no effect of a run (RFC 0029, 4.1: a `CACHEDIR.TAG` directory, and
under the user cache): a run elsewhere keeps its records in that machine's cache, which the
repository's `[view] shared` keeps for each of its runs there (bx RFC 0035).

`WZ_PLAN_STORE` (an absolute path) names another directory, which a selftest gives a process of
its own so it reads back nothing it did not write. Where no home can be named, the records are
kept under the checkout's products.

A store keeps three kinds of file apart, as Git keeps its objects apart from its refs and index:

- records, under `<base>/<rel>`: a record's name is a digest of every input of its bytes (the
  reader's version among them), so one name has one content, whichever checkout or process wrote
  it; nothing else is under a record tree, so a copy of one carries records alone;
- indexes, one checkout's, under its products (`<products>/target/wz-plan-store/.index/<rel>`,
  `index`): which records of a slot were made last, read to find a record to carry to another
  tree, and memos of the checkout's own files; an index names records and holds none, and losing
  it costs work and changes no result;
- books: a record tree's trim lock beside it (`<base>/.books/<rel>/trim.lock`), and the size a
  checkout's last trim counted under its products (`.books` beside `.index`).

Two checkouts, or a bx slot and the tree it was sent from, may each write a record of one name
and agree to the byte; what each alone saw (an index, a count) is never in a tree they share.

A record is a cache entry, read and written through `read_text` and `write_text`: each store
keeps what was used last up to its limit (`LIMITS`, `WZ_PLAN_STORE_LIMIT_<NAME>`) and a write
past it lets go of the least recently used (`trim`). A record let go is made again, to the same
value, so a trim costs work and never changes what a plan selects. An index is bounded alike.

    python3 scripts/lib/plan_store.py --selftest
    python3 scripts/lib/plan_store.py <rel>        the directory of <rel>
"""

from __future__ import annotations

import contextlib
import os
import pathlib
import re
import sys
import tempfile
import time
from collections.abc import Callable, Iterable

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from artifact_root import CHECKOUT, artifact  # noqa: E402

try:
    import fcntl
except ImportError:  # Windows: a trim takes no lock, and a record it lets go is a miss there too
    fcntl = None  # type: ignore[assignment]

#: The variable that names the directory in place of the clone's.
ENV = "WZ_PLAN_STORE"
#: The directory of a checkout's products its indexes and books are under.
SHARED = "wz-plan-store"
#: The directory of the user cache the records are under (`base`).
CACHE = "watching-zenoh/plan-store"
#: What marks the records' directory a cache (the Cache Directory Tagging Specification): a
#: backup passes it over, and bx does not carry it back from a run (bx RFC 0029, 4.1).
TAG = "CACHEDIR.TAG"
TAG_TEXT = ("Signature: 8a477f597d28d172789f06886806bc55\n"
            "# The planner's records (scripts/lib/plan_store.py): a record lost is made again.\n")

#: The bytes a store may hold, by store; a store not named here holds `DEFAULT_LIMIT`. The
#: analyses are the large records (a reader's change starts a new set of them), so they hold most.
#: The receipts of scripts/size-verdict.sh, a directory of their own (`bounded`), grew by up to
#: 1.4 GB a day in December 2026: their limit holds the last two days. An entry of the test fixtures
#: (scripts/lib/fixtures.py, which lets go of directories by `let_go`) is 60 to 130 MB, and one a day
#: was made: theirs holds about the last ten.
LIMITS = {"lane-digest/analyses": 2 << 30, "size-receipts": 2 << 30, "fixtures": 1 << 30}
DEFAULT_LIMIT = 512 << 20
#: `<LIMIT_ENV><NAME>` moves the limit of one store: NAME is the store's name upper-cased with
#: every other character `_` (`lane-digest/analyses` is `LANE_DIGEST_ANALYSES`), the value a
#: count of bytes with an optional K, M or G.
LIMIT_ENV = "WZ_PLAN_STORE_LIMIT_"
#: What a trim leaves of the limit, so the next one is a tenth of the limit of writes away.
LOW_WATER = 0.9
#: How long the size a trim counted stands for the store's size in another process.
COUNT_FRESH = 600
#: How old a temporary file is before no writer is taken to be finishing it (one killed between
#: its write and its rename).
STALE_TMP = 86400
#: The trees beside the record trees under a base, and under a checkout's products: the indexes
#: and the books. A store's name never starts with a dot, so neither is a record tree.
INDEX = ".index"
BOOKS = ".books"
#: The books of a store: its trim lock and the size its last trim counted.
LOCK = "trim.lock"
USAGE = "usage"
#: The bytes the indexes of one store may hold: each names records, a few lines a slot.
INDEX_LIMIT = 64 << 20

#: The limit of each store this process named, by its directory.
_LIMITS: dict[pathlib.Path, int] = {}
#: The records this process read or wrote: none is let go by its own trims.
_USED: set[pathlib.Path] = set()
#: For each store this process wrote: the size last counted (None: not yet) and the bytes written since.
_SIZES: dict[pathlib.Path, list] = {}
#: The index tree of each record tree this process named (`store`), the last checkout's that named it.
_INDEX: dict[pathlib.Path, pathlib.Path] = {}
#: The directories of the books of each record or index tree this process named: (its lock's, its count's).
_BOOKS: dict[pathlib.Path, tuple[pathlib.Path, pathlib.Path]] = {}


def limit_of(rel: str, env: dict[str, str] | None = None) -> int:
    """The bytes store `rel` may hold (`LIMITS`, `LIMIT_ENV`)."""
    name = LIMIT_ENV + re.sub(r"[^A-Z0-9]", "_", rel.upper())
    value = (os.environ if env is None else env).get(name)
    if value is None:
        return LIMITS.get(rel, DEFAULT_LIMIT)
    m = re.fullmatch(r"\s*(\d+)\s*([KMG]?)\s*", value.upper())
    if m is None:
        raise ValueError(f"{name} must be a count of bytes with an optional K, M or G, got {value!r}")
    return int(m.group(1)) << {"": 0, "K": 10, "M": 20, "G": 30}[m.group(2)]


def base(env: dict[str, str] | None = None, checkout: pathlib.Path = CHECKOUT) -> pathlib.Path:
    """The directory the records are under (the module docstring): `ENV`'s, else the user cache's
    `CACHE`, else, with no home to name, the checkout's products."""
    named = os.environ if env is None else env
    value = named.get(ENV, "")
    if value:
        path = pathlib.Path(value)
        if not path.is_absolute():
            raise ValueError(f"{ENV} must be an absolute path, got {value!r}")
        return path
    # The XDG Base Directory Specification: a relative XDG_CACHE_HOME is ignored.
    xdg = named.get("XDG_CACHE_HOME", "")
    if xdg and pathlib.Path(xdg).is_absolute():
        return pathlib.Path(xdg) / CACHE
    home = named.get("HOME", "")
    if home and pathlib.Path(home).is_absolute():
        return pathlib.Path(home) / ".cache" / CACHE
    try:
        return pathlib.Path.home() / ".cache" / CACHE
    except RuntimeError:
        return artifact(f"target/{SHARED}", env, checkout)


#: The record directories this process tagged (`_tag`).
_TAGGED: set[pathlib.Path] = set()


def _tag(where: pathlib.Path) -> None:
    """Marks `where` a cache (`TAG`) once, where it can be written; one that cannot is a store
    every write to which fails alike, and reading it is reading a miss."""
    if where in _TAGGED:
        return
    _TAGGED.add(where)
    tag = where / TAG
    if tag.is_file():
        return
    tmp = tag.with_name(f"{TAG}.{os.getpid()}.tmp")
    try:
        where.mkdir(parents=True, exist_ok=True)
        tmp.write_text(TAG_TEXT, encoding="utf-8")
        os.replace(tmp, tag)
    except OSError:
        with contextlib.suppress(OSError):
            tmp.unlink()


def store(rel: str, env: dict[str, str] | None = None, checkout: pathlib.Path = CHECKOUT) -> pathlib.Path:
    """The directory the planner keeps the records of `rel` in (see the module docstring); its
    index tree is `index` of it."""
    parts = pathlib.PurePath(rel).parts
    if pathlib.PurePath(rel).is_absolute() or not parts or parts[0].startswith("."):
        raise ValueError(f"a store is named relative to the shared directory, by a name with no "
                         f"leading dot, got {rel!r}")
    own = artifact(f"target/{SHARED}", env, checkout)
    records = base(env, checkout)
    if not (os.environ if env is None else env).get(ENV) and records != own:
        _tag(records)
    root, index_root = records / rel, own / INDEX / rel
    _LIMITS[root] = limit_of(rel, env)
    _LIMITS[index_root] = INDEX_LIMIT
    _INDEX[root] = index_root
    _BOOKS[root] = (records / BOOKS / rel, own / BOOKS / rel)
    _BOOKS[index_root] = (own / BOOKS / INDEX / rel,) * 2
    return root


def bounded(root: pathlib.Path, name: str, env: dict[str, str] | None = None) -> pathlib.Path:
    """The directory `root`, which is no store of the plan's, bounded as the store `name` is
    (`LIMITS`, `LIMIT_ENV`): what `write_text` and `read_text` do under it, they do as in a store.
    Its books are beside it (`books`)."""
    root = pathlib.Path(os.path.abspath(root))
    _LIMITS[root] = limit_of(name, env)
    return root


def index(root: pathlib.Path | None) -> pathlib.Path | None:
    """The index tree of the record tree `root` (the module docstring); None for a tree this
    process did not name through `store`, whose slots no index keeps."""
    return None if root is None else _INDEX.get(root)


def books(root: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path]:
    """The trim lock and the counted size of the record or index tree `root` (the module
    docstring); for one this process did not name through `store`, beside it, never in it."""
    lock_dir, count_dir = _BOOKS.get(root) or (root.parent / BOOKS / root.name,) * 2
    return lock_dir / LOCK, count_dir / USAGE


def kept_bytes(env: dict[str, str] | None = None, checkout: pathlib.Path = CHECKOUT) -> int:
    """What the records of every store take of the disk (`base`)."""
    total = 0
    for top, _, names in os.walk(base(env, checkout)):
        for name in names:
            with contextlib.suppress(OSError):
                total += _bytes(os.stat(os.path.join(top, name)))
    return total


# -- a store bounded by its limit -------------------------------------------------------------------
#
# A record is a cache entry: reading it back saves the work of making it, and a record that is
# not there is made again, to the same value. So a store keeps what was used last up to its limit
# and lets go of the rest, the least recently used first. A record's modification time is when it
# was last used, to a day: a write sets it, and a use moves one more than a day old
# (`mark_used`); the access time is not read, as a filesystem mounted noatime or relatime does not
# keep it. A use within the day writes nothing, so a plan whose records are laid under it to be
# read alone (an overlay copies a file whole to move its time) reads them where they lie. Every
# age is read against the file system's own time, the modification time it just gave a write or a
# store's lock, so the times compared are of one clock, the one that dated the records.

#: How old the time of a record grows before a use moves it, in seconds.
USED_FRESH = 86400
#: The file system's time as this process first asked it at a store (`mark_used`): a process ends
#: long before a day does. None where the store's lock cannot be touched.
_NOW: dict[pathlib.Path, float | None] = {}


def _touched(held: pathlib.Path) -> float:
    """The file system's time, which it gives the lock `held` of a store."""
    os.utime(held)
    return os.stat(held).st_mtime


def _now(root: pathlib.Path) -> float | None:
    if root not in _NOW:
        held = books(root)[0]
        try:
            held.parent.mkdir(parents=True, exist_ok=True)
            held.touch()
            _NOW[root] = _touched(held)
        except OSError:
            _NOW[root] = None
    return _NOW[root]


def _root_of(path: pathlib.Path) -> pathlib.Path | None:
    """The store `path` is in; None for a file of no store this process named."""
    return next((p for p in path.parents if p in _LIMITS), None)


def mark_used(path: pathlib.Path) -> None:
    """Marks the record at `path` used now, where its time is more than `USED_FRESH` old, or its
    store is none this process named, which another may bound; FileNotFoundError where the store
    has none or let it go."""
    used, root = os.stat(path).st_mtime, _root_of(path)
    if root is not None:
        now = _now(root)
        if now is None or now - used <= USED_FRESH:
            return
    os.utime(path)


def read_text(path: pathlib.Path) -> str:
    """The record at `path`, marked used (`mark_used`); raises as `Path.read_text` does, FileNotFoundError
    where the store has none or let it go."""
    text = path.read_text(encoding="utf-8")
    _USED.add(path)
    try:
        mark_used(path)
    except OSError:
        pass  # a record another process let go after this one read it
    return text


def write_text(path: pathlib.Path, text: str) -> None:
    """Keeps `text` at `path` whole or not at all (a rename), then trims its store past its limit.
    Raises OSError where it cannot keep it; a trim's own failures are not this write's."""
    tmp = path.with_name(f"{path.name}.{os.getpid()}.tmp")
    try:
        # Another process's trim removes a directory it emptied at any point between this
        # process's making it and writing into it, and between `mkdir` finding it there and
        # checking that it is one (a FileExistsError despite `exist_ok`). So the directory is
        # made until the write lands in it: a trim removes only an empty directory, once in a
        # pass, so each turn that finds it gone follows a trim's removal. What is there and is
        # no directory is no trim's doing, and is this write's failure.
        while True:
            try:
                path.parent.mkdir(parents=True, exist_ok=True)
            except FileExistsError:
                if os.path.lexists(path.parent) and not path.parent.is_dir():
                    raise
                continue
            try:
                tmp.write_text(text, encoding="utf-8")
                break
            except FileNotFoundError:
                continue
        os.replace(tmp, path)
    except OSError:
        try:
            tmp.unlink()
        except OSError:
            pass
        raise
    _USED.add(path)
    root = _root_of(path)
    if root is not None:
        try:
            st = os.stat(path)
            _wrote(root, _bytes(st), st.st_mtime)
        except OSError:
            pass  # let go by another process's trim already


def _wrote(root: pathlib.Path, size: int, now: float) -> None:
    """Counts `size` bytes written to store `root` at `now`, the file system's time of the write,
    and trims the store past its limit."""
    sizes = _SIZES.setdefault(root, [_counted(root, now), 0])
    sizes[1] += size
    limit = _LIMITS[root]
    if sizes[0] is None or sizes[0] + sizes[1] > limit:
        got = trim(root, limit)
        # Another process trimming leaves the store at its low water.
        sizes[:] = [int(limit * LOW_WATER) if got is None else got, 0]


def _bytes(st: os.stat_result) -> int:
    """What a file takes of the disk: its blocks where the system counts them, else its size. A
    store of small records takes several times their sizes, and the limit is of the disk."""
    blocks = getattr(st, "st_blocks", None)
    return st.st_size if blocks is None else blocks * 512


def _counted(root: pathlib.Path, now: float) -> int | None:
    """The size the store's last trim counted, while it is fresh (`COUNT_FRESH`) at `now`."""
    try:
        usage = books(root)[1]
        if now - usage.stat().st_mtime > COUNT_FRESH:
            return None
        got = int(usage.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return got if got >= 0 else None


def trim(root: pathlib.Path, limit: int, spare: Iterable[pathlib.Path] | None = None) -> int | None:
    """Lets go of the least recently used records of store `root` while it holds more than
    `limit` bytes, down to `LOW_WATER` of it, sparing `spare` (this process's records when None),
    a temporary file a writer may still rename, and a record used since it was listed; removes the
    directories it empties and a temporary file older than `STALE_TMP`. The bytes left, or None
    when another process is trimming the store (its lock is held) or the store cannot be locked."""
    spared = {os.path.abspath(p) for p in (_USED if spare is None else spare)}
    held, counted = books(root)
    try:
        root.mkdir(parents=True, exist_ok=True)
        held.parent.mkdir(parents=True, exist_ok=True)
        lock = open(held, "a", encoding="utf-8")
    except OSError:
        return None
    with lock:
        if fcntl is not None:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except OSError:
                return None
        try:
            now = _touched(held)
        except OSError:
            return None
        records: list[tuple[int, int, str]] = []
        dirs: list[str] = []
        total = 0
        for top, subdirs, names in os.walk(root):
            dirs.extend(os.path.join(top, d) for d in subdirs)
            for name in names:
                path = os.path.join(top, name)
                try:
                    st = os.stat(path)
                except OSError:
                    continue
                if name.endswith(".tmp"):
                    if now - st.st_mtime > STALE_TMP and _unlink(path, st.st_mtime_ns):
                        continue
                    total += _bytes(st)
                    continue
                total += _bytes(st)
                if path not in spared:
                    records.append((st.st_mtime_ns, _bytes(st), path))
        total = let_go(records, total, limit, _unlink)
        for d in sorted(dirs, key=len, reverse=True):
            try:
                os.rmdir(d)
            except OSError:
                pass  # not empty, or another process's
        try:
            counted.parent.mkdir(parents=True, exist_ok=True)
            usage = counted.with_name(f"{USAGE}.{os.getpid()}.tmp")
            usage.write_text(str(total), encoding="utf-8")
            os.replace(usage, counted)
        except OSError:
            pass
        return total


def let_go(records: list[tuple[int, int, str]], total: int, limit: int, remove: Callable[[str, int], bool]) -> int:
    """What a store of `total` bytes holds once `remove` took its least recently used `records` (when
    each was used, its bytes, its path), while it holds more than `limit`, down to `LOW_WATER` of it.
    `remove` is given the path and the time, and says whether it is gone."""
    if total > limit:
        goal = int(limit * LOW_WATER)
        for used, size, path in sorted(records):
            if total <= goal:
                break
            if remove(path, used):
                total -= size
    return total


def _unlink(path: str, mtime_ns: int) -> bool:
    """Removes `path` unless it was used or written again since it was listed."""
    try:
        if os.stat(path).st_mtime_ns != mtime_ns:
            return False
        os.unlink(path)
    except FileNotFoundError:
        return True
    except OSError:
        return False
    return True


def _bounded_selftest(base: pathlib.Path, expect) -> None:
    """The store keeps what was used last and lets go of the rest past its limit."""
    import json as _json

    root = store("lane-digest/analyses", {ENV: str(base / "bounded"), "WZ_ARTIFACT_ROOT": str(base / "bounded-own"),
                                          LIMIT_ENV + "LANE_DIGEST_ANALYSES": "200K"})
    # Red if the variable does not move the limit of the store it names, or moves another's.
    expect(limit_of("lane-digest/analyses", {LIMIT_ENV + "LANE_DIGEST_ANALYSES": "3M"}) == 3 << 20
           and limit_of("lane-digest/analyses", {}) == 2 << 30
           and limit_of("lane-digest/texts", {LIMIT_ENV + "LANE_DIGEST_ANALYSES": "1"}) == DEFAULT_LIMIT,
           "a limit is not read per store")
    for bad in ("", "-1", "2T", "x"):
        try:
            limit_of("a", {LIMIT_ENV + "A": bad})
            expect(False, f"a limit {bad!r} was accepted")
        except ValueError:
            pass
    old = time.time() - 2 * USED_FRESH
    # Files another process kept, used two days ago, oldest first.
    others = []
    for i in range(6):
        path = root / "v" / f"o{i}.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(_json.dumps({"i": i, "pad": "x" * 40000}), encoding="utf-8")
        os.utime(path, (old + i, old + i))
        others.append(path)
    stale_tmp = root / "v" / "o9.json.1.tmp"
    stale_tmp.write_text("x", encoding="utf-8")
    os.utime(stale_tmp, (old - STALE_TMP, old - STALE_TMP))
    live_tmp = root / "v" / "o8.json.2.tmp"
    live_tmp.write_text("x", encoding="utf-8")
    def back(path: pathlib.Path) -> str | None:
        try:
            return read_text(path)
        except FileNotFoundError:
            return None

    # A read makes the oldest the latest used.
    read_back = read_text(others[0])
    used = _USED.copy()
    _USED.clear()
    try:
        mine = root / "w" / "mine.json"
        write_text(mine, _json.dumps({"pad": "y" * 40000}))
        total = sum(_bytes(p.stat()) for p in root.rglob("*") if p.is_file())
        # Red if a trim keeps its lock or its count in the record tree, where a copy of the
        # records would carry them, or its count beside the records, which another checkout's
        # count would meet: the tree holds the records and the temporary files alone.
        held, counted = books(root)
        expect(all(p.suffix in (".json", ".tmp") for p in root.rglob("*") if p.is_file())
               and held.is_file() and counted.is_file() and held.suffix == ".lock"
               and not held.is_relative_to(root) and counted.is_relative_to(base / "bounded-own"),
               "a trim's books are not kept apart from the records")
        # Red if a write past the limit leaves the store past it. Seven records of 40K and two
        # small temporary files over 200K: the three least used go, to under 180K.
        expect(total <= 200 << 10, f"the store holds {total} bytes past its limit of 200K")
        # Red if what this process wrote, or read, is let go, or what was used last goes before
        # what was used first.
        expect(mine.is_file() and others[0].is_file(), "a file this process used was let go")
        expect(not others[1].exists() and others[5].exists(), "the store let go of another than the least used")
        # Red if a temporary file a writer may still rename is removed, or one no writer finishes stays.
        expect(live_tmp.exists() and not stale_tmp.exists(), "temporary files are not told apart by age")
        # Red if what is kept reads back otherwise than it was written: a trim is a miss, never another value.
        expect(back(others[0]) == read_back and _json.loads(back(mine) or "{}").get("pad") == "y" * 40000,
               "a kept file reads back changed, or not at all")
        try:
            read_text(others[1])
            expect(False, "a file let go reads back")
        except FileNotFoundError:
            pass
        # Red if a trim while another process trims deletes anything.
        lock = open(books(root)[0], "a")
        try:
            if fcntl is not None:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                before = sorted(p.name for p in root.rglob("*.json"))
                expect(trim(root, 0, spare=()) is None and sorted(p.name for p in root.rglob("*.json")) == before,
                       "a trim ran while another held the store")
        finally:
            lock.close()
        # Red if a trim lets go of a record this process wrote or read, whatever its age.
        os.utime(mine, (old - 60, old - 60))
        expect(trim(root, 0) is not None and mine.is_file() and others[0].is_file() and not others[4].exists(),
               "a trim let go of a record its own process used")
        # Red if a trim to nothing leaves a file not spared, or the directories it emptied.
        expect(trim(root, 0, spare=()) == _bytes(live_tmp.stat()) and not any(root.rglob("*.json"))
               and not (root / "w").exists(),
               "a trim to nothing left files or directories")
    finally:
        _USED.clear()
        _USED.update(used)


_WRITER = """
import json, os, random, sys
sys.path.insert(0, sys.argv[1])
import plan_store
root = plan_store.store("lane-digest/analyses")
me, bad, misses = sys.argv[2], 0, 0
for i in range(40):
    plan_store.write_text(root / me / f"{i}.json", json.dumps({"who": me, "i": i, "pad": "z" * 700}))
    other = root / random.choice("abc") / f"{random.randrange(40)}.json"
    try:
        doc = json.loads(plan_store.read_text(other))
        bad += doc["who"] != other.parent.name or doc["i"] != int(other.stem)
    except FileNotFoundError:
        misses += 1
    except ValueError:
        bad += 1
print(bad)
"""


def _elsewhere_selftest(base: pathlib.Path, expect) -> None:
    """A directory of another's is bounded by the same body."""
    root = base / "elsewhere" / "kept"
    expect(bounded(root, "size-receipts", {LIMIT_ENV + "SIZE_RECEIPTS": "100K"}) == root
           and bounded(pathlib.Path(os.path.relpath(root)), "size-receipts", {LIMIT_ENV + "SIZE_RECEIPTS": "100K"}) == root,
           "a directory given relative to the working one is not the one it names")
    old = time.time() - 2 * USED_FRESH
    for i in range(3):
        path = root / f"t{i}" / "r"
        path.parent.mkdir(parents=True)
        path.write_text("x" * 40000, encoding="utf-8")
        os.utime(path, (old + i, old + i))
    read_text(root / "t0" / "r")
    # Red if a use within the day writes to the record, which a plan that reads another's records
    # through an overlay pays for with a copy of each, or if one of a record not there is passed over.
    fresh = root / "t1" / "r"
    aged = fresh.stat().st_mtime_ns
    os.utime(fresh, (time.time() - USED_FRESH / 2,) * 2)
    within = fresh.stat().st_mtime_ns
    read_text(fresh)
    expect(fresh.stat().st_mtime_ns == within, "a use within the day moves the record's time")
    os.utime(fresh, ns=(aged, aged))
    # Red if a record read by its path alone, in a process that did not name its store, is not marked:
    # the process that bounds the store would let it go before one nobody read.
    stray = base / "elsewhere" / "stray"
    stray.write_text("x", encoding="utf-8")
    os.utime(stray, ns=(within, within))
    read_text(stray)
    expect(stray.stat().st_mtime_ns != within, "a record of a store not named here is not marked used")
    try:
        mark_used(root / "none")
        expect(False, "a record that is not there is marked used")
    except FileNotFoundError:
        pass
    used = _USED.copy()
    _USED.clear()
    try:
        write_text(root / "t3" / "r", "y" * 40000)
    finally:
        _USED.clear()
        _USED.update(used)
    # Red if the directory is not bounded, if a read does not mark what it read, or if the books are in it.
    expect(sorted(p.relative_to(root).as_posix() for p in root.rglob("*")) == ["t0", "t0/r", "t3", "t3/r"],
           "another's directory keeps more than its limit, or not what was used last")


def _concurrent_selftest(base: pathlib.Path, expect) -> None:
    """Writers and trims of three processes at once over one store."""
    import json as _json
    import subprocess

    shared = base / "concurrent"
    env = dict(os.environ, **{ENV: str(shared), "WZ_ARTIFACT_ROOT": str(base / "concurrent-own"),
                              LIMIT_ENV + "LANE_DIGEST_ANALYSES": "16K"})
    procs = [subprocess.Popen([sys.executable, "-c", _WRITER, str(pathlib.Path(__file__).resolve().parent), who],
                              env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
             for who in "abc"]
    done = [(p.wait(), *p.communicate()) for p in procs]
    root = shared / "lane-digest" / "analyses"
    left = [p for p in root.rglob("*") if p.is_file() and not p.name.startswith(".")]
    # Red if a process fails, or reads a record another wrote or trimmed as anything but whole or
    # absent: a write is a rename and a trim an unlink, never a half of either.
    expect(all(rc == 0 and out.strip() == "0" for rc, out, _ in done), f"concurrent writers: {done}")
    expect(all(p.suffix == ".json" for p in root.rglob("*") if p.is_file()),
           "concurrent trims left a file that is no record in the record tree")
    expect(all(_json.loads(p.read_text(encoding="utf-8"))["who"] == p.parent.name for p in left),
           "a record left by concurrent writers does not read whole")
    # Red if three writers of 28K each leave the store unbounded; each may outrun another's trim
    # by what it wrote since, so the bound is the limit for each.
    expect(sum(p.stat().st_size for p in left) <= 3 * 16 * 1024 and not any(p.name.endswith(".tmp") for p in left),
           "concurrent writers left the store past its limits or a temporary file")


def _race_selftest(base: pathlib.Path, expect) -> None:
    """A write keeps its record whatever turns another process's trim takes around its directory,
    played in this process by a `mkdir` that loses each race once."""
    target = base / "race" / "d" / "r.json"
    real = pathlib.Path.mkdir
    turns = ["made, then let go", "made, then let go", "found, then gone"]
    # The store's own directory is there, so each `mkdir` of the record's is one turn.
    target.parent.parent.mkdir(parents=True)

    def raced(self: pathlib.Path, *args, **kwargs) -> None:
        if self != target.parent or not turns:
            return real(self, *args, **kwargs)
        if turns.pop(0) == "found, then gone":
            raise FileExistsError(17, "File exists", str(self))
        real(self, *args, **kwargs)
        self.rmdir()

    pathlib.Path.mkdir = raced  # type: ignore[method-assign]
    try:
        write_text(target, "kept")
    except OSError as e:
        expect(False, f"a write was lost to a trim around its directory: {e}")
    finally:
        pathlib.Path.mkdir = real  # type: ignore[method-assign]
        _USED.discard(target)
    # Red if a write gives up after a trim let go of its directory twice, or after `mkdir` lost the
    # race between finding the directory and checking it.
    expect(not turns and target.is_file() and target.read_text(encoding="utf-8") == "kept",
           "a write did not keep its record across a trim's turns around its directory")
    # Red if a write under a file, which no trim makes, is kept or retried without end.
    blocked = base / "race" / "file"
    blocked.write_text("x", encoding="utf-8")
    try:
        write_text(blocked / "r.json", "x")
        expect(False, "a write under a file was kept")
    except OSError:
        pass


def selftest() -> int:
    failures: list[str] = []

    def expect(ok: bool, what: str) -> None:
        if not ok:
            failures.append(what)

    with tempfile.TemporaryDirectory() as tmp:
        base = pathlib.Path(tmp)
        clone = base / "clone"
        (clone / ".git" / "worktrees" / "w").mkdir(parents=True)
        tree = base / "w"
        tree.mkdir()
        (tree / ".git").write_text(f"gitdir: {clone / '.git' / 'worktrees' / 'w'}\n", encoding="utf-8")
        (clone / ".git" / "worktrees" / "w" / "commondir").write_text("../..\n", encoding="utf-8")
        bare = base / "unpacked"
        bare.mkdir()
        home = base / "home"
        unset: dict[str, str] = {"HOME": str(home)}
        cache = home / ".cache" / CACHE
        # Red if a clone, its worktree and an unpacked tree keep their records apart, which starts
        # each with none, or keep them in a git directory, whose files bx carries back from a run.
        expect(store("a/b", unset, clone) == store("a/b", unset, tree) == store("a/b", unset, bare) == cache / "a/b",
               "the checkouts of a machine do not share the user cache's store")
        # Red if the records' directory is not marked a cache, which bx would carry back.
        expect((cache / TAG).read_text(encoding="utf-8").startswith("Signature: 8a477f597d28d172789f06886806bc55"),
               "the records' directory is not tagged a cache")
        expect(store("a", {"XDG_CACHE_HOME": str(base / "xdg"), "HOME": str(home)}, tree) == base / "xdg" / CACHE / "a"
               and store("a", {"XDG_CACHE_HOME": "rel", "HOME": str(home)}, tree) == cache / "a",
               "the user cache is not the one XDG_CACHE_HOME names, or a relative one is taken")
        # Red if a store's index or count is in the records' tree, where another checkout's of one
        # name and other bytes meets it, or its lock is not named as a lock, or a store may be
        # named as one of them.
        records = store("a/b", unset, tree)
        tree_index, tree_books = index(records), books(records)
        clone_index = index(store("a/b", unset, clone))
        own = tree / "target" / SHARED
        expect(tree_index == own / INDEX / "a/b" and clone_index == clone / "target" / SHARED / INDEX / "a/b"
               and tree_books == (cache / BOOKS / "a/b" / LOCK, own / BOOKS / "a/b" / USAGE)
               and books(own / INDEX / "a/b") == (own / BOOKS / INDEX / "a/b" / LOCK,
                                                  own / BOOKS / INDEX / "a/b" / USAGE)
               and index(base / "unnamed") is None
               and books(base / "unnamed") == (base / BOOKS / "unnamed" / LOCK, base / BOOKS / "unnamed" / USAGE),
               "a store's index and books are not kept apart from its records")
        expect(index(store("a", {ENV: str(base / "own"), "WZ_ARTIFACT_ROOT": str(base / "out")}, tree))
               == base / "out" / "target" / SHARED / INDEX / "a" and not (base / "own" / TAG).exists(),
               "a store named elsewhere does not keep its index under the checkout's products, or is tagged")
        for dotted in (INDEX, f"{BOOKS}/a", ".x"):
            try:
                store(dotted, unset, tree)
                expect(False, f"a store named {dotted!r} was accepted")
            except ValueError:
                pass
        # Red if a products directory moves the store, which is one checkout's.
        expect(store("a", {"WZ_ARTIFACT_ROOT": str(base / "out"), "HOME": str(home)}, tree) == cache / "a",
               "a products directory moved the shared store")
        expect(store("a", {ENV: str(base / "own")}, tree) == base / "own" / "a",
               f"{ENV} does not name the store")
        for bad in ({ENV: "rel"},):
            try:
                store("a", bad, tree)
                expect(False, f"a relative {ENV} was accepted")
            except ValueError:
                pass
        try:
            store("/abs", unset, tree)
            expect(False, "an absolute store name was accepted")
        except ValueError:
            pass
        room = base / "room"
        expect(kept_bytes({ENV: str(room)}) == 0, "records are counted where there are none")
        for n in ("a", "b"):
            (room / n).mkdir(parents=True)
            (room / n / "r").write_text("x" * 5000, encoding="utf-8")
        # Red if a store is left out of what the records take.
        expect(kept_bytes({ENV: str(room)}) == sum(_bytes((room / n / "r").stat()) for n in ("a", "b")) >= 10000,
               "what the records take is not of every store")
        _bounded_selftest(base, expect)
        _elsewhere_selftest(base, expect)
        _race_selftest(base, expect)
        _concurrent_selftest(base, expect)
    for what in failures:
        print(f"plan_store selftest FAIL: {what}", file=sys.stderr)
    if failures:
        return 1
    print("plan_store selftest: ok")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if sys.argv[1:] == ["--selftest"]:
        sys.exit(selftest())
    if len(sys.argv) == 2 and not sys.argv[1].startswith("-"):
        print(store(sys.argv[1]))
        sys.exit(0)
    print("usage: plan_store.py --selftest | <rel>", file=sys.stderr)
    sys.exit(2)
