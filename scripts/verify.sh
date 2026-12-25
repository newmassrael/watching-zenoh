#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# verify.sh -- the measured verification of the cooperative engine's crates (docs/verification.md):
# line and branch coverage, the thread and address sanitizers and the Miri interpreter, each over
# the tests of the units scripts/lib/verify_plan.py resolves: the crates in the feature sets the
# package builds give them.
#
#   bash scripts/verify.sh coverage                 the units' tests instrumented; the merged export
#   bash scripts/verify.sh tsan tests [UNIT...] [-- TEST...]
#                                                   the units' tests under ThreadSanitizer
#   bash scripts/verify.sh tsan programs            the C programs under ThreadSanitizer
#   bash scripts/verify.sh asan tests [UNIT...] [-- TEST...]
#                                                   the units' tests under AddressSanitizer
#   bash scripts/verify.sh asan programs            the C programs under AddressSanitizer, each then
#                                                   again under UndefinedBehaviorSanitizer
#   bash scripts/verify.sh tsan upstream            zenoh-pico's own tests against the library built
#   bash scripts/verify.sh asan upstream            as the package is, under the sanitizer
#   bash scripts/verify.sh miri [UNIT...] [-- TEST...]
#                                                   the interpreter's units
#   bash scripts/verify.sh units LANE               print the lane's units as they resolve
#
# A UNIT is a unit's id, which names every crate of that id (`library`), or ID/CRATE, which names
# one (`library/wz-capi-pico`); none names every unit of the lane. A TEST after `--` is a test
# filter, as libtest reads it, that takes the place of the unit's own filters, so one test of one
# unit runs alone under the lane's build:
#
#   bash scripts/verify.sh asan tests library/wz-capi-pico -- files::coop_sends_overlap::
#
# A unit whose filters match no test fails, as any unit that runs none does, and so does a unit one of
# whose filters no test passed under, and a whole unit that passes fewer tests than its `least`.
#
# WZ_VERIFY_BUDGET_S, when set, is the seconds since this script started past which it starts no
# further unit of a lane's tests: the units left are named, as `<unit>.<crate>`, the parts of
# `verify_plan.py --parts`, and the lane fails with no verdict for them, so a job's own time limit
# never ends a run that said nothing of what it did not reach.
#
# WZ_MIRI_BORROWS names the aliasing model the interpreter judges references by: `stacked`, its
# default, or `tree`, which reads a reference's reach as Tree Borrows does
# (`-Zmiri-tree-borrows`); another value is a usage error. bx.toml's `[env] pass` names it, so a run
# bx places is given it and its call and kept verdict are keyed by it: one it did not pass ran the
# default model and answered for the other. The run prints the flags it judged under.
#
# Layers Vcov, Vtsan, Vasan and Vmiri of scripts/run-ci.sh run these; Vcov then holds the export to
# deploy/coverage_floor.json (scripts/wz-verify.sh coverage_floor_gate).
#
# Every lane builds with the nightly crates/wz-fuzz/rust-toolchain.toml pins: branch coverage, the
# sanitizers, -Zbuild-std and the interpreter are a nightly's alone, and one pinned nightly serves
# every tool that needs one, moved in a commit of its own. The script installs it, and the
# components a lane needs (llvm-tools, rust-src, miri), where they are missing.
#
# The sanitizer lanes build the standard library with the sanitizer too (-Zbuild-std): without it
# ThreadSanitizer does not see std's own synchronisation and reads every lock as a race, and
# AddressSanitizer does not see what std does with memory wz handed it. AddressSanitizer runs with
# leak detection off, and the interpreter with its leak check off: the tests lend places of arenas
# they leak on purpose, so that a lent place outlives every row; a leak is not a memory-safety
# defect, and these lanes judge memory safety.
#
# Products under $WZ_ARTIFACTS/target/verify/<lane>/ (scripts/lib/artifact-root.sh): each unit's log,
# and for coverage the merged profile, the export and what the gate writes from it. The builds go to
# $WZ_ARTIFACTS/target/verify/<lane>/, one target directory a lane, because each lane's flags
# change every crate's build.
#
# Exit codes: 0 pass; 1 a unit failed, a sanitizer reported, a unit or a test target it names ran no
# test, a unit passed fewer than its `least`, or a part ran no program; 2 usage or a missing tool.

set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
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

usage() {
    sed -n '/^#   bash/,/^#$/{/^#$/d;p;}' "${BASH_SOURCE[0]}" | sed 's/^# //' >&2
    exit 2
}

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

coverage() {
    toolchain llvm-tools
    local tools
    tools="$(rustc "+$channel" --print sysroot)/lib/rustlib/$host/bin"
    if [[ ! -x "$tools/llvm-profdata" || ! -x "$tools/llvm-cov" ]]; then
        echo "verify.sh: no llvm-profdata or llvm-cov in $tools (the llvm-tools component)" >&2
        exit 2
    fi
    read_units coverage provision
    local home="$out_home/coverage" target_dir="$build_home/coverage"
    rm -rf "$home"
    mkdir -p "$home/profiles"
    # Branch regions need the nightly's option; the legacy mangling is what the gate's list of
    # uncovered functions reads back into paths.
    local -x RUSTFLAGS="-Cinstrument-coverage -Zcoverage-options=branch -Csymbol-mangling-version=legacy -Zunstable-options"
    local -x LLVM_PROFILE_FILE
    local line id crate cargo_args test_args unit_env harness least report listed export_to="$home/export.json"
    local -a ca=() ue=() objects=() profiles=() object_args=() built=() left=()
    for line in "${unit_lines[@]}"; do
        IFS='|' read -r id crate cargo_args test_args unit_env harness least <<<"$line"
        test_args="$test_args${harness:+ $harness}"
        read -r -a ca <<<"$cargo_args"
        # What the unit's build is run with besides its arguments (`Unit.env`, the library's limits).
        read -r -a ue <<<"$unit_env"
        report="$home/build-$id-$crate.json"
        # A unit's profiles in a directory of its own, so those of one that failed are left out whole.
        LLVM_PROFILE_FILE="$home/profiles/$id-$crate/%m-%p.profraw"
        # The unit's test executables, from cargo's own report of the build the run below reuses.
        if ! (cd "$repo_root/crates" && env "${ue[@]}" cargo "+$channel" test --locked --no-run \
            --message-format=json-render-diagnostics --target "$host" --target-dir "$target_dir" \
            -p "$crate" "${ca[@]}") >"$report"; then
            echo "verify.sh: FAIL coverage $id $crate -- the build failed" >&2
            left+=("$id/$crate")
            continue
        fi
        if ! listed="$(python3 "$plan_py" --executables "$report")"; then
            left+=("$id/$crate")
            continue
        fi
        if ! run_unit "$home/test-$id-$crate.log" "coverage $id $crate" "$crate" "$cargo_args" "$test_args" "$least" \
            env "${ue[@]}" cargo "+$channel" test --locked --target "$host" --target-dir "$target_dir"; then
            left+=("$id/$crate")
            continue
        fi
        mapfile -t built <<<"$listed"
        objects+=("${built[@]}")
        shopt -s nullglob
        profiles+=("$home/profiles/$id-$crate"/*.profraw)
        shopt -u nullglob
    done
    # What the units that passed reach is a measurement all the same: it is exported under another
    # name, which the lane's floor is never judged by, and its rows are printed to fill the table by.
    if ((${#left[@]})); then
        echo "verify.sh: FAIL coverage -- ${#left[@]} of ${#unit_lines[@]} unit(s) did not pass:" "${left[@]}" >&2
        if ((${#objects[@]} == 0)); then
            echo "verify.sh: coverage -- no unit passed, so no export is written" >&2
            return 1
        fi
        export_to="$home/export-passed.json"
    fi
    if ((${#profiles[@]} == 0)); then
        echo "verify.sh: FAIL coverage -- the tests wrote no profile" >&2
        return 1
    fi
    "$tools/llvm-profdata" merge -sparse "${profiles[@]}" -o "$home/merged.profdata"
    mapfile -t objects < <(printf '%s\n' "${objects[@]}" | sort -u)
    object_args=("${objects[0]}")
    for line in "${objects[@]:1}"; do
        object_args+=(-object "$line")
    done
    # The sources of other trees (the registry, the toolchain, the vendored SCE, generated code
    # under a target directory) are left out here; the gate keeps each measured crate's own.
    "$tools/llvm-cov" export -format=text -skip-expansions -instr-profile="$home/merged.profdata" \
        -ignore-filename-regex='(/\.cargo/|/\.rustup/|^/rustc/|/vendor/|/target/)' \
        "${object_args[@]}" >"$export_to"
    echo "verify.sh: coverage -- $((${#unit_lines[@]} - ${#left[@]})) unit(s) of ${#unit_lines[@]}," \
        "${#objects[@]} test executable(s), ${#profiles[@]} profile(s); export $export_to"
    if ((${#left[@]})); then
        (cd "$repo_root" && plain bash scripts/wz-verify.sh coverage_floor_gate --fill "$export_to") \
            | tee "$home/rows-passed.txt" || true
        return 1
    fi
}

# The C programs of verify_plan.py --programs, each built against the library made with the
# sanitizer and run (scripts/pico-c-program.sh under WZ_PICO_SANITIZER): the package's build, the
# cooperative engine with the profile's capabilities, limits and policies. Under AddressSanitizer each program is run
# again under the C compiler's UndefinedBehaviorSanitizer, which instruments the program alone and
# links the library built without a sanitizer, so that run sees none of the lane's flags.
programs() {
    local lane="$1" sanitizer="$2" features listing line program what log rc fail=0 ran=0 pass build_env
    local -a program_lines=() passes=("$sanitizer") lib_env=()
    if [[ "$sanitizer" == address ]]; then
        passes+=(undefined)
    fi
    bash "$repo_root/scripts/provision-kconfiglib.sh"
    if ! features="$(cd "$repo_root" && plain python3 "$plan_py" --library-features)"; then
        echo "verify.sh: the C library's capabilities did not resolve" >&2
        return 1
    fi
    # The limits and policies of the profile's whole build, which the library is built in as the
    # all-doors library is (scripts/pico-c-program.sh reads them from its environment).
    if ! build_env="$(cd "$repo_root" && plain python3 "$plan_py" --library-env)"; then
        echo "verify.sh: the C library's limits and policies did not resolve" >&2
        return 1
    fi
    [[ -z "$build_env" ]] || mapfile -t lib_env <<<"$build_env"
    listing="$(python3 "$plan_py" --programs)"
    mapfile -t program_lines <<<"$listing"
    if ((${#program_lines[@]} == 0)) || [[ -z "${program_lines[0]}" ]]; then
        echo "verify.sh: FAIL $lane -- verify_plan.py names no C program, so the part would measure none" >&2
        return 1
    fi
    mkdir -p "$out_home/$lane"
    for pass in "${passes[@]}"; do
        for line in "${program_lines[@]}"; do
            IFS='|' read -r program what <<<"$line"
            log="$out_home/$lane/program-$(basename "${program%.c}")-$pass.log"
            set +e
            if [[ "$pass" == "$sanitizer" ]]; then
                (cd "$repo_root" && env "${lib_env[@]}" WZ_PICO_ENGINE=coop WZ_PICO_SANITIZER="$pass" \
                    ZEXT_EXAMPLE_GROUP_IFACE=lo \
                    bash scripts/pico-c-program.sh "$program" "$what" "$features") 2>&1 | tee "$log"
            else
                (cd "$repo_root" && plain env "${lib_env[@]}" WZ_PICO_ENGINE=coop WZ_PICO_SANITIZER="$pass" \
                    ZEXT_EXAMPLE_GROUP_IFACE=lo UBSAN_OPTIONS="halt_on_error=1:print_stacktrace=1" \
                    bash scripts/pico-c-program.sh "$program" "$what" "$features") 2>&1 | tee "$log"
            fi
            rc=${PIPESTATUS[0]}
            set -e
            if ((rc != 0)); then
                echo "verify.sh: FAIL $lane $pass $program -- exit $rc; log $log" >&2
                fail=1
            elif reported_in "$log"; then
                echo "verify.sh: FAIL $lane $pass $program -- a sanitizer reported; log $log" >&2
                fail=1
            else
                ran=$((ran + 1))
            fi
        done
    done
    echo "verify.sh: $lane -- $ran of $((${#program_lines[@]} * ${#passes[@]})) C program run(s) passed"
    return "$fail"
}

# zenoh-pico's own tests (verify_plan.py --upstream) against the C library built as the package is,
# its profile's whole build, under the sanitizer (scripts/lib/pico_upstream_programs.py
# --sanitizer): the library and every program built against it instrumented, zenoh-pico's own peers
# not. The runner builds the library with the pinned nightly itself, so it runs without the lane's
# flags. Its exit is the verdict: 0 only when every scenario passed or is one the host is declared
# not to carry, and at least one passed, so a run that played nothing fails; a report in its log fails
# the part besides.
upstream() {
    local lane="$1" sanitizer="$2" listing log rc
    local -a args=()
    if ! listing="$(cd "$repo_root" && plain python3 "$plan_py" --upstream)"; then
        echo "verify.sh: the arguments of zenoh-pico's tests did not resolve (scripts/lib/verify_plan.py)" >&2
        return 1
    fi
    mapfile -t args <<<"$listing"
    mkdir -p "$out_home/$lane"
    log="$out_home/$lane/upstream.log"
    set +e
    (cd "$repo_root" && plain python3 scripts/lib/pico_upstream_programs.py "${args[@]}" \
        --sanitizer "$sanitizer") 2>&1 | tee "$log"
    rc=${PIPESTATUS[0]}
    set -e
    if ((rc != 0)); then
        echo "verify.sh: FAIL $lane upstream -- exit $rc; log $log" >&2
        return 1
    fi
    if reported_in "$log"; then
        echo "verify.sh: FAIL $lane upstream -- a sanitizer reported; log $log" >&2
        return 1
    fi
    echo "verify.sh: $lane -- zenoh-pico's tests passed against the library under $sanitizer; log $log"
}

# The symbolizer the sanitizer's runtime names a report's functions with. Without one the report is
# addresses alone, which nothing reads once the run's binaries are gone, so the lane refuses to run.
symbolizer() {
    type -P llvm-symbolizer ||
        { echo "verify.sh: no llvm-symbolizer on PATH (a sanitizer's report would name no function)" >&2; exit 2; }
}

sanitized() {
    local lane="$1" part="$2" sanitizer symbolizer
    shift 2
    case "$lane" in
        tsan) sanitizer=thread ;;
        *) sanitizer=address ;;
    esac
    case "$part" in
        tests) select_args "$@" ;;
        # The C programs are one run of each, zenoh-pico's tests one run of the sets the plan names;
        # nothing of them is named.
        programs | upstream) (($# == 0)) || usage ;;
        *) usage ;;
    esac
    symbolizer="$(symbolizer)"
    toolchain rust-src
    # The units are resolved before the sanitizer's flags are set: they are the build's, not the
    # resolution's.
    if [[ "$part" == tests ]]; then
        read_units "$lane" provision "${named[@]}"
    fi
    local -x RUSTFLAGS="-Zsanitizer=$sanitizer -Cforce-frame-pointers=yes"
    local -x TSAN_OPTIONS="halt_on_error=1:second_deadlock_stack=1:external_symbolizer_path=$symbolizer"
    local -x ASAN_OPTIONS="detect_leaks=0:halt_on_error=1:detect_stack_use_after_return=1:external_symbolizer_path=$symbolizer"
    if [[ "$part" == programs ]]; then
        programs "$lane" "$sanitizer"
        return
    fi
    if [[ "$part" == upstream ]]; then
        upstream "$lane" "$sanitizer"
        return
    fi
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

case "${1:-}" in
    coverage) coverage ;;
    tsan | asan)
        (($# >= 2)) || usage
        sanitized "$@"
        ;;
    miri)
        shift
        interpret "$@"
        ;;
    units)
        (($# == 2)) || usage
        bash "$repo_root/scripts/provision-kconfiglib.sh"
        cd "$repo_root" && plain python3 "$plan_py" --units "$2"
        ;;
    *) usage ;;
esac
