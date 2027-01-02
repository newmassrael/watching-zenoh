#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- what a commit puts into the tree that Layer C0 refuses after
# the landing: the question `.githooks/pre-commit` Check 15 asks, held here so its selftest
# drives it.
#
# The gates of tools/wz-verify that answer it are each narrowed to what the commit moves
# (`wz-verify change`): a Python selftest that reaches the host with no row
# (python_selftest_layer_gate), a table of rows kept where its layer owns no fact
# (fact_owner_gate), a new gate no lane runs (round_fed_gate_reach), a written-down
# cargo command whose package or feature this workspace has not (prose_feature_gate), a
# call in a shell script of a function nothing sourced with it defines
# (shell_call_defined_gate), a count of upstream citations off its budget
# (upstream_citation_anchor_gate), a module declared twice in one file (duplicate_module_lint), a
# read of the checkout a program does not declare (runtime_read_gate), a build script with a way
# that tells cargo nothing (build_script_rerun_gate), a removal nothing counts
# (discard_site_lint), a comment that says its own work is undone (self_report_lint), a table that
# reads a limit from the build (limit_read_gate), a document revision the C consumer does not pin
# (doc_revision_consumer_pin), a cache restored that nothing saves or a workflow step without
# its interpreter (workflow_cache_save_gate), a test module that newly reaches the host outside
# the system layer (deterministic_test_layer_gate, pre-push gate 1g) and a test that newly waits
# on the host (host_test_rule_gate, gate 1n). On one day (2026-12-13) five landings broke the
# first; nothing asked it before the landing.
#
# Sourced, not run, but for `--selftest`. The shebang is for shellcheck.

_wz_change_lib="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# The commits the commit being made in this repository stands on, one a line: HEAD and what it
# merges, or, where HEAD is a merge, the parents of that merge, so what a merge combined is asked
# of the commit after it, the first one that can repair it. Nothing before the first commit.
_wz_change_parents() {
    local merging
    merging="$(git rev-parse --git-path MERGE_HEAD)" || return 1
    if ! git rev-parse -q --verify HEAD >/dev/null; then
        return 0
    elif [[ -f "$merging" ]]; then
        git rev-parse HEAD || return 1
        cat -- "$merging"
    elif git rev-parse -q --verify 'HEAD^2' >/dev/null; then
        git rev-parse 'HEAD^@'
    else
        git rev-parse HEAD
    fi
}

# wz_change_gates <tree> <who>: 0 when no gate finds in the tree object <tree>, the index's, what
# no parent of the commit being made has; 1 when one does, named on stderr after <who>. Passes,
# saying so, where this checkout has no binary of the gates kept (scripts/wz-verify.sh --kept).
wz_change_gates() {
    local listed top rc=0
    local -a parents=()
    if ! listed="$(_wz_change_parents)" || ! top="$(git rev-parse --show-toplevel)"; then
        echo "$2: git could not name the commits this one stands on." >&2
        return 1
    fi
    if [[ -z "$listed" ]]; then
        return 0
    fi
    mapfile -t parents <<<"$listed"
    bash "$_wz_change_lib/../wz-verify.sh" --kept --root "$top" change "$1" "${parents[@]}" || rc=$?
    if ((rc)); then
        echo "$2: this commit puts into the tree what Layer C0 refuses after the landing (above)." >&2
        return 1
    fi
}

wz_change_gates_selftest() {
    local tmp rc=0
    # A hook's environment names the repository it runs in; the fixture is another.
    unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_PREFIX
    if ! bash "$_wz_change_lib/../wz-verify.sh" --build; then
        echo "change-gates selftest: FAIL -- the gates do not build; nothing was graded" >&2
        return 1
    fi
    tmp="$(mktemp -d)" || return 1
    (cd "$tmp" && _wz_change_selftest_arms) || rc=1
    rm -rf -- "$tmp"
    return "$rc"
}

_wz_change_selftest_arms() {
    local pass=0 fail=0 out rc host
    _wz_change_expect() {
        if [[ "$2" == *"$3"* ]]; then
            echo "  ok    $1"
            pass=$((pass + 1))
        else
            echo "  FAIL  $1"
            printf '        want: %q\n        got:  %q\n' "$3" "$2"
            fail=$((fail + 1))
        fi
    }
    # What the hook does for what is staged here: its exit code and all it says.
    _wz_change_asked() {
        git add -A || return 1
        cat >drive.tmp <<'DRIVE'
set -euo pipefail
source "$1"
tree="$(git write-tree)"
wz_change_gates "$tree" 'selftest'
DRIVE
        rc=0
        out="$(bash drive.tmp "$_wz_change_lib/change-gates.sh" 2>&1)" || rc=$?
        out="$rc|$out"
    }
    _wz_change_commit() {
        git add -A && git -c user.name=selftest -c user.email=selftest@invalid \
            -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -q -m fixture
    }
    git init -q -b main . || return 1
    printf '*.tmp\nstore/\n' >.gitignore
    mkdir -p scripts/lib docs/deterministic-tests deploy crates/wz-capi-demo/src || return 1
    host=$'import subprocess\n\n\ndef selftest():\n    return subprocess.run(["true"])\n'
    printf '%s' "$host" >scripts/lib/old.py
    printf 'SUBJECT = "docs/design.md"\n' >scripts/lib/base_gate.py
    printf 'python3 scripts/lib/base_gate.py --check\n' >scripts/run-ci.sh
    printf 'path\tkind\tsources\treason\nscripts/lib/old.py\tsystem\tprocess\tits subject\n' \
        >docs/deterministic-tests/python-system-layer.tsv
    # The register quotes a design the gate declares it reads, as a tree's must: quoted from
    # another, a change that asks the gate and breaks nothing is refused for the read.
    printf 'The doors keep the places.\n' >docs/design.md
    cp docs/design.md docs/c-abi-architecture.md
    cat >deploy/fact_owners.json <<'REGISTER'
{"layers": [{"crate": "wz-capi-demo", "layer": "L4",
             "basis": {"at": "docs/c-abi-architecture.md:1", "quote": "The doors"}}],
 "outside": [], "primitives": [],
 "facts": [{"id": "places", "what": "the places", "owner": "L4", "modules": ["wz-capi-demo::places"],
            "basis": {"at": "docs/c-abi-architecture.md:1", "quote": "the places"}}],
 "repay": [], "paid": [], "entities": [], "duplicates": [], "carried": []}
REGISTER
    printf '[workspace]\nmembers = ["crates/wz-capi-demo"]\n' >Cargo.toml
    printf '[package]\nname = "wz-capi-demo"\n' >crates/wz-capi-demo/Cargo.toml
    printf 'mod places;\npub struct Door {\n    open: bool,\n}\n' >crates/wz-capi-demo/src/lib.rs
    printf 'pub struct Places {\n    rows: Vec<Place>,\n}\n' >crates/wz-capi-demo/src/places.rs

    _wz_change_asked
    _wz_change_expect "the first commit stands on none and is asked nothing" "[$out]" "[0|]"
    _wz_change_commit || return 1

    printf '%s' "$host" >scripts/lib/new.py
    _wz_change_asked
    _wz_change_expect "RED: a selftest that reaches the host with no row refuses the commit" "$out" "1|"
    _wz_change_expect "its gate and its script are named" "$out" \
        "  - \`scripts/lib/new.py\` reaches process and has no row"
    rm scripts/lib/new.py

    printf 'mod places;\npub struct Door {\n    waiting: Vec<Call>,\n}\n' >crates/wz-capi-demo/src/lib.rs
    _wz_change_asked
    _wz_change_expect "RED: rows kept where the layer owns no fact refuse the commit" "$out" "1|"
    _wz_change_expect "its holder is named" "$out" "Door.waiting keeps rows (Vec)"
    git checkout -q HEAD -- crates || return 1

    # Assembled, since the gate reads this file too.
    printf 'Run car%s -p wz-capi-demo --features gone here.\n' 'go test' >docs/run.md
    _wz_change_asked
    _wz_change_expect "RED: a command that names no feature of its package refuses the commit" "$out" "1|"
    _wz_change_expect "its place is named" "$out" "  - docs/run.md:1: "
    rm docs/run.md

    # A module with no `__main__` block is no program, and no lane is asked to run it.
    printf 'SUBJECT = "docs/design.md"\n\nif __name__ == "__main__":\n    pass\n' >scripts/lib/new_gate.py
    _wz_change_asked
    _wz_change_expect "RED: a new gate no lane runs refuses the commit" "$out" "1|"
    _wz_change_expect "its module is named" "$out" "  - \`new_gate.py\` is fed by what a round changes"
    printf 'python3 scripts/lib/new_gate.py --check\n' >>scripts/run-ci.sh
    _wz_change_asked
    _wz_change_expect "CONTROL: the same gate in a lane passes" "$out" "0|"
    printf 'lib_holds() { :; }\n' >scripts/lib/holds.sh
    printf 'source scripts/lib/holds.sh\nlib_holds\n' >scripts/use.sh
    _wz_change_commit || return 1
    # The file that loses the definition moves, and the one that calls it does not.
    printf 'true\n' >scripts/lib/holds.sh
    _wz_change_asked
    _wz_change_expect "RED: a function deleted with a call of it left refuses the commit" "$out" "1|"
    _wz_change_expect "the call and its function are named" "$out" \
        "  - \`scripts/use.sh\`:2: calls the function \`lib_holds\`"
    git checkout -q HEAD -- scripts || return 1

    mkdir -p crates/wz-capi-demo/tests || return 1
    printf '#[test]\nfn t() {}\n' >crates/wz-capi-demo/tests/near.rs
    _wz_change_asked
    _wz_change_expect "CONTROL: a test that waits on nothing passes" "$out" "0|"
    _wz_change_commit || return 1
    # Assembled, since the gates read this file too.
    printf '#[test]\nfn t() {\n    std::thread::sle%s(D);\n}\n' ep >crates/wz-capi-demo/tests/near.rs
    _wz_change_asked
    _wz_change_expect "RED: a test that newly waits on the host refuses the commit" "$out" "1|"
    _wz_change_expect "its crate and rule are named" "$out" "crates/wz-capi-demo has 1 site(s) of sleep"
    git checkout -q HEAD -- crates || return 1
    printf '#[test]\nfn t() {\n    std::process::Command%s("true").status().unwrap();\n}\n' '::new' \
        >crates/wz-capi-demo/tests/near.rs
    _wz_change_asked
    _wz_change_expect "RED: a test that newly reaches the host refuses the commit" "$out" "1|"
    _wz_change_expect "its module is named" "$out" "crates/wz-capi-demo/tests/near.rs\` reaches"
    git checkout -q HEAD -- crates || return 1

    git checkout -q -b side || return 1
    printf '%s' "$host" >scripts/lib/red.py
    _wz_change_commit || return 1
    git checkout -q main || return 1
    printf 'unrelated\n' >docs/other.md
    _wz_change_commit || return 1
    git -c user.name=selftest -c user.email=selftest@invalid merge -q --no-ff --no-commit side || return 1
    _wz_change_asked
    _wz_change_expect "a merge does not answer for what one side already had" "$out" "0|"
    _wz_change_commit || return 1
    printf '%s' "$host" >scripts/lib/after.py
    _wz_change_asked
    _wz_change_expect "the commit after a merge answers for its own" "$out" \
        "  - \`scripts/lib/after.py\` reaches process"

    mkdir store
    out="$(WZ_VERIFY_STORE="$PWD/store" bash drive.tmp "$_wz_change_lib/change-gates.sh" 2>&1)" && rc=0 || rc=$?
    _wz_change_expect "with no binary kept the commit passes and is told so" "$rc|$out" "0|wz-verify.sh: no binary"
    _wz_change_expect "and nothing is built for it" "[$(find store -type f)]" "[]"

    # The hook asks through this function, of the tree of its index.
    out="$(cat -- "$_wz_change_lib/../../.githooks/pre-commit")"
    _wz_change_expect "the commit hook asks this" "$out" "wz_change_gates \"\$change_tree\" 'pre-commit'"

    echo "change-gates selftest: ${pass}/$((pass + fail)) arm(s) pass"
    ((fail == 0))
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
    if [[ "${1:-}" == --selftest ]]; then
        wz_change_gates_selftest
        exit $?
    fi
    echo "usage: bash scripts/lib/change-gates.sh --selftest (the file is sourced otherwise)" >&2
    exit 2
fi
