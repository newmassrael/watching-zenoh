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
# the captured copy. `WZ_PYTHON` names the interpreter the calls of `python3` run
# (`python` where a hosted runner's setup provides no `python3`). No `mapfile`: a macOS runner's bash may
# be 3.2.

_wz_gt_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
_RUNCI_GUARDED_RAN=0

_runci_guarded_test() {
    local rc=0
    if [[ -n "${WZ_PYTHON:-}" ]]; then
        # The calls of the leg spell `python3`, the word a reader of this file takes for the
        # interpreter; the shim lives for this call only.
        python3() { command "$WZ_PYTHON" "$@"; }
    fi
    _runci_guarded_leg "$@" || rc=$?
    [[ -z "${WZ_PYTHON:-}" ]] || unset -f python3
    return "$rc"
}

_runci_guarded_leg() {
    local label="$1"
    shift
    local work word rc=0 layer="${_RUNCI_TEST_LAYER:-}" sets="${_RUNCI_TEST_SETS:-}"
    local -a list_argv=() run_argv=()
    _RUNCI_GUARDED_RAN=0
    work="$(mktemp -d)" || {
        echo "  ${label} FAIL: no temporary directory for the leg's listing"
        return 1
    }
    if [[ -z "$layer" || -z "$sets" ]]; then
        layer=none
        sets="$work/sets"
    fi
    while IFS= read -r -d '' word; do list_argv+=("$word"); done \
        < <(python3 -I "$_wz_gt_root/scripts/lib/test_legs.py" --argv-list -- "$@")
    while IFS= read -r -d '' word; do run_argv+=("$word"); done \
        < <(python3 -I "$_wz_gt_root/scripts/lib/test_legs.py" --argv-run -- "$@")
    if (( ${#list_argv[@]} == 0 || ${#run_argv[@]} == 0 )); then
        echo "  ${label} FAIL: `$*` gives no command to list and run (test_legs.py --argv-list)"
        rm -rf "$work"
        return 1
    fi
    if ! (cd "$_wz_gt_root/crates" && "${list_argv[@]}") >"$work/list" 2>&1; then
        cat "$work/list" >&2
        echo "  ${label} FAIL: `$*` could not list its tests"
        rm -rf "$work"
        return 1
    fi
    (cd "$_wz_gt_root/crates" && "${run_argv[@]}") 2>&1 | tee /dev/stderr >"$work/run" || rc=$?
    python3 -I "$_wz_gt_root/scripts/lib/test_legs.py" --verdict --list "$work/list" \
        --run "$work/run" --rc "$rc" --label "$label" --layer "$layer" --sets "$sets" \
        --ran "$work/ran" -- "$@" || rc=1
    [[ -f "$work/ran" ]] && read -r _RUNCI_GUARDED_RAN <"$work/ran"
    rm -rf "$work"
    return "$rc"
}
