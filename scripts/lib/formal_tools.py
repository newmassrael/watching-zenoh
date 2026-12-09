#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4980 (no register item) -- where wz's formal checks find the TLA+ tools SCE's judge pins.

    formal_tools.py --install [--cache DIR]
    formal_tools.py --store java|tlc --prefix DIR
    formal_tools.py --check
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
runtime). `--store` installs one of them into the directory the store gives it, by the pins of
`scripts/formal-tools.json`: bx reads a tool's version from a file of this repository, and the
toolchain is a file of the SCE submodule, so those two entries are copied there and `--check` holds
each to the toolchain's. Java is taken from an option, JAVA or JAVA_HOME, else the store's runtime,
else the machine's; TLC from an option or TLA2TOOLS_JAR, else the store's, else the cache.

`--selftest` reads the toolchain, and checks the admission, the unpacking, the store's
installations and the copied pins on literals.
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


def fetch(url):
    with urllib.request.urlopen(url, timeout=300) as r:
        return r.read()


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


def store_install(name, prefix, pins, get):
    """Install the tool `name` of `pins` into `prefix`, which must be absent or an empty directory,
    as a build machine's store gives it: the Java runtime's tree, or TLC's jar with `bin/tlc`.
    What is at `prefix` is a whole installation or nothing. `get(url)` returns a release's bytes
    (`fetch` for the command)."""
    if name not in STORE_TOOLS:
        raise Missing("no store tool %r; the store keeps %s" % (name, ", ".join(STORE_TOOLS)))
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


def pin_findings(pins=STORE_PINS, chain=TOOLCHAIN):
    """The copied pins against the toolchain's: each store tool's entry is the toolchain's whole."""
    out = []
    copied = toolchain(pins)
    pinned_by_sce = toolchain(chain)
    for name in STORE_TOOLS:
        if copied.get(name) != pinned_by_sce.get(name):
            out.append("%s pins %s as %r, and the toolchain SCE pins it as %r: copy the "
                       "toolchain's entry" % (os.path.relpath(pins, REPO), name, copied.get(name),
                                              pinned_by_sce.get(name)))
    extra = sorted(set(copied) - set(STORE_TOOLS))
    if extra:
        out.append("%s pins %s, which no store tool is" % (os.path.relpath(pins, REPO), extra))
    return out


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


def _selftest_store(work):
    """The store's installations and the copied pins, on literals: no network and no process."""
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
    chain = os.path.join(work, "toolchain.json")

    def write_pins(path, java_sha):
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"java": {"version": "9.9.9+1", "url": "u:java", "sha256": java_sha},
                       "tlc": {"version": "8.8", "url": "u:tlc",
                               "sha256": hashlib.sha256(jar_bytes).hexdigest()}}, f)

    write_pins(pins, hashlib.sha256(runtime).hexdigest())
    got = {"u:java": runtime, "u:tlc": jar_bytes}.get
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
    for what, call in (("a place that holds something",
                        lambda: store_install("tlc", tlc, pins, got)),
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
    write_pins(chain, hashlib.sha256(runtime).hexdigest())
    write_pins(pins, hashlib.sha256(runtime).hexdigest())
    if pin_findings(pins, chain):
        fails.append("pins copied whole are a finding: %s" % pin_findings(pins, chain))
    write_pins(pins, "0" * 64)
    moved = pin_findings(pins, chain)
    if len(moved) != 1 or "pins java" not in moved[0]:
        fails.append("a copied pin that differs is not the one finding: %s" % moved)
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
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--cache", help="the cache directory (default SCE_FORMAL_CACHE, else %s)"
                    % DEFAULT_CACHE)
    ap.add_argument("--prefix", help="the store's directory of the tool (--store)")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.check:
        try:
            found = pin_findings()
        except Missing as e:
            print("formal_tools: no verdict: %s" % e, file=sys.stderr)
            return 2
        for f in found:
            print("formal_tools: FAIL %s" % f, file=sys.stderr)
        if not found:
            print("formal_tools: %s pins %s as the toolchain does"
                  % (os.path.relpath(STORE_PINS, REPO), ", ".join(STORE_TOOLS)))
        return 1 if found else 0
    if args.store and not args.prefix:
        ap.error("--store takes --prefix DIR")
    try:
        if args.store:
            store_install(args.store, args.prefix, STORE_PINS, fetch)
            return 0
        install(args.cache)
    except (Missing, OSError) as e:
        print("formal_tools: FAIL %s" % e, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
