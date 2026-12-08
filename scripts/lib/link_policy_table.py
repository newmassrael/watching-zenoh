#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4800 (debt-congestion-reliability-policies-unmeasured) -- the table of the link policy
measurement, one Markdown table per scenario.

`scripts/measure-link-policies.sh` appends one JSON line per run to `<out>/runs.jsonl` (the test
`files::pico_link_policy_effects::link_policy_effects_measurement`) and records the commit, the
host and its command line in `<out>/meta.json`. This reads both and prints what
`docs/link-policy-effects.md` receives: per scenario a row for each (policy row, mode), the real
zenoh-pico as row P, and in each cell the median of the repeats and their range.

    link_policy_table.py OUT_DIR
    link_policy_table.py --selftest

A value a run does not carry (a run that recorded an error, a stream with no number, a cut after
which no sample arrived, the puts of a publisher whose process ended) is left out of its cell, and the cell says how many runs it is over when
that is fewer than the runs of the row. A run that could not be set up is counted in the row's
`runs` column as an error; a scenario a mode has no run of is named under its table with the
reason.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

#: The order the rows are printed in; a row not named here follows, by name.
ROW_ORDER = ("P", "R0", "R1", "R2", "R3", "R4", "R5", "R6")
MODES = ("client", "peer")
SCENARIOS = ("S0", "S1", "S2", "S3", "S4", "S5")

#: The columns of every stream scenario: a title and the path of the value in a run.
STREAM_COLUMNS = (
    ("block ok", ("block", "ok")),
    ("block delivered", ("block", "delivered")),
    ("block lost", ("block", "lost")),
    ("drop ok", ("drop", "ok")),
    ("drop delivered", ("drop", "delivered")),
    ("drop lost", ("drop", "lost")),
    ("block wait p50 us", ("block", "p50_us")),
    ("block wait p99 us", ("block", "p99_us")),
    ("block wait max us", ("block", "max_us")),
)
#: The columns a scenario adds.
EXTRA_COLUMNS = {
    "S1": (("fill ms", ("fill_ms",)),),
    "S2": (("fill ms", ("fill_ms",)),),
    "S3": (
        ("reconnect ms", ("reconnect_ms",)),
        ("peers back ms", ("peers_back_ms",)),
        ("rel lost", ("rel", "lost")),
        ("rel missed reported", ("rel", "missed_reported")),
    ),
    "S4": (
        ("2nd sub drop64 delivered", ("second_subscriber_drop64", "delivered")),
        ("2nd sub drop64 lost", ("second_subscriber_drop64", "lost")),
    ),
}
#: S5 runs `rel` and `be` through the impaired group instead of the two streams.
GROUP_COLUMNS = (
    ("rel sent", ("s5", "rel", "sent")),
    ("rel received", ("s5", "rel", "received")),
    ("rel missed reported", ("s5", "missed_reported")),
    ("rel lost", ("s5", "rel", "lost")),
    ("rel disorder", ("s5", "rel", "disorder")),
    ("be received", ("s5", "be", "received")),
    ("be lost", ("s5", "be", "lost")),
    ("be disorder", ("s5", "be", "disorder")),
    # The transports the subscriber's session lost and gained while the group was impaired: the
    # publisher let go of and admitted again, read from both libraries by the same code.
    ("member lost", ("s5", "members", "left")),
    ("member rejoined", ("s5", "members", "arrived")),
)


def value(run: dict, path: tuple[str, ...]):
    """The number at `path` in a run, None when the run does not carry one."""
    node = run
    for key in path:
        if not isinstance(node, dict) or key not in node:
            return None
        node = node[key]
    if isinstance(node, bool) or not isinstance(node, (int, float)):
        return None
    return node


def median(values: list) -> float:
    ordered = sorted(values)
    middle = len(ordered) // 2
    if len(ordered) % 2:
        return ordered[middle]
    return (ordered[middle - 1] + ordered[middle]) / 2


def number(n) -> str:
    if isinstance(n, float) and not n.is_integer():
        return f"{n:.1f}"
    return str(int(n))


def cell(values: list, runs: int) -> str:
    """`median (min-max)` of the values, `-` for none; `[k of n]` when only k of the row's n
    runs carry a value."""
    if not values:
        return "-"
    text = number(median(values))
    low, high = min(values), max(values)
    if low != high:
        text += f" ({number(low)}-{number(high)})"
    if len(values) < runs:
        text += f" [{len(values)} of {runs}]"
    return text


def row_name(run: dict) -> str:
    return "P" if run.get("library") == "zenoh-pico" else str(run.get("row", "?"))


def row_key(name: str):
    return (ROW_ORDER.index(name), "") if name in ROW_ORDER else (len(ROW_ORDER), name)


def columns_of(scenario: str) -> tuple:
    if scenario == "S5":
        return GROUP_COLUMNS
    return STREAM_COLUMNS + EXTRA_COLUMNS.get(scenario, ())


def table(scenario: str, runs: list[dict]) -> list[str]:
    """The Markdown lines of one scenario's table, and the reasons of the runs it skipped."""
    groups: dict[tuple[str, str], list[dict]] = {}
    skipped: dict[str, str] = {}
    for run in runs:
        if run.get("scenario") != scenario:
            continue
        if "skipped" in run:
            skipped[run.get("mode", "?")] = run["skipped"]
            continue
        groups.setdefault((row_name(run), run.get("mode", "?")), []).append(run)
    if not groups and not skipped:
        return []
    columns = columns_of(scenario)
    ended = any(run.get("publisher_exit") for group in groups.values() for run in group)
    titles = ["row", "mode", "runs", *[title for title, _ in columns], "session kept"]
    if ended:
        titles.append("publisher ended")
    lines = [f"### {scenario}", "", "| " + " | ".join(titles) + " |",
             "|" + "---|" * len(titles)]
    for (name, mode), group in sorted(
            groups.items(),
            key=lambda item: (row_key(item[0][0]),
                              MODES.index(item[0][1]) if item[0][1] in MODES else len(MODES))):
        measured = [run for run in group if "error" not in run]
        errors = len(group) - len(measured)
        count = f"{len(measured)}" + (f" ({errors} error)" if errors else "")
        cells = [name, mode, count]
        for _, path in columns:
            found = [v for v in (value(run, path) for run in measured) if v is not None]
            cells.append(cell(found, len(measured)))
        kept = sum(1 for run in measured if run.get("session_kept") is True)
        cells.append(f"{kept} of {len(measured)}")
        if ended:
            gone = [run["publisher_exit"] for run in measured if run.get("publisher_exit")]
            how = sorted({str(exit_.get("text", "?")) for exit_ in gone if isinstance(exit_, dict)})
            cells.append(f"{len(gone)} of {len(measured)}" + (f" ({', '.join(how)})" if how else ""))
        lines.append("| " + " | ".join(cells) + " |")
    for mode, why in sorted(skipped.items()):
        lines.append("")
        lines.append(f"{mode} mode: no run ({why})")
    lines.append("")
    return lines


#: What a put answers for a send that failed (zenoh-pico's `_Z_ERR_TRANSPORT_TX_FAILED`).
TX_FAILED = -100

#: The summary's four questions, for each mode.
SUMMARY_QUESTIONS = (
    "block put max wait ms (S1)",
    "block delivered / sent (S1)",
    "drop ok / tx_failed / delivered (S1)",
    "rel lost / missed reported (S3)",
)


def code_count(stream, code: int):
    """How many puts of a stream's run answered `code`, read from its `codes` text
    (`-100:523,-73:2`); None when the run carries no answers (its publisher ended)."""
    codes = stream.get("codes") if isinstance(stream, dict) else None
    if not isinstance(codes, str):
        return None
    for part in codes.split(","):
        name, _, count = part.partition(":")
        if name == str(code) and count.isdigit():
            return int(count)
    return 0


def values(runs: list[dict], path: tuple[str, ...]) -> list:
    return [v for v in (value(run, path) for run in runs) if v is not None]


def summary_cells(s1: list[dict], s3: list[dict]) -> list[str]:
    """The summary's four cells of one mode, from its S1 and S3 runs."""
    n1, n3 = len(s1), len(s3)
    wait = [round(v / 1000) for v in values(s1, ("block", "max_us"))]
    arrived = (f"{cell(values(s1, ('block', 'delivered')), n1)} / "
               f"{cell(values(s1, ('block', 'sent')), n1)}")
    failed = [n for n in (code_count(run.get("drop"), TX_FAILED) for run in s1) if n is not None]
    diffs = []
    for run in s1:
        ok, delivered = value(run, ("drop", "ok")), value(run, ("drop", "delivered"))
        if ok is not None and delivered is not None:
            diffs.append(ok - delivered)
    if not diffs:
        verdict = "-"
    elif all(diff == 0 for diff in diffs):
        verdict = "agrees"
    else:
        verdict = f"ok - delivered {cell(diffs, n1)}"
    answers = (f"{cell(values(s1, ('drop', 'ok')), n1)} / {cell(failed, n1)} / "
               f"{cell(values(s1, ('drop', 'delivered')), n1)}; {verdict}")
    redial = (f"{cell(values(s3, ('rel', 'lost')), n3)} / "
              f"{cell(values(s3, ('rel', 'missed_reported')), n3)}")
    return [cell(wait, n1), arrived, answers, redial]


def summary(runs: list[dict]) -> list[str]:
    """One row per (row, library), the two modes side by side: whether a blocking put waits for
    a full link, how much of it arrives, whether a dropping put's answer says what arrived, and
    what a cut loses of a reliable stream against what its miss listener is told."""
    groups: dict[tuple[str, str], dict[str, dict[str, list[dict]]]] = {}
    for run in runs:
        scenario = run.get("scenario")
        if scenario not in ("S1", "S3") or "error" in run or "skipped" in run:
            continue
        key = (row_name(run), str(run.get("library", "?")))
        modes = groups.setdefault(key, {})
        modes.setdefault(run.get("mode", "?"), {}).setdefault(scenario, []).append(run)
    if not groups:
        return []
    titles = ["row", "library"]
    for mode in MODES:
        titles.extend(f"{mode}: {question}" for question in SUMMARY_QUESTIONS)
    lines = ["### Summary", "",
             "Each cell: the median of the repeats and their range; a drop cell says whether the "
             "puts that answered Z_OK are the samples that arrived.", "",
             "| " + " | ".join(titles) + " |", "|" + "---|" * len(titles)]
    for name, library in sorted(groups, key=lambda key: (row_key(key[0]), key[1])):
        cells = [name, library]
        for mode in MODES:
            scenarios = groups[(name, library)].get(mode, {})
            cells.extend(summary_cells(scenarios.get("S1", []), scenarios.get("S3", [])))
        lines.append("| " + " | ".join(cells) + " |")
    lines.append("")
    return lines


def retries(runs: list[dict]) -> list[str]:
    """One line per row whose puts stated a retry: the row, the library and the retry, and that
    the control states none, since zenoh-pico has no door to state one."""
    stated = sorted({(row_name(run), str(run.get("library", "?")), run["retry"]) for run in runs
                     if isinstance(run.get("retry"), str)}, key=lambda key: (row_key(key[0]), key[1]))
    return [f"- retry: row {name} ({library}) puts drop and drop64 with a retry of {retry} "
            f"(attempts,delay_ms); zenoh-pico has no door to state one, so the row measures "
            f"{library} alone" for name, library, retry in stated]


def render(runs: list[dict], meta: dict) -> str:
    lines = ["## Link policy effects", ""]
    lines.append(f"- commit: {meta.get('commit', '?')}")
    lines.append(f"- host: {meta.get('host', '?')}")
    lines.append(f"- command: {' '.join(meta.get('command', []))}")
    lines.append(f"- repeats: {meta.get('repeats', '?')}")
    lines.extend(retries(runs))
    lines.append("")
    lines.extend(summary(runs))
    for scenario in SCENARIOS:
        lines.extend(table(scenario, runs))
    errors = [run for run in runs if "error" in run]
    if errors:
        lines.append("### Runs that could not be set up")
        lines.append("")
        for run in errors:
            first = str(run["error"]).splitlines()[0] if run["error"] else ""
            lines.append(f"- {row_name(run)} {run.get('mode')} {run.get('scenario')} "
                         f"#{run.get('repeat')}: {first}")
        lines.append("")
    return "\n".join(lines)


def read_runs(path: Path) -> list[dict]:
    runs = []
    for number_, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        try:
            runs.append(json.loads(line))
        except json.JSONDecodeError as exc:
            raise SystemExit(f"link-policy-table: {path}:{number_} is not JSON ({exc})")
    return runs


def selftest() -> int:
    failures = []

    def check(name, got, want):
        if got != want:
            failures.append(f"{name}: got {got!r}, want {want!r}")

    check("odd median", median([3, 1, 2]), 2)
    check("even median", median([1, 2, 3, 4]), 2.5)
    check("cell with a range", cell([10, 30, 20], 3), "20 (10-30)")
    check("cell of one value", cell([7, 7], 2), "7")
    check("cell of a half", cell([1, 2], 2), "1.5 (1-2)")
    check("cell of no value", cell([], 3), "-")
    check("cell with a run missing", cell([4, 6], 3), "5 (4-6) [2 of 3]")
    check("a bool is not a number", value({"session_kept": True}, ("session_kept",)), None)
    check("a missing path", value({"block": None}, ("block", "ok")), None)

    def run(row, library, repeat, **fields):
        return {"row": row, "library": library, "mode": "client", "scenario": "S3",
                "repeat": repeat, **fields}

    fixture = [
        run("R0", "wz", 1, block={"ok": 100, "delivered": 100, "lost": 0, "p50_us": 5,
                                  "p99_us": 50, "max_us": 900},
            session_kept=True, reconnect_ms=1200),
        run("R0", "wz", 2, block={"ok": 120, "delivered": 110, "lost": 10, "p50_us": 7,
                                  "p99_us": 70, "max_us": 1100},
            session_kept=False, reconnect_ms=None),
        run("R0", "wz", 3, error="no match within 10 s"),
        run("R0", "zenoh-pico", 1, block={"ok": 90}, session_kept=True, reconnect_ms=800),
        {"row": "R0", "library": "wz", "mode": "peer", "scenario": "S4", "repeat": 1,
         "skipped": "only a peer"},
    ]
    lines = table("S3", fixture)
    by_row = {line.split(" | ")[0].lstrip("| "): line for line in lines if line.startswith("| R")
              or line.startswith("| P")}
    check("rows in order", [line.split(" | ")[0] for line in lines if line.startswith("| ")][1:],
          ["| P", "| R0"])
    wz = by_row.get("R0", "").split(" | ")
    check("runs and errors", wz[2] if len(wz) > 2 else None, "2 (1 error)")
    check("block ok median and range", wz[3] if len(wz) > 3 else None, "110 (100-120)")
    check("block lost", wz[5] if len(wz) > 5 else None, "5 (0-10)")
    check("a stream with no drop", wz[6] if len(wz) > 6 else None, "-")
    check("reconnect missing in one run", wz[12] if len(wz) > 12 else None, "1200 [1 of 2]")
    check("session kept", wz[-1].rstrip(" |") if wz else None, "1 of 2")
    pico = by_row.get("P", "").split(" | ")
    check("control's block ok", pico[3] if len(pico) > 3 else None, "90")
    s4 = table("S4", fixture)
    check("a skipped scenario names its reason", s4[-2] if len(s4) > 1 else None,
          "peer mode: no run (only a peer)")
    check("a scenario with no run prints nothing", table("S0", fixture), [])
    check("no publisher-ended column when every publisher ran to the end",
          "publisher ended" in "\n".join(lines), False)
    ended = table("S3", fixture + [run("R1", "wz", 1, block={"delivered": 40}, session_kept=False,
                                        publisher_exit={"code": None, "signal": 13,
                                                        "text": "signal: 13 (SIGPIPE)"})])
    r1 = next((line for line in ended if line.startswith("| R1")), "").split(" | ")
    check("a publisher that ended is counted with how",
          r1[-1].rstrip(" |") if r1 else None, "1 of 1 (signal: 13 (SIGPIPE))")
    check("the run whose publisher ended keeps what was delivered",
          r1[4] if len(r1) > 4 else None, "40")
    def s1(repeat, block, drop):
        return {"row": "R0", "library": "wz", "mode": "client", "scenario": "S1",
                "repeat": repeat, "block": block, "drop": drop}

    summarised = [
        s1(1, {"max_us": 1_500_000, "delivered": 900, "sent": 1000},
           {"ok": 100, "codes": "-100:20", "delivered": 100}),
        s1(2, {"max_us": 2_500_000, "delivered": 1000, "sent": 1000},
           {"ok": 90, "codes": "-100:30,-73:1", "delivered": 85}),
        {"row": "R0", "library": "wz", "mode": "client", "scenario": "S3", "repeat": 1,
         "rel": {"lost": 12, "missed_reported": 12}},
        {"row": "R0", "library": "wz", "mode": "client", "scenario": "S3", "repeat": 2,
         "error": "no match within 10 s"},
    ]
    rows = [line for line in summary(summarised) if line.startswith("| R0")]
    check("one summary row a (row, library)", len(rows), 1)
    got = rows[0].strip("| ").split(" | ") if rows else []
    check("summary row", got, [
        "R0", "wz",
        "2000 (1500-2500)", "950 (900-1000) / 1000",
        "95 (90-100) / 25 (20-30) / 92.5 (85-100); ok - delivered 2.5 (0-5)", "12 / 12",
        "-", "- / -", "- / - / -; -", "- / -",
    ])
    check("answers that match what arrived agree",
          summary_cells([s1(1, {}, {"ok": 4, "codes": "", "delivered": 4})], [])[2],
          "4 / 0 / 4; agrees")
    check("no tx_failed count without the run's answers", code_count({"codes": None}, TX_FAILED),
          None)
    text = render(fixture, {"commit": "abc", "host": "h", "command": ["x", "--rows", "R0"],
                            "repeats": 3})
    check("the error is listed", "- R0 client S3 #3: no match within 10 s" in text, True)
    check("no retry line when no run stated one", "- retry:" in text, False)
    retried = [{"row": "R6", "library": "wz", "mode": "client", "scenario": "S0", "repeat": 1,
                "retry": "10,1"},
               {"row": "R6", "library": "wz", "mode": "peer", "scenario": "S0", "repeat": 1,
                "retry": "10,1"},
               {"row": "R0", "library": "wz", "mode": "client", "scenario": "S0", "repeat": 1,
                "retry": None}]
    check("one retry line a row that stated one", retries(retried),
          ["- retry: row R6 (wz) puts drop and drop64 with a retry of 10,1 (attempts,delay_ms); "
           "zenoh-pico has no door to state one, so the row measures wz alone"])

    def group(row, library, repeat, members):
        return {"row": row, "library": library, "mode": "client", "scenario": "S5",
                "repeat": repeat, "s5": {"members": members}}

    s5 = table("S5", [group("R5", "wz", 1, {"left": 1, "arrived": 2}),
                      group("R5", "wz", 2, {"left": 3, "arrived": 4}),
                      group("R0", "zenoh-pico", 1, {"left": 1, "arrived": 1}),
                      group("R6", "wz", 1, None)])
    header = next((line for line in s5 if line.startswith("| row")), "").strip("| ").split(" | ")
    check("S5 carries the member columns", header[-3:-1], ["member lost", "member rejoined"])
    r5 = next((line for line in s5 if line.startswith("| R5")), "").strip("| ").split(" | ")
    check("member lost and rejoined of R5", r5[-3:-1], ["2 (1-3)", "3 (2-4)"])
    p = next((line for line in s5 if line.startswith("| P")), "").strip("| ").split(" | ")
    check("the control's members", p[-3:-1], ["1", "1"])
    r6 = next((line for line in s5 if line.startswith("| R6")), "").strip("| ").split(" | ")
    check("a run without a count leaves its cells empty", r6[-3:-1], ["-", "-"])
    check("R6 is printed after R5", [line.split(" | ")[0] for line in s5 if line.startswith("| ")][1:],
          ["| P", "| R5", "| R6"])

    for failure in failures:
        print(f"link-policy-table selftest FAIL: {failure}", file=sys.stderr)
    if failures:
        return 1
    print("link-policy-table selftest: ok")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("out", nargs="?", type=Path,
                        help="the directory measure-link-policies.sh wrote runs.jsonl and meta.json to")
    parser.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.out is None:
        parser.error("name the results directory, or --selftest")
    runs_path = args.out / "runs.jsonl"
    meta_path = args.out / "meta.json"
    if not runs_path.is_file():
        print(f"link-policy-table: {runs_path} does not exist", file=sys.stderr)
        return 2
    meta = json.loads(meta_path.read_text(encoding="utf-8")) if meta_path.is_file() else {}
    print(render(read_runs(runs_path), meta))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
