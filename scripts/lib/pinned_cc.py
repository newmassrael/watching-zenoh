#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the host C compiler a measured build is made with: the release
scripts/toolchain/cc/pin.json pins.

## Why one place

A run that builds C, or links through `cc`, and reads what it built against a reference, a receipt
or a baseline reads the compiler as much as the code: the machine's own `cc` differs from machine
to machine (a distribution's release, its patches and its configured defaults), and a reading of
another compiler is told apart by nothing but a version line. bx keeps the pinned release at
`~/<home>/<version>` (bx.toml `[platform.linux.tools.cc]`, its `prefix_link`) and places the runs
its `needed_by` names on a machine that holds it, but gives a run no variable that says where it
is. So the place is read here, from the pin, the one file that names it, and every such run asks
for it here.

## What a run is given

The directory of the pinned programs first on PATH, and CC and CXX naming its `cc` and `c++`. So
every program the run starts finds that compiler: a `cc` a script calls by name, cargo's linker
`cc`, cmake, and a build script's C compiler. binutils is installed into the same directory, so the
`ld`, `ld.bfd` and `as` it reaches are the pinned ones too.

## Refused by name

Where the program is not there, or does not say the pinned version, the run is refused with the
path and how bx builds the compiler; it is never given the machine's own `cc` instead, since that
reading would stand beside the others as if it were one of them.

## The pin a run is held to

`use` and `checked` read the pin of the tree this file is in, or the text of a pin they are given:
a run that builds another tree (an older one, which may not have the pin) under this tree's
compiler gives it this tree's pin, and runs this file's text in place of importing it.

Usage:
    pinned_cc.py --bin        the directory of the pinned compiler, checked
    pinned_cc.py --exports    the same, as `export` lines a shell evaluates
    pinned_cc.py --selftest
Exit 0; 2 when this machine has no pinned compiler (why on stderr); 64 on a usage error.
"""
from __future__ import annotations

import json
import os
import pathlib
import shlex
import subprocess
import sys
import tempfile
from collections.abc import Callable, Mapping

#: The keys of the pin this reads: the release, where under the home its entry is, the program,
#: and the first line that program prints for `--version` (`{version}` the release).
KEYS = ("version", "home", "program", "says")

#: The C++ driver beside `cc` in the entry (scripts/toolchain/cc/install.sh installs both).
CXX = "c++"

#: The variables a run is given, in the order they are exported.
GIVEN = ("PATH", "CC", "CXX")

PREPARE = ("`bx --prepare-tools` builds it on the machines this tree's runs go to, and "
           "`bx-provision <host> --tree <checkout> --apply` on one machine")

Run = Callable[..., "subprocess.CompletedProcess[str]"]


class Refused(Exception):
    """This machine has no pinned compiler, or its entry is not the release the pin names."""


def pin_file() -> pathlib.Path:
    """The pin of the tree this file is in. Read only when no pin text is given: a copy of this
    file run as text has no place of its own."""
    return pathlib.Path(__file__).resolve().parents[2] / "scripts" / "toolchain" / "cc" / "pin.json"


def read_pin(text: str) -> dict[str, str]:
    """The keys of the pin `text` this reads (`KEYS`), each a non-empty string; Refused otherwise."""
    try:
        pin = json.loads(text)
    except json.JSONDecodeError as e:
        raise Refused(f"the C compiler's pin is not JSON: {e}") from None
    if not isinstance(pin, dict):
        raise Refused("the C compiler's pin is not a JSON object")
    missing = [k for k in KEYS if not isinstance(pin.get(k), str) or not pin[k]]
    if missing:
        raise Refused(f"the C compiler's pin names no {', '.join(missing)}")
    return {k: pin[k] for k in KEYS}


def directory(pin: Mapping[str, str], home: pathlib.Path) -> pathlib.Path:
    """Where the pinned programs are under `home`: the entry's `bin`."""
    return home / pin["home"] / pin["version"] / "bin"


def checked(pin: Mapping[str, str], home: pathlib.Path, run: Run = subprocess.run) -> pathlib.Path:
    """The directory of the pinned programs under `home`, once its program has said the pinned
    version; Refused, naming the path and how bx builds it, where it is absent or says another."""
    where = directory(pin, home)
    program = where / pin["program"]
    if not program.is_file() or not os.access(program, os.X_OK):
        raise Refused(f"no pinned C compiler at {program} (release {pin['version']}, "
                      f"scripts/toolchain/cc/pin.json): {PREPARE}")
    try:
        said = run([str(program), "--version"], capture_output=True, text=True, check=False)
    except OSError as e:
        raise Refused(f"{program} does not run ({e}): {PREPARE}") from None
    first = (said.stdout.splitlines() or [""])[0].strip()
    want = pin["says"].replace("{version}", pin["version"])
    if said.returncode != 0 or first != want:
        raise Refused(f"{program} says {first!r} (exit {said.returncode}), not {want!r}, so it is not "
                      f"the pinned release: {PREPARE}")
    return where


def environment(base: Mapping[str, str], where: pathlib.Path, program: str = "cc") -> dict[str, str]:
    """`base` with the directory `where` first on PATH, once, and CC and CXX naming its programs.
    `base` itself is not changed."""
    rest = [p for p in base.get("PATH", "").split(os.pathsep) if p and p != str(where)]
    return {**base, "PATH": os.pathsep.join([str(where), *rest]),
            "CC": str(where / program), "CXX": str(where / CXX)}


def exports(env: Mapping[str, str]) -> str:
    """The `GIVEN` variables of `env` as `export` lines a shell evaluates."""
    return "".join(f"export {k}={shlex.quote(env[k])}\n" for k in GIVEN)


def pinned(pin_text: str | None = None, home: pathlib.Path | None = None,
           run: Run = subprocess.run) -> tuple[dict[str, str], pathlib.Path]:
    """The pin (this tree's unless `pin_text` is given) and the directory `checked` finds under
    `home` (the account's unless given)."""
    if pin_text is None:
        try:
            pin_text = pin_file().read_text(encoding="utf-8")
        except OSError as e:
            raise Refused(f"the C compiler's pin cannot be read: {e}") from None
    pin = read_pin(pin_text)
    return pin, checked(pin, pathlib.Path.home() if home is None else home, run)


def use(pin_text: str | None = None, home: pathlib.Path | None = None,
        run: Run = subprocess.run) -> pathlib.Path:
    """Give this process, and so every program it starts, the pinned compiler (`environment`);
    its directory. Refused as `checked` is, before anything is changed."""
    pin, where = pinned(pin_text, home, run)
    os.environ.update(environment(os.environ, where, pin["program"]))
    return where


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv not in (["--bin"], ["--exports"]):
        print(__doc__, file=sys.stderr)
        return 64
    try:
        pin, where = pinned()
    except Refused as e:
        print(f"pinned_cc: {e}", file=sys.stderr)
        return 2
    if argv == ["--bin"]:
        print(where)
    else:
        sys.stdout.write(exports(environment(os.environ, where, pin["program"])))
    return 0


def selftest() -> int:
    failed: list[str] = []

    def expect(what: str, ok: bool, detail: object = "") -> None:
        if not ok:
            failed.append(f"{what}: {detail}")

    pin_text = json.dumps({"version": "9.8.7", "home": ".local/gcc", "program": "cc",
                           "says": "cc (GCC) {version}", "sources": []})
    pin = read_pin(pin_text)

    def refusal(call: Callable[[], object]) -> str:
        try:
            call()
        except Refused as e:
            return str(e)
        return ""

    # Red if a pin that lacks a key were read: the place would be built from a missing part.
    expect("a pin with no home is refused by the key it lacks",
           "names no home" in refusal(lambda: read_pin(json.dumps({"version": "1", "program": "cc",
                                                                   "says": "x"}))))
    expect("a pin that is no JSON is refused", "not JSON" in refusal(lambda: read_pin("{")))
    expect("a pin that is a list is refused", "not a JSON object" in refusal(lambda: read_pin("[]")))
    expect("a pin is read to its keys alone", pin == {"version": "9.8.7", "home": ".local/gcc",
                                                     "program": "cc", "says": "cc (GCC) {version}"}, pin)

    def saying(line: str, code: int = 0) -> Run:
        def run(cmd: list[str], **_: object) -> subprocess.CompletedProcess[str]:
            return subprocess.CompletedProcess(cmd, code, stdout=line + "\nCopyright\n", stderr="")
        return run

    with tempfile.TemporaryDirectory() as tmp:
        home = pathlib.Path(tmp)
        where = home / ".local" / "gcc" / "9.8.7" / "bin"
        expect("the place is the entry's bin under the home", directory(pin, home) == where,
               directory(pin, home))
        # Red if an absent compiler passed: the run would build with the machine's own cc.
        absent = refusal(lambda: checked(pin, home, saying("cc (GCC) 9.8.7")))
        expect("an absent compiler is refused with its path and how bx builds it",
               str(where / "cc") in absent and "bx --prepare-tools" in absent, absent)
        where.mkdir(parents=True)
        program = where / "cc"
        program.write_text("#!/bin/sh\n", encoding="utf-8")
        program.chmod(0o644)
        expect("a compiler that cannot be run is refused",
               "no pinned C compiler" in refusal(lambda: checked(pin, home, saying("cc (GCC) 9.8.7"))))
        program.chmod(0o755)
        # Red if the version line were not held: a machine's own build at the path would pass.
        other = refusal(lambda: checked(pin, home, saying("cc (Ubuntu 9.8.7-1) 9.8.7")))
        expect("a compiler that says another release is refused, naming both lines",
               "'cc (Ubuntu 9.8.7-1) 9.8.7'" in other and "'cc (GCC) 9.8.7'" in other, other)
        expect("a compiler that fails to say its version is refused",
               "exit 1" in refusal(lambda: checked(pin, home, saying("cc (GCC) 9.8.7", 1))))

        def broken(cmd: list[str], **_: object) -> subprocess.CompletedProcess[str]:
            raise OSError("Exec format error")
        expect("a compiler that does not start is refused",
               "does not run" in refusal(lambda: checked(pin, home, broken)))
        expect("the pinned release is the directory of its programs",
               checked(pin, home, saying("cc (GCC) 9.8.7")) == where)

        base = {"PATH": f"/usr/bin{os.pathsep}{where}{os.pathsep}/bin", "CC": "clang", "HOME": tmp}
        env = environment(base, where)
        # Red if the directory went last: the machine's cc in /usr/bin would be found first.
        expect("the pinned directory is first on PATH, once",
               env["PATH"] == os.pathsep.join([str(where), "/usr/bin", "/bin"]), env["PATH"])
        expect("CC and CXX name the pinned programs over what the caller set",
               env["CC"] == str(where / "cc") and env["CXX"] == str(where / "c++"), env)
        expect("the caller's environment is left as it was", base["CC"] == "clang" and env["HOME"] == tmp)
        expect("an empty PATH becomes the directory alone",
               environment({}, where)["PATH"] == str(where))
        lines = exports({**env, "PATH": "/a b"}).splitlines()
        expect("the exports are the given variables, quoted for a shell",
               lines == ["export PATH='/a b'", f"export CC={where / 'cc'}", f"export CXX={where / 'c++'}"],
               lines)

        saved = dict(os.environ)
        try:
            os.environ["PATH"] = "/usr/bin"
            got = use(pin_text, home, saying("cc (GCC) 9.8.7"))
            again = use(pin_text, home, saying("cc (GCC) 9.8.7"))
            expect("use gives this process the pinned compiler, and a second use changes nothing",
                   got == again == where and os.environ["PATH"] == os.pathsep.join([str(where), "/usr/bin"])
                   and os.environ["CC"] == str(where / "cc"), os.environ.get("PATH"))
            os.environ["PATH"] = "/usr/bin"
            refused = refusal(lambda: use(pin_text, home, saying("cc (GCC) 1.0")))
            # Red if a refused use still moved PATH: the run would go on with a half-given compiler.
            expect("a refused use changes nothing", refused != "" and os.environ["PATH"] == "/usr/bin",
                   os.environ["PATH"])
        finally:
            os.environ.clear()
            os.environ.update(saved)

    for line in failed:
        print(f"pinned_cc: selftest FAILED: {line}", file=sys.stderr)
    if failed:
        return 1
    print("pinned_cc: selftest passed")
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
