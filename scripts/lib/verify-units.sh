#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- verify-units.sh: how a lane of the measured verification reads,
# runs and judges its test units (docs/verification.md). scripts/verify.sh, whose header says what each lane is,
# scripts/verify-coverage.sh and scripts/verify-miri.sh source it, each naming in `plan_py` the program that
# resolves its units.

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
# shellcheck source=scripts/lib/artifact-root.sh
source "$repo_root/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$repo_root" || exit 2
out_home="$(realpath -m "${WZ_VERIFY_HOME:-$WZ_ARTIFACTS/target/verify}")"
budget="${WZ_VERIFY_BUDGET_S:-}"
if [[ -n "$budget" && ! "$budget" =~ ^[1-9][0-9]*$ ]]; then
    echo "verify.sh: WZ_VERIFY_BUDGET_S is $budget, not a whole number of seconds" >&2
    exit 2
fi
# The lane and the tier each passed unit's time is said under (`scripts/lib/lane_times.py`), none when empty.
timed="${WZ_VERIFY_TIMED:-}"
# shellcheck disable=SC2034  # read by the scripts that source this one
build_home="$(realpath -m "$WZ_ARTIFACTS/target/verify")"
: "${plan_py:?the program that resolves the units}"
channel=""
host=""
unit_lines=()
# The units a run names and the tests it names after `--` (`select_args`).
named=()
picked=()

# The pinned nightly and the host it builds for, which the machine must hold with the components named.
# Nothing is installed: a run of the fleet reads the place of a toolchain and cannot write there, so
# bx.toml's `rust-nightly` puts it there first, and a hosted job a step of its own. A machine that
# lacks one is said to by what it lacks, and the lane ends as one that measured nothing (exit 2).
toolchain() {
    local me="${0##*/}" component installed
    local -a lacking=()
    command -v cargo >/dev/null || { echo "$me: no cargo on PATH" >&2; exit 2; }
    command -v rustup >/dev/null || { echo "$me: no rustup on PATH (the lanes need its pinned nightly)" >&2; exit 2; }
    channel="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$repo_root/crates/wz-fuzz/rust-toolchain.toml")"
    [[ -n "$channel" ]] || { echo "$me: crates/wz-fuzz/rust-toolchain.toml names no channel" >&2; exit 2; }
    if ! installed="$(RUSTUP_AUTO_INSTALL=0 rustup component list --toolchain "$channel" --installed)"; then
        echo "$me: NOT MEASURED -- this machine has no toolchain $channel" >&2
        exit 2
    fi
    host="$(rustc "+$channel" -vV | sed -n 's/^host: //p')"
    [[ -n "$host" ]] || { echo "$me: rustc +$channel names no host target" >&2; exit 2; }
    # rustup prints a component of one host with the host after it.
    for component in "$@"; do
        grep -Fxq -e "$component" -e "$component-$host" <<<"$installed" || lacking+=("$component")
    done
    if ((${#lacking[@]})); then
        echo "$me: NOT MEASURED -- the $channel of this machine lacks: ${lacking[*]}" >&2
        exit 2
    fi
}

# The units and tests a run names, from its arguments past the lane's: UNIT... before `--` into
# named, TEST... after it into picked.
select_args() {
    named=()
    picked=()
    while (($#)); do
        if [[ "$1" == -- ]]; then
            shift
            picked=("$@")
            break
        fi
        named+=("$1")
        shift
    done
}

# The lane's units, resolved, into unit_lines. A lane with a unit of the C library or of a kit
# image provisions the pinned Kconfig interpreter first, which resolves the library's profile.
read_units() {
    local lane="$1" provision="$2" listing
    shift 2
    local -a named=("$@")
    if [[ "$provision" == provision ]]; then
        bash "$repo_root/scripts/provision-kconfiglib.sh"
    fi
    if ! listing="$(cd "$repo_root" && plain python3 "$plan_py" --units "$lane")"; then
        echo "verify.sh: the units of $lane did not resolve ($plan_py)" >&2
        exit 1
    fi
    mapfile -t unit_lines <<<"$listing"
    if ((${#unit_lines[@]} == 0)) || [[ -z "${unit_lines[0]}" ]]; then
        echo "verify.sh: lane $lane has no unit" >&2
        exit 1
    fi
    # The units named, each of the lane's: a lane that proves one unit's code runs that unit alone, not
    # every unit of the lane (the interpreter's whole lane is hours). A name the lane has not is refused,
    # so a misspelt unit never passes by running nothing.
    if ((${#named[@]})); then
        local name line kept=()
        for name in "${named[@]}"; do
            local found=0
            for line in "${unit_lines[@]}"; do
                # ID names every crate of the id, ID/CRATE the one.
                local id_crate="${line%%|*}/${line#*|}"
                id_crate="${id_crate%%|*}"
                if [[ "${line%%|*}" == "$name" || "$id_crate" == "$name" ]]; then
                    kept+=("$line")
                    found=1
                fi
            done
            if ((found == 0)); then
                echo "verify.sh: lane $lane has no unit $name (bash scripts/verify.sh units $lane lists them)" >&2
                exit 2
            fi
        done
        unit_lines=("${kept[@]}")
    fi
}

# Run a command without what a lane sets for its own builds (scripts/lib/verify_plan.py LANE_ENV
# says why): the units are resolved with the workspace's toolchain and flags, before a lane's.
plain() {
    env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS -u RUSTDOCFLAGS -u RUSTUP_TOOLCHAIN \
        -u LLVM_PROFILE_FILE -u MIRIFLAGS -u MIRI_SYSROOT "$@"
}

# The libtest count of a captured run, summed over its summary lines.
passed_in() {
    awk '/^test result: (ok|FAILED)\./ { for (i = 1; i <= NF; i++) if ($(i+1) ~ /^passed/) n += $i } END { print n + 0 }' "$1"
}

# Whether a captured run holds a sanitizer's report. The run's exit status is the report's verdict
# for the process cargo started; this reads the report of a child process a test started and did
# not judge.
reported_in() {
    grep -Eq '(WARNING|ERROR): (ThreadSanitizer|AddressSanitizer|LeakSanitizer)|SUMMARY: (ThreadSanitizer|AddressSanitizer|UndefinedBehaviorSanitizer)|: runtime error: ' "$1"
}

# Run one unit's tests, streamed and kept in LOG:
#   run_unit LOG LABEL CRATE CARGO_ARGS TEST_ARGS LEAST COMMAND...
# runs COMMAND... -p CRATE CARGO_ARGS --no-fail-fast -- TEST_ARGS from crates/. It fails when the
# command fails, when a sanitizer reported, and when fewer than LEAST tests passed, or none.
run_unit() {
    local log="$1" label="$2" crate="$3" cargo_args="$4" test_args="$5" least="$6" rc passed
    shift 6
    local -a ca=() ta=()
    read -r -a ca <<<"$cargo_args"
    read -r -a ta <<<"$test_args"
    set +e
    (cd "$repo_root/crates" && "$@" -p "$crate" "${ca[@]}" --no-fail-fast -- "${ta[@]}") 2>&1 | tee "$log"
    rc=${PIPESTATUS[0]}
    set -e
    passed="$(passed_in "$log")"
    if ((rc != 0)); then
        echo "verify.sh: FAIL $label -- exit $rc; log $log" >&2
        return 1
    fi
    if reported_in "$log"; then
        echo "verify.sh: FAIL $label -- a sanitizer reported; log $log" >&2
        return 1
    fi
    if ((passed == 0)); then
        echo "verify.sh: FAIL $label -- no test passed, so the unit measured nothing; log $log" >&2
        return 1
    fi
    if ((passed < least)); then
        echo "verify.sh: FAIL $label -- $passed tests passed, fewer than the $least of its unit in" \
            "$plan_py: tests are gone from its build. A change that means to take them out" \
            "lowers the unit's \`least\` in its own commit; log $log" >&2
        return 1
    fi
    # A target the unit names is held to a test of its own: the unit's count is its targets' sum.
    local i
    local -a held=()
    for ((i = 0; i + 1 < ${#ca[@]}; i++)); do
        if [[ "${ca[i]}" == --test ]]; then
            held+=("${ca[i + 1]}")
        fi
    done
    if ((${#held[@]})) && ! python3 "$plan_py" --held "$log" "${held[@]}"; then
        echo "verify.sh: FAIL $label -- a test target it names passed no test; log $log" >&2
        return 1
    fi
    echo "verify.sh: pass $label -- passed=$passed least=$least"
}

# Every unit of unit_lines under COMMAND..., past a failure: test_lane LANE COMMAND...
test_lane() {
    local lane="$1" fail=0 ran=0 started line id crate cargo_args test_args unit_env harness least
    local -a ue=() unrun=()
    shift
    mkdir -p "$out_home/$lane"
    local -a filters=()
    for line in "${unit_lines[@]}"; do
        IFS='|' read -r id crate cargo_args test_args unit_env harness least <<<"$line"
        if [[ -n "$budget" ]] && ((SECONDS >= budget)); then
            unrun+=("$id.$crate")
            continue
        fi
        # The tests named take the place of the unit's own filters; its harness arguments stay, and the
        # count of the whole unit is not theirs to reach.
        if ((${#picked[@]})); then
            test_args="${picked[*]}"
            least=1
        fi
        read -r -a filters <<<"$test_args"
        test_args="$test_args${harness:+ $harness}"
        # What the unit's build is run with besides its arguments (`Unit.env`), none for most.
        read -r -a ue <<<"$unit_env"
        # An interpreter's unit of a member that links code strict provenance refuses runs under
        # permissive provenance, and one the weak memory emulation fails runs without it
        # (`PERMISSIVE` and `NO_WEAK_MEMORY` in scripts/lib/miri_inventory.py).
        local -a interpreter=()
        local unit_flags="${MIRIFLAGS:-}"
        if [[ " ${ue[*]} " == *" WZ_MIRI_PROVENANCE=permissive "* ]]; then
            unit_flags="${unit_flags/-Zmiri-strict-provenance/-Zmiri-permissive-provenance}"
        fi
        if [[ " ${ue[*]} " == *" WZ_MIRI_WEAK_MEMORY=off "* ]]; then
            unit_flags="$unit_flags -Zmiri-disable-weak-memory-emulation"
        fi
        if [[ "$unit_flags" != "${MIRIFLAGS:-}" ]]; then
            interpreter=("MIRIFLAGS=$unit_flags")
        fi
        started=$SECONDS
        if ! run_unit "$out_home/$lane/$id-$crate.log" "$lane $id $crate" "$crate" "$cargo_args" "$test_args" "$least" \
            env "${ue[@]}" "${interpreter[@]}" "$@"; then
            fail=1
        # Each filter is held to a test that passed under it: one whose tests the build left out,
        # or the interpreter ignores, reads nothing while the unit passes on the others'.
        elif ((${#filters[@]})) && ! python3 "$plan_py" --filtered "$out_home/$lane/$id-$crate.log" "${filters[@]}"; then
            echo "verify.sh: FAIL $lane $id $crate -- a filter it names ran no test; log $out_home/$lane/$id-$crate.log" >&2
            fail=1
        else
            ran=$((ran + 1))
            if [[ -n "$timed" ]]; then
                echo "test-sets timed: $timed $id.$crate $(date -u +%Y-%m-%dT%H:%M:%SZ) $((SECONDS - started))"
            fi
        fi
    done
    echo "verify.sh: $lane -- $ran of ${#unit_lines[@]} unit(s) passed"
    if ((${#unrun[@]})); then
        echo "verify.sh: FAIL $lane -- no verdict: parts not run within WZ_VERIFY_BUDGET_S=${budget}s:" \
            "${unrun[*]}" >&2
        fail=1
    fi
    return "$fail"
}
