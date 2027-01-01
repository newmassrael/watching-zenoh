#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R311y881 (no register item) — the APT PACKAGE census: what each CI job
downloads, and why.

The open-debt numbers nearest to it live in the unregistered half of the
register: 317 / 307 / 291 / 323 are the apt CEILING, and this gate does NOT
close them. It measures the thing the ceiling was standing in for, and the
measurement is why they cannot be closed by picking a better number.

## The class this exists for

Four consecutive rounds tuned the apt CEILING (`scripts/lib/apt-install.sh`):
R311y865 bounded `update`, R311y872 fixed the kill, R311y874 raised the
numbers, R311y876 stopped a failed `update` vetoing the install. Not one of
them asked what the ceiling is bounding. R311y881 measured it off the run
32266212482 job logs, and the measurement refutes the premise the whole
lineage rests on:

    cmake-data   1913 kB  in  67.5s   ~28 kB/s
    cmake        5010 kB  in 187.7s   ~27 kB/s
    libclang-14-dev 25.2 MB  killed at 633s, needs ~933s alone

At 27 kB/s the `routing-adminspace` job's 32.3 MB needs ~1200s and the
`cross-mcu` job's 142 MB needs ~88 MINUTES, which is past the job's own
`timeout-minutes`. NO ceiling number is right for both, and no ceiling number
is right for the second at all. The variable is throughput and the lever is
BYTES -- which nothing was looking at, because the package lists are
copy-pasted and nobody owned them.

## What it pins

Every `apt-install.sh` invocation in the lane workflows (`runci_plan.HOSTED_WORKFLOWS`), as a
`<job>::<package>` SET -- not a count, which moves for two reasons and says
which neither. A site absent from ADJUDICATED is a package nobody justified;
a row with no site is a justification that outlived its code (the shape
open-debt item 47 names). Both are FAIL.

## What it DERIVES rather than believes

`cmake` is the one package whose need is decidable from this tree, so this
gate decides it instead of reading prose. `cargo tree -e normal,build -i
cmake --workspace --all-features` answers with exactly one consumer,
`zenoh-pico-sys`, and that crate has no dependents at all -- it is built only
by a `--workspace` command or by being named. So a job may install `cmake`
only if one of its `--layer` steps runs a layer whose `run-ci.sh` body
reaches that crate, or if the job invokes cmake outside cargo (Zephyr's west
build, which is declared below by name).

The other packages are adjudicated as PROSE and that is a stated limit, not
an oversight: `libclang-dev` is needed wherever `bindgen` is in a closure a
job builds, and that is two graphs now. In the `crates` workspace `bindgen` is
a build dependency of `librocksdb-sys` (the storage engine under
`wz-runtime-tokio`) and of `lwip-sys`; in SCE's own workspace it is the
`libxml` crate's. Until the SCE pin of R3009 it was also
`sce-forge-runtime`'s own build script that reached it, which put it in every
crate carrying a generated codec; that chain is gone, and the prose rows below
were rewritten to the two that remain. A prose reason can go stale the way
open-debt item 338 describes, and nothing here re-checks it.

## The OTHER direction (R2104, open-debt item 522)

Everything above measures EXCESS: is each installed package justified. The
question it does not ask is SHORTFALL: is each package the build REQUIRES
actually installed. Those are two different failures and only one of them was
gated, so the tree carried the other for as long as it has existed.

Measured 2026-08-25 from a downstream report: `libxml2-dev` appears ZERO times
in any workflow, and the build requires it. On a clean `ubuntu:24.04` the build
dies with "The system library `libxml-2.0` required by crate `libxml` was not
found". Every hosted run passes only because the GitHub runner IMAGE happens to
carry libxml2 — an inheritance nothing declares, nothing checks, and nothing
would notice the removal of.

The tree already KNEW, in three places, and knowing was not enough:
`ci.yml`'s own comment says the resolved tree "pulls bindgen (libclang),
libxml, and the vendor/sce crates" while the install line beside it names only
`libclang-dev clang perl`; `run-ci.sh` states "CI Linux has libxml2 (it builds
...)" as a fact about someone else's image; and the `portability` job installs
libxml2 through vcpkg on Windows with a paragraph explaining exactly why the
build needs it. Three statements of the requirement, no installation of it.

WHAT THE SHORTFALL ARM DERIVES. The population is not a list of libraries
anyone typed. `cargo metadata --all-features` resolves the real build graph;
every package in it that has a build script has that script READ; and the
pkg-config module names it probes for are the system libraries the build will
demand. Today that derivation yields exactly one, `libxml-2.0`, wanted by the
`libxml` crate — which is the crate the downstream error names.

R3009 — the graph is TWO graphs. The SCE pin that added the chain-membership
predicate also took `sce-build` out of `sce-forge-runtime`'s build
dependencies, so `libxml` left the `crates` workspace entirely and survives
only in the generator `sce-build`, a package of SCE's own workspace. An
arm that read `Cargo.toml` alone would have found no build script that
probes anything and reported an EMPTY population, which is how it first read
the pin; the derivation now reads every workspace this repository builds
(`GRAPHS`), and a job reaches the probing crate by building the generator
(`scripts/build-sce.sh`), not by `--workspace`.

THE EXCESS HALF OF THE SAME DERIVATION. `libxml2-dev` used to be on every job
because every job compiled `libxml`. It is now needed exactly where a job
builds a probing crate, so the arm checks the other direction too: a job that
installs the library without that reach is told to drop it. Without that
direction the pin would have left the install lines claiming a need the graph
no longer has, which is the stale-reason class this file exists to close.

The `pkg-config` TOOL is the one package kept out of the excess direction, and
the reason is a limit rather than a preference: a probe needs it, which the
shortfall arm derives, but a job can need it without any probing crate (two
scripts read `.pc` files by hand, and pico's CMake arm resolves Mbed TLS through
it from inside a cmake run), and none of that is visible in a text this census
reads. It stays on every job as R311y865 decided, adjudicated as prose.

`MODULE_APT` maps a module to the Debian package that provides it, and it is
the one hand-written thing here. It is not believed: wherever `pkg-config` and
`dpkg` are both present the gate RESOLVES each row -- `pkg-config
--variable=pcfiledir <mod>` then `dpkg -S <that>/<mod>.pc` -- and reds on a row
that names the wrong package. Both directions again: a probed module with no
row fails, and a row nothing probes fails.

WHICH JOBS. The same reverse-reachability the `cmake` arm uses, over the real
resolve graph: a job needs the package if anything it runs reaches a workspace
member whose closure contains the probing crate. Scoped to jobs whose
`runs-on` names ubuntu, because `apt-install.sh` is what this file is about —
`portability` (macOS + Windows) is out of this gate's subject rather than
exempt from it. It used to install libxml2 through vcpkg on Windows, which this
gate could not see and so could not retire; the SCE pin of R3009 removed the
need and the step with it (`ci.yml` says why).

STATED LIMIT: this arm sees pkg-config consumers and nothing else. `libclang`
is dlopen'd by `clang-sys` rather than probed, `perl` is a program, and
`libpcap-dev` is here for a header a gate reads. Those stay adjudicated as
prose above. The class this closes is the one that actually bit: a crate that
asks pkg-config for a library nobody installed.
"""

from __future__ import annotations

import ast
import functools
import io
import json
import re
import shutil
import subprocess
import sys
import tokenize
from collections.abc import Callable
from pathlib import Path
from typing import NamedTuple

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cargo_activation  # noqa: E402
import cargo_workspaces  # noqa: E402
from runci_plan import HOSTED_WORKFLOWS  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
# The workflows whose jobs run the lanes: the push run, the nightly run and the mutation run. The
# ADJUDICATED keys, the cmake derivation and the BINDGEN_FREE rows are about their jobs, by id.
LANE_WORKFLOWS = tuple(ROOT / p for p in HOSTED_WORKFLOWS)
RUN_CI = ROOT / "scripts/run-ci.sh"

# `<job>::<package>` -> why that job needs it. The job key is the YAML job id
# (the `  <id>:` line), not the human `name:`, because the id is what the rest
# of the file refers to.
#
# Reasons are grouped by package so a reader sees the whole answer for one
# package at once; the table itself is flat so the gate can compare sets.
ADJUDICATED: dict[str, str] = {}


def _add(pkg: str, why: str, jobs: list[str]) -> None:
    for job in jobs:
        ADJUDICATED[f"{job}::{pkg}"] = why


# R2805: the native engine is built outside Cargo and shared by the wz and
# upstream-oracle feature sets. These packages serve its CMake build and its
# shared library at runtime, including on a cache hit.
for _codec_package in ("libsnappy-dev", "liblz4-dev", "libzstd-dev", "zlib1g-dev", "libbz2-dev"):
    _add(_codec_package, "The cached RocksDB engine's five compression codecs.",
         ["ci", "nondefault", "nondefault-builds", "nondefault-legs", "dissect", "interop",
          "feature-gates",
          # The second feature-gates peel restores the same engine for C2's
          # workspace build.
          "feature-gates-peel-2",
          # The fourth peel restores it for C4's preset-ap-full, which reaches
          # librocksdb-sys.
          "feature-gates-peel-4",
          "transport-modes", "reduced-docs",
          # Layer C1ef checks wz-runtime-tokio's `rocksdb` feature, so its job restores the engine.
          "each-feature",
          "capi-c-arms", "e2e-demo", "e2e-demo-pico", "e2e-pico-library",
          "e2e-router-scale", "upper-testers",
          # Layer C1bf clippies every member at its largest feature sets, which turns
          # on wz-runtime-tokio's `rocksdb`, so its job restores the engine.
          "allfeat-clippy"])
_add("cmake", "Builds the cached native RocksDB engine via the local composite action.",
     ["nondefault", "nondefault-builds", "nondefault-legs", "reduced-docs", "each-feature",
      "allfeat-clippy",
      # The fourth feature-gates peel (C4, C4b, C1i, C1bv, C1ch) reaches no zenoh-pico-sys;
      # its cmake is the engine's, which C4's preset-ap-full links.
      "feature-gates-peel-4"])
_add("strace", "Layer C1st's facility oracle reads each packaged artifact's runs through it "
     "(scripts/lib/facility_trace.py --judge).", ["capi-c-arms"])
_add("gdb", "Layer C1uw walks a probe library of the package form to main with GDB, from its "
     "debug file and, the control, without it (scripts/lib/unwind_debug_frame.py "
     "--prove-debugger).", ["capability-cost"])
_add("bubblewrap", "Layer C1st's facility oracle runs a raw Ethernet group on a network of its own "
     "(a user and network namespace), given CAP_NET_RAW over it or not "
     "(scripts/lib/facility_trace.py own_network).", ["capi-c-arms"])
_add("bubblewrap", "Layer C1ob builds every consumer bundle in a bwrap sandbox with a network "
     "namespace of its own, no home and the checkout covered, so a build script that fetches "
     "or reads .git fails (scripts/lib/offline_build.py --build).", ["offline-build"])
_add("bubblewrap", "Layer M's tests of a group's devices make, take and address a device in the network "
     "they enter (crates/wz-capi-pico/tests/system/files/group_device_returns.rs, scout_device_down.rs). "
     "A bwrap sandbox gives the test the right to; a namespace made with `sudo` is entered as the "
     "tree's owner, which has none (scripts/lib/netns-topology.sh netns_fixture_exec).", ["interop"])
_add("locales", "The sources `localedef` makes de_DE.UTF-8 from: the pico C ABI's advanced cache "
     "reads a time in the C locale whatever locale the program set, and its tests read under "
     "a comma-radix locale, which the runner image does not have.", ["nondefault-legs"])
_add("valgrind", "Layer C1cc runs zenoh-c's two leak programs as upstream's CMake does, through "
     "its `run_leak_check.sh` under valgrind (`z_leak_pub_sub_test`, "
     "`z_leak_queryable_get_test`); the job sets WZ_C1CC_REQUIRE.", ["capi-c-arms"])
_add("valgrind", "Layer Zpu plays zenoh-pico's leak script (tests/memory_leak.py), which runs its "
     "programs under valgrind and holds them to its report; a host without it measures nothing "
     "of that case (pico_upstream_programs.py VALGRIND).", ["pico-upstream-linux"])
_add("valgrind", "Layers Irg, Irs and Ird count the instructions of the pico library's operations under "
     "its callgrind (scripts/pico-compare.sh opcount-pair), which measures nothing without it.",
     ["pico-opcount"])
_add("valgrind", "Layers C1st and C1sp build the GNU/Linux C library a package holds laid out by the "
     "plan of its own callgrind trace (wz_package.py, run_text.TEXT_TRACE_TOOL), which the package "
     "build refuses to make without it.", ["capi-c-arms"])


# bindgen, which is where libclang is consumed. 25.2 MB of a 32.3 MB job, and
# the largest single item in this whole census.
#
# R3009 -- who consumes it changed. Until the SCE pin of that round the
# consumer was the forge runtime's own build script, which pulled SCE's XML
# codegen toolchain and, through it, bindgen: a libclang consumer under every wz
# crate carrying a generated codec, and the reason the sentence "a plain `cargo
# build` of the wz stack needs no libxml2/SCE toolchain" was false (R311y22 had
# moved the codegen into committed `out/**` to make it true, and that build
# script undid it; SCE is pinned and read-only from wz sessions, so that was a
# HANDOFF). SCE has since dropped the build script's toolchain, and the
# handoff is paid. What still consumes bindgen:
# `librocksdb-sys` (the storage engine under `wz-runtime-tokio`), `lwip-sys`,
# and, in SCE's workspace only, `libxml`. Measured with
# `cargo tree -e normal,build -i bindgen@<version> --workspace --all-features`
# on each of the two `crates` versions and on SCE's.
#
# Item 861 -- WHO NEEDS IT, measured. The consumers are three crates in the
# `crates` workspace (`librocksdb-sys`, `lwip-sys`, `zenoh-pico-sys`), which put
# the `wz` facade and the integration tests among its members above one, plus `libxml` in the
# generator's part of SCE's workspace, so every job below builds something that
# reaches a consumer EXCEPT the ones in BINDGEN_FREE (see that arm: one job
# today, `validate-codegen`, shown by a recording run to compile nothing). The
# rows are still adjudicated, not derived, because a job's compile set is
# decided by its lanes at run time and the text this file reads cannot say it
# soundly either way (the BINDGEN_FREE comment has both failures).
_add(
    "libclang-dev",
    "bindgen, reached through librocksdb-sys (wz-runtime-tokio's storage "
    "engine), lwip-sys, zenoh-pico-sys, and the `libxml` crate in "
    "SCE's workspace. Every job here builds a member above "
    "one of them; the exception is BINDGEN_FREE (item 861).",
    [
        "ci",
        # Layer C1p32's own job: the pico C ABI library built for i686, whose
        # host preset reaches zenoh-pico-sys (bindgen over pico's headers).
        "pico-i686",
        # Layer Zpu's own job: it builds the pico C ABI library for the host, whose preset
        # reaches zenoh-pico-sys (bindgen over pico's headers), as Layer C1p32's does.
        "pico-upstream-linux",
        # The job of Layers Irg, Irs and Ird: the same library for the host, of two commits.
        "pico-opcount",
        # R3016 -- Layers B and B2 and the sce-codegen build left
        # `validate-codegen` for this job and took the install line with them.
        "codegen-verify",
        # Layer FM's job builds sce-codegen (scripts/build-sce.sh) at sce-build's
        # default features, whose `xsd` reaches the `libxml` crate: bindgen over
        # libxml2's headers.
        "formal-models",
        "verdict-legs",
        # The session-planes job, peeled off `ci` for its budget. It builds only
        # wz-session-core, and `cargo tree -p wz-session-core --all-features
        # -e normal,build,dev -i bindgen` matches no package: it does NOT reach a
        # bindgen consumer. It carries the pair anyway because the README's
        # prerequisite block states them as the baseline of every job that builds
        # (the check at the end of this file holds that claim), and the install is
        # cached with the rest of the job's apt archive.
        "session-planes",
        # Layer C1g, peeled off session-planes for its budget: the same build.
        "session-observer",
        # R2163 — Layer C1cn's own job, peeled off `ci` for its budget. It
        # compiles EVERY member at its non-default features, so every reason on
        # this row that reaches a member reaches it. Its Rust lanes do not reach
        # zenoh-pico-sys; R2805 independently adds cmake for the native engine.
        "nondefault",
        # Layer C1cn's builds, peeled off its last census shard: the same compile
        # gate over the same members, so every reason of this row reaches it too.
        "nondefault-builds",
        # R3464 -- Layer C1bnl's own job, peeled off `dissect`: the legs of the
        # non-default test table build the same members at the same features
        # `nondefault` does, so whatever this row says reaches it too.
        "nondefault-legs",
        # Layer C1bzr's shards: `cargo doc` of every member in its reduced
        # configurations runs the same build scripts `nondefault` compiles.
        "reduced-docs",
        # Layer C1ef's shards: `cargo check` of every member with each feature alone runs
        # the same build scripts, as the reduced configurations do.
        "each-feature",
        # R2525 — Layer C0 + C1cf's own job, peeled off `ci` for item 590's
        # budget. C1cf builds EVERY workspace member with default features OFF,
        # so every reason on this row that reaches a member reaches it. ⚠ It
        # DOES reach the Rust cmake dependency: the nondefault lane iterates
        # the 20 crates carrying a non-default feature, this one iterates all 53
        # members, and `crates/zenoh-pico-sys` is one of them.
        "defaults-off",
        # R3363 — Layer C0, split out of `defaults-off` for its budget. It installs
        # the same list as that job, so it takes the same rows.
        "gate-provenance",
        # R3397 -- Layer C1cs, the C ABI builds' cost. It builds `wz-capi-pico` and
        # `wz-capi-c` only, so it takes the rows a member build takes and not `cmake`.
        "capability-cost",
        "footprint",
        "interop",
        "cross-mcu",
        "zephyr-mcu",
        "zephyr-admin",
        "feature-gates",
        # R2778 — four lanes peeled off `feature-gates` for its budget (C1j,
        # C1z, C1bl, C1bi), none reaching `zenoh-pico-sys` or
        # `wz-integration-tests`, so it takes this row's package and not cmake.
        "feature-gates-peel",
        # The third peel (night run 48197397628) builds what C1j builds, so it
        # takes the rows the job above takes.
        "feature-gates-peel-3",
        # Lanes peeled off `feature-gates` for its budget a second time (C2,
        # C1bo, C1cj). C2 is the workspace clippy, so every member this row
        # reaches is reached.
        "feature-gates-peel-2",
        # C4, C4b and C1i, peeled off the job above for its budget. C4's
        # preset-ap-full reaches librocksdb-sys and its MCU presets lwip-sys.
        "feature-gates-peel-4",
        "routing-adminspace",
        # The adminspace lanes, peeled off the job above for its budget: the same
        # runner setup and the same lanes' crates, so it takes the same rows.
        "adminspace-lanes",
        "transport-modes",
        "isolated-crates",
        # The wz-runtime-tokio matrices (C4c, C4d), peeled off `isolated-crates` for
        # its budget: they build that crate at every subset, so the job takes the
        # same rows.
        "tokio-matrices",
        # Layer C1bf's shards: clippy of every member at its largest feature sets,
        # which reaches librocksdb-sys, lwip-sys and zenoh-pico-sys.
        "allfeat-clippy",
        # R4245 -- five lanes peeled off `isolated-crates` for its budget, one of them
        # Layer C1bz, which documents every workspace member: it takes that job's rows.
        "analyzer-crates",
        "analyzer-docs",
        "capi-c-arms",
        "e2e-demo",
        "e2e-demo-pico",
        "e2e-pico-library",
        "e2e-router-scale",
        "upper-testers",
        "dissect",
    ],
)
_add(
    "clang",
    "the compiler driver bindgen's clang-sys resolves against; paired with "
    "libclang-dev above and carried on the same jobs.",
    [
        "ci",
        "pico-i686",
        # Layer Zpu's own job: the same build as pico-i686's, for the host.
        "pico-upstream-linux",
        # The job of Layers Irg, Irs and Ird: the same build.
        "pico-opcount",
        "codegen-verify",
        "formal-models",
        "verdict-legs",
        "session-planes",
        # Layer C1g, peeled off session-planes for its budget: the same build.
        "session-observer",
        # R2163 — Layer C1cn's own job, peeled off `ci` for its budget. It
        # compiles EVERY member at its non-default features, so every reason on
        # this row that reaches a member reaches it. Its Rust lanes do not reach
        # zenoh-pico-sys; R2805 independently adds cmake for the native engine.
        "nondefault",
        # Layer C1cn's builds, peeled off its last census shard: the same compile
        # gate over the same members, so every reason of this row reaches it too.
        "nondefault-builds",
        # R3464 -- Layer C1bnl's own job, peeled off `dissect`: the legs of the
        # non-default test table build the same members at the same features
        # `nondefault` does, so whatever this row says reaches it too.
        "nondefault-legs",
        # Layer C1bzr's shards: `cargo doc` of every member in its reduced
        # configurations runs the same build scripts `nondefault` compiles.
        "reduced-docs",
        # Layer C1ef's shards: `cargo check` of every member with each feature alone runs
        # the same build scripts, as the reduced configurations do.
        "each-feature",
        # R2525 — Layer C0 + C1cf's own job, peeled off `ci` for item 590's
        # budget. C1cf builds EVERY workspace member with default features OFF,
        # so every reason on this row that reaches a member reaches it. ⚠ It
        # DOES reach the Rust cmake dependency: the nondefault lane iterates
        # the 20 crates carrying a non-default feature, this one iterates all 53
        # members, and `crates/zenoh-pico-sys` is one of them.
        "defaults-off",
        # R3363 — Layer C0, split out of `defaults-off` for its budget. It installs
        # the same list as that job, so it takes the same rows.
        "gate-provenance",
        # R3397 -- Layer C1cs, the C ABI builds' cost. It builds `wz-capi-pico` and
        # `wz-capi-c` only, so it takes the rows a member build takes and not `cmake`.
        "capability-cost",
        "footprint",
        "interop",
        "cross-mcu",
        "zephyr-mcu",
        "zephyr-admin",
        "feature-gates",
        # R2778 — four lanes peeled off `feature-gates` for its budget (C1j,
        # C1z, C1bl, C1bi), none reaching `zenoh-pico-sys` or
        # `wz-integration-tests`, so it takes this row's package and not cmake.
        "feature-gates-peel",
        # The third peel (night run 48197397628) builds what C1j builds, so it
        # takes the rows the job above takes.
        "feature-gates-peel-3",
        # The second peel: C2 is the workspace clippy (see the libclang row).
        "feature-gates-peel-2",
        # The fourth peel: C4's presets reach bindgen (see the libclang row).
        "feature-gates-peel-4",
        "routing-adminspace",
        # The adminspace lanes, peeled off the job above for its budget: the same
        # runner setup and the same lanes' crates, so it takes the same rows.
        "adminspace-lanes",
        "transport-modes",
        "isolated-crates",
        "tokio-matrices",
        "allfeat-clippy",
        "analyzer-crates",
        "analyzer-docs",
        "capi-c-arms",
        "e2e-demo",
        "e2e-demo-pico",
        "e2e-pico-library",
        "e2e-router-scale",
        "upper-testers",
        "dissect",
    ],
)
# `ring`, reached through quinn / rustls / tokio-rustls wherever a TLS or QUIC
# transport-link feature is selected. Verified by `cargo tree -i ring` on
# `wz-runtime-tokio --features routing-accept,transport-link-quic`.
_add(
    "perl",
    "ring's build, reached through quinn / rustls wherever a TLS or QUIC "
    "transport-link feature is selected.",
    [
        "ci",
        "validate-codegen",
        "codegen-verify",
        "verdict-legs",
        # R2163 — Layer C1cn's own job, peeled off `ci` for its budget. It
        # compiles EVERY member at its non-default features, so every reason on
        # this row that reaches a member reaches it. Its Rust lanes do not reach
        # zenoh-pico-sys; R2805 independently adds cmake for the native engine.
        "nondefault",
        # Layer C1cn's builds, peeled off its last census shard: the same compile
        # gate over the same members, so every reason of this row reaches it too.
        "nondefault-builds",
        # R3464 -- Layer C1bnl's own job, peeled off `dissect`: the legs of the
        # non-default test table build the same members at the same features
        # `nondefault` does, so whatever this row says reaches it too.
        "nondefault-legs",
        # Layer C1bzr's shards: `cargo doc` of every member in its reduced
        # configurations runs the same build scripts `nondefault` compiles.
        "reduced-docs",
        # Layer C1ef's shards: `cargo check` of every member with each feature alone runs
        # the same build scripts, as the reduced configurations do.
        "each-feature",
        # R2525 — Layer C0 + C1cf's own job, peeled off `ci` for item 590's
        # budget. C1cf builds EVERY workspace member with default features OFF,
        # so every reason on this row that reaches a member reaches it. ⚠ It
        # DOES reach the Rust cmake dependency: the nondefault lane iterates
        # the 20 crates carrying a non-default feature, this one iterates all 53
        # members, and `crates/zenoh-pico-sys` is one of them.
        "defaults-off",
        # R3363 — Layer C0, split out of `defaults-off` for its budget. It installs
        # the same list as that job, so it takes the same rows.
        "gate-provenance",
        # R3397 -- Layer C1cs, the C ABI builds' cost. It builds `wz-capi-pico` and
        # `wz-capi-c` only, so it takes the rows a member build takes and not `cmake`.
        "capability-cost",
        "footprint",
        "feature-gates",
        # R2778 — four lanes peeled off `feature-gates` for its budget (C1j,
        # C1z, C1bl, C1bi), none reaching `zenoh-pico-sys` or
        # `wz-integration-tests`, so it takes this row's package and not cmake.
        "feature-gates-peel",
        # The third peel (night run 48197397628) builds what C1j builds, so it
        # takes the rows the job above takes.
        "feature-gates-peel-3",
        # The second peel: C2 is the workspace clippy, which selects the TLS and
        # QUIC link features where `ring` is reached.
        "feature-gates-peel-2",
        # The fourth peel: C4's preset-ap-full and preset-zenoh-cpp reach `ring`.
        "feature-gates-peel-4",
        "routing-adminspace",
        # The adminspace lanes, peeled off the job above for its budget: the same
        # runner setup and the same lanes' crates, so it takes the same rows.
        "adminspace-lanes",
        "transport-modes",
        "isolated-crates",
        "tokio-matrices",
        # Layer C1bf's shards: every member at its largest feature sets selects
        # the TLS and QUIC link features where `ring` is reached.
        "allfeat-clippy",
        "analyzer-crates",
        "analyzer-docs",
        "capi-c-arms",
        "e2e-demo",
        "e2e-demo-pico",
        "e2e-pico-library",
        "e2e-router-scale",
        "upper-testers",
        "dissect",
    ],
)
# R2054 (open-debt item 384) — the ADJUDICATOR for `wz_capture::link`'s BSD
# address-family table. That set (`BSD_AF_INET6 = [24, 28, 30]`) was decided
# once by hand, in a session, by feeding `tcpdump` families in both byte orders;
# the repository kept the answer and not the question. Layer C1bn now runs
# `bsd_af_tcpdump_adjudicator` with `WZ_TCPDUMP_REQUIRE=1`, which asks the tool
# the same question on every run -- so the tool has to be on that job. ONE job
# only, and the smallest one that owns wz-capture's default-feature tests: this
# is a ~500 kB package on a mirror this file measures at ~27 kB/s, so it is
# carried where the gate is and nowhere else.
_add(
    "tcpdump",
    "the adjudicator Layer C1bn holds wz_capture::link's BSD address-family "
    "table against (item 384); armed with WZ_TCPDUMP_REQUIRE so its absence "
    "reds instead of skipping.",
    ["dissect"],
)
# R2055 (open-debt item 391) — the ADJUDICATOR for `LINK_TYPE_SWEEP_CEILING`.
# The link-type sweep claims to cover every type a capture file can name, which
# is a claim about libpcap's assignments, and nothing re-read libpcap: a type
# above the ceiling would be invisible to the sweep built to see it. libpcap
# states the bound itself as `DLT_MATCHING_MAX` in `pcap/dlt.h`, and that header
# is what `libpcap-dev` puts on the runner. Layer C1bn runs
# `pcap_dlt_header_adjudicator` with `WZ_DLT_HEADER_REQUIRE=1`, so an absent
# header reds instead of skipping. ONE job, the same one as `tcpdump` above and
# for the same reason: it is where wz-capture's default-feature tests live.
# R2058 (open-debt item 250) — `/etc/protocols`, one of the two sources the IP
# protocol furniture split reads (the other is `tcpdump`, above). It splits the
# 241 numbers this build calls furniture into the ones a shipped tool speaks for
# and the ones nobody here has examined, so a number that gains an opinion reds
# instead of hiding in a count. `netbase` is Priority: important and therefore
# already on the runner image; declared anyway because Layer C1bn ARMS on the
# file's absence, which makes its presence a statement rather than a guess. The
# install is a no-op when it is already there, so the mirror cost is nil.
_add(
    "netbase",
    "/etc/protocols, which Layer C1bn holds the IP protocol furniture class "
    "against (item 250); armed with WZ_PROTO_REGISTRY_REQUIRE so its absence "
    "reds instead of skipping.",
    ["dissect"],
)
_add(
    "libpcap-dev",
    "pcap/dlt.h, which Layer C1bn holds LINK_TYPE_SWEEP_CEILING against via "
    "DLT_MATCHING_MAX (item 391); armed with WZ_DLT_HEADER_REQUIRE so its "
    "absence reds instead of skipping.",
    ["dissect"],
)
# The ADJUDICATOR for the `.proto` door (`wz_dissect_declarations_from_proto`):
# `protoc` compiles a corpus of schemas and the door must declare what each
# descriptor implies and blame the file and line `protoc` blames. Layer C1bn
# runs `proto_door_protoc_oracle` with `WZ_PROTOC_REQUIRE=1`, so the tool has to
# be on that job. Two packages because Debian splits them: the compiler, and the
# `descriptor.proto` it needs in order to print a descriptor. ONE job, the same
# one as `tcpdump` above and for the same reason: it is where the
# default-feature dissection tests live.
_add(
    "protobuf-compiler",
    "protoc, the adjudicator Layer C1bn holds the .proto door against; armed "
    "with WZ_PROTOC_REQUIRE so its absence reds instead of skipping.",
    ["dissect"],
)
_add(
    "libprotobuf-dev",
    "/usr/include/google/protobuf/descriptor.proto, which `protoc --decode` "
    "needs to print the descriptor Layer C1bn compares the .proto door "
    "against; armed with WZ_PROTOC_REQUIRE so its absence reds instead of "
    "skipping.",
    ["dissect"],
)
# The ADJUDICATOR for the nanopb size (`max_encoded_size`): nanopb's own
# generator, installed by `scripts/nanopb-reference-sizes.sh --generate` into a
# virtual environment. Layer C1bn runs `proto_nanopb_tests` with
# `WZ_NANOPB_REFERENCE_REQUIRE=1`, so `python3 -m venv` has to work on that job,
# and Debian ships `python3` without the module it needs (`ensurepip`) until this
# package is installed. The same ONE job as `protobuf-compiler` above.
_add(
    "python3-venv",
    "ensurepip, which `python3 -m venv` needs to build the virtual environment "
    "nanopb's generator is installed into; Layer C1bn compares the nanopb size "
    "with that generator, armed with WZ_NANOPB_REFERENCE_REQUIRE so its absence "
    "reds instead of skipping.",
    ["dissect"],
)
# The `cmake` rows are DERIVED below as well as listed here; the list is what
# makes an unjustified site fail by name, the derivation is what stops this
# reason from being believed after the tree stops supporting it.
_add(
    "cmake",
    "zenoh-pico-sys's build script (the only `cmake` crate consumer in the "
    "workspace), reached directly or through wz-integration-tests' "
    "dev-dependency on it. DERIVED below, not believed.",
    # R2525 — `defaults-off` joins for the reason this row states rather than an
    # exception to it: Layer C1cf iterates EVERY workspace member, and
    # `crates/zenoh-pico-sys` is a member, so the lane reaches the one `cmake`
    # consumer by naming it. That is the same test the row already applies, and
    # nondefault gets a separate native-engine row above (R2805).
    ["ci", "validate-codegen", "codegen-verify", "interop", "feature-gates",
     "feature-gates-peel-2",
     "transport-modes", "isolated-crates", "analyzer-docs", "capi-c-arms",
     "e2e-demo",
     "e2e-demo-pico", "e2e-pico-library", "e2e-router-scale", "upper-testers", "dissect", "defaults-off", "gate-provenance"],
)
_add(
    "cmake",
    "capability_cost_gate.py builds zenoh-pico from the submodule as the same "
    "build as each pico case, the denominator of the size ratio it prints. "
    "DERIVED below (it invokes cmake), not believed.",
    ["capability-cost"],
)
_add(
    "cmake",
    "Zephyr's own west/CMake build, invoked BY west rather than by a command "
    "this tree writes, so the derivation cannot see it. Declared by name in "
    "DECLARED_OUTSIDE_CARGO.",
    ["zephyr-mcu", "zephyr-admin"],
)
_add("ninja-build", "Zephyr's west build generator.", ["zephyr-mcu", "zephyr-admin"])
_add("device-tree-compiler", "Zephyr devicetree.", ["zephyr-mcu", "zephyr-admin"])
_add("xz-utils", "unpacking the Zephyr SDK tarball.", ["zephyr-mcu", "zephyr-admin"])
_add(
    "gcc-arm-none-eabi",
    "the bare-metal ARM toolchain the cross-compile and MCU boot lanes link "
    "with.",
    ["cross-mcu", "zephyr-mcu", "zephyr-admin"],
)
_add(
    "libnewlib-arm-none-eabi",
    "newlib for that toolchain.",
    ["cross-mcu", "zephyr-mcu", "zephyr-admin"],
)
_add(
    "qemu-system-arm",
    "the MCU boot lanes' emulator (Layer Q / the Zephyr boot).",
    ["cross-mcu", "zephyr-mcu", "zephyr-admin"],
)
# R2104 (open-debt item 522) — this row used to name three jobs, on the reason
# that libxml was built "from a checkout rather than the image's copy" on those
# and not the others. The SHORTFALL arm refutes it: `libxml`'s build script
# probes pkg-config on EVERY job that compiles it, which is all thirteen, and
# the other ten were getting the binary from the runner image.
#
# R3009 -- the probe left the `crates` workspace with the SCE pin, so the
# derived reason now covers the jobs that build the generator (`libxml2-dev`'s row).
# The row still lists every job and that is deliberate: the tool is kept on all
# of them as R311y865 decided, because two scripts and pico's TLS cmake arm read
# `.pc` files with it and none of that is visible to a text census (see
# `DERIVED_NATIVE`). It costs about a second per job.
_add(
    "pkg-config",
    "the tool libxml's build script probes libxml-2.0 through (the SHORTFALL "
    "arm derives that as the jobs that build the generator), and, on every job, the "
    "tool `install-mbedtls.sh` / `build-zenoh-pico-cli.sh` and pico's Mbed TLS "
    "cmake arm read `.pc` files with. Not derivable as excess; kept per "
    "R311y865.",
    [
        "ci",
        "pico-i686",
        # Layer Zpu's own job: it builds zenoh-pico and Mbed TLS by cmake, whose TLS arm reads
        # `.pc` files with this tool.
        "pico-upstream-linux",
        # The job of Layers Irg, Irs and Ird: the same two, for the counted programs' headers.
        "pico-opcount",
        "validate-codegen",
        "codegen-verify",
        # The sce-codegen build of Layer FM's job reaches `libxml`, whose build
        # script probes libxml-2.0 through this tool.
        "formal-models",
        "verdict-legs",
        # The session-planes job, peeled off `ci` for its budget. It builds only
        # wz-session-core (and what that crate resolves), which reaches neither
        # bindgen nor ring nor cmake -- `cargo tree -p wz-session-core
        # --all-features -e normal,build,dev -i bindgen` matches no package -- so
        # it takes this row's package, which is kept on every job, and nothing else.
        "session-planes",
        # Layer C1g, peeled off session-planes for its budget: the same build.
        "session-observer",
        # R2163 — Layer C1cn's own job, peeled off `ci` for its budget. It
        # compiles EVERY member at its non-default features, so every reason on
        # this row that reaches a member reaches it. Its Rust lanes do not reach
        # zenoh-pico-sys; R2805 independently adds cmake for the native engine.
        "nondefault",
        # Layer C1cn's builds, peeled off its last census shard: the same compile
        # gate over the same members, so every reason of this row reaches it too.
        "nondefault-builds",
        # R3464 -- Layer C1bnl's own job, peeled off `dissect`: the legs of the
        # non-default test table build the same members at the same features
        # `nondefault` does, so whatever this row says reaches it too.
        "nondefault-legs",
        # Layer C1bzr's shards: `cargo doc` of every member in its reduced
        # configurations runs the same build scripts `nondefault` compiles.
        "reduced-docs",
        # Layer C1ef's shards: `cargo check` of every member with each feature alone runs
        # the same build scripts, as the reduced configurations do.
        "each-feature",
        # R2525 — Layer C0 + C1cf's own job, peeled off `ci` for item 590's
        # budget. C1cf builds EVERY workspace member with default features OFF,
        # so every reason on this row that reaches a member reaches it. ⚠ It
        # DOES reach the Rust cmake dependency: the nondefault lane iterates
        # the 20 crates carrying a non-default feature, this one iterates all 53
        # members, and `crates/zenoh-pico-sys` is one of them.
        "defaults-off",
        # R3363 — Layer C0, split out of `defaults-off` for its budget. It installs
        # the same list as that job, so it takes the same rows.
        "gate-provenance",
        # R3397 -- Layer C1cs, the C ABI builds' cost. It builds `wz-capi-pico` and
        # `wz-capi-c` only, so it takes the rows a member build takes and not `cmake`.
        "capability-cost",
        "footprint",
        "interop",
        "cross-mcu",
        "zephyr-mcu",
        "zephyr-admin",
        "feature-gates",
        # R2778 — four lanes peeled off `feature-gates` for its budget (C1j,
        # C1z, C1bl, C1bi), none reaching `zenoh-pico-sys` or
        # `wz-integration-tests`, so it takes this row's package and not cmake.
        "feature-gates-peel",
        # The third peel (night run 48197397628) builds what C1j builds, so it
        # takes the rows the job above takes.
        "feature-gates-peel-3",
        "feature-gates-peel-2",
        "feature-gates-peel-4",
        "routing-adminspace",
        # The adminspace lanes, peeled off the job above for its budget: the same
        # runner setup and the same lanes' crates, so it takes the same rows.
        "adminspace-lanes",
        "transport-modes",
        "isolated-crates",
        "tokio-matrices",
        "allfeat-clippy",
        "analyzer-crates",
        "analyzer-docs",
        "capi-c-arms",
        "e2e-demo",
        "e2e-demo-pico",
        "e2e-pico-library",
        "e2e-router-scale",
        "upper-testers",
        "dissect",
    ],
)
_add("python3-yaml", "the workflow-shape lints Layer C0 runs on ci.yml.", ["ci"])
# Layer C1p32 builds and runs the pico C ABI and the crates it links for `i686-unknown-linux-gnu`.
# rustc links that target through `cc -m32`, `ring`'s build script compiles its C and assembly
# with the same, and the unix host layer's pthread probe compiles a 32-bit program to compare its
# sizes with; the runner's gcc has no 32-bit mode or 32-bit C library without this package.
_add("gcc-multilib", "the 32-bit mode of the C compiler and the 32-bit C library the i686 target "
     "of Layer C1p32 links, builds `ring` and probes pthread sizes with (`cc -m32`).", ["pico-i686"])
# Layer C1ob's own job builds the four consumer bundles of deploy/offline-build.json and nothing
# else. `wz-ap-demo` at `preset-ap-full` holds librocksdb-sys, whose build script loads libclang
# through bindgen: the entry's `libclang` tool. `perl` is not here, measured: the vendored ring has
# no `.git` of its own, so its build script takes the pregenerated assembly
# (third-party/ring/build.rs, `is_git`), and the lane's PATH has no perl to call.
_add("libclang-dev", "bindgen, reached through librocksdb-sys in the `ap-demo` bundle Layer C1ob "
     "builds (the entry's `libclang` tool).", ["offline-build"])
_add("clang", "the compiler driver bindgen's clang-sys resolves against; paired with "
     "libclang-dev for the `ap-demo` bundle Layer C1ob builds.", ["offline-build"])
_add("pkg-config", "kept on every job per R311y865 (see the row above); the sandbox Layer C1ob "
     "builds in does not put it on PATH, so no bundle depends on it.", ["offline-build"])
# Layers Vasan and Vtsan play zenoh-pico's own tests against the C library built as the package is,
# under each sanitizer (scripts/verify.sh upstream, scripts/lib/pico_upstream_programs.py): each
# scenario in a namespace sandbox of its own, the ports and the groups its programs fix being its
# alone, and the pico headers of the C programs built through zenoh-pico-sys, whose bindgen loads
# libclang.
_add("bubblewrap", "Layers Vasan and Vtsan play each scenario of zenoh-pico's tests in a user and "
     "network namespace of its own (scripts/lib/netns-sandbox.sh), as the ports and groups its "
     "programs fix need (scripts/lib/pico_upstream_programs.py linux_network).",
     ["verify-asan", "verify-tsan"])
_add("libclang-dev", "bindgen over pico's headers, reached through zenoh-pico-sys, which the C "
     "programs and zenoh-pico's tests of Layers Vasan and Vtsan build against.",
     ["verify-asan", "verify-tsan"])
_add("clang", "the compiler driver bindgen's clang-sys resolves against; paired with "
     "libclang-dev for zenoh-pico-sys in Layers Vasan and Vtsan.", ["verify-asan", "verify-tsan"])
_add("llvm", "llvm-symbolizer, which the sanitizer's runtime names the functions of a report's "
     "stacks with; scripts/verify.sh refuses to run Layers Vasan and Vtsan without it.",
     ["verify-asan", "verify-tsan"])
_add("pkg-config", "kept on every job per R311y865 (see the row above); pico's Mbed TLS cmake arm, "
     "which zenoh-pico's control of the tls/ link builds over in Layers Vasan and Vtsan, reads "
     "`.pc` files with it.", ["verify-asan", "verify-tsan"])
# R2104 (open-debt item 522) — the package this file was carrying a hole for.
# `libxml`'s build script probes pkg-config for `libxml-2.0` and PANICS when it
# is absent.
#
# R3009 -- this row used to list every job in the file, because every job
# compiled that crate through the forge runtime's build script. The SCE pin of
# that round dropped the XML toolchain from that build script, so `libxml` is in
# the generator `sce-build` only, and the row names the jobs that build it. They
# are what the derivation finds: the SHORTFALL arm
# demands the package wherever a job reaches the probe and the EXCESS arm reds
# wherever a job installs it without reaching it, so this row is checked from
# both sides and a job joins it the day it starts building the generator.
_add(
    "libxml2-dev",
    "libxml's build script probes pkg-config for `libxml-2.0`, and `libxml` is "
    "reached only through `sce-build`, the generator that "
    "`scripts/build-sce.sh` builds. DERIVED by the SHORTFALL and EXCESS arms.",
    ["codegen-verify", "cross-mcu", "formal-models", "gate-provenance"],
)
_add(
    "protobuf-compiler",
    "mnemosyne-server's build script, which is what the `Install protoc` step "
    "of `validate-codegen` says it is for (it sits beside `Install "
    "mnemosyne-cli`). This row used to name the Protobuf emit Layer B verifies; "
    "Layer B left that job in R3016 and nothing in `xtask` or the vendored "
    "backends spells `protoc`. R4290: `gate-provenance` installs mnemosyne-cli "
    "too, for the one armed run of Layer C0.",
    ["validate-codegen", "gate-provenance"],
)

# The crate whose build script is the only `cmake` consumer in the workspace,
# and the crate that reaches it through a DEV-dependency.
#
# The second name is here because leaving it out is a mistake this file already
# made. `cargo tree -e normal,build -i zenoh-pico-sys` answers "no dependents",
# and acting on that would have dropped `cmake` from jobs whose lanes test
# `wz-integration-tests` — whose dev-dependency on it `-e normal,build` does
# not show. `-e normal,build,dev` is the question that has the whole answer.
CMAKE_CRATES = ("zenoh-pico-sys", "wz-integration-tests")

# Jobs whose cmake use no command in this tree spells, so the derivation below
# structurally cannot find it. One entry, and it has to earn its place: the
# value is the caller, so a reader can go and check.
DECLARED_OUTSIDE_CARGO = {
    "zephyr-mcu": "`west build` drives Zephyr's own CMake build system",
    "zephyr-admin": "`west build` drives Zephyr's own CMake build system",
}


# Open-debt item 945: a job names its packages in ONE list file, the file its
# archive cache key hashes, and `apt-install.sh --list` installs from it. The
# canonical form is what lets jobs with equal lists share one cache entry, so
# it is held here as well as at install time: `image <ImageOS>` first, then one
# package per line, sorted in the C locale, no repeats, no comments.
APT_LISTS = ROOT / ".github/apt-packages"
APT_LIST_IMAGE = re.compile(r"^image ([a-z0-9.]+)$")
APT_LIST_PACKAGE = re.compile(r"^[a-z0-9][a-z0-9+.-]*(=[A-Za-z0-9.+:~-]+)?$")


def read_apt_list(path: Path) -> list[str]:
    """The packages of a list file, or ValueError naming what is not canonical."""
    rel = path.relative_to(ROOT) if path.is_relative_to(ROOT) else path
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as e:
        raise ValueError(f"{rel}: cannot be read ({e})") from e
    if not text.endswith("\n"):
        raise ValueError(f"{rel}: does not end with a newline")
    lines = text[:-1].split("\n")
    if not APT_LIST_IMAGE.match(lines[0]):
        raise ValueError(f"{rel}: must open with `image <ImageOS>`, found {lines[0]!r}")
    pkgs = lines[1:]
    if not pkgs:
        raise ValueError(f"{rel}: names no package")
    for p in pkgs:
        if not APT_LIST_PACKAGE.match(p):
            raise ValueError(
                f"{rel}: {p!r} is not a package name (no comments, no blank lines)"
            )
    if pkgs != sorted(set(pkgs)):
        raise ValueError(
            f"{rel}: packages must be sorted in the C locale with no repeats, so "
            "that equal lists hash equal and share one cache entry"
        )
    return pkgs


def site_packages(text: str, job: str, where: str) -> set[str]:
    """The packages one install site names: its arguments, or its `--list` file.

    The list path is written with `${GITHUB_JOB}` in the workflow so a job can
    only read its own file; it is resolved here with the job the site sits in.
    """
    words = [w.strip("\"'") for w in text.replace("\\", " ").split() if w]
    if "--list" in words:
        i = words.index("--list")
        if i + 1 >= len(words):
            raise RuntimeError(f"{where}: `--list` names no file")
        rel = words[i + 1].replace("${GITHUB_JOB}", job).replace("$GITHUB_JOB", job)
        try:
            return set(read_apt_list(ROOT / rel))
        except ValueError as e:
            raise RuntimeError(f"{where}: {e}") from e
    return {w for w in words if not w.startswith("-")}


def list_file_findings(path: Path) -> list[str]:
    """Each list file of a workflow is read by the job it is named after, and
    each `--list` site of that workflow reads a file that exists."""
    findings: list[str] = []
    wf_dir = APT_LISTS / path.stem
    files = {p.stem for p in wf_dir.glob("*.list")} if wf_dir.is_dir() else set()
    readers: set[str] = set()
    job = None
    for line in path.read_text().splitlines():
        m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
        if m:
            job = m.group(1)
        if line.strip().startswith("#") or "apt-install.sh --list" not in line:
            continue
        if '".github/apt-packages/' + path.stem + '/${GITHUB_JOB}.list"' not in line:
            findings.append(
                f"{path.name} [{job}]: an `apt-install.sh --list` site that does not read "
                f"`.github/apt-packages/{path.stem}/${{GITHUB_JOB}}.list`; a job reads its "
                "own list, the one its archive key hashes"
            )
            continue
        readers.add(job)
    for stem in sorted(files - readers):
        findings.append(
            f".github/apt-packages/{path.stem}/{stem}.list: no job of {path.name} named "
            f"`{stem}` installs from it; a list nobody reads still moves nobody's key"
        )
    for j in sorted(readers - files):
        findings.append(
            f"{path.name} [{j}]: installs from .github/apt-packages/{path.stem}/{j}.list, "
            "which does not exist; hashFiles() of a missing file is empty and every such "
            "job would share one key"
        )
    return findings


def lane_sites() -> dict[str, set[str]]:
    """job id -> the packages its `apt-install.sh` steps install, over the lane workflows.

    A job id is a key of ADJUDICATED alone, so two lane workflows may not both install
    packages in a job of one id."""
    out: dict[str, set[str]] = {}
    owner: dict[str, str] = {}
    for path in LANE_WORKFLOWS:
        lines = path.read_text().splitlines()
        job = None
        for i, line in enumerate(lines):
            m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
            if m:
                job = m.group(1)
            if "apt-install.sh" not in line or line.strip().startswith("#"):
                continue
            if job is None:
                raise RuntimeError(f"{path.name}:{i + 1}: an apt step outside any job")
            if owner.setdefault(job, path.name) != path.name:
                raise RuntimeError(
                    f"{path.name}:{i + 1}: job `{job}` installs packages in {owner[job]} too, "
                    "and ADJUDICATED names a job by its id alone"
                )
            text = line.split("apt-install.sh", 1)[1]
            j = i
            # A package list may be wrapped across continuation lines.
            while lines[j].rstrip().endswith("\\"):
                j += 1
                text += " " + lines[j]
            pkgs = site_packages(text, job, f"{path.name}:{i + 1}")
            out.setdefault(job, set()).update(pkgs)
    return out


# A REAL cmake invocation, as opposed to the token `cmake` appearing as an apt
# package name or as a stand-in argument.
#
# The distinction is not pedantic: `run-ci.sh`'s own Layer C0g drives
# `apt-install.sh` with the literal argument `cmake` five times, so a rule that
# accepted the bare token would mark every job running C0g as needing cmake and
# the derived arm would answer yes to everything — a check that cannot say no.
# The last arm is a Python argument list (`["cmake", "-S", ...]`), the form
# `capability_cost_gate.py` builds zenoh-pico's same-build reference with.
CMAKE_INVOCATION = re.compile(
    r"command -v cmake|cmake\s+(?:-S|--build|\.\.)|for tool in [^\n]*\bcmake\b"
    r'|run\("cmake",\s*"(?:-S|--build)"'
    r'|\[\s*"cmake",\s*"(?:-S|--build)"'
)


# R2585 — the THIRD way a job reaches a workspace member, after `--workspace`
# and naming the crate: a script that decides its members AT RUN TIME from
# `cargo metadata`. Its text names no crate, so the two readers above could not
# see it, and they did not. Layer C1cf iterates every member through
# `reduced-features-gate.sh`, and `defaults-off`'s cmake need was credited for
# as long as that job existed to a different string: Layer C0 carried an inline
# heredoc whose code line held `cargo test -p wz-integration-tests`. R2585
# moved that heredoc into a module, the string left C0's body, and this census
# reported C1cf's cmake as unused. That report was false, and the green before it
# had been true for the wrong reason.
#
# Resolved by ASKING, never by guessing from the text:
#   * a script that offers `--list-members` is run with it, and the members it
#     prints (minus any it marks `excluded`) are what it reaches. That is how a
#     FILTERED enumeration is told apart from a full one:
#     `nondefault-members.sh` reads the same metadata and keeps the crates with a
#     feature their default build leaves off.
#   * any other reached text that lists `cargo metadata --no-deps` packages
#     reaches EVERY member, which is what an unfiltered listing is.
# A script that cannot answer is a FAIL (RuntimeError), not an empty set.
LIST_MEMBERS_FLAG = "--list-members"
# OFFERING the flag is parsing it. `nondefault-tests-gate.sh` CALLS
# `nondefault-members.sh --list-members`, and running the caller with the
# flag would do whatever its own argument handling does with a stranger.
OFFERS_LIST_MEMBERS = re.compile(r'==\s*"--list-members"')
METADATA_LISTING = re.compile(r"cargo metadata[^\n]*--no-deps")
WORKSPACE_FLAG = re.compile(r"--workspace(?![\w-])")
PACKAGES_READ = re.compile(r"""\[\s*["']packages["']\s*\]""")


@functools.lru_cache(maxsize=None)
def workspace_members() -> tuple[str, ...]:
    """Every workspace member, from cargo's own metadata."""
    proc = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=ROOT / "crates", capture_output=True, text=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"`cargo metadata --no-deps` failed: {proc.stderr.strip()[:200]}")
    names = tuple(sorted(p["name"] for p in json.loads(proc.stdout)["packages"]))
    if not names:
        raise RuntimeError("`cargo metadata --no-deps` listed no workspace member")
    return names


@functools.lru_cache(maxsize=None)
def listed_members(rel: str) -> tuple[str, ...]:
    """The members `scripts/<rel> --list-members` says it builds."""
    proc = subprocess.run(
        ["bash", str(ROOT / "scripts" / rel), LIST_MEMBERS_FLAG],
        cwd=ROOT, capture_output=True, text=True,
    )
    rows = [line.split() for line in proc.stdout.splitlines() if line.strip()]
    if proc.returncode != 0 or not rows:
        raise RuntimeError(
            f"`scripts/{rel} {LIST_MEMBERS_FLAG}` gave rc={proc.returncode} and "
            f"{len(rows)} row(s); a script that decides its members at run time "
            f"must be able to say which"
        )
    return tuple(r[0] for r in rows if len(r) < 2 or r[1] != "excluded")


@functools.lru_cache(maxsize=None)
def _runci_functions() -> tuple[tuple[str, ...], dict[str, int]]:
    """`run-ci.sh` as (its lines, function name -> the line it starts on)."""
    body_lines = tuple(RUN_CI.read_text().splitlines())
    starts: dict[str, int] = {}
    for i, line in enumerate(body_lines):
        m = re.match(r"^([a-z0-9_]+)\(\)\s*\{", line)
        if m:
            starts[m.group(1)] = i
    return body_lines, starts


@functools.lru_cache(maxsize=None)
def layer_dispatch() -> dict[str, str]:
    """`--layer <name>` -> the `run-ci.sh` function that runs it."""
    return dict(re.findall(r"run_layer ([A-Za-z0-9]+) ([a-z0-9_]+)", RUN_CI.read_text()))


def layer_body(fn: str) -> str:
    """One `run-ci.sh` function, bounded by the top-level closing brace.

    Brace COUNTING was the first attempt and it silently over-ran: shell
    carries `{` inside `${...}`, inside comments and inside strings, so the
    depth never returned to zero and the "body" ran to the end of a
    14000-line file. Every job then appeared to reach every crate, the
    derived arm accepted all of them, and the gate printed a green line
    about a check that had not discriminated anything. `run-ci.sh` closes
    its functions with a brace in column 0, which is a fact about the file
    rather than about shell, so this reads that instead.
    """
    body_lines, starts = _runci_functions()
    start = starts.get(fn)
    if start is None:
        return ""
    out = [body_lines[start]]
    for line in body_lines[start + 1:]:
        out.append(line)
        if line == "}":
            break
    return "\n".join(out)


def code_only(text: str) -> str:
    """Drop whole-line comments.

    The derivation must read what a job RUNS, not what anyone wrote about
    it. Without this the check answered yes to four jobs on the strength of
    the comments R311y881 had just added to say cmake was NOT needed there:
    a sentence explaining an absence was counted as evidence of a presence.
    Trailing comments are left alone — a `#` mid-line is only reliably a
    comment after a shell parse, and getting that wrong would drop code.
    """
    return "\n".join(
        line for line in text.splitlines() if not line.lstrip().startswith("#")
    )


# WHAT A PYTHON FILE RUNS. A shell file is read whole, its comments aside
# (`code_only`): its calls have too many shapes for one pattern to hold, and
# erring there only keeps a package. A Python file names what it runs in strings,
# and it also writes strings that run nothing: docstrings, the sentences it prints
# for a person ("run scripts/regen-codegen.sh and stage out/**"), and the fixtures
# its selftest hands its own reader (`"cargo run --manifest-path
# xtask/Cargo.toml -- regen"`). Reading those as calls joined every job that runs a
# gate quoting `scripts/land.sh` in its prose to the landing queue's programs, and
# through them to the generator's build, so the shortfall arm demanded
# `libxml2-dev` of jobs that build nothing of it. So a Python file is read
# as the text it RUNS (`python_run_text`): its code, each string of one word as it
# is written (an argument list's item, `"scripts/land.sh"`, `"wz-capi-c"`), and of
# a string of several words only the commands it opens (`command_segments`). A table
# of paths the file only looks others up in runs none of them (`_compared_tables`):
# `size_inputs.LEFT_OUT` names the scripts no image is built from, and each of them
# was read as run by whatever job reads an image's inputs.
SCRIPT_PATH = re.compile(r"scripts/([A-Za-z0-9_./-]+\.(?:sh|py))")
_COMMAND_START = re.compile(r"(?:^|&&|\|\||[;|(\x60]|\$\()[ \t]*", re.M)
# The programs whose calls this census reads (cargo, cmake, a script and what
# runs one), after the environment and wrappers a command line puts first.
_COMMAND_OPENER = re.compile(
    r"(?:[A-Za-z_][A-Za-z0-9_]*=\S*[ \t]+)*"
    r"(?:(?:env|exec|nice|time|timeout[ \t]+\S+)[ \t]+)*"
    r"(?:(?:cargo|cmake|bash|sh|source|\.|python3?)(?=[ \t]|$)|[\"']?\S*scripts/)"
)
_COMMAND_END = re.compile(r"&&|\|\||[;|]|(?<!\\)\n")
# A function whose strings are its own fixtures: what it runs is the reader it
# tests, never the command texts it feeds that reader.
_SELFTEST_FUNCTION = re.compile(r"selftest|^test_")


def command_segments(text: str) -> list[str]:
    """The commands `text` opens: each from a command line's start (a line's, or
    after `&&`, `||`, `;`, `|`, `(`, a backtick or `$(`) to its end, where
    it starts with a program this census reads."""
    got: list[str] = []
    for start in _COMMAND_START.finditer(text):
        if _COMMAND_OPENER.match(text, start.end()):
            end = _COMMAND_END.search(text, start.end())
            got.append(text[start.end():end.start() if end else len(text)])
    return got


@functools.lru_cache(maxsize=None)
def _constants_named_elsewhere() -> frozenset[str]:
    """The constants a Python file below scripts/ reads of another: `module.NAME`, or a name an import takes."""
    named: set[str] = set()
    for path in sorted((ROOT / "scripts").rglob("*.py")):
        text = code_only(path.read_text(encoding="utf-8", errors="replace"))
        named.update(re.findall(r"\w\.([A-Z_][A-Z0-9_]*)\b", text))
        for taken in re.findall(r"^[ \t]*from[ \t]+\S+[ \t]+import[ \t]+(\([^)]*\)|[^\n]*)", text, re.M):
            named.update(re.findall(r"\w+", taken))
    return frozenset(named)


def _compared_tables(tree: ast.Module) -> list[ast.expr]:
    """The literal tables of strings a module gives a constant's name and does nothing with but ask whether another
    text is in one, or begins or ends with one. A name another file reads is none: what is done with it is not seen
    here, and a table taken for run only keeps a package."""
    tables: dict[str, list[ast.expr]] = {}
    for node in tree.body:
        if (isinstance(node, ast.Assign) and len(node.targets) == 1 and isinstance(node.targets[0], ast.Name)
                and isinstance(node.value, (ast.Tuple, ast.List, ast.Set)) and node.value.elts
                and all(isinstance(e, ast.Constant) and isinstance(e.value, str) for e in node.value.elts)):
            tables.setdefault(node.targets[0].id, []).append(node.value)
    asked: set[int] = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Compare):
            asked.update(id(of) for op, of in zip(node.ops, node.comparators) if isinstance(op, (ast.In, ast.NotIn)))
        elif (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
              and node.func.attr in ("startswith", "endswith") and len(node.args) == 1):
            asked.add(id(node.args[0]))
    used = {node.id for node in ast.walk(tree)
            if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) and id(node) not in asked}
    looked_up = {node.id for node in ast.walk(tree) if id(node) in asked and isinstance(node, ast.Name)}
    return [table for name, given in tables.items()
            if name in looked_up and name not in used and name not in _constants_named_elsewhere() for table in given]


def python_run_text(source: str) -> str:
    """What the Python file `source` runs, as text the arms read; see above.

    Comments, bare string statements, every string of a table only looked up in
    (`_compared_tables`) and every string inside a selftest's function are blanked; a string of several words keeps only its commands, in
    the quotes it had. A file that does not parse is read as a shell file is,
    which can only keep a package.
    """
    try:
        tree = ast.parse(source)
        comments = [tok for tok in tokenize.generate_tokens(io.StringIO(source).readline)
                    if tok.type == tokenize.COMMENT]
    except (SyntaxError, tokenize.TokenError):
        return code_only(source)
    lines = source.splitlines(keepends=True)

    def char_col(row: int, byte_col: int) -> int:
        return len(lines[row - 1].encode("utf-8")[:byte_col].decode("utf-8", "replace"))

    blank: set[int] = set()
    strings: list[ast.expr] = []

    def visit(node: ast.AST, fixtures: bool) -> None:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            fixtures = fixtures or bool(_SELFTEST_FUNCTION.search(node.name))
        if isinstance(node, ast.Expr) and isinstance(node.value, (ast.Constant, ast.JoinedStr)):
            blank.add(id(node.value))
        if isinstance(node, ast.JoinedStr) or (isinstance(node, ast.Constant)
                                               and isinstance(node.value, str)):
            if fixtures:
                blank.add(id(node))
            strings.append(node)
            return
        for child in ast.iter_child_nodes(node):
            visit(child, fixtures)

    visit(tree, False)
    blank.update(id(entry) for table in _compared_tables(tree) for entry in table.elts)
    # (row, start col, end row, end col, replacement), in characters
    edits: list[tuple[int, int, int, int, str]] = []
    for node in strings:
        if isinstance(node, ast.JoinedStr):
            value = "".join(part.value if isinstance(part, ast.Constant) else "{}"
                            for part in node.values)
        else:
            value = node.value
        if id(node) in blank:
            text = '""'
        elif not value.split() or len(value.split()) == 1:
            continue
        else:
            text = '"' + "\n".join(command_segments(value)) + '"'
        edits.append((node.lineno, char_col(node.lineno, node.col_offset),
                      node.end_lineno, char_col(node.end_lineno, node.end_col_offset), text))
    for tok in comments:
        (row, col), (end_row, end_col) = tok.start, tok.end
        edits.append((row, col, end_row, end_col, ""))
    out = list(lines)
    for row, col, end_row, end_col, text in sorted(edits, reverse=True):
        head = out[row - 1][:col]
        tail = out[end_row - 1][end_col:]
        out[row - 1:end_row] = [head + text + tail]
    return "".join(out)


def run_text(name: str, source: str) -> str:
    """What the followed file `name`, whose source is `source`, runs, as text."""
    return python_run_text(source) if name.endswith(".py") else code_only(source)


def followed_scripts(name: str, source: str) -> list[str]:
    """The scripts the followed file `name` runs."""
    return SCRIPT_PATH.findall(run_text(name, source))

@functools.lru_cache(maxsize=None)
def script_run(rel: str) -> tuple[str, tuple[str, ...]] | None:
    """What `scripts/<rel>` runs, as text, and the scripts that text names; None for no file.
    Kept for the process: nearly every job of every workflow reaches the same scripts."""
    path = ROOT / "scripts" / rel
    if not path.is_file():
        return None
    body = run_text(rel, path.read_text())
    return body, tuple(SCRIPT_PATH.findall(body))


@functools.lru_cache(maxsize=None)
def with_helpers(fn: str) -> str:
    """A layer's body plus every `run-ci.sh` helper it calls, transitively.

    R2585 — C1bz lists every member through `_c1bz_crate_list` ->
    `_c1bz_members`, and a reader that stops at the layer function sees
    neither. Following calls is over-inclusive, which is the direction this
    census may err in: it can only keep a package, never drop one.
    """
    _, starts = _runci_functions()
    seen: set[str] = set()
    pending = [fn]
    bodies = []
    while pending:
        name = pending.pop()
        if not name or name in seen:
            continue
        seen.add(name)
        body = code_only(layer_body(name))
        bodies.append(body)
        pending.extend(
            called for called in re.findall(r"\b(_[a-z0-9_]+)\b", body)
            if called in starts
        )
    return "\n".join(bodies)


def job_yml_lines(path: Path | None = None) -> dict[str, list[str]]:
    """job id -> the lines of its block in `path`, from its `  <id>:` line on; with no
    `path`, of every lane workflow (an id two of them share collects both blocks)."""
    raw: dict[str, list[str]] = {}
    for one in ([path] if path is not None else LANE_WORKFLOWS):
        job = None
        for line in one.read_text().splitlines():
            m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
            if m:
                job = m.group(1)
            if job:
                raw.setdefault(job, []).append(line)
    return raw


def job_reachable_text(path: Path | None = None) -> dict[str, str]:
    """job id -> everything that job runs, followed one level deep.

    `path` defaults to the lane workflows, which are what the arms above are about. The
    shortfall arm passes every workflow in turn, because a requirement can go
    unmet in any of them and `release.yml` was the one it was unmet in.

    A job's own `run:` blocks are not the whole of what it runs: `--layer N`
    reaches a `run-ci.sh` function, and `bash scripts/<x>.sh` reaches a script
    that may shell out again. The first version of this scan read ONLY the
    `--layer` steps, and its first red claimed `interop`, `cross-mcu` and
    `capi-c-arms` had no use for cmake — three jobs that build zenoh-pico,
    mbedtls and zenoh-c through `cmake -S` in exactly the scripts it was not
    reading. A gate's first finding is a claim to adjudicate, not a verdict to
    obey (open-debt item 271's shape), and this comment is what that cost.
    """
    raw = job_yml_lines(path)
    dispatch = layer_dispatch()

    def resolved_members(segment: str, rel: str | None) -> str:
        """The member names a segment reaches at run time, as text."""
        if rel is not None and OFFERS_LIST_MEMBERS.search(segment):
            return "\n".join(listed_members(rel))
        if METADATA_LISTING.search(segment) and PACKAGES_READ.search(segment):
            return "\n".join(workspace_members())
        return ""

    out: dict[str, str] = {}
    for j, lines in raw.items():
        text = code_only("\n".join(lines))
        parts = [text]
        # Local composite actions are executable workflow steps too. Follow
        # their scripts exactly as direct run: blocks, including Python drivers.
        actions = re.findall(r"uses:\s*\./([A-Za-z0-9_./-]+)", text)
        seen_actions = set()
        while actions:
            action = actions.pop()
            if action in seen_actions:
                continue
            seen_actions.add(action)
            folder = ROOT / action
            manifest = next((folder / name for name in ("action.yml", "action.yaml")
                             if (folder / name).is_file()), None)
            if manifest is None:
                raise RuntimeError(f"local action {action} has no manifest")
            body = code_only(manifest.read_text())
            parts.append(body)
            actions.extend(re.findall(r"uses:\s*\./([A-Za-z0-9_./-]+)", body))
        for name in re.findall(r"--layer ([A-Za-z0-9]+)", text):
            body = with_helpers(dispatch.get(name, ""))
            parts.append(body)
            parts.append(resolved_members(body, None))
        # `run-ci.sh` is followed PER LAYER above and must not be pulled in
        # whole here. It was, in this scan's second version, and the effect was
        # a check that could not say no: every job runs some `--layer` step, so
        # every job swallowed a file that contains `--workspace`, and the
        # derived arm accepted all thirteen while printing nothing. A gate that
        # answers yes to everything reads exactly like a gate that is happy.
        seen = {"run-ci.sh"}
        # R2585 — from the LAYER BODIES too, not only the job's own `run:`
        # lines. Layer C1cf's whole body is one `bash scripts/lib/…` call, and
        # reading scripts from the job text alone never opened it.
        pending = SCRIPT_PATH.findall("\n".join(parts))
        while pending:
            rel = pending.pop()
            if rel in seen:
                continue
            seen.add(rel)
            ran = script_run(rel)
            if ran is None:
                continue
            body, named = ran
            parts.append(body)
            parts.append(resolved_members(body, rel))
            pending.extend(named)
        out[j] = "\n".join(parts)
    return out


def jobs_needing_cmake() -> dict[str, str]:
    """Job id -> the EVIDENCE that its reachable text builds a CMAKE_CRATES
    member or runs cmake.

    A layer reaches the crate by running a `--workspace` cargo command (which
    builds every member, the crate included) or by naming it. A script reaches
    cmake by calling it. The scan is deliberately OVER-inclusive: a job it does
    not name is a job with no mention anywhere in anything it runs, which is
    the only direction a removal may be argued from.

    R2585 — the evidence is RETURNED and printed, not only the verdict. Before
    that round this returned a set, so a job satisfied by the wrong string was
    indistinguishable from one satisfied by the right one. `defaults-off` and
    `validate-codegen` were both satisfied by a heredoc string for as long as it
    existed, and nothing printed would have shown it.
    """
    needing: dict[str, str] = {}
    for j, text in job_reachable_text().items():
        evidence = []
        # R2585 — `--workspace` as a FLAG, not a prefix. A substring test also
        # matched `--workspace-root "$ROOT/vendor/sce"` in `verify-codegen.sh`,
        # which names another project's root and builds no member here.
        if WORKSPACE_FLAG.search(text):
            evidence.append("--workspace")
        evidence.extend(f"names {c}" for c in CMAKE_CRATES if c in text)
        if CMAKE_INVOCATION.search(text):
            evidence.append("invokes cmake")
        if evidence:
            needing[j] = ", ".join(evidence)
    return needing


# ─── The SHORTFALL arm (R2104, open-debt item 522) ──────────────────────────
#
# What the build DEMANDS of the machine, against what the workflow installs.

# `pkg_config::Config::…probe("mod")` / `probe_library("mod")`, the two spellings
# the pkg-config crate offers. Matched in a build script's own source, so the
# answer comes from the crate that will do the probing rather than from anyone's
# recollection of which crates need libraries.
PKG_CONFIG_PROBE = re.compile(r"""\.probe(?:_library)?\(\s*["']([^"']+)["']""")

# pkg-config module -> the Debian package that ships its `.pc`.
#
# The ONE hand-written thing in this arm, and it is verified rather than
# believed: `_module_owner` resolves each row through pkg-config and dpkg
# wherever both are present. A probed module with no row here is a FAIL that
# names it; a row here that nothing probes is a FAIL too, because a mapping
# that outlives its consumer is the shape open-debt item 47 is about.
MODULE_APT: dict[str, str] = {
    "libxml-2.0": "libxml2-dev",
}

# The probe's own tool. A `.probe()` shells out to `pkg-config`, so a job that
# reaches a probing crate needs the binary as much as it needs the `.pc` file,
# and it was riding on the runner image on ten of the thirteen jobs.
#
# NOT resolved through dpkg the way MODULE_APT rows are, and the reason is a
# measurement: on this workstation `/usr/bin/pkg-config` is a symlink into
# `pkgconf-bin`, so dpkg answers `pkgconf-bin` — a package name that is correct
# here and wrong as an apt argument on the images this workflow runs. The
# installable name is stable across those releases; the provider is not.
PKG_CONFIG_TOOL = "pkg-config"


#
# R3009 -- EVERY workspace this repository builds, not only `crates`. The
# generator `sce-build` is a package of SCE's workspace (it links libxml2, and
# keeping it out of `crates` is what lets a plain build of the wz stack need no
# libxml2), so a derivation that read `Cargo.toml`
# alone saw the SCE pin remove the one probing crate from its graph and then
# saw nothing at all. `cargo_workspaces` is where the list is written.
GRAPHS = cargo_workspaces.MANIFESTS


def _metadata(graph: str = "crates") -> dict:
    """The resolved build graph of one workspace, at `--all-features`.

    All features because the question is what any lane may demand, and a lane
    that turns a feature on must not be the first thing to discover the library
    is missing.
    """
    return cargo_workspaces.metadata(graph)


@functools.lru_cache(maxsize=None)
def probed_by_graph() -> dict[str, dict[str, set[str]]]:
    """workspace -> pkg-config module -> the crates whose build scripts ask for it.

    R2801 — only crates a build ACTIVATES. `cargo metadata`'s package list and
    resolve graph also carry an optional dependency that a weak `dep?/feat`
    merely mentions, and whose build script therefore never runs;
    `cargo_activation` is where that rule lives and why.
    """
    out: dict[str, dict[str, set[str]]] = {}
    for graph in GRAPHS:
        meta = _metadata(graph)
        active = cargo_activation.activated_packages(meta)
        modules: dict[str, set[str]] = {}
        for pkg in meta["packages"]:
            if pkg["id"] not in active:
                continue
            for target in pkg["targets"]:
                if "custom-build" not in target["kind"]:
                    continue
                src = Path(target["src_path"])
                if not src.is_file():
                    # An unreadable build script is a hole in the population,
                    # and a population with a hole must not report a clean
                    # shortfall.
                    raise RuntimeError(
                        f"build script for `{pkg['name']}` is not on disk "
                        f"({src}); run `cargo fetch` so the graph can be read"
                    )
                for mod in PKG_CONFIG_PROBE.findall(src.read_text(errors="replace")):
                    modules.setdefault(mod, set()).add(pkg["name"])
        out[graph] = modules
    return out


def probed_modules() -> dict[str, set[str]]:
    """pkg-config module -> the crates whose build scripts ask for it, in any
    workspace this repository builds."""
    merged: dict[str, set[str]] = {}
    for modules in probed_by_graph().values():
        for mod, crates in modules.items():
            merged.setdefault(mod, set()).update(crates)
    return merged


def members_reaching(crates: set[str], graph: str = "crates") -> set[str]:
    """Workspace members of `graph` whose dependency closure contains any of
    `crates`.

    Walked backwards over cargo's own `resolve` graph — every dependency kind,
    dev included, for the reason the `cmake` arm records: `-e normal,build`
    answers "no dependents" for a crate a test target pulls in, and acting on
    that answer is how a needed package gets dropped.
    """
    meta = _metadata(graph)
    by_id = {p["id"]: p for p in meta["packages"]}
    rev: dict[str, set[str]] = {}
    # R2801 — over ACTIVE edges only, for the reason `probed_modules` gives.
    for parent, deps in cargo_activation.activated_edges(meta).items():
        for dep in deps:
            rev.setdefault(dep, set()).add(parent)

    seen = {i for i in by_id if by_id[i]["name"] in crates}
    stack = list(seen)
    while stack:
        for parent in rev.get(stack.pop(), ()):
            if parent not in seen:
                seen.add(parent)
                stack.append(parent)
    return {by_id[i]["name"] for i in meta["workspace_members"] if i in seen}


# Every apt install this tree writes, in either spelling. `apt-install.sh` is
# the one `ci.yml` uses and the one the arms above are about; `release.yml`
# calls `apt-get install` directly. The shortfall arm has to know both, because
# a hole in the workflow nobody remembers is exactly where this class lives —
# `release.yml` was carrying the same missing `libxml2-dev` when item 522 was
# filed, and it is not reached by anything scoped to `apt-install.sh`.
APT_INSTALL = re.compile(r"apt-install\.sh|apt-get\s+install")

WORKFLOWS = ROOT / ".github/workflows"


def linux_jobs(path: Path) -> set[str]:
    """Job ids in `path` whose `runs-on` names ubuntu — the ones apt applies to.

    Bounded to the `jobs:` block: the `on:` triggers (`push`, `pull_request`,
    `workflow_dispatch`) sit at the same indentation and match the same job-id
    pattern the rest of this file uses. They have no `runs-on`, so they fall out
    here — but only because this asks for one.

    A job on a non-ubuntu runner is OUT OF SUBJECT, not exempt: `portability`
    builds the same crates on macOS and Windows, with no package manager step
    this gate could read. Its libxml2 install (vcpkg, on Windows) was the one
    such step and R3009 removed it; the derivation here is what licensed that.
    """
    out: set[str] = set()
    job = None
    in_jobs = False
    for line in path.read_text().splitlines():
        if re.match(r"^jobs:\s*$", line):
            in_jobs = True
            continue
        if not in_jobs:
            continue
        m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
        if m:
            job = m.group(1)
        elif job and re.match(r"^    runs-on:.*ubuntu", line):
            out.add(job)
    return out


def apt_sites(path: Path) -> dict[str, set[str]]:
    """job id -> the packages its apt steps install, in either spelling."""
    lines = path.read_text().splitlines()
    job = None
    out: dict[str, set[str]] = {}
    for i, line in enumerate(lines):
        m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
        if m:
            job = m.group(1)
        if line.strip().startswith("#") or not APT_INSTALL.search(line):
            continue
        if job is None:
            continue
        text = APT_INSTALL.split(line, 1)[1]
        j = i
        while lines[j].rstrip().endswith("\\"):
            j += 1
            text += " " + lines[j]
        pkgs = site_packages(text, job, f"{path.name}:{i + 1}")
        out.setdefault(job, set()).update(pkgs)
    return out


def _module_owner(module: str) -> str | None:
    """The Debian package providing `module`'s `.pc`, or None if not resolvable.

    None means "this machine cannot answer" — pkg-config or dpkg absent, or the
    library simply not installed — which is a fact about the machine and not a
    verdict about the row. The caller says so rather than turning it into one.
    """
    if shutil.which("pkg-config") is None or shutil.which("dpkg") is None:
        return None
    where = subprocess.run(
        ["pkg-config", "--variable=pcfiledir", module],
        capture_output=True, text=True, check=False,
    )
    if where.returncode != 0 or not where.stdout.strip():
        return None
    owner = subprocess.run(
        ["dpkg", "-S", f"{where.stdout.strip()}/{module}.pc"],
        capture_output=True, text=True, check=False,
    )
    if owner.returncode != 0 or ":" not in owner.stdout:
        return None
    # `libxml2-dev:amd64: /usr/lib/.../libxml-2.0.pc` -> `libxml2-dev`
    return owner.stdout.split(":", 1)[0].strip()


# ─── The DOCUMENTED-PREREQ arm (R2105, open-debt item 526) ──────────────────
#
# The two arms above keep CI honest with itself. Neither says anything to a
# person building this tree by hand, and item 526 is what that costs: a
# downstream consumer met "The system library `libxml-2.0` required by crate
# `libxml` was not found" -- an error naming a CRATE, not a package -- with no
# document anywhere in the tree telling them what to install. Measured before
# the fix: README.md, README.ko.md and THIRD_PARTY.md carried ZERO mentions of
# `libxml2-dev`, `libclang-dev`, `pkg-config` or `clang`.
#
# THE LIST IS DERIVED, WHICH IS THE ONLY REASON WRITING IT DOWN IS SAFE. A
# hand-maintained prerequisites section is a second source of truth that starts
# rotting the day it is written (open-debt item 47). The set here is computed:
# the packages that EVERY job installs. That is a meaningful population rather
# than a convenient one -- a package on all thirteen jobs is one no lane can
# avoid, so it is exactly what a build of any part of this workspace needs,
# while `cmake` (9 jobs) or `perl` (10) belong to the lanes that name them.
#
# The downstream report suggested three packages. The derivation says FOUR:
# `clang` is on every job and was missing from that list. Copying the report
# would have inherited its hole, which is the whole argument for deriving.
DOC_BLOCK = re.compile(
    r"<!-- BUILD-PREREQS-BEGIN -->(.*?)<!-- BUILD-PREREQS-END -->",
    re.DOTALL,
)

# Package names come from the INSTALL LINE inside the block and from nothing
# else. The first version tokenised the whole block after stripping backticks,
# and the fence ` ```sh ` then arrived as a package called `sh` -- on both
# READMEs at once, which is what a parser reading decoration rather than
# content looks like. `APT_INSTALL` is the same matcher the arms above use on
# the workflows, so the doc and the workflow are read by one rule.
_NOT_A_PACKAGE = {"sudo", "apt-get", "apt", "install"}


def documented_prereqs() -> dict[str, set[str]]:
    """README path -> the packages its BUILD-PREREQS block names.

    Every `README*.md` at the repository root, found by glob rather than
    listed: this tree carries an English and a Korean README, and a list here
    would be one more place for them to diverge -- which is the class this arm
    exists to close, one level up.
    """
    out: dict[str, set[str]] = {}
    for path in sorted(ROOT.glob("README*.md")):
        m = DOC_BLOCK.search(path.read_text(encoding="utf-8"))
        if m is None:
            out[path.name] = set()
            continue
        pkgs: set[str] = set()
        for line in m.group(1).splitlines():
            if not APT_INSTALL.search(line):
                continue
            pkgs.update(
                w for w in APT_INSTALL.split(line, 1)[1].split()
                if w and not w.startswith("-") and w not in _NOT_A_PACKAGE
            )
        out[path.name] = pkgs
    return out


def universal_packages(sites: dict[str, set[str]]) -> set[str]:
    """Packages every job installs -- what a build of any part of this needs.

    A BINDGEN_FREE job is left out of the intersection (open-debt item 861): it
    was measured to compile nothing that reaches bindgen, so what it does not
    install says nothing about what a build of this workspace needs, and counting
    it would have told the README to stop naming `libclang-dev` and `clang`,
    which a hand build of any wz crate above a consumer does need.
    """
    builders = [pkgs for job, pkgs in sites.items() if job not in BINDGEN_FREE]
    if not builders:
        return set()
    return set.intersection(*builders)


def undocumented(sites: dict[str, set[str]]) -> list[str]:
    """Findings where a README's prerequisite block and the CI truth disagree."""
    want = universal_packages(sites)
    if not want:
        # Every job installing nothing in common is possible in principle and
        # false today; either way an empty expectation would make this arm
        # agree with any README at all.
        return [
            "no package is installed by EVERY job, so the documented-prereq "
            "arm has nothing to hold a README to and just asserted nothing"
        ]

    docs = documented_prereqs()
    if not docs:
        return [f"no README*.md at {ROOT} -- this arm has no subject"]

    findings: list[str] = []
    for name, got in sorted(docs.items()):
        if not got:
            findings.append(
                f"{name} carries no <!-- BUILD-PREREQS-BEGIN --> block. A "
                f"person building this tree by hand has nowhere to learn that "
                f"it needs {' '.join(sorted(want))}; the error they get names "
                f"a crate, not a package."
            )
            continue
        for pkg in sorted(want - got):
            findings.append(
                f"{name}'s prerequisite block does not name `{pkg}`, which "
                f"every CI job installs. A reader following that block builds "
                f"a tree the CI would not."
            )
        for pkg in sorted(got - want):
            findings.append(
                f"{name}'s prerequisite block names `{pkg}`, which is NOT "
                f"installed by every job -- it belongs to the lanes that need "
                f"it, not to the baseline. Drop it, or move the claim."
            )
    return findings


# The libraries the EXCESS arm derives instead of believing: what a probed
# module resolves to. The probe's TOOL is deliberately not here. The SHORTFALL
# arm demands it wherever a probe runs, but its absence from a job is not
# derivable as excess: `install-mbedtls.sh` and `build-zenoh-pico-cli.sh` read
# `.pc` files by hand, and pico's own CMake arm resolves Mbed TLS through
# pkg-config from inside a cmake run, which no text this census reads shows. R311y865
# measured the tool at about a second per job and kept it for that reason, and
# that decision stands; it is adjudicated as prose in the table above.
DERIVED_NATIVE: frozenset[str] = frozenset(MODULE_APT.values())


# How a job reaches a workspace that is not `crates`: by cargo-building it by
# manifest path, or through the one script that builds it. A bare mention is NOT
# reach -- the gates this census runs quote `xtask` in their own docstrings, so a
# substring test made the job that hosts them look like it ran the codegen driver, which is a false "needed" and
# would have hidden the excess it exists to find. The `crates` workspace keeps
# the member-name test below because `--workspace` and `-p <member>` have no
# single invocation shape.
GRAPH_INVOCATION: dict[str, re.Pattern[str]] = {
    "xtask": re.compile(
        r"cargo\s+(?:run|build|test|check|clippy)\b[^\n]*"
        r"--manifest-path\s+xtask/Cargo\.toml"
    ),
    # Only `scripts/build-sce.sh` builds a package of SCE's workspace, and
    # `sce_codegen_ensure` and `sce_codegen_take` are the doors that run it. A CALL begins its line: the
    # library that defines the doors is sourced by lanes that never ask for the
    # generator, and its definitions, its own call of the script and one door's
    # call of the other, whose label is a variable, do not.
    "sce": re.compile(
        r"^\s*(?:(?:-\s+)?run:\s*)?"
        r"(?:sce_codegen_(?:ensure\s+\"[A-Za-z]|take\s+[a-z])|bash\s+scripts/build-sce\.sh\b)", re.M),
}


def _builds_member(text: str, graph: str, members: set[str]) -> bool:
    """Whether what a job runs builds one of `members` of `graph`.

    `--workspace` names every member of the `crates` workspace and says nothing
    about `xtask`, which is a workspace of its own: a job reaches that one by
    running it (`GRAPH_INVOCATION`).
    """
    invocation = GRAPH_INVOCATION.get(graph)
    if invocation is not None:
        return invocation.search(text) is not None
    if WORKSPACE_FLAG.search(text):
        return True
    return any(m in text for m in members)


@functools.lru_cache(maxsize=None)
def native_need() -> dict[tuple[str, str], dict[str, str]]:
    """(workflow, job) -> {package -> the evidence that the job needs it}.

    Covers every ubuntu job of every workflow, a job that needs nothing here
    included (an empty map), because the EXCESS arm has to be able to say that a
    job needs none of them. Derived from the resolved graphs and from what the
    job runs, never from a list of jobs.
    """
    probes = [
        (graph, module, crates, pkg, members_reaching(crates, graph))
        for graph, modules in sorted(probed_by_graph().items())
        for module, crates in sorted(modules.items())
        if (pkg := MODULE_APT.get(module)) is not None
    ]
    workflows = sorted(WORKFLOWS.glob("*.yml"))
    need: dict[tuple[str, str], dict[str, str]] = {}
    for wf in workflows:
        reach = job_reachable_text(wf)
        for job in sorted(linux_jobs(wf)):
            text = reach.get(job, "")
            row: dict[str, str] = {}
            for graph, module, crates, pkg, members in probes:
                if _builds_member(text, graph, members):
                    why = f"builds a member of `{graph}` reaching {'/'.join(sorted(crates))}"
                    row.setdefault(pkg, why)
                    row.setdefault(PKG_CONFIG_TOOL, f"the tool the `{module}` probe runs ({why})")
            need[(wf.name, job)] = row
    return need


def shortfall() -> list[str]:
    """Every (workflow, job, package) the build demands and no apt step installs."""
    probed = probed_modules()
    if not probed:
        # `cargo metadata` resolved, every build script was read, and not one of
        # them probes for anything. That is possible in principle and false
        # today; either way an empty population must not print a clean line.
        return [
            "SHORTFALL population is EMPTY: no build script in any resolved "
            f"graph ({', '.join(sorted(GRAPHS))}) probes pkg-config. Either the "
            "probe pattern has drifted from what the pkg-config crate offers, or "
            "this arm just asserted nothing."
        ]

    findings: list[str] = []
    for module in sorted(MODULE_APT.keys() - probed.keys()):
        findings.append(
            f"MODULE_APT maps `{module}`, which no build script in the resolved "
            f"graph probes for. A mapping that outlives its consumer is open-debt "
            f"item 47's shape — delete the row."
        )

    workflows = sorted(WORKFLOWS.glob("*.yml"))
    if not workflows:
        return [f"no workflow file under {WORKFLOWS} — the shortfall arm has no subject"]

    for module, crates in sorted(probed.items()):
        pkg = MODULE_APT.get(module)
        if pkg is None:
            findings.append(
                f"crate(s) {', '.join(sorted(crates))} probe pkg-config for "
                f"`{module}` and MODULE_APT does not say which Debian package "
                f"provides it. Add the row; a build that asks for a library no "
                f"workflow installs runs only where the runner image happens to "
                f"carry it."
            )
            continue

        owner = _module_owner(module)
        if owner is not None and owner != pkg:
            findings.append(
                f"MODULE_APT says `{module}` comes from `{pkg}`, but dpkg on this "
                f"machine says `{owner}` owns its .pc file. Fix the row."
            )

    for (wf_name, job), row in sorted(native_need().items()):
        installed = apt_sites(WORKFLOWS / wf_name).get(job, set())
        for want, why in sorted(row.items()):
            if want in installed:
                continue
            findings.append(
                f"{wf_name} job `{job}` needs `{want}` ({why}) and never "
                f"installs it. It passes today only because the runner image "
                f"happens to carry it; nothing declares that, and nothing would "
                f"notice its removal. Add `{want}` to that job's apt install line."
            )
    return findings


def excess() -> list[str]:
    """Every (workflow, job, library) an apt step installs that nothing the job
    runs needs -- the other direction of `shortfall`, over the same derivation.

    R3009. The SCE pin took `libxml` out of the `crates` workspace, and with it
    the reason most jobs carried `libxml2-dev`. A package that stays on a job
    after its consumer left is a download nobody can justify and a reason that
    is no longer true, which is the class the ADJUDICATED table above exists to
    close for the packages it adjudicates by hand.
    """
    findings: list[str] = []
    for (wf_name, job), row in sorted(native_need().items()):
        installed = apt_sites(WORKFLOWS / wf_name).get(job, set())
        for pkg in sorted((installed & DERIVED_NATIVE) - row.keys()):
            findings.append(
                f"{wf_name} job `{job}` installs `{pkg}`, but nothing it runs "
                f"builds a crate whose build script probes for it. Drop "
                f"`{pkg}` from that job's apt install line."
            )
    return findings


# ─── The BINDGEN-FREE arm (open-debt item 861) ──────────────────────────────
#
# `libclang-dev` and `clang` serve bindgen, and three crates in the `crates`
# workspace run it (`librocksdb-sys`, `lwip-sys`, `zenoh-pico-sys`), which puts
# the `wz` facade, `wz-runtime-tokio` and `wz-integration-tests` among its
# members above a consumer, besides `libxml` in the
# generator's part of SCE's workspace. So the item's premise, "only two jobs
# consume bindgen", did not survive measuring: nearly every job builds a member
# that reaches one, and the packages stayed on 19 of 20 jobs because they are
# needed there.
#
# WHY THIS ARM DOES NOT DERIVE THE OTHER DIRECTION. A job's need for bindgen is a
# question about what its lanes COMPILE, and the text this census reads cannot
# answer it soundly in either direction. Over-reading: the gates that
# `validate-codegen` runs quote `cargo test -p <member>` and every member name in
# their own selftest strings, so a substring test credits that job with a build it
# never does. Under-reading: `verdict-legs` names no crate at all -- its
# `cargo test -p` set is decided at run time from the verdict bindings
# (`wz-analyze`, `wz-capture`, `wz-replay`), and `wz-replay` reaches a consumer, so
# a text derivation would have dropped a package that job needs. The `xtask` arm
# above avoids the first by matching an INVOCATION; there is no single invocation
# shape for the `crates` workspace.
#
# WHAT IT DOES INSTEAD. One job is shown to compile nothing by a MEASUREMENT --
# its layers run under a `cargo` that records every call and refuses the
# compiling verbs (`--measure-bindgen-free`) -- and the measurement is pinned by
# what can be checked statically: the SET of layers it runs (a lane added to the
# job re-opens the question by name, not by count), no compiling `cargo` line in
# the job's own steps, in those layers' shell bodies or in the shell scripts they
# call, and no `build-sce.sh` reach. What the static half cannot see is
# a PYTHON gate that spawns a compile; that is the limit, and the measure mode is
# what a reader re-runs when a layer's gates change.
#
# THE RUNNER IMAGE CARRIES libclang ALREADY (`/usr/lib/llvm-{13,14,15}/lib`,
# measured by the `routing-adminspace` probe step), so a wrong row here would not
# turn a job red; it would only leave an undeclared inheritance. That is why the
# row has to be MEASURED and cannot be left to the first red to correct it.
BINDGEN_PACKAGES = frozenset({"libclang-dev", "clang"})

# A `cargo` command that COMPILES, as opposed to one that reads (`metadata`,
# `tree`, `fmt`, `fetch`). `b`/`t`/`r`/`c` are cargo's own short aliases.
COMPILE_VERB = re.compile(
    r"(?:^|[\s;&|(`$])cargo\s+(?:\+\S+\s+)?"
    r"(?:build|test|run|check|clippy|doc|bench|rustc|install|b|t|r|c)\b"
)

# What reaches a bindgen consumer without naming a crate.
SCE_REACH = re.compile(r"build-sce\.sh|sce_codegen_(?:ensure|take)")


class BindgenFree(NamedTuple):
    """A job shown to compile nothing that reaches bindgen."""

    layers: frozenset[str]          # every `--layer` the job runs, pinned as a SET
    exempt: dict[str, str]          # script -> why compiling there reaches no consumer
    measured: str                   # what the recording run saw


BINDGEN_FREE: dict[str, BindgenFree] = {
    "validate-codegen": BindgenFree(
        layers=frozenset({
            # R4290: C0 left this job; its one run is armed in gate-provenance.
            # Layer 0 left it for nightly.yml's preflight-lints.
            "A", "A2", "A3", "A4", "A5",
            "C0s", "C0i", "C0b", "C0g", "C0d", "C0e", "C0f", "U",
        }),
        exempt={
            "install-mnemosyne-cli.sh": (
                "`cargo install` of the pinned mnemosyne CLI. Its dependency "
                "tree is the 56 crates the hosted job log lists (tree-sitter, "
                "serde, regex, the mnemosyne crates and their build helpers): "
                "no `bindgen` and no `clang-sys`, and nothing of this workspace."
            ),
            "wz-verify.sh": (
                "`cargo build` of the static gates' own workspace, tools/wz-verify "
                "(wz-verify and wz-corpus over regex, serde_json, toml and their "
                "dependencies, 59 crates by `cargo tree -e normal,build` on "
                "2026-12-07): no `bindgen`, no `clang-sys`, no `cc`, and nothing "
                "of crates/. Layer C0i reaches it through append-round.sh, whose "
                "prose precondition runs the citation gate on a prose file."
            ),
        },
        measured=(
            "2026-10-22, fifteen layers under the recording cargo with the "
            "job's own REQUIRE variables: every layer passed and the only cargo "
            "calls were `fmt` (0), `metadata` (A3, A5, C0) and `tree` (A4, C0, "
            "C0s)."
        ),
    ),
}


def _shell_scripts_from(text: str) -> list[str]:
    """`scripts/<x>.sh` paths named in `text`, relative to `scripts/`."""
    return re.findall(r"scripts/([A-Za-z0-9_./-]+\.sh)", text)


def bindgen_free_findings(
    rows: dict[str, BindgenFree],
    ci_lines: dict[str, list[str]],
    installed: dict[str, set[str]],
    layer_shell: Callable[[str], str],
    script_text: Callable[[str], str | None],
) -> list[str]:
    """Findings against the BINDGEN_FREE rows.

    Every input is passed in, so the selftest drives the same code over fixtures
    that the live run drives over the tree.
    """
    findings: list[str] = []
    for job, row in sorted(rows.items()):
        if job not in ci_lines:
            findings.append(
                f"BINDGEN_FREE names job `{job}`, which no lane workflow has. "
                f"A measurement that outlives its job is open-debt item 47's shape "
                f"-- delete the row."
            )
            continue
        for pkg in sorted(installed.get(job, set()) & BINDGEN_PACKAGES):
            findings.append(
                f"job `{job}` is declared BINDGEN_FREE but installs `{pkg}`. "
                f"Drop the package, or delete the row if the job now compiles "
                f"something that reaches bindgen."
            )
        job_text = code_only("\n".join(ci_lines[job]))
        ran = set(re.findall(r"--layer ([A-Za-z0-9]+)", job_text))
        for layer in sorted(ran - row.layers):
            findings.append(
                f"job `{job}` runs layer `{layer}`, which the BINDGEN_FREE "
                f"measurement does not cover. Re-measure with `python3 "
                f"scripts/lib/apt_package_census.py --measure-bindgen-free {job}` "
                f"and add the layer to the row, or restore `libclang-dev clang`."
            )
        for layer in sorted(row.layers - ran):
            findings.append(
                f"BINDGEN_FREE pins layer `{layer}` for job `{job}`, which no "
                f"longer runs it. Remove it from the row so the pin is the set "
                f"the job really runs."
            )
        surfaces: list[tuple[str, str]] = [(f"job `{job}` steps", job_text)]
        for layer in sorted(ran & row.layers):
            surfaces.append((f"layer `{layer}`", layer_shell(layer)))
        # `run-ci.sh` is read per LAYER above, never whole: it holds every layer's
        # body, so reading it as a script would charge this job with all of them.
        seen: set[str] = {"run-ci.sh"}
        pending = [
            (origin, s) for origin, text in surfaces for s in _shell_scripts_from(text)
        ]
        while pending:
            origin, rel = pending.pop()
            if rel in seen or rel in row.exempt:
                continue
            seen.add(rel)
            body = script_text(rel)
            if body is None:
                continue
            body = code_only(body)
            surfaces.append((f"script `{rel}` (from {origin})", body))
            pending.extend((f"script `{rel}`", s) for s in _shell_scripts_from(body))
        for origin, text in surfaces:
            for line in text.splitlines():
                if COMPILE_VERB.search(line):
                    findings.append(
                        f"{origin} of BINDGEN_FREE job `{job}` runs a compiling "
                        f"cargo command: `{line.strip()[:110]}`. The job was "
                        f"measured to compile nothing; re-measure, then drop the "
                        f"row or exempt the script with a reason."
                    )
                if SCE_REACH.search(line):
                    findings.append(
                        f"{origin} of BINDGEN_FREE job `{job}` reaches the SCE "
                        f"codegen build, whose `libxml` is a bindgen "
                        f"consumer: `{line.strip()[:110]}`."
                    )
    return findings


def _read_script(rel: str) -> str | None:
    path = ROOT / "scripts" / rel
    return path.read_text() if path.is_file() else None


def bindgen_free() -> list[str]:
    """The BINDGEN_FREE arm over the live tree."""
    return bindgen_free_findings(
        BINDGEN_FREE,
        job_yml_lines(),
        lane_sites(),
        lambda layer: with_helpers(layer_dispatch().get(layer, "")),
        _read_script,
    )


_RECORDER = """#!/usr/bin/env bash
# Records every cargo call and the script that made it (the first word of the
# calling process that ends in .sh, relative to scripts/, as BindgenFree.exempt
# names it); refuses the ones that compile unless that script is in
# WZ_RECORD_EXEMPT.
set -f
verb=""
for a in "$@"; do
    case "$a" in +*|-*) ;; *) verb="$a"; break ;; esac
done
caller=""
if [ -r "/proc/$PPID/cmdline" ]; then
    for w in $(tr '\\0' ' ' < "/proc/$PPID/cmdline"); do
        case "$w" in *.sh) caller="${w##*scripts/}"; break ;; esac
    done
fi
printf '%s\\t%s\\t%s\\t%s\\n' "${WZ_RECORD_TAG:-?}" "$verb" "$*" "$caller" >> "$WZ_RECORD_LOG"
case "$verb" in
    build|test|run|check|clippy|doc|bench|rustc|install|b|t|r|c)
        if [ -n "$caller" ]; then
            case " ${WZ_RECORD_EXEMPT:-} " in
                *" $caller "*) exec "$WZ_REAL_CARGO" "$@" ;;
            esac
        fi
        echo "cargo recorder: refused $verb" >&2
        exit 97 ;;
esac
exec "$WZ_REAL_CARGO" "$@"
"""


def recorded_compiles(calls: str, exempt: dict[str, str]) -> tuple[list[str], list[str]]:
    """(refused, exempted): the compiling calls of a recorder log, whose lines are
    the layer, the verb, the arguments and the calling script. A compile made by a
    script the row exempts is the one the exemption's reason answers for; any other
    is what the measurement refutes."""
    refused: list[str] = []
    exempted: list[str] = []
    for line in calls.splitlines():
        tag, verb, args, caller = (line.split("\t") + ["", "", ""])[:4]
        if COMPILE_VERB.search(f"cargo {verb} {args}"):
            shown = f"{tag}: cargo {verb} {args}"[:160]
            (exempted if caller and caller in exempt else refused).append(
                f"{shown} (from {caller or 'no script'})")
    return refused, exempted


def measure_bindgen_free(job: str) -> int:
    """Run `job`'s pinned layers under a recording cargo; exit 0 only when every
    layer passed and none of them asked cargo to compile.

    Slow (the C0 family is minutes) and needs the tools the job installs, which
    is why it is a mode a reader runs, not part of the census.
    """
    import os
    import tempfile

    row = BINDGEN_FREE.get(job)
    if row is None:
        print(f"  measure: `{job}` is not a BINDGEN_FREE job", file=sys.stderr)
        return 2
    real = shutil.which("cargo")
    if real is None:
        print("  measure: cargo is not on PATH", file=sys.stderr)
        return 2
    # The job's own REQUIRE-style variables, read from its steps, so an armed
    # lane is measured armed.
    env_pairs = dict(re.findall(
        r"^\s+(WZ_[A-Z0-9_]+):\s*\"?([^\"\s]+)\"?\s*$",
        "\n".join(job_yml_lines()[job]), re.M,
    ))
    verbs: dict[str, dict[str, int]] = {}
    refused: list[str] = []
    exempted: list[str] = []
    failed_layers: list[str] = []
    with tempfile.TemporaryDirectory() as tmp:
        shim = Path(tmp) / "cargo"
        shim.write_text(_RECORDER)
        shim.chmod(0o755)
        log = Path(tmp) / "calls.tsv"
        for layer in sorted(row.layers):
            env = dict(os.environ)
            env.update(env_pairs)
            env.update({
                # ci.yml's workflow-level assertion that no lane runs nothing,
                # armed here too so the measured run is the hosted one.
                "WZ_DECLINED_EXPECT": "",
                "PATH": f"{tmp}{os.pathsep}{env['PATH']}",
                "WZ_REAL_CARGO": real,
                "WZ_RECORD_LOG": str(log),
                "WZ_RECORD_TAG": layer,
                "WZ_RECORD_EXEMPT": " ".join(sorted(row.exempt)),
            })
            proc = subprocess.run(
                ["bash", str(RUN_CI), "--layer", layer],
                cwd=ROOT, env=env, capture_output=True, text=True, check=False,
            )
            if proc.returncode != 0:
                failed_layers.append(layer)
                tail = (proc.stdout + proc.stderr).strip().splitlines()[-6:]
                print(f"  measure: layer {layer} rc={proc.returncode}, last lines:\n"
                      + "\n".join(f"    {t[:200]}" for t in tail), file=sys.stderr)
        if log.is_file():
            calls = log.read_text()
            for line in calls.splitlines():
                tag, verb = (line.split("\t") + [""])[:2]
                verbs.setdefault(tag, {}).setdefault(verb, 0)
                verbs[tag][verb] += 1
            refused, exempted = recorded_compiles(calls, row.exempt)
    for layer in sorted(row.layers):
        calls = verbs.get(layer, {})
        shown = ", ".join(f"{v or '?'} x{n}" for v, n in sorted(calls.items()))
        print(f"  measure[{job}] layer {layer}: {shown or 'no cargo call'}")
    for line in exempted:
        print(f"  measure: a compile by an exempt script, which its reason answers for -- {line}")
    for line in refused:
        print(f"  measure FAIL: asked cargo to compile -- {line}", file=sys.stderr)
    for layer in failed_layers:
        print(f"  measure FAIL: layer {layer} did not pass, so it was not "
              f"measured to completion", file=sys.stderr)
    return 1 if refused or failed_layers else 0


def selftest() -> int:
    """Drive `bindgen_free_findings` and `COMPILE_VERB` over fixtures, both ways."""
    from unittest import mock

    failures: list[str] = []

    def expect(label: str, got: list[str], needle: str | None) -> None:
        if needle is None:
            if got:
                failures.append(f"{label}: wanted no finding, got {got}")
        elif not any(needle in g for g in got):
            failures.append(f"{label}: wanted a finding containing {needle!r}, got {got}")

    for line in ("cargo test -p x", "  (cd crates && cargo build -p d)",
                 "x=$(cargo run --bin y)", "cargo +nightly clippy --all", "cargo t"):
        if not COMPILE_VERB.search(line):
            failures.append(f"COMPILE_VERB missed {line!r}")
    for line in ("cargo metadata --no-deps", "cargo tree -e normal", "cargo fmt --check",
                 "cargo fetch", "mycargo test"):
        if COMPILE_VERB.search(line):
            failures.append(f"COMPILE_VERB took {line!r} for a compile")
    for line in ('cmake -S src -B build', 'run("cmake", "--build", d)',
                 'run_quiet(["cmake", "-S", str(src)])', '[ "cmake", "--build", b ]'):
        if not CMAKE_INVOCATION.search(line):
            failures.append(f"CMAKE_INVOCATION missed {line!r}")
    for line in ("apt-install.sh cmake clang", '["cmake", "ninja-build"]', "# cmake is needed"):
        if CMAKE_INVOCATION.search(line):
            failures.append(f"CMAKE_INVOCATION took {line!r} for an invocation")

    row = {"j": BindgenFree(frozenset({"A"}), {"ok.sh": "no consumer"}, "fixture")}
    steps = {"j": ["  j:", "    steps:", "      - run: bash scripts/run-ci.sh --layer A"]}
    scripts = {"s.sh": "cargo test -p wz\n", "ok.sh": "cargo install foo\n",
               "clean.sh": "cargo metadata\n"}

    def run(ci=steps, installed=None, layer_text="", rows=row) -> list[str]:
        return bindgen_free_findings(
            rows, ci, installed if installed is not None else {"j": {"pkg-config"}},
            lambda _l: layer_text, scripts.get,
        )

    expect("clean job", run(), None)
    expect("installs the package", run(installed={"j": {"clang"}}), "installs `clang`")
    expect("a layer the measurement does not cover",
           run(ci={"j": steps["j"] + ["      - run: bash scripts/run-ci.sh --layer B"]}),
           "does not cover")
    expect("a pinned layer the job dropped",
           run(ci={"j": ["  j:", "    steps: []"]}), "no longer runs it")
    expect("a compiling cargo line in a layer body",
           run(layer_text="    cargo test -p wz --quiet\n"), "compiling cargo command")
    expect("a read-only cargo line in a layer body",
           run(layer_text="    cargo metadata --no-deps\n"), None)
    expect("a compiling script reached from a layer",
           run(layer_text="    bash scripts/s.sh\n"), "script `s.sh`")
    expect("an exempt script is not read",
           run(layer_text="    bash scripts/ok.sh\n"), None)
    expect("a clean script is fine",
           run(layer_text="    bash scripts/clean.sh\n"), None)
    expect("the SCE build is a reach",
           run(layer_text="    bash scripts/build-sce.sh\n"), "SCE")
    expect("a comment is not a call",
           run(ci={"j": steps["j"] + ["        # cargo test -p wz"]}), None)
    expect("a row whose job is gone", run(ci={}), "no lane workflow has")

    # The list-file reader (item 945): canonical accepted, every other spelling
    # of the same packages refused, so equal lists can only hash equal.
    import tempfile

    with tempfile.TemporaryDirectory() as td:
        def listed(name: str, body: str):
            p = Path(td) / f"{name}.list"
            p.write_text(body, encoding="utf-8")
            try:
                return read_apt_list(p)
            except ValueError as e:
                return str(e)

        got = listed("good", "image ubuntu22\nclang\ncmake\npkg-config=0.29.2-1ubuntu3\n")
        if got != ["clang", "cmake", "pkg-config=0.29.2-1ubuntu3"]:
            failures.append(f"a canonical list read as {got!r}")
        for name, body, needle in (
            ("unsorted", "image ubuntu22\ncmake\nclang\n", "sorted"),
            ("repeated", "image ubuntu22\nclang\nclang\n", "sorted"),
            ("comment", "image ubuntu22\n# why\nclang\n", "not a package"),
            ("blank", "image ubuntu22\n\nclang\n", "not a package"),
            ("noimage", "clang\ncmake\n", "image"),
            ("empty", "image ubuntu22\n", "no package"),
            ("unterminated", "image ubuntu22\nclang", "newline"),
        ):
            got = listed(name, body)
            if not isinstance(got, str) or needle not in got:
                failures.append(f"the {name} list was not refused by its cause: {got!r}")
    if site_packages("cmake clang \\", "j", "fixture") != {"cmake", "clang"}:
        failures.append("an argument site did not read its arguments")

    # A Python file reaches a script it runs, never one its prose names. Red if a
    # docstring or a printed sentence is followed (the reach that put `xtask` on
    # jobs that never build it), or if a call's shape is dropped.
    py = (
        '"""Mentions scripts/doc.sh, as the docs do."""\n'
        "import subprocess\n"
        "def f(root):\n"
        '    """And scripts/fn-doc.sh."""\n'
        '    print("  run scripts/said.sh and stage out/**")\n'
        '    subprocess.run(["bash", "scripts/argv.sh", "--commit"])\n'
        '    subprocess.run("python3 -I -B scripts/lib/cmd.py --check", shell=True)\n'
        '    subprocess.run(f"{root}/scripts/built.sh")\n'
        '    subprocess.run("cd x && WZ=1 bash scripts/chained.sh", shell=True)\n'
    )
    got = sorted(followed_scripts("lib/x.py", py))
    if got != ["argv.sh", "built.sh", "chained.sh", "lib/cmd.py"]:
        failures.append(f"a Python file's calls read as {got!r}")
    # Red if a path is followed for being compared with, or if one is lost that is handed on: run, or read by another file.
    table = 'SKIPPED_HERE = ("scripts/a.sh",\n                "scripts/b.sh")\n'
    for said, use, want in (
            ("only looked up in", "def f(p):\n    return p not in SKIPPED_HERE and not p.startswith(SKIPPED_HERE)\n", []),
            ("run too", "def f(p):\n    return p in SKIPPED_HERE or subprocess.run(SKIPPED_HERE)\n", ["a.sh", "b.sh"]),
            ("looked up in by nothing", "", ["a.sh", "b.sh"])):
        got = sorted(followed_scripts("lib/x.py", table + use))
        if got != want:
            failures.append(f"a table {said} reads as {got!r}")
    with mock.patch.dict(globals(), _constants_named_elsewhere=lambda: frozenset({"SKIPPED_HERE"})):
        if followed_scripts("lib/x.py", table + "def f(p):\n    return p in SKIPPED_HERE\n") != ["a.sh", "b.sh"]:
            failures.append("a table whose name another file reads is not followed")
    if "HOSTED_WORKFLOWS" not in _constants_named_elsewhere():
        failures.append("the constants one file reads of another are not found")
    if followed_scripts("lib/broken.py", "def (:\n  run scripts/kept.sh\n") != ["kept.sh"]:
        failures.append("a Python file that does not parse was not read whole")
    if followed_scripts("x.sh", "# scripts/no.sh\necho scripts/yes.sh\n") != ["yes.sh"]:
        failures.append("a shell file was not read whole, its comments aside")
    # The arms read a Python file's run text too. Red if a selftest's fixture
    # reads as an `xtask` build, if a member a sentence names reads as built, or
    # if a member an argument list or a command builds is lost.
    ran = python_run_text(
        "import subprocess\n"
        "def selftest():\n"
        '    return "cargo run --manifest-path xtask/Cargo.toml -- regen\\n"\n'
        "def go():\n"
        '    print("wz-said is refused; run cargo build -p wz-said")  # wz-noted\n'
        '    subprocess.run(["cargo", "build", "-p", "wz-argv"])\n'
        '    subprocess.run("cargo build -p wz-cmd && echo wz-echo", shell=True)\n'
    )
    if GRAPH_INVOCATION["xtask"].search(ran):
        failures.append(f"a selftest's fixture read as an xtask build: {ran!r}")
    # A lane that sources the library defining the door is not one that asks for the generator.
    for text, builds in [
        ('    sce_codegen_ensure "Layer B"\n', True),
        ("        run: bash scripts/build-sce.sh\n", True),
        ("sce_codegen_take regen-codegen || exit 1\n", True),
        ("sce_codegen_ensure() {\n", False),
        ("sce_codegen_take() {\n", False),
        ('    sce_codegen_ensure "$label" || {\n', False),
        ("    if ! (set -o pipefail; bash scripts/build-sce.sh 2>&1); then\n", False),
        ('    echo "  run: bash scripts/build-sce.sh" >&2\n', False),
    ]:
        if _builds_member(text, "sce", {"sce-build"}) is not builds:
            failures.append(f"a build of the generator is read as {not builds} from {text!r}")
    if any(m in ran for m in ("wz-said", "wz-noted", "wz-echo")) or not all(
            m in ran for m in ("wz-argv", "wz-cmd")):
        failures.append(f"a Python file's members read as {ran!r}")
    failures += _selftest_reach()
    failures += _selftest_recorder()
    if failures:
        for f in failures:
            print(f"  apt-packages selftest FAIL: {f}", file=sys.stderr)
        return 1
    print("  apt-packages selftest: the bindgen-free arm refuses a covered-layer "
          "gap, an installed package, a compiling line in a layer or script and an "
          "SCE reach, and accepts a clean job, an exempt script and a read-only call; "
          "the measurement's cargo lets only an exempt script compile; a Python file "
          "reaches the scripts it runs, not those its prose names")
    return 0


def _selftest_reach() -> list[str]:
    """Two jobs that run one script each hold what it and what it names run, and it is read once."""
    import tempfile
    from unittest import mock

    read: list[str] = []

    def reads(name: str, source: str) -> str:
        read.append(name)
        return run_text_was(name, source)

    run_text_was = run_text
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        (root / "scripts" / "lib").mkdir(parents=True)
        (root / "scripts" / "one.sh").write_text("bash scripts/lib/two.sh\nbash scripts/gone.sh\n")
        (root / "scripts" / "lib" / "two.sh").write_text("echo two-ran\n")
        workflow = root / "w.yml"
        workflow.write_text("jobs:\n  a:\n    - run: bash scripts/one.sh\n  b:\n    - run: bash scripts/one.sh\n"
                            "  c:\n    - run: echo alone\n")
        script_run.cache_clear()
        try:
            with mock.patch.dict(globals(), ROOT=root, run_text=reads):
                got = job_reachable_text(workflow)
        finally:
            script_run.cache_clear()
    failures = []
    if [j for j, text in sorted(got.items()) if "two-ran" in text] != ["a", "b"]:
        failures.append(f"the jobs that reach a script through another read as {got!r}")
    if sorted(read) != ["lib/two.sh", "one.sh"]:
        failures.append(f"the scripts two jobs reach were read as {read!r}, wanted each once")
    return failures


def _selftest_recorder() -> list[str]:
    """The measurement's recording cargo and the reading of its log, both ways."""
    failures: list[str] = []
    refused, exempted = recorded_compiles(
        "C0i\tbuild\tbuild -p wz-verify\twz-verify.sh\n"
        "C0i\tbuild\tbuild -p wz\tother.sh\n"
        "A\tmetadata\tmetadata --no-deps\t\n"
        "A\ttest\ttest -p x\t\n",
        {"wz-verify.sh": "fixture"},
    )
    if len(exempted) != 1 or "wz-verify" not in exempted[0]:
        failures.append(f"an exempt script's compile was not set apart: {exempted}")
    if len(refused) != 2 or not any("other.sh" in r for r in refused) or not any(
        "no script" in r for r in refused
    ):
        failures.append(f"a compile by another script or by none was not refused: {refused}")
    if not Path("/proc/self/cmdline").is_file():
        # The recorder names its caller from /proc; the measurement runs on Linux.
        return failures
    import os
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "scripts").mkdir()
        shim = root / "cargo"
        shim.write_text(_RECORDER)
        shim.chmod(0o755)
        real = root / "real-cargo"
        real.write_text("#!/bin/sh\nexit 0\n")
        real.chmod(0o755)
        for name in ("wz-verify.sh", "other.sh"):
            (root / "scripts" / name).write_text("cargo build -p x\n")
        log = root / "calls.tsv"
        env = dict(os.environ)
        env.update({
            "PATH": f"{tmp}{os.pathsep}{env['PATH']}",
            "WZ_REAL_CARGO": str(real),
            "WZ_RECORD_LOG": str(log),
            "WZ_RECORD_TAG": "L",
            "WZ_RECORD_EXEMPT": "install-mnemosyne-cli.sh wz-verify.sh",
        })
        rcs = {
            name: subprocess.run(
                ["bash", str(root / "scripts" / name)],
                env=env, capture_output=True, text=True, check=False,
            ).returncode
            for name in ("wz-verify.sh", "other.sh")
        }
        if rcs != {"wz-verify.sh": 0, "other.sh": 97}:
            failures.append(f"the recorder's verdicts per calling script: {rcs}")
        callers = [line.split("\t")[3] for line in log.read_text().splitlines()]
        if callers != ["wz-verify.sh", "other.sh"]:
            failures.append(f"the recorder named its callers as {callers}")
    return failures


def main() -> int:
    # `--check` is the census itself, the spelling the tree's other gates take.
    if len(sys.argv) > 1 and sys.argv[1:] != ["--check"]:
        if sys.argv[1] == "--selftest":
            return selftest()
        if sys.argv[1] == "--measure-bindgen-free":
            return measure_bindgen_free(sys.argv[2] if len(sys.argv) > 2 else "validate-codegen")
        print(f"apt_package_census: unknown argument {sys.argv[1]!r} "
              f"(--check | --selftest | --measure-bindgen-free [job])", file=sys.stderr)
        return 2
    try:
        sites = lane_sites()
    except (OSError, RuntimeError) as e:
        print(f"  apt-packages FAIL: {e}", file=sys.stderr)
        return 1
    if not sites:
        # A census that measured nothing must never read as one that found
        # nothing.
        print("  apt-packages FAIL: no apt-install.sh step found in the lane workflows",
              file=sys.stderr)
        return 1

    found = {f"{job}::{pkg}" for job, pkgs in sites.items() for pkg in pkgs}
    failed = False

    # The LIST-FILE arm (item 945): every list is read by the job it is named
    # after, and every `--list` site reads its own job's file.
    for wf in sorted(WORKFLOWS.glob("*.yml")):
        for finding in list_file_findings(wf):
            failed = True
            print(f"  apt-packages FAIL: {finding}", file=sys.stderr)

    for key in sorted(found - ADJUDICATED.keys()):
        failed = True
        job, pkg = key.split("::", 1)
        print(
            f"  apt-packages FAIL: job `{job}` installs `{pkg}` and nothing says why.\n"
            f"    Every byte here is fetched over a mirror measured at ~27 kB/s "
            f"(run 32266212482), so an unjustified package is minutes of a job's "
            f"budget. Name what needs it in {Path(__file__).name}, or drop it.",
            file=sys.stderr,
        )

    for key in sorted(ADJUDICATED.keys() - found):
        failed = True
        print(
            f"  apt-packages FAIL: ADJUDICATED names `{key}`, which no lane workflow "
            f"installs any longer. A justification that outlives its code is the "
            f"shape open-debt item 47 is about — delete the row in the commit "
            f"that removed the package.",
            file=sys.stderr,
        )

    # The DERIVED arm. Only ever runs against jobs that install `cmake`; a job
    # that does not is none of this check's business.
    try:
        needing = jobs_needing_cmake()
    except (OSError, RuntimeError, json.JSONDecodeError) as e:
        print(f"  apt-packages FAIL: the cmake arm could not resolve what a job "
              f"builds: {e}", file=sys.stderr)
        return 1
    for job in sorted(j for j, pkgs in sites.items() if "cmake" in pkgs):
        if job in needing or job in DECLARED_OUTSIDE_CARGO:
            continue
        failed = True
        print(
            f"  apt-packages FAIL: job `{job}` installs `cmake`, but nothing it "
            f"runs reaches {' or '.join('`' + c + '`' for c in CMAKE_CRATES)} — "
            f"the only consumer of the `cmake` crate in this workspace and the "
            f"only crate that dev-depends on it — and nothing it runs invokes "
            f"cmake directly either.\n"
            f"    That is ~6.9 MB (cmake 5010 kB + cmake-data 1913 kB) of a "
            f"download this job cannot use. Drop `cmake` from its list.",
            file=sys.stderr,
        )

    # The SHORTFALL arm. Runs even when the arms above have already failed, so
    # one round sees the whole picture instead of two.
    try:
        missing = shortfall()
    except (OSError, RuntimeError, json.JSONDecodeError) as e:
        print(f"  apt-packages FAIL: the shortfall arm could not read its input: {e}",
              file=sys.stderr)
        return 1
    for finding in missing:
        failed = True
        print(f"  apt-packages FAIL: {finding}", file=sys.stderr)

    # The EXCESS arm, over the derivation the shortfall arm just used.
    try:
        surplus = excess()
    except (OSError, RuntimeError, json.JSONDecodeError) as e:
        print(f"  apt-packages FAIL: the excess arm could not read its input: {e}",
              file=sys.stderr)
        return 1
    for finding in surplus:
        failed = True
        print(f"  apt-packages FAIL: {finding}", file=sys.stderr)

    # The BINDGEN-FREE arm (item 861): the jobs shown to compile nothing that
    # reaches bindgen, and the pins that keep that measurement true.
    try:
        bindgen_findings = bindgen_free()
    except (OSError, RuntimeError) as e:
        print(f"  apt-packages FAIL: the bindgen-free arm could not read its input: {e}",
              file=sys.stderr)
        return 1
    for finding in bindgen_findings:
        failed = True
        print(f"  apt-packages FAIL: {finding}", file=sys.stderr)

    # The DOCUMENTED-PREREQ arm. Runs even when the arms above have failed, so
    # one round sees the whole picture instead of two.
    for finding in undocumented(sites):
        failed = True
        print(f"  apt-packages FAIL: {finding}", file=sys.stderr)

    if failed:
        return 1

    derived = len([j for j, pkgs in sites.items() if "cmake" in pkgs])
    modules = probed_modules()
    baseline = universal_packages(sites)
    print(
        f"  apt-packages: {len(found)} (job, package) pair(s) across "
        f"{len(sites)} job(s), every one adjudicated; {derived} cmake site(s) "
        f"derived against {'/'.join(CMAKE_CRATES)} rather than believed; "
        f"{len(modules)} pkg-config module(s) the build demands "
        f"({', '.join(sorted(modules))}) installed everywhere they are reached; "
        f"{len(baseline)} package(s) on EVERY job that builds "
        f"({' '.join(sorted(baseline))}) "
        f"documented in {len(documented_prereqs())} README(s)"
    )
    for job, row in sorted(BINDGEN_FREE.items()):
        print(f"    bindgen-free `{job}`: {len(row.layers)} layer(s) pinned as a "
              f"set, installs neither {' nor '.join(sorted(BINDGEN_PACKAGES))}; "
              f"{row.measured}")
    # R2585 — what each cmake site was derived FROM, so a job satisfied by the
    # wrong text reads differently from one satisfied by the right text.
    for job in sorted(j for j, pkgs in sites.items() if "cmake" in pkgs):
        why = DECLARED_OUTSIDE_CARGO.get(job) or needing[job]
        print(f"    cmake on `{job}`: {why}")
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
