#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- the compiler's first error of a build's output, and the place it names.

A red form is told by one line, its first error. Cargo's own `error: could not compile` and rustc's
`error: aborting due to` say that there was one and not which, so neither is taken where another is
said, nor cargo's word that a test program failed. What a gate that ended red says fails, `why_shown` picks out. bx carries only the last lines of a unit in its results, where those two are and the error may not
be: a program that runs cargo for a unit says the error again as it ends (`told`), as
`shape_runner.py` does for a form that is one cargo command. Where a report keeps more than one, `first_errors` gives them.

The C11 lane (scripts/c11-lane.sh) reads two other programs' errors, which it compares with words a file declares: a C
compiler's (`c_error`) and the code generator's (`generator_error`). Each is given without the path and position, which move with
the tree's layout and say nothing of the fault.

    python3 scripts/lib/first_error.py --c <log>           the file's name, a tab and the words; nothing for no error
    python3 scripts/lib/first_error.py --generator <log>   the words; nothing for no error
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


def first_errors(log: str, limit: int) -> list[str]:
    """The first `limit` errors of a whole output, each once, as `FirstError` says one; the lines that say there was another are
    among them only where there is no other."""
    reads = [FirstError()]
    for line in log.splitlines():
        if reads[-1].said and ERROR.match(line) is not None:
            reads.append(FirstError())
        reads[-1].feed(line)
    said = [read.said for read in reads if read.said]
    return list(dict.fromkeys([e for e in said if not e.startswith(NO_CAUSE)] or said))[:limit]


#: A C compiler's error in a source or a header, fatal or not: the file's name and the words.
C_ERROR = re.compile(r"^(?:.*/)?([^/:]*\.[ch]):\d+:\d+: (?:fatal )?error: (.*)$")
#: The code generator's: a file, its position where it has one, and the words, which name the kind of error.
GENERATOR_ERROR = re.compile(r"^[^ :]*(?::\d+)*: (.*[Ee]rror: .*)$")


#: A line in which a gate says what fails, and one that says a case passed, whatever the case is named.
SAYS_FAIL = re.compile(r"\b(?:FAIL|FAILED|ERROR)\b")
SAYS_PASS = re.compile(r"\s*\[?(?:selftest )?(?:ok|pass)\b|.*: ok$", re.IGNORECASE)


def why_shown(words: str, most: int) -> list[str]:
    """At most `most` lines of what a gate that ended red printed: all of them where they are no more, else first
    each line that says what fails with the indented lines under it, each given an even share, and then the last
    of the others. A gate says other things after its finding, and its last lines alone do not say why it is red."""
    lines = [line.rstrip() for line in words.splitlines() if line.strip()]
    if len(lines) <= most:
        return lines
    heads = [n for n, line in enumerate(lines) if SAYS_FAIL.search(line) and not SAYS_PASS.match(line)][:most]
    picked: list[int] = []
    for head in heads:
        under = head + 1
        while under < len(lines) and under not in heads and lines[under][:1].isspace() \
                and under - head < most // len(heads):
            under += 1
        picked += range(head, under)
    others = [n for n in range(len(lines)) if n not in picked]
    return [lines[n] for n in picked + others[len(others) - (most - len(picked)):]]


def _first(form: re.Pattern[str], log: str) -> str:
    return next(("\t".join(m.groups()) for m in map(form.match, log.splitlines()) if m), "")


def c_error(log: str) -> str:
    """The first error of a C compiler's output: the name of the file it is in, a tab and its words; "" for none."""
    return _first(C_ERROR, log)


def generator_error(log: str) -> str:
    """The words of the code generator's first error; "" for none."""
    return _first(GENERATOR_ERROR, log)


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
    second = "error[E0308]: mismatched types\n  --> w/src/b.rs:3:1\n"
    at = ":3:4: "
    cases |= {
        "each error is said once, with its place, and not that there were some": (first_errors(cause + second + cause + summary, 3), [want, "error[E0308]: mismatched types --> w/src/b.rs:3:1"]),
        "... as many as are asked for": (first_errors(cause + second, 1), [want]),
        "... and what is said where nothing else is": (first_errors(summary, 3), [summary.strip()]),
        "... and none of a build without one": (first_errors("warning: x\n", 3), []),
        "a C compiler's error is its file's name and its words": (c_error(f"a/b.h{at}warning: x\n/t/a/b.h{at}error: no: y\nc.c{at}error: z\n"), "b.h\tno: y"),
        "... and one that ends the compile is one": (c_error(f"In file included\na.c{at}fatal error: q.h: No such file\n"), "a.c\tq.h: No such file"),
        "... and a line that is no error's place is none": (c_error("cc1: error: x\nld: error: y\n"), ""),
        "the generator's error is its words": (generator_error(f"note: x\nd/a.scxml{at}Type error: no\nb.scxml: parse Error: q\n"), "Type error: no"),
        "... with no position too, and none where there is none": ((generator_error("b.scxml: parse error: q\n"), generator_error("said: x\n")), ("parse error: q", "")),
    }
    after = [f"counted anew {n}" for n in range(30)]
    finding = ["held-counts: FAIL -- two holders", "  - a: 3, main has 2", "  - b: new"]
    many = [line for n in range(3) for line in (f"gate {n}: FAIL", *(f"  - {n}.{m}" for m in range(9)))]
    cases |= {
        # Red while a gate's finding is lost behind what it says after it.
        "a gate is told first by the lines that say what fails, and then by its last": (
            why_shown("\n".join(["reads 4 files", *finding, *after]), 5), [*finding, *after[-2:]]),
        "... and each of several findings has a share": (
            why_shown("\n".join(many + after), 6), [line for n in range(3) for line in (f"gate {n}: FAIL", f"  - {n}.0")]),
        "... and a case that passes names none, and what is short is shown as it was said": (
            (why_shown("\n".join(["  [ok] a FAIL is told", "a FAIL is told: ok", *after]), 2), why_shown("a\nb: FAIL\n", 2)),
            (after[-2:], ["a", "b: FAIL"])),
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
    if len(sys.argv) == 3 and sys.argv[1] in ("--c", "--generator"):
        said = (c_error if sys.argv[1] == "--c" else generator_error)(Path(sys.argv[2]).read_text(encoding="utf-8", errors="replace"))
        if said:
            print(said)
        sys.exit(0)
    print(__doc__, file=sys.stderr)
    sys.exit(2)
