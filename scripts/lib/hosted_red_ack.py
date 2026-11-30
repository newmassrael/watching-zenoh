#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""Is a red hosted run acknowledged by a row THIS push adds?

R4393 (no register item) -- the acknowledgement any pusher, a queue integrator included, reads.

The previous-run gate (`scripts/lib/previous-run-gate.sh`) refuses a push while the
previous hosted run is red unless someone who looked says so. The saying used to be an
environment variable on the pushing process (`WZ_ACK_RED=<run id>`). A verdict that
depends on the pusher's environment cannot be reproduced by anything that pushes for
the pusher: a queue integrator cherry-picks a commit, runs the repository's pre-push
hook on the result and pushes, and the author's environment is not there. The saying
is therefore a row in `docs/hosted-red-acks.md`, written in a commit of the range being
pushed, and the gate reads the row from the range it is given.

A row acknowledges run R for this push when the range ADDS a table row whose second
cell holds R written in backticks. That is exactly the file's own format: the second
column is `run`, and a row naming two runs holds both (`` `1`,`2` ``). Three properties
are kept on purpose:

  * per push: only a row ADDED in the range counts, so a row from an earlier push
    cannot cover a later red silently, which is what the environment variable's
    "per invocation" guaranteed and the file's own rows record being repeated for;
  * per run: the id is matched whole between backticks, so one run's id never
    acknowledges another whose digits contain it;
  * by the author, not the gate: nothing here reads the first column, so the label is
    the author's (a slug, a debt item), and it needs no round number the commit cannot
    know.

A row also NAMES EVERY JOB THAT FAILED in the run it acknowledges (2026-11-30). Each
`--job <name>` the gate passes is one failed job of the run, and the row that names the
run must hold that job's key: the `Layer <id>` its name carries in parentheses
(`non-default test legs (Layer C1bnl, shard 4/6)` is `Layer C1bnl`), or its whole name
when it carries none. Before this a row named the run alone, so a run that failed in one
more job than the run before it was acknowledged by the same row, and four reds of one
lane surfaced one at a time over four days behind a red that was already acknowledged.
Now a new failing job is one the author has to name, and so to have read.

    hosted_red_ack.py --range <base>..<tip> --run <id> [--job <name>]... [--repo <dir>]
        exit 0 acknowledged; 1 not acknowledged (the jobs no row names are listed);
        2 usage or git failed
    hosted_red_ack.py --selftest
"""

from __future__ import annotations

import re
import subprocess
import sys
import tempfile
from pathlib import Path

ACK_FILE = "docs/hosted-red-acks.md"


def added_rows(repo: Path, rng: str) -> list[str]:
    """The table rows the range adds to the acknowledgement file."""
    out = subprocess.run(
        ["git", "-C", str(repo), "diff", "-U0", "--no-color", rng, "--", ACK_FILE],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    return [line[1:] for line in out.splitlines() if line.startswith("+") and not line.startswith("+++")]


LAYER_IN_NAME = re.compile(r"\(Layer ([A-Za-z0-9]+)")


def job_key(name: str) -> str:
    """What a row has to hold to name the failed job `name`: its `Layer <id>`, or the name."""
    m = LAYER_IN_NAME.search(name)
    return f"Layer {m.group(1)}" if m else name


def names(text: str, key: str) -> bool:
    """Whether `text` holds `key` as a whole: `Layer C1bnl` does not name `Layer C1bn`."""
    return re.search(r"(?<![A-Za-z0-9])" + re.escape(key) + r"(?![A-Za-z0-9])", text) is not None


def unnamed_jobs(rows: list[str], run: str, jobs: list[str]) -> list[str] | None:
    """The keys of `jobs` that the best row naming `run` leaves out, or None when no row names
    `run`. A row names the run when its second cell holds it between backticks; it names a job
    when the cells after it hold the job's key ([`job_key`])."""
    needle = f"`{run}`"
    best: list[str] | None = None
    for row in rows:
        if not row.startswith("|"):
            continue
        cells = row.split("|")
        # cells[0] is the text before the first bar; the first column is cells[1].
        if len(cells) > 2 and needle in cells[2]:
            rest = "|".join(cells[3:])
            missing = [job_key(j) for j in jobs if not names(rest, job_key(j))]
            if best is None or len(missing) < len(best):
                best = missing
    return best


def acknowledges(rows: list[str], run: str, jobs: list[str] | None = None) -> bool:
    """True when a row names `run` and every job of `jobs` (see [`unnamed_jobs`])."""
    missing = unnamed_jobs(rows, run, jobs or [])
    return missing is not None and not missing


def _git(repo: Path, *args: str) -> str:
    return subprocess.run(
        ["git", "-C", str(repo), "-c", "user.name=t", "-c", "user.email=t@t", *args],
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()


def selftest() -> int:
    header = "| label | run | commit | note |\n|---|---|---|---|\n"
    failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp)
        _git(repo, "init", "-q")
        (repo / "docs").mkdir()
        ack = repo / ACK_FILE
        ack.write_text(header + "| old | `111` | `aaaa` | read earlier |\n", encoding="utf-8")
        (repo / "docs" / "other.md").write_text("x\n", encoding="utf-8")
        _git(repo, "add", "-A")
        _git(repo, "commit", "-q", "-m", "base")
        base = _git(repo, "rev-parse", "HEAD")

        def step(text: str, other: str | None = None) -> str:
            ack.write_text(text, encoding="utf-8")
            if other is not None:
                (repo / "docs" / "other.md").write_text(other, encoding="utf-8")
            _git(repo, "add", "-A")
            _git(repo, "commit", "-q", "-m", "step")
            return _git(repo, "rev-parse", "HEAD")

        old = header + "| old | `111` | `aaaa` | read earlier |\n"
        tip = step(old + "| mine | `222` | `bbbb` | new |\n| two | `333`,`444` | `cccc` | pair |\n")
        rng = f"{base}..{tip}"

        def check(name: str, got: bool, want: bool) -> None:
            nonlocal failed
            ok = got == want
            print(f"  {'ok  ' if ok else 'FAIL'} {name}")
            failed += 0 if ok else 1

        rows = added_rows(repo, rng)
        check("a row added in the range acknowledges its run", acknowledges(rows, "222"), True)
        check("a row naming two runs acknowledges each", acknowledges(rows, "333") and acknowledges(rows, "444"), True)
        check("a run no row names is not acknowledged", acknowledges(rows, "555"), False)
        check("a row of an earlier push does not count", acknowledges(rows, "111"), False)
        check("an id inside a longer id is not the run", acknowledges(rows, "22"), False)
        check("an id not between backticks is not the run", acknowledges(["| x | 222 | y | z |"], "222"), False)
        check("the run named in the note cell is not acknowledged", acknowledges(["| x | `1` | y | `222` |"], "222"), False)
        check("a line that is not a table row is not an acknowledgement", acknowledges(["note `222`"], "222"), False)

        tip2 = step(old, other="y\n")
        check("a range that adds no row acknowledges nothing", acknowledges(added_rows(repo, f"{tip}..{tip2}"), "222"), False)
        check("a row removed in the range acknowledges nothing", acknowledges(added_rows(repo, f"{tip}..{tip2}"), "333"), False)
        check("a row added and removed inside the range counts for nothing", acknowledges(added_rows(repo, f"{base}..{tip2}"), "222"), False)

        tip3 = step(old + "| again | `222` | `dddd` | acknowledged again |\n")
        check("a run acknowledged again by a later push counts there", acknowledges(added_rows(repo, f"{tip2}..{tip3}"), "222"), True)
        check("the CLI form agrees with the function", main(["--repo", str(repo), "--range", f"{tip2}..{tip3}", "--run", "222"]) == 0, True)
        check("the CLI form refuses a run the range does not name", main(["--repo", str(repo), "--range", f"{tip2}..{tip3}", "--run", "999"]) == 1, True)

        # The failed jobs of the run, each named by the row.
        named = ["| r | `7` | `e` | Layer C1bn: a red read; and pico library package x86 single (windows-latest) |"]
        both = ["passive-dissection feature set (Layer C1bn)", "pico library package x86 single (windows-latest)"]
        check("a row naming every failed job acknowledges", acknowledges(named, "7", both), True)
        check("a job named by its Layer id is named", job_key("non-default test legs (Layer C1bnl, shard 4/6)") == "Layer C1bnl", True)
        check("a job with no Layer id is named whole", job_key("codegen verify (Layers B + B2 + Bc)") == "codegen verify (Layers B + B2 + Bc)", True)
        check("a failed job the row leaves out is not acknowledged",
              acknowledges(named, "7", both + ["routing + adminspace lanes (Layer C1y)"]), False)
        check("the job left out is the one reported",
              unnamed_jobs(named, "7", both + ["routing + adminspace lanes (Layer C1y)"]) == ["Layer C1y"], True)
        check("a job named only in another run's row is not named for this run",
              acknowledges(named + ["| s | `8` | `f` | Layer C1y |"], "7", ["x (Layer C1y)"]), False)
        check("a longer Layer id does not name a shorter one", acknowledges(["| r | `7` | `e` | Layer C1bnl |"], "7", ["y (Layer C1bn)"]), False)
    total = 21
    print(f"hosted_red_ack selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    opts: dict[str, str] = {}
    jobs: list[str] = []
    it = iter(argv)
    for key in it:
        if key not in ("--range", "--run", "--repo", "--job"):
            print(__doc__, file=sys.stderr)
            return 2
        try:
            value = next(it)
        except StopIteration:
            print(__doc__, file=sys.stderr)
            return 2
        if key == "--job":
            jobs.append(value)
        else:
            opts[key] = value
    if "--range" not in opts or "--run" not in opts or not re.fullmatch(r"[0-9]+", opts["--run"]):
        print(__doc__, file=sys.stderr)
        return 2
    try:
        rows = added_rows(Path(opts.get("--repo", ".")), opts["--range"])
    except (subprocess.CalledProcessError, OSError) as err:
        print(f"hosted_red_ack: git could not read the range: {err}", file=sys.stderr)
        return 2
    missing = unnamed_jobs(rows, opts["--run"], jobs)
    if missing is None:
        return 1
    if missing:
        print(
            f"hosted_red_ack: a row names run {opts['--run']} but not every job that failed in it; "
            "name each (its `Layer <id>`, or its whole name) in that row: " + "; ".join(missing),
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
