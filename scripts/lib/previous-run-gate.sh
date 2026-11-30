# shellcheck shell=bash
# The PREVIOUS hosted run's verdict, read by a program instead of by a person.
#
# R311y765 (N70). This repository's operating rule is "push and continue;
# read the previous run at the START of the next round, and pay a red off as its
# own round". The rule is right — waiting on hosted CI cost whole rounds of
# wall-clock — but its enforcement was a human step, and R311y764 measured that
# step failing three times in a row: Layer A4 was red on `1808ba7f`, `8f19661e`
# and `6f689628`, three consecutive pushes, and no round attributed it.
#
# R311y764 closed the A4 case with a local gate (pre-push gate 2b). That fixes
# ONE lane. The half it does not reach is the whole reason the rule exists: the
# feature-subset matrix, Layers F / G / Q / Z / B2 and every other hosted-only
# lane are DELIBERATELY not mirrored locally (policy R311y386), so for them a
# human read is not merely the first detector — it is the only one.
#
# So this reads it. Not by waiting, which the owner ruled out explicitly, but at
# the next push: the moment the round-start read should already have happened.
#
# ## Why an acknowledgement rather than a refusal
#
# A gate that simply refused while the previous run is red would make the FIX
# unpushable, which is the one push that must always work. A row in
# `docs/hosted-red-acks.md` that the pushed range adds, naming the run, is the
# escape, and its shape is the point: the id can only be supplied by someone who
# looked, it is specific to THAT run, and a row of an earlier push cannot cover
# the next red silently. The gate does the reading — it prints the failed jobs
# and steps — and then requires the reader to say so. The saying is in the commit
# and not in the pusher's environment so that whatever pushes for the author, a
# queue integrator included, reaches the same verdict (`hosted_red_ack.py`).
#
# ## What it does NOT do
#
# It never blocks on a run that is still going. `in_progress` / `queued` is
# reported and passed, because "do not wait for CI" is the standing rule this
# gate exists to make safe, not to reverse. The cost is stated rather than
# hidden: a red is caught at the NEXT push rather than at the one that caused
# it, exactly as the round-start read would have caught it.
#
# ## A cancelled predecessor is expected, and it is not a verdict
#
# ci.yml groups by ref and never cancels a run in flight (owner decision,
# 2026-10-01). A push that arrives while one run executes and another waits
# REPLACES the waiting one, and the replaced run ends `cancelled` having
# executed no job. So a `cancelled` run for the commit being replaced is the
# ordinary result of a burst, not an anomaly: it is stepped over and the gate
# looks further back for a run that graded something, exactly as it does for a
# pending one. It is never read as green. When nothing on the history has
# graded anything the gate says so and passes, the same trade the pending arm
# already makes; it does not refuse a push over a run that measured nothing.
#
# ## But only a run whose JOBS say it was replaced (open-debt item 944)
#
# A job that started and ran into its `timeout-minutes` also ends the run
# `cancelled`, and so does a run in which jobs failed and others then timed out
# (run 43058242762). `hosted_cancelled_kind.py` reads each cancelled run by its
# jobs before this gate classifies it: never started is still a replacement,
# started and past its limit is `timed_out` (red), a failed job is `failure`
# (red), a run stopped part way is `cancelled_after_start` (amber), and a run
# whose jobs could not be read is `cancelled_unread`, announced as a reading
# that did not happen and never stepped over as a replacement.

# Grade the newest FINISHED run on the history of one commit, for the arms that
# cannot grade that commit's own run: it has not finished, or it was cancelled
# and graded nothing. R2639 (carry N70): "not graded" must not be the last
# word, or a red hides behind the queue.
#
# $1 — the commit whose history to search.
# $2 — caller name, for the messages.
# $3 — what stopped the commit's own run from grading: `pending` or `cancelled`.
#
# Returns 0 to proceed (green, nothing finished, or the search could not run)
# and 1 when a RED or AMBER run was found, having set `kind`, `rest` and
# `graded_sha` in the CALLER for the shared refusal. Those three are the
# caller's `local`s on purpose: bash scopes them dynamically, and the refusal
# below the case statement reads them.
_wz_grade_earlier() {
    local sha="$1"
    local context="$2"
    local why="$3"
    local anc_file fallback fb_kind runs answer backlog pushes nruns scope
    anc_file="$(mktemp)"
    if git rev-list --max-count=400 "$sha" > "$anc_file" 2>/dev/null \
        && runs="$(gh run list --limit 40 \
            --json databaseId,status,conclusion,workflowName,headSha,createdAt \
            2>/dev/null)" \
        && [[ -n "$runs" ]]; then
        answer="$(printf '%s' "$runs" | python3 \
            scripts/lib/newest_completed_ancestor_run.py \
            --ancestors-file "$anc_file" --resolve-cancelled --backlog 2>/dev/null)"
    else
        answer=""
    fi
    rm -f "$anc_file"
    fallback="${answer%%$'\n'*}"
    backlog=""
    if [[ "$answer" == *$'\n'BACKLOG$'\t'* ]]; then
        backlog="${answer#*$'\n'}"
    fi
    # Open-debt item 670: the length of the history no verdict has reached,
    # printed every time this arm runs. A refusal threshold on it is the
    # owner's decision; until one is made it is a measurement, not a gate.
    if [[ -n "$backlog" ]]; then
        pushes="$(printf '%s' "$backlog" | cut -f2)"
        nruns="$(printf '%s' "$backlog" | cut -f3)"
        scope="$(printf '%s' "$backlog" | cut -f4)"
        if [[ "$scope" == "whole-window" ]]; then
            echo "          unverified backlog: at least $pushes push(es), $nruns run(s) on this"
            echo "          history; none of the 40 runs read has graded anything."
        else
            echo "          unverified backlog: $pushes push(es), $nruns run(s) on this history"
            echo "          since the newest run that graded something."
        fi
    else
        echo "          unverified backlog: NOT MEASURED (no gh, no python3, or an" >&2
        echo "          unreadable payload)." >&2
    fi
    fb_kind="${fallback%%$'\t'*}"
    case "$fb_kind" in
        GREEN)
            echo "          the newest FINISHED run on this history was green (run ${fallback#*$'\t'})."
            return 0
            ;;
        RED|AMBER)
            # Fall through to the shared refusal, naming the run that actually
            # graded something.
            kind="$fb_kind"
            rest="${fallback#*$'\t'}"
            graded_sha="$(printf '%s' "$rest" | cut -f4)"
            echo "" >&2
            echo "$context: the $why run above hides an EARLIER verdict on this history." >&2
            return 1
            ;;
        NONE)
            echo "          NOTHING on this history has finished (${fallback#*$'\t'} run(s) seen)," >&2
            echo "          so this gate measured nothing — that is not the same as no red." >&2
            return 0
            ;;
        UNREAD)
            echo "          run $(printf '%s' "$fallback" | cut -f2) ended cancelled and its jobs" >&2
            echo "          could not be read ($(printf '%s' "$fallback" | cut -f3-))," >&2
            echo "          so whether it timed out is unknown; the earlier-verdict" >&2
            echo "          fallback did NOT run past it." >&2
            return 0
            ;;
        *)
            echo "          the earlier-verdict fallback did NOT run (no gh, no python3," >&2
            echo "          or an unreadable payload); only the $why line above is known." >&2
            return 0
            ;;
    esac
}

# Read the hosted verdict for one commit.
#
# $1 — the commit sha whose run to grade (the tip being replaced).
# $2 — caller name, for the messages.
# $3 — the range being pushed (`<base>..<tip>`), where an acknowledgement row is
#      read from. Empty means no range is known and nothing can acknowledge a red.
#
# $4 — `which` to ASK rather than judge (open-debt item 772): the run that a
#      refusal would name is recorded in `_WZ_PREVIOUS_RUN_WHICH` and nothing is
#      refused, so a round can read that run and write its acknowledgement row
#      BEFORE it pushes. The same derivation answers both, so the answer cannot
#      drift from the verdict.
#
# Returns 0 to proceed, 1 to refuse. A verdict it cannot obtain is announced as
# NOT RUN and returns 0 — the same trade gate 0 already makes for an unbounded
# nda-scan range, and for the same reason: `gh` is not a declared prerequisite
# of a clone of this repository, and a network hiccup must not make pushing
# impossible. It must never print a green line for a check that did not happen.
_WZ_PREVIOUS_RUN_WHICH=""
wz_previous_run_gate() {
    local sha="$1"
    local context="$2"
    local range="${3:-}"
    local mode="${4:-}"
    _WZ_PREVIOUS_RUN_WHICH=""

    if [[ -z "$sha" ]]; then
        echo "$context: no previous commit to grade (new ref); hosted-verdict gate did NOT run." >&2
        return 0
    fi
    if ! command -v gh >/dev/null 2>&1; then
        echo "$context: \`gh\` is not on PATH — the hosted-verdict gate did NOT run." >&2
        echo "          A red in a hosted-only lane (matrix / F / G / Q / Z / B2) will" >&2
        echo "          reach origin unnoticed. Install gh, or read the run by hand." >&2
        return 0
    fi

    local runs
    if ! runs="$(gh run list --commit "$sha" --limit 20 \
        --json databaseId,status,conclusion,workflowName 2>/dev/null)"; then
        echo "$context: could not reach GitHub — the hosted-verdict gate did NOT run." >&2
        return 0
    fi
    if [[ -z "$runs" ]]; then
        echo "$context: gh returned nothing for ${sha:0:12}; the gate did NOT run." >&2
        return 0
    fi
    # Item 944: each `cancelled` run is read by its jobs before it is
    # classified below. A resolver that could not run at all leaves the words as
    # gh gave them, and says that a cancelled run is then read as replaced.
    local resolved
    if resolved="$(printf '%s' "$runs" \
        | python3 scripts/lib/hosted_cancelled_kind.py --resolve-runs 2>/dev/null)" \
        && [[ -n "$resolved" ]]; then
        runs="$resolved"
    else
        echo "$context: the job-level reading of cancelled runs did NOT run; a" >&2
        echo "          cancelled run below is read as replaced, which is not a verdict." >&2
    fi

    # THE CLASSIFICATION IS THE GATE, so it is written down once, here.
    #
    # `success` is the ONLY green. `cancelled` is the case this repository has
    # been burned by and the reason there are three buckets rather than two: it
    # is not a failure, and reading "not red" as "green" is how a run that never
    # graded anything passes for one that did.
    local verdict
    verdict="$(printf '%s' "$runs" | python3 -c '
import json, sys

try:
    runs = json.load(sys.stdin)
except ValueError:
    print("UNREADABLE\tgh returned something that is not JSON")
    raise SystemExit(0)

GREEN = {"success"}
RED = {"failure", "timed_out", "startup_failure"}

# AN EMPTY POPULATION IS NOT A PASS. gh run list answers an empty array for a
# commit hosted CI never saw, and the first draft of this fell through every
# bucket below and printed "was green" for it -- measured against a sha that
# does not exist. That is the most-repeated defect shape in this workspace,
# rebuilt inside the gate whose whole job is to catch it, so the count is
# checked before the loop. (No backticks and no apostrophes anywhere in this
# python: it is a single-quoted -c argument, so shellcheck reads a backtick as
# command substitution (SC2016) and an apostrophe as the closing quote
# (SC1011), and Layer 0 refuses both.)
if not runs:
    print("NORUN\tno hosted run exists for this commit")
    raise SystemExit(0)

pending, pending_ids, red, amber, cancelled, unread = [], [], [], [], [], []
for r in runs:
    name = r.get("workflowName") or "?"
    rid = r.get("databaseId")
    if r.get("status") != "completed":
        # The run-level word is carried for the message only. R2198 (item 545):
        # it covers a run whose jobs are finishing and one where not a job has
        # started with the SAME word, so the id travels with it and the KIND is
        # derived from the job list instead.
        pending.append("%s (%s) says %s" % (name, rid, r.get("status")))
        pending_ids.append(str(rid))
        continue
    c = r.get("conclusion")
    if c in GREEN:
        continue
    if c == "cancelled":
        # Set apart from the other non-green conclusions. The CI group never
        # cancels a run in flight but does replace a waiting one, so a cancelled
        # run is the ordinary result of a burst of pushes. It graded nothing:
        # it is stepped over, never counted as green.
        cancelled.append("%s (%s)" % (name, rid))
        continue
    if c == "cancelled_unread":
        # Item 944: a cancelled run whose jobs could not be read. Whether it
        # timed out is unknown, so it is neither a replacement nor a verdict.
        unread.append("%s (%s): %s" % (name, rid, r.get("cancelledDetail") or "?"))
        continue
    (red if c in RED else amber).append("%s\t%s\t%s" % (name, rid, c))

if red:
    print("RED\t" + "\t".join(red[:1]))
elif amber:
    # NOT a failure and NOT a pass: a conclusion that is neither success, a
    # failure, nor a cancellation (neutral, action_required, stale), or a
    # cancelled run whose jobs say it was stopped after it started. It graded
    # nothing conclusive, and it is not an ordinary result of this workflow.
    print("AMBER\t" + "\t".join(amber[:1]))
elif unread:
    print("UNREADABLE\tthe jobs of a cancelled run could not be read, so whether it timed out is unknown: " + "; ".join(unread))
elif pending:
    print("PENDING\t" + ",".join(pending_ids) + "\t" + "; ".join(pending))
elif cancelled:
    print("SUPERSEDED\t" + "; ".join(cancelled))
else:
    print("GREEN\t")
' 2>/dev/null)"

    if [[ -z "$verdict" ]]; then
        echo "$context: could not classify the hosted verdict; the gate did NOT run." >&2
        return 0
    fi

    # `graded_sha` is the commit the verdict below actually describes. It is the
    # pushed predecessor in the ordinary path, and the older commit the fallback
    # found when that predecessor had not finished — naming the wrong one would
    # send the reader to a commit whose run said nothing.
    local kind rest graded_sha
    graded_sha="$sha"
    kind="${verdict%%$'\t'*}"
    rest="${verdict#*$'\t'}"

    case "$kind" in
        GREEN)
            echo "$context: previous hosted run for ${sha:0:12} was green."
            return 0
            ;;
        PENDING)
            # NOT a wait. The standing rule is push-and-continue; this line
            # exists so the next push is the one that grades it.
            #
            # R2198 (open-debt item 545) — but it no longer says "still
            # running" on the strength of the run-level word. MEASURED
            # 2026-08-30: run 33293532416 called itself `queued` while seven
            # of its twenty jobs had already FINISHED, and a run where not one
            # job has started carries that same word. One word, two states, and
            # this sentence used to render both the same way. The KIND below is
            # derived from `--json jobs` by scripts/lib/hosted_pending_kind.py,
            # which refuses to read the run-level word at all.
            local pending_ids pending_text first_id jobs_json pending_kind
            pending_ids="${rest%%$'\t'*}"
            pending_text="${rest#*$'\t'}"
            first_id="${pending_ids%%,*}"
            echo "$context: previous hosted run for ${sha:0:12} has not finished ($pending_text)."
            # The classifier's EXIT STATUS decides, not its output. A command
            # substitution discards the status, and this file is sourced into a
            # `set -e` hook: a bare assignment from a failing classifier would
            # both swallow the refusal and kill the push. So the status is
            # branched on, and an UNCLASSIFIED payload lands in the announce
            # arm below rather than being printed as though it were a kind.
            pending_kind=""
            if [[ -n "$first_id" ]] \
                && jobs_json="$(gh run view "$first_id" --json jobs 2>/dev/null)" \
                && [[ -n "$jobs_json" ]]; then
                if pending_kind="$(printf '%s' "$jobs_json" \
                    | python3 scripts/lib/hosted_pending_kind.py --check 2>/dev/null)"; then
                    :
                else
                    pending_kind=""
                fi
            fi
            if [[ -n "$pending_kind" ]]; then
                echo "          run ${first_id}: ${pending_kind}"
            else
                # A kind that could not be derived is announced, never guessed.
                echo "          run ${first_id}: the pending KIND could not be derived" >&2
                echo "          (no gh / no python3 / unreadable jobs payload); the" >&2
                echo "          run-level word above does NOT distinguish a run that is" >&2
                echo "          progressing from one where no job has started." >&2
            fi
            echo "          Not waiting — it will be graded at the next push."
            # R2639 (carry N70) — BUT "not finished" must not be the last word.
            # MEASURED 2026-09-15: verdicts were arriving about eight hours
            # after their push, so every push found its predecessor pending and
            # this arm passed every time, while the last three runs that had
            # actually FINISHED were all red -- two of them on one defect,
            # unrecorded for eleven rounds. Passing on pending is right; taking
            # it as "no red" is what made the queue a hiding place. So when the
            # immediate predecessor has not finished, grade the newest run on
            # this history that HAS.
            if _wz_grade_earlier "$sha" "$context" pending; then
                return 0
            fi
            ;;
        SUPERSEDED)
            # The run for this commit ended `cancelled`: a later push replaced
            # it while it waited, which is what ci.yml's group does by design.
            # It executed nothing, so it says nothing about this commit, and it
            # is not green. Look for the newest run that graded something.
            echo "$context: the hosted run for ${sha:0:12} was cancelled ($rest)."
            echo "          A later push replaced it while it waited; it graded nothing."
            if _wz_grade_earlier "$sha" "$context" cancelled; then
                return 0
            fi
            ;;
        UNREADABLE|NORUN)
            # Announced, never green: this gate graded nothing about this
            # commit, and a line that reads like a pass is what the caller
            # would carry forward.
            echo "$context: $rest (${sha:0:12}) — the hosted-verdict gate did NOT run." >&2
            return 0
            ;;
    esac

    # RED or AMBER. Name the run, then show WHAT failed, so the acknowledgement
    # below is an informed one rather than a formality.
    local wf rid conclusion
    wf="$(printf '%s' "$rest" | cut -f1)"
    rid="$(printf '%s' "$rest" | cut -f2)"
    conclusion="$(printf '%s' "$rest" | cut -f3)"

    # Asked, not judged: name the run a refusal would name, and stop here.
    if [[ "$mode" == "which" ]]; then
        _WZ_PREVIOUS_RUN_WHICH="$rid"
        echo "$context: run $rid ($wf, $conclusion, commit ${graded_sha:0:12}) is the run"
        echo "          a push now has to acknowledge; read it before writing the row."
        return 0
    fi

    # The acknowledgement is a ROW in docs/hosted-red-acks.md that the range being
    # pushed adds, naming this run (scripts/lib/hosted_red_ack.py states the form).
    # It was an environment variable on the pushing process (WZ_ACK_RED) until
    # the push queue: a verdict that depends on the pusher's environment cannot be
    # reproduced by an integrator that runs this hook on a cherry-picked commit
    # and pushes for the author. The row is in the commit, so any process that
    # runs the hook over the commit reaches the same verdict; it is also what the
    # file always asked for (a row written BEFORE the push, not after it).
    #
    # Per push and per run, as the variable was: only a row ADDED in the range
    # counts, so a row from an earlier push covers nothing now, and each id is
    # matched whole. A row may name several runs, because the fallback above grades
    # the newest FINISHED run, a hook run takes tens of minutes and a deep queue
    # drains during it: the id this gate printed can be stale by the time the push
    # reaches it (measured while landing R2639), so the pusher names every run they
    # actually read in the row.
    #
    # And the row names EVERY JOB that failed in the run (2026-11-30), so a run that failed in
    # one more job than the run an earlier row acknowledged is not waved through by a row of the
    # same form: the new job is one the author names, having read it. The jobs are the run's own,
    # read here; a run whose jobs cannot be read is not acknowledged, since what the row has to
    # name is then unknown.
    local failed_jobs_text
    local -a ack_jobs=()
    if failed_jobs_text="$(gh run view "$rid" --json jobs 2>/dev/null | python3 -c '
import json, sys
jobs = json.load(sys.stdin)["jobs"]
for j in jobs:
    if j.get("conclusion") in ("failure", "timed_out", "startup_failure"):
        print(j["name"])
')"; then
        local job_name
        while IFS= read -r job_name; do
            [[ -n "$job_name" ]] && ack_jobs+=(--job "$job_name")
        done <<< "$failed_jobs_text"
    else
        echo "$context: the jobs of run $rid could not be read, so what a row has to name is" >&2
        echo "          unknown and no row acknowledges it; read them with" >&2
        echo "          \`gh run view $rid --json jobs\` and push again." >&2
        return 1
    fi
    if [[ -n "$range" ]] \
        && python3 scripts/lib/hosted_red_ack.py --range "$range" --run "$rid" ${ack_jobs[@]+"${ack_jobs[@]}"}; then
        echo "$context: previous run $rid is $conclusion — ACKNOWLEDGED by a row this push adds,"
        echo "          which names each of its failed jobs. Pay it off as its own round; this push proceeds."
        return 0
    fi

    echo "" >&2
    echo "$context: THE PREVIOUS PUSH'S HOSTED RUN IS NOT GREEN." >&2
    echo "          workflow=$wf  run=$rid  conclusion=$conclusion  commit=${graded_sha:0:12}" >&2
    if [[ "$kind" == "AMBER" ]]; then
        echo "          \`$conclusion\` is not a failure and it is not a pass — that run" >&2
        echo "          graded nothing, and reading it as green is the mistake this" >&2
        echo "          bucket exists to prevent." >&2
    fi
    echo "" >&2
    gh run view "$rid" --json jobs 2>/dev/null | python3 -c '
import json, sys
try:
    jobs = json.load(sys.stdin).get("jobs", [])
except ValueError:
    raise SystemExit(0)
for j in jobs:
    if j.get("conclusion") in ("success", "skipped", None):
        continue
    print("          job:  %s [%s]" % (j.get("name"), j.get("conclusion")))
    for s in j.get("steps", []):
        if s.get("conclusion") not in ("success", "skipped", None):
            print("            step: %s [%s]" % (s.get("name"), s.get("conclusion")))
' >&2
    echo "" >&2
    echo "          This is carry N70: the hosted-only lanes have no local gate," >&2
    echo "          so an unread red survives until someone happens to look. Three" >&2
    echo "          consecutive rounds proved that a human read will not." >&2
    echo "" >&2
    echo "          Read it, then add a row to docs/hosted-red-acks.md in a commit of" >&2
    echo "          this push: the run id in backticks in the second column, every" >&2
    echo "          failed job above named in the row (its \`Layer <id>\`, or its whole" >&2
    echo "          name), the debt item that owns each red in the note, and a label" >&2
    echo "          of your own in the first (no round number). Then push again." >&2
    echo "          (the row is per-run and per-push on purpose — a row from an" >&2
    echo "          earlier push cannot cover the next red)." >&2
    return 1
}

# Executed rather than sourced: the question gate 2c answers, asked before a
# push (open-debt item 772). It never refuses; its last line is
# `WHICH <run id>` when the gate would demand an acknowledgement of that run and
# `WHICH none` when it would pass.
#
#   bash scripts/lib/previous-run-gate.sh --which [<sha>]
#
# <sha> defaults to origin/main, the tip a push to main replaces -- the commit
# the hook grades when the remote names no older one.
if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    set -uo pipefail
    cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)" || exit 2
    if [[ "${1:-}" != "--which" ]]; then
        echo "usage: bash scripts/lib/previous-run-gate.sh --which [<sha>]" >&2
        exit 2
    fi
    which_sha="${2:-}"
    if [[ -z "$which_sha" ]]; then
        which_sha="$(git rev-parse --verify --quiet origin/main || true)"
    fi
    wz_previous_run_gate "$which_sha" 'previous-run-gate --which' '' which || true
    echo "WHICH ${_WZ_PREVIOUS_RUN_WHICH:-none}"
    exit 0
fi
