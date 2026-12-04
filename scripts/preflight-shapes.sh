#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R4954 (no register item) -- compile every cargo build shape the lanes make, first and alone.
#
#   bash scripts/preflight-shapes.sh             every shape, as one `bx --checks preflight` call
#   bash scripts/preflight-shapes.sh --plan      the shapes, each lane's reading and every part of a
#                                                lane not derived; run nothing
#   bash scripts/preflight-shapes.sh --check     run nothing; 1 while a lane is not wholly derived
#   bash scripts/preflight-shapes.sh --selftest  the reader's selftest (a fixture; spawns nothing)
#
# The lanes of scripts/run-ci.sh are read for the cargo builds they make, each build becomes the
# compile-only command that builds what it builds (`cargo check`, or `cargo clippy` with the
# lane's own lints), and those commands run as the units of bx.toml's [checks.preflight]: a compile
# or clippy error in a feature shape is red in minutes, where the lanes give it after their whole
# run. scripts/lib/preflight_shapes.py says how a lane is read and what is not derived. A pass here
# says the shapes compile; the lanes stay the verdict.
#
# The shapes are read from HEAD and bx sends the working state, so a dirty or untracked tree is
# refused (as scripts/verify-once.sh refuses it).
#
# Exit codes: 0 every shape compiled; 1 a shape failed, or (--check) a lane is not derived;
# 2 usage, a dirty tree, no bx, or no plan; 3 no shape failed and one was not measured.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

usage() {
    sed -n '7,11p' "$0" | sed 's/^# \{0,1\}//'
}

if [[ $# -gt 1 ]]; then
    usage >&2
    exit 2
fi
case "${1:-}" in
--plan)
    exec python3 -I scripts/lib/preflight_shapes.py plan
    ;;
--check)
    exec python3 -I scripts/lib/preflight_shapes.py check
    ;;
--selftest)
    exec python3 -I scripts/lib/preflight_shapes.py --selftest
    ;;
-h | --help)
    usage
    exit 0
    ;;
"") ;;
*)
    echo "preflight-shapes: unknown argument \`$1\`" >&2
    usage >&2
    exit 2
    ;;
esac

if [[ -n "$(git status --porcelain)" ]]; then
    echo "preflight-shapes: the tree is dirty or has untracked files. Commit first: the shapes are" >&2
    echo "                  read from HEAD, and the fleet is sent the working state." >&2
    git status --short >&2
    exit 2
fi

bx_bin="$(command -v bx || true)"
if [[ -z "$bx_bin" && -x "$HOME/.local/bin/bx" ]]; then
    bx_bin="$HOME/.local/bin/bx"
fi
if [[ -z "$bx_bin" ]]; then
    echo "preflight-shapes: no bx on PATH or at ~/.local/bin/bx; the shapes run in the fleet through it" >&2
    exit 2
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The plan is made once: the units bx runs and the report reads are the same lines.
if ! python3 -I scripts/lib/preflight_shapes.py units >"$work/units.jsonl"; then
    echo "preflight-shapes: no plan was made (the lines above say why)" >&2
    exit 2
fi
count="$(grep -c . "$work/units.jsonl" || true)"
echo "preflight-shapes: $count shape(s) in one \`bx --checks preflight\` call"
bx_rc=0
"$bx_bin" --checks preflight --results "$work/results.jsonl" -- cat "$work/units.jsonl" || bx_rc=$?
echo "preflight-shapes: bx --checks ended $bx_rc; one line a shape, a failure first"
python3 -I scripts/lib/preflight_shapes.py report --units "$work/units.jsonl" \
    --results "$work/results.jsonl"
