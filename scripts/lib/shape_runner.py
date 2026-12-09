#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4954 (no register item) -- run one cargo build shape: the program a unit of
`[checks.preflight]` runs.

The citation is the round that first compiled the lanes' build shapes alone
(`scripts/lib/preflight_shapes.py`, which plans them); this is the part of it that runs on the
machine bx gives a unit, kept apart from the reader that plans them.

## Why a program of its own

A shape's verdict is kept under its key, S(s, t) (`lane_digest.build_record`,
`docs/design/verify-incremental.md`), and what runs the shape is part of what the verdict depends
on: the key holds this file's blob. The planner beside it is rewritten far more often than the run
changes, for reasons that move no verdict, so the run is a file that imports nothing of the tree,
and a change to the planner keeps every shape's key. A change here moves every shape, as it must.

## What it does

`--cwd D [--env K=V]... -- cargo ...`: binds the words the planner leaves to the machine (`@ROOT@`
the checkout the unit runs in, `{host}` its toolchain's host), runs the cargo command in that
directory with those variables added, and prints one line, PASS or FAIL, then on a failure the
build's first error lines and its tail, as `wz_build_evidence` prints a failed build. A shape whose
target has no standard library on this machine is not built and says NO-TARGET.

    python3 scripts/lib/shape_runner.py --cwd D [--env K=V]... -- cargo ...
    python3 scripts/lib/shape_runner.py --selftest

Exit: 0 the shape compiled; 1 it did not; 2 usage; 3 (`NO_TARGET`) the machine cannot build its
target, which bx reads as unmeasured (the unit's `unmeasured_status`).
"""

from __future__ import annotations

import os
import re
import shlex
import subprocess
import sys
import time
from pathlib import Path
from typing import Callable

#: The planner's word for the root of the checkout a unit runs in.
ROOT = "@ROOT@"
#: The planner's word for the host triple of the toolchain where a unit runs.
HOST = "{host}"
#: The exit of a shape whose target this machine's toolchain has no standard library for.
NO_TARGET = 3
#: Where a build's error lines are stated (`WZ_BUILD_ERROR_MARKERS`), read only to print a failure.
BUILD_EVIDENCE = "scripts/lib/build-evidence.sh"
#: How many first error lines, and how many last lines, a failure prints.
FIRST_LINES = 16
TAIL_LINES = 30
SAY = "preflight:"


def error_markers(text: str) -> re.Pattern[str]:
    """`WZ_BUILD_ERROR_MARKERS` of `build-evidence.sh` as a python pattern: one statement of what
    an error line of a build is."""
    m = re.search(r"(?m)^WZ_BUILD_ERROR_MARKERS='([^']*)'", text)
    if m is None:
        raise ValueError(f"{BUILD_EVIDENCE} states no WZ_BUILD_ERROR_MARKERS")
    return re.compile(m.group(1).replace("[[:space:]]", r"\s"), re.M)


def evidence(output: str, markers: re.Pattern[str]) -> list[str]:
    """What a failed shape prints: its first error lines with their numbers, then its tail, as
    `wz_build_evidence` prints a failed build."""
    lines = output.splitlines()
    first = [f"{n}:{line}" for n, line in enumerate(lines, 1) if markers.search(line)][:FIRST_LINES]
    out = (["  -- the first error line(s) of the build, with their line numbers --", *first] if first
           else ["  -- no line of the build carries an error marker; the tail follows --"])
    out.append(f"  -- the build's last {TAIL_LINES} line(s) --")
    return out + lines[-TAIL_LINES:]


def bound(root: Path, env: list[str], argv: list[str], host: Callable[[], str]) -> tuple[dict[str, str], list[str]]:
    """A unit's environment and command as it runs: `ROOT` the checkout it runs in, `HOST` the host
    of the toolchain there (`host`, asked only when a word names it). Bound where the unit runs and
    not where it is planned: a fleet machine's checkout is not at the planner's path, and a value a
    build reads with `include!(env!(..))` must be absolute, since a relative one is read from the
    source file's directory."""
    def word(w: str) -> str:
        w = w.replace(ROOT, str(root))
        return w.replace(HOST, host()) if HOST in w else w

    return dict(e.split("=", 1) for e in (word(w) for w in env)), [word(w) for w in argv]


def run_shape(root: Path, cwd: str, env: list[str], argv: list[str]) -> int:
    """One unit: build the shape, say PASS or FAIL; NO_TARGET when the machine has no standard
    library for its target."""
    where = root / cwd
    host: str | None = None

    def host_of() -> str:
        nonlocal host
        if host is None:
            done = subprocess.run(["rustc", "-vV"], cwd=where, capture_output=True, text=True, check=False)
            m = re.search(r"(?m)^host: (\S+)", done.stdout)
            if m is None:
                raise RuntimeError(f"rustc -vV named no host: {done.stderr.strip()}")
            host = m.group(1)
        return host

    env_words, argv = bound(root, env, argv, host_of)
    shown_cmd = f"cd {cwd} && " + (" ".join(f"{k}={shlex.quote(v)}" for k, v in env_words.items()) + " "
                                   if env_words else "") + shlex.join(argv)
    if "--target" in argv:
        target = argv[argv.index("--target") + 1]
        if not target.endswith(".json"):
            done = subprocess.run(["rustc", "--print", "target-libdir", "--target", target], cwd=where,
                                  capture_output=True, text=True, check=False)
            libdir = done.stdout.strip()
            if done.returncode != 0 or not libdir or not Path(libdir).is_dir():
                print(f"{SAY} NO-TARGET this machine's toolchain has no standard library for {target}: "
                      f"{shown_cmd}", flush=True)
                return NO_TARGET
    started = time.monotonic()
    done = subprocess.run(argv, cwd=where, env={**os.environ, **env_words}, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True, check=False)
    secs = round(time.monotonic() - started)
    if done.returncode == 0:
        print(f"{SAY} PASS ({secs}s) {shown_cmd}", flush=True)
        return 0
    print(f"{SAY} FAIL (exit {done.returncode}, {secs}s) {shown_cmd}", flush=True)
    markers = error_markers((root / BUILD_EVIDENCE).read_text(encoding="utf-8"))
    print("\n".join(evidence(done.stdout or "", markers)), flush=True)
    return 1


def parse(args: list[str]) -> tuple[str, list[str], list[str]] | str:
    """(the directory, the variables, the cargo command) of a command line, or why it is refused.
    Read by hand: the command after `--` holds a `--` of its own (a clippy's lints)."""
    cwd, env, i = ".", [], 0
    while i < len(args) and args[i] != "--":
        if args[i] in ("--cwd", "--env") and i + 1 < len(args):
            if args[i] == "--cwd":
                cwd = args[i + 1]
            else:
                env.append(args[i + 1])
            i += 2
            continue
        return f"takes --cwd D, --env K=V and -- cargo ..., and was given {args[i]}"
    command = args[i + 1:]
    if not command or command[0] != "cargo":
        return f"runs a cargo command, and was given {command}"
    if any("=" not in e for e in env):
        return f"takes each --env as K=V, and was given {[e for e in env if '=' not in e]}"
    return cwd, env, command


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"shape_runner selftest: {name} FAILED {detail}")
        cases += 1

    asked: list[int] = []

    def host() -> str:
        asked.append(1)
        return "x86_64-unknown-linux-gnu"

    env, argv = bound(Path("/r"), ["WZ_PORT=@ROOT@/crates/p", "RUSTFLAGS=--target={host}"],
                      ["cargo", "check", "-p", "x"], host)
    # Red if @ROOT@ is left for the build to read, or read relative to the source's directory.
    expect("@ROOT@ is the checkout the unit runs in, the host the toolchain's there",
           env == {"WZ_PORT": "/r/crates/p", "RUSTFLAGS": "--target=x86_64-unknown-linux-gnu"}
           and argv == ["cargo", "check", "-p", "x"], (env, argv))
    asked.clear()
    bound(Path("/r"), [], ["cargo", "check"], host)
    # Red if the toolchain is asked for its host where no word names it: a unit pays a rustc run.
    expect("the host is asked only where a word names it", asked == [], asked)
    markers = error_markers("WZ_BUILD_ERROR_MARKERS='^error(\\[E[0-9]+\\])?:|^[[:space:]]*error:'\n")
    shown = evidence("a\nerror[E0308]: mismatched\nb\n   error: aborting\n", markers)
    # Red if a failure prints its tail alone, or an error line without its number.
    expect("first error lines, then the tail", shown[1:3] == ["2:error[E0308]: mismatched", "4:   error: aborting"],
           shown)
    expect("a build-evidence file that states no markers is refused",
           isinstance(_refused(lambda: error_markers("nothing\n")), ValueError))
    parsed = parse(["--cwd", "crates", "--env", "A=1", "--", "cargo", "clippy", "-p", "x", "--", "-D", "warnings"])
    # Red if a clippy's own `--` ends the command, or a variable or the directory is lost.
    expect("a command line with a clippy's lints", parsed == ("crates", ["A=1"],
                                                               ["cargo", "clippy", "-p", "x", "--", "-D", "warnings"]),
           parsed)
    refused = [parse(a) for a in (["--cwd"], ["--x", "--", "cargo"], ["--", "rustc"], ["--env", "A", "--", "cargo"])]
    # Red if a command line the runner cannot read runs something.
    expect("a command line it cannot read is refused", all(isinstance(r, str) for r in refused), refused)
    print(f"shape_runner selftest: {cases} cases pass")
    return 0


def _refused(call: Callable[[], object]) -> object:
    try:
        return call()
    except ValueError as err:
        return err


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if args == ["--selftest"]:
        return selftest()
    got = parse(args)
    if isinstance(got, str):
        print(f"{SAY} shape_runner.py {got}", file=sys.stderr)
        return 2
    cwd, env, command = got
    return run_shape(Path(__file__).resolve().parents[2], cwd, env, command)


if __name__ == "__main__":
    sys.exit(main())
