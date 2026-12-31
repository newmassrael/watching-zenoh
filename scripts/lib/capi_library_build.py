#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R4828 (debt-capi-library-build-not-reusable-by-pinning-repo) -- the build of a pico C library a
repository that pins wz makes over `wz-capi-pico` under its own name, resolved from wz's own
definitions (docs/design/capi-library-build.md section 5).

    capi_library_build.py --print --manifest-path CARGO_TOML --crate PACKAGE --target TRIPLE
                          [--release-form [--without NAME]... [--run-text LIST] [--profile-record RECORD]]
                          [--with-config NAME]...
                          PRESET...
    capi_library_build.py --record-profile RECORD --manifest-path CARGO_TOML --crate PACKAGE --target TRIPLE
                          [--release-form [--without NAME]...] [--with-config NAME]... PRESET...
    capi_library_build.py --form-of LIBRARY [--without NAME]...
    capi_library_build.py --check [:|REV:]
    capi_library_build.py --selftest

`--check` holds the ABI crate's `pinning-lock` (`LOCK_AGGREGATE`) to the crate's own features, read
off its manifest: the checkout's, the index's (`:`, the pre-commit hook) or a commit's (`REV:`, the
pre-push hook's gate 1h on the commit for main). A feature the list misses refuses every library a
pinning repository builds, and a build of wz's own never reads the list. In the same tree it holds
the builds to the level `IMAGES` gives each image (`level_findings`): the profiles of
`NOSTD_CONFIG`, the `release` profile of each image built as a workspace of its own, and the
build declaration's library.

THE LEVELS. What an image is optimized for, speed or size, is chosen in one table, `IMAGES`, and
what each level is in another, `LEVELS`: the cargo profile, the Rust `opt-level` and the C
compiler's like. Every build of the C library takes its profile from there (`PROFILE`,
`profile_of`: this module's, wz's packages, the size gate's cases and the performance matrix's
arms), and the size gate builds a library's zenoh-pico reference at the C level of the library's
level, so a reading compares two builds made alike.

`--print` prints the build: the cargo command on the first line, as one shell-quoted line, then one
`NAME=value` line for each limit and policy the presets give (`WZ_LIMIT_*`, `WZ_POLICY_*`), which the
build's environment carries. `CARGO_TOML` is the pinning repository's manifest, `PACKAGE` its crate
whose cdylib is the library, `PRESET` a preset file by its path: a profile of wz's
`configs/profiles/` or the repository's own, resolved by wz's Kconfig interpreter as
`wz_config.py --resolve-build` resolves it. Nothing of the build is copied into the repository:

* the profile and the flags are wz's configuration file, named by its path in the pinned checkout
  (`crates/.cargo/capi-nostd.toml`, which defines the profile `capi-nostd`);
* the packaging rule of `build_normalization.py` is written into the repository's target
  directory and named beside it;
* a configuration `--with-config` names (`capi-discard-unwind-tables`, `capi-sort-sections`,
  `capi-bind-now`, `capi-packed-relocs`) is named by its path when it names no file by a relative path, and else
  rendered into the target directory with each such path made absolute, since a linker script it
  names is found from the directory cargo runs the linker in, the pinning repository's;
* `--release-form` names every configuration of the form wz releases the library in (`RELEASE_FORM`),
  as `--with-config` would, but those `--without` leaves out; on a target other than a GNU/Linux one
  the form adds none. Its `capi-run-text` is no file: the library's code is laid out at its link alone
  by a plan, the repository's own list given with `--run-text` (`run_text.py make`, from its programs'
  runs), or else the plan of the library's own build. Then `--print` BUILDS before it prints, and says
  so on the first line of its stderr: the library's first link (on another target, the first link of
  the same build for this host, where the trace runs), whose run of wz's cells under the tracer
  (`own_plan`, `scripts/pico-compare.sh package-plan`) is the plan, kept in the target directory's
  `wz-capi-build/plan/`; the command printed links that compilation again by it, and the plan's path
  is the last line of stderr. A package with no layout is asked for by `--without capi-run-text`;
* `--profile-record` has the library compiled by a record of its runs (`library_profile.py`): the
  record's key is held to the library this build is of before anything is compiled, and one that is
  of another is refused by what moved. The first link a plan is traced on is compiled by it too,
  where that link is the target's own;
* `--record-profile` makes such a record: it BUILDS the library `--print` would, instrumented and laid
  out by no plan, runs the scenes of the list beside RECORD (or of `--scenes LIST`)
  against it on this host (`profile_scenes.py`), and writes the merged counts to RECORD, a `.profdata`, and the key of the
  library to the `.json` beside it. The instrumented library is kept under the target directory's
  `wz-capi-build/record/` and is never packaged;
* the features are spelled through the crate's own dependency key on `wz-capi-pico`, read from
  `cargo metadata`;
* the build script and the library root are the crate's own, one call and three items
  (`wz_cdylib_build::emit_pico_library`, `abi::c_library_runtime!`).

`--form-of` reads a linked library: one JSON object of what the form made of it (`form_facts`: the
oldest glibc that loads it, whether its relocations are packed and its unwind tables kept, the bytes
of its laid-out code), and exit 1 when a configuration of the form, but those `--without` leaves out,
did not reach it (`form_findings`). A library and the reference it is measured against are linked
alike: `reference_form` is the form in the linker arguments and C flags of a C library.

The build command is `cargo_command`, which wz's own packages build their libraries with too
(`pico_windows_package.py`), so the command a repository runs and the one wz's package uses are one
composition. It finds wz's checkout through `cargo metadata` of the repository (the directory of the package
`wz-capi-pico`), so a git pin and a path pin are read alike, and refuses, by name: a crate that is no
member, whose cdylib target is not the library, or that does not depend on `wz-capi-pico`; a
toolchain other than wz's pin (`rust-toolchain.toml`); a crate whose `wz-lock` does not name the
ABI crate's `pinning-lock` (`LOCK_AGGREGATE`), or a `pinning-lock` that misses a feature of the ABI
crate, since its lock would miss what that feature brings; a package of the library's graph whose
version is not the one `Cargo.lock` resolves, since the library is wz's only when its graph
is; and a package wz patches (`[patch.crates-io]`) in the graph, which a dependency's patches do not
reach. Exit 0 on success, 1 on a finding of `--check` or `--form-of`, 2 on a refusal.
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import io
import json
import os
import pathlib
import re
import shlex
import struct
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Callable, Iterable, Mapping
from dataclasses import dataclass
from typing import NamedTuple

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import build_normalization  # noqa: E402  (the packaging rule and the library's graph)
import elf_facts  # noqa: E402  (what a linked library holds)
import library_profile  # noqa: E402  (the record a release is compiled by)
import profile_scenes  # noqa: E402  (the scenes a record is made from)
import run_text  # noqa: E402  (the list a library's code is laid out by)
import nondefault_feature_legs_gate  # noqa: E402  (a manifest's [features] table, read from its text)
import wz_config  # noqa: E402  (the presets' features, limits and policies)
from artifact_root import ENV as ARTIFACT_ROOT_ENV  # noqa: E402  (the one rule of where products are)
from artifact_root import artifact_dir  # noqa: E402
# lane-digest: builds in . examples/pinned-library -- a C library is of crates/, or of a pinning repository over them
# lane-digest: builds in crates/wz-msvc-asan-probe -- pico_upstream_programs builds its probe as the library is
# lane-digest: names deploy -- --check reads the manifest of each image there

ROOT = pathlib.Path(__file__).resolve().parents[2]
CRATES = ROOT / "crates"
#: The ABI crate a pinning repository's library is built over.
ABI_CRATE = "wz-capi-pico"
#: The manifest of that crate, whose features table `--check` reads.
ABI_MANIFEST = f"crates/{ABI_CRATE}/Cargo.toml"
#: The configuration that defines the library's profiles, one for each level (`LEVELS`).
NOSTD_CONFIG = CRATES / ".cargo" / "capi-nostd.toml"


# ---------------------------------------------------------------------------
# The levels: what each image wz builds is optimized for
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Level:
    """An optimization level: the cargo profile a C library is built with at it, which
    `NOSTD_CONFIG` defines; the `opt-level` that profile, or an image's own `release` profile,
    gives the Rust compiler; and the C compiler's like, which the library's zenoh-pico reference is
    built at, so the two sides of a reading are built alike."""
    profile: str
    rust: str
    c: str


#: The levels. Speed: the hot code at `opt-level = 3`, the code that runs once at "s" by crate.
#: Size: every crate at "s". The level is the image's and not a crate's: a generic is compiled in
#: the crate that instantiates it, and nearly all of the library's code is generic code
#: instantiated in the ABI crate (`NOSTD_CONFIG` says what was measured).
LEVELS: Mapping[str, Level] = {
    "speed": Level("capi-nostd", "3", "-O3"),
    "size": Level("capi-nostd-size", "s", "-Os"),
}


@dataclass(frozen=True)
class Image:
    """An image wz builds and the level it is built at. `manifest` is the root manifest of an image
    built as a workspace of its own, whose `release` profile states the level, since cargo reads a
    profile from a workspace's root manifest alone; an image without one is the C library over the
    ABI crate, built by the profile of its level. `cells` are the speed cells that hold the image:
    a move of its level is measured on them before it lands."""
    id: str
    level: str
    about: str
    manifest: str | None = None
    cells: tuple[str, ...] = ()


#: The image the C library is on a host's own target.
HOST_IMAGE = "host-linux"
#: The image the C library is on Windows.
WINDOWS_IMAGE = "host-windows"
#: Every image and its level: the one place a level is chosen. A host's library is held by speed
#: cells and is built at speed; the images of a device, whose budget is its flash, at size.
#: `--check` holds each image's manifest, the profiles of `NOSTD_CONFIG` and the build
#: declaration's library to it, and refuses a workspace under `deploy/` that is no image here.
IMAGES: tuple[Image, ...] = (
    Image(HOST_IMAGE, "speed",
          "the pico C library on a host: the Linux package and a pinning repository's library "
          "(`PROFILE`), the size gate's cases built by `NOSTD_CONFIG` but the Windows twin, and arm W "
          "of the host performance matrix and its instruction counts, which is built in the package "
          "client's form (perf_matrix.py SHAPE_CASES)",
          cells=("deploy/pico_perf_ceiling.json",)),
    Image(WINDOWS_IMAGE, "speed",
          "the Windows DLL (pico_windows_package.py) and its Linux twin, the size case "
          "pico-api-coop-nostd",
          cells=("deploy/pico_perf_ceiling_windows.json", "deploy/pico_perf_ceiling_windows_x86.json")),
    Image("zephyr-capi-pico", "size",
          "the pico C library on Zephyr, and arm W of the MCU speed matrix (deploy/zephyr-mcu-speed)",
          "deploy/zephyr-capi-pico/rust/Cargo.toml", ("deploy/pico_perf_ceiling_mcu.json",)),
    Image("host-slot-node", "size", "the fixed-memory node built from a node declaration",
          "deploy/host-slot-node/Cargo.toml"),
    Image("mcu-admin-node", "size", "the admin node on a Cortex-M board",
          "deploy/mcu-admin-node/Cargo.toml"),
    Image("mcu-freertos-demo", "size", "the FreeRTOS cooperative client",
          "deploy/mcu-freertos-demo/Cargo.toml"),
    Image("mcu-link-noalloc-probe", "size", "the link layer without an allocator",
          "deploy/mcu-link-noalloc-probe/Cargo.toml"),
    Image("mcu-multicast-e2e", "size", "the MCU multicast footprint image",
          "deploy/mcu-multicast-e2e/Cargo.toml"),
    Image("mcu-noheap-probe", "size", "the bare-metal image without a heap",
          "deploy/mcu-noheap-probe/Cargo.toml"),
    Image("mcu-qemu-demo", "size", "the emulated Cortex-M client",
          "deploy/mcu-qemu-demo/Cargo.toml"),
    Image("mcu-session-acceptor", "size", "the MCU session acceptor",
          "deploy/mcu-session-acceptor/Cargo.toml"),
    Image("zephyr-admin-loopback", "size", "the Zephyr admin node over loopback",
          "deploy/zephyr-admin-loopback/rust/Cargo.toml"),
    Image("zephyr-admin-node", "size", "the Zephyr admin node",
          "deploy/zephyr-admin-node/rust/Cargo.toml"),
    Image("zephyr-app", "size", "the Zephyr application image",
          "deploy/zephyr-app/rust/Cargo.toml"),
    Image("zephyr-pico-compare", "size", "the Zephyr image compared with zenoh-pico's",
          "deploy/zephyr-pico-compare/rust/Cargo.toml"),
    Image("zephyr-tls-loopback", "size", "the Zephyr secure channel over loopback",
          "deploy/zephyr-tls-loopback/rust/Cargo.toml"),
)
#: The build declaration, whose library artifact names a profile of `NOSTD_CONFIG`.
BUILD_DECLARATION = "deploy/wz-config.toml"


def image_of(image_id: str) -> Image:
    """The image `image_id` of `IMAGES`, refused when there is none."""
    found = [image for image in IMAGES if image.id == image_id]
    if len(found) != 1:
        raise Refusal(f"{len(found)} image(s) named {image_id!r} in IMAGES, not one")
    return found[0]


def profile_of(image_id: str) -> str:
    """The cargo profile the C library image `image_id` is built with: its level's."""
    return LEVELS[image_of(image_id).level].profile


def level_of_profile(profile: str) -> Level | None:
    """The level whose profile is `profile`, or None for a profile that is no level's."""
    return next((level for level in LEVELS.values() if level.profile == profile), None)


def profile_keys(text: str, name: str) -> dict[str, str] | None:
    """The keys of the table `[profile.<name>]` of the cargo manifest or configuration `text`,
    each value as it is written, or None when the text has no such table."""
    header = f"[profile.{name}]"
    keys: dict[str, str] | None = None
    inside = False
    for line in text.splitlines():
        stated = line.split("#", 1)[0].strip()
        if stated.startswith("["):
            inside = stated == header
            if inside:
                keys = {}
            continue
        if inside and keys is not None and "=" in stated:
            key, value = stated.split("=", 1)
            keys[key.strip()] = value.strip()
    return keys


def workspace_root(text: str) -> bool:
    """Whether the manifest `text` is the root of a workspace of its own."""
    return any(line.strip() == "[workspace]" for line in text.splitlines())


def level_findings(read: Callable[[str], str | None], paths: Iterable[str]) -> list[str]:
    """What keeps `IMAGES` from being the levels the builds take. `read` gives a file's text by its
    path from the checkout's root, None when there is no such file; `paths` are the tracked files
    under `deploy/`. A finding: a level whose profile `NOSTD_CONFIG` does not define at the level's
    `opt-level`, or a size profile that is not the speed profile with its level alone changed; an
    image named twice, of no level, of a cell file that is not there, or whose manifest's `release`
    profile states another level; a workspace under `deploy/` that is no image; and a profile of the
    build declaration that is a level's and not the host image's."""
    out: list[str] = []
    config_path = NOSTD_CONFIG.relative_to(ROOT).as_posix()
    config = read(config_path)
    if config is None:
        return [f"{config_path}, which defines the levels' profiles, is not there"]
    for name, level in LEVELS.items():
        keys = profile_keys(config, level.profile)
        if keys is None:
            out.append(f"level {name}: {config_path} defines no profile {level.profile}")
        elif keys.get("opt-level", "").strip('"') != level.rust:
            out.append(f"level {name}: {config_path}'s profile {level.profile} states opt-level "
                       f"{keys.get('opt-level', 'none')}, not {level.rust}")
    size = profile_keys(config, LEVELS["size"].profile) or {}
    if size and (size.get("inherits", "").strip('"') != LEVELS["speed"].profile
                 or set(size) != {"inherits", "opt-level"}):
        out.append(f"{config_path}'s profile {LEVELS['size'].profile} is not {LEVELS['speed'].profile} "
                   "with its opt-level alone changed")
    ids = [image.id for image in IMAGES]
    out += [f"the image {i} is named {ids.count(i)} times" for i in sorted(set(ids)) if ids.count(i) > 1]
    for image in IMAGES:
        if image.level not in LEVELS:
            out.append(f"the image {image.id} is at {image.level!r}, which is no level of LEVELS")
            continue
        out += [f"the image {image.id}'s cells {cell} are not there" for cell in image.cells
                if read(cell) is None]
        if image.manifest is None:
            continue
        text = read(image.manifest)
        if text is None:
            out.append(f"the image {image.id}'s manifest {image.manifest} is not there")
            continue
        stated = (profile_keys(text, "release") or {}).get("opt-level")
        if stated is None or stated.strip('"') != LEVELS[image.level].rust:
            out.append(f"{image.manifest}: its release profile states opt-level {stated or 'none'}, and "
                       f"the image {image.id} is at the {image.level} level ({LEVELS[image.level].rust})")
    declared = {image.manifest for image in IMAGES}
    for path in sorted(paths):
        if not path.endswith("/Cargo.toml") or path in declared:
            continue
        text = read(path)
        if text is not None and workspace_root(text):
            out.append(f"{path} is a workspace of its own and no image of IMAGES: name its level there")
    declaration = read(BUILD_DECLARATION) or ""
    host = profile_of(HOST_IMAGE)
    for named in re.findall(r'^cargo_profile\s*=\s*"([^"]+)"', declaration, re.MULTILINE):
        if level_of_profile(named) is not None and named != host:
            out.append(f"{BUILD_DECLARATION} builds the library with {named}, and the image "
                       f"{HOST_IMAGE} is at the {image_of(HOST_IMAGE).level} level ({host})")
    return out


#: The profile of a library built for a host, the host image's (`IMAGES`).
PROFILE = profile_of(HOST_IMAGE)
#: The relative relocations packed, which asks for glibc 2.36 (docs/c-abi-size-diet.md T6).
PACKED_RELOCS = "capi-packed-relocs"
#: The unwind tables discarded, and GNU ld named, which honours it (T7).
DISCARD_UNWIND = "capi-discard-unwind-tables"
#: The input sections laid out by alignment, largest first, so no size follows their order.
SORT_SECTIONS = "capi-sort-sections"
#: Every import bound when the library is loaded, and its C compiled to call them as its Rust does.
BIND_NOW = "capi-bind-now"
#: The code a traced run executed laid out together (docs/size/win-budget/rss.md section 5.4), by a plan
#: of the library's own build (`own_plan`) or a list the build is given: no configuration file, since a
#: plan is made of the build it lays out (docs/design/rss-parity.md section 7.6).
RUN_TEXT = "capi-run-text"
#: The form wz packages a library without `std` in on GNU/Linux: the configurations named after
#: `NOSTD_CONFIG`, in order. The size gate's package cases take this list.
RELEASE_FORM = (PACKED_RELOCS, DISCARD_UNWIND, SORT_SECTIONS, BIND_NOW, RUN_TEXT)
#: Those of the form a linked library holds no mark of, so `form_findings` cannot read them: the
#: order of its input sections is gone once they are laid out, and the C runtime's own objects keep a
#: stub whatever the library's C does. The size gate holds the order by the arguments its linker was
#: given and the linker that wrote the library (`link_findings`).
UNMARKED_FORM = (SORT_SECTIONS, BIND_NOW)
#: The configurations a build may add, by the name `--with-config` takes: the form's files.
EXTRA_CONFIGS = tuple(name for name in RELEASE_FORM if name != RUN_TEXT)
#: What those configurations hand the linker (the size gate's selftest holds each file to it).
GNU_LD = "-fuse-ld=bfd"
PACKED_RELOCS_LINK = "-Wl,-z,pack-relative-relocs"
SORT_SECTIONS_LINK = "-Wl,--sort-section=alignment"
BIND_NOW_LINK = "-Wl,-z,now"
#: What the C of a library linked with `BIND_NOW_LINK` is compiled with (`NO_PLT_C_FLAG` of
#: wz-cdylib-build, read by its build scripts), and so its reference's.
NO_PLT_CFLAG = "-fno-plt"
DISCARD_UNWIND_SCRIPT = "crates/wz-capi-pico/link/discard-unwind-tables.ld"
#: The C compiler's like of the profile's `-C force-unwind-tables=no`: the file wz-cdylib-build
#: reads for the build scripts that compile C into the library (`no_unwind_c_flags`), and
#: `no_unwind_cflags` here.
NO_UNWIND_CFLAGS_FILE = CRATES / "wz-cdylib-build" / "no-unwind.cflags"


def flags_of(text: str) -> tuple[str, ...]:
    """The flags of a flags file: one per line, blank lines and `#` comments left out."""
    lines = (line.strip() for line in text.splitlines())
    return tuple(line for line in lines if line and not line.startswith("#"))


def no_unwind_cflags(flags_file: pathlib.Path = NO_UNWIND_CFLAGS_FILE) -> tuple[str, ...]:
    """The flags of `flags_file`; none in a tree older than it, whose wz-cdylib-build builds no C
    without its unwind tables. Where a source of that crate names the file and it is not there, the
    file is lost and not yet to come, which is refused.

    It is read where the flags are asked and never as this module is imported: the reader of a
    commit's lanes (`dll_lanes.py`) imports this module in the tree of whatever commit it reads, one
    older than the file among them."""
    try:
        return flags_of(flags_file.read_text(encoding="utf-8"))
    except FileNotFoundError:
        named_by = [source.as_posix() for source in sorted(flags_file.parent.glob("src/**/*.rs"))
                    if flags_file.name in source.read_text(encoding="utf-8")]
    if named_by:
        raise Refusal(f"{flags_file.as_posix()} is not there, and {named_by[0]} names it")
    return ()


#: What a linked library holds that says a configuration reached it.
PACKED_RELOCS_SECTION = ".relr.dyn"
UNWIND_SECTION = ".eh_frame"
RUN_TEXT_SECTION = ".text.run"
#: How a configuration names a linker script: by a path from the directory cargo runs the linker
#: in, which is wz's root for a member of wz's workspace.
SCRIPT_PATH_RE = re.compile(r"(-T,)(crates/wz-capi-pico/link/[A-Za-z0-9_.-]+)")
TOOLCHAIN_FILE = ROOT / "rust-toolchain.toml"
#: Where the build's rendered files go, under the repository's target directory.
RENDERED_DIR = "wz-capi-build"
#: The feature of a pinning repository's crate that reaches every feature of the ABI crate, never
#: built: cargo resolves the lockfile with the crate's own features alone, so without it the
#: packages a preset's features bring are missing from the lock and resolved at their newest
#: versions on every build, which nothing writes down.
LOCK_FEATURE = "wz-lock"
#: The ABI crate's feature that turns on every other one of its features, never built, which
#: `LOCK_FEATURE` names: the list of the ABI crate's features is the ABI crate's, so a pinning
#: repository's lock follows the features of the wz it pins with no copy of them to fall behind.
LOCK_AGGREGATE = "pinning-lock"


class Refusal(Exception):
    """The build cannot be resolved as asked."""


def run(cmd: list[str], cwd: pathlib.Path) -> str:
    proc = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8")
    if proc.returncode != 0:
        raise Refusal(f"{' '.join(cmd[:3])} failed ({proc.returncode}): {proc.stderr.strip()[-400:]}")
    return proc.stdout


# ---------------------------------------------------------------------------
# Pure pieces (the selftest drives them)
# ---------------------------------------------------------------------------


def member(metadata: Mapping, name: str) -> dict:
    """The workspace member named `name` of `metadata`, refused when there is none."""
    found = [p for p in metadata.get("packages", [])
             if p["name"] == name and p["id"] in metadata.get("workspace_members", [])]
    if len(found) != 1:
        raise Refusal(f"{name} is no member of the workspace")
    return found[0]


def library_name(pkg: Mapping) -> str:
    """The name of the crate's cdylib target, the library's; refused when it has none."""
    names = [t["name"] for t in pkg.get("targets", []) if "cdylib" in t.get("kind", [])]
    if len(names) != 1:
        raise Refusal(f"{pkg['name']} has {len(names)} cdylib target(s), not one: the library is the "
                      "crate's cdylib")
    return names[0]


def dependency_key(pkg: Mapping) -> str:
    """The key under which the crate depends on `ABI_CRATE` (its rename, or the name), which its
    features are named through; refused when it does not."""
    keys = [d.get("rename") or d["name"] for d in pkg.get("dependencies", [])
            if d["name"] == ABI_CRATE and d.get("kind") is None]
    if not keys:
        raise Refusal(f"{pkg['name']} does not depend on {ABI_CRATE}, whose library it builds")
    return keys[0]


def aggregate_findings(table: Mapping[str, list[str]]) -> list[str]:
    """What keeps the ABI crate's `LOCK_AGGREGATE`, in its features `table`, from turning on every
    other feature of the crate but `default`: no such feature, a feature it misses, or an entry
    that is no feature of the crate."""
    reached = table.get(LOCK_AGGREGATE)
    if reached is None:
        return [f"{ABI_CRATE} has no feature {LOCK_AGGREGATE}, which a pinning repository's lock names"]
    missing = sorted(f for f in table if f not in ("default", LOCK_AGGREGATE) and f not in reached)
    foreign = sorted(set(reached) - set(table) | ({"default", LOCK_AGGREGATE} & set(reached)))
    out = [f"{ABI_CRATE}'s {LOCK_AGGREGATE} misses {', '.join(missing)}, so a pinning repository's lock "
           "misses what they bring"] if missing else []
    out += [f"{ABI_CRATE}'s {LOCK_AGGREGATE} names {', '.join(foreign)}, which is no other feature of the "
            "crate"] if foreign else []
    return out


def manifest_findings(text: str) -> list[str]:
    """`aggregate_findings` of the ABI crate's manifest `text`; a features table that cannot be read
    is a finding."""
    try:
        table = nondefault_feature_legs_gate.manifest_features(text)
    except ValueError as err:
        return [f"{ABI_MANIFEST}: {err}"]
    return aggregate_findings(table)


def abi_manifest(root: pathlib.Path, spec: str | None) -> str:
    """The text of `ABI_MANIFEST` under `root`: the checkout's, or, for a `spec` that ends in a colon,
    what git holds there (`:` the index, `REV:` a commit)."""
    if spec is None:
        return (root / ABI_MANIFEST).read_text(encoding="utf-8")
    if not spec.endswith(":"):
        raise Refusal(f"--check {spec}: names neither the index (:) nor a commit (REV:)")
    return run(["git", "show", f"{spec}{ABI_MANIFEST}"], root)


def tree_files(root: pathlib.Path, spec: str | None) -> tuple[Callable[[str], str | None], list[str]]:
    """How `level_findings` reads the tree under `root`: a reader of a file's text by its path, None
    for a file that is not there, and the tracked files under `deploy/`; the checkout's, or, for a
    `spec` that ends in a colon, what git holds there (`:` the index, `REV:` a commit)."""
    if spec is not None and not spec.endswith(":"):
        raise Refusal(f"--check {spec}: names neither the index (:) nor a commit (REV:)")

    def read(path: str) -> str | None:
        if spec is None:
            where = root / path
            return where.read_text(encoding="utf-8") if where.is_file() else None
        shown = subprocess.run(["git", "show", f"{spec}{path}"], cwd=root, capture_output=True,
                               text=True, encoding="utf-8")
        return shown.stdout if shown.returncode == 0 else None

    listing = (["git", "ls-files", "--", "deploy"] if spec in (None, ":")
               else ["git", "ls-tree", "-r", "--name-only", spec[:-1], "--", "deploy"])
    return read, run(listing, root).splitlines()


def check(root: pathlib.Path, spec: str | None) -> int:
    findings = [f"{ABI_MANIFEST}: {finding}" for finding in manifest_findings(abi_manifest(root, spec))]
    findings += level_findings(*tree_files(root, spec))
    for finding in findings:
        print(f"  capi-library-build FAIL: {finding}", file=sys.stderr)
    if findings:
        return 1
    print(f"  capi-library-build OK: {ABI_CRATE}'s {LOCK_AGGREGATE} reaches every other feature of the crate")
    print(f"  capi-library-build OK: {len(IMAGES)} image(s) at the level IMAGES gives each")
    return 0


def lock_feature_findings(pkg: Mapping, key: str, abi_table: Mapping[str, list[str]]) -> list[str]:
    """What keeps the crate's lockfile from holding every package a preset's build can bring: no
    `LOCK_FEATURE`, one that does not name the ABI crate's `LOCK_AGGREGATE` through `key`, or
    that aggregate missing a feature of the ABI crate, whose features table is `abi_table`
    (`aggregate_findings`)."""
    reached = pkg.get("features", {}).get(LOCK_FEATURE)
    if reached is None:
        return [f"{pkg['name']} has no feature {LOCK_FEATURE} naming {key}/{LOCK_AGGREGATE}, so its lock "
                "cannot hold what a preset's build brings"]
    out = [] if f"{key}/{LOCK_AGGREGATE}" in reached else [
        f"{pkg['name']}'s {LOCK_FEATURE} does not name {key}/{LOCK_AGGREGATE}, the feature of {ABI_CRATE} "
        "that reaches every other one"]
    return out + aggregate_findings(abi_table)


def abi_feature_table(metadata: Mapping) -> dict[str, list[str]]:
    """The features table of the ABI crate: each feature and what it turns on."""
    found = [p for p in metadata.get("packages", []) if p["name"] == ABI_CRATE]
    return dict(found[0].get("features", {})) if found else {}


def wz_checkout(metadata: Mapping) -> pathlib.Path:
    """The checkout of wz the repository pins: two directories above `ABI_CRATE`'s manifest."""
    found = [p for p in metadata.get("packages", []) if p["name"] == ABI_CRATE]
    if len(found) != 1:
        raise Refusal(f"{ABI_CRATE} is {len(found)} package(s) of the build's graph, not one")
    return pathlib.Path(found[0]["manifest_path"]).parents[2]


def respelled(args: list[str], key: str) -> list[str]:
    """wz's cargo arguments of a pico build (`wz_config.build_of`), whose features are the ABI
    crate's own (`os-host`) or named through wz's key on it (`abi/os-host`), with each feature
    named through the crate's dependency key `key` instead: the crate built is the library's, which
    declares none of them itself."""
    out: list[str] = []
    listing = False
    for arg in args:
        if listing:
            arg = ",".join(key + "/" + f.split("/", 1)[-1] for f in arg.split(",") if f)
        listing = arg == "--features"
        out.append(arg)
    return out


def toolchain_finding(version: str, pinned: str, asked: str | None = None) -> str | None:
    """A finding when the `rustc -vV` text `version` is not of the release `asked`, the one a caller names
    for this build in the place of wz's, or, when it names none, `pinned`."""
    release = next((line.split(":", 1)[1].strip() for line in version.splitlines()
                    if line.startswith("release:")), None)
    if release == (asked or pinned):
        return None
    if asked is not None:
        return f"the toolchain is rustc {release or 'unknown'}, and the build asks for {asked}"
    return f"the toolchain is rustc {release or 'unknown'}, and wz is built with {pinned} (rust-toolchain.toml)"


def pinned_channel(text: str) -> str:
    """The channel of a `rust-toolchain.toml`."""
    match = re.search(r'^channel\s*=\s*"([^"]+)"', text, re.M)
    if not match:
        raise Refusal("rust-toolchain.toml names no channel")
    return match.group(1)


def lock_packages(text: str) -> set[tuple[str, str]]:
    """The (name, version) of every package a `Cargo.lock` resolves."""
    out: set[tuple[str, str]] = set()
    name = None
    for line in text.splitlines():
        line = line.strip()
        if line == "[[package]]":
            name = None
        elif line.startswith("name = "):
            name = line.split("=", 1)[1].strip().strip('"')
        elif line.startswith("version = ") and name is not None:
            out.add((name, line.split("=", 1)[1].strip().strip('"')))
            name = None
    return out


def tree_packages(text: str) -> list[tuple[str, str, bool]]:
    """(name, version, from a registry) of every package `cargo tree --prefix none --format {p}`
    prints, each once in the order printed: a path or git package prints its source in parentheses
    after the version, a registry package nothing but the marks `(*)` and `(proc-macro)`."""
    out: dict[tuple[str, str], bool] = {}
    for line in text.splitlines():
        words = line.split()
        if len(words) < 2 or not words[1].startswith("v"):
            continue
        local = any(w.startswith("(") and w not in ("(*)", "(proc-macro)") for w in words[2:])
        out.setdefault((words[0], words[1][1:]), not local)
    return [(name, version, registry) for (name, version), registry in out.items()]


def lock_findings(graph: list[tuple[str, str, bool]], wz_lock: set[tuple[str, str]]) -> list[str]:
    """A registry package of the library's graph (`tree_packages`) at a version wz's lock does not
    resolve: the library would be built from another graph than wz's. wz's own packages, from its
    checkout, are not read."""
    return [f"{name} {version} is not the version Cargo.lock resolves"
            for name, version, registry in graph if registry and (name, version) not in wz_lock]


def patched_names(manifest: str) -> set[str]:
    """The packages a manifest's `[patch.crates-io]` table replaces."""
    out: set[str] = set()
    inside = False
    for line in manifest.splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            inside = stripped == "[patch.crates-io]"
            continue
        match = re.match(r"^([A-Za-z0-9_-]+)\s*=", stripped) if inside else None
        if match:
            out.add(match.group(1))
    return out


def rendered_config(text: str, root: pathlib.Path) -> str:
    """A configuration's text with each linker script it names by a path from wz's root, `root`,
    named by its absolute path."""
    return SCRIPT_PATH_RE.sub(lambda m: m.group(1) + (root / m.group(2)).as_posix(), text)


def form_items(target: str, without: Iterable[str] = ()) -> tuple[str, ...]:
    """The configurations of the package form on `target`, but those `without` names; none on a target
    other than a GNU/Linux one, whose linker and loader they are for."""
    left_out = set(without)
    unknown = sorted(left_out - set(RELEASE_FORM))
    if unknown:
        raise Refusal(f"{', '.join(unknown)} is not a configuration of the package form ({', '.join(RELEASE_FORM)})")
    if not re.search(r"-linux-gnu\w*$", target):
        return ()
    return tuple(name for name in RELEASE_FORM if name not in left_out)


def release_configs(target: str, out_dir: pathlib.Path, without: Iterable[str] = ()) -> list[pathlib.Path]:
    """Every configuration file of the library's package build for `target`, as `cargo_command` takes
    them: the profile's and those of `form_items`, rendered into `out_dir` where one names a linker
    script."""
    out_dir.mkdir(parents=True, exist_ok=True)
    return [NOSTD_CONFIG, *extra_configs([name for name in form_items(target, without) if name in EXTRA_CONFIGS],
                                         out_dir)]


def reference_form(target: str, without: Iterable[str] = ()) -> tuple[tuple[str, ...], tuple[str, ...]]:
    """The linker arguments and the C flags that build a C library, the reference a library built with
    `release_configs` is measured against, in the same form: GNU ld where the form names it, packed
    relocations, no unwind tables, compiled without and the C runtime's own discarded at the link, its
    imports bound at load and called through their addresses on x86-64, and its input sections sorted alike, an option of the linker any C library can be linked with. The
    laid-out code has no like: its order is a trace of wz's own functions."""
    items = form_items(target, without)
    link: list[str] = []
    cflags: tuple[str, ...] = ()
    if DISCARD_UNWIND in items:
        link += [GNU_LD, f"-Wl,-T,{(ROOT / DISCARD_UNWIND_SCRIPT).as_posix()}"]
        cflags = no_unwind_cflags()
    if PACKED_RELOCS in items:
        link.append(PACKED_RELOCS_LINK)
    if SORT_SECTIONS in items:
        link.append(SORT_SECTIONS_LINK)
    if BIND_NOW in items and target.startswith("x86_64-"):
        link.append(BIND_NOW_LINK)
        cflags += (NO_PLT_CFLAG,)
    return tuple(link), cflags


#: The name a plan a library's link is laid out by is kept under (`kept_by_content`, `laid_out_args`), which
#: a reader of its linker arguments knows it by.
PLAN_NAME = re.compile(r"run-text-[0-9a-f]{16}\.ld")


def kept_by_content(text: str, out_dir: pathlib.Path, suffix: str) -> pathlib.Path:
    """`text` in a file of `out_dir` named by its content, so a link whose arguments name it is made again
    when the content moves, and only then."""
    out_dir.mkdir(parents=True, exist_ok=True)
    path = out_dir / f"run-text-{hashlib.sha256(text.encode()).hexdigest()[:16]}{suffix}"
    path.write_text(text, encoding="utf-8", newline="\n")
    return path


def run_text_lines(run_text_list: pathlib.Path) -> tuple[str, list[str]]:
    """The list `run_text_list` (`run_text.py`), its text and its lines; refused when it is none, or
    lists no function."""
    try:
        text = run_text_list.read_text(encoding="utf-8")
        lines = run_text.run_text_parts(text)[1]
    except (OSError, UnicodeDecodeError, run_text.Refused) as err:
        raise Refusal(f"{run_text_list} is no list of a run's code: {err}") from err
    if not lines:
        raise Refusal(f"{run_text_list} lists no function")
    return text, lines


def first_link_args(link_map: pathlib.Path) -> tuple[str, ...]:
    """What the first link of a Windows library is given beside its own arguments, so the second can
    lay its code out (`ordered_link_args`): its map, the names left mangled."""
    return ("-C", f"link-arg=/lldmap:{link_map}", "-C", "link-arg=/demangle:no")


def ordered_link_args(target: str, listed: pathlib.Path, lines: Iterable[str], link_map: pathlib.Path,
                      out_dir: pathlib.Path,
                      functions: Iterable[str] | None = None) -> tuple[tuple[str, str], run_text.Placing]:
    """What the second link of a Windows library is given to lay out together the functions the
    `lines` of `listed` name: lld-link's order file, its names those the map of the first link
    (`first_link_args`) holds, and what the list places there (`run_text.placing`, `functions` the
    patterns of the link it was traced on where they are known). Refused, and nothing linked, where
    the list is not of this library's build: a map that holds none of its functions, or fewer than
    `run_text.DLL_HELD_SHARE` of them, whose link would lie as the linker orders it in all but name."""
    lines = list(lines)
    try:
        listing = link_map.read_text(encoding="utf-8", errors="replace")
    except OSError as err:
        raise Refusal(f"the first link wrote no map at {link_map}: {err.strerror}") from err
    placed = run_text.placing(lines, listing, target.startswith("i686-"),
                              None if functions is None else list(functions))
    if not placed.names:
        raise Refusal(f"{link_map} names no function {listed} lists")
    if not placed.lays_out():
        raise Refusal(f"{listed} is of another build: {placed.held} of its {placed.lines} line(s) name a function of "
                      f"the library {link_map} maps, under the {run_text.DLL_HELD_SHARE:.0%} a list lays out from; "
                      f"first absent: {'; '.join(placed.absent[:3])}")
    order = kept_by_content("".join(f"{name}\n" for name in placed.names), out_dir, ".order")
    return ("-C", f"link-arg=/ORDER:@{order}"), placed


def laid_out_args(run_text_list: pathlib.Path, out_dir: pathlib.Path) -> tuple[str, str]:
    """The arguments of a library's own compile that lay its code out by the list `run_text_list` (`run_text.py`)
    at its GNU/Linux link, the list kept in `out_dir` by its content (`kept_by_content`), so a link is made again
    when the list moves and only then. One rule for the package build of a library (`release_command`) and the
    builds the size gate plans (`capability_cost_gate.case_build`), which the performance matrix times."""
    text, _ = run_text_lines(run_text_list)
    script = kept_by_content(text, out_dir, ".ld").resolve()
    return "-C", f"link-arg=-Wl,-T,{script.as_posix()}"


def release_command(manifest: pathlib.Path, crate: str, target: str, feature_args: list[str],
                    out_dir: pathlib.Path, *, without: Iterable[str] = (),
                    run_text_list: pathlib.Path | None = None, configs: Iterable[pathlib.Path | str] = (),
                    **options) -> list[str]:
    """The cargo command of the library's package build (`cargo_command`, whose `options` it takes) in
    the package form but the configurations `without` names, `configs` named after them.
    `run_text_list` is the plan the library's code is laid out by (`RUN_TEXT`); it reaches the library's
    link alone, so another plan compiles no dependency again. Where the form lays code out the build
    takes one, and none is refused: `without` leaving `RUN_TEXT` out is the first link, the build a plan
    is made of (`own_plan`). On a target whose form has no plan one is refused: a Windows link takes
    one from a map (`ordered_link_args`)."""
    left_out = set(without)
    laying = RUN_TEXT in form_items(target, left_out)
    if run_text_list is None:
        if laying:
            raise Refusal(f"the package form lays the library's code out by a plan on {target}: give one "
                          f"(--run-text LIST, or the plan --print makes of the build), or leave {RUN_TEXT} out")
        return cargo_command(manifest, crate, target,
                             [*release_configs(target, out_dir, left_out), *configs], feature_args, **options)
    if not laying:
        raise Refusal(f"the package form lays no code out by a list on {target}" if RUN_TEXT not in left_out
                      else f"a list is given, and {RUN_TEXT} is left out of the form")
    laid_out = laid_out_args(run_text_list, out_dir)
    if options.pop("tool", "rustc") != "rustc":
        raise Refusal("a list of its own reaches the library's link by `cargo rustc` alone")
    return cargo_command(manifest, crate, target,
                         [*release_configs(target, out_dir, left_out), *configs], feature_args,
                         tool="rustc", rustc_args=(*laid_out, *options.pop("rustc_args", ())), **options)


#: The command that makes the plan of a first link: one run of wz's cells against it under the tracer. Its script is
#: named from ROOT, where `own_plan` runs it: a literal reads as nothing until code names it, and a path computed here
#: would make every module that imports this one read the script, and all that its other modes build.
PACKAGE_PLAN = ("bash", "scripts/pico-compare.sh", "package-plan")


def tracer_refusal(which: Callable[[str], str | None] = shutil.which) -> str:
    """Why no plan can be made here, or an empty text: the tracer (`run_text.TEXT_TRACE_TOOL`) is not on PATH."""
    tool = run_text.TEXT_TRACE_TOOL[0]
    return "" if which(tool) else f"no {tool} on PATH: a GNU/Linux C library is laid out by the plan of its own trace"


def own_plan(first: pathlib.Path, include: pathlib.Path, out: pathlib.Path, store: pathlib.Path,
             runner: Callable[..., subprocess.CompletedProcess] = subprocess.run,
             which: Callable[[str], str | None] = shutil.which) -> pathlib.Path:
    """The plan of the first link `first`, written to `out`: the matrix's cells run against it under the tracer, its
    probe compiled against the headers `include` of that build (`PACKAGE_PLAN`), the plan kept in `store`. What the
    command says goes to stderr. Refused, with its exit, where the tracer is missing, the command made no plan, or the
    plan lists nothing: a package build is not linked in the linker's own order in its place."""
    why = tracer_refusal(which)
    if why:
        raise Refusal(why)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.unlink(missing_ok=True)
    made = runner([*PACKAGE_PLAN, "--first-link", str(first.resolve()), "--include", str(include.resolve()),
                   "--out", str(out.resolve()), "--store", str(store.resolve())],
                  cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    sys.stderr.write(made.stdout or "")
    if made.returncode != 0:
        raise Refusal(f"no plan of {first.name} was made: {' '.join(PACKAGE_PLAN[1:])} exited {made.returncode}")
    run_text_lines(out)
    return out


def stage_headers(include: pathlib.Path, config_h: str) -> None:
    """The headers a program compiles against a pico library, written under `include`: zenoh-pico's API as its
    install lays it out (`pico_windows_package.stage_pico_headers`), wz's own as every package of the
    library's threading arm holds them (`capi_headers.stage`), and `config_h`, the config.h of the
    library's build, which states that arm (`capi_headers.arm_of`)."""
    import capi_headers
    import pico_windows_package

    try:
        arm = capi_headers.arm_of(config_h)
        pico_windows_package.stage_pico_headers(pico_windows_package.PICO_TREE, include, arm == capi_headers.MULTI_THREADED)
        capi_headers.stage(include, arm)
    except (pico_windows_package.Refusal, capi_headers.Unshippable) as err:
        raise Refusal(f"the headers of the pico library were not staged: {err}") from None
    (include / "zenoh-pico" / "config.h").write_text(config_h, encoding="utf-8", newline="\n")


def built_library(stdout: str, library: str) -> pathlib.Path:
    """The shared library cargo's JSON messages `stdout` say it linked for the cdylib target `library`."""
    found = []
    for line in stdout.splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if (isinstance(message, dict) and message.get("reason") == "compiler-artifact"
                and message.get("target", {}).get("name") == library
                and "cdylib" in message.get("target", {}).get("kind", [])):
            found += [pathlib.Path(name) for name in message.get("filenames", []) if name.endswith(".so")]
    if len(found) != 1:
        raise Refusal(f"cargo linked {len(found)} shared librar{'y' if len(found) == 1 else 'ies'} of {library}, "
                      "not one")
    return found[0]


def form_facts(data: bytes) -> dict:
    """What the package form made of the linked library `data`: the oldest glibc that loads it
    (`elf_facts.glibc_floor`), whether its relative relocations are packed, whether it holds unwind
    tables, and the bytes of its laid-out code."""
    sizes = {s.name: s.size for s in elf_facts.sections(data)}
    return {"glibc_floor": elf_facts.glibc_floor(elf_facts.version_tags(data)),
            "packed_relocations": PACKED_RELOCS_SECTION in sizes,
            "unwind_tables": UNWIND_SECTION in sizes,
            "laid_out_code_bytes": sizes.get(RUN_TEXT_SECTION, 0)}


def form_findings(data: bytes, without: Iterable[str] = ()) -> list[str]:
    """What of the package form, but the configurations `without` names, did not reach the linked
    GNU/Linux library `data`: a linker that drops a configuration says so in no exit code. Those of
    `UNMARKED_FORM` leave nothing in the library to read."""
    items = form_items("x86_64-unknown-linux-gnu", without)
    facts = form_facts(data)
    out = []
    if PACKED_RELOCS in items and not facts["packed_relocations"]:
        out.append(f"{PACKED_RELOCS}: no {PACKED_RELOCS_SECTION}, so its relative relocations are not packed")
    elif PACKED_RELOCS in items and elf_facts.DT_RELR_NEED not in elf_facts.version_tags(data):
        out.append(f"{PACKED_RELOCS}: no need of {elf_facts.DT_RELR_NEED}, so a glibc older than 2.36 loads it "
                   "with its pointers unrelocated")
    if DISCARD_UNWIND in items and facts["unwind_tables"]:
        out.append(f"{DISCARD_UNWIND}: it holds {UNWIND_SECTION}, which only GNU ld discards")
    if RUN_TEXT in items and not facts["laid_out_code_bytes"]:
        out.append(f"{RUN_TEXT}: no {RUN_TEXT_SECTION}, so no function of it is laid out")
    return out


def form_of(library: pathlib.Path, without: Iterable[str]) -> int:
    """`--form-of` (module doc)."""
    data = library.read_bytes()
    try:
        facts, findings = form_facts(data), form_findings(data, without)
    except elf_facts.ElfError as err:
        raise Refusal(f"{library}: {err}") from err
    print(json.dumps(facts))
    for finding in findings:
        print(f"  capi-library-build FAIL: {library.name}: {finding}", file=sys.stderr)
    return 1 if findings else 0


def target_args(target: str) -> list[str]:
    """How a C library's build names the target it is built for. It is always named, so the
    library's files are under `<target dir>/<target>/<profile>` and a configuration's flags reach
    the library and not the build scripts; every build of a C library spells it here (this
    module's, wz's packages, the size cases), so their paths, and the bytes that name them, agree."""
    return ["--target", target]


def cargo_command(manifest: pathlib.Path, crate: str, target: str, configs: list[pathlib.Path | str],
                  feature_args: list[str], *, profile: str | None = PROFILE, tool: str = "build",
                  target_dir: pathlib.Path | None = None, message_format: str | None = None,
                  rustc_args: tuple[str, ...] = ()) -> list[str]:
    """The cargo command that builds the library `crate` of the workspace of `manifest` for
    `target`: locked to its lock, by `profile` (the dev profile when None), each configuration of
    `configs` named in order (a file's path, or a `KEY=VALUE` of cargo's), and the features of
    `feature_args`; `tool` `rustc` hands `rustc_args` to the library's own compile, after the one that keeps
    the paths they hold out of the name cargo gives it (`build_normalization.SHIP_UNNAMED`). The one
    composition of the library's build, wz's packages and a pinning repository's alike."""
    argv = ["cargo", tool, "--manifest-path", str(manifest), "-p", crate, "--lib", "--locked"]
    if profile is not None:
        argv += ["--profile", profile]
    for config in configs:
        argv += ["--config", str(config)]
    argv += [*target_args(target), *feature_args]
    if target_dir is not None:
        argv += ["--target-dir", str(target_dir)]
    if message_format is not None:
        argv += [f"--message-format={message_format}"]
    if rustc_args:
        if tool != "rustc":
            raise Refusal("arguments of the library's own compile are handed by `cargo rustc` alone")
        argv += ["--", build_normalization.SHIP_UNNAMED, *rustc_args]
    return argv


@dataclass(frozen=True)
class LibraryCrate:
    """The crate whose cdylib is the library, as `library_crate` read and held it."""
    manifest: pathlib.Path
    crate: str
    library: str
    key: str
    metadata: dict


# ---------------------------------------------------------------------------
# The resolution
# ---------------------------------------------------------------------------


def library_crate(manifest: pathlib.Path, crate: str, target: str, library: str | None = None,
                  toolchain: str | None = None) -> LibraryCrate:
    """The library crate `crate` of the workspace of `manifest` for `target`, held to what its build
    needs (module doc): a member whose cdylib is the library (`library` when it is named), which
    depends on `ABI_CRATE` from this checkout, built by wz's toolchain (or the release `toolchain` a
    caller names for this one build), and, outside wz's own workspace, whose `LOCK_FEATURE` names the
    ABI crate's `LOCK_AGGREGATE`, which reaches every feature of the ABI crate."""
    workspace = manifest.parent
    metadata = json.loads(run(build_normalization.metadata_command(manifest, target), workspace))
    pkg = member(metadata, crate)
    name = library_name(pkg)
    if library is not None and name != library:
        raise Refusal(f"{crate}'s library target is {name}, not {library}: a library is named by its target, "
                      "never renamed after the link")
    key = dependency_key(pkg)
    checkout = wz_checkout(metadata)
    if checkout.resolve() != ROOT.resolve():
        raise Refusal(f"the repository pins wz at {checkout}, and this command is that checkout's own: "
                      f"run {checkout / 'scripts' / 'lib' / pathlib.Path(__file__).name}")
    finding = toolchain_finding(run(["rustc", "-vV"], workspace), pinned_channel(TOOLCHAIN_FILE.read_text("utf-8")),
                                toolchain)
    if finding:
        raise Refusal(finding)
    # wz's own workspace has the ABI crate as a member, whose every feature its lock resolves.
    if workspace.resolve() != ROOT.resolve():
        findings = lock_feature_findings(pkg, key, abi_feature_table(metadata))
        if findings:
            raise Refusal("; ".join(findings))
    return LibraryCrate(manifest, crate, name, key, metadata)


def tree_command(manifest: pathlib.Path, crate: str, target: str, feature_args: list[str]) -> list[str]:
    """The `cargo tree` that reads the graph of `crate` as its build with `feature_args` asks it, held
    to the workspace's lock as the build is (`cargo_command`): a stale lock fails the reading and is
    not written."""
    return ["cargo", "tree", "--manifest-path", str(manifest), "-p", crate, *feature_args, "--target", target,
            "--locked", "-e", "normal,build", "--prefix", "none", "--format", "{p}"]


def placed_target_dir(metadata: Mapping, env: Mapping[str, str],
                      checkout: pathlib.Path = ROOT) -> tuple[pathlib.Path, pathlib.Path | None]:
    """The target directory the library's build writes in, and the one its command names: the
    workspace's at its product location (`artifact_root`), named (`--target-dir`) only where that
    moved it, from this checkout to its place under `WZ_ARTIFACT_ROOT`, so the build and the files
    rendered for it are written under the root and nothing into the checkout. A pinning repository's
    own target directory is not this checkout's, and stays as cargo places it. `checkout` is the
    tree whose products move, this one but in the selftest's fixture."""
    own = pathlib.Path(metadata["target_directory"])
    placed = artifact_dir(own, dict(env), checkout)
    return placed, None if placed == artifact_dir(own, {}, checkout) else placed


def graph_refusal(lib: LibraryCrate, target: str, feature_args: list[str]) -> list[tuple[str, str, bool]]:
    """The graph of the build of `lib` with `feature_args` (`tree_packages`), refused when it is not
    wz's: a registry package at a version wz's lock does not hold, or a package wz patches."""
    graph = tree_packages(run(tree_command(lib.manifest, lib.crate, target, feature_args), lib.manifest.parent))
    findings = lock_findings(graph, lock_packages((ROOT / "Cargo.lock").read_text("utf-8")))
    patched = patched_names((ROOT / "Cargo.toml").read_text("utf-8"))
    findings += [f"{name} is a package wz patches ([patch.crates-io]), which reaches no dependent"
                 for name, _, _ in graph if name in patched]
    if findings:
        raise Refusal("; ".join(findings))
    return graph


def library_key(lib: LibraryCrate, target: str, graph: list[tuple[str, str, bool]], args: list[str],
                env_lines: Iterable[str], named: Iterable[str], rustc: str, scenes: bytes, profdata: bytes) -> dict:
    """The key of the library (`library_profile.key_of`) as the record `profdata` of the list `scenes`
    states it: its graph `graph`, its features and limits (`args`, `env_lines` of
    `wz_config.build_of`), the configurations `named` beside the profile's, and the compiler `rustc`
    (`rustc -vV`)."""
    import pico_windows_package

    build = {"features": [feature.split("/", 1)[-1] for feature in named_features(args)],
             "env": dict(line.partition("=")[::2] for line in env_lines)}
    texts = {name: (CRATES / ".cargo" / f"{name}.toml").read_text("utf-8")
             for name in dict.fromkeys([NOSTD_CONFIG.stem, *named])}
    texts["the workspace's profiles"] = library_profile.profile_tables(lib.manifest.read_text("utf-8"))
    return library_profile.key_of(
        metadata=lib.metadata, graph=graph, lock=(lib.manifest.parent / "Cargo.lock").read_text("utf-8"),
        rustc=rustc, target=target, build=pico_windows_package.build_digest(build), configs=texts,
        scenes=scenes, profdata=profdata)


def record_config(lib: LibraryCrate, target: str, graph: list[tuple[str, str, bool]], args: list[str],
                  env_lines: Iterable[str], named: Iterable[str], record: pathlib.Path, out_dir: pathlib.Path,
                  rustc: str) -> pathlib.Path:
    """The configuration that has the library compiled by `record` (`library_profile`), once the record's
    key is this build's (`library_key`). A record of another library is refused by what moved."""
    try:
        why = library_profile.target_refusal(target)
        if why:
            raise Refusal(why)
        held = library_profile.Record(record)
        library_profile.hold(record, held.stated, library_key(lib, target, graph, args, env_lines, named, rustc,
                                                              held.scenes, held.profdata))
        return held.config(out_dir, target)
    except library_profile.Refusal as err:
        raise Refusal(str(err)) from None


#: The configuration of a library whose runs are counted. The table is the target's own, as the one that
#: compiles by a record is, so the build scripts are no part of either.
COUNTED = "[target.{target}]\nrustflags = ['-C', 'profile-generate']\n"


def profdata_tool(cwd: pathlib.Path) -> pathlib.Path:
    """The toolchain's own `llvm-profdata` (its `llvm-tools` component), whose form its compiler reads."""
    host = next((line.split(": ", 1)[1] for line in run(["rustc", "-vV"], cwd).splitlines()
                 if line.startswith("host: ")), "")
    tool = pathlib.Path(run(["rustc", "--print", "sysroot"], cwd).strip()) / "lib/rustlib" / host / "bin/llvm-profdata"
    if not tool.is_file():
        raise Refusal(f"the toolchain has no llvm-profdata ({tool}): install its llvm-tools component, which "
                      "rust-toolchain.toml lists")
    return tool


def make_record(built: Resolution, target: str, record: pathlib.Path, extra: list[str], *, release_form: bool = False,
                without: Iterable[str] = (), host: str | None = None, profdata: pathlib.Path | None = None,
                rustc: str | None = None, recorder: Callable[..., bytes] | None = None,
                headers: Callable[[pathlib.Path], None] | None = None,
                runner: Callable[..., subprocess.CompletedProcess] = subprocess.run,
                scenes_file: pathlib.Path | None = None) -> None:
    """Write the record of the library `built` to `record` and its key beside it (module doc): the library
    compiled as its release is with its runs counted, and every scene of the list beside `record` (or
    `scenes_file`, where `record` is written apart from it) run against it on this host (`host`, this one's when not given), whose own library it must be, with the
    headers of its arm (`headers`, which stages them) before the program. `recorder` is `profile_scenes.record`
    where none is given: named here and by no default, which whoever imports this module reads, and with it the
    whole environment a scene is run with (lane_digest.py)."""
    import pico_windows_package

    recorder = recorder or profile_scenes.record

    lib, out_dir = built.lib, built.out_dir
    why = library_profile.target_refusal(target)
    if why:
        raise Refusal(why)
    if record.suffix != ".profdata":
        raise Refusal(f"{record.name} is no record: a record is a .profdata with its key beside it")
    runs_on = host or host_target()
    if target != runs_on:
        raise Refusal(f"the scenes of a {target} library run on a {target} host, and this one is {runs_on}")
    form = form_items(target, without) if release_form else ()
    scenes_file = scenes_file or record.parent / library_profile.SCENES
    try:
        listed = scenes_file.read_bytes()
        scenes = profile_scenes.read_scenes(listed.decode("utf-8"))
    except (OSError, UnicodeDecodeError, profile_scenes.Refusal) as err:
        raise Refusal(f"no list of scenes for {record.name}: {err}") from err
    where = out_dir / "record"
    shutil.rmtree(where, ignore_errors=True)
    where.mkdir(parents=True)
    counted = where / "counted.toml"
    counted.write_text(COUNTED.format(target=target), encoding="utf-8", newline="\n")
    env = {**os.environ, **dict(line.partition("=")[::2] for line in built.env_lines)}
    beside = [*extra_configs([name for name in extra if name not in form], out_dir), built.ship_config, counted]
    options: dict = {} if built.named is None else {"target_dir": built.named}
    options["message_format"] = "json-render-diagnostics"
    if release_form:
        cmd = release_command(lib.manifest, lib.crate, target, built.feature_args, out_dir,
                              without={*without, RUN_TEXT} & set(RELEASE_FORM), configs=beside, **options)
    else:
        cmd = cargo_command(lib.manifest, lib.crate, target, [NOSTD_CONFIG, *beside], built.feature_args, **options)
    done = runner(cmd, cwd=lib.manifest.parent, env=env, stdout=subprocess.PIPE, text=True)
    if done.returncode != 0:
        raise Refusal(f"the instrumented {lib.library} did not build ({done.returncode})")
    # Kept apart from cargo's own product, which the next build of the profile writes over.
    library = where / built_library(done.stdout, lib.library).name
    shutil.copy2(built_library(done.stdout, lib.library), library)
    include = where / "include"
    try:
        if headers is None:
            stage_headers(include, pico_windows_package.arm_header(
                built.decl, named_features(built.args), env, wz_config.platform_of_triple(built.decl, target)))
        else:
            headers(include)
        counts = recorder(library, include, scenes, where, profdata or profdata_tool(lib.manifest.parent))
    except (pico_windows_package.Refusal, profile_scenes.Refusal, ValueError) as err:
        raise Refusal(str(err)) from None
    named = [*(name for name in form if name in EXTRA_CONFIGS), *extra]
    try:
        key = library_key(lib, target, built.graph, built.args, built.env_lines, named,
                          rustc or run(["rustc", "-vV"], lib.manifest.parent), listed, counts)
    except library_profile.Refusal as err:
        raise Refusal(str(err)) from None
    record.parent.mkdir(parents=True, exist_ok=True)
    record.write_bytes(counts)
    record.with_suffix(".json").write_text(library_profile.key_text(key), encoding="utf-8", newline="\n")


def extra_configs(extra: list[str], out_dir: pathlib.Path) -> list[pathlib.Path]:
    """The configurations `--with-config` names, each by its path, or rendered into `out_dir` with
    its linker scripts named by their absolute path (`rendered_config`)."""
    configs = []
    for name in extra:
        if name not in EXTRA_CONFIGS:
            raise Refusal(f"{name} is not a configuration a build adds ({', '.join(EXTRA_CONFIGS)})")
        text = (CRATES / ".cargo" / f"{name}.toml").read_text("utf-8")
        rendered = rendered_config(text, ROOT)
        if rendered == text:
            configs.append(CRATES / ".cargo" / f"{name}.toml")
        else:
            path = out_dir / f"{name}.toml"
            path.write_text(rendered, encoding="utf-8", newline="\n")
            configs.append(path)
    return configs


def host_target() -> str:
    """The triple of the host this runs on, as wz's toolchain names it (`rustc -vV`)."""
    hosts = [line.split(": ", 1)[1] for line in run(["rustc", "-vV"], ROOT).splitlines() if line.startswith("host: ")]
    if len(hosts) != 1:
        raise Refusal("rustc -vV names no host")
    return hosts[0]


def named_features(args: list[str]) -> list[str]:
    """The features cargo arguments name, none where they name none."""
    return [] if "--features" not in args else [f for f in args[args.index("--features") + 1].split(",") if f]


class OwnPlan(NamedTuple):
    """The plan of a library's own build: the first link that was traced, and the list made of its trace."""
    first: pathlib.Path
    listed: pathlib.Path


def plan_of_build(lib: LibraryCrate, target: str, args: list[str], feature_args: list[str], build_env: Mapping[str, str],
                  decl: dict, out_dir: pathlib.Path, without: Iterable[str], options: Mapping[str, object], *,
                  record: pathlib.Path | None = None, host: str | None = None, runner: Callable[..., subprocess.CompletedProcess] = subprocess.run,
                  which: Callable[[str], str | None] = shutil.which) -> OwnPlan:
    """The plan the build of `lib` for `target` is laid out by: its first link, built here, run against wz's cells
    under the tracer (`own_plan`), the probe compiled against that build's own headers. The trace runs on this host,
    so for another target the first link traced is the same build's for the host (`host`, this one's when not given),
    and the target's link is held to the plan when it is linked by it; the plan places functions by their names, so
    it lays out a target's code where the host's functions are the target's, as the list committed before it did.
    The first link is compiled by the configuration `record` (`record_config`) where it is the target's own: a
    record is of one target, and the plan is of the functions that record compiles.
    Kept, with the headers and the store of plans, under `out_dir`'s `plan/`; its path is the last line of stderr."""
    why = tracer_refusal(which)
    if why:
        raise Refusal(why)
    traced = host or host_target()
    if traced != target and RUN_TEXT not in form_items(traced):
        raise Refusal(f"the plan of a {target} library is traced on this host, {traced}, whose form lays no code out")
    where = out_dir / "plan"
    configs = [build_normalization.ship_remap(lib.manifest, lib.crate, traced, out_dir, dict(build_env))[0]
               ] if traced != target else [] if record is None else [record]
    first_cmd = release_command(lib.manifest, lib.crate, traced, feature_args, out_dir,
                                without={*without, RUN_TEXT} & set(RELEASE_FORM), configs=configs,
                                message_format="json-render-diagnostics", **options)
    built = runner(first_cmd, cwd=lib.manifest.parent, env=dict(build_env), stdout=subprocess.PIPE, text=True)
    if built.returncode != 0:
        raise Refusal(f"the first link of {lib.library} for {traced} did not build ({built.returncode})")
    first = built_library(built.stdout, lib.library)
    import pico_windows_package

    try:
        platform = wz_config.platform_of_triple(decl, traced)
    except ValueError as err:
        raise Refusal(f"the host the plan is traced on is no declared platform: {err}") from err
    include = where / "include"
    shutil.rmtree(include, ignore_errors=True)
    try:
        stage_headers(include, pico_windows_package.arm_header(decl, named_features(args), dict(build_env), platform))
    except pico_windows_package.Refusal as err:
        raise Refusal(str(err)) from None
    plan = own_plan(first, include, where / f"{lib.library}.ld", where / "store", runner, which)
    print(f"capi-library-build: the plan: {plan}", file=sys.stderr)
    return OwnPlan(first, plan)


class Resolution(NamedTuple):
    """The library a build is of, before its form: what `resolve` prints and `make_record` counts."""
    lib: LibraryCrate
    decl: dict
    args: list[str]
    env_lines: list[str]
    feature_args: list[str]
    graph: list[tuple[str, str, bool]]
    out_dir: pathlib.Path
    named: pathlib.Path | None
    ship_config: pathlib.Path


def resolution(manifest: pathlib.Path, crate: str, target: str, presets: list[pathlib.Path],
               env: Mapping[str, str]) -> Resolution:
    """The library `crate` of the workspace of `manifest` for `target` from `presets`, held to what a build
    of it takes (module doc), with the packaging rule written where its products go."""
    lib = library_crate(manifest, crate, target)
    decl = wz_config.load_decl()
    try:
        args, env_lines = wz_config.build_of(decl, "pico", presets)
    except wz_config.PresetError as err:
        raise Refusal(f"the presets do not resolve: {err}") from err
    feature_args = respelled(args, lib.key)
    graph = graph_refusal(lib, target, feature_args)
    target_dir, named = placed_target_dir(lib.metadata, env)
    out_dir = target_dir / RENDERED_DIR
    out_dir.mkdir(parents=True, exist_ok=True)
    ship_config, _, _ = build_normalization.ship_remap(manifest, crate, target, out_dir, env)
    return Resolution(lib, decl, args, env_lines, feature_args, graph, out_dir, named, ship_config)


def resolve(manifest: pathlib.Path, crate: str, target: str, presets: list[pathlib.Path],
            extra: list[str], env: Mapping[str, str] | None = None, *, release_form: bool = False,
            without: Iterable[str] = (), run_text_list: pathlib.Path | None = None,
            profile_record: pathlib.Path | None = None) -> tuple[list[str], list[str]]:
    """The cargo command and the `NAME=value` environment lines of the library `crate` of the
    workspace of `manifest` built for `target` from `presets` (module doc): in the package form less
    `without`, its code laid out by `run_text_list` when one is given, else, where the form lays code
    out, by the plan of its own build, which this builds (`plan_of_build`), and compiled by the record
    `profile_record` when one is given (`record_config`); or with the profile's configuration alone;
    `extra`'s configurations beside."""
    env = os.environ if env is None else env
    lib, decl, args, env_lines, feature_args, graph, out_dir, named, ship_config = resolution(
        manifest, crate, target, presets, env)
    form = form_items(target, without) if release_form else ()
    beside = [*extra_configs([name for name in extra if name not in form], out_dir), ship_config]
    record = None
    if profile_record is not None:
        named_configs = [*(name for name in form if name in EXTRA_CONFIGS), *extra]
        record = record_config(lib, target, graph, args, env_lines, named_configs, profile_record, out_dir,
                               run(["rustc", "-vV"], manifest.parent))
        beside.append(record)
    options = {} if named is None else {"target_dir": named}
    if release_form:
        if run_text_list is None and RUN_TEXT in form:
            run_text_list = plan_of_build(lib, target, args, feature_args,
                                          {**env, **dict(line.partition("=")[::2] for line in env_lines)}, decl,
                                          out_dir, without, options, record=record).listed
        return release_command(manifest, crate, target, feature_args, out_dir, without=without,
                               run_text_list=run_text_list, configs=beside, **options), env_lines
    return cargo_command(manifest, crate, target, [NOSTD_CONFIG, *beside], feature_args, **options), env_lines


def selftest() -> int:
    # Not at the top: a module imported by a tool of a lane reads what it imports there
    # (lane_digest.py), and git_tree reads the whole environment.
    from git_tree import Fixture, git  # noqa: PLC0415

    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  capi-library-build selftest FAIL: {name}", file=sys.stderr)

    def refused(call, why: str) -> bool:
        try:
            call()
        except Refusal as err:
            return why in str(err)
        return False

    lib = {"id": "p", "name": "pinned-lib",
           "targets": [{"name": "pinned_pico", "kind": ["cdylib", "staticlib"]}],
           "dependencies": [{"name": ABI_CRATE, "rename": "abi", "kind": None},
                            {"name": "wz-cdylib-build", "rename": None, "kind": "build"}]}
    metadata = {"workspace_members": ["p"],
                "packages": [lib, {"id": "a", "name": ABI_CRATE,
                                   "manifest_path": "/c/git/checkouts/wz-1/abc/crates/wz-capi-pico/Cargo.toml"}]}
    expect("the crate is the workspace's member, its library its cdylib, its key its dependency's",
           member(metadata, "pinned-lib") is lib and library_name(lib) == "pinned_pico"
           and dependency_key(lib) == "abi")
    expect("a dependency without a rename is named by the package",
           dependency_key({"name": "x", "dependencies": [{"name": ABI_CRATE, "kind": None}]}) == ABI_CRATE)
    expect("a crate no member names, one with no cdylib and one that does not depend on the ABI crate "
           "are refused, by name",
           refused(lambda: member(metadata, "other"), "no member")
           and refused(lambda: library_name({"name": "x", "targets": [{"name": "x", "kind": ["lib"]}]}),
                       "0 cdylib")
           and refused(lambda: dependency_key({"name": "x", "dependencies": [
               {"name": ABI_CRATE, "kind": "dev"}]}), "does not depend"))
    expect("wz's checkout is two directories above the ABI crate's manifest",
           wz_checkout(metadata) == pathlib.Path("/c/git/checkouts/wz-1/abc"))
    expect("wz's feature arguments, the ABI crate's own or named through wz's key, are named through "
           "the crate's own key",
           respelled(["--no-default-features", "--features", "os-host,peer"], "wzc")
           == ["--no-default-features", "--features", "wzc/os-host,wzc/peer"]
           and respelled(["--no-default-features", "--features", "abi/os-host,abi/peer"], "wzc")
           == ["--no-default-features", "--features", "wzc/os-host,wzc/peer"]
           and respelled(["--no-default-features"], "wzc") == ["--no-default-features"])
    expect("the toolchain is held to wz's pin",
           toolchain_finding("rustc 1.97.0 (x)\nrelease: 1.97.0\n", "1.97.0") is None
           and "1.96.0" in (toolchain_finding("release: 1.96.0\n", "1.97.0") or "")
           and pinned_channel('[toolchain]\nchannel = "1.97.0"\n') == "1.97.0")
    expect("a toolchain a caller names for one build is the one it is held to, and wz's own then is not",
           toolchain_finding("release: 1.96.0\n", "1.97.0", "1.96.0") is None
           and toolchain_finding("release: 1.97.0\n", "1.97.0", "1.96.0")
           == "the toolchain is rustc 1.97.0, and the build asks for 1.96.0")
    lock = lock_packages('[[package]]\nname = "heapless"\nversion = "0.8.0"\nsource = "x"\n\n'
                         '[[package]]\nname = "wz-a"\nversion = "0.1.0"\n')
    expect("a lock's packages are read by name and version", lock == {("heapless", "0.8.0"), ("wz-a", "0.1.0")})
    graph = tree_packages("pinned-lib v0.1.0 (/p)\nwz-a v0.1.0 (/c/git/checkouts/wz-1/abc/crates/wz-a)\n"
                          "wz-b v0.1.0 (https://example.invalid/wz?rev=abc#abc)\nheapless v0.8.0\n"
                          "sha2 v0.10.9\nheapless v0.8.0 (*)\nmacros v1.0.0 (proc-macro)\n")
    expect("cargo tree's packages are read once each, a path or git source told from a registry",
           graph == [("pinned-lib", "0.1.0", False), ("wz-a", "0.1.0", False), ("wz-b", "0.1.0", False),
                     ("heapless", "0.8.0", True), ("sha2", "0.10.9", True), ("macros", "1.0.0", True)])
    expect("a registry package at another version than wz's lock is a finding, wz's own packages are not",
           lock_findings(graph, lock | {("macros", "1.0.0")})
           == ["sha2 0.10.9 is not the version Cargo.lock resolves"])
    expect("the packages wz patches are read from its manifest's table alone",
           patched_names('[dependencies]\nx = "1"\n[patch.crates-io]\nring = { path = "a" }\n'
                         'socket2 = { path = "b" }\n[profile.release]\nlto = "thin"\n') == {"ring", "socket2"})
    root = pathlib.Path("/w")
    script = f'"-C", "link-arg=-Wl,-T,{DISCARD_UNWIND_SCRIPT}"'
    expect("a configuration's linker script is named by its absolute path, nothing else moves",
           rendered_config(script, root) == f'"-C", "link-arg=-Wl,-T,/w/{DISCARD_UNWIND_SCRIPT}"'
           and rendered_config('rustflags = ["-C", "x"]', root) == 'rustflags = ["-C", "x"]')
    linux, windows = "x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"
    expect("the package form is every configuration on GNU/Linux but those left out, and none elsewhere",
           form_items(linux) == RELEASE_FORM
           and form_items("armv7-unknown-linux-gnueabihf", [PACKED_RELOCS])
           == (DISCARD_UNWIND, SORT_SECTIONS, BIND_NOW, RUN_TEXT)
           and form_items(windows) == () and form_items("x86_64-unknown-linux-musl") == ())
    expect("a configuration the form does not hold cannot be left out of it",
           refused(lambda: form_items(linux, ["capi-nostd"]), "not a configuration of the package form")
           and refused(lambda: form_items(windows, ["typo"]), "not a configuration of the package form"))
    with tempfile.TemporaryDirectory() as tmp:
        made = release_configs(linux, pathlib.Path(tmp) / "new" / "dir")
        scripts = re.findall(r"-T,([^\"]+)", "".join(p.read_text("utf-8") for p in made))
        expect("the package build's configurations are the profile's, then the form's, their scripts by "
               "absolute paths of this checkout",
               made[0] == NOSTD_CONFIG and [p.stem for p in made[1:]] == list(EXTRA_CONFIGS)
               and RUN_TEXT not in EXTRA_CONFIGS and not (CRATES / ".cargo" / f"{RUN_TEXT}.toml").exists()
               and len(scripts) == 1 and all(pathlib.Path(s).is_absolute() and pathlib.Path(s).is_file()
                                             for s in scripts)
               and release_configs(windows, pathlib.Path(tmp)) == [NOSTD_CONFIG])
    expect("a flags file's flags are its lines, blanks and comments left out",
           flags_of("# a\n\n -x \n#-y\n-z\n") == ("-x", "-z"))
    expect("the C reference drops the unwind tables by the flags the library's C is built with",
           no_unwind_cflags() == ("-fno-asynchronous-unwind-tables", "-fno-unwind-tables"))
    with tempfile.TemporaryDirectory() as tmp:
        older = pathlib.Path(tmp) / "wz-cdylib-build"
        (older / "src").mkdir(parents=True)
        (older / "src" / "lib.rs").write_text("mod pico;\n", encoding="utf-8")
        asked_of = older / NO_UNWIND_CFLAGS_FILE.name
        expect("a tree older than the flags file has none of its flags", no_unwind_cflags(asked_of) == ())
        (older / "src" / "unwind.rs").write_text(f'include_str!("../{asked_of.name}");\n', encoding="utf-8")
        expect("a flags file its crate names and that is not there is refused, not read as no flags",
               refused(lambda: no_unwind_cflags(asked_of), "src/unwind.rs names it"))
        asked_of.write_text("-x\n", encoding="utf-8")
        expect("a flags file that is there is read", no_unwind_cflags(asked_of) == ("-x",))
    expect("a C reference is built in the same form, each part left out where the library leaves it out",
           reference_form(linux)
           == ((GNU_LD, f"-Wl,-T,{(ROOT / DISCARD_UNWIND_SCRIPT).as_posix()}", PACKED_RELOCS_LINK,
                SORT_SECTIONS_LINK, BIND_NOW_LINK), (*no_unwind_cflags(), NO_PLT_CFLAG))
           and reference_form(linux, [DISCARD_UNWIND])
           == ((PACKED_RELOCS_LINK, SORT_SECTIONS_LINK, BIND_NOW_LINK), (NO_PLT_CFLAG,))
           and reference_form(linux, [BIND_NOW])[1] == no_unwind_cflags()
           and BIND_NOW_LINK not in reference_form(linux, [BIND_NOW])[0]
           and BIND_NOW_LINK not in reference_form("aarch64-unknown-linux-gnu")[0]
           and NO_PLT_CFLAG not in reference_form("aarch64-unknown-linux-gnu")[1]
           and PACKED_RELOCS_LINK not in reference_form(linux, [PACKED_RELOCS])[0]
           and SORT_SECTIONS_LINK not in reference_form(linux, [SORT_SECTIONS])[0]
           and reference_form(linux, [RUN_TEXT]) == reference_form(linux)
           and reference_form(windows) == ((), ()))
    with tempfile.TemporaryDirectory() as tmp:
        where = pathlib.Path(tmp).resolve()
        own_list = where / "own.ld"
        own_list.write_text("/* own */\n" + run_text.run_text_body(
            [run_text.section_patterns("z_put"), run_text.section_patterns("_RNvCs1a_3foo3bar")]), encoding="utf-8")
        (where / "none.ld").write_text(run_text.run_text_body([]), encoding="utf-8")
        asked = (where / "Cargo.toml", "pinned-lib", linux, ["--features", "abi/peer"], where / "form")
        form_only = release_command(*asked, without=[RUN_TEXT], target_dir=where / "t")
        by_own = release_command(*asked, run_text_list=own_list, configs=["k=1"], target_dir=where / "t",
                                 rustc_args=("-C", "x"))
        laid_out = [a for a in by_own if a.startswith("link-arg=-Wl,-T,")]
        expect("the package build that leaves the layout out is the form's files alone, and one that names no plan "
               "where the form lays code out is refused",
               form_only == cargo_command(*asked[:3], release_configs(linux, where / "form"), asked[3],
                                          target_dir=where / "t")
               and refused(lambda: release_command(*asked, target_dir=where / "t"), "by a plan"))
        expect("one with a list names it to the library's own link, in the place of wz's, before its other "
               "arguments, the list kept by its content",
               by_own == cargo_command(*asked[:3], [*release_configs(linux, where / "form", [RUN_TEXT]), "k=1"],
                                       asked[3], tool="rustc", target_dir=where / "t",
                                       rustc_args=("-C", laid_out[0], "-C", "x"))
               and pathlib.Path(laid_out[0].split(",")[-1]).read_text("utf-8") == own_list.read_text("utf-8")
               and laid_out_args(own_list, where / "form") == ("-C", laid_out[0]))
        moved = release_command(*asked, run_text_list=own_list, target_dir=where / "t")
        own_list.write_text(own_list.read_text("utf-8").replace("/* own */", "/* moved */"), encoding="utf-8")
        expect("another list is another link", moved != release_command(*asked, run_text_list=own_list,
                                                                        target_dir=where / "t"))
        expect("a list that is none or lists nothing, one the form leaves out, one for Windows and one by "
               "`cargo build` are refused",
               refused(lambda: release_command(*asked, run_text_list=where / "no.ld"), "is no list")
               and refused(lambda: release_command(*asked, run_text_list=NOSTD_CONFIG), "is no list")
               and refused(lambda: release_command(*asked, run_text_list=where / "none.ld"), "lists no function")
               and refused(lambda: release_command(*asked, run_text_list=own_list, without=[RUN_TEXT]), "left out")
               and refused(lambda: release_command(*asked[:2], windows, *asked[3:], run_text_list=own_list),
                           "lays no code out")
               and refused(lambda: release_command(*asked, run_text_list=own_list, tool="build"), "cargo rustc"))
        link_map = where / "first.map"
        link_map.write_text(" Address Size Align Out In Symbol\n 00001000 00000010 16 _RNvCs9z_3foo3bar\n"
                            " 00001010 00000010 16 z_other\n 00001020 00000010 16 _z_put\n", encoding="utf-8")
        own_lines = run_text_lines(own_list)[1]
        i686 = "i686-pc-windows-msvc"
        # Each width's list is the one of its own map's functions: a 32-bit link writes a C name behind an
        # underscore and the map here writes a v0 name bare, so it names one of the two.
        of_width = {windows: [line for line in own_lines if "z_put" not in line],
                    i686: [line for line in own_lines if "z_put" in line]}
        ordered = {t: ordered_link_args(t, own_list, of_width[t], link_map, where / "form", own_lines)
                   for t in (windows, i686)}
        names = {t: pathlib.Path(args[1].split("@", 1)[1]).read_text("utf-8") for t, (args, _) in ordered.items()}
        expect("a Windows library's second link is ordered by the first's own names, a 32-bit one's without the "
               "underscore its link writes",
               first_link_args(link_map) == ("-C", f"link-arg=/lldmap:{link_map}", "-C", "link-arg=/demangle:no")
               and all(args[0] == "-C" and args[1].startswith("link-arg=/ORDER:@") for args, _ in ordered.values())
               and all((placed.held, placed.lines) == (1, 1) for _, placed in ordered.values())
               and names == {windows: "_RNvCs9z_3foo3bar\n", i686: "z_put\n"})
        expect("a list of another build orders nothing: half of its functions in the map are too few",
               refused(lambda: ordered_link_args(windows, own_list, own_lines, link_map, where / "form"),
                       "1 of its 2 line(s)"))
        link_map.write_text("z_other\n", encoding="utf-8")
        expect("a map that names no function of the list, and no map, are refused",
               refused(lambda: ordered_link_args(windows, own_list, own_lines, link_map, where), "names no function")
               and refused(lambda: ordered_link_args(windows, own_list, own_lines, where / "no.map", where),
                           "wrote no map"))
        asked_plan: list[tuple[list[str], dict]] = []

        def planner(rc: int, writes: str | None):
            def run_plan(cmd, **kw):
                asked_plan.append((cmd, kw))
                if writes is not None:
                    pathlib.Path(cmd[cmd.index("--out") + 1]).write_text(writes, encoding="utf-8")
                return subprocess.CompletedProcess(cmd, rc, "traced\n")
            return run_plan

        has = {"valgrind": "/usr/bin/valgrind"}.get
        plan_out, store = where / "p" / "lib.ld", where / "store"
        with contextlib.redirect_stderr(io.StringIO()) as plan_said:
            made_plan = own_plan(where / "lib.so", where / "inc", plan_out, store, planner(0, own_list.read_text("utf-8")),
                                 has)
        cmd, kw = asked_plan[-1]
        expect("a plan is the matrix's tool's of the first link and its headers, kept in the store named, and what "
               "the tool said goes to stderr",
               made_plan == plan_out and run_text_lines(plan_out)[1] == run_text_lines(own_list)[1]
               and tuple(cmd[:3]) == PACKAGE_PLAN
               and cmd[3:] == ["--first-link", str(where / "lib.so"), "--include", str(where / "inc"), "--out",
                               str(plan_out), "--store", str(store)]
               and kw["cwd"] == ROOT and (kw["cwd"] / cmd[1]).is_file()
               and plan_said.getvalue() == "traced\n")
        with contextlib.redirect_stderr(io.StringIO()):
            expect("no tracer, a tool that made no plan, and a plan that lists nothing are refused, and none leaves a "
                   "plan behind",
                   refused(lambda: own_plan(where / "lib.so", where / "inc", plan_out, store, planner(0, None),
                                            {}.get), "no valgrind on PATH")
                   and refused(lambda: own_plan(where / "lib.so", where / "inc", plan_out, store, planner(2, None), has),
                               "exited 2")
                   and not plan_out.exists()
                   and refused(lambda: own_plan(where / "lib.so", where / "inc", plan_out, store,
                                                planner(0, run_text.run_text_body([])), has), "lists no function"))
        expect("the tracer is asked by the name the trace runs it by",
               tracer_refusal({run_text.TEXT_TRACE_TOOL[0]: "/x"}.get) == ""
               and run_text.TEXT_TRACE_TOOL[0] in tracer_refusal({}.get))
        artifact = {"reason": "compiler-artifact", "target": {"name": "pinned", "kind": ["cdylib", "rlib"]},
                    "filenames": ["/t/libpinned.rlib", "/t/libpinned.so"]}
        other = {**artifact, "target": {"name": "dep", "kind": ["lib"]}, "filenames": ["/t/libdep.so"]}
        expect("the library a first link built is read from cargo's messages, the cdylib of its name alone",
               built_library("\n".join(["noise", json.dumps(other), json.dumps(artifact)]), "pinned")
               == pathlib.Path("/t/libpinned.so")
               and refused(lambda: built_library(json.dumps(other), "pinned"), "0 shared libraries"))
        pinned = LibraryCrate(where / "Cargo.toml", "pinned-lib", "pinned", "abi", {"packages": []})
        (where / "Cargo.toml").write_text("[profile.release]\nlto = \"fat\"\n", encoding="utf-8")
        (where / "Cargo.lock").write_text("", encoding="utf-8")
        rustc = "release: 1.97.0\ncommit-hash: abc\nLLVM version: 21\n"
        features, limits, named = ["--features", "abi/peer"], ["WZ_LIMIT_A=1"], list(EXTRA_CONFIGS)
        profdata = where / "record" / "lib.profdata"
        profdata.parent.mkdir()
        profdata.write_bytes(b"counts")
        (profdata.parent / library_profile.SCENES).write_text("scenes", encoding="utf-8")
        import pico_windows_package

        of_build = library_profile.key_of(
            metadata={}, graph=[], lock="", rustc=rustc, target=linux,
            build=pico_windows_package.build_digest({"features": ["peer"], "env": {"WZ_LIMIT_A": "1"}}),
            configs={**{name: (CRATES / ".cargo" / f"{name}.toml").read_text("utf-8")
                        for name in (NOSTD_CONFIG.stem, *EXTRA_CONFIGS)},
                     "the workspace's profiles": '[profile.release]\nlto = "fat"'},
            scenes=b"scenes", profdata=b"counts")
        profdata.with_suffix(".json").write_text(library_profile.key_text(of_build), encoding="utf-8")

        def recorded(*, target: str = linux, args: list[str] = features, env: list[str] = limits,
                     configs: list[str] = named, compiler: str = rustc) -> pathlib.Path:
            return record_config(pinned, target, [], args, env, configs, profdata, where / "form", compiler)

        by_record = recorded()
        expect("a record of the build is named to it by a configuration of the target's flags",
               "profile-use=" in by_record.read_text("utf-8") and by_record.parent == where / "form")
        expect("a record of other features, limits, configurations or another compiler is refused by what moved",
               refused(lambda: recorded(args=["--features", "abi/peer,abi/scout"]), "build: ")
               and refused(lambda: recorded(env=["WZ_LIMIT_A=2"]), "build: ")
               and refused(lambda: recorded(configs=named[1:]), f"configs: went: {named[0]}")
               and refused(lambda: recorded(compiler=rustc.replace("abc", "abd")), "toolchain: "))
        expect("a record is refused to a Windows library, and one that is not there to any",
               refused(lambda: recorded(target=windows), "reading on Windows")
               and refused(lambda: record_config(pinned, linux, [], features, limits, named, where / "no.profdata",
                                                 where / "form", rustc), "is not whole"))
        built = Resolution(pinned, {}, features, limits, ["--features", "pinned-dep/peer"], [], where / "made", None,
                           where / "ship.toml")
        made = where / "records" / "x.profdata"
        made.parent.mkdir()
        asked: list[list[str]] = []
        given: list[tuple] = []

        def counting(cmd, **_kw):
            asked.append(cmd)
            product = where / "libpinned.so"
            product.write_bytes(b"instrumented")
            return subprocess.CompletedProcess(cmd, 0, json.dumps({**artifact, "filenames": [str(product)]}))

        def counts_of(library, include, scenes, work, profdata) -> bytes:
            given.append((library.read_bytes(), library.parent == work, include.parent == work,
                          [scene.name for scene in scenes], profdata))
            return b"merged"

        def making(record: pathlib.Path = made, *, target: str = linux, host: str = linux, runner=counting,
                   scenes: pathlib.Path | None = None) -> bool:
            make_record(built, target, record, [], release_form=True, host=host, profdata=where / "llvm-profdata",
                        rustc=rustc, recorder=counts_of, headers=lambda include: include.mkdir(), runner=runner,
                        scenes_file=scenes)
            return True

        expect("a record is refused to a Windows library, to another host's, by a name that is none and without a "
               "list of scenes beside it, and nothing is built",
               refused(lambda: making(target=windows, host=windows), "reading on Windows")
               and refused(lambda: making(host="aarch64-unknown-linux-gnu"), "and this one is aarch64")
               and refused(lambda: making(made.with_suffix(".bin")), "is no record")
               and refused(making, "no list of scenes") and asked == [])
        (made.parent / library_profile.SCENES).write_text(
            '[[scene]]\nname = "a"\noperation = "put"\ntransport = "tcp"\nsize = 24\npeers = 2\ncount = 1\n',
            encoding="utf-8")
        expect("an instrumented library that does not build leaves no record",
               refused(lambda: making(runner=lambda cmd, **_kw: subprocess.CompletedProcess(cmd, 101, "")),
                       "did not build (101)") and not made.exists())
        expect("a record is made of the library as its release is compiled, laid out by no plan and with its runs "
               "counted, by the scenes beside it",
               making() and len(asked) == 1 and str(where / "made" / "record" / "counted.toml") in asked[0]
               and "profile-generate" in (where / "made" / "record" / "counted.toml").read_text("utf-8")
               and str(where / "ship.toml") in asked[0] and not any(RUN_TEXT in word for word in asked[0])
               and given == [(b"instrumented", True, True, ["a"], where / "llvm-profdata")]
               and made.read_bytes() == b"merged")
        expect("the record made is held by the release it is of, and refused by another",
               record_config(pinned, linux, [], features, limits, named, made, where / "form", rustc).is_file()
               and refused(lambda: record_config(pinned, linux, [], features, ["WZ_LIMIT_A=2"], named, made,
                                                 where / "form", rustc), "build: "))
        apart = where / "product" / made.name
        expect("a record written apart from the list of its scenes is the one written beside it",
               making(apart, scenes=made.parent / library_profile.SCENES)
               and apart.with_suffix(".json").read_text("utf-8") == made.with_suffix(".json").read_text("utf-8")
               and not (apart.parent / library_profile.SCENES).exists())
        failed: list[list[str]] = []

        def failing(cmd, **_kw):
            failed.append(cmd)
            return subprocess.CompletedProcess(cmd, 101, "")

        expect("the plan of a build is refused before anything is built where no tracer is, and where the host the "
               "trace runs on lays no code out",
               refused(lambda: plan_of_build(pinned, linux, [], [], {}, {}, where / "form", (), {}, host=linux,
                                             runner=failing, which={}.get), "no valgrind")
               and refused(lambda: plan_of_build(pinned, linux, [], [], {}, {}, where / "form", (), {},
                                                 host=windows, runner=failing, which=has), "lays no code out")
               and failed == [])
        expect("a first link that does not build is refused, and it is the form's build less its layout, read as "
               "cargo's messages",
               refused(lambda: plan_of_build(pinned, linux, [], ["--features", "abi/peer"], {}, {}, where / "form",
                                             [PACKED_RELOCS], {"target_dir": where / "t"}, host=linux,
                                             runner=failing, which=has), "did not build (101)")
               and failed == [release_command(where / "Cargo.toml", "pinned-lib", linux, ["--features", "abi/peer"],
                                              where / "form", without=[PACKED_RELOCS, RUN_TEXT],
                                              target_dir=where / "t", message_format="json-render-diagnostics")])

        failed.clear()
        expect("the first link a plan is traced on is compiled by the build's record, and by none where it is "
               "another target's",
               refused(lambda: plan_of_build(pinned, linux, [], [], {}, {}, where / "form", (), {}, host=linux,
                                             record=by_record, runner=failing, which=has), "did not build")
               and str(by_record) in failed[0])

    def linked(*sections: str, tags: tuple[str, ...] = ("GLIBC_2.17",)) -> bytes:
        names = b"\0libc.so.6\0"
        need = struct.pack("<HHIII", 1, len(tags), 1, 16, 0)
        for at, tag in enumerate(tags):
            need += struct.pack("<IHHII", 0, 0, at + 2, len(names), 16 if at + 1 < len(tags) else 0)
            names += tag.encode() + b"\0"
        return elf_facts.build_elf(
            [(".dynstr", elf_facts.SHT_STRTAB, names, None),
             (".gnu.version_r", elf_facts.SHT_GNU_VERNEED, need, ".dynstr"),
             *((name, elf_facts.SHT_PROGBITS, b"\0" * 8, None) for name in sections)])

    whole_form = linked(PACKED_RELOCS_SECTION, RUN_TEXT_SECTION, tags=("GLIBC_2.17", elf_facts.DT_RELR_NEED))
    plain = linked(UNWIND_SECTION)
    expect("a linked library says the glibc it needs and what the form made of it",
           form_facts(whole_form) == {"glibc_floor": elf_facts.DT_RELR_GLIBC, "packed_relocations": True,
                                      "unwind_tables": False, "laid_out_code_bytes": 8}
           and form_facts(plain) == {"glibc_floor": "GLIBC_2.17", "packed_relocations": False,
                                     "unwind_tables": True, "laid_out_code_bytes": 0})
    expect("a library linked in the form has no finding, one linked without it one for each configuration "
           "not left out",
           form_findings(whole_form) == []
           and [f.split(":", 1)[0] for f in form_findings(plain)]
           == [name for name in RELEASE_FORM if name not in UNMARKED_FORM]
           and set(UNMARKED_FORM) <= set(RELEASE_FORM)
           and form_findings(plain, RELEASE_FORM) == []
           and form_findings(plain, [PACKED_RELOCS, RUN_TEXT])[0].startswith(DISCARD_UNWIND))
    expect("packed relocations an older loader would not refuse are a finding",
           ["2.36" in f for f in form_findings(linked(PACKED_RELOCS_SECTION, RUN_TEXT_SECTION))] == [True])
    with tempfile.TemporaryDirectory() as tmp:
        made_lib = pathlib.Path(tmp) / "lib.so"
        with contextlib.redirect_stdout(io.StringIO()) as said, contextlib.redirect_stderr(io.StringIO()):
            made_lib.write_bytes(plain)
            codes = [form_of(made_lib, []), form_of(made_lib, RELEASE_FORM)]
            made_lib.write_bytes(b"no ELF")
            cut = refused(lambda: form_of(made_lib, []), "lib.so")
        expect("--form-of prints the facts, ends 1 on a finding, and refuses a file that is no ELF",
               codes == [1, 0] and cut
               and json.loads(said.getvalue().splitlines()[0]) == form_facts(plain))
    expect("the flag of the C reference and of the library's C is one, under the one argument that asks it",
           f'NO_PLT_C_FLAG: &str = "{NO_PLT_CFLAG}"'
           in (CRATES / "wz-cdylib-build" / "src" / "bind.rs").read_text("utf-8")
           and f"link-arg={BIND_NOW_LINK}" in (CRATES / ".cargo" / f"{BIND_NOW}.toml").read_text("utf-8"))
    for name in EXTRA_CONFIGS:
        expect(f"the configuration {name} is a file of this checkout", (CRATES / ".cargo" / f"{name}.toml").is_file())
    expect("the profile is defined by the configuration the build names first",
           "[profile.capi-nostd]" in NOSTD_CONFIG.read_text("utf-8"))
    argv = cargo_command(pathlib.Path("/p/Cargo.toml"), "pinned-lib", "x86_64-unknown-linux-gnu",
                         [pathlib.Path("/w/a.toml"), pathlib.Path("/w/b.toml")],
                         ["--no-default-features", "--features", "abi/os-host"])
    table = {"default": ["a"], "a": [], "b": ["a"], LOCK_AGGREGATE: ["a", "b"]}
    names_it = {"name": "p", "features": {LOCK_FEATURE: [f"abi/{LOCK_AGGREGATE}"]}}
    expect("a crate's lock feature names the ABI crate's aggregate, which reaches every other feature",
           lock_feature_findings(names_it, "abi", table) == [] and aggregate_findings(table) == []
           and abi_feature_table({"packages": [{"name": ABI_CRATE, "features": table}]}) == table)
    expect("a lock feature that lists the ABI crate's features in place of the aggregate is refused",
           len(lock_feature_findings({"name": "p", "features": {LOCK_FEATURE: ["abi/a", "abi/b"]}}, "abi", table))
           == 1
           and "does not name abi/" in lock_feature_findings(
               {"name": "p", "features": {LOCK_FEATURE: ["abi/a", "abi/b"]}}, "abi", table)[0]
           and "has no feature" in lock_feature_findings({"name": "p", "features": {}}, "abi", table)[0])
    expect("an aggregate that misses a feature, names one the crate lacks or names itself is refused",
           "misses c" in aggregate_findings({**table, "c": []})[0]
           and "names x" in aggregate_findings({**table, LOCK_AGGREGATE: ["a", "b", "x"]})[0]
           and f"names default, {LOCK_AGGREGATE}" in aggregate_findings(
               {**table, LOCK_AGGREGATE: ["a", "b", "default", LOCK_AGGREGATE]})[0]
           and "has no feature" in aggregate_findings({"a": []})[0]
           and len(lock_feature_findings(names_it, "abi", {**table, "c": []})) == 1)
    whole = f'[features]\ndefault = ["a"]\na = []\n{LOCK_AGGREGATE} = ["a"]\n'
    grown = whole.replace("a = []\n", "a = []\nmodel = []\n", 1)
    expect("a manifest is judged by its features table, and one no reader reads is a finding",
           manifest_findings(whole) == [] and "misses model" in manifest_findings(grown)[0]
           and ABI_MANIFEST in manifest_findings("[features]\na = 3\n")[0])
    def spelled(level: Level) -> str:
        return level.rust if level.rust.isdigit() else f'"{level.rust}"'

    speed, size = LEVELS["speed"], LEVELS["size"]
    tree = {NOSTD_CONFIG.relative_to(ROOT).as_posix():
            f'[profile.{speed.profile}]\ninherits = "release"\nopt-level = {spelled(speed)}\n'
            f'[profile.{speed.profile}.package.x]\nopt-level = "s"\n'
            f'[profile.{size.profile}]\ninherits = "{speed.profile}"\nopt-level = {spelled(size)}\n',
            BUILD_DECLARATION: f'[[artifact]]\ncargo_profile = "{profile_of(HOST_IMAGE)}"\n',
            "deploy/node/Cargo.toml": '[package]\nname = "n"\n'}
    for image in IMAGES:
        tree.update({cell: "{}" for cell in image.cells})
        if image.manifest is not None:
            tree[image.manifest] = (f"[workspace]\n[profile.release]\n"
                                    f"opt-level = {spelled(LEVELS[image.level])}\n")
    with Fixture() as repo:
        first = repo.commit({ABI_MANIFEST: whole, **tree})
        (repo.root / ABI_MANIFEST).write_text(grown, encoding="utf-8")
        in_tree = [abi_manifest(repo.root, spec) == grown for spec in (None, ":", f"{first}:")]
        git(repo.root, "add", "--", ABI_MANIFEST)
        expect("the checkout, the index and a commit are each read on their own",
               in_tree == [True, False, False] and abi_manifest(repo.root, ":") == grown
               and abi_manifest(repo.root, f"{first}:") == whole)
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as said:
            codes = [check(repo.root, ":"), check(repo.root, f"{first}:")]
        expect("the check ends 1 and names the feature where the list misses one, 0 where it does not",
               codes == [1, 0] and "misses model" in said.getvalue())
        expect("a place that is neither the index nor a commit, and a commit that does not exist, are refused",
               refused(lambda: abi_manifest(repo.root, "HEAD"), "neither the index")
               and refused(lambda: abi_manifest(repo.root, "nosuchrev:"), "git show"))
    expect("the command builds the crate's library by wz's profile and configurations, for the target",
           argv == ["cargo", "build", "--manifest-path", "/p/Cargo.toml", "-p", "pinned-lib", "--lib", "--locked",
                    "--profile", PROFILE, "--config", str(pathlib.Path("/w/a.toml")),
                    "--config", str(pathlib.Path("/w/b.toml")), "--target", "x86_64-unknown-linux-gnu",
                    "--no-default-features", "--features", "abi/os-host"])
    package_argv = cargo_command(pathlib.Path("/p/Cargo.toml"), "pinned-lib", "x86_64-pc-windows-msvc",
                                 ["k='v'"], ["--features", "abi/os-host"], profile=None, tool="rustc",
                                 target_dir=pathlib.Path("/t"), message_format="json",
                                 rustc_args=("-C", "link-arg=/Brepro"))
    expect("a package's build is the same command by `cargo rustc`: the dev profile when it names none, "
           "an inline configuration, its target directory, its messages and the library's own arguments",
           package_argv[:2] == ["cargo", "rustc"] and "--profile" not in package_argv
           and package_argv[package_argv.index("--config") + 1] == "k='v'" and "--locked" in package_argv
           and package_argv[package_argv.index("--target-dir") + 1] == str(pathlib.Path("/t"))
           and "--message-format=json" in package_argv
           and package_argv[-4:] == ["--", "--remap-path-prefix=_=_", "-C", "link-arg=/Brepro"])
    expect("the library's own arguments are refused to a `cargo build`, which hands them to no compile",
           refused(lambda: cargo_command(pathlib.Path("/p/Cargo.toml"), "p", "t", [], [], rustc_args=("-x",)),
                   "cargo rustc"))
    with tempfile.TemporaryDirectory() as tmp:
        out = pathlib.Path(tmp) / "run.txt"
        out.write_text(shlex.join(argv) + "\n", encoding="utf-8")
        expect("the command is printed as one shell line that reads back to itself",
               shlex.split(out.read_text(encoding="utf-8")) == argv)
    expect("a host's library is built with the profile of the host image's level, and each level's profile "
           "is read back to its level",
           PROFILE == profile_of(HOST_IMAGE) and level_of_profile(PROFILE) == LEVELS[image_of(HOST_IMAGE).level]
           and all(level_of_profile(level.profile) == level for level in LEVELS.values())
           and level_of_profile("release") is None and refused(lambda: image_of("ghost"), "0 image(s)"))
    expect("a profile's table is read off a manifest or a configuration, its values as written",
           profile_keys('[profile.a]\ninherits = "b" # why\nopt-level = "s"\n[[bin]]\nname = "x"\n', "a")
           == {"inherits": '"b"', "opt-level": '"s"'}
           and profile_keys('[profile.ab]\nopt-level = 1\n', "a") is None)
    walled = next(image for image in IMAGES if image.manifest is not None)

    def findings(**moved: str | None) -> list[str]:
        files = {**tree, **moved}
        return level_findings(files.get, [path for path, text in files.items() if text is not None])

    expect("a tree whose builds take the levels the table gives has no finding", findings() == [])
    other = next(level for level in LEVELS.values() if level != LEVELS[walled.level])
    expect("an image's own manifest at another level, or with no level, is a finding naming it",
           any(walled.manifest in f and walled.id in f
               for f in findings(**{walled.manifest: f"[workspace]\n[profile.release]\nopt-level = {spelled(other)}\n"}))
           and len(findings(**{walled.manifest: "[workspace]\n"})) == 1
           and len(findings(**{walled.manifest: None})) == 1)
    expect("a workspace under deploy/ that is no image is a finding, a package of another workspace none",
           findings(**{"deploy/new-image/Cargo.toml": "[workspace]\n[profile.release]\nopt-level = 3\n"})
           == ["deploy/new-image/Cargo.toml is a workspace of its own and no image of IMAGES: name its level there"])
    config = NOSTD_CONFIG.relative_to(ROOT).as_posix()
    expect("a level's profile undefined, at another opt-level, or a size profile that changes more than its "
           "level, is a finding",
           any(size.profile in f for f in findings(**{config: tree[config].replace(f"[profile.{size.profile}]", "[x]")}))
           and any(speed.profile in f for f in findings(
               **{config: tree[config].replace(f"opt-level = {spelled(speed)}\n[profile.{speed.profile}.package",
                                               f"opt-level = 2\n[profile.{speed.profile}.package")}))
           and len(findings(**{config: tree[config] + 'lto = "thin"\n'})) == 1
           and findings(**{config: None}) != [])
    host = image_of(HOST_IMAGE)
    stray = next(level for level in LEVELS.values() if level.profile != profile_of(HOST_IMAGE))
    expect("the build declaration's library built at a level the host image is not at, and an image's cells "
           "that are not there, are findings",
           any(BUILD_DECLARATION in f for f in findings(
               **{BUILD_DECLARATION: f'cargo_profile = "{stray.profile}"\n'}))
           and findings(**{BUILD_DECLARATION: 'cargo_profile = "dev"\n'}) == []
           and any(host.cells[0] in f for f in findings(**{host.cells[0]: None})))
    expect("this checkout's builds take the levels IMAGES gives", level_findings(*tree_files(ROOT, None)) == [])
    expect("the tree is read from the checkout, the index or a commit, and nowhere else",
           refused(lambda: tree_files(ROOT, "HEAD"), "neither the index"))
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp) / "out"
        tree = pathlib.Path(tmp) / "tree"
        workspace_target = tree / "crates" / "target"
        own = {"target_directory": str(workspace_target)}
        expect("under an artifact root wz's own library builds, and its files are rendered, at the target "
               "directory's place under the root, which its command names",
               placed_target_dir(own, {ARTIFACT_ROOT_ENV: str(root)}, tree)
               == (root / "crates" / "target", root / "crates" / "target"))
        expect("without an artifact root the build is in the workspace's own target directory, unnamed",
               placed_target_dir(own, {}, tree) == (workspace_target, None))
        theirs = {"target_directory": str(pathlib.Path(tmp) / "pinning" / "target")}
        expect("a pinning repository's target directory is not this checkout's, root or none",
               placed_target_dir(theirs, {ARTIFACT_ROOT_ENV: str(root)}, tree)
               == (pathlib.Path(tmp) / "pinning" / "target", None))
    expect("the library's graph is read held to the lock its build is held to",
           "--locked" in tree_command(pathlib.Path("/w/Cargo.toml"), "pinned-lib", "x86_64-unknown-linux-gnu", [])
           and "--locked" in cargo_command(pathlib.Path("/w/Cargo.toml"), "pinned-lib", "x86_64-unknown-linux-gnu",
                                           [], []))
    print(f"  capi-library-build selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="The build of a pinning repository's pico C library (module doc).")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--print", action="store_true")
    mode.add_argument("--record-profile", type=pathlib.Path, metavar="RECORD",
                      help="BUILD the library with its runs counted, run the scenes against it and write its record")
    mode.add_argument("--check", nargs="?", const="", metavar=":|REV:")
    mode.add_argument("--form-of", type=pathlib.Path, metavar="LIBRARY")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--manifest-path", type=pathlib.Path)
    ap.add_argument("--crate")
    ap.add_argument("--target")
    ap.add_argument("--with-config", action="append", default=[], metavar="NAME")
    ap.add_argument("--release-form", action="store_true",
                    help="the form wz packages the library in; on GNU/Linux with no --run-text it BUILDS the "
                         "library's first link and traces it for the plan it is laid out by, then prints the link "
                         "by that plan (module doc)")
    ap.add_argument("--without", action="append", default=[], metavar="NAME")
    ap.add_argument("--run-text", type=pathlib.Path, metavar="LIST",
                    help="the repository's own list the package is laid out by; nothing is built")
    ap.add_argument("--profile-record", type=pathlib.Path, metavar="RECORD",
                    help="the .profdata the library is compiled by, its key beside it (library_profile.py)")
    ap.add_argument("--scenes", type=pathlib.Path, metavar="LIST",
                    help="the list --record-profile runs, where RECORD is written apart from it")
    ap.add_argument("presets", nargs="*", type=pathlib.Path)
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.check is not None:
        try:
            return check(ROOT, args.check or None)
        except (Refusal, OSError) as err:
            print(f"  capi-library-build REFUSED: {err}", file=sys.stderr)
            return 2
    if args.form_of is not None:
        try:
            return form_of(args.form_of, args.without)
        except (Refusal, OSError) as err:
            print(f"  capi-library-build REFUSED: {err}", file=sys.stderr)
            return 2
    if not (args.manifest_path and args.crate and args.target and args.presets):
        ap.error("--print and --record-profile take --manifest-path, --crate, --target and one preset or more")
    if args.record_profile is not None and (args.run_text or args.profile_record):
        ap.error("--record-profile builds a library laid out by no plan and compiled by no record")
    if args.scenes is not None and args.record_profile is None:
        ap.error("--scenes is the list --record-profile runs")
    if (args.without or args.run_text or args.profile_record) and not args.release_form:
        ap.error("--without, --run-text and --profile-record change --release-form, which is not given")
    if args.record_profile is not None:
        try:
            built = resolution(args.manifest_path.resolve(), args.crate, args.target,
                               [p.resolve() for p in args.presets], os.environ)
            make_record(built, args.target, args.record_profile.resolve(), args.with_config,
                        release_form=args.release_form, without=args.without,
                        scenes_file=args.scenes.resolve() if args.scenes else None)
        except (Refusal, build_normalization.NormalizationError, OSError) as err:
            print(f"  capi-library-build REFUSED: {err}", file=sys.stderr)
            return 2
        print(f"  capi-library-build OK: {args.record_profile} is the record of {args.crate} for {args.target}")
        return 0
    with contextlib.suppress(Refusal):
        if args.release_form and args.run_text is None and RUN_TEXT in form_items(args.target, args.without):
            print(f"capi-library-build: --release-form with no --run-text BUILDS: the library's first link, traced "
                  f"under {run_text.TEXT_TRACE_TOOL[0]} for its plan, then prints the link by that plan "
                  f"(--without {RUN_TEXT} prints a build with no layout and builds nothing)", file=sys.stderr)
    try:
        cmd, env_lines = resolve(args.manifest_path.resolve(), args.crate, args.target,
                                 [p.resolve() for p in args.presets], args.with_config,
                                 release_form=args.release_form, without=args.without,
                                 run_text_list=args.run_text.resolve() if args.run_text else None,
                                 profile_record=args.profile_record.resolve() if args.profile_record else None)
    except (Refusal, build_normalization.NormalizationError, OSError) as err:
        print(f"  capi-library-build REFUSED: {err}", file=sys.stderr)
        return 2
    print(shlex.join(cmd))
    for line in env_lines:
        print(line)
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
