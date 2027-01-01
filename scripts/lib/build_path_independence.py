#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a library built from one tree is the same bytes whichever
directory the checkout lies in (`--run`): the build depends on what the tree holds, not on where.

## Why

Cargo names a path package by its path relative to the workspace root when the package lies under
that root, and by its absolute path otherwise, and that name feeds the crate's `-C metadata`: the
disambiguator of every symbol of the crate and of every crate above it. A fat-LTO link orders its
modules by those names, so a packaged library's layout moved with the checkout's directory while the
workspace was rooted at `crates/` and SCE's runtime crates (`vendor/sce`) and the patched copies
(`third-party`) lay outside it: one tree measured 8 and 16 bytes apart in `.rodata` in two
worktrees, no symbol changed. The workspace is rooted at the checkout now, so every path package
lies under it. A remap (`build_normalization`) covers what a build writes of a path, a file name in
a panic location or a line table; it cannot cover a name cargo derives from a path, so only a build
in two places shows that nothing of the place reaches the bytes. This is that build.

## What it does

`--run [CASE ...]` copies the tree's tracked files, its submodules' too, to a directory beside the
checkout whose path is longer than the checkout's (`elsewhere`), builds each case in both as the
size gate builds it (`capability_cost_gate.build`: package form, the packaging rule mapping every
path the build writes) and compares the two libraries byte for byte. The copy is of the files as
they are, so a tree with uncommitted changes is compared with itself, not with its commit. The copy
reads git through a `.git` file naming this checkout's repository, so a build script that asks git
for the commit is answered as it is here. The cases are the three
images a landing is judged by (`IMAGES`) unless named. A difference is reported with its first
offset and the sections the bytes differ in. The copy and its products are removed afterwards.

`--check` asks the same of a library small enough for every run of the static lane (`SMALL`): a crate
over another, with a C file, written whole into two directories and built in each as a packaged
library is (the packaging rule's configuration, `build_normalization.ship_remap`; the one command,
`capi_library_build.cargo_command`, with an argument of the library's own that names a path of the
directory; the C by the flags `wz_cdylib_build::target_c_path_map_flags` gives), its debug information
kept. It holds more than the library's bytes: the name of every file cargo makes for the target and
the bytes of every Rust library (`place_findings`), since the objects in a library are named by
cargo's name of the unit, a Windows link copies those names into the symbols, and the DLL's identity
is a digest of the symbols.

Exit: 0 every library is the same bytes; 1 one differs; 2 a copy or a build failed, or usage.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import secrets
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Callable
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_normalization  # noqa: E402  (the packaging rule)
import capi_library_build  # noqa: E402  (the library's one build command)

HERE = Path(__file__).resolve().parents[2]

#: The images a landing is judged by (`scripts/size-verdict.sh`), by their cases.
IMAGES = ("pico-client-coop-nostd", "pico-default", "pico-api-coop-nostd")

#: Run in a tree: build the case named by argv[1] as the size gate builds it and print where the
#: library and the gate's products are.
BUILD_PROGRAM = """
import sys
sys.path.insert(0, 'scripts/lib')
import capability_cost_gate as g
env, prefixes = g.build_env()
case = next(c for c in g.CASES if c.id == sys.argv[1])
g.build(case, env, prefixes)
plan = g.case_build(case, env, prefixes=prefixes)
print('LIB', g.SHIPPED_TARGET / case.id / plan.lib.name)
print('PRODUCTS', g.TARGET)
"""


class Section(NamedTuple):
    name: str
    offset: int
    size: int


def elsewhere(here: Path, token: str) -> Path:
    """The directory the copy of `here` is made in: beside it, its name `here`'s with more after
    it, so its path differs from `here`'s in its spelling and in its length."""
    return here.parent / f"{here.name}-elsewhere-{token}"


def git_files(here: Path) -> list[str] | None:
    """The tracked files of `here` and of its submodules, or None when `here` is no git checkout."""
    done = subprocess.run(["git", "-C", str(here), "ls-files", "-z", "--recurse-submodules"],
                          capture_output=True, check=False)
    if done.returncode != 0:
        return None
    return [p for p in done.stdout.decode("utf-8", "surrogateescape").split("\0") if p]


def walked_files(here: Path) -> list[str]:
    """The files of `here` as a checkout without git holds them: every file but git's own, a
    build's output (a directory cargo marks with `CACHEDIR.TAG`, the checkout's `target`) and
    what a link to a directory reaches (a build cache)."""
    found: list[str] = []
    for current, dirs, files in os.walk(here):
        at = Path(current)
        dirs[:] = sorted(d for d in dirs
                         if d != ".git" and not (at / d).is_symlink()
                         and not (at / d / "CACHEDIR.TAG").exists()
                         and not (at == here and d == "target"))
        found += [(at / f).relative_to(here).as_posix() for f in sorted(files) if f != ".git"]
    return found


def copy_tree(here: Path, there: Path, files: list[str]) -> None:
    """`files` of `here` copied to `there`, a link as a link, each file's mode kept. A path that
    is a directory is a submodule git lists by its gitlink and not by its files (one nested in a
    submodule, which `--recurse-submodules` does not enter when it is not initialized): it is
    copied as it is checked out, its files or, uninitialized, an empty directory, so the copy
    builds from what the checkout holds."""
    for rel in files:
        src, dst = here / rel, there / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        if src.is_symlink():
            os.symlink(os.readlink(src), dst)
        elif src.is_file():
            shutil.copy2(src, dst)
        elif src.is_dir():
            dst.mkdir(exist_ok=True)
            copy_tree(src, dst, walked_files(src))
        else:
            raise OSError(f"{rel} is tracked but not in the checkout")


def git_dir(here: Path) -> str | None:
    done = subprocess.run(["git", "-C", str(here), "rev-parse", "--absolute-git-dir"],
                          capture_output=True, text=True, check=False)
    return done.stdout.strip() if done.returncode == 0 and done.stdout.strip() else None


def gitdir_file(gitdir: str) -> str:
    """The text of the `.git` file that makes a copy read the repository at `gitdir`."""
    return f"gitdir: {gitdir}\n"


def sections(readelf: str) -> list[Section]:
    """The sections `readelf -SW` lists, each with its file offset and size (a section that takes
    no file bytes, `NOBITS`, has none)."""
    out: list[Section] = []
    for line in readelf.splitlines():
        line = line.strip()
        if not line.startswith("[") or "]" not in line:
            continue
        fields = line.split("]", 1)[1].split()
        if len(fields) < 6 or fields[0] in ("Name", "NULL"):
            continue
        try:
            offset, size = int(fields[3], 16), int(fields[4], 16)
        except ValueError:
            continue
        out.append(Section(fields[0], offset, 0 if fields[1] == "NOBITS" else size))
    return out


def first_difference(a: bytes, b: bytes) -> int | None:
    """The first offset at which `a` and `b` differ (the shorter one's end when one is a prefix
    of the other), or None when they are the same bytes."""
    if a == b:
        return None
    for i, (x, y) in enumerate(zip(a, b)):
        if x != y:
            return i
    return min(len(a), len(b))


def differing_sections(a: bytes, b: bytes, listed: list[Section]) -> list[str]:
    """The sections of `listed` whose bytes differ between `a` and `b`, in file order."""
    return [s.name for s in sorted(listed, key=lambda s: s.offset)
            if s.size and a[s.offset:s.offset + s.size] != b[s.offset:s.offset + s.size]]


def build_in(tree: Path, case: str, env: dict[str, str]) -> tuple[Path, Path]:
    """Build `case` in `tree`; the library and the gate's products directory. A failure is a
    RuntimeError holding the end of what the build said."""
    done = subprocess.run([sys.executable, "-c", BUILD_PROGRAM, case], cwd=tree, env=env,
                          capture_output=True, text=True, check=False)
    said = dict(line.split(" ", 1) for line in done.stdout.splitlines()
                if line.startswith(("LIB ", "PRODUCTS ")))
    if done.returncode != 0 or "LIB" not in said or "PRODUCTS" not in said:
        tail = "\n".join((done.stdout + done.stderr).splitlines()[-20:])
        raise RuntimeError(f"building {case} in {tree} exited {done.returncode}:\n{tail}")
    return Path(said["LIB"]), Path(said["PRODUCTS"])


def listed_by_readelf(library: Path) -> str:
    """What `readelf -SW` says of `library`."""
    return subprocess.run(["readelf", "-SW", str(library)], capture_output=True, text=True,
                          check=False).stdout


def compare(case: str, a: Path, b: Path, listing: Callable[[Path], str]) -> tuple[bool, list[str]]:
    """Whether the libraries `a` and `b` are the same bytes, and the lines that say so; `listing` is
    what `readelf -SW` says of one (`listed_by_readelf`), asked only where they differ."""
    x, y = a.read_bytes(), b.read_bytes()
    where = first_difference(x, y)
    digest = hashlib.sha256(x).hexdigest()[:16]
    if where is None:
        return True, [f"  path-independence: same  {case}  {len(x)} bytes  sha256 {digest}"]
    listed = sections(listing(a))
    differ = differing_sections(x, y, listed) or ["none of the listed sections"]
    return False, [f"  path-independence: DIFFERS  {case}  {len(x)} and {len(y)} bytes, first at "
                   f"offset {where:#x}, in {', '.join(differ)}",
                   f"      here: {a}", f"      elsewhere: {b}"]


def build_envs(base: dict[str, str]) -> tuple[dict[str, str], dict[str, str]]:
    """The environments of the build here and of the build in the copy. Neither takes a compile
    cache (`RUSTC_WRAPPER`, ccache): a cache answers the copy's compile with what it kept from
    this checkout's whenever the two look alike to it, and the question is whether the compiler
    makes the same bytes. No git lock is taken, so the copy never writes this checkout's index.
    The copy's products stay in the copy (no `WZ_ARTIFACT_ROOT`), so its build cannot overwrite
    the library it is compared with."""
    here = {**base, "GIT_OPTIONAL_LOCKS": "0", "RUSTC_WRAPPER": "", "CARGO_BUILD_RUSTC_WRAPPER": "",
            "CCACHE_DISABLE": "1"}
    there = {k: v for k, v in here.items() if k != "WZ_ARTIFACT_ROOT"}
    return here, there


#: The library `--check` builds: each file's text by its path, `@CHECKOUT@` standing for this checkout, whose
#: build-script crate the small one uses as a library of wz does. The names of the panic's file and
#: of the C file are what the packaging rule has to take the directory from.
SMALL = {
    "Cargo.toml": """[workspace]
members = ["part"]

[package]
name = "whole"
version = "0.0.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
part = { path = "part" }

[build-dependencies]
wz-cdylib-build = { path = '@CHECKOUT@/crates/wz-cdylib-build' }

[profile.release]
debug = 2
""",
    "build.rs": """use std::process::Command;

fn run(command: &mut Command) {
    assert!(command.status().expect("the tool runs").success());
}

fn main() {
    println!("cargo:rerun-if-changed=csrc/small.c");
    println!("cargo:rerun-if-env-changed=CARGO_ENCODED_RUSTFLAGS");
    let out = std::env::var("OUT_DIR").expect("set by cargo");
    let object = format!("{out}/small.o");
    run(Command::new("cc")
        .args(["-g", "-fPIC", "-c", "csrc/small.c", "-o", &object])
        .args(wz_cdylib_build::target_c_path_map_flags(&[])));
    run(Command::new("ar").args(["rcsD", &format!("{out}/libsmall.a"), &object]));
    println!("cargo:rustc-link-search=native={out}");
    println!("cargo:rustc-link-lib=static=small");
}
""",
    "csrc/small.c": "unsigned small_c(unsigned x) { return x + 1u; }\n",
    "src/lib.rs": """extern "C" {
    fn small_c(x: u32) -> u32;
}

#[no_mangle]
pub extern "C" fn small(x: u32) -> u32 {
    unsafe { small_c(part::halved(x)) }
}
""",
    "part/Cargo.toml": """[package]
name = "part"
version = "0.0.0"
edition = "2021"
""",
    "part/src/lib.rs": """#[inline(never)]
pub fn halved(x: u32) -> u32 {
    assert!(x % 2 == 0, "{x} is odd");
    x / 2
}
""",
}
#: The files whose bytes `--check` compares: the Rust library an archive, the metadata and the DLL's like.
#: Of any other file cargo makes (a unit's fingerprint, its dep-info) the name alone, since what is in
#: it is cargo's own note of the directory.
COMPARED = (".rlib", ".rmeta", ".so")


def small_build(place: Path, env: dict[str, str]) -> tuple[dict[str, bytes | None], list[set[str]]]:
    """`SMALL` written into `place` and built there by the packaging rule: each file cargo made for the
    target, by its path in the target directory, with its bytes for the ones `COMPARED` names; and the
    crates cargo compiled in a second build of the same rule and in a third of a rule one map shorter
    (`compiled`), which cargo's names no longer tell apart. A command that fails is a RuntimeError
    holding the end of what it said."""
    def ran(command: list[str]) -> str:
        done = subprocess.run(command, cwd=place, env=env, capture_output=True, text=True, check=False)
        if done.returncode != 0:
            tail = "\n".join((done.stdout + done.stderr).splitlines()[-20:])
            raise RuntimeError(f"{' '.join(command[:2])} in {place} exited {done.returncode}:\n{tail}")
        return done.stdout

    for rel, text in {**SMALL, "rust-toolchain.toml": (HERE / "rust-toolchain.toml").read_text(encoding="utf-8")}.items():
        (place / rel).parent.mkdir(parents=True, exist_ok=True)
        (place / rel).write_text(text.replace("@CHECKOUT@", str(HERE)), encoding="utf-8")
    manifest, target_dir = place / "Cargo.toml", place / "target"
    host = next(line.split(": ", 1)[1] for line in ran(["rustc", "-vV"]).splitlines() if line.startswith("host: "))
    ran(["cargo", "generate-lockfile", "--offline"])
    config, maps, _ = build_normalization.ship_remap(manifest, "whole", host, place / "rule", env, target_dir)

    def built(by: Path) -> set[str]:
        return compiled(ran(capi_library_build.cargo_command(
            manifest, "whole", host, [by], [], profile="release", tool="rustc", target_dir=target_dir,
            message_format="json", rustc_args=("-C", f"link-arg=-Wl,-Map,{place / 'whole.map'}"))))

    if not built(config) >= {"part", "whole"}:
        raise RuntimeError(f"cargo compiled no library in {place}")
    made = {path.relative_to(target_dir).as_posix(): path.read_bytes() if path.suffix in COMPARED else None
            for path in sorted((target_dir / host).rglob("*")) if path.is_file()}
    return made, [built(config), built(build_normalization.write_ship_config(maps[:-1], place / "rule", host))]


def compiled(report: str) -> set[str]:
    """The library targets cargo's JSON `report` says it compiled, not answered from what it kept."""
    messages = [json.loads(line) for line in report.splitlines() if line.startswith("{")]
    return {message["target"]["name"] for message in messages
            if message.get("reason") == "compiler-artifact" and not message["fresh"]
            and "custom-build" not in message["target"]["kind"]}


def place_findings(a: dict[str, bytes | None], b: dict[str, bytes | None]) -> list[str]:
    """What the files `small_build` made in one directory (`a`) and in another (`b`) hold apart: a file of
    a name the other has not, and a file whose bytes differ."""
    found = [f"{name}: made in {'one' if name in a else 'the other'} place only" for name in sorted(a.keys() ^ b.keys())]
    for name in sorted(a.keys() & b.keys()):
        x, y = a[name] or b"", b[name] or b""
        at = first_difference(x, y)
        if at is not None:
            found.append(f"{name}: {len(x)} and {len(y)} bytes, first apart at offset {at:#x}")
    return found


def check() -> int:
    """`--check`: 0 where the small library is the same files built in two directories and cargo compiles
    it again for another rule and only then, 1 where not, 2 where a build failed."""
    env, _ = build_envs({k: v for k, v in os.environ.items()
                         if k not in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_TARGET_DIR", "WZ_ARTIFACT_ROOT")})
    with tempfile.TemporaryDirectory() as tmp:
        try:
            (one, again), (other, _) = (small_build(Path(tmp).resolve() / place, env)
                                        for place in ("one", "another-place"))
        except (RuntimeError, OSError) as e:
            print(f"path-independence: FAIL -- {e}", file=sys.stderr)
            return 2
    held = sum(1 for data in one.values() if data is not None)
    found = place_findings(one, other)
    for line in found[:20]:
        print(f"  path-independence: DIFFERS  {line}", file=sys.stderr)
    if found or not held:
        print(f"path-independence: FAIL -- {len(found)} of the small library's files depend on the directory it "
              f"is built in ({held} held to their bytes)", file=sys.stderr)
        return 1
    if again != [set(), {"part", "whole"}]:
        print(f"path-independence: FAIL -- cargo compiled {again[0] or 'nothing'} for the rule it had built by and "
              f"{again[1] or 'nothing'} for another, so a library kept from another rule is taken", file=sys.stderr)
        return 1
    print(f"  path-independence: a library with C is the same {len(one)} files built in two places, "
          f"{held} of them held to their bytes")
    return 0


def run(cases: list[str], parent: Path | None, keep: bool) -> int:
    files = git_files(HERE)
    files = walked_files(HERE) if files is None else files
    there = elsewhere(HERE if parent is None else parent / HERE.name, secrets.token_hex(4))
    env_here, env_there = build_envs(dict(os.environ))
    same = True
    try:
        try:
            there.mkdir(parents=True)
            copy_tree(HERE, there, files)
            gitdir = git_dir(HERE)
            if gitdir is not None:
                (there / ".git").write_text(gitdir_file(gitdir), encoding="utf-8")
        except OSError as e:
            print(f"path-independence: FAIL -- the copy to {there} could not be made: {e}", file=sys.stderr)
            return 2
        print(f"  path-independence: {len(files)} file(s) copied from {HERE} to {there}")
        try:
            # The machine's kconfiglib serves every checkout of it, the copy's too.
            subprocess.run(["bash", "scripts/provision-kconfiglib.sh"], cwd=HERE, env=env_here,
                           check=True, stdout=subprocess.DEVNULL)
        except (subprocess.CalledProcessError, OSError) as e:
            print(f"path-independence: FAIL -- kconfiglib could not be provisioned: {e}", file=sys.stderr)
            return 2
        for case in cases:
            try:
                here_lib, _ = build_in(HERE, case, env_here)
                there_lib, there_products = build_in(there, case, env_there)
            except (RuntimeError, OSError) as e:
                print(f"path-independence: FAIL -- {e}", file=sys.stderr)
                return 2
            if here_lib.resolve() == there_lib.resolve() \
                    or not there_products.resolve().is_relative_to(there.resolve()):
                print(f"path-independence: FAIL -- the copy's build of {case} left its products at "
                      f"{there_products}, outside the copy, so the two libraries are not two builds",
                      file=sys.stderr)
                return 2
            ok, lines = compare(case, here_lib, there_lib, listed_by_readelf)
            same &= ok
            for line in lines:
                print(line)
    finally:
        if not keep:
            shutil.rmtree(there, ignore_errors=True)
    if same:
        print(f"  path-independence: {len(cases)} librar(y/ies) the same bytes built in two places")
        return 0
    print("  path-independence: a library depends on the directory it was built in. Find what of "
          "the path reaches it: a path package outside the workspace root, an env! of a path, a "
          "path a build script writes into its output.")
    return 1


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool, detail: object = "") -> None:
        if not ok:
            failures.append(f"{what} {detail}")

    here = Path("/w/wz")
    there = elsewhere(here, "0a1b")
    # Red if the copy lands inside the checkout, at the same path, or at a path of the same length.
    expect("the copy is beside the checkout, under another and longer path",
           there.parent == here.parent and there != here and len(str(there)) > len(str(here))
           and not there.is_relative_to(here), there)
    expect("a copy reads the checkout's repository", gitdir_file("/w/.git/worktrees/x")
           == "gitdir: /w/.git/worktrees/x\n")
    expect("the same bytes have no difference", first_difference(b"abc", b"abc") is None)
    expect("bytes differ where they first differ", first_difference(b"abcd", b"abXd") == 2)
    expect("a prefix differs where it ends", first_difference(b"ab", b"abc") == 2)
    readelf = (
        "  [Nr] Name              Type            Address          Off    Size   ES Flg Lk Inf Al\n"
        "  [ 0]                   NULL            0000000000000000 000000 000000 00      0   0  0\n"
        "  [ 1] .text             PROGBITS        0000000000001000 000010 000004 00  AX  0   0 16\n"
        "  [ 2] .rodata           PROGBITS        0000000000002000 000014 000004 00   A  0   0  8\n"
        "  [ 3] .bss              NOBITS          0000000000003000 000018 000100 00  WA  0   0  8\n")
    listed = sections(readelf)
    # Red if the NULL row or the header is read as a section, or a NOBITS section claims file bytes.
    expect("readelf's sections are read with their offsets and file sizes",
           listed == [Section(".text", 0x10, 4), Section(".rodata", 0x14, 4), Section(".bss", 0x18, 0)],
           listed)
    a = bytes(range(0x18))
    b = a[:0x15] + b"\xff" + a[0x16:]
    expect("a difference is named by the section it falls in, and only by it",
           differing_sections(a, b, listed) == [".rodata"], differing_sections(a, b, listed))
    expect("the same bytes differ in no section", differing_sections(a, a, listed) == [])
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "tree"
        for rel in ("src/a.rs", "target/debug/x", "crates/c/target/CACHEDIR.TAG", "crates/c/target/o",
                    "crates/c/src/lib.rs", ".git/HEAD", "vendor/s/.git", "vendor/s/lib.rs"):
            (root / rel).parent.mkdir(parents=True, exist_ok=True)
            (root / rel).write_text(rel, encoding="utf-8")
        (root / "cache").mkdir()
        (root / "cache" / "big").write_text("x", encoding="utf-8")
        (root / "crates" / "linked").symlink_to(root / "cache")
        (root / "src" / "l.rs").symlink_to("a.rs")
        walked = walked_files(root)
        # Red if a build's output, git's own files or a linked cache is copied, or a source left.
        expect("a checkout without git is copied without its build output, git's files or a linked cache",
               walked == ["cache/big", "crates/c/src/lib.rs", "src/a.rs", "src/l.rs", "vendor/s/lib.rs"],
               walked)
        copy = Path(tmp) / "copy"
        copy_tree(root, copy, ["src/a.rs", "src/l.rs", "crates/c/src/lib.rs"])
        expect("a file is copied with its bytes and a link as a link",
               (copy / "src" / "a.rs").read_text(encoding="utf-8") == "src/a.rs"
               and (copy / "src" / "l.rs").is_symlink() and os.readlink(copy / "src" / "l.rs") == "a.rs"
               and (copy / "crates" / "c" / "src" / "lib.rs").is_file())
        here_env, there_env = build_envs({"WZ_ARTIFACT_ROOT": "/a", "RUSTC_WRAPPER": "sccache", "P": "1"})
        # Red if the copy's products go where this checkout's go, or a cache answers either build.
        expect("the copy keeps its products, and neither build takes a cache",
               there_env.get("WZ_ARTIFACT_ROOT") is None and here_env["WZ_ARTIFACT_ROOT"] == "/a"
               and here_env["RUSTC_WRAPPER"] == there_env["RUSTC_WRAPPER"] == ""
               and there_env["P"] == "1" and there_env["GIT_OPTIONAL_LOCKS"] == "0", (here_env, there_env))
        (root / "vendor" / "s" / "nested").mkdir()
        (root / "vendor" / "s" / "deep" / "src").mkdir(parents=True)
        (root / "vendor" / "s" / "deep" / ".git").write_text("gitdir: x\n", encoding="utf-8")
        (root / "vendor" / "s" / "deep" / "src" / "k.c").write_text("k", encoding="utf-8")
        linked = Path(tmp) / "copy-links"
        copy_tree(root, linked, ["vendor/s/lib.rs", "vendor/s/nested", "vendor/s/deep"])
        # Red if a gitlink is refused as a missing file, or copied otherwise than it is checked out.
        expect("a gitlink is copied as it is checked out: empty when uninitialized, its files else",
               (linked / "vendor" / "s" / "nested").is_dir()
               and not any((linked / "vendor" / "s" / "nested").iterdir())
               and (linked / "vendor" / "s" / "deep" / "src" / "k.c").read_text(encoding="utf-8") == "k"
               and not (linked / "vendor" / "s" / "deep" / ".git").exists()
               and (linked / "vendor" / "s" / "lib.rs").is_file())
        try:
            copy_tree(root, Path(tmp) / "copy2", ["src/gone.rs"])
            expect("a tracked file missing from the checkout is refused", False)
        except OSError as e:
            expect("a tracked file missing from the checkout is refused, by name", "src/gone.rs" in str(e), e)
        one, two = Path(tmp) / "one.so", Path(tmp) / "two.so"
        one.write_bytes(b"same")
        two.write_bytes(b"same")
        ok, lines = compare("c", one, two, lambda _: readelf)
        expect("two libraries of the same bytes are the same", ok and "same  c  4 bytes" in lines[0], lines)
        one.write_bytes(a)
        two.write_bytes(b)
        ok, lines = compare("c", one, two, lambda _: readelf)
        said = "\n".join(json.dumps({"reason": "compiler-artifact", "fresh": fresh,
                                     "target": {"name": name, "kind": [kind]}})
                         for name, kind, fresh in (("part", "lib", False), ("whole", "cdylib", True),
                                                   ("build-script-build", "custom-build", False)))
        # Red if a crate cargo kept is read as one it compiled, or a build script as a library.
        expect("the crates a build compiled are the ones cargo did not answer from what it kept",
               compiled(f'   Compiling part\n{said}\n{{"reason": "build-finished"}}') == {"part"})
        # Red if `--check` passes over a file only one build made, or over bytes of a file of one name.
        built = {"r/deps/libp-1.rlib": b"ab", "r/deps/p-1.d": None}
        expect("the small library's builds of the same files are the same",
               place_findings(built, dict(built)) == [])
        expect("a file made in one place only is a finding on each side, and so are other bytes",
               place_findings(built, {"r/deps/libp-2.rlib": b"ab", "r/deps/p-1.d": None})
               == ["r/deps/libp-1.rlib: made in one place only", "r/deps/libp-2.rlib: made in the other place only"]
               and place_findings(built, {**built, "r/deps/libp-1.rlib": b"aX"})
               == ["r/deps/libp-1.rlib: 2 and 2 bytes, first apart at offset 0x1"])
        # Red if a difference passes, or is reported without where it is.
        expect("two libraries that differ differ, from their first offset and in the section it is in",
               not ok and "DIFFERS  c  24 and 24 bytes, first at offset 0x15, in .rodata" in lines[0], lines)
    for line in failures:
        print(f"  path-independence selftest FAIL: {line}")
    if failures:
        return 1
    print("  path-independence selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["--check"]:
        return check()
    parser = argparse.ArgumentParser(prog="build_path_independence.py")
    parser.add_argument("--run", action="store_true", required=True,
                        help="build each case here and in a copy elsewhere and compare the libraries")
    parser.add_argument("--dir", type=Path, default=None,
                        help="the directory the copy is made in (default: beside the checkout)")
    parser.add_argument("--keep", action="store_true", help="keep the copy and its products")
    parser.add_argument("cases", nargs="*", default=list(IMAGES))
    args = parser.parse_args(argv)
    return run(args.cases or list(IMAGES), args.dir, args.keep)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
