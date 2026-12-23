#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4800 (debt-pico-preset-table-in-code) -- the code of the pico C library does not depend on the
capacities its build states: a size case built with every bound at the build's defaults and built
again with every bound at an MCU image's values holds the same text, function by function.

## Why this exists

A capacity is data. A build states how many rows a table holds (`deploy/wz-config.toml`, the
`bound` limits, set through Kconfig as `WZ_LIMIT_*`), and the memory the tables take grows with
it; the code that walks a table is the same whatever its length, as lwIP's code is the same for
any `MEMP_NUM_*` and zenoh-pico's for any of its constants. Only then does the owner's rule of
2026-12-01 hold for code as it holds for memory: a session opens at its build's values, an MCU
image saves memory through its own Kconfig, and a generous host build pays in RAM and not in code.
A table whose capacity is a const generic its methods are compiled under is code of that capacity:
the compiler unrolls a walk of one row, folds a bound into an instruction, and drops a branch a
table of one never takes, so the text a size case measures moves when a capacity does. Measured on
2026-12-01: the pico preset's bounds raised to the build's defaults moved the Windows twin's text
by 3,311 bytes over 38 functions, and the size ceilings set under the small values read that as
growth.

## What is read

Each case of capability_cost_gate.py the table names (`deploy/capacity_text.json`, `cases`) is
built twice, each in a target directory of its own, with the case's own limits and policies (its
ABI's preset, `capability_cost_gate.case_limits`) except its `bound` limits:

  large  every bound at the build's default (no `WZ_LIMIT_*` of a bound stated): what a host
         build that states nothing holds, the Windows library's form;
  small  every bound at the value the table's `small` Kconfig fragment gives it (an MCU image's
         `prj.conf`, read with the pinned kconfiglib over the generated Kconfig with the switch
         an MCU image's own Kconfig turns on, WZ_LIMITS_NO_OS: a bound the fragment leaves
         unstated takes the default of a target with no operating system, as that image does).

A parameter (a batch size, a timeout) is a protocol's number and not a table's length, so it is
left as the case states it. Bytes and not instructions are compared: read instruction by
instruction with the numbers taken out, four functions in five of the Windows twin differed on
2026-12-01, through register choices and copies that follow a larger layout, which says nothing a
size reads; the bytes are what the size ledger and the packaged library carry. Each build's defined text symbols are read with `nm -S -C` and summed
by name, the name with every integer argument of a generic list replaced by `N` (`key`): a
function instantiated at the capacity (`pin_subscribers::<100>` and `::<1>`) is one function,
and only what its code does differently is a difference. A function's DIFFERENCE is its large
build's bytes less its small build's.

## The verdict

Every function whose difference is not zero is a finding unless the table carries it
(`carried`, per case, the absolute difference allowed), and so is a carried function whose
difference grew past its row: a row is never raised. A row that carries more than its function
differs by now is printed as a tighter row and refused nothing, so a landing that takes a function
off a capacity is never made red for it (the inline copies gate prints its tighter rows the same
way); the table is lowered in that commit or the next. A case that builds no text, or a table that names a case the cost gate does not have,
fails. Zero carried rows and zero findings is the end state.

    capacity_text_gate.py --check [--shards N --shard K | --part P] [CASE...]
    capacity_text_gate.py --measure [...]   print every difference as a row, grade nothing
    capacity_text_gate.py --selftest
"""

from __future__ import annotations

import argparse
import collections
import json
import pathlib
import re
import subprocess
import sys
import tempfile
from typing import Iterable, Mapping

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import capability_cost_gate as cost  # noqa: E402

TABLE = ROOT / "deploy" / "capacity_text.json"
KCONFIG_ROOT = ROOT / "deploy" / "Kconfig"
#: The two capacity vectors, in the order a difference is taken (large less small).
VECTORS = ("large", "small")
#: The text symbol types `nm` prints: global and local code, weak code.
TEXT_TYPES = frozenset("tTwW")
#: An integer that is a whole argument of a generic list: `<100>`, `<T, 4>`, `<16, Static>`.
GENERIC_INT = re.compile(r"(?<=[<,]) ?\d+(?=\s*[,>])")
#: The hash rustc's legacy mangling leaves on a demangled name.
LEGACY_HASH = re.compile(r"::h[0-9a-f]{16}$")


def key(name: str) -> str:
    """`name` with every integer argument of a generic list replaced by `N` and its hash taken
    off: one key for a function at every capacity."""
    return GENERIC_INT.sub(lambda m: (" " if m.group(0).startswith(" ") else "") + "N",
                           LEGACY_HASH.sub("", name))


def text_by_key(nm_lines: Iterable[str]) -> dict[str, int]:
    """The bytes of each key's defined text symbols, from `nm -S -C --defined-only` lines."""
    sizes: collections.Counter[str] = collections.Counter()
    for line in nm_lines:
        parts = line.split(None, 3)
        if len(parts) == 4 and parts[2] in TEXT_TYPES:
            try:
                sizes[key(parts[3])] += int(parts[1], 16)
            except ValueError:
                continue
    return dict(sizes)


def differences(large: Mapping[str, int], small: Mapping[str, int]) -> dict[str, int]:
    """Each key whose bytes differ between the builds, to the large build's bytes less the small's."""
    out = {}
    for name in set(large) | set(small):
        delta = large.get(name, 0) - small.get(name, 0)
        if delta:
            out[name] = delta
    return out


def tighter_rows(case_id: str, diffs: Mapping[str, int], carried: Mapping[str, int]) -> list[str]:
    """The rows that carry more than the difference they name now: printed so the commit that
    took the bytes back, or the next one, lowers or drops them. Not a finding: a landing that
    takes a function off a capacity is never refused for it, as the inline copies gate prints a
    tighter row and refuses none."""
    out = []
    for name, row in sorted(carried.items()):
        now = abs(diffs.get(name, 0))
        if now < row:
            out.append(f"{case_id}: {name}: carried at {row}, differs by {now} now: "
                       + ("drop the row" if now == 0 else f"lower the row to {now}"))
    return out


def grade(case_id: str, diffs: Mapping[str, int], carried: Mapping[str, int]) -> list[str]:
    """The findings of one case: a difference the table does not carry, and one past its row."""
    out = []
    for name, delta in sorted(diffs.items(), key=lambda kv: -abs(kv[1])):
        row = carried.get(name)
        if row is None:
            out.append(f"{case_id}: {name}: {delta:+d} bytes between the large and the small "
                       "capacities, carried by no row: its code depends on a capacity; give the "
                       "table's walk one body over a slice and keep the capacity in the storage")
        elif abs(delta) > row:
            out.append(f"{case_id}: {name}: {delta:+d} bytes, past its row of {row}")
    return out


def table_findings(table: object, known: Iterable[str]) -> list[str]:
    """What is wrong with the table itself."""
    if not isinstance(table, dict):
        return ["the table is not an object"]
    out = []
    cases, carried, small = table.get("cases"), table.get("carried"), table.get("small")
    if not isinstance(cases, list) or not cases or not all(isinstance(c, str) for c in cases):
        out.append("`cases` is not a list of case ids")
        cases = []
    if not isinstance(small, str) or not small:
        out.append("`small` names no Kconfig fragment")
    elif not (ROOT / small).is_file():
        out.append(f"`small`: {small} is not a file of this tree")
    known = set(known)
    out += [f"`cases`: {c} is no size case of capability_cost_gate.py" for c in cases if c not in known]
    if not isinstance(carried, dict):
        out.append("`carried` is not an object of case to rows")
    else:
        for case_id, rows in carried.items():
            if case_id not in cases:
                out.append(f"`carried`: {case_id} is not a case of the table")
            elif not isinstance(rows, dict) or not all(
                    isinstance(v, int) and not isinstance(v, bool) and v > 0 for v in rows.values()):
                out.append(f"`carried`: {case_id}'s rows are not positive byte counts")
    return out


def bound_kconfigs() -> set[str]:
    """The `WZ_LIMIT_*` names of the `bound` limits of the declaration."""
    import wz_config  # noqa: PLC0415 -- the one reader of the declaration

    return {lim["kconfig"] for lim in wz_config.load_decl()["limits"] if lim.get("kind") == "bound"}


def no_os_root(root: pathlib.Path, switch: str) -> str:
    """A Kconfig root over `root` that turns `switch` on, as an MCU image's own Kconfig does
    (deploy/zephyr-common/Kconfig.wz): the switch has no prompt, so no fragment can set it, and
    the image's tree itself sources Zephyr's, which this gate does not have."""
    return f'source "{root}"\n\nconfig {switch}\n\tbool\n\tdefault y\n'


def small_bounds(fragment: pathlib.Path, bounds: set[str]) -> dict[str, str]:
    """Each bound's value in the generated Kconfig, read as an MCU image reads it (`no_os_root`),
    with `fragment` merged onto its defaults."""
    import wz_config  # noqa: PLC0415 -- the pinned interpreter is located by it

    kconfiglib = wz_config.kconfiglib_module()
    if kconfiglib is None:
        raise RuntimeError("kconfiglib is not installed: run scripts/provision-kconfiglib.sh")
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp) / "Kconfig"
        root.write_text(no_os_root(KCONFIG_ROOT, wz_config.LIMIT_NO_OS_SWITCH), encoding="utf-8")
        kconf = kconfiglib.Kconfig(str(root), warn_to_stderr=False)
    kconf.warn_assign_undef = False
    kconf.load_config(str(fragment), replace=True)
    return stated_bounds(((sym.name, sym.str_value) for sym in kconf.unique_defined_syms), bounds)


def stated_bounds(values: Iterable[tuple[str, str]], bounds: set[str]) -> dict[str, str]:
    """The bounds among `values` that have a value. A limit read only by a capability the
    configuration turns off has no value, its `depends on` not holding: it is read nowhere, and
    a build states nothing for it rather than an empty value, which its build script refuses."""
    return {name: text for name, text in values if name in bounds and text}


def vector_limits(case_limits: Mapping[str, str], bounds: set[str],
                  small: Mapping[str, str]) -> dict[str, dict[str, str]]:
    """The case's limits and policies for each vector: its own, with every bound left out (large)
    or at the small fragment's value (small)."""
    kept = {k: v for k, v in case_limits.items() if k not in bounds}
    return {"large": dict(kept), "small": {**kept, **{k: v for k, v in small.items() if k in bounds}}}


def build_text(case: cost.Case, env: Mapping[str, str], prefixes: object, vector: str,
               limits: Mapping[str, str]) -> dict[str, int]:
    """Build `case` under `limits` in its own directory for `vector` and read its text by key."""
    target = cost.case_target(case).parent / f"{case.id}-capacity-{vector}"
    plan = cost.case_build(case, env, limits=limits, prefixes=prefixes, target_dir=target)
    cost.refuse_unshipped(plan)
    cost.run_held(list(plan.cmd), plan.env, None)
    out = subprocess.run(["nm", "-S", "-C", "--defined-only", str(plan.lib)],
                         capture_output=True, text=True, check=True).stdout
    return text_by_key(out.splitlines())


def shard_case_ids(selection: cost.Selection) -> list[str]:
    """The cases the cost gate deals to a shard or a part (`cost.Selection`)."""
    import census_shard_plan  # noqa: PLC0415

    weights = census_shard_plan.read_weights(cost.CASE_WEIGHTS.read_text(encoding="utf-8"))
    notes: list[str] = []
    ids = cost.selection_cases(selection, weights, notes)
    for note in notes:
        print(f"  capacity-text: {note}", file=sys.stderr)
    return ids


def cmd_run(mode: str, shard: cost.Selection | None, only: Iterable[str]) -> int:
    table = json.loads(TABLE.read_text(encoding="utf-8"))
    blocking = table_findings(table, (c.id for c in cost.CASES))
    for finding in blocking:
        print(f"  capacity-text FAIL: {finding}", file=sys.stderr)
    if blocking:
        return 1
    named = list(only)
    chosen = [c for c in table["cases"] if not named or c in named]
    if shard is not None:
        planned = set(shard_case_ids(shard))
        chosen = [c for c in chosen if c in planned]
    if not chosen:
        print("  capacity-text: no case on this shard")
        return 0
    env, prefixes = cost.build_env()
    bounds = bound_kconfigs()
    small = small_bounds(ROOT / table["small"], bounds)
    if not small:
        print(f"  capacity-text FAIL: {table['small']} gives no bound a value", file=sys.stderr)
        return 1
    by_id = {c.id: c for c in cost.CASES}
    rc = 0
    for case_id in chosen:
        case = by_id[case_id]
        limits = vector_limits(cost.case_limits(case), bounds, small)
        texts = {v: build_text(case, env, prefixes, v, limits[v]) for v in VECTORS}
        if not texts["large"] or not texts["small"]:
            print(f"  capacity-text FAIL: {case_id}: a build holds no text symbol", file=sys.stderr)
            rc = 1
            continue
        diffs = differences(texts["large"], texts["small"])
        net = sum(texts["large"].values()) - sum(texts["small"].values())
        print(f"  capacity-text: {case_id}: {len(texts['large'])} functions, {len(diffs)} differ "
              f"between the capacities, {net:+d} bytes of text")
        if mode == "measure":
            print(json.dumps({case_id: {n: abs(d) for n, d in sorted(diffs.items())}}, indent=1))
            continue
        carried = table.get("carried", {}).get(case_id, {})
        for note in tighter_rows(case_id, diffs, carried):
            print(f"  capacity-text: tighter row: {note}")
        findings = grade(case_id, diffs, carried)
        for finding in findings:
            print(f"  capacity-text FAIL: {finding}", file=sys.stderr)
        rc = max(rc, 1 if findings else 0)
    return rc


def cmd_selftest() -> int:
    failures = []

    def expect(what: str, ok: bool) -> None:
        print(f"  {'ok  ' if ok else 'FAIL'} {what}")
        if not ok:
            failures.append(what)

    # Red if a part of one case builds another case at both capacities.
    expect("a part of one case reads that case alone",
           shard_case_ids("case-pico-client-coop-nostd") == ["pico-client-coop-nostd"])
    expect("an integer argument of a generic list is one key at every capacity",
           key("a::b::<1>") == key("a::b::<100>") == "a::b::<N>")
    expect("an integer among other arguments is replaced, its spacing kept",
           key("x::Legs<u64, H, Lent, 352, G>::f") == "x::Legs<u64, H, Lent, N, G>::f")
    expect("CONTROL: a number that is part of a name is kept",
           key("x::f32_to_u8::<T>") == "x::f32_to_u8::<T>")
    expect("the legacy hash is taken off", key("a::b::h0123456789abcdef") == "a::b")
    nm = ["0000000000001000 0000000000000010 T a::f::<1>",
          "0000000000002000 0000000000000020 t a::g",
          "0000000000003000 0000000000000008 D a::DATA",
          "0000000000004000 0000000000000004 W a::f::<1>"]
    expect("text symbols are summed by key and data is not read",
           text_by_key(nm) == {"a::f::<N>": 0x14, "a::g": 0x20})
    expect("only what differs is a difference, large less small",
           differences({"f": 10, "g": 5, "h": 3}, {"f": 10, "g": 7, "k": 2})
           == {"g": -2, "h": 3, "k": -2})
    expect("an uncarried difference is a finding",
           any("carried by no row" in f for f in grade("c", {"f": 12}, {})))
    expect("a difference within its row is no finding", grade("c", {"f": 12}, {"f": 12}) == [])
    expect("a difference past its row is a finding",
           any("past its row" in f for f in grade("c", {"f": -13}, {"f": 12})))
    expect("a row larger than its difference is no finding, and is printed to be lowered",
           grade("c", {"f": 5}, {"f": 12}) == []
           and any("lower the row to 5" in n for n in tighter_rows("c", {"f": 5}, {"f": 12})))
    expect("a row whose function no longer differs is printed to be dropped",
           grade("c", {}, {"f": 12}) == []
           and any("drop the row" in n for n in tighter_rows("c", {}, {"f": 12})))
    expect("CONTROL: no difference and no row is clean", grade("c", {}, {}) == [])
    good = {"cases": ["a"], "small": "deploy/wz-config.toml", "carried": {"a": {"f": 3}}}
    expect("a well-formed table has no finding", table_findings(good, ["a"]) == [])
    expect("a case the cost gate does not have is refused",
           any("no size case" in f for f in table_findings({**good, "cases": ["a", "z"]}, ["a"])))
    expect("a row that is not a positive count is refused",
           any("positive byte counts" in f
               for f in table_findings({**good, "carried": {"a": {"f": 0}}}, ["a"])))
    expect("a carried case the table does not build is refused",
           any("not a case of the table" in f
               for f in table_findings({**good, "carried": {"b": {"f": 1}}}, ["a"])))
    bounds = {"WZ_LIMIT_A", "WZ_LIMIT_B"}
    vec = vector_limits({"WZ_LIMIT_A": "2", "WZ_LIMIT_P": "9", "WZ_POLICY_X": "on"}, bounds,
                        {"WZ_LIMIT_A": "1", "WZ_LIMIT_B": "3", "WZ_LIMIT_P": "7"})
    expect("the large vector states no bound and keeps parameters and policies",
           vec["large"] == {"WZ_LIMIT_P": "9", "WZ_POLICY_X": "on"})
    expect("a bound the configuration gives no value is not stated, and one it gives is",
           stated_bounds([("WZ_LIMIT_A", ""), ("WZ_LIMIT_B", "3"), ("WZ_LIMIT_P", "7")], bounds)
           == {"WZ_LIMIT_B": "3"})
    expect("the small vector states every bound the fragment gives and no parameter of it",
           vec["small"] == {"WZ_LIMIT_P": "9", "WZ_POLICY_X": "on", "WZ_LIMIT_A": "1",
                            "WZ_LIMIT_B": "3"})
    image_root = no_os_root(pathlib.Path("/r/Kconfig"), "WZ_LIMITS_NO_OS")
    expect("the small vector's root sources the generated Kconfig and turns the no-OS switch on",
           image_root.startswith('source "/r/Kconfig"\n')
           and "\nconfig WZ_LIMITS_NO_OS\n\tbool\n\tdefault y\n" in image_root)
    import wz_config  # noqa: PLC0415 -- the one reader of the declaration

    if wz_config.kconfiglib_module() is not None:
        table = json.loads(TABLE.read_text(encoding="utf-8"))
        fragment = ROOT / table["small"]
        stated = fragment.read_text(encoding="utf-8")
        limits = wz_config.load_decl()["limits"]
        no_os = {lim["kconfig"]: str(lim["no_os"]["value"]) for lim in limits
                 if lim.get("kind") == "bound" and isinstance(lim.get("no_os"), dict)
                 and f"CONFIG_{lim['kconfig']}=" not in stated}
        small = small_bounds(fragment, bound_kconfigs())
        expect(f"each bound the fragment leaves unstated takes its no-OS default in the small "
               f"vector: {sorted(no_os)}",
               bool(no_os) and all(small.get(name) == value for name, value in no_os.items()))
    committed = table_findings(json.loads(TABLE.read_text(encoding="utf-8")), (c.id for c in cost.CASES))
    expect(f"the committed table holds to its own rules: {committed}", committed == [])
    print(f"capacity-text selftest: {'FAIL' if failures else 'OK'}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    modes = ("--check", "--measure", "--selftest")
    if len(argv) < 2 or argv[1] not in modes or (argv[1] == "--selftest" and len(argv) != 2):
        print(__doc__, file=sys.stderr)
        return 2
    if argv[1] == "--selftest":
        return cmd_selftest()
    parser = argparse.ArgumentParser(prog=f"capacity_text_gate.py {argv[1]}", add_help=False)
    parser.add_argument("--shards", type=int)
    parser.add_argument("--shard", type=int)
    parser.add_argument("--part")
    parser.add_argument("ids", nargs="*")
    try:
        args = parser.parse_intermixed_args(argv[2:])
    except SystemExit:
        return 2
    shard: cost.Selection | None = None
    if args.part is not None:
        if args.shards is not None or args.shard is not None:
            print("  capacity-text: give a part or --shards N --shard K, not both", file=sys.stderr)
            return 2
        try:
            cost.part_cases(args.part, {}, [])
        except ValueError as e:
            print(f"  capacity-text: {e}", file=sys.stderr)
            return 2
        shard = args.part
    elif args.shards is not None or args.shard is not None:
        if args.shards is None or args.shard is None or not 0 <= args.shard < args.shards:
            print("  capacity-text: give --shards N and --shard K with 0 <= K < N", file=sys.stderr)
            return 2
        shard = (args.shards, args.shard)
    sys.stdout.reconfigure(line_buffering=True)
    return cmd_run(argv[1][2:], shard, args.ids)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))
