#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# verify-coverage.sh -- the coverage lane of the measured verification (docs/verification.md), over
# the units scripts/lib/verify_plan.py resolves for it: their tests instrumented, and the merged
# export. scripts/verify.sh's header says where the products go and what an exit code means:
#
#   bash scripts/verify-coverage.sh
#
# It is a program of its own because a lane is keyed by all its program names, and the coverage
# gate it fills rows by reads the whole tree: the sanitizers' lanes, which run no gate, would move
# with every file.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
plan_py="$here/lib/verify_plan.py"
# shellcheck source=scripts/lib/verify-units.sh
source "$here/lib/verify-units.sh"

(($# == 0)) || { echo "usage: bash scripts/verify-coverage.sh" >&2; exit 2; }

coverage() {
    toolchain llvm-tools
    local tools
    tools="$(rustc "+$channel" --print sysroot)/lib/rustlib/$host/bin"
    if [[ ! -x "$tools/llvm-profdata" || ! -x "$tools/llvm-cov" ]]; then
        echo "verify-coverage.sh: no llvm-profdata or llvm-cov in $tools (the llvm-tools component)" >&2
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
            echo "verify-coverage.sh: FAIL coverage $id $crate -- the build failed" >&2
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
        echo "verify-coverage.sh: FAIL coverage -- ${#left[@]} of ${#unit_lines[@]} unit(s) did not pass:" "${left[@]}" >&2
        if ((${#objects[@]} == 0)); then
            echo "verify-coverage.sh: coverage -- no unit passed, so no export is written" >&2
            return 1
        fi
        export_to="$home/export-passed.json"
    fi
    if ((${#profiles[@]} == 0)); then
        echo "verify-coverage.sh: FAIL coverage -- the tests wrote no profile" >&2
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
    echo "verify-coverage.sh: coverage -- $((${#unit_lines[@]} - ${#left[@]})) unit(s) of ${#unit_lines[@]}," \
        "${#objects[@]} test executable(s), ${#profiles[@]} profile(s); export $export_to"
    if ((${#left[@]})); then
        (cd "$repo_root" && plain bash scripts/wz-verify.sh coverage_floor_gate --fill "$export_to") \
            | tee "$home/rows-passed.txt" || true
        return 1
    fi
}

coverage
