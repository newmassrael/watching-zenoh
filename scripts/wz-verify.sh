#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# wz-verify.sh -- the one way a hook, a lane or a script runs a gate of tools/wz-verify.
#
#   bash scripts/wz-verify.sh [--kept] [--root <tree>] <gate> [ARGS...]
#
# <gate> is the Python module the gate ports (`upstream_citation_anchor_gate`) and ARGS are that
# script's own arguments; what the gate prints and its exit code are this script's. Relative paths
# in ARGS are read from the repository root, where every hook and lane already runs.
#
# The tree a gate reads is the one this file belongs to, named to the binary with --root, as each
# script resolved its own REPO from its path, unless the call names another with --root before the
# gate. A copy of the tree with no .git (an archive the lane planner unpacks to list a parted lane)
# is read from the disk, the way the script read it.
#
# Every call builds first, or runs the store's build of exactly its sources (below). The build is
# cargo's incremental one, so it costs nothing when the
# sources have not moved, and it is never skipped: a gate run from a binary older than its sources
# would judge with rules the tree no longer holds. A build that fails ends here with cargo's message
# and a non-zero exit, and nothing falls back to the Python script: a fallback would hide a broken
# port behind a green verdict, and a hook must fail closed.
#
# The binary lives where the artifact root puts the products of tools/wz-verify
# (scripts/lib/artifact-root.sh). The target directory is named on the command line, so a
# CARGO_TARGET_DIR in the caller's environment cannot move the binary away from the path run here.
# No caller names that path: it is this file's to know.
#
# A copy has no build directory of its own: one inside it would enter the population a gate walks,
# and one beside each new copy is a cold build every time. A copy builds under the checkout its
# caller names in WZ_VERIFY_BUILD_CHECKOUT, in a directory keyed by the content of the copy's
# tools/wz-verify. Cargo judges a path crate fresh by its files' times, and an unpacked archive
# carries its commit's times, so a target directory shared by two different sources could hand one
# the other's binary; keyed by content, a directory only ever holds builds of identical sources,
# and the times decide only whether identical work is done again. The toolchain, the cargo
# configuration and the flags are in cargo's own fingerprint, so the key needs only the sources.
# A copy with no checkout named is refused rather than built inside itself.
#
# The store. A build is kept by what it is a function of, so that every checkout of a machine whose
# inputs hold the same content runs one build of them, and no new worktree builds again what another
# built (docs/design/land-submit-side.md, 4). The store is WZ_VERIFY_STORE (absolute), else the
# host's cache directory: `$XDG_CACHE_HOME/wz-verify-store`, else `~/.cache/wz-verify-store`, the
# way scripts/lib/validate_once.py keeps its passes. A checkout runs the binary kept under the key
# of its inputs and builds it there first when it is missing. The key is the content of
# tools/wz-verify, rust-toolchain.toml and .cargo/config.toml as the checkout holds them, the flags cargo reads from the environment, the machine's
# architecture and its C library, which the binary links. That is every input of the release
# binary (its dep-info lists no file outside tools/wz-verify), so a kept binary is never older
# than its sources.
#
# The files keyed are the files built. A call takes the inputs out of the checkout once, into a
# directory of its own (`take_sources`: through a scratch copy of the index, so a change not yet
# committed is taken and the checkout's index is not written), and both the key and the build read
# that directory: the checkout may move to another commit while a build waits for a machine, and a
# binary of the commit it moved to was once kept under the key of the one before. A binary holds the
# digest of the sources it was built from and says it (`sources`), and one that does not say the
# digest of the key is neither kept nor run, so no way an entry can go wrong outlives the call that
# meets it. One key is built by one caller at a time (a lock of the key, where `flock`
# is on the machine; another caller of the key waits and runs what the first kept). An entry is
# written beside its place under a name no other writer has and renamed in, so a caller finds it
# whole or not at all, with or without the lock: the slots of a build machine share the store
# (`[view] shared` in bx.toml), and two of them can hold one process number. Keeping an entry
# prunes the store: it keeps the 32 entries used last, of those only what was used within seven
# days, and past the 32 what was used within the hour. Two arguments serve a caller that carries
# the store between machines and run no gate:
#   --entry <file>  append `path=<entry>` and `name=<key>` to <file> (a workflow step's output
#                   file); build nothing
#   --build         make the binary this checkout's calls run
# `--kept` before a gate runs it only where the store holds this checkout's binary already, and
# otherwise says so and passes: the commit hook asks this way, whose questions a lane asks again of
# the whole tree, because a build would hold a commit for minutes.
#
# One gate has a binary of its own, `wz-home-path`: the home-path rule of a pushed range, which the
# push hook runs on every push to the landing queue. Keyed as the rest it would be built again at
# each change of any gate, and a submission would wait for that build; a package that depends on
# nothing is keyed by its own directory and built in seconds. Every other form of the gate runs the
# gates binary, and so does a copy.
#
# What a ledger round's prose is held to is a binary of its own too, `wz-round-prose`: the questions
# scripts/append-round.sh asks of the files of a round, which each landing that files one asks. It is
# keyed by its crate and the reader it stands on, so a change of another gate makes a filing wait for
# no build. It is made and kept as the gates binary is.
#
# The cache that carries the store between runs is .github/actions/wz-verify. `--selftest` drives the
# key and the pruning on a repository it makes, and builds nothing.
#
# Making a missing entry is a build, and where a build runs is bx's to choose (`[actions.wz-verify]`
# in bx.toml, a product action of bx RFC 0105). WZ_TOOL_BUILD says how: `bx` runs
# `bx --product wz-verify --at <commit>` of the sources taken (HEAD, or a commit of HEAD's tree with
# them where they differ, which no ref names), which makes the binary once in the fleet; `local`
# builds it here with cargo. Either is kept in the store.
# Unset, it is `bx` where bx is on the machine and this call is neither inside a run bx placed
# (BX_RUN_SLICE) nor an action of it (BX_ACTION), `none` in an action but the one that makes the
# binary, and `local` otherwise: a hosted runner, a fleet run. A placed binary that does not run here (a C library older than the one it
# was linked against) is refused by name and never kept; nothing falls back to a build here, which
# is the cost WZ_TOOL_BUILD=local takes on knowingly. A checkout with no store builds here.
# With `none` nothing is built or asked of the fleet: where no binary answers the call, it says so
# and ends in 2, which is no judgment.
#
# A run bx placed takes the binary bx laid in its copy at products/, where the run's action names that
# product among its inputs (`[actions.file-round]`): the landing makes it once, beside its
# other derives, and no derive compiles. It is of the sources asked for or it is not taken, and an
# action given none is told so (`none`) and builds nothing.
#
# WZ_VERIFY_AS_OF names a commit whose binary may answer in place of a missing one: where this
# checkout's is not kept and that commit's is, here or at the site, that one judges this tree, and its
# pass is this call's. A submission asks so (scripts/land.sh), whose question the landing asks again
# with the binary of the candidate's own sources. Only a pass is taken: rules of another tree's say
# nothing certain against this one, so after a refusal the checkout's own is made and asked.
#
# WZ_VERIFY_ASK_IN names the checkout bx is asked from in place of this one: bx reads a clone the fleet
# knows, and a gate run in a checkout of a merge no clone holds (scripts/lib/land_preflight.py) is not
# in one. That clone is given the commit first, which no ref of it names.
#
# A missing entry is made apart from this shell (`alone`): in a process group that ends with this
# call, and without the lock of the key.
#   --at-hand         0 where a gate asked now would wait for no build: this checkout's binary is kept here, or bx,
#                     asked once, places one it keeps (or there is no store, and this checkout builds). 10 where one has
#                     to be made, or another call is making it
#   --product <path>  the action's own run: build here, with no store, and write the binary at
#                     <path>, whose file name is the package's

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

usage() {
    echo "usage: scripts/wz-verify.sh [--kept] [--root <tree>] <gate> [ARGS...] | --entry <file> | --build | --at-hand | --selftest | --product <path>" >&2
    echo "  a gate is named by the Python module it ports" >&2
    exit 2
}
(($# > 0)) || usage
mode=gate
kept_only=0
if [[ "$1" == --kept ]]; then
    kept_only=1
    shift
    (($# > 0)) || usage
    [[ "$1" != --entry && "$1" != --build && "$1" != --at-hand && "$1" != --selftest && "$1" != --product ]] || usage
fi
case "$1" in
    --entry)
        (($# == 2)) || usage
        mode=entry
        entry_out="$2"
        ;;
    --build)
        (($# == 1)) || usage
        mode=build
        ;;
    --at-hand)
        (($# == 1)) || usage
        mode="at-hand"
        ;;
    --selftest)
        (($# == 1)) || usage
        mode=selftest
        ;;
    --product)
        (($# == 2)) || usage
        mode=product
        product_out="$2"
        ;;
    --root) (($# > 2)) || usage ;;
    -*) usage ;;
esac

# shellcheck source=scripts/lib/artifact-root.sh
source "$root/scripts/lib/artifact-root.sh"

#: How many entries the store keeps, and for how many days an entry nobody ran is kept. Sixteen were
#: the keys of 100 minutes of one machine's landings (2026-12-11), each 32 MB.
STORE_KEEP=32
STORE_DAYS=7
#: An entry used within these minutes is kept whatever the count: a call marks the entry it found
#: as used and then starts it, and another slot's pruning must not take it in between.
STORE_FRESH_MIN=60

# What a build of either package reads: the workspace is loaded whole.
build_reads=(tools/wz-verify rust-toolchain.toml .cargo/config.toml)
# The package a call runs and the inputs its build is keyed by, set by its name.
select_package() {
    package="$1"
    case "$package" in
    wz-verify) inputs=("${build_reads[@]}") ;;
    # The manifest it inherits its edition from; not the lock, which names nothing it builds with.
    wz-home-path)
        inputs=(tools/wz-verify/wz-home-path tools/wz-verify/Cargo.toml rust-toolchain.toml .cargo/config.toml)
        ;;
    # Cargo loads the manifest of every member, whose sources it does not read.
    wz-round-prose)
        inputs=(tools/wz-verify/wz-corpus tools/wz-verify/wz-round-prose tools/wz-verify/Cargo.toml
            tools/wz-verify/Cargo.lock tools/wz-verify/wz-home-path/Cargo.toml
            tools/wz-verify/wz-verify/Cargo.toml rust-toolchain.toml .cargo/config.toml)
        ;;
    *)
        echo "wz-verify.sh: no package $package" >&2
        return 2
        ;;
    esac
}
# The package that answers the gate <args>, printed.
package_of() {
    case "${1:-} ${2:-}" in
    "upstream_citation_anchor_gate --prose" | "tree_citation_gate --prose" | "round_prose_shape --bullets")
        echo wz-round-prose
        ;;
    "home_path_range_gate --term")
        if (($# == 5)) && [[ "$4" == --range ]]; then echo wz-home-path; else echo wz-verify; fi
        ;;
    *) echo wz-verify ;;
    esac
}
select_package wz-verify

# The store's directory, printed; nothing when the host names no cache directory.
store_dir() {
    if [[ -n "${WZ_VERIFY_STORE:-}" ]]; then
        printf '%s\n' "$WZ_VERIFY_STORE"
    elif [[ "${XDG_CACHE_HOME:-}" == /* ]]; then
        printf '%s\n' "$XDG_CACHE_HOME/wz-verify-store"
    elif [[ "${HOME:-}" == /* && "$HOME" != / ]]; then
        printf '%s\n' "$HOME/.cache/wz-verify-store"
    fi
}

# The directories this call made for itself, removed before it ends or becomes the gate.
made=()
drop_made() {
    local dir
    for dir in "${made[@]}"; do
        # What bx places is read-only, its directories too.
        chmod -R u+w -- "$dir" && rm -rf -- "$dir"
    done
    made=()
}

# The files a build of tools/wz-verify reads, written under <into> as the checkout at $tree holds them.
take_sources() {
    local into="$1" index scratch
    index="$(git -C "$tree" rev-parse --path-format=absolute --git-path index)" || return 2
    scratch="$(mktemp "${TMPDIR:-/tmp}/wz-verify-index.XXXXXX")" || return 2
    if [[ -f "$index" ]]; then
        cp -- "$index" "$scratch" || { rm -f -- "$scratch"; return 2; }
    else
        rm -f -- "$scratch"
    fi
    # The blobs `add -A` writes name files no commit holds: they land in a scope of the listing
    # (git_scratch.py), never in the repository's objects.
    # shellcheck disable=SC2016  # the script is the inner shell's
    GIT_INDEX_FILE="$scratch" python3 -I "$root/scripts/lib/git_scratch.py" "$tree" -- bash -c '
        set -euo pipefail
        tree="$1"
        into="$2"
        shift 2
        for input; do
            if [[ -e "$tree/$input" ]]; then
                git -C "$tree" add -A -- "$input"
            else
                git -C "$tree" rm -r -q --cached --ignore-unmatch -- "$input"
            fi
        done
        git -C "$tree" ls-files -z -- "$@" | git -C "$tree" checkout-index -q -z --stdin --prefix="$into/"' \
        _ "$tree" "$into" "${build_reads[@]}" || { rm -f -- "$scratch"; return 2; }
    rm -f -- "$scratch" "$scratch.lock"
}

# The digest of $package's inputs in the directory <of>: by content and path alone, so a copy of them
# in the fleet says what the checkout they came from says.
sources_digest() {
    local of="$1" said input
    local -a held=()
    for input in "${inputs[@]}"; do [[ ! -e "$of/$input" ]] || held+=("$input"); done
    ((${#held[@]} > 0)) || { echo "wz-verify.sh: $of holds no source of $package" >&2; return 2; }
    said="$(
        set -o pipefail
        cd -- "$of" || exit 2
        find "${held[@]}" -path tools/wz-verify/target -prune -o \( -type f -o -type l \) -print0 |
            LC_ALL=C sort -z | xargs -0 sha256sum -- | sha256sum
    )" || return 2
    printf '%s\n' "${said%% *}"
}

# The store's entry for a binary of the sources whose digest is <digest>, printed; nothing when there
# is no store.
store_entry() {
    local store key
    store="$(store_dir)"
    [[ -n "$store" ]] || return 0
    if [[ "$store" != /* ]]; then
        echo "wz-verify.sh: WZ_VERIFY_STORE must be an absolute path, got '$store'" >&2
        return 2
    fi
    # A command substitution does not inherit errexit, so each step's failure is returned here.
    key="$(
        set -o pipefail
        {
            printf 'sources %s\n' "$1"
            printf 'machine %s\nlibc %s\n' "$(uname -m)" "$(getconf GNU_LIBC_VERSION 2>/dev/null || echo unknown)"
            env | LC_ALL=C sort | grep -E '^(RUSTC|RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_BUILD_[A-Z_]+|CARGO_PROFILE_[A-Z_]+|CARGO_TARGET_[A-Z0-9_]+_(LINKER|RUSTFLAGS))=' || true
        } | sha256sum
    )" || return 2
    mkdir -p -- "$store" || return 2
    printf '%s/%s\n' "$store" "${key%% *}"
}

# Whether <binary> runs here and says it was built from the sources whose digest is $sources.
of_sources() {
    [[ -x "$1" && "$("$1" sources 2>/dev/null)" == "$sources" ]]
}

# A commit whose tools/wz-verify and toolchain are the files under <from>, printed: HEAD where they are
# HEAD's, else one of HEAD's tree with them, which no ref names.
commit_of() {
    local from="$1" index git_dir written input
    git_dir="$(git -C "$tree" rev-parse --absolute-git-dir)" || return 2
    index="$(mktemp "${TMPDIR:-/tmp}/wz-verify-index.XXXXXX")" || return 2
    rm -f -- "$index"
    written="$(
        export GIT_INDEX_FILE="$index"
        git -C "$tree" read-tree HEAD || exit 2
        cd -- "$from" || exit 2
        for input in "${build_reads[@]}"; do
            [[ -e "$input" ]] || git --git-dir="$git_dir" --work-tree="$from" ls-files --error-unmatch -- "$input" \
                >/dev/null 2>&1 || continue
            git --git-dir="$git_dir" --work-tree="$from" add -A -f -- "$input" || exit 2
        done
        ! git -C "$tree" diff-index --cached --quiet HEAD -- || exit 0
        git --git-dir="$git_dir" --work-tree="$from" write-tree
    )" || { rm -f -- "$index"; return 2; }
    rm -f -- "$index"
    if [[ -z "$written" ]]; then
        git -C "$tree" rev-parse HEAD
        return
    fi
    GIT_AUTHOR_NAME=wz-verify GIT_AUTHOR_EMAIL=wz-verify@invalid GIT_AUTHOR_DATE='@0 +0000' \
        GIT_COMMITTER_NAME=wz-verify GIT_COMMITTER_EMAIL=wz-verify@invalid GIT_COMMITTER_DATE='@0 +0000' \
        git -C "$tree" commit-tree "$written" -m "the sources of a gate binary"
}

# The checkout bx is asked from for <commit>, printed: $root, or the one WZ_VERIFY_ASK_IN names, given
# the commit where it lacks it.
asked_from() {
    local commit="$1" at="${WZ_VERIFY_ASK_IN:-$root}"
    git -C "$at" cat-file -e "$commit^{commit}" 2>/dev/null ||
        git -C "$at" fetch -q --no-tags --no-write-fetch-head --refmap= "$tree" "$commit" >&2 || return 1
    printf '%s\n' "$at"
}

# Drop what the store no longer keeps: past the $STORE_KEEP entries used last, and any not used
# within $STORE_DAYS days. A binary a caller runs now keeps running: its file is unlinked, not
# changed.
prune_store() {
    local store="$1" name kept=0
    local -a names=()
    mapfile -t names < <(cd -- "$store" && ls -1t -- 2>/dev/null)
    for name in "${names[@]}"; do
        # A lock or a copy left by a caller that ended before it renamed it in.
        if [[ "$name" =~ ^[0-9a-f]{64}\.(lock|[0-9A-Za-z]+)$ ]]; then
            [[ -e "$store/${name%.*}" || -z "$(find "$store/$name" -maxdepth 0 -mtime +"$STORE_DAYS" 2>/dev/null)" ]] \
                || rm -f -- "$store/$name"
            continue
        fi
        [[ "$name" =~ ^[0-9a-f]{64}$ ]] || continue
        kept=$((kept + 1))
        if [[ -n "$(find "$store/$name" -maxdepth 0 -mtime +"$STORE_DAYS" 2>/dev/null)" ]] ||
            { ((kept > STORE_KEEP)) &&
                [[ -n "$(find "$store/$name" -maxdepth 0 -mmin +"$STORE_FRESH_MIN" 2>/dev/null)" ]]; }; then
            rm -f -- "$store/$name" "$store/$name.lock"
        fi
    done
}

# Put <binary> in the store as <entry>, whole or not at all. The name written first is this
# writer's alone (mktemp), not its process number: two slots have process numbers of their own.
# What is judged by `of_sources` is the copy that is kept.
keep_entry() {
    local from="$1" to="$2" part
    part="$(mktemp -- "$to.XXXXXXXX")"
    cp -- "$from" "$part" || { rm -f -- "$part"; return 1; }
    # mktemp's file is its owner's to read; a kept binary is run.
    chmod 755 -- "$part"
    if ! of_sources "$part"; then
        echo "wz-verify.sh: the binary made is not kept: it does not say it is of $sources. Another" \
            "checkout's sources, or a C library older than the one it links" >&2
        rm -f -- "$part"
        return 1
    fi
    mv -f -- "$part" "$to"
}

# Make <entry> when the store lacks it, or holds there a binary of other sources: one caller of a key makes it (`make_binary`, which leaves
# what it made at $binary) and the others wait, or with <--nonblock> fail at once.
make_entry() {
    local to="$1" rc=0
    if command -v flock >/dev/null 2>&1; then
        exec 9>"$to.lock"
        flock ${2:+"$2"} 9 || {
            exec 9>&-
            return 1
        }
    fi
    # Another caller of the key may have kept it while this one waited.
    if ! of_sources "$to"; then
        if make_binary && keep_entry "$binary" "$to"; then prune_store "${to%/*}"; else rc=1; fi
    fi
    exec 9>&-
    return "$rc"
}

# End this call with <status>, and the group `alone` started last.
end_group() {
    kill -TERM -- "-${!:-}" 2>/dev/null || true
    exit "$1"
}

# Run <command> in a process group of its own, which a signal that ends this call ends too, without
# the lock of the key. A redirection at the call (`9>&-`) would not do: bash keeps the descriptor under
# another number until the command returns, and each subshell of it holds that one, so a call that
# was killed left the key locked until its build ended.
alone() {
    local rc=0
    # Set before there is a group: a signal that comes as it starts ends it too. Until then `$!` leads none.
    trap 'end_group 143' TERM
    trap 'end_group 130' INT
    trap 'end_group 129' HUP
    set -m
    (
        exec 9>&-
        "$@"
    ) </dev/null &
    set +m
    wait "$!" || rc=$?
    trap - TERM INT HUP
    return "$rc"
}

# Whether bx laid a binary of $sources in the tree, which $binary then names.
laid_binary() {
    of_sources "$tree/products/$package" || return 1
    binary="$tree/products/$package"
}

# Whether <entry> is kept, or bx has one to place there: neither a build nor another call's is waited for.
at_hand() {
    local to="$1" commit
    touch -c -- "$to"
    ! of_sources "$to" || return 0
    [[ "$(tool_build)" == bx ]] || return 1
    commit="$(commit_of "$from")" || return 1
    make_binary() { place_by_bx "$commit" --if-kept; }
    make_entry "$to" --nonblock
}

# Whether the gate <args> passes as the binary of commit <rev> judges it on this tree. No binary is
# built for it: one that is kept nowhere passes nothing.
passes_as_of() {
    local rev="$1" commit input from sources entry binary
    shift
    local -a held=()
    commit="$(git -C "$tree" rev-parse --verify --quiet "$rev^{commit}")" || return 1
    from="$(mktemp -d "${TMPDIR:-/tmp}/wz-verify-sources.XXXXXX")" || return 1
    made+=("$from")
    for input in "${build_reads[@]}"; do
        ! git -C "$tree" cat-file -e "$commit:$input" 2>/dev/null || held+=("$input")
    done
    ((${#held[@]} > 0)) || return 1
    git -C "$tree" archive "$commit" -- "${held[@]}" | tar -C "$from" -xf - || return 1
    sources="$(sources_digest "$from")" || return 1
    entry="$(store_entry "$sources")" || return 1
    [[ -n "$entry" ]] || return 1
    touch -c -- "$entry"
    if ! of_sources "$entry"; then
        [[ "$(tool_build)" == bx ]] || return 1
        make_binary() { place_by_bx "$commit" --if-kept; }
        make_entry "$entry" || return 1
    fi
    echo "wz-verify.sh: this checkout's gates are not kept here, so those of $rev are asked \`$1\`" >&2
    ! "$entry" --root "$tree" "$@" || return 0
    echo "wz-verify.sh: they do not pass it, so this checkout's own are made and asked" >&2
    return 1
}

# Each package is spelled at its cargo call: scripts/lib/lane_digest.py reads what a call builds off
# its words, and a package named through a variable leaves every lane that runs a gate reading the
# whole tree (opaque), which a presubmit lane may not. The manifest is relative for the same reason: the
# sources are built where the call stands, in the checkout or in the copy of build_sources.
build_here() { # <target directory>
    local target="$1"
    case "$package" in
    wz-verify)
        cargo build --release --locked -q -p wz-verify --manifest-path tools/wz-verify/Cargo.toml --target-dir "$target"
        ;;
    wz-round-prose)
        cargo build --release --locked -q -p wz-round-prose --manifest-path tools/wz-verify/Cargo.toml --target-dir "$target"
        ;;
    wz-home-path)
        cargo build --release --locked -q -p wz-home-path --manifest-path tools/wz-verify/Cargo.toml --target-dir "$target"
        ;;
    *)
        echo "wz-verify.sh: no package $package to build" >&2
        return 2
        ;;
    esac
}
# Where $from is built, apart from the checkout's own builds. Cargo names a package by its place under
# its workspace, so a copy's library has the name of the checkout's, and judges a library built by the
# times of the files it was built from. In one directory, a `cargo test --release` of the checkout found
# the copy's library, whose files had not moved since, and tested the sources of another commit.
made_in() {
    printf '%s\n' "$target/of-sources"
}
# A copy built in the checkout's own directory, as this script did, is taken away: cargo then builds again
# what was built from it.
drop_shared() {
    [[ ! -e "$target/sources" ]] || rm -rf -- "$target/sources"
}
# Build $from. It is copied to one place of the directory it is built in, so cargo builds again only what
# differs from the build before it, and copied under that directory's lock: cargo judges a source
# by its time, and one written before another caller's build ended would read as built.
build_sources() {
    local into at
    into="$(made_in)"
    at="$into/sources"
    mkdir -p -- "$into"
    if command -v flock >/dev/null 2>&1; then
        exec 7>"$into/sources.lock"
        flock 7
    fi
    rm -rf -- "$at" && cp -R -- "$from" "$at" || return 1
    (cd "$at" && WZ_VERIFY_SOURCES="$sources" build_here "$into" 7>&-)
}
# The same, with the binary left at <to> while the lock is held: another caller's build may take its
# place in the target directory once it is not.
build_to() {
    build_sources && cp -- "$(made_in)/release/$package" "$1"
}

# The store's key, its writers and its pruning, and where cargo is told to build, on a repository made for
# it: no build, no gate.
# shellcheck disable=SC2329  # `expect` and `alone` call the function whose name they are given
store_selftest() {
    local fixture failed=0 a b c d e p q r a_source names whole other
    fixture="$(mktemp -d "${TMPDIR:-/tmp}/wz-verify-selftest.XXXXXX")"
    expect() { # <what> <command that holds>...
        local what="$1"
        shift
        if "$@"; then echo "  ok   $what"; else echo "  FAIL $what"; failed=$((failed + 1)); fi
    }
    tree="$fixture/tree"
    mkdir -p "$tree/tools/wz-verify/src" "$tree/.cargo" "$fixture/store"
    printf '[package]\n' >"$tree/tools/wz-verify/Cargo.toml"
    printf 'fn main() {}\n' >"$tree/tools/wz-verify/src/main.rs"
    mkdir -p "$tree/tools/wz-verify/wz-home-path"
    printf 'fn rule() {}\n' >"$tree/tools/wz-verify/wz-home-path/lib.rs"
    printf '[package]\n' >"$tree/tools/wz-verify/wz-home-path/Cargo.toml"
    mkdir -p "$tree/tools/wz-verify/wz-round-prose" "$tree/tools/wz-verify/wz-corpus"
    printf 'fn prose() {}\n' >"$tree/tools/wz-verify/wz-round-prose/lib.rs"
    printf 'fn read() {}\n' >"$tree/tools/wz-verify/wz-corpus/lib.rs"
    printf '[toolchain]\n' >"$tree/rust-toolchain.toml"
    printf '[build]\n' >"$tree/.cargo/config.toml"
    printf 'other\n' >"$tree/other.txt"
    git -C "$tree" init -q
    git -C "$tree" add -A
    git -C "$tree" -c core.hooksPath=/dev/null -c user.name=selftest -c user.email=selftest@invalid \
        commit -q -m fixture
    export WZ_VERIFY_STORE="$fixture/store"
    # The entry of the checkout as it is now.
    entry_now() {
        local dir
        dir="$(mktemp -d "$fixture/taken.XXXXXX")" && take_sources "$dir" && store_entry "$(sources_digest "$dir")"
    }
    a="$(entry_now)"
    b="$(entry_now)"
    # Red when the key moves with nothing changed, or lies outside the store.
    expect "one content is one key" test "$a" = "$b"
    expect "the key is an entry of the store" test "${a%/*}" = "$fixture/store"
    printf 'x\n' >>"$tree/other.txt"
    expect "a file that is no input of the build does not move the key" test "$(entry_now)" = "$a"
    select_package wz-round-prose
    r="$(entry_now)"
    select_package wz-home-path
    p="$(entry_now)"
    printf '// edit\n' >>"$tree/tools/wz-verify/src/main.rs"
    whole="$(git -C "$tree" count-objects)"
    q="$(entry_now)"
    # Red when the key's `add -A` writes the edited input's blob into the repository's objects.
    expect "the key of an edited input writes nothing into the repository" \
        test "$(git -C "$tree" count-objects)" = "$whole"
    # Red when a push waits for a build that another gate's change asks for.
    expect "a gate's change does not move the key of the push hook's binary" test "$p" = "$q"
    printf '// edit\n' >>"$tree/tools/wz-verify/wz-home-path/lib.rs"
    expect "a change of its own rule does" test "$(entry_now)" != "$p"
    select_package wz-round-prose
    # Red when a landing's filing waits for a build that another gate's change asks for.
    expect "a gate's change does not move the key of the binary a filing runs" test "$(entry_now)" = "$r"
    git -C "$tree" checkout -q -- tools/wz-verify/wz-home-path/lib.rs
    # Red when a filing is judged by a binary of other rules than the checkout's.
    for a_source in wz-round-prose/lib.rs wz-corpus/lib.rs wz-home-path/Cargo.toml Cargo.toml; do
        printf '# edit\n' >>"$tree/tools/wz-verify/$a_source"
        expect "a change of $a_source does" test "$(entry_now)" != "$r"
        git -C "$tree" checkout -q -- "tools/wz-verify/$a_source"
    done
    expect "and it is an entry of its own" test "$r" != "$a" -a "$r" != "$p"
    expect "a round's prose is asked of its binary" test "$(package_of tree_citation_gate --prose a)" = wz-round-prose
    expect "the tree is asked of the gates'" test "$(package_of tree_citation_gate --check)" = wz-verify
    expect "a pushed range is asked of the push hook's" \
        test "$(package_of home_path_range_gate --term h --range a..b)" = wz-home-path
    expect "and with more words of the gates'" \
        test "$(package_of home_path_range_gate --term h --range a..b --repo r)" = wz-verify
    select_package wz-verify
    expect "the push hook's binary is another entry than the gates'" test "$p" != "$a"
    c="$(entry_now)"
    # Red when a change not yet committed shares the committed content's binary.
    expect "a change of a source not yet committed is another key" test "$c" != "$a"
    expect "keying leaves the checkout's index as it was" test -z "$(git -C "$tree" diff --cached --name-only)"
    git -C "$tree" checkout -q -- tools/wz-verify/src/main.rs
    printf 'fn f() {}\n' >"$tree/tools/wz-verify/src/new.rs"
    d="$(entry_now)"
    expect "a new source not yet added is another key" test "$d" != "$a"
    rm -f -- "$tree/tools/wz-verify/src/new.rs"
    e="$(RUSTFLAGS=-Cdebuginfo=1 entry_now)"
    expect "the flags cargo reads are in the key" test "$e" != "$a"
    expect "CONTROL: the committed content keys as it did" test "$(entry_now)" = "$a"

    # The sources taken, and then the checkout moved to others before anything is built.
    local taken="$fixture/taken" committed edited plain head_sources
    mkdir "$taken" "$taken.edited" "$fixture/copy"
    take_sources "$taken"
    sources="$(sources_digest "$taken")"
    committed="$(git -C "$tree" rev-parse HEAD)"
    head_sources="$sources"
    whole="$(git -C "$tree" count-objects)"
    expect "the commit of sources that are HEAD's is HEAD" test "$(commit_of "$taken")" = "$committed"
    expect "and names no new object" test "$(git -C "$tree" count-objects)" = "$whole"
    printf '// edit\n' >>"$tree/tools/wz-verify/src/main.rs"
    printf 'fn g() {}\n' >"$tree/tools/wz-verify/src/added.rs"
    rm -f -- "$tree/rust-toolchain.toml"
    take_sources "$taken.edited"
    git -C "$tree" checkout -q -- tools/wz-verify rust-toolchain.toml other.txt && rm -f -- "$tree/tools/wz-verify/src/added.rs"
    edited="$(commit_of "$taken.edited")"
    git -C "$tree" archive "$edited" | tar -C "$fixture/copy" -xf -
    # Red when what is built is read from the checkout again and not from what was keyed.
    expect "a build is of the sources keyed, wherever the checkout has moved since" \
        test "$(sources_digest "$fixture/copy")" = "$(sources_digest "$taken.edited")"
    expect "which are not the ones it moved to" test "$(sources_digest "$fixture/copy")" != "$sources"
    expect "and the rest of the commit is HEAD's" test "$(cat "$fixture/copy/other.txt")" = other
    # A checkout beside, as the clone a merge is judged apart from. This run's own caller may name one.
    unset WZ_VERIFY_ASK_IN
    git init -q "$fixture/clone"
    # Red when bx is asked for a commit the clone it reads does not hold.
    expect "bx is asked from the checkout named, which is given the commit" \
        test "$(WZ_VERIFY_ASK_IN="$fixture/clone" asked_from "$committed")" = "$fixture/clone"
    expect "by that commit's name" git -C "$fixture/clone" cat-file -e "$committed^{commit}"
    expect "and by no ref" test -z "$(git -C "$fixture/clone" for-each-ref)"
    expect "one that can be given no such commit is not asked" \
        test -z "$(WZ_VERIFY_ASK_IN="$fixture/clone" asked_from "${committed//[0-9]/0}" 2>/dev/null || true)"
    expect "CONTROL: with none named it is this one" test "$(root="$tree" asked_from "$committed")" = "$tree"
    plain="$(sources_digest "$tree")"
    mkdir -p "$tree/tools/wz-verify/target"
    printf 'x\n' >"$tree/tools/wz-verify/target/built"
    expect "a copy with no git says the digest its checkout says, and what is built there is no source" \
        test "$plain $(sources_digest "$tree")" = "$sources $sources"
    rm -rf -- "$tree/tools/wz-verify/target"

    # This script itself, in the fixture's checkout, asked a gate that allows no build.
    local unbuilt rc=0
    # Each file by its name: the reader of a lane's inputs (scripts/lib/lane_digest.py) takes a word
    # that names the directory for all of it, in the key of every lane that calls this file.
    mkdir -p -- "$(dirname -- "$tree/scripts/lib/git_scratch.py")"
    ln -s -- "$root/scripts/wz-verify.sh" "$tree/scripts/wz-verify.sh"
    ln -s -- "$root/scripts/lib/artifact-root.sh" "$tree/scripts/lib/artifact-root.sh"
    ln -s -- "$root/scripts/lib/git_scratch.py" "$tree/scripts/lib/git_scratch.py"
    unbuilt="$(WZ_TOOL_BUILD=none bash "$tree/scripts/wz-verify.sh" a_gate 2>&1)" || rc=$?
    # Red when it builds the binary it lacks, or passes a gate nothing asked.
    expect "a call that allows no build judges nothing where no binary is kept: $unbuilt" \
        test "$rc ${unbuilt##*so }" = "2 \`a_gate\` was not asked"
    # shellcheck disable=SC2016  # the kept program's own shell expands them, not this one
    printf '#!/bin/sh\n[ "$1" != sources ] || { echo %s; exit; }\necho "ran $3"\n' "$plain" >"$fixture/kept"
    sources="$plain" keep_entry "$fixture/kept" "$(store_entry "$plain")"
    expect "CONTROL: and is answered where one is" \
        test "$(WZ_TOOL_BUILD=none bash "$tree/scripts/wz-verify.sh" a_gate 2>&1)" = "ran a_gate"
    rm -f -- "$tree/scripts/wz-verify.sh" "$tree/scripts/lib/artifact-root.sh" "$tree/scripts/lib/git_scratch.py"

    local store="$fixture/store" i now
    # What a slow writer has written so far is read off the store: its file holds the first half.
    half_written() {
        until [[ -n "$(find "$store" -type f ! -name '*.lock' -size +0)" ]]; do sleep 0.02; done
    }
    sources="fixture-sources"
    names=$'#!/bin/sh\n[ "$1" != sources ] || { echo fixture-sources; exit; }\n'
    whole="$names"$'echo first half\necho second half\n'
    other="$names"$'echo another build\n'
    rm -rf -- "$store"
    mkdir -p "$store"
    mkfifo "$fixture/slow"
    printf '%s' "$other" >"$fixture/other"
    # The build two callers of a key ask for: the copy into the store reads the first one from a
    # pipe, so it stops half way until the rest is written. A second one, which the lock should
    # keep from running, is a plain file: the arm then fails and waits on no pipe.
    make_binary() {
        binary="$fixture/other"
        [[ -e "$fixture/builds" ]] || binary="$fixture/slow"
        echo built >>"$fixture/builds"
    }
    make_entry "$store/$(printf '%064x' 1)" &
    local first=$! second
    exec 8>"$fixture/slow"
    printf '%s' "${whole%echo second*}" >&8
    half_written
    # Red when an entry can be seen before all of it is written.
    expect "an entry half written is not in the store" test ! -e "$store/$(printf '%064x' 1)"
    make_entry "$store/$(printf '%064x' 1)" 8>&- &
    second=$!
    printf '%s' "echo second${whole##*echo second}" >&8
    exec 8>&-
    wait "$first"
    wait "$second"
    expect "two callers of one key build it once" test "$(cat "$fixture/builds")" = built
    expect "and what is kept is whole and runs" test "$("$store/$(printf '%064x' 1)" | tr '\n' ' ')" = "first half second half "

    # A binary of other sources: what another checkout's build, or a cargo that took a source for
    # built, leaves. Red when a kept binary is run, or a made one kept, without asking what it is of.
    printf '%s' "${other/echo fixture-sources/echo other-sources}" >"$fixture/stranger"
    chmod 755 "$fixture/stranger"
    cp -- "$fixture/stranger" "$store/$(printf '%064x' 3)"
    make_binary() { binary="$fixture/stranger"; }
    made_of() { if make_entry "$1" 2>/dev/null; then echo kept; else echo refused; fi; }
    expect "a binary made of other sources is refused" test "$(made_of "$store/$(printf '%064x' 4)")" = refused
    expect "and is not in the store" test ! -e "$store/$(printf '%064x' 4)"
    make_binary() { binary="$fixture/other"; }
    of_kept() { local sources="$2"; of_sources "$1"; }
    expect "an entry that is of other sources is made again" test "$(made_of "$store/$(printf '%064x' 3)")" = kept
    expect "and is then of the ones asked for" of_sources "$store/$(printf '%064x' 3)"

    not() { ! "$@"; }
    # What bx lays in a run's copy, of these sources and then of others.
    mkdir -p "$tree/products"
    cp -- "$fixture/other" "$tree/products/wz-verify"
    chmod 755 "$tree/products/wz-verify"
    # Red when a run compiles the gates beside the binary its action was given.
    expect "a binary bx laid of these sources is taken" laid_binary
    expect "at its place" test "$binary" = "$tree/products/wz-verify"
    cp -- "$fixture/stranger" "$tree/products/wz-verify"
    expect "and one of other sources is not" not laid_binary
    rm -rf -- "$tree/products"

    # A call ended while its build runs. The build holds a lock of its own for as long as any process
    # of it lives.
    hold() {
        exec 6>"$fixture/alive"
        flock 6
        echo "$BASHPID" >"$fixture/held"
        sleep 60
    }
    # Its words go nowhere, so what a failed arm leaves behind keeps no reader of this selftest waiting.
    make_binary() { alone hold >/dev/null 2>&1; }
    ended_by() { # <signal> <entry>: a call that makes the entry, sent the signal once its build runs
        rm -f -- "$fixture/held"
        (make_entry "$2") >/dev/null 2>&1 &
        local call=$! tries=500
        until [[ -s "$fixture/held" ]] || ((--tries == 0)); do sleep 0.02; done
        expect "a build runs, whose call is sent $1" test -s "$fixture/held"
        kill "-$1" "$call" 2>/dev/null || true
        wait "$call" 2>/dev/null || true
    }
    ended_by TERM "$store/$(printf '%064x' 5)"
    # Red when a build outlives the call it was for.
    expect "a call that is ended ends its build" flock -w 10 "$fixture/alive" true
    ended_by KILL "$store/$(printf '%064x' 6)"
    expect "CONTROL: a call that is killed cannot" not flock -n "$fixture/alive" true
    # Red when the build is left the lock, by the call's own descriptor or by one bash kept of it.
    expect "and its key is free all the same" flock -n "$store/$(printf '%064x' 6).lock" true
    kill -TERM -- "-$(cat "$fixture/held")" 2>/dev/null || true

    # The gates of a commit asked in place of the checkout's own, which are not kept.
    local older asked="$fixture/asked"
    export WZ_VERIFY_STORE="$store"
    older="$(store_entry "$head_sources")"
    tool_build() { echo local; }
    place_by_bx() {
        echo "$*" >"$fixture/placed"
        binary="$fixture/older"
    }
    expect "the gates of a commit that are kept nowhere pass nothing" not passes_as_of HEAD a_gate pass
    expect "and are not built" test ! -e "$fixture/placed"
    # shellcheck disable=SC2016  # the words are the made script's
    printf '#!/bin/sh\n[ "$1" != sources ] || { echo %s; exit; }\necho "$*" >%s\n[ "$4" = pass ]\n' \
        "$head_sources" "$asked" >"$fixture/older"
    tool_build() { echo bx; }
    expect "those the site keeps judge the tree" passes_as_of HEAD a_gate pass
    expect "asked of bx only as kept" test "$(cat "$fixture/placed")" = "$committed --if-kept"
    expect "with the call's words" test "$(cat "$asked")" = "--root $tree a_gate pass"
    expect "and are kept under their own key" of_kept "$older" "$head_sources"
    # Red when a refusal by another tree's rules is this call's.
    expect "what they refuse is not passed" not passes_as_of HEAD a_gate refuse
    expect "a name of no commit passes nothing" not passes_as_of no-such-commit a_gate pass

    # What a call that waits for no build may count on.
    rm -f -- "$older" "$fixture/placed"
    local had="$sources"
    from="$tree" sources="$head_sources"
    tool_build() { echo local; }
    expect "a binary this machine would build is not at hand" not at_hand "$older"
    expect "and is not built" test ! -e "$fixture/placed"
    tool_build() { echo bx; }
    exec 8>"$older.lock"
    flock 8
    # Red when the call waits for as long as another one builds.
    expect "one another call is making is not at hand, and not waited for" not at_hand "$older"
    exec 8>&-
    expect "one the site keeps is placed" at_hand "$older"
    expect "asked of bx only as kept too" grep -q -- ' --if-kept$' "$fixture/placed"
    rm -f -- "$fixture/placed"
    expect "and is at hand after that with nothing asked" at_hand "$older"
    expect "of nobody" test ! -e "$fixture/placed"
    place_by_bx() { return 1; }
    rm -f -- "$older"
    expect "one kept nowhere is not at hand" not at_hand "$older"
    sources="$had"

    # Two writers of one key at once, as on a host with no flock: both are this shell's, so a name
    # made of the process number would be one name. Red when one writes into the other's copy.
    rm -rf -- "$store"
    mkdir -p "$store"
    keep_entry "$fixture/slow" "$store/$(printf '%064x' 2)" &
    first=$!
    exec 8>"$fixture/slow"
    printf '%s' "${whole%echo second*}" >&8
    half_written
    keep_entry "$fixture/other" "$store/$(printf '%064x' 2)"
    expect "a second writer's entry is whole beside a half written one" \
        cmp -s "$fixture/other" "$store/$(printf '%064x' 2)"
    printf '%s' "echo second${whole##*echo second}" >&8
    exec 8>&-
    expect "the first writer ends well" wait "$first"
    expect "and its entry is whole when it takes the place" \
        cmp -s <(printf '%s' "$whole") "$store/$(printf '%064x' 2)"
    expect "no writer leaves its copy behind" test "$(ls -- "$store")" = "$(printf '%064x' 2)"

    rm -rf -- "$store"
    mkdir -p "$store"
    now="$(date +%s)"
    for i in 1 2 3 4 5; do
        : >"$store/$(printf '%064x' "$i")"
        touch -d "@$((now - 86400 * (10 - i)))" "$store/$(printf '%064x' "$i")"
    done
    touch -d "@$now" "$store/$(printf '%064x' 4)" "$store/$(printf '%064x' 5)"
    : >"$store/$(printf '%064x' 9).lock"
    touch -d "@$((now - 86400 * 9))" "$store/$(printf '%064x' 9).lock"
    : >"$store/$(printf '%064x' 8).lock"
    : >"$store/$(printf '%064x' 7).aZ4242xY"
    touch -d "@$((now - 86400 * 9))" "$store/$(printf '%064x' 7).aZ4242xY"
    : >"$store/another-file"
    STORE_KEEP=3 prune_store "$store"
    names="$(find "$store" -mindepth 1 -printf '%f\n' | sed -E 's/^0+//' | LC_ALL=C sort | tr '\n' ' ')"
    # Red when an entry used today is dropped, an entry unused for longer than the days kept stays,
    # a lock beside nothing outlives the days kept, or a file not of the store is touched.
    expect "the store keeps what was used last and within the days kept: $names" \
        test "$names" = "3 4 5 8.lock another-file "
    touch -d "@$((now - 7200))" "$store/$(printf '%064x' 3)" "$store/$(printf '%064x' 4)"
    STORE_KEEP=0 prune_store "$store"
    names="$(find "$store" -mindepth 1 -printf '%f\n' | sed -E 's/^0+//' | LC_ALL=C sort | tr '\n' ' ')"
    # Red when pruning takes an entry a call has just found, or the count keeps one it has not.
    expect "past the count only what was used within the hour stays: $names" \
        test "$names" = "5 8.lock another-file "
    # Where cargo is told to build, by a cargo that says it and leaves a binary there.
    local target="$fixture/target" package=wz-verify sources=made of
    cargo() {
        local words="$*" into
        into="${words##*--target-dir }"
        printf '%s\n' "$into" >>"$fixture/built-in"
        mkdir -p -- "$into/release" && printf 'of %s\n' "$PWD" >"$into/release/$package"
    }
    mkdir -p "$target/sources"
    from="$tree"
    for package in wz-verify wz-home-path wz-round-prose; do
        : >"$fixture/built-in"
        (cd "$tree" && build_here "$target")
        build_to "$fixture/copied"
        of="$(paste -sd' ' "$fixture/built-in")"
        # Red when a copy is built where a `cargo test --release` of the checkout builds.
        expect "a copy's $package is built apart from the checkout's" \
            test "$of" = "$target $target/of-sources"
        # Red when what is taken is not what the copy's build left.
        expect "and is the copy's" test "$(cat "$fixture/copied")" = "of $target/of-sources/sources"
        expect "beside a checkout's that stays its own" test "$(cat "$target/release/$package")" = "of $tree"
    done
    drop_shared
    # Red when what an earlier copy left in the checkout's directory still passes for the checkout's.
    expect "a copy built in the checkout's directory is taken away" test ! -e "$target/sources"
    expect "and nothing beside it" test -e "$target/release/wz-verify"
    unset -f cargo
    rm -rf -- "$fixture"
    drop_made
    echo "wz-verify.sh selftest: $failed failure(s)"
    ((failed == 0))
}

# Physical, as git names a checkout's top level and as each script's resolved path named it.
if [[ "$mode" == selftest ]]; then
    store_selftest
    exit
fi
tree="$(cd "$root" && pwd -P)"
top="$(git -C "$tree" rev-parse --show-toplevel 2>/dev/null || true)"
entry=""
sources=""
from=""
if [[ -n "$top" && "$(cd "$top" && pwd -P)" == "$tree" ]]; then
    wz_artifact_root_init "$root" || exit 2
    target="$(wz_artifact_dir "$root/tools/wz-verify")/target"
    [[ "$mode" != gate ]] || select_package "$(package_of "$@")"
    [[ "$mode" != product ]] || select_package "${product_out##*/}"
    if [[ "$package" == wz-home-path ]]; then
        # A build of the gates binary holds its target directory's lock for minutes.
        target+="/$package"
        shift
    fi
    drop_shared
    # The action's run reads nothing outside its copy: bx keeps what it makes by its own key.
    from="$(mktemp -d "${TMPDIR:-/tmp}/wz-verify-sources.XXXXXX")"
    made+=("$from")
    trap drop_made EXIT
    if [[ "$mode" == product ]]; then
        # What is no input of the action is not in the copy, and is not looked for.
        for input in "${inputs[@]}"; do
            [[ ! -e "$root/$input" ]] || tar -C "$root" --exclude=tools/wz-verify/target -cf - "$input" | tar -C "$from" -xf -
        done
    else
        take_sources "$from"
    fi
    sources="$(sources_digest "$from")"
    [[ "$mode" == product ]] || entry="$(store_entry "$sources")"
else
    checkout="${WZ_VERIFY_BUILD_CHECKOUT:-}"
    if [[ "$checkout" != /* || ! -f "$checkout/tools/wz-verify/Cargo.toml" ]]; then
        echo "wz-verify.sh: $tree is no checkout's top level, so it has no place to build in" >&2
        echo "  name the checkout that builds it with WZ_VERIFY_BUILD_CHECKOUT (an absolute path)" >&2
        exit 2
    fi
    wz_artifact_root_init "$checkout" || exit 2
    copies="$(wz_artifact_dir "$checkout/tools/wz-verify")/target/copies"
    key="$(cd "$tree/tools/wz-verify" &&
        find . -path ./target -prune -o \( -type f -o -type l \) -print0 |
        LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum)"
    target="$copies/${key%% *}"
    mkdir -p "$target"
    touch "$target"
    # Each copy's build is a whole release target directory; the four used last are kept, so the
    # stream of trees a planner reads does not grow the disk without end.
    # shellcheck disable=SC2012
    ls -1td -- "$copies"/*/ | tail -n +5 | while IFS= read -r stale; do
        rm -rf -- "$stale"
    done
fi

if [[ "$mode" == entry ]]; then
    [[ -z "$entry" ]] || printf 'path=%s\nname=%s\n' "$entry" "${entry##*/}" >>"$entry_out"
    exit 0
fi

if ((kept_only)) && { [[ -z "$entry" ]] || ! of_sources "$entry"; }; then
    echo "wz-verify.sh: no binary of this checkout's tools/wz-verify is kept, so \`$*\` was not asked;" \
        "the lane that runs the gates judges it (\`bash scripts/wz-verify.sh --build\` makes one)" >&2
    exit 0
fi

cd "$root"
binary="$target/release/$package"
bx_bin() {
    command -v bx || { [[ -x "${HOME:-}/.local/bin/bx" ]] && printf '%s\n' "$HOME/.local/bin/bx"; }
}
# How a missing entry is made (the header): bx or local, printed.
tool_build() {
    case "${WZ_TOOL_BUILD:-}" in
    bx | local | none) printf '%s\n' "$WZ_TOOL_BUILD" ;;
    "")
        if [[ -z "${BX_RUN_SLICE:-}" ]] && bx_bin >/dev/null; then
            echo bx
        else
            echo local
        fi
        ;;
    *)
        echo "wz-verify.sh: WZ_TOOL_BUILD is bx, local or none, not '$WZ_TOOL_BUILD'" >&2
        return 2
        ;;
    esac
}
ask_bx() {
    local bx="$1" at="$2"
    shift 2
    cd "$at" && exec "$bx" --product "$package" "$@" >&2
}
# Have bx place the binary of <commit>, made where it is not kept (or, with --if-kept, not), and point
# `binary` at it.
place_by_bx() {
    local commit="$1" bx at into rc=0
    shift
    bx="$(bx_bin)" || {
        echo "wz-verify.sh: WZ_TOOL_BUILD=bx and no bx on PATH or at ~/.local/bin/bx" >&2
        return 1
    }
    at="$(asked_from "$commit")" || {
        echo "wz-verify.sh: ${WZ_VERIFY_ASK_IN:-$root} was not given $commit, so bx is not asked for it" >&2
        return 1
    }
    into="$(mktemp -d "${TMPDIR:-/tmp}/wz-verify-placed.XXXXXX")" || return 1
    made+=("$into")
    alone ask_bx "$bx" "$at" --at "$commit" --into "$into" "$@" || rc=$?
    binary="$into/products/$package"
    ((rc != 0)) || return 0
    [[ "${1:-}" == --if-kept ]] ||
        echo "wz-verify.sh: bx --product $package --at $commit did not make the binary (the lines above say" \
            "why); WZ_TOOL_BUILD=local builds it on this machine" >&2
    return 1
}
if [[ "$mode" == product ]]; then
    mkdir -p -- "$(dirname -- "$product_out")"
    build_to "$product_out"
    exit 0
fi
if [[ "$mode" == at-hand ]]; then
    [[ -z "$entry" ]] || at_hand "$entry" || exit 10
    exit 0
fi
[[ -z "${BX_ACTION:-}" ]] || WZ_TOOL_BUILD="${WZ_TOOL_BUILD:-none}"
# Marked as used before it is looked for, so no pruning takes it between the look and the start.
[[ -z "$entry" ]] || touch -c -- "$entry"
if [[ -n "${WZ_VERIFY_AS_OF:-}" && "$mode" == gate && "$package" != wz-home-path && -n "$entry" ]] &&
    ! of_sources "$entry" && passes_as_of "$WZ_VERIFY_AS_OF" "$@"; then
    exit 0
fi
if [[ "${WZ_TOOL_BUILD:-}" == none ]] && ! laid_binary && { [[ -z "$entry" ]] || ! of_sources "$entry"; }; then
    echo "wz-verify.sh: no $package of this checkout's tools/wz-verify is kept or laid at products/, and none is" \
        "made here (WZ_TOOL_BUILD=none, or a run of bx's action ${BX_ACTION:-<none>}), so \`$*\` was not asked" >&2
    exit 2
fi
if [[ -z "$entry" ]]; then
    laid_binary || build_here "$target"
elif ! of_sources "$entry"; then
    how=local
    # The push hook's binary is built in seconds, sooner than bx could place it.
    [[ "$package" == wz-home-path ]] || how="$(tool_build)"
    make_binary() {
        local commit into
        ! laid_binary || return 0
        if [[ "$how" == bx ]]; then
            commit="$(commit_of "$from")" || return 1
            place_by_bx "$commit"
            return
        fi
        into="$(mktemp -d "${TMPDIR:-/tmp}/wz-verify-made.XXXXXX")" || return 1
        made+=("$into")
        binary="$into/$package"
        alone build_to "$binary"
    }
    make_entry "$entry"
fi
[[ -z "$entry" ]] || binary="$entry"
drop_made
exec 7>&-
[[ "$mode" == gate ]] || exit 0
[[ "$package" != wz-home-path ]] || exec "$binary" "$@"
exec "$binary" --root "$tree" "$@"
