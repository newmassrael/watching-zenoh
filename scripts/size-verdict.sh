#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# size-verdict.sh -- the size of HEAD's judged images against its merge base with origin/main, each
# image a product bx makes once in the fleet for what it is built from.
#
# Usage: bash scripts/size-verdict.sh [nostd|pdef|api|ship ...]
#        (every image when none is named)
#
# The base is the merge base a command computes, never one named by hand. A commit that landed is
# read against its first parent by the postsubmit tier, at every landing of main (Layer C1ls,
# scripts/lib/landing_size.py, docs/design/size-per-landing.md), and not here.
#
# A landing is judged by four images: pico-client-coop-nostd (nostd), pico-default (pdef),
# pico-api-coop-nostd (api) and the release's own DLL (ship), host-peer-ext-admin for x64 Windows,
# linked on the build machine as Layer C1pd links it (scripts/lib/ship_image.py). A change lands when
# none of them grows against its merge base: neither its flash (text, rodata, data.rel.ro and data)
# nor its static RAM (data and bss), each the sum of the library's sections of that part
# (scripts/lib/size_verdict.py). The symbols that moved are the attribution of a move, never its
# measure: a literal no symbol names counts in no symbol, so a move of one into a named table reads
# as growth by symbols and is none by sections.
#
# The release's profile gains capabilities, so its DLL is judged at one set of them: where the
# base's and the head's differ, both are read as built with the capabilities they share, and that
# pair must not grow. What the capabilities the change turned on add to the head's DLL is their
# value, which the same change states, with why, in deploy/ship_capabilities.toml
# (scripts/lib/size_verdict.py, "A capability turned on"); a value not stated is exit 1 as a growth
# is, and the row to commit is printed.
#
# Each image is the product of a bx action, size-<image> (bx.toml; scripts/lib/size_image.py),
# taken with `bx --product size-<image> --at HEAD --source measured=<commit> --source
# toolchain=<commit> [--source peer=<commit>]` (bx docs/rfc/0105, 18; docs/rfc/0107, 4.5.4): HEAD is
# the driver, whose declaration and program build every tree, and the measured tree is a source, so
# a base older than the actions is built as a head is. bx keys a product by what the image is built
# from and by the system tools it is bound to, makes it once in the fleet and keeps it: the author
# measuring its own tip, the landing judging that tip and every landing over one base spend one build
# of each. No tree of this machine is moved: the caller's checkout is read for its objects alone.
#
# The images of the cost gate are built with the C compiler HEAD pins (scripts/lib/pinned_cc.py): the
# actions size-nostd, size-pdef and size-api declare it, so bx places both sides where it is, and
# size_image.py gives it to the build or refuses a machine without it by name.
#
# Every build of a verdict is bound to one set of system tools, the one bx says it would choose
# (`bx --explain-toolchain`), unless the caller binds one (BX_TOOLCHAIN), so a base and a head are
# built under one wherever bx places each (bx docs/rfc/0078, 4.10). Each receipt still names the tools
# that built it, and a pair whose fingerprints differ is exit 2, never compared.
#
# A landing that moves the toolchain (its rust-toolchain.toml names another channel than the base's)
# is judged against the base built by the head's toolchain (the action's toolchain source is the
# head), with its denied lints as warnings, which its receipt says (scripts/lib/size_image.py). The
# base built by its own toolchain gives the toolchain's share, one line per image, which is said and
# not judged; a share that cannot be read is said so, and the verdict goes on.
#
# HEAD must be committed (the driver is a commit, and a receipt is keyed by a commit's tree).
#
# Prints, per image, its flash and RAM at the base and at HEAD with the parts that moved, what is
# not judged (the other allocated sections, the sum of the symbols), the symbols that grew most when
# the image grew, and writes the whole per-symbol difference under $WZ_SIZE_RECEIPTS/diff, the one
# thing a verdict keeps on the machine it runs on, held to its budget (scripts/lib/cache_budget.py).
# The receipts it compares are laid in its scratch and go with it: bx keeps each at the site as the
# product of its action, and `bx --product size-<image> --at <driver> --source measured=<commit>
# --source toolchain=<commit> --into <dir>` lays one again without building it
# (docs/design/workstation-cache-placement.md).
# Exit: 0 no image grew; 1 an image grew, or the DLL has a capability turned on whose value is not
# stated; 2 a measurement could not be made, or its pair was built by different tools.
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"
RECEIPTS="${WZ_SIZE_RECEIPTS:-$HOME/.cache/watching-zenoh/size-receipts}"
DIFFS="$RECEIPTS/diff"
BX="$(command -v bx || printf '%s' "$HOME/.local/bin/bx")"

# The bx action of each image (bx.toml [actions.size-*]).
declare -A ACTION=([nostd]=size-nostd [pdef]=size-pdef [api]=size-api [ship]=size-ship)
SHIP_VALUES=deploy/ship_capabilities.toml

die() { echo "size-verdict: $*" >&2; exit 2; }

# What a verdict lays and writes for itself, taken away at its exit; a product is laid read-only.
scratch="$(mktemp -d)"
trap 'chmod -R u+w "$scratch" 2>/dev/null || true; rm -rf "$scratch"' EXIT
# The receipts of this verdict, by tree, as size_verdict.py keeps them; they go with the scratch.
held="$scratch/receipts"

cases=("$@")
[ ${#cases[@]} -gt 0 ] || cases=(nostd pdef api ship)
for c in "${cases[@]}"; do
    [ -n "${ACTION[$c]:-}" ] || die "no image '$c': name nostd, pdef, api or ship"
done

[ -z "$(git status --porcelain --untracked-files=no --ignore-submodules=all)" ] \
    || die "HEAD has uncommitted changes; a receipt is keyed by a commit's tree, so commit first"

# Into FETCH_HEAD alone: origin/main is every worktree's, and two fetches that move it race.
git fetch -q --refmap= origin main || die "could not fetch origin main"
main_tip="$(git rev-parse --verify 'FETCH_HEAD^{commit}')" || die "the fetch of origin main left no FETCH_HEAD"
driver="$(git rev-parse --verify 'HEAD^{commit}')" || die "HEAD is no commit"
head="$driver"
base="$(git merge-base "$head" "$main_tip")" || die "HEAD has no merge base with origin main ($main_tip)"
base_tree="$(git rev-parse "$base^{tree}")"
head_tree="$(git rev-parse "$head^{tree}")"

# channel <commit>: the toolchain channel <commit>'s rust-toolchain.toml names.
channel() { { git show "$1:rust-toolchain.toml" 2>/dev/null || true; } | sed -nE 's/^channel *= *"([^"]+)".*/\1/p'; }
base_channel="$(channel "$base")"
head_channel="$(channel "$head")"
[ -n "$base_channel" ] && [ -n "$head_channel" ] \
    || die "rust-toolchain.toml names no channel at the base or the head"
toolchain_moved=0
[ "$base_channel" = "$head_channel" ] || toolchain_moved=1

# The one set of system tools every build of this verdict is bound to: the caller's, else the one bx
# says a call that names none is bound to. A fleet that records none leaves the builds unbound.
if [ -z "${BX_TOOLCHAIN:-}" ]; then
    chosen="$("$BX" --explain-toolchain 2>/dev/null || true)"
    BX_TOOLCHAIN="$(printf '%s\n' "$chosen" | sed -nE 's/^chosen fingerprint=([0-9a-f]{16}).*/\1/p' | tail -n 1)"
fi
if [ -n "$BX_TOOLCHAIN" ]; then
    export BX_TOOLCHAIN
else
    unset BX_TOOLCHAIN
fi

# lay <image> <kept as> <commit> <toolchain commit> [peer commit]: the receipt of <image> built from
# <commit> with <toolchain commit>'s rust-toolchain.toml (and, for the DLL, with the capabilities
# <peer commit>'s profile shares, <commit>'s own when none is named), taken from bx and kept for
# this verdict under <kept as> and <commit>'s tree; its path in $kept. A product bx could not make or
# lay is exit 2, with what bx said.
kept=""
lay() {
    local c="$1" as="$2" rev="$3" tc="$4" peer="${5:-$3}" into said rc=0 rec tree made
    into="$(mktemp -d "$scratch/laid.XXXXXX")"
    said="$scratch/said"
    local sources=(--source "measured=$rev" --source "toolchain=$tc")
    [ "$c" != ship ] || sources+=(--source "peer=$peer")
    "$BX" --product "${ACTION[$c]}" --at "$driver" "${sources[@]}" --into "$into" >"$said" 2>&1 || rc=$?
    if [ "$rc" -ne 0 ]; then
        echo "size-verdict: $c of $(git rev-parse --short=10 "$rev") could not be measured (bx exit $rc):" >&2
        tail -n 8 "$said" >&2
        exit 2
    fi
    made=kept
    if grep -q '"made": *true' "$said"; then made=made; fi
    rec="$into/products/${ACTION[$c]}/receipt"
    [ -f "$rec" ] || die "bx laid no receipt of $c of $(git rev-parse --short=10 "$rev") in $into"
    tree="$(git rev-parse "$rev^{tree}")"
    { printf 'HOST -\nTOOLCHAIN %s\n' "${BX_TOOLCHAIN:--}"; cat "$rec"; } >"$scratch/receipt"
    kept="$(python3 "$ROOT/scripts/lib/size_verdict.py" keep --receipts "$held" --tree "$tree" \
        --image "$as" "$scratch/receipt")" || die "the receipt of $c of $(git rev-parse --short=10 "$rev") does not read"
    echo "size-verdict: $as of $(git rev-parse --short=10 "$rev") ($made by bx, kept at the site)"
}

# share <image> <judged base receipt>: print the toolchain's share of <image>, from the base built by
# its own toolchain; a share that cannot be read is said so, and the verdict goes on.
share() {
    local c="$1" judged="$2" step verb a
    lay "$c" "$c" "$base" "$base"
    step="$(python3 "$ROOT/scripts/lib/size_verdict.py" share "$kept" "$judged")" || {
        echo "  $c toolchain share: not read: a receipt could not be read"
        return 0
    }
    IFS=$'\t' read -r verb a <<<"$step"
    case "$verb" in
        share) printf '  %-6s %s\n' "$c" "$a" ;;
        *) echo "  $c toolchain share: not read: $a" ;;
    esac
}

# judge <image>: compare $base_sym and $head_sym, the pair of <image>, and set $grew when it grew.
grew=0
judge() {
    local c="$1" diff_file rc=0
    diff_file="$DIFFS/${base_tree:0:12}-${head_tree:0:12}-$c.txt"
    python3 "$ROOT/scripts/lib/size_verdict.py" compare --label "$c" --diff "$diff_file" \
        "$base_sym" "$head_sym" || rc=$?
    case "$rc" in
        0) ;;
        1) grew=1 ;;
        *) die "the $c receipts could not be read or compared" ;;
    esac
    echo "      every symbol: $diff_file"
}

# ship_verdict: the verdict of the DLL from its whole pair, $base_sym and $head_sym: judged as it is
# when both sides have one set of capabilities, else at the set they share, each side's DLL of them
# its whole one where it has no other and else built with the other side as its peer, the value of
# what the head turned on held to the head's own rows of $SHIP_VALUES (none where its tree has no
# such file).
ship_verdict() {
    local base_whole="$base_sym" head_whole="$head_sym" step verb name common at_base at_head rc=0
    step="$(python3 "$ROOT/scripts/lib/size_verdict.py" common --receipts "$held" --image ship \
        --base-tree "$base_tree" --head-tree "$head_tree" "$base_whole" "$head_whole")" \
        || die "the ship receipts could not be read"
    IFS=$'\t' read -r verb name common at_base at_head <<<"$step"
    if [ "$verb" = split ]; then
        echo "size-verdict: ship: the base and the head share the capabilities $common"
        if [ "$at_base" = - ]; then
            lay ship "$name" "$base" "$head" "$head"
            at_base="$kept"
        fi
        if [ "$at_head" = - ]; then
            lay ship "$name" "$head" "$head" "$base"
            at_head="$kept"
        fi
        base_sym="$at_base" head_sym="$at_head"
        judge "$name"
    else
        judge ship
    fi
    git show "$head:$SHIP_VALUES" >"$scratch/values" 2>/dev/null || printf '# no row\n\n' >"$scratch/values"
    python3 "$ROOT/scripts/lib/size_verdict.py" value --label ship --rows "$scratch/values" \
        "$base_whole" "$head_sym" "$head_whole" || rc=$?
    case "$rc" in
        0) ;;
        1) grew=1 ;;
        *) die "the value of the capabilities turned on could not be read" ;;
    esac
}

mkdir -p "$DIFFS"
[ "$toolchain_moved" -eq 0 ] \
    || echo "size-verdict: the toolchain moves ($base_channel -> $head_channel): the base is judged built by $head_channel"
echo "size-verdict: HEAD $(git rev-parse --short=10 "$head") against merge base $(git rev-parse --short=10 "$base"), every build bound to toolchain ${BX_TOOLCHAIN:-none}"
for c in "${cases[@]}"; do
    lay "$c" "$c" "$base" "$head"
    base_sym="$kept"
    lay "$c" "$c" "$head" "$head"
    head_sym="$kept"
    [ "$toolchain_moved" -eq 0 ] || share "$c" "$base_sym"
    if [ "$c" = ship ]; then ship_verdict; else judge "$c"; fi
done
# The diffs kept are held to their budget, the ones just written spared by their age, and the
# receipts an older verdict kept here are let go (scripts/lib/cache_budget.py). A store that cannot
# be held is said and judges nothing.
budget="$ROOT/scripts/lib/cache_budget.py"
python3 "$budget" prune size-receipts/diff --dir "$DIFFS" \
    || echo "size-verdict: the diffs kept could not be held to their budget" >&2
python3 "$budget" prune size-receipts --dir "$RECEIPTS" \
    || echo "size-verdict: the receipts an older verdict kept could not be let go" >&2
exit "$grew"
