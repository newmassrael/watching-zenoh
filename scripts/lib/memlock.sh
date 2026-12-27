#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- the locked memory a lane's tests need: raising RLIMIT_MEMLOCK, as one spelling with more than
# one caller (Layers C1cc and E18 of run-ci.sh, and the action of bx.toml that runs E18's
# shared-memory differential).
#
# A shared-memory segment is `mlock`ed whole, and a hosted runner grants 8 MiB
# (`soft=8388608 hard=8388608`) where a build host grants GiB, so a test that locks more fails
# there alone.
#
# Source this file, then call `memlock_raise <bytes>` in the shell that runs the tests: the limit
# is this process's and its children's, so a caller that raises in one shell and tests in another
# has raised nothing.

# `ulimit` speaks KIBIBYTES and the callers state BYTES. Converted at the one place that reads the
# limit, so no sentence prints one in each unit. -1 is unlimited.
_memlock_bytes() {
    local s
    s="$(ulimit "$1")"
    if [[ "$s" == "unlimited" ]]; then echo "-1"; else echo "$((s * 1024))"; fi
}
memlock_soft_bytes() { _memlock_bytes -Sl; }
memlock_hard_bytes() { _memlock_bytes -Hl; }

# Raise this shell's RLIMIT_MEMLOCK toward `$1` bytes, by the two routes an unprivileged process
# has. Best-effort throughout: the caller prints the limit it got, and a test the limit is too
# small for fails.
memlock_raise() {
    local need="$1" hard soft
    hard="$(ulimit -Hl)"
    if [[ "$hard" == "unlimited" ]]; then
        ulimit -l unlimited 2>/dev/null || true
    else
        ulimit -l "$hard" 2>/dev/null || true
    fi
    soft="$(memlock_soft_bytes)"
    # Asked for whenever the ceiling is not already unlimited, not only when it is below `need`:
    # `need` is one test's worth, and tests that run at once hold more than one.
    if [[ "$soft" != "-1" ]] && sudo -n true 2>/dev/null; then
        # Raising the HARD limit needs privilege. A CI runner is precisely where that is
        # available, and `prlimit` on our own pid is the narrowest form of it: no test runs as
        # root. UNLIMITED first, for the reason above.
        sudo -n prlimit --memlock=unlimited:unlimited --pid $$ 2>/dev/null ||
            sudo -n prlimit "--memlock=${need}:${need}" --pid $$ 2>/dev/null || true
        ulimit -l unlimited 2>/dev/null || true
        # RAISE ONLY: `ulimit -l` takes any value the process may set, downward included.
        soft="$(memlock_soft_bytes)"
        if [[ "$soft" != "-1" ]] && ((soft < need)); then
            ulimit -l "$(((need + 1023) / 1024))" 2>/dev/null || true
        fi
    fi
}

# ─── selftest ───────────────────────────────────────────────────────
#
# `memlock_raise`'s privileged branch runs only where passwordless sudo exists, which on every
# developer box here is nowhere, so the arms below drive it against a STUB `sudo` on PATH which
# records its argv: what is graded is the DECISION (did this function ask for a bigger ceiling)
# and not whether the host would have granted it.
#
# Run: bash scripts/lib/memlock.sh --selftest
#
# shellcheck disable=SC2030,SC2031  # each arm runs `memlock_raise` inside a `$( )` so the stub
# PATH and the log path are scoped to that one call: an arm must not inherit the previous arm's
# environment, and the value each one needs is what it echoes.
wz_memlock_selftest() {
    local tmp pass=0 fail=0 log
    tmp="$(mktemp -d)" || return 1
    log="$tmp/sudo.argv"

    # A `sudo` that says yes to `-n true`, records every other invocation, and changes no limit.
    # shellcheck disable=SC2016  # these lines are the STUB's source, not this script's: `$1` and
    # `$*` must reach the stub unexpanded.
    printf '%s\n' \
        '#!/usr/bin/env bash' \
        'if [ "$1" = "-n" ] && [ "$2" = "true" ]; then exit 0; fi' \
        'printf "%s\n" "$*" >> "${WZ_MEMLOCK_SELFTEST_LOG}"' \
        'exit 0' >"$tmp/sudo"
    chmod +x "$tmp/sudo"

    _t() { # name, expected, actual
        if [ "$2" = "$3" ]; then
            echo "  ok    $1"
            pass=$((pass + 1))
        else
            echo "  FAIL  $1  want '$2', got '$3'"
            fail=$((fail + 1))
        fi
    }

    # A ceiling that already admits `need` must still be asked to rise.
    local asked
    asked="$(
        export WZ_MEMLOCK_SELFTEST_LOG="$log" PATH="$tmp:$PATH"
        : >"$log"
        memlock_raise 1024 >/dev/null 2>&1
        command grep -c -- '--memlock=unlimited:unlimited' "$log"
    )"
    _t "a ceiling that admits the need still asks for more" 1 "$asked"

    # And it asks for UNLIMITED first, not for `need`.
    local first
    first="$(
        export WZ_MEMLOCK_SELFTEST_LOG="$log" PATH="$tmp:$PATH"
        : >"$log"
        memlock_raise 1024 >/dev/null 2>&1
        head -n 1 "$log" | command grep -o -- '--memlock=[^ ]*'
    )"
    _t "the first ask is for unlimited" "--memlock=unlimited:unlimited" "$first"

    # And it never LOWERS the ceiling.
    local before after
    before="$(memlock_soft_bytes)"
    after="$(
        export WZ_MEMLOCK_SELFTEST_LOG="$log" PATH="$tmp:$PATH"
        memlock_raise 1024 >/dev/null 2>&1
        memlock_soft_bytes
    )"
    if [ "$before" = "-1" ] || [ "$after" = "-1" ] || ((after >= before)); then
        echo "  ok    the raise never lowers the ceiling  (${before} -> ${after})"
        pass=$((pass + 1))
    else
        echo "  FAIL  the raise LOWERED the ceiling: ${before} -> ${after}"
        fail=$((fail + 1))
    fi

    rm -rf "$tmp"
    echo "memlock selftest: $((pass))/$((pass + fail)) arm(s) pass"
    [ "$fail" -eq 0 ]
}

if [[ "${BASH_SOURCE[0]}" == "$0" && "${1:-}" == "--selftest" ]]; then
    wz_memlock_selftest
    exit $?
fi
