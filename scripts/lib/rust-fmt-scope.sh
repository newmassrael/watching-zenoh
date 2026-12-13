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
# own `[workspace]` table, the nearest above the package, which does not list the
# package's directory, or one above it, in its `exclude` (cargo's own rule: an
# excluded path is no member, and no path dependency makes it one). A `.rs` in no
# package (generated `out/`, fixtures) or in a package outside every workspace
# (`third-party/`, patched in by path and excluded by the root's manifest)
# carries bytes that are not wz's to format. The edition is the one cargo
# resolves, because a guessed edition formats differently: the package's own
# `edition`, its workspace's `[workspace.package]` one where it says
# `edition.workspace = true`, and 2015 where it states none.
#
# A tree is named by a spec: `:` reads the index (what a commit carries), the
# empty spec reads the checkout, and `<commit>:` reads that commit's tree (what
# a push lands, pre-push gate 1c). Sourced, not run. The sets are newline-separated
# lists.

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

# wz_fmt_workspace_excludes <spec> <workspace dir>: the paths the `exclude` of the
# workspace's `[workspace]` table names, each from the root of the tree (the root
# is `.`), one a line. The array may span lines; a `#` comment ends a line's reading.
wz_fmt_workspace_excludes() {
    local spec="$1" dir="$2" path
    wz_fmt_read "$spec" "$(wz_fmt_manifest_of "$dir")" | awk '
        !open && /^[ \t]*\[/ {
            table = $0
            sub(/#.*/, "", table)
            gsub(/[ \t]/, "", table)
            inws = (table == "[workspace]")
            next
        }
        inws && !open && /^[ \t]*exclude[ \t]*=/ { open = 1; sub(/^[^=]*=/, "") }
        open {
            line = $0
            sub(/#.*/, "", line)
            while (match(line, /"[^"]*"|\047[^\047]*\047/)) {
                print substr(line, RSTART + 1, RLENGTH - 2)
                line = substr(line, RSTART + RLENGTH)
            }
            if (index(line, "]")) open = 0
        }' | while IFS= read -r path; do
        path="${path#./}"
        path="${path%/}"
        [[ -n "$path" ]] || continue
        if [[ "$dir" == . ]]; then
            printf '%s\n' "$path"
        else
            printf '%s/%s\n' "$dir" "$path"
        fi
    done
}

# wz_fmt_scope_load <spec> <who>: reads the packages and the workspaces of the
# tree into WZ_FMT_PACKAGE_DIRS and WZ_FMT_WORKSPACE_DIRS, and the directories the
# workspaces exclude into WZ_FMT_EXCLUDED_DIRS. Fails, saying why as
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
    WZ_FMT_EXCLUDED_DIRS=""
    local workspace excluded
    while IFS= read -r workspace; do
        [[ -n "$workspace" ]] || continue
        if ! excluded="$(wz_fmt_workspace_excludes "$spec" "$workspace")"; then
            echo "${who}: the exclude of $(wz_fmt_manifest_of "$workspace") could not be read." >&2
            return 1
        fi
        if [[ -n "$excluded" ]]; then
            WZ_FMT_EXCLUDED_DIRS="${WZ_FMT_EXCLUDED_DIRS}${excluded}"$'\n'
        fi
    done <<<"$WZ_FMT_WORKSPACE_DIRS"
}

# wz_fmt_place <path>: "<package dir><TAB><workspace dir>" of a source, or
# nothing when it is in no package or its package is in no workspace. An
# excluded directory lies below the workspace that excludes it, so the walk
# up from the package meets it before that workspace, and a workspace nearer
# than it before it.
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
        if [[ -n "$pkg" ]] && wz_fmt_listed "$dir" "${WZ_FMT_EXCLUDED_DIRS:-}"; then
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

# wz_fmt_unreached <reached>: the tracked .rs sources of the index (read from the root) that no
# line of the file <reached> names, one a line. <reached> holds the paths `cargo fmt --verbose`
# printed after `Formatting `, absolute or from the root. `cargo fmt` follows `mod` items from
# each crate root, so what it never reaches (a module a build script brings in by `include!`,
# a file no `mod` names) is graded by path through `wz_fmt_grade`, which no hand-kept list
# could keep whole.
wz_fmt_unreached() {
    local reached_file="$1" top phys here here_phys tracked line reached=""
    top="$(git rev-parse --show-toplevel)" || return 1
    phys="$(cd "$top" && pwd -P)" || return 1
    here="$PWD"
    here_phys="$(pwd -P)"
    tracked="$(git ls-files --cached -- '*.rs')" || return 1
    while IFS= read -r line; do
        [[ -n "$line" ]] || continue
        line="${line#"${top}"/}"
        line="${line#"${phys}"/}"
        line="${line#"${here}"/}"
        line="${line#"${here_phys}"/}"
        reached="${reached}${line}"$'\n'
    done <"$reached_file"
    LC_ALL=C comm -23 <(printf '%s\n' "$tracked" | LC_ALL=C sort -u) \
        <(printf '%s' "$reached" | LC_ALL=C sort -u)
}

# wz_fmt_grade <spec> <who> [<rustfmt word>...]: rustfmt over each source path on stdin, read
# from the tree <spec> names with the population and editions `wz_fmt_scope_load` read of it:
# the one grading of pre-commit Check 2, of Layer 0's sources `cargo fmt` cannot reach and of
# pre-push gate 1c. The rustfmt run is <rustfmt word>... (`rustfmt` where none is given) with
# `--check --edition <edition>`, the bytes on its stdin. A source in no package, in a package
# outside every workspace, owned by a virtual manifest, or in a workspace WZ_FMT_SKIP_WORKSPACES
# lists (Layer 0's `fmt_owed`) is not graded. Sets WZ_FMT_GRADED (how many it graded),
# WZ_FMT_UNFORMATTED (`<path> (edition <edition>)` lines) and WZ_FMT_REPORT (what rustfmt
# printed of them). Fails, saying why as <who>, where an edition does not resolve: a guessed
# edition formats differently. The verdict is rustfmt's OUTPUT and a pipeline that failed:
# reading stdin, it exits 0 even when it prints a diff.
wz_fmt_grade() {
    local spec="$1" who="$2" path place pkg ws edition out
    shift 2
    local -a fmt=("$@")
    ((${#fmt[@]} > 0)) || fmt=(rustfmt)
    WZ_FMT_GRADED=0
    WZ_FMT_UNFORMATTED=""
    WZ_FMT_REPORT=""
    while IFS= read -r path; do
        [[ -n "$path" ]] || continue
        place="$(wz_fmt_place "$path")"
        [[ -n "$place" ]] || continue
        IFS=$'\t' read -r pkg ws <<<"$place"
        if wz_fmt_listed "$ws" "${WZ_FMT_SKIP_WORKSPACES:-}"; then
            continue
        fi
        if ! edition="$(wz_fmt_edition "$spec" "$pkg" "$ws")"; then
            echo "${who}: no edition resolves for ${path}: $(wz_fmt_manifest_of "$pkg") inherits" \
                 "one $(wz_fmt_manifest_of "$ws") does not state, or a manifest cannot be read." \
                 "A guessed edition formats differently, so this refuses rather than assumes." >&2
            return 1
        fi
        [[ "$edition" != - ]] || continue
        WZ_FMT_GRADED=$((WZ_FMT_GRADED + 1))
        if ! out="$(wz_fmt_read "$spec" "$path" | "${fmt[@]}" --check --edition "$edition" 2>&1)" \
            || [[ -n "$out" ]]; then
            WZ_FMT_UNFORMATTED="${WZ_FMT_UNFORMATTED}${path} (edition ${edition})"$'\n'
            WZ_FMT_REPORT="${WZ_FMT_REPORT}${path}:"$'\n'"${out}"$'\n'
        fi
    done
}

# wz_fmt_landed <who> <base>..<tip>: rustfmt over each .rs the range adds or
# changes, read from <tip>'s tree with that tree's population and editions: the
# sources a landing carries, its merge included, which no commit hook formatted
# (pre-push gate 1c). Prints each unformatted path, and fails on one or where the
# range or the tree cannot be read.
wz_fmt_landed() {
    local who="$1" range="$2" tip changed line
    tip="${range##*..}"
    if ! changed="$(git diff --name-only --diff-filter=ACMR "$range" -- '*.rs')"; then
        echo "${who}: \`git diff ${range}\` failed; the landing's Rust sources were not read." >&2
        return 2
    fi
    [[ -n "$changed" ]] || return 0
    if ! command -v rustfmt >/dev/null 2>&1; then
        echo "${who}: rustfmt not on PATH; the landing's Rust sources were not read." >&2
        return 2
    fi
    wz_fmt_scope_load "${tip}:" "$who" || return 1
    wz_fmt_grade "${tip}:" "$who" <<<"$changed" || return 1
    if [[ -n "$WZ_FMT_UNFORMATTED" ]]; then
        echo "${who}: rustfmt FAIL on the sources the landing carries:" >&2
        while IFS= read -r line; do
            [[ -z "$line" ]] || echo "    ${line}" >&2
        done <<<"$WZ_FMT_UNFORMATTED"
        return 1
    fi
}

# The selftest: a throwaway git tree holding one workspace whose crate brings a module in by
# `include!` from a build script's output and holds a file no `mod` names, both unformatted,
# beside formatted sources `cargo fmt` reaches and an unformatted one in no package. It runs the
# real `cargo fmt --verbose` for what it reaches, and holds what this file derives and grades from
# that: the two unreached sources red and green once formatted, the bytes of the tree the spec
# names, and a skipped workspace ungraded.
wz_fmt_selftest() {
    local tmp root channel rc tool
    for tool in git cargo rustfmt comm; do
        if ! command -v "$tool" >/dev/null 2>&1; then
            echo "rust-fmt-scope selftest: FAIL -- ${tool} is not on PATH; nothing was graded" >&2
            return 1
        fi
    done
    root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
    # The pinned rustfmt, as Layer 0 runs it: a fixture outside the tree has no toolchain file.
    channel="$(sed -n 's/^ *channel *= *"\([^"]*\)".*/\1/p' "${root}/rust-toolchain.toml")"
    channel="${channel%%$'\n'*}"
    tmp="$(mktemp -d)" || return 1
    (
        cd "$tmp" || exit 1
        if [[ -n "$channel" ]]; then
            export RUSTUP_TOOLCHAIN="$channel"
        fi
        _wz_fmt_selftest_arms
    )
    rc=$?
    rm -rf "$tmp"
    return "$rc"
}

# A source of the fixture, formatted (`-good`) or not (`-bad`).
_wz_fmt_fixture() {
    case "$1" in
        gate-bad) printf 'pub fn two()->u8{2}\n' ;;
        gate-good) printf 'pub fn two() -> u8 {\n    2\n}\n' ;;
        orphan-bad) printf 'pub fn three( )->u8{ 3 }\n' ;;
        orphan-good) printf 'pub fn three() -> u8 {\n    3\n}\n' ;;
        use-2021) printf 'use x::{a10, a9};\n' ;;
        use-2024) printf 'use x::{a9, a10};\n' ;;
    esac
}

# The arms of the selftest, in the fixture's root.
_wz_fmt_selftest_arms() {
    local pass=0 fail=0 reached unreached
    _wz_fmt_expect() {
        if [[ "$2" == "$3" ]]; then
            echo "  ok    $1"
            pass=$((pass + 1))
        else
            echo "  FAIL  $1"
            printf '        want: %q\n        got:  %q\n' "$3" "$2"
            fail=$((fail + 1))
        fi
    }
    mkdir -p fx/src/gates loose || return 1
    printf '[workspace]\nmembers = ["fx"]\nresolver = "2"\n\n[workspace.package]\nedition = "2021"\n' \
        >Cargo.toml
    printf '[package]\nname = "fx"\nversion = "0.0.0"\nedition.workspace = true\npublish = false\n' \
        >fx/Cargo.toml
    # The build script declares the gates' modules into a file the crate root includes, as
    # tools/wz-verify's does: cargo fmt runs no build script, so it never reaches them.
    printf '%s\n' 'fn main() {' \
        '    let out = std::env::var("OUT_DIR").unwrap();' \
        '    let gates = "#[path = \"gates/a.rs\"]\nmod a;\n";' \
        '    std::fs::write(format!("{out}/gates.rs"), gates).unwrap();' \
        '}' >fx/build.rs
    printf 'mod reached;\n\ninclude!(concat!(env!("OUT_DIR"), "/gates.rs"));\n' >fx/src/lib.rs
    printf 'pub fn one() -> u8 {\n    1\n}\n' >fx/src/reached.rs
    _wz_fmt_fixture gate-bad >fx/src/gates/a.rs
    _wz_fmt_fixture orphan-bad >fx/src/orphan.rs
    printf 'fn  x(){}\n' >loose/x.rs
    git init -q . && git add -A || return 1

    reached="$(mktemp)" || return 1
    cargo fmt -- --check --color=never --verbose 2>&1 | sed -n 's/^Formatting //p' >"$reached"
    _wz_fmt_expect "cargo fmt reaches the crate root, its mod and the build script" \
        "$(LC_ALL=C sort "$reached" | sed 's|.*/fx/|fx/|' | tr '\n' ' ')" \
        "fx/build.rs fx/src/lib.rs fx/src/reached.rs "
    unreached="$(wz_fmt_unreached "$reached")"
    rm -f "$reached"
    _wz_fmt_expect "what it does not reach: the included gate, the orphan and the loose file" \
        "$(tr '\n' ' ' <<<"$unreached")" "fx/src/gates/a.rs fx/src/orphan.rs loose/x.rs "

    wz_fmt_scope_load ':' 'rust-fmt-scope selftest' || return 1
    wz_fmt_grade ':' 'rust-fmt-scope selftest' <<<"$unreached" || return 1
    _wz_fmt_expect "the two unformatted sources of the workspace are red, the loose one ungraded" \
        "${WZ_FMT_GRADED}|${WZ_FMT_UNFORMATTED}" \
        "2|fx/src/gates/a.rs (edition 2021)"$'\n'"fx/src/orphan.rs (edition 2021)"$'\n'
    wz_fmt_grade ':' 'rust-fmt-scope selftest' <<<$'fx/src/lib.rs\nfx/src/reached.rs\nfx/build.rs' \
        || return 1
    _wz_fmt_expect "the formatted sources are green" "${WZ_FMT_GRADED}|${WZ_FMT_UNFORMATTED}" "3|"

    _wz_fmt_fixture gate-good >fx/src/gates/a.rs
    _wz_fmt_fixture orphan-good >fx/src/orphan.rs
    wz_fmt_grade '' 'rust-fmt-scope selftest' <<<"$unreached" || return 1
    _wz_fmt_expect "formatted in the checkout, the checkout is green" \
        "${WZ_FMT_GRADED}|${WZ_FMT_UNFORMATTED}" "2|"
    wz_fmt_grade ':' 'rust-fmt-scope selftest' <<<"$unreached" || return 1
    _wz_fmt_expect "the index still holds the unformatted bytes, and is red" \
        "${WZ_FMT_GRADED}|$(grep -c . <<<"$WZ_FMT_UNFORMATTED")" "2|2"
    git add -A || return 1
    wz_fmt_grade ':' 'rust-fmt-scope selftest' <<<"$unreached" || return 1
    _wz_fmt_expect "formatted in the index, the index is green" \
        "${WZ_FMT_GRADED}|${WZ_FMT_UNFORMATTED}" "2|"

    _wz_fmt_fixture gate-bad >fx/src/gates/a.rs
    WZ_FMT_SKIP_WORKSPACES=. wz_fmt_grade '' 'rust-fmt-scope selftest' <<<"$unreached" || return 1
    _wz_fmt_expect "a skipped workspace is not graded" "${WZ_FMT_GRADED}|${WZ_FMT_UNFORMATTED}" "0|"

    # Each package is graded with its own edition: one states 2024, one inherits the
    # workspace's 2021. The two editions order `use` items differently, so a file formatted
    # for one is red under the other, and an edition read from anywhere but the owning
    # manifest turns one of these arms red.
    mkdir -p e24/src inh/src || return 1
    printf '%s\n' '[workspace]' 'members = ["fx", "e24", "inh"]' 'resolver = "2"' '' \
        '[workspace.package]' 'edition = "2021"' >Cargo.toml
    printf '[package]\nname = "e24"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n' \
        >e24/Cargo.toml
    printf '[package]\nname = "inh"\nversion = "0.0.0"\nedition.workspace = true\npublish = false\n' \
        >inh/Cargo.toml
    _wz_fmt_fixture use-2024 >e24/src/lib.rs
    _wz_fmt_fixture use-2021 >inh/src/lib.rs
    git add -A || return 1
    wz_fmt_scope_load ':' 'rust-fmt-scope selftest' || return 1
    wz_fmt_grade ':' 'rust-fmt-scope selftest' <<<$'e24/src/lib.rs\ninh/src/lib.rs' || return 1
    _wz_fmt_expect "a stated 2024 and an inherited 2021 each grade green under their own" \
        "${WZ_FMT_GRADED}|${WZ_FMT_UNFORMATTED}" "2|"
    _wz_fmt_fixture use-2021 >e24/src/lib.rs
    _wz_fmt_fixture use-2024 >inh/src/lib.rs
    git add -A || return 1
    wz_fmt_grade ':' 'rust-fmt-scope selftest' <<<$'e24/src/lib.rs\ninh/src/lib.rs' || return 1
    _wz_fmt_expect "each formatted for the other edition is red, named by its own" \
        "${WZ_FMT_GRADED}|${WZ_FMT_UNFORMATTED}" \
        "2|e24/src/lib.rs (edition 2024)"$'\n'"inh/src/lib.rs (edition 2021)"$'\n'

    # A package below the workspace that no workspace of its own holds is the workspace's
    # until the workspace excludes it: graded red first, then ungraded under the exclude,
    # which may span lines and name its path with a trailing slash. A package of a
    # workspace nested in an excluded directory stays its own workspace's.
    mkdir -p left-out/pkg/src left-out/own/src || return 1
    printf '[package]\nname = "pkg"\nversion = "0.0.0"\nedition = "2021"\npublish = false\n' \
        >left-out/pkg/Cargo.toml
    _wz_fmt_fixture gate-bad >left-out/pkg/src/lib.rs
    printf '%s\n' '[workspace]' '' '[package]' 'name = "own"' 'version = "0.0.0"' \
        'edition = "2021"' 'publish = false' >left-out/own/Cargo.toml
    _wz_fmt_fixture gate-bad >left-out/own/src/lib.rs
    git add -A || return 1
    wz_fmt_scope_load ':' 'rust-fmt-scope selftest' || return 1
    wz_fmt_grade ':' 'rust-fmt-scope selftest' <<<$'left-out/pkg/src/lib.rs\nleft-out/own/src/lib.rs' || return 1
    _wz_fmt_expect "a package under the workspace and one of a nested workspace, both red" \
        "${WZ_FMT_GRADED}|${WZ_FMT_UNFORMATTED}" \
        "2|left-out/pkg/src/lib.rs (edition 2021)"$'\n'"left-out/own/src/lib.rs (edition 2021)"$'\n'
    printf '%s\n' '[workspace]' 'members = ["fx", "e24", "inh"]' 'exclude = [' \
        '    "left-out/", # the excluded tree' ']' 'resolver = "2"' '' \
        '[workspace.package]' 'edition = "2021"' >Cargo.toml
    git add -A || return 1
    wz_fmt_scope_load ':' 'rust-fmt-scope selftest' || return 1
    _wz_fmt_expect "the exclude is read from the root of the tree" "${WZ_FMT_EXCLUDED_DIRS}" \
        "left-out"$'\n'
    wz_fmt_grade ':' 'rust-fmt-scope selftest' <<<$'left-out/pkg/src/lib.rs\nleft-out/own/src/lib.rs' || return 1
    _wz_fmt_expect "the excluded package is ungraded, the nested workspace's still red" \
        "${WZ_FMT_GRADED}|${WZ_FMT_UNFORMATTED}" "1|left-out/own/src/lib.rs (edition 2021)"$'\n'

    echo "rust-fmt-scope selftest: ${pass}/$((pass + fail)) arm(s) pass"
    ((fail == 0))
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    if [[ "${1:-}" == --selftest ]]; then
        wz_fmt_selftest
        exit $?
    fi
    echo "usage: bash scripts/lib/rust-fmt-scope.sh --selftest (the file is sourced otherwise)" >&2
    exit 2
fi
