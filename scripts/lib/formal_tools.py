#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- where wz's formal checks find the TLA+ tools SCE's judge pins.

    formal_tools.py --install [--cache DIR]
    formal_tools.py --store java|tlc [--prefix DIR]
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

A build machine is given the Java runtime and TLC the trace checker runs on as tools of its store
(`[tools.jre]` and `[tools.tlc]` of bx.toml), each at the place SCE's own declaration gives its
runtime: `~/.local/jre/<version>` (the release's tree, `bin/java`) and `~/.local/tlc/<version>`
(`tla2tools.jar`, and `bin/tlc`, which answers `--version` by itself and runs the jar on that
runtime). `--store` installs one of them into the directory the store gives it (`--prefix`), else
into the place the store links it, which a machine without bx's store (a hosted runner) is given
so, by the pins of `scripts/formal-tools.json`: bx reads a tool's version from a file of this repository, and the
toolchain is a file of the SCE submodule, so those two entries are copied there, and
`sce_pin_copies.py --check` holds each to the toolchain's. Java is taken from an option, JAVA or JAVA_HOME, else the store's runtime,
else the machine's; TLC from an option or TLA2TOOLS_JAR, else the store's, else the cache.

`--selftest` reads the toolchain, and checks the admission, the unpacking, the store's
installations on literals.
"""

import argparse
import hashlib
import http.client
import io
import json
import os
import shutil
import sys
import tarfile
import tempfile
import time
import urllib.error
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
#: The pins of the tools a build machine's store keeps, copied from the toolchain (see above).
STORE_PINS = os.path.join(REPO, "scripts", "formal-tools.json")
STORE_TOOLS = ("java", "tlc")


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


def store_place(name, pins=STORE_PINS):
    """Where a build machine's store links the tool `name` (`java` or `tlc`) of its pin."""
    place = {"java": "jre", "tlc": "tlc"}[name]
    return os.path.join(os.path.expanduser("~"), ".local", place, pinned(name, pins)["version"])


def store_prefix(name, prefix=None, pins=STORE_PINS):
    """The directory `--store` installs `name` into: the one bx's store gives, else the place it
    links the tool, where the readers above look on a machine bx's store does not keep."""
    return prefix or store_place(name, pins)


def tlc_wrapper(tlc_version, java_version):
    """The program `bin/tlc` of the store's TLC: it answers `--version` by itself, so a check of
    the installation starts no JVM, and runs the jar beside it on the store's Java runtime."""
    return ("#!/bin/sh\n"
            "# Written by formal_tools.py --store tlc: TLC %s on the Java runtime %s.\n"
            "if [ \"$1\" = --version ]; then\n"
            "    echo \"tlc %s\"\n"
            "    exit 0\n"
            "fi\n"
            "here=\"$(dirname \"$(readlink -f \"$0\")\")/..\"\n"
            "exec \"$HOME/.local/jre/%s/bin/java\" -cp \"$here/tla2tools.jar\" tlc2.TLC \"$@\"\n"
            % (tlc_version, java_version, tlc_version, java_version))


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
    stored = os.path.join(store_place("java"), "bin", "java")
    if os.path.exists(stored):
        return stored
    found = shutil.which("java")
    if not found:
        raise Missing("no java: give --java, JAVA or JAVA_HOME, or put java on PATH")
    return found


def tlc_jar_path(cache=None):
    return os.path.join(cache_dir(cache), "tla2tools-%s.jar" % pinned("tlc")["version"])


def find_tlc_jar(option=None, cache=None):
    """The tla2tools.jar of the TLC release the toolchain pins."""
    for cand in (option, os.environ.get("TLA2TOOLS_JAR"),
                 os.path.join(store_place("tlc"), "tla2tools.jar"), tlc_jar_path(cache)):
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


#: How often `fetch` asks for a release, and how long it waits before asking the second time; each
#: wait after is twice the one before (2, 4, 8 s): a release host's passing failure is not the
#: tool's, and four asks over 14 s outlast one without holding a job on a host that is down.
FETCH_TRIES = 4
FETCH_FIRST_WAIT = 2.0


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
        print("formal_tools: %s failed (%s), asking again in %g s (%d of %d)"
              % (url, why, wait, ask + 1, tries), file=sys.stderr)
        sleep(wait)
        wait *= 2
    raise AssertionError("unreachable: the last ask returns or raises")


def unpack_apalache(data, dest):
    """Unpack the Apalache release into `dest`: `unpack_release`, holding no link."""
    unpack_release(data, dest, "the Apalache archive", links=False)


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


def kept_tlc(prefix, pins):
    """Whether `prefix` holds the whole TLC installation of `pins`, as a restored cache gives it:
    its jar is admitted again by the pinned digest, so one of another digest raises Missing."""
    jar = os.path.join(prefix, "tla2tools.jar")
    program = os.path.join(prefix, "bin", "tlc")
    if not (os.path.isfile(jar) and os.path.isfile(program)):
        return False
    entry = pinned("tlc", pins)
    with open(jar, "rb") as f:
        admit(f.read(), entry["sha256"], jar)
    with open(program, encoding="utf-8") as f:
        wrapper = f.read()
    return (wrapper == tlc_wrapper(entry["version"], pinned("java", pins)["version"])
            and os.access(program, os.X_OK))


def store_install(name, prefix, pins, get):
    """Install the tool `name` of `pins` into `prefix`, which must be absent or an empty directory,
    as a build machine's store gives it: the Java runtime's tree, or TLC's jar with `bin/tlc`.
    What is at `prefix` is a whole installation or nothing. A TLC installation already there whose
    jar the pin admits is kept (`kept_tlc`), and nothing is fetched. `get(url)` returns a
    release's bytes (`fetch` for the command)."""
    if name not in STORE_TOOLS:
        raise Missing("no store tool %r; the store keeps %s" % (name, ", ".join(STORE_TOOLS)))
    if name == "tlc" and kept_tlc(prefix, pins):
        print("formal_tools: tlc %s kept at %s" % (pinned("tlc", pins)["version"], prefix))
        return
    if os.path.exists(prefix) and (not os.path.isdir(prefix) or os.listdir(prefix)):
        raise Missing("%s holds something; a store's place is absent or empty" % prefix)
    entry = pinned(name, pins)
    data = admit(get(entry["url"]), entry["sha256"], entry["url"])
    parent = os.path.dirname(os.path.abspath(prefix))
    os.makedirs(parent, exist_ok=True)
    if name == "java":
        unpack_release(data, prefix, "the Java runtime archive", links=True)
        if not os.path.isfile(os.path.join(prefix, "bin", "java")):
            shutil.rmtree(prefix, ignore_errors=True)
            raise Missing("the Java runtime archive holds no bin/java")
    else:
        tmp = tempfile.mkdtemp(prefix="wz-tlc-", dir=parent)
        try:
            with open(os.path.join(tmp, "tla2tools.jar"), "wb") as f:
                f.write(data)
            os.makedirs(os.path.join(tmp, "bin"))
            program = os.path.join(tmp, "bin", "tlc")
            with open(program, "w", encoding="utf-8") as f:
                f.write(tlc_wrapper(entry["version"], pinned("java", pins)["version"]))
            os.chmod(program, 0o755)
            if os.path.isdir(prefix):
                os.rmdir(prefix)
            os.replace(tmp, prefix)
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
    print("formal_tools: %s %s installed at %s" % (name, entry["version"], prefix))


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
    opener, asked = host([urllib.error.URLError("reset"), status(503), b"jar"])
    if asking("u:x", opener, waits.append, tries=4, first_wait=2.0) != b"jar" \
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
    opener, asked = host([status(404), b"jar"])
    try:
        asking("u:x", opener, waits.append, tries=4, first_wait=2.0)
        fails.append("fetch returned after a 404")
    except urllib.error.HTTPError:
        if len(asked) != 1 or waits:
            fails.append("fetch asked again after a 404")
    return fails


def _selftest_store(work):
    """The store's installations, on literals: no network and no process."""
    fails = []
    jar_bytes = b"tla2tools"
    runtime = io.BytesIO()
    with tarfile.open(fileobj=runtime, mode="w:gz") as tar:
        for member, body in (("jre-x/bin/java", b"#!/bin/sh\n"), ("jre-x/lib/modules", b"m")):
            info = tarfile.TarInfo(member)
            info.size, info.mode = len(body), 0o755
            tar.addfile(info, io.BytesIO(body))
        link = tarfile.TarInfo("jre-x/legal/LICENSE")
        link.type, link.linkname = tarfile.SYMTYPE, "../lib/modules"
        tar.addfile(link)
    runtime = runtime.getvalue()
    pins = os.path.join(work, "pins.json")

    def write_pins(path, java_sha):
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"java": {"version": "9.9.9+1", "url": "u:java", "sha256": java_sha},
                       "tlc": {"version": "8.8", "url": "u:tlc",
                               "sha256": hashlib.sha256(jar_bytes).hexdigest()}}, f)

    write_pins(pins, hashlib.sha256(runtime).hexdigest())
    got = {"u:java": runtime, "u:tlc": jar_bytes}.get
    # Red if a store's directory given is not taken, or none given is not the place the readers
    # look (`store_place`), at the pin's version.
    if (store_prefix("tlc", "/given", pins) != "/given"
            or store_prefix("tlc", None, pins) != os.path.join(os.path.expanduser("~"), ".local", "tlc", "8.8")
            or store_prefix("java", None, pins) != os.path.join(os.path.expanduser("~"), ".local", "jre", "9.9.9+1")):
        fails.append("--store does not install where it is told, else where the store links the tool")
    tlc = os.path.join(work, "store", "tlc")
    store_install("tlc", tlc, pins, got)
    program = os.path.join(tlc, "bin", "tlc")
    with open(os.path.join(tlc, "tla2tools.jar"), "rb") as f:
        if f.read() != jar_bytes:
            fails.append("the store's TLC does not hold the admitted jar")
    with open(program, encoding="utf-8") as f:
        text = f.read()
    if (not os.access(program, os.X_OK) or 'echo "tlc 8.8"' not in text
            or '"$HOME/.local/jre/9.9.9+1/bin/java" -cp "$here/tla2tools.jar" tlc2.TLC' not in text):
        fails.append("bin/tlc does not answer its version and run the jar on the store's runtime")
    jre = os.path.join(work, "store", "jre")
    os.makedirs(jre)
    store_install("java", jre, pins, got)
    if (not os.access(os.path.join(jre, "bin", "java"), os.X_OK)
            or os.readlink(os.path.join(jre, "legal", "LICENSE")) != "../lib/modules"):
        fails.append("the store's runtime is not the archive's tree, its link inside it kept")
    busy = os.path.join(work, "store", "busy")
    os.makedirs(busy)
    with open(os.path.join(busy, "other"), "w", encoding="utf-8") as f:
        f.write("x")
    for what, call in (("a place that holds something",
                        lambda: store_install("tlc", busy, pins, got)),
                       ("a digest the pin does not name",
                        lambda: store_install("tlc", os.path.join(work, "store", "t2"), pins,
                                              {"u:tlc": b"other"}.get)),
                       ("a tool the store does not keep",
                        lambda: store_install("apalache", os.path.join(work, "store", "a"), pins,
                                              got))):
        try:
            call()
            fails.append("%s is installed" % what)
        except Missing:
            pass
    if os.path.exists(os.path.join(work, "store", "t2")):
        fails.append("a refused installation left its place behind")

    def unreachable(url):
        raise OSError("fetched %s for an installation already kept" % url)

    # Red if a whole installation of the pin, as a restored cache gives it, is fetched again or
    # refused.
    try:
        store_install("tlc", tlc, pins, unreachable)
    except (Missing, OSError) as e:
        fails.append("a kept TLC of the pin is not kept: %s" % e)
    # Red if a kept jar the pinned digest does not name is used, or the installation is let pass.
    with open(os.path.join(tlc, "tla2tools.jar"), "wb") as f:
        f.write(b"another jar")
    try:
        store_install("tlc", tlc, pins, got)
        fails.append("a kept TLC whose jar the pin does not name is kept")
    except Missing:
        pass
    escaping = io.BytesIO()
    with tarfile.open(fileobj=escaping, mode="w:gz") as tar:
        link = tarfile.TarInfo("jre-x/bin/java")
        link.type, link.linkname = tarfile.SYMTYPE, "../../../etc/passwd"
        tar.addfile(link)
    write_pins(pins, hashlib.sha256(escaping.getvalue()).hexdigest())
    try:
        store_install("java", os.path.join(work, "store", "j2"), pins,
                      {"u:java": escaping.getvalue()}.get)
        fails.append("a runtime whose link leaves its tree is installed")
    except Missing:
        pass
    return fails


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
        fails += _selftest_store(work)
        fails += _selftest_fetch()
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
    mode.add_argument("--store", choices=STORE_TOOLS)
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--cache", help="the cache directory (default SCE_FORMAL_CACHE, else %s)"
                    % DEFAULT_CACHE)
    ap.add_argument("--prefix", help="the store's directory of the tool (--store; default the "
                    "place the store links it, ~/.local/jre/<version> or ~/.local/tlc/<version>)")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        if args.store:
            store_install(args.store, store_prefix(args.store, args.prefix), STORE_PINS, fetch)
            return 0
        install(args.cache)
    except (Missing, OSError) as e:
        print("formal_tools: FAIL %s" % e, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    import pathlib
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
