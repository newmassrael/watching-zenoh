#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R5003 (no register item) -- the scenes the profile of a release of the C library is recorded from,
and the recording (docs/design/release-profile.md section 4 and 6).

    profile_scenes.py --check
    profile_scenes.py --selftest

`deploy/profiles/scenes.toml` lists the scenes and `scripts/host-bench/profile_scene.c` runs one.
`--check` holds the list to the program and apart from the measured cells: a gain is read over the
cells, so a record made of them would be read by the runs it was made from. The performance tables
(`deploy/pico_perf_ceiling*.json`) name the size of the payload in each row, and a scene that carries a
payload is refused where its size is one of them, whatever its operation and transport. The cells of an
operation that carries none (a declaration, a token, an open) are of one pair of nodes, and such a scene
is refused at one peer.

`record` runs every scene against an instrumented library, one after another, and merges the counts each
process of a scene wrote. A scene that fails, or whose two processes did not both write their counts, ends
the recording: a record is of every scene of its list or is none. `capi_library_build.py
--record-profile` builds the library and calls it.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
from collections.abc import Callable, Iterable, Mapping
from dataclasses import dataclass, fields

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from decl_toml import read_decl_toml  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCENES = ROOT / "deploy" / "profiles" / "scenes.toml"
BENCH = ROOT / "scripts" / "host-bench"
PROGRAM = BENCH / "profile_scene.c"
#: The performance tables, each of which names its cells by row.
CEILINGS = "pico_perf_ceiling*.json"
TRANSPORTS = ("tcp", "multicast")
#: The operations whose scenes carry no payload.
UNSIZED = ("declare", "token", "open")
#: What the program takes at most (its SIZE_MOST and PEERS_MOST, held by `program_findings`).
SIZE_MOST = 65536
PEERS_MOST = 8
#: The bound of one scene, past the program's own.
SCENE_S = 600
#: The processes of one scene, each of which writes its own counts: the hub and the peers.
PROCESSES = 2


class Refusal(Exception):
    """The list is not one, or a scene did not run."""


@dataclass(frozen=True)
class Scene:
    name: str
    operation: str
    transport: str
    size: int
    peers: int
    count: int

    def words(self) -> list[str]:
        """What the program is given of the scene; an operation without a payload is told one byte."""
        return [self.operation, self.transport, str(self.size or 1), str(self.peers), str(self.count)]


def read_scenes(text: str) -> list[Scene]:
    """The scenes of the list `text`; refused where a row has not the fields of one."""
    try:
        rows = read_decl_toml(text)
    except ValueError as err:
        raise Refusal(f"the list of scenes is no TOML: {err}") from err
    if set(rows) != {"scene"}:
        raise Refusal(f"the list of scenes holds [[scene]] and nothing else, not {', '.join(sorted(rows)) or 'nothing'}")
    kinds = {field.name: str if field.type == "str" else int for field in fields(Scene)}
    out = []
    for at, row in enumerate(rows["scene"], 1):
        if set(row) != set(kinds) or any(type(row[name]) is not kind for name, kind in kinds.items()):
            raise Refusal(f"scene {row.get('name', at)} is not {', '.join(kinds)}, the numbers whole")
        out.append(Scene(**row))
    return out


def program_operations(source: str) -> tuple[str, ...]:
    """The operations the program `source` knows, off its own table."""
    table = re.search(r"OPERATIONS\[\] = \{(.*?)\};", source, re.S)
    if table is None:
        raise Refusal("the program holds no table of its operations")
    return tuple(re.findall(r'"([a-z-]+)"', table.group(1)))


def measured_sizes(ceilings: Mapping[str, str]) -> set[int]:
    """The payload sizes of the measured cells: every number between two slashes of a row's name."""
    sizes: set[int] = set()
    for name, text in ceilings.items():
        rows = json.loads(text).get("rows")
        if not rows:
            raise Refusal(f"{name} names no row, so no measured cell can be held apart from the scenes")
        sizes.update(int(part) for row in rows for part in row.split("/")[1:-1] if part.isdigit())
    if not sizes:
        raise Refusal("the performance tables name no size, so no measured cell can be held apart from the scenes")
    return sizes


def findings(scenes: Iterable[Scene], operations: Iterable[str], sizes: Iterable[int]) -> list[str]:
    """What of the list the program cannot run, or a measured cell holds already."""
    scenes, operations, sizes = list(scenes), tuple(operations), set(sizes)
    out = []
    names = [scene.name for scene in scenes]
    out += [f"{name} names two scenes" for name in sorted({n for n in names if names.count(n) > 1})]
    out += [f"no scene does {operation}, so what it runs is compiled as code no program calls"
            for operation in operations if operation not in {scene.operation for scene in scenes}]
    for scene in scenes:
        def say(why: str, name: str = scene.name) -> None:
            out.append(f"{name}: {why}")

        if not re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*", scene.name):
            say("a scene is named by words and hyphens")
        if scene.operation not in operations:
            say(f"the program does no {scene.operation}")
        if scene.transport not in TRANSPORTS:
            say(f"no scene runs over {scene.transport}")
        if scene.count < 1 or not 1 <= scene.peers <= PEERS_MOST:
            say(f"a scene has 1 to {PEERS_MOST} peers and a count")
        if scene.operation in UNSIZED:
            if scene.size != 0:
                say(f"{scene.operation} carries no payload, so its size is 0")
            if scene.peers == 1:
                say(f"{scene.operation} between one pair of nodes is a measured cell: name more peers")
        elif not 1 <= scene.size <= SIZE_MOST:
            say(f"a payload is 1 to {SIZE_MOST} bytes")
        elif scene.size in sizes:
            say(f"{scene.size} bytes is the size of a measured cell: name another")
    return out


def program_findings(source: str) -> list[str]:
    """What of the bounds the list is read by is not the program's."""
    out = []
    for name, value in (("SIZE_MOST", SIZE_MOST), ("PEERS_MOST", PEERS_MOST)):
        if not re.search(rf"^#define {name} {value}$", source, re.M):
            out.append(f"{PROGRAM.name} defines no {name} of {value}")
    return out


def check() -> int:
    source = PROGRAM.read_text("utf-8")
    ceilings = {path.name: path.read_text("utf-8") for path in sorted((ROOT / "deploy").glob(CEILINGS))}
    scenes = read_scenes(SCENES.read_text("utf-8"))
    found = [*program_findings(source), *findings(scenes, program_operations(source), measured_sizes(ceilings))]
    for line in found:
        print(f"  profile-scenes FAIL: {line}", file=sys.stderr)
    if not found:
        print(f"  profile-scenes OK: {len(scenes)} scene(s), none of a measured cell")
    return 1 if found else 0


# ---------------------------------------------------------------------------
# The recording
# ---------------------------------------------------------------------------


def compile_command(library: pathlib.Path, include: pathlib.Path, out: pathlib.Path) -> list[str]:
    """The compile of the program against `library` and the headers `include` of its build."""
    return ["cc", "-std=gnu11", "-O2", "-DZENOH_LINUX", f"-I{include}", f"-I{BENCH}", str(PROGRAM), "-o", str(out),
            str(library), f"-Wl,-rpath,{library.parent}", "-lpthread"]


def said(done: subprocess.CompletedProcess) -> str:
    lines = [line for line in (done.stdout or "").splitlines() if line.strip()]
    return lines[-1].strip() if lines else "it said nothing"


def record(library: pathlib.Path, include: pathlib.Path, scenes: Iterable[Scene], work: pathlib.Path,
           profdata: pathlib.Path, *, runner: Callable[..., subprocess.CompletedProcess] = subprocess.run,
           env: Mapping[str, str] | None = None) -> bytes:
    """The merged counts of `scenes`, run in the empty directory `work` against the instrumented
    `library`, merged by the tool `profdata` (the toolchain's llvm-profdata)."""
    base = dict(os.environ if env is None else env)
    program = work / "profile_scene"

    def run(cmd: list[str], what: str, **more: str) -> None:
        try:
            done = runner(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=SCENE_S,
                          env={**base, **more})
        except subprocess.TimeoutExpired:
            raise Refusal(f"{what} did not end in {SCENE_S} s") from None
        except OSError as err:
            raise Refusal(f"{what} did not start: {err}") from err
        if done.returncode != 0:
            raise Refusal(f"{what} ended with {done.returncode}: {said(done)}")

    run(compile_command(library, include, program), "the compile of the program of the scenes")
    counts: list[str] = []
    for scene in scenes:
        run([str(program), *scene.words()], f"the scene {scene.name}",
            LLVM_PROFILE_FILE=str(work / f"{scene.name}.%p.profraw"))
        wrote = sorted(str(path) for path in work.glob(f"{scene.name}.*.profraw"))
        if len(wrote) != PROCESSES:
            raise Refusal(f"the scene {scene.name} left the counts of {len(wrote)} process(es), not {PROCESSES}: "
                          "the library is not an instrumented one, or a process did not exit by itself")
        counts += wrote
    if not counts:
        raise Refusal("the list holds no scene")
    merged = work / "merged.profdata"
    run([str(profdata), "merge", "-o", str(merged), *counts], "the merge of the scenes' counts")
    return merged.read_bytes()


# ---------------------------------------------------------------------------


def selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  profile-scenes selftest FAIL: {name}", file=sys.stderr)

    def refused(call, *why: str) -> bool:
        try:
            call()
        except Refusal as err:
            return all(part in str(err) for part in why)
        return False

    row = '[[scene]]\nname = "a"\noperation = "put"\ntransport = "tcp"\nsize = 24\npeers = 2\ncount = 10\n'
    put = Scene("a", "put", "tcp", 24, 2, 10)
    declare = Scene("b", "declare", "tcp", 0, 2, 10)
    expect("a scene is read by its fields", read_scenes(row) == [put])
    expect("a list that is no TOML, of another table, or with a row short of a field or of another kind is refused",
           refused(lambda: read_scenes("[["), "no TOML") and refused(lambda: read_scenes("x = 1\n"), "not x")
           and refused(lambda: read_scenes(row.replace("count = 10\n", "")), "scene a is not")
           and refused(lambda: read_scenes(row.replace("24", '"24"')), "scene a is not")
           and refused(lambda: read_scenes(row.replace("24", "true")), "scene a is not"))
    source = 'static const char *const OPERATIONS[] = {"put", "put-window",\n  "declare"};\n'
    expect("the program's operations are read off its own table, and a program without one is refused",
           program_operations(source) == ("put", "put-window", "declare")
           and refused(lambda: program_operations("int main;"), "no table"))
    table = json.dumps({"rows": {"tcp/off/rtt/8/rss_kib": None, "tcp/off/thr/1024/msgs_per_s": None}})
    expect("the measured sizes are those the performance tables name, and a table without any is refused",
           measured_sizes({"t": table}) == {8, 1024}
           and refused(lambda: measured_sizes({"t": '{"rows": {}}'}), "t names no row")
           and refused(lambda: measured_sizes({"t": '{"rows": {"a/b/c": null}}'}), "name no size"))
    operations = ("put", "declare")

    def found(*scenes: Scene) -> list[str]:
        return findings([put, declare, *scenes], operations, {8, 1024})

    expect("a list the program runs, apart from every measured cell, has no finding", found() == [])
    expect("a scene of a measured size is refused by name, whatever its transport and peers",
           [line.split(":")[0] for line in found(Scene("c", "put", "multicast", 1024, 3, 1))] == ["c"])
    expect("a scene without a payload is refused at one peer, and one that names a size is",
           "one pair" in found(Scene("c", "declare", "tcp", 0, 1, 1))[0]
           and "carries no payload" in found(Scene("c", "declare", "tcp", 24, 2, 1))[0])
    expect("an operation the program lacks, one no scene does, another transport, a count, peers or a size out of "
           "its bounds, a name that is none and a name twice are refused",
           "does no get" in found(Scene("c", "get", "tcp", 24, 2, 1))[0]
           and findings([put], operations, {8}) == [
               "no scene does declare, so what it runs is compiled as code no program calls"]
           and "over tls" in found(Scene("c", "put", "tls", 24, 2, 1))[0]
           and len(found(Scene("c", "put", "tcp", 24, 2, 0))) == 1
           and len(found(Scene("c", "put", "tcp", 24, PEERS_MOST + 1, 1))) == 1
           and len(found(Scene("c", "put", "tcp", SIZE_MOST + 1, 2, 1))) == 1
           and len(found(Scene("c", "put", "tcp", 0, 2, 1))) == 1
           and len(found(Scene("c d", "put", "tcp", 24, 2, 1))) == 1
           and found(put) == ["a names two scenes"])
    expect("the bounds the list is read by are the program's",
           program_findings(f"#define SIZE_MOST {SIZE_MOST}\n#define PEERS_MOST {PEERS_MOST}\n") == []
           and len(program_findings(f"#define SIZE_MOST {SIZE_MOST}0\n")) == 2)

    class Runs:
        """The programs a recording runs, by the words each was given: `files` stands for the directory."""

        def __init__(self, wrote: int = PROCESSES, fails: str = "") -> None:
            self.asked: list[list[str]] = []
            self.profiles: list[str] = []
            self.files: dict[str, bytes] = {}
            self.wrote = wrote
            self.fails = fails

        def __call__(self, cmd: list[str], *, env: Mapping[str, str], **_: object) -> subprocess.CompletedProcess:
            self.asked.append(cmd)
            if self.fails and self.fails in cmd:
                return subprocess.CompletedProcess(cmd, 1, "first\nthe reason\n")
            if "LLVM_PROFILE_FILE" in env:
                self.profiles.append(env["LLVM_PROFILE_FILE"])
                for at in range(self.wrote):
                    self.files[pathlib.Path(env["LLVM_PROFILE_FILE"].replace("%p", str(at))).name] = b"counts"
            elif cmd[1:2] == ["merge"]:
                self.files[pathlib.Path(cmd[3]).name] = b"merged"
            return subprocess.CompletedProcess(cmd, 0, "")

    class Work(type(pathlib.Path())):
        """A directory held by the runs and not by the disk."""
        runs: Runs

        def glob(self, pattern: str):  # noqa: ANN202
            shape = re.compile(re.escape(pattern).replace(r"\*", ".*"))
            return [pathlib.Path(self, name) for name in self.runs.files if shape.fullmatch(name)]

        def read_bytes(self) -> bytes:
            return self.runs.files[self.name]

    def recorded(runs: Runs, scenes: list[Scene]) -> bytes:
        Work.runs = runs
        return record(pathlib.Path("/lib/libx.so"), pathlib.Path("/inc"), scenes, Work("/w"),
                      pathlib.Path("/bin/llvm-profdata"), runner=runs, env={})

    runs = Runs()
    expect("a recording compiles the program against the library, runs each scene and merges the counts of both its "
           "processes",
           recorded(runs, [put, declare]) == b"merged"
           and runs.asked[0][0] == "cc" and "/lib/libx.so" in runs.asked[0] and "-I/inc" in runs.asked[0]
           and runs.asked[1] == ["/w/profile_scene", "put", "tcp", "24", "2", "10"]
           and runs.asked[2] == ["/w/profile_scene", "declare", "tcp", "1", "2", "10"]
           and runs.profiles == ["/w/a.%p.profraw", "/w/b.%p.profraw"]
           and runs.asked[3][:4] == ["/bin/llvm-profdata", "merge", "-o", "/w/merged.profdata"]
           and runs.asked[3][4:] == ["/w/a.0.profraw", "/w/a.1.profraw", "/w/b.0.profraw", "/w/b.1.profraw"])
    expect("a scene that failed ends the recording with its last word, and so does a compile or a merge",
           refused(lambda: recorded(Runs(fails="declare"), [put, declare]), "the scene b ended with 1: the reason")
           and refused(lambda: recorded(Runs(fails="cc"), [put]), "the compile")
           and refused(lambda: recorded(Runs(fails="merge"), [put]), "the merge"))
    expect("a scene one of whose processes left no counts ends the recording, and a list of none is no record",
           refused(lambda: recorded(Runs(wrote=1), [put]), "the counts of 1 process(es)")
           and refused(lambda: recorded(Runs(), []), "no scene"))

    def late(cmd: list[str], **_: object) -> subprocess.CompletedProcess:
        raise subprocess.TimeoutExpired(cmd, SCENE_S)

    def absent(cmd: list[str], **_: object) -> subprocess.CompletedProcess:
        raise FileNotFoundError(cmd[0])

    def by(runner: Callable[..., subprocess.CompletedProcess]) -> Callable[[], bytes]:
        return lambda: record(pathlib.Path("/lib/libx.so"), pathlib.Path("/inc"), [put], pathlib.Path("/w"),
                              pathlib.Path("/p"), runner=runner, env={})

    expect("a program that does not end, or does not start, is refused by what it was",
           refused(by(late), "did not end in") and refused(by(absent), "did not start", "cc"))
    total = ok + bad
    print(f"  profile-scenes selftest: {ok}/{total} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="The scenes a release's profile is recorded from (module doc).")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    try:
        return check()
    except (Refusal, OSError, ValueError) as err:
        print(f"  profile-scenes REFUSED: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
