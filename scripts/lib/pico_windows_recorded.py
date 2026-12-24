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
    pico_windows_recorded.py --read TREE OUT COMPILER PACKAGE|- READING-DIR CASE...
        Write to OUT what each CASE reads (JSON, case -> reading) beside the reading that script
        left in READING-DIR. Exit 0 when every case was read, 1 when one was not.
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


def load_lane(tree: pathlib.Path, compiler: str):
    """The size lane of the checkout `tree`, its own modules first on the path, told this run's
    compiler where it pins one."""
    sys.modules.pop("tool_memory", None)
    own = pathlib.Path(__file__).resolve().parent
    sys.path[:] = [str(tree / "scripts" / "lib"), *(p for p in sys.path if pathlib.Path(p or ".").resolve() != own)]
    import pico_windows_package as lane

    if hasattr(lane, PINNED_NAME):
        setattr(lane, PINNED_NAME, CL_VERSION.search(compiler).group(1))
    return lane


def narrow(lane, cases: list[str]) -> None:
    """Hold `lane`'s `size_features` to the libraries `cases` are read from: each feature's bases and
    each base with it, and the like-for-like library."""
    lane.FEATURE_CASES = {case: cell for case, cell in lane.FEATURE_CASES.items() if case in cases}
    features = {feature for _, feature in lane.FEATURE_CASES.values() if feature is not None}
    every = lane.feature_builds

    def builds(bases: dict) -> list:
        wanted = {()} | {library for feature in features for base in bases[feature]
                         for library in (base, lane.with_feature(base, feature))}
        return [library for library in every(bases) if library in wanted]

    lane.feature_builds = builds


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


def read(lane, reading_dir: pathlib.Path, out: pathlib.Path, package: pathlib.Path | None, cases: list[str]) -> int:
    """`--read`."""
    points: dict[str, dict] = {}

    def keep(case: str, point: dict, *_: object, **__: object) -> tuple[list, list]:
        points[case] = point
        return [], []

    # The commit's rows judge nothing here: its readings are taken and its table is not asked, and
    # a lane that would read a recorded commit of its own does not.
    lane.ceiling_grade = keep
    if hasattr(lane, "recorded_readings"):
        lane.recorded_readings = lambda *_, **__: {}
    if package is not None:
        lane.size_judge(package, reading_dir)
    else:
        narrow(lane, cases)
        lane.size_features(reading_dir)
    out.write_text(json.dumps({case: points[case] for case in cases if case in points}), encoding="utf-8")
    unread = [case for case in cases if case not in points]
    if unread:
        print(f"pico-size-recorded: the commit gave no reading of {', '.join(unread)}", file=sys.stderr)
    return 1 if unread else 0


# A lane of another tree as `--read` uses it, for the selftest: the names it takes from a commit's own.
STAND_IN = '''
import json, types
import beside
wz_config = types.SimpleNamespace(load_decl=lambda: {}, MANIFESTS={"pico": 0}, manifest_features=lambda m: {})
SIZE_PLAN, SIZE_PLAN_SCHEMA, MSVC_COMPILER, RELEASE_PROFILES = "plan.json", "plan/3", "19.52.1", ("release",)
FEATURE_CASES = {"twin": ("x64", None), "a": ("x64", "a"), "b": ("x64", "b")}
def resolve_profile(decl, name): return {"statement": {}, "features": ["f", name]}
def statement_limits(statement, said): return {}
def library_features(features, table): return features
def reference_facts(arch, features, table, decl, limits):
    return {"arch": arch, "features": features, "msvc_compiler": MSVC_COMPILER}
def ceiling_case(arch, multi): return "release-" + arch
def git(*args): return "c" * 40
def pico_pin(commit): return "pin of " + commit[:1]
def with_feature(base, feature): return (*base, feature)
def feature_builds(bases): return [(), ("a",), ("b",)]
def ceiling_grade(case, point, where, remeasure): raise SystemExit("the commit's table was asked")
def size_plan(package): return {"schema": SIZE_PLAN_SCHEMA, "package": package.name}
def size_judge(package, reading): ceiling_grade("release-x64", {"wz_text": 9, "from": beside.WORD}, "", "")
def size_features(reading):
    assert json.loads((reading / SIZE_PLAN).read_text())["msvc_compiler"] == MSVC_COMPILER
    built = feature_builds({"a": [()], "b": [()]})
    for case, (_, feature) in FEATURE_CASES.items():
        if case != "b": ceiling_grade(case, {"wz_text": len(built), "from": beside.WORD}, "", "")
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

        def run(command: str, out: pathlib.Path, *rest: str) -> tuple[int, dict | None]:
            out.unlink(missing_ok=True)
            done = subprocess.run([sys.executable, str(pathlib.Path(__file__).resolve()), command, str(base / "tree"),
                                   str(out), banner, *rest], stderr=subprocess.DEVNULL)
            return done.returncode, json.loads(out.read_text(encoding="utf-8")) if out.is_file() else None

        rc, plan = run("--plan", reading / "plan.json", "-", "x64")
        expect("a commit's plan is its own release profile's, of the zenoh-pico it pins, told this run's compiler",
               rc == 0 and plan == {"schema": "plan/3", "case": "release-x64", "arch": "x64",
                                    "features": ["f", "release"], "msvc_compiler": "19.52.9",
                                    "reference_pin": "pin of c"})
        out = base / "out.json"
        expect("a package's plan is the one its commit makes from it",
               run("--plan", out, "p.zip", "x64") == (0, {"schema": "plan/3", "package": "p.zip"}))
        expect("a commit's lane reads the cases asked, by its own modules, from the libraries those cases are "
               "read from alone, and its own table is not asked",
               run("--read", out, "-", str(reading), "a") == (0, {"a": {"wz_text": 2, "from": "the commit"}}))
        rc, got = run("--read", out, "-", str(reading), "a", "b")
        expect("a case the commit gave no reading of is told and the others are kept",
               rc == 1 and got is not None and set(got) == {"a"})
        rc, got = run("--read", out, "p.zip", str(reading), "release-x64")
        expect("the all-doors DLL is read from the commit's package", rc == 0 and set(got or {}) == {"release-x64"})
    print(f"  pico-size-recorded selftest: {'PASS' if not fails else f'{fails} FAIL'}")
    return 1 if fails else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) < 6 or not CL_VERSION.search(argv[3]) or argv[0] not in ("--plan", "--read"):
        print(__doc__.split("Usage:")[1], file=sys.stderr)
        return 64
    out, package = pathlib.Path(argv[2]).resolve(), None if argv[4] == "-" else pathlib.Path(argv[4]).resolve()
    reading = pathlib.Path(argv[5]).resolve()
    lane = load_lane(pathlib.Path(argv[1]).resolve(), argv[3])
    if argv[0] == "--plan":
        out.write_text(json.dumps(own_plan(lane, argv[5], package)), encoding="utf-8")
        return 0
    return read(lane, reading, out, package, argv[6:])


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
