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
#   bash scripts/lib/nondefault-tests-census.sh --census     # list every unit and judge them
#   bash scripts/lib/nondefault-tests-census.sh --census N [CRATE...]
#                                                            # the hosted shape on one machine: N
#                                                            # shards in turn, then the join
#   bash scripts/lib/nondefault-tests-census.sh --census-join DIR
#                                                            # the verdict over the units the
#                                                            # census shards wrote to DIR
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
    --census | --census-join) ;;
    *)
        echo "nondefault-tests-census: give --census [N [CRATE...]] or --census-join DIR" >&2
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
# never examined, said anything), and a leg that did not compile (Round 3579's
# lifecycle row without a secure channel) was reported as two unclaimed tests
# rather than as the refusal that emptied it.
list_names() {
    local pkg="$1" feats="$2" filter="$3" out
    local -a argv=(test -p "$pkg")
    LEG_ENV=()
    if [[ "$feats" == "@all" ]]; then
        argv+=(--all-features)
    elif [[ "$feats" == @args:* ]]; then
        # A feature set a crate declares (`doc_feature_sets.py --tests`), as its cargo
        # arguments: the test selectors its targets build, then its features.
        local -a set_argv
        read -r -a set_argv <<<"${feats#@args:}"
        argv+=("${set_argv[@]}")
    elif [[ -n "$feats" ]]; then
        leg_feature_args "$feats" || return 1
        argv+=(${LEG_FEATURE_ARGS[@]+"${LEG_FEATURE_ARGS[@]}"})
    fi
    leg_filter_args "$pkg" "$filter" || return 1
    argv+=(${LEG_FILTER_ARGS[@]+"${LEG_FILTER_ARGS[@]}"})
    if ! out="$(cd "$repo/crates" &&
        env ${LEG_ENV[@]+"${LEG_ENV[@]}"} cargo "${argv[@]}" -- --list 2>"$tmp/list.err")"; then
        echo "nondefault-tests: FAIL -- cargo ${argv[*]} -- --list did not list:" >&2
        echo "  a census that cannot list a build cannot say what it holds." >&2
        wz_build_evidence "$tmp/list.err" 15 | sed 's/^/    /' >&2
        return 1
    fi
    grep -E ': test$' <<<"$out" | sed 's/: test$//' | sort -u
    return 0
}

# UNITS AND THE JOIN (hosted C1cn). The census used to deal whole members to its shards, and
# run 47633449680 read two members past what one job holds: wz-capi-coop and wz-capi-pico were
# each the only member of their shard and were cancelled at the 1800 s timeout with their legs
# still listing. So a member's census is cut into UNITS: its population (`pop-<crate>`, the
# listings at default features and with every feature) and one unit per feature set its legs
# name (`legs-<crate>-<first leg's index>`), whose legs build once and so list in one shard.
# A shard lists its units and writes them under `WZ_CENSUS_OUT`; the verdict needs a member's
# population AND every leg of it, so it is the JOIN's (`--census-join <dir>`), which reads
# every shard's units and judges each member whole. A unit that did not reach the join is
# named and fails it: a missing unit is a member nobody judged, never a pass. Unsharded, the
# census lists every unit and joins them itself, which is what a local run wants.
#
# Each line is `<unit> <crate> <key>...`, the keys its weight is read by
# (`census_shard_plan --units`): `<crate>:population`, or each leg's name (`--list-legs`).
# `UNIT_LEGS` holds each leg unit's legs, by their index in LEGS. Every shard and the join
# compute the same units from the same tree and member set.
declare -A UNIT_LEGS=()
census_units() {
    local members="$1" idx lp lfeats pkg tier unit
    local -A group=() units_of=()
    UNIT_LEGS=()
    for idx in "${!LEGS[@]}"; do
        IFS='|' read -r lp _ lfeats _ _ <<<"${LEGS[$idx]}"
        lfeats="${lfeats//[[:space:]]/}"
        unit="${group["$lp|$lfeats"]:-}"
        if [[ -z "$unit" ]]; then
            unit="legs-$lp-$idx"
            group["$lp|$lfeats"]="$unit"
            units_of[$lp]+=" $unit"
            UNIT_LEGS[$unit]="$idx"
        else
            UNIT_LEGS[$unit]+=" $idx"
        fi
    done
    while read -r pkg tier; do
        [[ -n "$pkg" ]] || continue
        # Not listed at all, so it has no unit; the join names why.
        [[ "$tier" == "excluded" || "$tier" == "lib-only" ]] && continue
        echo "pop-$pkg $pkg $pkg:population"
        for unit in ${units_of[$pkg]:-}; do
            local -a keys=()
            for idx in ${UNIT_LEGS[$unit]}; do
                keys+=("${LEG_NAMES[$idx]}")
            done
            echo "$unit $pkg ${keys[*]}"
        done
    done <<<"$members"
}

# A crate gate 7 checks once per feature set it declares (`sets`) cannot be listed with every
# feature on: its population is the union of what each declared set lists, at the targets the
# set declares (`doc_feature_sets.py --tests`), the ones gate 7 and Layer C1bf build it at. A
# set narrowed to targets that build no test (its library alone) has no test to list, and is
# named rather than built.
listed_all() {
    local pkg="$1" tier="$2" set_lines label set_args
    if [[ "$tier" != "sets" ]]; then
        list_names "$pkg" "@all" ""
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
        list_names "$pkg" "@args:$set_args" "" || return 1
    done <<<"$set_lines" | sort -u
    return "${PIPESTATUS[0]}"
}

# A unit's `status` is written last, so a unit cut off before its end (a shard cancelled at
# its timeout) has none and reaches the join as missing. Each population and each leg that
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
    if list_names "$pkg" "" "" >"$dir/d" && listed_all "$pkg" "$tier" >"$dir/a"; then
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

# What a leg RUNS is what it lists less what it is told to skip: its package's SKIPS and its own
# handoffs, or the census would credit a leg with tests it deliberately does not execute. A leg
# builds at its own named feature set, which is NOT `--all-features`, so it is asked what it
# lists rather than credited with every name its filter matches: 42 of ap-demo's population
# match its narrow leg's filter while that leg's build holds 35 of them.
census_legs() {
    local unit="$1" dir="$2" idx lp lfeats lfilter lhand row sp spath started rc=0
    mkdir -p "$dir" || return 1
    for idx in ${UNIT_LEGS[$unit]}; do
        started=$SECONDS
        IFS='|' read -r lp _ lfeats lfilter lhand <<<"${LEGS[$idx]}"
        : >"$tmp/legskip"
        for row in "${SKIPS[@]}"; do
            IFS='|' read -r sp spath _ <<<"$row"
            [[ "$sp" == "$lp" ]] && echo "$spath" >>"$tmp/legskip"
        done
        : >"$dir/leg-$idx.handed"
        if [[ -n "$lhand" ]]; then
            tr ',' '\n' <<<"${lhand//[[:space:]]/}" | { grep -v '^$' || true; } \
                >"$dir/leg-$idx.handed"
            cat "$dir/leg-$idx.handed" >>"$tmp/legskip"
        fi
        { grep -v '^$' "$tmp/legskip" || true; } | sort -u >"$tmp/legskip.s"
        if list_names "$lp" "$(leg_feats "$lfeats")" "$lfilter" >"$tmp/leg"; then
            comm -23 "$tmp/leg" "$tmp/legskip.s" >"$dir/leg-$idx.runs"
            echo "  census: ${LEG_NAMES[$idx]} lists $(grep -c . <"$tmp/leg" || true)" \
                 "($((SECONDS - started))s)"
            census_timed "${LEG_NAMES[$idx]}" "$((SECONDS - started))"
            echo ok >"$dir/leg-$idx.status"
        else
            : >"$dir/leg-$idx.runs"
            echo "  census: ${LEG_NAMES[$idx]} did not list ($((SECONDS - started))s)"
            echo fail >"$dir/leg-$idx.status"
            rc=1
        fi
    done
    echo "done" >"$dir/status"
    return "$rc"
}

# The verdict over every unit of every shard, under `dir`.
census_join() {
    local dir="$1" members first f unit pkg tier n idx row sp spath hname line
    local rc=0 total=0 crates_with=0 checked_rows="" expected=0 received=0
    local -a mfiles=() missing=()
    shopt -s nullglob
    mfiles=("$dir"/members.*)
    shopt -u nullglob
    if [[ ${#mfiles[@]} -eq 0 ]]; then
        echo "nondefault-tests: FAIL -- $dir holds no census shard's units (no members.*" \
             "file): no shard handed the join anything, so no member is judged." >&2
        return 1
    fi
    first="${mfiles[0]}"
    for f in "${mfiles[@]}"; do
        if ! cmp -s "$f" "$first"; then
            echo "nondefault-tests: FAIL -- the census shards read different member sets" \
                 "($first, $f): their units are no partition of one census." >&2
            return 1
        fi
    done
    members="$(cat "$first")"
    census_units "$members" >"$tmp/units.all" || return 1
    while read -r unit _; do
        [[ -n "$unit" ]] || continue
        expected=$((expected + 1))
        if [[ -f "$dir/units/$unit/status" ]]; then
            received=$((received + 1))
        else
            missing+=("$unit")
        fi
    done <"$tmp/units.all"
    echo "  census: the join received $received of $expected unit(s)"
    if [[ ${#missing[@]} -gt 0 ]]; then
        echo "nondefault-tests: FAIL -- the census join received $received of $expected" \
             "unit(s); missing: ${missing[*]}" >&2
        echo "  a unit that did not reach the join was judged by nobody: its shard was" >&2
        echo "  cancelled or failed before it wrote the unit, and its log says which." >&2
        rc=1
    fi

    # Every test of the tree no leg runs, whatever is judged below: the lanes that give one its leg
    # read this list (docs/agent-reference.md, "The tests owed a leg").
    if ! python3 -I "$here/leg_filter_gate.py" --owed >"$dir/owed.txt"; then
        echo "nondefault-tests: FAIL -- the tests owed a leg could not be read" >&2
        rc=1
    fi

    while read -r pkg tier; do
        [[ -n "$pkg" ]] || continue
        if [[ "$tier" == "excluded" ]]; then
            echo "  census: $pkg SKIPPED -- gate 7 excludes it from all-features"
            continue
        fi
        # Gate 7 checks a `lib-only` member's library alone because a test target of it does
        # not build with every feature on (nondefault-features-gate.sh says which, measured).
        # The census population is what `--all-features` lists, so it cannot be derived for
        # such a member, and it is said here: the listing used to fail unseen and read as a
        # crate with nothing to claim. Its legs still run; what is not checked is that no test
        # of it is claimed by none.
        if [[ "$tier" == "lib-only" ]]; then
            echo "  census: $pkg SKIPPED -- gate 7 checks it lib-only (its tests do not build" \
                 "with every feature on), so its feature-only tests are not derived"
            continue
        fi
        local -a pkg_units=()
        mapfile -t pkg_units < <(awk -v p="$pkg" '$2 == p { print $1 }' "$tmp/units.all")
        local judged=1 why=""
        for unit in "${pkg_units[@]}"; do
            if [[ ! -f "$dir/units/$unit/status" ]]; then
                judged=0 why="a unit of it did not reach the join (named above)"
            fi
        done
        if [[ $judged -eq 1 ]] && [[ "$(cat "$dir/units/pop-$pkg/status")" != "ok" ]]; then
            judged=0 why="its population did not list (its shard said why)"
        fi
        if [[ $judged -eq 0 ]]; then
            echo "nondefault-tests: FAIL -- $pkg is not judged: $why." >&2
            # Its SKIPS rows are not reported a second time as never examined.
            for row in "${SKIPS[@]}"; do
                IFS='|' read -r sp spath _ <<<"$row"
                [[ "$sp" == "$pkg" ]] && checked_rows="$checked_rows $sp>$spath"
            done
            rc=1
            continue
        fi
        comm -13 "$dir/units/pop-$pkg/d" "$dir/units/pop-$pkg/a" >"$tmp/diff"
        n="$(grep -c . <"$tmp/diff" || true)"
        if [[ "$n" -eq 0 ]]; then
            echo "  census: $pkg 0 only-with-features"
            continue
        fi
        total=$((total + n))
        crates_with=$((crates_with + 1))

        # What the legs actually RUN, intersected with the population. Claiming the whole
        # crate because it has a leg is the trap: `wz-ap-demo` has two legs and each runs a
        # different part of its population. Both scopes count as covered: the census answers
        # "does anything RUN this test", and a `lane` leg runs it, just not in front of every
        # push.
        : >"$tmp/cov"
        : >"$tmp/handed"
        for unit in "${pkg_units[@]}"; do
            [[ "$unit" == "pop-$pkg" ]] && continue
            for idx in ${UNIT_LEGS[$unit]}; do
                # A leg that did not list was refused in its shard with cargo's words.
                [[ "$(cat "$dir/units/$unit/leg-$idx.status")" == "ok" ]] || rc=1
                comm -12 "$tmp/diff" "$dir/units/$unit/leg-$idx.runs" >>"$tmp/cov"
                cat "$dir/units/$unit/leg-$idx.handed" >>"$tmp/handed"
            done
        done
        sort -u "$tmp/cov" -o "$tmp/cov"
        { grep -v '^$' "$tmp/handed" || true; } | sort -u >"$tmp/handed.s"

        # A handoff is a CLAIM that another leg runs the test. Verify it: if the name is not
        # in what some leg actually runs, the field has quietly dropped a test instead of
        # moving it, which is the one thing it must never be able to do.
        while read -r hname; do
            [[ -n "$hname" ]] || continue
            if ! grep -qxF -- "$hname" "$tmp/cov"; then
                echo "nondefault-tests: FAIL -- $pkg hands off $hname, but no" >&2
                echo "  other leg RUNS it. A handoff may move a test between" >&2
                echo "  legs; it may not remove it. Point a leg at it, or make" >&2
                echo "  it a SKIPS row with a reason." >&2
                rc=1
            fi
        done <"$tmp/handed.s"

        # A skipped name counts as claimed -- that is what a skip IS -- but only for its own
        # package, and only while the test still exists.
        : >"$tmp/exc"
        for row in "${SKIPS[@]}"; do
            IFS='|' read -r sp spath _ <<<"$row"
            [[ "$sp" == "$pkg" ]] || continue
            checked_rows="$checked_rows $sp>$spath"
            if ! grep -qxF -- "$spath" "$dir/units/pop-$pkg/a"; then
                echo "nondefault-tests: FAIL -- SKIPS names $sp $spath, which" >&2
                echo "  no longer exists at --all-features. A renamed or deleted" >&2
                echo "  test must not leave its excuse behind. Drop the row." >&2
                rc=1
                continue
            fi
            grep -xF -- "$spath" "$tmp/diff" >>"$tmp/exc" || true
        done
        sort -u "$tmp/exc" -o "$tmp/exc"

        local covered excused remainder
        covered="$(grep -c . <"$tmp/cov" || true)"
        excused="$(grep -c . <"$tmp/exc" || true)"
        cat "$tmp/cov" "$tmp/exc" | sort -u >"$tmp/claimed"
        comm -13 "$tmp/claimed" "$tmp/diff" >"$tmp/left"

        # A test the sources say is owed a leg is counted and named as owed: no landing was refused
        # for it, and what is left for the census to say is a test nobody has named, which the
        # reader of the sources did not see.
        local owing
        awk -v p="$pkg" '$1 == p { print $2 }' "$dir/owed.txt" | sort -u | comm -12 - "$tmp/left" >"$tmp/owed"
        owing="$(grep -c . <"$tmp/owed" || true)"
        comm -23 "$tmp/left" "$tmp/owed" >"$tmp/rest"
        remainder="$(grep -c . <"$tmp/rest" || true)"

        if [[ "$remainder" -eq 0 ]]; then
            line="  census: $pkg $n only-with-features -- $covered run by a leg"
            [[ "$excused" -gt 0 ]] && line="$line, $excused skipped by name"
            [[ "$owing" -gt 0 ]] && line="$line, $owing owed a leg"
            echo "$line"
        else
            echo "nondefault-tests: FAIL -- $pkg has $n test(s) only a feature" >&2
            echo "  build reaches; legs run $covered, SKIPS excuses $excused and" >&2
            echo "  $owing are owed a leg, leaving $remainder claimed by NOTHING." >&2
            echo "  Widen a leg's feature list, add a leg, or write a SKIPS row" >&2
            echo "  saying why not." >&2
            # Every name: a test that joins a list already red is seen by nobody where the
            # list is cut, and the units that would give the rest are gone in days.
            sed 's/^/    unclaimed: /' "$tmp/rest" >&2
            rc=1
        fi
    done <<<"$members"

    # A population of zero would make every check above vacuously green.
    if [[ "$total" -eq 0 ]]; then
        echo "nondefault-tests: FAIL -- no crate has a test that only a feature" >&2
        echo "  build reaches. Either the derivation is dead or this workspace" >&2
        echo "  stopped gating tests on features; both make this census report" >&2
        echo "  a clean tree while measuring nothing." >&2
        return 1
    fi

    # The mirror defect: an excuse kept for a package no member's verdict reached, so the
    # staleness check above never ran on it. The join judges every member, so a row no
    # verdict checked names a package that is no member or one the census does not list.
    for row in "${SKIPS[@]}"; do
        IFS='|' read -r sp spath _ <<<"$row"
        # A rehearsal narrowed to some crates (`--census N CRATE...`) judges theirs alone.
        [[ -n "${CENSUS_ONLY:-}" && "$CENSUS_ONLY" != *" $sp "* ]] && continue
        if [[ " $checked_rows " != *" $sp>$spath "* ]]; then
            echo "nondefault-tests: FAIL -- SKIPS names $sp $spath, but the" >&2
            echo "  census never examined that package, so nothing checked the" >&2
            echo "  row is still true. Drop it, or make the package a member." >&2
            rc=1
        fi
    done

    echo "  census: $crates_with crate(s) carry $total test(s) only a feature build reaches"
    echo "  census: $(grep -c . <"$dir/owed.txt" || true) test(s) of the tree are owed a leg ($dir/owed.txt)"
    return "$rc"
}

if [[ "$census_mode" == "--census-join" ]]; then
    if [[ -z "${2:-}" ]]; then
        echo "nondefault-tests: FAIL -- --census-join takes the directory the census" \
             "shards' units were gathered into" >&2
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

# The weights the census's units are dealt by: each key of the file `WZ_CENSUS_TIMES` names,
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
    awk 'FILENAME == ARGV[1] { if (NF == 2) { seen[$1] = 1; print } next }
         { sub(/#.*/, ""); if (NF == 2 && !($1 in seen)) print $1, $2 }' \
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
        # A rehearsal narrowed to some crates reads no other crate's weight, which is not stale.
        local -a narrow=()
        [[ -n "${CENSUS_ONLY:-}" ]] && narrow=(--narrowed)
        census_weights >"$tmp/census.weights" || return 1
        planned="$(bash "$here/../wz-verify.sh" census_shard_plan --units ${narrow[@]+"${narrow[@]}"} \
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
        read -r _ pkg _ < <(awk -v u="$unit" '$1 == u' "$tmp/units.all")
        case "$unit" in
            pop-*)
                tier="$(awk -v p="$pkg" '$1 == p { print $2 }' <<<"$members")"
                census_population "$pkg" "$tier" "$out/units/$unit" || rc=1
                ;;
            *) census_legs "$unit" "$out/units/$unit" || rc=1 ;;
        esac
    done <<<"$planned"
    return "$rc"
}

# A REHEARSAL of the hosted shape on one machine: `--census N [CRATE...]` lists the units of
# each of N shards in turn, as N jobs would, then joins them. CRATE... narrows the members to
# those crates, so the whole path runs in minutes; the join then leaves the SKIPS rows of
# other packages unjudged rather than call them stale.
if [[ -n "${2:-}" ]]; then
    if ! [[ "$2" =~ ^[1-9][0-9]*$ ]]; then
        echo "nondefault-tests: FAIL -- --census takes a count of shards to rehearse," \
             "and '$2' is none" >&2
        exit 1
    fi
    rehearse="$2"
    if [[ $# -gt 2 ]]; then
        narrowed=""
        for crate in "${@:3}"; do
            line="$(awk -v p="$crate" '$1 == p' <<<"$members")"
            if [[ -z "$line" ]]; then
                echo "nondefault-tests: FAIL -- $crate is no member of the census" >&2
                exit 1
            fi
            narrowed+="$line"$'\n'
        done
        members="${narrowed%$'\n'}"
        CENSUS_ONLY=" ${*:3} "
    fi
    echo "  census: a rehearsal of $rehearse shard(s) over" \
         "$(grep -c . <<<"$members" || true) member(s)"
    rc=0
    for ((k = 0; k < rehearse; k++)); do
        census_map "$rehearse" "$k" "$tmp/rehearsal" || rc=1
    done
    census_join "$tmp/rehearsal" || rc=1
    exit "$rc"
fi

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
census_join "$out" || rc=1
exit "$rc"
