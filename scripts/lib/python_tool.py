#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the one Python interpreter a check unit names, pinned by digest.

    python_tool.py --store [--prefix DIR]
    python_tool.py --selftest

A check unit of the fleet that runs a Python selftest (`python_selftest_determinism --member`) is
kept under what it reads and the tools it names (bx RFC 0020), not under the machine it ran on, so
the interpreter it runs is a tool of bx.toml (`[tools.python3]`) and never the machine's own
`python3`, whose version and packages differ from one machine to the next. The tool is the CPython
release `scripts/python-tool.json` pins: python-build-standalone's `install_only` archive, fetched
from the URL the pin names and admitted by its SHA-256, unpacked at the place bx's store links it,
`~/.local/python/<version>` (`bin/python3`). The packages a selftest imports beyond the standard
library are installed into it from `scripts/requirements-python-tool.txt`, by version and hash.

`--store` installs it into the directory the store gives (`--prefix`), else into that place, which
a machine without bx's store is given so. What is at the prefix is a whole installation or nothing.
The fetch, the admission and the unpacking are `formal_tools.py`'s, the store's other tools'.

`--selftest` reads the pin, and checks the installation and its refusals on literals.
"""

import argparse
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from formal_tools import Missing, admit, fetch, pinned, unpack_release  # noqa: E402

PINS = os.path.join(REPO, "scripts", "python-tool.json")
REQUIREMENTS = os.path.join(REPO, "scripts", "requirements-python-tool.txt")
#: The interpreter below the installation's top, as the archive lays it out.
PROGRAM = os.path.join("bin", "python3")


def place(pins=PINS):
    """Where a build machine's store links the interpreter of the pin."""
    return os.path.join(os.path.expanduser("~"), ".local", "python", pinned("python", pins)["version"])


def prefix_of(prefix=None, pins=PINS):
    """The directory `--store` installs into: the one bx's store gives, else the place it links."""
    return prefix or place(pins)


def packages_argv(program, requirements):
    """The command that installs the pinned packages into the interpreter `program`: by hash and
    from wheels only, nothing else they would pull in, and nothing kept in a cache of the account."""
    return [program, "-m", "pip", "install", "--quiet", "--no-deps", "--no-cache-dir",
            "--require-hashes", "--only-binary", ":all:", "--disable-pip-version-check",
            "-r", requirements]


def compile_argv(program, prefix):
    """The command that compiles every module of the installation at `prefix` once."""
    return [program, "-m", "compileall", "-q", "-j", "0", os.path.join(prefix, "lib")]


def run(argv):
    """Run `argv`; a failure is the installation's."""
    done = subprocess.run(argv, stdin=subprocess.DEVNULL, check=False)
    if done.returncode != 0:
        raise Missing("%s ended %d" % (" ".join(argv), done.returncode))


def store_install(prefix, pins, requirements, get, runner):
    """Install the pinned interpreter into `prefix`, which must be absent or an empty directory,
    with the packages of `requirements`. `get(url)` returns a release's bytes (`fetch` for the
    command), `runner(argv)` runs the package installer (`run`); a failure of either leaves no
    installation behind. Returns the version installed."""
    if os.path.exists(prefix) and (not os.path.isdir(prefix) or os.listdir(prefix)):
        raise Missing("%s holds something; a store's place is absent or empty" % prefix)
    entry = pinned("python", pins)
    data = admit(get(entry["url"]), entry["sha256"], entry["url"])
    os.makedirs(os.path.dirname(os.path.abspath(prefix)), exist_ok=True)
    unpack_release(data, prefix, "the Python archive", links=True)
    try:
        program = os.path.join(prefix, PROGRAM)
        if not (os.path.isfile(program) and os.access(program, os.X_OK)):
            raise Missing("the Python archive holds no %s" % PROGRAM)
        runner(packages_argv(program, requirements))
        # Compiled once here, the standard library and the packages are not compiled again by each
        # run, nor written into the store's installation by one.
        runner(compile_argv(program, prefix))
    except BaseException:
        shutil.rmtree(prefix, ignore_errors=True)
        raise
    return entry["version"]


def selftest():
    fails = []
    try:
        pinned("python", PINS)
    except Missing as e:
        fails.append(str(e))
    if not os.path.isfile(REQUIREMENTS):
        fails.append("the packages are pinned in no %s" % os.path.relpath(REQUIREMENTS, REPO))
    work = tempfile.mkdtemp(prefix="wz-python-tool-")
    try:
        fails += _selftest_store(work)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    for f in fails:
        print("FAIL %s" % f)
    print("python_tool selftest: %d failure(s)" % len(fails))
    return 1 if fails else 0


def _selftest_store(work):
    """The store's installation, on literals: no network and no process."""
    fails = []

    def archive(program=True, escape=False):
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w:gz") as tar:
            members = [("python/lib/python3.99/os.py", b"")]
            if program:
                members.append(("python/bin/python3.99", b"#!/bin/sh\n"))
            for name, body in members:
                info = tarfile.TarInfo(name)
                info.size, info.mode = len(body), 0o755
                tar.addfile(info, io.BytesIO(body))
            link = tarfile.TarInfo("python/bin/python3")
            link.type = tarfile.SYMTYPE
            link.linkname = "../../../etc/passwd" if escape else "python3.99"
            tar.addfile(link)
        return buf.getvalue()

    def write_pins(data):
        path = os.path.join(work, "pins.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"python": {"version": "3.99.1", "url": "u:python",
                                  "sha256": hashlib.sha256(data).hexdigest()}}, f)
        return path

    whole = archive()
    pins = write_pins(whole)
    ran = []
    # Red if a store's directory given is not taken, or none given is not the place bx links.
    if (prefix_of("/given", pins) != "/given"
            or prefix_of(None, pins) != os.path.join(os.path.expanduser("~"), ".local", "python", "3.99.1")):
        fails.append("--store does not install where it is told, else where the store links it")
    prefix = os.path.join(work, "store", "python")
    store_install(prefix, pins, "req.txt", {"u:python": whole}.get, ran.append)
    program = os.path.join(prefix, "bin", "python3")
    # Red if the interpreter is not the archive's tree, its link kept, or the packages are installed
    # by anything but the pin's hashes into that interpreter.
    if (not os.access(program, os.X_OK) or os.readlink(program) != "python3.99"
            or not os.path.isfile(os.path.join(prefix, "lib", "python3.99", "os.py"))):
        fails.append("the store's interpreter is not the archive's tree, its link inside it kept")
    if (ran != [packages_argv(program, "req.txt"), compile_argv(program, prefix)]
            or "--require-hashes" not in ran[0]):
        fails.append("the packages are not installed by hash into the store's interpreter, and "
                     "its modules then compiled: %r" % ran)

    def refuse(argv):
        raise Missing("the installer failed")

    escaping = archive(escape=True)
    lacking = archive(program=False)
    busy = os.path.join(work, "store", "busy")
    os.makedirs(busy)
    with open(os.path.join(busy, "other"), "w", encoding="utf-8") as f:
        f.write("x")
    for what, place_, data, get, runner in (
            ("a place that holds something", busy, whole, {"u:python": whole}.get, ran.append),
            ("a digest the pin does not name", "p1", whole, {"u:python": b"other"}.get, ran.append),
            ("an archive whose link leaves its tree", "p2", escaping,
             {"u:python": escaping}.get, ran.append),
            ("an archive with no bin/python3", "p3", lacking, {"u:python": lacking}.get, ran.append),
            ("an interpreter whose packages did not install", "p4", whole,
             {"u:python": whole}.get, refuse)):
        target = os.path.join(work, "store", place_)
        try:
            store_install(target, write_pins(data), "req.txt", get, runner)
            fails.append("%s is installed" % what)
        except Missing:
            pass
        # Red if a refused installation leaves a place a later run would take for a whole one.
        if target != busy and os.path.exists(target):
            fails.append("%s left its place behind" % what)
    return fails


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--store", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--prefix", help="the store's directory of the interpreter (--store; default "
                    "the place the store links it, ~/.local/python/<version>)")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    prefix = prefix_of(args.prefix)
    try:
        version = store_install(prefix, PINS, REQUIREMENTS, fetch, run)
    except (Missing, OSError) as e:
        print("python_tool: FAIL %s" % e, file=sys.stderr)
        return 1
    print("python_tool: python %s installed at %s" % (version, prefix))
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
