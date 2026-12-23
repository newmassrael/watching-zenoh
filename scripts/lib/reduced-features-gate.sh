#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R311y821 (no register item) — the REDUCED-FEATURE-COMBINATION gate. The debt
# it closes is item 79 in the UNREGISTERED set, which has no store `debt-` id.
#
# ## The class, and why it needed a gate
#
# Nothing local builds a SHRUNKEN feature combination of a changed crate.
# `cargo clippy --all-features` is structurally blind to a cfg-gated-import
# defect — the feature is ON, so the import resolves — and the crate's own
# default-feature test run is blind for the same reason. The class fired twice:
#
#   R311y809 — a `SocketAddr` import gated on `transport-link-udp` behind an
#   ungated signature. Caught only because pre-push's doc-link gate happened to
#   build a LINKING crate in a different combination: detection existed as
#   another gate's side effect.
#
#   R311y811 — a module ungated while every test inside it stayed gated, so the
#   bare combination compiled ZERO tests and the only symptom was one unused
#   `use super::*` under `-D warnings`. No accident rescued that one; it reached
#   origin, and hosted Layer C1o (a keyexpr lane) was the only host lane that
#   compiles this crate's lib tests with `--no-default-features`.
#
# ## Why a pinned SET rather than "all crates must pass"
#
# R311y821 MEASURED the cost the debt recorded as unknown: of 53 workspace
# members, 49 are already clean under `--no-default-features --all-targets
# -- -D warnings`, and the 4 that are not fail for ONE reason — their own TEST
# targets reach a facade the bare build removes (`encode_to_vec`, the
# alloc-backed sink; `wz::runtime_tokio` for the demo binary). That is a
# property of those crates' test surface, not a defect, so they are named
# exclusions rather than a reason to abandon the gate. Three of the four are
# clean LIB-ONLY and are checked that way, which keeps their production code
# under the gate; only `wz-ap-demo` is out entirely, because bare removes the
# runtime its whole binary is about.
#
# The SET is pinned, not counted: a crate that starts failing is named, and a
# NEW crate is refused until it is placed in one of the named tiers. That is
# this project's own rule — pin the set, not the count.
#
# ## The bare point is one point; `--range` adds the reduced ones
#
# Bare is the smallest point and the class also lives between the points: a
# build with quic on and udp off (open-debt item 730, the third `SocketAddr`
# import of this class), or default features plus one (item 339, an
# `unused_mut` the bare build never compiles). Given the push's range, the
# pre-push shape also clippies the crate's REDUCED points, each largest set the
# crate declares without one feature its changed files name, through
# `reduced_points_gate.py`. Its docstring says why that family, how it bounds
# the cost and what it does not reach. The sweep grades the bare point only:
# the reduced points of a crate nobody changed are Layer C1bzr's to compile,
# but for the named points of tier 5 below, which the sweep grades beside it.
#
# Usage:
#   reduced-features-gate.sh            # every workspace member (the sweep)
#   reduced-features-gate.sh pkg [pkg…] # only these, bare point
#   reduced-features-gate.sh --range A..B pkg [pkg…]
#                                       # the pre-push shape: bare and reduced
#
# The sweep runs in shards when `WZ_C1CF_SHARDS` names more than one: shard
# `WZ_C1CF_SHARD` builds the members `census_shard_plan` deals it, heaviest
# first to the least loaded shard, over each member's measured seconds
# (`c1cf_member_weights.tsv`). Every shard computes the same deal from the same
# tree, so the shards partition the sweep whatever the weights say. Each crate's
# seconds are printed as a `C1cf cost:` line, which the weights are read from.
set -uo pipefail

# Tier 2: bare is checked LIB-ONLY. Their test targets need the alloc-backed
# encode facade that `--no-default-features` removes. A crate in tier 4 as well is
# checked lib-only at its minimal profile.
lib_only="wz-codecs wz-ap-demo-app wz-switchboard-example wz-capi-c"
# Tier 3: no bare check at all. `wz-ap-demo` is a binary whose every module
# reaches `wz::runtime_tokio`; bare deletes the runtime, so there is no
# reduced combination of it to grade.
excluded="wz-ap-demo"
# Tier 4: bare is not a form of the crate, its MINIMAL VALID PROFILE is. S9 made the
# memory profile a choice the build must make (`alloc` for the heap forms,
# `session-slot` for the static ones), and `wz-runtime-coop` refuses a build that
# makes neither, so a crate that leans on it has no bare combination to grade. It
# is graded with the smallest profile that is one, `<crate>:<feature>`, all targets,
# which keeps its code and its tests under the same `-D warnings` the other crates
# are under. The heap form is the crate's default, so the lanes that build defaults
# already reach it.
# `wz-mcu-multicast-e2e` joined at S9e: its `heap` default is what named `alloc`, and
# without it the facade's cooperative runtime has no task pool to be built over.
# `wz-runtime-posix` joined with its slot profile: its coop dependency names the session tier,
# and its `alloc` default is what chose the pool, exactly as `wz-runtime-zephyr`'s does.
# `wz-capi-pico` joined when its session got two engines: a build that names neither is refused
# (no `z_open` to give), and `os-host` (the cooperative engine on the host's own calls) is the
# smaller one, so it is the minimal profile.
# `wz-capi-pico-lib` is that crate's C library, which names its engine through its dependency on
# it (`abi/`), so its minimal profile is the same engine named that way.
# `wz-capi-c` refuses a build without an engine as `wz-capi-pico` does, and `os-host` is its
# smaller one too. It is also in tier 2: its tests open sessions on the tokio engine (`z_open`),
# so its cooperative form is graded on its library alone, as its documentation's `host` set is.
profile_min="wz-session-mcu:session-slot wz-session-lwip:session-slot wz-mcu-session-acceptor:fixed-memory wz-runtime-zephyr:session-slot wz-mcu-multicast-e2e:fixed-memory wz-runtime-posix:session-slot wz-capi-pico:os-host wz-capi-pico-lib:abi/os-host wz-capi-c:os-host"

# Tier 5: named points the SWEEP grades beside the bare one, `<crate>:<features>`, all
# targets, never in the pre-push shape, so no landing waits on them. `wz-capi-coop`'s host tests
# are a build of `std` (`src/lib.rs`, `all(test, feature = "std")`), and an item a test-only
# `cfg(test)` keeps that only those tests read is dead code in a test build without `std`, which
# neither the bare point nor any largest set compiles. Each point reaches a different part of the
# crate: the listening role with groups, queries and a read team, and the publishing role. The
# listening role alone is graded with `std`, its host tests beside its library: every other form
# that listens turns on a role that may bring in what the listening role forgot to name.
sweep_points="wz-capi-coop:listen,group,query,queryable,read-team wz-capi-coop:push,listen wz-capi-coop:std,listen"

# The features of each tier 5 point of $1, a line each, or nothing.
sweep_points_of() {
    local entry
    for entry in $sweep_points; do
        if [[ "${entry%%:*}" == "$1" ]]; then
            echo "${entry#*:}"
        fi
    done
}

# The cargo profile an artifact crate is graded with, `<crate>:<profile>`, beside its tier: the one
# packaged, with the configuration named after it (`.cargo/<profile>.toml`) and the host's own
# target, as that configuration asks. `wz-capi-pico-lib` is a library without `std` where it does
# not unwind, and under a profile that unwinds it links `std` (crates/wz-capi-pico-lib/src/lib.rs),
# so its reduced combination is graded as it is packaged, without `std`.
ship_profile="wz-capi-pico-lib:capi-nostd"

# The cargo profile of $1, or nothing when the crate is graded with the default one.
ship_profile_of() {
    local entry
    for entry in $ship_profile; do
        if [[ "${entry%%:*}" == "$1" ]]; then
            echo "${entry#*:}"
            return
        fi
    done
}

# The minimal profile feature of $1, or nothing when the crate is not in tier 4.
profile_of() {
    local entry
    for entry in $profile_min; do
        if [[ "${entry%%:*}" == "$1" ]]; then
            echo "${entry#*:}"
            return
        fi
    done
}

lib_dir="$(cd "$(dirname "$0")" && pwd)" || exit 1
cd "$(dirname "$0")/../../crates" || exit 1

# R2585 — `--list-members` prints what the SWEEP would build, one `<pkg> <tier>`
# per line, and builds nothing. It is the same flag, with the same output, as
# `nondefault-features-gate.sh --list-members`: the member set is decided at run
# time from cargo metadata, so a reader of this file's TEXT cannot tell which
# crates it reaches. `apt_package_census.py` asks this instead. Until R2585 that
# census credited Layer C1cf's cmake need to an unrelated string that named
# `wz-integration-tests` elsewhere in the same job.
list_members=0
if [[ "${1:-}" == "--list-members" ]]; then
    list_members=1
    shift
fi

range=""
if [[ $list_members -eq 0 && "${1:-}" == "--range" ]]; then
    if [[ -z "${2:-}" || $# -lt 3 ]]; then
        echo "  reduced-features FAIL: --range takes a range and the crates the push" \
             "changed; a range with no crate grades nothing" >&2
        exit 1
    fi
    range="$2"
    shift 2
fi

if [[ $# -gt 0 ]]; then
    members=("$@")
else
    mapfile -t members < <(cargo metadata --no-deps --format-version 1 2>/dev/null |
        python3 -c "import sys,json;[print(p['name']) for p in sorted(json.load(sys.stdin)['packages'], key=lambda x: x['name'])]")
    if [[ ${#members[@]} -eq 0 ]]; then
        echo "  reduced-features FAIL: cargo metadata listed no workspace member" >&2
        exit 1
    fi
fi

# A member and the tier it is checked in, as `--list-members` prints it.
member_line() {
    if [[ " $excluded " == *" $1 "* ]]; then
        echo "$1 excluded"
    elif [[ " $lib_only " == *" $1 "* ]]; then
        echo "$1 lib-only"
    elif [[ -n "$(profile_of "$1")" ]]; then
        echo "$1 profile"
    else
        echo "$1 all-targets"
    fi
}

if [[ $list_members -eq 1 ]]; then
    for pkg in "${members[@]}"; do
        member_line "$pkg"
    done
    exit 0
fi

# shellcheck source=scripts/lib/build-evidence.sh
source "$lib_dir/build-evidence.sh"
# Each crate's clippy is kept, so a crate that does not build clean prints the
# lint or error that made it fail.
logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT

shards=1
shard=0
if [[ $# -eq 0 ]]; then
    shards="${WZ_C1CF_SHARDS:-1}"
    shard="${WZ_C1CF_SHARD:-0}"
    if ! [[ "$shards" =~ ^[1-9][0-9]*$ && "$shard" =~ ^(0|[1-9][0-9]*)$ ]] || ((shard >= shards)); then
        echo "  reduced-features FAIL: shard '$shard' of '$shards' is not a shard of the" \
             "sweep (WZ_C1CF_SHARD must be below WZ_C1CF_SHARDS, both whole numbers)"
        exit 1
    fi
fi

# The members this shard builds: a position says nothing about cost, and two members hold
# two fifths of the sweep (c1cf_member_weights.tsv).
declare -A dealt=()
if ((shards > 1)); then
    if ! planned="$(for pkg in "${members[@]}"; do if [[ -n "$pkg" ]]; then member_line "$pkg"; fi; done |
        bash "$lib_dir/../wz-verify.sh" census_shard_plan --weights "$lib_dir/c1cf_member_weights.tsv" \
            --shards "$shards" --shard "$shard")"; then
        echo "  reduced-features FAIL: census_shard_plan could not deal shard $shard of $shards"
        exit 1
    fi
    while read -r pkg; do
        [[ -n "$pkg" ]] && dealt[$pkg]=1
    done <<<"$planned"
    echo "  reduced-features: shard $shard of $shards builds ${#dealt[@]} member(s)"
fi

fail=0
checked=0
host_triple=""
for pkg in "${members[@]}"; do
    [[ -n "$pkg" ]] || continue
    if [[ " $excluded " == *" $pkg "* ]]; then
        continue
    fi
    if ((shards > 1)) && [[ -z "${dealt[$pkg]:-}" ]]; then
        continue
    fi
    profile="$(profile_of "$pkg")"
    args=(clippy -p "$pkg" --no-default-features --quiet)
    if [[ " $lib_only " == *" $pkg "* ]]; then
        mode="lib-only"
    else
        mode="all-targets"
        args+=(--all-targets)
    fi
    if [[ -n "$profile" ]]; then
        mode="$mode, profile $profile"
        args+=(--features "$profile")
    fi
    cargo_profile="$(ship_profile_of "$pkg")"
    if [[ -n "$cargo_profile" ]]; then
        if [[ -z "$host_triple" ]]; then
            host_triple="$(rustc -vV | sed -n 's/^host: //p' | tr -d '\r')"
        fi
        if [[ -z "$host_triple" ]]; then
            echo "  reduced-features FAIL: rustc named no host target, which $pkg's" \
                 "profile $cargo_profile is built for"
            fail=1
            continue
        fi
        mode="$mode, cargo profile $cargo_profile"
        args+=(--profile "$cargo_profile" --config ".cargo/$cargo_profile.toml" --target "$host_triple")
    fi
    checked=$((checked + 1))
    started=$SECONDS
    cargo "${args[@]}" -- -D warnings >"$logs/$pkg.log" 2>&1
    built=$?
    if [[ $# -eq 0 ]]; then
        while read -r point; do
            [[ -n "$point" ]] || continue
            if ! cargo clippy -p "$pkg" --no-default-features --features "$point" --all-targets \
                --quiet -- -D warnings >"$logs/$pkg.point.log" 2>&1; then
                echo "  reduced-features FAIL: $pkg does not build clean under" \
                     "--no-default-features --features $point (all targets, tier 5): an item" \
                     "a build of these features keeps and only another form reads, often a" \
                     "cfg(test) item whose readers are the tests of std"
                wz_build_evidence "$logs/$pkg.point.log" 30
                fail=1
            fi
        done < <(sweep_points_of "$pkg")
    fi
    echo "  C1cf cost: $pkg $((SECONDS - started))"
    if [[ $built -ne 0 ]]; then
        echo "  reduced-features FAIL: $pkg does not build clean under" \
             "--no-default-features ($mode). Either fix the reduced combination —" \
             "usually a cfg-gated import behind an ungated signature, or a test" \
             "module whose every member is gated — or move the crate to a named" \
             "tier in scripts/lib/reduced-features-gate.sh and say why."
        wz_build_evidence "$logs/$pkg.log" 30
        fail=1
    fi
done

# A tier row naming a crate the workspace no longer has is a row nobody is
# reading — and worse than dead weight here, because an exclusion that outlives
# its crate can later re-attach to a NEW crate of the same name and silently
# exempt it. Only checkable on the SWEEP: a subset run legitimately names none
# of them. Same rule the literal-key gate and the C1bz budget already follow.
if [[ $# -eq 0 ]]; then
    profile_names=""
    for entry in $profile_min $ship_profile $sweep_points; do
        profile_names="$profile_names ${entry%%:*}"
    done
    for named in $lib_only $excluded $profile_names; do
        found=0
        for m in "${members[@]}"; do
            [[ "$m" == "$named" ]] && found=1 && break
        done
        if [[ $found -eq 0 ]]; then
            echo "  reduced-features FAIL: the tier list names $named, which is not a" \
                 "workspace member — drop the row"
            fail=1
        fi
    done
fi

if [[ -n "$range" ]]; then
    if ! python3 "$lib_dir/reduced_points_gate.py" check --range "$range" "${members[@]}"; then
        echo "  reduced-features FAIL: a reduced point of a changed crate is not clean" \
             "in the files the push changed (see the reduced-points lines above)"
        fail=1
    fi
fi

# A population of zero is the failure mode this project keeps meeting: a filter
# that matches nothing exits 0 and reads as a pass.
if [[ $checked -eq 0 ]]; then
    if ((shards > 1)); then
        echo "  reduced-features FAIL: shard $shard of $shards built no crate"
        exit 1
    fi
    echo "  reduced-features: nothing to check (all named crates are excluded)"
    exit $fail
fi

[[ $fail -eq 0 ]] && echo "  reduced-features: $checked crate(s) build clean with default features off" \
    "(shard $shard of $shards)"
exit $fail
