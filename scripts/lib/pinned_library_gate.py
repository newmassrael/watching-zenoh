#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""The proof that a repository which pins wz builds wz's pico C library under its own name by
reference alone (docs/design/capi-library-shipping.md section 5.6), on the fixture
`examples/pinned-library/`.

    pinned_library_gate.py --lint
    pinned_library_gate.py --run TARGET PRESET...
    pinned_library_gate.py --run-git TARGET PRESET...
    pinned_library_gate.py --compare WZ_LIBRARY PINNED_LIBRARY
    pinned_library_gate.py --selftest

`--lint` holds the fixture to what a pinning repository writes and nothing more: its files are
`FIXTURE_FILES` (a profile, a patch table, a cargo configuration or a linker script would be a second
definition of wz's, which drifts), its manifest names no profile, patch or flags, its build script is
the one call of `wz_cdylib_build::emit_pico_library` with its library's name, and its root is the
three items of `ROOT_ITEMS`.

`--run` builds, for `TARGET` and the presets, wz's own library (`wz-capi-pico-lib`) and the fixture's,
each by the command `capi_library_build.py` resolves, and compares the two (`--compare`): the same
exported names, the same imported names and libraries, and texts equal up to what the two library
names differ by (`NAME_TOLERANCE_BYTES` for each byte of that difference, set from the names a
library records: its file name, its SONAME or export directory, its symbols' file name). Each
library is held to `shipped_names.py` too. `--run-git` builds the fixture once more with its
dependencies on wz taken from a git source, this checkout's committed `HEAD` by a `file://` URL, in
a directory of its own, by the command the PINNED checkout's own `capi_library_build.py` prints, as
a pinning repository builds it, so the ship rule is seen to map a cargo git checkout as well. Exit 0 when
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
import elf_facts  # noqa: E402
import pico_windows_package as windows  # noqa: E402  (a DLL's exports, imports and sizes)
import shipped_names  # noqa: E402
import wz_package  # noqa: E402  (the strip a shipped Linux library is made with)

ROOT = pathlib.Path(__file__).resolve().parents[2]
CRATES = ROOT / "crates"
FIXTURE = ROOT / "examples" / "pinned-library"
FIXTURE_CRATE = "wz-example-pinned-library"
FIXTURE_LIBRARY = "pinned_pico"
WZ_CRATE = "wz-capi-pico-lib"
WZ_LIBRARY = "wz_capi_pico"
FIXTURE_FILES = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "build.rs", "src/lib.rs", "README.md")
ROOT_ITEMS = ('#![cfg_attr(panic = "abort", no_std)]', "extern crate abi;", '#[cfg(panic = "abort")]',
              "abi::c_library_runtime!();")
#: What a manifest of a pinning repository's library does not state: wz's definitions, by path.
MANIFEST_REFUSED = (("[profile", "a profile"), ("[patch", "a patch table"), ("rustflags", "flags"),
                    ("[target.", "a target table"))
#: The bytes the texts of the two libraries may differ by for each byte their names differ by.
NAME_TOLERANCE_BYTES = 4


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
                   if p.is_file() and "target" not in p.relative_to(directory).parts)
    findings = [f"{f}: a file a pinning repository does not write" for f in files if f not in FIXTURE_FILES]
    findings += [f"{f}: missing" for f in FIXTURE_FILES if f not in files]
    manifest = (directory / "Cargo.toml").read_text(encoding="utf-8") if (directory / "Cargo.toml").is_file() else ""
    for marker, what in MANIFEST_REFUSED:
        if any(line.strip().startswith(marker) for line in manifest.splitlines()
               if not line.strip().startswith("#")):
            findings.append(f"Cargo.toml: states {what}, which is wz's, named by path")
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
        findings.append("Cargo.toml: names no library ([lib] name)")
    if (directory / "build.rs").is_file():
        build = code_lines((directory / "build.rs").read_text(encoding="utf-8"))
        if build != ["fn main() {", f'wz_cdylib_build::emit_pico_library("{library}");', "}"]:
            findings.append(f"build.rs: is not the one call of wz_cdylib_build::emit_pico_library(\"{library}\")")
    if (directory / "src" / "lib.rs").is_file():
        root = [line for line in code_lines((directory / "src" / "lib.rs").read_text(encoding="utf-8"))
                if not line.startswith("//!")]
        if root != list(ROOT_ITEMS):
            findings.append("src/lib.rs: is not the three items of the library root")
    return findings


def elf_facts_of(data: bytes, nm: str) -> dict:
    """The exported and imported names, the needed libraries and the text of an ELF library."""
    with tempfile.NamedTemporaryFile(suffix=".so", delete=False) as tmp:
        tmp.write(data)
    try:
        def names(*flags: str) -> list[str]:
            out = subprocess.run([nm, "-D", *flags, tmp.name], capture_output=True, text=True, check=True).stdout
            return sorted(line.split()[-1] for line in out.splitlines() if line.split())
        size = subprocess.run(["size", tmp.name], capture_output=True, text=True, check=True).stdout
        return {"exports": names("--defined-only"), "imports": names("--undefined-only"),
                "needed": sorted(elf_facts.dynamic_facts(data).get("needed", [])),
                "text": int(size.splitlines()[1].split()[0])}
    finally:
        os.unlink(tmp.name)


def pe_facts_of(data: bytes) -> dict:
    """The exported and imported names and the text of a DLL, from its own tables."""
    return {"exports": sorted(windows.pe_exports(data)), "imports": sorted(windows.pe_imports(data)),
            "needed": [], "text": windows.pe_sizes(data)["text"]}


def compare_findings(wz: dict, pinned: dict, name_difference: int) -> list[str]:
    """What tells the pinning repository's library from wz's own (module doc)."""
    findings = []
    for key in ("exports", "imports", "needed"):
        if wz[key] != pinned[key]:
            only_wz = sorted(set(wz[key]) - set(pinned[key]))[:5]
            only_pinned = sorted(set(pinned[key]) - set(wz[key]))[:5]
            findings.append(f"{key} differ: wz's alone {only_wz}, the pinned library's alone {only_pinned}")
    allowed = NAME_TOLERANCE_BYTES * abs(name_difference)
    if abs(wz["text"] - pinned["text"]) > allowed:
        findings.append(f"texts differ by {pinned['text'] - wz['text']} bytes (wz {wz['text']}, pinned "
                        f"{pinned['text']}), more than the {allowed} the names' difference allows")
    return findings


def facts_of(path: pathlib.Path) -> dict:
    data = path.read_bytes()
    return pe_facts_of(data) if data[:2] == b"MZ" else elf_facts_of(data, "nm")


def built_library(manifest: pathlib.Path, target: str, library: str) -> pathlib.Path:
    """Where the resolved build leaves `library` in the workspace of `manifest`."""
    metadata = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps",
                                          "--manifest-path", str(manifest)], capture_output=True, text=True,
                                         check=True).stdout)
    out = pathlib.Path(metadata["target_directory"]) / target / capi_library_build.PROFILE
    return out / (f"{library}.dll" if "windows" in target else f"lib{library}.so")


def run_build(manifest: pathlib.Path, crate: str, library: str, target: str, cmd: list[str],
              env_lines: list[str]) -> pathlib.Path:
    """Run the resolved build `cmd` of `crate` with the limits and policies of `env_lines`; the file."""
    env = {**os.environ, **dict(line.split("=", 1) for line in env_lines)}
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
    metadata = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--manifest-path",
                                          str(manifest)], cwd=manifest.parent, capture_output=True, text=True,
                                         check=True).stdout)
    checkout = capi_library_build.wz_checkout(metadata)
    script = checkout / "scripts" / "lib" / pathlib.Path(capi_library_build.__file__).name
    pinned = [checkout / p.relative_to(ROOT) if p.is_relative_to(ROOT) else p for p in presets]
    kconfig = capi_library_build.wz_config.kconfiglib_module()
    if kconfig is None:
        raise Refusal("no Kconfig interpreter to hand the pinned checkout (scripts/provision-kconfiglib.sh)")
    env = {**os.environ, "PYTHONPATH": os.pathsep.join(
        [str(pathlib.Path(kconfig.__file__).parent), *filter(None, [os.environ.get("PYTHONPATH")])])}
    printed = subprocess.run([sys.executable, str(script), "--print", "--manifest-path", str(manifest),
                              "--crate", crate, "--target", target, *map(str, pinned)],
                             cwd=manifest.parent, capture_output=True, text=True, env=env)
    if printed.returncode != 0:
        raise Refusal(f"the pinned checkout's {script.name} refused the build: {printed.stderr.strip()[-600:]}")
    lines = printed.stdout.splitlines()
    if not lines:
        raise Refusal(f"the pinned checkout's {script.name} printed no build")
    return run_build(manifest, crate, library, target, shlex.split(lines[0]), lines[1:])


def shipped_findings(path: pathlib.Path, own: str) -> list[str]:
    """`shipped_names.py`'s findings of the library as it ships: an ELF library stripped as the
    Linux package strips it (`wz_package.strip_debug`), a DLL as it is."""
    if path.read_bytes()[:4] != b"\x7fELF":
        return shipped_names.path_findings(path, shipped_names.Rule(own=(own,)))
    with tempfile.TemporaryDirectory() as tmp:
        shipped = pathlib.Path(tmp) / path.name
        wz_package.strip_debug(path, shipped, None, wz_package.toolchain_objcopy(), strip_all=True)
        return shipped_names.path_findings(shipped, shipped_names.Rule(own=(own,)))


def proved(wz_lib: pathlib.Path, pinned_lib: pathlib.Path) -> int:
    findings = compare_findings(facts_of(wz_lib), facts_of(pinned_lib), len(WZ_LIBRARY) - len(FIXTURE_LIBRARY))
    for path, own in ((wz_lib, WZ_LIBRARY), (pinned_lib, FIXTURE_LIBRARY)):
        findings += shipped_findings(path, own)
    for finding in findings:
        print(f"  pinned-library FAIL: {finding}", file=sys.stderr)
    print(f"  pinned-library: {pinned_lib.name} against {wz_lib.name}: {'FAIL' if findings else 'PASS'}")
    return 1 if findings else 0


def git_fixture(work: pathlib.Path) -> pathlib.Path:
    """The fixture in `work` with its dependencies on wz taken from this checkout's committed `HEAD`
    by a git source; its manifest."""
    head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True,
                          check=True).stdout.strip()
    url = ROOT.resolve().as_uri()
    text = (FIXTURE / "Cargo.toml").read_text(encoding="utf-8")
    text = text.replace('path = "../../crates/wz-capi-pico"', f'git = "{url}", rev = "{head}"')
    text = text.replace('path = "../../crates/wz-cdylib-build"', f'git = "{url}", rev = "{head}"')
    if "../../crates" in text:
        raise Refusal("the fixture's manifest names wz by a path this proof does not rewrite")
    (work / "src").mkdir(parents=True)
    (work / "Cargo.toml").write_text(text, encoding="utf-8")
    # The repository's toolchain file too: every cargo and rustc run in it, the pinned checkout's
    # script's among them, is then wz's toolchain and not the machine's default.
    for name in ("build.rs", "src/lib.rs", "Cargo.lock", "rust-toolchain.toml"):
        shutil.copyfile(FIXTURE / name, work / name)
    # wz's packages now come from a git source, which the lock names: cargo writes their entries
    # again and keeps the version of every other package, so the build that follows is locked.
    subprocess.run(["cargo", "metadata", "--format-version", "1", "--manifest-path", str(work / "Cargo.toml")],
                   cwd=work, capture_output=True, text=True, check=True)
    return work / "Cargo.toml"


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
        shutil.copytree(FIXTURE, work, ignore=shutil.ignore_patterns("target"))
        (work / ".cargo").mkdir()
        (work / ".cargo" / "config.toml").write_text("[build]\n", encoding="utf-8")
        with open(work / "Cargo.toml", "a", encoding="utf-8") as manifest:
            manifest.write('\n[profile.release]\nlto = "fat"\n')
        (work / "build.rs").write_text('fn main() {\n    println!("cargo:rustc-link-arg=x");\n}\n', encoding="utf-8")
        (work / "src" / "lib.rs").write_text("#![no_std]\nextern crate abi;\n", encoding="utf-8")
        (work / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "stable"\n', encoding="utf-8")
        found = lint_findings(work)
        expect("a toolchain file that names another toolchain than wz's is a finding",
               any(f.startswith("rust-toolchain.toml: names stable") for f in found))
        expect("a configuration, a profile, another build script and another root are each a finding",
               any(f.startswith(".cargo/config.toml") for f in found)
               and any("a profile" in f for f in found) and any(f.startswith("build.rs") for f in found)
               and any(f.startswith("src/lib.rs") for f in found))
    expect("a manifest's library name is its [lib] table's",
           lib_name('[package]\nname = "a"\n[lib]\nname = "b"\n') == "b" and lib_name('[package]\nname = "a"\n') is None)
    expect("a root's code lines leave its comments out",
           code_lines("// x\n\nfn a() {}\n  // y\n") == ["fn a() {}"])
    same = {"exports": ["z_open"], "imports": ["malloc"], "needed": ["libc.so.6"], "text": 1000}
    expect("two libraries alike up to their names' difference are no finding",
           compare_findings(same, {**same, "text": 1012}, 3) == []
           and compare_findings(same, same, 0) == [])
    expect("another export, import or text past the names' difference is a finding each",
           len(compare_findings(same, {**same, "exports": ["z_open", "x"], "text": 1100}, 3)) == 2
           and "imports differ" in compare_findings(same, {**same, "imports": []}, 0)[0])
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
        wz_lib = build(CRATES / "Cargo.toml", WZ_CRATE, WZ_LIBRARY, target, presets)
        if args.run:
            return proved(wz_lib, build(FIXTURE / "Cargo.toml", FIXTURE_CRATE, FIXTURE_LIBRARY, target, presets))
        with tempfile.TemporaryDirectory() as tmp:
            manifest = git_fixture(pathlib.Path(tmp) / "pinned")
            return proved(wz_lib, pinned_build(manifest, FIXTURE_CRATE, FIXTURE_LIBRARY, target, presets))
    except (Refusal, capi_library_build.Refusal, wz_package.Refusal, subprocess.CalledProcessError,
            OSError) as err:
        print(f"  pinned-library REFUSED: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
