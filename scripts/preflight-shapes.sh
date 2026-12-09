#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R4954 (no register item) -- compile the cargo build shapes of the lanes, first and alone.
#
#   bash scripts/preflight-shapes.sh             the shapes of the lanes verify-once would run (tier
#                                                presubmit, no pass at their digest), as one bx
#                                                --checks call
#   bash scripts/preflight-shapes.sh --all       the shapes of every lane
#   bash scripts/preflight-shapes.sh --lanes L,M the shapes of the lanes named (the ids
#                                                gate_ledger.py plan --ids-out writes)
#   bash scripts/preflight-shapes.sh --plan      the shapes, each lane's reading, every part of a
#                                                lane not derived and the time the shapes are
#                                                expected to take, of the same lanes; run nothing
#   bash scripts/preflight-shapes.sh --check     run nothing; 1 while a lane (of every lane) is not
#                                                wholly derived
#   bash scripts/preflight-shapes.sh --selftest  the reader's selftest (a fixture; spawns nothing)
#   --base <ref>                                 the target of the diff (default origin/main)
#   --no-inherit                                 compile every shape, a pass at its key or not
#   --held-out <file>                            write there, comma-separated, the lanes that make a
#                                                shape whose key stands failed or flaky
#
# The lanes of scripts/run-ci.sh are read for the cargo builds they make, each build becomes the
# compile-only command that builds what it builds (`cargo check`, or `cargo clippy` with the
# lane's own lints), and those commands run as the units of bx.toml's [checks.preflight]: a compile
# or clippy error in a feature shape is red in minutes, where the lanes give it after their whole
# run. scripts/lib/preflight_shapes.py says how a lane is read and what is not derived. A pass here
# says the shapes compile; the lanes stay the verdict. By default only the lanes the branch moved
# and no pass covers are read, the set scripts/verify-once.sh runs (scripts/lib/gate_ledger.py
# plan): a shape is compiled where its lane is to run, and no more.
#
# Each shape's verdict is kept in the clone's receipt store under its key S(s, t), the digest of
# the cargo call's closure, its command and the runner's blob (lane_digest.build_record;
# docs/design/verify-incremental.md), and a shape with a pass at its key is not compiled again: it
# is inherited, whatever the commit, branch or merge. After a red, a run compiles the failed
# shapes and the shapes the repair moved. A key that passed and failed is flaky and holds its
# lanes until its inputs change, as a lane's does.
#
# Each run's seconds a shape are appended to wz-preflight-history.jsonl in the clone's git common
# directory (machine-local, never committed); --plan reads them for its TIME lines.
#
# The shapes are read from HEAD and bx sends the working state, so a dirty or untracked tree is
# refused (as scripts/verify-once.sh refuses it). A lane's value that a python program of the tree
# prints is read by running it while the plan is made; a tree that program leaves changed is
# refused too.
#
# Exit codes: 0 every shape compiled or has a pass at its key, or no lane is to run; 1 a shape
# failed or is flaky at its key, or (--check) a lane is not derived; 2 usage, a dirty tree, no bx,
# no plan, or a plan bx refused before it ran a shape; 3 no shape failed and one was not measured.
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

usage() {
    sed -n '7,22p' "$0" | sed 's/^# \{0,1\}//'
}

action=run
select=changed
lanes=""
base="origin/main"
inherit=1
held_out=""
while [[ $# -gt 0 ]]; do
    case "$1" in
    --plan | --check | --selftest)
        if [[ "$action" != run ]]; then
            echo "preflight-shapes: give one of --plan, --check and --selftest" >&2
            exit 2
        fi
        action="${1#--}"
        shift
        ;;
    --all)
        select=all
        shift
        ;;
    --lanes)
        if [[ $# -lt 2 ]]; then
            echo "preflight-shapes: --lanes needs the lanes, comma-separated" >&2
            exit 2
        fi
        select=named
        lanes="$2"
        shift 2
        ;;
    --base)
        if [[ $# -lt 2 ]]; then
            echo "preflight-shapes: --base needs a ref" >&2
            exit 2
        fi
        base="$2"
        shift 2
        ;;
    --no-inherit)
        inherit=0
        shift
        ;;
    --held-out)
        if [[ $# -lt 2 ]]; then
            echo "preflight-shapes: --held-out needs a file" >&2
            exit 2
        fi
        held_out="$2"
        shift 2
        ;;
    -h | --help)
        usage
        exit 0
        ;;
    *)
        echo "preflight-shapes: unknown argument \`$1\`" >&2
        usage >&2
        exit 2
        ;;
    esac
done

case "$action" in
selftest)
    exec python3 -I scripts/lib/preflight_shapes.py --selftest
    ;;
check)
    exec python3 -I scripts/lib/preflight_shapes.py check
    ;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
history="$(git rev-parse --path-format=absolute --git-common-dir)/wz-preflight-history.jsonl"

# The lanes verify-once would run: those the branch moved with no pass at their digest.
if [[ "$select" == changed ]]; then
    if [[ "$base" == origin/* ]]; then
        git fetch -q origin "${base#origin/}" 2>/dev/null \
            || echo "preflight-shapes: could not fetch $base; it is judged as it is here" >&2
    fi
    ledger_rc=0
    python3 -I scripts/lib/gate_ledger.py plan --mode changed --tier presubmit --base "$base" \
        --head HEAD --ids-out "$work/ids" >&2 || ledger_rc=$?
    case "$ledger_rc" in
    0)
        echo "preflight-shapes: no lane is to run (every lane the branch moved has a pass); no shape"
        exit 0
        ;;
    1) ;;
    *)
        echo "preflight-shapes: no lane plan was made (gate_ledger.py exit $ledger_rc, above)" >&2
        exit 2
        ;;
    esac
    lanes="$(cat "$work/ids")"
    select=named
fi
lane_args=()
if [[ "$select" == named ]]; then
    lane_args=(--lanes "$lanes")
fi

if [[ "$action" == plan ]]; then
    before="$(git status --porcelain)"
    plan_rc=0
    python3 -I scripts/lib/preflight_shapes.py plan --history "$history" ${lane_args[@]+"${lane_args[@]}"} \
        || plan_rc=$?
    if [[ "$(git status --porcelain)" != "$before" ]]; then
        echo "preflight-shapes: a program the plan ran to read a lane's value changed the tree:" >&2
        git status --short >&2
        exit 2
    fi
    # Which of those shapes have a pass at their key, as a run would select them; nothing is kept.
    if python3 -I scripts/lib/preflight_shapes.py units ${lane_args[@]+"${lane_args[@]}"} \
        --keys-out "$work/keys.jsonl" >"$work/all.jsonl"; then
        select_plan=(select --units "$work/all.jsonl" --keys "$work/keys.jsonl")
        [[ $inherit -eq 1 ]] || select_plan+=(--no-inherit)
        python3 -I scripts/lib/preflight_shapes.py "${select_plan[@]}" || true
    else
        echo "preflight-shapes: the shapes' keys could not be made (above); a run would refuse" >&2
        plan_rc=2
    fi
    exit "$plan_rc"
fi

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

# The plan is made once: the units bx runs and the report reads are the same lines, and each
# unit's key is made of the same tree.
head="$(git rev-parse HEAD)"
if ! python3 -I scripts/lib/preflight_shapes.py units ${lane_args[@]+"${lane_args[@]}"} \
    --keys-out "$work/keys.jsonl" >"$work/all.jsonl"; then
    echo "preflight-shapes: no plan was made (the lines above say why)" >&2
    exit 2
fi
if [[ -n "$(git status --porcelain)" ]]; then
    echo "preflight-shapes: a program the plan ran to read a lane's value changed the tree:" >&2
    git status --short >&2
    exit 2
fi
planned="$(grep -c . "$work/all.jsonl" || true)"
if [[ "$planned" -eq 0 ]]; then
    echo "preflight-shapes: the lanes make no cargo build; no shape"
    exit 0
fi
# The lanes that make a shape whose key stands failed or flaky, for a caller that runs the others.
write_held() {
    if [[ -n "$held_out" ]]; then
        python3 -I scripts/lib/preflight_shapes.py held --keys "$work/keys.jsonl" >"$held_out" \
            || echo "preflight-shapes: the held lanes could not be read from the store (above)" >&2
    fi
}
select_args=(select --units "$work/all.jsonl" --keys "$work/keys.jsonl" --run-out "$work/units.jsonl")
[[ $inherit -eq 1 ]] || select_args+=(--no-inherit)
select_rc=0
python3 -I scripts/lib/preflight_shapes.py "${select_args[@]}" || select_rc=$?
if [[ $select_rc -gt 1 ]]; then
    echo "preflight-shapes: the shapes' verdicts could not be read (exit $select_rc, above)" >&2
    exit 2
fi
count="$(grep -c . "$work/units.jsonl" || true)"
if [[ "$count" -eq 0 ]]; then
    write_held
    if [[ $select_rc -eq 1 ]]; then
        echo "preflight-shapes: no shape is to compile, and a shape is flaky at its key (above): it" >&2
        echo "                  passed and failed at these inputs; change its inputs" >&2
        exit 1
    fi
    echo "preflight-shapes: every one of the $planned shape(s) has a pass at its key; none compiled"
    exit 0
fi
echo "preflight-shapes: $count of $planned shape(s) in one \`bx --checks preflight\` call"
bx_rc=0
"$bx_bin" --checks preflight --results "$work/results.jsonl" -- cat "$work/units.jsonl" || bx_rc=$?
# bx writes its results once it has run the set; none means it refused the plan or the call before
# any shape ran. Read as "every shape unmeasured" that would let the lanes start with the preflight
# silently off, so a planner's fault would pass for a machine's miss.
if [[ ! -s "$work/results.jsonl" ]]; then
    echo "preflight-shapes: bx --checks ended $bx_rc and ran no shape: it refused the plan or the" >&2
    echo "                  call (its sentence is above). That is a fault of this plan or call, not" >&2
    echo "                  a machine's miss, so it is not read as unmeasured." >&2
    exit 2
fi
echo "preflight-shapes: bx --checks ended $bx_rc; one line a shape, a failure first"
report_rc=0
python3 -I scripts/lib/preflight_shapes.py report --units "$work/units.jsonl" \
    --results "$work/results.jsonl" || report_rc=$?
if [[ -f "$work/results.jsonl" ]]; then
    python3 -I scripts/lib/preflight_shapes.py record --results "$work/results.jsonl" --history "$history" \
        || echo "preflight-shapes: this run's shape times were not recorded in $history" >&2
fi
python3 -I scripts/lib/preflight_shapes.py receipts --units "$work/units.jsonl" --keys "$work/keys.jsonl" \
    --results "$work/results.jsonl" --head "$head" \
    || echo "preflight-shapes: this run's verdicts were not kept (above); the next run compiles them again" >&2
write_held
if [[ $select_rc -eq 1 && $report_rc -eq 0 ]]; then
    echo "preflight-shapes: a shape is flaky at its key (above); its lanes are held" >&2
    report_rc=1
fi
exit "$report_rc"
