#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# zenoh-c-opaque-tables.sh -- the recipe of the `zenoh-c-opaque-tables` test fixture
# (scripts/lib/fixtures.toml): upstream's own size table of every opaque type, for each of the four
# api-compat-c ABI arms, as zenoh-c's generator crate (build-resources/opaque-types) prints it.
#
# The crate exists to fail compilation with `type: X, align: N, size: M` per type when built with
# `-F panic`, so a non-zero exit of each build below is its success and the record count is the
# verdict. The arms are FOUR because `Z_FEATURE_UNSTABLE_API` and `Z_FEATURE_SHARED_MEMORY` are
# independent axes whose deltas add (check-capi-c-opaque-arms.sh says what that cost once).
#
# A table is a function of three things, and the fixture's key holds each:
#   1. zenoh-c's source tree, the `zenoh-c` fixture's product, held there to the SHA-256 of
#      scripts/zenoh-c-oracle.pin; that fixture's key is in this one's (`requires`).
#   2. the feature lists below, in this file.
#   3. the toolchain, the release the source tree's own rust-toolchain.toml names: `z_owned_task_t`
#      measured 32 bytes under one release and 24 under another, so the release is read from the
#      tree and never taken from the machine. Where the account's rustup lacks it, the release is
#      installed into this run's scratch by scripts/install-rust-toolchain.sh, which pins its
#      installer by digest, so a machine without it makes the same table rather than none.
# A pin bump is therefore a new key and a new table. The tables used to be reused from any file
# already on disk, which read one pin's sizes against another pin's header.
#
# The product is the four `<arm>.stderr` files alone, under target/zenoh-c-opaque; the builds go to a
# scratch directory removed on exit, since a fixture entry keeps only what a consumer reads.
#
# Run directly (not by the store) it writes the tables of the source tree WZ_ZENOH_C_REF names, else
# of the one under the artifact root, into the artifact root: what check-capi-c-opaque-arms.sh does
# for a caller who names a zenoh-c of its own.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" || exit 2

REF="${WZ_ZENOH_C_REF:-$WZ_ARTIFACTS/target/zenoh-c-ref}"
OUT="$WZ_ARTIFACTS/target/zenoh-c-opaque"
MANIFEST="$REF/build-resources/opaque-types/Cargo.toml"

say() { printf '[zenoh-c-opaque-tables] %s\n' "$*"; }

if [[ ! -f "$MANIFEST" ]]; then
    say "FAIL -- zenoh-c's generator crate is absent at $MANIFEST: the `zenoh-c` fixture's"
    say "       source tree (or the one WZ_ZENOH_C_REF names) is not a zenoh-c source tree"
    exit 1
fi
RELEASE="$(sed -n 's/^ *channel *= *"\([^"]*\)".*/\1/p' "$REF/rust-toolchain.toml" | head -1)"
if [[ -z "$RELEASE" ]]; then
    say "FAIL -- no pinned channel in $REF/rust-toolchain.toml; measuring under another"
    say "       toolchain is what this table exists to avoid"
    exit 1
fi

scratch="$WZ_ARTIFACTS/target/zenoh-c-opaque-build"
rm -rf "$scratch"
mkdir -p "$scratch"
trap 'rm -rf "$scratch"' EXIT

# The release from the account's rustup when it holds it, else from this run's own install.
CARGO=(cargo "+$RELEASE")
if ! rustup run "$RELEASE" rustc --version >/dev/null 2>&1; then
    say "the account's rustup lacks $RELEASE; installing it into this run's scratch"
    mkdir -p "$scratch/toolchain"
    RUSTUP_HOME="$scratch/rustup-home" CARGO_HOME="$scratch/cargo-home" \
        bash "$ROOT/scripts/install-rust-toolchain.sh" "$RELEASE" "$scratch/toolchain"
    export RUSTC="$scratch/toolchain/bin/rustc"
    CARGO=("$scratch/toolchain/bin/cargo")
fi
say "zenoh-c pins $RELEASE"

# What the published package declares APART from the two axis features each arm adds: adding
# those here would make every arm the same build.
BASE_FEATURES=(
    -F auth_pubkey -F auth_usrpwd -F transport_multilink -F transport_quic
    -F transport_tcp -F transport_tls -F transport_udp
    -F transport_unixsock-stream -F transport_ws
)

rm -rf "$OUT"
mkdir -p "$OUT"

generate() {
    local arm="$1"; shift
    say "$arm: generating (a cold run builds the zenoh graph; this takes minutes)"
    "${CARGO[@]}" build -F panic --no-default-features "$@" --locked \
        --manifest-path "$MANIFEST" --target-dir "$scratch/$arm" \
        2> "$OUT/$arm.stderr" || true
    local n
    n="$(grep -cE 'type: \w+, align: [0-9]+, size: [0-9]+' "$OUT/$arm.stderr" || true)"
    if [[ "$n" -eq 0 ]]; then
        say "FAIL -- the $arm generator run produced NO size records; its stderr follows"
        tail -n 40 "$OUT/$arm.stderr" >&2
        return 1
    fi
    say "$arm: $n size records"
}

rc=0
generate nounstable "${BASE_FEATURES[@]}" || rc=1
generate unstable "${BASE_FEATURES[@]}" -F unstable || rc=1
generate nounstable-shm "${BASE_FEATURES[@]}" -F shared-memory || rc=1
generate unstable-shm "${BASE_FEATURES[@]}" -F unstable -F shared-memory || rc=1
exit $rc
