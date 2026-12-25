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

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
plan_py="$here/lib/verify_plan.py"
# shellcheck source=scripts/lib/verify-units.sh
source "$here/lib/verify-units.sh"

usage() {
    sed -n '/^#   bash/,/^#$/{/^#$/d;p;}' "${BASH_SOURCE[0]}" | sed 's/^# //' >&2
    exit 2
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

case "${1:-}" in
    coverage) coverage ;;
    tsan | asan)
        (($# >= 2)) || usage
        sanitized "$@"
        ;;
    miri)
        shift
        bash "$here/verify-miri.sh" "$@"
        ;;
    units)
        (($# == 2)) || usage
        bash "$repo_root/scripts/provision-kconfiglib.sh"
        cd "$repo_root" && plain python3 "$plan_py" --units "$2"
        ;;
    *) usage ;;
esac
