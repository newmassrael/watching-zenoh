#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item)
#
# What a build of a generator is named by, and where it is kept: the half of the oracle gate
# (scripts/lib/sce-codegen-oracle.sh) its makers read, scripts/build-sce.sh and
# scripts/build-xtask.sh. What a consumer does with a generator is that file's, which sources this one.
# The two are apart because each maker's action is made again for what it reads (bx.toml), and a change
# to how a consumer runs a generator makes no other generator.
#
# ## The provenance stamp
#
# `scripts/build-sce.sh` writes `<bin dir>/.sce-codegen.pin` after a SUCCESSFUL
# build, holding the exact source state it built from. Consumers recompute that
# same token from the tree and compare STRINGS. No clock is involved, so none of
# the defeats of an mtime apply (that file says them).
#
# The token is `<full-rev>-<dirty-digest>`, not the rev alone, because
# `vendor/sce` is a working checkout: an uncommitted template edit changes what
# the binary must be, while HEAD stays put. When the checkout is clean the digest
# is the digest of empty input and the token is stable across machines.
#
# ## The store
#
# A build in one checkout served that checkout alone, so a new worktree, or a
# copy a build machine made of the tree, built the oracle again from nothing,
# one core for most of an hour, at a pin another tree of the same machine had
# built already. So `scripts/build-sce.sh` also keeps the build of a CLEAN
# source state in the machine's oracle store (the one
# `scripts/lib/oracle_store.py` keeps zenohd in), at
#
#     <store>/sce-codegen/<rev>-<dirty digest>-<recipe digest>-<toolchain>/
#
# whose name is everything that decides the binary: the source token below, the
# digest of `scripts/build-sce.sh` (its cargo command and features), and the
# channel of the wz toolchain it builds with. Every consumer asks
# `sce_codegen_binary`, which takes the entry for the tree's state when it holds
# a build and the checkout's build otherwise; the Rust door decides the same way
# (`wz_codegen_build::sce_codegen_build`). The entry carries the same stamp, and
# a consumer compares it with the token it computes from the tree, so the rule
# above holds in both places. The entry's files are renamed into place, the
# stamp last, so a reader never takes a half-written one, and a lock beside each
# entry lets one build of it run at a time. A source state with changes of its
# own is built in its checkout only: no other tree holds it.
#
# The xtask of scripts/build-xtask.sh is kept the same way beside it, under its own name
# (<store>/xtask/<entry>/xtask, its stamp .xtask.pin).
#
# This file is PURE FUNCTION DEFINITIONS, as the one that sources it is.
#
# The token construction is `scripts/lib/vendored-oracle.sh`'s, which serves every checkout a build is
# made from. The Rust side has to reproduce it byte for byte.
# shellcheck source=scripts/lib/vendored-oracle.sh
source "$(dirname "${BASH_SOURCE[0]}")/vendored-oracle.sh"
# `wz_artifact_dir`: where a product of a tree path is (the rule, scripts/lib/artifact-root.sh).
# shellcheck source=scripts/lib/artifact-root.sh
source "$(dirname "${BASH_SOURCE[0]}")/artifact-root.sh"

WZ_SCE_DIR="vendor/sce"
# Where the CHECKOUT's build and its stamp are is the artifact-root rule's answer for vendor/sce,
# the place scripts/build-sce.sh's cargo writes them (it runs under the root's shim) and both doors
# read them when the store holds no build of the tree's state (`sce_codegen_binary`, and
# `wz_codegen_build::sce_codegen_build`). This was the literal
# `vendor/sce/target/release` until 2026-11-19: under a WZ_ARTIFACT_ROOT the gate read a binary
# and a stamp the build never wrote, so `sce_codegen_ensure` rebuilt on every call and refused
# after each rebuild, and verify-codegen ran whatever was left in the checkout. Absolute, so a
# caller does not prefix it with its root.
# shellcheck disable=SC2034  # read by the scripts that source this one
WZ_SCE_CODEGEN_BIN="$(wz_artifact_dir "$_wz_ar_checkout_l/vendor/sce")/target/release/sce-codegen"
WZ_SCE_CODEGEN_STAMP="$(wz_artifact_dir "$_wz_ar_checkout_l/vendor/sce")/target/release/.sce-codegen.pin"
# The recipe whose digest is part of a store entry's name: what build-sce.sh makes of the checkout
# (its cargo command, the features, the toolchain rule) is this file's text, so an edit to it is
# another binary. The Rust door reads the same file (`wz_codegen_build::SCE_CODEGEN_RECIPE`).
WZ_SCE_CODEGEN_RECIPE="$_wz_ar_checkout_l/scripts/build-sce.sh"
# How long a store entry no consumer took is kept: the window scripts/lib/oracle_store.py keeps a
# zenohd product of another recipe for. One entry is made per SCE pin, recipe and toolchain, so a
# store without a window grows by a binary at every move of the pin.
WZ_SCE_CODEGEN_STORE_DAYS=14

# sce_codegen_source_token <sce-dir>
#
# Print the token identifying the SCE source state a build would consume, or
# print nothing and return 1 when it cannot be established (no checkout, no git).
#
# The dirty digest folds BOTH the untracked/modified listing and the tracked
# diff, for the same reason bx's tree fingerprint does: `git status --porcelain`
# alone cannot see a change that leaves the path list identical, and `git diff`
# alone cannot see a new untracked template.
#
# The digest is computed by `git hash-object`, deliberately, and not by md5sum
# or sha256sum. GIT IS THE ONLY DEPENDENCY THIS TOKEN HAS, which is what lets
# the Rust side (crates/wz-codegen-build) recompute the identical string with
# two subprocess calls and no hashing crate. A token only one language can
# compute is a token the other language has to trust, and the whole point here
# is that nothing trusts the binary's own claim about itself.
#
# `target/` IS EXCLUDED, and that is load-bearing rather than tidiness. The
# token must describe the SOURCE state that determines the binary; `target/`
# holds the binary and the stamp itself. Include it and the record changes the
# thing it records — writing the stamp makes the checkout dirty, which moves the
# token, so the stamp can never match and every consumer rebuilds or refuses
# forever. MEASURED: crates/wz-codegen-build/tests/system/files/provenance.rs caught exactly
# this, on a fixture whose `target/` was not gitignored. That today's
# vendor/sce happens to ignore `target/` is a fact about upstream's .gitignore,
# not a property of this gate, and it is not something to depend on.
sce_codegen_source_token() {
    vendored_oracle_git_token "${1:-$WZ_SCE_DIR}"
}

# sce_codegen_stamped_token [stamp-path]
#
# Print the token the built binary carries, or nothing when unstamped. An
# unstamped binary is treated as UNKNOWN provenance and therefore as stale:
# every binary this repo builds has been stamped since this file landed, so an
# unstamped one predates the gate and is exactly the case it exists to catch.
sce_codegen_stamped_token() {
    vendored_oracle_stamped_token "${1:-$WZ_SCE_CODEGEN_STAMP}"
}

# sce_codegen_write_stamp <sce-dir> <stamp-path>
#
# Record the source state a just-completed build consumed. Called by
# build-sce.sh AFTER cargo reports success — never before, so a failed build
# cannot leave behind a stamp asserting freshness it does not have.
sce_codegen_write_stamp() {
    local dir="$1" stamp="$2"
    # No git to read: leave the binary UNSTAMPED rather than stamp it with a
    # guess — which is what an empty token asks the writer to do. Unstamped
    # reads as stale, which is the safe direction.
    vendored_oracle_write_stamp "$stamp" "$(sce_codegen_source_token "$dir" || true)"
}

# sce_codegen_store_root
#
# The machine's oracle store: WZ_ORACLE_STORE, else $XDG_CACHE_HOME/watching-zenoh/oracles, else
# $HOME/.cache/watching-zenoh/oracles -- the order `store_root` in scripts/lib/oracle_store.py
# reads them in, and the Rust door's (`wz_codegen_build::oracle_store_root`). A value that is
# empty or relative is passed over, as the XDG rule says of its variables: a relative one names
# another place from every directory a consumer runs in. Nothing, and 1, when none is left.
sce_codegen_store_root() {
    if [[ "${WZ_ORACLE_STORE:-}" == /* ]]; then
        printf '%s\n' "$WZ_ORACLE_STORE"
    elif [[ "${XDG_CACHE_HOME:-}" == /* ]]; then
        printf '%s/watching-zenoh/oracles\n' "${XDG_CACHE_HOME%/}"
    elif [[ "${HOME:-}" == /* ]]; then
        printf '%s/.cache/watching-zenoh/oracles\n' "${HOME%/}"
    else
        return 1
    fi
}

# sce_codegen_toolchain [<checkout>]
#
# The toolchain the checkout's rust-toolchain.toml names, which build-sce.sh builds with: the name
# on the first line that is exactly `channel = "<name>"`. Nothing, and 1, when there is no such
# line or its name holds a character outside [A-Za-z0-9._+-], because the name is a path
# component of a store entry. The Rust door reads it the same way
# (`wz_codegen_build::toolchain_channel`).
sce_codegen_toolchain() {
    local file="${1:-$_wz_ar_checkout_l}/rust-toolchain.toml"
    local line channel line_re='^channel = "(.*)"$' name_re='^[A-Za-z0-9._+-]+$'
    [[ -r "$file" ]] || return 1
    while IFS= read -r line || [[ -n "$line" ]]; do
        [[ "$line" =~ $line_re ]] || continue
        channel="${BASH_REMATCH[1]}"
        [[ "$channel" =~ $name_re ]] || return 1
        printf '%s\n' "$channel"
        return 0
    done <"$file"
    return 1
}

# sce_codegen_store_entry [<sce-dir>]
#
# The store entry for the sce-codegen built from <sce-dir>'s source state with this checkout's
# recipe and toolchain, <store>/sce-codegen/<rev>-<dirty digest>-<recipe digest>-<toolchain>,
# printed whether it exists or not. Nothing, and 1, when a part of the name cannot be
# established. The Rust door names the same path (`wz_codegen_build::sce_codegen_store_entry`).
sce_codegen_store_entry() {
    local dir="${1:-$WZ_SCE_DIR}" store made_from channel
    store="$(sce_codegen_store_root)" || return 1
    made_from="$(vendored_oracle_recipe_token "$dir" "$WZ_SCE_CODEGEN_RECIPE")" || return 1
    channel="$(sce_codegen_toolchain)" || return 1
    printf '%s/sce-codegen/%s-%s\n' "${store%/}" "$made_from" "$channel"
}

# sce_codegen_stamp_of <binary>
#
# The provenance stamp of a built sce-codegen: beside it, in the checkout and in the store alike.
sce_codegen_stamp_of() {
    printf '%s/.sce-codegen.pin\n' "$(dirname "$1")"
}

# sce_codegen_entry_holds <entry> <token> [<program>]
#
# 0 when the directory <entry> holds a build of the source state <token>: its binary is
# executable and the stamp beside it names <token>. The stamp is the last file a publisher
# renames into place, so an entry left half-written is not taken.
sce_codegen_entry_holds() {
    local entry="$1" want="$2" program="${3:-sce-codegen}" have
    [[ -n "$want" && -x "$entry/$program" ]] || return 1
    have="$(sce_codegen_stamped_token "$entry/.$program.pin" || true)"
    [[ "$have" == "$want" ]]
}

# sce_codegen_token_is_clean <token>
#
# 0 when the source token names a checkout with no changes of its own: its dirty digest is the
# digest of empty input, taken the way the token's own is. Only such a state is put in the store;
# any other belongs to the one checkout that holds it.
sce_codegen_token_is_clean() {
    local empty
    empty="$(git hash-object --stdin </dev/null 2>/dev/null)" || return 1
    [[ -n "$empty" && "$1" == *"-$empty" ]]
}

# sce_codegen_store_publish <binary> <entry> <token>
#
# Put <binary>, built from the source state <token>, into the store entry <entry>, under the name
# of the program the entry is one of. Each file is copied under a name no reader takes and renamed into place, the stamp last, so a reader finds
# the entry whole or does not take it (`sce_codegen_entry_holds`). Two publishers of one entry
# write the same bytes, so the second rename changes nothing a reader can tell. 1 when the store
# cannot be written; the caller still has the checkout's build.
sce_codegen_store_publish() {
    local bin="$1" entry="$2" token="$3" program part
    program="$(basename "$(dirname "$entry")")"
    mkdir -p -- "$entry" 2>/dev/null || return 1
    part="$entry/.part.$$"
    if cp -- "$bin" "$part.bin" 2>/dev/null \
        && chmod 0755 "$part.bin" \
        && mv -f -- "$part.bin" "$entry/$program" \
        && printf '%s\n' "$token" >"$part.pin" \
        && mv -f -- "$part.pin" "$entry/.$program.pin"; then
        touch -- "$entry/.used" 2>/dev/null || true
        return 0
    fi
    rm -f -- "$part.bin" "$part.pin" 2>/dev/null || true
    return 1
}

# sce_codegen_store_mark_used <binary>
#
# Record that a consumer took <binary> from the store, which keeps its entry from being pruned. A
# binary outside the store is left alone.
sce_codegen_store_mark_used() {
    local entry store
    entry="$(dirname "$1")"
    [[ "$entry" != "$_wz_ar_checkout_l"/products/* ]] || return 0
    store="$(sce_codegen_store_root)" || return 0
    [[ "$entry" == "${store%/}"/* ]] || return 0
    touch -- "$entry/.used" 2>/dev/null || true
}

# sce_codegen_store_prune <kept-entry>
#
# Remove the entries beside <kept-entry> no consumer took for WZ_SCE_CODEGEN_STORE_DAYS days. Each
# goes under its own lock, taken without waiting, so an entry a build is writing stays, and
# <kept-entry> and a directory whose name is not an entry's are never removed. Without flock
# nothing is removed: whether a build holds an entry cannot be known there.
sce_codegen_store_prune() {
    local kept="${1%/}" entry mark
    local name_re='^[0-9a-f]{40,64}(-[0-9a-f]{40,64})*-[A-Za-z0-9._+-]+$'
    command -v flock >/dev/null 2>&1 || return 0
    for entry in "${kept%/*}"/*/; do
        entry="${entry%/}"
        [[ -d "$entry" && "${entry##*/}" != "${kept##*/}" ]] || continue
        [[ "${entry##*/}" =~ $name_re ]] || continue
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

# sce_codegen_store_lock <label> <entry>
#
# Hold the lock of a store entry on fd 9 until the calling script ends, saying so each
# minute while another build of the entry holds it: a remote run that prints
# nothing for an hour is ended as hung, and that build can take longer. 1 when no
# lock can be taken here (no flock, or a store that cannot be written).
sce_codegen_store_lock() {
    local label="$1" lock="$2.lock" rc
    command -v flock >/dev/null 2>&1 || return 1
    mkdir -p -- "$(dirname "$lock")" 2>/dev/null || return 1
    { exec 9>>"$lock"; } 2>/dev/null || return 1
    while :; do
        rc=0
        flock -w 60 -E 75 9 || rc=$?
        case "$rc" in
            0) return 0 ;;
            75) echo "$label: another build holds $lock; waiting" >&2 ;;
            *) return 1 ;;
        esac
    done
}
