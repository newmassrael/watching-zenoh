#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- where wz's formal checks find the TLA+ tools SCE's judge pins.

    formal_tools.py --place java|tlaps|tlc
    formal_tools.py --selftest

One supply path for the reader of a TLA+ module in this tree that is not SCE's judge
(`api_trace_check.py`): the Java and the TLC that the toolchain of the SCE revision wz pins names
(`vendor/sce/sce-build/src/formal/toolchain.json`), at the places the judge keeps its own:
`~/.local/jdk/<version>` (a JDK's tree, `bin/java`) and `~/.local/tlc/<commit>` (`tla2tools.jar`,
the digest its build gave it in `tla2tools.jar.sha256`, and `bin/tla2tools`, which answers
`--version` while the jar is that one). The prover of the TLAPS proofs (`tlaps_proofs.py`) is the
TLAPS of that toolchain at `~/.local/tlaps/<version>`: `bin/tlaps`, which runs its tlapm with the
back ends of its build, and the z3 among them (`lib/tlapm/backends/bin/z3`). `--place` prints one
of these places.

This module installs neither. The one procedure that does is SCE's installer
(`vendor/sce/sce-build/src/formal/install_tool.sh`), which fetches what a pin names, admits it by
its digest and builds TLC from the source of the commit the pin names: a build machine's store
runs it (`[tools.jdk]`, `[tools.tlc]` and `[tools.tlaps]` of bx.toml), Layer FM has the judge run it,
and the hosted lane that runs the checker's selftest runs it at the place `--place tlc` prints.

Java is taken from an option, JAVA or JAVA_HOME, else that place, else the machine's: TLC runs on
any Java from 11. TLC is taken from an option or TLA2TOOLS_JAR, else that place, where a jar other
than the one its build recorded is refused; no other jar of the machine is read, so a checkout of
another version is never used by accident. TLAPS is taken from its place alone: a tlapm or a z3 on
PATH is another build, whose verdict on a module can differ from the pinned one's, so none is read.

`--selftest` reads the toolchain, and checks the places and the admission on literals.
"""

import argparse
import hashlib
import json
import os
import shutil
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
FORMAL = os.path.join("vendor", "sce", "sce-build", "src", "formal")
TOOLCHAIN = os.path.join(REPO, FORMAL, "toolchain.json")
#: SCE's installer of the tools, as a person runs it from the repository's root.
INSTALLER = os.path.join(FORMAL, "install_tool.sh")
#: The directory under ~/.local each tool's versions are kept in, as SCE's judge keeps them.
PLACES = {"java": "jdk", "tlaps": "tlaps", "tlc": "tlc"}
TLC_JAR = "tla2tools.jar"
#: The program of a TLAPS place, and the z3 its build carries, relative to the place.
TLAPS_TOOL = os.path.join("bin", "tlaps")
TLAPS_Z3 = os.path.join("lib", "tlapm", "backends", "bin", "z3")


class Missing(Exception):
    """A tool this check needs is not where the supply path looks: the check gives no verdict."""


def toolchain(path=TOOLCHAIN):
    try:
        with open(path, "r", encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError) as e:
        raise Missing("cannot read the toolchain SCE pins (%s): %s" % (path, e))


def version(name, path=TOOLCHAIN):
    """The version the toolchain pins `name` at."""
    entry = toolchain(path).get(name)
    if not isinstance(entry, dict) or not isinstance(entry.get("version"), str):
        raise Missing("the toolchain pins no %s" % name)
    return entry["version"]


def place(name, home=None, path=TOOLCHAIN):
    """The directory the tool `name` (a key of PLACES) of its pin is kept in under `home`."""
    home = home or os.path.expanduser("~")
    return os.path.join(home, ".local", PLACES[name], version(name, path))


def find_java(option=None):
    for cand in (option, os.environ.get("JAVA")):
        if cand:
            return cand
    home = os.environ.get("JAVA_HOME")
    if home:
        exe = os.path.join(home, "bin", "java.exe" if os.name == "nt" else "java")
        if os.path.exists(exe):
            return exe
    kept = os.path.join(place("java"), "bin", "java")
    if os.path.exists(kept):
        return kept
    found = shutil.which("java")
    if not found:
        raise Missing("no java: give --java, JAVA or JAVA_HOME, or put java on PATH")
    return found


def admit(jar):
    """Refuse a jar that is not the one its build recorded the digest of beside it."""
    record = jar + ".sha256"
    try:
        with open(record, "r", encoding="utf-8") as f:
            recorded = f.read().split()
        with open(jar, "rb") as f:
            got = hashlib.sha256(f.read()).hexdigest()
    except OSError as e:
        raise Missing("cannot admit %s: %s" % (jar, e))
    if recorded != [got, os.path.basename(jar)]:
        raise Missing("%s has SHA-256 %s, which %s does not record" % (jar, got, record))
    return jar


def find_tlc_jar(option=None, home=None, path=TOOLCHAIN):
    """The tla2tools.jar of the TLC the toolchain pins."""
    for cand in (option, os.environ.get("TLA2TOOLS_JAR")):
        if cand and os.path.isfile(cand):
            return cand
    kept = place("tlc", home, path)
    jar = os.path.join(kept, TLC_JAR)
    if os.path.isfile(jar):
        return admit(jar)
    raise Missing("no %s of TLC %s: give --tla2tools or TLA2TOOLS_JAR, or run: bash %s tlc %s"
                  % (TLC_JAR, version("tlc", path), INSTALLER, kept))


def _runnable(path):
    return os.path.isfile(path) and os.access(path, os.X_OK)


def find_tlaps(home=None, path=TOOLCHAIN):
    """The program `bin/tlaps` of the TLAPS the toolchain pins, and the z3 beside its tlapm."""
    kept = place("tlaps", home, path)
    tool = os.path.join(kept, TLAPS_TOOL)
    z3 = os.path.join(kept, TLAPS_Z3)
    for what, exe in (("program", tool), ("z3", z3)):
        if not _runnable(exe):
            raise Missing("no %s of TLAPS %s at %s: have bx build it (`bx --prepare-tools`), or run: "
                          "bash %s tlaps %s <scratch>" % (what, version("tlaps", path), exe, INSTALLER, kept))
    return tool, z3


def _selftest_tlaps(work, pins):
    """The prover is found at its place and nowhere else, on literals."""
    fails = []
    kept = place("tlaps", work, pins)
    # Red if the prover is looked for elsewhere than where SCE's installer puts it.
    if kept != os.path.join(work, ".local", "tlaps", "1.0+abc"):
        fails.append("the place of TLAPS is not the one SCE's installer keeps it at")
    # A tlapm and a z3 on PATH are another build: red if either is taken for the pinned one.
    other = os.path.join(work, "path")
    os.makedirs(other)
    for name in ("tlapm", "tlaps", "z3"):
        exe = os.path.join(other, name)
        with open(exe, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\n")
        os.chmod(exe, 0o755)
    given = os.environ.get("PATH", "")
    os.environ["PATH"] = other + os.pathsep + given

    def refused(what, said):
        try:
            find_tlaps(work, pins)
            fails.append("%s is taken" % what)
        except Missing as e:
            if said not in str(e):
                fails.append("%s is refused as %r" % (what, str(e)))

    try:
        refused("an absent TLAPS, with a tlapm on PATH", "no program of TLAPS 1.0+abc")
        tool = os.path.join(kept, TLAPS_TOOL)
        z3 = os.path.join(kept, TLAPS_Z3)
        os.makedirs(os.path.dirname(tool))
        with open(tool, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\n")
        refused("a program that cannot run", "no program of TLAPS")
        os.chmod(tool, 0o755)
        refused("a TLAPS without its z3, with a z3 on PATH", "no z3 of TLAPS")
        os.makedirs(os.path.dirname(z3))
        with open(z3, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\n")
        os.chmod(z3, 0o755)
        try:
            if find_tlaps(work, pins) != (tool, z3):
                fails.append("the pinned TLAPS found is not the one at its place")
        except Missing as e:
            fails.append("the pinned TLAPS is refused: %s" % e)
    finally:
        os.environ["PATH"] = given
    return fails


def _selftest_places(work):
    """The places and the admission, on literals."""
    fails = []
    pins = os.path.join(work, "toolchain.json")
    with open(pins, "w", encoding="utf-8") as f:
        json.dump({"java": {"version": "9.9.9+1"}, "tlc": {"version": "0" * 40},
                   "tlaps": {"version": "1.0+abc"}, "other": "no entry"}, f)
    # Red if a tool is looked for elsewhere than where the judge's installer puts it.
    if (place("java", work, pins) != os.path.join(work, ".local", "jdk", "9.9.9+1")
            or place("tlc", work, pins) != os.path.join(work, ".local", "tlc", "0" * 40)):
        fails.append("a tool's place is not the one SCE's judge keeps it at")
    for what in ("absent", "other"):
        try:
            version(what, pins)
            fails.append("a toolchain with no entry %r gives a version" % what)
        except Missing:
            pass
    kept = place("tlc", work, pins)
    jar = os.path.join(kept, TLC_JAR)

    def found():
        return find_tlc_jar(None, work, pins)

    def refused(what, said):
        try:
            found()
            fails.append("%s is taken" % what)
        except Missing as e:
            if said not in str(e):
                fails.append("%s is refused as %r" % (what, str(e)))

    refused("an absent jar", "bash %s tlc %s" % (INSTALLER, kept))
    os.makedirs(kept)
    with open(jar, "wb") as f:
        f.write(b"jar")
    refused("a jar with no record", "cannot admit")
    with open(jar + ".sha256", "w", encoding="utf-8") as f:
        f.write("%s  %s\n" % (hashlib.sha256(b"jar").hexdigest(), TLC_JAR))
    try:
        if found() != jar:
            fails.append("the recorded jar is not the one found")
    except Missing as e:
        fails.append("the recorded jar is refused: %s" % e)
    with open(jar, "wb") as f:
        f.write(b"another jar")
    refused("a jar its build did not record", "does not record")
    return fails + _selftest_tlaps(work, pins)


def selftest():
    fails = []
    for name in sorted(PLACES):
        try:
            version(name)
        except Missing as e:
            fails.append(str(e))
    if not os.path.isfile(os.path.join(REPO, INSTALLER)):
        fails.append("no installer at %s" % INSTALLER)
    # The environment's own TLC is no part of what the cases below look at.
    given = os.environ.pop("TLA2TOOLS_JAR", None)
    work = tempfile.mkdtemp(prefix="wz-formal-tools-")
    try:
        fails += _selftest_places(work)
    finally:
        shutil.rmtree(work, ignore_errors=True)
        if given is not None:
            os.environ["TLA2TOOLS_JAR"] = given
    for f in fails:
        print("FAIL %s" % f)
    print("formal_tools selftest: %d failure(s)" % len(fails))
    return 1 if fails else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--place", choices=sorted(PLACES))
    mode.add_argument("--selftest", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        print(place(args.place))
    except Missing as e:
        print("formal_tools: FAIL %s" % e, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    import pathlib
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
