#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- cargo's offline answer for the committed locks a commit
# moves: the grading `.githooks/pre-commit` Check 7 runs, held here so its selftest drives it.
#
# The hook runs under `set -euo pipefail`, so every failure here is read from its status and
# none is left to errexit: a bare `out="$(cargo ...)"` ends the hook at the line cargo fails
# on, before the lock is named. MEASURED: a lock whose workspace needs a crate missing from
# the offline cache ended the hook with cargo's 101 and no word, where the design names that
# lock and passes it to hosted Layer L. The selftest grades under `set -euo pipefail` with a
# cargo that fails, and holds that the grading reaches its end.
#
# Sourced, not run, but for `--selftest`. The shebang is for shellcheck.

_wz_lock_lib="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# wz_lock_offline_grade <locks> <who>: whether each lock of the newline-separated <locks>, a
# path from the checkout's root, still resolves against its manifests (`cargo metadata --locked
# --offline`). Sets WZ_LOCK_STALE to the locks cargo would have to move, one a line. A lock cargo
# cannot answer for offline is named on stderr, after <who>, and passed: hosted Layer L judges
# it. Returns 1 only when a pinning workspace cannot be laid out.
wz_lock_offline_grade() {
    local lock dir layout out rc why line
    WZ_LOCK_STALE=""
    while IFS= read -r lock; do
        if [[ -z "$lock" ]]; then
            continue
        fi
        dir="."
        if [[ "$lock" == */* ]]; then
            dir="${lock%/*}"
        fi
        layout=""
        # A pinning repository's workspace holds wz under its root, which this tree does not
        # carry (scripts/lib/pinning_layout.py): cargo reads its lock in a layout outside the
        # checkout.
        if python3 "$_wz_lock_lib/pinning_layout.py" --needs "$dir"; then
            if ! layout="$(mktemp -d)"; then
                echo "$2: no directory to lay $dir out in" >&2
                return 1
            fi
            if ! python3 "$_wz_lock_lib/pinning_layout.py" --lay-out "$dir" \
                "$layout/workspace" >/dev/null; then
                rm -rf -- "$layout"
                echo "$2: $dir could not be laid out with wz under its root" >&2
                return 1
            fi
            dir="$layout/workspace"
        fi
        rc=0
        out="$(cd "$dir" && cargo metadata --locked --offline --format-version 1 2>&1 >/dev/null)" \
            || rc=$?
        if [[ -n "$layout" ]]; then
            rm -rf -- "$layout"
        fi
        if ((rc == 0)); then
            continue
        fi
        if [[ "$out" == *"because --locked was passed"* ]]; then
            WZ_LOCK_STALE+="$lock"$'\n'
            continue
        fi
        why="cargo metadata failed"
        while IFS= read -r line; do
            if [[ "$line" == error* ]]; then
                why="$line"
                break
            fi
        done <<<"$out"
        echo "$2: $lock does not resolve offline ($why); passed, hosted Layer L judges it" >&2
    done <<<"$1"
    return 0
}

# The selftest: a throwaway tree of locks whose directories a cargo stub on PATH answers by
# name (stale, missing a crate, failing with no word, resolving), and a pinning workspace the
# grading must lay out. The grading runs in a shell of its own under `set -euo pipefail`, as
# the hook runs it.
wz_lock_offline_selftest() {
    local tmp rc tool
    for tool in python3 mktemp; do
        if ! command -v "$tool" >/dev/null 2>&1; then
            echo "lock-offline-grade selftest: FAIL -- ${tool} is not on PATH; nothing was graded" >&2
            return 1
        fi
    done
    tmp="$(mktemp -d)" || return 1
    (
        cd "$tmp" || exit 1
        _wz_lock_selftest_arms
    )
    rc=$?
    rm -rf -- "$tmp"
    return "$rc"
}

_wz_lock_selftest_arms() {
    local pass=0 fail=0 out rc log pin_pwd locks
    _wz_lock_expect() {
        if [[ "$2" == "$3" ]]; then
            echo "  ok    $1"
            pass=$((pass + 1))
        else
            echo "  FAIL  $1"
            printf '        want: %q\n        got:  %q\n' "$3" "$2"
            fail=$((fail + 1))
        fi
    }
    _wz_lock_holds() {
        case "$2" in
            *"$3"*) _wz_lock_expect "$1" yes yes ;;
            *) _wz_lock_expect "$1" "$2" "(a text holding) $3" ;;
        esac
    }
    mkdir -p bin stale missing silent fine pin || return 1
    # The stub logs where it ran, whether wz is a link there, and its arguments.
    cat >bin/cargo <<'STUB'
#!/usr/bin/env bash
linked=plain
if [[ -L wz ]]; then
    linked=linked
fi
printf '%s|%s|%s\n' "$PWD" "$linked" "$*" >>"$WZ_LOCK_STUB_LOG"
case "${PWD##*/}" in
    stale)
        echo "error: cannot update the lock file $PWD/Cargo.lock because --locked was passed to prevent this" >&2
        exit 101
        ;;
    missing)
        echo "    Updating crates.io index" >&2
        echo "error: no matching package named \`generator\` found" >&2
        exit 101
        ;;
    silent)
        exit 101
        ;;
esac
exit 0
STUB
    chmod +x bin/cargo || return 1
    printf '[workspace]\nmembers = ["library"]\nexclude = ["wz"]\n' >pin/Cargo.toml
    cat >drive.sh <<'DRIVE'
set -euo pipefail
source "$1"
wz_lock_offline_grade "$2" selftest
printf 'reached the end\n'
printf 'stale:%s\n' "${WZ_LOCK_STALE//$'\n'/ }"
DRIVE
    log="$PWD/stub.log"
    locks=$'missing/Cargo.lock\nstale/Cargo.lock\n\nsilent/Cargo.lock\nfine/Cargo.lock\npin/Cargo.lock\nCargo.lock\n'
    rc=0
    out="$(PATH="$PWD/bin:$PATH" WZ_LOCK_STUB_LOG="$log" \
        bash drive.sh "$_wz_lock_lib/lock-offline-grade.sh" "$locks" 2>&1)" || rc=$?
    _wz_lock_expect "under errexit, cargo failing on three locks, the grading reaches its end" \
        "$rc|$(grep -c '^reached the end$' <<<"$out")" "0|1"
    _wz_lock_expect "the stale lock alone is named stale" "${out##*$'\n'}" "stale:stale/Cargo.lock "
    _wz_lock_holds "a crate missing offline names the lock and cargo's error, and passes it" "$out" \
        "selftest: missing/Cargo.lock does not resolve offline (error: no matching package named \`generator\` found); passed, hosted Layer L judges it"
    _wz_lock_holds "a failure with no error line is named too" "$out" \
        "selftest: silent/Cargo.lock does not resolve offline (cargo metadata failed); passed"
    _wz_lock_expect "cargo is asked once a lock, the empty line skipped, offline and locked" \
        "$(wc -l <"$log" | tr -d ' ')|$(cut -d'|' -f3 "$log" | sort -u)" \
        "6|metadata --locked --offline --format-version 1"
    _wz_lock_expect "each lock is asked in its own directory, a root lock in the root" \
        "$(cut -d'|' -f1 "$log" | sed 's|.*/||' | head -4 | tr '\n' ' ')|$(sed -n 6p "$log" | cut -d'|' -f1)" \
        "missing stale silent fine |$PWD"
    pin_pwd="$(sed -n 5p "$log" | cut -d'|' -f1)"
    _wz_lock_expect "the pinning workspace is asked laid out, wz a link, and the layout removed" \
        "${pin_pwd##*/}|$(sed -n 5p "$log" | cut -d'|' -f2)|$([[ -e "${pin_pwd%/workspace}" ]] && echo kept || echo gone)" \
        "workspace|linked|gone"
    _wz_lock_expect "the other locks are asked where they are" \
        "$(cut -d'|' -f2 "$log" | grep -c '^plain$')" "5"

    # Refused: a pinning workspace with no directory to lay it out in ends the grading, named.
    : >"$log"
    rc=0
    out="$(TMPDIR="$PWD/absent" PATH="$PWD/bin:$PATH" WZ_LOCK_STUB_LOG="$log" \
        bash drive.sh "$_wz_lock_lib/lock-offline-grade.sh" $'fine/Cargo.lock\npin/Cargo.lock\n' 2>&1)" \
        || rc=$?
    _wz_lock_expect "a layout that cannot be made fails the grading, and cargo is not asked for it" \
        "$rc|$(grep -c '^reached the end$' <<<"$out")|$(wc -l <"$log" | tr -d ' ')" "1|0|1"
    _wz_lock_holds "the refusal names the workspace" "$out" "selftest: no directory to lay pin out in"

    # The hook grades with this function, not a copy of its loop.
    _wz_lock_holds "the commit hook calls this grading" \
        "$(cat -- "$_wz_lock_lib/../../.githooks/pre-commit")" \
        "wz_lock_offline_grade \"\$asked_locks\" 'pre-commit'"

    echo "lock-offline-grade selftest: ${pass}/$((pass + fail)) arm(s) pass"
    ((fail == 0))
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    if [[ "${1:-}" == --selftest ]]; then
        wz_lock_offline_selftest
        exit $?
    fi
    echo "usage: bash scripts/lib/lock-offline-grade.sh --selftest (the file is sourced otherwise)" >&2
    exit 2
fi
