# shellcheck shell=bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The number a ledger round takes, read from the store and nowhere else, and what each part of a
# filing took (`part`, `say_took`), which `scripts/file-round.sh` and `scripts/append-round.sh` say.
#
# R4392 (no register item) -- one read of the number a round takes.
#
# `scripts/file-round.sh` takes it on a queue candidate, the one place a round is
# filed; the read stays its own file so that any later reader of "the last round"
# reads the store the same way instead of a commit subject.

# The highest `Round N` the store holds, or nothing when the store lists none.
# `mnemosyne-cli` must be on PATH; the caller has already checked that it is.
wz_last_round() {
    mnemosyne-cli query --list-changelog \
        | sed -n 's/^Round \([0-9][0-9]*\)$/\1/p' \
        | sort -n | tail -n 1
}

# What each part of the script that sources this took: the numbers that say which one to make faster. `all`
# holds what no part names too, from this file's reading on.
took=()
took_since="${EPOCHREALTIME//[!0-9]/}"
part() { # <name> <command...>
    local name="$1" began="${EPOCHREALTIME//[!0-9]/}" rc=0
    shift
    "$@" || rc=$?
    took+=("$name $(((${EPOCHREALTIME//[!0-9]/} - began) / 1000)) ms")
    return "$rc"
}
say_took() { # <script>
    local IFS=';'
    echo "$1: took: ${took[*]};all $(((${EPOCHREALTIME//[!0-9]/} - took_since) / 1000)) ms"
}
