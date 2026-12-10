#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# What the session policies that act on a full, stalled or cut link do to a pico program, in
# numbers: the measurement docs/link-policy-effects.md designs, for every row of its table.
#
#   scripts/measure-link-policies.sh [--rows R0,R1,...] [--repeats N] [--scenarios S0,S1,...]
#                                    [--out DIR]
#
# Run it on a build machine through bx, with no --host:
#
#   bx -- bash scripts/measure-link-policies.sh
#
# For each row it builds the pico C library in the form the drop-in legs link, the cooperative
# engine's build of zenoh-pico's reference header (`pico_build_coop_reference` of run-ci.sh): the
# header's features with the host's secure channel, the policies zenoh-pico built from the header
# runs (`wz_config.py --env pico`), and no `std`. The probe is compiled against that header's arm
# (`PicoHeaderArm::MultiThreaded`), so the library has to carry what the header states; the
# crate's default build carries far less of it. The row's policy values follow the header's in
# the build's environment, so the row's own win; the build goes into a target directory of the
# row's own (crates/target/link-policy/<row> under the artifact root), and the measurement
# files::pico_link_policy_effects::link_policy_effects_measurement runs against that library. Row
# R0 measures the real zenoh-pico 1.10.2 beside it, as row P.
#
#   R0  every policy at its default (the upstream profile)
#   R1  WZ_POLICY_TX_NO_PROGRESS_DEADLINE=on
#   R2  WZ_POLICY_TX_EXPIRY_KEEPS_SESSION=on
#   R3  both of R1 and R2
#   R4  WZ_POLICY_HELD_PUBLISH_DROP=every-face
#   R5  WZ_POLICY_RELIABLE_GAP_RECONNECT=always
#   R6  WZ_POLICY_PUBLISHER_ADMISSION_RETRY=on, built with `publish-retry` as well: the probe's
#       drop streams state a bounded retry of RETRY_ATTEMPTS attempts RETRY_DELAY_MS apart
#       (`zext_publisher_put`). zenoh-pico has no door to state one, so R6 measures wz alone.
#
# Every run is appended to <out>/runs.jsonl; <out>/meta.json records the commit, the host and the
# command line. The table is printed last, by `scripts/wz-verify.sh link_policy_table`, and the same
# command prints it again from <out> alone. --out defaults to
# target/link-policy-results/<UTC time> under the artifact root.
#
# EXIT. 0 when every row was built and measured and the table printed. 1 when a row's library did
# not build or its measurement failed (the other rows are still measured; the control's failure to
# complete a scenario is the measurement's only failure). 2 when refused: an argument, a row name.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=scripts/lib/artifact-root.sh
source "$ROOT/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$ROOT" || exit 2

say() { echo "measure-link-policies: $*"; }
refuse() {
    say "refused: $*" >&2
    exit 2
}

ALL_ROWS="R0,R1,R2,R3,R4,R5,R6"
# The retry R6's puts state: enough attempts to outlast a stall of a few milliseconds, each a
# millisecond apart, within the bounds of `zext_retry_t`.
RETRY_ATTEMPTS=10
RETRY_DELAY_MS=1
rows="$ALL_ROWS"
repeats=""
scenarios=""
out=""
command_line=("$0" "$@")
while (($# > 0)); do
    case "$1" in
        --rows)
            rows="${2:?--rows is a comma list of R0 to R6}"
            shift 2
            ;;
        --repeats)
            repeats="${2:?--repeats is a number}"
            shift 2
            ;;
        --scenarios)
            scenarios="${2:?--scenarios is a comma list of S0 to S5}"
            shift 2
            ;;
        --out)
            out="${2:?--out names a directory}"
            shift 2
            ;;
        *)
            refuse "unknown argument $1 (see this script's header)"
            ;;
    esac
done
if [[ -n "$repeats" && ! "$repeats" =~ ^[1-9][0-9]*$ ]]; then
    refuse "--repeats $repeats is not a positive number"
fi
if [[ -n "$scenarios" && ! "$scenarios" =~ ^S[0-5](,S[0-5])*$ ]]; then
    refuse "--scenarios $scenarios is not a comma list of S0 to S5"
fi

# row_env <row>: the policy values of the row, one NAME=value a line; nothing for R0.
row_env() {
    case "$1" in
        R0) ;;
        R1) echo "WZ_POLICY_TX_NO_PROGRESS_DEADLINE=on" ;;
        R2) echo "WZ_POLICY_TX_EXPIRY_KEEPS_SESSION=on" ;;
        R3)
            echo "WZ_POLICY_TX_NO_PROGRESS_DEADLINE=on"
            echo "WZ_POLICY_TX_EXPIRY_KEEPS_SESSION=on"
            ;;
        R4) echo "WZ_POLICY_HELD_PUBLISH_DROP=every-face" ;;
        R5) echo "WZ_POLICY_RELIABLE_GAP_RECONNECT=always" ;;
        R6) echo "WZ_POLICY_PUBLISHER_ADMISSION_RETRY=on" ;;
        *) return 1 ;;
    esac
}

# row_features <row>: the features of the ABI crate the row adds to the reference build.
row_features() {
    case "$1" in
        R6) echo "publish-retry" ;;
        *) ;;
    esac
}

# The three functions below say what run-ci.sh's `pico_coop_reference_features`, `pico_lib_args`
# and `pico_build_coop_reference` say, in the same words: run-ci.sh runs its lanes when read, so
# it cannot be sourced.

# reference_features <header>: the ABI crate's cargo words for the cooperative engine's build of
# the header, with rustls (`transport-link-tls`) for the host's secure channel in the place of the
# Mbed TLS one the header's `Z_FEATURE_LINK_TLS` maps to.
reference_features() {
    local words head feature
    local -a listed kept=()
    words="$(cd "$ROOT" && python3 scripts/lib/wz_config.py --features pico --engine coop "$1")" || return 1
    head="${words%%--features *}"
    if [[ "$head" == "$words" ]]; then
        echo "$words"
        return 0
    fi
    IFS=, read -ra listed <<<"${words#*--features }"
    for feature in "${listed[@]}"; do
        [[ "$feature" == tls-mbedtls ]] && feature=transport-link-tls
        kept+=("$feature")
    done
    local IFS=,
    echo "${head}--features ${kept[*]}"
}

# library_args <words>: the cargo words that build the pico C library (`wz-capi-pico-lib`) from
# the ABI crate's, each feature named through the library's dependency on it (`abi/`).
library_args() {
    local word next="" rewritten=()
    # shellcheck disable=SC2086 # the cargo arguments are words on purpose
    for word in $1; do
        if [[ "$next" == features ]]; then
            word="abi/${word//,/,abi/}"
            next=""
        elif [[ "$word" == --features ]]; then
            next=features
        fi
        rewritten+=("$word")
    done
    echo "${rewritten[*]}"
}

IFS=',' read -r -a row_list <<<"$rows"
((${#row_list[@]} > 0)) || refuse "--rows names no row"
for row in "${row_list[@]}"; do
    row_env "$row" >/dev/null || refuse "--rows names $row; a row is one of $ALL_ROWS"
done

command -v python3 >/dev/null 2>&1 || refuse "python3 is not on PATH"
command -v cargo >/dev/null 2>&1 || refuse "cargo is not on PATH"
host="$(rustc -vV | sed -n 's/^host: //p')"
[[ -n "$host" ]] || refuse "rustc named no host target"

if [[ -z "$out" ]]; then
    out="$WZ_ARTIFACTS/target/link-policy-results/$(date -u +%Y%m%dT%H%M%SZ)"
fi
mkdir -p "$out" || refuse "$out cannot be made"
out="$(cd "$out" && pwd)"
runs="$out/runs.jsonl"
: >"$runs"

python3 - "$out/meta.json" "$(git -C "$ROOT" rev-parse HEAD)" "$(uname -n)" "$rows" \
    "${repeats:-3}" "${scenarios:-S0,S1,S2,S3,S4,S5}" "${command_line[@]}" <<'PY'
import json
import sys
from datetime import datetime, timezone

path, commit, host, rows, repeats, scenarios, *command = sys.argv[1:]
with open(path, "w", encoding="utf-8") as fh:
    json.dump({"commit": commit, "host": host, "rows": rows.split(","), "repeats": int(repeats),
               "scenarios": scenarios.split(","), "command": command,
               "started_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")}, fh,
              indent=2)
    fh.write("\n")
PY

# The real zenoh-pico: the control's library and the headers both builds of the probe compile
# against, among them the reference header every row's library is built from.
bash "$ROOT/scripts/build-zenoh-pico-cli.sh"
reference_header="$WZ_ARTIFACTS/target/zenoh-pico-build/zenohpico/include/zenoh-pico/config.h"
[[ -f "$reference_header" ]] || refuse "the zenoh-pico build left no $reference_header"
reference_words="$(reference_features "$reference_header")" ||
    refuse "wz_config.py read no features from $reference_header"
reference_env="$(cd "$ROOT" && python3 scripts/lib/wz_config.py --env pico "$reference_header")" ||
    refuse "wz_config.py read no policies from $reference_header"
# Its NAME=value words, however they are spaced; none holds a space of its own.
# shellcheck disable=SC2206 # the words are split on purpose, as run-ci.sh's `env $reference_env`
reference_policy=($reference_env)

failed=()
for row in "${row_list[@]}"; do
    mapfile -t policy < <(row_env "$row")
    words="$reference_words"
    added="$(row_features "$row")"
    if [[ -n "$added" ]]; then
        if [[ "$words" == *"--features "* ]]; then
            words="$words,$added"
        else
            words="$words --features $added"
        fi
    fi
    read -ra library_words <<<"$(library_args "$words")"
    target="$WZ_ARTIFACTS/crates/target/link-policy/$row"
    library="$target/$host/capi-nostd/libwz_capi_pico.so"
    say "row $row: building the pico C library (${policy[*]:-every policy as the reference header states it})"
    if ! (cd "$ROOT/crates" && env "${reference_policy[@]}" "${policy[@]}" cargo build -p wz-capi-pico-lib \
        "${library_words[@]}" --profile capi-nostd --config .cargo/capi-nostd.toml --target "$host" \
        --target-dir "$target"); then
        say "row $row: the library did not build" >&2
        failed+=("$row")
        continue
    fi
    if [[ ! -f "$library" ]]; then
        say "row $row: the build left no $library" >&2
        failed+=("$row")
        continue
    fi
    measure_env=(
        "WZ_LINK_POLICY_CDYLIB=$library"
        "WZ_LINK_POLICY_ROW=$row"
        "WZ_LINK_POLICY_OUT=$runs"
    )
    if [[ "$row" == R0 ]]; then
        measure_env+=("WZ_LINK_POLICY_CONTROL=1")
    fi
    if [[ "$row" == R6 ]]; then
        measure_env+=("WZ_LINK_POLICY_RETRY=$RETRY_ATTEMPTS,$RETRY_DELAY_MS")
    fi
    if [[ -n "$repeats" ]]; then
        measure_env+=("WZ_LINK_POLICY_REPEATS=$repeats")
    fi
    if [[ -n "$scenarios" ]]; then
        measure_env+=("WZ_LINK_POLICY_SCENARIOS=$scenarios")
    fi
    say "row $row: measuring $library"
    # The test build does not read the policy values: only the library carries them, so every row
    # runs one build of the test.
    if ! (cd "$ROOT/crates" && env "${measure_env[@]}" cargo test -p wz-integration-tests --test it -- \
        --ignored --exact files::pico_link_policy_effects::link_policy_effects_measurement --nocapture); then
        say "row $row: the measurement failed" >&2
        failed+=("$row")
    fi
done

bash "$ROOT/scripts/wz-verify.sh" link_policy_table "$out"
say "runs in $runs"
if ((${#failed[@]} > 0)); then
    say "rows not measured whole: ${failed[*]}" >&2
    exit 1
fi
