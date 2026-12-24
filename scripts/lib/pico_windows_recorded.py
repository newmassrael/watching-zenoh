#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what an earlier commit's libraries read by this run's compiler
(docs/upstream-parity.md D9 rule 4).

A row of the Windows ceiling is compared with a reading of its own compiler. Where the runner's
compiler is one the row has no reading of, `pico_windows_package.py` checks the commit the row
measures out beside the tree (`recorded_readings`) and runs this program on it: that commit's own size lane
plans its own reference, and builds and reads its own libraries. The commit's lane is used, and not
this tree's, because the libraries, their features, what each case is read over and the zenoh-pico
that is a same build of them are that commit's.

It is a program of its own because two trees' modules of one name cannot be loaded in one process:
what this tree's `scripts/lib` loaded (the memory budget) is put away before the commit's is loaded.

Usage:
    pico_windows_recorded.py --plan TREE OUT COMPILER PACKAGE|- ARCH
        Write to OUT the plan of the commit's reference for the width ARCH, which the commit's own
        `size_ceiling.ps1` builds. TREE is the commit's checkout, COMPILER the version line both
        sides are compiled by and PACKAGE the commit's package zip for a case of the all-doors DLL.
    pico_windows_recorded.py --cases TREE OUT CASE...
        Write to OUT the pairs of libraries each CASE is read over at the commit (JSON, case -> list of
        [base, over], each a library's name), from its declarations alone: any host answers it.
    pico_windows_recorded.py --libraries TREE OUT COMPILER READING-DIR NAME...
        Build the libraries NAME beside the reading the commit's script left in READING-DIR, and write to
        OUT their texts and what that reading states. Exit 1 when one was not built whole.
    pico_windows_recorded.py --release TREE OUT COMPILER PACKAGE READING-DIR CASE
        Write to OUT what CASE, a case of the all-doors DLL, reads from the commit's package.
    pico_windows_recorded.py --selftest
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

CL_VERSION = re.compile(r"Compiler Version (\d+\.\d+\.\d+) for ")
# The name a lane pinned its compiler's version by before it read it from the run.
PINNED_NAME = "MSVC_COMPILER"


def load_lane(tree: pathlib.Path, compiler: str | None):
    """The size lane of the checkout `tree`, its own modules first on the path, told this run's
    compiler where it pins one."""
    sys.modules.pop("tool_memory", None)
    own = pathlib.Path(__file__).resolve().parent
    sys.path[:] = [str(tree / "scripts" / "lib"), *(p for p in sys.path if pathlib.Path(p or ".").resolve() != own)]
    import pico_windows_package as lane

    if compiler is not None and hasattr(lane, PINNED_NAME):
        setattr(lane, PINNED_NAME, CL_VERSION.search(compiler).group(1))
    return lane


def places(lane) -> dict[str, list]:
    """The bases the commit reads each feature it holds apart over."""
    decl = lane.wz_config.load_decl()
    return lane.case_bases(decl["caps"], {feature: hosts for feature, hosts in lane.riders(decl).items()
                                          if feature in lane.HELD_APART})


def own_plan(lane, arch: str, package: pathlib.Path | None) -> dict:
    """The plan of `lane`'s commit for the width `arch`: its package's, or, for the libraries
    `size_features` builds, the one its release profile's package would have."""
    if package is not None:
        return lane.size_plan(package)
    decl = lane.wz_config.load_decl()
    table = lane.wz_config.manifest_features(lane.wz_config.MANIFESTS["pico"])
    release = lane.resolve_profile(decl, lane.RELEASE_PROFILES[0])
    limits = lane.statement_limits(release["statement"], "the release profile's build statement")
    facts = lane.reference_facts(arch, lane.library_features(release["features"], table), table, decl, limits)
    return {"schema": lane.SIZE_PLAN_SCHEMA, "case": lane.ceiling_case(arch, True), **facts,
            "reference_pin": lane.pico_pin(lane.git("rev-parse", "HEAD"))}


def cases(lane, out: pathlib.Path, asked: list[str]) -> int:
    """`--cases`."""
    bases, name = places(lane), lane.kept_library_dir
    pairs = {}
    for case in asked:
        feature = lane.FEATURE_CASES[case][1]
        pairs[case] = [[name(()), name(())]] if feature is None else \
            [[name(base), name(lane.with_feature(base, feature))] for base in bases[feature]]
    out.write_text(json.dumps(pairs), encoding="utf-8")
    return 0


def libraries(lane, reading_dir: pathlib.Path, out: pathlib.Path, names: list[str]) -> int:
    """`--libraries`: the commit's `size_features` with these its only libraries and no case to grade,
    so its table is not asked. What it found of each is taken where it judges the library's image, by
    the features it states of it."""
    named = {lane.kept_library_dir(library): library for library in lane.feature_builds(places(lane))}
    unknown = sorted(set(names) - set(named))
    if unknown:
        print(f"pico-size-recorded: the commit builds no {', '.join(unknown)}", file=sys.stderr)
        return 1
    if hasattr(lane, "build_libraries"):
        texts = lane.build_libraries(reading_dir, names)[0]["texts"]
    else:
        texts = {}
        decl = lane.wz_config.load_decl()
        table = lane.wz_config.manifest_features(lane.wz_config.MANIFESTS["pico"])
        like = lane.library_features(lane.resolve_profile(decl, lane.LIKE_PROFILE)["features"], table)
        by_features = {frozenset(like) | frozenset(named[name]): name for name in names}
        findings_of = lane.size_findings

        def judged(facts: dict, image: bytes, *rest: object) -> tuple:
            found, notes = findings_of(facts, image, *rest)
            if not found:
                texts[by_features[frozenset(facts["features"])]] = lane.pe_sizes(image)["text"]
            return found, notes

        lane.FEATURE_CASES, lane.size_findings = {}, judged
        lane.feature_builds = lambda _: sorted((named[name] for name in names), key=len)
        lane.size_features(reading_dir)
    plan = json.loads((reading_dir / lane.SIZE_PLAN).read_text(encoding="utf-8"))
    reading = json.loads((reading_dir / lane.SIZE_READING).read_text(encoding="utf-8"))
    out.write_text(json.dumps({
        "texts": texts, "toolchain": reading["toolchain"], "date": reading["date"],
        "pin": str(plan["reference_pin"])[:12],
        "pico_text": lane.pe_sizes((reading_dir / lane.REFERENCE_DLL).read_bytes())["text"]}), encoding="utf-8")
    unread = sorted(set(names) - set(texts))
    if unread:
        print(f"pico-size-recorded: not built whole: {', '.join(unread)}", file=sys.stderr)
    return 1 if unread else 0


def release(lane, reading_dir: pathlib.Path, out: pathlib.Path, package: pathlib.Path, case: str) -> int:
    """`--release`: the commit's `size_judge` with its reading taken and its table not asked."""
    points: dict[str, dict] = {}

    def keep(of: str, point: dict, *_: object, **__: object) -> tuple[list, list]:
        points[of] = point
        return [], []

    lane.ceiling_grade = keep
    if hasattr(lane, "recorded_readings"):
        lane.recorded_readings = lambda *_, **__: {}
    lane.size_judge(package, reading_dir)
    out.write_text(json.dumps({of: point for of, point in points.items() if of == case}), encoding="utf-8")
    return 0 if case in points else 1


# A lane of another tree as `--read` uses it, for the selftest: the names it takes from a commit's own.
STAND_IN = '''
import json, types
import beside
wz_config = types.SimpleNamespace(load_decl=lambda: {"caps": {}}, MANIFESTS={"pico": 0}, manifest_features=lambda m: {})
SIZE_PLAN, SIZE_READING, SIZE_PLAN_SCHEMA, REFERENCE_DLL = "plan.json", "reading.json", "plan/3", "zenohpico.dll"
MSVC_COMPILER, RELEASE_PROFILES, LIKE_PROFILE = "19.52.1", ("release",), "like"
HELD_APART = ("a", "b", "c")
FEATURE_CASES = {"twin": ("x64", None), "a": ("x64", "a"), "b": ("x64", "b"), "c": ("x64", "c")}
def resolve_profile(decl, name): return {"statement": {}, "features": ["f", name]}
def statement_limits(statement, said): return {}
def library_features(features, table): return features
def reference_facts(arch, features, table, decl, limits):
    return {"arch": arch, "features": sorted(features), "msvc_compiler": MSVC_COMPILER}
def ceiling_case(arch, multi): return "release-" + arch
def git(*args): return "c" * 40
def pico_pin(commit): return "pin of " + commit[:1]
def riders(decl): return {}
def case_bases(caps, rides): return {"a": [()], "b": [("a",)], "c": [()]}
def with_feature(base, feature): return (*base, feature)
def kept_library_dir(library): return "+".join(("like", *library))
def feature_builds(bases): return [(), ("a",), ("c",), ("a", "b")]
def pe_sizes(image): return {"text": len(image)}
def size_findings(facts, image, reference): return (["its headers differ"] if "c" in facts["features"] else []), []
def ceiling_grade(case, point, where, remeasure): raise SystemExit("the commit's table was asked")
def size_plan(package): return {"schema": SIZE_PLAN_SCHEMA, "package": package.name}
def size_judge(package, reading): ceiling_grade("release-x64", {"wz_text": 9, "from": beside.WORD}, "", "")
def size_features(reading):
    for library in feature_builds({}):
        facts = reference_facts("x64", ["f", "like", *library], {}, {}, {})
        size_findings(facts, b"x" * (10 + len(library)), b"")
    for case in FEATURE_CASES: ceiling_grade(case, {}, "", "")
'''


def selftest() -> int:
    fails = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal fails
        print(f"  pico-size-recorded selftest: {'ok  ' if cond else 'FAIL'} {name}")
        fails += not cond

    banner = "Microsoft (R) C/C++ Optimizing Compiler Version 19.52.9 for x64"
    with tempfile.TemporaryDirectory() as tmp:
        base = pathlib.Path(tmp)
        lib = base / "tree" / "scripts" / "lib"
        lib.mkdir(parents=True)
        (lib / "pico_windows_package.py").write_text(STAND_IN, encoding="utf-8")
        (lib / "beside.py").write_text("WORD = 'the commit'\n", encoding="utf-8")
        reading = base / "reading"
        reading.mkdir()
        (reading / "reading.json").write_text(json.dumps({"toolchain": banner, "date": "2026-12-24"}), encoding="utf-8")
        (reading / "zenohpico.dll").write_bytes(b"pico")

        def ask(command: str, out: pathlib.Path, *rest: str) -> tuple[int, dict | None]:
            out.unlink(missing_ok=True)
            done = subprocess.run([sys.executable, str(pathlib.Path(__file__).resolve()), command, str(base / "tree"),
                                   str(out), *rest], stderr=subprocess.DEVNULL)
            return done.returncode, json.loads(out.read_text(encoding="utf-8")) if out.is_file() else None

        rc, plan = ask("--plan", reading / "plan.json", banner, "-", "x64")
        expect("a commit's plan is its own release profile's, of the zenoh-pico it pins, told this run's compiler",
               rc == 0 and plan == {"schema": "plan/3", "case": "release-x64", "arch": "x64",
                                    "features": ["f", "release"], "msvc_compiler": "19.52.9",
                                    "reference_pin": "pin of c"})
        out = base / "out.json"
        expect("a package's plan is the one its commit makes from it",
               ask("--plan", out, banner, "p.zip", "x64") == (0, {"schema": "plan/3", "package": "p.zip"}))
        expect("each case's pairs are the ones its commit reads it over",
               ask("--cases", out, "twin", "b") == (0, {"twin": [["like", "like"]], "b": [["like+a", "like+a+b"]]}))
        rc, got = ask("--libraries", out, banner, str(reading), "like+a+b", "like")
        expect("a commit's lane builds the libraries asked alone, each text under its own name, and its table is "
               "not asked", rc == 0 and got == {"texts": {"like": 10, "like+a+b": 12}, "toolchain": banner,
                                                "date": "2026-12-24", "pin": "pin of c", "pico_text": 4})
        rc, got = ask("--libraries", out, banner, str(reading), "like+c", "like")
        expect("a library the commit finds at fault has no text and is told, and the others are kept",
               rc == 1 and got is not None and got["texts"] == {"like": 10})
        expect("a library the commit builds none of is refused",
               ask("--libraries", out, banner, str(reading), "like+z") == (1, None))
        expect("the all-doors DLL is read from the commit's package",
               ask("--release", out, banner, "p.zip", str(reading), "release-x64")
               == (0, {"release-x64": {"wz_text": 9, "from": "the commit"}}))
    print(f"  pico-size-recorded selftest: {'PASS' if not fails else f'{fails} FAIL'}")
    return 1 if fails else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    command, rest = (argv[0], argv[3:]) if len(argv) >= 4 else ("", [])
    least = {"--plan": 3, "--cases": 1, "--libraries": 3, "--release": 4}.get(command)
    told = command != "--cases"
    if least is None or len(rest) < least or (told and not CL_VERSION.search(rest[0])):
        print(__doc__.split("Usage:")[1], file=sys.stderr)
        return 64
    out = pathlib.Path(argv[2]).resolve()
    given = [pathlib.Path(word).resolve() for word in rest[1:3]] if told else []
    lane = load_lane(pathlib.Path(argv[1]).resolve(), rest[0] if told else None)
    if command == "--plan":
        out.write_text(json.dumps(own_plan(lane, rest[2], None if rest[1] == "-" else given[0])), encoding="utf-8")
        return 0
    if command == "--cases":
        return cases(lane, out, rest)
    if command == "--libraries":
        return libraries(lane, given[0], out, rest[2:])
    return release(lane, given[1], out, given[0], rest[3])


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
