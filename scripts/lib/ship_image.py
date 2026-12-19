#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the release DLL of a tree, linked on a Linux host and printed as
a receipt of `scripts/size-verdict.sh` (its `ship` image).

## Why the DLL itself

The DLL of the pico C ABI is `wz_capi_pico`'s x64 DLL of the profile `host-peer-admin`. Its size was read on
a Windows host alone, days apart, so a landing that grew it was seen by none. The DLL is linked by the
toolchain's own linker with no library of Visual Studio (crates/.cargo/capi-nostd.toml), and
`pico_windows_package.py --dll-check-release` (Layer C1pd) already links it on a Linux host. So this
image is that link, the same code for the same target by the same compiler and linker, and no Linux
library stands in for it. It is the DLL less one thing: the C objects of Mbed TLS, which no C
compiler of a Linux host builds for Windows. They move with their own pin and not with wz's code,
and the Windows package job still reads the DLL whole.

## It runs in any tree

A verdict builds a base that may be older than this file, so the verdict's driver
(`size_image.py`) hands this file's text to the build and nothing here is imported from the
measured tree but its packager. The link is that tree's own `dll_check`, whatever its commands are there: this file replaces three functions
`dll_check` calls by name, `resolve_build` to give the build a profile kept outside the tree and to
say what it was, `library_features` to read and to narrow the capabilities it builds, and
`linked_findings` to keep the link it is handed, and empties the widths it names by
`SWITCH_ARM_ARCHES`, at which it links each switch arm of the profile too, so it links the profile
alone. `--selftest` holds this tree's `dll_check` to them.
What `dll_check` judges (names, imports) is Layer C1pd's and is not read here.

## What it prints

- `PSEC <name> <size> <flags>`: each section of the DLL, its bytes in memory and its
  characteristics in hex;
- `SYM <size> <kind> <name>`: each piece of code, constants or data of the linker's map, by the
  first name it holds. A map of another link (its `.text` is not the DLL's) names nothing, and the
  code is one line that says so: names attribute a move and never measure it;
- `CAP <feature>`: each capability the DLL was built with;
- `PROFILE <id> sha256 <digest>`: the profile file it was built from, for `--profile-file` alone (a
  registered profile's content is the tree's commit's);
- `FP rustc <line>`: `rustc -vV`. The linker and the standard library are that toolchain's, and no
  file of the host is linked, so two hosts of one compiler build one DLL.

## Modes

- `capabilities --profile ID`: print the `CAP` lines of the capabilities the tree's packager resolves
  the registered profile ID to, as `dll_check` resolves it, and build nothing; the size verdict's
  DLL of the capabilities two trees share is built of them (scripts/lib/size_image.py).
- `build (--profile ID | --profile-file PATH) [--only CAP,...]`: link the DLL of the registered
  profile ID, or of one kept outside the tree as its packager reads it (`profile_input.py`; how a run
  on another machine is given the file is in that module's docstring), and print it.
  `--only` builds it with those capabilities of the profile's alone, under the profile's limits and
  policies; one the profile does not have is refused.
- `--selftest`: the map reader, the narrowing and the hold on `dll_check` on synthetic input.
"""

from __future__ import annotations

import argparse
import ast
import importlib
import re
import subprocess
import sys
import tempfile
import types
from collections.abc import Callable
from pathlib import Path

#: The release's width: one DLL is judged, and the other width compiles the same bodies.
ARCH = "x64"
#: The functions of the packager `dll_check` calls by name and this file replaces.
TAKEN = ("library_features", "linked_findings", "resolve_build")
# What a tree's `dll_check` names the widths by at which it links each profile's switch arms too,
# each a link of its own; emptied here, as the image is the profile's own link alone. A tree whose
# check links no arm reads no such name, and the emptied one is read by none.
ARMS_AT = "SWITCH_ARM_ARCHES"
#: A line of lld-link's map: address, size, alignment, then the output section's name, or an input
#: section indented by 8, or a symbol indented by 16.
_MAP_LINE = re.compile(r"^([0-9a-fA-F]{8,16}) ([0-9a-fA-F]{8,16}) +\d+ ( {16}| {8}|)(\S.*)$")
#: The kind `nm` would give what each output section holds; a section not here holds no name's bytes.
_KINDS = {".text": "t", ".rdata": "r", ".data": "d", ".bss": "b"}


class Unbuilt(Exception):
    """A DLL that was not linked as asked."""


def map_symbols(text: str) -> tuple[dict[str, int], list[tuple[int, str, str]]]:
    """Of the map `text`, the bytes of each output section, and each input section of `_KINDS` as
    (its bytes, its kind, the first symbol in it, or its own name when it holds none)."""
    sections: dict[str, int] = {}
    pieces: list[tuple[int, str, str]] = []
    kind: str | None = None
    unnamed = False
    for line in text.splitlines():
        m = _MAP_LINE.match(line)
        if m is None:
            continue
        size, depth, what = int(m.group(2), 16), len(m.group(3)), m.group(4)
        if depth == 0:
            sections[what] = sections.get(what, 0) + size
            kind = _KINDS.get(what)
        elif kind is None:
            continue
        elif depth == 8:
            pieces.append((size, kind, what.rpartition(":")[2]))
            unnamed = True
        elif unnamed:
            pieces[-1] = (pieces[-1][0], kind, what)
            unnamed = False
    return sections, [p for p in pieces if p[0]]


def demangled(names: list[str]) -> list[str]:
    """`names` as `c++filt` reads them; as they are where it does not answer name for name."""
    try:
        got = subprocess.run(["c++filt"], input="".join(f"{n}\n" for n in names), capture_output=True,
                             text=True, check=True).stdout.splitlines()
    except (OSError, subprocess.CalledProcessError):
        return names
    return got if len(got) == len(names) else names


def symbol_lines(link_map: Path | None, code: int, readable: Callable[[list[str]], list[str]]) -> list[str]:
    """The `SYM` lines of a DLL whose `.text` is `code` bytes, from the map at `link_map`, its names as
    `readable` gives them (`demangled`)."""
    try:
        text = link_map.read_text(encoding="utf-8", errors="replace") if link_map else ""
    except OSError:
        text = ""
    sections, pieces = map_symbols(text)
    if not pieces or sections.get(".text") != code:
        return [f"SYM {code} t (the code whole: no map of this link)"]
    names = readable([name for _, _, name in pieces])
    return [f"SYM {size} {kind} {name}" for (size, kind, _), name in zip(pieces, names)]


def names_read(source: str, function: str) -> set[str]:
    """The names the body of the module-level `function` of the Python text `source` reads."""
    return {name.id for body in ast.parse(source).body
            if isinstance(body, ast.FunctionDef) and body.name == function
            for name in ast.walk(body) if isinstance(name, ast.Name) and isinstance(name.ctx, ast.Load)}


def link(package: types.ModuleType, library: types.ModuleType, named: tuple[str, str], only: list[str] | None,
         scratch: Path) -> tuple[Path, list[str], Path, dict | None]:
    """The DLL of the profile the packager's option and value `named` give, linked by
    `package.dll_check` (the packager of the tree measured, and `library` its `capi_library_build`):
    the DLL, the capabilities it has, the map of its link, which a tree that asks its linker for none
    writes in `scratch`, and what the packager records of a profile file."""
    profile = named[1]
    plans: list[dict] = []
    resolve = package.resolve_build

    def resolved(decl: dict, _option: str, _name: str) -> dict:
        plans.append(resolve(decl, *named))
        return plans[-1]

    linked: list[Path] = []
    built: list[list[str]] = []
    maps: list[Path] = []
    features_of = package.library_features

    def features(stated: list[str], table: dict[str, list[str]]) -> list[str]:
        got = features_of(stated, table)
        if only is not None:
            absent = sorted(set(only) - set(got))
            if absent:
                raise Unbuilt(f"{profile} does not have {', '.join(absent)}")
            got = [f for f in got if f in only]
        built.append(got)
        return got

    def findings(one: object, *_rest: object) -> list[str]:
        linked.append(one.dll)  # type: ignore[attr-defined]
        return []

    package.resolve_build = resolved  # type: ignore[attr-defined]
    package.library_features = features  # type: ignore[attr-defined]
    package.linked_findings = findings  # type: ignore[attr-defined]
    setattr(package, ARMS_AT, ())
    first = getattr(library, "first_link_args", None)
    if first is None:
        scratch.mkdir(parents=True, exist_ok=True)
        maps.append(scratch / "ship.map")
        package.DLL_CHECK_LINK_ARGS = (*package.DLL_CHECK_LINK_ARGS,  # type: ignore[attr-defined]
                                       "-C", f"link-arg=/lldmap:{maps[0]}", "-C", "link-arg=/demangle:no")
    else:
        def first_link(link_map: Path) -> tuple[str, ...]:
            maps.append(Path(link_map))
            return first(link_map)

        library.first_link_args = first_link  # type: ignore[attr-defined]
    package.dll_check([profile], [ARCH])
    if not len(linked) == len(built) == len(maps) == len(plans) == 1:
        raise Unbuilt(f"dll_check handed over {len(linked)} link(s) of {len(plans)} profile(s), {len(built)} "
                      f"feature list(s) and {len(maps)} map(s), not one of each")
    return linked[0], built[0], maps[0], plans[0].get("profile_file")


def resolved_capabilities(package: types.ModuleType, config: types.ModuleType, named: tuple[str, str]) -> list[str]:
    """The capabilities the packager `package` resolves the profile `named` to, over the tree's
    declaration and the pico manifest's features read by `config` (its `wz_config`), as its
    `dll_check` resolves a profile before it links one."""
    plan = package.resolve_build(config.load_decl(), *named)
    return list(package.library_features(plan["features"], config.manifest_features(config.MANIFESTS["pico"])))


def capabilities(named: tuple[str, str]) -> int:
    """`capabilities`, in the tree that is the working directory."""
    sys.path.insert(0, str(Path("scripts/lib").resolve()))
    package = importlib.import_module("pico_windows_package")
    config = importlib.import_module("wz_config")
    try:
        got = resolved_capabilities(package, config, named)
    except (package.Refusal, ValueError, OSError) as err:
        print(f"ship-image: {err}", file=sys.stderr)
        return 1
    for capability in got:
        print(f"CAP {capability}")
    return 0


def attributes_read(source: str, function: str) -> set[str]:
    """The attributes the body of the module-level `function` of the Python text `source` reads."""
    return {node.attr for body in ast.parse(source).body
            if isinstance(body, ast.FunctionDef) and body.name == function
            for node in ast.walk(body) if isinstance(node, ast.Attribute) and isinstance(node.ctx, ast.Load)}


def build(named: tuple[str, str], only: list[str] | None) -> int:
    """`build`, in the tree that is the working directory."""
    # The measured tree's modules, found from its root: this text may be another tree's.
    sys.path.insert(0, str(Path("scripts/lib").resolve()))
    package = importlib.import_module("pico_windows_package")
    library = importlib.import_module("capi_library_build")
    try:
        scratch = importlib.import_module("artifact_root").artifact("target/ship-image")
        dll, capabilities, link_map, file = link(package, library, named, only, scratch)
        sections = package.pe_sections(dll.read_bytes())
    except (Unbuilt, package.Refusal, OSError) as err:
        print(f"ship-image: {err}", file=sys.stderr)
        return 1
    for name, size, flags in sections:
        print(f"PSEC {name} {size} {flags:08x}")
    for line in symbol_lines(link_map, sum(size for name, size, _ in sections if name == ".text"), demangled):
        print(line)
    for capability in capabilities:
        print(f"CAP {capability}")
    if file is not None:
        print(f"PROFILE {Path(file['name']).stem} sha256 {file['sha256']}")
    said = subprocess.run(["rustc", "-vV"], cwd="crates", capture_output=True, text=True, check=True).stdout
    for line in said.splitlines():
        if line.strip():
            print(f"FP rustc {line.strip()}")
    return 0


# -- selftest ---------------------------------------------------------------------------------

_MAP = """Address  Size     Align Out     In      Symbol
00001000 00000140  4096 .text
00001000 00000100    16         a.o:(.text)
00001000 00000000     0                 _RNvCs9z_3foo3bar
00001010 00000000     0                 an_alias
00001100 00000040    16         a.o:(.text.cold)
00002000 00000020  4096 .rdata
00002000 00000020     8         b.o:(.rdata)
00002000 00000000     0                 TABLE
00003000 00000018  4096 .pdata
00003000 00000018     4         a.o:(.pdata)
00003000 00000000     0                 not_a_name
"""


def selftest() -> int:
    failures: list[str] = []

    def expect(what: str, ok: bool, got: object = "") -> None:
        if not ok:
            failures.append(f"{what}: {got!r}")

    sections, pieces = map_symbols(_MAP)
    expect("the map's output sections", sections == {".text": 0x140, ".rdata": 0x20, ".pdata": 0x18}, sections)
    expect("a piece is named by its first symbol, or by its section, and an unwind table by none",
           pieces == [(0x100, "t", "_RNvCs9z_3foo3bar"), (0x40, "t", "(.text.cold)"), (0x20, "r", "TABLE")], pieces)

    def packager(features: list[str], handed: int = 1) -> types.SimpleNamespace:
        def dll_check(profiles: list[str], arches: list[str]) -> int:
            plan = fake.resolve_build({}, "--profile", profiles[0])
            fake.asked = (plan["asked"], arches, fake.library_features(plan["features"], {}))
            if hasattr(fake.library, "first_link_args"):
                fake.library.first_link_args(Path("/t/x.map"))
            for _ in range(handed):
                fake.linked_findings(types.SimpleNamespace(dll=Path("/t/x.dll")), None, ())
            # A switch arm is a link of its own, of its own features and map, held to its headers
            # and not to `linked_findings`, as this tree's packager links one.
            for arch in arches:
                if arch in fake.SWITCH_ARM_ARCHES:
                    fake.library_features(plan["features"][:1], {})
                    if hasattr(fake.library, "first_link_args"):
                        fake.library.first_link_args(Path("/t/arm.map"))
            return 1

        def resolve_build(_decl: dict, option: str, name: str) -> dict:
            file = {"name": Path(name).name, "sha256": "d" * 64} if option == "--profile-file" else None
            return {"asked": (option, name), "features": features, "profile_file": file}

        fake = types.SimpleNamespace(dll_check=dll_check, resolve_build=resolve_build, library_features=lambda stated, _table: list(stated),
                                     linked_findings=None, DLL_CHECK_LINK_ARGS=("-C", "x"),
                                     SWITCH_ARM_ARCHES=(ARCH,),
                                     library=types.SimpleNamespace(first_link_args=lambda m: (str(m),)))
        return fake

    with tempfile.TemporaryDirectory() as tmp:
        scratch = Path(tmp) / "new"
        link_map = Path(tmp) / "x.map"
        link_map.write_text(_MAP)
        got = symbol_lines(link_map, 0x140, lambda names: [n.lower() for n in names])
        expect("the map of this link names the code, each name as it is made readable",
               got == ["SYM 256 t _rnvcs9z_3foo3bar", "SYM 64 t (.text.cold)", "SYM 32 r table"], got)
        for path, code in ((link_map, 0x150), (Path(tmp) / "absent", 0x140), (None, 0x140)):
            expect("no map, or another link's, names nothing and keeps the bytes",
                   symbol_lines(path, code, list) == [f"SYM {code} t (the code whole: no map of this link)"],
                   symbol_lines(path, code, list))

        whole = packager(["os-host", "peer", "query"])
        named = ("--profile", "p")
        expect("the whole profile is linked", link(whole, whole.library, named, None, scratch)
               == (Path("/t/x.dll"), ["os-host", "peer", "query"], Path("/t/x.map"), None))
        expect("... the profile asked for, at the release's width", whole.asked[:2] == (named, [ARCH]), whole.asked)
        outside = packager(["os-host"])
        kept = ("--profile-file", "/t/mine.conf")
        expect("a profile file is resolved by the packager's own option, and recorded as the packager does",
               link(outside, outside.library, kept, None, scratch)[3] == {"name": "mine.conf", "sha256": "d" * 64}
               and outside.asked[0] == kept, outside.asked)
        part = packager(["os-host", "peer", "query"])
        expect("--only narrows the capabilities the link is built with",
               link(part, part.library, named, ["query", "os-host"], scratch)[1] == ["os-host", "query"]
               and part.asked[2] == ["os-host", "query"], part.asked)
        old = packager(["os-host"])
        del old.library.first_link_args
        got = link(old, old.library, named, None, scratch)
        expect("a tree whose link writes no map is given one", got[2] == scratch / "ship.map" and scratch.is_dir()
               and f"link-arg=/lldmap:{scratch / 'ship.map'}" in old.DLL_CHECK_LINK_ARGS, old.DLL_CHECK_LINK_ARGS)
        for what, fake, only in (("a capability the profile does not have", packager(["os-host"]), ["peer"]),
                                 ("a check that links nothing", packager(["os-host"], 0), None),
                                 ("a check that links twice", packager(["os-host"], 2), None)):
            try:
                link(fake, fake.library, named, only, scratch)
                failures.append(f"{what} is not refused")
            except Unbuilt:
                pass

    expect("the names a function reads are its own, not another's nor the ones it only sets",
           names_read("def other():\n    linked_findings()\n\ndef dll_check():\n    found = library_features(1)\n",
                      "dll_check") == {"library_features"})
    # Read as text: the packager's own code makes links, and no link is this selftest's subject.
    read = names_read(Path(__file__).with_name("pico_windows_package.py").read_text(encoding="utf-8"), "dll_check")
    expect("this tree's dll_check calls by name what a link is taken by", read.issuperset(TAKEN), sorted(read))
    expect("this tree's dll_check reads by name the widths it links switch arms at", ARMS_AT in read, sorted(read))
    packaged = Path(__file__).with_name("pico_windows_package.py").read_text(encoding="utf-8")
    expect("this tree's dll_check resolves a profile from what capabilities reads",
           {"load_decl", "manifest_features", "MANIFESTS"} <= attributes_read(packaged, "dll_check")
           and {"resolve_build", "library_features"} <= read, sorted(attributes_read(packaged, "dll_check")))
    expect("the attributes a function reads are its own",
           attributes_read("def other():\n    a.b\n\ndef dll_check():\n    c.d = e.f\n", "dll_check") == {"f"})
    asked: list[object] = []
    resolver = types.SimpleNamespace(
        resolve_build=lambda decl, option, name: asked.append((decl, option, name)) or {"features": ["os-host", "peer"]},
        library_features=lambda stated, table: [f for f in stated if f in table])
    config = types.SimpleNamespace(load_decl=lambda: "decl", MANIFESTS={"pico": "m"},
                                   manifest_features=lambda manifest: {"peer": [manifest]})
    expect("a profile's capabilities are its packager's features over the pico manifest's",
           resolved_capabilities(resolver, config, ("--profile", "p")) == ["peer"]
           and asked == [("decl", "--profile", "p")], asked)

    for failure in failures:
        print(f"ship_image selftest: FAIL {failure}")
    print(f"ship_image selftest: {'FAIL' if failures else 'ok'} ({len(failures)} failure(s))")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    parser = argparse.ArgumentParser(prog="ship_image.py")
    sub = parser.add_subparsers(dest="mode", required=True)
    bld = sub.add_parser("build")
    which = bld.add_mutually_exclusive_group(required=True)
    which.add_argument("--profile")
    which.add_argument("--profile-file")
    bld.add_argument("--only", type=lambda words: words.split(","))
    cap = sub.add_parser("capabilities")
    cap.add_argument("--profile", required=True)
    args = parser.parse_args(argv)
    if args.mode == "capabilities":
        return capabilities(("--profile", args.profile))
    named = ("--profile", args.profile) if args.profile_file is None else ("--profile-file", args.profile_file)
    return build(named, args.only)


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
