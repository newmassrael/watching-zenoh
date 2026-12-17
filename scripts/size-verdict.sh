#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# size-verdict.sh -- the size of HEAD's judged images against its merge base with origin/main,
# measured once per tree.
#
# Usage: bash scripts/size-verdict.sh [--base REV] [--head REV] [nostd|pdef|api|ship ...]
#        (every image when none is named)
#
# --base measures against REV in place of the merge base; --head measures REV in place of HEAD,
# built in the base worktree as a base is, so a commit already landed is read against its parent
# without moving the caller's checkout.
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
# Each image is built through bx, the first three by scripts/lib/capability_cost_gate.py, and its
# sections, defined symbols and the fingerprint of the tools that built it are kept as a receipt,
# $WZ_SIZE_RECEIPTS/<tree>/<image>.r3.<key>, keyed by the git tree of the commit measured, by the
# receipt's form (a receipt of an older form is not read) and by its fingerprint (<key>): one tree
# has a receipt for each fingerprint it was built under. A tree measured once under a fingerprint on
# this machine is read, never built again: the author measuring its own tip and the landing judging
# that tip spend one build between them (owner decision 2026-12-06).
#
# A base and a head are compared only under one fingerprint. A size does not move with a machine's
# load, so a pair needs one set of tools and no machine by name: for each image,
# scripts/lib/size_verdict.py plan chooses a pair of receipts of one fingerprint, or names the side to
# build next and the toolchain to build it under, the one bx recorded of a build of the other side's
# fingerprint (`bx --toolchain`, bx docs/rfc/0078, 4.10), and bx chooses among the machines that hold
# it. When none does, that side is built where bx places it, and then the other side under the
# toolchain that build recorded: a base is built again once when the fleet's tools move. No pair that
# can be built is exit 2, with each fingerprint looked for and why.
#
# A landing that moves the toolchain (its rust-toolchain.toml names another channel than the base's)
# is judged against the base built by the head's toolchain: every base of the verdict is built with
# the head's rust-toolchain.toml, written into the base worktree for the build and taken back after
# it. That build is one more receipt of the base's tree, under the fingerprint its compiler gives it
# (the fingerprint's rustc lines), so it needs no key of its own. The base built by its own
# toolchain gives the toolchain's share, one line per image, which is said and not judged; a share
# that cannot be read is said so, and the verdict goes on (scripts/lib/size_verdict.py share). The
# newer compiler may warn of code the base wrote for the older one, and wz's workspace denies every
# warning; so that base alone is built with its denied lints as warnings, its manifest written and
# taken back with the toolchain file, and its receipt says so and stands for no head
# (scripts/lib/size_verdict.py, "A base a new compiler would refuse").
#
# HEAD must be committed (a dirty tree has no tree id to key a receipt by) with its submodules at
# the commit's pointers (`bx-wt submodules .` puts them there). The merge base is measured in the
# machine's base worktree, $WZ_SIZE_BASE_WT, moved to each base under a lock; the caller's checkout
# is never moved.
#
# Prints, per image, its flash and RAM at the base and at HEAD with the parts that moved, what is
# not judged (the other allocated sections, the sum of the symbols), the symbols that grew most when
# the image grew, and writes the whole per-symbol difference under $WZ_SIZE_RECEIPTS/diff.
# Exit: 0 no image grew; 1 an image grew, or the DLL has a capability turned on whose value is not
# stated; 2 a measurement could not be made, or no pair of one fingerprint could be built.
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"
COMMON="$(cd "$(git rev-parse --git-common-dir)" && pwd)"
MAIN_CHECKOUT="$(dirname "$COMMON")"
RECEIPTS="${WZ_SIZE_RECEIPTS:-$HOME/.cache/watching-zenoh/size-receipts}"
BASE_WT="${WZ_SIZE_BASE_WT:-$MAIN_CHECKOUT/.claude/worktrees/size-base}"
BX="$(command -v bx || printf '%s' "$HOME/.local/bin/bx")"
# The commit whose C compiler both sides are built with (image_program): this checkout's HEAD. Its
# pinned_cc.py and pin are what each image's program is given, and bx is asked for the compiler that
# commit declares, so a base whose own declaration names none is placed where it is too.
TOOLS_REV="$(git rev-parse --verify 'HEAD^{commit}')"
# The memory one image's build holds, stated because bx learns a command's need from past runs of the
# same words and guessed this one from others: a guess of 1239 MB was killed for memory (2026-12-09).
# The floor is above every peak recorded, 0.60 to 1.71 GB over thirteen builds on three machines; a
# build that is not moldable holds in any grant from the floor up (bx docs/rfc/0021, 4.1).
IMAGE_FLOOR_MB=2048
IMAGE_WANT_MB=3072
# The DLL's link holds more: 2.2 to 2.8 GB of committed memory over the runs of Layer C1pd's links.
SHIP_FLOOR_MB=3072
SHIP_WANT_MB=4096

# The images that are cases of scripts/lib/capability_cost_gate.py, and the registered profile whose
# release DLL is the `ship` image.
declare -A IMAGE=([nostd]=pico-client-coop-nostd [pdef]=pico-default [api]=pico-api-coop-nostd)
SHIP_PROFILE=host-peer-ext-admin
SHIP_VALUES=deploy/ship_capabilities.toml

die() { echo "size-verdict: $*" >&2; exit 2; }

# Whether the base worktree holds the head's rust-toolchain.toml and its own manifest with its lints
# as warnings now (build_side), so an exit takes both back.
base_rewritten=0
restore_base() {
    if [ "$base_rewritten" -eq 1 ]; then
        git -C "$BASE_WT" checkout -q -- rust-toolchain.toml "$(workspace_manifest HEAD "$BASE_WT")"
        base_rewritten=0
    fi
}

# workspace_manifest <rev> <tree>: the path of the workspace manifest at <rev>. It is the root's;
# a revision from before the workspace was rooted there keeps it under crates/.
workspace_manifest() {
    if git -C "$2" cat-file -e "$1:Cargo.toml" 2>/dev/null; then
        echo Cargo.toml
    else
        echo crates/Cargo.toml
    fi
}
ship_values=""
trap 'restore_base; rm -f "$ship_values"' EXIT

base_rev="" head_rev=""
cases=()
while [ $# -gt 0 ]; do
    case "$1" in
        --base) [ $# -ge 2 ] || die "--base takes a revision"; base_rev="$2"; shift 2 ;;
        --head) [ $# -ge 2 ] || die "--head takes a revision"; head_rev="$2"; shift 2 ;;
        *) cases+=("$1"); shift ;;
    esac
done
[ ${#cases[@]} -gt 0 ] || cases=(nostd pdef api ship)
for c in "${cases[@]}"; do
    [ "$c" = ship ] || [ -n "${IMAGE[$c]:-}" ] || die "no image '$c': name nostd, pdef, api or ship"
done

if [ -z "$head_rev" ]; then
    [ -z "$(git status --porcelain --untracked-files=no --ignore-submodules=all)" ] \
        || die "HEAD has uncommitted changes; a receipt is keyed by a commit's tree, so commit first"
    if git submodule status | grep -q '^+'; then
        die "a submodule is not at the commit's pointer; run 'bx-wt submodules .' first"
    fi
fi

# The program bx runs for one image: build it and print each line of its section headers as an
# RSEC line, each defined symbol as a SYM line and the fingerprint of the machine's tools as FP
# lines: the compiler (rustc -vV), the linkers and the C driver, the C library, the digest of each
# start file and static library the C driver links into a shared library, the linker cargo was
# pointed at, and the digest of the library's .comment, which names what wrote it. Two images are
# compared only when their fingerprints agree (scripts/lib/size_verdict.py). It is the measured
# tree's, so it reads nothing of the tree's but the build: size_verdict.py, the caller's, reads the
# lines.
#
# Both sides are built with the C compiler THIS tree pins (scripts/lib/pinned_cc.py, given first on
# PATH before anything is built), whatever the measured tree's own scripts say: its text and the pin,
# both of $TOOLS_REV, are the program's first two arguments, since a base older than the pin has
# neither. Each build asks bx for that compiler as $TOOLS_REV declares it (`--require tool:cc
# --tools-from`), not as the measured tree does, so bx places it on a machine that holds it; one
# without it is refused by name, never measured with its own cc. Receipts made
# before the pin carry the machine's cc in their fingerprint and pair with none made after it, so
# the first verdict on either side of it builds both sides again.
image_program() {
    cat <<EOF
import subprocess, sys, types
pinned = types.ModuleType('pinned_cc')
exec(compile(sys.argv[1], 'pinned_cc.py', 'exec'), pinned.__dict__)
try:
    pinned.use(sys.argv[2])
except pinned.Refused as e:
    sys.exit('size-verdict: ' + str(e))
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

# build_receipt <dir> <image> <tools> [warned]: build <dir>'s HEAD tree's <image> through bx under the
# system tools <tools> (a toolchain's fingerprint, as bx names one; '-' those of where bx places it),
# on the machine bx chooses, and keep its receipt under its fingerprint, its first two lines the
# machine bx says it ran on ('.' this one) and the toolchain it recorded there. 0: kept; 1: the
# build ran and failed; 3: bx placed nothing, and $not_placed says why. [warned] says <dir>'s denied
# lints are warnings, which the fingerprint then states.
# <image> is one of the four, or the DLL of the capabilities $ship_common alone (ship_verdict).
not_placed=""
ship_common=""
build_receipt() {
    local dir="$1" c="$2" tools="$3" lints="${4:-}" tree log full where held rec under=() cc_tool=() program floor want
    tree="$(git -C "$dir" rev-parse 'HEAD^{tree}')"
    [ "$tools" = - ] || under=(--toolchain "$tools")
    floor="$IMAGE_FLOOR_MB" want="$IMAGE_WANT_MB"
    case "$c" in
        ship*)
            floor="$SHIP_FLOOR_MB" want="$SHIP_WANT_MB"
            # As a module of the tree measured, which may be older than the file: its `__main__`
            # holds a tool of this tree to this tree's budget, and here bx bounds the run.
            program=('import sys, types
tool = types.ModuleType("ship_image")
exec(compile(sys.argv.pop(1), "ship_image.py", "exec"), tool.__dict__)
sys.exit(tool.main(sys.argv[1:]))' "$(cat "$ROOT/scripts/lib/ship_image.py")" build --profile "$SHIP_PROFILE")
            [ "$c" = ship ] || program+=(--only "$ship_common")
            ;;
        *)
            program=("$(image_program "${IMAGE[$c]}")" "$(git show "$TOOLS_REV:scripts/lib/pinned_cc.py")"
                     "$(git show "$TOOLS_REV:scripts/toolchain/cc/pin.json")")
            cc_tool=(--require tool:cc --tools-from "$TOOLS_REV")
            ;;
    esac
    log="$(mktemp)"
    # shellcheck disable=SC2016  # $@ is the inner shell's, given after it
    if ! (cd "$dir" && "$BX" "${under[@]}" "${cc_tool[@]}" \
            --memory-floor "$floor" --memory-want "$want" \
            --label "size-$c-${tree:0:10}" -- \
            bash -c 'bash scripts/provision-kconfiglib.sh >/dev/null && python3 -c "$@"' _ \
            "${program[@]}") >"$log" 2>&1; then
        full="$(sed -nE 's/.*full log: ([^[:space:]]+).*/\1/p' "$log" | tail -n 1)"
        if [ -z "$full" ]; then
            # No log of a run: bx ran nothing, so the fleet is the cause, not the tree.
            not_placed="$({ grep -v '^[[:space:]]*$' "$log" || true; } | tail -n 1 | cut -c1-300)"
            rm -f "$log"
            return 3
        fi
        echo "size-verdict: building $c at $(git -C "$dir" rev-parse --short HEAD) failed:" >&2
        tail -n 5 "$log" >&2
        rm -f "$log"
        return 1
    fi
    full="$(sed -nE 's/.*full log: ([^[:space:]]+).*/\1/p' "$log" | tail -n 1)"
    where="$(sed -nE 's/.*WHERE=remote host=([^[:space:]]+).*/\1/p; s/.*WHERE=local.*/./p' "$log" | tail -n 1)"
    rm -f "$log"
    [ -n "$full" ] && [ -f "$full" ] || { echo "size-verdict: bx named no log for $c" >&2; return 1; }
    held="$(sed -nE 's/^# toolchain: ([0-9a-f]{16}) .*/\1/p' "$full" | tail -n 1)"
    rec="$(mktemp)"
    {
        printf 'HOST %s\nTOOLCHAIN %s\n' "${where:--}" "${held:--}"
        grep -E '^(SYM [0-9]+|RSEC|PSEC|CAP|FP) ' "$full" || true
        [ -z "$lints" ] || printf 'FP lints %s\n' "$lints"
    } >"$rec"
    if ! python3 "$ROOT/scripts/lib/size_verdict.py" keep --receipts "$RECEIPTS" --tree "$tree" \
            --image "$c" "$rec" >/dev/null; then
        rm -f "$rec"
        echo "size-verdict: no sections, no symbols or no fingerprint in $full" >&2
        return 1
    fi
    rm -f "$rec"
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

# channel <commit>: the toolchain channel <commit>'s rust-toolchain.toml names.
channel() { { git show "$1:rust-toolchain.toml" 2>/dev/null || true; } | sed -nE 's/^channel *= *"([^"]+)".*/\1/p'; }
base_channel="$(channel "$base")"
head_channel="$(channel "$head")"
[ -n "$base_channel" ] && [ -n "$head_channel" ] \
    || die "rust-toolchain.toml names no channel at the base or the head"
toolchain_moved=0
[ "$base_channel" = "$head_channel" ] || toolchain_moved=1

# build_side <side> <image> <tools> [own]: build the base's or the head's <image> (build_receipt).
# HEAD is built where it is checked out; a base, and a head given by --head, in the base worktree,
# moved to it under that worktree's lock, so two base worktrees are read side by side. When the
# toolchain moved, a base is built with the head's rust-toolchain.toml and its own denied lints as
# warnings, unless [own] asks for its own toolchain, which took its code as it is.
build_side() {
    local side="$1" c="$2" tools="$3" toolchain="${4:-head}" rev lints="" rc=0
    if [ "$side" = head ] && [ -z "$head_rev" ]; then
        build_receipt "$ROOT" "$c" "$tools" || return $?
        return 0
    fi
    if [ "$side" = base ]; then rev="$base"; else rev="$head"; fi
    [ -d "$BASE_WT" ] || die "no base worktree at $BASE_WT (make it once: bx-wt new size-base)"
    mkdir -p "$RECEIPTS"
    exec 9>"$RECEIPTS/base.$(basename "$BASE_WT").lock"
    flock 9
    git -C "$BASE_WT" checkout -q --detach "$rev" || die "could not move $BASE_WT to $rev"
    (cd "$MAIN_CHECKOUT" && bx-wt submodules "$BASE_WT" >/dev/null) \
        || die "could not put $BASE_WT's submodules at $rev's pointers"
    if [ "$side" = base ] && [ "$toolchain_moved" -eq 1 ] && [ "$toolchain" = head ]; then
        base_rewritten=1 lints=warned
        git show "$head:rust-toolchain.toml" >"$BASE_WT/rust-toolchain.toml"
        local manifest
        manifest="$(workspace_manifest "$rev" "$ROOT")"
        git show "$rev:$manifest" | python3 "$ROOT/scripts/lib/size_verdict.py" warned \
            >"$BASE_WT/$manifest" || die "could not write the manifest of $rev with its lints as warnings"
    fi
    build_receipt "$BASE_WT" "$c" "$tools" "$lints" || rc=$?
    restore_base
    flock -u 9
    return "$rc"
}

# pair <image>: the receipts of the base and the head of one fingerprint, in $base_sym and $head_sym,
# built as size_verdict.py plan says until it names a pair; exit 2 when it says none can be built.
# Each step builds a side under a toolchain no step of this verdict built it under, so the plan runs
# out of choices by itself; the bound only stops a plan that would not.
PAIR_STEPS=24
pair() {
    local c="$1" step verb a b d rc n=0 tried=() moved=()
    [ "$toolchain_moved" -eq 0 ] || moved=(--toolchain-moved)
    while :; do
        n=$((n + 1))
        [ "$n" -le "$PAIR_STEPS" ] || die "the $c image found no pair of one fingerprint in $PAIR_STEPS steps"
        step="$(python3 "$ROOT/scripts/lib/size_verdict.py" plan --receipts "$RECEIPTS" --image "$c" \
            "${tried[@]}" "${moved[@]}" "$base_tree" "$head_tree")" || exit 2
        IFS=$'\t' read -r verb a b d <<<"$step"
        case "$verb" in
            compare) base_sym="$a"; head_sym="$b"; return 0 ;;
            build)
                echo "size-verdict: $c: building $d"
                rc=0
                build_side "$a" "$c" "$b" || rc=$?
                case "$rc" in
                    0) tried+=(--tried "$a@$b") ;;
                    3) echo "size-verdict: $c: bx placed nothing ($a, toolchain $b): $not_placed" >&2
                       tried+=(--tried "$a@$b=$not_placed") ;;
                    *) die "the $a's $c image could not be measured" ;;
                esac
                ;;
            *) die "size_verdict.py plan said '$step'" ;;
        esac
    done
}

# share <image> <judged base receipt>: print the toolchain's share of <image>, building the base by its
# own toolchain once when size_verdict.py share asks for it; a share that cannot be read is said so,
# and the verdict goes on.
share() {
    local c="$1" judged="$2" built=() step verb a b rc
    while :; do
        step="$(python3 "$ROOT/scripts/lib/size_verdict.py" share --receipts "$RECEIPTS" --image "$c" \
            "${built[@]}" "$base_tree" "$judged")" || {
            echo "  $c toolchain share: not read: a receipt could not be read"
            return 0
        }
        IFS=$'\t' read -r verb a b <<<"$step"
        case "$verb" in
            share) printf '  %-6s %s\n' "$c" "$a"; return 0 ;;
            none) echo "  $c toolchain share: not read: $a"; return 0 ;;
            build)
                echo "size-verdict: $c: building $b"
                rc=0
                build_side base "$c" "$a" own || rc=$?
                case "$rc" in
                    0) built=(--built) ;;
                    3) echo "  $c toolchain share: not read: bx placed nothing: $not_placed"; return 0 ;;
                    *) echo "  $c toolchain share: not read: the base by $base_channel failed to build"; return 0 ;;
                esac
                ;;
            *) echo "  $c toolchain share: not read: size_verdict.py share said '$step'"; return 0 ;;
        esac
    done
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
        *) die "the $c receipts could not be read or compared" ;;
    esac
    echo "      every symbol: $diff_file"
}

# ship_verdict: the verdict of the DLL from its whole pair, $base_sym and $head_sym: judged as it is
# when both sides have one set of capabilities, else at the set they share, the value of what the
# head turned on held to the head's own rows of $SHIP_VALUES (none where its tree has no such file).
ship_verdict() {
    local base_whole="$base_sym" head_whole="$head_sym" step verb name common rc=0
    step="$(python3 "$ROOT/scripts/lib/size_verdict.py" common --receipts "$RECEIPTS" --image ship \
        --base-tree "$base_tree" --head-tree "$head_tree" "$base_whole" "$head_whole")" \
        || die "the ship receipts could not be read"
    IFS=$'\t' read -r verb name common <<<"$step"
    if [ "$verb" = split ]; then
        ship_common="$common"
        pair "$name"
        judge "$name"
    else
        judge ship
    fi
    ship_values="$(mktemp)"
    git show "$head:$SHIP_VALUES" >"$ship_values" 2>/dev/null || printf '# no row\n\n' >"$ship_values"
    python3 "$ROOT/scripts/lib/size_verdict.py" value --label ship --rows "$ship_values" \
        "$base_whole" "$head_sym" "$head_whole" || rc=$?
    case "$rc" in
        0) ;;
        1) grew=1 ;;
        *) die "the value of the capabilities turned on could not be read" ;;
    esac
}

mkdir -p "$RECEIPTS/diff"
[ "$toolchain_moved" -eq 0 ] \
    || echo "size-verdict: the toolchain moves ($base_channel -> $head_channel): the base is judged built by $head_channel"
echo "size-verdict: ${head_rev:-HEAD} $(git rev-parse --short=10 "$head") against ${base_rev:+base}${base_rev:-merge base} $(git rev-parse --short=10 "$base")"
for c in "${cases[@]}"; do
    pair "$c"
    [ "$toolchain_moved" -eq 0 ] || share "$c" "$base_sym"
    if [ "$c" = ship ]; then ship_verdict; else judge "$c"; fi
done
exit "$grew"
