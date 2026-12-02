#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""debt-capi-surface-not-frozen -- the pico C ABI held to a committed baseline.

Design: docs/design/capi-abi-baseline.md. What a C program compiled against the shipped headers
depends on -- the prototypes of the functions it calls, the layouts of the types it allocates or
passes, the values it compiles in -- is read from DWARF of a probe object: the shipped headers
(zenoh-pico.h through the config.h of the library's arm, and zext.h) compiled by each target's C
compiler with -g. No fact is parsed out of header text, because a header's layout is not in its
text: it is a compiler's reading of the text for one data model.

    --check              compare every arm and target with its baseline (also with no argument)
    --write [--reason R] rewrite the baselines from the headers (an author's act; see below)
    --against REV        with --check: judge the committed baselines' own change since REV
                         (default: the merge base with origin/main), so a hand-edited baseline is
                         judged as the headers are
    --selftest           every class of change on fixture headers

## The population

Public names: functions and types whose name starts with z_, zp_ or zext_, and macros starting
with Z_, ZP_ or ZEXT_, declared in the shipped include trees. Every type a public type or a
public prototype holds by value is frozen with it, whatever its name, because a program that
allocates the public type allocates it too. A pointer freezes only its pointee's name.

## What may change (design section 4)

ADDITIONS: a new function, type or macro; an enumerator added to an enum the baseline lists as
open; a member appended to a sized struct (first member 'size_t struct_size').
BREAKS: everything else that differs.

--write refuses additions unless WZ_CAPI_PICO_ABI_REVISION has moved past the revision the baseline
records, and refuses breaks unless the baseline is not frozen and --reason names why (kept in the
baseline's changes list). --check refuses a baseline that no longer matches the headers, a baseline
whose revision is not the source's, and a committed baseline change that --write would have refused.
"""
from __future__ import annotations

import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts" / "lib"))

PICO_INCLUDE = ROOT / "vendor" / "zenoh-pico" / "include"
EXT_INCLUDE = ROOT / "crates" / "wz-capi-core" / "include"
BASELINES = ROOT / "docs" / "abi" / "capi-pico"
REVISION_RS = ROOT / "crates" / "wz-capi-pico" / "src" / "revision.rs"
REVISION_RE = re.compile(r"WZ_CAPI_PICO_ABI_REVISION\s*:\s*u32\s*=\s*(\d+)")
FORMAT = "wz-capi-abi-baseline"
FORMAT_VERSION = 1

# Each target: its compiler and flags, the binutils that reads its object, and the platform macro
# zenoh-pico's headers select their system types by. The MinGW compiler lays out structs as MSVC
# does once -mms-bitfields is given; it is given rather than assumed (design section 3).
TARGETS = {
    "x86_64-linux-gnu": {"cc": ["gcc"], "objdump": "objdump", "platform": "ZENOH_LINUX"},
    "aarch64-linux-gnu": {"cc": ["aarch64-linux-gnu-gcc"], "objdump": "aarch64-linux-gnu-objdump",
                          "platform": "ZENOH_LINUX"},
    "x86_64-windows": {"cc": ["x86_64-w64-mingw32-gcc", "-mms-bitfields"],
                       "objdump": "x86_64-w64-mingw32-objdump", "platform": "ZENOH_WINDOWS"},
}
FN_PREFIXES = ("z_", "zp_", "zext_")
MACRO_PREFIXES = ("Z_", "ZP_", "ZEXT_")
STRUCT_SIZE = "struct_size"
KINDS = ("functions", "types", "macros")


class Refusal(Exception):
    pass


# ---------------------------------------------------------------------------------------------
# Arms

def arms() -> dict[str, str]:
    """Each pico-ABI arm the package script can build, with its rendered config.h."""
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
            out[name] = pk.arm_header(decl, build["features"], build["env"])
        except pk.Refusal as err:
            raise Refusal(f"arm {name} does not resolve: {err}") from err
    return out


# ---------------------------------------------------------------------------------------------
# The probe

def run(cmd: list[str], cwd: pathlib.Path) -> str:
    done = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if done.returncode != 0:
        raise Refusal(f"{' '.join(cmd[:2])} failed: {done.stderr.strip()[:400]}")
    return done.stdout


def in_shipped(path: str, dirs: list[str]) -> bool:
    p = os.path.realpath(path)
    return any(p == d or p.startswith(d + os.sep) for d in dirs)


AUX_RE = re.compile(r"^/\* (.+?):\d+:[A-Za-z]+ \*/ .*?\b([A-Za-z_]\w*) \(")


def declarations(cc: list[str], flags: list[str], work: pathlib.Path, dirs: list[str]):
    """Public functions and object-like macros the shipped headers declare. The functions are
    the compiler's own list ('-aux-info': every function the translation unit declares, with the
    file that declares it), so a typedef of a function type or a macro of a call is never taken
    for one; the macros come from 'cc -E -dD', each attributed to the file its line marker names."""
    run([*cc, "-fsyntax-only", "-w", f"-aux-info", "probe.aux", *flags, "probe_head.c"], work)
    functions, macros = set(), {}
    for line in (work / "probe.aux").read_text(encoding="utf-8").splitlines():
        m = AUX_RE.match(line)
        if m and m.group(2).startswith(FN_PREFIXES) and in_shipped(os.path.join(work, m.group(1)), dirs):
            functions.add(m.group(2))
    text = run([*cc, "-E", "-dD", *flags, "probe_head.c"], work)
    current = ""
    for line in text.splitlines():
        if line.startswith("# ") and '"' in line:
            current = os.path.join(work, line.split('"')[1])
            continue
        if not in_shipped(current, dirs):
            continue
        if line.startswith("#define "):
            m = re.match(r"#define\s+([A-Za-z_]\w*)(\(?)\s*(.*)", line)
            if m and not m.group(2) and m.group(1).startswith(MACRO_PREFIXES):
                macros[m.group(1)] = " ".join(m.group(3).split())
            continue
    return functions, macros


def probe_source(functions: set[str], ints: dict[str, str]) -> str:
    lines = ['#include "probe_head.c"', "void *const wz_abi_probe_fns[] = {"]
    lines += [f"    (void *)&{f}," for f in sorted(functions)]
    lines.append("    0};")
    lines += [f"enum {{ wz_abi_m_{name} = ({name}) }};" for name in sorted(ints)]
    return "\n".join(lines) + "\n"


def compile_probe(cc, flags, work, functions, macros):
    """Compile the probe. A name that is no function (a macro of a call, a type) and a macro that
    is no integer constant are dropped where the compiler refuses them, and the probe is compiled
    again; a dropped macro is kept by its text."""
    functions = set(functions)
    ints = {k: v for k, v in macros.items() if v}
    texts = {k: v for k, v in macros.items() if not v}
    for _ in range(12):
        (work / "probe.c").write_text(probe_source(functions, ints), encoding="utf-8")
        done = subprocess.run([*cc, "-c", "-g", "-O0", "-w", "-fno-eliminate-unused-debug-types",
                               *flags, "probe.c", "-o", "probe.o"], cwd=work, capture_output=True,
                              text=True)
        if done.returncode == 0:
            return work / "probe.o", functions, ints, texts
        src = (work / "probe.c").read_text(encoding="utf-8").splitlines()
        dropped = 0
        for n in sorted(set(int(x) for x in re.findall(r"probe\.c:(\d+):", done.stderr))):
            line = src[n - 1] if 0 < n <= len(src) else ""
            fn = re.search(r"\(void \*\)&(\w+)", line)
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


def attr_value(raw: str) -> str:
    if raw.startswith("(") and "): " in raw:
        return raw.rsplit("): ", 1)[1].strip()
    return raw.strip()


def read_dies(objdump: str, obj: pathlib.Path) -> dict[int, dict]:
    text = run([objdump, "--dwarf=info", str(obj)], obj.parent)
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
        # anonymous types of one size never share a key.
        self.typedef_of: dict[int, str] = {}
        for d in dies.values():
            target = ref(d["attrs"].get("DW_AT_type"))
            if d["tag"] == "DW_TAG_typedef" and target is not None:
                self.typedef_of.setdefault(target, d["attrs"].get("DW_AT_name", ""))

    def of(self, die: dict) -> int | None:
        return ref(die["attrs"].get("DW_AT_type"))

    def label(self, off: int) -> str | None:
        """The key a struct, union or enum is recorded under; None for one no name reaches,
        which is spelled in full where it is used."""
        d = self.dies[off]
        kw, name = TAG_KW[d["tag"]], d["attrs"].get("DW_AT_name")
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
            return QUALIFIERS[tag] + self.spell(self.of(d), by_value)
        if tag == "DW_TAG_restrict_type":
            return self.spell(self.of(d), by_value) + " restrict"
        if tag == "DW_TAG_pointer_type":
            target = self.of(d)
            if target is not None and self.dies[target]["tag"] == "DW_TAG_subroutine_type":
                return self.subroutine(target)
            return self.spell(target, by_value=False) + " *"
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

    def subroutine(self, off: int) -> str:
        d = self.dies[off]
        return f"{self.spell(self.of(d))} (*)({self.params(d)})"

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
        if d["tag"] == "DW_TAG_subprogram" and name in functions:
            fns[name] = f"{model.spell(model.of(d))} {name}({model.params(d)})"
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


def probe_in(work: pathlib.Path, cc: list[str], objdump: str, flags: list[str], dirs: list[str]) -> dict:
    functions, macros = declarations(cc, flags, work, dirs)
    obj, functions, ints, texts = compile_probe(cc, flags, work, functions, macros)
    return facts_of(read_dies(objdump, obj), functions, ints, texts)


def probe(arm_header: str, target: str) -> dict:
    spec = TARGETS[target]
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        overlay = work / "overlay"
        (overlay / "zenoh-pico").mkdir(parents=True)
        (overlay / "zenoh-pico" / "config.h").write_text(arm_header, encoding="utf-8")
        flags = [f"-D{spec['platform']}", "-std=gnu11", f"-I{overlay}", f"-I{PICO_INCLUDE}",
                 f"-I{EXT_INCLUDE}"]
        (work / "probe_head.c").write_text('#include "zenoh-pico.h"\n#include "zext.h"\n',
                                           encoding="utf-8")
        dirs = [str(d.resolve()) for d in (overlay, PICO_INCLUDE, EXT_INCLUDE)]
        return probe_in(work, spec["cc"], spec["objdump"], flags, dirs)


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
                "open_enums": [], "changes": [], **facts}, []
    adds, breaks = classify(old, facts, set(old.get("open_enums", [])))
    refusals = []
    if adds and rev <= old["revision"]:
        refusals.append(f"{len(adds)} addition(s) but WZ_CAPI_PICO_ABI_REVISION is {rev}, as the "
                        f"baseline records: move it; first: {adds[0]}")
    if breaks and old.get("frozen"):
        refusals.append(f"{len(breaks)} break(s) of a frozen ABI; first: {breaks[0]}")
    elif breaks and not reason:
        refusals.append(f"{len(breaks)} break(s) need --reason; first: {breaks[0]}")
    doc = dict(old, revision=rev, **facts)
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


def available(target: str) -> bool:
    spec = TARGETS[target]
    return bool(shutil.which(spec["cc"][0]) and shutil.which(spec["objdump"]))


def cmd_check(against: str | None) -> int:
    rev = revision()
    findings, deferred, expected = [], [], set()
    since = against or merge_base()
    for arm, header in arms().items():
        for target in TARGETS:
            path = baseline_path(arm, target)
            expected.add(path.name)
            base = load(path)
            if base is None:
                findings.append(f"{path.relative_to(ROOT)}: no baseline for arm {arm} on {target}")
                continue
            if base.get("revision") != rev:
                findings.append(f"{path.name}: records revision {base.get('revision')}, the source "
                                f"states {rev}: rewrite it with --write")
            if since:
                findings += [f"{path.name} since {since[:10]}: {r}"
                             for r in judge_history(committed(path, since), base)]
            if not available(target):
                deferred.append(f"{arm} on {target}: {TARGETS[target]['cc'][0]} is not on this machine")
                continue
            adds, breaks = classify(base, probe(header, target), set(base.get("open_enums", [])))
            findings += [f"{path.name}: {line}" for line in breaks[:20]]
            if len(breaks) > 20:
                findings.append(f"{path.name}: {len(breaks) - 20} more break(s)")
            if adds:
                findings.append(f"{path.name}: {len(adds)} addition(s) the baseline does not record "
                                f"(first: {adds[0]}); move the revision and --write")
    if BASELINES.is_dir():
        findings += [f"{p.name}: a baseline of no arm the package script builds"
                     for p in sorted(BASELINES.glob("*.json")) if p.name not in expected]
    for line in deferred:
        print(f"capi_abi_baseline_gate: DEFERRED {line} (not a pass; the hosted lane judges it)")
    for line in findings:
        print(f"capi_abi_baseline_gate: FAIL {line}")
    if findings:
        return 1
    print(f"capi_abi_baseline_gate: PASS revision {rev}, {len(expected)} baseline(s), "
          f"{len(deferred)} deferred")
    return 0


def cmd_write(reason: str | None) -> int:
    rev = revision()
    BASELINES.mkdir(parents=True, exist_ok=True)
    refusals, written = [], 0
    for arm, header in arms().items():
        for target in TARGETS:
            if not available(target):
                refusals.append(f"{arm} on {target}: {TARGETS[target]['cc'][0]} is not on this machine")
                continue
            path = baseline_path(arm, target)
            doc, why = judge_write(load(path), probe(header, target), rev, reason)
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

SELFTEST_HEADER = """
#include <stddef.h>
#include <stdint.h>
typedef struct z_sized_t { size_t struct_size; int32_t a; } z_sized_t;
typedef struct z_plain_t { int32_t a; int32_t b; } z_plain_t;
typedef enum z_open_e { Z_OPEN_A = 0, Z_OPEN_B = 1 } z_open_e;
typedef enum z_closed_e { Z_CLOSED_A = 0 } z_closed_e;
#define Z_LIMIT 16
#define Z_NAME "name"
int z_take(const z_sized_t *in, z_plain_t out);
"""


def selftest_facts(header: str) -> dict:
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        (work / "probe_head.c").write_text(header, encoding="utf-8")
        return probe_in(work, ["gcc"], "objdump", [], [str(work.resolve())])


def cmd_selftest() -> int:
    failures = []

    def expect(label: str, ok: bool) -> None:
        if not ok:
            failures.append(label)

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
