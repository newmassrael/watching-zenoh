#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# verify-units.sh -- how a lane of the measured verification builds and judges its test units
# (docs/verification.md): sourced by scripts/verify.sh, whose header says what each lane is, and by
# scripts/verify-tests.sh, which runs the units alone. A unit of the interpreter or of a sanitizer is
# keyed by what its program names, and the coverage gate and the C programs name most of the tree.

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
build_home="$(realpath -m "$WZ_ARTIFACTS/target/verify")"
plan_py="$repo_root/scripts/lib/verify_plan.py"
channel=""
host=""
unit_lines=()
# The units a run names and the tests it names after `--` (`select_args`).
named=()
picked=()

# The pinned nightly and the host it builds for, with the components named added where missing.
toolchain() {
    command -v cargo >/dev/null || { echo "verify.sh: no cargo on PATH" >&2; exit 2; }
    command -v rustup >/dev/null || { echo "verify.sh: no rustup on PATH (the lanes need its pinned nightly)" >&2; exit 2; }
    channel="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$repo_root/crates/wz-fuzz/rust-toolchain.toml")"
    [[ -n "$channel" ]] || { echo "verify.sh: crates/wz-fuzz/rust-toolchain.toml names no channel" >&2; exit 2; }
    rustup toolchain install "$channel" --profile minimal >/dev/null
    if (($#)); then
        rustup component add --toolchain "$channel" "$@" >/dev/null
    fi
    host="$(rustc "+$channel" -vV | sed -n 's/^host: //p')"
    [[ -n "$host" ]] || { echo "verify.sh: rustc +$channel names no host target" >&2; exit 2; }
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
        echo "verify.sh: the units of $lane did not resolve (scripts/lib/verify_plan.py)" >&2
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
            "scripts/lib/verify_plan.py: tests are gone from its build. A change that means to take them out" \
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
    local lane="$1" fail=0 ran=0 line id crate cargo_args test_args unit_env harness least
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

# The symbolizer the sanitizer's runtime names a report's functions with. Without one the report is
# addresses alone, which nothing reads once the run's binaries are gone, so the lane refuses to run.
symbolizer() {
    type -P llvm-symbolizer ||
        { echo "verify.sh: no llvm-symbolizer on PATH (a sanitizer's report would name no function)" >&2; exit 2; }
}

# The flags of a sanitizer and its runtime's options, for every build and run after it:
#   sanitizer_env LANE SYMBOLIZER
# The units are resolved before it: they are the workspace's build's, not the sanitizer's.
sanitizer_env() {
    local sanitizer=address
    [[ "$1" != tsan ]] || sanitizer=thread
    export RUSTFLAGS="-Zsanitizer=$sanitizer -Cforce-frame-pointers=yes"
    export TSAN_OPTIONS="halt_on_error=1:second_deadlock_stack=1:external_symbolizer_path=$2"
    export ASAN_OPTIONS="detect_leaks=0:halt_on_error=1:detect_stack_use_after_return=1:external_symbolizer_path=$2"
}

# The units of LANE, tsan or asan, that the arguments name: sanitized_tests LANE [UNIT...] [-- TEST...]
sanitized_tests() {
    local lane="$1" symbolizer
    shift
    select_args "$@"
    symbolizer="$(symbolizer)"
    toolchain rust-src
    read_units "$lane" provision "${named[@]}"
    sanitizer_env "$lane" "$symbolizer"
    test_lane "$lane" cargo "+$channel" test -Zbuild-std --target "$host" --target-dir "$build_home/$lane"
}

interpret() {
    toolchain miri rust-src
    select_args "$@"
    read_units miri none "${named[@]}"
    # Strict provenance: a pointer made from an integer has none, and a read through it is refused,
    # so a place is reached only from a pointer that carries the provenance of what it points into;
    # a unit `test_lane` reads as permissive runs without it.
    local -x MIRIFLAGS="-Zmiri-ignore-leaks -Zmiri-strict-provenance"
    case "${WZ_MIRI_BORROWS:-stacked}" in
        stacked) ;;
        tree) MIRIFLAGS+=" -Zmiri-tree-borrows" ;;
        *)
            echo "verify.sh: WZ_MIRI_BORROWS is stacked or tree, not '${WZ_MIRI_BORROWS}'" >&2
            exit 2
            ;;
    esac
    echo "verify.sh: miri -- MIRIFLAGS=$MIRIFLAGS"
    # The interpreter's standard library, built once into a directory of this lane's own and handed
    # to every unit. Left to each `cargo miri test`, each unit checks the shared default one, and
    # a build of it by another run on the machine refuses this one ("a concurrent sysroot build
    # with different settings").
    local sysroot
    if ! sysroot="$(cd "$repo_root/crates" && MIRI_SYSROOT="$build_home/miri-sysroot" \
        cargo "+$channel" miri setup --print-sysroot)" || [[ -z "$sysroot" ]]; then
        echo "verify.sh: the interpreter's standard library did not build" >&2
        return 1
    fi
    local -x MIRI_SYSROOT="$sysroot"
    test_lane miri cargo "+$channel" miri test --locked --target-dir "$build_home/miri"
}
