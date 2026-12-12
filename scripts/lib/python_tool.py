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
The fetch (asked again over a host's passing failure), the admission by the pin's digest and the
unpacking that refuses a member landing outside the prefix are this module's own.

`--selftest` reads the pin, and checks the installation and its refusals on literals.
"""

import argparse
import hashlib
import http.client
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, str(Path(__file__).resolve().parent))
#: The pin of the interpreter and the packages it is given.
PINS = os.path.join(REPO, "scripts", "python-tool.json")
REQUIREMENTS = os.path.join(REPO, "scripts", "requirements-python-tool.txt")
#: The interpreter below the installation's top, as the archive lays it out.
PROGRAM = os.path.join("bin", "python3")
#: How often `fetch` asks for the release, and how long it waits before asking the second time;
#: each wait after is twice the one before (2, 4, 8 s): a release host's passing failure is not the
#: installation's, and four asks over 14 s outlast one without holding a job on a host that is down.
FETCH_TRIES = 4
FETCH_FIRST_WAIT = 2.0


class Missing(Exception):
    """The interpreter cannot be installed as its pin names it: the store is given nothing."""


def pinned(name, path=PINS):
    """The pin's entry of `name`: its version, URL and SHA-256."""
    try:
        with open(path, "r", encoding="utf-8") as f:
            entry = json.load(f).get(name)
    except (OSError, ValueError, AttributeError) as e:
        raise Missing("cannot read the pin %s: %s" % (path, e))
    if not isinstance(entry, dict) or not all(isinstance(entry.get(k), str)
                                              for k in ("version", "url", "sha256")):
        raise Missing("%s pins no %s" % (path, name))
    return entry


def admit(data, sha256, what):
    """`data` when its SHA-256 is the one the pin names."""
    got = hashlib.sha256(data).hexdigest()
    if got != sha256:
        raise Missing("%s has SHA-256 %s, not the %s the pin names" % (what, got, sha256))
    return data


def fetch(url):
    """The bytes at `url`, from the release host over the network (`asking`)."""
    return asking(url, lambda u: urllib.request.urlopen(u, timeout=300), time.sleep)


def asking(url, opener, sleep, tries=FETCH_TRIES, first_wait=FETCH_FIRST_WAIT):
    """The bytes `opener(url)` answers. A failure of the network or the server (an answer of 5xx
    or 429, a connection lost or a read cut short) is asked again after `first_wait` s on
    `sleep`, each wait twice the last, up to `tries` asks; any other answer (a 404) fails at
    once. What it returns is not trusted yet: the caller admits it by its pinned digest (`admit`)."""
    wait = first_wait
    for ask in range(1, tries + 1):
        try:
            with opener(url) as r:
                return r.read()
        except urllib.error.HTTPError as e:
            if (e.code < 500 and e.code != 429) or ask == tries:
                raise
            why = "HTTP %d" % e.code
        except (OSError, http.client.HTTPException) as e:
            if ask == tries:
                raise
            why = str(e) or type(e).__name__
        print("python_tool: %s failed (%s), asking again in %g s (%d of %d)"
              % (url, why, wait, ask + 1, tries), file=sys.stderr)
        sleep(wait)
        wait *= 2
    raise AssertionError("unreachable: the last ask returns or raises")


def link_inside(member_parts, target):
    """Whether a symbolic link at `member_parts` (below the release's top) pointing at `target`
    stays inside the release."""
    if target.startswith("/"):
        return False
    depth = len(member_parts) - 1
    for part in target.split("/"):
        if part == "..":
            depth -= 1
        elif part not in ("", "."):
            depth += 1
        if depth < 0:
            return False
    return True


def unpack_release(data, dest, what, links):
    """Unpack a release archive into `dest` (its one top directory dropped), refusing a member that
    would land outside it; a symbolic link that stays inside it is kept when `links`."""
    tmp = tempfile.mkdtemp(prefix="wz-release-", dir=os.path.dirname(dest))
    try:
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
            for m in tar.getmembers():
                parts = m.name.split("/")[1:]
                if not parts or parts == [""]:
                    continue
                inside = not (m.islnk() or ".." in parts or m.name.startswith("/"))
                if m.issym() and not (links and link_inside(parts, m.linkname)):
                    inside = False
                if not inside:
                    raise Missing("%s holds %r, which is not unpacked" % (what, m.name))
                target = os.path.join(tmp, *parts)
                if m.issym():
                    os.makedirs(os.path.dirname(target), exist_ok=True)
                    os.symlink(m.linkname, target)
                elif m.isdir():
                    os.makedirs(target, exist_ok=True)
                elif m.isfile():
                    os.makedirs(os.path.dirname(target), exist_ok=True)
                    with tar.extractfile(m) as src, open(target, "wb") as out:
                        shutil.copyfileobj(src, out)
                    if m.mode & 0o111:
                        os.chmod(target, 0o755)
        if os.path.isdir(dest) and not os.path.islink(dest):
            shutil.rmtree(dest)
        os.replace(tmp, dest)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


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
        fails += _selftest_fetch()
        fails += _selftest_store(work)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    for f in fails:
        print("FAIL %s" % f)
    print("python_tool selftest: %d failure(s)" % len(fails))
    return 1 if fails else 0


class _CutShort(http.client.HTTPException):
    """A read the host cut short, as `http.client` raises it (`IncompleteRead`), for the selftest."""


class _Answer:
    """A release host's answer as `urlopen` gives it, for the selftest."""

    def __init__(self, body):
        self.body = body

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False

    def read(self):
        return self.body


def _selftest_fetch():
    """The asks and waits of `asking`, on answers it is handed: no network and no clock."""
    fails = []

    def host(answers):
        asked = []

        def opener(url):
            asked.append(url)
            answer = answers.pop(0)
            if isinstance(answer, BaseException):
                raise answer
            return _Answer(answer)
        return opener, asked

    def status(code):
        return urllib.error.HTTPError("u:x", code, "status %d" % code, None, None)

    # Red if a passing failure is not asked again, or the waits do not double from the first.
    waits = []
    opener, asked = host([urllib.error.URLError("reset"), status(503), b"tar"])
    if asking("u:x", opener, waits.append, tries=4, first_wait=2.0) != b"tar" \
            or len(asked) != 3 or waits != [2.0, 4.0]:
        fails.append("fetch does not ask again after a passing failure, waiting 2 s then twice it")
    # Red if a host that keeps failing is asked more than `tries` times, or its failure is lost.
    waits = []
    opener, asked = host([status(502), status(429), _CutShort("read cut short"), TimeoutError("t")])
    try:
        asking("u:x", opener, waits.append, tries=4, first_wait=2.0)
        fails.append("fetch returned from a host that failed every ask")
    except TimeoutError:
        if len(asked) != 4 or waits != [2.0, 4.0, 8.0]:
            fails.append("fetch asked %d times, waiting %s, not 4 times over 2, 4, 8 s"
                         % (len(asked), waits))
    # Red if an answer that no ask changes (a 404) is asked again.
    waits = []
    opener, asked = host([status(404), b"tar"])
    try:
        asking("u:x", opener, waits.append, tries=4, first_wait=2.0)
        fails.append("fetch returned after a 404")
    except urllib.error.HTTPError:
        if len(asked) != 1 or waits:
            fails.append("fetch asked again after a 404")
    # Red if a pin that names no URL or digest is read as one, or a pin of the wrong shape passes.
    work = tempfile.mkdtemp(prefix="wz-python-pin-")
    try:
        for what, body in (("a pin with no digest", '{"python": {"version": "3", "url": "u"}}'),
                           ("a pin that is a list", "[]"),
                           ("a pin that is no JSON", "{")):
            path = os.path.join(work, "pins.json")
            with open(path, "w", encoding="utf-8") as f:
                f.write(body)
            try:
                pinned("python", path)
                fails.append("%s is read as a pin" % what)
            except Missing:
                pass
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return fails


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
