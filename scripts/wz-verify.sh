#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# wz-verify.sh -- the one way a hook, a lane or a script runs a gate of tools/wz-verify.
#
#   bash scripts/wz-verify.sh <gate> [ARGS...]
#
# <gate> is the Python module the gate ports (`upstream_citation_anchor_gate`) and ARGS are that
# script's own arguments; what the gate prints and its exit code are this script's. Relative paths
# in ARGS are read from the repository root, where every hook and lane already runs.
#
# The tree a gate reads is the one this file belongs to, named to the binary with --root, as each
# script resolved its own REPO from its path: a copy of the tree with no .git (an archive the lane
# planner unpacks to list a parted lane) is read from the disk, the way the script read it.
#
# Every call builds first, or runs the store's build of exactly its sources (below). The build is
# cargo's incremental one, so it costs nothing when the
# sources have not moved, and it is never skipped: a gate run from a binary older than its sources
# would judge with rules the tree no longer holds. A build that fails ends here with cargo's message
# and a non-zero exit, and nothing falls back to the Python script: a fallback would hide a broken
# port behind a green verdict, and a hook must fail closed.
#
# The binary lives where the artifact root puts the products of tools/wz-verify
# (scripts/lib/artifact-root.sh). The target directory is named on the command line, so a
# CARGO_TARGET_DIR in the caller's environment cannot move the binary away from the path run here.
# No caller names that path: it is this file's to know.
#
# A copy has no build directory of its own: one inside it would enter the population a gate walks,
# and one beside each new copy is a cold build every time. A copy builds under the checkout its
# caller names in WZ_VERIFY_BUILD_CHECKOUT, in a directory keyed by the content of the copy's
# tools/wz-verify. Cargo judges a path crate fresh by its files' times, and an unpacked archive
# carries its commit's times, so a target directory shared by two different sources could hand one
# the other's binary; keyed by content, a directory only ever holds builds of identical sources,
# and the times decide only whether identical work is done again. The toolchain, the cargo
# configuration and the flags are in cargo's own fingerprint, so the key needs only the sources.
# A copy with no checkout named is refused rather than built inside itself.
#
# The store. A caller that keeps builds between machines of one image (a hosted job's cache, which
# starts each run on a fresh runner) names a directory in WZ_VERIFY_STORE; a checkout whose
# tools/wz-verify, rust-toolchain.toml and .cargo/config.toml are the commit's then runs the
# binary kept there under the key of those three (their git ids) and of the flags cargo reads from
# the environment, and builds it there first when it is missing. The key holds every input of the
# release binary (its dep-info lists no file outside tools/wz-verify), so a kept binary is never
# older than its sources; a checkout with changes of its own is built as above. Two arguments
# serve that caller and run no gate:
#   --entry <file>  append `path=<entry>` and `name=<key>` to <file> (a workflow step's output
#                   file), or nothing when the checkout has no entry; build nothing
#   --build         make the binary this checkout's calls run
# The cache that carries the store between runs is .github/actions/wz-verify.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

usage() {
    echo "usage: scripts/wz-verify.sh <gate> [ARGS...] | --entry <file> | --build" >&2
    echo "  a gate is named by the Python module it ports" >&2
    exit 2
}
(($# > 0)) || usage
mode=gate
case "$1" in
    --entry)
        (($# == 2)) || usage
        mode=entry
        entry_out="$2"
        ;;
    --build)
        (($# == 1)) || usage
        mode=build
        ;;
    -*) usage ;;
esac

# shellcheck source=scripts/lib/artifact-root.sh
source "$root/scripts/lib/artifact-root.sh"

# The store's entry for the checkout at $tree, printed; nothing when no store is named or the
# checkout's inputs of the build have changes of their own.
store_entry() {
    local store="${WZ_VERIFY_STORE:-}"
    local inputs=(tools/wz-verify rust-toolchain.toml .cargo/config.toml)
    [[ -n "$store" ]] || return 0
    if [[ "$store" != /* ]]; then
        echo "wz-verify.sh: WZ_VERIFY_STORE must be an absolute path, got '$store'" >&2
        return 2
    fi
    # A command substitution does not inherit errexit, so each step's failure is returned here.
    local changes key
    changes="$(git -C "$tree" status --porcelain --untracked-files=all -- "${inputs[@]}")" || return 2
    [[ -z "$changes" ]] || return 0
    key="$(
        set -o pipefail
        {
            git -C "$tree" ls-tree --full-tree HEAD -- "${inputs[@]}"
            env | LC_ALL=C sort | grep -E '^(RUSTC|RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_BUILD_[A-Z_]+|CARGO_PROFILE_[A-Z_]+|CARGO_TARGET_[A-Z0-9_]+_(LINKER|RUSTFLAGS))=' || true
        } | sha256sum
    )" || return 2
    mkdir -p -- "$store" || return 2
    printf '%s/%s\n' "$store" "${key%% *}"
}

# Physical, as git names a checkout's top level and as each script's resolved path named it.
tree="$(cd "$root" && pwd -P)"
top="$(git -C "$tree" rev-parse --show-toplevel 2>/dev/null || true)"
entry=""
if [[ -n "$top" && "$(cd "$top" && pwd -P)" == "$tree" ]]; then
    wz_artifact_root_init "$root" || exit 2
    target="$(wz_artifact_dir "$root/tools/wz-verify")/target"
    entry="$(store_entry)"
else
    checkout="${WZ_VERIFY_BUILD_CHECKOUT:-}"
    if [[ "$checkout" != /* || ! -f "$checkout/tools/wz-verify/Cargo.toml" ]]; then
        echo "wz-verify.sh: $tree is no checkout's top level, so it has no place to build in" >&2
        echo "  name the checkout that builds it with WZ_VERIFY_BUILD_CHECKOUT (an absolute path)" >&2
        exit 2
    fi
    wz_artifact_root_init "$checkout" || exit 2
    copies="$(wz_artifact_dir "$checkout/tools/wz-verify")/target/copies"
    key="$(cd "$tree/tools/wz-verify" &&
        find . -path ./target -prune -o \( -type f -o -type l \) -print0 |
        LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum)"
    target="$copies/${key%% *}"
    mkdir -p "$target"
    touch "$target"
    # Each copy's build is a whole release target directory; the four used last are kept, so the
    # stream of trees a planner reads does not grow the disk without end.
    # shellcheck disable=SC2012
    ls -1td -- "$copies"/*/ | tail -n +5 | while IFS= read -r stale; do
        rm -rf -- "$stale"
    done
fi

if [[ "$mode" == entry ]]; then
    [[ -z "$entry" ]] || printf 'path=%s\nname=%s\n' "$entry" "${entry##*/}" >>"$entry_out"
    exit 0
fi

cd "$root"
binary="$target/release/wz-verify"
if [[ -z "$entry" || ! -x "$entry" ]]; then
    cargo build --release --locked -q -p wz-verify --manifest-path "$root/tools/wz-verify/Cargo.toml" --target-dir "$target"
    if [[ -n "$entry" ]]; then
        # Whole or absent: a call beside this one runs the entry only once it is renamed in.
        cp -- "$binary" "$entry.$$"
        mv -f -- "$entry.$$" "$entry"
    fi
fi
[[ -z "$entry" ]] || binary="$entry"
[[ "$mode" == gate ]] || exit 0
exec "$binary" --root "$tree" "$@"
