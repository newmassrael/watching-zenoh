#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4969 (no register item) -- the numbers of each C ABI of the repository, kept in one register a
family and written into the files that state them by this program alone.

Design: docs/design/abi-revision-at-landing.md. The revision, the major and the rows of a family
(the id of each pico capability, the revision each wz-capi-c function arrived at) are facts of the
order in which changes reach main, which only the landing queue knows, so a lane never writes one.
A lane declares its change in a pending record; the landing numbers it into its family's register;
every file that states a number is generated from the register.

    abi_register.py generate     write the generated files from the registers and the pending
                                 records, each record numbered as a landing on this tree would
                                 number it: what a verification tree runs before its lanes
    abi_register.py file         file the pending records as a landing does (section Filing):
                                 the bx action `abi-file` runs it through scripts/abi-file.sh
    abi_register.py --pending    print the names of the checkout's pending records, one a line:
                                 scripts/abi-file.sh asks it before it needs any tool
    abi_register.py --generated  print the path of each generated file of every family, one a line:
                                 what scripts/abi-file.sh holds the tree to after a filing
    abi_register.py --check [S]  the registers, the pending records, the generated files, the
                                 catalogs and the tokens (section Check), of the checkout, or of
                                 the index (S ':', the pre-commit hook) or a commit (S '<rev>:');
                                 reads no compiler
    abi_register.py --added A..B the findings of --check on the commit B that the commit A, what B
                                 grew from, has not, and its additions that add no name, which the
                                 landing would not file: what the change between them brings, judged
                                 before it is submitted (scripts/lib/land_preflight.py)
    abi_register.py --landed S   refuse a commit (S '<rev>:') that holds a pending record: main
                                 never does, because the landing filed them (pre-push gate 1b)
    abi_register.py --shown [S]  print, as JSON by family, what each revision says to a reader
                                 (shown_summary: its last correction's words, else its own), of
                                 the checkout or of the index or a commit (S as for --check): the
                                 one reading a text outside this repository takes them by
    abi_register.py --landed-before
                                 print the last landing HEAD holds before itself, or `NO_LANDING`:
                                 what a gate that is given a base by name is given in run-ci.sh
    abi_register.py --selftest   every rule on fixture trees, and two landings on a temporary
                                 git repository

## The families

FAMILIES names each C ABI whose numbers a register holds, and for each: its register, the kind of
its rows, its catalog (what a lane edits, read with no compiler), its generated files and the
directories its token may stand in.

  capi-pico  docs/abi/capi-pico/register.toml. Rows: [[capability]], each numbered by an id. The
             catalog is the [[capability]] rows of deploy/wz-config.toml whose abis hold "pico".
             Generated: zext/revision.h, revision_generated.rs and capabilities_generated.rs. Its
             baselines are written at filing by capi_abi_baseline_gate.py --write.
  capi-c     docs/abi/capi-c/register.toml. Rows: [[symbol]], each a wz_capi_c_* function with the
             revision that brought it. The catalog is the functions
             crates/wz-capi-c/include/wz_capi_c.h declares with the prefix its include guard names
             (capi_c_wz_door_header.declared); that the built library exports exactly these is
             capi_c_abi_pin.py's, a lane's, which reads the library with nm and asks its revision.
             Generated: wz_capi_c_revision.h and crates/wz-capi-c/src/revision_generated.rs. It
             has no baselines.

The other C libraries keep their own pins (section 11 of the design says why): wz-capi-dissect
(capi_abi_pin.py) and wz-capi-replay (capi_replay_abi_pin.py), whose tables a port in
tools/wz-verify reads too; wz-capi-pico-lib and wz-capi-pico-ext are forms of the pico ABI.

## The register

docs/abi/<family>/register.toml, in the one form render_register writes:

    family = "<family>"
    released_majors = [<major>, ...]     the majors recorded as released, ascending

    [[revision]]                         one row a revision, from 1, one by one
    revision = <n>
    major = <m>                          the row before's, or one more; 1 at the first
    records = ["<name>", ...]            optional: the pending records it was filed from
    summary = '''...'''                  what the revision added or changed

    [[correction]]                       optional: one row a correction, appended (Corrections)
    revision = <n>                       the filed revision whose words it corrects
    records = ["<name>", ...]            optional: the pending record it was filed from
    summary = '''...'''                  optional: the words a reader is told in place of the
                                         revision's; with none it only names the revision
    reason = '''...'''                   why
    approved_by = "..."                  who approved it, on one line

    [[capability]]                       capi-pico: one row an id ever given, ascending
    id = <id>
    name = "<catalog id>"
    since = <n>                          optional: the revision that gave the id
    retired = <n>                        optional: the revision that retired it

    [[symbol]]                           capi-c: one row a function ever exported, in the order
    name = "<function>"                  of their since
    since = <n>                          the revision that brought it
    retired = <n>                        optional: the revision that took it out

The current revision and major are the last row's. A retired row stays, so an id is never given
again and a function's history is kept.

## A pending record

docs/abi/pending/<name>.toml, the change a lane declares, with exactly these keys:

    summary = '''...'''                  required, but of a correction that only names its revision
    change = "addition"                  required: "addition", "meaning" or "break"
    family = "capi-c"                    the family it changes; a record without one is capi-pico's
    reason = "..."                       required of a meaning and a break, refused of an addition
    approved_by = "..."                  required of a meaning and a break, refused of an addition:
                                         who approved it, by role (section Approvers)
    adds = ["<catalog name>", ...]       rows of the family's catalog to give a row
    retires = ["<catalog name>", ...]    rows of the register to retire
    turns_on = ["<catalog name>", ...]   capi-pico: capabilities the register numbers already that
                                         an arm's profile turns on (configs/profiles/), so the
                                         ZEXT_FEATURE_* or Z_FEATURE_* macro of each moves from 0
                                         to 1 in that arm's header; of an addition or a break
    release = true                       the current major is released
    corrects = <n>                       a correction's: the filed revision it corrects
    baseline_reason = '''...'''          a correction's of a pico revision whose breaks the
                                         baselines record: the reason they record in place of
                                         theirs (section Corrections)

The kinds of change, which capi_abi_baseline_gate.py holds to what the pico headers show (its
section Declared changes):
  addition  new names only: a function, a type, a macro, an enumerator of an open enum, a member
            appended to a sized struct, or a row it gives;
  meaning   what a function or a value does changes as its documentation states it, and no
            signature, value or layout changes: a policy is retired, no longer takes a value or is
            at another where a program states none (section Policies);
  break     a signature, a value or a layout changes, or a row is retired.
  correction  nothing of the ABI changes: the words a filed revision says to a reader are wrong
            (section Corrections); it takes no adds, retires or release.
A meaning, a break and a correction are a decision the record names its approver of, and why.
The register's row keeps both with the record's summary, and a pico break's reason goes to the
baselines' changes as well.

## Policies

A program states a policy by text, its name and its value (zext_config_set_policy, and a config
document), so no header holds either and no baseline can miss one that is gone. What the library
answers to them is as much the ABI's: the names it takes, the values it takes of each, the value a
session has where the program states none, and the profiles it takes by name (zext_config_set_profile)
with what each states. They are read from the declaration (policy_answers, profile_values), as the
generator of the library's own table reads them, in a build that carries the capability a policy
turns on and in one that does not, since each answers for itself. A policy the build alone decides
is refused by name whatever its value, so it is none a program is answered for, and one that comes
to be decided so is gone.

The baseline of them is the declaration of the commit the change grew from. A name or a value of it
that is no longer taken, or a policy at another value where nothing is stated, is a finding unless a
change that its approver approved says so: a pending record of a meaning or a break whose summary
names the policy, and the value it no longer takes or is now at, each in backticks, or says that the
name is retired (`<name>` is retired); or the revision a landing filed one as. A policy the capability of which is retired is its break's; one that goes
alone is a meaning, as no header changes. A policy or a value that is new needs no record.

Whose word approves it turns on what the change does. Where a program states none, a policy leaves a
value of zenoh-pico's own that a cell of the pico differential judges its defect, which the policy
names (`defect`), by the owner's ruling of 2026-12-24 that no defect of zenoh-pico is followed, so a
record of that cites the ruling (DEFECT_RULING) and waits for no other word. The ruling says nothing of
a program that states the value: a value no longer taken, a name that goes and every other change are
the owner's to approve by themselves. The finding says which of the two it is and what to write.

## Struct bases

A program sizes a struct by its struct_size, and a door refuses one whose struct_size is short of the
struct's base: the bytes the struct had when the major started, or when it took its size since. A base
that grew would refuse every program built before, and no header shows it, so each is a number written
once in STRUCT_BASES, for a pointer of 64 bits and for one of 32, and no door derives it from the
layout, which a new member moves.

The table is held to what it says (base_findings). A row the base's table has keeps its numbers and
its place in the table, unless a change that its approver approved (a meaning or a break) names the
struct in backticks. A struct the baselines hold ends its base where a member begins, or at its end, and
at the same member for both widths; one a pending break names is judged so from its filing on, which writes
the baselines it is laid out in. Each struct with a struct_size that a function takes, or that such
a struct points to, has a row; a closure's call hands its struct on and reads none of it, and a struct
only a callback is given is sized by the library, so neither asks one. And each row is read by a source
of the library, whose sources state no base another way.

A door refuses a reserved byte a program set, as it refuses one past the struct it knows: a later
revision may name a member there, and a program that sets it expects it to act. What a door does no table
can say, so the doors are asked (reserved_findings): sized_in! names every reserved member of the struct,
those of a struct it holds included, and a test hands a door that reads the struct to the size rule's
check by the struct's name, which sets each of those bytes in turn.

## Approvers

Who approved a change is said to every reader of the register, of the baselines and of the data a
manual is made from, so it is said by role and never by the name of a session, an agent or the
workflow that relayed the decision: approved_by is one of APPROVERS ("the owner", or "the owner's
delegate" for a decision made under the owner's delegation), optionally followed by ", YYYY-MM-DD".
The same holds of every approval line ("A break, approved by <approver>: ...") a correction's
summary or baseline_reason says. Rows the base holds are the record of what was filed and are
not judged again (check 6); every pending record, and every revision and correction row the tree
adds, is.

## Public words

What a revision says is the contract of the ABI as a program's author reads it, so it names public
things and what they do: the names the family's package headers hold, the features a build turns on
and the keys of a configuration. A name inside this repository says nothing to that reader, and is
no word of it (internal_words): a path of the repository, a file of its sources or of another
project's, a module, an item, a type or a value of the sources (a::b, `AbCd`), an option of a
program, a commit, a round, an item of the debt register, the name of the library's core (the
engine its state machines are generated by), and a name of wz's (wz_*, WZ_*, wz-*)
that is not public. What is public is read from the family's package headers and no list kept here
(public_names): each name their code holds, comments apart, each file of them, and the functions the
register has rows of, which those headers declared, and in what a revision or a record says, each type
and constant that a revision or a pending break says "is retired" (retired_names), which the revisions
before it name. A name before a '*' is the prefix of one, as one
that ends in '_' is. An option of a program that is not wz's (FOREIGN_PROGRAMS), written after its
name, and a member of a public type (zext_x_t::member) are public.

The comments of a header the family holds are read by the same author and hold no such name either
(header_word_findings). There the headers of a library a package holds beside the family's are public
too, and the examples its package holds (Family.beside), which a comment may send the author to.

The libraries a package holds beside them that no register numbers (Family.unnumbered: the dissection
and the replay) have an author of their own, and their headers say no name inside this repository
either: a path, a file, a module or an item, a round, a commit, a debt item, or a name of wz's that no
package header holds (unnumbered_word_findings). They describe zenoh's messages and cite its sources,
so a type (`KeepAlive`), a citation of a file of zenoh's public repository with the text it cites, a
value of hexadecimal digits in quotes or cut short (a1b2c3d4...) and an address are no finding there
(NOT_A_NAME).

A comment that tells a program to call what is not there costs its author the search for it, so each
name of an API a comment of any of those headers says is one a program can use (undeclared_findings):
one a header packed with it declares, one of the pico ABI's headers (a comment of the zenoh-c ABI's may
say what the pico ABI calls the same thing), or one of zenoh-pico's or zenoh-c's own. Those two's
headers are not in this repository, so their names are read from what exports them: the baselines of
the family and the sources of its library. A name with a part left open (zext_X_options_default,
z_fifo_channel_*_new, ze_<item>_drop), or that a line breaks after a '_', is held to be the shape of one
that is there.

## Thread names

The names the library gives its threads are public too: a debugger and the host's process tools show
them to whoever runs a program, and the built library holds each role's as bytes. So a role is
held where the sources declare it (`ThreadRole::new("<role>")`, role_findings) to the two rules the
package holds the library's bytes to, shipped_names.INTERNAL_PATTERNS and
shipped_names.CORE_NAME_RULES: a role either rule finds is no name of the library's, and its package
would be refused after the landing. A role named by no literal is a finding, as no check can read
it.

So a role is the one way a thread of a library is named, whichever engine starts it: a thread of
std's is built by its role (`ThreadRole::builder`), the workers of a tokio runtime take their names
from theirs (`.thread_name_fn(|| ROLE.next_name())`), and a source that builds one itself or hands a
name to the system is a finding (PAST_A_ROLE). Every crate's sources are read, so a crate a library
comes to link is judged before it does. What names a thread past a role and may, as a program, a
test's module or zenoh's own names, is listed with why (NAMED_PAST_A_ROLE); a test item of any
source is in no library and is not judged.

## How a landing numbers the pending records (assign)

All the records of one family on one tree make one revision of that family, its last + 1. A
release records the current major as released; then a break moves the major by one when the
current major is released, so two breaks of an unreleased major leave it. Each added capability
takes the largest id ever given + 1, records in name order and ids in the order a record lists
them; each added function is a row since the new revision, in the same order. A retired row is
marked with the new revision.

## Filing

A landing runs `file` on the candidate: for each family that has a pending record it numbers them
(assign), writes the register and the generated files; for capi-pico it writes
the baselines with `capi_abi_baseline_gate.py --write` from the headers as filed (the breaks'
reasons are the baseline's reason). A family with no record has its generated files written as its
register stands: the action runs where only its inputs are, and an output absent after it is one
the filing removed, so a filing writes every generated file whatever its records name. Then it deletes the records. The baselines need the pinned
compiler, which bx places the action by; when the gate refuses, every file the filing wrote is put
back as it was and the item is returned. A record whose words check 6a or 6b refuses is refused
before anything is written (filing_findings): once filed they are a frozen row, which only a
correction record answers. What those checks already find of the rows on main is not the records'
and refuses no filing, so the correction that answers it lands. A tree with
no pending record writes nothing.

It writes no source. A note of a header or a source that says since which revision a declaration
is there names the pending record that brought it, @abi-revision(<record>) (token_of), and the
record's revision is the register's: the row that lists the record, or the correction that names a
revision filed before the register kept records (section Corrections). The number is written into
the copy a package holds alone, by resolve, which scripts/lib/capi_headers.py calls
(docs/design/derived-values-in-derived-files.md): a number the filing wrote into a source an item
edits was settled with main's side on a conflict.

## Corrections

A filed revision never changes (check 6): its summary is the record of what the landing said. When
its words must not reach a reader (the release notes and the manual of a package read them), a
correction record files a [[correction]] row, appended as revisions are, and numbers nothing: no
revision, no generated file, no baseline. What a reader is told of a revision is the summary of its
last correction that states one, else its own (shown_summary).

A revision filed before the register kept the records it was filed from lists none, so a note of
what it brought has no record to name. A correction of such a revision names it: its record is a
name of that revision (record_revisions), which a token names as it names a revision's record. A
correction that only names its revision states no summary, so what a reader is told of it stays
its own words; a correction of a revision that lists its records is no name of it, and one with no
summary is refused.

The baselines record a break's approval line as their reason for its revision. A correction of such
a revision states the reason they record in its place (baseline_reason), and the filing has
`capi_abi_baseline_gate.py --restate <revision> --reason <text>` write it into each baseline that
records a change of that revision; a baseline_reason no baseline holds a change of refuses the
filing.

## Check

For each family:
1. the register reads by the rules above and is in the form render_register writes;
2. each pending record reads by the rules above, against its family's register and catalog;
3. the generated files are, all of them, what generate writes from the register, or all of them
   what it writes from the register and the family's pending records (a verification tree);
4. the catalog is the rows of the register that are not retired, less the ones a pending record
   retires, and the ones a pending record adds;
5. each token @abi-revision(<record>) in the family's token directories names a record that one of
   the family's revisions lists or a correction names (section Corrections), or a pending record
   of the family that does; a token that names no record is refused; and no note there states a
   revision by its number (NOTE_RE): numbered_findings;
6. against the base, the last landing before the commit judged (landed_before), the register only
   grows (growth_findings): no row the base holds changes, but for the retired mark of a new revision, new revisions and rows
   follow the base's last ones, and the released majors start with the base's; each revision and
   correction row the base does not hold names its approvers by role (section Approvers);
6a. what each revision says to a reader, with the tree's pending corrections filed, names its
   approvers by role: a filed revision that does not is corrected, so no reader is told a name
   (section Approvers).
6b. what each revision says to a reader, the reasons the baselines record for it and what each
   pending record will say of it, with the tree's pending corrections filed, hold no internal name
   (section Public words): told_word_findings. Why a correction was made is not judged: no reader
   is told it, and it may have to name the word it takes away.
6c. each thread the sources of a library start is named by a role, and each role is a name a package
   library may hold (section Thread names): role_findings.
6d. each comment of a header the family holds holds public names alone (section Public words):
   header_word_findings. A header no package holds (UNSHIPPED) is not read. A header of a library
   beside them that no register numbers says no name inside this repository:
   unnumbered_word_findings.
6e. each function, type or macro of an API (zext_*, z_*, zp_*, ze_*, zc_*) a comment of those headers
   names is there for a program to use (section Public words): undeclared_findings. A wz_* name is
   6d's, by the same headers.

6f. against the base's declaration, each policy, each value it takes and the value it is at
   where a program states none, and each profile and what it states, is as it was, or a record or a
   new revision says it is not (section Policies): policy_findings, profile_findings.

6g. each row of the table of struct bases is as the base's table has it, or an approved change names its
   struct; each ends at one member of the struct for both widths; each struct a program sizes has
   one, which a door reads (section Struct bases): base_findings.

   The base's corrections are the first rows of the register's, as its revisions are;
   What a revision says reaches no package: a manual carries no revision history (owner,
   2026-12-09), and capi_manual.py --export hands it to the manual's maker as data, keyed by the
   hash of what each revision says. So the words are held to 6a and 6b, and not to every rule of a
   package text.

6h. each struct of a header the family holds lies as rules V3a and V3b of docs/design/zext-conventions.md
   say, on each target of C_TARGETS: no byte no member names; the widest members first; a reserved_size
   only where a member of 64 bits lies otherwise without it; one reserve, `reserved`, last, no longer
   than the alignment asks on either pointer width; no other member named as reserved: layout_findings.

6i. each row of the table of struct bases a pending major starts, or the base's table does not have as it
   is, is the whole struct as the headers lay it out, on both widths: whole_base_findings.

7. (--landed) main holds no pending record: a filing deletes the ones it numbers.

The words of the core's design in a header a family holds (wz_capi_c.h and wz_capi_c_revision.h for
capi-c) are capi_manual.py --check's to judge, with every other header a package or a bundle holds;
this program reads those headers for internal names alone (6d).

The base is read off the history of the commit judged and no ref of the clone, since a ref is as old as
the clone's last fetch and the verdict of a commit is one, whichever machine gives it.

The index, a commit and the base are read with git by --check, --added and --landed alone; the
selftest reads its fixtures, and runs git only on the repository its landing arms make.
"""

from __future__ import annotations

import collections
import dataclasses
import json
import re
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

# The repository's reader of TOML for the floor interpreter, as round_descriptor.py reads it.
sys.path.insert(0, str(Path(__file__).resolve().parent))
# Whole, and not by its names: a program that imports this module without reading a commit then
# reads nothing of it but its loading (lane_digest.py), and a GitTree reads the whole environment.
import git_tree  # noqa: E402
from decl_toml import read_decl_toml  # noqa: E402
from wz_config import (  # noqa: E402
    BUILD_BINDING, DEFECT_KEY, ZEXT_INCLUDE, built_default, original_own_value, original_policy_default, policy_domain)
import capi_c_wz_door_header  # noqa: E402  the reader of wz_capi_c.h's declared functions
import shipped_names  # noqa: E402  the names no package library may hold
from upstream_citation_anchor_gate import UPSTREAM_ROOTS  # noqa: E402  the directories of zenoh's sources

ROOT = Path(__file__).resolve().parents[2]
PENDING = Path("docs/abi/pending")
TOKEN = "@abi-revision"
TOKEN_SUFFIXES = (".h", ".rs")
#: A note's token: the name of the record whose revision it states, in parentheses. The match of a
#: token with no name, or an empty one, has no `record`.
TOKEN_RE = re.compile(re.escape(TOKEN) + r"(?:\((?P<record>[^()\s]+)\))?")
#: A note that states a revision by its number ("Since revision 11", "(revision 7)", "Revision 13:"),
#: the number on the line of the word or on the next line of the comment.
NOTE_RE = re.compile(r"(?<![A-Za-z_])[Rr]evision(?:[ \t]*\n[ \t]*(?:\*(?!/)|//[/!]?))?[ \t]+(\d+)\b")
#: The words a file holds when it may hold a note of a revision: the token, or the word.
NOTE_WORDS = (TOKEN, "evision")
NAME_RE = re.compile(r"[a-z0-9][a-z0-9-]*")
CHANGES = ("addition", "meaning", "break", "correction")
# The kinds an approver approves: each names who approved it and why.
APPROVED = ("meaning", "break")
# Who approves, by role (section Approvers): a reader is told the role, never the name of the
# session, agent or workflow that relayed the decision.
APPROVERS = ("the owner", "the owner's delegate")
# The longest role first, so a match within a line does not stop at a role another one extends.
APPROVER_RE = re.compile("(?:" + "|".join(re.escape(role) for role in sorted(APPROVERS, key=len, reverse=True))
                         + r")(?:, \d{4}-\d{2}-\d{2})?")
# The words a revision's approval line opens with, by its kind: a sentence a reader of the release
# notes and the manual reads, never the register's word for the kind set into a frame.
APPROVAL_OPENING = {"meaning": "A change of meaning", "break": "A break"}
# The kind that numbers nothing: it corrects the words of a filed revision (section Corrections).
CORRECTION = "correction"
# What a text a reader is told never says, each with what it is (section Public words). A name of
# wz's is judged apart, against the package headers (WZ_NAME).
INTERNAL_WORDS = (
    (re.compile(r"(?<![\w.~/-])(?:scripts|crates|docs|deploy|configs|examples|sources|tools|vendor|\.github|\.githooks)"
                r"/[\w.*-][\w./*-]*"), "a path of the repository"),
    (re.compile(r"(?<![\w./-])[\w./-]*\w\.(?:py|sh|rs|c|ld|scxml|toml)(?!\w)"), "a file of the sources"),
    (re.compile(r"(?<![\w:])\w+(?:::\w+)+"), "a module or an item of the sources"),
    (re.compile(r"`[A-Z][a-z0-9]+(?:[A-Z][a-z0-9]+)+`"), "a type or a value of the sources"),
    (re.compile(r"(?<![\w-])--[a-z][a-z0-9-]*"), "an option of a program"),
    (re.compile(r"(?<![\w-])(?=[0-9a-f]*[0-9])(?=[0-9a-f]*[a-f])[0-9a-f]{7,40}(?![\w-])"), "a commit"),
    (re.compile(r"(?<![\w-])(?:R[0-9]{3,5}(?:[a-z][0-9]*)?|[Rr]ound [0-9]{3,5}[a-z]?)(?![\w-])"), "a round"),
    (re.compile(r"(?<![\w-])debt-[a-z][\w-]*|\b[Oo]pen[- ]debt\b|\bdebt item\b"), "an item of the debt register"),
    (re.compile(r"(?<![\w-])[Ss][Cc][Ee](?![\w-])"), "the name of the library's core"),
)
#: What the header of a library no register numbers (Family.unnumbered) never says: the names inside
#: this repository. The types and options of those headers are zenoh's and a program's that links.
UNNUMBERED_WORDS = tuple(row for row in INTERNAL_WORDS
                         if row[1] not in ("a type or a value of the sources", "an option of a program"))
#: What those headers hold that has the shape of an internal name and is none: a citation of zenoh's
#: public sources and the text it cites, a value of hexadecimal digits in quotes or cut short by dots,
#: and an address.
ZENOH_ROOTS = tuple(root for root in UPSTREAM_ROOTS if root != "examples")
NOT_A_NAME = re.compile(rf"`(?:{'|'.join(ZENOH_ROOTS)})/[\w/.-]+(?::[0-9]+)?`|@[\s*]+`[^`]*`"
                        r"|\"[0-9a-f]{7,}\"|\b[0-9a-f]{7,}\.\.\.|(?<![\w:])(?=[0-9a-f:]*[0-9])[0-9a-f]{1,4}(?:::?[0-9a-f]{1,4})+(?![\w:])")
#: The programs that are not wz's whose options a text may say, right after the program's name: a
#: program's author runs them.
FOREIGN_PROGRAMS = ("protoc",)
#: The word before a place of a text, over the stars that open the lines of a comment.
WORD_BEFORE = re.compile(r"([\w.+-]+)[\s*]+\Z")
#: The headers of a family's directory no package holds: wz's test hooks, whose capability no package
#: has (TEST_DOORS of wz_config.py).
UNSHIPPED = ("zext_testing.h",)
#: A name of wz's, the header it is the name of when '.h' follows, and whether a '*' follows it.
WZ_NAME = re.compile(r"(?<![\w.-])(?P<name>(?:wz|WZ)(?:_\w*|-[\w-]+))(?P<header>\.h\b)?(?P<rest>\*)?")
#: A name in the code of a header, and the comments that are not its code.
C_NAME = re.compile(r"[A-Za-z_]\w*")
C_COMMENT = re.compile(r"/\*.*?\*/|//[^\n]*", re.S)
#: A name of the pico ABI's, zenoh-pico's or zenoh-c's in a comment, a part of it left open or not (z_*_new,
#: ze_<item>_drop, zext_X_options_default), and the end of a header's file name after one.
API_NAME = re.compile(r"(?<![\w.*/>-])(?:zext|zp|ze|zc|z)_(?:\w|\*|<\w+>|\{\w+(?:,\w+)*\})+(?:(\.h)\b)?(?!\w|\.[a-z])")
#: The open parts of such a name, each with what it stands for: one capital between its words, an item
#: in brackets or a star any words, a list in braces one of its words.
OPEN_PART = re.compile(r"(?<=_)[A-Z](?=_|\Z)|<\w+>|\*|\{([\w,]+)\}")
#: The macros over every type of handle zenoh-pico's and zenoh-c's headers define, which no function of
#: either library and no baseline is.
HANDLE_MACROS = frozenset(f"z_{word}" for word in (
    "call", "clone", "closure", "drop", "internal_check", "internal_null", "loan", "loan_mut", "move", "recv",
    "take", "take_from_loaned", "try_recv"))
#: What names a function or a type of zenoh-pico's or zenoh-c's in the sources of the library that
#: exports it, and the comments and the strings that do not.
DEFINES_API = ("fn z", "define_opaque!(z")
RUST_SAID = re.compile(r"//[^\n]*|\"(?:[^\"\\\n]|\\.)*\"")
RUST_API_NAME = re.compile(r"\bz[pec]?_\w+")
#: Where a role of the library's threads is made (`ThreadRole` of crates/wz-host-sync), and the name it
#: is made with when a literal says it; a line that is a comment makes none.
ROLE_WORD = "ThreadRole::new("
ROLE_RE = re.compile(r"^(?![ \t]*//)[^\n]*?\bThreadRole::new\((?:\s*\"([^\"\\\n]+)\"\s*,?\s*\))?", re.M)
#: The sources a library of this tree is built from, and what says one of them may name a thread.
THREAD_SOURCE_RE = re.compile(r"crates/[^/]+/src/.*\.rs\Z")
THREAD_WORDS = (ROLE_WORD, "thread::Builder", "thread::{", "ThreadBuilder", "thread_name", "pthread_setname_np",
                "PR_SET_NAME", "SetThreadDescription")
#: The ways a thread is named past its role, each with the way its role names it.
PAST_A_ROLE = (
    (re.compile(r"^(?![ \t]*//)[^\n]*?(\bthread::Builder\b|\bthread::\{[^{}]*\bBuilder\b|\bThreadBuilder\b)", re.M),
     "builds a thread of std's itself: build it by its role (ThreadRole::builder)"),
    (re.compile(r"^(?![ \t]*//)[^\n]*?(\.thread_name\()", re.M),
     "names every worker of a runtime alike: name them by their role, .thread_name_fn(|| ROLE.next_name())"),
    (re.compile(r"^(?![ \t]*//)[^\n]*?(\.thread_name_fn\()(?!\s*(?:move\s+)?\|\|\s*[\w.:()]+\.next_name\(\)\s*\))", re.M),
     "names a runtime's workers by its own words: name them by their role, || ROLE.next_name()"),
    (re.compile(r"^(?![ \t]*//)[^\n]*?\b(pthread_setname_np|PR_SET_NAME|SetThreadDescription)\b", re.M),
     "names a thread through the system itself: start it by its role (spawn_as)"),
)
#: The sources that name a thread past a role, each file or directory with why it may. A role of
#: theirs is read all the same.
NAMED_PAST_A_ROLE = {
    "crates/wz-host-sync/src/": "where a role names its threads, and the model checker's of the tests",
    "crates/wz-ap-demo/src/": "a program, whose threads are of no library a program links",
    "crates/wz-capi-pico/src/link_stability_tests.rs": "a module the crate compiles in its tests alone",
    "crates/wz-integration-tests/src/": "tests: no package holds them",
    "crates/wz-platform/src/image_stand_in.rs": "the kernel a kernel-less image's tests link, not the library",
    "crates/wz-router-core/src/router_forward/table_sharing_tests/benches/threads.rs":
        "a module the crate compiles in its tests alone",
    "crates/wz-zenoh-runtime/src/": "zenoh's own names of its runtimes' threads (<role>-<n>), which its users read",
    "crates/wz-zenoh-shm/src/watchdog/periodic_task.rs": "zenoh's own names of its watchdog's threads",
}
REVISION_KEYS = ("revision", "major", "records", "summary")
REVISION_REQUIRED = ("revision", "major", "summary")
CAPABILITY_KEYS = ("id", "name", "since", "retired")
SYMBOL_KEYS = ("name", "since", "retired")
CORRECTION_KEYS = ("revision", "records", "summary", "reason", "approved_by")
CORRECTION_REQUIRED = ("revision", "reason", "approved_by")
RECORD_KEYS = ("summary", "change", "family", "reason", "approved_by", "adds", "retires", "release",
               "corrects", "baseline_reason", "turns_on")
# The kinds of change a record of turns_on may be: a capability turned on adds the names under its
# guards, which a meaning does not cover and a correction does not number.
TURNS_ON_CHANGES = ("addition", "break")
# The family of a record that names none: every record was the pico ABI's before capi-c joined.
DEFAULT_FAMILY = "capi-pico"
#: What a ''' string cannot hold as it is (round_descriptor.py says why).
_NOT_LITERAL = re.compile("'''|[\x00-\x08\x0b-\x1f\x7f\x85\U00002028\U00002029]")

# The pico family's files.
CATALOG = Path("deploy/wz-config.toml")
ABI = "pico"
REVISION_H = Path(ZEXT_INCLUDE, "zext/revision.h")
REVISION_RS = Path("crates/wz-capi-pico/src/revision_generated.rs")
CAPABILITIES_RS = Path("crates/wz-capi-pico/src/capabilities_generated.rs")
# The baselines' directory, which a filing writes through capi_abi_baseline_gate.py --write.
BASELINES = Path("docs/abi/capi-pico")

# The capi-c family's files.
C_HEADER = Path("crates/wz-capi-c/include/wz_capi_c.h")
C_REVISION_H = Path("crates/wz-capi-c/include/wz_capi_c_revision.h")
C_REVISION_RS = Path("crates/wz-capi-c/src/revision_generated.rs")
C_DOOR_RE = re.compile(r"wz_capi_c_[a-z0-9_]+")

PICO_HEAD = (
    "# The numbers of the pico C ABI: each revision with its major and what it changed, and the id\n"
    "# of each capability. Written by the landing of each change (scripts/lib/abi_register.py),\n"
    "# never by hand; every file that states a number is generated from it\n"
    "# (docs/design/abi-revision-at-landing.md).\n"
)
C_HEAD = (
    "# The numbers of wz-capi-c's own C ABI: each revision with its major and what it changed, and\n"
    "# each wz_capi_c_* function with the revision that brought it. Written by the landing of\n"
    "# each change (scripts/lib/abi_register.py), never by hand; the revision the library and its\n"
    "# header state is generated from it (docs/design/abi-revision-at-landing.md).\n"
    "#\n"
    "# The rows are the functions crates/wz-capi-c/include/wz_capi_c.h declares with the prefix\n"
    "# its include guard names (capi_c_wz_door_header.declared), read with no compiler. That the\n"
    "# built library exports exactly these, in every profile, and answers this revision from\n"
    "# wz_capi_c_abi_version is held by scripts/lib/capi_c_abi_pin.py, which reads the library\n"
    "# with nm and loads it. The z_* / zc_* / ze_* functions are upstream zenoh-c's contract and\n"
    "# have no row; a change of what one does, as wz_capi_c.h states it, is a revision of meaning.\n"
)


def rust_head(register: Path) -> str:
    return (
        "// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial\n"
        "// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael\n"
        "//\n"
        f"// GENERATED from {register.as_posix()} by scripts/lib/abi_register.py.\n"
        "// Do not edit: `abi_register.py --check` fails when this file is stale.\n"
    )


class Refusal(Exception):
    """The tree does not hold its ABI numbers as this program states; the message names the rule."""


@dataclass(frozen=True)
class Family:
    """One C ABI whose numbers a register holds (section The families)."""

    name: str
    register: Path
    # "capability": rows numbered by an id; "symbol": rows named by an exported function.
    rows: str
    head: str
    catalog: Path
    read_catalog: Callable[[str, str], list[str]]
    # What a name of the catalog is, in a finding: "a <catalog_noun>".
    catalog_noun: str
    row_re: re.Pattern
    render: Callable[[dict], dict[Path, str]]
    token_dirs: tuple[Path, ...]
    # The directory of the headers the family's library holds, which its public names are read from.
    headers: Path
    # The directory whose sources (THREAD_SOURCE_RE) its library is built from, which the names of its
    # threads are read from, or none.
    thread_sources: tuple[Path, ...]
    # What a package holds beside those headers that one of their comments may name: each a directory
    # and the suffix of its files.
    beside: tuple[tuple[Path, str], ...]
    # The directory capi_abi_baseline_gate.py --write writes at filing, or None.
    baselines: Path | None
    # The directories of the headers of the libraries a package holds beside the family's that no
    # register numbers.
    unnumbered: tuple[Path, ...] = ()
    # What the C name of each struct of the family that a program sizes begins with (section Struct bases).
    sized: str = ""
    # The original whose ABI the family's library stands in for, where a program states a policy to it by
    # its name and the catalog declares the policies (section Policies), or None.
    policies_of: str | None = None

    @property
    def numbered(self) -> bool:
        return self.rows == "capability"


def _toml(text: str, where: str) -> dict:
    try:
        return read_decl_toml(text)
    except ValueError as err:
        raise Refusal(f"{where}: not a TOML document: {err}") from err


def _count(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 1


def _prose(value: object) -> bool:
    return isinstance(value, str) and bool(value.strip()) and not _NOT_LITERAL.search(value)


def _line(value: object) -> bool:
    return _prose(value) and "\n" not in value.strip()


def _names(value: object, pattern: re.Pattern = NAME_RE) -> bool:
    return (isinstance(value, list) and all(isinstance(v, str) and pattern.fullmatch(v) for v in value)
            and len(set(value)) == len(value))


def _keys(row: dict, known: tuple[str, ...], required: tuple[str, ...], where: str) -> None:
    unknown = sorted(set(row) - set(known))
    if unknown:
        raise Refusal(f"{where}: unknown key(s) {', '.join(unknown)}; it takes {', '.join(known)}")
    missing = [key for key in required if key not in row]
    if missing:
        raise Refusal(f"{where}: key(s) {', '.join(missing)} missing")


def approver_finding(value: str) -> str | None:
    """Why 'value' is no approver of section Approvers, or None when it is one."""
    if APPROVER_RE.fullmatch(value.strip()):
        return None
    return (f"approved by {value.strip()!r}, which is no role: an approver is "
            f"{' or '.join(repr(role) for role in APPROVERS)}, optionally followed by ', YYYY-MM-DD', "
            "and never the name of a session, an agent or the workflow that relayed the decision")


def approval_line_findings(text: str) -> list[str]:
    """Why each approval line of 'text' (an APPROVAL_OPENING, ', approved by ', the approver, ': ')
    names no approver of section Approvers."""
    out = []
    for opening in re.finditer("(?:" + "|".join(re.escape(o) for o in APPROVAL_OPENING.values())
                               + "), approved by ", text):
        rest = text[opening.end():]
        said = APPROVER_RE.match(rest)
        if said is None or not rest.startswith(": ", said.end()):
            head = (rest.split(": ", 1)[0].splitlines() or [""])[0]
            out.append(approver_finding(head) or f"approved by {head!r}, not followed by ': '")
    return out


def public_names(headers: dict[str, str], register: dict) -> frozenset[str]:
    """The public names of a family: each name of the code of its package 'headers' (path -> text)
    and each header's file name, and the names of the register's rows, a function the headers
    declared before it was retired among them."""
    names = {row["name"] for row in register["rows"]}
    for path, text in headers.items():
        names.add(Path(path).name)
        names.update(C_NAME.findall(C_COMMENT.sub(" ", text)))
    return frozenset(names)


def declared_names(family: Family, documents: dict[str, str], everywhere: frozenset[str]) -> frozenset[str]:
    """Every name a comment of a header packed with 'family''s library may tell a program to use
    (section Public words): what those headers declare and 'everywhere', the names of the headers of
    every family; and zenoh-pico's or zenoh-c's own, whose header is not in this repository, as the
    baselines of the family and the sources of its library hold them, which export each."""
    names = set(public_names({path: text for path, text in documents.items() if path.endswith(".h")}, {"rows": []}))
    names |= {name for name in everywhere if name.startswith("zext_")} | HANDLE_MACROS
    for path, text in documents.items():
        if family.baselines and Path(path).is_relative_to(family.baselines) and path.endswith(".json"):
            held = json.loads(text)
            names.update(name for kind in ("functions", "types", "macros") for name in held.get(kind, {}))
        elif path.endswith(".rs") and any(Path(path).is_relative_to(directory) for directory in family.token_dirs):
            names.update(RUST_API_NAME.findall(RUST_SAID.sub(" ", text)))
    return frozenset(names)


def _names_one(said: str, names: frozenset[str]) -> bool:
    """Whether the name 'said' of a comment is one of 'names', or the shape of one where it leaves a
    part open or ends in the '_' a line of the comment broke it at."""
    if said in names:
        return True
    if not OPEN_PART.search(said) and not said.endswith("_"):
        return False
    shape, at = "", 0
    for part in OPEN_PART.finditer(said):
        shape += said[at:part.start()] + (f"(?:{part.group(1).replace(',', '|')})" if part.group(1) else r"\w+")
        at = part.end()
    pattern = re.compile(shape + said[at:] + (r"\w+" if said.endswith("_") else ""))
    return any(pattern.fullmatch(name) for name in names)


def undeclared_findings(family: Family, documents: dict[str, str], everywhere: frozenset[str]) -> list[str]:
    """Each name of an API (API_NAME) a comment of a header packed with 'family''s library says that
    nothing packed with it declares (check 6e), once a header; 'documents' are the texts of
    documents_fs, by path, and 'everywhere' the names every family's headers declare."""
    names = declared_names(family, documents, everywhere)
    shipped = {path: text for path, text in documents.items() if path.endswith(".h") and Path(path).name not in UNSHIPPED
               and any(Path(path).is_relative_to(directory) for directory in (family.headers, *family.unnumbered))}
    return [f"{path}: a comment names {said}, which no header packed with it declares: name what a program can use"
            for path, text in sorted(shipped.items())
            for said in dict.fromkeys(m.group(0) for m in API_NAME.finditer("\n".join(C_COMMENT.findall(text))))
            if not _names_one(said, names)]


C_STRUCT = re.compile(r"\btypedef (struct|union) (\w+) \{(.*?)\} \2;", re.S)
C_ALIAS = re.compile(r"\btypedef (?:struct |union )?(\w+) (\w+);")
C_CALL = re.compile(r"\btypedef [\w ]+?[ *]*\(\s*(?:\w+\s+)?\*\s*(\w+)\)\s*\(")
C_NUMBER = re.compile(r"^[ \t]*#[ \t]*define[ \t]+(\w+)[ \t]+(.+)$", re.M)
C_MEMBER = re.compile(r"(?:const )?(?:struct )?(\w+) ([\w]+)((?:\[[^\]]*\])*)")
C_CAST = re.compile(r"\(\s*(?:size_t|u?int\d+_t|unsigned|int)\s*\)")
# The types of a header that no header of this repository declares, as (size, alignment); None is a word.
C_BYTES = {"bool": (1, 1), "char": (1, 1), "uint8_t": (1, 1), "int8_t": (1, 1), "uint16_t": (2, 2),
           "int16_t": (2, 2), "uint32_t": (4, 4), "int32_t": (4, 4), "float": (4, 4), "uint64_t": (8, 8),
           "int64_t": (8, 8), "double": (8, 8), "size_t": None, "z_id_t": (16, 1), "z_result_t": (1, 1),
           "z_priority_t": (4, 4), "z_closure_drop_callback_t": None}
# How a target lays a struct out: the bytes of a pointer, and those a 64-bit member is aligned to in a
# struct (Windows and Linux differ where a pointer has 32 bits).
C_TARGETS = ((8, 8), (4, 8), (4, 4))


def _for_word(text: str, word: int) -> str:
    """The C 'text' as a target whose pointer has 'word' bytes reads it: its conditions on SIZE_MAX taken,
    and both arms of any other, whose lines are left out."""
    kept, taken = [], []
    for line in text.split("\n"):
        said = line.strip()
        if said.startswith("#if"):
            of_word = re.fullmatch(r"#if SIZE_MAX (==|>) 0xFFFFFFFFu", said)
            taken.append(None if of_word is None else (of_word.group(1) == ">") == (word == 8))
        elif said.startswith("#else") and taken:
            taken[-1] = None if taken[-1] is None else not taken[-1]
        elif said.startswith("#endif") and taken:
            taken.pop()
        elif not said.startswith("#") and False not in taken:
            kept.append(line)
    return "\n".join(kept)


class CLayouts:
    """How each struct of 'headers' (path -> text) lies on a target of C_TARGETS."""

    def __init__(self, headers: dict[str, str], word: int, wide: int):
        self.word, self.wide = word, wide
        plain = {path: C_COMMENT.sub("", text) for path, text in headers.items()}
        self.numbers = {name: said for text in plain.values() for name, said in C_NUMBER.findall(text)}
        code = {path: _for_word(text, word) for path, text in plain.items()}
        whole = "\n".join(code.values())
        self.calls = set(C_CALL.findall(whole))
        self.aliases = {name: of for of, name in C_ALIAS.findall(whole) if of != name}
        self.structs = {name: (kind, [" ".join(member.split()) for member in body.split(";") if member.strip()])
                        for kind, name, body in C_STRUCT.findall(whole)}
        self.places = {name: path for path, text in code.items() for _, name, _ in C_STRUCT.findall(text)}

    def type_of(self, name: str) -> tuple[int, int]:
        """The size and the alignment of the type 'name'. Raises a Refusal for one no header here says."""
        while name in self.aliases and name not in C_BYTES:
            name = self.aliases[name]
        if name in self.calls or C_BYTES.get(name, 0) is None:
            return self.word, self.word
        if name in C_BYTES:
            size, align = C_BYTES[name]
            return size, min(align, self.wide)
        if name not in self.structs:
            raise Refusal(f"the size of {name} is said by no header read and no row of C_BYTES")
        members = self.members(name)
        align = max(member[3] for member in members)
        end = max(at + size for _, at, size, _ in members)
        return (end + align - 1) // align * align, align

    def count(self, said: str) -> int:
        """The number of elements 'said', the brackets of an array, comes to."""
        out = 1
        for length in re.findall(r"\[([^\]]*)\]", said):
            for _ in range(8):
                length = C_CAST.sub("", length.replace("sizeof(size_t)", str(self.word)))
                length = re.sub(r"\b[A-Za-z_]\w*", lambda m: f"({self.numbers.get(m.group(), m.group())})", length)
            length = re.sub(r"(?<=\d)[uUlL]+\b", "", length)
            if not re.fullmatch(r"[\d+*() -]+", length):
                raise Refusal(f"an array of [{length}], which is no number")
            out *= eval(length, {"__builtins__": {}})  # digits, + - * and brackets alone
        return out

    def members(self, name: str, without: str | None = None) -> list[tuple[str, int, int, int]]:
        """Each member of the struct 'name' as (name, offset, size, alignment), as though it had none
        named 'without'."""
        kind, declared = self.structs[name]
        out, end = [], 0
        for member in declared:
            if "*" in member:
                called = re.search(r"\(\s*(?:\w+\s+)?\*\s*(\w+)\)", member) or re.search(r"\*\s*(\w+)((?:\[.*)?)$", member)
                size = align = self.word
                said, times = called.group(1), self.count(called.group(2)) if called.re.groups == 2 else 1
            else:
                plain = C_MEMBER.fullmatch(member)
                if plain is None:
                    raise Refusal(f"{name}: the member '{member}' is written in no way read here")
                (size, align), said, times = self.type_of(plain.group(1)), plain.group(2), self.count(plain.group(3))
            if said == without:
                continue
            at = 0 if kind == "union" else (end + align - 1) // align * align
            out.append((said, at, size * times, align))
            end = at + size * times
        return out

    def holds_a_word(self, name: str) -> bool:
        """Whether a member of the struct 'name' past its struct_size, or of one it holds, has the bytes of
        a pointer."""
        for member in self.structs[name][1]:
            kind = None if "*" in member else C_MEMBER.fullmatch(member).group(1)
            while kind in self.aliases:
                kind = self.aliases[kind]
            if member != "size_t struct_size" and (kind is None or kind in self.calls or C_BYTES.get(kind, 0) is None) \
                    or kind in self.structs and self.holds_a_word(kind):
                return True
        return False


def holes_of(members: list[tuple[str, int, int, int]], size: int) -> list[str]:
    """Where the struct of 'members' and 'size' has bytes no member names."""
    out, end = [], 0
    for name, at, bytes_, _ in members:
        if at != end:
            out.append(f"{at - end} before {name}")
        end = at + bytes_
    return out + ([f"{size - end} at its end"] if size != end else [])


def layout_findings(headers: dict[str, str]) -> list[str]:
    """What check 6h says of how the structs of 'headers' (path -> text) lie."""
    targets = [CLayouts(headers, word, wide) for word, wide in C_TARGETS]
    out = []
    for name, path in sorted(targets[0].places.items(), key=lambda item: item[::-1]):
        if targets[0].structs[name][0] == "union":
            continue
        said: list[str] = []
        try:
            laid = [(target.members(name), *target.type_of(name)) for target in targets]
        except Refusal as err:
            out.append(f"{path}: {name}: {err}")
            continue
        for (word, _), (members, size, _) in zip(C_TARGETS, laid):
            said += [f"has bytes no member names where a pointer has {word * 8} bits, {hole}"
                     for hole in holes_of(members, size)]
        sized = "reserved_size" in [member[0] for member in laid[1][0]]
        if sized:
            bare = [target.members(name, "reserved_size") for target in targets[1:]]
            split = [at for _, at, _, _ in bare[0]] != [at for _, at, _, _ in bare[1]]
            if not split and targets[0].holds_a_word(name):
                said.append("has a reserved_size and no member lies otherwise without it: take it out (rule V3a)")
            elif split and sum(size == 4 != wide for (_, _, size, _), (_, _, wide, _) in zip(
                    bare[0], (member for member in laid[0][0] if member[0] != "reserved"))) % 2 == 0:
                said.append("has a reserved_size and an even number of words: put them before its members of 64 bits, "
                            "which then lie on 8 without it (rule V3a)")
        members = [member for member in laid[0][0] if member[0] not in ("struct_size", "reserved_size")]
        said += [f"has {member[0]} after a narrower member: the widest lie first (rule V3b)"
                 for before, member in zip(members, members[1:]) if member[3] > before[3]]
        said += [f"has {member[0]}: a struct has one reserve, 'reserved', and a member the library uses has a name "
                 "that says for what (rule V3b)" for told, *_ in laid for member in told
                 if re.fullmatch(r"reserved(?!_size$)\w+|_pad\w*", member[0])]
        if "reserved" in [member[0] for member in members[:-1]]:
            said.append("has its reserved before another member: it lies last (rule V3b)")
        for (word, _), (told, size, align) in zip(C_TARGETS, laid):
            if told[-1][0] == "reserved" and (targets[0].holds_a_word(name) or told[0][0] == "struct_size") \
                    and told[-1][2] >= (8 if sized else max(align, 8 if laid[1][2] == 8 else 0)):
                said.append(f"ends in {told[-1][2]} reserved bytes where a pointer has {word * 8} bits, more than its "
                            "alignment asks: measure them from sizeof(size_t) (rule V3b)")
        out += [f"{path}: {name} {finding}" for finding in dict.fromkeys(said)]
    return out


def whole_base_findings(family: Family, headers: dict[str, str], rows: dict[str, tuple[int, int]],
                        was: dict[str, tuple[int, int]], opens: bool) -> list[str]:
    """Each row of 'rows' that is not its whole struct as 'headers' lay it out, of those that are to be: all
    where a pending record 'opens' a major, and otherwise the ones the base's table 'was' does not hold as they
    are. A row the base holds may be short of a member a minor added."""
    wide, narrow = (CLayouts(headers, word, 8) for word in (8, 4))
    out = []
    for name, row in sorted(rows.items()):
        if not name.startswith(family.sized) or name not in wide.structs or not opens and was.get(name) == row:
            continue
        size = (wide.type_of(name)[0], narrow.type_of(name)[0])
        if size != row:
            out.append(f"{STRUCT_BASES}: the base of {name} is {row[0]}, {row[1]} and the struct is {size[0]}, "
                       f"{size[1]}: a major starts each base at the whole struct (rule V3)")
    return out


def role_findings(sources: dict[str, str]) -> list[str]:
    """Each thread 'sources' (path -> text) name as no library may (section Thread names). What a test
    item says is in no library, so a file with a finding is read again without its test items."""
    out = []
    for path, text in sorted(sources.items()):
        found = _thread_findings(path, text)
        if found:
            import lane_graph  # the reader of a Rust text's test items; no other check needs it
            kept = lane_graph.without_test_items(text)
            found = found if kept is None else _thread_findings(path, kept)
        out += found
    return out


def _past_a_role(text: str) -> list[tuple[str, str]]:
    """Each way 'text' names a thread past its role, once, as it is written there and what is wrong
    with it."""
    return list(dict.fromkeys((m.group(1), why) for pattern, why in PAST_A_ROLE for m in pattern.finditer(text)))


def _thread_findings(path: str, text: str) -> list[str]:
    """role_findings of the one text 'text'."""
    out = []
    for said in ROLE_RE.finditer(text):
        role = said.group(1)
        if role is None:
            out.append(f"{path}: a role of the library's threads is named by no literal, so no check reads "
                       "the name a debugger shows of them")
            continue
        words = [m.group() for pattern in shipped_names.INTERNAL_PATTERNS for m in re.finditer(pattern, role)]
        if words or shipped_names.core_names(role):
            out.append(f"{path}: the threads of the role {role!r} show a name no package library may hold "
                       "(shipped_names.py): name the role in the extension's namespace, zext-<what it does>")
    if not any(path == place or place.endswith("/") and path.startswith(place) for place in NAMED_PAST_A_ROLE):
        out += [f"{path}: '{word}' {why}; or list the file, with why no library holds it, in NAMED_PAST_A_ROLE "
                "of abi_register.py" for word, why in _past_a_role(text)]
    return out


def _public_word(text: str, word: re.Match, public: frozenset[str]) -> bool:
    """Whether 'word', a match of INTERNAL_WORDS in 'text', names what is public: a name of 'public',
    a member of one, or an option of one of FOREIGN_PROGRAMS."""
    if word.group(0).split("::")[0] in public:
        return True
    before = WORD_BEFORE.search(text, 0, word.start()) if word.group(0).startswith("--") else None
    return before is not None and before.group(1) in FOREIGN_PROGRAMS


def internal_words(text: str, public: frozenset[str],
                   words: tuple[tuple[re.Pattern, str], ...] = INTERNAL_WORDS) -> list[str]:
    """Each internal name of 'text' (section Public words) as '<name>, <what it is>', once each, in
    the order 'text' first says them; 'public' is public_names of its family and 'words' what is
    judged beside the names of wz's."""
    found: dict[str, int] = {}
    taken: list[range] = []
    for pattern, what in words:
        for m in pattern.finditer(text):
            if any(m.start() in span for span in taken) or _public_word(text, m, public):
                continue
            taken.append(range(m.start(), m.end()))
            found.setdefault(f"{m.group(0)!r}, {what}", m.start())
    for m in WZ_NAME.finditer(text):
        name = m.group("name") + (m.group("header") or "")
        prefix = m.group("rest") or name.endswith("_")
        known = any(have.startswith(name) for have in public) if prefix else name in public
        if not known and not any(m.start() in span for span in taken):
            found.setdefault(f"{m.group(0)!r}, a name no package header holds", m.start())
    return sorted(found, key=lambda word: found[word])


def read_register(text: str, family: Family | None = None, where: str | None = None) -> dict:
    """The register of 'family' (the pico one by default) as {released, revisions, rows}, or
    Refusal naming the rule broken."""
    family = family or PICO
    where = where or str(family.register)
    data = _toml(text, where)
    keys = ("family", "released_majors", "revision", "correction", family.rows)
    _keys(data, keys, keys[:2], where)
    if data["family"] != family.name:
        raise Refusal(f"{where}: family is {data['family']!r}, not {family.name!r}")
    released = data["released_majors"]
    if not isinstance(released, list) or not all(_count(m) for m in released) \
            or released != sorted(set(released)):
        raise Refusal(f"{where}: released_majors must be ascending majors, each once and 1 or more")
    if not isinstance(data.get("revision"), list) or not data["revision"]:
        raise Refusal(f"{where}: no [[revision]] row")
    revisions: list[dict] = []
    for at, row in enumerate(data["revision"], start=1):
        here = f"{where}: revision row {at}"
        _keys(row, REVISION_KEYS, REVISION_REQUIRED, here)
        if row["revision"] != at:
            raise Refusal(f"{here}: revision {row['revision']!r}; the revisions run from 1, one by one")
        before = revisions[-1]["major"] if revisions else 1
        if not _count(row["major"]) or row["major"] not in ((before, before + 1) if revisions else (1,)):
            raise Refusal(f"{here}: major {row['major']!r}; it is the row before's or one more, 1 at "
                          "the first")
        if "records" in row and (not _names(row["records"]) or not row["records"]):
            raise Refusal(f"{here}: records must be the names of the records it was filed from")
        if not _prose(row["summary"]):
            raise Refusal(f"{here}: summary must be prose a ''' string holds")
        revisions.append({"revision": at, "major": row["major"], "records": row.get("records"),
                          "summary": row["summary"].strip("\n") + "\n"})
    last = revisions[-1]["revision"]
    corrections = data.get("correction", [])
    if not isinstance(corrections, list):
        raise Refusal(f"{where}: correction must be [[correction]] rows")
    fixed: list[dict] = []
    for at, row in enumerate(corrections, start=1):
        here = f"{where}: correction row {at}"
        _keys(row, CORRECTION_KEYS, CORRECTION_REQUIRED, here)
        if not _count(row["revision"]) or row["revision"] > last:
            raise Refusal(f"{here}: revision {row['revision']!r} is no revision of the register")
        if "records" in row and (not _names(row["records"]) or not row["records"]):
            raise Refusal(f"{here}: records must be the names of the records it was filed from")
        if "summary" not in row and "records" not in row:
            raise Refusal(f"{here}: states no words and names its revision by no record; a correction "
                          "does one or both")
        for key in ("summary", "reason"):
            if key in row and not _prose(row[key]):
                raise Refusal(f"{here}: {key} must be prose a ''' string holds")
        if not _line(row["approved_by"]):
            raise Refusal(f"{here}: approved_by names who approved it, on one line")
        fixed.append({"revision": row["revision"], "records": row.get("records"),
                      "summary": row["summary"].strip("\n") + "\n" if "summary" in row else None,
                      "reason": row["reason"].strip("\n") + "\n", "approved_by": row["approved_by"].strip()})
    rows = data.get(family.rows, [])
    if not isinstance(rows, list):
        raise Refusal(f"{where}: {family.rows} must be [[{family.rows}]] rows")
    out: list[dict] = []
    for at, row in enumerate(rows, start=1):
        here = f"{where}: {family.rows} row {at}"
        if family.numbered:
            _keys(row, CAPABILITY_KEYS, CAPABILITY_KEYS[:2], here)
            if not _count(row["id"]) or (out and row["id"] <= out[-1]["id"]):
                raise Refusal(f"{here}: id {row['id']!r}; the ids ascend, each given once")
        else:
            _keys(row, SYMBOL_KEYS, SYMBOL_KEYS[:2], here)
        if not isinstance(row["name"], str) or not family.row_re.fullmatch(row["name"]) \
                or any(r["name"] == row["name"] for r in out):
            raise Refusal(f"{here}: name {row['name']!r}; each {family.rows} has one row, named by "
                          "its name in the catalog")
        for key in ("since", "retired"):
            if key in row and (not _count(row[key]) or row[key] > last):
                raise Refusal(f"{here}: {key} {row[key]!r} is no revision of the register")
        if "since" in row and "retired" in row and row["retired"] <= row["since"]:
            raise Refusal(f"{here}: retired at {row['retired']}, not after it was given at {row['since']}")
        if not family.numbered and out and row["since"] < out[-1]["since"]:
            raise Refusal(f"{here}: since {row['since']} after a row since {out[-1]['since']}; the rows "
                          "run in the order the revisions gave them")
        out.append({"id": row.get("id"), "name": row["name"], "since": row.get("since"),
                    "retired": row.get("retired")})
    if released and released[-1] > revisions[-1]["major"]:
        raise Refusal(f"{where}: released major {released[-1]} is past the major {revisions[-1]['major']}")
    return {"released": list(released), "revisions": revisions, "rows": out, "corrections": fixed}


def shown_summary(register: dict, revision: int) -> str:
    """What the register says of 'revision' to a reader (the release notes, the manual): the
    summary of its last correction that states words, else its own."""
    for row in reversed(register.get("corrections", [])):
        if row["revision"] == revision and row["summary"] is not None:
            return row["summary"]
    return register["revisions"][revision - 1]["summary"]


def _ints(values: list[int]) -> str:
    return "[" + ", ".join(str(v) for v in values) + "]"


def render_register(register: dict, family: Family | None = None) -> str:
    """The register's text: the one form read_register reads back as register."""
    family = family or PICO
    out = [family.head, f'family = "{family.name}"\n', f"released_majors = {_ints(register['released'])}\n"]
    for row in register["revisions"]:
        out.append(f"\n[[revision]]\nrevision = {row['revision']}\nmajor = {row['major']}\n")
        if row["records"] is not None:
            out.append(f"records = {json.dumps(row['records'])}\n")
        out.append(f"summary = '''\n{row['summary']}'''\n")
    for row in register.get("corrections", []):
        out.append(f"\n[[correction]]\nrevision = {row['revision']}\n")
        if row["records"] is not None:
            out.append(f"records = {json.dumps(row['records'])}\n")
        if row["summary"] is not None:
            out.append(f"summary = '''\n{row['summary']}'''\n")
        out.append(f"reason = '''\n{row['reason']}'''\napproved_by = {json.dumps(row['approved_by'])}\n")
    for row in register["rows"]:
        out.append(f"\n[[{family.rows}]]\n")
        if family.numbered:
            out.append(f"id = {row['id']}\n")
        out.append(f"name = {json.dumps(row['name'])}\n")
        for key in ("since", "retired"):
            if row[key] is not None:
                out.append(f"{key} = {row[key]}\n")
    return "".join(out)


def catalog_pico(text: str, where: str = str(CATALOG)) -> list[str]:
    """The catalog ids of the capabilities the pico ABI carries, in catalog order."""
    rows = _toml(text, where).get("capability")
    if not isinstance(rows, list) or not rows:
        raise Refusal(f"{where}: no [[capability]] row")
    return [row["id"] for row in rows if ABI in row.get("abis", [])]


def catalog_capi_c(text: str, where: str = str(C_HEADER)) -> list[str]:
    """The wz-own functions wz_capi_c.h declares, by the prefix its include guard names, sorted."""
    try:
        prefix = capi_c_wz_door_header.prefix_of(text, where)
    except capi_c_wz_door_header.Fatal as err:
        raise Refusal(str(err)) from err
    functions = sorted(capi_c_wz_door_header.declared(text, prefix))
    if not functions:
        raise Refusal(f"{where}: declares no {prefix}* function, so the reader has stopped reading it")
    return functions


def read_record(text: str, name: str, trees: dict[str, dict]) -> dict:
    """The pending record 'name', or Refusal naming the rule broken; 'trees' holds each family's
    register and catalog by its name (_trees)."""
    where = (PENDING / f"{name}.toml").as_posix()
    if not NAME_RE.fullmatch(name):
        raise Refusal(f"{where}: a record is named by lowercase letters, digits and '-'")
    data = _toml(text, where)
    _keys(data, RECORD_KEYS, RECORD_KEYS[1:2], where)
    family_name = data.get("family", DEFAULT_FAMILY)
    if family_name not in trees:
        raise Refusal(f"{where}: family {family_name!r}; it is one of {', '.join(sorted(trees))}")
    family, register, catalog = (trees[family_name][key] for key in ("family", "register", "catalog"))
    change = data["change"]
    if change not in CHANGES:
        raise Refusal(f"{where}: change {change!r}; it is one of {', '.join(CHANGES)}")
    summary = data.get("summary")
    if summary is None and change != CORRECTION:
        raise Refusal(f"{where}: key(s) summary missing; only a correction keeps the words a reader is told")
    if summary is not None and not _prose(summary):
        raise Refusal(f"{where}: summary must be prose a ''' string holds")
    if change in APPROVED or change == CORRECTION:
        if not _prose(data.get("reason")):
            raise Refusal(f"{where}: a {change} names its reason")
        if not _line(data.get("approved_by")):
            raise Refusal(f"{where}: a {change} names who approved it (approved_by), on one line")
        why = approver_finding(data["approved_by"])
        if why:
            raise Refusal(f"{where}: {why}")
    for key in ("reason", "approved_by"):
        if change == "addition" and key in data:
            raise Refusal(f"{where}: an addition has no {key}; it is a meaning's or a break's")
    said = approval_line_findings(summary or "")
    if said:
        raise Refusal(f"{where}: its summary says {said[0]}")
    baseline_reason = data.get("baseline_reason")
    if baseline_reason is not None:
        if change != CORRECTION or family.baselines is None:
            raise Refusal(f"{where}: baseline_reason is a correction's of a family with baselines")
        if not _prose(baseline_reason):
            raise Refusal(f"{where}: baseline_reason must be prose a ''' string holds")
        said = approval_line_findings(baseline_reason)
        if said:
            raise Refusal(f"{where}: its baseline_reason says {said[0]}")
    lists = {}
    for key in ("adds", "retires"):
        lists[key] = data.get(key, [])
        if not _names(lists[key], family.row_re):
            raise Refusal(f"{where}: {key} must be names of the {family.name} catalog, each once")
    turns_on = data.get("turns_on", [])
    if not _names(turns_on, family.row_re):
        raise Refusal(f"{where}: turns_on must be names of the {family.name} catalog, each once")
    if turns_on and (family.baselines is None or change not in TURNS_ON_CHANGES):
        raise Refusal(f"{where}: turns_on is a record's of change {' or '.join(TURNS_ON_CHANGES)} of a "
                      "family with baselines, which an arm's header states each capability of")
    release = data.get("release", False)
    if not isinstance(release, bool):
        raise Refusal(f"{where}: release is true or false")
    corrects = data.get("corrects")
    if change == CORRECTION:
        if not _count(corrects) or corrects > register["revisions"][-1]["revision"]:
            raise Refusal(f"{where}: a correction names the filed revision it corrects (corrects), "
                          f"not {corrects!r}")
        if lists["adds"] or lists["retires"] or release:
            raise Refusal(f"{where}: a correction numbers nothing: no adds, retires or release")
        if summary is None and register["revisions"][corrects - 1]["records"]:
            raise Refusal(f"{where}: a correction with no summary only names the revision it corrects, "
                          f"and revision {corrects} lists the records it was filed from")
    elif corrects is not None:
        raise Refusal(f"{where}: corrects is a correction's; a {change} makes a revision of its own")
    held = {row["name"]: row for row in register["rows"]}
    # A record the register's last revision names is one a landing is filing: file_tree writes the
    # register, then has the baseline gate read the records against the headers, then deletes them.
    # What that revision gave or retired is this record's own work, not a clash with the register.
    last = register["revisions"][-1]
    filing = name in (last["records"] or [])
    for item in lists["adds"]:
        if item in held and filing and held[item]["since"] == last["revision"]:
            continue
        if item in held:
            given = f"numbered as id {held[item]['id']}" if family.numbered \
                else f"holds since revision {held[item]['since']}"
            raise Refusal(f"{where}: adds {item}, which the register {given}")
        if item not in catalog:
            raise Refusal(f"{where}: adds {item}, which the catalog does not hold as a {family.catalog_noun}")
    for item in lists["retires"]:
        if item not in held:
            raise Refusal(f"{where}: retires {item}, which the register never "
                          + ("numbered" if family.numbered else "held"))
        if held[item]["retired"] is not None and not (filing and held[item]["retired"] == last["revision"]):
            raise Refusal(f"{where}: retires {item}, which revision {held[item]['retired']} retired")
    for item in turns_on:
        if item in lists["adds"]:
            raise Refusal(f"{where}: turns on {item}, which it adds: adds names it")
        if item not in held:
            raise Refusal(f"{where}: turns on {item}, which the register never numbered: a record adds it")
        if held[item]["retired"] is not None or item in lists["retires"]:
            raise Refusal(f"{where}: turns on {item}, which is retired")
    major = last["major"]
    if release and major in register["released"] and not filing:
        raise Refusal(f"{where}: releases major {major}, which the register records as released")
    return {"name": name, "family": family_name,
            "summary": None if summary is None else summary.strip("\n") + "\n",
            "change": change, "reason": data.get("reason"), "approved_by": data.get("approved_by"),
            "adds": lists["adds"], "retires": lists["retires"], "release": release, "corrects": corrects,
            "baseline_reason": None if baseline_reason is None else baseline_reason.strip(),
            "turns_on": turns_on}


def approval(record: dict) -> str:
    """What a record of a kind an approver approves states of it, a line of its own: its kind,
    who approved it and why; empty for an addition."""
    if record["change"] not in APPROVED:
        return ""
    return (f"{APPROVAL_OPENING[record['change']]}, approved by {record['approved_by'].strip()}: "
            f"{record['reason'].strip()}\n")


def pending_records(read, names: list[str], trees: dict[str, dict]) -> list[dict]:
    """The pending records 'names' (each a file of PENDING without its suffix, in name order),
    read with 'read', which answers a path's text or None."""
    records = []
    for name in sorted(names):
        text = read(PENDING / f"{name}.toml")
        if text is None:
            raise Refusal(f"{(PENDING / name).as_posix()}.toml: cannot be read")
        records.append(read_record(text, name, trees))
    for key in ("adds", "retires"):
        seen: dict[tuple[str, str], str] = {}
        for record in records:
            for item in record[key]:
                if (record["family"], item) in seen:
                    raise Refusal(f"{item}: {key} by two records, {seen[record['family'], item]} and "
                                  f"{record['name']}")
                seen[record["family"], item] = record["name"]
    return records


def assign(register: dict, records: list[dict], family: Family | None = None) -> dict:
    """The register of 'family' once a landing has numbered its records among 'records' on it: one
    revision for all of them."""
    family = family or PICO
    records = [record for record in records if record["family"] == family.name]
    if not records:
        return register
    corrections = [dict(row) for row in register.get("corrections", [])]
    corrections += [{"revision": record["corrects"], "records": [record["name"]], "summary": record["summary"],
                     "reason": record["reason"].strip("\n") + "\n", "approved_by": record["approved_by"].strip()}
                    for record in records if record["change"] == CORRECTION]
    records = [record for record in records if record["change"] != CORRECTION]
    revisions = [dict(row) for row in register["revisions"]]
    rows = [dict(row) for row in register["rows"]]
    released = list(register["released"])
    if not records:
        return {"released": released, "revisions": revisions, "rows": rows, "corrections": corrections}
    revision = revisions[-1]["revision"] + 1
    major = revisions[-1]["major"]
    if any(record["release"] for record in records) and major not in released:
        released.append(major)
    if any(record["change"] == "break" for record in records) and major in released:
        major += 1
    by_name = {row["name"]: row for row in rows}
    next_id = max((row["id"] for row in rows), default=0) + 1 if family.numbered else None
    for record in records:
        for name in record["adds"]:
            rows.append({"id": next_id, "name": name, "since": revision, "retired": None})
            if next_id is not None:
                next_id += 1
        for name in record["retires"]:
            by_name[name]["retired"] = revision
    revisions.append({"revision": revision, "major": major,
                      "records": [record["name"] for record in records],
                      "summary": "\n".join(record["summary"] + approval(record) for record in records)})
    return {"released": released, "revisions": revisions, "rows": rows, "corrections": corrections}


def cap_macro(name: str) -> str:
    return "ZEXT_CAP_" + name.upper().replace("-", "_")


def render_header(register: dict) -> str:
    last = register["revisions"][-1]
    live = [cap for cap in register["rows"] if cap["retired"] is None]
    retired = [cap for cap in register["rows"] if cap["retired"] is not None]
    lines = [
        "/*",
        " * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial",
        " * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael",
        " *",
        " * zext/revision.h -- the numbers of this library's ABI: its major, its",
        " * revision and the id of each capability, whose meaning zext/version.h",
        " * states.",
        " *",
        " * GENERATED; do not edit. Each change of the ABI takes the next revision.",
        " *",
        " * Part of zext.h, whose opening comment states the rules every declaration",
        " * here follows; a program includes zext.h after zenoh-pico.h.",
        " */",
        "",
        "#ifndef INCLUDE_ZEXT_REVISION_H",
        "#define INCLUDE_ZEXT_REVISION_H",
        "",
        "/* The ABI major and the revision of this header, whose meaning",
        " * zext/version.h states (THE VERSION). */",
        f"#define ZEXT_ABI_MAJOR {last['major']}",
        f"#define ZEXT_ABI_REVISION {last['revision']}",
        "",
    ]
    if retired:
        lines.append("/* The retired capability ids, each with the revision that retired it:")
        lines += [f" *   {cap['id']}  {cap['name']}, revision {cap['retired']}" for cap in retired]
        lines[-1] += " */"
    else:
        lines.append("/* No capability id has been retired. */")
    lines += ["", "/* The id of each capability not retired, the one zext_capability_present",
              " * takes (zext/version.h). */"]
    lines += [f"#define {cap_macro(cap['name'])} ((zext_capability_t){cap['id']})" for cap in live]
    lines += ["", "#endif /* INCLUDE_ZEXT_REVISION_H */", ""]
    return "\n".join(lines)


def render_revision_rs(register: dict) -> str:
    last = register["revisions"][-1]
    return (rust_head(PICO_REGISTER)
            + "// Included by `revision.rs`, which says what each number means.\n"
            + "\n"
            + "/// The ABI major: what a program compiled against `ZEXT_ABI_MAJOR` runs on.\n"
            + f"pub const WZ_CAPI_PICO_ABI_MAJOR: u32 = {last['major']};\n"
            + "\n"
            + "/// The ABI majors recorded as released, ascending.\n"
            + f"pub const WZ_CAPI_PICO_RELEASED_MAJORS: &[u32] = &{_ints(register['released'])};\n"
            + "\n"
            + "/// The revision the stamp carries, `ZEXT_ABI_REVISION`.\n"
            + f"pub const WZ_CAPI_PICO_ABI_REVISION: u32 = {last['revision']};\n")


def render_capabilities_rs(register: dict) -> str:
    live = [cap for cap in register["rows"] if cap["retired"] is None]
    retired = [cap for cap in register["rows"] if cap["retired"] is not None]
    # Both lists are macro calls in braces, which rustfmt leaves as written, so the text is the same
    # whatever the number of rows.
    return (rust_head(PICO_REGISTER)
            + "// Included by `capability.rs`: every id given and not retired, and the retired ones.\n"
            + "\n"
            + "capabilities! {\n"
            + "".join(f'    {cap["id"]} "{cap["name"]}"\n' for cap in live)
            + "}\n"
            + "\n"
            + ("retired_capabilities! {\n"
               + "".join(f'    {cap["id"]} "{cap["name"]}"\n' for cap in retired)
               + "}\n" if retired else "retired_capabilities! {}\n"))


def render_c_header(register: dict) -> str:
    last = register["revisions"][-1]
    return "\n".join([
        "/*",
        " * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial",
        " * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael",
        " *",
        " * wz_capi_c_revision.h -- the revision of the function set this",
        " * library has beside zenoh-c's, whose meaning wz_capi_c.h states.",
        " *",
        " * GENERATED; do not edit. Each change of the ABI takes the next revision.",
        " *",
        " * Part of wz_capi_c.h, which includes it; a program includes wz_capi_c.h.",
        " */",
        "",
        "#ifndef WZ_CAPI_C_REVISION_H",
        "#define WZ_CAPI_C_REVISION_H",
        "",
        f"#define WZ_CAPI_C_ABI_REVISION {last['revision']}",
        "",
        "#endif /* WZ_CAPI_C_REVISION_H */",
        "",
    ])


def render_c_revision_rs(register: dict) -> str:
    last = register["revisions"][-1]
    return (rust_head(C_REGISTER)
            + "// Included by `abi.rs`, which says what the number is about.\n"
            + "\n"
            + "/// The revision `wz_capi_c_abi_version` reports and `wz_capi_c.h` states as\n"
            + "/// `WZ_CAPI_C_ABI_REVISION`; what each revision changed is its row of the register.\n"
            + f"pub const WZ_CAPI_C_ABI_REVISION: i32 = {last['revision']};\n")


PICO_REGISTER = Path("docs/abi/capi-pico/register.toml")
C_REGISTER = Path("docs/abi/capi-c/register.toml")
# Every crate: which of them a library links is its features' to say, and a crate left out of a list
# here would be a name no check reads.
CRATES = (Path("crates"),)
PICO = Family(
    name="capi-pico", register=PICO_REGISTER, rows="capability", head=PICO_HEAD, catalog=CATALOG,
    read_catalog=catalog_pico, catalog_noun="pico capability", row_re=NAME_RE,
    render=lambda register: {REVISION_H: render_header(register),
                             REVISION_RS: render_revision_rs(register),
                             CAPABILITIES_RS: render_capabilities_rs(register)},
    token_dirs=(Path(ZEXT_INCLUDE), Path("crates/wz-capi-pico/src")),
    headers=Path(ZEXT_INCLUDE),
    thread_sources=CRATES,
    beside=((Path("crates/wz-capi-pico/examples/c"), ".c"), (Path("crates/wz-capi-pico/examples/c"), ".h")),
    baselines=BASELINES, sized="zext_", policies_of="zenoh-pico")
CAPI_C = Family(
    name="capi-c", register=C_REGISTER, rows="symbol", head=C_HEAD, catalog=C_HEADER,
    read_catalog=catalog_capi_c, catalog_noun="function wz_capi_c.h declares", row_re=C_DOOR_RE,
    render=lambda register: {C_REVISION_H: render_c_header(register),
                             C_REVISION_RS: render_c_revision_rs(register)},
    token_dirs=(Path("crates/wz-capi-c/include"), Path("crates/wz-capi-c/src")),
    headers=Path("crates/wz-capi-c/include"),
    thread_sources=CRATES,
    beside=((Path("crates/wz-capi-dissect/include"), ".h"),),
    baselines=None, sized="wz_capi_c_",
    unnumbered=(Path("crates/wz-capi-dissect/include"), Path("crates/wz-capi-replay/include")))
FAMILIES = (PICO, CAPI_C)
BY_NAME = {family.name: family for family in FAMILIES}


def numbered_findings(texts: dict[str, str], family: Family) -> list[str]:
    """Each note of 'texts' (path -> text, of 'family''s token directories) that states a revision by
    its number (check 5)."""
    return [f"{path}:{text.count(chr(10), 0, m.start()) + 1}: states revision {m.group(1)} by its number; "
            f"a note of {family.name} names the record that brought it, {token_of('<record>')}"
            for path, text in sorted(texts.items()) for m in NOTE_RE.finditer(text)]


def token_of(record: str) -> str:
    """The token of a note that states the revision of the pending record 'record'."""
    return f"{TOKEN}({record})"


def record_revisions(register: dict) -> dict[str, int]:
    """The revision each record 'register' lists was filed in, by the record's name, and the revision
    each correction of a revision that lists no record corrects, by the correction's: the name a
    revision filed before the register kept records is given (section Corrections)."""
    named = {name: row["revision"] for row in register["revisions"] for name in (row["records"] or [])}
    unnamed = {row["revision"] for row in register["revisions"] if not row["records"]}
    named.update({name: row["revision"] for row in register.get("corrections", [])
                  if row["revision"] in unnamed for name in (row["records"] or [])})
    return named


def resolve(text: str, numbers: dict[str, int]) -> str:
    """'text' with each token the revision of the record it names ('numbers', record_revisions):
    the one rule by which a note's revision is written, into the copy a package holds alone
    (capi_headers.py). A token that names no record of 'numbers' is a Refusal."""
    def number(m: re.Match) -> str:
        record = m.group("record")
        if record is None or record not in numbers:
            raise Refusal(f"{m.group(0)} names no record of a revision")
        return str(numbers[record])
    return TOKEN_RE.sub(number, text)


def token_findings(path: str, text: str, numbers: dict[str, int], family: Family) -> list[str]:
    """Each token of 'text' (the file 'path' of 'family') that names no record of 'numbers'."""
    out = []
    for m in TOKEN_RE.finditer(text):
        at = f"{path}:{text.count(chr(10), 0, m.start()) + 1}: {m.group(0)}"
        if m.group("record") is None:
            out.append(f"{at} names no record; a note names the pending record that brings what it "
                       f"says, {token_of('<record>')}")
        elif m.group("record") not in numbers:
            out.append(f"{at} names no record of a revision of {family.name}, and no pending record "
                       f"of {family.name} that numbers one")
    return out


def record_numbers(root: Path, families: tuple[Family, ...] = FAMILIES) -> dict[str, dict[str, int]]:
    """The revision of each record of the checkout at 'root', by family, as its generated files state it
    (stated_registers), which a library built of the tree says of itself: a pending record 'generate' has
    not numbered is there with the last revision they state, and never with one past it."""
    numbers = {}
    for name, (preview, stated) in stated_registers(root, families).items():
        last = stated["revisions"][-1]["revision"]
        numbers[name] = {record: min(revision, last) for record, revision in record_revisions(preview).items()}
    return numbers


def generated(register: dict, family: Family | None = None) -> dict[Path, str]:
    """Each generated file of 'family' (the pico one by default), from 'register'."""
    return (family or PICO).render(register)


# The tree a check reads, as three functions: the text of a path (None when there is none), the
# names of the pending records and the files of a family that hold the token. The checkout's are
# below; the index's and a commit's are read with git (`read_git`), by --check alone.

def read_fs(root: Path):
    def read_file(path: Path) -> str | None:
        try:
            return (root / path).read_text(encoding="utf-8")
        except (FileNotFoundError, IsADirectoryError, NotADirectoryError):
            return None
    return read_file


def pending_fs(root: Path) -> list[str]:
    directory = root / PENDING
    return sorted(path.stem for path in directory.glob("*.toml")) if directory.is_dir() else []


def notes_fs(root: Path, family: Family | None = None) -> list[str]:
    """The files of the token directories of 'family' under 'root' that may hold a note of a
    revision: the ones that hold the token or the word (NOTE_WORDS)."""
    found = []
    for directory in (family or PICO).token_dirs:
        for path in sorted((root / directory).rglob("*")):
            if path.is_file() and path.suffix in TOKEN_SUFFIXES \
                    and any(word in path.read_text(encoding="utf-8", errors="replace") for word in NOTE_WORDS):
                found.append(path.relative_to(root).as_posix())
    return found


def told_documents_fs(root: Path, family: Family) -> list[str]:
    """The files a filing reads beside the register (check 6b): the package headers of 'family', what its
    package holds beside them and its baselines. No source is among them, so a filing is the same
    whatever the bodies of the library say."""
    return sorted({path.relative_to(root).as_posix() for directory, suffix in _documents(family)
                   for path in (root / directory).rglob(f"*{suffix}") if path.is_file()})


def documents_fs(root: Path, family: Family | None = None) -> list[str]:
    """The files checks 6b to 6d read beside the register: those a filing reads (told_documents_fs), the
    sources that may name a thread and those of its library that define what a program calls."""
    family = family or PICO
    found = [root / path for path in told_documents_fs(root, family)]
    found += [path for directory in family.thread_sources for path in (root / directory).glob("*/src/**/*.rs")
              if path.is_file() and any(word in path.read_text(encoding="utf-8", errors="replace")
                                        for word in THREAD_WORDS)]
    found += [path for directory in family.token_dirs for path in (root / directory).rglob("*.rs")
              if path.is_file() and any(word in path.read_text(encoding="utf-8", errors="replace")
                                        for word in DEFINES_API)]
    return sorted({path.relative_to(root).as_posix() for path in found})


def doors_fs(root: Path, family: Family) -> list[str]:
    """The sources of 'family' that state or read the base of a struct (BASE_WORDS)."""
    return sorted(path.relative_to(root).as_posix() for directory in family.token_dirs
                  for path in (root / directory).rglob("*.rs")
                  if path.is_file() and any(word in path.read_text(encoding="utf-8", errors="replace")
                                            for word in BASE_WORDS))


def _documents(family: Family) -> list[tuple[Path, str]]:
    kinds = [(family.headers, ".h"), *family.beside, *((directory, ".h") for directory in family.unnumbered)]
    return list(dict.fromkeys(kinds)) + ([(family.baselines, ".json")] if family.baselines else [])


def shipped_headers(documents: dict[str, str], family: Family) -> dict[str, str]:
    """The headers the library of 'family' holds, of 'documents' (documents_fs, by path)."""
    return {path: text for path, text in documents.items() if path.endswith(".h")
            and Path(path).is_relative_to(family.headers) and Path(path).name not in UNSHIPPED}


def header_word_findings(register: dict, family: Family, documents: dict[str, str]) -> list[str]:
    """Each internal name (section Public words) in the comments of a header 'family' holds (check
    6d), once a header; 'documents' are the texts of documents_fs, by path."""
    headers = shipped_headers(documents, family)
    beside = {path: text for path, text in documents.items()
              if any(Path(path).is_relative_to(directory) and path.endswith(suffix)
                     for directory, suffix in family.beside)}
    public = public_names({**headers, **beside}, register)
    return [f"{path}: a comment tells a reader {word}: say it in public names" for path, text in sorted(headers.items())
            for word in internal_words("\n".join(C_COMMENT.findall(text)), public)]


def unnumbered_word_findings(register: dict, family: Family, documents: dict[str, str]) -> list[str]:
    """Each name inside this repository in the comments of a header of Family.unnumbered (check 6d),
    once a header; 'documents' are the texts of documents_fs, by path."""
    headers = {path: text for path, text in documents.items() if path.endswith(".h")}
    public = public_names(headers, register)
    return [f"{path}: a comment tells a reader {word}: say it in public names" for path, text in sorted(headers.items())
            if any(Path(path).is_relative_to(directory) for directory in family.unnumbered)
            for word in internal_words(NOT_A_NAME.sub(" ", "\n".join(C_COMMENT.findall(text))), public, UNNUMBERED_WORDS)]


def growth_findings(base: dict, now: dict, family: Family | None = None) -> list[str]:
    """How the register 'now' grew from the base's 'base' other than by appending."""
    family = family or PICO
    out = []
    old = base["revisions"]
    for row in old:
        at = row["revision"]
        if at > len(now["revisions"]) or now["revisions"][at - 1] != row:
            out.append(f"revision {at} is not the base's: a filed revision never changes")
    first_new = len(old) + 1

    def key(row: dict) -> object:
        return row["id"] if family.numbered else row["name"]

    def label(row: dict) -> str:
        return f"id {row['id']} ({row['name']})" if family.numbered else row["name"]

    kept = "an id stays given" if family.numbered else "a row stays in the register"
    old_rows = {key(row): row for row in base["rows"]}
    new_rows = {key(row): row for row in now["rows"]}
    for k, row in old_rows.items():
        have = new_rows.get(k)
        if have is None:
            out.append(f"{label(row)} is gone: {kept}")
        elif dict(have, retired=row["retired"]) != row:
            out.append(f"{label(row)} changed: a given {'id' if family.numbered else 'row'} keeps its row")
        elif have["retired"] != row["retired"] and (row["retired"] is not None
                                                    or have["retired"] < first_new):
            out.append(f"{label(row)} took a retired mark of no new revision")
    if family.numbered:
        next_id = max(old_rows, default=0) + 1
        for cap_id in sorted(set(new_rows) - set(old_rows)):
            if cap_id != next_id:
                out.append(f"{label(new_rows[cap_id])} is not the next free id, {next_id}")
            next_id = cap_id + 1
    elif [key(row) for row in now["rows"][:len(base["rows"])]] != [key(row) for row in base["rows"]]:
        out.append("the base's rows are not the first rows: a new row is appended")
    for k in [key(row) for row in now["rows"] if key(row) not in old_rows]:
        row = new_rows[k]
        if row["since"] is None or row["since"] < first_new:
            out.append(f"{label(row)} names no new revision as its since")
    if now["released"][:len(base["released"])] != base["released"]:
        out.append("the released majors do not start with the base's: a release stays recorded")
    old_fixes = base.get("corrections", [])
    if now.get("corrections", [])[:len(old_fixes)] != old_fixes:
        out.append("the base's corrections are not the first ones: a filed correction never "
                   "changes, and a new one is appended")
    for row in now["revisions"][len(old):]:
        out += [f"revision {row['revision']}: {why}" for why in approval_line_findings(row["summary"])]
    for at, row in enumerate(now.get("corrections", [])[len(old_fixes):], start=len(old_fixes) + 1):
        why = approver_finding(row["approved_by"])
        out += [f"correction row {at}: {why}" for why in ([why] if why else [])
                + approval_line_findings(row["summary"] or "")]
    return out


#: The two builds a policy answers for: one that carries the capability it turns on, or has none to
#: carry, and one that lacks it.
CARRIES, LACKS = "carries", "lacks"
#: Who approved, once for every policy, that wz leaves a value of an original that is judged its defect.
DEFECT_RULING = "the owner, 2026-12-24"


def policy_answers(text: str, where: str, original: str) -> dict[str, dict]:
    """What the library that stands in for 'original' answers of each policy the declaration 'text'
    holds (section Policies): under each of CARRIES and LACKS that a build of it can be, the values it
    takes and the one a session has where nothing is stated; the capability the policy turns on; the
    original's own value, and the cell that judges it a defect (DEFECT_KEY of wz_config.py) or None."""
    data = _toml(text, where)
    carried = {row["id"] for row in data.get("capability", []) if ABI in row.get("abis", [])}
    answers = {}
    for pol in data.get("policy", []):
        if pol.get("binding") == BUILD_BINDING:
            continue
        capability = pol.get("capability")
        builds = {}
        if capability is None or capability in carried:
            builds[CARRIES] = (policy_domain(pol, {}, originals=(original,)), original_policy_default(pol, original))
        if capability is not None:
            builds[LACKS] = (policy_domain(pol, {}, carried=False, originals=(original,)), built_default(pol, False))
        answers[pol["id"]] = {"capability": capability, "builds": builds, "own": original_own_value(pol, original),
                              "defect": pol.get(DEFECT_KEY)}
    return answers


def profile_values(text: str, where: str) -> dict[str, dict[str, str]]:
    """The value each profile the declaration 'text' holds states of each policy, by its name."""
    return {row["id"]: dict(row.get("policies", {})) for row in _toml(text, where).get("profile", [])}


def untold(said: list[str], *names: str) -> bool:
    """Whether none of 'said', what each approved change tells a reader, says all of 'names' in backticks."""
    return not any(all(f"`{name}`" in text for name in names) for text in said)


#: What a text says the program's author has no more: `a` is retired, or `a`, `b` and `c` are.
RETIRED_SAID = re.compile(r"((?:`\w+`(?:,\s+and\s+|,\s+|\s+and\s+)?)+)\s+(?:is|are) retired\b")


def retired_names(texts: list[str]) -> frozenset[str]:
    """The names 'texts', what the revisions of a family and its pending breaks tell a reader, say are
    retired (RETIRED_SAID): public ones, since a header held each until then, which the revisions before
    it name still."""
    return frozenset(name for text in texts for said in RETIRED_SAID.findall(text)
                     for name in re.findall(r"\w+", re.sub(r"\band\b", " ", said)))


def retired(name: str) -> str:
    """What a change that takes 'name' away says of it: a change that names it for another reason tells no
    reader that it is gone."""
    return f"`{name}` is retired"


def owes(*names: str, defect: str | None = None) -> str:
    """The end of a finding that no approved change says: what a record says to pass, and whose word it takes,
    which is the standing DEFECT_RULING where a policy no program states leaves a value of an original's that
    the cell 'defect' judges."""
    said = " and ".join(name if name.startswith("`") else f"`{name}`" for name in names)
    word = (f'approved_by = "{DEFECT_RULING}", since the cell `{defect}` judges the value left a defect and that '
            "ruling follows none: its reason says so, and it covers this value where none is stated alone") \
        if defect is not None else \
        "the owner's own word of this change in approved_by, which no ruling on zenoh-pico's defects stands for"
    return (f"and no approved change says so: a pending record ({PENDING.as_posix()}/<name>.toml) of change = "
            f'"meaning", or the "break" that retires its capability, with {said} in its summary, and {word}')


def left_defect(have: dict, left: str) -> str | None:
    """The cell that judges 'left', the value the policy answer 'have' no longer is at where none is stated,
    the original's defect."""
    return have["defect"] if left == have["own"] else None


def profile_findings(base: dict[str, dict[str, str]], now: dict[str, dict[str, str]], answers: dict[str, dict],
                     said: list[str]) -> list[str]:
    """Each profile of 'base' (profile_values) that 'now' has not, or has at another value of a policy both
    state, and that none of 'said' says (check 6f); 'answers' are the policies' of 'now' (policy_answers): a
    profile that follows a policy's unstated value is changed by whoever changed that. A policy a profile
    states no more is gone itself."""
    out = [f"profile {name} is gone: a program that names it is refused, {owes(retired(name))}"
           for name in base if name not in now and not any(retired(name) in text for text in said)]
    return out + [f"profile {name} states {pid} as {now[name][pid]}, and stated {value}, "
                  + owes(pid, now[name][pid], defect=left_defect(answers[pid], value)
                         if now[name][pid] == next(iter(answers[pid]["builds"].values()))[1] else None)
                  for name, stated in base.items() if name in now
                  for pid, value in stated.items()
                  if now[name].get(pid, value) != value and untold(said, pid, now[name][pid])]


def policy_findings(base: dict[str, dict], now: dict[str, dict], said: list[str]) -> list[str]:
    """Each name, value and unstated value of the policy answers 'base' (policy_answers) that 'now' no
    longer gives and none of 'said', what each approved change tells a reader, says (check 6f)."""
    out = []
    for pid, was in base.items():
        have = now.get(pid)
        if have is None:
            if not any(retired(pid) in text for text in said):
                out.append(f"policy {pid} is gone: a program that states it by name is refused, {owes(retired(pid))}")
            continue
        for build in (CARRIES, LACKS):
            # A build of a kind the other declaration has none of was one of its one kind.
            old_values, old = was["builds"].get(build) or next(iter(was["builds"].values()))
            values, unstated = have["builds"].get(build) or next(iter(have["builds"].values()))
            at = f" in a build without {have['capability']}" if build == LACKS and LACKS in have["builds"] else ""
            for value in old_values:
                if value not in values and untold(said, pid, value):
                    out.append(f"policy {pid} no longer takes {value}{at}: a program that states it is refused, "
                               + owes(pid, value))
            if unstated != old and untold(said, pid, unstated):
                out.append(f"policy {pid} is {unstated} where a program states none{at}, and was {old}, "
                           + owes(pid, unstated, defect=left_defect(have, old)))
    return list(dict.fromkeys(out))


STRUCT_BASES = Path("crates/wz-capi-port/src/struct_bases.rs")
BASES_RE = re.compile(r"^struct_bases! \{\n(.*?)^\}", re.S | re.M)
BASE_ROW = re.compile(r"(\w+): (\d+), (\d+);")
#: What a source that states or reads a base holds one of.
BASE_WORDS = ("sized_in!(", "sized_out!(", "struct_bases::", "SizedIn for", "SizedOut for", "pub struct zext_",
              "pub struct wz_capi_c_", "the_size_rule_holds::<")
BASE_READ = re.compile(r"\bsized_(?:in|out)!\(unsafe (\w+)|\bstruct_bases::(\w+)")
BASE_BY_HAND = re.compile(r"\bunsafe impl\b[^;{]*?\bSized(?:In|Out) for (\w+)")
READ_IN = re.compile(r"\bsized_in!\(unsafe (\w+)(?: as \w+)?(?:, reserved: \[(.*?)\])?\);", re.S)
ATTRIBUTE = re.compile(r"#\[[^\n]*\]\s*$", re.M)
STRUCT_OF = re.compile(r"^pub struct (\w+) \{\n(.*?)^\}", re.S | re.M)
STRUCT_MEMBER = re.compile(r"^    (?:pub(?:\([^)]*\))? )?(\w+): (.+?),$", re.M)
#: A door handed to the size rule's check: the struct is named, so the check is found by it.
ASKED = re.compile(r"\bthe_size_rule_holds::<(\w+)>\(")
LAID_OUT = re.compile(r"struct <\w+> size=(\d+) \{(struct_size@0:.*)\}")
MEMBER = re.compile(r"(\w+)@(\d+):")
POINTED_TO = re.compile(r"@\d+:(?:const )?(?:struct <)?(\w+)>? \*(?=;|\Z)")
HANDS_ON = re.compile(r"\w+_closure_\w+_call")


@dataclass(frozen=True)
class SizedDoors:
    """What check 6g reads beside the tree's own table: the base's table, or None where the base has none or
    is not judged, and the sources of each family that hold one of BASE_WORDS (doors_fs), by its name."""

    base: str | None
    sources: dict[str, list[str]]


def struct_bases(text: str, where: str) -> dict[str, tuple[int, int]]:
    """The rows of the table 'text': each struct's base for a pointer of 64 bits and for one of 32."""
    block = BASES_RE.search(text)
    if block is None:
        raise Refusal(f"{where}: holds no struct_bases! table")
    rows: dict[str, tuple[int, int]] = {}
    for line in map(str.strip, block.group(1).splitlines()):
        if not line or line.startswith("//"):
            continue
        row = BASE_ROW.fullmatch(line)
        if row is None:
            raise Refusal(f"{where}: {line!r} is no row: <struct>: <base at 64 bits>, <base at 32 bits>;")
        if row.group(1) in rows:
            raise Refusal(f"{where}: {row.group(1)} has two rows")
        rows[row.group(1)] = (int(row.group(2)), int(row.group(3)))
    return rows


def sized_layouts(baselines: list[dict]) -> dict[str, dict[int, set[tuple[int, tuple[tuple[str, int], ...]]]]]:
    """Each struct of 'baselines' that begins with struct_size: by the bytes of a size_t, the layouts it has
    there, a size and the offset of each member."""
    out: dict[str, dict[int, set]] = {}
    for baseline in baselines:
        types = baseline.get("types", {})
        said = types.get("size_t", "")
        while said.startswith("typedef "):
            said = types.get(said.split(" = ", 1)[1], "")
        word = re.search(r" size=(\d+)\Z", said)
        for name, entry in types.items():
            laid = LAID_OUT.fullmatch(entry)
            if laid is None:
                continue
            if word is None:
                raise Refusal(f"a baseline that lays out {name} says no size of size_t")
            members = tuple((m.group(1), int(m.group(2))) for m in MEMBER.finditer(laid.group(2)))
            out.setdefault(name.removeprefix("struct <").removesuffix(">"), {}).setdefault(
                int(word.group(1)), set()).add((int(laid.group(1)), members))
    return out


def ends_at(base: int, size: int, members: tuple[tuple[str, int], ...], shared: set[str]) -> str | None:
    """The first member of 'shared', the ones every width has, that a base of 'base' bytes leaves out, "" where
    it leaves out none; None where it ends inside a member or holds none past struct_size's start."""
    if base <= 0 or base not in {size, *(at for _, at in members)}:
        return None
    return next((name for name, at in members if at >= base and name in shared), "")


def sized_by_programs(baselines: list[dict], layouts: dict) -> set[str]:
    """The structs of 'layouts' a function of 'baselines' takes, and those they point to."""
    asked = {name for baseline in baselines for door, said in baseline.get("functions", {}).items()
             if not HANDS_ON.fullmatch(door) for name in C_NAME.findall(said) if name in layouts}
    entries = {name: [baseline.get("types", {}).get(f"struct <{name}>", "") for baseline in baselines] for name in layouts}
    left = list(asked)
    while left:
        for entry in entries[left.pop()]:
            new = {name for name in POINTED_TO.findall(entry.rstrip("}")) if name in layouts} - asked
            asked |= new
            left += new
    return asked


def laid_out_at_filing(records: list[dict]) -> tuple[str, ...]:
    """The summaries of the breaks of the pending 'records' where one of them releases the major: the structs
    they name are laid out for the next one, whose baselines the filing writes."""
    if not any(record["release"] for record in records):
        return ()
    return tuple(record["summary"] for record in records if record["change"] == "break")


def base_findings(family: Family, rows: dict[str, tuple[int, int]], was: dict[str, tuple[int, int]],
                  baselines: list[dict], sources: dict[str, str], said: list[str],
                  unfiled: tuple[str, ...] = ()) -> list[str]:
    """What the table of struct bases 'rows' says wrong of the structs of 'family' (check 6g): 'was' is the
    base's table, 'sources' the family's doors by path, 'said' what each approved change tells a reader and
    'unfiled' those of laid_out_at_filing."""
    out = []
    mine = {name: row for name, row in rows.items() if name.startswith(family.sized)}
    for name, old in was.items():
        if not name.startswith(family.sized) or mine.get(name) == old or not untold(said, name):
            continue
        now = "has none now" if name not in mine else "is {}, {} now".format(*mine[name])
        out.append(f"{STRUCT_BASES}: the base of {name} was {old[0]}, {old[1]} and {now}: a program built before is "
                   f"sized by the old one, and no approved change (a meaning or a break) names `{name}`")
    layouts = sized_layouts(baselines)
    for name, row in mine.items():
        if not untold(list(unfiled), name):
            continue  # the baselines hold the layout before the break until its filing writes them
        widths = layouts.get(name, {})
        shared = set.intersection(*({member for member, _ in members} for laid in widths.values() for _, members in laid)) \
            if widths else set()
        ends = set()
        for base, word in zip(row, (8, 4)):
            for size, members in widths.get(word, ()):
                end = ends_at(base, size, members, shared)
                if end is None:
                    out.append(f"{STRUCT_BASES}: the base of {name} with a pointer of {word * 8} bits, {base}, is "
                               f"where none of its members begins, nor its end, {size}")
                else:
                    ends.add(end)
        if len(ends) > 1:
            out.append(f"{STRUCT_BASES}: the two bases of {name} end before different members: "
                       + ", ".join(end or "its end" for end in sorted(ends)))
    for name in sorted(sized_by_programs(baselines, layouts) - set(mine)):
        out.append(f"{STRUCT_BASES}: {name} is a struct a program sizes, and has no row")
    read = {a or b for text in sources.values() for a, b in BASE_READ.findall(text)}
    out += [f"{STRUCT_BASES}: no source of {family.name} reads the base of {name}: sized_in! or sized_out! states it"
            for name in mine if name not in read]
    out += [f"{path}: states the base of {name} by hand: sized_in! or sized_out! reads it from {STRUCT_BASES}"
            for path, text in sorted(sources.items()) for name in BASE_BY_HAND.findall(text)
            if name.startswith(family.sized)]
    return out


def reserved_members(name: str, structs: dict[str, list[tuple[str, str]]]) -> list[str]:
    """The reserved members of the struct 'name' of 'structs' (its members and their types), and those of each
    struct it holds, by their path from it."""
    out = []
    for member, kind in structs.get(name, []):
        if member.startswith("reserved"):
            out.append(member)
        elif re.fullmatch(r"[\w:]+", kind):  # held, not pointed to: a pointer's struct is read by its own door
            out += [f"{member}.{inner}" for inner in reserved_members(kind.rsplit("::", 1)[-1], structs)]
    return out


def reserved_findings(family: Family, sources: dict[str, str]) -> list[str]:
    """Each struct a door of 'family' reads (sized_in!) whose reserved members the macro does not name as the
    struct has them, and each with one that no test hands a door of (section Struct bases)."""
    listed: dict[str, set[str]] = {}
    for text in sources.values():
        for name, members in READ_IN.findall(text):
            if name.startswith(family.sized):
                listed.setdefault(name, set()).update(
                    member for member in map(str.strip, ATTRIBUTE.sub("", members).split(",")) if member)
    structs: dict[str, list[tuple[str, str]]] = {}
    for text in sources.values():
        for name, body in STRUCT_OF.findall(text):
            structs.setdefault(name, []).extend(STRUCT_MEMBER.findall(body))
    asked = {name for text in sources.values() for name in ASKED.findall(text)}
    out = []
    for name, said in sorted(listed.items()):
        if name not in structs:
            out.append(f"{name}: sized_in! names a struct no source of {family.name} declares")
            continue
        held = set(reserved_members(name, structs))
        out += [f"{name}: its reserved member {member} is not in sized_in!'s reserved list, so no door is asked "
                f"whether it refuses it set" for member in sorted(held - said)]
        out += [f"{name}: sized_in! names a reserved member {member} the struct does not have"
                for member in sorted(said - held)]
        if held and name not in asked:
            out.append(f"{name}: no test hands a door that reads it to the_size_rule_holds::<{name}>, so a door "
                       "that takes a reserved byte set is not seen")
    return out


def approved_words(base: dict | None, register: dict, records: list[dict]) -> list[str]:
    """What each approved change this tree makes tells a reader: the summaries of 'records' that are a
    meaning's or a break's, and those of the revisions of 'register' the base's 'base' has not,
    whose approval line says they were one's."""
    filed = register["revisions"][len(base["revisions"]):] if base is not None else []
    return ([record["summary"] for record in records if record["change"] in APPROVED]
            + [row["summary"] for row in filed
               if any(f"{opening}, approved by " in row["summary"] for opening in APPROVAL_OPENING.values())])


def _trees(read, families: tuple[Family, ...] = FAMILIES) -> dict[str, dict]:
    """Each family's register text, register and catalog by its name, read with 'read'."""
    trees = {}
    for family in families:
        text = read(family.register)
        if text is None:
            raise Refusal(f"{family.register}: no register")
        catalog_text = read(family.catalog)
        if catalog_text is None:
            raise Refusal(f"{family.catalog}: no catalog")
        trees[family.name] = {"family": family, "text": text, "register": read_register(text, family),
                              "catalog": family.read_catalog(catalog_text, str(family.catalog))}
    return trees


def corrected_register(root: Path, family: Family | None = None) -> dict:
    """The register of 'family' (the pico one by default) as the generated files of the checkout at
    'root' state it (stated_registers), with its pending corrections filed: what a reader of it is told
    on this tree (a manual built from it). Of the other pending records it says what `generate` has
    numbered; the rest are the landing's to number."""
    family = family or PICO
    if not pending_fs(root):
        text = read_fs(root)(family.register)
        if text is None:
            raise Refusal(f"{family.register}: no register")
        return read_register(text, family)
    numbered, stated = stated_registers(root, (family,))[family.name]
    if stated is numbered:
        return numbered
    return dict(stated, corrections=numbered.get("corrections", []))


def check(read, names: list[str], notes: dict[str, list[str]], bases: dict[str, str | None],
          documents: dict[str, list[str]], families: tuple[Family, ...] = FAMILIES,
          declared: str | None = None, sized: SizedDoors | None = None) -> list[str]:
    """The findings of a tree (section Check), read with 'read', whose pending records are 'names';
    'notes' are the files of each family that may hold a note of a revision (notes_fs), 'bases'
    the base's register of each family and 'documents' its package headers, baselines and
    sources of threads (documents_fs), each by the family's name; 'declared' is the base's
    declaration of the policies (CATALOG) and 'sized' what check 6g reads, or None to leave it out."""
    try:
        trees = _trees(read, families)
        records = pending_records(read, names, trees)
    except Refusal as err:
        return [str(err)]
    findings = []
    held_by = {family.name: {path: read(Path(path)) or "" for path in documents.get(family.name, [])}
               for family in families}
    everywhere = public_names({path: text for held in held_by.values() for path, text in held.items()
                               if path.endswith(".h")}, {"rows": []})
    for family in families:
        text, register, catalog = (trees[family.name][key] for key in ("text", "register", "catalog"))
        mine = [record for record in records if record["family"] == family.name]
        if text != render_register(register, family):
            findings.append(f"{family.register}: not in the form render_register writes")
        now = generated(register, family)
        numbered = assign(register, mine, family)
        preview = generated(numbered, family)
        have = {path: read(path) for path in now}
        if have != now and have != preview:
            want = preview if mine else now
            stale = [path.as_posix() for path in now if have[path] != want[path]]
            findings.append(f"{', '.join(stale)}: not what `abi_register.py generate` writes from the "
                            "register" + (" and the pending records" if mine else ""))
        retiring = {item for record in mine for item in record["retires"]}
        want_rows = {row["name"] for row in register["rows"] if row["retired"] is None} - retiring
        want_rows |= {item for record in mine for item in record["adds"]}
        held = "numbered by the register" if family.numbered else "held by the register"
        unheld = "no id numbers" if family.numbered else "no row of the register holds"
        for item in sorted(want_rows - set(catalog)):
            findings.append(f"{item}: {held} or added by a record, and no {family.catalog_noun}")
        for item in sorted(set(catalog) - want_rows):
            findings.append(f"{item}: a {family.catalog_noun} that {unheld} and no pending record adds")
        numbers = record_revisions(numbered)
        texts = {path: read(Path(path)) or "" for path in notes.get(family.name, []) if Path(path) not in now}
        for path, note_text in texts.items():
            findings += token_findings(path, note_text, numbers, family)
        findings += numbered_findings(texts, family)
        base_text = bases.get(family.name)
        base = None
        try:
            if base_text is not None:
                base = read_register(base_text, family, "the base's register")
                findings += growth_findings(base, register, family)
            if family.policies_of is not None and declared is not None:
                stated = read(CATALOG) or ""
                if stated != declared:
                    before, said = "the base's declaration", approved_words(base, register, mine)
                    answers = policy_answers(stated, str(CATALOG), family.policies_of)
                    findings += policy_findings(policy_answers(declared, before, family.policies_of), answers, said)
                    findings += profile_findings(profile_values(declared, before),
                                                 profile_values(stated, str(CATALOG)), answers, said)
            if sized is not None:
                doors = {path: read(Path(path)) or "" for path in sized.sources.get(family.name, [])}
                findings += reserved_findings(family, doors)
                table = read(STRUCT_BASES)
                was = struct_bases(sized.base, "the base's table") if sized.base is not None else {}
                if table is None and was:
                    raise Refusal(f"{STRUCT_BASES}: gone, and the base has it")
                if table is not None:
                    findings += base_findings(
                        family, struct_bases(table, str(STRUCT_BASES)), was,
                        [json.loads(body) for path, body in held_by[family.name].items()
                         if family.baselines and path.endswith(".json")],
                        doors, approved_words(base, register, mine),
                        laid_out_at_filing(mine))
                    findings += whole_base_findings(
                        family, shipped_headers(held_by[family.name], family), struct_bases(table, str(STRUCT_BASES)),
                        was, any(record.get("release") for record in records))
        except Refusal as err:
            findings.append(str(err))
        findings += told_findings(register, mine, family)
        held = held_by[family.name]
        findings += told_word_findings(register, mine, family, held)
        findings += header_word_findings(register, family, held)
        findings += unnumbered_word_findings(register, family, held)
        findings += undeclared_findings(family, held, everywhere)
        findings += layout_findings(shipped_headers(held, family))
        # Two families' libraries share an engine, whose role is one finding.
        findings += [finding for finding in role_findings(
            {path: text for path, text in held.items() if path.endswith(".rs")}) if finding not in findings]
    return findings


def told_findings(register: dict, records: list[dict], family: Family) -> list[str]:
    """Each approval line out of section Approvers in what a revision of 'family' says to a reader,
    'register' with the corrections among 'records' filed (check 6a)."""
    told = assign(register, [record for record in records if record["change"] == CORRECTION], family)
    return [f"{family.register}: revision {row['revision']} tells a reader {why}: a correction names "
            "its approver by role"
            for row in told["revisions"] for why in approval_line_findings(shown_summary(told, row["revision"]))]


def told_word_findings(register: dict, records: list[dict], family: Family, documents: dict[str, str]) -> list[str]:
    """Each internal name (section Public words) in what a revision of 'family' says to a reader,
    'register' with the corrections among 'records' filed, in the reasons its baselines record for
    it, the corrections' own in their place, and in what each of 'records' will say (check 6b);
    'documents' are the texts of documents_fs, by path."""
    headers = shipped_headers(documents, family)
    if not headers:
        return [f"{family.headers}: no package header to read the public names of {family.name} from"]
    public = public_names(headers, register) | retired_names(
        [row["summary"] for row in register["revisions"]]
        + [record["summary"] for record in records if record["change"] == "break"])
    out = []
    for record in records:
        said = "\n".join(text for text in (record["summary"], approval(record), record["baseline_reason"]) if text)
        out += [f"{(PENDING / record['name']).as_posix()}.toml: tells a reader {word}: say it in public names"
                for word in internal_words(said, public)]
    fixes = [record for record in records if record["change"] == CORRECTION]
    told = assign(register, fixes, family)
    # A pending correction's own words are judged above, in the file that says them.
    pending = {record["corrects"] for record in fixes if record["summary"] is not None}
    for row in told["revisions"]:
        if row["revision"] not in pending:
            out += [f"{family.register}: revision {row['revision']} tells a reader {word}: a correction says "
                    "it in public names" for word in internal_words(shown_summary(told, row["revision"]), public)]
    restated = {record["corrects"] for record in fixes if record["baseline_reason"] is not None}
    recorded: dict[tuple[int, str], int] = {}
    for path, text in sorted(documents.items()):
        if not path.endswith(".json"):
            continue
        for change in json.loads(text).get("changes", []):
            if change.get("revision") not in restated:
                for word in internal_words(change.get("reason") or "", public):
                    at = (change.get("revision"), word)
                    recorded[at] = recorded.get(at, 0) + 1
    out += [f"{family.baselines}: the reason {count} baseline(s) record for revision {revision} tells a reader "
            f"{word}: a correction states another (baseline_reason)"
            for (revision, word), count in sorted(recorded.items(), key=str)]
    return out


def filing_findings(register: dict, records: list[dict], family: Family, documents: dict[str, str]) -> list[str]:
    """What filing 'records' would bring of checks 6a and 6b, that the filed rows of 'register' do not
    say already: the words a filing refuses, since the row they make is never written again."""
    def found(filed: list[dict]) -> list[str]:
        return told_findings(register, filed, family) + told_word_findings(register, filed, family, documents)
    before = found([])
    return [finding for finding in found(records) if finding not in before]


def shown_revisions(register: dict) -> list[dict]:
    """Each revision of 'register' as a reader is told it (--shown)."""
    return [{"revision": row["revision"], "major": row["major"],
             "summary": shown_summary(register, row["revision"])} for row in register["revisions"]]


def generate(root: Path, families: tuple[Family, ...] = FAMILIES) -> list[str]:
    """Write the generated files from the registers and the pending records; the ones written."""
    read = read_fs(root)
    trees = _trees(read, families)
    records = pending_records(read, pending_fs(root), trees)
    written = []
    for family in families:
        for path, text in generated(assign(trees[family.name]["register"], records, family), family).items():
            if read(path) != text:
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text, encoding="utf-8")
                written.append(path.as_posix())
    return written


def records_fs(root: Path, family: str = DEFAULT_FAMILY,
               families: tuple[Family, ...] = FAMILIES) -> list[dict]:
    """The pending records of 'family' in the checkout at 'root', every record held to the rules of
    a record: what capi_abi_baseline_gate.py holds to the pico headers."""
    read = read_fs(root)
    return [record for record in pending_records(read, pending_fs(root), _trees(read, families))
            if record["family"] == family]


def stated_registers(root: Path, families: tuple[Family, ...] = FAMILIES) -> dict[str, tuple[dict, dict]]:
    """Of each of 'families', by its name, the register with the pending records of the checkout at
    'root' numbered as a landing on it would number them, and the register as the checkout's generated
    files state it: that one when `generate` has numbered them (a verification tree, section 6.1 of
    the design), else as filed."""
    read = read_fs(root)
    trees = _trees(read, families)
    beside = {family.name for family in FAMILIES if family not in families}
    names = [name for name in pending_fs(root)
             if not beside or _toml(read(PENDING / f"{name}.toml") or "", f"{name}.toml").get(
                 "family", DEFAULT_FAMILY) not in beside]
    records = pending_records(read, names, trees)
    out = {}
    for family in families:
        filed = trees[family.name]["register"]
        preview = assign(filed, records, family)
        numbered = all(read(path) == text for path, text in generated(preview, family).items())
        out[family.name] = (preview, preview if numbered else filed)
    return out


def stated_register(root: Path, family: str, families: tuple[Family, ...] = FAMILIES) -> dict:
    """The register of 'family' as the generated files of the checkout at 'root' state it
    (stated_registers). What a gate of the built library pins."""
    return stated_registers(root, families)[family][1]


def file_tree(root: Path, write_baselines, families: tuple[Family, ...] = FAMILIES,
              restate_baselines=None) -> list[tuple[str, dict]]:
    """File the pending records of the checkout at 'root', as a landing does (section Filing): the
    family and revision row of each family it filed, none when there is no pending record and
    nothing is written. 'write_baselines(root, reason)' writes the pico baselines from the headers
    as they now stand and raises Refusal when it cannot; 'restate_baselines(root, revision,
    reason)' writes a correction's baseline_reason into them (section Corrections), by default
    with the baseline gate. On any refusal every file is put back as it was."""
    restate_baselines = restate_baselines or restate_baselines_with_the_gate
    read = read_fs(root)
    trees = _trees(read, families)
    records = pending_records(read, pending_fs(root), trees)
    if not records:
        return []
    added = [finding for family in families if (mine := [r for r in records if r["family"] == family.name])
             for finding in filing_findings(trees[family.name]["register"], mine, family,
                                            {path: read(Path(path)) or "" for path in told_documents_fs(root, family)})]
    if added:
        raise Refusal("; ".join(added))
    writes: dict[Path, str] = {}
    filed_rows: list[tuple[str, dict]] = []
    baselines: list[tuple[Path, str | None]] = []
    restates: list[tuple[Path, int, str]] = []
    for family in families:
        mine = [record for record in records if record["family"] == family.name]
        filed = assign(trees[family.name]["register"], mine, family) if mine else trees[family.name]["register"]
        # A family with no record is written too: the action runs where only its inputs stand, and bx takes an
        # output that is not there after it for one the filing removed.
        writes.update(generated(filed, family))
        if not mine:
            continue
        writes[family.register] = render_register(filed, family)
        fixes = [(family.name, row) for row in filed["corrections"]
                 if row["records"] and set(row["records"]) <= {record["name"] for record in mine}]
        if family.baselines is not None:
            restates += [(family.baselines, record["corrects"], record["baseline_reason"])
                         for record in mine if record["baseline_reason"] is not None]
        if all(record["change"] == CORRECTION for record in mine):
            filed_rows += fixes
            continue
        row = filed["revisions"][-1]
        filed_rows.append((family.name, row))
        filed_rows += fixes
        if family.baselines is not None:
            breaks = [f"{record['name']}: {approval(record).strip()}" for record in mine
                      if record["change"] == "break"]
            baselines.append((family.baselines, "; ".join(breaks) or None))
    gone = [PENDING / f"{record['name']}.toml" for record in records]
    directories = {directory for directory, _ in baselines} | {directory for directory, _, _ in restates}
    in_baselines = {path.relative_to(root) for directory in directories
                    for path in (root / directory).glob("*") if path.is_file()}
    held = sorted(set(writes) | set(gone) | in_baselines)
    before = {path: (root / path).read_bytes() if (root / path).is_file() else None for path in held}
    try:
        for path, text in writes.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        for _, reason in baselines:
            write_baselines(root, reason)
        for _, revision, reason in restates:
            restate_baselines(root, revision, reason)
        for path in gone:
            (root / path).unlink()
    except BaseException:
        for directory in sorted(directories):
            for path in sorted((root / directory).glob("*")):
                if path.is_file() and path.relative_to(root) not in before:
                    path.unlink()
        for path, data in before.items():
            if data is None:
                (root / path).unlink(missing_ok=True)
            else:
                (root / path).write_bytes(data)
        raise
    return filed_rows


def write_baselines_with_the_gate(root: Path, reason: str | None) -> None:
    """The baselines written by `capi_abi_baseline_gate.py --write`, judged against the ones the
    tree holds; a refusal of the gate, or a compiler it lacks, is a Refusal."""
    command = [sys.executable, "-I", "-B", str(root / "scripts/lib/capi_abi_baseline_gate.py"), "--write"]
    if reason:
        command += ["--reason", reason]
    done = subprocess.run(command, cwd=root)
    if done.returncode != 0:
        raise Refusal(f"capi_abi_baseline_gate.py --write exited {done.returncode}: the baselines "
                      "are not written, so nothing is filed")


def restate_baselines_with_the_gate(root: Path, revision: int, reason: str) -> None:
    """A correction's baseline_reason written by `capi_abi_baseline_gate.py --restate` into each
    baseline that records a change of 'revision'; a refusal of the gate is a Refusal."""
    command = [sys.executable, "-I", "-B", str(root / "scripts/lib/capi_abi_baseline_gate.py"),
               "--restate", str(revision), "--reason", reason]
    done = subprocess.run(command, cwd=root)
    if done.returncode != 0:
        raise Refusal(f"capi_abi_baseline_gate.py --restate {revision} exited {done.returncode}: the "
                      "baselines are not restated, so nothing is filed")


def landing_message(root: Path = ROOT) -> str:
    """The subject of the commit each landing ends with, which bx.toml gives the queue's integrator."""
    said = re.findall(r'^derive_message\s*=\s*"([^"\n]+)"$', (root / "bx.toml").read_text(encoding="utf-8"), re.M)
    if len(said) != 1:
        raise Refusal(f"bx.toml states {len(said)} derive_message rows, and a landing is told by the one")
    return said[0]


def landed_before(rev: str, message: str, root: Path = ROOT) -> str | None:
    """The last landing the commit 'rev' holds before itself, a landing being told by its 'message': what an
    item, a landing's candidate and a commit of main each grew from. None where the clone holds none."""
    # Each landing holds the ones before it, so the first of them in this order is the last to have landed.
    done = subprocess.run(["git", "log", "--topo-order", "--format=%H%x09%s", rev], cwd=root,
                          capture_output=True, text=True, errors="replace")
    if done.returncode != 0:
        return None
    for line in done.stdout.splitlines()[1:]:
        commit, _, subject = line.partition("\t")
        if subject == message:
            return commit
    return None


#: What is said for the last landing where the clone holds none: a name git resolves to nothing, so a gate given it as its base
#: says it had none.
NO_LANDING = "no-landing-in-this-clone"


def base_name(root: Path = ROOT) -> str:
    """The name of the last landing before the checkout of 'root'."""
    return landed_before("HEAD", landing_message(root), root) or NO_LANDING


def base_register(family: Family, base: str | None) -> tuple[str | None, str]:
    """The register of 'family' at the landing 'base', and what was compared."""
    if base is None:
        return None, "this clone holds no landing before the commit: what the tree grew from is not judged"
    text = read_git(f"{base}:")(family.register)
    if text is None:
        return None, f"the landing {base[:10]} holds no register: nothing it grew from"
    return text, f"the register grew from the landing {base[:10]}"


def read_git(spec: str, root: Path = ROOT):
    """The reader of the index (spec ':'), by `git show`, or of a commit ('<rev>:'), whose files one process
    of git answers: a check reads hundreds."""
    if spec != ":":
        try:
            tree = git_tree.GitTree(root, spec[:-1])
        except git_tree.GitError as err:
            raise Refusal(str(err)) from err
        return lambda path: tree.text(path.as_posix())

    def read_blob(path: Path) -> str | None:
        done = subprocess.run(["git", "show", f"{spec}{path.as_posix()}"], cwd=root,
                              capture_output=True, text=True, encoding="utf-8")
        return done.stdout if done.returncode == 0 else None
    return read_blob


def pending_git(spec: str, root: Path = ROOT) -> list[str]:
    if spec == ":":
        command = ["git", "ls-files", "--", PENDING.as_posix()]
    else:
        command = ["git", "ls-tree", "-r", "--name-only", spec[:-1], "--", PENDING.as_posix()]
    done = subprocess.run(command, cwd=root, capture_output=True, text=True)
    if done.returncode != 0:
        raise Refusal(f"{' '.join(command)} exited {done.returncode}")
    paths = [Path(line) for line in done.stdout.splitlines() if line]
    return sorted(path.stem for path in paths if path.parent == PENDING and path.suffix == ".toml")


def _holding_git(spec: str, words: tuple[str, ...], directories: tuple[Path, ...], root: Path) -> list[str]:
    """The files of 'directories' that hold one of 'words' in the index (spec ':') or a commit."""
    index, rev = (["--cached"], []) if spec == ":" else ([], [spec[:-1]])
    done = subprocess.run(["git", "grep", "-l", *index, "-F", *(arg for word in words for arg in ("-e", word)),
                           *rev, "--", *(directory.as_posix() for directory in directories)],
                          cwd=root, capture_output=True, text=True)
    if done.returncode not in (0, 1):
        raise Refusal(f"git grep for {' and '.join(words)} exited {done.returncode}")
    return [line.split(":", 1)[1] if spec != ":" else line for line in done.stdout.splitlines() if line]


def notes_git(spec: str, family: Family | None = None, root: Path = ROOT) -> list[str]:
    return sorted(path for path in _holding_git(spec, NOTE_WORDS, (family or PICO).token_dirs, root)
                  if Path(path).suffix in TOKEN_SUFFIXES)


def documents_git(spec: str, family: Family | None = None, root: Path = ROOT) -> list[str]:
    """documents_fs of the index (spec ':') or of a commit ('<rev>:') of the repository at 'root'."""
    family = family or PICO
    kinds = _documents(family)
    listing = ["ls-files"] if spec == ":" else ["ls-tree", "-r", "--name-only", spec[:-1]]
    command = ["git", *listing, "--", *(directory.as_posix() for directory, _ in kinds)]
    done = subprocess.run(command, cwd=root, capture_output=True, text=True)
    if done.returncode != 0:
        raise Refusal(f"{' '.join(command)} exited {done.returncode}")
    shipped = [path for path in done.stdout.splitlines()
               if any(Path(path).is_relative_to(directory) and path.endswith(suffix) for directory, suffix in kinds)]
    named = [path for path in _holding_git(spec, THREAD_WORDS, family.thread_sources, root) if THREAD_SOURCE_RE.match(path)]
    defining = [path for path in _holding_git(spec, DEFINES_API, family.token_dirs, root) if path.endswith(".rs")]
    return sorted({*shipped, *named, *defining})


def doors_git(spec: str, family: Family, root: Path = ROOT) -> list[str]:
    """doors_fs of the index (spec ':') or of a commit."""
    return sorted(path for path in _holding_git(spec, BASE_WORDS, family.token_dirs, root) if path.endswith(".rs"))


def added_findings(root: Path, base: str, head: str, families: tuple[Family, ...] = FAMILIES) -> list[str]:
    """The findings of the commit 'head' of the repository at 'root' that the commit 'base' it grew
    from has not (--added): a finding of both is the base's, and refuses no change that stands on it.
    And its additions that add no name (nameless_additions), which its landing would refuse to file."""
    def found(rev: str, bases: dict[str, str | None], declared: str | None = None,
              table: str | None = None) -> list[str]:
        spec = f"{rev}:"
        return check(read_git(spec, root), pending_git(spec, root),
                     {family.name: notes_git(spec, family, root) for family in families}, bases,
                     {family.name: documents_git(spec, family, root) for family in families}, families, declared,
                     SizedDoors(table, {family.name: doors_git(spec, family, root) for family in families}))
    at_base = read_git(f"{base}:", root)
    mine = found(head, {family.name: at_base(family.register) for family in families}, at_base(CATALOG),
                 at_base(STRUCT_BASES))
    # The base is asked only of a finding, as a check takes seconds and most changes bring none.
    before = found(base, {}) if mine else []
    return ([finding for finding in mine if finding not in before]
            + [finding for family in families for finding in nameless_additions(root, base, head, family)])


#: What may give a name to the surface capi_abi_baseline_gate.py reads beside the code of the headers, each
#: read as it stands: the ids and macros of the declaration (a limit's id is a macro of the header a build
#: writes), the lines of the profiles, and whole, by their objects, zenoh-pico and the stamp of the default
#: build. The programs that write that header are read against the item's base alone: they move often, and a
#: name one gave without a record was refused at its own landing.
DECLARED_NAME = re.compile(r"^\s*id\s*=\s*\"([^\"\n]+)\"|\b(Z(?:EXT|P)?_[A-Z]\w*)", re.M)
PROFILES = "configs"
NAMING_OBJECTS = ("vendor/zenoh-pico", "scripts/lib/abi_stamp_gate.py")
NAMING_PROGRAMS = ("scripts/lib/wz_config.py", "scripts/lib/pico_windows_package.py")


def surface_names(tree: git_tree.GitTree, family: Family) -> set[object]:
    """What names the surface of 'family' in 'tree': a tree that has nothing another lacks adds no name to it."""
    headers = {path: tree.text(path) or "" for path in tree.under(family.headers.as_posix()) if path.endswith(".h")}
    names: set[object] = set()
    for path, text in headers.items():
        if Path(path).name not in UNSHIPPED:
            # Each occurrence in its header is a name of its own: a member appended to one struct may bear a
            # name that another struct or header has already, and is still new to the surface.
            seen = collections.Counter(C_NAME.findall(C_COMMENT.sub(" ", text)))
            names.update((path, name, nth) for name, count in seen.items() for nth in range(count))
    names.update(DECLARED_NAME.findall(tree.text(family.catalog.as_posix()) or ""))
    names.update((path, line) for path in tree.under(PROFILES) for line in (tree.text(path) or "").splitlines())
    return names | objects_of(tree, NAMING_OBJECTS)


def objects_of(tree: git_tree.GitTree, paths: tuple[str, ...]) -> set[object]:
    return {(path, tree.entries[path].oid) for path in paths if path in tree.entries}


def nameless_additions(root: Path, base: str, head: str, family: Family) -> list[str]:
    """The pending additions of 'family' the commit 'head' holds that give no row, turn nothing on and add
    no name, which the landing refuses to file (capi_abi_baseline_gate.py, section Declared changes), in the
    form that needs no compiler: no name of the headers is new since the commit that last wrote the baselines
    the landing compares them with, and nothing else moved that names one (surface_names). A name that is
    new and no part of the surface, as a parameter's, is left to the landing, and so is a family with no
    baselines."""
    if family.baselines is None:
        return []
    now = git_tree.GitTree(root, head)
    kept = []
    for name in pending_git(f"{head}:", root):
        try:
            data = _toml(now.text(f"{PENDING.as_posix()}/{name}.toml") or "", name)
        except Refusal:
            return []  # check says why it does not read
        if data.get("family", DEFAULT_FAMILY) == family.name and data.get("change") == "addition":
            if data.get("adds") or data.get("turns_on"):
                return []
            kept.append(name)
    if not kept:
        return []
    done = subprocess.run(["git", "log", "-1", "--format=%H", base, "--", f"{family.baselines.as_posix()}/*.json"],
                          cwd=root, capture_output=True, text=True)
    written = done.stdout.strip()
    if done.returncode != 0 or not written:
        return []
    if surface_names(now, family) - surface_names(git_tree.GitTree(root, written), family) \
            or objects_of(now, NAMING_PROGRAMS) != objects_of(git_tree.GitTree(root, base), NAMING_PROGRAMS):
        return []
    return [f"{', '.join((PENDING / f'{name}.toml').as_posix() for name in kept)}: change = \"addition\", and no name "
            f"of a header is new since the baselines were last written ({written[:10]}) and it gives no row and turns "
            "no capability on, so the landing refuses to file it: a change of what a door does is change = "
            "\"meaning\", with its reason and its approver (section Approvers)"]


def landed_findings(names: list[str]) -> list[str]:
    """Check 7 of a commit to land on main, whose pending records are 'names'."""
    return [f"{(PENDING / name).as_posix()}.toml: a pending record on main; the landing files it "
            "(scripts/abi-file.sh) and deletes it" for name in names]


# ---------------------------------------------------------------------------------------------
# Selftest

#: The header of the pico ABI a comment of the generated one sends a program to.
PRESENT_H = Path(ZEXT_INCLUDE, "zext/version.h")
PRESENT_FIXTURE = {PRESENT_H: "int zext_capability_present(int capability);\n"}
CATALOG_FIXTURE = "".join(
    f'[[capability]]\nid = "{name}"\nabis = {json.dumps(abis)}\n\n'
    for name, abis in (("alpha", ["core", "pico"]), ("beta", ["pico"]), ("core-only", ["core"]),
                       ("delta", ["pico"]), ("epsilon", ["pico", "c"])))


def fixture_register() -> dict:
    return {"released": [],
            "revisions": [{"revision": 1, "major": 1, "records": None, "summary": "First.\n"},
                          {"revision": 2, "major": 1, "records": None, "summary": "Second.\n"}],
            "rows": [{"id": 1, "name": "alpha", "since": None, "retired": None},
                             {"id": 2, "name": "beta", "since": None, "retired": None},
                             {"id": 3, "name": "gamma", "since": 1, "retired": 2}],
            "corrections": []}


def record_text(change: str = "addition", **keys: object) -> str:
    out = f"summary = '''\nWhat it does.\n'''\nchange = \"{change}\"\n"
    for key, value in keys.items():
        out += f"{key} = {json.dumps(value)}\n"
    return out


def selftest() -> int:
    failed = 0
    total = 0

    def arm(name: str, ok: bool, detail: object = "") -> None:
        nonlocal failed, total
        total += 1
        failed += 0 if ok else 1
        print(f"  {'ok  ' if ok else 'FAIL'} {name}" + ("" if ok else f": {detail}"))

    def refused(text_or_call, needle: str) -> tuple[bool, str]:
        try:
            text_or_call()
        except Refusal as err:
            return needle in str(err), str(err)
        return False, "not refused"

    base = fixture_register()
    text = render_register(base)
    arm("the register reads back as it is written", read_register(text) == base, text)
    arm("a written register is written again byte for byte", render_register(read_register(text)) == text)
    head = PICO_HEAD + 'family = "capi-pico"\nreleased_majors = []\n'
    row1 = "\n[[revision]]\nrevision = 1\nmajor = 1\nsummary = '''\nFirst.\n'''\n"
    register_refusals = [
        ("an unknown key", head + "next_id = 4\n" + row1, "unknown key(s) next_id"),
        ("another family", head.replace("capi-pico", "capi-c") + row1, "not 'capi-pico'"),
        ("no revision row", head, "no [[revision]] row"),
        ("a revision out of order", head + row1.replace("revision = 1", "revision = 2"), "one by one"),
        ("a first major other than 1", head + row1.replace("major = 1", "major = 2"), "1 at the first"),
        ("a major that moves by two", head + row1 + row1.replace("1\nmajor = 1", "2\nmajor = 3"),
         "or one more"),
        ("a major that moves back", text.replace("revision = 2\nmajor = 1", "revision = 2\nmajor = 0"),
         "or one more"),
        ("an id given twice", text.replace("id = 2\n", "id = 1\n"), "each given once"),
        ("a name given twice", text.replace('name = "beta"', 'name = "alpha"'), "one row"),
        ("a retired mark past the last revision", text.replace("retired = 2", "retired = 3"),
         "no revision of the register"),
        ("a retired mark not after since", text.replace("since = 1", "since = 2"), "not after"),
        ("a released major past the major", text.replace("released_majors = []", "released_majors = [2]"),
         "past the major"),
        ("unsorted released majors", text.replace("released_majors = []", "released_majors = [1, 1]"),
         "ascending"),
    ]
    for name, bad, needle in register_refusals:
        ok, detail = refused(lambda bad=bad: read_register(bad), needle)
        arm(f"register: {name} is refused", ok, detail)

    catalog = catalog_pico(CATALOG_FIXTURE)

    def pico_trees(register: dict) -> dict[str, dict]:
        return {PICO.name: {"family": PICO, "register": register, "catalog": catalog}}

    arm("the catalog's pico capabilities are read in order", catalog == ["alpha", "beta", "delta", "epsilon"],
        catalog)
    record_refusals = [
        ("an unknown key", "r", record_text(round=4), "unknown key(s) round"),
        ("no summary", "r", 'change = "addition"\n', "summary missing"),
        ("no change", "r", "summary = '''\nx\n'''\n", "change missing"),
        ("a change of no kind", "r", record_text("rename"), "one of addition, meaning, break"),
        ("a break with no reason", "r", record_text("break"), "a break names its reason"),
        ("a break with no approval", "r", record_text("break", reason="why"), "names who approved it"),
        ("a meaning with no reason", "r", record_text("meaning", approved_by="the owner"), "a meaning names its reason"),
        ("a meaning with no approval", "r", record_text("meaning", reason="why"), "names who approved it"),
        ("an approval on two lines", "r", record_text("meaning", reason="why", approved_by="a\nb"),
         "on one line"),
        ("an addition with a reason", "r", record_text(reason="why"), "has no reason"),
        ("an addition with an approval", "r", record_text(approved_by="the owner"), "has no approved_by"),
        ("an id the catalog lacks", "r", record_text(adds=["zeta"]), "does not hold"),
        ("an id of the core alone", "r", record_text(adds=["core-only"]), "does not hold"),
        ("an id the register numbered", "r", record_text(adds=["alpha"]), "numbered as id 1"),
        ("an id added twice", "r", record_text(adds=["delta", "delta"]), "each once"),
        ("a retire of an id never numbered", "r", record_text(retires=["delta"]), "never numbered"),
        ("a retire of a retired id", "r", record_text(retires=["gamma"]), "revision 2 retired"),
        ("a release that is not true or false", "r", record_text(release="yes"), "true or false"),
        ("a turn-on of an id never numbered", "r", record_text(turns_on=["delta"]), "never numbered"),
        ("a turn-on of a retired id", "r", record_text(turns_on=["gamma"]), "which is retired"),
        ("a turn-on of an id it retires", "r",
         record_text("break", reason="why", approved_by="the owner", retires=["beta"], turns_on=["beta"]),
         "which is retired"),
        ("a turn-on of an id it adds", "r", record_text(adds=["delta"], turns_on=["delta"]), "adds names it"),
        ("a turn-on named twice", "r", record_text(turns_on=["alpha", "alpha"]), "each once"),
        ("a turn-on under a meaning", "r",
         record_text("meaning", reason="why", approved_by="the owner", turns_on=["alpha"]),
         "turns_on is a record's of change addition or break"),
        ("a name of capitals", "Big", record_text(), "lowercase"),
        ("an approver named by a session", "r",
         record_text("break", reason="why", approved_by="watching-zenoh-dll (coordinator), 2026-12-09"),
         "which is no role"),
        ("an approver named by the workflow", "r",
         record_text("meaning", reason="why", approved_by="the coordinator"), "which is no role"),
        ("an approver with the workflow beside a role", "r",
         record_text("meaning", reason="why", approved_by="coordinator, delegated by owner 2026-12-05"),
         "which is no role"),
        ("a role whose date is not after a comma", "r",
         record_text("break", reason="why", approved_by="the owner 2026-12-09"), "which is no role"),
        ("a summary whose approval line names a session", "r",
         record_text().replace("What it does.", "What it does.\nA break, approved by main session: why"),
         "its summary says approved by 'main session'"),
        ("a baseline reason of a break", "r",
         record_text("break", reason="why", approved_by="the owner", baseline_reason="a: why"),
         "is a correction's"),
    ]
    for name, stem, bad, needle in record_refusals:
        ok, detail = refused(lambda stem=stem, bad=bad: read_record(bad, stem, pico_trees(base)), needle)
        arm(f"record: {name} is refused", ok, detail)
    roles = [read_record(record_text("break", reason="why", approved_by=who), "r", pico_trees(base))["approved_by"]
             for who in ("the owner", "the owner, 2026-12-09", "the owner's delegate",
                         "the owner's delegate, 2026-12-10")]
    arm("record: an approver named by role, with or without its date, is read",
        roles == ["the owner", "the owner, 2026-12-09", "the owner's delegate", "the owner's delegate, 2026-12-10"],
        roles)
    released = dict(base, released=[1])
    ok, detail = refused(lambda: read_record(record_text(release=True), "r", pico_trees(released)),
                         "records as released")
    arm("record: a release of a released major is refused", ok, detail)

    def record(name: str, change: str = "addition", **keys: object) -> dict:
        return read_record(record_text(change, **keys), name, pico_trees(base))

    turned = record("turned", turns_on=["alpha"])
    numbered = assign(base, [turned])
    arm("record: a turn-on of a numbered capability is read, and numbers a revision and no row",
        turned["turns_on"] == ["alpha"] and record("plain")["turns_on"] == []
        and numbered["revisions"][-1]["records"] == ["turned"] and numbered["rows"] == base["rows"],
        (turned, numbered["rows"]))
    arm("assign: no record changes nothing", assign(base, []) == base)
    one = assign(base, [record("one", adds=["delta"])])
    arm("assign: one record is the next revision, its id the next after the retired one",
        one["revisions"][-1]["revision"] == 3 and one["revisions"][-1]["records"] == ["one"]
        and one["rows"][-1] == {"id": 4, "name": "delta", "since": 3, "retired": None}, one)
    two = assign(base, [record("a-one", adds=["delta"]), record("b-two", adds=["epsilon"])])
    arm("assign: two records are one revision, ids in record-name order",
        [r["revision"] for r in two["revisions"]] == [1, 2, 3]
        and [(c["id"], c["name"]) for c in two["rows"][3:]] == [(4, "delta"), (5, "epsilon")]
        and two["revisions"][-1]["summary"] == "What it does.\n\nWhat it does.\n", two)
    arm("record_revisions: each record is the revision it was filed in, a revision with none none",
        record_revisions(two) == {"a-one": 3, "b-two": 3}, record_revisions(two))
    named_two = dict(two, corrections=[
        {"revision": 1, "records": ["first-door"], "summary": None, "reason": "why\n", "approved_by": "the owner"},
        {"revision": 3, "records": ["late-fix"], "summary": "Third.\n", "reason": "why\n",
         "approved_by": "the owner"}])
    arm("record_revisions: a correction of a revision that lists no record names it, and one of a "
        "revision that lists its records does not",
        record_revisions(named_two) == {"a-one": 3, "b-two": 3, "first-door": 1}, record_revisions(named_two))
    numbers = record_revisions(two)
    arm("resolve: a token takes the revision of the record it names, every one in the text",
        resolve("Since " + token_of("a-one") + "; and " + token_of("b-two") + ".", numbers)
        == "Since 3; and 3.")
    arm("resolve: a text with no token is as it was", resolve("Since revision 2.\r\n", numbers)
        == "Since revision 2.\r\n")
    for name, bad in (("a token that names no record", "x " + TOKEN + " y"),
                      ("a token naming a record of no revision", token_of("gone")),
                      ("a token of an empty name", TOKEN + "()")):
        ok, detail = refused(lambda bad=bad: resolve(bad, numbers), "names no record")
        arm(f"resolve: {name} is refused", ok, detail)
    retire = assign(base, [record("r", retires=["beta"])])
    arm("assign: a retire marks the row with the new revision and keeps its id",
        retire["rows"][1] == {"id": 2, "name": "beta", "since": None, "retired": 3}, retire)
    unreleased = assign(base, [record("a", "break", reason="why", approved_by="the owner"),
                               record("b", "break", reason="why", approved_by="the owner")])
    arm("assign: breaks of an unreleased major leave the major", unreleased["revisions"][-1]["major"] == 1)
    moved = assign(released, [read_record(record_text("break", reason="why", approved_by="the owner"), "a",
                                          pico_trees(released))])
    arm("assign: a break of a released major moves it by one", moved["revisions"][-1]["major"] == 2)
    meant = assign(released, [read_record(record_text("meaning", reason="Sends in place.", approved_by="the owner"),
                                          "m", pico_trees(released))])
    arm("assign: a meaning of a released major moves the revision and leaves the major",
        meant["revisions"][-1]["revision"] == 3 and meant["revisions"][-1]["major"] == 1, meant)
    arm("assign: the row keeps the kind, the approval and the reason of a meaning",
        meant["revisions"][-1]["summary"]
        == "What it does.\nA change of meaning, approved by the owner: Sends in place.\n",
        meant["revisions"][-1]["summary"])
    mixed = assign(base, [record("a", adds=["delta"]), record("b", "break", reason="why", approved_by="the owner")])
    arm("assign: an addition's summary carries no approval line",
        mixed["revisions"][-1]["summary"]
        == "What it does.\n\nWhat it does.\nA break, approved by the owner: why\n",
        mixed["revisions"][-1]["summary"])
    arm("approval: each kind an approver approves opens its line with words of its own, and a "
        "break's line is a sentence, not the kind set into a frame",
        set(APPROVAL_OPENING) == set(APPROVED)
        and approval({"change": "break", "approved_by": "the owner", "reason": "why"})
        == "A break, approved by the owner: why\n"
        and approval({"change": "meaning", "approved_by": "the owner", "reason": "why"})
        == "A change of meaning, approved by the owner: why\n"
        and approval({"change": "addition", "approved_by": None, "reason": None}) == "")
    shipped = assign(base, [record("a", release=True)])
    arm("assign: a release records the major", shipped["released"] == [1]
        and shipped["revisions"][-1]["major"] == 1)
    a_first = assign(assign(base, [record("lane-a", adds=["delta"])]),
                     [read_record(record_text(adds=["epsilon"]), "lane-b",
                                  pico_trees(assign(base, [record("lane-a", adds=["delta"])])))])
    b_first = assign(assign(base, [record("lane-b", adds=["epsilon"])]),
                     [read_record(record_text(adds=["delta"]), "lane-a",
                                  pico_trees(assign(base, [record("lane-b", adds=["epsilon"])])))])
    arm("assign: two lanes from one base are numbered in the order they land",
        [(c["id"], c["name"]) for c in a_first["rows"][3:]] == [(4, "delta"), (5, "epsilon")]
        and [(c["id"], c["name"]) for c in b_first["rows"][3:]] == [(4, "epsilon"), (5, "delta")]
        and a_first["revisions"][-1]["revision"] == b_first["revisions"][-1]["revision"] == 4)

    files = generated(base)
    header = files[REVISION_H]
    arm("generate: the header states the last revision and major",
        "#define ZEXT_ABI_REVISION 2\n" in header and "#define ZEXT_ABI_MAJOR 1\n" in header, header)
    arm("generate: the header defines the live ids and lists the retired one",
        "#define ZEXT_CAP_BETA ((zext_capability_t)2)\n" in header and "ZEXT_CAP_GAMMA" not in header
        and " *   3  gamma, revision 2 */\n" in header, header)
    arm("generate: the Rust constants are the package script's lines",
        "pub const WZ_CAPI_PICO_ABI_REVISION: u32 = 2;\n" in files[REVISION_RS]
        and "pub const WZ_CAPI_PICO_RELEASED_MAJORS: &[u32] = &[];\n" in files[REVISION_RS],
        files[REVISION_RS])
    arm("generate: the table rows are the live ids, the retired ones apart",
        'capabilities! {\n    1 "alpha"\n    2 "beta"\n}\n' in files[CAPABILITIES_RS]
        and 'retired_capabilities! {\n    3 "gamma"\n}\n' in files[CAPABILITIES_RS], files[CAPABILITIES_RS])
    none_retired = generated(dict(base, rows=base["rows"][:2], released=[1]))
    arm("generate: no retired id and a released major",
        "/* No capability id has been retired. */\n" in none_retired[REVISION_H]
        and "retired_capabilities! {}\n" in none_retired[CAPABILITIES_RS]
        and "= &[1];\n" in none_retired[REVISION_RS])
    told = dict(base, revisions=[dict(row, summary="Said to a reader of revision {}.\n".format(row["revision"]))
                                 for row in base["revisions"]])
    arm("generate: no generated file carries what a revision says, which no package holds",
        not any("Said to a reader" in content for content in generated(told).values()), generated(told))

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)

        def put(path: Path, content: str) -> None:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(content, encoding="utf-8")

        def clean() -> None:
            for path in sorted(root.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            put(PICO_REGISTER, text)
            put(CATALOG, CATALOG_FIXTURE.replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []')
                .replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
            for path, content in {**generated(base), **PRESENT_FIXTURE}.items():
                put(path, content)

        def findings() -> list[str]:
            return check(read_fs(root), pending_fs(root), {PICO.name: notes_fs(root)}, {},
                         {PICO.name: documents_fs(root)}, (PICO,))

        clean()
        arm("check: a tree as generate writes it passes", findings() == [], findings())
        put(REVISION_RS, files[REVISION_RS].replace("= 2;", "= 3;"))
        arm("check: a generated file edited by hand is refused",
            any("revision_generated.rs" in f for f in findings()), findings())
        clean()
        put(PICO_REGISTER, text + "\n")
        arm("check: a register in another form is refused", any("not in the form" in f for f in findings()))
        clean()
        put(CATALOG, CATALOG_FIXTURE)
        arm("check: a catalog capability no id numbers is refused",
            any(f.startswith("delta: a pico capability") for f in findings()), findings())
        put(PENDING / "lane.toml", record_text(adds=["delta", "epsilon"]))
        arm("check: a pending record numbers it, and the generated files may stay as committed",
            findings() == [], findings())
        arm("records: the checkout's records are read as a landing reads them",
            [(r["name"], r["change"], r["adds"]) for r in records_fs(root, families=(PICO,))]
            == [("lane", "addition", ["delta", "epsilon"])])
        written = generate(root, (PICO,))
        arm("check: generate numbers the record on this tree, and the tree passes",
            written == [p.as_posix() for p in generated(base)] and findings() == []
            and "#define ZEXT_CAP_EPSILON ((zext_capability_t)5)" in (root / REVISION_H).read_text(),
            findings())
        put(REVISION_RS, files[REVISION_RS])
        arm("check: generated files from two sources at once are refused",
            any("not what" in f for f in findings()), findings())
        clean()
        put(CATALOG, CATALOG_FIXTURE.replace('id = "alpha"\nabis = ["core", "pico"]', 'id = "alpha"\nabis = []')
            .replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []')
            .replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
        arm("check: a numbered capability the catalog lost is refused",
            any(f.startswith("alpha: numbered") for f in findings()), findings())
        clean()
        put(Path("crates/wz-capi-pico/src/door.rs"), "/// Since revision " + TOKEN + ".\n")
        arm("check: a token that names no record is refused, at its line",
            any(f.startswith("crates/wz-capi-pico/src/door.rs:1: " + TOKEN + " names no record")
                for f in findings()), findings())
        put(Path("crates/wz-capi-pico/src/door.rs"), "//\n/// Since revision " + token_of("door") + ".\n")
        arm("check: a token naming a record no revision and no pending record holds is refused",
            any(f.startswith("crates/wz-capi-pico/src/door.rs:2: " + token_of("door") + " names no record")
                for f in findings()), findings())
        put(CATALOG, CATALOG_FIXTURE.replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
        put(PENDING / "door.toml", record_text(adds=["delta"]))
        arm("check: a token naming a pending record is not refused", findings() == [], findings())
        clean()
        put(Path("crates/wz-capi-pico/src/door.rs"), "/// Since revision 2.\n//! revision\n//! 2 too\n")
        found = findings()
        arm("check: a note that states a revision by its number is refused, each at its line",
            [f.split(" states")[0] for f in found if "by its number" in f]
            == ["crates/wz-capi-pico/src/door.rs:1:", "crates/wz-capi-pico/src/door.rs:2:"], found)
        put(Path("crates/wz-capi-pico/src/door.rs"), "/// ZEXT_ABI_REVISION 50, revision: 2, revisions 3\n")
        arm("check: CONTROL: a constant, a field and a plural are no note of a revision, nor is the "
            "generated header's retired-id line", findings() == [], findings())
        clean()
        put(PENDING / "x.toml", record_text(adds=["beta"]))
        arm("check: a pending record that does not read is refused",
            any("numbered as id 2" in f for f in findings()), findings())

    grew = assign(base, [record("g", adds=["delta"], retires=["beta"])])
    arm("growth: an appended revision, its id and its retired mark are growth",
        growth_findings(base, grew) == [], growth_findings(base, grew))
    arm("growth: the same register is growth", growth_findings(base, base) == [])
    changed = dict(base, revisions=[base["revisions"][0], dict(base["revisions"][1], summary="Other.\n")])
    growth_refusals = [
        ("a filed revision rewritten", changed, "never changes"),
        ("an id gone", dict(base, rows=base["rows"][:2]), "is gone"),
        ("an id renamed", dict(base, rows=[dict(base["rows"][0], name="omega")]
                                + base["rows"][1:]), "keeps its row"),
        ("a retired mark of a filed revision", dict(base, rows=[
            base["rows"][0], dict(base["rows"][1], retired=2), base["rows"][2]]),
         "no new revision"),
        ("a new id past the next free one", dict(grew, rows=grew["rows"][:3]
                                                  + [dict(grew["rows"][3], id=7)]), "next free id"),
        ("a new id with no since", dict(grew, rows=grew["rows"][:3]
                                         + [dict(grew["rows"][3], since=None)]), "no new revision"),
        ("a release forgotten", dict(released, released=[]), "stays recorded"),
    ]
    for name, now, needle in growth_refusals:
        old = released if name == "a release forgotten" else base
        found = growth_findings(old, now)
        arm(f"growth: {name} is refused", any(needle in f for f in found), found)

    a_rs = "crates/wz-capi-pico/src/a.rs"
    found = numbered_findings({a_rs: "/// Since revision 11.\n//! (revision\n//! 6)\n"}, PICO)
    arm("numbered: every note that states a revision by its number is refused, each at its line",
        [f.split(" by its number")[0] for f in found]
        == [f"{a_rs}:1: states revision 11", f"{a_rs}:2: states revision 6"], found)
    arm("check 7: a commit holding no pending record may land on main", landed_findings([]) == [])
    found = landed_findings(["lane"])
    arm("check 7: a commit holding a pending record may not",
        len(found) == 1 and "docs/abi/pending/lane.toml" in found[0], found)
    filing_arms(arm, base, text)
    correction_arms(arm, base, text)
    word_arms(arm, base)
    restate_process_arms(arm)
    policy_arms(arm, base)
    struct_base_arms(arm)
    layout_arms(arm)
    landing_arms(arm, base, text)
    base_arms(arm)
    capi_c_arms(arm, base, text)

    print(f"abi_register selftest: {total - failed}/{total} arm(s) pass")
    return 1 if failed else 0


def filing_arms(arm, base: dict, text: str) -> None:
    """The filer on a fixture checkout: what it writes, and that a refusal writes nothing."""
    door = Path("crates/wz-capi-pico/src/door.rs")
    baseline = BASELINES / "arm--target.json"
    catalog_text = CATALOG_FIXTURE.replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]')
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)

        def lay(*pending: tuple[str, str]) -> None:
            for path in sorted(root.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            files = {PICO_REGISTER: text, CATALOG: catalog_text, baseline: "{}\n",
                     door: "/// Since revision " + token_of("lane") + ".\n", **generated(base), **PRESENT_FIXTURE}
            files.update({PENDING / f"{name}.toml": record for name, record in pending})
            for path, content in files.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(content, encoding="utf-8")

        def tree() -> dict:
            return {path.relative_to(root): path.read_bytes() for path in root.rglob("*") if path.is_file()}

        reasons: list[str | None] = []

        def writer(at: Path, reason: str | None) -> None:
            reasons.append(reason)
            (at / baseline).write_text('{"revision": 3}\n', encoding="utf-8")

        lay(("lane", record_text(adds=["delta"])), ("fix", record_text("break", reason="why", approved_by="the owner")))
        filed_rows = file_tree(root, writer, (PICO,))
        row = filed_rows[0][1] if len(filed_rows) == 1 and filed_rows[0][0] == PICO.name else filed_rows
        filed = read_register((root / PICO_REGISTER).read_text(encoding="utf-8"))
        arm("file: the records are one revision, numbered on the tree",
            row == filed["revisions"][-1] and row["revision"] == 3 and row["records"] == ["fix", "lane"]
            and filed["rows"][-1] == {"id": 4, "name": "delta", "since": 3, "retired": None}, row)
        arm("file: the generated files are the filed register's",
            all((root / path).read_text(encoding="utf-8") == content
                for path, content in generated(filed).items()))
        arm("file: the filing writes no source: the note keeps the record it names",
            (root / door).read_text(encoding="utf-8") == "/// Since revision " + token_of("lane") + ".\n")
        arm("file: the pending records are gone", pending_fs(root) == [])
        approved = "fix: A break, approved by the owner: why"
        arm("file: the baselines are written once, with the breaks' reasons and approvals",
            reasons == [approved] and (root / baseline).read_text(encoding="utf-8") == '{"revision": 3}\n',
            reasons)
        found = check(read_fs(root), pending_fs(root), {PICO.name: notes_fs(root)}, {PICO.name: text},
                      {PICO.name: documents_fs(root)}, (PICO,))
        arm("file: the filed tree passes the check and grew from the one before", found == [], found)
        arm("file: a tree with no pending record files nothing",
            file_tree(root, writer, (PICO,)) == [] and reasons == [approved])

        lay(("lane", record_text(adds=["delta"])))
        read_back: list[object] = []

        def rereading(at: Path, reason: str | None) -> None:
            # What capi_abi_baseline_gate.py --write does: read the pending records on the tree the
            # filer has written the register of.
            try:
                read_back.append(sorted(r["name"] for r in records_fs(at, PICO.name, (PICO,))))
            except Refusal as err:
                read_back.append(str(err))

        file_tree(root, rereading, (PICO,))
        arm("file: the records being filed read on the tree that filed them",
            read_back == [["lane"]] and pending_fs(root) == [], read_back)

        lay(("lane", record_text(adds=["delta"])))
        held = tree()

        def refusing(at: Path, reason: str | None) -> None:
            (at / baseline).write_text("half written\n", encoding="utf-8")
            (at / BASELINES / "new--target.json").write_text("{}\n", encoding="utf-8")
            raise Refusal("the baseline gate refused")

        try:
            file_tree(root, refusing, (PICO,))
            refused = False
        except Refusal:
            refused = True
        arm("file: a refused filing leaves every file as it was", refused and tree() == held)

        def filing() -> str:
            try:
                file_tree(root, writer, (PICO,))
            except Refusal as err:
                return str(err)
            return ""

        crate = record_text(adds=["delta"]).replace("What it does.", "What wz-x does.")
        lay(("lane", crate))
        held, written = tree(), len(reasons)
        why = filing()
        arm("file: a record whose words are no public names is refused before anything is written",
            "lane.toml: tells a reader 'wz-x'" in why and tree() == held and len(reasons) == written, why)
        red = dict(base, revisions=[dict(base["revisions"][0], summary="What wz-y does.\n"), *base["revisions"][1:]])
        lay(("lane", record_text(adds=["delta"])))
        (root / PICO_REGISTER).write_text(render_register(red), encoding="utf-8")
        why = filing()
        arm("file: what a filed row of main already says refuses no other record", why == "" and pending_fs(root) == [],
            why)
        lay(("lane", record_text(adds=["delta"]).replace("What it does.", "Its threads read zext-pool-00 and on.")))
        why = filing()
        arm("file: a record that names a thread in the extension's namespace is filed", why == "", why)


def correction_arms(arm, base: dict, text: str) -> None:
    """A correction of a filed revision's words: read, numbered, judged, grown and filed."""
    catalog = catalog_pico(CATALOG_FIXTURE)
    trees = {PICO.name: {"family": PICO, "register": base, "catalog": catalog}}

    def refused(call, needle: str) -> tuple[bool, str]:
        try:
            call()
        except Refusal as err:
            return needle in str(err), str(err)
        return False, "not refused"

    def fix(name: str = "fix", **keys: object) -> str:
        keys = {"corrects": 1, "reason": "why", "approved_by": "the owner", **keys}
        return record_text(CORRECTION, **{k: v for k, v in keys.items() if v is not None})

    for name, bad, needle in (
            ("with no revision it corrects", fix(corrects=None), "names the filed revision"),
            ("of a revision not filed", fix(corrects=3), "names the filed revision"),
            ("with no reason", fix(reason=None), "a correction names its reason"),
            ("with no approval", fix(approved_by=None), "names who approved it"),
            ("that adds a row", fix(adds=["delta"]), "numbers nothing"),
            ("that releases", fix(release=True), "numbers nothing")):
        try:
            read_record(bad, "fix", trees)
            ok, detail = False, "not refused"
        except Refusal as err:
            ok, detail = needle in str(err), str(err)
        arm(f"correction: a record {name} is refused", ok, detail)
    try:
        read_record(record_text(adds=["delta"], korean="x"), "add", trees)
        ok, detail = False, "not refused"
    except Refusal as err:
        ok, detail = "korean" in str(err), str(err)
    arm("record: a translation is no key of a record, which the manual's maker keeps apart", ok, detail)
    try:
        read_record(record_text(corrects=1), "add", trees)
        ok, detail = False, "not refused"
    except Refusal as err:
        ok, detail = "a correction's" in str(err), str(err)
    arm("correction: an addition that names a revision it corrects is refused", ok, detail)

    record = read_record(fix(), "fix", trees)
    fixed = assign(base, [record])
    arm("correction: it makes no revision and appends a correction, the filed words kept",
        fixed["revisions"] == base["revisions"] and fixed["rows"] == base["rows"]
        and fixed["corrections"] == [{"revision": 1, "records": ["fix"], "summary": "What it does.\n",
                                      "reason": "why\n", "approved_by": "the owner"}], fixed)
    arm("correction: a reader is told the correction's words, the other revisions their own",
        shown_summary(fixed, 1) == "What it does.\n" and shown_summary(fixed, 2) == "Second.\n"
        and shown_summary(base, 1) == "First.\n")
    keeping = fix().replace("summary = '''\nWhat it does.\n'''\n", "")
    try:
        kept = read_record(keeping, "first-door", trees)
    except Refusal as err:
        kept = {"error": str(err)}
    named = base if "error" in kept else assign(base, [kept])
    arm("correction: one with no summary keeps what a reader is told and names its revision",
        kept.get("summary", "") is None and shown_summary(named, 1) == "First.\n"
        and record_revisions(named) == {"first-door": 1}, kept)
    kept_text = render_register(named)
    arm("correction: one with no summary reads back as it is written, byte for byte",
        "first-door" in kept_text and read_register(kept_text) == named
        and render_register(read_register(kept_text)) == kept_text, kept_text)
    bare = kept_text.replace('records = ["first-door"]\n', "")
    ok, detail = refused(lambda: read_register(bare), "names its revision")
    arm("correction: a register correction row with neither words nor records is refused", ok, detail)
    listed = dict(base, revisions=[dict(base["revisions"][0], records=["one"]), base["revisions"][1]])
    for name, bad, at, needle in (
            ("an addition with no summary",
             record_text(adds=["delta"]).replace("summary = '''\nWhat it does.\n'''\n", ""), trees,
             "summary missing"),
            ("a correction with no summary of a revision that lists its records", keeping,
             {PICO.name: dict(trees[PICO.name], register=listed)}, "lists the records it was filed from")):
        ok, detail = refused(lambda bad=bad, at=at: read_record(bad, "fix", at), needle)
        arm(f"correction: {name} is refused", ok, detail)
    written = render_register(fixed)
    arm("correction: a register with a correction reads back as it is written, byte for byte",
        read_register(written) == fixed and render_register(read_register(written)) == written, written)
    for name, bad, needle in (
            ("a correction of no filed revision", written.replace("[[correction]]\nrevision = 1",
                                                                   "[[correction]]\nrevision = 3"),
             "no revision of the register"),
            ("a correction with no approval", written.replace('approved_by = "the owner"\n', ""),
             "approved_by missing")):
        try:
            read_register(bad)
            ok, detail = False, "not refused"
        except Refusal as err:
            ok, detail = needle in str(err), str(err)
        arm(f"correction: a register with {name} is refused", ok, detail)
    arm("correction: an appended correction is growth", growth_findings(base, fixed) == [])
    rewritten = dict(fixed, corrections=[dict(fixed["corrections"][0], summary="Else.\n")])
    arm("correction: a filed correction rewritten is refused",
        any("never changes" in f for f in growth_findings(fixed, rewritten)), growth_findings(fixed, rewritten))
    by_name = dict(base, corrections=[dict(fixed["corrections"][0], approved_by="the coordinator")])
    found = growth_findings(base, by_name)
    arm("correction: a correction row the base lacks that names the workflow as approver is a finding",
        len(found) == 1 and found[0].startswith("correction row 1: approved by 'the coordinator'"), found)
    session_line = "Second.\nA break, approved by watching-zenoh-dll (coordinator), 2026-12-09: why\n"
    grown = dict(base, revisions=base["revisions"] + [dict(base["revisions"][-1], revision=3,
                                                            summary=session_line)])
    found = growth_findings(base, grown)
    arm("growth: a revision row the base lacks whose approval line names a session is a finding",
        len(found) == 1 and found[0].startswith("revision 3: approved by 'watching-zenoh-dll (coordinator)"),
        found)
    arm("growth: the same line in a row the base holds is the filed record, not judged again",
        growth_findings(grown, grown) == [], growth_findings(grown, grown))
    for name, bad, needle in (
            ("whose summary names a session as approver",
             fix().replace("What it does.", "What it does.\nA break, approved by watching-zenoh-dll: why"),
             "its summary says approved by 'watching-zenoh-dll'"),
            ("whose baseline reason names the workflow as approver",
             fix(baseline_reason="fix: A break, approved by the coordinator (main session), 2026-12-09: why"),
             "its baseline_reason says approved by 'the coordinator (main session), 2026-12-09'")):
        ok, detail = False, "not refused"
        try:
            read_record(bad, "fix", trees)
        except Refusal as err:
            ok, detail = needle in str(err), str(err)
        arm(f"correction: a record {name} is refused", ok, detail)
    told_bad = dict(base, revisions=[dict(base["revisions"][0],
                                          summary="First.\nA break, approved by the coordinator (main session): why\n"),
                                     base["revisions"][1]])
    found = told_findings(told_bad, [], PICO)
    arm("told: a filed revision whose words name the workflow as approver is a finding",
        len(found) == 1 and "revision 1 tells a reader approved by 'the coordinator (main session)'" in found[0], found)
    corrected = read_record(fix().replace("What it does.",
                                          "First.\nA break, approved by the owner's delegate, 2026-12-09: why"), "fix",
        {PICO.name: {"family": PICO, "register": told_bad, "catalog": catalog}})
    found = told_findings(told_bad, [corrected], PICO)
    arm("told: a pending correction that names the approver by role clears it", found == [], found)
    shown = shown_revisions(assign(told_bad, [corrected]))
    arm("shown: a reader outside the repository is told the correction's words",
        shown[0]["summary"] == "First.\nA break, approved by the owner's delegate, 2026-12-09: why\n"
        and shown[1]["summary"] == base["revisions"][1]["summary"] and shown[0]["major"] == 1, shown)
    restating = read_record(fix(baseline_reason="\nfix: A break, approved by the owner's delegate, 2026-12-09: why\n"),
                            "fix", trees)
    arm("correction: a baseline reason by role is read, its blank lines trimmed",
        restating["baseline_reason"] == "fix: A break, approved by the owner's delegate, 2026-12-09: why",
        restating)

    named = dict(base, revisions=[dict(base["revisions"][0], summary="The core's doors.\n"), base["revisions"][1]])
    named_text = render_register(named)
    catalog_text = CATALOG_FIXTURE.replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []') \
        .replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]')
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)

        def lay(register_text: str, *pending: tuple[str, str], token: bool = False,
                catalog: str = catalog_text) -> None:
            for path in sorted(root.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            files = {PICO_REGISTER: register_text, CATALOG: catalog, **generated(base), **PRESENT_FIXTURE}
            files.update({PENDING / f"{name}.toml": body for name, body in pending})
            if token:
                files[Path("crates/wz-capi-pico/src/door.rs")] = "/// Since revision " + token_of("fix") + ".\n"
            for path, content in files.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(content, encoding="utf-8")

        def findings() -> list[str]:
            return check(read_fs(root), pending_fs(root), {PICO.name: notes_fs(root)}, {},
                         {PICO.name: documents_fs(root)}, (PICO,))

        lay(named_text)
        found = findings()
        arm("correction: what a revision says is no package text, so naming the core is no finding",
            found == [], found)
        lay(named_text, ("fix", fix()))
        arm("correction: a pending correction of it passes", findings() == [], findings())
        told = corrected_register(root)
        arm("correction: the register a reader is told on the tree has the pending correction filed",
            shown_summary(told, 1) == "What it does.\n" and told["revisions"] == named["revisions"], told)
        # Red where a manual of a tree says another revision than its headers and its library do.
        lay(named_text, ("fix", fix()), ("lane", record_text(adds=["delta"])), catalog=CATALOG_FIXTURE)
        before = corrected_register(root)["revisions"][-1]["revision"], stated_register(root, PICO.name, (PICO,))
        generate(root, (PICO,))
        told = corrected_register(root)
        arm("correction: the register a reader is told says the revision the tree's generated files state",
            before[0] == before[1]["revisions"][-1]["revision"] == 2 and told["revisions"][-1]["revision"] == 3
            and told == stated_register(root, PICO.name, (PICO,)) and shown_summary(told, 1) == "What it does.\n",
            (before, told))
        lay(named_text, ("fix", fix()), token=True)
        arm("correction: a token naming a pending correction of a revision that lists no record "
            "takes that revision", findings() == [], findings())
        lay(text, ("lane", record_text(adds=["delta"]).replace("What it does.", "Adds the core's door.")),
            catalog=CATALOG_FIXTURE.replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
        found = findings()
        arm("correction: a pending record whose words name the core is no finding either", found == [], found)

        lay(named_text, ("fix", fix()), token=True)
        held = generated(base)
        reasons: list[object] = []
        rows = file_tree(root, lambda at, reason: reasons.append(reason), (PICO,))
        filed = read_register((root / PICO_REGISTER).read_text(encoding="utf-8"))
        arm("file: a correction alone is filed as a correction row, and numbers nothing",
            rows == [(PICO.name, filed["corrections"][0])] and filed["revisions"] == named["revisions"]
            and shown_summary(filed, 1) == "What it does.\n" and pending_fs(root) == []
            and reasons == [] and all((root / p).read_text(encoding="utf-8") == c for p, c in held.items())
            and TOKEN in (root / "crates/wz-capi-pico/src/door.rs").read_text(encoding="utf-8"), rows)
        found = growth_findings(named, filed)
        arm("file: the filed correction is growth of the register before it", found == [], found)

        restated_reason = "fix: A break, approved by the owner's delegate, 2026-12-09: why"
        lay(named_text, ("fix", fix(baseline_reason=restated_reason)))
        restates: list[object] = []
        rows = file_tree(root, lambda at, reason: reasons.append(reason), (PICO,),
                         lambda at, revision, reason: restates.append((revision, reason)))
        arm("file: a correction with a baseline reason restates the baselines of its revision, once",
            restates == [(1, restated_reason)] and reasons == [] and pending_fs(root) == []
            and len(rows) == 1, (restates, rows))
        lay(named_text, ("fix", fix(baseline_reason=restated_reason)))
        (root / BASELINES).mkdir(parents=True, exist_ok=True)
        (root / BASELINES / "arm--target.json").write_text('{"revision": 1}\n', encoding="utf-8")
        before = {p.relative_to(root): p.read_bytes() for p in root.rglob("*") if p.is_file()}

        def refusing(at: Path, revision: int, reason: str) -> None:
            (at / BASELINES / "arm--target.json").write_text("half written\n", encoding="utf-8")
            raise Refusal("no baseline records a change of revision 1")

        try:
            file_tree(root, lambda at, reason: None, (PICO,), refusing)
            refused_restate = False
        except Refusal:
            refused_restate = True
        after = {p.relative_to(root): p.read_bytes() for p in root.rglob("*") if p.is_file()}
        arm("file: a refused restatement leaves every file as it was, the baselines too",
            refused_restate and after == before)


def word_arms(arm, base: dict) -> None:
    """Section Public words: what is public is read from the package headers, and what a revision, a
    baseline and a pending record say is held to it."""
    c_base = fixture_c_register()
    header = C_HEADER.as_posix()
    mentions = C_HEADER_FIXTURE.replace("wz_capi_c_old(void) is", "wz_capi_c_mentioned(void) is")
    public = public_names({header: mentions}, c_base)
    arm("words: a name of a header's code, its file and a retired function's row are public, a name its "
        "comments alone say is not",
        {"wz_capi_c_layout", "wz_capi_c.h", "wz_capi_c_old"} <= public and "wz_capi_c_mentioned" not in public, public)
    gone = "`wz_capi_c_a_t`, `WZ_CAPI_C_A` and\n`WZ_CAPI_C_B` are retired; `wz_capi_c_c_t` is retired; `wz_capi_c_d_t` is not"
    arm("words: the names a text says are retired are those, in a list or alone",
        retired_names([gone]) == {"wz_capi_c_a_t", "WZ_CAPI_C_A", "WZ_CAPI_C_B", "wz_capi_c_c_t"}, retired_names([gone]))
    told = json.loads(json.dumps(c_base))
    told["revisions"][-1]["summary"] = "It takes a `wz_capi_c_a_t`.\n"
    for change, count in (("break", 0), ("meaning", 2)):
        going = {"family": CAPI_C.name, "name": "r", "adds": [], "retires": [], "release": False, "corrects": None,
                 "change": change, "reason": "why", "approved_by": "the owner", "baseline_reason": None,
                 "turns_on": [], "summary": "`wz_capi_c_a_t` is retired.\n"}
        found = told_word_findings(told, [going], CAPI_C, {header: mentions})
        arm(f"words: a type a pending {change} says is retired is {'no' if count == 0 else 'a'} finding there and in the "
            "revision before it", len([f for f in found if "wz_capi_c_a_t" in f]) == count, found)
    said = "wz_capi_c_layout and `wz_capi_c_lay*` (wz_capi_c.h), WZ_CAPI_C_H; the keys connect/endpoints and " \
           "zext/key-ids of a JSON5 document, host-peer-ext, 2026-12-13, 0xFF01, 1048576, zext/session.h, R0, " \
           "each wz_capi_c_ name, `wz_capi_c_layout::has` and what protoc\n * --include_imports -o writes"
    arm("words: the public names, a document's keys and numbers are no finding",
        internal_words(said, public) == [], internal_words(said, public))
    for name, text, words in (
            ("an environment variable of the build", "the list WZ_KEY_LIST names", ["WZ_KEY_LIST"]),
            ("a script and its option", "placed by wz_tool.py --key-ids", ["wz_tool.py", "--key-ids"]),
            ("a path of the repository", "see docs/design/x.md and crates/wz-x", ["docs/design/x.md", "crates/wz-x"]),
            ("a file of another project's sources", "as src/net/a.c:10 and lib.rs do", ["src/net/a.c", "lib.rs"]),
            ("a crate", "the functions of wz-capi-c", ["wz-capi-c"]),
            ("a module", "the sender (`crate::sender`)", ["crate::sender"]),
            ("a type of the sources", "refused (`UnknownLimit`)", ["`UnknownLimit`"]),
            ("a round", "since Round 4506 and R311y748", ["Round 4506", "R311y748"]),
            ("a commit", "6605fe6922 states it", ["6605fe6922"]),
            ("an item of the debt register", "headed by a size (debt-not-frozen)", ["debt-not-frozen"]),
            ("the name of the library's core", 'the module "sce" or SCE, not a scene', ["sce", "SCE"]),
            ("a prefix no header holds", "wz_capi_c_gone_* go", ["wz_capi_c_gone_*"]),
            ("a prefix with no star no header holds", "the wz_capi_c_gone_ names", ["wz_capi_c_gone_"]),
            ("an option after no foreign program's name", "a node's --wz-mode, protoc or --help", ["--wz-mode", "--help"]),
            ("a member of a type that is not public", "`zext_gone_t::has`", ["zext_gone_t::has"]),
            ("a name a header's comment alone says", "wz_capi_c_mentioned", ["wz_capi_c_mentioned"])):
        found = internal_words(text, public)
        arm(f"words: {name} is found, once and as it is said",
            [word.split("', ")[0].lstrip("'") for word in found] == words, found)

    declares = '    static POOL: os::ThreadRole = os::ThreadRole::new("{}");\n'
    for role in ("zext-pool", "a-role-longer-than-fits", "pool"):
        found = role_findings({"a.rs": declares.format(role)})
        arm(f"roles: {role!r} is a name a package library may hold", found == [], found)
    for what, text, role in (
            ("of the engine's machines' form", declares.format("wz-pool"), "wz-pool"),
            ("that names the core beside another word", declares.format("pool-wz"), "pool-wz"),
            ("that names the repository", declares.format("watching-zenoh"), "watching-zenoh"),
            ("on the line under its static", 'pub(crate) static B: ThreadRole =\n    ThreadRole::new("wz-tick");\n',
             "wz-tick"),
            ("on the line under its call", 'static B: ThreadRole = ThreadRole::new(\n    "wz-tick",\n);\n', "wz-tick"),
            ("of no static", 'let role = ThreadRole::new("wz-let");\n', "wz-let")):
        found = role_findings({"a.rs": text})
        arm(f"roles: a role {what} is a finding that names its file and itself",
            len(found) == 1 and found[0].startswith(f"a.rs: the threads of the role {role!r} "), found)
    found = role_findings({"a.rs": '// static A: ThreadRole = ThreadRole::new("wz-gone");\n'
                                   '    /// `ThreadRole::new("wz-told")` in a comment.\n'})
    arm("roles: one a comment alone makes is none", found == [], found)
    found = role_findings({"a.rs": "static A: ThreadRole = ThreadRole::new(NAME);\n"})
    arm("roles: one named by no literal is a finding, not a pass", len(found) == 1 and "no literal" in found[0], found)
    for what, text, word in (
            ("builds a thread of std's", "    let t = std::thread::Builder::new().name(n);\n", "thread::Builder"),
            ("takes std's builder in", "use std::thread::{self, Builder};\n", "thread::{self, Builder"),
            ("builds a thread of a priority", "let t = ThreadBuilder::default();\n", "ThreadBuilder"),
            ("names a runtime's workers alike", '    .thread_name("zext-x")\n', ".thread_name("),
            ("names a runtime's workers itself", '    .thread_name_fn(move || format!("zext-x-{n}"))\n',
             ".thread_name_fn("),
            ("names a thread through the system", "unsafe { libc::prctl(libc::PR_SET_NAME, n) };\n", "PR_SET_NAME")):
        found = role_findings({"crates/a/src/a.rs": text})
        arm(f"threads: a source that {what} is a finding that names the file and the call",
            len(found) == 1 and found[0].startswith(f"crates/a/src/a.rs: '{word}' "), found)
        tests = f"fn a() {{}}\n#[cfg(test)]\nmod tests {{\n{text}}}\n"
        commented = "".join(f"// {line}\n" for line in text.splitlines())
        arm(f"threads: one that {what} in its test items or in a comment is none",
            [role_findings({"crates/a/src/a.rs": quiet}) for quiet in (tests, commented)] == [[], []])
        listed = next(iter(NAMED_PAST_A_ROLE)) + "a.rs"
        arm(f"threads: one that {what} in a place listed with why is none", role_findings({listed: text}) == [])
    for text in ("let t = POOL.builder().spawn(f);\n", "    .thread_name_fn(|| POOL.next_name())\n",
                 "    .thread_name_fn(move || kind.thread_role().next_name())\n", "let t = std::thread::spawn(f);\n"):
        found = role_findings({"crates/a/src/a.rs": text})
        arm(f"threads: {text.strip()!r} names no thread past its role", found == [], found)
    found = role_findings({next(iter(NAMED_PAST_A_ROLE)) + "a.rs": declares.format("wz-pool")})
    arm("threads: a place listed with why has its roles read", len(found) == 1 and "'wz-pool'" in found[0], found)
    sources = {path.relative_to(ROOT).as_posix(): path.read_text(encoding="utf-8", errors="replace")
               for place in NAMED_PAST_A_ROLE
               for path in ([ROOT / place] if not place.endswith("/") else sorted((ROOT / place).rglob("*.rs")))
               if path.is_file()}
    idle = [place for place in NAMED_PAST_A_ROLE
            if not any(path.startswith(place) and _past_a_role(text) for path, text in sources.items())]
    arm("threads: each place listed with why names a thread past a role", idle == [], idle)
    engine = "crates/wz-capi-coop/src/pool.rs"
    twin = dataclasses.replace(CAPI_C, name="capi-d", register=Path("docs/abi/capi-d/register.toml"))
    tree = {CAPI_C.register: render_register(c_base, CAPI_C), twin.register: render_register(c_base, twin),
            C_HEADER: C_HEADER_FIXTURE, **generated(c_base, CAPI_C)}
    checked = []
    for role in ("wz-pool", "zext-pool"):
        files = {**tree, Path(engine): declares.format(role)}
        checked.append(check(files.get, [], {}, {}, {family.name: [C_HEADER.as_posix(), engine]
                                                     for family in (CAPI_C, twin)}, (CAPI_C, twin)))
    arm("check: a role of an engine two families share is one finding, and one a library may hold is none",
        len(checked[0]) == 1 and checked[0][0].startswith(engine) and checked[1] == [], checked)

    lib, own = "crates/wz-capi-dissect/include/wz_dissect.h", f"{ZEXT_INCLUDE}/zext_testing.h"
    told = "/* See wz_x.py,\n * wz_x.py and wz_dissect_wrap of wz_dissect.h. */ // --wz-mode\nint wz_capi_c_word;\n"
    texts = {header: C_HEADER_FIXTURE + told}
    for beside, words in (({}, ["wz_x.py", "wz_dissect_wrap", "wz_dissect.h", "--wz-mode"]),
                          ({lib: "/* wz_x.py */ int wz_dissect_wrap(void);\n"}, ["wz_x.py", "--wz-mode"])):
        found = header_word_findings(c_base, CAPI_C, {**texts, **beside})
        arm(f"headers: a comment's internal names are findings of its header, once each, with "
            f"{'the library beside it' if beside else 'no library beside it'} read",
            [f.split("tells a reader '")[1].split("', ")[0] for f in found] ==
            [w for w in words if w != "--wz-mode"] + ["--wz-mode"]
            and all(f.startswith(f"{header}: a comment ") for f in found), found)
    found = header_word_findings(c_base, CAPI_C, {header: mentions.replace(
        "#endif", 'char wz_capi_c_path[] = "scripts/lib/wz_x.py";\n#endif')})
    arm("headers: the code of a header is not judged, its comments are", found == [
        f"{header}: a comment tells a reader 'wz_capi_c_mentioned', a name no package header holds: "
        "say it in public names"], found)
    found = header_word_findings(base, PICO, {own: "/* See wz_x.py. */\nint zext_hold(void);\n",
                                              REVISION_H.as_posix(): "/* As zext_hold and periodic.c do. */\n",
                                              "crates/wz-capi-pico/examples/c/periodic.c": "int main(void);\n"})
    arm("headers: one no package holds is not read, and an example the package holds may be named", found == [], found)

    api, spi = f"{ZEXT_INCLUDE}/zext/api.h", f"{ZEXT_INCLUDE}/zext_spi.h"
    arms = (BASELINES / "arm--target.json").as_posix()
    door, c_door = "crates/wz-capi-pico/src/door.rs", "crates/wz-capi-c/src/door.rs"
    known = {api: "int zext_hold(void);\nint zext_hold_options_default(void);\n", spi: "int zext_seam(void);\n",
             arms: '{"functions": {"z_ring_channel_sample_new": ""}, "types": {"z_owned_sample_t": ""}}\n',
             door: 'fn ze_empty() {} // z_told\nconst SAID: &str = "z_quoted";\n'}
    told = public_names({api: known[api]}, {"rows": []})
    for said in ("zext_hold", "zext_hold(", "zext_seam", "zext_spi.h", "z_owned_sample_t", "ze_empty", "z_loan(x)",
                 "zext_X_options_default", "z_owned_K_t", "z_ring_channel_*_new", "z_ring_*", "zext_<door>_options_default",
                 "z_{owned,loaned}_sample_t", "zext_hold_options_\n * default", "a program's ts_z_x, z_random.c and z_"):
        found = undeclared_findings(PICO, {**known, api: known[api] + f"/* See {said}. */\n"}, told)
        arm(f"names: {said!r} is there for a program to use, or no name", found == [], found)
    for said in ("zext_gone", "zext_gone.h", "z_told", "z_quoted", "ze_gone", "zp_gone", "zc_gone", "zext_X_gone",
                 "z_gone_*", "z_{loaned,moved}_sample_t", "zext_hold_gone_"):
        found = undeclared_findings(PICO, {**known, api: known[api] + f"/* See {said}. */\n"}, told)
        arm(f"names: {said!r}, which nothing declares, is a finding that names the header and it",
            len(found) == 1 and found[0].startswith(f"{api}: a comment names {said}, "), found)
    c_known = {c_door: "fn zc_open() {}\n", header: C_HEADER_FIXTURE + "/* zc_open, then zext_hold; not z_owned_sample_t. */\n"}
    found = undeclared_findings(CAPI_C, c_known, told)
    arm("names: the zenoh-c ABI's header may name the pico ABI's and its own, and no name of zenoh-pico's alone",
        len(found) == 1 and "names z_owned_sample_t, " in found[0], found)

    other = "crates/wz-capi-replay/include/wz_replay.h"
    quiet = (f"`KeepAlive` and --select; (`{ZENOH_ROOTS[0]}/x/src/seq_num.rs` @\n"
             f" * `const RES: u64 = u64::MAX;`, the same file @ `sn::mask()`), `{ZENOH_ROOTS[-1]}/src/lib.rs:12`,\n"
             " * {\"zid\":\"a1b2c3d4\",\"of\":\"cbf383be...\"}, a1b2c3d4..., fe80::1, wz_replay.h, WZ_REPLAY_* and wz_capi_c_word")
    texts = {header: C_HEADER_FIXTURE + "int wz_capi_c_word;\n"}
    found = unnumbered_word_findings(c_base, CAPI_C, {**texts, other: f"/* {quiet} */\n#define WZ_REPLAY_OK 0\n"})
    arm("headers: one no register numbers may name zenoh's messages, cite its sources and show a value or an address",
        found == [], found)
    for what, word in (("a path of the repository", "scripts/lib/wz_x.py"), ("a file of its tests", "tests/wz_x.c"),
                       ("a file of its gates", "wz_x.py"), ("an item", "InboundFrame::kind_code"),
                       ("a crate", "wz-capture"), ("a function no header declares", "wz_replay_gone"),
                       ("a round", "Round 4506"), ("a commit", "6605fe6922"), ("a debt item", "debt-not-frozen")):
        found = unnumbered_word_findings(c_base, CAPI_C, {**texts, other: f"/* As {word}\n * says. */\n"})
        arm(f"headers: one no register numbers that names {what} is a finding of that header",
            len(found) == 1 and found[0].startswith(f"{other}: a comment tells a reader '{word}', "), found)
    arm("headers: check reads those of the libraries no register numbers, beside the family that names them",
        {Path(path) for path in documents_fs(ROOT, CAPI_C)} >=
        {path.relative_to(ROOT) for directory in CAPI_C.unnumbered for path in (ROOT / directory).rglob("*.h")} != set())

    headers = {header: C_HEADER_FIXTURE}
    named = dict(c_base, revisions=[dict(c_base["revisions"][0], summary="A sender (`crate::sender`).\n"),
                                    c_base["revisions"][1]])
    trees = {CAPI_C.name: {"family": CAPI_C, "register": named, "catalog": catalog_capi_c(C_HEADER_FIXTURE)}}

    def c_record(change: str, words: str, **keys: object) -> dict:
        body = record_text(change, family="capi-c", **keys).replace("What it does.", words)
        return read_record(body, "lane", trees)

    found = told_word_findings(named, [], CAPI_C, headers)
    arm("words: a filed revision that names a module is a finding that names the revision",
        len(found) == 1 and "revision 1 tells a reader 'crate::sender'" in found[0], found)
    approved = {"reason": "why", "approved_by": "the owner"}
    fix = c_record(CORRECTION, "A sender.", corrects=1, reason="It named crate::sender.", approved_by="the owner")
    said = [told_word_findings(c_base, [c_record("addition", f"Its threads read {name} and on.", adds=[])], CAPI_C,
                               dict(headers, **{engine: declares.format("wz-pool")}))
            for name in ("wz-pool-00", "zext-pool-00")]
    arm("words: a thread named by the core is an internal name, though a source declares its role",
        len(said[0]) == 1 and "'wz-pool-00'" in said[0][0] and said[1] == [], said)
    found = told_word_findings(named, [fix], CAPI_C, headers)
    arm("words: a pending correction in public names clears it, and why it was made is not judged", found == [], found)
    crate = c_record(CORRECTION, "A sender of wz-x.", corrects=1, **approved)
    found = told_word_findings(named, [crate], CAPI_C, headers)
    arm("words: a correction that names a crate is a finding of its own file, once",
        len(found) == 1 and found[0].startswith("docs/abi/pending/lane.toml: tells a reader 'wz-x'"), found)
    meaning = c_record("meaning", "Public.", reason="wz_x.py says so.", approved_by="the owner")
    found = told_word_findings(c_base, [meaning], CAPI_C, headers)
    arm("words: a pending record is judged before it is filed, its reason too",
        len(found) == 1 and "lane.toml: tells a reader 'wz_x.py'" in found[0], found)
    found = told_word_findings(c_base, [], CAPI_C, {})
    arm("words: a family with no package header is a finding, not a pass",
        len(found) == 1 and "no package header" in found[0], found)

    baselines = {(BASELINES / f"{arm_name}--target.json").as_posix(): json.dumps({"changes": [
        {"revision": 1, "reason": "why (docs/design/x.md)"}, {"revision": 2, "reason": "in public names"},
        {"revision": 2}]}) for arm_name in ("one", "two")}
    documents = {REVISION_H.as_posix(): render_header(base), **baselines}
    found = told_word_findings(base, [], PICO, documents)
    arm("words: a reason the baselines record is judged, and counted once for all of them",
        len(found) == 1 and "the reason 2 baseline(s) record for revision 1 tells a reader 'docs/design/x.md'"
        in found[0], found)
    pico_trees = {PICO.name: {"family": PICO, "register": base, "catalog": catalog_pico(CATALOG_FIXTURE)}}

    def restating(reason: str) -> list[str]:
        record = read_record(record_text(CORRECTION, corrects=1, baseline_reason=reason, **approved), "fix", pico_trees)
        return told_word_findings(base, [record], PICO, documents)

    arm("words: a correction's baseline reason in public names clears it, and one that names a file is a finding",
        restating("in public names") == [] and len(restating("as lib.rs")) == 1, restating("as lib.rs"))


def restate_process_arms(arm) -> None:
    """The baseline gate's --restate called as the filing calls it: a process of its own, running
    the gate of this tree's scripts on a copy of them, so the call is held to the options of the
    gate it lands beside, and a reason of two lines reaches it as one argument."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "scripts/lib").mkdir(parents=True)
        for path in (ROOT / "scripts/lib").glob("*.py"):
            shutil.copy2(path, root / "scripts/lib" / path.name)
        (root / BASELINES).mkdir(parents=True)
        held = {"revision": 2, "changes": [{"major": 1, "revision": 2, "breaks": ["b"],
                                            "reason": "a: A break, approved by a session: why\nand more"}]}
        other = json.dumps({"revision": 2, "changes": []}, indent=1) + "\n"
        (root / BASELINES / "arm--target.json").write_text(json.dumps(held, indent=1) + "\n", encoding="utf-8")
        (root / BASELINES / "arm--other.json").write_text(other, encoding="utf-8")
        reason = "a: A break, approved by the owner's delegate, 2026-12-09: why\nand more"
        try:
            restate_baselines_with_the_gate(root, 2, reason)
            why = None
        except Refusal as err:
            why = str(err)
        written = json.loads((root / BASELINES / "arm--target.json").read_text(encoding="utf-8"))
        arm("file: the tree's baseline gate, as its own process, restates the reason of the revision",
            why is None and written["changes"] == [dict(held["changes"][0], reason=reason)]
            and (root / BASELINES / "arm--other.json").read_text(encoding="utf-8") == other, why or written)
        try:
            restate_baselines_with_the_gate(root, 7, reason)
            why = None
        except Refusal as err:
            why = str(err)
        arm("file: a restatement of a revision no baseline records a change of is refused by the gate",
            why is not None and "--restate 7 exited 1" in why, why)


#: A policy of a capability a pico build may lack, one of a capability no pico build carries, one of
#: none and one the build alone decides.
POLICY_FIXTURE = """
[[policy]]
id = "chain"
kind = "choice"
kconfig = "WZ_POLICY_CHAIN"
choices = ["refuse", "read"]
default = "refuse"
capability = "beta"

[[policy]]
id = "core-rule"
kind = "bool"
kconfig = "WZ_POLICY_CORE_RULE"
default = "off"
capability = "core-only"

[[policy]]
id = "order"
kind = "choice"
kconfig = "WZ_POLICY_ORDER"
choices = ["first", "last", "none"]
default = "first"

[[policy]]
id = "built"
kind = "bool"
kconfig = "WZ_POLICY_BUILT"
default = "off"
binding = "build"
"""
#: The policies of the fixture but "chain".
POLICY_FIXTURE_REST = POLICY_FIXTURE[POLICY_FIXTURE.index('[[policy]]\nid = "core-rule"'):]


def policy_arms(arm, base: dict) -> None:
    """What a program that states a policy is answered, held to the declaration it grew from (section
    Policies)."""
    def answers(*swaps: tuple[str, str]) -> dict[str, dict]:
        text = CATALOG_FIXTURE + POLICY_FIXTURE
        for old, new in swaps:
            if text.count(old) != 1:
                raise AssertionError(f"{old!r} stands {text.count(old)} times in the fixture")
            text = text.replace(old, new)
        return policy_answers(text, "fixture", "zenoh-pico")

    was = answers()
    arm("policies: each answers for the builds it has, a build without the capability by its first value",
        {pid: row["builds"] for pid, row in was.items()} == {
            "chain": {CARRIES: (["refuse", "read"], "refuse"), LACKS: (["refuse"], "refuse")},
            "core-rule": {LACKS: (["off"], "off")},
            "order": {CARRIES: (["first", "last", "none"], "first")}}, was)
    chain = 'choices = ["refuse", "read"]\ndefault = "refuse"'
    order = 'choices = ["first", "last", "none"]\ndefault = "first"'
    retired = POLICY_FIXTURE[POLICY_FIXTURE.index('[[policy]]\nid = "order"'):POLICY_FIXTURE.index('[[policy]]\nid = "built"')]
    cases = [
        ("a policy that is gone", [(retired, "")], ["policy order is gone"], ["`order` is retired."], ["`order` is `last`."]),
        ("a policy the build alone comes to decide", [(order, order + '\nbinding = "build"')], ["policy order is gone"],
         ["The policy `order` is retired: the build decides."], ["`order` is the build's."]),
        ("a value no longer taken", [(order, order.replace(', "none"', ""))],
         ["policy order no longer takes none: "], ["`order` is no more `none`."], ["`order` changed."]),
        ("another value where none is stated", [(order, order.replace('default = "first"', 'default = "last"'))],
         ["policy order is last where a program states none, and was first"], ["`order` is `last` unstated."],
         ["`last` stands."]),
        ("a first value moved, which a build without the capability is told alone",
         [(chain, 'choices = ["read", "refuse"]\ndefault = "read"')],
         ["policy chain is read where a program states none, and was refuse",
          "policy chain no longer takes refuse in a build without beta: ",
          "policy chain is read where a program states none in a build without beta, and was refuse"],
         ["`chain`: `read` in place of `refuse`."], ["`chain` moved."]),
        ("a policy given to a capability a build may lack",
         [(order, order + '\ncapability = "beta"')],
         ["policy order no longer takes last in a build without beta: ",
          "policy order no longer takes none in a build without beta: "],
         ["`order` takes no `last` and no `none` without it."], ["`order` is of `beta`."]),
    ]
    for name, swaps, heads, telling, silent in cases:
        now = answers(*swaps)
        found = policy_findings(was, now, [])
        arm(f"policies: {name} is refused, and nothing else is",
            len(found) == len(heads) and all(f.startswith(h) for f, h in zip(found, heads)), found)
        arm(f"policies: {name} is said by an approved change that names it in backticks, and by no other text",
            policy_findings(was, now, telling) == [] and policy_findings(was, now, silent) == found,
            (policy_findings(was, now, telling), policy_findings(was, now, silent)))
    more = answers((order, order.replace('"none"]', '"none", "any"]')), (chain, chain.replace('"read"]', '"read", "ask"]')))
    arm("policies: CONTROL: a value that is new, and the same declaration, need no record",
        policy_findings(was, more, []) == [] and policy_findings(was, was, []) == [], policy_findings(was, more, []))
    arm("policies: a policy that is new needs no record, and is gone the other way",
        policy_findings({}, was, []) == [] and len(policy_findings(was, {}, [])) == len(was))
    built = 'kconfig = "WZ_POLICY_BUILT"\ndefault = "off"'
    arm("policies: CONTROL: a policy the build alone decides answers no program, whatever its value",
        policy_findings(was, answers((built, built.replace("off", "on"))), []) == [])
    first = {"standard": {"chain": "refuse", "order": "first"}, "other": {"chain": "refuse"}}
    then = {"standard": {"chain": "read"}}
    moved = answers((chain, chain.replace('default = "refuse"', 'default = "read"')))
    found = profile_findings(first, then, moved, [])
    arm("policies: a profile that is gone, and one that states another value of a policy, are refused; a policy "
        "it states no more is that policy's own", len(found) == 2 and found[0].startswith("profile other is gone: ")
        and found[1].startswith("profile standard states chain as read, and stated refuse, "), found)
    arm("policies: an approved change that names the profile, and the policy and its value, says both",
        profile_findings(first, then, moved, ["`other` is retired.", "`chain` is `read`."]) == []
        and profile_findings(first, first, was, []) == [])
    left = chain + '\ncapability = "beta"\n'
    judged = ('choices = ["read", "refuse"]\ndefault = "read"\ndefect = "z_get 0 scene"\ncapability = "beta"\n'
              '\n[policy.original_default]\nzenoh-pico = "refuse"\n')
    fixed = answers((left, judged))
    found = policy_findings(was, fixed, [])
    lost = [f for f in found if " no longer takes " in f]
    ruled = [*(f for f in found if f not in lost),
             *profile_findings(first, {**then, "other": {"chain": "refuse"}}, fixed, [])]
    ruling, own_word = f'approved_by = "{DEFECT_RULING}"', "the owner's own word of this change"
    arm("policies: the finding of a value left that a cell judges the original's defect says the ruling that approves it",
        len(ruled) == 3 and all(ruling in f and "`z_get 0 scene`" in f and own_word not in f for f in ruled), ruled)
    apart = profile_findings({"own": {"chain": "refuse"}}, {"own": {"chain": "read"}},
                             answers((left, judged.replace('default = "read"', 'default = "refuse"'))), [])
    arm("policies: a profile's value that is not the policy's unstated one is no part of that ruling",
        len(apart) == 1 and own_word in apart[0] and ruling not in apart[0], apart)
    back = [*policy_findings(fixed, answers((left, judged.replace('["read", "refuse"]', '["refuse"]')
                                                   .replace('default = "read"', 'default = "refuse"'))), []),
            *policy_findings(was, {}, []), *policy_findings(was, moved, []), *lost]
    arm("policies: and that of any other change, a name that goes and a judged value no longer taken among them, says "
        "the owner's own word is needed", len(lost) == 1 and len(back) == 4 + len(was) + 1 + 1 and all(own_word in f and ruling not in f for f in back), back)
    record = {"family": PICO.name, "name": "r", "adds": [], "retires": [], "release": False, "corrects": None,
              "reason": None, "approved_by": None}
    kinds = {kind: dict(record, change=kind, summary=f"{kind} says `order`.\n") for kind in ("addition", "meaning", "break")}
    for kind in APPROVED:
        kinds[kind].update(reason="why", approved_by="the owner")
    said = {kind: (len(approved_words(base, base, [row])), len(approved_words(base, assign(base, [row]), [])))
            for kind, row in kinds.items()}
    arm("policies: an approved change is told by its pending record, and by the revision it was filed as; an "
        "addition tells of none", said == {"addition": (0, 0), "meaning": (1, 1), "break": (1, 1)}, said)
    arm("policies: a revision the base already has tells of nothing this tree changes",
        approved_words(assign(base, [kinds["break"]]), assign(base, [kinds["break"]]), []) == [])


def base_arms(arm) -> None:
    """What a commit grew from, in a history of two landings: the second's item is a lane of two commits."""
    message = "docs: File what landed"
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp)

        def git(*args: str) -> str:
            return subprocess.run(["git", "-C", str(repo), "-c", "user.name=selftest", "-c", "user.email=selftest@invalid",
                                   "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args],
                                  capture_output=True, text=True, check=True).stdout.strip()

        def commit(subject: str) -> str:
            git("commit", "-q", "--allow-empty", "-m", subject)
            return git("rev-parse", "HEAD")

        git("init", "-q")
        git("checkout", "-q", "-b", "trunk")
        root = commit("the first commit")
        first = commit(message)
        git("checkout", "-q", "-b", "lane")
        commit("a change")
        lane = commit("another change")
        git("checkout", "-q", "trunk")
        git("merge", "-q", "--no-ff", "-m", "Merge the lane", "lane")
        candidate = git("rev-parse", "HEAD")
        second = commit(message)
        git("checkout", "-q", "-b", "later", "lane")
        git("merge", "-q", "-m", "Merge trunk", "trunk")
        later = commit("a change on it")
        asked = {"an item": (lane, first), "a landing's candidate": (candidate, first), "a landing": (second, first),
                 "an item that merged main since": (later, second), "the first landing": (first, None)}

        def answers() -> dict[str, str | None]:
            return {name: landed_before(rev, message, repo) for name, (rev, _) in asked.items()}

        wanted = {name: base for name, (_, base) in asked.items()}
        arm("base: what each commit grew from is the last landing before it", answers() == wanted, answers())
        refs = []
        for old in (root, second):
            git("update-ref", "refs/remotes/origin/main", old)
            refs.append(answers())
        arm("base: it is the same whatever the clone last fetched", refs == [wanted, wanted], refs)
        (repo / "bx.toml").write_text(f'[land]\nderive_message = "{message}"\n', encoding="utf-8")
        arm("base: a landing is told by the message bx.toml gives the integrator", landing_message(repo) == message)
        named = [base_name(repo)]
        git("checkout", "-q", first)
        named.append(base_name(repo))
        unknown = subprocess.run(["git", "-C", str(repo), "rev-parse", "-q", "--verify", named[1]], capture_output=True, check=False).returncode
        arm("base: it is named for a gate that takes one, and by a name git does not know where there is none",
            named == [second, NO_LANDING] and unknown != 0, named)
        (repo / "bx.toml").write_text("[land]\n", encoding="utf-8")
        try:
            landing_message(repo)
            refused = False
        except Refusal:
            refused = True
        arm("base: a bx.toml that gives none is refused", refused)


def struct_base_arms(arm) -> None:
    """The table of struct bases (check 6g): each rule on a table that keeps it and on one that breaks it."""
    def table(*rows: str) -> str:
        return "struct_bases! {\n    // Up to b.\n" + "".join(f"    {row}\n" for row in rows) + "}\n"

    def baseline(word: int, **entries: str) -> dict:
        size_t = {8: "unsigned long", 4: "unsigned int"}[word]
        return {"functions": {"zext_do": "int zext_do(const zext_a_t *)",
                              "zext_closure_x_call": "void zext_closure_x_call(const zext_told_t *)"},
                "types": {"size_t": f"typedef size_t = {size_t}", size_t: f"base {size_t} size={word}",
                          **{f"struct <{name}>": f"struct <{name}> {entry}" for name, entry in entries.items()}}}

    wide = baseline(8, zext_a_t="size=32 {struct_size@0:size_t; b@8:uint8_t; in@16:const zext_b_t *; late@24:int}",
                    zext_b_t="size=16 {struct_size@0:size_t; x@8:int}",
                    zext_told_t="size=16 {struct_size@0:size_t; x@8:int}", zext_plain_t="size=4 {x@0:int}")
    narrow = baseline(4, zext_a_t="size=16 {struct_size@0:size_t; b@4:uint8_t; in@8:const zext_b_t *; late@12:int}",
                      zext_b_t="size=8 {struct_size@0:size_t; x@4:int}",
                      zext_told_t="size=8 {struct_size@0:size_t; x@4:int}", zext_plain_t="size=4 {x@0:int}")
    held = {"zext_a_t": (24, 12), "zext_b_t": (16, 8)}
    source = {"a.rs": "sized_in!(unsafe zext_a_t);\nlet n = crate::struct_bases::zext_b_t;\n"}

    def found(rows=held, was=held, baselines=(wide, narrow), sources=source, said=(), unfiled=()) -> list[str]:
        return base_findings(PICO, rows, was, list(baselines), sources, list(said), unfiled)

    arm("struct bases: the table is read, its comments are not rows",
        struct_bases(table("zext_a_t: 24, 12;", "zext_b_t: 16, 8;"), "t") == held)
    refused = []
    for text in ("", table("zext_a_t: 24;"), table("zext_a_t: 24, 12;", "zext_a_t: 24, 12;")):
        try:
            struct_bases(text, "t")
        except Refusal as err:
            refused.append(str(err))
    arm("struct bases: no table, a row that is none and a struct with two rows are each refused", len(refused) == 3, refused)
    arm("struct bases: a table as the base has it passes, a base short of a struct that grew among its rows",
        found() == [], found())
    grown = {**held, "zext_a_t": (32, 16)}
    arm("struct bases: a base that moved to the struct's new end is refused",
        len(found(grown)) == 1 and "was 24, 12 and is 32, 16 now" in found(grown)[0], found(grown))
    arm("struct bases: a row taken away is refused, whatever a baseline still holds of it",
        any("has none now" in f for f in found({"zext_b_t": (16, 8)})), found({"zext_b_t": (16, 8)}))
    arm("struct bases: an approved change that names the struct lets it move, and one that names another does not",
        found(grown, said=["`zext_a_t` asks for late."]) == [] and len(found(grown, said=["`zext_b_t` moved."])) == 1)
    arm("struct bases: a new row is no change of an old one", found(was={"zext_b_t": (16, 8)}) == [])
    inside = found({**held, "zext_a_t": (20, 12)}, was={})
    arm("struct bases: a base inside a member is refused, by its width",
        len(inside) == 1 and "64 bits, 20," in inside[0], inside)
    apart = found({**held, "zext_a_t": (24, 8)}, was={})
    arm("struct bases: two widths that end before different members are refused",
        len(apart) == 1 and "before different members: in, late" in apart[0], apart)
    laid = {name: found({**held, "zext_a_t": (24, 8)}, was={}, unfiled=(f"`{name}` is laid out again.",))
            for name in ("zext_a_t", "zext_b_t")}
    arm("struct bases: a struct a pending break names is not held to the layout before it, and another is",
        laid["zext_a_t"] == [] and len(laid["zext_b_t"]) == 1, laid)
    pending = [{"change": "break", "release": False, "summary": "`zext_a_t` is laid out again."},
               {"change": "addition", "release": False, "summary": "`zext_b_t` is new."}]
    waits = [laid_out_at_filing(records) for records in (pending, [{**pending[0], "release": True}, pending[1]])]
    arm("struct bases: a layout waits for its filing where a pending record releases the major, and for a break alone",
        waits == [(), (pending[0]["summary"],)], waits)
    rowless = found({"zext_a_t": (24, 12)}, was={}, sources={"a.rs": "sized_in!(unsafe zext_a_t);"})
    arm("struct bases: a struct another points to is one a program sizes; one a closure's call hands on is not",
        len(rowless) == 1 and "zext_b_t is a struct a program sizes" in rowless[0], rowless)
    unread = found(sources={"a.rs": "sized_in!(unsafe zext_a_t);"})
    arm("struct bases: a row no door reads is refused", len(unread) == 1 and "reads the base of zext_b_t" in unread[0], unread)
    by_hand = found(sources={**source, "b.rs": "unsafe impl SizedIn for zext_a_t {}\nunsafe impl SizedIn for Grown {}\n"})
    arm("struct bases: an impl written by hand is refused, and a test's own type is not",
        len(by_hand) == 1 and by_hand[0].startswith("b.rs: ") and "zext_a_t" in by_hand[0], by_hand)
    declared = ("pub struct zext_a_t {\n    pub struct_size: usize,\n    #[cfg(feature = \"x\")]\n"
                "    pub reserved_size: [u8; 8 - size_of::<usize>()],\n    pub held: crate::b::zext_h_t,\n"
                "    pub at: *mut crate::b::zext_h_t,\n}\n"
                "pub struct zext_h_t {\n    pub first: u8,\n    pub reserved: [u8; 7],\n}\n")
    macro = "sized_in!(unsafe zext_a_t, reserved: [\n    #[cfg(feature = \"x\")]\n    reserved_size,\n    held.reserved,\n]);\n"
    test = "the_size_rule_holds::<zext_a_t>(&full, Z_OK, door);\n"

    def left(*texts: str) -> list[str]:
        return reserved_findings(PICO, {f"{at}.rs": text for at, text in enumerate(texts)})

    arm("reserved members: a list that names each, one of a struct it holds and one under a cfg, and a test pass",
        left(declared, macro, test) == [], left(declared, macro, test))
    short = left(declared, macro.replace("    held.reserved,\n", ""), test)
    arm("reserved members: one of a struct it holds left out is refused",
        len(short) == 1 and "member held.reserved is not in" in short[0], short)
    bare = left(declared, "sized_in!(unsafe zext_a_t as zext_a_read);", test)
    arm("reserved members: a struct read with no list is refused for each", len(bare) == 2, bare)
    extra = left(declared.replace("    pub reserved: [u8; 7],\n", ""), macro, test)
    arm("reserved members: a name the struct has not is refused",
        len(extra) == 1 and "held.reserved the struct does not have" in extra[0], extra)
    unasked = left(declared, macro, "the_size_rule_holds(&full, Z_OK, door);")
    arm("reserved members: a struct no test names to the size rule is refused",
        len(unasked) == 1 and "no test hands a door" in unasked[0], unasked)
    arm("reserved members: a struct of none asks no test",
        left("pub struct zext_a_t {\n    pub struct_size: usize,\n}\n", "sized_in!(unsafe zext_a_t);") == [])
    unknown = left("sized_in!(unsafe zext_a_t);")
    arm("reserved members: a struct no source declares is refused", len(unknown) == 1, unknown)
    arm("struct bases: the other library's rows are its own to judge",
        found({**held, "wz_capi_c_a_t": (1, 1)}, was={**held, "wz_capi_c_b_t": (1, 1)}) == [])


def layout_arms(arm) -> None:
    """How a struct lies (check 6h) and that a base is all of it (6i), each rule kept and broken."""
    size = "#if SIZE_MAX == 0xFFFFFFFFu\n  uint32_t reserved_size;\n#endif\n"
    tail = "#if SIZE_MAX > 0xFFFFFFFFu\n  uint8_t reserved[4];\n#endif\n"

    def header(body: str) -> dict[str, str]:
        return {"a.h": ("typedef uint64_t zext_wide_t;\n#define ZEXT_ROWS (2u * 2)\n"
                        "typedef void (*zext_call_t)(void *context);\n"
                        "typedef struct zext_set_t {\n  zext_wide_t slots;\n} zext_set_t;\n"
                        f"typedef struct zext_a_t {{\n  size_t struct_size;\n{body}}} zext_a_t;\n")}

    def found(body: str) -> list[str]:
        return layout_findings(header(body))

    kept = {body: found(body) for body in (
        size + "  uint64_t at;\n", size + "  zext_set_t set;\n", "  void *held;\n  uint64_t at;\n",
        size + "  void *held;\n  size_t len;\n  uint64_t at;\n",
        "  zext_call_t call;\n  bool set;\n  uint8_t reserved[sizeof(size_t) - 1];\n",
        "  uint32_t rows[ZEXT_ROWS];\n", "  uint32_t kind;\n" + tail)}
    arm("layout: a struct of the widest first, its reserve the alignment's on each width, is taken",
        not any(kept.values()), kept)
    broken = {
        "  void *held;\n  bool set;\n": "bytes no member names where a pointer has 64 bits, 7 at its end",
        "  uint64_t at;\n": "bytes no member names where a pointer has 32 bits, 4 before at",
        size + "  void *held;\n": "a reserved_size and no member lies otherwise",
        size + "  uint64_t at;\n  void *held;\n  uint32_t kind;\n  uint8_t reserved[4];\n":
            "a reserved_size and an even number of words",
        "  uint16_t kind;\n  uint8_t reserved[2];\n  uint32_t at;\n": "at after a narrower member",
        "  void *held;\n  bool set;\n  uint8_t reserved[7];\n":
            "ends in 7 reserved bytes where a pointer has 32 bits",
        "  void *held;\n  uint8_t reserved_tail[sizeof(size_t)];\n": "has reserved_tail: a struct has one reserve",
        "  void *held;\n  uint8_t _pad[sizeof(size_t)];\n": "has _pad: a struct has one reserve",
        "  uint8_t reserved[2];\n  bool set;\n  bool told;\n" + "  uint32_t at;\n": "its reserved before another member",
        "  zext_unsaid_t at;\n": "the size of zext_unsaid_t is said by no header"}
    said = {body: found(body) for body in broken}
    arm("layout: each rule broken is refused in its own words",
        all(any(want in one for one in said[body]) for body, want in broken.items()), said)

    def bases(row: tuple[int, int], was: dict, opens: bool) -> list[str]:
        return whole_base_findings(PICO, header("  void *held;\n"), {"zext_a_t": row}, was, opens)

    short = {"zext_a_t": (8, 4)}
    arm("whole base: a row that is all of its struct on both widths is taken",
        bases((16, 8), {}, True) == [] and bases((16, 8), short, False) == [], bases((16, 8), {}, True))
    arm("whole base: a short row is refused where a major opens, where it is new and where it moved, on one width too",
        all(len(one) == 1 for one in (bases((8, 4), short, True), bases((8, 4), {}, False),
                                      bases((8, 8), short, False), bases((16, 4), short, False))),
        bases((8, 4), short, True))
    arm("whole base: a row the base has is left short of a member a minor added", bases((8, 4), short, False) == [], None)


def landing_arms(arm, base: dict, text: str) -> None:
    """Two lanes from one base, each adding a capability, merged by git onto the trunk in either
    order and filed after each merge, as the queue lands them."""
    catalog_text = (CATALOG_FIXTURE.replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []')
                    .replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]'))
    lanes = {"lane-a": ("delta", 'id = "delta"\nabis = []', 'id = "delta"\nabis = ["pico"]'),
             "lane-b": ("epsilon", 'id = "epsilon"\nabis = ["c"]', 'id = "epsilon"\nabis = ["pico", "c"]')}
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp)

        def git(*args: str) -> int:
            return subprocess.run(["git", "-C", str(repo), "-c", "user.name=selftest",
                                   "-c", "user.email=selftest@invalid", "-c", "commit.gpgsign=false",
                                   "-c", "core.hooksPath=/dev/null", *args],
                                  capture_output=True, text=True).returncode

        def put(path: Path, content: str) -> None:
            (repo / path).parent.mkdir(parents=True, exist_ok=True)
            (repo / path).write_text(content, encoding="utf-8")

        steps = [git("init", "-q"), git("checkout", "-q", "-b", "trunk")]
        for path, content in {PICO_REGISTER: text, CATALOG: catalog_text, **generated(base), **PRESENT_FIXTURE}.items():
            put(path, content)
        steps += [git("add", "-A"), git("commit", "-q", "-m", "trunk")]
        for lane, (cap, was, now) in lanes.items():
            steps.append(git("checkout", "-q", "-b", lane, "trunk"))
            put(CATALOG, catalog_text.replace(was, now))
            put(PENDING / f"{lane}.toml", record_text(adds=[cap]))
            steps += [git("add", "-A"), git("commit", "-q", "-m", lane)]
        arm("landing: the fixture repository is made", steps == [0] * len(steps), steps)
        put(REVISION_H.parent / "unkept.h", "#define ZEXT_UNKEPT 1\n")
        listed = [documents_git(spec, PICO, repo) for spec in (":", "trunk:")]
        arm("landing: the headers of the index and of a commit are the ones git holds there, the checkout's "
            "every one", listed == [[REVISION_H.as_posix(), PRESENT_H.as_posix()]] * 2 and len(documents_fs(repo)) == 3, listed)
        (repo / REVISION_H.parent / "unkept.h").unlink()

        # An item on a trunk whose own register already says a name that is not public.
        red = dict(base, revisions=[dict(base["revisions"][0], summary="What wz-y does.\n"), *base["revisions"][1:]])
        steps = [git("checkout", "-q", "-b", "red", "trunk")]
        put(PICO_REGISTER, render_register(red))
        steps += [git("commit", "-q", "-a", "-m", "red")]
        for item, words in (("red-item", "What it does."), ("worded", "What wz-x does.")):
            steps += [git("checkout", "-q", "-b", item, "red")]
            put(CATALOG, catalog_text.replace(lanes["lane-a"][1], lanes["lane-a"][2]))
            put(PENDING / f"{item}.toml", record_text(adds=["delta"]).replace("What it does.", words))
            steps += [git("add", "-A"), git("commit", "-q", "-m", item)]
        steps += [git("checkout", "-q", "-b", "unrecorded", "red")]
        put(CATALOG, catalog_text.replace(lanes["lane-a"][1], lanes["lane-a"][2]))
        steps += [git("commit", "-q", "-a", "-m", "unrecorded")]
        role = Path("crates/wz-capi-coop/src/pool.rs")
        steps += [git("checkout", "-q", "-b", "roled", "red")]
        put(role, 'static POOL: os::ThreadRole = os::ThreadRole::new("wz-pool");\n')
        steps += [git("add", "-A"), git("commit", "-q", "-m", "roled")]
        added = {item: added_findings(repo, "red", item, (PICO,))
                 for item in ("red-item", "worded", "unrecorded", "roled")}
        arm("added: an item that names a thread by the core is refused before it lands, by its source and the role",
            len(added["roled"]) == 1 and added["roled"][0].startswith(f"{role.as_posix()}: ")
            and "'wz-pool'" in added["roled"][0], added["roled"])
        arm("added: a finding the base has is not the item's, and its own words and its unrecorded capability are",
            steps == [0] * len(steps) and added["red-item"] == []
            and len(added["worded"]) == 1 and "worded.toml: tells a reader 'wz-x'" in added["worded"][0]
            and len(added["unrecorded"]) == 1 and added["unrecorded"][0].startswith("delta: "), (steps, added))
        whole = check(read_git("red:", repo), pending_git("red:", repo), {PICO.name: notes_git("red:", PICO, repo)}, {},
                      {PICO.name: documents_git("red:", PICO, repo)}, (PICO,))
        arm("added: CONTROL: the base's own finding is one", len(whole) == 1 and "'wz-y'" in whole[0], whole)

        # An addition that adds no name, which the landing's compile of the headers refuses to file.
        baseline = PICO.baselines / "host--x86_64-linux-gnu.json"
        steps = [git("checkout", "-q", "-b", "recorded", "trunk")]
        put(baseline, "{}\n")
        put(CATALOG, catalog_text + '[[limit]]\nid = "held"\n')
        steps += [git("add", "-A"), git("commit", "-q", "-m", "recorded")]
        door = PRESENT_FIXTURE[PRESENT_H]
        nameless = {
            "said": (record_text(), {}),
            "commented": (record_text(), {PRESENT_H: f"/* zext_other(). */\n{door}"}),
            "named": (record_text(), {PRESENT_H: f"{door}int zext_other(void);\n"}),
            "repeated": (record_text(), {PRESENT_H: f"{door}{door}"}),
            "testing": (record_text(), {PRESENT_H.parent / UNSHIPPED[0]: "int zext_other(void);\n"}),
            "limited": (record_text(), {CATALOG: catalog_text + '[[limit]]\nid = "wide"\n'}),
            "profiled": (record_text(), {Path(PROFILES, "profiles/a.conf"): "CONFIG_A=y\n"}),
            "stamped": (record_text(), {Path(NAMING_OBJECTS[1]): "EXPECTED = {}\n"}),
            "rendered": (record_text(), {Path(NAMING_PROGRAMS[0]): "pass\n"}),
            "given": (record_text(adds=["delta"]),
                      {CATALOG: catalog_text.replace(lanes["lane-a"][1], lanes["lane-a"][2])}),
            "turned": (record_text(turns_on=["beta"]), {}),
            "meant": (record_text("meaning", reason="why", approved_by="the owner"), {}),
        }
        for item, (words, files) in nameless.items():
            steps += [git("checkout", "-q", "-b", item, "recorded")]
            for path, content in {PENDING / f"{item}.toml": words, **files}.items():
                put(path, content)
            steps += [git("add", "-A"), git("commit", "-q", "-m", item)]
        told = {item: nameless_additions(repo, "recorded", item, PICO) for item in nameless}
        arm("added: an addition that adds no name to a header, gives no row and turns nothing on is refused before "
            "it lands, a name in a comment or in a header no package holds being none",
            steps == [0] * len(steps) and all(len(told[item]) == 1 and f"{item}.toml: change = " in told[item][0]
                                              for item in ("said", "commented", "testing")), (steps, told))
        arm("added: CONTROL: one of a new name, a name said once more, a limit, a profile's line, the default build's stamp, the program "
            "that writes a build's header, a row or a capability turned on is not, nor is a meaning",
            all(told[item] == [] for item in nameless if item not in ("said", "commented", "testing")), told)
        # The headers moved with no record, which the next record may name.
        steps = [git("checkout", "-q", "-b", "unnamed", "recorded")]
        put(PRESENT_H, f"{door}int zext_other(void);\n")
        steps += [git("commit", "-q", "-a", "-m", "unnamed"), git("checkout", "-q", "-b", "late", "unnamed")]
        put(PENDING / "late.toml", record_text())
        steps += [git("add", "-A"), git("commit", "-q", "-m", "late")]
        arm("added: an addition recorded after the item that brought its name is not refused",
            steps == [0] * len(steps) and nameless_additions(repo, "unnamed", "late", PICO) == [], steps)
        arm("added: the item's findings hold it",
            nameless_additions(repo, "recorded", "said", PICO)[0] in added_findings(repo, "recorded", "said", (PICO,)))
        try:
            read_git("absent:", repo)
            unread = ""
        except Refusal as err:
            unread = str(err)
        arm("added: a commit git does not have is refused by its name", "absent" in unread, unread)

        # A policy no header names, whose name, values and unstated value the declaration alone holds.
        steps = [git("checkout", "-q", "-b", "ruled", "trunk")]
        put(CATALOG, catalog_text + POLICY_FIXTURE)
        steps += [git("commit", "-q", "-a", "-m", "ruled")]
        approved = {"reason": "why", "approved_by": "the owner"}
        for item, declaration, record in (
                ("unruled", POLICY_FIXTURE_REST, None),
                ("unruled-said", POLICY_FIXTURE_REST, record_text("meaning", **approved).replace("What it does.", "`chain` is retired."))):
            steps += [git("checkout", "-q", "-b", item, "ruled")]
            put(CATALOG, catalog_text + declaration)
            if record is not None:
                put(PENDING / f"{item}.toml", record)
            steps += [git("add", "-A"), git("commit", "-q", "-m", item)]
        ruled = {item: added_findings(repo, "ruled", item, (PICO,)) for item in ("unruled", "unruled-said")}
        arm("added: an item that takes a policy's name away with no record is refused, and one whose approved "
            "record says so is not", steps == [0] * len(steps) and len(ruled["unruled"]) == 1
            and ruled["unruled"][0].startswith("policy chain is gone: ") and ruled["unruled-said"] == [], (steps, ruled))
        file_tree(repo, lambda at, reason: None, (PICO,))
        filed_as = check(read_fs(repo), pending_fs(repo), {PICO.name: notes_fs(repo)}, {PICO.name: text},
                         {PICO.name: documents_fs(repo)}, (PICO,), catalog_text + POLICY_FIXTURE)
        arm("landing: the tree that filed the record passes against the base that still held the policy",
            pending_fs(repo) == [] and filed_as == [], filed_as)
        git("checkout", "-q", "-f", "trunk")

        def land(order: list[str]) -> tuple[list[int], list[str], list[tuple[str, int, int]]]:
            codes = [git("checkout", "-q", "-B", "landed-" + "-".join(order), "trunk")]
            findings, filed = [], []
            for lane in order:
                codes.append(git("merge", "-q", "--no-edit", lane))
                rows = file_tree(repo, lambda at, reason: None, (PICO,))
                row = rows[0][1] if rows else None
                codes += [git("add", "-A"), git("commit", "-q", "-m", f"filed {lane}")]
                register = read_register((repo / PICO_REGISTER).read_text(encoding="utf-8"))
                filed.append((lane, row and row["revision"], register["rows"][-1]["id"]))
                findings += check(read_fs(repo), pending_fs(repo), {PICO.name: notes_fs(repo)}, {PICO.name: text},
                                  {PICO.name: documents_fs(repo)}, (PICO,))
            return codes, findings, filed

        for order in (["lane-a", "lane-b"], ["lane-b", "lane-a"]):
            codes, findings, filed = land(order)
            arm(f"landing: {' then '.join(order)} merge without a conflict and pass the check",
                codes == [0] * len(codes) and findings == [], (codes, findings))
            arm(f"landing: {' then '.join(order)} take revisions 3 and 4 and ids 4 and 5 in queue order",
                filed == [(order[0], 3, 4), (order[1], 4, 5)], filed)


C_HEADER_FIXTURE = (
    "#ifndef WZ_CAPI_C_H\n#define WZ_CAPI_C_H\n"
    "/* wz_capi_c_old(void) is prose, not a declaration. */\n"
    "int32_t wz_capi_c_abi_version(void);\n"
    "size_t wz_capi_c_layout(size_t *out, size_t cap);\n"
    "#endif\n"
)


def fixture_c_register() -> dict:
    return {"released": [],
            "revisions": [{"revision": 1, "major": 1, "records": None, "summary": "First.\n"},
                          {"revision": 2, "major": 1, "records": None, "summary": "Second.\n"}],
            "rows": [{"id": None, "name": "wz_capi_c_abi_version", "since": 1, "retired": None},
                     {"id": None, "name": "wz_capi_c_old", "since": 1, "retired": 2},
                     {"id": None, "name": "wz_capi_c_layout", "since": 2, "retired": None}],
            "corrections": []}


def capi_c_arms(arm, pico_base: dict, pico_text: str) -> None:
    """The capi-c family: rows named by functions, its catalog read from a header, and a tree that
    holds both families, checked, generated and filed together."""

    def refused(call, needle: str) -> tuple[bool, str]:
        try:
            call()
        except Refusal as err:
            return needle in str(err), str(err)
        return False, "not refused"

    base = fixture_c_register()
    text = render_register(base, CAPI_C)
    arm("capi-c: the register reads back as it is written", read_register(text, CAPI_C) == base, text)
    arm("capi-c: a written register is written again byte for byte",
        render_register(read_register(text, CAPI_C), CAPI_C) == text)
    arm("capi-c: the register's head names the header its functions are read from",
        text.startswith(C_HEAD) and "wz_capi_c.h" in C_HEAD and "nm" in C_HEAD)
    register_refusals = [
        ("a row with an id", text.replace('name = "wz_capi_c_layout"', 'id = 3\nname = "wz_capi_c_layout"'),
         "unknown key(s) id"),
        ("a row with no since", text.replace("since = 2\n", ""), "since missing"),
        ("a row before one it follows",
         text.replace('name = "wz_capi_c_abi_version"\nsince = 1', 'name = "wz_capi_c_abi_version"\nsince = 2'),
         "in the order the revisions gave them"),
        ("a name that is no function", text.replace('"wz_capi_c_layout"', '"z_put"'), "each symbol has one row"),
        ("the pico family's name", text.replace('family = "capi-c"', 'family = "capi-pico"'), "not 'capi-c'"),
        ("a capability row", text + '\n[[capability]]\nid = 1\nname = "alpha"\n', "unknown key(s) capability"),
    ]
    for name, bad, needle in register_refusals:
        ok, detail = refused(lambda bad=bad: read_register(bad, CAPI_C), needle)
        arm(f"capi-c: register: {name} is refused", ok, detail)

    catalog = catalog_capi_c(C_HEADER_FIXTURE)
    arm("capi-c: the catalog is the functions the header declares, a mention in prose not among them",
        catalog == ["wz_capi_c_abi_version", "wz_capi_c_layout"], catalog)
    for name, bad, needle in [
        ("a header with no guard", "size_t wz_capi_c_layout(void);\n", "guard"),
        ("a header declaring no function", "#ifndef WZ_CAPI_C_H\n#endif\n", "declares no wz_capi_c_* function"),
    ]:
        ok, detail = refused(lambda bad=bad: catalog_capi_c(bad), needle)
        arm(f"capi-c: catalog: {name} is refused", ok, detail)

    pico_catalog = catalog_pico(CATALOG_FIXTURE)
    trees = {PICO.name: {"family": PICO, "register": pico_base, "catalog": pico_catalog},
             CAPI_C.name: {"family": CAPI_C, "register": base, "catalog": catalog + ["wz_capi_c_new"]}}

    def c_record(change: str = "addition", **keys: object) -> str:
        return record_text(change, family="capi-c", **keys)

    record_refusals = [
        ("a family of no register", record_text(family="capi-x"), "family 'capi-x'; it is one of capi-c, capi-pico"),
        ("a function the header lacks", c_record(adds=["wz_capi_c_absent"]), "does not hold as a function"),
        ("a function the register holds", c_record(adds=["wz_capi_c_layout"]), "holds since revision 2"),
        ("a name that is no function", c_record(adds=["alpha"]), "must be names of the capi-c catalog"),
        ("a retire of a function never held", c_record("break", reason="why", approved_by="the owner",
                                                   retires=["wz_capi_c_new"]), "never held"),
        ("a retire of a retired function", c_record("break", reason="why", approved_by="the owner",
                                                retires=["wz_capi_c_old"]), "revision 2 retired"),
        ("a meaning with no approval", c_record("meaning", reason="why"), "names who approved it"),
        ("a meaning with no reason", c_record("meaning", approved_by="the owner"), "names its reason"),
        ("a pico capability", record_text(family="capi-c", adds=["delta"]), "must be names of the capi-c catalog"),
        ("a turn-on of a family with no baselines", c_record(turns_on=["wz_capi_c_layout"]),
         "of a family with baselines"),
        ("a baseline reason of a family with no baselines",
         c_record(CORRECTION, corrects=1, reason="why", approved_by="the owner", baseline_reason="a: why"),
         "of a family with baselines"),
    ]
    for name, bad, needle in record_refusals:
        ok, detail = refused(lambda bad=bad: read_record(bad, "r", trees), needle)
        arm(f"capi-c: record: {name} is refused", ok, detail)
    plain = read_record(record_text(adds=["delta"]), "p", trees)
    arm("capi-c: a record that names no family is the pico family's", plain["family"] == PICO.name, plain)
    ok, detail = refused(lambda: pending_records(lambda path: c_record(adds=["wz_capi_c_new"]), ["a", "b"], trees),
                         "adds by two records")
    arm("capi-c: one function added by two records is refused", ok, detail)
    same = pending_records(lambda path: record_text(adds=["delta"]) if path.stem == "a"
                           else c_record(adds=["wz_capi_c_new"]), ["a", "b"], trees)
    arm("capi-c: records of two families are read together", [r["family"] for r in same] == ["capi-pico", "capi-c"],
        same)

    added = assign(base, [read_record(c_record(adds=["wz_capi_c_new"]), "n", trees)], CAPI_C)
    arm("capi-c: an added function is a row since the new revision, with no id",
        added["revisions"][-1]["revision"] == 3 and added["rows"][-1]
        == {"id": None, "name": "wz_capi_c_new", "since": 3, "retired": None}, added)
    meant = assign(base, [read_record(c_record("meaning", reason="Answers in place.", approved_by="the owner"),
                                      "m", trees)], CAPI_C)
    arm("capi-c: a meaning moves the revision, leaves the major and keeps its approval",
        meant["revisions"][-1]["revision"] == 3 and meant["revisions"][-1]["major"] == 1
        and meant["revisions"][-1]["summary"]
        == "What it does.\nA change of meaning, approved by the owner: Answers in place.\n", meant)
    arm("capi-c: a pico record numbers nothing of capi-c",
        assign(base, [plain], CAPI_C) is base and assign(pico_base, [read_record(
            c_record(adds=["wz_capi_c_new"]), "n", trees)], PICO) is pico_base)
    retired = assign(base, [read_record(c_record("break", reason="why", approved_by="the owner",
                                                 retires=["wz_capi_c_layout"]), "b", trees)], CAPI_C)
    arm("capi-c: a retire marks the row and keeps it; a break of an unreleased major leaves it",
        retired["rows"][2]["retired"] == 3 and retired["revisions"][-1]["major"] == 1, retired)

    files = generated(base, CAPI_C)
    arm("capi-c: the header and the Rust constant state the last revision",
        "#define WZ_CAPI_C_ABI_REVISION 2\n" in files[C_REVISION_H]
        and "pub const WZ_CAPI_C_ABI_REVISION: i32 = 2;\n" in files[C_REVISION_RS]
        and "GENERATED from docs/abi/capi-c/register.toml" in files[C_REVISION_RS], files)

    arm("capi-c: growth: an appended row and a retired mark of a new revision are growth",
        growth_findings(base, added, CAPI_C) == [] and growth_findings(base, retired, CAPI_C) == [])
    growth_refusals = [
        ("a row gone", dict(base, rows=base["rows"][:2]), "is gone"),
        ("a row put before the base's", dict(added, rows=[added["rows"][3]] + added["rows"][:3]), "first rows"),
        ("a new row of a filed revision", dict(added, rows=added["rows"][:3] + [dict(added["rows"][3], since=2)]),
         "no new revision"),
        ("a since moved", dict(base, rows=[dict(base["rows"][0], since=2)] + base["rows"][1:]), "keeps its row"),
    ]
    for name, now, needle in growth_refusals:
        found = growth_findings(base, now, CAPI_C)
        arm(f"capi-c: growth: {name} is refused", any(needle in f for f in found), found)

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        door = Path("crates/wz-capi-c/src/door.rs")
        pico_door = Path("crates/wz-capi-pico/src/door.rs")
        with_delta = CATALOG_FIXTURE.replace('id = "epsilon"\nabis = ["pico", "c"]', 'id = "epsilon"\nabis = ["c"]')
        without_delta = with_delta.replace('id = "delta"\nabis = ["pico"]', 'id = "delta"\nabis = []')
        c_three = dict(base, revisions=base["revisions"] + [
            {"revision": 3, "major": 1, "records": None, "summary": "Third.\n"}])

        def put(path: Path, content: str) -> None:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(content, encoding="utf-8")

        def lay(*pending: tuple[str, str], header: str = C_HEADER_FIXTURE, c_register: dict = base) -> None:
            for path in sorted(root.rglob("*"), reverse=True):
                path.unlink() if path.is_file() else path.rmdir()
            pico_adds = any("family" not in record for _, record in pending)
            files = {PICO_REGISTER: pico_text, CATALOG: with_delta if pico_adds else without_delta,
                     C_REGISTER: render_register(c_register, CAPI_C), C_HEADER: header,
                     BASELINES / "arm--target.json": "{}\n", **generated(pico_base), **PRESENT_FIXTURE,
                     **generated(c_register, CAPI_C)}
            files.update({PENDING / f"{name}.toml": record for name, record in pending})
            for path, content in files.items():
                put(path, content)

        def findings() -> list[str]:
            return check(read_fs(root), pending_fs(root), {f.name: notes_fs(root, f) for f in FAMILIES},
                         {PICO.name: pico_text, CAPI_C.name: text},
                         {f.name: documents_fs(root, f) for f in FAMILIES})

        with_new = C_HEADER_FIXTURE.replace("#endif", "int wz_capi_c_new(void);\n#endif")
        lay()
        arm("capi-c: check: a tree of both families as generate writes them passes", findings() == [], findings())
        put(C_REVISION_RS, files[C_REVISION_RS].replace("= 2;", "= 3;"))
        arm("capi-c: check: its generated file edited by hand is refused",
            any("crates/wz-capi-c/src/revision_generated.rs" in f for f in findings()), findings())
        lay(header=with_new)
        arm("capi-c: check: a function the header declares and no row holds is refused",
            any(f.startswith("wz_capi_c_new: a function wz_capi_c.h declares that no row") for f in findings()),
            findings())
        lay(header=C_HEADER_FIXTURE.replace("#endif", "/* Each door of the library (rule E2). */\n#endif"))
        arm("capi-c: check: the words of the core's design in a header are capi_manual.py's, not judged here",
            findings() == [], findings())
        lay(header=C_HEADER_FIXTURE.replace("size_t wz_capi_c_layout(size_t *out, size_t cap);\n", ""))
        arm("capi-c: check: a function the header lost is refused",
            any(f.startswith("wz_capi_c_layout: held by the register") for f in findings()), findings())
        lay(("lane", c_record(adds=["wz_capi_c_new"])), header=with_new)
        arm("capi-c: check: a pending record adds it, and the generated files may stay as committed",
            findings() == [], findings())
        put(PENDING / "lane.toml", c_record(adds=["wz_capi_c_new"]).replace("What it does.", "Placed by wz_x.py."))
        arm("capi-c: check: a pending record whose words name a script is refused",
            [f.split(", a file")[0] for f in findings()] == ["docs/abi/pending/lane.toml: tells a reader 'wz_x.py'"],
            findings())
        put(PENDING / "lane.toml", c_record(adds=["wz_capi_c_new"]))
        arm("capi-c: records: the baseline gate's reading is the pico family's records alone",
            records_fs(root) == [] and [r["name"] for r in records_fs(root, CAPI_C.name)] == ["lane"])
        arm("capi-c: stated: a tree as committed states the register", stated_register(root, CAPI_C.name) == base)
        written = generate(root)
        arm("capi-c: generate writes the capi-c files alone, numbered on this tree",
            written == [C_REVISION_H.as_posix(), C_REVISION_RS.as_posix()] and findings() == []
            and "#define WZ_CAPI_C_ABI_REVISION 3\n" in (root / C_REVISION_H).read_text(), (written, findings()))
        stated = stated_register(root, CAPI_C.name)
        arm("capi-c: stated: a tree after generate states the record numbered",
            stated["revisions"][-1]["revision"] == 3 and stated["rows"][-1]["name"] == "wz_capi_c_new"
            and stated_register(root, PICO.name) == pico_base, stated["revisions"][-1])
        lay(("lane", record_text(adds=["delta"])))
        put(door, "/// Since revision " + token_of("lane") + ".\n")
        arm("capi-c: check: its token naming a record of the other family is refused",
            any(f.startswith("crates/wz-capi-c/src/door.rs:1: ") and "of capi-c" in f for f in findings()),
            findings())

        lay(("pico-lane", record_text(adds=["delta"])), ("c-lane", c_record(adds=["wz_capi_c_new"])),
            ("c-meaning", c_record("meaning", reason="why", approved_by="the owner")), header=with_new,
            c_register=c_three)
        put(door, "/// Since revision " + token_of("c-lane") + ".\n")
        put(pico_door, "/// Since revision " + token_of("pico-lane") + ".\n")
        reasons: list[str | None] = []
        rows = file_tree(root, lambda at, reason: reasons.append(reason))
        c_filed = read_register((root / C_REGISTER).read_text(encoding="utf-8"), CAPI_C)
        arm("capi-c: file: one revision a family, the baselines written once, for the pico family",
            [(name, row["revision"], row["records"]) for name, row in rows]
            == [("capi-pico", 3, ["pico-lane"]), ("capi-c", 4, ["c-lane", "c-meaning"])] and reasons == [None], rows)
        arm("capi-c: file: the function is a row since the revision, and the meaning is on its line",
            c_filed["rows"][-1] == {"id": None, "name": "wz_capi_c_new", "since": 4, "retired": None}
            and "A change of meaning, approved by the owner: why\n" in c_filed["revisions"][-1]["summary"],
            c_filed["revisions"][-1])
        arm("capi-c: file: each family's note keeps its token, and the records are gone",
            (root / door).read_text() == "/// Since revision " + token_of("c-lane") + ".\n"
            and (root / pico_door).read_text() == "/// Since revision " + token_of("pico-lane") + ".\n"
            and pending_fs(root) == [])
        arm("capi-c: file: each family's token resolves to its family's revision after the filing",
            [resolve(token_of(name), record_numbers(root)[family])
             for family, name in ((CAPI_C.name, "c-lane"), (PICO.name, "pico-lane"))] == ["4", "3"])
        found = check(read_fs(root), pending_fs(root), {f.name: notes_fs(root, f) for f in FAMILIES},
                      {PICO.name: pico_text, CAPI_C.name: render_register(c_three, CAPI_C)},
                      {f.name: documents_fs(root, f) for f in FAMILIES})
        arm("capi-c: file: the filed tree passes the check and grew from the one before", found == [], found)

        # The place bx runs the action in holds its inputs alone, and no generated Rust source need be one.
        for named, record in (("pico-lane", record_text(adds=["delta"])),
                              ("c-meaning", c_record("meaning", reason="why", approved_by="the owner"))):
            lay((named, record))
            for path in (REVISION_RS, CAPABILITIES_RS, C_REVISION_RS):
                (root / path).unlink()
            file_tree(root, lambda at, reason: None)
            filed_trees = _trees(read_fs(root))
            lost = [path.as_posix() for family in FAMILIES
                    for path, content in generated(filed_trees[family.name]["register"], family).items()
                    if read_fs(root)(path) != content]
            arm(f"file: with {named} alone, every family's generated files stand where none was held",
                lost == [], lost)

        lay(("c-lane", c_record(adds=["wz_capi_c_new"])), header=with_new)
        held = {path.relative_to(root): path.read_bytes() for path in root.rglob("*") if path.is_file()}

        def broken(at: Path, reason: str | None) -> None:
            raise Refusal("never asked")

        try:
            file_tree(root, broken, (PICO, CAPI_C, Family(
                name="capi-x", register=Path("docs/abi/capi-x/register.toml"), rows="symbol", head="",
                catalog=C_HEADER, read_catalog=catalog_capi_c, catalog_noun="function", row_re=C_DOOR_RE,
                render=lambda register: {}, token_dirs=(), headers=C_HEADER.parent, thread_sources=(), beside=(),
                baselines=None)))
            gone = False
        except Refusal:
            gone = True
        arm("capi-c: file: a family whose register is missing refuses, and nothing is written",
            gone and held == {path.relative_to(root): path.read_bytes() for path in root.rglob("*") if path.is_file()})


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        return selftest()
    if argv == ["generate"]:
        try:
            written = generate(ROOT)
        except (OSError, Refusal) as err:
            print(f"abi_register: REFUSED {err}", file=sys.stderr)
            return 1
        print(f"abi_register: wrote {', '.join(written)}" if written else "abi_register: nothing to write")
        return 0
    if argv == ["--pending"]:
        for name in pending_fs(ROOT):
            print(name)
        return 0
    if argv == ["--landed-before"]:
        try:
            print(base_name())
        except (OSError, Refusal) as err:
            print(f"abi_register: REFUSED {err}", file=sys.stderr)
            print(NO_LANDING)
            return 1
        return 0
    if argv == ["--generated"]:
        try:
            trees = _trees(read_fs(ROOT))
            named = [path for family in FAMILIES for path in generated(trees[family.name]["register"], family)]
        except (OSError, Refusal) as err:
            print(f"abi_register: FAIL {err}", file=sys.stderr)
            return 1
        for path in named:
            print(path.as_posix())
        return 0
    if argv == ["file"]:
        try:
            rows = file_tree(ROOT, write_baselines_with_the_gate)
        except (OSError, Refusal) as err:
            print(f"abi_register: REFUSED {err}; every file is as it was", file=sys.stderr)
            return 1
        if not rows:
            print("abi_register: no pending record; nothing to file")
        for family, row in rows:
            if "major" not in row:
                print(f"abi_register: filed {', '.join(row['records'])} as a correction of {family} "
                      f"revision {row['revision']}")
                continue
            print(f"abi_register: filed {', '.join(row['records'])} as {family} revision {row['revision']}, "
                  f"major {row['major']}")
        return 0
    if argv[:1] == ["--check"] and len(argv) <= 2:
        spec = argv[1] if len(argv) == 2 else None
        if spec is not None and not spec.endswith(":"):
            print("abi_register: --check takes ':' (the index) or '<rev>:' (a commit)", file=sys.stderr)
            return 2
        try:
            if spec is None:
                read, names = read_fs(ROOT), pending_fs(ROOT)
                notes = {family.name: notes_fs(ROOT, family) for family in FAMILIES}
                documents = {family.name: documents_fs(ROOT, family) for family in FAMILIES}
                doors = {family.name: doors_fs(ROOT, family) for family in FAMILIES}
            else:
                read, names = read_git(spec), pending_git(spec)
                notes = {family.name: notes_git(spec, family) for family in FAMILIES}
                documents = {family.name: documents_git(spec, family) for family in FAMILIES}
                doors = {family.name: doors_git(spec, family) for family in FAMILIES}
        except Refusal as err:
            print(f"abi_register: FAIL {err}", file=sys.stderr)
            return 1
        bases = {}
        try:
            grew_from = landed_before("HEAD" if spec in (None, ":") else spec[:-1], landing_message())
        except Refusal as err:
            print(f"abi_register: FAIL {err}", file=sys.stderr)
            return 1
        for family in FAMILIES:
            bases[family.name], compared = base_register(family, grew_from)
            print(f"abi_register: {family.name}: {compared}")
        at_base = read_git(f"{grew_from}:") if grew_from is not None else lambda _: None
        findings = check(read, names, notes, bases, documents, declared=at_base(CATALOG),
                         sized=SizedDoors(at_base(STRUCT_BASES), doors))
        for finding in findings:
            print(f"abi_register: FAIL {finding}", file=sys.stderr)
        if findings:
            return 1
        trees = _trees(read)
        records = pending_records(read, names, trees)
        for family in FAMILIES:
            register = trees[family.name]["register"]
            last = register["revisions"][-1]
            print(f"abi_register: PASS {family.name} revision {last['revision']}, major {last['major']}, "
                  f"{len(register['rows'])} {family.rows} row(s), "
                  f"{sum(r['family'] == family.name for r in records)} pending record(s)")
        return 0
    if len(argv) == 2 and argv[0] == "--added":
        base, dots, head = argv[1].partition("..")
        if not base or not dots or not head or head.startswith("."):
            print("abi_register: --added takes '<base>..<commit>'", file=sys.stderr)
            return 2
        try:
            findings = added_findings(ROOT, base, head)
        except Refusal as err:
            findings = [str(err)]
        for finding in findings:
            print(f"abi_register: FAIL {finding}", file=sys.stderr)
        if findings:
            return 1
        print(f"abi_register: PASS {head[:12]} adds no finding to {base[:12]}'s")
        return 0
    if argv[:1] == ["--shown"] and len(argv) <= 2 and (len(argv) == 1 or argv[1].endswith(":")):
        read = read_fs(ROOT) if len(argv) == 1 else read_git(argv[1])
        try:
            shown = {family.name: shown_revisions(read_register(text, family))
                     for family in FAMILIES if (text := read(family.register)) is not None}
        except Refusal as err:
            print(f"abi_register: FAIL {err}", file=sys.stderr)
            return 1
        print(json.dumps(shown, indent=1, ensure_ascii=False))
        return 0
    if len(argv) == 2 and argv[0] == "--landed" and argv[1].endswith(":") and argv[1] != ":":
        try:
            findings = landed_findings(pending_git(argv[1]))
        except Refusal as err:
            findings = [str(err)]
        for finding in findings:
            print(f"abi_register: FAIL {finding}", file=sys.stderr)
        if findings:
            return 1
        print(f"abi_register: PASS {argv[1][:12]} holds no pending record")
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
