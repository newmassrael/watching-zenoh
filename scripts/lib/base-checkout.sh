#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- base-checkout.sh: another commit of this repository beside the one checked out,
# whole, for a comparison that builds both in one run (scripts/kit-size-delta.sh, scripts/pico-compare.sh
# opcount-pair). Sourced; it sets nothing but its functions.
#
#   base_checkout <checkout> <commit> <tree>
#       <commit> in a detached git worktree at <tree>, with every submodule <checkout> has checked out at the commit
#       it records. Its submodules come from <checkout>'s own repositories of them, so no network is asked for what
#       those hold: a build machine may hold no credential for a submodule's remote. What they lack, and a commit a
#       shallow clone lacks (a hosted run's), is asked of the remote. Says why on standard error, and fails.
#
#   base_checkout_remove <checkout> <tree>
#       The worktree and git's record of it gone.
#
# <tree> is the run's own and outside every checkout: cargo and rustup look for their configuration upward from where
# they run, and <checkout>'s would be found above a tree placed inside it.

base_checkout() {
    local checkout="$1" commit="$2" tree="$3" said
    if ! git -C "$checkout" cat-file -e "$commit^{commit}" 2>/dev/null; then
        # --depth on a whole clone would cut its history there, so only a shallow one is given it.
        local -a depth=()
        [[ "$(git -C "$checkout" rev-parse --is-shallow-repository)" != true ]] || depth=(--depth 1)
        if ! said="$(GIT_TERMINAL_PROMPT=0 git -C "$checkout" fetch --quiet --no-tags ${depth[@]+"${depth[@]}"} \
            origin "$commit" 2>&1)"; then
            echo "base-checkout: $commit is not in this clone, and origin did not give it: $said" >&2
            return 1
        fi
    fi
    if ! said="$(git -C "$checkout" -c core.hooksPath=/dev/null -c submodule.recurse=false \
        worktree add --detach --quiet "$tree" "$commit" 2>&1)"; then
        echo "base-checkout: $commit could not be checked out: $said" >&2
        return 1
    fi
    if ! _base_checkout_submodules "$tree" "$checkout"; then
        echo "base-checkout: $commit could not be checked out whole: its submodules are not all there" >&2
        return 1
    fi
}

base_checkout_remove() {
    # --force: git refuses to remove a worktree with submodules otherwise, and this one is the run's own, holding
    # nothing but what the run put there.
    git -C "$1" worktree remove --force "$2" >/dev/null 2>&1
    git -C "$1" worktree prune >/dev/null 2>&1
    return 0
}

# _base_checkout_submodules <tree> <from>: in <tree>, every submodule <from> has checked out, at the commit <tree>
# records, from <from>'s own repository of it; then the submodules inside each, the same way. A copy of that
# repository is put where git keeps a worktree's submodule (<gitdir>/modules/<name>), and `git submodule update` takes
# a repository it finds there as its own, so it clones nothing. `git clone --mirror` from a path hard-links the
# objects.
_base_checkout_submodules() {
    local tree="$1" from="$2" tree_git kv key path name src dest here
    local -a entries=()
    [[ -f "$tree/.gitmodules" ]] || return 0
    tree_git="$(git -C "$tree" rev-parse --absolute-git-dir)" || return 1
    mapfile -d '' entries < <(git config -f "$tree/.gitmodules" -z --get-regexp '^submodule\..*\.path$')
    for kv in ${entries[@]+"${entries[@]}"}; do
        key="${kv%%$'\n'*}"
        path="${kv#*$'\n'}"
        name="${key#submodule.}"
        name="${name%.path}"
        # Checked out in <from> when it is its own top level; an uninitialised one is an empty directory of the
        # superproject, whose top level is the superproject's.
        [[ -d "$from/$path" ]] || continue
        here="$(cd "$from/$path" && pwd -P)"
        [[ "$(git -C "$from/$path" rev-parse --show-toplevel 2>/dev/null)" == "$here" ]] || continue
        src="$(git -C "$from/$path" rev-parse --absolute-git-dir)" || return 1
        dest="$tree_git/modules/$name"
        if [[ ! -e "$dest" ]]; then
            if ! { git clone -q --mirror -- "$src" "$dest" \
                && cp -- "$src/config" "$dest/config" \
                && { git config -f "$dest/config" --unset core.worktree || [[ $? -eq 5 ]]; }; }; then
                echo "base-checkout: $path could not be copied from this checkout's repository of it ($src)" >&2
                return 1
            fi
        fi
        if ! GIT_TERMINAL_PROMPT=0 git -C "$tree" submodule update --init -q -- "$path" </dev/null; then
            echo "base-checkout: $path could not be checked out at the commit the base records: neither this checkout's repository of it ($src) nor its remote gave it" >&2
            return 1
        fi
        _base_checkout_submodules "$tree/$path" "$from/$path" || return 1
    done
}
