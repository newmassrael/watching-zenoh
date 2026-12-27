#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the patches carried over the pinned Zephyr tree, and the tree they make.

The Zephyr tree the lanes build with is a commit of Zephyr's own repository, the pin `ZEPHYR_REF` of
deploy/zephyr.pin, provisioned once per host (scripts/provision-zephyr.sh) and shared by every
lane and every measurement there, so it stays the pin and nothing commits on it. A defect of that tree
that a measurement meets is fixed in Zephyr's source, not beside it: deploy/zephyr-patches/ holds the
fixes as `git format-patch` mails numbered in the order they apply. A copy of a fixed file kept beside
the tree would part from the pin at its next move; a patch says, by its trailers, which revision it was
written against and where upstream stands, so a move of the pin is a decision about each patch.

The pin with the queue is a tree of its own, built beside the shared one and named by the queue's
digest (the pin and the bytes of every patch): `--materialize` clones the shared checkout with
`git clone --shared`, which only reads it, checks the pin out and commits each patch with `git am`,
under a fixed committer and the pin's own date, so the same queue gives the same commits on every
host. A command that builds Zephyr chooses one of the two trees and records which
(`--describe`): the pin as provisioned, or the pin with the queue.

Each patch's message carries two trailers, and its body says why:

    Applies-to: <the 40-hex revision of the pin it was written against>
    Upstream: <where the fix stands upstream: the upstream commit it is a copy of, or that upstream's
              main does not have it, and as of which of its commits that was read>

    zephyr_patch_queue.py --check            the queue and its trailers against the pin; exit 0 whole
    zephyr_patch_queue.py --selftest         the readers and the tree operations, on repositories of
                                             its own in a temporary directory
    zephyr_patch_queue.py --digest           the queue's digest
    zephyr_patch_queue.py --tree DIR         exit 0 when the checkout DIR is the pin with the queue's
                                             patches committed on it, in order, 1 when not
    zephyr_patch_queue.py --describe DIR     one line: what DIR is against the pin and the queue
    zephyr_patch_queue.py --materialize SRC HOME
                                             print the path of the pin with the queue, HOME/<pin>-<digest>-<layout>/
                                             zephyr, built from the checkout SRC when it is not there;
                                             SRC is read and never moved
    zephyr_patch_queue.py --prune HOME       remove the entries under HOME of another layout

Patches and commits are compared by `git patch-id --stable`, which reads the change and not the message
or the dates. Exit 2 is an input this cannot read (no pin, two pins, a broken queue, a usage error).
"""

from __future__ import annotations

import hashlib
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
QUEUE = ROOT / "deploy" / "zephyr-patches"
PINS = ROOT / "deploy" / "zephyr.pin"
PROVISION = ROOT / "scripts" / "provision-zephyr.sh"
PATCH_NAME = re.compile(r"^(\d{4})-[A-Za-z0-9._-]+\.patch$")
APPLIES_TO = "Applies-to"
UPSTREAM = "Upstream"
#: The committer of the queue's commits; with the pin's date it makes the commits the same everywhere.
COMMITTER = ("wz zephyr patch queue", "zephyr-patch-queue@localhost")
#: The form of an entry --materialize makes, the last part of its name: a change of what an entry holds
#: is a new layout, so an entry of an earlier one is never read as this one; `--prune` removes those.
#: w1: a west workspace (`.west/config`, the patched tree, a link to each other project).
LAYOUT = "w1"
ENTRY_NAME = re.compile(r"^[0-9a-f]{12}-[0-9a-f]{16}(?:-(wd+))?$")
USAGE = ("usage: zephyr_patch_queue.py --check | --selftest | --digest | --tree DIR | --describe DIR | "
         "--materialize SRC HOME | --prune HOME")


class QueueError(Exception):
    """An input this cannot read: the message says which."""


def pin_of(pins: str) -> str:
    """The Zephyr revision the pin file states, in the one `ZEPHYR_REF=` line it has."""
    values = re.findall(r"^ZEPHYR_REF=(.*)$", pins, re.M)
    if len(values) != 1 or not re.fullmatch(r"[0-9a-f]{40}", values[0]):
        raise QueueError(f"the pin file states no one ZEPHYR_REF of 40 hex digits: {' '.join(values) or 'none'}")
    return values[0]


def patches_of(queue: pathlib.Path) -> list[pathlib.Path]:
    if not queue.is_dir():
        return []
    return sorted(path for path in queue.iterdir() if path.suffix == ".patch")


def digest_of(ref: str, files: list[pathlib.Path]) -> str:
    """The queue's name: the pin and every patch's name and bytes, in order."""
    hasher = hashlib.sha256(ref.encode("ascii"))
    for path in files:
        hasher.update(b"\0" + path.name.encode("utf-8") + b"\0" + path.read_bytes())
    return hasher.hexdigest()[:16]


def trailers_of(patch: str) -> dict[str, str]:
    """The trailers of a patch's message: its lines before the `---` that opens the diff's summary."""
    head = patch.split("\n---\n", 1)[0]
    found = {}
    for line in head.splitlines():
        match = re.match(rf"^({APPLIES_TO}|{UPSTREAM}):\s*(.+?)\s*$", line)
        if match:
            found[match.group(1)] = match.group(2)
    return found


def queue_problems(queue: pathlib.Path, ref: str) -> list[str]:
    """What keeps the queue from being applied to the pin `ref` as it stands."""
    problems = []
    for number, path in enumerate(patches_of(queue), 1):
        name = PATCH_NAME.match(path.name)
        if name is None:
            problems.append(f"{path.name}: not named <four digits>-<subject>.patch")
        elif int(name.group(1)) != number:
            problems.append(f"{path.name}: numbered {name.group(1)}, the patch number {number} of the queue")
        text = path.read_text(encoding="utf-8", errors="replace")
        if not text.startswith("From ") or "\nSubject: " not in text:
            problems.append(f"{path.name}: not a git format-patch mail")
        trailers = trailers_of(text)
        if trailers.get(APPLIES_TO) != ref:
            problems.append(f"{path.name}: written against {trailers.get(APPLIES_TO) or 'no stated revision'}, "
                            f"the pin is {ref}: write it again on the pin, or drop it if the pin has the fix")
        if not trailers.get(UPSTREAM):
            problems.append(f"{path.name}: says nothing of where the fix stands upstream ({UPSTREAM}:)")
    return problems


def git(tree: pathlib.Path, *args: str, stdin: str | None = None,
        env: dict[str, str] | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(["git", "-C", str(tree), *args], input=stdin, capture_output=True, text=True,
                          check=False, env=None if env is None else {**os.environ, **env})


def patch_id(tree: pathlib.Path, diff: str) -> str | None:
    found = git(tree, "patch-id", "--stable", stdin=diff).stdout.split()
    return found[0] if found else None


def dirty(tree: pathlib.Path) -> bool:
    return bool(git(tree, "status", "--porcelain", "--untracked-files=no").stdout.strip())


def state_of(tree: pathlib.Path, ref: str, files: list[pathlib.Path]) -> tuple[bool, str]:
    """Whether `tree` is the pin with the queue committed on it, in order and nothing else, and why."""
    head = git(tree, "rev-parse", "HEAD")
    if head.returncode != 0:
        return False, f"{tree} is not a git checkout"
    if git(tree, "merge-base", "--is-ancestor", ref, "HEAD").returncode != 0:
        return False, f"at {head.stdout.strip()[:12]}, which is not the pin {ref[:12]} or a commit over it"
    commits = git(tree, "rev-list", "--reverse", f"{ref}..HEAD").stdout.split()
    want = [patch_id(tree, path.read_text(encoding="utf-8", errors="replace")) for path in files]
    have = [patch_id(tree, git(tree, "show", "--format=", "--no-color", sha).stdout) for sha in commits]
    if have != want:
        if not commits:
            return False, f"the pin {ref[:12]} without the queue's {len(files)} patch(es)"
        return False, (f"{len(commits)} commit(s) over the pin {ref[:12]} that are not the queue's "
                       f"{len(files)} patch(es) in order")
    if dirty(tree):
        return False, f"the pin {ref[:12]} with the queue's {len(files)} patch(es) and changes not committed"
    return True, f"the pin {ref[:12]} with the queue's {len(files)} patch(es)"


def build_tree(src: pathlib.Path, dest: pathlib.Path, ref: str, files: list[pathlib.Path]) -> None:
    """Clone `src` into the new directory `dest` by reference, check the pin out and commit the queue."""
    cloned = subprocess.run(["git", "clone", "--quiet", "--shared", "--no-checkout", str(src), str(dest)],
                            capture_output=True, text=True, check=False)
    if cloned.returncode != 0:
        raise QueueError(f"cannot clone {src}: {cloned.stderr.strip()}")
    moved = git(dest, "checkout", "--quiet", "--detach", ref)
    if moved.returncode != 0:
        raise QueueError(f"the checkout {src} cannot give the pin {ref[:12]}: {moved.stderr.strip()}")
    if files:
        # Git's own spelling of a date and the variables it reads a committer from first: a
        # committer the environment or the user's configuration names does not stand in for it.
        date = git(dest, "show", "-s", "--format=%cd", "--date=raw", ref).stdout.strip()
        applied = git(dest, "am", "--quiet", "--keep-cr", *[str(path) for path in files],
                      env={"GIT_COMMITTER_NAME": COMMITTER[0], "GIT_COMMITTER_EMAIL": COMMITTER[1],
                           "GIT_COMMITTER_DATE": f"@{date}"})
        if applied.returncode != 0:
            said = " ".join(part for part in (applied.stdout.strip(), applied.stderr.strip()) if part)
            raise QueueError(f"the queue does not apply on the pin {ref[:12]}: {said}")


def workspace_of(tree: pathlib.Path) -> pathlib.Path | None:
    """The west workspace `tree` is in: the nearest of it and its parents that holds `.west`, as west
    finds it."""
    for place in (tree, *tree.parents):
        if (place / ".west").is_dir():
            return place
    return None


def materialize(src: pathlib.Path, home: pathlib.Path, ref: str, files: list[pathlib.Path]) -> pathlib.Path:
    """The pin with the queue under `home`, named by the queue's digest; built from `src` when absent.

    Zephyr's build finds its workspace from the tree (west's `west_topdir`, falling back on
    ZEPHYR_BASE), so the entry is a west workspace like the one `src` is in: its `.west/config`, the
    patched tree at `src`'s place in it, and every other project of the shared workspace by a link to
    it. A checkout in no workspace is refused: a tree built from it would build with no modules.
    The entry is built in a directory of its own and renamed into place, so a reader sees a whole
    entry or none, and two builds at once leave the first one's. An entry that is not what its name
    says is refused, not rebuilt: something changed it."""
    src = src.resolve()
    top = workspace_of(src)
    if top is None:
        raise QueueError(f"{src} is in no west workspace (no .west in it or above it), so a tree built "
                         "from it would find no modules")
    place = src.relative_to(top)
    if not place.parts:
        raise QueueError(f"{src} is the workspace {top} itself, not its zephyr project")
    entry = home / f"{ref[:12]}-{digest_of(ref, files)}-{LAYOUT}"
    tree = entry / place
    if not entry.exists():
        home.mkdir(parents=True, exist_ok=True)
        scratch = pathlib.Path(tempfile.mkdtemp(prefix=f".{entry.name}.", dir=home))
        try:
            (scratch / ".west").mkdir()
            shutil.copyfile(top / ".west" / "config", scratch / ".west" / "config")
            for project in sorted(top.iterdir()):
                if not project.name.startswith(".") and project.name != place.parts[0]:
                    (scratch / project.name).symlink_to(project.resolve())
            (scratch / place).parent.mkdir(parents=True, exist_ok=True)
            build_tree(src, scratch / place, ref, files)
            try:
                scratch.rename(entry)
            except OSError:
                if not entry.exists():
                    raise
        finally:
            if scratch.exists():
                shutil.rmtree(scratch)
    whole, why = state_of(tree, ref, files)
    if not whole or workspace_of(tree) != entry:
        why = why if not whole else f"not in the west workspace {entry}"
        raise QueueError(f"{tree} is named for the queue but is {why}; remove {entry} to build it again")
    return tree


def prune(home: pathlib.Path) -> list[pathlib.Path]:
    """Remove the entries under `home` of a layout other than this one's, which no command reads, and
    say which. An entry of this layout, of any pin or queue, and a build under way (a hidden
    directory) are left."""
    removed = []
    for entry in sorted(home.iterdir()) if home.is_dir() else []:
        name = ENTRY_NAME.match(entry.name)
        if name is not None and name.group(1) != LAYOUT and entry.is_dir() and not entry.is_symlink():
            shutil.rmtree(entry)
            removed.append(entry)
    return removed


# -- selftest -----------------------------------------------------------------------------------------------

def selftest() -> int:
    failures = []

    def expect(what: str, ok: bool, got: object = None) -> None:
        if not ok:
            failures.append(what if got is None else f"{what}: got {got!r}")

    def raises(call) -> bool:
        try:
            call()
        except QueueError:
            return True
        return False

    sha = "0123456789abcdef0123456789abcdef01234567"
    other = "fedcba9876543210fedcba9876543210fedcba98"
    expect("the pin is the file's one ZEPHYR_REF", pin_of(f"# ZEPHYR_REF={other}\nZEPHYR_REF={sha}\nZEPHYR_SDK_VERSION=1\n") == sha)
    expect("two pins are refused", raises(lambda: pin_of(f"ZEPHYR_REF={sha}\nZEPHYR_REF={other}\n")))
    expect("no pin is refused", raises(lambda: pin_of("ZEPHYR_SDK_VERSION=1.0.1\n")))
    expect("a pin that is no revision is refused", raises(lambda: pin_of("ZEPHYR_REF=main\n")))

    # Red if the script that provisions a host reads its pins from anything but the pin file: bx makes its tools anew when a
    # file it reads moves, and the workflow moves several times a day. Its steps are printed and none is taken.
    with tempfile.TemporaryDirectory() as scratch:
        laid = pathlib.Path(scratch) / "tree"
        (laid / "scripts").mkdir(parents=True)
        pins_dir = laid / "deploy"
        pins_dir.mkdir()
        shutil.copy(PROVISION, laid / "scripts")

        def provision(pins: str) -> subprocess.CompletedProcess[str]:
            (pins_dir / PINS.name).write_text(pins, encoding="utf-8")
            return subprocess.run(["bash", str(laid / "scripts" / PROVISION.name), "--sdk", "--dry-run"], capture_output=True, text=True,
                                  check=False, env={**os.environ, "ZEPHYR_HOME": f"{scratch}/home", "ZEPHYR_SDK_DIR": f"{scratch}/sdk"})

        both = provision(f"# a word\nZEPHYR_REF={sha}\nZEPHYR_SDK_VERSION=9.8.7\n")
        expect("a tree of the script and the pin file alone provisions at the file's pins",
               f"zephyr {sha[:12]}, SDK 9.8.7;" in both.stdout, both.stdout + both.stderr)
        for broken in (f"ZEPHYR_REF={sha}\n", f"ZEPHYR_REF={sha}\nZEPHYR_SDK_VERSION=\n", f"ZEPHYR_REF={sha}\nZEPHYR_REF={other}\nZEPHYR_SDK_VERSION=1\n"):
            expect("and at none where one is missing, empty or stated twice", provision(broken).returncode == 2, broken)

    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        top, queue, home = base / "ws", base / "queue", base / "home"
        src = top / "zephyr"
        queue.mkdir()
        (top / ".west").mkdir(parents=True)
        (top / ".west" / "config").write_text("[manifest]\npath = zephyr\nfile = west.yml\n", encoding="utf-8")
        (top / "modules" / "hal").mkdir(parents=True)
        ident = ["-c", "user.name=upstream", "-c", "user.email=upstream@localhost"]

        def run(*args: str, tree: pathlib.Path = src) -> str:
            done = git(tree, *ident, *args)
            if done.returncode != 0:
                raise RuntimeError(f"git {' '.join(args)}: {done.stderr}")
            return done.stdout.strip()

        src.mkdir()
        run("init", "--quiet")
        (src / "drv.c").write_text("int a;\nint b;\nint c;\n", encoding="utf-8")
        run("add", "drv.c")
        run("commit", "--quiet", "-m", "base")
        ref = run("rev-parse", "HEAD")
        run("checkout", "--quiet", "-b", "fix")
        for number, (old, new) in enumerate((("int a;", "int a1;"), ("int c;", "int c1;")), 1):
            text = (src / "drv.c").read_text(encoding="utf-8")
            (src / "drv.c").write_text(text.replace(old, new), encoding="utf-8")
            run("commit", "--quiet", "-a", "-m",
                f"drv: fix {number}\n\nwhy {number}\n\n{APPLIES_TO}: {ref}\n{UPSTREAM}: not fixed on main at x\n")
        run("format-patch", "--quiet", "-2", "-o", str(queue), "--zero-commit", "--no-signature")
        run("checkout", "--quiet", "--detach", ref)
        run("branch", "--quiet", "-D", "fix")
        files = patches_of(queue)
        expect("the queue holds the two patches in order", [p.name[:4] for p in files] == ["0001", "0002"])
        expect("their trailers are read", trailers_of(files[0].read_text(encoding="utf-8"))
               == {APPLIES_TO: ref, UPSTREAM: "not fixed on main at x"})
        expect("a whole queue has no problem", queue_problems(queue, ref) == [])
        problems = queue_problems(queue, other)
        expect("a patch written against another revision is refused, each",
               len(problems) == 2 and all("the pin is" in p for p in problems))
        renamed = queue / "7-odd.patch"
        renamed.write_text(files[0].read_text(encoding="utf-8"), encoding="utf-8")
        expect("a patch named out of the numbering is named",
               any("not named" in p for p in queue_problems(queue, ref)))
        renamed.unlink()

        digest = digest_of(ref, files)
        expect("the digest reads the pin and every patch",
               digest != digest_of(other, files) and digest != digest_of(ref, files[:1]))
        expect("the shared checkout is not the pin with the queue", not state_of(src, ref, files)[0])
        alone = base / "alone"
        expect("a checkout outside a west workspace is refused",
               git(base, "clone", "--quiet", str(src), str(alone)).returncode == 0
               and raises(lambda: materialize(alone, base / "home0", ref, files))
               and not (base / "home0").exists())

        stale = home / f"{ref[:12]}-{digest}"
        (stale / "zephyr").mkdir(parents=True)
        (stale / "zephyr" / "drv.c").write_text("an entry of an earlier layout\n", encoding="utf-8")
        # Red if a committer of the caller's environment is the commits': they would differ by machine.
        named = {"GIT_COMMITTER_NAME": "somebody", "GIT_COMMITTER_EMAIL": "somebody@localhost"}
        held = {name: os.environ.get(name) for name in named}
        os.environ.update(named)
        try:
            tree = materialize(src, home, ref, files)
        finally:
            for name, value in held.items():
                if value is None:
                    os.environ.pop(name)
                else:
                    os.environ[name] = value
        expect("the tree is named by the pin, the digest and the layout",
               tree == home / f"{ref[:12]}-{digest}-{LAYOUT}" / "zephyr")
        expect("an entry of an earlier layout is not used, nor touched",
               tree.parent != stale and (stale / "zephyr" / "drv.c").is_file())
        expect("it is the pin with the queue", state_of(tree, ref, files)[0])
        expect("its entry is a west workspace with the shared one's config",
               (tree.parent / ".west" / "config").is_file()
               and (tree.parent / ".west" / "config").read_text(encoding="utf-8")
               == (top / ".west" / "config").read_text(encoding="utf-8"))
        expect("whose other projects are the shared workspace's own",
               (tree.parent / "modules").is_symlink()
               and (tree.parent / "modules").resolve() == (top / "modules").resolve())
        expect("it holds both changes", (tree / "drv.c").read_text(encoding="utf-8") == "int a1;\nint b;\nint c1;\n")
        expect("the shared checkout is still the pin, untouched",
               run("rev-parse", "HEAD") == ref and not dirty(src)
               and (src / "drv.c").read_text(encoding="utf-8") == "int a;\nint b;\nint c;\n")
        made = run("log", "-2", "--format=%cn <%ce> %cI", tree=tree).splitlines()
        at = run("show", "-s", "--format=%cI", ref)
        expect("its commits carry the queue's committer at the pin's date",
               made == [f"{COMMITTER[0]} <{COMMITTER[1]}> {at}"] * 2, (made, at))
        head = run("rev-parse", "HEAD", tree=tree)
        expect("no scratch directory is left beside it",
               sorted(p.name for p in home.iterdir()) == sorted([tree.parent.name, stale.name]))
        live = home / f".{tree.parent.name}.building"
        live.mkdir()
        expect("pruning removes the entries of other layouts and nothing else",
               prune(home) == [stale] and not stale.exists() and tree.is_dir() and live.is_dir())
        live.rmdir()
        expect("asking again reuses it", materialize(src, home, ref, files) == tree
               and run("rev-parse", "HEAD", tree=tree) == head)
        again = materialize(src, base / "home2", ref, files)
        expect("the same queue gives the same commits in another place",
               run("rev-parse", "HEAD", tree=again) == head)
        expect("a shorter queue is a tree of its own", materialize(src, home, ref, files[:1]) != tree)

        (tree / "drv.c").write_text("int dirty;\n", encoding="utf-8")
        expect("a tree changed after it was built is not the pin with the queue", not state_of(tree, ref, files)[0])
        expect("and is refused, not rebuilt", raises(lambda: materialize(src, home, ref, files))
               and (tree / "drv.c").read_text(encoding="utf-8") == "int dirty;\n")

        broken = queue / "0003-broken.patch"
        broken.write_text(files[0].read_text(encoding="utf-8"), encoding="utf-8")
        expect("a queue that does not apply is refused", raises(lambda: materialize(src, home, ref, patches_of(queue))))
        expect("and leaves nothing behind", not (home / f"{ref[:12]}-{digest_of(ref, patches_of(queue))}").exists()
               and not [p for p in home.iterdir() if p.name.startswith(".")])

    for line in failures:
        print(f"zephyr_patch_queue selftest: FAIL - {line}")
    print(f"zephyr_patch_queue selftest: {'FAIL' if failures else 'ok'}, {len(failures)} failed")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    known = (argv in (["--check"], ["--digest"]) or (len(argv) == 2 and argv[0] in ("--tree", "--describe", "--prune"))
             or (len(argv) == 3 and argv[0] == "--materialize"))
    if not known:
        print(USAGE, file=sys.stderr)
        return 2
    try:
        ref = pin_of(PINS.read_text(encoding="utf-8"))
    except (OSError, QueueError) as why:
        print(f"zephyr_patch_queue: {why}", file=sys.stderr)
        return 2
    files = patches_of(QUEUE)
    if argv[0] == "--prune":
        for entry in prune(pathlib.Path(argv[1])):
            print(f"removed {entry}")
        return 0
    problems = queue_problems(QUEUE, ref)
    if argv == ["--check"]:
        for line in problems:
            print(f"zephyr_patch_queue: FAIL - {line}")
        print(f"zephyr_patch_queue: {len(files)} patch(es) over the pin {ref[:12]}, digest {digest_of(ref, files)}, "
              + (f"{len(problems)} problem(s)" if problems else "whole"))
        return 1 if problems else 0
    if argv == ["--digest"]:
        print(digest_of(ref, files))
        return 0
    if argv[0] == "--describe":
        tree = pathlib.Path(argv[1])
        _, why = state_of(tree, ref, files)
        head = git(tree, "rev-parse", "--short=12", "HEAD").stdout.strip() or "no checkout"
        print(f"{head}: {why}; queue {digest_of(ref, files)}")
        return 0
    if problems:
        for line in problems:
            print(f"zephyr_patch_queue: FAIL - {line}", file=sys.stderr)
        return 2
    if argv[0] == "--tree":
        whole, why = state_of(pathlib.Path(argv[1]), ref, files)
        print(why)
        return 0 if whole else 1
    try:
        print(materialize(pathlib.Path(argv[1]), pathlib.Path(argv[2]), ref, files))
    except QueueError as why:
        print(f"zephyr_patch_queue: {why}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
