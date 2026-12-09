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
#   2. when append-round arguments follow `--`, writes them as a round descriptor
#      (`docs/rounds/pending/`, `round_descriptor.py write`), checks it the way the
#      append would (`file-round.sh --check`) and commits it; an item the queue
#      returns keeps that commit, and `bash scripts/land.sh` alone lands it again;
#   3. submits HEAD with `bx --land` and waits for its end;
#   4. once it landed, moves the branch onto `origin/main`, which holds the
#      landed commits and the round the integrator filed.
#
# It never pushes `main`, and it passes nothing that turns a hook off.
#
# ## One lane, one item (owner decision 2026-12-10)
#
# A lane lands as an item of its own, never merged by hand into an integration batch first: the
# queue judges items in order and returns only the one that broke, so a batch would only hide
# its members from it. `--verify` is that flow. It merges origin/main into the branch (a merge,
# never a rebase), runs `bash scripts/verify-once.sh` on the merge, and submits only when that
# ends 0. verify-once runs only the lanes the item moved that have no pass at their digest: a
# verdict is kept under the digest of what its lane reads (and a build shape's under its own
# key), so what an earlier run, another item or another branch judged at the same inputs is not
# run again, and the cost of a verification is shared by every item that reads the same inputs.
#
# Without `--verify` it runs no verification lane, and neither does the queue: admission is the
# integrator's judgment by the pre-push hook's publication, pin and SSOT gates (owner
# decision 2026-12-05, a landing within five minutes). Hosted CI runs every lane on each
# push to main, and a red there is paid as a round of its own; `scripts/verify-once.sh`
# re-runs a lane on demand, by digest. A lane run here would stand between every item
# and the queue and judge a tree the queue has not merged yet
# (docs/rfc/0001-a-lane-lands-alone-and-a-verdict-is-keyed-by-what-it-read.md, 7).
#
# ## Usage
#
#   bash scripts/land.sh                          # commits only, or rounds already
#                                                 # committed as descriptors
#   bash scripts/land.sh --verify [-- ...]        # one lane as one item: merge origin/main,
#                                                 # verify what the item moved, then submit
#   bash scripts/land.sh -- --decision-file d --changes-file c \
#       --verification-file v --carry-file k --impact <id>[,<id>...]
#   bash scripts/land.sh --status                 # the queue (`bx --land-queue`)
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
# conflicted (aborted); 5 (--verify) merging origin/main conflicted, or verify-once did not
# end 0, and nothing was submitted.

set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

bx_bin="$(command -v bx || true)"
if [[ -z "$bx_bin" && -x "$HOME/.local/bin/bx" ]]; then
    bx_bin="$HOME/.local/bin/bx"
fi

status=0
verify=0
ledger_args=()
while [[ $# -gt 0 ]]; do
    case "$1" in
    --status)
        status=1
        shift
        ;;
    --verify)
        verify=1
        shift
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

git fetch -q origin main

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

# The item is judged as the queue will merge it: on origin/main, by the lanes it moved.
if [[ $verify -eq 1 ]]; then
    if ! git merge-base --is-ancestor origin/main HEAD; then
        main_at="$(git rev-parse --short=9 origin/main)"
        if ! git merge -q --no-ff -m "Merge origin/main ($main_at) into the item" origin/main; then
            git merge --abort || true
            echo "land: merging origin/main into the item conflicted (aborted); merge it, then land" >&2
            exit 5
        fi
    fi
    verify_rc=0
    bash scripts/verify-once.sh || verify_rc=$?
    if [[ $verify_rc -ne 0 ]]; then
        echo "land: verify-once ended $verify_rc (above); the item is not submitted" >&2
        exit 5
    fi
fi

submitted="$(git rev-parse HEAD)"
rc=0
"$bx_bin" --land "$submitted" || rc=$?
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

git fetch -q origin main
# Every commit of the item landed, merged onto the tip by the integrator (`strategy = "merge"`
# in bx.toml), so origin/main holds all of them and the round it filed. A branch still at the
# submitted commit moves there and loses nothing; one that gained a commit while the item
# waited is rebased, and git skips the landed commits because origin/main already reaches them.
if [[ "$(git rev-parse HEAD)" == "$submitted" ]]; then
    git reset -q --keep origin/main
elif ! git rebase -q origin/main; then
    git rebase --abort
    echo "land: the item landed; moving this branch onto origin/main conflicted and was aborted" >&2
    echo "      (\`git rebase origin/main\` by hand takes up from there)" >&2
    exit 4
fi
echo "land: landed; this branch is at $(git rev-parse --short=9 HEAD), on origin/main"
