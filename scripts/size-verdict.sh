#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# size-verdict.sh -- the size of HEAD's three judged images against its merge base with
# origin/main, measured once per tree.
#
# Usage: bash scripts/size-verdict.sh [--base REV] [--head REV] [nostd|pdef|api ...]
#        (all three images when none is named)
#
# --base measures against REV in place of the merge base; --head measures REV in place of HEAD,
# built in the base worktree as a base is, so a commit already landed is read against its parent
# without moving the caller's checkout.
#
# A landing is judged by three images: pico-client-coop-nostd (nostd), pico-default (pdef) and
# pico-api-coop-nostd (api). A change lands when none of them grows against its merge base. Each
# image is built through bx by scripts/lib/capability_cost_gate.py and its defined symbols are kept
# as a receipt, $WZ_SIZE_RECEIPTS/<tree>/<image>.sym, keyed by the git tree of the commit measured.
# A tree measured once on this machine is read, never built again: the author measuring its own tip
# and the landing judging that tip spend one build between them (owner decision 2026-12-06).
#
# HEAD must be committed (a dirty tree has no tree id to key a receipt by) with its submodules at
# the commit's pointers (`bx-wt submodules .` puts them there). The merge base is measured in the
# machine's base worktree, $WZ_SIZE_BASE_WT, moved to each base under a lock; the caller's checkout
# is never moved.
#
# Prints, per image, the byte sum of its symbols at the base and at HEAD, the difference and the
# symbols that grew most, and writes the whole per-symbol difference under $WZ_SIZE_RECEIPTS/diff.
# Exit: 0 no image grew; 1 an image grew; 2 a measurement could not be made.
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"
COMMON="$(cd "$(git rev-parse --git-common-dir)" && pwd)"
MAIN_CHECKOUT="$(dirname "$COMMON")"
RECEIPTS="${WZ_SIZE_RECEIPTS:-$HOME/.cache/watching-zenoh/size-receipts}"
BASE_WT="${WZ_SIZE_BASE_WT:-$MAIN_CHECKOUT/.claude/worktrees/size-base}"
BX="$(command -v bx || printf '%s' "$HOME/.local/bin/bx")"
# The memory one image's build holds, stated because bx learns a command's need from past runs of the
# same words and guessed this one from others: a guess of 1239 MB was killed for memory (2026-12-09).
# The floor is above every peak recorded, 0.60 to 1.71 GB over thirteen builds on three machines; a
# build that is not moldable holds in any grant from the floor up (bx docs/rfc/0021, 4.1).
IMAGE_FLOOR_MB=2048
IMAGE_WANT_MB=3072

declare -A IMAGE=([nostd]=pico-client-coop-nostd [pdef]=pico-default [api]=pico-api-coop-nostd)

die() { echo "size-verdict: $*" >&2; exit 2; }

base_rev="" head_rev=""
cases=()
while [ $# -gt 0 ]; do
    case "$1" in
        --base) [ $# -ge 2 ] || die "--base takes a revision"; base_rev="$2"; shift 2 ;;
        --head) [ $# -ge 2 ] || die "--head takes a revision"; head_rev="$2"; shift 2 ;;
        *) cases+=("$1"); shift ;;
    esac
done
[ ${#cases[@]} -gt 0 ] || cases=(nostd pdef api)
for c in "${cases[@]}"; do
    [ -n "${IMAGE[$c]:-}" ] || die "no image '$c': name nostd, pdef or api"
done

if [ -z "$head_rev" ]; then
    [ -z "$(git status --porcelain --untracked-files=no --ignore-submodules=all)" ] \
        || die "HEAD has uncommitted changes; a receipt is keyed by a commit's tree, so commit first"
    if git submodule status | grep -q '^+'; then
        die "a submodule is not at the commit's pointer; run 'bx-wt submodules .' first"
    fi
fi

# The program bx runs for one image: build it and print its defined symbols as SYM lines.
image_program() {
    cat <<EOF
import subprocess, sys
sys.path.insert(0, 'scripts/lib')
import capability_cost_gate as g
env, prefixes = g.build_env()
case = next(c for c in g.CASES if c.id == '$1')
g.build(case, env, prefixes)
plan = g.case_build(case, env, prefixes=prefixes)
lib = g.SHIPPED_TARGET / case.id / plan.lib.name
out = subprocess.run(['nm', '-S', '-C', '--size-sort', '-t', 'd', '--defined-only', str(lib)],
                     capture_output=True, text=True, check=True).stdout
for line in out.splitlines():
    p = line.split(None, 3)
    if len(p) == 4 and p[2] in 'tTrRdDbB':
        print('SYM', int(p[1]), p[2], p[3])
EOF
}

# receipt <dir> <image>: the path of the receipt of <dir>'s HEAD tree for <image>, built when absent.
receipt() {
    local dir="$1" c="$2" tree out log full
    tree="$(git -C "$dir" rev-parse 'HEAD^{tree}')"
    out="$RECEIPTS/$tree/$c.sym"
    if [ -s "$out" ]; then printf '%s\n' "$out"; return 0; fi
    mkdir -p "$RECEIPTS/$tree"
    log="$(mktemp)"
    # shellcheck disable=SC2016  # $1 is the inner shell's, given after it
    if ! (cd "$dir" && "$BX" --memory-floor "$IMAGE_FLOOR_MB" --memory-want "$IMAGE_WANT_MB" \
            --label "size-$c-${tree:0:10}" -- \
            bash -c 'bash scripts/provision-kconfiglib.sh >/dev/null && python3 -c "$1"' _ \
            "$(image_program "${IMAGE[$c]}")") >"$log" 2>&1; then
        echo "size-verdict: building $c at $(git -C "$dir" rev-parse --short HEAD) failed:" >&2
        tail -n 5 "$log" >&2
        rm -f "$log"
        return 1
    fi
    full="$(sed -nE 's/.*full log: ([^[:space:]]+).*/\1/p' "$log" | tail -n 1)"
    rm -f "$log"
    [ -n "$full" ] && [ -f "$full" ] || { echo "size-verdict: bx named no log for $c" >&2; return 1; }
    grep -E '^SYM [0-9]+ ' "$full" >"$out.$$" || true
    if [ ! -s "$out.$$" ]; then
        rm -f "$out.$$"
        echo "size-verdict: no symbols in $full" >&2
        return 1
    fi
    mv "$out.$$" "$out"
    printf '%s\n' "$out"
}

# Into FETCH_HEAD alone: origin/main is every worktree's, and two fetches that move it race.
git fetch -q --refmap= origin main || die "could not fetch origin main"
main_tip="$(git rev-parse --verify 'FETCH_HEAD^{commit}')" || die "the fetch of origin main left no FETCH_HEAD"
head="$(git rev-parse --verify "${head_rev:-HEAD}^{commit}")" || die "no commit '${head_rev:-HEAD}'"
if [ -n "$base_rev" ]; then
    base="$(git rev-parse --verify "$base_rev^{commit}")" || die "no commit '$base_rev'"
else
    base="$(git merge-base "$head" "$main_tip")" || die "HEAD has no merge base with origin main ($main_tip)"
fi
base_tree="$(git rev-parse "$base^{tree}")"
head_tree="$(git rev-parse "$head^{tree}")"

# measured_in_base_wt <commit> <what>: its receipts, built in the base worktree under that worktree's
# lock when one is missing, so two base worktrees are read side by side.
measured_in_base_wt() {
    local rev="$1" what="$2" tree missing=0 c
    tree="$(git rev-parse "$rev^{tree}")"
    for c in "${cases[@]}"; do [ -s "$RECEIPTS/$tree/$c.sym" ] || missing=1; done
    [ "$missing" -eq 1 ] || return 0
    [ -d "$BASE_WT" ] || die "no base worktree at $BASE_WT (make it once: bx-wt new size-base)"
    mkdir -p "$RECEIPTS"
    exec 9>"$RECEIPTS/base.$(basename "$BASE_WT").lock"
    flock 9
    git -C "$BASE_WT" checkout -q --detach "$rev" || die "could not move $BASE_WT to $rev"
    (cd "$MAIN_CHECKOUT" && bx-wt submodules "$BASE_WT" >/dev/null) \
        || die "could not put $BASE_WT's submodules at $rev's pointers"
    for c in "${cases[@]}"; do
        receipt "$BASE_WT" "$c" >/dev/null || die "the $what's $c image could not be measured"
    done
    flock -u 9
}

measured_in_base_wt "$base" "base"
[ -z "$head_rev" ] || measured_in_base_wt "$head" "head"

mkdir -p "$RECEIPTS/diff"
grew=0
echo "size-verdict: ${head_rev:-HEAD} $(git rev-parse --short=10 "$head") against ${base_rev:+base}${base_rev:-merge base} $(git rev-parse --short=10 "$base")"
for c in "${cases[@]}"; do
    if [ -n "$head_rev" ]; then
        head_sym="$RECEIPTS/$head_tree/$c.sym"
    else
        head_sym="$(receipt "$ROOT" "$c")" || die "HEAD's $c image could not be measured"
    fi
    base_sym="$RECEIPTS/$base_tree/$c.sym"
    diff_file="$RECEIPTS/diff/${base_tree:0:12}-${head_tree:0:12}-$c.txt"
    # Sum each symbol (kind and name) on each side; print the totals, then each symbol that moved.
    awk 'FNR == 1 { side++ }
         { key = $3; for (i = 4; i <= NF; i++) key = key " " $i
           if (side == 1) { a[key] += $2; sa += $2 } else { b[key] += $2; sb += $2 } }
         END { printf "TOTAL %d %d %d\n", sa, sb, sb - sa
               for (k in a) if (!(k in b)) printf "%d\t%s\n", -a[k], k
               for (k in b) if (b[k] != a[k]) printf "%d\t%s\n", b[k] - a[k], k }' \
        "$base_sym" "$head_sym" >"$diff_file.$$"
    read -r _ total_base total_head delta < <(head -n 1 "$diff_file.$$")
    tail -n +2 "$diff_file.$$" | sort -t "$(printf '\t')" -k1,1nr >"$diff_file"
    rm -f "$diff_file.$$"
    printf '  %-6s base %d  head %d  delta %+d\n' "$c" "$total_base" "$total_head" "$delta"
    if [ "$delta" -gt 0 ]; then
        grew=1
        head -n 5 "$diff_file" | cut -c1-160 | sed 's/^/      /'
    fi
    echo "      every symbol: $diff_file"
done
exit "$grew"
