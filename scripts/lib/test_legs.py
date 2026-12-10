#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a lane runs of a test leg: the leg judged by the names
its harness lists, and the rows a layer ran, printed for a judge outside the lane.

## Why this is a module of its own

A lane's verdict is kept under the digest of what its run reads. The layers' records, the
removals and the pending files change with every verification run and every landing; a lane that
read them, or ran a module that names them, would run again after each for nothing. So what runs
inside a lane is here, and names none of them; the records, their judgement against what a layer
ran, the landing's fold and the static check are the test_sets module's, run outside the lanes.

## The verdict of a leg (`--verdict`)

The harness says what a command selects. `_runci_guarded_test <label> <command>`
(`scripts/lib/guarded-test.sh`) runs the command twice, as `--argv-list` and `--argv-run` write it: once listing
(`--list` among libtest's arguments) and once running, both with `--format pretty`, so the names
are printed whatever a `-q` after the `--` asked (libtest's `get_format` lets an explicit format
win), and without cargo's own `-q`, which hides the `Running <target>` line that says which
binary a name belongs to. Both outputs are read per test binary (`Running <target> (<path>)`,
`Doc-tests <crate>`), and the leg passes when, in every binary, the names run are the names
listed, none failed, at least one test is listed and at least one passed. A filter that matches
nothing, a binary whose tests all cfg out, a test the run skipped and a test that failed are each
red, named. The names the leg ran are left in the run's directory of sets (`--sets`), one file a
leg. A red leg ran none as listed (`--ran`), whether its test failed or its filter selected
none; how many tests the listing selected (`--listed`) tells the two apart. A leg whose label another command of the same layer already ran under is red too: the layer
reads its legs back by label, and its record judges only the labels that ran.

A name is `<package>|<target>|<test path>`: the package the command names (`-p`, `--package`,
or the directory of `--manifest-path`), else the binary's crate; the target as cargo prints it
(`src/lib.rs`, `tests/x.rs`, `doc`); the test path as libtest lists it.

## What a layer ran (`--close`)

When a layer ends, `--close` prints a row `<label> :: <name>` for each name its legs ran
(`test-sets ran: <layer> <row>`) and a line that closes the block with the count and digest of
its rows (`test-sets closed: <layer> <count> <digest>`), so a reader of a log that kept only part
of the block knows it. It judges nothing.

Usage:
    test_legs.py --argv-list|--argv-run -- ARGV...
    test_legs.py --verdict --list LIST --run RUN --rc N --label L --layer Y --sets DIR -- ARGV...
    test_legs.py --close --layer Y --sets DIR
    test_legs.py --selftest
"""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import io
import pathlib
import re
import sys
import tempfile

SEP = " :: "
RAN = "test-sets ran"
CLOSED = "test-sets closed"
#: The line a failed leg prints for each test that failed, its name as the leg's names are written
#: (`<package>|<target>|<test path>`): a red read from a log names the test case by it
#: (scripts/lib/red_life.py, docs/design/red-lifecycle.md 10).
FAILED = "test-sets failed"

_RUNNING = re.compile(r"^\s*Running (?:unittests )?(\S.*?) \((.+)\)\s*$")
_DOCTESTS = re.compile(r"^\s*Doc-tests (\S+)\s*$")
_LISTED = re.compile(r"^(.+): (?:test|benchmark)\s*$")
_RAN = re.compile(r"^test (.+?) \.\.\. ")
_FAILED = re.compile(r"^test (.+?) \.\.\. FAILED\s*$")
_SUMMARY = re.compile(r"^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed")
_HASH = re.compile(r"-[0-9a-f]{16}$")


# ---------------------------------------------------------------------------
# the verdict of a leg
# ---------------------------------------------------------------------------

def leg_argv(argv: list[str], listing: bool) -> list[str]:
    """The command a leg runs to list (`listing`) or to run its tests: `argv` without cargo's own
    `-q` / `--quiet` and with `--format pretty` (and `--list`) among libtest's arguments, after
    its `--`, one added when it has none. A command with no cargo runs a test binary, whose
    every argument is libtest's: the words are added at its end."""
    at = next((i for i, w in enumerate(argv) if pathlib.PurePath(w).name in ("cargo", "cargo.exe")),
              None)
    if at is None:
        return argv + ["--format", "pretty"] + (["--list"] if listing else [])
    end = argv.index("--", at) if "--" in argv[at:] else len(argv)
    cargo = [w for w in argv[at:end] if w not in ("-q", "--quiet")]
    libtest: list[str] = []
    rest = iter(argv[end + 1:])
    for word in rest:
        if word == "--format":
            next(rest, None)
        elif word.startswith("--format=") or word == "--list":
            continue
        else:
            libtest.append(word)
    libtest += ["--format", "pretty"] + (["--list"] if listing else [])
    return argv[:at] + cargo + ["--"] + libtest


# ---------------------------------------------------------------------------
# names
# ---------------------------------------------------------------------------

def escape(text: str) -> str:
    """`text` with the characters a row table's key may not hold written as %XX."""
    out = []
    for ch in text:
        if ch in '%"\\' or ord(ch) < 0x20 or ord(ch) == 0x7F:
            out.append(f"%{ord(ch):02X}")
        else:
            out.append(ch)
    return "".join(out).strip(" ")


def package_of(argv: list[str]) -> str | None:
    """The one package a cargo command names, or None: `-p X`, `-pX`, `--package X`,
    `--package=X`, else the directory of `--manifest-path` when it is not the workspace's."""
    named: list[str] = []
    manifest = None
    i = 0
    while i < len(argv):
        word = argv[i]
        if word == "--":
            break
        value = argv[i + 1] if i + 1 < len(argv) else None
        if word in ("-p", "--package") and value is not None:
            named.append(value)
            i += 1
        elif word.startswith("--package="):
            named.append(word.split("=", 1)[1])
        elif word.startswith("-p") and len(word) > 2 and not word.startswith("--"):
            named.append(word[2:])
        elif word == "--manifest-path" and value is not None:
            manifest = value
            i += 1
        elif word.startswith("--manifest-path="):
            manifest = word.split("=", 1)[1]
        i += 1
    if len(named) == 1:
        return named[0]
    if not named and manifest:
        parent = pathlib.PurePath(manifest).parent.name
        if parent and parent != "crates":
            return parent
    return None


def binary_key(argv: list[str]) -> str:
    """The key of the one binary a command that runs a test binary itself prints for: the file's
    name without its hash, the last word naming a built test binary, else the first path."""
    paths = [w for w in argv if "/" in w and not w.startswith("-")]
    built = [w for w in paths if _HASH.search(pathlib.PurePath(w).name)]
    word = (built or paths or argv[:1] or ["test"])[-1 if built else 0]
    return f"{_HASH.sub('', pathlib.PurePath(word).name)}|bin"


def binaries(text: str, single: str | None = None) -> dict[str, list[str]]:
    """The lines of a cargo test output each binary printed, keyed `<crate>|<target>`: the
    crate the binary's file is named after (its hash taken off) and the target cargo names.
    An output that names no binary is one binary's, keyed `single` when it is given."""
    out: dict[str, list[str]] = {}
    current: list[str] | None = [] if single is not None else None
    if current is not None:
        out[single] = current
    for line in text.splitlines():
        m = _RUNNING.match(line)
        if m:
            if single is not None and out.get(single) is current and not _ran_any(current):
                del out[single]
            stem = _HASH.sub("", pathlib.PurePath(m.group(2).strip()).name.removesuffix(".exe"))
            current = out.setdefault(f"{stem}|{m.group(1).strip()}", [])
            continue
        m = _DOCTESTS.match(line)
        if m:
            if single is not None and out.get(single) is current and not _ran_any(current):
                del out[single]
            current = out.setdefault(f"{m.group(1)}|doc", [])
            continue
        if current is not None:
            current.append(line)
    return out


def _ran_any(lines: list[str]) -> bool:
    return any(_LISTED.match(line) or _RAN.match(line) for line in lines)


def listed(lines: list[str]) -> set[str]:
    return {m.group(1).rstrip() for line in lines if (m := _LISTED.match(line))}


def ran(lines: list[str], names: set[str]) -> tuple[set[str], set[str]]:
    """The listed names a binary's run printed, and the names it printed that no listing holds.
    libtest prints a test's mode after its name (` - should panic`, ` - compile fail`), so a
    printed name is the listed one it starts with followed by ` - `."""
    seen: set[str] = set()
    stray: set[str] = set()
    for line in lines:
        m = _RAN.match(line)
        if not m:
            continue
        name = m.group(1).rstrip()
        while name not in names and " - " in name:
            name = name.rsplit(" - ", 1)[0].rstrip()
        (seen if name in names else stray).add(name)
    return seen, stray


def failed(lines: list[str]) -> set[str]:
    return {m.group(1).rstrip() for line in lines if (m := _FAILED.match(line))}


def failures(list_text: str, run_text: str, argv: list[str]) -> list[str]:
    """The names of the tests a leg's run failed, written as `judge` writes the names it ran: a
    failed line's mode (` - should panic`) taken off as `ran` takes it off."""
    package = package_of(argv)
    single = _single_binary(argv)
    want = {key: listed(lines) for key, lines in binaries(list_text, single).items()}
    out: set[str] = set()
    for key, lines in binaries(run_text, single).items():
        crate, target = key.split("|", 1)
        names = want.get(key, set())
        for name in failed(lines):
            while name not in names and " - " in name:
                name = name.rsplit(" - ", 1)[0].rstrip()
            out.add(f"{package or crate}|{target}|{name}")
    return sorted(out)


def summed(text: str) -> tuple[int, int]:
    """The passed and failed tests of every libtest summary in `text`."""
    p = f = 0
    for line in text.splitlines():
        m = _SUMMARY.match(line)
        if m:
            p += int(m.group(1))
            f += int(m.group(2))
    return p, f


# ---------------------------------------------------------------------------
# the verdict of a leg
# ---------------------------------------------------------------------------

def _single_binary(argv: list[str]) -> str | None:
    """The key of the one binary a command with no cargo runs; none for a cargo command."""
    if any(pathlib.PurePath(w).name in ("cargo", "cargo.exe") for w in argv):
        return None
    return binary_key(argv)


def selected(list_text: str, argv: list[str]) -> int:
    """How many tests a leg's listing selects, over every binary: what tells a filter that matched
    nothing from a test that ran and failed, which the verdict reads alike."""
    return sum(len(listed(lines)) for lines in binaries(list_text, _single_binary(argv)).values())


def judge(list_text: str, run_text: str, rc: int, argv: list[str]) -> tuple[list[str], list[str]]:
    """The findings of one leg and the names it ran (`<package>|<target>|<test path>`)."""
    findings: list[str] = []
    if rc != 0:
        findings.append(f"the command exited {rc}")
    package = package_of(argv)
    single = _single_binary(argv)
    want = {key: listed(lines) for key, lines in binaries(list_text, single).items()}
    got = binaries(run_text, single)
    names: list[str] = []
    for key in sorted(set(want) | set(got)):
        crate, target = key.split("|", 1)
        listed_here = want.get(key)
        if listed_here is None:
            findings.append(f"{key}: the run printed a binary the listing did not")
            continue
        lines = got.get(key)
        if lines is None:
            if listed_here:
                findings.append(f"{key}: listed {len(listed_here)} test(s), and the run never "
                                "started the binary")
            continue
        seen, stray = ran(lines, listed_here)
        for name in sorted(listed_here - seen):
            findings.append(f"{key}: listed and not run: {name}")
        for name in sorted(stray):
            findings.append(f"{key}: run and not listed: {name}")
        for name in sorted(failed(lines)):
            findings.append(f"{key}: failed: {name}")
        names.extend(f"{package or crate}|{target}|{name}" for name in seen)
    if not any(want.values()):
        findings.append("the command lists no test: its filter, features or cfg select nothing")
    p, f = summed(run_text)
    if f:
        findings.append(f"libtest reports {f} failed")
    if any(want.values()) and p == 0:
        findings.append("no test passed: every one listed was ignored")
    return findings, sorted(set(names))


def leg_file(sets: pathlib.Path, layer: str, label: str, argv: list[str]) -> pathlib.Path:
    digest = hashlib.sha256("\0".join([label, *argv]).encode()).hexdigest()[:12]
    slug = re.sub(r"[^A-Za-z0-9_.-]+", "_", label).strip("_")[:60] or "leg"
    return sets / layer / f"{slug}.{digest}.txt"


def write_leg(path: pathlib.Path, label: str, names: list[str]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join([f"# {label}\n", *(f"{n}\n" for n in names)]), encoding="utf-8")


def other_leg(sets: pathlib.Path, layer: str, label: str, argv: list[str]) -> pathlib.Path | None:
    """A leg of the layer that ran another command under `label`: a layer reads its legs back by
    label, so the two would be one leg to its record."""
    own = leg_file(sets, layer, label, argv)
    for path in sorted((sets / layer).glob("*.txt")) if (sets / layer).is_dir() else ():
        if path != own and path.read_text(encoding="utf-8").split("\n", 1)[0] == f"# {label}":
            return path
    return None


def read_legs(directory: pathlib.Path) -> dict[str, set[str]]:
    """The names each label ran, from the leg files of one layer's directory."""
    out: dict[str, set[str]] = {}
    if not directory.is_dir():
        return out
    for path in sorted(directory.glob("*.txt")):
        lines = path.read_text(encoding="utf-8").splitlines()
        if not lines or not lines[0].startswith("# "):
            continue
        out.setdefault(lines[0][2:], set()).update(line for line in lines[1:] if line)
    return out



def row_key(label: str, name: str) -> str:
    return f"{escape(label)}{SEP}{escape(name)}"


def rows_digest(rows: set[str]) -> str:
    return hashlib.sha256("".join(f"{k}\n" for k in sorted(rows)).encode()).hexdigest()[:12]


def ran_lines(layer: str, legs: dict[str, set[str]]) -> str:
    """What a layer prints of the tests its legs ran, a row a line, and the line that closes the
    block with its count and digest, so a reader of a log that lost lines knows it did."""
    rows = {row_key(label, name) for label, names in legs.items() for name in names}
    return ("".join(f"{RAN}: {layer} {key}\n" for key in sorted(rows))
            + f"{CLOSED}: {layer} {len(rows)} {rows_digest(rows)}\n")


# ---------------------------------------------------------------------------
# self test
# ---------------------------------------------------------------------------

LIST_OUT = """\
   Compiling wz-x v0.1.0
     Running unittests src/lib.rs (target/debug/deps/wz_x-0123456789abcdef)
a::one: test
a::two: test
a::slow: test

3 tests, 0 benchmarks
     Running tests/e2e.rs (target/debug/deps/e2e-fedcba9876543210)
walks: test
panics: test

2 tests, 0 benchmarks
   Doc-tests wz_x
src/lib.rs - Thing (line 3): test

1 test, 0 benchmarks
"""

RUN_OUT = """\
     Running unittests src/lib.rs (target/debug/deps/wz_x-0123456789abcdef)

running 3 tests
test a::one ... ok
test a::two ... ok
test a::slow ... ignored, takes a minute

test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out
     Running tests/e2e.rs (target/debug/deps/e2e-fedcba9876543210)

running 2 tests
test walks ... printed by the test
ok
test panics - should panic ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
   Doc-tests wz_x

running 1 test
test src/lib.rs - Thing (line 3) - compile fail ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
"""


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  test-legs selftest FAIL: {name} {detail}", file=sys.stderr)

    expect("the listing drops cargo's quiet and adds the format and --list after the --",
           leg_argv(["env", "A=1", "cargo", "test", "-p", "a", "--quiet", "--", "x", "--format=terse",
                     "-q"], True)
           == ["env", "A=1", "cargo", "test", "-p", "a", "--", "x", "-q", "--format", "pretty",
               "--list"], leg_argv(["env", "A=1", "cargo", "test", "-p", "a", "--quiet", "--", "x"],
                                   True))
    expect("a command with no -- is given one, and the run has no --list",
           leg_argv(["timeout", "600", "/x/bin/cargo", "test", "-q", "--lib", "f"], False)
           == ["timeout", "600", "/x/bin/cargo", "test", "--lib", "f", "--", "--format", "pretty"])
    expect("a test binary run by itself takes the words at its end",
           leg_argv(["sudo", "-E", "target/debug/deps/t-0123456789abcdef", "f", "--ignored"], True)
           == ["sudo", "-E", "target/debug/deps/t-0123456789abcdef", "f", "--ignored", "--format",
               "pretty", "--list"])
    binary = ["sudo", "-E", "target/debug/deps/wz_tap-0123456789abcdef", "live::"]
    findings, names = judge("live::a: test\nlive::b: test\n",
                            "running 2 tests\ntest live::a ... ok\ntest live::b ... ok\n"
                            "test result: ok. 2 passed; 0 failed; 0 ignored\n", 0, binary)
    expect("a binary's own output, which names no binary, is that binary's",
           findings == [] and names == ["wz_tap|bin|live::a", "wz_tap|bin|live::b"], (findings, names))

    argv = ["cargo", "test", "-p", "wz-x", "--", "a::"]
    findings, names = judge(LIST_OUT, RUN_OUT, 0, argv)
    expect("a leg that ran what it listed passes", findings == [], findings)
    expect("its names carry the package, the target and the test path",
           names == ["wz-x|doc|src/lib.rs - Thing (line 3)", "wz-x|src/lib.rs|a::one",
                     "wz-x|src/lib.rs|a::slow", "wz-x|src/lib.rs|a::two",
                     "wz-x|tests/e2e.rs|panics", "wz-x|tests/e2e.rs|walks"], names)
    _, by_crate = judge(LIST_OUT, RUN_OUT, 0, ["cargo", "test", "--workspace"])
    expect("without one named package the binary's crate names it",
           "wz_x|src/lib.rs|a::one" in by_crate and "e2e|tests/e2e.rs|walks" in by_crate, by_crate)
    skipped = RUN_OUT.replace("test a::two ... ok\n", "")
    findings, _ = judge(LIST_OUT, skipped, 0, argv)
    expect("a listed test the run never printed is red",
           any("listed and not run: a::two" in f for f in findings), findings)
    failing = RUN_OUT.replace("test a::two ... ok", "test a::two ... FAILED").replace(
        "2 passed; 0 failed; 1 ignored", "1 passed; 1 failed; 1 ignored")
    findings, _ = judge(LIST_OUT, failing, 101, argv)
    expect("a failed test is red by name and by the exit",
           any("failed: a::two" in f for f in findings) and any("exited 101" in f for f in findings),
           findings)
    # Red when a failed test is named otherwise than the leg names what it ran: the test case id of a
    # red read from a log is `<unit> :: <name>` (docs/design/red-lifecycle.md 10).
    _, ran_names = judge(LIST_OUT, failing, 101, argv)
    expect("a failed test is named as the names it ran are written, its mode taken off",
           failures(LIST_OUT, failing, argv) == ["wz-x|src/lib.rs|a::two"]
           and set(failures(LIST_OUT, failing, argv)) <= set(ran_names)
           and failures(LIST_OUT, failing.replace("test a::two ... FAILED", "test a::two - should panic ... FAILED"),
                        argv) == ["wz-x|src/lib.rs|a::two"]
           and failures(LIST_OUT, failing, ["cargo", "test", "--workspace"]) == ["wz_x|src/lib.rs|a::two"]
           and failures(LIST_OUT, RUN_OUT, argv) == [],
           (failures(LIST_OUT, failing, argv), ran_names))
    head = "     Running unittests src/lib.rs (target/debug/deps/wz_x-0123456789abcdef)\n"
    findings, _ = judge(head + "\n0 tests, 0 benchmarks\n",
                        head + "\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; "
                        "0 measured; 9 filtered out\n", 0, argv)
    expect("a command that lists nothing is red though it exits 0",
           any("lists no test" in f for f in findings), findings)
    head = "     Running tests/t.rs (target/debug/deps/t-0123456789abcdef)\n"
    findings, _ = judge(head + "slow: test\n",
                        head + "test slow ... ignored\ntest result: ok. 0 passed; 0 failed; 1 ignored; "
                        "0 measured; 0 filtered out\n", 0, argv)
    expect("a leg whose every test was ignored is red", any("no test passed" in f for f in findings),
           findings)
    stray = RUN_OUT.replace("test a::one ... ok", "test a::one ... ok\ntest a::three ... ok")
    findings, _ = judge(LIST_OUT, stray, 0, argv)
    expect("a test run and not listed is red",
           any("run and not listed: a::three" in f for f in findings), findings)
    findings, _ = judge(LIST_OUT, RUN_OUT.split("   Doc-tests")[0], 0, argv)
    expect("a binary listed and never started is red",
           any("wz_x|doc: listed 1 test(s), and the run never started" in f for f in findings),
           findings)
    expect("the package is read from each spelling cargo takes",
           [package_of(a) for a in (["test", "-p", "a"], ["test", "-pa"], ["test", "--package=a"],
                                     ["test", "--package", "a", "--", "-p", "b"],
                                     ["test", "--manifest-path", "../tools/a/Cargo.toml"],
                                     ["test", "--manifest-path", "Cargo.toml"],
                                     ["test", "-p", "a", "-p", "b"])]
           == ["a", "a", "a", "a", "a", None, None])
    block = ran_lines("C1x", {"C1x one": {"p|src/lib.rs|a"}, "C1x two": {"p|tests/t.rs|c"}})
    expect("a layer prints each row it ran and closes the block with their count and digest",
           block.splitlines() == [f"{RAN}: C1x C1x one{SEP}p|src/lib.rs|a",
                                  f"{RAN}: C1x C1x two{SEP}p|tests/t.rs|c",
                                  f"{CLOSED}: C1x 2 "
                                  + rows_digest({f"C1x one{SEP}p|src/lib.rs|a", f"C1x two{SEP}p|tests/t.rs|c"})],
           block)

    with tempfile.TemporaryDirectory() as scratch:
        base = pathlib.Path(scratch)
        head = "     Running unittests src/lib.rs (target/debug/deps/a-0123456789abcdef)\n"
        (base / "list").write_text(head + "m::x: test\n", encoding="utf-8")
        (base / "run").write_text(head + "test m::x ... ok\ntest result: ok. 1 passed; 0 failed\n",
                                  encoding="utf-8")
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            rcs = [main(["--argv-list", "--", "cargo", "test", "-p", "a", "-q"]),
                   main(["--verdict", "--list", str(base / "list"), "--run", str(base / "run"),
                         "--rc", "0", "--label", "L1", "--layer", "C9", "--sets", str(base / "sets"),
                         "--ran", str(base / "ran"), "--", "cargo", "test", "-p", "a"]),
                   main(["--close", "--layer", "C9", "--sets", str(base / "sets")]),
                   main(["--close", "--layer", "C8", "--sets", str(base / "sets")])]
        out = said.getvalue()
        said2 = io.StringIO()
        with contextlib.redirect_stdout(said2):
            main(["--argv-run", "--", "cargo", "test", "-p", "a", "--", "--ignored"])
        expect("a command's own -- survives the one that ends the options",
               said2.getvalue().split("\0")[:-1]
               == ["cargo", "test", "-p", "a", "--", "--ignored", "--format", "pretty"], said2.getvalue())
        expect("the three modes a lane runs: the command, the verdict and the rows the layer ran, "
               "a layer with no guarded leg closing an empty block",
               rcs == [0, 0, 0, 0]
               and out.endswith(f"{CLOSED}: C8 0 {rows_digest(set())}\n")
               and out.startswith("cargo\0test\0-p\0a\0--\0--format\0pretty\0--list\0")
               and "  L1: 1 test(s) listed, run and passed\n" in out
               and f"{RAN}: C9 L1{SEP}a|src/lib.rs|m::x\n" in out
               and (base / "ran").read_text(encoding="utf-8") == "1\n", (rcs, out))

        said3 = io.StringIO()
        with contextlib.redirect_stdout(said3):
            again = [main(["--verdict", "--list", str(base / "list"), "--run", str(base / "run"),
                           "--rc", "0", "--label", "L1", "--layer", "C9", "--sets", str(base / "sets"),
                           "--", "cargo", "test", "-p", "a"]),
                     main(["--verdict", "--list", str(base / "list"), "--run", str(base / "run"),
                           "--rc", "0", "--label", "L1", "--layer", "C9", "--sets", str(base / "sets"),
                           "--", "cargo", "test", "-p", "a", "m::"]),
                     main(["--verdict", "--list", str(base / "list"), "--run", str(base / "run"),
                           "--rc", "0", "--label", "L2", "--layer", "C9", "--sets", str(base / "sets"),
                           "--", "cargo", "test", "-p", "a", "m::"])]
        expect("a leg run again under its label passes, and another command under that label of the "
               "same layer is refused",
               again == [0, 1, 0] and "  L1 FAIL: another leg of layer C9 ran under this label; a label "
               "names one leg of a layer\n" in said3.getvalue(), (again, said3.getvalue()))

        (base / "failed").write_text(head + "test m::x ... FAILED\ntest result: FAILED. 0 passed; "
                                     "1 failed\n", encoding="utf-8")
        (base / "none").write_text(head, encoding="utf-8")
        said4 = io.StringIO()
        with contextlib.redirect_stdout(said4):
            red = [main(["--verdict", "--list", str(base / listing), "--run", str(base / run),
                         "--rc", rc, "--label", label, "--layer", "C9", "--sets", str(base / "sets"),
                         "--ran", str(base / f"ran.{label}"), "--listed",
                         str(base / f"listed.{label}"), "--", "cargo", "test", "-p", "a", "m::x"])
                   for listing, run, rc, label in (("list", "failed", "101", "L3"),
                                                   ("none", "none", "0", "L4"))]
        counts = [(base / f"{what}.{label}").read_text(encoding="utf-8")
                  for label in ("L3", "L4") for what in ("ran", "listed")]
        expect("a red leg ran none as listed whether its test failed or its filter selected none, "
               "and the listing tells the two apart",
               red == [1, 1] and counts == ["0\n", "1\n", "0\n", "0\n"], (red, counts))
        expect("a red leg prints each failed test's row, its name as the RAN rows write it",
               f"{FAILED}: C9 L3{SEP}a|src/lib.rs|m::x\n" in said4.getvalue()
               and said4.getvalue().count(FAILED) == 1, said4.getvalue())

    print(f"  test-legs selftest: {ok}/{ok + bad} arm(s) pass")
    return 1 if bad else 0


# ---------------------------------------------------------------------------
# main
# ---------------------------------------------------------------------------

def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="test_legs.py", description=(__doc__ or "").splitlines()[0])
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument("--argv-list", action="store_true",
                      help="print, NUL-separated, the command after -- as a leg lists its tests")
    mode.add_argument("--argv-run", action="store_true",
                      help="print, NUL-separated, the command after -- as a leg runs its tests")
    mode.add_argument("--verdict", action="store_true",
                      help="judge a leg's listing and run, and leave its names in --sets")
    mode.add_argument("--close", action="store_true",
                      help="print the rows a layer's legs ran, from --sets")
    mode.add_argument("--selftest", action="store_true")
    p.add_argument("--list", type=pathlib.Path)
    p.add_argument("--run", type=pathlib.Path)
    p.add_argument("--rc", type=int)
    p.add_argument("--label")
    p.add_argument("--layer")
    p.add_argument("--sets", type=pathlib.Path)
    p.add_argument("--ran", type=pathlib.Path,
                   help="with --verdict: write the number of the tests the leg ran as listed here")
    p.add_argument("--listed", type=pathlib.Path,
                   help="with --verdict: write the number of the tests the listing selected here")
    p.add_argument("command", nargs="*", help="after --: the leg's command")
    args = p.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.argv_list or args.argv_run:
        if not args.command:
            print("test-legs: --argv-list and --argv-run take -- ARGV...", file=sys.stderr)
            return 2
        sys.stdout.write("".join(f"{w}\0" for w in leg_argv(args.command, args.argv_list)))
        return 0
    if args.close:
        if not args.layer or args.sets is None:
            print("test-legs: --close takes --layer Y --sets DIR", file=sys.stderr)
            return 2
        # A layer with no guarded leg closes an empty block: a reader of a log that kept only its
        # start and end finds the closing line of every layer that passed.
        sys.stdout.write(ran_lines(args.layer, read_legs(args.sets / args.layer)))
        return 0
    if args.verdict:
        if None in (args.list, args.run, args.rc, args.label, args.layer, args.sets) or not args.command:
            print("test-legs: --verdict takes --list --run --rc --label --layer --sets -- ARGV...",
                  file=sys.stderr)
            return 2
        list_text = args.list.read_text(encoding="utf-8", errors="replace")
        findings, names = judge(list_text, args.run.read_text(encoding="utf-8", errors="replace"),
                                args.rc, args.command)
        if other_leg(args.sets, args.layer, args.label, args.command) is not None:
            findings.insert(0, f"another leg of layer {args.layer} ran under this label; a label names "
                               "one leg of a layer")
        write_leg(leg_file(args.sets, args.layer, args.label, args.command), args.label, names)
        if args.ran is not None:
            args.ran.write_text(f"{0 if findings else len(names)}\n", encoding="utf-8")
        if args.listed is not None:
            args.listed.write_text(f"{selected(list_text, args.command)}\n", encoding="utf-8")
        for line in findings:
            print(f"  {args.label} FAIL: {line}")
        for name in failures(list_text, args.run.read_text(encoding="utf-8", errors="replace"), args.command):
            print(f"{FAILED}: {args.layer} {row_key(args.label, name)}")
        if not findings:
            print(f"  {args.label}: {len(names)} test(s) listed, run and passed")
        return 1 if findings else 0
    return 2


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
