#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R<landing> (no register item) -- a pinning repository's workspace as cargo reads it, with wz
under its root.

    pinning_layout.py --needs WORKSPACE
    pinning_layout.py --lay-out WORKSPACE DEST
    pinning_layout.py --selftest

cargo names a path package by its path from the workspace's root when the package lies under the
root, and by its absolute path when it does not, in every crate's `-C metadata`, which a library's
symbols carry and no `--remap-path-prefix` maps: a repository whose wz lies beside its workspace
builds other bytes in another directory. So a pinning repository holds wz under its root, at
`WZ` (its submodule), excluded from its members, since wz's crates are members of wz's own
workspace (`EXCLUDES_WZ`).

This tree's fixture of such a repository (examples/pinned-library) is that workspace without wz: a
link inside the checkout to the checkout's own root is a cycle that every walker following links
goes round. So a tool that has cargo read it lays it out first, outside the checkout (`lay_out`):
the workspace's files copied, and wz under its root a link to the checkout; or, in a tree written
out for a tool of its own (a merge's), wz linked in place (`link_wz`).

`--needs` exits 0 when WORKSPACE is such a workspace without wz (`needs_layout`) and 1 when cargo
reads it where it is. `--lay-out` lays WORKSPACE out at DEST, which must not exist, with wz a link
to the checkout this script is part of, and prints DEST. Exit 2 on a refusal.
"""

from __future__ import annotations

import argparse
import os
import pathlib
import re
import shutil
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
#: Where a pinning repository holds wz, under its workspace's root.
WZ = "wz"
#: The line of a workspace manifest's `[workspace]` table that keeps wz's crates, path dependencies
#: under the root, out of its members.
EXCLUDES_WZ = re.compile(rf'^exclude\s*=\s*\[\s*"{WZ}"\s*\]\s*$', re.MULTILINE)


class Refusal(Exception):
    """The layout cannot be made as asked."""


def needs_layout(workspace: pathlib.Path) -> bool:
    """Whether cargo reads `workspace` only once wz is under its root: its manifest excludes `WZ`
    from its members, and it holds no `WZ`."""
    manifest = workspace / "Cargo.toml"
    if not manifest.is_file() or os.path.lexists(workspace / WZ):
        return False
    return EXCLUDES_WZ.search(manifest.read_text(encoding="utf-8")) is not None


def link_wz(workspace: pathlib.Path, checkout: pathlib.Path) -> pathlib.Path:
    """wz under `workspace`'s root, a link to `checkout`: a symbolic link, or on Windows, where one
    needs a privilege the account may not hold, a junction, which needs none."""
    link = workspace / WZ
    target = checkout.resolve()
    try:
        os.symlink(target, link, target_is_directory=True)
    except OSError:
        if os.name != "nt":
            raise
        import _winapi  # noqa: PLC0415  (Windows alone)

        _winapi.CreateJunction(str(target), str(link))
    return link


def lay_out(workspace: pathlib.Path, dest: pathlib.Path, checkout: pathlib.Path | None) -> pathlib.Path:
    """`workspace` laid out at `dest` (`needs_layout`): its files, its build output left out, and
    wz under its root a link to `checkout`, or nothing there when None (the caller puts a checkout
    of its own there). `dest`; a workspace that needs no layout and a `dest` that exists are
    refused."""
    if not needs_layout(workspace):
        raise Refusal(f"{workspace} is no workspace that holds wz under its root without carrying it")
    if os.path.lexists(dest):
        raise Refusal(f"{dest} exists; a layout is made in a directory of its own")
    shutil.copytree(workspace, dest, symlinks=True, ignore=shutil.ignore_patterns("target"))
    if checkout is not None:
        link_wz(dest, checkout)
    return dest


def selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  pinning-layout selftest FAIL: {name}", file=sys.stderr)

    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp)
        checkout = top / "checkout"
        (checkout / "crates").mkdir(parents=True)
        workspace = top / "workspace"
        (workspace / "library" / "src").mkdir(parents=True)
        (workspace / "target").mkdir()
        (workspace / "target" / "big").write_text("x", encoding="utf-8")
        (workspace / "library" / "src" / "lib.rs").write_text("\n", encoding="utf-8")
        (workspace / "Cargo.toml").write_text(f'[workspace]\nmembers = ["library"]\nexclude = ["{WZ}"]\n',
                                              encoding="utf-8")
        expect("a workspace that excludes wz and holds none needs a layout", needs_layout(workspace))
        dest = lay_out(workspace, top / "laid" / "out", checkout)
        expect("the layout holds the workspace's files and wz a link to the checkout, not its build output",
               (dest / "library" / "src" / "lib.rs").is_file() and not (dest / "target").exists()
               and (dest / WZ / "crates").is_dir() and (dest / WZ).resolve() == checkout.resolve())
        expect("a laid-out workspace needs no layout", not needs_layout(dest))
        try:
            lay_out(workspace, dest, checkout)
            expect("a layout over a directory that exists is refused", False)
        except Refusal as err:
            expect("a layout over a directory that exists is refused", "exists" in str(err))
        bare = lay_out(workspace, top / "bare", None)
        expect("a layout without a checkout leaves wz to its caller", not os.path.lexists(bare / WZ))
        (workspace / "Cargo.toml").write_text('[workspace]\nmembers = ["library"]\n', encoding="utf-8")
        expect("a workspace that does not exclude wz is read where it is", not needs_layout(workspace))
        try:
            lay_out(workspace, top / "other", checkout)
            expect("a workspace that needs no layout is refused one", False)
        except Refusal:
            expect("a workspace that needs no layout is refused one", True)
    fixture = ROOT / "examples" / "pinned-library"
    expect("this tree's fixture of a pinning repository needs a layout", needs_layout(fixture))
    print(f"  pinning-layout selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="A pinning repository's workspace with wz under its root (module doc).")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--needs", type=pathlib.Path, metavar="WORKSPACE")
    mode.add_argument("--lay-out", nargs=2, type=pathlib.Path, metavar=("WORKSPACE", "DEST"))
    mode.add_argument("--selftest", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.needs:
        return 0 if needs_layout(args.needs) else 1
    try:
        print(lay_out(args.lay_out[0], args.lay_out[1].absolute(), ROOT))
    except (Refusal, OSError) as err:
        print(f"  pinning-layout REFUSED: {err}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
