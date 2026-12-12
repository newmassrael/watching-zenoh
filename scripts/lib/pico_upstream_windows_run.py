#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R<landing> (no register item) -- zenoh-pico's own programs on the release DLL, made on a Windows
machine bx places the run on (bx.toml `[commands.pico-upstream-windows]`).

    pico_upstream_windows_run.py --run OUT
    pico_upstream_windows_run.py --selftest

`--run` makes in OUT what the Platform workflow's `package-windows` and `pico-upstream-windows` jobs
make on a hosted runner, one width: the pinned CMake and Kconfig interpreter in a venv of the run
(`OUT/venv`, by the hashes `scripts/requirements-cmake-windows.txt` and
`scripts/requirements-kconfig.txt` pin), the host held to the pinned MSVC toolset and CMake
(`pico_windows_package.py --pinned-toolchain`), the release package of the profile
`host-peer-ext-admin` without `std` (`--build`, in `OUT/package`), its regression test (`--test`),
and zenoh-pico's programs on it through the stock zenohd of the pin (`pico_upstream_programs.py
--package --zenohd`), each verdict line also written to `OUT/report/summary.md`.

The width and the programs come from the caller's environment, since a declared command takes no
arguments: `WZ_PICO_ARCH` (`x64`, the default, or `x86`) and `WZ_PICO_PROGRAMS`, the arguments of
`pico_upstream_programs.py` after the package and the router, split as a shell splits words
(`--only tests/z_perf_tx --no-control --measure 3 --measure-bound 900`); the run names the package and
the router itself, so those two are refused there.

The router is the stock Windows release of zenoh at the version `scripts/build-zenohd.sh` pins, which
bx installs as `[platform.windows.tools.zenohd]` (`ZENOHD_PLACE`, held to that table by the
selftest). The hosted job builds the same release from its source with `cargo install`; a build
machine of the fleet takes the release's own binary, pinned by its digest, rather than build a
router on every machine. Exit: the programs' status; 2 on a refusal before them.
"""

from __future__ import annotations

import argparse
import os
import pathlib
import re
import shlex
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
LIB = ROOT / "scripts" / "lib"
#: The release profile whose package without `std` the hosted job runs the programs on.
PROFILE = "host-peer-ext-admin"
ARCHES = ("x64", "x86")
#: The arguments the run gives `pico_upstream_programs.py` itself.
OWN_ARGUMENTS = ("--package", "--zenohd", "--host-library")
REQUIREMENTS = ("scripts/requirements-cmake-windows.txt", "scripts/requirements-kconfig.txt")
#: The licence the package ships, as the package action gives it (the packages are the core's own).
LICENSING = ("--license-file", "LICENSE", "--license-file", "LICENSE-COMMERCIAL.md", "--notice-name", "watching-zenoh",
             "--spdx-id", "LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial",
             "--copyright", "Copyright (c) 2026 newmassrael")
#: Where bx's tool store keeps the router, under the account's home (`[platform.windows.tools.zenohd]`).
ZENOHD_PLACE = ".local/share/zenohd-{version}/zenohd.exe"
ZENOHD_VERSION_RE = re.compile(r'^ZENOHD_VERSION="\$\{ZENOHD_VERSION:-([0-9]+\.[0-9]+\.[0-9]+)\}"', re.MULTILINE)


class Refusal(Exception):
    """The run cannot be made as asked."""


def zenohd_version(text: str) -> str:
    """The router's version `scripts/build-zenohd.sh`'s text pins."""
    found = ZENOHD_VERSION_RE.search(text)
    if found is None:
        raise Refusal("scripts/build-zenohd.sh pins no ZENOHD_VERSION default")
    return found.group(1)


def zenohd_path(version: str, home: pathlib.Path) -> pathlib.Path:
    return home / ZENOHD_PLACE.format(version=version)


def arch_of(env: dict) -> str:
    arch = env.get("WZ_PICO_ARCH", "") or "x64"
    if arch not in ARCHES:
        raise Refusal(f"WZ_PICO_ARCH is {' or '.join(ARCHES)}, not '{arch}'")
    return arch


def program_arguments(env: dict) -> list[str]:
    """The caller's arguments of the programs (`WZ_PICO_PROGRAMS`); one the run gives itself is refused."""
    words = shlex.split(env.get("WZ_PICO_PROGRAMS", ""))
    own = sorted({w.split("=", 1)[0] for w in words} & set(OWN_ARGUMENTS))
    if own:
        raise Refusal(f"WZ_PICO_PROGRAMS names {', '.join(own)}, which the run gives itself")
    return words


def package_zip(directory: pathlib.Path, arch: str) -> pathlib.Path:
    """The one package without `std` of `arch` that `--build` left in `directory`."""
    found = sorted(directory.glob(f"*-windows-{arch}-nostd-*.zip"))
    if len(found) != 1:
        raise Refusal(f"{directory} holds {len(found)} packages without std of {arch}, not one")
    return found[0]


def venv_python(venv: pathlib.Path) -> pathlib.Path:
    return venv / "Scripts" / "python.exe" if os.name == "nt" else venv / "bin" / "python"


def call(argv: list, env: dict) -> int:
    print(f"  pico-upstream-windows: {shlex.join(map(str, argv))}", flush=True)
    return subprocess.run([str(a) for a in argv], cwd=ROOT, env=env).returncode


def run(out: pathlib.Path) -> int:
    arch = arch_of(os.environ)
    programs = program_arguments(os.environ)
    if sys.platform != "win32":
        raise Refusal("the run makes a Windows package and runs its DLL: a Windows host makes it")
    zenohd = zenohd_path(zenohd_version((ROOT / "scripts" / "build-zenohd.sh").read_text(encoding="utf-8")),
                         pathlib.Path.home())
    if not zenohd.is_file():
        raise Refusal(f"no router at {zenohd}: bx installs it as [platform.windows.tools.zenohd]")
    venv = out / "venv"
    if not venv_python(venv).is_file() and call([sys.executable, "-m", "venv", venv], dict(os.environ)) != 0:
        raise Refusal(f"no venv could be made at {venv}")
    python = venv_python(venv)
    env = {**os.environ, "PATH": os.pathsep.join([str(python.parent), os.environ.get("PATH", "")])}
    if call([python, "-m", "pip", "install", "-q", "--require-hashes", "--no-deps",
             *[a for r in REQUIREMENTS for a in ("-r", r)]], env) != 0:
        raise Refusal("the pinned CMake and Kconfig interpreter did not install")
    if call([python, LIB / "pico_windows_package.py", "--pinned-toolchain"], env) != 0:
        raise Refusal("the host does not build with the pinned MSVC toolset and CMake")
    package = out / "package"
    if call([python, LIB / "pico_windows_package.py", "--build", package, "--profile", PROFILE, "--arch", arch,
             "--form", "single", *LICENSING], env) != 0:
        raise Refusal("the package did not build")
    built = package_zip(package, arch)
    if call([python, LIB / "pico_windows_package.py", "--test", built], env) != 0:
        raise Refusal("the package failed its regression test, so its DLL is not one a release ships")
    report = out / "report"
    report.mkdir(parents=True, exist_ok=True)
    env["GITHUB_STEP_SUMMARY"] = str(report / "summary.md")
    return call([python, LIB / "pico_upstream_programs.py", "--package", built, "--zenohd", zenohd, *programs], env)


def bx_tool_table(text: str, name: str) -> dict[str, str]:
    """The one-line string keys of bx.toml's `[platform.windows.tools.<name>]`, basic or literal."""
    lines = text.splitlines()
    header = f"[platform.windows.tools.{name}]"
    if header not in lines:
        return {}
    start = lines.index(header) + 1
    end = next((i for i in range(start, len(lines)) if lines[i].startswith("[")), len(lines))
    found = re.findall(r'^(\w+)\s*=\s*(?:"(.*)"|\'(.*)\')\s*$', "\n".join(lines[start:end]), re.MULTILINE)
    return {key: basic or literal for key, basic, literal in found}


def selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  pico-upstream-windows selftest FAIL: {name} {detail}", file=sys.stderr)

    pinned = zenohd_version((ROOT / "scripts" / "build-zenohd.sh").read_text(encoding="utf-8"))
    expect("the router's version is the one scripts/build-zenohd.sh pins", re.fullmatch(r"\d+\.\d+\.\d+", pinned), pinned)
    try:
        zenohd_version('ZENOHD_VERSION="1.10.2"\n')
        expect("a builder script with no default is refused", False)
    except Refusal:
        expect("a builder script with no default is refused", True)
    table = bx_tool_table((ROOT / "bx.toml").read_text(encoding="utf-8"), "zenohd")
    # Red when the run looks for the router where bx's tool store does not put it.
    read = re.search(table.get("version_pattern", "(?!)"), f'ZENOHD_VERSION="${{ZENOHD_VERSION:-{pinned}}}"')
    expect("the run's router is where bx.toml's [platform.windows.tools.zenohd] puts it, at the pinned version",
           table.get("path") == "~/" + ZENOHD_PLACE and table.get("version_file") == "scripts/build-zenohd.sh"
           and read is not None and read.group(1) == pinned, table)
    expect("the router's place is under the home bx installs it in",
           zenohd_path("1.10.2", pathlib.Path("/h")) == pathlib.Path("/h/.local/share/zenohd-1.10.2/zenohd.exe"))
    expect("the width is x64 unless the caller names x86",
           arch_of({}) == "x64" and arch_of({"WZ_PICO_ARCH": ""}) == "x64" and arch_of({"WZ_PICO_ARCH": "x86"}) == "x86")
    try:
        arch_of({"WZ_PICO_ARCH": "arm64"})
        expect("another width is refused", False)
    except Refusal:
        expect("another width is refused", True)
    expect("the caller's arguments are split as a shell splits them",
           program_arguments({"WZ_PICO_PROGRAMS": "--only tests/z_perf_tx --no-control --measure 3 --measure-bound 900"})
           == ["--only", "tests/z_perf_tx", "--no-control", "--measure", "3", "--measure-bound", "900"]
           and program_arguments({}) == [])
    for word in ("--zenohd x.exe", "--package=p.zip", "--host-library p"):
        try:
            program_arguments({"WZ_PICO_PROGRAMS": word})
            expect(f"an argument the run gives itself is refused ({word})", False)
        except Refusal:
            expect(f"an argument the run gives itself is refused ({word})", True)
    with tempfile.TemporaryDirectory() as tmp:
        d = pathlib.Path(tmp)
        (d / "wz-pico-1.0-windows-x64-nostd-single.zip").write_bytes(b"")
        (d / "wz-pico-1.0-windows-x86-nostd-single.zip").write_bytes(b"")
        (d / "wz-pico-1.0-windows-x64-std-single.zip").write_bytes(b"")
        expect("the package of the width without std is found among the others",
               package_zip(d, "x64").name == "wz-pico-1.0-windows-x64-nostd-single.zip")
        (d / "wz-pico-1.1-windows-x64-nostd-single.zip").write_bytes(b"")
        try:
            package_zip(d, "x64")
            expect("two packages of one width are refused", False)
        except Refusal:
            expect("two packages of one width are refused", True)
    for name in ("python", "rust", "zenohd"):
        expect(f"bx.toml declares the Windows tool {name} the run needs, for this run",
               "pico_upstream_windows_run.py" in (ROOT / "bx.toml").read_text(encoding="utf-8")
               and bool(bx_tool_table((ROOT / "bx.toml").read_text(encoding="utf-8"), name)))
    print(f"  pico-upstream-windows selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="zenoh-pico's programs on the release DLL on a Windows host (module doc).")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--run", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--selftest", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        return run(args.run.absolute())
    except (Refusal, OSError) as err:
        print(f"  pico-upstream-windows REFUSED: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
