#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4906 (no register item) -- QEMU starts only through scripts/qemu-arm.sh, which decides the guest's
clock.

The design is `docs/deterministic-tests.md` section 12.

## The defect

A guest QEMU starts without -icount reads the host's clock: the time an image measures over its
own work grows with the load on the host, and a deadline in the image fires on one run and not on
the next. Layer Qz was red on most hosted runs for five days because an image's session fixture
gave a lease of 0 ms: on the host tests' frozen clocks the lease never expired, and on the board
clock under QEMU it expired whenever a tick fell between two reads, which the host's load decided.
The emulator's clock made a defect of the image look like a flake. Each lane started QEMU with
arguments of its own, and the Qz lane's comment said its flags mirrored west's while none of them
set a clock.

## What is checked

The POPULATION is every tracked file a lane, a hook, a runner or a test executes: `.sh`, `.py`,
`.rs`, `.toml`, `.yml`, `.yaml` and the files of `.githooks/`. Each is read with its comments
removed (`#` lines of a shell, TOML or YAML file; Python's comment tokens; Rust's comments through
`rust_comments.py`), its strings kept, since an argv is written in strings.

A START of QEMU is the name `qemu-system-<arch>` followed, past a closing quote, a comma, a
parenthesis, a line continuation, a `.arg(` / `.args([` or an opening bracket, by an option
(`-` and a letter), or a Rust `Command::new` given the name. A finding is

- a start in any file but `scripts/qemu-arm.sh` and the rows of `EXEMPT`;
- a row of `EXEMPT` whose file has no start (the row is stale);
- a wrapper that is not tracked as executable, or that does not add `-icount`;
- a population of no file: the gate lost its subject.

## What this does not claim

- A start through a name held in a variable: `scripts/host-bench/mcu_speed.py` builds its argv from
  `--qemu` and states its own `-icount` (shift 0, sleep=on, the platform its table pins), which its
  selftest holds; the text read does not see it.
- That the wrapper's clock is right for a machine: that is the wrapper's table and its refusal of
  a machine it has no clock for.
"""

from __future__ import annotations

import io
import re
import subprocess
import sys
import tokenize
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rust_comments import strip_comments  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
WRAPPER = "scripts/qemu-arm.sh"
SUFFIXES = (".sh", ".py", ".rs", ".toml", ".yml", ".yaml")

# Files that spell a start of QEMU no one runs, with the reason.
EXEMPT = {
    "scripts/lib/zephyr_board_table_gate.py": "a fixture of run-ci.sh text its selftest parses; nothing runs it",
    "tools/wz-verify/wz-verify/src/gates/zephyr_board_table_gate.rs": "the board table gate's Rust port: the same run-ci.sh fixture; nothing runs it",
    "scripts/lib/qemu_guest_clock_gate.py": "this gate's own fixtures",
    "tools/wz-verify/wz-verify/src/gates/qemu_guest_clock_gate.rs": "the Rust port of this gate: its own fixtures",
}

_START = re.compile(
    r"qemu-system-[A-Za-z0-9_]+[\"']?"
    r"(?:\s|\\\n|[,)\[]|\.args?\(\[?)*"
    r"[\"']?-[A-Za-z]"
)
_RUST_NEW = re.compile(r"Command::new\(\s*\"qemu-system-")


def in_population(path: str) -> bool:
    return path.startswith(".githooks/") or path.endswith(SUFFIXES)


def code_of(path: str, text: str) -> str:
    """The text of a file with its comments removed and its strings kept."""
    if path.endswith(".rs"):
        return strip_comments(text)
    if path.endswith(".py"):
        try:
            tokens = list(tokenize.generate_tokens(io.StringIO(text).readline))
        except (tokenize.TokenError, SyntaxError):
            return text
        lines = text.splitlines(keepends=True)
        for tok in reversed(tokens):
            if tok.type == tokenize.COMMENT:
                row, col = tok.start
                line = lines[row - 1]
                lines[row - 1] = line[:col] + line[tok.end[1]:]
        return "".join(lines)
    return "".join(line for line in text.splitlines(keepends=True) if not line.lstrip().startswith("#"))


def starts(path: str, text: str) -> int:
    """The number of starts in a file: a Rust `Command::new` and the argv after it are one."""
    code = code_of(path, text)
    at = {m.start() for m in _START.finditer(code)}
    at |= {m.end() - len("qemu-system-") for m in _RUST_NEW.finditer(code)}
    return len(at)


def grade(files: dict[str, str], executable: set[str]) -> list[str]:
    """The findings for the population `files` (path to text) and the paths tracked executable."""
    out: list[str] = []
    population = {p: t for p, t in files.items() if in_population(p)}
    if not population:
        return ["the population is empty: no tracked file the gate reads"]
    wrapper = population.get(WRAPPER)
    if wrapper is None:
        out.append(f"{WRAPPER} is not tracked")
    else:
        if WRAPPER not in executable:
            out.append(f"{WRAPPER} is not tracked as executable (mode 100755)")
        if "-icount" not in code_of(WRAPPER, wrapper):
            out.append(f"{WRAPPER} adds no -icount")
    for path, text in sorted(population.items()):
        if path == WRAPPER:
            continue
        n = starts(path, text) if "qemu-system-" in text else 0
        if path in EXEMPT:
            if n == 0:
                out.append(f"{path}: an EXEMPT row for a file that starts no QEMU (stale; remove the row)")
            continue
        if n:
            out.append(
                f"{path}: starts QEMU {n} time(s) outside {WRAPPER}; start it through the wrapper, "
                f"which decides the guest's clock"
            )
    return out


def tracked() -> tuple[dict[str, str], set[str]]:
    listing = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "-s"], check=True, capture_output=True, text=True
    ).stdout
    files: dict[str, str] = {}
    executable: set[str] = set()
    for line in listing.splitlines():
        meta, path = line.split("\t", 1)
        if not in_population(path):
            continue
        if meta.split()[0] == "100755":
            executable.add(path)
        try:
            files[path] = (ROOT / path).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
    return files, executable


def check() -> int:
    files, executable = tracked()
    findings = grade(files, executable)
    if findings:
        for f in findings:
            print(f"  qemu-guest-clock: {f}", file=sys.stderr)
        print(f"  qemu-guest-clock FAIL: {len(findings)} finding(s)", file=sys.stderr)
        return 1
    print(f"  qemu-guest-clock OK: {len(files)} file(s) read, QEMU starts only through {WRAPPER}")
    return 0


def selftest() -> int:
    wrapper = 'exec qemu-system-arm "$@" -icount shift=5 -rtc clock=vm\n'
    base = {WRAPPER: wrapper, "scripts/lib/zephyr_board_table_gate.py": 'X = """\nqemu-system-arm -cpu m3\n"""\n',
            "scripts/lib/qemu_guest_clock_gate.py": "qemu-system-arm -cpu\n"}
    exe = {WRAPPER}
    rows = [
        ("the tree's shape", {}, exe, None),
        ("a shell start", {"scripts/a.sh": "timeout 4 qemu-system-arm -cpu cortex-m3 \\\n"}, exe, "scripts/a.sh: starts"),
        ("a continued shell start", {"scripts/a.sh": "    qemu-system-arm \\\n        -M x\n"}, exe, "scripts/a.sh: starts"),
        ("a cargo runner", {"d/.cargo/config.toml": 'runner = "qemu-system-arm -cpu x -kernel"\n'}, exe, "config.toml: starts"),
        ("a Rust Command", {"t.rs": 'Command::new("qemu-system-arm")\n    .args(["-cpu"])\n'}, exe, "t.rs: starts"),
        ("a Python argv", {"p.py": 'subprocess.run(["qemu-system-arm", "-M", m])\n'}, exe, "p.py: starts"),
        ("a hook", {".githooks/pre-push": "qemu-system-riscv32 -M virt\n"}, exe, ".githooks/pre-push: starts"),
        ("a shell comment is no start", {"scripts/a.sh": "# qemu-system-arm -cpu x boots\n"}, exe, None),
        ("a Rust comment is no start", {"t.rs": "// qemu-system-arm -cpu x\n"}, exe, None),
        ("a Python comment is no start", {"p.py": "x = 1  # qemu-system-arm -M y\n"}, exe, None),
        ("a name without an option is no start", {"scripts/a.sh": 'command -v qemu-system-arm >/dev/null\necho "via qemu-system-arm $m"\n'}, exe, None),
        ("the wrapper started through", {"scripts/a.sh": "timeout 4 scripts/qemu-arm.sh -cpu x\n"}, exe, None),
        ("a wrapper not executable", {}, set(), "not tracked as executable"),
        ("a wrapper without a clock", {WRAPPER: 'exec qemu-system-arm "$@"\n'}, exe, "adds no -icount"),
        ("a stale exemption", {"scripts/lib/qemu_guest_clock_gate.py": "nothing\n"}, exe, "stale"),
        ("a markdown file is not read", {"docs/a.md": "qemu-system-arm -cpu x\n"}, exe, None),
    ]
    bad = 0
    for name, extra, executable, needle in rows:
        files = dict(base)
        files.update(extra)
        findings = grade(files, executable)
        ok = (not findings) if needle is None else any(needle in f for f in findings)
        print(f"  selftest {'ok  ' if ok else 'BAD '} {name}")
        if not ok:
            bad += 1
            for f in findings:
                print(f"      {f}", file=sys.stderr)
    findings = grade({"docs/a.md": "x\n"}, set())
    ok = findings == ["the population is empty: no tracked file the gate reads"]
    print(f"  selftest {'ok  ' if ok else 'BAD '} an empty population")
    bad += 0 if ok else 1
    if bad:
        print(f"  qemu-guest-clock selftest FAIL: {bad} row(s)", file=sys.stderr)
        return 1
    print("  qemu-guest-clock selftest: every row held")
    return 0


def main(argv: list[str]) -> int:
    modes = {"--check": check, "--selftest": selftest}
    if len(argv) != 2 or argv[1] not in modes:
        print("usage: qemu_guest_clock_gate.py --check | --selftest (a mode is required; there is no default)",
              file=sys.stderr)
        return 2
    return modes[argv[1]]()


if __name__ == "__main__":
    sys.exit(main(sys.argv))
