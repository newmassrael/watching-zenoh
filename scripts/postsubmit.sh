#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The postsubmit tier: every lane of a new tip of main, judged once, by digest.
#
#   bash scripts/postsubmit.sh             judge the tip of origin/main, unless it has a record
#   bash scripts/postsubmit.sh --plan      print what a run would judge at the tip; run nothing
#   bash scripts/postsubmit.sh --again     judge the tip again although it has a record
#   bash scripts/postsubmit.sh --only <ids>  judge these units of the newest tip and no other
#   --outcomes <file>                      with --only: write each unit's outcome there, as JSON
#   --tip <ref>                            judge this commit instead of origin/main's tip
#   --depth <n>                            landings walked back for a red lane's last pass (40)
#
# ## What it judges
#
# The D and E lanes of G(tip) (`scripts/lib/lane_digest.py`), both tiers: a presubmit lane the
# author ran at the same inputs is inherited from its receipt, so only what no run judged at its
# digest runs. An S lane whose digest holds no sample runs as its declared sample (`sample` in
# scripts/lib/lanes.toml): that many runs, a pass when enough of them pass. A sample that passed
# at another tip is not reused here (RFC 0001, 5.5); the lane is deferred. The units run in the
# fleet as `scripts/verify-once.sh` runs them, one
# `bx --checks ci` call, and each lane's receipt goes to the clone's store, with the call's log kept
# beside it (`scripts/lib/postsubmit.py`, whose docstring says what each step decides). A tip is
# judged once: its record says so to the next run, from any worktree of the clone.
#
# `--only <id>[,<id>...]` judges the units named, every part of a parted lane by the lane's id, at
# the tip of origin/main it fetched, and no commit but that: it keeps their receipts, which a run
# of the whole tip then inherits, and writes neither the tip's record nor what the sheriff keeps
# of one. The parts of one lane are verdicts of their own, so a red part leaves the others theirs.
# bx writes the commit out itself (`bx --checks --at`), so this runs in any checkout, on a branch or
# with work in it, and moves nothing: `scripts/lib/postsubmit_forms.py` runs it after each landing.
#
# A lane that fails at the tip, and that no tip before confirmed red, is confirmed once at the same
# digest, as bx's landing queue confirms a failure (`bx --checks --unit --confirm`, bx RFC 0083, 4.6): a pass then makes it
# flaky, recorded with both runs' logs and machines and printed, and the tip exits 3; a second
# fail on the machine of the first is said as red (same host) (`postsubmit.py`, "Flakes").
# A lane newly red at the tip is then attributed: the landings since its last pass that moved its
# inputs are bisected, the lane alone run at each step, and the first landing that turns it red is
# written as the files of the round that will repay it, with the `scripts/land.sh` line that
# files them beside the fix (`postsubmit.py`, "Finding the culprit"). Nothing is reverted.
#
# ## The sheriff
#
# In the one clone marked `git config wz.postsubmit-sheriff true`, a tip with a red unit that
# main's `deploy/red-lanes.json` has no row of gets one (`postsubmit.py rows`: its digest, the
# first tip it failed at, the culprit's Change-Id when the search named one), committed on the tip
# and landed through `scripts/land.sh`; from then on gate 0t closes the queue to the landings
# that move that unit. A row goes when the unit passes at a tip that carries a commit saying
# `Repays: <unit>`, and no other way. At a tip where the API twin's lane (Layer C1tw) passed,
# the same commit carries the size ledger's job ceilings lowered to its reading
# (docs/design/api-twin-reading-per-landing.md). The same clone pends the names the tip's layers ran,
# from the logs its receipts keep (`test_sets.py --pend-kept`), in a landing of their own, so a
# layer's test record fills from the tier's runs with no one to remember it (`keep_tests`). Any
# other clone judges and writes no row.
#
# ## The images of each landing
#
# After a tip is judged, every clone reads the four images a landing is judged by (nostd, pdef, api
# and the all-doors DLL) at each landing since the last one read, against the landing's first parent,
# and keeps the record under the landing's directory of the store (`keep_sizes`,
# `scripts/lib/landing_size.py`, docs/design/size-per-landing.md). The size lane (Layer C1ls) runs
# at a commit whose digest holds no pass; one that holds one hands its kept log back and builds
# nothing. `python3 scripts/lib/landing_size.py show --landing <commit>` prints a record again.
#
# Then it measures the tip (`keep_measures`, `scripts/lib/measure_tier.py`): the explanation of the
# cases zenoh-pico is compared in, built with the pinned C compiler, the verdict of each entity's
# holders and the image entity by entity, each kept in the store by what it read, so a tip whose
# code did not move measures nothing. `python3 scripts/lib/measure_tier.py show --rev <tip>` prints
# the tip's line against the main tip measured before it; a session measures its own tip with
# `python3 scripts/lib/measure_tier.py run --verdict`, which writes the same receipts.
#
# ## The forms of main
#
# Every clone then compiles some of main's forms (`scripts/lib/postsubmit_forms.py`): the red, the ones a
# landing asked for and the longest unanswered. scripts/land.sh starts the same turn after a submission.
# The sheriff's clone keeps a row of each red form.
#
# ## Where it runs
#
# In a worktree of its own, with a detached HEAD (but for `--only`, above): it checks out the
# commit it judges, because a receipt binds to the committed bytes bx was sent. A checkout on a
# branch is refused, so a session's working branch is never moved under it. Make one once:
#
#   bx-wt new postsubmit --base origin/main && git -C <it> switch --detach
#
# The submodules follow each commit through `bx-wt submodules --owned`, the way bx's landing
# queue moves its candidates: from the main checkout's repositories, with the files linked to the
# machine's store. A plain `git submodule update` would write over those links.
#
# ## What starts it
#
# Nothing in the landing queue yet: bx's `[land]` declares no step after a landing (bx RFC 0024,
# 4.11), and an integrator's clone does not share this clone's receipt store. It is idempotent per
# tip, so the main session runs it after each landing (`scripts/land.sh --wait <item>` says
# when one landed), and a run with nothing new says so and runs nothing.
#
# Exit codes: 0 every lane passed at the tip; 1 a lane is red or was not measured, or (--plan)
# lanes are still to judge; 2 usage, a checkout this cannot use, no bx, or a plan that could not
# be made; 3 no lane is red and a lane is flaky.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

tool="scripts/lib/postsubmit.py"
tip_ref="origin/main"
plan_only=0
again=0
depth=40
units_only=""
outcomes=""

usage() {
    sed -n '5,13p' "$0" | sed 's/^# \{0,1\}//'
}
while [[ $# -gt 0 ]]; do
    case "$1" in
    --tip)
        [[ $# -ge 2 && -n "$2" ]] || { echo "postsubmit: --tip needs a ref" >&2; exit 2; }
        tip_ref="$2"
        shift 2
        ;;
    --only)
        [[ $# -ge 2 && -n "$2" ]] || { echo "postsubmit: --only needs the ids of units" >&2; exit 2; }
        units_only="$2"
        shift 2
        ;;
    --outcomes)
        [[ $# -ge 2 && -n "$2" ]] || { echo "postsubmit: --outcomes needs a file" >&2; exit 2; }
        outcomes="$2"
        shift 2
        ;;
    --plan)
        plan_only=1
        shift
        ;;
    --depth)
        [[ $# -ge 2 && "$2" =~ ^[1-9][0-9]*$ ]] || { echo "postsubmit: --depth needs a count" >&2; exit 2; }
        depth="$2"
        shift 2
        ;;
    --again)
        again=1
        shift
        ;;
    -h | --help)
        usage
        exit 0
        ;;
    *)
        echo "postsubmit: unknown argument \`$1\`" >&2
        usage >&2
        exit 2
        ;;
    esac
done

if [[ -n "$units_only" && "$tip_ref" != origin/main ]]; then
    echo "postsubmit: --only judges the newest tip of main; it takes no --tip" >&2
    exit 2
fi
if [[ -n "$outcomes" && -z "$units_only" ]]; then
    echo "postsubmit: --outcomes says the outcomes of the units --only names; a whole tip has a record" >&2
    exit 2
fi
# What plan and close are given beside the tip.
unit_args=()
[[ -z "$units_only" ]] || unit_args=(--only "$units_only")

# Into FETCH_HEAD alone: a remote-tracking ref is every worktree's, and two fetches that move it race.
if [[ "$tip_ref" == origin/* ]]; then
    if git fetch -q --refmap= origin "${tip_ref#origin/}" 2>/dev/null; then
        tip_ref="$(git rev-parse --verify 'FETCH_HEAD^{commit}')"
    elif [[ -n "$units_only" ]]; then
        echo "postsubmit: could not fetch $tip_ref, so which tip is the newest is not known; nothing is judged" >&2
        exit 2
    else
        echo "postsubmit: could not fetch $tip_ref; it is judged as it is here" >&2
    fi
fi
if ! tip="$(git rev-parse --verify --quiet "$tip_ref^{commit}")"; then
    echo "postsubmit: $tip_ref names no commit" >&2
    exit 2
fi

if [[ $plan_only -eq 1 ]]; then
    plan_rc=0
    python3 -I "$tool" plan --head "$tip" "${unit_args[@]}" || plan_rc=$?
    case "$plan_rc" in
    0)
        echo "postsubmit: nothing to run at ${tip:0:12}; every lane has a verdict at its digest (above)"
        exit 0
        ;;
    1)
        exit 1
        ;;
    *)
        echo "postsubmit: no plan was made (exit $plan_rc; the lines above say why)" >&2
        exit 2
        ;;
    esac
fi

if [[ -n "$units_only" ]]; then
    :
elif branch="$(git symbolic-ref -q --short HEAD)"; then
    echo "postsubmit: HEAD is on branch $branch; run it in a checkout of its own with a detached" >&2
    echo "            HEAD (see the header of scripts/postsubmit.sh): it checks out what it judges" >&2
    exit 2
elif [[ -n "$(git status --porcelain)" ]]; then
    echo "postsubmit: the checkout is dirty or has untracked files; a receipt binds to committed" >&2
    echo "            bytes, and checking out the tip would carry them along" >&2
    git status --short >&2
    exit 2
fi

if [[ $again -eq 0 && -z "$units_only" ]]; then
    show_rc=0
    python3 -I "$tool" show --head "$tip" || show_rc=$?
    case "$show_rc" in
    0 | 1 | 3)
        echo "postsubmit: ${tip:0:12} was judged already (above); --again judges it again"
        exit "$show_rc"
        ;;
    4) ;;
    *)
        echo "postsubmit: the record of ${tip:0:12} could not be read (exit $show_rc)" >&2
        exit 2
        ;;
    esac
fi

bx_bin="$(command -v bx || true)"
if [[ -z "$bx_bin" && -x "$HOME/.local/bin/bx" ]]; then
    bx_bin="$HOME/.local/bin/bx"
fi
if [[ -z "$bx_bin" ]]; then
    echo "postsubmit: no bx on PATH or at ~/.local/bin/bx; the lanes run in the fleet through it" >&2
    exit 2
fi
bxwt_bin="$(command -v bx-wt || true)"
if [[ -z "$bxwt_bin" && -x "$HOME/.local/bin/bx-wt" ]]; then
    bxwt_bin="$HOME/.local/bin/bx-wt"
fi
if [[ -z "$bxwt_bin" && -z "$units_only" ]]; then
    echo "postsubmit: no bx-wt on PATH or at ~/.local/bin/bx-wt; it moves the submodules with each commit" >&2
    exit 2
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The checkout at <commit>, its submodules at the commits it records: bx sends both. Nothing for the
# units of --only, whose commit bx writes out itself.
checkout() {
    [[ -z "$units_only" ]] || return 0
    git checkout -q --detach "$1"
    "$bxwt_bin" submodules --owned "$repo_root" >/dev/null
}

# run_units <commit> <ids> <mode> <label> [<observed> [<kind>]]: the lanes <ids> at <commit>
# (checked out) in one `bx --checks ci` call, an S lane as the runs of its sample, each recorded
# with the call's log; the record's exit status. Mode confirm judges one lane that failed as a
# confirmation (bx RFC 0083, 4.6): its key alone, no kept verdict looked up or kept, and with the
# first run's observation (<observed>, when bx observed one) bx blocks the key when it passes now.
# An S lane (<kind> sample) is confirmed by a second sample, whose runs are units of their own.
run_units() {
    local commit="$1" ids="$2" mode="$3" label="$4" observed="${5:-}" kind="${6:-unit}" started bx_rc record_rc
    local only=()
    [[ -z "$units_only" ]] || only=(--at "$commit")
    if [[ "$mode" == confirm && "$kind" != sample ]]; then
        only+=(--unit "$ids")
        [[ -z "$observed" ]] || only+=(--confirm "$observed")
    fi
    started="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "postsubmit: running ${ids//,/ } at ${commit:0:12} in one \`bx --checks ci\` call ($mode)"
    set +e
    # --show-passing: a passing lane's output holds the tests its layer ran, without which its
    # receipt is no verdict (gate_ledger.py record).
    "$bx_bin" --checks ci "${only[@]}" --show-passing --results "$work/results-$label.jsonl" -- \
        python3 -I "$tool" units --head "$commit" --ids "$ids" 2>&1 \
        | tee "$work/bx-$label.log"
    bx_rc=${PIPESTATUS[0]}
    set -e
    echo "postsubmit: bx --checks ended $bx_rc; recording what it measured"
    record_rc=0
    python3 -I "$tool" record --head "$commit" --mode "$mode" --ids "$ids" --started "$started" \
        --results "$work/results-$label.jsonl" --log "$work/bx-$label.log" || record_rc=$?
    return "$record_rc"
}

checkout "$tip"
plan_rc=0
python3 -I "$tool" plan --head "$tip" "${unit_args[@]}" --ids-out "$work/ids" || plan_rc=$?
case "$plan_rc" in
0) ;;
1)
    if [[ ! -s "$work/ids" ]]; then
        echo "postsubmit: the plan named lanes to run but wrote no ids to $work/ids" >&2
        exit 2
    fi
    run_units "$tip" "$(cat "$work/ids")" postsubmit tip || true
    retry_rc=0
    python3 -I "$tool" retry --head "$tip" --ids "$(cat "$work/ids")" \
        --results "$work/results-tip.jsonl" --out "$work/again" || retry_rc=$?
    if [[ $retry_rc -ne 0 ]]; then
        echo "postsubmit: what failed once could not be read (exit $retry_rc); nothing is run again" >&2
    else
        while IFS=$'\t' read -r lane kind observed; do
            [[ -n "$lane" ]] || continue
            run_units "$tip" "$lane" confirm "confirm-${lane//[^A-Za-z0-9_.-]/_}" "$observed" "$kind" || true
        done < "$work/again"
    fi
    ;;
*)
    echo "postsubmit: no plan was made (exit $plan_rc; the lines above say why)" >&2
    exit 2
    ;;
esac

# find_culprit <lane>: the culprit search of a lane red at the tip, judging each landing it asks
# for; 0 when it named one. A landing judged and still without a verdict (the run was not
# measured) ends the search rather than asking for it again.
find_culprit() {
    local lane="$1" asked=" " next rc
    while true; do
        rc=0
        python3 -I "$tool" culprit --lane "$lane" --tip "$tip" --depth "$depth" \
            --next-out "$work/next" || rc=$?
        case "$rc" in
        0)
            return 0
            ;;
        5)
            next="$(cat "$work/next")"
            if [[ "$asked" == *" $next "* ]]; then
                echo "postsubmit: $lane was run at ${next:0:12} and has no verdict there; the search stops" >&2
                return 1
            fi
            asked+="$next "
            checkout "$next"
            run_units "$next" "$lane" bisect "bisect-${next:0:12}" || true
            ;;
        *)
            return 1
            ;;
        esac
    done
}

# keep_ceilings: in the sheriff's clone, the size ledger's job ceilings lowered to the reading of
# the twin's lane where it passed at the tip (`postsubmit.py ceilings`); 0 when it wrote the
# ledger. The reading is a line of the unit's log, which bx keeps with its pass and hands back to
# --show-passing for that one unit, running nothing when it holds the pass (bx RFC 0020).
keep_ceilings() {
    local ledger_file="deploy/size_ledger.json" lane ceil_rc=0
    lane="$(python3 -I "$tool" ceilings --head "$tip")" || return 1
    set +e
    "$bx_bin" --checks ci --show-passing --results "$work/results-twin.jsonl" -- \
        python3 -I "$tool" units --head "$tip" --ids "$lane" >"$work/twin.log" 2>&1
    set -e
    python3 -I "$tool" ceilings --head "$tip" --log "$work/twin.log" --write "$ledger_file" \
        || ceil_rc=$?
    case "$ceil_rc" in
    10)
        return 0
        ;;
    0 | 7 | 8)
        return 1
        ;;
    *)
        echo "postsubmit: the ceilings could not be read or written (exit $ceil_rc)" >&2
        git checkout -q -- "$ledger_file"
        return 1
        ;;
    esac
}

# keep_rows: the rows of deploy/red-lanes.json the tip's record and main's forms ask for and the
# ceilings keep_ceilings lowers, written, committed on the tip in one commit and landed, in the
# sheriff's clone; nothing in any other (`postsubmit.py rows`, `ceilings`, `postsubmit_forms.py --rows`).
keep_rows() {
    local rows_rc=0 file="deploy/red-lanes.json" ledger_file="deploy/size_ledger.json"
    local kept=()
    python3 -I "$tool" rows --head "$tip" --write "$file" || rows_rc=$?
    case "$rows_rc" in
    0) ;;
    # Another clone than the sheriff's writes no row.
    7) return 0 ;;
    10)
        kept+=("$file")
        ;;
    *)
        echo "postsubmit: the red rows could not be read or written (exit $rows_rc)" >&2
        git checkout -q -- "$file"
        return 1
        ;;
    esac
    local forms_rc=0
    python3 -I scripts/lib/postsubmit_forms.py --rows "$file" || forms_rc=$?
    case "$forms_rc" in
    0) ;;
    10)
        [[ " ${kept[*]} " == *" $file "* ]] || kept+=("$file")
        ;;
    *)
        echo "postsubmit: the rows of main's forms could not be read or written (exit $forms_rc)" >&2
        ;;
    esac
    if keep_ceilings; then
        kept+=("$ledger_file")
    fi
    [[ ${#kept[@]} -gt 0 ]] || return 0
    if ! printf '%s\n' "chore(postsubmit): Keep what the tier judged at ${tip:0:12}" "" \
        "- red rows and lowered job ceilings the sheriff wrote at the tip" \
        | git commit -q -F - -- "${kept[@]}"; then
        echo "postsubmit: the commit of the red rows and ceilings was refused" >&2
        git checkout -q -- "${kept[@]}"
        return 1
    fi
    bash scripts/land.sh --commit "$(git rev-parse HEAD)"
}

# keep_tests: the names the tip's layers ran, read from the logs the receipts of runs at the tip
# keep (`test_sets.py --pend-kept`), pended, committed on the tip and landed, where the queue's
# test-sets action files them into the records, in the sheriff's clone. A landing of its own: a
# record the landing refuses (a test gone with no removed row) holds no red row back.
keep_tests() {
    local pending="deploy/test-sets/pending" pend_rc=0
    [[ "$(git config --bool wz.postsubmit-sheriff 2>/dev/null)" == true ]] || return 0
    python3 -I scripts/lib/test_sets.py --pend-kept "$tip" --pending "$pending" || pend_rc=$?
    if [[ $pend_rc -ne 0 ]]; then
        echo "postsubmit: the tests run at ${tip:0:12} disagree with their records or were not kept" \
            "(exit $pend_rc, above)" >&2
    fi
    [[ -n "$(git status --porcelain -- "$pending")" ]] || return "$pend_rc"
    git add -- "$pending"
    if ! printf '%s\n' "chore(postsubmit): Pend the tests the tier ran at ${tip:0:12}" "" \
        "- names and timings the tip's lanes printed, read from the kept logs" \
        | git commit -q -F - -- "$pending"; then
        echo "postsubmit: the commit of the pending test records was refused" >&2
        git reset -q -- "$pending"
        git clean -fdq -- "$pending"
        return 1
    fi
    bash scripts/land.sh --commit "$(git rev-parse HEAD)"
}

# keep_sizes: the four images of each landing since the last one read, against its first parent,
# kept beside the tip's records (`landing_size.py`, docs/design/size-per-landing.md). The plan names
# one commit per digest of the size lane: bx hands back the log of a pass the store holds (show), or
# the lane runs there alone, recorded in the mode `reading` (run). Every clone keeps it; nothing is
# written in the tree, and the checkout is back at the tip after it.
keep_sizes() {
    local sizes="scripts/lib/landing_size.py" lane plan_rc=0 line commit digest how
    local reads=()
    lane="$(python3 -I "$sizes" plan --tip "$tip" --reads-out "$work/size-reads" \
        --plan-out "$work/size-plan.json")" || plan_rc=$?
    case "$plan_rc" in
    0) ;;
    7) return 0 ;;
    *)
        echo "postsubmit: the landings to read the images of could not be planned (exit $plan_rc)" >&2
        return 1
        ;;
    esac
    # Read whole before the first run: what a run starts must not read the plan's lines.
    mapfile -t reads <"$work/size-reads"
    for line in "${reads[@]}"; do
        IFS=$'\t' read -r commit digest how <<<"$line"
        [[ -n "$commit" ]] || continue
        [[ "$(git rev-parse HEAD)" == "$commit" ]] || checkout "$commit"
        if [[ "$how" == run ]]; then
            run_units "$commit" "$lane" reading "size-$digest" || true
        else
            set +e
            "$bx_bin" --checks ci --show-passing --results "$work/results-size-$digest.jsonl" -- \
                python3 -I "$tool" units --head "$commit" --ids "$lane" >"$work/bx-size-$digest.log" 2>&1
            set -e
        fi
    done
    [[ "$(git rev-parse HEAD)" == "$tip" ]] || checkout "$tip"
    python3 -I "$sizes" record --plan "$work/size-plan.json" --logs "$work"
}

# keep_measures: what the tip's images measure (scripts/lib/measure_tier.py): the explanation of the
# cases zenoh-pico is compared in, built in the fleet with the pinned C compiler, the verdict of each
# entity's holders and the image entity by entity, each kept in the clone's receipt store by what it
# read, so a tip whose code did not move inherits all three and runs nothing; it prints the tip's line
# against the main tip measured before it. Every clone keeps it; nothing is written in the tree.
keep_measures() {
    [[ "$(git rev-parse HEAD)" == "$tip" ]] || checkout "$tip"
    python3 -I scripts/lib/measure_tier.py run --tip "$tip"
}

# keep_judged: the images of the landings the tip brought and what they measure, read in every
# clone, and what the sheriff's clone keeps of a judged tip; nothing of a run over some units, which
# judges no tip.
keep_judged() {
    [[ -z "$units_only" ]] || return 0
    keep_sizes || echo "postsubmit: the images of the landings up to ${tip:0:12} were not all read (above)" >&2
    keep_measures || echo "postsubmit: what the images of ${tip:0:12} measure was not all measured (above)" >&2
    python3 -I scripts/lib/postsubmit_forms.py --ask || echo "postsubmit: main's forms got no answer (above)" >&2
    keep_rows || echo "postsubmit: the red rows of ${tip:0:12} did not land (above)" >&2
    keep_tests || echo "postsubmit: the test records of ${tip:0:12} did not land (above)" >&2
}

close_rc=0
[[ -z "$outcomes" ]] || unit_args+=(--outcomes-out "$outcomes")
python3 -I "$tool" close --head "$tip" "${unit_args[@]}" --red-out "$work/red" || close_rc=$?
case "$close_rc" in
0)
    keep_judged
    echo "postsubmit: every lane passed at ${tip:0:12}${units_only:+, of $units_only}"
    exit 0
    ;;
3)
    keep_judged
    echo "postsubmit: no lane is red at ${tip:0:12}, and a lane is flaky (above)" >&2
    exit 3
    ;;
1) ;;
*)
    echo "postsubmit: the tip's outcome could not be read (exit $close_rc)" >&2
    exit 2
    ;;
esac
if [[ -s "$work/red" ]]; then
    # The file holds no newline, so read ends at end of file with status 1 and the words read.
    IFS=, read -ra red_lanes < "$work/red" || true
    for lane in "${red_lanes[@]}"; do
        echo "postsubmit: finding the landing that turned $lane red"
        find_culprit "$lane" || echo "postsubmit: no culprit named for $lane (above)" >&2
    done
    checkout "$tip"
    keep_judged
fi
echo "postsubmit: a lane is red or unmeasured at ${tip:0:12} (above)" >&2
exit 1
