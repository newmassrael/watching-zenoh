#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The runner cargo gives the message_ir bench to: the program under callgrind, and for each path it
# prints the count of, the instructions of one message or piece, callees included.
set -euo pipefail
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
valgrind --tool=callgrind --collect-atstart=no --toggle-collect='*::measured_*' \
    --callgrind-out-file="$out/ir" "$1" >"$out/counts" 2>"$out/log" || { cat "$out/log" >&2; exit 1; }
callgrind_annotate --inclusive=yes --threshold=100 "$out/ir" >"$out/table"
awk -F '\t' '
    NR == FNR { split($2, n, " "); count[$1] = n[1]; unit[$1] = n[2]; next }
    match($0, /::measured_[a-z_]+/) {
        name = substr($0, RSTART + 2, RLENGTH - 2)
        line = $0; sub(/^ +/, "", line); sub(/[ (].*/, "", line); gsub(/,/, "", line)
        if (line + 0 > ir[name] + 0) ir[name] = line
    }
    END {
        for (name in count) {
            if (!(name in ir)) { print "no reading of " name > "/dev/stderr"; bad = 1; continue }
            printf "%s\t%.1f\tIr per one of %s\n", name, ir[name] / count[name], unit[name] | "sort"
        }
        exit bad
    }
' "$out/counts" "$out/table"
