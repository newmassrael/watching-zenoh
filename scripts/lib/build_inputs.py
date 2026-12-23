#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a build reads, measured from its own records, and the one
digest of it: the key a product is judged by in the place of the commit it was made from.

## Why

A verdict keyed on a commit is made again for every commit, one that changes only a document
among them, though the product's bytes cannot have moved. The key that moves exactly when they
can is the digest of what the build reads, as an action key of Bazel or a derivation of Nix
is: the source files every crate compiles, what each build script reads, the manifests,
configurations and toolchain files cargo reads, what the program that drives the build reads,
the toolchain and the environment that reaches the code. A commit is kept beside it as the
provenance of the product, not as its key.

## Where the reads come from

No list is kept by hand; each part is the build's own record of what it read.

  * rustc's dep-info of every unit cargo reports in the build (`compiler-artifact` messages of
    cargo's JSON report, a unit cargo did not compile again among them): every source file the
    crate's compile opened (its modules, `include!`, `include_str!`, `include_bytes!`) and every
    variable `env!` and `option_env!` read (`# env-dep:`), with its value (`parse_dep_info`). The
    dep-info of a file cargo reports is the one that names it, or the file it is a copy of, as
    written (`DepInfos`): no place or name of cargo's layout is assumed. A dep-info a compiler
    cache gave back names the place its compile ran at, and is read where it lies (`relocated`);
  * the declarations of every build script that ran or is answered from its last run
    (`build-script-executed`, what it printed beside its `OUT_DIR`, `SCRIPT_OUTPUTS`): each
    `rerun-if-changed` path, a directory read whole, and each `rerun-if-env-changed` variable with
    its value in the build's environment. A build script that declares no path is run again by cargo on any change of its
    package, so its package's directory counts as read whole (`script_declarations`);
  * what cargo itself reads: the manifest of every package of the report, the workspace's
    manifest and lock, the configuration files the command names (`--config FILE`), and the
    configuration and toolchain files cargo and rustup look for from the directory the command
    runs in up and in the cargo home (`cargo_files`);
  * what the program that drives the build opens and lists while it runs, measured by the
    process's audit hook (`ReadLog`): the headers it stages, the texts it packages, the profile it
    resolves, the program itself;
  * each cargo command's line, which says the features, the profile and the flags no file holds;
  * the toolchain and the C compiler, as their caller states them (`tools`: `rustc -vV`, ...),
    and the settings of the environment cargo and the compilers read (`reaching_env`).

What none of these records holds is no input here either, as it is none of cargo's: a file a
build script reads and does not declare (cargo would not build again on it), and the C system
headers and libraries of the compiler, which its identity in `tools` stands for.

## Names, not places

Every path is named by the directory of the build it lies under and the path below it
(`Roots`): the packaging rule's roles (`build_normalization.ship_prefixes`: `checkout`, `workspace`,
`cargo-home`, `sysroot`), so one tree built in two places, or on two hosts, has one digest. A
path under a directory the build writes (the target directory, the artifact root, the output) is a
product of another step whose inputs are counted, and no input. One under none of them is named
whole, under `host`: a file of the host the build read. A value of the environment and a word of a
command are named the same way, a product's path by the word `{product}` alone.

## A read the record lacks

`misses` holds every file and directory the build's dep-info and build scripts name to the
record: one that is neither a product nor a file or below a directory of the record is a finding,
so a digest that leaves out a read is refused where it is made (`--selftest` holds the same of a
build laid out on disk).

## The record and another tree

The record names each input with its word (a file's SHA-256, a directory's digest of its files,
a listing's names), the environment and the tools; the digest is the SHA-256 of all of it. Kept
beside the product, it says what another tree's build would read, so `recheck` gives that tree's
digest with no build and names the inputs that moved: an input the build did not read before is
reached only through one it read (a module through its parent, a file of a build script through
the script, a variable through the value that names it), so a tree whose recorded inputs are the
same reads the same.

    build_inputs.py --selftest
"""

from __future__ import annotations

import filecmp
import hashlib
import json
import os
import pathlib
import re
import shutil
import sys
import tempfile
import threading
from collections.abc import Iterable, Iterator, Mapping
from dataclasses import dataclass, field

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import build_normalization  # noqa: E402  (the roles of the build's directories, what reaches the code)

FORMAT = "wz-build-inputs"
FORMAT_VERSION = 1
#: How a digest is written, as a build statement's is.
DIGEST_PREFIX = "sha256:"
#: The word of a file the build looked for and did not find.
ABSENT = "absent"
#: The role of a path under no directory of the build.
HOST = "host"
#: The roles of `build_normalization.ship_prefixes` whose directories the build writes.
PRODUCT_ROLES = frozenset({"target", "artifacts"})
#: The role of the toolchain's virtual root, which names no directory of the host.
VIRTUAL_ROLES = frozenset({"rustc"})
#: What a value of the environment that names a product's path becomes.
PRODUCT_WORD = "{product}"
#: Directories no build reads a file of: git's own, and the bytecode Python writes.
LEFT_OUT_PARTS = frozenset({".git", "__pycache__"})
#: The files cargo and rustup look for in each directory from the one a command runs in up.
CARGO_LOOKED_FOR = (".cargo/config.toml", ".cargo/config", "rust-toolchain.toml", "rust-toolchain")
#: The files cargo reads in its home.
CARGO_HOME_LOOKED_FOR = ("config.toml", "config")
#: The host's own files no build reads as an input: what the kernel lists of a process.
HOST_LEFT_OUT = ("/proc", "/sys", "/dev")
#: Variables beside the ones that reach the code that choose what builds it: the Rust toolchain and
#: cargo's home, the MSVC installation, Windows SDK and search paths cc takes from a developer
#: environment, and the CMake the cmake crate runs.
CHOOSING_NAMES = frozenset({"RUSTUP_TOOLCHAIN", "CARGO_HOME", "VCToolsVersion", "VCINSTALLDIR", "VSINSTALLDIR",
                            "WindowsSdkDir", "WindowsSDKVersion", "INCLUDE", "LIB", "LIBPATH", "CMAKE",
                            "CMAKE_GENERATOR", "CMAKE_TOOLCHAIN_FILE"})
#: What a directory read whole as a package's says before its digest: the packages nested in it are
#: left out, so a recheck reads it the same way.
PACKAGE_WORD = "package:"


class InputError(ValueError):
    """A record of the build that cannot be read; the message says which."""


# ---------------------------------------------------------------------------
# Paths, named by the directories of the build
# ---------------------------------------------------------------------------


def _parts(path: str, windows: bool) -> list[str]:
    """The components of the absolute path `path`, `..` and `.` folded as written (a dep-info names
    a generated source through `..` of the package that includes it), a verbatim prefix dropped."""
    out: list[str] = []
    for part in re.split(r"[\\/]+" if windows else r"/+", path):
        if part in ("", ".") or (windows and part == "?" and not out):
            continue
        if part == "..":
            if out:
                out.pop()
            continue
        out.append(part)
    return out


def is_absolute(path: str, windows: bool) -> bool:
    return bool(re.match(r"^(?:[A-Za-z]:[\\/]|[\\/])", path)) if windows else path.startswith("/")


#: Where a directory's spelling in a value of the environment ends: at a separator, a space, a
#: list's separator, a quote or the value's end.
_VALUE_END = r"""(?![^\\/\s\x1f;,'"])"""
#: The rest of a product's path in such a value.
_VALUE_REST = r"""[^\s\x1f;,'"]*"""


@dataclass(frozen=True)
class Roots:
    """The directories of a build: each one its inputs lie under with its role, in the order the
    packaging rule gives them, and the ones it writes (`products`). Paths are compared as the host
    compares them (`windows`: either separator, no case)."""
    inputs: tuple[tuple[str, str], ...]
    products: tuple[str, ...]
    windows: bool = os.name == "nt"

    @classmethod
    def of(cls, prefixes: Iterable[tuple[str, str]], products: Iterable[str] = (),
           windows: bool = os.name == "nt") -> Roots:
        """The roots of `build_normalization.ship_prefixes`' (role, directory) of every workspace of a
        build, and the directories `products` it also writes. A second directory of one role takes
        an ordinal, as the packaging rule's token does (`workspace2`)."""
        inputs: list[tuple[str, str]] = []
        out: list[str] = []
        counts: dict[str, int] = {}
        for role, path in prefixes:
            if not path or role in VIRTUAL_ROLES:
                continue
            if role in PRODUCT_ROLES:
                out.append(path)
                continue
            if any(path == seen for _, seen in inputs):
                continue
            counts[role] = counts.get(role, 0) + 1
            inputs.append((role if counts[role] == 1 else f"{role}{counts[role]}", path))
        return cls(tuple(inputs), tuple(dict.fromkeys([*out, *(str(p) for p in products)])), windows)

    def _key(self, parts: list[str]) -> list[str]:
        return [part.casefold() for part in parts] if self.windows else parts

    def _under(self, parts: list[str], root: str) -> int | None:
        """The count of `root`'s components when `parts` is `root` or lies under it."""
        root_parts = _parts(root, self.windows)
        if not root_parts or self._key(parts[:len(root_parts)]) != self._key(root_parts):
            return None
        return len(root_parts)

    def name(self, path: str) -> str | None:
        """The name of the absolute `path`: its role and the path below that directory, the deepest
        directory it lies under; None for a product. One under no directory is named whole, under
        `HOST`. A relative path is refused: the caller knows what it is relative to."""
        if not is_absolute(path, self.windows):
            raise InputError(f"{path!r} is not absolute, so no directory of the build holds it")
        parts = _parts(path, self.windows)
        best: tuple[int, str | None] | None = None
        for role, root in self.inputs:
            depth = self._under(parts, root)
            if depth is not None and (best is None or depth > best[0]):
                best = (depth, role)
        for root in self.products:
            depth = self._under(parts, root)
            # A tie goes to the input: a product counted as an input is only one read more.
            if depth is not None and (best is None or depth > best[0]):
                best = (depth, None)
        if best is None:
            return "/".join([HOST, *parts])
        if best[1] is None:
            return None
        return "/".join([best[1], *parts[best[0]:]])

    def path(self, name: str) -> str:
        """The path the name `name` stands for in this build's directories; a role this build has no
        directory of is refused."""
        role, _, rest = name.partition("/")
        below = [part for part in rest.split("/") if part]
        sep = "\\" if self.windows else "/"
        if role == HOST:
            if self.windows:
                return below[0] + sep + sep.join(below[1:]) if below else sep
            return "/" + "/".join(below)
        root = dict(self.inputs).get(role)
        if root is None:
            raise InputError(f"{name}: this build has no directory of the role {role!r} "
                             f"({', '.join(r for r, _ in self.inputs) or 'none'})")
        return root.rstrip("\\/") + (sep + sep.join(below) if below else "")

    def value(self, text: str) -> str:
        """`text`, a value of the environment, with each directory of the build in it named by its
        role (`{checkout}`, ...) and each path of a product by `PRODUCT_WORD` alone, the deepest
        directory first."""
        sep = r"[\\/]+" if self.windows else "/+"
        rules = [(root, f"{{{role}}}", False) for role, root in self.inputs]
        rules += [(root, PRODUCT_WORD, True) for root in self.products]
        rules.sort(key=lambda rule: -len(_parts(rule[0], self.windows)))
        for root, word, whole in rules:
            parts = _parts(root, self.windows)
            if not parts:
                continue
            lead = r"(?:\\\\\?\\)?" if self.windows else "/"
            pattern = lead + sep.join(re.escape(part) for part in parts) + (_VALUE_REST if whole else _VALUE_END)
            text = re.sub(pattern, lambda _match, word=word: word, text,
                          flags=re.IGNORECASE if self.windows else 0)
        return text


def _left_out(name: str) -> bool:
    return any(part in LEFT_OUT_PARTS for part in name.split("/"))


# ---------------------------------------------------------------------------
# What rustc, cargo and the build scripts record
# ---------------------------------------------------------------------------


def _unescape_env(text: str) -> str:
    r"""A name or value of an `env-dep` line as rustc escapes it: a line break, a carriage return
    and a backslash written `\n`, `\r` and `\\`."""
    return re.sub(r"\\([nr\\])", lambda m: {"n": "\n", "r": "\r", "\\": "\\"}[m.group(1)], text)


def _words(text: str) -> list[str]:
    r"""The paths of a dep-info line after its target: separated by spaces, a space inside a path
    written `\ ` (rustc escapes nothing else in a path)."""
    words: list[str] = []
    word: list[str] = []
    at = 0
    while at < len(text):
        char = text[at]
        if char == "\\" and text[at + 1:at + 2] == " ":
            word.append(" ")
            at += 2
            continue
        if char == " ":
            if word:
                words.append("".join(word))
                word = []
        else:
            word.append(char)
        at += 1
    if word:
        words.append("".join(word))
    return words


@dataclass(frozen=True)
class DepInfo:
    """What a dep-info file rustc wrote says: the files it was written for (`outputs`, the dep-info
    itself among them), the files the compile read, each once in its order, and the variables it
    read with their values (None for one that was not set)."""
    outputs: tuple[str, ...]
    files: tuple[str, ...]
    env: Mapping[str, str | None]


def parse_dep_info(text: str) -> DepInfo:
    """A dep-info file rustc wrote. rustc writes `OUTPUT: INPUT INPUT ...` for each file it wrote,
    then `INPUT:` for each file it read, then `# env-dep:NAME=VALUE` (`NAME` alone for one that was
    not set) for each variable; the colon that ends a target is followed by a space or the line's
    end, which a drive's is not. A comment of another kind (`# checksum:`) is passed over; a line
    with no target is refused."""
    outputs: dict[str, None] = {}
    files: dict[str, None] = {}
    env: dict[str, str | None] = {}
    for number, line in enumerate(text.splitlines(), 1):
        if line.startswith("#"):
            if line.startswith("# env-dep:"):
                name, eq, value = line[len("# env-dep:"):].partition("=")
                env[_unescape_env(name)] = _unescape_env(value) if eq else None
            continue
        if not line.strip():
            continue
        cut = line.find(": ")
        if cut >= 0:
            outputs.update(dict.fromkeys(_words(line[:cut])))
            files.update(dict.fromkeys(_words(line[cut + 2:])))
        elif line.endswith(":"):
            files.update(dict.fromkeys(_words(line[:-1])))
        else:
            raise InputError(f"line {number} of a dep-info file names no target: {line[:120]!r}")
    return DepInfo(tuple(outputs), tuple(files), env)


def script_declarations(text: str) -> tuple[list[str], list[str]]:
    """The `rerun-if-changed` paths and the `rerun-if-env-changed` names a build script's output
    declares, in either spelling cargo reads (`cargo:` and `cargo::`), each once in its order."""
    paths: dict[str, None] = {}
    names: dict[str, None] = {}
    for line in text.splitlines():
        for prefix in ("cargo::", "cargo:"):
            if line.startswith(prefix):
                key, eq, value = line[len(prefix):].partition("=")
                if eq and key == "rerun-if-changed":
                    paths[value] = None
                elif eq and key == "rerun-if-env-changed":
                    names[value] = None
                break
    return list(paths), list(names)


def messages(report: str) -> Iterator[dict]:
    """The JSON messages of a cargo report, its other lines passed over."""
    for line in report.splitlines():
        if line.startswith("{"):
            try:
                message = json.loads(line)
            except ValueError:
                continue
            if isinstance(message, dict):
                yield message


def _lifted(path: str, at: list[str], to: str, windows: bool) -> str:
    """`path` with its leading components `at` replaced by the directory `to`; as it is where it
    does not begin with them, or is not absolute."""
    if not is_absolute(path, windows):
        return path
    parts = _parts(path, windows)
    fold = (lambda p: p.casefold()) if windows else (lambda p: p)
    if len(parts) < len(at) or [fold(p) for p in parts[:len(at)]] != [fold(p) for p in at]:
        return path
    return os.path.join(to, *parts[len(at):])


def relocated(info: DepInfo, path: str, base: str, windows: bool) -> DepInfo:
    """`info` of the dep-info at `path` with the place its compile wrote it at put back where it lies.
    rustc names the dep-info itself among the files it wrote (`OUTPUT`); a compiler cache gives a
    unit back from a compile made with another target directory, its dep-info as that compile
    wrote it. The components the dep-info's own entry and `path` share at their end are the
    compile's own directories; what comes before them in the entry is the place it ran at, which
    is put back at what comes before them in `path` in every absolute path and every variable's
    value of `info` that lies under it. One that names no entry for itself, or the place it lies
    at, is as it is."""
    here = _parts(_absolute(path, base, windows), windows)
    fold = (lambda p: p.casefold()) if windows else (lambda p: p)
    own = [_parts(_absolute(out, base, windows), windows) for out in info.outputs]
    own = [parts for parts in own if parts and here and fold(parts[-1]) == fold(here[-1])]
    if not own or any([fold(p) for p in parts] == [fold(p) for p in here] for parts in own):
        return info
    written = own[0]
    shared = 0
    while (shared < min(len(written), len(here))
           and fold(written[-1 - shared]) == fold(here[-1 - shared])):
        shared += 1
    at, to = written[:len(written) - shared], _absolute(path, base, windows)
    if not at:
        return info
    for _ in range(shared):
        to = os.path.dirname(to)

    def moved(value: str) -> str:
        return _lifted(value, at, to, windows)
    return DepInfo(tuple(map(moved, info.outputs)), tuple(map(moved, info.files)),
                   {name: None if value is None else moved(value) for name, value in info.env.items()})


def _same_bytes(one: str, other: str) -> bool:
    try:
        return os.path.getsize(one) == os.path.getsize(other) and filecmp.cmp(one, other, shallow=False)
    except OSError:
        return False


class DepInfos:
    """The dep-info files rustc wrote for a build, each read once, found by the files a unit's
    report names; no place or name of a layout of cargo's is assumed. rustc writes a unit's dep-info
    into the directory it writes the unit's files to and names every file it wrote in it (its
    `OUTPUT` lines); cargo copies some of them up (a program, a dynamic library) into a directory
    above, by a hard link or, where it cannot link, a copy. So a file is found by the dep-info below
    its own directory that names it or a file it is a link of, by the file's identity, and failing
    that by one of the same bytes. Relative outputs are of `base`; each dep-info is read where it
    lies (`relocated`); a file that is not rustc's dep-info (a C compiler's, in an `OUT_DIR`) is
    passed over."""

    def __init__(self, base: str, windows: bool) -> None:
        self.base = base
        self.windows = windows
        self._read: dict[str, DepInfo | None] = {}
        self._named: dict[str, list[tuple[str, str]]] = {}
        self._by_file: dict[str, dict[tuple[int, int], str]] = {}

    def info(self, path: str) -> DepInfo | None:
        if path not in self._read:
            try:
                with open(path, encoding="utf-8", errors="surrogateescape") as f:
                    self._read[path] = relocated(parse_dep_info(f.read()), path, self.base, self.windows)
            except (OSError, InputError):
                self._read[path] = None
        return self._read[path]

    def _below(self, directory: str) -> list[tuple[str, str]]:
        """Each (dep-info, file it names as written) of the dep-info files below `directory`."""
        if directory not in self._named:
            named = []
            for current, dirs, names in os.walk(directory):
                dirs.sort()
                for name in sorted(names):
                    info = self.info(os.path.join(current, name)) if name.endswith(".d") else None
                    if info is not None:
                        named += [(os.path.join(current, name), _absolute(out, self.base, self.windows))
                                  for out in info.outputs]
            self._named[directory] = named
        return self._named[directory]

    def _identities(self, directory: str) -> dict[tuple[int, int], str]:
        if directory not in self._by_file:
            ids: dict[tuple[int, int], str] = {}
            for path, out in self._below(directory):
                try:
                    found = os.stat(out)
                except OSError:
                    continue
                ids.setdefault((found.st_dev, found.st_ino), path)
            self._by_file[directory] = ids
        return self._by_file[directory]

    def of(self, file: str) -> str | None:
        """The dep-info file of the unit that wrote `file`, or the file `file` is a copy of; None
        where no dep-info names either."""
        try:
            found = os.stat(file)
        except OSError:
            return None
        directory = os.path.dirname(file)
        same = self._identities(directory).get((found.st_dev, found.st_ino))
        if same is not None:
            return same
        return next((path for path, out in self._below(directory) if _same_bytes(out, file)), None)

    def beside(self, directory: str) -> list[str]:
        """What each dep-info file in `directory` itself names, for a finding: its first file written,
        or that it is no dep-info of rustc's."""
        try:
            names = sorted(name for name in os.listdir(directory) if name.endswith(".d"))
        except OSError:
            return []
        said = []
        for name in names:
            info = self.info(os.path.join(directory, name))
            said.append(f"{os.path.join(directory, name)} names {info.outputs[0] if info.outputs else 'no file'}"
                        if info is not None else f"{os.path.join(directory, name)} is no dep-info of rustc's")
        return said


#: Where cargo keeps what a build script printed, from the directory that holds its `OUT_DIR`:
#: `run/stdout` in the build directory cargo 1.100 lays out, `output` in the one before it. Cargo's
#: report names the `OUT_DIR` alone, so a layout with neither is a finding (`dep_info_reads`).
SCRIPT_OUTPUTS = ("run/stdout", "output")


def script_output(message: Mapping) -> pathlib.Path | None:
    """What the build script a `build-script-executed` message reports printed (`SCRIPT_OUTPUTS`);
    None where neither place holds it."""
    held = pathlib.Path(str(message.get("out_dir", ""))).parent
    return next((held / rel for rel in SCRIPT_OUTPUTS if (held / rel).is_file()), None)


def _absolute(path: str, base: str, windows: bool) -> str:
    """`path` made absolute against `base` where it is relative, `..` folded as written."""
    return os.path.normpath(path if is_absolute(path, windows) else os.path.join(base, path))


@dataclass(frozen=True)
class CargoRun:
    """One cargo command of a build: what it printed with a JSON message format, the command, the
    directory it ran in, its environment, and the root of the workspace it built in, which rustc
    writes a member's paths relative to."""
    report: str
    command: tuple[str, ...]
    cwd: str
    env: Mapping[str, str]
    workspace_root: str


@dataclass
class Reads:
    """What a build read, by absolute path: files (one it looked for and did not find among them),
    directories read whole (with whether the packages nested in one are left out, as cargo leaves
    them out of a package), directories listed, and variables with their values; and what of its
    reads could not be known."""
    files: set[str] = field(default_factory=set)
    trees: dict[str, bool] = field(default_factory=dict)
    listed: set[str] = field(default_factory=set)
    env: dict[str, str | None] = field(default_factory=dict)
    commands: set[tuple[str, ...]] = field(default_factory=set)
    findings: list[str] = field(default_factory=list)

    def merge(self, other: Reads) -> Reads:
        self.files |= other.files
        self.commands |= other.commands
        for path, packages in other.trees.items():
            self.trees[path] = self.trees.get(path, False) or packages
        self.listed |= other.listed
        self.env.update(other.env)
        self.findings += [finding for finding in other.findings if finding not in self.findings]
        return self


def dep_info_reads(run: CargoRun, windows: bool = os.name == "nt") -> Reads:
    """What the units of `run` read by their own records alone: every file of every unit's dep-info,
    the variables it names, and every path its build scripts declare (a directory read whole); a
    build script that declares none reads its package. A unit no dep-info names a file of
    (`DepInfos`), and a build script with no output, are findings: the read is not known."""
    reads = Reads()
    found = list(messages(run.report))
    infos = DepInfos(run.workspace_root, windows)
    roots = {m.get("package_id"): pathlib.Path(str(m["manifest_path"])).parent
             for m in found if m.get("reason") == "compiler-artifact" and m.get("manifest_path")}
    for message in found:
        if message.get("reason") == "compiler-artifact":
            named = [str(name) for name in message.get("filenames") or []]
            present = list(dict.fromkeys(path for path in map(infos.of, named) if path is not None))
            if not present:
                seen = [said for place in dict.fromkeys(map(os.path.dirname, named)) for said in infos.beside(place)]
                reads.findings.append(
                    f"cargo reports {(message.get('target') or {}).get('name')} of {message.get('package_id')} "
                    f"and no dep-info rustc wrote names a file of it ({', '.join(named) or 'it names none'}; "
                    f"{'; '.join(seen) if seen else 'no dep-info lies beside them'})")
            for path in present:
                info = infos.info(path)
                if info is None:
                    continue
                for read in info.files:
                    # cargo's own dep-info of a unit it copies up names its build scripts'
                    # declarations too, a directory among them, which cargo reads whole.
                    where = _absolute(read, run.workspace_root, windows)
                    if os.path.isdir(where):
                        reads.trees[where] = reads.trees.get(where, False)
                    else:
                        reads.files.add(where)
                reads.env.update(info.env)
        elif message.get("reason") == "build-script-executed":
            output = script_output(message)
            root = roots.get(message.get("package_id"))
            if root is None or output is None:
                held = pathlib.Path(str(message.get("out_dir", ""))).parent
                reads.findings.append(f"the build script of {message.get('package_id')} left no output to read "
                                      f"its declarations from (none of {', '.join(SCRIPT_OUTPUTS)} in {held})")
                continue
            paths, names = script_declarations(output.read_text(encoding="utf-8", errors="surrogateescape"))
            if not paths:
                reads.trees[str(root)] = True
            for path in paths:
                where = _absolute(path, str(root), windows)
                if os.path.isdir(where):
                    reads.trees[where] = reads.trees.get(where, False)
                else:
                    reads.files.add(where)
            for name in names:
                reads.env[name] = run.env.get(name)
    return reads


def cargo_files(run: CargoRun, roots: Roots) -> set[str]:
    """What cargo and rustup read for `run` beside the units: each package's manifest, the
    workspace's manifest and lock, the files the command names with `--config`, and the
    configuration and toolchain files looked for from the directory it runs in up and in the cargo
    home. One looked for in a directory of the build counts whether it is there or not; one above
    them counts only where it is, since its place is the host's and not the build's."""
    files = {str(m["manifest_path"]) for m in messages(run.report)
             if m.get("reason") == "compiler-artifact" and m.get("manifest_path")}
    files |= {os.path.join(run.workspace_root, "Cargo.toml"), os.path.join(run.workspace_root, "Cargo.lock")}
    words = list(run.command)
    for at, word in enumerate(words[:-1]):
        if word == "--config":
            given = _absolute(words[at + 1], run.cwd, roots.windows)
            if os.path.isfile(given):
                files.add(given)
    looked: list[str] = []
    directory = os.path.abspath(run.cwd)
    while True:
        looked += [os.path.join(directory, rel) for rel in CARGO_LOOKED_FOR]
        parent = os.path.dirname(directory)
        if parent == directory:
            break
        directory = parent
    home = run.env.get("CARGO_HOME") or os.path.join(os.path.expanduser("~"), ".cargo")
    looked += [os.path.join(home, rel) for rel in CARGO_HOME_LOOKED_FOR]
    for path in looked:
        name = roots.name(path)
        if name is not None and (os.path.isfile(path) or not name.startswith(HOST + "/")):
            files.add(path)
    return files


def run_reads(run: CargoRun, roots: Roots) -> Reads:
    """Everything `run` read: its units' own records (`dep_info_reads`), what cargo read for it
    (`cargo_files`), and its command line, whose features, profile and flags no file holds."""
    reads = dep_info_reads(run, roots.windows)
    reads.files |= cargo_files(run, roots)
    reads.commands.add(tuple(run.command))
    return reads


def reaching_env(env: Mapping[str, str]) -> dict[str, str | None]:
    """The variables of `env` cargo, rustc, the cc crate or CMake read and carry into the code a build
    writes, or into the choice of what writes it (`build_normalization.codegen_setting`,
    `CHOOSING_NAMES`). A variable a crate or a build script reads is the record's by its own
    declaration (`dep_info_reads`), as cargo builds again on it by that declaration alone."""
    return {name: value for name, value in env.items()
            if build_normalization.codegen_setting(name) or name in CHOOSING_NAMES}


# ---------------------------------------------------------------------------
# What the program that drives the build reads
# ---------------------------------------------------------------------------

_ACTIVE: list[ReadLog] = []
_HOOKED = threading.Lock()
_HOOK_INSTALLED: list[bool] = []


def _reading(mode: object, flags: object) -> bool:
    if isinstance(mode, str):
        return "r" in mode or "+" in mode
    return isinstance(flags, int) and not flags & os.O_WRONLY


def _hook(event: str, args: tuple) -> None:
    if not _ACTIVE or event not in ("open", "os.listdir", "os.scandir"):
        return
    try:
        path = args[0] if args and args[0] is not None else "."
        if isinstance(path, int):
            return
        if event == "open" and not _reading(args[1] if len(args) > 1 else None, args[2] if len(args) > 2 else 0):
            return
        where = os.path.abspath(os.fsdecode(path))
        for log in list(_ACTIVE):
            (log.opened if event == "open" else log.listed).add(where)
    except Exception:  # noqa: BLE001  (a hook that raises fails the call it watches)
        return


class ReadLog:
    """The files this process opens to read and the directories it lists while the log is on
    (`start` to `stop`, or a `with` block), measured by an audit hook (PEP 578), which is installed
    once and can never be taken off, so it does nothing while no log is on."""

    def __init__(self) -> None:
        self.opened: set[str] = set()
        self.listed: set[str] = set()

    def start(self) -> ReadLog:
        with _HOOKED:
            if not _HOOK_INSTALLED:
                sys.addaudithook(_hook)
                _HOOK_INSTALLED.append(True)
            _ACTIVE.append(self)
        return self

    def stop(self) -> ReadLog:
        with _HOOKED:
            if self in _ACTIVE:
                _ACTIVE.remove(self)
        return self

    def __enter__(self) -> ReadLog:
        return self.start()

    def __exit__(self, *_: object) -> None:
        self.stop()

    def reads(self, roots: Roots, modules: bool = True) -> Reads:
        """What the log measured as inputs of a build of `roots`: each file read and each directory
        listed, but a product, git's own, the interpreter's files, a module's file from a directory
        of the host, a directory the import system lists to find a module (an entry of `sys.path` or
        a package's) and what the kernel lists of a process. `modules`: the source of every module
        loaded from a directory of the build, which was read before the log began."""
        interpreter = {os.path.abspath(p) for p in (sys.prefix, sys.base_prefix, sys.exec_prefix)}
        searched = {os.path.abspath(p or ".") for p in sys.path}
        for module in list(sys.modules.values()):
            searched |= {os.path.abspath(p) for p in getattr(module, "__path__", None) or [] if isinstance(p, str)}
        host_modules = {p for p in searched if (roots.name(os.path.join(p, "_")) or "").startswith(HOST + "/")}
        left = [*interpreter, *host_modules, *(() if roots.windows else HOST_LEFT_OUT)]

        def kept(path: str) -> bool:
            if any(path == p or path.startswith(p.rstrip("\\/") + os.sep) for p in left):
                return False
            name = roots.name(path)
            return name is not None and not _left_out(name)

        reads = Reads()
        reads.files = {path for path in self.opened if kept(path) and os.path.isfile(path)}
        reads.listed = {path for path in self.listed if path not in searched and kept(path) and os.path.isdir(path)}
        if modules:
            for module in list(sys.modules.values()):
                source = getattr(module, "__file__", None)
                if isinstance(source, str) and source.endswith(".py"):
                    source = os.path.abspath(source)
                    if kept(source) and not (roots.name(source) or "").startswith(HOST + "/"):
                        reads.files.add(source)
        return reads


# ---------------------------------------------------------------------------
# The record and its digest
# ---------------------------------------------------------------------------


def _sha256(blocks: Iterable[bytes]) -> str:
    said = hashlib.sha256()
    for block in blocks:
        said.update(block)
    return said.hexdigest()


def file_word(path: str) -> str:
    """The SHA-256 of the file at `path`, `ABSENT` where there is none."""
    try:
        with open(path, "rb") as f:
            return _sha256(iter(lambda: f.read(1 << 20), b""))
    except FileNotFoundError:
        return ABSENT


def _tree_files(path: str, roots: Roots, packages: bool) -> Iterator[tuple[str, str]]:
    for current, dirs, files in os.walk(path):
        here = pathlib.Path(current)
        dirs[:] = sorted(d for d in dirs
                         if d not in LEFT_OUT_PARTS and d != "target"
                         and not (here / d / "CACHEDIR.TAG").exists()
                         and roots.name(str(here / d)) is not None
                         and not (packages and (here / d / "Cargo.toml").is_file()))
        for name in sorted(files):
            yield (here / name).relative_to(path).as_posix(), str(here / name)


def tree_word(path: str, roots: Roots, packages: bool = False) -> str:
    """The digest of the directory `path` read whole: each file below it by its path there and its
    word, but a product's, git's, Python's bytecode, a target directory's (one named `target` or
    marked by cargo's `CACHEDIR.TAG`) and, for a package (`packages`), another package nested in it.
    A file in the place of the directory is its word; none is `ABSENT`."""
    if not os.path.isdir(path):
        word = file_word(path)
    else:
        word = _sha256(f"{rel}\0{file_word(full)}\n".encode("utf-8", "surrogateescape")
                       for rel, full in _tree_files(path, roots, packages))
    return (PACKAGE_WORD if packages else "") + word


def listing_word(path: str) -> str:
    """The digest of the names a listing of the directory `path` gives, git's and Python's own
    apart; `ABSENT` where there is none."""
    try:
        names = sorted(name for name in os.listdir(path) if name not in LEFT_OUT_PARTS)
    except FileNotFoundError:
        return ABSENT
    return _sha256(f"{name}\n".encode("utf-8", "surrogateescape") for name in names)


def digest_of(body: Mapping) -> str:
    """The digest of a record's inputs, environment, commands and tools: SHA-256 of their JSON, keys
    sorted."""
    text = json.dumps({key: body[key] for key in ("files", "trees", "listed", "env", "commands", "tools")},
                      sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return DIGEST_PREFIX + hashlib.sha256(text.encode("utf-8", "surrogateescape")).hexdigest()


def record(reads: Reads, roots: Roots, tools: Mapping[str, str]) -> dict:
    """The record of a build that read `reads` in the directories `roots` with the tools `tools`:
    every input by its name with its word, each variable with its value and each command with its
    words, named as its paths are (`Roots.value`), and the digest of them (`digest_of`). A product
    is no input; a read that could not be known (`Reads.findings`) refuses the record."""
    if reads.findings:
        raise InputError("; ".join(reads.findings))
    files: dict[str, str] = {}
    for path in reads.files:
        name = roots.name(path)
        if name is not None and not _left_out(name):
            files[name] = file_word(path)
    trees: dict[str, str] = {}
    for path, packages in reads.trees.items():
        name = roots.name(path)
        if name is not None and not _left_out(name):
            trees[name] = tree_word(path, roots, packages)
    listed: dict[str, str] = {}
    for path in reads.listed:
        name = roots.name(path)
        if name is not None and not _left_out(name):
            listed[name] = listing_word(path)
    body = {"files": dict(sorted(files.items())), "trees": dict(sorted(trees.items())),
            "listed": dict(sorted(listed.items())),
            "env": {name: None if value is None else roots.value(value) for name, value in sorted(reads.env.items())},
            "commands": sorted({tuple(roots.value(word) for word in command) for command in reads.commands}),
            "tools": dict(sorted(tools.items()))}
    return {"format": FORMAT, "format_version": FORMAT_VERSION, "digest": digest_of(body), **body}


def covered(name: str, held: Mapping) -> bool:
    """Whether the input named `name` is in the record `held`: a file of it, or below a directory it
    read whole."""
    return name in held["files"] or any(name == tree or name.startswith(tree + "/") for tree in held["trees"])


def misses(reads: Reads, held: Mapping, roots: Roots) -> list[str]:
    """Each file and directory `reads` names that is neither a product nor in the record `held`
    (`covered`), by its path and its name: a read the digest would not move with."""
    out = []
    for path in sorted({*reads.files, *reads.trees}):
        name = roots.name(path)
        if name is not None and not _left_out(name) and not covered(name, held):
            out.append(f"{path} ({name})")
    return out


def recheck(held: Mapping, roots: Roots) -> tuple[str, list[str]]:
    """The digest a build in the directories `roots` would state if it read what the record `held`
    says its build read, with the environment and tools recorded, and the names of the inputs
    whose word moved. A record of another format, or one whose digest is not of its own inputs, is
    refused."""
    if held.get("format") != FORMAT or held.get("format_version") != FORMAT_VERSION:
        raise InputError(f"the record is not of format {FORMAT} {FORMAT_VERSION}")
    if digest_of(held) != held.get("digest"):
        raise InputError("the record's digest is not the digest of its own inputs")
    files = {name: file_word(roots.path(name)) for name in held["files"]}
    trees = {name: tree_word(roots.path(name), roots, word.startswith(PACKAGE_WORD))
             for name, word in held["trees"].items()}
    listed = {name: listing_word(roots.path(name)) for name in held["listed"]}
    moved = sorted(name for part, now in (("files", files), ("trees", trees), ("listed", listed))
                   for name, word in now.items() if held[part][name] != word)
    return digest_of({"files": files, "trees": trees, "listed": listed, "env": held["env"],
                      "commands": held["commands"], "tools": held["tools"]}), moved


# ---------------------------------------------------------------------------
# Selftest
# ---------------------------------------------------------------------------


def _refused(call: object) -> bool:
    try:
        call()  # type: ignore[operator]
    except InputError:
        return True
    return False


def selftest() -> int:
    failures: list[str] = []

    def expect(label: str, condition: bool) -> None:
        print(f"  {'ok  ' if condition else 'FAIL'} {label}")
        if not condition:
            failures.append(label)

    said = parse_dep_info(
        "/t/deps/liba-0123456789abcdef.rlib: src/lib.rs src/b\\ c.rs /o/gen.rs\n\n"
        "/t/deps/a-0123456789abcdef.d: src/lib.rs src/b\\ c.rs /o/gen.rs\n\n"
        "src/lib.rs:\nsrc/b\\ c.rs:\n/o/gen.rs:\nsrc/only_listed.rs:\n\n"
        "# env-dep:OUT_DIR=/o\n# env-dep:WZ_X\n# env-dep:A\\nB=1\\\\2\n# checksum:sha256=00 file_len:1 src/lib.rs\n")
    # Red when an output's line is read as inputs only, or an input line is passed over.
    expect("a dep-info names the files it was written for, each file read once, a space inside a path kept, "
           "and each variable read with its value or none",
           said.outputs == ("/t/deps/liba-0123456789abcdef.rlib", "/t/deps/a-0123456789abcdef.d")
           and said.files == ("src/lib.rs", "src/b c.rs", "/o/gen.rs", "src/only_listed.rs")
           and said.env == {"OUT_DIR": "/o", "WZ_X": None, "A\nB": "1\\2"})
    windows_said = parse_dep_info("C:\\t\\deps\\a.d: C:\\w\\src\\lib.rs\n\nC:\\w\\src\\lib.rs:\n")
    expect("a drive's colon is no target's end",
           windows_said.files == ("C:\\w\\src\\lib.rs",) and windows_said.outputs == ("C:\\t\\deps\\a.d",))
    expect("a dep-info line with no target is refused", _refused(lambda: parse_dep_info("no target here\n")))

    paths, names = script_declarations("cargo:rerun-if-changed=build.rs\ncargo::rerun-if-changed=../v\n"
                                       "cargo:rerun-if-env-changed=WZ_LIMIT_X\ncargo::rerun-if-env-changed=TARGET\n"
                                       "cargo:rustc-cfg=x\nnot a declaration\ncargo:rerun-if-changed=build.rs\n")
    expect("a build script's declarations are read in both spellings, each once, and nothing else",
           paths == ["build.rs", "../v"] and names == ["WZ_LIMIT_X", "TARGET"])

    def artifact(name: str, filenames: list[str], **more: object) -> dict:
        return {"reason": "compiler-artifact", "target": {"name": name, "kind": ["lib"]},
                "filenames": filenames, **more}

    hashed = "0123456789abcdef"

    roots = Roots.of([("checkout", "/w"), ("workspace", "/w"), ("target", "/w/target"), ("cargo-home", "/h/.cargo"),
                      ("sysroot", "/r"), ("rustc", "/rustc/abc")], ["/w/out"], windows=False)
    expect("a path is named by the deepest directory of the build it lies under, a product by none, one under "
           "none whole under the host",
           roots.name("/w/crates/a/src/lib.rs") == "checkout/crates/a/src/lib.rs"
           and roots.name("/w/crates/a/../../out/a/gen.rs") is None
           and roots.name("/w/target/x/out/gen.rs") is None
           and roots.name("/h/.cargo/registry/src/i/x-1/src/lib.rs") == "cargo-home/registry/src/i/x-1/src/lib.rs"
           and roots.name("/etc/x.toml") == "host/etc/x.toml"
           and roots.name("/wide/x") == "host/wide/x")
    expect("a name is the path it stands for, in the build of another place too",
           roots.path("checkout/crates/a/src/lib.rs") == "/w/crates/a/src/lib.rs"
           and roots.path("host/etc/x.toml") == "/etc/x.toml"
           and Roots.of([("checkout", "/v")], windows=False).path("checkout/a") == "/v/a")
    win = Roots.of([("checkout", "C:\\W"), ("target", "C:\\W\\target")], windows=True)
    expect("a Windows path is named with either separator and no case, a verbatim one as its plain name",
           win.name("c:/w/Crates\\a\\lib.rs") == "checkout/Crates/a/lib.rs"
           and win.name("\\\\?\\C:\\W\\crates\\a.rs") == "checkout/crates/a.rs"
           and win.name("C:\\W\\TARGET\\x") is None
           and win.name("D:\\x\\y.h") == "host/D:/x/y.h" and win.path("host/D:/x/y.h") == "D:\\x\\y.h"
           and win.value("c:\\w\\target\\pico\\r.args") == PRODUCT_WORD
           and win.value("C:/W/crates") == "{checkout}/crates")
    expect("a second directory of one role takes an ordinal, and a virtual root is none",
           Roots.of([("workspace", "/a"), ("workspace", "/b"), ("rustc", "/rustc/x")], windows=False).inputs
           == (("workspace", "/a"), ("workspace2", "/b")))
    expect("a relative path is refused", _refused(lambda: roots.name("src/lib.rs")))
    expect("a name of a role the build has no directory of is refused", _refused(lambda: roots.path("artifacts/x")))
    expect("a value names the build's directories by their roles and a product's path by one word",
           roots.value("/w/crates/a") == "{checkout}/crates/a"
           and roots.value("--x=/w/target/pico/r-0123.args other") == "--x={product} other"
           and roots.value("/h/.cargo") == "{cargo-home}" and roots.value("/wide/x") == "/wide/x")

    with tempfile.TemporaryDirectory() as tmp:
        base = pathlib.Path(tmp)

        def lay_out(top: pathlib.Path, replayed: bool = False) -> tuple[Roots, CargoRun, dict[str, str]]:
            """A cross build of a workspace laid out as cargo 1.100 leaves it (each unit's files and
            dep-info in a directory of its own, a build script's run beside its OUT_DIR; the units of the
            host in the profile's directory, the target's under its triple), with one unit and one run
            in the layout before it: a member with a module, a source generated in the tree and a build
            script that reads a vendored directory and a variable, a dynamic library and a program cargo
            copied up (one as a hard link, one as a copy), a registry package, a member whose build
            script declares nothing, and a library built for the host as a build-dependency, which reads
            what its own build script generates. `replayed`: that library's compile is one a compiler
            cache gives back, made with another target directory, and its dep-info names that one."""
            w, home, t = top / "w", top / "home" / ".cargo", top / "w" / "target"
            elsewhere = top / "worker" / "target"
            sources = {
                "Cargo.toml": "[workspace]\n", "Cargo.lock": "# lock\n", "docs/notes.md": "notes\n",
                "crates/a/Cargo.toml": "[package]\nname = \"a\"\n", "crates/a/src/lib.rs": "mod b;\n",
                "crates/a/src/b.rs": "// b\n", "crates/a/build.rs": "// reads vendor\n",
                "crates/a/src/dll.rs": "// the dynamic library\n", "crates/a/src/bin/tool.rs": "// the program\n",
                "crates/a/csrc/glue.c": "// compiled by the build script\n",
                "crates/a/README.md": "a\n", "vendor/v/x.h": "#define X 1\n", "vendor/v/sub/y.h": "#define Y 1\n",
                "out/a/gen.rs": "// generated in the tree\n",
                "crates/s/Cargo.toml": "[package]\nname = \"s\"\n", "crates/s/src/lib.rs": "// s\n",
                "crates/s/build.rs": "// declares nothing\n", "crates/s/data.txt": "read by the script\n",
                "crates/s/inner/Cargo.toml": "[package]\nname = \"inner\"\n", "crates/s/inner/x.rs": "// nested\n",
                "crates/h/Cargo.toml": "[package]\nname = \"h\"\n", "crates/h/src/lib.rs": "// h\n",
                "crates/h/flags.txt": "-x\n", "crates/h/build.rs": "// generates bindings\n",
                ".cargo/config.toml": "[build]\n", "rust-toolchain.toml": "[toolchain]\n",
            }
            for rel, text in sources.items():
                (w / rel).parent.mkdir(parents=True, exist_ok=True)
                (w / rel).write_text(text, encoding="utf-8")
            registry = home / "registry" / "src" / "i" / "r-1.0.0"
            (registry / "src").mkdir(parents=True)
            (registry / "src" / "lib.rs").write_text("// r\n", encoding="utf-8")
            (registry / "Cargo.toml").write_text("[package]\nname = \"r\"\n", encoding="utf-8")
            host, profile = t / "rel", t / "x86_64-pc-windows-msvc" / "rel"

            def unit(directory: pathlib.Path, crate: str, made: list[str], reads: list[str],
                     env: tuple[str, ...] = (), cached: bool = False) -> list[str]:
                """A unit's files and the dep-info rustc writes beside them, which names each; `cached`:
                written by its compile in `elsewhere`, every path of the target directory named there."""
                directory.mkdir(parents=True, exist_ok=True)
                for name in made:
                    (directory / name).write_bytes(str(directory / name).encode())
                written = [str(directory / crate) + ".d", *(str(directory / name) for name in made)]
                text = ("".join(f"{out}: {' '.join(reads)}\n\n" for out in written)
                        + "".join(f"{read}:\n" for read in reads) + "\n" + "".join(f"# env-dep:{e}\n" for e in env))
                (directory / f"{crate}.d").write_text(text.replace(str(t), str(elsewhere)) if cached else text,
                                                      encoding="utf-8")
                return [str(directory / name) for name in made]

            h_run = host / "build" / "h" / "6666666666666666"
            (h_run / "out").mkdir(parents=True)
            (h_run / "out" / "bindings.rs").write_text("// generated\n", encoding="utf-8")
            (h_run / "run").mkdir()
            (h_run / "run" / "stdout").write_text("cargo:rerun-if-changed=build.rs\n", encoding="utf-8")
            h_script = unit(host / "build" / "h" / "7777777777777777" / "out", "build_script_build",
                            ["build_script_build"], ["crates/h/build.rs"])
            h_lib = unit(host / "build" / "h" / hashed / "out", f"h-{hashed}",
                         [f"libh-{hashed}.rlib", f"libh-{hashed}.rmeta"],
                         ["crates/h/src/lib.rs", "crates/h/src/../flags.txt", f"{h_run}/out/bindings.rs"],
                         (f"OUT_DIR={h_run}/out",), cached=replayed)
            a_run = host / "build" / "a" / "3333333333333333"
            (a_run / "out").mkdir(parents=True)
            (a_run / "out" / "made.rs").write_text("// made by the script\n", encoding="utf-8")
            (a_run / "run").mkdir()
            (a_run / "run" / "stdout").write_text(
                "cargo:rerun-if-changed=build.rs\ncargo:rerun-if-changed=../../vendor/v\n"
                "cargo:rerun-if-env-changed=WZ_LIMIT_X\n", encoding="utf-8")
            (a_run / "run" / "root-output").write_text(str(a_run / "out"), encoding="utf-8")
            a_lib = unit(profile / "build" / "a" / hashed / "out", f"a-{hashed}",
                         [f"liba-{hashed}.rlib", f"liba-{hashed}.rmeta"],
                         ["crates/a/src/lib.rs", "crates/a/src/b.rs", f"{w}/crates/a/../../out/a/gen.rs",
                          f"{a_run}/out/made.rs"],
                         (f"OUT_DIR={a_run}/out", f"CARGO_MANIFEST_DIR={w}/crates/a"))
            a_script = unit(host / "build" / "a" / "2222222222222222" / "out", "build_script_build",
                            ["build_script_build"], ["crates/a/build.rs"])
            dll = unit(profile / "build" / "a" / "4444444444444444" / "out", "a_dll", ["a_dll.dll"],
                       ["crates/a/src/dll.rs", "crates/a/csrc"], ("WZ_DLL_NAME=a",))[0]
            os.link(dll, profile / "a_dll.dll")
            # An earlier build's library of the same bytes, which a match by bytes alone would take.
            earlier = profile / "build" / "a" / "0000000000000000" / "out"
            unit(earlier, "a_dll", ["a_dll.dll"], ["crates/a/src/dll.rs"])
            shutil.copyfile(dll, earlier / "a_dll.dll")
            (profile / "a_dll.pdb").write_bytes(b"symbols cargo copied up too")
            tool = unit(profile / "build" / "a" / "5555555555555555" / "out", "tool", ["tool"],
                        ["crates/a/src/bin/tool.rs"])[0]
            shutil.copyfile(tool, profile / "tool")
            # A C compiler's dependency file in a build script's OUT_DIR is no dep-info of rustc's.
            (a_run / "out" / "x.d").write_text("x.o: x.c \\\n  x.h\n", encoding="utf-8")
            r_lib = unit(profile / "deps", f"r-{hashed}", [f"libr-{hashed}.rlib"], [f"{registry}/src/lib.rs"])
            s_lib = unit(profile / "build" / "s" / hashed / "out", f"s-{hashed}", [f"libs-{hashed}.rlib"],
                         ["crates/s/src/lib.rs"])
            s_run = host / "build" / f"s-{hashed}"
            (s_run / "out").mkdir(parents=True)
            (s_run / "output").write_text("cargo:rustc-cfg=x\n", encoding="utf-8")
            a_id, s_id = f"path+file://{w}/crates/a#a@0.1.0", f"path+file://{w}/crates/s#s@0.1.0"
            a_manifest = f"{w}/crates/a/Cargo.toml"
            h_id, h_manifest = f"path+file://{w}/crates/h#h@0.1.0", f"{w}/crates/h/Cargo.toml"
            report = "\n".join(json.dumps(m) for m in (
                artifact("build-script-build", h_script, package_id=h_id, manifest_path=h_manifest),
                {"reason": "build-script-executed", "package_id": h_id, "out_dir": str(h_run / "out")},
                artifact("h", h_lib, package_id=h_id, manifest_path=h_manifest),
                artifact("build-script-build", a_script, package_id=a_id, manifest_path=a_manifest),
                {"reason": "build-script-executed", "package_id": a_id, "out_dir": str(a_run / "out")},
                artifact("a", a_lib, package_id=a_id, manifest_path=a_manifest),
                artifact("a_dll", [str(profile / "a_dll.dll"), str(profile / "a_dll.pdb")], package_id=a_id,
                         manifest_path=a_manifest),
                artifact("tool", [str(profile / "tool")], package_id=a_id, manifest_path=a_manifest),
                artifact("r", r_lib, package_id="registry+x#r@1.0.0", manifest_path=f"{registry}/Cargo.toml",
                         fresh=True),
                artifact("s", s_lib, package_id=s_id, manifest_path=f"{w}/crates/s/Cargo.toml"),
                {"reason": "build-script-executed", "package_id": s_id, "out_dir": str(s_run / "out")},
                {"reason": "build-finished", "success": True}))
            run = CargoRun("cargo said this first\n" + report,
                           ("cargo", "rustc", "--config", ".cargo/config.toml", "--config", "x.y = 1",
                            "--manifest-path", str(w / "crates" / "a" / "Cargo.toml"), "--target-dir", str(t)),
                           str(w), {"WZ_LIMIT_X": "4", "CARGO_HOME": str(home), "PATH": "/bin"}, str(w))
            here = Roots.of([("checkout", str(w)), ("target", str(t)), ("cargo-home", str(home))], windows=False)
            return here, run, {"rustc": "rustc 1.0 (x)", "target": "x"}

        def made(here: Roots, run: CargoRun, tools: dict[str, str], env: Mapping[str, str] | None = None) -> dict:
            if env is not None:
                run = CargoRun(run.report, run.command, run.cwd, env, run.workspace_root)
            reads = run_reads(run, here)
            reads.env.update(reaching_env(run.env))
            return record(reads, here, tools)

        here, run, tools = lay_out(base / "one")
        w = pathlib.Path(run.workspace_root)
        first = made(here, run, tools)
        measured = dep_info_reads(run, windows=False)
        # Red when a read is named as a product, or a directory a build script reads is not held whole.
        expect("the record holds every file and directory the build's dep-info and build scripts name, no "
               f"product among them ({misses(measured, first, here)})",
               misses(measured, first, here) == []
               and {"checkout/crates/a/src/lib.rs", "checkout/crates/a/src/b.rs", "checkout/out/a/gen.rs",
                    "checkout/crates/a/src/dll.rs", "checkout/crates/a/src/bin/tool.rs",
                    "checkout/crates/a/build.rs", "cargo-home/registry/src/i/r-1.0.0/src/lib.rs",
                    "checkout/crates/s/src/lib.rs", "checkout/Cargo.lock", "checkout/.cargo/config.toml",
                    "checkout/rust-toolchain.toml", "cargo-home/config.toml", "checkout/crates/h/src/lib.rs",
                    "checkout/crates/h/flags.txt", "checkout/crates/h/build.rs"} <= set(first["files"])
               and set(first["trees"]) == {"checkout/vendor/v", "checkout/crates/s", "checkout/crates/a/csrc"}
               and not any(name.startswith(HOST + "/") or "made.rs" in name or "bindings.rs" in name
                           for name in first["files"]))
        expect("the cargo home's configuration counts where it is not, a directory of the build's",
               first["files"]["cargo-home/config.toml"] == ABSENT)
        expect("the variables read are the record's, a product's path and the build's directories named",
               first["env"]["OUT_DIR"] == PRODUCT_WORD and first["env"]["CARGO_MANIFEST_DIR"] == "{checkout}/crates/a"
               and first["env"]["WZ_LIMIT_X"] == "4" and first["env"]["CARGO_HOME"] == "{cargo-home}"
               and "PATH" not in first["env"])
        lacking = {**first, "files": {k: v for k, v in first["files"].items() if k != "checkout/crates/a/src/b.rs"},
                   "trees": {k: v for k, v in first["trees"].items() if k != "checkout/vendor/v"}}
        expect("a file or a directory the build read that the record lacks is a miss, by its path and its name",
               misses(measured, lacking, here) == [f"{w}/crates/a/src/b.rs (checkout/crates/a/src/b.rs)",
                                                    f"{w}/vendor/v (checkout/vendor/v)"])

        (w / "docs" / "notes.md").write_text("notes, changed\n", encoding="utf-8")
        (w / "docs" / "more.md").write_text("a new document\n", encoding="utf-8")
        (w / "crates" / "a" / "README.md").write_text("a, changed\n", encoding="utf-8")
        (w / "target" / "rel" / "build" / "a" / "3333333333333333" / "out" / "made.rs").write_text(
            "// again\n", encoding="utf-8")
        expect("a change of a document, of a file no crate reads and of a product leaves the digest",
               made(here, run, tools)["digest"] == first["digest"])
        expect("the tree as it is rechecks to the digest it was recorded with, nothing moved",
               recheck(first, here) == (first["digest"], []))

        moves: dict[str, str] = {}
        rechecked: dict[str, tuple[str, list[str]]] = {}
        read_whole = {"vendor/v/sub/y.h": "checkout/vendor/v", "crates/s/data.txt": "checkout/crates/s"}
        for rel in ("crates/a/src/lib.rs", "crates/a/src/b.rs", "out/a/gen.rs", "crates/a/build.rs",
                    "crates/h/flags.txt", "vendor/v/sub/y.h", "crates/s/data.txt", "Cargo.lock", "crates/a/Cargo.toml",
                    ".cargo/config.toml", "rust-toolchain.toml"):
            before = (w / rel).read_text(encoding="utf-8")
            (w / rel).write_text(before + "// moved\n", encoding="utf-8")
            moves[rel] = made(here, run, tools)["digest"]
            rechecked[rel] = recheck(first, here)
            (w / rel).write_text(before, encoding="utf-8")
        (w / "vendor" / "v" / "new.h").write_text("// a new header\n", encoding="utf-8")
        moves["a file added to a directory read whole"] = made(here, run, tools)["digest"]
        (w / "vendor" / "v" / "new.h").unlink()
        home = pathlib.Path(run.env["CARGO_HOME"])
        registry_lib = home / "registry" / "src" / "i" / "r-1.0.0" / "src" / "lib.rs"
        registry_lib.write_text("// r, changed\n", encoding="utf-8")
        moves["a registry source"] = made(here, run, tools)["digest"]
        registry_lib.write_text("// r\n", encoding="utf-8")
        (home / "config.toml").write_text("[net]\n", encoding="utf-8")
        moves["the cargo home's configuration"] = made(here, run, tools)["digest"]
        (home / "config.toml").unlink()
        moves["a variable a build script reads"] = made(here, run, tools, {**run.env, "WZ_LIMIT_X": "5"})["digest"]
        moves["a setting that reaches the code"] = made(here, run, tools, {**run.env, "RUSTFLAGS": "-C x"})["digest"]
        unread = made(here, run, tools, {**run.env, "WZ_JOBS": "3", "WZ_LIMIT_Y": "9", "PATH": "/other"})["digest"]
        moves["the compiler"] = made(here, run, {**tools, "rustc": "rustc 1.1 (y)"})["digest"]
        moves["a feature of the command"] = made(here, CargoRun(run.report, (*run.command, "--features", "x"), run.cwd,
                                                             run.env, run.workspace_root), tools)["digest"]
        (w / "crates" / "s" / "inner" / "x.rs").write_text("// nested, changed\n", encoding="utf-8")
        nested = made(here, run, tools)["digest"]
        expect("each read file, directory, variable and tool moves the digest, each its own way, and with all "
               f"put back it is the first again ({sorted(k for k, v in moves.items() if v == first['digest'])})",
               len({first["digest"], *moves.values()}) == 1 + len(moves) and nested == first["digest"])
        expect("a variable no crate, build script or compiler reads leaves the digest", unread == first["digest"])
        # Red when a recheck reads an input otherwise than the build's record did.
        expect("a recheck of a tree with one read file changed gives the digest its build would and names it",
               all(rechecked[rel] == (moves[rel], [read_whole.get(rel, "checkout/" + rel)]) for rel in rechecked))

        other_here, other_run, _ = lay_out(base / "another" / "place")
        elsewhere = made(other_here, other_run, tools)
        expect("one tree built in two places has one digest and one record",
               elsewhere["digest"] == first["digest"] and elsewhere["files"] == first["files"]
               and elsewhere["env"] == first["env"])
        expect("a record is read in another place's tree as there", recheck(first, other_here) == (first["digest"], []))

        profile, host = w / "target" / "x86_64-pc-windows-msvc" / "rel", w / "target" / "rel"
        infos = DepInfos(run.workspace_root, windows=False)
        # Red when a file is looked for by a name or a place of cargo's layout, not by the dep-info that names it.
        expect("a unit's dep-info is the one in its files' own directory that names them, in the layout of "
               "cargo 1.100 and the one before it",
               infos.of(str(profile / "build" / "a" / hashed / "out" / f"liba-{hashed}.rmeta"))
               == str(profile / "build" / "a" / hashed / "out" / f"a-{hashed}.d")
               and infos.of(str(profile / "deps" / f"libr-{hashed}.rlib")) == str(profile / "deps" / f"r-{hashed}.d"))
        # Red when a file cargo copied up is looked for beside the copy alone, or a link by its bytes.
        expect("a file cargo copied up is found by the dep-info naming the file it copies, a hard link or the "
               "same bytes, and a file no dep-info names, or one of other bytes, by none",
               infos.of(str(profile / "a_dll.dll"))
               == str(profile / "build" / "a" / "4444444444444444" / "out" / "a_dll.d")
               and infos.of(str(profile / "tool"))
               == str(profile / "build" / "a" / "5555555555555555" / "out" / "tool.d")
               and infos.of(str(profile / "a_dll.pdb")) is None and infos.of(str(profile / "absent")) is None)
        expect("a C compiler's dependency file in an OUT_DIR is passed over, not refused",
               infos.info(str(host / "build" / "a" / "3333333333333333" / "out" / "x.d")) is None)
        # Red when a directory a dep-info names is opened as a file, which no system reads as one.
        expect("a directory a dep-info names, as cargo's names a build script's declaration, is read whole",
               f"{w}/crates/a/csrc" in measured.trees and f"{w}/crates/a/csrc" not in measured.files)
        expect("what a copied-up library and program read is the build's, a variable among it",
               {f"{w}/crates/a/src/dll.rs", f"{w}/crates/a/src/bin/tool.rs"} <= measured.files
               and measured.env.get("WZ_DLL_NAME") == "a")

        h_unit = host / "build" / "h" / hashed / "out"
        # Red when a host unit is looked for under the target's triple, or the target's beside the host's.
        expect("in a cross build a unit of the host is found in the profile's directory and one of the target "
               "under its triple",
               infos.of(str(h_unit / f"libh-{hashed}.rlib")) == str(h_unit / f"h-{hashed}.d")
               and infos.of(str(host / "build" / "a" / "2222222222222222" / "out" / "build_script_build"))
               == str(host / "build" / "a" / "2222222222222222" / "out" / "build_script_build.d"))

        cached_here, cached_run, _ = lay_out(base / "cached", replayed=True)
        cached_w = pathlib.Path(cached_run.workspace_root)
        cached_unit = cached_w / "target" / "rel" / "build" / "h" / hashed / "out"
        given_back = DepInfos(cached_run.workspace_root, windows=False).info(str(cached_unit / f"h-{hashed}.d"))
        # Red when a dep-info's paths are read as the place its compile ran at, not where it lies.
        expect("a dep-info a compiler cache gave back from a compile in another target directory names its "
               "files, and what the compile read there, where they lie here",
               given_back is not None
               and str(cached_unit / f"libh-{hashed}.rlib") in given_back.outputs
               and f"{cached_w}/target/rel/build/h/6666666666666666/out/bindings.rs" in given_back.files
               and given_back.env.get("OUT_DIR") == f"{cached_w}/target/rel/build/h/6666666666666666/out"
               and "crates/h/src/../flags.txt" in given_back.files)
        cached_reads = dep_info_reads(cached_run, windows=False)
        try:
            cached = made(cached_here, cached_run, tools)
        except InputError as err:
            cached = {"refused": str(err)}
        expect("a build whose unit a compiler cache gave back has the record of the same build compiled in place "
               f"({cached_reads.findings})",
               cached_reads.findings == [] and cached.get("digest") == first["digest"]
               and cached.get("files") == first["files"] and cached.get("env") == first["env"])
        stray = cached_w / "target" / "rel" / "build" / "q" / hashed / "out"
        stray.mkdir(parents=True)
        (stray / "libq.rlib").write_bytes(b"q")
        (stray / "q.d").write_text("/nowhere/libq.rlib: crates/q.rs\n\ncrates/q.rs:\n", encoding="utf-8")
        (stray / "c.d").write_text("x.o: x.c \\\n  x.h\n", encoding="utf-8")
        lost = dep_info_reads(CargoRun(json.dumps(artifact("q", [str(stray / "libq.rlib")])), ("cargo",),
                                       str(cached_w), {}, str(cached_w)), windows=False)
        # Red when the finding names the unit's files alone, not what the dep-info beside them names.
        expect("a unit whose dep-info names neither its own nor its files' place is a finding that names "
               "that dep-info and what it names",
               len(lost.findings) == 1 and f"{stray}/q.d names /nowhere/libq.rlib" in lost.findings[0]
               and f"{stray}/c.d is no dep-info of rustc's" in lost.findings[0])
        rooted = parse_dep_info("/out/h.d: src/lib.rs\n\n/out/libh.rlib: src/lib.rs\n\n/r/gen.rs:\n")
        # Red when a compile's place is read from an entry that shares every component with where it lies.
        expect("a dep-info whose own entry is all of the end of where it lies names no other place, and is as "
               "it is", relocated(rooted, "/w/out/h.d", "/w", windows=False) == rooted)

        gone = CargoRun(run.report.replace(f"liba-{hashed}", "liba-fedcba9876543210"), run.command, run.cwd,
                        run.env, run.workspace_root)
        unknown = dep_info_reads(gone, windows=False)
        expect("a unit no dep-info names a file of is a finding, and its record is refused",
               len(unknown.findings) == 1 and "no dep-info" in unknown.findings[0]
               and _refused(lambda: record(unknown, here, tools)))
        silent = CargoRun(run.report + "\n" + json.dumps({"reason": "build-script-executed", "package_id":
                                                          f"path+file://{w}/crates/s#s@0.1.0",
                                                          "out_dir": str(profile / "nowhere" / "out")}),
                          run.command, run.cwd, run.env, run.workspace_root)
        quiet = dep_info_reads(silent, windows=False)
        expect("a build script whose run left nothing it printed in either layout's place is a finding",
               len(quiet.findings) == 1 and "left no output" in quiet.findings[0])
        expect("a record whose digest is not of its inputs, or of another format, is refused",
               _refused(lambda: recheck({**first, "digest": DIGEST_PREFIX + "0" * 64}, here))
               and _refused(lambda: recheck({**first, "format_version": 0}, here)))

        (w / ".git").mkdir()
        (w / ".git" / "HEAD").write_text("ref\n", encoding="utf-8")
        sys.path.insert(0, str(w / "crates"))
        try:
            with ReadLog() as log:
                (w / "crates" / "a" / "src" / "lib.rs").read_text(encoding="utf-8")
                (w / "written.txt").write_text("written\n", encoding="utf-8")
                os.listdir(w / "vendor" / "v")
                os.listdir(w / "crates")
                (profile / "deps" / f"r-{hashed}.d").read_text(encoding="utf-8")
                (w / ".git" / "HEAD").read_text(encoding="utf-8")
            (w / "Cargo.lock").read_text(encoding="utf-8")
            logged = log.reads(here)
        finally:
            sys.path.remove(str(w / "crates"))
        expect("the log holds a file read and a directory listed, and not a file written, a product, git's own, "
               "a directory the import system lists, or a read after it stopped",
               logged.files == {str(w / "crates" / "a" / "src" / "lib.rs")}
               and logged.listed == {str(w / "vendor" / "v")}
               and str(w / "Cargo.lock") not in log.opened)
        listed = record(Reads(listed={str(w / "vendor" / "v")}), here, {})
        (w / "vendor" / "v" / "z.h").write_text("// after\n", encoding="utf-8")
        expect("a directory listed moves the digest with its names",
               record(Reads(listed={str(w / "vendor" / "v")}), here, {})["digest"] != listed["digest"])

    print(f"build_inputs selftest: {'FAIL' if failures else 'OK'} ({len(failures)} failed)")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return selftest()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))
