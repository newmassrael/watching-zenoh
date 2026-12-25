#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the performance rule of an engine swap: a build's default moves from the tokio engine to the
cooperative one only when the cooperative engine wins every cell measured for it.

## The rule

docs/design/tokio-engine-exit.md, A5 and section 6, decision 5 (owner, 2026-12-06): a default moves
to the cooperative engine only when it is better than the tokio engine on every performance cell
measured for that preset. A cell the two engines tie on, or one the cooperative engine leads by
less than its boots can tell from noise, is not won, and the swap waits. If the single-engine
router does not win every cell, its swap waits for the router's thread-per-core step; the client
and peer swap does not wait for the router.

A build already moved whose package reaches the tokio engine no more has no engine to go back to,
and is judged on what was read: a cell lost fails it, a cell tied is named, not won and no failure, and
a cell not measured is an open debt named in the table, neither won nor `unread` (owner,
2026-12-25, the same decision). The table marks such a build `moved`; every other build is held by a
tied cell and by one not measured, whatever debt it names.

## What winning a cell is

A cell is read over alternating boots of the two engines (`scripts/pico-compare.sh parity
c-engines`, 24 of each by default) and judged as `kit_compare.py` judges every cell of a host run
(decision D1 of docs/upstream-parity.md): the ratio of the median of the cooperative engine's boot
figures to the median of the tokio engine's, with its 95% bootstrap interval over the boots
(resampled with replacement, seeded). The cell is won when the whole interval is on the
cooperative engine's side of 1: below 1 for a figure better when lower, above 1 for one better
when higher. An interval that holds 1 (a tie, or a lead inside the noise of the boots) or lies on
the tokio side is not won. No margin wins a cell: there is no tolerance, only the interval.

## The table

`deploy/engine_swap_perf.json`, schema `wz-engine-swap-perf/2`: one row a swap, each naming the
builds it moves and the cells it is read on.

    {"about": ..., "schema": ...,
     "swaps": {"<swap>": {"step": "<step of the note>",
                          "router": <bool>,
                          "builds": [{"case": "<size case>"} | {"package": "<name>"}
                                     | {"case": "<size case>", "beside": "<size case>"}
                                     | {"case": "<size case>", "moved": "<the ruling>"}
                                     | {"package": "<name>", "moved": "<the ruling>"}, ...],
                          "cells": {"<cell>": {"unit": ..., "better": "higher" | "lower",
                                               "source": "<where the cell is defined>",
                                               "row": {"family": "<parity family>",
                                                       "metric": "<metric>"} | null,
                                               "tokio": <median or null>,
                                               "coop": <median or null>,
                                               "ratio": <coop over tokio or null>,
                                               "interval": [<low>, <high>] | null,
                                               "boots": {"tokio": <n>, "coop": <n>} | null,
                                               "run": "<the run both were read in>" | null,
                                               "loses": {"why": ..., "paid_by": "<debt>"},
                                               "unread": {"why": ...},
                                               "unmeasured": {"why": ...}
                                                             | {"why": ..., "debt": "<debt>",
                                                                "against": "<row>",
                                                                "physical_cores": <n>}}}}}}

`loses` is optional: the mark of a cell the cooperative engine is known not to win, before or
after it is read, with why and the debt it is filed under: an open debt of the store's inventory,
which `scripts/lib/perf_landings.py --check` holds every measured cell not won to name (a step of
the note, as T8's thread-per-core router for the router's swap under decision 5, is how a debt is
paid, not who owns it). It is printed with the swap's state, so
such a cell is on the table and not only in a reading. It excuses nothing: a build on the
cooperative engine with a marked cell not won fails as with any cell not won, and a mark on a
cell the reading wins is stale and fails.

`unread` is optional too: the mark of a cell no reading can be taken of, because no machine that
holds a measurement still can hold the cell, with why. Decision 5 judges the cells that were
measured, so such a cell does not hold its swap back, and it is not won either: it is printed with
its swap's state by name, and a swap that has one is never WINNING. The mark goes when the cell is
read: a filled cell that still has it is malformed. So is a cell marked `loses` as well, since a
cell known to lose is not one whose outcome is unknown.

`unmeasured` is the mark of a cell a machine can hold and no run has read yet, with why: it holds
its swap back as any cell not measured does, and is printed with its swap's state. A cell with no
figures holds exactly one of `unread` and `unmeasured`, so no cell is in the table with neither a
figure nor a reason; the mark goes when the cell is read, and a filled cell that still has it is
malformed. `loses` may stand beside `unmeasured`, a cell known to lose before it is read.

The mark of a cell that no longer holds a `moved` build names the debt it is owed to as well. What
is left to ask of such a cell is not the tokio engine, which is going, but upstream's router: so the
mark names the row of `deploy/ap_superiority.json` that reads the same load against zenohd
(`against`), the debt that row is owed to, which `scripts/lib/perf_landings.py --check` holds to be
an open debt of the store, and the physical cores the host of the reading needs. A mark whose row is
gone, or is owed to another debt or to none (it is won), is stale and fails.

A measured cell holds the run's own row of it (`kit_compare.py --format rows`, the cooperative
build as the image and the tokio one as the reference: `image_value`, `reference_value`,
`ratio`, `interval`, `boots`), never a figure worked out by hand. A cell's `row` names where a
run holds it: the family of a `scripts/pico-compare.sh` run (`parity`'s, or `fanin-engines`, the
engine pair of `fanin`, whose `rows.json` is `scripts/host-bench/fanin.py`'s) and the metric of
its row. The run of that family writes those cells itself (`--cells-of-run`, which the run
calls), and `--fill` puts them in the table; a cell with no `row` is read by a run of another kind.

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
until the swap is WINNING: then the default can move, and the twin is either the build that
replaces its partner or nothing.

A cell is measured when its figures and the run they were read in are filled, and unmeasured when
none is (marked `unread` or `unmeasured`); a cell half filled is malformed. A measured cell's ratio is its two medians' (to the four
places a row rounds it to), its interval two positive figures, the low one first, and each engine
was booted at least twice, the fewest an interval is drawn from (`kit_compare.cells`).

A build marked `moved` is a size case, or a package with its defaults, on the cooperative engine
whose package reaches the tokio engine by none of its features (a package: owner, 2026-12-26). The mark names the ruling that lets a debt stand for a cell it is
read on; it is written by hand, so no build is excused by the deletion of its tokio arm alone.

## Which engine a build is on

Read off the manifests by the exit ratchet's reader (`tokio_exit_ratchet.py`): a build is on the
tokio engine when its package depends on the tokio engine without a feature, or a feature the build
turns on activates it. Otherwise it is on the cooperative engine.

## The rules of --check

    a build on the cooperative engine whose swap has a cell not
    measured, and not marked `unread`: any such cell for a build
    not marked `moved`, one that names no debt for a moved one     FAIL
    a moved build on the tokio engine, or whose package still
    reaches it by a feature                                        FAIL
    an unmeasured cell whose debt is not the one its row of
    deploy/ap_superiority.json is owed to                          FAIL
    a build on the cooperative engine whose swap has a cell the
    cooperative engine does not win: one it loses for a moved
    build, and one it ties as well for any other                   FAIL
    a zenoh-c size case in no swap, or in two                      FAIL
    a case that turns on router-node in a swap not marked router   FAIL
    a beside build whose partner is not a plain case of its swap   FAIL
    a beside build whose partner is on the cooperative engine      FAIL
    a beside build that is itself on the tokio engine              FAIL
    a beside build in a swap that is WINNING                       FAIL
    a cell marked `loses` that the reading wins (a stale mark)     FAIL
    a build that names no size case or no workspace package        FAIL
    a cell with no figures marked neither `unread` nor
    `unmeasured`, or both                                         FAIL
    a malformed table                                              FAIL
    a swap whose builds are all still on the tokio engine          its state printed: WINNING
                                                                   (every cell won), LOSING (the
                                                                   cells lost, named), TIED (none
                                                                   lost, the tied ones named),
                                                                   NOT-MEASURED or UNREAD (every
                                                                   cell read is won, the cells no
                                                                   machine can read named)

A build already on the cooperative engine is judged; one still on tokio is only reported, since its
cells are what the step that swaps it reads first.

## Modes

    --selftest          every rule driven through a fixture that breaks it, and a clean one
    --check             judge the committed table against this tree's manifests and size cases
    --cells-of-run RUN  the cells a parity run reads, as the table holds them, from the run's
                        `rows.json` and `record.txt` (`scripts/pico-compare.sh parity` calls it)
    --fill CELLS        put what `--cells-of-run` printed into the table

`--metadata PATH` reads a saved `cargo metadata --no-deps --format-version 1` document in
place of running cargo.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
import tempfile
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import kit_compare  # noqa: E402  (the one verdict of an interval, decision D1)
import tokio_exit_ratchet  # noqa: E402  (the one reader of which crates reach the tokio engine)

#: What `--check` reads of the tree (changed_gate_selftests.py).
ARM_READS = {"--check": ("deploy/engine_swap_perf.json", "deploy/ap_superiority.json", "deploy/wz-config.toml")}

ROOT = Path(__file__).resolve().parents[2]
TABLE = Path("deploy/engine_swap_perf.json")
# The rows read against upstream's own programs, each with the debt it is owed to (null once won).
UPSTREAM_TABLE = Path("deploy/ap_superiority.json")
SCHEMA = "wz-engine-swap-perf/2"
TABLE_KEYS = {"about", "schema", "swaps"}
SWAP_KEYS = {"step", "router", "builds", "cells"}
# A build of a swap: a size case, a package with its defaults, a size case beside its partner, or one
# moved with no engine to go back to.
MOVED = "moved"
BUILD_FORMS = ({"case"}, {"package"}, {"case", "beside"}, {"case", MOVED}, {"package", MOVED})
CELL_KEYS = {"unit", "better", "source", "row", "tokio", "coop", "ratio", "interval", "boots",
             "run"}
# Where a parity run holds a cell: its family and the metric of its row.
ROW_KEYS = {"family", "metric"}
# What a measured cell holds, each filled or none.
CELL_FIGURES = ("tokio", "coop", "ratio", "interval", "boots", "run")
# The fewest boots of an engine an interval is drawn from (`kit_compare.cells`).
MIN_BOOTS = 2
# A row's ratio is rounded to four places (`kit_compare.rows`).
RATIO_PLACES = 4
# The optional mark of a cell the cooperative engine loses, and the keys it holds.
LOSES = "loses"
LOSES_KEYS = {"why", "paid_by"}
# The optional mark of a cell no machine can read, and the key it holds.
UNREAD = "unread"
UNREAD_KEYS = {"why"}
# The mark of a cell a machine can read and no run has read yet, and the keys it holds: why, and with
# them the debt it is owed to where it holds no moved build back.
UNMEASURED = "unmeasured"
UNMEASURED_KEYS = {"why"}
OWED_KEYS = {"why", "debt", "against", "physical_cores"}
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
                                "{\"package\": ...}, {\"case\": ..., \"beside\": ...}, "
                                "{\"case\": ..., \"moved\": ...} and "
                                "{\"package\": ..., \"moved\": ...}")
        cells = swap["cells"]
        if not isinstance(cells, dict) or not cells:
            raise Malformed(f"swap {name}: `cells` is not a non-empty object: a swap read on no "
                            "cell would read as held")
        for cell, row in cells.items():
            where = f"swap {name}, cell {cell}"
            if not isinstance(row, dict) or set(row) - {LOSES, UNREAD, UNMEASURED} != CELL_KEYS:
                raise Malformed(f"{where}: its keys are not {sorted(CELL_KEYS)}, and {LOSES!r}, "
                                f"{UNREAD!r} or {UNMEASURED!r} at most beside them")
            for mark, keys in ((LOSES, LOSES_KEYS), (UNREAD, UNREAD_KEYS),
                               (UNMEASURED, UNMEASURED_KEYS)):
                held = row.get(mark)
                if mark == UNMEASURED and owed(row):
                    keys = OWED_KEYS
                if mark in row and not (isinstance(held, dict) and set(held) == keys
                                        and all(isinstance(v, str) and v for k, v in held.items()
                                                if k != "physical_cores")):
                    raise Malformed(f"{where}: {mark!r} holds {sorted(keys)}, each a non-empty "
                                    "string but a count of cores")
            if owed(row) and not (type(row[UNMEASURED]["physical_cores"]) is int
                                  and row[UNMEASURED]["physical_cores"] > 0):
                raise Malformed(f"{where}: `physical_cores` is the cores its reading needs, 1 at "
                                "the least")
            if LOSES in row and UNREAD in row:
                raise Malformed(f"{where}: it is marked {LOSES!r} and {UNREAD!r}: a cell known "
                                "to lose is not one whose outcome is unknown")
            if row["better"] not in BETTER:
                raise Malformed(f"{where}: `better` is one of {list(BETTER)}")
            if not all(isinstance(row[k], str) and row[k] for k in ("unit", "source")):
                raise Malformed(f"{where}: `unit` and `source` are non-empty strings")
            held_at = row["row"]
            if held_at is not None and not (
                    isinstance(held_at, dict) and set(held_at) == ROW_KEYS
                    and all(isinstance(v, str) and v for v in held_at.values())):
                raise Malformed(f"{where}: `row` is null or the family and metric a run holds "
                                "it under")
            filled = [row[k] is not None for k in CELL_FIGURES]
            if any(filled) and not all(filled):
                raise Malformed(f"{where}: half filled; a cell is read on both engines in one run, "
                                f"with all of {list(CELL_FIGURES)}")
            if all(filled):
                for mark in (UNREAD, UNMEASURED):
                    if mark in row:
                        raise Malformed(f"{where}: it is read and still marked {mark!r}")
                measured_cell(where, row)
            elif (UNREAD in row) == (UNMEASURED in row):
                raise Malformed(f"{where}: a cell with no figures is marked {UNREAD!r} (no machine "
                                f"can read it) or {UNMEASURED!r} (no run has yet), with why, and "
                                "not both")
    return table


def owed(row: Mapping) -> bool:
    """Whether `row` is a cell not measured that names the debt it is owed to."""
    mark = row.get(UNMEASURED)
    return isinstance(mark, dict) and "debt" in mark


def measured_cell(where: str, row: Mapping) -> None:
    """Refuse a measured cell whose figures are not one row of a run."""
    if not (_number(row["tokio"]) and _number(row["coop"]) and _number(row["ratio"])
            and isinstance(row["run"], str) and row["run"]):
        raise Malformed(f"{where}: its medians and ratio are positive numbers and its run a name")
    if abs(row["ratio"] - row["coop"] / row["tokio"]) > 0.5 * 10 ** -RATIO_PLACES + 1e-12:
        raise Malformed(f"{where}: its ratio {row['ratio']} is not its medians' "
                        f"({row['coop']} over {row['tokio']})")
    interval = row["interval"]
    if not (isinstance(interval, list) and len(interval) == 2 and all(map(_number, interval))
            and interval[0] <= interval[1]):
        raise Malformed(f"{where}: its interval is two positive numbers, the low one first")
    boots = row["boots"]
    if not (isinstance(boots, dict) and set(boots) == {"tokio", "coop"}
            and all(isinstance(n, int) and not isinstance(n, bool) and n >= MIN_BOOTS
                    for n in boots.values())):
        raise Malformed(f"{where}: its boots are a count of each engine's, at least {MIN_BOOTS}")


def cell_state(row: Mapping) -> str:
    """`unread`, `unmeasured`, `won`, `tied` or `lost`: the interval of the cooperative engine's ratio to
    the tokio engine's, by decision D1. A figure better when higher is read as its inverse, a cost, so
    that one verdict judges both: the cell is won only when the whole interval is past 1, lost only when
    all of it is on the other side, and tied where it holds 1."""
    if row["interval"] is None:
        return "unread" if UNREAD in row else "unmeasured"
    low, high = (float(v) for v in row["interval"])
    if row["better"] == "higher":
        low, high = 1.0 / high, 1.0 / low
    return {"WIN": "won", "TIE": "tied", "LOSS": "lost"}[kit_compare.verdict_interval(low, high)]


def judge(table: dict, cases: Mapping[str, Build], packages: set[str],
          engine_of: Callable[[Build], str],
          closes_over: Callable[[Build, str], bool],
          reaches_tokio: Callable[[str], bool],
          upstream: Mapping[str, str | None]) -> tuple[list[str], list[str]]:
    """The FAIL lines and the report lines of the table against the size cases, the workspace's
    packages, the engine each build is on, the packages the tokio engine is reached from, and the
    debt each row read against upstream is owed to."""
    fails: list[str] = []
    notes: list[str] = []
    seen: dict[str, list[str]] = {}
    for name, swap in table["swaps"].items():
        states = {cell: cell_state(row) for cell, row in swap["cells"].items()}
        lost = sorted(c for c, s in states.items() if s == "lost")
        tied = sorted(c for c, s in states.items() if s == "tied")
        unmeasured = sorted(c for c, s in states.items() if s == "unmeasured")
        unread = sorted(c for c, s in states.items() if s == "unread")
        on_coop = []
        moved = []
        plain = {spec["case"] for spec in swap["builds"]
                 if "case" in spec and "beside" not in spec}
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
                        not lost and not tied and not unmeasured))
                    continue
            else:
                label = spec["package"]
                if label not in packages:
                    fails.append(f"FAIL swap {name}: {label} is no workspace package")
                    continue
                build = Build(label, None)
            if engine_of(build) == "coop":
                on_coop.append(label)
            if MOVED in spec:
                moved.append(label)
                if engine_of(build) != "coop":
                    fails.append(f"FAIL swap {name}: {label} is marked moved and is on the tokio "
                                 "engine")
                elif reaches_tokio(build.package):
                    fails.append(f"FAIL swap {name}: {label} is marked moved and {build.package} "
                                 "still reaches the tokio engine by a feature: there is an engine "
                                 "to go back to, so its cells hold it")
        for cell in unmeasured:
            row = swap["cells"][cell]
            held = [b for b in on_coop if not (owed(row) and b in moved)]
            if held:
                fails.append(f"FAIL swap {name}: {', '.join(held)} on the cooperative engine "
                             f"with cell {cell} not measured on both engines")
            if owed(row):
                fails.extend(f"FAIL swap {name}: cell {cell} {line}"
                             for line in debt_findings(row[UNMEASURED], upstream))
        for cell in sorted(lost + tied):
            held = [b for b in on_coop if cell in lost or b not in moved]
            if held:
                fails.append(f"FAIL swap {name}: {', '.join(held)} on the cooperative engine "
                             f"with cell {cell} not won from the tokio engine")
        marked = {cell: row[LOSES] for cell, row in swap["cells"].items() if LOSES in row}
        for cell in sorted(marked):
            if states[cell] == "won":
                fails.append(f"FAIL swap {name}: cell {cell} is marked losing (paid by "
                             f"{marked[cell]['paid_by']}) and the reading wins it: the mark is "
                             "stale")
        state = ("LOSING " + ", ".join(lost) if lost
                 else "TIED " + ", ".join(tied) if tied
                 else "NOT-MEASURED " + ", ".join(unmeasured) if unmeasured
                 else "UNREAD " + ", ".join(unread) if unread else "WINNING")
        if lost and tied:
            state += f"; tied, so not won: {', '.join(tied)}"
        state += "".join(f"; unread, so neither won nor lost: {cell} ({swap['cells'][cell][UNREAD]['why']})"
                         for cell in unread)
        state += "".join(f"; marked losing, paid by {paid_by} ({why}): {', '.join(cells)}"
                         for (paid_by, why), cells in marks_by_payer(marked))
        state += "".join(f"; not measured yet ({why}): {', '.join(cells)}"
                         for why, cells in whys_of(swap["cells"], [
                             c for c in unmeasured if not owed(swap["cells"][c])]))
        state += "".join(f"; open debt {mark['debt']}, neither won nor lost: {cell} (against "
                         f"{mark['against']}, {mark['physical_cores']} physical cores)"
                         for cell in unmeasured if owed(swap["cells"][cell])
                         for mark in [swap["cells"][cell][UNMEASURED]])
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


def debt_findings(mark: Mapping, upstream: Mapping[str, str | None]) -> list[str]:
    """What is wrong with the debt an unmeasured cell's `mark` names; empty when its row against
    upstream is owed to that debt."""
    row = mark["against"]
    if row not in upstream:
        return [f"is read against {row}, which is no row of {UPSTREAM_TABLE}"]
    if upstream[row] != mark["debt"]:
        return [f"names {mark['debt']}, and {row} of {UPSTREAM_TABLE} is owed to "
                f"{upstream[row] or 'none: it is won, so the cell goes'}"]
    return []


def whys_of(cells: Mapping[str, Mapping], names: list[str]) -> list[tuple[str, list[str]]]:
    """The cells `names` grouped by the why of their `unmeasured` mark, in name order."""
    groups: dict[str, list[str]] = {}
    for cell in names:
        groups.setdefault(cells[cell][UNMEASURED]["why"], []).append(cell)
    return sorted(groups.items())


def marks_by_payer(marked: Mapping[str, Mapping]) -> list[tuple[tuple[str, str], list[str]]]:
    """The marked cells of a swap grouped by the debt they are filed under and why, in name order."""
    groups: dict[tuple[str, str], list[str]] = {}
    for cell in sorted(marked):
        groups.setdefault((marked[cell]["paid_by"], marked[cell]["why"]), []).append(cell)
    return sorted(groups.items())


def beside_findings(label: str, build: Build, partner: str, plain: set[str],
                    cases: Mapping[str, Build], engine_of: Callable[[Build], str],
                    ready: bool) -> list[str]:
    """What is wrong with `label`, a build marked beside `partner` in a swap whose plain size
    cases are `plain` and whose cells are all won when `ready`; empty when it stands."""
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
        out.append(f"{label} stands beside {partner} in a swap whose cells are all won: the "
                   "default can move, so the twin replaces its partner or goes")
    return out


# --- the cells of a run, and the table they are put in -------------------------------------------


def table_text(table: dict) -> str:
    """The table as this gate writes it, which the committed one is."""
    return json.dumps(table, indent=2, ensure_ascii=False) + "\n"


def read_record(run: Path) -> dict[str, str]:
    """The `key=value` lines of a run's `record.txt`, the first of each key."""
    out: dict[str, str] = {}
    for line in (run / "record.txt").read_text(encoding="utf-8").splitlines():
        key, sep, value = line.partition("=")
        if sep and key and key not in out:
            out[key] = value
    return out


def read_cell(spec: Mapping, **figures: object) -> dict:
    """The table's cell `spec` with the `figures` a run read of it, so no longer one unread or
    unmeasured."""
    return {**{k: v for k, v in spec.items() if k not in (UNREAD, UNMEASURED)}, **figures}


def cells_of_run(table: dict, run: Path) -> tuple[dict, list[str]]:
    """The cells of every swap whose `row` names the run's family, filled from its rows (the
    cooperative build the image, the tokio one the reference), and the cells of that family the run
    holds no row of."""
    record = read_record(run)
    family = record.get("family")
    for key in ("run", "family", "host", "tree"):
        if not record.get(key):
            raise Malformed(f"{run}/record.txt: no `{key}=` line")
    rows = json.loads((run / "rows.json").read_text(encoding="utf-8"))
    if not isinstance(rows, list) or len({(r.get("image"), r.get("reference")) for r in rows}) != 1:
        raise Malformed(f"{run}/rows.json: not the rows of one image against one reference")
    by_metric = {r["metric"]: r for r in rows}
    name = f"{record['run']} ({record['host']}, tree {record['tree'][:10]}, alternating boots)"
    swaps: dict[str, dict] = {}
    unread = []
    for swap_name, swap in table["swaps"].items():
        for cell, spec in swap["cells"].items():
            held_at = spec["row"]
            if held_at is None or held_at["family"] != family:
                continue
            where = f"swap {swap_name}, cell {cell}"
            row = by_metric.get(held_at["metric"])
            if row is None:
                unread.append(f"{where}: the run holds no row of {held_at['metric']}")
                continue
            if row["better"] != spec["better"]:
                raise Malformed(f"{where}: the run's {held_at['metric']} is better "
                                f"{row['better']}, the cell {spec['better']}")
            if row["interval"] is None or row["boots"] is None:
                raise Malformed(f"{where}: the run's {held_at['metric']} has no interval "
                                f"(boots {row['boots']})")
            filled = read_cell(spec, tokio=row["reference_value"], coop=row["image_value"],
                               ratio=row["ratio"], interval=list(row["interval"]),
                               boots={"tokio": row["boots"][1], "coop": row["boots"][0]},
                               run=name)
            measured_cell(where, filled)
            swaps.setdefault(swap_name, {})[cell] = filled
    if not swaps:
        raise Malformed(f"the run of family {family} reads no cell of any swap")
    return {"run": record["run"], "swaps": swaps}, unread


def fill_table(text: str, cells: dict) -> str:
    """The table `text` with the cells `--cells-of-run` gave put in, as this gate writes it."""
    table = parse_table(text)
    if not isinstance(cells, dict) or not isinstance(cells.get("swaps"), dict):
        raise Malformed("the cells are not what --cells-of-run prints")
    for swap, rows in cells["swaps"].items():
        for cell, row in rows.items():
            if cell not in table["swaps"].get(swap, {}).get("cells", {}):
                raise Malformed(f"swap {swap} has no cell {cell}")
            table["swaps"][swap]["cells"][cell] = row
    out = table_text(table)
    parse_table(out)
    return out


# --- what a build is, read off the size cases and the manifests -----------------------------------


def size_cases() -> dict[str, Build]:
    import capability_cost_gate  # the one definition of a size case's build

    out = {}
    for case in capability_cost_gate.CASES:
        if case.features_from is not None:
            continue
        listed = capability_cost_gate.feature_list(case)
        feats = None if listed is None else tuple(f for f in listed.split(",") if f)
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


def upstream_debts(text: str) -> dict[str, str | None]:
    """Each row read against upstream with the debt it is owed to, None once it is won."""
    rows = json.loads(text)["rows"]
    return {key: row["debt"] for key, row in rows.items()}


def engine_reader(ws: dict[str, tokio_exit_ratchet.Package]) -> tuple[
        Callable[[Build], str], Callable[[Build, str], bool], Callable[[str], bool]]:
    reach = tokio_exit_ratchet.Reach(ws, weak=False)

    def engine_of(build: Build) -> str:
        if reach.always(build.package):
            return "tokio"
        on = own_closure(ws[build.package], build.features)
        return "tokio" if any(reach.feature(build.package, f) for f in on) else "coop"

    def closes_over(build: Build, feature: str) -> bool:
        return feature in own_closure(ws[build.package], build.features)

    def reaches_tokio(package: str) -> bool:
        return (reach.always(package)
                or any(reach.feature(package, f) for f in ws[package].features))

    return engine_of, closes_over, reaches_tokio


# --- selftest -------------------------------------------------------------------------------------


def _cell(better: str = "higher", tokio: float | None = None, coop: float | None = None,
          interval: tuple[float, float] | None = None) -> dict:
    """A cell, measured when `tokio` is given: its ratio the medians', its interval `interval`."""
    measured = tokio is not None
    return {"unit": "messages/s", "better": better, "source": "docs/x.md section 5", "row": None,
            "tokio": tokio, "coop": coop,
            "ratio": round(coop / tokio, RATIO_PLACES) if measured else None,
            "interval": list(interval) if measured else None,
            "boots": {"tokio": 24, "coop": 24} if measured else None,
            "run": "run-1" if measured else None,
            **({} if measured else {UNMEASURED: {"why": "no run yet"}})}


def _unread(cell: dict, mark: object = None) -> dict:
    """`cell`, with no figures, marked unread (`mark`, a why by default) in place of unmeasured."""
    out = {k: v for k, v in cell.items() if k != UNMEASURED}
    out[UNREAD] = {"why": "no machine has the cores"} if mark is None else mark
    return out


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
             "capic-router-node": Build("wz-capi-c", ("router-node",)),
             "capic-router-node-coop": Build("wz-capi-c", ("os-host", "router-node")),
             "pico-default": Build("wz-capi-pico", None)}
    packages = {"wz-capi-c", "wz-capi-pico", "zenoh"}
    moved = {"wz-capi-c:", "wz-capi-c:peer"}

    # The fixture's rows against upstream: one owed to a debt, and one won.
    upstream = {"router/wide": "debt-behind", "router/won": None}

    def run(table: dict, coop: set[str] = frozenset(), cases: Mapping[str, Build] = cases,
            tokio_left: set[str] = frozenset()):
        # `os-host` is the cooperative engine's own feature, so a build naming it is on it.
        def engine_of(b: Build) -> str:
            key = b.package if b.features is None else f"{b.package}:{','.join(b.features)}"
            return "coop" if key in coop or "os-host" in (b.features or ()) else "tokio"

        def closes(b: Build, f: str) -> bool:
            return f in (b.features or ())

        return judge(parse_table(json.dumps(table)), cases, packages, engine_of, closes,
                     tokio_left.__contains__, upstream)

    def client_state(cell: dict) -> tuple[list[str], list[str]]:
        """The FAIL lines of the client swap moved with one cell, and its report line."""
        fails, notes = run(_table({"c": cell}, {"fan-out": _cell()}), coop=moved)
        return ([f for f in fails if "swap client" in f],
                [n for n in notes if n.startswith("swap client")])

    unmeasured = _table({"thr": _cell()}, {"fan-out": _cell()})
    fails, notes = run(unmeasured)
    expect("every build on tokio with no cell measured passes, its state NOT-MEASURED",
           fails == [] and any("swap client" in n and "NOT-MEASURED thr" in n for n in notes))
    fails, _ = run(unmeasured, coop={"wz-capi-c:peer"})
    expect("a build moved to the cooperative engine with a cell unmeasured fails",
           any("capic-peer on the cooperative engine with cell thr not measured" in f
               for f in fails))
    losing = _table({"thr": _cell("higher", 100.0, 90.0, (0.88, 0.92)),
                     "rtt": _cell("lower", 10.0, 10.4, (1.01, 1.07)),
                     "won": _cell("higher", 100.0, 120.0, (1.1, 1.3))},
                    {"fan-out": _cell()})
    fails, notes = run(losing)
    expect("a swap still on tokio with cells not won is reported LOSING with them, not failed",
           fails == [] and any("LOSING rtt, thr" in n for n in notes))
    fails, _ = run(losing, coop={"wz-capi-c:"})
    expect("a build moved with cells not won fails on each of them and on no won cell",
           any("cell thr not won" in f for f in fails)
           and any("cell rtt not won" in f for f in fails)
           and not any("cell won" in f for f in fails))
    won = _table({"thr": _cell("higher", 100.0, 110.0, (1.05, 1.15)),
                  "rtt": _cell("lower", 10.0, 9.0, (0.85, 0.95))}, {"fan-out": _cell()})
    fails, notes = run(won, coop=moved)
    expect("a swap moved with every cell's interval past 1 on its side passes, WINNING",
           fails == [] and any("swap client" in n and "WINNING" in n for n in notes))

    # The edges of a win: only the whole interval on the cooperative side wins a cell.
    fails, notes = client_state(_cell("higher", 100.0, 100.0, (0.97, 1.03)))
    expect("equal medians are not a win: TIED, and a build on the cooperative engine fails",
           any("cell c not won" in f for f in fails) and any("TIED c" in n for n in notes))
    fails, notes = client_state(_cell("higher", 100.0, 101.0, (0.99, 1.03)))
    expect("a lead whose interval holds 1 is inside the noise: TIED",
           any("cell c not won" in f for f in fails) and any("TIED c" in n for n in notes))
    fails, notes = client_state(_cell("lower", 10.0, 9.9, (0.97, 1.01)))
    expect("a lower figure whose interval holds 1 is not a win either: TIED",
           any("cell c not won" in f for f in fails) and any("TIED c" in n for n in notes))
    fails, _ = client_state(_cell("higher", 100.0, 102.0, (1.0, 1.04)))
    expect("an interval that reaches 1 exactly is not past it", fails != [])
    fails, _ = client_state(_cell("lower", 10.0, 9.0, (0.85, 1.0)))
    expect("a lower figure's interval that reaches 1 exactly is not past it", fails != [])
    fails, notes = client_state(_cell("higher", 100.0, 101.0, (1.005, 1.015)))
    expect("a small lead the boots tell apart wins: the interval decides, no margin does",
           fails == [] and any("WINNING" in n for n in notes))
    fails, _ = client_state(_cell("lower", 10.0, 12.0, (1.1, 1.3)))
    expect("a lower figure whose interval is above 1 is lost", any("cell c not won" in f
                                                                   for f in fails))

    fails, _ = run(unmeasured, coop={"zenoh"})
    expect("a package build moved without its cells fails",
           any("swap rust: zenoh on the cooperative engine" in f for f in fails))
    fails, _ = run(won, coop={"wz-capi-c:router-node"})
    expect("the router's build moved without the router's cells fails, the client's swap aside",
           any("swap router: capic-router-node" in f for f in fails)
           and not any("swap client" in f for f in fails))

    # A cell marked as not won, with the step that pays it off.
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
    marked_lost = _table({"thr": _marked(_cell("higher", 100.0, 50.0, (0.45, 0.55)), paid_by="T9")},
                         {"fan-out": _cell()})
    fails, notes = run(marked_lost)
    expect("a marked cell the reading does not win is LOSING with its payer, not failed on tokio",
           fails == [] and any("LOSING thr; marked losing, paid by T9 (one engine thread): thr" in n
                               for n in notes))
    fails, _ = run(marked_lost, coop={"wz-capi-c:"})
    expect("a mark excuses no cell not won of a build on the cooperative engine",
           any("cell thr not won from the tokio engine" in f for f in fails))
    stale = _table({"thr": _marked(_cell("higher", 100.0, 110.0, (1.05, 1.15)))}, {"fan-out": _cell()})
    fails, _ = run(stale)
    expect("a mark on a cell the reading wins is stale and fails, every build still on tokio",
           any("cell thr is marked losing (paid by T8) and the reading wins it: the mark is "
               "stale" in f for f in fails))
    inside = _table({"thr": _marked(_cell("higher", 100.0, 101.0, (0.99, 1.03)))}, {"fan-out": _cell()})
    fails, notes = run(inside)
    expect("a mark on a cell whose interval holds 1 stands: not won, so not stale",
           fails == [] and any("TIED thr; marked losing" in n for n in notes))
    # A cell no machine can read: it holds no swap back, and no swap is won with it.
    no_machine = _table({"thr": _cell("higher", 100.0, 110.0, (1.05, 1.15)),
                         "wide": _unread(_cell())},
                        {"fan-out": _cell()})
    fails, notes = run(no_machine, coop=moved)
    expect("a moved build whose other cells are won is not failed on a cell marked unread, which "
           "is printed with why and keeps the swap from WINNING",
           fails == [] and any("swap client" in n and "UNREAD wide; unread, so neither won nor "
                               "lost: wide (no machine has the cores)" in n
                               and "WINNING" not in n for n in notes))
    lost_beside = _table({"thr": _cell("higher", 100.0, 90.0, (0.88, 0.92)),
                          "wide": _unread(_cell())},
                         {"fan-out": _cell()})
    fails, notes = run(lost_beside, coop=moved)
    expect("a cell marked unread excuses no cell that is lost, and is printed beside it",
           any("cell thr not won" in f for f in fails)
           and not any("wide" in f for f in fails)
           and any("LOSING thr; unread, so neither won nor lost: wide" in n for n in notes))
    unmeasured_beside = _table({"thr": _cell(),
                                "wide": _unread(_cell(), {"why": "no machine"})},
                               {"fan-out": _cell()})
    fails, _ = run(unmeasured_beside, coop={"wz-capi-c:"})
    expect("a cell marked unread excuses no other cell not measured",
           any("with cell thr not measured" in f for f in fails)
           and not any("wide" in f for f in fails))
    two_payers = _table({"thr": _marked(_cell()), "rtt": _marked(_cell("lower"), "other", "T7")},
                        {"fan-out": _cell()})
    _, notes = run(two_payers)
    expect("marks of two payers are printed as two groups",
           any("paid by T7 (other): rtt; marked losing, paid by T8 (one engine thread): thr" in n
               for n in notes))

    # A build moved with no engine to go back to: a cell not measured is a debt it names.
    def owing(**mark: object) -> dict:
        return dict(_cell(), unmeasured={"why": "no quiet host", "debt": "debt-behind",
                                         "against": "router/wide", "physical_cores": 9, **mark})

    def gone(cells: dict) -> dict:
        table = _table({"thr": _cell()}, cells)
        table["swaps"]["router"]["builds"] = [
            {"case": "capic-router-node", "moved": "a ruling"}, {"case": "capic-router-node-coop"}]
        return table

    both = {"wz-capi-c:router-node"}
    alone = {k: b for k, b in cases.items() if k != "capic-router-node-coop"}

    def moved_run(cells: dict, **kw: object) -> tuple[list[str], list[str]]:
        """The router's swap with its one build moved."""
        table = gone(cells)
        table["swaps"]["router"]["builds"].pop()
        return run(table, coop=both, cases=alone, **kw)

    fails, _ = moved_run({"fan-out": _cell("higher", 100.0, 50.0, (0.45, 0.55)), "wide": owing()})
    expect("a moved build fails on a cell it loses, and on no debt beside it",
           fails == ["FAIL swap router: capic-router-node on the cooperative engine with cell "
                     "fan-out not won from the tokio engine"])
    fails, notes = moved_run({"fan-out": _cell("higher", 100.0, 120.0, (1.1, 1.3)),
                              "wide": owing()})
    expect("a moved build is not held by a cell that names its debt, which is printed with the "
           "debt, what it is read against and the cores it needs, and is neither won nor unread",
           fails == [] and any("swap router" in n and "NOT-MEASURED wide; open debt debt-behind, "
                               "neither won nor lost: wide (against router/wide, 9 physical cores)"
                               in n and "UNREAD" not in n and "WINNING" not in n for n in notes))
    even = _cell("higher", 100.0, 101.0, (0.98, 1.02))
    fails, notes = moved_run({"fan-out": even, "wide": _cell("higher", 100.0, 120.0, (1.1, 1.3))})
    expect("a moved build is not failed by a cell it ties, which is named and is not won",
           fails == [] and any("swap router" in n and "TIED fan-out" in n and "WINNING" not in n
                               for n in notes))
    fails, notes = moved_run({"fan-out": even, "wide": _cell("higher", 100.0, 50.0, (0.45, 0.55))})
    expect("beside a tied cell a moved build fails on the lost one alone, and both are named",
           fails == ["FAIL swap router: capic-router-node on the cooperative engine with cell "
                     "wide not won from the tokio engine"]
           and any("LOSING wide; tied, so not won: fan-out" in n for n in notes))
    fails, _ = run(gone({"fan-out": even}), coop=both)
    expect("of a moved build and another on the same swap, a tie holds the other alone",
           fails == ["FAIL swap router: capic-router-node-coop on the cooperative engine with cell "
                     "fan-out not won from the tokio engine"])
    fails, _ = moved_run({"fan-out": _cell("higher", 100.0, 120.0, (1.1, 1.3)), "wide": _cell()})
    expect("a moved build fails on a cell not measured that names no debt",
           fails == ["FAIL swap router: capic-router-node on the cooperative engine with cell "
                     "wide not measured on both engines"])
    fails, _ = run(_table({"thr": owing()}, {"fan-out": _cell()}), coop={"wz-capi-c:"})
    expect("a debt holds no build that is not marked moved",
           fails == ["FAIL swap client: capic-client on the cooperative engine with cell thr not "
                     "measured on both engines"])
    fails, _ = run(gone({"wide": owing()}), coop=both)
    expect("of a moved build and another on the same swap, the debt holds the other alone",
           fails == ["FAIL swap router: capic-router-node-coop on the cooperative engine with cell "
                     "wide not measured on both engines"])
    fails, _ = run(gone({"wide": owing()}))
    expect("a build marked moved that is on the tokio engine fails",
           any("capic-router-node is marked moved and is on the tokio engine" in f for f in fails))
    fails, _ = moved_run({"wide": owing()}, tokio_left={"wz-capi-c"})
    expect("a build marked moved whose package still reaches the tokio engine fails",
           any("still reaches the tokio engine by a feature" in f for f in fails))
    for mark, said in (({"against": "router/none"}, "which is no row of"),
                       ({"debt": "debt-other"}, "is owed to debt-behind"),
                       ({"against": "router/won"}, "none: it is won, so the cell goes")):
        fails, _ = moved_run({"wide": owing(**mark)})
        expect(f"a debt that is not its row's fails ({mark})",
               len(fails) == 1 and said in fails[0])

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
    fails, _ = run(unmeasured, coop={"wz-capi-c:router-node"})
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
    ready = _table({"thr": _cell()}, {"fan-out": _cell("higher", 100.0, 120.0, (1.1, 1.3))})
    fails, _ = run(ready)
    expect("(3) a twin left in a swap whose cells are all won fails",
           any("capic-router-node-coop stands beside capic-router-node in a swap whose cells "
               "are all won" in f for f in fails))
    losing_router = _table({"thr": _cell()}, {"fan-out": _cell("higher", 100.0, 50.0,
                                                               (0.45, 0.55)),
                                              "heap": _cell("lower")})
    fails, _ = run(losing_router)
    tied_router = _table({"thr": _cell()}, {"fan-out": _cell("higher", 100.0, 100.0,
                                                             (0.98, 1.02))})
    fails_tied, _ = run(tied_router)
    half = _table({"thr": _cell()}, {"fan-out": _cell("higher", 100.0, 120.0, (1.1, 1.3)),
                                     "heap": _cell("lower")})
    fails_half, _ = run(half)
    expect("a twin stands while its swap loses or ties a cell or has one unmeasured",
           fails == [] and fails_tied == [] and fails_half == [])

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

    # A package moved: the same rules, asked of its default build and of every feature it has.
    def package_run(cells: dict, coop: set[str] = frozenset({"zenoh"}),
                    tokio_left: set[str] = frozenset()) -> tuple[list[str], list[str]]:
        table = _table({"thr": _cell()}, {"fan-out": _cell()})
        table["swaps"]["rust"].update(builds=[{"package": "zenoh", "moved": "a ruling"}], cells=cells)
        fails, notes = run(table, coop=coop, tokio_left=tokio_left)
        return [f for f in fails if "swap rust" in f], [n for n in notes if "swap rust" in n]

    fails, notes = package_run({"fan-in": even, "wide": owing()})
    expect("a moved package is held by no cell it ties and by none that names its debt, both named",
           fails == [] and any("TIED fan-in" in n and "open debt debt-behind" in n
                               and "WINNING" not in n for n in notes))
    fails, _ = package_run({"fan-in": _cell("higher", 100.0, 50.0, (0.45, 0.55)), "wide": owing()})
    expect("a moved package fails on a cell it loses",
           fails == ["FAIL swap rust: zenoh on the cooperative engine with cell fan-in not won "
                     "from the tokio engine"])
    fails, _ = package_run({"wide": owing()}, coop=frozenset())
    expect("a package marked moved whose default is the tokio engine fails",
           any("zenoh is marked moved and is on the tokio engine" in f for f in fails))
    fails, _ = package_run({"wide": owing()}, tokio_left={"zenoh"})
    expect("a package marked moved that reaches the tokio engine by a feature fails",
           any("zenoh is marked moved and zenoh still reaches the tokio engine by a feature" in f
               for f in fails))

    def refused(table: dict) -> bool:
        try:
            parse_table(json.dumps(table))
        except Malformed:
            return True
        return False

    def refused_cell(**change: object) -> bool:
        bad = _table({"thr": _cell("higher", 100.0, 110.0, (1.05, 1.15))}, {"fan-out": _cell()})
        bad["swaps"]["client"]["cells"]["thr"].update(change)
        return refused(bad)

    expect("a measured cell as a row of a run is taken", not refused_cell())
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["client"]["cells"]["thr"]["coop"] = 1.0
    expect("a half-filled cell is refused", refused(bad))
    expect("a cell filled with no run is refused", refused_cell(run=None))
    expect("a cell filled with no interval is refused", refused_cell(interval=None))
    expect("a cell filled with no boots is refused", refused_cell(boots=None))
    expect("a median that is not a positive number is refused", refused_cell(tokio=0.0))
    expect("a ratio that is not the medians' is refused", refused_cell(ratio=1.2))
    expect("a ratio off the medians' by its rounding alone is taken",
           not refused_cell(ratio=1.10004))
    expect("an interval with its high figure first is refused", refused_cell(interval=[1.15, 1.05]))
    expect("an interval of one figure is refused", refused_cell(interval=[1.05]))
    expect("an interval figure that is not a positive number is refused",
           refused_cell(interval=[0.0, 1.15]))
    expect("an engine booted once is refused: no interval is drawn from one boot",
           refused_cell(boots={"tokio": 24, "coop": 1}))
    expect("boots that do not name both engines are refused", refused_cell(boots={"coop": 24}))
    expect("a boot count that is not a number is refused",
           refused_cell(boots={"tokio": True, "coop": 24}))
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
    for mark in ({}, {"why": ""}, "pc", {"why": "x", "until": "later"}):
        bad = _table({"thr": _unread(_cell(), mark)}, {"fan-out": _cell()})
        expect(f"an unread mark that is not a why is refused ({mark!r})", refused(bad))
        bad = _table({"thr": dict(_cell(), unmeasured=mark)}, {"fan-out": _cell()})
        expect(f"an unmeasured mark that is not a why is refused ({mark!r})", refused(bad))
    for mark in ({"physical_cores": 0}, {"physical_cores": True}, {"physical_cores": "9"},
                 {"debt": ""}, {"against": 1}, {"until": "later"}):
        expect(f"a mark that names a debt and not whole is refused ({mark})",
               refused(_table({"thr": owing(**mark)}, {"fan-out": _cell()})))
    bare_debt = dict(_cell(), unmeasured={"why": "x", "debt": "debt-behind"})
    expect("a debt with neither its row nor its cores is refused",
           refused(_table({"thr": bare_debt}, {"fan-out": _cell()})))
    expect("a cell read and still marked unread is refused", refused_cell(unread={"why": "x"}))
    expect("a cell read and still marked unmeasured is refused",
           refused_cell(unmeasured={"why": "x"}))
    bad = _table({"thr": _unread(_marked(_cell()), {"why": "x"})}, {"fan-out": _cell()})
    expect("a cell known to lose is not marked unread", refused(bad))
    expect("a cell known to lose before it is read stands, marked unmeasured",
           not refused(_table({"thr": _marked(_cell())}, {"fan-out": _cell()})))
    bare = {k: v for k, v in _cell().items() if k != UNMEASURED}
    expect("a cell with no figures and no mark is refused: no reason stands for it",
           refused(_table({"thr": bare}, {"fan-out": _cell()})))
    expect("a cell with no figures marked both unread and unmeasured is refused",
           refused(_table({"thr": dict(_unread(_cell()), unmeasured={"why": "x"})},
                          {"fan-out": _cell()})))
    expect("a cell with no figures marked unread alone stands",
           not refused(_table({"thr": _unread(_cell())}, {"fan-out": _cell()})))
    _, notes = run(_table({"thr": dict(_cell(), unmeasured={"why": "the run waits"}),
                           "rtt": dict(_cell("lower"), unmeasured={"why": "the run waits"})},
                          {"fan-out": _cell()}))
    expect("the cells not measured yet are printed with why, grouped",
           any("swap client" in n and "NOT-MEASURED rtt, thr; not measured yet (the run waits): "
               "rtt, thr" in n for n in notes))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["client"]["cells"]["thr"]["held"] = True
    expect("a cell key beside the mark is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["schema"] = "wz-engine-swap-perf/1"
    expect("another schema is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    del bad["swaps"]["client"]["cells"]["thr"]["interval"]
    expect("a cell of the old shape, with no interval, is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["client"]["builds"] = [{"case": "capic-client", "package": "wz-capi-c"}]
    expect("a build naming both a case and a package is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["router"]["builds"][1] = {"package": "wz-capi-c", "beside": "capic-router-node"}
    expect("a package beside a case is refused", refused(bad))
    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["router"]["builds"][1]["beside"] = ""
    expect("a twin beside no name is refused", refused(bad))

    bad = _table({"thr": _cell()}, {"fan-out": _cell()})
    bad["swaps"]["client"]["cells"]["thr"]["row"] = {"family": "c-engines"}
    expect("a row with no metric is refused", refused(bad))

    # A parity run's cells, written by the run and put in the table by --fill.
    def row(metric: str, better: str, mine: float, theirs: float,
            interval: list[float] | None = None) -> dict:
        return {"image": "coop", "reference": "tokio", "metric": metric, "image_value": mine,
                "reference_value": theirs, "ratio": round(mine / theirs, RATIO_PLACES),
                "interval": interval or [0.9 * mine / theirs, 1.1 * mine / theirs],
                "boots": [24, 23], "verdict": "TIE", "better": better, "run": "x"}

    read = _table({"thr": _cell("higher"), "rtt": _cell("lower"), "other": _cell()},
                  {"fan-out": _cell()})
    read["swaps"]["client"]["cells"]["thr"]["row"] = {"family": "c-engines", "metric": "thr_m"}
    read["swaps"]["client"]["cells"]["thr"] = _unread(read["swaps"]["client"]["cells"]["thr"],
                                                      {"why": "no machine had the cores"})
    read["swaps"]["client"]["cells"]["rtt"]["row"] = {"family": "c-engines", "metric": "rtt_m"}
    read["swaps"]["router"]["cells"]["fan-out"]["row"] = {"family": "router", "metric": "thr_m"}
    read = parse_table(json.dumps(read))
    with tempfile.TemporaryDirectory() as tmp:
        runs = iter(range(1000))

        def run_dir(rows: list[dict], family: str = "c-engines") -> Path:
            run = Path(tmp) / f"host-{family}-{next(runs)}"
            run.mkdir()
            (run / "record.txt").write_text(
                f"run={run.name}\nfamily={family}\nhost=h1\ntree=0123456789abcdef\n"
                "boots=24 of each image\noriginal=a line of the notes=with an equals sign\n")
            (run / "rows.json").write_text(json.dumps(rows))
            return run

        def refused_run(rows: list[dict], family: str = "c-engines") -> bool:
            try:
                cells_of_run(read, run_dir(rows, family))
            except Malformed:
                return True
            return False

        good = run_dir([row("thr_m", "higher", 120.0, 100.0, [1.1, 1.3]),
                        row("rtt_m", "lower", 9.0, 10.0), row("text", "lower", 1.0, 2.0)])
        cells, unread = cells_of_run(read, good)
        thr = cells["swaps"]["client"]["thr"]
        expect("a run fills the cells of its family with its rows, the image the cooperative "
               "engine and the reference the tokio one",
               set(cells["swaps"]) == {"client"} and set(cells["swaps"]["client"]) == {"thr", "rtt"}
               and thr["coop"] == 120.0 and thr["tokio"] == 100.0 and thr["ratio"] == 1.2
               and thr["interval"] == [1.1, 1.3] and thr["boots"] == {"tokio": 23, "coop": 24}
               and thr["run"] == f"{good.name} (h1, tree 0123456789, alternating boots)"
               and thr["unit"] == "messages/s" and unread == [])
        expect("a run that reads a cell marked unread takes the mark off it", "unread" not in thr)
        expect("a run that reads a cell marked unmeasured takes the mark off it",
               UNMEASURED not in cells["swaps"]["client"]["rtt"])
        text = table_text(read)
        filled = parse_table(fill_table(text, cells))
        expect("--fill puts the run's cells in the table, and leaves the others as they were",
               cell_state(filled["swaps"]["client"]["cells"]["thr"]) == "won"
               and filled["swaps"]["client"]["cells"]["other"]["interval"] is None
               and filled["swaps"]["router"]["cells"]["fan-out"]["interval"] is None)
        expect("a fill of nothing new writes the table as it was",
               fill_table(text, {"swaps": {}}) == text)
        try:
            fill_table(text, {"swaps": {"client": {"gone": thr}}})
            gone_refused = False
        except Malformed:
            gone_refused = True
        expect("a cell the table has not is refused by --fill", gone_refused)
        _, unread = cells_of_run(read, run_dir([row("thr_m", "higher", 120.0, 100.0)]))
        expect("a cell of the run's family it holds no row of is named, not filled",
               unread == ["swap client, cell rtt: the run holds no row of rtt_m"])
        expect("a run of a family no cell names reads nothing and is refused",
               refused_run([row("thr_m", "higher", 120.0, 100.0)], family="c"))
        expect("a row better the other way than its cell is refused",
               refused_run([row("thr_m", "lower", 120.0, 100.0)]))
        expect("a row with no interval (too few boots) is refused",
               refused_run([dict(row("thr_m", "higher", 120.0, 100.0), interval=None)]))
        expect("rows of two references are refused",
               refused_run([row("thr_m", "higher", 120.0, 100.0),
                            dict(row("rtt_m", "lower", 9.0, 10.0), reference="pico")]))

    expect("the rows against upstream are read with the debt of each",
           upstream_debts('{"rows": {"a": {"held": null, "debt": "debt-x"}, "b": {"debt": null}}}')
           == {"a": "debt-x", "b": None})
    meta = tokio_exit_ratchet._fixture(**{"coop-only": tokio_exit_ratchet._pkg(
        "coop-only", [{"name": "mid"}], features={"plain": ["mid/plain"]})})
    ws = tokio_exit_ratchet.read_workspace(meta)
    engine_of, closes_over, reaches_tokio = engine_reader(ws)
    expect("a package reaches the tokio engine without a feature or by any it has",
           reaches_tokio("wz-capi-c") and reaches_tokio("zenoh")
           and not reaches_tokio("coop-only"))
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
        text = (ROOT / TABLE).read_text(encoding="utf-8")
        table = parse_table(text)
        if text != table_text(table):
            raise Malformed(f"{TABLE} is not written as --fill writes it (json, indent 2)")
        meta = (json.loads(meta_path.read_text(encoding="utf-8")) if meta_path
                else tokio_exit_ratchet.cargo_metadata())
        ws = tokio_exit_ratchet.read_workspace(meta)
        upstream = upstream_debts((ROOT / UPSTREAM_TABLE).read_text(encoding="utf-8"))
    except (Malformed, tokio_exit_ratchet.Malformed, OSError, KeyError, ValueError) as err:
        print(f"engine_swap_perf_gate: FAIL {err}")
        return 1
    cases = {k: b for k, b in size_cases().items() if b.package in ws}
    engine_of, closes_over, reaches_tokio = engine_reader(ws)
    fails, notes = judge(table, cases, set(ws), engine_of, closes_over, reaches_tokio, upstream)
    for line in fails:
        print(f"engine_swap_perf_gate: {line}")
    for line in notes:
        print(f"engine_swap_perf_gate:   {line}")
    print(f"engine_swap_perf_gate: {'FAIL' if fails else 'PASS'} (a cell is won by its interval)")
    return 1 if fails else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--cells-of-run", type=Path, metavar="RUN")
    mode.add_argument("--fill", type=Path, metavar="CELLS")
    parser.add_argument("--metadata", type=Path)
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.cells_of_run is not None or args.fill is not None:
        try:
            table_path = ROOT / TABLE
            text = table_path.read_text(encoding="utf-8")
            if args.fill is not None:
                cells = json.loads(args.fill.read_text(encoding="utf-8"))
                table_path.write_text(fill_table(text, cells), encoding="utf-8")
                print(f"engine_swap_perf_gate: {TABLE} filled from {args.fill}")
                return 0
            cells, unread = cells_of_run(parse_table(text), args.cells_of_run)
        except (Malformed, OSError, KeyError, json.JSONDecodeError) as err:
            print(f"engine_swap_perf_gate: FAIL {err}", file=sys.stderr)
            return 1
        for line in unread:
            print(f"engine_swap_perf_gate: not read: {line}", file=sys.stderr)
        print(json.dumps(cells, indent=2, ensure_ascii=False))
        return 0
    return check(args.metadata)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
