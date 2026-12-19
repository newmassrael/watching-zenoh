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

# Run a gate's command, keep its status for `_prepush_refuse`, and return it. What it prints goes to
# a file and is said on stderr when it ends: git reads a hook's pipe until every process that holds
# it is gone, so a process the command leaves running must not be handed that pipe, or the push
# waits for it after the hook has ended.
_prepush_judged() {
    local _prepush_said
    prepush_status=0
    if ! _prepush_said="$(mktemp "${TMPDIR:-/tmp}/wz-pre-push.XXXXXX")"; then
        echo "pre-push: no file could be made to keep what a gate prints; it did not run: $1" >&2
        prepush_status=2
        return 2
    fi
    "$@" </dev/null >"$_prepush_said" 2>&1 || prepush_status=$?
    cat "$_prepush_said" >&2
    rm -f "$_prepush_said"
    return "$prepush_status"
}

# Whether this clone is the landing queue's integrator's, main's one writer (pre-push gate 0p).
_prepush_integrator() {
    [[ "$(git config --type=bool --get wz.land-integrator 2>/dev/null || true)" == "true" ]]
}

# Whether this hook passed a line of the push before: the queue's push names in
# BX_LAND_PRE_PUSH_VERDICT a file of the lines its hook passed already, in the judgment or in an
# earlier try of the same push (bx RFC 0024, 4.6a). A line is told by what it moves, the last three
# of its four fields: the first is a name the pusher chose. Only the integrator's clone is believed,
# and a file of another form, or one that cannot be read, says nothing.
_prepush_passed_before() {
    local file="${BX_LAND_PRE_PUSH_VERDICT:-}" form said_ref said_object said_remote said_from said_more
    if [[ -z "$file" || ! -f "$file" || ! -r "$file" ]] || ! _prepush_integrator; then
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

# Record that a gate did not pass. Its status is the argument, else the one `_prepush_judged` kept.
_prepush_refuse() {
    local status="${1:-$prepush_status}"
    prepush_status=0
    if ((status == 2 || status >= 126)); then
        prepush_unjudged=$((prepush_unjudged + 1))
    else
        prepush_refused=$((prepush_refused + 1))
    fi
}

# End the hook where a gate did not pass: 1 where one refused, else 2.
_prepush_settle() {
    if ((prepush_refused == 0 && prepush_unjudged == 0)); then
        return 0
    fi
    echo "" >&2
    if ((prepush_refused > 0)); then
        echo "pre-push: ${prepush_refused} gate(s) above refused this push; each printed its own" >&2
        echo "          [gate N] reason before it was recorded." >&2
    fi
    if ((prepush_unjudged > 0)); then
        echo "pre-push: ${prepush_unjudged} gate(s) above could not judge this push; that says" >&2
        echo "          nothing of what it carries." >&2
    fi
    if ((prepush_refused > 0)); then
        exit 1
    fi
    exit 2
}
