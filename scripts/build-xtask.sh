#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# build-xtask.sh -- a program of the xtask workspace, built once per machine for each state of what it
# is compiled from: `xtask` (xtask/src/main.rs), which writes out/**, or `codec-gen`
# (xtask/src/bin/codec_gen.rs), which it has write the codecs.
#
#   build-xtask.sh <program>          build it unless it is built; print where it is
#   build-xtask.sh <program> --where  print where it is and build nothing; exit 1 when it is not built
#   build-xtask.sh <program> --product <dir>
#                               make <dir>, a path from the checkout's root or an absolute one, a
#                               store that holds it and nothing else: the run of the action of
#                               bx.toml named as the program ("The products" in
#                               scripts/lib/sce-codegen-oracle.sh). The machine's store is neither
#                               read nor written
#
# `codec-gen` is the xtask's `forge` module alone: the one part of the xtask that links SCE's
# library (`sce-build`). That library's compile was most of what a regeneration took, and it moves
# with the SCE pin only, while the lists the xtask hands the program move with every document and
# reach it on its command line. So `xtask` is compiled without the module and runs that program.
#
# THE STORE: <oracle store>/<program>/<entry>/<program>, beside the sce-codegen builds of
# scripts/build-sce.sh and under its rules ("The store" in scripts/lib/sce-codegen-oracle.sh). The
# entry is named by the digest of this file and of every file of the tree the program is compiled from
# (RECIPE below), the toolchain and, for the one that links SCE's library, vendor/sce's source state;
# it is written by renames under a lock of its own, read only when its stamp names that same key, and
# pruned when unused for as long as an sce-codegen entry. A `codec-gen` of a vendor/sce with changes
# of its own is built for this checkout only.
#
# Neither program names the checkout it was built in, so one build serves every checkout and a laid
# product runs in another copy than the one that made it.
#
# THE PROFILE of `codec-gen`: the release profile changed for a generator, from this side: sixteen
# codegen units, no LTO, opt-level 2. The settings are text of this file, so a change to them names
# another entry. Each program has a target directory of its own, so the xtask's other builds keep
# theirs.

set -euo pipefail

WHERE=0
PRODUCT=""
PROGRAM="${1:-}"
case "$#:$PROGRAM:${2:-}" in
    1:xtask: | 1:codec-gen:) ;;
    2:xtask:--where | 2:codec-gen:--where) WHERE=1 ;;
    3:xtask:--product | 3:codec-gen:--product) PRODUCT="$3" ;;
    *)
        echo "usage: build-xtask.sh xtask|codec-gen [--where | --product <dir>]" >&2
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

# What the program is compiled from, beside SCE's library.
RECIPE=(scripts/build-xtask.sh xtask/Cargo.toml xtask/Cargo.lock xtask/src/lib.rs xtask/src/codec_set.rs)
if [[ "$PROGRAM" == codec-gen ]]; then
    RECIPE+=(xtask/src/forge.rs xtask/src/bin/codec_gen.rs)
else
    # The crates it links, whole, with the one file of the session core the switchboard generator
    # compiles and the manifest they take their edition and version from.
    LINKED=(crates/wz-codegen-build crates/wz-switchboard-codegen crates/wz-switchboard-schema)
    RECIPE+=(xtask/src/main.rs Cargo.toml crates/wz-session-core/src/keyexpr_canon/pass.rs
        "${LINKED[@]/%//Cargo.toml}")
    while IFS= read -r source; do
        RECIPE+=("$source")
    done < <(find "${LINKED[@]/%//src}" -type f | LC_ALL=C sort)
fi
TARGET="$(wz_artifact_dir "$ROOT/xtask")/target/$PROGRAM"
# Cargo's output directory, which also holds the stamp of a build kept here.
LOCAL="$TARGET/release"
STAMP=".$PROGRAM.key"

say() {
    echo "build-xtask: $*" >&2
}

# What the program is compiled from, as one word.
made_from() {
    if [[ "$PROGRAM" == codec-gen ]]; then
        vendored_oracle_recipe_token vendor/sce "${RECIPE[@]}"
    else
        vendored_oracle_recipe_digest "${RECIPE[@]}"
    fi
}

if ! MADE_FROM="$(made_from)"; then
    say "what $PROGRAM is compiled from cannot be read (git submodule update --init vendor/sce)"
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
if [[ "$PROGRAM" != codec-gen ]] || sce_codegen_token_is_clean "$(vendored_oracle_git_token vendor/sce)"; then
    ! STORE="$(sce_codegen_store_root)" || ENTRY="${STORE%/}/$PROGRAM/$KEY"
fi
if [[ -n "$PRODUCT" && -z "$ENTRY" ]]; then
    say "no store entry names this tree's build, so there is no product to make"
    exit 1
fi

# The directory holds a build of KEY: the program, and the stamp written after it.
holds() {
    local have=""
    [[ -x "$1/$PROGRAM" ]] || return 1
    read -r have <"$1/$STAMP" 2>/dev/null || return 1
    [[ "$have" == "$KEY" ]]
}

# Print the build of KEY, the store's before this checkout's; 1 when neither holds one. A product
# is the store's alone, and a reader records no use in a laid one.
built() {
    if [[ -n "$ENTRY" ]] && holds "$ENTRY"; then
        [[ "$ENTRY" == "$ROOT"/products/* ]] || touch -- "$ENTRY/.used" 2>/dev/null || true
        printf '%s\n' "$ENTRY/$PROGRAM"
        return 0
    fi
    if [[ -z "$PRODUCT" ]] && holds "$LOCAL"; then
        printf '%s\n' "$LOCAL/$PROGRAM"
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

if FOUND="$(built)"; then
    printf '%s\n' "$FOUND"
    exit 0
fi
if [[ "$WHERE" == 1 ]]; then
    say "$PROGRAM is not built for this tree (key $KEY); run: bash scripts/build-xtask.sh $PROGRAM"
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
    if FOUND="$(built)"; then
        say "another build put this build in the store; nothing built"
        printf '%s\n' "$FOUND"
        exit 0
    fi
fi

say "building $PROGRAM (key $KEY)"
export RUSTUP_TOOLCHAIN="$CHANNEL"
if [[ "$PROGRAM" == codec-gen ]]; then
    cargo build --locked --release --manifest-path xtask/Cargo.toml --bin codec-gen --target-dir "$TARGET" \
        --config profile.release.codegen-units=16 --config profile.release.lto=false \
        --config profile.release.opt-level=2 9>&- >&2
else
    cargo build --locked --release --manifest-path xtask/Cargo.toml --bin xtask --no-default-features \
        --target-dir "$TARGET" 9>&- >&2
fi
if [[ ! -x "$LOCAL/$PROGRAM" ]]; then
    say "cargo succeeded and left no program at $LOCAL/$PROGRAM"
    exit 1
fi
# What was built is KEY's only if nothing it is compiled from moved while cargo ran.
if [[ "$(made_from || true)-$CHANNEL" != "$KEY" ]]; then
    say "what $PROGRAM is compiled from changed during the build; it is not kept"
    exit 1
fi
printf '%s\n' "$KEY" >"$LOCAL/$STAMP"

if [[ -n "$ENTRY" ]]; then
    mkdir -p -- "$ENTRY"
    part="$ENTRY/.part.$$"
    if cp -- "$LOCAL/$PROGRAM" "$part.bin" && chmod 0755 "$part.bin" \
        && mv -f -- "$part.bin" "$ENTRY/$PROGRAM" \
        && printf '%s\n' "$KEY" >"$part.key" && mv -f -- "$part.key" "$ENTRY/$STAMP"; then
        touch -- "$ENTRY/.used" 2>/dev/null || true
        say "kept in the store for every checkout of this machine"
        prune
        [[ -z "$PRODUCT" ]] || rm -f -- "$ENTRY.lock"
        printf '%s\n' "$ENTRY/$PROGRAM"
        exit 0
    fi
    rm -f -- "$part.bin" "$part.key" 2>/dev/null || true
    if [[ -n "$PRODUCT" ]]; then
        say "the build was not put in $PRODUCT"
        exit 1
    fi
    say "the store could not be written ($ENTRY); the build is this checkout's only"
fi
printf '%s\n' "$LOCAL/$PROGRAM"
