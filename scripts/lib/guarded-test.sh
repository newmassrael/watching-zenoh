#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- `_runci_guarded_test`: a test command judged by
# the names its harness lists, for every script that runs a test leg (`run-ci.sh`,
# `kit-lane.sh`, `zephyr-passive-witness.sh` and the hosted workflows).
#
#   source scripts/lib/guarded-test.sh
#   _runci_guarded_test <label> <command> <args...>
#
# `cargo test <filter>` EXITS 0 WHEN THE FILTER MATCHES ZERO TESTS, and a
# `--test <bin>` whose cases all cfg out prints `0 passed` and exits 0 too. A bare
# invocation therefore reports success BY SILENCE the moment a cfg gate, a rename
# or a feature-set edit elides its subject.
#
# The command (a `cargo test`, or a test binary run by itself, behind any wrapper
# such as `env`, `sudo` or `valgrind`) runs in `crates/` twice: once listing its
# tests and once running them, both as `scripts/lib/test_legs.py --argv-list` and `--argv-run` write them.
# The names the run printed must be the names the listing gave, none failed, at
# least one listed and one passed (`test_legs.py --verdict`). Inside a layer of
# `run-ci.sh` (`_RUNCI_TEST_LAYER`) the names are left in `_RUNCI_TEST_SETS` for
# the layer's record, which `run_layer` holds them to when the layer ends; outside
# one the leg is judged alone. `_RUNCI_GUARDED_RAN` is the number of tests the last
# leg ran as listed, for a lane that reports its evidence.
#
# The run's output is STREAMED (`tee /dev/stderr`, so a lane killed by the job's
# `timeout-minutes` still leaves its diagnostics in the log) and the verdict reads
# the captured copy.
#
# The interpreter that runs `test_legs.py` is the first of `python3` and `python` that compiles
# it: a runner's setup may give only one of the two names, and on Windows a name can resolve to a
# stub that runs no Python at all, so a name is taken when it reads the script, not when it is
# found. Neither one reading it fails the leg with that reason. Sourcing this file returns non-zero
# under a shell older than the one it is written to (`scripts/lib/bash-floor.sh`).

# shellcheck source=scripts/lib/bash-floor.sh
source "$(dirname "${BASH_SOURCE[0]}")/bash-floor.sh" || return 1

_wz_gt_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
_wz_gt_python=""
_RUNCI_GUARDED_RAN=0

_runci_guarded_python() {
    local name legs="$_wz_gt_root/scripts/lib/test_legs.py"
    [[ -z "$_wz_gt_python" ]] || return 0
    for name in python3 python; do
        if "$name" -I -c 'import sys; compile(open(sys.argv[1], encoding="utf-8").read(), sys.argv[1], "exec")' \
            "$legs" >/dev/null 2>&1; then
            _wz_gt_python="$name"
            return 0
        fi
    done
    return 1
}

_runci_guarded_test() {
    local label="$1"
    shift
    local work word rc=0 layer="${_RUNCI_TEST_LAYER:-}" sets="${_RUNCI_TEST_SETS:-}"
    local -a list_argv=() run_argv=()
    _RUNCI_GUARDED_RAN=0
    if ! _runci_guarded_python; then
        echo "  ${label} FAIL: neither python3 nor python on PATH compiles scripts/lib/test_legs.py"
        return 1
    fi
    work="$(mktemp -d)" || {
        echo "  ${label} FAIL: no temporary directory for the leg's listing"
        return 1
    }
    if [[ -z "$layer" || -z "$sets" ]]; then
        layer=none
        sets="$work/sets"
    fi
    while IFS= read -r -d '' word; do list_argv+=("$word"); done \
        < <("$_wz_gt_python" -I "$_wz_gt_root/scripts/lib/test_legs.py" --argv-list -- "$@")
    while IFS= read -r -d '' word; do run_argv+=("$word"); done \
        < <("$_wz_gt_python" -I "$_wz_gt_root/scripts/lib/test_legs.py" --argv-run -- "$@")
    if (( ${#list_argv[@]} == 0 || ${#run_argv[@]} == 0 )); then
        echo "  ${label} FAIL: '$*' gives no command to list and run (test_legs.py --argv-list)"
        rm -rf "$work"
        return 1
    fi
    if ! (cd "$_wz_gt_root/crates" && "${list_argv[@]}") >"$work/list" 2>&1; then
        cat "$work/list" >&2
        echo "  ${label} FAIL: '$*' could not list its tests"
        rm -rf "$work"
        return 1
    fi
    (cd "$_wz_gt_root/crates" && "${run_argv[@]}") 2>&1 | tee /dev/stderr >"$work/run" || rc=$?
    "$_wz_gt_python" -I "$_wz_gt_root/scripts/lib/test_legs.py" --verdict --list "$work/list" \
        --run "$work/run" --rc "$rc" --label "$label" --layer "$layer" --sets "$sets" \
        --ran "$work/ran" -- "$@" || rc=1
    [[ -f "$work/ran" ]] && read -r _RUNCI_GUARDED_RAN <"$work/ran"
    rm -rf "$work"
    return "$rc"
}
