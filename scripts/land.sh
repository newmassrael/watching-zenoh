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
#   1. refuses a dirty tree (the item is a commit, and the change would not be in it);
#   2. says before the item waits its turn what the queue would return it for that git alone
#      decides, and does not submit it (exit 1): a conflict with `origin/main`, a merge of the
#      item that gate 0m of the integrator's pre-push hook refuses, and a conflict with an open
#      item ahead of it, each merged in the queue's order as the integrator stacks them
#      (`scripts/lib/land_preflight.py --check`; its words name the paths, the other side's
#      commits on them and how to land the item);
#   3. when append-round arguments follow `--`, writes them as a round descriptor
#      (`docs/rounds/pending/`, `round_descriptor.py write`), checks it the way the
#      append would (`file-round.sh --check`) and commits it; an item the queue
#      returns keeps that commit, and `bash scripts/land.sh` alone lands it again;
#   4. submits HEAD with `bx --land` (never before the items `--land-after` names) and waits for
#      its end;
#   5. once it landed, moves the branch onto main's tip, fetched, which holds the
#      landed commits and the round the integrator filed.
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
# the judgment of gate 0m, and builds, tests and derives nothing.
#
# ## Usage
#
#   bash scripts/land.sh                          # commits only, or rounds already
#                                                 # committed as descriptors
#   bash scripts/land.sh -- --decision-file d --changes-file c \
#       --verification-file v --carry-file k --impact <id>[,<id>...]
#   bash scripts/land.sh --status                 # the queue (`bx --land-queue`)
#   bash scripts/land.sh --land-after <item>      # never before that open item (repeatable): a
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
# Exit codes: 0 landed (or nothing to land); 1 the queue returned the item or a step
# refused; 2 usage, a dirty tree or no bx; 3 the item was not submitted, was cancelled,
# or its end is not known; 4 it landed, and moving the branch onto origin/main
# conflicted (aborted).

set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

bx_bin="$(command -v bx || true)"
if [[ -z "$bx_bin" && -x "$HOME/.local/bin/bx" ]]; then
    bx_bin="$HOME/.local/bin/bx"
fi

status=0
ledger_args=()
after_args=()
while [[ $# -gt 0 ]]; do
    case "$1" in
    --status)
        status=1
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
if [[ $status -eq 1 ]]; then
    exec "$bx_bin" --land-queue
fi

if [[ -n "$(git status --porcelain --untracked-files=no)" ]]; then
    echo "land: the tree has uncommitted changes; commit or set them aside first" >&2
    exit 2
fi

# Into FETCH_HEAD alone: origin/main is every worktree's, and two fetches that move it race.
git fetch -q --refmap= origin main
main_tip="$(git rev-parse --verify 'FETCH_HEAD^{commit}')"

# Before the descriptor's commit, so a refused item leaves none; that commit adds a file of a
# name no other commit has, which no merge can conflict on.
preflight_rc=0
python3 -I -B scripts/lib/land_preflight.py --check --bx "$bx_bin" --base "$main_tip" || preflight_rc=$?
case "$preflight_rc" in
0) ;;
1)
    echo "land: not submitted: the queue would return the item (the lines above say why and how to land it)" >&2
    exit 1
    ;;
*)
    echo "land: not submitted: the preflight could not judge the item (rc=$preflight_rc; the lines above say why)" >&2
    exit 1
    ;;
esac

if [[ ${#ledger_args[@]} -gt 0 ]]; then
    shopt -s nullglob
    pending=(docs/rounds/pending/*.toml)
    shopt -u nullglob
    if [[ ${#pending[@]} -gt 0 ]]; then
        echo "land: the tree holds a round descriptor (docs/rounds/pending), so ledger arguments after -- would file a second round; land it with \`bash scripts/land.sh\` alone" >&2
        exit 2
    fi
    # Named by when and on what it was written, so two sessions' descriptors never share
    # a name and the integrator files them in the order they were made.
    descriptor="docs/rounds/pending/$(date -u +%Y%m%dT%H%M%SZ)-$(git rev-parse --short=12 HEAD).toml"
    if ! python3 -I scripts/lib/round_descriptor.py write "$descriptor" "${ledger_args[@]}"; then
        echo "land: the ledger arguments are not a round (the line above says why)" >&2
        exit 1
    fi
    if ! bash scripts/file-round.sh --check "$descriptor"; then
        rm -f -- "$descriptor"
        echo "land: the round would be refused when it is filed (the output above says why)" >&2
        exit 1
    fi
    git add -- "$descriptor"
    if ! printf '%s\n' "docs: Carry the ledger round of this landing" \
        | git commit -q -F - -- "$descriptor"; then
        echo "land: the commit of the round descriptor was refused; $descriptor is staged" >&2
        exit 1
    fi
fi

submitted="$(git rev-parse HEAD)"
rc=0
"$bx_bin" --land "$submitted" ${after_args[@]+"${after_args[@]}"} || rc=$?
case "$rc" in
0) ;;
1)
    echo "land: the queue returned the item (the lines above say why); nothing landed" >&2
    exit 1
    ;;
2)
    echo "land: the item was not submitted, was cancelled, or its end is not known (the lines above say why)" >&2
    exit 3
    ;;
*)
    echo "land: bx --land ended $rc (the lines above say why)" >&2
    exit 1
    ;;
esac

git fetch -q --refmap= origin main
landed="$(git rev-parse --verify 'FETCH_HEAD^{commit}')"
# Every commit of the item landed, merged onto the tip by the integrator (`strategy = "merge"`
# in bx.toml), so main's tip holds all of them and the round it filed. A branch still at the
# submitted commit moves there and loses nothing; one that gained a commit while the item
# waited is rebased, and git skips the landed commits because main's tip already reaches them.
if [[ "$(git rev-parse HEAD)" == "$submitted" ]]; then
    git reset -q --keep "$landed"
elif ! git rebase -q "$landed"; then
    git rebase --abort
    echo "land: the item landed; moving this branch onto main's tip $landed conflicted and was aborted" >&2
    echo "      (\`git rebase $landed\` by hand takes up from there)" >&2
    exit 4
fi
echo "land: landed; this branch is at $(git rev-parse --short=9 HEAD), on main's tip"
