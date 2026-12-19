#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# size-explain.sh -- the bytes of size cases explained down to the source lines whose names match a
# pattern (`size_ledger_gate.py --explain --lines`), run through bx on a machine that can hold it.
#
# Usage: bash scripts/size-explain.sh <lines-regex> <case>...
#        bash scripts/size-explain.sh --tier
#
# The printed report comes back as target/sz/explain-lines.txt, and each case's whole report as
# target/size-ledger/explain-<case>.json.
#
# The run provisions the pinned Kconfig interpreter before it reads a case (the provisioner is
# idempotent): a machine without it ended every such run on "kconfiglib is not installed".
#
# Its cases are built with the C compiler the tree pins (scripts/lib/pinned_cc.py, first on PATH and
# named by CC and CXX), so an explanation reads the bytes that compiler makes, on any machine; a
# machine without it is refused by name. Reports made before the pin read the machine's own cc and
# are not comparable with those made after it.
#
# The memory is stated here. bx learns what a command needs from the past runs of the same words,
# and the pattern and the cases are words, so each new pattern is a command bx has not seen and its
# request was guessed from others; guesses of 1090 MB and 1154 MB were killed for memory
# (2026-12-10). A declared command of bx.toml takes no words (`bx --command` refuses any), so the
# one caller states the range (docs/rfc/0021 of bx, 4.1). The floor is above every peak recorded
# for this run, 1.39 to 1.82 GB over eight runs on four machines, with room for a heavier case; the
# run is not moldable, so any grant from the floor up holds it.
#
# --tier is the reading scripts/lib/measure_tier.py keeps for a commit, run as the declared command
# measure-explain of bx.toml: the cases zenoh-pico is compared in, every body listed (the pattern `.`,
# which entity_image_gate.py reads), the printed report written to its file alone, since a listing
# of every body is too long for a log. It takes no words: a declared command takes none, so its memory
# is stated there.
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"
BX="$(command -v bx || printf '%s' "$HOME/.local/bin/bx")"
EXPLAIN_FLOOR_MB=2560
EXPLAIN_WANT_MB=4096

TIER_CASES=(pico-api-coop-nostd pico-client-coop-nostd pico-peer-coop)

die() { echo "size-explain: $*" >&2; exit 2; }

listed_only=0
if [ "${1:-}" = "--tier" ]; then
    [ $# -eq 1 ] || die "--tier takes no words: its cases are TIER_CASES"
    set -- --here . "${TIER_CASES[@]}"
    listed_only=1
fi

if [ "${1:-}" = "--here" ]; then
    shift
    [ $# -ge 2 ] || die "--here takes a pattern and at least one case"
    if ! log="$(bash scripts/provision-kconfiglib.sh 2>&1)"; then
        printf '%s\n' "$log" >&2
        die "the pinned Kconfig interpreter could not be provisioned"
    fi
    pinned_cc="$(python3 -I scripts/lib/pinned_cc.py --exports)" \
        || die "not the pinned C compiler (pinned_cc.py said why above)"
    eval "$pinned_cc"
    pattern="$1"
    shift
    # shellcheck source=scripts/lib/artifact-root.sh
    source "$ROOT/scripts/lib/artifact-root.sh"
    wz_artifact_root_init "$ROOT" || exit 2
    mkdir -p "$WZ_ARTIFACTS/target/sz"
    if [ "$listed_only" -eq 1 ]; then
        python3 scripts/lib/size_ledger_gate.py --explain --lines "$pattern" "$@" \
            >"$WZ_ARTIFACTS/target/sz/explain-lines.txt"
        echo "size-explain: every body of $* listed in $WZ_ARTIFACTS/target/sz/explain-lines.txt"
    else
        python3 scripts/lib/size_ledger_gate.py --explain --lines "$pattern" "$@" \
            | tee "$WZ_ARTIFACTS/target/sz/explain-lines.txt"
    fi
    exit 0
fi

[ $# -ge 2 ] || die "usage: bash scripts/size-explain.sh <lines-regex> <case>..."
pattern="$1"
shift
artifacts=(--artifact target/sz/explain-lines.txt)
for c in "$@"; do
    case "$c" in
        -*) die "'$c' is no case: options of --explain other than --lines are not taken here" ;;
    esac
    artifacts+=(--artifact "target/size-ledger/explain-$c.json")
done
exec "$BX" --memory-floor "$EXPLAIN_FLOOR_MB" --memory-want "$EXPLAIN_WANT_MB" --label size-explain \
    "${artifacts[@]}" -- bash scripts/size-explain.sh --here "$pattern" "$@"
