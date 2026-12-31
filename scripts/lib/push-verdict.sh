#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- push-verdict.sh: what the pre-push hook's exit status says.
#
#   source scripts/lib/push-verdict.sh
#   if ! _prepush_judged <command> [args...]; then   # the gate's command
#       echo "pre-push: [gate N] ..." >&2
#       _prepush_refuse                              # record it
#   fi
#   _prepush_settle                                  # end the hook when anything was recorded
#
# where a gate's command may run beside the others, started before the first of them is judged:
#
#   _prepush_start <command> [args...]    # `_prepush_judged` of the same words waits for this run
#   _prepush_times                        # at the hook's end: how long it took, and each gate
#
# and, where the queue's integrator pushes again what this hook passed already:
#
#   if _prepush_passed_before <local object> <remote ref> <remote object>; then ...
#
# Held by scripts/lib/push_verdict_gate.py, which runs these functions and the hook.
#
# The landing queue's integrator judges a candidate by that status (bx RFC 0024, 4.5): 0 it passes,
# 1 it breaks a gate, 2 or more it was not judged. The first two decide the candidate, and a
# candidate of several items that breaks a gate is narrowed to the item that does; one that was not
# judged is judged again as it stands, and narrows to nothing. The status was the number of gates
# that refused until 2026-12-11, so two refusals said "not judged" and held the queue for an hour.
#
# Which of the two a failed command is, is its status: 2, this repository's status for an input
# that could not be read, and 126 and up, a command that did not run or that a signal ended, are
# "not judged". Every other is a refusal, a compiler's 101 among them: what a candidate's own
# sources do not build is the candidate's. A hook that has one of each refuses: what one gate read
# is decided whatever another could not read.

prepush_refused=0
prepush_unjudged=0
prepush_status=0
# What `_prepush_start` started: each command's words, its process (empty once judged) and its file.
prepush_count=0
prepush_words=()
prepush_pids=()
prepush_files=()
# "<seconds> <gate>" of each command judged.
prepush_took=()
# The command judged last, and the gates that refused and that could not judge, each by its program.
prepush_judged_last=""
prepush_refused_by=()
prepush_unjudged_by=()

# Start a gate's command beside what follows, for `_prepush_judged` of the same words to read. A gate's
# verdict, its message and its place among the others are its section's, which asks as if nothing had been
# started; only the waiting is shared. Each runs in a process group of its own, so that a hook which ends
# before it asked ends the command and what the command started (`_prepush_end`), and holds none of the
# hook's pipe. One that could not be started is run where it is judged.
_prepush_start() {
    local _prepush_file _prepush_key
    _prepush_file="$(mktemp "${TMPDIR:-/tmp}/wz-pre-push.XXXXXX")" || return 0
    printf -v _prepush_key '%q ' "$@"
    trap _prepush_end EXIT
    set -m
    (
        _prepush_from=$SECONDS
        _prepush_ended=0
        "$@" </dev/null >"$_prepush_file" 2>&1 || _prepush_ended=$?
        echo "$((SECONDS - _prepush_from))" >"$_prepush_file.s"
        exit "$_prepush_ended"
    ) </dev/null >/dev/null 2>&1 &
    prepush_pids[prepush_count]=$!
    set +m
    prepush_words[prepush_count]="$_prepush_key"
    prepush_files[prepush_count]="$_prepush_file"
    prepush_count=$((prepush_count + 1))
}

# End what was started and never judged, and take its files away.
_prepush_end() {
    local n
    for ((n = 0; n < prepush_count; n++)); do
        if [[ -n "${prepush_pids[n]}" ]]; then
            kill -- "-${prepush_pids[n]}" 2>/dev/null || true
            wait "${prepush_pids[n]}" 2>/dev/null || true
            rm -f "${prepush_files[n]}" "${prepush_files[n]}.s"
        fi
    done
}

# The gate's program among the words of its command, left in `prepush_named`.
_prepush_named() {
    local name="$1" word
    for word in "$@"; do
        case "$word" in
            */wz-verify.sh) name="" ;;
            *.py | *.sh) name="${word##*/}"; break ;;
            *) if [[ -z "$name" ]]; then name="$word"; break; fi ;;
        esac
    done
    prepush_named="$name"
}

# Keep how many seconds a gate's command ran, under the gate's program: `_prepush_kept <seconds> <command...>`.
_prepush_kept() {
    local seconds="$1" prepush_named
    shift
    _prepush_named "$@"
    prepush_took+=("$seconds $prepush_named")
}

# Say how long the hook took and each gate that took a second or more, longest first. Where gates were started
# together they overlap, so they add up to more than the hook. Said of a hook that started some, and of no other.
_prepush_times() {
    local seconds name said=""
    if ((prepush_count == 0 || ${#prepush_took[@]} == 0)); then
        return 0
    fi
    while read -r seconds name; do
        if ((seconds > 0)); then
            said+="${said:+, }$name $seconds s"
        fi
    done < <(printf '%s\n' "${prepush_took[@]}" | sort -rn)
    echo "pre-push: the hook took $SECONDS s, its gates side by side${said:+: $said}" >&2
}

# Run a gate's command, or wait for its run where `_prepush_start` started it, keep its status for `_prepush_refuse`, and return it. What it prints goes to
# a file and is said on stderr when it ends: git reads a hook's pipe until every process that holds
# it is gone, so a process the command leaves running must not be handed that pipe, or the push
# waits for it after the hook has ended.
_prepush_judged() {
    local _prepush_said _prepush_key _prepush_n _prepush_from=$SECONDS prepush_named
    prepush_status=0
    _prepush_named "$@"
    prepush_judged_last="$prepush_named"
    printf -v _prepush_key '%q ' "$@"
    for ((_prepush_n = 0; _prepush_n < prepush_count; _prepush_n++)); do
        if [[ -n "${prepush_pids[_prepush_n]}" && "${prepush_words[_prepush_n]}" == "$_prepush_key" ]]; then
            _prepush_said="${prepush_files[_prepush_n]}"
            wait "${prepush_pids[_prepush_n]}" || prepush_status=$?
            prepush_pids[_prepush_n]=""
            cat "$_prepush_said" >&2
            # Its own seconds; none where a signal ended what would have written them.
            if [[ -s "$_prepush_said.s" ]]; then
                _prepush_kept "$(<"$_prepush_said.s")" "$@"
            fi
            rm -f "$_prepush_said" "$_prepush_said.s"
            return "$prepush_status"
        fi
    done
    if ! _prepush_said="$(mktemp "${TMPDIR:-/tmp}/wz-pre-push.XXXXXX")"; then
        echo "pre-push: no file could be made to keep what a gate prints; it did not run: $1" >&2
        prepush_status=2
        return 2
    fi
    "$@" </dev/null >"$_prepush_said" 2>&1 || prepush_status=$?
    cat "$_prepush_said" >&2
    rm -f "$_prepush_said"
    _prepush_kept "$((SECONDS - _prepush_from))" "$@"
    return "$prepush_status"
}

# Whether this hook passed a line of the push before: the queue's push names in
# BX_LAND_PRE_PUSH_VERDICT a file of the lines its hook passed already, in the judgment or in an
# earlier try of the same push (bx RFC 0024, 4.6a). A line is told by what it moves, the last three
# of its four fields: the first is a name the pusher chose. A file of another form, or one that
# cannot be read, says nothing. The variable is the environment's, so a hook asks this of a line only
# after it has admitted the clone as the integrator's (pre-push gate 0p).
_prepush_passed_before() {
    local file="${BX_LAND_PRE_PUSH_VERDICT:-}" form said_ref said_object said_remote said_from said_more
    if [[ -z "$file" || ! -f "$file" || ! -r "$file" ]]; then
        return 1
    fi
    {
        if ! IFS= read -r form || [[ "$form" != "bx-land-pre-push-verdict 1" ]]; then
            return 1
        fi
        while read -r said_ref said_object said_remote said_from said_more; do
            if [[ -n "$said_ref" && -z "$said_more" && "$said_object" == "$1" \
                && "$said_remote" == "$2" && "$said_from" == "$3" ]]; then
                return 0
            fi
        done
    } <"$file"
    return 1
}

# Record that a gate did not pass. Its status is the argument, else the one `_prepush_judged` kept, whose program
# then names it; a gate that says its own status ran none and is named by the line that records it.
_prepush_refuse() {
    local status="${1:-$prepush_status}" by="$prepush_judged_last"
    if (($# > 0)) || [[ -z "$by" ]]; then
        by="the gate at line ${BASH_LINENO[0]}"
    fi
    prepush_status=0
    if ((status == 2 || status >= 126)); then
        prepush_unjudged=$((prepush_unjudged + 1))
        prepush_unjudged_by+=("$by")
    else
        prepush_refused=$((prepush_refused + 1))
        prepush_refused_by+=("$by")
    fi
}

# End the hook where a gate did not pass: 1 where one refused, else 2. The gates are named in the last lines: a
# landing that is returned shows the end of what the hook said, and no more.
_prepush_settle() {
    local by
    if ((prepush_refused == 0 && prepush_unjudged == 0)); then
        return 0
    fi
    _prepush_times
    echo "" >&2
    if ((prepush_refused > 0)); then
        echo "pre-push: ${prepush_refused} gate(s) above refused this push; each printed its own" >&2
        echo "          [gate N] reason before it was recorded." >&2
    fi
    if ((prepush_unjudged > 0)); then
        echo "pre-push: ${prepush_unjudged} gate(s) above could not judge this push; that says" >&2
        echo "          nothing of what it carries." >&2
        printf -v by '%s, ' "${prepush_unjudged_by[@]}"
        echo "pre-push: could not judge: ${by%, }" >&2
    fi
    if ((prepush_refused > 0)); then
        printf -v by '%s, ' "${prepush_refused_by[@]}"
        echo "pre-push: refused by: ${by%, }" >&2
        exit 1
    fi
    exit 2
}
