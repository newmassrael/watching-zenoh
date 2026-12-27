# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a run's log says of the legs of a lane: the one reader of the
lines a leg ledger prints (scripts/run-ci.sh, `_runci_legs_say` and `_runci_legs_close`), and of the first
line that says why a lane is red (`RedReader`).

A job's conclusion says nothing of a lane that was cut: the legs it had judged are in its log alone.
docs/design/red-lifecycle.md 10a. The arms are in the selftest of scripts/lib/runci_plan.py, which holds
the form read here to the text of the ledger too."""

from __future__ import annotations

import re
import sys
from pathlib import Path
from typing import Iterable

sys.path.insert(0, str(Path(__file__).resolve().parent))
import first_error  # noqa: E402

#: The lines a leg ledger prints (scripts/run-ci.sh): `runci legs <word>: <lane> <leg>` as each leg
#: begins and as it ends (`_runci_legs_say`), and when it closes red each failed leg again and their
#: count (`_runci_legs_close`). They are the one record of a leg: a run cut before the close still
#: says what it judged, and a log kept from its end alone still says what failed.
LEGS_FAILED = "runci legs failed"
LEGS_CLOSED = "runci legs closed"
BEGAN, PASSED, FAILED, DECLINED, SKIPPED = LEG_WORDS = ("began", "passed", "failed", "declined", "skipped")
LEG_SAID = re.compile(rf"runci legs ({'|'.join(LEG_WORDS)}): (\S+) (\S+)\s*$")
#: What a ledger at a width says over what a leg wrote, which it shows once the legs before it have ended.
LEG_WROTE = re.compile(r"  (\S+) leg (\S+) wrote:$")
#: What the run of one build of a table of legs says of where its features stand (`nondefault_legs.py`): the digits its rows are
#: found by, and the table. The unit is named by a digest, and who reads that it is red has no other way from the name to them.
ROWS_SAID = "nondefault-legs: its features are the rows {} of {}"
_ROWS = re.compile(re.escape(ROWS_SAID).replace(r"\{\}", r"(\S+)") + "$")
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


#: A line that says what failed: the markers of a build and of a test harness (`WZ_BUILD_ERROR_MARKERS` of
#: scripts/lib/build-evidence.sh), the last line of a Python traceback, and the word a gate says of a finding.
RED_MARK = re.compile(r"^\s*error(\[E\d+\])?:|: (fatal )?error:|CMake Error|^make(\[\d+\])?: \*\*\*|undefined reference to|panicked at"
                      r"|has overflowed its stack|^fatal runtime error:|^test .* \.\.\. FAILED|FATAL ERROR|^ERROR:|^[\w.]*(Error|Exception)\b|(^|[\s:])FAIL(ED)?([\s:]|$)")
#: What a selftest prints of an arm that passed, which may name the failure it made; and what a run says of itself.
_NO_REASON = re.compile(r"^\s*(ok|PASS)\b|^\[\d{4}-\S+\] INFO|^run-ci: full log|^runci_plan: |^runci legs ")
#: The marks that say which leg or test failed and not why: one is said until what the failure prints after it says more.
_LEG_FAILED = re.compile(r"^nondefault-tests: FAIL -- ")
_TEST_FAILED = re.compile(r"^test .* \.\.\. FAILED")
_PANIC = re.compile(r"panicked at|has overflowed its stack")
#: A panic's own line: who panicked, and the file and the line, which the message follows.
_PANICKED = re.compile(r"thread '(?P<name>.*)'(?: \(\d+\))? panicked at (?P<place>.*\S)\s*$")
_EXITED = re.compile(r"\(exit -?\d+\)$")
#: What the harness prints of a failed test's own output before it, and what cargo says of a test program that ended by itself,
#: whose way of ending it says some lines later.
_TEST_SAID = re.compile(r"^---- (\S.*?) stdout ----$")
_ENDED = re.compile(r"process didn't exit successfully: .*(\(signal: .*\))\s*$")
_COLOUR = re.compile(r"\x1b\[[0-9;]*m")
#: How much of a line is kept of a reason.
REASON_MOST = 240
#: The end of a test's name that still tells it from its neighbours; a shorter one is not said.
NAME_LEAST = 16


class RedReader:
    """The line that says why `lane` is red, read from the lines of its run as they come: of the first leg its ledger
    failed, or of the lane where it has no ledger, the first line of a mark (`RED_MARK`), or the last it printed where
    none has one. A panic is said by its file and line and the line after it, which holds its message; which error of a
    compiler's is the first, and its place, `first_error.FirstError` says.
    A line that only names the test that failed gives way to the first panic after it, and one that only names the leg to any
    mark. What a failed test printed is told from what the others let through by the harness's line over it, and is said with
    the test's name after it, which gives way first where the line has no room for both; a leg said to fail is the first thing
    said of it, whatever was remarked before the legs ran."""

    def __init__(self, lane: str) -> None:
        self.lane = lane
        self.reason = ""
        #: Where the features of the build that was run stand (`ROWS_SAID`), as few words after "red"; "" where nothing said it.
        self.rows = ""
        self._leg = re.compile(rf"^  {re.escape(lane)} FAIL: leg (\S+) (.*)$")
        self._over = re.compile(rf"\] ERROR Layer {re.escape(lane)} (FAIL|returned|misused)")
        self._clear()

    def _clear(self) -> None:
        self._marked = self._last = ""
        #: The test the kept mark is of, or the thread that panicked.
        self._name = ""
        self._more = self._leg_named = False
        self._errors = first_error.FirstError()
        #: Whether the kept mark is the compiler's error.
        self._of_error = False
        #: The first failed test the harness showed the output of: None before it, "" once that said why.
        self._test: str | None = None

    def feed(self, line: str) -> None:
        line = _COLOUR.sub("", line).rstrip()
        if (rows := _ROWS.match(line)) is not None:
            self.rows = f", rows {rows.group(1)} of {rows.group(2)}"
            return
        if self.reason or not line.strip():
            return
        leg = self._leg.match(line)
        if leg is not None:
            why = self._marked or self._last
            self.reason = f"leg {leg.group(1)}: {why}" if why else f"leg {leg.group(1)} {leg.group(2)}, and printed nothing"
        elif self._over.search(line):
            self.reason = self._marked or self._last or line
        elif (m := LEG_SAID.search(line)) is not None:
            if m.group(1) != FAILED:
                self._clear()
        elif (m := LEG_WROTE.search(line)) is not None and m.group(1) == self.lane:
            self._clear()
        elif _NO_REASON.search(line) is None:
            more, self._more = self._more, False
            erred = self._errors.feed(line)
            if more:
                self._marked = f"{self._marked} {line.strip()}"
            elif (shown := _TEST_SAID.match(line)) is not None:
                self._shown(shown.group(1))
            elif erred and self._of_error:
                self._marked = self._errors.said
            elif self._marked.startswith(first_error.NO_CAUSE) and (ended := _ENDED.search(line)) is not None:
                self._marked = f"{self._marked} {ended.group(1)}"
            elif RED_MARK.search(line) and self._says_more(line):
                panic = _PANICKED.search(line)
                self._marked = line.strip() if panic is None else panic["place"]
                if panic is None:
                    self._name = self._test if self._test and self._test not in line else ""
                else:
                    self._name = self._test or panic["name"]
                self._of_error = erred
                if _LEG_FAILED.search(line) is not None:
                    self._leg_named, self._errors = True, first_error.FirstError()
                self._test = "" if self._test else self._test
                self._more = "panicked at" in line or (_LEG_FAILED.search(line) is not None and not _EXITED.search(line))
            self._last = line.strip()

    def _shown(self, test: str) -> None:
        """The harness shows what the failed test `test` printed. A mark before it is what a test that passed let through, but
        for the compiler's error, which is no test's."""
        if self._test is None:
            self._test = test
            if not self._of_error:
                self._marked, self._name = f"test {test} ... FAILED", ""
        else:
            self._test = ""

    def _says_more(self, line: str) -> bool:
        """Whether `line`, a mark, says more of the failure than the one kept."""
        if _LEG_FAILED.search(line):
            return not self._leg_named
        if not self._marked or _LEG_FAILED.search(self._marked):
            return True
        if line.startswith(first_error.NO_CAUSE):
            return False
        return _TEST_FAILED.search(self._marked) is not None and (bool(self._test) or _PANIC.search(line) is not None)

    def said(self, most: int = REASON_MOST) -> str:
        """The reason in one line of at most `most` characters, "" where the run printed none."""
        why = self.reason or self._marked or self._last
        if self._name:
            if len(whole := f"{why} ({self._name})") <= most:
                return whole
            if (room := most - len(why) - len(" ([...])")) >= NAME_LEAST:
                return f"{why} ([...]{self._name[-room:]})"
        return why if len(why) <= most else why[:most - 6] + " [...]"


_OF_LEG = re.compile(r"^leg ([a-z0-9][a-z0-9._-]*):? (.*)$")


class RedLegs:
    """Each leg the ledger of `lane` failed and why (`RedReader`), read from the lines of its run as they come; the lane
    itself where it is red for no leg."""

    def __init__(self, lane: str) -> None:
        self.lane = lane
        self.reds: dict[str, str] = {}
        self._reader = RedReader(lane)

    def feed(self, line: str) -> None:
        self._reader.feed(line)
        if self._reader.reason:
            leg = _OF_LEG.match(self._reader.said())
            if leg is not None:
                self.reds.setdefault(leg.group(1), leg.group(2))
            elif not self.reds:
                self.reds[self.lane] = self._reader.said()
            self._reader = RedReader(self.lane)

    def ended(self, code: int) -> dict[str, str]:
        """The reds of a run that ended `code`: one that failed and named none is red for the last it said."""
        if code != 0 and not self.reds:
            self.reds[self.lane] = self._reader.said() or f"exit {code}, and it printed nothing"
        return self.reds
