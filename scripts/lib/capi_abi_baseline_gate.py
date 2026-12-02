#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4831 (debt-capi-surface-not-frozen) -- the pico C ABI held to a committed baseline; Round 4831
registered the debt this gate answers.

Design: docs/design/capi-abi-baseline.md. What a C program compiled against the shipped headers
depends on -- the prototypes of the functions it calls, the layouts of the types it allocates or
passes, the values it compiles in -- is read from DWARF of a probe object: the shipped headers
(zenoh-pico.h through the config.h of the library's arm, and zext.h) compiled by each target's C
compiler with -g. No fact is parsed out of header text, because a header's layout is not in its
text: it is a compiler's reading of the text for one data model.

    --check              compare every arm and target with its baseline, and read each arm's C++
                         linkage (also with no argument)
    --write [--reason R] rewrite the baselines from the headers (an author's act; see below)
    --against REV        with --check: judge the committed baselines' own change since REV
                         (default: the merge base with origin/main), so a hand-edited baseline is
                         judged as the headers are
    --freeze             mark every baseline frozen (an owner's act, once --check passes with
                         every pair judged); a frozen baseline is never unfrozen
    --selftest           every class of change, and C++ linkage, on fixture headers

## The population

Public names: functions and types whose name starts with z_, zp_ or zext_, and macros starting
with Z_, ZP_ or ZEXT_, declared in the shipped include trees. Every type a public type or a
public prototype holds by value is frozen with it, whatever its name, because a program that
allocates the public type allocates it too. A pointer freezes only its pointee's name.

## What may change (design section 4)

ADDITIONS: a new function, type or macro; an enumerator added to an enum the baseline lists as
open; a member appended to a sized struct (its first member, at offset 0, is struct_size).
BREAKS: everything else that differs.

--write refuses additions unless WZ_CAPI_PICO_ABI_REVISION has moved past the revision the baseline
records, and refuses breaks unless the baseline is not frozen and --reason names why (kept in the
baseline's changes list). --check refuses a baseline that no longer matches the headers, a baseline
whose revision is not the source's, and a committed baseline change that --write would have refused.

## C++ linkage (design section 7)

A C++ program built against the same headers links the library's C names only where the headers
declare their functions inside extern "C". For each arm, --check compiles one C++17 translation
unit of the same headers (zig c++, on x86_64-linux-gnu alone: linkage is spelled by the header
text, not by the target) holding the address of every function the C probe accepted, and reads
the object's undefined symbols with readelf. A function asked for by a mangled (_Z) name instead
of its C name fails as declared without C linkage; headers that do not compile as C++ fail with
the compiler's words. Neither is seen by a compile-only check: the failure is the linker's.
"""
from __future__ import annotations

import concurrent.futures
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
sys.path.insert(0, str(ROOT / "scripts" / "lib"))
from artifact_root import artifact  # noqa: E402

PICO_INCLUDE = ROOT / "vendor" / "zenoh-pico" / "include"
EXT_INCLUDE = ROOT / "crates" / "wz-capi-core" / "include"
BASELINES = ROOT / "docs" / "abi" / "capi-pico"
REVISION_RS = ROOT / "crates" / "wz-capi-pico" / "src" / "revision.rs"
REVISION_RE = re.compile(r"WZ_CAPI_PICO_ABI_REVISION\s*:\s*u32\s*=\s*(\d+)")
FORMAT = "wz-capi-abi-baseline"
FORMAT_VERSION = 1

# One compiler for every target, pinned, so a baseline is the same bytes on every machine: gcc and
# clang spell a type's name differently in DWARF ('long int', 'long'), and two versions of one may
# too. zig ships clang with the C headers of each target (glibc, MinGW-w64), so no target needs a
# toolchain of its own. The one scripts/provision-zig.sh installs (by version and hash) in this
# checkout's products is used first, then a zig on PATH, which must be the same version.
ZIG_VERSION = "0.16.0"
PROVISIONED_ZIG = artifact(f"target/zig-{ZIG_VERSION}") / ("zig.exe" if os.name == "nt" else "zig")
ZIG = str(PROVISIONED_ZIG) if PROVISIONED_ZIG.is_file() else "zig"
# A job that provisions the gate's tools (zig, readelf, kconfiglib) arms it: there an absent tool
# is a provisioning regression, so the gate fails rather than defers.
REQUIRED = bool(os.environ.get("WZ_C0_REQUIRE")) or os.environ.get("WZ_KCONFIG_REQUIRE") == "1"
# The Windows target is laid out by the x86_64-w64-windows-gnu ABI (LLP64, MSVC's struct and
# bit-field layout, which clang's MinGW target follows), written as an ELF object: zig emits
# CodeView for a COFF object and the probe reads DWARF. The object format is the container only.
TARGETS = {
    "x86_64-linux-gnu": {"flags": ["-target", "x86_64-linux-gnu"], "platform": "ZENOH_LINUX",
                         "catalogue": "linux-x86_64-glibc"},
    "aarch64-linux-gnu": {"flags": ["-target", "aarch64-linux-gnu"], "platform": "ZENOH_LINUX",
                          "catalogue": "linux-aarch64-glibc"},
    "x86_64-windows": {"flags": ["-target", "x86_64-windows-gnu", "-Xclang", "-triple",
                                 "-Xclang", "x86_64-w64-windows-gnu-elf"],
                       "platform": "ZENOH_WINDOWS", "catalogue": "windows-x86_64-msvc",
                       # MSVC, the compiler the Windows package is for, reads __asm__ as an
                       # identifier, and zenoh-pico's platform/windows.h defines a function of that
                       # name; clang reads it as a keyword, as the MinGW headers use it. So the
                       # system headers the shipped ones include are read first, as they are, and
                       # the shipped ones after, with the name renamed: as MSVC reads them.
                       "head": "".join(f"#include <{h}>\n" for h in (
                           "winsock2.h", "windows.h", "ws2tcpip.h", "assert.h", "limits.h",
                           "stdbool.h", "stddef.h", "stdint.h", "stdio.h", "stdlib.h", "string.h",
                           "sys/timeb.h", "time.h")) + "#define __asm__ wz_abi_msvc_identifier_asm\n"},
}
# The 32-bit Windows package (`pico_windows_package.ARCHES` x86) is shipped too, so its layout is
# frozen with the 64-bit one: ILP32, the i686 MSVC layout, read the same way.
TARGETS["x86-windows"] = dict(TARGETS["x86_64-windows"],
                              flags=["-target", "x86-windows-gnu", "-Xclang", "-triple",
                                     "-Xclang", "i686-w64-windows-gnu-elf"],
                              catalogue="windows-x86-msvc")

# The enums that may gain a value without breaking a program: every enum the shipped headers
# declare. Each is a domain of the zenoh protocol or of zenoh-pico's API, which upstream has
# extended across releases (congestion control gained BLOCK_FIRST), and the drop-in follows
# upstream. A program therefore treats a value it does not know as unknown, as every extensible C
# API asks of its callers. Adding a value keeps the enum's size (int on every target); the gate
# refuses one that changes it. The set only grows: --check refuses a baseline that closes one.
OPEN_ENUMS = frozenset({
    "_z_reply_tag_t", "z_congestion_control_t", "z_consolidation_mode_t",
    "z_keyexpr_intersection_level_t", "z_locality_t", "z_priority_t", "z_query_target_t",
    "z_reliability_t", "z_reply_keyexpr_t", "z_sample_kind_t", "z_what_t", "z_whatami_t",
    "zp_keyexpr_canon_status_t",
})
DEBUG_FLAGS = ["-g", "-Xclang", "-dwarf-version=4", "-fno-eliminate-unused-debug-types"]

FN_PREFIXES = ("z_", "zp_", "zext_")
MACRO_PREFIXES = ("Z_", "ZP_", "ZEXT_")
STRUCT_SIZE = "struct_size"
KINDS = ("functions", "types", "macros")


class Refusal(Exception):
    pass


# ---------------------------------------------------------------------------------------------
# Arms

def arms() -> dict[str, dict]:
    """Each pico-ABI arm the package script can build: its rendered config.h and the capabilities
    it turns on."""
    import pico_windows_package as pk
    import wz_config

    decl = wz_config.load_decl()
    names = [("--preset", o) for o in pk.PRESETS]
    for path in sorted(wz_config.PROFILES.glob("*.conf")):
        base = wz_config.preset_header(path.read_text(encoding="utf-8")).get("base")
        if wz_config.BASE_ABI.get(base) == "pico":
            names.append(("--profile", path.stem))
    out = {}
    for option, name in names:
        try:
            build = pk.resolve_build(decl, option, name)
            out[name] = {"header": pk.arm_header(decl, build["features"], build["env"]),
                         "on": set(build["features"]) & set(decl["caps"])}
        except pk.Refusal as err:
            raise Refusal(f"arm {name} does not resolve: {err}") from err
    return out


def held_on(on: set[str], target: str) -> tuple[bool | None, str]:
    """Whether an arm with the capabilities 'on' is held on 'target': the platform the catalogue
    (deploy/wz-config.toml) declares for the target provides every facility the arm may ask for.
    None, with the reason, when the catalogue cannot say: such a pair is not judged, which is not
    a pass, and no baseline is frozen while one remains."""
    import wz_config

    platform = TARGETS[target]["catalogue"]
    try:
        gaps = wz_config.platform_gaps(wz_config.load_decl(), platform, on)
    except KeyError:
        return None, f"the platform catalogue declares no platform {platform}"
    if gaps is None:
        return None, f"platform {platform} states no os_provides"
    if gaps:
        return False, f"{platform} does not provide {', '.join(sorted(gaps))}"
    return True, ""


# ---------------------------------------------------------------------------------------------
# The probe

def run(cmd: list[str], cwd: pathlib.Path) -> str:
    done = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if done.returncode != 0:
        errors = [l for l in done.stderr.splitlines() if "error:" in l] or [done.stderr.strip()]
        raise Refusal(f"{' '.join(cmd[:2])} failed: {' | '.join(errors[:5])[:800]}")
    return done.stdout


def in_shipped(path: str, dirs: list[str]) -> bool:
    p = os.path.realpath(path)
    return any(p == d or p.startswith(d + os.sep) for d in dirs)


def cc1_ast_dump(target_flags: list[str], flags: list[str], work: pathlib.Path) -> list[str]:
    """The compiler's own frontend command for probe_head.c (zig cc -###), its action changed from
    an object to a dump of the declarations whose names hold a 'z': the same include paths, macros
    and target the probe is compiled with."""
    done = subprocess.run([ZIG, "cc", "-###", *target_flags, *flags, "-c", "probe_head.c", "-o",
                           "unused.o"], cwd=work, capture_output=True, text=True)
    lines = [l for l in done.stderr.splitlines() if '"-cc1"' in l]
    if done.returncode != 0 or len(lines) != 1:
        raise Refusal(f"zig cc -### did not name one frontend command: {done.stderr.strip()[:400]}")
    out, skip = [], False
    for arg in shlex.split(lines[0]):
        if skip:
            skip = False
        elif arg in ("-o", "-dependency-file", "-MT"):
            skip = True
        elif arg not in ("-sys-header-deps", "-MD"):
            out.append("-ast-dump" if arg == "-emit-obj" else arg)
    return [*out, "-ast-dump-filter", "z"]


# A source location as clang's AST dump prints it: 'FILE:LINE:COL', or 'line:L:C' and 'col:C' for one
# in the file printed last.
LOC_RE = re.compile(r"(?:Spelling=)?([^\s<>,]+):(\d+):(\d+)")


def dumped_functions(dump: str, work: pathlib.Path, dirs: list[str]) -> set[str]:
    """The public functions an AST dump declares in the shipped headers. The dump prints a file
    only where it changes, so the file in force is carried along every location in order."""
    current, pending, found = "", None, set()
    for line in dump.splitlines():
        if line.startswith("Dumping "):
            pending = line[len("Dumping "):].rstrip(":")
            continue
        locs = [m.group(1) for m in LOC_RE.finditer(line) if m.group(1) != "line"]
        if line.startswith("FunctionDecl ") and pending and pending.startswith(FN_PREFIXES):
            first = LOC_RE.search(line)
            where = first.group(1) if first and first.group(1) != "line" else current
            if in_shipped(os.path.join(work, where), dirs):
                found.add(pending)
        if locs:
            current = locs[-1]
        pending = None if line.startswith(("FunctionDecl ", "TypedefDecl ", "RecordDecl ",
                                           "EnumDecl ", "VarDecl ")) else pending
    return found


def declarations(target_flags: list[str], flags: list[str], work: pathlib.Path, dirs: list[str]):
    """Public functions and object-like macros the shipped headers declare. The functions are the
    compiler's own reading (its AST: every function the translation unit declares, with the file
    that declares it), so a typedef of a function type or a macro of a call is never taken for one;
    the macros come from 'cc -E -dD', each attributed to the file its line marker names."""
    functions = dumped_functions(run(cc1_ast_dump(target_flags, flags, work), work), work, dirs)
    macros = {}
    text = run([ZIG, "cc", *target_flags, "-E", "-dD", *flags, "probe_head.c"], work)
    shipped = False
    for line in text.splitlines():
        if line.startswith("# ") and '"' in line:
            shipped = in_shipped(os.path.join(work, line.split('"')[1]), dirs)
            continue
        if not shipped:
            continue
        if line.startswith("#define "):
            m = re.match(r"#define\s+([A-Za-z_]\w*)(\(?)\s*(.*)", line)
            if m and not m.group(2) and m.group(1).startswith(MACRO_PREFIXES):
                macros[m.group(1)] = " ".join(m.group(3).split())
    return functions, macros


def probe_source(functions: set[str], ints: dict[str, str]) -> str:
    """The probe: a variable of each function's pointer type, so its prototype is in DWARF whether
    or not the compiler describes an unused declaration (clang does not), and an enumerator of each
    integer macro, so its value is the compiler's."""
    lines = ['#include "probe_head.c"']
    lines += [f"__typeof__(&{f}) wz_abi_f_{f} = &{f};" for f in sorted(functions)]
    lines += [f"enum {{ wz_abi_m_{name} = ({name}) }};" for name in sorted(ints)]
    return "\n".join(lines) + "\n"


def compile_probe(target_flags, flags, work, functions, macros):
    """Compile the probe. A name that is no function (a macro of a call, a type) and a macro that
    is no integer constant are dropped where the compiler refuses them, and the probe is compiled
    again; a dropped macro is kept by its text."""
    functions = set(functions)
    ints = {k: v for k, v in macros.items() if v}
    texts = {k: v for k, v in macros.items() if not v}
    for _ in range(12):
        (work / "probe.c").write_text(probe_source(functions, ints), encoding="utf-8")
        done = subprocess.run([ZIG, "cc", *target_flags, *DEBUG_FLAGS, "-c", "-O0", "-w",
                               "-ferror-limit=0", *flags, "probe.c", "-o", "probe.o"], cwd=work,
                              capture_output=True, text=True)
        if done.returncode == 0:
            return work / "probe.o", functions, ints, texts
        src = (work / "probe.c").read_text(encoding="utf-8").splitlines()
        dropped = 0
        for n in sorted(set(int(x) for x in re.findall(r"probe\.c:(\d+):", done.stderr))):
            line = src[n - 1] if 0 < n <= len(src) else ""
            fn = re.search(r"wz_abi_f_(\w+)", line)
            mac = re.search(r"wz_abi_m_(\w+)", line)
            if fn and fn.group(1) in functions:
                functions.discard(fn.group(1))
                dropped += 1
            elif mac and mac.group(1) in ints:
                texts[mac.group(1)] = ints.pop(mac.group(1))
                dropped += 1
        if not dropped:
            raise Refusal(f"the probe does not compile: {done.stderr.strip()[:400]}")
    raise Refusal("the probe did not compile after dropping what the compiler refused")


# ---------------------------------------------------------------------------------------------
# DWARF, as binutils prints it

DIE_RE = re.compile(r"^\s*<(\d+)><([0-9a-f]+)>: Abbrev Number: \d+ \((DW_TAG_\w+)\)")
ATTR_RE = re.compile(r"^\s*<[0-9a-f]+>\s+(DW_AT_\w+)\s*:\s*(.*)$")
TAG_KW = {"DW_TAG_structure_type": "struct", "DW_TAG_union_type": "union",
          "DW_TAG_enumeration_type": "enum"}
QUALIFIERS = {"DW_TAG_const_type": "const ", "DW_TAG_volatile_type": "volatile ",
              "DW_TAG_atomic_type": "_Atomic "}


FORM_RE = re.compile(r"^\(\w+\)\s*")


def attr_value(raw: str) -> str:
    """An attribute's value as readelf prints it, without its form ('(ref4) <0x33>, int' is
    '<0x33>, int') and without the place of a string ('(offset: 0x12): name' is 'name')."""
    raw = FORM_RE.sub("", raw.strip())
    if raw.startswith("(") and "): " in raw:
        return raw.split("): ", 1)[1].strip()
    return raw.strip()


def read_dies(obj: pathlib.Path) -> dict[int, dict]:
    # readelf reads the DWARF of an ELF object of any architecture.
    text = run(["readelf", "--debug-dump=info", "--wide", str(obj)], obj.parent)
    dies, stack, current = {}, [], None
    for line in text.splitlines():
        m = DIE_RE.match(line)
        if m:
            depth, off, tag = int(m.group(1)), int(m.group(2), 16), m.group(3)
            current = {"tag": tag, "attrs": {}, "children": [], "off": off}
            dies[off] = current
            del stack[depth:]
            if stack:
                stack[-1]["children"].append(current)
            stack.append(current)
            continue
        a = ATTR_RE.match(line)
        if a and current is not None:
            current["attrs"][a.group(1)] = attr_value(a.group(2))
    return dies


def ref(value: str | None) -> int | None:
    m = re.match(r"<0x([0-9a-f]+)>", value or "")
    return int(m.group(1), 16) if m else None


class Model:
    """The layouts a probe's public names reach by value, named as C spells them."""

    def __init__(self, dies: dict[int, dict]):
        self.dies = dies
        self.types: dict[str, str] = {}
        # An anonymous struct, union or enum is named by the typedef that names it, so two
        # anonymous types of one size never share a key. Every name a typedef gives a type is
        # kept too: a compiler for a Windows target writes an anonymous struct's typedef name as
        # the struct's own, which keys it as a typedef-named type all the same.
        self.typedef_of: dict[int, str] = {}
        self.typedef_names: dict[int, set[str]] = {}
        for d in dies.values():
            target = ref(d["attrs"].get("DW_AT_type"))
            if d["tag"] == "DW_TAG_typedef" and target is not None:
                self.typedef_of.setdefault(target, d["attrs"].get("DW_AT_name", ""))
                self.typedef_names.setdefault(target, set()).add(d["attrs"].get("DW_AT_name", ""))

    def of(self, die: dict) -> int | None:
        return ref(die["attrs"].get("DW_AT_type"))

    def label(self, off: int) -> str | None:
        """The key a struct, union or enum is recorded under; None for one no name reaches,
        which is spelled in full where it is used."""
        d = self.dies[off]
        kw, name = TAG_KW[d["tag"]], d["attrs"].get("DW_AT_name")
        if name and name in self.typedef_names.get(off, ()):
            return f"{kw} <{name}>"
        if name:
            return f"{kw} {name}"
        if off in self.typedef_of:
            return f"{kw} <{self.typedef_of[off]}>"
        return None

    def spell(self, off: int | None, by_value: bool = True) -> str:
        """The type at 'off' as C spells it; with 'by_value' its layout is frozen too."""
        if off is None:
            return "void"
        d = self.dies[off]
        tag, a = d["tag"], d["attrs"]
        if tag == "DW_TAG_base_type":
            if by_value:
                self.types.setdefault(a["DW_AT_name"],
                                      f"base {a['DW_AT_name']} size={a.get('DW_AT_byte_size')}")
            return a["DW_AT_name"]
        if tag == "DW_TAG_typedef":
            if by_value:
                self.define(off)
            return a["DW_AT_name"]
        if tag in TAG_KW:
            label = self.label(off)
            if label is None:
                return self.body(off)
            if by_value and "DW_AT_declaration" not in a:
                self.define(off)
            return label
        if tag in QUALIFIERS:
            # A qualifier of a pointer follows its star, as C writes it (char *const); one of
            # any other type precedes it (const char).
            quals, beneath = [QUALIFIERS[tag].strip()], self.of(d)
            while beneath is not None and self.dies[beneath]["tag"] in QUALIFIERS:
                quals.append(QUALIFIERS[self.dies[beneath]["tag"]].strip())
                beneath = self.of(self.dies[beneath])
            if beneath is not None and self.dies[beneath]["tag"] == "DW_TAG_pointer_type":
                return self.pointer(beneath, " ".join(quals))
            return QUALIFIERS[tag] + self.spell(self.of(d), by_value)
        if tag == "DW_TAG_restrict_type":
            return self.spell(self.of(d), by_value) + " restrict"
        if tag == "DW_TAG_pointer_type":
            return self.pointer(off)
        if tag == "DW_TAG_array_type":
            dims = "".join(f"[{int(c['attrs']['DW_AT_upper_bound'], 0) + 1}]"
                           if "DW_AT_upper_bound" in c["attrs"] else "[]"
                           for c in d["children"] if c["tag"] == "DW_TAG_subrange_type")
            return self.spell(self.of(d), by_value) + dims
        if tag == "DW_TAG_subroutine_type":
            return self.subroutine(off)
        return f"<{tag}>"

    def params(self, d: dict) -> str:
        out = [self.spell(self.of(c)) for c in d["children"] if c["tag"] == "DW_TAG_formal_parameter"]
        if any(c["tag"] == "DW_TAG_unspecified_parameters" for c in d["children"]):
            out.append("...")
        return ", ".join(out) or "void"

    def pointer(self, off: int, quals: str = "") -> str:
        """The pointer at 'off', its own qualifiers 'quals' after its star; its pointee's layout
        is not frozen with it."""
        target = self.of(self.dies[off])
        if target is not None and self.dies[target]["tag"] == "DW_TAG_subroutine_type":
            return self.subroutine(target, quals)
        return self.spell(target, by_value=False) + " *" + quals

    def subroutine(self, off: int, quals: str = "") -> str:
        d = self.dies[off]
        return f"{self.spell(self.of(d))} (*{quals})({self.params(d)})"

    def define(self, off: int) -> None:
        d = self.dies[off]
        tag, a = d["tag"], d["attrs"]
        key = a["DW_AT_name"] if tag == "DW_TAG_typedef" else self.label(off)
        if key in self.types:
            return
        self.types[key] = "pending"
        if tag == "DW_TAG_typedef":
            self.types[key] = f"typedef {key} = {self.spell(self.of(d))}"
            return
        self.types[key] = self.body(off)

    def body(self, off: int) -> str:
        """A struct's, union's or enum's layout: its key or keyword, its size, its members."""
        d = self.dies[off]
        a = d["attrs"]
        head = self.label(off) or TAG_KW[d["tag"]]
        size = a.get("DW_AT_byte_size", "?")
        if d["tag"] == "DW_TAG_enumeration_type":
            values = [f"{c['attrs']['DW_AT_name']}={c['attrs'].get('DW_AT_const_value')}"
                      for c in d["children"] if c["tag"] == "DW_TAG_enumerator"]
            return f"{head} size={size} {{{', '.join(values)}}}"
        members = []
        for c in d["children"]:
            if c["tag"] != "DW_TAG_member":
                continue
            ca = c["attrs"]
            where = ca.get("DW_AT_data_member_location", "0")
            if "DW_AT_data_bit_offset" in ca:
                where = f"bit{ca['DW_AT_data_bit_offset']}"
            bits = f":{ca['DW_AT_bit_size']}" if "DW_AT_bit_size" in ca else ""
            members.append(f"{ca.get('DW_AT_name', '<anonymous>')}@{where}{bits}:{self.spell(self.of(c))}")
        return f"{head} size={size} {{{'; '.join(members)}}}"


def facts_of(dies: dict[int, dict], functions: set[str], ints: dict[str, str],
             texts: dict[str, str]) -> dict:
    model = Model(dies)
    fns = {}
    for d in dies.values():
        a = d["attrs"]
        name = a.get("DW_AT_name", "")
        if d["tag"] == "DW_TAG_variable" and name.startswith("wz_abi_f_"):
            pointer = model.of(d)
            sub = model.of(dies[pointer]) if pointer is not None else None
            if sub is None or dies[sub]["tag"] != "DW_TAG_subroutine_type":
                raise Refusal(f"the probe's {name} is not a pointer to a function")
            fname = name[len("wz_abi_f_"):]
            fns[fname] = f"{model.spell(model.of(dies[sub]))} {fname}({model.params(dies[sub])})"
        elif d["tag"] == "DW_TAG_typedef" and name.startswith(FN_PREFIXES):
            model.define(d["off"])
    values = {}
    for d in dies.values():
        name = d["attrs"].get("DW_AT_name", "")
        if d["tag"] == "DW_TAG_enumerator" and name.startswith("wz_abi_m_"):
            values[name[len("wz_abi_m_"):]] = d["attrs"].get("DW_AT_const_value")
    macros = {name: f"= {values[name]}" for name in ints if name in values}
    macros.update({name: f"text {text}" for name, text in texts.items()})
    missing = sorted(set(functions) - set(fns))
    if missing:
        raise Refusal(f"the probe's DWARF has no prototype of {len(missing)} function(s), first {missing[0]}")
    return {"functions": dict(sorted(fns.items())),
            "types": dict(sorted((k, v) for k, v in model.types.items() if v != "pending")),
            "macros": dict(sorted(macros.items()))}


def probe_in(work: pathlib.Path, target_flags: list[str], flags: list[str], dirs: list[str]) -> dict:
    functions, macros = declarations(target_flags, flags, work, dirs)
    obj, functions, ints, texts = compile_probe(target_flags, flags, work, functions, macros)
    return facts_of(read_dies(obj), functions, ints, texts)


def stage(work: pathlib.Path, arm_header: str, target: str) -> tuple[list[str], list[str]]:
    """Writes the arm's config.h and probe_head.c (the shipped headers as a program of 'target'
    includes them) in 'work'. Returns the macros and include paths a compiler reads them with,
    without a language standard, and the shipped include directories."""
    spec = TARGETS[target]
    overlay = work / "overlay"
    (overlay / "zenoh-pico").mkdir(parents=True)
    (overlay / "zenoh-pico" / "config.h").write_text(arm_header, encoding="utf-8")
    (work / "probe_head.c").write_text(spec.get("head", "") + '#include "zenoh-pico.h"\n'
                                       '#include "zext.h"\n', encoding="utf-8")
    dirs = [str(d.resolve()) for d in (overlay, PICO_INCLUDE, EXT_INCLUDE)]
    return [f"-D{spec['platform']}", f"-I{overlay}", f"-I{PICO_INCLUDE}", f"-I{EXT_INCLUDE}"], dirs


def probe(arm_header: str, target: str) -> dict:
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        includes, dirs = stage(work, arm_header, target)
        return probe_in(work, TARGETS[target]["flags"], ["-std=gnu11", *includes], dirs)


# ---------------------------------------------------------------------------------------------
# C++ linkage

# A C++ program links a function of a C header by its C name only when the header declares it
# inside extern "C"; without that the compiler asks the linker for a mangled name the library does
# not export, which no compile-only reading of the headers sees. Linkage is spelled by the header
# text, not by the target, so one target reads it: x86_64-linux-gnu, an ELF object (readelf) whose
# Itanium C++ ABI mangles a free function as _Z<length><name>..., so a mangled symbol names its
# function back without a demangler. A declaration only another target's platform header makes is
# not read here; the targets' baselines record one function set per arm.
CXX_TARGET = "x86_64-linux-gnu"
# The standard without GNU extensions, as a compiler other than clang or gcc reads the headers.
CXX_STD = "-std=c++17"
MANGLED_RE = re.compile(r"_ZL?(\d+)")


def mangled_function(symbol: str) -> str | None:
    """The free function an Itanium-mangled symbol names (_Z for external linkage, _ZL for
    internal), or None for a symbol that is not one."""
    m = MANGLED_RE.match(symbol)
    return symbol[m.end():m.end() + int(m.group(1))] if m else None


def linkage_source(functions: list[str]) -> str:
    """The C++ probe: a global holding each function's address, so the object asks the linker for
    every function the headers do not define."""
    lines = ['#include "probe_head.c"']
    lines += [f"decltype(&{f}) wz_abi_x_{f} = &{f};" for f in sorted(functions)]
    return "\n".join(lines) + "\n"


def linkage_in(work: pathlib.Path, includes: list[str], functions: list[str]) -> list[str]:
    """Findings of a C++ translation unit of probe_head.c in 'work' that takes the address of each
    function in 'functions' (the ones the C probe accepted): the headers that do not compile as
    C++, and each function the object asks for by a mangled name instead of its C name. A function
    the headers define (a static inline) is in the object and asks the linker for nothing."""
    (work / "probe_cxx.cpp").write_text(linkage_source(functions), encoding="utf-8")
    done = subprocess.run([ZIG, "c++", *TARGETS[CXX_TARGET]["flags"], CXX_STD, "-c", "-O0", "-w",
                           *includes, "probe_cxx.cpp", "-o", "probe_cxx.o"], cwd=work,
                          capture_output=True, text=True)
    if done.returncode != 0:
        errors = [l for l in done.stderr.splitlines() if "error:" in l] or [done.stderr.strip()]
        return [f"the headers do not compile as C++ ({CXX_STD}): {' | '.join(errors[:5])[:800]}"]
    undefined, defined = set(), set()
    for line in run(["readelf", "--syms", "--wide", "probe_cxx.o"], work).splitlines():
        parts = line.split()
        if len(parts) >= 8 and parts[0].endswith(":") and parts[0][:-1].isdigit():
            (undefined if parts[6] == "UND" else defined).add(parts[7])
    mangled = {}
    for symbol in undefined | defined:
        name = mangled_function(symbol)
        if name is not None:
            mangled.setdefault(name, []).append(symbol)
    findings = []
    for f in sorted(functions):
        if f in undefined or f in defined:
            continue
        asked = sorted(s for s in mangled.get(f, []) if s in undefined)
        if asked:
            findings.append(f"{f}: declared without C linkage: a C++ program links {asked[0]}, "
                            "which the library does not export")
        elif not mangled.get(f):
            findings.append(f"{f}: the C++ probe neither asks for nor defines it")
    return findings


def linkage(arm_header: str, functions: list[str]) -> list[str]:
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        includes, _ = stage(work, arm_header, CXX_TARGET)
        return linkage_in(work, includes, functions)


def linkage_all(jobs: list[tuple[str, str, list[str]]]) -> dict[str, list[str]]:
    """The C++ linkage findings of every (arm, header, functions) in 'jobs', side by side as
    probe_all runs the probes."""
    if not jobs:
        return {}
    with concurrent.futures.ProcessPoolExecutor(max_workers=min(len(jobs), os.cpu_count() or 1)
                                                or 1) as pool:
        futures = {arm: pool.submit(linkage, header, functions) for arm, header, functions in jobs}
        return {arm: future.result() for arm, future in futures.items()}


# ---------------------------------------------------------------------------------------------
# Comparison

def members_of(fact: str):
    m = re.match(r"(.*?) size=(\S+) \{(.*)\}$", fact)
    if not m:
        return None
    sep = ", " if m.group(1).startswith("enum ") else "; "
    return m.group(1), m.group(2), [x for x in m.group(3).split(sep) if x]


def grown(old: str, new: str, name: str, open_enums: set[str]) -> bool:
    """Whether 'new' only adds to 'old' as design section 4 allows."""
    po, pn = members_of(old), members_of(new)
    if not po or not pn or po[0] != pn[0]:
        return False
    if po[0].startswith("enum "):
        opened = bool({name, po[0], po[0].removeprefix("enum ").strip("<>")} & open_enums)
        return opened and po[1] == pn[1] and set(po[2]) < set(pn[2])
    sized = bool(po[2]) and po[2][0].startswith(STRUCT_SIZE + "@0:")
    return sized and len(pn[2]) > len(po[2]) and pn[2][:len(po[2])] == po[2]


def classify(old: dict, new: dict, open_enums: set[str]) -> tuple[list[str], list[str]]:
    """(additions, breaks) from old facts to new."""
    adds, breaks = [], []
    for kind in KINDS:
        o, n = old.get(kind, {}), new.get(kind, {})
        for name in sorted(set(o) | set(n)):
            if name not in n:
                breaks.append(f"{kind[:-1]} {name} removed")
            elif name not in o:
                adds.append(f"{kind[:-1]} {name} added")
            elif o[name] != n[name]:
                line = f"{kind[:-1]} {name}: {o[name]} -> {n[name]}"
                (adds if grown(o[name], n[name], name, open_enums) else breaks).append(line)
    return adds, breaks


def revision() -> int:
    m = REVISION_RE.search(REVISION_RS.read_text(encoding="utf-8"))
    if not m:
        raise Refusal(f"{REVISION_RS.relative_to(ROOT)} states no WZ_CAPI_PICO_ABI_REVISION")
    return int(m.group(1))


def baseline_path(arm: str, target: str) -> pathlib.Path:
    return BASELINES / f"{arm}--{target}.json"


def load(path: pathlib.Path) -> dict | None:
    return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else None


def judge_write(old: dict | None, facts: dict, rev: int, reason: str | None) -> tuple[dict, list[str]]:
    """The baseline --write makes from 'facts', and the refusals that keep it from writing."""
    if old is None:
        return {"format": FORMAT, "version": FORMAT_VERSION, "revision": rev, "frozen": False,
                "open_enums": sorted(OPEN_ENUMS), "changes": [], **facts}, []
    adds, breaks = classify(old, facts, set(old.get("open_enums", [])))
    refusals = []
    if adds and rev <= old["revision"]:
        refusals.append(f"{len(adds)} addition(s) but WZ_CAPI_PICO_ABI_REVISION is {rev}, as the "
                        f"baseline records: move it; first: {adds[0]}")
    if breaks and old.get("frozen"):
        refusals.append(f"{len(breaks)} break(s) of a frozen ABI; first: {breaks[0]}")
    elif breaks and not reason:
        refusals.append(f"{len(breaks)} break(s) need --reason; first: {breaks[0]}")
    doc = dict(old, revision=rev, open_enums=sorted(set(old.get("open_enums", [])) | OPEN_ENUMS),
               **facts)
    if breaks and reason:
        doc["changes"] = [*old.get("changes", []), {"revision": rev, "reason": reason, "breaks": breaks}]
    return doc, refusals


def judge_history(before: dict | None, after: dict) -> list[str]:
    """A committed baseline's own change, judged as --write judges one."""
    if before is None:
        return []
    if before.get("frozen") and not after.get("frozen"):
        return ["a frozen baseline was unfrozen"]
    if set(before.get("open_enums", [])) - set(after.get("open_enums", [])):
        return ["an open enum was closed"]
    new_changes = after.get("changes", [])[len(before.get("changes", [])):]
    reason = new_changes[-1].get("reason") if new_changes else None
    facts = {k: after.get(k, {}) for k in KINDS}
    return judge_write(before, facts, after.get("revision", 0), reason)[1]


def committed(path: pathlib.Path, rev: str) -> dict | None:
    rel = path.relative_to(ROOT).as_posix()
    done = subprocess.run(["git", "show", f"{rev}:{rel}"], cwd=ROOT, capture_output=True, text=True)
    return json.loads(done.stdout) if done.returncode == 0 else None


def merge_base() -> str | None:
    done = subprocess.run(["git", "merge-base", "HEAD", "origin/main"], cwd=ROOT,
                          capture_output=True, text=True)
    return done.stdout.strip() if done.returncode == 0 else None


def compiler() -> str | None:
    """Why the pinned compiler cannot judge here, or None when it can. A zig of another version is a
    refusal, not a deferral: its reading of the headers is not the baseline's."""
    if not shutil.which(ZIG) or not shutil.which("readelf"):
        return (f"zig {ZIG_VERSION} and readelf are not both on this machine "
                "(scripts/provision-zig.sh installs the compiler)")
    done = subprocess.run([ZIG, "version"], capture_output=True, text=True)
    if done.stdout.strip() != ZIG_VERSION:
        raise Refusal(f"zig {done.stdout.strip()} is not the pinned {ZIG_VERSION}")
    return None


def interpreter() -> str | None:
    """Why the arms cannot be resolved here, or None when they can: they are resolved by the one
    pinned Kconfig interpreter."""
    import wz_config

    if wz_config.kconfiglib_module() is not None:
        return None
    return "kconfiglib is absent, so no arm resolves (scripts/provision-kconfiglib.sh)"


def pairs() -> list[tuple[str, dict, str, bool | None, str]]:
    """Every arm and target, with whether the arm is held there and why not."""
    return [(arm, spec, target, *held_on(spec["on"], target))
            for arm, spec in arms().items() for target in TARGETS]


def probe_all(jobs: list[tuple[str, dict, str]]) -> dict[tuple[str, str], dict]:
    """The facts of every (arm, target) in `jobs`. Each probe is its own compiler runs in its own
    directory and its own reading of their output, so they run side by side in processes (the
    reading is Python, which threads would serialise); a probe that fails raises here as it
    would alone."""
    with concurrent.futures.ProcessPoolExecutor(max_workers=min(len(jobs), os.cpu_count() or 1)
                                                or 1) as pool:
        futures = {(arm, target): pool.submit(probe, spec["header"], target)
                   for arm, spec, target in jobs}
        return {key: future.result() for key, future in futures.items()}


def undeclared_enums(base: dict, declared: frozenset) -> list[str]:
    """Each enum's openness is declared by the gate, never left to a default: a baseline that records
    another open set, or an enum of the headers outside the declared set, is a finding."""
    found = []
    if set(base.get("open_enums", [])) != declared:
        found.append(f"records open enums {sorted(base.get('open_enums', []))}, the gate declares "
                     f"{sorted(declared)}: rewrite it with --write")
    enums = {k.removeprefix("enum ").strip("<>") for k, v in base.get("types", {}).items()
             if v.startswith("enum ")}
    found += [f"enum {e} is declared by the headers and is not declared open or closed: add it to "
              "OPEN_ENUMS" for e in sorted(enums - declared)]
    return found


def cmd_check(against: str | None) -> int:
    rev = revision()
    findings, deferred, expected, frozen = [], [], set(), False
    why_not = compiler()
    since = against or merge_base()
    no_arms = interpreter()
    if REQUIRED and (why_not or no_arms):
        raise Refusal(f"required (WZ_C0_REQUIRE or WZ_KCONFIG_REQUIRE set) but {no_arms or why_not}")
    if no_arms:
        print(f"capi_abi_baseline_gate: DEFERRED every arm: {no_arms} (not a pass)")
        return 0
    every = pairs()
    facts = {} if why_not else probe_all([(arm, spec, target)
                                          for arm, spec, target, held, _ in every if held])
    for arm, spec, target, held, reason in every:
        path = baseline_path(arm, target)
        if held is False:
            continue
        if held is None:
            deferred.append(f"{arm} on {target}: not judged, {reason}")
            continue
        expected.add(path.name)
        base = load(path)
        if base is None:
            findings.append(f"{path.relative_to(ROOT)}: no baseline for arm {arm} on {target}")
            continue
        frozen = frozen or bool(base.get("frozen"))
        findings += [f"{path.name}: {line}" for line in undeclared_enums(base, OPEN_ENUMS)]
        if base.get("revision") != rev:
            findings.append(f"{path.name}: records revision {base.get('revision')}, the source "
                            f"states {rev}: rewrite it with --write")
        if since:
            findings += [f"{path.name} since {since[:10]}: {r}"
                         for r in judge_history(committed(path, since), base)]
        if why_not:
            deferred.append(f"{arm} on {target}: {why_not}")
            continue
        adds, breaks = classify(base, facts[(arm, target)], set(base.get("open_enums", [])))
        findings += [f"{path.name}: {line}" for line in breaks[:20]]
        if len(breaks) > 20:
            findings.append(f"{path.name}: {len(breaks) - 20} more break(s)")
        if adds:
            findings.append(f"{path.name}: {len(adds)} addition(s) the baseline does not record "
                            f"(first: {adds[0]}); move the revision and --write")
    if facts:
        findings += cxx_findings(every, facts, deferred)
    if frozen and any("not judged" in line for line in deferred):
        findings.append("a baseline is frozen while a target is not judged: a frozen ABI holds every "
                        "platform it ships on")
    if BASELINES.is_dir():
        findings += [f"{p.name}: a baseline of no arm and target this gate holds"
                     for p in sorted(BASELINES.glob("*.json")) if p.name not in expected]
    for line in deferred:
        print(f"capi_abi_baseline_gate: DEFERRED {line} (not a pass)")
    for line in findings:
        print(f"capi_abi_baseline_gate: FAIL {line}")
    if findings:
        return 1
    print(f"capi_abi_baseline_gate: PASS revision {rev}, {len(expected)} baseline(s), "
          f"{len(deferred)} deferred")
    return 0


def cxx_findings(every: list, facts: dict, deferred: list[str]) -> list[str]:
    """The C++ linkage findings of every arm held on CXX_TARGET, over the functions its C probe
    accepted there; an arm not held there leaves its linkage unread, which is said in 'deferred'."""
    held = {arm: spec for arm, spec, target, _, _ in every if (arm, target) in facts}
    jobs = [(arm, spec["header"], sorted(facts[(arm, CXX_TARGET)]["functions"]))
            for arm, spec in held.items() if (arm, CXX_TARGET) in facts]
    deferred += [f"{arm}: C++ linkage unread, the arm is not held on {CXX_TARGET}"
                 for arm in sorted(held) if (arm, CXX_TARGET) not in facts]
    found = []
    for arm, lines in linkage_all(jobs).items():
        found += [f"{arm} as C++ on {CXX_TARGET}: {line}" for line in lines[:20]]
        if len(lines) > 20:
            found.append(f"{arm} as C++ on {CXX_TARGET}: {len(lines) - 20} more finding(s)")
    if jobs and not found:
        print(f"capi_abi_baseline_gate: C++ linkage of {len(jobs)} arm(s) on {CXX_TARGET}: every "
              "public function links by its C name")
    return found


def cmd_freeze() -> int:
    """Marks every baseline frozen: from then on --write and --check refuse every change that is
    not an addition, and a baseline cannot be unfrozen. Only from a tree that --check passes with
    every pair judged (no deferral), since a freeze holds every platform the library ships on."""
    if compiler() or interpreter():
        print(f"capi_abi_baseline_gate: NOT FROZEN: {compiler() or interpreter()}")
        return 1
    if cmd_check(None) != 0:
        print("capi_abi_baseline_gate: NOT FROZEN: --check does not pass")
        return 1
    paths = sorted(BASELINES.glob("*.json"))
    for path in paths:
        doc = load(path)
        doc["frozen"] = True
        path.write_text(json.dumps(doc, indent=1) + "\n", encoding="utf-8")
    print(f"capi_abi_baseline_gate: froze {len(paths)} baseline(s) at revision {revision()}")
    return 0


def cmd_write(reason: str | None) -> int:
    rev = revision()
    BASELINES.mkdir(parents=True, exist_ok=True)
    refusals, written = [], 0
    why_not = compiler()
    every = pairs()
    facts = {} if why_not else probe_all([(arm, spec, target)
                                          for arm, spec, target, held, _ in every if held])
    for arm, spec, target, held, why_held in every:
        if not held:
            if held is None:
                print(f"capi_abi_baseline_gate: not written for {arm} on {target}: {why_held}")
            continue
        if why_not:
            refusals.append(f"{arm} on {target}: {why_not}")
            continue
        path = baseline_path(arm, target)
        doc, why = judge_write(load(path), facts[(arm, target)], rev, reason)
        if why:
            refusals += [f"{path.name}: {w}" for w in why]
            continue
        path.write_text(json.dumps(doc, indent=1) + "\n", encoding="utf-8")
        written += 1
    for line in refusals:
        print(f"capi_abi_baseline_gate: NOT WRITTEN {line}")
    print(f"capi_abi_baseline_gate: wrote {written} baseline(s)")
    return 1 if refusals else 0


# ---------------------------------------------------------------------------------------------
# Selftest

SELFTEST_INCLUDES = """
#include <stddef.h>
#include <stdint.h>
"""
SELFTEST_DECLS = """typedef struct z_sized_t { size_t struct_size; int32_t a; } z_sized_t;
typedef struct z_plain_t { int32_t a; int32_t b; } z_plain_t;
typedef enum z_open_e { Z_OPEN_A = 0, Z_OPEN_B = 1 } z_open_e;
typedef enum z_closed_e { Z_CLOSED_A = 0 } z_closed_e;
#define Z_LIMIT 16
#define Z_NAME "name"
int z_take(const z_sized_t *in, z_plain_t out);
"""
SELFTEST_HEADER = SELFTEST_INCLUDES + SELFTEST_DECLS
# Prototypes whose qualifiers C writes after a star, as the shipped headers declare two of them,
# and an anonymous struct named by its typedef alone.
SELFTEST_SPELLING = SELFTEST_INCLUDES + """const char *z_time_now_as_str(char *const buf, unsigned long buflen);
int zext_config_key_ids(void *config, const uint16_t *ids, const char *const *keys, size_t count);
typedef struct { int32_t a; } z_anon_t;
int z_anon_take(z_anon_t in);
"""


def selftest_dies(struct_name: str | None) -> dict[int, dict]:
    """A struct at offset 1 and the typedef z_bytes_t that names it, as readelf's DIEs: with
    'struct_name' the struct carries that name, as a Windows target writes an anonymous one."""
    struct = {"tag": "DW_TAG_structure_type", "attrs": {"DW_AT_byte_size": "8"}, "children": [],
              "off": 1}
    if struct_name:
        struct["attrs"]["DW_AT_name"] = struct_name
    typedef = {"tag": "DW_TAG_typedef", "attrs": {"DW_AT_name": "z_bytes_t", "DW_AT_type": "<0x1>"},
               "children": [], "off": 2}
    return {1: struct, 2: typedef}


# The fixture's declarations as the shipped headers declare theirs for C++.
SELFTEST_LINKED = (SELFTEST_INCLUDES + '#ifdef __cplusplus\nextern "C" {\n#endif\n' + SELFTEST_DECLS
                   + "#ifdef __cplusplus\n}\n#endif\n")


def selftest_facts(header: str) -> dict:
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        (work / "probe_head.c").write_text(header, encoding="utf-8")
        return probe_in(work, TARGETS["x86_64-linux-gnu"]["flags"], [], [str(work.resolve())])


def selftest_linkage(header: str) -> list[str]:
    """The C++ linkage findings of a fixture header, over the functions its C probe accepts."""
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        (work / "probe_head.c").write_text(header, encoding="utf-8")
        facts = probe_in(work, TARGETS[CXX_TARGET]["flags"], [], [str(work.resolve())])
        return linkage_in(work, [], sorted(facts["functions"]))


def cmd_selftest() -> int:
    failures = []

    def expect(label: str, ok: bool) -> None:
        if not ok:
            failures.append(label)

    expect("an anonymous struct is keyed by its typedef on every target",
           Model(selftest_dies(None)).label(1) == "struct <z_bytes_t>"
           and Model(selftest_dies("z_bytes_t")).label(1) == "struct <z_bytes_t>")
    expect("a struct of a tag no typedef shares is keyed by its tag",
           Model(selftest_dies("z_tag_s")).label(1) == "struct z_tag_s")
    why_not = compiler()
    if REQUIRED and why_not:
        raise Refusal(f"required (WZ_C0_REQUIRE or WZ_KCONFIG_REQUIRE set) but {why_not}")
    if why_not:
        for label in failures:
            print(f"capi_abi_baseline_gate selftest: FAIL {label}")
        if failures:
            return 1
        print(f"capi_abi_baseline_gate selftest: SKIP {why_not} (not a pass)")
        return 0
    spelled = selftest_facts(SELFTEST_SPELLING)
    expect("a const pointer parameter is spelled with its const after the star",
           spelled["functions"].get("z_time_now_as_str")
           == "const char * z_time_now_as_str(char *const, unsigned long)")
    expect("a pointer to const pointers to const char is spelled as C writes it",
           spelled["functions"].get("zext_config_key_ids")
           == "int zext_config_key_ids(void *, const uint16_t *, const char *const *, size_t)")
    expect("an anonymous struct passed by value is frozen under its typedef's key",
           "struct <z_anon_t>" in spelled["types"]
           and spelled["types"].get("z_anon_t") == "typedef z_anon_t = struct <z_anon_t>")
    first = selftest_facts(SELFTEST_HEADER)
    expect("the function was read", first["functions"].get("z_take")
           == "int z_take(const z_sized_t *, z_plain_t)")
    expect("the struct passed by value was frozen", "z_plain_t" in first["types"])
    expect("the integer macro was read as a value", first["macros"].get("Z_LIMIT") == "= 16")
    expect("the text macro was kept by its text", first["macros"].get("Z_NAME") == 'text "name"')
    base, why = judge_write(None, first, 1, None)
    expect("a first baseline is written", not why)
    base["open_enums"] = ["z_open_e"]

    def refused(header: str, rev: int = 2, reason: str | None = None, frozen: bool = False) -> bool:
        return bool(judge_write(dict(base, frozen=frozen), selftest_facts(header), rev, reason)[1])

    def swap(old: str, new: str) -> str:
        assert old in SELFTEST_HEADER, old
        return SELFTEST_HEADER.replace(old, new)

    expect("an unchanged header is clean", not refused(SELFTEST_HEADER, 1))
    added = SELFTEST_HEADER + "int z_more(void);\n"
    expect("an addition without a revision move is refused", refused(added, 1))
    expect("an addition with a revision move is clean", not refused(added))
    expect("a member appended to a sized struct is an addition",
           not refused(swap("int32_t a; } z_sized_t", "int32_t a; int32_t b; } z_sized_t")))
    expect("a middle member of a sized struct is a break",
           refused(swap("size_t struct_size; int32_t a;", "size_t struct_size; int32_t m; int32_t a;")))
    plain = swap("int32_t b; } z_plain_t", "int32_t b; int32_t c; } z_plain_t")
    expect("a member appended to a plain struct is a break", refused(plain))
    expect("a break with a reason before the freeze is accepted", not refused(plain, reason="fixture"))
    expect("a break of a frozen ABI is refused with a reason", refused(plain, reason="fixture", frozen=True))
    expect("a changed prototype is a break",
           refused(swap("z_plain_t out);", "z_plain_t *out);")))
    gone = swap("int z_take(const z_sized_t *in, z_plain_t out);", "")
    expect("a removed function is a break", refused(gone))
    expect("a value added to an open enum is an addition",
           not refused(swap("Z_OPEN_B = 1 }", "Z_OPEN_B = 1, Z_OPEN_C = 2 }")))
    expect("a value added to a closed enum is a break",
           refused(swap("Z_CLOSED_A = 0 }", "Z_CLOSED_A = 0, Z_CLOSED_B = 1 }")))
    expect("a renumbered enumerator is a break", refused(swap("Z_OPEN_B = 1 }", "Z_OPEN_B = 7 }")))
    expect("a changed macro value is a break", refused(swap("#define Z_LIMIT 16", "#define Z_LIMIT 32")))
    expect("a changed text macro is a break", refused(swap('"name"', '"other"')))
    edited = dict(base, revision=2, **selftest_facts(gone))
    expect("a hand-edited baseline that dropped a function is refused", judge_history(base, edited) != [])
    reasoned = dict(edited, changes=[{"revision": 2, "reason": "fixture", "breaks": []}])
    expect("a committed break with its reason is accepted", judge_history(base, reasoned) == [])
    expect("unfreezing is refused", judge_history(dict(base, frozen=True), dict(base, frozen=False)) != [])
    expect("closing an open enum is refused", judge_history(base, dict(base, open_enums=[])) != [])
    enum_keys = [k for k, v in base["types"].items() if v.startswith("enum ")]
    expect("the fixture declares two enums", len(enum_keys) == 2)
    expect("an enum the gate does not declare is a finding",
           len(undeclared_enums(base, frozenset({"z_open_e"}))) == 1)
    expect("a baseline recording another open set is a finding",
           undeclared_enums(dict(base, open_enums=[]), frozenset({"z_open_e"})) != [])
    inline = "static inline int z_inline(void) { return 1; }\n"
    expect("a header with C linkage links every function by its C name",
           selftest_linkage(SELFTEST_LINKED + inline) == [])
    unlinked = selftest_linkage(SELFTEST_HEADER + inline)
    expect("a function outside extern \"C\" is a finding by its name, a static inline is not",
           len(unlinked) == 1 and unlinked[0].startswith("z_take: declared without C linkage")
           and "_Z6z_take" in unlinked[0])
    c_only = selftest_linkage(SELFTEST_LINKED.replace("#endif\ntypedef", "#endif\n"
                                                      "int z_only_c(int *restrict p);\ntypedef"))
    expect("a header only C reads is a C++ compile finding",
           len(c_only) == 1 and c_only[0].startswith("the headers do not compile as C++"))
    expect("a mangled symbol names its function",
           mangled_function("_Z6z_takePK9z_sized_t9z_plain_t") == "z_take"
           and mangled_function("_ZL8z_inlinev") == "z_inline"
           and mangled_function("z_take") is None)
    for label in failures:
        print(f"capi_abi_baseline_gate selftest: FAIL {label}")
    if failures:
        return 1
    print("capi_abi_baseline_gate selftest: PASS")
    return 0


def main(argv: list[str]) -> int:
    args = list(argv)
    try:
        if not args or args[0] in ("--check", "--against"):
            against = args[args.index("--against") + 1] if "--against" in args else None
            return cmd_check(against)
        if args == ["--freeze"]:
            return cmd_freeze()
        if args[0] == "--write":
            return cmd_write(args[args.index("--reason") + 1] if "--reason" in args else None)
        if args[0] == "--selftest":
            return cmd_selftest()
    except Refusal as err:
        print(f"capi_abi_baseline_gate: FAIL {err}")
        return 1
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
