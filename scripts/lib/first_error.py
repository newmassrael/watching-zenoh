#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the compiler's first error of a build's output, and the place it names.

A red form is told by one line, its first error. Cargo's own `error: could not compile` and rustc's
`error: aborting due to` say that there was one and not which, so neither is taken where another is
said, nor cargo's word that a test program failed. bx carries only the last lines of a unit in its results, where those two are and the error may not
be: a program that runs cargo for a unit says the error again as it ends (`told`), as
`shape_runner.py` does for a form that is one cargo command.

    python3 scripts/lib/first_error.py --selftest
"""

from __future__ import annotations

import io
import re
import sys
from collections.abc import Iterable
from pathlib import Path
from typing import TextIO

sys.path.insert(0, str(Path(__file__).resolve().parent))
from shape_runner import FIRST_SAID  # noqa: E402 -- how the last line of a failure begins

#: Rustc's `error` or `error[E....]` line.
ERROR = re.compile(r"^error(?:\[E\d+\])?: ")
#: How an error line begins that says there was another.
NO_CAUSE = ("error: could not compile ", "error: aborting due to ", "error: test failed, to rerun ")


class FirstError:
    """The compiler's first error of a build's output and the place it names (`said`), read from its lines as they come; ""
    while it has none. The one reader of it: a red leg's too (`leg_words.RedReader`)."""

    def __init__(self) -> None:
        self.said = ""
        self._at = False

    def feed(self, line: str) -> bool:
        """Whether `line` is an error's, or the place of the one that is said."""
        line = line.rstrip()
        if not line.strip():
            return False
        at, self._at = self._at, False
        if ERROR.match(line) is not None:
            if not self.said or (self.said.startswith(NO_CAUSE) and not line.startswith(NO_CAUSE)):
                self.said, self._at = line, True
            return True
        if at and line.lstrip().startswith("-->"):
            self.said = f"{self.said} {line.strip()}"
            return True
        return False


def first_error(log: str) -> str:
    """`FirstError` of a whole output."""
    read = FirstError()
    for line in log.splitlines():
        read.feed(line)
    return read.said


def heard(lines: Iterable[str], out: TextIO) -> str:
    """The first error of a build's `lines`, each handed on to `out` as it comes."""
    read = FirstError()
    for line in lines:
        out.write(line)
        out.flush()
        read.feed(line)
    return read.said


def told(error: str) -> str:
    """The last line of a unit that failed for `error`."""
    return FIRST_SAID + error


def selftest() -> int:
    summary = "error: could not compile `w` (lib) due to 1 previous error\n"
    cause = "error[E0080]: evaluation panicked: too wide\n  --> w/src/lib.rs:2:9\n"
    want = "error[E0080]: evaluation panicked: too wide --> w/src/lib.rs:2:9"
    cases = {
        "the error is said and not that there was one": (first_error(summary + cause), want),
        "... in the order cargo prints them too": (first_error(f"warning: x\n{cause}{summary}"), want),
        # A compiler that was ended says nothing else.
        "a build that says no other is told by what it says": (first_error(f"warning: x\n{summary}"), summary.strip()),
        # Red if the place of another error is said of the first, or one that is no place of it.
        "a place is the error's it stands under": (first_error("error: one\nnote: x\n  --> a:1\nerror: two\n  --> b:2\n"), "error: one"),
        "a test program that failed is said where nothing else is": (first_error("error: test failed, to rerun pass `--lib`\n" + cause), want),
        "a build without an error has none": (first_error("warning: error: x\nPASS\n"), ""),
    }
    out = io.StringIO()
    cases["what is heard is the first error"] = (heard((cause + summary).splitlines(keepends=True), out), want)
    cases["... and every line is handed on"] = (out.getvalue(), cause + summary)
    cases["the last line of a failure is the one a form's red is read by"] = (told(want).removeprefix(FIRST_SAID), want)
    wrong = {name: got for name, (got, wanted) in cases.items() if got != wanted}
    print(f"first_error selftest: {len(cases) - len(wrong)} of {len(cases)} cases ok" + "".join(f"\n  FAIL {n}: {g!r}" for n, g in wrong.items()))
    return 1 if wrong else 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    if sys.argv[1:] == ["--selftest"]:
        sys.exit(selftest())
    print(__doc__, file=sys.stderr)
    sys.exit(2)
