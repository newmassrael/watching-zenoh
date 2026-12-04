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
# Every call builds first. The build is cargo's incremental one, so it costs nothing when the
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

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if (($# == 0)); then
    echo "usage: scripts/wz-verify.sh <gate> [ARGS...]" >&2
    echo "  a gate is named by the Python module it ports" >&2
    exit 2
fi

# shellcheck source=scripts/lib/artifact-root.sh
source "$root/scripts/lib/artifact-root.sh"

# Physical, as git names a checkout's top level and as each script's resolved path named it.
tree="$(cd "$root" && pwd -P)"
top="$(git -C "$tree" rev-parse --show-toplevel 2>/dev/null || true)"
if [[ -n "$top" && "$(cd "$top" && pwd -P)" == "$tree" ]]; then
    wz_artifact_root_init "$root" || exit 2
    target="$(wz_artifact_dir "$root/tools/wz-verify")/target"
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

cd "$root"
cargo build --release --locked -q -p wz-verify --manifest-path "$root/tools/wz-verify/Cargo.toml" --target-dir "$target"
exec "$target/release/wz-verify" --root "$tree" "$@"
