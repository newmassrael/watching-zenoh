#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# refresh-image-locks.sh: write the lockfile of every image under deploy/ as cargo resolves it
# now, by asking cargo for the image's metadata in its own directory, with no network.
#
# Each image is a workspace of its own that builds path crates of crates/, so a change to a
# dependency of one of those crates leaves the images' lockfiles behind their manifests. The gates
# read them with --locked and do not write them (scripts/lib/tokio_exit_ratchet.py, router_reach),
# so a stale one is a red that names this script. A commit that changes a dependency runs it and
# commits what it writes. Only what cargo changes changes: no version line is raised by hand.
#
# Usage: bash scripts/refresh-image-locks.sh
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"

mapfile -t manifests < <(git ls-files 'deploy/*Cargo.toml')
if [ "${#manifests[@]}" -eq 0 ]; then
    echo "refresh-image-locks: no image manifest under deploy/" >&2
    exit 1
fi

failed=0
for manifest in "${manifests[@]}"; do
    dir=$(dirname "$manifest")
    if (cd "$dir" && cargo metadata --format-version 1 --offline >/dev/null); then
        echo "refresh-image-locks: $dir"
    else
        echo "refresh-image-locks: FAIL cargo could not resolve $dir offline" >&2
        failed=1
    fi
done
exit "$failed"
