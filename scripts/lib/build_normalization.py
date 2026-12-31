#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4562 (no register item) -- the one rule that keeps where and when a build ran out of its bytes.

## Why this exists

A lane that holds a binary to a committed byte figure compares one host's build with another's,
and two inputs that have nothing to do with the code move those bytes:

  * the build's absolute paths. rustc writes the path of a source into each panic `Location`, and a
    C compiler expands the file macro to it; both land in read-only data, which `size` counts as
    text. The checkout, the artifact root and the cargo home differ per host, so one commit
    measured differently on each host, by the length of its paths;
  * the time of the build, which the C date and time macros and CMake's timestamp write into
    the output.

Layer Q removed the first for rustc with flags of its own in `scripts/run-ci.sh`, and
`scripts/check-footprint.sh` re-asserted it on the binary with a second copy of the prefixes.
Layer C1cs used neither, so its figures carried the paths of whichever host built them. This
file is the rule, once: the lanes ask it for flags, for an environment and for a verdict on a
built file, and none of them spells a prefix of its own.

## The rule

Prefixes, and what each becomes:

    the checkout                          /wz
    the artifact root, when it is not
      the checkout                        /wz     (it mirrors the tree, so a generated path
                                                   reads /wz/<tree path> in both modes)
    the cargo home                        /cargo

The replacements are fixed and their LENGTH is part of every committed figure: changing one moves
every baseline.

rustc takes them as `--remap-path-prefix=FROM=TO`, a C compiler as `-ffile-prefix-map=FROM=TO`
(the macro, debug-info and profile maps in one). Both apply the LAST mapping that matches, so
the order on the command line is the precedence, and the longer prefix has to win: a prefix
that another one starts with is written after it. rustc matches whole directories and gcc
matches strings, so "starts with" is read as a string, which orders a nested directory (an
artifact root or a cargo home inside the checkout) and a sibling that shares a stem
(`/srv/tree` and `/srv/tree-out`) the way both compilers need. Prefixes no other one starts
with keep the order above, which is the order Layer Q has always passed.

A prefix is refused, with the reason, when it is not absolute, when it holds whitespace (cargo
splits `RUSTFLAGS` and the cc crate splits `CFLAGS` on whitespace, so the flag would arrive as
two words), when it holds `=` (gcc splits FROM=TO at the first one), and when two prefixes are
the same directory with different replacements. A trailing slash is dropped: gcc would otherwise
glue the replacement to the next component.

`SOURCE_DATE_EPOCH` is the commit time of the tree's HEAD (`git log -1 --format=%ct`). It is set
and not inherited: a value the caller exported would build one commit into different bytes, so a
hosted workflow does not name it (`--check-workflows`).

## Adding to an environment, never replacing it

cargo reads `CARGO_ENCODED_RUSTFLAGS` when it is present and `RUSTFLAGS` otherwise, and either
takes the place of the `rustflags` of a configuration file. The flags are appended to whichever
of the two cargo will read, after what the caller had: the caller's flags still apply, and for
the same prefix the later mapping, this one, wins. The only configuration-file `rustflags` of
this tree are the C libraries' own (`crates/.cargo/capi-*.toml`), named on a build's command line.

The cc crate reads four spellings of each C flags variable: with the target appended, with the
target appended in underscores, with a HOST or TARGET kind prefixed, and bare. The release this
tree locks joins all four; older releases took the first one set and ignored the rest. So the
flags are added to every spelling that is set, and the bare `CFLAGS` and `CXXFLAGS` are set
when they are not. CMake reads `CFLAGS` when it first configures a build directory.

## A measurement defines what reaches the code

`normalized_env` adds to its caller's environment, for a build that runs as its caller set it up.
A build whose bytes are measured runs in an environment the measuring gate defines:
`measured_env` first drops every setting cargo, rustc, the cc crate or CMake would read from the
caller and carry into the code, or into the choice of the program that writes it
(`codegen_setting`: the rustc and C flags in every spelling cargo and the cc crate read, cargo's
profile, incremental and target overrides, another compiler, a workspace wrapper). It then states
incremental compilation off (`MEASURED_INCREMENTAL`): dropping the caller's setting would leave
the choice to the host's cargo configuration, which the environment outranks. So one commit
measures to the same bytes wherever it is built, and what moves them is the tree and the toolchain
the reading names. A caching wrapper (`RUSTC_WRAPPER`) is kept: it hands back what the compiler
wrote. The settings the measurement then holds are named by `codegen_digest`, each path map by the
name it maps to and not by the host directory it maps from, and without the epoch, which is the
tree's: two hosts under this rule read one digest.

## The verdict on a built file

A file holds a prefix when the prefix's bytes occur anywhere in it. That is the judgment
`check-footprint.sh` made with `strings` and a fixed-string grep: a path is printable, so the
two agree, and a byte search needs no tool that can be absent.

## The packaging rule

A packaged library carries no path of the build at all, not even one mapped to `/wz`:
every source file the library is compiled from becomes a neutral name of its own (`SHIP_TO` and a
digest of its package and its path there, `ship_name`), so a location that survives in the file
names neither the host, nor the package, nor the file (owner, 2026-12-01;
docs/design/capi-library-build.md section 3.2). The names differ file by file because the
compiler's source map knows a file by the name it maps to: one name for every file had it read a
crate's modules as one file. The list is made from `cargo
metadata` of the build: every `.rs` file of every package the library reaches, under each
spelling the compiler reads it by (its absolute path; for a member under the workspace root, its
path relative to that root, which cargo hands the compiler; for the SCE-generated sources a
package includes, the path its includes spell through `..`; for a file a module names by its
`path` attribute, that path joined to the directory of each spelling of the file naming it, as the
compiler joins it, `..` kept, so a package that compiles another package's file reads it by a
spelling of its own and maps it to that file's one name), after the broad prefixes that catch
what no file names, each to the token of its role (`SHIP_ROLES`: `_checkout`, `_workspace`,
`_rustc`, ...), which names no host, user or package. So the rule is one to one, and `ShipNames`
reads a packaged library's paths back as the gate's rule writes them. A build that compiles the
standard library itself reads it from `rust-src` in the sysroot (`STD_SOURCE`), which is then the
directory `_rustc` stands for, so its sources have the names a prebuilt library's have. A remap compares leading
path components, so a file entry, written last, wins over the prefix that holds it. The list is thousands of flags, more than one environment variable
carries, so it is an argument file the compiler reads (`@FILE`), named by the digest of its text
so that cargo, which compares the flag and not the file, rebuilds when the list changes. The size
rule above is untouched: the packaging rule is for the C libraries' package builds, which the size
gate builds as they are packaged.

## Usage

    build_normalization.py --rustflags              the rustc flags, on one line
    build_normalization.py --cflags                 the C compiler flags, on one line
    build_normalization.py --env [--paths-only]     export lines for a shell to eval; with
                                                    --paths-only the epoch is left out, for a
                                                    build that takes its own build time as an
                                                    input (the Zephyr images' boot clock)
    build_normalization.py --check-binary FILE...   exit 1 when a file holds a prefix
    build_normalization.py --check-workflows        exit 1 when a workflow names the epoch
    build_normalization.py --ship-remap MANIFEST PACKAGE TARGET DIR
                                                    write the packaging rule's argument file and the
                                                    cargo configuration naming it into DIR, and
                                                    print the configuration's path
    build_normalization.py --selftest

`--repo-root`, `--artifacts` and `--cargo-home` say where the prefixes are, for a shell lane
that has resolved them already; otherwise the checkout is this file's, the artifact root is the
one `artifact_root.py` resolves, and the cargo home is cargo's own default. Exit 2 is a refusal,
with the reason on stderr.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import re
import shlex
import subprocess
import sys
import tempfile
from collections.abc import Callable, Mapping
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from artifact_root import ENV as ARTIFACT_ROOT_ENV  # noqa: E402  (the one rule of where products are)
from artifact_root import artifact_dir, artifact_root  # noqa: E402

#: The checkout this file belongs to.
CHECKOUT = pathlib.Path(__file__).resolve().parents[2]

#: What the checkout (and an artifact root) and the cargo home become.
WORKSPACE_TO = "/wz"
CARGO_TO = "/cargo"

EPOCH = "SOURCE_DATE_EPOCH"
RUSTFLAGS = "RUSTFLAGS"
ENCODED_RUSTFLAGS = "CARGO_ENCODED_RUSTFLAGS"
#: The bare C flags variables, set when they are not.
C_FLAGS = ("CFLAGS", "CXXFLAGS")
#: The other spellings the cc crate reads, added to when they are set.
_C_FLAGS_SPELLING = re.compile(r"^(?:(?:HOST|TARGET)_(?:CFLAGS|CXXFLAGS)|(?:CFLAGS|CXXFLAGS)_.+)$")
_SHELL_NAME = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")


class NormalizationError(ValueError):
    """A prefix or an environment this rule refuses; the message says why."""


@dataclass(frozen=True)
class Prefixes:
    workspace: str
    artifacts: str
    cargo_home: str

    def distinct(self) -> tuple[str, ...]:
        """Every prefix once, in the rule's order."""
        return tuple(dict.fromkeys((self.workspace, self.artifacts, self.cargo_home)))


def _clean(path: str, what: str) -> str:
    if not path:
        raise NormalizationError(f"the {what} is empty")
    if not path.startswith("/"):
        raise NormalizationError(f"the {what} {path!r} is not an absolute path, and a compiler "
                                 f"matches the absolute paths it was handed")
    if any(c.isspace() for c in path):
        raise NormalizationError(
            f"the {what} {path!r} holds whitespace: cargo splits RUSTFLAGS and the cc crate "
            f"splits CFLAGS on whitespace, so its mapping would reach the compiler as two words "
            f"and the path would stay in the binary. Build from a path without whitespace.")
    if "=" in path:
        raise NormalizationError(
            f"the {what} {path!r} holds '=': gcc splits a prefix map at its first '=', so the "
            f"mapping would name another directory. Build from a path without '='.")
    stripped = path.rstrip("/")
    if not stripped:
        raise NormalizationError(f"the {what} is the file system root, and mapping it would "
                                 f"rename every path")
    return stripped


def resolve_prefixes(env: Mapping[str, str] | None = None, *, repo_root: str | None = None,
                     artifacts: str | None = None, cargo_home: str | None = None) -> Prefixes:
    """The three prefixes: each argument given wins, and an absent one is resolved the way the
    build resolves it (the checkout of this file, the artifact root's one rule, cargo's home). The
    variables are read of `env`, else of this process's environment, each by its name: a program's
    key holds the variables it reads by name, and a whole environment read is none it can hold."""
    workspace = _clean(str(CHECKOUT) if repo_root is None else repo_root, "checkout")
    if artifacts is None:
        artifacts = str(artifact_root(None if env is None else dict(env), pathlib.Path(workspace)))
    if cargo_home is None:
        cargo_home = (os.environ if env is None else env).get("CARGO_HOME") or os.path.join(
            (os.environ if env is None else env).get("HOME") or os.path.expanduser("~"), ".cargo")
    return Prefixes(workspace, _clean(artifacts, "artifact root"), _clean(cargo_home, "cargo home"))


def mappings(p: Prefixes) -> list[tuple[str, str]]:
    """(FROM, TO) in command-line order: a prefix another one starts with comes first, since the
    last mapping that matches is the one both compilers apply."""
    entries = [(p.workspace, WORKSPACE_TO)]
    if p.artifacts != p.workspace:
        entries.append((p.artifacts, WORKSPACE_TO))
    entries.append((p.cargo_home, CARGO_TO))
    names = {WORKSPACE_TO: "the checkout or the artifact root", CARGO_TO: "the cargo home"}
    seen: dict[str, str] = {}
    for src, dst in entries:
        if seen.get(src, dst) != dst:
            raise NormalizationError(
                f"{names[seen[src]]} and {names[dst]} are the same directory, {src}: a path under "
                f"it cannot become both {seen[src]} and {dst}")
        seen[src] = dst
    unique = list(dict.fromkeys(entries))

    def starts_with_another(src: str) -> int:
        return sum(1 for other, _ in unique if other != src and src.startswith(other))

    return sorted(unique, key=lambda entry: starts_with_another(entry[0]))


def rustflags(p: Prefixes) -> list[str]:
    return [f"--remap-path-prefix={src}={dst}" for src, dst in mappings(p)]


def cflags(p: Prefixes) -> list[str]:
    return [f"-ffile-prefix-map={src}={dst}" for src, dst in mappings(p)]


def _git_env() -> dict[str, str]:
    # A hook exports GIT_DIR and GIT_INDEX_FILE for the repository it runs in; left in place they
    # would answer for that repository instead of the one named with -C.
    return {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


def source_date_epoch(repo_root: str | os.PathLike[str]) -> str:
    """The commit time of HEAD in the tree at `repo_root`, in seconds since the Unix epoch."""
    proc = subprocess.run(["git", "-C", str(repo_root), "log", "-1", "--format=%ct"],
                          capture_output=True, text=True, env=_git_env())
    value = proc.stdout.strip()
    if proc.returncode != 0 or not value.isdigit():
        raise NormalizationError(
            f"the commit time of HEAD in {repo_root} could not be read (git exited "
            f"{proc.returncode}: {proc.stderr.strip()[:200]}); a build whose bytes are measured "
            f"dates itself from its commit, so it needs one")
    return value


def _joined(have: str, flags: list[str]) -> str:
    have = have.strip()
    return " ".join([have, *flags]) if have else " ".join(flags)


def _added(base: Mapping[str, str], rust: list[str], c: list[str]) -> dict[str, str]:
    """`base` with `rust` after the rustc flags cargo reads and `c` after every C flags spelling
    (the module doc says how). `base` itself is not changed."""
    env = dict(base)
    if ENCODED_RUSTFLAGS in env:
        have = env[ENCODED_RUSTFLAGS]
        env[ENCODED_RUSTFLAGS] = "\x1f".join(([have] if have else []) + rust)
    else:
        env[RUSTFLAGS] = _joined(env.get(RUSTFLAGS, ""), rust)
    for name in sorted(env):
        if _C_FLAGS_SPELLING.match(name):
            env[name] = _joined(env[name], c)
    for name in C_FLAGS:
        env[name] = _joined(env.get(name, ""), c)
    return env


def normalized_env(base: Mapping[str, str], p: Prefixes, epoch: str | None) -> dict[str, str]:
    """The environment `base` with the flags added (the module doc says how) and the epoch set.
    An epoch of None leaves whatever `base` holds for it. `base` itself is not changed."""
    env = _added(base, rustflags(p), cflags(p))
    if epoch is not None:
        env[EPOCH] = epoch
    return env


#: Read from the environment by cargo, rustc, the cc crate or CMake and carried into the code a build
#: writes, or into the choice of the program that writes it (module doc, "A measurement defines
#: what reaches the code").
CODEGEN_NAMES = frozenset((
    RUSTFLAGS, ENCODED_RUSTFLAGS, "CARGO_BUILD_RUSTFLAGS", "CARGO_INCREMENTAL",
    "CARGO_BUILD_TARGET", "CARGO_BUILD_RUSTC", "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", "RUSTC",
    "RUSTC_WORKSPACE_WRAPPER", "RUSTC_BOOTSTRAP", "CC", "CXX", "CPPFLAGS", "LDFLAGS",
    "CRATE_CC_NO_DEFAULTS", *C_FLAGS))
_CODEGEN_SPELLING = re.compile(
    r"^(?:CARGO_PROFILE_[A-Z0-9_]+|CARGO_TARGET_[A-Z0-9_]+_(?:RUSTFLAGS|LINKER)"
    r"|(?:HOST|TARGET)_(?:CC|CXX|CFLAGS|CXXFLAGS|CPPFLAGS|LDFLAGS)"
    r"|(?:CC|CXX|CFLAGS|CXXFLAGS|CPPFLAGS|LDFLAGS)_.+)$")
# A path map's source: the host directory, which the digest of the settings leaves out.
_MAP_SOURCE = re.compile(r"^(--remap-path-prefix=|-ffile-prefix-map=)[^=]*=")


def codegen_setting(name: str) -> bool:
    """Whether the environment variable `name` reaches the code a build writes."""
    return name in CODEGEN_NAMES or _CODEGEN_SPELLING.match(name) is not None


#: Incremental compilation in a build whose bytes are measured: off, as the release profiles leave
#: it, but stated, since a host's cargo configuration may turn it on for any profile.
MEASURED_INCREMENTAL = "0"


def measured_env(base: Mapping[str, str], p: Prefixes, epoch: str | None) -> dict[str, str]:
    """`normalized_env` of `base` without the settings it would carry into the code
    (`codegen_setting`) and with incremental compilation `MEASURED_INCREMENTAL`: the
    environment of a build whose bytes are measured. `base` itself is not changed."""
    env = normalized_env({k: v for k, v in base.items() if not codegen_setting(k)}, p, epoch)
    env["CARGO_INCREMENTAL"] = MEASURED_INCREMENTAL
    return env


def codegen_digest(env: Mapping[str, str]) -> str:
    """The settings of `env` that reach the code (`codegen_setting`), as one SHA-256: each path
    map by the name it maps to, not the host directory it maps from, and the epoch left out."""
    lines = []
    for name in sorted(env):
        if codegen_setting(name):
            words = [_MAP_SOURCE.sub(r"\1=", w) for w in re.split(r"[\s\x1f]+", env[name]) if w]
            lines.append(name + "=" + " ".join(words))
    return hashlib.sha256("\n".join(lines).encode()).hexdigest()


def relocated_env(base: Mapping[str, str], directory: str, standing: str,
                  p: Prefixes) -> dict[str, str]:
    """`base`, an environment of `normalized_env` for `p`, in which a build made in the directory
    `directory` writes every path under it as a build made in `standing` would: the directory is
    mapped to what `standing` becomes under the rule. Builds that run at the same time each need a
    directory of their own, and without this map the name of that directory would be in their
    bytes, so one case measured in two directories would read two sizes. The map comes after the
    rule's, so it is the one that matches below `directory`. Refused when `standing` is under no
    prefix of the rule: the build would then read as a path of this host."""
    src, dst = relocated_mappings(directory, standing, p)[-1]
    return _added(base, [f"--remap-path-prefix={src}={dst}"], [f"-ffile-prefix-map={src}={dst}"])


def relocated_mappings(directory: str, standing: str, p: Prefixes) -> list[tuple[str, str]]:
    """`mappings` of `p` and, last, the map of `relocated_env`: `directory` to what `standing`
    becomes under the rule. Refused when `standing` is under no prefix of the rule."""
    src = _clean(directory, "build directory")
    stand = _clean(standing, "directory a build directory stands for")
    maps = mappings(p)
    if not any(stand.startswith(prefix) for prefix, _ in maps):
        raise NormalizationError(
            f"the directory {stand!r} is under none of the prefixes the rule maps, so a build "
            f"made in {src!r} and mapped to it would carry a path of this host")
    return [*maps, (src, _remapped(stand, maps))]


def env_lines(base: Mapping[str, str], env: Mapping[str, str]) -> list[str]:
    """The export lines that turn one environment into the other, for a shell to eval."""
    lines = []
    for name in sorted(env):
        if base.get(name) == env[name]:
            continue
        if not _SHELL_NAME.match(name):
            raise NormalizationError(
                f"{name} is set and a shell cannot export a variable of that name, so the flags "
                f"could not be added to it; set its spelling with underscores instead")
        lines.append(f"export {name}={shlex.quote(env[name])}")
    return lines


def leaked(data: bytes, p: Prefixes) -> list[str]:
    """The prefixes whose bytes occur in the data."""
    return [prefix for prefix in p.distinct() if prefix.encode() in data]


def check_binary(path: str | os.PathLike[str], p: Prefixes) -> list[str]:
    return leaked(pathlib.Path(path).read_bytes(), p)


def check_workflows(root: pathlib.Path) -> list[str]:
    """Every line of a hosted workflow that names the epoch."""
    findings = []
    workflows = root / ".github" / "workflows"
    for path in sorted([*workflows.glob("*.yml"), *workflows.glob("*.yaml")]):
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if EPOCH in line:
                findings.append(
                    f"{path.relative_to(root)}:{number}: names {EPOCH}, which "
                    f"scripts/lib/build_normalization.py sets from the commit for every build "
                    f"whose bytes are measured; a value set here would build one commit into "
                    f"different bytes on the hosted runner")
    return findings


def _remapped(path: str, maps: list[tuple[str, str]]) -> str:
    """What a compiler that applies the last matching mapping, by string, makes of a path."""
    for src, dst in reversed(maps):
        if path.startswith(src):
            return dst + path[len(src):]
    return path


# ---------------------------------------------------------------------------
# The packaging rule (module doc): no path of the build in a packaged library
# ---------------------------------------------------------------------------

#: What every source file of a packaged library becomes.
SHIP_TO = "_"
#: The packaging rule's broad prefixes by role, in the order `ship_prefixes` finds them. Each maps
#: to its role's token (`ship_role_token`), so a path no file entry names keeps which directory it
#: was under and the rule stays one to one, which `ShipNames` reads back. A role names no host,
#: user or package; every reader takes the roles from here.
SHIP_ROLES = ("checkout", "artifacts", "workspace", "target", "cargo-home", "sysroot", "rustc")
#: The role of the toolchain's virtual root `/rustc/<commit>`, under which its library sources keep
#: their public names (`shipped_names.toolchain_library`).
SHIP_TOOLCHAIN_ROLE = "rustc"
#: Where the `rust-src` component keeps, under the sysroot, the tree the toolchain's own build names
#: `/rustc/<commit>`: `library/core/src/lib.rs` is the same file under either. A build that compiles the
#: standard library itself (`-Z build-std`) reads it here, so this directory takes that role in it
#: (`ship_prefixes`).
STD_SOURCE = "/lib/rustlib/src/rust"
#: A name the rule gives a source file (`ship_name`), and a token it gives a broad prefix
#: (`ship_role_token`): no role is twelve hex digits, so the two never meet.
SHIP_NAME = re.compile(re.escape(SHIP_TO) + r"[0-9a-f]{12}")
SHIP_ROLE_TOKEN = re.compile(re.escape(SHIP_TO) + "(?:" + "|".join(SHIP_ROLES) + r")(?:[2-9]|[1-9][0-9]+)?")
#: Where a package's SCE-generated sources are, spelled from the package's directory as its
#: includes spell them (`concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/<package>", ...)`).
GENERATED_FROM_PACKAGE = ("..", "..", "out")
#: The stem of the argument file, which the digest of its text completes.
SHIP_ARGS_STEM = "wz-ship-remap-"
#: A module's file named by its `path` attribute, which the compiler joins to the directory of the
#: file naming it and does not fold: a package that compiles another package's file
#: (`#[path = "../../<package>/src/<file>"]`) has the compiler read it through its own directory and
#: `..`, a spelling no file of either package has.
#: The attribute alone or under `cfg_attr` (`#[cfg_attr(windows, path = "...")]`), whose file is a module of
#: the build exactly when its condition holds, and a file that is not there is left out the same way.
PATH_ATTRIBUTE = re.compile(r'#\[\s*(?:cfg_attr\s*\(.*?,\s*)?path\s*=\s*"([^"]+)"')
#: An out-of-line module, the file of which the compiler finds beside the file declaring it.
MOD_DECLARATION = re.compile(
    r"(?m)^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+(?:r#)?([A-Za-z_][A-Za-z0-9_]*)[ \t]*;")


def graph_packages(metadata: Mapping, root: str) -> list[dict]:
    """The packages of `metadata` (`cargo metadata --format-version 1`) the workspace member
    named `root` reaches through edges other than development ones, `root` first, each once."""
    packages = {p["id"]: p for p in metadata.get("packages", [])}
    start = [pid for pid in metadata.get("workspace_members", [])
             if packages.get(pid, {}).get("name") == root]
    if len(start) != 1:
        raise NormalizationError(f"{len(start)} workspace member(s) are named {root!r}, not one")
    resolve = metadata.get("resolve")
    if not resolve:
        raise NormalizationError("the metadata has no resolve, so the library's graph is unknown; "
                                 "read it without --no-deps")
    nodes = {node["id"]: node for node in resolve.get("nodes", [])}
    order: list[dict] = []
    seen: set[str] = set()
    todo = [start[0]]
    while todo:
        pid = todo.pop(0)
        if pid in seen or pid not in packages:
            continue
        seen.add(pid)
        order.append(packages[pid])
        for dep in nodes.get(pid, {}).get("deps", []):
            kinds = {kind.get("kind") for kind in dep.get("dep_kinds", [])}
            if not kinds or kinds - {"dev"}:
                todo.append(dep["pkg"])
    return order


def source_files(directory: pathlib.Path) -> list[pathlib.Path]:
    """Every `.rs` file under `directory`, in path order, not descending into a hidden directory,
    one named `target`, or the root of another package, which is listed as a package of its own."""
    found: list[pathlib.Path] = []
    for current, dirs, files in os.walk(directory):
        here = pathlib.Path(current)
        dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d != "target"
                         and not (here / d / "Cargo.toml").is_file())
        found += [here / name for name in sorted(files) if name.endswith(".rs")]
    return found


def _within(path: pathlib.Path, root: pathlib.Path) -> bool:
    try:
        path.relative_to(root)
    except ValueError:
        return False
    return True


def _owner(pkg: Mapping) -> str:
    return f"{pkg['name']} {pkg.get('version', '')}"


def _spelled_parent(spelling: str, sep: str) -> str:
    """The directory of `spelling` as the compiler takes it: the path before its last separator,
    `/` and, on a host whose separator is `\\`, that one too."""
    cut = max(spelling.rfind("/"), spelling.rfind("\\") if sep == "\\" else -1)
    return spelling[:cut] if cut >= 0 else ""


def _spelled_join(directory: str, relative: str, sep: str) -> str:
    """`relative` joined to `directory` as the compiler joins a `path` attribute: with the host's
    separator, nothing folded, and on a host whose separator is `\\` every `/` of the attribute
    read as one (rustc's module loader does so, since a verbatim path takes no mixed separators)."""
    if sep == "\\":
        relative = relative.replace("/", sep)
    if not directory:
        return relative
    return directory + ("" if directory.endswith(("/", sep)) else sep) + relative


def module_files(spelling: str, real: pathlib.Path, sep: str = os.sep) -> list[tuple[str, pathlib.Path]]:
    """The files the `path` attributes of the file `real`, which the compiler reads as `spelling`,
    name, and below each of them the files its own module tree names, each with the spelling the
    compiler reads it by: a `path` attribute joined to the directory of the file that holds it
    (`_spelled_join`), an out-of-line module of a file reached that way beside it, and one of that
    module's in a directory of the module's name. A file that is not there is no module of the build
    (an attribute in a comment, a module of another `cfg`) and is left out; a module inside an inline
    module is not followed, so a file of one is read by the check of the packaged file instead."""
    out: list[tuple[str, pathlib.Path]] = []
    seen: set[pathlib.Path] = set()

    def text(path: pathlib.Path) -> str:
        try:
            return path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            return ""

    def walk(spelled: str, path: pathlib.Path, children: tuple[str, pathlib.Path]) -> None:
        if path in seen:
            return
        seen.add(path)
        out.append((spelled, path))
        body = text(path)
        attached(spelled, path, body)
        for name in MOD_DECLARATION.findall(body):
            for rel, below in (((f"{name}.rs",), (name,)), ((name, "mod.rs"), (name,))):
                target = children[1].joinpath(*rel)
                if target.is_file():
                    named = _spelled_join(children[0], "/".join(rel), sep)
                    walk(named, target, (_spelled_join(children[0], "/".join(below), sep),
                                         children[1].joinpath(*below)))

    def attached(spelled: str, path: pathlib.Path, body: str) -> None:
        here = _spelled_parent(spelled, sep)
        for attribute in PATH_ATTRIBUTE.findall(body):
            if os.path.isabs(attribute):
                continue
            target = pathlib.Path(os.path.normpath(path.parent / attribute))
            if target.is_file():
                named = _spelled_join(here, attribute, sep)
                walk(named, target, (_spelled_parent(named, sep), target.parent))

    seen.add(real)
    attached(spelling, real, text(real))
    return out


def ship_sources(metadata: Mapping, root: str) -> list[tuple[str, str]]:
    """Every spelling under which the compiler reads a source file of the library `root`'s graph
    (module doc, the packaging rule), each once, in the order found, with the file's identity: its
    package's name and version and its path in the package (`ship_identity`), the same for every
    spelling of the file and on every host, and naming no host's directory. A file a module names by
    its `path` attribute (`module_files`) has the identity its own package gives it, whichever
    package compiles it; one under no package's directory, the including package's and the path
    from that package's directory."""
    workspace = pathlib.Path(metadata["workspace_root"])
    # The deepest directory first, so a package nested in another owns its own files.
    owners = sorted(((pathlib.Path(p["manifest_path"]).parent, p) for p in metadata.get("packages", [])),
                    key=lambda owned: len(owned[0].parts), reverse=True)

    def identity_of(target: pathlib.Path, pkg: Mapping, directory: pathlib.Path) -> str:
        for owned, owner in owners:
            if _within(target, owned):
                return ship_identity(_owner(owner), target.relative_to(owned))
        return ship_identity(_owner(pkg), pathlib.Path(os.path.relpath(target, directory)))

    out: dict[str, str] = {}
    for pkg in graph_packages(metadata, root):
        directory = pathlib.Path(pkg["manifest_path"]).parent
        for f in source_files(directory):
            identity = ship_identity(_owner(pkg), f.relative_to(directory))
            spellings = [str(f)]
            if pkg.get("source") is None and _within(directory, workspace):
                spellings.append(str(f.relative_to(workspace)))
            for spelling in spellings:
                out.setdefault(spelling, identity)
            for spelling in spellings:
                for named, target in module_files(spelling, f):
                    out.setdefault(named, identity_of(target, pkg, directory))
        generated = directory.joinpath(*GENERATED_FROM_PACKAGE, directory.name)
        if generated.is_dir():
            for f in source_files(generated):
                rel = f.relative_to(generated)
                identity = ship_identity(f"generated {directory.name}", rel)
                out.setdefault("/".join((str(directory), *GENERATED_FROM_PACKAGE, directory.name, *rel.parts)),
                               identity)
                out.setdefault(os.path.normpath(str(f)), identity)
    return list(out.items())


def ship_identity(owner: str, rel: pathlib.PurePath) -> str:
    """The identity of a source file: what owns it and its path there, as a POSIX path."""
    return f"{owner}:{rel.as_posix()}"


def ship_name(identity: str) -> str:
    """The neutral name a source file becomes: `SHIP_TO` and twelve hex digits of the digest of its
    identity. Every file its own name, since the compiler's source map knows a file by the name it
    maps to and two files of one name would be read as one; no name says the file, its package or
    the host."""
    return SHIP_TO + hashlib.sha256(identity.encode("utf-8")).hexdigest()[:12]


def ship_role_token(role: str, nth: int = 0) -> str:
    """What the `nth` (from 0) directory of `role` maps to: `SHIP_TO` and the role's word, and
    after the first its ordinal from 2, for a role a build has more than one directory of (the
    Windows package's workspaces). A role `SHIP_ROLES` does not hold is refused."""
    if role not in SHIP_ROLES:
        raise NormalizationError(f"{role!r} is no role of the packaging rule's broad prefixes "
                                 f"({', '.join(SHIP_ROLES)})")
    return SHIP_TO + role + ("" if nth == 0 else str(nth + 1))


def ship_prefixes(metadata: Mapping, env: Mapping[str, str] | None, sysroot: str | None,
                  rustc_commit: str | None, target_dir: str | None = None,
                  std_source: bool = False) -> list[tuple[str, str]]:
    """The broad prefixes of the packaging rule, for what no file entry names, each with its role
    (`SHIP_ROLES`): this checkout, the artifact root, the build's workspace and target directory
    (`target_dir`, the workspace's when not given), the cargo home, the toolchain's sysroot and its
    virtual root `/rustc/<commit>`. Each directory once, under the first role that names it.

    With `std_source` the build compiles the standard library from its source, and the directory of
    those sources (`STD_SOURCE`) is the first of the toolchain's role: they keep the public names a
    prebuilt library's have. Such a build links no prebuilt library, so no path is under the virtual
    root; it is the role's second directory and takes a token of its own, one token standing for one
    directory. A toolchain that states no sysroot then names no such directory, and is refused. The
    variables are read of `env`, else of this process's environment, each by its name
    (`resolve_prefixes`)."""
    if std_source and not sysroot:
        raise NormalizationError("the build compiles the standard library from its source, and the compiler "
                                 "stated no sysroot to find that source in")
    cargo_home = (os.environ if env is None else env).get("CARGO_HOME") or os.path.join(
        (os.environ if env is None else env).get("HOME") or (os.environ if env is None else env).get("USERPROFILE")
        or os.path.expanduser("~"), ".cargo")
    found = (("checkout", str(CHECKOUT)),
             ("artifacts", str(artifact_root(None if env is None else dict(env), CHECKOUT))),
             ("workspace", str(metadata["workspace_root"])),
             ("target", str(metadata["target_directory"]) if target_dir is None else target_dir),
             ("cargo-home", cargo_home), ("sysroot", sysroot or ""),
             (SHIP_TOOLCHAIN_ROLE, sysroot.rstrip("/\\") + STD_SOURCE if std_source and sysroot else ""),
             (SHIP_TOOLCHAIN_ROLE, f"/rustc/{rustc_commit}" if rustc_commit else ""))
    roles: dict[str, str] = {}
    for role, path in found:
        if path.rstrip("/\\"):
            roles.setdefault(path.rstrip("/\\"), role)
    return [(role, path) for path, role in roles.items()]


def ship_mappings(sources: list[tuple[str, str]], prefixes: list[tuple[str, str]],
                  name_of: Callable[[str], str] = ship_name) -> list[tuple[str, str]]:
    """(FROM, TO) in command-line order: the broad prefixes first (`ship_prefixes`: each with its
    role), one that another starts with before it, each to its role's token (`ship_role_token`;
    a directory named twice keeps its first role), then every file (`ship_sources`: each spelling
    with the file's identity), which no other entry starts with, so the file's own entry is the last
    that matches, to the name of its identity (`ship_name`). Every TO stands for one FROM's file
    or directory (`ShipNames`). A path the argument file cannot hold on one line, a role the rule
    has none of and two identities of one name are refused."""
    for path in [*(spelling for spelling, _ in sources), *(path for _, path in prefixes)]:
        if "\n" in path or "\r" in path:
            raise NormalizationError(f"the path {path!r} holds a line break, which an argument file "
                                     f"cannot carry as one argument")
    tokens: dict[str, str] = {}
    counts: dict[str, int] = {}
    for role, path in prefixes:
        if path not in tokens:
            tokens[path] = ship_role_token(role, counts.get(role, 0))
            counts[role] = counts.get(role, 0) + 1
    unique = list(tokens)
    # sorted, not list.sort: a key that reads the list it sorts sees it empty while the sort runs.
    broad = sorted(unique, key=lambda src: sum(1 for other in unique
                                               if other != src and src.startswith(other)))
    named: dict[str, str] = {}
    for _, identity in sources:
        name = name_of(identity)
        if named.setdefault(name, identity) != identity:
            raise NormalizationError(f"{named[name]} and {identity} both map to {name}; a source map "
                                     f"would read them as one file")
    files = [(src, name_of(identity)) for src, identity in dict(sources).items() if src not in tokens]
    return [(src, tokens[src]) for src in broad] + files


SHIP_ARG = "--remap-path-prefix="
#: A map of a name onto itself, which maps nothing. Cargo names a unit, and so its directory, its library
#: and the objects in that library, by the compiler's flags unless one of them opens with `SHIP_ARG`
#: (cargo 0.101, `has_remap_path_prefix`): it reads no argument file, so the file's own path, which lies in
#: the build's directory, would name them. It leaves out the arguments of a crate's own compile the same
#: way, so they need one too (`capi_library_build.cargo_command`). A unit whose flags moved is built again
#: all the same: cargo's fingerprint holds them all, and the file's name is the digest of its text.
SHIP_UNNAMED = f"{SHIP_ARG}{SHIP_TO}={SHIP_TO}"


def ship_args_text(maps: list[tuple[str, str]]) -> str:
    return "".join(f"{SHIP_ARG}{src}={dst}\n" for src, dst in maps)


def read_ship_args(text: str) -> list[tuple[str, str]]:
    """The maps of an argument file `ship_args_text` wrote, in its order. A TO holds no `=`, so
    each line splits at its last one; a line of another shape is refused."""
    maps = []
    for number, line in enumerate(text.splitlines(), 1):
        src, sep, dst = line[len(SHIP_ARG):].rpartition("=")
        if not line.startswith(SHIP_ARG) or not sep or not src or not dst:
            raise NormalizationError(f"line {number} of the packaging rule's argument file is no "
                                     f"{SHIP_ARG}FROM=TO: {line!r}")
        maps.append((src, dst))
    return maps


class ShipNames:
    """The packaging rule read back: what a path in a library built by it stands for, written as the
    gate's rule writes it (`mappings` of `prefixes`), so a reader of the packaged library's line
    tables reads the paths a build by the gate's rule holds. The rule is one to one: each file has
    a name of its own (`ship_mappings` refuses two identities of one name) and each broad prefix a
    token of its own (`ship_role_token`), so a name reads back as its file, by its absolute
    spelling folded, and a token as its directory, the rest of the path kept. A map whose TO is
    neither, a token of two directories and a name with no absolute spelling are refused. A build
    made in a directory of its own that stands for another (`relocated`, as `relocated_env` takes
    them) reads as a build made in the other, as under the gate's rule."""

    def __init__(self, maps: list[tuple[str, str]], prefixes: Prefixes,
                 relocated: tuple[str, str] | None = None) -> None:
        self._gate = mappings(prefixes) if relocated is None else relocated_mappings(*relocated, prefixes)
        self._roots: dict[str, str] = {}
        self._files: dict[str, str] = {}
        named: set[str] = set()
        for src, dst in maps:
            if SHIP_NAME.fullmatch(dst):
                named.add(dst)
                if os.path.isabs(src):
                    self._files.setdefault(dst, os.path.normpath(src))
            elif SHIP_ROLE_TOKEN.fullmatch(dst):
                if self._roots.setdefault(dst, src) != src:
                    raise NormalizationError(f"{dst} stands for both {self._roots[dst]} and {src}")
            else:
                raise NormalizationError(f"{dst!r} (for {src}) is no name or token of the packaging rule")
        relative = sorted(named - set(self._files))
        if relative:
            raise NormalizationError(f"{', '.join(relative)} name(s) no file by an absolute spelling")

    @classmethod
    def from_args(cls, path: pathlib.Path, prefixes: Prefixes) -> ShipNames:
        """The inverse of the argument file at `path` (`write_ship_args`)."""
        return cls(read_ship_args(path.read_text(encoding="utf-8")), prefixes)

    @staticmethod
    def rooted(path: str) -> bool:
        """Whether `path` is one the rule wrote whole, a file's name or a path under a token (or the
        bare `SHIP_TO` of a rule that had no tokens): absolute as an absolute path is, so a reader
        joins no directory before it."""
        first = re.split(r"[\\/]", path)[0]
        return bool(SHIP_NAME.fullmatch(first) or SHIP_ROLE_TOKEN.fullmatch(first) or first == SHIP_TO)

    def source(self, written: str) -> str:
        """`written`, a path of the packaged library (`rooted` ones joined to no directory), as the
        gate's rule writes it: a file's name is that file, a path under a token is under its
        directory, and a path the rule did not write is `written`. A name or a token this rule did
        not give, and a name inside a longer path, which the rule never writes, are refused by
        name: the reading is never placed nowhere."""
        parts = re.split(r"[\\/]", written)
        if len(parts) == 1 and SHIP_NAME.fullmatch(written):
            found = self._files.get(written)
            if found is None:
                raise NormalizationError(f"{written} is the name of no file of this build's packaging rule")
            return _remapped(found, self._gate)
        stray = next((part for part in parts if SHIP_NAME.fullmatch(part)), None)
        if stray is not None:
            raise NormalizationError(f"{written!r} holds the file name {stray} inside a longer path, "
                                     f"which the packaging rule never writes")
        if not self.rooted(written):
            return written
        root = self._roots.get(parts[0])
        if root is None:
            raise NormalizationError(f"{parts[0]} (in {written!r}) is no token of this build's packaging "
                                     f"rule (roles: {', '.join(SHIP_ROLES)})")
        return _remapped(root + written[len(parts[0]):], self._gate)


def write_ship_args(maps: list[tuple[str, str]], directory: pathlib.Path) -> pathlib.Path:
    """The argument file of `maps` in `directory`, named by the digest of its text."""
    text = ship_args_text(maps)
    digest = hashlib.sha256(text.encode("utf-8")).hexdigest()[:16]
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / f"{SHIP_ARGS_STEM}{digest}.args"
    path.write_text(text, encoding="utf-8", newline="\n")
    return path


def ship_config_text(args_file: pathlib.Path, target: str) -> str:
    """A cargo configuration that gives every crate built for `target` the compiler flag reading
    `args_file`, after the one that keeps the file's path out of the names cargo makes
    (`SHIP_UNNAMED`). The table is the target's own, which cargo joins with the other tables of the
    target the build's configurations give; with `--target` named, no build script takes it."""
    flag = f"@{args_file}"
    if "'" in flag:
        raise NormalizationError(f"the argument file {args_file} has a quote in its path, which a "
                                 f"TOML literal string cannot hold")
    if not re.fullmatch(r"[A-Za-z0-9_.-]+", target):
        raise NormalizationError(f"{target!r} is not a target triple")
    return ("# The packaging rule of scripts/lib/build_normalization.py, named with --config.\n"
            f"[target.{target}]\nrustflags = ['{SHIP_UNNAMED}', '{flag}']\n")


def write_ship_config(maps: list[tuple[str, str]], directory: pathlib.Path, target: str) -> pathlib.Path:
    """The argument file of `maps` and the configuration naming it for `target`, in `directory`;
    the configuration's path, which a build names with `--config`."""
    args_file = write_ship_args(maps, directory)
    path = args_file.parent / f"{args_file.stem}.{target}.toml"
    path.write_text(ship_config_text(args_file, target), encoding="utf-8", newline="\n")
    return path


def ship_leaks(data: bytes, maps: list[tuple[str, str]]) -> list[str]:
    """The FROM of `maps` whose bytes occur in `data`, as ASCII or as UTF-16LE."""
    return [src for src, _ in maps
            if src.encode("utf-8") in data or src.encode("utf-16-le") in data]


def rustc_facts(cwd: pathlib.Path) -> tuple[str | None, str | None]:
    """The toolchain's sysroot and the commit its `-vV` states, as the compiler run in `cwd`
    (where the toolchain file pins it) answers; None for what it does not state."""
    sysroot = subprocess.run(["rustc", "--print", "sysroot"], cwd=cwd, capture_output=True,
                             text=True, encoding="utf-8").stdout.strip() or None
    version = subprocess.run(["rustc", "-vV"], cwd=cwd, capture_output=True, text=True,
                             encoding="utf-8").stdout
    commit = next((line.split(":", 1)[1].strip() for line in version.splitlines()
                   if line.startswith("commit-hash:")), None)
    return sysroot, commit if commit and commit != "unknown" else None


def metadata_command(manifest: pathlib.Path, target: str) -> list[str]:
    """The `cargo metadata` the packaging rule reads `manifest`'s workspace by for `target`: held to
    the workspace's lock, so a stale lock fails the reading and is not written into the tree."""
    return ["cargo", "metadata", "--format-version", "1", "--all-features", "--locked",
            "--filter-platform", target, "--manifest-path", str(manifest)]


def ship_config_dir(metadata: Mapping, env: Mapping[str, str] | None,
                    checkout: pathlib.Path = CHECKOUT) -> pathlib.Path:
    """Where `ship_remap` writes the rule's files when its caller names no directory: `wz-ship` in
    the workspace's target directory at that directory's product location (`artifact_root`), so
    under `WZ_ARTIFACT_ROOT` nothing is written into the checkout, which a consumer may mount
    read-only. `env` None reads this process's environment (`artifact_root`)."""
    return artifact_dir(pathlib.Path(metadata["target_directory"]), None if env is None else dict(env),
                        checkout) / "wz-ship"


def ship_remap(manifest: pathlib.Path, package: str, target: str,
               directory: pathlib.Path | None = None, env: Mapping[str, str] | None = None,
               target_dir: pathlib.Path | None = None, *, std_source: bool = False
               ) -> tuple[pathlib.Path, list[tuple[str, str]], dict]:
    """The packaging rule for the library `package` of the workspace of `manifest` built for
    `target` in `target_dir` (the workspace's target directory at its product location when not
    given, where a build under an artifact root writes): the configuration file a build names with
    `--config` (written into `directory`, `ship_config_dir` when not given), the mappings it
    gives, and the metadata they were read from. `std_source` is `ship_prefixes`'. `env` None reads
    this process's environment, each variable by its name where it is read (`ship_prefixes`)."""
    proc = subprocess.run(metadata_command(manifest, target),
                          cwd=manifest.parent, capture_output=True, text=True, encoding="utf-8")
    if proc.returncode != 0:
        raise NormalizationError(f"cargo metadata of {manifest} failed ({proc.returncode}): "
                                 f"{proc.stderr.strip()[-400:]}")
    metadata = json.loads(proc.stdout)
    sysroot, commit = rustc_facts(manifest.parent)
    built_in = artifact_dir(pathlib.Path(metadata["target_directory"]), None if env is None else dict(env),
                            CHECKOUT) if target_dir is None else target_dir
    maps = ship_mappings(ship_sources(metadata, package),
                         ship_prefixes(metadata, env, sysroot, commit, str(built_in), std_source))
    where = ship_config_dir(metadata, env) if directory is None else directory
    return write_ship_config(maps, where, target), maps, metadata


def selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  build-normalization selftest FAIL: {name}", file=sys.stderr)

    def refused(why: str, **kw: str) -> bool:
        try:
            mappings(resolve_prefixes({}, **kw))
        except NormalizationError as e:
            return why in str(e)
        return False

    def at(tree: str, out: str | None = None, cargo: str = "/opt/cargo") -> Prefixes:
        return resolve_prefixes({}, repo_root=tree, artifacts=out or tree, cargo_home=cargo)

    plain = at("/srv/tree")
    rooted = at("/srv/tree", "/var/out")
    # Layer Q's flags as run-ci.sh spelled them before this file, byte for byte: any other
    # spelling moves every footprint baseline.
    legacy = "--remap-path-prefix=/srv/tree=/wz --remap-path-prefix=/opt/cargo=/cargo"
    legacy_rooted = ("--remap-path-prefix=/srv/tree=/wz --remap-path-prefix=/var/out=/wz "
                     "--remap-path-prefix=/opt/cargo=/cargo")
    expect("the flags without an artifact root are Layer Q's", " ".join(rustflags(plain)) == legacy)
    expect("the flags under an artifact root are Layer Q's",
           " ".join(rustflags(rooted)) == legacy_rooted)
    cli = subprocess.run([sys.executable, str(pathlib.Path(__file__).resolve()), "--rustflags",
                          "--repo-root", "/srv/tree", "--artifacts", "/var/out",
                          "--cargo-home", "/opt/cargo"], capture_output=True, text=True)
    expect("the command line prints the same flags, alone on one line",
           cli.returncode == 0 and cli.stdout == legacy_rooted + "\n")
    expect("the C flags map the same prefixes in the same order",
           cflags(rooted) == [f.replace("--remap-path-prefix=", "-ffile-prefix-map=")
                              for f in rustflags(rooted)])

    # The longer prefix wins wherever one starts with another.
    maps = mappings(at("/srv/tree", "/srv/tree/out"))
    expect("an artifact root inside the checkout is written after the checkout",
           maps.index(("/srv/tree/out", "/wz")) > maps.index(("/srv/tree", "/wz")))
    expect("a product under such a root reads as its tree path",
           _remapped("/srv/tree/out/target/gen.rs", maps) == "/wz/target/gen.rs"
           and _remapped("/srv/tree/crates/a/src/lib.rs", maps) == "/wz/crates/a/src/lib.rs")
    nested_cargo = mappings(at("/srv/tree", cargo="/srv/tree/.cargo"))
    expect("a cargo home inside the checkout is written after the checkout, and wins",
           nested_cargo[-1] == ("/srv/tree/.cargo", "/cargo")
           and _remapped("/srv/tree/.cargo/registry/src/x.rs", nested_cargo)
           == "/cargo/registry/src/x.rs")
    inside_cargo = mappings(at("/opt/cargo/tree"))
    expect("a checkout inside the cargo home is written after the cargo home",
           inside_cargo == [("/opt/cargo", "/cargo"), ("/opt/cargo/tree", "/wz")]
           and _remapped("/opt/cargo/tree/crates/a.rs", inside_cargo) == "/wz/crates/a.rs"
           and _remapped("/opt/cargo/registry/b.rs", inside_cargo) == "/cargo/registry/b.rs")
    sibling = mappings(at("/srv/tree-out", "/srv/tree"))
    expect("a sibling sharing a stem is ordered as gcc matches, by string",
           sibling == [("/srv/tree", "/wz"), ("/opt/cargo", "/cargo"), ("/srv/tree-out", "/wz")]
           and _remapped("/srv/tree-out/crates/a.rs", sibling) == "/wz/crates/a.rs")

    expect("a checkout with a space is refused, and the reason says why",
           refused("whitespace", repo_root="/srv/my tree", artifacts="/var/out",
                   cargo_home="/opt/cargo"))
    expect("a cargo home with a tab is refused",
           refused("whitespace", repo_root="/srv/tree", artifacts="/srv/tree",
                   cargo_home="/opt/car\tgo"))
    expect("a prefix with '=' is refused",
           refused("'='", repo_root="/srv/a=b", artifacts="/srv/a=b", cargo_home="/opt/cargo"))
    expect("a relative prefix is refused",
           refused("not an absolute path", repo_root="srv/tree", artifacts="/var/out",
                   cargo_home="/opt/cargo"))
    expect("the file system root is refused",
           refused("file system root", repo_root="/srv/tree", artifacts="/srv/tree",
                   cargo_home="/"))
    expect("an artifact root that is the cargo home is refused",
           refused("same directory", repo_root="/srv/tree", artifacts="/opt/cargo",
                   cargo_home="/opt/cargo"))
    expect("a trailing slash is dropped",
           at("/srv/tree/", cargo="/opt/cargo/") == Prefixes("/srv/tree", "/srv/tree", "/opt/cargo"))
    expect("the artifact root comes from its one rule, and is the checkout when unset",
           resolve_prefixes({ARTIFACT_ROOT_ENV: "/var/out"}, repo_root="/srv/tree",
                            cargo_home="/opt/cargo").artifacts == "/var/out"
           and resolve_prefixes({}, repo_root="/srv/tree", cargo_home="/opt/cargo").artifacts
           == "/srv/tree")
    expect("the cargo home is cargo's: the variable, else the home's .cargo, an empty one unset",
           resolve_prefixes({"CARGO_HOME": "/opt/c", "HOME": "/srv/u"}, repo_root="/srv/tree",
                            artifacts="/srv/tree").cargo_home == "/opt/c"
           and resolve_prefixes({"CARGO_HOME": "", "HOME": "/srv/u"}, repo_root="/srv/tree",
                                artifacts="/srv/tree").cargo_home == "/srv/u/.cargo")

    # The environment: added to, never replaced.
    rust = rustflags(rooted)
    c = " ".join(cflags(rooted))
    base = {"CFLAGS": "-O2", "CFLAGS_x86_64_unknown_linux_gnu": "-g", "TARGET_CXXFLAGS": "-Os",
            "RUSTFLAGS": "-Dwarnings", "PATH": "/bin", EPOCH: "1"}
    snapshot = dict(base)
    env = normalized_env(base, rooted, "1700000000")
    expect("the caller's C flags keep their place before the maps",
           env["CFLAGS"] == f"-O2 {c}" and env["CFLAGS_x86_64_unknown_linux_gnu"] == f"-g {c}"
           and env["TARGET_CXXFLAGS"] == f"-Os {c}")
    expect("an unset C++ flags variable is set to the maps", env["CXXFLAGS"] == c)
    expect("the caller's rustc flags keep their place before the maps",
           env["RUSTFLAGS"] == " ".join(["-Dwarnings", *rust]))
    expect("the epoch is set over an inherited one, and nothing else moves",
           env[EPOCH] == "1700000000" and env["PATH"] == "/bin" and base == snapshot)
    encoded = normalized_env({ENCODED_RUSTFLAGS: "-Dwarnings", "RUSTFLAGS": "--cfg x"}, rooted, None)
    expect("encoded flags, which cargo prefers, are the ones added to",
           encoded[ENCODED_RUSTFLAGS] == "\x1f".join(["-Dwarnings", *rust])
           and encoded["RUSTFLAGS"] == "--cfg x"
           and normalized_env({ENCODED_RUSTFLAGS: ""}, rooted, None)[ENCODED_RUSTFLAGS]
           == "\x1f".join(rust))
    expect("without an epoch the caller's is left as it was",
           normalized_env({EPOCH: "5"}, rooted, None)[EPOCH] == "5"
           and EPOCH not in normalized_env({}, rooted, None))

    # A measured build: the caller's code settings are dropped, and their digest is the host's.
    inherited = {"RUSTFLAGS": "-Ctarget-cpu=native", ENCODED_RUSTFLAGS: "-Copt-level=0",
                 "CARGO_INCREMENTAL": "1", "CARGO_PROFILE_RELEASE_LTO": "off", "CC": "clang",
                 "CFLAGS_x86_64_unknown_linux_gnu": "-O0", "TARGET_CFLAGS": "-O0",
                 "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS": "-Cdebuginfo=0",
                 "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER": "ld.lld", "RUSTC": "/x/rustc",
                 "RUSTC_WORKSPACE_WRAPPER": "/x/w", "RUSTC_WRAPPER": "sccache", "PATH": "/bin",
                 "CARGO_HOME": "/opt/cargo"}
    measured = measured_env(inherited, rooted, "1700000000")
    expect("a measured build holds only the maps, whatever the caller's flags were",
           measured["RUSTFLAGS"] == " ".join(rust) and ENCODED_RUSTFLAGS not in measured
           and measured["CFLAGS"] == c and measured["CXXFLAGS"] == c
           and "CFLAGS_x86_64_unknown_linux_gnu" not in measured and "TARGET_CFLAGS" not in measured)
    expect("a measured build drops cargo's profile, target and compiler overrides",
           not {"CARGO_PROFILE_RELEASE_LTO", "CC", "RUSTC",
                "RUSTC_WORKSPACE_WRAPPER", "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS",
                "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER"} & set(measured))
    expect("a measured build states incremental compilation off, whatever the caller held",
           measured["CARGO_INCREMENTAL"] == MEASURED_INCREMENTAL == "0"
           and measured_env({}, rooted, None)["CARGO_INCREMENTAL"] == "0")
    expect("a measured build keeps what does not reach the code, and the caller's map is unchanged",
           measured["RUSTC_WRAPPER"] == "sccache" and measured["PATH"] == "/bin"
           and measured["CARGO_HOME"] == "/opt/cargo" and inherited["CC"] == "clang")
    expect("the settings named as reaching the code are those, and no others",
           all(codegen_setting(n) for n in ("RUSTFLAGS", "CXXFLAGS_aarch64_unknown_none",
                                             "HOST_CC", "CARGO_PROFILE_DEV_DEBUG", "LDFLAGS"))
           and not any(codegen_setting(n) for n in ("RUSTC_WRAPPER", "PATH", "CARGO_HOME",
                                                    EPOCH, "CARGO_TARGET_DIR", "CCACHE_DIR")))
    other_host = measured_env({"HOME": "/srv/u"}, at("/build/a", "/build/out", "/home/b/.cargo"),
                              "1")
    expect("two hosts under the rule read one digest: the maps by their names, not their sources",
           codegen_digest(measured) == codegen_digest(other_host)
           and codegen_digest(measured) == codegen_digest(measured_env({}, rooted, None)))
    expect("a setting that reaches the code moves the digest; one that does not, does not",
           codegen_digest({**measured, "CARGO_PROFILE_RELEASE_LTO": "off"})
           != codegen_digest(measured)
           and codegen_digest({**measured, "RUSTFLAGS": measured["RUSTFLAGS"] + " -Cdebuginfo=0"})
           != codegen_digest(measured)
           and codegen_digest({**measured, "PATH": "/usr/bin", EPOCH: "9"})
           == codegen_digest(measured))
    stands = "/var/out/target"
    moved_dir = f"{stands}/cases/a"
    moved = relocated_env(normalized_env({"CFLAGS": "-O2"}, rooted, None), moved_dir, stands, rooted)
    expect("a build directory reads as the directory it stands for, its map after the rule's",
           moved["RUSTFLAGS"].split()
           == [*rust, f"--remap-path-prefix={moved_dir}=/wz/target"]
           and moved["CFLAGS"].split()
           == ["-O2", *cflags(rooted), f"-ffile-prefix-map={moved_dir}=/wz/target"]
           and moved["CXXFLAGS"].split()
           == [*cflags(rooted), f"-ffile-prefix-map={moved_dir}=/wz/target"]
           and _remapped(f"{moved_dir}/ship/build/x/out/gen.rs",
                         [*mappings(rooted), (moved_dir, "/wz/target")])
           == "/wz/target/ship/build/x/out/gen.rs")
    try:
        relocated_env({}, moved_dir, "/elsewhere/target", rooted)
        expect("a build directory standing for a directory under no prefix is refused", False)
    except NormalizationError as e:
        expect("a build directory standing for a directory under no prefix is refused, by name",
               "/elsewhere/target" in str(e))
    lines = env_lines(base, env)
    exported = [shlex.split(line) for line in lines]
    expect("the export lines name what changed, once each, and read back to the values",
           [words[1].split("=", 1)[0] for words in exported]
           == sorted(k for k in env if base.get(k) != env[k])
           and all(words[0] == "export" and len(words) == 2
                   and env[words[1].split("=", 1)[0]] == words[1].split("=", 1)[1]
                   for words in exported))
    dashed = {"CFLAGS_x86_64-unknown-linux-gnu": "-g"}
    try:
        env_lines(dashed, normalized_env(dashed, rooted, None))
        expect("a set variable no shell can export is refused", False)
    except NormalizationError as e:
        expect("a set variable no shell can export is refused, by name",
               "CFLAGS_x86_64-unknown-linux-gnu" in str(e))

    # The verdict on a built file.
    expect("a file holding the checkout's path names it",
           leaked(b"\x00panicked at /srv/tree/crates/a.rs\x00", rooted) == ["/srv/tree"])
    expect("a file holding the artifact root's or the cargo home's path names it",
           leaked(b"/var/out/target/x /opt/cargo/registry/y", rooted)
           == ["/var/out", "/opt/cargo"])
    expect("a file holding only the replacements is clean",
           leaked(b"/wz/crates/a.rs /cargo/registry/y", rooted) == [])

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        flows = root / ".github" / "workflows"
        flows.mkdir(parents=True)
        (flows / "clean.yml").write_text("jobs:\n  a:\n    runs-on: x\n", encoding="utf-8")
        expect("a workflow that does not name the epoch passes", check_workflows(root) == [])
        (flows / "pinned.yaml").write_text(f"env:\n  {EPOCH}: 0\n", encoding="utf-8")
        found = check_workflows(root)
        expect("a workflow that sets the epoch is named with its line",
               len(found) == 1 and found[0].startswith(".github/workflows/pinned.yaml:2:"))

        repo = root / "repo"
        repo.mkdir()
        git = ["git", "-C", str(repo), "-c", "user.name=wz", "-c", "user.email=wz@invalid",
               "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"]
        dated = {**_git_env(), "GIT_AUTHOR_DATE": "@1700000000 +0000",
                 "GIT_COMMITTER_DATE": "@1700000000 +0000"}
        made = (subprocess.run([*git, "init", "-q"], capture_output=True, env=dated).returncode == 0
                and subprocess.run([*git, "commit", "-q", "--allow-empty", "-m", "dated"],
                                   capture_output=True, env=dated).returncode == 0)
        expect("the epoch is the commit time of HEAD",
               made and source_date_epoch(repo) == "1700000000")
        try:
            source_date_epoch(root / "absent")
            expect("a tree with no commit to read is refused", False)
        except NormalizationError:
            expect("a tree with no commit to read is refused", True)

    # The packaging rule.
    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp)

        def put(rel: str) -> pathlib.Path:
            path = top / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("", encoding="utf-8")
            return path

        for rel in ("ws/crates/a/Cargo.toml", "ws/crates/a/src/lib.rs", "ws/crates/a/src/m/n.rs",
                    "ws/crates/a/build.rs", "ws/crates/a/README.md", "ws/crates/a/target/t.rs",
                    "ws/crates/a/.hidden/h.rs", "ws/crates/a/inner/Cargo.toml",
                    "ws/crates/a/inner/src/lib.rs", "ws/out/a/gen.rs", "ws/out/a/deep/more.rs",
                    "ws/vendor/v/Cargo.toml", "ws/vendor/v/src/lib.rs",
                    "home/.cargo/registry/src/idx/r-1.0.0/Cargo.toml",
                    "home/.cargo/registry/src/idx/r-1.0.0/src/lib.rs",
                    "ws/crates/o/Cargo.toml", "ws/crates/o/src/shared.rs", "ws/crates/o/src/deep/far.rs",
                    "ws/crates/o/src/kid.rs", "ws/crates/o/src/kid/grand.rs", "ws/crates/loose/l.rs",
                    "ws/crates/o/src/win.rs"):
            put(rel)
        crates = top / "ws" / "crates"
        # A module of `a` compiled from another package's file, as wz-capi-pico-ext compiles the
        # core's door files, and one from a file under no package.
        (crates / "a" / "src" / "lib.rs").write_text(
            '#[path = "../../o/src/shared.rs"]\nmod shared;\n#[path = "../../loose/l.rs"]\nmod l;\n'
            '// #[path = "absent.rs"]\nmod inline { }\n'
            '#[cfg_attr(windows, path = "../../o/src/win.rs")]\nmod win;\n', encoding="utf-8")
        (crates / "o" / "src" / "shared.rs").write_text(
            '#[cfg(x)]\n#[path = "deep/far.rs"]\nmod far;\npub(crate) mod kid;\n', encoding="utf-8")
        (crates / "o" / "src" / "kid.rs").write_text("mod grand;\n", encoding="utf-8")

        def pkg(pid: str, manifest: pathlib.Path, source: str | None = None) -> dict:
            return {"id": pid, "name": pid, "manifest_path": str(manifest), "source": source}

        def edge(pid: str, *kinds: str | None) -> dict:
            return {"pkg": pid, "dep_kinds": [{"kind": k, "target": None} for k in kinds]}

        registry = top / "home" / ".cargo" / "registry" / "src" / "idx" / "r-1.0.0"
        metadata = {
            "workspace_root": str(crates), "target_directory": str(crates / "target"),
            "workspace_members": ["a", "inner"],
            "packages": [pkg("a", crates / "a" / "Cargo.toml"),
                         pkg("inner", crates / "a" / "inner" / "Cargo.toml"),
                         pkg("v", top / "ws" / "vendor" / "v" / "Cargo.toml"),
                         pkg("r", registry / "Cargo.toml", "registry+https://example.invalid/index"),
                         pkg("d", top / "ws" / "vendor" / "v" / "Cargo.toml"),
                         pkg("u", top / "ws" / "vendor" / "v" / "Cargo.toml"),
                         pkg("o", crates / "o" / "Cargo.toml")],
            "resolve": {"nodes": [
                {"id": "a", "deps": [edge("v", None), edge("r", "build"), edge("d", "dev"),
                                     edge("inner", None, "dev")]},
                {"id": "inner", "deps": []}, {"id": "v", "deps": []}, {"id": "r", "deps": []},
                {"id": "d", "deps": []}, {"id": "u", "deps": []}]},
        }
        expect("the graph is the root's, through normal and build edges, development ones apart",
               [p["id"] for p in graph_packages(metadata, "a")] == ["a", "v", "r", "inner"])
        try:
            graph_packages(metadata, "absent")
            expect("a library no member names is refused", False)
        except NormalizationError as e:
            expect("a library no member names is refused, by name", "'absent'" in str(e))
        try:
            graph_packages({**metadata, "resolve": None}, "a")
            expect("metadata without a resolve is refused", False)
        except NormalizationError as e:
            expect("metadata without a resolve is refused, saying why", "resolve" in str(e))
        a = crates / "a"
        listed = source_files(a)
        expect("a package's sources are its .rs files, not a target, hidden or nested package's",
               listed == [a / "build.rs", a / "src" / "lib.rs", a / "src" / "m" / "n.rs"])
        sources = ship_sources(metadata, "a")
        spellings = [spelling for spelling, _ in sources]
        identity = dict(sources)
        expect("a member's files are named absolute and relative to the workspace root",
               str(a / "src" / "lib.rs") in spellings and str(pathlib.Path("a", "src", "lib.rs")) in spellings
               and str(pathlib.Path("a", "inner", "src", "lib.rs")) in spellings)
        expect("the generated sources are named as the includes spell them and as they are",
               f"{a}/../../out/a/gen.rs" in spellings and f"{a}/../../out/a/deep/more.rs" in spellings
               and os.path.normpath(str(top / "ws" / "out" / "a" / "gen.rs")) in spellings)
        expect("a path package outside the workspace root and a registry package are named absolute",
               str(top / "ws" / "vendor" / "v" / "src" / "lib.rs") in spellings
               and str(registry / "src" / "lib.rs") in spellings
               and not any(s.startswith(("v/", "r-1.0.0")) for s in spellings))
        expect("nothing is named twice", len(spellings) == len(set(spellings)))
        sep = os.sep

        def through(*parts: str) -> str:
            return sep.join(("a", "src", "..", "..") + parts)

        expect("a file of another package a module names by its path attribute is named as the "
               "compiler joins it, from the absolute and the relative spelling, as its own package's",
               identity.get(through("o", "src", "shared.rs")) == "o :src/shared.rs"
               and identity.get(sep.join((str(a / "src"), "..", "..", "o", "src", "shared.rs")))
               == "o :src/shared.rs")
        expect("below that file, an attribute is joined to its directory, an out-of-line module is "
               "beside it and the module's own are in a directory of its name",
               identity.get(through("o", "src", "deep", "far.rs")) == "o :src/deep/far.rs"
               and identity.get(through("o", "src", "kid.rs")) == "o :src/kid.rs"
               and identity.get(through("o", "src", "kid", "grand.rs")) == "o :src/kid/grand.rs")
        expect("a path attribute under cfg_attr names its file as the bare attribute does",
               identity.get(through("o", "src", "win.rs")) == "o :src/win.rs")
        expect("a file under no package is the including package's, by its path from there",
               identity.get(through("loose", "l.rs")) == "a :../loose/l.rs")
        expect("an attribute naming no file and an inline module name nothing",
               not any(s.endswith(("absent.rs", "inline.rs")) for s in spellings))
        expect("the compiler's spelling of a file on a Windows host: every slash of the attribute read "
               "as a backslash, joined with one, nothing folded",
               _spelled_join("a\\src", "../../o/src/s.rs", "\\") == "a\\src\\..\\..\\o\\src\\s.rs"
               and _spelled_join("a/src", "../../o/src/s.rs", "/") == "a/src/../../o/src/s.rs"
               and _spelled_join("", "s.rs", "/") == "s.rs"
               and _spelled_parent("a\\src/lib.rs", "\\") == "a\\src"
               and _spelled_parent("a\\src", "/") == "")
        expect("a file's spellings share one identity, its package's and its path there's",
               identity[str(a / "src" / "lib.rs")] == identity[str(pathlib.Path("a", "src", "lib.rs"))]
               == "a :src/lib.rs"
               and identity[f"{a}/../../out/a/gen.rs"]
               == identity[os.path.normpath(str(top / "ws" / "out" / "a" / "gen.rs"))] == "generated a:gen.rs")
        maps = ship_mappings(sources, [("workspace", "/x/ws"), ("checkout", "/x"),
                                       ("target", "/x/ws/target")])
        expect("the broad prefixes come first, the one another starts with before it, each to its role's "
               "token, then the files",
               [src for src, _ in maps[:3]] == ["/x", "/x/ws", "/x/ws/target"]
               and [dst for _, dst in maps[:3]] == ["_checkout", "_workspace", "_target"]
               and [src for src, _ in maps[3:]] == spellings)
        names = {dst for _, dst in maps[3:]}
        mapped = dict(maps)
        expect("every file has a name of its own, its spellings one, and no name says the file",
               len(names) == len(set(identity.values()))
               and mapped[str(a / "src" / "lib.rs")] == mapped[str(pathlib.Path("a", "src", "lib.rs"))]
               and mapped[str(a / "src" / "lib.rs")] != mapped[str(a / "src" / "m" / "n.rs")]
               and all(re.fullmatch(re.escape(SHIP_TO) + r"[0-9a-f]{12}", name) for name in names))
        expect("a file mapped by its own entry keeps no part of its path",
               _remapped(str(a / "src" / "lib.rs"), [(str(top), SHIP_TO), *maps]) == ship_name("a :src/lib.rs"))
        expect("a file another package compiles keeps no part of the path it is read by",
               _remapped(through("o", "src", "shared.rs"), maps) == ship_name("o :src/shared.rs"))
        expect("a file's name is its identity's, so the same on every host",
               ship_name(ship_identity("r 1.0.0", pathlib.PureWindowsPath("src\\lib.rs")))
               == ship_name(ship_identity("r 1.0.0", pathlib.PurePosixPath("src/lib.rs"))))
        try:
            ship_mappings([("/x/a\nb.rs", "k")], [])
            expect("a path with a line break is refused", False)
        except NormalizationError as e:
            expect("a path with a line break is refused, saying why", "line break" in str(e))
        try:
            ship_mappings([("/x/a.rs", "p:a.rs"), ("/x/b.rs", "p:b.rs")], [], lambda _identity: SHIP_TO + "0" * 12)
            expect("two files of one name are refused", False)
        except NormalizationError as e:
            expect("two files of one name are refused, naming both", "p:a.rs" in str(e) and "p:b.rs" in str(e))
        out = top / "args"
        config = write_ship_config(maps, out, "x86_64-unknown-linux-gnu")
        args_files = sorted(out.glob(f"{SHIP_ARGS_STEM}*.args"))
        expect("the argument file holds one flag a line and the configuration names it for the target",
               len(args_files) == 1 and args_files[0].read_text(encoding="utf-8") == ship_args_text(maps)
               and ship_args_text(maps).splitlines()[0] == "--remap-path-prefix=/x=_checkout"
               and config.read_text(encoding="utf-8").endswith(
                   f"[target.x86_64-unknown-linux-gnu]\nrustflags = ['--remap-path-prefix=_=_', '@{args_files[0]}']\n"))
        again = write_ship_config(maps, out, "x86_64-unknown-linux-gnu")
        other = write_ship_config(maps[:-1], out, "x86_64-unknown-linux-gnu")
        expect("the same list is the same file name, another list another one",
               again == config and other != config)
        for not_a_triple, word in (("x86_64 linux", "triple"),):
            try:
                ship_config_text(args_files[0], not_a_triple)
                expect("a target that is no triple is refused", False)
            except NormalizationError as e:
                expect("a target that is no triple is refused", word in str(e))
        try:
            ship_config_text(pathlib.Path("/x/it's.args"), "x86_64-unknown-linux-gnu")
            expect("an argument file with a quote in its path is refused", False)
        except NormalizationError as e:
            expect("an argument file with a quote in its path is refused", "quote" in str(e))
        leaked_path = str(a / "src" / "lib.rs")
        expect("a mapped path left in a file is found, as ASCII and as UTF-16",
               ship_leaks(b"x" + leaked_path.encode() + b"y", maps) != []
               and leaked_path in ship_leaks(leaked_path.encode("utf-16-le"), maps)
               and ship_leaks(b"_\x00panicked", maps) == [])
        prefixes = ship_prefixes(metadata, {"CARGO_HOME": "/opt/cargo/"}, "/opt/rust", "abc123")
        roles = {path: role for role, path in prefixes}
        expect("the broad prefixes are the checkout, the build's directories, the cargo home and the "
               "toolchain's roots, each once by its role and without a trailing separator",
               prefixes[:1] == [("checkout", str(CHECKOUT))] and roles.get(str(crates)) == "workspace"
               and roles.get(str(crates / "target")) == "target" and roles.get("/opt/cargo") == "cargo-home"
               and roles.get("/opt/rust") == "sysroot" and roles.get("/rustc/abc123") == "rustc"
               and len(prefixes) == len(roles))
        own_target = dict(ship_prefixes(metadata, {"CARGO_HOME": "/opt/cargo"}, None, None,
                                        str(crates / "target" / "case")))
        expect("a build made in a target directory of its own names that one as the target's",
               own_target.get("target") == str(crates / "target" / "case")
               and str(crates / "target") not in own_target.values())
        expect("the workspace is read held to its lock",
               "--locked" in metadata_command(pathlib.Path("/w/Cargo.toml"), "x86_64-unknown-linux-gnu"))
        # A tree under an artifact root writes the rule's files under the root, and only there.
        fake = top / "checkout"
        fake_meta = {"target_directory": str(fake / "crates" / "target")}
        expect("the rule's files of a build with no artifact root are in the workspace's target directory",
               ship_config_dir(fake_meta, {}, fake) == fake / "crates" / "target" / "wz-ship")
        expect("under an artifact root the rule's files are at the target directory's place under it",
               ship_config_dir(fake_meta, {ARTIFACT_ROOT_ENV: str(top / "out")}, fake)
               == top / "out" / "crates" / "target" / "wz-ship")
        expect("a target directory outside the checkout keeps the rule's files where it is",
               ship_config_dir({"target_directory": str(top / "elsewhere")},
                               {ARTIFACT_ROOT_ENV: str(top / "out")}, fake) == top / "elsewhere" / "wz-ship")
        expect("a toolchain that states no commit adds no virtual root",
               not any(p.startswith("/rustc/") for _, p in ship_prefixes(metadata, {"CARGO_HOME": "/c"},
                                                                        None, None)))
        gate = resolve_prefixes({}, repo_root=str(top / "ws"), artifacts=str(top / "ws"),
                                cargo_home=str(top / "home" / ".cargo"))
        # The tail `library/core/src/lib.rs` under the sysroot and under the toolchain's virtual root.
        toolchain = ship_mappings([], [("sysroot", "/opt/rust"), ("rustc", "/rustc/abc123")])
        tail = "/library/core/src/lib.rs"
        written = [_remapped(root + tail, toolchain) for root in ("/opt/rust", "/rustc/abc123")]
        back = ShipNames(toolchain, gate)
        expect("two roles with the same tail map to two names and read back as their own prefixes",
               written == ["_sysroot" + tail, "_rustc" + tail]
               and [back.source(w) for w in written] == ["/opt/rust" + tail, "/rustc/abc123" + tail])
        # A build that compiles the standard library: its source directory lies inside the sysroot.
        home = {"CARGO_HOME": "/opt/cargo"}
        from_source = ship_prefixes(metadata, home, "/opt/rust", "abc123", std_source=True)
        std_maps = ship_mappings([], from_source)
        written = [_remapped(root + tail, std_maps) for root in ("/opt/rust" + STD_SOURCE, "/opt/rust", "/rustc/abc123")]
        expect("the standard library's source of a build that compiles it has the toolchain's public name, and "
               "the sysroot around it and the virtual root each a token of their own",
               written == ["_rustc" + tail, "_sysroot" + tail, "_rustc2" + tail])
        expect("each of them reads back as its own directory",
               [ShipNames(std_maps, gate).source(w) for w in written]
               == ["/opt/rust" + STD_SOURCE + tail, "/opt/rust" + tail, "/rustc/abc123" + tail])
        expect("a build of a prebuilt standard library maps what it did, the source directory not named",
               [p for p in from_source if not p[1].endswith(STD_SOURCE)]
               == ship_prefixes(metadata, home, "/opt/rust", "abc123")
               and len(from_source) == len(ship_prefixes(metadata, home, "/opt/rust", "abc123")) + 1)
        try:
            ship_prefixes(metadata, home, None, "abc123", std_source=True)
            expect("a build of the standard library with no sysroot stated is refused", False)
        except NormalizationError as e:
            expect("a build of the standard library with no sysroot stated is refused", "no sysroot" in str(e))
        shipped = ship_mappings(sources, [("checkout", str(top / "ws")), ("workspace", str(crates)),
                                          ("target", str(crates / "target")),
                                          ("cargo-home", str(top / "home" / ".cargo"))])
        names = ShipNames(shipped, gate)
        lib_rs = _remapped(str(pathlib.Path("a", "src", "lib.rs")), shipped)
        case_dir = str(crates / "target" / "case")
        in_case = ShipNames(ship_mappings(sources, [("workspace", str(crates)), ("target", case_dir)]),
                            gate, (case_dir, str(crates / "target")))
        expect("a build made in a directory standing for another reads as made in the other, as "
               "relocated_env writes it",
               in_case.source("_target/release/build/x/out/g.rs")
               == _remapped(case_dir + "/release/build/x/out/g.rs",
                            relocated_mappings(case_dir, str(crates / "target"), gate))
               == f"{WORKSPACE_TO}/crates/target/release/build/x/out/g.rs")
        expect("a file's name reads back as the file under the gate's rule",
               names.source(lib_rs) == f"{WORKSPACE_TO}/crates/a/src/lib.rs"
               and names.source(_remapped(str(registry / "src" / "lib.rs"), shipped))
               == f"{CARGO_TO}/registry/src/idx/r-1.0.0/src/lib.rs"
               and names.source(_remapped(f"{a}/../../out/a/gen.rs", shipped))
               == f"{WORKSPACE_TO}/out/a/gen.rs"
               and names.source(_remapped(through("o", "src", "shared.rs"), shipped))
               == f"{WORKSPACE_TO}/crates/o/src/shared.rs")
        expect("a path under a token reads back as its directory's, the rest kept, the more specific "
               "token winning",
               names.source(_remapped(str(crates / "target" / "gen" / "out.rs"), shipped))
               == f"{WORKSPACE_TO}/crates/target/gen/out.rs"
               and _remapped(str(crates / "target" / "gen" / "out.rs"), shipped) == "_target/gen/out.rs"
               and names.source("_workspace/a/src/new.rs") == f"{WORKSPACE_TO}/crates/a/src/new.rs")
        expect("a path the rule did not write reads as written, and is not rooted",
               names.source("/usr/include/stdio.h") == "/usr/include/stdio.h"
               and names.source("src/x.rs") == "src/x.rs" and names.source("_x.rs") == "_x.rs"
               and not ShipNames.rooted("src/x.rs")
               and not ShipNames.rooted("_x.rs"))
        expect("a name and a path under a token, or under the bare neutral name, are rooted",
               ShipNames.rooted(lib_rs) and ShipNames.rooted("_workspace/a") and ShipNames.rooted("_/a")
               and ShipNames.rooted("_cargo-home2\\x"))
        for unknown, word in (("_workspace/_0123456789ab", "_0123456789ab"),
                              ("_/library/core/src/lib.rs", "'_'"), ("_sysroot7/x.rs", "_sysroot7"),
                              ("_0123456789ab/x.rs", "_0123456789ab")):
            try:
                names.source(unknown)
                expect(f"{unknown!r} is refused", False)
            except NormalizationError as e:
                expect(f"{unknown!r} is refused, naming what the rule did not give",
                       word.strip("'") in str(e))
        expect("the argument file reads back as the maps it was written from",
               read_ship_args(ship_args_text(shipped)) == shipped
               and ShipNames.from_args(write_ship_args(shipped, top / "args2"), gate).source(lib_rs)
               == names.source(lib_rs))
        try:
            read_ship_args("--remap-path-prefix=/x\n")
            expect("a line of another shape is refused", False)
        except NormalizationError as e:
            expect("a line of another shape is refused, by its number", "line 1" in str(e))
        expect("two directories of one role are two tokens, each reading back as its own",
               ship_mappings([], [("workspace", "/p"), ("workspace", "/q"), ("checkout", "/p")])
               == [("/p", "_workspace"), ("/q", "_workspace2")]
               and ShipNames([("/p", "_workspace"), ("/q", "_workspace2")], gate).source("_workspace2/x")
               == "/q/x")
        for bad_maps, word in (([("/p", "_x")], "'_x'"),
                               ([("/p", "_cargo-home"), ("/q", "_cargo-home")], "both"),
                               ([("a/b.rs", ship_name("a :b.rs"))], "absolute")):
            try:
                ShipNames(bad_maps, gate)
                expect(f"the maps {bad_maps} are refused", False)
            except NormalizationError as e:
                expect(f"the maps {bad_maps} are refused, saying why", word.strip("'") in str(e))
        try:
            ship_mappings([], [("home", "/h")])
            expect("a role the rule has none of is refused", False)
        except NormalizationError as e:
            expect("a role the rule has none of is refused, by name", "'home'" in str(e))
        expect("no role is the word cargo, which a reader of argv lists takes for a cargo command",
               "cargo" not in SHIP_ROLES)
        expect("no role is a file's name, and every token is read as one",
               not any(SHIP_NAME.fullmatch(ship_role_token(role)) for role in SHIP_ROLES)
               and all(SHIP_ROLE_TOKEN.fullmatch(ship_role_token(role, n)) for role in SHIP_ROLES
                       for n in (0, 1, 11)))

    print(f"  build-normalization selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="The build normalization rule (see the module doc).")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--rustflags", action="store_true")
    mode.add_argument("--cflags", action="store_true")
    mode.add_argument("--env", action="store_true")
    mode.add_argument("--check-binary", nargs="+", metavar="FILE")
    mode.add_argument("--check-workflows", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--ship-remap", nargs=4, metavar=("MANIFEST", "PACKAGE", "TARGET", "DIR"))
    ap.add_argument("--paths-only", action="store_true")
    ap.add_argument("--repo-root")
    ap.add_argument("--artifacts")
    ap.add_argument("--cargo-home")
    args = ap.parse_args(argv)
    if args.paths_only and not args.env:
        ap.error("--paths-only goes with --env")
    if args.selftest:
        return selftest()
    if args.ship_remap:
        manifest, package, target, directory = args.ship_remap
        try:
            config, _, _ = ship_remap(pathlib.Path(manifest).resolve(), package, target,
                                      pathlib.Path(directory).resolve())
        except (ValueError, OSError) as e:
            print(f"build-normalization: {e}", file=sys.stderr)
            return 2
        print(config)
        return 0
    if args.check_workflows:
        findings = check_workflows(CHECKOUT)
        for finding in findings:
            print(f"  build-normalization FAIL: {finding}", file=sys.stderr)
        return 1 if findings else 0
    try:
        p = resolve_prefixes(repo_root=args.repo_root, artifacts=args.artifacts,
                             cargo_home=args.cargo_home)
        if args.rustflags:
            print(" ".join(rustflags(p)))
            return 0
        if args.cflags:
            print(" ".join(cflags(p)))
            return 0
        if args.env:
            epoch = None if args.paths_only else source_date_epoch(p.workspace)
            lines = env_lines(os.environ, normalized_env(os.environ, p, epoch))
            if lines:
                print("\n".join(lines))
            return 0
        rc = 0
        for path in args.check_binary:
            found = check_binary(path, p)
            if found:
                print(f"  build-normalization: {path} holds the build path prefix(es) "
                      f"{', '.join(found)}", file=sys.stderr)
                rc = 1
        return rc
    except (ValueError, OSError) as e:
        print(f"build-normalization: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
