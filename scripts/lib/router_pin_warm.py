#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a move of the router pin lands after main saved its router.

## Why

The Windows runs of zenoh-pico's own programs take the router (`zenohd`) at the pin
(`ZENOHD_VERSION` in scripts/build-zenohd.sh) from a cache an earlier run of main's head saved
(.github/actions/pinned-zenohd, by which `windows-router` of the Platform workflow makes the C ABI
job's too). A landing that moves the pin moves the cache key with it, so every run after it builds
the router from source, those programs inside their own deadline, until one run of main saves the
new key: on a push run of 2026-12-08 the build took 307 s of the 28 minutes the programs had, and a
run whose deadline cannot hold the build reports nothing.

## The order: declare, then move

A pin moves in two landings. The first declares the release it will move to (`NEXT` below) and
records that release's toolchain (`upstream_release_distance.py --fetch`, which reads `NEXT`).
Each run of those programs on main's head that saves (`save` of
.github/actions/pico-upstream-programs) then builds the declared router beside the pinned one when
no run has saved it yet, and saves it under the key the moved pin will read. The second landing moves `ZENOHD_VERSION` to the declared release and clears `NEXT` in the same
commit. Pre-push gate 0w holds the second landing back until main's tree declared the release it
moves to and the cache of main holds that release's router: `--landing <base>..<tip>`, read from
git at both ends and, only when the pin moves, from the repository's cache list. A list that
cannot be read is a refusal, not a pass.

## Modes

  router_pin_warm.py --next              # the declared release, or an empty line
  router_pin_warm.py --check             # the declaration and the two actions agree with this module
  router_pin_warm.py --landing A..B      # pre-push gate 0w, on the range main moves by
  router_pin_warm.py --selftest
"""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys
from collections.abc import Callable

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

#: The release the router pin is declared to move to; empty when no move is declared. The landing
#: that moves the pin to it clears it.
NEXT = ""

SCRIPT = "scripts/build-zenohd.sh"
SELF = "scripts/lib/router_pin_warm.py"
SNAPSHOT = "scripts/lib/upstream_releases.json"
#: The action that takes the pinned router and saves it, and the one that also builds the declared one.
ROUTER_ACTION = ".github/actions/pinned-zenohd/action.yml"
PROGRAMS_ACTION = ".github/actions/pico-upstream-programs/action.yml"
ZENOH_REPO = "eclipse-zenoh/zenoh"
#: The runner the actions' callers run on (`runs-on: windows-*`), as `runner.os` and
#: `runner.arch` spell it in the key.
RUNNER_OS, RUNNER_ARCH = "Windows", "X64"
#: The cache key each action writes, as it writes it: the pinned router's and the declared one's.
ACTION_KEYS = {
    ROUTER_ACTION: "pico-upstream-zenohd-${{ env.ZENOHD_VERSION }}-${{ env.ZENOHD_CHANNEL }}"
                   "-${{ runner.os }}-${{ runner.arch }}",
    PROGRAMS_ACTION: "pico-upstream-zenohd-${{ env.ZENOHD_NEXT_VERSION }}-${{ env.ZENOHD_NEXT_CHANNEL }}"
                     "-${{ runner.os }}-${{ runner.arch }}",
}
VERSION = re.compile(r"\d+(?:\.\d+)+")
PIN_RE = re.compile(r'^\s*ZENOHD_VERSION="\$\{ZENOHD_VERSION:-([^}"]+)\}"', re.M)
NEXT_RE = re.compile(r'^NEXT = "([^"]*)"$', re.M)
ORIGIN = re.compile(r"github\.com[:/]([\w.-]+/[\w.-]+?)(?:\.git)?/?$")

#: `(rev, path) -> text`, or `None` when `path` is not in `rev`.
Read = Callable[[str, str], "str | None"]
#: `key -> keys` of the caches of main whose key begins with `key`; raises on a failed read.
Caches = Callable[[str], list[str]]


class Unread(RuntimeError):
    """A fact the verdict needs that could not be read."""


def key(version: str, channel: str) -> str:
    return f"pico-upstream-zenohd-{version}-{channel}-{RUNNER_OS}-{RUNNER_ARCH}"


def pin_of(script: str | None) -> str | None:
    found = PIN_RE.findall(script or "")
    return found[0] if len(found) == 1 else None


def next_of(text: str | None) -> str:
    """The declaration in a text of this module; a tree without the module declares nothing."""
    if text is None:
        return ""
    found = NEXT_RE.findall(text)
    if len(found) != 1:
        raise Unread(f"{SELF} holds {len(found)} `NEXT = \"...\"` line(s), and one is read")
    return found[0]


def channel_of(snapshot: str | None, version: str) -> str:
    """The toolchain the record holds for zenoh at `version` (`--toolchain <repo>@<ref>`)."""
    import upstream_release_distance as urd

    if snapshot is None:
        raise Unread(f"{SNAPSHOT} is not in the tree")
    try:
        return urd.recorded_toolchain(urd.parse_snapshot(snapshot), f"{ZENOH_REPO}@{version}")
    except urd.Unmeasurable as exc:
        raise Unread(str(exc)) from None


def declaration(nxt: str, pin: str | None, actions: dict[str, str | None],
                snapshot: str | None) -> list[str]:
    """What `--check` refuses in a tree whose declaration is `nxt`; `actions` is the text of each
    action of `ACTION_KEYS`, None for one the tree lacks."""
    bad: list[str] = []
    if pin is None:
        bad.append(f"{SCRIPT} holds no one `ZENOHD_VERSION` default")
    if nxt and not VERSION.fullmatch(nxt):
        bad.append(f"NEXT is {nxt!r}, which is no release")
    elif nxt and nxt == pin:
        bad.append(f"NEXT is {nxt}, the pin itself: the landing that moved the pin clears it")
    elif nxt:
        try:
            channel_of(snapshot, nxt)
        except Unread as exc:
            bad.append(f"NEXT is {nxt}, and the record holds no toolchain for it ({exc}); "
                       f"run `upstream_release_distance.py --fetch`")
    for path, want in ACTION_KEYS.items():
        action = actions.get(path)
        if action is None:
            bad.append(f"{path} is not in the tree")
            continue
        if f"key: {want}" not in action:
            bad.append(f"{path} saves no cache under {want}, which is the key this gate asks for")
        if path == PROGRAMS_ACTION and "scripts/lib/router_pin_warm.py --next" not in action:
            bad.append(f"{path} does not read the declared release (`router_pin_warm.py --next`)")
    return bad


def landing(base: str, tip: str, read: Read, caches: Caches) -> tuple[list[str], str]:
    """`(refusals, what was read)` of the landing that moves main from `base` to `tip`."""
    was, now = pin_of(read(base, SCRIPT)), pin_of(read(tip, SCRIPT))
    if was is None or now is None:
        side = base if was is None else tip
        return [f"{SCRIPT} at {side} holds no one `ZENOHD_VERSION` default"], ""
    if was == now:
        return [], f"the router pin stays at {now}"
    try:
        declared = next_of(read(base, SELF))
    except Unread as exc:
        return [f"at {base}: {exc}"], ""
    if declared != now:
        named = f"declares {declared}" if declared else "declares no move"
        return [f"the landing moves the router pin {was} -> {now}, and main {named}: a pin "
                f"moves after a landing that declares it (`NEXT` in {SELF})"], ""
    try:
        want = key(now, channel_of(read(tip, SNAPSHOT), now))
    except Unread as exc:
        return [f"at {tip}: {exc}"], ""
    try:
        found = caches(want)
    except Unread as exc:
        return [f"the caches of main cannot be read, so whether {want} is saved is not known: "
                f"{exc}"], ""
    if want not in found:
        return [f"the landing moves the router pin {was} -> {now}, and the cache of main holds no "
                f"{want}: a run of main's head saves it once {now} is declared"], ""
    return [], f"the router pin moves {was} -> {now}, and main holds {want}"


def git_read(rev: str, path: str) -> str | None:
    got = subprocess.run(["git", "show", f"{rev}:{path}"], cwd=ROOT, capture_output=True, text=True)
    return got.stdout if got.returncode == 0 else None


def repo() -> str:
    got = subprocess.run(["git", "remote", "get-url", "origin"], cwd=ROOT, capture_output=True,
                         text=True)
    m = ORIGIN.search(got.stdout.strip()) if got.returncode == 0 else None
    if m is None:
        raise Unread(f"origin is {got.stdout.strip() or 'not set'}, which names no GitHub repository")
    return m.group(1)


def gh_caches(want: str) -> list[str]:
    got = subprocess.run(
        ["gh", "api", f"repos/{repo()}/actions/caches?key={want}&ref=refs/heads/main&per_page=100"],
        cwd=ROOT, capture_output=True, text=True,
    )
    if got.returncode != 0:
        raise Unread((got.stderr.strip() or f"gh exited {got.returncode}")[:300])
    try:
        return [entry["key"] for entry in json.loads(got.stdout)["actions_caches"]]
    except (ValueError, KeyError, TypeError) as exc:
        raise Unread(f"gh answered no cache list: {exc}") from None


def check() -> int:
    def here(path: str) -> str | None:
        try:
            return (ROOT / path).read_text(encoding="utf-8")
        except OSError:
            return None

    bad = declaration(NEXT, pin_of(here(SCRIPT)), {path: here(path) for path in ACTION_KEYS},
                      here(SNAPSHOT))
    if bad:
        print("router-pin-warm: FAIL")
        for line in bad:
            print(f"    {line}")
        return 1
    print(f"router-pin-warm: ok -- pin {pin_of(here(SCRIPT))}, "
          f"{'move to ' + NEXT + ' declared' if NEXT else 'no move declared'}; "
          f"the actions save under the two keys this gate reads")
    return 0


def judge(spec: str) -> int:
    base, sep, tip = spec.partition("..")
    if not sep or not base or not tip:
        print(f"router-pin-warm --landing: {spec!r} is no <base>..<tip>", file=sys.stderr)
        return 2
    bad, said = landing(base, tip, git_read, gh_caches)
    if bad:
        print("router-pin-warm: FAIL")
        for line in bad:
            print(f"    {line}")
        return 1
    print(f"router-pin-warm: ok -- {said}")
    return 0


def selftest() -> int:
    script = 'ZENOHD_VERSION="${ZENOHD_VERSION:-%s}"\n'
    snap_text: dict[str, str] = {}

    def snapshot(pinned: tuple[str, str], declared: tuple[str, str] | None = None) -> str:
        import upstream_release_distance as urd

        body: dict = {"releases": {ZENOH_REPO: []},
                      "toolchains": {f"{ZENOH_REPO}@{pinned[0]}": pinned[1]}}
        if declared:
            body[urd.DECLARED] = {ZENOH_REPO: {"ref": declared[0], "toolchain": declared[1]}}
        return urd.render_snapshot(body, "2026-12-09T00:00:00Z")

    # The record as each landing leaves it: the pin, a declared move, and the moved pin.
    snap_text["pin"] = snapshot(("1.0.0", "1.90.0"))
    snap_text["declare"] = snapshot(("1.0.0", "1.90.0"), ("1.1.0", "1.91.0"))
    snap_text["moved"] = snapshot(("1.1.0", "1.91.0"))
    actions: dict[str, str | None] = {path: f"        key: {k}\n" for path, k in ACTION_KEYS.items()}
    reads_next = "        next=\"$(python scripts/lib/router_pin_warm.py --next)\"\n"
    actions[PROGRAMS_ACTION] = f"{actions[PROGRAMS_ACTION]}{reads_next}"
    saved = key("1.1.0", "1.91.0")

    def tree(pin: str, nxt: str | None, snap: str) -> dict[str, str]:
        files = {SCRIPT: script % pin, SNAPSHOT: snap_text[snap]}
        if nxt is not None:
            files[SELF] = f'NEXT = "{nxt}"\n'
        return files

    calls: list[str] = []

    def run(base: dict, tip: dict, listed: list[str] | None) -> list[str]:
        trees = {"A": base, "B": tip}

        def caches(want: str) -> list[str]:
            calls.append(want)
            if listed is None:
                raise Unread("HTTP 502")
            return listed

        return landing("A", "B", lambda rev, path: trees[rev].get(path), caches)[0]

    fails = 0
    cases = 0
    for label, base, tip, listed, needle, asks in (
        ("a landing that keeps the pin", tree("1.0.0", "", "pin"), tree("1.0.0", "", "pin"),
         None, None, False),
        ("a declared move whose router main saved", tree("1.0.0", "1.1.0", "declare"),
         tree("1.1.0", "", "moved"), [saved], None, True),
        ("a move main never declared", tree("1.0.0", "", "pin"), tree("1.1.0", "", "moved"),
         [saved], "declares no move", False),
        ("a move from a tree before this module", tree("1.0.0", None, "pin"),
         tree("1.1.0", "", "moved"), [saved], "declares no move", False),
        ("a move to another release than declared", tree("1.0.0", "1.2.0", "declare"),
         tree("1.1.0", "", "moved"), [saved], "declares 1.2.0", False),
        ("a declared move main has not saved", tree("1.0.0", "1.1.0", "declare"),
         tree("1.1.0", "", "moved"), [], "holds no " + saved, True),
        ("a key that only begins with the one asked for", tree("1.0.0", "1.1.0", "declare"),
         tree("1.1.0", "", "moved"), [saved + "-old"], "holds no " + saved, True),
        ("a cache list that cannot be read", tree("1.0.0", "1.1.0", "declare"),
         tree("1.1.0", "", "moved"), None, "cannot be read", True),
        ("a move the record holds no toolchain for", tree("1.0.0", "1.1.0", "declare"),
         tree("1.1.0", "", "pin"), [saved], "1.1.0", False),
    ):
        cases += 1
        calls.clear()
        got = run(base, tip, listed)
        ok = (not got) if needle is None else (len(got) == 1 and needle in got[0])
        if not ok or bool(calls) != asks or (asks and calls != [saved]):
            fails += 1
            print(f"  selftest FAIL: {label} gave {got}, asked the caches for {calls}")
    for label, nxt, pin, act, snap, needle in (
        ("no move declared", "", "1.0.0", actions, "pin", None),
        ("a declared move the record answers for", "1.1.0", "1.0.0", actions, "declare", None),
        ("a declaration left after the move", "1.0.0", "1.0.0", actions, "pin", "the pin itself"),
        ("a declaration that is no release", "next", "1.0.0", actions, "pin", "no release"),
        ("a declared move the record lacks", "1.1.0", "1.0.0", actions, "pin", "--fetch"),
        ("a router action that saves under another key", "", "1.0.0",
         {**actions, ROUTER_ACTION: f"key: zenohd-{ACTION_KEYS[ROUTER_ACTION]}"}, "pin",
         ACTION_KEYS[ROUTER_ACTION]),
        ("a programs' action that saves the declared router under the pin's key", "", "1.0.0",
         {**actions, PROGRAMS_ACTION: f"key: {ACTION_KEYS[ROUTER_ACTION]}\n{reads_next}"}, "pin",
         ACTION_KEYS[PROGRAMS_ACTION]),
        ("a programs' action that reads no declaration", "", "1.0.0",
         {**actions, PROGRAMS_ACTION: f"key: {ACTION_KEYS[PROGRAMS_ACTION]}"}, "pin", "--next"),
        ("a tree with no router action", "", "1.0.0", {**actions, ROUTER_ACTION: None}, "pin",
         f"{ROUTER_ACTION} is not in the tree"),
        ("a tree with no programs' action", "", "1.0.0", {**actions, PROGRAMS_ACTION: None}, "pin",
         f"{PROGRAMS_ACTION} is not in the tree"),
    ):
        cases += 1
        got = declaration(nxt, pin, act, snap_text[snap])
        if bool(got) if needle is None else not (len(got) == 1 and needle in got[0]):
            fails += 1
            print(f"  selftest FAIL: {label} gave {got}")
    cases += 1
    if pin_of(script % "1.0.0" + script % "1.1.0") is not None or pin_of(script % "1.0.0") != "1.0.0":
        fails += 1
        print("  selftest FAIL: a script with two pins was read as one, or one pin was not read")
    cases += 1
    try:
        next_of('NEXT = ""\nNEXT = "1.1.0"\n')
        fails += 1
        print("  selftest FAIL: a module with two declarations was read")
    except Unread:
        pass
    cases += 1
    if key("1.1.0", "1.91.0") != "pico-upstream-zenohd-1.1.0-1.91.0-Windows-X64":
        fails += 1
        print(f"  selftest FAIL: the key is {key('1.1.0', '1.91.0')}")
    if fails:
        print(f"router-pin-warm selftest: FAIL ({fails} of {cases})")
        return 1
    print(f"router-pin-warm selftest: {cases}/{cases} case(s) pass")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--next"]:
        print(NEXT)
        return 0
    if argv == ["--check"]:
        return check()
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) == 2 and argv[0] == "--landing":
        return judge(argv[1])
    print("usage: router_pin_warm.py --next | --check | --landing <base>..<tip> | --selftest",
          file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
