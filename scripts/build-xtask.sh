#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# build-xtask.sh -- the xtask (xtask/src/main.rs), which writes out/**, built once per machine for each
# state of what it is compiled from.
#
#   build-xtask.sh                  build it unless it is built; print where it is
#   build-xtask.sh --where          print where it is and build nothing; exit 1 when it is not built
#   build-xtask.sh --product <dir>  make <dir>, a path from the checkout's root or an absolute one, a
#                                   store that holds it and nothing else: the run of
#                                   `[actions.xtask]` of bx.toml ("The products" in
#                                   scripts/lib/sce-codegen-oracle.sh). The machine's store is neither
#                                   read nor written
#
# It links no part of SCE and runs the pinned generator, so it is made of no source of the submodule's:
# a move of the pin builds the generator again (scripts/build-sce.sh) and not this.
#
# THE STORE: <oracle store>/xtask/<entry>/xtask, beside the sce-codegen builds of scripts/build-sce.sh
# and under its rules ("The store" in scripts/lib/sce-codegen-store.sh). The entry is named by the
# digest of this file and of every file of the tree the program is compiled from (RECIPE below) and
# the toolchain; it is written by renames under a lock of its own, read only when its stamp names that
# same key, and pruned when unused for as long as an sce-codegen entry.
#
# The program names no checkout it was built in, so one build serves every checkout and a laid product
# runs in another copy than the one that made it. Its target directory is its own, so the workspace's
# other builds keep theirs.

set -euo pipefail

WHERE=0
PRODUCT=""
case "$#:${1:-}" in
    0:) ;;
    1:--where) WHERE=1 ;;
    2:--product) PRODUCT="$2" ;;
    *)
        echo "usage: build-xtask.sh [--where | --product <dir>]" >&2
        exit 2
        ;;
esac

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" || exit 2
# shellcheck source=scripts/lib/sce-codegen-store.sh
source "$ROOT/scripts/lib/sce-codegen-store.sh"

# What the program is compiled from: its own files, the crates it links, whole, with the one file of
# the session core the switchboard generator compiles and the manifest they take their edition and
# version from.
LINKED=(crates/wz-codegen-build crates/wz-switchboard-codegen crates/wz-switchboard-schema)
RECIPE=(scripts/build-xtask.sh xtask/Cargo.toml xtask/Cargo.lock Cargo.toml
    crates/wz-session-core/src/keyexpr_canon/pass.rs "${LINKED[@]/%//Cargo.toml}")
while IFS= read -r source; do
    RECIPE+=("$source")
done < <(find xtask/src "${LINKED[@]/%//src}" -type f | LC_ALL=C sort)
TARGET="$(wz_artifact_dir "$ROOT/xtask")/target/xtask"
# Cargo's output directory, which also holds the stamp of a build kept here.
LOCAL="$TARGET/release"

say() {
    echo "build-xtask: $*" >&2
}

# What the program is compiled from, as one word.
made_from() {
    vendored_oracle_recipe_digest "${RECIPE[@]}"
}

if ! MADE_FROM="$(made_from)"; then
    say "what the xtask is compiled from cannot be read"
    exit 1
fi
if ! CHANNEL="$(sce_codegen_toolchain "$ROOT")"; then
    say "$ROOT/rust-toolchain.toml names no channel (a \`channel = \"<name>\"\` line)"
    exit 2
fi
KEY="$MADE_FROM-$CHANNEL"
if [[ -n "$PRODUCT" ]]; then
    [[ "$PRODUCT" == /* ]] || PRODUCT="$ROOT/$PRODUCT"
    export WZ_ORACLE_STORE="$PRODUCT"
fi

ENTRY=""
! STORE="$(sce_codegen_store_root)" || ENTRY="${STORE%/}/xtask/$KEY"
if [[ -n "$PRODUCT" && -z "$ENTRY" ]]; then
    say "no store entry names this tree's build, so there is no product to make"
    exit 1
fi

# Print the build of KEY, the store's before this checkout's; 1 when neither holds one. A product is
# the store's alone.
built() {
    if [[ -n "$ENTRY" ]] && sce_codegen_entry_holds "$ENTRY" "$KEY" "xtask"; then
        sce_codegen_store_mark_used "$ENTRY/xtask"
        printf '%s\n' "$ENTRY/xtask"
    elif [[ -z "$PRODUCT" ]] && sce_codegen_entry_holds "$LOCAL" "$KEY" "xtask"; then
        printf '%s\n' "$LOCAL/xtask"
    else
        return 1
    fi
}

! built || exit 0
if [[ "$WHERE" == 1 ]]; then
    say "xtask is not built for this tree (key $KEY); run: bash scripts/build-xtask.sh"
    exit 1
fi
if [[ -n "$ENTRY" ]]; then
    if ! sce_codegen_store_lock build-xtask "$ENTRY"; then
        say "no lock on $ENTRY here; building without it"
    elif built; then
        say "another build put this build in the store; nothing built"
        exit 0
    fi
fi

say "building xtask (key $KEY)"
export RUSTUP_TOOLCHAIN="$CHANNEL"
cargo build --locked --release --manifest-path xtask/Cargo.toml --bin xtask --target-dir "$TARGET" 9>&- >&2
if [[ ! -x "$LOCAL/xtask" ]]; then
    say "cargo succeeded and left no program at $LOCAL/xtask"
    exit 1
fi
# What was built is KEY's only if nothing it is compiled from moved while cargo ran.
if [[ "$(made_from || true)-$CHANNEL" != "$KEY" ]]; then
    say "what xtask is compiled from changed during the build; it is not kept"
    exit 1
fi
vendored_oracle_write_stamp "$LOCAL/.xtask.pin" "$KEY"

USE="$LOCAL/xtask"
if [[ -n "$ENTRY" ]]; then
    if sce_codegen_store_publish "$USE" "$ENTRY" "$KEY"; then
        say "kept in the store for every checkout of this machine"
        sce_codegen_store_prune "$ENTRY"
        USE="$ENTRY/xtask"
    elif [[ -n "$PRODUCT" ]]; then
        say "the build was not put in $PRODUCT"
        exit 1
    else
        say "the store could not be written ($ENTRY); the build is this checkout's only"
    fi
    [[ -z "$PRODUCT" ]] || rm -f -- "$ENTRY.lock"
fi
printf '%s\n' "$USE"
