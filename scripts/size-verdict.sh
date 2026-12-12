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
# pico-api-coop-nostd (api). A change lands when none of them grows against its merge base: neither
# its flash (text, rodata, data.rel.ro and data) nor its static RAM (data and bss), each the sum of
# the library's sections of that part (scripts/lib/size_verdict.py). The symbols that moved are the
# attribution of a move, never its measure: a literal no symbol names counts in no symbol, so a
# move of one into a named table reads as growth by symbols and is none by sections. Each image is
# built through bx by scripts/lib/capability_cost_gate.py and its sections and defined symbols are
# kept as a receipt, $WZ_SIZE_RECEIPTS/<tree>/<image>.r2, keyed by the git tree of the commit
# measured and by the receipt's form (r2: sections and symbols; a receipt of an older form is not
# read, so its tree is built again).
# A tree measured once on this machine is read, never built again: the author measuring its own tip
# and the landing judging that tip spend one build between them (owner decision 2026-12-06).
#
# HEAD must be committed (a dirty tree has no tree id to key a receipt by) with its submodules at
# the commit's pointers (`bx-wt submodules .` puts them there). The merge base is measured in the
# machine's base worktree, $WZ_SIZE_BASE_WT, moved to each base under a lock; the caller's checkout
# is never moved.
#
# Prints, per image, its flash and RAM at the base and at HEAD with the parts that moved, what is
# not judged (the other allocated sections, the sum of the symbols), the symbols that grew most when
# the image grew, and writes the whole per-symbol difference under $WZ_SIZE_RECEIPTS/diff.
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

# The form of a receipt, in its file name: a receipt of another form is never read. r3: the
# sections, the symbols and the fingerprint of the machine that built the image.
RECEIPT_FORM=r3

# receipt_path <tree> <image>: where the receipt of <tree> for <image> lies.
receipt_path() { printf '%s/%s/%s.%s' "$RECEIPTS" "$1" "$2" "$RECEIPT_FORM"; }

# The program bx runs for one image: build it and print each line of its section headers as an
# RSEC line, each defined symbol as a SYM line and the fingerprint of the machine's tools as FP
# lines: the compiler (rustc -vV), the linkers and the C driver, the C library, the digest of each
# start file and static library the C driver links into a shared library, the linker cargo was
# pointed at, and the digest of the library's .comment, which names what wrote it. Two images are
# compared only when their fingerprints agree (scripts/lib/size_verdict.py). It is the measured
# tree's, so it reads nothing of the tree's but the build: size_verdict.py, the caller's, reads the
# lines.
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
for line in subprocess.run(['readelf', '-SW', str(lib)], capture_output=True, text=True,
                           check=True).stdout.splitlines():
    print('RSEC', line)
out = subprocess.run(['nm', '-S', '-C', '--size-sort', '-t', 'd', '--defined-only', str(lib)],
                     capture_output=True, text=True, check=True).stdout
for line in out.splitlines():
    p = line.split(None, 3)
    if len(p) == 4 and p[2] in 'tTrRdDbB':
        print('SYM', int(p[1]), p[2], p[3])
import hashlib, os
def said(cmd, cwd=None):
    try:
        got = subprocess.run(cmd, capture_output=True, text=True, env=plan.env, cwd=cwd, check=True)
    except (OSError, subprocess.CalledProcessError):
        return ['absent']
    return [line.strip() for line in got.stdout.splitlines() if line.strip()] or ['absent']
def digest(path):
    with open(path, 'rb') as f:
        return hashlib.sha256(f.read()).hexdigest()[:16]
for line in said(['rustc', '-vV'], cwd='crates'):
    print('FP rustc', line)
for tool in ('ld.bfd', 'ld', 'cc'):
    print('FP', tool, said([tool, '--version'])[0])
print('FP glibc', said(['getconf', 'GNU_LIBC_VERSION'])[0])
for name in ('crti.o', 'crtn.o', 'crtbeginS.o', 'crtendS.o', 'libgcc.a', 'libgcc_s.so', 'libc_nonshared.a'):
    path = said(['cc', '-print-file-name=' + name])[0]
    print('FP crt', name, digest(path) if os.path.isabs(path) and os.path.isfile(path) else 'absent')
linkers = sorted(k + '=' + os.path.basename(v) for k, v in plan.env.items()
                 if k.startswith('CARGO_TARGET_') and k.endswith('_LINKER'))
print('FP linker', ' '.join(linkers) or 'default')
comment = subprocess.run(['readelf', '-p', '.comment', str(lib)], capture_output=True, text=True).stdout
print('FP comment', hashlib.sha256(comment.encode()).hexdigest()[:16])
EOF
}

# receipt <dir> <image>: the path of the receipt of <dir>'s HEAD tree for <image>, built when absent.
receipt() {
    local dir="$1" c="$2" tree out log full
    tree="$(git -C "$dir" rev-parse 'HEAD^{tree}')"
    out="$(receipt_path "$tree" "$c")"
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
    grep -E '^(SYM [0-9]+|RSEC|FP) ' "$full" >"$out.$$" || true
    if ! grep -q '^SYM ' "$out.$$" || ! grep -q '^RSEC ' "$out.$$" || ! grep -q '^FP ' "$out.$$"; then
        rm -f "$out.$$"
        echo "size-verdict: no sections, no symbols or no fingerprint in $full" >&2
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
    for c in "${cases[@]}"; do [ -s "$(receipt_path "$tree" "$c")" ] || missing=1; done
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
        head_sym="$(receipt_path "$head_tree" "$c")"
    else
        head_sym="$(receipt "$ROOT" "$c")" || die "HEAD's $c image could not be measured"
    fi
    base_sym="$(receipt_path "$base_tree" "$c")"
    diff_file="$RECEIPTS/diff/${base_tree:0:12}-${head_tree:0:12}-$c.txt"
    rc=0
    python3 "$ROOT/scripts/lib/size_verdict.py" compare --label "$c" --diff "$diff_file" \
        "$base_sym" "$head_sym" || rc=$?
    case "$rc" in
        0) ;;
        1) grew=1 ;;
        *) die "the $c receipts could not be read or were built by different tools" ;;
    esac
    echo "      every symbol: $diff_file"
done
exit "$grew"
