#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R311au (no register item) -- the round that put rustfmt in the commit hook,
# whose population this file now defines.
#
# Which Rust sources rustfmt holds, and with which edition: the one definition
# `.githooks/pre-commit` Check 2 and `scripts/run-ci.sh` Layer 0 both read, so
# the commit-time check and the lane cannot disagree on what is graded.
#
# A source is held when its package (the nearest directory above it with a
# tracked Cargo.toml) lies inside a Cargo workspace: a tracked manifest with its
# own `[workspace]` table. A `.rs` in no package (generated `out/`, fixtures) or
# in a package outside every workspace (`third-party/`, patched in by path)
# carries bytes that are not wz's to format. The edition is the one cargo
# resolves, because a guessed edition formats differently: the package's own
# `edition`, its workspace's `[workspace.package]` one where it says
# `edition.workspace = true`, and 2015 where it states none.
#
# A tree is named by a spec: `:` reads the index (what a commit carries), the
# empty spec reads the checkout, and `<commit>:` reads that commit's tree (what
# a push lands, pre-push gate 1c). Sourced, not run. The hooks run under stock
# macOS bash 3.2 (see pre-push on `mapfile`), so the sets are newline-separated
# lists rather than associative arrays.

# wz_fmt_read <spec> <path>: the bytes of <path> in the tree <spec> names.
wz_fmt_read() {
    if [[ -n "$1" ]]; then
        git show "$1$2"
    else
        cat -- "$2"
    fi
}

# wz_fmt_listed <line> <list>: whether the newline-separated <list> holds <line>.
wz_fmt_listed() {
    case $'\n'"$2"$'\n' in
        *$'\n'"$1"$'\n'*) return 0 ;;
    esac
    return 1
}

# The directories of the manifest paths on stdin, one a line; the root is `.`.
_wz_fmt_manifest_dirs() {
    local manifest dir
    while IFS= read -r manifest; do
        [[ -n "$manifest" ]] || continue
        dir="${manifest%Cargo.toml}"
        dir="${dir%/}"
        printf '%s\n' "${dir:-.}"
    done
}

# wz_fmt_manifest_of <dir>: the manifest path of a package or workspace directory.
wz_fmt_manifest_of() {
    if [[ "$1" == . ]]; then
        printf 'Cargo.toml'
    else
        printf '%s/Cargo.toml' "$1"
    fi
}

# wz_fmt_scope_load <spec> <who>: reads the packages and the workspaces of the
# tree into WZ_FMT_PACKAGE_DIRS and WZ_FMT_WORKSPACE_DIRS. Fails, saying why as
# <who>, where the listing fails or finds no workspace: a check that cannot read
# its input must not report green.
wz_fmt_scope_load() {
    local spec="$1" who="$2" manifests workspaces rev="" tree_files path rc=0
    local -a cached=()
    case "$spec" in
        :) cached=(--cached) ;;
        "") ;;
        ?*:) rev="${spec%:}" ;;
        *)
            echo "${who}: wz_fmt_scope_load reads the index (:), the checkout ('') or a commit (<commit>:), not '${spec}'" >&2
            return 1
            ;;
    esac
    if [[ -n "$rev" ]]; then
        if ! tree_files="$(git ls-tree -r --name-only "$rev")"; then
            echo "${who}: \`git ls-tree ${rev}\` failed; cannot tell which package a .rs belongs to." >&2
            return 1
        fi
        manifests=""
        while IFS= read -r path; do
            case "$path" in
                Cargo.toml | */Cargo.toml) manifests="${manifests}${path}"$'\n' ;;
            esac
        done <<<"$tree_files"
    elif ! manifests="$(git ls-files --cached -- 'Cargo.toml' '*/Cargo.toml')"; then
        echo "${who}: \`git ls-files\` failed; cannot tell which package a .rs belongs to." >&2
        return 1
    fi
    # A commit's tree is grepped as `git grep <commit>`, which prefixes each path with
    # `<commit>:`; the prefix is taken off so the dirs read as the other specs' do.
    workspaces="$(git grep ${cached[@]+"${cached[@]}"} -l -E \
        '^[[:space:]]*\[[[:space:]]*workspace[[:space:]]*\]' \
        ${rev:+"$rev"} -- 'Cargo.toml' '*/Cargo.toml')" || rc=$?
    if [[ -n "$rev" ]]; then
        workspaces="${workspaces//"${rev}:"/}"
    fi
    if (( rc != 0 )) || [[ -z "$workspaces" ]]; then
        echo "${who}: \`git grep\` found no Cargo workspace (rc ${rc}), so no .rs can be placed in one." >&2
        return 1
    fi
    WZ_FMT_PACKAGE_DIRS="$(_wz_fmt_manifest_dirs <<<"$manifests")"
    WZ_FMT_WORKSPACE_DIRS="$(_wz_fmt_manifest_dirs <<<"$workspaces")"
}

# wz_fmt_place <path>: "<package dir><TAB><workspace dir>" of a source, or
# nothing when it is in no package or its package is in no workspace.
wz_fmt_place() {
    local dir="$1" pkg=""
    if [[ "$dir" == */* ]]; then dir="${dir%/*}"; else dir=.; fi
    while :; do
        if [[ -z "$pkg" ]] && wz_fmt_listed "$dir" "$WZ_FMT_PACKAGE_DIRS"; then
            pkg="$dir"
        fi
        if [[ -n "$pkg" ]] && wz_fmt_listed "$dir" "$WZ_FMT_WORKSPACE_DIRS"; then
            printf '%s\t%s' "$pkg" "$dir"
            return 0
        fi
        [[ "$dir" != . ]] || return 0
        if [[ "$dir" == */* ]]; then dir="${dir%/*}"; else dir=.; fi
    done
}

# wz_fmt_manifest_edition <spec> <manifest> <table>: `edition` in <table>: its
# value, `workspace` where it inherits it, empty where it states none, `-`
# where the manifest has no such table. awk reads to the end, so a long
# manifest cannot end git show with SIGPIPE under pipefail.
wz_fmt_manifest_edition() {
    wz_fmt_read "$1" "$2" | awk -v want="$3" '
        /^[ \t]*\[/ {
            table = $0
            sub(/#.*/, "", table)
            gsub(/[ \t]/, "", table)
            gsub(/\[/, "", table)
            gsub(/\]/, "", table)
            if (table == want) seen = 1
            next
        }
        found != "" || table != want { next }
        /^[ \t]*edition[ \t]*\.[ \t]*workspace[ \t]*=[ \t]*true/ { found = "workspace"; next }
        /^[ \t]*edition[ \t]*=[ \t]*\{[^}]*workspace[ \t]*=[ \t]*true/ { found = "workspace"; next }
        /^[ \t]*edition[ \t]*=[ \t]*["\047]/ {
            found = $0
            sub(/^[^"\047]*["\047]/, "", found)
            sub(/["\047].*/, "", found)
        }
        END { if (found != "") print found; else if (!seen) print "-" }
    '
}

# wz_fmt_edition <spec> <package dir> <workspace dir>: the edition rustfmt
# formats the package with, or `-` where the directory is a virtual manifest
# (no package owns the file). Fails where the package inherits an edition its
# workspace does not state, or a manifest cannot be read.
wz_fmt_edition() {
    local ed
    ed="$(wz_fmt_manifest_edition "$1" "$(wz_fmt_manifest_of "$2")" package)" || return 1
    case "$ed" in
        -) printf '%s' -; return 0 ;;
        "") printf '2015'; return 0 ;;
        workspace)
            ed="$(wz_fmt_manifest_edition "$1" "$(wz_fmt_manifest_of "$3")" workspace.package)" \
                || return 1
            case "$ed" in -|""|workspace) return 1 ;; esac
            ;;
    esac
    printf '%s' "$ed"
}

# wz_fmt_landed <who> <base>..<tip>: rustfmt over each .rs the range adds or
# changes, read from <tip>'s tree with that tree's population and editions: the
# sources a landing carries, its merge included, which no commit hook formatted
# (pre-push gate 1c). Prints each unformatted path, and fails on one or where the
# range or the tree cannot be read. As pre-commit Check 2, the verdict is rustfmt's
# OUTPUT: reading stdin, it exits 0 even when it prints a diff.
wz_fmt_landed() {
    local who="$1" range="$2" tip changed path place pkg ws edition out bad=""
    tip="${range##*..}"
    if ! changed="$(git diff --name-only --diff-filter=ACMR "$range" -- '*.rs')"; then
        echo "${who}: \`git diff ${range}\` failed; the landing's Rust sources were not read." >&2
        return 1
    fi
    [[ -n "$changed" ]] || return 0
    if ! command -v rustfmt >/dev/null 2>&1; then
        echo "${who}: rustfmt not on PATH; the landing's Rust sources were not read." >&2
        return 1
    fi
    wz_fmt_scope_load "${tip}:" "$who" || return 1
    while IFS= read -r path; do
        [[ -n "$path" ]] || continue
        place="$(wz_fmt_place "$path")"
        [[ -n "$place" ]] || continue
        IFS=$'\t' read -r pkg ws <<<"$place"
        if ! edition="$(wz_fmt_edition "${tip}:" "$pkg" "$ws")"; then
            echo "${who}: no edition resolves for ${path} in ${tip}." >&2
            return 1
        fi
        [[ "$edition" != - ]] || continue
        if ! out="$(git show "${tip}:${path}" | rustfmt --check --edition "$edition" 2>&1)" \
            || [[ -n "$out" ]]; then
            bad="${bad}    ${path} (edition ${edition})"$'\n'
        fi
    done <<<"$changed"
    if [[ -n "$bad" ]]; then
        echo "${who}: rustfmt FAIL on the sources the landing carries:" >&2
        printf '%s' "$bad" >&2
        return 1
    fi
}
