#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the build image's lock, its recipe, and what it carries.

The tree declares the image its builds run in by a line of a lock file (bx RFC 0034, 4.1.1;
`[image]` in bx.toml), and the design is in docs/build-image.md. This file is the tree's one
reading of that declaration. bx reads the same lock by the same rule; nothing else in the tree
parses it.

    image_lock.py --check                 Layer C0: the lock, the recipes and the package census
    image_lock.py --selftest              the readers below, over fixtures
    image_lock.py --variants              the names of the variants, as one JSON array
    image_lock.py --recipe-manifest       the inputs a variant's recipe hash is taken over, one a line
    image_lock.py --recipe-hash           the recipe column a variant's lock line written now carries
    image_lock.py --build-args            the build arguments scripts/image/build.sh passes
    image_lock.py --context               the files build.sh copies into a variant's build context
    image_lock.py --select-key            the key columns of a variant's lock line
    image_lock.py --container REPOSITORY  hosted: the container a job in the image runs in
    image_lock.py --workflow-recipe       hosted: a variant's recipe and lock line, as step outputs
    image_lock.py --in-image LIST         inside the image: the listed packages and the pinned
                                          toolchain are there, with nothing to download
    image_lock.py --oci-digest TAR        the OCI image index digest of an exported OCI layout
    image_lock.py --oci-diff TAR TAR      the blobs in which two exported layouts differ

A command about one variant takes `--variant NAME`; without it, the variant bx.toml's `[image]
select` names.

## The lock

One image a line, columns split by blanks; a `#` line and a blank line are not read. The first
columns are what `[image] select` matches, the last is the digest of the image's OCI index, and
the one between is the RECIPE HASH of the inputs the line was built from. A selection that no line
matches is no image: bx runs on the machine and says so, and so does hosted CI. A selection two
lines match is refused, as bx refuses it.

## The variants

The lock holds a line for each variant of VARIANTS, picked by the variant's key columns. A variant
is built from its own directory under scripts/image (its Containerfile and packages.list) and from
the files it names as `shared`: build.sh, which builds every variant, and the toolchain file for
the variant that installs it. A file is an input of every variant that uses it, and of no other.
`lanes` says whether the package census holds the variant's list against the lanes.

Two kinds of variant, by that flag:

  * the BUILD variant (`noble build`, `lanes` set): the environment this tree's lanes run in, the
    one bx.toml's `[image] select` names. Its list is held against the lanes both ways (below),
    so what it carries is what the lanes need and nothing unexplained.
  * a REFERENCE variant (`noble reference`, `lanes` not set): an environment another tree picks
    by its own declaration (its own `[image]` naming this lock's line), for example to build the
    reference C implementation a consumer's parity census compares against. The list is the
    contract: its packages.list, with the versions its Containerfile holds, is what that tree
    relies on, so a package goes in or out of it by that tree's need, never by this tree's lanes.
    The census does not read it, no lane of this tree runs in it, and `select` naming it is a
    finding. Its recipe hash and lock line are held as the build variant's are.

## The recipe hash

Each variant has its own. The sha256 of a manifest: one `file <sha256> <path>` line for each of
the variant's files (`Variant.files`) and one
`pin <KEY>=<value>` line for each pin the recipe takes from the workflow that installs the lint
binaries on the hosted runners (PINS_YML, the variant's `pins`), sorted. The pins are read rather than the whole
workflow because the image depends on the two lint binaries' versions,
not on the rest of a file that changes every day. So a change to one variant's recipe moves that
variant's hash and line alone, and a change to a shared file moves every variant that shares it.
Every tracked file under scripts/image is a recipe file of a variant or the lock, so a file added
there is classified before it can change an image unseen.

## The package census

Two populations, compared both ways, the shape apt_package_census.py has for the hosted jobs:

  * what the LANES name: every package of every `.github/apt-packages/*/*.list`, every package of
    runci_plan.py's LANE_PACKAGES, and the package that provides each program of its lane command
    tables (PROGRAM_PACKAGE; the two lint binaries are DOWNLOADED at the pins PINS_YML states, and
    rustup is RECIPE_INSTALLED at the Containerfile's own pin);
  * what the IMAGE carries: the packages.list of each variant whose `lanes` is set.

A package the lanes name is in the image or is left out by name in NOT_IN_IMAGE, with the reason.
A package of the image is named by a lane or has a reason of its own in IMAGE_ONLY. A row of either
table that no longer describes the tree (left out but carried, left out but named by no lane, a
reason for a package the image no longer has) fails, so a reason cannot outlive its subject. The
oracles a lane arms (armed_oracle_census.py) are not read: in this stage they are the machines'
tools by decision (bx.toml `[tools.*]`), and docs/build-image.md says so.

Exit codes: 0 green, 1 a finding, 2 the input cannot be read.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tarfile
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# The sibling modules the census reads (apt_package_census, runci_plan), under `python3 -I` too.
sys.path.insert(0, str(Path(__file__).resolve().parent))
BX_TOML = "bx.toml"
# The workflow whose Layer 0 job installs the lint binaries on the hosted runners, and so states
# their pins; bx.toml's [tools.shellcheck] reads the same file.
PINS_YML = ".github/workflows/nightly.yml"
IMAGE_DIR = "scripts/image"
# The script that builds every variant: it holds the BuildKit pin and the export options, which
# decide the bytes of every blob, so it is an input of each.
BUILD_SH = f"{IMAGE_DIR}/build.sh"
TOOLCHAIN = "rust-toolchain.toml"
APT_LISTS = ".github/apt-packages"

# The pins the recipe takes from PINS_YML, which installs the same binaries on the hosted runners
# (one source: bx.toml's [tools.shellcheck] reads the same key).
CI_PINS = ("ACTIONLINT_SHA256", "ACTIONLINT_VERSION", "SHELLCHECK_SHA256", "SHELLCHECK_VERSION")



@dataclass(frozen=True)
class Variant:
    """One image the lock holds a line for (see "The variants"): the key columns that select its
    line, the recipe files it shares, the pins it takes from PINS_YML, and whether the package
    census holds its list against the lanes."""

    key: tuple[str, ...]
    shared: tuple[str, ...]
    pins: tuple[str, ...] = ()
    lanes: bool = False

    @property
    def name(self) -> str:
        return self.key[-1]

    @property
    def containerfile(self) -> str:
        return f"{IMAGE_DIR}/{self.name}/Containerfile"

    @property
    def packages(self) -> str:
        return f"{IMAGE_DIR}/{self.name}/packages.list"

    @property
    def files(self) -> tuple[str, ...]:
        """Its recipe files, sorted: those it shares and its own two."""
        return tuple(sorted({*self.shared, self.containerfile, self.packages}))

    @property
    def context(self) -> tuple[str, ...]:
        """The files build.sh copies into its build context, each under its own name: its recipe
        files but the script itself."""
        return tuple(f for f in self.files if f != BUILD_SH)


# The environment this tree's lanes build in: the toolchain rust-toolchain.toml pins and the lint
# binaries at PINS_YML's pins, held against the lanes both ways.
BUILD = Variant(("noble", "build"), (TOOLCHAIN, BUILD_SH), CI_PINS, lanes=True)
# An environment another tree picks by its own declaration, the list its contract (see "The
# variants"): the build variant's base image and snapshot, a C and C++ compiler held to one version
# in its Containerfile, and the tools to build and format C with. No lane of this tree runs in it.
REFERENCE = Variant(("noble", "reference"), (BUILD_SH,))
VARIANTS = (BUILD, REFERENCE)

# Programs a lane asks for that the recipe downloads at a PINS_YML pin, by the prefix of the pin.
DOWNLOADED = {"actionlint": "ACTIONLINT", "shellcheck": "SHELLCHECK"}

# Programs a lane asks for that the Containerfile installs from a release at a pin of its own, by
# the prefix of the pin: `ARG <prefix>_VERSION=<value>` and `ARG <prefix>_SHA256=<value>`. The
# lanes that ask for rustup (Vcov, Vtsan, Vasan, Vmiri) install the nightly crates/wz-fuzz pins
# through it, which the image refuses (RUSTUP_AUTO_INSTALL=0): they stay on the machine until the
# image holds that nightly.
RECIPE_INSTALLED = {"rustup": "RUSTUP"}

# The package that provides each program a lane command table names (runci_plan.lane_commands).
PROGRAM_PACKAGE = {
    "ar": "binutils",
    "arm-none-eabi-ar": "binutils-arm-none-eabi",
    "arm-none-eabi-gcc": "gcc-arm-none-eabi",
    "as": "binutils",
    "bwrap": "bubblewrap",
    "c++": "g++",
    "cc": "gcc",
    "clang": "clang",
    "cmake": "cmake",
    "curl": "curl",
    "ld": "binutils",
    "llvm-symbolizer": "llvm",
    "openssl": "openssl",
    "python3": "python3",
    "qemu-system-arm": "qemu-system-arm",
    "strace": "strace",
    "valgrind": "valgrind",
}

# Packages a lane names that this image leaves out, and why. The image holds what a lane builds
# and lints with; an emulator, an adjudicator or an oracle's toolchain stays the machine's.
NOT_IN_IMAGE = {
    "device-tree-compiler": "Zephyr's devicetree compiler, part of the Zephyr toolchain that stays "
    "a machine tool (bx.toml [tools.zephyr-sdk]).",
    "libprotobuf-dev": "descriptor.proto for protoc, the adjudicator Layer C1bn holds the .proto "
    "door against; the adjudicators stay on the machine.",
    "llvm": "llvm-symbolizer, which names the functions of a sanitizer's report in Layers Vasan and "
    "Vtsan; those lanes run on the machines.",
    "netbase": "/etc/protocols, the registry Layer C1bn holds the IP protocol furniture against; "
    "an adjudicator's input, which stays on the machine.",
    "openssl": "the program whose RSA key files a test of Layer C1bnl reads; it stays on the "
    "machine.",
    "protobuf-compiler": "protoc, the adjudicator of Layer C1bn and the build of mnemosyne-cli, "
    "which is a machine tool (bx.toml [tools.mnemosyne-cli]).",
    "qemu-system-arm": "the emulator the MCU boot lanes run their firmware in, an oracle of what a "
    "board does; it stays on the machine.",
    "tcpdump": "the adjudicator of Layer C1bn's address-family table; it stays on the machine.",
    "valgrind": "the leak oracle Layer C1cc runs zenoh-c's programs under; it stays on the "
    "machine.",
}

# Packages of the image no lane names, each with the image's own reason. A package may also be
# named by a lane; this reason then stands beside that one.
IMAGE_ONLY = {
    "ca-certificates": "the TLS roots git and cargo fetch submodules and crates over.",
    "curl": "the fetcher of the repository's provisioning scripts (scripts/install-shellcheck.sh "
    "and the oracle builds), which a hosted runner has without asking.",
    "file": "names an artifact's format and architecture when a lane's product is read by hand; "
    "a hosted runner has it without asking.",
    "gcc-multilib": "the C compiler's 32-bit mode and C library (cc -m32), which an i686 build "
    "links with.",
    "git": "the checkout, its submodules, and every gate that reads the index (git ls-files).",
    "jq": "the JSON reader of scripts/measure-codec-footprint.sh and the workflows' steps.",
    "make": "CMake's default generator, which the cmake crate's builds (zenoh-pico-sys) drive.",
    "mold": "the linker of the build machine that links with it, so that a build naming it means "
    "the same program in the image; no file of this tree names it.",
    "python3": "the interpreter of every gate under scripts/lib.",
    "zstd": "unpacks a .tar.zst a provisioning script fetches; no file of this tree calls it.",
}

SNAPSHOT_ARG = re.compile(r"^ARG APT_SNAPSHOT=(\S*)\s*$", re.M)
SNAPSHOT_ID = re.compile(r"^\d{8}T\d{6}Z$")
DIGEST = re.compile(r"^sha256:[0-9a-f]{64}$")
HEX64 = re.compile(r"^[0-9a-f]{64}$")
PACKAGE_NAME = re.compile(r"^[a-z0-9][a-z0-9+.-]*$")
REPOSITORY = re.compile(r"^[a-z0-9.-]+(?::[0-9]+)?(?:/[a-z0-9]+(?:[._-]+[a-z0-9]+)*)+$")
INDEX_MEDIA_TYPE = "application/vnd.oci.image.index.v1+json"


@dataclass(frozen=True)
class Decl:
    """bx.toml's [image]: the lock's path, the selection, the record store repository."""

    lock: str
    select: tuple[str, ...]
    repository: str


@dataclass(frozen=True)
class LockLine:
    number: int
    columns: tuple[str, ...]

    @property
    def digest(self) -> str:
        return self.columns[-1]


@dataclass
class Named:
    """What the lanes name: package -> where, and program -> the lanes that ask for it."""

    packages: dict[str, set[str]] = field(default_factory=dict)
    programs: dict[str, set[str]] = field(default_factory=dict)


# ---------------------------------------------------------------- bx.toml and the lock


def _toml_string(value: str, what: str) -> str:
    m = re.fullmatch(r'"([^"\\]*)"', value.strip())
    if m is None:
        raise ValueError(f"bx.toml [image] {what} is not a plain string: {value!r}")
    return m.group(1)


def image_decl(text: str) -> Decl:
    """bx.toml's [image] table, read by its keys on single lines (the form bx.toml writes)."""
    m = re.search(r"^\[image\][ \t]*\n(.*?)(?=^\[|\Z)", text, re.M | re.S)
    if m is None:
        raise ValueError("bx.toml has no [image] table")
    body = m.group(1)

    def key(name: str) -> str:
        k = re.search(rf"^{name}[ \t]*=[ \t]*(.+?)[ \t]*$", body, re.M)
        if k is None:
            raise ValueError(f"bx.toml [image] has no {name}")
        return k.group(1)

    raw_select = key("select")
    if re.fullmatch(r'\[\s*(?:"[^"\\]*"\s*,\s*)*(?:"[^"\\]*"\s*)?,?\s*\]', raw_select) is None:
        raise ValueError(f"bx.toml [image] select is not an array of strings: {raw_select!r}")
    select = tuple(re.findall(r'"([^"\\]*)"', raw_select))
    if not select:
        raise ValueError("bx.toml [image] select is empty; it names the lock's line")
    return Decl(_toml_string(key("lock"), "lock"), select,
                _toml_string(key("repository"), "repository"))


def lock_lines(text: str) -> list[LockLine]:
    out = []
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if line and not line.startswith("#"):
            out.append(LockLine(number, tuple(line.split())))
    return out


def select_line(text: str, select: tuple[str, ...]) -> tuple[LockLine | None, str]:
    """The line `select` picks, or None and why; two lines that match are refused."""
    n = len(select)
    found = [ln for ln in lock_lines(text) if len(ln.columns) > n and ln.columns[:n] == select]
    if len(found) > 1:
        numbers = ", ".join(str(ln.number) for ln in found)
        raise ValueError(f"lines {numbers} both match [{' '.join(select)}]; select names one")
    if not found:
        return None, f"no line for [{' '.join(select)}]: the tree locks no such image yet"
    return found[0], ""


def lock_findings(text: str, recipes: dict[tuple[str, ...], str]) -> list[str]:
    """The shape of every line, every line a variant's and one line a variant, and each line's
    recipe column its variant's recipe (`recipes`: each variant's key and recipe hash), so that
    one variant's line is judged by that variant's recipe alone."""
    findings = []
    seen: dict[tuple[str, ...], int] = {}
    for ln in lock_lines(text):
        cols = ln.columns
        key = next((k for k in recipes if cols[:len(k)] == k), None)
        n = len(key) if key is not None else len(cols) - 2
        if n < 1 or len(cols) != n + 2 or HEX64.match(cols[n]) is None or DIGEST.match(cols[-1]) is None:
            findings.append(f"lock line {ln.number} is not `<key> <recipe sha256> sha256:<64 hex>`: "
                            f"{' '.join(cols)}")
            continue
        if key is None:
            known = ", ".join(f"[{' '.join(k)}]" for k in recipes)
            findings.append(f"lock line {ln.number} locks [{' '.join(cols[:n])}], which is no variant "
                            f"of VARIANTS ({known})")
            continue
        if key in seen:
            findings.append(f"lock lines {seen[key]} and {ln.number} both lock [{' '.join(key)}]")
            continue
        seen[key] = ln.number
        if cols[n] != recipes[key]:
            findings.append(
                f"lock line {ln.number} was written from recipe {cols[n][:12]}, and the tree's recipe "
                f"of [{' '.join(key)}] is {recipes[key][:12]}: build it (bash scripts/image/build.sh "
                f"--variant {key[-1]} --twice --print-lock-line) and commit the line it prints")
    return findings


# ---------------------------------------------------------------- the recipe


def ci_pins(text: str, keys: tuple[str, ...] = CI_PINS) -> dict[str, str]:
    """Each pin of `keys` as PINS_YML states it: one value, however many steps state it."""
    out = {}
    for key in keys:
        values = set(re.findall(rf'^\s*{key}:\s*"([^"]+)"\s*$', text, re.M))
        if len(values) != 1:
            raise ValueError(f"{PINS_YML} states {key} {len(values)} ways "
                             f"({', '.join(sorted(values))}); the recipe takes the one value "
                             "its install steps use")
        out[key] = values.pop()
    return out


def variant_pins(root: Path, variant: Variant) -> dict[str, str]:
    """The pins `variant` takes from PINS_YML; none read when it takes none."""
    if not variant.pins:
        return {}
    return ci_pins((root / PINS_YML).read_text(encoding="utf-8"), variant.pins)


def recipe_manifest(root: Path = ROOT, variant: Variant = BUILD) -> str:
    """The inputs `variant` is built from: its files and its pins, and nothing of another variant."""
    lines = []
    for rel in variant.files:
        lines.append(f"file {hashlib.sha256((root / rel).read_bytes()).hexdigest()} {rel}")
    for key, value in sorted(variant_pins(root, variant).items()):
        lines.append(f"pin {key}={value}")
    return "\n".join(lines) + "\n"


def recipe_hash(root: Path = ROOT, variant: Variant = BUILD) -> str:
    return hashlib.sha256(recipe_manifest(root, variant).encode()).hexdigest()


def variant_named(name: str, variants: tuple[Variant, ...] = VARIANTS) -> Variant:
    found = [v for v in variants if v.name == name]
    if not found:
        raise ValueError(f"no variant {name!r}; the variants are {', '.join(v.name for v in variants)}")
    return found[0]


def variant_of(key: tuple[str, ...], variants: tuple[Variant, ...] = VARIANTS) -> Variant:
    """The variant whose key is `key` (bx.toml's [image] select)."""
    found = [v for v in variants if v.key == key]
    if not found:
        known = ", ".join("[" + " ".join(v.key) + "]" for v in variants)
        raise ValueError(f"[{' '.join(key)}] is no variant of VARIANTS; they are {known}")
    return found[0]


def snapshot_epoch(containerfile: str, where: str = BUILD.containerfile) -> int:
    """SOURCE_DATE_EPOCH: the moment of the archive snapshot the Containerfile installs from."""
    found = SNAPSHOT_ARG.findall(containerfile)
    if len(found) != 1 or SNAPSHOT_ID.match(found[0]) is None:
        raise ValueError(f"{where} must declare one `ARG APT_SNAPSHOT=<YYYYMMDDTHHMMSSZ>`, "
                         f"found {found}")
    moment = datetime.datetime.strptime(found[0], "%Y%m%dT%H%M%SZ")
    return int(moment.replace(tzinfo=datetime.timezone.utc).timestamp())


def build_args(root: Path = ROOT, variant: Variant = BUILD) -> list[str]:
    epoch = snapshot_epoch((root / variant.containerfile).read_text(encoding="utf-8"),
                           variant.containerfile)
    pins = variant_pins(root, variant)
    return [f"SOURCE_DATE_EPOCH={epoch}", *(f"{k}={v}" for k, v in sorted(pins.items()))]


def select_findings(selected: Variant) -> list[str]:
    """The variant bx.toml's [image] select names is one the census holds to the lanes: the tree's
    own builds run in it, and a reference variant's list answers to another tree."""
    if selected.lanes:
        return []
    return [f"bx.toml [image] select names [{' '.join(selected.key)}], a variant the census does "
            "not hold to the lanes: the tree's builds run in one that it does"]


def recipe_dir_findings(tracked: list[str], lock: str,
                        variants: tuple[Variant, ...] = VARIANTS) -> list[str]:
    """Every tracked file of scripts/image is a recipe file of a variant or the lock, and every
    recipe file there is tracked."""
    files = sorted({f for v in variants for f in v.files})
    known = set(files) | {lock}
    findings = [f"{p} is under {IMAGE_DIR} and is neither a recipe file of a variant nor the lock"
                for p in sorted(set(tracked) - known) if p.startswith(IMAGE_DIR + "/")]
    findings += [f"{p} is a recipe file and is not tracked" for p in files
                 if p.startswith(IMAGE_DIR + "/") and p not in tracked]
    return findings


def tracked_files(root: Path, *paths: str) -> list[str]:
    out = subprocess.run(["git", "-C", str(root), "ls-files", "--", *paths],
                         capture_output=True, text=True, check=False)
    if out.returncode != 0:
        raise ValueError(f"git ls-files failed: {out.stderr.strip()}")
    return out.stdout.splitlines()


# ---------------------------------------------------------------- the package census


def read_packages(text: str, where: str) -> set[str]:
    """packages.list: one package a line, sorted in the C locale, no repeats, nothing else (the
    Containerfile hands it to apt-get as it is)."""
    if not text.endswith("\n"):
        raise ValueError(f"{where} does not end with a newline")
    pkgs = text[:-1].split("\n")
    bad = [p for p in pkgs if PACKAGE_NAME.match(p) is None]
    if bad:
        raise ValueError(f"{where}: {bad[0]!r} is not a package name (no comments, no blank lines)")
    if pkgs != sorted(set(pkgs)):
        raise ValueError(f"{where}: packages must be sorted in the C locale with no repeats")
    return set(pkgs)


def lane_names(root: Path = ROOT) -> Named:
    """What the lanes name, from the hosted apt lists and runci_plan.py's lane tables."""
    import apt_package_census
    import runci_plan

    named = Named()
    lists = sorted((root / APT_LISTS).glob("*/*.list"))
    if not lists:
        raise ValueError(f"no {APT_LISTS}/*/*.list: the hosted package lists cannot be read")
    for path in lists:
        rel = path.relative_to(root).as_posix()
        for entry in apt_package_census.read_apt_list(path):
            named.packages.setdefault(entry.split("=", 1)[0], set()).add(rel)
    for lane, pkgs in runci_plan.LANE_PACKAGES.items():
        for p in pkgs:
            named.packages.setdefault(p, set()).add(f"lane {lane}")
    for lane, progs in runci_plan.lane_commands().items():
        for p in progs:
            named.programs.setdefault(p, set()).add(lane)
    if not named.programs:
        raise ValueError("runci_plan.lane_commands() names no program: the reader stopped reading")
    return named


def census(image: set[str], named: Named, pins: dict[str, str], containerfile: str,
           not_in_image: dict[str, str] | None = None,
           image_only: dict[str, str] | None = None,
           program_package: dict[str, str] | None = None,
           downloaded: dict[str, str] | None = None,
           recipe_installed: dict[str, str] | None = None,
           variant: Variant = BUILD) -> list[str]:
    """Every finding of the census of `variant`'s packages (`image`) and Containerfile, in both
    directions (see the docstring)."""
    containerfile_path, packages_path = variant.containerfile, variant.packages
    not_in_image = NOT_IN_IMAGE if not_in_image is None else not_in_image
    downloaded = DOWNLOADED if downloaded is None else downloaded
    recipe_installed = RECIPE_INSTALLED if recipe_installed is None else recipe_installed
    image_only = IMAGE_ONLY if image_only is None else image_only
    program_package = PROGRAM_PACKAGE if program_package is None else program_package
    findings: list[str] = []
    wanted = {p: set(w) for p, w in named.packages.items()}
    args = set(re.findall(r"^ARG ([A-Z0-9_]+)\s*$", containerfile, re.M))
    pinned = set(re.findall(r"^ARG ([A-Z0-9_]+)=\S+\s*$", containerfile, re.M))
    for prog, lanes in sorted(named.programs.items()):
        if prog in recipe_installed:
            for key in (recipe_installed[prog] + "_VERSION", recipe_installed[prog] + "_SHA256"):
                if key not in pinned:
                    findings.append(f"the image installs `{prog}` at a pin of its own, and "
                                    f"{containerfile_path} declares no `ARG {key}=<value>`")
            continue
        if prog in downloaded:
            for key in (downloaded[prog] + "_VERSION", downloaded[prog] + "_SHA256"):
                if key not in pins:
                    findings.append(f"the image downloads `{prog}` at a pin of {PINS_YML}, which "
                                    f"states no {key}")
                if key not in args:
                    findings.append(f"the image downloads `{prog}`, and {containerfile_path} declares "
                                    f"no `ARG {key}`")
            continue
        pkg = program_package.get(prog)
        if pkg is None:
            findings.append(f"lane(s) {', '.join(sorted(lanes))} ask for the program `{prog}` and "
                            "PROGRAM_PACKAGE does not say which package provides it")
            continue
        wanted.setdefault(pkg, set()).update(f"`{prog}` of lane {lane}" for lane in sorted(lanes))
    for pkg in sorted(set(wanted) - image - set(not_in_image)):
        findings.append(f"`{pkg}` is named by {', '.join(sorted(wanted[pkg]))}, and the image does "
                        f"not have it: add it to {packages_path}, or leave it out by name in "
                        "NOT_IN_IMAGE")
    for pkg in sorted(not_in_image):
        if pkg in image:
            findings.append(f"NOT_IN_IMAGE leaves out `{pkg}`, which {packages_path} installs")
        if pkg not in wanted:
            findings.append(f"NOT_IN_IMAGE leaves out `{pkg}`, which no lane names any more")
    for pkg in sorted(image - set(wanted) - set(image_only)):
        findings.append(f"{packages_path} installs `{pkg}`, which no lane names and IMAGE_ONLY gives "
                        "no reason for")
    for pkg in sorted(set(image_only) - image):
        findings.append(f"IMAGE_ONLY gives a reason for `{pkg}`, which {packages_path} no longer "
                        "installs")
    for prog in sorted(set(program_package) - set(named.programs)):
        findings.append(f"PROGRAM_PACKAGE maps `{prog}`, which no lane asks for any more")
    for prog in sorted(set(downloaded) - set(named.programs)):
        findings.append(f"DOWNLOADED names `{prog}`, which no lane asks for any more")
    for prog in sorted(set(recipe_installed) - set(named.programs)):
        findings.append(f"RECIPE_INSTALLED names `{prog}`, which no lane asks for any more")
    return findings


# ---------------------------------------------------------------- OCI layouts


def _blob(tar: tarfile.TarFile, digest: str) -> bytes:
    member = tar.extractfile(f"blobs/sha256/{digest.split(':', 1)[1]}")
    if member is None:
        raise ValueError(f"the layout holds no blob {digest}")
    data = member.read()
    if "sha256:" + hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"blob {digest} does not hash to its name")
    return data


def oci_index_digest(tar: tarfile.TarFile) -> str:
    """The digest the layout's one entry names, which must be an OCI image index."""
    member = tar.extractfile("index.json")
    if member is None:
        raise ValueError("the layout has no index.json")
    entries = json.load(member).get("manifests") or []
    if len(entries) != 1:
        raise ValueError(f"the layout names {len(entries)} images; the build exports one")
    entry = entries[0]
    if entry.get("mediaType") != INDEX_MEDIA_TYPE:
        raise ValueError(f"the layout names a {entry.get('mediaType')}, not an image index: the "
                         "lock holds an index digest (bx RFC 0034, 4.1.1), so the build asks for "
                         "one (BUILDKIT_MULTI_PLATFORM=1)")
    if DIGEST.match(entry.get("digest", "")) is None:
        raise ValueError(f"the layout's entry has no sha256 digest: {entry.get('digest')!r}")
    _blob(tar, entry["digest"])
    return entry["digest"]


def oci_blobs(tar: tarfile.TarFile) -> list[tuple[str, str]]:
    """(role, digest) of the index, each manifest, its config and its layers, in order."""
    index = oci_index_digest(tar)
    rows = [("index", index)]
    for m in json.loads(_blob(tar, index)).get("manifests") or []:
        platform = m.get("platform") or {}
        where = f"{platform.get('os', '?')}/{platform.get('architecture', '?')}"
        rows.append((f"manifest {where}", m["digest"]))
        manifest = json.loads(_blob(tar, m["digest"]))
        rows.append((f"config {where}", manifest["config"]["digest"]))
        for i, layer in enumerate(manifest.get("layers") or []):
            rows.append((f"layer {i} {where}", layer["digest"]))
    return rows


# ---------------------------------------------------------------- the commands


def read_decl(root: Path = ROOT) -> Decl:
    return image_decl((root / BX_TOML).read_text(encoding="utf-8"))


def check(root: Path = ROOT) -> int:
    try:
        decl = read_decl(root)
        selected = variant_of(decl.select)
        lock_text = (root / decl.lock).read_text(encoding="utf-8")
        recipes = {v.key: recipe_hash(root, v) for v in VARIANTS}
        packages = {}
        for v in VARIANTS:
            build_args(root, v)
            packages[v.key] = read_packages((root / v.packages).read_text(encoding="utf-8"), v.packages)
        named = lane_names(root)
        pins = {v.key: variant_pins(root, v) for v in VARIANTS}
        tracked = tracked_files(root, IMAGE_DIR)
        containerfiles = {v.key: (root / v.containerfile).read_text(encoding="utf-8") for v in VARIANTS}
    except (OSError, ValueError) as e:
        print(f"  image-lock FAIL: {e}", file=sys.stderr)
        return 2
    findings = lock_findings(lock_text, recipes)
    findings += recipe_dir_findings(tracked, decl.lock)
    findings += select_findings(selected)
    for v in VARIANTS:
        if v.lanes:
            findings += census(packages[v.key], named, pins[v.key], containerfiles[v.key], variant=v)
    for f in findings:
        print(f"  image-lock FAIL: {f}", file=sys.stderr)
    if findings:
        return 1
    for v in VARIANTS:
        line, why = select_line(lock_text, v.key)
        locked = f"line {line.number} locks {line.digest}" if line else why
        held = "held to the lanes" if v.lanes else "its list the contract"
        print(f"  image-lock: [{' '.join(v.key)}] recipe {recipes[v.key][:12]}; {decl.lock}: {locked}; "
              f"{len(packages[v.key])} package(s), {held}")
    print(f"  image-lock: {len(named.packages)} package(s) named by the lanes' lists and tables, "
          f"{len(named.programs)} program(s) asked, {len(NOT_IN_IMAGE)} left out by name, "
          f"{len(IMAGE_ONLY)} carried for the image's own reason")
    return 0


def github_output(pairs: dict[str, str]) -> None:
    path = os.environ.get("GITHUB_OUTPUT")
    if not path:
        raise ValueError("GITHUB_OUTPUT is not set: this is a step of a hosted job")
    with open(path, "a", encoding="utf-8") as out:
        for key, value in pairs.items():
            out.write(f"{key}={value}\n")


def container(repository: str, root: Path = ROOT) -> tuple[str, str]:
    """The `container:` value of a job that runs in the image, and why; empty runs it on the
    runner."""
    decl = read_decl(root)
    line, why = select_line((root / decl.lock).read_text(encoding="utf-8"), decl.select)
    if line is None:
        return "", f"{decl.lock} has {why}; the jobs that run in the image run on the runner"
    if not repository:
        return "", ("vars.WZ_IMAGE_REPOSITORY is empty: no hosted copy of the image is named, so "
                    "the jobs that run in it run on the runner")
    if REPOSITORY.match(repository) is None:
        raise ValueError(f"vars.WZ_IMAGE_REPOSITORY {repository!r} is not a repository "
                         "(<registry>/<name>, lowercase, no tag and no digest)")
    value = f"{repository}@{line.digest}"
    return value, f"the jobs that run in the image run in {value} ({decl.lock} line {line.number})"


def toolchain_pin(text: str) -> tuple[str, list[str]]:
    """rust-toolchain.toml's channel and targets."""
    channel = re.search(r'^channel\s*=\s*"([^"]+)"', text, re.M)
    targets = re.search(r"^targets\s*=\s*\[(.*?)\]", text, re.M | re.S)
    if channel is None:
        raise ValueError(f"{TOOLCHAIN} names no channel")
    listed = re.findall(r'^\s*"([^"]+)"', targets.group(1), re.M) if targets else []
    return channel.group(1), listed


def in_image(list_file: str, root: Path = ROOT) -> int:
    """Inside the image: a job's apt list is installed, and the pinned toolchain answers in this
    tree with downloads refused."""
    import apt_package_census

    failed = []
    pkgs = [p.split("=", 1)[0] for p in apt_package_census.read_apt_list(root / list_file)]
    for pkg in pkgs:
        q = subprocess.run(["dpkg-query", "-W", "--showformat=${db:Status-Status}", pkg],
                           capture_output=True, text=True, check=False)
        if q.stdout.strip() != "installed":
            failed.append(f"`{pkg}` of {list_file} is not installed in this image")
    channel, targets = toolchain_pin((root / TOOLCHAIN).read_text(encoding="utf-8"))
    env = {**os.environ, "RUSTUP_AUTO_INSTALL": "0"}
    rustc = subprocess.run(["rustc", "--version"], cwd=root, env=env, capture_output=True,
                           text=True, check=False)
    if rustc.returncode != 0 or not rustc.stdout.startswith(f"rustc {channel} "):
        failed.append(f"rustc in this tree is not the pinned {channel} without a download: "
                      f"{(rustc.stdout or rustc.stderr).strip()}")
    have = subprocess.run(["rustup", "target", "list", "--installed"], cwd=root, env=env,
                          capture_output=True, text=True, check=False).stdout.split()
    failed += [f"the pinned toolchain has no standard library for {t}" for t in targets
               if t not in have]
    for f in failed:
        print(f"::error title=build image::{f}")
    if failed:
        return 1
    print(f"image: {len(pkgs)} package(s) of {list_file} installed; rustc {channel} with "
          f"{len(targets)} target(s), nothing downloaded")
    return 0


# ---------------------------------------------------------------- selftest


def _layout(entry_type: str) -> bytes:
    """An exported OCI layout in a tar: one manifest with one layer, under an index or not."""
    blobs: dict[str, bytes] = {}

    def put(obj: dict) -> tuple[str, int]:
        data = json.dumps(obj, sort_keys=True).encode()
        digest = "sha256:" + hashlib.sha256(data).hexdigest()
        blobs[digest] = data
        return digest, len(data)

    layer = b"layer"
    layer_digest = "sha256:" + hashlib.sha256(layer).hexdigest()
    blobs[layer_digest] = layer
    config = put({"architecture": "amd64", "os": "linux"})
    manifest = put({"schemaVersion": 2, "config": {"digest": config[0], "size": config[1]},
                    "layers": [{"digest": layer_digest, "size": len(layer)}]})
    top = manifest
    if entry_type == INDEX_MEDIA_TYPE:
        top = put({"schemaVersion": 2, "mediaType": INDEX_MEDIA_TYPE, "manifests": [
            {"digest": manifest[0], "size": manifest[1],
             "platform": {"os": "linux", "architecture": "amd64"}}]})
    files = {"index.json": json.dumps({"schemaVersion": 2, "manifests": [
        {"mediaType": entry_type, "digest": top[0], "size": top[1]}]}).encode()}
    files.update({f"blobs/sha256/{d.split(':', 1)[1]}": b for d, b in blobs.items()})
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w") as t:
        for name, data in files.items():
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
    return buf.getvalue()


def selftest() -> int:
    cases = 0

    def expect(cond: bool, what: str) -> None:
        nonlocal cases
        if not cond:
            raise AssertionError(what)
        cases += 1

    def refused(fn, what: str) -> None:
        try:
            fn()
        except ValueError:
            expect(True, what)
        else:
            raise AssertionError(f"{what}: accepted")

    toml = ('[land]\nremote = "origin"\n\n[image]\n# the lock\nlock = "scripts/image/image.lock"\n'
            'select = ["noble", "build"]\nrepository = "images/x"\n\n[actions.y]\nrun = "true"\n')
    decl = image_decl(toml)
    expect(decl == Decl("scripts/image/image.lock", ("noble", "build"), "images/x"),
           f"[image] reads {decl}")
    refused(lambda: image_decl('[land]\nremote = "origin"\n'), "a bx.toml with no [image]")
    refused(lambda: image_decl('[image]\nlock = "l"\nselect = []\nrepository = "images/x"\n'),
            "an empty select")
    refused(lambda: image_decl('[image]\nselect = ["a"]\nrepository = "images/x"\n'),
            "an [image] with no lock")

    rec, dig = "a" * 64, "sha256:" + "b" * 64
    sel = ("noble", "build")
    other = ("noble", "reference")
    recipes = {sel: rec, other: "e" * 64}
    expect(select_line("# only a comment\n\n", sel)[0] is None, "an empty lock is no image")
    one = f"# head\nnoble build {rec} {dig}\nnoble reference {'e' * 64} sha256:{'c' * 64}\n"
    line, _ = select_line(one, sel)
    expect(line is not None and line.number == 2 and line.digest == dig,
           f"the selected line is {line}")
    expect(lock_findings(one, recipes) == [], "a well-formed lock, each line from its variant's recipe")
    two = one + f"noble build {rec} {dig}\n"
    refused(lambda: select_line(two, sel), "two lines for one selection")
    expect(any("both lock" in f for f in lock_findings(two, recipes)), "two lines are a finding")
    expect(any("was written from recipe" in f for f in lock_findings(one, {**recipes, sel: "d" * 64})),
           "a line another recipe wrote is a finding")
    # Red if one variant's line is judged by another variant's recipe: a change to the reference
    # variant's recipe outdates its own line and leaves the build variant's line standing.
    moved = lock_findings(one, {**recipes, other: "f" * 64})
    expect(len(moved) == 1 and "[noble reference]" in moved[0] and "line 3" in moved[0],
           f"a moved recipe outdates its variant's line alone: {moved}")
    expect(any("no variant" in f for f in lock_findings(f"noble lint {rec} {dig}\n", recipes)),
           "a line for no variant is a finding")
    expect(any("is not" in f for f in lock_findings(f"noble build {dig}\n", recipes)),
           "a line without its recipe column is a finding")
    expect(any("is not" in f for f in lock_findings(f"noble build {rec} sha256:XY\n", recipes)),
           "a digest that is not 64 hex digits is a finding")

    ci = ('env:\n  SHELLCHECK_VERSION: "1.0"\n  SHELLCHECK_SHA256: "s"\n'
          '  ACTIONLINT_VERSION: "2"\n  ACTIONLINT_SHA256: "a"\n')
    expect(ci_pins(ci) == {"ACTIONLINT_SHA256": "a", "ACTIONLINT_VERSION": "2",
                           "SHELLCHECK_SHA256": "s", "SHELLCHECK_VERSION": "1.0"},
           "the workflow's pins")
    expect(ci_pins(ci + '  SHELLCHECK_VERSION: "1.0"\n')["SHELLCHECK_VERSION"] == "1.0",
           "a pin stated twice with one value")
    refused(lambda: ci_pins(ci + '  SHELLCHECK_VERSION: "1.1"\n'), "a pin stated two ways")
    refused(lambda: ci_pins(ci.replace("ACTIONLINT_SHA256", "OTHER")), "a pin not stated")

    expect(snapshot_epoch("FROM x\nARG APT_SNAPSHOT=20261115T000000Z\n") == 1794700800,
           "the snapshot's moment is SOURCE_DATE_EPOCH")
    refused(lambda: snapshot_epoch("ARG APT_SNAPSHOT=latest\n"), "a snapshot that is no moment")
    refused(lambda: snapshot_epoch("FROM x\n"), "no snapshot")

    # Two variants over one shared script, one of them with the toolchain file and the pins too.
    tool = Variant(("noble", "build"), (TOOLCHAIN, BUILD_SH), CI_PINS, lanes=True)
    bare = Variant(("noble", "reference"), (BUILD_SH,))
    pair = (tool, bare)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / ".github/workflows").mkdir(parents=True)
        for rel in sorted({f for v in pair for f in v.files}):
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text(f"{rel}\n")
        for v in pair:
            (root / v.containerfile).write_text(f"# {v.name}\nARG APT_SNAPSHOT=20261115T000000Z\n")
        (root / PINS_YML).write_text(ci)

        def hashes() -> tuple[str, str]:
            return recipe_hash(root, tool), recipe_hash(root, bare)

        before = hashes()
        expect(hashes() == before, "the recipe hash is a function of its inputs")
        expect(before[0] != before[1], "two variants have two recipes")
        # Red if a change to one variant's recipe moves the other's hash, either way.
        (root / tool.packages).write_text("gcc\n")
        after = hashes()
        expect(after[0] != before[0] and after[1] == before[1],
               "the build variant's list moves its hash alone")
        (root / bare.containerfile).write_text("# changed\nARG APT_SNAPSHOT=20261115T000000Z\n")
        again = hashes()
        expect(again[0] == after[0] and again[1] != after[1],
               "the reference variant's Containerfile moves its hash alone")
        (root / TOOLCHAIN).write_text("[toolchain]\n")
        tooled = hashes()
        expect(tooled[0] != again[0] and tooled[1] == again[1],
               "a file one variant shares moves that variant alone")
        (root / BUILD_SH).write_text("# build.sh changed\n")
        shared = hashes()
        expect(shared[0] != tooled[0] and shared[1] != tooled[1],
               "a file both variants share moves both")
        (root / PINS_YML).write_text(ci.replace('"1.0"', '"1.1"'))
        pinned = hashes()
        expect(pinned[0] != shared[0] and pinned[1] == shared[1],
               "a pin moves the variant that takes it alone")
        (root / PINS_YML).write_text(ci.replace('"1.0"', '"1.1"') + "jobs: {}\n")
        expect(hashes() == pinned, "the rest of the workflow moves no hash")
        expect(build_args(root, tool)[0] == "SOURCE_DATE_EPOCH=1794700800"
               and len(build_args(root, tool)) == 1 + len(CI_PINS), "the build variant's arguments")
        expect(build_args(root, bare) == ["SOURCE_DATE_EPOCH=1794700800"],
               "a variant that takes no pin is given none")
    # Red if the tree's own variants lose the shapes the cases above hold: the reference variant
    # moved by the toolchain or a lint pin, or held to the lanes.
    expect([v for v in VARIANTS if v.lanes] == [BUILD], "the census holds the build variant alone")
    expect(select_findings(BUILD) == [] and len(select_findings(REFERENCE)) == 1,
           "select naming the reference variant is a finding")
    expect(REFERENCE.shared == (BUILD_SH,) and REFERENCE.pins == (),
           "the reference variant shares the build script alone and takes no pin")
    expect(len({v.key for v in VARIANTS}) == len(VARIANTS)
           and all(v.key[0] == BUILD.key[0] for v in VARIANTS), "one distribution, a key a variant")
    expect(variant_of(("noble", "build"), pair) is tool and variant_named("reference", pair) is bare,
           "a variant by its key and by its name")
    refused(lambda: variant_of(("noble", "lint"), pair), "a key no variant has")
    expect(bare.context == (bare.containerfile, bare.packages) and BUILD_SH not in tool.context,
           "a build context holds the variant's files but the script")

    lock = f"{IMAGE_DIR}/image.lock"
    tracked = [*{f for v in pair for f in v.files}, lock]
    expect(recipe_dir_findings(tracked, lock, pair) == [], "every file of the directory is classified")
    expect(len(recipe_dir_findings([*tracked, f"{IMAGE_DIR}/extra.sh"], lock, pair)) == 1,
           "an unclassified file of the directory is a finding")
    expect(len(recipe_dir_findings([p for p in tracked if p != bare.packages], lock, pair)) == 1,
           "an untracked recipe file is a finding")

    expect(read_packages("a\nb-c\ng++\n", "l") == {"a", "b-c", "g++"}, "a canonical package list")
    refused(lambda: read_packages("b\na\n", "l"), "an unsorted package list")
    refused(lambda: read_packages("a\na\n", "l"), "a repeated package")
    refused(lambda: read_packages("# x\na\n", "l"), "a comment in the package list")
    refused(lambda: read_packages("a", "l"), "a list without its last newline")

    args = "ARG SHELLCHECK_VERSION\nARG SHELLCHECK_SHA256\n"
    pins = {"SHELLCHECK_VERSION": "1", "SHELLCHECK_SHA256": "s"}
    named = Named({"cmake": {"ci.list"}, "qemu-system-arm": {"ci.list"}},
                  {"cc": {"G"}, "shellcheck": {"0"}})
    kw = {"not_in_image": {"qemu-system-arm": "r"}, "image_only": {"git": "r"},
          "program_package": {"cc": "gcc"}, "downloaded": {"shellcheck": "SHELLCHECK"},
          "recipe_installed": {}}
    full = {"cmake", "gcc", "git"}
    clean = census(full, named, pins, args, **kw)
    expect(clean == [], f"a clean census reads {clean}")
    expect(any("`cmake` is named" in f for f in census({"gcc", "git"}, named, pins, args, **kw)),
           "a named package the image lacks")
    expect(any("installs `jq`" in f for f in census(full | {"jq"}, named, pins, args, **kw)),
           "an image package with no reason")
    expect(any(f"which {BUILD.packages} installs" in f
               for f in census(full | {"qemu-system-arm"}, named, pins, args, **kw)),
           "a left-out package the image installs")
    gone = Named({"cmake": {"ci.list"}}, named.programs)
    expect(any("no lane names any more" in f for f in census(full, gone, pins, args, **kw)),
           "a left-out package no lane names")
    dropped = census({"cmake", "gcc"}, named, pins, args, **kw)
    expect(any("no longer installs" in f for f in dropped),
           "an image reason for a package the image dropped")
    unmapped = Named(named.packages, {**named.programs, "lld": {"X"}})
    expect(any("`lld`" in f for f in census(full, unmapped, pins, args, **kw)),
           "a program no row maps")
    expect(any("ARG SHELLCHECK_SHA256" in f
               for f in census(full, named, pins, "ARG SHELLCHECK_VERSION\n", **kw)),
           "a downloaded program the Containerfile takes no pin for")
    stale = {**kw, "program_package": {"cc": "gcc", "ld": "binutils"}}
    expect(any("`ld`" in f for f in census(full, named, pins, args, **stale)),
           "a program row no lane asks for")
    rustup = Named(named.packages, {**named.programs, "rustup": {"V"}})
    own = {**kw, "recipe_installed": {"rustup": "RUSTUP"}}
    pinned_args = args + "ARG RUSTUP_VERSION=1\nARG RUSTUP_SHA256=s\n"
    expect(census(full, rustup, pins, pinned_args, **own) == [],
           "a program the recipe installs at its own pin")
    expect(any("ARG RUSTUP_SHA256=" in f for f in census(full, rustup, pins,
                                                          args + "ARG RUSTUP_VERSION=1\n", **own)),
           "a program the recipe installs with no pin of its own")
    expect(any("RECIPE_INSTALLED names `rustup`" in f
               for f in census(full, named, pins, pinned_args, **own)),
           "a recipe-installed program no lane asks for")

    with tarfile.open(fileobj=io.BytesIO(_layout(INDEX_MEDIA_TYPE))) as t:
        digest = oci_index_digest(t)
        roles = [r for r, _ in oci_blobs(t)]
    expect(DIGEST.match(digest) is not None, "the index digest of a layout")
    expect(roles == ["index", "manifest linux/amd64", "config linux/amd64", "layer 0 linux/amd64"],
           f"the blobs of a layout: {roles}")
    manifest_only = _layout("application/vnd.oci.image.manifest.v1+json")
    with tarfile.open(fileobj=io.BytesIO(manifest_only)) as t:
        refused(lambda: oci_index_digest(t), "a layout that names a manifest, not an index")

    expect(toolchain_pin('[toolchain]\nchannel = "1.2.3"\ntargets = [\n    "a",\n    # c\n'
                         '    "b",\n]\n') == ("1.2.3", ["a", "b"]), "the toolchain pin")

    # Red if the command line build.sh reads gives another variant's words, or takes a name that
    # is no variant's.
    def cli(*args: str) -> str:
        a = parser().parse_args(args)
        return variant_text(a, asked_variant(a))

    expect(json.loads(cli("--variants")) == [v.name for v in VARIANTS], "--variants")
    for v in VARIANTS:
        expect(cli("--select-key", "--variant", v.name).split() == list(v.key), f"--select-key of {v.name}")
        expect(cli("--context", "--variant", v.name).split() == list(v.context), f"--context of {v.name}")
    refused(lambda: cli("--select-key", "--variant", "no-such-variant"), "a name that is no variant's")

    print(f"image_lock selftest: {cases} cases pass")
    return 0


def parser() -> argparse.ArgumentParser:
    ap = argparse.ArgumentParser(description="the build image's lock, recipe and census")
    group = ap.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true")
    group.add_argument("--selftest", action="store_true")
    group.add_argument("--variants", action="store_true")
    group.add_argument("--recipe-manifest", action="store_true")
    group.add_argument("--recipe-hash", action="store_true")
    group.add_argument("--build-args", action="store_true")
    group.add_argument("--context", action="store_true")
    group.add_argument("--select-key", action="store_true")
    group.add_argument("--container", metavar="REPOSITORY")
    group.add_argument("--workflow-recipe", action="store_true")
    group.add_argument("--in-image", metavar="LIST")
    group.add_argument("--oci-digest", metavar="TAR")
    group.add_argument("--oci-diff", nargs=2, metavar="TAR")
    ap.add_argument("--variant", metavar="NAME",
                    help="the variant a command is about; bx.toml's [image] select names the default")
    return ap


def asked_variant(a: argparse.Namespace) -> Variant:
    """The variant the command `a` is about; BUILD for a command about none."""
    about = a.recipe_manifest or a.recipe_hash or a.build_args or a.context or a.select_key \
        or a.workflow_recipe
    return (variant_named(a.variant) if a.variant else variant_of(read_decl().select)) if about else BUILD


def variant_text(a: argparse.Namespace, variant: Variant) -> str | None:
    """What the command `a` prints where it prints the variants or a fact of `variant`, and None
    for any other: these read files and nothing else, so the selftest asks them by their words."""
    if a.variants:
        return json.dumps([v.name for v in VARIANTS]) + "\n"
    if a.recipe_manifest:
        return recipe_manifest(ROOT, variant)
    if a.recipe_hash:
        return recipe_hash(ROOT, variant) + "\n"
    if a.build_args:
        return "\n".join(build_args(ROOT, variant)) + "\n"
    if a.context:
        return "\n".join(variant.context) + "\n"
    if a.select_key:
        return " ".join(variant.key) + "\n"
    return None


def main() -> int:
    a = parser().parse_args()
    if a.selftest:
        return selftest()
    if a.check:
        return check()
    try:
        variant = asked_variant(a)
        said = variant_text(a, variant)
        if said is not None:
            sys.stdout.write(said)
        elif a.container is not None:
            value, why = container(a.container)
            github_output({"container": value})
            print(f"::notice title=build image::{why}")
        elif a.workflow_recipe:
            decl = read_decl()
            line, why = select_line((ROOT / decl.lock).read_text(encoding="utf-8"), variant.key)
            n = len(variant.key)
            sys.stdout.write(recipe_manifest(ROOT, variant))
            print(f"lock: {f'line {line.number}' if line else why}")
            github_output({
                "recipe": recipe_hash(ROOT, variant),
                "lock_recipe": line.columns[n] if line and len(line.columns) == n + 2 else "",
                "lock_digest": line.digest if line else "",
                "select": " ".join(variant.key),
            })
        elif a.in_image:
            return in_image(a.in_image)
        elif a.oci_digest:
            with tarfile.open(a.oci_digest) as t:
                print(oci_index_digest(t))
        else:
            with tarfile.open(a.oci_diff[0]) as t:
                first = oci_blobs(t)
            with tarfile.open(a.oci_diff[1]) as t:
                second = oci_blobs(t)
            for i in range(max(len(first), len(second))):
                f = first[i] if i < len(first) else ("-", "-")
                s = second[i] if i < len(second) else ("-", "-")
                print(f"{'same' if f == s else 'DIFFERS':8} {f[0]:28} {f[1]}  {s[1]}")
    except (OSError, ValueError, KeyError, tarfile.TarError) as e:
        print(f"image_lock: {e}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
