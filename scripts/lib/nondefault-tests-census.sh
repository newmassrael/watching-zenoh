#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- the census of `nondefault-tests-gate.sh`: a test that only a
# feature build reaches, that no leg of its table runs, no row of its SKIPS excuses and the sources do
# not say is owed a leg (scripts/lib/leg_filter_gate.py --owed) is a finding.
#
# It reads the table, the SKIPS and the spelling of a leg from that script, which it sources. It is a
# program of its own because each leg is a unit keyed by all its program names, and the readers a
# census asks (the owed legs, the members, the feature sets) name most of the tree.
#
# Usage:
#   bash scripts/lib/nondefault-tests-census.sh --populations
#                                      # list what each crate holds, or one shard's crates; whole, it
#                                      # holds the SKIPS to them and says that it judged no leg
#   bash scripts/lib/nondefault-tests-census.sh --census-join DIR
#                                      # the census: the verdict over the populations and the legs'
#                                      # names gathered under DIR
#
# The LEGS table says what the hook RUNS. It does not say what the hook LEAVES,
# and item 542 landed with a single leg precisely because nobody had counted the
# rest. This mode counts them, and then refuses the ones nothing claims.
#
# THE POPULATION IS DERIVED, not observed: per crate, the tests
# `cargo test -- --list` reports with `--all-features` minus the ones it reports
# at default features. Every member of that difference must be run by a leg or
# named in SKIPS. A crate whose difference is empty needs nothing.
#
# WHAT A LEG RUNS is what its harness listed when Layer C1bnl ran it: a run of
# `nondefault-tests-gate.sh --all-legs` given `WZ_LEGS_NAMES_DIR` writes each leg's names there
# (`nondefault_legs.py`, "The names a run listed"), and the join (`nondefault_census.py`) reads them
# from `DIR/legs/`. The census builds no leg itself: that lane builds each one, and a second build of
# it would list the same names. A leg is asked what it lists rather than credited with every name its filter matches: 42 of
# ap-demo's population match its narrow leg's filter while that leg's build holds 35 of them.
#
# ⚠ LISTING at `--all-features` is not RUNNING at `--all-features`. `-- --list`
# compiles and enumerates; it never executes a test, so it is safe for crates
# whose all-features RUN is red (`wz-ap-demo` and `wz-runtime-tokio` both are).
# That distinction is what lets the population be defined this way while every
# leg is still built from a named feature set.
#
# It belongs in a LANE, not the hook: it builds every crate twice over. Layer
# C1cn already pays for the all-features side.
#
# ⚠ Two things measured while building this, so the next round does not
# re-derive them:
#   * `-- --list` INCLUDES `#[ignore]`d tests (wz-session-core lists 1646 and
#     runs 1645 + 1 ignored), so a listed count is not a run count;
#   * the difference is not one-way -- `wz-capi-c` LOSES a test under
#     `--all-features` -- so this counts only the "only with features" side and
#     says so rather than pretending all-features is a superset.

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/nondefault-tests-gate.sh
source "$here/nondefault-tests-gate.sh"

case "${1:-}" in
    --populations | --census-join) ;;
    *)
        echo "nondefault-tests-census: give --populations or --census-join DIR" >&2
        exit 2
        ;;
esac
census_mode="$1"
tmp="$(mktemp -d)" || exit 1
trap 'rm -rf "$tmp"' EXIT

# `cargo test -- --list` for one package at one feature spelling, reduced to
# sorted unique test paths. Never runs a test.
#
# A listing that cargo could not produce FAILS, and says what it ran. It used
# to drop cargo's status and its stderr, so a build that did not compile listed
# nothing, and nothing reads as a crate with nothing to claim: on a build host
# the all-features listing of wz-runtime-tokio came back empty once and the
# census skipped the crate without a word (only its SKIPS rows, reported as
# never examined, said anything).
list_names() {
    local pkg="$1" feats="$2" out
    local -a argv=(test -p "$pkg")
    if [[ "$feats" == "@all" ]]; then
        argv+=(--all-features)
    elif [[ "$feats" == @args:* ]]; then
        # A feature set a crate declares (`doc_feature_sets.py --tests`), as its cargo
        # arguments: the test selectors its targets build, then its features.
        local -a set_argv
        read -r -a set_argv <<<"${feats#@args:}"
        argv+=("${set_argv[@]}")
    fi
    if ! out="$(cd "$repo/crates" && cargo "${argv[@]}" -- --list 2>"$tmp/list.err")"; then
        echo "nondefault-tests: FAIL -- cargo ${argv[*]} -- --list did not list:" >&2
        echo "  a census that cannot list a build cannot say what it holds." >&2
        wz_build_evidence "$tmp/list.err" 15 | sed 's/^/    /' >&2
        return 1
    fi
    grep -E ': test$' <<<"$out" | sed 's/: test$//' | sort -u
    return 0
}

# UNITS AND THE JOIN (hosted C1cn). A unit is a member's population (`pop-<crate>`, its listings at
# default features and with every feature), and the shards take the members' units. A shard lists its
# units and writes them under `WZ_CENSUS_OUT`; the verdict needs a member's population AND what every
# leg of it lists, which Layer C1bnl's shards hold, so it is the JOIN's (`--census-join <dir>`), which
# reads both and judges each member whole. A unit that did not reach the join is named and fails it:
# a missing unit is a member nobody judged, never a pass.
#
# Each line is `<unit> <crate> <key>`, the key its weight is read by (`census_shard_plan --units`).
# Every shard and the join compute the same units from the same member set.
census_units() {
    local pkg tier
    while read -r pkg tier; do
        [[ -n "$pkg" ]] || continue
        # Not listed at all, so it has no unit; the join names why.
        [[ "$tier" == "excluded" || "$tier" == "lib-only" ]] && continue
        echo "pop-$pkg $pkg $pkg:population"
    done <<<"$1"
}

# A crate gate 7 checks once per feature set it declares (`sets`) cannot be listed with every
# feature on: its population is the union of what each declared set lists, at the targets the
# set declares (`doc_feature_sets.py --tests`), the ones gate 7 and Layer C1bf build it at. A
# set narrowed to targets that build no test (its library alone) has no test to list, and is
# named rather than built.
listed_all() {
    local pkg="$1" tier="$2" set_lines label set_args
    if [[ "$tier" != "sets" ]]; then
        list_names "$pkg" "@all"
        return
    fi
    set_lines="$(bash "$here/../wz-verify.sh" doc_feature_sets --tests "$pkg")" || return 1
    [[ -n "$set_lines" ]] || return 1
    while read -r label set_args; do
        [[ -n "$label" ]] || continue
        if [[ -z "$set_args" ]]; then
            echo "  census: $pkg set $label builds no test target (its" \
                 "clippy-targets), so it adds no test to the population" >&2
            continue
        fi
        list_names "$pkg" "@args:$set_args" || return 1
    done <<<"$set_lines" | sort -u
    return "${PIPESTATUS[0]}"
}

# A unit's `status` is written last, so a unit cut off before its end (a shard cancelled at
# its timeout) has none and reaches the join as missing. Each population that
# listed prints its own cost as a `test-sets timed` line, which the verification run files into
# the layer's time record (`scripts/lib/test_sets.py`, deploy/test-sets/times/C1cn.txt), the
# record a sharded census weighs its units by (`census_weights`). One that did not list stopped early,
# so its time says nothing of its cost and is not recorded.
# Each time names the tier of host it was measured on (`wz_host_tier`): the nightly census
# job asks the record for its own tier, `hosted-$ImageOS`.
# shellcheck source=scripts/lib/host-tier.sh
source "$here/host-tier.sh"
census_tier="$(wz_host_tier)"
census_timed() {
    echo "test-sets timed: C1cn $census_tier $1 $(date -u +%Y-%m-%dT%H:%M:%SZ) $2"
}
census_population() {
    local pkg="$1" tier="$2" dir="$3" started=$SECONDS
    mkdir -p "$dir" || return 1
    if list_names "$pkg" "" >"$dir/d" && listed_all "$pkg" "$tier" >"$dir/a"; then
        echo "  census: $pkg:population $(grep -c . <"$dir/d" || true) at default features," \
             "$(grep -c . <"$dir/a" || true) with its features ($((SECONDS - started))s)"
        census_timed "$pkg:population" "$((SECONDS - started))"
        echo ok >"$dir/status"
        return 0
    fi
    # Refused above with cargo's own words.
    echo "  census: $pkg:population did not list ($((SECONDS - started))s)"
    echo fail >"$dir/status"
    return 1
}

# The verdict, over every shard's units and every leg's names under `dir` (nondefault_census.py),
# with the rows of the two tables this script holds.
printf '%s\n' "${SKIPS[@]}" >"$tmp/skips" || exit 1
census_join() {
    local dir="$1" idx
    for idx in "${!LEGS[@]}"; do
        echo "${LEG_NAMES[$idx]}|${LEGS[$idx]}"
    done >"$tmp/legs" || return 1
    # Every test of the tree no leg runs, whatever is judged: the lanes that give one its leg
    # read this list (docs/agent-reference.md, "The tests owed a leg").
    if ! python3 -I "$here/leg_filter_gate.py" --owed >"$dir/owed.txt"; then
        echo "nondefault-tests: FAIL -- the tests owed a leg could not be read" >&2
        return 1
    fi
    echo "  census: $(grep -c . <"$dir/owed.txt" || true) test(s) of the tree are owed a leg ($dir/owed.txt)"
    python3 -I "$here/nondefault_census.py" --join "$dir" --legs "$tmp/legs" --skips "$tmp/skips" \
        --owed "$dir/owed.txt"
}

if [[ "$census_mode" == "--census-join" ]]; then
    if [[ -z "${2:-}" ]]; then
        echo "nondefault-tests: FAIL -- --census-join takes the directory the census" \
             "shards' units and the legs' names were gathered into" >&2
        exit 1
    fi
    census_join "$2"
    exit $?
fi

members="$(bash "$here/nondefault-features-gate.sh" --list-members)" || {
    echo "nondefault-tests: FAIL -- could not read the member set from" \
         "nondefault-features-gate.sh --list-members" >&2
    exit 1
}
[[ -n "$members" ]] || {
    echo "nondefault-tests: FAIL -- the member set came back empty" >&2
    exit 1
}

# The weights the census's units are dealt by: each population of the file `WZ_CENSUS_TIMES` names,
# `<key> <seconds>` lines (`test_sets.py --timed C1cn`: the layer's time record and its pending
# files folded, the time each key's last run measured), and each crate row of
# `c1cn_census_weights.tsv` the file does not hold, whose share a key with no time takes. Unset,
# the table alone deals. The record moves with every run that files a time, so the census reads
# it only through the file its caller names: read here from the tree, each filing would move this
# lane's digest and run the lane again for weights that judge nothing.
census_weights() {
    local times="${WZ_CENSUS_TIMES:-}"
    if [[ -n "$times" && ! -r "$times" ]]; then
        echo "nondefault-tests: FAIL -- WZ_CENSUS_TIMES=$times names no file to read" >&2
        return 1
    fi
    awk 'FILENAME == ARGV[1] { if (NF == 2 && $1 ~ /:population$/) print; next }
         { sub(/#.*/, ""); if (NF == 2) print $1, $2 }' \
        "${times:-/dev/null}" "$here/c1cn_census_weights.tsv"
}

# The units of shard `shard` of `shards`, listed into `out`. Which units a shard lists is
# `census_shard_plan --units`'s: the units dealt by measured cost (`census_weights`),
# heaviest first, to the least loaded shard. Every shard computes
# the same plan from the same tree, so it is a partition, and the join names any unit no shard
# handed it. `shard_matrix_binding.py` holds the workflow's `shard` list to
# `WZ_CENSUS_SHARDS`, and the `c1cn_part_binding` gate the join to the shards.
census_map() {
    local shards="$1" shard="$2" out="$3" planned unit pkg tier rc=0
    mkdir -p "$out/units" || return 1
    printf '%s\n' "$members" >"$out/members.$shard" || return 1
    census_units "$members" >"$tmp/units.all" || return 1
    if [[ "$shards" -gt 1 ]]; then
        census_weights >"$tmp/census.weights" || return 1
        planned="$(bash "$here/../wz-verify.sh" census_shard_plan --units \
            --weights "$tmp/census.weights" --shards "$shards" --shard "$shard" <"$tmp/units.all")" || {
            echo "nondefault-tests: FAIL -- census_shard_plan could not plan" \
                 "shard $shard of $shards" >&2
            return 1
        }
    else
        planned="$(awk '{ print $1 }' "$tmp/units.all")"
    fi
    echo "  census: shard $shard of $shards lists $(grep -c . <<<"$planned" || true) of" \
         "$(grep -c . <"$tmp/units.all" || true) unit(s)"
    while read -r unit; do
        [[ -n "$unit" ]] || continue
        pkg="${unit#pop-}"
        tier="$(awk -v p="$pkg" '$1 == p { print $2 }' <<<"$members")"
        census_population "$pkg" "$tier" "$out/units/$unit" || rc=1
    done <<<"$planned"
    return "$rc"
}

shards="${WZ_CENSUS_SHARDS:-1}"
shard="${WZ_CENSUS_SHARD:-0}"
if ! [[ "$shards" =~ ^[1-9][0-9]*$ && "$shard" =~ ^[0-9]+$ ]] ||
    (( shard >= shards )); then
    echo "nondefault-tests: FAIL -- WZ_CENSUS_SHARD=$shard of" \
         "WZ_CENSUS_SHARDS=$shards is not a shard of a positive count" >&2
    exit 1
fi
out="${WZ_CENSUS_OUT:-}"
if [[ "$shards" -gt 1 && -z "$out" ]]; then
    echo "nondefault-tests: FAIL -- a census shard (WZ_CENSUS_SHARD=$shard of $shards) lists" \
         "units for the join, and WZ_CENSUS_OUT names no directory to hand them over in" >&2
    exit 1
fi
[[ -n "$out" ]] || out="$tmp/out"
[[ "$out" == /* ]] || out="$repo/$out"
rc=0
census_map "$shards" "$shard" "$out" || rc=1
if [[ "$shards" -gt 1 ]]; then
    echo "  census: shard $shard wrote its units to $out; the join judges them"
    exit "$rc"
fi
python3 -I "$here/nondefault_census.py" --populations "$out" --skips "$tmp/skips" || rc=1
echo "  census: which leg runs each test is not judged here: Layer C1bnl's legs list that, and" \
     "--census-join judges their names over these populations"
exit "$rc"
