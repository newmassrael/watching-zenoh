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
# pico-api-coop-nostd (api) and the DLL of the pico C ABI (ship), host-peer-admin for x64 Windows,
# linked on the build machine as Layer C1pd links it (scripts/lib/ship_image.py). A change lands when
# none of them grows against its merge base: neither its flash (text, rodata, data.rel.ro and data)
# nor its static RAM (data and bss), each the sum of the library's sections of that part
# (scripts/lib/size_verdict.py). The symbols that moved are the attribution of a move, never its
# measure: a literal no symbol names counts in no symbol, so a move of one into a named table reads
# as growth by symbols and is none by sections.
#
# The DLL's profile is the one HEAD's row of the images' forms names (deploy/image_forms.toml,
# `pico-ship-dll`), at the base and at the head alike, so a verdict is of one profile.
#
# Each image is the product of a bx action, size-<image> (bx.toml; scripts/lib/size_image.py),
# taken with `bx --product size-<image> --at HEAD --source measured=<commit> --source
# toolchain=<commit>` (bx docs/rfc/0105, 18; docs/rfc/0107, 4.5.4): HEAD is
# the driver, whose declaration and program build every tree, and the measured tree is a source, so
# a base older than the actions is built as a head is. The commit named to bx is the projection of the one
# measured on what an image is built from (scripts/lib/size_inputs.py). bx keys a product by what the image is built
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
# Every image of both sides is asked of bx at once, each a wait of its own in the fleet's queue: one
# asked after the other ended waited there again, some half an hour for two minutes of building, eight
# times in a row. bx answers a kept product at once and makes the rest once each. An image is judged
# and printed as soon as its two sides are laid, whatever the others still wait for; one with a side bx
# laid no product of is said when that is known, by why (`lay`), and the others are judged all the
# same: a side whose build failed is its commit's fault (exit 3), any other the machine's (exit 2). A
# verdict that is stopped (INT, TERM, HUP) gives back what it asked for: it ends each of its calls of
# bx and waits for them, and bx ends a call's run with the call (bx docs/rfc/0105, 18).
#
# Prints, per image, its flash and RAM at the base and at HEAD with the parts that moved, what is
# not judged (the other allocated sections, the sum of the symbols), the symbols that grew most when
# the image grew, and writes the whole per-symbol difference under $WZ_SIZE_RECEIPTS/diff, beside the
# receipts read, $WZ_SIZE_RECEIPTS/<tree>/<image>.r3.<key>. That directory keeps what was used last, up
# to a limit (scripts/lib/plan_store.py, LIMITS), and lets go of the rest as a receipt is written.
#
# With SIZE_VERDICT_ASM set to an extended regular expression, the code of each function whose name
# objdump gives (demangled) it matches is written of the base's image and of the head's beside the
# per-symbol difference, as $WZ_SIZE_RECEIPTS/diff/<base tree>-<head tree>-<image>.asm.base and
# .asm.head: `objdump -d --no-show-raw-insn -C` of the file each product keeps beside its receipt
# (scripts/lib/size_image.py, "The build"), the size telling how much moved and the code what it
# became. A name is one objdump labels, so an image without a symbol table gives few. Unset, nothing
# is disassembled.
# Exit: 0 no image grew; 1 an image grew; 2 a measurement could not be made, or its pair was built by
# different tools, whatever the images measured say, or HEAD has more than one merge base with origin
# main; 3 an image of a side did not build, whatever the others say; 129, 130 or 143 it was stopped.
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"
RECEIPTS="${WZ_SIZE_RECEIPTS:-$HOME/.cache/watching-zenoh/size-receipts}"
BX="$(command -v bx || printf '%s' "$HOME/.local/bin/bx")"

# The bx action of each image (bx.toml [actions.size-*]).
declare -A ACTION=([nostd]=size-nostd [pdef]=size-pdef [api]=size-api [ship]=size-ship)

die() { echo "size-verdict: $*" >&2; exit 2; }
# fault <why>: an image that is not measured. It is said and the others are judged.
faulted=0
fault() { echo "size-verdict: $*" >&2; faulted=1; }
# unbuilt <why>: an image a commit does not build. It is said and the others are judged.
broken=0
unbuilt() { echo "size-verdict: $*" >&2; broken=1; }

# The calls of bx that run, each the process of one and the product it asks for.
declare -A RUNS=()
# What a verdict lays and writes for itself, taken away at its exit; a product is laid read-only.
scratch="$(mktemp -d)"
# shellcheck disable=SC2329  # the trap below runs it
leave() {
    trap '' INT TERM HUP
    if [ "${#RUNS[@]}" -gt 0 ]; then
        kill -TERM "${!RUNS[@]}" 2>/dev/null || true
        wait "${!RUNS[@]}" 2>/dev/null || true
    fi
    chmod -R u+w "$scratch" 2>/dev/null || true
    rm -rf "$scratch"
}
trap leave EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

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
# One merge base or none measured: a head that merged main after main took some of its commits has
# two or more (a criss-cross), and against any one of them the diff counts what main already holds
# as this head's, so no one of them is the head's share.
bases="$(git merge-base --all "$head" "$main_tip")" || die "HEAD has no merge base with origin main ($main_tip)"
read -r -a base_list <<<"$(printf '%s' "$bases" | tr '\n' ' ')"
if [ "${#base_list[@]}" -ne 1 ]; then
    named="$(for b in "${base_list[@]}"; do git rev-parse --short=10 "$b"; done | tr '\n' ' ')"
    die "HEAD has ${#base_list[@]} merge bases with origin main ($(git rev-parse --short=10 "$main_tip")): ${named% }; against any one the diff counts what main already holds as this branch's, so nothing is measured: merge origin/main into HEAD to make the base one"
fi
base="${base_list[0]}"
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

# projected <commit>: the commit the images are built from in its place, which holds of <commit> what an image
# is built from (scripts/lib/size_inputs.py), so a commit that moved nothing of that is the product another was.
declare -A PROJECTED=()
projected() {
    PROJECTED[$1]="$(python3 "$ROOT/scripts/lib/size_inputs.py" --commit "$1")" \
        || die "what the images are built from of $(git rev-parse --short=10 "$1") could not be read"
}

# ask <image> <commit> <toolchain commit>: call bx for <image> built from <commit> with <toolchain
# commit>'s rust-toolchain.toml, and do not wait. Two commits that hold the same of what an image is
# built from are one product, asked for once: ASKED names the directory of each, ENDED its exit.
declare -A ASKED=() ENDED=()
ask() {
    local c="$1" rev="$2" tc="$3" product at
    product="$c ${PROJECTED[$rev]} $tc"
    [ -z "${ASKED[$product]:-}" ] || return 0
    at="$scratch/ask.${#ASKED[@]}"
    mkdir "$at"
    ASKED[$product]="$at"
    "$BX" --product "${ACTION[$c]}" --at "$driver" --source "measured=${PROJECTED[$rev]}" --source "toolchain=$tc" \
        --into "$at/laid" >"$at/said" 2>&1 &
    RUNS[$!]="$product"
}

# ended <image> <commit> <toolchain commit>: whether the call for that product has ended.
ended() { [ -n "${ENDED[$1 ${PROJECTED[$2]} $3]:-}" ]; }

# lay <image> <commit> <toolchain commit>: the receipt of the product ask called for, kept under <commit>'s
# tree; its path in $kept, and the image the product holds beside it in $laid (empty when it holds
# none). A product bx laid none of is said with what bx said, by the end of its call (bx docs/rfc/0105,
# 18): 1, the run that makes it failed, which is the commit's build and is said with where the run's
# whole output is; 3, none is kept and none was made; 2 or any other, it could not be measured.
kept=""
laid=""
lay() {
    local c="$1" rev="$2" tc="$3" product at rc rec tree made img of whole
    product="$c ${PROJECTED[$rev]} $tc"
    at="${ASKED[$product]}"
    rc="${ENDED[$product]}"
    if [ "$rc" -ne 0 ]; then
        # With no name of the module that made it: a program named outside a call of it is a run of any mode to the
        # reader of a lane's inputs (lane_digest.py), and the files that module leaves out would key the lane.
        of="built from its projection ${PROJECTED[$rev]}"
        case "$rc" in
            1)
                whole="$(sed -nE 's/.*its whole output: ([^)]+).*/\1/p' "$at/said" | tail -n 1)"
                unbuilt "$c of $(git rev-parse --short=10 "$rev") did not build (bx exit 1), $of; the build's whole output: ${whole:-bx named none}:" ;;
            3) fault "$c of $(git rev-parse --short=10 "$rev") is not kept and was not made (bx exit 3), $of:" ;;
            *) fault "$c of $(git rev-parse --short=10 "$rev") could not be measured (bx exit $rc), $of:" ;;
        esac
        tail -n 8 "$at/said" >&2
        return 1
    fi
    made=kept
    if grep -q '"made": *true' "$at/said"; then made=made; fi
    rec="$at/laid/products/${ACTION[$c]}/receipt"
    [ -f "$rec" ] || { fault "bx laid no receipt of $c of $(git rev-parse --short=10 "$rev") in $at/laid"; return 1; }
    laid=""
    for img in "$at/laid/products/${ACTION[$c]}/image".*; do
        if [ -f "$img" ]; then laid="$img"; fi
    done
    tree="$(git rev-parse "$rev^{tree}")"
    { printf 'HOST -\nTOOLCHAIN %s\n' "${BX_TOOLCHAIN:--}"; cat "$rec"; } >"$scratch/receipt"
    kept="$(python3 "$ROOT/scripts/lib/size_verdict.py" keep --receipts "$RECEIPTS" --tree "$tree" \
        --image "$c" "$scratch/receipt")" \
        || { fault "the receipt of $c of $(git rev-parse --short=10 "$rev") does not read"; return 1; }
    echo "size-verdict: $c of $(git rev-parse --short=10 "$rev") ($made by bx): $kept"
}

# share <image> <judged base receipt>: print the toolchain's share of <image>, from the base built by
# its own toolchain; a share that cannot be read is said so, and the verdict goes on.
share() {
    local c="$1" judged="$2" step verb a
    lay "$c" "$base" "$base" || return 0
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
    diff_file="$RECEIPTS/diff/${base_tree:0:12}-${head_tree:0:12}-$c.txt"
    python3 "$ROOT/scripts/lib/size_verdict.py" compare --label "$c" --diff "$diff_file" \
        "$base_sym" "$head_sym" || rc=$?
    case "$rc" in
        0) ;;
        1) grew=1 ;;
        *) fault "the $c receipts could not be read or compared"; return 0 ;;
    esac
    echo "      every symbol: $diff_file"
}

# disassemble <image> <base's file> <head's file>: the code of the functions SIZE_VERDICT_ASM names, of
# each side's image, written beside the per-symbol difference; a side bx laid no image of is said so.
# awk reads the expression from its environment, so its backslashes are the caller's.
disassemble() {
    local c="$1" side file whole into functions
    for side in base head; do
        file="$2"
        [ "$side" = base ] || file="$3"
        into="$RECEIPTS/diff/${base_tree:0:12}-${head_tree:0:12}-$c.asm.$side"
        if [ -z "$file" ]; then
            echo "      asm $side: bx laid no image of $c"
            continue
        fi
        whole="$scratch/$c.$side.objdump"
        objdump -d --no-show-raw-insn -C "$file" >"$whole" \
            || { fault "objdump could not read the $side image of $c"; continue; }
        awk '/^Disassembly of section / { keep = 0; next }
             /^[0-9a-f]+ <.*>:$/ { name = $0; sub(/^[0-9a-f]+ </, "", name); sub(/>:$/, "", name)
                                   keep = (name ~ ENVIRON["SIZE_VERDICT_ASM"]) }
             keep { print }' "$whole" >"$into" || die "SIZE_VERDICT_ASM is no expression awk reads"
        functions="$(grep -c '>:$' "$into" || true)"
        echo "      asm $side: $into ($functions function(s))"
    done
}

mkdir -p "$RECEIPTS/diff"
[ "$toolchain_moved" -eq 0 ] \
    || echo "size-verdict: the toolchain moves ($base_channel -> $head_channel): the base is judged built by $head_channel"
echo "size-verdict: HEAD $(git rev-parse --short=10 "$head") against merge base $(git rev-parse --short=10 "$base"), every build bound to toolchain ${BX_TOOLCHAIN:-none}"
projected "$base"
projected "$head"
for c in "${cases[@]}"; do
    ask "$c" "$base" "$head"
    ask "$c" "$head" "$head"
    [ "$toolchain_moved" -eq 0 ] || ask "$c" "$base" "$base"
done

# settle <image>: judge the pair of <image>, both of whose sides bx has answered for.
settle() {
    local c="$1" base_image head_image
    # Both sides, so that a verdict says all of what could not be measured.
    if ! lay "$c" "$base" "$head"; then
        lay "$c" "$head" "$head" || true
        return 0
    fi
    base_sym="$kept"
    base_image="$laid"
    lay "$c" "$head" "$head" || return 0
    head_sym="$kept"
    head_image="$laid"
    [ "$toolchain_moved" -eq 0 ] || share "$c" "$base_sym"
    judge "$c"
    [ -z "${SIZE_VERDICT_ASM:-}" ] || disassemble "$c" "$base_image" "$head_image"
}

# Each image as its calls end, asked for at intervals that grow to two seconds: `wait -n` of bash 5.1
# refuses a call that ended before it.
declare -A SETTLED=()
nap=0.1
while :; do
    running=" $(jobs -rp | tr '\n' ' ')"
    for pid in "${!RUNS[@]}"; do
        case "$running" in *" $pid "*) continue ;; esac
        rc=0
        wait "$pid" || rc=$?
        ENDED[${RUNS[$pid]}]="$rc"
        unset "RUNS[$pid]"
    done
    for c in "${cases[@]}"; do
        [ -z "${SETTLED[$c]:-}" ] || continue
        ended "$c" "$base" "$head" || continue
        ended "$c" "$head" "$head" || continue
        [ "$toolchain_moved" -eq 0 ] || ended "$c" "$base" "$base" || continue
        SETTLED[$c]=1
        settle "$c"
    done
    [ "${#RUNS[@]}" -gt 0 ] || break
    sleep "$nap"
    case "$nap" in 0.1) nap=0.2 ;; 0.2) nap=0.5 ;; 0.5) nap=1 ;; *) nap=2 ;; esac
done
[ "$broken" -eq 0 ] || exit 3
[ "$faulted" -eq 0 ] || exit 2
exit "$grew"
