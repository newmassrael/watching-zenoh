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
# Held by scripts/lib/push_verdict_gate.py, which runs these functions.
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

# Run a gate's command, keep its status for `_prepush_refuse`, and return it.
_prepush_judged() {
    prepush_status=0
    "$@" || prepush_status=$?
    return "$prepush_status"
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
