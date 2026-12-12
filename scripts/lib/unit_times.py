#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3353 (no register item) -- two-tier verification: how long a unit of `bx --checks` is
expected to take, read from bx's own timings by bx's own rule, and the tier the rules give each
lane. The citation is the round of the receipt store whose plans these times are for, as
`gate_ledger.py` cites it.

The design is `docs/design/two-tier-verification.md` (sections 4 and 6).

## Where the times are

bx appends a row to its timings file for every unit it runs, `<place>\t<secs>\t<key>\t<host>\t...`,
the key of a unit of set S being `check S/<unit>`. The file is `$BX_TIMINGS`, else
`$XDG_STATE_HOME/bx/timings.tsv`, else `~/.local/state/bx/timings.tsv`: machine-local, never in the
tree, so nothing read from it is a verdict.

## bx's estimate, copied

bx schedules a set by a model of the set's rows (`speed::fit`, bx's `crates/bx-fleet/src/speed.rs`):
the time of unit u on machine h is r(u) / f(h), fitted by least squares on the logarithms over the
median of each (unit, machine)'s last KEEP runs, the factors held to a geometric mean of 1. A
unit's expected time is its reference time r(u), its time on an average machine of the fleet; a
unit the model has no row for with a machine is the median of its last KEEP runs wherever they
were (`unit_secs`, bx's `fanout_cmd.rs`). This module computes the same, so a number it prints is
the one bx schedules by. bx has no command that prints them; `two-tier-verification.bx-request.md`
asks for one, and this copy goes when it lands.

## The wall time

Every unit of set `ci` holds the `run-ci-lane` token, so a machine runs one at a time. With
machines of factors f, units U take at least max(max r / max f, sum r / sum f): the longest unit on
the fastest machine, or the whole work spread over every machine with none idle. It is a lower
bound: bx's fixed cost a call, a queue and a unit's memory are not in it, nor is a unit never
measured.

## The tier the rules give

Section 4 of the design: a lane is presubmit when its class is D or E, no unit of it is opaque, and
every unit of it is measured at most `PRESUBMIT_UNIT_SECS`; postsubmit otherwise. Whether bx places
a unit (rule 4) is bx's to say when it plans the set, and is not read here. The declared tier is
`lanes.toml`'s; `tiers` prints both, and a lane whose two differ is an edit of its entry to review.
It is a report and refuses nothing: the measurements are this machine's.

    unit_times.py plan --set ci --ids A,B:p [--tier presubmit] [--timings PATH]
    unit_times.py tiers [--rev REV] [--timings PATH]
    unit_times.py --selftest

Exit codes: 0 printed; 2 usage, or a lane set that could not be read.
"""

from __future__ import annotations

import argparse
import math
import os
import sys
from pathlib import Path
from typing import NamedTuple

#: How many of a unit's last runs are read (bx's `speed::KEEP`).
KEEP = 5
#: Rounds of the alternating means (bx's `speed::ROUNDS`).
ROUNDS = 64
#: The longest a presubmit unit is expected to take (the design, section 4, rule 3).
PRESUBMIT_UNIT_SECS = 300.0

REPO_ROOT = Path(__file__).resolve().parents[2]


class Model(NamedTuple):
    """Each unit's reference time in seconds, by key, and each machine's factor, by host."""

    reference: dict[str, float]
    factor: dict[str, float]


def timings_path(env: dict[str, str]) -> Path:
    """The timings file bx writes, by the variables bx reads."""
    if env.get("BX_TIMINGS"):
        return Path(env["BX_TIMINGS"])
    state = env.get("XDG_STATE_HOME") or str(Path(env.get("HOME", "~")) / ".local" / "state")
    return Path(state) / "bx" / "timings.tsv"


def _median(values: list[float]) -> float | None:
    if not values:
        return None
    v = sorted(values)
    mid = len(v) // 2
    return v[mid] if len(v) % 2 == 1 else (v[mid - 1] + v[mid]) / 2.0


def fit(text: str, prefix: str) -> Model:
    """bx's `speed::fit` of the rows whose key starts with `prefix`."""
    runs: dict[tuple[str, str], list[float]] = {}
    for line in text.splitlines():
        f = line.split("\t")
        if len(f) < 4:
            continue
        try:
            secs = float(f[1])
        except ValueError:
            continue
        key, host = f[2], f[3]
        if not key.startswith(prefix) or host in ("", "-") or not math.isfinite(secs) or secs <= 0.0:
            continue
        runs.setdefault((key, host), []).append(secs)
    seen = [(u, h, math.log(m)) for (u, h), v in sorted(runs.items())
            if (m := _median(v[-KEEP:])) is not None]
    if not seen:
        return Model({}, {})
    a: dict[str, float] = {}
    b: dict[str, float] = {h: 0.0 for _, h, _ in seen}
    for _ in range(ROUNDS):
        sums: dict[str, list[float]] = {}
        for u, h, lt in seen:
            s = sums.setdefault(u, [0.0, 0.0])
            s[0] += lt + b[h]
            s[1] += 1.0
        a = {u: s / n for u, (s, n) in sorted(sums.items())}
        sums = {}
        for u, h, lt in seen:
            s = sums.setdefault(h, [0.0, 0.0])
            s[0] += a[u] - lt
            s[1] += 1.0
        b = {h: s / n for h, (s, n) in sorted(sums.items())}
        mean = sum(b.values()) / len(b)
        b = {h: v - mean for h, v in b.items()}
    return Model({u: math.exp(v) for u, v in a.items()}, {h: math.exp(v) for h, v in b.items()})


def timed(text: str, key: str, keep: int = KEEP) -> list[float]:
    """bx's `timed`: the seconds of the last `keep` rows of `key`, wherever they ran."""
    runs: list[float] = []
    for line in text.splitlines():
        f = line.split("\t")
        if len(f) >= 3 and f[2] == key:
            try:
                runs.append(float(f[1]))
            except ValueError:
                continue
    return runs[-keep:] if keep else []


def unit_secs(model: Model, text: str, key: str) -> float | None:
    """bx's `unit_secs`: the model's reference time, else the median of the last runs."""
    if key in model.reference:
        return model.reference[key]
    return _median([s for s in timed(text, key) if math.isfinite(s) and s >= 0.0])


class Estimate(NamedTuple):
    secs: dict[str, float | None]
    factor: dict[str, float]


def set_rows(path: Path, set_name: str) -> str:
    """The rows of bx's timings file `path` that name a unit of set `set_name` (a superset of the
    rows `estimate` reads), read a row at a time; "" where there is no file. The file holds a row
    for every command bx ran on the machine and only grows: read whole as one string, 58 MB of it
    held 513 MB (2026-12-12), of which the rows of set `ci` were 79 KB."""
    if not path.is_file():
        return ""
    marker = f"\tcheck {set_name}/".encode()
    with path.open("rb") as rows:
        return "".join(row.decode("utf-8", "replace") for row in rows if marker in row)


def estimate(text: str, set_name: str, names: list[str]) -> Estimate:
    prefix = f"check {set_name}/"
    # bx's file holds a row for every command it ran, and a unit the model lacks is read from the
    # rows again (`timed`): the rows of the set are kept once, a superset that `fit` and `timed`
    # still read by their key.
    rows = "\n".join(line for line in text.splitlines() if f"\t{prefix}" in line)
    model = fit(rows, prefix)
    return Estimate({n: unit_secs(model, rows, prefix + n) for n in names}, dict(model.factor))


def wall_bound(secs: list[float], factor: dict[str, float]) -> tuple[float, float, float]:
    """(the bound, the longest unit on the fastest machine, the work spread over every machine);
    no machine measured counts as one of factor 1."""
    factors = list(factor.values()) or [1.0]
    longest = max(secs, default=0.0) / max(factors)
    spread = sum(secs) / sum(factors)
    return max(longest, spread), longest, spread


def _secs(s: float) -> str:
    return f"{s:.0f} s" if s < 120 else f"{s / 60:.1f} min"


def plan_lines(est: Estimate, set_name: str, budget: float | None, source: str) -> list[str]:
    """What `plan` prints for the units of `est`."""
    out = [f"expected time of {len(est.secs)} unit(s) of set {set_name}, from bx's timings ({source}):"]
    width = max((len(n) for n in est.secs), default=0)
    measured: list[float] = []
    over = 0
    for name, s in est.secs.items():
        if s is None:
            out.append(f"  {name:<{width}}  unmeasured")
            continue
        measured.append(s)
        flag = ""
        if budget is not None and s > budget:
            over += 1
            flag = f"  OVER-BUDGET (a presubmit unit is expected in {_secs(budget)})"
        out.append(f"  {name:<{width}}  {_secs(s)}{flag}")
    unmeasured = len(est.secs) - len(measured)
    if measured:
        bound, longest, spread = wall_bound(measured, est.factor)
        top = max((n for n, s in est.secs.items() if s is not None), key=lambda n: est.secs[n] or 0.0)
        machines = len(est.factor) or 1
        out.append(f"  sum {_secs(sum(measured))}; longest {top} {_secs(max(measured))}; "
                   f"{machines} machine(s) measured")
        out.append(f"  wall at least {_secs(bound)} (the longest unit on the fastest machine "
                   f"{_secs(longest)}, the work over every machine {_secs(spread)})"
                   + (f"; {unmeasured} unmeasured unit(s) not in it" if unmeasured else ""))
    if over:
        out.append(f"  {over} unit(s) over the presubmit budget: their lanes are postsubmit by the rules "
                   f"(`unit_times.py tiers`)")
    return out


def tier_by_rules(cls: str, units: list[tuple[str, bool]], secs: dict[str, float | None],
                  budget: float = PRESUBMIT_UNIT_SECS) -> tuple[str, str]:
    """(the tier rules 1 to 3 give a lane of class `cls` whose units are (id, opaque), why)."""
    if cls == "S":
        return "postsubmit", "class S"
    opaque = [u for u, o in units if o]
    if opaque:
        return "postsubmit", f"opaque: {', '.join(opaque)}"
    unmeasured = [u for u, _ in units if secs.get(u) is None]
    if unmeasured:
        return "postsubmit", f"unmeasured: {', '.join(unmeasured)}"
    slow = [(u, secs[u] or 0.0) for u, _ in units if (secs[u] or 0.0) > budget]
    if slow:
        return "postsubmit", "over the budget: " + ", ".join(f"{u} {_secs(s)}" for u, s in slow)
    longest = max((secs[u] or 0.0) for u, _ in units) if units else 0.0
    return "presubmit", f"longest unit {_secs(longest)}"


def tiers_lines(lanes: list[dict], est: Estimate, budget: float = PRESUBMIT_UNIT_SECS) -> list[str]:
    """What `tiers` prints: every lane, its declared tier and the one the rules give."""
    by_lane: dict[str, dict] = {}
    for u in lanes:
        e = by_lane.setdefault(u["lane"], {"class": u["class"], "tier": u.get("tier") or "", "units": []})
        e["units"].append((u["id"], bool(u["opaque"])))
    width = max((len(n) for n in by_lane), default=0)
    out: list[str] = []
    differ = 0
    for lane in sorted(by_lane):
        e = by_lane[lane]
        rules, why = tier_by_rules(e["class"], e["units"], est.secs, budget)
        mark = "" if rules == e["tier"] else "  DIFFERS"
        differ += bool(mark)
        out.append(f"  {lane:<{width}}  declared {e['tier'] or '(none)':<10}  rules {rules:<10}  {why}{mark}")
    out.append(f"unit_times: {len(by_lane)} lane(s); {differ} declare a tier the rules do not give "
               f"(rules 1 to 3, this machine's timings; an edit of lanes.toml moves a lane)")
    return out


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"unit_times selftest: {name} FAILED {detail}")
        cases += 1

    def near(a: float, b: float) -> bool:
        return abs(a - b) < 1e-6 * max(b, 1.0)

    def row(secs: float, key: str, host: str) -> str:
        return f"remote\t{secs:.1f}\t{key}\t{host}\t-\n"

    # bx's own cases (speed.rs): red if the fit is not bx's.
    t = "".join(row(s, k, "fast") + row(2.0 * s, k, "slow") for k, s in (("check s/a", 10.0), ("check s/b", 40.0)))
    m = fit(t, "check s/")
    expect("a machine twice as fast has twice the factor", near(m.factor["fast"] / m.factor["slow"], 2.0)
           and near(m.factor["fast"] * m.factor["slow"], 1.0), m)
    expect("each unit keeps its own work", near(m.reference["check s/b"] / m.reference["check s/a"], 4.0)
           and near(m.reference["check s/a"] / m.factor["fast"], 10.0), m)
    t = "".join(row(s, "check s/a", "m") for s in (100.0, 1.0, 2.0, 3.0, 4.0, 5.0))
    t += row(7.0, "action x", "m") + "garbage\n" + "remote\t9.0\tcheck s/a\t-\t-\n"
    m = fit(t, "check ")
    expect("the last five runs are read by their median, and no other key", near(m.reference["check s/a"], 3.0)
           and "action x" not in m.reference, m)
    expect("no rows fit no model", fit("", "check ") == Model({}, {}))
    # Red if a unit with no machine on its rows is not timed by the median of its last runs, as bx does.
    t = "".join(f"remote\t{s}\tcheck ci/X\t-\t-\n" for s in (9.0, 1.0, 2.0, 30.0, 40.0, 50.0))
    expect("a unit the model lacks is the median of its last five", unit_secs(fit(t, "check ci/"), t, "check ci/X") == 30.0)
    expect("a unit never run has no time", unit_secs(Model({}, {}), t, "check ci/Y") is None)
    # Red if the file is not where bx writes it.
    expect("the timings file is bx's", timings_path({"BX_TIMINGS": "/x/t.tsv", "HOME": "/h"}) == Path("/x/t.tsv")
           and timings_path({"XDG_STATE_HOME": "/s", "HOME": "/h"}) == Path("/s/bx/timings.tsv")
           and timings_path({"HOME": "/h"}) == Path("/h/.local/state/bx/timings.tsv"))
    # Red if the bound forgets that one machine runs one unit of the set at a time.
    expect("the longest unit bounds the wall", wall_bound([100.0, 50.0, 50.0], {"a": 1.0, "b": 1.0})[0] == 100.0)
    expect("the work over the machines bounds the wall",
           near(wall_bound([100.0, 50.0, 50.0], {"a": 2.0, "b": 0.5})[0], 80.0))
    expect("no machine measured is one machine", wall_bound([10.0, 20.0], {})[0] == 30.0)
    # Red if the rows of other commands, or of the set's units elsewhere in a row, move an estimate.
    t = (row(10.0, "check ci/A", "fast") + row(20.0, "check ci/A", "slow") + row(5.0, "check ci/B", "fast")
         + "".join(f"remote\t{s}\tcheck ci/X\t-\t-\n" for s in (3.0, 4.0, 5.0)))
    noise = "".join(row(99.0, k, h) for k, h in (("action check ci/A", "fast"), ("check cix/A", "slow")))
    noise += "remote\t77.0\tcheck ci/Xmore\t-\tcheck ci/X\n"
    expect("an estimate reads the set's rows alone", estimate(noise + t + noise, "ci", ["A", "B", "X", "Y"])
           == Estimate({"A": fit(t, "check ci/").reference["check ci/A"],
                        "B": fit(t, "check ci/").reference["check ci/B"], "X": 4.0, "Y": None},
                       fit(t, "check ci/").factor), estimate(noise + t + noise, "ci", ["A", "B", "X", "Y"]))
    est = Estimate({"A": 60.0, "B:p": 400.0, "C": None}, {"m1": 1.0})
    lines = plan_lines(est, "ci", 300.0, "fixture")
    expect("a unit over the budget is said, one under is not",
           "OVER-BUDGET" in next(ln for ln in lines if ln.lstrip().startswith("B:p"))
           and "OVER-BUDGET" not in next(ln for ln in lines if ln.lstrip().startswith("A ")), lines)
    expect("an unmeasured unit is said and left out of the bound",
           any(ln.split() == ["C", "unmeasured"] for ln in lines)
           and any("1 unmeasured unit(s) not in it" in ln for ln in lines), lines)
    expect("no budget, no OVER-BUDGET", not any("OVER-BUDGET" in ln for ln in plan_lines(est, "ci", None, "f")))
    # Each rule: red if a lane it makes postsubmit is given presubmit.
    secs = {"A": 60.0, "B:p": 400.0, "B:q": 10.0, "C": None}
    expect("class S is postsubmit", tier_by_rules("S", [("A", False)], secs)[0] == "postsubmit")
    expect("an opaque unit makes its lane postsubmit", tier_by_rules("D", [("A", True)], secs)[0] == "postsubmit")
    expect("an unmeasured unit makes its lane postsubmit", tier_by_rules("D", [("C", False)], secs)[0] == "postsubmit")
    expect("one part over the budget makes its lane postsubmit",
           tier_by_rules("D", [("B:p", False), ("B:q", False)], secs)[0] == "postsubmit")
    expect("a measured, declared, quick lane is presubmit", tier_by_rules("E", [("A", False)], secs)[0] == "presubmit")
    lanes = [{"id": "A", "lane": "A", "class": "D", "tier": "postsubmit", "opaque": False},
             {"id": "B:p", "lane": "B", "class": "D", "tier": "postsubmit", "opaque": False},
             {"id": "B:q", "lane": "B", "class": "D", "tier": "postsubmit", "opaque": False}]
    lines = tiers_lines(lanes, Estimate(secs, {}))
    expect("a declaration the rules do not give is marked, one they give is not",
           lines[0].endswith("DIFFERS") and lines[0].split()[0] == "A"
           and not lines[1].endswith("DIFFERS") and lines[-1].startswith("unit_times: 2 lane(s); 1 declare"), lines)
    # Red if the timings file is read whole: one string of it holds several times the file, which
    # only grows; or if a row of the set is lost, or another kept, reading it a row at a time.
    import tempfile  # noqa: PLC0415 -- the selftest's own scratch file
    import tracemalloc  # noqa: PLC0415 -- what reading the file holds

    with tempfile.TemporaryDirectory(prefix="unit-times-selftest-") as tmp:
        path = Path(tmp) / "timings.tsv"
        other = row(3.0, "cargo test -p wz -- 한글 이름", "fast") + row(4.0, "check gates/A", "slow")
        with path.open("w", encoding="utf-8") as out:
            out.write(t)
            for _ in range(40000):
                out.write(other)
            out.write(t.rstrip("\n"))
        size = path.stat().st_size
        tracemalloc.start()
        try:
            rows = set_rows(path, "ci")
            peak = tracemalloc.get_traced_memory()[1]
        finally:
            tracemalloc.stop()
        expect("the rows of the set are read a row at a time, every one of them and no other",
               rows == t + t.rstrip("\n") and peak < size // 8
               and estimate(rows, "ci", ["A", "B", "X"]) == estimate(path.read_text(encoding="utf-8"), "ci", ["A", "B", "X"]),
               (len(rows), peak, size))
        expect("no file is no rows", set_rows(Path(tmp) / "none.tsv", "ci") == "" and set_rows(Path(tmp), "ci") == "")
    print(f"unit_times selftest: OK ({cases} cases)")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="unit_times.py", description="expected unit times, from bx's timings")
    ap.add_argument("--selftest", action="store_true")
    sub = ap.add_subparsers(dest="cmd")
    p = sub.add_parser("plan")
    p.add_argument("--set", default="ci")
    p.add_argument("--ids", required=True)
    p.add_argument("--tier", choices=("presubmit", "postsubmit"),
                   help="presubmit names a unit over PRESUBMIT_UNIT_SECS")
    p.add_argument("--timings", type=Path)
    p = sub.add_parser("tiers")
    p.add_argument("--rev", default="HEAD")
    p.add_argument("--timings", type=Path)
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.cmd is None:
        ap.print_help()
        return 2
    path = args.timings or timings_path(dict(os.environ))
    text = set_rows(path, args.set if args.cmd == "plan" else "ci")
    if args.cmd == "plan":
        names = [i for i in args.ids.split(",") if i]
        budget = PRESUBMIT_UNIT_SECS if args.tier == "presubmit" else None
        for line in plan_lines(estimate(text, args.set, names), args.set, budget, str(path)):
            print(line)
        return 0
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import lane_digest  # noqa: PLC0415 -- only `tiers` reads the lane set, and it is slow to import

    try:
        lanes = lane_digest.lanes(REPO_ROOT, args.rev)
    except lane_digest.DigestError as exc:
        print(f"unit_times: the lane set at {args.rev} could not be read: {exc}", file=sys.stderr)
        return 2
    for line in tiers_lines(lanes, estimate(text, "ci", [u["id"] for u in lanes])):
        print(line)
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
