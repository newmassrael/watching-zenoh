#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y736 (N30, N31, N32) -- the exact reap: keep what cargo declared, by UNIT.

`scripts/sweep-target.sh reap` takes this path when a gate run left an artefact
log (`WZ_ARTIFACT_LOG`, written through `artifact_filenames.py`). The log names
FILES; what cargo builds and reuses is a UNIT, and a unit is more than the files
it declares. This module turns the declared files into the set of units they
belong to and keeps every file and directory of those units.

## A unit is its hash

Every per-unit name cargo writes in a profile directory ends in the unit's
16-hex hash: `deps/libfoo-<h>.rlib`, `deps/libfoo-<h>.rmeta`, `deps/foo-<h>.d`,
`build/<pkg>-<h>/` and `.fingerprint/<pkg>-<h>/`. Measured on a cargo target
of this machine: the fingerprint directory of a library carries the same hash
as its rlib, and a build script's compile and run units each have a build
directory and a fingerprint directory of one hash. So the keep-set is a set of
hashes, read from the declared paths, and a file or directory is kept when its
hash is in it.

Three places a declared path does not show its unit's hash directly, each
answered rather than assumed:

* An UPLIFTED output (`<profile>/foo`, `<profile>/libfoo.rlib`) is what cargo
  declares for a root unit, and it is a hard link of `deps/foo-<h>`. Matching
  the declared files' inodes against `deps/` recovers `<h>`. Where the link
  was a copy instead (a file system without hard links), the unit is not
  recovered, is reaped, and is rebuilt: the cost of that miss is a build.
* A build script's RUN is declared only by its `out_dir`, which
  `artifact_filenames.py` reads from the `build-script-executed` message.
* A name with no hash (`deps/libfoo.so` of a cdylib) is never reaped: this
  cannot say which unit owns it.

## What is reaped

In every profile directory under the target (`debug`, `release`,
`<triple>/<profile>`, recognised by holding both `deps/` and `.fingerprint/`):
the files of `deps/`, the directories of `build/` and the directories of
`.fingerprint/` whose hash is not kept. Every lookup is a set lookup, so the
cost is linear in the files plus the declared paths, not their product.

## Refusals

* a log that names nothing under the target: an exact reap from it would
  condemn the whole tree;
* a reap larger than the share of the tree the caller allows: an artefact log
  that covers only part of a gate condemns everything the rest of it built.

## Eviction: the test units one runner built (`evict`, `run-tests`)

A runner of many feature sets (`nondefault-tests-gate.sh`) links a test
executable per test target and feature set, each the whole dependency tree, so
it gives back what it linked once it has run it. It evicts a UNIT, never a
file: `deps/<name>-<h>`, every `deps/<name>-<h>.<ext>` beside it and
`.fingerprint/<pkg>-<h>/`, the hash being the unit id cargo writes in both
names (`Metadata::unit_id`, which `pkg_dir` and `c_extra_filename` both
return in cargo's `build_runner/compilation_files.rs`). And it evicts only
the test units its own build compiled: `run-tests` appends that build's
messages to a file and `evict` reads the executables of the test units it did
not find current (`artifact_filenames.built_executables`). A unit another
command made is that command's, and a bin unit the build compiled for its
integration tests is the package's program, named by its uplifted link
`<profile>/<name>` and left to every command that runs it.

## Every removal holds the directory's locks

`remove_units` is the one way anything here leaves a profile directory, and it
plans and removes under `exclusive`: cargo's three locks of the directory, in
cargo's order, and the run lock. Cargo's own locks are not enough: cargo 1.97
lets go of them before it runs a test binary (`BuildRunner::compile` consumes
the layout that holds them, and cargo's `ops::run_tests` executes the binaries
after it returns), so a cargo holds no lock between finding a unit current and
executing it. `run-tests` holds the run lock shared from its build to its
last test and a removal holds it exclusive, which is what keeps an eviction
off a binary a runner is about to execute. A cargo outside `run-tests` that
runs a test of the same unit is not covered; it is the residue.
"""

from __future__ import annotations

import argparse
import contextlib
import fcntl
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Callable, Iterable, Iterator
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import artifact_filenames  # noqa: E402

#: A per-unit name: `<stem>-<16 hex>` with an optional extension.
HASH_RE = re.compile(r"-([0-9a-f]{16})(?:\.|$)")
#: The directories of a profile whose entries are named per unit.
UNIT_DIRS = ("deps", "build", ".fingerprint", "examples")
#: The lock files cargo takes in a profile directory, in the order `Layout::new` takes them
#: (cargo's `core/compiler/layout.rs`, the cargo of the pinned 1.97.0): the build directory's,
#: exclusive; the one an older cargo takes exclusive and this one shared; the artifact
#: directory's, exclusive. Holding the three exclusive excludes every cargo building there.
CARGO_LOCKS = (".cargo-build-lock", ".cargo-lock", ".cargo-artifact-lock")
#: Held shared by `run-tests` from its build to its last test, exclusive by a removal.
RUN_LOCK = ".wz-test-run-lock"
#: The exit status of an eviction that found a lock held and removed nothing.
EX_TEMPFAIL = 75


def unit_hash(name: str) -> str | None:
    m = HASH_RE.search(name)
    return m.group(1) if m else None


def _rel_parts(targets: tuple[Path, ...], path: str) -> tuple[str, ...] | None:
    """The components of `path` below the target, or None when it is elsewhere.
    `targets` holds the target as given and as resolved: the checkout's target
    may be a link to a cache, and cargo names it the way it reached it."""
    for target in targets:
        try:
            return Path(path).relative_to(target).parts
        except ValueError:
            continue
    return None


def declared_hash(rel: tuple[str, ...]) -> str | None:
    """The unit hash a path below the target shows, read from the entry that
    sits directly in a per-unit directory."""
    for i in range(1, len(rel)):
        if rel[i - 1] in UNIT_DIRS:
            h = unit_hash(rel[i])
            if h:
                return h
    return None


def profile_dirs(target: Path) -> list[Path]:
    """Every directory up to two levels below `target` that holds both
    `deps/` and `.fingerprint/`: what cargo makes a profile directory of."""
    found: list[Path] = []
    level = [target]
    for _ in range(2):
        nxt: list[Path] = []
        for d in level:
            try:
                entries = list(os.scandir(d))
            except OSError:
                continue
            for e in entries:
                if not e.is_dir(follow_symlinks=False):
                    continue
                p = Path(e.path)
                if (p / "deps").is_dir() and (p / ".fingerprint").is_dir():
                    found.append(p)
                else:
                    nxt.append(p)
        level = nxt
    return sorted(found)


def _size(path: Path) -> int:
    """Apparent bytes of a file, or of everything under a directory."""
    try:
        if not path.is_dir() or path.is_symlink():
            return path.lstat().st_size
    except OSError:
        return 0
    total = 0
    for base, _dirs, files in os.walk(path):
        for f in files:
            try:
                total += os.lstat(os.path.join(base, f)).st_size
            except OSError:
                pass
    return total


class Refusal(Exception):
    """A reap this module will not plan, with the reason to print."""


class Busy(Exception):
    """A lock a removal needs is held, and the caller asked not to wait."""


def _lock_file(profile: Path, name: str) -> int:
    return os.open(profile / name, os.O_RDWR | os.O_CREAT | os.O_CLOEXEC, 0o644)


@contextlib.contextmanager
def exclusive(profile: Path, wait: bool, out=sys.stdout) -> Iterator[None]:
    """Every lock of `profile` exclusive: no runner between its build and its last
    test, and no cargo building there. The run lock goes first and cargo's follow in
    cargo's order, so a holder of one never waits on a lock a removal holds."""
    held: list[int] = []
    try:
        for name in (RUN_LOCK, *CARGO_LOCKS):
            fd = _lock_file(profile, name)
            held.append(fd)
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                if not wait:
                    raise Busy(f"{profile / name} is held") from None
                print(f"  waiting for {profile / name}", file=out)
                fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        for fd in reversed(held):
            os.close(fd)


@contextlib.contextmanager
def run_hold(profile: Path) -> Iterator[None]:
    """The run lock of `profile` shared, for as long as a runner may execute what
    it built. The descriptor is not inherited, so a process a test leaves behind
    holds nothing."""
    profile.mkdir(parents=True, exist_ok=True)
    fd = _lock_file(profile, RUN_LOCK)
    try:
        fcntl.flock(fd, fcntl.LOCK_SH)
        yield
    finally:
        os.close(fd)


def _remove(p: Path) -> None:
    if p.is_dir() and not p.is_symlink():
        shutil.rmtree(p, ignore_errors=True)
    else:
        try:
            p.unlink()
        except FileNotFoundError:
            pass


def remove_units(
    profile: Path,
    select: Callable[[], list[Path]],
    wait: bool,
    out=sys.stdout,
) -> tuple[list[Path], int]:
    """Remove from `profile` the unit entries `select` names, read under `exclusive`
    so the directory cannot change between the choice and the removal. A unit's
    fingerprint goes before its outputs: a removal cut short leaves outputs that
    cargo builds again, never a fingerprint whose unit is gone. Returns the
    entries and their KiB."""
    with exclusive(profile, wait, out):
        doomed = sorted(select(), key=lambda p: (p.parent.name != ".fingerprint", str(p)))
        kb = sum(_size(p) for p in doomed) // 1024
        for p in doomed:
            _remove(p)
    return doomed, kb


def keep_hashes(target: Path, declared: set[str]) -> set[str]:
    """The hashes of the units the declared paths belong to."""
    keep: set[str] = set()
    inodes: set[tuple[int, int]] = set()
    under = 0
    targets = (target, target.resolve())
    for path in declared:
        rel = _rel_parts(targets, path)
        if rel is None:
            continue
        under += 1
        h = declared_hash(rel)
        if h:
            keep.add(h)
        try:
            st = os.stat(path)
        except OSError:
            continue
        inodes.add((st.st_dev, st.st_ino))
    if not under:
        raise Refusal(
            f"the artefact log names nothing under {target}, so an exact reap would "
            "delete every unit there. Collect with WZ_ARTIFACT_LOG during a FULL gate."
        )

    for prof in profile_dirs(target):
        for e in os.scandir(prof / "deps"):
            if e.is_file(follow_symlinks=False):
                st = e.stat(follow_symlinks=False)
                if (st.st_dev, st.st_ino) in inodes:
                    h = unit_hash(e.name)
                    if h:
                        keep.add(h)
    return keep


def doomed_in(prof: Path, keep: set[str]) -> list[Path]:
    """The unit entries of the profile directory `prof` whose hash is not kept."""
    doomed: list[Path] = []
    for sub, want_dir in (("deps", False), ("build", True), (".fingerprint", True)):
        d = prof / sub
        if not d.is_dir():
            continue
        for e in os.scandir(d):
            if e.is_dir(follow_symlinks=False) != want_dir:
                continue
            h = unit_hash(e.name)
            if h is not None and h not in keep:
                doomed.append(Path(e.path))
    return doomed


def plan(target: Path, declared: set[str]) -> list[Path]:
    """The files and directories of `target` that belong to no declared unit."""
    keep = keep_hashes(target, declared)
    return sorted(p for prof in profile_dirs(target) for p in doomed_in(prof, keep))


def evict_plan(profile: Path, executables: Iterable[str]) -> list[Path]:
    """The entries of the units whose executables are named: `deps/<name>-<h>`,
    every `deps/<name>-<h>.<ext>` beside it and `.fingerprint/<pkg>-<h>/`. An
    executable already gone still names its fingerprint, which goes too. Refuses,
    before choosing anything, a name that is no unit executable of `profile`."""
    if not ((profile / "deps").is_dir() and (profile / ".fingerprint").is_dir()):
        raise Refusal(f"{profile} is no cargo profile directory (no deps/ and .fingerprint/)")
    real = profile.resolve()
    names: dict[str, str] = {}
    for exe in sorted(executables):
        p = Path(exe)
        h = unit_hash(p.name)
        if (
            h is None
            or not p.name.endswith(f"-{h}")
            or p.parent.name != "deps"
            or p.parent.parent.resolve() != real
        ):
            raise Refusal(
                f"{exe} is no `deps/<name>-<16 hex>` executable of {profile}: the run lock "
                "held while it ran was not the lock of the directory it was built in"
            )
        names[h] = p.name
    if not names:
        return []
    doomed: list[Path] = []
    for e in os.scandir(profile / ".fingerprint"):
        if e.is_dir(follow_symlinks=False) and e.name.rsplit("-", 1)[-1] in names:
            doomed.append(Path(e.path))
    stems = set(names.values())
    for e in os.scandir(profile / "deps"):
        if not e.is_dir(follow_symlinks=False) and e.name.split(".", 1)[0] in stems:
            doomed.append(Path(e.path))
    return doomed


def _human(kb: int) -> str:
    size = float(kb)
    for unit in ("KiB", "MiB", "GiB"):
        if size < 1024 or unit == "GiB":
            return f"{size:.1f}{unit}"
        size /= 1024
    return f"{size:.1f}GiB"


def reap(
    target: Path,
    log: Path,
    tree_kb: int,
    max_share: int,
    apply: bool,
    out=sys.stdout,
) -> int:
    try:
        with log.open(encoding="utf-8", errors="replace") as fh:
            declared = {line.strip() for line in fh if line.strip()}
    except OSError as exc:
        print(f"sweep-target: FAIL — cannot read the artefact log {log}: {exc}", file=out)
        return 1
    try:
        doomed = plan(target, declared)
    except Refusal as why:
        print(f"sweep-target: FAIL — {why}", file=out)
        return 1
    kb = sum(_size(p) for p in doomed) // 1024
    share = kb * 100 // tree_kb if tree_kb > 0 else 100
    print(
        f"  exact mode: {len(declared)} declared path(s); would remove {len(doomed)} "
        f"unit file(s) or director(ies), {_human(kb)} — {share}% of the tree",
        file=out,
    )
    if share > max_share:
        print(
            f"sweep-target: REFUSING — {share}% is over the {max_share}% limit. An artefact "
            "log that covers only part of the gate condemns everything the rest of it "
            "built. Collect with WZ_ARTIFACT_LOG across a FULL run-ci run.",
            file=out,
        )
        return 1
    if not apply:
        print("  (dry run; pass --apply to remove)", file=out)
        return 0
    keep = keep_hashes(target, declared)
    removed, removed_kb = 0, 0
    for prof in profile_dirs(target):
        gone, gone_kb = remove_units(prof, lambda prof=prof: doomed_in(prof, keep), True, out)
        removed += len(gone)
        removed_kb += gone_kb
    print(
        f"sweep-target: exact reap removed {removed} entr(ies), {_human(removed_kb)}",
        file=out,
    )
    return 0


def evict(profile: Path, logs: list[Path], wait: bool, out=sys.stdout) -> int:
    """Evict the units the builds whose messages are in `logs` compiled."""
    built: set[str] = set()
    for log in logs:
        try:
            with log.open(encoding="utf-8", errors="replace") as fh:
                built |= artifact_filenames.built_executables(fh)
        except OSError as exc:
            print(f"artifact-reap: FAIL — cannot read the build messages {log}: {exc}", file=out)
            return 1
    if not built:
        return 0
    try:
        gone, kb = remove_units(profile, lambda: evict_plan(profile, built), wait, out)
    except Refusal as why:
        print(f"artifact-reap: FAIL — {why}", file=out)
        return 1
    except Busy as why:
        print(f"  eviction deferred: {why}", file=out)
        return EX_TEMPFAIL
    print(
        f"  evicted {len(built)} test unit(s) this run built: {len(gone)} entr(ies), "
        f"{_human(kb)}",
        file=out,
    )
    return 0


def _exit_status(code: int) -> int:
    return 128 - code if code < 0 else code


def run_tests(profile: Path, messages: Path, cargo_args: list[str]) -> int:
    """`cargo <cargo_args>` (a `cargo test`) in two steps under `run_hold`: the
    build alone, its messages appended to `messages` and its diagnostics rendered
    as usual, then the command itself, which finds every unit current and runs."""
    head = cargo_args[: cargo_args.index("--")] if "--" in cargo_args else list(cargo_args)
    if not head or head[0] != "test" or any(
        a == "--no-run" or a.startswith("--message-format") for a in head
    ):
        print(
            "artifact-reap: run-tests takes a `cargo test` command without --no-run or "
            "--message-format, which its build step adds",
            file=sys.stderr,
        )
        return 2
    build = ["cargo", *head, "--no-run", "--message-format=json-render-diagnostics"]
    try:
        with run_hold(profile):
            with messages.open("a", encoding="utf-8") as log:
                built = subprocess.run(build, stdout=log, check=False)
            if built.returncode != 0:
                return _exit_status(built.returncode)
            return _exit_status(subprocess.run(["cargo", *cargo_args], check=False).returncode)
    except FileNotFoundError as exc:
        print(f"artifact-reap: cannot run cargo: {exc}", file=sys.stderr)
        return 127


def selftest() -> int:
    failures = 0

    def expect(ok: bool, what: str) -> None:
        nonlocal failures
        if not ok:
            failures += 1
            print(f"artifact-reap selftest FAIL: {what}")

    a, b, c, d, e, f, x = (ch * 16 for ch in "abcdef1")

    with tempfile.TemporaryDirectory() as tmp:
        target = Path(tmp) / "t"
        dbg = target / "debug"
        cross = target / "thumbv7em-none-eabihf" / "debug"

        def touch(p: Path, size: int = 1024) -> Path:
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(b"x" * size)
            return p

        def build_tree() -> None:
            if target.exists():
                shutil.rmtree(target)
            touch(dbg / "deps" / f"libkeep-{a}.rlib")
            touch(dbg / "deps" / f"libkeep-{a}.rmeta")
            touch(dbg / "deps" / f"libgone-{b}.rlib", 64 * 1024)
            touch(dbg / "deps" / f"binx-{c}")
            touch(dbg / "deps" / f"binx-{c}.d")
            touch(dbg / "deps" / "libnohash.so")
            os.link(dbg / "deps" / f"binx-{c}", dbg / "binx")
            touch(dbg / "build" / f"keep-{d}" / "build-script-build")
            touch(dbg / "build" / f"keep-{e}" / "out" / "gen.rs")
            touch(dbg / "build" / f"gone-{f}" / "out" / "gen.rs")
            for h, name in ((a, "keep"), (c, "binx"), (d, "keep"), (e, "keep")):
                touch(dbg / ".fingerprint" / f"{name}-{h}" / "lib-keep")
            touch(dbg / ".fingerprint" / f"gone-{b}" / "lib-gone")
            touch(dbg / ".fingerprint" / f"gone-{f}" / "run-build-script")
            touch(cross / "deps" / f"libcross-{x}.rlib")
            touch(cross / ".fingerprint" / f"cross-{x}" / "lib-cross")
            touch(target / "run-ci-logs" / f"lane-{b}.log")

        # The log is written through the collector, as run-ci.sh writes it, so the
        # path from cargo's messages to the reap is graded end to end.
        def artifact(filenames: list[Path], executable: Path | None) -> str:
            return json.dumps(
                {
                    "reason": "compiler-artifact",
                    "filenames": [str(p) for p in filenames],
                    "executable": None if executable is None else str(executable),
                    "fresh": True,
                }
            )

        messages = [
            artifact([dbg / "deps" / f"libkeep-{a}.rlib"], None),
            artifact([dbg / "binx"], dbg / "binx"),
            artifact([dbg / "build" / f"keep-{d}" / "build-script-build"], None),
            json.dumps(
                {
                    "reason": "build-script-executed",
                    "out_dir": str(dbg / "build" / f"keep-{e}" / "out"),
                }
            ),
        ]
        declared, count = artifact_filenames.collect(messages)
        expect(count == 3, f"the collector read {count} artifact message(s), want 3")
        log = Path(tmp) / "artifact.log"
        log.write_text("".join(f"{p}\n" for p in sorted(declared)))

        build_tree()
        want = {
            dbg / "deps" / f"libgone-{b}.rlib",
            dbg / "build" / f"gone-{f}",
            dbg / ".fingerprint" / f"gone-{b}",
            dbg / ".fingerprint" / f"gone-{f}",
            cross / "deps" / f"libcross-{x}.rlib",
            cross / ".fingerprint" / f"cross-{x}",
        }
        got = set(plan(target, declared))
        expect(got == want, f"plan {sorted(map(str, got - want))} extra, "
               f"{sorted(map(str, want - got))} missing")
        expect(
            profile_dirs(target) == sorted([dbg, cross]),
            f"profile directories {profile_dirs(target)}",
        )

        try:
            plan(target, {"/elsewhere/debug/deps/libkeep-0000000000000000.rlib"})
            expect(False, "a log naming nothing under the target was planned")
        except Refusal:
            pass
        try:
            plan(target, set())
            expect(False, "an empty log was planned")
        except Refusal:
            pass

        with open(os.devnull, "w", encoding="utf-8") as sink:
            expect(
                reap(target, log, tree_kb=1, max_share=60, apply=True, out=sink) == 1,
                "a reap over the share limit was not refused",
            )
            expect(all(p.exists() for p in want), "a refused reap removed something")
            expect(
                reap(target, log, tree_kb=10**6, max_share=60, apply=False, out=sink) == 0,
                "a dry run failed",
            )
            expect(all(p.exists() for p in want), "a dry run removed something")
            expect(
                reap(target, Path(tmp) / "absent.log", 10**6, 60, True, out=sink) == 1,
                "an unreadable log was not refused",
            )
            expect(
                reap(target, log, tree_kb=10**6, max_share=60, apply=True, out=sink) == 0,
                "an applied reap failed",
            )
        expect(not any(p.exists() for p in want), "an applied reap left a doomed entry")
        kept = [
            dbg / "deps" / f"libkeep-{a}.rlib",
            dbg / "deps" / f"libkeep-{a}.rmeta",
            dbg / "deps" / f"binx-{c}",
            dbg / "deps" / f"binx-{c}.d",
            dbg / "deps" / "libnohash.so",
            dbg / "binx",
            dbg / "build" / f"keep-{d}",
            dbg / "build" / f"keep-{e}" / "out" / "gen.rs",
            dbg / ".fingerprint" / f"keep-{a}",
            dbg / ".fingerprint" / f"binx-{c}",
            dbg / ".fingerprint" / f"keep-{d}",
            dbg / ".fingerprint" / f"keep-{e}",
            target / "run-ci-logs" / f"lane-{b}.log",
        ]
        expect(all(p.exists() for p in kept), "an applied reap removed a declared unit")

    # The eviction of one runner's test units, on a profile holding: a unit the
    # run compiled (`p`), one it found current (`q`), one no message names (`r`),
    # one compiled whose executable is already gone (`s`), a library (`u`) and a
    # bin unit the build compiled for its integration tests (`v`), whose
    # executable cargo names by its uplifted link `<profile>/<name>`.
    p, q, r, s, u, v = (ch * 16 for ch in "234567")
    with tempfile.TemporaryDirectory() as tmp:
        prof = Path(tmp) / "t" / "debug"

        def put(path: Path) -> Path:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"x")
            return path

        units = {p: "it_p", q: "it_q", r: "other", s: "it_s"}
        for h, name in units.items():
            if h != s:
                put(prof / "deps" / f"{name}-{h}")
            put(prof / "deps" / f"{name}-{h}.d")
            put(prof / ".fingerprint" / f"pkg-{h}" / f"test-integration-test-{name}")
        put(prof / "deps" / f"libpkg-{u}.rlib")
        put(prof / ".fingerprint" / f"pkg-{u}" / "lib-pkg")
        put(prof / "deps" / f"demo-{v}")
        os.link(prof / "deps" / f"demo-{v}", prof / "demo")
        put(prof / ".fingerprint" / f"pkg-{v}" / "bin-demo")

        def message(
            executable: Path | None, fresh: bool, filenames=(), test: bool = True
        ) -> str:
            return json.dumps(
                {
                    "reason": "compiler-artifact",
                    "filenames": [str(f) for f in filenames],
                    "executable": None if executable is None else str(executable),
                    "profile": {"test": test},
                    "fresh": fresh,
                }
            )

        log = Path(tmp) / "leg.json"
        log.write_text(
            "\n".join(
                [
                    message(prof / "deps" / f"it_p-{p}", False),
                    message(prof / "deps" / f"it_q-{q}", True),
                    message(prof / "deps" / f"it_s-{s}", False),
                    message(None, False, [prof / "deps" / f"libpkg-{u}.rlib"], test=False),
                    message(prof / "demo", False, [prof / "demo"], test=False),
                ]
            )
            + "\n"
        )

        def entries() -> list[Path]:
            return sorted([*(prof / "deps").rglob("*"), *(prof / ".fingerprint").rglob("*")])

        everything = entries()

        def unchanged(what: str) -> None:
            expect(entries() == everything, f"{what} removed something")

        with open(os.devnull, "w", encoding="utf-8") as sink:
            with run_hold(prof):
                expect(
                    evict(prof, [log], wait=False, out=sink) == EX_TEMPFAIL,
                    "an eviction did not defer while a runner held the run lock",
                )
            unchanged("an eviction under a runner's hold")
            fd = _lock_file(prof, ".cargo-build-lock")
            try:
                fcntl.flock(fd, fcntl.LOCK_EX)
                expect(
                    evict(prof, [log], wait=False, out=sink) == EX_TEMPFAIL,
                    "an eviction did not defer while a cargo held the build lock",
                )
            finally:
                os.close(fd)
            unchanged("an eviction under a cargo's build lock")
            stray = Path(tmp) / "stray.json"
            stray.write_text(message(Path(tmp) / "x" / "debug" / "deps" / f"it_p-{p}", False))
            expect(
                evict(prof, [log, stray], wait=False, out=sink) == 1,
                "an executable of another directory was not refused",
            )
            unchanged("a refused eviction")
            expect(evict(prof, [log], wait=False, out=sink) == 0, "an eviction failed")

        for h, name in units.items():
            exe = (prof / "deps" / f"{name}-{h}").exists()
            key = (prof / ".fingerprint" / f"pkg-{h}").exists()
            expect(not (key and not exe), f"the executable of {name} went without its fingerprint")
            expect(not (exe and not key), f"the fingerprint of {name} went without its executable")
        expect(
            not any((prof / "deps" / f"it_p-{p}{x}").exists() for x in ("", ".d")),
            "a unit the run compiled kept a file",
        )
        expect(
            not (prof / ".fingerprint" / f"pkg-{s}").exists(),
            "a unit whose executable was gone kept its fingerprint",
        )
        for h, name in ((q, "it_q"), (r, "other")):
            expect(
                (prof / "deps" / f"{name}-{h}").exists()
                and (prof / "deps" / f"{name}-{h}.d").exists()
                and (prof / ".fingerprint" / f"pkg-{h}").exists(),
                f"the unit of {name}, which the run did not compile, was evicted",
            )
        expect(
            (prof / "deps" / f"libpkg-{u}.rlib").exists()
            and (prof / ".fingerprint" / f"pkg-{u}").exists(),
            "a library unit was evicted",
        )
        expect(
            (prof / "demo").exists()
            and (prof / "deps" / f"demo-{v}").exists()
            and (prof / ".fingerprint" / f"pkg-{v}").exists(),
            "a bin unit the build compiled for its tests was evicted",
        )

    if failures:
        return 1
    print("artifact-reap selftest: ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv[:1] == ["evict"]:
        ev = argparse.ArgumentParser(
            prog="artifact_reap.py evict",
            description="evict the test units the builds of the message files compiled",
        )
        ev.add_argument("--profile", required=True, type=Path)
        ev.add_argument("--wait", action="store_true", help="wait for the locks, not defer")
        ev.add_argument("messages", nargs="+", type=Path)
        eargs = ev.parse_args(argv[1:])
        return evict(eargs.profile, eargs.messages, eargs.wait)
    if argv[:1] == ["run-tests"]:
        if "--" not in argv:
            print(
                "usage: artifact_reap.py run-tests --profile DIR --messages FILE -- test ...",
                file=sys.stderr,
            )
            return 2
        cut = argv.index("--")
        rt = argparse.ArgumentParser(
            prog="artifact_reap.py run-tests",
            description="build and run a cargo test under the run lock, keeping its messages",
        )
        rt.add_argument("--profile", required=True, type=Path)
        rt.add_argument("--messages", required=True, type=Path)
        rargs = rt.parse_args(argv[1:cut])
        return run_tests(rargs.profile, rargs.messages, argv[cut + 1 :])
    ap = argparse.ArgumentParser(description="the exact reap of sweep-target.sh")
    ap.add_argument("--target", required=True, type=Path)
    ap.add_argument("--log", required=True, type=Path)
    ap.add_argument("--tree-kb", required=True, type=int)
    ap.add_argument("--max-share", required=True, type=int)
    ap.add_argument("--apply", action="store_true")
    args = ap.parse_args(argv)
    return reap(args.target, args.log, args.tree_kb, args.max_share, args.apply)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
