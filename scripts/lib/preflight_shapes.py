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

  * a variable bound to literal words (`x=a`, `local -a xs=(a b)`, `xs+=(c)`) holds them, and an
    element whose index the text computes (`${xs[next]}`) is any of them; `read` and `mapfile`
    hold what they read when the text gives it (a here-string, `< <(cmd)` of a command whose output
    it has, `printf`'s with its format applied; `read` splits it at `IFS`), and every other binding
    makes the variable unknown;
  * a `for` over words the text gives, and a `while read` of lines it gives, is read once an
    iteration (at most `MAX_ITERATIONS`), so the values its variables take together stay together:
    `while IFS=$'\\t' read -r name feats` builds each name with its own features, not every name
    with every feature. Any other loop is read once, every value its variable takes at once;
  * a variable no text binds is unset where the lane runs, under the environment of its hosted job:
    `${X:-d}` is `d` and `${X:+w}` is empty;
  * `$(python3 x.py ...)` of a program of the tree, and `$(bash scripts/wz-verify.sh <gate> ...)`
    of a gate (`lane_digest.gate_reads` keys it), with words the text gives, is what it prints:
    the plan runs it (`Queries`, in the root, the root's path read back as the root), as
    `pico_tokio_args` and the footprint lane's `RUSTFLAGS` read `wz_config.py` and
    `build_normalization.py`;
  * a call of a function the dispatch script defines is followed into its body when that body
    builds; a function that runs its arguments (`"$@"`, as `_runci_guarded_test` does inside its
    `cd crates`) is read for the directory it runs them in; `$(f ...)` of a function that echoes
    is the words it echoes;
  * `cd` moves the directory of the calls after it, and a subshell's `cd` ends with the subshell;
  * the repository root's variables are the root, `rust_host_triple` is the machine's host (the
    unit resolves it where it runs, `{host}`), and `wz_test_args` (`scripts/lib/test_target.sh`)
    is the target its file is in, read from the tree by the rule that file states.

A test this reader decides (`[[ -z w ]]`, `-n`, `==`, `!=`, `-f` of a file the tree holds, of
values it has) decides its `if`, `elif` and `else`, the command or `{ ...; }` behind an `&&` or
`||`, and a `return` or `exit` it reaches for certain ends the function. Any other branch is read
as if both arms ran, which is what a gate that runs either arm on some machine asks of the compiler;
a variable bound in such an arm decides no test. A call in the first arm of an `if` whose arm fails
the lane is one the lane wants to fail (a lane that proves a combination is refused): it is said as
NEGATIVE and makes no shape. The code outside the lanes runs before each, every function it calls
followed.

A value the text does not give stops a call only where it decides the build: a package, a feature,
the target, the profile, a `--config`, the directory, a lint argument, or a variable of the
environment the compile reads (`RUSTFLAGS`, `CARGO_*`, a name an `env!` or `option_env!` of the tree
names, or one a build script names). A test filter, a target directory, a label and a variable only
the test reads may be anything; a `--test` (`--bin`, `--example`, `--bench`) the text computes is
checked as every target of its kind, and `RUSTFLAGS` is read without its `--remap-path-prefix`
maps, which move no compile.

## What is not derived is said

A call the reader cannot read, a flag it does not know, and a script a lane runs that runs cargo
itself (`lane_digest.analyse` names every script a lane runs) are UNDERIVED, each with its lane and
its reason. A python program of the tree states its own builds instead: one that declares
`--print-cargo-argv` (the option, spelled in its source) prints, given the words the lane passes
and that option, one JSON object `{"cwd", "env", "argv"}` a line for each cargo command that run
makes, and runs none; each is a call of the lane (`Evaluator.printed_cargo`). A word the text does
not give is passed as `@UNKNOWN@`, and the program refuses a run whose builds such a word decides
(a directory `mktemp` made, where a run writes, decides none); a run it refuses, or one it cannot
be asked about, is read from its code. A lane is DERIVED (every build it makes is a shape), PARTIAL,
UNDERIVED, or NO-BUILD (it makes none). `plan` prints every shape and every UNDERIVED line; `check` fails while one is left. A
lane whose builds a planner of its own decides is read through that planner (`PROVIDERS`): the LEGS
rows of `nondefault-tests-gate.sh`, and the configurations the `allfeat_clippy_plan` gate gives Layer C1bf.

    preflight_shapes.py plan [--lanes L,M] [--history H]
                                            the shapes, each lane's reading, the programs run, the
                                            NEGATIVE and UNDERIVED lines; with H, the time the
                                            shapes are expected to take, by workspace (TIME lines)
    preflight_shapes.py units [--lanes L,M] the plan of [checks.preflight] (JSON Lines, bx reads it)
    preflight_shapes.py check [--lanes L,M] the plan; exit 1 while a lane is PARTIAL or UNDERIVED
    preflight_shapes.py report --units U --results R
                                            one line a shape from bx's results, a failure first
    preflight_shapes.py record --results R --history H
                                            append each shape's seconds of that run to H, the
                                            machine-local history `plan --history` reads
    preflight_shapes.py --selftest

A unit runs `scripts/lib/shape_runner.py` (one shape: PASS, or FAIL with its first error lines),
a program of its own so that the blob in every shape's key is the run's and not this reader's. With
`units --keys-out`, each unit hands the runner its key's listing (`--inputs`, `audit_word`), and
the runner checks a pass against what the build read (its dep-info): a read the key leaves out is
UNSOUND, a red, and no pass is kept under that key.

Exit: 0 done; 1 a shape failed, or (check) a lane is not derived; 2 usage, or no plan could be made;
3 (report) no shape failed and one was not measured.
"""

from __future__ import annotations

import argparse
import fnmatch
import hashlib
import itertools
import json
import os
import posixpath
import re
import shlex
import subprocess
import sys
import tempfile
import time
import zlib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Iterable, Protocol

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
import runci_plan  # noqa: E402  (a sibling: the dispatch table, read one way)
import shape_runner  # noqa: E402  (the run a unit makes)
from shape_runner import HOST, NO_TARGET, ROOT, SAY, UNAUDITED, UNSOUND  # noqa: E402
import plan_store  # noqa: E402
import row_table  # noqa: E402

RUNCI = "scripts/run-ci.sh"
#: The file that states how `wz_test_args` finds a test file's target.
TEST_TARGET = "scripts/lib/test_target.sh"
#: The names a lane's text gives the repository root: they hold the root whatever the text binds.
ROOT_NAMES = frozenset({"repo_root", "REPO_ROOT", "ROOT", "REPO", "root", "repo", "_wz_tt_root"})
#: The program a unit runs (`shape_runner.py`), whose blob is in every shape's key.
RUNNER = "scripts/lib/shape_runner.py"
#: The words that start it. Isolated (`-I`): python looks for no package of the account's own, a read
#: outside the unit's inputs, for which bx keeps no pass of it.
RUN = ("python3", "-I", RUNNER)
#: The exits of a unit that measured nothing: no standard library for its target, or reads that
#: could not be read (`shape_runner.UNAUDITED`).
UNMEASURED_STATUSES = (NO_TARGET, UNAUDITED)
#: Functions of the dispatch script whose output is a fact of the machine a unit runs on, not of
#: the text. A plan is refused while neither the script nor a file it sources defines one of them
#: (`machine_function_problems`).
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
#: The longest a program the plan runs for a value a lane captures may take (`Queries`).
QUERY_SECONDS = 120
#: The mode a python program of the tree declares, by spelling it, when it prints the cargo
#: commands a run of it makes, one JSON object `{"cwd", "env", "argv"}` a line, and runs none
#: (`Evaluator.printed_cargo`).
PRINT_CARGO_ARGV = "--print-cargo-argv"
#: What such a program is given for a word the text does not give (a directory `mktemp` made): it
#: refuses a run whose builds the word decides, so a word that only names where a run writes does
#: not keep its builds from being read.
UNKNOWN_WORD = "@UNKNOWN@"
#: At most this many iterations of a loop are read one at a time (`Evaluator.replay`); a longer
#: one is read once, every value at once.
MAX_ITERATIONS = 128
#: How deep a function call is followed.
MAX_DEPTH = 8
#: The exit of `report` when no shape failed and one was not measured (2 is a usage error's).
UNMEASURED_EXIT = 3
#: bx's grammar for a unit's name and for each of its `exclusive` keys: `is_unit_name` of bx's
#: crates/bx-fleet/src/declaration.rs (release 39e27728), which `check_unit` of its plan-line
#: reader (crates/bx-fleet/src/checks.rs) applies to both. A line that breaks it is not a refused
#: unit but a refused plan: bx runs none of the shapes.
BX_NAME = re.compile(r"[A-Za-z0-9_.:-]{1,128}")
#: The prefix of the key of a workspace's target directory, and of one keyed by its digest.
TARGET_KEY = "cargo-target:"
TARGET_KEY_DIGEST = "cargo-target-sha256:"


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
    """One simple command: its words as written (quotes kept), the line it starts on, whether it
    writes to stderr, what it reads, and what decides that it runs."""

    words: list[str]
    line: int
    to_stderr: bool = False
    #: the word of a here-string (`<<< word`), as written
    stdin: str | None = None
    #: the command of a process substitution it reads (`< <(cmd)`)
    feed: str | None = None
    #: the operator before it in its list (`&&`, `||`, `|`), "" at the start of one
    after: str = ""
    #: whether something before it decides that it runs (an `&&`, an `||`, a group behind one)
    guarded: bool = False


@dataclass
class Func:
    """A function defined in a text: its name, its body read, and the body's text."""

    name: str
    body: list
    text: str


@dataclass
class Block:
    """Where a `{ ...; }` group (`kind` "group", closed by the item "}") or a `case` (closed by
    "esac") opens, and the operator before it."""

    kind: str
    after: str = ""


#: A read text is a list of `Cmd`, `Func`, `Block`, the subshell markers "(" and ")" and the
#: ends of blocks "}" and "esac".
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
        stdin: str | None = None
        feed: str | None = None
        #: the operator before the command being read, in its list
        after = ""
        #: the `case` statements open here: whether a pattern comes next
        cases: list[bool] = []
        #: the `{ ...; }` groups open here, each with whether an `&&` or `||` decides that it runs
        groups: list[bool] = []

        def end_word() -> None:
            nonlocal word, words
            if word is not None:
                words.append("".join(word))
                word = None
                if len(words) == 3 and words[0] == "case" and words[2] == "in":
                    words = []
                    cases.append(True)
                    items.append(Block("case", after))
                elif words == ["esac"] and cases:
                    # The last arm may end without `;;`.
                    words = []
                    cases.pop()
                    items.append("esac")

        def end_cmd() -> None:
            nonlocal words, stderr, stdin, feed
            end_word()
            if words:
                items.append(Cmd(words, self.line(start), stderr, stdin, feed, after,
                                 after in ("&&", "||") or any(groups)))
            words = []
            stderr = False
            stdin = None
            feed = None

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
                    items.append("esac")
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
                after = ""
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
                after = ""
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
                    groups.pop()
                    items.append("}")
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
                    end_cmd()
                    items.append(Block("group", after))
                    groups.append(after in ("&&", "||") or any(groups))
                    after = ""
                    i += 1
                    start = i
                    continue
            # A name right before `()` is a function's (`f() {`), not a word that goes on.
            if c == "(" and word is not None and _NAME.fullmatch("".join(word)) and \
                    (not words or words == ["function"]) and _FUNC_PARENS.match(self.s, i):
                end_word()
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
            # An operator ends the word before it as it ends the command (`for x in a b; do`).
            if c in "&|;" and not self.s.startswith("&>", i):
                op = next(o for o in _OPS if self.s.startswith(o, i))
                end_cmd()
                if cases and op in (";;", ";&", ";;&"):
                    cases[-1] = True
                after = op if op in ("&&", "||", "|", "|&") else ""
                i += len(op)
                start = i
                continue
            if c in "<>&" and (word is None or c in "<>"):
                digits = "".join(word) if word is not None else ""
                if word is not None and not digits.isdigit():
                    # `cmd>file`: the word before the operator is a word of the command.
                    end_word()
                    digits = ""
                if c == "<" and self.s.startswith("<<<", i):
                    word = None
                    j = i + 3
                    while j < self.n and self.s[j] in " \t":
                        j += 1
                    i = self.skip_word(j)
                    stdin = self.s[j:i]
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
                m = _REDIRECT.match(self.s, i)
                if m and m.group(0):
                    word = None
                    op = m.group(0)
                    i = m.end()
                    if op in (">&2", "1>&2") or (digits in ("", "1") and op == ">&2"):
                        stderr = True
                    if not m.group(1):
                        j = i
                        while j < self.n and self.s[j] in " \t":
                            j += 1
                        if op == "<" and self.s.startswith("<(", j):
                            # `< <(cmd)`: what the command reads is what `cmd` prints.
                            end = self.parens(j + 1)
                            feed = self.s[j + 2:end - 1]
                            i = end
                        else:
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


#: The items of each shell text read in this process, or why it does not read. A plan reads the
#: same sourced files, scripts and substitutions once for every lane and every evaluation of one,
#: and nothing changes a text's items once they are read.
_SHELL_ITEMS: dict[str, list | ShellSyntax] = {}
#: How many texts the lexer read, and how many reads `_SHELL_ITEMS` answered.
SHELL_READS = {"lexed": 0, "remembered": 0}


def read_shell(text: str) -> list:
    """The items of a shell text (see `Cmd`); ShellSyntax where it cannot be split."""
    got = _SHELL_ITEMS.get(text)
    if got is None:
        SHELL_READS["lexed"] += 1
        try:
            got, _ = _Lexer(text).read(0, None)
        except ShellSyntax as err:
            got = err
        _SHELL_ITEMS[text] = got
    else:
        SHELL_READS["remembered"] += 1
    if isinstance(got, ShellSyntax):
        raise ShellSyntax(*got.args)
    return got


# -- values ------------------------------------------------------------------------------------


@dataclass(frozen=True)
class Unknown:
    """A value the text does not give: what it is called, whether it is a list of words, and
    whether it is a variable the text never binds (unset where the lane runs it)."""

    name: str
    array: bool = False
    unset: bool = False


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
    #: a build the lane wants to fail (`_then_fails`): no shape compiles it
    negative: bool = False


@dataclass
class Unread:
    """A part of a lane this reader does not turn into shapes, and why."""

    where: str
    why: str


@dataclass
class Frame:
    vars: dict[str, Value]
    exported: set[str] = field(default_factory=set)
    #: how many commands were being read when the frame was made (`Evaluator.sure`)
    level: int = 0
    #: the names assigned where this reader does not know that the assignment runs: their value
    #: is one of the values they may have, and no test is decided on it
    doubtful: set[str] = field(default_factory=set)

    def copy(self) -> "Frame":
        return Frame(dict(self.vars), set(self.exported), self.level, set(self.doubtful))


class _Return(Exception):
    """A `return` or `exit` every decision before it reaches: the rest of the body does not run."""


def _or3(a: bool | None, b: bool | None) -> bool | None:
    if a is True or b is True:
        return True
    return False if a is False and b is False else None


def _not3(a: bool | None) -> bool | None:
    return None if a is None else not a


@dataclass
class _Block:
    """An open `if`, group or `case` as the walk reads it: whether the code around it runs
    (`parent`) and does for certain (`sure`), and whether the part being read runs (`arm`: True,
    False, None when this reader does not decide it)."""

    kind: str
    parent: bool
    sure: bool
    arm: bool | None = None
    #: an `if`: "cond" while its test is read, "arm" in an arm
    phase: str = ""
    cond: bool | None = None
    #: an `if`: whether an arm before the one being read ran
    taken: bool | None = False
    #: the walk's `negative` before the `if`, given back at its `then` and `fi`
    negative: bool = False

    def live(self) -> bool:
        if not self.parent:
            return False
        if self.phase == "cond":
            return self.taken is not True
        return self.arm is not False

    def certain(self) -> bool:
        return self.sure and self.live() and (self.arm is True if self.phase != "cond" else self.taken is False)

    def open_arm(self) -> None:
        self.arm = False if self.taken is True else (self.cond if self.taken is False else
                                                      (False if self.cond is False else None))
        self.phase = "arm"

    def next_condition(self) -> None:
        self.taken = _or3(self.taken, self.arm)
        self.cond = None
        self.phase = "cond"

    def else_arm(self) -> None:
        self.taken = _or3(self.taken, self.arm)
        self.arm = _not3(self.taken)
        self.phase = "arm"


_FAILS = re.compile(r"^[A-Za-z_]*fail[A-Za-z_]*(=1|\+=\()", re.I)


def _then_fails(items: list, k: int) -> bool:
    """Whether the first arm of the `if` at `items[k]` fails the lane (sets a `fail` variable,
    adds to a list of failures, or returns or exits non-zero): the success of its test is then
    what the lane refuses."""
    depth = 0
    in_arm = False
    for item in items[k + 1:]:
        if not isinstance(item, Cmd):
            continue
        if not in_arm and depth == 0 and item.after in ("|", "|&"):
            # The test is a pipeline's last command (`cargo ... | grep -q`), not the build.
            return False
        words = list(item.words)
        while words and words[0] in KEYWORDS:
            head = words.pop(0)
            if head == "if":
                depth += 1
            elif head == "fi":
                if depth == 0:
                    return False
                depth -= 1
            elif depth == 0 and head == "then":
                in_arm = True
            elif depth == 0 and head in ("elif", "else"):
                return False
        if in_arm and depth == 0 and words:
            if _FAILS.match(words[0]):
                return True
            if words[0] in ("return", "exit") and len(words) > 1 and re.fullmatch(r"[1-9][0-9]*", words[1]):
                return True
    return False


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
        #: the test of the last command, when it was one this reader decides
        self.last_test: bool | None = None
        #: whether the calls being read are ones the lane wants to fail (`_then_fails`)
        self.negative = False
        #: runs a python program of the tree whose output a lane captures (`Queries`); None reads
        #: none
        self.query: Callable[[str, list[str], list[str], str], str | int] | None = None
        #: whether every function the text calls is followed (the code outside the lanes), not only
        #: those that build or whose output is captured
        self.follow = False
        #: for each command being read, outermost first, whether it runs for certain where the
        #: walk that reads it runs (`command`)
        self.sure: list[bool] = []
        #: how many loop bodies read once an iteration (`replay`) are open: a `return` in one
        #: ends nothing, since the reader does not know which iteration reaches it
        self.no_return = 0

    def fork(self) -> "Evaluator":
        """A copy that starts where this one stands: its globals, functions and directory."""
        ev = Evaluator(self.texts, self.tree, self.primitives_for_scripts, self.providers)
        ev.query = self.query
        ev.read = self.read
        ev.local = dict(self.local)
        ev.frames = [self.frames[0].copy()]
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
        return [Unknown(name, unset=True)]

    def doubtful(self, name: str) -> bool:
        """Whether the value of `name` was given where this reader does not know that it runs."""
        frame = next((f for f in reversed(self.frames) if name in f.vars), None)
        return frame is not None and name in frame.doubtful

    def assign(self, name: str, value: Value, local: bool = False, export: bool = False) -> None:
        if name in ROOT_NAMES or name in self.pinned:
            return
        target = self.frames[-1] if local else next(
            (f for f in reversed(self.frames) if name in f.vars), self.frames[0])
        target.vars[name] = value
        if all(self.sure[target.level:]):
            target.doubtful.discard(name)
        else:
            target.doubtful.add(name)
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
        m = re.fullmatch(r"([A-Za-z_][A-Za-z0-9_]*|[0-9@*])(\[([^\]]*)\])?(.*)", body, re.S)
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
        elif index not in ("@", "*"):
            # An element the text computes the index of (`${xs[next]}`) is any of them: each
            # is a value the command may be given, one form each.
            picked: list = []
            for b in base:
                if isinstance(b, tuple):
                    elements = list(b) if b else [Unknown(name)]
                else:
                    elements = [b]
                picked = _distinct(picked + elements)
            base = picked
        if not op:
            return base
        out: list = []
        for b in base:
            known = not isinstance(b, Unknown)
            empty = known and (b == "" or b == ())
            if op.startswith((":-", "-")) or op.startswith((":+", "+")):
                colon = op.startswith(":")
                word = op[2:] if colon else op[1:]
                unset = isinstance(b, Unknown) and b.unset
                if op[1 if colon else 0] == "-":
                    if unset or (empty and colon):
                        # A variable the text never gives is unset where the lane runs it (the
                        # lane's environment is the hosted job's, seeded where a lane is read):
                        # the default stands.
                        out.extend(self._word_value(word))
                    elif not known:
                        out.append(Unknown(name, b.array))
                    else:
                        out.append(b)
                else:
                    if unset:
                        out.append("")
                    elif not known:
                        out.append(Unknown(name, isinstance(b, Unknown) and b.array))
                    elif empty and colon or (b == () and not colon):
                        out.append("")
                    else:
                        out.extend(self._word_value(word, keep_array=True))
                continue
            if not known or isinstance(b, tuple):
                out.append(Unknown(name, isinstance(b, tuple)))
                continue
            sub = re.fullmatch(r"(//?)((?:\\.|[^/])*)/(.*)", op, re.S)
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
        if not cmds:
            # `# a note` in a continued command: a substitution that runs nothing prints nothing.
            return [""]
        if len(items) == 1 and len(cmds) == 1 and cmds[0].words:
            head = cmds[0].words[0]
            if head in MACHINE_FUNCTIONS:
                return [MACHINE_FUNCTIONS[head]]
        saved = (self.cwd, [f.copy() for f in self.frames], self.capture, self.args, self.no_return)
        self.capture = []
        self.no_return = 0
        try:
            try:
                self.run(items)
            except _Return:
                pass
            got = self.capture
        finally:
            self.cwd, self.frames, self.capture, self.args, self.no_return = saved
        if got and all(isinstance(g, str) for g in got):
            return ["\n".join(g.rstrip("\n") for g in got)]
        named = next((g for g in got if isinstance(g, Unknown)), None)
        return [named or Unknown("$(" + inner.strip()[:40] + ")")]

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
                     self.loops, self.probe_dirs, self.capture, self.negative, self.last_test, self.sure)
            self.cwd, self.frames, self.args = CALLER, [Frame(dict(self.frames[0].vars))], None
            self.probe, self.calls, self.unread, self.loops, self.probe_dirs = [PROBE], [], [], [], []
            self.capture, self.negative, self.sure = None, False, []
            self._wrapper[name] = []
            try:
                self.call(name, [], depth=1)
                self._wrapper[name] = sorted({d for d in self.probe_dirs}, key=str)
            finally:
                (self.cwd, self.frames, self.args, self.probe, self.calls, self.unread,
                 self.loops, self.probe_dirs, self.capture, self.negative, self.last_test, self.sure) = saved
        return self._wrapper[name]

    def call(self, name: str, args: list, depth: int) -> None:
        if depth > MAX_DEPTH or name in self.stack:
            return
        items = self.items_of(name)
        if items is None:
            return
        saved = (self.args, self.where, self.no_return)
        self.stack.append(name)
        self.frames.append(Frame({}, level=len(self.sure)))
        self.args = list(args)
        self.where = name
        # A function's `return` ends the function, wherever the loop that calls it is read.
        self.no_return = 0
        try:
            self.run(items, depth)
        except _Return:
            pass
        finally:
            self.frames.pop()
            self.stack.pop()
            self.args, self.where, self.no_return = saved

    # -- the walk

    def run(self, items: list, depth: int = 0) -> None:
        """Evaluate `items` in order. An `if` whose test this reader decides runs its arm alone, a
        command behind `&&` or `||` of a decided test runs as bash would run it, and a `return` or
        `exit` every decision before it reaches ends the body (raises _Return); what this reader
        does not decide runs every way at once."""
        subshells: list = []
        blocks: list[_Block] = []
        loops_at = len(self.loops)
        self.last_test = None
        k = 0
        while k < len(items):
            item = items[k]
            k += 1
            live = not blocks or blocks[-1].live()
            if item == "(":
                subshells.append((self.cwd, [f.copy() for f in self.frames]))
            elif item == ")":
                if subshells:
                    self.cwd, self.frames = subshells.pop()
                self.last_test = None
            elif isinstance(item, Block):
                decided = self.guard(item.after)
                blocks.append(_Block(item.kind, live, not blocks or blocks[-1].certain(),
                                     arm=None if item.kind == "case" else decided))
            elif item in ("}", "esac"):
                if blocks and blocks[-1].kind == ("group" if item == "}" else "case"):
                    blocks.pop()
                self.last_test = None
            elif isinstance(item, Func):
                if live and item.name != "cargo":
                    self.local[item.name] = item
                    self._builds.clear()
                    self._wrapper.pop(item.name, None)
            else:
                after = self.command(item, depth, blocks, items, k - 1, bool(subshells), loops_at)
                if after is not None:
                    k = after

    def guard(self, after: str) -> bool | None:
        """Whether a command behind `after` runs: decided by the test before it, None when that
        test is not decided."""
        if after == "&&":
            return self.last_test
        if after == "||":
            return None if self.last_test is None else not self.last_test
        return True

    def command(self, cmd: Cmd, depth: int, blocks: list | None = None, items: list | None = None,
                k: int = 0, in_subshell: bool = False, loops_at: int = 0) -> int | None:
        """Read one command; the index of the item to read next when it read past itself (a loop
        read once an iteration, `replay`), else None."""
        blocks = [] if blocks is None else blocks
        words = list(cmd.words)
        condition = False
        opened = None
        while words and words[0] in KEYWORDS:
            head = words.pop(0)
            condition = head in ("if", "elif")
            opened = head if head in ("while", "until") else opened
            live = not blocks or blocks[-1].live()
            if head == "if":
                block = _Block("if", live, not blocks or blocks[-1].certain(), phase="cond",
                               negative=self.negative)
                blocks.append(block)
                if live and not (words and words[0] == "!") and items is not None and _then_fails(items, k):
                    # The lane wants this build to fail: its success is what the arm reports.
                    self.negative = True
            elif head == "elif" and blocks and blocks[-1].kind == "if":
                blocks[-1].next_condition()
            elif head == "then" and blocks and blocks[-1].kind == "if":
                blocks[-1].open_arm()
                self.negative = blocks[-1].negative
            elif head == "else" and blocks and blocks[-1].kind == "if":
                blocks[-1].else_arm()
            elif head == "fi" and blocks and blocks[-1].kind == "if":
                self.negative = blocks[-1].negative
                blocks.pop()
            elif head in ("while", "until"):
                self.loops.append(None)
            elif head == "done":
                self.end_loop()
        live = not blocks or blocks[-1].live()
        if not words:
            return None
        head = words[0]
        runs = self.guard(cmd.after) if live else False
        if runs is False:
            # A `for` that does not run still closes with its `done`.
            if head == "for":
                self.loops.append(None)
            return None
        test = self.test_value(words)
        if blocks and blocks[-1].kind == "if" and blocks[-1].phase == "cond":
            # A test of more than one command (`if [[ a ]] && b; then`) is not this reader's to decide.
            blocks[-1].cond = test if condition else None
        self.last_test = test
        if words[0] == "!":
            words = words[1:]
            if not words:
                return None
        here = runs is True and (not blocks or blocks[-1].certain()) and len(self.loops) == loops_at
        if words[0] in ("return", "exit"):
            if here and not in_subshell and self.probe is None and not self.no_return:
                raise _Return()
            return None
        if items is not None and (words[0] == "for" or opened == "while") and self.probe is None:
            # The `while` this command opens is already on `self.loops`; its body runs where the
            # header does.
            certain = here or (opened == "while" and runs is True and (not blocks or blocks[-1].certain())
                               and len(self.loops) - 1 == loops_at)
            end = self.replay(cmd, words, depth, items, k, certain)
            if end is not None:
                if opened == "while":
                    self.loops.pop()
                self.last_test = None
                return end
        self.sure.append(here)
        try:
            self.simple(cmd, words, depth)
        finally:
            self.sure.pop()
        # A function or substitution the command ran read commands of its own.
        self.last_test = test
        return None

    def test_value(self, words: list[str]) -> bool | None:
        """The value of a test command (`[[ ... ]]`, `! [[ ... ]]`) when this reader decides it."""
        negate = False
        if words and words[0] == "!":
            negate, words = True, words[1:]
        if self.probe is not None or len(words) != 1 or not (words[0].startswith("[[") and words[0].endswith("]]")):
            return None
        got = self.condition(words[0][2:-2])
        return None if got is None else (not got if negate else got)

    def condition(self, inner: str) -> bool | None:
        """`-z w`, `-n w`, `w`, `a == b`, `a != b` and `-f/-e/-d path` of a path the tree holds; None
        for anything else, a value this reader does not have, or a path it does not hold (the
        machine may have made it)."""
        lx = _Lexer(inner)
        raws: list[str] = []
        i = 0
        while i < lx.n:
            while i < lx.n and inner[i] in " \t\n":
                i += 1
            if i >= lx.n:
                break
            j = lx.skip_word(i)
            if j == i:
                return None  # an operator of its own: `&&`, `||`, `(`, `<`
            raws.append(inner[i:j])
            i = j
        values: list[str] = []
        for raw in raws:
            if raw in ("==", "=", "!=", "-z", "-n", "-f", "-e", "-d"):
                values.append(raw)
                continue
            if any(self.doubtful(name) for name in _REFERENCES.findall(raw)):
                return None
            forms = self.expand(raw, split=False)
            if len(forms) != 1 or len(forms[0]) > 1:
                return None
            value = forms[0][0] if forms[0] else ""
            if unknowns(value):
                return None
            values.append(value)
        if len(values) == 1:
            return values[0] != ""
        if len(values) == 2 and values[0] in ("-z", "-n"):
            return (values[1] == "") == (values[0] == "-z")
        if len(values) == 2 and values[0] in ("-f", "-e", "-d"):
            rel = _join_dir(self.cwd, values[1]) if not values[1].startswith("/") else None
            if rel is None:
                return None
            is_file = rel in self.tree.entries
            is_dir = rel == "" or bool(under(self.tree, rel))
            held = is_file if values[0] == "-f" else (is_dir if values[0] == "-d" else is_file or is_dir)
            return True if held else None
        if len(values) == 3 and values[1] in ("==", "=", "!="):
            same = fnmatch.fnmatchcase(values[0], values[2]) if re.search(r"[*?\[]", values[2]) \
                else values[0] == values[2]
            return same if values[1] != "!=" else not same
        return None

    def simple(self, cmd: Cmd, words: list[str], depth: int) -> None:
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
            self.reading(head, words[1:], cmd, env_words)
            return
        if head == "unset":
            for raw in words[1:]:
                if not raw.startswith("-"):
                    self.forget(raw)
            return
        if head in ("break", "continue", ":", "true", "false", "trap", "wait"):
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
        if head in ("pwd", "dirname", "basename", "realpath", "readlink") and self.capture is not None \
                and not cmd.to_stderr:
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
            self.calls.append(Call(here, cwd, env, rest, self.exported_words(), self.negative))
        elif prog in self.primitives:
            self.primitives[prog](rest)
        elif prog in ("bash", "sh"):
            self.shell_script(here, cwd, env, rest, depth, [prog, *rest])
        elif prog in INTERPRETERS:
            self.python_script(here, cwd, rest, [prog, *rest], env)
        elif _SCRIPT_PATH.search(prog) and not self.defined(prog):
            if prog.endswith(".py"):
                self.python_script(here, cwd, [prog, *rest], [prog, *rest], env)
            else:
                self.shell_script(here, cwd, env, [prog, *rest], depth, [prog, *rest])
        elif prog in MACHINE_FUNCTIONS:
            return
        elif self.defined(prog) and (self.builds(prog) or self.capture is not None or self.follow):
            saved = self.cwd
            self.cwd = cwd
            try:
                self.call(prog, rest, depth + 1)
            finally:
                self.cwd = saved

    def shell_script(self, here: str, cwd: str | None, env: list[str], rest: list[str], depth: int,
                     argv: list[str]) -> None:
        """A shell script run as a program (`argv`, its words after the interpreter `rest`): its
        cargo calls are the lane's, read in a process of its own that inherits only what is
        exported (or read through `PROVIDERS`). A gate's run through the wrapper of the gates,
        where a lane captures it, is what it prints when the plan runs it (`ask`), as a python
        program's is."""
        from lane_digest import WZ_VERIFY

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
                    why = "whose path is computed" if unknowns(word) else \
                        "from a directory the text does not give"
                    self.unread.append(Unread(here, f"runs the script {shown(word)}, {why}"))
                return
            args, text = rest[i + 1:], self.tree.text(path)
            if text is None:
                return
            if path == WZ_VERIFY and self.capture is not None:
                self.capture.append(self.ask(cwd, env, list(argv), path,
                                             "$(" + " ".join(shown(w) for w in argv)[:60] + ")"))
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
        sub.query = self.query
        sub.negative = self.negative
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
        try:
            sub.run(items, depth + 1)
        except _Return:
            pass
        self.calls.extend(sub.calls)
        self.unread.extend(sub.unread)
        self.python.extend(sub.python)
        self.scripts.extend(sub.scripts)

    def python_script(self, here: str, cwd: str | None, rest: list[str], argv: list[str],
                      env: list[str]) -> None:
        """A python program: what it spawns is read from its code after the lanes are read, and what
        it prints, where a lane captures it, is what it prints when the plan runs it (`ask`)."""
        name = "$(" + " ".join(shown(w) for w in argv)[:60] + ")"
        i = 0
        while i < len(rest) and rest[i].startswith("-") and rest[i] != "-":
            if rest[i] in ("-c", "-m"):
                if rest[i] == "-c" and i + 1 < len(rest):
                    self.python.append((here, "<python -c>", rest[i + 1], rest[i + 2:]))
                elif i + 1 < len(rest):
                    self.python.append((here, f"<python -m {shown(rest[i + 1])}>", None, rest[i + 2:]))
                if self.capture is not None:
                    self.capture.append(Unknown(name))
                return
            i += 2 if rest[i] in ("-W", "-X") else 1
        if i >= len(rest) or rest[i] == "-":
            return
        word = rest[i]
        path = _join_dir(cwd if not word.startswith(ROOT) else "", word)
        if path is None:
            self.unread.append(Unread(here, f"runs the python script {shown(word)}, whose path is computed"))
            if self.capture is not None:
                self.capture.append(Unknown(name))
            return
        if path in self.providers:
            calls, unread = self.providers[path](self.tree, rest[i + 1:], here)
            self.calls.extend(calls)
            self.unread.extend(unread)
            return
        if not self.printed_cargo(here, cwd, env, argv, path):
            self.python.append((here, path, None, rest[i + 1:]))
        if self.capture is not None:
            self.capture.append(self.ask(cwd, env, argv, path, name))

    def printed_cargo(self, here: str, cwd: str | None, env: list[str], argv: list[str], path: str) -> bool:
        """The cargo commands a program of the tree says this run of it makes, when it declares
        `PRINT_CARGO_ARGV` (its owner states its builds, so no reading of its code guesses them):
        each a call of the lane. False when it does not declare it, or that run cannot be asked (a
        word of its environment the text does not give; the program refuses the run, or fails)."""
        text = self.tree.text(path)
        if text is None or PRINT_CARGO_ARGV not in text:
            return False
        # A word the text does not give is passed as UNKNOWN_WORD: a program that declares the mode
        # refuses a run whose builds that word decides, and one it prints in a command is said.
        words = [UNKNOWN_WORD if unknowns(w) else w for w in argv]
        got = self.ask(cwd, env, [*words, PRINT_CARGO_ARGV], path, path)
        if isinstance(got, Unknown):
            return False
        calls: list[Call] = []
        for line in got.splitlines():
            if not line.strip():
                continue
            try:
                doc = json.loads(line)
                command = [str(w) for w in doc["argv"]]
                given = [f"{k}={v}" for k, v in dict(doc["env"]).items()]
                where = "" if str(doc["cwd"]) in ("", ".") else _join_dir("", str(doc["cwd"]))
            except (ValueError, KeyError, TypeError):
                self.unread.append(Unread(here, f"{path} {PRINT_CARGO_ARGV} printed {line[:80]!r}, not a command"))
                return True
            if not command or command[0] != "cargo":
                self.unread.append(Unread(here, f"{path} {PRINT_CARGO_ARGV} printed a command of {command[:1]}"))
                return True
            if UNKNOWN_WORD in line:
                self.unread.append(Unread(here, f"{path} builds with a word the text does not give: "
                                                f"{' '.join(command)[:80]}"))
                return True
            calls.append(Call(here, where, [*env, *given], command[1:], self.exported_words(), self.negative))
        self.calls.extend(calls)
        return True

    def ask(self, cwd: str | None, env: list[str], argv: list[str], path: str, name: str) -> str | Unknown:
        """What a python program of the tree prints, run by `query` with the words the lane gives it;
        unknown when a word is one the text does not give, or the program fails."""
        if self.query is None or cwd is None or cwd.startswith(CALLER) or self.tree.text(path) is None:
            return Unknown(name)
        if any(unknowns(w) for w in argv) or any(unknowns(e) or not _ASSIGN.match(e) for e in env):
            return Unknown(name)
        # What the lane exports reaches the program as it reaches a build; a value the text does
        # not give is left as the plan's own environment has it.
        given = [f"{k}={v}" for k, v in self.exported_words().items() if not unknowns(v)]
        got = self.query(cwd, given + list(env), list(argv), path)
        if isinstance(got, str):
            return got
        return Unknown(f"{name}, which exited {got}")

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
                # A name declared without a value is empty, as bash makes it.
                self.assign(raw, [()] if is_array else [""], local, export)

    def read_spec(self, head: str, raws: list[str], env_words: list[str]
                  ) -> tuple[list[str], bool, str]:
        """The names a `read` or `mapfile` assigns, whether it reads into one array, and the `IFS`
        it splits at."""
        names: list[str] = []
        skip = False
        array = head != "read"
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
            if r == "-a":
                array = True
                continue
            if r.startswith("-"):
                continue
            if _NAME.fullmatch(r):
                names.append(r)
        if head != "read" and not names:
            names = ["MAPFILE"]
        if head == "read" and not names:
            names = ["REPLY"]
        ifs = " \t\n"
        for raw in env_words:
            if raw.startswith("IFS="):
                got = self.scalar(raw[len("IFS="):])
                ifs = got[0] if len(got) == 1 and isinstance(got[0], str) else ifs
        return names, array, ifs

    def fields_of_line(self, line: str, names: list[str], array: bool, ifs: str) -> list[Value]:
        """The value each name of a `read` takes from one line."""
        fields = _ifs_split(line, ifs, None if array else len(names))
        if array:
            return [[tuple(fields)]]
        return [[fields[k] if k < len(fields) else ""] for k in range(len(names))]

    def reading(self, head: str, raws: list[str], cmd: Cmd, env_words: list[str]) -> None:
        """`read`, `mapfile`: what they read when the command says (a here-string, `< <(cmd)`
        of a value this reader has; each of its forms a value the names may take), else unknown."""
        names, array, ifs = self.read_spec(head, raws, env_words)
        texts = self.inputs_of(cmd)
        if texts is None:
            for name in names:
                self.forget(name)
            return
        if head != "read":
            self.assign(names[-1], _distinct([tuple(_lines(t)) for t in texts]))
            return
        got: list[list] = [[] for _ in (names[-1:] if array else names)]
        for t in texts:
            lines = _lines(t)
            for k, value in enumerate(self.fields_of_line(lines[0] if lines else "", names, array, ifs)):
                got[k] = _distinct(got[k] + value)
        for name, value in zip(names[-1:] if array else names, got):
            self.assign(name, value)

    def inputs_of(self, cmd: Cmd) -> list[str] | None:
        """What a command reads, when its text gives it, one text a form: the word of a here-string
        with the newline bash adds, or what the command of `< <(cmd)` prints."""
        if cmd.feed is not None:
            got = self.substitution(cmd.feed)
            return [got[0] + "\n"] if len(got) == 1 and isinstance(got[0], str) else None
        if cmd.stdin is not None:
            texts: list[str] = []
            for fields in self.expand(cmd.stdin, split=False):
                word = fields[0] if fields else ""
                if len(fields) > 1 or unknowns(word):
                    return None
                texts.append(word + "\n")
            return texts or None
        return None

    def replay(self, cmd: Cmd, words: list[str], depth: int, items: list, k: int, here: bool) -> int | None:
        """A `for` over words the text gives, or a `while read` of lines it gives, read once an
        iteration (the loop's variables take one value each time, so what they decide together stays
        together); the index of the item after its `done`, or None when the loop is not one of those
        (it is then read once, every value at once)."""
        end = _loop_end(items, k)
        if end is None:
            return None
        rounds: list[list[tuple[str, Value]]] = []
        if words[0] == "for":
            name = words[1] if len(words) > 1 else ""
            if not _NAME.fullmatch(name) or len(words) < 3 or words[2] != "in":
                return None
            forms = self.expand_words(words[3:])
            if len(forms) != 1 or not forms[0] or len(forms[0]) > MAX_ITERATIONS \
                    or any(unknowns(v) for v in forms[0]):
                return None
            rounds = [[(name, [v])] for v in forms[0]]
        else:
            env_words = list(itertools.takewhile(lambda w: _ASSIGN.match(w) is not None, words))
            rest = words[len(env_words):]
            if not rest or rest[0] != "read":
                return None
            done = items[end]
            source = cmd if cmd.stdin is not None or cmd.feed is not None else done
            texts = self.inputs_of(source)
            if texts is None:
                return None
            names, array, ifs = self.read_spec("read", rest[1:], env_words)
            lines = _distinct([line for t in texts for line in _lines(t)])
            if len(lines) > MAX_ITERATIONS:
                return None
            for line in lines:
                values = self.fields_of_line(line, names, array, ifs)
                rounds.append(list(zip(names[-1:] if array else names, values)))
        body = items[k + 1:end]
        self.sure.append(here)
        self.no_return += 1
        try:
            for assigned in rounds:
                for name, value in assigned:
                    self.assign(name, value)
                self.run(body, depth)
        finally:
            self.no_return -= 1
            self.sure.pop()
        return end + 1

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
        try:
            self.run(items)
        except _Return:
            pass

    def _wz_test_args(self, args: list[str]) -> None:
        """`wz_test_args <crate> <file> [test]`, by the rule `scripts/lib/test_target.sh` states."""
        names = ("WZ_TEST_ARGS", "WZ_TEST_TARGET", "WZ_TEST_PREFIX")
        if len(args) < 2 or unknowns(args[0]):
            for name in names:
                self.assign(name, [Unknown(name, name != "WZ_TEST_PREFIX")])
            return
        if unknowns(args[1]):
            # A target the text computes is still a test target: `--test` of a value it does not give.
            unknown = ("--test", mark("Q", f"the test target of {shown(args[1])}"))
            self.assign("WZ_TEST_TARGET", [unknown])
            self.assign("WZ_TEST_ARGS", [unknown])
            self.assign("WZ_TEST_PREFIX", [Unknown("WZ_TEST_PREFIX")])
            return
        target = test_target(self.tree, args[0], args[1])
        if target is None:
            # As test_target.sh does: a target cargo refuses, never the whole crate.
            refused = ("--test", f"wz_test_args_found_no_file_{args[1]}")
            self.assign("WZ_TEST_TARGET", [refused])
            self.assign("WZ_TEST_ARGS", [refused])
            self.assign("WZ_TEST_PREFIX", [""])
            return
        within = args[2] if len(args) > 2 else ""
        self.assign("WZ_TEST_TARGET", [("--test", target)])
        if f"crates/{args[0]}/tests/{args[1]}.rs" not in self.tree.entries:
            self.assign("WZ_TEST_ARGS", [("--test", target, f"files::{args[1]}::{within}")])
            self.assign("WZ_TEST_PREFIX", [f"files::{args[1]}::"])
        else:
            self.assign("WZ_TEST_ARGS", [("--test", target) + ((within,) if within else ())])
            self.assign("WZ_TEST_PREFIX", [""])


#: The programs that run a script.
INTERPRETERS = frozenset({"bash", "sh", "python", "python3"})
_SCRIPT_PATH = re.compile(r"\.(?:sh|py)$")
#: The words a command may start with that are no program.
KEYWORDS = frozenset({"if", "then", "else", "elif", "fi", "do", "done", "while", "until",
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
    """What `pwd`, `dirname p`, `basename p`, `realpath p` or `readlink -f p` prints: a path
    of the tree as the root's (`@ROOT@/...`)."""
    if fields[0] == "pwd":
        if cwd is None or cwd.startswith(CALLER):
            return Unknown("pwd")
        return ROOT if cwd == "" else f"{ROOT}/{cwd}"
    if fields[0] in ("realpath", "readlink"):
        paths = [f for f in fields[1:] if not f.startswith("-")]
        if len(paths) != 1 or unknowns(paths[0]) or (fields[0] == "readlink" and "-f" not in fields):
            return Unknown(fields[0])
        if paths[0].startswith("/"):
            return posixpath.normpath(paths[0])
        rel = _join_dir(cwd, paths[0])
        if rel is None:
            return Unknown(fields[0])
        return ROOT if rel == "" else f"{ROOT}/{rel}"
    if len(fields) < 2 or unknowns(fields[1]):
        return Unknown(fields[0])
    if fields[0] == "dirname":
        return posixpath.dirname(fields[1].rstrip("/")) or "."
    base = posixpath.basename(fields[1].rstrip("/"))
    return base[:-len(fields[2])] if len(fields) > 2 and base.endswith(fields[2]) else base


#: The variables a word names (`$x`, `${x...}`).
_REFERENCES = re.compile(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)")


def _lines(text: str) -> list[str]:
    """The lines of what a command reads, the newline that ends the last one no line of its own."""
    lines = text.split("\n")
    if text.endswith("\n"):
        lines.pop()
    return lines


def _distinct(values: list) -> list:
    """`values` in order, each once."""
    out: list = []
    for v in values:
        if v not in out:
            out.append(v)
    return out


def _loop_end(items: list, k: int) -> int | None:
    """The index of the `done` that closes the loop whose header is `items[k]`, or None when the
    text closes it some other way (`done` with more words, no `done`)."""
    depth = 0
    for j in range(k + 1, len(items)):
        item = items[j]
        if not isinstance(item, Cmd):
            continue
        words = list(item.words)
        while words and words[0] in KEYWORDS:
            head = words.pop(0)
            if head in ("while", "until"):
                depth += 1
            elif head == "done":
                if depth == 0:
                    return j if not words else None
                depth -= 1
        if words and words[0] == "for":
            depth += 1
    return None


def _ifs_split(line: str, ifs: str, count: int | None) -> list[str]:
    """The fields `read` makes of a line: at most `count` (the last keeps the rest), split at any
    character of `ifs`; blanks of it around a field are no field."""
    blanks = "".join(c for c in ifs if c in " \t\n")
    hard = "".join(c for c in ifs if c not in " \t\n")
    if not ifs:
        return [line]
    pattern = (f"[{re.escape(blanks)}]*[{re.escape(hard)}][{re.escape(blanks)}]*|[{re.escape(blanks)}]+"
               if hard and blanks else (f"[{re.escape(hard)}]" if hard else f"[{re.escape(blanks)}]+"))
    text = line.strip(blanks) if blanks else line
    if count is not None and count <= 1:
        return [text]
    parts = re.split(pattern, text, maxsplit=0 if count is None else max(count - 1, 0))
    return parts if text else []


def _only_arrays(word: str) -> bool:
    """Whether a word is nothing but unknown arrays."""
    marks = unknowns(word)
    return bool(marks) and all(k == "A" for k, _ in marks) and _MARK.sub("", word) == ""


def _echoed(fields: list[str]) -> str | None:
    """What `echo ...` or `printf FORMAT ARGS...` prints, or None for a form this reader does not
    read (a `printf` directive other than `%s`, `printf -v`)."""
    if fields[0] == "echo":
        rest = fields[1:]
        while rest and rest[0] in ("-n", "-e", "-E"):
            rest = rest[1:]
        return " ".join(rest)
    rest = fields[1:]
    if rest[:1] == ["--"]:
        rest = rest[1:]
    if not rest or rest[0].startswith("-"):
        return None
    return _printed(rest[0], rest[1:])


_PRINTF_ESCAPES = {"n": "\n", "t": "\t", "\\": "\\", '"': '"', "'": "'"}


def _printed(fmt: str, args: list[str]) -> str | None:
    """What `printf fmt args...` prints, its format of text, `%s`, `%%` and the escapes `\\n`,
    `\\t`: the format again for each set of arguments it takes, as bash does."""
    parts: list[str | None] = []
    text: list[str] = []
    i = 0
    while i < len(fmt):
        c = fmt[i]
        if c == "\\" and i + 1 < len(fmt):
            if fmt[i + 1] not in _PRINTF_ESCAPES:
                return None
            text.append(_PRINTF_ESCAPES[fmt[i + 1]])
            i += 2
        elif c == "%" and fmt[i + 1:i + 2] == "%":
            text.append("%")
            i += 2
        elif c == "%" and fmt[i + 1:i + 2] == "s":
            parts += ["".join(text), None]
            text = []
            i += 2
        elif c == "%":
            return None
        else:
            text.append(c)
            i += 1
    parts.append("".join(text))
    slots = parts.count(None)
    if slots == 0:
        return "".join(p for p in parts if p is not None)
    out: list[str] = []
    k = 0
    while True:
        for p in parts:
            if p is None:
                out.append(args[k] if k < len(args) else "")
                k += 1
            else:
                out.append(p)
        if k >= len(args):
            return "".join(out)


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
    and `tests/<dir>/files/<name>.rs` a module of the target whose root is `tests/<dir>/main.rs`;
    each under the name its `[[test]]` table gives it, else cargo's (`scripts/lib/test_target.sh`)."""
    base = f"crates/{crate}/tests"
    if f"{base}/{name}.rs" in tree.entries:
        return declared_test_name(tree, crate, f"tests/{name}.rs") or name
    suffix = f"/files/{name}.rs"
    for path in under(tree, base):
        if path.endswith(suffix):
            middle = path[len(base) + 1:-len(suffix)]
            if middle and "/" not in middle:
                return declared_test_name(tree, crate, f"tests/{middle}/main.rs") or middle
    return None


def declared_test_name(tree: Tree, crate: str, root: str) -> str | None:
    """The name the `[[test]]` table of `crate` whose `path` is `root` gives its target, or None."""
    manifest = tree.text(f"crates/{crate}/Cargo.toml") or ""
    for table in re.split(r"(?m)^\[", manifest):
        if not table.startswith("[test]]"):
            continue
        path = re.search(r'(?m)^\s*path\s*=\s*"([^"]+)"', table)
        named = re.search(r'(?m)^\s*name\s*=\s*"([^"]+)"', table)
        if path and named and path.group(1) == root:
            return named.group(1)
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


#: The rustc flags that change the paths a compile writes and never what it accepts.
_PATH_MAPS = ("--remap-path-prefix",)


def without_path_maps(name: str, value: str) -> str:
    """`RUSTFLAGS` (or `RUSTDOCFLAGS`, `CARGO_ENCODED_RUSTFLAGS`) without its path maps: a shape is
    the same compile wherever its paths are mapped, so a value that names a machine's directories
    only there is the same value on every machine. Any other variable is returned as it is."""
    if name not in COMPILE_ENV or name == "RUSTC_BOOTSTRAP":
        return value
    sep = "\x1f" if name == "CARGO_ENCODED_RUSTFLAGS" else None
    words = value.split(sep) if sep else value.split()
    kept: list[str] = []
    skip = False
    for w in words:
        if skip:
            skip = False
            continue
        if w in _PATH_MAPS:
            skip = True
            continue
        if any(w.startswith(f + "=") for f in _PATH_MAPS):
            continue
        kept.append(w)
    return (sep or " ").join(kept)


def shape_of(call: Call, names: frozenset[str]) -> Shape | str | None:
    """The shape a call builds; None for a call that builds nothing (`cargo metadata`), or the
    reason it cannot be read."""
    argv = list(call.argv)
    toolchain = None
    if argv and argv[0].startswith("+"):
        toolchain = argv.pop(0)
    # cargo's `-C <dir>` changes the directory before cargo reads anything, its configuration
    # (`.cargo/config.toml`, whose `[env]` a deploy crate sets its build inputs in) included: the
    # unit has to run there, not where the lane's shell was.
    cwd = call.cwd
    while argv and argv[0].startswith("-C"):
        word = argv.pop(0)
        target = word[2:] if word != "-C" else (argv.pop(0) if argv else "")
        if unknowns(target):
            return f"the directory of cargo -C is {shown(target)}"
        cwd = _join_dir(cwd, target)
        if cwd is None:
            return "the directory cargo -C runs in is not given by the text"
    if not argv:
        return "cargo with no subcommand"
    sub = argv.pop(0)
    if unknowns(sub):
        return f"the subcommand {shown(sub)} is computed"
    if sub in READS:
        return None
    if toolchain is not None and unknowns(toolchain):
        return f"the toolchain {shown(toolchain)} is computed"
    if sub not in BUILDS:
        return f"cargo {sub} is not a build this reader maps"
    if cwd is None:
        return "the directory it runs in is not given by the text"
    env: dict[str, str] = {}
    for name, value in sorted(call.exported.items()):
        if compile_reads(name, names):
            if unknowns(value):
                return f"the exported {name} the compile reads is computed"
            env[name] = without_path_maps(name, value)
    for word in call.env:
        if _only_arrays(word):
            return (f"the words of {shown(word)} before cargo are computed, and may set what the "
                    "compile reads")
        name, _, value = word.partition("=")
        if not compile_reads(name, names):
            continue
        if unknowns(value):
            return f"{name}, which the compile reads, is {shown(value)}"
        env[name] = without_path_maps(name, value)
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
            if unknowns(value) and opt in NAMED_SELECTORS:
                # A target the text computes is one of its kind: the check builds them all.
                s["selectors"].add(opt + "s" if opt != "--bench" else "--benches")
                i += 1
                continue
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
        s["manifest"] = posixpath.relpath(rest, cwd or ".") if cwd else rest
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
        kind=kind, cwd=cwd, toolchain=toolchain, manifest=s["manifest"],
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


def target_key(workspace: str) -> str:
    """The `exclusive` key of the target directory of `workspace`, one key a workspace, as a bx name
    (`BX_NAME`). A `/` is written `:`; `_` and any character bx does not take are written `_` and
    the two hex digits of each of their UTF-8 bytes, so no two paths share a key. A key past bx's
    128 characters is the path's SHA-256 under a prefix of its own."""
    out: list[str] = []
    for ch in workspace:
        if ch == "/":
            out.append(":")
        elif ch.isascii() and (ch.isalnum() or ch in ".-"):
            out.append(ch)
        else:
            out.extend(f"_{b:02x}" for b in ch.encode())
    key = TARGET_KEY + "".join(out)
    if len(key) <= 128:
        return key
    return TARGET_KEY_DIGEST + hashlib.sha256(workspace.encode()).hexdigest()


def bx_name_problems(units_: Iterable[dict]) -> list[str]:
    """The names and `exclusive` keys of `units_` that bx's plan-line reader refuses (`BX_NAME`)."""
    out: list[str] = []
    for u in units_:
        for what, value in [("name", u["name"]), *(("exclusive key", k) for k in u.get("exclusive", []))]:
            if not BX_NAME.fullmatch(value):
                out.append(f"the unit {u['name']!r} has the {what} {value!r}, which bx refuses as a name "
                           f"(1 to 128 of letters, digits, _ - . and :)")
    return out


def unit(shape: Shape, workspace: str) -> dict:
    argv = [*RUN, "--cwd", shape.cwd or "."]
    for e in shape.env:
        argv += ["--env", e]
    return {"name": shape.name(), "argv": argv + ["--", "cargo", *shape.cargo()],
            "exclusive": [target_key(workspace)], "unmeasured_status": list(UNMEASURED_STATUSES)}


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
    """What one lane builds: its shapes with the call site of each, the builds it wants to fail,
    and what was not derived."""

    lane: str
    shapes: list[tuple[Shape, str]] = field(default_factory=list)
    unread: list[Unread] = field(default_factory=list)
    #: (where, the command as the lane spells it) of each build the lane wants to fail
    negative: list[tuple[str, str]] = field(default_factory=list)
    #: the seconds the reading took, the programs it ran for a captured value among them
    seconds: float = field(default=0.0, compare=False)

    def say(self, u: Unread) -> None:
        """Note a part not derived, once however many evaluations reach it."""
        if all((x.where, x.why) != (u.where, u.why) for x in self.unread):
            self.unread.append(u)

    def status(self) -> str:
        if self.unread:
            return "PARTIAL" if self.shapes else "UNDERIVED"
        return "DERIVED" if self.shapes else "NO-BUILD"


Provider = Callable[[Tree, list, str], tuple[list, list]]


# -- what a lane's reading read, and the readings kept by it -------------------------------------


def under(tree: Tree, directory: str) -> list[str]:
    """The tracked paths below `directory`, sorted (git_tree's `under` where the tree has one)."""
    own = getattr(tree, "under", None)
    if own is not None:
        return own(directory)
    prefix = directory.rstrip("/") + "/"
    return sorted(p for p in tree.entries if p.startswith(prefix))


def _mark(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8", "surrogateescape")).hexdigest()


def text_mark(tree: Tree, path: str) -> str | None:
    """What a read of `path` is read for: its blob where the tree names one, else its text's
    hash; None for no file."""
    oid = getattr(tree.entries.get(path), "oid", None) if hasattr(tree.entries, "get") else None
    if oid is not None:
        return oid
    text = tree.text(path)
    return None if text is None else _mark(text)


def answer_mark(got: str | int) -> str:
    """What a program run for a captured value answered: its output, or its exit."""
    return _mark(got) if isinstance(got, str) else f"exit {got}"


#: A fact a reading read: (kind, what it names) and the value it read. Kinds: "text" (a file's
#: blob), "has" (whether a path is tracked), "under" (the paths below a directory), "paths" (every
#: path), "entry" (a path's row of the table), "query" (a program's answer), "provider" (what a planner of `PROVIDERS` reads beside
#: the tree).
Facts = dict[tuple[str, str], object]


class _NotedEntries:
    """A tree's path table that notes each question asked of it."""

    def __init__(self, entries, facts: Facts) -> None:
        self._entries = entries
        self._facts = facts

    def __contains__(self, path: object) -> bool:
        got = path in self._entries
        self._facts[("has", str(path))] = got
        return got

    def __iter__(self):
        self._facts[("paths", "")] = _mark("\n".join(sorted(self._entries)))
        return iter(self._entries)

    def get(self, path: str, default=None):
        got = self._entries.get(path, default)
        self._facts[("entry", path)] = repr(self._entries.get(path))
        return got


class NotedTree:
    """A tree that notes what is read of it into `facts`, so a reading can be kept by what it read."""

    def __init__(self, tree: Tree, facts: Facts) -> None:
        self.inner = tree
        self.facts = facts
        self.entries = _NotedEntries(tree.entries, facts)

    def text(self, path: str) -> str | None:
        self.facts[("text", path)] = text_mark(self.inner, path)
        return self.inner.text(path)

    def under(self, directory: str) -> list[str]:
        got = under(self.inner, directory)
        self.facts[("under", directory)] = _mark("\n".join(got))
        return got


def fact_now(kind: str, name: str, tree: Tree, query, marks: dict[str, str]) -> object:
    """The value the fact (kind, name) has now; a fact of a kind not known has none it can hold."""
    if kind == "text":
        return text_mark(tree, name)
    if kind == "has":
        return name in tree.entries
    if kind == "entry":
        return repr(tree.entries.get(name))
    if kind == "under":
        return _mark("\n".join(under(tree, name)))
    if kind == "paths":
        return _mark("\n".join(sorted(tree.entries)))
    if kind == "query" and query is not None:
        cwd, env, argv, path = json.loads(name)
        return answer_mark(query(cwd, list(env), list(argv), path))
    if kind == "provider":
        return marks.get(name)
    return object()


def _reading_doc(r: Reading) -> dict:
    return {"shapes": [[{k: list(v) if isinstance(v, tuple) else v for k, v in vars(s).items()}, site]
                       for s, site in r.shapes],
            "unread": [[u.where, u.why] for u in r.unread],
            "negative": [list(n) for n in r.negative]}


def _reading_of(lane: str, doc: dict) -> Reading:
    shapes = [(Shape(**{k: tuple(v) if isinstance(v, list) else v for k, v in s.items()}), site)
              for s, site in doc["shapes"]]
    return Reading(lane, shapes, [Unread(w, y) for w, y in doc["unread"]],
                   [(w, c) for w, c in doc["negative"]])


#: The modules whose code decides a reading: a change to one is a new reader, whose readings are
#: kept apart from the old one's.
READER_MODULES = ("preflight_shapes.py", "runci_plan.py", "lane_digest.py")
#: Where the readings are kept, in the clone's plan store (`plan_store.py`).
READINGS_STORE = "preflight-shapes/readings"
#: How many readings of one lane under one key its index names, newest first.
KEPT_VARIANTS = 4


class ReadingStore:
    """The readings of the lanes, kept by what each read: a lane's reading under a key (the lane,
    the dispatch text, what it is given) holds the facts it read with their values, and is read
    back where every fact still has its value. A reading is a function of what it reads, so one
    whose facts all hold is the reading a new one would make. Each reading is a record named by
    the lane, the key and its facts, so one name has one content; the store's index of (lane, key)
    names the latest, and a directory `plan_store.store` did not name has no index and keeps none."""

    def __init__(self, directory: Path | None, clock: Callable[[], float] = time.monotonic) -> None:
        self.directory = directory
        #: what times each fact's check
        self._clock = clock
        self.kept = 0
        self.made = 0
        self._reader: str | None = None
        #: each kind of fact checked: how many were and in how many seconds
        self.checks: dict[str, list] = {}
        #: the value each fact has now, while the tree, the programs and the marks are these
        self._now: dict[tuple[str, str], object] = {}
        self._against: tuple | None = None

    def reader(self) -> str:
        if self._reader is None:
            self._reader = _mark("".join(_mark((HERE / m).read_text(encoding="utf-8")) for m in READER_MODULES))
        return self._reader

    def key(self, lane: str, text: str, given: object) -> str:
        return _mark(json.dumps([lane, _mark(text), repr(given)]))

    def _index(self, lane: str, key: str) -> Path | None:
        """The index of a lane's readings under `key`: the names of the latest, newest first."""
        index = plan_store.index(self.directory)
        if index is None:
            return None
        return index / self.reader()[:16] / re.sub(r"[^A-Za-z0-9._-]", "_", lane) / f"{key[:32]}.json"

    def _record(self, name: str) -> Path:
        assert self.directory is not None
        return self.directory / self.reader()[:16] / name[:2] / f"{name}.json"

    def _names(self, lane: str, key: str) -> list[str]:
        path = self._index(lane, key)
        if path is None:
            return []
        try:
            doc = json.loads(plan_store.read_text(path))
        except (OSError, ValueError):
            return []
        return [n for n in doc if isinstance(n, str) and re.fullmatch(r"[0-9a-f]{64}", n)] if isinstance(doc, list) else []

    def variants(self, lane: str, key: str) -> list:
        """The readings of a lane kept under `key`, newest first, each with the facts it read: the
        records its index names that are still kept."""
        out = []
        for name in self._names(lane, key):
            try:
                doc = json.loads(plan_store.read_text(self._record(name)))
            except (OSError, ValueError):
                continue
            if isinstance(doc, dict) and doc.get("lane") == lane and doc.get("key") == key:
                out.append(doc)
        return out

    def lookup(self, lane: str, key: str, tree: Tree, query, marks: dict[str, str]) -> Reading | None:
        for v in self.variants(lane, key):
            try:
                facts = v["facts"]
                if all(self._fact(kind, name, tree, query, marks) == value for kind, name, value in facts):
                    got = _reading_of(lane, v["reading"])
                    self.kept += 1
                    return got
            except (KeyError, TypeError, ValueError):
                continue
        return None

    def _fact(self, kind: str, name: str, tree: Tree, query, marks: dict[str, str]) -> object:
        """`fact_now`, once a fact while the tree, the programs and the marks stay the same objects:
        every lane holds the facts of the code outside the lanes, and many lanes the same files."""
        against = (tree, query, marks)
        if self._against is None or any(a is not b for a, b in zip(self._against, against)):
            self._against, self._now = against, {}
        if (kind, name) not in self._now:
            started = self._clock()
            self._now[(kind, name)] = fact_now(kind, name, tree, query, marks)
            spent = self.checks.setdefault(kind, [0, 0.0])
            spent[0] += 1
            spent[1] += self._clock() - started
        return self._now[(kind, name)]

    def save(self, lane: str, key: str, facts: Facts, reading: Reading) -> None:
        """Keeps the reading as a record named by what it is a function of (the lane, its key and
        the facts it read with their values), and names it first in the index of (lane, key)."""
        index = self._index(lane, key)
        if index is None:
            return
        read = [[kind, name, value] for (kind, name), value in sorted(facts.items())]
        name = _mark(json.dumps([lane, key, read], sort_keys=True))
        try:
            plan_store.write_text(self._record(name), json.dumps(
                {"lane": lane, "key": key, "facts": read, "reading": _reading_doc(reading)}, sort_keys=True))
            plan_store.write_text(index, json.dumps([name, *(n for n in self._names(lane, key) if n != name)]
                                                    [:KEPT_VARIANTS]))
        except OSError:
            return
        self.made += 1


def read_lanes(text: str, tree: Tree, *, only: list[str] | None = None,
               pins: dict[str, list] | None = None, providers: dict[str, Provider] | None = None,
               names: frozenset[str] = frozenset(), hosted_env: dict[str, dict[str, str]] | None = None,
               query: Callable[[str, list[str], list[str], str], str | int] | None = None,
               store: ReadingStore | None = None, marks: dict[str, str] | None = None,
               clock: Callable[[], float] = time.monotonic
               ) -> tuple[dict[str, Reading], list[Unread]]:
    """The lanes of the dispatch table `text` (`only`: those named), read (see the module
    docstring). `pins` gives a lane the values of variables its text computes, one evaluation each
    (`PROVIDERS`); a value that is an exception says why there are none. `hosted_env` is the
    environment each lane runs under; `query` runs the python programs whose output a lane
    captures. `store` keeps each lane's reading by what it read and reads it back where that
    still stands; `marks` names what each provider reads beside the tree, and a lane that reaches
    a provider with no mark is not kept. `clock` times each lane's reading. Raises ValueError for a
    name in `only` the table does not hold."""
    import lane_digest

    table = runci_plan.lanes(text)
    missing = sorted(set(only or ()) - set(table))
    if missing:
        raise ValueError(f"{RUNCI} runs no lane {', '.join(missing)}")
    defs = lane_digest.parse_shell(text)
    dispatch = {m.group(1): m.group(2) for m in runci_plan.DISPATCH.finditer(text)}
    top: list[Unread] = []
    marks = dict(marks or {})
    # What the code outside the lanes reads is read by every lane, which starts where it stands.
    shared: Facts = {}
    base = Evaluator(defs.funcs, NotedTree(tree, shared), providers=providers)
    # The code outside the lanes is what every lane runs first: every function it calls is read,
    # as what sets the values the lanes read (the artifact root, the logs). It holds no dispatch
    # table (`parse_shell` leaves it out; each lane is read on its own below), and no program is
    # run for it: what it captures is the run's bookkeeping, never a value a build reads.
    base.follow = True
    try:
        base.run(read_shell(defs.top))
    except ShellSyntax as err:
        top.append(Unread("<top>", f"the code outside the functions does not read: {err}"))
    except _Return:
        pass
    base.follow = False
    base.query = query
    for call in base.calls:
        top.append(Unread(call.where, "the code outside the lanes runs cargo, in every lane"))
    out: dict[str, Reading] = {}
    for lane in table:
        if only is not None and lane not in only:
            continue
        started = clock()
        fn = dispatch[lane]
        worlds = (pins or {}).get(lane) or [None]
        key = None
        if store is not None:
            given = [worlds, sorted((hosted_env or {}).get(lane, {}).items()), sorted(names)]
            key = store.key(lane, text, given)
            held = store.lookup(lane, key, tree, query, marks)
            if held is not None:
                held.seconds = clock() - started
                out[lane] = held
                continue
        reading = Reading(lane)
        out[lane] = reading
        facts: Facts = dict(shared)
        noted = NotedTree(tree, facts)
        keep = True

        def noted_query(cwd: str, env: list[str], argv: list[str], path: str) -> str | int:
            got = query(cwd, env, argv, path)  # type: ignore[misc]
            facts[("query", json.dumps([cwd, list(env), list(argv), path]))] = answer_mark(got)
            return got

        def noted_provider(name: str, provide: Provider) -> Provider:
            def run(t: Tree, args: list, here: str) -> tuple[list, list]:
                nonlocal keep
                if name not in marks:
                    keep = False
                facts[("provider", name)] = marks.get(name)
                return provide(t, args, here)
            return run

        lane_providers = {name: noted_provider(name, p) for name, p in (providers or {}).items()}
        python: list[tuple] = []
        for world in worlds:
            if isinstance(world, Exception):
                reading.say(Unread(fn, f"the values of its computed calls: {world}"))
                continue
            ev = base.fork()
            ev.tree = noted
            ev.providers = dict(lane_providers)
            ev.query = noted_query if query is not None else None
            ev.pinned = dict(world or {})
            # The environment the lane runs under: the hosted job's, which a unit of [checks.ci]
            # carries; a value the runner fills in is not the text's to give.
            for name, value in sorted((hosted_env or {}).get(lane, {}).items()):
                ev.frames[0].vars[name] = [Unknown(name) if "${{" in value else value]
                ev.frames[0].exported.add(name)
            if fn not in ev.texts:
                reading.say(Unread(fn, "the dispatch table names a function this reader did not find"))
                continue
            ev.call(fn, [], 0)
            for call in ev.calls:
                got = shape_of(call, names)
                if call.negative and got is not None:
                    reading.negative.append((call.where, "cargo " + " ".join(shown(w) for w in call.argv)))
                elif isinstance(got, Shape):
                    reading.shapes.append((got, f"{lane} {call.where}"))
                elif isinstance(got, str):
                    reading.say(Unread(call.where, got))
            for u in ev.unread:
                reading.say(u)
            python.extend(r for r in ev.python if r not in python)
        for u in python_findings(noted, python):
            reading.say(u)
        if store is not None and key is not None and keep:
            store.save(lane, key, facts, reading)
        reading.seconds = clock() - started
    return out, top


# -- what the lanes' own planners say -----------------------------------------------------------

LEGS_GATE = "scripts/lib/nondefault-tests-gate.sh"
CENSUS_GATE = "scripts/lib/nondefault-tests-census.sh"
FEATURES_GATE = "scripts/lib/nondefault-features-gate.sh"


def leg_rows(text: str) -> list[tuple[str, str, list[str], str]]:
    """The legs of the gate's table of legs (`row_table.LEGS_TABLE`): (package, scope, feature tokens,
    filter), in key order, as `row_table.legs` reads them."""
    return [(leg.package, leg.scope, list(leg.tokens), leg.filter)
            for leg in row_table.legs(row_table.parse(text))]


def legs_provider(tree: Tree, args: list, here: str) -> tuple[list, list]:
    """`nondefault-tests-gate.sh`: one `cargo test` in crates/ per leg it runs (every row with
    `--all-legs` or `--plan`, the `hook` rows with no argument), as its `leg_feature_args` and
    `leg_filter_args` spell it."""
    text = tree.text(row_table.LEGS_TABLE) or ""
    calls: list[Call] = []
    unread: list[Unread] = []
    mode = args[0] if args else ""
    if mode in ("--list", "--list-legs", "--records", "--selftest"):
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


def census_provider(_tree: Tree, _args: list, here: str) -> tuple[list, list]:
    """`nondefault-tests-census.sh`, whose builds this reader does not derive."""
    return [], [Unread(here, f"{CENSUS_GATE} lists every member's tests at its largest feature sets, "
                             "a build this reader does not derive")]


def clippy_calls(where: str, configs: list[tuple[str, str, list[str]]], zephyr: list[str]) -> list[Call]:
    """The clippy of each (crate, label, cargo arguments) in crates/, with `-D warnings` and the
    Zephyr stand-ins, as Layer C1bf and `nondefault-features-gate.sh` run it."""
    return [Call(f"{where} {crate} ({label})", "crates", list(zephyr),
                 ["clippy", "-p", crate, *args, "--quiet", "--", "-D", "warnings"])
            for crate, label, args in configs]


#: The label the `allfeat_clippy_plan` gate gives a member's default configuration
#: (`DEFAULT_LABEL` in tools/wz-verify/wz-verify/src/gates/allfeat_clippy_plan.rs), which Layer C1bf
#: clippies and no set of `doc_feature_sets` is.
C1BF_DEFAULT_LABEL = "default"
#: The label it gives a packaged library's build alone (`LIBRARY_LABEL` there), which is C1bf's too.
C1BF_LIBRARY_LABEL = "library"
#: The prefix of the label it gives a shape a manifest declares a consumer builds its package in
#: (`CONSUMER_PREFIX` there), which C1bf builds and links, and no clippy is.
C1BF_CONSUMER_PREFIX = "consumer-"


@dataclass
class Workspace:
    """What the planners of the feature lanes read of the crates workspace, read once."""

    configs: list[tuple[str, str, list[str]]]
    members: list[tuple[str, str]]
    zephyr: list[str]


def read_workspace(root: Path) -> Workspace:
    """The C1bf configurations (the plan of the `allfeat_clippy_plan` gate, one shard of one, as
    Layer C1bf reads it), the members `nondefault-features-gate.sh --list-members` prints and the
    Zephyr stand-ins (`no_allocator_link_gate.ZEPHYR_BUILD_VALUES`). Runs the gate, which runs
    cargo metadata, and that script."""
    import no_allocator_link_gate

    planned = subprocess.run(["bash", "scripts/wz-verify.sh", "allfeat_clippy_plan", "plan",
                              "--shard", "0", "--shards", "1"],
                             cwd=root, capture_output=True, text=True, check=False)
    if planned.returncode != 0:
        raise RuntimeError(f"allfeat_clippy_plan could not plan: {planned.stderr.strip()}")
    listed = [(parts[0], parts[1], parts[2:]) for parts in
              (line.split() for line in planned.stdout.splitlines()) if len(parts) >= 2]
    if not listed:
        raise RuntimeError("allfeat_clippy_plan planned no configuration")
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
            # The gate clippies a member's declared sets; its default and library configurations
            # and its consumer shapes are C1bf's alone.
            if label not in (C1BF_DEFAULT_LABEL, C1BF_LIBRARY_LABEL) and not label.startswith(C1BF_CONSUMER_PREFIX):
                by.setdefault(crate, []).append((crate, label, a))
        calls: list[Call] = []
        unread: list[Unread] = []
        for pkg, mode in ws.members:
            if mode == "excluded":
                continue
            if mode == "sets":
                if pkg not in by:
                    unread.append(Unread(f"{here} {pkg}", "the gate clippies its declared sets, and "
                                         "the allfeat_clippy_plan gate gave none for it"))
                calls += clippy_calls(FEATURES_GATE, by.get(pkg, []), ws.zephyr)
            elif mode == "lib-only":
                calls += clippy_calls(FEATURES_GATE, [(pkg, "lib-only", ["--all-features"])], [])
            else:
                calls += clippy_calls(FEATURES_GATE, [(pkg, "all", ["--all-features", "--all-targets"])], [])
        return calls, unread
    return provide


def c1bf_worlds(ws: Workspace) -> list:
    """Layer C1bf's loop over `scripts/wz-verify.sh allfeat_clippy_plan plan`: one evaluation per configuration, its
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
    #: each program the plan ran for a value a lane captures: (its command, its exit)
    queries: list[tuple[str, int]] = field(default_factory=list)
    #: the seconds each step of `read_plan` took, in order
    spent: dict[str, float] = field(default_factory=dict)
    #: each run of a program for a captured value: (its command, its seconds)
    query_runs: list[tuple[str, float]] = field(default_factory=list)
    #: the runs of a program for a captured value read back from the store, which ran nothing
    query_kept: int = 0
    #: (texts the lexer read, reads answered by the texts already read)
    shell_reads: tuple[int, int] = (0, 0)
    #: the lanes whose reading was read back from the store (`ReadingStore`), which read nothing
    readings_kept: int = 0
    #: each kind of fact the store checked against the tree: (how many, seconds)
    fact_checks: dict[str, tuple[int, float]] = field(default_factory=dict)
    #: the keys of programs a lane captures a value of made (`Queries`): (how many, seconds)
    query_keys: tuple[int, float] = (0, 0.0)
    #: each program run with no key, which runs every plan: (its command, why it has none)
    query_unkeyed: list[tuple[str, str]] = field(default_factory=list)

    def underived(self) -> list[tuple[str, Unread]]:
        out = [("<top>", u) for u in self.top]
        for lane, r in self.readings.items():
            out += [(lane, u) for u in r.unread]
        return out


def make_plan(readings: dict[str, Reading], top: list[Unread],
              queries: list[tuple[str, int]] | None = None) -> Plan:
    found = [(s, site) for r in readings.values() for s, site in r.shapes]
    return Plan(reduce(found), readings, top, list(queries or []))


def plan_lines(plan: Plan) -> list[str]:
    counts: dict[str, int] = {}
    for r in plan.readings.values():
        counts[r.status()] = counts.get(r.status(), 0) + 1
    out = [f"{SAY} {len(plan.shapes)} shape(s) from {len(plan.readings)} lane(s) of {RUNCI}: "
           + ", ".join(f"{counts.get(k, 0)} {k}" for k in ("DERIVED", "PARTIAL", "UNDERIVED", "NO-BUILD"))]
    for command, rc in plan.queries:
        out.append(f"QUERY exit {rc}: {command}")
    for shape in order(plan.shapes):
        lanes = sorted({site.split()[0] for site in plan.shapes[shape]})
        out.append(f"SHAPE {shape.name()}  {shape.shown()}  [{', '.join(lanes)}]")
    for lane, r in plan.readings.items():
        out.append(f"LANE {lane} {r.status()} {len({s for s, _ in r.shapes})} shape(s)")
    for lane, r in plan.readings.items():
        for where, command in r.negative:
            out.append(f"NEGATIVE {lane} {where}: {command} (the lane wants it to fail; no shape)")
    for lane, u in plan.underived():
        out.append(f"UNDERIVED {lane} {u.where}: {u.why}")
    return out


#: Of a shape's past runs, the last this many give the time it is expected to take.
HISTORY_RUNS = 5


def read_history(text: str) -> dict[str, list[float]]:
    """The seconds each shape (by its unit name) took in the runs `record` wrote, oldest first.
    A run that did not compile it (no standard library for its target) took no compile time."""
    out: dict[str, list[float]] = {}
    for line in text.splitlines():
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if not isinstance(row, dict):
            continue
        secs, status = row.get("secs"), row.get("exit")
        if (isinstance(secs, (int, float)) and not isinstance(secs, bool) and secs >= 0
                and isinstance(status, int) and not isinstance(status, bool) and status not in UNMEASURED_STATUSES):
            out.setdefault(str(row.get("name")), []).append(float(secs))
    return out


def history_rows(results_text: str, at: str) -> list[str]:
    """The lines `record` appends for one `bx --checks --results` file: each unit's name, seconds,
    exit and host, and when it ran."""
    out: list[str] = []
    for line in results_text.splitlines():
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if isinstance(row, dict) and "name" in row:
            out.append(json.dumps({"name": row.get("name"), "secs": row.get("secs"), "exit": row.get("exit"),
                                   "host": row.get("host"), "at": at}, separators=(",", ":")))
    return out


def _median(values: list[float]) -> float:
    s = sorted(values)
    mid = len(s) // 2
    return s[mid] if len(s) % 2 else (s[mid - 1] + s[mid]) / 2


def timing_lines(shapes: Iterable[Shape], workspace: Callable[[Shape], str],
                 history: dict[str, list[float]]) -> list[str]:
    """The time the shapes are expected to take, by the workspace each builds in: the shapes of one
    workspace share its target directory, so bx runs them one at a time (`unit`'s exclusive key)
    and their times add; the workspaces run beside each other, so the longest bounds the wall time
    from below. A shape's time is the median of its last `HISTORY_RUNS` runs; a shape never run
    is counted, not guessed."""
    groups: dict[str, list[Shape]] = {}
    for s in shapes:
        groups.setdefault(workspace(s), []).append(s)
    out: list[str] = []
    total = longest = 0.0
    unmeasured = 0
    for ws, members in sorted(groups.items()):
        times = [_median(history[s.name()][-HISTORY_RUNS:]) for s in members if history.get(s.name())]
        known = sum(times)
        missing = len(members) - len(times)
        total += known
        longest = max(longest, known)
        unmeasured += missing
        out.append(f"TIME {ws}: {len(members)} shape(s), one at a time; {len(times)} with a past run, "
                   f"expected {known:.0f} s" + (f"; {missing} never run" if missing else ""))
    out.insert(0, f"{SAY} expected compile time {total:.0f} s of shapes with a past run, at least "
                  f"{longest:.0f} s wall (the longest workspace, its shapes one at a time); "
                  f"{unmeasured} shape(s) never run")
    return out


def units(plan: Plan, tree: Tree) -> list[dict]:
    return [unit(s, workspace_of(tree, s)) for s in order(plan.shapes)]


# -- the verdicts of shapes, kept by their keys ------------------------------------------------------
#
# A shape's verdict is kept in the clone's receipt store (`gate_ledger.py`, "Build shapes") under
# S(s, t), the key `lane_digest.build_record` makes of the cargo call it builds, the command it runs
# and the runner's blob (docs/design/verify-incremental.md). A run compiles only the shapes with no
# pass at their key: after a red, the failed ones and those the repair moved.


def build_call(shape: Shape):
    """The call `lane_digest` keys a build by, for what `shape` builds: its packages, its manifest
    (one under the root read from the root), its directory and the features it asks (None for every
    one)."""
    import lane_digest

    manifest = shape.manifest
    if manifest is not None and manifest.startswith(ROOT):
        manifest = manifest[len(ROOT):].lstrip("/")
    return lane_digest.Call(shape.kind, tuple(shape.packages), manifest, shape.workspace, shape.cwd or None, "",
                            None if shape.all_features else tuple(shape.features), not shape.no_default)


def shape_keys(plan: Plan, tree, root: Path) -> list[dict]:
    """Each unit's key, in the units' order: {"name", "digest", "lanes", "build", "channel", "audit"},
    what makes it again at another commit, and the key's listing as the runner checks a pass against
    it (`shape_runner.encode_inputs`). Raises what `lane_digest` raises for a tree it cannot read."""
    import lane_digest

    out: list[dict] = []
    for s in order(plan.shapes):
        u = unit(s, workspace_of(tree, s))
        call_ = build_call(s)
        channel = s.toolchain[1:] if s.toolchain and s.toolchain.startswith("+") else None
        record = lane_digest.build_record(root, tree.commit, call_, argv=u["argv"], runner=RUNNER, channel=channel)
        out.append({"name": u["name"], "digest": lane_digest.digest_of(record),
                    "lanes": sorted({site.split()[0] for site in plan.shapes[s]}),
                    "build": {k: list(v) if isinstance(v, tuple) else v for k, v in call_._asdict().items()},
                    "channel": channel, "audit": audit_word(record)})
    return out


def audit_word(record: dict) -> str:
    """The listing of a build's key (`lane_digest.build_record`) as the runner reads it."""
    inputs = record.get("inputs") or {}
    return shape_runner.encode_inputs([row[0] for row in inputs.get("files") or []],
                                      [row[0] for row in inputs.get("gitlinks") or []])


def audited(u: dict, word: str) -> dict:
    """The unit with its key's listing handed to the runner (`--inputs`, before the command). The
    key is made of the unit without it: the listing is a function of the key."""
    argv = list(u["argv"])
    at = argv.index("--")
    return {**u, "argv": argv[:at] + ["--inputs", word] + argv[at:]}


def keyed_argv(argv: list[str]) -> list[str]:
    """A unit's argv as its key holds it: without the listing `audited` handed the runner."""
    at = argv.index("--") if "--" in argv else len(argv)
    head = argv[:at]
    if "--inputs" in head:
        i = head.index("--inputs")
        head = head[:i] + head[i + 2:]
    return head + argv[at:]


class LedgerShapes:
    """The verdicts of shapes in the clone's receipt store (`gate_ledger.py`, "Build shapes")."""

    def __init__(self, root: Path) -> None:
        self.root = root

    def receipts(self, digest: str) -> list[dict]:
        import gate_ledger

        return gate_ledger.shape_receipts(self.root, digest)

    def keep(self, record: dict) -> None:
        import gate_ledger

        gate_ledger.write_shape_receipt(self.root, record)


class MemoryShapes:
    """The verdicts of shapes held in memory, oldest first: what a selftest keeps them in."""

    def __init__(self) -> None:
        self.held: dict[str, list[dict]] = {}

    def receipts(self, digest: str) -> list[dict]:
        return list(self.held.get(digest, []))

    def keep(self, record: dict) -> None:
        self.held.setdefault(record["digest"], []).append(record)


def _standing(store, digest: str) -> tuple[str | None, dict | None]:
    import gate_ledger

    measured = [r for r in store.receipts(digest) if r.get("verdict") in ("pass", "fail")]
    return gate_ledger.standing(gate_ledger.verdicts_of(measured)), (measured[-1] if measured else None)


def select(store, units_: list[dict], keys: dict[str, dict], inherit: bool = True
           ) -> tuple[list[str], list[dict], list[str]]:
    """(one line a shape, the units to compile, the names of the flaky ones). A shape with a pass at
    its key in `store` is inherited unless `inherit` is False, and every other compiles. A failure
    is never kept as a verdict that spares a run: it only marks its key to compile again, and a key
    that passed and failed (flaky) lends no pass, so it compiles on every run and that run's verdict
    is the shape's."""
    lines: list[str] = []
    run: list[dict] = []
    flaky: list[str] = []
    inherited = 0
    for u in units_:
        key = keys.get(u["name"])
        if key is None:
            run.append(u)
            lines.append(f"RUN        {u['name']}  no key was made for it")
            continue
        stands, last = _standing(store, key["digest"])
        if stands == "flaky":
            flaky.append(u["name"])
            run.append(u)
            lines.append(f"FLAKY      {u['name']}  passed and failed at key {key['digest'][:12]}; compiled again, "
                         f"and its pass is not inherited")
        elif stands == "pass" and inherit and last is not None:
            inherited += 1
            lines.append(f"INHERITED  {u['name']}  pass on {str(last.get('commit'))[:12]} (key {key['digest'][:12]})")
        else:
            run.append(u)
            why = (f"fail on {str(last.get('commit'))[:12]} (exit {last.get('exit')})" if stands == "fail" and last
                   else "compiled again: --no-inherit" if stands == "pass" else "no verdict")
            lines.append(f"RUN        {u['name']}  {why} at key {key['digest'][:12]}")
    lines.sort(key=lambda s: (not s.startswith("FLAKY"), not s.startswith("RUN"), s))
    lines.append(f"{SAY} {len(units_)} shape(s): {len(run)} to compile ({len(flaky)} of them flaky), "
                 f"{inherited} inherited")
    return lines, run, flaky


def shape_receipts_of(head: str, units_: list[dict], keys: dict[str, dict], results_text: str,
                      executor: dict, ended: str, tick: Callable[[], int]) -> list[dict]:
    """A receipt per unit of `units_` (those compiled) from bx's results file, under its key: a pass,
    a fail, or unmeasured (no result, a run bx did not take from the shape, or a machine with no
    standard library for the shape's target). `tick` orders receipts of one key."""
    import gate_ledger

    rows: dict[str, dict] = {}
    for line in results_text.splitlines():
        if line.strip():
            row = json.loads(line)
            rows[str(row.get("name"))] = row
    out: list[dict] = []
    for u in units_:
        key = keys.get(u["name"])
        if key is None:
            continue
        row = rows.get(u["name"])
        if row is None:
            verdict, status, why = "unmeasured", None, "bx reported no unit of it"
        else:
            verdict, status, why = gate_ledger.run_verdict(row)
            if status == NO_TARGET:
                verdict, why = "unmeasured", "the machine has no standard library for its target"
            elif status == UNAUDITED:
                verdict, why = "unmeasured", "it compiled, and what it read could not be read"
            elif status == UNSOUND:
                verdict, why = "unmeasured", "it compiled and read what its key leaves out; the key is unsound"
        out.append({
            "schema": gate_ledger.SCHEMA, "unit": "shape", "name": u["name"], "digest": key["digest"],
            "build": key.get("build"), "channel": key.get("channel"), "lanes": key.get("lanes"),
            "argv": keyed_argv(u["argv"]),
            "verdict": verdict, "exit": status, "unmeasured_why": why,
            "host": row.get("host") if row and isinstance(row.get("host"), str) else None,
            "executor": executor, "ended": ended, "commit": head, "recorded_ns": tick(),
        })
    return out


def held_lanes(made: list[dict]) -> list[str]:
    """The lanes that make a shape this run compiled and saw fail (`made`, its receipts): they wait
    for it to compile. A failure kept from an earlier run holds nothing, since its shape compiled
    again here, and an unmeasured shape holds nothing."""
    return sorted({lane for rec in made if rec.get("verdict") == "fail" for lane in rec.get("lanes") or []})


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


class Queries:
    """The python programs of the tree, and the gates run through `scripts/wz-verify.sh`, whose
    output a lane captures (`$(python3 x.py ...)`, `< <(python3 x.py ...)`), run while the plan
    is made: each once, in the directory of the root the lane runs it in, with the words the lane
    passes. The root's path in what one prints is read
    back as the root, so the plan says the same on every checkout. What a run printed is kept by
    the digest of what it reads (`lane_digest.program_digest`) and read back where that digest
    stands, so a program runs again only when something it reads moved; a run whose reads the
    reader cannot say is never kept."""

    def __init__(self, root: Path, commit: str) -> None:
        self.root = root
        self.commit = commit
        self.ran: dict[tuple, str | int] = {}
        self.seconds: dict[tuple, float] = {}
        #: the runs read back from the store, which ran no program
        self.kept = 0
        #: the keys made (`_digest`), and the seconds they took
        self.keyed = 0
        self.keying = 0.0
        #: why each run with no key has none: it runs every plan
        self.unkeyed: dict[tuple, str] = {}

    def _digest(self, cwd: str, env: list[str], argv: list[str], path: str) -> str | None:
        import lane_digest

        started = time.monotonic()
        try:
            got = lane_digest.program_digest(self.root, self.commit, path, argv, cwd=cwd, env=env)
        except (lane_digest.DigestError, lane_digest.GitError, lane_digest.lane_graph.GraphError,
                OSError, ValueError) as err:
            self.unkeyed[(cwd, tuple(env), tuple(argv))] = f"its reads could not be read: {err}"
            return None
        else:
            if got is None:
                self.unkeyed[(cwd, tuple(env), tuple(argv))] = lane_digest.UNKEYED.get(
                    (path, tuple(argv), cwd), "this reader cannot say what it reads")
            return got
        finally:
            self.keyed += 1
            self.keying += time.monotonic() - started

    def __call__(self, cwd: str, env: list[str], argv: list[str], path: str) -> str | int:
        import lane_digest

        key = (cwd, tuple(env), tuple(argv))
        if key in self.ran:
            return self.ran[key]
        digest = self._digest(cwd, env, argv, path)
        held = None if digest is None else lane_digest.stored_output(digest)
        if held is not None:
            self.kept += 1
            self.ran[key] = held
            return held
        real = str(self.root)
        words = [w.replace(ROOT, real) for w in argv]
        extra = dict(e.replace(ROOT, real).split("=", 1) for e in env)
        started = time.monotonic()
        try:
            done = subprocess.run(words, cwd=self.root / cwd, env={**os.environ, **extra},
                                  stdin=subprocess.DEVNULL, capture_output=True, text=True,
                                  timeout=QUERY_SECONDS, check=False)
        except (OSError, subprocess.TimeoutExpired):
            # Not the program's answer: a machine that could not start it or waited too long.
            self.ran[key] = -1
        else:
            out = done.stdout
            for prefix in sorted({real, str(self.root.resolve())}, key=len, reverse=True):
                out = out.replace(prefix, ROOT)
            self.ran[key] = out if done.returncode == 0 else done.returncode
            if digest is not None:
                lane_digest.store_output(digest, argv, self.ran[key])
        self.seconds[key] = time.monotonic() - started
        return self.ran[key]

    def spent(self) -> list[tuple[str, float]]:
        """Each run's command and seconds, one a run: a program run under two environments is
        two runs."""
        return [(f"cd {cwd or '.'} && " + " ".join(argv), secs)
                for (cwd, _, argv), secs in self.seconds.items()]

    def no_keys(self) -> list[tuple[str, str]]:
        """Each run with no key, as `spent` names it, and why it has none."""
        return [(f"cd {cwd or '.'} && " + " ".join(argv), why)
                for (cwd, _, argv), why in self.unkeyed.items()]

    def report(self) -> list[tuple[str, int]]:
        """Each program run, once whatever environment it was run under, with its exit."""
        out: list[tuple[str, int]] = []
        for (cwd, _, argv), got in self.ran.items():
            line = (f"cd {cwd or '.'} && " + " ".join(argv), got if isinstance(got, int) else 0)
            if line not in out:
                out.append(line)
        return out


def machine_function_problems(text: str, tree: Tree) -> list[str]:
    """Why a plan of the dispatch script `text` is refused for `MACHINE_FUNCTIONS`: each one the
    shell its lanes run in does not define. That shell holds the script's own functions and those
    of the files its code outside the functions sources, read as `read_lanes` reads that code, so a
    function stated once in a library the script shares with another program counts."""
    import lane_digest

    defs = lane_digest.parse_shell(text)
    shell = Evaluator(defs.funcs, tree)
    try:
        shell.run(read_shell(defs.top))
    except (ShellSyntax, _Return):
        # What the code outside the functions does not read sources nothing this reader sees; a
        # function it would have defined is said missing.
        pass
    return [f"{RUNCI} defines no function {name}, nor does a file it sources (MACHINE_FUNCTIONS)"
            for name in MACHINE_FUNCTIONS if not shell.defined(name)]


def read_plan(root: Path, only: list[str] | None = None) -> Plan:
    """The plan of the tree at HEAD, of the lanes `only` names or of every lane (runs git, cargo
    metadata, the planners the lanes use and the programs whose output a lane captures)."""
    from git_tree import GitTree

    spent: dict[str, float] = {}
    clock = time.monotonic()

    def lap(step: str) -> None:
        nonlocal clock
        now = time.monotonic()
        spent[step] = now - clock
        clock = now

    shells = dict(SHELL_READS)
    tree = GitTree(root, "HEAD")
    text = tree.text(RUNCI)
    if text is None:
        raise RuntimeError(f"{RUNCI} is not in HEAD")
    problems = machine_function_problems(text, tree)
    rule = tree.text(TEST_TARGET) or ""
    if "wz_test_args()" not in rule or '"$dir/$name.rs"' not in rule or '/files/"$name".rs' not in rule:
        problems.append(f"{TEST_TARGET} no longer states the two places test_target() reads")
    if problems:
        raise RuntimeError("; ".join(problems))
    names = read_compile_env(root, tree)
    lap("tree")
    hosted = runci_plan.hosted_runs(runci_plan.read_workflows())
    hosted_env = {lane: dict(h.env) for lane, h in hosted.items()}
    lap("workflows")
    providers: dict[str, Provider] = {LEGS_GATE: legs_provider, CENSUS_GATE: census_provider}
    pins: dict[str, list] = {}
    try:
        ws = read_workspace(root)
        providers[FEATURES_GATE] = features_provider(ws)
        pins["C1bf"] = c1bf_worlds(ws)
    except RuntimeError as err:
        pins["C1bf"] = [err]
    lap("workspace")
    queries = Queries(root, tree.commit)
    store = ReadingStore(plan_store.store(READINGS_STORE))
    marks = {LEGS_GATE: "the tree", CENSUS_GATE: "the tree"}
    if FEATURES_GATE in providers:
        marks[FEATURES_GATE] = _mark(repr(ws))
    readings, top = read_lanes(text, tree, only=only, pins=pins, providers=providers, names=names,
                               hosted_env=hosted_env, query=queries, store=store, marks=marks)
    lap("lanes")
    plan = make_plan(readings, top, queries.report())
    plan.spent = spent
    plan.query_runs = queries.spent()
    plan.query_kept = queries.kept
    plan.readings_kept = store.kept
    plan.fact_checks = {kind: (n, secs) for kind, (n, secs) in store.checks.items()}
    plan.query_keys = (queries.keyed, queries.keying)
    plan.query_unkeyed = queries.no_keys()
    plan.shell_reads = (SHELL_READS["lexed"] - shells["lexed"], SHELL_READS["remembered"] - shells["remembered"])
    return plan


#: How many of the slowest lanes and program runs `spent_lines` names.
SLOWEST = 5


def spent_lines(plan: Plan) -> list[str]:
    """Where the seconds of `read_plan` went: each step, the lanes' share of the programs run for a
    captured value and of the shell texts read, and the slowest lanes and runs."""
    total = sum(plan.spent.values())
    runs = sum(secs for _, secs in plan.query_runs)
    lexed, remembered = plan.shell_reads
    steps = ", ".join(f"{step} {secs:.1f} s" for step, secs in plan.spent.items())
    out = [f"{SAY} plan made in {total:.1f} s: {steps}; {len(plan.readings)} lane(s) read "
           f"({plan.readings_kept} read back from the store), "
           f"{len(plan.query_runs)} program run(s) for a captured value in {runs:.1f} s and "
           f"{plan.query_kept} read back from the store ({len(plan.queries)} distinct), {lexed} shell text(s) lexed and {remembered} read again "
           "from memory"]
    lanes = sorted(plan.readings.values(), key=lambda r: (-r.seconds, r.lane))[:SLOWEST]
    if lanes:
        out.append(f"{SAY} slowest lanes: " + ", ".join(f"{r.lane} {r.seconds:.1f} s" for r in lanes))
    slow = sorted(plan.query_runs, key=lambda q: (-q[1], q[0]))[:SLOWEST]
    if slow:
        out.append(f"{SAY} slowest program runs: " + "; ".join(f"{secs:.1f} s {cmd}" for cmd, secs in slow))
    if plan.fact_checks or plan.query_keys[0]:
        checks = sorted(plan.fact_checks.items(), key=lambda c: (-c[1][1], c[0]))
        out.append(f"{SAY} facts checked: "
                   + (", ".join(f"{n} {kind} in {secs:.1f} s" for kind, (n, secs) in checks) or "none")
                   + f"; {plan.query_keys[0]} program key(s) made in {plan.query_keys[1]:.1f} s")
    if plan.query_unkeyed:
        out.append(f"{SAY} programs with no key, run every plan: "
                   + "; ".join(f"{cmd} ({why})" for cmd, why in sorted(plan.query_unkeyed)))
    return out


# -- a unit ------------------------------------------------------------------------------------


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
        elif isinstance(status, int) and not isinstance(status, bool) and status not in UNMEASURED_STATUSES:
            # An UNSOUND shape compiled and read what its key leaves out: the key is wrong, and a
            # pass kept under it could be reused where the build reads something else.
            verdict = "UNSOUND" if status == UNSOUND else "FAIL"
            failed += 1
        else:
            verdict = "UNMEASURED"
            unmeasured += 1
        lines.append(f"{verdict:10} {u['name']}  {cmd}")
    lines.sort(key=lambda s: (not s.startswith(("FAIL", "UNSOUND")), not s.startswith("UNMEASURED"), s))
    lines.append(f"{SAY} {len(lines)} shape(s): {failed} FAIL, {unmeasured} UNMEASURED")
    return lines, (1 if failed else (UNMEASURED_EXIT if unmeasured else 0))


# -- the selftest ------------------------------------------------------------------------------

_FIXTURE_RUNCI = r'''#!/usr/bin/env bash
repo_root="$(git rev-parse --show-toplevel 2>/dev/null || true)"
cd "$repo_root" || exit 2
source scripts/lib/test_target.sh
# run_layer X layer_in_a_comment || overall=1
_runci_guarded_test() {
    local label="$1"
    shift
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
    _runci_guarded_test A cargo test -p wz-a --features "$feats" --lib --quiet -- some_filter || return 1
    cat <<'EOF'
cargo build -p not-a-call (a heredoc body)
EOF
    cargo clippy --manifest-path deploy/d/Cargo.toml --target thumbv7m-none-eabi -- -D warnings
    WZ_LIMIT_X=2 _runci_guarded_test A cargo test -p wz-a "${WZ_TEST_ARGS[@]}" --quiet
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
    _runci_guarded_test B env WZ_ZENOHD_BIN="$zenohd" cargo test -p wz-a "${WZ_TEST_ARGS[@]}" \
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
layer_d() {
    local mode
    if [[ -z "${WZ_FIXTURE_UNSET:-}" ]]; then
        mode=one
    else
        mode=two
    fi
    (cd crates && cargo build -p "wz-$mode")
    [[ -z "${WZ_FIXTURE_UNSET:-}" ]] || { cargo build -p never-either; }
    [[ -n "${WZ_FIXTURE_UNSET:-}" ]] || return 0
    cargo build -p never-reached
}
layer_e() {
    local plane="m3:cortex:thumbv7m-none-eabi" pm pc pt port flags
    IFS=':' read -r pm pc pt <<< "$plane"
    local -a vals=()
    mapfile -t vals < <(python3 -I scripts/lib/q.py --values "$pt")
    flags="$(python3 -I scripts/lib/q.py --flags)"
    port="$(realpath crates/wz-e/port)"
    (cd crates && env "${vals[@]}" RUSTFLAGS="$flags" WZ_PORT="$port" cargo build -p wz-e --target "$pt" `# a note` --quiet)
    for t in one two; do cargo test -p wz-e --test "$t" --no-run; done
    if cargo check -p wz-refused --features both; then
        echo "FAIL: it built" >&2
        fail=1
    fi
}
_f_subsets() {
    local base=x
    printf '%s\t%s\n' one "$base,a" two "$base"
}
layer_f() {
    local -a targets=(thumbv7m-none-eabi thumbv6m-none-eabi)
    local -a runnable=()
    local t name feats next=1 plane pn pv
    for t in "${targets[@]}"; do
        runnable+=("$t")
    done
    t="${runnable[next]}"
    cargo build -p wz-f --target "$t"
    while IFS=$'\t' read -r name feats; do
        (cd crates && cargo build -p "wz-$name" --features "$feats")
    done < <(_f_subsets)
    for plane in g:ga h:hb; do
        IFS=':' read -r pn pv <<< "$plane"
        cargo build -p "wz-$pn" --features "$pv"
        [[ "$pn" == g ]] || return 1
    done
    python3 -I scripts/lib/p.py --build --bundle b1
}
layer_g() {
    python3 -I scripts/lib/p.py --build --out "$(mktemp -d)"
    python3 -I scripts/lib/p.py --build --bundle "$(mktemp -d)"
}
run_layer A layer_a || overall=1
run_layer B layer_b || overall=1
run_layer C layer_c || overall=1
run_layer D layer_d || overall=1
run_layer E layer_e || overall=1
run_layer F layer_f || overall=1
run_layer G layer_g || overall=1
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
    "scripts/lib/q.py": "print()\n",
    "scripts/lib/p.py": "import subprocess\n# --print-cargo-argv\nsubprocess.run([\"cargo\", \"build\"])\n",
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

    # A lane's reading is timed; the selftest hands it a clock that stands still.
    def still() -> float:
        return 0.0

    # The lexer: a heredoc body, a comment, a conditional, a case arm and a nested function are
    # read as bash reads them.
    items = read_shell(
        "a=1 # c\nf() {\n  g() { cargo build; }\n  (cd x && y \"$(z)\")\n}\n"
        "cat <<EOF\ncargo test\nEOF\n[[ $a =~ ^(1|2)$ ]] && echo ok\n"
        "case $a in\n  1|2) echo one ;;\n  *) echo other ;;\nesac\nxs=(a \"b c\")\n")
    def heads_of(items: list) -> list:
        return [it.words[0] if isinstance(it, Cmd) else
                (it.name if isinstance(it, Func) else (it.kind if isinstance(it, Block) else it)) for it in items]

    heads = heads_of(items)
    expect("lexer items", heads == ["a=1", "f", "cat", "[[ $a =~ ^(1|2)$ ]]", "echo", "case", "echo", "echo",
                                    "esac", "xs=(a \"b c\")"], heads)
    inner = items[1].body
    expect("nested function and subshell", isinstance(inner[0], Func) and inner[1] == "(" and
           inner[-1] == ")", inner)
    try:
        read_shell("f() {\n echo 'unclosed\n}\n")
    except ShellSyntax:
        cases += 1
    else:
        raise AssertionError("an unclosed quote was read")
    loop = read_shell("for x in a b; do echo $x; done\n")
    expect("an operator ends the word before it", [c.words for c in loop] == [
        ["for", "x", "in", "a", "b"], ["do", "echo", "$x"], ["done"]], loop)
    group = read_shell("[[ -n x ]] || { echo no; return 1; }\nread -r a <<< \"$b\"\nmapfile -t c < <(d e)\n")
    expect("a group behind an operator, a here-string, a process substitution read",
           heads_of(group) == ["[[ -n x ]]", "group", "echo", "return", "}", "read", "mapfile"]
           and group[1].after == "||" and group[2].guarded and group[5].stdin == '"$b"'
           and group[6].feed == "d e", group)
    # A text is lexed once: read again it is the items of the first read, and one that does not
    # read is refused each time it is read.
    lexed = SHELL_READS["lexed"]
    again = read_shell("for x in a b; do echo $x; done\n")
    expect("a text read again is not lexed again", again is loop and SHELL_READS["lexed"] == lexed,
           (SHELL_READS, lexed))
    try:
        read_shell("f() {\n echo 'unclosed\n}\n")
    except ShellSyntax as err:
        expect("a text that does not read is refused again, with its reason", "quote" in str(err)
               or "closed" in str(err), err)
    else:
        raise AssertionError("an unclosed quote was read the second time")
    # Where a plan's seconds went: each step, the programs run, the texts lexed, the slowest first.
    timed = Plan({}, {"A": Reading("A", seconds=2.0), "B": Reading("B", seconds=5.0)}, [],
                 [("cd . && python3 q.py", 0)], spent={"tree": 1.0, "lanes": 7.0},
                 query_runs=[("cd . && python3 q.py", 1.0), ("cd x && python3 r.py", 3.0)], query_kept=3,
                 shell_reads=(4, 9), readings_kept=1)
    said = spent_lines(timed)
    expect("the plan says where its seconds went", said == [
        f"{SAY} plan made in 8.0 s: tree 1.0 s, lanes 7.0 s; 2 lane(s) read (1 read back from the store), "
        "2 program run(s) for a "
        "captured value in 4.0 s and 3 read back from the store (1 distinct), 4 shell text(s) lexed and 9 "
        "read again from memory",
        f"{SAY} slowest lanes: B 5.0 s, A 2.0 s",
        f"{SAY} slowest program runs: 3.0 s cd x && python3 r.py; 1.0 s cd . && python3 q.py"], said)
    timed.fact_checks, timed.query_keys = {"text": (40, 0.5), "query": (3, 2.0)}, (3, 1.5)
    timed.query_unkeyed = [("cd . && python3 q.py --x", "it builds core")]
    # Red if the facts a read-back costs are not said, slowest kind first, with the programs' keys,
    # or a program run every plan is not said with why it has no key.
    expect("the plan says what its facts cost", spent_lines(timed)[3:] == [
        f"{SAY} facts checked: 3 query in 2.0 s, 40 text in 0.5 s; 3 program key(s) made in 1.5 s",
        f"{SAY} programs with no key, run every plan: cd . && python3 q.py --x (it builds core)"],
        spent_lines(timed))

    tree = DictTree({**_FIXTURE_FILES, RUNCI: _FIXTURE_RUNCI})
    names = frozenset({"WZ_LIMIT_X", "WZ_PORT"})
    answers = {("scripts/lib/q.py", "--values", "thumbv7m-none-eabi"): "WZ_LIMIT_X=4\nOTHER=1\n",
               ("scripts/lib/q.py", "--flags"): "--remap-path-prefix=@ROOT@=/wz --remap-path-prefix /x=/y\n",
               ("scripts/lib/p.py", "--build", "--bundle", "b1", PRINT_CARGO_ARGV):
                   '{"cwd":"crates","env":{"WZ_LIMIT_X":"7"},"argv":["cargo","build","-p","wz-p"]}\n',
               ("scripts/lib/p.py", "--build", "--out", UNKNOWN_WORD, PRINT_CARGO_ARGV):
                   '{"cwd":".","env":{},"argv":["cargo","build","-p","wz-g2"]}\n'}

    asked: list[tuple[str, list[str]]] = []

    def query(cwd: str, env: list[str], argv: list[str], path: str) -> str | int:
        asked.append((path, argv))
        return answers.get(tuple(argv[2:]), 1) if cwd == "" and argv[:2] == ["python3", "-I"] else 1

    # A gate's run through the wrapper whose output a lane captures is asked as a program's is.
    gate_runci = ('#!/usr/bin/env bash\nlayer_w() {\n    local p\n    p="$(bash scripts/wz-verify.sh g)"\n'
                  '    (cd crates && cargo build -p "$p")\n}\nrun_layer W layer_w || overall=1\n')
    gate_tree = DictTree({"scripts/wz-verify.sh": "exec wz-verify \"$@\"\n", RUNCI: gate_runci})
    gate_asked: list[tuple[str, list[str]]] = []

    def gate_query(cwd: str, env: list[str], argv: list[str], path: str) -> str | int:
        gate_asked.append((path, argv))
        return "wz-g\n" if argv == ["bash", "scripts/wz-verify.sh", "g"] else 1

    gate_read, _ = read_lanes(gate_runci, gate_tree, clock=still, providers={}, query=gate_query)
    shown_w = [s.shown() for s, _ in gate_read["W"].shapes]
    # Red if the wrapper's run is read as a script whose output is unknown, so the package the
    # lane builds is unread, or the plan runs it with other words than the lane gives.
    expect("a gate's run a lane captures is what the plan's run of it prints",
           shown_w == ["cd crates && cargo check -p wz-g --keep-going --message-format=short"]
           and gate_asked == [("scripts/wz-verify.sh", ["bash", "scripts/wz-verify.sh", "g"])],
           (shown_w, gate_asked))
    readings, top = read_lanes(_FIXTURE_RUNCI, tree, clock=still, names=names, providers={}, query=query)
    # Red when a lane is read back where something it read moved, or read again where nothing did.
    with tempfile.TemporaryDirectory(prefix="wz-readings-") as kept_dir:
        first_store = ReadingStore(plan_store.store(READINGS_STORE, {plan_store.ENV: kept_dir, "WZ_ARTIFACT_ROOT": kept_dir}), still)
        first, _ = read_lanes(_FIXTURE_RUNCI, tree, clock=still, names=names, providers={}, query=query, store=first_store)
        records = Path(kept_dir) / READINGS_STORE
        first_records = {p: p.read_bytes() for p in records.rglob("*") if p.is_file()}
        again = ReadingStore(plan_store.store(READINGS_STORE, {plan_store.ENV: kept_dir, "WZ_ARTIFACT_ROOT": kept_dir}), still)
        second, _ = read_lanes(_FIXTURE_RUNCI, tree, clock=still, names=names, providers={}, query=query, store=again)
        expect("every lane read again with nothing moved is read back, the same reading",
               first_store.made == len(first) and again.kept == len(first) and again.made == 0
               and second == first, (first_store.made, again.kept, again.made))

        def read_of(lane: str) -> set[str]:
            key = again.key(lane, _FIXTURE_RUNCI, [[None], [], sorted(names)])
            facts = again.variants(lane, key)[0]["facts"]
            return {name for kind, name, _ in facts if kind == "text"}

        only_e = sorted(read_of("E") - read_of("D"))
        moved_tree = DictTree({**_FIXTURE_FILES, RUNCI: _FIXTURE_RUNCI,
                               only_e[0]: (tree.text(only_e[0]) or "") + "\n# moved\n"})
        third = ReadingStore(plan_store.store(READINGS_STORE, {plan_store.ENV: kept_dir, "WZ_ARTIFACT_ROOT": kept_dir}), still)
        third_got, _ = read_lanes(_FIXTURE_RUNCI, moved_tree, clock=still, names=names, providers={}, query=query,
                                  store=third)
        expect("a file one lane read moves that lane alone", bool(only_e) and third.made == 1
               and third.kept == len(first) - 1 and third_got["D"] == first["D"],
               (only_e, third.made, third.kept))
        fourth = ReadingStore(plan_store.store(READINGS_STORE, {plan_store.ENV: kept_dir, "WZ_ARTIFACT_ROOT": kept_dir}), still)
        read_lanes(_FIXTURE_RUNCI, tree, clock=still, names=frozenset({"WZ_PORT"}), providers={}, query=query, store=fourth)
        expect("what every lane is given moves every lane", fourth.kept == 0 and fourth.made == len(first),
               (fourth.kept, fourth.made))

        def other_query(cwd: str, env: list[str], argv: list[str], path: str) -> str | int:
            got = query(cwd, env, argv, path)
            return got + "WZ_LIMIT_X=9\n" if isinstance(got, str) and "WZ_LIMIT_X=4" in got else got

        fifth = ReadingStore(plan_store.store(READINGS_STORE, {plan_store.ENV: kept_dir, "WZ_ARTIFACT_ROOT": kept_dir}), still)
        fifth_got, _ = read_lanes(_FIXTURE_RUNCI, tree, clock=still, names=names, providers={}, query=other_query, store=fifth)
        expect("a program's new answer moves the lanes that asked it", 0 < fifth.made < len(first)
               and fifth_got["E"] != first["E"], (fifth.made, fifth.kept))
        # Red if a reading's record is written again with other bytes, or the index lives among
        # the records: a record's name holds the lane, its key and its facts, so a reading of other
        # facts is another record, and the index of the lane alone moves.
        now_records = {p: p.read_bytes() for p in records.rglob("*") if p.is_file()}
        expect("a kept reading's name holds one content, and the records' tree holds records alone",
               first_records and set(first_records) < set(now_records)
               and all(now_records[p] == b for p, b in first_records.items())
               and all(set(json.loads(b)) == {"lane", "key", "facts", "reading"} for b in now_records.values()),
               sorted(str(p) for p, b in first_records.items() if now_records.get(p) != b))
        expect("no store keeps nothing", ReadingStore(None, still).lookup("E", "k", tree, query, {}) is None)
        counted: list[str] = []

        def counting(cwd: str, env: list[str], argv: list[str], path: str) -> str | int:
            counted.append(path)
            return 0

        asking = json.dumps(["", [], ["python3", "q.py"], "q.py"])
        once, marks0 = ReadingStore(None, still), {}
        got = [once._fact("query", asking, tree, counting, marks0) for _ in range(2)]
        got.append(once._fact("query", asking, moved_tree, counting, marks0))
        # Red if a fact is checked again for each lane that holds it, or kept past the tree it
        # was checked against.
        expect("a fact is checked once against one tree", len(counted) == 2 and got[0] == got[1] == got[2]
               and once.checks["query"][0] == 2, (counted, once.checks))
    # Red if a run is asked without the tree path of the program it runs (the key of its output).
    expect("each program run is asked with its path in the tree", asked and all(
        path.endswith(".py") and not path.startswith(("/", ROOT)) and any(w.endswith(path) for w in argv)
        for path, argv in asked), asked)
    expect("lanes in the table's order, a commented line none",
           list(readings) == ["A", "B", "C", "D", "E", "F", "G"], list(readings))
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
    d = readings["D"]
    shown_d = [s.shown() for s, _ in d.shapes]
    expect("lane D: a decided test runs one arm, skips a group, and a return it reaches ends the lane",
           shown_d == ["cd crates && cargo check -p wz-one --keep-going --message-format=short"]
           and d.status() == "DERIVED", (shown_d, d.unread))
    e = readings["E"]
    shown_e = sorted(s.shown() for s, _ in e.shapes)
    want_e = sorted([
        "cd . && cargo check -p wz-e --test one --keep-going --message-format=short",
        "cd . && cargo check -p wz-e --test two --keep-going --message-format=short",
        "cd crates && env RUSTFLAGS= WZ_LIMIT_X=4 WZ_PORT=@ROOT@/crates/wz-e/port cargo check -p wz-e "
        "--target thumbv7m-none-eabi --keep-going --message-format=short",
    ])
    expect("lane E: a here-string read at an IFS, a query's lines, its flags without the path maps, "
           "a path, a note in backquotes, a for on one line", shown_e == want_e and e.unread == [],
           (shown_e, e.unread))
    expect("lane E: a build whose success the lane refuses is no shape, and is said",
           [command for _, command in e.negative] == ["cargo check -p wz-refused --features both"], e.negative)
    f = readings["F"]
    shown_f = sorted(s.shown() for s, _ in f.shapes)
    targets_f = sorted(x.split("--target ")[1].split()[0] for x in shown_f if "-p wz-f " in x)
    expect("lane F: an element of a computed index is any element, one shape each",
           targets_f == ["thumbv6m-none-eabi", "thumbv7m-none-eabi"], shown_f)
    pairs_f = sorted((x.split("-p ")[1].split()[0], x.split("--features ")[1].split()[0])
                     for x in shown_f if "--features " in x)
    expect("lane F: a while-read of printf's lines and a for's here-string read, one iteration at a "
           "time: each name keeps its own features", pairs_f == [
               ("wz-g", "ga"), ("wz-h", "hb"), ("wz-one", "a,x"), ("wz-two", "x")], pairs_f)
    expect("lane F: the builds a program prints for this run of it are the lane's",
           any(x.startswith("cd crates") and "-p wz-p " in x and "WZ_LIMIT_X=7" in x for x in shown_f)
           and f.status() == "DERIVED", (shown_f, [(u.where, u.why) for u in f.unread]))
    g = readings["G"]
    shown_g = [s.shown() for s, _ in g.shapes]
    expect("lane G: a word the lane computes that decides nothing of a program's builds leaves them "
           "read; one it refuses for is read from its code",
           len(shown_g) == 1 and "-p wz-g2 " in shown_g[0] and g.status() == "PARTIAL"
           and any("p.py spawns cargo" in u.why for u in g.unread), (shown_g, [u.why for u in g.unread]))
    expect("printf: the format again for each set of its arguments, its escapes, %%",
           _printed("%s\\t%s\\n", ["a", "b", "c"]) == "a\tb\nc\t\n" and _printed("x%%", []) == "x%"
           and _printed("%d", ["1"]) is None and _echoed(["printf", "-v", "v", "%s", "a"]) is None,
           _printed("%s\\t%s\\n", ["a", "b", "c"]))

    class _Named:
        def __init__(self, n: str) -> None:
            self.n = n

        def name(self) -> str:
            return self.n

    rows = history_rows('{"name":"a","secs":12.5,"exit":0,"host":"h"}\n{"name":"b","secs":3,"exit":3}\nx\n',
                        "2026-01-01T00:00:00Z")
    expect("a run's times recorded, a shape with no standard library for its target no time",
           len(rows) == 2 and read_history("\n".join(rows)) == {"a": [12.5]}, rows)
    timed = timing_lines([_Named("a"), _Named("b"), _Named("c")],  # type: ignore[list-item]
                         lambda s: "deploy/d" if s.name() == "c" else "crates",
                         {"a": [10.0, 30.0, 20.0], "c": [5.0]})
    expect("the expected time: a median a shape, added in a workspace, the longest workspace the wall",
           timed == [f"{SAY} expected compile time 25 s of shapes with a past run, at least 20 s wall "
                     "(the longest workspace, its shapes one at a time); 1 shape(s) never run",
                     "TIME crates: 2 shape(s), one at a time; 1 with a past run, expected 20 s; 1 never run",
                     "TIME deploy/d: 1 shape(s), one at a time; 1 with a past run, expected 5 s"], timed)
    try:
        read_lanes(_FIXTURE_RUNCI, tree, clock=still, only=["Z"], providers={})
    except ValueError:
        cases += 1
    else:
        raise AssertionError("a lane the table does not run was read")
    # The host's triple is a function of a library the dispatch script sources, as the pico C
    # library's builds state it once for the lanes and the fixtures' recipe.
    host_lib = "scripts/lib/builds.sh"
    host_def = 'rust_host_triple() {\n    rustc -vV | sed -n "s/^host: //p"\n}\n'
    sourcing = f"#!/usr/bin/env bash\nsource {host_lib}\nlayer_h() {{\n    :\n}}\nrun_layer H layer_h || overall=1\n"
    got = machine_function_problems(sourcing, DictTree({RUNCI: sourcing, host_lib: host_def}))
    # Red if only the dispatch script's own text is read for the definition, which refuses every
    # plan of a tree that states the function once in the library it sources.
    expect("a machine function a sourced library defines is defined", got == [], got)
    got = machine_function_problems(sourcing, DictTree({RUNCI: sourcing, host_lib: "other() {\n    :\n}\n"}))
    # Red if a plan is made while neither the script nor what it sources defines the function, so
    # the plan's host stands for a call that fails where the lane runs.
    expect("a machine function nothing defines refuses the plan",
           len(got) == 1 and "rust_host_triple" in got[0], got)
    unsourced = sourcing.replace(f"source {host_lib}\n", "")
    got = machine_function_problems(unsourced, DictTree({RUNCI: unsourced, host_lib: host_def}))
    # Red if a library the script does not source counts: its functions are not the lanes' shell's.
    expect("a library the script does not source defines nothing for it",
           len(got) == 1 and "rust_host_triple" in got[0], got)
    ev = Evaluator({}, tree)
    ev.frames[0].vars["w"] = ["abi/a,abi/b"]
    word = r'"${w//abi\//}"'
    expect("a substitution whose pattern holds an escaped slash", ev.expand(word, split=False) == [["a,b"]],
           ev.expand(word, split=False))

    # A value given to a computed call, one evaluation a value, as a lane's own planner gives it.
    pinned, _ = read_lanes(_FIXTURE_RUNCI, tree, clock=still, only=["B"], names=names, providers={},
                           pins={"B": [{"crate": ["wz-c"]}, {"crate": ["wz-d"]}]})
    got = sorted(s.shown() for s, _ in pinned["B"].shapes if s.kind == "clippy")
    expect("pinned values", got == [
        f"cd crates && cargo clippy -p {c} --all-targets --keep-going --message-format=short -- -D warnings"
        for c in ("wz-c", "wz-d")], got)
    expect("pinned values leave nothing unread", not any("crate" in u.why for u in pinned["B"].unread),
           [u.why for u in pinned["B"].unread])
    refused, _ = read_lanes(_FIXTURE_RUNCI, tree, clock=still, only=["C"], providers={},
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
    s = call(["test", "-p", "x", "--test", mark("Q", "target")])
    expect("a test target the text computes is checked with every test target", isinstance(s, Shape)
           and s.selectors == ("--tests",), s)
    expect("a computed toolchain of a read is no finding", call(["+" + mark("Q", "c"), "fmt", "--all"]) is None)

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
    expect("a unit", u["exclusive"] == ["cargo-target:crates"] and u["unmeasured_status"] == [NO_TARGET, UNAUDITED]
           and u["argv"][:6] == ["python3", "-I", RUNNER, "--cwd", "crates", "--"]
           and re.fullmatch(r"clippy:x:[0-9a-f]{8}", u["name"]), u)
    paths = ["crates", ".", "deploy/mcu-qemu-demo", "deploy/zephyr-app/rust", "a:b", "a/b", "a_b",
             "a_2fb", "sp ace/é", "x" * 200, "y" * 200]
    keys = [target_key(p) for p in paths]
    expect("every workspace's key is a bx name, and no two workspaces share one",
           all(BX_NAME.fullmatch(k) for k in keys) and len(set(keys)) == len(keys), keys)
    expect("a workspace's key reads as its path", keys[2] == "cargo-target:deploy:mcu-qemu-demo"
           and keys[0] == "cargo-target:crates" and keys[1] == "cargo-target:.", keys[:3])
    emitted = [unit(clip, p) for p in paths] + [unit(t1, "crates")]
    expect("every unit a plan emits passes bx's plan-line reader", bx_name_problems(emitted) == [],
           bx_name_problems(emitted))
    expect("the key bx refused is refused here too",
           bx_name_problems([{**u, "exclusive": ["cargo-target:deploy/mcu-qemu-demo"]}]) != []
           and bx_name_problems([{**u, "name": "z" * 129}]) != [])
    moved = call(["-C", "deploy/d", "check", "-p", "x"], cwd="")
    expect("cargo -C runs the unit in its directory, which is in its name",
           isinstance(moved, Shape) and moved.cwd == "deploy/d" and moved.shown().startswith("cd deploy/d && ")
           and moved.name() != call(["check", "-p", "x"], cwd="").name(), moved)
    expect("a -C that leaves the tree is said", isinstance(call(["-C", "../x", "check"], cwd=""), str)
           and isinstance(call(["-C@ROOT@/crates", "check", "-p", "x"], cwd="deploy"), Shape))

    def handed(u: dict) -> tuple[list[str], list[str]]:
        argv = u["argv"]
        k = argv.index("--")
        return [argv[i + 1] for i in range(k) if argv[i] == "--env"], argv[k + 1:]

    rendered = [unit(s, workspace_of(tree, s)) for r in readings.values() for s, _ in r.shapes]
    ran = [shape_runner.bound(Path("/r"), *handed(u), lambda: "x86_64-unknown-linux-gnu") for u in rendered]
    expect("no unit runs with @ROOT@ or the host's placeholder left in a word or a value",
           len(ran) > 5 and not any(ROOT in w or HOST in w for env, argv in ran for w in [*env.values(), *argv]),
           [argv for _, argv in ran])
    expect("@ROOT@ is the checkout the unit runs in, the host the toolchain's there",
           any(env.get("WZ_PORT") == "/r/crates/wz-e/port" for env, _ in ran)
           and any("x86_64-unknown-linux-gnu" in argv for _, argv in ran), ran)
    expect("a name is a function of the command", clip.name() == call(
        ["clippy", "--all-targets", "-p", "x", "--", "-D", "warnings"]).name())

    legs_text = row_table.legs_text(["wz-a|hook|f2,f1|--test=own",
                                     "wz-a|lane|-default,@env:WZ_K=v,g|--test-target=it",
                                     "wz-b|lane|h|mod::"])
    legs_tree = DictTree({**_FIXTURE_FILES, row_table.LEGS_TABLE: legs_text})
    calls, unread = legs_provider(legs_tree, ["--all-legs"], "here")
    expect("the legs as the gate spells them", [(c.env, c.argv) for c in calls] == [
        (["WZ_K=v"], ["test", "-p", "wz-a", "--no-default-features", "--features", "g", "--test", "it"]),
        ([], ["test", "-p", "wz-a", "--features", "f1,f2", "--test", "own"]),
        ([], ["test", "-p", "wz-b", "--features", "h"]),
    ] and unread == [], (calls, unread))
    calls, _ = legs_provider(legs_tree, [], "here")
    expect("with no argument, the hook rows", len(calls) == 1)
    calls, unread = census_provider(legs_tree, ["--census"], "here")
    expect("the census is said", calls == [] and len(unread) == 1 and unread[0].where == "here", (calls, unread))
    # Red if the features gate is read as clippying a member's default or library configuration,
    # or a consumer shape, which only Layer C1bf plans.
    feats = features_provider(Workspace([("p", "all", ["--all-targets", "--all-features"]),
                                         ("q", "tokio", ["--lib", "--features", "t"]),
                                         ("q", C1BF_DEFAULT_LABEL, ["--all-targets"]),
                                         ("q", C1BF_LIBRARY_LABEL, ["--lib"]),
                                         ("q", C1BF_CONSUMER_PREFIX + "app", ["--release"])],
                                        [("p", "all-targets"), ("q", "sets"), ("w", "excluded")], ["Z=1"]))
    calls, _ = feats(tree, [], "here")
    expect("the features gate's members at their tiers", [(c.env, c.argv[:4]) for c in calls] == [
        ([], ["clippy", "-p", "p", "--all-features"]), (["Z=1"], ["clippy", "-p", "q", "--lib"])], calls)

    expect("compile environment names", compile_env_names([
        ("a/src/x.rs", 'const N: &str = match option_env!("WZ_N") { _ => "" }; env!( "WZ_M");'),
        ("a/build.rs", 'const K: &str = "WZ_K"; println!("cargo:rerun-if-env-changed=OTHER");'),
        ("a/src/y.rs", 'std::env::var("WZ_RUNTIME_ONLY")'),
    ]) == {"WZ_N", "WZ_M", "WZ_K", "OTHER"})

    lines, rc = report(json.dumps(u) + "\n" + json.dumps(unit(t1, "crates")) + "\n",
                       json.dumps({"name": u["name"], "exit": 0}) + "\n" + json.dumps({"name": t1.name(), "exit": 101}))
    expect("a report puts a failure first", rc == 1 and lines[0].startswith("FAIL") and lines[1].startswith("PASS"), lines)
    lines, rc = report(json.dumps(u) + "\n", "")
    expect("a unit with no result is not measured", rc == UNMEASURED_EXIT and lines[0].startswith("UNMEASURED"), lines)

    import lane_digest

    rooted = call(["check", "--manifest-path", "@ROOT@/deploy/d/Cargo.toml", "--no-default-features",
                   "--features", "a"], cwd="crates")
    every = call(["clippy", "-p", "x", "--all-features"])
    bc, be = build_call(rooted), build_call(every)
    # Red when a shape's call is keyed by other packages or features than it builds: a manifest
    # under @ROOT@ read from the shape's directory, the default set kept where it is turned off, or
    # every feature narrowed to none.
    expect("a shape's call is what it builds", isinstance(bc, lane_digest.Call)
           and posixpath.normpath(posixpath.join(bc.cwd or "", bc.manifest or "")) == "deploy/d/Cargo.toml"
           and bc.default is False and bc.features == ("a",) and isinstance(be, lane_digest.Call)
           and be.packages == ("x",) and be.features is None and be.default, (bc, be))
    store = MemoryShapes()
    head = "c" * 40
    su = [{"name": f"check:{n}:0000000{i}", "argv": [*RUN, "--cwd", ".", "--", "cargo", "check"]}
          for i, n in enumerate("abcd")]
    sk = {x["name"]: {"name": x["name"], "digest": f"{i}" * 64, "lanes": [f"L{i}"], "build": {},
                      "channel": "1.90" if i == 0 else None}
          for i, x in enumerate(su)}
    ticks = itertools.count(1)

    def keep(units_: list[dict], keys: dict[str, dict], *rows: tuple[int, object]) -> list[dict]:
        made = shape_receipts_of(head, units_, keys, "".join(json.dumps({"name": su[i]["name"], "exit": e}) + "\n"
                                                             for i, e in rows),
                                 {"kind": "author"}, "t", lambda: next(ticks))
        for rec in made:
            store.keep(rec)
        return made

    _lines, run, flaky = select(store, su, sk)
    # Red when a shape with no receipt at its key is inherited.
    expect("with no receipt every shape compiles", run == su and flaky == [], [x["name"] for x in run])
    made = keep(su, sk, (0, 0), (1, 101), (2, NO_TARGET))
    # Red when a run with no standard library for its target, or no result, is read as a verdict.
    expect("a pass, a fail, and unmeasured for no target and for no result",
           [r["verdict"] for r in made] == ["pass", "fail", "unmeasured", "unmeasured"]
           and all(r["digest"] == sk[r["name"]]["digest"] and r["commit"] == head for r in made), made)
    # Red when a receipt lacks what its key was made of: whoever reads the store later recomputes
    # the key at another commit from the call, the command and the channel.
    expect("a receipt carries the call, the command and the channel of its key",
           made[0]["channel"] == "1.90" and made[1]["channel"] is None and made[0]["argv"] == su[0]["argv"]
           and made[0]["build"] == {}, made[0])
    _lines, run, flaky = select(store, su, sk)
    # Red when a pass is not kept by its key, or a fail is reused.
    expect("a shape with a pass at its key is inherited; a failed, unmeasured or unrun one compiles",
           [x["name"] for x in run] == [su[1]["name"], su[2]["name"], su[3]["name"]], [x["name"] for x in run])
    moved = {**sk, su[0]["name"]: {**sk[su[0]["name"]], "digest": "e" * 64}}
    _lines, run, _f = select(store, su, moved)
    # Red when a pass is reused by the shape's name and not its key: the repair moved it.
    expect("a shape whose key moved compiles again", su[0] in run, [x["name"] for x in run])
    _lines, run, _f = select(store, su, sk, inherit=False)
    expect("without inheritance every shape compiles", run == su)
    # Red when the lanes held are not those of a failed shape: an unmeasured shape holds none.
    expect("the lanes of a failed shape are held, and no other", held_lanes(made) == ["L1"], held_lanes(made))
    again = keep(su[:1], sk, (0, 1))
    # Red when a failure an earlier run kept holds a lane: its shape compiled again in this run.
    expect("only what this run saw fail holds its lanes", held_lanes(again) == ["L0"], held_lanes(again))
    lines, run, flaky = select(store, su, sk)
    # Red when a key that passed and failed is inherited, or held without a run: a failure only
    # marks its key to compile again, and the run decides.
    expect("a key that passed and failed compiles again and lends no pass",
           flaky == [su[0]["name"]] and su[0] in run and lines[0].startswith("FLAKY"), (flaky, lines[:1]))
    expect("the summary counts each state",
           lines[-1].endswith("4 shape(s): 4 to compile (1 of them flaky), 0 inherited"), lines[-1])
    # The listing a unit hands the runner is its key's (`audit_word` of the key's record).
    rec = {"inputs": {"files": [["crates/a/src/lib.rs", "100644", "1" * 40]], "gitlinks": [["vendor/sub", "2" * 40]],
                      "lock": []}}
    plain_argv = [*RUN, "--cwd", "crates", "--", "cargo", "check", "-p", "a"]
    unit_ = audited({"name": "n", "argv": plain_argv}, audit_word(rec))
    # Red if the listing is not handed to the runner, or the key is read with it: the listing is a
    # function of the key, and a receipt keeps the argv its key was made of.
    expect("a unit hands its key's listing to the runner, and its key's argv is without it",
           unit_["argv"][5:7] == ["--inputs", audit_word(rec)] and keyed_argv(unit_["argv"]) == plain_argv
           and shape_runner.parse(unit_["argv"][len(RUN):])[3] == audit_word(rec)
           and shape_runner.decode_inputs(audit_word(rec)) == (frozenset({"crates/a/src/lib.rs"}), ("vendor/sub",)),
           unit_["argv"][:7])
    # Red if a test target is named after the place that holds it where its [[test]] table names it.
    named_tree = DictTree({
        "crates/m/Cargo.toml": ('[package]\nname = "m"\n\n[[test]]\nname = "m_it"\npath = "tests/it/main.rs"\n\n'
                                '[[test]]\nname = "m_one"\npath = "tests/one.rs"\n\n[dependencies]\n'),
        "crates/m/tests/it/main.rs": "mod files;\n", "crates/m/tests/it/files/f.rs": "",
        "crates/m/tests/one.rs": "", "crates/m/tests/two.rs": "",
    })
    expect("a test file's target is the one its [[test]] table names, else cargo's",
           [test_target(named_tree, "m", n) for n in ("f", "one", "two", "none")] == ["m_it", "m_one", "two", None],
           [test_target(named_tree, "m", n) for n in ("f", "one", "two", "none")])
    print(f"preflight_shapes selftest: {cases} cases pass")
    return 0


def _json_lines(path: str) -> list[dict]:
    p = Path(path)
    return [json.loads(line) for line in p.read_text(encoding="utf-8").splitlines() if line.strip()] if p.is_file() else []


def verdicts_main(root: Path, ns: argparse.Namespace) -> int:
    """`select` and `receipts`: the shapes' verdicts in the clone's receipt store."""
    import gate_ledger

    store = LedgerShapes(root)
    keys = {k["name"]: k for k in _json_lines(ns.keys)}
    units_ = _json_lines(ns.units)
    if ns.cmd == "select":
        lines, run, _flaky = select(store, units_, keys, inherit=not ns.no_inherit)
        print("\n".join(line for line in lines if not line.startswith("INHERITED")))
        if ns.run_out is not None:
            Path(ns.run_out).write_text("".join(json.dumps(u, separators=(",", ":")) + "\n" for u in run),
                                        encoding="utf-8")
        return 0
    results = Path(ns.results)
    made = shape_receipts_of(ns.head, units_, keys, results.read_text(encoding="utf-8") if results.is_file() else "",
                             {"kind": "author", "clone": gate_ledger.clone_id(root)}, gate_ledger.now(),
                             gate_ledger.recorded_ns)
    if ns.held_out is not None:
        Path(ns.held_out).write_text(",".join(held_lanes(made)), encoding="utf-8")
    try:
        moved = gate_ledger.resolve(root, "HEAD") != ns.head or not gate_ledger.tree_is_clean(root)
    except gate_ledger.LedgerError as err:
        print(f"{SAY} {err}; no verdict of a shape is kept", file=sys.stderr)
        return 1
    if moved:
        print(f"{SAY} the checkout is not the clean {ns.head[:12]} the shapes were keyed at; no verdict of a "
              f"shape is kept", file=sys.stderr)
        return 1
    for rec in made:
        store.keep(rec)
    counts: dict[str, int] = {}
    for rec in made:
        counts[rec["verdict"]] = counts.get(rec["verdict"], 0) + 1
    print(f"{SAY} kept the verdict of {len(made)} shape(s) by key: "
          + (", ".join(f"{n} {v}" for v, n in sorted(counts.items())) or "none"))
    return 0


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if args == ["--selftest"]:
        return selftest()
    root = HERE.parents[1]
    ap = argparse.ArgumentParser(description="the cargo build shapes of the lanes (see the docstring)")
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("plan", "units", "check"):
        sp = sub.add_parser(name)
        sp.add_argument("--lanes", default=None,
                        help="the lanes to read, comma-separated, a part (`C1h:2`) as its lane "
                             "(default: every lane)")
        if name == "units":
            sp.add_argument("--keys-out", default=None,
                            help="write each unit's key S(s, t) here, one JSON object a line")
        if name != "units":
            sp.add_argument("--history", default=None,
                            help="the shapes' past times (`record`); the plan says the time the shapes "
                                 "are expected to take")
    rp = sub.add_parser("report")
    rp.add_argument("--units", required=True)
    rp.add_argument("--results", required=True)
    hp = sub.add_parser("record")
    hp.add_argument("--results", required=True)
    hp.add_argument("--history", required=True)
    sel = sub.add_parser("select")
    sel.add_argument("--units", required=True)
    sel.add_argument("--keys", required=True)
    sel.add_argument("--run-out", default=None, help="write the units to compile here (JSON Lines)")
    sel.add_argument("--no-inherit", action="store_true", help="compile every shape, a pass at its key or not")
    kp = sub.add_parser("receipts")
    kp.add_argument("--units", required=True)
    kp.add_argument("--keys", required=True)
    kp.add_argument("--results", required=True)
    kp.add_argument("--head", required=True)
    kp.add_argument("--held-out", default=None,
                    help="write here, comma-separated, the lanes of the shapes this run saw fail")
    ns = ap.parse_args(args)
    if ns.cmd in ("select", "receipts"):
        return verdicts_main(root, ns)
    if ns.cmd == "record":
        results = Path(ns.results)
        rows = history_rows(results.read_text(encoding="utf-8") if results.is_file() else "",
                            time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()))
        with open(ns.history, "a", encoding="utf-8") as fh:
            fh.writelines(row + "\n" for row in rows)
        print(f"{SAY} {len(rows)} shape time(s) recorded in {ns.history}")
        return 0
    if ns.cmd == "report":
        lines, rc = report(Path(ns.units).read_text(encoding="utf-8"),
                           Path(ns.results).read_text(encoding="utf-8") if Path(ns.results).is_file() else "")
        print("\n".join(lines))
        return rc
    # A part of a lane (`gate_ledger.py plan --ids-out` names one as `lane:part`) is read as its
    # lane: the shapes of every part compile it.
    only = None if ns.lanes is None else sorted({x.split(":")[0] for x in ns.lanes.split(",") if x})
    try:
        plan = read_plan(root, only)
    except (RuntimeError, ValueError, OSError) as err:
        print(f"{SAY} no plan: {err}", file=sys.stderr)
        return 2
    print("\n".join(spent_lines(plan)), file=sys.stderr)
    if ns.cmd == "units":
        from git_tree import GitTree

        tree = GitTree(root, "HEAD")
        made = units(plan, tree)
        problems = bx_name_problems(made)
        for problem in problems:
            print(f"{SAY} no plan: {problem}", file=sys.stderr)
        if problems:
            return 2
        if ns.keys_out is not None:
            import lane_digest

            try:
                keys = shape_keys(plan, tree, root)
            except (lane_digest.DigestError, lane_digest.GitError, lane_digest.lane_graph.GraphError) as err:
                print(f"{SAY} no key of the shapes: {err}", file=sys.stderr)
                return 2
            lane_digest.keep_stores()
            words = {k["name"]: k.pop("audit") for k in keys}
            made = [audited(u, words[u["name"]]) if u["name"] in words else u for u in made]
            Path(ns.keys_out).write_text("".join(json.dumps(k, separators=(",", ":")) + "\n" for k in keys),
                                         encoding="utf-8")
        for u in made:
            print(json.dumps(u, separators=(",", ":")))
        return 0
    lines = plan_lines(plan)
    if ns.history is not None:
        from git_tree import GitTree

        tree = GitTree(root, "HEAD")
        past = Path(ns.history)
        history = read_history(past.read_text(encoding="utf-8") if past.is_file() else "")
        lines[1:1] = timing_lines(order(plan.shapes), lambda s: workspace_of(tree, s), history)
    if ns.cmd == "check":
        lines = [line for line in lines if not line.startswith(("SHAPE ", "LANE "))]
    print("\n".join(lines))
    if ns.cmd == "check" and plan.underived():
        print(f"{SAY} FAIL -- {len(plan.underived())} part(s) of the lanes are not derived (above)",
              file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
