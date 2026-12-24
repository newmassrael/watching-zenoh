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

`--cwd D [--env K=V]... [--inputs I] -- cargo ...`: binds the words the planner leaves to the
machine (`@ROOT@` the checkout the unit runs in, `{host}` its toolchain's host), runs the cargo
command in that directory with those variables added, and prints one line, PASS or FAIL, then on a
failure the build's first error lines and its tail, as `wz_build_evidence` prints a failed build. A
shape whose target has no standard library on this machine is not built and says NO-TARGET.

## The key's soundness, checked on every pass

`--inputs` is the listing of the shape's key S(s, t) (`encode_inputs`: its files and its
submodule gitlinks). With it the build runs with cargo's machine messages
(`--message-format=json-render-diagnostics`), and a build that passed is checked against what it
read: each artifact's dep-info (`.d`, rustc's list of every source it opened, `include!`d and
`include_str!`d, and every environment variable it read), and each build script's
`rerun-if-changed` and `rerun-if-env-changed` lines. A file of the checkout the key does not list,
a file outside the checkout that is neither the target directory, cargo's home (the lock's sources)
nor the toolchain's sysroot (all three in the key by the lock and the toolchain), or a variable that
had a value and that neither cargo sets nor the unit's `--env` gives, is a read the key leaves out:
two trees that differ in it get one key, so a pass could be reused where the build would fail. The
run says UNSOUND, names the reads and exits `UNSOUND`, a red, and the planner keeps no pass. This
is the verifying trace of a constructive-trace build system (Mokhov, Mitchell and Peyton Jones), made
here from what cargo writes; bx RFC 0084 makes the same trace from the run's system calls and will
take its place. A pass whose reads cannot be read (an artifact with no dep-info) says UNAUDITED and
is unmeasured.

    python3 -I scripts/lib/shape_runner.py --cwd D [--env K=V]... [--inputs I] -- cargo ...
    python3 scripts/lib/shape_runner.py --selftest

Exit: 0 the shape compiled (and read nothing its key leaves out); 1 it did not; 2 usage; 3
(`NO_TARGET`) the machine cannot build its target and 5 (`UNAUDITED`) its reads could not be read,
which bx reads as unmeasured (the unit's `unmeasured_status`); 4 (`UNSOUND`) it compiled and read
what its key leaves out.
"""

from __future__ import annotations

import base64
import json
import os
import re
import shlex
import subprocess
import sys
import time
import zlib
from pathlib import Path
from typing import Callable, Iterable, NamedTuple

#: The planner's word for the root of the checkout a unit runs in.
ROOT = "@ROOT@"
#: The planner's word for the host triple of the toolchain where a unit runs.
HOST = "{host}"
#: The exit of a shape whose target this machine's toolchain has no standard library for.
NO_TARGET = 3
#: The exit of a shape that compiled and read what its key does not list.
UNSOUND = 4
#: The exit of a shape that compiled and whose reads could not be read (an artifact with no dep-info).
UNAUDITED = 5
#: What makes cargo write its messages as JSON lines on stdout and its diagnostics, rendered, on stderr.
MESSAGE_FORMAT = "--message-format=json-render-diagnostics"
#: The variables cargo sets for a compile or a build script, beside every CARGO_* one.
CARGO_SET = frozenset({"OUT_DIR", "TARGET", "HOST", "PROFILE", "OPT_LEVEL", "DEBUG", "NUM_JOBS", "RUSTC",
                       "RUSTDOC", "RUSTC_LINKER", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS"})
#: The extensions of an artifact whose dep-info sits beside it under its stem.
ARTIFACT_EXTS = (".rlib", ".rmeta", ".so", ".dylib", ".dll", ".a", ".lib", ".exe", ".wasm")
#: How many reads an UNSOUND run names.
NAMED_READS = 40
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


# -- the key's soundness: what the build read against what the key lists -----------------------------


def encode_inputs(files: Iterable[str], links: Iterable[str]) -> str:
    """One word for a key's listing: its files and its gitlinks, one a line, compressed."""
    text = "".join(f"f\t{p}\n" for p in sorted(set(files))) + "".join(f"l\t{p}\n" for p in sorted(set(links)))
    return base64.urlsafe_b64encode(zlib.compress(text.encode("utf-8"), 9)).decode("ascii")


def decode_inputs(word: str) -> tuple[frozenset[str], tuple[str, ...]]:
    """(the files, the gitlinks) of `encode_inputs`'s word; ValueError for a word it did not make."""
    try:
        text = zlib.decompress(base64.urlsafe_b64decode(word.encode("ascii"))).decode("utf-8")
    except (ValueError, zlib.error) as err:
        raise ValueError(f"--inputs is no listing: {err}") from err
    files: set[str] = set()
    links: list[str] = []
    for line in text.splitlines():
        kind, _, path = line.partition("\t")
        if kind == "f" and path:
            files.add(path)
        elif kind == "l" and path:
            links.append(path)
        else:
            raise ValueError(f"--inputs holds a line it does not know: {line!r}")
    return frozenset(files), tuple(sorted(links))


def with_messages(argv: list[str]) -> list[str] | None:
    """The cargo command with its messages as JSON (`MESSAGE_FORMAT`, before a clippy's own `--`);
    None when it names a message format of its own."""
    if any(w.startswith("--message-format") for w in argv):
        return None
    at = argv.index("--") if "--" in argv else len(argv)
    return argv[:at] + [MESSAGE_FORMAT] + argv[at:]


def depinfo_rules(text: str) -> tuple[list[str], dict[str, str | None]]:
    """(the dependencies, {variable: value or None when it was unset}) of a dep-info file: every path
    after a rule's colon (a space in a path is escaped), and its `# env-dep:` lines."""
    deps: list[str] = []
    env: dict[str, str | None] = {}
    for line in text.splitlines():
        if line.startswith("# env-dep:"):
            name, eq, value = line[len("# env-dep:"):].partition("=")
            env[name] = value if eq else None
            continue
        if not line.strip() or line.startswith("#"):
            continue
        m = re.search(r"(?<!\\):(?:\s|$)", line)
        if m is None:
            continue
        for word in re.findall(r"(?:\\.|[^\s\\])+", line[m.end():]):
            deps.append(re.sub(r"\\(.)", r"\1", word))
    return deps, env


def depinfo_of(filename: str) -> list[str]:
    """Where the dep-info of an artifact cargo names may be: beside it under its stem, and for a
    library's file (`libx-h.rmeta`) under the stem without `lib`."""
    p = Path(filename)
    stem = p.name
    for ext in ARTIFACT_EXTS:
        if stem.endswith(ext):
            stem = stem[:-len(ext)]
            break
    out = [str(p.parent / f"{stem}.d")]
    if stem.startswith("lib"):
        out.append(str(p.parent / f"{stem[3:]}.d"))
    return out


def script_output_of(out_dir: str) -> list[str]:
    """Where what a build script printed may be, from the `OUT_DIR` cargo names: cargo keeps it
    beside that directory, as `run/stdout`, or as `output` before 1.100. No message names it."""
    unit = Path(out_dir).parent
    return [str(unit / "run" / "stdout"), str(unit / "output")]


def package_dir(package_id: str) -> str | None:
    """The directory of a path package from its cargo package id, either form; None for another."""
    m = re.search(r"path\+file://([^#)\s]+)", package_id)
    return m.group(1) if m else None


class Reads(NamedTuple):
    """What a build read, from its messages: the paths (absolute, or relative to a build script's
    package), the variables ({name: value or None}), and what could not be read."""
    paths: frozenset[str]
    env: dict[str, str | None]
    unread: tuple[str, ...]


def reads_of(messages: str, read: Callable[[str], str | None]) -> Reads:
    """What the artifacts and build scripts of cargo's JSON `messages` read: their dep-info, read
    through `read` (None for a file that is not there), and the `rerun-if-changed` and
    `rerun-if-env-changed` lines a build script printed. An artifact with no dep-info found is
    unread."""
    paths: set[str] = set()
    env: dict[str, str | None] = {}
    unread: list[str] = []
    for line in messages.splitlines():
        if not line.startswith("{"):
            continue
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if msg.get("reason") == "compiler-artifact":
            for name in msg.get("filenames") or []:
                text = next((t for t in (read(c) for c in depinfo_of(str(name))) if t is not None), None)
                if text is None:
                    unread.append(str(name))
                    continue
                deps, seen = depinfo_rules(text)
                paths.update(deps)
                env.update(seen)
        elif msg.get("reason") == "build-script-executed":
            out_dir = msg.get("out_dir")
            text = next((t for t in map(read, script_output_of(out_dir)) if t is not None), None) if out_dir else None
            if text is None:
                unread.append(f"the output of the build script of {msg.get('package_id')}")
                continue
            here = package_dir(str(msg.get("package_id") or ""))
            for said in text.splitlines():
                m = re.fullmatch(r"cargo::?(rerun-if-changed|rerun-if-env-changed)=(.*)", said.strip())
                if m is None:
                    continue
                if m.group(1) == "rerun-if-env-changed":
                    env.setdefault(m.group(2), None)
                elif here is None and not os.path.isabs(m.group(2)):
                    unread.append(f"{m.group(2)}, named by a build script whose package has no directory")
                else:
                    paths.add(os.path.join(here or "", m.group(2)))
    return Reads(frozenset(paths), env, tuple(unread))


def unkeyed(reads: Reads, root: str, files: frozenset[str], links: tuple[str, ...], covered: Iterable[str],
            env_given: Iterable[str], real: Callable[[str], str] = os.path.realpath) -> list[str]:
    """The reads the key leaves out: a path of the checkout `root` that is neither a listed file nor
    below a listed gitlink, a path outside it below none of `covered` (the target directory, cargo's
    home, the toolchain's sysroot), and a variable that had a value that cargo does not set and
    `env_given` does not hold. Paths are compared after `real`."""
    base = real(root).rstrip("/") + "/"
    kept = [real(c).rstrip("/") + "/" for c in covered if c]
    given = set(env_given)
    out: list[str] = []
    for p in sorted(reads.paths):
        full = real(p) + ("/" if p.endswith("/") else "")
        if any(full.startswith(c) for c in kept):
            continue
        if full.startswith(base):
            rel = full[len(base):].rstrip("/")
            if rel in files or any(rel == g or rel.startswith(g + "/") for g in links):
                continue
            out.append(f"file {rel}")
        else:
            out.append(f"file {full} (outside the checkout)")
    for name, value in sorted(reads.env.items()):
        if value is None or name.startswith("CARGO") or name in CARGO_SET or name in given:
            continue
        out.append(f"variable {name}")
    return out


def _cargo_words(argv: list[str]) -> tuple[list[str], list[str]]:
    """(`cargo` and its toolchain word, the manifest and target directory words) of a cargo command."""
    head = argv[:2] if len(argv) > 1 and argv[1].startswith("+") else argv[:1]
    picked: list[str] = []
    for i, w in enumerate(argv):
        if w == "--":
            break
        if w in ("--manifest-path", "--target-dir") and i + 1 < len(argv):
            picked += [w, argv[i + 1]]
        elif w.startswith(("--manifest-path=", "--target-dir=")):
            picked.append(w)
    return head, picked


def covered_dirs(where: Path, argv: list[str], env: dict[str, str]) -> list[str]:
    """The directories outside the checkout a key holds by the lock and the toolchain: the build's
    target directory (`cargo metadata`), cargo's home and the toolchain's sysroot."""
    head, picked = _cargo_words(argv)
    out: list[str] = []
    meta = subprocess.run([*head, "metadata", "--format-version", "1", "--no-deps", *picked], cwd=where, env=env,
                          capture_output=True, text=True, check=False)
    if meta.returncode == 0:
        out.append(str(json.loads(meta.stdout).get("target_directory") or ""))
    out.append(env.get("CARGO_HOME") or str(Path.home() / ".cargo"))
    rustc = ["rustc", *head[1:]]
    sysroot = subprocess.run([*rustc, "--print", "sysroot"], cwd=where, env=env, capture_output=True, text=True,
                             check=False)
    if sysroot.returncode == 0:
        out.append(sysroot.stdout.strip())
    return [d for d in out if d]


def _read_file(path: str) -> str | None:
    try:
        return Path(path).read_text(encoding="utf-8", errors="surrogateescape")
    except OSError:
        return None


def run_shape(root: Path, cwd: str, env: list[str], argv: list[str], inputs: str | None = None) -> int:
    """One unit: build the shape, say PASS or FAIL; NO_TARGET when the machine has no standard
    library for its target. With `inputs` (`encode_inputs`), a pass is checked against what the
    build read: UNSOUND when it read what the key leaves out, UNAUDITED when its reads could not be
    read."""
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
    listing = decode_inputs(inputs) if inputs is not None else None
    command = with_messages(argv) if listing is not None else argv
    if command is None:
        print(f"{SAY} the command names its own message format, so its reads are not checked: {shown_cmd}",
              flush=True)
        command, listing = argv, None
    run_env = {**os.environ, **env_words}
    started = time.monotonic()
    done = subprocess.run(command, cwd=where, env=run_env, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT if listing is None else subprocess.PIPE, text=True, check=False)
    secs = round(time.monotonic() - started)
    said = done.stdout if listing is None else done.stderr
    if done.returncode != 0:
        print(f"{SAY} FAIL (exit {done.returncode}, {secs}s) {shown_cmd}", flush=True)
        markers = error_markers((root / BUILD_EVIDENCE).read_text(encoding="utf-8"))
        print("\n".join(evidence(said or "", markers)), flush=True)
        return 1
    if listing is None:
        print(f"{SAY} PASS ({secs}s) {shown_cmd}", flush=True)
        return 0
    reads = reads_of(done.stdout or "", _read_file)
    if reads.unread:
        print(f"{SAY} UNAUDITED ({secs}s) it compiled, and what it read cannot be read, so its key is not "
              f"checked: {shown_cmd}", flush=True)
        print("\n".join(f"  no dep-info: {u}" for u in reads.unread[:NAMED_READS]), flush=True)
        return UNAUDITED
    files, links = listing
    left_out = unkeyed(reads, str(root), files, links, covered_dirs(where, argv, run_env), env_words)
    if left_out:
        print(f"{SAY} UNSOUND ({secs}s) it compiled and read {len(left_out)} thing(s) its key leaves out, so a "
              f"change to them would keep its key: {shown_cmd}", flush=True)
        print("\n".join(f"  read outside the key: {r}" for r in left_out[:NAMED_READS]), flush=True)
        if len(left_out) > NAMED_READS:
            print(f"  ... and {len(left_out) - NAMED_READS} more", flush=True)
        return UNSOUND
    print(f"{SAY} PASS ({secs}s, {len(reads.paths)} read(s) within its key) {shown_cmd}", flush=True)
    return 0


def parse(args: list[str]) -> tuple[str, list[str], list[str], str | None] | str:
    """(the directory, the variables, the cargo command, the key's listing or None) of a command line,
    or why it is refused. Read by hand: the command after `--` holds a `--` of its own (a clippy's
    lints)."""
    cwd, env, inputs, i = ".", [], None, 0
    while i < len(args) and args[i] != "--":
        if args[i] in ("--cwd", "--env", "--inputs") and i + 1 < len(args):
            if args[i] == "--cwd":
                cwd = args[i + 1]
            elif args[i] == "--inputs":
                inputs = args[i + 1]
            else:
                env.append(args[i + 1])
            i += 2
            continue
        return f"takes --cwd D, --env K=V, --inputs I and -- cargo ..., and was given {args[i]}"
    command = args[i + 1:]
    if not command or command[0] != "cargo":
        return f"runs a cargo command, and was given {command}"
    if any("=" not in e for e in env):
        return f"takes each --env as K=V, and was given {[e for e in env if '=' not in e]}"
    if inputs is not None:
        try:
            decode_inputs(inputs)
        except ValueError as err:
            return str(err)
    return cwd, env, command, inputs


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
                                                               ["cargo", "clippy", "-p", "x", "--", "-D", "warnings"], None),
           parsed)
    refused = [parse(a) for a in (["--cwd"], ["--x", "--", "cargo"], ["--", "rustc"], ["--env", "A", "--", "cargo"],
                                  ["--inputs", "not-a-listing", "--", "cargo", "check"])]
    word = encode_inputs(["crates/a/src/lib.rs", "crates/a/Cargo.toml", "crates/a/src/lib.rs"], ["vendor/sub"])
    # Red if the listing loses a file or a gitlink on its way to the unit, or keeps a repeat.
    expect("a key's listing is one word and reads back as it was",
           decode_inputs(word) == (frozenset({"crates/a/src/lib.rs", "crates/a/Cargo.toml"}), ("vendor/sub",))
           and " " not in word and parse(["--inputs", word, "--", "cargo", "check"])[3] == word, decode_inputs(word))
    # Red if the machine messages land after a clippy's own `--` (the lints would read them), or a
    # command that chose its own message format is given a second.
    expect("the messages are asked before a clippy's lints, and never twice",
           with_messages(["cargo", "clippy", "-p", "x", "--", "-D", "warnings"])
           == ["cargo", "clippy", "-p", "x", MESSAGE_FORMAT, "--", "-D", "warnings"]
           and with_messages(["cargo", "check"]) == ["cargo", "check", MESSAGE_FORMAT]
           and with_messages(["cargo", "check", "--message-format=short"]) is None)
    deps, env_read = depinfo_rules("/t/debug/deps/libx-1.rmeta: /r/a\\ b.rs /r/c.rs\n\n/r/a\\ b.rs:\n/r/c.rs:\n\n"
                                   "# env-dep:WZ_X=1\n# env-dep:WZ_UNSET\n# checksum:0\n")
    # Red if an escaped space splits a path, a file is lost, or an unset variable reads as set.
    expect("a dep-info file's paths and variables", sorted(set(deps)) == ["/r/a b.rs", "/r/c.rs"]
           and env_read == {"WZ_X": "1", "WZ_UNSET": None}, (deps, env_read))
    expect("an artifact's dep-info is beside it under its stem, a library's without lib",
           depinfo_of("/t/debug/deps/libcore-ab.rmeta") == ["/t/debug/deps/libcore-ab.d", "/t/debug/deps/core-ab.d"]
           and depinfo_of("/t/debug/deps/app-cd") == ["/t/debug/deps/app-cd.d"])
    expect("a path package's directory from its id, either form",
           package_dir("path+file:///r/crates/core#core@0.1.0") == "/r/crates/core"
           and package_dir("core 0.1.0 (path+file:///r/crates/core)") == "/r/crates/core"
           and package_dir("registry+https://x#y@1") is None)
    disk = {
        "/t/debug/deps/core-ab.d": ("/t/debug/deps/libcore-ab.rmeta: /r/crates/core/src/lib.rs /r/gen/hidden.rs "
                                    "/r/vendor/sub/v.rs /t/debug/build/core-1/out/gen.rs "
                                    "/h/.cargo/registry/src/i/dep-1/src/lib.rs /usr/include/x.h\n"
                                    "# env-dep:CARGO_PKG_NAME=core\n# env-dep:WZ_GIVEN=1\n# env-dep:WZ_MACHINE=2\n"
                                    "# env-dep:WZ_UNSET\n"),
        "/t/debug/build/core-1/output": "cargo:rerun-if-changed=build.rs\ncargo::rerun-if-env-changed=WZ_ASKED\n",
    }
    messages = "\n".join(json.dumps(m) for m in (
        {"reason": "compiler-artifact", "filenames": ["/t/debug/deps/libcore-ab.rmeta"]},
        {"reason": "build-script-executed", "package_id": "path+file:///r/crates/core#core@0.1.0",
         "out_dir": "/t/debug/build/core-1/out"},
        {"reason": "build-finished", "success": True})) + "\nnot json\n"
    reads = reads_of(messages, disk.get)
    left_out = unkeyed(reads, "/r", frozenset({"crates/core/src/lib.rs", "crates/core/build.rs"}), ("vendor/sub",),
                       ["/t", "/h/.cargo", "/s"], ["WZ_GIVEN"], real=lambda p: p)
    # Red if a file of the checkout the key does not list passes: a change to it keeps the key, so a
    # pass would be reused where the build reads something else (the unsound key this check exists
    # for). Red too if a read the key holds by the lock, the toolchain, a gitlink or the target
    # directory is named, or a variable cargo sets or the unit gives.
    expect("the reads the key leaves out are named, and only they",
           left_out == ["file gen/hidden.rs", "file /usr/include/x.h (outside the checkout)", "variable WZ_MACHINE"]
           and not reads.unread, left_out)
    # Red if what a build script printed is looked for where only another cargo keeps it: its rerun
    # lines would be unread and no pass of a crate with a build script would be recorded.
    moved = dict(disk)
    moved["/t/debug/build/core-1/run/stdout"] = moved.pop("/t/debug/build/core-1/output")
    expect("a build script's output is read where either cargo keeps it", reads_of(messages, moved.get) == reads)
    within = unkeyed(reads, "/r", frozenset({"crates/core/src/lib.rs", "crates/core/build.rs", "gen/hidden.rs"}),
                     ("vendor/sub",), ["/t", "/h/.cargo", "/usr"], ["WZ_GIVEN", "WZ_MACHINE"], real=lambda p: p)
    expect("a build that read only what its key lists is sound", within == [], within)
    lost = reads_of(json.dumps({"reason": "compiler-artifact", "filenames": ["/t/debug/deps/libgone-1.rmeta"]}),
                    disk.get)
    # Red if an artifact whose dep-info is not there passes as having read nothing.
    expect("an artifact with no dep-info is unread", lost.unread == ("/t/debug/deps/libgone-1.rmeta",), lost)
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
    cwd, env, command, inputs = got
    return run_shape(Path(__file__).resolve().parents[2], cwd, env, command, inputs)


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
