#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# bless-captures.sh: take what the encoders emit now as the tracked captures of captures/.
#
# The byte-identity check of a tracked capture (crates/wz-capture/src/golden.rs) keeps the bytes
# the encoders emit at the product path target/captures/<name> (under WZ_ARTIFACT_ROOT when that is
# set, scripts/lib/artifact-root.sh) when they differ from captures/<name>, and fails. This copies
# each kept file whose name a tracked capture has over that capture and removes the kept file, so
# no test run writes a file it checks. Run the checks again afterwards: they are what believe the
# result. A kept file with no tracked capture of its name is refused, and so is a run that finds
# nothing kept, since then no check said what the encoders emit.
#
# Usage: bash scripts/bless-captures.sh
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
# shellcheck source=scripts/lib/artifact-root.sh
source "$root/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$root"
cd "$root"

kept_dir=$(wz_artifact_dir target/captures)
if [ ! -d "$kept_dir" ]; then
    echo "bless-captures: nothing is kept at $kept_dir; run the byte-identity check of a capture first" >&2
    exit 1
fi

taken=0
refused=0
for kept in "$kept_dir"/*; do
    [ -e "$kept" ] || continue
    name=$(basename "$kept")
    tracked="captures/$name"
    if ! git ls-files --error-unmatch -- "$tracked" >/dev/null 2>&1; then
        echo "bless-captures: FAIL $kept names no tracked capture ($tracked)" >&2
        refused=1
        continue
    fi
    cp -- "$kept" "$tracked"
    rm -- "$kept"
    echo "bless-captures: took $tracked ($(wc -c <"$tracked") bytes)"
    taken=$((taken + 1))
done

if [ "$taken" -eq 0 ] && [ "$refused" -eq 0 ]; then
    echo "bless-captures: nothing is kept at $kept_dir; run the byte-identity check of a capture first" >&2
    exit 1
fi
exit "$refused"
