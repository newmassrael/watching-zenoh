#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# One reading of the performance sheriff (docs/pico-perf-matrix.md section 7), what wz-perf-sheriff.service
# runs: the sheriff's clone moved onto origin/main, then `perf_landings.py --land`, which measures main's newest
# landing on each board against the last reading (each board's bx command, run in the base worktree moved to the
# commit), and, when a row of deploy/perf_landings.json changes, commits that file alone and lands it as an item
# (scripts/land.sh), waiting for its end. A reading that changes nothing lands nothing.
#
# The clone is the sheriff's alone: this moves its HEAD, and refuses one with uncommitted changes. Its base
# worktree is moved by perf_landings.py under its own lock.
#
# Environment (install.sh writes it):
#   WZ_PERF_SHERIFF_CLONE  the clone (required)
#   WZ_PERF_RECEIPTS       where readings and their logs are kept (optional: perf_landings.py's default)
#   WZ_PERF_BASE_WT        the base worktree commits are measured in (optional: the clone's perf-base)
#   WZ_PERF_HOST           the measurement machine a sampled board goes to, with BX_HOST_REASON (optional)
#   PATH                   holding `bx` and `bx-wt`
#
# Exit codes: perf_landings.py's (0 read or nothing to read, 1 the queue returned the item, 3 a board's
# newest landing could not be measured); 2 the clone, bx or bx-wt is missing or the clone is not clean.

set -euo pipefail

clone="${WZ_PERF_SHERIFF_CLONE:-}"
if [[ -z "$clone" || ! -d "$clone/.git" && ! -f "$clone/.git" ]]; then
    echo "perf-sheriff: WZ_PERF_SHERIFF_CLONE names no clone (${clone:-unset})" >&2
    exit 2
fi
cd "$clone"
for tool in bx bx-wt python3; do
    if ! command -v "$tool" >/dev/null; then
        echo "perf-sheriff: no $tool on PATH ($PATH)" >&2
        exit 2
    fi
done
if [[ -n "$(git status --porcelain)" ]]; then
    echo "perf-sheriff: $clone has uncommitted changes, so a reading's commit would not be its own" >&2
    exit 2
fi

git fetch -q origin main
git switch -q --detach origin/main

# A reading's branch whose item landed is on main and says nothing more; one the queue returned
# stays, for its owner to read, and is named here.
while IFS= read -r branch; do
    git branch -q -d "$branch"
done < <(git for-each-ref --format='%(refname:short)' --merged origin/main 'refs/heads/perf-sheriff-*')
while IFS= read -r branch; do
    echo "perf-sheriff: $branch did not land (returned by the queue); it is kept for reading"
done < <(git for-each-ref --format='%(refname:short)' --no-merged origin/main 'refs/heads/perf-sheriff-*')

exec python3 -I scripts/lib/perf_landings.py --land
