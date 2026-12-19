#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R3353 (no register item) -- verify a change ONCE, in the build fleet, and keep each
# lane's verdict in the clone's author receipt store under the digest of what it read.
#
#   bash scripts/verify-once.sh              (tier presubmit): the compile
#                                            shapes of the lanes to run, then those lanes:
#                                            the presubmit lanes whose digest the branch moved
#                                            from its merge base with origin/main and that
#                                            have no pass at that digest here
#   bash scripts/verify-once.sh --only-red   only the lanes whose latest verdict at their
#                                            current digest is a failure, or that this line of
#                                            history judged at other inputs and that have no
#                                            verdict at their current digest (a repaired lane)
#   bash scripts/verify-once.sh --all --reason '<why>'
#                                            every lane; refused without a reason when the
#                                            store already judged their inputs
#   bash scripts/verify-once.sh --plan       print what would run, why, and its expected time
#                                            from bx's timings (scripts/lib/unit_times.py);
#                                            run nothing
#   bash scripts/verify-once.sh --check      run nothing; 0 only when every lane the
#                                            branch moved has a pass at its digest
#   bash scripts/verify-once.sh --summary    one line per lane the branch moved: lane,
#                                            digest, verdict, executor (a round's verification)
#   --tier presubmit|postsubmit              the lanes of the tier (default presubmit); a
#                                            postsubmit plan holds the lanes of both tiers,
#                                            as the postsubmit run on main does
#   --base <ref>                             the target of the diff (default origin/main)
#   --preflight                              compile the shapes first in tier postsubmit too
#                                            (scripts/preflight-shapes.sh --lanes); tier
#                                            presubmit always does, and runs no lane while
#                                            one fails
#   --keep-going                             when a shape fails, run the lanes none of whose
#                                            shapes this run saw fail (exit 1 still)
#   --narrow                                 run of each lane's guarded legs only the tests the
#                                            branch moves (gate_ledger.py narrowings); its
#                                            receipts say so, and a pass stands on a pass at
#                                            the lane's digest at the merge base (gate_ledger.py
#                                            stood); with --plan, print them
#
# It is not a landing step (owner decision 2026-12-05): a landing is judged by the hooks'
# publication, pin and SSOT gates alone, and hosted CI runs every lane on each push to main,
# a red there a round with an owner, and no lane runs before scripts/land.sh. This runs
# again a red lane that run named, on its repair (--only-red). The tiers are
# docs/design/two-tier-verification.md's, and a lane's tier is its entry in
# scripts/lib/lanes.toml.
# The lane set, each lane's class and its digest D(L, t) are scripts/lib/lane_digest.py's;
# the author receipt store and the plans are scripts/lib/gate_ledger.py's, whose docstring
# says why. The lanes run as units of `bx --checks ci`, one call for all of them; a lane
# with a pass at its digest is inherited and printed with the commit it was judged on.
# Run this once, after the work is committed: a second run with nothing changed has
# nothing to do and says so. A whole gate chained by hand (run-ci.sh lane after lane)
# is what this replaces. scripts/land.sh runs no lane; on main after a landing,
# `--base <main before it>` is the post-merge run (RFC 0001, section 7). Receipts
# spare a run, and nothing that admits a candidate to main reads them.
#
# It refuses a dirty or untracked tree: bx ships the working state, and a receipt binds
# to committed bytes. It makes two commits: before the lanes, what the landing's derives write on
# this tree (derive_first, below), and after them, the pending test records the lanes printed
# (deploy/test-sets/pending, scripts/lib/test_sets.py).
#
# A lane deploy/quarantine.json holds at its digest still runs and blocks nothing: its
# failure is printed with the entry that holds it (scripts/lib/gate_ledger.py, "Quarantine").
#
# Exit codes: 0 every lane the branch moved has a pass at its digest or is quarantined;
# 1 a lane failed, was not measured or is flaky (it passed and failed at the same digest,
# which no run there clears), or (--plan, --check) a lane is still to run; 2 usage, a dirty
# tree, no bx, or a plan that could not be made; 3 --all refused because the store already
# judged these inputs.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

ledger="scripts/lib/gate_ledger.py"
mode="changed"
base="origin/main"
reason=""
plan_only=0
check_only=0
summary_only=0
preflight=0
keep_going=0
narrow=0
tier="presubmit"

usage() {
    sed -n '5,41p' "$0" | sed 's/^# \{0,1\}//'
}
set_mode() {
    if [[ "$mode" != "changed" ]]; then
        echo "verify-once: --$mode and --$1 ask for two plans; give one" >&2
        exit 2
    fi
    mode="$1"
}
while [[ $# -gt 0 ]]; do
    case "$1" in
    --only-red)
        set_mode only-red
        shift
        ;;
    --all)
        set_mode all
        shift
        ;;
    --reason)
        [[ $# -ge 2 && -n "$2" ]] || { echo "verify-once: --reason needs a sentence" >&2; exit 2; }
        reason="$2"
        shift 2
        ;;
    --base)
        [[ $# -ge 2 && -n "$2" ]] || { echo "verify-once: --base needs a ref" >&2; exit 2; }
        base="$2"
        shift 2
        ;;
    --plan)
        plan_only=1
        shift
        ;;
    --check)
        check_only=1
        shift
        ;;
    --summary)
        summary_only=1
        shift
        ;;
    --preflight)
        preflight=1
        shift
        ;;
    --keep-going)
        keep_going=1
        shift
        ;;
    --narrow)
        narrow=1
        shift
        ;;
    --tier)
        [[ $# -ge 2 && ( "$2" == presubmit || "$2" == postsubmit ) ]] \
            || { echo "verify-once: --tier is presubmit or postsubmit" >&2; exit 2; }
        tier="$2"
        shift 2
        ;;
    -h | --help)
        usage
        exit 0
        ;;
    *)
        echo "verify-once: unknown argument \`$1\`" >&2
        usage >&2
        exit 2
        ;;
    esac
done
# The compile shapes are the presubmit tier's first step: a compile or clippy error is red in
# minutes, where the lanes give it after their whole run.
if [[ "$tier" == presubmit ]]; then
    preflight=1
fi
if [[ -n "$reason" && "$mode" != "all" ]]; then
    echo "verify-once: --reason is the reason of a whole run; give it with --all" >&2
    exit 2
fi
if [[ ($check_only -eq 1 || $summary_only -eq 1) && "$mode" != "changed" ]]; then
    echo "verify-once: --check and --summary read the lanes the branch moved; no other mode" >&2
    exit 2
fi
if [[ $narrow -eq 1 && ("$mode" != "changed" || $check_only -eq 1 || $summary_only -eq 1) ]]; then
    echo "verify-once: --narrow narrows the lanes the branch moved, run or planned; no other mode" >&2
    exit 2
fi
if [[ $summary_only -eq 1 ]]; then
    exec python3 -I "$ledger" summary --base "$base" --head HEAD
fi

# The seconds each step of a plan took, said at its end: the plan's own lines account for the
# ledger and the shapes, and this for the rest of the wall.
step_started=${EPOCHREALTIME//[.,]/}
spent=""
plan_words=()
lap() {
    local now=${EPOCHREALTIME//[.,]/}
    local us=$((now - step_started))
    spent+="${spent:+, }$1 $((us / 1000000)).$((us / 100000 % 10)) s"
    plan_words+=("$1=$((us / 1000000)).$(printf '%06d' $((us % 1000000)))")
    step_started=$now
}
# How long this plan took, step by step, kept in the store (`gate_ledger.py plan-time`), so that
# the plan at a new commit is measured by day (`land_flow_stats.py daily`); a time that cannot be
# kept holds nothing back.
keep_plan_time() {
    python3 -I "$ledger" plan-time --head "$head" --mode "$mode" --tier "$tier" "${plan_words[@]}" \
        || echo "verify-once: the plan's time could not be kept (above)" >&2
}

if [[ -n "$(git status --porcelain)" ]]; then
    echo "verify-once: the tree is dirty or has untracked files. Commit first: the fleet is" >&2
    echo "             sent the working state, and a receipt binds to committed bytes." >&2
    git status --short >&2
    exit 2
fi

bx_bin=""
find_bx() {
    bx_bin="$(command -v bx || true)"
    if [[ -z "$bx_bin" && -x "$HOME/.local/bin/bx" ]]; then
        bx_bin="$HOME/.local/bin/bx"
    fi
    if [[ -z "$bx_bin" ]]; then
        echo "verify-once: no bx on PATH or at ~/.local/bin/bx; the lanes run in the fleet through it" >&2
        exit 2
    fi
}

# The plan of the lanes at HEAD: what each moved, judged against the store. It ends the run where
# nothing is to run (and where no plan could be made); else `$work/ids` names the lanes.
plan_at_head() {
    head="$(git rev-parse HEAD)"
    lap "tree"
    # Into FETCH_HEAD alone: a remote-tracking ref is every worktree's, and two fetches that move it race.
    if [[ "$base" == origin/* ]]; then
        if git fetch -q --refmap= origin "${base#origin/}" 2>/dev/null; then
            base="$(git rev-parse --verify 'FETCH_HEAD^{commit}')"
        else
            echo "verify-once: could not fetch $base; it is judged as it is here" >&2
        fi
    fi
    lap "fetch"

    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT

    plan_args=(plan --mode "$mode" --tier "$tier" --base "$base" --head "$head"
        --ids-out "$work/ids" --flaky-out "$work/flaky")
    if [[ -n "$reason" ]]; then
        plan_args+=(--reason "$reason")
    fi
    plan_rc=0
    python3 -I "$ledger" "${plan_args[@]}" || plan_rc=$?
    lap "ledger plan"
    case "$plan_rc" in
    0)
        keep_plan_time
        echo "verify-once: nothing to run; every lane the branch moved has a pass at its digest" \
            "or is quarantined (above)"
        exit 0
        ;;
    1) ;;
    3)
        exit 3
        ;;
    4)
        echo "verify-once: no lane is to run, and a lane is flaky at its digest (above): it passed" >&2
        echo "             and failed at these inputs, so it has no pass here; change its inputs" >&2
        exit 1
        ;;
    *)
        echo "verify-once: no plan was made (exit $plan_rc; the lines above say why)" >&2
        exit 2
        ;;
    esac
}

# A plan or a check runs nothing in the fleet: it derives nothing and is planned at HEAD as it is.
if [[ $plan_only -eq 1 || $check_only -eq 1 ]]; then
    plan_at_head
    if [[ $plan_only -eq 1 && -s "$work/ids" ]]; then
        # The expected time is a report from this machine's timings: it never refuses a plan.
        python3 -I scripts/lib/unit_times.py plan --set ci --tier "$tier" --ids "$(cat "$work/ids")" \
            || echo "verify-once: the expected time could not be read (above)" >&2
        lap "expected time"
        if [[ $narrow -eq 1 ]]; then
            python3 -I "$ledger" narrowings --base "$base" --head "$head" --ids "$(cat "$work/ids")" \
                || echo "verify-once: the tests the branch moves could not be read (above)" >&2
            lap "narrowings"
        fi
        if [[ $preflight -eq 1 ]]; then
            bash scripts/preflight-shapes.sh --plan --lanes "$(cat "$work/ids")" \
                || echo "verify-once: the compile shapes could not be planned (above)" >&2
            lap "shapes"
        fi
        keep_plan_time
        echo "verify-once: plan seconds: $spent" >&2
    fi
    [[ $plan_only -eq 1 ]] || keep_plan_time
    echo "verify-once: lanes are still to run (above); run \`bash scripts/verify-once.sh\`" >&2
    exit 1
fi
# What runs below is a red main carries, run again on its repair, and the landings behind it
# wait on it, so each bx call from here waits in the fleet's fair queue as landing work (bx RFC
# 0046, 4), the shapes' call too, which inherits it. A plan or a check, above, runs no bx and is
# charged nothing.
export BX_CLASS=land

# The derives of the landing (bx.toml `[land] derive`) whose outputs a build or a gate reads from
# the tree: the declaration's generated files and the code SCE writes under out/**. A tree that
# merged two branches is judged as the landing will hold it, so these run on it first: two
# branches' inputs can merge into inputs neither derived from (two feature lists into a feature
# model that leaves out/** stale), and a lane that read the generated files as merged would judge
# files no landing keeps (docs/design/generated-output-at-build.md, step 2). The filings of the
# landing (a round, an ABI revision, a test record) are not run: a verification tree numbers its
# pending ABI records as `abi_register.py generate` does, and files nothing.
derive_actions=(wz-config-write regen-codegen)

derive_first() {
    local missing
    missing="$(python3 -I -c 'import sys, tomllib
with open("bx.toml", "rb") as f:
    derive = tomllib.load(f).get("land", {}).get("derive", [])
print(" ".join(a for a in sys.argv[1:] if a not in derive))' "${derive_actions[@]}")" || {
        echo "verify-once: bx.toml's [land] derive could not be read (above)" >&2
        exit 2
    }
    if [[ -n "$missing" ]]; then
        echo "verify-once: $missing is no derive of the landing (bx.toml [land] derive); the tree" >&2
        echo "             would be judged with a derive the landing does not make" >&2
        exit 2
    fi
    find_bx
    # Each action is served from its key where a run kept it, as the landing serves it; the call
    # waits as landing work, the class exported above.
    "$bx_bin" --actions -- "${derive_actions[@]}" || {
        echo "verify-once: the landing's derives failed on this tree (above); no lane judges a" >&2
        echo "             tree the landing could not derive" >&2
        exit 1
    }
    python3 -I scripts/lib/abi_register.py generate || {
        echo "verify-once: the pending ABI records could not be numbered on this tree (above)" >&2
        exit 1
    }
    local derived=()
    mapfile -d '' -t derived < <(git ls-files -z --modified --deleted --others --exclude-standard)
    if [[ ${#derived[@]} -eq 0 ]]; then
        echo "verify-once: the landing's derives write nothing new on this tree"
        return
    fi
    git add -- "${derived[@]}"
    printf '%s\n' "chore(ci): Derive what the landing derives before the lanes" \
        | git commit -q -F - -- "${derived[@]}"
    echo "verify-once: committed what the landing's derives wrote (${#derived[@]} file(s)) as" \
        "$(git rev-parse --short HEAD); the lanes judge that commit"
}
derive_first
plan_at_head

if [[ -z "$bx_bin" ]]; then
    find_bx
fi

if [[ ! -s "$work/ids" ]]; then
    echo "verify-once: the plan named lanes to run but wrote no ids to $work/ids" >&2
    exit 2
fi
ids="$(cat "$work/ids")"

# The shapes compile in minutes and the lanes take hours: a compile or clippy error the shapes
# find is the lanes' first red, given before any lane runs. Only the lanes about to run are read.
held_rc=0
if [[ $preflight -eq 1 ]]; then
    preflight_rc=0
    bash scripts/preflight-shapes.sh --lanes "$ids" --held-out "$work/held" || preflight_rc=$?
    case "$preflight_rc" in
    0) ;;
    3)
        echo "verify-once: a build shape was not measured (above); the lanes build it themselves" >&2
        ;;
    1)
        if [[ $keep_going -eq 0 ]]; then
            echo "verify-once: a build shape of the lanes failed (above); no lane runs until it" >&2
            echo "             compiles (--keep-going runs the lanes it holds no shape of)" >&2
            exit 1
        fi
        # The lanes a failed shape holds would fail on it; the others are judged now, so the
        # repair re-runs only what it moves (docs/design/verify-incremental.md, 6).
        held="$(cat "$work/held" 2>/dev/null || true)"
        if [[ -z "$held" ]]; then
            echo "verify-once: a shape failed and no held lane was read (above); no lane runs" >&2
            exit 1
        fi
        ids="$(python3 -I "$ledger" without --ids "$ids" --held "$held")" || {
            echo "verify-once: the lanes the failed shapes hold could not be left out (above)" >&2
            exit 2
        }
        held_rc=1
        echo "verify-once: --keep-going: held $held; running the others" >&2
        if [[ -z "$ids" ]]; then
            echo "verify-once: every lane to run is held by a failed shape (above)" >&2
            exit 1
        fi
        ;;
    *)
        echo "verify-once: the build shapes could not be run (exit $preflight_rc, above): a refused" >&2
        echo "             plan or call is a fault to fix, not an unmeasured shape; no lane runs" >&2
        exit 2
        ;;
    esac
    lap "shapes"
fi
keep_plan_time
started="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
started_s=$SECONDS
echo "verify-once: running ${ids//,/ } in one \`bx --checks ci\` call"
bx_rc=0
units_args=(units --head "$head" --ids "$ids")
if [[ $narrow -eq 1 ]]; then
    units_args+=(--narrow-base "$base")
fi
# `--show-passing`: a passing lane's output is where its layers print the tests they ran
# (`test-sets ran:`) and the timings they took (`test-sets timed:`), judged and pended below.
"$bx_bin" --checks ci --show-passing --results "$work/results.jsonl" -- \
    python3 -I "$ledger" "${units_args[@]}" 2>&1 | tee "$work/bx.out" || bx_rc=$?
echo "verify-once: bx --checks ended $bx_rc after $(( (SECONDS - started_s + 59) / 60 )) min of lanes" \
    "($(( (SECONDS + 59) / 60 )) min in all, tier $tier); recording what it measured"

# The receipts keep bx's report as the run's log, and a pass whose tests it does not show whole (a
# block cut or lost, or no block of a layer with a guarded leg) is written as no verdict
# (`gate_ledger.py record`, `test_sets.unread_tests`): a pass is not run again, and nothing would
# compare those tests with the record.
# The receipts are written while HEAD is the commit the lanes ran on and the tree is clean, so
# before the pending records below are written and committed.
record_args=(record --mode "$mode" --head "$head" --started "$started"
    --results "$work/results.jsonl" --ids "$ids" --log "$work/bx.out")
# A narrowed run ran, of each lane it narrowed, only the tests the change moved: its receipts say
# so, and such a pass stands on a pass at the lane's digest at the merge base
# (`gate_ledger.py stood`, docs/design/test-fixtures.md, "Receipts").
if [[ $narrow -eq 1 ]]; then
    record_args+=(--narrow-base "$base")
fi
if [[ -n "$reason" ]]; then
    record_args+=(--reason "$reason")
fi
record_rc=0
python3 -I "$ledger" "${record_args[@]}" || record_rc=$?

# The tests each layer ran are judged here against its record, which no lane reads (a test gone
# with no row in deploy/test-sets/removed.toml is red), and what grew and went becomes pending
# files under deploy/test-sets/pending/, committed whatever the verdicts, since a lane that passed
# is not run again; the landing checks and files them (the `test-sets` action of bx.toml,
# scripts/lib/test_sets.py).
pend_rc=0
if [[ $narrow -eq 1 ]]; then
    # A narrowed leg prints no names for its layer's record (`test_legs.py --narrow`), so the
    # record is compared and pended by a whole run alone.
    echo "verify-once: a narrowed run pends no test record; a whole run of the lanes does"
else
    python3 -I scripts/lib/test_sets.py --pend --log "$work/bx.out" --pending deploy/test-sets/pending \
        || pend_rc=$?
fi
if [[ -n "$(git status --porcelain -- deploy/test-sets/pending)" ]]; then
    git add -- deploy/test-sets/pending
    printf '%s\n' "chore(ci): Pend the tests and timings the verified lanes printed" \
        | git commit -q -F - -- deploy/test-sets/pending
    echo "verify-once: committed the pending test records as $(git rev-parse --short HEAD);" \
        "the landing files them"
fi
if [[ $pend_rc -ne 0 ]]; then
    echo "verify-once: a layer's tests disagree with its record (above): add the row the line" >&2
    echo "             names to deploy/test-sets/removed.toml, or restore the test" >&2
fi

if [[ $record_rc -ne 0 ]]; then
    echo "verify-once: a lane failed, was not measured or was refused (above); repair it and run" >&2
    echo "             \`bash scripts/verify-once.sh --only-red\`" >&2
    exit 1
fi
if [[ -s "$work/flaky" ]]; then
    echo "verify-once: the lanes that ran passed, and $(tr ',' ' ' <"$work/flaky") is flaky at its" >&2
    echo "             digest (above): it passed and failed at these inputs; change its inputs" >&2
    exit 1
fi
if [[ $pend_rc -ne 0 ]]; then
    exit 1
fi
if [[ $held_rc -ne 0 ]]; then
    echo "verify-once: the lanes that ran passed; $held wait for a failed shape (above)" >&2
    exit 1
fi
echo "verify-once: every lane the branch moved has a pass at its digest or is quarantined (above)"
