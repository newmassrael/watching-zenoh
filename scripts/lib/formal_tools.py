#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- where wz's formal checks find the TLA+ tools SCE's judge pins.

    formal_tools.py --install [--cache DIR]
    formal_tools.py --selftest

One supply path for every reader of a TLA+ module in this tree that is not SCE's judge
(`api_trace_check.py`): the TLC release and the Apalache release that
`vendor/sce/sce-build/src/formal/toolchain.json` pins, kept as SCE's own `formal install` keeps
them, under ~/.cache/sce-formal (`tla2tools-<version>.jar`, `apalache-<version>/`), so a machine
where the judge installed them serves both (Layer FM runs the judge, which installs its own). A
tool is taken from an option, else from its environment variable, else from that cache; nothing
else on the machine is read, so a checkout of another version is never used by accident.

`--install` fetches what the cache lacks from the URL the toolchain names, admits it by the
SHA-256 the toolchain names, and unpacks Apalache, taking its standard modules out of its jar
into its `modules/` as SCE's installer does (`APALACHE_MODULES`); a cache whose release lacks
one of them is given it from the jar it holds. Java is the machine's: TLC
and the module of Apalache run on any Java from 11.

`--selftest` reads the toolchain, and checks the admission and the unpacking on literals.
"""

import argparse
import hashlib
import io
import json
import os
import shutil
import sys
import tarfile
import tempfile
import urllib.request
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
TOOLCHAIN = os.path.join(REPO, "vendor", "sce", "sce-build", "src", "formal", "toolchain.json")
DEFAULT_CACHE = os.path.join(os.path.expanduser("~"), ".cache", "sce-formal")
#: The standard modules of Apalache a model may read through TLC, taken out of the release's jar
#: into its `modules/` as SCE's installer takes them (`vendor/sce/sce-build/src/formal/
#: install_tool.sh`): `Apalache` (`docs/formal/conn-events/`) and `Variants` (SCE's
#: `Values`, which a generated model reads, `docs/formal/transport/`).
APALACHE_MODULES = ("Apalache", "Variants")
APALACHE_JAR_DIR = "tla2sany/StandardModules"


class Missing(Exception):
    """A tool this check needs is not where the supply path looks: the check gives no verdict."""


def toolchain(path=TOOLCHAIN):
    try:
        with open(path, "r", encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError) as e:
        raise Missing("cannot read the toolchain SCE pins (%s): %s" % (path, e))


def pinned(name, path=TOOLCHAIN):
    """The toolchain's entry of `name`: its version, URL and SHA-256."""
    entry = toolchain(path).get(name)
    if not isinstance(entry, dict) or not all(isinstance(entry.get(k), str)
                                              for k in ("version", "url", "sha256")):
        raise Missing("the toolchain pins no %s" % name)
    return entry


def cache_dir(option=None):
    return option or os.environ.get("SCE_FORMAL_CACHE") or DEFAULT_CACHE


def find_java(option=None):
    for cand in (option, os.environ.get("JAVA")):
        if cand:
            return cand
    home = os.environ.get("JAVA_HOME")
    if home:
        exe = os.path.join(home, "bin", "java.exe" if os.name == "nt" else "java")
        if os.path.exists(exe):
            return exe
    found = shutil.which("java")
    if not found:
        raise Missing("no java: give --java, JAVA or JAVA_HOME, or put java on PATH")
    return found


def tlc_jar_path(cache=None):
    return os.path.join(cache_dir(cache), "tla2tools-%s.jar" % pinned("tlc")["version"])


def find_tlc_jar(option=None, cache=None):
    """The tla2tools.jar of the TLC release the toolchain pins."""
    for cand in (option, os.environ.get("TLA2TOOLS_JAR"), tlc_jar_path(cache)):
        if cand and os.path.isfile(cand):
            return cand
    raise Missing("no tla2tools.jar of TLC %s: give --tla2tools or TLA2TOOLS_JAR, or run "
                  "scripts/lib/formal_tools.py --install" % pinned("tlc")["version"])


def apalache_dir(cache=None):
    return os.path.join(cache_dir(cache), "apalache-%s" % pinned("apalache")["version"])


def holds_modules(directory):
    return all(os.path.isfile(os.path.join(directory, name + ".tla")) for name in APALACHE_MODULES)


def find_apalache_modules(option=None, cache=None):
    """The directory holding the standard modules of the Apalache release the toolchain pins."""
    for cand in (option, os.environ.get("APALACHE_MODULES"),
                 os.path.join(apalache_dir(cache), "modules")):
        if cand and holds_modules(cand):
            return cand
    raise Missing("no %s of Apalache %s: give --apalache-modules or APALACHE_MODULES, or run "
                  "scripts/lib/formal_tools.py --install"
                  % (" and ".join(n + ".tla" for n in APALACHE_MODULES),
                     pinned("apalache")["version"]))


def take_modules(release):
    """Take the standard modules out of the release's lib/apalache.jar into its modules/."""
    jar = os.path.join(release, "lib", "apalache.jar")
    modules = os.path.join(release, "modules")
    os.makedirs(modules, exist_ok=True)
    try:
        with zipfile.ZipFile(jar) as z:
            for name in APALACHE_MODULES:
                member = "%s/%s.tla" % (APALACHE_JAR_DIR, name)
                try:
                    data = z.read(member)
                except KeyError:
                    raise Missing("%s holds no %s" % (jar, member))
                with open(os.path.join(modules, name + ".tla"), "wb") as out:
                    out.write(data)
    except (OSError, zipfile.BadZipFile) as e:
        raise Missing("cannot read %s: %s" % (jar, e))


def admit(data, sha256, what):
    got = hashlib.sha256(data).hexdigest()
    if got != sha256:
        raise Missing("%s has SHA-256 %s, not the %s the toolchain pins" % (what, got, sha256))
    return data


def fetch(url):
    with urllib.request.urlopen(url, timeout=300) as r:
        return r.read()


def unpack_apalache(data, dest):
    """Unpack the release archive into `dest` (its one top directory dropped), refusing a member
    that would land outside it."""
    tmp = tempfile.mkdtemp(prefix="wz-apalache-", dir=os.path.dirname(dest))
    try:
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
            for m in tar.getmembers():
                parts = m.name.split("/")[1:]
                if not parts or parts == [""]:
                    continue
                if m.issym() or m.islnk() or ".." in parts or m.name.startswith("/"):
                    raise Missing("the Apalache archive holds %r, which is not unpacked" % m.name)
                target = os.path.join(tmp, *parts)
                if m.isdir():
                    os.makedirs(target, exist_ok=True)
                elif m.isfile():
                    os.makedirs(os.path.dirname(target), exist_ok=True)
                    with tar.extractfile(m) as src, open(target, "wb") as out:
                        shutil.copyfileobj(src, out)
                    if m.mode & 0o111:
                        os.chmod(target, 0o755)
        if os.path.exists(dest):
            shutil.rmtree(dest)
        os.replace(tmp, dest)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def install(cache=None):
    """Fetch and admit what the cache lacks; the lines it prints say what it did."""
    root = cache_dir(cache)
    os.makedirs(root, exist_ok=True)
    jar = tlc_jar_path(cache)
    if os.path.isfile(jar):
        with open(jar, "rb") as f:
            admit(f.read(), pinned("tlc")["sha256"], jar)
        print("formal_tools: TLC %s kept at %s" % (pinned("tlc")["version"], jar))
    else:
        tlc = pinned("tlc")
        data = admit(fetch(tlc["url"]), tlc["sha256"], tlc["url"])
        with open(jar + ".part", "wb") as f:
            f.write(data)
        os.replace(jar + ".part", jar)
        print("formal_tools: TLC %s installed at %s" % (tlc["version"], jar))
    ap = pinned("apalache")
    release = apalache_dir(cache)
    if holds_modules(os.path.join(release, "modules")):
        print("formal_tools: Apalache %s kept at %s" % (ap["version"], release))
        return
    if not os.path.isfile(os.path.join(release, "lib", "apalache.jar")):
        unpack_apalache(admit(fetch(ap["url"]), ap["sha256"], ap["url"]), release)
    take_modules(release)
    print("formal_tools: Apalache %s, its modules %s, at %s"
          % (ap["version"], ", ".join(APALACHE_MODULES), release))


def selftest():
    fails = []
    for name in ("tlc", "apalache"):
        try:
            pinned(name)
        except Missing as e:
            fails.append(str(e))
    data = b"wz"
    try:
        admit(data, hashlib.sha256(data).hexdigest(), "a literal")
    except Missing as e:
        fails.append("a literal of its own digest is refused: %s" % e)
    try:
        admit(data, "0" * 64, "a literal")
        fails.append("a literal of another digest is admitted")
    except Missing:
        pass
    work = tempfile.mkdtemp(prefix="wz-formal-tools-")
    try:
        def archive(members):
            buf = io.BytesIO()
            with tarfile.open(fileobj=buf, mode="w:gz") as tar:
                for name, body in members:
                    info = tarfile.TarInfo(name)
                    info.size = len(body)
                    tar.addfile(info, io.BytesIO(body))
            return buf.getvalue()

        jar = io.BytesIO()
        with zipfile.ZipFile(jar, "w") as z:
            for name in APALACHE_MODULES:
                z.writestr("%s/%s.tla" % (APALACHE_JAR_DIR, name), "---- MODULE %s ----" % name)
        dest = os.path.join(work, "apalache-x")
        unpack_apalache(archive([("apalache/lib/apalache.jar", jar.getvalue())]), dest)
        take_modules(dest)
        if not holds_modules(os.path.join(dest, "modules")):
            fails.append("the jar's standard modules are not taken into the release's modules/")
        lacking = io.BytesIO()
        with zipfile.ZipFile(lacking, "w") as z:
            z.writestr("%s/Apalache.tla" % APALACHE_JAR_DIR, "---- MODULE Apalache ----")
        short = os.path.join(work, "apalache-short")
        unpack_apalache(archive([("apalache/lib/apalache.jar", lacking.getvalue())]), short)
        try:
            take_modules(short)
            fails.append("a jar without Variants.tla gives a release that holds its modules")
        except Missing:
            pass
        try:
            unpack_apalache(archive([("apalache/../escape", b"x")]), os.path.join(work, "bad"))
            fails.append("a member outside the release is unpacked")
        except Missing:
            pass
        if os.path.exists(os.path.join(work, "escape")) or os.path.exists(os.path.join(work, "bad")):
            fails.append("a refused archive left files behind")
    finally:
        shutil.rmtree(work, ignore_errors=True)
    for f in fails:
        print("FAIL %s" % f)
    print("formal_tools selftest: %d failure(s)" % len(fails))
    return 1 if fails else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--install", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--cache", help="the cache directory (default SCE_FORMAL_CACHE, else %s)"
                    % DEFAULT_CACHE)
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        install(args.cache)
    except (Missing, OSError) as e:
        print("formal_tools: FAIL %s" % e, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
