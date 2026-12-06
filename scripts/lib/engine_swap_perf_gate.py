#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The performance rule of an engine swap: a build's default moves from the tokio engine to the
cooperative one only when the cooperative engine is no worse on every cell measured for it.

## The rule

docs/design/tokio-engine-exit.md, A5 and section 6, decision 5: a default moves to the cooperative
engine only when it is no worse than the tokio engine on every performance cell measured for that
preset, within the matrix's tolerance. No losing cell is accepted. If the single-engine router
loses, its swap waits for the router's thread-per-core step; the client and peer swap does not wait
for the router.

## The table

`deploy/engine_swap_perf.json`, schema `wz-engine-swap-perf/1`: one row a swap, each naming the
builds it moves and the cells it is read on.

    {"about": ..., "schema": ...,
     "swaps": {"<swap>": {"step": "<step of the note>",
                          "router": <bool>,
                          "builds": [{"case": "<size case>"} | {"package": "<name>"}
                                     | {"case": "<size case>", "beside": "<size case>"}, ...],
                          "cells": {"<cell>": {"unit": ..., "better": "higher" | "lower",
                                               "source": "<where the cell is defined>",
                                               "tokio": <number or null>,
                                               "coop": <number or null>,
                                               "run": "<the run both were read in>" | null,
                                               "loses": {"why": ..., "paid_by": "<step>"}}}}}}

`loses` is optional: the mark of a cell the cooperative engine is known to lose before or
after it is read, with why and the step that pays the loss off (decision 5: the router's swap
waits for T8's thread-per-core router if a cell loses). It is printed with the swap's state, so a
losing cell is on the table and not only in a reading. It excuses nothing: a build on the
cooperative engine with a marked cell lost fails as with any lost cell, and a mark on a cell the
reading holds is stale and fails.

A build is a size case of `capability_cost_gate.py` (its package and features are read there, so a
case keeps one definition), or a package with its default features. Every size case of the zenoh-c
ABI (`capic-*`) is a build of exactly one swap, and a case whose features turn on `router-node` is
a build of the swap marked `router` alone: the router's builds wait for the router's cells.

A build marked `beside` is the cooperative twin of a build of the same swap that stays on the
tokio engine (decision 5: a coop build that does not move the default, whose size is read before
the swap's cells are). It is not held to the swap's cells, since no default moves with it; it is
held to its partner instead. The partner is a plain size case of the same swap and on the tokio
engine: the moment the partner moves to the cooperative engine the default has moved, and the
rule of the cells applies to it, so a twin beside it is a finding. A twin outlives its swap only
until the swap is READY: then the default can move, and the twin is either the build that
replaces its partner or nothing.

A cell is measured when both engines' figures and the run they were read in are filled, and
unmeasured when none is; a cell half filled is malformed. The tolerance is the performance
matrix's, read from `deploy/pico_perf_ceiling.json`, so the two rules cannot drift apart.

## Which engine a build is on

Read off the manifests by the exit ratchet's reader (`tokio_exit_ratchet.py`): a build is on the
tokio engine when its package depends on the tokio engine without a feature, or a feature the build
turns on activates it. Otherwise it is on the cooperative engine.

## The rules of --check

    a build on the cooperative engine whose swap has a cell not
    measured                                                       FAIL
    a build on the cooperative engine whose swap has a cell the
    cooperative engine loses beyond the tolerance                  FAIL
    a zenoh-c size case in no swap, or in two                      FAIL
    a case that turns on router-node in a swap not marked router   FAIL
    a beside build whose partner is not a plain case of its swap   FAIL
    a beside build whose partner is on the cooperative engine      FAIL
    a beside build that is itself on the tokio engine              FAIL
    a beside build in a swap that is READY                         FAIL
    a cell marked `loses` that the reading holds (a stale mark)    FAIL
    a build that names no size case or no workspace package        FAIL
    a malformed table                                              FAIL
    a swap whose builds are all still on the tokio engine          its state printed: READY (every
                                                                   cell held), LOSING (the cells
                                                                   named) or NOT-MEASURED

A build already on the cooperative engine is judged; one still on tokio is only reported, since its
cells are what the step that swaps it reads first.

## Modes

    --selftest          every rule driven through a fixture that breaks it, and a clean one
    --check             judge the committed table against this tree's manifests and size cases

`--metadata PATH` reads a saved `cargo metadata --no-deps --format-version 1` document in
place of running cargo.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import tokio_exit_ratchet  # noqa: E402  (the one reader of which crates reach the tokio engine)

ROOT = Path(__file__).resolve().parents[2]
TABLE = Path("deploy/engine_swap_perf.json")
SCHEMA = "wz-engine-swap-perf/1"
# The performance matrix's table, whose tolerance a swap is read within (A5).
TOLERANCE_TABLE = Path("deploy/pico_perf_ceiling.json")
TABLE_KEYS = {"about", "schema", "swaps"}
SWAP_KEYS = {"step", "router", "builds", "cells"}
# A build of a swap: a size case, a package with its defaults, or a size case beside its partner.
BUILD_FORMS = ({"case"}, {"package"}, {"case", "beside"})
CELL_KEYS = {"unit", "better", "source", "tokio", "coop", "run"}
# The optional mark of a cell the cooperative engine loses, and the keys it holds.
LOSES = "loses"
LOSES_KEYS = {"why", "paid_by"}
BETTER = ("higher", "lower")
# The size cases of the zenoh-c ABI, each of which some swap moves.
ZENOH_C_CASE = "capic-"
# The feature of the zenoh-c ABI that holds a router: its builds wait for the router's cells.
ROUTER_FEATURE = "router-node"


class Malformed(ValueError):
    """A table that cannot be judged."""


@dataclass(frozen=True)
class Build:
    """What a build turns on: its package, and its features (None: the package's defaults)."""
    package: str
    features: tuple[str, ...] | None


def _number(value: object) -> bool:
    return (isinstance(value, (int, float)) and not isinstance(value, bool)
            and math.isfinite(value) and value > 0)


def parse_table(text: str) -> dict:
    try:
        table = json.loads(text)
    except json.JSONDecodeError as err:
        raise Malformed(f"the table is not JSON: {err}") from None
    if not isinstance(table, dict) or set(table) != TABLE_KEYS:
        raise Malformed(f"the table's keys are not {sorted(TABLE_KEYS)}")
    if table["schema"] != SCHEMA:
        raise Malformed(f"the table's schema is {table['schema']!r}, not {SCHEMA!r}")
    swaps = table["swaps"]
    if not isinstance(swaps, dict) or not swaps:
        raise Malformed("`swaps` is not a non-empty object")
    if sum(1 for s in swaps.values() if isinstance(s, dict) and s.get("router") is True) != 1:
        raise Malformed("exactly one swap is marked `router`")
    for name, swap in swaps.items():
        if not isinstance(swap, dict) or set(swap) != SWAP_KEYS:
            raise Malformed(f"swap {name}: its keys are not {sorted(SWAP_KEYS)}")
        if not isinstance(swap["step"], str) or not isinstance(swap["router"], bool):
            raise Malformed(f"swap {name}: `step` is a string and `router` a boolean")
        builds = swap["builds"]
        if not isinstance(builds, list) or not builds:
            raise Malformed(f"swap {name}: `builds` is not a non-empty list")
        for build in builds:
            if not (isinstance(build, dict) and set(build) in BUILD_FORMS
                    and all(isinstance(v, str) and v for v in build.values())):
                raise Malformed(f"swap {name}: a build is one of {{\"case\": ...}}, "
                                "{\"package\": ...} and {\"case\": ..., \"beside\": ...}")
        cells = swap["cells"]
        if not isinstance(cells, dict) or not cells:
            raise Malformed(f"swap {name}: `cells` is not a non-empty object: a swap read on no "
                            "cell would read as held")
        for cell, row in cells.items():
            where = f"swap {name}, cell {cell}"
            if not isinstance(row, dict) or set(row) - {LOSES} != CELL_KEYS:
                raise Malformed(f"{where}: its keys are not {sorted(CELL_KEYS)}, and {LOSES!r} "
                                "at most beside them")
            mark = row.get(LOSES)
            if LOSES in row and not (isinstance(mark, dict) and set(mark) == LOSES_KEYS
                                     and all(isinstance(v, str) and v for v in mark.values())):
                raise Malformed(f"{where}: {LOSES!r} is {{\"why\": ..., \"paid_by\": ...}}, both "
                                "non-empty strings")
            if row["better"] not in BETTER:
                raise Malformed(f"{where}: `better` is one of {list(BETTER)}")
            if not all(isinstance(row[k], str) and row[k] for k in ("unit", "source")):
                raise Malformed(f"{where}: `unit` and `source` are non-empty strings")
            filled = [row["tokio"] is not None, row["coop"] is not None, row["run"] is not None]
            if any(filled) and not all(filled):
                raise Malformed(f"{where}: half filled; a cell is read on both engines in one run")
            if all(filled) and not (_number(row["tokio"]) and _number(row["coop"])
                                    and isinstance(row["run"], str) and row["run"]):
                raise Malformed(f"{where}: its figures are positive numbers and its run a name")
    return table


def cell_state(row: Mapping, tolerance: float) -> str:
    """`unmeasured`, `held` or `lost`: the cooperative figure against the tokio one."""
    if row["tokio"] is None:
        return "unmeasured"
    tokio, coop = float(row["tokio"]), float(row["coop"])
    if row["better"] == "higher":
        lost = coop < tokio * (1 - tolerance)
    else:
        lost = coop > tokio * (1 + tolerance)
    return "lost" if lost else "held"


def judge(table: dict, cases: Mapping[str, Build], packages: set[str],
          engine_of: Callable[[Build], str], closes_over: Callable[[Build, str], bool],
          tolerance: float) -> tuple[list[str], list[str]]:
    """The FAIL lines and the report lines of the table against the size cases, the workspace's
    packages and the engine each build is on."""
    fails: list[str] = []
    notes: list[str] = []
    seen: dict[str, list[str]] = {}
    for name, swap in table["swaps"].items():
        states = {cell: cell_state(row, tolerance) for cell, row in swap["cells"].items()}
        lost = sorted(c for c, s in states.items() if s == "lost")
        unmeasured = sorted(c for c, s in states.items() if s == "unmeasured")
        on_coop = []
        plain = {spec["case"] for spec in swap["builds"] if set(spec) == {"case"}}
        twins = [f"{spec['case']} beside {spec['beside']}" for spec in swap["builds"]
                 if "beside" in spec]
        for spec in swap["builds"]:
            if "case" in spec:
                label = spec["case"]
                build = cases.get(label)
                if build is None:
                    fails.append(f"FAIL swap {name}: {label} is no size case")
                    continue
                seen.setdefault(label, []).append(name)
                if not swap["router"] and closes_over(build, ROUTER_FEATURE):
                    fails.append(f"FAIL swap {name}: {label} turns on {ROUTER_FEATURE}, so it "
                                 "is a build of the router's swap")
                if "beside" in spec:
                    # A twin moves no default, so the cells do not judge it; its partner does.
                    fails.extend(f"FAIL swap {name}: {line}" for line in beside_findings(
                        label, build, spec["beside"], plain, cases, engine_of,
                        not lost and not unmeasured))
                    continue
            else:
                label = spec["package"]
                if label not in packages:
                    fails.append(f"FAIL swap {name}: {label} is no workspace package")
                    continue
                build = Build(label, None)
            if engine_of(build) == "coop":
                on_coop.append(label)
        if on_coop:
            for cell in unmeasured:
                fails.append(f"FAIL swap {name}: {', '.join(on_coop)} on the cooperative engine "
                             f"with cell {cell} not measured on both engines")
            for cell in lost:
                fails.append(f"FAIL swap {name}: {', '.join(on_coop)} on the cooperative engine "
                             f"with cell {cell} lost to the tokio engine")
        marked = {cell: row[LOSES] for cell, row in swap["cells"].items() if LOSES in row}
        for cell in sorted(marked):
            if states[cell] == "held":
                fails.append(f"FAIL swap {name}: cell {cell} is marked as lost to the tokio "
                             f"engine (paid by {marked[cell]['paid_by']}) and the reading holds "
                             "it: the mark is stale")
        state = ("LOSING " + ", ".join(lost) if lost
                 else "NOT-MEASURED " + ", ".join(unmeasured) if unmeasured else "READY")
        state += "".join(f"; marked losing, paid by {paid_by} ({why}): {', '.join(cells)}"
                         for (paid_by, why), cells in marks_by_payer(marked))
        where = "on the cooperative engine" if on_coop else "on the tokio engine"
        if twins:
            where += f" ({', '.join(twins)})"
        notes.append(f"swap {name} ({swap['step']}), {where}: {state}")
    for case in sorted(c for c in cases if c.startswith(ZENOH_C_CASE)):
        rows = seen.get(case, [])
        if len(rows) != 1:
            fails.append(f"FAIL {case} is a build of {len(rows)} swaps ({', '.join(rows)}), "
                         "not of one")
    return fails, notes


def marks_by_payer(marked: Mapping[str, Mapping]) -> list[tuple[tuple[str, str], list[str]]]:
    """The marked cells of a swap grouped by the step that pays them off and why, in name order."""
    groups: dict[tuple[str, str], list[str]] = {}
    for cell in sorted(marked):
        groups.setdefault((marked[cell]["paid_by"], marked[cell]["why"]), []).append(cell)
    return sorted(groups.items())


def beside_findings(label: str, build: Build, partner: str, plain: set[str],
                    cases: Mapping[str, Build], engine_of: Callable[[Build], str],
                    ready: bool) -> list[str]:
    """What is wrong with `label`, a build marked beside `partner` in a swap whose plain size
    cases are `plain` and whose cells are all held when `ready`; empty when it stands."""
    out = []
    if partner not in plain or partner not in cases:
        out.append(f"{label} stands beside {partner}, which is no plain size case of this swap")
    elif engine_of(cases[partner]) == "coop":
        out.append(f"{label} stands beside {partner}, which is on the cooperative engine: the "
                   "default has moved, so the cells judge it and the twin is no longer one")
    if engine_of(build) != "coop":
        out.append(f"{label} stands beside {partner} on the tokio engine, where a twin of a "
                   "tokio build is the same build")
    if ready:
        out.append(f"{label} stands beside {partner} in a swap whose cells are all held: the "
                   "default can move, so the twin replaces its partner or goes")
    return out


# --- what a build is, read off the size cases and the manifests -----------------------------------


def size_cases() -> dict[str, Build]:
    import capability_cost_gate  # the one definition of a size case's build

    out = {}
    for case in capability_cost_gate.CASES:
        if case.features_from is not None:
            continue
        feats = None if case.features is None else tuple(
            f for f in case.features.split(",") if f)
        out[case.id] = Build(case.package, feats)
    return out


def own_closure(pkg: tokio_exit_ratchet.Package, features: tuple[str, ...] | None) -> set[str]:
    """The package's own features a build turns on, closed over the features they name."""
    todo = ["default"] if features is None else list(features)
    out: set[str] = set()
    while todo:
        f = todo.pop()
        if f in out or f not in pkg.features:
            continue
        out.add(f)
        todo.extend(e for e in pkg.features[f] if ":" not in e and "/" not in e)
    return out


def engine_reader(ws: dict[str, tokio_exit_ratchet.Package]) -> tuple[
        Callable[[Build], str], Callable[[Build, str], bool]]:
    reach = tokio_exit_ratchet.Reach(ws, weak=False)

    def engine_of(build: Build) -> str:
        if reach.always(build.package):
            return "tokio"
        on = own_closure(ws[build.package], build.features)
        return "tokio" if any(reach.feature(build.package, f) for f in on) else "coop"

    def closes_over(build: Build, feature: str) -> bool:
        return feature in own_closure(ws[build.package], build.features)

    return engine_of, closes_over


# --- selftest -------------------------------------------------------------------------------------


def _cell(better: str = "higher", tokio: float | None = None, coop: float | None = None) -> dict:
    return {"unit": "messages/s", "better": better, "source": "docs/x.md section 5",
            "tokio": tokio, "coop": coop, "run": None if tokio is None else "run-1"}


def _marked(cell: dict, why: str = "one engine thread", paid_by: str = "T8") -> dict:
    return dict(cell, loses={"why": why, "paid_by": paid_by})


def _table(client_cells: dict, router_cells: dict) -> dict:
    return {"about": "fixture", "schema": SCHEMA, "swaps": {
        "client": {"step": "T6", "router": False,
                   "builds": [{"case": "capic-client"}, {"case": "capic-peer"}],
                   "cells": client_cells},
        "router": {"step": "T5", "router": True,
                   "builds": [{"case": "capic-router-node"},
                              {"case": "capic-router-node-coop", "beside": "capic-router-node"}],
                   "cells": router_cells},
        "rust": {"step": "T7", "router": False, "builds": [{"package": "zenoh"}],
                 "cells": {"fan-in": _cell("lower")}},
    }}


def selftest() -> int:
    failures: list[str] = []
    cases_run = 0

    def expect(label: str, ok: bool) -> None:
        nonlocal cases_run
        cases_run += 1
        if not ok:
            failures.append(label)

    cases = {"capic-client": Build("wz-capi-c", ()), "capic-peer": Build("wz-capi-c", ("peer",)),
             "capic-router-node": Build("wz-capi-c", ("engine-tokio", "router-node")),
             "capic-router-node-coop": Build("wz-capi-c", ("os-host", "router-node")),
             "pico-default": Build("wz-capi-pico", None)}
    packages = {"wz-capi-c", "wz-capi-pico", "zenoh"}

    def run(table: dict, coop: set[str] = frozenset(), tol: float = 0.05,
            cases: Mapping[str, Build] = cases):
        # `os-host` is the cooperative engine's own feature, so a build naming it is on it.
        def engine_of(b: Build) -> str:
            key = b.package if b.features is None else f"{b.package}:{','.join(b.features)}"
            return "coop" if key in coop or "os-host" in (b.features or ()) else "tokio"

        def closes(b: Build, f: str) -> bool:
            return f in (b.features or ())

        return judge(parse_table(json.dumps(table)), cases, packages, engine_of, closes, tol)

    unmeasured = _table({"thr": _cell()}, {"fan-out": _cell()})
    fails, notes = run(unmeasured)
    expect("every build on tokio with no cell measured passes, its state NOT-MEASURED",
           fails == [] and any("swap client" in n and "NOT-MEASURED thr" in n for n in notes))
    fails, _ = run(unmeasured, coop={"wz-capi-c:peer"})
    expect("a build moved to the cooperative engine with a cell unmeasured fails",
           any("capic-peer on the cooperative engine with cell thr not measured" in f
               for f in fails))
    losing = _table({"thr": _cell("higher", 100.0, 90.0), "rtt": _cell("lower", 10.0, 10.4)},
                    {"fan-out": _cell()})
    fails, notes = run(losing)
    expect("a losing cell of a swap still on tokio is reported, not failed",
           fails == [] and any("LOSING thr" in n for n in notes))
    fails, _ = run(losing, coop={"wz-capi-c:"})
    expect("a build moved with a losing cell fails, and a cell inside the tolerance does not",
           any("cell thr lost" in f for f in fails) and not any("rtt" in f for f in fails))
    lower_lost = _table({"rtt": _cell("lower", 10.0, 10.6)}, {"fan-out": _cell()})
    fails, _ = run(lower_lost, coop={"wz-capi-c:"})
    expect("a lower-is-better cell above the tolerance is lost", any("cell rtt lost" in f
                                                                     for f in fails))
    held = _table({"thr": _cell("higher", 100.0, 96.0)}, {"fan-out": _cell()})
    fails, notes = run(held, coop={"wz-capi-c:", "wz-capi-c:peer"})
    expect("a swap moved with every cell held passes, READY",
           fails == [] and any("swap client" in n and "READY" in n for n in notes))
    fails, _ = run(held, coop={"wz-capi-c:", "wz-capi-c:peer"}, tol=0.03)
    expect("the tolerance given is the one applied", any("cell thr lost" in f for f in fails))
    fails, _ = run(unmeasured, coop={"zenoh"})
    expect("a package build moved without its cells fails",
           any("swap rust: zenoh on the cooperative engine" in f for f in fails))
    fails, _ = run(held, coop={"wz-capi-c:engine-tokio,router-node"})
    expect("the router's build moved without the router's cells fails, the client's swap aside",
           any("swap router: capic-router-node" in f for f in fails)
           and not any("swap client" in f for f in fails))

    # A cell marked as lost, with the step that pays it off.
    marked = _table({"thr": _marked(_cell()), "rtt": _marked(_cell("lower")), "lat": _cell("lower")},
                    {"fan-out": _cell()})
    fails, notes = run(marked)
    expect("cells marked losing and unmeasured pass on tokio, printed with the state, grouped",
           fails == [] and any("swap client" in n and "NOT-MEASURED lat, rtt, thr; marked losing, "
                               "paid by T8 (one engine thread): rtt, thr" in n for n in notes))
    fails, _ = run(marked, coop={"wz-capi-c:"})
    expect("a mark excuses no unmeasured cell of a build on the cooperative engine",
           any("capic-client on the cooperative engine with cell thr not measured" in f
               for f in fails))
    marked_lost = _table({"thr": _marked(_cell("higher", 100.0, 50.0), paid_by="T9")},
                         {"fan-out": _cell()})
    fails, notes = run(marked_lost)
    expect("a marked cell the reading loses is reported LOSING with its payer, not failed on tokio",
           fails == [] and any("LOSING thr; marked losing, paid by T9 (one engine thread): thr" in n
                               for n in notes))
    fails, _ = run(marked_lost, coop={"wz-capi-c:"})
    expect("a mark excuses no lost cell of a build on the cooperative engine",
           any("cell thr lost to the tokio engine" in f for f in fails))
    stale = _table({"thr": _marked(_cell("higher", 100.0, 99.0))}, {"fan-out": _cell()})
    fails, _ = run(stale)
    expect("a mark on a cell the reading holds is stale and fails, every build still on tokio",
           any("cell thr is marked as lost to the tokio engine (paid by T8) and the reading holds "
               "it: the mark is stale" in f for f in fails))
    two_payers = _table({"thr": _marked(_cell()), "rtt": _marked(_cell("lower"), "other", "T7")},
                        {"fan-out": _cell()})
    _, notes = run(two_payers)
    expect("marks of two payers are printed as two groups",
           any("paid by T7 (other): rtt; marked losing, paid by T8 (one engine thread): thr" in n
               for n in notes))

    # The cooperative twin of a build that stays on tokio (decision 5).
    fails, notes = run(unmeasured)
    expect("a twin beside a tokio build of its swap stands while the swap's cells are unmeasured, "
           "and is reported beside it",
           not any("capic-router-node-coop" in f for f in fails)
           and any("capic-router-node-coop beside capic-router-node" in n for n in notes))
    elsewhere = _table({"thr": _cell()}, {"fan-out": _cell()})
    elsewhere["swaps"]["router"]["builds"][1]["beside"] = "capic-peer"
    fails, _ = run(elsewhere)
    expect("(1) a twin whose partner is not a plain case of its own swap fails",
           any("capic-router-node-coop stands beside capic-peer, which is no plain size case"
               in f for f in fails))
    chained = _table({"thr": _cell()}, {"fan-out": _cell()})
    chained["swaps"]["router"]["builds"][1]["beside"] = "capic-router-node-coop"
    fails, _ = run(chained)
    expect("(1) a twin beside a twin, itself, is beside no plain case and fails",
           any("beside capic-router-node-coop, which is no plain size case" in f for f in fails))
    fails, _ = run(unmeasured, coop={"wz-capi-c:engine-tokio,router-node"})
    expect("(2) a twin whose partner moved to the cooperative engine fails, and the partner is "
           "judged by the unmeasured cells",
           any("beside capic-router-node, which is on the cooperative engine" in f for f in fails)
           and any("swap router: capic-router-node on the cooperative engine with cell fan-out "
                   "not measured" in f for f in fails))
    on_tokio = dict(cases, **{"capic-router-node-coop": Build("wz-capi-c", ("router-node",))})
    fails, _ = run(unmeasured, cases=on_tokio)
    expect("a twin that is itself on the tokio engine fails",
           any("capic-router-node-coop stands beside capic-router-node on the tokio engine" in f
               for f in fails))
    ready = _table({"thr": _cell()}, {"fan-out": _cell("higher", 100.0, 99.0)})
    fails, _ = run(ready)
    expect("(3) a twin left in a swap whose cells are all held fails",
           any("capic-router-node-coop stands beside capic-router-node in a swap whose cells "
               "are all held" in f for f in fails))
    losing_router = _table({"thr": _cell()}, {"fan-out": _cell("higher", 100.0, 50.0),
                                              "heap": _cell("lower")})
    fails, _ = run(losing_router)
    half = _table({"thr": _cell()}, {"fan-out": _cell("higher", 100.0, 99.0),
                                     "heap": _cell("lower")})
    fails_half, _ = run(half)
    expect("a twin stands while its swap loses a cell or has one unmeasured, the swap not done",
           fails == [] and fails_half == [])

    missing = _table({"thr": _cell()}, {"fan-out": _cell()})
    missing["swaps"]["client"]["builds"] = [{"case": "capic-client"}]
    fails, _ = run(missing)
    expect("a zenoh-c case in no swap fails", any("capic-peer is a build of 0 swaps" in f
                                                  for f in fails))
    twice = _table({"thr": _cell()}, {"fan-out": _cell()})
    twice["swaps"]["router"]["builds"].append({"case": "capic-peer"})
    fails, _ = run(twice)
    expect("a zenoh-c case in two swaps fails", any("capic-peer is a build of 2 swaps" in f
                                                    for f in fails))
    misplaced = _table({"thr": _cell()}, {"fan-out": _cell()})
    misplaced["swaps"]["client"]["builds"].append({"case": "capic-router-node"})
    misplaced["swaps"]["router"]["builds"] = [{"package": "zenoh"}]
    fails, _ = run(misplaced)
    expect("a router-node build outside the router's swap fails",
           any("capic-router-node turns on router-node" in f for f in fails))
    unknown = _table({"thr": _cell()}, {"fan-out": _cell()})
    unknown["swaps"]["client"]["builds"].append({"case": "capic-gone"})
    unknown["swaps"]["rust"]["builds"] = [{"package": "wz-gone"}]
    fails, _ = run(unknown)
    expect("a build naming no case or no package fails",
           any("capic-gone is no size case" in f for f in fails)
           and any("wz-gone is no workspace package" in f for f in fails))

    def refused(table: dict) -> bool:
        try:
            parse_table(json.dumps(table))
        except Malformed:
            return True
        return False

    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["client"]["cells"]["thr"]["coop"] = 1.0
    expect("a half-filled cell is refused", refused(bad))
    bad = _table({"thr": _cell("higher", 1.0, 1.0)}, {"fan-out": _cell()})
    bad["swaps"]["client"]["cells"]["thr"]["run"] = None
    expect("a cell filled with no run is refused", refused(bad))
    bad = _table({"thr": _cell("higher", 0.0, 1.0)}, {"fan-out": _cell()})
    expect("a figure that is not a positive number is refused", refused(bad))
    bad = _table({"thr": _cell("sideways")}, {"fan-out": _cell()})
    expect("a cell with no direction is refused", refused(bad))
    bad = _table({}, {"fan-out": _cell()})
    expect("a swap with no cell is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["client"]["router"] = True
    expect("two swaps marked router are refused", refused(bad))
    for mark in ({"why": "x"}, {"why": "", "paid_by": "T8"}, "T8",
                 {"why": "x", "paid_by": "T8", "when": "later"}):
        bad = _table({"thr": _cell()}, {"fan-out": _cell()})
        bad["swaps"]["client"]["cells"]["thr"]["loses"] = mark
        expect(f"a mark that is not a why and a payer, both named, is refused ({mark!r})",
               refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["client"]["cells"]["thr"]["held"] = True
    expect("a cell key beside the mark is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["schema"] = "wz-engine-swap-perf/0"
    expect("another schema is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["client"]["builds"] = [{"case": "capic-client", "package": "wz-capi-c"}]
    expect("a build naming both a case and a package is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["router"]["builds"][1] = {"package": "wz-capi-c", "beside": "capic-router-node"}
    expect("a package beside a case is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["router"]["builds"][1]["beside"] = ""
    expect("a twin beside no name is refused", refused(bad))

    meta = tokio_exit_ratchet._fixture()
    ws = tokio_exit_ratchet.read_workspace(meta)
    engine_of, closes_over = engine_reader(ws)
    expect("a build whose package depends on the engine without a feature is on tokio",
           engine_of(Build("wz-capi-c", ())) == "tokio")
    expect("a build that turns on a feature activating the engine is on tokio",
           engine_of(Build("wz-capi-pico", ("chain",))) == "tokio")
    expect("a build whose features only forward to the engine is on the cooperative one",
           engine_of(Build("wz-capi-pico", ("weak", "clean"))) == "coop")
    expect("a build of the package's defaults reads its default features",
           engine_of(Build("zenoh", None)) == "coop"
           and engine_of(Build("zenoh", ("bare-optional",))) == "tokio")
    expect("a feature's closure is followed for router-node",
           closes_over(Build("wz-capi-pico", ("chain",)), "engine-tokio")
           and not closes_over(Build("wz-capi-pico", ("clean",)), "engine-tokio"))

    if failures:
        for label in failures:
            print(f"engine_swap_perf_gate selftest: FAIL {label}")
        return 1
    print(f"engine_swap_perf_gate selftest: {cases_run} cases pass")
    return 0


def check(meta_path: Path | None) -> int:
    try:
        table = parse_table((ROOT / TABLE).read_text(encoding="utf-8"))
        tolerance = json.loads((ROOT / TOLERANCE_TABLE).read_text(encoding="utf-8"))["tolerance"]
        if not isinstance(tolerance, (int, float)) or not 0 <= tolerance < 1:
            raise Malformed(f"{TOLERANCE_TABLE}: `tolerance` is not a share under 1")
        meta = (json.loads(meta_path.read_text(encoding="utf-8")) if meta_path
                else tokio_exit_ratchet.cargo_metadata())
        ws = tokio_exit_ratchet.read_workspace(meta)
    except (Malformed, tokio_exit_ratchet.Malformed, OSError, KeyError) as err:
        print(f"engine_swap_perf_gate: FAIL {err}")
        return 1
    cases = {k: b for k, b in size_cases().items() if b.package in ws}
    engine_of, closes_over = engine_reader(ws)
    fails, notes = judge(table, cases, set(ws), engine_of, closes_over, float(tolerance))
    for line in fails:
        print(f"engine_swap_perf_gate: {line}")
    for line in notes:
        print(f"engine_swap_perf_gate:   {line}")
    print(f"engine_swap_perf_gate: {'FAIL' if fails else 'PASS'} (tolerance {tolerance})")
    return 1 if fails else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    parser.add_argument("--metadata", type=Path)
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    return check(args.metadata)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
