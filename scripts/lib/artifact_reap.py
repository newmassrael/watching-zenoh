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

Every name cargo gives one unit's files in a profile directory carries the
unit's 16-hex hash, and every path cargo's messages name carries it too. Where
in the path it stands is cargo's layout, which has changed once already:

* cargo 1.97: `deps/libfoo-<h>.rlib`, `deps/foo-<h>.d`, `build/<pkg>-<h>/`,
  `.fingerprint/<pkg>-<h>/`, a unit spread over three directories;
* cargo 1.100: `build/<pkg>/<h>/{out,fingerprint,run}`, a unit one directory.

So no directory name is read here. A unit's ENTRY is the outermost path below
the profile whose last component carries a hash (`unit_entries`), the keep-set
is a set of hashes read from the declared paths, and an entry is kept when its
hash is in it. What the running cargo does is not taken from this paragraph
either: `--check` builds a package with it and asks its own messages.

Three places a declared path does not show its unit's hash directly, each
answered rather than assumed:

* An UPLIFTED output (`<profile>/foo`, `<profile>/libfoo.rlib`) is what cargo
  declares for a root unit, and it is a hard link of a file of the unit's.
  Matching the declared files' inodes against the entries' recovers `<h>`.
  Where the link was a copy instead (a file system without hard links), or a
  later build of other features put its own program under the same name, the
  unit is not recovered, is reaped, and is rebuilt: the cost of that miss is a
  build.
* A build script's RUN is declared only by its `out_dir`, which
  `artifact_filenames.py` reads from the `build-script-executed` message.
* A name with no hash (`deps/libfoo.so` of a cdylib in the older layout) is
  never reaped: this cannot say which unit owns it.

## What is reaped

In every profile directory under the target (`debug`, `release`,
`<triple>/<profile>`, recognised by the lock files cargo holds it by), the
entries whose hash is not kept. Every lookup is a set lookup, so the cost is
linear in the files plus the declared paths, not their product.

## Refusals

* a log that names nothing under the target: an exact reap from it would
  condemn the whole tree;
* declared paths under the target that name no unit at all, and a target in which
  no profile directory or no unit entry is found: the layout is one this cannot
  read, and a reap that removed nothing would say the tree was in order;
* a reap larger than the share of the tree the caller allows: an artefact log
  that covers only part of a gate condemns everything the rest of it built.

## Eviction: the test units one runner built (`evict`, `run-tests`)

A runner of many feature sets (`nondefault-tests-gate.sh`) links a test
executable per test target and feature set, each the whole dependency tree, so
it gives back what it linked once it has run it. It evicts a UNIT, never a
file: every entry of the hash the executable's path carries, the hash being the
unit id cargo writes in each (`Metadata::unit_id`). And it evicts only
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

A removal first MOVES each entry out of cargo's sight, into `.wz-reaped` of the
same directory, and deletes it there. A unit that is one directory holds its
fingerprint beside its outputs, and a deletion cut short inside it could leave
the fingerprint of outputs that are gone; a move is whole or not made. What a
run cut short left there goes with the next removal.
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

#: A per-unit name: `<16 hex>`, alone or after a stem, with an optional extension.
HASH_RE = re.compile(r"(?:^|-)([0-9a-f]{16})(?:\.|$)")
#: How deep below a profile a unit's entry lies at most (`build/<pkg>/<h>`).
ENTRY_DEPTH = 3
#: The lock files cargo takes in a profile directory, in the order `Layout::new` takes them
#: (cargo's `core/compiler/layout.rs`, the cargo of the pinned 1.97.0): the build directory's,
#: exclusive; the one an older cargo takes exclusive and this one shared; the artifact
#: directory's, exclusive. Holding the three exclusive excludes every cargo building there. A
#: directory cargo built in holds one of them, whatever its layout.
CARGO_LOCKS = (".cargo-build-lock", ".cargo-lock", ".cargo-artifact-lock")
#: Held shared by `run-tests` from its build to its last test, exclusive by a removal.
RUN_LOCK = ".wz-test-run-lock"
#: Where a removal moves what it deletes, in the same profile directory.
REAPED_DIR = ".wz-reaped"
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
    """The unit hash a path shows, `rel` its components: the outermost one that
    carries any, as `unit_entries` finds the entry."""
    return next((h for h in map(unit_hash, rel) if h), None)


def is_profile(d: Path) -> bool:
    """Whether cargo holds `d` as a profile directory: it has one of its locks there."""
    return any((d / name).is_file() for name in CARGO_LOCKS)


def profile_dirs(target: Path) -> list[Path]:
    """Every profile directory up to two levels below `target`."""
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
                if is_profile(p):
                    found.append(p)
                else:
                    nxt.append(p)
        level = nxt
    return sorted(found)


def unit_entries(profile: Path) -> Iterator[tuple[str, Path]]:
    """The files and directories of `profile` that belong to one unit each, with its
    hash: the outermost whose name carries one, at most `ENTRY_DEPTH` deep."""
    level = [profile]
    for _ in range(ENTRY_DEPTH):
        nxt: list[Path] = []
        for d in level:
            try:
                entries = list(os.scandir(d))
            except OSError:
                continue
            for e in entries:
                h = unit_hash(e.name)
                if h:
                    yield h, Path(e.path)
                elif e.is_dir(follow_symlinks=False) and e.name != REAPED_DIR:
                    nxt.append(Path(e.path))
        level = nxt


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


def remove_units(
    profile: Path,
    select: Callable[[], list[Path]],
    wait: bool,
    out=sys.stdout,
) -> tuple[list[Path], int]:
    """Remove from `profile` the unit entries `select` names, read under `exclusive`
    so the directory cannot change between the choice and the removal. Each is
    moved to `REAPED_DIR` whole before anything of it is deleted, and where a
    unit's fingerprint is an entry of its own (`.fingerprint/`) it goes first: a
    removal cut short leaves outputs that cargo builds again, never a fingerprint
    whose unit is gone. Returns the entries and their KiB."""
    if not is_profile(profile):
        raise Refusal(f"{profile} is no cargo profile directory (none of {', '.join(CARGO_LOCKS)})")
    with exclusive(profile, wait, out):
        doomed = sorted(select(), key=lambda p: (p.parent.name != ".fingerprint", str(p)))
        kb = sum(_size(p) for p in doomed) // 1024
        trash = profile / REAPED_DIR
        shutil.rmtree(trash, ignore_errors=True)
        if doomed:
            trash.mkdir()
        for n, p in enumerate(doomed):
            os.rename(p, trash / str(n))
            # The directory of a package whose last unit went; one that holds another stays.
            if p.parent.parent not in (profile, profile.parent):
                with contextlib.suppress(OSError):
                    p.parent.rmdir()
        shutil.rmtree(trash, ignore_errors=True)
    return doomed, kb


def keep_hashes(target: Path, declared: set[str]) -> set[str]:
    """The hashes of the units the declared paths belong to."""
    keep: set[str] = set()
    uplifted: set[tuple[int, int]] = set()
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
            continue
        try:
            st = os.stat(path)
        except OSError:
            continue
        uplifted.add((st.st_dev, st.st_ino))
    if not under:
        raise Refusal(
            f"the artefact log names nothing under {target}, so an exact reap would "
            "delete every unit there. Collect with WZ_ARTIFACT_LOG during a FULL gate."
        )
    if uplifted:
        for prof in profile_dirs(target):
            for h, entry in unit_entries(prof):
                if h not in keep and not uplifted.isdisjoint(_inodes(entry)):
                    keep.add(h)
    if not keep:
        raise Refusal(
            f"none of the {under} path(s) the artefact log names under {target} shows a unit: "
            "no component carries cargo's 16-hex hash, and none is a link of a file that does"
        )
    return keep


def _inodes(entry: Path) -> Iterator[tuple[int, int]]:
    """The inodes of the files of a unit's entry."""
    if entry.is_dir() and not entry.is_symlink():
        paths = (os.path.join(base, f) for base, _dirs, files in os.walk(entry) for f in files)
    else:
        paths = iter((str(entry),))
    for path in paths:
        try:
            st = os.lstat(path)
        except OSError:
            continue
        yield st.st_dev, st.st_ino


def doomed_in(prof: Path, keep: set[str]) -> list[Path]:
    """The unit entries of the profile directory `prof` whose hash is not kept."""
    return [entry for h, entry in unit_entries(prof) if h not in keep]


def plan(target: Path, declared: set[str]) -> list[Path]:
    """The unit entries of `target` that belong to no declared unit. Refuses a target in
    which it finds no unit at all: cargo declared some, so the layout is not one it reads."""
    keep = keep_hashes(target, declared)
    profiles = profile_dirs(target)
    entries = [(h, entry) for prof in profiles for h, entry in unit_entries(prof)]
    if not entries:
        raise Refusal(
            f"no unit is found in the {len(profiles)} profile director(ies) of {target}, "
            "which the artefact log declares units of"
        )
    return sorted(entry for h, entry in entries if h not in keep)


def evict_plan(profile: Path, executables: Iterable[str]) -> list[Path]:
    """The entries of the units whose executables are named, each by the hash its path
    carries. An executable already gone still names its unit, what is left of which goes.
    Refuses, before choosing anything, a name that is no unit's of `profile`, and a
    unit whose executable is there and which no entry of `profile` is."""
    roots = (profile, profile.resolve())
    named: dict[str, str] = {}
    for exe in sorted(executables):
        rel = _rel_parts(roots, exe) or _rel_parts(roots, str(Path(exe).resolve()))
        h = declared_hash(rel) if rel else None
        if h is None:
            raise Refusal(
                f"{exe} is no unit's executable of {profile} (no component below it carries "
                "cargo's 16-hex hash): the run lock held while it ran was not the lock of "
                "the directory it was built in"
            )
        named[h] = exe
    found: dict[str, list[Path]] = {}
    for h, entry in unit_entries(profile):
        if h in named:
            found.setdefault(h, []).append(entry)
    for h, exe in named.items():
        if h not in found and os.path.lexists(exe):
            raise Refusal(f"{exe} lies in no unit entry of {profile} within {ENTRY_DEPTH} levels")
    return [entry for entries in found.values() for entry in entries]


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
    # Read before the first entry goes: an uplifted output names its unit by a link to it.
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


def selftest_unit_directories(expect: Callable[[bool, str], None]) -> None:
    """The reap and the eviction over a profile whose units are one directory each
    (`build/<pkg>/<h>/`): a library (`a`), a library of another build (`b`), a test the
    run compiled (`c`), one it found current (`d`) and the program, named by its uplifted
    link (`e`)."""
    a, b, c, d, e = (ch * 16 for ch in "abcde")
    with tempfile.TemporaryDirectory() as tmp:
        target = Path(tmp) / "t"
        prof = target / "debug"

        def put(path: Path) -> Path:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"x" * 4096)
            return path

        def unit(pkg: str, h: str, output: str) -> Path:
            put(prof / "build" / pkg / h / "fingerprint" / "key")
            return put(prof / "build" / pkg / h / "out" / output)

        put(prof / ".cargo-build-lock")
        lib = unit("pkg", a, f"libpkg-{a}.rlib")
        unit("other", b, f"libother-{b}.rlib")
        ran = unit("pkg", c, f"it-{c}")
        current = unit("pkg", d, f"it-{d}")
        program = unit("pkg", e, "demo")
        os.link(program, prof / "demo")
        every = {h: prof / "build" / pkg / h
                 for pkg, h in (("pkg", a), ("other", b), ("pkg", c), ("pkg", d), ("pkg", e))}
        expect(dict(unit_entries(prof)) == every, f"unit entries {dict(unit_entries(prof))}")

        declared = {str(p) for p in (lib, ran, current, prof / "demo")}
        expect(plan(target, declared) == [every[b]],
               f"plan of unit directories {plan(target, declared)}")
        for paths, what in (
            ({str(prof / "nothing")}, "declared paths that show no unit"),
            ({str(Path(tmp) / "t" / "debug" / f"x-{a}")}, "a target with no unit"),
        ):
            if what == "a target with no unit":
                shutil.move(prof / "build", Path(tmp) / "aside")
            try:
                plan(target, paths)
                expect(False, f"{what} were planned")
            except Refusal:
                pass
        shutil.move(Path(tmp) / "aside", prof / "build")

        def built(exe: Path, fresh: bool) -> str:
            return json.dumps({"reason": "compiler-artifact", "executable": str(exe),
                               "filenames": [], "profile": {"test": True}, "fresh": fresh})

        log = Path(tmp) / "leg.json"
        log.write_text(built(ran, False) + "\n" + built(current, True) + "\n")
        with open(os.devnull, "w", encoding="utf-8") as sink:
            # What a removal cut short left, which no walk takes for a unit.
            put(prof / REAPED_DIR / c / "out" / "left")
            expect(evict(prof, [log], wait=False, out=sink) == 0, "an eviction failed")
            expect(not (prof / REAPED_DIR).exists(), "an eviction left what it moved")
            expect({h for h, _ in unit_entries(prof)} == {a, b, d, e},
                   "the unit directory of the run's test is not the one evicted")
            names = Path(tmp) / "artifact.log"
            names.write_text("".join(f"{p}\n" for p in sorted(declared)))
            expect(reap(target, names, 10**6, 60, True, out=sink) == 0, "a reap failed")
            bare = Path(tmp) / "t" / "bare"
            put(bare / "build" / "pkg" / c / "out" / f"it-{c}")
            log.write_text(built(bare / "build" / "pkg" / c / "out" / f"it-{c}", False) + "\n")
            expect(evict(bare, [log], wait=False, out=sink) == 1,
                   "a directory cargo holds no lock in was not refused")
            expect(not any((bare / n).exists() for n in (RUN_LOCK, *CARGO_LOCKS)),
                   "a refused eviction made a lock")
        expect({h for h, _ in unit_entries(prof)} == {a, d, e}, "a reap took a declared unit")
        expect(not (prof / "build" / "other").exists(), "a package's empty directory was left")
        expect((prof / "demo").exists(), "an uplifted program went")


#: The package `check` builds: a library, a program, a build script and an integration test.
PROBE = {
    "Cargo.toml": '[package]\nname = "reap-probe"\nversion = "0.0.0"\nedition = "2021"\n'
                  '[features]\nmore = []\n[workspace]\n',
    "build.rs": 'fn main() { println!("cargo::rerun-if-changed=build.rs"); }\n',
    "src/lib.rs": 'pub fn one() -> u8 { 1 }\n#[test]\nfn is_one() { assert_eq!(one(), 1); }\n',
    "src/main.rs": 'fn main() { println!("{}", reap_probe::one()); }\n',
    "tests/it.rs": '#[test]\nfn one() { assert_eq!(reap_probe::one(), 1); }\n',
}


def check() -> int:
    """Build `PROBE` with the cargo of this tree, under two feature sets, and hold what this
    module does to that cargo's own words: what one build declared covers every file it
    wrote, what its build script printed is found, a reap that keeps the second build leaves
    it current and takes the first, and an eviction takes the tests a build compiled and
    nothing else."""
    import shape_runner  # the other reader of a layout cargo's messages do not name

    root = Path(__file__).resolve().parents[2]
    env = {k: v for k, v in os.environ.items()
           if k not in ("CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_BUILD_DIR",
                        "CARGO_BUILD_TARGET", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER")}
    wrong: list[str] = []
    with tempfile.TemporaryDirectory() as tmp:
        package, target = Path(tmp) / "package", Path(tmp) / "target"
        for name, text in PROBE.items():
            (package / name).parent.mkdir(parents=True, exist_ok=True)
            (package / name).write_text(text)

        def build(*features: str) -> Path:
            """One build of the tests: the file of its messages."""
            log = Path(tmp) / f"messages-{len(list(Path(tmp).iterdir()))}.json"
            with log.open("w", encoding="utf-8") as out:
                subprocess.run(
                    ["cargo", "test", "--no-run", "--offline", "--message-format=json", "--quiet",
                     "--manifest-path", str(package / "Cargo.toml"), "--target-dir", str(target),
                     *features],
                    cwd=root, env=env, stdout=out, check=True)
            return log

        def read(log: Path) -> list[dict]:
            with log.open(encoding="utf-8") as fh:
                return [m for m in artifact_filenames.messages_of(fh)
                        if m.get("reason") == "compiler-artifact"]

        def declared(log: Path) -> set[str]:
            with log.open(encoding="utf-8") as fh:
                return artifact_filenames.collect(fh)[0]

        def read_text(path: str) -> str | None:
            try:
                return Path(path).read_text(encoding="utf-8")
            except OSError:
                return None

        def made(log: Path) -> set[tuple[str, bool]]:
            """What a build compiled itself: each target's name, and whether for a test."""
            return {(m["target"]["name"], bool(m["profile"]["test"]))
                    for m in read(log) if not m["fresh"]}

        tests = {("reap_probe", True), ("reap-probe", True), ("it", True)}
        try:
            first = build()
            profiles = profile_dirs(target)
            if len(profiles) != 1:
                raise Refusal(f"cargo made one profile directory and {profiles} are found")
            prof = profiles[0]
            # A unit may be a directory with no file in it, which no message declares.
            if left := [p for p in plan(target, declared(first)) if any(_inodes(p))]:
                wrong.append(f"a reap of the one build there is would remove {left}")
            said = shape_runner.reads_of(first.read_text(encoding="utf-8"), read_text)
            if str(package / "build.rs") not in said.paths:
                wrong.append(f"what the build script printed is not read: {said.unread}")
            keep = declared(build("--features", "more"))
            units = {h for h, _ in unit_entries(prof)}
            names = Path(tmp) / "artifact.log"
            names.write_text("".join(f"{p}\n" for p in sorted(keep)))
            if reap(target, names, 10**9, 100, True, out=sys.stderr) != 0:
                wrong.append("the reap of the first build was refused")
            if again := made(build("--features", "more")):
                wrong.append(f"the reap of the first build took of the second's: {sorted(again)}")
            rebuilt = build()
            if not tests < made(rebuilt):
                wrong.append(f"the reap left of the first build all but {sorted(made(rebuilt))}")
            if {h for h, _ in unit_entries(prof)} != units:
                wrong.append("the first build's units did not come back as they were")
            if evict(prof, [rebuilt], wait=True, out=sys.stderr) != 0:
                wrong.append("the eviction of the first build's tests was refused")
            if (after := made(build())) != tests:
                wrong.append(f"the eviction took {sorted(after)}, want {sorted(tests)}")
            shown = sorted(str(entry.relative_to(prof)) for _, entry in unit_entries(prof))[0]
        except (Refusal, subprocess.CalledProcessError, FileNotFoundError) as why:
            wrong.append(str(why))
    for what in wrong:
        print(f"artifact-reap: FAIL — {what}")
    if not wrong:
        print(f"artifact-reap: ok, {len(units)} unit(s) of this cargo's layout, as {shown}")
    return 1 if wrong else 0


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
            for prof in (dbg, cross):
                touch(prof / ".cargo-lock", 0)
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

        put(prof / ".cargo-lock")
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

    selftest_unit_directories(expect)
    if failures:
        return 1
    print("artifact-reap selftest: ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check()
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
