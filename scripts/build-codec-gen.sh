#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# build-codec-gen.sh -- the codec generator `codec-gen` (xtask/src/bin/codec_gen.rs), built once per
# machine for each state of what it is compiled from.
#
#   build-codec-gen.sh          build it unless it is built; print where it is
#   build-codec-gen.sh --where  print where it is and build nothing; exit 1 when it is not built
#   build-codec-gen.sh --product <dir>
#                               make <dir>, a path from the checkout's root or an absolute one, a
#                               store that holds it and nothing else: the run of bx.toml's action
#                               `codec-gen` ("The products" in scripts/lib/sce-codegen-oracle.sh).
#                               The machine's store is neither read nor written
#
# `codec-gen` is the xtask's `forge` module alone: the one part of the xtask that links SCE's
# library (`sce-build`). That library's compile was most of what a regeneration took, and it moves
# with the SCE pin only, while the lists the xtask hands the program move with every document and
# reach it on its command line. So scripts/regen-codegen.sh compiles the xtask without the module
# and runs this program, which is compiled again only when what it is compiled from moves.
#
# THE STORE: <oracle store>/codec-gen/<entry>/codec-gen, beside the sce-codegen builds of
# scripts/build-sce.sh and under its rules ("The store" in scripts/lib/sce-codegen-oracle.sh). The
# entry is named by vendor/sce's source state, the digest of this file and of every xtask file the
# program is compiled from (RECIPE below), and the toolchain; it is written by renames under a lock
# of its own, read only when its stamp names that same key, and pruned when unused for as long as
# an sce-codegen entry. A vendor/sce with changes of its own is built for this checkout only.
#
# THE PROFILE: the release profile changed for a generator, from this side: sixteen codegen units,
# no LTO, opt-level 2, in a target directory of its own so the xtask's other builds keep theirs. The
# settings are text of this file, so a change to them names another entry.

set -euo pipefail

WHERE=0
PRODUCT=""
case "$#:${1:-}" in
    0:) ;;
    1:--where) WHERE=1 ;;
    2:--product) PRODUCT="$2" ;;
    *)
        echo "usage: build-codec-gen.sh [--where | --product <dir>]" >&2
        exit 2
        ;;
esac

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" || exit 2
# shellcheck source=scripts/lib/sce-codegen-oracle.sh
source "$ROOT/scripts/lib/sce-codegen-oracle.sh"

RECIPE=(
    "$ROOT/scripts/build-codec-gen.sh"
    "$ROOT/xtask/Cargo.toml"
    "$ROOT/xtask/Cargo.lock"
    "$ROOT/xtask/src/lib.rs"
    "$ROOT/xtask/src/codec_set.rs"
    "$ROOT/xtask/src/forge.rs"
    "$ROOT/xtask/src/bin/codec_gen.rs"
)
TARGET="$(wz_artifact_dir "$ROOT/xtask")/target/codec-gen"
# Cargo's output directory, which also holds the stamp of a build kept here.
LOCAL="$TARGET/release"
STAMP=".codec-gen.key"

say() {
    echo "build-codec-gen: $*" >&2
}

if ! SCE="$(vendored_oracle_git_token "$ROOT/vendor/sce")" \
    || ! MADE_FROM="$(vendored_oracle_recipe_token "$ROOT/vendor/sce" "${RECIPE[@]}")"; then
    say "the source state of vendor/sce cannot be read (git submodule update --init vendor/sce)"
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
if sce_codegen_token_is_clean "$SCE" && STORE="$(sce_codegen_store_root)"; then
    ENTRY="${STORE%/}/codec-gen/$KEY"
fi
if [[ -n "$PRODUCT" && -z "$ENTRY" ]]; then
    say "no store entry names this tree's build, so there is no product to make"
    exit 1
fi

# The directory holds a build of KEY: the program, and the stamp written after it.
holds() {
    local have=""
    [[ -x "$1/codec-gen" ]] || return 1
    read -r have <"$1/$STAMP" 2>/dev/null || return 1
    [[ "$have" == "$KEY" ]]
}

# Print the build of KEY, the store's before this checkout's; 1 when neither holds one. A product
# is the store's alone, and a reader records no use in a laid one.
built() {
    if [[ -n "$ENTRY" ]] && holds "$ENTRY"; then
        [[ "$ENTRY" == "$ROOT"/products/* ]] || touch -- "$ENTRY/.used" 2>/dev/null || true
        printf '%s/codec-gen\n' "$ENTRY"
        return 0
    fi
    if [[ -z "$PRODUCT" ]] && holds "$LOCAL"; then
        printf '%s/codec-gen\n' "$LOCAL"
        return 0
    fi
    return 1
}

# Remove the store's other entries no run has used for as long as an sce-codegen entry is kept,
# each under its own lock, taken without waiting: an entry a build holds is left.
prune() {
    local base="${ENTRY%/*}" entry mark
    command -v flock >/dev/null 2>&1 || return 0
    for entry in "$base"/*/; do
        entry="${entry%/}"
        [[ -d "$entry" && "$entry" != "$ENTRY" ]] || continue
        mark="$entry/.used"
        [[ -e "$mark" ]] || mark="$entry"
        [[ -n "$(find "$mark" -maxdepth 0 -mtime +"$WZ_SCE_CODEGEN_STORE_DAYS" 2>/dev/null)" ]] || continue
        (
            exec 8>>"$entry.lock" || exit 0
            flock -n 8 || exit 0
            rm -rf -- "$entry" "$entry.lock"
        ) 2>/dev/null || true
    done
}

if PROGRAM="$(built)"; then
    printf '%s\n' "$PROGRAM"
    exit 0
fi
if [[ "$WHERE" == 1 ]]; then
    say "codec-gen is not built for this tree (key $KEY); run: bash scripts/build-codec-gen.sh"
    exit 1
fi

if [[ -n "$ENTRY" ]]; then
    mkdir -p -- "${ENTRY%/*}"
    exec 9>>"$ENTRY.lock"
    if command -v flock >/dev/null 2>&1; then
        flock 9
    else
        say "no flock here; building without the store's lock"
    fi
    if PROGRAM="$(built)"; then
        say "another build put this build in the store; nothing built"
        printf '%s\n' "$PROGRAM"
        exit 0
    fi
fi

say "building codec-gen (key $KEY)"
RUSTUP_TOOLCHAIN="$CHANNEL" cargo build --locked --release --manifest-path xtask/Cargo.toml \
    --bin codec-gen --target-dir "$TARGET" --config profile.release.codegen-units=16 \
    --config profile.release.lto=false --config profile.release.opt-level=2 9>&- >&2
if [[ ! -x "$LOCAL/codec-gen" ]]; then
    say "cargo succeeded and left no program at $LOCAL/codec-gen"
    exit 1
fi
# What was built is KEY's only if nothing it is compiled from moved while cargo ran.
if [[ "$(vendored_oracle_recipe_token "$ROOT/vendor/sce" "${RECIPE[@]}" || true)-$CHANNEL" != "$KEY" ]]; then
    say "what codec-gen is compiled from changed during the build; it is not kept"
    exit 1
fi
printf '%s\n' "$KEY" >"$LOCAL/$STAMP"

if [[ -n "$ENTRY" ]]; then
    mkdir -p -- "$ENTRY"
    part="$ENTRY/.part.$$"
    if cp -- "$LOCAL/codec-gen" "$part.bin" && chmod 0755 "$part.bin" \
        && mv -f -- "$part.bin" "$ENTRY/codec-gen" \
        && printf '%s\n' "$KEY" >"$part.key" && mv -f -- "$part.key" "$ENTRY/$STAMP"; then
        touch -- "$ENTRY/.used" 2>/dev/null || true
        say "kept in the store for every checkout of this machine"
        prune
        [[ -z "$PRODUCT" ]] || rm -f -- "$ENTRY.lock"
        printf '%s/codec-gen\n' "$ENTRY"
        exit 0
    fi
    rm -f -- "$part.bin" "$part.key" 2>/dev/null || true
    if [[ -n "$PRODUCT" ]]; then
        say "the build was not put in $PRODUCT"
        exit 1
    fi
    say "the store could not be written ($ENTRY); the build is this checkout's only"
fi
printf '%s/codec-gen\n' "$LOCAL"
