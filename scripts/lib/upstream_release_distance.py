#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R2228 (no register item) — how far behind each pinned upstream this tree is,
as a number a command produces rather than one a person happens to ask for.

The citation is `no register item` for the reason `lane_reach_gate.py` gives for
its own: the item this answers — unregistered open-debt item 578 — lives in the
agent-memory register, which has no store `debt-` id for `gate_provenance_lint`
to resolve. Naming it in prose here and `no register item` in the citation is
the honest pair; inventing a store id would make the join it checks a fiction.

## Why this exists, measured

On 2026-08-31 a round judged what "a genuine zenoh does" from a checkout it
never version-checked, and the pin turned out to be five minors old. The
conclusion survived, but it survived because someone ASKED — the user's "isn't
that just because upstream is an old version?" — and nothing in the tree would
have raised it. That is the whole of item 578: this tree's discipline is "cite
file:line for any source claim", and NOBODY MEASURES WHICH RELEASE those lines
were read from.

## What it measures, and why each half is DERIVED rather than listed

Both halves come from somewhere that already exists, because a third list would
be the copy item 567 refused:

* the POPULATION — every repository this tree fetches — from
  `gate_reason_claims.upstream_urls`, which reads the `url` of every submodule
  and every `git clone` in a tracked script or workflow. Seven repositories,
  and note that item 578's own text named TWO (`ZENOHD_VERSION` and the
  vendored pico). Deriving found `zenoh-c` pinned at the same `1.5.0` as zenoh,
  an axis the item did not know it had. That gap is the argument for ②.
* the PIN — from the structure that does the pinning, three shapes, each of
  which this tree actually uses:
    1. a submodule, whose checked-out `git describe --tags` names its base tag;
    2. `git clone --branch "$VAR"` in a script that also writes
       `VAR="${VAR:-VALUE}"`;
    3. `git clone` followed by `checkout "$VAR"` in a workflow whose `env:`
       block writes `VAR: VALUE`, or a step of which hands a pin file that
       holds `VAR=VALUE` to `$GITHUB_ENV`.
* the UPSTREAM SIDE — the GitHub releases API. Not a table of known versions;
  the repository's own answer, recorded in the tree by `--fetch`
  (`upstream_releases.json`) and read from there by the verdict. Until
  2026-11-07 the verdict called the API itself; why it stopped is under "The
  upstream answer is an input" below.

## ⛔ A GATE THAT CANNOT MEASURE MUST NOT REPORT GREEN

Item 578's condition ③. A snapshot that is absent, edited after its fetch, or
silent about a repository or pin the tree now names: each FAILS the verdict.
An unreachable API, a missing `gh`, an empty response: each FAILS `--fetch`
(which then writes nothing) and `--watch`. That is the trade item 578 asked
for in as many words ("못 재는 게이트는 초록을 보고하면 안 된다"), and the
alternative — a SKIP that goes green — is the exact failure this gate exists to
prevent, one layer up. Only the watch depends on the network, and it grades no
commit.

⚠ `NO_RELEASES` is NOT that escape. It is an OBSERVATION: the API answered, and
its answer was an empty list. The two are told apart by whether the call
succeeded, and a repository classified `NO_RELEASES` must ALSO fail to yield a
pin — `vendor/sce` has no tags at all, so `git describe` and the releases API
agree about it. A repository that has releases but whose pin cannot be derived
is RED, which is the direction that keeps the classification from being a
declaration.

## The verdicts, and why they are pinned in BOTH directions

`DISTANCE` below is not a budget somebody chose; it is the measurement, frozen.
One more release upstream and the number rises and this reds — which is the
whole point, since item 578 exists so that "five minors behind" cannot happen
again unnoticed. One fewer and it reds too, so that a pin bump must move this
line rather than quietly leaving it high. R2217 pinned a count the same way and
for the same reason.

⚠ `PIN_NOT_A_RELEASE` would be an escape hatch if it were merely tolerated:
pin by SHA and the distance question goes away. So the set carrying it is
pinned too. Zephyr is in it because `ZEPHYR_REF` is a commit, and a second
repository joining it is a RED that asks why a tagged pin was abandoned.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import gate_reason_claims as grc  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]

# The measurement, frozen in both directions. `distance` is how many releases
# upstream has published since the pinned one; `verdict` is the classification
# whose alternatives are documented above.
#
# MEASURED 2026-08-31 (R2228). Read the module docstring before changing a row:
# a rising number is upstream moving and belongs to open-debt item 579, not to
# this table.
#
# R2229 (item 579) moved zenoh and zenoh-c from 9 to 0 by bumping the pins to
# 1.10.0, and this table RED-ed on the way through — in the falling direction,
# which is the half a one-sided budget would have missed. That is the round this
# gate was built one round early for.
#
# R2501 (open-debt item 711) — zenoh 0 -> 1, zenoh-c 0 -> 1, zenoh-pico 1 -> 2.
# UPSTREAM PUBLISHED; the pins did not move. This is the RISING direction the
# docstring above describes, and moving the table is the maintenance it asks
# for: the row is the measurement, not a tolerance.
#
# ⚠ AND THIS ROW MOVE IS NOT THE PIN BUMP. The gate's own FAIL text says a
# rising number "is open-debt item 579's work, not this table's" — but 579 is
# CLOSED (R2236), and so are the two items above it: 578 built this gate and
# handed its remaining condition to 581 (CLOSED R2228 / R2241). So the sentence
# points at an owner that no longer exists, which is why item 711 was filed to
# hold the position. It splits the work deliberately: moving this row is the
# cheap per-observation MAINTENANCE, and bumping the real pins (1.10.0 -> next,
# which drags Layer Z / Ewire re-verification behind it) is a ROUND that 711
# still owes. ⛔ Do not let the first stand in for the second — that is how
# "five minors behind" happens again, which is the thing item 578 existed to
# prevent.
#
# ⚠⚠ THIS RED WAS INVISIBLE FOR THE WHOLE WINDOW, and that is why it arrives as
# a jump rather than one release at a time: Layer U sits at step 18 behind the
# C0 pair, which failed at leg 68 from R2448 until R2498 repaired it. Item 695
# had predicted exactly this — it recorded Layer U as one of two legs that "have
# never received a verdict since the window opened" and said to read them first
# in the run where C0 is released. Run 34417146811 is that run.
#
# R2527 (open-debt item 711) — zenoh 1 -> 0 and zenoh-c 1 -> 0, and THIS ONE IS
# THE PIN BUMP, not the maintenance the clause above distinguishes it from. The
# pins moved: `UPSTREAM_VERSION`, `ZENOHD_VERSION` and `ZENOH_C_VERSION` are all
# 1.10.1. So this is the FALLING direction again, the same half R2229 exercised,
# and the table red-ed on the way through exactly as it did then
# (`pinned distance=1, observed distance=0`, twice).
#
# R2528 (open-debt item 711) — zenoh-pico 2 -> 0. R2527 left it deliberately,
# on the reasoning that a vendored C submodule crossing a MINOR is a different
# risk from a Rust patch. That reasoning was right to hold the round back and
# WRONG about the size: the entire public-header delta between 1.9.0 and 1.10.1
# is one changed declaration (`zp_spin_once` void -> bool), a doc clarification
# on `z_timestamp_new`, a test-hooks-gated override typedef (pico's own test
# scaffolding, not consumer ABI), and one doc word.
# Measured by diffing the headers, which is the same move that made R2527 cheap.
#
# R2529 (open-debt item 711) — FreeRTOS-Kernel 3 -> 0, V11.1.0 -> V11.3.1, and
# with it EVERY MEASURED ROW IS AT ZERO. The declared threshold is 0, so the
# threshold arm below now has nothing to report — which is the first time this
# table has been able to say that since the gate was built.
#
# Measured first, as with the two before it, and the surface is small by
# construction rather than by luck: `crates/freertos-sys` binds TEN symbols and
# compiles FIVE files. All ten are still declared at V11.3.1, all five still
# exist at their paths, the GCC/ARM_CM3 port directory is intact, `xTaskCreate`'s
# prototype is unchanged, and the ARM_CM3 `portmacro.h` still typedefs
# `BaseType_t` as `long`, `UBaseType_t` as `unsigned long` and `StackType_t` as
# `uint32_t` — the three wz mirrors in `freertos-sys/src/lib.rs`.
#
# ⚠ AND THIS ONE WAS VERIFIED BY RUNNING, not only by reading, because the
# toolchain happened to be present: Layer G's `G.14 cross-real freertos-sys
# thumbv7m-none-eabi` and `G.15 wz-runtime-freertos` both compiled, and Layer Q's
# `Q.frt run mcu-freertos-demo via qemu-system-arm mps2-an385` BOOTED the new
# kernel and passed. A header read cannot tell you a scheduler still schedules.
#
# R3359 (open-debt item 711) — FreeRTOS-Kernel 0 -> 1: upstream published V11.3.2
# after the pin V11.3.1. This is the OBSERVATION half the clause above separates
# from the bump: the row moves to what the gate measures, and the grade the gate
# prints for it is `patch`, which opens no bump round (`BUMP_GRADE` opens at
# `minor`). The pin itself is unchanged.
#
# R3361 (open-debt item 711) — FreeRTOS-Kernel 1 -> 0, V11.3.1 -> V11.3.2, the
# bump the clause above left owing, and the owner's track-every-release policy is
# why it is made though a patch does not require it. Measured first, on the
# surface `freertos-sys` actually has: of the files it compiles (tasks.c, list.c,
# queue.c, the GCC/ARM_CM3 port.c, heap_4.c) and the headers it binds (FreeRTOS.h,
# task.h, portable.h, projdefs.h, queue.h, list.h, ARM_CM3 portmacro.h), every
# change between the two tags is a version banner or the `tskKERNEL_VERSION_*`
# macros, plus one parameter renamed and retyped (`ulBufferLength` uint32_t ->
# `xBufferLength` size_t) on `xPortIsAuthorizedToAccessBuffer`, which is declared
# only under `portUSING_MPU_WRAPPERS == 1` and which neither wz binds nor the
# ARM_CM3 port defines. No wz source reads the version string.
#
# R3658 — `zephyrproject-rtos/mbedtls` and `zephyrproject-rtos/tf-psa-crypto`, NO_RELEASES,
# the two submodules the TLS channel is built from (`vendor/mbedtls`, `vendor/tf-psa-crypto`,
# added by `0e2eb9d70`). They are Zephyr's forks, pinned at the revisions Zephyr's `west.yml`
# pins and not at a release of their own: the releases API answers an empty list for both,
# which is the same observation `lwip-tcpip/lwip` has, so there is no release line to be
# behind. The gate named both from the run after they were added (Layer U, which runs at the
# end of the validate job and so was behind a red it did not cause); the rows say what it
# observes, and a release either fork publishes later moves them like any other row.
#
# R3865 (open-debt item 711) — zenoh 0 -> 1, zenoh-c 0 -> 1, zenoh-pico 0 -> 1: upstream
# published 1.10.2 for all three after the pin 1.10.1. This is the OBSERVATION half the
# clause above separates from the bump, exactly as R3359 did for FreeRTOS-Kernel: the rows
# move to what the gate measures, the grade it prints is `patch`, and `BUMP_GRADE` opens at
# `minor`, so no bump round is owed by this observation. The pins are unchanged, and the
# bump to 1.10.2 stays with item 711.
#
# R3976 (open-debt item 711) — zenoh 1 -> 0 and zenoh-c 1 -> 0, the bump the clause
# above left owing, made though a patch does not require it (the owner's
# track-every-release policy). `UPSTREAM_VERSION`, `ZENOHD_VERSION` and
# `ZENOH_C_VERSION` are 1.10.2. zenoh-pico stays at 1: it is a vendored C
# submodule, so its move is its own round, as R2527 and R2528 separated them.
#
# R3987 (open-debt item 711) — zenoh-pico 1 -> 0, 1.10.1 -> 1.10.2, and FreeRTOS-Kernel
# 0 -> 1 -> 0, V11.3.2 -> V11.3.3 (upstream published V11.3.3 between the two rounds, and this
# gate named it as a FAIL on the run that found it). Both are submodule pointer moves, made
# though patches do not require them (the owner's track-every-release policy).
#
# zenoh-pico, measured first on the 32-file diff of the two tags: the core is three fixes (a
# ZID length bound when a timestamp is decoded, which the wz view decode of the Timestamp
# codec does not state (it slices `zid_len` bytes with no bound of 16; the owned form's
# `heapless::Vec<u8, 16>` is bounded), carried as its own item; a mistyped variable in the queryable undeclare path that only builds with
# session checks off; an unset index in the executor), a C++ `z_clone` overload, and the Zephyr
# module rebuilt on Kconfig (every feature switch is a Kconfig symbol, the switch definitions
# moved from CMakeLists.txt to `cmake/feature_config.cmake`, Zephyr 3.7 or later, no
# `CONFIG_POSIX_API`). No switch was added or dropped (49 before and after), which
# `upstream_switch_map.py` reads from the new file now (`pico_cmake_text`).
#
# FreeRTOS-Kernel, measured on the surface `freertos-sys` has (the R3361 list): every change
# in the files it compiles and the headers it binds is a version banner or the
# `tskKERNEL_VERSION_*` macros. The one code change of the release is in queue.c, in the queue
# set select functions (`xQueueSelectFromSet`, `xQueueSelectFromSetFromISR` now assert the
# handle and check the item size), which no wz source calls.
PINNED: dict[str, tuple[str, int]] = {
    "FreeRTOS/FreeRTOS-Kernel": ("MEASURED", 0),
    "eclipse-zenoh/zenoh": ("MEASURED", 0),
    "eclipse-zenoh/zenoh-c": ("MEASURED", 0),
    "eclipse-zenoh/zenoh-pico": ("MEASURED", 0),
    "lwip-tcpip/lwip": ("NO_RELEASES", 0),
    "newmassrael/scxml-core-engine": ("NO_RELEASES", 0),
    "zephyrproject-rtos/mbedtls": ("NO_RELEASES", 0),
    "zephyrproject-rtos/tf-psa-crypto": ("NO_RELEASES", 0),
    "zephyrproject-rtos/zephyr": ("PIN_NOT_A_RELEASE", 0),
}

# R2521 (open-debt item 711) — HOW FAR BEHIND IS TOO FAR, and it is deliberately
# undeclared.
#
# ## Why the question lives here and not in a register paragraph
#
# The table above says what the distance IS. Nothing said what distance is
# ACCEPTABLE, and that gap is not academic: item 578 built this gate so that
# "five minors behind" could not happen unnoticed again, 579 bumped the pins
# when the distance had reached NINE, and 581 carried the remainder. All three
# are closed — and the sentence that held "when do we bump" closed with them.
# Nobody removed it; it simply stopped existing, which is how a policy kept in
# prose dies. Item 711 was filed to hold the position and says the repair
# outright: pin the threshold HERE, as a ratchet, or the next closing chain
# takes it again.
#
# ## The decision, taken (owner, 2026-09-10)
#
# R2521 left this `None` and said the three alternatives were genuinely
# different projects: ⑴ track every release immediately, ⑵ open a bump ROUND
# once N releases behind, ⑶ bump only when a feature needs it. Asked directly,
# the owner chose ⑴ — track every release immediately.
#
# ## Why ⑴ is ZERO and not one
#
# The check below is `dist > threshold`, so the constant is how many releases
# behind are TOLERATED, not how many trigger the round. "Track every release"
# tolerates none, which is `0`. Declaring `1` would say "one release behind is
# fine", a different policy that nobody chose. The selftest drives exactly this
# case (`(0, [...])` in `threshold_cases`), so the reading is graded rather than
# asserted here.
#
# ## ⛔ R2537 (open-debt item 716) — WHAT THIS CONSTANT NO LONGER DOES
#
# It no longer FAILs, and the paragraph that used to stand here — "what arming
# it does immediately: it reds Layer U, on purpose" — described exactly that.
# The owner's decision of 2026-09-10 refined the policy: only a step the size of
# 1.11.0 opens a bump round. A count cannot express that (a patch and a minor
# are both one release), so `BUMP_GRADE` below became the round-opening
# predicate and THIS one became the DRIFT REPORT that feeds it context.
#
# Measured before the change, on this file's own committed functions: `judge`
# returns `("MEASURED", 1)` for a pin one PATCH behind, one MINOR behind and one
# MAJOR behind alike, and no value of this constant separates them — at 0 all
# three open a round and at 1 or more none of them does.
#
# ⛔ The MEASUREMENT is untouched, which is the half the docstring above
# protects. `PINNED` is still pinned in both directions and still REDs the
# moment any distance moves, so a patch is still loud; what changed is that
# being loud and owing a bump ROUND are now two different sentences.
#
# ⚠ THE SCOPE IS WIDER THAN THE QUESTION THAT SETTLED IT, and the correction
# belongs next to the decision rather than in a round summary that scrolls away.
# The question named the three zenoh pins at distance 1/1/2. The gate's derived
# population is SEVEN repositories, and FOUR are past zero:
#
#     FreeRTOS/FreeRTOS-Kernel   distance=3   V11.1.0 -> V11.3.1 (submodule)
#     eclipse-zenoh/zenoh-pico   distance=2   1.9.0-10-g3b3ab65c -> 1.10.1
#     eclipse-zenoh/zenoh        distance=1   1.10.0 -> 1.10.1
#     eclipse-zenoh/zenoh-c      distance=1   1.10.0 -> 1.10.1
#
# The policy does not change with scope — it is a rule about how far behind this
# project sits, not a per-repository judgement — so the decision stands as
# given. What the wider scope changes is the SIZE of the round it opens, and
# FreeRTOS-Kernel (which drags the MCU deploy targets) was not in the owner's
# view when they answered. If that is more than was meant, the value moves here
# and the gate follows; it does not move quietly anywhere else.
#
# ⭐ MEASURED, and it cuts the other way from item 711's own cost estimate: the
# zenoh family's move is 1.10.0 -> 1.10.1, a PATCH release. The entry feared a
# "판올림" that moves the grading basis of the whole catalog, which is what a
# minor bump does; a patch is a smaller thing. The re-verification item 579's
# four done-when clauses demand (Layer Z / Ewire / Ewirez / Epico + the config
# axis denominator) still has to RUN, because "a patch cannot break it" is a
# prediction and this workspace grades predictions by running them.
#
# ⛔ THIS DOES NOT CLOSE ITEM 711. The entry splits it: ⒜ keeping the table on
# the observation (paid R2501, and repeated every time upstream releases) and ⒝
# the bump itself. Arming the ratchet is the THRESHOLD half of ⒝ — the half that
# went missing when 578/579/581 all closed — not the bump. 711 closes when the
# bump round has run.
BUMP_THRESHOLD: int | None = 0


def threshold_findings(
    pinned: dict[str, tuple[str, int]], threshold: int | None
) -> list[str]:
    """Repos whose MEASURED distance is past `threshold`, worst first.

    `None` yields nothing: an undeclared threshold cannot be exceeded, and
    saying otherwise would make the gate red for a decision nobody has taken.
    Only `MEASURED` rows can be past it — `NO_RELEASES` and `PIN_NOT_A_RELEASE`
    carry a distance of 0 that means "not applicable", not "up to date".
    """
    if threshold is None:
        return []
    over = [
        (repo, dist)
        for repo, (verdict, dist) in pinned.items()
        if verdict == "MEASURED" and dist > threshold
    ]
    over.sort(key=lambda row: (-row[1], row[0]))
    return [f"{repo} is {dist} release(s) behind" for repo, dist in over]


# ── R2537 (open-debt item 716): the GRADE, which is what opens a round ──────
#
# ## The defect was the UNIT, not the value
#
# `distance` is defined at the top of this file as "how many releases upstream
# has published since the pinned one", so a PATCH and a MINOR are both one step.
# Measured on the committed code before this was written, and it is the whole
# argument:
#
#     judge("1.10.0", ["1.10.1", ...])  ->  ("MEASURED", 1)
#     judge("1.10.0", ["1.11.0", ...])  ->  ("MEASURED", 1)
#     judge("1.10.0", ["2.0.0",  ...])  ->  ("MEASURED", 1)
#
# All three identical, and NO value of `BUMP_THRESHOLD` separates them: at 0 all
# three open a round, at 1 or more none of them does. The owner's decision of
# 2026-09-10 — "from now on only something big like 1.11.0 opens a bump round" —
# is therefore not expressible as a count, whatever the count is set to. That is
# why this is a second predicate rather than a new number.
#
# ## What must NOT happen, and the shape that avoids it
#
# This file's own docstring forbids the obvious shortcut: `DISTANCE` is "not a
# budget somebody chose; it is the measurement, frozen". Turning the patch axis
# off would revive, on that axis, exactly the "five minors behind and nobody
# knew" that item 578 built this gate to prevent.
#
# So NOTHING about the measurement moves. `PINNED` stays pinned in BOTH
# directions and still REDs the moment upstream publishes anything at all — that
# red says "upstream moved, update the row". What changes is that a second,
# narrower predicate now says "open a bump ROUND", and only it reads the grade.
# Two different demands, which is why they are two predicates and not one
# constant with a new meaning.
#
# ## Every verdict is answered BY NAME, and an unanswered axis is RED
#
# Four of the seven derived repositories are `MEASURED`; the other three are
# `NO_RELEASES` x2 and `PIN_NOT_A_RELEASE` x1, and a semver grade is not a thing
# they have. A predicate that quietly skipped them would be the confident zero
# this workspace keeps paying for, so each verdict resolves to a NAMED answer
# and anything that resolves to none is `ungraded`, which FAILs.
#
# `ungraded` is not a formality. `semver` refuses a tag it cannot read whole —
# `1.9.0-10-g3b3ab65c`, the `git describe` shape a submodule pin takes, parses
# to nothing rather than silently to `1.9.0`. Reading a describe as its base tag
# is how a pin ten commits past a release would grade as being ON it.
_SEMVER = re.compile(r"^[vV]?(\d+)\.(\d+)\.(\d+)$")

# Ordered weakest to strongest; `bump_findings` compares by index, so the order
# IS the policy and there is no second table saying which outranks which.
GRADES = ("patch", "minor", "major")

# The smallest step that opens a bump round (owner, 2026-09-10). A patch is
# still measured, still printed, and does not open one.
BUMP_GRADE: str = "minor"


def semver(tag: str) -> tuple[int, int, int] | None:
    """`(major, minor, patch)`, or `None` for a tag this cannot read WHOLE.

    A partial read is worse than a refusal here: the grade is a comparison, and
    comparing a describe's base tag against a real release would report a pin
    that is ten commits past 1.9.0 as sitting exactly on it.
    """
    m = _SEMVER.match(tag.strip())
    if not m:
        return None
    return (int(m.group(1)), int(m.group(2)), int(m.group(3)))


def step(pin: tuple[int, int, int], tag: tuple[int, int, int]) -> str | None:
    """The grade of the move from `pin` to `tag`, or `None` if it is not ahead.

    `None` covers equal and BACKWARDS, and backwards is deliberately not an
    error here: a releases list can carry an older tag published later (a
    maintenance release on an old line), and that is not a reason to open a
    round on the new one.
    """
    if tag <= pin:
        return None
    if tag[0] != pin[0]:
        return "major"
    if tag[1] != pin[1]:
        return "minor"
    return "patch"


def release_grade(
    verdict: str, pin: str | None, tags: list[str], distance: int
) -> tuple[str, str]:
    """`(grade, why)` for one repository — a NAMED answer for every verdict.

    `grade` is one of `GRADES`, or `none` (nothing ahead of the pin), or
    `n/a` (the verdict has no release line to grade), or `ungraded` (an axis
    this could not answer, which the caller must treat as RED).

    The three non-`MEASURED` answers are derived FROM THE VERDICT, not from a
    list of repository names — so a repository that changes class changes its
    answer with it, and adding a repository cannot silently miss this axis.
    """
    if verdict == "NO_RELEASES":
        return ("n/a", "the releases API answered with an empty list, so there "
                       "is no release line to grade")
    if verdict == "PIN_NOT_A_RELEASE":
        return ("n/a", "the pin is not a point on the release line, so no step "
                       "from it has a grade")
    if verdict == "PIN_NOT_DERIVED":
        return ("ungraded", "no structure here explains this repository's pin, "
                            "so there is nothing to grade FROM")
    if verdict != "MEASURED":
        return ("ungraded", f"verdict {verdict} has no declared answer on this "
                            f"axis; give it one rather than letting it pass")
    if pin is None:
        return ("ungraded", "MEASURED without a pin, which cannot happen and "
                            "must not pass if it does")
    base = semver(pin)
    if base is None:
        return ("ungraded", f"the pin {pin!r} is not a whole semver, so the "
                            f"step from it cannot be graded")
    newer = tags[:distance]
    if not newer:
        return ("none", "nothing has been published since the pin")
    worst: str | None = None
    for tag in newer:
        ahead = semver(tag)
        if ahead is None:
            return ("ungraded", f"upstream tag {tag!r} is not a whole semver, "
                                f"so the step to it cannot be graded")
        moved = step(base, ahead)
        if moved is None:
            continue
        if worst is None or GRADES.index(moved) > GRADES.index(worst):
            worst = moved
    if worst is None:
        return ("none", "every release since the pin is at or behind it")
    return (worst, f"upstream published {newer[0]} since {pin}")


def bump_findings(graded: dict[str, tuple[str, str]], opens_at: str) -> list[str]:
    """Rows that OPEN A BUMP ROUND, strongest first, plus every ungraded row.

    An `ungraded` row is a finding whatever `opens_at` is: this axis exists to
    answer a question, and a repository it could not answer for is the one case
    where staying quiet would be indistinguishable from being satisfied.
    """
    floor = GRADES.index(opens_at)
    out: list[tuple[int, str, str]] = []
    for repo, (grade, why) in graded.items():
        if grade == "ungraded":
            out.append((len(GRADES), repo, f"{repo}: UNGRADED — {why}"))
        elif grade in GRADES and GRADES.index(grade) >= floor:
            out.append((GRADES.index(grade), repo,
                        f"{repo}: {grade} — {why}"))
    out.sort(key=lambda row: (-row[0], row[1]))
    return [line for _, _, line in out]


class Unmeasurable(RuntimeError):
    """The gate could not measure. Never a green."""


def tracked_paths() -> list[str]:
    out = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files"], capture_output=True, text=True, check=True
    )
    return out.stdout.split()


def github_repos(urls: frozenset[str]) -> dict[str, str]:
    """`owner/repo` for every derived GitHub URL, mapped back to the URL.

    A non-GitHub URL is not silently dropped — it is returned by
    [`unroutable_urls`] and reds, because a pin this gate cannot reach is the
    same blind spot as a pin it never looked for.
    """
    repos: dict[str, str] = {}
    for url in urls:
        m = re.match(r"(?:https://|git@)github\.com[:/](?P<owner>[^/]+)/(?P<repo>[^/]+)$", url)
        if not m:
            continue
        repo = m.group("repo")
        if repo.endswith(".git"):
            repo = repo[: -len(".git")]
        repos[f"{m.group('owner')}/{repo}"] = url
    return repos


def unroutable_urls(urls: frozenset[str]) -> list[str]:
    routed = set(github_repos(urls).values())
    return sorted(u for u in urls if u not in routed)


def submodule_pins() -> dict[str, str]:
    """`url -> base tag`, for every submodule whose checkout carries a tag.

    `git describe --tags` yields either the tag itself (`V11.1.0`) or the tag
    plus a distance (`1.9.0-10-g3b3ab65c`); the base tag is what the releases
    API can be asked about, so the suffix is stripped. A submodule with NO tags
    raises nothing here and simply does not appear — the caller decides whether
    that is `NO_RELEASES` (upstream publishes none) or a RED.
    """
    text = (ROOT / ".gitmodules").read_text(errors="replace")
    pins: dict[str, str] = {}
    for block in re.split(r"^\[submodule ", text, flags=re.M)[1:]:
        path = re.search(r"path\s*=\s*(\S+)", block)
        url = re.search(r"url\s*=\s*(\S+)", block)
        if not path or not url:
            continue
        got = subprocess.run(
            ["git", "-C", str(ROOT / path.group(1)), "describe", "--tags"],
            capture_output=True,
            text=True,
        )
        if got.returncode != 0:
            continue
        described = got.stdout.strip()
        base = re.sub(r"-\d+-g[0-9a-f]+$", "", described)
        if base:
            pins[url.group(1).rstrip("/")] = base
    return pins


PIN_GET = re.compile(r"\$\(pin_get (\w+)\)")


#: A pin file whose lines a step hands to the steps after it.
PIN_EXPORT = re.compile(r'([\w./-]+\.pin)\s*>>\s*"?\$GITHUB_ENV')


def exported_pins(workflow: str) -> dict[str, str]:
    """The `KEY=VALUE` lines of each pin file of the tree a step of the workflow hands to `$GITHUB_ENV`."""
    out: dict[str, str] = {}
    for named in PIN_EXPORT.findall(workflow):
        out.update(re.findall(r"^(\w+)=(\S+)$", (ROOT / named).read_text(encoding="utf-8"), re.M))
    return out


def pin_file_value(script: str, text: str, value: str) -> str:
    """`value` with a `$(pin_get KEY)` default resolved through the script's pin file.

    A script whose version default is `$(pin_get KEY)` keeps the pin in a data file
    (`install-zenoh-c.sh` and `scripts/zenoh-c-oracle.pin`) so that a host with no bash reads
    the same line. Left unresolved the default is the placeholder text itself, which the
    release-distance check then looks up as if it were a tag: the pin dropped out of every
    gate that derives the live pins, silently. The file is the one the script names in its own
    `PIN_FILE=` line, beside the script. A key the file does not hold leaves the placeholder
    in place, which is loud downstream rather than a quiet empty answer.
    """
    got = PIN_GET.fullmatch(value)
    named = re.search(r'^PIN_FILE=.*?/([\w.-]+\.pin)"', text, re.M)
    if not got or not named:
        return value
    try:
        lines = (ROOT / script).parent.joinpath(named.group(1)).read_text(encoding="utf-8").splitlines()
    except OSError:
        return value
    prefix = got.group(1) + "="
    for line in lines:
        if line.startswith(prefix) and line[len(prefix):]:
            return line[len(prefix):]
    return value


def script_pins(paths: list[str]) -> dict[str, str]:
    """`url -> pinned ref`, from a `git clone` whose ref is a shell/YAML variable.

    Two shapes, both of which this tree uses:
      * `git clone --branch "$VAR" URL` beside `VAR="${VAR:-VALUE}"`;
      * `git clone URL` followed by `checkout "$VAR"` beside a YAML `VAR: VALUE`, or in a
        workflow a step of which hands a pin file that holds it to `$GITHUB_ENV`.

    ⚠ LINE CONTINUATIONS ARE JOINED FIRST — `build-zenohd.sh` puts the URL on
    the line after `--branch "$V" \\`, and R2217 measured that a line-at-a-time
    scan misses exactly the repository this gate is most about.
    """
    pins: dict[str, str] = {}
    for path in paths:
        if not path.startswith(grc.UPSTREAM_SOURCES) or path == ".gitmodules":
            continue
        try:
            text = (ROOT / path).read_text(errors="replace")
        except OSError:
            continue
        if path.endswith(".pin"):
            # The third shape: a pin kept as data fetches the tag's archive.
            pins.update(grc.pin_file_sources(text))
            continue
        joined = text.replace("\\\n", " ")
        defaults = dict(re.findall(r'(\w+)="\$\{\1:-([^}"]+)\}"', joined))
        defaults.update(dict(re.findall(r"^\s*(\w+):\s*([0-9a-zA-Z._-]+)\s*$", joined, re.M)))
        defaults = {k: pin_file_value(path, joined, v) for k, v in defaults.items()}
        defaults.update(exported_pins(joined))
        for clone in re.findall(r"git\s+clone[^\n]*", joined):
            urls = re.findall(r"(?:https://|git@)\S+", clone)
            if not urls:
                continue
            url = urls[0].strip("\"' \\").rstrip("/")
            branch = re.search(r'--branch\s+"?\$\{?(\w+)\}?"?', clone)
            names = [branch.group(1)] if branch else []
            if not names:
                after = joined.split(clone, 1)[1][:400]
                names = re.findall(r'checkout\s+"?\$\{?(\w+)\}?"?', after)
            for name in names:
                if name in defaults:
                    pins[url] = defaults[name]
                    break
    return pins


def live_releases(repo: str) -> list[list[str]]:
    """`[tag, published_at]` rows newest-first, from the repository's own
    releases API. Only `--fetch` and `--watch` call this; the verdict reads the
    snapshot (see "The upstream answer is an input" below).

    Raises [`Unmeasurable`] when the call fails. An EMPTY list is a result, not
    a failure, and the difference is the whole of item 578's condition ③.
    """
    got = subprocess.run(
        ["gh", "api", f"repos/{repo}/releases?per_page=100", "--jq",
         ".[] | [.tag_name, .published_at] | @tsv"],
        capture_output=True,
        text=True,
    )
    if got.returncode != 0:
        raise Unmeasurable(f"{repo}: releases API failed: {got.stderr.strip()[:200]}")
    rows = [line.split("\t") for line in got.stdout.strip().splitlines() if line.strip()]
    if any(len(r) != 2 for r in rows):
        raise Unmeasurable(f"{repo}: releases API returned a row this gate cannot read")
    rows.sort(key=lambda r: (r[1], r[0]), reverse=True)
    return rows


def releases(repo: str, fetch=None) -> list[str]:
    """Tag names newest-first: from `fetch` when given, else the live API."""
    if fetch is not None:
        return fetch(repo)
    return [tag for tag, _ in live_releases(repo)]


def judge(pin: str | None, tags: list[str]) -> tuple[str, int]:
    if not tags:
        return ("NO_RELEASES", 0)
    if pin is None:
        return ("PIN_NOT_DERIVED", 0)
    if pin in tags:
        return ("MEASURED", tags.index(pin))
    return ("PIN_NOT_A_RELEASE", 0)


# ── R2229 (open-debt item 579): the SECOND question, inside the tree ────────
#
# The distance above is about upstream. This is about whether this tree agrees
# with ITSELF about which release it pins, and it was added because moving one
# pin turned out to touch SEVEN places: the script's default, a `rustup
# toolchain install` in the workflow, and five cache keys. A cache key naming
# the old release is the dangerous one — it restores an old binary under a new
# pin, and every lane then grades wz against a router nobody meant to run.
#
# ⚠ THE POPULATION IS STRUCTURAL, NOT A LIST OF PLACES SOMEBODY REMEMBERED.
# Two shapes, both of which are what the workflow actually writes:
#   * `rustup toolchain install` of a pinned release's channel — must take the
#     channel from the record (`<var>="$(python3 scripts/lib/upstream_release_distance.py
#     --toolchain <repo>)"` in the same step). A literal channel is refused: it is
#     the second copy of the release this tree moved off, and the record is the one
#     `--fetch` writes from the release itself. zenoh's channel must be installed
#     that way at least once (`record_installs`), because a check that finds no
#     install to hold reads the same as one that holds them all;
#   * `key: <name>-<version>-<os>-…` — the version must be one this tree pins
#     somewhere. Not "the zenoh one": ANY derived pin, so a key for a different
#     upstream is not forced to name zenoh's.
# Anything matching a shape and resolving to neither is RED. There is no
# exemption table, because a version literal that is allowed to mean nothing is
# how the workflow drifted from the script in the first place.
CACHE_KEY = re.compile(r"^\s*key:\s*[a-z0-9-]+?-(\d+\.\d+\.\d+)-[a-z]", re.M)
TOOLCHAIN_INSTALL = re.compile(r"rustup\s+toolchain\s+install\s+(\d+\.\d+\.\d+)")
# An install whose channel is a shell variable, and the record read that sets one.
TOOLCHAIN_INSTALL_VAR = re.compile(r'rustup\s+toolchain\s+install\s+"?\$\{?(\w+)\}?"?')
RECORD_READ = re.compile(
    r'\b(\w+)="\$\(python3? scripts/lib/upstream_release_distance\.py --toolchain '
    r'"?([\w./-]+)(?:@[^"\s)]*)?"?[^\n]*\)"'
)
# A step hands a variable to the steps after it through `$GITHUB_ENV` (platform.yml reads the
# router's channel in one step and installs it in the next).
ENV_EXPORT = re.compile(r'echo\s+"(\w+)=\$\{?(\w+)\}?"\s*>>\s*"?\$GITHUB_ENV"?')
# zenoh's own toolchain file fetched while a workflow runs: a second source for the fact the
# record holds, and a network read on every run.
NETWORK_TOOLCHAIN = re.compile(r"eclipse-zenoh/zenoh/[^\s\"']*rust-toolchain\.toml")
# A step of the workflow starts at a list item's dash, so a variable an install names is
# read from the step it is installed in and never from another step that reuses the name
# (zenoh-c's step sets `channel` from its checkout).
STEP_START = re.compile(r"(?m)^\s*- (?=[a-z-]+:)")
ZENOH_REPO = "eclipse-zenoh/zenoh"


def release_toolchain(repo: str, ref: str, fetch=None) -> str | None:
    """The channel `ref` of `repo` pins, read from its own `rust-toolchain.toml`."""
    if fetch is not None:
        return fetch(repo, ref)
    return live_toolchain(repo, ref)


def live_toolchain(repo: str, ref: str) -> str | None:
    """The live read behind [`release_toolchain`]: `None` when `ref` of `repo`
    has no `rust-toolchain.toml` (the API answers 404, the normal case for a C
    repository) or the file names no channel; [`Unmeasurable`] for any other
    failure, so a snapshot never records an outage as "no toolchain".
    """
    got = subprocess.run(
        ["gh", "api", f"repos/{repo}/contents/rust-toolchain.toml?ref={ref}", "--jq", ".content"],
        capture_output=True,
        text=True,
    )
    if got.returncode != 0:
        if "HTTP 404" in got.stderr:
            return None
        raise Unmeasurable(f"{repo}@{ref}: cannot read rust-toolchain.toml: "
                           f"{got.stderr.strip()[:200]}")
    import base64

    try:
        raw = base64.b64decode(got.stdout).decode("utf-8", "replace")
    except ValueError as exc:
        raise Unmeasurable(f"{repo}@{ref}: rust-toolchain.toml is not base64: {exc}") from None
    m = re.search(r'channel\s*=\s*"([^"]+)"', raw)
    return m.group(1) if m else None


def record_installs(workflow: str, repo: str) -> int:
    """How many `rustup toolchain install` steps of `workflow` take `repo`'s channel from
    the record: `--toolchain <repo>` (or `<repo>@<ref>`) read into the variable the step
    installs, or into a variable an earlier step exported through `$GITHUB_ENV`."""
    steps = STEP_START.split(workflow)

    def reads(step: str) -> set[str]:
        return {var for var, read in RECORD_READ.findall(step) if read == repo}

    exported = {name for step in steps for name, var in ENV_EXPORT.findall(step) if var in reads(step)}
    return sum(
        1
        for step in steps
        for var in TOOLCHAIN_INSTALL_VAR.findall(step)
        if var in reads(step) or var in exported
    )


def workflow_texts(root: pathlib.Path) -> dict[str, str]:
    """The text of every workflow under `root` and of every local action they run (by path from
    `root`): a step a workflow takes from `.github/actions/<name>/action.yml` installs a
    toolchain as surely as one written in the workflow, so both are held to the record."""
    github = root / ".github"
    paths = [*(github / "workflows").glob("*.yml"), *(github / "workflows").glob("*.yaml"),
             *(github / "actions").glob("*/action.yml"), *(github / "actions").glob("*/action.yaml")]
    return {str(path.relative_to(root)): path.read_text(errors="replace") for path in sorted(paths)}


def pin_consistency(workflows: dict[str, str], pins: dict[str, str]) -> list[str]:
    """Complaints about version literals in the workflows (`name -> text`) that no pin
    explains, and about a toolchain whose channel is not taken from the record."""
    bad: list[str] = []
    known = set(pins.values())
    for name, workflow in sorted(workflows.items()):
        for version in sorted(set(CACHE_KEY.findall(workflow))):
            if version not in known:
                bad.append(
                    f"{name}: cache key names {version}, which no pin in this tree derives "
                    f"(derived: {sorted(known)})"
                )
        for channel in sorted(set(TOOLCHAIN_INSTALL.findall(workflow))):
            bad.append(
                f"{name}: installs toolchain {channel} as a literal; a pinned "
                f"release's channel is read from the record "
                f"(`upstream_release_distance.py --toolchain <repo>`)"
            )
        code = "\n".join(line for line in workflow.splitlines() if not line.lstrip().startswith("#"))
        if NETWORK_TOOLCHAIN.search(code):
            bad.append(
                f"{name}: fetches {ZENOH_REPO}'s rust-toolchain.toml while it runs; the "
                f"record holds that channel (`--toolchain {ZENOH_REPO}`)"
            )
    if sum(record_installs(text, ZENOH_REPO) for text in workflows.values()) == 0:
        bad.append(
            f"no step of any workflow installs {ZENOH_REPO}'s channel from the record "
            f"(`--toolchain {ZENOH_REPO}`), so there is no install to hold to it"
        )
    return bad


# ── 2026-11-07: the upstream answer is an INPUT, read from the tree ─────────
#
# Until this date the verdict called the releases API itself, so it was a
# function of the tree AND of the moment it ran: one commit could be green on
# Monday and red on Tuesday, a machine without `gh` and a token could not judge
# it, and no verdict could be kept against the tree's content. Two different
# questions were sharing one command:
#
#   * "does this tree agree with what upstream had published when its pins were
#     last read?" -- the rows of `PINNED`, the bump grade, the workflow's cache
#     keys and toolchain. That is a verdict on the tree.
#   * "has upstream published since?" -- a fact about the world. It is not a
#     verdict on any commit, and running it on every push is what made the lane
#     need the network.
#
# So the API's answer is recorded in the tree (`SNAPSHOT`), with the sha256 of
# its body written beside it, and the verdict reads only that. `--fetch` writes
# it, where `gh` is authenticated; `--watch` compares it with the live API and
# FAILS when upstream has moved, and runs on a schedule in its own workflow, out
# of the check set. Item 578's condition ③ holds on both sides: the verdict
# fails when the snapshot is absent, damaged or does not cover the tree's
# population, and the watch fails when it cannot reach the API.
#
# ⚠ A pin bump now refreshes the snapshot in the same commit: the verdict refuses
# a pinned ref the snapshot holds no toolchain answer for, and a repository the
# snapshot holds no releases for. That is the coupling the old live read gave
# for free, made explicit.
SNAPSHOT = ROOT / "scripts" / "lib" / "upstream_releases.json"
SNAPSHOT_SCHEMA = 1
#: The body's optional section of declared moves, `{repo: {"ref": ..., "toolchain": ...}}`
#: ([`declared_next`]); absent while none is declared, so a body without one is unchanged.
DECLARED = "declared"


class SnapshotStale(Unmeasurable):
    """The snapshot does not answer for the tree's current population."""


def body_digest(body: dict) -> str:
    canonical = json.dumps(body, sort_keys=True, separators=(",", ":"), ensure_ascii=True)
    return hashlib.sha256(canonical.encode("ascii")).hexdigest()


def render_snapshot(body: dict, fetched_at: str) -> str:
    doc = {
        "schema": SNAPSHOT_SCHEMA,
        "fetched_at": fetched_at,
        "written_by": "python3 scripts/lib/upstream_release_distance.py --fetch",
        "sha256": body_digest(body),
        "body": body,
    }
    return json.dumps(doc, indent=1, sort_keys=True) + "\n"


def parse_snapshot(text: str) -> dict:
    """The snapshot's body, or [`Unmeasurable`] naming why it cannot be read.

    The digest covers the body only, so a refresh that changes nothing upstream
    changes `fetched_at` and nothing the verdict reads. A body that disagrees
    with its digest was not written by `--fetch` (a hand edit, or a merge that
    mixed two fetches), and it is refused rather than judged.
    """
    try:
        doc = json.loads(text)
    except ValueError as exc:
        raise Unmeasurable(f"the snapshot is not JSON: {exc}") from None
    if not isinstance(doc, dict) or doc.get("schema") != SNAPSHOT_SCHEMA:
        raise Unmeasurable(f"the snapshot is not schema {SNAPSHOT_SCHEMA}")
    body = doc.get("body")
    if (
        not isinstance(body, dict)
        or not isinstance(body.get("releases"), dict)
        or not isinstance(body.get("toolchains"), dict)
    ):
        raise Unmeasurable("the snapshot has no `releases` and `toolchains` body")
    declared = body.get(DECLARED, {})
    if not isinstance(declared, dict) or not all(
        isinstance(move, dict) and isinstance(move.get("ref"), str)
        and isinstance(move.get("toolchain"), (str, type(None)))
        for move in declared.values()
    ):
        raise Unmeasurable(f"the snapshot's `{DECLARED}` is not a table of moves "
                           f"(repository -> ref and toolchain)")
    if doc.get("sha256") != body_digest(body):
        raise Unmeasurable(
            "the snapshot's body does not match its sha256, so --fetch did not "
            "write it; fetch again rather than editing it"
        )
    return body


def load_snapshot(path: pathlib.Path = SNAPSHOT) -> dict:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise Unmeasurable(f"cannot read the snapshot {path.relative_to(ROOT)}: {exc}") from None
    return parse_snapshot(text)


def population() -> tuple[dict[str, str], dict[str, str], list[str]]:
    """`(repos, pins, stray)`: what this tree fetches, what it pins, and the
    URLs no releases API can be asked about."""
    paths = tracked_paths()
    urls = grc.upstream_urls(paths)
    pins = {**submodule_pins(), **script_pins(paths)}
    return github_repos(urls), pins, unroutable_urls(urls)


def toolchain_key(repo: str, ref: str) -> str:
    return f"{repo}@{ref}"


def declared_next(repos: dict[str, str], pins: dict[str, str]) -> dict[str, str]:
    """`{repo: ref}` of each release a pin is declared to move to and does not name yet: the
    router's (`NEXT` in scripts/lib/router_pin_warm.py). The record holds its toolchain under
    `declared`, so its router is built and saved on main before the landing that moves the pin,
    which pre-push gate 0w holds back until it is.

    `declared` is keyed by repository, one move each, and not by `<repo>@<ref>` as
    `toolchains` is: what reads the record by that spelling (`[tools.rust-upstream-zenoh]` in
    bx.toml) is given the pinned ref's channel and no other, while a move is only declared."""
    import router_pin_warm  # its gate reads this module; read here when asked, not at import

    nxt = router_pin_warm.NEXT
    url = repos.get(ZENOH_REPO)
    if not nxt or url is None or pins.get(url) == nxt:
        return {}
    return {ZENOH_REPO: nxt}


def fetch_body(repos: dict[str, str], pins: dict[str, str],
               rel=live_releases, tc=live_toolchain, nexts: dict[str, str] | None = None) -> dict:
    """Everything the verdict reads from upstream, for this population, and the toolchain of
    the release a pin is declared to move to (`nexts`, [`declared_next`]), when one is.

    Any [`Unmeasurable`] propagates: a body with a hole in it is never written.
    """
    body: dict = {"releases": {}, "toolchains": {}}
    for repo, url in sorted(repos.items()):
        body["releases"][repo] = rel(repo)
        ref = pins.get(url)
        if ref is not None:
            body["toolchains"][toolchain_key(repo, ref)] = tc(repo, ref)
    declared = {repo: {"ref": ref, "toolchain": tc(repo, ref)}
                for repo, ref in sorted((nexts or {}).items())}
    if declared:
        body[DECLARED] = declared
    return body


def snapshot_fetchers(body: dict, repos: dict[str, str], pins: dict[str, str],
                      nexts: dict[str, str] | None = None):
    """`(fetch, tc_fetch, stale)` serving [`run`] from a snapshot body.

    `stale` names entries the tree no longer asks about, and a declared move (`nexts`) the
    snapshot holds no toolchain for; the fetchers raise [`SnapshotStale`] for anything it asks
    about and the snapshot lacks. All mean "fetch again", and all fail the verdict.
    """
    wanted_tc = {
        toolchain_key(repo, pins[url]) for repo, url in repos.items() if url in pins
    }
    held = body.get(DECLARED, {})
    nexts = nexts or {}
    stale = [f"the snapshot holds releases for {repo}, which this tree no longer fetches"
             for repo in sorted(set(body["releases"]) - set(repos))]
    stale += [f"the snapshot holds a toolchain answer for {key}, which no pin names now"
              for key in sorted(set(body["toolchains"]) - wanted_tc)]
    stale += [f"the snapshot holds no toolchain answer for {toolchain_key(repo, ref)}, which a "
              f"pin is declared to move to"
              for repo, ref in sorted(nexts.items()) if held.get(repo, {}).get("ref") != ref]
    stale += [f"the snapshot holds a declared move of {repo} to {held[repo]['ref']}, which no "
              f"pin is declared to move to now"
              for repo in sorted(set(held) - set(nexts))]

    def fetch(repo: str) -> list[str]:
        if repo not in body["releases"]:
            raise SnapshotStale(f"{repo}: the snapshot holds no releases for it")
        return [row[0] for row in body["releases"][repo]]

    def tc_fetch(repo: str, ref: str) -> str | None:
        key = toolchain_key(repo, ref)
        if key not in body["toolchains"]:
            raise SnapshotStale(f"{key}: the snapshot holds no toolchain answer for this pin")
        return body["toolchains"][key]

    return fetch, tc_fetch, stale


def body_changes(old: dict, new: dict) -> list[str]:
    """What differs between two bodies, one line per repository or pin."""
    lines: list[str] = []
    for repo in sorted(set(old["releases"]) | set(new["releases"])):
        if repo not in old["releases"]:
            lines.append(f"{repo}: not in the snapshot")
            continue
        if repo not in new["releases"]:
            lines.append(f"{repo}: in the snapshot, no longer fetched")
            continue
        was = {row[0] for row in old["releases"][repo]}
        now = {row[0] for row in new["releases"][repo]}
        if now - was:
            lines.append(f"{repo}: published {', '.join(sorted(now - was))}")
        if was - now:
            lines.append(f"{repo}: withdrew {', '.join(sorted(was - now))}")
        if (now == was) and old["releases"][repo] != new["releases"][repo]:
            lines.append(f"{repo}: the same tags with other publication times")
    for key in sorted(set(old["toolchains"]) | set(new["toolchains"])):
        a, b = old["toolchains"].get(key, "<absent>"), new["toolchains"].get(key, "<absent>")
        if key not in old["toolchains"] or key not in new["toolchains"] or a != b:
            lines.append(f"{key}: toolchain {a} -> {b}")
    was, now = old.get(DECLARED, {}), new.get(DECLARED, {})
    for repo in sorted(set(was) | set(now)):
        if was.get(repo) != now.get(repo):
            a, b = (f"{m['ref']} on {m['toolchain']}" if m else "<none>"
                    for m in (was.get(repo), now.get(repo)))
            lines.append(f"{repo}: declared move {a} -> {b}")
    return lines


def toolchain_disagreement(body: dict, key: str, channel: str) -> str | None:
    """Why `channel` is not what the snapshot `body` records for `key` (`<repo>@<ref>`),
    or `None` when it is, or when the snapshot holds no answer for `key`.

    The recorded channel is what the build machines are given (`[tools.rust-upstream-zenoh]`
    in bx.toml reads it from the snapshot), and a provisioning script reads the channel from
    the checkout it builds; this is where the two are held to each other. A ref no pin names
    has no answer to be held to, so a build of another release is not refused here.
    """
    toolchains = body["toolchains"]
    if key not in toolchains or toolchains[key] == channel:
        return None
    recorded = toolchains[key] if toolchains[key] is not None else "no toolchain"
    return (f"the checkout of {key} declares toolchain {channel}, and "
            f"{SNAPSHOT.relative_to(ROOT)} records {recorded} for it")


def recorded_toolchain(body: dict, spec: str) -> str:
    """The channel the snapshot `body` records for the one pinned ref of `spec`'s repository.

    `spec` is `<repo>` or `<repo>@<ref>`; with a ref, it must be the pinned one or the one the
    pin is declared to move to ([`declared_next`]), so a workflow that reads its version from a
    script (`ZENOHD_VERSION`) is refused when the script and the record name different releases.
    Without a ref it is the pinned one's.

    The workflow installs an upstream oracle's channel from here, so the release is written once
    (the snapshot `--fetch` writes) and not again as a literal beside it. [`Unmeasurable`] when
    the snapshot holds no ref of `repo` or more than one (it answers only for the pins, and the
    verdict refuses an answer no pin names), or records no toolchain for it.
    """
    repo, _, ref = spec.partition("@")
    keys = sorted(k for k in body["toolchains"] if k.startswith(f"{repo}@"))
    if len(keys) != 1:
        raise Unmeasurable(f"the snapshot holds {len(keys)} pinned ref(s) of {repo} "
                           f"({', '.join(keys) or 'none'}), and one is asked for")
    key, channel = keys[0], body["toolchains"][keys[0]]
    if ref and spec != key:
        moved = body.get(DECLARED, {}).get(repo)
        if moved is None or moved["ref"] != ref:
            also = f", and its declared move is to {moved['ref']}" if moved else ""
            raise Unmeasurable(f"{spec} was asked for, and the snapshot's pinned ref is {key}{also}")
        key, channel = spec, moved["toolchain"]
    if not channel:
        raise Unmeasurable(f"the snapshot records no toolchain for {key}")
    return channel


def declared_toolchains(repos: dict[str, str], pins: dict[str, str],
                        tc_fetch=None) -> tuple[set[str], list[str]]:
    """The channels the pinned releases declare, plus failures.

    A snapshot without an answer for a pin is a failure. A live read that fails
    is recorded and passed over, as it always was: a repository without a
    `rust-toolchain.toml` matters only if the workflow installs a channel, and
    [`pin_consistency`] decides that.
    """
    toolchains: set[str] = set()
    failures: list[str] = []
    for repo, url in sorted(repos.items()):
        ref = pins.get(url)
        if ref is None:
            continue
        try:
            channel = release_toolchain(repo, ref, fetch=tc_fetch)
        except SnapshotStale as exc:
            failures.append(str(exc))
            continue
        except Unmeasurable:
            continue
        if channel:
            toolchains.add(channel)
    return toolchains, failures


def run(fetch=None, tc_fetch=None, stale: list[str] | None = None) -> int:
    repos, pins, stray = population()

    observed: dict[str, tuple[str, int]] = {}
    # R2537 (item 716) — the TAGS are kept, not discarded. `judge` reduces them
    # to an index, and an index cannot say whether the releases it counted were
    # patches or minors; the grade axis below needs the tags themselves.
    graded: dict[str, tuple[str, str]] = {}
    failures: list[str] = []
    for repo, url in sorted(repos.items()):
        try:
            tags = releases(repo, fetch=fetch)
        except Unmeasurable as exc:
            failures.append(str(exc))
            continue
        verdict, distance = judge(pins.get(url), tags)
        observed[repo] = (verdict, distance)
        graded[repo] = release_grade(verdict, pins.get(url), tags, distance)

    # The workflow's own version literals, checked against the pins above. A
    # `rustup toolchain install` is only meaningful next to the release that
    # declares that channel, so the declared set is derived per pinned repo.
    toolchains, tc_failures = declared_toolchains(repos, pins, tc_fetch)
    failures.extend(tc_failures)
    failures.extend(stale or [])
    workflow_dir = ROOT / ".github" / "workflows"
    drift: list[str] = []
    try:
        workflows = workflow_texts(ROOT)
        if workflows:
            drift = pin_consistency(workflows, pins)
        else:
            failures.append(f"no workflow under {workflow_dir.relative_to(ROOT)} to read")
    except OSError as exc:
        failures.append(f"cannot read the workflows under {workflow_dir}: {exc}")

    print(f"upstream-release-distance: {len(repos)} repository(ies) derived from the tree")
    for repo in sorted(observed):
        verdict, distance = observed[repo]
        pinned = PINNED.get(repo)
        mark = "  " if pinned == observed[repo] else "!!"
        print(f"  {mark} {repo:38s} {verdict:18s} distance={distance}")
    print(f"  workflow pin consistency: {len(drift)} complaint(s); "
          f"channels declared by pinned releases: {sorted(toolchains)}")

    bad = False
    if drift:
        bad = True
        print("upstream-release-distance: FAIL — the workflow disagrees with the pins:")
        for line in drift:
            print(f"    {line}")
        print("    A cache key or toolchain naming the old release restores the old")
        print("    binary under the new pin, and every lane then grades wz against a")
        print("    router nobody meant to run.")
    if stray:
        bad = True
        print("upstream-release-distance: FAIL — a derived URL this gate cannot route:")
        for url in stray:
            print(f"    {url}")
        print("    Every upstream must be reachable by the releases API, or the")
        print("    distance question simply goes unasked for it.")
    if failures:
        bad = True
        print("upstream-release-distance: FAIL — could not measure:")
        for line in failures:
            print(f"    {line}")
        print("    A gate that cannot measure must not report green (item 578 ③).")
        if stale is not None:
            print("    The verdict reads the snapshot only. Where `gh` is authenticated,")
            print("    run `python3 scripts/lib/upstream_release_distance.py --fetch`")
            print("    and commit scripts/lib/upstream_releases.json with this change.")
    for repo in sorted(set(observed) | set(PINNED)):
        want, got = PINNED.get(repo), observed.get(repo)
        if repo not in observed and repo not in failures:
            if repo not in {r for r in repos}:
                bad = True
                print(f"upstream-release-distance: FAIL — pinned row {repo} names a")
                print("    repository the tree no longer fetches; drop the row.")
            continue
        if want is None:
            bad = True
            print(f"upstream-release-distance: FAIL — {repo} is fetched by this tree")
            print(f"    and carries no pinned row. Observed {got[0]} distance={got[1]}.")
        elif want != got:
            bad = True
            print(f"upstream-release-distance: FAIL — {repo}: pinned {want[0]}"
                  f" distance={want[1]}, observed {got[0]} distance={got[1]}.")
            if got[0] == "MEASURED" and want[0] == "MEASURED" and got[1] > want[1]:
                print("    Upstream published a release. Moving THIS ROW is the")
                print("    maintenance; bumping the real pin is a round of its own,")
                print("    and open-debt item 711 owes it.")
                # R2521 — this used to name item 579, which is CLOSED (R2236),
                # as are 578 and 581 above it. The sentence was true when it was
                # written and became a pointer at nobody, which is precisely what
                # item 711 was filed to hold. A gate that names a closed owner
                # tells a reader to go nowhere.
    if any(v[0] == "PIN_NOT_DERIVED" for v in observed.values()):
        print("    PIN_NOT_DERIVED means the tree fetches a repository whose pin no")
        print("    structure here explains. Add the shape, never an exception.")
    # R2521 (open-debt item 711) — the THRESHOLD, reported on every run whether
    # or not it is declared. An undeclared one is the state item 711 exists for,
    # and printing it is what keeps the question from disappearing again the way
    # it did when 578/579/581 closed.
    if BUMP_THRESHOLD is None:
        worst = max(
            (d for v, d in PINNED.values() if v == "MEASURED"), default=0
        )
        print("upstream-release-distance: NO BUMP THRESHOLD IS DECLARED — open-debt")
        print("    item 711 owes that decision, and it is the owner's: track every")
        print("    release, open a round at N behind, or bump only when a feature")
        print(f"    needs it. Furthest behind right now: {worst} release(s).")
        print("    This is a REPORT, not a failure: a gate must not red for a")
        print("    decision nobody has taken. Set `BUMP_THRESHOLD` and the check")
        print("    below starts enforcing it.")
    else:
        over = threshold_findings(PINNED, BUMP_THRESHOLD)
        if over:
            # R2537 (item 716) — REPORTED, not failed, and the distinction is
            # the owner's decision of 2026-09-10. Drift past the threshold is
            # still measured and still named here; what it no longer does on its
            # own is open a bump ROUND. The grade axis below decides that.
            #
            # ⛔ This is NOT the measurement being turned off. `PINNED` above is
            # pinned in both directions and REDs the moment any of these numbers
            # moves, so "five minors behind and nobody knew" still cannot happen
            # — it reds as a stale ROW rather than as an owed round.
            print("upstream-release-distance: drift past the declared threshold of")
            print(f"    {BUMP_THRESHOLD} release(s) — measured, and not on its own")
            print("    a reason to open a round:")
            for line in over:
                print(f"    {line}")
        else:
            print(
                f"upstream-release-distance: threshold {BUMP_THRESHOLD} release(s),"
                " and nothing is past it."
            )
    # ── R2537 (open-debt item 716): the GRADE axis, which opens rounds ──────
    #
    # Printed for EVERY derived repository, including the ones that have no
    # grade, because an axis that reports only its findings cannot be told from
    # one that examined nobody. The population is asserted against the row count
    # for the same reason: a zero here would otherwise read as "all clear".
    print(f"  bump grade: opens at `{BUMP_GRADE}` or above; "
          f"{len(graded)} repository(ies) answered")
    for repo in sorted(graded):
        grade, why = graded[repo]
        print(f"    {repo:38s} {grade:9s} {why}")
    if observed and not graded:
        bad = True
        print("upstream-release-distance: FAIL — repositories were measured and NONE")
        print("    was graded, so this axis examined nobody. A population of zero")
        print("    must not report all clear.")
    opens = bump_findings(graded, BUMP_GRADE)
    if opens:
        bad = True
        print("upstream-release-distance: FAIL — a bump ROUND is owed; upstream has")
        print(f"    published a `{BUMP_GRADE}`-or-greater step since these pins:")
        for line in opens:
            print(f"    {line}")
        print("    The bump is a ROUND (Layer Z / Ewire re-verification comes")
        print("    with it); open-debt item 579's four done-when clauses are the")
        print("    template, and item 711 holds the position now.")
    else:
        print(f"upstream-release-distance: no repository is a `{BUMP_GRADE}` or"
              " greater step behind, so no bump round is owed.")
    print("upstream-release-distance:", "FAIL" if bad else "OK")
    return 1 if bad else 0


FIXTURE_TAGS = {
    "a/one": ["v3", "v2", "v1"],
    "a/two": [],
}


def selftest() -> int:
    """Drive [`judge`] and the measurement/observation split against fixtures.

    ⚠ The fixtures are shapes THE OLD ANSWER WOULD HAVE SWALLOWED: an empty
    release list (which a gate that treated "no data" as "nothing to do" would
    call green) and a pin absent from a non-empty list (which a gate comparing
    only the newest tag would call up to date).
    """
    cases = [
        (("v1", FIXTURE_TAGS["a/one"]), ("MEASURED", 2)),
        (("v3", FIXTURE_TAGS["a/one"]), ("MEASURED", 0)),
        (("v9", FIXTURE_TAGS["a/one"]), ("PIN_NOT_A_RELEASE", 0)),
        ((None, FIXTURE_TAGS["a/one"]), ("PIN_NOT_DERIVED", 0)),
        (("v1", FIXTURE_TAGS["a/two"]), ("NO_RELEASES", 0)),
        ((None, FIXTURE_TAGS["a/two"]), ("NO_RELEASES", 0)),
    ]
    bad = 0
    for (pin, tags), want in cases:
        got = judge(pin, tags)
        if got != want:
            bad += 1
            print(f"  selftest FAIL: judge({pin!r}, {tags!r}) = {got}, want {want}")

    # A pin kept in a data file is a pin: the installer's default is `$(pin_get KEY)`, and the
    # derived ref must be the file's version, not that placeholder.
    pin_text = (ROOT / "scripts" / "zenoh-c-oracle.pin").read_text(encoding="utf-8")
    want_version = next(
        line.split("=", 1)[1] for line in pin_text.splitlines() if line.startswith("ZENOH_C_VERSION=")
    )
    derived = script_pins(["scripts/zenoh-c-oracle.pin"])
    if derived != {"https://github.com/eclipse-zenoh/zenoh-c": want_version}:
        bad += 1
        print(f"  selftest FAIL: the zenoh-c pin file derives {derived}, want [{want_version!r}]")
    # A pin a workflow takes from a file through `$GITHUB_ENV` is one too. Red if the clone's ref is
    # looked for in the workflow alone, or if a file some step only prints is read for one it hands on.
    zephyr_ref = re.search(r"^ZEPHYR_REF=(\w+)$", (ROOT / "deploy" / "zephyr.pin").read_text(encoding="utf-8"), re.M)
    derived = script_pins([".github/workflows/ci.yml"])
    if not zephyr_ref or derived.get("https://github.com/zephyrproject-rtos/zephyr") != zephyr_ref.group(1):
        bad += 1
        print(f"  selftest FAIL: the workflow derives {derived}, want zephyr at the pin of deploy/zephyr.pin")
    if exported_pins("run: cat deploy/zephyr.pin\n") != {}:
        bad += 1
        print("  selftest FAIL: a pin file no step hands to the environment was read as one that is")
    if grc.pin_file_sources("# P_SOURCE_URL=https://github.com/o/r/archive/refs/tags/@VERSION@.tar.gz\n"
                     "P_VERSION=1\n"):
        bad += 1
        print("  selftest FAIL: a commented-out source URL was read as a pin")
    if pin_file_value("scripts/install-zenoh-c.sh", "no PIN_FILE line here", "$(pin_get X)") != "$(pin_get X)":
        bad += 1
        print("  selftest FAIL: a script that names no pin file resolved a placeholder anyway")

    # R2521 (open-debt item 711) — THE THRESHOLD IS GRADED, not merely declared.
    #
    # A constant nothing checks is prose in a constant's clothing, which is the
    # failure this whole mechanism exists to end. So the four answers are driven:
    # undeclared yields nothing (the gate must not red for an undecided policy),
    # a distance past the line is reported WORST FIRST, a distance exactly on it
    # is not past it, and the not-applicable verdicts never count as "behind" —
    # `NO_RELEASES` carries a 0 that means the question does not apply, and a
    # threshold reading it as "up to date" would be the confident zero this
    # workspace keeps paying for.
    table = {
        "a/behind": ("MEASURED", 5),
        "a/edge": ("MEASURED", 2),
        "a/close": ("MEASURED", 1),
        # ⚠ A NON-ZERO distance on a NOT-APPLICABLE verdict, which the live table
        # cannot produce and which is exactly why it is here. MEASURED: with
        # every non-measured row carrying 0, `dist > threshold` is false for them
        # whatever the filter does, so the first draft of these cases stayed
        # GREEN when the `verdict == "MEASURED"` guard was deleted — a control
        # that graded nothing. The filter is what keeps "the question does not
        # apply" from being read as "behind", and this row is what makes that
        # claim falsifiable.
        "a/none": ("NO_RELEASES", 9),
        "a/tagless": ("PIN_NOT_A_RELEASE", 4),
    }
    threshold_cases = [
        (None, []),
        (2, ["a/behind is 5 release(s) behind"]),
        (0, [
            "a/behind is 5 release(s) behind",
            "a/edge is 2 release(s) behind",
            "a/close is 1 release(s) behind",
        ]),
        (5, []),
    ]
    for threshold, want_lines in threshold_cases:
        got_lines = threshold_findings(table, threshold)
        if got_lines != want_lines:
            bad += 1
            print(
                f"  selftest FAIL: threshold_findings(threshold={threshold!r})"
                f" = {got_lines}, want {want_lines}"
            )

    # ── R2537 (open-debt item 716): THE BOUNDARY, GRADED FROM BOTH SIDES ────
    #
    # The item's first done-when, in as many words: "1.11.0 opens and 1.10.2
    # does not", BOTH arms, because one arm cannot grade a boundary. A suite
    # holding only the opening arm passes on a predicate that opens on
    # everything; one holding only the closing arm passes on a predicate that
    # opens on nothing. So both are here and both are named.
    #
    # ⚠ The population on the live tree is currently ZERO — every MEASURED row
    # sits at distance 0 since R2529, so `newer` is empty for all four and the
    # grade is `none` everywhere. That is exactly the state in which a real run
    # cannot exercise this, which is why the arms below are fixtures rather than
    # a reading of `PINNED`: an arm that only runs when upstream happens to have
    # released is an arm nobody is grading today.
    grade_cases = [
        # (label, verdict, pin, tags, distance) -> expected grade
        ("a PATCH does not open a round",
         ("MEASURED", "1.10.0", ["1.10.2", "1.10.1", "1.10.0"], 2), "patch"),
        ("a MINOR opens a round",
         ("MEASURED", "1.10.0", ["1.11.0", "1.10.0"], 1), "minor"),
        ("a MAJOR opens a round",
         ("MEASURED", "1.10.0", ["2.0.0", "1.10.0"], 1), "major"),
        # The strongest step in the window wins, not the newest one: upstream
        # publishing 1.11.0 and then a 1.11.1 must still open the round.
        ("the strongest step in the window is the grade",
         ("MEASURED", "1.10.0", ["1.11.1", "1.11.0", "1.10.0"], 2), "minor"),
        ("nothing published since the pin has no grade",
         ("MEASURED", "1.10.0", ["1.10.0", "1.9.0"], 0), "none"),
        # The three NOT-MEASURED verdicts, each answered BY NAME. The item's
        # third done-when: an axis with no answer must red, so these must come
        # back `n/a` rather than falling through to a default.
        #
        # ⚠ THE GRADE ALONE IS NOT ENOUGH TO GRADE THIS, and a damage probe is
        # what said so. Deleting the `PIN_NOT_DERIVED` branch outright left the
        # suite GREEN, because the catch-all below it returns `ungraded` too —
        # the verdict was right and the NAMING, which is what the item asks for,
        # was gone. So each of these also pins a phrase only its own branch
        # produces. The catch-all stays as a backstop; what it may not do is
        # stand in for an answer silently.
        ("NO_RELEASES is answered, not skipped",
         ("NO_RELEASES", "1.0.0", [], 0), "n/a", "empty list"),
        ("PIN_NOT_A_RELEASE is answered, not skipped",
         ("PIN_NOT_A_RELEASE", "deadbeef", ["1.0.0"], 0), "n/a",
         "not a point on the release line"),
        ("PIN_NOT_DERIVED is UNGRADED, which reds",
         ("PIN_NOT_DERIVED", None, ["1.0.0"], 0), "ungraded",
         "nothing to grade FROM"),
        # A `git describe` pin must NOT be read as its base tag. If it were,
        # a pin ten commits past 1.9.0 would grade as sitting exactly on it.
        ("a describe-shaped pin is ungraded, never its base tag",
         ("MEASURED", "1.9.0-10-g3b3ab65c", ["1.11.0", "1.9.0-10-g3b3ab65c"], 1),
         "ungraded"),
        ("an unreadable upstream tag is ungraded",
         ("MEASURED", "1.10.0", ["release-candidate", "1.10.0"], 1), "ungraded"),
        # The `V` prefix is real: FreeRTOS-Kernel tags are `V11.3.1`.
        ("a V-prefixed tag family grades like any other",
         ("MEASURED", "V11.1.0", ["V11.3.1", "V11.1.0"], 1), "minor"),
    ]
    for case in grade_cases:
        label, (verdict, pin, tags, distance), want_grade = case[:3]
        want_why = case[3] if len(case) > 3 else None
        got_grade, why = release_grade(verdict, pin, tags, distance)
        if got_grade != want_grade:
            bad += 1
            print(f"  selftest FAIL: {label} — grade {got_grade!r}, want {want_grade!r}")
        if not why:
            bad += 1
            print(f"  selftest FAIL: {label} — the answer carries no reason")
        if want_why is not None and want_why not in why:
            bad += 1
            print(f"  selftest FAIL: {label} — the reason is {why!r}, which does not"
                  f" name this verdict's own answer ({want_why!r}); a catch-all"
                  f" standing in for a named branch is what this pins")

    # And the PREDICATE over those grades, which is where the boundary actually
    # lives. Driven as a table so the two arms sit next to each other and a
    # change that collapses them fails visibly.
    boundary = {
        "a/patch": ("patch", "1.10.2 since 1.10.0"),
        "a/minor": ("minor", "1.11.0 since 1.10.0"),
        "a/major": ("major", "2.0.0 since 1.10.0"),
        "a/none": ("none", "nothing since the pin"),
        "a/na": ("n/a", "no release line"),
        "a/broken": ("ungraded", "a tag this cannot read"),
    }
    opens = bump_findings(boundary, "minor")
    opened = {line.split(":")[0] for line in opens}
    for repo, want_open in (
        ("a/minor", True),   # the item's arm ⑴: 1.11.0 OPENS
        ("a/patch", False),  # the item's arm ⑵: 1.10.2 does NOT
        ("a/major", True),
        ("a/none", False),
        ("a/na", False),
        ("a/broken", True),  # an unanswered axis reds whatever the floor is
    ):
        if (repo in opened) != want_open:
            bad += 1
            print(f"  selftest FAIL: bump_findings at `minor` — {repo} "
                  f"{'did not open' if want_open else 'opened'} a round")
    # Strongest first, so a reader sees the biggest step at the top.
    if opens and not opens[0].startswith(("a/broken", "a/major")):
        bad += 1
        print(f"  selftest FAIL: bump_findings did not sort strongest first: {opens}")
    # The FLOOR is what the owner's decision sets, so moving it must move the
    # verdict — otherwise the constant is decoration.
    if {line.split(":")[0] for line in bump_findings(boundary, "patch")} < opened:
        bad += 1
        print("  selftest FAIL: lowering the floor to `patch` did not widen the set")
    if "a/minor" in {line.split(":")[0] for line in bump_findings(boundary, "major")}:
        bad += 1
        print("  selftest FAIL: raising the floor to `major` still opened on a minor")

    # An API failure must be an exception, never an empty list that reads as
    # NO_RELEASES. This is the one distinction condition ③ is made of.
    def explode(_repo: str) -> list[str]:
        raise Unmeasurable("fixture: the API is down")

    try:
        releases("a/one", fetch=explode)
        bad += 1
        print("  selftest FAIL: a failing fetch did not raise Unmeasurable")
    except Unmeasurable:
        pass

    # ── THE TWO ARMS WHOSE POPULATION IS ZERO ON THIS TREE ────────────────
    #
    # Every URL here is currently a GitHub one and every pin currently derives,
    # so `unroutable_urls` and `PIN_NOT_DERIVED` never fire in a real run — and
    # an arm that never fires is indistinguishable from one that cannot. They
    # are driven on fixtures instead, WITH the narrowing half: a GitHub URL must
    # NOT be reported stray, or the arm would red on everything and mean nothing.
    fixture_urls = frozenset(
        {
            "https://github.com/a/b",
            "https://github.com/a/c.git",
            "git@github.com:a/d",
            "https://gitlab.com/e/f",
            "git@bitbucket.org:g/h",
        }
    )
    routed = github_repos(fixture_urls)
    if sorted(routed) != ["a/b", "a/c", "a/d"]:
        bad += 1
        print(f"  selftest FAIL: github_repos routed {sorted(routed)}")
    stray = unroutable_urls(fixture_urls)
    if stray != ["git@bitbucket.org:g/h", "https://gitlab.com/e/f"]:
        bad += 1
        print(f"  selftest FAIL: unroutable_urls reported {stray}")

    # ── R2229: the workflow-consistency arm, with its narrowing control ────
    #
    # On a tree that has just been moved, this arm reports zero — and a zero
    # from a check that cannot fire reads the same as a tree that agrees with
    # itself. The control is the FIRST case: a workflow matching the pins must
    # produce NO complaint, or the arm would red on everything and mean nothing.
    fx_pins = {"https://github.com/eclipse-zenoh/zenoh": "1.10.0"}
    cache_step = (
        "      - name: Cache the oracle\n"
        "        with:\n"
        "          key: zenohd-1.10.0-ubuntu-22.04-x\n"
    )
    record_step = (
        "      - name: Install zenoh's channel\n"
        "        run: |\n"
        '          channel="$(python3 scripts/lib/upstream_release_distance.py --toolchain eclipse-zenoh/zenoh)"\n'
        '          rustup toolchain install "$channel" --profile minimal\n'
    )
    # zenoh-c's step reuses the name `channel` for a checkout's answer: not a record install,
    # and not taken for one by a record read of another step.
    checkout_step = (
        "      - name: Install zenoh-c's channel\n"
        "        run: |\n"
        '          channel="$(sed -n p "$HOME/zenoh-c-ref/rust-toolchain.toml")"\n'
        '          rustup toolchain install "$channel" --profile minimal\n'
    )
    literal_step = (
        "      - name: Install a channel\n"
        "        run: rustup toolchain install 1.97.1 --profile minimal\n"
    )
    other_repo = record_step.replace("--toolchain eclipse-zenoh/zenoh)", "--toolchain eclipse-zenoh/zenoh-c)")
    agreeing = cache_step + record_step + checkout_step
    stale_key = agreeing.replace("zenohd-1.10.0", "zenohd-1.5.0")
    for label, wf, want in (
        ("a workflow that installs from the record", agreeing, []),
        ("a cache key at the old release", stale_key, ["cache key names 1.5.0"]),
        ("a literal channel beside the record install", agreeing + literal_step, ["toolchain 1.97.1 as a literal"]),
        ("a literal channel and no record install", cache_step + literal_step,
         ["toolchain 1.97.1 as a literal", "no step of any workflow installs"]),
        ("no toolchain install at all", cache_step, ["no step of any workflow installs"]),
        ("only a checkout's channel", cache_step + checkout_step, ["no step of any workflow installs"]),
        ("only another repository's record", cache_step + other_repo, ["no step of any workflow installs"]),
        ("the record read in one step, the install in another",
         cache_step + record_step.replace('          rustup toolchain install "$channel" --profile minimal\n', "")
         + checkout_step, ["no step of any workflow installs"]),
    ):
        got = pin_consistency({"ci.yml": wf}, fx_pins)
        if len(got) != len(want) or not all(any(w in g for g in got) for w in want):
            bad += 1
            print(f"  selftest FAIL: {label} gave {got}, want one complaint naming each of {want}")
    # Every workflow file is read, each complaint names its file, and the record install may
    # be in any of them. platform.yml's shape: the version from the builder script, the channel
    # from the record for that version, handed to the install step through $GITHUB_ENV.
    env_step = (
        "      - name: Read the router's pin\n"
        "        run: |\n"
        '          channel="$(python scripts/lib/upstream_release_distance.py --toolchain '
        '"eclipse-zenoh/zenoh@${version}" | tr -d \'\\r\')"\n'
        '          echo "ZENOHD_CHANNEL=${channel}" >> "$GITHUB_ENV"\n'
        "      - name: Install the router's Rust toolchain\n"
        '        run: rustup toolchain install "$ZENOHD_CHANNEL" --profile minimal\n'
    )
    fetch_step = env_step.replace(
        '"$(python scripts/lib/upstream_release_distance.py --toolchain '
        '"eclipse-zenoh/zenoh@${version}" | tr -d \'\\r\')"',
        '"$(curl -fsSL "https://raw.githubusercontent.com/eclipse-zenoh/zenoh/${version}/rust-toolchain.toml")"',
    )
    commented_fetch = "      # read https://raw.githubusercontent.com/eclipse-zenoh/zenoh/1.10.2/rust-toolchain.toml\n"
    if record_installs(env_step, ZENOH_REPO) != 1 or record_installs(fetch_step, ZENOH_REPO) != 0:
        bad += 1
        print("  selftest FAIL: an install of a record read handed through $GITHUB_ENV was not "
              "counted once, or one of a fetched channel was")
    for label, files, want in (
        ("a second file in the record's env form", {"ci.yml": agreeing, "platform.yml": env_step}, []),
        ("the record install only in a second file", {"ci.yml": cache_step, "platform.yml": env_step}, []),
        ("a literal in a second file", {"ci.yml": agreeing, "platform.yml": literal_step},
         ["platform.yml: installs toolchain 1.97.1 as a literal"]),
        ("a fetched toolchain file in a second file", {"ci.yml": agreeing, "platform.yml": fetch_step},
         ["platform.yml: fetches eclipse-zenoh/zenoh's rust-toolchain.toml"]),
        ("a fetched toolchain file and no record install anywhere", {"a.yml": cache_step + fetch_step},
         ["a.yml: fetches", "no step of any workflow installs"]),
        ("a fetch named in a comment", {"ci.yml": agreeing + commented_fetch}, []),
    ):
        got = pin_consistency(files, fx_pins)
        if len(got) != len(want) or not all(any(w in g for g in got) for w in want):
            bad += 1
            print(f"  selftest FAIL: {label} gave {got}, want one complaint naming each of {want}")
    # A local action is read beside the workflows, so a literal channel moved into one is still
    # a complaint naming its file, and the record install it holds is still counted.
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / ".github" / "workflows").mkdir(parents=True)
        (root / ".github" / "actions" / "router").mkdir(parents=True)
        (root / ".github" / "workflows" / "ci.yml").write_text(cache_step)
        (root / ".github" / "actions" / "router" / "action.yml").write_text(env_step.replace("\n      ", "\n    "))
        (root / ".github" / "actions" / "notes.yml").write_text(literal_step)
        texts = workflow_texts(root)
        got = pin_consistency(texts, fx_pins)
        if sorted(texts) != [".github/actions/router/action.yml", ".github/workflows/ci.yml"] or got:
            bad += 1
            print(f"  selftest FAIL: a workflow and a local action read {sorted(texts)}, gave {got}; "
                  "want both files read (and no stray file) and no complaint")
        (root / ".github" / "actions" / "router" / "action.yml").write_text(literal_step)
        got = pin_consistency(workflow_texts(root), fx_pins)
        want = [".github/actions/router/action.yml: installs toolchain 1.97.1 as a literal",
                "no step of any workflow installs"]
        if len(got) != len(want) or not all(any(w in g for g in got) for w in want):
            bad += 1
            print(f"  selftest FAIL: a literal channel in a local action gave {got}, want {want}")

    # ── 2026-11-07: the snapshot, which is all the verdict reads ──────────
    #
    # Each case is a way the input could stop being what `--fetch` wrote, or
    # stop answering for the tree, and each must be refused rather than judged.
    snap_cases = 0
    fx_body = {
        "releases": {"a/one": [["v3", "2026-03-01T00:00:00Z"], ["v1", "2026-01-01T00:00:00Z"]],
                     "a/two": []},
        "toolchains": {"a/one@v1": "1.97.1"},
    }
    text = render_snapshot(fx_body, "2026-11-07T00:00:00Z")
    snap_cases += 1
    if parse_snapshot(text) != fx_body:
        bad += 1
        print("  selftest FAIL: a snapshot did not read back as the body it was written from")
    damaged = text.replace('"v3"', '"v4"')
    for label, bad_text, needle in (
        ("a body edited after the fetch", damaged, "sha256"),
        ("another schema", text.replace('"schema": 1', '"schema": 2'), "schema"),
        ("not JSON", text[:-3], "not JSON"),
    ):
        snap_cases += 1
        try:
            parse_snapshot(bad_text)
            bad += 1
            print(f"  selftest FAIL: {label} was read as a snapshot")
        except Unmeasurable as exc:
            if needle not in str(exc):
                bad += 1
                print(f"  selftest FAIL: {label} was refused for another reason: {exc}")
    # The digest covers the body only: a refetch of the same answer is the same input.
    snap_cases += 1
    if body_digest(parse_snapshot(render_snapshot(fx_body, "2027-01-01T00:00:00Z"))) != \
            body_digest(fx_body):
        bad += 1
        print("  selftest FAIL: fetched_at moved the body's digest")

    fx_repos = {"a/one": "u1", "a/two": "u2"}
    fx_pins2 = {"u1": "v1"}
    fetch, tc_fetch, stale = snapshot_fetchers(fx_body, fx_repos, fx_pins2)
    snap_cases += 1
    if fetch("a/one") != ["v3", "v1"] or fetch("a/two") != [] or stale:
        bad += 1
        print(f"  selftest FAIL: a covering snapshot was not served whole (stale={stale})")
    snap_cases += 1
    if declared_toolchains(fx_repos, fx_pins2, tc_fetch) != ({"1.97.1"}, []):
        bad += 1
        print("  selftest FAIL: the snapshot's toolchain answer was not declared")
    # A tree that fetches a third repository, and one whose pin moved: both
    # are unanswered, and an unanswered pin must FAIL, not drop out of the
    # workflow-consistency arm the way a live 404 does.
    grown = {**fx_repos, "a/three": "u3"}
    fetch, tc_fetch, stale = snapshot_fetchers(fx_body, grown, {"u1": "v3"})
    snap_cases += 1
    try:
        fetch("a/three")
        bad += 1
        print("  selftest FAIL: a repository the snapshot lacks was served")
    except SnapshotStale:
        pass
    snap_cases += 1
    got_tc = declared_toolchains(grown, {"u1": "v3"}, tc_fetch)
    if got_tc[0] or len(got_tc[1]) != 1 or "a/one@v3" not in got_tc[1][0]:
        bad += 1
        print(f"  selftest FAIL: a moved pin the snapshot lacks gave {got_tc}")
    snap_cases += 1
    if stale != ["the snapshot holds a toolchain answer for a/one@v1, which no pin names now"]:
        bad += 1
        print(f"  selftest FAIL: the moved pin's old answer was not named stale: {stale}")
    _f, _t, stale = snapshot_fetchers(fx_body, {"a/one": "u1"}, fx_pins2)
    snap_cases += 1
    if stale != ["the snapshot holds releases for a/two, which this tree no longer fetches"]:
        bad += 1
        print(f"  selftest FAIL: a repository the tree dropped was not named stale: {stale}")
    # A declared move: the record answers for it beside the pinned ref, and a declaration the
    # record lacks, holds for another ref, or holds with no declaration left is stale.
    moving = {**fx_body, DECLARED: {"a/one": {"ref": "v3", "toolchain": "1.98.0"}}}
    for label, fx, nexts, want in (
        ("a declared move the record answers for", moving, {"a/one": "v3"}, []),
        ("a declared move the record lacks", fx_body, {"a/one": "v3"},
         ["the snapshot holds no toolchain answer for a/one@v3, which a pin is declared to move to"]),
        ("a declared move the record holds for another ref", moving, {"a/one": "v4"},
         ["the snapshot holds no toolchain answer for a/one@v4, which a pin is declared to move to"]),
        ("a recorded move no longer declared", moving, None,
         ["the snapshot holds a declared move of a/one to v3, which no pin is declared to move to now"]),
    ):
        _f, _t, stale = snapshot_fetchers(fx, fx_repos, fx_pins2, nexts)
        snap_cases += 1
        if stale != want:
            bad += 1
            print(f"  selftest FAIL: {label} gave {stale}, want {want}")
    snap_cases += 1
    fetched = fetch_body(fx_repos, fx_pins2, rel=lambda r: [], tc=lambda r, f: f"tc-{f}",
                         nexts={"a/one": "v3"})
    if fetched["toolchains"] != {"a/one@v1": "tc-v1"} or \
            fetched.get(DECLARED) != {"a/one": {"ref": "v3", "toolchain": "tc-v3"}}:
        bad += 1
        print(f"  selftest FAIL: a fetch did not record the declared move apart: {fetched}")
    snap_cases += 1
    if DECLARED in fetch_body(fx_repos, fx_pins2, rel=lambda r: [], tc=lambda r, f: None):
        bad += 1
        print("  selftest FAIL: a fetch with no declared move wrote a declared section")
    snap_cases += 1
    if parse_snapshot(render_snapshot(moving, "2026-12-09T00:00:00Z")) != moving:
        bad += 1
        print("  selftest FAIL: a snapshot with a declared move did not read back")
    for label, damaged_body in (
        ("a declared section that is not a table", {**fx_body, DECLARED: ["a/one"]}),
        ("a declared move with no ref", {**fx_body, DECLARED: {"a/one": {"toolchain": "1.98.0"}}}),
    ):
        snap_cases += 1
        try:
            parse_snapshot(render_snapshot(damaged_body, "2026-12-09T00:00:00Z"))
            bad += 1
            print(f"  selftest FAIL: {label} was read as a snapshot")
        except Unmeasurable:
            pass
    snap_cases += 1
    if recorded_toolchain(moving, "a/one@v3") != "1.98.0" or recorded_toolchain(moving, "a/one") != "1.97.1" \
            or recorded_toolchain(moving, "a/one@v1") != "1.97.1":
        bad += 1
        print("  selftest FAIL: the declared and the pinned ref were not each given their own channel")
    snap_cases += 1
    moved_text = render_snapshot(moving, "2026-12-09T00:00:00Z")
    if re.findall(r'"a/one@[^"]+": "([0-9.]+)"', moved_text) != ["1.97.1"]:
        bad += 1
        print("  selftest FAIL: a declared move reads by the pinned refs' spelling (bx.toml's pattern)")
    # A live read that fails leaves nothing to write: no half body.
    snap_cases += 1
    try:
        fetch_body(fx_repos, fx_pins2, rel=explode, tc=lambda r, f: None)
        bad += 1
        print("  selftest FAIL: fetch_body returned a body past a failed read")
    except Unmeasurable:
        pass
    # The watch: the same answer is quiet, a new release is named.
    snap_cases += 1
    moved = json.loads(json.dumps(fx_body))
    moved["releases"]["a/one"].insert(0, ["v4", "2026-11-01T00:00:00Z"])
    if body_changes(fx_body, fx_body) or body_changes(fx_body, moved) != ["a/one: published v4"]:
        bad += 1
        print(f"  selftest FAIL: body_changes gave {body_changes(fx_body, moved)}")
    # The channel a provisioning script reads from its checkout, held to the record: the
    # recorded one and an unrecorded ref pass, another channel and a checkout that declares
    # one where the release recorded none are refused, naming both sides.
    no_tc = {**fx_body, "toolchains": {**fx_body["toolchains"], "a/two@v2": None}}
    for label, key, channel, want in (
        ("the recorded channel", "a/one@v1", "1.97.1", None),
        ("a ref no pin names", "a/one@v3", "1.85.0", None),
        ("another channel", "a/one@v1", "1.97.0", ("1.97.0", "records 1.97.1")),
        ("a channel where none is recorded", "a/two@v2", "1.97.1", ("1.97.1", "records no toolchain")),
    ):
        snap_cases += 1
        why = toolchain_disagreement(no_tc, key, channel)
        if want is None and why is not None:
            bad += 1
            print(f"  selftest FAIL: {label} was refused: {why}")
        elif want is not None and (why is None or not all(w in why for w in want)):
            bad += 1
            print(f"  selftest FAIL: {label} gave {why!r}, which does not name {want}")
    # The channel the workflow installs: the one pinned ref's, and a refusal naming why when the
    # repository has no pinned ref, more than one, or a ref with no toolchain recorded.
    two_refs = {**no_tc, "toolchains": {**no_tc["toolchains"], "a/one@v3": "1.97.1"}}
    snap_cases += 1
    if recorded_toolchain(no_tc, "a/one") != "1.97.1" or recorded_toolchain(no_tc, "a/one@v1") != "1.97.1":
        bad += 1
        print("  selftest FAIL: the one pinned ref's channel was not the recorded one")
    for label, fx, repo, needle in (
        ("a repository with no pinned ref", no_tc, "a/three", "0 pinned ref(s)"),
        ("a repository with two pinned refs", two_refs, "a/one", "2 pinned ref(s)"),
        ("a pinned ref with no toolchain", no_tc, "a/two", "no toolchain for a/two@v2"),
        ("a name that only begins another's", no_tc, "a/on", "0 pinned ref(s)"),
        ("a ref that is not the pinned one", no_tc, "a/one@v9", "pinned ref is a/one@v1"),
        ("a ref that is neither pinned nor declared", {**no_tc, DECLARED: {"a/one": {"ref": "v3", "toolchain": "1.98.0"}}},
         "a/one@v9", "declared move is to v3"),
        ("a declared move with no toolchain", {**no_tc, DECLARED: {"a/one": {"ref": "v3", "toolchain": None}}},
         "a/one@v3", "no toolchain for a/one@v3"),
    ):
        snap_cases += 1
        try:
            got = recorded_toolchain(fx, repo)
            bad += 1
            print(f"  selftest FAIL: {label} gave {got!r} instead of a refusal")
        except Unmeasurable as exc:
            if needle not in str(exc):
                bad += 1
                print(f"  selftest FAIL: {label} was refused for another reason: {exc}")

    if bad:
        print(f"upstream-release-distance selftest: FAIL ({bad})")
        return 1
    # R2521 — the threshold cases are NAMED in the total, not folded into it. A
    # summary that says "6 cases" while running ten cannot tell a reader which
    # arms ran, and this workspace's standing rule is that a gate prints the
    # population it read.
    print(
        f"upstream-release-distance selftest: OK ({len(cases)} classifier case(s), "
        f"{len(threshold_cases)} threshold case(s), {len(grade_cases)} grade "
        f"case(s) plus the boundary from both sides, the measure/observe split, "
        f"the two zero-population arms, the workflow-consistency arm with "
        f"its control, and {snap_cases} snapshot case(s))"
    )
    return 0


def verdict() -> int:
    """Layer U: judge the tree against the snapshot. No network, no `gh`."""
    try:
        body = load_snapshot()
    except Unmeasurable as exc:
        print(f"upstream-release-distance: FAIL — {exc}")
        print("    A gate that cannot measure must not report green (item 578 ③).")
        return 1
    repos, pins, _ = population()
    fetch, tc_fetch, stale = snapshot_fetchers(body, repos, pins, declared_next(repos, pins))
    return run(fetch=fetch, tc_fetch=tc_fetch, stale=stale)


def fetch_snapshot() -> int:
    """Write the snapshot from the live API. Writes nothing if any read fails."""
    repos, pins, _ = population()
    try:
        body = fetch_body(repos, pins, nexts=declared_next(repos, pins))
    except Unmeasurable as exc:
        print(f"upstream-release-distance --fetch: FAIL — {exc}; nothing written")
        return 1
    try:
        old = load_snapshot()
    except Unmeasurable:
        old = {"releases": {}, "toolchains": {}}
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    SNAPSHOT.write_text(render_snapshot(body, stamp), encoding="utf-8")
    changes = body_changes(old, body)
    print(f"upstream-release-distance --fetch: wrote {SNAPSHOT.relative_to(ROOT)} "
          f"({len(body['releases'])} repositories, {len(body['toolchains'])} pinned refs, "
          f"sha256 {body_digest(body)[:16]})")
    for line in changes:
        print(f"    {line}")
    if not changes:
        print("    the body is unchanged; only fetched_at moved")
    print("    Run without flags (Layer U) to see which rows of PINNED move.")
    return 0


def watch() -> int:
    """Out of the check set: FAIL when upstream has moved past the snapshot.

    Run on a schedule where the API is reachable (`upstream-watch.yml`). Its
    red is not a red of any commit: it says the snapshot is behind the world,
    and the repair is `--fetch` plus whatever rows Layer U then names.
    """
    repos, pins, _ = population()
    try:
        live = fetch_body(repos, pins, nexts=declared_next(repos, pins))
    except Unmeasurable as exc:
        print(f"upstream-release-watch: FAIL — could not measure: {exc}")
        print("    A watch that cannot measure must not report green (item 578 ③).")
        return 1
    try:
        snap = load_snapshot()
    except Unmeasurable as exc:
        print(f"upstream-release-watch: FAIL — {exc}")
        return 1
    changes = body_changes(snap, live)
    print(f"upstream-release-watch: {len(live['releases'])} repositories read live")
    if changes:
        print("upstream-release-watch: FAIL — upstream differs from the snapshot:")
        for line in changes:
            print(f"    {line}")
        print("    Run `--fetch` where gh is authenticated and commit the snapshot;")
        print("    Layer U then names the PINNED rows that move, and a `minor` or")
        print("    greater step opens a bump round (item 711).")
        return 1
    print("upstream-release-watch: OK — the snapshot is what upstream publishes")
    return 0


def agrees(key: str, channel: str) -> int:
    """`--agrees`: 0 when the snapshot records `channel` for `key` or records nothing for it.

    Called by the scripts that build an upstream oracle with that release's own toolchain
    (`build-zenohd.sh`, `install-zenoh-c-arm.sh`), so that the channel a build machine was
    provisioned with and the one the build asks for are one fact. No network, no `gh`.
    """
    try:
        body = load_snapshot()
    except Unmeasurable as exc:
        print(f"upstream-release-distance --agrees: FAIL — {exc}", file=sys.stderr)
        return 1
    why = toolchain_disagreement(body, key, channel)
    if why is None:
        return 0
    print(f"upstream-release-distance --agrees: FAIL — {why}.", file=sys.stderr)
    print("    The build machines are given the recorded channel ([tools.rust-upstream-zenoh]"
          " in bx.toml), so a build asking for another finds none there.", file=sys.stderr)
    print("    Run `python3 scripts/lib/upstream_release_distance.py --fetch` and commit"
          " the snapshot.", file=sys.stderr)
    return 1


def toolchain(spec: str) -> int:
    """`--toolchain`: print the channel the snapshot records for `spec`'s pinned ref."""
    try:
        print(recorded_toolchain(load_snapshot(), spec))
    except Unmeasurable as exc:
        print(f"upstream-release-distance --toolchain: FAIL — {exc}", file=sys.stderr)
        return 1
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--selftest", action="store_true", help="drive the classifier on fixtures")
    mode.add_argument("--fetch", action="store_true",
                      help="write the snapshot from the live releases API (needs gh)")
    mode.add_argument("--watch", action="store_true",
                      help="fail when upstream differs from the snapshot (needs gh)")
    mode.add_argument("--agrees", nargs=2, metavar=("REPO@REF", "CHANNEL"),
                      help="fail when the snapshot records another toolchain for REPO@REF")
    mode.add_argument("--toolchain", metavar="SPEC",
                      help="print the toolchain the snapshot records for the pinned ref of "
                           "SPEC, REPO or REPO@REF (REF, when given, must be that ref)")
    args = ap.parse_args()
    if args.selftest:
        return selftest()
    if args.fetch:
        return fetch_snapshot()
    if args.watch:
        return watch()
    if args.agrees:
        return agrees(*args.agrees)
    if args.toolchain:
        return toolchain(args.toolchain)
    return verdict()


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
