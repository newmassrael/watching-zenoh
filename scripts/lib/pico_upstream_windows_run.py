#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R<landing> (no register item) -- zenoh-pico's own programs on the all-doors DLL, and its
Windows size rows, made on a Windows machine bx places the run on (bx.toml
`[commands.pico-upstream-windows]` and `[commands.pico-upstream-windows-measure]` for the programs,
`[commands.pico-size-windows]`, `[commands.pico-size-windows-st]` and
`[commands.pico-size-features-windows]` for the sizes), the split form's package built and tested there
(`[commands.pico-split-windows]`), the package built twice there and the two compared
(`[commands.pico-dll-repro-windows]`), the names its C calls read there (`[commands.pico-windows-c-names]`), the package library fuzzed there (`[commands.pico-fuzz-windows]`), and
the pico ABI performance matrix of one width measured there (`[commands.pico-perf-windows-x64]`,
`[commands.pico-perf-windows-x86]`).

    pico_upstream_windows_run.py --run OUT [--built DIR]
    pico_upstream_windows_run.py --build-into OUT
    pico_upstream_windows_run.py --run-measure OUT
    pico_upstream_windows_run.py --run-size OUT [--profile PROFILE]
    pico_upstream_windows_run.py --run-size-features OUT
    pico_upstream_windows_run.py --run-split OUT
    pico_upstream_windows_run.py --run-repro OUT
    pico_upstream_windows_run.py --run-c-names OUT
    pico_upstream_windows_run.py --run-fuzz OUT
    pico_upstream_windows_run.py --run-perf OUT --width x64|x86
    pico_upstream_windows_run.py --selftest

`--run` makes in OUT what the Platform workflow's `package-windows` and `pico-upstream-windows` jobs
make on a hosted runner, one width: the pinned CMake and Kconfig interpreter in a venv of the run
(`OUT/venv`, by the hashes `scripts/requirements-cmake-windows.txt` and
`scripts/requirements-kconfig.txt` pin), the host held to the pinned MSVC toolset and CMake
(`pico_windows_package.py --pinned-toolchain`), the package of the profile
`host-peer-ext-admin` without `std` (`--build`, in `OUT/package`), its regression test (`--test`),
and zenoh-pico's programs on it through the stock zenohd of the pin (`pico_upstream_programs.py
--package --zenohd`), each verdict line also written to `OUT/report/summary.md`.

`--build-into` makes the same package and tests it, then builds once zenoh-pico and every program the run
plays, against both libraries, in `OUT/programs` (`pico_upstream_programs.py --build-into`), and plays
nothing. That directory plays on any Windows machine, whatever it names its adapters and with no compiler
of its own, and is left as one file too, `OUT/programs-<width>.zip`, which bx brings back and sends on: a
`--run OUT --built DIR` plays the file of its width in DIR. Such a run, and one whose programs' arguments name
the directory itself (`WZ_PICO_PROGRAMS="--prebuilt DIR --only ..."`), builds no package, tests none and builds
nothing else, and is refused where the programs are not of this commit, of the width asked, of the pinned
toolchain, or not whole. So a split run makes and tests the package once, whatever its parts
(`[commands.pico-upstream-windows-programs]`, then `[commands.pico-upstream-windows-play]` once a part). Several
such runs, each of its own scenarios, play on one machine at once: each play holds ports and a multicast group
of its own, from a range the caller may give them (`--ports`, `--groups`).

The width and the programs come from the caller's environment, since a declared command takes no
arguments: `WZ_PICO_ARCH` (`x64`, the default, or `x86`) and `WZ_PICO_PROGRAMS`, the arguments of
`pico_upstream_programs.py` after the package and the router, split as a shell splits words
(`--only c11/z_sub`); the run names the package and the router itself, so those two are refused there.
`WZ_PICO_PROFILE_FILE` has a run that builds the package (`--run`, `--build-into`, `--run-split`) build
it of a profile kept outside this tree in place of `host-peer-ext-admin`: the place
`python3 scripts/lib/profile_input.py --carry PATH --abi pico` printed, whose file bx sends as the declared input
`profile-file`, so the package a repository that keeps it builds is judged by its regression test here. A run
that builds no package of it (a size, a fuzzed library, a play of programs built before) refuses it. What they
get wrong that needs no library to tell (a scenario of no such name, ports, groups) is refused before anything is
installed or built (`pico_upstream_programs.py --check-arguments`).

`--run` judges the library: its verdict is the programs' verdicts, and it takes no `--measure` or
`--measure-bound`, since a time read beside another run on a shared machine is no measurement.
`--run-measure` is the same run of a measurement (`--only` and `--measure` required:
`--only tests/z_perf_tx --no-control --measure 3 --measure-bound 900`), which bx places on a
measurement machine alone (`only_on = ["measure"]`).

Both read what the tree is first (`pico_windows_package.py --source`), which a machine bx sends the files
and no `.git` is told by `WZ_BUILD_SOURCE`, so the caller states it:

    WZ_BUILD_SOURCE="$(python3 scripts/lib/pico_windows_package.py --source)" bx --command pico-size-windows

and a run told nothing, or of a tree with a change where it reads sizes, is refused before it builds.

`--run-size` reads the all-doors DLL's row of `deploy/pico_host_ceiling.json` of one width, as the
Platform workflow's `package-windows` and `package-windows-single-thread` jobs read it: it builds the
package of one threading arm a host profile builds (`--profile`, one of `SIZE_PROFILES`, the multi-threaded
one when not given), plans the same build of zenoh-pico from it (`--size-plan`), builds that with MSVC
(`scripts/host-bench/windows/size_ceiling.ps1`) and grades the DLL by its row (`--size-judge`): two
builds, and nothing else. `--run-size-features` makes the multi-threaded arm's reading the same way and
grades the like-for-like library and each door and behaviour over it (`--size-features`), about a
hundred libraries, as many at once as the run was given cores and memory for and each one built by an
earlier run of the same sources taken from there. So the ratio is read in minutes whatever the table
takes. A red row does not keep the rest of the table from being read. Each unfilled row fails with the
row to commit, so a run over a table that holds one exits 1 and its report (`OUT/report/summary.md`)
is what fills the table. Neither takes a router or `WZ_PICO_PROGRAMS`: a size is no time, so any
Windows machine reads it.

`--run-split` makes the package of the same profile and width in its split form, the core library and the one
over it, and tests it, as the Platform workflow's `package-windows` job does for that form: no program of
zenoh-pico is run on it, so it takes no `WZ_PICO_PROGRAMS`.

`--run-repro` builds the package of `host-peer-ext-admin` of one width twice in OUT, in the target
directory of the checkout and in another beside it (`second_place`), its `pico-nostd` (where the package's
library is built) emptied before each build, and holds the two builds' outputs to each other byte for byte
(`pico_windows_package.py --compare-builds`): the package's zip and files, the kept symbols and their zip.
Each difference is named by its first offset and the field it lies in, written to the run's verdict and to
`OUT/report/compare-builds.txt`. It takes no `WZ_PICO_PROGRAMS` and no profile file, and builds from a
commit with no change. Exit 0 when the two are the same bytes, 1 when they differ.

`--run-c-names` compiles the C the package's library links, alone, for both widths, and writes the names it
calls and defines to `OUT/report/pico_windows_c_names.json` (`pico_windows_c_names.py --read`), to be committed
in `deploy`. It takes no `WZ_PICO_ARCH`, no `WZ_PICO_PROGRAMS` and no profile file.

`--run-fuzz` fuzzes a library as the Fuzz workflow's `fuzz-windows` job does (`pico_windows_fuzz.py --run`):
`WZ_FUZZ_PROFILE` is the registered profile, `WZ_FUZZ_SECONDS` how long, and both must be given. It is the
machine's own width, x64. The compiler is the fuzz targets' nightly with its rust-src, which bx installs as
`[platform.windows.tools.rust-nightly]` (`NIGHTLY_PLACE`). Its own `bin` goes in front of the run's `PATH`:
bx puts the pinned compiler's there, which is no rustup proxy and reads no `RUSTUP_TOOLCHAIN`. The corpus is
an empty directory of the run, removed when it ends; the record, the log and what crashed are in
`OUT/report`. It ends 0 only when the library was built, the control that shows its sanitizer sees a fault in
a DLL's global held, and the fuzzer ran with no finding.

`--run-perf` is the pico ABI performance matrix of the width `--width` names (docs/pico-perf-matrix.md
section 6) as a measured lane, on a measurement machine alone (`only_on = ["measure"]`): the package of
zenoh-pico's preset and the same build with `udp-listen` (`pico_windows_package.py --build OUT --preset
zenoh-pico [--with udp-listen]`), each DLL laid out by the plan of its build that `bx --command
pico-windows-plans` made on a Linux machine and bx sends as the declared input `windows-plans` (every other
package made here keeps its first link's order, `--first-link`: it is tested or its sizes read, and nothing
ships it), the plan of the run made from the two where they were built (`perf_matrix.py
windows-plan`), the pinning of the two sides the runner reads off the idle cores (`perf_matrix.ps1 -Mode
idle-cpus`), the runner's build and run of the matrix (`-Mode all -Sequential`, arm P zenoh-pico from an archive
of the pinned tree, so the checkout is not written), and the gate over its result (`perf_matrix.py --gate
--measured-lane`), whose status is the run's. The run directory (`OUT/work/runs`) comes back, which
`scripts/lib/perf_landings.py` reads for the board of the width. The width is the command's, since a board is
read of one width: a `WZ_PICO_ARCH` that names the other is refused, and so are programs and a profile file,
which a run of the matrix takes none of. Arm X is not run on Windows (the runner records why), so the run judges
W over P alone.

The router is the stock Windows release of zenoh at the version `scripts/build-zenohd.sh` pins, which
bx installs as `[platform.windows.tools.zenohd]` (`ZENOHD_PLACE`, held to that table by the
selftest). The hosted job builds the same release from its source with `cargo install`; a build
machine of the fleet takes the release's own binary, pinned by its digest, rather than build a
router on every machine. Exit: the programs' status, or 1 when a size row is red or unread; 2 on a
refusal before them.
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import os
import pathlib
import re
import shlex
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
LIB = ROOT / "scripts" / "lib"
#: The host profile whose package without `std` the hosted job runs the programs on.
PROFILE = "host-peer-ext-admin"
ARCHES = ("x64", "x86")
#: The profiles whose DLLs `--run-size` reads, each a package's library, the multi-threaded arm's first:
#: `--run-size-features` reads over its reading alone (`pico_windows_package.features_arm_refusal`).
SIZE_PROFILES = (PROFILE, "host-peer-ext-admin-st")
#: The arguments the run gives `pico_upstream_programs.py` itself.
OWN_ARGUMENTS = ("--package", "--zenohd", "--host-library", "--build-into", "--width")
#: The argument that has the run play a tree `--build-into` made, in the place of a package it builds.
PREBUILT = "--prebuilt"
#: The arguments a build of the programs takes of the caller: what it builds them for.
BUILD_ARGUMENTS = ("--sets",)
#: The arguments that make the run a measurement (`--run-measure`).
MEASURE_ARGUMENTS = ("--measure", "--measure-bound")
#: The most memory a run that builds the package was read to hold, MB (a run of `pico-upstream-windows`, 2026-12-14).
BUILD_PEAK_MB = 4403
#: What a run that builds installs, and what one that plays programs built once does: it starts no CMake.
REQUIREMENTS = ("scripts/requirements-cmake-windows.txt", "scripts/requirements-kconfig.txt")
PLAY_REQUIREMENTS = ("scripts/requirements-kconfig.txt",)
#: The licence the package ships, as the package action gives it (the packages are the core's own).
LICENSING = ("--license-file", "LICENSE", "--license-file", "LICENSE-COMMERCIAL.md", "--notice-name", "watching-zenoh",
             "--spdx-id", "LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial",
             "--copyright", "Copyright (c) 2026 newmassrael")
#: Where bx's tool store keeps the router, under the account's home (`[platform.windows.tools.zenohd]`).
ZENOHD_PLACE = ".local/share/zenohd-{version}/zenohd.exe"
#: Where rustup keeps the fuzz targets' nightly, under the account's home (`[platform.windows.tools.rust-nightly]`).
NIGHTLY_PLACE = ".rustup/toolchains/{version}-x86_64-pc-windows-msvc"
NIGHTLY_PINS = ROOT / "crates" / "wz-fuzz" / "rust-toolchain.toml"
NIGHTLY_RE = re.compile(r'^channel = "(nightly-[0-9]+-[0-9]+-[0-9]+)"', re.MULTILINE)
#: What a caller asks a fuzzed run by; bx.toml's `[env] pass` hands both to the machine.
FUZZ_PROFILE, FUZZ_SECONDS = "WZ_FUZZ_PROFILE", "WZ_FUZZ_SECONDS"
#: The profile kept outside this tree a run that builds the package builds it of, in place of
#: `PROFILE`: the place `profile_input.py --carry` printed, whose file bx sends as the input `profile-file`.
PROFILE_FILE = "WZ_PICO_PROFILE_FILE"
#: The builds a run of the performance matrix measures as arm W: zenoh-pico's own default build in wz, and the same
#: build with the udp/ listener its udp cells run on, which the preset has not (docs/pico-perf-matrix.md section 1).
PERF_PRESET = ("--preset", "zenoh-pico")
PERF_UDP = (*PERF_PRESET, "--with", "udp-listen")
#: What makes the plans of those two builds, a command of bx.toml, and where it leaves them in the tree.
PERF_PLANS_COMMAND = "pico-windows-plans"
PERF_PLANS = ROOT / "build" / PERF_PLANS_COMMAND
PERF_MATRIX = ROOT / "scripts" / "host-bench" / "perf_matrix.py"
PERF_RUNNER = ROOT / "scripts" / "host-bench" / "windows" / "perf_matrix.ps1"
PERF_PROBE = ROOT / "scripts" / "host-bench" / "perf_probe.c"
#: The last line `perf_matrix.ps1 -Mode idle-cpus` prints: the CPUs of the two sides it chose.
IDLE_CPUS_RE = re.compile(r"^-ClientCpus (\S+) -ServerCpus (\S+)\s*$", re.MULTILINE)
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


def program_arguments(env: dict, measure: bool) -> list[str]:
    """The caller's arguments of the programs (`WZ_PICO_PROGRAMS`): one the run gives itself is refused,
    a measurement's in a run that judges the library, and a measurement that names no scenario or no
    repetitions."""
    words = shlex.split(env.get("WZ_PICO_PROGRAMS", ""))
    named = {w.split("=", 1)[0] for w in words}
    own = sorted(named & set(OWN_ARGUMENTS))
    if own:
        raise Refusal(f"WZ_PICO_PROGRAMS names {', '.join(own)}, which the run gives itself")
    timed = sorted(named & set(MEASURE_ARGUMENTS))
    if timed and not measure:
        raise Refusal(f"WZ_PICO_PROGRAMS names {', '.join(timed)}: a measurement is "
                      "pico-upstream-windows-measure's, on a measurement machine alone")
    if measure and not {"--only", "--measure"} <= named:
        raise Refusal("a measurement names its scenarios (--only) and its repetitions (--measure)")
    return words


def build_arguments(env: dict) -> list[str]:
    """The caller's arguments of a build of the programs, which plays none: their sets alone."""
    words = program_arguments(env, False)
    other = sorted({w.split("=", 1)[0] for w in words if w.startswith("--")} - set(BUILD_ARGUMENTS))
    if other:
        raise Refusal(f"WZ_PICO_PROGRAMS names {', '.join(other)}, and a build of the programs plays none: it takes "
                      f"{', '.join(BUILD_ARGUMENTS)}")
    return words


def plays_prebuilt(words: list[str]) -> bool:
    return any(w.split("=", 1)[0] == PREBUILT for w in words)


def programs_bundle(directory: pathlib.Path, arch: str) -> pathlib.Path:
    """The one file `--build-into` leaves the programs of a width in, so that the next build's replaces it whole
    and nothing of an earlier one stands beside it where it is brought to."""
    return directory / f"programs-{arch}.zip"


def bundled(programs: pathlib.Path, bundle: pathlib.Path) -> pathlib.Path:
    """The tree `programs`, as the file `bundle`."""
    return pathlib.Path(shutil.make_archive(str(bundle.with_suffix("")), "zip", programs))


def unbundled(bundle: pathlib.Path, into: pathlib.Path) -> pathlib.Path:
    """The tree of `bundle`, in `into`, which then holds nothing else."""
    shutil.unpack_archive(bundle, emptied(into), "zip")
    return into


def arguments_checked(words: list[str]) -> None:
    """Refuse `words` where the programs' runner would refuse them of any library, before any is built."""
    if call([sys.executable, LIB / "pico_upstream_programs.py", "--check-arguments", "windows", *words],
            dict(os.environ)) != 0:
        raise Refusal("the programs' arguments are refused (above), and nothing was built")


def programs_command(python: pathlib.Path, zenohd: pathlib.Path, arch: str, built: pathlib.Path | None,
                     words: list[str]) -> list:
    """The command that plays the programs: on the package `built`, or on the tree built once the caller's
    `words` name, held to the width asked."""
    of = ["--width", arch] if built is None else ["--package", built]
    return [python, LIB / "pico_upstream_programs.py", *of, "--zenohd", zenohd, *words]


def package_zip(directory: pathlib.Path, arch: str, commit: str, form: str = "single") -> pathlib.Path:
    """The package without `std` of `arch` and `form` that `--build` left in `directory` of the tree at `commit`, by
    its name (`pico_windows_package.package_name`): another commit's package may lie beside it."""
    shape = "" if form == "single" else f"-{form}"
    found = sorted(directory.glob(f"*-windows-{arch}{shape}-nostd-{commit[:10]}.zip"))
    if len(found) != 1:
        raise Refusal(f"{directory} holds {len(found)} {form} packages without std of {arch} made from "
                      f"{commit[:10]}, not one")
    return found[0]


def emptied(directory: pathlib.Path) -> pathlib.Path:
    """`directory`, with nothing in it: the next run of a command is made in the checkout the last one
    was, so what that one left there would be read, or sent back, as this one's."""
    if directory.exists():
        try:
            shutil.rmtree(directory)
        except OSError as err:
            raise Refusal(f"{directory}, left by an earlier run, cannot be emptied: {err}") from err
    directory.mkdir(parents=True)
    return directory


def venv_python(venv: pathlib.Path) -> pathlib.Path:
    return venv / "Scripts" / "python.exe" if os.name == "nt" else venv / "bin" / "python"


def call(argv: list, env: dict) -> int:
    print(f"  pico-upstream-windows: {shlex.join(map(str, argv))}", flush=True)
    return subprocess.run([str(a) for a in argv], cwd=ROOT, env=env).returncode


def source_command(sizes: bool) -> list:
    """The command that says what the tree is, or refuses it: a size's tree is a commit's, unchanged."""
    return [sys.executable, LIB / "pico_windows_package.py", "--source", *(["--clean"] if sizes else [])]


def commit_of(said: str) -> str:
    """The commit `pico_windows_package.py --source`, which printed `said`, has the tree at."""
    found = re.search(r"^commit=([0-9a-f]{40}),", said, re.MULTILINE)
    if found is None:
        raise Refusal(f"the packager names no commit of the tree: {said.strip()!r}")
    return found.group(1)


def build_environment(out: pathlib.Path, sizes: bool, builds: bool = True) -> tuple[pathlib.Path, dict]:
    """The interpreter of the run's venv, with the Kconfig interpreter in it and, where the run `builds`, the
    pinned CMake, and the environment its commands run in, on a host held to the pinned MSVC toolset and CMake where the run
    `builds` anything, and of a tree whose source is known (`source_command`)."""
    if call(source_command(sizes), dict(os.environ)) != 0:
        raise Refusal("the tree's source is not one the run can build from")
    venv = out / "venv"
    python = venv_python(venv)
    # One a stopped run left half made, or whose interpreter has moved since, starts no pip.
    if not (python.is_file() and call([python, "-m", "pip", "--version"], dict(os.environ)) == 0) \
            and call([sys.executable, "-m", "venv", "--clear", venv], dict(os.environ)) != 0:
        raise Refusal(f"no venv could be made at {venv}")
    env = {**os.environ, "PATH": os.pathsep.join([str(python.parent), os.environ.get("PATH", "")])}
    if call([python, "-m", "pip", "install", "-q", "--require-hashes", "--no-deps",
             *[a for r in (REQUIREMENTS if builds else PLAY_REQUIREMENTS) for a in ("-r", r)]], env) != 0:
        raise Refusal("the pinned interpreter's packages did not install")
    if builds and call([python, LIB / "pico_windows_package.py", "--pinned-toolchain"], env) != 0:
        raise Refusal("the host does not build with the pinned MSVC toolset and CMake")
    return python, env


def package_profile(env: dict, root: pathlib.Path = ROOT) -> tuple[str, str]:
    """The option of `pico_windows_package.py --build` and its value that name the profile a run that builds
    the package builds it of: `PROFILE` where the caller names no file (`PROFILE_FILE`), and
    otherwise that file, which is one `profile_input.py --carry` put in this checkout
    (`profile-input/<ID>.conf`, the place bx sends it to) and a profile kept outside this tree
    (`profile_input.given`) of the pico ABI, refused before the build by the header its build would refuse
    (`profile_input.abi_refusal`)."""
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import profile_input

    place = env.get(PROFILE_FILE, "")
    if not place:
        return profile_input.REGISTERED, PROFILE
    parts = pathlib.PurePosixPath(place).parts
    if len(parts) != 2 or parts[0] != profile_input.CARRIED_DIR:
        raise Refusal(f"{PROFILE_FILE} names the place `profile_input.py --carry` printed "
                      f"({profile_input.CARRIED_DIR}/<ID>.conf), not '{place}'")
    try:
        profile = profile_input.given(profile_input.FILE, str(root / place))
    except profile_input.Refusal as err:
        raise Refusal(f"{PROFILE_FILE}: {err}") from err
    refused = profile_input.abi_refusal(profile, "pico")
    if refused:
        raise Refusal(f"{PROFILE_FILE}: {refused}")
    return profile_input.FILE, str(profile.path)


def no_profile_file(env: dict, mode: str) -> None:
    """Refuse a profile file (`PROFILE_FILE`) where the run of `mode` builds no package of it: a size row and a
    fuzzed library are a registered profile's, and a play plays the programs an earlier run built."""
    if env.get(PROFILE_FILE):
        raise Refusal(f"{PROFILE_FILE} names a profile file, and {mode} builds no package of it: "
                      "the profile is the one --profile, WZ_FUZZ_PROFILE or the run that built the programs named")


def layout_words(form: str, plan: pathlib.Path | None) -> list:
    """How the DLL of a package of `form` is laid out, as `--build` is told: by `plan`, or, for a package this run
    makes and nothing ships, in its first link's order. The split form is told nothing."""
    if form != "single":
        return []
    return ["--first-link"] if plan is None else ["--plan", plan]


def built_package(python: pathlib.Path, env: dict, directory: pathlib.Path, profile: tuple[str, ...], arch: str,
                  form: str = "single", plan: pathlib.Path | None = None) -> pathlib.Path:
    """The package of `profile` (`package_profile`'s option and value) for `arch` in `form`, built in
    `directory`, which then holds nothing else, its DLL laid out by `plan` (`layout_words`)."""
    if call([python, LIB / "pico_windows_package.py", "--build", emptied(directory), *profile, "--arch", arch,
             "--form", form, *layout_words(form, plan), *LICENSING], env) != 0:
        raise Refusal(f"the package of {profile[1]} did not build")
    said = subprocess.run([str(a) for a in source_command(False)], cwd=ROOT, env=env, stdout=subprocess.PIPE,
                          text=True, encoding="utf-8").stdout
    return package_zip(directory, arch, commit_of(said), form)


def report_into(report: pathlib.Path, env: dict) -> None:
    """Have each verdict line of the commands run in `env` written to the run's `report` too."""
    env["GITHUB_STEP_SUMMARY"] = str(report / "summary.md")


def size_steps(python: pathlib.Path, built: pathlib.Path, work: pathlib.Path, linker: pathlib.Path,
               features: bool) -> list[list]:
    """The commands that read a size of the package `built` under `work`, each needed by the next: those
    that make the reading, and the one that grades it, the all-doors DLL's row or, with `features`, the rows
    of the like-for-like library and of what stands over it."""
    packager = LIB / "pico_windows_package.py"
    plan, reading = work / "plan.json", work / "reading"
    return [[python, packager, "--size-plan", built, plan],
            ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass",
             "-File", ROOT / "scripts" / "host-bench" / "windows" / "size_ceiling.ps1",
             "-Plan", plan, "-PicoSource", ROOT / "vendor" / "zenoh-pico", "-Linker", linker,
             "-Work", work / "build", "-Out", reading],
            [python, packager, "--size-features", reading] if features else
            [python, packager, "--size-judge", built, reading]]


def toolchain_linker(sysroot: str, version: str) -> pathlib.Path:
    """The `lld-link` of the Rust toolchain at `sysroot` whose `rustc -vV` says `version`: the linker the
    all-doors DLL is linked with, so its reference is linked by it as well."""
    host = re.search(r"^host: (\S+)$", version, re.MULTILINE)
    if host is None:
        raise Refusal("rustc -vV names no host")
    return pathlib.Path(sysroot) / "lib" / "rustlib" / host.group(1) / "bin" / "gcc-ld" / "lld-link.exe"


def run_size(out: pathlib.Path, profile: str, features: bool) -> int:
    """`--run-size` of the host profile `profile`, or with `features` `--run-size-features`."""
    arch = arch_of(os.environ)
    no_profile_file(os.environ, "--run-size-features" if features else "--run-size")
    if os.environ.get("WZ_PICO_PROGRAMS"):
        raise Refusal("WZ_PICO_PROGRAMS names programs, and a reading of sizes runs none")
    if sys.platform != "win32":
        raise Refusal("the run builds and reads Windows DLLs: a Windows host makes them")
    report = emptied(out / "report")
    python, env = build_environment(out, sizes=True)

    def rustc(*words: str) -> str:
        return subprocess.run(["rustc", *words], cwd=ROOT, env=env, check=True, capture_output=True,
                              text=True, encoding="utf-8").stdout.strip()

    linker = toolchain_linker(rustc("--print", "sysroot"), rustc("-vV"))
    if not linker.is_file():
        raise Refusal(f"the Rust toolchain ships no {linker}")
    report_into(report, env)
    built = built_package(python, env, out / "package", ("--profile", profile), arch)
    *make, grade = size_steps(python, built, emptied(out / "size"), linker, features)
    if any(call(argv, env) != 0 for argv in make):
        said = "no reading was made"
    elif call(grade, env) != 0:
        said = grade[2]
    else:
        return 0
    print(f"  pico-upstream-windows size on Windows {arch}: FAIL: {profile}: {said}", flush=True)
    return 1


def nostd_dir(target_dir: pathlib.Path) -> pathlib.Path:
    """Where the package's library is built in the target directory `target_dir`
    (`pico_windows_package.NOSTD_DIR`): what `--run-repro` empties before each build."""
    return target_dir / "pico-nostd"


def second_place(target_dir: pathlib.Path) -> pathlib.Path:
    """The target directory of `--run-repro`'s second build: beside the first, its path of another length, since what
    a compiler records of a path can keep its length where its text is gone. No longer than it has to be: a CMake
    build is near Windows' limit on a path (`pico_windows_package.PATH_LIMIT`)."""
    return target_dir.with_name(target_dir.name + "-2")


def repro_compare(python: pathlib.Path, first: pathlib.Path, second: pathlib.Path) -> list:
    """The command that holds the outputs of two builds of the package, `first` and `second`, to
    each other byte for byte."""
    return [python, LIB / "pico_windows_package.py", "--compare-builds", first, second]


def run_repro(out: pathlib.Path) -> int:
    """`--run-repro`: 0 where two builds of the package in two target directories are the
    same bytes."""
    arch = arch_of(os.environ)
    no_profile_file(os.environ, "--run-repro")
    if os.environ.get("WZ_PICO_PROGRAMS"):
        raise Refusal("WZ_PICO_PROGRAMS names programs, and two builds of the package run none")
    if sys.platform != "win32":
        raise Refusal("the run builds Windows packages: a Windows host makes them")
    report = emptied(out / "report")
    python, env = build_environment(out, sizes=True)
    report_into(report, env)
    said = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked", "--manifest-path",
                           str(ROOT / "Cargo.toml")], cwd=ROOT, env=env, check=True, capture_output=True,
                          text=True, encoding="utf-8").stdout
    first = pathlib.Path(json.loads(said)["target_directory"])
    second = second_place(first)
    builds = [out / "build-1", out / "build-2"]
    for directory, target_dir in zip(builds, (first, second)):
        built = nostd_dir(target_dir)
        if built.exists():
            shutil.rmtree(built)
        built_package(python, {**env, "CARGO_TARGET_DIR": str(target_dir)}, directory, ("--profile", PROFILE), arch)
    shutil.rmtree(second)
    compare = repro_compare(python, *builds)
    print(f"  pico-upstream-windows: {shlex.join(map(str, compare))}", flush=True)
    done = subprocess.run([str(a) for a in compare], cwd=ROOT, env=env, capture_output=True, text=True,
                          encoding="utf-8", errors="replace")
    (report / "compare-builds.txt").write_text(done.stdout + done.stderr, encoding="utf-8", newline="\n")
    print(done.stdout + done.stderr, end="", flush=True)
    print(f"  pico-upstream-windows two builds of {PROFILE} on Windows {arch}: "
          f"{'the same bytes: PASS' if done.returncode == 0 else 'FAIL'}", flush=True)
    return 0 if done.returncode == 0 else 1


def tested_package(python: pathlib.Path, env: dict, out: pathlib.Path, arch: str, form: str = "single") -> pathlib.Path:
    """The package of `arch` in `form`, of the profile its caller names (`package_profile`), built in
    `out` and passed by its regression test."""
    built = built_package(python, env, out / "package", package_profile(env), arch, form)
    if call([python, LIB / "pico_windows_package.py", "--test", built], env) != 0:
        raise Refusal("the package failed its regression test, so its DLL is not one the package carries")
    return built


def run_split(out: pathlib.Path) -> int:
    """`--run-split`: 0 where the split form's package built and its regression test passed."""
    arch = arch_of(os.environ)
    if os.environ.get("WZ_PICO_PROGRAMS"):
        raise Refusal("WZ_PICO_PROGRAMS names programs, and the split form's package runs none")
    if sys.platform != "win32":
        raise Refusal("the run builds a Windows package and runs its DLLs: a Windows host makes it")
    report = emptied(out / "report")
    python, env = build_environment(out, sizes=False)
    report_into(report, env)
    built = tested_package(python, env, out, arch, "split")
    print(f"  pico-upstream-windows split package on Windows {arch}: PASS: {built.name}", flush=True)
    return 0


def c_names_command(python: pathlib.Path, report: pathlib.Path) -> list:
    """The command that writes the table of the C's names in `report`, by the name the tree keeps it under."""
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import pico_windows_c_names

    return [python, LIB / "pico_windows_c_names.py", "--read", report / pico_windows_c_names.TABLE.name]


def run_c_names(out: pathlib.Path) -> int:
    """`--run-c-names`: 0 where the names the library's C calls were read for both widths."""
    no_profile_file(os.environ, "--run-c-names")
    for name in ("WZ_PICO_PROGRAMS", "WZ_PICO_ARCH"):
        if os.environ.get(name):
            raise Refusal(f"{name} is set, and --run-c-names reads both widths and runs no program")
    if sys.platform != "win32":
        raise Refusal("the run compiles C with MSVC: a Windows host makes it")
    report = emptied(out / "report")
    python, env = build_environment(out, sizes=False)
    return call(c_names_command(python, report), env)


def build_into(out: pathlib.Path) -> int:
    arch = arch_of(os.environ)
    words = build_arguments(os.environ)
    arguments_checked(words)
    if sys.platform != "win32":
        raise Refusal("the run builds a Windows package and programs of it: a Windows host makes them")
    report, programs, bundle = emptied(out / "report"), emptied(out / "programs"), programs_bundle(out, arch)
    bundle.unlink(missing_ok=True)
    python, env = build_environment(out, sizes=False)
    built = tested_package(python, env, out, arch)
    report_into(report, env)
    status = call([python, LIB / "pico_upstream_programs.py", "--package", built, "--build-into", programs,
                   *words], env)
    if status == 0:
        print(f"  pico-upstream-windows: the programs of {arch} are in {bundled(programs, bundle)}, "
              f"{bundle.stat().st_size / (1 << 20):.1f} MB", flush=True)
    return status


def run(out: pathlib.Path, measure: bool, built_in: pathlib.Path | None = None) -> int:
    """`--run`, or `--run-measure`; with `built_in` (`--built`) on the programs an earlier `--build-into` left there."""
    arch = arch_of(os.environ)
    programs = program_arguments(os.environ, measure)
    arguments_checked(programs)
    if built_in is not None:
        if plays_prebuilt(programs):
            raise Refusal(f"WZ_PICO_PROGRAMS names {PREBUILT}, and the run plays the programs --built names")
        no_profile_file(os.environ, "--built")
        if not programs_bundle(built_in, arch).is_file():
            raise Refusal(f"no programs of {arch} at {programs_bundle(built_in, arch)}: "
                          "`bx --command pico-upstream-windows-programs` makes them and brings them back")
    if sys.platform != "win32":
        raise Refusal("the run makes a Windows package and runs its DLL: a Windows host makes it")
    zenohd = zenohd_path(zenohd_version((ROOT / "scripts" / "build-zenohd.sh").read_text(encoding="utf-8")),
                         pathlib.Path.home())
    if not zenohd.is_file():
        raise Refusal(f"no router at {zenohd}: bx installs it as [platform.windows.tools.zenohd]")
    if built_in is not None:
        programs += [PREBUILT, str(unbundled(programs_bundle(built_in, arch), out / "programs"))]
    prebuilt = plays_prebuilt(programs)
    report = emptied(out / "report")
    python, env = build_environment(out, sizes=False, builds=not prebuilt)
    built = None if prebuilt else tested_package(python, env, out, arch)
    report_into(report, env)
    return call(programs_command(python, zenohd, arch, built, programs), env)


def nightly_home(text: str, home: pathlib.Path) -> pathlib.Path:
    """The toolchain under `home` of the nightly a rust-toolchain.toml's `text` pins."""
    found = NIGHTLY_RE.search(text)
    if found is None:
        raise Refusal("crates/wz-fuzz/rust-toolchain.toml pins no dated nightly")
    return home / NIGHTLY_PLACE.format(version=found.group(1))


def fuzz_asked(env: dict) -> tuple[str, int]:
    """The profile and the seconds of a fuzzed run its caller names: neither has a default, so a run no one
    asked for is refused and not taken for one of some length."""
    profile, seconds = env.get(FUZZ_PROFILE, ""), env.get(FUZZ_SECONDS, "")
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", profile) or not (
            ROOT / "configs" / "profiles" / f"{profile}.conf").is_file():
        raise Refusal(f"{FUZZ_PROFILE} names a registered profile (configs/profiles), not '{profile}'")
    if not re.fullmatch(r"[1-9][0-9]*", seconds):
        raise Refusal(f"{FUZZ_SECONDS} is a whole number of seconds, at least one, not '{seconds}'")
    if arch_of(env) != "x64":
        raise Refusal("the library is fuzzed at the machine's own width, x64")
    return profile, int(seconds)


def fuzz_command(python: pathlib.Path, profile: str, seconds: int, report: pathlib.Path, corpus: str) -> list:
    return [python, LIB / "pico_windows_fuzz.py", "--run", profile, "--seconds", seconds, "--out", report,
            "--corpus", corpus]


def run_fuzz(out: pathlib.Path) -> int:
    """`--run-fuzz`: the fuzzer's own status, 0 only where it passed."""
    profile, seconds = fuzz_asked(os.environ)
    no_profile_file(os.environ, "--run-fuzz")
    if sys.platform != "win32":
        raise Refusal("the run builds a Windows DLL and fuzzes it: a Windows host makes it")
    nightly = nightly_home(NIGHTLY_PINS.read_text(encoding="utf-8"), pathlib.Path.home()) / "bin"
    if not (nightly / "rustc.exe").is_file():
        raise Refusal(f"no compiler at {nightly}: bx installs it as [platform.windows.tools.rust-nightly]")
    report = emptied(out / "report")
    python, env = build_environment(out, sizes=False)
    env["PATH"] = os.pathsep.join([str(nightly), env["PATH"]])
    report_into(report, env)
    with tempfile.TemporaryDirectory(prefix="pico-fuzz-corpus-", ignore_cleanup_errors=True) as corpus:
        return call(fuzz_command(python, profile, seconds, report, corpus), env)


def perf_width(env: dict, width: str) -> str:
    """The width a run of the matrix measures: the one its command names, which the caller's `WZ_PICO_ARCH` may
    repeat and may not contradict, since a board reads the runs of one width."""
    said = env.get("WZ_PICO_ARCH", "")
    if said and said != width:
        raise Refusal(f"WZ_PICO_ARCH is '{said}' and the command measures {width}: a run of the matrix is of the "
                      "width its command names")
    return width


def powershell(script: pathlib.Path, *words: object) -> list:
    return ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, *words]


def idle_cpus(said: str) -> tuple[str, str]:
    """The CPUs of the client side and of the server side `perf_matrix.ps1 -Mode idle-cpus` printed in `said`."""
    found = IDLE_CPUS_RE.findall(said)
    if len(found) != 1:
        raise Refusal(f"the runner printed {len(found)} pinnings of the two sides, and a run is pinned by one")
    return found[0]


def pico_archive(out: pathlib.Path) -> pathlib.Path:
    """The pinned zenoh-pico as one directory in a zip under `out`, which the runner unpacks afresh: pico's
    configure writes into its source tree, and the checkout's is left as it was sent."""
    return pathlib.Path(shutil.make_archive(str(out / "zenoh-pico"), "zip", ROOT / "vendor", "zenoh-pico"))


def perf_steps(python: pathlib.Path, package: pathlib.Path, udp: pathlib.Path, pico: pathlib.Path,
               work: pathlib.Path, cpus: tuple[str, str]) -> list[list]:
    """The commands of a run of the matrix over the packages `package` and `udp`, each needed by the next: the
    plan, the runner's build and run of it as a measured lane in `work`, on the sides `cpus` names."""
    plan = work / "plan.json"
    return [[python, PERF_MATRIX, "windows-plan", package, udp, plan],
            powershell(PERF_RUNNER, "-Mode", "all", "-Plan", plan, "-PicoSource", pico, "-Package", package,
                       "-UdpPackage", udp, "-Probe", PERF_PROBE, "-Work", work, "-ClientCpus", cpus[0],
                       "-ServerCpus", cpus[1], "-Sequential")]


def perf_result(work: pathlib.Path) -> pathlib.Path:
    """The result of the one run the runner left under `work`, which was emptied before it."""
    found = sorted((work / "runs").glob("windows-*/perf.json"))
    if len(found) != 1:
        raise Refusal(f"the runner left {len(found)} results under {work / 'runs'}, and a run leaves one")
    return found[0]


def gate_command(python: pathlib.Path, result: pathlib.Path) -> list:
    return [python, PERF_MATRIX, "--gate", result, "--measured-lane", "--without-external"]


def perf_plans(directory: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path]:
    """The plans in `directory` the DLLs of the two packages of a run of the matrix are laid out by: the preset's,
    and its udp build's. A figure of a DLL in its linker's order is none of the package's, so a run without them
    is refused."""
    plans = directory / "zenoh-pico.json", directory / "zenoh-pico-udp-listen.json"
    lacking = [str(plan) for plan in plans if not plan.is_file()]
    if lacking:
        raise Refusal(f"no {' and no '.join(lacking)}: `bx --command {PERF_PLANS_COMMAND}` makes the plans the packages' "
                      "DLLs are laid out by, of this tree, on a Linux machine")
    return plans


def run_perf(out: pathlib.Path, width: str) -> int:
    """`--run-perf`: the gate's status over the run of the matrix, or a refusal before it."""
    arch = perf_width(os.environ, width)
    no_profile_file(os.environ, "--run-perf")
    if os.environ.get("WZ_PICO_PROGRAMS"):
        raise Refusal("WZ_PICO_PROGRAMS names programs, and a run of the matrix runs its own probe")
    if sys.platform != "win32":
        raise Refusal("the run builds Windows packages and measures their DLLs: a Windows host makes it")
    plan, udp_plan = perf_plans(PERF_PLANS)
    report, work = emptied(out / "report"), emptied(out / "work")
    python, env = build_environment(out, sizes=True)
    report_into(report, env)
    package = built_package(python, env, out / "package", PERF_PRESET, arch, plan=plan)
    udp = built_package(python, env, out / "package-udp", PERF_UDP, arch, plan=udp_plan)
    pico = pico_archive(out)
    asked = powershell(PERF_RUNNER, "-Mode", "idle-cpus")
    print(f"  pico-upstream-windows: {shlex.join(map(str, asked))}", flush=True)
    said = subprocess.run([str(a) for a in asked], cwd=ROOT, env=env, stdout=subprocess.PIPE, text=True,
                          encoding="utf-8", errors="replace")
    print(said.stdout, end="", flush=True)
    if said.returncode != 0:
        raise Refusal("the runner found no two sides of idle cores (above)")
    for argv in perf_steps(python, package, udp, pico, work, idle_cpus(said.stdout)):
        if call(argv, env) != 0:
            raise Refusal(f"{'the plan' if argv[0] == python else 'the runner'} failed (above), and nothing was "
                          "measured")
    return call(gate_command(python, perf_result(work)), env)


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


def bx_commands(text: str) -> dict[str, dict[str, str]]:
    """The one-line keys of each `[commands.<name>]` of bx.toml, by the command's name: a basic string's
    content, any other value as it is written."""
    found: dict[str, dict[str, str]] = {}
    here: dict[str, str] = {}
    for line in text.splitlines():
        header = re.fullmatch(r"\[(.*)\]", line)
        if header is not None:
            command = re.fullmatch(r"commands\.([\w-]+)", header.group(1))
            here = {} if command is None else found.setdefault(command.group(1), {})
        elif key := re.fullmatch(r"(\w+)\s*=\s*(.*?)\s*", line):
            value = key.group(2)
            here[key.group(1)] = value[1:-1] if re.fullmatch(r'"[^"]*"', value) else value
    return found


def brought_back(text: str) -> list[str]:
    """The places in the tree the commands and steps of bx.toml bring files of a run back to, in its order."""
    return [place for listed in re.findall(r"^artifacts\s*=\s*\[(.*?)\]", text, re.MULTILINE | re.DOTALL)
            for place in re.findall(r'"([^"]*)"', listed)]


def not_ignored(places: list[str], rules: str) -> list[str]:
    """Those of `places` git would not ignore in a tree whose one `.gitignore` holds `rules`.

    Read in an empty tree: in a checkout the machine's own ignore rules are read beside these, and a
    `target` that is a symbolic link to a build cache has git refuse each place under it.
    """
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    with tempfile.TemporaryDirectory() as tmp:
        tree = pathlib.Path(tmp)
        (tree / ".gitignore").write_text(rules, encoding="utf-8")
        git = ["git", "-C", tmp, "-c", f"core.excludesFile={os.devnull}"]
        subprocess.run([*git, "init", "-q", "--template="], env=env, check=True, capture_output=True)
        done = subprocess.run([*git, "check-ignore", "-z", "--stdin"], env=env, text=True, encoding="utf-8",
                              input="".join(f"{place}\0" for place in places), capture_output=True)
    if done.returncode not in (0, 1):
        raise Refusal(f"git check-ignore answered {done.returncode}: {done.stderr.strip()}")
    ignored = set(done.stdout.split("\0"))
    return [place for place in places if place not in ignored]


def selftest() -> int:
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import jobs as wz_jobs
    import pico_windows_package  # (the host profiles, which only this check reads)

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
    timed = {"WZ_PICO_PROGRAMS": "--only tests/z_perf_tx --no-control --measure 3 --measure-bound 900"}
    expect("the caller's arguments are split as a shell splits them",
           program_arguments(timed, True)
           == ["--only", "tests/z_perf_tx", "--no-control", "--measure", "3", "--measure-bound", "900"]
           and program_arguments({}, False) == []
           and program_arguments({"WZ_PICO_PROGRAMS": "--only c11/z_sub"}, False) == ["--only", "c11/z_sub"])
    for word in ("--zenohd x.exe", "--package=p.zip", "--host-library p", "--build-into d", "--width x64"):
        for measure in (False, True):
            try:
                program_arguments({"WZ_PICO_PROGRAMS": f"--only x --measure 1 {word}"}, measure)
                expect(f"an argument the run gives itself is refused ({word})", False)
            except Refusal as err:
                expect(f"an argument the run gives itself is refused ({word})", "gives itself" in str(err), err)
    # Red when a run of a tree built once builds a package over it, or plays it at another width than asked.
    py, router, zipped = pathlib.Path("py"), pathlib.Path("z.exe"), pathlib.Path("p.zip")
    once = program_arguments({"WZ_PICO_PROGRAMS": "--prebuilt build/d --only c11/z_sub"}, False)
    expect("a run of programs built once names their tree and the width, and no package",
           plays_prebuilt(once) and plays_prebuilt(["--prebuilt=d"]) and not plays_prebuilt(["--only", "x"])
           and programs_command(py, router, "x86", None, once)[2:]
           == ["--width", "x86", "--zenohd", router, "--prebuilt", "build/d", "--only", "c11/z_sub"]
           and programs_command(py, router, "x86", zipped, ["--only", "x"])[2:]
           == ["--package", zipped, "--zenohd", router, "--only", "x"])
    expect("a build of the programs takes their sets", build_arguments({"WZ_PICO_PROGRAMS": "--sets tests,c11"})
           == ["--sets", "tests,c11"] and build_arguments({}) == [])
    for words in ("--only c11/z_sub", "--prebuilt d", "--no-control", "--ports 21000-21999"):
        try:
            build_arguments({"WZ_PICO_PROGRAMS": words})
            expect(f"a build of the programs refuses what is of a play ({words})", False)
        except Refusal as err:
            expect(f"a build of the programs refuses what is of a play ({words})", "plays none" in str(err), err)
    # Red when a run builds before it reads its arguments: here every later refusal is that this host is no Windows one,
    # or, on one, that programs are missing.
    def run_refusal(words: str, built_in: pathlib.Path | None, out: pathlib.Path) -> str:
        stood = {name: os.environ.get(name) for name in ("WZ_PICO_PROGRAMS", "WZ_PICO_ARCH")}
        os.environ.update(WZ_PICO_PROGRAMS=words, WZ_PICO_ARCH="x86")
        try:
            run(out, False, built_in)
        except Refusal as err:
            return str(err)
        finally:
            for name, value in stood.items():
                os.environ.pop(name) if value is None else os.environ.update({name: value})
        return ""

    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp)
        for words in ("--only tests/c11/z_sub", "--part 3/2", "--ports 21000", "--groups 10.0.0.0/8"):
            said = run_refusal(words, None, top / "out")
            expect(f"a run refuses what its programs' arguments get wrong before it makes anything ({words})",
                   "arguments are refused" in said and not (top / "out").exists(), said)
        said = run_refusal("--only c11/z_sub", top, top / "out")
        expect("a run of programs built once says which file of them is missing, and how it is made",
               "programs-x86.zip" in said and "pico-upstream-windows-programs" in said, said)
        said = run_refusal("--prebuilt d", top, top / "out")
        expect("a run given programs in two ways is refused", "--built names" in said, said)
        (top / "tree" / "lib-W").mkdir(parents=True)
        (top / "tree" / "manifest.json").write_bytes(b"{}")
        (top / "tree" / "lib-W" / "a.dll").write_bytes(b"\0\r\n\n")
        bundle = bundled(top / "tree", programs_bundle(top, "x64"))
        (top / "into").mkdir()
        (top / "into" / "old.exe").write_bytes(b"")
        into = unbundled(bundle, top / "into")
        expect("the programs come out of their file as they went in, with nothing an earlier run left beside them",
               bundle == top / "programs-x64.zip"
               and {f.relative_to(into).as_posix(): f.read_bytes() for f in into.rglob("*") if f.is_file()}
               == {"manifest.json": b"{}", "lib-W/a.dll": b"\0\r\n\n"}, sorted(into.rglob("*")))
    # Red when a run that judges the library takes a measurement's arguments.
    for words in ("--only tests/z_perf_tx --measure 3", "--measure-bound=900"):
        try:
            program_arguments({"WZ_PICO_PROGRAMS": words}, False)
            expect(f"a run that judges the library refuses a measurement ({words})", False)
        except Refusal as err:
            expect(f"a run that judges the library refuses a measurement ({words})",
                   "pico-upstream-windows-measure" in str(err), err)
    for words in ("", "--measure 3", "--only tests/z_perf_tx"):
        try:
            program_arguments({"WZ_PICO_PROGRAMS": words}, True)
            expect(f"a measurement with no scenario or no repetitions is refused ({words!r})", False)
        except Refusal:
            expect(f"a measurement with no scenario or no repetitions is refused ({words!r})", True)
    with tempfile.TemporaryDirectory() as tmp:
        d = pathlib.Path(tmp)
        here, before = "a" * 40, "b" * 40
        named = {at: f"{pico_windows_package.package_name('1.0', 'p', *at)}.zip"
                 for at in (("x64", here), ("x64", before), ("x86", here), ("x64", here, "split"), ("x86", here, "split"))}
        for name in (*named.values(), named["x64", here].replace("-nostd-", "-std-")):
            (d / name).write_bytes(b"")
        # Red when the packages in a directory are counted: an earlier run's, of another commit, is there.
        expect("the package of the width, the commit and the form is found among the others",
               [package_zip(d, *at).name for at in named] == list(named.values()), named)
        try:
            package_zip(d, "x64", "c" * 40)
            expect("a package of another commit is not taken for the one that was built", False)
        except Refusal:
            expect("a package of another commit is not taken for the one that was built", True)
        (d / "in").mkdir()
        (d / "in" / "left").write_bytes(b"")
        expect("what an earlier run left is gone from a directory that is emptied, and one that is not there is made",
               [list(emptied(at).iterdir()) for at in (d, d / "a" / "b")] == [[], []])
    expect("the commit a package is named by is read from what the packager says of the tree",
           commit_of("a warning\n" + pico_windows_package.Source(here, True, 1, *[before] * 3).word() + "\n") == here)
    try:
        commit_of("REFUSED: no commit\n")
        expect("a tree the packager names no commit of is refused", False)
    except Refusal:
        expect("a tree the packager names no commit of is refused", True)
    sized = [size_steps(pathlib.Path("py"), pathlib.Path("p.zip"), pathlib.Path("w"), pathlib.Path("l.exe"), features)
             for features in (False, True)]
    expect("the all-doors DLL's row is read without a library built over it, and the table without that row",
           [[str(argv[2]) for argv in steps if argv[0] == pathlib.Path("py")] for steps in sized]
           == [["--size-plan", "--size-judge"], ["--size-plan", "--size-features"]], sized)
    declared = bx_commands((ROOT / "bx.toml").read_text(encoding="utf-8"))
    asked = [(name, shlex.split(command["run"])[3:]) for name, command in declared.items()
             if "pico_upstream_windows_run.py --run-size" in command.get("run", "")]
    read = [parsed(words) for _, words in asked]
    # Red when an arm a host profile builds has no command that reads its size, or one command reads two things.
    expect("bx.toml declares one command for each host profile's row and one for the table, each with "
           "an output of its own it brings the report of back",
           [args.profile for args in read if args.run_size is not None] == list(SIZE_PROFILES)
           and SIZE_PROFILES == pico_windows_package.RELEASE_PROFILES
           and [args.profile for args in read if args.run_size_features is not None] == [PROFILE]
           and len(read) == len(SIZE_PROFILES) + 1
           and all(declared[name]["artifacts"] == f'["{words[1]}/report"]' for name, words in asked)
           and len({words[1] for _, words in asked}) == len(asked), asked)
    programs = {name: declared.get(name, {}) for name in ("pico-upstream-windows", "pico-upstream-windows-measure")}
    # Red when a run that judges the library holds its machine alone, whose plays hold addresses of their own, or a
    # time is read beside another run.
    expect("runs of the programs share a machine, and a measurement holds one alone",
           "alone" not in programs["pico-upstream-windows"] and "run" in programs["pico-upstream-windows"]
           and programs["pico-upstream-windows-measure"].get("alone") == "true", programs)
    made, split = declared.get("pico-upstream-windows-programs", {}), declared.get("pico-upstream-windows-play", {})
    making, playing = (parsed(shlex.split(command.get("run", "x x x --selftest"))[3:]) for command in (made, split))
    left = {f"{making.build_into.as_posix()}/{programs_bundle(pathlib.Path(), arch).name}" for arch in ARCHES} \
        if making.build_into is not None else set()
    sent = re.search(r'^name = "pico-programs"\npaths = \["([^"]*)"\]$', (ROOT / "bx.toml").read_text(encoding="utf-8"),
                     re.MULTILINE)
    # Red when a split run's parts are given no programs, others than the build leaves, or build a package themselves.
    expect("bx brings back the file of programs the build leaves, and sends it to the runs that play it",
           sent is not None and all(fnmatch.fnmatch(place, sent.group(1)) for place in left)
           and len(left) == len(ARCHES)
           and f'"{sent.group(1)}"' in made.get("artifacts", "")
           and split.get("untracked_inputs") == '["pico-programs"]'
           and playing.run is not None and playing.built == making.build_into, (made, split, sent))
    # Red when a run that builds asks for less than its build was read to hold, or so much more that a second finds no
    # room; or one that builds nothing asks for a build's.
    asks = [[int(n) for n in re.findall(r"_mb = (\d+)", command.get("memory", ""))]
            for command in (programs["pico-upstream-windows"], made)]
    expect("a run that builds the package asks for what the build holds and some room, and one that plays for none",
           all(len(ask) == 2 and BUILD_PEAK_MB * 1.1 <= ask[0] <= ask[1] <= BUILD_PEAK_MB * 1.5 for ask in asks)
           and "memory" not in split and "alone" not in made and "alone" not in split, (asks, split))
    given = ["--ports", "21000-21999", "--groups", "239.200.0.0/16"]
    expect("a run hands the programs the ports and the groups its caller gives",
           program_arguments({"WZ_PICO_PROGRAMS": " ".join(given)}, False) == given)
    # bx lands what a run leaves only where git does not look, and refuses the command before it starts.
    places = brought_back((ROOT / "bx.toml").read_text(encoding="utf-8"))
    rules = (ROOT / ".gitignore").read_text(encoding="utf-8")
    expect("git ignores each place bx.toml brings files of a run back to",
           {f"{words[1]}/report" for _, words in asked} <= set(places) and not_ignored(places, rules) == [],
           not_ignored(places, rules))
    expect("a place no rule names is found, whatever stands beside it, and an array over lines is read whole",
           not_ignored(["build/a/report", "build/a-st/report"], "/build/a/\n") == ["build/a-st/report"]
           and not_ignored(["build/a/report"], "") == ["build/a/report"]
           and brought_back('artifacts = ["a/b",\n             "c"]\nneeds = ["d"]\n') == ["a/b", "c"])
    reserved = re.search(r"want_mb = (\d+)", declared.get("pico-size-features-windows", {}).get("memory", ""))
    floor = re.search(r"floor_mb = (\d+)", declared.get("pico-size-features-windows", {}).get("memory", ""))
    at_once = [pico_windows_package.build_width(200, {}, wz_jobs.Limits(
        22, None, int(int(asks.group(1)) * wz_jobs.GRANT_SHARE)))[0] for asks in (floor, reserved) if asks is not None]
    # Red when the memory of a build moves and the command still asks for what four of them held before.
    expect("the table's command asks for the memory of the four builds at once it was read at, and starts on no less",
           at_once == [4, 4], at_once)
    # Red when a step reads another directory than the one the step before it left.
    for planned, reference, grade in sized:
        expect("the reference is built from the plan and the pinned zenoh-pico, and graded where it was left",
               reference[reference.index("-Plan") + 1] == planned[-1]
               and (reference[reference.index("-PicoSource") + 1] / "CMakeLists.txt").parent.name == "zenoh-pico"
               and reference[reference.index("-File") + 1].is_file()
               and grade[-1] == reference[reference.index("-Out") + 1])
    expect("the reference's linker is the toolchain's lld-link of the host rustc names",
           toolchain_linker("/s", "rustc 1.0\nhost: x86_64-pc-windows-msvc\nrelease: 1.0")
           == pathlib.Path("/s/lib/rustlib/x86_64-pc-windows-msvc/bin/gcc-ld/lld-link.exe"))
    try:
        toolchain_linker("/s", "rustc 1.0")
        expect("a rustc that names no host is refused", False)
    except Refusal:
        expect("a rustc that names no host is refused", True)
    passed = re.search(r"^pass = \[(.*)\]$", (ROOT / "bx.toml").read_text(encoding="utf-8"), re.MULTILINE)
    # Red when bx keeps from the run what its caller states, so a run with no .git is refused whatever is stated.
    expect("bx.toml gives the run the width, the programs and the source its caller states",
           passed is not None and {f'"{name}"' for name in ("WZ_PICO_ARCH", "WZ_PICO_PROGRAMS",
                                                            pico_windows_package.SOURCE_ENV)}
           <= set(passed.group(1).split(", ")), passed and passed.group(1))
    expect("bx.toml gives the run the profile and the seconds a fuzzed run is asked by",
           passed is not None and {f'"{FUZZ_PROFILE}"', f'"{FUZZ_SECONDS}"'} <= set(passed.group(1).split(", ")))
    asks = {FUZZ_PROFILE: PROFILE, FUZZ_SECONDS: "60"}
    expect("a fuzzed run is of the profile and the seconds its caller names, from a corpus and into a report of its own",
           fuzz_asked(asks) == (PROFILE, 60)
           and [str(a) for a in fuzz_command(py, PROFILE, 60, pathlib.Path("r"), "c")[2:]]
           == ["--run", PROFILE, "--seconds", "60", "--out", "r", "--corpus", "c"])
    for name, value in ((FUZZ_PROFILE, ""), (FUZZ_PROFILE, "no-such-profile"), (FUZZ_PROFILE, "../profiles/" + PROFILE),
                        (FUZZ_SECONDS, ""), (FUZZ_SECONDS, "0"), (FUZZ_SECONDS, "-5"), (FUZZ_SECONDS, "1m"),
                        ("WZ_PICO_ARCH", "x86")):
        try:
            fuzz_asked({**asks, name: value})
            expect(f"a fuzzed run is refused where {name} is '{value}'", False)
        except Refusal as err:
            expect(f"a fuzzed run is refused where {name} is '{value}'", name in str(err) or "width" in str(err), err)
    try:
        nightly_home('[toolchain]\nchannel = "nightly"\n', pathlib.Path("/h"))
        expect("a nightly of no date is refused", False)
    except Refusal:
        expect("a nightly of no date is refused", True)
    pins = NIGHTLY_PINS.read_text(encoding="utf-8")
    declared_text = (ROOT / "bx.toml").read_text(encoding="utf-8")
    table = bx_tool_table(declared_text, "rust-nightly")
    read = re.search(table.get("version_pattern", "(?!)"), pins, re.MULTILINE)
    # Red when the run looks for the nightly where bx did not install it, or bx installs it with no rust-src.
    expect("the run's nightly is where bx.toml's [platform.windows.tools.rust-nightly] has it, with its sources",
           read is not None and ROOT / table.get("version_file", "") == NIGHTLY_PINS
           and table.get("path") == f"~/{NIGHTLY_PLACE}/lib/rustlib/src/rust/library/Cargo.toml"
           and "--component rust-src" in table.get("install", "")
           and nightly_home(pins, pathlib.Path("/h")) == pathlib.Path("/h") / NIGHTLY_PLACE.format(version=read.group(1)),
           table)
    fuzzed = declared.get("pico-fuzz-windows", {})
    words = shlex.split(fuzzed.get("run", ""))
    expect("bx.toml declares the fuzzed run on Windows, brings its report back and gives it the nightly",
           fuzzed.get("platform") == "windows" and words[2:4] == ["scripts/lib/pico_upstream_windows_run.py", "--run-fuzz"]
           and fuzzed.get("artifacts") == f'["{words[4]}/report"]'
           and f'needed_by = ["{pathlib.Path(__file__).name} {words[3]}"]' in declared_text.splitlines(), fuzzed)
    told = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    for sizes in (False, True):
        done = subprocess.run([str(a) for a in source_command(sizes)], capture_output=True, text=True,
                              env={**told, pico_windows_package.SOURCE_ENV: "HEAD"})
        expect(f"the packager answers the run's question of the tree, and refuses a word that is no source ({sizes})",
               done.returncode == 2 and "--source" in done.stderr, done.stderr)
    for name in ("python", "rust", "zenohd"):
        expect(f"bx.toml declares the Windows tool {name} the run needs, for this run",
               "pico_upstream_windows_run.py" in (ROOT / "bx.toml").read_text(encoding="utf-8")
               and bool(bx_tool_table((ROOT / "bx.toml").read_text(encoding="utf-8"), name)))
    split = declared.get("pico-split-windows", {})
    words = shlex.split(split.get("run", ""))
    expect("bx.toml declares the split form's package on Windows and brings the package and its report back",
           split.get("platform") == "windows" and words[2:4] == ["scripts/lib/pico_upstream_windows_run.py", "--run-split"]
           and split.get("artifacts") == f'["{words[4]}/package", "{words[4]}/report"]', split)
    import profile_input

    # Red when a run that builds the package builds another profile than the first host one
    # where its caller names no file, or builds of a file that is not the one bx sent.
    expect("a run its caller names no profile file builds the first host profile",
           package_profile({}) == (profile_input.REGISTERED, PROFILE), package_profile({}))
    with tempfile.TemporaryDirectory() as scratch:
        root = pathlib.Path(scratch)
        (root / profile_input.CARRIED_DIR).mkdir()
        release = profile_input.wz_config.PACKAGE_PICO_PROFILE.read_text(encoding="utf-8")
        (root / profile_input.CARRIED_DIR / "kept-multi.conf").write_text(release, encoding="utf-8")
        # Red when the run takes a file its build refuses by the header only once it has built.
        (root / profile_input.CARRIED_DIR / "no-header.conf").write_text("CONFIG_WZ_ROLE_PEER=y\n", encoding="utf-8")
        (root / profile_input.CARRIED_DIR / "other-base.conf").write_text(
            release.replace("# base: zenoh-pico\n", "# base: zenoh-c\n", 1), encoding="utf-8")
        (root / profile_input.CARRIED_DIR / "kept-multi.txt").write_text("", encoding="utf-8")
        (root / profile_input.CARRIED_DIR / f"{PROFILE}.conf").write_text("", encoding="utf-8")
        carried = f"{profile_input.CARRIED_DIR}/kept-multi.conf"
        expect("a run builds the profile file its caller carried into this checkout",
               package_profile({PROFILE_FILE: carried}, root)
               == (profile_input.FILE, str(root / carried)), package_profile({PROFILE_FILE: carried}, root))
        for place in (str(root / carried), f"../{carried}", f"{profile_input.CARRIED_DIR}/x/kept-multi.conf",
                      "configs/profiles/kept-multi.conf", f"{profile_input.CARRIED_DIR}/kept-multi.txt",
                      f"{profile_input.CARRIED_DIR}/absent.conf", f"{profile_input.CARRIED_DIR}/{PROFILE}.conf",
                      f"{profile_input.CARRIED_DIR}/no-header.conf", f"{profile_input.CARRIED_DIR}/other-base.conf",
                      profile_input.CARRIED_DIR):
            try:
                package_profile({PROFILE_FILE: place}, root)
                expect(f"a profile file at '{place}' is refused", False)
            except Refusal as err:
                expect(f"a profile file at '{place}' is refused", PROFILE_FILE in str(err), err)
    repro = declared.get("pico-dll-repro-windows", {})
    words = shlex.split(repro.get("run", ""))
    # Red when the two builds are not one declared Windows command, its report is not brought back, or it asks for
    # other memory than the size run that builds the same package once.
    expect("bx.toml declares the two builds of the package on Windows, brings their report back and asks for the "
           "memory pico-size-windows asks for",
           repro.get("platform") == "windows" and words[2:4] == ["scripts/lib/pico_upstream_windows_run.py", "--run-repro"]
           and repro.get("artifacts") == f'["{words[4]}/report"]'
           and repro.get("memory") == declared.get("pico-size-windows", {}).get("memory"), repro)
    reading = declared.get("pico-windows-c-names", {})
    words = shlex.split(reading.get("run", ""))
    # Red when the reading is not one declared Windows command, or the table it writes is not brought back.
    expect("bx.toml declares the reading of the C's names on Windows and brings the table back",
           reading.get("platform") == "windows"
           and words[2:4] == ["scripts/lib/pico_upstream_windows_run.py", "--run-c-names"]
           and reading.get("artifacts") == f'["{words[4]}/report"]', reading)
    expect("the reading writes the table by the name the tree keeps it under",
           [str(a) for a in c_names_command(pathlib.Path("py"), pathlib.Path("r"))[1:]]
           == [str(LIB / "pico_windows_c_names.py"), "--read", str(pathlib.Path("r") / "pico_windows_c_names.json")])
    for name, value in (("WZ_PICO_ARCH", "x86"), ("WZ_PICO_PROGRAMS", "--only c11/z_sub")):
        told_before = os.environ.pop(name, None)
        os.environ[name] = value
        try:
            run_c_names(pathlib.Path("no-such-place"))
            expect(f"the reading refuses {name}", False)
        except Refusal as err:
            expect(f"the reading refuses {name} before it makes anything",
                   name in str(err) and not pathlib.Path("no-such-place").exists(), err)
        finally:
            os.environ.pop(name)
            if told_before is not None:
                os.environ[name] = told_before
    expect("the directory emptied before each build is the target directory's pico-nostd, the packager's",
           nostd_dir(pathlib.Path("/t")) == pathlib.Path("/t") / pico_windows_package.NOSTD_DIR)
    # Red when both builds are of one place, which name a directory the DLL holds alike.
    places = [pathlib.PurePosixPath("/w/target/x64m"), pathlib.PureWindowsPath(r"C:\w\target\x64m")]
    expect("the second build is made beside the first, in a place of another length that a path has room for",
           all(second_place(p).parent == p.parent and 0 < len(str(second_place(p))) - len(str(p)) <= 4 for p in places))
    expect("the two builds are held to each other by the packager's comparison, the first first",
           [str(a) for a in repro_compare(pathlib.Path("py"), pathlib.Path("1"), pathlib.Path("2"))[1:]]
           == [str(LIB / "pico_windows_package.py"), "--compare-builds", "1", "2"])
    for mode in ("--run-size", "--run-fuzz", "--built", "--run-repro", "--run-c-names"):
        try:
            no_profile_file({PROFILE_FILE: "profile-input/kept-multi.conf"}, mode)
            expect(f"{mode}, which builds no package of the caller's profile, refuses a profile file", False)
        except Refusal as err:
            expect(f"{mode}, which builds no package of the caller's profile, refuses a profile file",
                   PROFILE_FILE in str(err) and mode in str(err), err)
        try:
            no_profile_file({PROFILE_FILE: ""}, mode)
            expect(f"{mode} named no profile file goes on", True)
        except Refusal as err:
            expect(f"{mode} named no profile file goes on", False, err)
    # Red when bx keeps the name of the file from the run, or does not send the file to a run that builds of it.
    expect("bx.toml gives the run the profile file its caller names",
           passed is not None and f'"{PROFILE_FILE}"' in passed.group(1).split(", "), passed and passed.group(1))
    building = {name: command for name, command in declared.items()
                if re.search(r"pico_upstream_windows_run\.py --(build-into|run-split|run) ", command.get("run", ""))
                and "--built" not in command.get("run", "")}
    expect("each command that builds the package takes the profile file bx sends it",
           set(building) == {"pico-upstream-windows", "pico-upstream-windows-programs", "pico-split-windows"}
           and all(command.get("untracked_inputs") == f'["{profile_input.CARRIED_INPUT}"]'
                   for command in building.values()), {n: c.get("untracked_inputs") for n, c in building.items()})
    # The matrix of one width, as a board reads it.
    expect("a run of the matrix is of the width its command names, which the caller may repeat",
           perf_width({}, "x86") == "x86" and perf_width({"WZ_PICO_ARCH": "x86"}, "x86") == "x86"
           and perf_width({"WZ_PICO_ARCH": ""}, "x64") == "x64")
    try:
        perf_width({"WZ_PICO_ARCH": "x64"}, "x86")
        expect("a caller's width that is not the command's is refused", False)
    except Refusal as err:
        expect("a caller's width that is not the command's is refused", "WZ_PICO_ARCH" in str(err), err)
    expect("the two sides are pinned by the line the runner ends its reading of the idle cores with",
           idle_cpus("  cpu0   core 0   busy   0.1%\n-ClientCpus 2,3 -ServerCpus 4,5\r\n") == ("2,3", "4,5"))
    for said in ("  cpu0   core 0   busy   0.1%\n", "-ClientCpus 2,3 -ServerCpus 4,5\n-ClientCpus 6 -ServerCpus 7\n"):
        try:
            idle_cpus(said)
            expect(f"a reading of the idle cores with no pinning or two is refused ({said!r})", False)
        except Refusal:
            expect(f"a reading of the idle cores with no pinning or two is refused ({said!r})", True)
    work = pathlib.Path("w")
    planned, measured = perf_steps(py, pathlib.Path("p.zip"), pathlib.Path("u.zip"), pathlib.Path("z.zip"), work,
                                   ("2,3", "4,5"))
    # Red when the runner is handed another plan than the one made, or runs as no measured lane.
    expect("the plan is made of the two packages and the runner measures them by it as a measured lane",
           planned[1:] == [PERF_MATRIX, "windows-plan", pathlib.Path("p.zip"), pathlib.Path("u.zip"), work / "plan.json"]
           and measured[measured.index("-Plan") + 1] == planned[-1] and measured[measured.index("-File") + 1].is_file()
           and measured[measured.index("-Mode") + 1] == "all" and measured[-1] == "-Sequential"
           and [measured[measured.index(flag) + 1] for flag in ("-Package", "-UdpPackage", "-PicoSource", "-Work",
                                                                "-ClientCpus", "-ServerCpus")]
           == [pathlib.Path("p.zip"), pathlib.Path("u.zip"), pathlib.Path("z.zip"), work, "2,3", "4,5"]
           and measured[measured.index("-Probe") + 1].is_file() and PERF_MATRIX.is_file(), (planned, measured))
    expect("the run is judged as a measured lane's, without arm X, which the runner does not run",
           gate_command(py, pathlib.Path("r.json"))[1:]
           == [PERF_MATRIX, "--gate", pathlib.Path("r.json"), "--measured-lane", "--without-external"])
    expect("a package laid out by a plan is told it, one of no plan keeps its first link's order, and the split form "
           "is told nothing",
           layout_words("single", pathlib.Path("p.json")) == ["--plan", pathlib.Path("p.json")]
           and layout_words("single", None) == ["--first-link"] and layout_words("split", None) == [])
    with tempfile.TemporaryDirectory() as tmp:
        plans = pathlib.Path(tmp)
        (plans / "zenoh-pico.json").write_text("{}", encoding="utf-8")
        try:
            perf_plans(plans)
            expect("a run of the matrix with one of its two plans is refused", False)
        except Refusal as err:
            expect("a run of the matrix with one of its two plans is refused, naming the other and what makes them",
                   "zenoh-pico-udp-listen.json" in str(err) and PERF_PLANS_COMMAND in str(err)
                   and "zenoh-pico.json" not in str(err), err)
        (plans / "zenoh-pico-udp-listen.json").write_text("{}", encoding="utf-8")
        expect("a run of the matrix takes the preset's plan and its udp build's",
               [plan.name for plan in perf_plans(plans)] == ["zenoh-pico.json", "zenoh-pico-udp-listen.json"])
        made_by = declared.get(PERF_PLANS_COMMAND, {})
        packager = "python3 scripts/lib/pico_windows_package.py --plan"
        place = PERF_PLANS.relative_to(ROOT).as_posix()
        carried = re.search(r'^name = "windows-plans"\npaths = \["([^"]*)"\]$', (ROOT / "bx.toml").read_text(encoding="utf-8"),
                            re.MULTILINE)
        expect("bx.toml makes the two plans on Linux with the tracer, brings them back, and sends them to both widths' "
               "runs",
               made_by.get("run") == " && ".join(f"{packager} {place}/{name} {shlex.join(build)}" for name, build in
                                                 (("zenoh-pico.json", PERF_PRESET), ("zenoh-pico-udp-listen.json", PERF_UDP)))
               and '"callgrind_annotate"' in made_by.get("needs", "") and made_by.get("artifacts") == f'["{place}/*.json"]'
               and "platform" not in made_by and carried is not None and carried[1] == f"{place}/*.json"
               and all(declared.get(f"pico-perf-windows-{arch}", {}).get("untracked_inputs") == '["windows-plans"]'
                       for arch in ARCHES), (made_by, carried and carried[1]))
    expect("arm W is zenoh-pico's preset, and its udp cells the same build with the udp/ listener alone",
           PERF_PRESET == ("--preset", "zenoh-pico") and PERF_UDP == (*PERF_PRESET, "--with", "udp-listen"))
    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp)
        for found in (0, 1, 2):
            emptied(top / "runs")
            for at in range(found):
                (top / "runs" / f"windows-{at}").mkdir()
                (top / "runs" / f"windows-{at}" / "perf.json").write_text("{}", encoding="utf-8")
            try:
                got = perf_result(top)
                expect(f"the one result of a run is read ({found} left)", found == 1 and got.parent.name == "windows-0")
            except Refusal:
                expect(f"no result, or two, is no run's ({found} left)", found != 1)
        told = {name: os.environ.pop(name, None) for name in ("WZ_PICO_PROGRAMS", "WZ_PICO_ARCH", PROFILE_FILE)}
        try:
            for name, value in (("WZ_PICO_PROGRAMS", "--only c11/z_sub"), ("WZ_PICO_ARCH", "x64"),
                                (PROFILE_FILE, "profile-input/a.conf")):
                os.environ[name] = value
                try:
                    run_perf(top / "out", "x86")
                    expect(f"a run of the matrix refuses {name} before it makes anything", False)
                except Refusal as err:
                    expect(f"a run of the matrix refuses {name} before it makes anything",
                           name in str(err) and not (top / "out").exists(), err)
                finally:
                    os.environ.pop(name)
            if sys.platform != "win32":
                try:
                    run_perf(top / "out", "x64")
                    expect("a run of the matrix is refused on a host that is not Windows", False)
                except Refusal as err:
                    expect("a run of the matrix is refused on a host that is not Windows, before it makes anything",
                           "Windows host" in str(err) and not (top / "out").exists(), err)
        finally:
            os.environ.update({name: value for name, value in told.items() if value is not None})
    import contextlib
    import io

    for words in (["--run-perf", "o"], ["--run-size", "o", "--width", "x64"], ["--run-perf", "o", "--width", "arm64"]):
        try:
            with contextlib.redirect_stderr(io.StringIO()):
                parsed(words)
            expect(f"a width with no run of the matrix, or a run with none or another, is refused ({words})", False)
        except SystemExit:
            expect(f"a width with no run of the matrix, or a run with none or another, is refused ({words})", True)
    # Red when a width has no command, its command measures another width or another place than it brings back, or
    # a time is read on a machine that is not a measurement machine alone.
    for arch in ARCHES:
        command = declared.get(f"pico-perf-windows-{arch}", {})
        words = shlex.split(command.get("run", "x x x --selftest"))
        asked_perf = parsed(words[3:])
        expect(f"bx.toml declares the matrix of {arch} on a Windows measurement machine alone, and brings its runs back",
               command.get("platform") == "windows" and words[2] == "scripts/lib/pico_upstream_windows_run.py"
               and asked_perf.width == arch and asked_perf.run_perf == pathlib.Path(f"build/pico-perf-windows-{arch}")
               and command.get("artifacts") == f'["{asked_perf.run_perf.as_posix()}/work/runs"]'
               and command.get("alone") == "true" and command.get("only_on") == '["measure"]'
               and command.get("memory") == programs["pico-upstream-windows"].get("memory"), command)
    print(f"  pico-upstream-windows selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def parsed(argv: list[str]) -> argparse.Namespace:
    ap = argparse.ArgumentParser(description="zenoh-pico's programs on the all-doors DLL on a Windows host (module doc).")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--run", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--build-into", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--run-measure", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--run-size", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--run-size-features", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--run-split", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--run-repro", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--run-c-names", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--run-fuzz", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--run-perf", type=pathlib.Path, metavar="OUT")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--profile", choices=SIZE_PROFILES, help="the host profile --run-size reads")
    ap.add_argument("--built", type=pathlib.Path, metavar="DIR", help="where the programs --run plays were built")
    ap.add_argument("--width", choices=ARCHES, help="the width --run-perf measures")
    args = ap.parse_args(argv)
    if args.built is not None and args.run is None:
        ap.error("--built is --run's: every other mode builds what it reads")
    if args.profile is not None and args.run_size is None:
        ap.error("--profile is --run-size's: every other mode reads the first host profile")
    if (args.width is None) != (args.run_perf is None):
        ap.error("--width is --run-perf's, and --run-perf names the width it measures")
    args.profile = args.profile or PROFILE
    return args


def main(argv: list[str]) -> int:
    args = parsed(argv)
    if args.selftest:
        return selftest()
    try:
        if args.run_size is not None:
            return run_size(args.run_size.absolute(), args.profile, False)
        if args.run_size_features is not None:
            return run_size(args.run_size_features.absolute(), args.profile, True)
        if args.run_split is not None:
            return run_split(args.run_split.absolute())
        if args.run_repro is not None:
            return run_repro(args.run_repro.absolute())
        if args.run_c_names is not None:
            return run_c_names(args.run_c_names.absolute())
        if args.run_fuzz is not None:
            return run_fuzz(args.run_fuzz.absolute())
        if args.run_perf is not None:
            return run_perf(args.run_perf.absolute(), args.width)
        if args.build_into is not None:
            return build_into(args.build_into.absolute())
        measure = args.run_measure is not None
        return run((args.run_measure if measure else args.run).absolute(), measure,
                   None if args.built is None else args.built.absolute())
    except (Refusal, OSError) as err:
        print(f"  pico-upstream-windows REFUSED: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
