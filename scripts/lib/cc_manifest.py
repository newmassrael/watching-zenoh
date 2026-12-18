#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what an install of the pinned host C compiler holds, one line a
path, so that two installs (of two machines, or two builds on one) are compared byte for byte.

## Why

scripts/toolchain/cc/install.sh builds the compiler from its sources on each machine bx places it
on, and a reading made with it pairs with a reading of another machine only when the two compilers
are the same bytes: the size verdict's fingerprint holds the digests of the files it links
(scripts/lib/build_tools.py), so two machines whose installs differ there are never compared. The
recipe is made to install the same bytes everywhere (docs/design/pinned-host-cc.md, "The same bytes
on every machine"); this is how that is seen, and where it is not, which paths differ, which names
what is still read from the machine.

## The manifest

One line a path under the root, sorted by the path's bytes, four fields joined by a tab: the kind
(`f` a file, `l` a link, `d` a directory), `x` when the owner may run the file (else `-`), the
file's SHA-256 or the link's target (else `-`), and the path from the root. A link is not followed.
Nothing else of a file is in it: its times, its owner and the rest of its mode are the copy's, not the
build's (bx makes a finished tool entry read-only, a fresh install is not).

Usage:
    cc_manifest.py DIR                   the manifest of the tree at DIR
    cc_manifest.py --pinned              the same, of this machine's pinned compiler (its entry, resolved)
    cc_manifest.py --digest DIR|--pinned one line: the SHA-256 of the manifest and its number of paths
    cc_manifest.py --compare A B         each path that differs; A and B each a tree or a manifest written
                                         before (on another machine, say)
    cc_manifest.py --selftest
Exit 0 (for --compare: the same); 1 when --compare finds a difference; 2 when a side cannot be read or
this machine has no pinned compiler; 64 on a usage error.
"""
from __future__ import annotations

import contextlib
import hashlib
import io
import json
import os
import pathlib
import shutil
import stat
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import pinned_cc  # noqa: E402  -- where this machine's pinned compiler is

#: The kinds of a line: a regular file, a symbolic link, a directory.
KINDS = ("f", "l", "d")

Entry = tuple[str, str, str, str]


class Unreadable(Exception):
    """A side that is no tree or manifest this reads, with why."""


def file_digest(path: str) -> str:
    """The SHA-256 of the file at `path`, read in blocks."""
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def tree(root: pathlib.Path) -> list[Entry]:
    """The manifest of the tree at `root` (module doc), sorted by the path's bytes."""
    if not root.is_dir():
        raise Unreadable(f"{root} is no directory")
    out: list[Entry] = []

    def visit(directory: str, under: str) -> None:
        try:
            found = list(os.scandir(directory))
        except OSError as e:
            raise Unreadable(f"{directory} cannot be listed: {e}") from None
        for item in found:
            path = under + item.name
            if "\t" in path or "\n" in path:
                raise Unreadable(f"{item.path!r} has a tab or a line break in its name")
            try:
                path.encode("utf-8")
            except UnicodeEncodeError:
                raise Unreadable(f"{item.path!r} has a name that is not UTF-8") from None
            mode = item.stat(follow_symlinks=False).st_mode
            if stat.S_ISLNK(mode):
                out.append(("l", "-", os.readlink(item.path), path))
            elif stat.S_ISDIR(mode):
                out.append(("d", "-", "-", path))
                visit(item.path, path + "/")
            elif stat.S_ISREG(mode):
                try:
                    digest = file_digest(item.path)
                except OSError as e:
                    raise Unreadable(f"{item.path} cannot be read: {e}") from None
                out.append(("f", "x" if mode & stat.S_IXUSR else "-", digest, path))
            else:
                raise Unreadable(f"{item.path} is neither a file, a directory nor a link")

    visit(str(root), "")
    return sorted(out, key=lambda e: e[3].encode("utf-8"))


def text(entries: list[Entry]) -> str:
    """The manifest as it is written: one tab-separated line an entry."""
    return "".join("\t".join(e) + "\n" for e in entries)


def parsed(manifest: str, what: str) -> list[Entry]:
    """The entries of a manifest written before; Unreadable, naming the line, where it is not one."""
    out: list[Entry] = []
    for number, line in enumerate(manifest.splitlines(), 1):
        fields = line.split("\t")
        if len(fields) != 4 or fields[0] not in KINDS or not fields[3]:
            raise Unreadable(f"{what}:{number} is no manifest line: {line[:80]!r}")
        out.append((fields[0], fields[1], fields[2], fields[3]))
    return out


def side(arg: str) -> list[Entry]:
    """The entries of `arg`: the manifest of a tree, or a manifest file written before."""
    path = pathlib.Path(arg)
    if path.is_dir():
        return tree(path)
    try:
        return parsed(path.read_text(encoding="utf-8"), arg)
    except (OSError, UnicodeDecodeError) as e:
        raise Unreadable(f"{arg} is neither a tree nor a manifest that can be read: {e}") from None


def digest(entries: list[Entry]) -> str:
    """The line --digest prints: the SHA-256 of the manifest and its number of paths."""
    return f"{hashlib.sha256(text(entries).encode('utf-8')).hexdigest()} {len(entries)} paths"


def differences(a: list[Entry], b: list[Entry]) -> list[str]:
    """Each path whose line differs between `a` and `b`, or that one of them lacks, by path."""
    left = {e[3]: e[:3] for e in a}
    right = {e[3]: e[:3] for e in b}
    out = []
    for path in sorted(left.keys() | right.keys(), key=lambda p: p.encode("utf-8")):
        if path not in right:
            out.append(f"only in A: {path}")
        elif path not in left:
            out.append(f"only in B: {path}")
        elif left[path] != right[path]:
            out.append(f"differs: {path}: {' '.join(left[path])} | {' '.join(right[path])}")
    return out


def pinned_root(pin_text: str | None = None, home: pathlib.Path | None = None,
                run: pinned_cc.Run = subprocess.run) -> pathlib.Path:
    """The entry of this machine's pinned compiler, the link bx lays resolved, once its `cc` has
    said the pinned release (pinned_cc.checked)."""
    _, where = pinned_cc.pinned(pin_text, home, run)
    return where.parent.resolve()


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    try:
        if len(argv) == 3 and argv[0] == "--compare":
            found = differences(side(argv[1]), side(argv[2]))
            for line in found:
                print(line)
            if found:
                print(f"cc_manifest: {argv[1]} (A) and {argv[2]} (B) differ in {len(found)} path(s)")
                return 1
            print(f"cc_manifest: {argv[1]} and {argv[2]} are the same: {digest(side(argv[1]))}")
            return 0
        if len(argv) == 2 and argv[0] == "--digest" and argv[1] != "--digest":
            print(digest(tree(pinned_root()) if argv[1] == "--pinned" else tree(pathlib.Path(argv[1]))))
            return 0
        if argv == ["--pinned"]:
            sys.stdout.write(text(tree(pinned_root())))
            return 0
        if len(argv) == 1 and not argv[0].startswith("--"):
            sys.stdout.write(text(tree(pathlib.Path(argv[0]))))
            return 0
    except (Unreadable, pinned_cc.Refused) as e:
        print(f"cc_manifest: {e}", file=sys.stderr)
        return 2
    print(__doc__, file=sys.stderr)
    return 64


def selftest() -> int:
    failed: list[str] = []

    def expect(what: str, ok: bool, detail: object = "") -> None:
        if not ok:
            failed.append(f"{what}: {detail}")

    def refusal(call) -> str:
        try:
            call()
        except Unreadable as e:
            return str(e)
        return ""

    def said(argv: list[str]) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            code = main(argv)
        return code, out.getvalue()

    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp)
        a = top / "one" / "prefix"
        (a / "bin").mkdir(parents=True)
        (a / "lib" / "empty").mkdir(parents=True)
        (a / "bin" / "gcc").write_bytes(b"\x7fELF gcc")
        (a / "bin" / "gcc").chmod(0o755)
        (a / "lib" / "libgcc.a").write_bytes(b"!<arch>\n libgcc")
        (a / "bin" / "cc").symlink_to("gcc")
        (a / "lib.d").write_text("sorts before lib/ by its bytes", encoding="utf-8")
        got = tree(a)
        expect("a tree is one line a path, sorted by the path's bytes, a link not followed", got == [
            ("d", "-", "-", "bin"),
            ("l", "-", "gcc", "bin/cc"),
            ("f", "x", hashlib.sha256(b"\x7fELF gcc").hexdigest(), "bin/gcc"),
            ("d", "-", "-", "lib"),
            ("f", "-", hashlib.sha256(b"sorts before lib/ by its bytes").hexdigest(), "lib.d"),
            ("d", "-", "-", "lib/empty"),
            ("f", "-", hashlib.sha256(b"!<arch>\n libgcc").hexdigest(), "lib/libgcc.a"),
        ], got)

        copies = iter(range(100))

        def copy() -> pathlib.Path:
            b = top / f"copy{next(copies)}" / "deeper" / "prefix"
            shutil.copytree(a, b, symlinks=True)
            return b

        b = copy()
        os.utime(b / "lib" / "libgcc.a", (0, 0))
        (b / "lib" / "libgcc.a").chmod(0o444)
        # Red if the times, the place or a mode bit but the owner's x were read: a store entry
        # (read-only) would never compare equal with a fresh install of the same bytes.
        expect("another place, other times and a read-only copy are the same", differences(tree(a), tree(b)) == []
               and digest(tree(a)) == digest(tree(b)), differences(tree(a), tree(b)))
        expect("the digest names the number of paths", digest(tree(a)).endswith(" 7 paths"), digest(tree(a)))
        code, out = said(["--compare", str(a), str(b)])
        expect("--compare of the same two trees exits 0 and says so", code == 0 and "are the same" in out, out)

        (b / "lib" / "libgcc.a").chmod(0o644)
        (b / "lib" / "libgcc.a").write_bytes(b"!<arch>\n libgcc built elsewhere")
        found = differences(tree(a), tree(b))
        expect("a byte of a file is a difference, named by its path", len(found) == 1
               and found[0].startswith("differs: lib/libgcc.a: f - "), found)
        code, out = said(["--compare", str(a), str(b)])
        # Red if a difference exited 0: two machines' compilers would be taken for one.
        expect("--compare exits 1 on a difference and counts it", code == 1 and "differ in 1 path(s)" in out, out)

        b = copy()
        (b / "bin" / "gcc").chmod(0o644)
        found = differences(tree(a), tree(b))
        gcc = hashlib.sha256(b"\x7fELF gcc").hexdigest()
        expect("a file the owner can no longer run is a difference",
               found == [f"differs: bin/gcc: f x {gcc} | f - {gcc}"], found)

        b = copy()
        (b / "bin" / "cc").unlink()
        (b / "bin" / "cc").symlink_to("/usr/bin/gcc")
        expect("a link to another target is a difference", differences(tree(a), tree(b)) == [
            "differs: bin/cc: l - gcc | l - /usr/bin/gcc"], differences(tree(a), tree(b)))

        b = copy()
        (b / "lib" / "empty").rmdir()
        (b / "lib" / "libgcc_s.so").write_text("GROUP ( libgcc_s.so.1 -lgcc )", encoding="utf-8")
        expect("a path one side lacks is named with the side that holds it", differences(tree(a), tree(b)) == [
            "only in A: lib/empty", "only in B: lib/libgcc_s.so"], differences(tree(a), tree(b)))

        written = top / "a.manifest"
        code, out = said([str(a)])
        written.write_text(out, encoding="utf-8")
        b = copy()
        # Red if a manifest file were not read as one: two machines could not be compared from their outputs.
        code, out = said(["--compare", str(written), str(b)])
        expect("a manifest written before compares with a tree", code == 0, out)
        code, out = said(["--digest", str(a)])
        expect("--digest prints the digest of the tree", code == 0 and out.strip() == digest(tree(a)), out)

        bad = top / "bad.manifest"
        bad.write_text("f\tx\tabc\n", encoding="utf-8")
        expect("a manifest line of three fields is refused by its line", f"{bad}:1 is no manifest line"
               in refusal(lambda: side(str(bad))), refusal(lambda: side(str(bad))))
        code, _ = said(["--compare", str(bad), str(a)])
        expect("--compare of a side it cannot read exits 2", code == 2, code)
        expect("a path that is neither a tree nor a file is refused", "neither a tree nor a manifest"
               in refusal(lambda: side(str(top / "absent"))))
        odd = top / "odd"
        odd.mkdir()
        (odd / "a\tb").write_text("", encoding="utf-8")
        expect("a name with a tab is refused, as no line could hold it", "a tab or a line break"
               in refusal(lambda: tree(odd)), refusal(lambda: tree(odd)))
        (odd / "a\tb").unlink()
        os.mkfifo(odd / "pipe")
        expect("a pipe is refused", "neither a file, a directory nor a link" in refusal(lambda: tree(odd)))
        expect("a file is no tree", "is no directory" in refusal(lambda: tree(written)))
        expect("an unknown flag is a usage error", said(["--digest"])[0] == 64 and said([])[0] == 64
               and said(["--tree", str(a)])[0] == 64)

        # The pinned entry: bx lays a link at the home's place and the manifest is of what it names.
        pin_text = json.dumps({"version": "9.8.7", "home": ".local/gcc", "program": "cc",
                               "says": "cc (GCC) {version}", "sources": []})
        home = top / "home"
        (home / ".local" / "gcc").mkdir(parents=True)
        (home / ".local" / "gcc" / "9.8.7").symlink_to(a)
        (a / "bin" / "cc").unlink()
        (a / "bin" / "cc").write_text("#!/bin/sh\n", encoding="utf-8")
        (a / "bin" / "cc").chmod(0o755)

        def saying(line: str):
            def run(cmd: list[str], **_: object) -> subprocess.CompletedProcess[str]:
                return subprocess.CompletedProcess(cmd, 0, stdout=line + "\n", stderr="")
            return run
        root = pinned_root(pin_text, home, saying("cc (GCC) 9.8.7"))
        # Red if the link itself were read: its manifest would be one line, the same on no two machines.
        expect("the pinned entry is the tree the home's link names", root == a.resolve(), root)
        try:
            pinned_root(pin_text, home, saying("cc (Ubuntu 9.8.7-1) 9.8.7"))
            other = ""
        except pinned_cc.Refused as e:
            other = str(e)
        expect("an entry that says another release is refused", "not the pinned release" in other, other)

    for line in failed:
        print(f"cc_manifest: selftest FAILED: {line}", file=sys.stderr)
    if failed:
        return 1
    print("cc_manifest: selftest passed")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
