#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R4296 (no register item) -- the `cargo test` arguments that run ONE test file of a crate,
# wherever the crate keeps the file.
#
#   wz_test_args wz-integration-tests link_emitter_b6
#   cargo test -p wz-integration-tests "${WZ_TEST_ARGS[@]}" --quiet
#
# A crate's integration test file is `tests/<name>.rs`, an executable of its own (`--test <name>`),
# or, once `scripts/lib/merge_tests.py` has merged the crate, `tests/<target>/files/<name>.rs`, a
# module of the executable `<target>`, where the test of the file is `files::<name>::<test>`:
# `--test <target> files::<name>::`. libtest's filter is a substring, and the `files::` before the
# name is what makes it pick this file and not another whose name ends in it. A script that spelled
# `--test <name>` would hold the layout and break at every move; this sets the spelling for the
# layout the tree is in, in the array `WZ_TEST_ARGS` (two words after a merge, so an array, which a
# caller expands quoted).
#
# The caller puts `"${WZ_TEST_ARGS[@]}"` where `--test <name>` stood, BEFORE any `--`: cargo takes
# one filter before `--` and a test filter of the caller's own goes after it. An optional third
# argument names one test of the file (a filter inside it): `--test <name> <test>` before a merge,
# `--test <target> files::<name>::<test>` after it (with `--exact` after `--`, the whole path, which
# is the full name of the test in the merged executable).
#
# `scripts/lib/retarget_test_refs.py --verify` reads this spelling back (the call and the array are
# `--test <name> [<test>]`) for the lints that parse `run-ci.sh`.

# The arrays and the prefix below are read by the scripts that source this file.
# shellcheck disable=SC2034

# The repository root: where `crates/` is, from the caller's `repo_root` or from this file.
_wz_tt_root="${repo_root:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)}"

WZ_TEST_ARGS=()
WZ_TEST_TARGET=()
# `WZ_TEST_PREFIX` is what a libtest `--exact` name needs in front of a test's own name: the module
# path of the file in a merged target (`files::<name>::`), nothing in a file of its own. `--exact`
# compares the WHOLE name, so `--exact <test>` alone selects no test of a merged executable (`running
# 0 tests`, 2026-11-06, C1cc, C1cd, E5); a leg that names its test writes
# `--exact "${WZ_TEST_PREFIX}<test>"` after `--`.
WZ_TEST_PREFIX=""

# _wz_tt_named <crate> <path>: the name of the test target whose source root is <path> (from the
# crate's root), as its `[[test]]` table names it, else the one cargo gives it (the file's name, or
# the folder's of a `main.rs`). A merged target is named after its crate, so that a run of several
# packages, which prints a test by its executable's name alone, says whose test it is.
_wz_tt_named() {
    local crate="$1" path="$2" named
    named="$(awk -v want="$path" '
        /^\[\[test\]\][[:space:]]*$/ { if (inside && got == want) { print name; exit } inside = 1; name = ""; got = ""; next }
        /^\[/ { if (inside && got == want) { print name; exit } inside = 0; next }
        inside && /^name[[:space:]]*=/ { name = $0; sub(/^[^"]*"/, "", name); sub(/".*$/, "", name) }
        inside && /^path[[:space:]]*=/ { got = $0; sub(/^[^"]*"/, "", got); sub(/".*$/, "", got) }
        END { if (inside && got == want) print name }
    ' "$_wz_tt_root/crates/$crate/Cargo.toml" 2>/dev/null | head -n 1)"
    if [[ -n "$named" ]]; then
        printf '%s\n' "$named"
    elif [[ "$path" == */main.rs ]]; then
        path="${path%/main.rs}"
        printf '%s\n' "${path##*/}"
    else
        path="${path##*/}"
        printf '%s\n' "${path%.rs}"
    fi
}

# `WZ_TEST_TARGET` is `--test <target>` alone: what a command that BUILDS a test target and runs
# none (`cargo clippy`, `check`, `build`, `doc`) writes, since a filter is `cargo test`'s alone. A
# merged target holds many files, so it is the whole target that such a command builds.
wz_test_args() {
    local crate="$1" name="$2" within="${3:-}"
    local dir="$_wz_tt_root/crates/$crate/tests"
    local file target
    WZ_TEST_PREFIX=""
    if [[ -f "$dir/$name.rs" ]]; then
        WZ_TEST_TARGET=(--test "$(_wz_tt_named "$crate" "tests/$name.rs")")
        WZ_TEST_ARGS=("${WZ_TEST_TARGET[@]}")
        [[ -n "$within" ]] && WZ_TEST_ARGS+=("$within")
        return 0
    fi
    for file in "$dir"/*/files/"$name".rs; do
        [[ -f "$file" ]] || continue
        target="$(basename "$(dirname "$(dirname "$file")")")"
        target="$(_wz_tt_named "$crate" "tests/$target/main.rs")"
        WZ_TEST_TARGET=(--test "$target")
        WZ_TEST_ARGS=(--test "$target" "files::${name}::${within}")
        WZ_TEST_PREFIX="files::${name}::"
        return 0
    done
    # A name that is not a file must not widen the command to the whole crate (the argument would
    # be gone and `cargo test -p <crate>` runs every target): it names a target cargo refuses.
    echo "wz_test_args: $crate has no test file named $name" >&2
    WZ_TEST_TARGET=(--test "wz_test_args_found_no_file_${name}")
    WZ_TEST_ARGS=("${WZ_TEST_TARGET[@]}")
    return 1
}
