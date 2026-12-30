#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R4828 (debt-capi-library-build-not-reusable-by-pinning-repo) -- the proof that a repository which
pins wz builds wz's pico C library under its own name by reference alone
(docs/design/capi-library-build.md section 5.6), on the fixture
`examples/pinned-library/`.

    pinned_library_gate.py --lint
    pinned_library_gate.py --run TARGET PRESET...
    pinned_library_gate.py --run-git TARGET PRESET...
    pinned_library_gate.py --compare WZ_LIBRARY PINNED_LIBRARY
    pinned_library_gate.py --selftest

`--lint` holds the fixture to what a pinning repository writes and nothing more: its files are
`FIXTURE_FILES` (a profile, a patch table, a cargo configuration or a linker script would be a second
definition of wz's, which drifts), its workspace's root is `FIXTURE_WORKSPACE`, the library's crate
its one member and wz excluded, wz itself not carried (`pinning_layout`), its manifests name no profile,
patch or flags, its build script is the one call of `wz_cdylib_build::emit_pico_library` with its
library's name, its root is the three items of `ROOT_ITEMS`, and its `wz-lock` names
`wz-capi-pico`'s `pinning-lock` alone (a list of the ABI crate's features would be a second
definition of wz's too).

`--run` builds, for `TARGET` and the presets, wz's own library (`wz-capi-pico-lib`) and the fixture's,
laid out outside the checkout with wz under its root a link to this checkout (`pinning_layout`),
each by the command `capi_library_build.py` resolves, and compares the two (`--compare`): the same
exported names, the same imported names and libraries, and each part of the text equal up to what the
two library names differ by (`NAME_TOLERANCE_BYTES` for each byte of that difference, set from the names a
library records: its file name, its SONAME or export directory, its symbols' file name), and, in a
section that may hold a name, the padding a name's bytes move (`section_allowance`). Each
library is held to `shipped_names.py` too. Then it builds the fixture once more as a repository checked
out in another directory, laid out under a path of another length with wz under it a clone of the
git source below, and holds that library to the same bytes as the first: a path of the place a build
is made at that reaches the library makes a library of each place (`relocation`). `--run-git` builds the fixture once more with its
dependencies on wz taken from a git source, in a directory of its own, by the command the PINNED
checkout's own `capi_library_build.py` prints, as a pinning repository builds it, so the packaging rule is
seen to map a cargo git checkout as well. The git source is a depth-1 snapshot of this checkout's
`HEAD` made by the git program (`git_source`: `HEAD`'s tree with only the submodules the library's
graph reads, each without submodules of its own), fetched by cargo through the git program as the
fixture's `.cargo/config.toml` says (`GIT_CLI_ENV`): cargo's built-in git, over the whole repository
and every submodule, held 20 GB for 25 minutes on the first run before any build began. Exit 0 when
nothing is found, 1 on a finding, 2 on a refusal.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import shlex
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import capi_library_build  # noqa: E402  (the resolved build of a pinning repository's library)
import nondefault_feature_legs_gate  # noqa: E402  (a manifest's [features] table, read from its text)
import pinning_layout  # noqa: E402  (the fixture laid out with wz under its root)
import elf_facts  # noqa: E402
import pico_windows_package as windows  # noqa: E402  (a DLL's exports, imports and sizes)
import shipped_names  # noqa: E402
import symbol_listing  # noqa: E402
import wz_package  # noqa: E402  (the strip a packaged Linux library is made with)

ROOT = pathlib.Path(__file__).resolve().parents[2]
CRATES = ROOT / "crates"
FIXTURE = ROOT / "examples" / "pinned-library"
FIXTURE_CRATE = "wz-example-pinned-library"
FIXTURE_LIBRARY = "pinned_pico"
#: The directory of the library's crate, the workspace's one member, and where wz lies under the
#: workspace's root, a pinning repository's submodule, which the fixture does not carry
#: (`pinning_layout` says why it lies there and why the fixture holds no link to the checkout).
FIXTURE_MEMBER = "library"
FIXTURE_WZ = pinning_layout.WZ
FIXTURE_WORKSPACE = {"workspace": {"members": [FIXTURE_MEMBER], "exclude": [FIXTURE_WZ], "resolver": "2"}}
WZ_CRATE = "wz-capi-pico-lib"
WZ_LIBRARY = "wz_capi_pico"
FIXTURE_FILES = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "README.md",
                 f"{FIXTURE_MEMBER}/Cargo.toml", f"{FIXTURE_MEMBER}/build.rs", f"{FIXTURE_MEMBER}/src/lib.rs")
ROOT_ITEMS = ('#![cfg_attr(panic = "abort", no_std)]', "extern crate abi;", '#[cfg(panic = "abort")]',
              "abi::c_library_runtime!();")
#: What a manifest of a pinning repository's library does not state: wz's definitions, by path.
MANIFEST_REFUSED = (("[profile", "a profile"), ("[patch", "a patch table"), ("rustflags", "flags"),
                    ("[target.", "a target table"))
#: The bytes the texts of the two libraries may differ by for each byte their names differ by.
NAME_TOLERANCE_BYTES = 4
#: The flags of a section the loader maps to write to, and of one that holds code.
SHF_WRITE = 0x1
SHF_EXECINSTR = 0x4
#: The most lines a difference of the texts is attributed by, sections first (`attribution`).
ATTRIBUTION_LINES = 60
#: The flag of a section the loader reads into memory.
SHF_ALLOC = 0x2
#: What a build's paths put into a symbol's demangled name: a crate's disambiguator, a legacy hash.
SYMBOL_HASH = re.compile(r"(?<=\w)\[[0-9a-f]{9,16}\]|::h[0-9a-f]{16}$")
#: How cargo fetches a git source in the git leg, as a pinning repository's own configuration says
#: (`.cargo/config.toml`): by the git program, not by cargo's built-in git. On the first run the
#: built-in one indexed this repository and its submodules for 25 minutes in one process that held
#: 20 GB it could not give back, before any build began.
GIT_CLI_ENV = {"CARGO_NET_GIT_FETCH_WITH_CLI": "true"}
#: What the fixture's `.cargo/config.toml` says, and all it says: anything else is a definition of
#: wz's build, which the repository names by path.
FIXTURE_CARGO_CONFIG = {"net": {"git-fetch-with-cli": True}}
#: Who writes the snapshot commits, and when: fixed, so one tree is one commit on every run.
SNAPSHOT_ENV = {"GIT_AUTHOR_NAME": "wz", "GIT_AUTHOR_EMAIL": "wz@invalid", "GIT_COMMITTER_NAME": "wz",
                "GIT_COMMITTER_EMAIL": "wz@invalid", "GIT_AUTHOR_DATE": "@0 +0000",
                "GIT_COMMITTER_DATE": "@0 +0000"}
GITLINK = "160000"
NO_OBJECT = "0" * 40


class Refusal(Exception):
    """The proof cannot be made as asked."""


def code_lines(text: str) -> list[str]:
    """The lines of a Rust source that are code: no blank line and no comment line."""
    return [line.strip() for line in text.splitlines()
            if line.strip() and not line.strip().startswith("//")]


def lib_name(manifest: str) -> str | None:
    """The `[lib] name` of a manifest's text."""
    inside = False
    for line in manifest.splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            inside = stripped == "[lib]"
            continue
        match = re.match(r'^name\s*=\s*"([^"]+)"', stripped) if inside else None
        if match:
            return match.group(1)
    return None


def lint_findings(directory: pathlib.Path) -> list[str]:
    """What the fixture holds beyond what a pinning repository writes (module doc)."""
    files = sorted(p.relative_to(directory).as_posix() for p in directory.rglob("*")
                   if p.is_file() and p.relative_to(directory).parts[0] not in ("target", FIXTURE_WZ))
    findings = [f"{f}: a file a pinning repository does not write" for f in files if f not in FIXTURE_FILES]
    findings += [f"{f}: missing" for f in FIXTURE_FILES if f not in files]
    findings += relocation_findings(directory)
    manifest_path = f"{FIXTURE_MEMBER}/Cargo.toml"
    manifest = (directory / manifest_path).read_text(encoding="utf-8") if (directory / manifest_path).is_file() else ""
    for name in ("Cargo.toml", manifest_path):
        text = (directory / name).read_text(encoding="utf-8") if (directory / name).is_file() else ""
        for marker, what in MANIFEST_REFUSED:
            if any(line.strip().startswith(marker) for line in text.splitlines()
                   if not line.strip().startswith("#")):
                findings.append(f"{name}: states {what}, which is wz's, named by path")
    try:
        lock = nondefault_feature_legs_gate.manifest_features(manifest).get(capi_library_build.LOCK_FEATURE)
    except ValueError:
        lock = None
    key, slash, named = (lock[0] if lock and len(lock) == 1 else "").partition("/")
    if not (key and slash and named == capi_library_build.LOCK_AGGREGATE):
        findings.append(f"{manifest_path}: {capi_library_build.LOCK_FEATURE} is not the one name of "
                        f"{capi_library_build.ABI_CRATE}'s {capi_library_build.LOCK_AGGREGATE}; a list of "
                        "the ABI crate's features is a second definition of wz's, which drifts")
    config = directory / ".cargo" / "config.toml"
    if config.is_file():
        try:
            said = capi_library_build.wz_config.read_decl_toml(config.read_text(encoding="utf-8"))
        except ValueError as err:
            said = {"unreadable": str(err)}
        if said != FIXTURE_CARGO_CONFIG:
            findings.append(".cargo/config.toml: says more or other than net.git-fetch-with-cli = true, its one "
                            "setting; the rest of the build is wz's, named by path")
    toolchain = directory / "rust-toolchain.toml"
    if toolchain.is_file():
        try:
            channel = capi_library_build.pinned_channel(toolchain.read_text(encoding="utf-8"))
        except capi_library_build.Refusal:
            channel = None
        wz_channel = capi_library_build.pinned_channel(capi_library_build.TOOLCHAIN_FILE.read_text(encoding="utf-8"))
        if channel != wz_channel:
            findings.append(f"rust-toolchain.toml: names {channel or 'no channel'}, and wz is built with {wz_channel}")
    library = lib_name(manifest)
    if library is None:
        findings.append(f"{manifest_path}: names no library ([lib] name)")
    member = directory / FIXTURE_MEMBER
    if (member / "build.rs").is_file():
        build = code_lines((member / "build.rs").read_text(encoding="utf-8"))
        if build != ["fn main() {", f'wz_cdylib_build::emit_pico_library("{library}");', "}"]:
            findings.append(f"{FIXTURE_MEMBER}/build.rs: is not the one call of "
                            f"wz_cdylib_build::emit_pico_library(\"{library}\")")
    if (member / "src" / "lib.rs").is_file():
        root = [line for line in code_lines((member / "src" / "lib.rs").read_text(encoding="utf-8"))
                if not line.startswith("//!")]
        if root != list(ROOT_ITEMS):
            findings.append(f"{FIXTURE_MEMBER}/src/lib.rs: is not the three items of the library root")
    return findings


def relocation_findings(directory: pathlib.Path) -> list[str]:
    """What keeps the fixture's library the same bytes wherever it is checked out (`FIXTURE_WORKSPACE`):
    a workspace manifest at its root other than that one, and wz carried in it, which in this tree
    could only be a link to the checkout's own root (`pinning_layout`)."""
    findings = []
    try:
        said = capi_library_build.wz_config.read_decl_toml((directory / "Cargo.toml").read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        said = {"unreadable": str(err)}
    if said != FIXTURE_WORKSPACE:
        findings.append(f"Cargo.toml: is not the workspace whose one member is {FIXTURE_MEMBER}/ and whose root "
                        f"holds wz at {FIXTURE_WZ}/, excluded from its members; a path package outside the root "
                        "is named by its absolute path in the library's symbols")
    if os.path.lexists(directory / FIXTURE_WZ):
        findings.append(f"{FIXTURE_WZ}: the fixture carries wz, which a tool lays out beside a copy of it "
                        "(pinning_layout.py): a link to the checkout's own root is a cycle")
    return findings


def elf_facts_of(data: bytes, nm: str) -> dict:
    """The exported and imported names, the needed libraries and the text of an ELF library: each section
    that is loaded and not written, with its bytes, its alignment and whether it holds code."""
    with tempfile.NamedTemporaryFile(suffix=".so", delete=False) as tmp:
        tmp.write(data)
    try:
        def names(*flags: str) -> list[str]:
            out = subprocess.run([nm, "-D", *flags, tmp.name], capture_output=True, text=True, check=True).stdout
            return sorted(line.split()[-1] for line in out.splitlines() if line.split())
        return {"exports": names("--defined-only"), "imports": names("--undefined-only"),
                "needed": sorted(elf_facts.dynamic_facts(data).get("needed", [])),
                "text": {s.name: (s.size, s.align, bool(s.flags & SHF_EXECINSTR)) for s in elf_facts.sections(data)
                         if s.flags & SHF_ALLOC and not s.flags & SHF_WRITE}}
    finally:
        os.unlink(tmp.name)


def pe_facts_of(data: bytes) -> dict:
    """The exported and imported names and the text of a DLL, from its own tables."""
    return {"exports": sorted(windows.pe_exports(data)), "imports": sorted(windows.pe_imports(data)),
            "needed": [], "text": {"text": (windows.pe_sizes(data)["text"], 1, True)}}


def section_allowance(aligned: int, code: bool, name_difference: int) -> int:
    """The bytes a section of the text may differ by between libraries whose names differ by
    `name_difference` bytes. A shorter name before an aligned item moves the padding between the two:
    everything from the section's last item of its own alignment on moves by a multiple of that
    alignment, so by less than one alignment past what the names moved. Code holds no name."""
    names = NAME_TOLERANCE_BYTES * abs(name_difference)
    return names if code or not names else names + aligned - 1


def compare_findings(wz: dict, pinned: dict, name_difference: int) -> list[str]:
    """What tells the pinning repository's library from wz's own (module doc)."""
    findings = []
    for key in ("exports", "imports", "needed"):
        if wz[key] != pinned[key]:
            only_wz = sorted(set(wz[key]) - set(pinned[key]))[:5]
            only_pinned = sorted(set(pinned[key]) - set(wz[key]))[:5]
            findings.append(f"{key} differ: wz's alone {only_wz}, the pinned library's alone {only_pinned}")
    absent = (0, 1, True)
    for section in sorted({*wz["text"], *pinned["text"]}):
        (ours, aligned, code), (theirs, their_aligned, their_code) = (
            side["text"].get(section, absent) for side in (wz, pinned))
        allowed = section_allowance(max(aligned, their_aligned), code or their_code, name_difference)
        if abs(ours - theirs) > allowed:
            findings.append(f"texts differ by {theirs - ours} bytes of {section} (wz {ours}, pinned {theirs}), "
                            f"more than the {allowed} the names' difference allows there")
    return findings


def moved(wz: dict[str, int], pinned: dict[str, int]) -> list[str]:
    """Each name whose bytes differ between the two, the largest difference first."""
    names = [name for name in {*wz, *pinned} if wz.get(name, 0) != pinned.get(name, 0)]
    names.sort(key=lambda name: (-abs(pinned.get(name, 0) - wz.get(name, 0)), name))
    return [f"{name} {wz.get(name, 0)} -> {pinned.get(name, 0)}" for name in names]


def symbol_bytes(listing: str) -> dict[str, int]:
    """The bytes of each symbol in the text of an `nm -S -C --defined-only` listing, the copies of one
    name summed. What a build of another path names otherwise is left out: a crate's disambiguator and a
    symbol's hash, and the library's own name in its symbols."""
    out: dict[str, int] = {}
    for line in listing.splitlines():
        fields = line.split(maxsplit=3)
        if len(fields) == 4 and fields[2] in "tTrRwWvV":
            name = SYMBOL_HASH.sub("", fields[3])
            for library in (WZ_LIBRARY, FIXTURE_LIBRARY):
                name = name.replace(library, "LIBRARY")
            out[name] = out.get(name, 0) + int(fields[1], 16)
    return out


def attribution(wz_lib: pathlib.Path, pinned_lib: pathlib.Path) -> list[str]:
    """Where the texts of two libraries differ: each loaded section whose size does, then each symbol. A
    difference no symbol carries is padding, or a section no symbol names."""
    if wz_lib.read_bytes()[:4] != b"\x7fELF":
        return [f"{path.name}: {windows.size_line(path.read_bytes())}" for path in (wz_lib, pinned_lib)]

    def loaded(path: pathlib.Path) -> dict[str, int]:
        return {s.name: s.size for s in elf_facts.sections(path.read_bytes()) if s.flags & SHF_ALLOC}

    def symbols(path: pathlib.Path) -> dict[str, int]:
        return symbol_bytes(symbol_listing.defined(path, "-S"))
    return [*(f"section {line}" for line in moved(loaded(wz_lib), loaded(pinned_lib))),
            *(f"symbol {line}" for line in moved(symbols(wz_lib), symbols(pinned_lib)))]


def facts_of(path: pathlib.Path) -> dict:
    data = path.read_bytes()
    return pe_facts_of(data) if data[:2] == b"MZ" else elf_facts_of(data, "nm")


def metadata_command(manifest: pathlib.Path, *args: str) -> list[str]:
    """The `cargo metadata` of the workspace of `manifest`, with `args`, held to the workspace's lock
    as the builds it reads for are: a stale lock fails the reading and is not written into the tree."""
    return ["cargo", "metadata", "--format-version", "1", "--locked", *args, "--manifest-path", str(manifest)]


def built_library(manifest: pathlib.Path, target: str, library: str) -> pathlib.Path:
    """Where the resolved build leaves `library` in the workspace of `manifest`."""
    metadata = json.loads(subprocess.run(metadata_command(manifest, "--no-deps"), capture_output=True,
                                         text=True, check=True).stdout)
    out = pathlib.Path(metadata["target_directory"]) / target / capi_library_build.PROFILE
    return out / (f"{library}.dll" if "windows" in target else f"lib{library}.so")


def run_build(manifest: pathlib.Path, crate: str, library: str, target: str, cmd: list[str],
              env_lines: list[str], extra_env: dict[str, str] | None = None) -> pathlib.Path:
    """Run the resolved build `cmd` of `crate` with the limits and policies of `env_lines` (and
    `extra_env`); the file."""
    env = {**os.environ, **(extra_env or {}), **dict(line.split("=", 1) for line in env_lines)}
    print(f"  pinned-library: {shlex.join(cmd)}")
    if subprocess.run(cmd, cwd=manifest.parent, env=env).returncode != 0:
        raise Refusal(f"the build of {crate} failed")
    return built_library(manifest, target, library)


def build(manifest: pathlib.Path, crate: str, library: str, target: str, presets: list[pathlib.Path]) -> pathlib.Path:
    """Build `crate`'s library by the command this checkout's `capi_library_build.resolve` gives; the
    file. For wz's own library and the fixture's path pin, whose wz is this checkout."""
    cmd, env_lines = capi_library_build.resolve(manifest, crate, target, presets, [])
    return run_build(manifest, crate, library, target, cmd, env_lines)


def pinned_build(manifest: pathlib.Path, crate: str, library: str, target: str,
                 presets: list[pathlib.Path]) -> pathlib.Path:
    """Build `crate`'s library as a repository that pins wz by a git source does: by the command the
    PINNED checkout's `capi_library_build.py --print` prints, a preset of this checkout named by its
    path in that one. Kconfig's interpreter is this run's (the one `scripts/provision-kconfiglib.sh`
    provided), handed to the pinned script on its path, as a pinning repository provides its own."""
    metadata = json.loads(subprocess.run(metadata_command(manifest), cwd=manifest.parent, capture_output=True,
                                         text=True, check=True, env={**os.environ, **GIT_CLI_ENV}).stdout)
    checkout = capi_library_build.wz_checkout(metadata)
    script = checkout / "scripts" / "lib" / pathlib.Path(capi_library_build.__file__).name
    pinned = [checkout / p.relative_to(ROOT) if p.is_relative_to(ROOT) else p for p in presets]
    kconfig = capi_library_build.wz_config.kconfiglib_module()
    if kconfig is None:
        raise Refusal("no Kconfig interpreter to hand the pinned checkout (scripts/provision-kconfiglib.sh)")
    env = {**os.environ, **GIT_CLI_ENV, "PYTHONPATH": os.pathsep.join(
        [str(pathlib.Path(kconfig.__file__).parent), *filter(None, [os.environ.get("PYTHONPATH")])])}
    printed = subprocess.run([sys.executable, str(script), "--print", "--manifest-path", str(manifest),
                              "--crate", crate, "--target", target, *map(str, pinned)],
                             cwd=manifest.parent, capture_output=True, text=True, env=env)
    if printed.returncode != 0:
        raise Refusal(f"the pinned checkout's {script.name} refused the build: {printed.stderr.strip()[-600:]}")
    lines = printed.stdout.splitlines()
    if not lines:
        raise Refusal(f"the pinned checkout's {script.name} printed no build")
    return run_build(manifest, crate, library, target, shlex.split(lines[0]), lines[1:], GIT_CLI_ENV)


def shipped_findings(path: pathlib.Path, own: str) -> list[str]:
    """`shipped_names.py`'s findings of the library as packaged: an ELF library stripped as the
    Linux package strips it (`wz_package.strip_debug`), a DLL as it is."""
    if path.read_bytes()[:4] != b"\x7fELF":
        return shipped_names.path_findings(path, shipped_names.Rule(own=(own,)))
    with tempfile.TemporaryDirectory() as tmp:
        shipped = pathlib.Path(tmp) / path.name
        wz_package.strip_debug(path, shipped, None, wz_package.toolchain_objcopy(), strip_all=True)
        return shipped_names.path_findings(shipped, shipped_names.Rule(own=(own,)))


def proved(wz_lib: pathlib.Path, pinned_lib: pathlib.Path) -> int:
    findings = compare_findings(facts_of(wz_lib), facts_of(pinned_lib), len(WZ_LIBRARY) - len(FIXTURE_LIBRARY))
    texts_differ = any(finding.startswith("texts differ") for finding in findings)
    for path, own in ((wz_lib, WZ_LIBRARY), (pinned_lib, FIXTURE_LIBRARY)):
        findings += shipped_findings(path, own)
    for finding in findings:
        print(f"  pinned-library FAIL: {finding}", file=sys.stderr)
    if texts_differ:
        for line in attribution(wz_lib, pinned_lib)[:ATTRIBUTION_LINES]:
            print(f"  pinned-library: {line} (wz -> pinned)", file=sys.stderr)
    print(f"  pinned-library: {pinned_lib.name} against {wz_lib.name}: {'FAIL' if findings else 'PASS'}")
    return 1 if findings else 0


def git_out(args: list[str], cwd: pathlib.Path, env: dict[str, str] | None = None,
            stdin: str | None = None) -> str:
    """What `git args` prints, run in `cwd`; a refusal naming the command when it fails."""
    proc = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, input=stdin,
                          env={**{k: v for k, v in os.environ.items() if not k.startswith("GIT_")}, **(env or {})})
    if proc.returncode != 0:
        raise Refusal(f"git {' '.join(args[:3])} failed in {cwd}: {proc.stderr.strip()[-300:]}")
    return proc.stdout


def submodule_paths(config_text: str) -> dict[str, str]:
    """The submodules a `.gitmodules` names, path -> name, from `git config --get-regexp` output."""
    out: dict[str, str] = {}
    for line in config_text.splitlines():
        key, _, value = line.partition(" ")
        if key.startswith("submodule.") and key.endswith(".path"):
            out[value.strip()] = key[len("submodule."):-len(".path")]
    return out


def gitmodules_of(repo: pathlib.Path, commit: str) -> dict[str, str]:
    """The submodules the commit's `.gitmodules` names (`submodule_paths`), none when it has none."""
    has = git_out(["ls-tree", commit, "--", ".gitmodules"], repo).strip()
    if not has:
        return {}
    return submodule_paths(git_out(["config", "--blob", f"{commit}:.gitmodules", "--get-regexp",
                                    r"^submodule\..*\.path$"], repo))


def needed_submodules(submodules: list[str], package_dirs: list[str]) -> list[str]:
    """The submodule paths (relative to the checkout) a package of the library's graph lies under."""
    return sorted(p for p in submodules
                  if any(d == p or d.startswith(p.rstrip("/") + "/") for d in package_dirs))


#: The manifest section where a package names the directories outside it that its build script reads
#: (`reads`, each as the script joins it to the package's directory). A submodule read from there lies
#: under no package of the graph, so a snapshot keeping only the packages' submodules would leave it
#: out and the build script would find an empty path.
OUTSIDE_SECTION = "wz-build"
#: A path outside its package that a build script names: a string that climbs out of the package.
OUTSIDE_LITERAL = re.compile(r'"((?:\.\./)+[^"\s]+)"')


def outside_mismatch(declared: list[str], scripts: list[str]) -> tuple[list[str], list[str]]:
    """The paths outside the package that the build scripts' texts name and the manifest does not
    declare, and the declared paths that no script names."""
    named = {path for text in scripts for path in OUTSIDE_LITERAL.findall(text)}
    return sorted(named - set(declared)), sorted(set(declared) - named)


def outside_reads(package: dict) -> list[str]:
    """The directories outside its own that a package's build reads, relative to the checkout: those
    its manifest declares under `[package.metadata.wz-build] reads`. A refusal when the declaration
    and the build script differ, either way: the snapshot would then leave out what the build reads."""
    declared = ((package.get("metadata") or {}).get(OUTSIDE_SECTION) or {}).get("reads", [])
    scripts = [pathlib.Path(t["src_path"]).read_text(encoding="utf-8")
               for t in package["targets"] if "custom-build" in t["kind"]]
    undeclared, unnamed = outside_mismatch(declared, scripts)
    if undeclared or unnamed:
        raise Refusal(f"{package['name']}: its build script reads {undeclared} outside the package without "
                      f"[package.metadata.{OUTSIDE_SECTION}] reads naming them, which declares {unnamed} "
                      "the script does not read")
    base = pathlib.Path(package["manifest_path"]).parent.resolve()
    return [(base / path).resolve().relative_to(ROOT.resolve()).as_posix() for path in declared]


def gitmodules_text(kept: list[tuple[str, str, str]]) -> str:
    """A `.gitmodules` of the (name, path, url) of `kept`."""
    return "".join(f'[submodule "{name}"]\n\tpath = {path}\n\turl = {url}\n' for name, path, url in kept)


def snapshot(source: pathlib.Path, expected: str, bare: pathlib.Path, gitlinks: dict[str, str],
             gitmodules: str | None, work: pathlib.Path) -> str:
    """A depth-1 bare repository `bare` of the checkout `source`, whose HEAD must be `expected`,
    holding one commit, the branch `pinned`: `expected`'s tree with every submodule gone but those
    of `gitlinks` (path -> the commit it now names) and its `.gitmodules` replaced by `gitmodules`
    (removed when None). Made by the git program; its commit."""
    git_out(["init", "--bare", "-q", str(bare)], work)
    git_out(["fetch", "-q", "--refmap=", "--depth", "1", source.resolve().as_uri(), "HEAD:refs/heads/source"], bare)
    got = git_out(["rev-parse", "refs/heads/source"], bare).strip()
    if got != expected:
        raise Refusal(f"{source} is at {got}, and the commit it is pinned at is {expected}")
    index = work / f"{bare.name}.index"
    empty = work / f"{bare.name}.tree"
    empty.mkdir()
    env = {"GIT_DIR": str(bare), "GIT_INDEX_FILE": str(index), "GIT_WORK_TREE": str(empty), **SNAPSHOT_ENV}
    git_out(["read-tree", expected], empty, env)
    edits = []
    for line in git_out(["ls-files", "-s"], empty, env).splitlines():
        meta, _, path = line.partition("\t")
        if path == ".gitmodules" or (meta.split()[0] == GITLINK and path not in gitlinks):
            edits.append(f"0 {NO_OBJECT}\t{path}")
    edits += [f"{GITLINK} {commit}\t{path}" for path, commit in sorted(gitlinks.items())]
    if gitmodules is not None:
        blob = git_out(["hash-object", "-w", "--stdin"], empty, env, gitmodules).strip()
        edits.append(f"100644 {blob}\t.gitmodules")
    if edits:
        git_out(["update-index", "--index-info"], empty, env, "\n".join(edits) + "\n")
    tree = git_out(["write-tree"], empty, env).strip()
    commit = git_out(["commit-tree", tree, "-m", f"the tree of {expected} a pinned build reads"],
                     empty, env).strip()
    git_out(["update-ref", "refs/heads/pinned", commit], empty, env)
    git_out(["symbolic-ref", "HEAD", "refs/heads/pinned"], empty, env)
    return commit


def git_source(work: pathlib.Path) -> tuple[str, str]:
    """The git source the git leg pins (module doc): a depth-1 bare repository of this checkout's
    `HEAD` made by the git program, whose one commit is `HEAD`'s tree with only the submodules the
    library's graph reads, each a depth-1 bare repository of its commit without submodules of its
    own. A git dependency has cargo fetch every submodule of the commit, recursively, and this
    repository's include SCE's own, down to one of tens of thousands of test files; the library reads
    none of them. Its URL and its commit."""
    head = git_out(["rev-parse", "HEAD"], ROOT).strip()
    metadata = json.loads(subprocess.run(metadata_command(ROOT / "Cargo.toml", "--all-features"), cwd=CRATES,
                                         capture_output=True, text=True, check=True).stdout)
    packages = [p for p in capi_library_build.build_normalization.graph_packages(metadata, WZ_CRATE)
                if pathlib.Path(p["manifest_path"]).resolve().is_relative_to(ROOT.resolve())]
    # Each package's own directory, and the directories outside it that its build reads.
    dirs = [pathlib.Path(p["manifest_path"]).parent.resolve().relative_to(ROOT.resolve()).as_posix()
            for p in packages] + [path for p in packages for path in outside_reads(p)]
    submodules = gitmodules_of(ROOT, head)
    kept: list[tuple[str, str, str]] = []
    gitlinks: dict[str, str] = {}
    for path in needed_submodules(list(submodules), dirs):
        source = ROOT / path
        pinned = git_out(["rev-parse", f"{head}:{path}"], ROOT).strip()
        nested = gitmodules_of(source, "HEAD")
        inner = needed_submodules([f"{path}/{p}" for p in nested], dirs)
        if inner:
            raise Refusal(f"the library's graph reads {', '.join(inner)}, a submodule of a submodule, "
                          "which the snapshot leaves out")
        bare = work / f"sub-{submodules[path].replace('/', '-')}.git"
        gitlinks[path] = snapshot(source, pinned, bare, {}, None, work)
        kept.append((submodules[path], path, bare.resolve().as_uri()))
    wz = work / "wz.git"
    commit = snapshot(ROOT, head, wz, gitlinks, gitmodules_text(kept), work)
    return wz.resolve().as_uri(), commit


def git_fixture(work: pathlib.Path) -> pathlib.Path:
    """The fixture in `work` with its dependencies on wz taken from a git source (`git_source`),
    fetched by the git program as the fixture's configuration says; its manifest."""
    sources = work / "git"
    sources.mkdir(parents=True)
    url, commit = git_source(sources)
    pinned = work / "pinned"
    member = f"{FIXTURE_MEMBER}/Cargo.toml"
    wz_path = f"../{FIXTURE_WZ}/crates"
    text = (FIXTURE / member).read_text(encoding="utf-8")
    text = text.replace(f'path = "{wz_path}/wz-capi-pico"', f'git = "{url}", rev = "{commit}"')
    text = text.replace(f'path = "{wz_path}/wz-cdylib-build"', f'git = "{url}", rev = "{commit}"')
    if wz_path in text:
        raise Refusal("the fixture's manifest names wz by a path this proof does not rewrite")
    # The repository's files but wz, which the git source stands in for: its toolchain file and
    # cargo configuration among them, so every cargo and rustc run in it, the pinned checkout's
    # script's among them, is wz's toolchain, and fetches by the git program.
    copy_fixture(pinned)
    (pinned / member).write_text(text, encoding="utf-8")
    # wz's packages now come from a git source, which the lock names: cargo writes their entries
    # again and keeps the version of every other package, so the build that follows is locked. The
    # one reading not held to a lock (`metadata_command`): it writes the lock of the fixture's copy.
    subprocess.run(["cargo", "metadata", "--format-version", "1", "--manifest-path", str(pinned / "Cargo.toml")],
                   cwd=pinned, capture_output=True, text=True, check=True, env={**os.environ, **GIT_CLI_ENV})
    return pinned / "Cargo.toml"


def copy_fixture(dest: pathlib.Path) -> None:
    """The fixture's files (`FIXTURE_FILES`) at the same paths under `dest`, without wz."""
    for name in FIXTURE_FILES:
        (dest / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(FIXTURE / name, dest / name)


def laid_out_fixture(work: pathlib.Path) -> pathlib.Path:
    """The fixture laid out in `work` with wz under its root a link to this checkout; its manifest."""
    return pinning_layout.lay_out(FIXTURE, work / "pinning-repository", ROOT) / "Cargo.toml"


def relocated_fixture(work: pathlib.Path) -> pathlib.Path:
    """The fixture as a repository checked out in another directory: laid out under a path of
    another length, with wz under it as a submodule is, a clone of the git source (`git_source`)
    with the submodules the library reads; its manifest."""
    sources = work / "git"
    sources.mkdir(parents=True)
    url, commit = git_source(sources)
    moved = pinning_layout.lay_out(FIXTURE, work / "checked-out-elsewhere" / "pinning-repository", None)
    # The snapshot's submodules are local repositories, which git clones only when told to.
    git_out(["-c", "protocol.file.allow=always", "clone", "-q", "--recurse-submodules", url,
             str(moved / FIXTURE_WZ)], work)
    got = git_out(["rev-parse", "HEAD"], moved / FIXTURE_WZ).strip()
    if got != commit:
        raise Refusal(f"the clone of the git source is at {got}, not its commit {commit}")
    return moved / "Cargo.toml"


def relocation(here: pathlib.Path, moved: pathlib.Path) -> int:
    """The verdict of the library built in one place and in another (`--run`): the same bytes, or
    the first offset they differ at."""
    a, b = here.read_bytes(), moved.read_bytes()
    finding = relocation_finding(a, b)
    if finding:
        print(f"  pinned-library FAIL: {here.name} built in another directory: {finding}", file=sys.stderr)
    print(f"  pinned-library: {here.name} built here and in another directory: {'FAIL' if finding else 'PASS'}")
    return 1 if finding else 0


def relocation_finding(a: bytes, b: bytes) -> str | None:
    """None when two builds of the library are the same bytes; else where they first differ."""
    if a == b:
        return None
    first = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
    return (f"{len(a)} and {len(b)} bytes, first differing at offset {first} "
            "(a path of the place it was built at reaches the library)")


def selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  pinned-library selftest FAIL: {name}", file=sys.stderr)

    expect("the committed fixture is what a pinning repository writes", lint_findings(FIXTURE) == [])
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp) / "f"
        copy_fixture(work)
        expect("a copy of the fixture is what a pinning repository writes", lint_findings(work) == [])
        (work / FIXTURE_WZ).symlink_to(ROOT, target_is_directory=True)
        expect("a fixture that carries wz is a finding of that alone",
               [f.split(":")[0] for f in lint_findings(work)] == [FIXTURE_WZ])
        (work / FIXTURE_WZ).unlink()
        member = work / FIXTURE_MEMBER
        (work / ".cargo" / "config.toml").write_text("[build]\n", encoding="utf-8")
        listed = (member / "Cargo.toml").read_text(encoding="utf-8").replace(
            f'wz-lock = ["abi/{capi_library_build.LOCK_AGGREGATE}"]', 'wz-lock = ["abi/peer", "abi/query"]')
        (member / "Cargo.toml").write_text(listed, encoding="utf-8")
        with open(member / "Cargo.toml", "a", encoding="utf-8") as manifest:
            manifest.write('\n[profile.release]\nlto = "fat"\n')
        (member / "build.rs").write_text('fn main() {\n    println!("cargo:rustc-link-arg=x");\n}\n', encoding="utf-8")
        (member / "src" / "lib.rs").write_text("#![no_std]\nextern crate abi;\n", encoding="utf-8")
        (work / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "stable"\n', encoding="utf-8")
        (work / "Cargo.toml").write_text('[workspace]\nmembers = ["library"]\nresolver = "2"\n', encoding="utf-8")
        found = lint_findings(work)
        expect("a lock feature that lists the ABI crate's features in place of its aggregate is a finding",
               '"abi/peer"' in listed
               and any(f.startswith(f"{FIXTURE_MEMBER}/Cargo.toml: wz-lock is not the one name") for f in found))
        expect("a workspace that does not exclude wz from its members is a finding",
               any(f.startswith("Cargo.toml: is not the workspace") for f in found))
        expect("a toolchain file that names another toolchain than wz's is a finding",
               any(f.startswith("rust-toolchain.toml: names stable") for f in found))
        expect("a configuration, a profile, another build script and another root are each a finding",
               any(f.startswith(".cargo/config.toml") for f in found)
               and any("a profile" in f for f in found) and any(f.startswith(f"{FIXTURE_MEMBER}/build.rs") for f in found)
               and any(f.startswith(f"{FIXTURE_MEMBER}/src/lib.rs") for f in found))
    expect("the submodules of a .gitmodules are read by path, and those the graph reads are kept",
           submodule_paths("submodule.vendor/a.path vendor/a\nsubmodule.vendor/a.url https://x\n"
                           "submodule.b.path vendor/b\n") == {"vendor/a": "vendor/a", "vendor/b": "b"}
           and needed_submodules(["vendor/a", "vendor/b", "vendor/ab"], ["vendor/a/rust/x", "crates/y"])
           == ["vendor/a"])
    expect("a build script's path outside its package is declared, and a declared path is named",
           outside_mismatch(["../../vendor/a"], ['x.join("../../vendor/a")', 'let s = "src";']) == ([], [])
           and outside_mismatch([], ['source("../../vendor/a")']) == (["../../vendor/a"], [])
           and outside_mismatch(["../../vendor/b"], ['source("../../vendor/a")'])
           == (["../../vendor/a"], ["../../vendor/b"]))
    expect("a declared directory outside a package keeps the submodule it lies in",
           needed_submodules(["vendor/a", "vendor/b"], ["crates/y", "vendor/a"]) == ["vendor/a"])
    expect("a .gitmodules is written for the submodules kept, each at its local URL",
           gitmodules_text([("s", "vendor/s", "file:///t/s.git")])
           == '[submodule "s"]\n\tpath = vendor/s\n\turl = file:///t/s.git\n' and gitmodules_text([]) == "")
    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp)
        src = top / "src"
        src.mkdir()
        git_out(["init", "-q"], src)
        (src / "a.txt").write_text("a\n", encoding="utf-8")
        (src / ".gitmodules").write_text('[submodule "s"]\n\tpath = s\n\turl = https://example.invalid/s\n',
                                         encoding="utf-8")
        git_out(["add", "a.txt", ".gitmodules"], src)
        git_out(["update-index", "--add", "--cacheinfo", f"{GITLINK},{'1' * 40},s"], src)
        git_out(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "c"],
                src, SNAPSHOT_ENV)
        head = git_out(["rev-parse", "HEAD"], src).strip()
        bare = top / "plain.git"
        commit = snapshot(src, head, bare, {}, None, top)
        expect("a snapshot without submodules keeps every file and drops each submodule and .gitmodules",
               git_out(["ls-tree", "--name-only", commit], bare).split() == ["a.txt"]
               and git_out(["rev-parse", "HEAD"], bare).strip() == commit)
        kept = top / "kept.git"
        commit = snapshot(src, head, kept, {"s": "2" * 40}, gitmodules_text([("s", "s", "file:///t/s.git")]), top)
        listed = git_out(["ls-tree", commit], kept)
        expect("a snapshot that keeps a submodule names the commit it is given and the .gitmodules written",
               f"{GITLINK} commit {'2' * 40}\ts" in listed and ".gitmodules" in listed
               and "file:///t/s.git" in git_out(["cat-file", "-p", f"{commit}:.gitmodules"], kept))
        try:
            snapshot(src, "3" * 40, top / "wrong.git", {}, None, top)
            expect("a checkout at another commit than its pin is refused", False)
        except Refusal as err:
            expect("a checkout at another commit than its pin is refused, naming both", "3" * 40 in str(err))
    expect("two builds of the same bytes are no finding, and the first offset they differ at is named",
           relocation_finding(b"abc", b"abc") is None
           and "first differing at offset 1" in (relocation_finding(b"abc", b"axc") or "")
           and "first differing at offset 2" in (relocation_finding(b"ab", b"abc") or ""))
    expect("every reading of a workspace is held to its lock, so a stale lock fails it and is not written",
           metadata_command(pathlib.Path("/w/Cargo.toml"), "--no-deps")
           == ["cargo", "metadata", "--format-version", "1", "--locked", "--no-deps", "--manifest-path",
               str(pathlib.Path("/w/Cargo.toml"))]
           and metadata_command(pathlib.Path("/w/Cargo.toml"))[4] == "--locked")
    expect("a manifest's library name is its [lib] table's",
           lib_name('[package]\nname = "a"\n[lib]\nname = "b"\n') == "b" and lib_name('[package]\nname = "a"\n') is None)
    expect("a root's code lines leave its comments out",
           code_lines("// x\n\nfn a() {}\n  // y\n") == ["fn a() {}"])
    same = {"exports": ["z_open"], "imports": ["malloc"], "needed": ["libc.so.6"],
            "text": {".text": (1000, 64, True), ".rodata": (500, 32, False), ".dynstr": (90, 1, False)}}

    def with_text(**sizes: int) -> dict:
        text = {name: (sizes.get(name[1:], size), aligned, code) for name, (size, aligned, code) in same["text"].items()}
        return {**same, "text": text}

    expect("two libraries alike up to their names' difference are no finding",
           compare_findings(same, with_text(text=1012, dynstr=93), 3) == []
           and compare_findings(same, same, 0) == [])
    # Red if the padding a shorter name leaves before an aligned item is a finding, if more than one
    # alignment of it is none, or if the names' difference lets code or a section of no alignment differ so.
    expect("a name's bytes move the padding of a section of data by less than its alignment, and no more",
           compare_findings(same, with_text(rodata=468, dynstr=89), 1) == []
           and [f.split(" (")[0] for f in compare_findings(same, with_text(rodata=464), 1)]
           == ["texts differ by -36 bytes of .rodata"]
           and all(len(compare_findings(same, with_text(**moved_to), 1)) == 1
                   for moved_to in ({"text": 968}, {"dynstr": 58})))
    expect("names of one length allow no byte, whatever the alignment",
           len(compare_findings(same, with_text(rodata=501), 0)) == 1)
    expect("a section one library alone holds is a finding",
           len(compare_findings(same, {**same, "text": {**same["text"], ".more": (40, 1, False)}}, 1)) == 1)
    expect("another export, import or text past the names' difference is a finding each",
           len(compare_findings(same, {**with_text(text=1100), "exports": ["z_open", "x"]}, 3)) == 2
           and "imports differ" in compare_findings(same, {**same, "imports": []}, 0)[0])
    listing = (f"0000 0010 t a[0123456789abcdef]::f\n0010 0020 T {WZ_LIBRARY}_x\n0030 0004 t a::f\n"
               "0040 0008 b a::STATE\n0050 t unsized\n0060 0001 t a::g::h0123456789abcdef\n")
    expect("a symbol is read without its hashes and the library's name, its copies summed, and no static of the RAM",
           symbol_bytes(listing) == {"a::f": 20, "LIBRARY_x": 32, "a::g": 1})
    expect("what moved is told largest first, a name one side lacks as 0, and what did not move is not told",
           moved({"a": 1, "b": 9, "c": 4}, {"a": 3, "c": 4, "d": 1}) == ["b 9 -> 0", "a 1 -> 3", "d 0 -> 1"])
    print(f"  pinned-library selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="The pinning repository's library proof (module doc).")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--lint", action="store_true")
    mode.add_argument("--run", nargs="+", metavar=("TARGET", "PRESET"))
    mode.add_argument("--run-git", nargs="+", metavar=("TARGET", "PRESET"))
    mode.add_argument("--compare", nargs=2, metavar=("WZ_LIBRARY", "PINNED_LIBRARY"), type=pathlib.Path)
    mode.add_argument("--selftest", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        if args.lint:
            findings = lint_findings(FIXTURE)
            for finding in findings:
                print(f"  pinned-library lint FAIL: {finding}", file=sys.stderr)
            print(f"  pinned-library lint: {'FAIL' if findings else 'PASS'}")
            return 1 if findings else 0
        if args.compare:
            return proved(*args.compare)
        chosen = args.run or args.run_git
        if len(chosen) < 2:
            raise Refusal("a run takes a target and one preset or more")
        target, presets = chosen[0], [pathlib.Path(p).resolve() for p in chosen[1:]]
        if lint_findings(FIXTURE):
            raise Refusal("the fixture does not pass --lint")
        wz_lib = build(ROOT / "Cargo.toml", WZ_CRATE, WZ_LIBRARY, target, presets)
        if args.run:
            with tempfile.TemporaryDirectory() as tmp:
                here = build(laid_out_fixture(pathlib.Path(tmp) / "here"), FIXTURE_CRATE, FIXTURE_LIBRARY, target,
                             presets)
                verdict = proved(wz_lib, here)
                moved = pinned_build(relocated_fixture(pathlib.Path(tmp) / "elsewhere"), FIXTURE_CRATE,
                                     FIXTURE_LIBRARY, target, presets)
                return max(verdict, relocation(here, moved))
        with tempfile.TemporaryDirectory() as tmp:
            manifest = git_fixture(pathlib.Path(tmp))
            return proved(wz_lib, pinned_build(manifest, FIXTURE_CRATE, FIXTURE_LIBRARY, target, presets))
    except (Refusal, capi_library_build.Refusal, wz_package.Refusal, subprocess.CalledProcessError,
            OSError) as err:
        print(f"  pinned-library REFUSED: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
