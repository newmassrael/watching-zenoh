# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a run's log says of the legs of a lane: the one reader of the
lines a leg ledger prints (scripts/run-ci.sh, `_runci_legs_say` and `_runci_legs_close`).

A job's conclusion says nothing of a lane that was cut: the legs it had judged are in its log alone.
docs/design/red-lifecycle.md 10a. The arms are in the selftest of scripts/lib/runci_plan.py, which holds
the form read here to the text of the ledger too."""

from __future__ import annotations

import re
from typing import Iterable

#: The lines a leg ledger prints (scripts/run-ci.sh): `runci legs <word>: <lane> <leg>` as each leg
#: begins and as it ends (`_runci_legs_say`), and when it closes red each failed leg again and their
#: count (`_runci_legs_close`). They are the one record of a leg: a run cut before the close still
#: says what it judged, and a log kept from its end alone still says what failed.
LEGS_FAILED = "runci legs failed"
LEGS_CLOSED = "runci legs closed"
BEGAN, PASSED, FAILED, DECLINED, SKIPPED = LEG_WORDS = ("began", "passed", "failed", "declined", "skipped")
LEG_SAID = re.compile(rf"runci legs ({'|'.join(LEG_WORDS)}): (\S+) (\S+)\s*$")
_LEGS_COUNTED = re.compile(re.escape(LEGS_CLOSED) + r": (\S+) (\d+)\s*$")


def failed_legs(log: str, lane: str) -> list[str] | None:
    """The legs a run's log says the ledger of `lane` failed, in the order printed, read from its
    last close; None when the log does not hold them whole: no count, a count other than the legs
    printed before it, or legs printed after the last count. A line may carry a prefix (a hosted
    log's time stamp)."""
    got: dict[str, None] = {}
    whole: list[str] | None = None
    for line in log.splitlines():
        m = LEG_SAID.search(line)
        if m is not None:
            if m.group(1) == FAILED and m.group(2) == lane:
                got[m.group(3)] = None
            continue
        m = _LEGS_COUNTED.search(line)
        if m is not None and m.group(1) == lane:
            whole = list(got) if int(m.group(2)) == len(got) else None
            got = {}
    return None if got else whole


def legs_said(log: str, lane: str) -> dict[str, str]:
    """The last word (`LEG_WORDS`) a run's log has of each leg of `lane` it names, in the order each
    was first named; a leg said to fail stays failed. `began` alone is a leg the run was cut in."""
    said: dict[str, str] = {}
    for line in log.splitlines():
        m = LEG_SAID.search(line)
        if m is not None and m.group(2) == lane and said.get(m.group(3)) != FAILED:
            said[m.group(3)] = m.group(1)
    return said


def legs_unknown(said: dict[str, str], declared: Iterable[str] = ()) -> list[str]:
    """The legs no verdict is known of: each `said` (`legs_said`) names that began and did not end, and each
    of `declared` it does not name, which the run never reached."""
    return [leg for leg, word in said.items() if word == BEGAN] + [leg for leg in declared if leg not in said]
