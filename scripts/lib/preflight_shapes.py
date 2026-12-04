#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4954 (no register item) -- the cargo build shapes of the lanes, compiled first and alone.

## The defect, measured

`bash scripts/verify-once.sh` judges an integration branch by running the lanes of
`scripts/run-ci.sh` it moved in one `bx --checks ci` call, about two hours for the whole set. On the
batch of 2026-12-04 about thirty lanes were red, and nearly all of them for a compile or a clippy
error in a feature shape no default build compiles: a type a codec change moved, an import missing
or unused under one `cfg`, a lint. Each was there to see in the first minutes of its lane's own
build; the run gave it after two hours, beside the lanes that had a real finding.

## What this is

The same lanes, read for the cargo builds they make and nothing else. Every cargo call a lane runs
is read off its text, the way `runci_plan.py` reads the dispatch table and `lane_digest.py` reads
what a lane runs, and becomes a SHAPE: the compile-only command that builds what the call builds,
`cargo clippy` with the call's own lint arguments where the lane clippies, else `cargo check`, in
the call's directory, with its packages, features, target, profile, `--config` files and the
environment the compile reads. Calls that build the same thing are one shape, and a check whose
build a clippy of the same configuration makes is left to the clippy. The shapes are the units of
`[checks.preflight]` in `bx.toml`, one unit a shape, in the order that keeps a configuration next
to the ones it shares a build with, and `scripts/preflight-shapes.sh` runs them as one
`bx --checks preflight` call before the lanes, so a red it finds costs minutes and not the run.

A shape passes when its command compiles; that says nothing of what the lane then runs. The lanes
stay the verdict: this is the part of them that can fail first, run first.

## How a call is read

A lane is its function in the dispatch script and every function it calls. The text is read as bash
tokenizes it (quotes, `$(...)`, `${...}`, heredocs, comments, a function defined inside another) and
evaluated in the order it is written, with the values the text itself gives:

  * a variable bound to literal words (`x=a`, `local -a xs=(a b)`, `xs+=(c)`) holds them, and a `for`
    over literal words gives one call per word; `read`, `mapfile` and every other binding make
    the variable unknown;
  * a call of a function the dispatch script defines is followed into its body when that body
    builds; a function that runs its arguments (`"$@"`, as `_runci_guarded_test` does inside its
    `cd crates`) is read for the directory it runs them in; `$(f ...)` of a function that echoes
    is the words it echoes;
  * `cd` moves the directory of the calls after it, and a subshell's `cd` ends with the subshell;
  * the repository root's variables are the root, `rust_host_triple` is the machine's host (the
    unit resolves it where it runs, `{host}`), and `wz_test_args` (`scripts/lib/test_target.sh`)
    is the target its file is in, read from the tree by the rule that file states.

A branch is read as if both arms ran, which is what a gate that runs either arm on some machine
asks of the compiler.

A value the text does not give stops a call only where it decides the build: a package, a feature,
the target, the profile, a `--config`, the directory, a lint argument, or a variable of the
environment the compile reads (`RUSTFLAGS`, `CARGO_*`, a name an `env!` or `option_env!` of the tree
names, or one a build script names). A test filter, a target directory, a label and a variable only
the test reads may be anything.

## What is not derived is said

A call the reader cannot read, a flag it does not know, and a script a lane runs that runs cargo
itself (`lane_digest.analyse` names every script a lane runs) are UNDERIVED, each with its lane and
its reason. A lane is DERIVED (every build it makes is a shape), PARTIAL, UNDERIVED, or NO-BUILD (it
makes none). `plan` prints every shape and every UNDERIVED line; `check` fails while one is left. A
lane whose builds a planner of its own decides is read through that planner (`PROVIDERS`): the LEGS
rows of `nondefault-tests-gate.sh`, and the configurations `allfeat_clippy_plan.py` gives Layer C1bf.

    preflight_shapes.py plan                the shapes, each lane's reading, the UNDERIVED lines
    preflight_shapes.py units               the plan of [checks.preflight] (JSON Lines, bx reads it)
    preflight_shapes.py check               the plan; exit 1 while a lane is PARTIAL or UNDERIVED
    preflight_shapes.py run-shape --cwd D [--env K=V]... -- cargo ...
                                            one unit: build one shape, print PASS, or FAIL with its
                                            first error lines; exit 0, 1, or 3 when the machine has
                                            no standard library for the shape's target
    preflight_shapes.py report --units U --results R
                                            one line a shape from bx's results, a failure first
    preflight_shapes.py --selftest

Exit: 0 done; 1 a shape failed, or (check) a lane is not derived; 2 usage, or no plan could be made;
3 (run-shape) the machine cannot build the shape's target, (report) no shape failed and one was not
measured.
"""

from __future__ import annotations

import argparse
import fnmatch
import itertools
import json
import os
import posixpath
import re
import shlex
import subprocess
import sys
import time
import zlib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Iterable, Protocol

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import runci_plan  # noqa: E402  (a sibling: the dispatch table, read one way)

RUNCI = "scripts/run-ci.sh"
#: The file whose ERE names the lines of a build log that carry an error: one statement of it.
BUILD_EVIDENCE = "scripts/lib/build-evidence.sh"
#: The file that states how `wz_test_args` finds a test file's target.
TEST_TARGET = "scripts/lib/test_target.sh"
#: The names a lane's text gives the repository root: they hold the root whatever the text binds.
ROOT_NAMES = frozenset({"repo_root", "REPO_ROOT", "ROOT", "REPO", "root", "repo", "_wz_tt_root"})
#: What stands for the root in a value, and for the machine's host triple until a unit runs.
ROOT = "@ROOT@"
HOST = "{host}"
#: Functions of the dispatch script whose output is a fact of the machine a unit runs on, not of
#: the text. A plan is refused while the script no longer defines one of them.
MACHINE_FUNCTIONS = {"rust_host_triple": HOST}
#: The cargo subcommands that compile the tree's code, and those that read it and build nothing.
BUILDS = frozenset({"build", "check", "clippy", "test", "bench", "run", "doc", "rustc"})
READS = frozenset({
    "metadata", "tree", "fmt", "update", "locate-project", "pkgid", "verify-project",
    "read-manifest", "version", "-V", "--version", "-vV", "--list", "vendor", "fetch",
    "generate-lockfile", "clean", "install", "uninstall", "help", "search",
})
#: The words a command may stand behind without changing what it builds.
PREFIX_PROGRAMS = frozenset({"command", "exec", "time", "nohup", "setsid"})
#: The variables of the environment that decide a compile whatever the tree reads, and those of
#: cargo that do not (where its output goes, how it prints, how many jobs).
COMPILE_ENV = frozenset({"RUSTFLAGS", "RUSTDOCFLAGS", "RUSTC_BOOTSTRAP", "CARGO_ENCODED_RUSTFLAGS"})
CARGO_ENV_NOT_COMPILE = re.compile(
    r"^CARGO_(TARGET_DIR|TERM_\w+|INCREMENTAL|BUILD_JOBS|LOG|HOME|HTTP_\w+|NET_\w+|REGISTRIES_\w+)$")
#: At most this many calls one command line gives (the product of its `for` words).
MAX_EXPANSIONS = 512
#: How deep a function call is followed.
MAX_DEPTH = 8
#: The exit status of a unit whose machine has no standard library for its target: bx reads it as
#: `unmeasured_status`, no verdict, and tries the unit on another machine.
NO_TARGET = 3
#: The exit of `report` when no shape failed and one was not measured (2 is a usage error's).
UNMEASURED_EXIT = 3
#: What a failed shape prints: its first error lines, then its tail.
FIRST_LINES = 16
TAIL_LINES = 30
#: The prefix of every line a unit prints, so a reader of bx's output finds them.
SAY = "preflight:"


class Tree(Protocol):
    """What the reader asks of a tree: its tracked paths and a file's text (git_tree's trees)."""

    entries: dict

    def text(self, path: str) -> str | None: ...


class DictTree:
    """A tree of literal files: the selftest's, or a caller's that holds the texts."""

    def __init__(self, files: dict[str, str]) -> None:
        self.files = dict(files)
        self.entries = {p: None for p in files}

    def text(self, path: str) -> str | None:
        return self.files.get(path)


# -- the shell, as bash tokenizes it ---------------------------------------------------------------


class ShellSyntax(ValueError):
    """A text this reader cannot split into commands."""


@dataclass
class Cmd:
    """One simple command: its words as written (quotes kept), whether it writes to stderr, and the
    line it starts on."""

    words: list[str]
    line: int
    to_stderr: bool = False


@dataclass
class Func:
    """A function defined in a text: its name, its body read, and the body's text."""

    name: str
    body: list
    text: str


#: A read text is a list of `Cmd`, `Func` and the subshell markers "(" and ")".
_NAME = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
_ASSIGN = re.compile(r"^([A-Za-z_][A-Za-z0-9_]*)(\[[^\]]*\])?(\+?)=")
_ARRAY_HEAD = re.compile(r"[A-Za-z_][A-Za-z0-9_]*(\[[^\]]*\])?\+?=")
_OPS = (";;&", "&&", "||", ";;", ";&", "|&", ";", "&", "|")
_FUNC_PARENS = re.compile(r"\(\s*\)\s*")
_HEREDOC = re.compile(r"<<(-?)[ \t]*(['\"]?)([A-Za-z0-9_.-]+)\2")
_REDIRECT = re.compile(r"(?:&>>?|[0-9]*>>?|[0-9]*<>?)(&(?:[0-9]+-?|-))?")


class _Lexer:
    def __init__(self, text: str) -> None:
        self.s = text
        self.n = len(text)
        self.heredocs: list[tuple[str, bool]] = []

    def fail(self, i: int, what: str) -> ShellSyntax:
        return ShellSyntax(f"line {self.line(i)}: {what}")

    def line(self, i: int) -> int:
        return self.s.count("\n", 0, i) + 1

    def squote(self, i: int) -> int:
        j = self.s.find("'", i + 1)
        if j < 0:
            raise self.fail(i, "a single quote is not closed")
        return j + 1

    def ansi(self, i: int) -> int:
        """The end of `$'...'` at `i`, where a backslash escapes the quote."""
        j = i + 2
        while j < self.n:
            if self.s[j] == "\\":
                j += 2
            elif self.s[j] == "'":
                return j + 1
            else:
                j += 1
        raise self.fail(i, "a $'...' quote is not closed")

    def dquote(self, i: int) -> int:
        j = i + 1
        while j < self.n:
            c = self.s[j]
            if c == "\\":
                j += 2
            elif c == '"':
                return j + 1
            elif c == "$" and j + 1 < self.n and self.s[j + 1] in "({":
                j = self.dollar(j)
            elif c == "`":
                j = self.backtick(j)
            else:
                j += 1
        raise self.fail(i, "a double quote is not closed")

    def backtick(self, i: int) -> int:
        j = i + 1
        while j < self.n:
            if self.s[j] == "\\":
                j += 2
            elif self.s[j] == "`":
                return j + 1
            else:
                j += 1
        raise self.fail(i, "a backquote is not closed")

    def dollar(self, i: int) -> int:
        """The end of `$(...)`, `$((...))` or `${...}` at `i`."""
        if self.s[i + 1] == "{":
            return self.braces(i + 1)
        return self.parens(i + 1)

    def braces(self, i: int) -> int:
        depth = 0
        j = i
        while j < self.n:
            c = self.s[j]
            if c == "\\":
                j += 2
                continue
            if c == '"':
                j = self.dquote(j)
                continue
            if c == "$" and j + 1 < self.n and self.s[j + 1] in "({":
                j = self.dollar(j)
                continue
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
                if depth == 0:
                    return j + 1
            j += 1
        raise self.fail(i, "a '{' is not closed")

    def parens(self, i: int) -> int:
        """The end of the parenthesis at `i`, past the quotes, expansions, comments and heredoc
        bodies inside it."""
        depth = 0
        j = i
        pending: list[tuple[str, bool]] = []
        while j < self.n:
            c = self.s[j]
            if c == "\\":
                j += 2
                continue
            if c == "'":
                j = self.squote(j)
                continue
            if c == '"':
                j = self.dquote(j)
                continue
            if c == "`":
                j = self.backtick(j)
                continue
            if c == "$" and j + 1 < self.n and self.s[j + 1] in "({" and j != i:
                j = self.dollar(j)
                continue
            if c == "#" and self.s[j - 1] in " \t\n;(|&":
                nl = self.s.find("\n", j)
                j = self.n if nl < 0 else nl
                continue
            if c == "<" and self.s.startswith("<<", j) and not self.s.startswith("<<<", j):
                m = _HEREDOC.match(self.s, j)
                if m:
                    pending.append((m.group(3), m.group(1) == "-"))
                    j = m.end()
                    continue
            if c == "\n" and pending:
                self.heredocs, saved = pending, self.heredocs
                j = self.heredoc_bodies(j)
                self.heredocs = saved
                pending = []
                j += 1
                continue
            if c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
                if depth == 0:
                    return j + 1
            j += 1
        raise self.fail(i, "a '(' is not closed")

    def heredoc_bodies(self, i: int) -> int:
        """Past the bodies of the heredocs of the line that ends at `i`: the newline after them."""
        j = i + 1
        for delim, strip in self.heredocs:
            while True:
                if j > self.n:
                    raise self.fail(i, f"the heredoc {delim!r} is not closed")
                nl = self.s.find("\n", j)
                end = self.n if nl < 0 else nl
                line = self.s[j:end]
                j = end + 1
                if (line.lstrip("\t") if strip else line) == delim:
                    break
        self.heredocs = []
        return j - 1

    def condition(self, i: int) -> int:
        """The end of the `[[ ... ]]` at `i`."""
        j = i + 2
        while j < self.n:
            c = self.s[j]
            if c == "\\":
                j += 2
            elif c == "'":
                j = self.squote(j)
            elif c == '"':
                j = self.dquote(j)
            elif c == "$" and j + 1 < self.n and self.s[j + 1] in "({":
                j = self.dollar(j)
            elif self.s.startswith("]]", j) and self.s[j - 1] in " \t":
                return j + 2
            elif c == "\n":
                raise self.fail(i, "a [[ ... ]] runs past its line")
            else:
                j += 1
        raise self.fail(i, "a [[ is not closed")

    def skip_word(self, i: int) -> int:
        while i < self.n and self.s[i] in " \t":
            i += 1
        while i < self.n and self.s[i] not in " \t\n;&|()<>":
            c = self.s[i]
            if c == "'":
                i = self.squote(i)
            elif c == '"':
                i = self.dquote(i)
            elif c == "$" and i + 1 < self.n and self.s[i + 1] in "({":
                i = self.dollar(i)
            elif c == "\\":
                i += 2
            else:
                i += 1
        return i

    def read(self, i: int, stop: str | None) -> tuple[list, int]:
        """The items from `i` to the end, or to the `}` that closes a function body (`stop` "}")
        or the `)` that closes a subshell (`stop` ")"), and the position after that."""
        items: list = []
        words: list[str] = []
        word: list[str] | None = None
        start = i
        stderr = False
        #: the `case` statements open here: whether a pattern comes next
        cases: list[bool] = []
        #: the `{ ...; }` groups open here, whose `}` closes no function body
        groups = 0

        def end_word() -> None:
            nonlocal word, words
            if word is not None:
                words.append("".join(word))
                word = None
                if len(words) == 3 and words[0] == "case" and words[2] == "in":
                    words = []
                    cases.append(True)

        def end_cmd() -> None:
            nonlocal words, stderr
            end_word()
            if words:
                items.append(Cmd(words, self.line(start), stderr))
            words = []
            stderr = False

        while i < self.n:
            c = self.s[i]
            at_start = word is None and not words
            # Where a command may start: after nothing, or after the words that open a compound one.
            at_command = word is None and (not words or words[-1] in ("if", "elif", "while", "until", "!",
                                                                     "then", "do", "else", "time"))
            if at_start and cases and cases[-1]:
                m = re.compile(r"[ \t\n;]*").match(self.s, i)
                i = m.end()
                if i >= self.n:
                    break
                if self.s.startswith("esac", i) and (i + 4 >= self.n or not (self.s[i + 4].isalnum() or self.s[i + 4] == "_")):
                    cases.pop()
                    i += 4
                    start = i
                    continue
                if self.s[i] == "#":
                    nl = self.s.find("\n", i)
                    i = self.n if nl < 0 else nl
                    continue
                j = i
                while j < self.n and self.s[j] != ")":
                    if self.s[j] == "'":
                        j = self.squote(j)
                    elif self.s[j] == '"':
                        j = self.dquote(j)
                    elif self.s[j] == "\\":
                        j += 2
                    else:
                        j += 1
                if j >= self.n:
                    raise self.fail(i, "a case pattern has no ')'")
                cases[-1] = False
                i = j + 1
                start = i
                continue
            if c in " \t":
                end_word()
                i += 1
                continue
            if at_command and self.s.startswith("[[", i) and i + 2 < self.n and self.s[i + 2] in " \t":
                # A conditional is one word: its parentheses, `|` and `<` are its own.
                end = self.condition(i)
                words.append(self.s[i:end])
                i = end
                continue
            if c == "\\" and i + 1 < self.n and self.s[i + 1] == "\n":
                i += 2
                continue
            if c == "\n":
                end_cmd()
                if self.heredocs:
                    i = self.heredoc_bodies(i)
                i += 1
                start = i
                continue
            if c == "#" and word is None:
                nl = self.s.find("\n", i)
                i = self.n if nl < 0 else nl
                continue
            if c == "}" and at_start:
                if groups:
                    groups -= 1
                elif stop == "}":
                    return items, i + 1
                i += 1
                continue
            if c == ")" and stop == ")":
                end_cmd()
                return items, i + 1
            if c == ")":
                end_cmd()
                i += 1
                start = i
                continue
            if c == "{" and word is None and (i + 1 >= self.n or self.s[i + 1] in " \t\n"):
                if len(words) == 2 and words[0] == "function" and _NAME.fullmatch(words[1]):
                    body_start = i + 1
                    body, i = self.read(body_start, "}")
                    items.append(Func(words[1], body, self.s[body_start:i - 1]))
                    words = []
                    start = i
                    continue
                if at_command:
                    groups += 1
                    i += 1
                    continue
            if c == "(" and word is None:
                m = _FUNC_PARENS.match(self.s, i)
                if m and len(words) in (1, 2) and _NAME.fullmatch(words[-1]) and \
                        (len(words) == 1 or words[0] == "function"):
                    j = m.end()
                    if j < self.n and self.s[j] == "{":
                        body, i = self.read(j + 1, "}")
                        items.append(Func(words[-1], body, self.s[j + 1:i - 1]))
                        words = []
                        start = i
                        continue
                    raise self.fail(i, f"the function {words[-1]} has a body this reader does not read")
                if self.s.startswith("((", i):
                    end = self.parens(i)
                    words.append(self.s[i:end])
                    i = end
                    continue
                end_cmd()
                body, i = self.read(i + 1, ")")
                items.append("(")
                items.extend(body)
                items.append(")")
                start = i
                continue
            if word is None and c in "&|;" and not self.s.startswith("&>", i):
                op = next(o for o in _OPS if self.s.startswith(o, i))
                end_cmd()
                if cases and op in (";;", ";&", ";;&"):
                    cases[-1] = True
                i += len(op)
                start = i
                continue
            if c in "<>&" and (word is None or (c in "<>" and "".join(word).isdigit())):
                if c == "<" and self.s.startswith("<<<", i):
                    word = None
                    i = self.skip_word(i + 3)
                    continue
                if c == "<" and self.s.startswith("<<", i):
                    m = _HEREDOC.match(self.s, i)
                    if m is None:
                        raise self.fail(i, "a heredoc names no delimiter this reader reads")
                    self.heredocs.append((m.group(3), m.group(1) == "-"))
                    word = None
                    i = m.end()
                    continue
                if c in "<>" and i + 1 < self.n and self.s[i + 1] == "(" and word is None:
                    end = self.parens(i + 1)
                    words.append("$" + self.s[i + 1:end])
                    i = end
                    continue
                digits = "".join(word) if word is not None else ""
                m = _REDIRECT.match(self.s, i)
                if m and m.group(0):
                    word = None
                    op = m.group(0)
                    i = m.end()
                    if op in (">&2", "1>&2") or (digits in ("", "1") and op == ">&2"):
                        stderr = True
                    if not m.group(1):
                        i = self.skip_word(i)
                    continue
            if word is None:
                word = []
            if c == "'":
                end = self.squote(i)
            elif c == '"':
                end = self.dquote(i)
            elif c == "`":
                end = self.backtick(i)
            elif c == "$" and i + 1 < self.n and self.s[i + 1] in "({":
                end = self.dollar(i)
            elif c == "$" and i + 1 < self.n and self.s[i + 1] == "'":
                end = self.ansi(i)
            elif c == "\\":
                end = min(i + 2, self.n)
            elif c == "(" and _ARRAY_HEAD.fullmatch("".join(word)):
                end = self.parens(i)
            else:
                end = i + 1
            word.append(self.s[i:end])
            i = end
        end_cmd()
        if stop is not None:
            raise self.fail(start, f"a {'function body' if stop == '}' else 'subshell'} is not closed")
        return items, i


def read_shell(text: str) -> list:
    """The items of a shell text (see `Cmd`); ShellSyntax where it cannot be split."""
    items, _ = _Lexer(text).read(0, None)
    return items


# -- values ------------------------------------------------------------------------------------


@dataclass(frozen=True)
class Unknown:
    """A value the text does not give: what it is called, and whether it is a list of words."""

    name: str
    array: bool = False


#: A variable's value: each alternative it may hold (a word, or the words of an array), or
#: Unknown. Several alternatives come from a `for` over words.
Value = list
#: The mark an unknown value leaves in a word: S an unquoted scalar, Q a quoted one, A an array.
_MARK = re.compile(r"\x00([SQA]):([^\x00]*)\x00")


def mark(kind: str, name: str) -> str:
    return f"\x00{kind}:{name}\x00"


def unknowns(word: str) -> list[tuple[str, str]]:
    """The unknown values a word holds, as (kind, name)."""
    return _MARK.findall(word)


def shown(word: str) -> str:
    """A word as a reader sees it, an unknown value as `${name}`."""
    return _MARK.sub(lambda m: "${" + m.group(2) + "}", word)


@dataclass
class Segment:
    kind: str  # "lit" or "exp"
    text: str
    quoted: bool


def segments(raw: str) -> list[Segment]:
    """The literal and expanded parts of a word as written."""
    out: list[Segment] = []
    i, n = 0, len(raw)
    lit: list[str] = []

    def flush(quoted: bool) -> None:
        if lit:
            out.append(Segment("lit", "".join(lit), quoted))
            lit.clear()

    def expansion(j: int, quoted: bool) -> int:
        """Append the expansion at `j` (a `$`), return the position after it."""
        lx = _Lexer(raw)
        if j + 1 >= n:
            lit.append("$")
            return j + 1
        nxt = raw[j + 1]
        if nxt in "({":
            end = lx.dollar(j)
        elif nxt == "'" and not quoted:
            end = lx.ansi(j)
            flush(False)
            out.append(Segment("lit", _ansi(raw[j + 2:end - 1]), True))
            return end
        elif _NAME.match(raw, j + 1):
            end = _NAME.match(raw, j + 1).end()
        elif nxt in "@*#?$!-0123456789":
            end = j + 2
        else:
            lit.append("$")
            return j + 1
        flush(quoted)
        out.append(Segment("exp", raw[j:end], quoted))
        return end

    while i < n:
        c = raw[i]
        if c == "'":
            flush(False)
            j = raw.index("'", i + 1)
            out.append(Segment("lit", raw[i + 1:j], True))
            i = j + 1
        elif c == '"':
            flush(False)
            j = i + 1
            while j < n and raw[j] != '"':
                if raw[j] == "\\" and j + 1 < n and raw[j + 1] in '$`"\\\n':
                    lit.append(raw[j + 1] if raw[j + 1] != "\n" else "")
                    j += 2
                elif raw[j] == "$":
                    j = expansion(j, True)
                elif raw[j] == "`":
                    end = raw.index("`", j + 1)
                    flush(True)
                    out.append(Segment("exp", "$(" + raw[j + 1:end] + ")", True))
                    j = end + 1
                else:
                    lit.append(raw[j])
                    j += 1
            flush(True)
            # An empty pair of quotes is still a word.
            out.append(Segment("lit", "", True))
            i = j + 1
        elif c == "\\":
            flush(False)
            out.append(Segment("lit", raw[i + 1:i + 2], True))
            i += 2
        elif c == "$":
            i = expansion(i, False)
        elif c == "`":
            end = raw.index("`", i + 1)
            flush(False)
            out.append(Segment("exp", "$(" + raw[i + 1:end] + ")", False))
            i = end + 1
        else:
            lit.append(c)
            i += 1
    flush(False)
    return out


def _ansi(body: str) -> str:
    return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m.group(1), m.group(1)), body)


def _split(text: str) -> list[str]:
    return text.split()


def fields_of(segs: list[Segment], values: list, split: bool = True) -> list[str]:
    """The words one choice of `values` (one per "exp" segment, in order) makes of a word."""
    fields: list[str] = []
    cur: str | None = None
    vi = 0
    for seg in segs:
        if seg.kind == "lit":
            if seg.quoted or seg.text:
                cur = (cur or "") + seg.text
            continue
        value = values[vi]
        vi += 1
        whole = seg.text.endswith("[@]}") or seg.text in ("$@", "${@}")
        if isinstance(value, Unknown):
            kind = "A" if value.array or whole else ("Q" if seg.quoted or not split else "S")
            cur = (cur or "") + mark(kind, value.name)
            continue
        if isinstance(value, tuple):
            items = list(value) if whole else [" ".join(value)]
        else:
            items = [value]
        if seg.quoted or not split:
            if whole and seg.quoted and split:
                if not items:
                    continue
                cur = (cur or "") + items[0]
                for item in items[1:]:
                    fields.append(cur)
                    cur = item
            else:
                cur = (cur or "") + " ".join(items)
            continue
        for item in items:
            pieces = _split(item)
            if not pieces:
                continue
            if item[:1].isspace() and cur is not None:
                fields.append(cur)
                cur = None
            cur = (cur or "") + pieces[0]
            for piece in pieces[1:]:
                fields.append(cur)
                cur = piece
            if item[-1:].isspace():
                fields.append(cur)
                cur = None
    if cur is not None:
        fields.append(cur)
    return fields


# -- the evaluator ------------------------------------------------------------------------------


@dataclass
class Call:
    """A cargo call as a lane makes it: where (the function and line), the directory (None when the
    text does not say), the environment words before it, and the words after `cargo`."""

    where: str
    cwd: str | None
    env: list[str]
    argv: list[str]
    exported: dict[str, str] = field(default_factory=dict)


@dataclass
class Unread:
    """A part of a lane this reader does not turn into shapes, and why."""

    where: str
    why: str


@dataclass
class Frame:
    vars: dict[str, Value]
    exported: set[str] = field(default_factory=set)


class Evaluator:
    """Evaluates shell items in the order they are written (see the module docstring), recording
    every cargo call and every part it cannot read."""

    def __init__(self, funcs: dict[str, str], tree: Tree, primitives: dict | None = None,
                 providers: dict | None = None) -> None:
        self.texts = dict(funcs)
        self.tree = tree
        self.read: dict[str, list] = {}
        self.local: dict[str, Func] = {}
        self.calls: list[Call] = []
        self.unread: list[Unread] = []
        self.frames: list[Frame] = [Frame({})]
        self.args: list | None = None
        self.cwd: str | None = ""
        self.loops: list[str | None] = []
        self.stack: list[str] = []
        self.where = "?"
        self.probe: list | None = None
        self.probe_dirs: list = []
        self.capture: list | None = None
        self._builds: dict[str, bool] = {}
        self._wrapper: dict[str, list] = {}
        self.primitives = {"wz_test_args": self._wz_test_args} if primitives is None else primitives
        self.primitives_for_scripts = primitives
        self.providers = dict(providers or {})
        self.pinned: dict[str, Value] = {}
        self.scripts: list[tuple] = []
        self.python: list[tuple] = []
        self.running: frozenset[str] = frozenset()
        self.zero: str | None = None

    def fork(self) -> "Evaluator":
        """A copy that starts where this one stands: its globals, functions and directory."""
        ev = Evaluator(self.texts, self.tree, self.primitives_for_scripts, self.providers)
        ev.read = self.read
        ev.local = dict(self.local)
        ev.frames = [Frame(dict(self.frames[0].vars), set(self.frames[0].exported))]
        ev.cwd = self.cwd
        return ev

    # -- variables

    def lookup(self, name: str) -> Value:
        if name in self.pinned:
            return self.pinned[name]
        if name in ROOT_NAMES:
            return [ROOT]
        if name == "BASH_SOURCE":
            return [(self.zero,)] if self.zero else [Unknown(name, True)]
        if name == "PWD":
            return [ROOT] if self.cwd == "" else ([f"{ROOT}/{self.cwd}"] if self.cwd is not None
                                                  else [Unknown("PWD")])
        for frame in reversed(self.frames):
            if name in frame.vars:
                return frame.vars[name]
        return [Unknown(name)]

    def assign(self, name: str, value: Value, local: bool = False, export: bool = False) -> None:
        if name in ROOT_NAMES or name in self.pinned:
            return
        target = self.frames[-1] if local else next(
            (f for f in reversed(self.frames) if name in f.vars), self.frames[0])
        target.vars[name] = value
        if export:
            target.exported.add(name)

    def exported(self) -> dict[str, Value]:
        out: dict[str, Value] = {}
        for frame in self.frames:
            for name in frame.exported:
                out[name] = self.lookup(name)
        return out

    def forget(self, name: str) -> None:
        self.assign(name, [Unknown(name)])

    # -- expansion

    def expand(self, raw: str, split: bool = True) -> list[list[str]]:
        """The alternatives of the words `raw` makes, each a list of words; a value the text
        does not give is marked in the word (`mark`)."""
        segs = segments(raw)
        choices = [self.value_of(s.text, s.quoted) for s in segs if s.kind == "exp"]
        out: list[list[str]] = []
        for combo in itertools.islice(itertools.product(*choices), MAX_EXPANSIONS + 1):
            out.append(fields_of(segs, list(combo), split))
        if len(out) > MAX_EXPANSIONS:
            return [[mark("S", f"{raw[:40]} (more than {MAX_EXPANSIONS} forms)")]]
        return out

    def expand_words(self, raws: list[str]) -> list[list[str]]:
        """The alternatives of a command's words."""
        alts: list[list[str]] = [[]]
        for raw in raws:
            forms = self.expand(raw)
            alts = [a + f for a in alts for f in forms]
            if len(alts) > MAX_EXPANSIONS:
                return [[mark("S", f"{' '.join(raws)[:60]} (more than {MAX_EXPANSIONS} forms)")]]
        return alts

    def scalar(self, raw: str) -> Value:
        """The value of an assignment's right side: one word each alternative, never split."""
        out: list = []
        for fields in self.expand(raw, split=False):
            word = " ".join(fields) if fields else ""
            out.append(word)
        return [Unknown(shown(w)) if unknowns(w) else w for w in out] or [""]

    def array(self, inner: str) -> Value:
        """The value of `( words )`."""
        try:
            items = read_shell(inner)
        except ShellSyntax:
            return [Unknown("(array)", True)]
        raws = [w for item in items if isinstance(item, Cmd) for w in item.words]
        out: list = []
        for fields in self.expand_words(raws):
            if any(unknowns(f) for f in fields):
                out.append(Unknown(shown(" ".join(fields)), True))
            else:
                out.append(tuple(fields))
        return out

    def value_of(self, expr: str, quoted: bool) -> list:
        """The alternatives of one expansion (`$x`, `${...}`, `$(...)`)."""
        if expr.startswith("$(("):
            return [Unknown(expr)]
        if expr.startswith("$("):
            return self.substitution(expr[2:-1])
        if expr.startswith("${"):
            return self.parameter(expr[2:-1])
        name = expr[1:]
        if name in ("@", "*"):
            if self.probe is not None:
                return [tuple(self.probe)]
            return [tuple(self.args)] if self.args is not None else [Unknown("@", True)]
        if name.isdigit():
            k = int(name)
            if k == 0:
                return [self.zero] if self.zero else [Unknown("0")]
            if self.args is None:
                return [Unknown(name)]
            return [self.args[k - 1] if k <= len(self.args) else ""]
        if name in "#?$!-":
            return [Unknown(name)]
        return self.lookup(name)

    def parameter(self, body: str) -> list:
        m = re.fullmatch(r"([A-Za-z_][A-Za-z0-9_]*|[0-9@*])(\[(@|\*|[0-9]+)\])?(.*)", body, re.S)
        if m is None:
            return [Unknown("${" + body + "}")]
        name, index, op = m.group(1), m.group(3), m.group(4)
        if name in ("@", "*") or name.isdigit():
            base = self.value_of("$" + name, True)
        else:
            base = self.lookup(name)
        if index is not None and index.isdigit():
            base = [b[int(index)] if isinstance(b, tuple) and int(index) < len(b) else
                    (b if int(index) == 0 and isinstance(b, str) else Unknown(name)) for b in base]
        elif index is None:
            base = [b[0] if isinstance(b, tuple) and b else ("" if isinstance(b, tuple) else b)
                    for b in base]
        if not op:
            return base
        out: list = []
        for b in base:
            known = not isinstance(b, Unknown)
            empty = known and (b == "" or b == ())
            if op.startswith((":-", "-")) or op.startswith((":+", "+")):
                colon = op.startswith(":")
                word = op[2:] if colon else op[1:]
                if op[1 if colon else 0] == "-":
                    if not known:
                        # A variable the text never gives is unset where the lane runs it: the
                        # default stands.
                        out.extend(self._word_value(word))
                    elif empty and colon:
                        out.extend(self._word_value(word))
                    else:
                        out.append(b)
                else:
                    if not known:
                        out.append(Unknown(name, isinstance(b, Unknown) and b.array))
                    elif empty and colon or (b == () and not colon):
                        out.append("")
                    else:
                        out.extend(self._word_value(word, keep_array=True))
                continue
            if not known or isinstance(b, tuple):
                out.append(Unknown(name, isinstance(b, tuple)))
                continue
            sub = re.fullmatch(r"(//?)([^/]*)/(.*)", op, re.S)
            cut = re.fullmatch(r"(%%?|##?)(.*)", op, re.S)
            if sub and not re.search(r"[*?\[]", sub.group(2)):
                old = sub.group(2).replace("\\", "")
                out.append(b.replace(old, sub.group(3).replace("\\", ""), -1 if sub.group(1) == "//" else 1)
                           if old else b)
            elif cut:
                pat = cut.group(2).replace("\\", "")
                if cut.group(1)[0] == "%":
                    cands = [i for i in range(len(b), -1, -1) if fnmatch.fnmatchcase(b[i:], pat)]
                    pick = cands[-1] if cut.group(1) == "%%" and cands else (cands[0] if cands else None)
                    out.append(b if pick is None else b[:pick])
                else:
                    cands = [i for i in range(0, len(b) + 1) if fnmatch.fnmatchcase(b[:i], pat)]
                    pick = cands[-1] if cut.group(1) == "##" and cands else (cands[0] if cands else None)
                    out.append(b if pick is None else b[pick:])
            else:
                out.append(Unknown(name))
        return out

    def _word_value(self, word: str, keep_array: bool = False) -> list:
        out: list = []
        for fields in self.expand(word):
            if any(unknowns(f) for f in fields):
                out.append(Unknown(shown(" ".join(fields)), keep_array))
            elif keep_array and len(fields) != 1:
                out.append(tuple(fields))
            else:
                out.append(" ".join(fields))
        return out

    def substitution(self, inner: str) -> list:
        """`$(inner)`: its cargo calls are calls of the lane; its value is the words an `echo`
        or a function that echoes gives, else unknown."""
        try:
            items = read_shell(inner)
        except ShellSyntax as err:
            self.unread.append(Unread(self.where, f"a command substitution does not read: {err}"))
            return [Unknown("$(" + inner.strip()[:40] + ")")]
        cmds = [it for it in items if isinstance(it, Cmd)]
        if len(items) == 1 and len(cmds) == 1 and cmds[0].words:
            head = cmds[0].words[0]
            if head in MACHINE_FUNCTIONS:
                return [MACHINE_FUNCTIONS[head]]
        saved = (self.cwd, [Frame(dict(f.vars), set(f.exported)) for f in self.frames], self.capture)
        self.capture = []
        try:
            self.run(items)
            got = self.capture
        finally:
            self.cwd, self.frames, self.capture = saved[0], saved[1], saved[2]
        if got and all(not isinstance(g, Unknown) for g in got) and len(got) == 1:
            return got
        return [Unknown("$(" + inner.strip()[:40] + ")")]

    # -- functions

    def items_of(self, name: str) -> list | None:
        if name in self.local:
            return self.local[name].body
        if name not in self.texts:
            return None
        if name not in self.read:
            try:
                items = read_shell(self.texts[name])
            except ShellSyntax as err:
                self.unread.append(Unread(name, f"the function does not read as shell: {err}"))
                items = []
            # A definition's text, from its name to its brace: its body is what a call runs.
            defs = [it for it in items if isinstance(it, Func) and it.name == name]
            self.read[name] = defs[-1].body if defs else items
        return self.read[name]

    def text_of(self, name: str) -> str:
        if name in self.local:
            return self.local[name].text
        return self.texts.get(name, "")

    def defined(self, name: str) -> bool:
        return name != "cargo" and (name in self.local or name in self.texts)

    def builds(self, name: str) -> bool:
        """Whether a function, or one it names, makes a cargo build: a walk of the names each text
        holds. A walk that finds none clears every function it reached, whose walks it contains."""
        if name in self._builds:
            return self._builds[name]
        seen = {name}
        todo = [name]
        while todo:
            text = self.text_of(todo.pop())
            if _CARGO_BUILD.search(text):
                self._builds[name] = True
                return True
            for word in set(_WORDS.findall(text)):
                if word in seen or not self.defined(word):
                    continue
                if self._builds.get(word):
                    self._builds[name] = True
                    return True
                seen.add(word)
                if word not in self._builds:
                    todo.append(word)
        for word in seen:
            self._builds[word] = False
        return False

    def runs_args(self, name: str) -> bool:
        return bool(_RUNS_ARGS.search(self.text_of(name)))

    def wrapper_dirs(self, name: str) -> list:
        """The directories a function that runs its arguments runs them in, each relative to its
        caller's (`@CALLER@`) or to the root."""
        if name not in self._wrapper:
            saved = (self.cwd, self.frames, self.args, self.probe, self.calls, self.unread,
                     self.loops, self.probe_dirs, self.capture)
            self.cwd, self.frames, self.args = CALLER, [Frame(dict(self.frames[0].vars))], None
            self.probe, self.calls, self.unread, self.loops, self.probe_dirs = [PROBE], [], [], [], []
            self.capture = None
            self._wrapper[name] = []
            try:
                self.call(name, [], depth=1)
                self._wrapper[name] = sorted({d for d in self.probe_dirs}, key=str)
            finally:
                (self.cwd, self.frames, self.args, self.probe, self.calls, self.unread,
                 self.loops, self.probe_dirs, self.capture) = saved
        return self._wrapper[name]

    def call(self, name: str, args: list, depth: int) -> None:
        if depth > MAX_DEPTH or name in self.stack:
            return
        items = self.items_of(name)
        if items is None:
            return
        saved = (self.args, self.where)
        self.stack.append(name)
        self.frames.append(Frame({}))
        self.args = list(args)
        self.where = name
        try:
            self.run(items, depth)
        finally:
            self.frames.pop()
            self.stack.pop()
            self.args, self.where = saved

    # -- the walk

    def run(self, items: list, depth: int = 0) -> None:
        stack: list = []
        for item in items:
            if item == "(":
                stack.append((self.cwd, [Frame(dict(f.vars), set(f.exported)) for f in self.frames]))
            elif item == ")":
                if stack:
                    self.cwd, self.frames = stack.pop()
            elif isinstance(item, Func):
                if item.name != "cargo":
                    self.local[item.name] = item
                    self._builds.clear()
                    self._wrapper.pop(item.name, None)
            else:
                self.command(item, depth)

    def command(self, cmd: Cmd, depth: int) -> None:
        words = list(cmd.words)
        while words and words[0] in KEYWORDS:
            head = words.pop(0)
            if head in ("while", "until"):
                self.loops.append(None)
            elif head == "done":
                self.end_loop()
        if not words:
            return
        head = words[0]
        if head == "for":
            self.start_for(words)
            return
        if head in ("case", "select"):
            return
        env_words: list[str] = []
        while words and _ASSIGN.match(words[0]):
            env_words.append(words.pop(0))
        if not words:
            for raw in env_words:
                self.assign_word(raw)
            return
        head = words[0]
        if head in ("local", "declare", "typeset", "export", "readonly"):
            self.declare(head, words[1:])
            return
        if head in ("read", "mapfile", "readarray"):
            self.reading(head, words[1:])
            return
        if head == "unset":
            for raw in words[1:]:
                if not raw.startswith("-"):
                    self.forget(raw)
            return
        if head in ("return", "exit", "break", "continue", ":", "true", "false", "trap", "wait"):
            return
        if head == "shift":
            n = int(words[1]) if len(words) > 1 and words[1].isdigit() else 1
            if self.args is not None:
                self.args = self.args[n:]
            return
        forms = self.expand_words(words)
        if head == "set" and len(words) > 1 and words[1] == "--":
            self.args = forms[0][2:] if len(forms) == 1 else None
            return
        if head == "cd":
            self.change_dir(forms)
            return
        if head in ("pushd", "popd"):
            self.cwd = None
            return
        if head in ("source", "."):
            self.source(forms)
            return
        if head in ("pwd", "dirname", "basename") and self.capture is not None and not cmd.to_stderr:
            for fields in forms:
                self.capture.append(_path_word(fields, self.cwd))
            return
        if head in ("echo", "printf") and self.capture is not None and not cmd.to_stderr:
            for fields in forms:
                said = _echoed(fields)
                self.capture.append(Unknown("echo") if said is None or unknowns(said) else said)
            return
        for fields in forms:
            self.dispatch(fields, env_words, cmd, depth)

    def dispatch(self, fields: list[str], env_words: list[str], cmd: Cmd, depth: int) -> None:
        if self.probe is not None and fields and fields[0] == PROBE:
            self.probe_dirs.append(self.cwd)
            return
        env: list[str] = []
        for raw in env_words:
            for alt in self.expand(raw, split=False):
                env.extend(alt)
        found = self.find_program(fields, env)
        if found is None:
            return
        cwd, env, i = found
        prog, rest = fields[i], fields[i + 1:]
        here = f"{self.where}:{cmd.line}"
        if prog == "cargo":
            self.calls.append(Call(here, cwd, env, rest, self.exported_words()))
        elif prog in self.primitives:
            self.primitives[prog](rest)
        elif prog in ("bash", "sh"):
            self.shell_script(here, cwd, env, rest, depth)
        elif prog in INTERPRETERS:
            self.python_script(here, cwd, rest)
        elif _SCRIPT_PATH.search(prog) and not self.defined(prog):
            if prog.endswith(".py"):
                self.python_script(here, cwd, [prog, *rest])
            else:
                self.shell_script(here, cwd, env, [prog, *rest], depth)
        elif prog in MACHINE_FUNCTIONS:
            return
        elif self.defined(prog) and (self.builds(prog) or self.capture is not None):
            saved = self.cwd
            self.cwd = cwd
            try:
                self.call(prog, rest, depth + 1)
            finally:
                self.cwd = saved

    def shell_script(self, here: str, cwd: str | None, env: list[str], rest: list[str], depth: int) -> None:
        """A shell script run as a program: its cargo calls are the lane's, read in a process of its
        own that inherits only what is exported (or read through `PROVIDERS`)."""
        i = 0
        code = None
        while i < len(rest) and rest[i].startswith("-"):
            if rest[i] == "-c" and i + 1 < len(rest):
                code = rest[i + 1]
                i += 2
                break
            i += 2 if rest[i] == "-o" else 1
        if code is not None:
            if unknowns(code):
                if _CARGO_BUILD.search(shown(code)) or "cargo" in code:
                    self.unread.append(Unread(here, "a `bash -c` whose text is computed runs cargo"))
                return
            path, args, text = "<bash -c>", rest[i:], code
        else:
            if i >= len(rest):
                return
            word = rest[i]
            path = _join_dir(cwd if not word.startswith(ROOT) else "", word)
            if path is None:
                if _SCRIPT_PATH.search(shown(word)):
                    self.unread.append(Unread(here, f"runs the script {shown(word)}, whose path is computed"))
                return
            args, text = rest[i + 1:], self.tree.text(path)
            if text is None:
                return
        self.scripts.append((here, path, args))
        provider = self.providers.get(path)
        if provider is not None:
            calls, unread = provider(self.tree, args, here)
            self.calls.extend(calls)
            self.unread.extend(unread)
            return
        if depth > MAX_DEPTH or path in self.running:
            return
        sub = Evaluator({}, self.tree, self.primitives_for_scripts, self.providers)
        sub.running = self.running | {path}
        for name, value in self.exported().items():
            sub.frames[0].vars[name] = value
            sub.frames[0].exported.add(name)
        sub.cwd = cwd
        sub.args = list(args)
        sub.zero = f"{ROOT}/{path}" if code is None else None
        sub.where = path
        try:
            items = read_shell(text)
        except ShellSyntax as err:
            self.unread.append(Unread(here, f"{path} does not read as shell: {err}"))
            return
        sub.run(items, depth + 1)
        self.calls.extend(sub.calls)
        self.unread.extend(sub.unread)
        self.python.extend(sub.python)
        self.scripts.extend(sub.scripts)

    def python_script(self, here: str, cwd: str | None, rest: list[str]) -> None:
        """A python program: what it spawns is read from its code after the lanes are read."""
        i = 0
        while i < len(rest) and rest[i].startswith("-") and rest[i] != "-":
            if rest[i] in ("-c", "-m"):
                if rest[i] == "-c" and i + 1 < len(rest):
                    self.python.append((here, "<python -c>", rest[i + 1], rest[i + 2:]))
                elif i + 1 < len(rest):
                    self.python.append((here, f"<python -m {shown(rest[i + 1])}>", None, rest[i + 2:]))
                return
            i += 2 if rest[i] in ("-W", "-X") else 1
        if i >= len(rest) or rest[i] == "-":
            return
        word = rest[i]
        path = _join_dir(cwd if not word.startswith(ROOT) else "", word)
        if path is None:
            self.unread.append(Unread(here, f"runs the python script {shown(word)}, whose path is computed"))
            return
        if path in self.providers:
            calls, unread = self.providers[path](self.tree, rest[i + 1:], here)
            self.calls.extend(calls)
            self.unread.extend(unread)
            return
        self.python.append((here, path, None, rest[i + 1:]))

    def exported_words(self) -> dict[str, str]:
        out: dict[str, str] = {}
        for name, value in sorted(self.exported().items()):
            if len(value) == 1 and isinstance(value[0], str):
                out[name] = value[0]
            else:
                out[name] = mark("Q", name)
        return out

    def find_program(self, fields: list[str], env: list[str]) -> tuple | None:
        """(directory, environment words, the index of the program) of a command, behind the words
        that leave what it runs unchanged: assignments, `env`, `timeout`, `nice`, an array of words
        before the program, and a function that runs its arguments (after which the program is the
        first word that names one: cargo, a shell or python script, a function that builds)."""
        cwd = self.cwd
        env = list(env)
        i = 0
        behind = False
        while i < len(fields):
            w = fields[i]
            if w == "cargo" or w in INTERPRETERS or _SCRIPT_PATH.search(w) and not unknowns(w):
                return cwd, env, i
            if self.defined(w) and self.builds(w) or w in self.primitives:
                return cwd, env, i
            if _ASSIGN.match(w):
                env.append(w)
                i += 1
                continue
            if w == "env":
                i += 1
                while i < len(fields) and (fields[i].startswith("-") or _ASSIGN.match(fields[i])
                                           or _only_arrays(fields[i])):
                    if fields[i] in ("-u", "--unset"):
                        i += 2
                        continue
                    if _ASSIGN.match(fields[i]) or _only_arrays(fields[i]):
                        env.append(fields[i])
                    i += 1
                continue
            if w == "timeout":
                i += 1
                while i < len(fields) and fields[i].startswith("-"):
                    i += 2 if fields[i] in ("-s", "-k", "--signal", "--kill-after") else 1
                i += 1
                continue
            if w == "nice":
                i += 1
                while i < len(fields) and fields[i].startswith("-"):
                    i += 2 if fields[i] == "-n" else 1
                continue
            if w in PREFIX_PROGRAMS:
                i += 1
                continue
            if _only_arrays(w):
                # An array of words before the program (a sandbox, a wrapper): an assignment in it
                # is one this reader cannot see, which a shape refuses where the compile reads it.
                env.append(w)
                i += 1
                continue
            if self.defined(w) and self.runs_args(w):
                dirs = self.wrapper_dirs(w)
                cwd = _compose(cwd, dirs[0]) if len(dirs) == 1 else None
                behind = True
                i += 1
                continue
            if behind:
                i += 1
                continue
            return cwd, env, i
        return None

    def assign_word(self, raw: str, local: bool = False, export: bool = False) -> None:
        m = _ASSIGN.match(raw)
        name, index, plus = m.group(1), m.group(2), m.group(3)
        rhs = raw[m.end():]
        if index:
            self.assign(name, [Unknown(name, True)], local, export)
            return
        if rhs.startswith("(") and rhs.endswith(")"):
            value = self.array(rhs[1:-1])
        else:
            value = self.scalar(rhs)
        if plus:
            merged: list = []
            for a in self.lookup(name):
                for b in value:
                    if isinstance(a, Unknown) or isinstance(b, Unknown):
                        merged.append(Unknown(name, True))
                    elif isinstance(a, tuple) or isinstance(b, tuple):
                        merged.append((a if isinstance(a, tuple) else (a,))
                                      + (b if isinstance(b, tuple) else (b,)))
                    else:
                        merged.append(a + b)
            value = merged
        self.assign(name, value, local, export)

    def declare(self, head: str, raws: list[str]) -> None:
        local = head in ("local", "declare", "typeset") and bool(self.stack)
        flags = "".join(r[1:] for r in raws if r.startswith("-"))
        export = head == "export" or "x" in flags
        is_array = "a" in flags or "A" in flags
        for raw in raws:
            if raw.startswith("-"):
                continue
            if _ASSIGN.match(raw):
                self.assign_word(raw, local, export)
            elif _NAME.fullmatch(raw):
                if head in ("export", "readonly"):
                    if export:
                        self.assign(raw, self.lookup(raw), False, True)
                    continue
                self.assign(raw, [()] if is_array else [Unknown(raw)], local, export)

    def reading(self, head: str, raws: list[str]) -> None:
        names: list[str] = []
        skip = False
        for r in raws:
            if skip:
                skip = False
                continue
            if head == "read" and r in ("-d", "-p", "-t", "-n", "-N", "-u", "-i"):
                skip = True
                continue
            if head != "read" and r in ("-d", "-n", "-O", "-s", "-u", "-C", "-c"):
                skip = True
                continue
            if r.startswith("-"):
                continue
            if _NAME.fullmatch(r):
                names.append(r)
        for name in names:
            self.forget(name)

    def start_for(self, words: list[str]) -> None:
        name = words[1] if len(words) > 1 else ""
        if not _NAME.fullmatch(name):
            self.loops.append(None)
            return
        raws = words[3:] if len(words) > 2 and words[2] == "in" else ['"$@"']
        values: list = []
        for fields in self.expand_words(raws):
            values.extend(fields)
        if not values or any(unknowns(v) for v in values):
            values = [Unknown(name)]
        self.assign(name, list(values))
        self.loops.append(name)

    def end_loop(self) -> None:
        if self.loops:
            name = self.loops.pop()
            if name is not None:
                value = self.lookup(name)
                self.assign(name, value[-1:] if value else [Unknown(name)])

    def change_dir(self, forms: list[list[str]]) -> None:
        if len(forms) != 1 or len(forms[0]) != 2:
            self.cwd = None
            return
        self.cwd = _join_dir(self.cwd, forms[0][1])

    def source(self, forms: list[list[str]]) -> None:
        if len(forms) != 1 or len(forms[0]) < 2:
            return
        path = _join_dir("", forms[0][1])
        text = self.tree.text(path) if path else None
        if text is None:
            return
        try:
            items = read_shell(text)
        except ShellSyntax as err:
            self.unread.append(Unread(path, f"a file the text sources does not read: {err}"))
            return
        self.run(items)

    def _wz_test_args(self, args: list[str]) -> None:
        """`wz_test_args <crate> <file> [test]`, by the rule `scripts/lib/test_target.sh` states."""
        names = ("WZ_TEST_ARGS", "WZ_TEST_TARGET", "WZ_TEST_PREFIX")
        target = None if len(args) < 2 or any(unknowns(a) for a in args[:3]) else \
            test_target(self.tree, args[0], args[1])
        if target is None:
            for name in names:
                self.assign(name, [Unknown(name, name != "WZ_TEST_PREFIX")])
            return
        within = args[2] if len(args) > 2 else ""
        self.assign("WZ_TEST_TARGET", [("--test", target)])
        if target != args[1]:
            self.assign("WZ_TEST_ARGS", [("--test", target, f"files::{args[1]}::{within}")])
            self.assign("WZ_TEST_PREFIX", [f"files::{args[1]}::"])
        else:
            self.assign("WZ_TEST_ARGS", [("--test", target) + ((within,) if within else ())])
            self.assign("WZ_TEST_PREFIX", [""])


#: The programs that run a script.
INTERPRETERS = frozenset({"bash", "sh", "python", "python3"})
_SCRIPT_PATH = re.compile(r"\.(?:sh|py)$")
#: The words a command may start with that are no program.
KEYWORDS = frozenset({"if", "then", "else", "elif", "fi", "do", "done", "while", "until", "!",
                      "{", "}", "esac", "time", "coproc"})
#: What a wrapper's probe argument is.
PROBE = "\x00PROBE\x00"
#: The directory of a wrapper's caller, onto which a wrapper's `cd` is composed.
CALLER = "@CALLER@"
_CARGO_BUILD = re.compile(
    r"(?<![\w/.-])cargo(?:\s+\+\S+)?\s+(?:build|check|clippy|test|bench|run|doc|rustc)\b")
_WORDS = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
_RUNS_ARGS = re.compile(r"(?:^|[\s;&|(])\"\$(?:@|\{@\})\"")


def _path_word(fields: list[str], cwd: str | None):
    """What `pwd`, `dirname p` or `basename p` prints."""
    if fields[0] == "pwd":
        if cwd is None or cwd.startswith(CALLER):
            return Unknown("pwd")
        return ROOT if cwd == "" else f"{ROOT}/{cwd}"
    if len(fields) < 2 or unknowns(fields[1]):
        return Unknown(fields[0])
    if fields[0] == "dirname":
        return posixpath.dirname(fields[1].rstrip("/")) or "."
    base = posixpath.basename(fields[1].rstrip("/"))
    return base[:-len(fields[2])] if len(fields) > 2 and base.endswith(fields[2]) else base


def _only_arrays(word: str) -> bool:
    """Whether a word is nothing but unknown arrays."""
    marks = unknowns(word)
    return bool(marks) and all(k == "A" for k, _ in marks) and _MARK.sub("", word) == ""


def _echoed(fields: list[str]) -> str | None:
    """What `echo ...` or `printf '%s' ...` prints, or None for a form this reader does not read."""
    if fields[0] == "echo":
        rest = fields[1:]
        while rest and rest[0] in ("-n", "-e", "-E"):
            rest = rest[1:]
        return " ".join(rest)
    if len(fields) >= 2 and fields[1] in ("%s", "%s\\n", "%s\n"):
        return " ".join(fields[2:])
    return None


def _join_dir(cwd: str | None, path: str) -> str | None:
    """The directory `path` names from `cwd`, relative to the root ("" is the root), or None when
    the text does not give it or it is outside the root."""
    if unknowns(path) or not path:
        return None
    if path.startswith(ROOT):
        base, rest = "", path[len(ROOT):].lstrip("/")
    elif path.startswith(("/", "~")) or path == "-" or cwd is None:
        return None
    else:
        base, rest = cwd, path
    joined = posixpath.normpath(posixpath.join(base, rest)) if (base or rest) else "."
    if joined == ".":
        return ""
    if joined == ".." or joined.startswith("../") or joined == CALLER + "/.." or \
            joined.startswith(CALLER + "/../") or joined == "." + CALLER:
        return None
    return joined


def _compose(cwd: str | None, rel: str | None) -> str | None:
    """A caller's directory with a wrapper's (relative to `@CALLER@`, or to the root)."""
    if rel is None:
        return None
    if rel == CALLER:
        return cwd
    if rel.startswith(CALLER + "/"):
        return None if cwd is None else _join_dir(cwd, rel[len(CALLER) + 1:])
    return rel


def test_target(tree: Tree, crate: str, name: str) -> str | None:
    """The test target the file `name` of `crate` is in: `tests/<name>.rs` is a target of its own,
    and `tests/<target>/files/<name>.rs` a module of `<target>` (`scripts/lib/test_target.sh`)."""
    base = f"crates/{crate}/tests"
    if f"{base}/{name}.rs" in tree.entries:
        return name
    suffix = f"/files/{name}.rs"
    for path in sorted(tree.entries):
        if path.startswith(base + "/") and path.endswith(suffix):
            middle = path[len(base) + 1:-len(suffix)]
            if middle and "/" not in middle:
                return middle
    return None


# -- shapes -------------------------------------------------------------------------------------

#: The options of a cargo build that take a value, and those whose value decides nothing a compile
#: error depends on.
VALUE_OPTIONS = frozenset({
    "--manifest-path", "-p", "--package", "--exclude", "--features", "-F", "--target", "--profile",
    "--config", "-Z", "--target-dir", "--message-format", "-j", "--jobs", "--color", "--bin",
    "--example", "--test", "--bench", "--lockfile-path", "--artifact-dir",
})
FREE_VALUES = frozenset({"--target-dir", "--message-format", "-j", "--jobs", "--color", "--artifact-dir"})
SELECTORS = frozenset({"--lib", "--bins", "--tests", "--examples", "--benches", "--all-targets", "--doc"})
NAMED_SELECTORS = frozenset({"--bin", "--example", "--test", "--bench"})
#: Flags a shape keeps as the call gave them, and flags that decide nothing it compiles.
KEPT_FLAGS = frozenset({"--locked", "--frozen", "--offline"})
FREE_FLAGS = frozenset({
    "--no-run", "--no-fail-fast", "-q", "--quiet", "-v", "-vv", "-vvv", "--verbose", "--keep-going",
    "--future-incompat-report", "--ignore-rust-version", "--document-private-items", "--open",
    "--timings", "--all-features", "--no-default-features", "--workspace", "--all", "--release",
    "-r", "--no-deps",
})


@dataclass(frozen=True)
class Shape:
    """One compile-only command (see the module docstring)."""

    kind: str
    cwd: str
    toolchain: str | None = None
    manifest: str | None = None
    packages: tuple[str, ...] = ()
    workspace: bool = False
    exclude: tuple[str, ...] = ()
    no_default: bool = False
    all_features: bool = False
    features: tuple[str, ...] = ()
    target: str | None = None
    profile: str | None = None
    configs: tuple[str, ...] = ()
    zflags: tuple[str, ...] = ()
    flags: tuple[str, ...] = ()
    env: tuple[str, ...] = ()
    selectors: tuple[str, ...] = ()
    lints: tuple[str, ...] = ()

    def config_key(self) -> tuple:
        """What decides the build, the targets and the lints aside."""
        return (self.cwd, self.toolchain, self.manifest, self.packages, self.workspace, self.exclude,
                self.no_default, self.all_features, self.features, self.target, self.configs,
                self.zflags, tuple(f for f in self.flags if f != "--no-deps"), self.env)

    def cargo(self) -> list[str]:
        """The words after `cargo`."""
        argv: list[str] = [self.toolchain] if self.toolchain else []
        argv.append(self.kind)
        if self.manifest:
            argv += ["--manifest-path", self.manifest]
        if self.workspace:
            argv.append("--workspace")
            for e in self.exclude:
                argv += ["--exclude", e]
        for p in self.packages:
            argv += ["-p", p]
        if self.no_default:
            argv.append("--no-default-features")
        if self.all_features:
            argv.append("--all-features")
        if self.features:
            argv += ["--features", ",".join(self.features)]
        if self.target:
            argv += ["--target", self.target]
        if self.profile:
            argv += ["--profile", self.profile]
        for c in self.configs:
            argv += ["--config", c]
        for z in self.zflags:
            argv += ["-Z", z]
        argv += list(self.flags)
        for s in self.selectors:
            name, eq, value = s.partition("=")
            argv += [name, value] if eq else [name]
        argv += ["--keep-going", "--message-format=short"]
        if self.lints:
            argv += ["--", *self.lints]
        return argv

    def shown(self) -> str:
        head = f"cd {self.cwd or '.'} && "
        env = " ".join(shlex.quote(e) for e in self.env)
        return head + (f"env {env} " if env else "") + "cargo " + shlex.join(self.cargo())

    def name(self) -> str:
        label = self.packages[0] if self.packages else (
            posixpath.basename(posixpath.dirname(posixpath.join(self.cwd, self.manifest)))
            if self.manifest else (posixpath.basename(self.cwd) or "root"))
        label = re.sub(r"[^A-Za-z0-9_.-]", "_", label)
        if len(self.packages) > 1:
            label += f"-and-{len(self.packages) - 1}"
        crc = zlib.crc32(self.shown().encode())
        return f"{self.kind}:{label}:{crc:08x}"


def compile_reads(name: str, names: frozenset[str]) -> bool:
    """Whether a compile reads the environment variable `name` (see the module docstring)."""
    if name in COMPILE_ENV or name in names:
        return True
    return name.startswith("CARGO_") and not CARGO_ENV_NOT_COMPILE.match(name)


def shape_of(call: Call, names: frozenset[str], base_env: dict[str, str] | None = None
             ) -> Shape | str | None:
    """The shape a call builds; None for a call that builds nothing (`cargo metadata`), or the
    reason it cannot be read."""
    argv = list(call.argv)
    toolchain = None
    if argv and argv[0].startswith("+"):
        toolchain = argv.pop(0)
        if unknowns(toolchain):
            return f"the toolchain {shown(toolchain)} is computed"
    if not argv:
        return "cargo with no subcommand"
    sub = argv.pop(0)
    if unknowns(sub):
        return f"the subcommand {shown(sub)} is computed"
    if sub in READS:
        return None
    if sub not in BUILDS:
        return f"cargo {sub} is not a build this reader maps"
    if call.cwd is None:
        return "the directory it runs in is not given by the text"
    env: dict[str, str] = {}
    for name, value in sorted({**(base_env or {}), **call.exported}.items()):
        if compile_reads(name, names):
            if unknowns(value):
                return f"the exported {name} the compile reads is computed"
            env[name] = value
    for word in call.env:
        if _only_arrays(word):
            return (f"the words of {shown(word)} before cargo are computed, and may set what the "
                    "compile reads")
        name, _, value = word.partition("=")
        if not compile_reads(name, names):
            continue
        if unknowns(value):
            return f"{name}, which the compile reads, is {shown(value)}"
        env[name] = value
    opts = argv
    tail: list[str] = []
    if "--" in opts:
        k = opts.index("--")
        opts, tail = opts[:k], opts[k + 1:]
    s: dict = {"packages": [], "exclude": [], "features": [], "configs": [], "zflags": [],
               "flags": [], "selectors": set(), "manifest": None, "target": None, "profile": None,
               "workspace": False, "no_default": False, "all_features": False}
    filters = sub in ("test", "bench")
    i = 0
    while i < len(opts):
        word = opts[i]
        opt, eq, inline = word.partition("=") if word.startswith("--") else (word, "", "")
        if opt in VALUE_OPTIONS:
            if eq:
                value = inline
            elif i + 1 < len(opts):
                value = opts[i + 1]
                i += 1
            else:
                return f"{opt} has no value"
            if unknowns(value) and opt not in FREE_VALUES:
                return f"the value of {opt} is {shown(value)}"
            if opt in ("-p", "--package"):
                s["packages"].append(value)
            elif opt == "--exclude":
                s["exclude"].append(value)
            elif opt in ("--features", "-F"):
                s["features"] += [f for f in re.split(r"[ ,]+", value) if f]
            elif opt == "--manifest-path":
                s["manifest"] = posixpath.normpath(value) if not value.startswith(ROOT) else value
            elif opt == "--target":
                s["target"] = value
            elif opt == "--profile":
                s["profile"] = value
            elif opt == "--config":
                s["configs"].append(value)
            elif opt == "-Z":
                s["zflags"].append(value)
            elif opt in NAMED_SELECTORS:
                s["selectors"].add(f"{opt}={value}")
            i += 1
            continue
        if word.startswith("-Z") and len(word) > 2:
            s["zflags"].append(word[2:])
        elif word.startswith("-F") and len(word) > 2:
            s["features"] += [f for f in re.split(r"[ ,]+", word[2:]) if f]
        elif word.startswith("-p") and len(word) > 2 and not word.startswith("--"):
            if unknowns(word):
                return f"the package {shown(word[2:])} is computed"
            s["packages"].append(word[2:])
        elif word in SELECTORS:
            s["selectors"].add(word)
        elif word in ("--workspace", "--all"):
            s["workspace"] = True
        elif word == "--no-default-features":
            s["no_default"] = True
        elif word == "--all-features":
            s["all_features"] = True
        elif word in ("--release", "-r"):
            s["profile"] = "release"
        elif word in KEPT_FLAGS or (word == "--no-deps" and sub == "clippy"):
            s["flags"].append(word)
        elif word in FREE_FLAGS or re.fullmatch(r"-j[0-9]+", word):
            pass
        elif word in ("--fix", "--allow-dirty", "--allow-staged", "--allow-no-vcs"):
            return f"cargo {sub} {word} changes the tree"
        elif unknowns(word):
            kinds = {k for k, _ in unknowns(word)}
            if filters and kinds == {"Q"}:
                pass
            else:
                return f"{shown(word)} stands where an option may, and is computed"
        elif word.startswith("-"):
            return f"the option {word} is one this reader does not know"
        elif filters:
            pass
        else:
            return f"cargo {sub} is given the word {word}, which this reader does not know"
        i += 1
    if s["manifest"] and s["manifest"].startswith(ROOT):
        rest = s["manifest"][len(ROOT):].lstrip("/")
        s["manifest"] = posixpath.relpath(rest, call.cwd or ".") if call.cwd else rest
    sel: set[str] = s["selectors"]
    profile = s["profile"]
    kind = "check"
    lints: tuple[str, ...] = ()
    if sub == "clippy":
        kind = "clippy"
        if any(unknowns(t) for t in tail):
            return f"a lint argument of the clippy is computed ({' '.join(shown(t) for t in tail)})"
        lints = tuple(tail)
    elif sub == "rustc" and tail:
        return "cargo rustc hands rustc arguments of its own, which a check does not"
    elif sub == "test":
        if "--doc" in sel:
            sel.discard("--doc")
            sel.add("--lib")
        unit = {x for x in sel if x in ("--lib", "--bins") or x.startswith("--bin=")}
        if not sel:
            sel = {"--tests", "--examples"}
        elif unit and profile is None:
            profile = "test"
        elif unit:
            sel = (sel - unit) | {"--tests"}
    elif sub == "bench":
        sel = sel or {"--benches"}
        profile = profile or "bench"
    elif sub == "doc":
        sel.discard("--doc")
    if "--all-targets" in sel:
        sel = {"--all-targets"}
    return Shape(
        kind=kind, cwd=call.cwd, toolchain=toolchain, manifest=s["manifest"],
        packages=tuple(sorted(set(s["packages"]))), workspace=s["workspace"],
        exclude=tuple(sorted(set(s["exclude"]))), no_default=s["no_default"],
        all_features=s["all_features"], features=tuple(sorted(set(s["features"]))),
        target=s["target"], profile=profile, configs=tuple(s["configs"]), zflags=tuple(s["zflags"]),
        flags=tuple(sorted(set(s["flags"]))), env=tuple(f"{k}={v}" for k, v in sorted(env.items())),
        selectors=tuple(sorted(sel)), lints=lints)


def _covers(clippy: Shape, check: Shape) -> bool:
    """Whether a clippy builds everything a check of the same configuration builds."""
    if clippy.kind != "clippy" or check.kind != "check" or clippy.config_key() != check.config_key():
        return False
    if "--all-targets" in clippy.selectors and check.profile in (None, "test") and clippy.profile is None:
        return True
    return clippy.profile == check.profile and set(check.selectors) <= set(clippy.selectors)


def reduce(found: list[tuple[Shape, str]]) -> dict[Shape, list[str]]:
    """The shapes to run, each with the call sites (`<lane> <where>`) it stands for: one shape
    for calls that build one thing, the targets of checks of one configuration together, and no
    check a clippy covers."""
    by: dict[Shape, list[str]] = {}
    for shape, site in found:
        by.setdefault(shape, [])
        if site not in by[shape]:
            by[shape].append(site)
    merged: dict[tuple, tuple[set, list[str]]] = {}
    out: dict[Shape, list[str]] = {}
    for shape, sites in by.items():
        if shape.kind == "check" and shape.selectors:
            key = (shape.config_key(), shape.profile)
            sel, all_sites = merged.setdefault(key, (set(), []))
            sel.update(shape.selectors)
            all_sites.extend(x for x in sites if x not in all_sites)
            merged[key] = (sel, all_sites)
            continue
        out[shape] = list(sites)
    templates = {(s.config_key(), s.profile): s for s in by if s.kind == "check" and s.selectors}
    for key, (sel, sites) in merged.items():
        chosen = {"--all-targets"} if "--all-targets" in sel else sel
        shape = Shape(**{**templates[key].__dict__, "selectors": tuple(sorted(chosen))})
        out.setdefault(shape, [])
        out[shape].extend(x for x in sites if x not in out[shape])
    clippies = [s for s in out if s.kind == "clippy"]
    for shape in [s for s in out if s.kind == "check"]:
        cover = next((c for c in clippies if _covers(c, shape)), None)
        if cover is not None:
            out[cover].extend(x for x in out.pop(shape) if x not in out[cover])
    return out


def order(shapes: Iterable[Shape]) -> list[Shape]:
    """Each configuration beside those it shares a build with: by directory, toolchain, target,
    environment and profile first, then packages and features."""
    def key(s: Shape) -> tuple:
        return (s.cwd, s.manifest or "", s.toolchain or "", s.target or "", s.env, s.configs,
                s.zflags, s.profile or "", s.packages, s.no_default, s.all_features, s.features,
                s.kind, s.selectors, s.lints)
    return sorted(shapes, key=key)


def workspace_of(tree: Tree, shape: Shape) -> str:
    """The directory of the workspace the shape builds in, whose target directory it takes: the
    nearest directory above its manifest that holds a `Cargo.lock`."""
    start = posixpath.normpath(posixpath.join(shape.cwd or ".", posixpath.dirname(shape.manifest)
                                              if shape.manifest else "."))
    d = "" if start == "." else start
    while True:
        lock = f"{d}/Cargo.lock" if d else "Cargo.lock"
        if lock in tree.entries:
            return d or "."
        if not d:
            return start
        d = posixpath.dirname(d)


def unit(shape: Shape, workspace: str) -> dict:
    argv = ["python3", "scripts/lib/preflight_shapes.py", "run-shape", "--cwd", shape.cwd or "."]
    for e in shape.env:
        argv += ["--env", e]
    return {"name": shape.name(), "argv": argv + ["--", "cargo", *shape.cargo()],
            "exclusive": [f"cargo-target:{workspace}"], "unmeasured_status": [NO_TARGET]}


# -- python programs -----------------------------------------------------------------------------


def python_findings(tree: Tree, runs: list[tuple]) -> list[Unread]:
    """What the python programs a lane runs spawn of cargo builds, read from their code and the
    code of the modules of the tree they import (`lane_digest.python_refs`, in the modes the call
    passes, as `lane_digest` reads a run)."""
    import lane_digest

    out: list[Unread] = []
    seen: set[tuple[str, str]] = set()
    for here, path, code, args in runs:
        text = code if code is not None else tree.text(path)
        if text is None or path.startswith("<python -m"):
            continue
        given: frozenset[str] | None = None
        opts = lane_digest.py_options(text)
        if opts is not None and not any(unknowns(a) for a in args):
            hit: set[str] = set()
            for a in args:
                opt = a.partition("=")[0]
                hit |= {d for o, d in opts.flags.items() if o == opt or (opt.startswith("--") and o.startswith(opt))}
            given = frozenset(hit)
        queue: list[tuple[str, str, frozenset[str] | None, frozenset[str] | None]] = [(path, text, given, None)]
        spawned: dict[str, set[str]] = {}
        done: set[tuple[str, frozenset | None]] = set()
        while queue:
            where, body, modes, used = queue.pop()
            if (where, used) in done:
                continue
            done.add((where, used))
            refs = lane_digest.python_refs(body, modes, used)
            if refs is None:
                spawned.setdefault(where, set()).add("(it does not parse)")
                continue
            for sub, _words in refs.cargo:
                if sub in BUILDS or sub == "?":
                    spawned.setdefault(where, set()).add(sub)
            if refs.runs_lane:
                spawned.setdefault(where, set()).add("(another lane of run-ci.sh)")
            for mod, names in sorted(refs.uses.items()):
                base = posixpath.dirname(where) if not where.startswith("<") else "scripts/lib"
                for cand in (posixpath.join(base, mod + ".py"), f"scripts/lib/{mod}.py"):
                    mtext = tree.text(cand)
                    if mtext is not None:
                        queue.append((cand, mtext, None, names))
                        break
        for where, subs in sorted(spawned.items()):
            key = (path, where)
            if key in seen:
                continue
            seen.add(key)
            through = "" if where == path else f" through {where}"
            out.append(Unread(here, f"{path} spawns cargo {', '.join(sorted(subs))}{through}, "
                                    "which this reader does not derive"))
    return out


# -- the lanes ------------------------------------------------------------------------------------


@dataclass
class Reading:
    """What one lane builds: its shapes with the call site of each, and what was not derived."""

    lane: str
    shapes: list[tuple[Shape, str]] = field(default_factory=list)
    unread: list[Unread] = field(default_factory=list)

    def status(self) -> str:
        if self.unread:
            return "PARTIAL" if self.shapes else "UNDERIVED"
        return "DERIVED" if self.shapes else "NO-BUILD"


Provider = Callable[[Tree, list, str], tuple[list, list]]


def read_lanes(text: str, tree: Tree, *, only: list[str] | None = None,
               pins: dict[str, list] | None = None, providers: dict[str, Provider] | None = None,
               names: frozenset[str] = frozenset(), hosted_env: dict[str, dict[str, str]] | None = None
               ) -> tuple[dict[str, Reading], list[Unread]]:
    """Every lane of the dispatch table `text`, read (see the module docstring). `pins` gives a
    lane the values of variables its text computes, one evaluation each (`PROVIDERS`); a value
    that is an exception says why there are none."""
    import lane_digest

    defs = lane_digest.parse_shell(text)
    dispatch = {m.group(1): m.group(2) for m in runci_plan.DISPATCH.finditer(text)}
    top: list[Unread] = []
    base = Evaluator(defs.funcs, tree, providers=providers)
    try:
        base.run(read_shell(defs.top))
    except ShellSyntax as err:
        top.append(Unread("<top>", f"the code outside the functions does not read: {err}"))
    for call in base.calls:
        top.append(Unread(call.where, "the code outside the lanes runs cargo, in every lane"))
    out: dict[str, Reading] = {}
    for lane in runci_plan.lanes(text):
        if only is not None and lane not in only:
            continue
        fn = dispatch[lane]
        reading = Reading(lane)
        out[lane] = reading
        worlds = (pins or {}).get(lane) or [None]
        python: list[tuple] = []
        for world in worlds:
            if isinstance(world, Exception):
                reading.unread.append(Unread(fn, f"the values of its computed calls: {world}"))
                continue
            ev = base.fork()
            ev.pinned = dict(world or {})
            if fn not in ev.texts:
                reading.unread.append(Unread(fn, "the dispatch table names a function this reader did not find"))
                continue
            ev.call(fn, [], 0)
            for call in ev.calls:
                got = shape_of(call, names, (hosted_env or {}).get(lane))
                if isinstance(got, Shape):
                    reading.shapes.append((got, f"{lane} {call.where}"))
                elif isinstance(got, str):
                    reading.unread.append(Unread(call.where, got))
            for u in ev.unread:
                if (u.where, u.why) not in {(x.where, x.why) for x in reading.unread}:
                    reading.unread.append(u)
            python.extend(r for r in ev.python if r not in python)
        reading.unread.extend(python_findings(tree, python))
    return out, top


# -- what the lanes' own planners say -----------------------------------------------------------

LEGS_GATE = "scripts/lib/nondefault-tests-gate.sh"
FEATURES_GATE = "scripts/lib/nondefault-features-gate.sh"
_LEGS = re.compile(r"(?m)^LEGS=\($(.*?)^\)$", re.S)


def leg_rows(text: str) -> list[tuple[str, str, list[str], str]]:
    """The rows of a `LEGS=( ... )` table: (package, scope, feature tokens, filter), read as
    `nondefault_feature_legs_gate.legs` reads them."""
    m = _LEGS.search(text)
    if m is None:
        raise ValueError(f"no LEGS=( ... ) table in {LEGS_GATE}")
    rows = []
    for line in re.sub(r"\\\n", "", m.group(1)).splitlines():
        row = line.strip()
        if not row.startswith('"'):
            continue
        fields = row[1:row.rindex('"')].split("|")
        if len(fields) < 3:
            raise ValueError(f"a LEGS row of fewer than three fields: {row}")
        tokens = [t for t in re.sub(r"\s", "", fields[2]).split(",") if t]
        rows.append((fields[0].strip(), fields[1].strip(), tokens, re.sub(r"\s", "", fields[3]) if len(fields) > 3 else ""))
    return rows


def legs_provider(tree: Tree, args: list, here: str) -> tuple[list, list]:
    """`nondefault-tests-gate.sh`: one `cargo test` in crates/ per leg it runs (every row with
    `--all-legs` or `--plan`, the `hook` rows with no argument), as its `leg_feature_args` and
    `leg_filter_args` spell it."""
    text = tree.text(LEGS_GATE) or ""
    calls: list[Call] = []
    unread: list[Unread] = []
    mode = args[0] if args else ""
    if mode in ("--list", "--list-legs", "--selftest"):
        return calls, unread
    if mode == "--census":
        unread.append(Unread(here, f"{LEGS_GATE} --census lists every member's tests at its largest "
                                   "feature sets, a build this reader does not derive"))
        return calls, unread
    try:
        rows = leg_rows(text)
    except ValueError as err:
        return calls, [Unread(here, str(err))]
    for n, (pkg, scope, tokens, filt) in enumerate(rows):
        if mode not in ("--all-legs", "--plan") and scope != "hook":
            continue
        argv = ["test", "-p", pkg]
        env = [t[len("@env:"):] for t in tokens if t.startswith("@env:")]
        if "-default" in tokens:
            argv.append("--no-default-features")
        feats = [t for t in tokens if t != "-default" and not t.startswith("@env:")]
        if feats:
            argv += ["--features", ",".join(feats)]
        if filt.startswith("--test="):
            target = test_target(tree, pkg, filt[len("--test="):])
            if target is None:
                unread.append(Unread(f"{here} LEGS row {n}", f"{pkg} has no test file {filt[7:]}"))
                continue
            argv += ["--test", target]
        elif filt.startswith("--test-target="):
            argv += ["--test", filt[len("--test-target="):]]
        calls.append(Call(f"{LEGS_GATE} LEGS row {n}", "crates", env, argv))
    return calls, unread


def clippy_calls(where: str, configs: list[tuple[str, str, list[str]]], zephyr: list[str]) -> list[Call]:
    """The clippy of each (crate, label, cargo arguments) in crates/, with `-D warnings` and the
    Zephyr stand-ins, as Layer C1bf and `nondefault-features-gate.sh` run it."""
    return [Call(f"{where} {crate} ({label})", "crates", list(zephyr),
                 ["clippy", "-p", crate, *args, "--quiet", "--", "-D", "warnings"])
            for crate, label, args in configs]


@dataclass
class Workspace:
    """What the planners of the feature lanes read of the crates workspace, read once."""

    configs: list[tuple[str, str, list[str]]]
    members: list[tuple[str, str]]
    zephyr: list[str]


def read_workspace(root: Path) -> Workspace:
    """The C1bf configurations (`allfeat_clippy_plan.workspace_plan`), the members
    `nondefault-features-gate.sh --list-members` prints and the Zephyr stand-ins
    (`no_allocator_link_gate.ZEPHYR_BUILD_VALUES`). Runs cargo metadata and that script."""
    import allfeat_clippy_plan
    import no_allocator_link_gate

    try:
        listed, _ = allfeat_clippy_plan.workspace_plan(0, 1)
    except (allfeat_clippy_plan.PlanError, SystemExit) as err:
        raise RuntimeError(f"allfeat_clippy_plan.py could not plan: {err}") from err
    done = subprocess.run(["bash", FEATURES_GATE, "--list-members"], cwd=root, capture_output=True,
                          text=True, check=False)
    if done.returncode != 0:
        raise RuntimeError(f"{FEATURES_GATE} --list-members failed: {done.stderr.strip()}")
    members = [tuple(line.split()[:2]) for line in done.stdout.splitlines() if len(line.split()) >= 2]
    zephyr = [f"{k}={v}" for k, v in no_allocator_link_gate.ZEPHYR_BUILD_VALUES]
    return Workspace([(c, l, list(a)) for c, l, a in listed], members, zephyr)


def features_provider(ws: Workspace) -> Provider:
    """`nondefault-features-gate.sh` with no argument: the clippy of every member it derives, at
    the set its tier names (the sets with the Zephyr stand-ins, as the gate gives them)."""
    def provide(tree: Tree, args: list, here: str) -> tuple[list, list]:
        if args:
            return [], []
        by = {}
        for crate, label, a in ws.configs:
            by.setdefault(crate, []).append((crate, label, a))
        calls: list[Call] = []
        unread: list[Unread] = []
        for pkg, mode in ws.members:
            if mode == "excluded":
                continue
            if mode == "sets":
                if pkg not in by:
                    unread.append(Unread(f"{here} {pkg}", "the gate clippies its declared sets, and "
                                         "allfeat_clippy_plan.py gave none for it"))
                calls += clippy_calls(FEATURES_GATE, by.get(pkg, []), ws.zephyr)
            elif mode == "lib-only":
                calls += clippy_calls(FEATURES_GATE, [(pkg, "lib-only", ["--all-features"])], [])
            else:
                calls += clippy_calls(FEATURES_GATE, [(pkg, "all", ["--all-features", "--all-targets"])], [])
        return calls, unread
    return provide


def c1bf_worlds(ws: Workspace) -> list:
    """Layer C1bf's loop over `allfeat_clippy_plan.py plan`: one evaluation per configuration, its
    `crate` and `args` the plan line's and `zephyr_values` the stand-ins."""
    zephyr = tuple(ws.zephyr)
    return [{"crate": [crate], "label": [label], "args": [tuple(args)], "zephyr_values": [zephyr]}
            for crate, label, args in ws.configs]


# -- the plan -----------------------------------------------------------------------------------


@dataclass
class Plan:
    shapes: dict[Shape, list[str]]
    readings: dict[str, Reading]
    top: list[Unread]

    def underived(self) -> list[tuple[str, Unread]]:
        out = [("<top>", u) for u in self.top]
        for lane, r in self.readings.items():
            out += [(lane, u) for u in r.unread]
        return out


def make_plan(readings: dict[str, Reading], top: list[Unread]) -> Plan:
    found = [(s, site) for r in readings.values() for s, site in r.shapes]
    return Plan(reduce(found), readings, top)


def plan_lines(plan: Plan) -> list[str]:
    counts: dict[str, int] = {}
    for r in plan.readings.values():
        counts[r.status()] = counts.get(r.status(), 0) + 1
    out = [f"{SAY} {len(plan.shapes)} shape(s) from {len(plan.readings)} lane(s) of {RUNCI}: "
           + ", ".join(f"{counts.get(k, 0)} {k}" for k in ("DERIVED", "PARTIAL", "UNDERIVED", "NO-BUILD"))]
    for shape in order(plan.shapes):
        lanes = sorted({site.split()[0] for site in plan.shapes[shape]})
        out.append(f"SHAPE {shape.name()}  {shape.shown()}  [{', '.join(lanes)}]")
    for lane, r in plan.readings.items():
        out.append(f"LANE {lane} {r.status()} {len({s for s, _ in r.shapes})} shape(s)")
    for lane, u in plan.underived():
        out.append(f"UNDERIVED {lane} {u.where}: {u.why}")
    return out


def units(plan: Plan, tree: Tree) -> list[dict]:
    return [unit(s, workspace_of(tree, s)) for s in order(plan.shapes)]


def compile_env_names(rs_texts: Iterable[tuple[str, str]]) -> frozenset[str]:
    """The environment variables a compile of the tree reads: every name an `env!` or
    `option_env!` names, and every upper-case string a build script holds (the names it reads,
    directly or through a constant)."""
    names: set[str] = set()
    for path, text in rs_texts:
        names.update(re.findall(r"\b(?:option_)?env!\(\s*\"([A-Za-z_][A-Za-z0-9_]*)\"", text))
        if posixpath.basename(path) == "build.rs":
            names.update(re.findall(r"\"([A-Z][A-Z0-9]*_[A-Z0-9_]+)\"", text))
            names.update(re.findall(r"rerun-if-env-changed=([A-Za-z_][A-Za-z0-9_]*)", text))
    return frozenset(names)


def read_compile_env(root: Path, tree: Tree) -> frozenset[str]:
    """`compile_env_names` of the tree at HEAD: the `env!` lines by one `git grep`, every build
    script whole."""
    done = subprocess.run(["git", "grep", "-h", "-E", r"(option_)?env!\(", "HEAD", "--", "*.rs"],
                          cwd=root, capture_output=True, text=True, check=False)
    if done.returncode not in (0, 1):
        raise RuntimeError(f"git grep failed: {done.stderr.strip()}")
    texts = [("x.rs", done.stdout)]
    texts += [(p, tree.text(p) or "") for p in sorted(tree.entries) if posixpath.basename(p) == "build.rs"]
    return compile_env_names(texts)


def read_plan(root: Path) -> Plan:
    """The plan of the tree at HEAD (runs git, cargo metadata and the planners the lanes use)."""
    from git_tree import GitTree

    tree = GitTree(root, "HEAD")
    text = tree.text(RUNCI)
    if text is None:
        raise RuntimeError(f"{RUNCI} is not in HEAD")
    problems = [f"{RUNCI} defines no function {name} (MACHINE_FUNCTIONS)"
                for name in MACHINE_FUNCTIONS if not re.search(rf"(?m)^{name}\(\) \{{", text)]
    rule = tree.text(TEST_TARGET) or ""
    if "wz_test_args()" not in rule or '"$dir/$name.rs"' not in rule or '/files/"$name".rs' not in rule:
        problems.append(f"{TEST_TARGET} no longer states the two places test_target() reads")
    if problems:
        raise RuntimeError("; ".join(problems))
    names = read_compile_env(root, tree)
    hosted = runci_plan.hosted_runs(runci_plan.read_workflows())
    # A value the runner fills in (`${{ ... }}`) is not the text's to give.
    hosted_env = {lane: {k: (mark("Q", k) if "${{" in v else v) for k, v in h.env.items()}
                  for lane, h in hosted.items()}
    providers: dict[str, Provider] = {LEGS_GATE: legs_provider}
    pins: dict[str, list] = {}
    try:
        ws = read_workspace(root)
        providers[FEATURES_GATE] = features_provider(ws)
        pins["C1bf"] = c1bf_worlds(ws)
    except RuntimeError as err:
        pins["C1bf"] = [err]
    readings, top = read_lanes(text, tree, pins=pins, providers=providers, names=names,
                               hosted_env=hosted_env)
    return make_plan(readings, top)


# -- a unit ------------------------------------------------------------------------------------


def error_markers(text: str) -> re.Pattern[str]:
    """`WZ_BUILD_ERROR_MARKERS` of `build-evidence.sh` as a python pattern: one statement of what
    an error line of a build is."""
    m = re.search(r"(?m)^WZ_BUILD_ERROR_MARKERS='([^']*)'", text)
    if m is None:
        raise ValueError(f"{BUILD_EVIDENCE} states no WZ_BUILD_ERROR_MARKERS")
    return re.compile(m.group(1).replace("[[:space:]]", r"\s"), re.M)


def evidence(output: str, markers: re.Pattern[str]) -> list[str]:
    """What a failed shape prints: its first error lines with their numbers, then its tail, as
    `wz_build_evidence` prints a failed build."""
    lines = output.splitlines()
    first = [f"{n}:{line}" for n, line in enumerate(lines, 1) if markers.search(line)][:FIRST_LINES]
    out = (["  -- the first error line(s) of the build, with their line numbers --", *first] if first
           else ["  -- no line of the build carries an error marker; the tail follows --"])
    out.append(f"  -- the build's last {TAIL_LINES} line(s) --")
    return out + lines[-TAIL_LINES:]


def run_shape(root: Path, cwd: str, env: list[str], argv: list[str]) -> int:
    """One unit: build the shape, say PASS or FAIL; NO_TARGET when the machine has no standard
    library for its target."""
    where = root / cwd
    host: str | None = None

    def resolved(word: str) -> str:
        nonlocal host
        if HOST not in word:
            return word
        if host is None:
            done = subprocess.run(["rustc", "-vV"], cwd=where, capture_output=True, text=True, check=False)
            m = re.search(r"(?m)^host: (\S+)", done.stdout)
            if m is None:
                raise RuntimeError(f"rustc -vV named no host: {done.stderr.strip()}")
            host = m.group(1)
        return word.replace(HOST, host)

    argv = [resolved(w) for w in argv]
    env_words = dict(e.split("=", 1) for e in (resolved(w) for w in env))
    shown_cmd = f"cd {cwd} && " + (" ".join(f"{k}={shlex.quote(v)}" for k, v in env_words.items()) + " "
                                   if env_words else "") + shlex.join(argv)
    if "--target" in argv:
        target = argv[argv.index("--target") + 1]
        if not target.endswith(".json"):
            done = subprocess.run(["rustc", "--print", "target-libdir", "--target", target], cwd=where,
                                  capture_output=True, text=True, check=False)
            libdir = done.stdout.strip()
            if done.returncode != 0 or not libdir or not Path(libdir).is_dir():
                print(f"{SAY} NO-TARGET this machine's toolchain has no standard library for {target}: "
                      f"{shown_cmd}", flush=True)
                return NO_TARGET
    started = time.monotonic()
    done = subprocess.run(argv, cwd=where, env={**os.environ, **env_words}, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True, check=False)
    secs = round(time.monotonic() - started)
    if done.returncode == 0:
        print(f"{SAY} PASS ({secs}s) {shown_cmd}", flush=True)
        return 0
    print(f"{SAY} FAIL (exit {done.returncode}, {secs}s) {shown_cmd}", flush=True)
    markers = error_markers((root / BUILD_EVIDENCE).read_text(encoding="utf-8"))
    print("\n".join(evidence(done.stdout or "", markers)), flush=True)
    return 1


def report(units_text: str, results_text: str) -> tuple[list[str], int]:
    """One line per shape from a `bx --checks --results` file, and the exit: 1 when a shape failed,
    UNMEASURED_EXIT when none failed and one was not measured."""
    rows: dict[str, dict] = {}
    for line in results_text.splitlines():
        if line.strip():
            row = json.loads(line)
            rows[str(row.get("name"))] = row
    lines: list[str] = []
    failed = unmeasured = 0
    for line in units_text.splitlines():
        if not line.strip():
            continue
        u = json.loads(line)
        cmd = shlex.join(u["argv"][u["argv"].index("--") + 1:]) if "--" in u["argv"] else shlex.join(u["argv"])
        row = rows.get(u["name"])
        status = row.get("exit") if row else None
        if isinstance(status, int) and not isinstance(status, bool) and status == 0:
            verdict = "PASS"
        elif isinstance(status, int) and not isinstance(status, bool) and status != NO_TARGET:
            verdict = "FAIL"
            failed += 1
        else:
            verdict = "UNMEASURED"
            unmeasured += 1
        lines.append(f"{verdict:10} {u['name']}  {cmd}")
    lines.sort(key=lambda s: (not s.startswith("FAIL"), not s.startswith("UNMEASURED"), s))
    lines.append(f"{SAY} {len(lines)} shape(s): {failed} FAIL, {unmeasured} UNMEASURED")
    return lines, (1 if failed else (UNMEASURED_EXIT if unmeasured else 0))


# -- the selftest ------------------------------------------------------------------------------

_FIXTURE_RUNCI = r'''#!/usr/bin/env bash
repo_root="$(git rev-parse --show-toplevel 2>/dev/null || true)"
cd "$repo_root" || exit 2
source scripts/lib/test_target.sh
# run_layer X layer_in_a_comment || overall=1
_runci_guarded_test() {
    local label="$1" expect="$2"
    shift 2
    if ! out="$( (cd crates && "$@") 2>&1 | tee /dev/stderr )"; then
        echo "  ${label} FAIL" >&2
        return 1
    fi
}
rust_host_triple() {
    local host
    host="$(rustc -vV | sed -n 's/^host: //p')"
    echo "$host"
}
pico_nostd_args() {
    local host
    host="$(rust_host_triple)" || return 1
    echo "--profile capi-nostd --config .cargo/capi-nostd.toml --target $host"
}
layer_a() {
    local feats="x,y"
    for f in a b; do
        (cd crates && cargo build -p wz-a --features "$f" --quiet) || return 1
    done
    _runci_guarded_test A 1 cargo test -p wz-a --features "$feats" --lib --quiet -- some_filter || return 1
    cat <<'EOF'
cargo build -p not-a-call (a heredoc body)
EOF
    cargo clippy --manifest-path deploy/d/Cargo.toml --target thumbv7m-none-eabi -- -D warnings
    WZ_LIMIT_X=2 _runci_guarded_test A 1 cargo test -p wz-a "${WZ_TEST_ARGS[@]}" --quiet
}
layer_b() {
    local nostd_args
    nostd_args="$(pico_nostd_args)" || return 1
    (cd crates && cargo build -p wz-b $nostd_args --quiet) || return 1
    _b_each() {
        local crate rest
        while read -r crate rest; do
            (cd crates && cargo clippy -p "$crate" --all-targets -- -D warnings) || return 1
        done <<<"$plan"
    }
    _b_each
    wz_test_args wz-a merged_file
    _runci_guarded_test B 1 env WZ_ZENOHD_BIN="$zenohd" cargo test -p wz-a "${WZ_TEST_ARGS[@]}" \
        --features q --quiet || return 1
    case "${mode:-x}" in
        x) bash scripts/lib/x.sh --all ;;
        *) : ;;
    esac
    if [[ "$a" =~ ^(b|c)$ ]]; then :; fi
}
layer_c() {
    echo "  run: cargo test -p nothing-to-see"
    python3 scripts/lib/tool.py --apply
    python3 scripts/lib/tool.py --selftest
}
run_layer A layer_a || overall=1
run_layer B layer_b || overall=1
run_layer C layer_c || overall=1
'''

_FIXTURE_FILES = {
    "scripts/lib/test_target.sh": "wz_test_args() {\n    :\n}\n",
    "scripts/lib/x.sh": (
        "#!/usr/bin/env bash\n"
        "cd \"$(dirname \"$0\")/../../crates\" || exit 1\n"
        "cargo check -p wz-x --all-targets\n"
        "cargo metadata --no-deps --format-version 1 >/dev/null\n"
    ),
    "scripts/lib/tool.py": (
        "import argparse\nimport subprocess\n\n\n"
        "def build():\n    subprocess.run([\"cargo\", \"build\", \"-p\", \"wz-t\"], check=True)\n\n\n"
        "def main():\n    ap = argparse.ArgumentParser()\n"
        "    ap.add_argument(\"--apply\", action=\"store_true\")\n"
        "    ap.add_argument(\"--selftest\", action=\"store_true\")\n"
        "    args = ap.parse_args()\n    if args.apply:\n        build()\n\n\nmain()\n"
    ),
    "crates/Cargo.lock": "",
    "crates/wz-a/tests/it/files/merged_file.rs": "",
    "crates/wz-a/tests/own.rs": "",
}


def selftest() -> int:
    cases = 0

    def expect(name: str, ok: bool, detail: object = "") -> None:
        nonlocal cases
        if not ok:
            raise AssertionError(f"preflight_shapes selftest: {name}: {detail}")
        cases += 1

    # The lexer: a heredoc body, a comment, a conditional, a case arm and a nested function are
    # read as bash reads them.
    items = read_shell(
        "a=1 # c\nf() {\n  g() { cargo build; }\n  (cd x && y \"$(z)\")\n}\n"
        "cat <<EOF\ncargo test\nEOF\n[[ $a =~ ^(1|2)$ ]] && echo ok\n"
        "case $a in\n  1|2) echo one ;;\n  *) echo other ;;\nesac\nxs=(a \"b c\")\n")
    heads = [it.words[0] if isinstance(it, Cmd) else (it.name if isinstance(it, Func) else it) for it in items]
    expect("lexer items", heads == ["a=1", "f", "cat", "[[ $a =~ ^(1|2)$ ]]", "echo", "echo", "echo",
                                    "xs=(a \"b c\")"], heads)
    inner = items[1].body
    expect("nested function and subshell", isinstance(inner[0], Func) and inner[1] == "(" and
           inner[-1] == ")", inner)
    try:
        read_shell("f() {\n echo 'unclosed\n}\n")
    except ShellSyntax:
        cases += 1
    else:
        raise AssertionError("an unclosed quote was read")

    tree = DictTree({**_FIXTURE_FILES, RUNCI: _FIXTURE_RUNCI})
    names = frozenset({"WZ_LIMIT_X"})
    readings, top = read_lanes(_FIXTURE_RUNCI, tree, names=names, providers={})
    expect("lanes in the table's order, a commented line none", list(readings) == ["A", "B", "C"], list(readings))
    expect("no top finding", top == [], top)

    a = readings["A"]
    shown_a = sorted(s.shown() for s, _ in a.shapes)
    want_a = sorted([
        "cd crates && cargo check -p wz-a --features a --keep-going --message-format=short",
        "cd crates && cargo check -p wz-a --features b --keep-going --message-format=short",
        "cd crates && cargo check -p wz-a --features x,y --profile test --lib --keep-going "
        "--message-format=short",
        "cd . && cargo clippy --manifest-path deploy/d/Cargo.toml --target thumbv7m-none-eabi "
        "--keep-going --message-format=short -- -D warnings",
    ])
    expect("lane A: a for, a wrapper's directory, a filter left out, a clippy's lints", shown_a == want_a,
           shown_a)
    expect("lane A: an unset WZ_TEST_ARGS where an option may stand is said", a.status() == "PARTIAL"
           and any("WZ_TEST_ARGS" in u.why for u in a.unread), [u.why for u in a.unread])

    b = readings["B"]
    shown_b = sorted(s.shown() for s, _ in b.shapes)
    want_b = sorted([
        "cd crates && cargo check -p wz-b --target '{host}' --profile capi-nostd --config "
        ".cargo/capi-nostd.toml --keep-going --message-format=short",
        "cd crates && cargo check -p wz-a --features q --test it --keep-going --message-format=short",
        "cd crates && cargo check -p wz-x --all-targets --keep-going --message-format=short",
    ])
    expect("lane B: an echoed function, the machine's host, a merged test file, a script it runs",
           shown_b == want_b, shown_b)
    expect("lane B: the clippy whose crate a `read` gives is said", b.status() == "PARTIAL" and
           any("crate" in u.why for u in b.unread), [(u.where, u.why) for u in b.unread])
    c = readings["C"]
    expect("lane C: an echo is no call, a python mode that spawns cargo is said once",
           c.status() == "UNDERIVED" and len(c.unread) == 1 and "tool.py spawns cargo build" in c.unread[0].why,
           [(u.where, u.why) for u in c.unread])

    # A value given to a computed call, one evaluation a value, as a lane's own planner gives it.
    pinned, _ = read_lanes(_FIXTURE_RUNCI, tree, only=["B"], names=names, providers={},
                           pins={"B": [{"crate": ["wz-c"]}, {"crate": ["wz-d"]}]})
    got = sorted(s.shown() for s, _ in pinned["B"].shapes if s.kind == "clippy")
    expect("pinned values", got == [
        f"cd crates && cargo clippy -p {c} --all-targets --keep-going --message-format=short -- -D warnings"
        for c in ("wz-c", "wz-d")], got)
    expect("pinned values leave nothing unread", not any("crate" in u.why for u in pinned["B"].unread),
           [u.why for u in pinned["B"].unread])
    refused, _ = read_lanes(_FIXTURE_RUNCI, tree, only=["C"], providers={},
                            pins={"C": [RuntimeError("no plan")]})
    expect("a planner that fails is said", any("no plan" in u.why for u in refused["C"].unread),
           [u.why for u in refused["C"].unread])

    def call(argv: list[str], env: list[str] | None = None, cwd: str | None = "crates") -> object:
        return shape_of(Call("t:1", cwd, env or [], argv), names)

    expect("a read builds nothing", call(["metadata", "--no-deps"]) is None)
    expect("an unknown option is said", isinstance(call(["build", "--frobnicate"]), str))
    expect("cargo fix changes the tree", isinstance(call(["clippy", "--fix"]), str))
    expect("no directory", isinstance(call(["build", "-p", "x"], cwd=None), str))
    s = call(["test", "-pwz-a", "-F", "b a", "-j8", "--jobs", "8", "--target-dir",
              mark("Q", "dir"), "--", "--ignored"])
    expect("short forms and free values", isinstance(s, Shape) and s.packages == ("wz-a",) and
           s.features == ("a", "b") and s.selectors == ("--examples", "--tests"), s)
    s = call(["test", "-p", "x", "--release", "--lib"])
    expect("a release unit test is checked with its test targets", isinstance(s, Shape) and
           s.profile == "release" and s.selectors == ("--tests",), s)
    expect("an environment the test reads is no part of a shape",
           call(["build", "-p", "x"], env=["WZ_ZENOHD_BIN=" + mark("Q", "zenohd")]) ==
           call(["build", "-p", "x"]))
    expect("an environment the compile reads is",
           isinstance(call(["build", "-p", "x"], env=["WZ_LIMIT_X=" + mark("Q", "n")]), str) and
           call(["build", "-p", "x"], env=["WZ_LIMIT_X=3"]).env == ("WZ_LIMIT_X=3",))
    expect("a computed array before the program may set what the compile reads",
           isinstance(call(["build", "-p", "x"], env=[mark("A", "wrap")]), str))
    expect("a computed word where an option may stand",
           isinstance(call(["build", "-p", "x", mark("S", "args")]), str))

    clip = call(["clippy", "-p", "x", "--all-targets", "--", "-D", "warnings"])
    t1 = call(["test", "-p", "x", "--test", "one"])
    t2 = call(["test", "-p", "x", "--test", "two"])
    other = call(["test", "-p", "y", "--test", "one"])
    reduced = reduce([(clip, "L1"), (t1, "L2"), (t2, "L3"), (other, "L4"), (other, "L5")])
    expect("a clippy of the configuration covers its checks; checks of one configuration are one",
           sorted((s.kind, s.packages, s.selectors) for s in reduced) ==
           [("check", ("y",), ("--test=one",)), ("clippy", ("x",), ("--all-targets",))], reduced)
    expect("the covered checks' sites go to the clippy", sorted(reduced[clip]) == ["L1", "L2", "L3"],
           reduced[clip])
    merged = reduce([(t1, "L2"), (call(["test", "-p", "x", "--test", "two"]), "L3")])
    expect("targets of one configuration merge", [s.selectors for s in merged] == [("--test=one", "--test=two")],
           merged)

    u = unit(clip, workspace_of(tree, clip))
    expect("a unit", u["exclusive"] == ["cargo-target:crates"] and u["unmeasured_status"] == [NO_TARGET]
           and u["argv"][:6] == ["python3", "scripts/lib/preflight_shapes.py", "run-shape", "--cwd", "crates", "--"]
           and re.fullmatch(r"clippy:x:[0-9a-f]{8}", u["name"]), u)
    expect("a name is a function of the command", clip.name() == call(
        ["clippy", "--all-targets", "-p", "x", "--", "-D", "warnings"]).name())

    legs_text = ('LEGS=(\n    # a comment\n    "wz-a|hook|f1, f2|--test=own"\n'
                 '    "wz-a|lane|-default,@env:WZ_K=v,g|--test-target=it"\n    "wz-b|lane|h|mod::"\n)\n')
    legs_tree = DictTree({**_FIXTURE_FILES, LEGS_GATE: legs_text})
    calls, unread = legs_provider(legs_tree, ["--all-legs"], "here")
    expect("LEGS rows as the gate spells them", [(c.env, c.argv) for c in calls] == [
        ([], ["test", "-p", "wz-a", "--features", "f1,f2", "--test", "own"]),
        (["WZ_K=v"], ["test", "-p", "wz-a", "--no-default-features", "--features", "g", "--test", "it"]),
        ([], ["test", "-p", "wz-b", "--features", "h"]),
    ] and unread == [], (calls, unread))
    calls, _ = legs_provider(legs_tree, [], "here")
    expect("with no argument, the hook rows", len(calls) == 1)
    _, unread = legs_provider(legs_tree, ["--census"], "here")
    expect("the census is said", len(unread) == 1)
    feats = features_provider(Workspace([("p", "all", ["--all-targets", "--all-features"]),
                                         ("q", "tokio", ["--lib", "--features", "t"])],
                                        [("p", "all-targets"), ("q", "sets"), ("w", "excluded")], ["Z=1"]))
    calls, _ = feats(tree, [], "here")
    expect("the features gate's members at their tiers", [(c.env, c.argv[:4]) for c in calls] == [
        ([], ["clippy", "-p", "p", "--all-features"]), (["Z=1"], ["clippy", "-p", "q", "--lib"])], calls)

    expect("compile environment names", compile_env_names([
        ("a/src/x.rs", 'const N: &str = match option_env!("WZ_N") { _ => "" }; env!( "WZ_M");'),
        ("a/build.rs", 'const K: &str = "WZ_K"; println!("cargo:rerun-if-env-changed=OTHER");'),
        ("a/src/y.rs", 'std::env::var("WZ_RUNTIME_ONLY")'),
    ]) == {"WZ_N", "WZ_M", "WZ_K", "OTHER"})

    markers = error_markers("WZ_BUILD_ERROR_MARKERS='^error(\\[E[0-9]+\\])?:|^[[:space:]]*error:'\n")
    shown_ev = evidence("a\nerror[E0308]: mismatched\nb\n   error: aborting\n", markers)
    expect("first error lines, then the tail", shown_ev[1:3] == ["2:error[E0308]: mismatched", "4:   error: aborting"],
           shown_ev)
    lines, rc = report(json.dumps(u) + "\n" + json.dumps(unit(t1, "crates")) + "\n",
                       json.dumps({"name": u["name"], "exit": 0}) + "\n" + json.dumps({"name": t1.name(), "exit": 101}))
    expect("a report puts a failure first", rc == 1 and lines[0].startswith("FAIL") and lines[1].startswith("PASS"), lines)
    lines, rc = report(json.dumps(u) + "\n", "")
    expect("a unit with no result is not measured", rc == UNMEASURED_EXIT and lines[0].startswith("UNMEASURED"), lines)
    print(f"preflight_shapes selftest: {cases} cases pass")
    return 0


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if args == ["--selftest"]:
        return selftest()
    root = HERE.parents[1]
    if args[:1] == ["run-shape"]:
        # Read by hand: the command after `--` holds a `--` of its own (a clippy's lints).
        cwd, env, i = ".", [], 1
        while i < len(args) and args[i] != "--":
            if args[i] in ("--cwd", "--env") and i + 1 < len(args):
                if args[i] == "--cwd":
                    cwd = args[i + 1]
                else:
                    env.append(args[i + 1])
                i += 2
                continue
            print(f"{SAY} run-shape takes --cwd D, --env K=V and -- cargo ..., and was given {args[i]}",
                  file=sys.stderr)
            return 2
        command = args[i + 1:]
        if not command or command[0] != "cargo":
            print(f"{SAY} run-shape runs a cargo command, and was given {command}", file=sys.stderr)
            return 2
        return run_shape(root, cwd, env, command)
    ap = argparse.ArgumentParser(description="the cargo build shapes of the lanes (see the docstring)")
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("plan")
    sub.add_parser("units")
    sub.add_parser("check")
    rp = sub.add_parser("report")
    rp.add_argument("--units", required=True)
    rp.add_argument("--results", required=True)
    ns = ap.parse_args(args)
    if ns.cmd == "report":
        lines, rc = report(Path(ns.units).read_text(encoding="utf-8"),
                           Path(ns.results).read_text(encoding="utf-8") if Path(ns.results).is_file() else "")
        print("\n".join(lines))
        return rc
    try:
        plan = read_plan(root)
    except (RuntimeError, ValueError, OSError) as err:
        print(f"{SAY} no plan: {err}", file=sys.stderr)
        return 2
    if ns.cmd == "units":
        from git_tree import GitTree

        for u in units(plan, GitTree(root, "HEAD")):
            print(json.dumps(u, separators=(",", ":")))
        return 0
    lines = plan_lines(plan)
    if ns.cmd == "check":
        lines = [line for line in lines if not line.startswith(("SHAPE ", "LANE "))]
    print("\n".join(lines))
    if ns.cmd == "check" and plan.underived():
        print(f"{SAY} FAIL -- {len(plan.underived())} part(s) of the lanes are not derived (above)",
              file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
