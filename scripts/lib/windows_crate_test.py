#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R<landing> (no register item) -- the named tests of one crate, run on a Windows machine bx places
the run on (bx.toml `[commands.windows-crate-test]`).

    windows_crate_test.py --run
    windows_crate_test.py --selftest

A lane that changes a crate's Windows code has its tests compiled on Linux at most; this runs them. A
declared command takes no arguments, so what to run comes in one variable, `WZ_WIN_TEST`, words of
`key=value` apart by spaces:

    crate      the crate: a member of this workspace with a library whose tests cargo builds
    tests      the names of the tests, apart by commas, each a filter as `cargo test` takes one: a test's
               name, a module's, or a part of either
    target     optional, one integration test target of the crate, by its name (`[[test]]`): its tests are
               run and not the library's
    features   optional, the crate's features to turn on, apart by commas
    defaults   optional, `off`: the crate's default features are not
    output     optional, `shown`: what a test that passes prints is shown (`--nocapture`)

    WZ_WIN_TEST="crate=wz-runtime-posix features=host-multicast,interface-by-address tests=interfaces" \\
        bx --command windows-crate-test
    WZ_WIN_TEST="crate=wz-host-sync tests=a_pause_is_as_long_as_it_asks output=shown" \\
        bx --command windows-crate-test
    WZ_WIN_TEST="crate=wz-host-net target=wz_host_net_system tests=files::" bx --command windows-crate-test

It is no command line: a key it does not know, one said twice, a name that is not one, a crate that is no
such member and a target or a feature the crate does not have are each refused before anything is built,
and the command is made here (`test_command`): `cargo test --locked -p CRATE --lib` with the features
asked, or `--test TARGET` in the place of `--lib`. An integration test is run only where it is named, one
target a run, since it may need what a machine of the fleet does not have (a router, a certificate).

The crate's tests are built once and each name is run by itself, so a name that matches nothing fails the
run whatever the others match: a filter no test answers to ends cargo with 0. An ignored test is not one
that ran. Every name is run whatever the ones before it did, and a verdict line is printed for each.

What the machine lacks fails the build in the compiler's own words: it has the pinned Rust toolchain and
the MSVC toolset, and no CMake, so a crate over one that builds C with CMake is not for this command.
Exit: 0 when each name ran a test and every test run passed; 1 when not, or when the crate does not
build; 2 on a refusal.
"""

from __future__ import annotations

import argparse
import contextlib
import io
import json
import os
import pathlib
import re
import shlex
import subprocess
import sys
from collections.abc import Callable, Mapping
from dataclasses import dataclass

ROOT = pathlib.Path(__file__).resolve().parents[2]
#: The variable the caller says what to run in; bx.toml's `[env] pass` hands it to the machine.
ASKED = "WZ_WIN_TEST"
#: The keys of it, and the one word each of the last two takes.
KEYS = ("crate", "target", "tests", "features", "defaults", "output")
WORDS = {"defaults": "off", "output": "shown"}
#: A crate's or a feature's name, which is never read as an option of cargo's.
NAME_RE = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_-]*")
#: A test's path or a part of one, which is never read as an option of the test program's.
TEST_RE = re.compile(r"(?:::)?[A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*(?:::)?")
#: What a test program says once it has run: the tests that ran are those that passed and those that failed.
RESULT_RE = re.compile(rb"^test result: \w+\. (\d+) passed; (\d+) failed;", re.MULTILINE)


class Refusal(Exception):
    """The run cannot be made as asked."""


@dataclass(frozen=True)
class Asked:
    crate: str
    tests: tuple[str, ...]
    features: tuple[str, ...] = ()
    defaults: bool = True
    shown: bool = False
    target: str | None = None


def names(key: str, said: str, shape: re.Pattern[str]) -> tuple[str, ...]:
    """The names `said` lists, each of `shape` and said once."""
    listed = tuple(said.split(","))
    wrong = [name for name in listed if shape.fullmatch(name) is None]
    if wrong:
        raise Refusal(f"{ASKED}: {key}={said}: {wrong[0]!r} is no name")
    if len(set(listed)) != len(listed):
        raise Refusal(f"{ASKED}: {key}={said} says a name twice")
    return listed


def asked_of(said: str) -> Asked:
    """What `WZ_WIN_TEST`, which says `said`, asks."""
    given: dict[str, str] = {}
    for word in said.split():
        key, is_one, value = word.partition("=")
        if not is_one or key not in KEYS:
            raise Refusal(f"{ASKED} takes {', '.join(f'{key}=' for key in KEYS)}, not {word!r}")
        if key in given:
            raise Refusal(f"{ASKED} says {key} twice")
        given[key] = value
    for key in ("crate", "tests"):
        if key not in given:
            raise Refusal(f"{ASKED} says no {key}: it is to say the crate and the tests of it to run "
                          "(crate=NAME tests=NAME,NAME)")
    for key, word in WORDS.items():
        if given.get(key, word) != word:
            raise Refusal(f"{ASKED}: {key} is {word} or is not said, not {given[key]!r}")
    one: dict[str, str] = {}
    for key in ("crate", "target"):
        if key in given:
            listed = names(key, given[key], NAME_RE)
            if len(listed) != 1:
                raise Refusal(f"{ASKED}: {key}={given[key]} names {len(listed)} {key}s, and a run is of one")
            one[key] = listed[0]
    return Asked(one["crate"], names("tests", given["tests"], TEST_RE),
                 names("features", given["features"], NAME_RE) if "features" in given else (),
                 "defaults" not in given, "output" in given, one.get("target"))


def held(asked: Asked, metadata: Mapping) -> Asked:
    """`asked`, whose crate is one of the workspace `cargo metadata --no-deps` told of (`metadata`), with the
    integration test target asked, or where none is a library whose tests cargo builds, and each feature
    asked."""
    crate = next((package for package in metadata["packages"] if package["name"] == asked.crate), None)
    if crate is None:
        raise Refusal(f"{ASKED}: {asked.crate} is no crate of this workspace")
    other = ("bin", "example", "test", "bench", "custom-build")
    if asked.target is not None:
        if not any(target["kind"] == ["test"] and target["name"] == asked.target for target in crate["targets"]):
            raise Refusal(f"{ASKED}: {asked.crate} has no test target {asked.target}")
    elif not any(target["test"] and not set(target["kind"]) & set(other) for target in crate["targets"]):
        raise Refusal(f"{ASKED}: {asked.crate} has no library whose tests cargo builds")
    lacks = [feature for feature in asked.features if feature not in crate["features"]]
    if lacks:
        raise Refusal(f"{ASKED}: {asked.crate} has no feature {', '.join(lacks)}")
    return asked


def test_command(asked: Asked, name: str | None) -> list[str]:
    """The command that builds the crate's tests, or with a `name` runs those it names."""
    return ["cargo", "test", "--locked", "-p", asked.crate,
            *([] if asked.defaults else ["--no-default-features"]),
            *(["--features", ",".join(asked.features)] if asked.features else []),
            *(["--lib"] if asked.target is None else ["--test", asked.target]),
            *(["--no-run"] if name is None else ["--", name, *(["--nocapture"] if asked.shown else [])])]


def verdict(status: int, said: bytes) -> tuple[bool, str]:
    """Whether a run of a name that ended with `status` and printed `said` passed, and why."""
    results = RESULT_RE.findall(said)
    if not results:
        return False, f"its test program said no result (exit status {status})"
    # The program's own line is its last: a test's output may hold another's.
    passed, failed = map(int, results[-1])
    if passed + failed == 0:
        return False, "no test of that name ran"
    if status != 0 or failed:
        return False, f"{failed} of {passed + failed} failed (exit status {status})"
    return True, f"{passed} passed"


def run(env: Mapping[str, str], host: str, read: Callable[[list[str]], str],
        play: Callable[[list[str]], tuple[int, bytes]]) -> int:
    """`--run` on a `host` (`sys.platform`): `read` is what a command prints, `play` runs one whose output
    is shown as it comes and gives its status with it."""
    asked = asked_of(env.get(ASKED, ""))
    if host != "win32":
        raise Refusal("the run is of a crate's tests on Windows: a Windows host makes it")
    held(asked, json.loads(read(["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"])))
    status, _ = play(test_command(asked, None))
    if status != 0:
        print(f"windows-crate-test: FAIL: the tests of {asked.crate} did not build", flush=True)
        return 1
    passed = True
    for name in asked.tests:
        good, why = verdict(*play(test_command(asked, name)))
        passed = passed and good
        print(f"windows-crate-test: {'PASS' if good else 'FAIL'}: {asked.crate} {name}: {why}", flush=True)
    return 0 if passed else 1


def read_command(argv: list[str]) -> str:
    done = subprocess.run(argv, cwd=ROOT, stdout=subprocess.PIPE, encoding="utf-8")
    if done.returncode != 0:
        raise Refusal(f"{shlex.join(argv)} ended with {done.returncode}")
    return done.stdout


def play_command(argv: list[str]) -> tuple[int, bytes]:
    """`argv` run with its standard output shown as it comes, byte for byte: a test's output is its own,
    whatever the code page of the host's console."""
    print(f"windows-crate-test: {shlex.join(argv)}", flush=True)
    said = bytearray()
    with subprocess.Popen(argv, cwd=ROOT, stdout=subprocess.PIPE) as process:
        for line in process.stdout:
            said += line
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
    return process.returncode, bytes(said)


def selftest() -> int:
    bad: list[str] = []
    count = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal count
        count += 1
        if not cond:
            bad.append(name)
            print(f"  windows_crate_test selftest FAIL: {name} {detail}", file=sys.stderr)

    def refused(call: Callable[[], object], because: str) -> bool:
        try:
            call()
        except Refusal as err:
            return because in str(err)
        return False

    every = "crate=wz-a features=b-c,d tests=m::t,::u:: defaults=off output=shown"
    expect("what is asked is read whole, and what may be left out is left as cargo has it",
           asked_of(every) == Asked("wz-a", ("m::t", "::u::"), ("b-c", "d"), False, True)
           and asked_of("tests=t crate=wz-a") == Asked("wz-a", ("t",))
           and asked_of("crate=wz-a target=wz_a_system tests=t") == Asked("wz-a", ("t",), target="wz_a_system"))
    for said, because in (
            ("", "says no crate"), ("crate=wz-a", "says no tests"), ("tests=t", "says no crate"),
            ("wz-a tests=t", "not 'wz-a'"), ("crate=wz-a tests=t --release", "not '--release'"),
            ("crate=wz-a tests=t bin=x", "not 'bin=x'"), ("crate=wz-a crate=wz-b tests=t", "says crate twice"),
            ("crate=wz-a tests=t target=", "is no name"), ("crate=wz-a tests=t target=--lib", "is no name"),
            ("crate=wz-a tests=t target=a,b", "names 2 targets"),
            ("crate=wz-a,wz-b tests=t", "names 2 crates"), ("crate=--workspace tests=t", "is no name"),
            ("crate=wz-a tests=", "is no name"), ("crate=wz-a tests=t,", "is no name"),
            ("crate=wz-a tests=--ignored", "is no name"), ("crate=wz-a tests=t,t", "says a name twice"),
            ("crate=wz-a tests=t&calc", "is no name"), ("crate=wz-a tests=t features=", "is no name"),
            ("crate=wz-a tests=t features=--release", "is no name"),
            ("crate=wz-a tests=t features=dep:x", "is no name"), ("crate=wz-a tests=t defaults=on", "defaults is off"),
            ("crate=wz-a tests=t output=all", "output is shown")):
        expect(f"refused: {said!r}", refused(lambda said=said: asked_of(said), because))

    def package(name: str, kind: str, tested: bool = True) -> dict:
        return {"name": name, "features": {"default": [], "d": [], "b-c": ["d"]},
                "targets": [{"name": name.replace("-", "_"), "kind": [kind], "test": tested},
                            {"name": "system", "kind": ["test"], "test": True}]}

    workspace = {"packages": [package("wz-a", "lib"), package("wz-c", "cdylib"), package("wz-bin", "bin"),
                              package("wz-untested", "lib", False)]}
    expect("a crate of the workspace is taken with the features it has, whatever its library is linked as",
           held(asked_of(every), workspace) == asked_of(every)
           and held(Asked("wz-c", ("t",)), workspace).crate == "wz-c")
    expect("a test target of the crate is taken, whether or not its library has tests",
           all(held(asked, workspace) == asked for asked in (Asked(crate, ("t",), target="system")
                                                             for crate in ("wz-a", "wz-untested"))))
    for asked, because in ((Asked("wz-b", ("t",)), "no crate of this workspace"),
                           (Asked("wz-bin", ("t",)), "no library"),
                           (Asked("wz-untested", ("t",)), "no library"),
                           (Asked("wz-a", ("t",), target="other"), "no test target other"),
                           (Asked("wz-a", ("t",), target="wz_a"), "no test target wz_a"),
                           (Asked("wz-a", ("t",), ("d", "e")), "wz-a has no feature e")):
        expect(f"refused: {asked}", refused(lambda asked=asked: held(asked, workspace), because))

    plain = Asked("wz-a", ("t",))
    expect("the command is the library's tests of the one crate, in the form asked",
           test_command(asked_of(every), "m::t")
           == ["cargo", "test", "--locked", "-p", "wz-a", "--no-default-features", "--features", "b-c,d", "--lib",
               "--", "m::t", "--nocapture"]
           and test_command(plain, "t") == ["cargo", "test", "--locked", "-p", "wz-a", "--lib", "--", "t"]
           and test_command(plain, None) == ["cargo", "test", "--locked", "-p", "wz-a", "--lib", "--no-run"])
    system = Asked("wz-a", ("t",), ("d",), target="system")
    expect("a target asked is run in the library's place, in the form asked",
           test_command(system, "t") == ["cargo", "test", "--locked", "-p", "wz-a", "--features", "d", "--test",
                                         "system", "--", "t"]
           and test_command(system, None) == ["cargo", "test", "--locked", "-p", "wz-a", "--features", "d", "--test",
                                              "system", "--no-run"])

    def result(passed: int, failed: int, ignored: int = 0) -> bytes:
        word = b"FAILED" if failed else b"ok"
        return b"\ntest result: %s. %d passed; %d failed; %d ignored; 0 measured\r\n" % (word, passed, failed, ignored)

    for name, status, said, good, why in (
            ("tests that ran and passed pass", 0, result(2, 0), True, "2 passed"),
            ("a name that ran no test fails, though cargo ends with 0", 0, result(0, 0), False, "no test of that name"),
            ("an ignored test did not run", 0, result(0, 0, 1), False, "no test of that name"),
            ("a failed test fails", 101, result(1, 1), False, "1 of 2 failed"),
            ("a program that ended badly after its result fails", 3, result(2, 0), False, "exit status 3"),
            ("a program that ended before its result fails", 0, b"running 1 test\n", False, "said no result"),
            ("the last result is the program's own", 0, result(1, 0) + result(0, 0), False, "no test of that name")):
        passed, because = verdict(status, said)
        expect(name, passed is good and why in because, because)

    played: list[list[str]] = []
    said_of_it = io.StringIO()

    def player(answers: dict[str, tuple[int, bytes]]) -> Callable[[list[str]], tuple[int, bytes]]:
        def play(argv: list[str]) -> tuple[int, bytes]:
            played.append(argv)
            return answers[argv[argv.index("--") + 1] if "--" in argv else "build"]
        return play

    def ran(said: str, host: str = "win32", **answers: tuple[int, bytes]) -> int:
        played.clear()
        said_of_it.seek(0)
        said_of_it.truncate()
        with contextlib.redirect_stdout(said_of_it):
            return run({ASKED: said}, host, lambda _: json.dumps(workspace), player({"build": (0, b""), **answers}))

    two = "crate=wz-a tests=t,u"
    expect("each name is run by itself over one build, and all that pass pass",
           ran(two, t=(0, result(1, 0)), u=(0, result(3, 0))) == 0
           and played == [test_command(asked_of(two), name) for name in (None, "t", "u")])
    expect("a name that ran nothing fails the run, and the one after it is still run",
           ran(two, t=(0, result(0, 0)), u=(0, result(3, 0))) == 1 and len(played) == 3
           and said_of_it.getvalue() == "windows-crate-test: FAIL: wz-a t: no test of that name ran\n"
                                        "windows-crate-test: PASS: wz-a u: 3 passed\n")
    expect("tests that do not build fail the run with none run", ran(two, build=(101, b"")) == 1 and len(played) == 1)
    expect("a run on another host, or of a crate there is not, is refused before it builds",
           refused(lambda: ran(two, host="linux"), "a Windows host") and played == []
           and refused(lambda: ran("crate=wz-b tests=t"), "no crate") and played == []
           and refused(lambda: run({}, "win32", lambda _: "", player({})), "says no crate"))

    shown = re.findall(rf'^    {ASKED}="([^"]*)"', __doc__, re.MULTILINE)
    expect("what the manual shows is what the run takes",
           len(shown) == 3 and all(asked_of(said).tests for said in shown), shown)

    declared = (ROOT / "bx.toml").read_text(encoding="utf-8")
    script = pathlib.Path(__file__).name
    command = re.search(r"^\[commands\.windows-crate-test\]\n((?:(?!\[).*\n)*)", declared, re.MULTILINE)
    expect("bx.toml declares the run for Windows, and passes what it is asked by",
           command is not None and 'platform = "windows"\n' in command.group(1)
           and f'run = "python -I scripts/lib/{script} --run"\n' in command.group(1)
           and any(f'"{ASKED}"' in line for line in declared.splitlines() if line.startswith("pass = [")))
    for tool in ("python", "rust"):
        table = re.search(rf"^\[platform\.windows\.tools\.{tool}\]\n((?:(?!\[).*\n)*)", declared, re.MULTILINE)
        expect(f"bx.toml has the machine given {tool} for the run",
               table is not None
               and re.search(rf'^needed_by = \[.*"{re.escape(script)}".*\]$', table.group(1), re.MULTILINE) is not None)

    print(f"  windows_crate_test selftest: {count - len(bad)}/{count} arm(s) pass")
    return 1 if bad else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    how = parser.add_mutually_exclusive_group(required=True)
    how.add_argument("--run", action="store_true")
    how.add_argument("--selftest", action="store_true")
    if parser.parse_args().selftest:
        return selftest()
    try:
        return run(os.environ, sys.platform, read_command, play_command)
    except Refusal as err:
        print(f"windows-crate-test: refused: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
