#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# Files the ledger round a commit carries as a descriptor, with the number the
# store gives it on THIS tree. The bx action `file-round` runs it on every queue
# candidate (`bx.toml`).
#
# ## Why this exists
#
# The queue integrator (`bx --land`, bx RFC 0024) cherry-picks a commit onto the
# remote tip and runs the repository's declared actions on the result; it has no
# files outside the commit and no say over the number. So the round has to be IN the
# commit, as data without its number (`scripts/land.sh` writes it from the author's
# append-round arguments), and the number has to be taken after the cherry-pick, on
# the candidate, where the store already holds every round that landed before it.
# That is a descriptor (`scripts/lib/round_descriptor.py` states its form) and this
# script: read the store's last round, file the descriptor as the next one, delete
# the descriptor. A candidate with no descriptor changes nothing.
#
# A descriptor may name others beside it that it leaves out (`leaves`,
# `round_descriptor.py`): rounds of items that came back, which its own tells again.
# They are deleted here with the rest and not filed. No item deletes one itself: git
# read that deletion and the new descriptor as a rename, and an item whose branch held
# the same old descriptor was returned for a conflict (2026-12-25).
#
# A gate written before its landing cannot know that number either, so its header cites
# `R<landing> (<item>)` (`scripts/lib/gate_provenance_lint.py`, its last section), and keeps it.
# Once the rounds are filed this writes the first of them as the row of each such gate in
# deploy/gate-landings.toml, the table only the filing writes, so the derived commit that carries
# the round carries the round of the gates that came with it, and gate 1d of the pre-push hook,
# which judges that commit for main, finds no placeholder without its row.
#
# The number is a function of the candidate's tree, which is what lets the
# integrator run this again on a rebased candidate and get the number that is right
# for the new base. Nothing outside the tree (an environment variable, a lock, a
# file of the author's) enters the filing.
#
# ## Usage
#
#   bash scripts/file-round.sh                    # file every pending descriptor
#   bash scripts/file-round.sh --check [<file>]   # dry run, files nothing
#
# Descriptors are `docs/rounds/pending/*.toml`, filed in name order, each with the
# next number. What an append would refuse (the impact ids, the home-path scan, the
# citation gates, the prose's shape) is asked of every descriptor before the first is
# filed, in one call of `append-round.sh`, so a landing of many rounds asks it once and
# one refused descriptor files none. `--check` stops there: it is the whole dry run. `scripts/land.sh` runs it before it
# submits an item, over the round it wrote and every descriptor the commit carries: a derive
# that fails here on one round ends the turn of every item judged beside it
# (docs/design/land-submit-side.md, 3). It needs mnemosyne-cli and the binary of
# tools/wz-verify, which bx makes where the machine has not kept it. With no file it checks
# every pending descriptor, and it is a no-op when there is none.
#
# A change of the store's inventory a commit carries is such a file too, `<slug>.inventory.toml`
# (`scripts/lib/inventory_edits.py` states its form), judged with the rounds and applied after them; it
# takes no number. `--check` of one also asks `reason_citation_gate.py`, which reads the inventory as
# the filing will leave it, whether each citation of a reason still stands in this tree. The filing does
# not: that gate reads the history, and the tree it would judge is the one the landing's gates judge.
#
# Exit codes: 0 done (or nothing pending); 1 a descriptor or the append refused;
# 2 usage.

set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

pending_dir="docs/rounds/pending"

check_only=0
files=()
while [[ $# -gt 0 ]]; do
    case "$1" in
    --check)
        check_only=1
        shift
        ;;
    -*)
        echo "file-round: unknown argument \`$1\` (see the header of scripts/file-round.sh)" >&2
        exit 2
        ;;
    *)
        files+=("$1")
        shift
        ;;
    esac
done
if [[ ${#files[@]} -gt 0 && $check_only -eq 0 ]]; then
    echo "file-round: a file is named only with --check; filing takes every pending descriptor" >&2
    exit 2
fi

if [[ ${#files[@]} -eq 0 ]]; then
    shopt -s nullglob
    files=("$pending_dir"/*.toml)
    shopt -u nullglob
fi
if [[ ${#files[@]} -eq 0 ]]; then
    echo "file-round: no pending descriptor; nothing to file"
    exit 0
fi

# The CLI this action declares (`[tools.mnemosyne-cli]` in bx.toml): the pin of mnemosyne.toml at
# `~/.local/mn/<pin>/bin`. bx checks it there on the machine that runs the action and does not put
# that directory on PATH, so a machine whose PATH has no mnemosyne-cli refused every round it was
# given (pc4, 2026-12-02, three items returned). Put first, it is also what append-round.sh and
# ledger-round.sh call.
mn_pin="$(sed -nE 's/^pin = "([0-9a-f]{40})"$/\1/p' "$repo_root/mnemosyne.toml")"
if [[ -n "$mn_pin" && -x "${MN_ROOT:-$HOME/.local/mn}/$mn_pin/bin/mnemosyne-cli" ]]; then
    PATH="${MN_ROOT:-$HOME/.local/mn}/$mn_pin/bin:$PATH"
fi
if ! command -v mnemosyne-cli >/dev/null 2>&1; then
    echo "file-round: FAIL mnemosyne-cli is not on PATH" >&2
    echo "  A gate that cannot read its input must not report green." >&2
    exit 1
fi
# shellcheck source=scripts/lib/ledger-round.sh
source "$repo_root/scripts/lib/ledger-round.sh"

mapfile -t files < <(printf '%s\n' "${files[@]}" | LC_ALL=C sort)

# Every descriptor in one call (`round_descriptor.py append`): what judges a round reads all of them
# once, nothing is filed when one is refused, and each refusal names its descriptor and line.
if [[ $check_only -eq 1 ]]; then
    python3 -I "$repo_root/scripts/lib/round_descriptor.py" append --check "${files[@]}" || exit 1
    if [[ " ${files[*]}" == *.inventory.toml* ]]; then
        python3 "$repo_root/scripts/lib/reason_citation_gate.py" --check || exit 1
    fi
    exit 0
fi

rounds=0
for descriptor in "${files[@]}"; do
    [[ "$descriptor" == *.inventory.toml ]] || rounds=$((rounds + 1))
done

# shellcheck disable=SC2329  # run by `part`
read_last() { last="$(wz_last_round)"; }
last=""
part "last round" read_last
[[ -n "$last" ]] || { echo "file-round: the store lists no ledger round" >&2; exit 1; }
# The round the gate headers of this landing cite: the first one it files.
first_round=$((last + 1))
echo "file-round: filing the pending rounds from ledger round $first_round, and the inventory edits beside them"
# What this takes past append-round.sh's own line is the reading of the descriptors, and the wait for this machine's memory.
part "rounds" python3 -I "$repo_root/scripts/lib/round_descriptor.py" append --first "$first_round" "${files[@]}" || exit 1
for descriptor in "${files[@]}"; do
    rm -- "$descriptor"
done
# Without a round there is none a gate's header could cite.
if [[ $rounds -gt 0 ]]; then
    part "gate landings" python3 -I "$repo_root/scripts/lib/gate_provenance_lint.py" --fill "$first_round" || exit 1
fi
# Said of a filing that was made alone: what was refused stands last (`round_descriptor.py`).
say_took file-round
