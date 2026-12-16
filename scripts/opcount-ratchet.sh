#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- opcount-ratchet.sh: one lane of the instruction ratchet, whether an operation of the
# pico C library costs more instructions at this tree than at the commit its row of deploy/opcount_ratchet.json is of
# (docs/pico-perf-matrix.md section 3.3).
#
#   scripts/opcount-ratchet.sh get       a get, and the queryable that answers it
#   scripts/opcount-ratchet.sh send      a put, and the paced loop alone
#   scripts/opcount-ratchet.sh declare   the declarations and the open
#
# For each commit the lane's rows are of (opcount_ratchet.py --lane), scripts/pico-compare.sh opcount-pair builds the
# library of that commit and this tree's and reads both in one run, so no figure of another machine is compared; then
# opcount_ratchet.py --judge reads the runs together. The runs' record.txt, per-op.tsv and report.txt stay under
# target/opcount-ratchet/<lane>/<commit>/. A cell below its row is kept in target/opcount-ratchet/lowered/<lane>.json,
# the receipt the next landing files (scripts/lib/opcount_lowered.py); with none the lane leaves no such file.
#
# EXIT. The judge's: 0 every cell held, 1 one rose, 3 one could not be judged, 2 refused. Only 0 is a pass.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" || exit 2

lane="${1:-}"
pairs="$(python3 "$ROOT/scripts/lib/opcount_ratchet.py" --lane "$lane")" || {
    echo "opcount-ratchet: NOT-MEASURED, the lane '$lane' has no pairs to read (opcount_ratchet.py said why above)" >&2
    exit 2
}
kept="$WZ_ARTIFACTS/target/opcount-ratchet/$lane"
# A lane that ends before its judge leaves no receipt of an earlier run.
rm -rf -- "$kept" "$WZ_ARTIFACTS/target/opcount-ratchet/lowered/$lane.json"
mkdir -p "$kept" || exit 2

runs=()
while read -r commit ops; do
    echo "opcount-ratchet: $ops at ${commit:0:10} and at this tree"
    last="$WZ_ARTIFACTS/target/pico-compare/opcount-last/$(hostname)"
    rm -rf -- "$last"
    # A pair's exit is not the lane's: what it did not measure is in its record and the judge says it, unless it left
    # no record.
    bash "$ROOT/scripts/pico-compare.sh" opcount-pair "$commit" "$ops" </dev/null
    rc=$?
    if [[ ! -f "$last/record.txt" || ! -f "$last/per-op.tsv" ]]; then
        echo "opcount-ratchet: NOT-MEASURED, the pair with $commit left no run (exit $rc)" >&2
        exit 2
    fi
    mv -- "$last" "$kept/$commit"
    runs+=("$kept/$commit")
done <<<"$pairs"

python3 "$ROOT/scripts/lib/opcount_ratchet.py" --judge "${runs[@]}" \
    --receipt "$WZ_ARTIFACTS/target/opcount-ratchet/lowered/$lane.json"
