#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the names the C of the pico library's Windows DLL calls and defines.

The DLL links Mbed TLS and the channel's C side (`crates/wz-tls-mbedtls`), compiled by MSVC, with no C
runtime of Visual Studio's: what that compiler calls by itself (`_allshl` for a 64-bit shift of an x86
program) `crates/wz-msvc-runtime` defines. A Linux host cannot compile that C, so a check there cannot
see a call of a name nothing defines, and the DLL first fails to link on Windows. `TABLE` holds what a
Windows host read of the objects, for each width, by their symbols:

    asks       each name an object calls that none of them defines and no import library of the crate has
    defines    each name an object defines that the Rust of the crate declares

and the state it was read of: the MSVC toolset and a digest of the C, its headers, its configuration and
the build script (`inputs_digest`), comments and spacing apart. A table of another state is refused with
the command that reads it again (`COMMAND`), so the C cannot change and its names not be read.

    pico_windows_c_names.py --read OUT    compile the C for each width on this Windows host with every
                                          feature its build script reads, and write the table to OUT
    pico_windows_c_names.py --check       the table is of this tree, and each name it asks is a label of
                                          crates/wz-msvc-runtime or an import the build script declares
    pico_windows_c_names.py --selftest

A Linux link of the DLL (`pico_windows_package.py --dll-check-release`) has `stand_in` in the place of the
C: an object with the names the Rust declares and no code, so the linker refuses every other name nothing
defines. Exit 0, 1 on a finding, 2 on a refusal.
"""

from __future__ import annotations

import hashlib
import json
import pathlib
import re
import subprocess
import sys
import tempfile
from collections.abc import Iterator, Mapping

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
TABLE = ROOT / "deploy" / "pico_windows_c_names.json"
SCHEMA = "wz-pico-windows-c-names/1"
CRATE = "wz-tls-mbedtls"
CRATE_DIR = ROOT / "crates" / CRATE
#: The command that reads the table on a Windows machine and brings it back.
COMMAND = ('WZ_BUILD_SOURCE="$(python3 scripts/lib/pico_windows_package.py --source)" '
           "bx --command pico-windows-c-names")
#: The widths of the DLL: the Rust target and a COFF object's machine.
WIDTHS = {
    "x64": ("x86_64-pc-windows-msvc", 0x8664),
    "x86": ("i686-pc-windows-msvc", 0x014C),
}
#: The source of the C runtime the DLL links in Visual Studio's place, each of its names an assembly label there.
RUNTIME_LABELS = ROOT / "crates" / "wz-msvc-runtime" / "src" / "symbols.rs"
#: The trees whose C the crate compiles, and the parts of them no object of the library is made of.
C_TREES = ("vendor/mbedtls", "vendor/tf-psa-crypto")
NOT_COMPILED = frozenset({"tests", "programs", "docs", "doxygen", "scripts", "configs", "zephyr", "framework"})
ARCHIVE = b"!<arch>\n"
#: A COFF symbol's storage classes: external, static, and weak external.
EXTERNAL, STATIC, WEAK = 2, 3, 105
#: The section of a COFF symbol that is a value and no place.
ABSOLUTE = -1
#: The symbol an object states its features by: that it has no exception handler `/SAFESEH` would ask a table for, and
#: that it is made for Control Flow Guard.
FEATURES = ("@feat.00", 0x1 | 0x800, ABSOLUTE, STATIC)


class Refusal(Exception):
    """Nothing can be read, or what was read is no table."""


# -- the state a table is of ---------------------------------------------------------------------------------


def words_of(text: str) -> str:
    """`text`, a C or a Rust source, without its comments and with each run of white space one space."""
    token = r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\\n])*\'|//[^\n]*|/\*.*?\*/'
    bare = re.sub(token, lambda found: " " if found[0].startswith("/") else found[0], text, flags=re.DOTALL)
    return " ".join(bare.split())


def input_files(root: pathlib.Path) -> list[pathlib.Path]:
    """What the objects of the library are made of in the tree `root`, sorted: the build script, the
    channel's C and configuration, and the C, the headers and the CMake files of `C_TREES`."""
    crate = root / "crates" / CRATE
    found = [crate / "build.rs", *(path for part in ("csrc", "config") for path in (crate / part).rglob("*"))]
    for tree in C_TREES:
        at = root / tree
        if not (at / "CMakeLists.txt").is_file():
            raise Refusal(f"{tree} is empty: run `git submodule update --init {' '.join(C_TREES)}`")
        found += [path for part in at.iterdir() if part.is_dir() and part.name not in NOT_COMPILED
                  for path in part.rglob("*") if path.suffix in (".c", ".h") or path.name == "CMakeLists.txt"]
        found.append(at / "CMakeLists.txt")
    return sorted(path for path in found if path.is_file())


def inputs_digest(root: pathlib.Path = ROOT) -> str:
    """The digest of `input_files` by place and words."""
    digest = hashlib.sha256()
    for path in input_files(root):
        said = words_of(path.read_text(encoding="utf-8", errors="surrogateescape"))
        for part in (path.relative_to(root).as_posix(), said):
            digest.update(hashlib.sha256(part.encode("utf-8", "surrogateescape")).digest())
    return digest.hexdigest()


# -- the objects' symbols ------------------------------------------------------------------------------------


def archive_members(archive: bytes) -> Iterator[bytes]:
    """The data of each object and each import entry of a COFF archive; its index and its long names left out."""
    if not archive.startswith(ARCHIVE):
        raise Refusal("not a static library: it has no archive signature")
    at = len(ARCHIVE)
    while at + 60 <= len(archive):
        header = archive[at:at + 60]
        if header[58:60] != b"`\n":
            raise Refusal("not a static library: a member's header is malformed")
        size = int(header[48:58].decode("ascii", "replace").strip() or "0")
        data = archive[at + 60:at + 60 + size]
        if len(data) < size:
            raise Refusal("not a static library: a member runs past the file")
        if header[:16].rstrip() not in (b"/", b"//"):
            yield data
        at += 60 + size + size % 2


def object_symbols(data: bytes, machine: int) -> tuple[set[str], set[str]]:
    """The names a member of a library for `machine` defines and those it leaves to another: a COFF object's, a
    big one's (`/bigobj`) and an import entry's, which defines the function and its address (`__imp_`)."""
    def number(at: int, size: int, signed: bool = False) -> int:
        return int.from_bytes(data[at:at + size], "little", signed=signed)

    big = data[:4] == b"\0\0\xff\xff"
    made_for = number(6 if big else 0, 2)
    if made_for != machine:
        raise Refusal(f"a member is for machine {made_for:#06x}, not {machine:#06x}")
    if big and number(4, 2) == 0:
        name = data[20:data.index(b"\0", 20)].decode("ascii")
        return {name, f"__imp_{name}"}, set()
    if big and number(4, 2) < 2:
        raise Refusal("a member holds the compiler's own form and no symbols (/GL)")
    table, count = (number(48, 4), number(52, 4)) if big else (number(8, 4), number(12, 4))
    entry, wide = (20, 4) if big else (18, 2)
    strings = table + count * entry
    defined: set[str] = set()
    asked: set[str] = set()
    index = 0
    while index < count:
        at = table + index * entry
        section, kind = number(at + 12, wide, signed=True), number(at + entry - 2, 1)
        if kind in (EXTERNAL, WEAK):
            if number(at, 4) == 0:
                start = strings + number(at + 4, 4)
                name = data[start:data.index(b"\0", start)].decode("utf-8")
            else:
                name = data[at:at + 8].rstrip(b"\0").decode("utf-8")
            # An external symbol of no section and no size is a call of another object's; one of a size is common.
            (asked if kind == EXTERNAL and section == 0 and number(at + 8, 4) == 0 else defined).add(name)
        index += 1 + number(at + entry - 1, 1)
    return defined, asked


def library_names(archives: list[bytes], machine: int) -> tuple[set[str], set[str]]:
    """What the members of `archives` define, and what they ask that none of them defines."""
    defined: set[str] = set()
    asked: set[str] = set()
    for archive in archives:
        for member in archive_members(archive):
            here, there = object_symbols(member, machine)
            defined |= here
            asked |= there
    return defined, asked - defined


def c_name(symbol: str, width: str) -> str:
    """The C name of `symbol`, an x86 one without its convention's marks (`_name`, `_name@8`, `@name@4`), and an
    import's without `__imp_`."""
    symbol = symbol.removeprefix("__imp_")
    if width != "x86":
        return symbol
    return re.sub(r"@\d+$", "", symbol)[1:] if symbol[:1] in ("_", "@") else symbol


def declared_names(crate: pathlib.Path = CRATE_DIR) -> set[str]:
    """Each function of the C the Rust of the crate declares: in an `extern "C"` block, or in the call of a macro whose
    body makes one of what it is given."""
    texts = [words_of(path.read_text(encoding="utf-8")) for path in sorted((crate / "src").rglob("*.rs"))]
    makers = [name for text in texts for name in
              re.findall(r'\bmacro_rules! (\w+) \{[^}]*\bextern "C" \{[^}]*\bfn \$', text)]
    opens = re.compile("|".join((r'\bextern "C" \{', *(rf"\b{name}! \{{" for name in makers))))
    found: set[str] = set()
    for text in texts:
        for opened in opens.finditer(text):
            depth, at = 1, opened.end()
            while depth and at < len(text):
                depth += {"{": 1, "}": -1}.get(text[at], 0)
                at += 1
            found |= set(re.findall(r"\bfn (\w+) ?\(", text[opened.end():at]))
    return found


# -- what stands in for the C where no compiler of it is -----------------------------------------------------


def object_of(symbols: list[tuple[str, int, int, int]], machine: int, big: bool = False, auxiliary: int = 0) -> bytes:
    """A COFF object for `machine` of no section and of `symbols` (name, value, section, class), each followed by
    `auxiliary` records; a big one (`/bigobj`) with `big`."""
    wide, strings, records = 4 if big else 2, b"", b""
    for name, value, section, kind in symbols:
        if len(name) > 8:
            field = b"\0" * 4 + (4 + len(strings)).to_bytes(4, "little")
            strings += name.encode() + b"\0"
        else:
            field = name.encode().ljust(8, b"\0")
        record = (field + value.to_bytes(4, "little") + section.to_bytes(wide, "little", signed=True) + b"\0\0"
                  + bytes([kind, auxiliary]))
        records += record + b"\xff" * len(record) * auxiliary
    count = (len(symbols) * (1 + auxiliary)).to_bytes(4, "little")
    if big:
        header = (b"\0\0\xff\xff\2\0" + machine.to_bytes(2, "little") + b"\0" * 40 + (56).to_bytes(4, "little") + count)
    else:
        header = machine.to_bytes(2, "little") + b"\0" * 6 + (20).to_bytes(4, "little") + count + b"\0" * 4
    return header + records + (4 + len(strings)).to_bytes(4, "little") + strings


def stand_in(target: str, defines: set[str]) -> bytes:
    """The object that stands for the C in a link of the DLL for the Rust target `target`: the C functions `defines`,
    and no byte of the image. Each is a value of its own: a linker that folds code alike (`/OPT:ICF`) keeps two callers
    of two of them apart, as it does with the C there."""
    width = next((width for width, (triple, _) in WIDTHS.items() if triple == target), None)
    if width is None:
        raise Refusal(f"{target} is no target of the DLL ({', '.join(triple for triple, _ in WIDTHS.values())})")
    mark = "_" if width == "x86" else ""
    return object_of([FEATURES, *((mark + name, at, ABSOLUTE, EXTERNAL) for at, name in enumerate(sorted(defines), 1))],
                     WIDTHS[width][1])


def runtime_labels(source: str) -> dict[str, frozenset[str]]:
    """The C names the MSVC runtime's labels (`source`, `RUNTIME_LABELS`) define, for each width
    (`WIDTHS`): each `jump_label!` and each `.globl` of a `global_asm!` at the top of the file, under
    the width a `#[cfg(target_arch = ...)]` right above it names, under both when none does. A
    label's x86 decoration (the leading underscore, a `stdcall` or `fastcall` suffix) is that
    target's spelling of the same C name, which the macros add; a `global_asm!` inside a macro's body
    names no label of its own."""
    widths = {"x86_64": ("x64",), "x86": ("x86",)}
    labels: dict[str, set[str]] = {width: set() for width in WIDTHS}
    pending: tuple[str, ...] | None = None
    block: tuple[str, ...] | None = None
    for line in source.splitlines():
        if block is not None:
            if line.startswith(");"):
                block = None
                continue
            globl = re.search(r'"\.globl ",\s*(?:fastcall_)?symbol!\("(\w+)"', line)
            if globl:
                for width in block:
                    labels[width].add(globl.group(1))
            continue
        cfg = re.fullmatch(r'#\[cfg\(target_arch = "(x86_64|x86)"\)\]', line.rstrip())
        if cfg:
            pending = widths[cfg.group(1)]
            continue
        if not line.strip() or line.lstrip().startswith("//"):
            continue
        under = pending or tuple(WIDTHS)
        pending = None
        jump = re.match(r'jump_label!\("(\w+)"', line)
        if jump:
            for width in under:
                labels[width].add(jump.group(1))
        elif line.startswith("global_asm!("):
            block = under
    return {width: frozenset(names) for width, names in labels.items()}


def system_imports(build_script: str) -> set[str]:
    """The functions of the system's DLLs the build script declares an import of (`Import::c`, `Import::system`),
    whose import libraries it writes and links."""
    return set(re.findall(r'\bImport::(?:c|system)\("(\w+)"', build_script))


# -- the table -----------------------------------------------------------------------------------------------


def table_text(state: Mapping[str, str], names: Mapping[str, tuple[set[str], set[str]]], declared: set[str]) -> str:
    """The table of `names` (a width's defined and asked symbols) read of `state`: of the defined, those the Rust
    declares."""
    doc = {"schema": SCHEMA, **state,
           **{width: {"asks": sorted(asked), "defines": sorted(n for n in defined if c_name(n, width) in declared)}
              for width, (defined, asked) in names.items()}}
    return json.dumps(doc, indent=1, sort_keys=True) + "\n"


def table_of(text: str) -> dict:
    """The table `text` states, held to its form."""
    try:
        doc = json.loads(text)
        held = doc["schema"] == SCHEMA and all(isinstance(doc[key], str) for key in ("inputs", "msvc")) and all(
            doc[width][key] and all(isinstance(name, str) for name in doc[width][key])
            for width in WIDTHS for key in ("asks", "defines"))
    except (ValueError, KeyError, TypeError):
        held = False
    if not held:
        raise Refusal(f"the table is not one of schema {SCHEMA} with the names of {' and '.join(WIDTHS)}: {COMMAND}")
    return doc


def held_table(path: pathlib.Path = TABLE) -> dict:
    """The table this tree holds."""
    if not path.is_file():
        raise Refusal(f"{path.name} is not in deploy/, so nothing says what the DLL's C calls: {COMMAND}")
    return table_of(path.read_text(encoding="utf-8"))


def state_now(msvc: str) -> dict[str, str]:
    """The state a table of this tree is of, built by the toolset `msvc`."""
    return {"inputs": inputs_digest(), "msvc": msvc}


def findings_of(table: dict, state: Mapping[str, str], labels: Mapping[str, frozenset[str]],
                imports: set[str]) -> list[str]:
    """What the DLL's link would lack: the table is of another state than `state`, or a name it asks is neither a
    label of the runtime for that width (`labels`) nor an import of the build script (`imports`)."""
    found = [f"{TABLE.name} was read of other {what} ({table[key][:12]}, now {state[key][:12]}), so what the DLL's C "
             f"calls is not known: {COMMAND}"
             for key, what in (("inputs", "C sources"), ("msvc", "MSVC")) if table[key] != state[key]]
    for width in WIDTHS:
        for symbol in table[width]["asks"]:
            name = c_name(symbol, width)
            if name not in labels[width] | imports:
                found.append(f"the {width} DLL's C calls {symbol} and nothing defines it: no label {name} in "
                             f"{RUNTIME_LABELS.relative_to(ROOT).as_posix()} for that width and no import of the build "
                             f"script of {CRATE}")
    return found


def check_findings(msvc: str) -> list[str]:
    """`findings_of` over this tree, whose DLL the toolset `msvc` builds."""
    return findings_of(held_table(), state_now(msvc), runtime_labels(RUNTIME_LABELS.read_text(encoding="utf-8")),
                       system_imports((CRATE_DIR / "build.rs").read_text(encoding="utf-8")))


# -- the reading, on Windows ---------------------------------------------------------------------------------


def script_features(build_script: str) -> list[str]:
    """Each feature the build script reads (`CARGO_FEATURE_NAME`): with all of them on it compiles all the C it can."""
    return sorted({name.lower().replace("_", "-") for name in re.findall(r"\bCARGO_FEATURE_([A-Z0-9_]+)", build_script)})


def linked_archives(report: str) -> list[pathlib.Path]:
    """The library files the crate's build script links, from cargo's report of the build: each library it named, in
    a directory it named."""
    said = [message for line in report.splitlines() if line.startswith("{") and (message := json.loads(line))
            and message.get("reason") == "build-script-executed" and CRATE in str(message.get("package_id"))]
    if len(said) != 1:
        raise Refusal(f"cargo reports {len(said)} build scripts of {CRATE}, not one")
    places = [pathlib.Path(place.partition("=")[2] or place) for place in said[0]["linked_paths"]]
    found = []
    for library in said[0]["linked_libs"]:
        name = library.partition("=")[2] or library
        path = next((place / f"{name}.lib" for place in places if (place / f"{name}.lib").is_file()), None)
        if path is None:
            raise Refusal(f"the build script of {CRATE} links {name}, and no directory it names holds {name}.lib")
        found.append(path)
    return found


def read_names(width: str, target_dir: pathlib.Path) -> tuple[set[str], set[str]]:
    """What the C of the DLL defines and asks for `width`, compiled in `target_dir` as the package compiles it, with
    every feature of its build script on."""
    import capi_library_build  # noqa: PLC0415 -- the build's words, which a check of the table needs none of

    target, machine = WIDTHS[width]
    features = script_features((CRATE_DIR / "build.rs").read_text(encoding="utf-8"))
    command = capi_library_build.cargo_command(
        ROOT / "Cargo.toml", CRATE, target, [capi_library_build.NOSTD_CONFIG], ["--features", ",".join(features)],
        profile=capi_library_build.profile_of(capi_library_build.WINDOWS_IMAGE), tool="check",
        target_dir=target_dir, message_format="json-render-diagnostics")
    print(f"pico-c-names: {width}: {' '.join(command)}", flush=True)
    done = subprocess.run(command, cwd=ROOT / "crates", stdout=subprocess.PIPE, text=True, encoding="utf-8")
    if done.returncode != 0:
        raise Refusal(f"the C of {CRATE} did not build for {width} (cargo said why above)")
    return library_names([path.read_bytes() for path in linked_archives(done.stdout)], machine)


def held_host(platform: str) -> None:
    """Refuse a host whose compiler is not the one the DLL's C is compiled by."""
    if platform != "win32":
        raise Refusal("the DLL's C is compiled by MSVC: a Windows host reads its names")


def read_table(out: pathlib.Path) -> int:
    held_host(sys.platform)
    from pico_windows_package import MSVC_TOOLSET, members_metadata_command  # noqa: PLC0415 -- it reads this module's table

    metadata = subprocess.run(members_metadata_command(ROOT / "Cargo.toml"), cwd=ROOT / "crates", check=True,
                              stdout=subprocess.PIPE, text=True, encoding="utf-8").stdout
    target_dir = pathlib.Path(json.loads(metadata)["target_directory"]) / "c-names"
    text = table_text(state_now(MSVC_TOOLSET), {width: read_names(width, target_dir) for width in WIDTHS},
                      declared_names())
    table = table_of(text)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(text, encoding="utf-8", newline="\n")
    counts = ", ".join(f"{width} asks {len(table[width]['asks'])} and defines {len(table[width]['defines'])}"
                       for width in WIDTHS)
    print(f"pico-c-names: {counts}: written to {out}, to stand as deploy/{TABLE.name}")
    return 0


# -- the selftest --------------------------------------------------------------------------------------------


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, held: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if held:
            ok += 1
        else:
            bad += 1
            print(f"pico-c-names selftest FAIL: {name}: {detail}", file=sys.stderr)

    def refused(call) -> str:
        try:
            call()
        except Refusal as why:
            return str(why)
        return ""

    def archive(*members: bytes) -> bytes:
        out = ARCHIVE
        for name, data in ((b"/", b"\0\0\0\0"), (b"//", b"x"), *((b"o.obj/", member) for member in members)):
            out += name.ljust(48) + str(len(data)).encode().ljust(10) + b"`\n" + data + b"\n" * (len(data) % 2)
        return out

    x64, x86 = WIDTHS["x64"][1], WIDTHS["x86"][1]
    symbols = [("_wz_tls_start", 0, 1, EXTERNAL), ("__allshl", 0, 0, EXTERNAL), ("_shared", 8, 0, EXTERNAL),
               ("_memcpy", 0, 0, EXTERNAL), ("_local", 0, 1, 3), ("__weak", 0, 0, WEAK)]
    for big in (False, True):
        for auxiliary in (0, 1):
            expect("an object's calls are told from what it defines, a common and a weak name among them, its static "
                   f"names and auxiliary records in neither (big {big}, auxiliary {auxiliary})",
                   object_symbols(object_of(symbols, x86, big, auxiliary), x86)
                   == ({"_wz_tls_start", "_shared", "__weak"}, {"__allshl", "_memcpy"}))
    imported = b"\0\0\xff\xff\0\0" + x86.to_bytes(2, "little") + b"\0" * 12 + b"_strcmp\0api.dll\0"
    names = library_names([archive(object_of(symbols, x86), imported),
                           archive(object_of([("_wz_tls_start", 0, 0, EXTERNAL), ("__imp__strcmp", 0, 0, EXTERNAL),
                                         ("_strncmp", 0, 0, EXTERNAL)], x86))], x86)
    expect("a name another object or an import entry of the libraries defines is asked of nothing else",
           names[1] == {"__allshl", "_memcpy", "_strncmp"} and {"_strcmp", "__imp__strcmp"} <= names[0], names)
    expect("an object for the other width, one of the compiler's own form and bytes that are no library are refused",
           "machine" in refused(lambda: object_symbols(object_of(symbols, x86), x64))
           and "/GL" in refused(lambda: object_symbols(b"\0\0\xff\xff\1\0" + x64.to_bytes(2, "little") + b"\0" * 60, x64))
           and "signature" in refused(lambda: list(archive_members(b"MZ")))
           and "past the file" in refused(lambda: list(archive_members(archive(b"abcd")[:-2])))
           and "malformed" in refused(lambda: list(archive_members(ARCHIVE + b"x" * 60))))
    expect("an x86 symbol is read as its C name, an import's too, and an x64 one is its C name",
           [c_name(name, "x86") for name in ("__allshl", "_memcpy", "_DllMain@12", "@__security_check_cookie@4",
                                             "__imp__strcmp")]
           == ["_allshl", "memcpy", "DllMain", "__security_check_cookie", "strcmp"]
           and c_name("__chkstk", "x64") == "__chkstk" and c_name("__imp_strcmp", "x64") == "strcmp")
    expect("a source is its words: comments and spacing apart, a string's text and a changed word told",
           words_of('a /* b\n */  = "/* c // */"; // d\n e') == 'a = "/* c // */"; e'
           and words_of("a << 1") != words_of("a << 2"))

    table = table_of(table_text({"inputs": "i" * 64, "msvc": "14"}, {
        "x64": ({"wz_tls_start", "psa_x"}, {"memcpy", "__chkstk"}),
        "x86": ({"_wz_tls_start", "_psa_x"}, {"_memcpy", "__allshl", "_ProcessPrng@8"})}, {"wz_tls_start"}))
    expect("the table holds what the objects ask and, of what they define, what the Rust declares",
           table["x86"] == {"asks": ["_ProcessPrng@8", "__allshl", "_memcpy"], "defines": ["_wz_tls_start"]}
           and table["x64"]["defines"] == ["wz_tls_start"], table)
    expect("a table of another form, or with no names of a width, is refused with the command that reads one",
           all(COMMAND in refused(lambda text=text: table_of(text)) for text in
               ("x", "[]", json.dumps({**table, "schema": "y"}), json.dumps({**table, "x86": {"asks": [], "defines": ["a"]}}),
                json.dumps({k: v for k, v in table.items() if k != "x64"})))
           and COMMAND in refused(lambda: held_table(ROOT / "deploy" / "no-such.json")))
    state = {"inputs": "i" * 64, "msvc": "14"}
    labels = {"x64": frozenset({"memcpy", "__chkstk"}), "x86": frozenset({"memcpy", "_allshl"})}
    imports = system_imports('Import::system("ProcessPrng", 8), Import::c("strcmp"),')
    expect("a table of this state whose every name is a label or an import has no finding",
           imports == {"ProcessPrng", "strcmp"} and findings_of(table, state, labels, imports) == [])
    # The DLL whose runtime had no 64-bit shift: its first link was the package's on Windows.
    lacking = findings_of(table, state, {**labels, "x86": frozenset({"memcpy"})}, imports)
    expect("a name the C calls that the runtime of that width has no label of is a finding, by its symbol",
           len(lacking) == 1 and "x86 DLL's C calls __allshl and nothing defines it: no label _allshl" in lacking[0], lacking)
    expect("C that changed and another toolset are each a finding with the command that reads the names again",
           [COMMAND in found for found in findings_of(table, {"inputs": "j" * 64, "msvc": "15"}, labels, imports)]
           == [True, True])

    source = RUNTIME_LABELS.read_text(encoding="utf-8")
    real = runtime_labels(source)
    script = (CRATE_DIR / "build.rs").read_text(encoding="utf-8")
    expect("the tree's runtime has the x86 helpers for x86 alone, and its build script's imports and features are read",
           "_allshl" in real["x86"] and "_allshl" not in real["x64"] and "memcpy" in real["x64"] & real["x86"]
           and {"ProcessPrng", "strncpy"} <= system_imports(script)
           and {"vendored", "dtls", "psk-legacy-suite"} <= set(script_features(script)), script_features(script))
    with tempfile.TemporaryDirectory() as tmp:
        (pathlib.Path(tmp) / "src").mkdir()
        (pathlib.Path(tmp) / "src" / "a.rs").write_text(
            'macro_rules! calls { ($(fn $name:ident($a:ident: $t:ty) -> $r:ty;)*) => {\n'
            '    mod raw { extern "C" { $(pub fn $name($a: $t) -> $r;)* } }\n'
            '    $(pub fn $name($a: $t) -> $r { unsafe { raw::$name($a) } })* } }\n'
            'calls! {\n    // fn c_told(\n    fn c_locked(a: u8) -> i32;\n}\n'
            'pub struct Io { pub send: unsafe extern "C" fn(a: u8) -> i32 }\n'
            'unsafe extern "C" fn rust_given(a: u8) -> i32 { rust_own(a) }\n'
            'extern "C" {\n    fn c_open(\n        a: u8,\n    ) -> i32;\n    pub fn c_close();\n}\n'
            'fn rust_own(a: u8) -> i32 { 0 }\n', encoding="utf-8")
        expect("the C the Rust declares is what an extern block or a macro that makes one names, no function of the Rust's own",
               declared_names(pathlib.Path(tmp)) == {"c_locked", "c_open", "c_close"}, declared_names(pathlib.Path(tmp)))
    ours = declared_names()
    expect("and this tree's is the C side's, each by its prefix", {"wz_tls_start", "wz_tls_random", "mbedtls_base64_decode"} <= ours
           and all(name.startswith(("wz_tls_", "mbedtls_")) for name in ours), sorted(ours))
    for width, (triple, machine) in WIDTHS.items():
        placed = stand_in(triple, {"wz_tls_start", "f"})
        expect(f"what stands in for the C defines its functions by their symbols of {width} and asks for nothing",
               object_symbols(placed, machine) == ({"_wz_tls_start", "_f"} if width == "x86" else {"wz_tls_start", "f"}, set()))
        # No section, so no byte of the image; absolute, so a place of its own to the linker.
        expect(f"... in no section, each a value of its own ({width})",
               placed == object_of([("@feat.00", 0x801, -1, 3),
                                    *((name, at, -1, 2) for at, name in enumerate(sorted(object_symbols(placed, machine)[0]), 1))],
                                   machine) and placed[2:4] == b"\0\0")
    expect("a target the DLL is not built for has none",
           "no target of the DLL" in refused(lambda: stand_in("x86_64-unknown-linux-gnu", {"f"})))
    message = json.dumps({"reason": "build-script-executed", "package_id": f"path+file:///w/crates/{CRATE}#0.1.0",
                          "linked_libs": ["static=no-such"], "linked_paths": ["native=/no-such"]})
    expect("a library the build script links that is in none of its directories, and a report of no script, are refused",
           "holds no-such.lib" in refused(lambda: linked_archives(f"noise\n{message}\n"))
           and "0 build scripts" in refused(lambda: linked_archives("noise\n{}\n")))
    expect("the names are read on a Windows host alone",
           "a Windows host" in refused(lambda: held_host("linux")) and refused(lambda: held_host("win32")) == "")
    print(f"pico-c-names selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    try:
        if argv == ["--selftest"]:
            return selftest()
        if len(argv) == 2 and argv[0] == "--read":
            return read_table(pathlib.Path(argv[1]).absolute())
        if argv == ["--check"]:
            from pico_windows_package import MSVC_TOOLSET  # noqa: PLC0415 -- as in `read_table`

            found = check_findings(MSVC_TOOLSET)
            for finding in found:
                print(f"pico-c-names: {finding}", file=sys.stderr)
            print(f"pico-c-names: what the DLL's C calls and defines: {'FAIL' if found else 'OK'}")
            return 1 if found else 0
    except Refusal as why:
        print(f"pico-c-names REFUSED: {why}", file=sys.stderr)
        return 2
    print(__doc__, file=sys.stderr)
    return 64


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
