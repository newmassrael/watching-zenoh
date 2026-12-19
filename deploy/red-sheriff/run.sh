#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# One reading of the red sheriff (docs/design/red-lifecycle.md 5), what wz-red-sheriff.service
# runs: the sheriff's clone moved onto origin/main, `red_life.py --forms --land` (the forms past the
# landings' cut, compiled at main's tip), then `red_life.py --sheriff --land`, which reads
# main's hosted runs and, when a row of deploy/red-lanes.json changes, commits that file alone and
# lands it as an item (scripts/land.sh), waiting for its end. A reading that changes nothing lands
# nothing.
#
# The clone is the sheriff's alone: this moves its HEAD, and refuses one with uncommitted changes.
#
# Environment (install.sh writes it):
#   WZ_SHERIFF_CLONE  the clone (required)
#   WZ_SHERIFF_REPO   OWNER/NAME of the GitHub repository (optional: else origin's)
#   PATH              holding `gh`, logged in, and `bx`
#
# Exit codes: red_life.py's (0 landed or nothing to land, 1 the queue returned the item); 2 the
# clone, gh or bx is missing or the clone is not clean.

set -euo pipefail

clone="${WZ_SHERIFF_CLONE:-}"
if [[ -z "$clone" || ! -d "$clone/.git" && ! -f "$clone/.git" ]]; then
    echo "red-sheriff: WZ_SHERIFF_CLONE names no clone (${clone:-unset})" >&2
    exit 2
fi
cd "$clone"
for tool in gh bx python3; do
    if ! command -v "$tool" >/dev/null; then
        echo "red-sheriff: no $tool on PATH ($PATH)" >&2
        exit 2
    fi
done
if [[ -n "$(git status --porcelain)" ]]; then
    echo "red-sheriff: $clone has uncommitted changes, so a reading's commit would not be its own" >&2
    exit 2
fi

git fetch -q origin main
git switch -q --detach origin/main

# A reading's branch whose item landed is on main and says nothing more; one the queue returned
# stays, for its owner to read, and is named here.
while IFS= read -r branch; do
    git branch -q -d "$branch"
done < <(git for-each-ref --format='%(refname:short)' --merged origin/main 'refs/heads/red-sheriff-*')
while IFS= read -r branch; do
    echo "red-sheriff: $branch did not land (returned by the queue); it is kept for reading"
done < <(git for-each-ref --format='%(refname:short)' --no-merged origin/main 'refs/heads/red-sheriff-*')

# The forms past a landing's cut (pre-push gate 1l compiles the first ones), compiled at main's tip;
# a form that does not compile is a row its landing's item owns (`red_life.py`, "Forms red after
# their landing"). Its end holds no reading of the hosted runs, which starts again from main.
if ! python3 -I scripts/lib/red_life.py --forms --land; then
    echo "red-sheriff: the forms past the cut were not all read or landed (above)" >&2
fi
git fetch -q origin main
git switch -q --detach origin/main

args=(--sheriff --land)
if [[ -n "${WZ_SHERIFF_REPO:-}" ]]; then
    args+=(--repo "$WZ_SHERIFF_REPO")
fi
exec python3 -I scripts/lib/red_life.py "${args[@]}"
