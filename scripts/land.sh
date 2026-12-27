#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The one way a session's commits reach `main`: submitted to the branch's landing
# queue, which has one writer.
#
# ## Why a queue
#
# Several sessions land on `main` from worktrees of several clones, and the
# repository's judgement of a push (the pre-push hook) takes about a minute. Two
# sessions that each judged their own rebase raced through that minute: origin
# refused the loser after its hook had passed, and one batch went round six
# times on 2026-10-26. A lock held by this script closed the race for one clone
# only, and left a round's number to whoever held it.
#
# The queue (`bx --land`, bx RFC 0024; `[land]` in `bx.toml`) closes it for every
# clone: the submitted commit goes to the remote as an item, and the branch's one
# integrator puts it on the tip, files the ledger round its descriptor carries
# (`scripts/file-round.sh`, with the number the store gives it there), judges the
# result with this repository's own pre-push hook, and pushes exactly what it
# judged. Gate 0p of that hook refuses a push to `main` from any clone that is not
# the integrator's, so the queue is the only writer and not a convention.
#
# ## What it does
#
#   1. refuses a call that does not name the commit it submits (`--commit <sha>`), one whose
#      commit is not the folder's HEAD, and a dirty tree (the item is a commit, and the change
#      would not be in it). What is submitted is what HEAD is when this runs, and a caller whose
#      checkout failed before it stands on another commit and cannot see it from here: on
#      2026-12-11 a script in that state submitted the commit of an item already in the queue four
#      times, each with another lane's round on it. The name is the sha the caller made, kept when
#      it made it; a name read from HEAD by the same call (`--commit "$(git rev-parse HEAD)"`)
#      checks nothing;
#   2. says before the item waits its turn what the queue would return it for that git alone
#      decides, and does not submit it (exit 1): a conflict with `origin/main`, and a conflict with
#      an open item ahead of it, the ones that change a path it changes merged in the queue's
#      order as the integrator stacks them
#      (`scripts/lib/land_preflight.py --check`; its words name the paths, the other side's
#      commits on them and how to land the item). The program is the one of main's tip, taken out of
#      the commit fetched, and never the folder's: a branch that left main before a repair of it would be
#      judged by the program without the repair. It is kept in the clone's git directory (`wz-land-doors`)
#      by the tree of main's scripts, for the calls that meet the same ones. What is judged is the merge, so an item that changes the
#      program is asked its selftest there (gate `arms`). One that cannot be taken out or run is said, and
#      nothing is submitted. It refuses too an item that changes nothing,
#      beside round descriptors, that `origin/main` and the open items do not hold already, and
#      names the items that hold it: a round on another item's commit. A landing of the ledger
#      alone says `--ledger-only`, and is refused where it changes anything else of `origin/main`.
#      And it refuses an item that a gate of the pre-push hook refuses, asked of the merge the
#      integrator would make, in a checkout of it: every gate of the hook but one that says there why
#      it cannot be asked here (gate 0m makes the item's own merges again, some seconds for each whose
#      generated files are derived, once in this clone),
#      and one that changes what the generator of out/** reads and the generator refuses: the integrator
#      derives out/**, so an item carries its sources alone, and it is derived before it is submitted, in 4;
#   3. when append-round arguments follow `--`, writes them as a round descriptor
#      (`docs/rounds/pending/`, `round_descriptor.py write`, before step 2, which refuses what the
#      descriptor alone decides: its keys, empty prose, an impact id holding a comma or
#      white space) and, after step 2, commits it; an item the queue returns keeps that commit, and
#      `bash scripts/land.sh --commit <sha>`, with no round, lands it again. A new round takes the place of
#      each one the branch still holds that no open item does: it names that descriptor as one the filing
#      deletes and does not file (`round_descriptor.py leave`), and one an open item holds is that item's round (`land_preflight.py --ahead`). Before step 2
#      it asks that round, and every descriptor the commit carries, what the filing will ask
#      (`file-round.sh --check`, the same `append-round.sh` the integrator's derive runs: the impact ids,
#      the home paths, the two citations, the prose's shape) and does not submit an item it refuses:
#      a derive that fails on one round ends the turn of every item judged beside it. The same
#      commit carries what main's lanes read of the instructions per operation below their rows,
#      which the integrator files as the new rows (`scripts/lib/opcount_lowered.py --pend`: the
#      receipts of the hosted runs, asked of GitHub in a bounded time), and the tests those runs
#      ran that main's records lack (`scripts/lib/test_sets.py --carry`), which it files into them,
#      less what an open item of the queue carries (`land_preflight.py --ahead`), and a mark of up to when
#      those runs were read (`scripts/lib/hosted_artifacts.py`).
#      A landing with no round and one of the ledger alone carry none; what cannot be read is said
#      and holds nothing back, and what can be read no more is named, and the item not submitted;
#   4. submits that commit (or the descriptor's on it) with `bx --land --submit` (never before the items `--land-after` names),
#      prints `LAND_ITEM=<id>` and ends: it does not wait. An item whose generated code has to be made first is handed
#      to a process of its own (`scripts/lib/land_making.py`), which has it derived as the integrator will
#      (`previewed` of the preflight) and submits it once that took it. Kept already, that is seconds and ends as above. After
#      SEAT_SECS this call ends instead, with `LAND_MAKING=<commit>` and 0, and nobody has to come back: the item is
#      submitted by itself, or `--status` says why it was not. `--wait <commit>` waits for that, then for the item.
#      So with an item whose merge holds sources of the gates' binary nobody has made it of: the gates that need none are
#      asked in this call, and once none of them refuses it that process makes the binary, asks all of step 2 of the commit
#      submitted, on the same tip of main, and submits what that takes. This call waits for none of it. A process that was
#      killed leaves the commit in `--status`, with the call that goes on with it.
#
# Waiting is a request of its own (docs/design/land-submit-side.md, 7): a session that submits
# and returns leaves the queue deep, so independent items are judged side by side and the rest
# stacked in order. `bash scripts/land.sh --wait <item>` waits for the item's end and, once it
# landed, moves the branch onto main's tip, fetched, which holds the landed commits and the round
# the integrator filed; it moves it only when this worktree submitted the item (`wz-land-submitted`
# of its git directory), the branch still carries the item's commit and no other item of this
# worktree's that has not reached main's tip, and says why it did not otherwise.
#
# Once the item is submitted, the forms of the queue's open items are compiled at the queue's tip,
# apart from this call (`scripts/lib/queue_forms.py`): items that merge without a conflict may not
# compile together, and the integrator would say so only when the item's turn comes. A red takes no
# item out of the queue. A wait for the item it is charged to ends with it, once, in 5; `--status` shows
# what is known of every open item. Most items land before their verdict: `queue_forms.py --watch` waits for
# a red of any of them, landed or not, for who hands it to the lane it is of.
#
# The forms of main itself are compiled by bx after each landing (`[land] after` of bx.toml). What is red
# there is printed here and in `--status`, as one table with a line for each cause, and a main that got no
# answer is printed as red (`scripts/lib/postsubmit_forms.py --show`).
#
# It never pushes `main`, and it passes nothing that turns a hook off.
#
# It runs no verification lane, and neither does the queue: admission is the
# integrator's judgment by the pre-push hook's publication, pin and SSOT gates (owner
# decision 2026-12-05, a landing within five minutes). Hosted CI runs every lane on each
# push to main, and a red there is a round with an owner; `scripts/verify-once.sh`
# runs again, by digest, a red lane that run named. A lane run here or before here would stand between every item
# and the queue and judge a tree the queue has not merged yet
# (docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md, 7).
# Step 2 is no lane: it reads git's objects for seconds, the merges the integrator will make and
# the hook's gates on the first of them, and builds and tests nothing but what the generator of 2 is made
# of. It answers or nothing is submitted: a
# gate that could not judge the item, or has not ended in `ENDS_SECS`, ends it in 2. The round's check reads the store and the
# upstream checkout of the author's tree and is the one judgment made twice; the integrator's, on
# the candidate, decides (docs/design/land-submit-side.md, 3). It builds nothing here: a gate binary
# this machine has not kept is made by bx, and the check waits for it.
#
# Each step it runs is timed and kept as one line of `wz-land-steps.jsonl` in the clone's common
# git directory, which `scripts/lib/land_flow_stats.py submit` reads: what a landing costs the
# machine it is submitted from is measured, step by step, not estimated
# (docs/design/land-submit-side.md, 6), and a submission prints its own steps' seconds in one line.
# A line that cannot be kept is said and changes nothing.
#
# ## Usage
#
#   bash scripts/land.sh --commit <sha>           # commits only, or rounds already
#                                                 # committed as descriptors
#   bash scripts/land.sh --commit <sha> -- --decision-file d --changes-file c \
#       --verification-file v --carry-file k --impact <id>[,<id>...]
#   bash scripts/land.sh --commit <sha> --ledger-only [-- ...]
#                                                 # a round of the ledger with no change beside
#                                                 # it, from a branch at origin/main
#   bash scripts/land.sh --wait <item>            # its end; once landed, the branch moves
#   bash scripts/land.sh --wait <commit>          # the same of what `LAND_MAKING=` named, once it is an item
#   bash scripts/land.sh --cancel <commit>        # what `LAND_MAKING=` named is not submitted when it is made; an
#                                                 # item is taken back with `bx --land-cancel <item>`
#   bash scripts/land.sh --status                 # the queue (`bx --land-queue`), and what its tip's
#                                                 # compile said of its items
#   bash scripts/land.sh --commit <sha> --land-after <item>   # never before that open item (repeatable): a
#                                                 # branch that merged its commit to resolve a
#                                                 # conflict with it
#
# The arguments after `--` are `scripts/append-round.sh`'s own, without
# `--entry-id`: the number is the store's on the tree the item lands on.
#
# A red hosted run holds no item back (owner decision 2026-12-05); it is paid as a round
# of its own. No option of this script acknowledges one, because the integrator that
# judges the item never sees this process's environment.
#
# `bx` is the one on PATH, else `~/.local/bin/bx`.
#
# Exit codes, submitting: 0 submitted (or nothing to land, or LAND_MAKING, above); 1 a step refused before anything
# was submitted (the commit named is not HEAD, the preflight, the descriptor); 2 usage (no
# `--commit` among it), a dirty tree or no bx; 3 the queue did not take the item.
# Waiting: 0 landed; 1 the queue returned the item; 2 usage; 3 it was cancelled, is not in
# the queue or its end is not known; 4 it landed, and the branch was not moved onto
# main's tip because that conflicted (aborted) or the tree had uncommitted changes; 5 a form does not
# compile at the queue's tip since this item: it is still in the queue, and this is said once.
# Cancelling: 0 the commit is not submitted; 1 it is an item already, or main holds it; 2 usage; 3 only the
# queue knows; 5 nothing is made of that commit.

set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

bx_bin="$(command -v bx || true)"
if [[ -z "$bx_bin" && -x "$HOME/.local/bin/bx" ]]; then
    bx_bin="$HOME/.local/bin/bx"
fi

status=0
wait_item=""
cancel_commit=""
commit_arg=""
ledger_only=0
ledger_args=()
after_args=()
while [[ $# -gt 0 ]]; do
    case "$1" in
    --status)
        status=1
        shift
        ;;
    --wait)
        if [[ $# -lt 2 || "$2" == -* ]]; then
            echo "land: --wait takes an item of the queue, its id or its number (see the header of scripts/land.sh)" >&2
            exit 2
        fi
        wait_item="$2"
        shift 2
        ;;
    --cancel)
        if [[ $# -ne 2 || ! "$2" =~ ^[0-9a-f]{40,64}$ ]]; then
            echo "land: --cancel takes the whole commit id LAND_MAKING named, and nothing beside it (see the header of scripts/land.sh)" >&2
            exit 2
        fi
        cancel_commit="$2"
        shift 2
        ;;
    --commit)
        if [[ $# -lt 2 || ! "$2" =~ ^[0-9a-f]{7,64}$ ]]; then
            echo "land: --commit takes the sha of the commit to submit, 7 hex digits or more, and not a name that follows HEAD (see the header of scripts/land.sh)" >&2
            exit 2
        fi
        commit_arg="$2"
        shift 2
        ;;
    --ledger-only)
        ledger_only=1
        shift
        ;;
    --land-after)
        if [[ $# -lt 2 ]]; then
            echo "land: --land-after takes an item of the queue (see the header of scripts/land.sh)" >&2
            exit 2
        fi
        after_args+=(--land-after "$2")
        shift 2
        ;;
    --ack-red | --round)
        echo "land: $1 is gone (see the header of scripts/land.sh): a red hosted run holds no item back and is paid as a round of its own" >&2
        exit 2
        ;;
    --)
        shift
        ledger_args=("$@")
        break
        ;;
    *)
        echo "land: unknown argument \`$1\` (see the header of scripts/land.sh)" >&2
        exit 2
        ;;
    esac
done

if [[ -z "$bx_bin" ]]; then
    echo "land: no bx on PATH or at ~/.local/bin/bx; the landing queue is reached through it" >&2
    exit 2
fi
# queue_judge: queue_forms.py in the worktree the judge of the queue's tip runs in (`queue_forms.COPY`), which wrote
# what a wait reads and which no session moves to another commit; this tree's before it made that worktree.
queue_judge() {
    local copy
    copy="$(git rev-parse --path-format=absolute --git-common-dir)/../.claude/worktrees/queue-forms"
    [[ -f "$copy/scripts/lib/queue_forms.py" ]] || copy="$repo_root"
    printf '%s\n' "$copy/scripts/lib/queue_forms.py"
}
say_main_forms() {
    python3 -I -B scripts/lib/postsubmit_forms.py --show
}
if [[ -n "$cancel_commit" ]]; then
    if [[ $status -eq 1 || -n "$wait_item$commit_arg" || ${#after_args[@]} -gt 0 || $ledger_only -eq 1 ]]; then
        echo "land: --cancel takes the whole commit id LAND_MAKING named, and nothing beside it (see the header of scripts/land.sh)" >&2
        exit 2
    fi
    exec python3 -I -B scripts/lib/land_making.py --cancel "$cancel_commit"
fi
if [[ $status -eq 1 ]]; then
    # bx says each red unit of main in a line of its own and names every unit and item of a turn; the table after it
    # holds the reds by cause.
    "$bx_bin" --land-queue | sed -E -e '/^  red after a landing: /d' -e 's/^(.{300}).+$/\1 .../'
    python3 -I -B scripts/lib/land_making.py --show || echo "land: what is made for an item before it is submitted could not be read (above)" >&2
    status_rc=0
    say_main_forms || status_rc=$?
    exit "$status_rc"
fi
if [[ -n "$wait_item" && ( ${#ledger_args[@]} -gt 0 || ${#after_args[@]} -gt 0 || -n "$commit_arg" || $ledger_only -eq 1 ) ]]; then
    echo "land: --wait waits for an item already submitted; it takes no --commit, --ledger-only, --land-after or round" >&2
    exit 2
fi

# The items this worktree submitted, one line each: id, number (`-` where bx gave none), commit.
# Waiting moves the branch only for one of them (the header).
submitted_file="$(git rev-parse --absolute-git-dir)/wz-land-submitted"

# The record of this run's steps (the header). Microseconds are read as integers: EPOCHREALTIME
# writes the locale's decimal separator.
steps_file="$(git rev-parse --path-format=absolute --git-common-dir)/wz-land-steps.jsonl"
steps_run="$(date -u +%Y%m%dT%H%M%SZ)-$$"
steps_head="$(git rev-parse --short=12 HEAD)"
step_at=0
steps_said=""
steps_us=0
step_begin() {
    step_at="${EPOCHREALTIME//[!0-9]/}"
}
# step_end <name> <exit status>: keep the step begun last.
step_end() {
    local now="${EPOCHREALTIME//[!0-9]/}" us
    us=$((now - step_at))
    steps_us=$((steps_us + us))
    steps_said+="${steps_said:+, }$1 $((us / 1000000)).$((us / 100000 % 10))"
    printf '{"v":1,"run":"%s","head":"%s","step":"%s","secs":%d.%06d,"rc":%d,"at":%d}\n' \
        "$steps_run" "$steps_head" "$1" $((us / 1000000)) $((us % 1000000)) "$2" $((now / 1000000)) \
        2>/dev/null >>"$steps_file" || echo "land: the time of step $1 could not be kept in $steps_file" >&2
}
steps_took() {
    echo "land: took $((steps_us / 1000000)).$((steps_us / 100000 % 10)) s ($steps_said)"
}

# settle <commit> <tip>: move this branch onto main's tip <tip> once the item of <commit> landed
# (the header); the status is waiting's: 0 moved or not this branch's to move, 4 not moved.
settle() {
    local commit="$1" tip="$2" id seq other
    if [[ -z "$commit" ]]; then
        echo "land: this worktree did not submit the item, so its branch was not moved"
        return 0
    fi
    if ! git merge-base --is-ancestor "$commit" HEAD 2>/dev/null; then
        echo "land: this branch no longer carries the item's commit, so it was not moved"
        return 0
    fi
    while read -r id seq other; do
        [[ "$seq" != - ]] || seq="$id"
        [[ -n "$other" && "$other" != "$commit" ]] || continue
        if git merge-base --is-ancestor "$other" HEAD 2>/dev/null \
            && ! git merge-base --is-ancestor "$other" "$tip" 2>/dev/null; then
            echo "land: this branch carries item $seq, which has not landed yet; it moves when that one is waited for"
            return 0
        fi
    done <"$submitted_file"
    if [[ -n "$(git status --porcelain --untracked-files=no)" ]]; then
        echo "land: the item landed; the tree has uncommitted changes, so the branch was not moved" >&2
        echo "      (\`git rebase $tip\` once they are committed takes up from there)" >&2
        return 4
    fi
    # Every commit of the item landed, merged onto the tip by the integrator (`strategy = "merge"`
    # in bx.toml), so main's tip holds all of them and the round it filed. A branch still at the
    # submitted commit moves there and loses nothing; one that gained a commit since is rebased,
    # and git skips the landed commits because main's tip already reaches them.
    if [[ "$(git rev-parse HEAD)" == "$commit" ]]; then
        git reset -q --keep "$tip"
    elif ! git rebase -q "$tip"; then
        git rebase --abort
        echo "land: the item landed; moving this branch onto main's tip $tip conflicted and was aborted" >&2
        echo "      (\`git rebase $tip\` by hand takes up from there)" >&2
        return 4
    fi
    echo "land: landed; this branch is at $(git rev-parse --short=9 HEAD), on main's tip"
}

# forget <id>: drop an item that ended from the worktree's submitted items.
forget() {
    local kept
    [[ -f "$submitted_file" ]] || return 0
    kept="$(awk -v id="$1" '$1 != id' "$submitted_file")"
    if [[ -n "$kept" ]]; then
        printf '%s\n' "$kept" >"$submitted_file"
    else
        rm -f -- "$submitted_file"
    fi
}

if [[ "$wait_item" =~ ^[0-9a-f]{40,64}$ ]]; then
    # The commit of an item that was not one yet (LAND_MAKING).
    made_rc=0
    step_begin
    said="$(python3 -I -B scripts/lib/land_making.py --wait "$wait_item")" || made_rc=$?
    step_end making "$made_rc"
    case "$made_rc" in
    0)
        if [[ -z "$said" ]]; then
            echo "land: main held the commit already when it was to be submitted; nothing to wait for"
            exit 0
        fi
        read -r _ _ wait_item _ <<<"$said"
        ;;
    1) exit 1 ;;
    *)
        [[ $made_rc -ne 5 ]] || echo "land: no item of commit $wait_item is being made; an item is waited for by its id" >&2
        exit 3
        ;;
    esac
fi
if [[ -n "$wait_item" ]]; then
    # An item is called by its id: bx ends a submission before the queue gives its number, so neither this
    # worktree's line nor a verdict of the queue's tip need know it.
    if [[ "$wait_item" =~ ^[0-9]{1,9}$ ]]; then
        its_id=""
        [[ ! -f "$submitted_file" ]] || its_id="$(awk -v it="$wait_item" '$2 == it { print $1; exit }' "$submitted_file")"
        [[ -n "$its_id" ]] || its_id="$(python3 -I -B scripts/lib/land_preflight.py --id-of "$wait_item" --bx "$bx_bin")" || its_id=""
        wait_item="${its_id:-$wait_item}"
    fi
    rc=0
    ended=""
    step_begin
    "$bx_bin" --land-wait "$wait_item" &
    waited=$!
    python3 -I -B "$(queue_judge)" --watch "$wait_item" &
    watched=$!
    # Neither is in the foreground, so an interrupt of this call would leave them.
    trap 'kill "$waited" "$watched" 2>/dev/null || true' EXIT
    wait -n -p ended "$waited" "$watched" || rc=$?
    if [[ "$ended" == "$watched" && $rc -eq 5 ]]; then
        step_end wait 5
        echo "land: the item does not compile at the queue's tip (the lines above say which form); it is still in the queue, and waiting for it again waits for its end" >&2
        exit 5
    fi
    if [[ "$ended" == "$watched" ]]; then
        rc=0
        wait "$waited" || rc=$?
    else
        kill "$watched" 2>/dev/null || true
    fi
    trap - EXIT
    step_end wait "$rc"
    # The item's line, by its id or its number.
    mine=""
    [[ -f "$submitted_file" ]] && mine="$(awk -v it="$wait_item" '$1 == it || $2 == it { print; exit }' "$submitted_file")"
    read -r mine_id _ mine_commit <<<"$mine" || true
    case "$rc" in
    0) ;;
    1)
        [[ -z "$mine" ]] || forget "$mine_id"
        echo "land: the queue returned the item (the lines above say why); nothing landed" >&2
        exit 1
        ;;
    *)
        echo "land: the item was cancelled, is not in the queue, or its end is not known (the lines above say why)" >&2
        exit 3
        ;;
    esac
    step_begin
    # Into FETCH_HEAD alone: origin/main is every worktree's, and two fetches that move it race.
    git fetch -q --refmap= origin main
    landed="$(git rev-parse --verify 'FETCH_HEAD^{commit}')"
    : >>"$submitted_file"
    settle_rc=0
    settle "${mine_commit:-}" "$landed" || settle_rc=$?
    step_end settle "$settle_rc"
    [[ -z "$mine" ]] || forget "$mine_id"
    [[ -s "$submitted_file" ]] || rm -f -- "$submitted_file"
    exit "$settle_rc"
fi

# a_commit <rev>: the commit in words, for a reader who checks it is the one meant.
a_commit() {
    git log -1 --format='%h "%s"' "$1"
}
here="$repo_root, on $(git symbolic-ref -q --short HEAD || echo 'no branch')"
head="$(git rev-parse HEAD)"
if [[ -z "$commit_arg" ]]; then
    {
        echo "land: not submitted: --commit <sha> names the commit to submit, and this call names none"
        echo "      this folder ($here) is at $(a_commit "$head")"
        echo "      by hand, when that is the commit you mean:"
        echo "        bash scripts/land.sh --commit ${head:0:12}"
        echo "      in a script: the sha it kept when it made the commit, not HEAD read again here"
    } >&2
    exit 2
fi
named="$(git rev-parse --verify -q "$commit_arg^{commit}" || true)"
if [[ -z "$named" || "$named" != "$commit_arg"* ]]; then
    echo "land: not submitted: --commit $commit_arg is no commit of this clone; this folder ($here) is at $(a_commit "$head")" >&2
    exit 1
fi
if [[ "$named" != "$head" ]]; then
    {
        echo "land: not submitted: the commit named is not this folder's"
        echo "      named:       $(a_commit "$named")"
        echo "      this folder: $(a_commit "$head") ($here)"
        echo "      a checkout before this call failed, or the folder moved since; land from the folder that is on the commit named"
    } >&2
    exit 1
fi

if [[ -n "$(git status --porcelain --untracked-files=no)" ]]; then
    echo "land: the tree has uncommitted changes; commit or set them aside first" >&2
    exit 2
fi

# Into FETCH_HEAD alone: origin/main is every worktree's, and two fetches that move it race.
step_rc=0
step_begin
git fetch -q --refmap= origin main || step_rc=$?
step_end fetch "$step_rc"
[[ $step_rc -eq 0 ]] || exit "$step_rc"
main_tip="$(git rev-parse --verify 'FETCH_HEAD^{commit}')"

# The round's descriptor is written first, and validated beside the preflight: the hook of its
# commit validates the state that commit makes, which takes most of that commit's time, and
# validate_once.py there replays the pass this call records. The state is the index with the file in
# it, read from a copy, so a call that ends early leaves nothing staged. A validation that fails
# records nothing, and the hook runs its own and says why.
door=""
door_made=""
descriptor=""
validating=""
validated_index=""
staged=0
readings=()
left=()
ahead=()
# shellcheck disable=SC2317,SC2329 # called by the trap
descriptor_undone() {
    [[ -z "$door_made" ]] || rm -rf -- "$door_made"
    # The validator reads the file, and a pass it records has to be of a tree that held it.
    [[ -z "$validating" ]] || wait "$validating" || true
    [[ -z "$validated_index" ]] || rm -f -- "$validated_index"
    [[ -z "$making_file" ]] || rm -f -- "$making_file"
    # Staged and not committed: a folder left so is refused by every landing after this one.
    if [[ $staged -eq 1 ]]; then
        git reset -q -- "$descriptor" ${readings[@]+"${readings[@]}"} || true
    fi
    if [[ -n "$descriptor" ]] && ! git ls-files --error-unmatch -- "$descriptor" >/dev/null 2>&1; then
        rm -f -- "$descriptor"
    fi
    local reading
    for reading in ${readings[@]+"${readings[@]}"}; do
        git ls-files --error-unmatch -- "$reading" >/dev/null 2>&1 || rm -f -- "$reading"
    done
}
trap descriptor_undone EXIT

# main's preflight, with the scripts it imports beside it (step 2 of the header), kept in the clone under the
# name of the tree it was taken of: most submissions meet a main whose scripts an earlier one took out. Called with
# nothing it says its usage and ends in 2, which it cannot where a module of it is missing or does not parse, and one
# that did not is not kept; and python keeps what it compiled for the calls after, which read it from here.
#
# A call holds the lock of the door it reads for as long as it does, and one nobody took for DOOR_KEPT_MIN is
# removed under the same lock: never from under a reader. The name is taken again where it went between the two.
DOOR_KEPT_MIN=60
door_held=""
# The file the preflight writes what has to be made before the item is submitted into (step 4), its words for
# land_making.py, and the seconds this call then waits for what generators make: a kept result takes seconds, and longer
# would hold the submissions behind this one. The gates' binary is one nobody keeps, so nothing waits for it here.
making_file=""
making_words=()
SEAT_SECS="${WZ_LAND_SEAT_SECS:-30}"
hold_door() {
    [[ -d "$door" ]] || return 1
    exec {door_held}<"$door" || return 1
    flock -s "$door_held" || return 2
    if [[ "$door" -ef "/dev/fd/$door_held" ]]; then
        touch -c -- "$door"
        return 0
    fi
    exec {door_held}<&-
    return 1
}
make_door() {
    local rc=0
    mkdir -p -- "$doors" && door_made="$(mktemp -d "$doors/making.XXXXXX")" || return 1
    git archive --format=tar "$main_tip" -- scripts | tar -x -C "$door_made" || return 1
    said="$(python3 -I "$door_made/scripts/lib/land_preflight.py" 2>&1)" || rc=$?
    [[ $rc -eq 2 && "$said" == "usage: "* ]] || return $((rc == 0 ? 1 : rc))
    # Another call may have made it meanwhile, of the same tree: that one is as good.
    mv -T -- "$door_made" "$door" 2>/dev/null || { [[ -d "$door" ]] && rm -rf -- "$door_made"; }
}
doors="$(git rev-parse --path-format=absolute --git-common-dir)/wz-land-doors"
said=""
step_rc=0
step_begin
door="$doors/$(git rev-parse --verify -q "$main_tip:scripts")" || step_rc=$?
while [[ $step_rc -eq 0 ]]; do
    held_rc=0
    hold_door || held_rc=$?
    case "$held_rc" in
    0) break ;;
    1) make_door || step_rc=$? ;;
    *) step_rc=$held_rc ;;
    esac
done
# Another call's sweep may take one of them first.
find "$doors" -mindepth 1 -maxdepth 1 -mmin "+$DOOR_KEPT_MIN" -exec flock -n {} rm -rf -- {} \; 2>/dev/null || true
step_end door "$step_rc"
if [[ $step_rc -ne 0 ]]; then
    steps_took
    [[ -z "${said:-}" ]] || printf '%s\n' "$said" >&2
    echo "land: not submitted: the preflight of main's tip ${main_tip:0:12} could not be taken out of it or run (rc=$step_rc; the lines above say why), and the folder's own is no answer for it" >&2
    exit 1
fi
if [[ ${#ledger_args[@]} -gt 0 ]]; then
    # Named by when and on what it was written, so two sessions' descriptors never share
    # a name and the integrator files them in the order they were made.
    descriptor="docs/rounds/pending/$(date -u +%Y%m%dT%H%M%SZ)-${named:0:12}.toml"
    step_rc=0
    step_begin
    python3 -I scripts/lib/round_descriptor.py write "$descriptor" "${ledger_args[@]}" || step_rc=$?
    step_end descriptor "$step_rc"
    if [[ $step_rc -ne 0 ]]; then
        echo "land: the ledger arguments are not a round (the line above says why)" >&2
        exit 1
    fi
    # What the open items hold: what they carry of main's runs lands before this item, so it is not carried
    # again; and a round the branch still holds that none of them does is of an item that was returned or
    # never submitted, whose work the round just written tells. That one names it, and the filing deletes it:
    # deleted by the item it is a rename to git, and conflicts with an item whose branch holds it too.
    step_rc=0
    step_begin
    said="$(python3 -I "$door/scripts/lib/land_preflight.py" --ahead --bx "$bx_bin" --commit "$named" --base "$main_tip")" || step_rc=$?
    step_end ahead "$step_rc"
    while read -r what one; do
        case "$what" in
        item) ahead+=(--ahead "$one") ;;
        round)
            left+=("$one")
            echo "land: $one is no open item's round: the filing of this landing's round deletes it and files none of it"
            ;;
        esac
    done <<<"$said"
    if [[ ${#left[@]} -gt 0 ]] && ! python3 -I scripts/lib/round_descriptor.py leave "$descriptor" "${left[@]}"; then
        echo "land: not submitted: the rounds above could not be named in this landing's (the line above says why)" >&2
        exit 1
    fi
fi
# What the filing asks of a round, by the filing's own script: of the round just written and of
# every descriptor the commit carries. It ends at once where there is none. Where the item's own gates
# are not kept, main's are asked: the filing asks the candidate's again, and a build waited for here
# held a submission for 38 minutes (2026-12-24).
step_rc=0
step_begin
WZ_VERIFY_AS_OF=origin/main bash scripts/file-round.sh --check || step_rc=$?
step_end round "$step_rc"
if [[ $step_rc -ne 0 ]]; then
    steps_took
    echo "land: not submitted: the integrator would not file a round of this item (the lines above say why); a refused derive ends the turn of every item judged with it" >&2
    exit 1
fi
if [[ ${#ledger_args[@]} -gt 0 ]]; then
    if [[ $ledger_only -eq 0 ]]; then
        # No later landing carries what can be read no more, so the item is not submitted (hosted_artifacts.py, "LOST").
        read_no_more() {
            steps_took
            echo "land: not submitted: some of what main's runs kept can be read no more (the lines above say which runs, and what the item takes with it to repair that)" >&2
            exit 1
        }
        step_rc=0
        step_begin
        said="$(python3 -I scripts/lib/opcount_lowered.py --pend --base "$main_tip" ${ahead[@]+"${ahead[@]}"})" || step_rc=$?
        step_end readings "$step_rc"
        [[ -z "$said" ]] || mapfile -t readings <<<"$said"
        [[ $step_rc -ne 3 ]] || read_no_more
        [[ $step_rc -eq 0 ]] || echo "land: the lower instruction counts of main's lanes were not all read (above); a later landing carries them" >&2
        step_rc=0
        step_begin
        said="$(python3 -I scripts/lib/test_sets.py --carry --base "$main_tip" ${ahead[@]+"${ahead[@]}"})" || step_rc=$?
        step_end tests "$step_rc"
        [[ -z "$said" ]] || mapfile -t -O "${#readings[@]}" readings <<<"$said"
        [[ $step_rc -ne 3 ]] || read_no_more
        [[ $step_rc -eq 0 ]] || echo "land: the tests main's runs ran were not all read (above); a later landing carries them" >&2
    fi
    validated_index="$(mktemp "$(git rev-parse --absolute-git-dir)/wz-land-index.XXXXXX")"
    if cp -- "$(git rev-parse --git-path index)" "$validated_index" \
        && GIT_INDEX_FILE="$validated_index" git add -- "$descriptor" ${readings[@]+"${readings[@]}"}; then
        GIT_INDEX_FILE="$validated_index" python3 -I scripts/lib/validate_once.py >/dev/null 2>&1 &
        validating=$!
    fi
fi

# Before the descriptor's commit, so a refused item leaves none; that commit adds a file of a
# name no other commit has, which no merge can conflict on.
preflight_rc=0
step_begin
preflight_args=(--commit "$named" --base "$main_tip")
[[ ${#ledger_args[@]} -eq 0 ]] || preflight_args+=(--new-round)
for round in ${left[@]+"${left[@]}"}; do
    preflight_args+=(--left "$round")
done
[[ $ledger_only -eq 0 ]] || preflight_args+=(--ledger-only)
# A main whose preflight does not know the word makes all of it in its own call.
if grep -q -- '"--later"' "$door/scripts/lib/land_preflight.py"; then
    making_file="$(mktemp "$(git rev-parse --absolute-git-dir)/wz-land-making.XXXXXX")"
    preflight_args+=(--later "$making_file")
fi
python3 -I "$door/scripts/lib/land_preflight.py" --check --bx "$bx_bin" "${preflight_args[@]}" || preflight_rc=$?
step_end preflight "$preflight_rc"
[[ $preflight_rc -eq 0 || $preflight_rc -eq 3 ]] || steps_took
case "$preflight_rc" in
0) ;;
3) mapfile -t making_words <"$making_file" ;;
1)
    echo "land: not submitted: the preflight refused the item (the lines above say why and how to land it)" >&2
    exit 1
    ;;
*)
    echo "land: not submitted: the preflight could not judge the item (rc=$preflight_rc; the lines above say why)" >&2
    exit 1
    ;;
esac

# Another process of this folder can move HEAD under this one; what is submitted is what was named
# and judged.
if [[ "$(git rev-parse HEAD)" != "$named" ]]; then
    echo "land: not submitted: this folder ($repo_root) moved to $(a_commit HEAD) while this ran; the commit named is $(a_commit "$named")" >&2
    exit 1
fi
submitted="$named"
if [[ -n "$descriptor" ]]; then
    staged=1
    git add -- "$descriptor" ${readings[@]+"${readings[@]}"}
    step_rc=0
    step_begin
    [[ -z "$validating" ]] || wait "$validating" || true
    printf '%s\n' "docs: Carry the ledger round of this landing" \
        | git commit -q -F - -- "$descriptor" ${readings[@]+"${readings[@]}"} || step_rc=$?
    step_end descriptor-commit "$step_rc"
    if [[ $step_rc -ne 0 ]]; then
        echo "land: the commit of the round descriptor was refused (the lines above say why); what this call wrote is taken back, and the same call lands it once that is repaired" >&2
        exit 1
    fi
    staged=0
    submitted="$(git rev-parse HEAD)"
    if [[ "$(git rev-parse HEAD^)" != "$named" ]]; then
        echo "land: not submitted: the round descriptor was committed on $(a_commit HEAD^), not on the commit named, $(a_commit "$named")" >&2
        exit 1
    fi
    # A round a commit of the branch deleted by hand is no conflict of itself, and is one where git pairs it with
    # the round just written. The item is submitted: whether another branch holds the first is not known here.
    while read -r at; do
        while IFS=$'\t' read -r _ old new; do
            echo "land: git reads $old as renamed to $new, since ${at:0:12} deleted it: an open item whose branch holds the first will conflict. To land without that, put it back (git checkout ${at:0:12}^ -- $old), commit, and land again: the filing deletes it"
        done < <(git diff --find-renames --diff-filter=R --name-status "$at^" HEAD -- docs/rounds/pending)
    done < <(git log --no-merges --diff-filter=D --format=%H "$main_tip..HEAD" -- docs/rounds/pending)
fi

rc=0
said=""
step_begin
if [[ ${#making_words[@]} -gt 0 ]]; then
    [[ "${making_words[0]}" != --judge ]] || SEAT_SECS=0
    # Main's, as the preflight is, whose judgment it finishes; it holds the door from its start on.
    said="$(python3 -I -B "$door/scripts/lib/land_making.py" --start "$submitted" --submit "${making_words[@]}" --bx "$bx_bin" \
        --kept "$submitted_file" --secs "$SEAT_SECS" ${after_args[@]+"${after_args[@]}"})" || rc=$?
else
    said="$("$bx_bin" --land "$submitted" --submit ${after_args[@]+"${after_args[@]}"})" || rc=$?
fi
exec {door_held}<&-
step_end submit "$rc"
steps_took
if [[ ${#making_words[@]} -gt 0 && $rc -eq 4 ]]; then
    echo "LAND_MAKING=$submitted"
    if [[ "${making_words[0]}" == --judge ]]; then
        echo "land: nothing refuses the item so far; the gates' binary of its sources is being made, and it is submitted by itself once they all took it"
    else
        echo "land: nothing refuses the item; what the landing derives of it is being made, and it is submitted by itself once that took it"
    fi
    echo "      \`bash scripts/land.sh --wait $submitted\` waits for that and then for the item; \`--status\` says how it stands, \`--cancel $submitted\` keeps it from being submitted"
    exit 0
fi
if [[ ${#making_words[@]} -gt 0 && $rc -ne 0 ]]; then
    echo "land: not submitted (the lines above say why)${descriptor:+; the branch keeps the commit of the round, so once that is repaired the item lands with --commit and no round}" >&2
    exit 1
fi
if [[ $rc -ne 0 ]]; then
    echo "land: the queue did not take the item: bx --land ended $rc (the lines above say why)" >&2
    exit 3
fi
# An earlier call of this commit may have left a maker that was killed: --wait of the commit then waits for this item.
if [[ ${#making_words[@]} -eq 0 && -f "$(git rev-parse --path-format=absolute --git-common-dir)/wz-land-making/$submitted.json" ]]; then
    python3 -I -B scripts/lib/land_making.py --taken "$submitted" --item "$said" \
        || echo "land: what an earlier call left of this commit could not be ended (above); the item is submitted all the same" >&2
fi
if [[ -z "$said" ]]; then
    echo "land: main's tip holds $(git rev-parse --short=9 HEAD) already; nothing to land"
    exit 0
fi
read -r word seq id _ <<<"$said" || true
if [[ "$word" != item || -z "$id" ]]; then
    echo "land: bx --land said \`$said\`, not the item it submitted; \`bash scripts/land.sh --status\` shows the queue" >&2
    exit 3
fi
# Items of this worktree that have reached main's tip need no line.
if [[ -f "$submitted_file" ]]; then
    kept="$(while read -r a b c; do
        git merge-base --is-ancestor "$c" "$main_tip" 2>/dev/null || printf '%s %s %s\n' "$a" "$b" "$c"
    done <"$submitted_file")"
    if [[ -n "$kept" ]]; then
        printf '%s\n' "$kept" >"$submitted_file"
    else
        : >"$submitted_file"
    fi
fi
# An item submitted by its maker has its line.
grep -qs -- "^$id " "$submitted_file" || printf '%s %s %s\n' "$id" "$seq" "$submitted" >>"$submitted_file" \
    || echo "land: item $id could not be kept in $submitted_file; --wait will not move this branch" >&2
echo "LAND_ITEM=$id"
numbered="item $seq"
[[ "$seq" != - ]] || numbered="item $id, which the queue numbers when it takes it in"
echo "land: submitted as $numbered; \`bash scripts/land.sh --wait $id\` waits for its end and moves this branch onto main's tip"
[[ ${#making_words[@]} -gt 0 ]] || python3 -I -B scripts/lib/queue_forms.py --start \
    || echo "land: the compile of the queue's tip was not started (above); the item is submitted all the same" >&2
say_main_forms \
    || echo "land: what is known of main's forms could not be read (above); the item is submitted all the same" >&2
