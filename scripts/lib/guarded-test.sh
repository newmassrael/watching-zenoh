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
# `run-ci.sh` (`_RUNCI_TEST_LAYER`, in the environment of a script the layer runs too)
# the names are left in `_RUNCI_TEST_SETS` for the layer's record, which `run_layer`
# holds them to when the layer ends; outside one the leg is judged alone. `_RUNCI_GUARDED_RAN` is the number of tests the last
# leg ran as listed, for a lane that reports its evidence, and `_RUNCI_GUARDED_LISTED` the
# number its listing selected: a red leg ran none either way, and only the second tells a
# filter that selected nothing from a test that failed.
#
# A lane run for one change may be handed the tests that change moves (`runci_plan.py --layer L
# --tests ...`, the lines of `lane_digest.py --tests`), in `WZ_<LAYER>_PART_TESTS` of the layer the
# leg runs in. The leg then runs, of what its listing selects, the tests of its package and of a
# target a line names whose path the line's prefix starts, by name and `--exact` in its own form
# (`test_legs.py --narrow`), and is judged on those; one that lists none of them is a SKIP, and
# one whose package is not one word of its command runs whole. A narrowed leg's names are no part
# of the layer's record: the run stands for the tests it ran, not for the leg.
#
# The run's output is STREAMED to stderr (so a lane killed by the job's
# `timeout-minutes` still leaves its diagnostics in the log) and the verdict reads
# the captured copy. The stream is tee's stdout moved onto the shell's fd 2, not a
# path: Git Bash on a Windows runner opens `/dev/stderr` through /proc/self/fd/2,
# which names nothing when fd 2 is the runner's own handle, and tee then fails the
# leg with "No such file or directory".
#
# Both commands run with cargo's colour off, as `run-ci.sh` runs every lane: the
# verdict reads cargo's `Running <target>` lines, which an ANSI escape hides, and
# a hosted step that sources this file directly runs under the workflow's
# CARGO_TERM_COLOR=always. Night run 48197397628's macOS leg read "lists no test"
# beside 2337 passed tests for that reason.
#
# The interpreter that runs `test_legs.py` is the first of `python3` and `python` that runs
# it: a runner's setup may give only one of the two names, and on Windows a name can resolve to a
# stub that runs no Python at all, so a name is taken when it runs the script, not when it is
# found. Neither one running it fails the leg with that reason. Every call of the script spells
# the interpreter `python3` or `python` and names the script in no other place, a message
# included: the lane planner (`scripts/lib/lane_digest.py`, `call_modes`) reads which modes of
# the script a lane runs from those calls alone, and a script named after a computed program word
# is read for all its modes, its selftest's cargo commands among them, which keys every lane to
# every package. Where only `python` runs it, a function `python3` stands in for one leg's call.
# It is sourced by the steps of every hosted runner, so its floor is bash 3.2
# (`scripts/lib/bash-floor.sh`).

# shellcheck source=scripts/lib/bash-floor.sh
source "$(dirname "${BASH_SOURCE[0]}")/bash-floor.sh" 3 2 || return 1

_wz_gt_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
_wz_gt_python=""
_RUNCI_GUARDED_RAN=0
_RUNCI_GUARDED_LISTED=0

_runci_guarded_python() {
    [[ -z "$_wz_gt_python" ]] || return 0
    if python3 -I "$_wz_gt_root/scripts/lib/test_legs.py" --argv-list -- true >/dev/null 2>&1; then
        _wz_gt_python=python3
    elif python -I "$_wz_gt_root/scripts/lib/test_legs.py" --argv-list -- true >/dev/null 2>&1; then
        _wz_gt_python=python
    else
        return 1
    fi
}

# Every test a leg runs through cargo runs in the isolated network of
# scripts/lib/netns-topology.sh (`lo` alone, no route off it): cargo runs each test binary through
# that script as its runner, so a test that opens a group or reaches past the loopback without
# entering a network by its door fails at the call, whatever host the leg runs on. A test that
# enters one leaves the base stack for a fresh stack of that network. Each test binary also ends
# with every process it started (scripts/lib/leg_tree.py), one that aborted too, whose own guards
# never ran. Linux has the stacks and hands the orphans over; on another system the leg runs as
# it is. Prints the `NAME=VALUE` cargo reads the runner from, or nothing.
_runci_isolated_runner() {
    local host
    [[ "$(uname -s)" == Linux ]] || return 0
    host="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')"
    [[ -n "$host" ]] || return 0
    host="$(printf '%s' "$host" | tr 'abcdefghijklmnopqrstuvwxyz.-' 'ABCDEFGHIJKLMNOPQRSTUVWXYZ__')"
    printf 'CARGO_TARGET_%s_RUNNER=%s bash %s/scripts/lib/netns-topology.sh --fixture-exec isolated --' \
        "$host" "python3 $_wz_gt_root/scripts/lib/leg_tree.py --" "$_wz_gt_root"
}

_runci_guarded_test() {
    local rc=0
    _RUNCI_GUARDED_RAN=0
    _RUNCI_GUARDED_LISTED=0
    if ! _runci_guarded_python; then
        echo "  $1 FAIL: neither python3 nor python on PATH runs the leg's judge"
        return 1
    fi
    if [[ "$_wz_gt_python" == python ]]; then
        python3() { command python "$@"; }
    fi
    _runci_guarded_leg "$@" || rc=$?
    [[ "$_wz_gt_python" != python ]] || unset -f python3
    return "$rc"
}

_runci_guarded_leg() {
    local label="$1"
    shift
    local work word rc=0 layer="${_RUNCI_TEST_LAYER:-}" sets="${_RUNCI_TEST_SETS:-}"
    local -a list_argv=() run_argv=()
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
        echo "  ${label} FAIL: '$*' gives no command to list and run"
        rm -rf "$work"
        return 1
    fi
    local runner
    runner="$(_runci_isolated_runner)"
    if [[ -n "$runner" ]]; then
        list_argv=(env "$runner" "${list_argv[@]}")
        run_argv=(env "$runner" "${run_argv[@]}")
    fi
    if ! (cd "$_wz_gt_root/crates" && CARGO_TERM_COLOR=never "${list_argv[@]}") \
        >"$work/list" 2>&1; then
        cat "$work/list" >&2
        echo "  ${label} FAIL: '$*' could not list its tests"
        rm -rf "$work"
        return 1
    fi
    local listing="$work/list" tests_key tests="" nrc=0
    local -a narrowed=()
    if [[ "$layer" != none ]]; then
        tests_key="WZ_$(printf '%s' "$layer" | tr 'abcdefghijklmnopqrstuvwxyz' 'ABCDEFGHIJKLMNOPQRSTUVWXYZ')_PART_TESTS"
        tests="${!tests_key:-}"
    fi
    if [[ -n "$tests" ]]; then
        printf '%s\n' "$tests" >"$work/tests"
        python3 -I "$_wz_gt_root/scripts/lib/test_legs.py" --narrow --list "$work/list" \
            --tests "$work/tests" --out "$work/list.narrowed" --argv-out "$work/argv.narrowed" \
            -- "$@" || nrc=$?
        if (( nrc == 0 )); then
            if [[ ! -s "$work/argv.narrowed" ]]; then
                echo "  ${label} SKIP (narrowed: the change moves no test this leg lists)"
                rm -rf "$work"
                return 0
            fi
            run_argv=()
            while IFS= read -r -d '' word; do run_argv+=("$word"); done <"$work/argv.narrowed"
            [[ -z "$runner" ]] || run_argv=(env "$runner" "${run_argv[@]}")
            listing="$work/list.narrowed"
            narrowed=(--narrowed)
        elif (( nrc != 3 )); then
            echo "  ${label} FAIL: the narrowing in ${tests_key} does not read"
            rm -rf "$work"
            return 1
        fi
    fi
    (cd "$_wz_gt_root/crates" && CARGO_TERM_COLOR=never "${run_argv[@]}") 2>&1 |
        tee "$work/run" >&2 || rc=$?
    python3 -I "$_wz_gt_root/scripts/lib/test_legs.py" --verdict --list "$listing" \
        --run "$work/run" --rc "$rc" --label "$label" --layer "$layer" --sets "$sets" \
        --ran "$work/ran" --listed "$work/listed" ${narrowed[@]+"${narrowed[@]}"} -- "$@" || rc=1
    [[ -f "$work/ran" ]] && read -r _RUNCI_GUARDED_RAN <"$work/ran"
    [[ -f "$work/listed" ]] && read -r _RUNCI_GUARDED_LISTED <"$work/listed"
    rm -rf "$work"
    return "$rc"
}
