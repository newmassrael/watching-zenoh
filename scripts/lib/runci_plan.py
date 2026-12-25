#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4268 (no register item) -- the gate as a set of units the fleet can judge.

The debt this starts to repay is not in the store's `debt-` register: it is the
measurement of 2026-11-05 below, so the citation says `no register item`.

## The defect, measured

Hosted CI is where this tree's full gate gives its verdict, and it gives almost
none. Run 41939089182 queued its 44 jobs at 00:22 and was still running at
05:45; the seven CI runs created behind it (rounds 4247 to 4254) ran zero jobs
each, because the workflow's concurrency group keeps one running run and
replaces the pending one. Sampled every 20 minutes from 00:20 to 05:20, the
hosted jobs running on the account were 19 to 21 every time: the plan's cap of
20, of which another repository held 13 to 19. The runner pool is shared by
every repository of the account, so how fast this tree is judged is decided
outside it.

## The structure this is the first step of

A commit enters `main` only after its own tree passed the whole gate, and the
gate runs where this tree's owner decides the capacity: the build fleet. That
is the Not Rocket Science Rule (G. Hoare, 2014), and the fleet already holds its
parts, decided under the same instruction this round received:

  * a set of checks spread over the machines, unit by unit (bx RFC 0004);
  * a unit's pass kept under the content of its inputs, so an unchanged unit
    is not run again (RFC 0020, a constructive trace in the sense of Mokhov,
    Mitchell and Peyton Jones, *Build Systems a la Carte*);
  * the image a unit runs in, declared by the tree and part of the key
    (RFC 0034);
  * one integrator per branch that lands only what its gates judged (RFC 0024).

What the tree owes is a list of what it measures. This file is that list: the
planner of `[checks.ci]` in `bx.toml`, whose units bx hands out.

## What a unit is

One lane of `scripts/run-ci.sh` -- the line `run_layer <id> <function>` of its
dispatch table -- run by itself, the way a hosted job runs it:

    python3 scripts/lib/runci_plan.py --layer <id>

which reads the hosted workflows where the unit runs and does what the hosted job
does for that lane, in its order:

  1. Every provisioning line of the lane's job that comes before the lane
     (`bash scripts/build-*.sh`, `install-*.sh`, `provision-*.sh`: the zenohd,
     zenoh-pico CLI, zenoh-c and Kconfig oracles), under the env the hosted
     step gives it. Each is the repository's own script, idempotent, and keeps
     what it builds where the next run finds it (zenohd in the machine's oracle
     store, `scripts/lib/oracle_store.py`), so a machine pays a build once. A
     hosted step marked "cache miss only" is run every time, because the
     script's own fast path is the cache here. A provisioning line that fails
     fails the unit, as it fails the hosted job.
  2. `bash scripts/run-ci.sh --layer <id>` under the env the hosted lane gets:
     the workflow's, the job's and the step's, merged in that order. That
     carries `WZ_DECLINED_EXPECT=` (a lane that ran nothing is a failure) and
     every `WZ_*_REQUIRE=1` that arms a leg, so a leg that would skip for want of
     its oracle fails here as it fails there.

What is not carried, and why:

  * `CARGO_*` keys of the workflow. They tune the hosted runner's builds for
    its disk; how cargo builds on a build machine is that machine's policy
    (bx's), and no verdict depends on either.
  * The keys that split a lane over hosted jobs. A key whose value is a matrix
    expression is the shard index, and the count beside it (the same name with
    an `S`, `WZ_LEGS_SHARD` of `WZ_LEGS_SHARDS`) goes with it; a key whose value
    differs between the jobs that run one lane (`WZ_C1CN_PART`) is the part. A
    unit runs the whole lane, which is what each of those keys unset means,
    unless the lane is one this planner cuts into parts itself (below): then it
    runs one part, under the key the lane reads its part from.
  * Any other expression (`GH_TOKEN`): a secret of the hosted run, which a
    build machine does not hold.
  * The keys of the hosted run's own time (`HOSTED_ONLY`): `WZ_VERIFY_BUDGET_S`
    stops a hosted job's lane before the job's limit and names what it left;
    a unit runs within no such limit, and a whole run of it on a machine is what
    measures each part's time.
  * Steps that need `sudo` (apt packages, a kernel module, a raised limit):
    they change the machine, which a unit may not. Those are the image's
    (stage 2) or a machine's declaration in `bx.toml`.

## What a unit asks of a machine

What a lane fails without, and a unit cannot make for itself, is declared on
the unit's plan line, and bx gives the unit only to a machine that has all of
it (bx's per-unit requirements, installed 2026-11-07). A unit no machine
satisfies is reported with what each machine lacks, never run where it would
fail for want of it. A requirement is something the LANE fails without, not
something its hosted job happens to install: each is read from where the tree
states the lane's dependence on it.

  * An arming in the lane's function (`WZ_*_REQUIRE=1 cargo ...`): the oracles
    `armed_oracle_census.py` declares for that flag, a program as `needs` and
    a file or Python module as the Debian package that provides it
    (`packages`).
  * `capabilities: ["userns-netns"]`: a lane whose function wraps a witness
    in `scripts/lib/netns-sandbox.sh`, the user and network namespace with
    CAP_NET_ADMIN, CAP_SYS_ADMIN and CAP_NET_RAW over it, in which it makes
    named namespaces and veth pairs, that a lane falls back to where there is
    no sudo. A hosted runner has sudo; a build machine has the sandbox or
    nothing. A lane that runs a test which enters a network fixture
    (`enter_network`) asks the same, since the test makes its stack in that
    sandbox (`network_lane`).
  * `needs` from `JOB_ARMED_COMMANDS`: a program a lane fails without because
    its hosted job arms it (a `WZ_*_REQUIRE` in the job's env, or a lane that
    has no skip), which the runner image or an apt step of that job provides.
    No tree file states those per lane, so they are written here, each with
    the lane's own failure sentence.
  * `tools: ["kconfiglib"]`: a lane whose function runs
    `scripts/provision-kconfiglib.sh` (`KCONFIG_PROVISIONER`), or that runs it
    by another way (`LANE_TOOLS`). The tool's entry in bx.toml carries the
    system package making its venv takes, so the lane asks no package itself.
  * `modules` from `LANE_MODULES`: a kernel module a lane fails without that
    the tree cannot load, which bx reads as loaded or not (`/sys/module`).

The packages a job's apt steps install are NOT read as requirements. Measured
2026-11-07: read that way, 177 of 180 units asked for packages, and every
machine the fleet answered with lacked `liblz4-dev` and `libsnappy-dev`, which
would have placed 114 lanes nowhere. Those same lanes had passed on those
machines. A job installs for all of its lanes, and for speed; a lane's verdict
depends on less.

Until 2026-11-06 a unit ran `env WZ_DECLINED_EXPECT= bash scripts/run-ci.sh
--layer <id>` and nothing else: it got neither the oracles the hosted job
provisions nor the env that arms a leg. A full run of the set placed lanes on
machines whose slot had never built a zenoh-pico CLI or zenohd, and five of them
failed as "ran nothing" (E, E6i, E8t, C1cd, Z); a lane that ran some of its legs
passed with the rest skipped, which hosted would have failed.

## A lane in parts

A lane whose one run holds a build machine for too long, or asks more of one
machine than the fleet can give without emptying it, is planned as one unit per
part when the lane can be told to run one part and lists its parts itself
(`PARTED_LANES`: the key the lane reads, the command that lists the parts). The
unit is `<lane>:<part>` and runs

    python3 scripts/lib/runci_plan.py --layer <lane> --part <part>

which is the lane's unit with that key set to the part; `--layer <lane>` alone
still runs the lane whole, with the key cleared. The parts are read from the
tree each time the set is planned and never written here. A listing that fails,
lists nothing, names a part twice or names one a unit cannot carry fails the
plan, as does a unit whose name bx does not read as one (`UNIT_NAME`, bx-fleet's
`is_unit_name`: bx-provision refuses the whole set on it), and so does a lane whose function does not read its key, whose every
part would run the whole lane: a part missing from the plan is a part no
machine judges.

Layer Qzk was the first. Measured 2026-11-21: run whole, it builds six
images and, for the ceiling under zenoh-pico (docs/upstream-parity.md D8), each
paired image again with its reference, one build after another; the fleet
learned its peak as about 24 GB and reserved it as one block, which on build
machines of 30 GB waited for a whole idle machine, sat 50 minutes at the head of
the queue and was cancelled with no verdict. Its parts are its ceiling groups (a
reference with every image the matrix pairs with it, so the reference is still
built in the run that holds those images under it) and each unpaired image
alone (`scripts/kit-lane.sh parts`). The lane holds the parts to its images
before it builds, and run with no part it runs every part in turn, so the units
together judge what the hosted job judges.

Layer Cmut is the second. Its parts are the scopes of `deploy/mutation_ratchet.json`, read in
the table's order from the table itself (`--scope-parts`), each a crate's files mutated one change at a time
and the crate's tests run against each, which takes hours a scope. A part is a whole
scope and not a shard of one (cargo-mutants' `--shard k/n`): a shard takes the mutants
at its positions in the list of all of them, so one mutant added anywhere moves every
later one to another shard, and no shard's counts can be held to a row run after run.
A scope's row is held in the unit that measures the whole scope.

Layer C1cs is the third. Its parts are its cases, one a part (`capability_cost_gate.py --parts`,
`case-<id>`): the units of the cases run side by side across the machines, and a red case runs
again alone.

Layer C0 is parted by its own leg ledger (`LEG_PARTED`). Its legs are some two hundred static
gates, each reading the tree; a part is one set of legs joined by `--after` (a gate and its
selftest, mostly), named by its first leg (`--leg-parts C0`). The lane hands its key to its
ledger with the part's legs (`_runci_legs_open C0 "${WZ_C0_PART:-}" "${WZ_C0_PART_LEGS:-}"`),
which `run_lane` names (`part_legs`), and the ledger neither runs nor counts any other. The lane
never runs this module to learn them: its tables name every lane's programs, and a lane that ran
it would read them all. A part's digest reads its own legs alone
(`leg_slice`, `lane_digest.py`), so a change reruns only the gates whose inputs it touched.

Layer C1ay is the first lane of tests parted the same way. Its legs are `cargo test` calls, the
router's suite in one feature set each and the session core's counters and retry schedule, and
none leans on another, so each leg is a part. A part's digest reads the closure of the crate its
call tests alone: a change to the router reruns the legs that build it and not the session core's
two. A test lane is parted this way when its legs are independent calls; one whose legs share a
build step joins them with `--after`, and they stay one part.

Layer C1mc is the second, and it is parted for time rather than for what its parts read: its legs
are the scenarios of the pico C ABI's sessions under the model checker, and one of the engine's
own, each a search of minutes in a process of its own. Run whole the first are a quarter
of an hour on one test thread and the engine's is 48 minutes; parted, no part is longer
than its slowest scenario.

Layer E19 is the third: its legs are the differential tests of the top crate on the cooperative
engine, one test program each, and none leans on another, so a red one says which exchange broke
and leaves the others their verdicts.

Layer C0wv has two parts, the tests of the gates' workspace and each gate held to the reads it
declares, neither leaning on the other.

Layer Z8 is the fourth. Run whole it read 3,675 s on the fleet and about 2,550 s of rows on a
hosted runner (run 47129797247). Its parts are shards of the rows of `docs/z8-expected.tsv`
dealt by their measured seconds (`z8_upstream_suite.py parts`, `shard-K-of-N`), and one part
for the scenarios of the examples bridge (`examples`); each part compiles the family once.
Layer Z8c, the same rows on the cooperative engine, is the same shards and has no part for the
examples.

Layer C1bzr is the fifth, and the first parted by what its parts read (`INPUT_PARTED`). Run
whole it documents some 1,900 reduced configurations, about 19,000 s, which the night shards.
Its parts are a crate and a feature (`reduced_docs_gate.py parts`, `<crate>.<feature>`), each
the crate's reduced configurations that give the feature up, judged in the rising direction
alone. A part's key holds the crate's closure and, of the crate's own sources, only those that
name the feature, sit in a module it gates, or link an item such a source defines
(`doc_part_sources.py`): a change moves the parts whose links it can break, and a landing is
judged on those before it lands instead of on the next night.

Layer C1bz is parted the same way, by member (`reduced_docs_gate.py parts --members`, `<crate>`,
`CRATE_PARTED`): a part documents one member in every set it declares and holds that member's
budget line in both directions. Its key holds the member's closure and every source of it, so a
doc link a change writes is judged on the landing that writes it; the night documents every
member at once and judges the budget lines no member reads.

Layer FM is parted by what the judge of its models reads (`PRODUCT_PARTED`): a part is one
run the pinned SCE makes of a model (`formal_units.py`), or the trace checker. Which units there
are and which files each reads is the judge's to say, and it says it once for each SCE commit and
tree of `docs/formal`, in the product of the action `formal-units` of bx.toml, which the plan
lays and the lister reads (`formal_units.py parts`). A part's key holds the files its unit reads
and the unit's own line of the product, so a change to one model runs that model's units again,
and a receipt of a unit no change moved is taken at any commit.

Layer Vasan is parted by its builds (`VERIFY_PARTED`): a part is one unit of
`scripts/lib/verify_plan.py` (`<unit>.<crate>`, one crate's tests in one feature set) or one of
the two legs that run programs against the C library (`programs`, `upstream`). Run whole it is
one verdict, which one red unit keeps from every other and any change of any of their sources
takes again. A unit's key holds what a test build of its crate reads, and a leg's
what the lane's declared packages read; each also holds every manifest and what the lane itself
reads outside the packages. `scripts/postsubmit.sh --only Vasan:<part>` judges the parts named
at the newest tip of main.

Layer Vmiri is parted the same way, by its units alone: the written ones and those
`miri_inventory.py` makes of every module of unsafe code (`<unit>.<crate>`), each keyed by a test
build of its crate, so a change of one crate's unsafe code runs that crate's units again and a red
unit is the verdict of that crate's tests alone.

## A lane a schedule runs

A lane is wired when a step of a hosted workflow runs it, and the hosted workflows are
`HOSTED_WORKFLOWS`: `ci.yml`, which judges every push, `nightly.yml`, which judges once a day
the lanes whose `cadence` in `scripts/lib/lanes.toml` is nightly, and `mutation.yml`, which
runs Layer Cmut nightly because no push can wait hours for it (`lanes_gate.py`, CADENCE). A lane of the nightly
workflow is planned like any other, from the job that runs it there: the fleet judges
the whole gate, and how often the hosted runner pool can afford a lane is that pool's
question, not the gate's.

## The image a unit runs in

A unit runs in the tree's build image (`[image]` in bx.toml, docs/build-image.md) when the hosted
job of its lane does: the job whose `container:` is the image job's output (`IMAGE_CONTAINER`).
Its plan line names the tree's `[image]` (`tree_image`); every other unit names none and takes
its platform's, which `[platform.linux]` of bx.toml says is `"none"`. So the day the lock gains a
line moves the lanes hosted CI moved and no others, the plan line of every other unit stays what
it was, and a lane run by two jobs, one in the image and one not, is refused rather than planned
in one of them.

Every unit names the same `exclusive` token, so no two units of this plan run at
once on a machine, nor two parts of one lane: the parallelism is across
machines. A hosted job has a machine to itself, and the lanes were written for
that. bx gives a run a loopback and a `/tmp` of its own, and the units of one run
share those and the tree's build directories. The turns after a landing name
what each unit of theirs shares instead (`SHARES` of postsubmit_forms.py).

The list is the dispatch table, in its order, and nothing else: every lane of
the table is wired into hosted CI (`unwired_lane_lint.py`), so the table is the
gate. A table this reader cannot find is a failure, never an empty plan.

## Tiers

Every lane is judged in one of two tiers (`docs/design/two-tier-verification.md`): presubmit,
at the landing of a branch that moves it, or postsubmit, on main after the landing. The tier is
the lane's `tier` in `scripts/lib/lanes.toml`, declared from the lane's own attributes (its
class, whether its inputs can be read, its measured time), and every part of a parted lane is in
its lane's tier. `--check` holds the declaration to the units planned here: a unit whose lane
declares no tier is one neither tier's plan can place, so the check refuses it (`TIER`), and
prints how many lanes and units each tier holds.

## A commit or a push that moves the plan

`--check --tree SPEC` gives the same verdict on what a commit or a push carries rather than on the
checkout: `:` the index a commit is made from (pre-commit), `BASE..TIP` the tip a push moves a ref
to (pre-push). It judges only when SPEC moves one of the plan's inputs (`PLAN_INPUTS`) and passes
otherwise. Measured, 2026-12-07: a commit declared a lane in `lanes.toml` and dispatched it in
`run-ci.sh` with no workflow step to run it, and from then on this planner refused every tree the
fleet was handed; `--check` names that lane, and it ran only on hosted CI, after the landing. The
texts are read from git; a parted lane is planned as one unit there (`UNLISTED`), since its
lister is a program that reads the checkout and not the tree.
"""

from __future__ import annotations

import argparse
import functools
import json
import os
import re
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))
import armed_oracle_census as census  # noqa: E402
import fixtures  # noqa: E402
import git_tree  # noqa: E402
import lane_decl  # noqa: E402
import leg_words  # noqa: E402
import wz_config  # noqa: E402

RUNCI = Path("scripts/run-ci.sh")
CI_YML = Path(".github/workflows/ci.yml")
# The workflow of the lanes whose cadence is nightly (see "A lane a schedule runs").
NIGHTLY_YML = Path(".github/workflows/nightly.yml")
# The nightly workflow of Layer Cmut (see "A lane a schedule runs").
MUTATION_YML = Path(".github/workflows/mutation.yml")
# Every workflow whose steps wire a lane, the push gate first. `unwired_lane_lint.py` reads the same.
HOSTED_WORKFLOWS = (CI_YML, NIGHTLY_YML, MUTATION_YML)

# A provisioning line of a hosted step: the repository's own script, by itself, with plain
# arguments (`install-zenoh-c-arm.sh unstable`). A line that does anything else is not one.
PREP = re.compile(r"^bash (scripts/(?:build|install|provision)-[\w.-]+\.sh)((?: [\w.=-]+)*)$")

# A lane line of a hosted step, the only form `ci.yml` writes.
LANE = re.compile(r"^bash scripts/run-ci\.sh --layer ([A-Za-z0-9]+)$")

# The Rust release the upstream oracles are built with is not the tree's own (rust-toolchain.toml),
# so bx gives it to a machine as a tool, `[tools.rust-upstream-zenoh]` of bx.toml, and asks it of
# a unit whose argv holds one of that table's `needed_by` strings. A lane whose hosted job runs one
# of these provisioning lines before it builds the oracle with that release on a machine whose store
# lacks it, so `--check` holds the strings to those lanes, both ways (`upstream_rust_findings`).
BX_TOML = Path("bx.toml")
UPSTREAM_RUST_TOOL = "rust-upstream-zenoh"
UPSTREAM_RUST_PREP = ("scripts/build-zenohd.sh", "scripts/install-zenoh-c-arm.sh")
#: The fixtures' declaration, and how a lane asks for one: a fixture whose recipe is one of those
#: scripts builds the oracle on the lane's own machine, whatever its hosted job runs before it.
FIXTURE_DECL = "scripts/lib/fixtures.toml"
FIXTURE_ASK = re.compile(r"^(?![ \t]*#).*\b_runci_fixture[ \t]+([\w-]+)", re.M)

#: What `--check` reads, and the planner's own modules: a commit or a push that moves one of these
#: can move the verdict, so `--tree` judges it (see "A commit or a push that moves the plan").
PLAN_INPUTS = (
    str(RUNCI),
    *(str(p) for p in HOSTED_WORKFLOWS),
    str(BX_TOML),
    lane_decl.DECL_PATH,
    "scripts/lib/runci_plan.py",
    "scripts/lib/lane_decl.py",
    "scripts/lib/armed_oracle_census.py",
    "scripts/lib/fixtures.py",
    FIXTURE_DECL,
    "scripts/lib/git_tree.py",
)
#: The one part a parted lane is planned as from a tree, whose lister reads the checkout.
UNLISTED = "unlisted"
#: The spelling of the index as `git show :<path>` reads it.
INDEX = ":"

# The namespace sandbox a lane wraps a witness in when the machine gives it no sudo, and the bx
# capability that is tested the way the sandbox is used: bwrap with the same three capabilities
# in an unprivileged user and network namespace, `ip netns add` and a veth pair moved into it
# (`netns_sandbox_exec`). Until 2026-11-07 the name was `userns-net-raw`, which bx tests as
# CAP_NET_RAW alone, so a host that passed it and refused a namespace or veth took the unit and
# failed it.
SANDBOX = "scripts/lib/netns-sandbox.sh"
SANDBOX_CAPABILITY = "userns-netns"
# A test that enters a network fixture (`wz_codegen_build::enter_network`) makes its stack in the
# same sandbox, so a lane that runs one asks the same capability, though its function wraps
# nothing: what it runs is read from how it selects tests (scripts/lib/test_target.sh's
# `wz_test_args <crate> <file> [<within>]`, a library test filter after `--lib`, a test named
# outright), and which tests enter a network from their doors (`fixtures.network_doors`).
_TEST_ARGS = re.compile(r"\bwz_test_args\s+([\w-]+)\s+(\w+)(?:[ \t]+(\w+))?")
# Every test a guarded leg runs through cargo runs in the isolated network, a stack made the same
# way (scripts/lib/guarded-test.sh, `_runci_isolated_runner`), so a lane that runs a guarded leg,
# itself or through a script of its own that sources that file, asks the same capability.
GUARDED_LIB = "scripts/lib/guarded-test.sh"
GUARDED_TEST = re.compile(r"\b_runci_guarded_test\b")
GUARDED_SCRIPTS = (
    "scripts/kit-lane.sh",
    "scripts/lib/capture_provenance_gate.sh",
    "scripts/measure-link-policies.sh",
    "scripts/nanopb-reference-sizes.sh",
    "scripts/regen-calibration.sh",
    "scripts/verify-codegen.sh",
    "scripts/zephyr-passive-witness.sh",
)
_CARGO_TEST_CRATE = re.compile(r"\bcargo\s+test\b.*?\s-p\s+([\w-]+)")
_LIB_FILTER = re.compile(r"\s--lib\s+([\w:]+)")
# The read-only checkout a lane runs another lane in (`scripts/lib/read-only-tree.sh`): a bwrap
# user namespace, or sudo's mount namespace on a hosted runner.
RO_TREE_SANDBOX = "scripts/lib/read-only-tree.sh"
# The offline build of Layer C1ob (`offline_build.py --build`): a bwrap user, network and pid
# namespace with no sudo fallback, which is what the netns sandbox capability tests.
OFFLINE_BUILD_SANDBOX = "scripts/lib/offline_build.py --build"
# The pinned Kconfig interpreter's provisioner, and what a lane that runs it asks: the bx tool the
# same script installs (`[tools.kconfiglib]` of bx.toml), at the place the script itself installs
# to, so on a machine that holds the tool the lane's provisioner finds the copy and installs
# nothing. The tool's entry also carries what making a venv takes, `python3-venv` (Ubuntu's
# python3 lacks `ensurepip`, measured on a build machine 2026-10-30), and a machine that lacks the
# tool is not given the lane. A store tool is keyed by its
# version and install inputs, so asking it ties the lane to no machine (a class-D lane may ask
# it, `lanes_gate.py`), where a system package would. Read off the lane's function, a line that
# runs it and is no comment, so a lane that starts provisioning asks for the tool in the same edit;
# `--check` holds the tool's entry to the packages (`asked_tool_findings`).
KCONFIG_PROVISIONER = re.compile(r"^[ \t]*[^#\s].*\bscripts/provision-kconfiglib\.sh\b", re.M)
KCONFIG_TOOL = "kconfiglib"
KCONFIG_TOOL_PACKAGES = ("python3-venv",)

# Programs a lane fails without because its HOSTED JOB arms it, so no arming in run-ci.sh says so
# and the census cannot (see the docstring). Each entry quotes the lane's failure sentence.
#   C1cc: "valgrind is absent ... WZ_C1CC_REQUIRE is set, so this is a failure" (the job's env).
#   C1p32: "no C compiler here builds and runs a 32-bit program (cc -m32; gcc-multilib), and
#         WZ_C1P32_REQUIRE is set" (the job's env); the 32-bit mode is the package below.
# Layer U asked for `gh` until 2026-11-07; it now reads the releases snapshot the tree carries.
JOB_ARMED_COMMANDS: dict[str, list[str]] = {"C1cc": ["valgrind"], "C1p32": ["cc"]}

# Programs a lane refuses to run without, by ITS OWN sentence: its function asks for the program
# and fails, or declines, which a unit's `WZ_DECLINED_EXPECT=` makes a failure. Until 2026-11-07
# they were `bx.toml`'s top-level `packages`, which bx asks of EVERY run of the repository: a
# python probe on a session's machine was held to qemu, and one of the eight (`qemu-user`) is used
# by no file of the tree. Read from run-ci.sh on 2026-11-07; each quotes the lane:
#   0:    "Layer0 FAIL: shellcheck REQUIRED ... but not on PATH", "actionlint REQUIRED ..."
#   C2m:  "C2m FAIL: arm-none-eabi-gcc is not on PATH (lwip-sys cross cc)"
#   G:    G.6 cross-compiles lwip-sys's real lwIP source for the ARM lineup with the cross C
#         compiler cc picks for a thumb target, and dies in its build script without one
#   Q:    "arm-none-eabi-gcc not on PATH; install gcc-arm-none-eabi", "qemu-system-arm not on PATH"
#   Qa:   "<command> not on PATH" for each command of the tools its firmware builds declare in
#         `deploy/offline-build.json` (`offline_build.py --firmware-commands`), and
#         `_qa_zenohd_prereqs` asks qemu-system-arm
#   Qz, Qza, Qzp: `_qz_toolchain ... qemu` -> "qemu-system-arm not on PATH" (Qzb and Qzk build
#         images and boot none, so they ask the Zephyr SDK of `[tools.zephyr-sdk]` and no qemu)
#   Bc:   "no host C compiler 'cc' to run the document vectors with" (`scripts/c11-lane.sh`); its
#         cross compiler is Arm's build of the release SCE pins, `[tools.arm-gnu-toolchain]` in
#         bx.toml, which a program name on PATH cannot tell from a distribution's build
#   C1st: `facility_trace.py` refuses a machine without strace or bwrap (`missing_tools`)
#   C1st, C1sp: "no valgrind on PATH: a GNU/Linux C library is laid out by the plan of its own
#         trace" (`wz_package.py`, the plan its callgrind trace makes, `run_text.TEXT_TRACE_TOOL`;
#         docs/design/rss-parity.md section 7.6), asked before the package build refuses
#   E:    its tokio sweep runs `pico_header_arm_layout`, which compiles an empty program against
#         each arm's pico headers with clang: "spawn \"clang\" (set WZ_CLANG to a clang)"
#   C1ob: "bwrap is not on PATH; the offline build is measured in a bwrap sandbox", and
#         "the declared tool 'cc' (...) has no 'as' on PATH" for each command of the tools
#         `deploy/offline-build.json` declares (`offline_build.py`)
#   Cmut: "the table pins cargo-mutants <pin> and this machine runs 'none'". It is no `needs`
#         here: a need is judged by running `<program> --version`, which cargo-mutants answers
#         only as cargo's subcommand (`cargo-mutants mutants --version`), so every machine read
#         as lacking it (2026-12-03). `[tools.cargo-mutants]` in bx.toml asks it that way, at the
#         pin, for a run naming the lane (`needed_by`), and provisions it
#   Vcov, Vtsan, Vasan, Vmiri: "verify.sh: no rustup on PATH (the lanes need its pinned nightly)"
#         (`scripts/verify.sh`, which installs the nightly crates/wz-fuzz pins through it); Vtsan and
#         Vasan build their C programs with `cc` and the pico headers they compile against with
#         `cmake` (zenoh-pico-sys), each a failure of `scripts/pico-c-program.sh`, and play
#         zenoh-pico's tests (`scripts/lib/pico_upstream_programs.py`), its C++ program compiled
#         with `c++`, each scenario in a namespace sandbox `bwrap` makes; without it a scenario
#         whose programs fix a port or a group is NOT-MEASURED and the part fails. Both name the
#         functions of a report with llvm-symbolizer: "verify.sh: no llvm-symbolizer on PATH (a
#         sanitizer's report would name no function)"
# A program is `needs` (bx runs it), never a package name: the package's NAME differs between
# releases and machines, and the program is what the lane calls.
LANE_COMMANDS: dict[str, list[str]] = {
    "0": ["actionlint", "shellcheck"],
    "C2m": ["arm-none-eabi-gcc"],
    "G": ["arm-none-eabi-gcc"],
    "Q": ["arm-none-eabi-gcc", "qemu-system-arm"],
    "Qa": ["arm-none-eabi-ar", "arm-none-eabi-gcc", "as", "cc", "ld", "qemu-system-arm"],
    "Qz": ["qemu-system-arm"],
    "Qza": ["qemu-system-arm"],
    "Qzp": ["qemu-system-arm"],
    "Bc": ["cc", "python3"],
    "C1st": ["bwrap", "strace", "valgrind"],
    "C1sp": ["valgrind"],
    "E": ["clang"],
    "C1ob": ["ar", "as", "bwrap", "c++", "cc", "ld"],
    "Vcov": ["rustup"],
    "Vtsan": ["bwrap", "c++", "cc", "cmake", "llvm-symbolizer", "rustup"],
    "Vasan": ["bwrap", "c++", "cc", "cmake", "llvm-symbolizer", "rustup"],
    "Vmiri": ["rustup"],
    # C1bnl: the legs whose build holds librocksdb-sys link the workspace's shared RocksDB engine,
    # which `scripts/lib/rocksdb_engine.py` builds once per machine with cmake and a C++ compiler,
    # from cargo's download of the crate or, without one, from crates.io with curl. The channel's
    # test of the two forms an RSA key is written in reads the files `openssl` writes
    # (crates/wz-tls-mbedtls/tests/rsa_key_forms.rs), and fails where the program is missing.
    "C1bnl": ["c++", "cmake", "curl", "openssl"],
}

# Packages a lane refuses to run without that are no program and that its function does not say.
LANE_PACKAGES: dict[str, list[str]] = {
    # C1ob: bindgen loads libclang while librocksdb-sys's build script runs, and the bundle
    # `ap-demo` fails there without it (`deploy/offline-build.json`, tool `libclang`).
    "C1ob": ["libclang-dev"],
    # C1p32: `cc -m32` builds and links the i686 target only with the compiler's 32-bit mode and
    # C library.
    "C1p32": ["gcc-multilib"],
    # Vtsan, Vasan: their C programs build the pico headers through zenoh-pico-sys, whose bindgen
    # loads libclang.
    "Vtsan": ["libclang-dev"],
    "Vasan": ["libclang-dev"],
    # C1bnl: that engine is built with its five codecs and links them (`CODECS` in
    # `scripts/lib/rocksdb_engine.py`), as the hosted job's package list provides them. The pico
    # C ABI's time tests read under a comma-radix locale, which they make from `locales`'s sources
    # where the machine has none (`in_comma_locale`, crates/wz-capi-pico/src/os/unix.rs).
    "C1bnl": ["libbz2-dev", "liblz4-dev", "libsnappy-dev", "libzstd-dev", "locales", "zlib1g-dev"],
}

# Tools of bx.toml (`[tools.<name>]`) a lane asks by name that its function does not say: a lane
# whose function runs the Kconfig provisioner asks its tool by `KCONFIG_PROVISIONER`, and the
# lanes below run it by another way.
LANE_TOOLS: dict[str, list[str]] = {
    # C0det: it runs the trace checker's selftest twice, which judges the recorded traces with TLC
    # on the pinned JDK (`scripts/lib/api_trace_check.py`, `[tools.tlc]` of bx.toml).
    "C0det": ["jdk", "tlc"],
    # Vcov, Vtsan, Vasan: the C library's feature set is the profile the pinned Kconfig interpreter
    # resolves (`scripts/lib/verify_plan.py`), which `scripts/verify.sh` provisions for them.
    "Vcov": [KCONFIG_TOOL],
    "Vtsan": [KCONFIG_TOOL],
    "Vasan": [KCONFIG_TOOL],
}

# Kernel modules a lane fails without, which no file of the tree can load and a run cannot load
# without the privilege a build machine does not give it.
LANE_MODULES: dict[str, list[str]] = {
    # Z: its vsock legs dial a zenohd over the AF_VSOCK loopback transport, and under WZ_Z_REQUIRE
    # a host without the module fails "this host has no vsock_loopback module" (the hosted job
    # loads it as a hard step before the lane).
    "Z": ["vsock_loopback"],
}


# Lanes cut into parts (see the docstring): the env key the lane's function reads its part from, and
# the command, run from the repository root, that prints the parts one per line, the name first.
PARTED_LANES: dict[str, tuple[str, list[str]]] = {
    "Qzk": ("WZ_QZK_PART", ["bash", "scripts/kit-lane.sh", "parts"]),
    "Cmut": ("WZ_CMUT_PART", ["python3", "scripts/lib/runci_plan.py", "--scope-parts", "deploy/mutation_ratchet.json"]),
    "C1cs": ("WZ_C1CS_PART", ["python3", "scripts/lib/capability_cost_gate.py", "--parts"]),
    "C0": ("WZ_C0_PART", ["python3", "scripts/lib/runci_plan.py", "--leg-parts", "C0"]),
    "C0wv": ("WZ_C0WV_PART", ["python3", "scripts/lib/runci_plan.py", "--leg-parts", "C0wv"]),
    "C1ay": ("WZ_C1AY_PART", ["python3", "scripts/lib/runci_plan.py", "--leg-parts", "C1ay"]),
    "C1mc": ("WZ_C1MC_PART", ["python3", "scripts/lib/runci_plan.py", "--leg-parts", "C1mc"]),
    "E19": ("WZ_E19_PART", ["python3", "scripts/lib/runci_plan.py", "--leg-parts", "E19"]),
    "Z8": ("WZ_Z8_PART", ["python3", "scripts/lib/z8_upstream_suite.py", "parts"]),
    "Z8c": ("WZ_Z8C_PART", ["python3", "scripts/lib/z8_upstream_suite.py", "parts", "--engine", "coop"]),
    "C1bzr": ("WZ_C1BZR_PART", ["python3", "scripts/lib/reduced_docs_gate.py", "parts"]),
    "C1bz": ("WZ_C1BZ_PART", ["python3", "scripts/lib/reduced_docs_gate.py", "parts", "--members"]),
    "C1ef": ("WZ_C1EF_PART", ["python3", "scripts/lib/each_feature.py", "parts"]),
    "FM": ("WZ_FM_PART", ["python3", "scripts/lib/formal_units.py", "parts"]),
    "C1bnl": ("WZ_C1BNL_PART", ["python3", "scripts/lib/nondefault_legs.py", "parts",
                                "--table", "scripts/lib/nondefault_test_legs.toml"]),
    "Vasan": ("WZ_VASAN_PART", ["python3", "scripts/lib/verify_plan.py", "--parts", "asan"]),
    "Vmiri": ("WZ_VMIRI_PART", ["python3", "scripts/lib/verify_plan.py", "--parts", "miri"]),
}
#: What a lister may not run: a plan runs confined, on a tree it cannot write (bx docs/rfc/0066), so a
#: lister reads its parts and builds nothing, and `scripts/wz-verify.sh` builds its gate on every call.
#: The lane holds the part it is given to its gate's own list before it runs (`layer_cmut`).
LISTER_BUILDS = ("scripts/wz-verify.sh",)


def scope_parts(text: str) -> list[str]:
    """The names of the `scopes` object of a JSON table, in its order: the parts of Layer Cmut,
    read without the gate that judges the table. ValueError when the text is no object with a
    `scopes` object."""
    doc = json.loads(text)
    scopes = doc.get("scopes") if isinstance(doc, dict) else None
    if not isinstance(scopes, dict):
        raise ValueError("the table is no JSON object with a scopes object")
    return list(scopes)


#: The parted lanes whose parts are the components of their leg ledger (see "A lane in parts"): a
#: part runs its legs alone and its digest reads them alone (`leg_slice`).
LEG_PARTED = ("C0", "C0wv", "C1ay", "C1mc", "E19")
#: The parted lanes whose part reads less of the tree than the lane run whole: a part of one is a
#: crate and a feature (`<crate>.<feature>`), and its digest reads the crate's closure and, of the
#: crate's own sources, those `doc_part_sources.py` selects for the feature (`lane_digest._narrow`).
INPUT_PARTED = ("C1bzr", "C1bz", "C1ef", "C1bnl", "FM", "Vasan", "Vmiri")
#: What parts a crate from its feature in a part of `INPUT_PARTED` of neither `LEG_TABLE_PARTED` nor
#: `PRODUCT_PARTED`, and a verification unit from its crate in a part of `VERIFY_PARTED`: a unit
#: carries it (`UNIT_NAME`), neither a crate's name nor a verification unit's ever holds it, and a
#: feature's name holds it only after the crate's.
FEATURE_PART_SEP = "."
#: The lanes of `INPUT_PARTED` whose part is a member alone (`<crate>`): it documents the crate in
#: every set it declares, so its digest reads the crate's closure and every source of the crate.
CRATE_PARTED = ("C1bz", "C1ef")
#: The lanes of `INPUT_PARTED` whose part is one leg of the table of legs they run
#: (`row_table.leg_part`): its key reads the leg's package closure and the leg's rows alone, so a
#: change runs the legs whose inputs it moved (docs/design/test-fixtures.md, "A form leg is a unit").
LEG_TABLE_PARTED = ("C1bnl",)
#: The lanes of `INPUT_PARTED` whose parts are the units of a product of bx.toml (bx docs/rfc/0105),
#: by the action that makes it: the plan lays the product (`plan_uses`) and the lister reads it, and
#: a part's key reads what the product says its unit reads (`lane_digest._unit_narrow`).
PRODUCT_PARTED: dict[str, str] = {"FM": "formal-units"}
#: The lanes of `INPUT_PARTED` whose parts are the units of `verify_plan.py` (`<unit>.<crate>`) and
#: the lane's legs of programs: a unit's key reads a test build of its crate, a leg's the packages
#: the lane's entry declares (`lane_digest._verify_narrow`).
VERIFY_PARTED = ("Vasan", "Vmiri")
#: What a leg-parted lane's function reads its part's legs from, after its part key.
PART_LEGS_SUFFIX = "_LEGS"
#: The suffix of a lane's part key that names the key of its narrowing (`tests_key`).
TESTS_SUFFIX = "_TESTS"
_LEG_START = re.compile(r"^\s*_runci_leg\s")

# A part's name as a unit's name and an argument carry it: no space and no separator of either.
PART_NAME = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$")
#: A unit's name as bx reads a set's declaration (bx-fleet `declaration::is_unit_name`): a set with
#: one name past these is refused whole, by bx-provision as by the run.
UNIT_NAME = re.compile(r"[A-Za-z0-9_.:-]+")
UNIT_NAME_MAX = 128


def lane_commands() -> dict[str, list[str]]:
    """The programs each lane asks by name: its hosted job's arming and its own refusals."""
    out: dict[str, set[str]] = {}
    for table in (JOB_ARMED_COMMANDS, LANE_COMMANDS):
        for lane, progs in table.items():
            out.setdefault(lane, set()).update(progs)
    return {lane: sorted(progs) for lane, progs in out.items()}

# The expression a hosted job that runs in the build image gives `container:`: the output of the
# job that reads the lock (`scripts/lib/image_lock.py --container`). See the docstring.
IMAGE_CONTAINER = "needs.image.outputs.container"


def tree_image(bx: str) -> dict | None:
    """The `image` of the plan line of a unit that runs in the build image: the tree's `[image]`
    in the text of bx.toml, as `image_lock.image_decl` (the tree's one reader of it) reads it;
    None when bx.toml declares no `[image]`. ValueError for an `[image]` that does not read."""
    if re.search(r"^\[image\][ \t]*$", bx, re.M) is None:
        return None
    # Imported here, not with the module: a lane's unit runs the planner in another mode, and its
    # key holds what that mode reaches (lane_digest.py, "A module a python script imports").
    import image_lock

    decl = image_lock.image_decl(bx)
    return {"lock": decl.lock, "select": list(decl.select), "repository": decl.repository}

# The workflow keys that tune the hosted runner's cargo and not a lane (see the docstring).
BUILD_TUNING_PREFIX = "CARGO_"
# The workflow keys that fit a lane to the hosted job's time limit, a unit's none (see the docstring).
HOSTED_ONLY = frozenset({"WZ_VERIFY_BUDGET_S"})

# A dispatch line, exactly as the table writes it. Anchored at column 0: the
# lane functions call `run_layer` nowhere else, and a match inside a comment
# or a heredoc would add a lane the script never runs.
DISPATCH = re.compile(r"^run_layer ([A-Za-z0-9]+) (layer_[a-z0-9_]+) \|\| overall=1$", re.M)

# The token every unit shares (see the docstring). One name, so the rule is in
# one place and can be lifted in one place.
EXCLUSIVE = "run-ci-lane"


def lanes(text: str) -> list[str]:
    """The lane ids of the dispatch table, in order. Raises on a table that
    is empty or that registers one id twice (`--layer X` runs every lane under
    X, so the second would ride the first's unit unseen)."""
    ids = [m.group(1) for m in DISPATCH.finditer(text)]
    if not ids:
        raise ValueError("no `run_layer <id> layer_<fn> || overall=1` line in the dispatch table")
    seen: set[str] = set()
    twice = sorted({i for i in ids if i in seen or seen.add(i)})
    if twice:
        raise ValueError(f"lane id(s) registered twice: {', '.join(twice)}")
    return ids


def lane_bodies(text: str) -> dict[str, str]:
    """Each lane's function, the one the dispatch table names, from its `name() {` line to the
    first `}` in column 0. A lane whose function is not found has an empty body."""
    bodies = _function_bodies(text)
    return {m.group(1): bodies.get(m.group(2), "") for m in DISPATCH.finditer(text)}


#: The first line of a function as the dispatch script writes one: `name() {` in column 0.
_FUNCTION_HEAD = re.compile(r"^([A-Za-z0-9_]+)\(\) \{\n", re.M)


@functools.lru_cache(maxsize=8)
def _function_bodies(text: str) -> dict[str, str]:
    """Each function's body by its name, from its first `name() {` line to the first `}` in
    column 0 after it, read in one pass over the text: a search per lane is a pass per lane."""
    out: dict[str, str] = {}
    for m in _FUNCTION_HEAD.finditer(text):
        if m.group(1) not in out:
            close = text.find("\n}", m.end() - 1)
            out[m.group(1)] = text[m.end():close + 1] if close >= 0 else ""
    return out


@dataclass
class Asks:
    """What one unit asks of a machine (the docstring's three sources)."""

    needs: list[str] = field(default_factory=list)
    packages: list[str] = field(default_factory=list)
    capabilities: list[str] = field(default_factory=list)
    tools: list[str] = field(default_factory=list)
    modules: list[str] = field(default_factory=list)


def network_lane(body: str, doors) -> bool:
    """Whether a lane's function runs a test one of `doors` lets into a network."""
    flat = body.replace("\\\n", " ")
    words = set(re.findall(r"\w+", flat))
    files = _TEST_ARGS.findall(flat)
    libs = [(crate.group(1), lib.group(1)) for line in flat.splitlines()
            if (crate := _CARGO_TEST_CRATE.search(line)) and (lib := _LIB_FILTER.search(line))]
    for door in doors:
        if door.test in words:
            return True
        if door.module is None:
            if any(crate == door.crate and name == door.stem and (not within or within in door.test)
                   for crate, name, within in files):
                return True
        elif any(crate == door.crate and (f in f"{door.module}::tests::{door.test}"
                                          or f in f"{door.module}::{door.test}")
                 for crate, f in libs):
            return True
    return False


#: Where a test that enters a network can be: a crate's library and its integration tests.
DOOR_SOURCES = ("crates/*/src/**/*.rs", "crates/*/tests/**/*.rs")


def doors_from(paths, read) -> list:
    """The network doors of the Rust sources among `paths` (`DOOR_SOURCES`), each read with
    `read(path)` (None for a path the tree does not hold). The doors are the tree's whose dispatch
    script is planned: a plan of a commit, the index or a checkout reads that tree's tests, or a
    lane would be planned against a test it does not run."""
    matchers = [git_tree.glob_regex(p) for p in DOOR_SOURCES]
    texts = {}
    for path in paths:
        if any(m.fullmatch(path) for m in matchers):
            text = read(path)
            if text is not None and fixtures.NETWORK_CALL in text:
                texts[path] = text
    return fixtures.doors_in(texts)


def tree_doors(tree) -> list:
    """`doors_from` a `git_tree` tree (a commit's `GitTree`, a checkout's `WorkTree`)."""
    return doors_from(tree.paths(), tree.text)


def checkout_doors() -> list:
    """The network doors of this checkout's tracked crates (run from the repository root, as
    `main` is)."""
    return tree_doors(git_tree.WorkTree(Path(".")))


def lane_asks(text: str, commands: dict[str, list[str]],
              packages_by_lane: dict[str, list[str]] | None = None,
              tools_by_lane: dict[str, list[str]] | None = None,
              *, doors, modules_by_lane: dict[str, list[str]] | None = None) -> dict[str, Asks]:
    """What each lane asks of a machine, read from its function, the census, the tables and the
    network doors of the tests it runs."""
    out: dict[str, Asks] = {}
    for lane, body in lane_bodies(text).items():
        needs = set(commands.get(lane, []))
        packages: set[str] = set((packages_by_lane or {}).get(lane, []))
        tools: set[str] = set((tools_by_lane or {}).get(lane, []))
        for flag in census.armings(body):
            if flag not in census.ROWS:
                # A tree read beside this one (a base, an older commit's digest) may arm a flag
                # this census has since dropped: what it asks is not this reader's to name, so the
                # arming itself is the need, which no machine provides and no other unit holds.
                needs.add(f"{flag} (armed, and no row of armed_oracle_census.py names its oracles)")
                continue
            progs, pkgs = census.requirements(flag)
            needs.update(progs)
            packages.update(pkgs)
        if KCONFIG_PROVISIONER.search(body):
            tools.add(KCONFIG_TOOL)
        # The read-only checkout of Layer Ero (`RO_TREE_SANDBOX`) is a bwrap user namespace on
        # a machine without sudo, a subset of what the netns sandbox capability tests, so a
        # machine that passes that test can mount it.
        sandboxed = (SANDBOX in body or RO_TREE_SANDBOX in body or OFFLINE_BUILD_SANDBOX in body
                     or network_lane(body, doors) or GUARDED_TEST.search(body) is not None
                     or any(script in body for script in GUARDED_SCRIPTS))
        caps = [SANDBOX_CAPABILITY] if sandboxed else []
        modules = sorted((modules_by_lane or {}).get(lane, []))
        out[lane] = Asks(sorted(needs), sorted(packages), caps, sorted(tools), modules)
    return out


def planner_asks(text: str, *, doors) -> dict[str, Asks]:
    """`lane_asks` under the planner's own tables, as `plan` reads them: what any other reader of
    what a lane asks asks, so a table the planner gains is in its reading too."""
    return lane_asks(text, lane_commands(), LANE_PACKAGES, LANE_TOOLS, doors=doors, modules_by_lane=LANE_MODULES)


@dataclass
class Hosted:
    """What the hosted job does for one lane: the provisioning lines before it, each with its
    env, and the env the lane runs under."""

    env: dict[str, str]
    prep: list[tuple[dict[str, str], list[str]]] = field(default_factory=list)
    # The job runs in the build image (its `container:` is `IMAGE_CONTAINER`).
    image: bool = False


def _carried(env: dict) -> dict[str, str]:
    """The keys of a hosted env a unit carries (see the docstring), as strings."""
    def text(value: object) -> str:
        # YAML reads `true` as a bool; the runner hands the step the word it was written as.
        return str(value).lower() if isinstance(value, bool) else str(value)

    out = {
        str(k): text(v)
        for k, v in env.items()
        if not str(k).startswith(BUILD_TUNING_PREFIX) and str(k) not in HOSTED_ONLY and "${{" not in text(v)
    }
    for k, v in env.items():
        if "${{" in text(v) and "matrix." in text(v):
            out.pop(str(k) + "S", None)
    return out


def hosted_runs(workflows: dict | list[dict]) -> dict[str, Hosted]:
    """Each lane of the workflows (one, or `HOSTED_WORKFLOWS` read in order) and what its
    job does for it. A lane run by more than one job (a part each) is run whole: the env
    keys those jobs agree on, and every provisioning line any of them runs before it, in
    order. Each job reads the top-level env of its own workflow. A lane run in the build
    image by one job and on the runner by another is refused (ValueError)."""
    found: dict[str, list[Hosted]] = {}
    produced = _artifact_provisioning(workflows)
    for workflow in workflows if isinstance(workflows, list) else [workflows]:
        top = workflow.get("env") or {}
        for job in (workflow.get("jobs") or {}).values():
            job_env = job.get("env") or {}
            in_image = IMAGE_CONTAINER in str(job.get("container") or "")
            prep: list[tuple[dict[str, str], list[str]]] = []
            for step in job.get("steps") or []:
                taken = _artifact_named(step, "actions/download-artifact")
                if taken is not None:
                    # A job that takes another job's run artifact takes what that job built for
                    # it: a unit has no artifact to download, so it provisions as the producer
                    # did before publishing it.
                    for p in produced.get(taken, []):
                        if p not in prep:
                            prep.append(p)
                    continue
                env = _carried({**top, **job_env, **(step.get("env") or {})})
                for raw in (step.get("run") or "").splitlines():
                    line = raw.strip()
                    if not line or line.startswith("#"):
                        continue
                    m = PREP.match(line)
                    if m:
                        prep.append((env, [m.group(1), *m.group(2).split()]))
                        continue
                    m = LANE.match(line)
                    if m:
                        found.setdefault(m.group(1), []).append(Hosted(env, list(prep), in_image))
    merged: dict[str, Hosted] = {}
    for lane, runs in found.items():
        env = {k: v for k, v in runs[0].env.items() if all(r.env.get(k) == v for r in runs[1:])}
        prep: list[tuple[dict[str, str], list[str]]] = []
        for run in runs:
            for p in run.prep:
                if p not in prep:
                    prep.append(p)
        places = {r.image for r in runs}
        if len(places) > 1:
            raise ValueError(f"lane {lane} runs in the build image in one hosted job and on the "
                             "runner in another; a unit runs in one of them")
        merged[lane] = Hosted(env, prep, places.pop())
    return merged


def tool_list(bx: str, tool: str, key: str) -> list[str] | None:
    """The strings of the list `key` of the tool's table in the text of bx.toml (`[tools.<tool>]`, or the Linux
    platform's in the form of platform tables: `wz_config.tool_table_text`), `None` when it has no such table. bx's own reader takes every value on one line, so the one line is read here
    too."""
    table = wz_config.tool_table_text(bx, tool)
    if table is None:
        return None
    line = re.search(rf"(?m)^{re.escape(key)}\s*=\s*\[(.*)\]\s*$", table)
    return re.findall(r'"([^"]*)"', line.group(1)) if line else []


def tool_needed_by(bx: str, tool: str) -> list[str] | None:
    """The `needed_by` strings of `[tools.<tool>]` (`tool_list`)."""
    return tool_list(bx, tool, "needed_by")


def asked_tool_findings(units: list[dict], bx: str) -> list[str]:
    """Where a unit's `tools` and bx.toml part: a tool a unit asks by name that has no table, which
    no machine can be given, and a Kconfig tool whose `packages` lack what its askers ask it for
    (`KCONFIG_TOOL_PACKAGES`), so a machine holding it need not be able to make their venv."""
    askers: dict[str, list[str]] = {}
    for u in units:
        for tool in u.get("tools", []):
            askers.setdefault(tool, []).append(u["name"])
    found: list[str] = []
    for tool, names in sorted(askers.items()):
        packages = tool_list(bx, tool, "packages")
        if packages is None:
            found.append(f"unit(s) {', '.join(names)} ask tool {tool}, and {BX_TOML} has no "
                         f"[tools.{tool}]")
        elif tool == KCONFIG_TOOL:
            lacking = [p for p in KCONFIG_TOOL_PACKAGES if p not in packages]
            if lacking:
                found.append(f"unit(s) {', '.join(names)} ask tool {tool} for the venv they provision, "
                             f"and the packages of [tools.{tool}] of {BX_TOML} lack {', '.join(lacking)}")
    return found


def upstream_fixtures(decl: str) -> set[str]:
    """The fixtures of the declaration `decl` whose recipe, or that of one they require, is a
    script of `UPSTREAM_RUST_PREP`."""
    declared = fixtures.parse(decl)

    def builds(name: str) -> bool:
        fx = declared[name]
        return any(word in UPSTREAM_RUST_PREP for word in fx.recipe) or any(map(builds, fx.requires))

    return {name for name in declared if builds(name)}


def fixture_lanes(runci: str, names: set[str]) -> set[str]:
    """The lanes whose function asks for a fixture of `names` (`_runci_fixture <name>`)."""
    return {lane for lane, body in lane_bodies(runci).items()
            if any(name in names for name in FIXTURE_ASK.findall(body))}


def upstream_rust_findings(hosted: dict[str, Hosted], needed_by: list[str] | None,
                           asking: set[str]) -> list[str]:
    """Where the `needed_by` of the upstream Rust tool and the lanes that build an upstream oracle
    part: a lane whose hosted job runs a line of `UPSTREAM_RUST_PREP` before it, or one of
    `asking`, which make a fixture by such a line themselves (`fixture_lanes`), and whose unit
    holds none of the strings, and a string that no such lane's unit holds."""
    tool = f"[tools.{UPSTREAM_RUST_TOOL}] of {BX_TOML}"
    if needed_by is None:
        return [f"there is no {tool}, so no machine is given the release the upstream oracles build with"]
    building = {
        lane: " ".join(unit(lane, Asks())["argv"])
        for lane, h in hosted.items()
        if lane in asking or any(argv[0] in UPSTREAM_RUST_PREP for _, argv in h.prep)
    }
    found = [
        f"lane {lane} builds an upstream oracle, and no needed_by string of {tool} "
        f"is in its unit's argv ({argv})"
        for lane, argv in sorted(building.items())
        if not any(s in argv for s in needed_by)
    ]
    found += [
        f"needed_by string {s!r} of {tool} is in the unit of no lane that builds an upstream oracle"
        for s in needed_by
        if not any(s in argv for argv in building.values())
    ]
    return found


def _artifact_named(step: dict, action: str) -> str | None:
    """The artifact name a step that `uses` `action` (any version) names, else `None`."""
    uses = step.get("uses") or ""
    if uses.split("@", 1)[0] != action:
        return None
    name = (step.get("with") or {}).get("name")
    return str(name) if name is not None else None


def _artifact_provisioning(
    workflows: dict | list[dict],
) -> dict[str, list[tuple[dict[str, str], list[str]]]]:
    """For each run artifact a job publishes (`actions/upload-artifact`), the provisioning lines
    that job runs before the step that publishes it, under that job's env."""
    produced: dict[str, list[tuple[dict[str, str], list[str]]]] = {}
    for workflow in workflows if isinstance(workflows, list) else [workflows]:
        top = workflow.get("env") or {}
        for job in (workflow.get("jobs") or {}).values():
            job_env = job.get("env") or {}
            prep: list[tuple[dict[str, str], list[str]]] = []
            for step in job.get("steps") or []:
                name = _artifact_named(step, "actions/upload-artifact")
                if name is not None:
                    produced.setdefault(name, [])
                    for p in prep:
                        if p not in produced[name]:
                            produced[name].append(p)
                    continue
                env = _carried({**top, **job_env, **(step.get("env") or {})})
                for raw in (step.get("run") or "").splitlines():
                    m = PREP.match(raw.strip())
                    if m:
                        prep.append((env, [m.group(1), *m.group(2).split()]))
    return produced


def read_workflows() -> list[dict]:
    import yaml  # the gates that read ci.yml use PyYAML too

    return [yaml.safe_load(path.read_text(encoding="utf-8")) for path in HOSTED_WORKFLOWS]


def _part_lines(lane: str, argv: list[str]) -> list[list[str]]:
    """The words of each line `argv` lists a part of `lane` on, the part's name first (see the
    docstring for what is refused)."""
    shown = " ".join(argv)
    done = subprocess.run(argv, capture_output=True, text=True, check=False)
    if done.returncode != 0:
        said = (done.stderr or done.stdout).strip()
        raise ValueError(f"lane {lane}: `{shown}` failed (rc={done.returncode}): {said}")
    lines = [line.split() for line in done.stdout.splitlines() if line.strip()]
    names = [words[0] for words in lines]
    if not names:
        raise ValueError(f"lane {lane}: `{shown}` lists no part, and a lane with none is not planned")
    twice = sorted({n for n in names if names.count(n) > 1})
    if twice:
        raise ValueError(f"lane {lane}: `{shown}` names part(s) twice: {', '.join(twice)}")
    bad = [n for n in names if not PART_NAME.match(n)]
    if bad:
        raise ValueError(f"lane {lane}: `{shown}` names part(s) a unit cannot carry: {', '.join(bad)}")
    return lines


def read_parts(lane: str, argv: list[str]) -> list[str]:
    """The names of the parts `argv` lists for `lane`, in its order."""
    return [words[0] for words in _part_lines(lane, argv)]


def read_sized_parts(lane: str, argv: list[str]) -> tuple[list[str], dict[str, int]]:
    """The parts of a lane of `PRODUCT_PARTED` in its lister's order, and the GB of each that the
    second word of its line names (`formal_units.py parts`). ValueError for a second word that is
    no whole GB."""
    lines = _part_lines(lane, argv)
    mem: dict[str, int] = {}
    for words in lines:
        if len(words) > 1:
            if not re.fullmatch("[1-9][0-9]*", words[1]):
                raise ValueError(f"lane {lane}: `{' '.join(argv)}` gives part {words[0]} the memory "
                                 f"{words[1]!r}, which is no whole GB")
            mem[words[0]] = int(words[1])
    return [words[0] for words in lines], mem


def part_resources(declared: tuple[int, int] | None, mem_gb: int | None) -> tuple[int, int] | None:
    """What a part is granted of its lane's declared (parallelism, mem_gb): its own `mem_gb` where
    its product says one. A part of a lane that declares none is given none: bx grants that lane's
    units by what it learned, and a memory alone would leave their cores to it."""
    if declared is None or mem_gb is None:
        return declared
    return declared[0], mem_gb


def leg_statements(body: str) -> list[tuple[int, int, str, list[str]]]:
    """Each `_runci_leg` statement of a lane body, in order: its first and last line (indexes of
    `body.split("\n")`), its name and the legs its `--after` names. A statement runs on over the
    lines that end in a backslash, as bash joins them."""
    lines = body.split("\n")
    out: list[tuple[int, int, str, list[str]]] = []
    i = 0
    while i < len(lines):
        if not _LEG_START.match(lines[i]):
            i += 1
            continue
        j = i
        while lines[j].rstrip().endswith("\\") and j + 1 < len(lines):
            j += 1
        words = " ".join(line.rstrip().rstrip("\\") for line in lines[i:j + 1]).split()
        name = words[1] if len(words) > 1 else ""
        deps = [d for d in words[3].split(",") if d] if len(words) > 3 and words[2] == "--after" else []
        out.append((i, j, name, deps))
        i = j + 1
    return out


def leg_parts(body: str) -> dict[str, list[str]]:
    """The parts of a ledger lane: the legs joined by `--after` (a leg and every leg it leans on,
    transitively, either way), each part named by its first leg, in the order written. A part
    holds everything any of its legs needs, so it runs alone as the whole lane would run it."""
    legs = leg_statements(body)
    parent: dict[str, str] = {}

    def find(x: str) -> str:
        while parent[x] != x:
            parent[x] = parent[parent[x]]
            x = parent[x]
        return x

    for _, _, name, deps in legs:
        parent.setdefault(name, name)
        for d in deps:
            if d in parent:
                a, b = find(name), find(d)
                if a != b:
                    parent[a] = b
    parts: dict[str, list[str]] = {}
    named: dict[str, str] = {}
    for _, _, name, _ in legs:
        root = find(name)
        first = named.setdefault(root, name)
        members = parts.setdefault(first, [])
        if name not in members:
            members.append(name)
    return parts


def part_legs(body: str, part: str) -> str:
    """The legs of `part` of the lane whose body is `body`, space-separated, as the lane's ledger
    reads them from its environment (the part key with `PART_LEGS_SUFFIX`). ValueError when the
    body has no such part."""
    parts = leg_parts(body)
    if part not in parts:
        raise ValueError(f"no part {part} among the legs of the lane")
    return " ".join(parts[part])


def leg_slice(body: str, part: str) -> str:
    """The lane body with every leg statement of another part taken out: what a run of `part`
    executes, since the ledger neither runs nor counts those legs, and so what its key reads.
    ValueError when the body has no such part."""
    parts = leg_parts(body)
    if part not in parts:
        raise ValueError(f"no part {part} among the legs of the lane")
    keep = set(parts[part])
    drop: set[int] = set()
    for i, j, name, _ in leg_statements(body):
        if name not in keep:
            drop.update(range(i, j + 1))
    return "\n".join(line for n, line in enumerate(body.split("\n")) if n not in drop)


def read_leg_weights(text: str) -> dict[str, float]:
    """`<leg> <seconds>` a line, as `test_sets.py --timed <lane> --tier <tier>` prints a lane's
    record; a blank line or one starting `#` is prose. ValueError on any other line."""
    weights: dict[str, float] = {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        words = line.split()
        try:
            seconds = float(words[1]) if len(words) == 2 else -1.0
        except ValueError:
            seconds = -1.0
        if seconds < 0:
            raise ValueError(f"weights line {number} is not <leg> <seconds>: {line!r}")
        weights[words[0]] = seconds
    return weights


def leg_partition_findings(declared: list[str], shards: list[list[str]]) -> list[str]:
    """What keeps `shards` from being a partition of the legs a lane declares: a leg no shard runs,
    a leg two shards (or one, twice) run, a leg no statement declares, an empty shard."""
    found: list[str] = []
    seen: dict[str, int] = {}
    for k, legs in enumerate(shards):
        if not legs:
            found.append(f"shard {k} holds no leg")
        for leg in legs:
            if leg in seen:
                found.append(f"the leg {leg} is in shard {seen[leg]} and again in shard {k}")
            seen.setdefault(leg, k)
    known = set(declared)
    found += [f"the leg {leg} is in no shard" for leg in dict.fromkeys(declared) if leg not in seen]
    found += [f"the leg {leg} of shard {seen[leg]} is declared by no statement" for leg in seen if leg not in known]
    return found


def leg_shards(body: str, shards: int, weights: dict[str, float] | None = None) -> list[list[str]]:
    """The legs of a ledger lane dealt into `shards` shards, a hosted job each: every part
    (`leg_parts`) whole, the heaviest first, each to the least loaded shard, a tie to the lower one.
    A part weighs the seconds of its legs (`weights`); a leg with none weighs the median of the legs
    that have one, or 1 when none has. The weights decide the balance and never which legs run:
    ValueError unless the shards together hold every leg the body declares, each exactly once
    (`leg_partition_findings`), or when there are fewer parts than shards."""
    parts = leg_parts(body)
    if shards < 1 or shards > len(parts):
        raise ValueError(f"{shards} shard(s) of a lane of {len(parts)} part(s): a shard holds at least one part")
    given = weights or {}
    known = sorted(given.values())
    if known:
        middle = len(known) // 2
        median = known[middle] if len(known) % 2 else (known[middle - 1] + known[middle]) / 2
    else:
        median = 1.0
    cost = {name: sum(given.get(leg, median) for leg in legs) for name, legs in parts.items()}
    order = {name: i for i, name in enumerate(parts)}
    dealt: list[list[str]] = [[] for _ in range(shards)]
    load = [0.0] * shards
    for name in sorted(parts, key=lambda n: (-cost[n], order[n])):
        k = min(range(shards), key=lambda i: (load[i], i))
        dealt[k] += parts[name]
        load[k] += cost[name]
    found = leg_partition_findings([name for _, _, name, _ in leg_statements(body)], dealt)
    if found:
        raise ValueError("the shards are no partition of the lane's legs: " + "; ".join(found))
    return dealt


def unit(lane: str, asks: Asks, part: str | None = None, resources: tuple[int, int] | None = None,
         image: dict | None = None) -> dict:
    """One plan line, of the whole lane or of one part of it. A requirement field is written
    only when it names something: bx reads an absent field as nothing asked. `resources` is the
    lane's declared (parallelism, mem_gb) (`lane_decl`, `resources`), which bx grants the unit;
    absent, bx gives it its defaults and what it learned. `image` is the tree's `[image]`
    (`tree_image`) for a lane whose hosted job runs in the build image; absent, the unit takes its
    platform's (see the docstring)."""
    argv = ["python3", "scripts/lib/runci_plan.py", "--layer", lane]
    if part is not None:
        argv += ["--part", part]
    u: dict = {
        "name": lane if part is None else f"{lane}:{part}",
        "argv": argv,
        "exclusive": [EXCLUSIVE],
    }
    for key in ("needs", "packages", "capabilities", "tools", "modules"):
        if getattr(asks, key):
            u[key] = list(getattr(asks, key))
    if resources is not None:
        u["parallelism"], u["mem_gb"] = resources
    if image is not None:
        u["image"] = image
    return u


def lane_resources(decl: str) -> dict[str, tuple[int, int]]:
    """The (parallelism, mem_gb) each lane of the declaration text `decl` declares; a lane whose
    entry does not read declares none."""
    entries, _ = lane_decl.parse(decl)
    return {e.id: e.resources for e in entries if e.resources is not None}


def plan(
    text: str,
    only: list[str] | None,
    hosted: dict[str, Hosted],
    commands: dict[str, list[str]] | None = None,
    packages_by_lane: dict[str, list[str]] | None = None,
    parted: dict[str, tuple[str, list[str]]] | None = None,
    parts: dict[str, list[str]] | None = None,
    tools_by_lane: dict[str, list[str]] | None = None,
    *,
    doors: list,
    modules_by_lane: dict[str, list[str]] | None = None,
    resources_by_lane: dict[str, tuple[int, int]] | None = None,
    mem_by_part: dict[str, dict[str, int]] | None = None,
    image: dict | None = None,
) -> list[dict]:
    """The units. Raises on a lane the workflow does not run: its unit would have nothing to
    say how the hosted job runs it (`unwired_lane_lint.py` holds the same set). Raises too on
    a `commands`, `packages_by_lane`, `tools_by_lane`, `modules_by_lane` or `parted` entry for a
    lane the table no longer has, which would ask nothing of anyone, and on a parted lane whose parts cannot be
    planned (`read_parts`) or whose function never reads its key. Their defaults are the tables
    above. `parts` holds
    the parts a caller already read (`read_parts`) for a lane of `parted`, which its lister then
    does not list again. `doors` are the network doors of the tree `text` is read from
    (`tree_doors`, `doors_from`): no default, since a checkout's would plan another tree's lanes.
    `resources_by_lane` is what the tree's declaration gives each lane's units (`lane_resources`);
    none when it is not given. `mem_by_part` is the GB of the parts of each lane of `parts` whose
    product says them, which take the place of the lane's (`part_resources`); a lane this function
    lists itself is read with them. `image` is the tree's `[image]` (`tree_image`), which the unit of a
    lane whose hosted job runs in the build image names; a plan with such a lane and no `image`
    is refused."""
    commands = lane_commands() if commands is None else commands
    packages_by_lane = LANE_PACKAGES if packages_by_lane is None else packages_by_lane
    tools_by_lane = LANE_TOOLS if tools_by_lane is None else tools_by_lane
    modules_by_lane = LANE_MODULES if modules_by_lane is None else modules_by_lane
    parted = PARTED_LANES if parted is None else parted
    ids = lanes(text)
    if only is not None:
        unknown = [o for o in only if o not in ids]
        if unknown:
            raise ValueError(f"--only names no lane: {', '.join(unknown)}")
        ids = [i for i in ids if i in only]
    unwired = [i for i in ids if i not in hosted]
    if unwired:
        raise ValueError(f"lane(s) no step of {' or '.join(map(str, HOSTED_WORKFLOWS))} runs: "
                         f"{', '.join(unwired)}")
    tables = set(commands) | set(packages_by_lane) | set(tools_by_lane) | set(modules_by_lane) | set(parted)
    stale = sorted(tables - set(lanes(text)))
    if stale:
        raise ValueError(f"a lane table of this planner names lane(s) the dispatch table no longer "
                         f"has: {', '.join(stale)}")
    bodies = lane_bodies(text)
    deaf = sorted(lane for lane, (key, _) in parted.items() if f"${{{key}" not in bodies[lane])
    if deaf:
        raise ValueError(f"lane(s) whose function never reads its part key, so that every part's unit "
                         f"would run the whole lane: {', '.join(deaf)}")
    imaged = [i for i in ids if hosted[i].image]
    if imaged and image is None:
        raise ValueError(f"lane(s) whose hosted job runs in the build image, and the tree declares "
                         f"no [image] for their units to name: {', '.join(imaged)}")
    asks = lane_asks(text, commands, packages_by_lane, tools_by_lane, doors=doors,
                     modules_by_lane=modules_by_lane)
    units: list[dict] = []
    for i in ids:
        resources = (resources_by_lane or {}).get(i)
        named = image if hosted[i].image else None
        if i in parted:
            listed, mem = (parts or {}).get(i), (mem_by_part or {}).get(i, {})
            if listed is None:
                argv = parted[i][1]
                listed, mem = read_sized_parts(i, argv) if i in PRODUCT_PARTED else (read_parts(i, argv), {})
            units += [unit(i, asks[i], part, part_resources(resources, mem.get(part)), named) for part in listed]
        else:
            units.append(unit(i, asks[i], None, resources, named))
    unnamed = [u["name"] for u in units
               if len(u["name"]) > UNIT_NAME_MAX or not UNIT_NAME.fullmatch(u["name"])]
    if unnamed:
        raise ValueError(f"unit(s) bx cannot name (at most {UNIT_NAME_MAX} of A-Z a-z 0-9 _ - . :): "
                         f"{', '.join(unnamed)}")
    return units


def tests_key(lane: str) -> str:
    """The key a lane is handed the tests a change moves in: its part key (`WZ_<LANE>_PART`, as
    every lane of `PARTED_LANES` names it) and `_TESTS`. `scripts/lib/guarded-test.sh` reads it
    under the layer a leg runs in (`test_legs.tests_key`)."""
    return f"WZ_{lane.upper()}_PART{TESTS_SUFFIX}"


def narrowing_env(lane: str, tests: list[str] | None) -> dict[str, str]:
    """The environment that hands `lane` the tests `tests` names, one line each under
    `tests_key`; none for no tests. ValueError for a filter not `<package>|<target>|<prefix>`."""
    for t in tests or ():
        fields = t.split("|")
        if len(fields) != 3 or not all(fields[:2]):
            raise ValueError(f"--tests takes <package>|<target>|<prefix>, not {t!r}")
    return {tests_key(lane): "\n".join(tests)} if tests else {}


def run_lane(lane: str, hosted: dict[str, Hosted], part: str | None = None,
             tests: list[str] | None = None, legs: list[str] | None = None,
             call: Callable[[str, list[str], dict[str, str]], int] | None = None) -> int:
    """Do for `lane` what its hosted job does (the docstring's two steps), for one part of it
    when `part` is given, and of its guarded legs only the tests `tests` names when it is
    given (`<package>|<target>|<module path prefix>` each, as `lane_digest.py --tests` prints).
    `legs` are the legs of a part of a ledger lane that the caller cut itself, and `call` runs the
    lane in place of `call_saying`."""
    if lane not in hosted:
        print(f"runci_plan: no step of {' or '.join(map(str, HOSTED_WORKFLOWS))} runs lane {lane}",
              file=sys.stderr)
        return 2
    if part is not None and lane not in PARTED_LANES:
        print(f"runci_plan: lane {lane} is not one of PARTED_LANES; it has no part to run", file=sys.stderr)
        return 2
    h = hosted[lane]
    base = dict(os.environ)
    lane_env = dict(h.env)
    # A narrowing left in the caller's environment would narrow a run that was not asked to be.
    base.pop(tests_key(lane), None)
    lane_env.pop(tests_key(lane), None)
    try:
        lane_env.update(narrowing_env(lane, tests))
    except ValueError as err:
        print(f"runci_plan: {err}", file=sys.stderr)
        return 2
    if lane in PARTED_LANES:
        # A key left in the caller's environment would cut the whole lane down to a part.
        key = PARTED_LANES[lane][0]
        keys = (key, key + PART_LEGS_SUFFIX) if lane in LEG_PARTED else (key,)
        for k in keys:
            base.pop(k, None)
            lane_env.pop(k, None)
        if part is not None:
            lane_env[key] = part
        if part is not None and lane in LEG_PARTED:
            try:
                lane_env[key + PART_LEGS_SUFFIX] = " ".join(legs) if legs else part_legs(
                    lane_bodies(RUNCI.read_text(encoding="utf-8")).get(lane, ""), part)
            except ValueError as err:
                print(f"runci_plan: lane {lane}: {err}", file=sys.stderr)
                return 2
    rc = provision(lane, h, base)
    if rc != 0:
        return rc
    print(f"runci_plan: {lane}: env {' '.join(f'{k}={v}' for k, v in sorted(lane_env.items()))}", flush=True)
    return (call or call_saying)(lane, ["bash", str(RUNCI), "--layer", lane], {**base, **lane_env})


def provision(lane: str, h: Hosted, base: dict[str, str]) -> int:
    """Run what the hosted job of `lane` provisions before it, in the environment `base`: 0, or how the first that failed
    ended."""
    for env, argv in h.prep:
        shown = " ".join([*(f"{k}={v}" for k, v in env.items() if k not in base or base[k] != v), "bash", *argv])
        print(f"runci_plan: {lane}: provisioning as the hosted job does: {shown}", flush=True)
        rc = subprocess.call(["bash", *argv], env={**base, **env})
        if rc != 0:
            print(f"runci_plan: {lane}: provisioning failed (rc={rc}): bash {' '.join(argv)}", file=sys.stderr)
            return rc
    return 0


def call_feeding(argv: list[str], env: dict[str, str], feed: Callable[[str], None]) -> int:
    """Run `argv`, what it prints passed on as it comes and given to `feed` line by line; how it ended."""
    sys.stdout.flush()
    with subprocess.Popen(argv, env=env, stdout=subprocess.PIPE) as child:
        assert child.stdout is not None
        for line in child.stdout:
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
            feed(line.decode("utf-8", "replace"))
    return child.returncode


def call_saying(lane: str, argv: list[str], env: dict[str, str]) -> int:
    """Run `argv`, and after a red say why in the last line
    (`leg_words.RedReader`): bx keeps the last line of a unit judged after a landing, and that of
    `run-ci.sh` names a file of the machine it ran on."""
    red = leg_words.RedReader(lane)
    code = call_feeding(argv, env, red.feed)
    if code != 0:
        print(f"runci_plan: {lane} is red: {red.said() or f'exit {code}, and it printed nothing'}", flush=True)
    return code


def selftest() -> int:
    table = (
        "layer_a_x() {\n    WZ_PROTOC_REQUIRE=1 cargo test -p x\n}\n"
        "layer_c1_y() {\n    local part=\"${WZ_C1_PART:-}\"\n    runner=(bash \"$PWD/scripts/lib/netns-sandbox.sh\")\n}\n"
        "run_layer A layer_a_x || overall=1\n"
        "# run_layer Z layer_z_in_a_comment || overall=1\n"
        "    run_layer Y layer_y_indented || overall=1\n"
        "run_layer C1 layer_c1_y || overall=1\n"
    )
    workflow = {
        "env": {"WZ_DECLINED_EXPECT": "", "CARGO_INCREMENTAL": "0", "RUST_BACKTRACE": 1},
        "jobs": {
            "interop": {
                "env": {"WZ_PICO_REQUIRE": "1"},
                "steps": [
                    {"run": "bash scripts/build-zenohd.sh", "env": {"ZENOHD_SHM": "1"},
                     "if": "steps.c.outputs.cache-hit != 'true'"},
                    {"run": "# bash scripts/build-in-a-comment.sh\nbash scripts/run-ci.sh --layer A"},
                    {"run": "bash scripts/lib/apt-install.sh libsnappy-dev \\\n    valgrind"},
                    {"run": "bash scripts/install-zenoh-c-arm.sh unstable\nsudo apt-get install -y x"},
                    {"run": "bash scripts/run-ci.sh --layer C1", "env": {"WZ_C1_REQUIRE": True}},
                ],
            },
            "legs": {
                "strategy": {"matrix": {"shard": [0, 1]}},
                "env": {"WZ_LEGS_SHARD": "${{ matrix.shard }}", "WZ_LEGS_SHARDS": "2", "WZ_PART": "one"},
                "steps": [{"run": "bash scripts/run-ci.sh --layer C1", "env": {"GH_TOKEN": "${{ secrets.T }}"}}],
            },
        },
    }
    hosted = hosted_runs(workflow)
    commands = {"A": ["gh"]}
    packages = {"A": ["python3-venv"]}
    cases = 0
    got = [u["name"] for u in plan(table, None, hosted, commands, {}, {}, tools_by_lane={}, modules_by_lane={},
                                   doors=())]
    assert got == ["A", "C1"], f"the table reads {got}, want ['A', 'C1'] (comment and indented lines are not lanes)"
    cases += 1
    u = plan(table, ["C1"], hosted, commands, {}, {}, tools_by_lane={}, modules_by_lane={}, doors=())[0]
    assert u["argv"] == ["python3", "scripts/lib/runci_plan.py", "--layer", "C1"], u
    assert u["exclusive"] == [EXCLUSIVE], u
    cases += 1
    a_unit, c1_unit = plan(table, None, hosted, commands, packages, {}, tools_by_lane={"A": [KCONFIG_TOOL]},
                           modules_by_lane={}, doors=())
    assert a_unit == {"name": "A", "argv": ["python3", "scripts/lib/runci_plan.py", "--layer", "A"],
                      "exclusive": [EXCLUSIVE], "needs": ["gh", "protoc"],
                      "packages": ["libprotobuf-dev", "python3-venv"], "tools": [KCONFIG_TOOL]}, (
        f"unit A is {a_unit}: its job-armed command, its arming's oracles from the census "
        f"(a program by name, a file by its package), the package and the tool the lane tables give it"
    )
    assert c1_unit == {"name": "C1", "argv": ["python3", "scripts/lib/runci_plan.py", "--layer", "C1"],
                       "exclusive": [EXCLUSIVE], "capabilities": [SANDBOX_CAPABILITY]}, (
        f"unit C1 is {c1_unit}: its function wraps a witness in the sandbox, and the apt step "
        f"of its job asks nothing (a job installs for all its lanes), nor another lane's package"
    )
    cases += 1
    for stale_commands, stale_packages, stale_tools, what in (
        ({"Gone": ["gh"]}, {}, {}, "a command"),
        ({}, {"Gone": ["python3-venv"]}, {}, "a package"),
        ({}, {}, {"Gone": [KCONFIG_TOOL]}, "a tool"),
    ):
        try:
            plan(table, None, hosted, stale_commands, stale_packages, {}, tools_by_lane=stale_tools,
                 modules_by_lane={}, doors=())
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"{what} for a lane the table lacks was planned instead of refused")
    # Red if a kernel module a lane's table row names is not asked of the machine its unit goes to,
    # or is asked of another lane's; or if a row for a lane the table lacks is planned.
    by_module = plan(table, None, hosted, {}, {}, {}, tools_by_lane={},
                     modules_by_lane={"C1": ["vsock_loopback"]}, doors=())
    assert [u.get("modules") for u in by_module] == [None, ["vsock_loopback"]], by_module
    cases += 1
    try:
        plan(table, None, hosted, {}, {}, {}, tools_by_lane={},
             modules_by_lane={"Gone": ["vsock_loopback"]}, doors=())
    except ValueError:
        cases += 1
    else:
        raise AssertionError("a module for a lane the table lacks was planned instead of refused")
    # A lane whose job takes another job's run artifact is provisioned as the producer was before
    # it published the artifact; a job that publishes nothing is not followed.
    carried = hosted_runs({
        "jobs": {
            "maker": {"steps": [
                {"run": "bash scripts/build-zenohd.sh", "env": {"ZENOHD_SHM": "1"}},
                {"uses": "actions/upload-artifact@v4", "with": {"name": "oracle"}},
                {"run": "bash scripts/build-after-the-publish.sh"},
            ]},
            "taker": {"steps": [
                {"uses": "actions/download-artifact@v4", "with": {"name": "oracle"}},
                {"uses": "actions/download-artifact@v4", "with": {"name": "nobody-publishes-this"}},
                {"run": "bash scripts/run-ci.sh --layer Q"},
            ]},
        },
    })
    assert carried["Q"].prep == [({"ZENOHD_SHM": "1"}, ["scripts/build-zenohd.sh"])], (
        f"the taker's lane provisions {carried['Q'].prep}, want the producer's build before its "
        f"publish and nothing after it"
    )
    cases += 1
    # Red if a unit whose hosted job runs in the build image does not name the tree's image, if a
    # unit whose job runs on the runner names one (it takes its platform's "none"), or if a lane
    # one job runs in the image and another on the runner is planned in either.
    in_image = {"container": "${{ " + IMAGE_CONTAINER + " }}",
                "steps": [{"run": "bash scripts/run-ci.sh --layer A"}]}
    on_runner = {"steps": [{"run": "bash scripts/run-ci.sh --layer C1"}]}
    bx_image = ('[platform.linux]\nimage = "none"\n\n[image]\nlock = "scripts/image/image.lock"\n'
                'select = ["noble", "build"]\nrepository = "images/x"\n')
    named = tree_image(bx_image)
    assert named == {"lock": "scripts/image/image.lock", "select": ["noble", "build"],
                     "repository": "images/x"}, named
    assert tree_image('[platform.linux]\nimage = "none"\n') is None
    placed = hosted_runs({"jobs": {"cost": in_image, "other": on_runner}})
    imaged, machine = plan(table, None, placed, {}, {}, {}, tools_by_lane={}, modules_by_lane={},
                           doors=(), image=named)
    assert imaged.get("image") == named and "image" not in machine, (imaged, machine)
    cases += 1
    try:
        plan(table, None, placed, {}, {}, {}, tools_by_lane={}, modules_by_lane={}, doors=())
    except ValueError:
        cases += 1
    else:
        raise AssertionError("a lane run in the build image was planned with no [image] to name")
    twice = {"steps": [{"run": "bash scripts/run-ci.sh --layer A"}]}
    try:
        hosted_runs({"jobs": {"cost": in_image, "again": twice}})
    except ValueError:
        cases += 1
    else:
        raise AssertionError("a lane run in the image by one job and on the runner by another "
                             "was planned instead of refused")
    merged = lane_commands()
    assert merged["C1cc"] == ["valgrind"] and merged["Q"] == ["arm-none-eabi-gcc", "qemu-system-arm"], merged
    assert not any("qemu-user" in p or "qemu-arm" == p for progs in merged.values() for p in progs), (
        "qemu-user is asked again, though no file of the tree runs a qemu user-mode emulator"
    )
    # The 32-bit lane's compiler mode is a package and not a program: every machine has `cc`, and
    # one without `gcc-multilib` fails the lane's own probe, so the unit has to ask for it.
    assert merged["C1p32"] == ["cc"] and "gcc-multilib" in LANE_PACKAGES["C1p32"], (
        merged.get("C1p32"), LANE_PACKAGES.get("C1p32"))
    cases += 1
    # Red if a lane that provisions the Kconfig interpreter is placed on a machine without its
    # venv, or a lane that only names the provisioner in a comment is held to one.
    kc_table = ("layer_k() {\n    bash scripts/provision-kconfiglib.sh || return 1\n}\n"
                "layer_l() {\n    _runci_leg kconfig -- bash scripts/provision-kconfiglib.sh\n}\n"
                "layer_m() {\n    # scripts/provision-kconfiglib.sh is not run here\n    true\n}\n"
                "run_layer K layer_k || overall=1\nrun_layer L layer_l || overall=1\n"
                "run_layer M layer_m || overall=1\n")
    kc = lane_asks(kc_table, {}, {"M": ["zlib1g-dev"]}, doors=())
    assert kc["K"].tools == [KCONFIG_TOOL] and kc["L"].tools == [KCONFIG_TOOL], (
        f"a lane that runs the provisioner asks the tools {kc['K'].tools} and {kc['L'].tools}")
    cases += 1
    # Red if a lane that provisions the interpreter asks the machine for its venv package itself:
    # the tool's entry carries it, and a class-D lane may ask a tool, not a package.
    assert kc["K"].packages == [] and kc["L"].packages == [], (
        f"a lane that runs the provisioner asks the packages {kc['K'].packages} and {kc['L'].packages}")
    assert kc["M"].packages == ["zlib1g-dev"] and kc["M"].tools == [], (
        f"a lane that names the provisioner in a comment asks {kc['M'].packages} and {kc['M'].tools}")
    cases += 1
    # Red if a tree that arms a flag this census no longer has cannot be read (an older commit's
    # unit, read for a comparison), or reads as one that arms nothing.
    gone = lane_asks("layer_g() {\n    WZ_GONE_PROBE_REQUIRE=1 cargo test -p x\n}\nrun_layer G layer_g || overall=1\n",
                     {}, doors=())
    assert "WZ_GONE_PROBE_REQUIRE" not in census.ROWS and any(
        n.startswith("WZ_GONE_PROBE_REQUIRE ") for n in gone["G"].needs), gone
    cases += 1
    # Red if a lane that provisions by another way loses the tool its table row gives it.
    by_table = lane_asks(kc_table, {}, {}, {"M": [KCONFIG_TOOL]}, doors=())
    assert by_table["M"].tools == [KCONFIG_TOOL] and by_table["K"].tools == [KCONFIG_TOOL], by_table
    cases += 1
    # Red if a reader of what a lane asks (the digest of its record, the lane gate) leaves out a
    # table of the planner, and so reads another unit than the one `bx` is given.
    tabled = sorted({*lane_commands(), *LANE_PACKAGES, *LANE_TOOLS, *LANE_MODULES})
    bare = "".join(f"layer_{n.lower()}() {{\n    true\n}}\n" for n in tabled)
    bare += "".join(f"run_layer {n} layer_{n.lower()} || overall=1\n" for n in tabled)
    asked = planner_asks(bare, doors=())
    hosted_bare = {n: Hosted({}) for n in tabled}
    planned = {u["name"]: u for u in plan(bare, None, hosted_bare, parted={}, doors=())}
    assert all(unit(n, asked[n]) == planned[n] for n in tabled), (asked, planned)
    cases += 1
    # Red if a lane that runs a test entering a network fixture is placed on a machine that cannot
    # make the test's stack, or a lane that runs none of them is held to one: the test is read
    # from how the lane selects it, its file, a name within the file, a library filter or the
    # test's own name, and a test of another crate or another name is not it.
    doors = [fixtures.NetworkDoor("multicast-loopback", "crates/aa/tests/it/files/pairs.rs", "a_pair_test"),
             fixtures.NetworkDoor("multicast-loopback", "crates/bb/src/host_group.rs", "a_group_test")]
    for body, runs in (
        ("    wz_test_args aa pairs\n    cargo test -p aa \"${WZ_TEST_ARGS[@]}\" -- --ignored\n", True),
        ("    wz_test_args aa pairs a_pair\n", True),
        ("    wz_test_args aa pairs another_test\n", False),
        ("    wz_test_args cc pairs\n", False),
        ("    cargo test -p aa -- --exact \"${WZ_TEST_PREFIX}a_pair_test\"\n", True),
        ("    cargo test -p bb --quiet \\\n        --lib host_group:: -- --ignored\n", True),
        ("    cargo test -p bb --lib host_group::tests::a_group -- --ignored\n", True),
        ("    cargo test -p bb --lib multicast:: -- --ignored\n", False),
        ("    cargo test -p aa --lib host_group:: -- --ignored\n", False),
    ):
        assert network_lane(body, doors) is runs, f"a lane running {body!r} runs a door's test: {not runs}"
        cases += 1
    net_asks = lane_asks("layer_n() {\n    wz_test_args aa pairs\n}\nrun_layer N layer_n || overall=1\n",
                         {}, {}, {}, doors=doors)
    assert net_asks["N"].capabilities == [SANDBOX_CAPABILITY], net_asks
    cases += 1
    # Red if a lane in the shape of Layer C1cc's, whose leg selects a file and then one test of it
    # by its exact name over continued lines, is not read as running the test whose door the
    # formatter wrapped over lines; or if the doors are not read from the tree whose dispatch
    # script is planned (a commit's), but from wherever the planner runs.
    door_rs = ("fn the_legs_hold() {\n    zenoh_c_oracle();\n    if wz_codegen_build::enter_network(\n"
               "        \"multicast-loopback\",\n        &wz_codegen_build::libtest_name!(\n"
               "            the_legs_hold\n        ),\n        &[],\n"
               "    ) == wz_codegen_build::NetworkRun::RanInChild\n    {\n        return;\n    }\n}\n")
    with git_tree.Fixture() as repo:
        rev = repo.commit({"crates/aa/tests/it/files/scouting.rs": door_rs,
                           # Outside DOOR_SOURCES: an example is no test a lane runs.
                           "crates/aa/examples/the_legs_hold.rs": door_rs.replace("the_legs_hold", "an_example"),
                           "crates/aa/src/lib.rs": "pub fn plain() {}\n"})
        read = tree_doors(git_tree.GitTree(repo.root, rev))
    c1cc_shape = (
        "layer_c() {\n    wz_test_args aa scouting\n"
        "    _runci_leg the-legs-hold --after capi-c.oracle-coop -- _runci_guarded_test \\\n"
        "        \"C the_legs_hold\" \\\n        cargo test -p aa \\\n"
        "        \"${WZ_TEST_ARGS[@]}\" -- --ignored --quiet \\\n        --test-threads=1 \\\n"
        "        --exact \"${WZ_TEST_PREFIX}the_legs_hold\"\n}\nrun_layer C layer_c || overall=1\n")
    assert [(d.path, d.test) for d in read] == [("crates/aa/tests/it/files/scouting.rs", "the_legs_hold")], (
        f"the commit's doors were read as {read}")
    shaped = lane_asks(c1cc_shape, {}, {}, {}, doors=read)
    assert shaped["C"].capabilities == [SANDBOX_CAPABILITY], shaped
    cases += 1
    # Red if a lane whose tests run in the isolated network, through a guarded leg of its own or a
    # script that runs one, is placed on a machine that cannot make the stack.
    guarded = lane_asks("layer_g() {\n    _runci_guarded_test \"G a\" cargo test -p aa\n}\n"
                        "layer_k() {\n    bash scripts/kit-lane.sh run\n}\n"
                        "layer_p() {\n    python3 scripts/lib/x.py --check\n}\n"
                        "run_layer G layer_g || overall=1\nrun_layer K layer_k || overall=1\n"
                        "run_layer P layer_p || overall=1\n", {}, {}, {}, doors=())
    assert [guarded[i].capabilities for i in "GKP"] == [[SANDBOX_CAPABILITY], [SANDBOX_CAPABILITY], []], guarded
    cases += 1
    # Red if a script that runs a guarded leg is missing from GUARDED_SCRIPTS: its lanes would be
    # placed on a machine that cannot make the stack its tests run in.
    sourcing = sorted(str(p) for p in Path("scripts").rglob("*.sh")
                      if str(p) not in (GUARDED_LIB, str(RUNCI))
                      and GUARDED_LIB.rsplit("/", 1)[1] in p.read_text(encoding="utf-8", errors="replace"))
    assert sourcing == sorted(GUARDED_SCRIPTS), f"scripts that source {GUARDED_LIB}: {sourcing}"
    cases += 1
    # Red if a reader of a plan can leave the doors out and be given none, or the planner's own
    # checkout's: the plan of a tree is then that tree's lanes asking for another tree's stacks.
    import inspect

    for planner in (lane_asks, plan, check_texts):
        door_param = inspect.signature(planner).parameters["doors"]
        assert door_param.default is inspect.Parameter.empty, f"{planner.__name__} defaults its doors"
        assert door_param.kind is inspect.Parameter.KEYWORD_ONLY, f"{planner.__name__} takes doors by place"
        cases += 1
    # Red if a unit asks a tool bx.toml has no table for, or the Kconfig tool's entry stops carrying
    # the venv package its askers ask it for, and `--check` says nothing.
    kc_units = [{"name": "K", "tools": [KCONFIG_TOOL]}, {"name": "L", "tools": [KCONFIG_TOOL]}, {"name": "M"}]
    carrying = f'[tools.{KCONFIG_TOOL}]\nversion = "1"\npackages = ["python3-venv"]\n\n[commands]\nx = "y"\n'
    assert asked_tool_findings(kc_units, carrying) == [], asked_tool_findings(kc_units, carrying)
    cases += 1
    bare = carrying.replace('packages = ["python3-venv"]\n', "")
    got = asked_tool_findings(kc_units, bare)
    assert len(got) == 1 and "K, L" in got[0] and "lack python3-venv" in got[0], got
    cases += 1
    got = asked_tool_findings(kc_units, "[commands]\nx = \"y\"\n")
    assert len(got) == 1 and f"has no [tools.{KCONFIG_TOOL}]" in got[0], got
    cases += 1
    assert asked_tool_findings([{"name": "M"}], "") == [], "a plan that asks no tool was refused"
    cases += 1

    def lister(source: str) -> dict[str, tuple[str, list[str]]]:
        return {"C1": ("WZ_C1_PART", [sys.executable, "-c", source])}

    a_unit, *c1_units = plan(table, None, hosted, commands, {},
                             lister("print('p1 x y'); print(); print('p.2 z')"), tools_by_lane={},
                             modules_by_lane={}, doors=())
    assert [u["name"] for u in c1_units] == ["C1:p1", "C1:p.2"], (
        f"lane C1 in parts plans {c1_units}: one unit a part, in the listing's order, a blank line none"
    )
    assert c1_units[1] == {"name": "C1:p.2",
                           "argv": ["python3", "scripts/lib/runci_plan.py", "--layer", "C1", "--part", "p.2"],
                           "exclusive": [EXCLUSIVE], "capabilities": [SANDBOX_CAPABILITY]}, (
        f"a part's unit is {c1_units[1]}: the lane's unit with the part on its argv"
    )
    assert a_unit["name"] == "A" and "--part" not in a_unit["argv"], a_unit
    cases += 1
    # Red if parts a caller already read are listed again (this lister fails), or not used.
    _, *given = plan(table, None, hosted, commands, {}, lister("import sys; sys.exit(3)"), {"C1": ["q1", "q2"]},
                     tools_by_lane={}, modules_by_lane={}, doors=())
    assert [u["name"] for u in given] == ["C1:q1", "C1:q2"], given
    cases += 1
    # Red if a body is not cut at the first column-0 brace after its own head, or a lane whose
    # function is missing gets another's body.
    bodies = lane_bodies("layer_b() {\n}\nlayer_a() {\n  x\n}\n}\nrun_layer A layer_a || overall=1\n"
                         "run_layer B layer_b || overall=1\nrun_layer C layer_c || overall=1\n")
    assert bodies == {"A": "  x\n", "B": "", "C": ""}, bodies
    cases += 1
    for source, what in (
        ("import sys; sys.exit(3)", "a listing that fails"),
        ("pass", "a listing of no part"),
        ("print('p1 x'); print('p1 y')", "a part listed twice"),
        ("print('p:1 x')", "a part name a unit cannot carry"),
        # Red if the plan holds a unit name bx's declaration check refuses (bx-fleet
        # `is_unit_name`): bx-provision then reads no unit of the set.
        ("print('p+1 x')", "a part name with a character bx refuses in a unit's"),
        (f"print('p' * {UNIT_NAME_MAX - 2})", "a unit name longer than bx carries"),
    ):
        try:
            plan(table, None, hosted, commands, {}, lister(source), tools_by_lane={}, modules_by_lane={},
                 doors=())
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"{what} was planned instead of refused")
    for parted, what in (
        ({"Gone": ("WZ_GONE_PART", [sys.executable, "-c", "print('p1 x')"])}, "a lane the table lacks"),
        ({"A": ("WZ_A_PART", [sys.executable, "-c", "print('p1 x')"])}, "a lane that never reads its key"),
    ):
        try:
            plan(table, None, hosted, commands, {}, parted, tools_by_lane={}, modules_by_lane={}, doors=())
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"parts of {what} were planned instead of refused")
    assert PARTED_LANES["Qzk"][0] == "WZ_QZK_PART", PARTED_LANES
    assert PARTED_LANES["Cmut"][0] == "WZ_CMUT_PART", PARTED_LANES
    assert PARTED_LANES["C1cs"][0] == "WZ_C1CS_PART", PARTED_LANES
    assert PARTED_LANES["Z8"][0] == "WZ_Z8_PART", PARTED_LANES
    assert PARTED_LANES["Z8c"][0] == "WZ_Z8C_PART", PARTED_LANES
    assert PARTED_LANES["C1bzr"][0] == "WZ_C1BZR_PART", PARTED_LANES
    assert PARTED_LANES["C1bz"][0] == "WZ_C1BZ_PART", PARTED_LANES
    cases += 1
    # Red if a lane's narrowing is handed under another key than its part key's, which the guarded
    # legs of the lane read (`test_legs.tests_key`), or a malformed filter is handed on.
    assert all(tests_key(lane) == key + TESTS_SUFFIX for lane, (key, _) in PARTED_LANES.items()), PARTED_LANES
    assert narrowing_env("C1mc", ["core|mods|files::t::", "core|it|"]) == {
        "WZ_C1MC_PART_TESTS": "core|mods|files::t::\ncore|it|"}, narrowing_env("C1mc", ["core|mods|files::t::"])
    assert narrowing_env("C1", None) == {} and narrowing_env("C1", []) == {}
    for bad in ("core|files::t::", "|mods|x::", "core||x::"):
        try:
            narrowing_env("C1", [bad])
        except ValueError:
            continue
        raise AssertionError(f"the filter {bad!r} was handed on instead of refused")
    cases += 1
    # Red if a lane parted by member is not parted by what it reads: its part would key the
    # whole lane, and every landing would document every member.
    assert set(CRATE_PARTED) <= set(INPUT_PARTED), CRATE_PARTED
    cases += 1
    # Red if a lane is parted by what it reads but has no lister (no unit would carry a part), or
    # by its legs too (the two would narrow one key twice).
    assert set(INPUT_PARTED) <= set(PARTED_LANES) and not set(INPUT_PARTED) & set(LEG_PARTED), INPUT_PARTED
    cases += 1
    # Red if a lane parted by its legs is not parted by what it reads (each part would key the whole
    # table), or is parted by member too (its part names a leg, not a crate).
    assert set(LEG_TABLE_PARTED) <= set(INPUT_PARTED) and not set(LEG_TABLE_PARTED) & set(CRATE_PARTED), \
        LEG_TABLE_PARTED
    cases += 1
    # Red if a lane parted by its builds is not parted by what it reads (a red unit would be judged
    # again with every other one's change), or is parted another way too (`_narrow` reads one).
    assert PARTED_LANES["Vasan"] == ("WZ_VASAN_PART", ["python3", "scripts/lib/verify_plan.py", "--parts", "asan"]), \
        PARTED_LANES["Vasan"]
    assert PARTED_LANES["Vmiri"] == ("WZ_VMIRI_PART", ["python3", "scripts/lib/verify_plan.py", "--parts", "miri"]), \
        PARTED_LANES["Vmiri"]
    assert set(VERIFY_PARTED) <= set(INPUT_PARTED), VERIFY_PARTED
    assert not set(VERIFY_PARTED) & {*CRATE_PARTED, *LEG_TABLE_PARTED, *PRODUCT_PARTED}, VERIFY_PARTED
    cases += 1
    # Red if a lister runs a build: the confined plan cannot write, and one such lister refuses
    # the plan of every lane.
    building = {lane: argv for lane, (_, argv) in PARTED_LANES.items() if any(b in argv for b in LISTER_BUILDS)}
    assert not building, building
    cases += 1
    # Red if the scopes are read out of their order or from the wrong key, or a table with no
    # scopes object is read as one with none.
    assert scope_parts('{"cargo_mutants_version": "1", "scopes": {"b-x": {}, "a-y": {}}}') == ["b-x", "a-y"]
    for bad in ('{"scopes": []}', "[]", '{"cargo_mutants_version": "1"}'):
        try:
            scope_parts(bad)
        except ValueError:
            pass
        else:
            raise AssertionError(f"{bad} was read as a table of scopes")
    cases += 1
    # A lane of the nightly workflow: wired by it alone, planned from its job there (the
    # tool installer before it, its own workflow's env, the matrix-chosen part dropped),
    # and the lanes of the first workflow are read as they were without it.
    nightly = {
        "env": {"WZ_DECLINED_EXPECT": ""},
        "jobs": {"mutants": {
            "env": {"WZ_N_PART": "${{ matrix.scope }}"},
            "steps": [{"run": "bash scripts/install-tool.sh"}, {"run": "bash scripts/run-ci.sh --layer N"}],
        }},
    }
    both = hosted_runs([workflow, nightly])
    assert both["N"] == Hosted({"WZ_DECLINED_EXPECT": ""}, [({"WZ_DECLINED_EXPECT": ""}, ["scripts/install-tool.sh"])]), (
        f"lane N of the nightly workflow is {both['N']}"
    )
    assert both["A"] == hosted["A"] and both["C1"] == hosted["C1"], "a second workflow changed the first one's lanes"
    # Red if a unit takes the hosted job's time budget: a whole run of the lane on a machine would
    # stop where the hosted job must, and the parts it left would never be timed.
    budgeted = hosted_runs({"jobs": {"verify": {"env": {"WZ_VERIFY_BUDGET_S": "60"}, "steps": [
        {"run": "bash scripts/install-tool.sh", "env": {"WZ_VERIFY_BUDGET_S": "60"}},
        {"run": "bash scripts/run-ci.sh --layer V", "env": {"WZ_VERIFY_BUDGET_S": "4200", "WZ_V_REQUIRE": "1"}}]}}})
    assert budgeted["V"] == Hosted({"WZ_V_REQUIRE": "1"}, [({}, ["scripts/install-tool.sh"])]), (
        f"lane V carries {budgeted['V']}: a whole run of it on a machine takes no hosted time budget"
    )
    cases += 1
    with_n = table + "layer_n_x() {\n    :\n}\nrun_layer N layer_n_x || overall=1\n"
    assert [u["name"] for u in plan(with_n, None, both, {}, {}, {}, tools_by_lane={}, modules_by_lane={},
                                    doors=())] == ["A", "C1", "N"]
    try:
        plan(with_n, None, hosted, {}, {}, {}, tools_by_lane={}, modules_by_lane={}, doors=())
    except ValueError:
        pass
    else:
        raise AssertionError("a lane only a workflow not read runs was planned instead of refused")
    cases += 1
    a = hosted["A"]
    assert a.env == {"WZ_DECLINED_EXPECT": "", "RUST_BACKTRACE": "1", "WZ_PICO_REQUIRE": "1"}, (
        f"lane A carries {a.env}: the workflow's and the job's env, no CARGO_ key"
    )
    assert a.prep == [
        ({"WZ_DECLINED_EXPECT": "", "RUST_BACKTRACE": "1", "WZ_PICO_REQUIRE": "1", "ZENOHD_SHM": "1"},
         ["scripts/build-zenohd.sh"])
    ], f"lane A provisions {a.prep}: the line before it with its step's env, a commented one not"
    cases += 1
    c1 = hosted["C1"]
    assert [argv for _, argv in c1.prep] == [
        ["scripts/build-zenohd.sh"], ["scripts/install-zenoh-c-arm.sh", "unstable"]
    ], f"lane C1 provisions {c1.prep}: every line before it, a sudo line not"
    assert c1.env == {"WZ_DECLINED_EXPECT": "", "RUST_BACKTRACE": "1"}, (
        f"lane C1 carries {c1.env}: run by two jobs, it keeps the keys they agree on; the shard "
        f"index, its count, the secret, the part and a one-job key are dropped"
    )
    cases += 1
    for bad, why in (
        ("", "an empty table"),
        ("run_layer A layer_a || overall=1\nrun_layer A layer_b || overall=1\n", "an id registered twice"),
        ("run_layer B layer_b || overall=1\n", "a lane no hosted step runs"),
    ):
        try:
            plan(bad, None, hosted, doors=())
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"{why} was planned instead of refused")
    try:
        plan(table, ["Nope"], hosted, doors=())
    except ValueError:
        cases += 1
    else:
        raise AssertionError("--only with an unknown lane was planned instead of refused")
    # The upstream Rust tool's `needed_by` is read from its own table only, and held to the lanes
    # whose job builds an upstream oracle before them (A and C1 here), both ways.
    bx_fx = (
        '[tools.other]\nneeded_by = ["--layer Other"]\n\n'
        f'[tools.{UPSTREAM_RUST_TOOL}]\nversion = "1.0.0"\nneeded_by = ["--layer A", "--layer Gone"]\n\n'
        "[commands]\nx = \"y\"\n"
    )
    assert tool_needed_by(bx_fx, UPSTREAM_RUST_TOOL) == ["--layer A", "--layer Gone"], bx_fx
    assert tool_needed_by(bx_fx, "other") == ["--layer Other"], bx_fx
    assert tool_needed_by(bx_fx, "absent") is None, bx_fx
    cases += 1
    tabled_fx = '[platform.linux]\nos = "linux"\n\n' + bx_fx.replace("[tools.", "[platform.linux.tools.")
    assert tool_needed_by(tabled_fx, UPSTREAM_RUST_TOOL) == ["--layer A", "--layer Gone"], tabled_fx
    assert tool_needed_by(tabled_fx, "absent") is None, tabled_fx
    cases += 1
    assert upstream_rust_findings(hosted, ["--layer A", "--layer C1"], set()) == [], (
        "a needed_by that names every lane building an upstream oracle, and nothing else, was refused"
    )
    cases += 1
    got = upstream_rust_findings(hosted, tool_needed_by(bx_fx, UPSTREAM_RUST_TOOL), set())
    assert len(got) == 2 and "lane C1 " in got[0] and "'--layer Gone'" in got[1], (
        f"a lane the tool is not asked of and a string no such lane holds gave {got}"
    )
    cases += 1
    got = upstream_rust_findings(hosted, None, set())
    assert len(got) == 1 and "there is no" in got[0], got
    cases += 1
    # Red if a lane that makes an upstream oracle by a leg of its own, its hosted job building none,
    # is given a machine that lacks the release the recipe builds with; if a fixture that requires
    # one so built, or a leg that asks for it after others, is passed over; or if a comment that
    # names the call, or a fixture of another recipe, is read as an ask.
    no_fixture = f'schema = "{fixtures.SCHEMA}"\n'
    fx_decl = no_fixture + "".join(
        f'[[fixture]]\nname = "{name}"\nrecipe = ["bash", "{script}"]\ninputs = ["{script}"]\n'
        f'products = ["target/{name}"]\n{more}'
        for name, script, more in (
            ("router", UPSTREAM_RUST_PREP[0], ""),
            ("over-router", "scripts/x.sh", 'requires = ["router"]\n'),
            ("other", "scripts/x.sh", ""),
        )
    )
    assert upstream_fixtures(fx_decl) == {"router", "over-router"}, upstream_fixtures(fx_decl)
    asks_fx = ("layer_a() {\n    _runci_leg r -- _runci_fixture router\n}\n"
               "layer_b() {\n    _runci_fixture over-router || return 1\n}\n"
               "layer_c() {\n    # a leg makes it (`_runci_fixture router`)\n    _runci_fixture other\n}\n"
               "run_layer A layer_a || overall=1\nrun_layer B layer_b || overall=1\n"
               "run_layer C layer_c || overall=1\n")
    asking = fixture_lanes(asks_fx, upstream_fixtures(fx_decl))
    assert asking == {"A", "B"}, asking
    bare = {lane: Hosted({}) for lane in "ABC"}
    got = upstream_rust_findings(bare, ["--layer A"], asking)
    assert len(got) == 1 and "lane B " in got[0], got
    assert upstream_rust_findings(bare, ["--layer A", "--layer B"], asking) == [], asking
    cases += 1
    ledger = (
        "    _runci_legs_open C9 \"${WZ_C9_PART:-}\" || return 1\n"
        "    _runci_leg a.selftest -- python3 scripts/lib/a.py --selftest\n"
        "    _runci_leg a --after a.selftest -- python3 scripts/lib/a.py --check\n"
        "    _runci_leg b -- \\\n        python3 scripts/lib/b.py\n"
        "    _runci_leg c.selftest -- python3 scripts/lib/c.py --selftest\n"
        "    _runci_leg d -- python3 scripts/lib/d.py\n"
        "    _runci_leg c --after c.selftest,d -- python3 scripts/lib/c.py\n"
        "    _runci_legs_close\n"
    )
    # Red if a leg is left out of its part, or two legs one leans on are cut apart: `c` leans on
    # `c.selftest` and `d`, which lean on nothing, so the three are one part named by the first.
    assert leg_parts(ledger) == {"a.selftest": ["a.selftest", "a"], "b": ["b"],
                                 "c.selftest": ["c.selftest", "d", "c"]}, leg_parts(ledger)
    cases += 1
    # Red if a log that lost a failed leg's line, or its count, is read as a whole set, if another
    # lane's legs are taken, or if a time stamp before a line hides it.
    log = ("2026-12-13T00:00:00Z runci legs failed: C0 a\nrunci legs failed: C9 z\n"
           "runci legs failed: C0 b\nrunci legs closed: C9 1\nx runci legs closed: C0 2\n")
    assert leg_words.failed_legs(log, "C0") == ["a", "b"] and leg_words.failed_legs(log, "C9") == ["z"]
    assert leg_words.failed_legs(log.replace("runci legs failed: C0 b\n", ""), "C0") is None
    assert leg_words.failed_legs(log.replace("x runci legs closed: C0 2\n", ""), "C0") is None
    assert leg_words.failed_legs(log + "runci legs failed: C0 c\n", "C0") is None
    assert leg_words.failed_legs("runci legs closed: C0 0\n", "C0") == [] and leg_words.failed_legs("", "C0") is None
    # Red if a leg said as it fails and again at the close is counted twice.
    assert leg_words.failed_legs("runci legs failed: C0 a\nrunci legs passed: C0 b\n" + log, "C0") == ["a", "b"]
    # Red if a cut run's log loses a red it had, takes a pass for one that undoes it, or says nothing of the
    # leg it was in or of those it never reached.
    cut = ("T runci legs began: C0 a\nT runci legs failed: C0 a\nrunci legs passed: C0 a\nrunci legs began: C0 b\n"
           "half a linerunci legs passed: C0 b\nrunci legs skipped: C0 a.after\nrunci legs began: C9 z\n"
           "runci legs began: C0 c\n")
    words = leg_words.legs_said(cut, "C0")
    assert words == {"a": "failed", "b": "passed", "a.after": "skipped", "c": "began"}, words
    assert leg_words.legs_unknown(words, ["a", "b", "a.after", "c", "d"]) == ["c", "d"]
    cases += 1
    # Red if a red is said by what a leg that passed printed, by an arm that passed, by what comes after the
    # first failed leg, or by where the log is; if a panic loses its message; or if a lane without a ledger,
    # or a leg that printed nothing, says nothing.
    began, ended = "runci legs began: C0 a\n", "runci legs failed: C0 a\n  C0 FAIL: leg a exited 1\n"
    over = "[2026-12-25T00:00:00+0900] ERROR Layer C0 FAIL (rc=1, 3s)\nrun-ci: full log -> x.log\n"
    failed = "nondefault-tests: FAIL -- p:t [p:t:1] (exit 101)\n"
    for text, want in (
            (began + "read 3\nlint: FAIL two of one name\n  in the second file\n" + ended + "error: later\n" + over, "leg a: lint: FAIL two of one name"),
            ("runci legs began: C0 z\nerror: of a pass\nrunci legs passed: C0 z\n" + began + "it is stale\n" + ended, "leg a: it is stale"),
            (began + "  ok   a FAIL is said\n  \x1b[31mFAIL\x1b[0m the second arm\n1 failure(s)\n" + ended, "leg a: FAIL the second arm"),
            (began + "thread 't' panicked at its line:\nleft is not right\nnote: run with\n" + ended,
             "leg a: thread 't' panicked at its line: left is not right"),
            ("nondefault-tests: FAIL -- p:t [p:t:1] (exit 101)\nrunning 2 tests\ntest t::a ... FAILED\ntest t::b ... FAILED\n"
             "---- t::a stdout ----\nthread 't::a' (7) panicked at its line:\nassertion failed: x\n"
             "thread 't::b' (8) panicked at another:\nno\nerror: test failed, to rerun pass `--lib`\n" + over,
             "thread 't::a' (7) panicked at its line: assertion failed: x"),
            ("nondefault-tests: FAIL -- p:t [p:t:1] (exit 101)\ntest t::a ... FAILED\nerror: test failed, to rerun pass `--lib`\n" + over,
             "test t::a ... FAILED"),
            # Red if a failed test whose panic is another thread's is not named, or if what a test that passed let through is
            # taken for the reason, or what the second failed one printed.
            (failed + "running 3 tests\nthread 'x' (3) panicked at a place:\nof a pass\ntest t::b ... FAILED\n\nfailures:\n\n---- t::a stdout ----\n"
             "one\n\nthread '<unnamed>' (7) panicked at its line:\nno row\n\n---- t::b stdout ----\nthread 't::b' (8) panicked at another:\nno\n" + over,
             "t::a: thread '<unnamed>' (7) panicked at its line: no row"),
            (failed + ".F\nfailures:\n\n---- t::a stdout ----\nError: no such row\n\nfailures:\n    t::a\nerror: test failed, to rerun pass `--lib`\n" + over,
             "t::a: Error: no such row"),
            (failed + "---- t::a stdout ----\nquiet\n---- t::b stdout ----\nError: later\n" + over, "test t::a ... FAILED"),
            (failed + "---- t::a stdout ----\nquiet\nerror: test failed, to rerun pass `--lib`\n" + over, "test t::a ... FAILED"),
            # Red if that a build failed stands for why.
            (failed + "error: could not compile `p` (lib) due to 1 previous error\nerror[E1]: this\n  --> its place\nerror[E2]: later\n  --> later\n"
             + over, "error[E1]: this --> its place"),
            # Red if a program that died says no more than how to run it again.
            (failed + "running 2 tests\nerror: test failed, to rerun pass `--lib`\n\nCaused by:\n  process didn't exit successfully: "
             "`its program t:: --quiet` (signal: 11, SIGSEGV: invalid memory reference)\n" + over,
             "error: test failed, to rerun pass `--lib` (signal: 11, SIGSEGV: invalid memory reference)"),
            (failed + "\nthread 't::a' (9) has overflowed its stack\nfatal runtime error: stack overflow, aborting\n" + over,
             "thread 't::a' (9) has overflowed its stack"),
            # Red if a remark before the legs is the reason of the one that failed, or a second failed leg is that of the first.
            ("the two registrations will FAIL on\n  this host\n" + failed + "error[E1]: this\n" + failed + "error[E2]: later\n" + over, "error[E1]: this"),
            ("the two registrations will FAIL on\n  this host\n" + failed + failed.replace("p:t", "q:t") + over, "nondefault-tests: FAIL -- p:t [p:t:1] (exit 101)"),
            ("nondefault-tests: FAIL -- p:t [p:t:1]\n  no test ran\nerror[E1]: later\n" + over, "error[E1]: later"),
            ("nondefault-tests: FAIL -- p:t [p:t:1]\n  no test ran\nrunning 0 tests\n" + over, "nondefault-tests: FAIL -- p:t [p:t:1] no test ran"),
            (began + "error[E0432]: no such import\n  --> its place\nerror: could not compile\n" + ended,
             "leg a: error[E0432]: no such import --> its place"),
            (began + "Traceback (most recent call last):\n  File x\nValueError: no such row\n" + ended, "leg a: ValueError: no such row"),
            (began + ended, "leg a exited 1, and printed nothing"),
            ("run-ci: full log -> x.log\nbuild p -> 17s\n" + over, "build p -> 17s"),
            ("run-ci: full log -> x.log\n", ""),
            ("error: " + "x" * 400 + "\n" + over, "error: " + "x" * (leg_words.REASON_MOST - 13) + " [...]")):
        reader = leg_words.RedReader("C0")
        for line in text.splitlines():
            reader.feed(line)
        assert reader.said() == want, (reader.said(), want)
    cases += 1
    # Red if a run loses what its child printed or how it ended, says no reason after a red, or says one after a pass.
    for code, last in ((3, "runci_plan: C9 is red: error: no such file\n"), (0, "")):
        ran = subprocess.run([sys.executable, "-c", "import os, sys; sys.path.insert(0, sys.argv[1]); import runci_plan; "
                              "sys.exit(runci_plan.call_saying('C9', ['bash', '-c', sys.argv[2]], dict(os.environ)))",
                              str(Path(__file__).resolve().parent), f"echo 'error: no such file'; echo last; exit {code}"],
                             capture_output=True, text=True, check=False)
        assert (ran.returncode, ran.stdout) == (code, "error: no such file\nlast\n" + last), ran
    cases += 1
    # Red if the ledger stops printing the lines this reads, in the form read here.
    said = (Path(__file__).resolve().parents[2] / RUNCI).read_text(encoding="utf-8")
    assert 'echo "  $1 FAIL: leg $2 exited ${_rl_how}"' in said and 'ERROR Layer $name FAIL (rc=$rc' in said, \
        "run-ci.sh prints no line of a failed leg, or of a failed layer"
    assert f'echo "{leg_words.LEGS_FAILED}: ${{_rl_lane}} ${{_rl_leg}}"' in said \
        and f'echo "{leg_words.LEGS_CLOSED}: ${{_rl_lane}} ${{_rl_failed}}"' in said \
        and said.count('echo "runci legs $1: $2 $3"') == 2 \
        and all(re.search(rf"(_runci_legs_say |_rl_said=){word}\b", said) for word in leg_words.LEG_WORDS), \
        "run-ci.sh prints no leg lines"
    cases += 1
    # Red if a slice keeps another part's leg, drops a continuation line of its own, or drops a
    # line that is not a leg (the open and the close run in every part).
    sliced = leg_slice(ledger, "b")
    assert sliced.split("\n") == [
        "    _runci_legs_open C9 \"${WZ_C9_PART:-}\" || return 1",
        "    _runci_leg b -- \\", "        python3 scripts/lib/b.py",
        "    _runci_legs_close", ""], sliced
    cases += 1
    try:
        leg_slice(ledger, "nope")
    except ValueError:
        cases += 1
    else:
        raise AssertionError("a slice of a part the lane does not have was made")
    # Red if the legs a part's ledger is handed differ from the legs its slice keeps.
    assert part_legs(ledger, "c.selftest") == "c.selftest d c", part_legs(ledger, "c.selftest")
    cases += 1
    try:
        part_legs(ledger, "nope")
    except ValueError:
        cases += 1
    else:
        raise AssertionError("legs of a part the lane does not have were named")
    # Red if a part is split across shards, the heaviest part is not dealt first, or the weights
    # are read as anything but the balance: with no weights each leg weighs one, so the part of
    # three goes alone and the parts of two and one share the other shard; with `b` weighing 100
    # and every other leg 1, `b` goes alone.
    assert leg_shards(ledger, 2) == [["c.selftest", "d", "c"], ["a.selftest", "a", "b"]], leg_shards(ledger, 2)
    cases += 1
    heavy = {"b": 100.0, **{leg: 1.0 for leg in ("a.selftest", "a", "c.selftest", "d", "c")}}
    assert leg_shards(ledger, 2, heavy) == [["b"], ["c.selftest", "d", "c", "a.selftest", "a"]], \
        leg_shards(ledger, 2, heavy)
    cases += 1
    # Red if a leg with no reading is not weighed at the median of those that have one: `b` at 10
    # and `d` at 1, the median 5.5, makes the part of `c` 12 and `a`'s 11, so `b` joins `a`.
    assert leg_shards(ledger, 2, {"b": 10.0, "d": 1.0}) == [["c.selftest", "d", "c"], ["a.selftest", "a", "b"]], \
        leg_shards(ledger, 2, {"b": 10.0, "d": 1.0})
    cases += 1
    for count in (0, 4):
        try:
            leg_shards(ledger, count)
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"{count} shard(s) of a lane of three parts were dealt")
    # Red if the partition check passes a leg left out, a leg run twice, a leg no statement
    # declares, or an empty shard, each of which a shard matrix would carry green.
    declared = ["a.selftest", "a", "b"]
    for shards_given, says in (
        ([["a.selftest", "a"], []], "shard 1 holds no leg"),
        ([["a.selftest", "a"], ["c"]], "the leg b is in no shard"),
        ([["a.selftest", "a", "b"], ["b"]], "the leg b is in shard 0 and again in shard 1"),
        ([["a.selftest", "a"], ["b", "z"]], "the leg z of shard 1 is declared by no statement"),
    ):
        got = leg_partition_findings(declared, shards_given)
        assert says in got, (shards_given, got)
        cases += 1
    assert leg_partition_findings(declared, [["b"], ["a.selftest", "a"]]) == []
    cases += 1
    assert read_leg_weights("# prose\n\na 12\nb 3.5\n") == {"a": 12.0, "b": 3.5}
    cases += 1
    for bad in ("a\n", "a b\n", "a -1\n", "a 1 2\n"):
        try:
            read_leg_weights(bad)
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"the weights line {bad!r} was read")
    tiered = [lane_decl.LaneDecl(i, "layer_x", "D", "", (), (), (), "", t)
              for i, t in (("A", "presubmit"), ("Q", "postsubmit"), ("N", ""))]
    found, counts = tier_findings([{"name": "A"}, {"name": "Q:p1"}, {"name": "Q:p2"}, {"name": "N"},
                                   {"name": "U"}], tiered)
    # Red if a lane whose entry is missing, or declares no tier, passes the check.
    assert [f.split()[2] for f in found] == ["N", "U"], f"tier findings {found}: N and U have no tier"
    cases += 1
    # Red if a parted lane's parts are counted as lanes, or a tier's units are miscounted.
    assert counts == {"presubmit": (1, 1), "postsubmit": (1, 2)}, f"tier counts {counts}"
    cases += 1
    # The commit that declared a lane in lanes.toml and dispatched it in run-ci.sh with no workflow
    # step to run it (2026-12-07): every tree the fleet was handed after it was refused.
    runci_fx = ("layer_a_x() {\n    cargo test -p x\n}\nlayer_c1pw_y() {\n    python3 y.py\n}\n"
                "run_layer A layer_a_x || overall=1\nrun_layer C1pw layer_c1pw_y || overall=1\n")
    decl_fx = (f'schema = "{lane_decl.SCHEMA}"\n\n'
               '[[lane]]\nid = "A"\nfn = "layer_a_x"\nclass = "D"\ntier = "presubmit"\n\n'
               '[[lane]]\nid = "C1pw"\nfn = "layer_c1pw_y"\nclass = "D"\ntier = "postsubmit"\n')
    bx_none = f"[tools.{UPSTREAM_RUST_TOOL}]\nneeded_by = []\n"
    push_job = {"steps": [{"run": "bash scripts/run-ci.sh --layer A"}]}
    rc, lines, _ = check_texts(runci_fx, [{"jobs": {"push": push_job}}], bx_none, decl_fx,
                               tables=({}, {}, {}, {}, {}), doors=(), fixture_decl=no_fixture)
    # Red if the plan of a lane no workflow runs is passed, or refused without naming the lane.
    assert rc == 1 and len(lines) == 1 and "runs: C1pw" in lines[0], (rc, lines)
    cases += 1
    nightly = {"steps": [{"run": "bash scripts/run-ci.sh --layer C1pw"}]}
    rc, lines, passed = check_texts(runci_fx, [{"jobs": {"push": push_job}}, {"jobs": {"n": nightly}}],
                                    bx_none, decl_fx, tables=({}, {}, {}, {}, {}), doors=(),
                                    fixture_decl=no_fixture)
    # Red if the same plan with the lane's step in a workflow is refused.
    assert rc == 0 and not lines and passed.startswith("OK -- 2 unit(s)"), (rc, lines, passed)
    cases += 1
    for bad in ("HEAD", "..HEAD", "HEAD..", "a...b"):
        try:
            tree_of(bad)
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"{bad!r} was read as a tree to judge, and it is neither : nor BASE..TIP")
    # Red if a file the verdict reads is left out of what moves it.
    assert {str(RUNCI), lane_decl.DECL_PATH, str(BX_TOML), *map(str, HOSTED_WORKFLOWS)} <= set(PLAN_INPUTS)
    cases += 1
    # Red if a hook stops judging the plan a commit or a push carries.
    hooks = {h: Path(h).read_text(encoding="utf-8") for h in (".githooks/pre-commit", ".githooks/pre-push")}
    assert "scripts/lib/runci_plan.py --check --tree ':'" in hooks[".githooks/pre-commit"]
    assert "scripts/lib/runci_plan.py --check --tree \"" in hooks[".githooks/pre-push"]
    cases += 1
    cases += _selftest_resources_and_product(table, hosted)
    print(f"runci_plan selftest: {cases} cases pass")
    return 0


def _selftest_resources_and_product(table: str, hosted: dict[str, Hosted]) -> int:
    """The declared resources of a lane and the lane parted by a product, as the plan and `--check`
    read them; the number of cases. `table` is a dispatch table of lanes A and C1, `hosted` their
    jobs."""
    cases = 0
    decl = ('schema = "wz-lanes/7"\n\n'
            '[[lane]]\nid = "A"\nfn = "layer_a_x"\nclass = "D"\nresources = { parallelism = 8, mem_gb = 4 }\n\n'
            '[[lane]]\nid = "C1"\nfn = "layer_c1_y"\nclass = "D"\n')
    # Red if the declared resources are dropped, or a lane that declares none is given any.
    assert lane_resources(decl) == {"A": (8, 4)}, lane_resources(decl)
    assert lane_resources("not a declaration") == {}
    cases += 1
    # Red if the plan line loses either, writes them under other names than bx reads
    # (`parallelism`, `mem_gb`), or writes them for a lane that declares none.
    sized = unit("A", Asks(needs=["gh"]), "root.M.m-cfg", (8, 4))
    assert sized == {"name": "A:root.M.m-cfg",
                     "argv": ["python3", "scripts/lib/runci_plan.py", "--layer", "A", "--part", "root.M.m-cfg"],
                     "exclusive": [EXCLUSIVE], "needs": ["gh"], "parallelism": 8, "mem_gb": 4}, sized
    assert "parallelism" not in unit("A", Asks()) and "mem_gb" not in unit("A", Asks()), unit("A", Asks())
    cases += 1
    parted_a = {"A": ("WZ_A_PART", ["python3", "scripts/lib/formal_units.py", "parts"])}
    parted_table = table.replace("layer_a_x() {\n", 'layer_a_x() {\n    local part="${WZ_A_PART:-}"\n')
    units = plan(parted_table, None, hosted, {}, {}, parted_a, {"A": ["api-trace", "root.M.m-cfg"]}, tools_by_lane={},
                 modules_by_lane={}, doors=(), resources_by_lane=lane_resources(decl))
    # Red if a part of a sized lane is not given the lane's resources, or another lane is.
    assert [(u["name"], u.get("parallelism"), u.get("mem_gb")) for u in units] == [
        ("A:api-trace", 8, 4), ("A:root.M.m-cfg", 8, 4), ("C1", None, None)], units
    cases += 1
    # Red if a part whose product says its memory is given the lane's, the part beside it is given
    # that part's, or a part of a lane that declares no resources is given a memory alone.
    for declared, want in [(lane_resources(decl), [(8, 4), (8, 2), (None, None)]), ({}, [(None, None)] * 3)]:
        sized_units = plan(parted_table, None, hosted, {}, {}, parted_a, {"A": ["api-trace", "root.M.m-cfg"]},
                           tools_by_lane={}, modules_by_lane={}, doors=(), resources_by_lane=declared,
                           mem_by_part={"A": {"root.M.m-cfg": 2}})
        assert [(u.get("parallelism"), u.get("mem_gb")) for u in sized_units] == want, sized_units
        cases += 1
    # Red if the memory a lister names is dropped or read as a name, a part that names none is given
    # one, or a second word that is no whole GB is taken.
    assert read_sized_parts("FM", ["printf", "api-trace\nroot.M.m-cfg\t2\n"]) == (
        ["api-trace", "root.M.m-cfg"], {"root.M.m-cfg": 2})
    assert read_parts("FM", ["printf", "api-trace\nroot.M.m-cfg\t2\n"]) == ["api-trace", "root.M.m-cfg"]
    for word in ("0", "2.5", "x", "-1"):
        try:
            read_sized_parts("FM", ["printf", "%s", f"p {word}"])
            raise AssertionError(f"a memory of {word!r} was read")
        except ValueError as err:
            assert "is no whole GB" in str(err), err
    cases += 1
    # Red if Layer FM is not listed by its product's units under the key its function reads, or is
    # not parted by what its parts read (each unit's key would read every model).
    assert PARTED_LANES["FM"] == ("WZ_FM_PART", ["python3", "scripts/lib/formal_units.py", "parts"]), PARTED_LANES
    assert PRODUCT_PARTED == {"FM": "formal-units"}, PRODUCT_PARTED
    assert set(PRODUCT_PARTED) <= set(INPUT_PARTED), PRODUCT_PARTED
    assert not set(PRODUCT_PARTED) & (set(CRATE_PARTED) | set(LEG_TABLE_PARTED)), PRODUCT_PARTED
    cases += 1
    # Red if `--check` asks a lane parted by a product for its parts: no product is laid where a
    # hook judges a tree, and its lister would refuse every plan there. Parts a caller read stand.
    assert checked_parts(None) == {"FM": [UNLISTED]}, checked_parts(None)
    assert checked_parts({"FM": ["api-trace"], "Z8": ["examples"]}) == {"FM": ["api-trace"], "Z8": ["examples"]}
    cases += 1
    return cases


def checked_parts(parts: dict[str, list[str]] | None) -> dict[str, list[str]]:
    """The parts `--check` plans: those a caller read, and a lane parted by a product as one unit
    (`UNLISTED`) when none were read, since no product is laid where a hook judges a tree."""
    return {**{lane: [UNLISTED] for lane in PRODUCT_PARTED}, **(parts or {})}


def tier_findings(units: list[dict], entries: list[lane_decl.LaneDecl]
                  ) -> tuple[list[str], dict[str, tuple[int, int]]]:
    """The units' lanes held to their declared tiers (see "Tiers"): one `TIER` finding per lane
    whose entry is missing, unreadable or declares no tier, and, per tier, how many lanes and
    units it holds, in `lane_decl.TIERS` order."""
    tier = {e.id: e.tier for e in entries}
    units_of: dict[str, int] = {}
    for u in units:
        lane = u["name"].split(":")[0]
        units_of[lane] = units_of.get(lane, 0) + 1
    found = [f"TIER lane {lane} ({n} unit(s)) declares no tier in {lane_decl.DECL_PATH}: one of "
             f"{', '.join(lane_decl.TIERS)}" for lane, n in units_of.items() if not tier.get(lane)]
    counts = {t: (sum(1 for lane in units_of if tier.get(lane) == t),
                  sum(n for lane, n in units_of.items() if tier.get(lane) == t)) for t in lane_decl.TIERS}
    return found, counts


def check_texts(
    runci: str,
    workflows: list[dict],
    bx: str,
    decl: str,
    only: list[str] | None = None,
    parts: dict[str, list[str]] | None = None,
    tables: tuple[dict, dict, dict, dict, dict] | None = None,
    *,
    doors: list,
    fixture_decl: str,
) -> tuple[int, list[str], str]:
    """`--check`'s verdict on the plan's texts: its status, each line it refuses with, and the line
    it passes with. `parts` and `tables` (commands, packages, parted lanes, tools, modules) are
    `plan`'s, and `fixture_decl` is the text of `FIXTURE_DECL`."""
    commands, packages, parted, tools, modules = tables if tables is not None else (None,) * 5
    try:
        hosted = hosted_runs(workflows)
        units = plan(runci, only, hosted, commands, packages, parted, checked_parts(parts), tools, doors=doors,
                     modules_by_lane=modules, resources_by_lane=lane_resources(decl), image=tree_image(bx))
        asking = fixture_lanes(runci, upstream_fixtures(fixture_decl))
    except (ValueError, fixtures.FixtureError) as e:
        return 1, [str(e)], ""
    entries, _ = lane_decl.parse(decl)
    findings = upstream_rust_findings(hosted, tool_needed_by(bx, UPSTREAM_RUST_TOOL), asking)
    findings += asked_tool_findings(units, bx)
    if findings:
        return 1, [f"FAIL -- {line}" for line in findings], ""
    found, counts = tier_findings(units, entries)
    if found:
        return 1, [*found, f"FAIL -- {len(found)} lane(s) of no tier"], ""
    tiers = ", ".join(f"{t} {lanes} lane(s) ({n} unit(s))" for t, (lanes, n) in counts.items())
    return 0, [], f"OK -- {len(units)} unit(s) of [checks.ci] planned from the lanes of {RUNCI}; {tiers}"


def _git(*args: str, ok: tuple[int, ...] = (0,)) -> subprocess.CompletedProcess:
    done = subprocess.run(["git", *args], capture_output=True, text=True, check=False)
    if done.returncode not in ok:
        raise ValueError(f"`git {' '.join(args)}` exited {done.returncode}: {done.stderr.strip()}")
    return done


def tree_of(spec: str) -> tuple[str, str, list[str]]:
    """What `spec` names (`INDEX`, or `BASE..TIP`): how a verdict names it, the revision whose
    paths `git show <rev>:<path>` reads (empty for the index), and the plan's inputs it moves."""
    if spec == INDEX:
        has_head = _git("rev-parse", "-q", "--verify", "HEAD", ok=(0, 1)).returncode == 0
        listing = (("diff", "--cached", "--name-only", "HEAD") if has_head else ("ls-files",))
        moved = _git(*listing, "--", *PLAN_INPUTS).stdout
        return "this commit", "", [p for p in moved.splitlines() if p]
    base, sep, tip = spec.partition("..")
    if not sep or not base or not tip or tip.startswith("."):
        raise ValueError(f"`{spec}` is neither {INDEX} nor BASE..TIP")
    base_sha, tip_sha = (_git("rev-parse", "--verify", "--end-of-options", f"{r}^{{commit}}").stdout.strip()
                         for r in (base, tip))
    moved = _git("diff", "--name-only", base_sha, tip_sha, "--", *PLAN_INPUTS).stdout
    return f"the range {spec}", tip_sha, [p for p in moved.splitlines() if p]


def check_tree(spec: str) -> int:
    """`--check --tree SPEC` (see "A commit or a push that moves the plan")."""
    import yaml  # the gates that read ci.yml use PyYAML too

    try:
        where, rev, moved = tree_of(spec)
    except ValueError as e:
        print(f"runci_plan: REFUSED: {e}", file=sys.stderr)
        return 2
    if not moved:
        print(f"runci_plan: {where} moves none of the plan's inputs; nothing to judge")
        return 0

    def read(path: str) -> str | None:
        done = _git("show", f"{rev}:{path}", ok=(0, 128))
        return done.stdout if done.returncode == 0 else None

    texts: dict[str, str] = {}
    for path in (str(RUNCI), *(str(p) for p in HOSTED_WORKFLOWS)):
        text = read(path)
        if text is None:
            print(f"runci_plan: {path} is not in {where}", file=sys.stderr)
            return 1
        texts[path] = text
    # The files of the tree that hold a door, listed by git from the same objects `read` reads.
    found = _git("grep", "-l", "-F", "-e", fixtures.NETWORK_CALL, *([rev] if rev else ["--cached"]),
                 "--", "crates", ok=(0, 1)).stdout
    listed = [line.partition(":")[2] if rev else line for line in found.splitlines() if line]
    rc, lines, passed = check_texts(
        texts[str(RUNCI)],
        [yaml.safe_load(texts[str(p)]) for p in HOSTED_WORKFLOWS],
        read(str(BX_TOML)) or "",
        read(lane_decl.DECL_PATH) or "",
        parts={lane: [UNLISTED] for lane in PARTED_LANES},
        doors=doors_from(listed, read),
        fixture_decl=read(FIXTURE_DECL) or "",
    )
    for line in lines:
        print(f"runci_plan: {line}", file=sys.stderr)
    if rc:
        print(f"runci_plan: {where} moves {', '.join(moved)}, and the fleet's planner refuses the "
              f"plan it carries (above)", file=sys.stderr)
        return rc
    print(f"runci_plan: {passed} ({where}, each parted lane as one unit)")
    return 0


def print_leg_shard(lane: str, shards: int, shard: int, weights_path: str | None) -> int:
    """`--leg-shard`: the legs of shard `shard` of `shards` on one line, and on stderr what the
    shard holds of the lane and which of its legs had no reading."""
    if not 0 <= shard < shards:
        print(f"runci_plan: shard {shard} is not one of 0 to {shards - 1}", file=sys.stderr)
        return 2
    body = lane_bodies(RUNCI.read_text(encoding="utf-8")).get(lane, "")
    if not leg_statements(body):
        print(f"runci_plan: lane {lane} declares no leg in {RUNCI}", file=sys.stderr)
        return 2
    try:
        weights = read_leg_weights(Path(weights_path).read_text(encoding="utf-8")) if weights_path else {}
        dealt = leg_shards(body, shards, weights)
    except (OSError, ValueError) as err:
        print(f"runci_plan: lane {lane}: {err}", file=sys.stderr)
        return 2
    legs = dealt[shard]
    unread = [leg for leg in legs if leg not in weights]
    total = sum(len(d) for d in dealt)
    print(f"runci_plan: lane {lane} shard {shard} of {shards}: {len(legs)} of its {total} legs, "
          f"{len(unread)} of them with no reading, planned at the median", file=sys.stderr)
    print(" ".join(legs))
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description="print run-ci.sh's lanes as bx check units (JSON Lines)")
    ap.add_argument("--only", help="comma-separated lane ids: plan these and no others")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--check", action="store_true", help="plan, and print only how many units (for a hook)")
    ap.add_argument("--tree", metavar="SPEC",
                    help="with --check: judge the index (:) or a push's tip (BASE..TIP), not the checkout")
    ap.add_argument("--layer", help="run this lane as its hosted job does (what a unit runs)")
    ap.add_argument("--part", help="with --layer: run this part of the lane (a lane of PARTED_LANES)")
    ap.add_argument("--tests", action="append", metavar="PACKAGE|TARGET|PREFIX",
                    help="with --layer: run of its guarded legs only these tests (repeatable)")
    ap.add_argument("--leg-parts", metavar="LANE",
                    help="print the parts of a ledger lane, one per line (its lister in PARTED_LANES)")
    ap.add_argument("--members", metavar="PART", help="with --leg-parts: print the legs of this part")
    ap.add_argument("--leg-shard", metavar="LANE",
                    help="print the legs of one shard of a ledger lane, space-separated (its part's legs)")
    ap.add_argument("--shards", type=int, help="with --leg-shard: how many shards")
    ap.add_argument("--shard", type=int, help="with --leg-shard: which shard, 0 to --shards less one")
    ap.add_argument("--weights", metavar="FILE",
                    help="with --leg-shard: <leg> <seconds> a line (test_sets.py --timed), for the balance")
    ap.add_argument("--scope-parts", metavar="TABLE",
                    help="print the scope names of a JSON table, one per line (Cmut's lister in PARTED_LANES)")
    args = ap.parse_args()
    if args.part is not None and args.layer is None:
        ap.error("--part runs a part of the lane --layer names, and no --layer was given")
    if args.tests is not None and args.layer is None:
        ap.error("--tests narrows the lane --layer names, and no --layer was given")
    if args.members is not None and args.leg_parts is None:
        ap.error("--members prints a part of the lane --leg-parts names, and no --leg-parts was given")
    if args.tree is not None and not args.check:
        ap.error("--tree is a form of --check, and no --check was given")
    if (args.shards is not None or args.shard is not None or args.weights is not None) and args.leg_shard is None:
        ap.error("--shards, --shard and --weights deal the lane --leg-shard names, and no --leg-shard was given")
    if args.leg_shard is not None and (args.shards is None or args.shard is None):
        ap.error("--leg-shard prints one shard of a count: give --shards and --shard")
    if args.selftest:
        return selftest()
    if args.tree is not None:
        return check_tree(args.tree)
    if args.scope_parts is not None:
        try:
            names = scope_parts(Path(args.scope_parts).read_text(encoding="utf-8"))
        except (OSError, ValueError) as e:
            print(f"runci_plan: {args.scope_parts}: {e}", file=sys.stderr)
            return 2
        for name in names:
            print(name)
        return 0
    if args.leg_shard is not None:
        return print_leg_shard(args.leg_shard, args.shards, args.shard, args.weights)
    if args.leg_parts is not None:
        body = lane_bodies(RUNCI.read_text(encoding="utf-8")).get(args.leg_parts, "")
        parts = leg_parts(body)
        if not parts:
            print(f"runci_plan: lane {args.leg_parts} declares no leg in {RUNCI}", file=sys.stderr)
            return 2
        if args.members is None:
            for name in parts:
                print(name)
            return 0
        if args.members not in parts:
            print(f"runci_plan: lane {args.leg_parts} has no part {args.members}", file=sys.stderr)
            return 2
        for name in parts[args.members]:
            print(name)
        return 0
    for path in (RUNCI, *HOSTED_WORKFLOWS):
        if not path.is_file():
            print(f"runci_plan: {path} not found (run from the repository root)", file=sys.stderr)
            return 2
    if args.check:
        decl = Path(lane_decl.DECL_PATH)
        rc, lines, passed = check_texts(
            RUNCI.read_text(encoding="utf-8"),
            read_workflows(),
            BX_TOML.read_text(encoding="utf-8") if BX_TOML.is_file() else "",
            decl.read_text(encoding="utf-8") if decl.is_file() else "",
            [o for o in args.only.split(",") if o] if args.only is not None else None,
            doors=checkout_doors(),
            fixture_decl=Path(FIXTURE_DECL).read_text(encoding="utf-8"),
        )
        for line in lines:
            print(f"runci_plan: {line}", file=sys.stderr)
        if rc:
            return rc
        print(f"runci_plan: {passed}")
        return 0
    try:
        hosted = hosted_runs(read_workflows())
    except ValueError as e:
        print(f"runci_plan: {e}", file=sys.stderr)
        return 2
    if args.layer is not None:
        return run_lane(args.layer, hosted, args.part, args.tests)
    only = [o for o in args.only.split(",") if o] if args.only is not None else None
    decl = Path(lane_decl.DECL_PATH)
    try:
        units = plan(RUNCI.read_text(encoding="utf-8"), only, hosted, doors=checkout_doors(),
                     resources_by_lane=lane_resources(decl.read_text(encoding="utf-8") if decl.is_file() else ""),
                     image=tree_image(BX_TOML.read_text(encoding="utf-8") if BX_TOML.is_file() else ""))
    except ValueError as e:
        print(f"runci_plan: {e}", file=sys.stderr)
        return 2
    for u in units:
        print(json.dumps(u, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
