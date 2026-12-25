#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3440 (no register item) -- a drop-in header carries upstream's symbols only; wz's own are zext_.

Drop-in and extension are separate namespaces: a drop-in header declares only what its upstream
header declares, and a door wz has and upstream does not is `zext_*`, declared in `zext.h`.
Then "drop-in" is a claim a compiler can check: a program that includes the drop-in header and
not `zext.h` is portable to the upstream library, and one that needs `zext.h` says so.

    --check         check (also with no argument, the spelling the hook and run-ci.sh use)
    --selftest      every refusal on a fixture

## What is compared

DROP-IN   the functions `crates/wz-capi-pico/include/wz_capi_pico.h` declares: wz's own
          spelling of zenoh-pico's header, which a C program may compile against instead of
          upstream's.
UPSTREAM  the functions zenoh-pico's own header declares at the pinned source
          (`vendor/zenoh-pico/include/zenoh-pico.h`), after the preprocessor: pico generates
          most of its owned-type functions with macros, so a text search of its headers misses
          them (measured: five of the drop-in's names). Its `config.h` is rendered here from the
          pinned `config.h.in` with the defaults its `CMakeLists.txt` sets, so no build tree is
          needed, and the header is read under three configurations whose union is the set:
          upstream's defaults, every switch on, and every switch on but single-threaded (the
          thread switch changes which functions exist rather than adding some).
EXT       the functions `crates/wz-capi-port/include/zext.h` declares through the `zext/`
          headers it includes (`ext_headers`), every one `zext_*`. Most of them stand under a
          switch (`ZEXT_FEATURE_*`, `Z_FEATURE_*`) a program reads from the `zenoh-pico/config.h`
          it includes first, so the headers are read after each config.h an arm holds, as the ABI
          gate reads the arms (`capi_abi_baseline_gate.arms`), and once more after one that turns
          on every switch their text names: a declaration no arm holds yet is held too. Only the
          lines of the extension headers are read, not the system headers they include. The
          markers the declarations carry (`ZEXT_API`, `ZEXT_CALL`) are defined in `zext/api.h`
          alone, and the preprocessor reads them from there as a Linux build does.

A switch whose header needs a library the pinned source does not carry is left off in the
all-on configuration, and is listed with the reason. The list is held too: a switch on it that
now preprocesses is a finding, since leaving it off would hide its functions from the set.

zenoh-c has no drop-in header of wz's: a program includes upstream's `zenoh.h`, and
`crates/wz-capi-c/include/wz_capi_c.h` declares only wz's own doors (`capi_c_wz_door_header.py`).
Those doors keep the `wz_capi_c_` prefix they were published with; moving them to `zext_`
is a change a consumer must be told of first.

An empty set on either side fails: a reader that stopped matching reads as a header with
nothing outside upstream.
"""

from __future__ import annotations

import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import upstream_switch_map as usm  # noqa: E402  the one reader of where a pico release defines its switches
import wz_config  # noqa: E402  where wz's own headers live

ROOT = pathlib.Path(__file__).resolve().parents[2]
PICO = ROOT / "vendor" / "zenoh-pico"
DROP_IN = ROOT / "crates" / "wz-capi-pico" / "include" / "wz_capi_pico.h"
EXT = ROOT / wz_config.ZEXT_INCLUDE / "zext.h"
EXT_API = EXT.parent / "zext" / "api.h"
EXT_PREFIX = "zext_"
# The switches whose headers need what the pinned source does not carry.
NEEDS_A_LIBRARY = {
    "Z_FEATURE_LINK_TLS": "link/transport/tls_stream.h includes Mbed TLS (mbedtls/ssl.h)",
}
KEYWORDS = {"return", "sizeof", "if", "while", "for", "switch", "else", "do", "case",
            "_Static_assert", "static_assert", "defined", "__attribute__", "__typeof__", "typeof"}
# A `(` followed by `*` opens a function pointer declarator, `R (*name)(...)`: R is its return
# type, not a function.
DECL_RE = re.compile(r"(?:\b([A-Za-z_]\w*)\s*\**|\*)\s*\b([A-Za-z_]\w*)\s*\((?!\s*\*)")
LINE_MARKER_RE = re.compile(r'#\s*(?:line\s+)?\d+\s+"([^"]*)"')
EVERY_SWITCH_ON = "a config.h with every switch the extension headers name on"

# The CMake defaults and the `configure_file` rendering are the switch map's, which
# `wz_config.py --pico-config-h` renders a wz build's header with as well: one rendering, so the
# header this gate reads and the one a C program compiles against cannot disagree on a rule.
cmake_defaults = usm.cmake_defaults
render_config = usm.render_config


def declared_functions(preprocessed: str) -> set[str]:
    """The names a C text declares or defines as functions: a name after a type (or a `*`) and
    before `(`. A call after `=`, `(`, `,` or `return` is not one, nor is a function pointer
    type; a function type's typedef is read under its name."""
    names = set()
    for match in DECL_RE.finditer(preprocessed):
        before, name = match.group(1), match.group(2)
        if name in KEYWORDS or before in KEYWORDS:
            continue
        names.add(name)
    return names


def preprocess(header: pathlib.Path, config: str | None, include: list[pathlib.Path],
               first: bool = False) -> str:
    """`cc -E -P` of `header` as a Linux build sees it; `config` is written as
    `zenoh-pico/config.h` ahead of the include path. With `first`, that config.h is read before
    `header`, as by a program that includes zenoh-pico.h first, and cc's line markers are kept
    (`own_text`). Raises `RuntimeError` with cc's message."""
    with tempfile.TemporaryDirectory() as tmp:
        dirs = []
        forced = []
        if config is not None:
            (pathlib.Path(tmp) / "zenoh-pico").mkdir()
            (pathlib.Path(tmp) / "zenoh-pico" / "config.h").write_text(config, encoding="utf-8")
            dirs.append(pathlib.Path(tmp))
            if first:
                forced = ["-include", str(pathlib.Path(tmp) / "zenoh-pico" / "config.h")]
        cmd = ["cc", "-E", *([] if first else ["-P"]), "-DZENOH_LINUX",
               *[f"-I{d}" for d in dirs + include], *forced, str(header)]
        done = subprocess.run(cmd, capture_output=True, text=True)
    if done.returncode != 0:
        last = [line for line in done.stderr.splitlines() if "error" in line]
        raise RuntimeError(last[0] if last else done.stderr.strip()[:200])
    return done.stdout


def configurations(defaults: dict[str, str]) -> dict[str, dict[str, str]]:
    switches = [name for name in defaults if name.startswith("Z_FEATURE_")]
    all_on = dict(defaults, **{name: "1" for name in switches if name not in NEEDS_A_LIBRARY})
    return {
        "upstream's defaults": dict(defaults),
        "every switch on": all_on,
        "every switch on, single-threaded": dict(all_on, Z_FEATURE_MULTI_THREAD="0"),
    }


def upstream_functions(pico: pathlib.Path) -> tuple[set[str], list[str]]:
    """The union of the functions zenoh-pico's header declares, and findings."""
    defaults = cmake_defaults(usm.pico_cmake_text(pico))
    template = (pico / "include" / "zenoh-pico" / "config.h.in").read_text(encoding="utf-8")
    header = pico / "include" / "zenoh-pico.h"
    include = [pico / "include"]
    out: set[str] = set()
    findings = []
    for label, values in configurations(defaults).items():
        try:
            out |= declared_functions(preprocess(header, render_config(template, values), include))
        except RuntimeError as exc:
            findings.append(f"zenoh-pico's header does not preprocess with {label}: {exc}")
    for switch, reason in NEEDS_A_LIBRARY.items():
        if switch not in defaults:
            findings.append(f"{switch} is listed as needing a library and the pinned CMakeLists sets no such switch")
            continue
        try:
            preprocess(header, render_config(template, dict(defaults, **{switch: "1"})), include)
            findings.append(f"{switch} preprocesses now; it is listed as needing a library "
                            f"({reason}), which leaves its functions out of the set")
        except RuntimeError:
            pass
    return out, findings


def ext_headers(ext: pathlib.Path) -> list[pathlib.Path]:
    """The files that declare wz's doors: `ext` (`zext.h`) and the headers of the `zext/` directory
    beside it, which `ext` includes, in name order after it."""
    return [ext, *sorted((ext.parent / "zext").glob("*.h"))]


def own_text(preprocessed: str, directory: pathlib.Path) -> str:
    """The lines of `cc -E` output (with its line markers) that come from a file in `directory`
    or below it."""
    root = directory.resolve()
    inside: dict[str, bool] = {}
    keep = False
    lines = []
    for line in preprocessed.splitlines():
        marker = LINE_MARKER_RE.match(line)
        if marker is None:
            if keep:
                lines.append(line)
            continue
        name = marker.group(1)
        if name not in inside:
            inside[name] = not name.startswith("<") and pathlib.Path(name).resolve().is_relative_to(root)
        keep = inside[name]
    return "\n".join(lines) + "\n"


def arm_configurations() -> tuple[dict[str, str], list[str]]:
    """The config.h of every arm a package holds, as the ABI gate reads the arms
    (`capi_abi_baseline_gate.arms`), one per distinct text, labelled by the first arm and target
    that holds it; and findings."""
    import capi_abi_baseline_gate as abi  # here, not above: it imports this module

    try:
        every = abi.arms()
    except abi.Refusal as exc:
        return {}, [f"the arms' config.h cannot be read: {exc}"]
    shipped: dict[str, list[str]] = {}
    for name, arm in sorted(every.items()):
        for target, header in sorted(arm["headers"].items()):
            shipped.setdefault(header, []).append(f"{name} on {target}")
    return {f"the config.h of {labels[0]}" + (f" (and {len(labels) - 1} more)" if len(labels) > 1 else ""): header
            for header, labels in shipped.items()}, []


def every_switch_on(ext: pathlib.Path) -> str:
    """A config.h that turns on every switch the extension headers' text names, by the ABI gate's
    reading of a capability macro (`capi_abi_baseline_gate.CAPABILITY_MACRO_RE`)."""
    import capi_abi_baseline_gate as abi  # here, not above: it imports this module

    text = "".join(path.read_text(encoding="utf-8") for path in ext_headers(ext))
    return "".join(f"#define {name} 1\n" for name in sorted(set(abi.CAPABILITY_MACRO_RE.findall(text))))


def ext_findings(ext: pathlib.Path, arms: dict[str, str]) -> tuple[list[str], dict[str, int]]:
    """What keeps the extension headers from declaring only `zext_*` after each config.h of
    `arms` (label to text) and after `every_switch_on`, and how many functions each reading
    declares."""
    findings = [] if arms else ["no arm's config.h: the extension headers would be read under no build"]
    readings = dict(arms)
    readings[EVERY_SWITCH_ON] = every_switch_on(ext)
    read: dict[str, int] = {}
    first_seen: dict[str, str] = {}
    for label, config in readings.items():
        try:
            names = declared_functions(own_text(preprocess(ext, config, [], first=True), ext.parent))
        except RuntimeError as exc:
            findings.append(f"{ext.name} does not preprocess after {label}: {exc}")
            continue
        read[label] = len(names)
        if not names:
            findings.append(f"{ext.name} declares no function after {label}: the reader stopped matching it")
        for name in names:
            first_seen.setdefault(name, label)
    for name in sorted(first_seen):
        if not name.startswith(EXT_PREFIX):
            findings.append(f"{ext.name} declares {name}, which is not {EXT_PREFIX}* (after {first_seen[name]})")
    return findings, read


def check(pico: pathlib.Path, drop_in: pathlib.Path, ext: pathlib.Path,
          arms: dict[str, str]) -> tuple[list[str], dict[str, int]]:
    """The findings, and the number of functions the extension headers declare after each config.h
    they are read with (`ext_findings`); `arms` is `arm_configurations`'s."""
    if shutil.which("cc") is None:
        return ["no `cc` on PATH: the headers cannot be preprocessed, and nothing here was read"], {}
    upstream, findings = upstream_functions(pico)
    if not upstream:
        findings.append("zenoh-pico's header declares no function here: the reader stopped matching it")
    try:
        ours = declared_functions(preprocess(drop_in, None, []))
    except RuntimeError as exc:
        return findings + [f"{drop_in.name} does not preprocess: {exc}"], {}
    if not ours:
        findings.append(f"{drop_in.name} declares no function here: the reader stopped matching it")
    for name in sorted(ours - upstream):
        findings.append(f"{drop_in.name} declares {name}, which zenoh-pico's header does not"
                        + (" (a wz door belongs in zext.h)" if name.startswith(EXT_PREFIX) else ""))
    if not ext.is_file():
        findings.append(f"{ext.relative_to(ROOT) if ext.is_relative_to(ROOT) else ext} is missing")
        return findings, {}
    ext_found, read = ext_findings(ext, arms)
    return findings + ext_found, read


def cmd_check() -> int:
    arms, findings = arm_configurations()
    found, read = check(PICO, DROP_IN, EXT, arms)
    findings += found
    for finding in findings:
        print(f"  drop-in-header FAIL: {finding}", file=sys.stderr)
    if findings:
        return 1
    by_arm = [read[label] for label in arms]
    print(f"  drop-in-header: {DROP_IN.name} declares only zenoh-pico's functions at the pin; "
          f"{EXT.name} declares only {EXT_PREFIX}*: {min(by_arm)} to {max(by_arm)} function(s) after "
          f"the {len(by_arm)} distinct config.h the arms hold, {read[EVERY_SWITCH_ON]} with every switch on")
    return 0


def cmd_selftest() -> int:
    ok = bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  drop-in-header selftest FAIL: {name}", file=sys.stderr)

    expect("a declaration, a pointer return and a definition are functions; calls are not",
           declared_functions("int z_a(void);\nchar *z_b(int x);\nstatic inline int z_c(void) "
                              "{ return z_d(1) + z_e(2); }\nint x = z_f(3);\n") == {"z_a", "z_b", "z_c"})
    expect("a function pointer type declares no function, nor is its return type read as one; a function "
           "returning a function pointer and a function type's typedef are read under their names",
           declared_functions("typedef size_t (*z_count_t)(void);\ntypedef void ( *z_cb_t)(void *c);\n"
                              "struct s { void (*drop)(void *c); };\nint (*z_pick(int i))(void);\n"
                              "typedef void z_watch_fn(void *c);\n") == {"z_pick", "z_watch_fn"})
    expect("CMake's defaults are read, quoted or not",
           cmake_defaults('set(Z_FEATURE_A 1 CACHE STRING "x")\nset(FRAG 4096 CACHE STRING "y")\n'
                          'set(P "a b" CACHE STRING "z")\nset(NOT_CACHED 1)\n')
           == {"Z_FEATURE_A": "1", "FRAG": "4096", "P": "a b"})
    template = '#define A @A@\n#cmakedefine B "@B@"\n#cmakedefine C\n'
    expect("a template renders its values, and a #cmakedefine follows CMake's truth",
           render_config(template, {"A": "3", "B": "", "C": "1"})
           == '#define A 3\n/* #undef B */\n#define C\n')
    if shutil.which("cc") is None:
        print("  drop-in-header selftest: the arms on a header tree need `cc`, which is not on PATH",
              file=sys.stderr)
        return 1
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        pico = root / "pico"
        (pico / "include" / "zenoh-pico").mkdir(parents=True)
        (pico / "CMakeLists.txt").write_text(
            'set(Z_FEATURE_MULTI_THREAD 1 CACHE STRING "t")\nset(Z_FEATURE_EXTRA 0 CACHE STRING "e")\n'
            'set(Z_FEATURE_LINK_TLS 0 CACHE STRING "tls")\n', encoding="utf-8")
        (pico / "include" / "zenoh-pico" / "config.h.in").write_text(
            "#define Z_FEATURE_MULTI_THREAD @Z_FEATURE_MULTI_THREAD@\n"
            "#define Z_FEATURE_EXTRA @Z_FEATURE_EXTRA@\n"
            "#define Z_FEATURE_LINK_TLS @Z_FEATURE_LINK_TLS@\n", encoding="utf-8")
        (pico / "include" / "zenoh-pico.h").write_text(
            '#include "zenoh-pico/config.h"\n#define OWNED(t) int z_##t##_drop(void);\nOWNED(slice)\n'
            "#if Z_FEATURE_MULTI_THREAD == 1\nint z_mutex_lock(void);\n#else\nint z_single(void);\n#endif\n"
            "#if Z_FEATURE_EXTRA == 1\nint z_extra(void);\n#endif\n"
            '#if Z_FEATURE_LINK_TLS == 1\n#include "mbedtls/ssl.h"\n#endif\n', encoding="utf-8")
        drop_in = root / "drop.h"
        ext = root / "zext.h"
        ext.write_text("int zext_watch(void);\n", encoding="utf-8")

        arm = {"the fixture arm": "#define ZEXT_FEATURE_GUARDED 0\n"}

        def findings(drop_text: str, arms: dict[str, str] = arm) -> list[str]:
            drop_in.write_text(drop_text, encoding="utf-8")
            return check(pico, drop_in, ext, arms)[0]

        clean = "int z_slice_drop(void);\nint z_mutex_lock(void);\nint z_single(void);\nint z_extra(void);\n"
        expect("macro-made, multi-threaded, single-threaded and switched-on functions are upstream's",
               findings(clean) == [])
        expect("a function upstream does not declare is a finding",
               any("z_invented" in f for f in findings(clean + "int z_invented(void);\n")))
        expect("a wz door in the drop-in header is pointed to zext.h",
               any("belongs in zext.h" in f for f in findings(clean + "int zext_watch(void);\n")))
        expect("an empty drop-in header is a finding, not a pass",
               any("declares no function" in f for f in findings("/* nothing */\n")))
        ext.write_text("int wz_watch(void);\n", encoding="utf-8")
        expect("a function in zext.h without the prefix is a finding",
               any("not zext_*" in f for f in findings(clean)))
        (root / "zext").mkdir()
        (root / "zext" / "doors.h").write_text("int wz_split(void);\n", encoding="utf-8")
        ext.write_text('#include "zext/doors.h"\nint zext_watch(void);\n', encoding="utf-8")
        expect("a function a zext/ header declares, which zext.h includes, is read as zext.h's",
               any("wz_split" in f and "not zext_*" in f for f in findings(clean)))
        expect("the extension headers are zext.h and then the zext/ headers in name order",
               ext_headers(ext) == [ext, root / "zext" / "doors.h"])
        (root / "zext" / "doors.h").unlink()
        (root / "zext" / "api.h").write_text(EXT_API.read_text(encoding="utf-8"), encoding="utf-8")
        marked = ('#include "zext/api.h"\nZEXT_API int ZEXT_CALL zext_watch(void);\n'
                  "typedef void (ZEXT_CALL *zext_watch_callback_t)(void *context);\n"
                  "typedef struct { void (ZEXT_CALL *drop)(void *context); } zext_watch_t;\n"
                  "typedef void ZEXT_CALL zext_watch_fn(void *context);\n")
        ext.write_text(marked, encoding="utf-8")
        expect("declarations carrying zext/api.h's markers, callback types and a function type's typedef "
               "are read under their own names",
               findings(clean) == [])
        ext.write_text(marked + "ZEXT_API size_t ZEXT_CALL wz_marked(void);\n"
                       "typedef void ZEXT_CALL wz_marked_fn(void);\n", encoding="utf-8")
        expect("a marked declaration and a function type's typedef without the prefix are findings in "
               "their own names, and no marker or type is",
               findings(clean) == [f"zext.h declares {name}, which is not zext_* (after the fixture arm)"
                                   for name in ("wz_marked", "wz_marked_fn")])
        (root / "zext" / "api.h").unlink()
        (root / "zext").rmdir()
        ext.write_text("#if defined(ZEXT_FEATURE_GUARDED) && ZEXT_FEATURE_GUARDED == 1\nint wz_guarded(void);\n"
                       "#endif\nint zext_watch(void);\n", encoding="utf-8")
        expect("a declaration without the prefix under a guard no arm turns on is found with every switch on",
               findings(clean) == [f"zext.h declares wz_guarded, which is not zext_* (after {EVERY_SWITCH_ON})"])
        expect("the reading with every switch on turns on the switch the headers name",
               every_switch_on(ext) == "#define ZEXT_FEATURE_GUARDED 1\n")
        expect("each reading counts the functions it reads: the arm's one, every switch's two",
               check(pico, drop_in, ext, arm)[1] == {"the fixture arm": 1, EVERY_SWITCH_ON: 2})
        expect("a declaration without the prefix under a guard an arm turns on is found after that arm's config.h",
               findings(clean, {**arm, "the arm that holds it": "#define ZEXT_FEATURE_GUARDED 1\n"})
               == ["zext.h declares wz_guarded, which is not zext_* (after the arm that holds it)"])
        expect("no arm's config.h is a finding, not a pass",
               any("no arm's config.h" in f for f in findings(clean, {})))
        ext.write_text("#include <time.h>\nint zext_watch(void);\n", encoding="utf-8")
        expect("a system header the extension headers include is not read as theirs",
               findings(clean) == [])
        ext.write_text("int zext_watch(void);\n", encoding="utf-8")
        (pico / "include" / "zenoh-pico.h").write_text(
            (pico / "include" / "zenoh-pico.h").read_text().replace('#include "mbedtls/ssl.h"\n', ""),
            encoding="utf-8")
        expect("a switch listed as needing a library that now preprocesses is a finding",
               any("preprocesses now" in f for f in findings(clean)))
    print(f"  drop-in-header selftest: {ok}/{ok + bad} arm(s) pass")
    return 1 if bad else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return cmd_selftest()
    if argv in ([], ["--check"]):
        return cmd_check()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
