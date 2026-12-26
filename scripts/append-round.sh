#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R311y782 — append a round to the atomic ledger, with its `--impact` ids
# resolved against the section space FIRST.
#
# ## Why this exists, measured
#
# Six rounds have now cited an impact_ref that names no section: Round 193,
# R311y327, y503 (twice), y579 and R311y782 itself. Every one has the identical
# shape -- an id composed from the atom's SUBJECT rather than copied out of
# `list_sections`, which yields a plausible name for the right topic and no
# existing section. `§5.4-session` is what a person says; the store's id is
# `feature-inventory--...--preset-catalog/5-atomic-feature-catalog/5-4-session`.
#
# Four of those corrections each wrote the lesson down as prose, and it recurred
# anyway. y579a stopped restating it and named the real gap instead: nothing
# checks an impact_ref against the section space AT APPEND TIME. That is the
# whole of the problem, because the window is one call wide --
# `validate-workspace` does catch these, but by then `append-changelog-entry`
# has FROZEN the entry, and a frozen entry cannot be corrected by an edit. The
# cheapest fix (retype the id) is unavailable; what remains is an orphan-ledger
# row plus a whole re-citing round. So the cost of being half a second late is
# roughly a hundred times the cost of being on time.
#
# This closes that window. Every `--impact` id is resolved BEFORE the append,
# and a miss refuses with the near-miss candidates rather than a bare "no".
#
# ## Usage
#
#   scripts/append-round.sh --entry-id "Round N" --decision-file <f> \
#       --changes-file <f> --verification-file <f> --carry-file <f> \
#       --impact <id>[,<id>...]
#
# SEVERAL ROUNDS IN ONE CALL: each `--entry-id` begins the next round's arguments, so
# the arguments above, once a round. Every precondition reads all of them at once, before
# the first append: `scripts/file-round.sh` files a landing's rounds this way, and asked
# once a round, the reads that do not depend on the round were most of its time.
#
# THE REASONS OF THE INVENTORY filed beside the rounds (`scripts/lib/inventory_edits.py`): each
# `--reason-file <f>` is a text an entry of the inventory will hold, judged by the preconditions of a
# round's prose and written by the caller. With reasons and no round's arguments they are all it judges.
#
# NOTHING IS APPENDED WHEN ANYTHING IS REFUSED, and everything refused is said: a check
# that finds something does not keep the next one from being asked, each names the prose
# file and the line (`<file>:<line>: <why>`), and the script ends 1 after the last.
#
# Arguments are passed through to `mnemosyne-cli append-changelog-entry`
# UNCHANGED, but that a prose file named from the tree is given by its whole path; this script adds a
# precondition and takes nothing away. WZ_APPEND_MEMORY names the directory in memory several rounds are
# appended in (/dev/shm). A leading
# `§` on an id is accepted and stripped for the lookup, because that is how the
# CLI itself stores them.
#
# ## --check-only
#
# Asks the preconditions and exits WITHOUT appending. That is what Layer C0i runs, in
# both directions, and the flag exists for that reason: a refusal is the whole
# value here, so it has to be something a lane can fail. R311y783 added it
# because C0's store-reader gate refused this script for the right reason --
# "a gate nothing runs cannot fail" -- and it was correct: R311y782 shipped the
# check with no witness that it discriminates.
#
# The flag is stripped before the pass-through, so it is not handed to the CLI.
#
# R2743 — what `--check-only` grades is WHAT IT WAS GIVEN. With an `--impact`
# alone (Layer C0i's three arms) it resolves the ids and stops; hand it prose
# files as well and it also runs the two prose preconditions over them, which
# makes it a faithful dry run of everything an append would refuse. The prose
# checks used to run above this exit unconditionally, so the ids-only form --
# the only form the lane uses -- was refused for carrying no prose, which is
# the Layer C0i red in run 35463726230.

set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

if ! command -v mnemosyne-cli >/dev/null 2>&1; then
    echo "append-round: FAIL mnemosyne-cli is not on PATH" >&2
    echo "  A gate that cannot read its input must not report green." >&2
    exit 1
fi

# Collect the --impact list. Both spellings are accepted because the CLI
# accepts both; a gate that understood only one would be bypassable by typing
# the other.
impact=""
saw_impact=0
check_only=0
prev=""
passthrough=()
# Where each round's arguments begin in `passthrough`, one `--entry-id` a round.
starts=()
entries=()
# R2729 — the round's own prose files, collected the same way the impact list
# is: off THIS invocation's argv, never a list written down here. They are the
# population of the home-path precondition below.
prose_files=()
# The three files the CLI reads as one bullet per line; the decision file is
# prose and is not among them.
bullet_files=()
reasons=0
for arg in "$@"; do
    if [[ "$prev" == --reason-file ]]; then
        prose_files+=("$arg")
        prev=""
        continue
    fi
    case "$prev" in
        --impact) impact+="${impact:+,}$arg"; saw_impact=$((saw_impact + 1)) ;;
        --entry-id) entries+=("$arg") ;;
        --decision-file) prose_files+=("$arg") ;;
        --changes-file|--verification-file|--carry-file)
            prose_files+=("$arg"); bullet_files+=("$arg") ;;
    esac
    case "$arg" in
        --impact=*) impact+="${impact:+,}${arg#--impact=}"; saw_impact=$((saw_impact + 1)) ;;
        --entry-id) starts+=("${#passthrough[@]}") ;;
        --entry-id=*) starts+=("${#passthrough[@]}"); entries+=("${arg#*=}") ;;
        --decision-file=*) prose_files+=("${arg#*=}") ;;
        --changes-file=*|--verification-file=*|--carry-file=*)
            prose_files+=("${arg#*=}"); bullet_files+=("${arg#*=}") ;;
        --check-only) check_only=1; prev="$arg"; continue ;;
        --reason-file) reasons=$((reasons + 1)); prev="$arg"; continue ;;
    esac
    passthrough+=("$arg")
    prev="$arg"
done

# One round's arguments may come in any order; of several, each begins with its `--entry-id`.
if [[ $reasons -gt 0 && ${#passthrough[@]} -eq 0 ]]; then
    starts=()
elif [[ ${#starts[@]} -le 1 ]]; then
    starts=(0)
elif [[ ${starts[0]} -ne 0 ]]; then
    echo "append-round: FAIL of several rounds, each one's arguments begin with its --entry-id" >&2
    exit 1
fi

# What each part took, said at the end.
# shellcheck source=scripts/lib/ledger-round.sh
source "$repo_root/scripts/lib/ledger-round.sh"

if [[ $saw_impact -lt ${#starts[@]} ]]; then
    echo "append-round: FAIL no --impact given" >&2
    if [[ ${#starts[@]} -gt 1 ]]; then
        echo "  $saw_impact of ${#starts[@]} round(s) name one." >&2
    fi
    echo "  An entry with empty impact_refs is nearly always incomplete" >&2
    echo "  planning (mnemosyne://concepts/workflow). Name the sections the" >&2
    echo "  round actually moved." >&2
    exit 1
fi

# The section space, once. Read rather than queried per id: 200+ ids is one
# process instead of one process each, and the near-miss suggestion below needs
# the whole set anyway.
sections=""
# shellcheck disable=SC2329  # run by `part`
read_sections() { sections="$(mnemosyne-cli query --list-sections)"; }
[[ ${#starts[@]} -eq 0 ]] || part "sections" read_sections
if [[ ${#starts[@]} -gt 0 && -z "$sections" ]]; then
    echo "append-round: FAIL the section space came back EMPTY" >&2
    echo "  Every id would 'miss' and the refusal would be meaningless." >&2
    exit 1
fi

refused=0
# The list is comma-separated (one --impact flag carrying every id), which is
# the shape CLAUDE.md documents.
IFS=',' read -r -a impact_ids <<< "$impact"
declare -A asked=()
for raw in "${impact_ids[@]}"; do
    # Trim surrounding whitespace and the spoken-form section mark.
    id="${raw#"${raw%%[![:space:]]*}"}"
    id="${id%"${id##*[![:space:]]}"}"
    id="${id#§}"
    # Rounds name the same sections; one that names none is said once.
    [[ -z "$id" || -n "${asked["$id"]:-}" ]] && continue
    asked["$id"]=1
    if grep -Fxq -- "$id" <<< "$sections"; then
        continue
    fi
    refused=1
    echo "append-round: FAIL impact ref names no section: '$id'" >&2
    # The observed failure is always a SUFFIX of a real id, so offer those.
    # Searched twice: literally, and with `.` normalised to `-`, because the
    # spoken form of a section number uses dots (`5.4-session`) where the id
    # uses dashes (`5-4-session`). Without that second pass the suggestion
    # misses on the very shape it exists to catch -- measured: the R311y782
    # refusal printed "no candidates" for an id whose target was one
    # punctuation class away.
    cands="$(grep -F -- "$id" <<< "$sections" || true)"
    if [[ -z "$cands" ]]; then
        cands="$(grep -F -- "${id//./-}" <<< "$sections" || true)"
    fi
    if [[ -n "$cands" ]]; then
        echo "  Did you mean one of:" >&2
        # shellcheck disable=SC2001
        sed 's/^/    /' <<< "$cands" >&2
    else
        echo "  No section id contains that text at all." >&2
    fi
done

if [[ $refused -ne 0 ]]; then
    echo "  This is the cheap moment. After append-changelog-entry the entry" >&2
    echo "  is frozen (Round 161 §41) and the fix costs an orphan-ledger row" >&2
    echo "  plus a re-citing round. Copy the id out of \`list_sections\`." >&2
fi

# ─── the two PROSE preconditions ────────────────────────────────────
#
# R2743 moved them below the impact resolution and put them behind THIS
# condition, and the move is the repair rather than a tidy-up.
#
# Both grade `${prose_files[@]}`, and both refuse an EMPTY population on the
# rule they are right to hold: a gate that scanned nothing must not report
# green. But `--check-only` supplies no prose BY CONSTRUCTION -- its contract is
# "resolve the ids and append nothing", so Layer C0i invokes it with an
# `--impact` and nothing else. Run unconditionally above the exit below, a
# precondition on the round's prose therefore asks a mode with no subject to
# produce one, and refuses every correct invocation of it.
#
# So the condition is the SUBJECT, not the mode: run when there is prose to
# grade, and run for a real append whatever it was given -- an append with no
# prose still meets the empty-population refusal, which is what keeps prose
# effectively mandatory for an entry. `--check-only` WITH prose is then a
# faithful dry run of both, which is the only locally gradable witness that
# they are reached at all.
#
# ⛔ WHAT MADE THIS SURVIVE FOUR ROUNDS: hosted `$HOME` is `/home/runner`, which
# `wz_home_path_term_state` classifies as a shared CI home and SKIPS -- so the
# home-path check returned 0 before it could reach its own empty-population
# refusal, and Layer C0i went on reporting green while its POSITIVE arm was
# already dead on any developer's machine (measured: rc=1, "no prose file was
# given"). R2742's citation gate has no CI-home escape, so it removed the mask
# rather than introducing the defect. The lesson is the placement, not either
# gate.
#
# ⚠ AND NEITHER IS WITNESSABLE HOSTED, which is why no C0i arm was added for
# them here: the home-path check skips on the CI home and the citation check
# skips with no pinned checkout, so a negative arm that must see a REFUSAL
# cannot get one on a runner. Registered rather than bolted on.
#
# Nothing has been appended at this point, so both keep the property their own
# comments claim: this is still the cheap moment, the prose is still a file,
# and no frozen entry is being asked to change.
if (( check_only == 0 )) || (( ${#prose_files[@]} > 0 )); then
    # R2729 — a home path that freezes costs a push that can never pass
    # (pre-push gate 0b), which is what wedged R2723-R2728.
    # shellcheck disable=SC1091  # constant path, resolved at run time
    if ! source "$repo_root/scripts/lib/home-path-scan.sh"; then
        echo "append-round: FAIL scripts/lib/home-path-scan.sh missing or unreadable" >&2
        echo "  A gate that cannot read its input must not report green." >&2
        exit 1
    fi
    # The `+` expansion is not style: `set -u` is on, and an EMPTY array must
    # reach the function as zero arguments so it can FAIL on an empty
    # population rather than die here with an unbound-variable error that
    # reads like a bug.
    part "home paths" wz_home_path_files 'append-round' ${prose_files[@]+"${prose_files[@]}"} || refused=1

    # R2742 — the SECOND precondition on the same population. An upstream
    # citation in ledger prose is graded by NOTHING once the entry freezes --
    # the anchor gate's `SKIP_PREFIXES` holds `docs/.atomic/` on purpose,
    # because grading frozen history would demand repairs to entries that must
    # not change. So the ledger is a population carrying upstream claims with
    # no oracle, which is exactly what `store_reason_citation_gate` exists for
    # one field over.
    #
    # MEASURED before wiring, over all 2740 entries: 97 anchored citations, ONE
    # of which does not resolve at the pin (Round 2723's, which gives
    # `get_port_mut` a `pub(crate)` the pin does not). One percent, permanent.
    part "upstream citations" bash "$repo_root/scripts/wz-verify.sh" upstream_citation_anchor_gate --prose \
        ${prose_files[@]+"${prose_files[@]}"} || refused=1

    # Item 221 -- a citation of THIS tree (`crates/x/src/y.rs:N`) in the
    # round's prose must name a line the tree has; a carry that points the
    # next round at a range that is not the code it means sends it to do work
    # that is not there.
    part "tree citations" bash "$repo_root/scripts/wz-verify.sh" tree_citation_gate --prose \
        ${prose_files[@]+"${prose_files[@]}"} || refused=1

    # Item 182 -- the CLI reads each line of a bullet file as one bullet, so a
    # hard-wrapped paragraph freezes as dozens of fragments.
    if (( ${#bullet_files[@]} > 0 )); then
        part "bullet shape" bash "$repo_root/scripts/wz-verify.sh" round_prose_shape --bullets \
            "${bullet_files[@]}" || refused=1
    fi
fi

if [[ $refused -ne 0 ]]; then
    say_took append-round
    echo "append-round: REFUSED -- nothing was appended." >&2
    echo "  Fix each line named above in the prose file and re-run: this is the" >&2
    echo "  last moment it is editable." >&2
    exit 1
fi

if [[ $check_only -eq 1 ]]; then
    say_took append-round
    echo "append-round: OK ${#asked[@]} impact ref(s) resolve; --check-only, nothing appended"
    exit 0
fi

# shellcheck disable=SC2329  # run by `part`
append_all() {
    local i from to
    for ((i = 0; i < ${#starts[@]}; i++)); do
        from=${starts[i]}
        to=${starts[i + 1]:-${#passthrough[@]}}
        (cd "$place" && mnemosyne-cli append-changelog-entry "${passthrough[@]:from:to - from}") || {
            echo "append-round: FAIL the store did not take ${entries[i]:-the round}" >&2
            return 1
        }
    done
}

# Each append reads the whole store and writes it again, so several are made on a copy in memory, whose files
# replace the store's once the last is taken: the same bytes, written to the tree once. An append reads nothing of the tree but these (the inputs of
# `[actions.file-round]` in bx.toml). Where no memory holds the copy they are made in the tree.
place="$repo_root"
store_dir="docs/.atomic"
# shellcheck disable=SC2329  # run by `part`
copy_store() {
    local memory="${WZ_APPEND_MEMORY:-/dev/shm}" need free copy
    need="$(du -sk "$store_dir" | cut -f 1)"
    free="$(df -Pk "$memory" 2>/dev/null | awk 'NR == 2 { print $4 }')"
    [[ -w "$memory" && "${free:-0}" -gt $((need * 4)) ]] || return 0
    copy="$(mktemp -d "$memory/wz-append-round.XXXXXX")" || return 1
    # shellcheck disable=SC2064  # the name as it is now
    trap "rm -rf -- '$copy'" EXIT
    mkdir -p "$copy/$store_dir" && cp -R -- "$store_dir/." "$copy/$store_dir/" && cp -- mnemosyne.toml "$copy/" || return 1
    place="$copy"
}
# shellcheck disable=SC2329  # run by `part`
put_store() {
    local file
    [[ "$place" != "$repo_root" ]] || return 0
    while IFS= read -r -d '' file; do
        ! cmp -s -- "$place/$store_dir/$file" "$store_dir/$file" || continue
        if ! { mkdir -p -- "$(dirname -- "$store_dir/$file")" && cp -- "$place/$store_dir/$file" "$store_dir/$file.wz-append" \
            && mv -- "$store_dir/$file.wz-append" "$store_dir/$file"; }; then
            rm -f -- "$store_dir/$file.wz-append"
            return 1
        fi
    done < <(cd "$place/$store_dir" && find . -type f -print0)
    while IFS= read -r -d '' file; do
        [[ -e "$place/$store_dir/$file" ]] || rm -- "$store_dir/$file" || return 1
    done < <(cd "$store_dir" && find . -type f -print0)
}

# A path is read from the tree, where the caller is.
for ((i = 1; i < ${#passthrough[@]}; i++)); do
    case "${passthrough[i - 1]}" in
        --*-file) [[ "${passthrough[i]}" == /* ]] || passthrough[i]="$repo_root/${passthrough[i]}" ;;
    esac
    case "${passthrough[i]}" in
        --*-file=/*) ;;
        --*-file=*) passthrough[i]="${passthrough[i]%%=*}=$repo_root/${passthrough[i]#*=}" ;;
    esac
done
rc=0
[[ ${#starts[@]} -le 1 ]] || part "store copied" copy_store
part "${#starts[@]} append(s)" append_all || rc=$?
[[ $rc -ne 0 || ${#starts[@]} -le 1 ]] || part "store put back" put_store || rc=$?
say_took append-round
exit "$rc"
