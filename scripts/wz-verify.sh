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

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if (($# == 0)); then
    echo "usage: scripts/wz-verify.sh <gate> [ARGS...]" >&2
    echo "  a gate is named by the Python module it ports" >&2
    exit 2
fi

# shellcheck source=scripts/lib/artifact-root.sh
source "$root/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$root" || exit 2
target="$(wz_artifact_dir "$root/tools/wz-verify")/target"

cd "$root"
cargo build --release --locked -q -p wz-verify --manifest-path "$root/tools/wz-verify/Cargo.toml" --target-dir "$target"
exec "$target/release/wz-verify" "$@"
