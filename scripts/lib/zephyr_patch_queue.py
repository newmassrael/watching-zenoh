#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the patches the workspace carries over the pinned Zephyr tree.

The Zephyr tree every lane builds with is a commit of Zephyr's own repository, the pin `ZEPHYR_REF`
of .github/workflows/ci.yml. A defect of that tree that a lane measures is fixed in the tree, not
beside it: deploy/zephyr-patches/ holds the fixes as patches, `git format-patch` mails numbered in
the order they apply, and the workspace is the pin with each of them committed on top. A copy of a
fixed file kept beside the tree would part from the pin at its next move; a patch says, by its
header, which revision it was written against and where upstream stands, so a move of the pin is
a decision about each patch and not a silent drift.

Each patch's message carries two trailers, and its body says why:

    Applies-to: <the 40-hex revision of the pin it was written against>
    Upstream: <where the fix stands upstream: the upstream commit it is a copy of, or that upstream's
              main does not have it, and as of which of its commits that was read>

A patch whose `Applies-to` is not the pin is refused, and so is a queue that bx's declaration of the
workspace (`[tools.zephyr-venv]` in bx.toml) does not list among its install's inputs, since bx
builds the workspace from those files alone.

    zephyr_patch_queue.py --check            the queue, its trailers and bx's inputs; exit 0 when whole
    zephyr_patch_queue.py --selftest         the readers and the tree operations, on repositories of
                                             its own in a temporary directory
    zephyr_patch_queue.py --tree DIR         exit 0 when the Zephyr checkout DIR is the pin with the
                                             queue's patches committed on it, in order, 1 when not
    zephyr_patch_queue.py --describe DIR     one line: what DIR is against the pin and the queue
    zephyr_patch_queue.py --apply DIR        make DIR the pin with the queue: check the pin out and
                                             commit each patch (`git am`); a tree with changes not
                                             committed, or with commits over the pin the queue did not
                                             make, is not moved

Patches and commits are compared by `git patch-id --stable`, which reads the change and not the
message or the dates. Exit 2 is an input this cannot read (no pin, two pins).
"""

from __future__ import annotations

import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
QUEUE = ROOT / "deploy" / "zephyr-patches"
WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"
BX_TOML = ROOT / "bx.toml"
#: bx's tool whose install builds the workspace (scripts/provision-zephyr.sh --workspace).
BX_TOOL = "zephyr-venv"
SELF = "scripts/lib/zephyr_patch_queue.py"
PATCH_NAME = re.compile(r"^(\d{4})-[A-Za-z0-9._-]+\.patch$")
APPLIES_TO = "Applies-to"
UPSTREAM = "Upstream"
#: The committer of the queue's commits in a workspace, which is never pushed: the name says which
#: commits over the pin the queue put there, and so may move.
COMMITTER = ("wz zephyr patch queue", "zephyr-patch-queue@localhost")
USAGE = "usage: zephyr_patch_queue.py --check | --selftest | --tree DIR | --describe DIR | --apply DIR"


class QueueError(Exception):
    """An input this cannot read: the message says which."""


def pin_of(workflow: str) -> str:
    """The one Zephyr revision the workflow pins, from every `ZEPHYR_REF:` line it states."""
    values = set(re.findall(r'^\s*ZEPHYR_REF:\s*"?([0-9a-f]{40})"?\s*$', workflow, re.M))
    if not values:
        raise QueueError("the workflow states no ZEPHYR_REF")
    if len(values) > 1:
        raise QueueError(f"the workflow states more than one ZEPHYR_REF: {' '.join(sorted(values))}")
    return values.pop()


def bx_inputs(bx_toml: str, tool: str = BX_TOOL) -> list[str] | None:
    """The `install_inputs` of `[tools.<tool>]` in bx.toml, or None when that table names none."""
    section = re.search(rf"^\[tools\.{re.escape(tool)}\]\s*$(.*?)(?=^\[|\Z)", bx_toml, re.M | re.S)
    if section is None:
        return None
    listed = re.search(r"^install_inputs\s*=\s*\[(.*?)\]", section.group(1), re.M | re.S)
    if listed is None:
        return None
    return re.findall(r'"([^"]*)"', listed.group(1))


def patches_of(queue: pathlib.Path) -> list[pathlib.Path]:
    if not queue.is_dir():
        return []
    return sorted(path for path in queue.iterdir() if path.suffix == ".patch")


def trailers_of(patch: str) -> dict[str, str]:
    """The trailers of a patch's message: its lines before the `---` that opens the diff's summary."""
    head = patch.split("\n---\n", 1)[0]
    found = {}
    for line in head.splitlines():
        match = re.match(rf"^({APPLIES_TO}|{UPSTREAM}):\s*(.+?)\s*$", line)
        if match:
            found[match.group(1)] = match.group(2)
    return found


def queue_problems(queue: pathlib.Path, ref: str, inputs: list[str] | None, check_inputs: bool,
                   prefix: str = "deploy/zephyr-patches") -> list[str]:
    """What keeps the queue from being applied to the pin `ref` as it stands; with `check_inputs`, also
    what bx's declaration of the workspace leaves out of its install's inputs, the queue's files
    being named there under `prefix`."""
    problems = []
    files = patches_of(queue)
    for number, path in enumerate(files, 1):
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
    if not check_inputs:
        return problems
    if inputs is None:
        return problems + [f"bx.toml declares no install_inputs for [tools.{BX_TOOL}]"]
    held = {path.name for path in files}
    for name in sorted(held):
        if f"{prefix}/{name}" not in inputs:
            problems.append(f"{name}: not among the install_inputs of [tools.{BX_TOOL}] in bx.toml, "
                            "so bx would build its workspace without it")
    for listed in inputs:
        if listed.startswith(prefix + "/") and listed[len(prefix) + 1:] not in held:
            problems.append(f"bx.toml lists {listed}, which the queue does not hold")
    if SELF not in inputs:
        problems.append(f"{SELF}: not among the install_inputs of [tools.{BX_TOOL}] in bx.toml")
    return problems


def git(tree: pathlib.Path, *args: str, stdin: str | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(["git", "-C", str(tree), *args], input=stdin, capture_output=True, text=True,
                          check=False)


def patch_id(tree: pathlib.Path, diff: str) -> str | None:
    found = git(tree, "patch-id", "--stable", stdin=diff).stdout.split()
    return found[0] if found else None


def dirty(tree: pathlib.Path) -> bool:
    return bool(git(tree, "status", "--porcelain", "--untracked-files=no").stdout.strip())


def state_of(tree: pathlib.Path, ref: str, files: list[pathlib.Path]) -> tuple[bool, str, list[str]]:
    """Whether `tree` is the pin with the queue committed on it, in order and nothing else; the reason;
    and the committers of the commits it holds over the pin (none when it is not on the pin)."""
    head = git(tree, "rev-parse", "HEAD")
    if head.returncode != 0:
        return False, f"{tree} is not a git checkout", []
    if git(tree, "merge-base", "--is-ancestor", ref, "HEAD").returncode != 0:
        return False, f"at {head.stdout.strip()[:12]}, which is not the pin {ref[:12]} or a commit over it", []
    commits = git(tree, "rev-list", "--reverse", f"{ref}..HEAD").stdout.split()
    committers = [git(tree, "show", "-s", "--format=%cn", sha).stdout.strip() for sha in commits]
    want = [patch_id(tree, path.read_text(encoding="utf-8", errors="replace")) for path in files]
    have = [patch_id(tree, git(tree, "show", "--format=", "--no-color", sha).stdout) for sha in commits]
    if have != want:
        if not commits:
            return False, f"the pin {ref[:12]} without the queue's {len(files)} patch(es)", committers
        return False, (f"{len(commits)} commit(s) over the pin {ref[:12]} that are not the queue's "
                       f"{len(files)} patch(es) in order"), committers
    if dirty(tree):
        return False, f"the pin {ref[:12]} with the queue's {len(files)} patch(es) and changes not committed", \
            committers
    return True, f"the pin {ref[:12]} with the queue's {len(files)} patch(es)", committers


def apply_queue(tree: pathlib.Path, ref: str, files: list[pathlib.Path]) -> tuple[bool, str]:
    """Make `tree` the pin with the queue committed on it, or say why it was not moved."""
    whole, why, committers = state_of(tree, ref, files)
    if whole:
        return True, why
    if dirty(tree):
        return False, f"{tree} has changes not committed; not moving it ({why})"
    foreign = [name for name in committers if name != COMMITTER[0]]
    if foreign:
        return False, f"{tree} holds {len(foreign)} commit(s) over the pin the queue did not make; not moving it"
    moved = git(tree, "checkout", "--quiet", "--detach", ref)
    if moved.returncode != 0:
        return False, f"cannot check the pin {ref[:12]} out in {tree}: {moved.stderr.strip()}"
    if files:
        applied = git(tree, "-c", f"user.name={COMMITTER[0]}", "-c", f"user.email={COMMITTER[1]}", "am",
                      "--quiet", "--keep-cr", *[str(path) for path in files])
        if applied.returncode != 0:
            git(tree, "am", "--abort")
            said = " ".join(part for part in (applied.stdout.strip(), applied.stderr.strip()) if part)
            return False, f"the queue does not apply on the pin {ref[:12]}: {said}"
    whole, why, _ = state_of(tree, ref, files)
    return whole, why


# -- selftest -----------------------------------------------------------------------------------------------

def selftest() -> int:
    failures = []

    def expect(what: str, ok: bool) -> None:
        if not ok:
            failures.append(what)

    def raises(call) -> bool:
        try:
            call()
        except QueueError:
            return True
        return False

    sha = "0123456789abcdef0123456789abcdef01234567"
    other = "fedcba9876543210fedcba9876543210fedcba98"
    expect("the pin is the workflow's one ZEPHYR_REF, quoted or not",
           pin_of(f"  ZEPHYR_REF: {sha}\n x: 1\n    ZEPHYR_REF: \"{sha}\"\n") == sha)
    expect("two pins are refused", raises(lambda: pin_of(f"ZEPHYR_REF: {sha}\nZEPHYR_REF: {other}\n")))
    expect("no pin is refused", raises(lambda: pin_of("ZEPHYR_SDK_VERSION: 1.0.1\n")))
    toml = ('[tools.zephyr-sdk]\ninstall_inputs = ["a"]\n\n[tools.zephyr-venv]\nversion_file = "x"\n'
            'install_inputs = [\n  "scripts/provision-zephyr.sh",\n  "deploy/zephyr-patches/0001-a.patch",\n]\n'
            '[tools.other]\ninstall_inputs = ["b"]\n')
    expect("bx's inputs are read from the workspace's own table",
           bx_inputs(toml) == ["scripts/provision-zephyr.sh", "deploy/zephyr-patches/0001-a.patch"])
    expect("a table without inputs, or no table, is None",
           bx_inputs("[tools.zephyr-venv]\npath = \"x\"\n") is None and bx_inputs("[tools.x]\n") is None)

    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        tree, queue = base / "zephyr", base / "queue"
        queue.mkdir()
        ident = ["-c", "user.name=upstream", "-c", "user.email=upstream@localhost"]

        def run(*args: str) -> str:
            done = git(tree, *ident, *args)
            if done.returncode != 0:
                raise RuntimeError(f"git {' '.join(args)}: {done.stderr}")
            return done.stdout.strip()

        tree.mkdir()
        run("init", "--quiet")
        (tree / "drv.c").write_text("int a;\nint b;\nint c;\n", encoding="utf-8")
        run("add", "drv.c")
        run("commit", "--quiet", "-m", "base")
        ref = run("rev-parse", "HEAD")
        run("checkout", "--quiet", "-b", "fix")
        for number, (old, new) in enumerate((("int a;", "int a1;"), ("int c;", "int c1;")), 1):
            text = (tree / "drv.c").read_text(encoding="utf-8")
            (tree / "drv.c").write_text(text.replace(old, new), encoding="utf-8")
            run("commit", "--quiet", "-a", "-m",
                f"drv: fix {number}\n\nwhy {number}\n\n{APPLIES_TO}: {ref}\n{UPSTREAM}: not fixed on main at x\n")
        run("format-patch", "--quiet", "-2", "-o", str(queue), "--zero-commit", "--no-signature")
        run("checkout", "--quiet", "--detach", ref)
        run("branch", "--quiet", "-D", "fix")
        files = patches_of(queue)
        expect("the queue holds the two patches in order", [p.name[:4] for p in files] == ["0001", "0002"])
        expect("their trailers are read", trailers_of(files[0].read_text(encoding="utf-8"))
               == {APPLIES_TO: ref, UPSTREAM: "not fixed on main at x"})
        expect("a whole queue has no problem", queue_problems(queue, ref, None, False) == [])
        problems = queue_problems(queue, other, None, False)
        expect("a patch written against another revision is refused, each",
               len(problems) == 2 and all("the pin is" in p for p in problems))
        inputs = [f"q/{p.name}" for p in files] + [SELF]
        expect("a queue bx lists whole has no problem", queue_problems(queue, ref, inputs, True, "q") == [])
        expect("a patch bx does not list is named", any(
            files[1].name in p and "install_inputs" in p
            for p in queue_problems(queue, ref, inputs[:1] + [SELF], True, "q")))
        expect("bx listing a patch the queue lacks is named", any(
            "does not hold" in p for p in queue_problems(queue, ref, inputs + ["q/0003-x.patch"], True, "q")))
        expect("bx not listing this module is named",
               any(SELF in p for p in queue_problems(queue, ref, inputs[:2], True, "q")))
        expect("no inputs at all is named", queue_problems(queue, ref, None, True, "q") != [])
        renamed = queue / "7-odd.patch"
        renamed.write_text(files[0].read_text(encoding="utf-8"), encoding="utf-8")
        expect("a patch named out of the numbering is named",
               any("not named" in p for p in queue_problems(queue, ref, None, False)))
        renamed.unlink()

        whole, why, _ = state_of(tree, ref, files)
        expect("the bare pin is not the workspace", not whole and "without the queue" in why)
        expect("the queue applies on the pin", apply_queue(tree, ref, files)[0])
        whole, why, committers = state_of(tree, ref, files)
        expect("after it the tree is the pin with the queue", whole and "2 patch(es)" in why)
        expect("the queue's commits carry its committer", committers == [COMMITTER[0]] * 2)
        expect("the tree holds both changes",
               (tree / "drv.c").read_text(encoding="utf-8") == "int a1;\nint b;\nint c1;\n")
        head = run("rev-parse", "HEAD")
        expect("applying to a whole tree again moves nothing",
               apply_queue(tree, ref, files)[0] and run("rev-parse", "HEAD") == head)

        (tree / "drv.c").write_text("int dirty;\n", encoding="utf-8")
        expect("a tree with changes not committed is not the workspace", not state_of(tree, ref, files)[0])
        ok, why = apply_queue(tree, ref, files)
        expect("nor is it moved", not ok and "not moving" in why
               and (tree / "drv.c").read_text(encoding="utf-8") == "int dirty;\n")
        run("checkout", "--quiet", "--", "drv.c")

        (tree / "mine.c").write_text("int mine;\n", encoding="utf-8")
        run("add", "mine.c")
        run("commit", "--quiet", "-m", "someone's work")
        whole, why, _ = state_of(tree, ref, files)
        expect("a commit over the queue is not the workspace", not whole and "3 commit(s)" in why)
        ok, why = apply_queue(tree, ref, files)
        expect("and a commit the queue did not make is not moved",
               not ok and "did not make" in why and run("rev-parse", "HEAD") != head)

        run("checkout", "--quiet", "--detach", ref)
        expect("the bare pin takes a queue of the first patch alone", apply_queue(tree, ref, files[:1])[0])
        expect("which is not the queue of two", not state_of(tree, ref, files)[0])
        expect("and a tree the queue made before takes the longer queue",
               apply_queue(tree, ref, files)[0] and state_of(tree, ref, files)[0])

        run("checkout", "--quiet", "--detach", ref)
        broken = queue / "0003-broken.patch"
        broken.write_text(files[0].read_text(encoding="utf-8"), encoding="utf-8")
        ok, why = apply_queue(tree, ref, patches_of(queue))
        expect("a patch that does not apply leaves the tree clean and says so",
               not ok and "does not apply" in why and not dirty(tree)
               and not (tree / ".git" / "rebase-apply").exists())

    for line in failures:
        print(f"zephyr_patch_queue selftest: FAIL - {line}")
    print(f"zephyr_patch_queue selftest: {'FAIL' if failures else 'ok'}, {len(failures)} failed")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if not (argv == ["--check"] or (len(argv) == 2 and argv[0] in ("--tree", "--describe", "--apply"))):
        print(USAGE, file=sys.stderr)
        return 2
    try:
        ref = pin_of(WORKFLOW.read_text(encoding="utf-8"))
    except (OSError, QueueError) as why:
        print(f"zephyr_patch_queue: {why}", file=sys.stderr)
        return 2
    files = patches_of(QUEUE)
    if argv == ["--check"]:
        try:
            inputs = bx_inputs(BX_TOML.read_text(encoding="utf-8"))
        except OSError as why:
            print(f"zephyr_patch_queue: {why}", file=sys.stderr)
            return 2
        problems = queue_problems(QUEUE, ref, inputs, True)
        for line in problems:
            print(f"zephyr_patch_queue: FAIL - {line}")
        print(f"zephyr_patch_queue: {len(files)} patch(es) over the pin {ref[:12]}, "
              + (f"{len(problems)} problem(s)" if problems else "whole"))
        return 1 if problems else 0
    tree = pathlib.Path(argv[1])
    problems = queue_problems(QUEUE, ref, None, False)
    if problems and argv[0] != "--describe":
        for line in problems:
            print(f"zephyr_patch_queue: FAIL - {line}", file=sys.stderr)
        return 1
    if argv[0] == "--apply":
        ok, why = apply_queue(tree, ref, files)
    else:
        ok, why, _ = state_of(tree, ref, files)
    head = git(tree, "rev-parse", "--short=12", "HEAD").stdout.strip() or "no checkout"
    print(f"{head}: {why}")
    return 0 if ok or argv[0] == "--describe" else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
