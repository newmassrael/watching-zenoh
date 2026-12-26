#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R3866 (no register item) -- Z8 (docs/zenoh-api-on-the-engine.md, section 6): upstream's own tests
against the patched graph.

The family is a drop-in: a user writes one `[patch.crates-io]` entry per crate and every crate of the
graph meets the same types. This script builds that graph the way a user would, and runs what
upstream ships to prove its `zenoh` -- the integration tests of `zenoh/tests` -- against it:

  * the pinned tree is provisioned on the host (a shallow clone of the tag), and its commit is
    asserted to be the one `UPSTREAM_VERSION` names, so the tests read are the tests of the pin;
  * a package is GENERATED under `target/z8-suite` (never committed, so no copy of upstream's tests
    enters this repository): the test files copied byte for byte, upstream's `zenoh-test` helper
    crate beside them with its dependencies pointed at the patched graph, every family crate in
    `[patch.crates-io]`, the top crate by path;
  * each test file is compiled ON ITS OWN, because a file that does not compile must not hide the
    rest, and each that compiles is run with a bound. A file's outcome is one of `pass`, `fail`
    (it compiled and a test failed: the names are kept), `no-compile` (the first errors are kept) or
    `timeout`.

A test that cannot pass is a recorded difference with its reason, never a deleted test: the report
lists every file and the table of reasons lives in the roadmap note, so a file that moves between
outcomes is a line that changes, not one that appears.

The ECOSYSTEM CRATE, `zenoh-ext`, is measured by the same command and in the same report (its rows
begin with `zenoh-ext.`): its source at the pin is copied into a workspace of its own beside the
package (`zenoh-ext-suite`), with its manifest's workspace inheritance resolved to the registry and
the family patched in, as a user who depends on it gets it, and its library's unit tests and its
test files are run against that graph. It is a workspace of its own so that a crate that does not
resolve or compile against the family stops none of the files of `zenoh/tests`; it shares their
build directory, so the family is compiled once.

The EXAMPLES BRIDGE runs every program of upstream's `examples` package and of the ecosystem crate's
own `zenoh-ext/examples` (a member of the same generated workspace), in the scenarios
`docs/z8-examples-expected.tsv` declares (a subscriber and the put it receives, a queryable and the
get it answers, ...). The workspace is generated twice, against upstream's own crates (`stock`, the
control) and with the family patched in (`wz`); each program is compiled on its own, each scenario
runs on both arms, and a scenario is `same` when the wz arm shows what the stock arm shows: the
lines each observation counts, their shape, and how each program ended. The verdicts are graded by
`z8_expectation_gate.py --check-examples`.

The COOPERATIVE ARM (`--engine coop` of `generate`, `measure`, `parts` and `part-rows`) reads the
same files with the family's `zenoh` on the cooperative engine (docs/design/router-on-coop-engine.md,
R9): its default features with the tokio engine moved to the cooperative one (`coop_default`), in a
package under `target/z8-suite-coop`, graded against `docs/z8-expected-coop.tsv` by Layer Z8c. A
build that selects both engines runs the tokio one (`crates/wz-zenoh/build.rs`), so on either arm the
graph of every row is read before any row compiles (`graph_engine_findings`), and a `zenoh` that does
not resolve with its arm's engine alone stops the measurement with no report. The report names its
engine, and the gate grades a report only against the table of that engine.

    z8_upstream_suite.py generate [--engine coop] provision the tree and write the packages
    z8_upstream_suite.py measure [--engine coop] [names...]
                                                  generate, then compile and run each file (all, or the named)
    z8_upstream_suite.py examples-run [names...]  build both arms of the examples, run each scenario
    z8_upstream_suite.py examples-features --arm wz [--engine coop]
                                                  the features of the family's zenoh that arm builds
    z8_upstream_suite.py parts [--engine coop]    the lane's parts, one a line, for the fleet's planner
    z8_upstream_suite.py part-rows --part P [--engine coop] [--examples] [names...]
                                                  of the rows (or scenarios) named, those part P runs
    z8_upstream_suite.py --selftest               the parsers and the verdicts, on text

## The parts of the fleet

The lane run whole reads about 2,550 s of rows on a hosted runner (run 47129797247), beyond any unit
a machine of the fleet is lent for ten minutes. The fleet's planner cuts it into parts
(`scripts/lib/runci_plan.py`, `PARTED_LANES`), each a unit with `WZ_Z8_PART` set: `shard-K-of-N`
runs the rows of the tests' table that `census_shard_plan.plan` deals to shard K over the seconds
of `z8_row_weights.tsv`, and `examples` runs the scenarios of the examples' table. Every part
computes the same plan from the same tree, so the parts partition the rows whatever the weights
say: the weights decide the balance, never which row runs. Each part compiles the family once;
the ecosystem crate's graph only in the part that holds one of its rows. The cooperative arm's lane
(Layer Z8c, `WZ_Z8C_PART`) is the same shards of the same rows, with no part for the examples.

FLEET_SHARDS is the fewest shards whose heaviest is the heaviest row alone: `regions` (543 s) is
one file whose tests share a process-global subscriber per scenario module, so no part can hold
less of it, and with six shards the other rows deal to about 400 s a shard.
"""

from __future__ import annotations

import argparse
import ast
import contextlib
import gzip
import io
import json
import os
import pathlib
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable
from typing import NamedTuple

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import census_shard_plan  # noqa: E402  (the one cost planner of the sharded lanes)
import first_error  # noqa: E402
import upstream_feature_census as ufc  # noqa: E402
import z8_expectation_gate as gate  # noqa: E402

#: The seconds of each row in the lane, which balance the parts (module doc, "The parts of the fleet").
ROW_WEIGHTS = HERE / "z8_row_weights.tsv"
#: The shards the rows of the tests' table are dealt to, and the part that runs the examples.
FLEET_SHARDS = 6
EXAMPLES_PART = "examples"
SHARD_PART = re.compile(r"shard-(0|[1-9][0-9]*)-of-([1-9][0-9]*)")


def fleet_parts(shards: int = FLEET_SHARDS, bridge: bool = True) -> list[str]:
    """The names of the lane's parts: what `parts` prints for the planner. A lane with no examples
    bridge (`bridge` false, the cooperative arm's) is its shards alone."""
    return [f"shard-{k}-of-{shards}" for k in range(shards)] + ([EXAMPLES_PART] if bridge else [])


def part_rows(part: str, names: list[str], examples: bool, weights: dict[str, int],
              notes: list[str], bridge: bool = True) -> list[str]:
    """Of `names` (rows of the tests' table, or with `examples` scenarios of the examples'
    table), the ones part `part` runs, in their order; a ValueError for a name that is no part of
    the lane, which has the part `examples` only with the examples bridge (`bridge`)."""
    if part == EXAMPLES_PART and bridge:
        return list(names) if examples else []
    found = SHARD_PART.fullmatch(part)
    if found is None or int(found.group(1)) >= int(found.group(2)):
        kinds = f"shard-K-of-N with K under N{f' or {EXAMPLES_PART}' if bridge else ''}"
        raise ValueError(f"{part!r} is no part of Layer {'Z8' if bridge else 'Z8c'}: a part is {kinds}, "
                         f"as `parts` lists them ({', '.join(fleet_parts(bridge=bridge))})")
    if examples:
        return []
    shards, shard = int(found.group(2)), int(found.group(1))
    planned = set(census_shard_plan.plan([(n, "") for n in names], weights, shards, notes)[shard])
    return [n for n in names if n in planned]
from artifact_root import artifact  # noqa: E402
# lane-digest: builds in . -- upstream's packages are of a checkout outside the tree, over those of crates/

TAG = ufc.UPSTREAM_VERSION
REMOTE = "https://github.com/eclipse-zenoh/zenoh"

#: The family, as `[patch.crates-io]` entries: package name -> directory under `crates/`.
FAMILY = {
    "zenoh": "wz-zenoh",
    "zenoh-buffers": "wz-zenoh-buffers",
    "zenoh-codec": "wz-zenoh-codec",
    "zenoh-collections": "wz-zenoh-collections",
    "zenoh-config": "wz-zenoh-config",
    "zenoh-core": "wz-zenoh-core",
    "zenoh-keyexpr": "wz-zenoh-keyexpr",
    "zenoh-macros": "wz-zenoh-macros",
    "zenoh-protocol": "wz-zenoh-protocol",
    "zenoh-result": "wz-zenoh-result",
    "zenoh-runtime": "wz-zenoh-runtime",
    "zenoh-shm": "wz-zenoh-shm",
    "zenoh-sync": "wz-zenoh-sync",
    "zenoh-task": "wz-zenoh-task",
    "zenoh-util": "wz-zenoh-util",
}

#: Upstream crates the tests name that are not family members; they come from the registry at the
#: pin and are built over the patched family.
UPSTREAM_CRATES = ("zenoh-link", "zenoh-link-commons", "zenoh-transport")

#: Upstream's ecosystem crate. It imports the family directly and nothing of wz replaces it: the
#: family is what must meet it, so it is built from the pinned tree over the patched family, which
#: is the graph a user who depends on it gets.
EXT_PACKAGE = "zenoh-ext"
#: The prefix of the report rows of the ecosystem crate, which are not files of `zenoh/tests`.
EXT_PREFIX = "zenoh-ext."
#: The directory, under the suite's package, of the workspace the ecosystem crate is built in.
EXT_WORKSPACE = "zenoh-ext-suite"
#: The features upstream's CI runs the crate's tests with (`-F unstable,internal` over its
#: workspace): the advanced publisher and subscriber, the group and the caches are `unstable`.
EXT_FEATURES = "unstable,internal"
#: The unit tests of the crate's library, in the two builds a user can choose: with the unstable
#: half, as upstream's CI runs them (`lib`), and without it (`lib-stable`), which is the
#: serialization alone, the half that names nothing of the family's `internal`.
EXT_LIB_ARMS = {"lib": EXT_FEATURES, "lib-stable": ""}
#: The tables of a manifest of upstream's tree that `resolved_manifest` carries or knowingly drops.
KNOWN_TABLES = ("package", "badges", "features", "dependencies", "dev-dependencies")

#: Third-party crates of the tests, taken at the version upstream's workspace names.
THIRD_PARTY = (
    "futures",
    "itertools",
    "libc",
    "nonempty-collections",
    "predicates",
    "regex",
    "test-case",
    "tracing-capture",
    "tracing-subscriber",
    "tracing-tunnel",
)

COMPILE_BOUND_S = 3600
# A file of dozens of tests that each wait out a sleep runs for minutes: the liveliness file takes
# about nine once the routers it opens work. A run that needs more says so (`Z8_RUN_BOUND_S`).
RUN_BOUND_S = int(os.environ.get("Z8_RUN_BOUND_S", "1500"))
#: Files that need more than that, in seconds for the whole file: `regions` runs 126 tests, each in
#: a process of its own and each opening a dozen sessions, and takes ten minutes on a build host of
#: thirty-two cores; a runner of a few cores is allowed three times that. `Z8_RUN_BOUND_S` still
#: wins, so a person who asks for a bound gets it for every file.
FILE_RUN_BOUND_S = {"regions": 1800}


#: A test of an isolated file that has not ended in this many seconds is a failure of its own and the
#: file goes on to the next: without it one test that hangs takes the bound of the whole file, and the
#: reading judges none of those behind it. Upstream's own waits inside a test end at 60 s, so a test
#: past this is not waiting on one of them (`Z8_TEST_BOUND_S`).
TEST_BOUND_S = int(os.environ.get("Z8_TEST_BOUND_S", "180"))

#: The last lines of each failed test printed into the run (`Z8_SHOW_FAILS`; 0 prints none), beside
#: what its panics say: the report keeps only the first line of a message. All a failed test wrote is
#: in `FAILED_RUNS`.
SHOW_FAILS = int(os.environ.get("Z8_SHOW_FAILS", "12"))
#: What each failed test of a measurement wrote, whole, in the report's directory: a member of the gzip
#: file for each, headed by the test's name, so `zcat` reads it. A measurement in which none failed
#: leaves it empty. It comes back with a lane's answer (`postsubmit_forms.LEFT`), where the run logs,
#: which hold the passed tests too, stay on the machine that ran them.
FAILED_RUNS = "failed.log.gz"
#: The most lines of one panic's message a failed test's print holds (`panics`).
SHOW_PANIC = 20
#: The most samples heard twice that a failed test's print names (`heard_twice`).
SHOW_TWICE = 20


def run_bound(name: str) -> int:
    """The seconds a file may run: the one asked for, else the file's own, else the default."""
    if "Z8_RUN_BOUND_S" in os.environ:
        return RUN_BOUND_S
    return FILE_RUN_BOUND_S.get(name, RUN_BOUND_S)


def workspace_dependencies(text: str) -> dict[str, str]:
    """`name -> right-hand side` of the `[workspace.dependencies]` table of a manifest."""
    out: dict[str, str] = {}
    inside = False
    pending: tuple[str, str] | None = None
    for line in text.splitlines():
        if pending is not None:
            # A value that opens a table or an array on one line and closes it on a later one.
            name, rhs = pending
            rhs = f"{rhs} {without_comment(line.strip())}"
            if depth(rhs) > 0:
                pending = (name, rhs)
            else:
                out[name] = re.sub(r"\[\s+", "[", re.sub(r",?\s*\]", "]", rhs))
                pending = None
            continue
        if line.startswith("["):
            inside = line.strip() == "[workspace.dependencies]"
            continue
        if not inside:
            continue
        m = re.match(r"^([A-Za-z0-9_-]+)\s*=\s*(.+?)\s*$", line)
        if m:
            rhs = without_comment(m.group(2))
            if depth(rhs) > 0:
                pending = (m.group(1), rhs)
            else:
                out[m.group(1)] = rhs
    return out


def depth(rhs: str) -> int:
    """How many brackets and braces `rhs` leaves open, outside strings."""
    n, quoted = 0, False
    for ch in rhs:
        if ch == '"':
            quoted = not quoted
        elif not quoted and ch in "[{":
            n += 1
        elif not quoted and ch in "]}":
            n -= 1
    return n


def without_comment(rhs: str) -> str:
    """`rhs` without a trailing TOML comment: a `#` outside a string, to the end of the line."""
    quoted = False
    for i, ch in enumerate(rhs):
        if ch == '"':
            quoted = not quoted
        elif ch == "#" and not quoted:
            return rhs[:i].rstrip()
    return rhs


def with_features(rhs: str, features: list[str]) -> str:
    """The right-hand side of a dependency with `features` added, whatever its form."""
    feat = ", ".join(f'"{f}"' for f in features)
    if rhs.startswith('"'):
        return f"{{ version = {rhs}, features = [{feat}] }}"
    # `default-features` is a different key: only a bare `features = [` is an existing list.
    if re.search(r"(?<![-\w])features\s*=\s*\[", rhs):
        return re.sub(r"(?<![-\w])features\s*=\s*\[", f"features = [{feat}, ", rhs, count=1)
    return rhs.rstrip("} ").rstrip() + f", features = [{feat}] }}"


def member_third_party(text: str) -> dict[str, list[str]]:
    """`name -> extra features` of the third-party dependencies a package manifest inherits.

    A test of upstream's `zenoh` may name any crate the package depends on, not only its
    dev-dependencies, so the generated manifest takes both tables. `zenoh*` crates are the family and
    upstream's own, handled apart; an optional dependency is behind a feature of the package and is
    skipped."""
    out: dict[str, list[str]] = {}
    inside = False
    for line in text.splitlines():
        if line.startswith("["):
            inside = line.strip() in ("[dependencies]", "[dev-dependencies]")
            continue
        if not inside:
            continue
        m = re.match(r"^([A-Za-z0-9_-]+)\s*=\s*\{(.*)\}\s*$", line)
        if not m or "workspace" not in m.group(2) or "optional" in m.group(2):
            continue
        name = m.group(1)
        if name.startswith("zenoh"):
            continue
        feats = re.search(r"features\s*=\s*\[([^\]]*)\]", m.group(2))
        out[name] = re.findall(r'"([^"]+)"', feats.group(1)) if feats else []
    return out


def pinned_version(rhs: str) -> str:
    m = re.search(r'version\s*=\s*"([^"]+)"', rhs) or re.match(r'^"([^"]+)"$', rhs)
    return m.group(1) if m else TAG


def provision(src: pathlib.Path) -> None:
    """The tree of the pin at `src`: cloned when absent, and its commit asserted either way."""
    if not (src / ".git").exists():
        src.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            ["git", "clone", "--depth", "1", "--branch", TAG, REMOTE, str(src)], check=True
        )
    head = subprocess.run(
        ["git", "-C", str(src), "rev-parse", "HEAD"], check=True, capture_output=True, text=True
    ).stdout.strip()
    tagged = subprocess.run(
        ["git", "-C", str(src), "rev-parse", f"{TAG}^{{commit}}"], capture_output=True, text=True
    )
    if tagged.returncode == 0:
        if head != tagged.stdout.strip():
            raise SystemExit(f"z8: {src} is at {head}, not at the commit of tag {TAG} ({tagged.stdout.strip()})")
        return
    # A checkout made by cargo carries no tags: the version its crate declares is the pin's or it is
    # refused.
    declared = re.search(r'(?m)^version\s*=\s*"([^"]+)"', (src / "Cargo.toml").read_text(encoding="utf-8"))
    if not declared or declared.group(1) != TAG:
        raise SystemExit(f"z8: {src} has no tag {TAG} and declares version {declared.group(1) if declared else None}")


def stock() -> bool:
    """`Z8_STOCK`: the same package over upstream's own crates, with nothing patched.

    The control of a difference found against the patched graph: a test that fails the same way
    on the real library is a fact about the host, and one that passes there is about this tree."""
    return bool(os.environ.get("Z8_STOCK"))


#: The one line of upstream's `regions` entry that picks the locator a scenario dials.
LOCATORS_ANCHOR = "ztimeout!($session.info().locators())"
#: The same expression with the link-local addresses (169.254.0.0/16) left out of the list.
LOCATORS_WITHOUT_LINK_LOCAL = (
    'ztimeout!($session.info().locators()).into_iter()'
    '.filter(|l| !l.as_str().contains("/169.254.")).collect::<Vec<_>>()'
)


def skip_link_local() -> bool:
    """`Z8_SKIP_LINK_LOCAL`: the `regions` scenarios dial a locator that can be reached.

    Upstream's `loc!` dials the first IPv4 locator of `info().locators()`, and both upstream's
    enumeration and this tree's list every address of every adapter, as the platform reports them. A
    Windows host with a disconnected adapter reports that adapter's 169.254.x.y address first, which
    nothing answers, so a scenario fails on connect on the real library as on this tree (the control
    is `Z8_STOCK`). The option removes those addresses from the list the test reads, in the generated
    copy only; the engine's list is untouched. It is off by default: the files are otherwise
    byte for byte upstream's."""
    return bool(os.environ.get("Z8_SKIP_LINK_LOCAL"))


def without_link_local(text: str) -> str:
    """`text` (the entry of the `regions` tests) with `loc!` reading the locators minus link-local."""
    if text.count(LOCATORS_ANCHOR) != 1:
        raise SystemExit(
            f"z8: Z8_SKIP_LINK_LOCAL found {text.count(LOCATORS_ANCHOR)} places that read the locators "
            "where the harness expects one; the pinned tests changed"
        )
    return text.replace(LOCATORS_ANCHOR, LOCATORS_WITHOUT_LINK_LOCAL)


def manifest(deps: dict[str, str], member: dict[str, list[str]], out: pathlib.Path,
             coop_features: list[str] | None = None) -> str:
    """The generated package's manifest. With `coop_features` the family's `zenoh` is built with
    them in place of its default: the cooperative arm (`coop_default`)."""
    family = f'zenoh = {{ path = "{ROOT.as_posix()}/crates/wz-zenoh", '
    if coop_features is not None:
        family += "default-features = false, "
    family += f"features = {toml_list(['unstable', 'internal', *(coop_features or [])])} }}"
    top = f'zenoh = {{ version = "={TAG}", features = ["unstable", "internal"] }}' if stock() else family
    lines = [
        "# GENERATED by scripts/lib/z8_upstream_suite.py -- never committed.",
        "[workspace]",
        'members = ["zenoh-test"]',
        # The ecosystem crate's workspace sits below this one and is a workspace of its own.
        f'exclude = ["{EXT_WORKSPACE}"]',
        "",
        "[package]",
        'name = "wz-z8-upstream-suite"',
        'version = "0.0.0"',
        'edition = "2021"',
        "publish = false",
        "autotests = true",
        "",
        "[dev-dependencies]",
        top,
    ]
    for name in FAMILY:
        if name == "zenoh":
            continue
        feats = ["unstable", "internal"] if name in ("zenoh-config",) else []
        if name == "zenoh-protocol":
            feats = ["unstable", "internal", "test"]
        if name == "zenoh-keyexpr":
            feats = ["unstable", "internal"]
        lines.append(f'{name} = {{ version = "={TAG}", features = {feats!r} }}'.replace("'", '"'))
    for name in UPSTREAM_CRATES:
        lines.append(f'{name} = "={TAG}"')
    # The helper's `internal` feature imports `zenoh::internal::runtime::{Runtime, RuntimeBuilder}`
    # and gives the tests a pair of runtimes (`open_pairs_runtime`). It is given by the package's
    # own `internal` feature, which is on only for the files that ask for it (`FILE_FEATURES`):
    # when the crate did not publish the runtime, with the feature on every one of the 33 files
    # failed to compile on that one import (first measurement), and the file-by-file answer this
    # harness is for needed it off for the others.
    lines.append('zenoh-test = { path = "zenoh-test", features = ["unstable"] }')
    lines.append(
        'tokio = { version = "1", features = ["rt-multi-thread", "time", "macros", "sync", "io-util", "net", "fs", "signal"] }'
    )
    taken = {"tokio"}
    for name in THIRD_PARTY:
        rhs = deps.get(name)
        lines.append(f"{name} = {rhs}" if rhs else f'{name} = "*"')
        taken.add(name)
    for name, feats in sorted(member.items()):
        if name in taken:
            continue
        rhs = deps.get(name, '"*"')
        lines.append(f"{name} = {with_features(rhs, feats) if feats else rhs}")
    # The features the test files name in their `cfg`s (82 sites of `unstable`, 16 of `internal`, ...),
    # which are features of upstream's `zenoh` package and so of this one. Each forwards to the
    # crates that carry the same feature; a feature the top crate does not declare is absent, and
    # the tests behind it are not measured (the report says which, so it is a recorded difference
    # and not a silence).
    lines += [
        "",
        "[features]",
        "default = []",
        'unstable = ["zenoh/unstable", "zenoh-config/unstable", "zenoh-protocol/unstable", "zenoh-keyexpr/unstable"]',
        'internal = ["zenoh/internal", "zenoh-config/internal", "zenoh-protocol/internal", "zenoh-keyexpr/internal", "zenoh-test/internal"]',
        # `zenoh-transport` is upstream's, from the registry: its handshake messages carry `ext_shm`
        # only when it is built with the feature too, and the protocol crate it shares with the
        # family has the field exactly when the feature is on, so the two must agree.
        'shared-memory = ["zenoh/shared-memory", "zenoh-protocol/shared-memory", "zenoh-buffers/shared-memory", "zenoh-transport/shared-memory"]',
        'plugins = ["zenoh/plugins"]',
        'transport_tcp = ["zenoh/transport_tcp"]',
        'transport_udp = ["zenoh/transport_udp"]',
        # The link-commons of the registry carries the tls module a test names only with its own
        # feature; upstream's tls link switches it on, and this package has no such link.
        'transport_tls = ["zenoh/transport_tls", "zenoh-link-commons/tls"]',
        'transport_quic = ["zenoh/transport_quic"]',
    ]
    if not stock():
        lines += ["", "[patch.crates-io]", *family_patch()]
    lines.append("")
    return "\n".join(lines)


def family_patch() -> list[str]:
    """The entries of `[patch.crates-io]` that put the family in the place of upstream's crates."""
    return [f'{name} = {{ path = "{ROOT.as_posix()}/crates/{directory}" }}' for name, directory in FAMILY.items()]


def quoted(value: str) -> list[str]:
    """The strings of a TOML array (or of any value), in order."""
    return re.findall(r'"([^"]+)"', value)


def toml_list(items: list[str]) -> str:
    return "[" + ", ".join(f'"{item}"' for item in items) + "]"


def inline_table(rhs: str) -> dict[str, str]:
    """`key -> value`, as written, of a TOML inline table on one line (a value of a manifest's table
    that spanned lines is joined first, by `table_entries` or `workspace_dependencies`)."""
    body = rhs.strip()
    if not (body.startswith("{") and body.endswith("}")):
        raise SystemExit(f"z8: {rhs!r} is not an inline table")
    parts: list[str] = []
    current, level, quoting = "", 0, False
    for ch in body[1:-1]:
        if ch == '"':
            quoting = not quoting
        elif not quoting and ch in "[{":
            level += 1
        elif not quoting and ch in "]}":
            level -= 1
        if ch == "," and level == 0 and not quoting:
            parts.append(current)
            current = ""
        else:
            current += ch
    parts.append(current)
    out: dict[str, str] = {}
    for part in (p.strip() for p in parts):
        if not part:
            continue
        key, sep, value = part.partition("=")
        if not sep:
            raise SystemExit(f"z8: {part!r} of {rhs!r} is not `key = value`")
        out[key.strip()] = value.strip()
    return out


def resolved(name: str, rhs: str, deps: dict[str, str], paths: dict[str, str]) -> str:
    """The right-hand side of a member's dependency with `workspace = true` resolved against `deps`
    (the workspace's table) as Cargo resolves it: the workspace's version and `default-features`, the
    union of the two lists of features and the member's `optional`. A path into upstream's tree is
    left out, so the crate comes from the registry and the patch decides what it is, unless `paths`
    gives the path of a copy. A dependency that does not inherit is the member's own line."""
    member = inline_table(rhs) if rhs.startswith("{") else {}
    if member.get("workspace") != "true":
        return rhs
    if name not in deps:
        raise SystemExit(f"z8: the dependency {name} inherits from upstream's workspace, which does not name it")
    workspace = deps[name]
    table = {"version": workspace} if workspace.startswith('"') else inline_table(workspace)
    out = {key: value for key, value in table.items() if key not in ("path", "features")}
    if name in paths:
        out["path"] = f'"{paths[name]}"'
    features = quoted(table.get("features", ""))
    features += [f for f in quoted(member.get("features", "")) if f not in features]
    if features:
        out["features"] = toml_list(features)
    if "optional" in member:
        out["optional"] = member["optional"]
    return "{ " + ", ".join(f"{key} = {value}" for key, value in out.items()) + " }"


def resolved_manifest(
    text: str, deps: dict[str, str], paths: dict[str, str], programs: dict[str, list[str]] | None = None
) -> str:
    """A manifest of upstream's tree for a crate copied out of its workspace: the package's name at the
    pin's version, its features as they are, and each dependency `resolved`. A table this function
    does not know is refused, so a pinned manifest that grows one is read before it is built. With
    `programs` (`program -> required features`, from `example_requirements`) the package's example
    programs are declared, each with what it requires, and none is discovered."""
    tables = re.findall(r"(?m)^\[+([^\]]+)\]+\s*$", text)
    known = (*KNOWN_TABLES, "example") if programs is not None else KNOWN_TABLES
    unknown = [t for t in tables if t not in known and not t.startswith("package.metadata")]
    if unknown:
        raise SystemExit(f"z8: the pinned manifest has the table(s) {unknown}, which the harness does not carry")
    name = re.search(r'(?m)^name\s*=\s*"([^"]+)"', section(text, "package"))
    if not name:
        raise SystemExit("z8: the pinned manifest names no package")
    lines = [
        "# GENERATED by scripts/lib/z8_upstream_suite.py -- never committed.",
        "[package]",
        f'name = "{name.group(1)}"',
        f'version = "{TAG}"',
        'edition = "2021"',
        "publish = false",
    ]
    if programs is not None:
        lines.append("autoexamples = false")
    features = section(text, "features")
    if features:
        lines += ["", features.rstrip()]
    for table in ("dependencies", "dev-dependencies"):
        entries = table_entries(text, table)
        if entries:
            lines += ["", f"[{table}]", *(f"{dep} = {resolved(dep, rhs, deps, paths)}" for dep, rhs in entries)]
    lines += example_blocks(programs or {})
    lines.append("")
    return "\n".join(lines)


def example_blocks(programs: dict[str, list[str]]) -> list[str]:
    """The `[[example]]` tables of `programs`, in name order, each with the features it requires."""
    lines: list[str] = []
    for name, required in sorted(programs.items()):
        lines += ["", "[[example]]", f'name = "{name}"', f'path = "examples/{name}.rs"']
        if required:
            lines.append(f"required-features = {toml_list(required)}")
    return lines


def ext_workspace_manifest(patched: bool) -> str:
    """The workspace of the ecosystem crate: the crate and a copy of upstream's test helper, which its
    tests import, and the family patched in unless the run is the stock control."""
    lines = [
        "# GENERATED by scripts/lib/z8_upstream_suite.py -- never committed.",
        "[workspace]",
        f'members = ["{EXT_PACKAGE}", "zenoh-test"]',
        'resolver = "2"',
    ]
    if patched:
        lines += ["", "[patch.crates-io]", *family_patch()]
    lines.append("")
    return "\n".join(lines)


#: The repository's own lock: the versions the family's crates are built and tested with.
REPOSITORY_LOCK = ROOT / "Cargo.lock"


def lock_tables(text: str) -> tuple[str, list[str]]:
    """The header of a `Cargo.lock` (its comments and `version`) and its `[[package]]` tables, each
    as written. A lock that holds any other table is refused: what it would mean in a lock of
    another graph is not this function's to decide."""
    header, *tables = re.split(r"(?m)^(?=\[)", text)
    other = [table.splitlines()[0] for table in tables if not table.startswith("[[package]]\n")]
    if other:
        raise SystemExit(f"z8: a lock holds a table other than [[package]]: {other}")
    return header, tables


def locked_name(table: str) -> str:
    """The package a `[[package]]` table of a lock is of."""
    name = re.search(r'(?m)^name = "([^"]+)"$', table)
    if name is None:
        raise SystemExit(f"z8: a [[package]] of a lock names no package: {table[:80]!r}")
    return name.group(1)


def overlay_lock(upstream: str, repository: str) -> str:
    """Upstream's lock with every crate the repository's lock holds taken at the repository's
    versions: each of upstream's tables of such a crate is dropped and the repository's tables are
    added, under the repository's header. A crate the repository does not lock stays at upstream's
    version. Cargo reads the result as the resolve to keep, prunes what the graph does not reach, and
    resolves a crate neither holds beside it."""
    _, theirs = lock_tables(upstream)
    header, ours = lock_tables(repository)
    held = {locked_name(table) for table in ours}
    tables = [table for table in theirs if locked_name(table) not in held] + ours
    return header + "".join(table.rstrip("\n") + "\n\n" for table in tables).rstrip("\n") + "\n"


def start_lock(src: pathlib.Path, root: pathlib.Path) -> None:
    """The starting lock of the package or workspace generated at `root`: upstream's `Cargo.lock`,
    with every crate this repository locks at the version `REPOSITORY_LOCK` holds (`overlay_lock`).

    Every generated graph starts from it, so the third-party crates the arms share resolve to one
    version in every arm: with no lock a graph takes whatever the registry holds the day the lane
    runs, and a release after the pin changes what is measured without a change of either tree here.
    It is not upstream's lock alone, because the family's crates require what this repository
    resolves them with: a family crate that requires a newer release than upstream's lock holds of
    a crate the package names itself could not be resolved, cargo keeping the locked version for the
    package's own requirement. A crate neither lock holds is resolved beside them, as a user's patch
    would resolve it."""
    (root / "Cargo.lock").write_text(
        overlay_lock((src / "Cargo.lock").read_text(encoding="utf-8"),
                     REPOSITORY_LOCK.read_text(encoding="utf-8")),
        encoding="utf-8",
    )


def generate_ext(src: pathlib.Path, ws: pathlib.Path, deps: dict[str, str]) -> list[str]:
    """The ecosystem crate's workspace at `ws`, and the report rows it gives: the library's unit tests
    in each of `EXT_LIB_ARMS` and each of its test files. Its sources and tests and the helper's are
    copied byte for byte; only the manifests are generated."""
    crate = src / EXT_PACKAGE
    for part in ("src", "tests"):
        shutil.copytree(crate / part, ws / EXT_PACKAGE / part)
    (ws / EXT_PACKAGE / "Cargo.toml").write_text(
        resolved_manifest((crate / "Cargo.toml").read_text(encoding="utf-8"), deps, {"zenoh-test": "../zenoh-test"}),
        encoding="utf-8",
    )
    helper = src / "commons" / "zenoh-test"
    shutil.copytree(helper, ws / "zenoh-test")
    (ws / "zenoh-test" / "Cargo.toml").write_text(
        resolved_manifest((helper / "Cargo.toml").read_text(encoding="utf-8"), deps, {}), encoding="utf-8"
    )
    (ws / "Cargo.toml").write_text(ext_workspace_manifest(not stock()), encoding="utf-8")
    start_lock(src, ws)
    tests = sorted(p.stem for p in (crate / "tests").glob("*.rs"))
    clash = sorted(set(tests) & set(EXT_LIB_ARMS))
    if clash:
        raise SystemExit(f"z8: {EXT_PACKAGE} has test files named {clash}, the names of its library's rows")
    return [*(EXT_PREFIX + arm for arm in EXT_LIB_ARMS), *(EXT_PREFIX + test for test in tests)]


def ext_command(name: str, coop_features: list[str] | None = None) -> list[str]:
    """The `cargo test` of one row of the ecosystem crate (`zenoh-ext.<target>`), run in its workspace.

    The crate's own default is `zenoh/default`, which selects the tokio engine: on the cooperative
    arm (`coop_features`) the crate is built without it and hands `zenoh` those features instead."""
    target = name[len(EXT_PREFIX):]
    if target in EXT_LIB_ARMS:
        selection, features = ["--lib"], EXT_LIB_ARMS[target]
    else:
        selection, features = ["--test", target], EXT_FEATURES
    if coop_features is not None:
        handed = ",".join([*filter(None, [features]), *(f"zenoh/{f}" for f in coop_features)])
        return ["cargo", "test", "-p", EXT_PACKAGE, *selection, "--no-default-features", "--features", handed]
    return ["cargo", "test", "-p", EXT_PACKAGE, *selection, *(["--features", features] if features else [])]


def ext_env(out: pathlib.Path) -> dict[str, str]:
    """The environment of the ecosystem crate's runs: the build directory of the suite's package, so
    the family is compiled once for both workspaces, unless the caller chose one."""
    env = dict(os.environ)
    env.setdefault("CARGO_TARGET_DIR", str(out / "target"))
    return env


def generate(src: pathlib.Path, out: pathlib.Path, coop_features: list[str] | None = None) -> list[str]:
    provision(src)
    deps = workspace_dependencies((src / "Cargo.toml").read_text(encoding="utf-8"))
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    shutil.copytree(src / "zenoh" / "tests", out / "tests")
    if skip_link_local():
        entry = out / "tests" / "regions" / "main.rs"
        entry.write_bytes(without_link_local(entry.read_bytes().decode("utf-8")).encode("utf-8"))
    helper = out / "zenoh-test"
    shutil.copytree(src / "commons" / "zenoh-test", helper)
    # Resolved as Cargo resolves it in upstream's workspace, which takes `zenoh` without its default
    # features: a helper that took them would select the tokio engine in every graph it joins.
    (helper / "Cargo.toml").write_text(
        resolved_manifest((src / "commons" / "zenoh-test" / "Cargo.toml").read_text(encoding="utf-8"), deps, {}),
        encoding="utf-8",
    )
    member = member_third_party((src / "zenoh" / "Cargo.toml").read_text(encoding="utf-8"))
    (out / "Cargo.toml").write_text(manifest(deps, member, out, coop_features), encoding="utf-8")
    start_lock(src, out)
    # The compiler the repository pins. The package is generated under `target/` of the clone on
    # a build host, where cargo finds the repository's own file by walking up, and anywhere else
    # (a scratch directory of a local run) it finds nothing and builds with whatever the machine
    # calls default: the first local measurement stopped on a deprecation the pinned compiler does
    # not have. The file is copied, not written here, so it stays the one place the channel lives.
    pin = ROOT / "rust-toolchain.toml"
    if pin.is_file():
        shutil.copyfile(pin, out / "rust-toolchain.toml")
    (out / "src").mkdir()
    (out / "src" / "lib.rs").write_text("", encoding="utf-8")
    names = sorted(p.stem for p in (out / "tests").glob("*.rs"))
    names += sorted(p.name for p in (out / "tests").iterdir() if p.is_dir() and (p / "main.rs").exists())
    names += generate_ext(src, out / EXT_WORKSPACE, deps)
    return names


#: The example programs of upstream's `examples` package that the host parity matrix runs
#: (docs/upstream-parity.md section 5b), each against upstream's `zenoh` and against the family.
PARITY_EXAMPLES = ("z_put", "z_sub", "z_get", "z_queryable", "z_pub_thr", "z_sub_thr", "z_ping", "z_pong")
#: The programs of the host comparison that are this repository's own rather than upstream's: built into
#: the same package beside PARITY_EXAMPLES, so both arms compile each from one source, as they do
#: upstream's. `wz_fanin` is the fan-in probe of `scripts/pico-compare.sh fanin`; `ap_load` drives the
#: workloads of the AP matrix none of upstream's examples drives (`scripts/host-bench/ap_matrix.py`).
WZ_PARITY_PROGRAMS = ("wz_fanin", "ap_load")
#: Where WZ_PARITY_PROGRAMS live, one `<name>.rs` each: under `conformance`, the root of the wz-authored
#: source built over upstream's crates, which the store's citation validator scans.
WZ_PARITY_SOURCES = ROOT / "conformance" / "host-bench"
#: Dependencies of upstream's examples package that the generated package leaves out. `zenoh-ext` is
#: named by the package but by none of PARITY_EXAMPLES nor its `src/lib.rs`: kept, it would bring an
#: ecosystem crate into both arms that the programs measured do not call.
PARITY_EXAMPLES_LEFT_OUT = ("zenoh-ext",)


def table_entries(text: str, table: str) -> list[tuple[str, str]]:
    """`(name, right-hand side)` of each entry of one table of a manifest, a value that spans lines
    joined into one."""
    out: list[tuple[str, str]] = []
    inside = False
    pending: tuple[str, str] | None = None
    for line in text.splitlines():
        if pending is not None:
            name, rhs = pending
            rhs = f"{rhs} {without_comment(line.strip())}"
            if depth(rhs) > 0:
                pending = (name, rhs)
            else:
                out.append((name, rhs))
                pending = None
            continue
        if line.startswith("["):
            inside = line.strip() == f"[{table}]"
            continue
        m = re.match(r"^([A-Za-z0-9_-]+)\s*=\s*(.+?)\s*$", line) if inside else None
        if m:
            rhs = without_comment(m.group(2))
            if depth(rhs) > 0:
                pending = (m.group(1), rhs)
            else:
                out.append((m.group(1), rhs))
    return out


def section(text: str, header: str) -> str:
    """The text of one table of a manifest, its header line included, or nothing."""
    m = re.search(rf"(?ms)^\[{re.escape(header)}\]\n.*?(?=^\[|\Z)", text)
    return m.group(0).rstrip() + "\n" if m else ""


def examples_manifest(examples_text: str, deps: dict[str, str], profile: str, arm: str,
                      core_features: list[str], coop_features: list[str] | None = None) -> str:
    """The manifest of the examples package generated for one arm of the host parity matrix.

    Both arms get the same manifest but for two things: the `wz` arm patches the family in
    (`[patch.crates-io]`, as Z8 does) and states the preset's features of the engine crate. Each
    dependency of upstream's examples package is taken at the version upstream's workspace names,
    with the features the package adds; the release profile is upstream's workspace's, so both arms
    are compiled the same way.

    With `coop_features` the `wz` arm is the family on the cooperative engine: `zenoh` is built
    with those features in place of its default (`coop_default`), and the engine crate of the tokio
    engine is not named, so nothing of the tokio engine's selection reaches the graph."""
    if coop_features is not None and arm != "wz":
        raise SystemExit("z8 examples: the cooperative engine is an arm of the family (--arm wz)")
    default = (toml_list([f"zenoh/{f}" for f in coop_features]) if coop_features is not None
               else '["zenoh/default"]')
    lines = [
        "# GENERATED by scripts/lib/z8_upstream_suite.py examples -- never committed.",
        "[workspace]",
        "",
        "[package]",
        'name = "zenoh-examples"',
        'version = "0.0.0"',
        'edition = "2021"',
        "publish = false",
        "",
        "[features]",
        f"default = {default}",
        "",
        "[dependencies]",
    ]
    for name, rhs in table_entries(examples_text, "dependencies"):
        if name in PARITY_EXAMPLES_LEFT_OUT:
            continue
        if name == "zenoh":
            lines.append(f'zenoh = {{ version = "={TAG}", default-features = false }}')
            continue
        if "workspace" not in rhs or name not in deps:
            raise SystemExit(f"z8 examples: the dependency {name} = {rhs} is not one of the workspace's; "
                             "the pinned examples manifest changed")
        feats = re.search(r"(?<![-\w])features\s*=\s*\[([^\]]*)\]", rhs)
        extra = [f for f in (re.findall(r'"([^"]+)"', feats.group(1)) if feats else [])
                 if f'"{f}"' not in deps[name]]
        lines.append(f"{name} = {with_features(deps[name], extra) if extra else deps[name]}")
    if arm == "wz" and coop_features is None:
        feats = ", ".join(f'"{f}"' for f in core_features)
        lines.append(f'wz-capi-core = {{ path = "{ROOT.as_posix()}/crates/wz-capi-core", '
                     f"default-features = false, features = [{feats}] }}")
    lines += ["", "[build-dependencies]"]
    lines += [f"{name} = {rhs}" for name, rhs in table_entries(examples_text, "build-dependencies")]
    for name in (*PARITY_EXAMPLES, *WZ_PARITY_PROGRAMS):
        lines += ["", "[[example]]", f'name = "{name}"', f'path = "examples/{name}.rs"']
    lines += ["", profile.rstrip()]
    if arm == "wz":
        lines += ["", "[patch.crates-io]", *family_patch()]
    lines.append("")
    return "\n".join(lines)


#: The family's `zenoh` manifest, whose default features the cooperative arm of the examples moves to
#: the cooperative engine.
ZENOH_MANIFEST = ROOT / "crates" / "wz-zenoh" / "Cargo.toml"
#: The features of the family's `zenoh` that select its engine.
TOKIO_ENGINE_FEATURE, COOP_ENGINE_FEATURE = "engine-tokio", "engine-coop"


def coop_default(manifest_text: str) -> list[str]:
    """The family's `zenoh` default features with its engine moved to the cooperative one: the build
    the Rust API's engine swap makes the default (docs/design/tokio-engine-exit.md, T7), so the arm of
    each engine differs from the other by the engine alone."""
    default = dict(table_entries(manifest_text, "features")).get("default")
    if default is None:
        raise SystemExit("z8 examples: the family's zenoh manifest states no default features")
    features = quoted(default)
    if TOKIO_ENGINE_FEATURE not in features:
        raise SystemExit(f"z8 examples: the family's zenoh default {features} holds no "
                         f"{TOKIO_ENGINE_FEATURE} to move to {COOP_ENGINE_FEATURE}")
    return [COOP_ENGINE_FEATURE if f == TOKIO_ENGINE_FEATURE else f for f in features]


def engine_pair_findings(manifest_text: str) -> list[str]:
    """Why the engine pair of the family's `zenoh` has no two builds to compare: the cooperative arm
    is the default with its tokio engine moved to the cooperative one (`coop_default`), so where the
    default names no tokio engine, as once the Rust API's engine swap has landed, both arms state one
    feature set. A reading of the pair on such a tree compares a build with itself and judges no
    engine; the pair is read on the tree before the swap. Empty where the two arms differ."""
    default = dict(table_entries(manifest_text, "features")).get("default")
    if default is None:
        return ["the family's zenoh manifest states no default features"]
    features = quoted(default)
    if TOKIO_ENGINE_FEATURE in features:
        return []
    return [f"the family's zenoh default {features} names no {TOKIO_ENGINE_FEATURE}, so "
            f"its default arm and its cooperative arm are one build and the engine pair compares a "
            f"build with itself: read the pair on the tree before the Rust API's engine swap"]


def examples_zenoh_features(engine: str) -> list[str]:
    """The features of the family's `zenoh` the `wz` arm of the examples builds on `engine`: its
    default, or that default with the engine moved to the cooperative one (`coop_default`). The
    environment of that build is resolved for these (scripts/pico-compare.sh, parity_build_rust_arm)."""
    if engine == "coop":
        return coop_default(ZENOH_MANIFEST.read_text(encoding="utf-8"))
    return ["default"]


def generate_examples(src: pathlib.Path, out: pathlib.Path, arm: str, core_features: list[str],
                      coop_features: list[str] | None = None) -> None:
    """The examples package of one arm under `out`: upstream's example sources of PARITY_EXAMPLES, its
    `src/lib.rs` and build script copied byte for byte, this repository's WZ_PARITY_PROGRAMS beside
    them, the manifest generated, and one starting lock for both arms (`start_lock`), so the
    third-party crates they share resolve to one version in both."""
    provision(src)
    root_text = (src / "Cargo.toml").read_text(encoding="utf-8")
    deps = workspace_dependencies(root_text)
    profile = section(root_text, "profile.release")
    if not profile:
        raise SystemExit(f"z8 examples: {src}/Cargo.toml has no [profile.release]")
    if out.exists():
        shutil.rmtree(out)
    (out / "examples").mkdir(parents=True)
    pkg = src / "examples"
    shutil.copytree(pkg / "src", out / "src")
    shutil.copyfile(pkg / "build.rs", out / "build.rs")
    for name in (*(f"{n}.rs" for n in PARITY_EXAMPLES), "example.proto"):
        shutil.copyfile(pkg / "examples" / name, out / "examples" / name)
    for name in WZ_PARITY_PROGRAMS:
        shutil.copyfile(WZ_PARITY_SOURCES / f"{name}.rs", out / "examples" / f"{name}.rs")
    (out / "Cargo.toml").write_text(
        examples_manifest((pkg / "Cargo.toml").read_text(encoding="utf-8"), deps, profile, arm, core_features,
                          coop_features),
        encoding="utf-8",
    )
    start_lock(src, out)
    pin = ROOT / "rust-toolchain.toml"
    if pin.is_file():
        shutil.copyfile(pin, out / "rust-toolchain.toml")


#: The two arms of the examples bridge: upstream's own crates, which are the control, and the family.
EXAMPLES_ARMS = ("stock", "wz")
#: The features every program of the examples package is built with: upstream's programs of shared
#: memory require both, and with them every one of the package compiles in one configuration.
EXAMPLES_FEATURES = ("shared-memory", "unstable")
#: The feature of the generated package that brings in the ecosystem crate. Upstream's package
#: depends on `zenoh-ext` for every program and three of its programs name it: a program that does
#: not must not be hidden by that crate's compile, as a test file must not be hidden by another that
#: does not compile, so the crate is optional here and the programs that name it require the feature.
ECOSYSTEM_FEATURE = "ecosystem"
#: Upstream's second examples package, the ecosystem crate's own programs (the advanced publisher and
#: subscriber, the group), which depends on the first for its arguments (`zenoh_examples::CommonArgs`).
#: It is generated as a member of the first's workspace, in a directory of this name, so both are
#: built in one graph, over one lock and one build directory.
EXT_EXAMPLES = "zenoh-ext-examples"
#: The seconds a `stand` role is given to come up before the next role starts.
SETTLE_S = 2.0
#: The seconds a scenario waits after its last role, for what is in flight to arrive.
DRAIN_S = 2.0
#: The seconds a program the scenario stops is given to end before it is killed.
STOP_GRACE_S = 3.0


def example_requirements(text: str, sources: dict[str, str], ecosystem: bool = True) -> dict[str, list[str]]:
    """`program -> required features` of one of upstream's examples packages: what its `[[example]]`
    table declares and, with `ecosystem`, the ecosystem feature for a program whose source names the
    crate (the first package, where the crate is optional; the second depends on it outright).
    `sources` is `program -> source` of every file of `examples/`; the first package discovers the
    one file it does not declare (`z_bytes`), so the generated package declares every program and
    discovers none."""
    declared: dict[str, list[str]] = {}
    for block in re.findall(r"(?ms)^\[\[example\]\]\n(.*?)(?=^\[|\Z)", text):
        name = re.search(r'(?m)^name\s*=\s*"([^"]+)"', block)
        path = re.search(r'(?m)^path\s*=\s*"([^"]+)"', block)
        if not name or not path or path.group(1) != f"examples/{name.group(1)}.rs":
            raise SystemExit("z8 examples: an [[example]] of the pinned manifest is not `examples/<name>.rs`; "
                             "the manifest changed")
        required = re.search(r"(?m)^required-features\s*=\s*(\[[^\]]*\])", block)
        declared[name.group(1)] = quoted(required.group(1)) if required else []
    stray = sorted(set(declared) - set(sources))
    if stray:
        raise SystemExit(f"z8 examples: the pinned manifest declares {stray}, whose sources are not there")
    out: dict[str, list[str]] = {}
    for name, source in sorted(sources.items()):
        required = list(declared.get(name, []))
        if ecosystem and re.search(r"\bzenoh_ext\b", source):
            required.append(ECOSYSTEM_FEATURE)
        out[name] = required
    return out


def z8_examples_manifest(
    examples_text: str,
    deps: dict[str, str],
    arm: str,
    programs: dict[str, list[str]],
    members: tuple[str, ...] = (),
) -> str:
    """The manifest of the examples package of one arm of the examples bridge, the root of a workspace
    whose other `members` are generated beside it.

    It is upstream's package with three things changed: the dependencies are resolved against
    upstream's workspace (`resolved`), the ecosystem crate is optional behind `ECOSYSTEM_FEATURE`
    (upstream's `default` asks for its defaults, which the feature does instead), and every program is
    declared with what it requires (`example_requirements`). The `wz` arm patches the family in; the
    `stock` arm is upstream's graph. Nothing else differs between the two, so a difference of what
    the programs do is a difference of the crates under them. The version is the pin's, which the
    second package asks of it."""
    names = [name for name, _rhs in table_entries(examples_text, "features")]
    if ECOSYSTEM_FEATURE in names:
        raise SystemExit(f"z8 examples: the pinned package has a feature named {ECOSYSTEM_FEATURE}")
    features: list[str] = []
    moved: list[str] = []
    for name, rhs in table_entries(examples_text, "features"):
        kept: list[str] = []
        for item in quoted(rhs):
            if item.startswith(f"{EXT_PACKAGE}/"):
                if name == "default":
                    moved.append(item)
                    continue
                # Elsewhere a feature of the crate is asked for without bringing the crate in.
                item = item.replace(f"{EXT_PACKAGE}/", f"{EXT_PACKAGE}?/", 1)
            kept.append(item)
        features.append(f"{name} = {toml_list(kept)}")
    features.append(f"{ECOSYSTEM_FEATURE} = {toml_list([f'dep:{EXT_PACKAGE}', *moved])}")
    lines = [
        "# GENERATED by scripts/lib/z8_upstream_suite.py examples-run -- never committed.",
        "[workspace]",
        f"members = {toml_list(list(members))}",
        "",
        "[package]",
        'name = "zenoh-examples"',
        f'version = "{TAG}"',
        'edition = "2021"',
        "publish = false",
        "autoexamples = false",
        "",
        "[features]",
        *features,
    ]
    for table in ("dependencies", "dev-dependencies", "build-dependencies"):
        lines += ["", f"[{table}]"]
        for name, rhs in table_entries(examples_text, table):
            value = resolved(name, rhs, deps, {})
            if name == EXT_PACKAGE:
                if table != "dependencies" or not value.startswith("{"):
                    raise SystemExit(f"z8 examples: {EXT_PACKAGE} = {rhs} is not the dependency the harness makes optional")
                value = value[:-1].rstrip() + ", optional = true }"
            lines.append(f"{name} = {value}")
    lines += example_blocks(programs)
    if arm == "wz":
        lines += ["", "[patch.crates-io]", *family_patch()]
    lines.append("")
    return "\n".join(lines)


class Program(NamedTuple):
    """A program of the examples bridge: the package that holds it (`None` for the root package,
    `zenoh-examples`) and the features it requires."""

    package: str | None
    required: list[str]


def program_sources(pkg: pathlib.Path) -> dict[str, str]:
    return {p.stem: p.read_text(encoding="utf-8") for p in sorted((pkg / "examples").glob("*.rs"))}


def generate_z8_examples(src: pathlib.Path, out: pathlib.Path, arm: str) -> dict[str, Program]:
    """The examples workspace of one arm under `out`, and its programs: upstream's examples package as
    the root and upstream's ecosystem examples package (`EXT_EXAMPLES`) as a member beside it.

    Upstream's sources, its libraries and its build script are copied byte for byte and its lock is
    the starting lock of both arms, as the host parity package does. A build directory left by an
    earlier run is kept: each arm's graph is a long compile and only the packages' own files change."""
    provision(src)
    deps = workspace_dependencies((src / "Cargo.toml").read_text(encoding="utf-8"))
    pkg = src / "examples"
    text = (pkg / "Cargo.toml").read_text(encoding="utf-8")
    root_programs = example_requirements(text, program_sources(pkg))
    ext_pkg = src / EXT_PACKAGE / "examples"
    ext_text = (ext_pkg / "Cargo.toml").read_text(encoding="utf-8")
    ext_programs = example_requirements(ext_text, program_sources(ext_pkg), ecosystem=False)
    clash = sorted(set(root_programs) & set(ext_programs))
    if clash:
        raise SystemExit(f"z8 examples: both examples packages hold the programs {clash}")
    out.mkdir(parents=True, exist_ok=True)
    for child in out.iterdir():
        if child.name == "target":
            continue
        if child.is_dir():
            shutil.rmtree(child)
        else:
            child.unlink()
    shutil.copytree(pkg / "src", out / "src")
    shutil.copyfile(pkg / "build.rs", out / "build.rs")
    shutil.copytree(pkg / "examples", out / "examples")
    (out / "Cargo.toml").write_text(
        z8_examples_manifest(text, deps, arm, root_programs, members=(EXT_EXAMPLES,)), encoding="utf-8"
    )
    member = out / EXT_EXAMPLES
    shutil.copytree(ext_pkg / "src", member / "src")
    shutil.copytree(ext_pkg / "examples", member / "examples")
    # The second package asks for the first by upstream's workspace path; here the first is the root.
    (member / "Cargo.toml").write_text(
        resolved_manifest(ext_text, deps, {"zenoh-examples": ".."}, ext_programs), encoding="utf-8"
    )
    start_lock(src, out)
    pin = ROOT / "rust-toolchain.toml"
    if pin.is_file():
        shutil.copyfile(pin, out / "rust-toolchain.toml")
    programs = {name: Program(None, required) for name, required in root_programs.items()}
    programs.update({name: Program(EXT_EXAMPLES, required) for name, required in ext_programs.items()})
    return programs


def executable_of(text: str, name: str) -> pathlib.Path | None:
    """The program `name` that a `cargo build --message-format json-render-diagnostics` wrote."""
    for line in text.splitlines():
        if not line.startswith("{"):
            continue
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        target = message.get("target") or {}
        if (
            message.get("reason") == "compiler-artifact"
            and target.get("name") == name
            and "example" in target.get("kind", [])
            and message.get("executable")
        ):
            return pathlib.Path(message["executable"])
    return None


def build_command(name: str, program: Program) -> list[str]:
    """The `cargo build` of one program. A program of the root package is built with
    `EXAMPLES_FEATURES` and what it requires; one of the second package with what it requires
    only, because the features of the root are not that package's."""
    if program.package is None:
        selection: list[str] = []
        features = [*EXAMPLES_FEATURES, *(f for f in program.required if f not in EXAMPLES_FEATURES)]
    else:
        selection, features = ["-p", program.package], list(program.required)
    return [
        "cargo", "build", *selection, "--example", name,
        *(["--features", ",".join(features)] if features else []),
        "--message-format", "json-render-diagnostics",
    ]


def build_order(name: str, program: Program) -> tuple[int, str]:
    """The root's programs without the ecosystem crate first, then the root's that need it, then the
    second package's, which needs it too: the feature changes the root's library, and a build that
    turned it on and off between programs would rebuild that each time."""
    if program.package is not None:
        return (2, name)
    return (1 if ECOSYSTEM_FEATURE in program.required else 0, name)


def build_examples(
    pkg: pathlib.Path, programs: dict[str, Program], wanted: list[str], logs: pathlib.Path
) -> dict[str, pathlib.Path | list[str]]:
    """`program -> its executable`, or the first errors of its compile, for each of `wanted`. Each is
    compiled on its own, so a program that does not compile hides no other."""
    logs.mkdir(parents=True, exist_ok=True)
    built: dict[str, pathlib.Path | list[str]] = {}
    for name in sorted(wanted, key=lambda n: build_order(n, programs[n])):
        log = logs / f"{name}.log"
        rc = run(build_command(name, programs[name]), pkg, log, COMPILE_BOUND_S)
        exe = executable_of(log.read_text(encoding="utf-8", errors="replace"), name) if rc == 0 else None
        if exe is not None:
            built[name] = exe
        else:
            reason = "the build ran out of time" if rc is None else f"cargo exited {rc} and printed no error"
            built[name] = first_errors(log) or [reason]
    return built


def substitute(text: str, port: int) -> str:
    """`text` with the placeholders of the table (`z8_expectation_gate.PLACEHOLDERS`) given values."""
    return text.replace("{ep}", f"tcp/127.0.0.1:{port}").replace("{port}", str(port))


def free_port() -> int:
    """A TCP port of the loopback that nothing holds as the scenario starts."""
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class Running:
    """One program of a scenario, its output and its errors in a file each.

    A program the scenario stops is sent an interrupt, the CTRL-C upstream's programs say they wait
    for, and is killed if it has not ended `STOP_GRACE_S` later. Its process is a group of its own, so
    the interrupt is the program's alone."""

    def __init__(self, argv: list[str], out: pathlib.Path, err: pathlib.Path):
        self.out, self.err = out.open("wb"), err.open("wb")
        self.stopped = False
        if os.name == "posix":
            self.proc = subprocess.Popen(
                argv, cwd=out.parent, stdin=subprocess.DEVNULL, stdout=self.out, stderr=self.err,
                start_new_session=True, preexec_fn=raise_open_files_limit,
            )
        else:
            self.proc = subprocess.Popen(
                argv, cwd=out.parent, stdin=subprocess.DEVNULL, stdout=self.out, stderr=self.err,
                creationflags=subprocess.CREATE_NEW_PROCESS_GROUP,
            )

    def wait(self, seconds: float) -> bool:
        """Whether the program ended within `seconds`."""
        try:
            self.proc.wait(timeout=seconds)
            return True
        except subprocess.TimeoutExpired:
            return False

    def stop(self) -> None:
        if self.proc.poll() is not None:
            return
        self.stopped = True
        try:
            if os.name == "posix":
                os.killpg(self.proc.pid, signal.SIGINT)
            else:
                self.proc.send_signal(signal.CTRL_BREAK_EVENT)
        except OSError:
            # It ended between the poll and the signal.
            pass
        if not self.wait(STOP_GRACE_S):
            self.proc.kill()
            self.proc.wait()

    def ending(self) -> str:
        """`stopped` when the scenario ended the program, else `exit <status>`. On POSIX a program
        that was sent the interrupt and still returned a status of its own had ended by itself."""
        code = self.proc.returncode
        if self.stopped and not (os.name == "posix" and code is not None and code >= 0):
            return "stopped"
        return f"exit {code}"

    def close(self) -> None:
        self.out.close()
        self.err.close()


class Ran(NamedTuple):
    """What a scenario's programs did on one arm: the port it gave them, each role's lines of output,
    how each role ended, what each role that panicked said of it (`panic_reasons` of its errors) and
    the last line each role wrote to its errors, which is what a row the control does not show is
    read by: a role that returned an error or gave up says so there or in its last line of output,
    not in a panic."""

    port: int
    lines: dict[str, list[str]]
    endings: dict[str, str]
    panics: dict[str, list[str]] = {}
    last_errors: dict[str, str] = {}


class Unbuilt(NamedTuple):
    """A scenario that did not run on an arm: `program -> first errors` of what did not compile."""

    programs: dict[str, list[str]]


def run_scenario(row: gate.Scenario, built: dict[str, pathlib.Path | list[str]], logs: pathlib.Path) -> Ran | Unbuilt:
    """Run the roles of `row` in order on one arm, with their output under `logs`."""
    unbuilt = {
        role.program: built[role.program] for role in row.roles if not isinstance(built[role.program], pathlib.Path)
    }
    if unbuilt:
        return Unbuilt({program: errors for program, errors in unbuilt.items() if isinstance(errors, list)})
    logs.mkdir(parents=True, exist_ok=True)
    port = free_port()
    started: list[tuple[gate.Role, Running]] = []
    try:
        for role in row.roles:
            argv = [str(built[role.program]), *(substitute(arg, port) for arg in role.args)]
            running = Running(argv, logs / f"{role.name}.out", logs / f"{role.name}.err")
            started.append((role, running))
            if role.mode == "stand":
                time.sleep(SETTLE_S)
            elif not running.wait(role.seconds):
                running.stop()
        time.sleep(DRAIN_S)
    finally:
        for _role, running in started:
            running.stop()
            running.close()
    lines = {
        role.name: (logs / f"{role.name}.out").read_text(encoding="utf-8", errors="replace").splitlines()
        for role, _running in started
    }
    errors = {
        role.name: (logs / f"{role.name}.err").read_text(encoding="utf-8", errors="replace")
        for role, _running in started
    }
    panics = {name: panic_reasons(text) for name, text in errors.items()}
    last_errors = {name: last_line(text.splitlines()) for name, text in errors.items()}
    return Ran(
        port,
        lines,
        {role.name: running.ending() for role, running in started},
        {name: said for name, said in panics.items() if said},
        {name: said for name, said in last_errors.items() if said},
    )


def last_line(lines: list[str]) -> str:
    """The last line of `lines` that is not blank, its white space made one space and bounded."""
    for line in reversed(lines):
        if line.strip():
            return re.sub(r"\s+", " ", line).strip()[:160]
    return ""


def unshown_roles(stock: Ran, misses: list[gate.Observation]) -> str:
    """What each role of an observation the control does not show did instead, for a role that did not
    panic (`judge` gives a panicked role's own words): how it ended, its last line of output and its
    last line of errors."""
    said = ""
    for role in sorted({obs.role for obs in misses} - set(stock.panics)):
        parts = [f"ended {stock.endings.get(role, 'not run')}"]
        printed = last_line(stock.lines.get(role, []))
        if printed:
            parts.append(f"last printed {printed!r}")
        if stock.last_errors.get(role):
            parts.append(f"last wrote to its errors {stock.last_errors[role]!r}")
        said += f"; its {role} " + ", ".join(parts)
    return said


def shape(line: str) -> str:
    """A line with what differs from one run to the next made alike: an identity (8 or more hex digits
    with a letter among them: a session's id, a clock's), every number, every run of white space."""
    line = re.sub(r"\b(?=[0-9a-f]*[a-f])[0-9a-f]{8,}\b", "<id>", line)
    line = re.sub(r"\d+", "#", line)
    return re.sub(r"\s+", " ", line).strip()


def selected(obs: gate.Observation, ran: Ran) -> list[str]:
    """The lines of the observed role that contain the observation's text."""
    text = substitute(obs.text, ran.port)
    return [line for line in ran.lines.get(obs.role, []) if text in line]


def seen(obs: gate.Observation, ran: Ran) -> str:
    return ran.endings.get(obs.role, "not run") if obs.op == "exit" else str(len(selected(obs, ran)))


def met(obs: gate.Observation, ran: Ran) -> bool:
    if obs.op == "exit":
        return ran.endings.get(obs.role) == f"exit {obs.count}"
    count = len(selected(obs, ran))
    return count == obs.count if obs.op == "=" else count >= obs.count


def describe(obs: gate.Observation) -> str:
    return f"{obs.role} exit {obs.count}" if obs.op == "exit" else f"{obs.role} {obs.op}{obs.count} {obs.text}"


def unbuilt_text(unbuilt: Unbuilt) -> str:
    return "; ".join(f"{program}: {' | '.join(errors)}" for program, errors in sorted(unbuilt.programs.items()))


def judge(row: gate.Scenario, stock: Ran | Unbuilt, wz: Ran | Unbuilt) -> tuple[str, str]:
    """The verdict of a scenario and what it rests on. The stock arm is the control: a row it does not
    show judges nothing (`control`). Against it the wz arm is `no-compile`, `differs` (an observation
    it misses, a line it shapes otherwise, a role that ends otherwise) or `same`."""
    if isinstance(stock, Unbuilt):
        return "control", f"the stock arm did not compile {unbuilt_text(stock)}"
    misses = [obs for obs in row.observations if not met(obs, stock)]
    if misses:
        said = "".join(f"; its {role} panicked: {' | '.join(why)}" for role, why in sorted(stock.panics.items()))
        return "control", "the stock arm does not show " + "; ".join(
            f"{describe(obs)} (it shows {seen(obs, stock)})" for obs in misses
        ) + unshown_roles(stock, misses) + said
    if isinstance(wz, Unbuilt):
        return "no-compile", unbuilt_text(wz)
    differences: list[str] = []
    for obs in row.observations:
        if not met(obs, wz):
            differences.append(f"{describe(obs)}: stock {seen(obs, stock)}, wz {seen(obs, wz)}")
        elif obs.op != "exit":
            ours = {shape(line) for line in selected(obs, stock)}
            theirs = {shape(line) for line in selected(obs, wz)}
            if ours != theirs:
                differences.append(
                    f"{describe(obs)}: only stock {sorted(ours - theirs)[:2]}, only wz {sorted(theirs - ours)[:2]}"
                )
    for role in row.roles:
        if stock.endings[role.name] != wz.endings[role.name]:
            differences.append(f"{role.name} ended: stock {stock.endings[role.name]}, wz {wz.endings[role.name]}")
    if differences:
        return "differs", " || ".join(differences)
    return "same", "; ".join(f"{describe(obs)}: stock {seen(obs, stock)}, wz {seen(obs, wz)}" for obs in row.observations)


def report_cell(text: str, limit: int = 800) -> str:
    """`text` as one cell of a report: no tab, no line break, bounded."""
    return re.sub(r"[\t\r\n]+", " ", text)[:limit]


def examples_run(names: list[str], src: pathlib.Path, root: pathlib.Path) -> int:
    """Build both arms of the examples package, run each scenario (all, or the named) on both and write
    `root/report.tsv`, one verdict a scenario, with the programs' output under `root/report`."""
    rows = gate.parse_examples_table(gate.EXAMPLES_EXPECTED.read_text(encoding="utf-8"))
    chosen = names or list(rows)
    unknown = [name for name in chosen if name not in rows]
    if unknown:
        raise SystemExit(f"z8 examples: {gate.EXAMPLES_EXPECTED} declares no scenario {', '.join(unknown)}")
    wanted = sorted({role.program for name in chosen for role in rows[name].roles})
    report = root / "report"
    if report.exists():
        shutil.rmtree(report)
    built: dict[str, dict[str, pathlib.Path | list[str]]] = {}
    programs: dict[str, Program] = {}
    for arm in EXAMPLES_ARMS:
        pkg = root / arm
        programs = generate_z8_examples(src, pkg, arm)
        absent = [program for program in wanted if program not in programs]
        if absent:
            raise SystemExit(f"z8 examples: the table runs {absent}, which upstream's package does not have")
        built[arm] = build_examples(pkg, programs, wanted, report / "compile" / arm)
    out = [f"# arms: {' '.join(EXAMPLES_ARMS)}; features: {','.join(EXAMPLES_FEATURES)}"]
    unrun = sorted(set(programs) - {role.program for row in rows.values() for role in row.roles})
    if unrun:
        out.append(f"# programs of the package no scenario runs: {', '.join(unrun)}")
    print("\n".join(out), flush=True)
    for name in chosen:
        ran = {arm: run_scenario(rows[name], built[arm], report / name / arm) for arm in EXAMPLES_ARMS}
        status, detail = judge(rows[name], ran["stock"], ran["wz"])
        out.append(f"{name}\t{status}\t{report_cell(detail)}")
        print(out[-1], flush=True)
    (root / "report.tsv").write_text("\n".join(out) + "\n", encoding="utf-8")
    return 0


#: The open files a test process may hold. The soft limit of a shell is 1024, which a test that
#: opens a dozen sessions in one process passes (each session of this engine holds runtimes of its
#: own and a link to every peer it meets): the first thing to fail is the build of a runtime, long
#: before the test says anything about routing. A CI runner starts with 65,536.
NOFILE = 1 << 16


def raise_open_files_limit() -> None:
    """Raise the soft limit of open files to [`NOFILE`], or to the hard limit when that is lower."""
    try:
        import resource
    except ImportError:
        # Windows has no soft limit of open files to raise: a process holds handles up to memory.
        return

    soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    wanted = NOFILE if hard == resource.RLIM_INFINITY else min(NOFILE, hard)
    if soft != resource.RLIM_INFINITY and soft < wanted:
        resource.setrlimit(resource.RLIMIT_NOFILE, (wanted, hard))


#: A run that neither writes to its log nor spends `STALL_CPU_TICKS` clock ticks of CPU (its whole
#: process tree, cargo and the test binary) for this many seconds has its threads written into its
#: log, once per stall, and goes on to its bound as before (`Z8_STALL_S`; 0 turns it off). The
#: routing file's process-wide stop (2026-10-31: every thread asleep, two router loop threads in
#: a futex, 0 CPU) came once in about twelve runs and did not come back under a debugger: the
#: state of the stopped process is what is missing, and it is gone once the bound kills it.
STALL_S = int(os.environ.get("Z8_STALL_S", "120"))
STALL_POLL_S = 5
#: Less CPU than this in one poll is no progress: an idle runtime's timer wheel spends a tick now
#: and then, a stopped process none.
STALL_CPU_TICKS = 2
#: Frames per thread of the stack `gdb` is asked for.
STALL_FRAMES = 40


def stat_fields(text: str) -> tuple[str, int, int] | None:
    """The state letter, the parent pid and the CPU (user + system, in clock ticks) of a
    `/proc/<pid>/stat` or `/proc/<pid>/task/<tid>/stat` text. The name is in parentheses and may
    hold anything, so the fields are those after the LAST closing one."""
    close = text.rfind(")")
    if close < 0:
        return None
    f = text[close + 2 :].split()
    try:
        return f[0], int(f[1]), int(f[11]) + int(f[12])
    except (IndexError, ValueError):
        return None


def read_text(path: pathlib.Path) -> str:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def process_tree(root: int) -> list[int]:
    """`root` and every process below it, parents first; empty where there is no `/proc`."""
    proc = pathlib.Path("/proc")
    children: dict[int, list[int]] = {}
    for entry in proc.glob("[0-9]*"):
        fields = stat_fields(read_text(entry / "stat"))
        if fields:
            children.setdefault(fields[1], []).append(int(entry.name))
    if not (proc / str(root)).is_dir():
        return []
    tree, todo = [], [root]
    while todo:
        pid = todo.pop(0)
        tree.append(pid)
        todo.extend(sorted(children.get(pid, [])))
    return tree


def tree_cpu_ticks(pids: list[int]) -> int:
    return sum((stat_fields(read_text(pathlib.Path(f"/proc/{pid}/stat"))) or ("", 0, 0))[2] for pid in pids)


def stall_report(root: int, why: str) -> str:
    """Every process and thread of the tree under `root`: state, CPU, kernel wait channel and
    name, read from `/proc` without any privilege; then each process but cargo's own as `gdb`
    sees its threads. `gdb` attaches only where the host lets a non-ancestor trace
    (`kernel.yama.ptrace_scope` 0): a refusal is written as it comes, and the record bx itself
    takes of a run that stays idle for ten minutes holds the stacks then, since bx's first process
    of a run is an ancestor of the test."""
    scope = read_text(pathlib.Path("/proc/sys/kernel/yama/ptrace_scope")).strip() or "?"
    lines = [f"z8-stall: {why}; root pid={root} ptrace_scope={scope}"]
    pids = process_tree(root)
    if not pids:
        lines.append("z8-stall: no /proc entry for the run: nothing to read on this host")
    gdb = shutil.which("gdb")
    for pid in pids:
        base = pathlib.Path(f"/proc/{pid}")
        state, ppid, ticks = stat_fields(read_text(base / "stat")) or ("?", 0, 0)
        cmd = read_text(base / "cmdline").replace("\0", " ").strip()[:300]
        lines.append(f"z8-stall: process pid={pid} ppid={ppid} state={state} cpu_ticks={ticks} cmd={cmd}")
        for task in sorted(base.glob("task/[0-9]*"), key=lambda p: int(p.name)):
            t_state, _, t_ticks = stat_fields(read_text(task / "stat")) or ("?", 0, 0)
            lines.append(
                f"z8-stall: thread pid={pid} tid={task.name} state={t_state} cpu_ticks={t_ticks}"
                f" wchan={read_text(task / 'wchan').strip() or '?'} name={read_text(task / 'comm').strip()}"
            )
        if read_text(base / "comm").strip() == "cargo":
            continue
        if not gdb:
            lines.append(f"z8-stall: gdb pid={pid}: no gdb on this host")
            continue
        try:
            seen = subprocess.run(
                [gdb, "-batch", "-nx", "-p", str(pid), "-ex", "set pagination off",
                 "-ex", f"thread apply all bt {STALL_FRAMES}"],
                capture_output=True,
                text=True,
                errors="replace",
                timeout=120,
            )
            told = (seen.stdout + seen.stderr).splitlines()
        except (OSError, subprocess.TimeoutExpired) as e:
            told = [f"gdb did not answer: {e}"]
        lines.extend(f"z8-stall: gdb pid={pid}: {line}" for line in told)
    return "\n".join(lines) + "\n"


def write_beside(fh, text: str) -> None:
    """Append `text` to a log a child is writing: the child shares the file's offset, and a
    stalled child writes nothing meanwhile."""
    fh.flush()
    os.write(fh.fileno(), text.encode("utf-8", errors="replace"))


def end_tree(proc: subprocess.Popen) -> None:
    """Kill the run and every process below it: killing cargo alone left its test binary running
    with no one to read it."""
    for pid in reversed(process_tree(proc.pid)[1:]):
        try:
            os.kill(pid, 9)
        except OSError:
            pass
    proc.kill()
    proc.wait()


def run(
    cmd: list[str], cwd: pathlib.Path, log: pathlib.Path, bound: int, env: dict[str, str] | None = None
) -> int | None:
    """Run `cmd` into `log` for at most `bound` seconds: its exit status, or `None` when the bound
    ended it. A stall (`STALL_S`) and the end at the bound write the run's threads into the log
    first ([`stall_report`]). `env`, when given, is the whole environment of the run."""
    with log.open("w", encoding="utf-8") as fh:
        proc = subprocess.Popen(
            cmd,
            cwd=cwd,
            env=env,
            stdout=fh,
            stderr=subprocess.STDOUT,
            # `preexec_fn` exists only where processes fork; elsewhere there is no limit to raise.
            preexec_fn=raise_open_files_limit if os.name == "posix" else None,
        )
        deadline = time.monotonic() + bound
        size, ticks, still_since, told = -1, -1, time.monotonic(), False
        while True:
            left = deadline - time.monotonic()
            if left <= 0:
                write_beside(fh, stall_report(proc.pid, f"the bound of {bound} s ended the run"))
                end_tree(proc)
                return None
            try:
                return proc.wait(timeout=min(STALL_POLL_S, left))
            except subprocess.TimeoutExpired:
                pass
            # A host with no `/proc` (Windows) has no CPU to read and no threads to name.
            if STALL_S <= 0 or not os.path.isdir("/proc"):
                continue
            now = time.monotonic()
            now_size, now_ticks = log.stat().st_size, tree_cpu_ticks(process_tree(proc.pid))
            progressed = now_size != size or now_ticks - ticks >= STALL_CPU_TICKS
            size, ticks = now_size, now_ticks
            if progressed:
                still_since, told = now, False
            elif not told and now - still_since >= STALL_S:
                write_beside(
                    fh,
                    stall_report(
                        proc.pid,
                        f"no output and under {STALL_CPU_TICKS} CPU ticks per {STALL_POLL_S} s"
                        f" for {int(now - still_since)} s",
                    ),
                )
                # The report is not progress: the next poll measures from what it left.
                size, told = log.stat().st_size, True


def first_errors(log: pathlib.Path) -> list[str]:
    """The compiler's first errors of a build's log, as many as a report keeps."""
    return first_error.first_errors(log.read_text(encoding="utf-8", errors="replace"), 3)


def failed_tests(log: pathlib.Path) -> list[str]:
    return re.findall(r"^test (\S+) \.\.\. FAILED", log.read_text(encoding="utf-8", errors="replace"), re.M)


def named(tests: list[str], most: int = 8) -> str:
    """The names of a row's failed tests, whole, and how many more there are."""
    return ", ".join([*tests[:most], *([f"and {len(tests) - most} more"] if len(tests) > most else [])])


def panic_reasons(text: str, limit: int = 3, place: bool = False) -> list[str]:
    """The distinct first lines of the panic messages of a run, most frequent first.

    The message is the line after `panicked at <place>:`; a run with a hundred failures that all say
    one thing is one reason, which is what the table of recorded differences is made of. With
    `place` the line of the test that panicked leads the message (`Z8_PLACES`): a test that has
    several assertions of one text says which one failed."""
    seen: dict[str, int] = {}
    for m in re.finditer(r"panicked at ([^\n]*):\n([^\n]*)", text):
        msg = re.sub(r"\s+", " ", m.group(2)).strip()[:160]
        if place:
            msg = f"{m.group(1)} {msg}"
        seen[msg] = seen.get(msg, 0) + 1
    return [f"{n}x {msg}" for msg, n in sorted(seen.items(), key=lambda kv: -kv[1])[:limit]]


def counts(text: str) -> tuple[int, int, int]:
    """`(passed, failed, ignored)` summed over the `test result:` lines of a run.

    A run that selects no test exits 0, so an exit status alone grades nothing: a file whose tests
    are compiled out by a feature it was not given is `empty`, not `pass`."""
    p = f = i = 0
    for m in re.finditer(r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored", text):
        p, f, i = p + int(m.group(1)), f + int(m.group(2)), i + int(m.group(3))
    return p, f, i


#: The features of the build the tests are run in, upstream's own CI selection first: the unstable
#: surface, shared memory and the four transports the top crate carries (upstream's defaults are
#: all of them, and the authentication file opens tls and quic listeners without a `cfg` that
#: would leave it out of a build that lacks them). `Z8_FEATURES` replaces it (a second arm is
#: `unstable,internal`, which the harness runs apart because `internal` is the arm in which a
#: file may ask for a `Runtime`).
DEFAULT_FEATURES = "unstable,shared-memory,transport_tcp,transport_udp,transport_tls,transport_quic"

#: Features a file asks for beyond the build's, because its tests are compiled out without them
#: (the entry of the `regions` test directory opens with `#![cfg(feature = "internal")]`:
#: measured as 0 tests under the default, 126 with the feature; `keyexpr` and `atexit` hold tests
#: that only the feature compiles in: 16 against 15, and the close that runs in the background).
#: `session` asks for a `Runtime` of the node (`open_pairs_runtime`, `session::init`).
FILE_FEATURES = {
    "regions": ("internal",),
    "keyexpr": ("internal",),
    "atexit": ("internal",),
    "session": ("internal",),
}

#: Files whose tests each run in a process of their own, as upstream's CI runs them (nextest starts
#: one process per test). Every scenario module of `regions` installs its capture subscriber with
#: `tracing::subscriber::set_global_default(..).ok()`, which a process takes once: in a run of the
#: whole file only the first module (scenario 1) records anything, and the span counts of the
#: others read 0 whatever the node does. One `cargo test` over the file measures the harness.
ISOLATED_FILES = {"regions"}


def isolated_files() -> set[str]:
    """`ISOLATED_FILES` and the files `Z8_ISOLATE` names (comma separated): a flake of one test of
    any other file is measured by running that test alone, again and again (`Z8_ONLY`,
    `Z8_REPEAT`), which only an isolated file does."""
    return ISOLATED_FILES | {n for n in os.environ.get("Z8_ISOLATE", "").split(",") if n}


def listed_tests(base: list[str], cwd: pathlib.Path, env: dict[str, str] | None) -> str:
    """What the test program of `base` lists: a `<test>: test` line for each test."""
    return subprocess.run(
        [*base, "--", "--list", "--format", "terse"], cwd=cwd, env=env, capture_output=True, text=True
    ).stdout


def isolated_run(
    base: list[str], cwd: pathlib.Path, log: pathlib.Path, bound: int, env: dict[str, str] | None,
    listing: str, runner: Callable[..., int | None], now: Callable[[], float],
) -> int | None:
    """Run each test `listing` names (`listed_tests`) in its own process by `runner` (`run`); the logs
    are joined, the status is the worst. `now` is the clock in seconds the bound is read on.

    `bound` is for the whole file. `None` when it ran out. A test past `TEST_BOUND_S` is written as a
    failure, in the words the harness of a file writes one, and the file goes on."""
    tests = re.findall(r"^(\S+): test$", listing, re.M)
    # A flake is measured by running the same tests again and again: `Z8_ONLY` keeps the tests
    # whose name contains it (one scenario module, say `scenario7::`), `Z8_REPEAT` runs each that
    # many times. Both default to the whole file once, which is what the table of outcomes reads.
    only = os.environ.get("Z8_ONLY", "")
    tests = [t for t in tests if only in t] * int(os.environ.get("Z8_REPEAT", "1"))
    deadline = now() + bound
    status: int | None = 0
    with log.open("w", encoding="utf-8") as fh:
        for test in tests:
            left = int(deadline - now())
            if left <= 0:
                return None
            bounded = min(left, TEST_BOUND_S)
            one = log.with_name(log.name + ".one")
            rc = runner([*base, "--", "--exact", test, "--test-threads=1"], cwd, one, bounded, env)
            text = one.read_text(encoding="utf-8", errors="replace")
            if rc is None and bounded < left:
                text += (f"\ntest {test} ... FAILED (no end in {bounded} s)\n"
                         "test result: FAILED. 0 passed; 1 failed; 0 ignored\n")
                rc = 1
            fh.write(text)
            if rc != 0:
                show_failure(test, text, log.with_name(FAILED_RUNS))
            one.unlink()
            if rc is None:
                return None
            if rc != 0:
                status = rc
    return status


def panics(text: str) -> list[str]:
    """Each panic of a run once, in the order of the first: where it was and its whole message, at most
    `SHOW_PANIC` lines, without the backtrace. The two sides of an `assert_eq` are in it."""
    said = re.finditer(r"^thread '.*panicked at .*:\n((?:(?!stack backtrace:|note: ).*\n?)*)", text, re.M)
    return list(dict.fromkeys("\n".join(m.group(0).splitlines()[:SHOW_PANIC]) for m in said))


def show_failure(test: str, text: str, kept: pathlib.Path) -> None:
    """Add what a failed test wrote to `kept` (`FAILED_RUNS`), and print its panics and its last
    `SHOW_FAILS` lines."""
    with gzip.open(kept, "at", encoding="utf-8") as fh:
        fh.write(f"=== failed run of {test}\n{text}\n")
    if SHOW_FAILS <= 0:
        return
    print(f"--- failed run of {test} (its panics and last {SHOW_FAILS} lines; whole in {kept.name})")
    print("\n".join(panics(text)))
    print("\n".join(text.splitlines()[-SHOW_FAILS:]))
    twice = heard_twice(text)
    for line in twice[:SHOW_TWICE]:
        print(f"heard twice: {line}")
    if len(twice) > SHOW_TWICE:
        print(f"heard twice: {len(twice) - SHOW_TWICE} more, in the run log")
    print("--- end of the failed run", flush=True)


#: A line's time, then the engine's routing trace of a node: what it takes, what it decides at a
#: region's boundary, and what it sends (`wz_router_core::router_forward`).
_ROUTED = r"T(\d\d:\d\d:\d\d\.\d+)Z .*?wz::routing: node (\w+) "
_SAMPLE = r"push ts=(\w+/(\w+))"
_TAKES = re.compile(_ROUTED + r"receives from face FaceId\(\d+\) \(remote Some\(Zid\((\w+)\)\), "
                    r"region (.+)\): " + _SAMPLE)
_CROSSES = re.compile(_ROUTED + r"crossing " + _SAMPLE
                      + r" .+ -> (.+) src=\S+ fwd=\S+ dst=Some\(Zid\((\w+)\)\): (.+)")
_SENDS = re.compile(_ROUTED + r"sends to face FaceId\(\d+\) \(remote Some\(Zid\((\w+)\)\)\): " + _SAMPLE)


def heard_twice(text: str) -> list[str]:
    """One line for each sample the routing trace of a run shows a session hearing more than once, by
    the time and the road of each hearing.

    Upstream's tests assert that no subscriber holds two samples of one timestamp and say neither
    which nor from where. A node that routes takes one sample over several roads by design, so the
    ends alone are read: the sessions the trace sends to and names no decision of. A session hears
    its own sample from itself, and a peer hears one of its region from the peer that stamped it;
    the trace writes neither, so one that a router brings on top of either is a second hearing."""
    nodes: set[str] = set()
    region: dict[tuple[str, str], str] = {}
    verdict: dict[tuple[str, str, str], str] = {}
    sent: dict[tuple[str, str, str], list[tuple[str, str]]] = {}
    for raw in text.splitlines():
        if "wz::routing" not in raw:
            continue
        line = re.sub(r"\x1b\[[0-9;]*m", "", raw)
        if took := _TAKES.search(line):
            _, node, remote, landed, _, _ = took.groups()
            nodes.add(node)
            region[node, remote] = landed
        elif crossed := _CROSSES.search(line):
            _, node, sample, _, landed, remote, decided = crossed.groups()
            nodes.add(node)
            region[node, remote] = landed
            verdict[node, sample, remote] = decided
        elif gave := _SENDS.search(line):
            at, node, remote, sample, stamped = gave.groups()
            nodes.add(node)
            sent.setdefault((sample, stamped, remote), []).append((at, node))
    out = []
    for (sample, stamped, end), roads in sent.items():
        if end in nodes:
            continue
        first = []
        if stamped == end:
            first = ["from itself, which stamped it"]
        elif stamped not in nodes:
            beside = [node for _, node in roads
                      if "mode: Peer" in region.get((node, end), "")
                      and region.get((node, end)) == region.get((node, stamped))]
            if beside:
                first = [f"from {stamped}, a peer of its region at {beside[0]}"]
        if len(first) + len(roads) < 2:
            continue
        brought = [f"at {at} from {node} ({verdict.get((node, sample, end), 'no crossing')})"
                   for at, node in roads]
        out.append(f"{end} hears {sample} {'; '.join(first + brought)}")
    return out


def failure_texts(text: str) -> list[tuple[str, str]]:
    """`(test, what it wrote)` of each failed test of a file run in one process: the blocks its
    harness prints under `failures:` once every test ended."""
    blocks = re.split(r"^---- (\S+) stdout ----\n", text, flags=re.M)
    # What follows the last block, the list of names the harness ends with, is none of its test's.
    return [(test, wrote.split("\nfailures:\n")[0].strip("\n"))
            for test, wrote in zip(blocks[1::2], blocks[2::2])]


class Build(NamedTuple):
    """What one row of the report builds and runs: its `cargo test`, where, and in which environment."""

    base: list[str]
    cwd: pathlib.Path
    env: dict[str, str] | None


def row_build(name: str, out: pathlib.Path, features: str, coop_features: list[str] | None) -> Build:
    if name.startswith(EXT_PREFIX):
        # `Z8_FEATURES` are features of the suite's package; the crate's rows take their own.
        return Build(ext_command(name, coop_features), out / EXT_WORKSPACE, ext_env(out))
    wanted = [f for f in FILE_FEATURES.get(name, ()) if f not in features.split(",")]
    flags = ["--features", ",".join([*filter(None, [features]), *wanted])] if features or wanted else []
    return Build(["cargo", "test", "--test", name, *flags], out, None)


#: The line `cargo tree` prints of a package: its name and version, a tab, the features it resolved with.
TREE_FORMAT = "{p}\t{f}"
#: The engines of the family's `zenoh`, each with the feature that selects it.
ENGINE_FEATURES = {"tokio": TOKIO_ENGINE_FEATURE, "coop": COOP_ENGINE_FEATURE}


def tree_command(base: list[str]) -> list[str]:
    """The `cargo tree` of the graph a row's `cargo test` builds: the same package and features. Its
    target selection is left out, which `cargo tree` does not take and which selects no feature."""
    kept = list(base[2:])
    if "--lib" in kept:
        kept.remove("--lib")
    if "--test" in kept:
        at = kept.index("--test")
        del kept[at:at + 2]
    return ["cargo", "tree", *kept, "--prefix", "none", "--format", TREE_FORMAT]


def graph_engine_findings(tree: str, engine: str) -> list[str]:
    """Why a graph (what `tree_command` prints of it) is no measurement of `engine`: a `zenoh` in it
    that does not resolve with that engine's feature, or that resolves with another's, or no
    `zenoh` at all, which a reader that lost the format would see in every graph."""
    found: list[str] = []
    seen = 0
    for line in tree.splitlines():
        package, _, features = line.partition("\t")
        if not package.startswith("zenoh v"):
            continue
        seen += 1
        held = set(features.removesuffix(" (*)").split(","))
        selected = sorted(name for name, feature in ENGINE_FEATURES.items() if feature in held)
        if selected != [engine]:
            found.append(f"{package} selects {' and '.join(selected) or 'no engine'}, not {engine} alone")
    if not seen:
        found.append("the graph holds no zenoh")
    return sorted(set(found))


class Graph(NamedTuple):
    """What `cargo tree` said of a row's graph: the packages, or why the graph does not resolve."""

    resolved: bool
    text: str


class MixedEngine(Exception):
    """The graph of a row is not the arm's engine: nothing of the arm is measured."""


def measured_rows(builds: dict[str, Build], engine: str | None, graph_of: Callable[[Build], Graph],
                  row_of: Callable[[str, Build], str]) -> list[str]:
    """The report's rows of `builds`, each measured by `row_of`. First the graph of every row is
    read (`graph_of`, once for the rows that share one) and held to `engine`, so no row is
    compiled of an arm one of whose rows would measure the other engine (`MixedEngine`). A graph that
    does not resolve is its row's outcome and the row is not built: its engine was not read. With no
    `engine` (upstream's own crates) there is nothing to hold."""
    graphs: dict[tuple[str, ...], Graph] = {}
    broken: dict[str, str] = {}
    mixed: list[str] = []
    for name, build in builds.items():
        if engine is None:
            continue
        key = (str(build.cwd), *tree_command(build.base))
        if key not in graphs:
            graphs[key] = graph_of(build)
        graph = graphs[key]
        if not graph.resolved:
            broken[name] = " | ".join(first_error.first_errors(graph.text, 3)) or "the graph does not resolve"
            continue
        mixed += [f"{name}: {finding}" for finding in graph_engine_findings(graph.text, engine)]
    if mixed:
        raise MixedEngine("\n".join(mixed))
    return [f"{name}\tno-compile\t{broken[name]}" if name in broken else row_of(name, build)
            for name, build in builds.items()]


def read_graph(build: Build) -> Graph:
    made = subprocess.run(
        tree_command(build.base), cwd=build.cwd, env=build.env, capture_output=True, text=True,
        timeout=COMPILE_BOUND_S,
    )
    return Graph(made.returncode == 0, made.stdout if made.returncode == 0 else made.stderr)


def measure_row(name: str, build: Build, report: pathlib.Path) -> str:
    """The report's row of `name`: its test target compiled, then run."""
    base, cwd, env = build
    clog, rlog = report / f"{name}.compile.log", report / f"{name}.run.log"
    rc = run([*base, "--no-run"], cwd, clog, COMPILE_BOUND_S, env)
    if rc != 0:
        return f"{name}\tno-compile\t{' | '.join(first_errors(clog))}"
    if name in isolated_files():
        rc = isolated_run(base, cwd, rlog, run_bound(name), env, listed_tests(base, cwd, env), run, time.monotonic)
    else:
        rc = run([*base, "--", "--test-threads=1"], cwd, rlog, run_bound(name), env)
        for test, wrote in failure_texts(rlog.read_text(encoding="utf-8", errors="replace")):
            show_failure(f"{name} {test}", wrote, report / FAILED_RUNS)
    text = rlog.read_text(encoding="utf-8", errors="replace")
    passed, failed, ignored = counts(text)
    ran = f"ran={passed + failed} passed={passed} ignored={ignored}"
    if rc is None:
        return f"{name}\ttimeout\t{ran}"
    if rc == 0 and passed + failed == 0:
        return f"{name}\tempty\t{ran}"
    if rc == 0:
        return f"{name}\tpass\t{ran}"
    reasons = " || ".join(panic_reasons(text, place=bool(os.environ.get("Z8_PLACES"))))
    return f"{name}\tfail\t{ran} [{named(failed_tests(rlog))}] {reasons}"


def report_head(features: str, engine: str | None) -> list[str]:
    """The report's comment lines, the engine it measured first: what the gate holds a report to its
    table by (`z8_expectation_gate.engine_findings`). The control's is `upstream`, which no table grades."""
    return [
        f"{gate.ENGINE_LINE}{engine or 'upstream'}",
        f"# features: {features or '(none)'}",
        f"# {EXT_PACKAGE}: features {EXT_FEATURES}, and none for {EXT_PREFIX}lib-stable",
    ]


def measure(names: list[str], out: pathlib.Path, engine: str | None, coop_features: list[str] | None) -> int:
    report = out / "report"
    report.mkdir(exist_ok=True)
    (report / FAILED_RUNS).write_bytes(b"")
    features = os.environ.get("Z8_FEATURES", DEFAULT_FEATURES)
    builds = {name: row_build(name, out, features, coop_features) for name in names}
    try:
        rows = measured_rows(builds, engine, read_graph, lambda name, build: measure_row(name, build, report))
    except MixedEngine as mixed:
        for line in str(mixed).splitlines():
            print(f"z8: engine guard: {line}", file=sys.stderr)
        print(f"z8: FAIL: the graph is not the {engine} arm's, so no row was measured", file=sys.stderr)
        return 1
    text = "\n".join([*report_head(features, engine), *rows])
    (out / "report.tsv").write_text(text + "\n", encoding="utf-8")
    print(text)
    return 0



def selftest_parts() -> None:
    # Red when the parts stop partitioning the rows, the examples leave their part, or a name that
    # is no part is taken for one.
    names = ["a", "b", "c", "d", "e"]
    weights = {"a": 50, "b": 40, "c": 30, "d": 20, "e": 10}
    dealt = [part_rows(p, names, False, weights, []) for p in fleet_parts(3)]
    assert sorted(n for rows in dealt for n in rows) == names, dealt
    assert dealt[-1] == [], dealt
    assert all(len(rows) == len(set(rows)) for rows in dealt), dealt
    # Heaviest first to the least loaded: a | b, then e onto b's 40 | c, then d onto c's 30.
    assert dealt[0] == ["a"] and dealt[1] == ["b", "e"] and dealt[2] == ["c", "d"], dealt
    assert part_rows(EXAMPLES_PART, ["s1", "s2"], True, {}, []) == ["s1", "s2"]
    assert part_rows("shard-0-of-3", ["s1", "s2"], True, {}, []) == []
    notes: list[str] = []
    assert sorted(part_rows("shard-0-of-2", names, False, {}, notes)
                  + part_rows("shard-1-of-2", names, False, {}, notes)) == names
    assert notes, "rows with no weight are said"
    for bad in ("shard-3-of-3", "shard-1", "all", "shard-01-of-3"):
        try:
            part_rows(bad, names, False, weights, [])
        except ValueError:
            continue
        raise AssertionError(f"{bad!r} was taken for a part")
    assert fleet_parts()[-1] == EXAMPLES_PART and len(fleet_parts()) == FLEET_SHARDS + 1
    # The cooperative arm's lane is the same shards of the same rows and has no part for the
    # examples: a unit of it that named that part would run nothing and pass.
    assert fleet_parts(bridge=False) == fleet_parts()[:-1], fleet_parts(bridge=False)
    assert part_rows("shard-1-of-3", names, False, weights, [], bridge=False) == dealt[1]
    try:
        part_rows(EXAMPLES_PART, names, False, weights, [], bridge=False)
    except ValueError as refused:
        assert "Layer Z8c" in str(refused) and "or examples" not in str(refused), refused
    else:
        raise AssertionError("a part of the examples bridge was taken by the arm that has none")


def selftest_argv() -> None:
    # Red when a form the lane writes (run-ci.sh, layer_z8_upstream_suite: an option between the
    # command and its names) is refused or loses its names.
    def read(argv: list[str]) -> argparse.Namespace:
        try:
            return read_argv(argv)[1]
        except SystemExit as exc:
            raise AssertionError(f"{argv!r} was refused") from exc

    args = read(["part-rows", "--part", "shard-0-of-6", "acl", "zenoh-ext.lib"])
    assert (args.command, args.part, args.names, args.examples) == (
        "part-rows", "shard-0-of-6", ["acl", "zenoh-ext.lib"], False), args
    args = read(["part-rows", "--part", "examples", "--examples", "s1", "s2"])
    assert (args.command, args.part, args.names, args.examples) == ("part-rows", "examples", ["s1", "s2"], True), args
    args = read(["part-rows", "--part", "shard-1-of-6"])
    assert (args.command, args.names) == ("part-rows", []), args
    args = read(["measure", "acl", "qos"])
    assert (args.command, args.names) == ("measure", ["acl", "qos"]), args
    args = read(["examples", "--arm", "wz", "--engine", "coop"])
    assert (args.command, args.arm, args.engine, args.names) == ("examples", "wz", "coop", []), args
    args = read(["examples-features", "--arm", "wz", "--engine", "coop"])
    assert (args.command, args.arm, args.engine, args.names) == ("examples-features", "wz", "coop", []), args
    args = read(["engine-pair"])
    assert (args.command, args.names) == ("engine-pair", []), args
    for argv in (["measure", "--engine", "coop", "acl", "qos"], ["parts", "--engine", "coop"],
                 ["part-rows", "--engine", "coop", "--part", "shard-0-of-6", "acl"], ["generate", "--engine", "coop"]):
        args = read(argv)
        assert (args.command, args.engine) == (argv[0], "coop"), args
        assert args.names == [a for a in argv if a in ("acl", "qos")], args
    assert read(["measure", "acl"]).engine == "tokio", "the arm of a measurement that names none is the default's"
    for argv in (["examples-run", "--engine", "coop"], ["engine-pair", "--engine", "coop"]):
        assert engine_refusal(read(argv), False), argv
    assert engine_refusal(read(["measure", "--engine", "coop"]), True), "the control has no cooperative arm"
    assert engine_refusal(read(["measure", "--engine", "coop"]), False) is None
    assert engine_refusal(read(["measure"]), True) is None
    args = read(["--selftest"])
    assert args.selftest and args.command is None, args


def selftest_one_hung_test() -> None:
    """A test of an isolated file that does not end costs its own bound and is a failure by its name,
    and the tests behind it are judged. Turned red by a file that stops at the test that hung, or by
    a hung test that leaves no failure in the counts."""
    ran: list[tuple[str, int]] = []
    clock = [0.0]

    def runner(cmd: list[str], _cwd: pathlib.Path, log: pathlib.Path, bound: int, _env: object) -> int | None:
        test = cmd[cmd.index("--exact") + 1]
        ran.append((test, bound))
        if test == "m::hangs":
            clock[0] += bound
            log.write_text("running 1 test\ntest m::hangs ... waiting\n", encoding="utf-8")
            return None
        log.write_text(f"running 1 test\ntest {test} ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored\n",
                       encoding="utf-8")
        return 0

    with tempfile.TemporaryDirectory() as made:
        here = pathlib.Path(made)
        listing = "m::first: test\nm::hangs: test\nm::last: test\n"
        log = here / "file.run.log"
        base = ["cargo", "test"]

        def isolated(bound: int) -> int | None:
            return isolated_run(base, here, log, bound, None, listing, runner, lambda: clock[0])

        with contextlib.redirect_stdout(io.StringIO()) as told:
            status = isolated(10 * TEST_BOUND_S)
        text = log.read_text(encoding="utf-8")
        assert [t for t, _ in ran] == ["m::first", "m::hangs", "m::last"], ran
        assert all(bound <= TEST_BOUND_S for _, bound in ran), ran
        assert status not in (0, None) and counts(text) == (2, 1, 0), (status, text)
        assert failed_tests(log) == ["m::hangs"], text
        assert "failed run of m::hangs" in told.getvalue(), told.getvalue()
        # Red if a failed test's run is kept in part, or one that passed is kept.
        with gzip.open(log.with_name(FAILED_RUNS), "rt", encoding="utf-8") as fh:
            kept = fh.read()
        assert kept.startswith("=== failed run of m::hangs\nrunning 1 test\ntest m::hangs ... waiting\n"), kept
        assert "m::first" not in kept and "m::last" not in kept, kept
        # The bound of the whole file still ends it: a test cut by what is left of that is no verdict.
        with contextlib.redirect_stdout(io.StringIO()):
            assert isolated(5) is None
    whole = ("running 2 tests\ntest a ... FAILED\n\nfailures:\n\n---- a stdout ----\n"
             "thread 'a' panicked at src/x.rs:1:2:\nboom\n\n---- b stdout ----\nsaid\n\n"
             "failures:\n    a\n    b\n\ntest result: FAILED. 0 passed; 2 failed; 0 ignored\n")
    assert failure_texts(whole) == [("a", "thread 'a' panicked at src/x.rs:1:2:\nboom"), ("b", "said")], failure_texts(whole)
    assert failure_texts("test result: ok. 1 passed; 0 failed; 0 ignored\n") == []
    # Red if a name is cut or the names left out are not counted.
    assert named(["m::a", "m::b"], 2) == "m::a, m::b" and named(["m::a", "m::b", "m::c"], 1) == "m::a, and 2 more"


def selftest_panics() -> None:
    # Red when a side of an `assert_eq` is left out, the backtrace is taken with it, or one panic is told
    # twice; and when a second failure takes the place of the first in what is kept.
    told = ("thread 'm::a' (42) panicked at tests/m.rs:5:9:\nassertion `left == right` failed\n  left: 1\n right: 2\n")
    trace = "stack backtrace:\n   0: begin\nnote: Some details are omitted\n"
    other = "thread 'main' panicked at src/x.rs:1:2:\nboom\n"
    text = f"running 1 test\n{told}{trace}{other}note: run with\n{told}{trace}test m::a ... FAILED\n"
    assert panics(text) == [told.strip("\n"), other.strip("\n")], panics(text)
    assert panics("test result: ok. 1 passed; 0 failed; 0 ignored\n") == []
    long = "thread 'main' panicked at src/x.rs:1:2:\n" + "line\n" * 100
    assert len(panics(long)[0].splitlines()) == SHOW_PANIC, panics(long)
    with tempfile.TemporaryDirectory() as made, contextlib.redirect_stdout(io.StringIO()) as printed:
        kept = pathlib.Path(made) / FAILED_RUNS
        kept.write_bytes(b"")
        show_failure("m::a", text, kept)
        show_failure("m::b", other, kept)
        with gzip.open(kept, "rt", encoding="utf-8") as fh:
            whole = fh.read()
    # Red if a lane's answer is asked for another file than the one written here.
    asked = (pathlib.Path(__file__).parent / "postsubmit_forms.py").read_text(encoding="utf-8")
    assert f'"target/z8-suite-coop/report/{FAILED_RUNS}"' in asked, FAILED_RUNS
    assert whole == f"=== failed run of m::a\n{text}\n=== failed run of m::b\n{other}\n", whole
    assert "  left: 1\n right: 2\n" in printed.getvalue(), printed.getvalue()


def selftest_heard_twice() -> None:
    # Red when a second hearing goes unsaid, is said without its time and road, or a sample that a
    # router takes over two roads is called one.
    def at(ms: int, said: str) -> str:
        return f"\x1b[2m2026-01-01T00:00:00.{ms:03}Z\x1b[0m DEBUG wz::routing: node {said}"

    def takes(ms: int, node: str, remote: str, landed: str, sample: str) -> str:
        return at(ms, f"{node} receives from face FaceId(1) (remote Some(Zid({remote})), region {landed}): "
                      f"push ts={sample}")

    def sends(ms: int, node: str, remote: str, sample: str) -> str:
        return at(ms, f"{node} sends to face FaceId(2) (remote Some(Zid({remote}))): push ts={sample}")

    def crosses(ms: int, node: str, end: str, sample: str, decided: str) -> str:
        return at(ms, f"{node} crossing push ts={sample} North -> {south} src=Some(Zid(r2)) "
                      f"fwd=Some(Zid(r2)) dst=Some(Zid({end})): {decided}")

    south = "South { id: 0, mode: Peer }"
    alone = "Primary { gateways: [Zid(r1)] }"
    # Two routers of one mesh hand each other a sample each took from its peer: no end hears it twice.
    meshed = [takes(1, "r1", "p1", south, "a/p1"), takes(2, "r2", "p1", south, "a/p1"),
              sends(3, "r2", "r1", "a/p1"), sends(4, "r3", "r1", "a/p1"), sends(5, "r3", "p9", "a/p1")]
    assert heard_twice("\n".join(meshed)) == [], heard_twice("\n".join(meshed))
    echo = [*meshed, crosses(6, "r1", "p1", "a/p1", alone), sends(7, "r1", "p1", "a/p1")]
    assert heard_twice("\n".join(echo)) == [
        f"p1 hears a/p1 from itself, which stamped it; at 00:00:00.007 from r1 ({alone})"
    ], heard_twice("\n".join(echo))
    beside = [*meshed, crosses(6, "r1", "p2", "a/p1", alone), sends(7, "r1", "p2", "a/p1")]
    assert heard_twice("\n".join(beside)) == [
        f"p2 hears a/p1 from p1, a peer of its region at r1; at 00:00:00.007 from r1 ({alone})"
    ], heard_twice("\n".join(beside))
    # A client's region has no link between its sessions, so a router's copy is the only one.
    clients = [line.replace("mode: Peer", "mode: Client") for line in beside]
    assert heard_twice("\n".join(clients)) == [], heard_twice("\n".join(clients))
    both = [*meshed, sends(6, "r1", "p9", "a/p1")]
    assert heard_twice("\n".join(both)) == [
        "p9 hears a/p1 at 00:00:00.005 from r3 (no crossing); at 00:00:00.006 from r1 (no crossing)"
    ], heard_twice("\n".join(both))


def selftest() -> int:
    selftest_parts()
    selftest_argv()
    selftest_one_hung_test()
    selftest_panics()
    selftest_heard_twice()
    # A name with spaces and parentheses: the fields are read after the last `)`.
    stat = "4242 (wz-capi (r) x) S 17 4242 4242 0 -1 4194560 10 0 0 0 7 5 0 0 20 0 3 0 99 0 0"
    assert stat_fields(stat) == ("S", 17, 12), stat_fields(stat)
    assert stat_fields("no name here") is None and stat_fields("1 (a) S") is None
    assert process_tree(-1) == []
    deps = workspace_dependencies(
        '[workspace]\nmembers = []\n\n[workspace.dependencies]\nregex = "1.11"\n'
        'tokio = { version = "1.45", default-features = false }\n\n[profile.dev]\nx = 1\n'
    )
    assert deps == {"regex": '"1.11"', "tokio": '{ version = "1.45", default-features = false }'}, deps
    assert pinned_version(deps["tokio"]) == "1.45" and pinned_version(deps["regex"]) == "1.11"
    assert with_features('"1"', ["a"]) == '{ version = "1", features = ["a"] }'
    assert "features = [\"a\", \"b\"]" in with_features('{ version = "1", features = ["b"] }', ["a"])
    assert counts(
        "test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured\ntest result: FAILED. 2 passed; 1 failed; 0 ignored"
    ) == (5, 1, 1)
    assert counts("running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured") == (0, 0, 0)
    assert without_comment('{ version = "1", default-features = false } # off for no_std') == (
        '{ version = "1", default-features = false }'
    )
    assert without_comment('"a#b"') == '"a#b"'
    multi = workspace_dependencies(
        '[workspace.dependencies]\nserde = { version = "1", default-features = false, features = [\n  "derive",\n] } # why\n'
        'serde_json = "1.0"\n'
    )
    assert multi == {
        "serde": '{ version = "1", default-features = false, features = ["derive"] }',
        "serde_json": '"1.0"',
    }, multi
    assert with_features('{ version = "1", default-features = false }', ["default"]) == (
        '{ version = "1", default-features = false, features = ["default"] }'
    )
    assert with_features(multi["serde"], ["default"]) == (
        '{ version = "1", default-features = false, features = ["default", "derive"] }'
    )
    assert workspace_dependencies('[workspace.dependencies]\nrand = { version = "0.8" } # why\n') == {
        "rand": '{ version = "0.8" }'
    }
    assert panic_reasons(
        "thread 'a' panicked at x.rs:1:2:\nboom here\nnote\nthread 'b' panicked at x.rs:3:4:\nboom here\n"
        "thread 'c' panicked at y.rs:5:6:\nother\n"
    ) == ["2x boom here", "1x other"]
    assert panic_reasons("thread 'a' panicked at x.rs:1:2:\nboom here\n", place=True) == ["1x x.rs:1:2 boom here"]
    assert member_third_party(
        "[dependencies]\nflume = { workspace = true }\nrand = { workspace = true, features = [\"default\"] }\n"
        "zenoh-core = { workspace = true }\nzenoh-shm = { workspace = true, optional = true }\n"
        "gone = { workspace = true, optional = true }\n[dev-dependencies]\nregex = { workspace = true }\n[features]\nx = []\n"
    ) == {"flume": [], "rand": ["default"], "regex": []}
    read = "    ($session:expr) => {\r\n        " + LOCATORS_ANCHOR + "\r\n            .into_iter()\r\n"
    skipped = without_link_local(read)
    # A locator is `tcp/169.254.1.2:7447`: one slash after the protocol, not two.
    assert '"/169.254."' in skipped and '"//169.254."' not in skipped and skipped.count(".into_iter()") == 2 and "\r\n" in skipped, skipped
    for broken in ("", read + read):
        try:
            without_link_local(broken)
        except SystemExit:
            continue
        raise AssertionError("an unexpected number of readers must be refused")
    examples = examples_manifest(
        '[package]\nname = "zenoh-examples"\n\n[dependencies]\n'
        'clap = { workspace = true, features = ["derive"] }\n'
        'tokio = { workspace = true, features = ["io-std", "time"] }\n'
        'zenoh = { workspace = true, default-features = false }\n'
        'zenoh-ext = { workspace = true, default-features = false, features = [\n  "unstable",\n] }\n\n'
        '[build-dependencies]\nwhich = "7.0.2"\n',
        {"clap": '{ version = "4.5", features = ["derive"] }',
         "tokio": '{ version = "1.47", default-features = false }'},
        '[profile.release]\nlto = "fat"\n', "wz", ["engine-tokio", "link-tcp"])
    assert 'clap = { version = "4.5", features = ["derive"] }' in examples, examples
    assert 'tokio = { version = "1.47", default-features = false, features = ["io-std", "time"] }' in examples, examples
    assert f'zenoh = {{ version = "={TAG}", default-features = false }}' in examples, examples
    assert "zenoh-ext" not in examples.split("[dependencies]")[1].split("[build-dependencies]")[0], examples
    assert 'features = ["engine-tokio", "link-tcp"]' in examples and "[patch.crates-io]" in examples, examples
    assert 'which = "7.0.2"' in examples and 'lto = "fat"' in examples, examples
    assert examples.count("[[example]]") == len(PARITY_EXAMPLES) + len(WZ_PARITY_PROGRAMS), examples
    assert all((WZ_PARITY_SOURCES / f"{n}.rs").is_file() for n in WZ_PARITY_PROGRAMS), WZ_PARITY_SOURCES
    stock_examples = examples_manifest("[dependencies]\nzenoh = { workspace = true }\n", {}, "[profile.release]\n",
                                       "stock", [])
    assert "[patch.crates-io]" not in stock_examples and "wz-capi-core" not in stock_examples, stock_examples
    coop = examples_manifest("[dependencies]\nzenoh = { workspace = true }\n", {}, "[profile.release]\n", "wz",
                             [], ["engine-coop", "transport_tcp"])
    assert 'default = ["zenoh/engine-coop", "zenoh/transport_tcp"]' in coop, coop
    assert "wz-capi-core" not in coop and "[patch.crates-io]" in coop, coop
    try:
        examples_manifest("[dependencies]\n", {}, "[profile.release]\n", "stock", [], ["engine-coop"])
    except SystemExit:
        pass
    else:
        raise AssertionError("the cooperative engine on upstream's arm must be refused")
    assert coop_default('[features]\ndefault = ["engine-tokio", "transport_tcp"]\nengine-tokio = []\n') == [
        "engine-coop", "transport_tcp"]
    for manifest in ('[features]\ndefault = ["transport_tcp"]\n', "[features]\nx = []\n"):
        try:
            coop_default(manifest)
        except SystemExit:
            continue
        raise AssertionError(f"a default with no tokio engine to move must be refused: {manifest!r}")
    assert engine_pair_findings(
        '[features]\ndefault = ["engine-tokio", "transport_tcp"]\nengine-tokio = []\n') == []
    one_build = engine_pair_findings(
        '[features]\ndefault = ["engine-coop", "transport_tcp"]\nengine-coop = []\n')
    assert len(one_build) == 1 and "one build" in one_build[0], one_build
    moved = coop_default(ZENOH_MANIFEST.read_text(encoding="utf-8"))
    assert COOP_ENGINE_FEATURE in moved and TOKIO_ENGINE_FEATURE not in moved, moved
    assert examples_zenoh_features("coop") == moved and examples_zenoh_features("tokio") == ["default"]
    assert section("[a]\nx = 1\n[profile.release]\nlto = 1\n\n[b]\n", "profile.release") == (
        "[profile.release]\nlto = 1\n"), section("[a]\nx = 1\n[profile.release]\nlto = 1\n\n[b]\n", "profile.release")
    # Every generator of a graph (a top-level `generate*`) starts it from upstream's lock
    # (`start_lock`). Read from this file's syntax rather than from the functions themselves: a
    # selftest that held them as values would reach what they run, a clone and a build.
    makers = [
        node for node in ast.parse(pathlib.Path(__file__).read_text(encoding="utf-8")).body
        if isinstance(node, ast.FunctionDef) and node.name.startswith("generate")
    ]
    assert makers, "no top-level generate* function: the generators were renamed"
    for maker in makers:
        called = {n.func.id for n in ast.walk(maker) if isinstance(n, ast.Call) and isinstance(n.func, ast.Name)}
        assert "start_lock" in called, f"{maker.name} starts from no lock"
    starter = next(node for node in ast.parse(pathlib.Path(__file__).read_text(encoding="utf-8")).body
                   if isinstance(node, ast.FunctionDef) and node.name == "start_lock")
    assert "overlay_lock" in {n.func.id for n in ast.walk(starter) if isinstance(n, ast.Call)
                              and isinstance(n.func, ast.Name)}, "the starting lock is not raised to the repository's"
    selftest_lock_overlay()
    selftest_ecosystem()
    selftest_engine_arms()
    selftest_examples_bridge()
    print("z8-upstream-suite selftest: OK")
    return 0


def selftest_lock_overlay() -> None:
    """The starting lock takes the repository's version of every crate the repository locks and
    upstream's of the rest. Turned red by a starting lock that is upstream's alone (the repository's
    newer tokio lost), by one that keeps both versions of a crate the repository locks, and by one
    that drops a crate only upstream locks."""
    def table(name: str, version: str, deps: tuple[str, ...] = ()) -> str:
        lines = ["[[package]]", f'name = "{name}"', f'version = "{version}"',
                 'source = "registry+https://github.com/rust-lang/crates.io-index"']
        if deps:
            lines += ["dependencies = [", *(f' "{dep}",' for dep in deps), "]"]
        return "\n".join(lines) + "\n"

    def lock(version: int, *tables: str) -> str:
        return (f"# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\n"
                f"version = {version}\n\n" + "\n".join(tables))

    upstream = lock(3, table("examples", "0.0.0", ("tokio", "only-upstream")), table("tokio", "1.53.2"),
                    table("only-upstream", "2.0.0"), table("syn", "2.0.1"))
    repository = lock(4, table("tokio", "1.54.1"), table("syn", "1.0.109"), table("syn", "2.0.9"),
                      table("only-ours", "0.3.0"))
    merged = overlay_lock(upstream, repository)
    header, tables = lock_tables(merged)
    assert "version = 4" in header, header
    held = sorted((locked_name(t), re.search(r'(?m)^version = "([^"]+)"$', t).group(1)) for t in tables)
    assert held == [("examples", "0.0.0"), ("only-ours", "0.3.0"), ("only-upstream", "2.0.0"),
                    ("syn", "1.0.109"), ("syn", "2.0.9"), ("tokio", "1.54.1")], held
    assert overlay_lock(merged, repository) == merged, "the overlay is not idempotent"
    try:
        lock_tables(repository + "\n[[patch.unused]]\nname = \"x\"\n")
    except SystemExit:
        pass
    else:
        raise AssertionError("a lock with another table was taken")
    # The repository's own lock is one the overlay reads: every crate it holds keeps its version.
    ours = REPOSITORY_LOCK.read_text(encoding="utf-8")
    _, own = lock_tables(ours)
    _, over = lock_tables(overlay_lock(upstream, ours))
    kept = {t.rstrip("\n") for t in over}
    assert {t.rstrip("\n") for t in own} <= kept, "the repository's lock was not kept whole"
    assert ("tokio", "1.53.2") not in {(locked_name(t), re.search(r'(?m)^version = "([^"]+)"$', t).group(1))
                                       for t in over} or "tokio" not in {locked_name(t) for t in own}


def selftest_ecosystem() -> None:
    assert inline_table('{ a = "x,y", b = [1, 2], c = { d = 1 }, }') == {"a": '"x,y"', "b": "[1, 2]", "c": "{ d = 1 }"}
    for bad in ('"1.0"', "{ a }"):
        try:
            inline_table(bad)
        except SystemExit:
            continue
        raise AssertionError(f"accepted {bad!r}")
    deps = {
        "bincode": '"1.3.3"',
        "tokio": '{ version = "1.47.1", default-features = false }',
        "zenoh": f'{{ version = "={TAG}", path = "zenoh", default-features = false }}',
        "zenoh-test": '{ path = "commons/zenoh-test" }',
        "serde": '{ version = "1.0.225", default-features = false, features = ["derive"] }',
    }
    # Inherited: the workspace's version and `default-features`, the union of the features, the
    # member's `optional`, and a path of upstream's tree left out unless a copy's is given.
    assert resolved("bincode", "{ workspace = true }", deps, {}) == '{ version = "1.3.3" }'
    assert resolved("serde", '{ workspace = true, features = ["default", "derive"] }', deps, {}) == (
        '{ version = "1.0.225", default-features = false, features = ["derive", "default"] }')
    assert resolved("zenoh", "{ workspace = true, default-features = false, optional = true }", deps, {}) == (
        f'{{ version = "={TAG}", default-features = false, optional = true }}')
    assert resolved("zenoh-test", '{ workspace = true, features = ["internal"] }', deps,
                    {"zenoh-test": "../zenoh-test"}) == '{ path = "../zenoh-test", features = ["internal"] }'
    # Not inherited: the member's own line, whatever its form.
    assert resolved("which", '"7.0.2"', deps, {}) == '"7.0.2"'
    assert resolved("x", '{ version = "1", features = ["a"] }', deps, {}) == '{ version = "1", features = ["a"] }'
    try:
        resolved("gone", "{ workspace = true }", deps, {})
    except SystemExit:
        pass
    else:
        raise AssertionError("a dependency the workspace does not name must be refused")
    crate = (
        '[package]\nauthors = ["a <a@b>"]\ncategories = { workspace = true }\nname = "zenoh-ext"\n'
        'version = { workspace = true }\n\n[badges]\nmaintenance = { status = "x" }\n\n'
        '[features]\ndefault = ["zenoh/default"]\nunstable = ["zenoh/internal", "zenoh/unstable"]\n\n'
        '[dependencies]\nbincode = { workspace = true }\ntokio = { workspace = true, features = [\n  "rt",\n  "time",\n] }\n'
        'zenoh = { workspace = true, default-features = false }\n\n'
        '[dev-dependencies]\nzenoh-test = { workspace = true, features = ["internal", "unstable"] }\n\n'
        '[package.metadata.docs.rs]\nfeatures = ["unstable"]\n'
    )
    made = resolved_manifest(crate, deps, {"zenoh-test": "../zenoh-test"})
    assert 'name = "zenoh-ext"' in made and f'version = "{TAG}"' in made and "publish = false" in made, made
    assert '[features]\ndefault = ["zenoh/default"]\nunstable = ["zenoh/internal", "zenoh/unstable"]' in made, made
    assert 'bincode = { version = "1.3.3" }' in made, made
    assert 'tokio = { version = "1.47.1", default-features = false, features = ["rt", "time"] }' in made, made
    assert f'zenoh = {{ version = "={TAG}", default-features = false }}' in made, made
    assert 'zenoh-test = { path = "../zenoh-test", features = ["internal", "unstable"] }' in made, made
    assert "workspace" not in made and "badges" not in made and "docs.rs" not in made, made
    try:
        resolved_manifest(crate + '\n[lib]\nname = "x"\n', deps, {})
    except SystemExit:
        pass
    else:
        raise AssertionError("a table the harness does not carry must be refused")
    assert ext_command("zenoh-ext.lib") == ["cargo", "test", "-p", "zenoh-ext", "--lib", "--features", "unstable,internal"]
    assert ext_command("zenoh-ext.lib-stable") == ["cargo", "test", "-p", "zenoh-ext", "--lib"]
    assert ext_command("zenoh-ext.advanced") == [
        "cargo", "test", "-p", "zenoh-ext", "--test", "advanced", "--features", "unstable,internal"]
    patched, control = ext_workspace_manifest(True), ext_workspace_manifest(False)
    assert 'members = ["zenoh-ext", "zenoh-test"]' in patched and "[patch.crates-io]" in patched, patched
    assert f'zenoh = {{ path = "{ROOT.as_posix()}/crates/wz-zenoh" }}' in patched, patched
    assert "[patch.crates-io]" not in control, control
    # The suite's workspace leaves the crate's out, so a manifest of the crate that does not resolve
    # cannot stop the files of `zenoh/tests`.
    assert f'exclude = ["{EXT_WORKSPACE}"]' in manifest({}, {}, pathlib.Path(".")), "the suite must exclude the crate"


def selftest_engine_arms() -> None:
    """The cooperative arm's package and the guard that keeps an arm's report its own engine's.
    Turned red by a row compiled before every graph is read, by a graph of two engines or of the
    other one taken for the arm's, by a graph whose `zenoh` the reader no longer finds, and by a
    report that does not name its engine."""
    coop = ["engine-coop", "transport_tcp", "transport_udp"]
    tokio_top = manifest({}, {}, pathlib.Path(".")).splitlines()
    coop_top = manifest({}, {}, pathlib.Path("."), coop).splitlines()
    path = f'path = "{ROOT.as_posix()}/crates/wz-zenoh"'
    changed = [(a, b) for a, b in zip(tokio_top, coop_top) if a != b]
    assert len(tokio_top) == len(coop_top) and changed == [
        (f'zenoh = {{ {path}, features = ["unstable", "internal"] }}',
         f"zenoh = {{ {path}, default-features = false, "
         'features = ["unstable", "internal", "engine-coop", "transport_tcp", "transport_udp"] }')], changed
    assert ext_command("zenoh-ext.lib-stable", coop) == [
        "cargo", "test", "-p", "zenoh-ext", "--lib", "--no-default-features",
        "--features", "zenoh/engine-coop,zenoh/transport_tcp,zenoh/transport_udp"]
    assert ext_command("zenoh-ext.advanced", coop)[-1] == (
        "unstable,internal,zenoh/engine-coop,zenoh/transport_tcp,zenoh/transport_udp")
    # The graph that is read is the one that is built: the same package, the same features.
    assert tree_command(ext_command("zenoh-ext.advanced", coop)) == [
        "cargo", "tree", "-p", "zenoh-ext", "--no-default-features", "--features",
        "unstable,internal,zenoh/engine-coop,zenoh/transport_tcp,zenoh/transport_udp",
        "--prefix", "none", "--format", TREE_FORMAT]
    assert tree_command(ext_command("zenoh-ext.lib-stable")) == [
        "cargo", "tree", "-p", "zenoh-ext", "--prefix", "none", "--format", TREE_FORMAT]
    out = pathlib.Path("/suite")
    assert tree_command(row_build("acl", out, "unstable", coop).base) == [
        "cargo", "tree", "--features", "unstable", "--prefix", "none", "--format", TREE_FORMAT]

    def tree(*zenohs: str) -> str:
        return "\n".join(["suite v0.0.0 (/suite)\t", *(f"zenoh v{TAG} (/wz-zenoh)\t{f}" for f in zenohs),
                          f"zenoh-core v{TAG} (/wz-zenoh-core)\tengine-tokio", ""])

    own = {"tokio": tree("default,engine-tokio,transport_tcp"), "coop": tree("engine-coop,transport_tcp")}
    assert graph_engine_findings(own["coop"], "coop") == [] and graph_engine_findings(own["tokio"], "tokio") == []
    # `cargo tree` marks a package it has already shown.
    assert graph_engine_findings(tree("engine-coop", "engine-coop (*)"), "coop") == []
    for text, engine, says in (
        (own["tokio"], "coop", "selects tokio, not coop alone"),
        (own["coop"], "tokio", "selects coop, not tokio alone"),
        (tree("engine-coop,engine-tokio"), "coop", "selects coop and tokio, not coop alone"),
        (tree("engine-coop,engine-tokio"), "tokio", "selects coop and tokio, not tokio alone"),
        (tree("engine-coop", "engine-coop,engine-tokio"), "coop", "selects coop and tokio, not coop alone"),
        (tree("transport_tcp"), "coop", "selects no engine, not coop alone"),
        (tree(), "coop", "the graph holds no zenoh"),
        ("", "tokio", "the graph holds no zenoh"),
    ):
        found = graph_engine_findings(text, engine)
        assert len(found) == 1 and found[0].endswith(says), (text, engine, found)

    # The whole order of a measurement: every graph is read before the first row is built, and one
    # row's graph of the other engine stops them all.
    def measured(graphs: dict[str, Graph], engine: str | None) -> tuple[list[str], list[str], str]:
        done: list[str] = []
        builds = {n: row_build(n, out, "unstable", coop if engine == "coop" else None)
                  for n in ("acl", "qos", "session", "zenoh-ext.advanced")}

        def graph_of(build: Build) -> Graph:
            where = "ext" if build.cwd.name == EXT_WORKSPACE else "suite"
            done.append(f"graph {where}")
            return graphs[where]

        def row_of(name: str, build: Build) -> str:
            done.append(f"row {name}")
            return f"{name}\tpass\tran=1 passed=1 ignored=0"

        try:
            return measured_rows(builds, engine, graph_of, row_of), done, ""
        except MixedEngine as mixed:
            return [], done, str(mixed)

    rows_done = ["row acl", "row qos", "row session", "row zenoh-ext.advanced"]
    # `session` is built with `internal`, a graph of its own.
    reads = ["graph suite", "graph suite", "graph ext"]
    for engine in ("tokio", "coop"):
        good = Graph(True, own[engine])
        rows, done, refused = measured({"suite": good, "ext": good}, engine)
        assert len(rows) == 4 and done == reads + rows_done and not refused, (engine, done, refused)
        for masked in (own["coop" if engine == "tokio" else "tokio"], tree("engine-coop,engine-tokio"), tree()):
            rows, done, refused = measured({"suite": good, "ext": Graph(True, masked)}, engine)
            assert rows == [] and done == reads, f"a row was built of a mixed arm: {done}"
            assert refused.startswith("zenoh-ext.advanced: ") and "\n" not in refused, refused
    # A graph that does not resolve was not read, so its rows are not built, and stop no other's.
    rows, done, refused = measured(
        {"suite": Graph(True, own["coop"]), "ext": Graph(False, "error: failed to select a version\n")}, "coop")
    assert rows[-1] == "zenoh-ext.advanced\tno-compile\terror: failed to select a version" and not refused, rows
    assert done == reads + rows_done[:-1], done
    # Upstream's own crates have no such features: the control reads no graph.
    _, done, refused = measured({}, None)
    assert done == rows_done and not refused, (done, refused)
    # The report names its engine, in the words the gate reads.
    for engine, named in (("tokio", "tokio"), ("coop", "coop"), (None, "upstream")):
        head = "\n".join(report_head("unstable", engine))
        assert gate.report_engines(head) == [named], head
        assert (gate.engine_findings(head, "coop") == []) == (named == "coop"), head


def selftest_examples_bridge() -> None:
    # A program's path relative to its package, built by concatenation: this file is tracked text,
    # and a literal path under that directory name reads to the upstream citation gate as a
    # citation of the pin's tree, where the programs sit one directory deeper.
    rel = "examples" + "/"
    text = (
        '[package]\nname = "zenoh-examples"\n\n'
        '[features]\ndefault = ["zenoh-ext/default", "zenoh/default"]\nshared-memory = ["zenoh/shared-memory"]\n'
        'unstable = ["zenoh/unstable", "zenoh-ext/unstable"]\n\n'
        '[dependencies]\nclap = { workspace = true, features = ["derive"] }\n'
        'zenoh = { workspace = true, default-features = false }\n'
        'zenoh-ext = { workspace = true, default-features = false, features = [\n  "unstable",\n] }\n\n'
        '[dev-dependencies]\nrand = { workspace = true, features = ["default"] }\n\n'
        '[build-dependencies]\nwhich = "7.0.2"\n\n'
        '[[example]]\nname = "z_put"\npath = "' + rel + 'z_put.rs"\n\n'
        '[[example]]\nname = "z_pub_shm"\npath = "' + rel + 'z_pub_shm.rs"\nrequired-features = ["shared-memory", "unstable"]\n'
    )
    sources = {"z_put": "use zenoh::Config;", "z_pub_shm": "use zenoh::shm;", "z_bytes": "use zenoh_ext::z_serialize;"}
    programs = example_requirements(text, sources)
    assert programs == {"z_bytes": [ECOSYSTEM_FEATURE], "z_pub_shm": ["shared-memory", "unstable"], "z_put": []}, programs
    for broken, files in (
        (text + '\n[[example]]\nname = "z_gone"\npath = "' + rel + 'z_gone.rs"\n', sources),
        ('[[example]]\nname = "z_put"\npath = "other/z_put.rs"\n', sources),
    ):
        try:
            example_requirements(broken, files)
        except SystemExit:
            continue
        raise AssertionError("a declared program without its source, or at another path, must be refused")
    deps = {
        "clap": '{ version = "4.5", features = ["derive"] }',
        "zenoh": f'{{ version = "={TAG}", path = "zenoh", default-features = false }}',
        "zenoh-ext": f'{{ version = "={TAG}", path = "zenoh-ext", default-features = false }}',
        "rand": '{ version = "0.8.5", default-features = false }',
    }
    wz = z8_examples_manifest(text, deps, "wz", programs)
    assert 'default = ["zenoh/default"]' in wz, wz
    assert 'unstable = ["zenoh/unstable", "zenoh-ext?/unstable"]' in wz, wz
    assert f'{ECOSYSTEM_FEATURE} = ["dep:zenoh-ext", "zenoh-ext/default"]' in wz, wz
    assert 'clap = { version = "4.5", features = ["derive"] }' in wz, wz
    assert f'zenoh = {{ version = "={TAG}", default-features = false }}' in wz, wz
    assert f'zenoh-ext = {{ version = "={TAG}", default-features = false, features = ["unstable"], optional = true }}' in wz, wz
    assert 'rand = { version = "0.8.5", default-features = false, features = ["default"] }' in wz, wz
    assert 'which = "7.0.2"' in wz and "autoexamples = false" in wz, wz
    assert wz.count("[[example]]") == 3, wz
    assert f'name = "z_bytes"\npath = "{rel}z_bytes.rs"\nrequired-features = ["{ECOSYSTEM_FEATURE}"]' in wz, wz
    assert f'name = "z_put"\npath = "{rel}z_put.rs"\n\n' in wz, wz
    assert "[patch.crates-io]" in wz and f'zenoh = {{ path = "{ROOT.as_posix()}/crates/wz-zenoh" }}' in wz, wz
    stock_arm = z8_examples_manifest(text, deps, "stock", programs)
    assert "[patch.crates-io]" not in stock_arm, stock_arm
    # The two arms differ in the patch alone.
    assert wz.split("[patch.crates-io]")[0].rstrip() == stock_arm.rstrip(), (wz, stock_arm)
    try:
        z8_examples_manifest(text.replace("shared-memory =", f"{ECOSYSTEM_FEATURE} ="), deps, "wz", programs)
    except SystemExit:
        pass
    else:
        raise AssertionError("a package that already has the ecosystem feature must be refused")
    # The root of a workspace whose member is the second package, at the pin's version it asks for.
    rooted = z8_examples_manifest(text, deps, "wz", programs, members=(EXT_EXAMPLES,))
    assert f'[workspace]\nmembers = ["{EXT_EXAMPLES}"]' in rooted and f'version = "{TAG}"' in rooted, rooted
    assert 'members = []' in wz, wz
    # The second package: its programs need the crate outright, so none requires the feature.
    ext_text = (
        '[package]\nname = "zenoh-ext-examples"\nversion = { workspace = true }\n\n'
        '[features]\ndefault = ["zenoh-examples/default", "zenoh-ext/default", "zenoh/default"]\nunstable = []\n\n'
        '[dependencies]\nzenoh = { workspace = true, default-features = false }\n'
        'zenoh-examples = { workspace = true, default-features = false }\n\n'
        '[[example]]\nname = "z_member"\npath = "' + rel + 'z_member.rs"\n\n'
        '[package.metadata.docs.rs]\nfeatures = ["unstable"]\n'
    )
    ext_programs = example_requirements(ext_text, {"z_member": "use zenoh_ext::group::*;"}, ecosystem=False)
    assert ext_programs == {"z_member": []}, ext_programs
    ext_deps = dict(deps, **{"zenoh-examples": f'{{ version = "={TAG}", path = "examples", default-features = false }}'})
    ext_manifest = resolved_manifest(ext_text, ext_deps, {"zenoh-examples": ".."}, ext_programs)
    assert f'zenoh-examples = {{ version = "={TAG}", default-features = false, path = ".." }}' in ext_manifest, ext_manifest
    assert "autoexamples = false" in ext_manifest and f'name = "z_member"\npath = "{rel}z_member.rs"' in ext_manifest
    assert '"zenoh-examples/default"' in ext_manifest, ext_manifest
    try:
        resolved_manifest(ext_text, ext_deps, {"zenoh-examples": ".."})
    except SystemExit:
        pass
    else:
        raise AssertionError("an [[example]] table is carried only when the programs are given")
    assert build_command("z_put", Program(None, [])) == [
        "cargo", "build", "--example", "z_put", "--features", "shared-memory,unstable",
        "--message-format", "json-render-diagnostics"]
    assert build_command("z_bytes", Program(None, [ECOSYSTEM_FEATURE]))[4:6] == [
        "--features", f"shared-memory,unstable,{ECOSYSTEM_FEATURE}"]
    assert build_command("z_member", Program(EXT_EXAMPLES, [])) == [
        "cargo", "build", "-p", EXT_EXAMPLES, "--example", "z_member",
        "--message-format", "json-render-diagnostics"]
    order = sorted(
        {"z_member": Program(EXT_EXAMPLES, []), "z_bytes": Program(None, [ECOSYSTEM_FEATURE]),
         "z_put": Program(None, [])}.items(),
        key=lambda item: build_order(*item),
    )
    assert [name for name, _ in order] == ["z_put", "z_bytes", "z_member"], order
    log = (
        "   Compiling zenoh v1.10.2\n"
        '{"reason":"compiler-artifact","target":{"name":"zenoh_examples","kind":["lib"]},"executable":null}\n'
        '{"reason":"compiler-artifact","target":{"name":"z_put","kind":["example"]},"executable":"/t/debug/examples/z_put"}\n'
        '{"reason":"build-finished","success":true}\n'
    )
    assert executable_of(log, "z_put") == pathlib.Path("/t/debug/examples/z_put"), executable_of(log, "z_put")
    assert executable_of(log, "z_sub") is None and executable_of(log, "zenoh_examples") is None
    assert substitute("-l {ep} at {port}", 7447) == "-l tcp/127.0.0.1:7447 at 7447"
    assert shape("[   3] zid 0123456789abcdef at 12345678.9 msg/s") == "[ #] zid <id> at #.# msg/s", shape(
        "[   3] zid 0123456789abcdef at 12345678.9 msg/s")
    row = gate.parse_examples_table(
        "put_sub\tsub:stand=z_sub -l {ep} ; put:run:10=z_put -e {ep}\t"
        "sub =1 Received PUT ('k': 'v') ; put exit 0 ; sub >=1 Opening\tsame\tyes\tx\n"
    )["put_sub"]
    stock_ran = Ran(7001, {"sub": ["Opening session...", ">> [Subscriber] Received PUT ('k': 'v')"], "put": []},
                    {"sub": "stopped", "put": "exit 0"})
    wz_ran = Ran(7002, {"sub": ["Opening session...", ">> [Subscriber] Received PUT ('k': 'v')"], "put": []},
                 {"sub": "stopped", "put": "exit 0"})
    status, detail = judge(row, stock_ran, wz_ran)
    assert status == "same" and "sub =1 Received PUT ('k': 'v'): stock 1, wz 1" in detail, (status, detail)
    lost = wz_ran._replace(lines={"sub": ["Opening session..."], "put": []})
    status, detail = judge(row, stock_ran, lost)
    assert status == "differs" and "sub =1 Received PUT ('k': 'v'): stock 1, wz 0" in detail, (status, detail)
    # The count is met and the line is not the same line.
    other = wz_ran._replace(lines={"sub": ["Opening session...", ">> [Subscriber] Received PUT ('k': 'v') (att)"], "put": []})
    status, detail = judge(row, stock_ran, other)
    assert status == "differs" and "only wz" in detail, (status, detail)
    crashed = wz_ran._replace(endings={"sub": "stopped", "put": "exit 101"})
    status, detail = judge(row, stock_ran, crashed)
    assert status == "differs" and "put exit 0: stock exit 0, wz exit 101" in detail and "put ended" in detail, detail
    ended = wz_ran._replace(endings={"sub": "exit 0", "put": "exit 0"})
    status, detail = judge(row, stock_ran, ended)
    assert status == "differs" and "sub ended: stock stopped, wz exit 0" in detail, (status, detail)
    unbuilt = Unbuilt({"z_put": ["error[E0432]: unresolved import `zenoh::internal::TerminatableTask`"]})
    assert judge(row, stock_ran, unbuilt) == (
        "no-compile", "z_put: error[E0432]: unresolved import `zenoh::internal::TerminatableTask`")
    status, detail = judge(row, stock_ran._replace(lines={"sub": [], "put": []}), wz_ran)
    assert status == "control" and detail.startswith("the stock arm does not show sub =1"), (status, detail)
    assert "panicked" not in detail, detail
    assert detail.endswith("; its sub ended stopped"), detail
    # A role that did not panic says how it ended and the last it printed and wrote to its errors.
    quiet = stock_ran._replace(
        lines={"sub": ["Opening session...", "Failed to establish view size of 2", ""], "put": []},
        last_errors={"sub": "ERROR zenoh: Address already in use"},
    )
    status, detail = judge(row, quiet, wz_ran)
    assert status == "control" and detail.endswith(
        "; its sub ended stopped, last printed 'Failed to establish view size of 2', "
        "last wrote to its errors 'ERROR zenoh: Address already in use'"), (status, detail)
    assert last_line(["a", "  b   c ", " ", ""]) == "b c", last_line(["a", "  b   c ", " ", ""])
    assert last_line([]) == "", last_line([])
    # A control that does not show its row says what its roles that panicked said.
    status, detail = judge(row, stock_ran._replace(endings={"sub": "stopped", "put": "exit 101"},
                                                   panics={"put": ["1x called `Result::unwrap()` on an `Err` value"]}),
                           wz_ran)
    assert status == "control" and detail.endswith(
        "; its put panicked: 1x called `Result::unwrap()` on an `Err` value"), (status, detail)
    status, _ = judge(row, unbuilt, wz_ran)
    assert status == "control", status
    # A control that fails outranks a wz arm that did not compile: the row judges nothing then.
    status, _ = judge(row, stock_ran._replace(endings={"sub": "stopped", "put": "exit 1"}), unbuilt)
    assert status == "control", status
    assert report_cell("a\tb\nc", 3) == "a b", report_cell("a\tb\nc", 3)


def read_argv(argv: list[str] | None = None) -> tuple[argparse.ArgumentParser, argparse.Namespace]:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("command", nargs="?",
                    choices=("generate", "measure", "examples", "examples-features", "examples-run", "parts",
                             "part-rows", "engine-pair"))
    ap.add_argument("names", nargs="*")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--arm", choices=("stock", "wz"), help="examples: upstream's zenoh, or the family patched in")
    ap.add_argument("--part", help="part-rows: the part, as `parts` lists it")
    ap.add_argument("--examples", action="store_true", help="part-rows: the names are scenarios")
    ap.add_argument("--core-features", default="",
                    help="examples, arm wz: the features of wz-capi-core, comma separated (the preset's)")
    ap.add_argument("--engine", choices=("tokio", "coop"), default="tokio",
                    help="the family on its default engine, or on the cooperative one: the arm of generate, "
                         "measure, parts and part-rows, and of examples and examples-features with --arm wz")
    # Intermixed: the lane writes an option between the command and its names, and `parse_args`
    # binds both positionals at the first one, leaving the names after the option unrecognized.
    return ap, ap.parse_intermixed_args(argv)


def engine_refusal(args: argparse.Namespace, control: bool) -> str | None:
    """Why `--engine coop` is no arm of the command, or nothing: an option a command ignored would give
    the default engine's answer under the other's name. `control` is `Z8_STOCK`, upstream's own crates."""
    if args.engine != "coop":
        return None
    if args.command in ("examples-run", "engine-pair"):
        return f"{args.command} has no cooperative arm: the test bridge has (measure --engine coop)"
    if args.command in ("generate", "measure") and control:
        return "Z8_STOCK builds upstream's own crates, which have no cooperative engine"
    return None


def main() -> int:
    ap, args = read_argv()
    if args.selftest:
        return selftest()
    if not args.command:
        ap.error("a command, or --selftest")
    refused = engine_refusal(args, stock())
    if refused:
        ap.error(refused)
    # The examples bridge is the default arm's alone, in the lane and so in its parts.
    bridge = args.engine != "coop"
    if args.command == "parts":
        print("\n".join(fleet_parts(bridge=bridge)))
        return 0
    if args.command == "part-rows":
        if not args.part:
            ap.error("part-rows takes --part")
        notes: list[str] = []
        try:
            weights = census_shard_plan.read_weights(ROW_WEIGHTS.read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            print(f"z8: {ROW_WEIGHTS.name}: {exc}; the rows are dealt at one weight", file=sys.stderr)
            weights = {}
        try:
            rows = part_rows(args.part, args.names, args.examples, weights, notes, bridge)
        except ValueError as exc:
            print(f"z8: {exc}", file=sys.stderr)
            return 2
        for note in notes:
            print(f"z8: {ROW_WEIGHTS.name}: {note}", file=sys.stderr)
        print(" ".join(rows))
        return 0
    if args.command == "engine-pair":
        # Whether the engine pair (arms W and C of the examples) is two builds on this tree: exit 0
        # where it is, 2 with the reason where its two arms are one build.
        findings = engine_pair_findings(ZENOH_MANIFEST.read_text(encoding="utf-8"))
        for finding in findings:
            print(f"z8: {finding}", file=sys.stderr)
        return 2 if findings else 0
    if args.command == "examples-features":
        # What the wz arm builds of the family's zenoh, comma separated: the build its environment is
        # resolved for, which differs from the preset's where the engine differs.
        if args.arm != "wz" or args.core_features:
            ap.error("examples-features takes --arm wz and no --core-features: the stock arm builds no "
                     "crate of the family")
        print(",".join(examples_zenoh_features(args.engine)))
        return 0
    src = pathlib.Path(os.environ.get("Z8_UPSTREAM_SRC", artifact("target/z8-upstream")))
    if args.command == "examples":
        # The examples package of one arm of the host parity matrix (docs/upstream-parity.md 5b).
        if not args.arm:
            ap.error("examples takes --arm stock or --arm wz")
        coop_features = None
        if args.engine == "coop":
            if args.arm != "wz" or args.core_features:
                ap.error("examples --engine coop is an arm of the family (--arm wz), which names no "
                         "engine crate of the tokio engine (no --core-features)")
            coop_features = examples_zenoh_features(args.engine)
        name = args.arm if coop_features is None else f"{args.arm}-coop"
        out = pathlib.Path(os.environ.get("Z8_OUT", artifact(f"target/parity-rust/{name}")))
        generate_examples(src, out, args.arm, [f for f in args.core_features.split(",") if f], coop_features)
        print(out)
        return 0
    if args.command == "examples-run":
        # The examples bridge of Z8: both arms are built and run, so `--arm` and `Z8_STOCK` do not apply.
        root = pathlib.Path(os.environ.get("Z8_EXAMPLES_OUT", artifact("target/z8-examples")))
        return examples_run(args.names, src, root)
    coop_features = coop_default(ZENOH_MANIFEST.read_text(encoding="utf-8")) if args.engine == "coop" else None
    suite = "target/z8-suite" if coop_features is None else "target/z8-suite-coop"
    out = pathlib.Path(os.environ.get("Z8_OUT", artifact(suite)))
    found = generate(src, out, coop_features)
    if args.command == "generate":
        print("\n".join(found))
        return 0
    return measure(args.names or found, out, None if stock() else args.engine, coop_features)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
