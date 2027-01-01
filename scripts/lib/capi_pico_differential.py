#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- every function a program written against zenoh-pico's headers
can make the dynamic linker resolve in zenoh-pico's reference build, held to a table of the input
classes of its parameters, each cell compared against zenoh-pico or exempt with a reason, the
number of functions not yet compared held as a ratchet, and each such function wz does not export
red as missing.

Design: docs/capi-pico-differential.md, sections 2, 3, 5 and 9.4 (the cell runner).

    capi_pico_differential.py --check      the findings of the tree, then the numbers
    capi_pico_differential.py --selftest   every rule on fixtures, and the mutations of the real
                                           tables that must turn the check red
    capi_pico_differential.py --added BASE..HEAD
                                           the lines HEAD adds to the not-compared list that its
                                           drawn list did not gain
    capi_pico_differential.py --draw TREE  the reference drawn from a tree built once, written
    capi_pico_differential.py --drawn TREE the committed reference against the one drawn from TREE
    capi_pico_differential.py --program OUT FUNCTION...
                                           the C program of every cell of the functions
    capi_pico_differential.py --compare REFERENCE WZ
                                           the two arms' records judged by each cell's row

## The inventory, drawn from the reference itself

`REFERENCE` is drawn (`--draw`) from a tree `pico_upstream_programs.py --host-library
host-peer-ext-admin --build-into TREE` built (Layer Zpu's `build` leg): zenoh-pico at the pin built
as the same build as the all-doors library, and that library. Its functions are the link closure of
zenoh-pico's public headers in that build: a probe that includes `zenoh-pico.h` through the
build's `config.h` and takes the address of every function those headers declare under a name a
program may write (ISO C 7.1.3 reserves the names that begin with an underscore) is compiled by
the pinned compiler, and every name the probe object leaves undefined that zenoh-pico's shared
library exports as a function is one. That is every function a program written against the
headers can bind in the library: called by name, or through a body a header inlines into the
program. Its prototype is the headers' (`capi_abi_baseline_gate.py`'s reading, `extract`). The
drawing also holds the values of the options' enums (`option_values`, from the headers' text), and names,
for a reader, each function wz's library of the same profile does not export
(`wz_lacks`), each declared one the headers define themselves (`header_bodies`), each declared
one zenoh-pico does not export (`unlinkable`) and each export no program reaches
(`unreached`). `--drawn` is Layer Zpu's leg that holds the committed file to a new drawing; `--check`
holds its pin to the tree's gitlink of `vendor/zenoh-pico`.

## The families

`FAMILIES`, a row table (row_table.py): `"<family> match"`, a regular expression the whole spelling
of a parameter type matches, and `"<family> classes"`, its input classes. Every spelling of the
inventory matches exactly one family. A function of no parameter has the one cell `call`.

## The cells

`CELLS`, a row table: one row a cell, `"<function> <parameter> <class>" = "<verdict> ..."`, the
parameter counted from 1 (0 for `call`). The verdicts:

    compared <path>::<test>       the cell runs against zenoh-pico and the records are equal
    stronger <path>::<test>       zenoh-pico's behaviour is undefined there, or its refusal leaves a
                                  plain out parameter half written; the test holds wz to the
                                  stronger guarantee of the design's section 4.3
    pico-defect `vendor/zenoh-pico/<path>` @ `<text>` against `<path>` @ `<text>`
        by <path>::<test>         zenoh-pico is the defective side, at that place, and breaks that
                                  promise; and where a session's policy or a build's capability
                                  decides it, then
        switched by `<policy>` = `<value>`   that policy, or that capability, and the value that keeps
                                  the promise (`on`, of a capability)
    policy `<id>` = `<value>` beside `vendor/zenoh-pico/<path>` @ `<text>`
        by <path>::<test>         zenoh-pico breaks no promise there, and the owner gave that policy a
                                  default apart from zenoh-pico's own; the place says what it does
    wz-defect `crates/<path>` @ `<text>` against `<path>` @ `<text>`
        by <path>::<test>         wz is the defective side, at that place, and breaks that promise
    exempt <reason>               not compared, and why

A test's file is a path of this tree that names the test and the function. A zenoh-pico place is
the tree's anchor form, its text found in that file at the pin. A function wz does not export has
one cell, `0 missing`, red until wz exports it or its row exempts it with a reason.

A `pico-defect` row also states the promise zenoh-pico breaks, after `against`: a path and a text of
it, the first of the three places that speaks to the cell (owner 2026-12-24): zenoh-pico's public
headers and documents, then zenoh-c at its pin (`zenoh-c/...`), then zenoh at `UPSTREAM_VERSION`
(`zenoh/...`). This module finds the text of the first in the tree; the text of the other two is
looked up in the pinned checkouts by the gate that resolves every such citation of the tree
(`wz-verify.sh upstream_citation_anchor_gate`), and this one holds the form it resolves. With no
promise to cite, the row is no `pico-defect`: zenoh-pico's answer is wz's, or the input is one its
documents leave undefined.

A `pico-defect` row that a policy switches (`switched by`) states the policy's default, what upstream
runs: `--check` holds the policy's `default` in deploy/wz-config.toml to it, and the policy's `defect`
to the row, both ways, so no policy defaults to a judged defect and none departs from zenoh-pico's own
value unjudged (`wz_config.py` refuses the latter for want of a `defect`).

A default the owner ruled apart from zenoh-pico's with no defect behind it (`owner_default` of the
declaration) has a `policy` row, held both ways too: a ruled default no row says is red, and so is a row
of a policy with no ruling or of another value than its default. What such a policy decides is often a
matter of time or of which thread holds a lock, which two processes side by side do not hold still, so
its evidence is a test of wz under the simulated clock, whose file names the policy. A row is no licence
for a defect of wz's: `wz-defect` says that wz is wrong today, its test holds the wrong answer, and the
repair turns that test red and the row `compared`. Such a row may break a promise as zenoh-pico's may, or
part from what zenoh-pico does where nothing is promised, and `--check` counts them.

## The contract

The rows say where the two answer alike or apart, a cell at a time; `docs/pico-contract` says of what
promise each cell is a case. A document there takes a group of functions and values and states their
promises as clauses, each with its evidence in one order (zenoh's protocol, zenoh-pico's documents and
its own tests, its source; its README.md has the form) and with the cells that judge it. A clause's class
is its cells' verdicts, printed and written nowhere, so the contract is no second place of judgement.
`--check` refuses a cell of a document's subject that is of no clause or of two, a pattern that meets no
cell, a tier of evidence that neither cites nor says it is silent, and a citation of zenoh-pico whose
text is gone. A clause no cell judges says so with its reason and is counted.

That order says what was promised. Which promise decides, where two disagree, is the arbiter's order
above, and only a row states that.

## The scenes

Some behaviour shows in no class of a parameter: what a get hands its closure, reply after reply, is
seen after the call returned. Such a cell is a scene. Each value a program can state for an enum of an
options struct (`option_values` of the reference, read from the headers) has one, `"<value> 0 scene"`,
judged by a test that plays what the value promises; a value with no row is listed as not compared,
as a function is. A function may have scenes beside its cells, `"<function> 0 scene-<name>"`, one for
each difference a test holds that no class of a parameter reaches; they compare no function whole.

## The comments

A comment of a crate judges nothing: one that says wz and zenoh-pico differ names the cell that does,
`cell \x60<row key>\x60`. `--check` refuses a name no row has. A paragraph of comments that speaks of
a difference and names no cell is counted, and `--added` refuses a range that raises the count.

## The tests that hold two answers

A test that holds the two libraries to answers of their own names the cell that says so, as a literal
where it holds them: `JudgedCell::named("<row key>")`, which the door of
`crates/wz-integration-tests/src/two_libraries.rs` asks for. `--check` refuses a name that is no
literal, one no row has and one whose row does not judge two answers (every verdict but `compared` and
`exempt`), and
a scene whose row judges two answers where its evidence holds them under no such name. A test that
runs the two libraries and judges them through neither those doors nor `--compare` is counted by its
file, and `--added` refuses a range that raises the count: what such a test holds apart is not read.

## The ratchet

`NOT_COMPARED`, a directory of row tables, `"<function>" = "not compared"`, one row a function wz
exports that no cell row names. A file is a group of functions one change compares, so two changes
that compare two groups touch no file in common: a name is in one file, and a file whose last row
goes goes with it (one with no row is refused). A function of the inventory is compared whole (a row for every cell) or listed;
one that is neither is red. A listed function that has rows, that the inventory no longer has or
that wz does not export is red too, so the number the list states is the number measured.

## The cause of a line the list gains (--added)

`--check` reads one tree and cannot tell why a line is there. `--added BASE..HEAD` reads the two
commits: a line HEAD's list has and BASE's lacks is refused unless BASE's drawn list lacks the
function or value and HEAD's has it (owner 2026-12-18), which a pin move and a better reading of the
reference both are; a BASE that draws no reference draws nothing. A function BASE compares, listed
again, is a comparison taken away, whatever else the range moves. The landing's preflight asks it
of the item (`land_preflight.py`, gate `pico-diff`), as it asks `abi_register.py --added`. A BASE
that has no list judges nothing: the list is born in the range.

## The record of an answer that parts from zenoh-pico's (--added)

A cell judged `compared` at one end of the range and as two answers at the other says
that an answer of the public interface came to differ from zenoh-pico's, or to be its own again. A
consumer reads that in the interface's record and not in these tables, so `--added` refuses a range
that moves such a verdict and writes no record: a pending record of the pico family
(docs/abi/pending, `abi_register.py`), or the register a landing files it in. Where wz's answer
stands and only the judgement of it was wrong, the record is a `correction` of the revision whose
words said it, or the `meaning` no revision said. The rule asks that a
record is there; what it says is its approver's.

It reads verdicts, so it sees an answer only where zenoh-pico has one. It does not see a door of wz's
own (`zext_*`), a policy's answer past the cell its `defect` names, an answer changed under a
verdict that stands (`stronger` before and after), or a cell born or taken away in the range: those
are recorded because their author records them.
"""

from __future__ import annotations

import argparse
import contextlib
import fnmatch
import functools
import io
import json
import pathlib
import os
import re
import signal
import string
import subprocess
import sys
import tempfile
from collections.abc import Callable
from dataclasses import dataclass, field, replace

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import row_table  # noqa: E402  the form of the tables
from decl_toml import read_decl_toml  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
#: What `--check` reads of the tree (changed_gate_selftests.py): a row's evidence and a test's cell are
#: each held to the other, so a change of either is judged before it lands.
ARM_READS = {"--check": ("crates/**/*.rs", "crates/wz-zenoh/DEFAULT_CONFIG.json5", "deploy/capi-pico-differential/**",
                         "deploy/wz-config.toml", "docs/pico-contract/**", "vendor/zenoh-pico")}
REFERENCE = "deploy/capi-pico-differential/reference.json"
FAMILIES = "deploy/capi-pico-differential/families.toml"
CELLS = "deploy/capi-pico-differential/cells.toml"
NOT_COMPARED = "deploy/capi-pico-differential/not-compared"
#: The one file the list was, which the base of a range may still hold and the tree may not.
NOT_COMPARED_BEFORE = NOT_COMPARED + ".toml"
PICO_ROOT = "vendor/zenoh-pico/"
#: The gitlink the reference is drawn at.
PICO_PIN = PICO_ROOT.rstrip("/")
REFERENCE_FORMAT = "wz-capi-pico-reference"
REFERENCE_VERSION = 2
#: The version before it, which a base of a range may still hold: it drew no value of an option.
REFERENCE_BEFORE = 1
#: The words of a drawn reference, and the lists of names it holds beside its functions.
REFERENCE_TEXTS = ("format", "pin", "profile", "target")
REFERENCE_LISTS = ("header_bodies", "unlinkable", "unreached", "wz_lacks")
#: The first characters of a name a program may write (ISO C 7.1.3 reserves those an underscore
#: begins), and those of every name the reading of the headers keeps.
_WRITABLE = frozenset(string.ascii_letters)
_EVERY_NAME = tuple(string.ascii_letters + "_")
#: Where zenoh-pico's headers declare the options structs and their enums.
OPTION_HEADERS = "include/zenoh-pico/api"
#: Where zenoh-pico states what it promises: its public headers and its documents, never a body.
PROMISES = (PICO_ROOT + "include/", PICO_ROOT + "docs/")

#: The contract of zenoh-pico in clauses, a document a group of functions; README.md states their form.
CONTRACT = "docs/pico-contract"
#: The evidence of a clause in the order it is asked for, each with where zenoh-pico states it; the
#: protocol is zenoh's, and zenoh-pico states none of it.
EVIDENCE = {"protocol": (), "documents": (*PROMISES, PICO_ROOT + "tests/"), "source": (PICO_ROOT,)}
#: What a clause says where a tier of its evidence says nothing of it, and where no cell judges it.
SILENT, NOT_JUDGED = "silent", "not judged"
_CITED = re.compile(r"(\x60([\w./-]+)\x60 @ \x60([^\x60]+)\x60)")
_TICKED = re.compile(r"\x60([^\x60]+)\x60")
_CLAUSE = re.compile(r"[a-z][a-z0-9-]*\.[a-z][a-z0-9-]*")
_ENTRY = re.compile(r"- ([a-z]+): (.+)")

#: The class of the one cell of a function of no parameter.
CALL = "call"
#: The one cell of a function wz does not export, at parameter 0; only an exemption judges it.
MISSING = "missing"
#: The one cell of a value of an option's enum, and the form of a scene of a function (parameter 0).
SCENE = "scene"
_NAMED_SCENE = re.compile(rf"0 {SCENE}-[a-z0-9][a-z0-9-]*")
NOT_COMPARED_VALUE = "not compared"
_NAME = re.compile(r"[a-z0-9][a-z0-9-]*")
_EVIDENCE = r"(?P<path>[\w./-]+)::(?P<test>\w+)"
VERDICTS = {
    "compared": re.compile(rf"compared {_EVIDENCE}"),
    "stronger": re.compile(rf"stronger {_EVIDENCE}"),
    "pico-defect": re.compile(
        rf"pico-defect \x60(?P<place>{re.escape(PICO_ROOT)}[\w./-]+)\x60 @ \x60(?P<text>[^\x60]+)\x60 "
        rf"against (?P<promise>\x60(?P<source>[\w./-]+)\x60 @ \x60(?P<promised>[^\x60]+)\x60) by {_EVIDENCE}"
        r"(?: switched by \x60(?P<policy>[a-z0-9-]+)\x60 = \x60(?P<value>[a-z0-9-]+)\x60)?"
    ),
    "policy": re.compile(
        rf"policy \x60(?P<policy>[a-z0-9-]+)\x60 = \x60(?P<value>[a-z0-9-]+)\x60 beside "
        rf"\x60(?P<place>{re.escape(PICO_ROOT)}[\w./-]+)\x60 @ \x60(?P<text>[^\x60]+)\x60 by {_EVIDENCE}"
    ),
    "wz-defect": re.compile(
        rf"wz-defect \x60(?P<place>crates/[\w./-]+)\x60 @ \x60(?P<text>[^\x60]+)\x60 "
        rf"against (?P<promise>\x60(?P<source>[\w./-]+)\x60 @ \x60(?P<promised>[^\x60]+)\x60) by {_EVIDENCE}"
    ),
    "exempt": re.compile(r"exempt (?P<reason>\S+(?: \S+){2,})"),
}

#: What the check reads of a path of the tree: its text, or None where there is no such file.
Reader = Callable[[str], "str | None"]

#: The comments the last rule counts: a paragraph that says zenoh-pico and wz differ. The words are a
#: net and not a judge: a paragraph it misses is read by people, and one it takes that judges nothing
#: is counted without harm, for the count only falls.
_DIVERGES = re.compile(
    r"\b(diverg\w*|departs?|departing|unlike|differs? from|not follow(ed)?|where (zenoh-)?pico|instead of (zenoh-)?pico"
    r"|(zenoh-)?pico's (gap|defect|bug|quirk))\b[^.]{0,80}\bpico\b"
    r"|\bpico\b[^.]{0,80}\b(diverg\w*|departs?|differs?|not follow(ed)?|bug|defect\w*|quirk)\b"
    r"|where (zenoh-)?pico\b|pico-faithful", re.I)
_COMMENT = re.compile(r"\s*//[/!]?\s?(.*)")
#: Lines that hold a comment and nothing else, one after another.
_COMMENT_RUN = re.compile(r"^[^\S\n]*//.*(?:\n[^\S\n]*//.*)*", re.M)
#: What a source holds wherever a paragraph of it names a cell, over two lines too.
_CELL_WRITTEN = re.compile(r"cell[\s/!]+\x60")
_CELL_NAMED = re.compile(r"\bcell \x60([A-Za-z_]\w* \d+ [a-z0-9-]+)\x60")
#: The sources whose comments are read.
COMMENTED = "crates"

#: The verdicts that hold the two libraries to two answers.
APART = ("stronger", "policy", "pico-defect", "wz-defect")
#: Where a range records what changed in the public interface: the records a lane declares, and the
#: register a landing numbers the pico family's into (abi_register.py).
PENDING_RECORDS = "docs/abi/pending"
REGISTER = "docs/abi/capi-pico/register.toml"
#: A test's naming of the cell in which it holds each library to its own answer.
_HOLDS = re.compile(r'\bJudgedCell::named\(\s*(?:"([^"\\]*)"\s*,?\s*\))?')
#: What a source that runs wz's library, one that runs zenoh-pico's and one that judges the two by the
#: table names: a net, as the words above are. A source that reaches a library through a helper of
#: another file is missed.
_RUNS_WZ = re.compile(r'\bwz_capi_pico_cdylib(_of)?\(|\bwz_cdylib\(|"wz_capi_pico"')
_RUNS_PICO = re.compile(r"\bzenoh_pico_(shared_library|library_dir)\(|\bpico_library\(")
#: What every form of _RUNS_PICO holds, asked first of a source: few hold one.
_PICO_CALLS = ("zenoh_pico_shared_library(", "zenoh_pico_library_dir(", "pico_library(")
_JUDGES = re.compile(r'\btwo_libraries::|"--compare"')


@dataclass(frozen=True)
class Policy:
    """What the declaration says of a policy that a row may answer for: its default, the cell its
    `defect` names, and whether the owner ruled the default apart from zenoh-pico's own value."""

    default: str
    defect: str | None = None
    ruled: bool = False


@dataclass(frozen=True)
class Inputs:
    """What the check judges: the inventory (name to prototype), the three tables' rows, the
    functions of the inventory wz's library does not export, the values of the options' enums
    (value to its enum), the declared policies by their ids, and the contract's documents by their paths."""

    inventory: dict[str, str]
    families: dict[str, str]
    cells: dict[str, str]
    not_compared: dict[str, str]
    lacks: frozenset[str] = frozenset()
    values: dict[str, str] = field(default_factory=dict)
    policies: dict[str, Policy] = field(default_factory=dict)
    contract: dict[str, str] = field(default_factory=dict)


def reference_findings(doc: object, version: int = REFERENCE_VERSION) -> list[str]:
    """What is wrong with `doc`, the JSON of a drawn reference of `version`: a key `--draw` does not
    write or one it lacks, a value of another shape, and a function wz is said to lack that is not
    one of it."""
    if not isinstance(doc, dict):
        return [f"{REFERENCE}: not a JSON object"]
    maps = ("functions",) if version == REFERENCE_BEFORE else ("functions", "option_values")
    want = {*REFERENCE_TEXTS, "version", *maps, *REFERENCE_LISTS}
    if set(doc) != want:
        return [f"{REFERENCE}: its keys are not those --draw writes: {', '.join(sorted(set(doc) ^ want))}"]
    found = []
    if doc["format"] != REFERENCE_FORMAT or doc["version"] != version:
        found.append(f"{REFERENCE}: format {doc['format']!r} version {doc['version']!r}, not {REFERENCE_FORMAT!r} "
                     f"version {version}")
    if not all(isinstance(doc[key], str) and doc[key] for key in REFERENCE_TEXTS):
        found.append(f"{REFERENCE}: its {', '.join(REFERENCE_TEXTS)} are not each a word")
    for key in maps:
        held = doc[key]
        if (not isinstance(held, dict) or not held
                or not all(isinstance(name, str) and isinstance(said, str) for name, said in held.items())):
            return found + [f"{REFERENCE}: its {key} is no map of names to what the headers say of each"]
    functions = doc["functions"]
    for key in REFERENCE_LISTS:
        names = doc[key]
        if not isinstance(names, list) or not all(isinstance(n, str) for n in names) or names != sorted(set(names)):
            found.append(f"{REFERENCE}: its {key} is no sorted list of distinct names")
        elif key == "wz_lacks":
            found.extend(f"{REFERENCE}: wz_lacks names {fn}, which is not one of its functions"
                         for fn in names if fn not in functions)
    return found


def _declared(kind: str, text: str) -> list[tuple[str, str]]:
    """The name and the body of each `typedef <kind>` of the header `text`, comments and preprocessor
    lines taken out."""
    text = re.sub(r"/[*].*?[*]/|//[^\n]*", " ", text, flags=re.S)
    text = re.sub(r"^\s*#[^\n]*$", " ", text, flags=re.M)
    return [(m[2], m[1]) for m in re.finditer(rf"\btypedef\s+{kind}\b[^{{;]*{{([^{{}}]*)}}\s*(\w+)\s*;", text)]


def option_values(headers: list[str]) -> dict[str, str]:
    """The values a program states for an enum of an options struct (value to its enum), read from the
    texts of the headers that declare them: every enumerator of an enum that is a member of a
    `..._options_t`, itself or through a struct it holds. An enumerator that names another of its enum
    is that one, and one an underscore begins is the library's own (ISO C 7.1.3)."""
    enums = {name: body for text in headers for name, body in _declared("enum", text)}
    members = {name: {m[1] for m in re.finditer(r"(?:^|;)\s*(?:const\s+)?(\w+)\b[^;]*(?=;)", body)}
               for text in headers for name, body in _declared("struct", text)}
    seen, todo = set(), [name for name in members if name.endswith("_options_t")]
    while todo:
        name = todo.pop()
        if name not in seen:
            seen.add(name)
            todo.extend(members.get(name, ()))
    out = {}
    for enum in sorted(seen & set(enums)):
        stated = [part.split("=", 1) for part in enums[enum].split(",") if part.strip()]
        names = {part[0].strip() for part in stated}
        out.update({part[0].strip(): enum for part in stated
                    if part[0].strip()[:1] in _WRITABLE and (len(part) == 1 or part[1].strip() not in names)})
    return out


def _members(body: str) -> list[tuple[str, str, str]]:
    """The type and the name of each member the struct `body` declares by one word each, and the
    condition of the preprocessor it stands under, `1` where none."""
    out, under = [], []
    for line in body.splitlines():
        if at := re.match(r"\s*#\s*(if|ifdef|ifndef|else|endif)\b\s*(.*\S)?", line):
            word, asked = at[1], at[2] or ""
            if word == "endif":
                under.pop()
            elif word == "else":
                under.append(f"!{under.pop()}")
            else:
                under.append({"if": f"({asked})", "ifdef": f"(defined({asked}))",
                              "ifndef": f"(!defined({asked}))"}[word])
        elif got := re.match(r"\s*(?:const\s+)?(\w+)\s+(\w+)\s*;", line):
            out.append((got[1], got[2], " && ".join(under) or "1"))
    return out


def enum_members(headers: list[str]) -> dict[str, list[tuple[str, str]]]:
    """The members of an enum's type each `..._options_t` holds, itself or through a struct it holds, as
    C reaches them from a value of it (`consolidation.mode`), each with the condition a build has it
    under, read from the texts of the headers."""
    enums = {name for text in headers for name, _ in _declared("enum", text)}
    plain = [re.sub(r"/[*].*?[*]/|//[^\n]*", " ", text, flags=re.S) for text in headers]
    members = {m[2]: _members(m[1]) for text in plain
               for m in re.finditer(r"\btypedef\s+struct\b[^{;]*{([^{}]*)}\s*(\w+)\s*;", text)}

    def of(struct: str) -> list[tuple[str, str]]:
        out = []
        for ctype, name, asked in members.get(struct, ()):
            out += [(name, asked)] if ctype in enums else [(f"{name}.{inner}", f"{asked} && {also}")
                                                           for inner, also in of(ctype)]
        return out

    return {name: of(name) for name in members if name.endswith("_options_t")}


def enumerators(headers: list[str]) -> dict[str, list[tuple[str, str]]]:
    """The enumerators a program states of each enum the texts of the headers declare, by the enum's
    type, each with no condition: beside `enum_members`, what a parameter of an enum's type is made of."""
    return {name: [(part.split("=")[0].strip(), "") for part in body.split(",") if part.strip()[:1] in _WRITABLE]
            for text in headers for name, body in _declared("enum", text)}


def header_texts(root: pathlib.Path) -> list[str]:
    """The headers of the zenoh-pico checked out in the tree at `root`."""
    return [path.read_text(encoding="utf-8")
            for path in sorted((root / PICO_PIN / OPTION_HEADERS).glob("*.h"))]


def header_values(root: pathlib.Path) -> dict[str, str]:
    """`option_values` of the headers of the zenoh-pico checked out in the tree at `root`."""
    return option_values(header_texts(root))


def comment_paragraphs(text: str) -> list[tuple[int, str]]:
    """The paragraphs of the line comments of the Rust source `text`, each with the line it begins
    at: a run of comment lines a blank one or a line of code ends."""
    out: list[tuple[int, str]] = []
    first, counted = 1, 0
    for run in _COMMENT_RUN.finditer(text):
        first += text.count("\n", counted, run.start())
        counted = run.start()
        at, held = 0, []
        for number, line in enumerate([*run[0].split("\n"), ""], first):
            m = _COMMENT.fullmatch(line)
            if m and m[1].strip():
                at = at if held else number
                held.append(m[1].strip())
            elif held:
                out.append((at, " ".join(held)))
                held = []
    return out


def cells_named(text: str) -> list[tuple[int, str]]:
    """The cell each comment of the Rust source `text` names, with the line its paragraph begins at."""
    if _CELL_WRITTEN.search(text) is None:
        return []  # most sources, and their paragraphs are not read
    return [(at, key) for at, said in comment_paragraphs(text) for key in _CELL_NAMED.findall(said)]


def judging_comments(text: str) -> list[tuple[int, str]]:
    """The paragraphs of comments of `text` that say zenoh-pico and wz differ and name no cell."""
    if "pico" not in text.lower():
        return []  # every form of _DIVERGES names pico
    return [(at, said) for at, said in comment_paragraphs(text)
            if "pico" in said.lower() and _DIVERGES.search(said) and not _CELL_NAMED.search(said)]


def cells_held(text: str) -> list[tuple[int, str | None]]:
    """The cells in which the code of the Rust source `text` holds two answers, each with its line, and
    None where the name is no literal. A comment holds nothing."""
    if "JudgedCell" not in text:
        return []
    code = "\n".join("" if _COMMENT.fullmatch(line) else line for line in text.splitlines())
    return [(code.count("\n", 0, m.start()) + 1, m[1]) for m in _HOLDS.finditer(code)]


def held_findings(path: str, text: str, rows: dict[str, str]) -> list[str]:
    """What is wrong with the cells in which `text`, the source at `path`, holds two answers."""
    out = []
    for at, key in cells_held(text):
        if key is None:
            out.append(f"{path}:{at}: a test holds two answers in a cell it does not spell as a literal")
        elif key not in rows:
            out.append(f"{path}:{at}: a test holds two answers in the cell {key!r}, and {CELLS} has no such row")
        elif (verdict := rows[key].split(" ", 1)[0]) not in APART:
            out.append(f"{path}:{at}: a test holds two answers in the cell {key!r}, whose row says {verdict}")
    return out


def judges_by_itself(text: str) -> bool:
    """Whether the Rust source `text` has a test that runs the two libraries and judges them by
    neither the doors nor the table."""
    if "#[test]" not in text or not any(call in text for call in _PICO_CALLS):
        return False
    code = "\n".join(line for line in text.splitlines() if not _COMMENT.fullmatch(line))
    return ("#[test]" in code and _RUNS_WZ.search(code) is not None and _RUNS_PICO.search(code) is not None
            and _JUDGES.search(code) is None)


def named_findings(path: str, text: str, rows: dict[str, str]) -> list[str]:
    """Each cell a comment of `text`, the source at `path`, names that has no row in `rows`."""
    return [f"{path}:{at}: a comment names the cell {key!r}, and {CELLS} has no such row"
            for at, key in cells_named(text) if key not in rows]


def parameters(name: str, proto: str) -> list[str] | None:
    """The spellings of the parameters of `proto`, the prototype of `name`, in order; None where
    the prototype is not of that name."""
    m = re.fullmatch(rf"(.*?)\b{re.escape(name)}\((.*)\)", proto)
    if m is None:
        return None
    text = m.group(2).strip()
    if text in ("", "void"):
        return []
    out, depth, cur = [], 0, ""
    for ch in text:
        depth += (ch == "(") - (ch == ")")
        if ch == "," and depth == 0:
            out.append(cur.strip())
            cur = ""
        else:
            cur += ch
    out.append(cur.strip())
    return out


def families_of(rows: dict[str, str]) -> tuple[dict[str, tuple[re.Pattern[str], tuple[str, ...]]], list[str]]:
    """The families of the table's rows (name to its pattern and classes), and the findings of a
    row that is not one of the two of a family, a family missing one of them, a pattern that is no
    regular expression, and classes that are not names or repeat."""
    findings = []
    parts: dict[str, dict[str, str]] = {}
    for key, value in rows.items():
        family, _, part = key.rpartition(" ")
        if part not in ("match", "classes") or not _NAME.fullmatch(family):
            findings.append(f"{FAMILIES}: the row {key!r} is no \"<family> match\" or \"<family> classes\"")
            continue
        parts.setdefault(family, {})[part] = value
    out = {}
    for family, got in sorted(parts.items()):
        if set(got) != {"match", "classes"}:
            findings.append(f"{FAMILIES}: the family {family} has no {'match' if 'match' not in got else 'classes'} row")
            continue
        try:
            pattern = re.compile(got["match"])
        except re.error as err:
            findings.append(f"{FAMILIES}: the pattern of {family} is no regular expression: {err}")
            continue
        classes = tuple(got["classes"].split(" "))
        if len(set(classes)) != len(classes) or not all(_NAME.fullmatch(c) for c in classes):
            findings.append(f"{FAMILIES}: the classes of {family} are not distinct names: {got['classes']!r}")
            continue
        out[family] = (pattern, classes)
    return out, findings


def cells_of(inputs: Inputs) -> tuple[dict[str, list[str]], list[str]]:
    """Every cell of every inventory function and of every value of an option (each to its cell keys,
    `"<parameter> <class>"`), and the findings of a prototype that cannot be read and a spelling no
    family or two match."""
    families, findings = families_of(inputs.families)
    out: dict[str, list[str]] = {value: [f"0 {SCENE}"] for value in inputs.values}
    for fn, proto in sorted(inputs.inventory.items()):
        if fn in inputs.lacks:
            out[fn] = [f"0 {MISSING}"]
            continue
        params = parameters(fn, proto)
        if params is None:
            findings.append(f"{fn}: the prototype {proto!r} is not one of {fn}")
            continue
        keys = [f"0 {CALL}"] if not params else []
        for at, spelling in enumerate(params, 1):
            hits = [f for f, (pattern, _) in families.items() if pattern.fullmatch(spelling)]
            if len(hits) != 1:
                said = "no family" if not hits else "the families " + ", ".join(hits)
                findings.append(f"{fn}: parameter {at} {spelling!r} matches {said}; {FAMILIES} matches each spelling once")
                continue
            keys.extend(f"{at} {cls}" for cls in families[hits[0]][1])
        out[fn] = keys
    return out, findings


def row_findings(key: str, value: str, read: Reader) -> list[str]:
    """What is wrong with the verdict `value` of the cell row `key`."""
    fn = key.split(" ", 1)[0]
    verdict = value.split(" ", 1)[0]
    form = VERDICTS.get(verdict)
    if form is None:
        return [f"{CELLS}: {key}: the verdict {verdict!r} is none of {', '.join(VERDICTS)}"]
    m = form.fullmatch(value)
    if m is None:
        return [f"{CELLS}: {key}: {value!r} is not in the form of a {verdict} row (an exemption gives a reason of three words at least)"]
    found = []
    if "path" in m.groupdict():
        named = m["policy"] if verdict == "policy" else fn
        text = read(m["path"])
        if text is None:
            found.append(f"{CELLS}: {key}: the evidence {m['path']} is no file of the tree")
        elif m["test"] not in text or named not in text:
            found.append(f"{CELLS}: {key}: {m['path']} does not name both the test {m['test']} and {named}")
        elif verdict in APART and verdict != "policy" and key.split(" ")[2].startswith(SCENE) and key not in {held for _, held in cells_held(text)}:
            found.append(f"{CELLS}: {key}: {m['path']} holds each library to its own answer in no cell of that name "
                         f"(JudgedCell::named)")
    if "place" in m.groupdict():
        text = read(m["place"])
        if text is None or m["text"] not in text:
            found.append(f"{CELLS}: {key}: the text {m['text']!r} is not in {m['place']}")
    if "promise" in m.groupdict():
        places = PROMISES if verdict == "pico-defect" else (PICO_ROOT,)
        found.extend(f"{CELLS}: {key}: {why}"
                     for why in promise_findings(m["promise"], m["source"], m["promised"], read, places))
    return found


def promise_findings(cited: str, source: str, promised: str, read: Reader, places: tuple[str, ...]) -> list[str]:
    """What is wrong with the promise a row cites as `cited`, the text `promised` of `source`: a file of
    zenoh-pico outside the `places` of it that promise, a text its file does not hold, or a citation of
    the other two places the gate that looks those up would not read as one."""
    import upstream_citation_anchor_gate as citations

    if source.startswith(PICO_ROOT):
        if not source.startswith(places):
            return [f"{source} promises nothing: zenoh-pico's promises are its public headers and its documents"]
        text = read(source)
        return [] if text is not None and promised in text else [f"the promise {promised!r} is not in {source} at the pin"]
    if citations.ZENOH_C_ANCHOR_CITE.fullmatch(cited) or citations.ANCHOR_CITE.fullmatch(cited):
        return []
    return [f"{cited} is no promise of zenoh-pico's headers or documents, of zenoh-c or of zenoh"]


def check(inputs: Inputs, read: Reader) -> tuple[list[str], int]:
    """The findings of `inputs`, and how many of the inventory's functions wz exports and of the
    options' values no cell row names."""
    cells, findings = cells_of(inputs)
    subjects = {**inputs.inventory, **inputs.values}
    rowed: dict[str, set[str]] = {}
    for key, value in sorted(inputs.cells.items()):
        fn, _, cell = key.partition(" ")
        if fn not in subjects:
            findings.append(f"{CELLS}: {key}: {fn} is not a function of the inventory, nor a value of an option")
            continue
        if fn in inputs.inventory and fn not in inputs.lacks and _NAMED_SCENE.fullmatch(cell):
            findings.extend(row_findings(key, value, read))
            continue
        if fn in cells and cell not in cells[fn]:
            findings.append(f"{CELLS}: {key}: {fn} has no cell {cell!r} (its cells: {', '.join(cells[fn])})")
            continue
        rowed.setdefault(fn, set()).add(cell)
        findings.extend(row_findings(key, value, read))
        if fn in inputs.lacks and not value.startswith("exempt "):
            findings.append(f"{CELLS}: {key}: wz exports no {fn}, so only an exemption with its reason judges the cell")
    for fn, have in sorted(rowed.items()):
        for cell in cells.get(fn, []):
            if cell not in have:
                findings.append(f"{CELLS}: {fn} {cell}: the cell has no row; a function is compared whole or listed in {NOT_COMPARED}")
    for fn, value in sorted(inputs.not_compared.items()):
        if value != NOT_COMPARED_VALUE:
            findings.append(f"{NOT_COMPARED}: {fn}: the value is {value!r}, not {NOT_COMPARED_VALUE!r}")
        if fn not in subjects:
            findings.append(f"{NOT_COMPARED}: {fn} is no longer a function of the inventory, nor a value of an "
                            f"option: take its row out")
        elif fn in rowed:
            findings.append(f"{NOT_COMPARED}: TIGHTER: {fn} has cell rows: take its row out in the same commit")
        elif fn in inputs.lacks:
            findings.append(f"{NOT_COMPARED}: {fn}: wz exports no such function, so it is missing and not uncompared: "
                            f"take its row out")
    for fn in sorted(subjects):
        if fn in rowed or fn in inputs.not_compared:
            continue
        if fn in inputs.lacks:
            findings.append(f"MISSING: {fn} is a function zenoh-pico's build exports and wz's does not: export "
                            f"it, or exempt its cell \"{fn} 0 {MISSING}\" in {CELLS} with a reason")
        elif fn in inputs.values:
            findings.append(f"NEW: {fn} is a value of {inputs.values[fn]} whose promise is compared with zenoh-pico "
                            f"nowhere: give its scene a row in {CELLS}, or, when the drawn list gained it in the same "
                            f"commit, a line in {NOT_COMPARED}")
        else:
            findings.append(f"NEW: {fn} is exported and compared with zenoh-pico nowhere: give each of its cells a row "
                            f"in {CELLS}, or, when the drawn list gained it in the same commit, a line in {NOT_COMPARED}")
    findings.extend(policy_findings(inputs.cells, inputs.policies))
    findings.extend(contract_findings(inputs, read))
    not_compared = sum(1 for fn in subjects if fn not in rowed and fn not in inputs.lacks)
    return findings, not_compared


def policy_findings(cells: dict[str, str], policies: dict[str, Policy]) -> list[str]:
    """Where a policy and the cell that judges zenoh-pico's value of it a defect do not name each other,
    a default the owner ruled and the cell that says it do not answer for each other, or the policy's
    default is not the value the cell says wz runs."""
    found, switched, ruled = [], {}, set()
    for key, value in sorted(cells.items()):
        form = VERDICTS.get(verdict := value.split(" ", 1)[0])
        m = form.fullmatch(value) if form is not None and "policy" in form.groupindex else None
        if m is None or m["policy"] is None:
            continue
        if verdict == "policy":
            ruled.add(m["policy"])
        else:
            switched[key] = m["policy"]
        if m["policy"] not in policies:
            found.append(f"{CELLS}: {key}: the policy {m['policy']} is not declared")
            continue
        policy = policies[m["policy"]]
        if policy.default != m["value"]:
            why = "is the owner's ruling" if verdict == "policy" else "keeps the promise zenoh-pico breaks"
            found.append(f"{CELLS}: {key}: the policy {m['policy']} defaults to {policy.default!r}, and the row says "
                         f"{m['value']!r} {why}: the default is the row's")
        if verdict == "policy" and not policy.ruled:
            found.append(f"{CELLS}: {key}: no ruling of the owner's parts the default of the policy {m['policy']} from "
                         f"zenoh-pico's own value")
        if verdict != "policy" and policy.defect != key:
            found.append(f"{CELLS}: {key}: the policy {m['policy']} names {policy.defect or 'no cell'} as its defect")
    found.extend(f"UNCLASSIFIED: the owner ruled the default of the policy {pid} apart from zenoh-pico's own value, and "
                 f"no policy row of {CELLS} says where a program meets the difference"
                 for pid, policy in sorted(policies.items()) if policy.ruled and pid not in ruled)
    found.extend(f"{CELLS}: the policy {pid} names the cell {policy.defect!r} as its defect, and no pico-defect row "
                 f"of that key is switched by it"
                 for pid, policy in sorted(policies.items())
                 if policy.defect is not None and switched.get(policy.defect) != pid)
    return found


def declared_policies(root: pathlib.Path) -> dict[str, Policy]:
    """What the declaration of the tree at `root` says a row may answer for (`switches_of`)."""
    import wz_config

    return switches_of(wz_config.load_decl(root / "deploy" / "wz-config.toml"))


def switches_of(decl: dict) -> dict[str, Policy]:
    """The policies of `decl`, and its capabilities that name a defect, each a switch of a build: `on`
    where a pico build that names nothing has it. ValueError for one whose id is a policy's, as a row
    could not say which it means."""
    import wz_config

    found = {pol["id"]: Policy(pol["default"], pol.get(wz_config.DEFECT_KEY), wz_config.OWNER_DEFAULT_KEY in pol)
             for pol in decl["policies"]}
    for cid, cap in decl["caps"].items():
        if wz_config.DEFECT_KEY not in cap:
            continue
        if cid in found:
            raise ValueError(f"deploy/wz-config.toml: {cid} is a policy and a capability that names a defect")
        found[cid] = Policy("on" if wz_config.default_on(cap, "pico") else "off", cap[wz_config.DEFECT_KEY])
    return found


def table_rows(text: str, path: str) -> dict[str, str]:
    """The rows of the row table `text`, read from `path`; ValueError naming the path otherwise."""
    try:
        return row_table.parse(text).values()
    except ValueError as err:
        raise ValueError(f"{path}: {err}") from err


def listed_rows(texts: dict[str, str]) -> dict[str, str]:
    """The rows of the list's files, their texts by path; ValueError for a file with no row and for a
    name two files hold."""
    rows: dict[str, str] = {}
    held: dict[str, str] = {}
    for path, text in sorted(texts.items()):
        group = table_rows(text, path)
        if not group:
            raise ValueError(f"{path}: a group with no function left: take the file out")
        for fn, value in group.items():
            if fn in held:
                raise ValueError(f"{path}: {fn} is listed in {held[fn]} too")
            held[fn], rows[fn] = path, value
    return rows


def tree_pin(root: pathlib.Path) -> str | None:
    """The commit the index's gitlink of zenoh-pico names, or None where it holds no gitlink there."""
    entry = _git(root, "ls-files", "-s", "--", PICO_PIN).decode("utf-8").split()
    return entry[1] if len(entry) >= 4 and entry[0] == "160000" else None


def load(root: pathlib.Path, pin_of: Callable[[pathlib.Path], str | None] | None) -> tuple[Inputs, list[str]]:
    """The tree's inputs, and the findings of reading them: a reference that is not drawn, not in
    the form `--draw` writes, or drawn at another pin than the one `pin_of` reads of the tree
    (`tree_pin`; None leaves the pin unjudged, as the selftest, which runs no git, does)."""
    if (root / NOT_COMPARED_BEFORE).exists():
        raise ValueError(f"{NOT_COMPARED_BEFORE}: the list is the files of {NOT_COMPARED}/: move its rows there")
    tables = [table_rows((root / path).read_text(encoding="utf-8"), path) for path in (FAMILIES, CELLS)]
    tables.append(listed_rows({f"{NOT_COMPARED}/{at.name}": at.read_text(encoding="utf-8")
                               for at in (root / NOT_COMPARED).glob("*")}))
    path = root / REFERENCE
    if not path.is_file():
        return Inputs({}, *tables), [f"{REFERENCE}: no reference is drawn, so there is no inventory: draw it from a "
                                     f"tree Layer Zpu builds (--draw, design 2.1)"]
    doc = json.loads(path.read_text(encoding="utf-8"))
    findings = reference_findings(doc)
    if findings:
        return Inputs({}, *tables), findings
    inputs = Inputs(dict(doc["functions"]), *tables, lacks=frozenset(doc["wz_lacks"]), values=dict(doc["option_values"]),
                    contract={f"{CONTRACT}/{at.name}": at.read_text(encoding="utf-8")
                              for at in sorted((root / CONTRACT).glob("*.md")) if at.name != "README.md"})
    findings.extend(f"{REFERENCE} {line}, by the headers of {PICO_PIN}: draw it again at the pin"
                    for line in drawn_differences({"option_values": inputs.values}, {"option_values": header_values(root)}))
    if pin_of is None:
        return inputs, findings
    try:
        pin = pin_of(root)
    except LookupError as err:
        return inputs, [f"{REFERENCE}: the tree's pin of {PICO_PIN} cannot be read: {err}"]
    if doc["pin"] != pin:
        findings.append(f"{REFERENCE}: drawn at {PICO_PIN} {doc['pin'][:12]} and the tree pins {(pin or 'none')[:12]}: "
                        f"draw it again at the pin")
    return inputs, findings


@dataclass(frozen=True)
class Clause:
    """One promise of the contract: its name, where it stands, what each tier of its evidence says and
    the patterns of the cells that judge it."""

    name: str
    at: str
    said: dict[str, str]
    cells: tuple[str, ...]


def contract_clauses(path: str, text: str) -> tuple[set[str], list[Clause], list[str]]:
    """The subjects and the clauses of the document `text` at `path`, and what is not in its form."""
    subjects: set[str] = set()
    clauses, found, entries = [], [], None
    # A line that begins with a space goes on with the one before it.
    joined: list[tuple[int, str]] = []
    for at, line in enumerate(text.splitlines(), 1):
        if joined and line.startswith(" ") and line.strip():
            joined[-1] = (joined[-1][0], joined[-1][1] + " " + line.strip())
        else:
            joined.append((at, line))
    for at, line in joined:
        if line.startswith("Subjects: "):
            subjects |= set(_TICKED.findall(line))
        elif line.startswith("## "):
            name, entries = line[3:].strip(), {}
            if _CLAUSE.fullmatch(name) is None or name.split(".")[0] != pathlib.PurePosixPath(path).stem:
                found.append(f"{path}:{at}: {name!r} is no name of a clause of this document (<document>.<name>)")
            if name in {clause.name for clause in clauses}:
                found.append(f"{path}:{at}: the clause {name} is stated twice")
            clauses.append(Clause(name, f"{path}:{at}", entries, ()))
        elif entries is not None and (m := _ENTRY.fullmatch(line)) is not None:
            if m[1] not in (*EVIDENCE, "cells") or m[1] in entries:
                found.append(f"{path}:{at}: {m[1]!r} is stated twice, or is none of {', '.join(EVIDENCE)} and cells")
            entries[m[1]] = m[2].strip()
    if not subjects:
        found.append(f"{path}: no line 'Subjects:' names the functions and values the document is about")
    for i, clause in enumerate(clauses):
        if list(clause.said) != [*EVIDENCE, "cells"]:
            found.append(f"{clause.at}: {clause.name} states {', '.join(clause.said) or 'nothing'}, and a clause states "
                         f"{', '.join(EVIDENCE)} and cells, in that order")
        judged = clause.said.get("cells", "")
        clauses[i] = replace(clause, cells=() if judged.startswith(NOT_JUDGED) else tuple(_TICKED.findall(judged)))
        if judged and not judged.startswith(NOT_JUDGED + ": ") and not clauses[i].cells:
            found.append(f"{clause.at}: {clause.name} names no cell, nor says '{NOT_JUDGED}: <why>'")
    return subjects, clauses, found


def evidence_findings(clause: Clause, read: Reader) -> list[str]:
    """What is wrong with the evidence `clause` states: a tier that neither cites nor says it is
    silent, a source that is silent, a text its file does not hold, or a citation of another tier's
    place."""
    import upstream_citation_anchor_gate as citations

    found = []
    for tier, places in EVIDENCE.items():
        said = clause.said.get(tier, "")
        cited = _CITED.findall(said)
        if not cited and (said != SILENT or tier == "source"):
            found.append(f"{clause.at}: {clause.name}: its {tier} cites nothing"
                         + ("" if tier == "source" else f" and does not say {SILENT!r}"))
        for whole, path, text in cited:
            if not places:
                if citations.ANCHOR_CITE.fullmatch(whole) is None:
                    found.append(f"{clause.at}: {clause.name}: {whole} is no citation of zenoh, whose protocol it is")
            elif not path.startswith(places):
                found.append(f"{clause.at}: {clause.name}: {path} is no place of its {tier}")
            elif (held := read(path)) is None or text not in held:
                found.append(f"{clause.at}: {clause.name}: the text {text!r} is not in {path} at the pin")
    return found


def contract_classes(contract: dict[str, str], cells: dict[str, str]) -> tuple[dict[str, list[str]], set[str], list[str]]:
    """The classes of each clause of `contract`, which are the verdicts of its cells, the subjects the
    documents name, and where cells and clauses do not answer for each other: a cell of a subject is of
    one clause, so no difference of a subject stands outside the contract."""
    classes: dict[str, list[str]] = {}
    subjects: dict[str, str] = {}
    found = []
    for path, text in sorted(contract.items()):
        named, clauses, wrong = contract_clauses(path, text)
        found += wrong
        for subject in sorted(named):
            if subject in subjects:
                found.append(f"{path}: {subject} is a subject of {subjects[subject]} too")
            subjects[subject] = path
        keys = [key for key in cells if key.split(" ", 1)[0] in named]
        found += [f"{path}: {subject} has no row in {CELLS}"
                  for subject in sorted(named - {key.split(" ", 1)[0] for key in keys})]
        holders: dict[str, list[str]] = {key: [] for key in keys}
        for clause in clauses:
            taken = []
            for pattern in clause.cells:
                met = fnmatch.filter(keys, pattern)
                if not met:
                    found.append(f"{clause.at}: {clause.name}: no cell of the document's subjects is {pattern!r}")
                taken += met
            for key in dict.fromkeys(taken):
                holders[key].append(clause.name)
            classes[clause.name] = sorted({cells[key].split(" ", 1)[0] for key in taken}) or [NOT_JUDGED]
        for key, names in sorted(holders.items()):
            if len(names) != 1:
                found.append(f"{path}: the cell {key!r} ({cells[key].split(' ', 1)[0]}) is of "
                             + (f"{len(names)} clauses: {', '.join(names)}" if names else "no clause of the contract"))
    return classes, set(subjects), found


def contract_findings(inputs: Inputs, read: Reader) -> list[str]:
    """What is wrong with the contract's documents, against the tables and the places they cite."""
    return [*contract_classes(inputs.contract, inputs.cells)[2],
            *(line for path, text in sorted(inputs.contract.items())
              for clause in contract_clauses(path, text)[1] for line in evidence_findings(clause, read))]


def tree_reader(root: pathlib.Path) -> Reader:
    @functools.cache  # many rows cite one file
    def read(path: str) -> str | None:
        target = root / path
        # A path that leaves the tree reads nothing, whatever place the tree has. zenoh-pico's place in a
        # checkout made beside a clone is a link to the clone's (git_tree.link_submodules), so a path of it
        # is held to where that leads.
        within = root / PICO_PIN if path.startswith(PICO_ROOT) else root
        try:
            target.resolve().relative_to(within.resolve())
        except ValueError:
            return None
        if not target.is_file():
            return None
        return target.read_text(encoding="utf-8", errors="replace")
    return read


def added_findings(before: dict[str, str] | None, after: dict[str, str], drawn_before: set[str] | None,
                   drawn_after: set[str] | None, compared_before: set[str]) -> list[str]:
    """The lines of the list `after` (HEAD's) that `before` (BASE's, None where BASE has no list)
    lacks and that HEAD's drawn list did not gain: BASE's drawn list (None where BASE draws none)
    has the function already, or HEAD's (None likewise) has it not. A function BASE's cell rows name
    (`compared_before`) is a comparison taken away whatever the drawn lists say."""
    if before is None:
        return []
    found = []
    for fn in sorted(set(after) - set(before)):
        if fn in compared_before:
            found.append(f"{NOT_COMPARED}: {fn}: a line the range adds for a function the base compares, which "
                         f"takes the comparison away; keep its rows in {CELLS}")
        elif fn in (drawn_before or set()):
            found.append(f"{NOT_COMPARED}: {fn}: a line the range adds for a function the base's drawn list already "
                         f"has; only a function the range's drawing gains is listed, so give its cells rows in {CELLS}")
        elif fn not in (drawn_after or set()):
            found.append(f"{NOT_COMPARED}: {fn}: a line the range adds for a function its own drawn list does not have")
    return found


def parted_findings(before: dict[str, str], after: dict[str, str], recorded: bool) -> list[str]:
    """The cells of `after` (HEAD's rows) whose verdict moved, against `before` (BASE's), between
    `compared` and one that holds two answers, where the range records no change of the interface."""
    if recorded:
        return []
    found = []
    for key in sorted(set(before) & set(after)):
        was, now = (rows[key].split(" ", 1)[0] for rows in (before, after))
        if (was == "compared" and now in APART) or (was in APART and now == "compared"):
            found.append(f"{CELLS}: {key}: `{was}` at the base and `{now}` now, and the range records no change of "
                         f"the interface; say it in {PENDING_RECORDS}/<name>.toml, as a `correction` where only the "
                         f"words of a revision were wrong")
    return found


def records_pico(register_moved: bool, pending: dict[str, str]) -> bool:
    """Whether a range that writes the pending records `pending` (path to text), and moves the pico
    family's register or not, records a change of that family: a record that names no family is its."""
    return register_moved or any(read_decl_toml(text).get("family", "capi-pico") == "capi-pico"
                                 for text in pending.values())


def _git(root: pathlib.Path, *args: str, stdin: bytes | None = None) -> bytes:
    done = subprocess.run(["git", *args], cwd=root, input=stdin, capture_output=True, check=False)
    if done.returncode != 0:
        said = done.stderr.decode("utf-8", "replace").strip().splitlines()[-1:]
        raise LookupError(f"git {' '.join(args)} ended {done.returncode}: {said[0] if said else 'no word'}")
    return done.stdout


def _blobs(root: pathlib.Path, rev: str, paths: list[str]) -> dict[str, bytes]:
    """The content of each of `paths` at the commit `rev`, read by one `git cat-file --batch`."""
    out: dict[str, bytes] = {}
    if not paths:
        return out
    data = _git(root, "cat-file", "--batch", stdin="".join(f"{rev}:{p}\n" for p in paths).encode("utf-8"))
    at = 0
    for path in paths:
        end = data.index(b"\n", at)
        header = data[at:end].split(b" ")
        if len(header) != 3 or header[1] != b"blob":
            raise LookupError(f"{rev}:{path} is no blob ({data[at:end].decode('utf-8', 'replace')})")
        size = int(header[2])
        out[path] = data[end + 1:end + 1 + size]
        at = end + 1 + size + 1
    return out


def at_commit(root: pathlib.Path, rev: str) -> tuple[dict[str, str] | None, set[str] | None, dict[str, str]]:
    """At the commit `rev`: the rows of the list (None where it has neither list nor cell, as before
    both were born), the functions and values of its drawn reference (None where it has none) and its
    cell rows."""
    present = set(_git(root, "ls-tree", "-r", "--name-only", rev, "--", NOT_COMPARED, NOT_COMPARED_BEFORE, REFERENCE, CELLS)
                  .decode("utf-8").splitlines())
    blobs = _blobs(root, rev, sorted(present))
    groups = {f"{rev[:12]}:{path}": blobs[path].decode("utf-8") for path in present - {REFERENCE, CELLS}}
    rows = listed_rows(groups) if groups or CELLS in present else None
    drawn = None
    if REFERENCE in present:
        doc = json.loads(blobs[REFERENCE])
        if reference_findings(doc) and reference_findings(doc, REFERENCE_BEFORE):
            raise ValueError(f"{rev[:12]}:{REFERENCE} is not in the form --draw writes")
        drawn = {*doc["functions"], *doc.get("option_values", ())}
    cells = table_rows(blobs[CELLS].decode("utf-8"), f"{rev[:12]}:{CELLS}") if CELLS in present else {}
    return rows, drawn, cells


def functions_compared(cells: dict[str, str]) -> set[str]:
    """The functions and values the rows `cells` compare, a function's named scene comparing none."""
    return {fn for fn, _, cell in (key.partition(" ") for key in cells) if not _NAMED_SCENE.fullmatch(cell)}


def texts_at(root: pathlib.Path, rev: str, moved: list[str]) -> dict[str, str]:
    """The text of each of the sources `moved` the commit `rev` has."""
    if not moved:
        return {}
    present = _git(root, "ls-tree", "-r", "--name-only", "-z", rev, "--", *moved).decode("utf-8").split("\0")
    return {path: data.decode("utf-8", "replace")
            for path, data in _blobs(root, rev, [path for path in present if path]).items()}


def bypass_findings(before: dict[str, str], after: dict[str, str]) -> list[str]:
    """What a range adds to the sources whose test judges the two libraries by itself: none where
    `after` (HEAD's texts, by path) has no more of them than `before` (BASE's)."""
    was, now = ({path for path, text in side.items() if judges_by_itself(text)} for side in (before, after))
    if len(now) <= len(was):
        return []
    return [f"{path}: a test runs wz's library and zenoh-pico's and judges the two by itself: judge them through "
            f"crates/wz-integration-tests/src/two_libraries.rs, whose door for two answers asks for the cell"
            for path in sorted(now - was)]


def comment_findings(before: dict[str, list[tuple[int, str]]], after: dict[str, list[tuple[int, str]]]) -> list[str]:
    """What a range adds to the comments that say wz and zenoh-pico differ and name no cell: none
    where the count of `after` (HEAD's, by path) is no higher than that of `before` (BASE's)."""
    was, now = (sum(map(len, side.values())) for side in (before, after))
    if now <= was:
        return []
    old = {said for found in before.values() for _, said in found}
    new = [f"{path}:{at}: a comment says wz and zenoh-pico differ and names no cell: {said[:120]!r}"
           for path, found in sorted(after.items()) for at, said in found if said not in old]
    return [f"{now} comment(s) of the sources the range changes judge zenoh-pico by themselves, {was} at the base; the "
            f"cell judges and the comment names it (cell \x60<row key>\x60, a row of {CELLS})", *new]


def run_added(root: pathlib.Path, range_: str) -> int:
    base, dots, head = range_.partition("..")
    if not base or not dots or not head or head.startswith("."):
        print("capi-pico-differential: --added takes '<base>..<commit>'", file=sys.stderr)
        return 2
    try:
        moved = [path for path in _git(root, "diff", "--name-only", "--no-renames", "-z", base, head, "--", COMMENTED)
                 .decode("utf-8").split("\0") if path.endswith(".rs")]
        was, now = texts_at(root, base, moved), texts_at(root, head, moved)
        said = comment_findings(*({path: judging_comments(text) for path, text in side.items()} for side in (was, now)))
        said += bypass_findings(was, now)
        before, drawn_before, cells_before = at_commit(root, base)
        after, drawn_after, cells_after = at_commit(root, head)
        written = _git(root, "diff", "--name-only", "--no-renames", "--diff-filter=AM", "-z", base, head, "--",
                       PENDING_RECORDS, REGISTER).decode("utf-8").split("\0")
        pending = texts_at(root, head, [path for path in written if path.endswith(".toml") and path != REGISTER])
        said += parted_findings(cells_before, cells_after, records_pico(REGISTER in written, pending))
    except (LookupError, ValueError) as err:
        print(f"capi-pico-differential: could not read the range: {err}", file=sys.stderr)
        return 2
    for line in said:
        print(f"capi-pico-differential: FAIL {line}")
    if said:
        return 1
    if after is None:
        print(f"capi-pico-differential: PASS {head[:12]} holds no {NOT_COMPARED}; --check judges that")
        return 0
    if before is None:
        print(f"capi-pico-differential: PASS {base[:12]} holds no {NOT_COMPARED}: the list is born in the range")
        return 0
    findings = added_findings(before, after, drawn_before, drawn_after, functions_compared(cells_before))
    for line in findings:
        print(f"capi-pico-differential: FAIL {line}")
    if findings:
        return 1
    print(f"capi-pico-differential: PASS {head[:12]} adds {len(set(after) - set(before))} line(s) to "
          f"{NOT_COMPARED} against {base[:12]}, each for a function or value the range's drawn list gained, no comment or test that judges zenoh-pico by itself, and no "
          "answer that parts from zenoh-pico's, or comes back to it, unrecorded")
    return 0


def run_check(root: pathlib.Path) -> int:
    try:
        inputs, findings = load(root, tree_pin)
        inputs = replace(inputs, policies=declared_policies(root))
    except (OSError, ValueError) as err:
        print(f"capi-pico-differential: FAIL: {err}")
        return 1
    more, _ = check(inputs, tree_reader(root))
    findings += more
    cells, _ = cells_of(inputs)
    rowed = {key.split(" ", 1)[0] for key in inputs.cells if not _NAMED_SCENE.fullmatch(key.partition(" ")[2])}
    try:
        sources = [path for path in _git(root, "ls-files", "-z", "--", COMMENTED).decode("utf-8").split("\0")
                   if path.endswith(".rs") and (root / path).is_file()]
    except LookupError as err:
        print(f"capi-pico-differential: FAIL: the tree's sources cannot be listed: {err}")
        return 1
    texts = {path: (root / path).read_text(encoding="utf-8", errors="replace") for path in sources}
    findings += [line for path, text in texts.items()
                 for line in (*named_findings(path, text, inputs.cells), *held_findings(path, text, inputs.cells))]
    for line in findings:
        print(f"capi-pico-differential: {line}")
    total, lacked = len(inputs.inventory), len(inputs.lacks)
    exempt = sum(1 for fn in inputs.lacks if inputs.cells.get(f"{fn} 0 {MISSING}", "").startswith("exempt "))
    print(f"capi-pico-differential: {total} functions zenoh-pico's build lets a program bind; "
          f"{len(set(inputs.inventory) - rowed - inputs.lacks)} of the {total - lacked} wz exports not compared with "
          f"zenoh-pico ({sum(len(c) for fn, c in cells.items() if fn not in inputs.lacks)} cells, {len(inputs.cells)} "
          f"rows); {lacked} wz does not export ({exempt} exempt); {len(set(inputs.values) - rowed)} of the "
          f"{len(inputs.values)} values of the options' enums not compared; "
          f"{sum(len(judging_comments(text)) for text in texts.values())} comment(s) say wz and zenoh-pico differ and "
          f"name no cell; {sum(map(judges_by_itself, texts.values()))} source(s) of tests judge the two libraries by "
          f"themselves")
    classes, stated, _ = contract_classes(inputs.contract, inputs.cells)
    said = [cls for of in classes.values() for cls in of]
    print(f"capi-pico-differential: the contract states {len(classes)} clause(s) of {len(stated)} of the "
          f"{total + len(inputs.values)} functions and values, whose cells are "
          + ", ".join(f"{cls} in {said.count(cls)}" for cls in (*VERDICTS, NOT_JUDGED) if cls in said)
          + f"; {sum(value.startswith('wz-defect ') for value in inputs.cells.values())} cell(s) are a defect of wz's own")
    if findings:
        print(f"capi-pico-differential: FAIL ({len(findings)} finding(s))")
        return 1
    print("capi-pico-differential: OK")
    return 0


# --- the drawing of the reference (design 2.1) -----------------------------------------------------


class Refusal(Exception):
    """A tree no reference is drawn from."""


def entry_names(protos: dict[str, str]) -> list[str]:
    """The functions the headers declare under a name a program may write: none an underscore
    begins (ISO C 7.1.3)."""
    return sorted(fn for fn in protos if fn[:1] in _WRITABLE)


def link_probe(entries: list[str]) -> str:
    """The probe of the link closure: the headers, then the address of each of `entries`, so the
    object it compiles to leaves undefined each function a call of one of them binds in a library,
    one a body the headers inline calls included."""
    return '#include "probe_head.c"\n' + "".join(f"__typeof__(&{fn}) {_P}_link_{fn} = &{fn};\n" for fn in entries)


def drawn_document(protos: dict[str, str], referenced: frozenset[str], exported: frozenset[str],
                   wz: frozenset[str], values: dict[str, str], pin: str, profile: str, target: str) -> dict:
    """The reference: `protos` the functions the headers declare, `referenced` the names the link
    probe leaves undefined, `exported` and `wz` the functions zenoh-pico's library and wz's export,
    `values` the values of the options' enums (`option_values`).
    A ValueError where a function the headers reach has no prototype of theirs."""
    entries = set(entry_names(protos))
    inventory = sorted(referenced & exported)
    unread = [fn for fn in inventory if fn not in protos]
    if unread:
        raise ValueError(f"{len(unread)} function(s) the headers reach are declared outside them, {unread[0]} "
                         "first, and the inventory holds only prototypes the headers state")
    return {"format": REFERENCE_FORMAT, "version": REFERENCE_VERSION, "pin": pin, "profile": profile,
            "target": target, "functions": {fn: protos[fn] for fn in inventory}, "option_values": values,
            "wz_lacks": sorted(set(inventory) - wz),
            "header_bodies": sorted(entries - referenced),
            "unlinkable": sorted((entries & referenced) - exported),
            "unreached": sorted(exported - referenced)}


def held_refusals(decl: dict, enabled: set[str], on: frozenset[str]) -> list[str]:
    """Each switch a session's policy holds (`wz_config.policy_held_switches`) whose capability the
    all-doors library has (`enabled`) and the reference's header leaves off (`on`, the switches it
    states on): the control a size reading builds leaves such a switch off, and the reference of
    the surface leaves out no function that library carries."""
    import wz_config

    held = wz_config.policy_held_switches(decl)
    out = []
    for row in decl["switches"]:
        cap = row.get("anchor", "").removeprefix(wz_config.PICO_DROP_IN)
        if row["switch"] in held and cap in enabled and row["switch"] not in on:
            out.append(f"{row['switch']}: the package carries {cap} and zenoh-pico was built without it")
    return out


def shared_object(library, name: str) -> pathlib.Path:
    """The one `lib<name>.so` the directories a tree's library is loaded from hold."""
    hits = sorted({d / f"lib{name}.so" for d in library.run_from if (d / f"lib{name}.so").is_file()})
    if len(hits) != 1:
        raise Refusal(f"the tree holds {len(hits)} lib{name}.so where {library.label} is loaded from, not one")
    return hits[0]


def draw(top: pathlib.Path) -> dict:
    """The reference drawn from `top`, a tree `pico_upstream_programs.py --build-into` built of the
    package profile from this checkout (`read_asked` refuses another): the headers of its zenoh-pico
    read and probed by the pinned compiler, and the two shared libraries read."""
    import capi_abi_baseline_gate as abi
    import elf_facts
    import pico_upstream_programs as pup
    import pico_windows_package as pwp
    import wz_config

    manifest, libs, _ = pup.read_asked(argparse.Namespace(prebuilt=str(top), package=None, width=None))
    release = wz_config.PACKAGE_PICO_PROFILE.stem
    profile = (manifest.get("inputs") or {}).get("profile")
    if profile != {"name": release}:
        raise Refusal(f"{top} is a build of the profile {profile}, and the reference is the package's, {release}")
    library, reference = libs[pup.LIBRARY], libs[pup.REFERENCE]
    if library.instrumentation or reference.instrumentation:
        raise Refusal(f"{top} was built under {library.instrumentation.word or reference.instrumentation.word}, "
                      "which exports what the package build does not")
    pin = tree_pin(ROOT)
    checked_out = _git(ROOT / PICO_PIN, "rev-parse", "HEAD").decode("utf-8").strip()
    if pin is None or checked_out != pin:
        raise Refusal(f"{PICO_PIN} is checked out at {checked_out[:12]} and the tree pins {(pin or 'none')[:12]}")
    decl = wz_config.load_decl()
    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    plan = pup.resolved_library(decl, release)
    enabled = wz_config.enabled_features(table, pwp.library_features(plan["features"], table))
    held = held_refusals(decl, enabled, reference.on)
    if held:
        raise Refusal("; ".join(held))
    triple = pup.host_triple()
    target = next((key for key, spec in abi.TARGETS.items() if spec["triple"] == triple), None)
    if target is None:
        raise Refusal(f"the pinned compiler reads no headers for {triple}")
    why = abi.compiler()
    if why:
        raise Refusal(why)
    search: tuple[pathlib.Path, ...] = ()
    if reference.tls:
        given = os.environ.get("WZ_MBEDTLS_PREFIX")
        search = (pup.mbedtls_prefix(pathlib.Path(given) if given else pup.artifact(pup.MBEDTLS_PRODUCT)) / "include",)
    population = abi.Population(name="zenoh-pico", target=target, roots=(reference.includes[0],),
                                entries=("zenoh-pico.h",), prefixes=_EVERY_NAME, macro_prefixes=(), search=search,
                                defines=(abi.TARGETS[target]["platform"],))
    protos = abi.extract(population)["functions"]
    with tempfile.TemporaryDirectory(prefix="pico-reference-") as tmp:
        work = pathlib.Path(tmp)
        includes, _ = abi.stage(work, population)
        (work / "probe_link.c").write_text(link_probe(entry_names(protos)), encoding="utf-8")
        abi.run([abi.ZIG, "cc", *abi.TARGETS[target]["flags"], f"-std={population.std}", *includes, "-c",
                 "probe_link.c", "-o", "probe_link.o"], work)
        referenced = elf_facts.undefined_symbols((work / "probe_link.o").read_bytes())
    exported = elf_facts.exported_functions(shared_object(reference, "zenohpico").read_bytes())
    wz = elf_facts.exported_functions(shared_object(library, pwp.LIBRARY).read_bytes())
    return drawn_document(protos, referenced, exported, wz, header_values(ROOT), pin, release, triple)


def reference_text(doc: dict) -> str:
    """A drawn reference as `--draw` writes it and the tree commits it."""
    return json.dumps(doc, indent=1, sort_keys=True) + "\n"


def drawn_differences(committed: dict | None, drawn: dict) -> list[str]:
    """What the committed reference says otherwise than the one drawn: each word, and of each set
    of names the first ones gained and lost."""
    if committed is None:
        return [f"{REFERENCE} is not in the tree"]
    out = []
    for key in sorted(set(committed) | set(drawn)):
        was, now = committed.get(key), drawn.get(key)
        if was == now:
            continue
        if isinstance(was, (dict, list)) and isinstance(now, (dict, list)):
            gained, lost = sorted(set(now) - set(was)), sorted(set(was) - set(now))
            moved = sorted(fn for fn in set(was) & set(now) if isinstance(was, dict) and was[fn] != now[fn])
            out.append(f"{key}: {len(gained)} gained ({', '.join(gained[:5])}), {len(lost)} lost "
                       f"({', '.join(lost[:5])}), {len(moved)} otherwise ({', '.join(moved[:5])})")
        else:
            out.append(f"{key}: committed {was!r}, drawn {now!r}")
    return out


def run_draw(top: str, judge: bool) -> int:
    import capi_abi_baseline_gate as abi
    import elf_facts
    import pico_upstream_programs as pup

    try:
        doc = draw(pathlib.Path(top).resolve())
    except (Refusal, pup.Refusal, abi.Refusal, elf_facts.ElfError, LookupError, OSError, ValueError) as err:
        print(f"capi-pico-differential: no reference is drawn from {top}: {err}", file=sys.stderr)
        return 2
    path = ROOT / REFERENCE
    if not judge:
        path.write_text(reference_text(doc), encoding="utf-8")
        print(f"capi-pico-differential: wrote {REFERENCE}: {len(doc['functions'])} functions, "
              f"{len(doc['option_values'])} values of the options' enums, "
              f"{len(doc['wz_lacks'])} wz does not export, {len(doc['header_bodies'])} header bodies, "
              f"{len(doc['unlinkable'])} unlinkable, {len(doc['unreached'])} unreached")
        return 0
    differences = drawn_differences(json.loads(path.read_text(encoding="utf-8")) if path.is_file() else None, doc)
    for line in differences:
        print(f"capi-pico-differential: FAIL {REFERENCE} {line}")
    if differences:
        print(f"capi-pico-differential: draw it again (--draw {top}) and commit what it writes")
        return 1
    print(f"capi-pico-differential: PASS {REFERENCE} is what {top} draws: {len(doc['functions'])} functions, "
          f"{len(doc['wz_lacks'])} wz does not export")
    return 0


# --- the cell runner: one C program for both arms, and the judgement of its records ---------------
#
# Design sections 4.1 and 4.2. The program is written from the inventory, the families and the rows,
# compiled once against zenoh-pico's headers and linked twice, against the oracle libzenohpico and
# against wz's library of the same arm; each cell runs in a child of its own, so a crash is an
# outcome. Its records are compared by --compare under the verdict of each cell's row.

#: The prefix of every name the program defines, so none meets a name of zenoh-pico.
_P = "wzd"
#: The byte an object of the junk class is filled with, and the length of the over-limit text.
JUNK = 0xA5
#: The defaults no function of zenoh-pico writes: the close's, whose one member is a filler and whose
#: door no header declares, and the scout's, whose door its library does not define and whose values
#: its config's keys state.
_DEFAULTS = {
    "z_close_options_t": "memset(&{v}, 0, sizeof {v});",
    "z_scout_options_t": "memset(&{v}, 0, sizeof {v}); {v}.what = (z_what_t)atoi(Z_CONFIG_SCOUTING_WHAT_DEFAULT); "
                         "{v}.timeout_ms = (uint32_t)atoi(Z_CONFIG_SCOUTING_TIMEOUT_DEFAULT);",
}
#: What a member of an enum's type out of its range holds: past the greatest value of each.
PAST_ENUM = 0x7F
OVER_LIMIT = 65536
#: How long a cell's child may run before it is stopped, in seconds.
CELL_SECONDS = 10
#: The field of a cell stopped so. Of zenoh-pico it may be the outcome of a call that never returns;
#: of wz's library it measures nothing (`compare`).
STOPPED = f"signal={int(signal.SIGALRM)}"
#: The exit of a cell whose world could not be made: neither did it measure anything.
NO_WORLD = 97
#: What a cell waiting for a value a callback lends is told of a callback dropped with none lent.
NONE_CAME = 2
#: How many cells run at once. A cell waits more than it computes: for a time-out of zenoh-pico's
#: socket as its session closes, or for the end of a scout. Each is a process of its own with a peer
#: of its own, so the waits of the cells stand side by side.
CELLS_AT_ONCE = 16

#: The class a parameter takes in a cell that varies another: the first of these the runner can
#: make. A family absent here is not made yet, and its functions' cells are unmade.
TYPICAL = {
    "owned-target": ("gravestone", "junk"),
    "internal-state": ("live",),
    "owned-read": ("live", "live-empty", "gravestone"),
    "moved": ("live", "gravestone"),
    "loaned-read": ("typical", "boundary", "live-empty", "loan-of-gravestone"),
    "loaned-write": ("typical", "boundary", "live-empty", "loan-of-gravestone"),
    "view-target": ("junk",),
    "text": ("typical",),
    "bytes-read": ("typical",),
    "unsigned": ("typical",),
    "signed": ("one",),
    "out-value": ("valid",),
    "value-read": ("typical",),
    "options": ("defaulted",),
    "callback": ("counting",),
    "context": ("sentinel",),
    "bytes-target": ("valid",),
    "cursor": ("fresh",),
    "view-read": ("typical",),
    "enum": ("each-enumerator",),
    "boolean": ("true",),
    "floating": ("one",),
}

#: A role (design, 3.2): a parameter that is the length of the buffer another one points to, by
#: (function, parameter): its classes are read against that buffer, and a length past it reads
#: memory neither library owns, so such a cell is not run.
LENGTH_OF = {
    ("z_bytes_copy_from_buf", 3): 2,
    ("z_bytes_from_buf", 3): 2,
    ("z_bytes_from_static_buf", 3): 2,
    ("z_bytes_writer_write_all", 3): 2,
    ("z_encoding_from_substr", 3): 2,
    ("z_encoding_set_schema_from_substr", 3): 2,
    ("z_get_with_parameters_substr", 4): 3,
    ("z_keyexpr_concat", 4): 3,
    ("z_keyexpr_from_substr", 3): 2,
    ("z_keyexpr_is_canon", 2): 1,
    ("z_querier_get_with_parameters_substr", 3): 2,
    ("z_slice_copy_from_buf", 3): 2,
    ("z_slice_from_buf", 3): 2,
    ("z_string_copy_from_substr", 3): 2,
    ("z_view_keyexpr_from_substr", 3): 2,
    ("z_view_keyexpr_from_substr_unchecked", 3): 2,
    ("z_view_slice_from_buf", 3): 2,
    ("z_view_string_from_substr", 3): 2,
    ("ze_serialize_buf", 3): 2,
    ("ze_serialize_substr", 3): 2,
    ("ze_serializer_serialize_buf", 3): 2,
    ("ze_serializer_serialize_substr", 3): 2,
}
#: A role: a parameter that points at the length of the text another one points to, which the call
#: writes the text's new length back to, by (function, parameter).
LENGTH_AT = {
    ("z_keyexpr_canonize", 2): 1,
    ("z_keyexpr_from_substr_autocanonize", 3): 2,
    ("z_view_keyexpr_from_substr_autocanonize", 3): 2,
}
#: A role: a timestamp the call reads a clock for, so no two runs are told one time.
CLOCKED = frozenset({("z_timestamp_new", 1)})
#: A role: a parameter that is a key of a config, whose typical value is one a config has.
CONFIG_KEY = frozenset({("zp_config_get", 2), ("zp_config_insert", 2)})
#: A role: a config the call opens a session by, whose live one names the peer of the cell.
DIALS = frozenset({("z_open", 2)})
#: A role: a returned text that ends at a NUL, so it is read and not only placed.
TEXT_RETURNS = frozenset({"zp_config_get"})
#: A role: a length the call keeps with its buffer and reads no byte by, so one past the buffer is
#: asked too, and of what the call made the bytes are not read.
KEPT_LENGTH = frozenset({("z_bytes_from_buf", 3), ("z_bytes_from_static_buf", 3), ("z_slice_from_buf", 3),
                         ("z_view_slice_from_buf", 3), ("z_view_string_from_substr", 3)})
#: A role: a payload the call reads one value out of, whose typical one holds a value of that type.
SERIALIZED = {
    ("ze_deserialize_bool", 1): "ze_serialize_bool(&{v}, true)",
    ("ze_deserialize_double", 1): "ze_serialize_double(&{v}, 1.5)",
    ("ze_deserialize_float", 1): "ze_serialize_float(&{v}, 1.5f)",
    **{(f"ze_deserialize_{sign}int{bits}", 1): f"ze_serialize_{sign}int{bits}(&{{v}}, {'' if sign else '-'}2)"
       for sign in ("", "u") for bits in (8, 16, 32, 64)},
    ("ze_deserialize_slice", 1): 'ze_serialize_buf(&{v}, (const uint8_t *)"live", 4)',
    ("ze_deserialize_string", 1): 'ze_serialize_str(&{v}, "live")',
}
#: A role: a mutex the call is handed held, as its contract asks; handed to one that locks, it is free.
HELD = frozenset({("z_mutex_unlock", 1), ("z_condvar_wait", 2), ("z_condvar_wait_until", 2)})
#: A role: a time the call waits to, which no run reaches where its cell is one a thread wakes.
DEADLINE = frozenset({("z_condvar_wait_until", 3)})
#: The calls a second thread of the cell ends: it locks the mutex the wait lets go of, and signals.
WOKEN = frozenset({"z_condvar_wait", "z_condvar_wait_until"})
#: A condvar of zeroed bytes reads its deadline on the wall clock, where one of the monotonic clock is
#: long past: the wait ends by it at once, and beside a waker by whichever came first.
_ENDS_PAST_ITS_DEADLINE = ("z_condvar_wait_until", 1, "loan-of-gravestone")
#: The calls handed a context and no drop of it: the context stays the program's, so none is owed.
_KEEPS_ITS_CONTEXT = frozenset({"z_task_init"})
UNHELD = "the call is undefined on a mutex its thread does not hold"
RELOCKED = "a thread that locks a mutex it holds waits for ever"
#: The stems of the values of the system, which have no check: whether one holds anything is read off
#: its bytes, against those its null function leaves (`@_is`). glibc's free mutex reads as its null.
_SYSTEM_STEMS = ("mutex", "condvar", "task")
#: The functions of a queue of elements, which hand it as a context: its kind, and what the call does.
_QUEUED = re.compile(r"_z_(?P<kind>fifo|ring)_mt_(?P<does>push|pull|try_pull)")
#: The functions of a count of references, which take the count or the place it stands in.
_COUNTING = re.compile(r"_z_rc_(init|increase_strong|decrease_strong|strong_count)")
#: A role: a capacity, which the reading of what the call made asks.
CAPACITY = frozenset({("_z_fifo_mt_init", 2), ("_z_ring_mt_init", 2)})
#: A role: a text that names an address of the cell's own link, whose port is another in each run.
PORTED = frozenset({("z_link_src", 2), ("z_link_dst", 2)})
PAST_BUFFER = "a length past its buffer reads memory neither library owns"

#: The entities a session declares, by the stem of the owned type: the declaration on the cell's
#: session at the key {key}, a counting closure in it where it takes one.
_ENTITIES = {
    "publisher": "z_declare_publisher({p}_session(), &{v}, {p}_key_of({key}), NULL)",
    "querier": "z_declare_querier({p}_session(), &{v}, {p}_key_of({key}), NULL)",
    "subscriber": "z_declare_subscriber({p}_session(), &{v}, {p}_key_of({key}), {p}_quiet_sample(), NULL)",
    "queryable": "z_declare_queryable({p}_session(), &{v}, {p}_key_of({key}), {p}_quiet_query(), NULL)",
    "liveliness_token": "z_liveliness_declare_token({p}_session(), &{v}, {p}_key_of({key}), NULL)",
    "advanced_publisher": "ze_declare_advanced_publisher({p}_session(), &{v}, {p}_key_of({key}), NULL)",
    "advanced_subscriber": "ze_declare_advanced_subscriber({p}_session(), &{v}, {p}_key_of({key}), {p}_quiet_sample(), NULL)",
    "link_events_listener": "z_declare_link_events_listener({p}_session(), &{v}, {p}_quiet_link_event(), NULL)",
    "transport_events_listener":
        "z_declare_transport_events_listener({p}_session(), &{v}, {p}_quiet_transport_event(), NULL)",
    "query": "{p}_query(&{v}, {key})",
    "matching_listener": "{p}_matching(&{v})",
    "sample_miss_listener": "{p}_misses(&{v})",
}
#: The calls that declare a subscriber whose key `z_subscriber_keyexpr` does not find in
#: zenoh-pico: that is that function's own cell, and no part of what these did.
_KEY_UNREAD = frozenset({"z_liveliness_declare_subscriber", "ze_advanced_subscriber_detect_publishers"})
#: A role: a start of a task, read by whether the task runs once it answered.
_STARTS = {"zp_start_read_task": "zp_read_task_is_running", "zp_start_lease_task": "zp_lease_task_is_running"}
#: The closures a cell counts the calls and the drops of, by stem, and what a call hands each.
_CLOSURES = {
    "closure_hello": "z_loaned_hello_t *", "closure_link": "z_loaned_link_t *",
    "closure_link_event": "z_loaned_link_event_t *",
    "closure_matching_status": "const z_matching_status_t *", "closure_miss": "const ze_miss_t *",
    "closure_query": "z_loaned_query_t *", "closure_reply": "z_loaned_reply_t *",
    "closure_sample": "z_loaned_sample_t *", "closure_transport": "z_loaned_transport_t *",
    "closure_transport_event": "z_loaned_transport_event_t *", "closure_zid": "const z_id_t *",
}
#: The values a callback lends, which a cell clones out of it.
_LENT = ("sample", "query", "reply", "transport", "link", "transport_event", "link_event", "hello")

#: How a value of an owned type is made, by the type's stem: live, live-empty and boundary (one
#: byte). A handle has no empty state and no length, so its three are the states of 3.3: open or
#: declared; with its session closed under it, or itself closed; and, of a session, opened with no
#: task of the library's, of an entity, declared on a key of one byte. A stem absent here has those
#: classes unmade.
_LIVE = {
    # zenoh-pico's null key is the key of no text, so its empty one is that state.
    "keyexpr": ('z_keyexpr_from_str(&{v}, "demo/example/a")', "z_internal_keyexpr_null(&{v})",
                'z_keyexpr_from_str(&{v}, "a")'),
    "session": ("{p}_open(&{v}, 1)", "({p}_open(&{v}, 1), z_close(z_session_loan_mut(&{v}), NULL))",
                "{p}_open(&{v}, 0)"),
    **{stem: (made.replace("{key}", '"demo/example/a"'),
              "(" + made.replace("{key}", '"demo/example/a"') + ", z_close(z_session_loan_mut(&{p}_shared), NULL))",
              made.replace("{key}", '"a"') if "{key}" in made else None)
       for stem, made in _ENTITIES.items()},
    # A closure of no function is its empty state, and one of no drop its boundary.
    **{stem: (f"{ns}_{stem}(&{{v}}, {{p}}_on_{stem}, {{p}}_dropped, &{{p}}_counts[{{at}}])",
              f"{ns}_{stem}(&{{v}}, NULL, NULL, NULL)",
              f"{ns}_{stem}(&{{v}}, {{p}}_on_{stem}, NULL, &{{p}}_counts[{{at}}])")
       for stem, ns in ((stem, "ze" if stem == "closure_miss" else "z") for stem in _CLOSURES)},
    # What a peer sends: empty is a payload of no byte, boundary a key and a payload of one.
    "sample": ('{p}_sample(&{v}, "demo/example/a", "live")', '{p}_sample(&{v}, "demo/example/a", "")',
               '{p}_sample(&{v}, "a", "a")'),
    "reply": ('{p}_reply(&{v}, "demo/example/a", "live", 0)', '{p}_reply(&{v}, "demo/example/a", "", 0)',
              '{p}_reply(&{v}, "a", "a", 0)'),
    "reply_err": ('{p}_reply_err(&{v}, "live")', '{p}_reply_err(&{v}, "")', '{p}_reply_err(&{v}, "a")'),
    # A node and a link have a handle's states, and no key to be of one byte; what tells of one tells
    # typically of its coming, and at its boundary of its going. A Hello may name no locator.
    **{stem: (made, f"({made}, z_close(z_session_loan_mut(&{{p}}_shared), NULL))", going) for stem, made, going in (
        ("transport", "{p}_transport(&{v})", None), ("link", "{p}_link(&{v})", None),
        ("transport_event", "{p}_transport_event(&{v}, 0)", "{p}_transport_event(&{v}, 1)"),
        ("link_event", "{p}_link_event(&{v}, 0)", "{p}_link_event(&{v}, 1)"))},
    "hello": ("{p}_hello(&{v}, 2)", "{p}_hello(&{v}, 0)", "{p}_hello(&{v}, 1)"),
    "string_array": ("{p}_texts(&{v}, 2)", "{p}_texts(&{v}, 0)", "{p}_texts(&{v}, 1)"),
    # A token has no length; what stands for its empty state is one cancelled.
    "cancellation_token": ("z_cancellation_token_new(&{v})",
                           "(z_cancellation_token_new(&{v}), z_cancellation_token_cancel(z_cancellation_token_loan_mut(&{v})))",
                           None),
    # An encoding is empty of its schema, its name being an id; a text of no name is a schema whole.
    "encoding": ('z_encoding_from_str(&{v}, "text/plain;live")', 'z_encoding_from_str(&{v}, "text/plain")',
                 'z_encoding_from_str(&{v}, "a")'),
    "string": ('z_string_copy_from_str(&{v}, "live")', "z_string_empty(&{v})", 'z_string_copy_from_str(&{v}, "a")'),
    "slice": ('z_slice_copy_from_buf(&{v}, (const uint8_t *)"live", 4)', "z_slice_empty(&{v})",
              'z_slice_copy_from_buf(&{v}, (const uint8_t *)"a", 1)'),
    "bytes": ('z_bytes_copy_from_buf(&{v}, (const uint8_t *)"live", 4)', "z_bytes_empty(&{v})",
              'z_bytes_copy_from_buf(&{v}, (const uint8_t *)"a", 1)'),
    "bytes_writer": ('(z_bytes_writer_empty(&{v}), z_bytes_writer_write_all(z_bytes_writer_loan_mut(&{v}), (const uint8_t *)"live", 4))',
                     "z_bytes_writer_empty(&{v})",
                     '(z_bytes_writer_empty(&{v}), z_bytes_writer_write_all(z_bytes_writer_loan_mut(&{v}), (const uint8_t *)"a", 1))'),
    "serializer": ('(ze_serializer_empty(&{v}), ze_serializer_serialize_str(ze_serializer_loan_mut(&{v}), "live"))',
                   "ze_serializer_empty(&{v})",
                   "(ze_serializer_empty(&{v}), ze_serializer_serialize_uint8(ze_serializer_loan_mut(&{v}), 97))"),
    # A mutex has no length: what stands beside a free one is one its thread holds.
    "mutex": ("z_mutex_init(&{v})", "(z_mutex_init(&{v}), z_mutex_lock(z_mutex_loan_mut(&{v})))", None),
    "condvar": ("z_condvar_init(&{v})", None, None),
    "task": ("z_task_init(&{v}, NULL, {p}_works, &{p}_counts[{at}])", None, None),
    # zenoh-pico's null config is the config of no property, so its empty one is that state.
    "config": ('(void)(z_config_default(&{v}), zp_config_insert(z_config_loan_mut(&{v}), Z_CONFIG_LISTEN_KEY, "live"))',
               "z_internal_config_null(&{v})", "z_config_default(&{v})"),
}
#: What is read of a loaned value, by its stem: each a field and the C that prints it from the
#: loan {l} under the record key {k}.
_READERS = {
    # A mutex is read by locking it, which answers whether a thread holds it, and letting go again.
    "mutex": ('{p}_int({k}, "{f}.try-lock", {p}_tried((z_loaned_mutex_t *){l}));',),
    "condvar": ('{p}_int({k}, "{f}.signal", z_condvar_signal((z_loaned_condvar_t *){l}));',),
    "string": ('{p}_size({k}, "{f}.len", z_string_len({l}));',
               '{p}_hex({k}, "{f}.data", z_string_data({l}), z_string_len({l}));'),
    "slice": ('{p}_size({k}, "{f}.len", z_slice_len({l}));',
              '{p}_hex({k}, "{f}.data", z_slice_data({l}), z_slice_len({l}));'),
    "bytes": ('{p}_size({k}, "{f}.len", z_bytes_len({l}));', '{p}_payload({k}, "{f}.data", {l});'),
    "string_array": ('{p}_strings({k}, "{f}", {l});',),
    "bytes_writer": ('{p}_written({k}, "{f}.data", {l});',),
    "serializer": ('{p}_serialized({k}, "{f}.data", {l});',),
    "encoding": ('{p}_encoding({k}, "{f}.text", {l});',),
    "cancellation_token": ('{p}_int({k}, "{f}.cancelled", z_cancellation_token_is_cancelled({l}));',),
    "reply_err": ('{p}_payload({k}, "{f}.payload", z_reply_err_payload({l}));',),
    "sample": ('{p}_payload({k}, "{f}.payload", z_sample_payload({l}));',),
    "transport": ('{p}_int({k}, "{f}.whatami", z_transport_whatami({l}));',
                  '{p}_int({k}, "{f}.multicast", z_transport_is_multicast({l}));'),
    "link": ('{p}_int({k}, "{f}.streamed", z_link_is_streamed({l}));',
             '{p}_int({k}, "{f}.reliable", z_link_is_reliable({l}));'),
    "transport_event": ('{p}_int({k}, "{f}.kind", z_transport_event_kind({l}));',),
    "link_event": ('{p}_int({k}, "{f}.kind", z_link_event_kind({l}));',),
    # A closure is read by a call: what its context counts says which function it held.
    **{stem: (f"{'ze' if stem == 'closure_miss' else 'z'}_{stem}_call({{l}}, NULL);",) for stem in _CLOSURES},
    "config": ('{p}_config({k}, "{f}", {l});',),
    "keyexpr": ('{p}_key({k}, "{f}.key", {l});',),
    "session": ('{p}_int({k}, "{f}.closed", z_session_is_closed({l}));',),
    "publisher": ('{p}_key({k}, "{f}.key", z_publisher_keyexpr({l}));',),
    "querier": ('{p}_key({k}, "{f}.key", z_querier_keyexpr({l}));',),
    "subscriber": ('{p}_key({k}, "{f}.key", z_subscriber_keyexpr({l}));',),
    "queryable": ('{p}_key({k}, "{f}.key", z_queryable_keyexpr({l}));',),
    "advanced_publisher": ('{p}_key({k}, "{f}.key", ze_advanced_publisher_keyexpr({l}));',),
    "advanced_subscriber": ('{p}_key({k}, "{f}.key", ze_advanced_subscriber_keyexpr({l}));',),
}
#: What is read of a plain value an out parameter receives, by its type.
_VALUE_READERS = {
    "z_entity_global_id_t": ('{p}_size({k}, "{f}.eid", (size_t)z_entity_global_id_eid({v}));',
                             '{{ z_id_t {p}_z = z_entity_global_id_zid({v}); {p}_hex({k}, "{f}.zid", &{p}_z, sizeof {p}_z); }}'),
    "z_id_t": ('{p}_hex({k}, "{f}.id", ({v})->id, sizeof ({v})->id);',),
    # A cursor is read by what is left of it. The deserializer's own functions tell no more than
    # whether anything is.
    "z_bytes_reader_t": ('{p}_int({k}, "{f}.tell", (long long)z_bytes_reader_tell({v}));',
                         '{p}_size({k}, "{f}.remaining", z_bytes_reader_remaining({v}));'),
    "z_bytes_slice_iterator_t": ('{p}_slices({k}, "{f}", {v});',),
    "ze_deserializer_t": ('{p}_int({k}, "{f}.done", ze_deserializer_is_done({v}));',
                          '{p}_size({k}, "{f}.remaining", z_bytes_reader_remaining(&({v})->_reader));'),
    "z_matching_status_t": ('{p}_int({k}, "{f}.matching", ({v})->matching);',),
    "z_query_consolidation_t": ('{p}_int({k}, "{f}.mode", ({v})->mode);',),
    "z_source_info_t": ('{p}_size({k}, "{f}.sn", z_source_info_sn({v}));',
                        '{{ z_entity_global_id_t {p}_g = z_source_info_id({v}); z_id_t {p}_z = z_entity_global_id_zid(&{p}_g); '
                        '{p}_size({k}, "{f}.eid", z_entity_global_id_eid(&{p}_g)); {p}_hex({k}, "{f}.zid", &{p}_z, sizeof {p}_z); }}'),
    "z_timestamp_t": ('{p}_size({k}, "{f}.time", (size_t)z_timestamp_ntp64_time({v}));',
                      '{{ z_id_t {p}_z = z_timestamp_id({v}); {p}_hex({k}, "{f}.zid", &{p}_z, sizeof {p}_z); }}'),
}
#: The functions that answer the id of an entity the cell declared. Its number is the library's to
#: give: where a config states the session's id, as the cells' does, wz counts a session's entities from
#: a place its opening draws (`wz_session_core::wire_id::RequestNames::entities_from`), so that a peer
#: tells them from those of the session before it, and zenoh-pico from one. What a program leans on is
#: that the entity has a number and which session it is of, and those are what is read.
_IDENTIFIED = re.compile(r"z_(?:publisher|querier|queryable|subscriber)_id|ze_advanced_(?:publisher|subscriber)_id")
_ENTITY_ID_READERS = ('{p}_int({k}, "{f}.numbered", z_entity_global_id_eid({v}) != 0);',
                      _VALUE_READERS["z_entity_global_id_t"][1])
#: A text or a buffer of each class, and its length; NULL is given the typical length, so the
#: cell asks what a NULL where the buffer was does.
_TEXT = {"null": ("NULL", 14), "empty": ('""', 0), "one-byte": ('"a"', 1), "typical": ('"demo/example/a"', 14),
         "invalid-utf8": ('"\\xff\\xfe"', 2), "over-limit": (f"{_P}_over_limit", OVER_LIMIT)}
_BYTES = {"null": ("NULL", 10), "one-byte": ('(const uint8_t *)"\\x01"', 1), "typical": ('(const uint8_t *)"live-bytes"', 10)}
_UNSIGNED_MAX = {"size_t": "SIZE_MAX", "unsigned long": "ULONG_MAX", "uint64_t": "UINT64_MAX", "uint32_t": "UINT32_MAX",
                 "uint16_t": "UINT16_MAX", "uint8_t": "UINT8_MAX"}
_SIGNED = {"int": ("INT_MIN", "INT_MAX"), "int64_t": ("INT64_MIN", "INT64_MAX"), "int32_t": ("INT32_MIN", "INT32_MAX"),
           "int16_t": ("INT16_MIN", "INT16_MAX"), "int8_t": ("INT8_MIN", "INT8_MAX")}
_FLOATING = {"zero": "0.0", "negative-zero": "-0.0", "one": "1.0", "infinity": "__builtin_inf()", "nan": '__builtin_nan("")'}
#: How a cursor of each type is made over a payload of two pieces, and what takes the first of them.
_CURSORS = {
    "z_bytes_reader_t": ("z_bytes_get_reader({b})", "{{ uint8_t {v}_d[4]; z_bytes_reader_read(&{v}, {v}_d, sizeof {v}_d); }}"),
    "z_bytes_slice_iterator_t": ("z_bytes_get_slice_iterator({b})", "{{ z_view_slice_t {v}_d; z_bytes_slice_iterator_next(&{v}, &{v}_d); }}"),
    "ze_deserializer_t": ("ze_deserializer_from_bytes({b})",
                          "{{ z_owned_string_t {v}_d; if (ze_deserializer_deserialize_string(&{v}, &{v}_d) == 0) z_string_drop(z_string_move(&{v}_d)); }}"),
}
_STEM = re.compile(r"(?:const )?ze?_(owned|loaned|moved|view)_([a-z0-9_]+)_t [*]")
_PLAIN = re.compile(r"(?:const )?([A-Za-z_0-9]+) [*]")


@dataclass
class Made:
    """One argument of a cell: the C that makes it, the expression passed, the object behind it a
    returned pointer is placed against, what is read of it after the call, for a buffer its length,
    and what lets go of it once all is read, for a value that is a session's or holds a closure."""

    decls: list[str]
    arg: str
    base: str | None = None
    after: list[str] | None = None
    length: int | None = None
    ends: list[str] | None = None


def _readers(stem: str, loan: str, field: str, key: str) -> list[str]:
    return [r.format(p=_P, k=key, f=field, l=loan) for r in _READERS.get(stem, ())]


def make(fn: str, at: int, spelling: str, family: str, cls: str, key: str, buffers: dict[int, int],
         enums: dict[str, list[tuple[str, str]]]) -> Made | str:
    """The argument of parameter 'at' of 'fn' in the class 'cls', or why it cannot be made. 'enums' is
    the members of an enum's type of each options struct (`enum_members`)."""
    v, f = f"a{at}", f"a{at}"
    ns = "ze" if re.match(r"(?:const )?ze_", spelling) else "z"
    stem_m = _STEM.fullmatch(spelling)
    stem = stem_m.group(2) if stem_m else ""
    if family == "text":
        text, length = _TEXT[cls]
        if spelling == "char *" and cls != "null":
            # A text the call may write lies in memory the cell may write, and is read after it.
            decls, held = ([], text) if cls == "over-limit" else ([f"char {v}[] = {text};"], v)
            size = next((f"a{n}" for (name, n), of in LENGTH_AT.items() if (name, of) == (fn, at)), f"strlen({held})")
            return Made(decls, held, after=[f"if ({_P}_ok) {_P}_hex({key}, \"{f}.text\", {held}, {size});"], length=length)
        return Made([], text, length=length)
    if family == "bytes-read":
        data, length = _BYTES[cls]
        return Made([], data, length=length)
    if family == "bytes-target":
        if cls == "null":
            return Made([], "NULL", length=10)
        return Made([f'uint8_t {v}[16] = "live-bytes";'], v, after=[f'{_P}_hex({key}, "{f}.bytes", {v}, sizeof {v});'],
                    length=10)
    if queued := _QUEUED.fullmatch(fn):
        kind = queued["kind"]
        if cls == "null":
            return Made([], "NULL")
        if at == 1 and queued["does"] == "push":
            return Made([], f"&{_P}_elements[0]")
        if at == 1:
            return Made([f"void *{v} = NULL;"], f"&{v}", after=[f'{_P}_element({key}, "{f}", {v});'])
        if at == 2:
            return Made([f"_z_{kind}_mt_t {v};", f"_z_{kind}_mt_init(&{v}, 2);", f"_z_{kind}_mt_push(&{_P}_elements[1], &{v}, {_P}_frees);"],
                        f"&{v}", after=[f'{_P}_drained({key}, "{f}", _z_{kind}_mt_try_pull, &{v});'])
    if _COUNTING.fullmatch(fn) and cls != "null":
        makes, by_place = fn == "_z_rc_init", spelling == "void * *"
        # What a count's last reference leaves is the null its place is given.
        after = ([f'{_P}_int({key}, "{f}.left", {v} != NULL);'] if fn == "_z_rc_decrease_strong"
                 else [f'if ({_P}_ok) {_P}_size({key}, "{f}.strong", _z_rc_strong_count({v}));'])
        return Made([f"void *{v} = NULL;", *([] if makes else [f"_z_rc_init(&{v});"])], f"&{v}" if by_place else v, after=after)
    if family == "context" and not _COUNTING.fullmatch(fn):
        # A callback handed no context counts in the first counter, no parameter's own.
        slot = 0 if cls == "null" else at
        return Made([], "NULL" if cls == "null" else f"&{_P}_counts[{at}]", ends=[f'{_P}_counted({key}, "{f}", {slot});'])
    if cls == "null":
        return Made([], "NULL")
    if family == "callback":
        named = re.fullmatch(r"ze?_(closure_[a-z_]+)_callback_t", spelling)
        if named and named.group(1) in _CLOSURES:
            return Made([], f"{_P}_on_{named.group(1)}")
        counting = {"z_closure_drop_callback_t": f"{_P}_dropped", "void (*)(void *, void *)": f"{_P}_deleted",
                    "void * (*)(void *)": f"{_P}_works"}.get(spelling)
        if element := {"z_element_free_f": "frees", "z_element_move_f": "moves"}.get(spelling):
            return Made([], f"{_P}_{element}", after=[f'{_P}_int({key}, "{f}.{element}", {_P}_{element}_n);'])
        return Made([], counting) if counting else f"a callback of the type {spelling} is not made yet"
    if family == "enum":
        names = [name for name, _ in enums.get(spelling, ())]
        if not names:
            return f"no header read declares the enumerators of {spelling}"
        if cls == "each-enumerator":
            return Made([], names[0])
        past = {"below-least": f"{v}_least - 1", "above-greatest": f"{v}_greatest + 1"}[cls]
        return Made([f"const long long {v}_of[] = {{{', '.join(names)}}};", f"long long {v}_least = {v}_of[0], {v}_greatest = {v}_of[0];",
                     f"for (size_t {v}_i = 0; {v}_i < sizeof {v}_of / sizeof *{v}_of; {v}_i++) {{",
                     f"    if ({v}_of[{v}_i] < {v}_least) {v}_least = {v}_of[{v}_i];",
                     f"    if ({v}_of[{v}_i] > {v}_greatest) {v}_greatest = {v}_of[{v}_i];", "}",
                     f"(void){v}_least, (void){v}_greatest;"], f"({spelling})({past})")
    if family in ("unsigned", "signed"):
        ctype = spelling
        if (fn, at) in LENGTH_OF:
            own = buffers.get(LENGTH_OF[(fn, at)], 0)
            if (fn, at) in KEPT_LENGTH and cls in ("max", "max-minus-one"):
                return Made([], f"({ctype})({_UNSIGNED_MAX[ctype]}{' - 1' if cls == 'max-minus-one' else ''})")
            value = {"zero": 0, "one": 1, "typical": own}.get(cls)
            if value is None or value > own:
                return PAST_BUFFER
            return Made([], f"({ctype}){value}")
        if family == "unsigned":
            top = _UNSIGNED_MAX[ctype]
            typical = "Z_CONFIG_LISTEN_KEY" if (fn, at) in CONFIG_KEY else "42"
            value = {"zero": "0", "one": "1", "typical": typical, "max-minus-one": f"{top} - 1", "max": top}[cls]
        else:
            low, top = _SIGNED[ctype]
            value = {"min": low, "minus-one": "-1", "zero": "0", "one": "1", "max": top}[cls]
        if (fn, at) in CAPACITY:
            return Made([f"{ctype} {v} = {value};"], v)
        return Made([], f"({ctype})({value})")
    if family == "boolean":
        return Made([], cls)
    if family == "floating":
        return Made([], f"({spelling})({_FLOATING[cls]})")
    if family == "cursor":
        ctype = spelling.removeprefix("const ").removesuffix(" *")
        begin, first = _CURSORS[ctype]
        decls = [f"z_owned_bytes_t o{at};", f"{_P}_pieces(&o{at});",
                 f"{ctype} {v} = {begin.format(b=f'z_bytes_loan(&o{at})')};"]
        if cls != "fresh":
            decls += [first.format(v=v)] * {"partly-read": 1, "exhausted": 2}[cls]
        return Made(decls, f"&{v}", f"&{v}", [r.format(p=_P, k=key, f=f, v=f"&{v}") for r in _VALUE_READERS[ctype]],
                    ends=[f"z_bytes_drop(z_bytes_move(&o{at}));"])
    if family == "view-read":
        view = f"z_view_{stem}_t"
        full = {"keyexpr": 'z_view_keyexpr_from_str(&{v}, "demo/example/a")', "string": 'z_view_string_from_str(&{v}, "live")',
                "slice": 'z_view_slice_from_buf(&{v}, (const uint8_t *)"live", 4)'}.get(stem)
        if full is None:
            return f"no view of a {stem} is made yet"
        return Made([f"{view} {v};", f"z_view_{stem}_empty(&{v});" if cls == "empty" else full.format(v=v) + ";"], f"&{v}", f"&{v}")
    if family in ("owned-target", "owned-read", "moved", "loaned-read", "loaned-write"):
        owned = f"{ns}_owned_{stem}_t"
        o = v if family == "owned-target" else f"o{at}"
        decls = [f"{owned} {o};", f"{ns}_internal_{stem}_null(&{o});"]
        made = {"live": 0, "typical": 0, "live-empty": 1, "boundary": 2}
        states = [state and state.format(v=o, p=_P, at=at) for state in _LIVE.get(stem, ())]
        if (fn, at) in DIALS:
            states[0] = f"{_P}_dials(&{o})"
        if (fn, at) in HELD:
            states = [states[1], UNHELD, None]
        elif fn == "z_mutex_lock":
            states[1] = RELOCKED
        if (fn, at) in SERIALIZED:
            states[0] = SERIALIZED[(fn, at)].format(v=o)
        # Every value is let go of once all is read, so the records hold the drops its end brings. A
        # closure a cell made is let go of by the call that was moved it or by nobody, which its count tells.
        ends = [f"{ns}_{stem}_drop({ns}_{stem}_move(&{o}));"]
        if stem in _CLOSURES:
            counted = f'{_P}_counted({key}, "{f}", {at});'
            ends = [f"if ({_P}_ok) {ends[0]}", counted] if family == "owned-target" else [counted]
        elif family == "owned-target":
            # A target a refused call left unwritten holds what the class put there.
            ends = [f"if ({_P}_ok) {ends[0]}"]
        holds = f"{ns}_internal_{stem}_check(&{o})"
        if stem in _SYSTEM_STEMS:
            # The null function of these writes nothing in zenoh-pico, so the value is one at rest first,
            # and nothing lets go of one twice: a cell's process ends with what it holds.
            decls.insert(1, f"memset(&{o}, 0, sizeof {o});")
            ends = []
            holds = f"{_P}_is(&{o}, sizeof {o}, {_P}_null_{stem})"
            if (fn, at) in HELD and cls == "loan-of-gravestone":
                return UNHELD
        if cls == "junk":
            decls = [f"{owned} {o};", f"memset(&{o}, {JUNK}, sizeof {o});"]
        elif cls in made:
            if not states:
                return f"no {cls} {stem} is made yet"
            if states[made[cls]] is None:
                return f"there is no {cls} {stem}"
            if states[made[cls]] in (UNHELD, RELOCKED):
                return states[made[cls]]
            decls.append(states[made[cls]] + ";")
        elif cls in ("moved-from", "dropped"):
            if states:
                decls.append(states[0] + ";")
            if cls == "moved-from":
                decls += [f"{owned} {o}_to;", f"{ns}_{stem}_take(&{o}_to, {ns}_{stem}_move(&{o}));"]
            else:
                decls.append(f"{ns}_{stem}_drop({ns}_{stem}_move(&{o}));")
        elif cls not in ("gravestone", "loan-of-gravestone"):
            return f"the class {cls} of {family} is not made yet"
        if family == "owned-target":
            read = _readers(stem, f"{ns}_{stem}_loan(&{o})", f, key) if fn not in _KEY_UNREAD else []
            if (fn, at) in PORTED:
                read = [f'{_P}_unported({key}, "{f}.data", {ns}_{stem}_loan(&{o}));']
            if stem == "task":
                # A task is read by waiting for it: what its function counted stands only then.
                read = [f'{_P}_int({key}, "{f}.joined", z_task_join(z_task_move(&{o})));']
            made_one = f"{_P}_ok" if stem in ("mutex", "condvar") else f"{holds} && {_P}_ok"
            after = [f'{_P}_int({key}, "{f}.check", {holds});', f"if ({made_one}) {{", *("    " + r for r in read), "}"]
            if fn == f"z_internal_{stem}_null" and stem in _SYSTEM_STEMS:
                after = after[:1]
            return Made(decls, f"&{o}", f"&{o}", after, ends=ends)
        if family == "owned-read":
            return Made(decls, f"&{o}", f"&{o}", ends=ends)
        if family == "moved":
            after = [f'{_P}_int({key}, "{f}.left", {holds});']
            if fn == "z_task_join" and cls == "live":
                after.append(f'{_P}_int({key}, "{f}.ran", {_P}_counts[{at}].called);')
            return Made(decls, f"{ns}_{stem}_move(&{o})", f"&{o}", after, ends=ends)
        if family == "loaned-read":
            return Made(decls, f"{ns}_{stem}_loan(&{o})", f"&{o}", ends=ends)
        # What a call leaves of a value it may write.
        read = _readers(stem, f"{ns}_{stem}_loan(&{o})", f, key)
        if stem in _SYSTEM_STEMS:
            return Made(decls, f"{ns}_{stem}_loan_mut(&{o})", f"&{o}", read, ends=ends)
        if stem in ("session", "cancellation_token", *_ENTITIES):  # The readers of a handle read through one that holds none.
            if at == 1 and (runs := _STARTS.get(fn)):
                read.append(f'{_P}_int({key}, "{f}.running", {runs}({ns}_{stem}_loan(&{o})));')
            read = [f"if ({ns}_internal_{stem}_check(&{o})) {{", *("    " + r for r in read), "}"]
        return Made(decls, f"{ns}_{stem}_loan_mut(&{o})", f"&{o}",
                    [f'{_P}_int({key}, "{f}.source-check", {ns}_internal_{stem}_check(&{o}));', *read], ends=ends)
    if family == "options":
        ctype = spelling.removeprefix("const ").removesuffix(" *")
        default = _DEFAULTS.get(ctype, f"{ctype.removesuffix('_t')}_default(&{{v}});").format(v=v)
        fill = {"zeroed": f"memset(&{v}, 0, sizeof {v});", "defaulted": default,
                "member-out-of-range": f"memset(&{v}, 0xff, sizeof {v});"}[cls]
        # A target is a struct of ones. Of what a call reads, the members of an enum alone have a
        # range: a pointer of ones is one no library can tell from a live one.
        if cls == "member-out-of-range" and not fn.endswith("_options_default"):
            past = enums.get(ctype, ())
            if not past:
                return f"no member of a {ctype} has a range"
            fill = "\n".join([default, *(f"#if {asked}\n{v}.{m} = {PAST_ENUM};\n#endif" for m, asked in past),
                              "#if !(" + " || ".join(f"({asked})" for _, asked in past) + ")",
                              f'{_P}_say({key}, "unmade", "no member of a {ctype} of this build has a range");',
                              "return;", "#endif"])
        # The members and not the padding: a store of each member and a copy of a whole struct leave
        # the padding differently, and no program reads it.
        after = [f"__builtin_clear_padding(&{v});", f'{_P}_bytes({key}, "{f}", &{v}, sizeof {v});']
        return Made([f"{ctype} {v};", fill], f"&{v}", f"&{v}", None if spelling.startswith("const ") else after)
    if family == "view-target":
        if cls != "junk":
            return f"the class {cls} of {family} is not made yet"
        view = f"z_view_{stem}_t"
        decls = [f"{view} {v};", f"memset(&{v}, {JUNK}, sizeof {v});", f"{view} {v}_was;",
                 f"memcpy(&{v}_was, &{v}, sizeof {v});"]
        after = [f'{_P}_int({key}, "{f}.untouched", memcmp(&{v}, &{v}_was, sizeof {v}) == 0);',
                 # Whatever the call answers: one that returns nothing says by the view alone it refused.
                 f'{_P}_int({key}, "{f}.empty", z_view_{stem}_is_empty(&{v}));',
                 f"if ({_P}_ok) {{", *("    " + r for r in _readers(stem, f"z_view_{stem}_loan(&{v})", f, key)), "}"]
        return Made(decls, f"&{v}", f"&{v}", after)
    plain = _PLAIN.fullmatch(spelling)
    if family in ("out-value", "value-read") and plain:
        ctype = plain.group(1)
        decls = [f"{ctype} {v};"]
        if ctype == "z_task_attr_t":
            # The attributes a thread is started with, which the call reads: those of the system.
            return Made([*decls, f"pthread_attr_init(&{v});"], f"&{v}", f"&{v}")
        if family == "out-value":
            told = f"{v} = {buffers.get(LENGTH_AT[(fn, at)], 0)};" if (fn, at) in LENGTH_AT else f"memset(&{v}, {JUNK}, sizeof {v});"
            decls += [told, f"{ctype} {v}_was;", f"memcpy(&{v}_was, &{v}, sizeof {v});"]
            readers = [r.format(p=_P, k=key, f=f, v=f"&{v}") for r in _VALUE_READERS.get(ctype, ())]
            if (fn, at) in CLOCKED:
                readers[0] = f'{_P}_int({key}, "{f}.timed", z_timestamp_ntp64_time(&{v}) != 0);'
            after = [f'{_P}_int({key}, "{f}.untouched", memcmp(&{v}, &{v}_was, sizeof {v}) == 0);',
                     f"if ({_P}_ok) {{", *("    " + r for r in readers or (f'{_P}_hex({key}, "{f}.value", &{v}, sizeof {v});',)), "}"]
            return Made(decls, f"&{v}", f"&{v}", after)
        fill = {"zero": f"memset(&{v}, 0, sizeof {v});", "all-ones": f"memset(&{v}, 0xff, sizeof {v});",
                "typical": f"for (size_t {v}_i = 0; {v}_i < sizeof {v}; {v}_i++) ((uint8_t *)&{v})[{v}_i] = (uint8_t)({v}_i + 1);"}
        if (fn, at) in DEADLINE:
            fill["typical"] = f"{v} = z_clock_now(), {v}.tv_sec += 3600;"
        decls.append(fill[cls])
        return Made(decls, f"&{v}", f"&{v}")
    if family == "internal-state":
        if stem_of := re.fullmatch(r"_z_(fifo|ring)_mt_t [*]", spelling):
            kind = stem_of.group(1)
            begun = [f"_z_{kind}_mt_t {v};", f"_z_{kind}_mt_init(&{v}, 2);", f"_z_{kind}_mt_push(&{_P}_elements[1], &{v}, {_P}_frees);"]
            drained = f'{_P}_drained({key}, "{f}", _z_{kind}_mt_try_pull, &{v});'
            if fn == f"_z_{kind}_mt_init":
                # A queue of a capacity holds that many: one of none holds nothing, and a fifo's push waits.
                room = "a2 != 0" if kind == "fifo" else "1"
                filled = [f"if ({room}) _z_{kind}_mt_push(&{_P}_elements[{n}], &{v}, {_P}_frees);" for n in ((2,) if kind == "fifo" else (2, 3))]
                return Made(begun, f"&{v}", f"&{v}", [f"if ({_P}_ok) {{", *("    " + line for line in (*filled, drained, f'{_P}_int({key}, "{f}.frees", {_P}_frees_n);')), "}"])
            return Made(begun, f"&{v}", f"&{v}", None if fn == f"_z_{kind}_mt_clear" else [drained])
        if spelling == "_z_cancellation_token_t *":
            return Made([f"z_owned_cancellation_token_t {v};", f"z_cancellation_token_new(&{v});"], f"{v}._rc._val")
        return "zenoh-pico's own library alone makes one, and no function hands it to a program"
    return f"the family {family} is not made yet"


def _aliased(at: int, params: list[str], made: dict[int, Made]) -> Made | str:
    """Parameter 'at' of the class aliased (design, 3.1): the mutable loan of the object another
    parameter of the same type holds, so the call reads and writes one object through both."""
    stem_m = _STEM.fullmatch(params[at - 1])
    stem = stem_m.group(2) if stem_m else ""
    for other, got in sorted(made.items()):
        other_m = _STEM.fullmatch(params[other - 1])
        if other != at and got.base and other_m and other_m.group(2) == stem:
            # No base of its own: a returned pointer is placed against the object it aliases.
            ns = "ze" if params[at - 1].startswith("ze_") else "z"
            return Made([], f"{ns}_{stem}_loan_mut({got.base})")
    return f"no other parameter holds a {stem or 'value'} to alias"


def _family(spelling: str, families: dict[str, tuple[re.Pattern[str], tuple[str, ...]]]) -> str:
    return next(name for name, (pattern, _) in families.items() if pattern.fullmatch(spelling))


def _return_type(fn: str, proto: str) -> str:
    return proto[:proto.index(f"{fn}(")].strip()


#: The functions zenoh-pico's platform answers, whose answer is the machine's (design, 4.4): of
#: each, what its cells record is a property a program leans on, told by the program's own reading of
#: the same clock or by the bytes of its own buffer, and never the machine's number.
_MACHINES = re.compile(r"z_(?P<now>clock|time)_now|z_(?P<elapsed>clock|time)_elapsed_(?P<e_unit>us|ms|s)"
                       r"|zp_clock_elapsed_(?P<s_unit>us|ms|s)_since|z_clock_advance_(?P<a_unit>us|ms|s)"
                       r"|z_sleep_(?P<z_unit>us|ms|s)|z_random_(?P<bits>u8|u16|u32|u64)"
                       r"|z_random_fill|z_malloc|z_realloc|z_free|z_time_now_as_str")
#: A unit of time by the suffix that names it, in nanoseconds.
_UNITS = {"us": 1_000, "ms": 1_000_000, "s": 1_000_000_000}
#: The clocks a program is handed a reading of, by the word that names their functions: the type of a
#: reading, the system's clock it is a reading of, the member below a second and its nanoseconds.
_CLOCKS = {"clock": ("z_clock_t", "CLOCK_MONOTONIC", "tv_nsec", 1), "time": ("z_time_t", "CLOCK_REALTIME", "tv_usec", 1_000)}
#: What a length or a duration of each class is, where one of these is asked it.
_AMOUNTS = {"zero": "0", "one": "1", "typical": "42", "max-minus-one": "ULONG_MAX - 1", "max": "ULONG_MAX"}
PAST_RUN = "a sleep of this length ends in no run"


def _machine_body(fn: str, asked: re.Match[str], varied: int, cls: str, key: str) -> list[str]:
    """The C statements of the cell 'cls' of parameter 'varied' of 'fn', a function of `_MACHINES`
    ('asked'), which print its record under 'key'."""
    void = f'{_P}_say({key}, "ret", "void");'
    amount = _AMOUNTS.get(cls, _AMOUNTS["typical"])
    if clock := asked["now"]:
        ctype, of, part, nanos = _CLOCKS[clock]
        return [f"unsigned long long before = {_P}_nanos({of}) / {nanos} * {nanos};", f"{ctype} at = {fn}();",
                f"unsigned long long after = {_P}_nanos({of});",
                f"unsigned long long said = (unsigned long long)at.tv_sec * 1000000000ULL + (unsigned long long)at.{part} * {nanos};",
                f'{_P}_say({key}, "ret", before <= said && said <= after ? "now" : "another time");']
    if clock := asked["elapsed"]:
        if cls == "null":
            return [f'{_P}_size({key}, "ret", {fn}(NULL));']
        # A reading at a whole second: the parts of the two readings borrow nothing of each other, which
        # is a scene of its own (`scene-nanosecond-borrow`).
        ctype, of, part, nanos = _CLOCKS[clock]
        unit = _UNITS[asked["e_unit"]]
        return [f"unsigned long long before = {_P}_nanos({of}) / {nanos} * {nanos};", f"{ctype} at;", "memset(&at, 0, sizeof at);",
                "at.tv_sec = (time_t)(before / 1000000000ULL) - 2;",
                "unsigned long long since = (unsigned long long)at.tv_sec * 1000000000ULL;",
                f"unsigned long long ret = {fn}(&at);", f"unsigned long long after = {_P}_nanos({of});",
                f'if (ret >= (before - since) / {unit} && ret <= (after - since) / {unit}) {_P}_say({key}, "ret", "the time between");',
                f'else {_P}_size({key}, "ret", (size_t)ret);']
    if asked["s_unit"]:
        first, second = ("NULL" if varied == at and cls == "null" else f"&{name}" for at, name in ((1, "at"), (2, "epoch")))
        return ["z_clock_t at, epoch;", "memset(&at, 0, sizeof at);", "memset(&epoch, 0, sizeof epoch);",
                "at.tv_sec = 7, at.tv_nsec = 500000000;", "epoch.tv_sec = 5, epoch.tv_nsec = 250000000;",
                f'{_P}_size({key}, "ret", {fn}({first}, {second}));']
    if asked["a_unit"]:
        if cls == "null":
            return [f"{fn}(NULL, {amount});", void]
        return ["z_clock_t at;", "memset(&at, 0, sizeof at);", "at.tv_sec = 5, at.tv_nsec = 999000000;",
                f"{fn}(&at, {amount});", void, f'{_P}_int({key}, "a1.seconds", (long long)at.tv_sec);',
                f'{_P}_int({key}, "a1.nanoseconds", (long long)at.tv_nsec);']
    if unit := asked["z_unit"]:
        if cls.startswith("max"):
            return [f'{_P}_say({key}, "unmade", "{PAST_RUN}");']
        # Two seconds are as typical as 42 and let the cell end. A sleep counted on the wall clock in
        # parts of a second may end a millisecond early, so what is asked of that unit is less by two.
        amount = "2" if unit == "s" and cls == "typical" else amount
        early = 2_000_000 if unit == "ms" else 0
        return [f"unsigned long long before = {_P}_nanos(CLOCK_MONOTONIC);", f"z_result_t rc = {fn}({amount});",
                f"unsigned long long slept = {_P}_nanos(CLOCK_MONOTONIC) - before;", f'{_P}_int({key}, "rc", (long long)rc);',
                f'{_P}_int({key}, "slept", slept + {early} >= {amount} * {_UNITS[unit]}ULL);']
    if bits := asked["bits"]:
        return [f"uint{bits[1:]}_t first = {fn}();", "int varies = 0;", f"for (int n = 0; n < 64; n++) varies |= {fn}() != first;",
                f'{_P}_int({key}, "ret.varies", varies);']
    if fn == "z_time_now_as_str":
        return _now_as_str_body(fn, varied, cls, key, amount)
    if fn == "z_free":
        return [f"{fn}({'NULL' if cls == 'null' else 'z_malloc(8)'});", void]
    placed = f'{_P}_say({key}, "ret", p == NULL ? "null" : "non-null");'
    if fn == "z_random_fill":
        if cls.startswith("max"):
            return [f'{_P}_say({key}, "unmade", "{PAST_BUFFER}");']
        if cls == "null":
            return [f"{fn}(NULL, {amount});", void]
        # A byte is filled when one of many fills changed it: one fill may write what stood there.
        return ["unsigned char was[64], buf[64], changed[64] = {0};", f"memset(was, {JUNK}, sizeof was);",
                "for (int n = 0; n < 64; n++) {", "    memcpy(buf, was, sizeof buf);", f"    {fn}(buf, {amount});",
                "    for (size_t at = 0; at < sizeof buf; at++) changed[at] |= buf[at] != was[at];", "}", void,
                "size_t filled = 0, past = 0;", f"for (size_t at = 0; at < sizeof buf; at++) *(at < {amount} ? &filled : &past) += changed[at];",
                f'{_P}_size({key}, "a1.filled", filled);', f'{_P}_size({key}, "a1.past", past);']
    # The compiler is not told what is asked: it refuses a constant no object is as large as.
    write = [] if cls.startswith("max") else [f"if (p != NULL) memset(p, {JUNK}, asked);"]
    if fn == "z_malloc" or cls == "null":
        return [f"volatile size_t asked = {amount};", f"void *p = {fn}({'NULL, ' if fn != 'z_malloc' else ''}asked);", *write, placed, "z_free(p);"]
    # Of a block of eight bytes, those the new one has room for are the old one's, and a refusal
    # leaves the old block the program's.
    refused = [f'if (p == NULL) {_P}_int({key}, "a1.kept", memcmp(was, "of-eight", 8) == 0);', "if (p == NULL) z_free(was);"]
    return [f"volatile size_t asked = {amount};", "char *was = (char *)z_malloc(8);", 'memcpy(was, "of-eight", 8);',
            f"char *p = (char *){fn}(was, asked);", placed,
            f'if (p != NULL) {_P}_int({key}, "ret.kept", memcmp(p, "of-eight", asked < 8 ? asked : 8) == 0);',
            *(refused if cls.startswith("max") else ()), "z_free(p);"]


def _now_as_str_body(fn: str, varied: int, cls: str, key: str, amount: str) -> list[str]:
    """The C statements of a cell of the text of the time, whose buffer holds what its class says
    before the call. The two libraries write one time where the local one is UTC, which the cell is run
    in; `scene-away-from-utc` parts them elsewhere."""
    out = ['setenv("TZ", "UTC0", 1);', "tzset();", "char buf[64], was[64];", "memset(buf, 'a', sizeof buf);"]
    if varied == 1 and cls not in ("null", "over-limit"):
        out.append(f"strncpy(buf, {_TEXT[cls][0]}, sizeof buf);")
    out += ["memcpy(was, buf, sizeof buf);", "time_t before = time(NULL);",
            f"const char *p = {fn}({'NULL' if cls == 'null' else 'buf'}, {amount});",
            f'{_P}_say({key}, "ret", p == NULL ? "null" : p == buf ? "arg1" : "other");']
    if cls == "null":
        return out + ["(void)before, (void)was;"]
    if varied == 2 and cls in ("zero", "one"):
        # No time fits: what the room holds is no text, so all a program can ask is that it ends.
        return out + ["(void)before;", f'{_P}_int({key}, "a1.ended", {amount} == 0 || buf[0] == 0);',
                      f'{_P}_int({key}, "a1.past", memcmp(buf + {amount}, was + {amount}, sizeof buf - {amount}) != 0);']
    return out + ["int now = 0;", "for (time_t at = before; !now && at <= time(NULL); at++) {", "    char want[64];", "    struct tm of;",
                  '    strftime(want, sizeof want, "%Y-%m-%dT%H:%M:%SZ", gmtime_r(&at, &of));', "    now = strncmp(buf, want, sizeof buf) == 0;", "}",
                  f'if (now) {_P}_say({key}, "a1", "the time of the call");', f'else {_P}_hex({key}, "a1", buf, strnlen(buf, sizeof buf));']


def cell_body(fn: str, proto: str, cell: str, families: dict[str, tuple[re.Pattern[str], tuple[str, ...]]],
              enums: dict[str, list[tuple[str, str]]], stated: str | None = None) -> list[str]:
    """The C statements of one cell, which print its record under the key '<fn> <cell>'. A cell of each
    enumerator is a call for each, 'stated' the one of this call."""
    key = f'"{fn} {cell}"'
    params = parameters(fn, proto) or []
    at, _, cls = cell.partition(" ")
    varied = int(at)
    if asked := _MACHINES.fullmatch(fn):
        return _machine_body(fn, asked, varied, cls, key)
    if cls == "each-enumerator" and stated is None and (names := enums.get(params[varied - 1])):
        return [line for name, _ in names for line in
                ("{", f'    {_P}_say({key}, "of", "{name}");',
                 *("    " + inner for inner in cell_body(fn, proto, cell, families, enums, name)), "}")]
    # A length is made after the buffer it is the length of, and an aliased argument after the
    # one it aliases.
    aliased = varied if cls == "aliased" else None
    order = sorted(range(1, len(params) + 1), key=lambda i: ((fn, i) in LENGTH_OF or (fn, i) in LENGTH_AT or i == aliased, i))
    made: dict[int, Made] = {}
    buffers: dict[int, int] = {}
    used = []
    for i in order:
        spelling = params[i - 1]
        family = _family(spelling, families)
        if i == aliased:
            got = _aliased(i, params, made)
            if isinstance(got, str):
                return [f'{_P}_say({key}, "unmade", "{got}");']
        elif i == varied:
            got = Made([], stated) if stated else make(fn, i, spelling, family, cls, key, buffers, enums)
            if isinstance(got, str):
                return [f'{_P}_say({key}, "unmade", "{got}");']
        else:
            got = "no typical class is made"
            for typical in TYPICAL.get(family, ()):
                got = make(fn, i, spelling, family, typical, key, buffers, enums)
                if isinstance(got, Made):
                    used.append(f"{i}:{typical}")
                    break
            if isinstance(got, str):
                return [f'{_P}_say({key}, "unmade", "parameter {i}: {got}");']
        if got.length is not None:
            buffers[i] = got.length
        made[i] = got
    if (fn, varied) in KEPT_LENGTH and cls.startswith("max"):
        for one in made.values():
            one.after = [line for line in one.after or () if ".data" not in line]
    # A text is read by the length its other parameter points at, so of a call told none it is not.
    for (name, i), of in LENGTH_AT.items():
        if name == fn and made[i].base is None:
            made[of].after = None
    ret = _return_type(fn, proto)
    args = ", ".join(made[i].arg for i in range(1, len(params) + 1))
    out = [d for i in range(1, len(params) + 1) for d in made[i].decls]
    if used:
        out.append(f'{_P}_say({key}, "with", "{" ".join(used)}");')
    if (fn in WOKEN and made[1].base and made[2].base and (varied != 3 or cls == "typical")
            and (fn, varied, cls) != _ENDS_PAST_ITS_DEADLINE):
        out.append(f"{_P}_wakes({made[1].arg}, {made[2].arg});")
    bases = [(i, made[i].base) for i in range(1, len(params) + 1) if made[i].base]
    if ret == "void":
        # Said, so a call that returns and leaves nothing to read has a record.
        out += [f"{fn}({args});", f'{_P}_say({key}, "ret", "void");', f"int {_P}_ok = 1;"]
    elif ret == "z_result_t":
        out += [f"z_result_t {_P}_r = {fn}({args});", f'{_P}_int({key}, "rc", (long long){_P}_r);',
                f"int {_P}_ok = {_P}_r == 0;"]
    elif ret in _VALUE_READERS:
        readers = _ENTITY_ID_READERS if _IDENTIFIED.fullmatch(fn) else _VALUE_READERS[ret]
        out += [f"{ret} {_P}_r = {fn}({args});", f'{_P}_say({key}, "ret", "value");',
                *(r.format(p=_P, k=key, f="ret", v=f"&{_P}_r") for r in readers), f"int {_P}_ok = 1;"]
    elif ret in ("_Bool", "bool", *_SIGNED) or ("enum" in families and families["enum"][0].fullmatch(ret)):
        out += [f'{_P}_int({key}, "ret", (long long){fn}({args}));', f"int {_P}_ok = 1;"]
    elif ret in _UNSIGNED_MAX:
        out += [f'{_P}_size({key}, "ret", (size_t){fn}({args}));', f"int {_P}_ok = 1;"]
    elif fn in TEXT_RETURNS:
        out += [f"const char *{_P}_p = {fn}({args});", f'{_P}_say({key}, "ret", {_P}_p == NULL ? "null" : {_P}_p);',
                f"int {_P}_ok = 1;"]
    elif ret.endswith("*"):
        out.append(f"const void *{_P}_p = (const void *){fn}({args});")
        loaned = _STEM.fullmatch(ret)
        plain = _PLAIN.fullmatch(ret)
        if loaned and loaned.group(1) == "loaned" and cls == "junk":
            out.append(f'{_P}_say({key}, "ret", {_P}_p == NULL ? "null" : "non-null");')
        elif loaned and loaned.group(1) == "loaned":
            # A loan is read through its readers and placed as null or not: where it points is
            # the library's representation, which zenoh-pico's header documents no promise of.
            out += [f'{_P}_say({key}, "ret", {_P}_p == NULL ? "null" : "non-null");',
                    f"if ({_P}_p != NULL) {{",
                    *("    " + r for r in _readers(loaned.group(2), f"({ret}){_P}_p", "ret", key)),
                    "}"]
        elif plain and plain.group(1) in _VALUE_READERS:
            # What a value may lack is lent or is not; where it lies is the library's, as a loan's is.
            out += [f'{_P}_say({key}, "ret", {_P}_p == NULL ? "null" : "non-null");', f"if ({_P}_p != NULL) {{",
                    *("    " + r.format(p=_P, k=key, f="ret", v=f"(({ret}){_P}_p)") for r in _VALUE_READERS[plain.group(1)]),
                    "}"]
        else:
            where = " else ".join(
                f'if ({_P}_p == (const void *){b}) {_P}_say({key}, "ret", "arg{i}"); '
                f'else if ((const char *){_P}_p > (const char *){b} && (const char *){_P}_p < (const char *){b} + sizeof *{b}) '
                f'{_P}_say({key}, "ret", "inside-arg{i}");' for i, b in bases)
            out.append(f'if ({_P}_p == NULL) {_P}_say({key}, "ret", "null"); else {where + " else " if where else ""}'
                       f'{_P}_say({key}, "ret", "other");')
        out.append(f"int {_P}_ok = 1;")
    else:
        return [f'{_P}_say({key}, "unmade", "the return type {ret} is not read yet");']
    # A function that hands back a pointer into its argument makes no value of it, so what it was
    # given uninitialised is so still: no reader reads it and nothing lets go of it.
    unmade = cls == "junk" and ret.endswith("*")
    if not unmade:
        for i in range(1, len(params) + 1):
            out += made[i].after or []
    out.append(f"(void){_P}_ok;")
    ends = [end for i in range(1, len(params) + 1) for end in made[i].ends or ()
            if "_counted(" not in end and not (unmade and i == varied)]
    counted = [end for i in range(1, len(params) + 1) for end in made[i].ends or () if "_counted(" in end]
    # The closures are read twice: what the call itself made of each, and what is left once every
    # value of the cell and its session are gone.
    if ends or counted:
        out += [line.replace("_counted(", "_counted_now(") for line in counted if fn not in _KEEPS_ITS_CONTEXT]
        out += [*ends, f"{_P}_over();", *counted]
    return out


_PRELUDE = r'''// Written by scripts/lib/capi_pico_differential.py --program; compiled once and linked twice.
#include <arpa/inet.h>
#include <limits.h>
#include <netinet/in.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#include "zenoh-pico.h"

static char @_over_limit[@OVER + 1];

static void @_say(const char *k, const char *f, const char *v) { printf("%s\t%s=%s\n", k, f, v); }
static void @_int(const char *k, const char *f, long long v) { printf("%s\t%s=%lld\n", k, f, v); }
static void @_size(const char *k, const char *f, size_t v) { printf("%s\t%s=%zu\n", k, f, v); }
static void @_hex(const char *k, const char *f, const void *p, size_t n) {
    const unsigned char *b = (const unsigned char *)p;
    printf("%s\t%s=", k, f);
    if (b == NULL) {
        printf("null\n");
        return;
    }
    if (n > 64) {
        printf("%zu:", n);
        n = 64;
    }
    printf("[");
    for (size_t i = 0; i < n; i++) printf("%02x", b[i]);
    printf("]\n");
}
// The system's clock, which a cell of a clock of the library is held to.
static unsigned long long @_nanos(clockid_t of) {
    struct timespec at;
    clock_gettime(of, &at);
    return (unsigned long long)at.tv_sec * 1000000000ULL + (unsigned long long)at.tv_nsec;
}
static void @_bytes(const char *k, const char *f, const void *p, size_t n) {
    for (size_t at = 0; at < n; at += 64) {
        char part[64];
        snprintf(part, sizeof part, "%s+%zu", f, at);
        @_hex(k, part, (const unsigned char *)p + at, n - at < 64 ? n - at : 64);
    }
}
static void @_payload(const char *k, const char *f, const z_loaned_bytes_t *b) {
    z_owned_slice_t s;
    z_result_t rc = z_bytes_to_slice(b, &s);
    size_t n = rc == 0 ? z_slice_len(z_slice_loan(&s)) : 0;
    if (rc != 0) @_int(k, f, rc);
    else @_hex(k, f, n != 0 ? (const void *)z_slice_data(z_slice_loan(&s)) : "", n);
    if (rc == 0) z_slice_drop(z_slice_move(&s));
}
static void @_encoding(const char *k, const char *f, const z_loaned_encoding_t *e) {
    z_owned_string_t s;
    z_result_t rc = z_encoding_to_string(e, &s);
    if (rc != 0) @_int(k, f, rc);
    else @_hex(k, f, z_string_data(z_string_loan(&s)), z_string_len(z_string_loan(&s)));
    if (rc == 0) z_string_drop(z_string_move(&s));
}
static void @_strings(const char *k, const char *f, const z_loaned_string_array_t *a) {
    size_t n = z_string_array_len(a);
    char part[64];
    snprintf(part, sizeof part, "%s.len", f);
    @_size(k, part, n);
    for (size_t at = 0; at < n; at++) {
        const z_loaned_string_t *s = z_string_array_get(a, at);
        snprintf(part, sizeof part, "%s.%zu", f, at);
        @_hex(k, part, z_string_data(s), z_string_len(s));
    }
}
// An address without its port, which the system chose anew for each session.
static void @_unported(const char *k, const char *f, const z_loaned_string_t *s) {
    size_t n = z_string_len(s);
    const char *t = z_string_data(s);
    while (n != 0 && t[n - 1] >= '0' && t[n - 1] <= '9') n--;
    @_hex(k, f, t, n);
}
static void @_texts(z_owned_string_array_t *v, int n) {
    static const char *const texts[] = {"live", "more"};
    z_string_array_new(v);
    for (int at = 0; at < n; at++) {
        z_view_string_t s;
        z_view_string_from_str(&s, texts[at]);
        z_string_array_push_by_copy(z_string_array_loan_mut(v), z_view_string_loan(&s));
    }
}
// A payload of two pieces, each a length and its bytes, so a cursor that has read one stands between.
static void @_pieces(z_owned_bytes_t *v) {
    z_owned_bytes_writer_t w;
    z_owned_bytes_t b;
    z_bytes_writer_empty(&w);
    z_bytes_from_static_buf(&b, (const uint8_t *)"\x04live", 5);
    z_bytes_writer_append(z_bytes_writer_loan_mut(&w), z_bytes_move(&b));
    z_bytes_from_static_buf(&b, (const uint8_t *)"\x04more", 5);
    z_bytes_writer_append(z_bytes_writer_loan_mut(&w), z_bytes_move(&b));
    z_bytes_writer_finish(z_bytes_writer_move(&w), v);
}
static void @_slices(const char *k, const char *f, z_bytes_slice_iterator_t *i) {
    z_view_slice_t s;
    char part[64];
    size_t n = 0;
    for (; n < 8 && z_bytes_slice_iterator_next(i, &s); n++) {
        snprintf(part, sizeof part, "%s.%zu", f, n);
        @_hex(k, part, z_slice_data(z_view_slice_loan(&s)), z_slice_len(z_view_slice_loan(&s)));
    }
    snprintf(part, sizeof part, "%s.left", f);
    @_size(k, part, n);
}
// The length of a payload and its first bytes as a reader gives them: a copy of the whole would ask
// the library for a block of its own, and answer for that block's room and not for the payload.
static void @_read(const char *k, const char *f, const z_loaned_bytes_t *b) {
    uint8_t some[64];
    z_bytes_reader_t r = z_bytes_get_reader(b);
    z_bytes_reader_read(&r, some, sizeof some);
    @_hex(k, f, some, z_bytes_len(b));
}
// What a writer wrote is told by finishing it, so this read is the last of the writer's value.
static void @_written(const char *k, const char *f, const z_loaned_bytes_writer_t *l) {
    z_owned_bytes_writer_t w;
    z_owned_bytes_t b;
    z_result_t rc = z_bytes_writer_take_from_loaned(&w, (z_loaned_bytes_writer_t *)l);
    if (rc != 0) {
        @_int(k, f, rc);
        return;
    }
    z_bytes_writer_finish(z_bytes_writer_move(&w), &b);
    @_read(k, f, z_bytes_loan(&b));
    z_bytes_drop(z_bytes_move(&b));
}
static void @_serialized(const char *k, const char *f, const ze_loaned_serializer_t *l) {
    ze_owned_serializer_t w;
    z_owned_bytes_t b;
    z_result_t rc = ze_serializer_take_from_loaned(&w, (ze_loaned_serializer_t *)l);
    if (rc != 0) {
        @_int(k, f, rc);
        return;
    }
    ze_serializer_finish(ze_serializer_move(&w), &b);
    @_read(k, f, z_bytes_loan(&b));
    z_bytes_drop(z_bytes_move(&b));
}
static void @_config(const char *k, const char *f, const z_loaned_config_t *c) {
    for (unsigned key = 0; key <= UINT8_MAX; key++) {
        const char *v = zp_config_get(c, (uint8_t)key);
        if (v != NULL) printf("%s\t%s.%02x=%.64s\n", k, f, key, v);
    }
}
'''

#: The world of a cell that needs a session: the peer its sessions dial, a process the cell forks
#: that plays one script on both arms, and what the cell opens, declares and counts. The peer answers
#: the handshake (an InitAck of a peer whose id is a0a1a2a3, sequence numbers and request ids of 32
#: bits, batches of 1,024 bytes; an OpenAck of a lease of 600 s and the sequence number 0), sends what
#: the cell gives it to say (@_tells: a query, a sample, a reply) at each message that carries @ASK, a
#: put its session sends once what it declared stands or the get itself (a count of frames would not
#: tell that one: a key may be declared before it), and says nothing else. The cell gives it over a
#: socket of the two before each asking, so as many values come as a cell asks for. A reply names the
#: request it answers, read off that get.
#: It ends once the session's end of the link does.
_WORLD = r'''
static struct { int called, dropped, handed; } @_counts[16];
static z_id_t @_zid;
static int @_zid_told;
static struct { size_t rids[2], n; uint8_t said[192]; } @_tells;
static uint8_t @_rid[10];
static size_t @_rid_n;
static z_owned_session_t @_shared;
static int @_is_shared;
static int @_says, @_shared_says;

static int *@_count_of(void *c) { return c != NULL ? (int *)c : &@_counts[0].called; }
static void @_dropped(void *c) { @_count_of(c)[1]++; }
static void @_deleted(void *data, void *c) {
    @_count_of(c)[1]++;
    @_count_of(c)[2] = data != NULL;
}
// What a task of a cell runs.
static void *@_works(void *c) {
    @_count_of(c)[0]++;
    @_count_of(c)[2] = c != NULL;
    return c;
}
static void @_null_mutex(void *v) { z_internal_mutex_null((z_owned_mutex_t *)v); }
static void @_null_condvar(void *v) { z_internal_condvar_null((z_owned_condvar_t *)v); }
static void @_null_task(void *v) { z_internal_task_null((z_owned_task_t *)v); }
// Whether a value of the system is any but the one its null function leaves of one at rest.
static int @_is(const void *v, size_t n, void (*null)(void *)) {
    union { z_owned_mutex_t m; z_owned_condvar_t c; z_owned_task_t t; } none;
    memset(&none, 0, sizeof none);
    null(&none);
    return memcmp(v, &none, n) != 0;
}
static int @_tried(z_loaned_mutex_t *m) {
    z_result_t rc = z_mutex_try_lock(m);
    if (rc == 0) z_mutex_unlock(m);
    return rc;
}
static struct { z_loaned_condvar_t *cv; z_loaned_mutex_t *m; } @_woken;
static void *@_waker(void *none) {
    if (z_mutex_lock(@_woken.m) == 0) {
        z_condvar_signal(@_woken.cv);
        z_mutex_unlock(@_woken.m);
    }
    return none;
}
// A thread that ends the wait the cell is about to make: the cell holds the mutex until it waits, so
// the signal comes to a thread that waits.
static void @_wakes(z_loaned_condvar_t *cv, z_loaned_mutex_t *m) {
    pthread_t waker;
    @_woken.cv = cv;
    @_woken.m = m;
    if (pthread_create(&waker, NULL, @_waker, NULL) != 0) _exit(@NO_WORLD);
}
// The elements a cell's queue holds are places of this table, told by their number.
static char @_elements[4];
static int @_frees_n, @_moves_n;
static void @_frees(void **e) {
    @_frees_n++;
    *e = NULL;
}
static void @_moves(void *dst, void *src) {
    @_moves_n++;
    if (dst != NULL) *(void **)dst = src;
}
static void @_pulls(void *dst, void *src) { *(void **)dst = src; }
static void @_element(const char *k, const char *f, const void *e) {
    if (e == NULL) @_say(k, f, "none");
    else @_int(k, f, (const char *)e - @_elements);
}
// What a queue holds, told by taking all of it: each answer, and the element it came with.
static void @_drained(const char *k, const char *f, z_result_t (*pull)(void *, void *, z_element_move_f), void *q) {
    char part[64];
    z_result_t rc = 0;
    for (int at = 0; rc == 0 && at < 4; at++) {
        void *e = NULL;
        rc = pull(&e, q, @_pulls);
        snprintf(part, sizeof part, "%s.%d", f, at);
        if (rc == 0) @_element(k, part, e);
        else @_int(k, part, rc);
    }
}
static void @_counted_now(const char *k, const char *f, int at) {
    char field[32];
    snprintf(field, sizeof field, "%s.dropped", f);
    @_int(k, field, @_counts[at].dropped);
}
static void @_counted(const char *k, const char *f, int at) {
    char field[32];
    snprintf(field, sizeof field, "%s.called-at-end", f);
    @_int(k, field, @_counts[at].called);
    snprintf(field, sizeof field, "%s.dropped-at-end", f);
    @_int(k, field, @_counts[at].dropped);
    if (@_counts[at].called != 0) {
        snprintf(field, sizeof field, "%s.handed", f);
        @_int(k, field, @_counts[at].handed);
        if (@_zid_told) @_hex(k, "zid", &@_zid, sizeof @_zid);
    }
}
static void @_key(const char *k, const char *f, const z_loaned_keyexpr_t *key) {
    z_view_string_t s;
    if (key == NULL) {
        @_say(k, f, "null");
    } else if (z_keyexpr_as_view_string(key, &s) != 0) {
        @_say(k, f, "no text");
    } else {
        const z_loaned_string_t *l = z_view_string_loan(&s);
        @_hex(k, f, z_string_data(l), z_string_len(l));
    }
}
static const char *@_running;
static void @_no_world(const char *why, int rc) {
    printf("%s\tharness=%s %d\n", @_running, why, rc);
    _exit(@NO_WORLD);
}
static void @_send(int s, const uint8_t *b, uint8_t n) {
    uint8_t framed[2 + UINT8_MAX] = {n, 0};
    memcpy(framed + 2, b, n);
    if (write(s, framed, 2u + n) != 2 + n) _exit(0);
}
static void @_say_of(const void *b, size_t n) {
    if (@_tells.n + n > sizeof @_tells.said) @_no_world("no-room", (int)n);
    memcpy(@_tells.said + @_tells.n, b, n);
    @_tells.n += n;
}
static void @_text_of(const char *t) {
    uint8_t n = (uint8_t)strlen(t);
    @_say_of(&n, 1);
    @_say_of(t, n);
}
// The request id of a frame whose first message is a request, as the bytes it is written in: a
// library may number its requests as it likes, so one byte is not all an id takes.
static void @_rid_of(const uint8_t *b, size_t n) {
    size_t at = 1, len = 0;
    @_rid_n = 0;
    while (at < n && (b[at] & 0x80) != 0) at++;
    if (at + 2 >= n || (b[at + 1] & 0x1f) != 0x1c) return;
    for (at += 2; at + len < n && len < sizeof @_rid; len++) {
        @_rid[len] = b[at + len];
        if ((b[at + len] & 0x80) == 0) {
            @_rid_n = len + 1;
            return;
        }
    }
}
// Put the id in the place 'at' of what the peer says, which holds one byte for it.
static void @_say_rid(size_t at) {
    if (@_rid_n == 0 || @_tells.n + @_rid_n - 1 > sizeof @_tells.said) _exit(0);
    memmove(@_tells.said + at + @_rid_n, @_tells.said + at + 1, @_tells.n - at - 1);
    memcpy(@_tells.said + at, @_rid, @_rid_n);
    @_tells.n += @_rid_n - 1;
}
static uint8_t @_heard(int s, const char *key) {
    uint8_t part[2048];
    if (recv(s, part, 2, MSG_WAITALL) != 2) _exit(0);
    size_t n = (size_t)(part[0] | part[1] << 8);
    if (n == 0 || n > sizeof part || recv(s, part, n, MSG_WAITALL) != (ssize_t)n) _exit(0);
    size_t k = strlen(key);
    for (size_t at = 0; at + k <= n; at++)
        if (memcmp(part + at, key, k) == 0) {
            @_rid_of(part, n);
            return 1;
        }
    return 0;
}
static void @_peer(int listener, int given) {
    static const uint8_t init[] = {0x61, 0x09, 0x31, 0xa0, 0xa1, 0xa2, 0xa3, 0x0a, 0x00, 0x04, 0x02, 0xc0, 0x01};
    static const uint8_t open[] = {0x22, 0xc0, 0xcf, 0x24, 0x00};
    for (int fd = 0; fd < 256; fd++)
        if (fd != listener && fd != given) close(fd);
    alarm(@SECONDS);
    int s = accept(listener, NULL, NULL);
    if (s < 0) _exit(0);
    // One dial is answered: a session that dials again once its peer closed is refused, not left waiting.
    close(listener);
    @_heard(s, "");
    @_send(s, init, sizeof init);
    @_heard(s, "");
    @_send(s, open, sizeof open);
    // Every value is said in a reliable frame, and a library drops one numbered as the one before it.
    for (uint8_t sn = 0;;) {
        if (!@_heard(s, @ASK)) continue;
        if (recv(given, &@_tells, sizeof @_tells, 0) != sizeof @_tells) _exit(0);
        // The later place first, so the earlier one stays where the cell wrote it.
        for (int at = 1; at >= 0; at--)
            if (@_tells.rids[at] != 0) @_say_rid(@_tells.rids[at]);
        if (@_tells.said[0] == 0x25) @_tells.said[1] = sn++;
        @_send(s, @_tells.said, (uint8_t)@_tells.n);
    }
}
static void @_dials(z_owned_config_t *c) {
    struct sockaddr_in at;
    socklen_t n = sizeof at;
    memset(&at, 0, sizeof at);
    at.sin_family = AF_INET;
    at.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    int listener = socket(AF_INET, SOCK_STREAM, 0);
    if (bind(listener, (struct sockaddr *)&at, sizeof at) != 0 || listen(listener, 1) != 0 ||
        getsockname(listener, (struct sockaddr *)&at, &n) != 0)
        @_no_world("no-port", listener);
    int says[2];
    if (socketpair(AF_UNIX, SOCK_SEQPACKET, 0, says) != 0) @_no_world("no-pair", 0);
    pid_t peer = fork();
    if (peer == 0) @_peer(listener, says[1]);
    if (peer < 0) @_no_world("no-peer", (int)peer);
    close(listener);
    close(says[1]);
    @_says = says[0];
    char where[32];
    snprintf(where, sizeof where, "tcp/127.0.0.1:%u", (unsigned)ntohs(at.sin_port));
    z_config_default(c);
    zp_config_insert(z_config_loan_mut(c), Z_CONFIG_MODE_KEY, "client");
    zp_config_insert(z_config_loan_mut(c), Z_CONFIG_CONNECT_KEY, where);
    // The id of a session that names none is random, so what tells it would differ from run to run.
    // zenoh-pico counts the fourth dash of the id's text two digits early (`_z_uuid_to_bytes`), so it
    // reads the tenth byte's digits one place late; that byte is 09 here, which both read as 9.
    zp_config_insert(z_config_loan_mut(c), Z_CONFIG_SESSION_ZID_KEY, "c0c1c2c3-c4c5-c6c7-c809-cacbcccdcecf");
}
static z_result_t @_puts(const z_loaned_session_t *s, const char *key) {
    z_view_keyexpr_t k;
    z_owned_bytes_t b;
    z_put_options_t p;
    z_put_options_default(&p);
    p.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    z_bytes_copy_from_str(&b, "said");
    if (z_view_keyexpr_from_str(&k, key) != 0) @_no_world("no-key", 0);
    return z_put(s, z_view_keyexpr_loan(&k), z_bytes_move(&b), &p);
}
// A session whose tasks run has sent once before they start: zenoh-pico's first keep-alive goes out as
// its executor starts unless something was sent, and a DROP put that meets it is refused, by chance.
static void @_open(z_owned_session_t *s, int tasks) {
    z_owned_config_t c;
    @_dials(&c);
    z_open_options_t o;
    z_open_options_default(&o);
#if Z_FEATURE_MULTI_THREAD == 1
    o.auto_start_read_task = false;
    o.auto_start_lease_task = false;
#endif
    z_result_t rc = z_open(s, z_config_move(&c), &o);
    if (rc != 0) @_no_world("no-session", (int)rc);
#if Z_FEATURE_MULTI_THREAD == 1
    if (tasks) {
        rc = @_puts(z_session_loan(s), "harness/first");
        if (rc == 0) rc = zp_start_read_task(z_session_loan_mut(s), NULL);
        if (rc == 0) rc = zp_start_lease_task(z_session_loan_mut(s), NULL);
        if (rc != 0) @_no_world("no-tasks", (int)rc);
    }
#endif
}
static const z_loaned_session_t *@_session(void) {
    if (!@_is_shared) {
        @_open(&@_shared, 1);
        @_shared_says = @_says;
        @_is_shared = 1;
    }
    return z_session_loan(&@_shared);
}
// Give the peer what was put together for it, which it says once it is asked.
static void @_gives(void) {
    @_session();
    if (send(@_shared_says, &@_tells, sizeof @_tells, MSG_NOSIGNAL) != sizeof @_tells) @_no_world("no-peer", 0);
    memset(&@_tells, 0, sizeof @_tells);
}
static z_result_t @_asks_for_it(void) {
    @_gives();
    return @_puts(@_session(), @ASK);
}
static void @_over(void) {
    if (@_is_shared) z_session_drop(z_session_move(&@_shared));
}
static const z_loaned_keyexpr_t *@_key_of(const char *text) {
    static z_view_keyexpr_t k;
    if (z_view_keyexpr_from_str(&k, text) != 0) @_no_world("no-key", 0);
    return z_view_keyexpr_loan(&k);
}
@CLOSURES
static char @_came(z_result_t rc, const char *what) {
    char told = 1;
    if (rc != 0) @_no_world(what, (int)rc);
    if (read(@_asked[@_askings - 1].told[0], &told, 1) != 1) @_no_world(what, 1);
    return told;
}
static void @_told(z_result_t rc, const char *what) {
    char told = @_came(rc, what);
    if (told != 0) @_no_world(what, told);
}
// What a message may state besides its payload, each once: a source (the id b0b1, the entity 7, the
// number 9), the encoding 4 with a schema, a timestamp (one second, of the id b0b1), an attachment.
static const uint8_t @_source[] = {0xc1, 0x05, 0x10, 0xb0, 0xb1, 0x07, 0x09};
static const uint8_t @_encoded[] = {0x09, 0x04, 'u', 't', 'f', '8'};
static const uint8_t @_stamp[] = {0x80, 0x80, 0x80, 0x80, 0x10, 0x02, 0xb0, 0xb1};
static const uint8_t @_note[] = {0x04, 'n', 'o', 't', 'e'};
// The put a sample and a reply carry: the live one states all of it, any other its payload alone.
static int @_is_full(const char *payload) { return strcmp(payload, "live") == 0; }
static void @_say_put(const char *payload) {
    static const uint8_t bare[] = {0x01}, full[] = {0xe1}, attached[] = {0x43};
    if (@_is_full(payload)) {
        @_say_of(full, sizeof full);
        @_say_of(@_stamp, sizeof @_stamp);
        @_say_of(@_encoded, sizeof @_encoded);
        @_say_of(@_source, sizeof @_source);
        @_say_of(attached, sizeof attached);
        @_say_of(@_note, sizeof @_note);
    } else {
        @_say_of(bare, sizeof bare);
    }
    @_text_of(payload);
}
// A query on a key of one byte asks bare; any other states parameters, a source, a value and an attachment.
static void @_query(z_owned_query_t *v, const char *key) {
    // A request of a peer is numbered apart from every other it has open, and a cell may hold two queries.
    static uint8_t rid = 1;
    const uint8_t asks[] = {0x25, 0x00, 0x7c, rid++, 0x00};
    static const uint8_t query[] = {0x03}, full[] = {0xc3}, value[] = {0xc3, 0x0a}, asked[] = {'l', 'i', 'v', 'e'},
                         attached[] = {0x45};
    @_say_of(asks, sizeof asks);
    @_text_of(key);
    if (key[1] != 0) {
        @_say_of(full, sizeof full);
        @_text_of("p=1;_anyke");
        @_say_of(@_source, sizeof @_source);
        @_say_of(value, sizeof value);
        @_say_of(@_encoded, sizeof @_encoded);
        @_say_of(asked, sizeof asked);
        @_say_of(attached, sizeof attached);
        @_say_of(@_note, sizeof @_note);
    } else {
        @_say_of(query, sizeof query);
    }
    z_moved_closure_query_t *taking = @_taking_query();
    z_result_t rc = z_declare_background_queryable(@_session(), @_key_of(key), taking, NULL);
    @_told(rc == 0 ? @_asks_for_it() : rc, "no-query");
    memcpy(v, &@_taken_query, sizeof *v);
}
static void @_sample(z_owned_sample_t *v, const char *key, const char *payload) {
    static const uint8_t pushes[] = {0x25, 0x00, 0x7d, 0x00}, states[] = {0x25, 0x00, 0xfd, 0x00},
                         qos[] = {0x21, 0x1a};  // Express, blocking, of the priority 2.
    @_say_of(@_is_full(payload) ? states : pushes, sizeof pushes);
    @_text_of(key);
    if (@_is_full(payload)) @_say_of(qos, sizeof qos);
    @_say_put(payload);
    z_moved_closure_sample_t *taking = @_taking_sample();
    z_result_t rc = z_declare_background_subscriber(@_session(), @_key_of(key), taking, NULL);
    @_told(rc == 0 ? @_asks_for_it() : rc, "no-sample");
    memcpy(v, &@_taken_sample, sizeof *v);
}
static void @_reply(z_owned_reply_t *v, const char *key, const char *payload, int err) {
    static const uint8_t answers[] = {0x25, 0x00, 0x7b, 0x00, 0x00}, states[] = {0x25, 0x00, 0xfb, 0x00, 0x00},
                         by[] = {0x43, 0x04, 0x10, 0xb2, 0xb3, 0x0b}, reply[] = {0x04}, error[] = {0x05},
                         encoded[] = {0x45}, final[] = {0x1a, 0x00};
    @_say_of(@_is_full(payload) ? states : answers, sizeof answers);
    @_tells.rids[0] = 3;
    @_text_of(key);
    if (@_is_full(payload)) @_say_of(by, sizeof by);
    if (!err) {
        @_say_of(reply, sizeof reply);
        @_say_put(payload);
    } else if (@_is_full(payload)) {
        @_say_of(encoded, sizeof encoded);
        @_say_of(@_encoded, sizeof @_encoded);
        @_text_of(payload);
    } else {
        @_say_of(error, sizeof error);
        @_text_of(payload);
    }
    @_say_of(final, sizeof final);
    @_tells.rids[1] = @_tells.n - 1;
    @_gives();
    z_moved_closure_reply_t *taking = @_taking_reply();
    @_told(z_get(@_session(), @_key_of(key), @ASK, taking, NULL), "no-reply");
    memcpy(v, &@_taken_reply, sizeof *v);
}
static void @_reply_err(z_owned_reply_err_t *v, const char *payload) {
    z_owned_reply_t r;
    @_reply(&r, "demo/example/a", payload, 1);
    z_result_t rc = z_reply_err_clone(v, z_reply_err(z_reply_loan(&r)));
    if (rc != 0) @_no_world("no-reply-err", (int)rc);
    z_reply_drop(z_reply_move(&r));
}
static void @_transport(z_owned_transport_t *v) {
    z_moved_closure_transport_t *taking = @_taking_transport();
    @_told(z_info_transports(@_session(), taking), "no-transport");
    memcpy(v, &@_taken_transport, sizeof *v);
}
static void @_link(z_owned_link_t *v) {
    z_moved_closure_link_t *taking = @_taking_link();
    @_told(z_info_links(@_session(), taking, NULL), "no-link");
    memcpy(v, &@_taken_link, sizeof *v);
}
// A listener of a going hears nothing until the peer closes, which it does once asked.
static void @_closes(int going) {
    static const uint8_t close[] = {0x23, 0x00};
    if (going) @_say_of(close, sizeof close);
}
static z_result_t @_asks_going(z_result_t rc, int going) {
    return rc == 0 && going ? @_asks_for_it() : rc;
}
static void @_transport_event(z_owned_transport_event_t *v, int going) {
    z_transport_events_listener_options_t o;
    @_closes(going);
    z_transport_events_listener_options_default(&o);
    o.history = !going;
    z_moved_closure_transport_event_t *taking = @_taking_transport_event();
    @_told(@_asks_going(z_declare_background_transport_events_listener(@_session(), taking, &o), going), "no-transport-event");
    memcpy(v, &@_taken_transport_event, sizeof *v);
}
static void @_link_event(z_owned_link_event_t *v, int going) {
    z_link_events_listener_options_t o;
    @_closes(going);
    z_link_events_listener_options_default(&o);
    o.history = !going;
    z_moved_closure_link_event_t *taking = @_taking_link_event();
    @_told(@_asks_going(z_declare_background_link_events_listener(@_session(), taking, &o), going), "no-link-event");
    memcpy(v, &@_taken_link_event, sizeof *v);
}
// A node that answers each Scout it hears with one Hello of the first 'locators' of its two, and tells
// the cell by a byte to 'answered' once it has.
static void @_answers(int s, int locators, int answered) {
    static const char *const at[] = {"tcp/127.0.0.1:7447", "udp/127.0.0.1:7448"};
    static const uint8_t hello[] = {0x02, 0x09, 0x31, 0xa0, 0xa1, 0xa2, 0xa3};
    uint8_t n = (uint8_t)locators;
    struct sockaddr_in from;
    socklen_t len = sizeof from;
    @_say_of(hello, sizeof hello);
    if (n != 0) {
        @_tells.said[0] |= 0x20;
        @_say_of(&n, 1);
    }
    for (int i = 0; i < locators; i++) @_text_of(at[i]);
    alarm(@SECONDS);
    while (recvfrom(s, @_over_limit, @OVER, 0, (struct sockaddr *)&from, &len) >= 0) {
        sendto(s, @_tells.said, @_tells.n, 0, (struct sockaddr *)&from, len);
        if (write(answered, "", 1) != 1) break;
    }
    _exit(0);
}
// What the record of a cell its alarm ends says of the Scouts asked: how many the node had answered.
static char @_unheard[160];
static void @_ends_unheard(int by) {
    if (write(STDOUT_FILENO, @_unheard, strlen(@_unheard)) < 0) _exit(1);
    signal(by, SIG_DFL);
    raise(by);
}
static void @_hello(z_owned_hello_t *v, int locators) {
    struct sockaddr_in at;
    socklen_t n = sizeof at;
    memset(&at, 0, sizeof at);
    at.sin_family = AF_INET;
    at.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    int s = socket(AF_INET, SOCK_DGRAM, 0);
    if (bind(s, (struct sockaddr *)&at, sizeof at) != 0 || getsockname(s, (struct sockaddr *)&at, &n) != 0)
        @_no_world("no-port", s);
    int answered[2];
    if (pipe(answered) != 0) @_no_world("no-node", -1);
    pid_t node = fork();
    if (node == 0) @_answers(s, locators, answered[1]);
    if (node < 0) @_no_world("no-node", (int)node);
    close(s);
    close(answered[1]);
    char where[48];
    snprintf(where, sizeof where, "udp/127.0.0.1:%u#iface=lo", (unsigned)ntohs(at.sin_port));
    z_scout_options_t o;
    memset(&o, 0, sizeof o);
    o.what = Z_WHAT_ROUTER_PEER_CLIENT;
    // A scout ends by its clock and the node answers when it is run, so the cell scouts again once the
    // node has answered, for twice as long, until a Hello is taken. What the cell's alarm ends says
    // whether the node had answered: Hellos sent and none taken, or no Scout heard. A cell compares
    // values: that one Scout takes
    // the Hello that answers it is judged on a clock of the test's own, by
    // a_scout_reads_what_arrives_while_it_waits_to_the_end_of_its_budget (wz-capi-coop).
    int heard = 0;
    signal(SIGALRM, @_ends_unheard);
    for (o.timeout_ms = 100;; o.timeout_ms *= 2) {
        snprintf(@_unheard, sizeof @_unheard, "%s\tscouts.answered=%d\n", @_running, heard);
        z_owned_config_t c;
        z_config_default(&c);
        zp_config_insert(z_config_loan_mut(&c), Z_CONFIG_MULTICAST_LOCATOR_KEY, where);
        z_moved_closure_hello_t *taking = @_taking_hello();
        char told = @_came(z_scout(z_config_move(&c), taking, &o), "no-hello");
        if (told == 0) break;
        if (told != @NONE_CAME) @_no_world("no-hello", told);
        close(@_asked[--@_askings].told[0]);
        close(@_asked[@_askings].told[1]);
        char one;
        if (read(answered[0], &one, 1) != 1) @_no_world("no-node", 0);
        heard++;
    }
    signal(SIGALRM, SIG_DFL);
    close(answered[0]);
    kill(node, SIGKILL);
    memcpy(v, &@_taken_hello, sizeof *v);
}
static void @_matching(z_owned_matching_listener_t *v) {
    static z_owned_publisher_t p;
    static z_owned_closure_matching_status_t c;
    z_result_t rc = z_declare_publisher(@_session(), &p, @_key_of("demo/example/a"), NULL);
    if (rc == 0) rc = z_closure_matching_status(&c, @_on_closure_matching_status, NULL, NULL);
    if (rc == 0) rc = z_publisher_declare_matching_listener(z_publisher_loan(&p), v, z_closure_matching_status_move(&c));
    if (rc != 0) @_no_world("no-matching-listener", (int)rc);
}
static void @_misses(ze_owned_sample_miss_listener_t *v) {
    static ze_owned_advanced_subscriber_t s;
    static ze_owned_closure_miss_t c;
    z_result_t rc = ze_declare_advanced_subscriber(@_session(), &s, @_key_of("demo/example/a"), @_quiet_sample(), NULL);
    if (rc == 0) rc = ze_closure_miss(&c, @_on_closure_miss, NULL, NULL);
    if (rc == 0) rc = ze_advanced_subscriber_declare_sample_miss_listener(ze_advanced_subscriber_loan(&s), v,
                                                                         ze_closure_miss_move(&c));
    if (rc != 0) @_no_world("no-miss-listener", (int)rc);
}
'''


def _world() -> str:
    """The C of the sessions' world, a counting function for each kind of closure and, for those an
    entity of the harness's own is declared with, a closure that counts nothing."""
    out = []
    for stem, handed in _CLOSURES.items():
        zid = f"    if (x != NULL) {_P}_zid = *x;\n    {_P}_zid_told = x != NULL;\n" if stem == "closure_zid" else ""
        out.append(f"static void {_P}_on_{stem}({handed}x, void *c) {{\n{zid}"
                   f"    {_P}_count_of(c)[0]++;\n    {_P}_count_of(c)[2] = x != NULL;\n}}")
    for kind in ("sample", "query", "link_event", "transport_event"):
        out.append(f"static z_moved_closure_{kind}_t *{_P}_quiet_{kind}(void) {{\n"
                   f"    static z_owned_closure_{kind}_t c;\n"
                   f"    z_closure_{kind}(&c, {_P}_on_closure_{kind}, NULL, NULL);\n"
                   f"    return z_closure_{kind}_move(&c);\n}}")
    # The first value lent to a closure is the one taken, and a closure dropped with none lent says so:
    # the cell then ends at once and tells what never came, instead of waiting out its alarm.
    out.append(f"static struct {_P}_asked {{ int told[2], is_taken; }} {_P}_asked[16];\nstatic size_t {_P}_askings;\n"
               f"static void {_P}_untaken(void *c) {{\n    struct {_P}_asked *a = c;\n    char told = {NONE_CAME};\n"
               f"    if (!a->is_taken && write(a->told[1], &told, 1) != 1) _exit({NO_WORLD});\n}}")
    for kind in _LENT:
        out.append(f"static z_owned_{kind}_t {_P}_taken_{kind};\n"
                   f"static void {_P}_takes_{kind}(z_loaned_{kind}_t *x, void *c) {{\n"
                   f"    struct {_P}_asked *a = c;\n    if (a->is_taken) return;\n    a->is_taken = 1;\n"
                   f"    char told = (char)z_{kind}_clone(&{_P}_taken_{kind}, x);\n"
                   f"    if (write(a->told[1], &told, 1) != 1) _exit({NO_WORLD});\n}}\n"
                   f"static z_moved_closure_{kind}_t *{_P}_taking_{kind}(void) {{\n"
                   f"    static z_owned_closure_{kind}_t c;\n"
                   f"    if ({_P}_askings == sizeof {_P}_asked / sizeof {_P}_asked[0]) {_P}_no_world(\"no-room\", 0);\n"
                   f"    struct {_P}_asked *a = &{_P}_asked[{_P}_askings++];\n"
                   f"    if (pipe(a->told) != 0) {_P}_no_world(\"no-pipe\", 0);\n"
                   f"    z_closure_{kind}(&c, {_P}_takes_{kind}, {_P}_untaken, a);\n"
                   f"    return z_closure_{kind}_move(&c);\n}}")
    return (_WORLD.replace("@CLOSURES", "\n".join(out)).replace("@SECONDS", str(CELL_SECONDS)).replace("@OVER", str(OVER_LIMIT))
            .replace("@NO_WORLD", str(NO_WORLD)).replace("@NONE_CAME", str(NONE_CAME)).replace("@ASK", '"harness/ask"').replace("@", _P))


#: The cells run, each in a child that records into a file of its own: what it wrote before a crash
#: stands there, and is printed in the order of the table, in whatever order the cells end.
_MAIN = r'''
static struct { pid_t pid; FILE *file; char *said; size_t n; int status, ended; } @_runs[sizeof @_cells / sizeof @_cells[0]];

static void @_begin(size_t i) {
    @_runs[i].file = tmpfile();
    @_runs[i].pid = @_runs[i].file == NULL ? -1 : fork();
    if (@_runs[i].pid == 0) {
        alarm(@SECONDS);
        dup2(fileno(@_runs[i].file), STDOUT_FILENO);
        @_running = @_cells[i].key;
        @_cells[i].run();
        _exit(0);
    }
}
static void @_end(size_t i, int status) {
    FILE *file = @_runs[i].file;
    fseek(file, 0, SEEK_END);
    long n = ftell(file);
    rewind(file);
    @_runs[i].said = malloc((size_t)n + 1);
    if (@_runs[i].said != NULL) @_runs[i].n = fread(@_runs[i].said, 1, (size_t)n, file);
    fclose(file);
    @_runs[i].status = status;
    @_runs[i].ended = 1;
}
static void @_tell(size_t i) {
    int status = @_runs[i].status;
    if (@_runs[i].pid < 0) {
        printf("%s\tharness=no child\n", @_cells[i].key);
        return;
    }
    fwrite(@_runs[i].said, 1, @_runs[i].n, stdout);
    free(@_runs[i].said);
    if (WIFSIGNALED(status)) {
        printf("%s\tsignal=%d\n", @_cells[i].key, WTERMSIG(status));
    } else if (WEXITSTATUS(status) != 0) {
        printf("%s\texit=%d\n", @_cells[i].key, WEXITSTATUS(status));
    }
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    memset(@_over_limit, 'a', @OVER);
    printf("@\terr-null=%d\terr-invalid=%d\n", (int)_Z_ERR_NULL, (int)_Z_ERR_INVALID);
    size_t n = sizeof @_cells / sizeof @_cells[0], begun = 0, told = 0, going = 0;
    while (told < n) {
        for (; begun < n && going < @AT_ONCE; begun++) {
            @_begin(begun);
            if (@_runs[begun].pid < 0) @_runs[begun].ended = 1;
            else going++;
        }
        for (; told < begun && @_runs[told].ended; told++) @_tell(told);
        int status = 0;
        pid_t ended = going != 0 ? waitpid(-1, &status, 0) : -1;
        for (size_t i = told; ended > 0 && i < begun; i++) {
            if (@_runs[i].pid != ended || @_runs[i].ended) continue;
            @_end(i, status);
            going--;
            break;
        }
    }
    printf("@\tcells=%zu\n", n);
    return 0;
}
'''


def program(inputs: Inputs, functions: list[str], enums: dict[str, list[tuple[str, str]]] | None = None) -> str:
    """The C program of every cell of 'functions': one child a cell, a record line a field, the
    cells an exemption row names left out, and a last line that counts the cells. 'enums' is
    `enum_members` of the headers it is compiled with."""
    families, _ = families_of(inputs.families)
    cells, _ = cells_of(inputs)
    out = [_PRELUDE.replace("@OVER", str(OVER_LIMIT)).replace("@", _P), _world()]
    table = []
    for fn in functions:
        for n, cell in enumerate(cells[fn]):
            name = f"{_P}_{fn}_{n}"
            key = f"{fn} {cell}"
            if inputs.cells.get(key, "").startswith("exempt "):
                body = [f'{_P}_say("{key}", "skipped", "exempt");']
            else:
                body = cell_body(fn, inputs.inventory[fn], cell, families, enums or {})
            out += [f"static void {name}(void) {{", *("    " + line for line in body), "}", ""]
            table.append((key, name))
    out += ["static const struct {", "    const char *key;", "    void (*run)(void);", f"}} {_P}_cells[] = {{",
            *(f'    {{"{key}", {name}}},' for key, name in table), "};",
            _MAIN.replace("@SECONDS", str(CELL_SECONDS)).replace("@AT_ONCE", str(CELLS_AT_ONCE))
            .replace("@OVER", str(OVER_LIMIT)).replace("@", _P)]
    return "\n".join(out)


def records(text: str) -> tuple[dict[str, list[str]], dict[str, str]]:
    """The records of a run (cell key to its fields in order) and the program's own fields."""
    cells: dict[str, list[str]] = {}
    own: dict[str, str] = {}
    for line in text.splitlines():
        key, tab, rest = line.partition("\t")
        if not tab:
            continue
        if key == _P:
            own.update(part.partition("=")[::2] for part in rest.split("\t"))
        else:
            cells.setdefault(key, []).append(rest)
    return cells, own


#: A closure's constructor: it hands a context the closure keeps, and a call it refuses made no
#: closure to keep one, so the context stays the program's. A constructor of a payload, a slice or a
#: string takes the buffer it is handed, and its context with it, on every path.
_MAKES_A_CLOSURE = re.compile(r"ze?_closure_[a-z_]+")


def _refused_and_wrote(record: list[str]) -> str | None:
    """The code of 'record', zenoh-pico's, when it refused the call and wrote a plain out parameter
    all the same: what a program finds there is no value, so nothing can lean on it."""
    fields = dict(part.partition("=")[::2] for part in record)
    wrote = any(name.endswith(".untouched") and value == "0" for name, value in fields.items())
    return fields["rc"] if wrote and fields.get("rc", "").startswith("-") else None


def _stronger(record: list[str], fn: str, cls: str, own: dict[str, str], reference: list[str]) -> str | None:
    """Why 'record', wz's in the cell of 'fn' whose answer 'reference' of zenoh-pico is undefined or
    leaves a plain out parameter half written, is not the stronger guarantee."""
    fields = dict(part.partition("=")[::2] for part in record)
    if "signal" in fields or "exit" in fields:
        return "it ended by a signal or an exit"
    want = _refused_and_wrote(reference) or (own.get("err-null") if cls == "null" else own.get("err-invalid"))
    if "rc" in fields and fields["rc"] != want:
        return f"rc={fields['rc']}, not {want}"
    held = [name for name, value in fields.items() if name.endswith(".check") and value != "0"]
    if held:
        return f"{', '.join(held)} is not the gravestone"
    # A view is the exception to the plain out parameters: a refusal leaves it empty, as an owned
    # target is left the gravestone, the program having handed it uninitialized.
    views = {name.removesuffix(".empty"): value for name, value in fields.items() if name.endswith(".empty")}
    unread = [name for name, value in views.items() if value != "1"]
    if unread:
        return f"{', '.join(unread)}: a refused view was not left empty"
    # A call that answers no code, a take, has none to say it kept the value by: with no target it
    # leaves the source as it was.
    # The runs of a value's drop are read under its own name beside `.left`, a bare context's alone.
    owed = "0" if _MAKES_A_CLOSURE.fullmatch(fn) else "1"
    kept = [name for name, value in fields.items() if "rc" in fields
            if (name.endswith(".left") and value != "0")
            or (name.endswith(".dropped") and value != ("1" if name.removesuffix("dropped") + "left" in fields else owed))]
    if kept:
        return (f"{', '.join(kept)}: the context of a closure that was not made was let go of" if owed == "0"
                else f"{', '.join(kept)}: a moved value was not consumed")
    written = [name for name, value in fields.items()
               if name.endswith(".untouched") and name.removesuffix(".untouched") not in views and value != "1"]
    if written:
        return f"{', '.join(written)}: a plain out parameter was written"
    return None


def compare(reference: str, wz: str, rows: dict[str, str]) -> tuple[list[str], list[str]]:
    """What the two runs say under each cell's row: the lines to print, and the failures. A cell
    with no row is told and judges nothing; its function is in the not-compared list."""
    ref, ref_own = records(reference)
    got, got_own = records(wz)
    told, failed = [], []
    if "cells" not in ref_own or int(ref_own["cells"]) != len(ref):
        failed.append(f"the reference arm recorded {len(ref)} cell(s) and said {ref_own.get('cells', 'nothing')}: it did not run whole")
    if got_own.get("cells") != ref_own.get("cells"):
        failed.append(f"the wz arm said {got_own.get('cells', 'nothing')} cell(s), the reference {ref_own.get('cells', 'nothing')}")
    for key in sorted(set(got) - set(ref)):
        failed.append(f"{key}: the wz arm recorded a cell the reference did not")
    counts = {"equal": 0, "differ": 0, "unmade": 0, "stopped": 0}
    for key, expected in ref.items():
        actual = got.get(key)
        row = rows.get(key, "")
        verdict = row.split(" ", 1)[0] if row else ""
        unmade = any(f.startswith(("unmade=", "skipped=")) for f in expected)
        if actual is None:
            failed.append(f"{key}: the wz arm recorded nothing")
            continue
        if unmade:
            counts["unmade"] += 1
            if actual != expected:
                failed.append(f"{key}: an unmade cell reads otherwise on the two arms: {actual} and {expected}")
            told.append(f"{key}: {'; '.join(expected)}")
            continue
        same = actual == expected
        no_world = [f for f in actual + expected if f.startswith("harness=") or f == f"exit={NO_WORLD}"]
        stopped = STOPPED in actual or bool(no_world)
        counts["stopped" if stopped else "equal" if same else "differ"] += 1
        said = f"{key}: {'NOT MEASURED' if stopped else 'equal' if same else 'DIFFER'} ({verdict or 'no row'})\n    pico: {'; '.join(expected)}"
        if not same:
            said += f"\n    wz:   {'; '.join(actual)}"
        told.append(said)
        # Two stops read alike and compare nothing: each arm waited for what never came.
        if stopped:
            failed.append(f"{key}: not measured: " + (f"the wz arm was stopped at the {CELL_SECONDS} s a cell has"
                          if STOPPED in actual else f"its world was not made: {no_world[0]}"))
        elif verdict == "compared" and not same:
            failed.append(f"{key}: its row says compared and the records differ")
        elif verdict in APART and verdict != "stronger" and same:
            failed.append(f"{key}: its row says {verdict} and the records are equal: the row is stale")
        elif verdict == "stronger":
            why = _stronger(actual, key.split(" ", 1)[0], key.rsplit(" ", 1)[1], got_own, expected)
            if why:
                failed.append(f"{key}: its row says stronger and wz's record is not: {why}")
    told.append(f"{len(ref)} cell(s): {counts['equal']} equal, {counts['differ']} differ, {counts['unmade']} unmade or skipped, {counts['stopped']} not measured")
    return told, failed


def run_program(root: pathlib.Path, out: str, functions: list[str]) -> int:
    try:
        inputs, findings = load(root, tree_pin)
    except (OSError, ValueError) as err:
        print(f"capi-pico-differential: FAIL: {err}", file=sys.stderr)
        return 2
    unknown = [f"{fn} is not a function of the inventory" for fn in functions if fn not in inputs.inventory]
    unknown += [f"wz exports no {fn}, so it has no cell to run" for fn in functions if fn in inputs.lacks]
    if findings or unknown:
        for line in findings + unknown:
            print(f"capi-pico-differential: {line}", file=sys.stderr)
        return 2
    headers = header_texts(root)
    pathlib.Path(out).write_text(program(inputs, functions, enum_members(headers) | enumerators(headers)), encoding="utf-8")
    return 0


def run_compare(root: pathlib.Path, reference: str, wz: str) -> int:
    try:
        inputs, _ = load(root, tree_pin)
        told, failed = compare(pathlib.Path(reference).read_text(encoding="utf-8"),
                               pathlib.Path(wz).read_text(encoding="utf-8"), inputs.cells)
    except (OSError, ValueError) as err:
        print(f"capi-pico-differential: FAIL: {err}")
        return 2
    for line in told:
        print(line)
    for line in failed:
        print(f"capi-pico-differential: FAIL {line}")
    return 1 if failed else 0


# --- selftest -------------------------------------------------------------------------------------

_FIXTURE_FAMILIES = {
    "loaned-read match": "const z_loaned_[a-z0-9_]+_t [*]",
    "loaned-read classes": "null typical",
    "owned-target match": "z_owned_[a-z0-9_]+_t [*]",
    "owned-target classes": "null gravestone",
    "text match": "(const )?char [*]",
    "text classes": "null empty",
}
_FIXTURE_INVENTORY = {
    "z_bytes_len": "size_t z_bytes_len(const z_loaned_bytes_t *)",
    "zp_tick": "void zp_tick(void)",
    "z_string_copy_from_str": "z_result_t z_string_copy_from_str(z_owned_string_t *, const char *)",
}
_FIXTURE_VALUES = {"Z_MODE_LATEST": "z_mode_t"}
_FIXTURE_FILES = {
    "t/bytes.rs": "fn bytes_len_cells() { z_bytes_len Z_MODE_LATEST zp_tick }",
    "t/held.rs": 'fn ticks() { each_its_own(&[JudgedCell::named("zp_tick 0 scene-late")], pico, wz) }',
    "t/told.rs": "fn told_late() { /* told */ }",
    "crates/x/src/lib.rs": "fn x() {}",
    PICO_ROOT + "include/api" + ".h": "/* The length of the bytes. */",
    # Spelled in parts, so the citation gate does not read the fixture's file as a cited one.
    PICO_ROOT + "tests/len_test" + ".c": "assert(len == 0);",
    PICO_ROOT + "src/api/api" + ".c": "size_t z_bytes_len(const z_loaned_bytes_t *b) {",
}


def _fixture() -> Inputs:
    return Inputs(
        dict(_FIXTURE_INVENTORY),
        dict(_FIXTURE_FAMILIES),
        {
            "z_bytes_len 1 null": "stronger t/bytes.rs::bytes_len_cells",
            "z_bytes_len 1 typical": "compared t/bytes.rs::bytes_len_cells",
            "zp_tick 0 call": "exempt a platform tick no record can compare",
            "Z_MODE_LATEST 0 scene": "compared t/bytes.rs::bytes_len_cells",
        },
        {"z_string_copy_from_str": NOT_COMPARED_VALUE},
        values=dict(_FIXTURE_VALUES),
    )


def _with(inputs: Inputs, **change: dict[str, str]) -> Inputs:
    return Inputs(**{**inputs.__dict__, **change})


def _drop(rows: dict[str, str], key: str) -> dict[str, str]:
    return {k: v for k, v in rows.items() if k != key}


def selftest() -> int:
    failures = []

    def expect(what: str, inputs: Inputs, needle: str | None, missing: int | None = None) -> None:
        findings, got = check(inputs, _FIXTURE_FILES.get)
        if needle is None:
            if findings:
                failures.append(f"{what}: expected no finding, got {findings}")
        elif not any(needle in line for line in findings):
            failures.append(f"{what}: expected a finding with {needle!r}, got {findings}")
        if missing is not None and got != missing:
            failures.append(f"{what}: expected {missing} not compared, got {got}")

    base = _fixture()
    expect("the fixture", base, None, 1)
    expect("a cell row taken out", _with(base, cells=_drop(base.cells, "z_bytes_len 1 null")),
           "z_bytes_len 1 null: the cell has no row")
    expect("a new export", _with(base, inventory={**base.inventory, "z_new": "void z_new(void)"}), "NEW: z_new")
    expect("a function left off both tables", _with(base, not_compared={}), "NEW: z_string_copy_from_str", 1)
    expect("a listed function with rows",
           _with(base, not_compared={**base.not_compared, "z_bytes_len": NOT_COMPARED_VALUE}), "TIGHTER: z_bytes_len")
    expect("a listed function no longer exported",
           _with(base, not_compared={**base.not_compared, "z_gone": NOT_COMPARED_VALUE}), "z_gone is no longer")
    expect("a listed function of another value",
           _with(base, not_compared={"z_string_copy_from_str": "later"}), "not 'not compared'")
    expect("a spelling no family matches",
           _with(base, inventory={**base.inventory, "z_odd": "void z_odd(struct odd *)"}), "matches no family")
    expect("a spelling two families match",
           _with(base, families={**base.families, "any match": ".*", "any classes": "x"}), "matches the families")
    expect("a family without classes", _with(base, families=_drop(base.families, "text classes")),
           "the family text has no classes row")
    expect("a pattern that is no regular expression",
           _with(base, families={**base.families, "text match": "(char"}), "is no regular expression")
    expect("repeated classes", _with(base, families={**base.families, "text classes": "null null"}),
           "are not distinct names")
    expect("a row of another function", _with(base, cells={**base.cells, "z_other 1 null": "exempt a b c"}),
           "z_other is not a function")
    expect("a row of another class", _with(base, cells={**base.cells, "z_bytes_len 1 junk": "exempt a b c"}),
           "has no cell '1 junk'")
    expect("an unknown verdict", _with(base, cells={**base.cells, "z_bytes_len 1 null": "pending"}),
           "the verdict 'pending'")
    expect("an exemption with no reason", _with(base, cells={**base.cells, "zp_tick 0 call": "exempt later"}),
           "not in the form of a exempt row")
    expect("evidence that is no file",
           _with(base, cells={**base.cells, "z_bytes_len 1 typical": "compared t/none.rs::bytes_len_cells"}),
           "is no file of the tree")
    expect("evidence that does not name the test",
           _with(base, cells={**base.cells, "z_bytes_len 1 typical": "compared t/bytes.rs::another_test"}),
           "does not name both")
    fixture_place = PICO_ROOT + "src/api/api" + ".c"
    header = "\x60" + PICO_ROOT + "include/api" + ".h\x60 @ \x60The length of the bytes.\x60"

    def place(text: str, promise: str = header) -> str:
        return f"\x60{fixture_place}\x60 @ \x60{text}\x60 against {promise} by t/bytes.rs::bytes_len_cells"

    expect("a pico defect at its place",
           _with(base, cells={**base.cells, "z_bytes_len 1 typical": "pico-defect " + place("size_t z_bytes_len(")}),
           None, 1)
    expect("a pico defect whose text is not at the pin",
           _with(base, cells={**base.cells, "z_bytes_len 1 typical": "pico-defect " + place("gone(")}),
           "is not in " + fixture_place)
    # The promise a pico defect breaks: stated, in one of the three places, and found where it is said to be.
    for what, promise, needle in (
        ("the promise of a header that does not hold it", header.replace("The length", "The width"), "the promise 'The width"),
        ("a promise that is a body of zenoh-pico", f"\x60{fixture_place}\x60 @ \x60size_t z_bytes_len(\x60",
         "promises nothing"),
        ("a promise of zenoh-c, which another gate looks up", "\x60zenoh-c" + "/src/x.rs\x60 @ \x60a text\x60", None),
        ("a promise of zenoh, which another gate looks up", "\x60zenoh" + "/src/x.rs\x60 @ \x60a text\x60", None),
        ("a promise of this tree", "\x60crates/x.rs\x60 @ \x60a text\x60", "is no promise of"),
    ):
        expect(f"a pico defect against {what}",
               _with(base, cells={**base.cells, "z_bytes_len 1 typical": "pico-defect " + place("size_t z_bytes_len(", promise)}),
               needle)
    expect("a pico defect that breaks no promise",
           _with(base, cells={**base.cells, "z_bytes_len 1 typical": "pico-defect \x60" + fixture_place
                              + "\x60 @ \x60size_t z_bytes_len(\x60 by t/bytes.rs::bytes_len_cells"}),
           "not in the form of a pico-defect row")

    # A defect a policy switches: the row and the policy name each other, and the default keeps the promise.
    def switched(policies: dict[str, Policy], says: str = "on") -> Inputs:
        row = "pico-defect " + place("size_t z_bytes_len(") + f" switched by \x60told\x60 = \x60{says}\x60"
        return _with(base, cells={**base.cells, "z_bytes_len 1 typical": row}, policies=policies)

    expect("a defect and the policy that switches it", switched({"told": Policy("on", "z_bytes_len 1 typical")}), None, 1)
    expect("a policy that defaults to a judged defect", switched({"told": Policy("off", "z_bytes_len 1 typical")}),
           "the default is the row's")
    expect("a judged defect its policy does not name", switched({"told": Policy("on")}), "names no cell as its defect")
    expect("a defect switched by a policy no one declared", switched({}), "the policy told is not declared")
    expect("a policy whose defect no row judges", _with(base, policies={"told": Policy("on", "z_bytes_len 1 typical")}),
           "no pico-defect row of that key is switched by it")
    mends = {"id": "asks", "abis": ["core", "pico"], "defect": "z_bytes_len 1 typical"}
    plain = {"id": "sends", "abis": ["core", "pico"]}
    told = {"id": "told", "default": "off"}
    read = switches_of({"policies": [told], "caps": {"asks": mends, "sends": plain}})
    if read != {"told": Policy("off"), "asks": Policy("on", "z_bytes_len 1 typical")}:
        failures.append(f"a capability that names a defect is a switch, on where a pico build has it: {read}")
    read = switches_of({"policies": [], "caps": {"asks": {**mends, "default": "off"}}})
    if read != {"asks": Policy("off", "z_bytes_len 1 typical")}:
        failures.append(f"a capability off by default is a switch that is off: {read}")
    try:
        read = switches_of({"policies": [{**told, "id": "asks"}], "caps": {"asks": mends}})
        failures.append(f"a capability of a policy's id is read: {read}")
    except ValueError as err:
        if "asks is a policy and a capability" not in str(err):
            failures.append(f"a capability of a policy's id is refused by another name: {err}")
    expect("a policy of no defect", _with(base, policies={"told": Policy("off")}), None, 1)

    # A default the owner ruled: the ruling and a policy row answer for each other, and the test's file
    # names the policy.
    late = "zp_tick 0 scene-late"

    def ruling(policies: dict[str, Policy], says: str = "on", test: str = "t/told.rs::told_late",
               text: str = "size_t z_bytes_len(") -> Inputs:
        row = f"policy \x60told\x60 = \x60{says}\x60 beside \x60{fixture_place}\x60 @ \x60{text}\x60 by {test}"
        return _with(base, cells={**base.cells, late: row}, policies=policies)

    ruled = {"told": Policy("on", ruled=True)}
    expect("a ruled default and its row", ruling(ruled), None, 1)
    expect("a ruled default no row says", _with(base, policies=ruled), "UNCLASSIFIED: the owner ruled the default of the policy told")
    expect("a row of another value than the ruled default", ruling(ruled, "off"), "is the owner's ruling: the default is the row's")
    expect("a policy row with no ruling", ruling({"told": Policy("on")}), "no ruling of the owner's")
    expect("a policy row of a policy no one declared", ruling({}), "the policy told is not declared")
    expect("a policy row whose test's file does not name the policy", ruling(ruled, test="t/bytes.rs::bytes_len_cells"),
           "does not name both the test bytes_len_cells and told")
    expect("a policy row whose place is gone", ruling(ruled, text="gone("), "is not in " + fixture_place)

    # The contract: each cell of a subject in one clause, each clause with its evidence in order.
    at = f"{CONTRACT}/len.md"
    own_test = f"\x60{PICO_ROOT}tests/len_test" + ".c\x60 @ \x60assert(len == 0)\x60"
    stated = {"protocol": "silent", "documents": f"{header},\n  {own_test}",
              "source": f"\x60{fixture_place}\x60 @ \x60size_t z_bytes_len(\x60", "cells": "\x60z_bytes_len 1 [nt]*\x60"}

    def contract(entries: dict[str, str] = stated, name: str = "len.counts", more: str = "",
                 subjects: str = "Subjects: \x60z_bytes_len\x60\n", **change: dict[str, str]) -> Inputs:
        text = f"# Len\n\n{subjects}\n## {name}\n\nThe length.\n\n" + "".join(f"- {k}: {v}\n" for k, v in entries.items())
        return _with(base, contract={at: text + more}, **change)

    said_of = lambda **entries: contract({**stated, **entries})  # noqa: E731  one word a case below
    twice = "\n## len.again\n\n" + "".join(f"- {k}: {v}\n" for k, v in stated.items())
    expect("a contract that holds every cell of its subject", contract(), None, 1)
    expect("a clause of zenoh's protocol", said_of(protocol="\x60zenoh" + "/src/x.rs\x60 @ \x60a text\x60"), None, 1)
    for what, inputs, needle in (
        ("a cell of a subject in no clause", said_of(cells="\x60z_bytes_len 1 null\x60"),
         "the cell 'z_bytes_len 1 typical' (compared) is of no clause of the contract"),
        ("a cell of a subject in two clauses", contract(more=twice), "is of 2 clauses: len.counts, len.again"),
        ("a new difference of a subject", contract(cells={**base.cells, "z_bytes_len 0 scene-late": "exempt a reason of words"}),
         "the cell 'z_bytes_len 0 scene-late' (exempt) is of no clause"),
        ("a pattern that meets no cell", said_of(cells="\x60z_bytes_len 1 [nt]*\x60, \x60z_bytes_len 2 *\x60"),
         "no cell of the document's subjects is 'z_bytes_len 2 *'"),
        ("a clause that names no cell", said_of(cells="none"), "names no cell, nor says 'not judged"),
        ("a clause without its reason not to be judged", said_of(cells="not judged"), "names no cell, nor says 'not judged"),
        ("a clause that skips a tier", contract({k: v for k, v in stated.items() if k != "protocol"}), "in that order"),
        ("a clause whose tiers are out of order", contract(dict(sorted(stated.items()))), "in that order"),
        ("a clause of an unknown entry", contract({**stated, "class": "compared"}),
         "'class' is stated twice, or is none of"),
        ("a clause stated twice", contract(more=twice.replace("len.again", "len.counts")), "the clause len.counts is stated twice"),
        ("a clause of another document's name", contract(name="put.counts"), "is no name of a clause of this document"),
        ("a tier that cites nothing", said_of(documents="the header says so"), "its documents cites nothing and does not say 'silent'"),
        ("a source that is silent", said_of(source="silent"), "its source cites nothing"),
        ("a document's text that is gone", said_of(documents=header.replace("The length", "The width")), "is not in " + PICO_ROOT + "include/"),
        ("a body cited as a document", said_of(documents=stated["source"]), "is no place of its documents"),
        ("zenoh-pico cited for the protocol", said_of(protocol=header), "is no citation of zenoh, whose protocol it is"),
        ("a document of no subjects", contract(subjects=""), "no line 'Subjects:' names"),
        ("a subject no row has", contract(subjects="Subjects: \x60z_bytes_len\x60, \x60z_string_copy_from_str\x60\n"),
         "z_string_copy_from_str has no row in"),
    ):
        expect(what, inputs, needle)
    both = contract()
    expect("a subject of two documents",
           _with(both, contract={**both.contract, f"{CONTRACT}/two.md": both.contract[at].replace("len.counts", "two.counts")}),
           "z_bytes_len is a subject of " + at + " too")
    classes, _, _ = contract_classes(both.contract, both.cells)
    unjudged, _, _ = contract_classes(said_of(cells="not judged: no scene is written").contract, both.cells)
    if classes != {"len.counts": ["compared", "stronger"]} or unjudged != {"len.counts": [NOT_JUDGED]}:
        failures.append(f"a clause's classes are not its cells' verdicts: {classes}, {unjudged}")

    # A defect of wz's own: at a place of this tree, against a promise or what zenoh-pico does, held by a
    # test under its cell's name.
    def own_defect(test: str = "t/held.rs::ticks", place: str = "crates/x/src/lib.rs", text: str = "fn x() {",
                   promise: str = f"\x60{fixture_place}\x60 @ \x60size_t z_bytes_len(\x60") -> Inputs:
        row = f"wz-defect \x60{place}\x60 @ \x60{text}\x60 against {promise} by {test}"
        return _with(base, cells={**base.cells, late: row})

    expect("a defect of wz's against what zenoh-pico does", own_defect(), None, 1)
    expect("a defect of wz's against a promise", own_defect(promise=header), None, 1)
    expect("a defect of wz's no test holds", own_defect(test="t/bytes.rs::bytes_len_cells"), "in no cell of that name")
    expect("a defect of wz's whose place is repaired", own_defect(text="fn y() {"), "is not in crates/x/src/lib.rs")
    expect("a defect of wz's against nothing said", own_defect(promise="\x60crates/x/src/lib.rs\x60 @ \x60fn x\x60"),
           "is no promise of")

    # The scenes: the one cell of an option's value, and those a function has beside its cells.
    expect("a value of an option in neither table", _with(base, cells=_drop(base.cells, "Z_MODE_LATEST 0 scene")),
           "NEW: Z_MODE_LATEST is a value of z_mode_t", 2)
    expect("a value of an option listed",
           _with(base, cells=_drop(base.cells, "Z_MODE_LATEST 0 scene"),
                 not_compared={**base.not_compared, "Z_MODE_LATEST": NOT_COMPARED_VALUE}), None, 2)
    expect("a value of an option listed and judged",
           _with(base, not_compared={**base.not_compared, "Z_MODE_LATEST": NOT_COMPARED_VALUE}), "TIGHTER: Z_MODE_LATEST")
    expect("a named scene of a value", _with(base, cells={**base.cells, "Z_MODE_LATEST 0 scene-two": "exempt a b c"}),
           "has no cell '0 scene-two'")
    expect("a scene of a compared function",
           _with(base, cells={**base.cells, "zp_tick 0 scene-late": "compared t/bytes.rs::bytes_len_cells"}), None, 1)
    expect("a scene of a listed function compares it no further",
           _with(base, cells={**base.cells, "z_string_copy_from_str 0 scene-late": "exempt a reason of words"}), None, 1)
    expect("a scene of a function without a name", _with(base, cells={**base.cells, "zp_tick 0 scene": "exempt a b c"}),
           "has no cell '0 scene'")
    expect("a scene whose evidence does not name the function",
           _with(base, cells={**base.cells, "z_string_copy_from_str 0 scene-late": "compared t/bytes.rs::bytes_len_cells"}),
           "does not name both")

    # The values of the options' enums, read from the headers' text.
    headers = ["typedef enum { Z_A_ONE = -1, // one\n Z_A_TWO = (1 | 2), _Z_A_OWN = 4, Z_A_DEFAULT = Z_A_ONE } z_a_t;\n"
               "typedef enum z_b_t { Z_B_ONE, Z_B_TWO, } z_b_t;\ntypedef enum { Z_C_ONE } z_c_t;\n",
               "typedef struct { z_b_t mode; } z_held_t;\ntypedef struct z_x_options_t {\n#if X\n  z_a_t a; /* z_c_t */\n"
               "#endif\n  uint8_t *p;\n  z_held_t h;\n} z_x_options_t;\ntypedef struct { z_c_t c; } z_other_t;\n"]
    if option_values(headers) != {"Z_A_ONE": "z_a_t", "Z_A_TWO": "z_a_t", "Z_B_ONE": "z_b_t", "Z_B_TWO": "z_b_t"}:
        failures.append(f"the values of the options' enums are read wrong: {option_values(headers)}")

    # The comments: a paragraph that says the two differ is counted unless it names a cell, and a name is a row's.
    judging = "fn a() {}\n/// Unlike pico, it answers.\n///\n/// A second one.\n"
    naming = "//! zenoh-pico differs here\n//! (cell \x60zp_tick 0 call\x60).\nfn b() {}\n"
    if judging_comments(judging) != [(2, "Unlike pico, it answers.")] or judging_comments(naming):
        failures.append(f"the comments that judge are read wrong: {judging_comments(judging)}, {judging_comments(naming)}")
    if named_findings("t.rs", naming, base.cells) or not named_findings("t.rs", naming, {}):
        failures.append("a cell a comment names is not held to the rows")
    one = {"t.rs": judging_comments(judging)}
    for what, was, now, needle in (("the count stands", one, one, None), ("the count falls", one, {}, None),
                                   ("a comment moves to another source", one, {"u.rs": one["t.rs"]}, None),
                                   ("a comment more", {}, one, "t.rs:2: a comment says")):
        got = comment_findings(was, now)
        if (needle is None and got) or (needle is not None and not any(needle in line for line in got)):
            failures.append(f"--added, {what}: expected {needle or 'no finding'}, got {got}")

    # The tests that hold two answers: under a cell spelled as a literal, whose row judges two, and back.
    scene = "zp_tick 0 scene-late"
    expect("a scene of two answers its test holds under its name",
           _with(base, cells={**base.cells, scene: "stronger t/held.rs::ticks"}), None, 1)
    expect("a scene of two answers its test holds under no name",
           _with(base, cells={**base.cells, scene: "stronger t/bytes.rs::bytes_len_cells"}), "in no cell of that name")
    for what, call, needle in (
        ("a cell with its row", f'JudgedCell::named("{scene}")', None),
        ("a cell broken over lines", f'JudgedCell::named(\n    "{scene}",\n)', None),
        ("a cell with no row", 'JudgedCell::named("zp_tick 0 scene-soon")', "has no such row"),
        ("a cell whose row says one answer", 'JudgedCell::named("Z_MODE_LATEST 0 scene")', "whose row says compared"),
        ("a cell of a computed name", "JudgedCell::named(name)", "does not spell as a literal"),
        ("a comment that writes the call", "// JudgedCell::named(name)", None),
    ):
        got = held_findings("t.rs", f"fn t() {{\n{call}\n}}\n", {**base.cells, scene: "stronger t/held.rs::ticks"})
        if (needle is None and got) or (needle is not None and not (len(got) == 1 and got[0].split(":")[1] == "2" and needle in got[0])):
            failures.append(f"a test that holds two answers in {what}: expected {needle or 'no finding'}, got {got}")
    alone = "#[test]\nfn t() { assert_eq!(run(wz_capi_pico_cdylib()), run(zenoh_pico_shared_library())) }\n"
    for what, text, counted in (
        ("judges the two libraries by itself", alone, True),
        ("judges them through the doors", "use wz_integration_tests::two_libraries::lines_agree;\n" + alone, False),
        ("hands them to the table", alone.replace("run(wz", 'judge("--compare", wz'), False),
        ("names the doors in a comment", "// two_libraries::lines_agree\n" + alone, True),
        ("runs one library", alone.replace("zenoh_pico_shared_library", "wz_capi_pico_cdylib"), False),
        ("is no test", alone.replace("#[test]\n", ""), False),
    ):
        if judges_by_itself(text) != counted:
            failures.append(f"a source that {what} is {'not ' if counted else ''}counted")
    for what, was, now, needle in (("stands", {"t.rs": alone}, {"t.rs": alone}, None), ("moves", {"t.rs": alone}, {"u.rs": alone}, None),
                                   ("goes", {"t.rs": alone}, {}, None), ("comes", {}, {"t.rs": alone}, "t.rs: a test runs")):
        got = bypass_findings(was, now)
        if (needle is None and got) or (needle is not None and not any(needle in line for line in got)):
            failures.append(f"--added, a source that judges by itself {what}: expected {needle or 'no finding'}, got {got}")
    if parameters("z_d", "void z_d(void (*)(void *, void *), void *)") != ["void (*)(void *, void *)", "void *"]:
        failures.append("a function pointer parameter is cut at its own comma")

    # A function wz does not export: one cell, and only an exemption judges it.
    lacking = _with(base, inventory={**base.inventory, "z_lacked": "void z_lacked(int)"}, lacks=frozenset({"z_lacked"}))
    expect("a function wz lacks, with no row", lacking, "MISSING: z_lacked", 1)
    expect("a function wz lacks, its cell exempt",
           _with(lacking, cells={**lacking.cells, "z_lacked 0 missing": "exempt wz has no plane for it"}), None, 1)
    expect("a function wz lacks, its cell said compared",
           _with(lacking, cells={**lacking.cells, "z_lacked 0 missing": "compared t/bytes.rs::bytes_len_cells"}),
           "only an exemption")
    expect("a function wz lacks, a row of a parameter",
           _with(lacking, cells={**lacking.cells, "z_lacked 1 null": "exempt a reason of words"}), "has no cell '1 null'")
    expect("a function wz lacks, listed as not compared",
           _with(lacking, not_compared={**lacking.not_compared, "z_lacked": NOT_COMPARED_VALUE}),
           "missing and not uncompared")

    # The reference as --draw writes it, and the form the check holds it to.
    protos = {"z_put": "void z_put(int)", "z_inline": "int z_inline(void)", "z_gone": "void z_gone(void)",
              "_z_inner": "void _z_inner(void)", "_z_alone": "void _z_alone(void)"}
    drawn = drawn_document(protos, frozenset({"z_put", "_z_inner", "z_gone", "memcpy"}),
                           frozenset({"z_put", "_z_inner", "_z_alone", "mbedtls_x"}), frozenset({"z_put"}),
                           dict(_FIXTURE_VALUES), "p", "release", "t")
    want = {"functions": {"z_put": "void z_put(int)", "_z_inner": "void _z_inner(void)"}, "wz_lacks": ["_z_inner"],
            "header_bodies": ["z_inline"], "unlinkable": ["z_gone"], "unreached": ["_z_alone", "mbedtls_x"]}
    if {key: drawn[key] for key in want} != want or reference_findings(drawn):
        failures.append(f"the drawing: a body an inlined header calls is bound, the rest told apart: {drawn}")
    try:
        drawn_document(protos, frozenset({"z_put", "mbedtls_y"}), frozenset({"z_put", "mbedtls_y"}), frozenset(),
                       dict(_FIXTURE_VALUES), "p", "release", "t")
    except ValueError:
        pass
    else:
        failures.append("the drawing: a reached function no header declares was given no refusal")
    if entry_names(protos) != ["z_gone", "z_inline", "z_put"] or "&_z_" in link_probe(entry_names(protos)) \
            or "&z_put;" not in link_probe(entry_names(protos)):
        failures.append("the link probe takes the address of a reserved name, or not of a writable one")
    for what, broken, needle in (
        ("a key it lacks", {k: v for k, v in drawn.items() if k != "unreached"}, "its keys are not"),
        ("another format", {**drawn, "format": "other"}, "format 'other'"),
        ("no functions", {**drawn, "functions": {}}, "no map of names"),
        ("an unsorted list", {**drawn, "unreached": ["b", "a"]}, "its unreached is no sorted list"),
        ("no values", {k: v for k, v in drawn.items() if k != "option_values"}, "its keys are not"),
        ("a lacked function it does not hold", {**drawn, "wz_lacks": ["z_other"]}, "wz_lacks names z_other"),
    ):
        if not any(needle in line for line in reference_findings(broken)):
            failures.append(f"the reference's form, {what}: expected {needle!r}, got {reference_findings(broken)}")
    before = {**{k: v for k, v in drawn.items() if k != "option_values"}, "version": REFERENCE_BEFORE}
    if reference_findings(before, REFERENCE_BEFORE) or not reference_findings(before):
        failures.append("the version a base may hold is read as this one, or not at all")
    import wz_config

    decl = {"switches": [{"switch": "Z_FEATURE_X", "original": "zenoh-pico", "class": "maps",
                          "anchor": wz_config.PICO_DROP_IN + "cap-x"}],
            "policies": [{"capability": "cap-x", "kind": "bool", "default": "off"}]}
    if (len(held_refusals(decl, {"cap-x"}, frozenset())) != 1 or held_refusals(decl, {"cap-x"}, frozenset({"Z_FEATURE_X"}))
            or held_refusals(decl, set(), frozenset())):
        failures.append("a switch a policy holds is refused off only where the package carries its capability")

    # The list's files.
    group = '# A group.\n\n"{}" = "not compared"\n'.format
    if listed_rows({"n/a.toml": group("z_a"), "n/b.toml": group("z_b")}) != dict.fromkeys(("z_a", "z_b"), NOT_COMPARED_VALUE):
        failures.append("the rows of the list's files are not the rows of the list")
    for what, texts, needle in (
        ("a name two files hold", {"n/a.toml": group("z_a"), "n/b.toml": group("z_a")}, "n/b.toml: z_a is listed in n/a.toml too"),
        ("a file with no row left", {"n/a.toml": group("z_a"), "n/b.toml": "# A group.\n\n"}, "n/b.toml: a group with no function left"),
    ):
        try:
            got = str(listed_rows(texts))
        except ValueError as err:
            got = str(err)
        if needle not in got:
            failures.append(f"the list's files, {what}: expected {needle!r}, got {got!r}")

    # The cause of a line the list gains (--added).
    listed = {"z_old": NOT_COMPARED_VALUE}
    grown = {**listed, "z_new": NOT_COMPARED_VALUE}
    was, now = {"z_old", "z_compared"}, {"z_old", "z_compared", "z_new"}
    for what, args, needle in (
        ("a list that gains nothing", (listed, listed, was, was, set()), None),
        ("a line taken out", (grown, listed, was, was, set()), None),
        ("a base with no list", (None, grown, was, was, set()), None),
        ("a line the drawn list gained", (listed, grown, was, now, set()), None),
        ("a line the base's drawn list has", (listed, grown, now, now, set()), "z_new: a line the range adds for a function the base's"),
        ("a line its own drawn list lacks", (listed, grown, was, was, set()), "its own drawn list does not have"),
        ("a line where the head draws nothing", (listed, grown, was, None, set()), "its own drawn list does not have"),
        ("a base that draws nothing, a line the head draws", (listed, grown, None, now, set()), None),
        ("a compared function listed again while the drawing gained it",
         (listed, {**listed, "z_compared": NOT_COMPARED_VALUE}, None, now, {"z_compared"}), "takes the comparison away"),
    ):
        got = added_findings(*args)
        if (needle is None and got) or (needle is not None and not any(needle in line for line in got)):
            failures.append(f"--added, {what}: expected {needle or 'no finding'}, got {got}")

    # The record of an answer that parts from zenoh-pico's, or comes back to it (--added).
    same, stronger, defect, exempt = ("compared a::b", "stronger a::b", "pico-defect `p` @ `t` against x by a::b",
                                      "exempt it is not reachable")
    policy, own = "policy `p` = `on` beside `p` @ `t` by a::b", "wz-defect `c` @ `t` against x by a::b"
    for what, was, now, recorded, red in (
        ("an answer that parts", same, stronger, False, True),
        ("an answer judged zenoh-pico's defect", same, defect, False, True),
        ("an answer the owner ruled apart", same, policy, False, True),
        ("an answer found to be wz's defect", same, own, False, True),
        ("wz's defect repaired", own, same, False, True),
        ("an answer that comes back", defect, same, False, True),
        ("one that comes back from stronger", stronger, same, False, True),
        ("an answer that parts, recorded", same, defect, True, False),
        ("a verdict that stands under another test", same, "compared a::c", False, False),
        ("two answers judged the other way", stronger, defect, False, False),
        ("a cell judged for the first time", exempt, stronger, False, False),
    ):
        got = parted_findings({"z_put 0 call": was, "z_old 0 call": same}, {"z_put 0 call": now, "z_new 0 call": defect}, recorded)
        if red != any("z_put 0 call" in line for line in got) or len(got) != int(red):
            failures.append(f"--added, {what}: expected {'one finding' if red else 'none'}, got {got}")
    for what, moved, pending, want in (
        ("no record", False, {}, False),
        ("the register a landing files into", True, {}, True),
        ("a record that names no family", False, {"r": 'change = "meaning"\n'}, True),
        ("a record of the pico family", False, {"r": 'family = "capi-pico"\n'}, True),
        ("a record of the other family alone", False, {"r": 'family = "capi-c"\n'}, False),
    ):
        if records_pico(moved, pending) != want:
            failures.append(f"--added, the range's records, {what}: expected {want}")
    failures += _range_selftest(same, stronger)

    # The mutations of the real tables the check must turn red: one line taken out of the list,
    # one export added to the inventory, and one function said to be lacked by wz.
    try:
        real, found = load(ROOT, None)
    except (OSError, ValueError) as err:
        real, found = None, [str(err)]
    if found or real is None:
        failures.append(f"the tree's reference and tables do not load: {found[0]}")
    else:
        read = tree_reader(ROOT)
        with tempfile.TemporaryDirectory(prefix="pico-differential-") as tmp:
            beside = pathlib.Path(tmp) / "tree"
            (beside / PICO_PIN).parent.mkdir(parents=True)
            (pathlib.Path(tmp) / "held").mkdir()
            for at in ("held/api.h", "outside"):
                (pathlib.Path(tmp) / at).write_text("a text", encoding="utf-8")
            (beside / PICO_PIN).symlink_to(pathlib.Path(tmp) / "held", target_is_directory=True)
            there = tree_reader(beside)
            if there(PICO_ROOT + "api.h") != "a text":
                failures.append("a file of zenoh-pico was not read where its place is a link to another checkout's")
            for gone in ("../outside", PICO_ROOT + "../outside"):
                if there(gone) is not None:
                    failures.append(f"the path {gone}, which leaves the tree, was read")
        _, moved = load(ROOT, lambda _root: "0" * 40)
        if not any("draw it again at the pin" in line for line in moved):
            failures.append("a reference drawn at another pin than the tree's did not turn the check red")
        before, not_compared = check(real, read)
        if not_compared != len(real.not_compared) and not before:
            failures.append("the tree's number differs from its list while the check is clean")
        for gone in [sorted(set(real.not_compared) & set(drawn))[0] for drawn in (real.inventory, real.values)
                     if set(real.not_compared) & set(drawn)]:
            after, _ = check(_with(real, not_compared=_drop(real.not_compared, gone)), read)
            if f"NEW: {gone} is " not in "\n".join(after) or len(after) <= len(before):
                failures.append(f"a line taken out of {NOT_COMPARED} ({gone}) did not turn the check red")
        added, _ = check(_with(real, inventory={**real.inventory, "z_selftest_export": "void z_selftest_export(void)"}), read)
        if "NEW: z_selftest_export" not in "\n".join(added):
            failures.append("an export added to the inventory did not turn the check red")
        held = next(fn for fn in sorted(real.inventory) if fn not in real.lacks)
        lacked, _ = check(_with(real, lacks=real.lacks | {held}), read)
        if not any(held in line for line in lacked if line not in before):
            failures.append(f"a function wz is said not to export ({held}) did not turn the check red")
        # The real list as HEAD's, a base that lacked one of its lines: red unless the base's
        # drawn list lacked the function too.
        if real.not_compared:
            gone = sorted(real.not_compared)[0]
            base_list, drawn_now = _drop(real.not_compared, gone), {*real.inventory, *real.values}
            if not added_findings(base_list, real.not_compared, drawn_now, drawn_now, set()):
                failures.append(f"a line ({gone}) the base's drawn list already had did not turn --added red")
            if added_findings(base_list, real.not_compared, drawn_now - {gone}, drawn_now, set()):
                failures.append(f"a line ({gone}) the drawn list gained turned --added red")
            if not added_findings(base_list, real.not_compared, drawn_now - {gone}, drawn_now, {gone}):
                failures.append(f"a line ({gone}) the base compares did not turn --added red")

    failures.extend(_runner_selftest())
    for line in failures:
        print(f"capi-pico-differential selftest: FAIL: {line}")
    if failures:
        return 1
    print("capi-pico-differential selftest: OK")
    return 0


#: The functions whose program the runner's selftest writes from the tree: one of each kind of
#: parameter the runner makes, one whose live values only a session makes, one whose argument
#: aliases another, one that returns a pointer that is no loan, and those of a session, of what one
#: declares and of a closure; then one of each kind the machine answers.
_RUNNER_FUNCTIONS = ("z_keyexpr_is_canon", "z_reply_err_loan", "z_bytes_get_contiguous_view",
                     "z_entity_global_id_new", "z_string_copy_from_str", "z_slice_copy_from_buf",
                     "z_reply_err_take_from_loaned", "z_string_data", "zp_config_insert", "zp_config_get",
                     "z_put_options_default", "z_config_drop", "z_config_loan_mut", "z_config_move",
                     "z_open", "z_close", "z_declare_subscriber", "z_liveliness_declare_subscriber",
                     "z_condvar_loan", "z_condvar_wait", "z_condvar_wait_until", "z_task_init", "z_mutex_lock", "_z_sync_group_notifier_drop", "_z_ring_mt_push",
                     "_z_rc_decrease_strong", "z_closure_zid", "z_closure_zid_call", "z_closure_zid_move",
                     "z_bytes_from_buf", "z_closure_reply_call", "z_query_consolidation_none", "z_link_src",
                     "z_sample_timestamp", "z_sample_kind", "z_publisher_id", "z_session_id", "z_hello_locators",
                     "z_keyexpr_canonize", "z_keyexpr_canonize_null_terminated", "z_encoding_clone",
                     "z_timestamp_new", "z_whatami_to_view_string",
                     "z_clock_now", "z_time_elapsed_s", "zp_clock_elapsed_ms_since", "z_clock_advance_us",
                     "z_sleep_ms", "z_sleep_s", "z_random_u16", "z_random_fill", "z_malloc", "z_realloc", "z_free",
                     "z_time_now_as_str")


def _range_selftest(same: str, stronger: str) -> list[str]:
    """What `--added` answers of a range as git holds it: a cell parts, then a record says so, then the
    register takes the record's place."""
    failures: list[str] = []
    row = '# The cells.\n\n"z_put 0 call" = "{}"\n'.format
    # git asks the environment for a repository first, which a commit hook's names the committer's by.
    saved = {name: os.environ.pop(name) for name in list(os.environ) if name.startswith("GIT_")}
    try:
        with tempfile.TemporaryDirectory(prefix="pico-differential-range-") as tmp:
            root = pathlib.Path(tmp)

            def commit(files: dict[str, str | None]) -> None:
                for path, text in files.items():
                    at = root / path
                    at.parent.mkdir(parents=True, exist_ok=True)
                    if text is None:
                        at.unlink()
                    else:
                        at.write_text(text, encoding="utf-8")
                for args in (("add", "-A"), ("commit", "-q", "-m", "a step")):
                    _git(root, "-c", "user.name=s", "-c", "user.email=s@invalid", "-c", "core.hooksPath=/dev/null",
                         "-c", "commit.gpgsign=false", *args)

            _git(root, "init", "-q")
            record = f"{PENDING_RECORDS}/parts.toml"
            commit({CELLS: row(same), REGISTER: "revision = 1\n"})
            commit({CELLS: row(stronger)})
            commit({record: 'change = "meaning"\n'})
            commit({record: None, REGISTER: "revision = 2\n"})
            one = '# A group.\n\n"z_a" = "not compared"\n'
            commit({NOT_COMPARED_BEFORE: one + '"z_b" = "not compared"\n'})
            commit({NOT_COMPARED_BEFORE: None, f"{NOT_COMPARED}/a.toml": one, f"{NOT_COMPARED}/b.toml": one.replace("z_a", "z_b")})
            commit({f"{NOT_COMPARED}/a.toml": None, f"{NOT_COMPARED}/b.toml": None})
            commit({f"{NOT_COMPARED}/a.toml": one})
            for what, range_, want, needle in (
                ("an answer that parts", "HEAD~7..HEAD~6", 1, "z_put 0 call: `compared` at the base"),
                ("one a record says", "HEAD~7..HEAD~5", 0, ""),
                ("one the register says", "HEAD~7..HEAD~4", 0, ""),
                ("the list parted into files", "HEAD~3..HEAD~2", 0, "adds 0 line(s)"),
                ("the last of its files taken out", "HEAD~2..HEAD~1", 0, "adds 0 line(s)"),
                ("a line where the base's list is empty", "HEAD~1..HEAD", 1, "z_a: a line the range adds"),
            ):
                said = io.StringIO()
                with contextlib.redirect_stdout(said):
                    got = run_added(root, range_)
                if got != want or needle not in said.getvalue():
                    failures.append(f"--added over a range, {what}: ended {got}, expected {want}: {said.getvalue()!r}")
    finally:
        os.environ.update(saved)
    return failures


def _runner_selftest() -> list[str]:
    failures = []
    own = f"{_P}\terr-null=-127\terr-invalid=-75\n"

    def run(*cells: tuple[str, str]) -> str:
        return own + "".join(f"{key}\t{field}\n" for key, field in cells) + f"{_P}\tcells={len({k for k, _ in cells})}\n"

    k = "z_f 1 null"
    ctor = "z_closure_zid 1 null"
    for what, ref, wz, rows, needle in (
        ("equal records and no row", run((k, "rc=0")), run((k, "rc=0")), {}, None),
        ("records that differ and no row", run((k, "signal=11")), run((k, "rc=-127")), {}, None),
        ("a compared row whose records are equal", run((k, "rc=0")), run((k, "rc=0")), {k: "compared t::x"}, None),
        ("a compared row whose records differ", run((k, "rc=0")), run((k, "rc=-1")), {k: "compared t::x"},
         "its row says compared"),
        ("two arms that were stopped", run((k, STOPPED)), run((k, STOPPED)), {k: "compared t::x"}, "not measured"),
        ("two arms that were stopped and no row", run((k, STOPPED)), run((k, STOPPED)), {}, "not measured"),
        ("a defect of zenoh-pico's wz was stopped in", run((k, "rc=0")), run((k, STOPPED)), {k: "pico-defect x"}, "not measured"),
        ("two worlds that were not made", run((k, "harness=no-reply 2")), run((k, "harness=no-reply 2")), {k: "compared t::x"},
         "its world was not made: harness=no-reply 2"),
        ("a call zenoh-pico alone never returns from", run((k, STOPPED)), run((k, "rc=-127")), {k: "stronger t::x"}, None),
        ("a policy row whose records are equal", run((k, "rc=0")), run((k, "rc=0")), {k: "policy x"}, "the row is stale"),
        ("a repaired defect of wz's", run((k, "rc=0")), run((k, "rc=0")), {k: "wz-defect x"}, "the row is stale"),
        ("a pico-defect row whose records are equal", run((k, "rc=0")), run((k, "rc=0")), {k: "pico-defect x"},
         "the row is stale"),
        ("a stronger row wz holds", run((k, "signal=11")), run((k, "rc=-127"), (k, "a1.check=0")), {k: "stronger t::x"}, None),
        ("a stronger row with the code of another class", run((k, "signal=11")), run((k, "rc=-75")),
         {k: "stronger t::x"}, "rc=-75, not -127"),
        ("a stronger row wz crashes in", run((k, "signal=11")), run((k, "signal=11")), {k: "stronger t::x"},
         "by a signal"),
        ("a stronger row whose target is not the gravestone", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a1.check=1")), {k: "stronger t::x"}, "a1.check is not the gravestone"),
        ("a stronger row whose plain out value was written", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.untouched=0")), {k: "stronger t::x"}, "a plain out parameter was written"),
        ("a stronger row whose plain out value stood", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.untouched=1")), {k: "stronger t::x"}, None),
        ("a stronger row of a value zenoh-pico's own refusal half wrote", run((k, "rc=-76"), (k, "a2.untouched=0")),
         run((k, "rc=-76"), (k, "a2.untouched=1")), {k: "stronger t::x"}, None),
        ("a stronger row of such a value answered with another code", run((k, "rc=-76"), (k, "a2.untouched=0")),
         run((k, "rc=-127"), (k, "a2.untouched=1")), {k: "stronger t::x"}, "rc=-127, not -76"),
        ("a stronger row of such a value wz wrote as well", run((k, "rc=-76"), (k, "a2.untouched=0")),
         run((k, "rc=-76"), (k, "a2.untouched=0")), {k: "stronger t::x"}, "a plain out parameter was written"),
        ("a stronger row of a refusal that wrote nothing", run((k, "rc=-76"), (k, "a2.untouched=1")),
         run((k, "rc=-76"), (k, "a2.untouched=1")), {k: "stronger t::x"}, "rc=-76, not -127"),
        ("a stronger row of a value zenoh-pico read", run((k, "rc=0"), (k, "a2.untouched=0")),
         run((k, "rc=0"), (k, "a2.untouched=1")), {k: "stronger t::x"}, "rc=0, not -127"),
        ("a stronger row whose view was emptied", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.untouched=0"), (k, "a2.empty=1")), {k: "stronger t::x"}, None),
        ("a stronger row whose view was left as the program had it", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.untouched=1"), (k, "a2.empty=0")), {k: "stronger t::x"},
         "a refused view was not left empty"),
        ("a stronger row of a call of no code whose view was emptied", run((k, "signal=11")),
         run((k, "ret=void"), (k, "a2.untouched=0"), (k, "a2.empty=1")), {k: "stronger t::x"}, None),
        ("a stronger row whose view is empty and plain out value written", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.empty=1"), (k, "a3.untouched=0")), {k: "stronger t::x"},
         "a3.untouched: a plain out parameter was written"),
        ("a stronger row whose moved value was consumed", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.left=0"), (k, "a2.dropped=1")), {k: "stronger t::x"}, None),
        ("a stronger row whose moved value was left with the program", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.left=1")), {k: "stronger t::x"}, "a2.left: a moved value was not consumed"),
        ("a stronger row whose moved closure was never let go of", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a2.left=0"), (k, "a2.dropped=0")), {k: "stronger t::x"},
         "a2.dropped: a moved value was not consumed"),
        ("a stronger row whose taken buffer's deleter never ran", run((k, "signal=11")),
         run((k, "rc=-127"), (k, "a5.dropped=0")), {k: "stronger t::x"}, "a5.dropped: a moved value was not consumed"),
        ("a stronger row of a closure not made, its context kept", run((ctor, "signal=11")),
         run((ctor, "rc=-127"), (ctor, "a4.dropped=0")), {ctor: "stronger t::x"}, None),
        ("a stronger row of a closure not made, its context let go of", run((ctor, "signal=11")),
         run((ctor, "rc=-127"), (ctor, "a4.dropped=1")), {ctor: "stronger t::x"}, "was let go of"),
        ("a stronger row of a call that answers no code and took nothing", run((k, "signal=11")),
         run((k, "ret=void"), (k, "a2.left=1")), {k: "stronger t::x"}, None),
        ("a reference that did not run whole", own + f"{k}\trc=0\n", run((k, "rc=0")), {}, "did not run whole"),
        ("a cell the wz arm did not record", run((k, "rc=0")), own + f"{_P}\tcells=1\n", {}, "recorded nothing"),
        ("a cell only the wz arm recorded", run((k, "rc=0")), run((k, "rc=0"), ("z_g 0 call", "rc=0")), {},
         "the reference did not"),
        ("an unmade cell read otherwise", run((k, "unmade=x")), run((k, "unmade=y")), {}, "an unmade cell"),
    ):
        told, failed = compare(ref, wz, rows)
        if (needle is None and failed) or (needle is not None and not any(needle in line for line in failed)):
            failures.append(f"--compare, {what}: expected {needle or 'no failure'}, got {failed}")
        if not told or "cell(s):" not in told[-1]:
            failures.append(f"--compare, {what}: no count of the cells was told")

    try:
        real, found = load(ROOT, None)
    except (OSError, ValueError) as err:
        found = [str(err)]
    if found:
        return failures + [f"the tree's reference and tables do not load for the runner: {found[0]}"]
    cells, _ = cells_of(real)
    # Without the tree's rows, so an exemption row does not leave out a cell this asks about.
    enums = enum_members(["typedef enum { A, B } z_e_t;\n"
                          "typedef struct { z_e_t mode; } z_held_t;\n"
                          "typedef struct {\n    int32_t n;\n    z_held_t held;\n#if Z_FEATURE_X == 1\n    z_e_t late;\n"
                          "#endif\n} z_subscriber_options_t;\n"])
    reached = [member for member, _ in enums.get("z_subscriber_options_t", [])]
    if reached != ["held.mode", "late"]:
        failures.append(f"the members of an enum's type, held, under a condition: got {reached}")
    enums |= enumerators(["typedef enum z_whatami_t { Z_ONE = 0x01, Z_FOUR = 0x04, } z_whatami_t;\n"])
    text = program(_with(real, cells={}), list(_RUNNER_FUNCTIONS), enums)
    keys = [f"{fn} {cell}" for fn in _RUNNER_FUNCTIONS for cell in cells[fn]]
    missing = [key for key in keys if f'{{"{key}", ' not in text]
    if missing:
        failures.append(f"--program: cells with no entry in the program's table: {missing[:3]}")
    for needle, what in (
        ('z_keyexpr_is_canon(NULL, (size_t)14)', "a NULL text is given the typical length"),
        ('"z_keyexpr_is_canon 2 max", "unmade", "' + PAST_BUFFER, "a length past its buffer is not run"),
        ('z_slice_copy_from_buf(&a1, (const uint8_t *)"live-bytes", (size_t)0)', "a length of zero is run"),
        ('z_string_copy_from_str(&a1, "")', "the empty text is a cell"),
        ('"_z_sync_group_notifier_drop 1 live", "unmade", "zenoh-pico\'s own library alone makes one', "a value no call makes is unmade, and says why"),
        ("z_condvar_init(&o1);", "a condvar is made by the call that makes one"),
        (_P + "_wakes(z_condvar_loan_mut(&o1), z_mutex_loan_mut(&o2));", "a wait has a thread that ends it"),
        (_P + '_say("z_condvar_wait_until 1 loan-of-gravestone", "with", "2:typical 3:typical");\n    z_result_t ' + _P + "_r = ",
         "a wait whose deadline is past ends by it alone, with no thread to race"),
        ('"z_condvar_wait 2 live-empty", "unmade", "' + UNHELD, "a wait on a mutex nobody holds is not run"),
        ('"z_mutex_lock 1 live-empty", "unmade", "' + RELOCKED, "a lock that never returns is not run"),
        ("_z_ring_mt_push(&" + _P + "_elements[0], &a2, " + _P + "_frees)", "a queue is handed as the context of its calls"),
        ("_z_rc_decrease_strong(&a1)", "a count is handed by its place"),
        (_P + '_reply_err(&o1, "live");', "an error reply is made of the one a peer sends"),
        ("z_closure_zid(&a1, " + _P + "_on_closure_zid, " + _P + "_dropped, &" + _P + "_counts[4])",
         "a closure is made of the counting functions and a context"),
        (_P + '_counted("z_closure_zid 4 null", "a4", 0);', "a closure of no context counts in no parameter's counter"),
        ('z_closure_zid_call(z_closure_zid_loan(&a1), NULL);', "a closure that was made is read by a call"),
        ("z_bytes_from_buf(&a1, a2, (size_t)10, " + _P + "_deleted, &" + _P + "_counts[5])",
         "a buffer is given with its length and a counting deleter"),
        (_P + '_reply(&o2, "demo/example/a", "", 0);', "a reply of no payload is made"),
        ("z_bytes_from_buf(&a1, a2, (size_t)(SIZE_MAX), ", "a length a call only keeps is asked past its buffer"),
        ('"z_query_consolidation_none 0 call", "ret.mode", (&' + _P + '_r)->mode', "a value a call of no parameter returns is read"),
        ('_unported("z_link_src 2 junk", "a2.data"', "an address of the cell's own link is read without its port"),
        ('"z_sample_timestamp 1 typical", "ret", ' + _P + '_p == NULL ? "null" : "non-null"',
         "a value the callee may lack is placed as lent or not"),
        ('"z_sample_kind 1 typical", "ret", (long long)', "a returned enumerator is its number"),
        ('char a1[] = "demo/example/a";', "a text the call may write lies in memory it may write"),
        ("size_t a2;\n    a2 = 14;", "a length the call writes back is the text's"),
        ('"a1.text", a1, a2);', "a canonized text is read by the length written back"),
        ('"a1.text", a1, strlen(a1));', "a canonized text of no length is read to its end"),
        ('z_encoding_from_str(&o2, "text/plain;live");', "an encoding is made of a name and a schema"),
        ('"a1.timed", z_timestamp_ntp64_time(&a1) != 0);', "a time a clock gave is read as given or not"),
        ("z_whatami_to_view_string(Z_FOUR, &a2)", "a call is made of each enumerator"),
        ("z_whatami_to_view_string((z_whatami_t)(a1_least - 1), &a2)", "a value below every enumerator is asked"),
        ("z_whatami_to_view_string((z_whatami_t)(a1_greatest + 1), &a2)", "a value past every enumerator is asked"),
        ('"z_publisher_id 1 typical", "ret.numbered", z_entity_global_id_eid(', "an entity's id is read for having a number"),
        ('"z_publisher_id 1 typical", "ret.zid"', "and for the session it is of"),
        ('"z_session_id 1 typical", "ret.eid"', "an id that is no entity's is read by its two parts"),
        ('_strings("z_hello_locators 2 junk", "a2"', "an array of strings is read whole"),
        ('"z_string_data 1 typical", "ret", "inside-arg1"', "a returned pointer is placed against the arguments"),
        ('"z_reply_err_loan 1 gravestone", "ret", ' + _P + '_p == NULL ? "null" : "non-null"',
         "a returned loan is placed as null or not, never against the arguments"),
        ('z_bytes_empty(&o1)', "the empty payload is made for the contiguous view"),
        ('    ' + _P + '_int("z_bytes_get_contiguous_view 1 typical", "a2.empty", ',
         "a view is read for being empty whatever the call answers"),
        ('"z_clock_now 0 call", "ret", before <= said && said <= after ? "now"', "a clock is read between two readings of the system's"),
        ("ret >= (before - since) / 1000000000 && ret <= (after - since) / 1000000000",
         "the time since a reading is held between what the system's clock says before and after"),
        ("zp_clock_elapsed_ms_since(&at, NULL)", "the time between two readings is asked of a null one"),
        ("z_clock_advance_us(&at, ULONG_MAX - 1);", "a clock is moved by the longest durations"),
        ('"z_sleep_s 1 max", "unmade", "' + PAST_RUN, "a sleep that ends in no run is not run"),
        ("z_sleep_s(2);", "a sleep of seconds lets its cell end"),
        ("slept + 2000000 >= 42 * 1000000ULL", "a sleep is as long as it was asked, but for the two milliseconds"),
        ("varies |= z_random_u16() != first;", "a random number is asked until it differs"),
        ('"z_random_fill 2 max", "unmade", "' + PAST_BUFFER, "a fill past its buffer is not run"),
        ("z_random_fill(NULL, 42);", "a fill of a null buffer is asked bytes"),
        ("void *p = z_realloc(NULL, asked);", "a reallocation of nothing is one"),
        ('"z_realloc 2 max", "a1.kept"', "a refused reallocation leaves the old block"),
        ("z_free(z_malloc(8));", "what is let go of was allocated"),
        ("z_time_now_as_str(NULL, 42);", "the text of the time is asked into no buffer"),
        ('"z_time_now_as_str 2 one", "a1.ended"', "a buffer the time does not fit is read for its end alone"),
        ('z_reply_err_take_from_loaned(&a1, z_reply_err_loan_mut(&a1))',
         "an aliased argument is the loan of the object the other argument of its type holds"),
        ('"z_entity_global_id_new 1 valid", "a1.untouched"', "an out value is read for being untouched"),
        ('"z_string_copy_from_str 1 gravestone", "a1.check"', "an owned target's check is recorded"),
        ('zp_config_insert(z_config_loan_mut(&o1), (uint8_t)(Z_CONFIG_LISTEN_KEY), "demo/example/a")',
         "a config's key is typically one a config has"),
        ('_config("zp_config_insert 3 typical", "a1", z_config_loan(&o1))', "a loaned value a call may write is read after it"),
        ('"zp_config_get 2 typical", "ret", ' + _P + '_p == NULL ? "null" : ' + _P + '_p', "a returned text is read"),
        ("memset(&a1, 0xff, sizeof a1);", "an options struct of members out of their range"),
        ("z_put_options_default(&a1);\n    z_put_options_default(&a1);", "an options struct holding its defaults"),
        ("__builtin_clear_padding(&a1);", "the padding of an options struct is not compared"),
        ('z_config_drop(NULL);\n    ' + _P + '_say("z_config_drop 1 null", "ret", "void");',
         "a call that returns nothing says it returned"),
        (f"{_P}_dials(&o2)", "the config a session is opened with names the cell's own peer"),
        ('z_internal_session_check(&o1)) {\n        ' + _P + '_int("z_close 1 loan-of-gravestone"',
         "a session that holds nothing is read by no reader"),
        (_P + '_counted("z_declare_subscriber 4 live", "a4", 4);', "the drops of a moved closure are recorded"),
        ('_key("z_declare_subscriber 2 gravestone", "a2.key"', "the key of what was declared is read"),
        (f"a5.held.mode = {PAST_ENUM};", "a member of an enum's type is put out of its range"),
        ("#if (Z_FEATURE_X == 1)\na5.late = " + str(PAST_ENUM) + ";\n#endif", "a member a build may lack is under its condition"),
        (f"{_P}_runs[i].pid = {_P}_runs[i].file == NULL ? -1 : fork();", "each cell runs in a child"),
        (f"begun < n && going < {CELLS_AT_ONCE}", "cells run at once, up to a bound"),
        ("if (recv(given, ", "the peer is told what to say at every asking"),
        (".said[1] = sn++;", "each frame the peer says has a number of its own"),
        ("0x7c, rid++, 0x00}", "each query the peer asks has a number of its own"),
        (f"if (told != {NONE_CAME}) {_P}_no_world(\"no-hello\", told);", "a node is scouted again until it answers"),
        (f"if (read(answered[0], &one, 1) != 1) {_P}_no_world(\"no-node\", 0);", "a node is scouted again once it has answered"),
        (f"signal(SIGALRM, {_P}_ends_unheard);", "a Hello never taken is told apart from a Scout never answered"),
        (f"{_P}_say_rid({_P}_tells.rids[at]);", "an answer names the request by its whole id"),
        (f"{_P}_running = {_P}_cells[i].key;", "a world that was not made is told of its cell"),
        (f'"{_P}\\tcells=%zu\\n"', "the program counts its cells"),
    ):
        if needle not in text:
            failures.append(f"--program: {what}: {needle!r} is not in the program")
    for needle, what in (
        ('"z_publisher_id 1 typical", "ret.eid"', "the number of an entity's id is read, which each library gives its own way"),
        ('_config("z_config_loan_mut 1 junk"', "the loan of an uninitialised value is read"),
        ('"z_config_move 1 junk", "a1.check"', "an uninitialised value a function only points into is read"),
        ('"z_bytes_from_buf 3 max", "a1.data"', "the bytes of a length past its buffer are read"),
        ('"z_keyexpr_canonize 2 null", "a1.text"', "a text is read by a length the call was not told"),
        ('"z_liveliness_declare_subscriber 2 gravestone", "a2.key"', "a key zenoh-pico does not find is read"),
        (_P + '_counted_now("z_task_init 1 null", "a4", 4);', "a drop is owed of a context the call keeps none of"),
    ):
        if needle in text:
            failures.append(f"--program: {what}: {needle!r} is in the program")
    first = keys[0]
    skipped = program(_with(real, cells={**real.cells, first: "exempt a reason of words"}), list(_RUNNER_FUNCTIONS))
    if f'{_P}_say("{first}", "skipped", "exempt");' not in skipped:
        failures.append("--program: a cell an exemption row names is run")
    return failures


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--selftest", action="store_true")
    mode.add_argument("--added", metavar="BASE..HEAD")
    mode.add_argument("--draw", metavar="TREE")
    mode.add_argument("--drawn", metavar="TREE")
    mode.add_argument("--program", nargs="+", metavar=("OUT", "FUNCTION"))
    mode.add_argument("--compare", nargs=2, metavar=("REFERENCE", "WZ"))
    args = parser.parse_args(argv)
    if args.added is not None:
        return run_added(ROOT, args.added)
    if args.draw is not None or args.drawn is not None:
        return run_draw(args.drawn or args.draw, judge=args.drawn is not None)
    if args.program is not None:
        if len(args.program) < 2:
            parser.error("--program takes the file to write and one function at least")
        return run_program(ROOT, args.program[0], args.program[1:])
    if args.compare is not None:
        return run_compare(ROOT, *args.compare)
    return selftest() if args.selftest else run_check(ROOT)


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
