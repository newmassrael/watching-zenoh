#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# fuzz.sh -- build, replay and run the fuzz targets of `crates/wz-fuzz`: the
# C ABI doors of `wz-capi-dissect`, `wz-capi-replay` and `wz-capi-c` (the
# config verdict and the end-to-end sender) a consumer hands outside bytes to,
# the pico C ABI's own doors (`zext_*`) in the build of its package,
# and the network ingress, the bytes a peer sends into a session (the
# transport decoders and record walks, the reassembly, and a session of each
# profile behind them; `crates/wz-fuzz/README.md`).
#
#   bash scripts/fuzz.sh build [TARGET...]         build every target, or those named (ASan)
#   bash scripts/fuzz.sh lint                      every package through clippy, warnings denied
#   bash scripts/fuzz.sh regress [TARGET...]       every seed and every committed
#                                                  reproducer through each target, once
#   bash scripts/fuzz.sh run TARGET SECONDS [JOBS] fuzz one target for SECONDS
#   bash scripts/fuzz.sh sweep SECONDS [JOBS]      fuzz every target in turn, past a failure
#   bash scripts/fuzz.sh logs TARGET [LINES]       the end of each worker log of TARGET's last run
#   bash scripts/fuzz.sh targets                   print the targets
#
# `lint` is what Layer Fzl of scripts/run-ci.sh runs: every package of the fuzz
# workspace, each with all its targets and in the features its build takes,
# through clippy with every warning denied, on the product workspace's pinned
# toolchain and without the instrumentation. It compiles what `build` compiles,
# so a capability the host profile gains that no row of the pico package
# forwards, or a door that moves out from under a target, is red on the
# landing that makes it rather than on the night's build.
#
# `regress` is what Layer Fz of scripts/run-ci.sh runs: it passes when every
# input ran and none failed, and it counts what ran, so a target that read no
# input is a failure and not a pass. `run` keeps its corpus between runs under
# $WZ_FUZZ_HOME (default target/fuzz) and writes a crash to
# $WZ_FUZZ_HOME/artifacts/TARGET/; a crash is made a regression by copying the
# file into crates/wz-fuzz/regressions/TARGET/ in the commit that fixes it.
#
# With JOBS above 1 libFuzzer writes each worker's output to fuzz-N.log in its
# working directory and copies it out only when the worker exits, so a run that
# is cancelled first shows nothing of what its workers did. `run` therefore
# starts the fuzzer in $WZ_FUZZ_HOME/logs/TARGET/, prints each worker's
# milestone lines (the `INFO:` counts, `pulse`, `INITED`, `DONE`, the slowest
# unit, an error) as they are written, each with the seconds since the run
# began, and `logs` prints the end of every worker log afterwards. The seconds
# at a worker's `INITED` line are how long it took to replay its corpus,
# which `-max_total_time` does not bound: libFuzzer checks that time only in
# the mutation loop that follows (FuzzerLoop.cpp, `Fuzzer::Loop`).
#
# The targets are built by the nightly `crates/wz-fuzz/rust-toolchain.toml`
# pins (rustup installs it on first use), with the instrumentation flags
# cargo-fuzz passes, so no machine needs cargo-fuzz itself; a person who has it
# may still run `cargo fuzz run <target>` inside crates/wz-fuzz.
#
# Exit codes: 0 pass; 1 a target failed or ran nothing, or a package has a lint
# finding; 2 usage or a missing tool.

set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
fuzz_dir="$repo_root/crates/wz-fuzz"
# Products of this checkout, under the artifact root (scripts/lib/artifact-root.sh).
# shellcheck source=scripts/lib/artifact-root.sh
source "$repo_root/scripts/lib/artifact-root.sh"
wz_artifact_root_init "$repo_root" || exit 2
# Absolute, because `run` starts the fuzzer in a directory of its own.
fuzz_home="$(realpath -m "${WZ_FUZZ_HOME:-$WZ_ARTIFACTS/target/fuzz}")"
build_dir="$fuzz_home/build"
seeds_py="$repo_root/scripts/lib/fuzz_seeds.py"
triple="x86_64-unknown-linux-gnu"
# A capture seed is at most 64 KiB plus the eight bytes of arguments in front;
# the fuzzer may grow an input to this.
max_len=$((64 * 1024 + 64))

# The seconds one input may take, where a target's is not the default (10 when
# fuzzing, 60 when replaying). `selector_term` holds a property and not only a
# contract: it renders the field document once per distinct sentence of the
# capture, which on a capture at the size limit is hundreds of documents, and
# an input that takes long is a slow input of that property and not a hang.
declare -A input_seconds=([selector_term]=600)

usage() {
    sed -n '/^#   bash/p' "${BASH_SOURCE[0]}" | sed 's/^# *//' >&2
    exit 2
}

targets() {
    python3 "$seeds_py" --targets
}

# What cargo-fuzz 0.13 passes for `build -O --debug-assertions` with
# AddressSanitizer: libFuzzer's coverage counters, its comparison tracing, no
# branch folding that would hide an edge, `cfg(fuzzing)`, and the checks a
# debug build has. The standard library is the toolchain's own, built without
# the sanitizer, which `-Cunsafe-allow-abi-mismatch` accepts by name: ASan then
# watches every allocation and access of wz's code, and not those inside std.
fuzz_rustflags=(
    -Cpasses=sancov-module
    -Cllvm-args=-sanitizer-coverage-level=4
    -Cllvm-args=-sanitizer-coverage-inline-8bit-counters
    -Cllvm-args=-sanitizer-coverage-pc-table
    -Cllvm-args=-sanitizer-coverage-trace-compares
    -Cllvm-args=-simplifycfg-branch-fold-threshold=0
    --cfg fuzzing
    -Zsanitizer=address
    -Cunsafe-allow-abi-mismatch=sanitizer
    -Cdebug-assertions
    -Coverflow-checks
    -Cforce-frame-pointers=yes
)

# The cargo arguments of the features PACKAGE is built with, in the array
# `FEATURE_ARGS`: the host profile's for a package whose features are the
# package build's (`fuzz_seeds.py --resolved-packages`), resolved from the
# profile with the pinned Kconfig interpreter (installed on first use), without
# the package's own default, which names every row so a plain build compiles;
# none for a package whose manifest states its own.
kconfig_provisioned=0
feature_args_of() {
    local package="$1" features
    FEATURE_ARGS=()
    local listed
    listed="$(python3 "$seeds_py" --resolved-packages)"
    grep -qxF -- "$package" <<<"$listed" || return 0
    if ((!kconfig_provisioned)); then
        bash "$repo_root/scripts/provision-kconfiglib.sh"
        kconfig_provisioned=1
    fi
    features="$(python3 "$seeds_py" --features-of "$package")" ||
        { echo "fuzz.sh: the features of $package did not resolve" >&2; exit 1; }
    [[ -n "$features" ]] || { echo "fuzz.sh: $package resolved to no feature" >&2; exit 1; }
    FEATURE_ARGS=(--no-default-features --features "$features")
}

build() {
    command -v cargo >/dev/null || { echo "fuzz.sh: no cargo on PATH" >&2; exit 2; }
    command -v rustup >/dev/null || { echo "fuzz.sh: no rustup on PATH (the targets need its pinned nightly)" >&2; exit 2; }
    local channel
    channel="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$fuzz_dir/rust-toolchain.toml")"
    [[ -n "$channel" ]] || { echo "fuzz.sh: crates/wz-fuzz/rust-toolchain.toml names no channel" >&2; exit 2; }
    # Without rustup updating itself: a lane does not change the machine it runs on.
    # Only where it is missing: over an installed one rustup writes its own record of the channel again,
    # which a run of the fleet may not.
    RUSTUP_AUTO_INSTALL=0 rustup component list --toolchain "$channel" --installed >/dev/null 2>&1 ||
        rustup toolchain install "$channel" --profile minimal --no-self-update >/dev/null
    local selected=("$@")
    ((${#selected[@]})) || mapfile -t selected < <(targets)
    # One cargo invocation for each package of the fuzz workspace: cargo unifies
    # the features of the packages one invocation builds, and the session
    # targets each build the session shell on a profile of its own, which must
    # meet neither another's nor the dissector's (`fuzz_seeds.py --packages`).
    local -A package_of=() bins_of=()
    local target package
    while read -r target package; do
        package_of[$target]="$package"
    done < <(python3 "$seeds_py" --packages)
    for target in "${selected[@]}"; do
        package="${package_of[$target]:-}"
        [[ -n "$package" ]] || { echo "fuzz.sh: no target '$target'" >&2; exit 2; }
        bins_of[$package]+=" --bin $target"
    done
    # From inside the fuzz directory, so its rust-toolchain.toml picks the
    # compiler and not the product workspace's stable. `--target` keeps the
    # flags off build scripts and proc macros, as cargo-fuzz does.
    for package in "${!bins_of[@]}"; do
        feature_args_of "$package"
        # shellcheck disable=SC2086 # each `--bin NAME` pair is two words
        (cd "$fuzz_dir" && RUSTFLAGS="${fuzz_rustflags[*]}" \
            cargo build --release --locked --target "$triple" --target-dir "$build_dir" \
            -p "$package" "${FEATURE_ARGS[@]}" ${bins_of[$package]})
    done
}

binary() {
    echo "$build_dir/$triple/release/$1"
}

seed_dir() {
    local dir="$fuzz_home/seeds/$1"
    rm -rf "$dir"
    python3 "$seeds_py" "$1" "$dir" >/dev/null
    echo "$dir"
}

# Every member of the fuzz workspace, one cargo invocation each as `build` makes
# them (features unify within one), through clippy with all its targets and
# every warning denied. Run from the repository root, so the product
# workspace's rust-toolchain.toml picks the compiler, and into a target
# directory of its own beside the instrumented build's.
lint() {
    command -v cargo >/dev/null || { echo "fuzz.sh: no cargo on PATH" >&2; exit 2; }
    local members fail=0 package
    local -a listed
    members="$(cd "$repo_root" && cargo metadata --manifest-path "$fuzz_dir/Cargo.toml" --locked \
        --no-deps --format-version 1 |
        python3 -c 'import json, sys; print("\n".join(p["name"] for p in json.load(sys.stdin)["packages"]))')" ||
        { echo "fuzz.sh: the fuzz workspace's members did not read" >&2; exit 1; }
    [[ -n "$members" ]] || { echo "fuzz.sh: the fuzz workspace has no member" >&2; exit 1; }
    mapfile -t listed <<<"$members"
    for package in "${listed[@]}"; do
        feature_args_of "$package"
        if (cd "$repo_root" && cargo clippy --manifest-path "$fuzz_dir/Cargo.toml" --locked \
            --target-dir "$fuzz_home/lint" -p "$package" "${FEATURE_ARGS[@]}" --all-targets \
            --keep-going -- -D warnings); then
            echo "fuzz.sh: pass lint $package"
        else
            echo "fuzz.sh: FAIL lint $package" >&2
            fail=1
        fi
    done
    return "$fail"
}

regress() {
    local selected=("$@")
    ((${#selected[@]})) || mapfile -t selected < <(targets)
    build "${selected[@]}"
    local fail=0 target dir inputs log ran started now
    for target in "${selected[@]}"; do
        dir="$(seed_dir "$target")"
        inputs=("$dir"/*)
        if [[ -d "$fuzz_dir/regressions/$target" ]]; then
            shopt -s nullglob
            inputs+=("$fuzz_dir/regressions/$target"/*)
            shopt -u nullglob
        fi
        log="$fuzz_home/regress-$target.log"
        printf -v started '%(%s)T' -1
        if "$(binary "$target")" -rss_limit_mb=4096 -timeout="${input_seconds[$target]:-60}" \
            "${inputs[@]}" >"$log" 2>&1; then
            printf -v now '%(%s)T' -1
            ran="$(grep -c '^Executed ' "$log" || true)"
            if [[ "$ran" -ne "${#inputs[@]}" ]]; then
                echo "fuzz.sh: FAIL $target -- ran=$ran of ${#inputs[@]} input(s); log $log" >&2
                fail=1
            else
                echo "fuzz.sh: pass $target -- ran=$ran input(s) in $((now - started))s"
                # The inputs that took longest, from libFuzzer's own
                # `Executed <input> in <ms> ms` line for each.
                sed -n 's/^Executed \(.*\) in \([0-9]*\) ms$/\2 \1/p' "$log" | sort -rn | sed -n '1,3p' |
                    while read -r ms input; do
                        echo "fuzz.sh:   slowest $target input: ${ms} ms ${input##*/}"
                    done
            fi
        else
            echo "fuzz.sh: FAIL $target -- an input failed; log $log" >&2
            grep -m1 -B2 -A25 'panicked\|ERROR: AddressSanitizer\|ERROR: LeakSanitizer\|deadly signal' "$log" >&2 || tail -40 "$log" >&2
            fail=1
        fi
    done
    return "$fail"
}

run() {
    local target="$1" seconds="$2" jobs="${3:-1}"
    build "$target"
    local corpus="$fuzz_home/corpus/$target" artifacts="$fuzz_home/artifacts/$target/"
    mkdir -p "$corpus" "$artifacts"
    local seeds
    seeds="$(seed_dir "$target")"
    local regressions=()
    [[ -d "$fuzz_dir/regressions/$target" ]] && regressions=("$fuzz_dir/regressions/$target")
    # The corpus of the target whose inputs this one takes (`fuzz_seeds.py
    # --reads`), where a run of that target left one.
    local other shared=()
    other="$(python3 "$seeds_py" --reads "$target")"
    [[ -n "$other" && -d "$fuzz_home/corpus/$other" ]] && shared=("$fuzz_home/corpus/$other")
    local logs
    logs="$(worker_logs "$target")"
    rm -rf "$logs"
    mkdir -p "$logs"
    local started rc=0
    printf -v started '%(%s)T' -1
    # The first directory is the one libFuzzer adds to; the seeds, the
    # reproducers and a shared corpus are read and left as they are. Started
    # in the log directory, which is where the workers' fuzz-N.log go.
    (cd "$logs" && exec "$(binary "$target")" "$corpus" "$seeds" "${regressions[@]}" "${shared[@]}" \
        -max_total_time="$seconds" -max_len="$max_len" -timeout="${input_seconds[$target]:-10}" \
        -rss_limit_mb=4096 \
        -artifact_prefix="$artifacts" -jobs="$jobs" -workers="$jobs" -print_final_stats=1) &
    local fuzzer=$!
    local follower=
    if ((jobs > 1)); then
        follow_workers "$logs" "$fuzzer" "$jobs" "$started" &
        follower=$!
    fi
    wait "$fuzzer" || rc=$?
    # The follower's tail ends within a second of the fuzzer (`--pid`).
    [[ -z "$follower" ]] || wait "$follower" || true
    return "$rc"
}

# Where `run` starts TARGET's fuzzer, and so where its workers' logs are.
worker_logs() {
    echo "$fuzz_home/logs/$1"
}

# Print the milestone lines of the fuzz-N.log of each of `jobs` workers in
# `logs` as the workers write them, until the process `fuzzer` ends; each line
# with the worker and the seconds since `started` (epoch seconds).
follow_workers() {
    local logs="$1" fuzzer="$2" jobs="$3" started="$4" i now worker=
    local files=()
    for ((i = 0; i < jobs; i++)); do files+=("$logs/fuzz-$i.log"); done
    # -F follows a file that does not exist yet; with several files tail names
    # the one each block of lines comes from in a `==> path <==` line.
    tail -n +1 -F --pid="$fuzzer" "${files[@]}" 2>/dev/null |
        while IFS= read -r line; do
            case "$line" in
                "==> $logs/"*" <==")
                    worker="${line#"==> $logs/"}"
                    worker="${worker%.log <==}"
                    ;;
                # libFuzzer writes `#<runs>`, a tab, then the event word.
                "INFO: "* | *[[:space:]]pulse[[:space:]]* | *[[:space:]]INITED[[:space:]]* | \
                    *[[:space:]]DONE[[:space:]]* | "Slowest unit"* | *"ERROR:"* | "SUMMARY:"* | \
                    "stat::"* | *"panicked at"*)
                    printf -v now '%(%s)T' -1
                    printf 'fuzz.sh: [%s +%ds] %s\n' "${worker:-fuzz-0}" "$((now - started))" "$line"
                    ;;
            esac
        done
}

# The last `lines` lines of each worker log TARGET's last `run` left.
logs() {
    local target="$1" lines="${2:-60}" log found=0
    shopt -s nullglob
    for log in "$(worker_logs "$target")"/fuzz-*.log; do
        found=1
        echo "==> $log (last $lines lines)"
        tail -n "$lines" "$log"
    done
    shopt -u nullglob
    ((found)) || echo "fuzz.sh: no worker log of $target under $(worker_logs "$target")"
}

sweep() {
    local seconds="$1" jobs="${2:-1}" fail=0 target
    while read -r target; do
        if run "$target" "$seconds" "$jobs"; then
            echo "fuzz.sh: sweep $target -- no failure in ${seconds}s"
        else
            echo "fuzz.sh: sweep $target -- FAILED; inputs in $fuzz_home/artifacts/$target/" >&2
            fail=1
        fi
    done < <(targets)
    return "$fail"
}

case "${1:-}" in
    build) shift; build "$@" ;;
    lint) shift; (($# == 0)) || usage; lint ;;
    regress) shift; regress "$@" ;;
    run) shift; (($# >= 2)) || usage; run "$@" ;;
    sweep) shift; (($# >= 1)) || usage; sweep "$@" ;;
    logs) shift; (($# >= 1)) || usage; logs "$@" ;;
    targets) targets ;;
    *) usage ;;
esac
