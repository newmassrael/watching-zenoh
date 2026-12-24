#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# check-capi-c-opaque-arms.sh — measure ALL FOUR §5.27 api-compat-c ABI arms
# against upstream's own opaque-type generator (R311y540).
#
# ## Why this exists
#
# Layer C1cc's footprint leg compares wz against the INSTALLED `zenoh_opaque.h`.
# That header exists for exactly ONE feature arm — whichever build the machine
# provisioned — and `install-zenoh-c.sh` provisions the published standalone
# archive, which R2278 measured to be the `unstable-shm` build. wz's DEFAULT
# feature set models the `unstable` arm, so the arm wz selects by default is
# still not the one any installed header describes, and that is where a 40-byte
# `z_owned_bytes_t` sat unchallenged from R311y498 to R311y540: a size no
# zenoh-c 1.5.0 build has, on an arm nothing looked at.
#
# The fix is to stop needing an installed header. zenoh-c GENERATES its opaque
# header from `build-resources/opaque-types`, a crate whose entire purpose is to
# fail compilation with `type: X, align: N, size: M` per type. Building it with a
# chosen feature set yields the size table for a build nobody has to install —
# so every arm becomes measurable from one source checkout.
#
# There are FOUR, not two: `Z_FEATURE_UNSTABLE_API` and `Z_FEATURE_SHARED_MEMORY`
# are independent axes whose deltas ADD. That was itself the finding — the 40
# this crate had attributed to unstable since R311y498 is the SHARED-MEMORY
# number, and shared-memory moves 8 of the types wz declares against unstable's
# 2. Checking only the unstable axis would have missed the one that was wrong.
#
# ## Two variables had to be removed before the generator was an oracle
#
# Calibration, not assumption: the arm the installed oracle actually IS — read
# off its own `zenoh_configure.h` since R311y566, not fixed at `nounstable` as
# this paragraph used to say — must reproduce the installed `zenoh_opaque.h`
# EXACTLY, and getting there took pinning two things.
#
#   1. The FEATURE LIST. Passed explicitly as `BASE_FEATURES` by the tables'
#      recipe, scripts/zenoh-c-opaque-tables.sh, which is
#      what the installed `zenoh_configure.h` declares APART from the two axis
#      features each arm adds; R2278 renamed it, because a base list that
#      claimed to be the whole list is a list that cannot be checked against
#      the header it names. (Measured: this turned out NOT to matter —
#      `zenoh/default` gives an identical table — but it is pinned anyway,
#      because "it did not matter on the machine I checked" is not a contract.)
#   2. The TOOLCHAIN. This one DID matter: `z_owned_task_t` is 32 bytes under
#      zenoh-c's pinned 1.85.0 and 24 under 1.97.0, and that single type was the
#      whole gap between 61/62 and 62/62. The recipe reads the release out of
#      the checkout's own `rust-toolchain.toml` rather than hardcoding it.
#
# ## Cost, and why it is not in the default lane set
#
# A cold run builds the zenoh dependency graph once per arm — minutes,
# and it needs network for zenoh-c's git dependency on zenoh. The tables are the
# `zenoh-c-opaque-tables` test fixture, made once per machine for each state of
# what decides them, so only the first run of a pin pays that. It is still an
# on-demand check, wired into Layer C1cc behind WZ_C1CC_OPAQUE_ARMS=1 rather
# than run on every push, because each run builds wz in four arms.
#
# What it needs and cannot have fails it, with the reason: the fixture is made
# by the tree, so its absence is a failure to make it, never a machine without
# it, and a skip here would be a green that proved nothing.

set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Products of this checkout, under the artifact root (scripts/lib/artifact-root.sh).
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" || exit 2
# The published oracle and its source tree: the `zenoh-c` fixture unless the caller names its own
# (scripts/lib/zenoh-c-fixture.sh).
# shellcheck source=scripts/lib/zenoh-c-fixture.sh
source "$ROOT/scripts/lib/zenoh-c-fixture.sh"
wz_zenoh_c_provide || exit 1

say() { printf '[capi-c-opaque-arms] %s\n' "$*"; }

# The four size tables: the `zenoh-c-opaque-tables` fixture, kept by the store under the key of
# zenoh-c's pinned source, the feature lists and the toolchain release that source names
# (scripts/zenoh-c-opaque-tables.sh says why each). A caller that names a zenoh-c source tree of
# its own (WZ_ZENOH_C_REF) has that tree's tables written here by the same recipe. Either way a
# table that cannot be made fails this check with the reason: no table is reused from disk.
if [[ -n "${WZ_ZENOH_C_REF:-}" ]]; then
    bash "$ROOT/scripts/zenoh-c-opaque-tables.sh" || exit 1
else
    python3 "$ROOT/scripts/lib/fixtures.py" ensure zenoh-c-opaque-tables >/dev/null || exit 1
fi
OUT="$WZ_ARTIFACTS/target/zenoh-c-opaque"
rc=0

# CALIBRATION FIRST. ONE generator arm must reproduce the INSTALLED header
# exactly; if it does not, the generator is not describing the same build the
# rest of the lane measures against and its OTHER tables cannot be trusted
# either. Checking the arm we can verify is what licenses the arms we cannot.
#
# R311y566 — WHICH arm is READ OFF THE ORACLE, not assumed. This calibrated the
# `nounstable` table unconditionally, which is blind on any machine whose
# installed zenoh-c is a different build: the author's `~/.local` then held a
# plain `nounstable` install and the arm matched, while hosted CI provisions an
# unstable+SHM oracle where that arm CANNOT match and never could. (R2278: that
# install was not the published package, which is the `unstable-shm` build.)
# So the job redded on a calibration structurally unable to pass, and the
# four-arm comparison below it -- the whole point of the script -- has not run on
# hosted since R311y542.
#
# The fix is the technique the census gate already uses: the oracle ships its own
# `zenoh_configure.h`, so the arm is a fact to read rather than a default to
# guess.
PREFIX="${WZ_ZENOH_C_PREFIX:-$WZ_ARTIFACTS/target/zenoh-c}"
INCLUDE="$PREFIX/include"
CALIBRATION_ARM=""
if [[ -f "$INCLUDE/zenoh_configure.h" ]]; then
    # The SHARED resolver, not an inlined copy — `test-zenoh-c-oracle-arm.sh`
    # drives this exact file on all four combinations plus the refusal case, and
    # a probe against a copy would prove nothing about what ships.
    CALIBRATION_ARM="$(bash "$ROOT/scripts/lib/zenoh-c-oracle-arm.sh" "$PREFIX")"
    say "installed oracle is the '$CALIBRATION_ARM' build"
elif [[ -f "$INCLUDE/zenoh_opaque.h" ]]; then
    say "FAIL — the installed oracle has zenoh_opaque.h but no zenoh_configure.h,"
    say "       so which build it is cannot be established. Calibrating against a"
    say "       guessed arm is what made this gate structurally unpassable on"
    say "       hosted CI; it is not repeated."
    exit 1
fi
if [[ -n "$CALIBRATION_ARM" && -f "$INCLUDE/zenoh_opaque.h" ]]; then
    if ! python3 - "$INCLUDE/zenoh_opaque.h" "$OUT/$CALIBRATION_ARM.stderr" <<'PY'
import re, sys
hdr, gen = sys.argv[1], sys.argv[2]
installed = {m.group(2): int(m.group(3)) for m in re.finditer(
    r'typedef struct ALIGN\((\d+)\)\s+(\w+)\s*\{\s*\w+\s+\w+\[(\d+)\];\s*\}\s*\2;',
    open(hdr).read())}
table = {m.group(1): int(m.group(3)) for m in re.finditer(
    r'type: (\w+), align: (\d+), size: (\d+)', open(gen).read())}
common = sorted(set(installed) & set(table))
bad = [(t, installed[t], table[t]) for t in common if installed[t] != table[t]]
print(f"[capi-c-opaque-arms] calibration: {len(common)} type(s) shared with the "
      f"installed header, {len(bad)} disagree")
for t, i, g in bad:
    print(f"  CALIBRATION MISMATCH {t}: header={i} generator={g}", file=sys.stderr)
sys.exit(1 if bad or not common else 0)
PY
    then
        say "FAIL — the '$CALIBRATION_ARM' generator arm does NOT reproduce the"
        say "       installed header, and that IS the arm this oracle claims to be."
        say "       Until it does, every other arm's table describes some other"
        say "       build and comparing wz against them would be theatre."
        exit 1
    fi
else
    say "no installed zenoh_opaque.h — calibration skipped (the comparison below"
    say "still runs, but nothing has confirmed the generator matches this machine)"
fi

# Build each wz arm and compare it against ITS OWN table. Serial and to the same
# artifact path on purpose: the four builds differ only in features, so cargo
# rebuilds just this crate each time, and comparing immediately after each build
# keeps the cdylib and the table paired.
check_arm() {
    local table="$1" label="$2"; shift 2
    (cd "$ROOT/crates" && cargo build -p wz-capi-c "$@" --quiet) || return 1
    python3 "$ROOT/scripts/lib/capi_c_opaque_arms.py" \
        --generator-stderr "$OUT/$table.stderr" \
        --cdylib "$WZ_ARTIFACTS/target/debug/libwz_capi_c.so" \
        --arm "$label"
}

# The C consumer of a wz-own capability the `nounstable` arm carries (`transfer-endpoint`), run
# against the library check_arm just built in that arm. No package installs the arm, so its headers
# are the installed ones as the arm has them (scripts/lib/zenoh_c_arm_headers.py), from the size
# table the calibration above holds the generator to.
consume_nounstable() {
    local scratch lib="$WZ_ARTIFACTS/target/debug" ok=0
    if [[ -z "$CALIBRATION_ARM" ]]; then
        say "FAIL — no installed zenoh-c headers at $INCLUDE to compile the C consumer against"
        return 1
    fi
    scratch="$(mktemp -d)" || return 1
    python3 "$ROOT/scripts/lib/zenoh_c_arm_headers.py" --from "$INCLUDE" \
        --table "$OUT/nounstable.stderr" --arm nounstable --out "$scratch/include" \
        && "${CC:-cc}" -std=c11 -Wall -Wextra -Werror \
            -I "$ROOT/crates/wz-capi-c/include" -I "$scratch/include" \
            "$ROOT/crates/wz-capi-c/tests/c_transfer_binding_consumer.c" \
            -L "$lib" -lwz_capi_c -o "$scratch/consumer" \
        && LD_LIBRARY_PATH="$lib" "$scratch/consumer" >"$scratch/said" \
        && grep -qxF "c_transfer_binding_consumer: ok" "$scratch/said" \
        && ok=1
    rm -rf "$scratch"
    if [[ "$ok" -eq 0 ]]; then
        say "FAIL — the transfer binding's C consumer, in the no-unstable arm"
        return 1
    fi
    say "the transfer binding's C consumer passed in the no-unstable arm"
}

# Each arm with the layout report (`layout-doors`), the doors this comparison reads, which a
# build that names nothing leaves out as zenoh-c has none.
check_arm unstable      "default (unstable, no shm)"        \
    --features layout-doors                                 || rc=1
check_arm nounstable    "no-unstable"                       \
    --features layout-doors,transfer-endpoint,zenoh-c-no-unstable-api || rc=1
consume_nounstable                                          || rc=1
check_arm unstable-shm  "unstable + shared-memory"          \
    --features layout-doors,zenoh-c-shared-memory           || rc=1
check_arm nounstable-shm "no-unstable + shared-memory"      \
    --features layout-doors,zenoh-c-no-unstable-api,zenoh-c-shared-memory || rc=1

exit $rc
