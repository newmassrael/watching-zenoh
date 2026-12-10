#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4654 (no register item) -- where the planner keeps what it read, for every checkout of a clone.

The planner (`lane_digest.py`, `lane_graph.py`, `preflight_shapes.py`) keeps each analysis,
digest, listing and reading it makes, keyed by the content it read and the reader's code: a record
under a key is the record any checkout would make for it. So the records are kept once for the
clone, in its git common directory (`<common>/wz-plan-store/<rel>`), and a new worktree reads back
what another planned; a products directory (`WZ_ARTIFACT_ROOT`, `artifact_root.py`) is one
checkout's and would start every worktree with none.

`WZ_PLAN_STORE` (an absolute path) names another directory, which a selftest gives a process of
its own so it reads back nothing it did not write. A checkout with no git directory (a tree
unpacked to run its gates) keeps them under its products directory.

A record is a cache entry, read and written through `read_text` and `write_text`: each store
keeps what was used last up to its limit (`LIMITS`, `WZ_PLAN_STORE_LIMIT_<NAME>`) and a write
past it lets go of the least recently used (`trim`). A record let go is made again, to the same
value, so a trim costs work and never changes what a plan selects.

    python3 scripts/lib/plan_store.py --selftest
    python3 scripts/lib/plan_store.py <rel>        the directory of <rel>
"""

from __future__ import annotations

import os
import pathlib
import re
import sys
import tempfile
import time
from collections.abc import Iterable

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from artifact_root import CHECKOUT, artifact  # noqa: E402

try:
    import fcntl
except ImportError:  # Windows: a trim takes no lock, and a record it lets go is a miss there too
    fcntl = None  # type: ignore[assignment]

#: The variable that names the directory in place of the clone's.
ENV = "WZ_PLAN_STORE"
#: The directory under the git common directory.
SHARED = "wz-plan-store"

#: The bytes a store may hold, by store; a store not named here holds `DEFAULT_LIMIT`. The
#: analyses are the large records (a reader's change starts a new set of them), so they hold most.
LIMITS = {"lane-digest/analyses": 2 << 30}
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
#: The files of a store that are not records: its trim lock and the size its last trim counted.
LOCK = ".lock"
USAGE = ".usage"

#: The limit of each store this process named, by its directory.
_LIMITS: dict[pathlib.Path, int] = {}
#: The records this process read or wrote: none is let go by its own trims.
_USED: set[pathlib.Path] = set()
#: For each store this process wrote: the size last counted (None: not yet) and the bytes written since.
_SIZES: dict[pathlib.Path, list] = {}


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


def common_dir(checkout: pathlib.Path) -> pathlib.Path | None:
    """The git common directory of `checkout`, read from its files (no git process): `.git`
    itself, or for a worktree the `commondir` of the directory its `.git` file names. None for
    a checkout with no git directory."""
    dot = checkout / ".git"
    if dot.is_dir():
        return dot
    try:
        line = dot.read_text(encoding="utf-8").strip()
    except OSError:
        return None
    if not line.startswith("gitdir:"):
        return None
    gitdir = pathlib.Path(line[len("gitdir:"):].strip())
    if not gitdir.is_absolute():
        gitdir = checkout / gitdir
    try:
        common = (gitdir / "commondir").read_text(encoding="utf-8").strip()
    except FileNotFoundError:
        return pathlib.Path(os.path.normpath(gitdir))
    except OSError:
        return None
    path = pathlib.Path(common)
    return pathlib.Path(os.path.normpath(path if path.is_absolute() else gitdir / path))


def store(rel: str, env: dict[str, str] | None = None, checkout: pathlib.Path = CHECKOUT) -> pathlib.Path:
    """The directory the planner keeps the records of `rel` in (see the module docstring)."""
    if pathlib.PurePath(rel).is_absolute():
        raise ValueError(f"a store is named relative to the shared directory, got {rel!r}")
    value = (os.environ if env is None else env).get(ENV, "")
    if value:
        base = pathlib.Path(value)
        if not base.is_absolute():
            raise ValueError(f"{ENV} must be an absolute path, got {value!r}")
        _LIMITS[base / rel] = limit_of(rel, env)
        return base / rel
    common = common_dir(checkout)
    if common is None:
        root = artifact(f"target/{SHARED}/{rel}", env, checkout)
    else:
        root = common / SHARED / rel
    _LIMITS[root] = limit_of(rel, env)
    return root


# -- a store bounded by its limit -------------------------------------------------------------------
#
# A record is a cache entry: reading it back saves the work of making it, and a record that is
# not there is made again, to the same value. So a store keeps what was used last up to its limit
# and lets go of the rest, the least recently used first. A record's modification time is when it
# was last used: a write sets it and a read moves it (`read_text`); the access time is not read,
# as a filesystem mounted noatime or relatime does not keep it. Every age is read against the
# file system's own time, the modification time it just gave a write or a trim's lock, so the
# times compared are of one clock, the one that dated the records.


def read_text(path: pathlib.Path) -> str:
    """The record at `path`, marked used now; raises as `Path.read_text` does, FileNotFoundError
    where the store has none or let it go."""
    text = path.read_text(encoding="utf-8")
    _USED.add(path)
    try:
        os.utime(path)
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
    root = next((p for p in path.parents if p in _LIMITS), None)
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
        usage = root / USAGE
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
    try:
        root.mkdir(parents=True, exist_ok=True)
        lock = open(root / LOCK, "a", encoding="utf-8")
    except OSError:
        return None
    with lock:
        if fcntl is not None:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except OSError:
                return None
        try:
            os.utime(root / LOCK)
            now = os.stat(root / LOCK).st_mtime
        except OSError:
            return None
        records: list[tuple[int, int, str]] = []
        dirs: list[str] = []
        total = 0
        for top, subdirs, names in os.walk(root):
            dirs.extend(os.path.join(top, d) for d in subdirs)
            for name in names:
                if top == str(root) and name.startswith((LOCK, USAGE)):
                    continue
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
        if total > limit:
            goal = int(limit * LOW_WATER)
            for mtime, size, path in sorted(records):
                if total <= goal:
                    break
                if _unlink(path, mtime):
                    total -= size
        for d in sorted(dirs, key=len, reverse=True):
            try:
                os.rmdir(d)
            except OSError:
                pass  # not empty, or another process's
        try:
            usage = root / f"{USAGE}.{os.getpid()}.tmp"
            usage.write_text(str(total), encoding="utf-8")
            os.replace(usage, root / USAGE)
        except OSError:
            pass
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

    root = store("lane-digest/analyses", {ENV: str(base / "bounded"), LIMIT_ENV + "LANE_DIGEST_ANALYSES": "200K"})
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
    old = time.time() - 3600
    # Files another process kept, used an hour ago and older, oldest first.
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
        total = sum(_bytes(p.stat()) for p in root.rglob("*") if p.is_file() and not p.name.startswith("."))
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
        lock = open(root / LOCK, "a")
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


def _concurrent_selftest(base: pathlib.Path, expect) -> None:
    """Writers and trims of three processes at once over one store."""
    import json as _json
    import subprocess

    shared = base / "concurrent"
    env = dict(os.environ, **{ENV: str(shared), LIMIT_ENV + "LANE_DIGEST_ANALYSES": "16K"})
    procs = [subprocess.Popen([sys.executable, "-c", _WRITER, str(pathlib.Path(__file__).resolve().parent), who],
                              env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
             for who in "abc"]
    done = [(p.wait(), *p.communicate()) for p in procs]
    root = shared / "lane-digest" / "analyses"
    left = [p for p in root.rglob("*") if p.is_file() and not p.name.startswith(".")]
    # Red if a process fails, or reads a record another wrote or trimmed as anything but whole or
    # absent: a write is a rename and a trim an unlink, never a half of either.
    expect(all(rc == 0 and out.strip() == "0" for rc, out, _ in done), f"concurrent writers: {done}")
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
        unset: dict[str, str] = {}
        # Red if a clone and its worktree keep their records apart, which starts every worktree
        # with none.
        expect(store("a/b", unset, clone) == store("a/b", unset, tree) == clone / ".git" / SHARED / "a/b",
               "a worktree does not share its clone's store")
        # Red if a products directory moves the store, which is one checkout's.
        expect(store("a", {"WZ_ARTIFACT_ROOT": str(base / "out")}, tree) == clone / ".git" / SHARED / "a",
               "a products directory moved the shared store")
        expect(store("a", {ENV: str(base / "own")}, tree) == base / "own" / "a",
               f"{ENV} does not name the store")
        expect(store("a", unset, bare) == bare / "target" / SHARED / "a",
               "a checkout with no git directory does not keep its records under its products")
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
        _bounded_selftest(base, expect)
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
