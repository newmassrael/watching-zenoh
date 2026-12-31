#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R4831 (debt-capi-surface-not-frozen) -- the pico C ABI held to a committed baseline; Round 4831
registered the debt this gate answers.

Design: docs/design/capi-abi-baseline.md. What a C program compiled against the package headers
depends on -- the prototypes of the functions it calls, the layouts of the types it allocates or
passes, the values it compiles in -- is read from DWARF of a probe object: the package headers
(zenoh-pico.h through the config.h of the library's arm, zext.h with the zext/ headers it
includes, and zext_spi.h: EXT_ROOTS) compiled by each target's C compiler with -g. No fact is
parsed out of header text, because a header's layout is not in its text: it is a compiler's
reading of the text for one data model.

    --check              compare every arm and target with its baseline, and read each arm's C++
                         linkage (also with no argument)
    --write [--reason R] rewrite the baselines from the headers (the landing's act; see below)
    --against REV        with --check: judge the committed baselines' own change since REV
                         (default: the last landing before HEAD, abi_register.landed_before), so a
                         hand-edited baseline is judged as the headers are
    --check --profile-file PATH --baselines DIR [--target T]...
                         compare the arm of a profile kept outside this tree with the baselines its
                         keeper holds in DIR (section A profile kept outside this tree)
    --write --profile-file PATH --baselines DIR [--target T]... [--reason R]
                         write those baselines
    --restate N --reason R
                         write R as the reason each baseline records for its change of revision
                         N: the landing's act for a correction of N's words (abi_register.py,
                         section Corrections); no compiler, and no fact of a baseline moves
    --macros             hold the capability macros each arm's profile states to the baselines alone:
                         no compiler, no header and no zenoh-pico checkout (section Declared changes)
    --macros BASE..HEAD  what the commit HEAD brings of --macros' findings that the commit BASE has not,
                         each read from the commit: what a submission and a landing are refused by
                         (scripts/lib/land_preflight.py, gate 1j of .githooks/pre-push)
    --filing-reads       read what a filing reads beside the headers it compiles, write nothing and
                         print the modules that read it (section The landing's action)
    --selftest           every class of change, and C++ linkage, on fixture headers
    --extract --population P --out M
                         write the ABI model of the population file P (any C library's headers,
                         read as the core's are) to M; no baseline is read or written
    --compare A B [--out D]
                         write, as JSON (to D, else to stdout), each name whose fact differs
                         between the models or baselines A and B, and whether it is an addition
                         or a break; exit 0 whenever they compared

## The population

Every name a program may write that the package headers declare: functions, variables, types and
object-like macros, whatever they start with. What tells a package header from a system one is where
the file lies, the package include trees, and never a name: a list of prefixes would leave out each
name of a prefix it does not state. Two kinds of name are left out: one C reserves (an underscore first), which zenoh-pico writes what is its own by, and the macro a
header guards itself by. A function the headers define static is held with that word: a program compiles
its own copy, and no library exports it. An enum of a reserved name is held for the constants of it that
are not. Among the macros are the capability ones (ZEXT_FEATURE_*) the arm's config.h states, which a
program's #if reads as it reads ZEXT_HAS_*.
A limit's value (ZEXT_LIMIT_*) the arm's config.h states is not among them: it is a number of one
build, which the build states another of as it likes, and no layout or function follows it.
Every type a public type or a public prototype holds by value is held with it, whatever its name,
because a program that allocates the public type allocates it too. A pointer holds only its
pointee's name.

That population is one value of Population (core_population): its include roots, entry headers,
defines and flags, target, and the arm's config.h as a generated header, and the names it keeps, which
for another library may be those of prefixes a population file states.
--extract reads any other value, stated in a JSON file (population_of), by the same probe and
writes its facts in format 2's notation as a model (MODEL_KEYS): the facts of a baseline, without
its major, revision, open enums or changes, which hold the core's surface alone. Two models, or a
model and a baseline, compare by their kinds (current) with differences, which --compare writes
as JSON (DIFF_KEYS) so that no other tree imports this module. Design section 11.

## What may change (design section 4)

ADDITIONS: a new function, type or macro; an enumerator added to an enum the baseline lists as
open; a member appended to a sized struct (its first member, at offset 0, is struct_size); bytes
of a reserved member (reserved, reserved_*) given names, the size and every other member as they
were, which a program built before wrote and read as zero, so a name whose zero means what the bytes
meant (none, the default) is an addition; a
member, a parameter or a return spelled by another typedef of the same arithmetic type (synonyms), as
a family of constants given a type of its own is, for a typedef names a type and makes none; the
interface minor (ZEXT_INTERFACE_MINOR) raised, which zext_spi.h moves when a function or a
field is added (its major moves when one changes meaning or goes, so a change of the major is a
break); a capability macro (ZEXT_FEATURE_*, Z_FEATURE_*) turned on, from 0 to 1, which a program's
#if reads as a capability the library now has (turned off, from 1 to 0, it is a break: what the
program asked for is gone); the revision (ZEXT_ABI_REVISION) raised, which the landing moves with every addition and
never moves back (lowered, it is a break; a change of ZEXT_ABI_MAJOR is one, which the move of the
major accepts as it accepts any break).
BREAKS: everything else that differs.

The numbers are not written by a change. A lane declares its change in a pending record
(docs/abi/pending/), and the landing numbers it in the register (docs/abi/capi-pico/register.toml),
generates zext/revision.h and revision_generated.rs from it and then runs --write with the pinned
compiler (scripts/abi-file.sh, docs/design/abi-revision-at-landing.md); a lane runs neither.
--write refuses additions unless WZ_CAPI_PICO_ABI_REVISION has moved past the revision the baseline
records, and refuses breaks unless the revision has moved too and --reason names why (kept in the
baseline's changes list); a break of a major recorded as released is refused too unless
WZ_CAPI_PICO_ABI_MAJOR has moved past it: section The ABI major. Within a released major a break is
refused unless it is an erratum. --check
refuses a baseline that no longer matches the headers, a baseline whose major or revision is not
the source's or that holds a key --write does not write, and a committed baseline change that
--write would have refused.

## Declared changes

A change of the headers lands with a pending record (docs/abi/pending/, abi_register.py) that
declares its kind, and the kind is held to what the headers show against the baselines, over every
arm and target at once and the records of one landing together:
  - a break of classify (a signature, a value or a layout changed) needs a record of
    change = "break";
  - an addition of classify (a new name) needs a record of change = "addition" or "break";
  - a record of change = "addition" needs a new name, or a capability it numbers, whose ZEXT_CAP_
    macro the landing generates;
  - a record of change = "break" needs a break, or a capability it retires;
  - a record of change = "meaning" changes what a door does as its documentation states it, which
    no probe reads: it needs no change of the surface and covers none;
  - a capability macro an arm turns on (ZEXT_FEATURE_*, or a zenoh-pico switch a capability's
    `maps` rows or pico_flags_all give it) needs a record of change = "addition" or "break" that
    names that capability, or one that implies it, in adds (a capability it numbers) or turns_on
    (one the register numbers already, which a profile turns on): a record of another change
    does not cover it, so a profile that turns a door on lands with the record that tells a
    reader so, and a filing never writes it into the revision of an unrelated record
    (unnamed_turn_ons). A macro no capability states is held by the kinds alone.
Those macros are a function of the declaration and the profiles, so --macros reads them without the
headers (stated_macros), in seconds and on any machine that holds the pinned Kconfig interpreter.
The whole --check needs the pinned compiler and runs after a landing, and abi-file runs it only for
a landing that holds a record, so a profile that turned a capability on with no record used to land
and the next landing that held one was refused for it. --macros BASE..HEAD is asked of every item
and of every landing: a macro HEAD's arms state otherwise than its baselines, that no pending record
of HEAD declares and that BASE has not left so already, is refused.
The default build of the pico C library, the one a build that names nothing makes, is a surface
too: abi_stamp_gate.py pins its stamp (EXPECTED, the one list of what each family's default build
states), and each baseline records the stamp pinned when it was written (its key `stamp`), so the
pin is held here against the last recorded baseline by the same rules, whatever the base
pins: a break that landed with no record is still one, and can be recorded late, and a break a
landing has written into the baselines is no change, so it cannot be recorded twice. A capability
it stated on and states off, a key gone or another value moved is a break; one turned on or a key
added is an addition, which the baselines record as well. This gate keeps no copy of that pin: it
reads abi_stamp_gate.py's text (pinned_layouts), and for a baseline written before baselines
recorded the stamp, that text at the commit that last wrote the baseline.
The numbers a landing writes from the register (ZEXT_ABI_REVISION, ZEXT_ABI_MAJOR) and the
interface minor that moves with an addition are no change a record declares. A meaning and a
break name who approved them (approved_by), which abi_register.py holds. --check judges a checkout
that holds pending records by these rules, in place of reading its difference as a stale
baseline, and refuses a difference no record declares; --write writes nothing when they fail.

## The landing's action

The action abi-file of bx.toml files a landing's records, and its inputs are what bx keeps a filing by
and lays for it. --check holds them to what a filing reads (filing_findings): the filer reads all of it,
with no compiler, under an audit of what it opens, and a path it reads that no input names is refused,
as is an input that names nothing it reads, one that meets what another action writes and it does not
read, and a program it starts.

## A profile kept outside this tree

The baselines above are of the combinations wz's own lanes build. A repository that builds a library
of a profile of its own (pico_windows_package.py --build --profile-file) holds that library's surface
itself, with the same probe: --profile-file PATH names the profile, read and refused as the package
script reads it, and --baselines DIR the directory of its baselines, <ID>--<target>.json, which is the
caller's to choose and lies in this checkout only where git ignores it: this repository keeps no other
one's profile or baselines. --target names the targets held, each once or more (the Windows package's
are x86_64-windows and x86-windows); with none, every target the profile's capabilities can be had on.

The core's rules of a change do not judge such a baseline, because they ask for what its keeper
cannot do: move the core's revision, its major or its register. A profile that turns a capability on
changes its library's surface at the same revision of the core. So --write records an addition as it
stands, and a break only with --reason, kept in the baseline's changes with the core's major and
revision it was read at; so is a reading of an older core than the baseline records, which takes back
what the newer one added. What a break asks of the library's own version is its keeper's rule.
--check fails on every difference, naming each an addition or a break as classify does, on a
baseline that is missing, of another revision or not as --write writes it, and on what the header
rules and the C++ linkage find of that arm. It reads nothing of its keeper's history. A run that
cannot judge (no pinned compiler, no Kconfig interpreter, a named target the profile is not held on)
is refused, never deferred, and a baseline of the profile in DIR whose target was not asked is named
as not judged.

## Formats

A baseline records the format its facts are spelled in. Format 2 (FORMAT_VERSION) writes a pointer's
own qualifier after its star (char *const) and keys a struct, union or enum that a typedef of its
own name names as struct <T> on every target. A baseline of another format is refused.

## Which names a baseline holds

A baseline that states names = "declared" (NAMES) holds the whole population. One that states none was
written when the population was the names of PREFIXED alone. What it lacks is no change of the headers, so
no revision is its own: the probe reads both populations from one DWARF (PREFIXED_ALONE), such a baseline is
judged by the names it holds, and the next --write, whatever change numbers that landing, rewrites it whole
and records NAMES_CHANGE in its changes. --check says how many are left, and judges a committed rewrite
against the headers' own reading, so without the pinned compiler that judgement is deferred. zext's own
names were always held, so no change of wz's hides in such a rewrite.

## An erratum within a major

A major holds what a program can link. A function the headers declared and the arm never
exported was never linkable, so a baseline may lose it within its major when all three of these
hold, which --write checks and --check checks again in a committed baseline:
  1. every break is a function's removal, or the removal of a type whose name is not public (reserved,
     or a type of the language) and which left the population with those functions: no public type,
     prototype, member, enumerator or macro changed, so nothing that is still declared held such
     a type by value and only the removed functions can have brought it in. A public type that
     goes, or any type whose definition changes, is still a break;
  2. the extension headers (zext.h, the zext/ headers it includes, zext_spi.h) still declare each
     removed function, only under #if blocks of the file that declares it that name capability macros
     (ZEXT_FEATURE_*, Z_FEATURE_*) and nothing else, and the arm's own config.h turns them off: the
     declaration is not in those headers preprocessed with that config.h for that target;
  3. --reason names why.
The change is recorded in the baseline's changes as {"erratum": ERRATUM, "functions": [...]} with its
reason, and "types": [...] when types left with the functions. Any other break within a major
recorded as released is refused: it moves the major.

## The ABI major (design section 10; rule R0 of docs/design/zext-conventions.md)

No baseline is frozen, ever (owner's ruling, 2026-12-04). Within one released ABI major the
surface only grows, by the additions above, each moving the revision. A break is made
whenever a better structure is found, and it moves the major: WZ_CAPI_PICO_ABI_MAJOR in
crates/wz-capi-pico/src/revision_generated.rs, generated from the register, the one number the
Windows package names the DLL with (<library>-<major>.dll), which this gate reads with the package script's own reader
(pico_windows_package.abi_major) and zext/version.h states as ZEXT_ABI_MAJOR. A library of a new
major is a new file, so no program built against the old major loads it. The major never moves
back. Each baseline records the major it belongs to ("major"; one written before baselines
recorded it belongs to the ZEXT_ABI_MAJOR its own macros state), and a break is recorded in its
changes as {"major": M, "revision": N, "reason": R, "breaks": [...]}.

A major binds a program only once it is recorded as released. The majors recorded as released
are recorded in one place, the register's released majors (a pending record with release = true
records the current one at its landing), generated as WZ_CAPI_PICO_RELEASED_MAJORS beside the major
in revision_generated.rs, read by the package script's own reader
(pico_windows_package.released_majors), whose --release refuses a
package of a major the commit does not record, so the record cannot lag a package. A baseline whose
major is not recorded there belongs to a major no program can have been built against: a break of
it moves the revision alone, as an addition does, with --reason, and is recorded under that same
major. This is no freeze and no exemption: from the commit that records a major as released, its
breaks move the major.

The revision does not restart when the major moves. It stays one monotone integer (rule V1), so a
"since revision N" note names one surface across majors and a program's #if ZEXT_ABI_REVISION >= N
keeps its meaning when the program is rebuilt against a later major; a break moves it as every
change does. The major says which library a program can load, the revision orders the headers.

## Header rules (design section 9)

--check also holds the package headers to four rules, on every arm and target, and fails on each
finding, which names the header and line or the type, and the arms and targets it holds on.
"zext's headers" are zext.h, every zext/ header it includes and zext_spi.h, each as the probe's
line markers name it:
  1. a struct with a struct_size member has it first, at offset 0, as a size_t;
  2. a zext_ struct or union has no implicit padding, between members, between bit-fields, inside
     an anonymous member or at its end: every bit is a member;
  3. a ZEXT_FEATURE_* guard in zext's headers encloses functions only: a type or an object-like
     macro under one is a finding, except a macro that states a capability (ZEXT_FEATURE_*,
     ZEXT_HAS_*);
  4. every error name a comment of zext's headers names (Z_EINVAL, Z_ERR_*, _Z_ERR_*, ZEXT_ERR_*)
     is an integer constant a package header defines, as the compiler reads them for that arm.
The layouts are read from the probe's DWARF, the guards from the AST's declarations and the
headers' #if lines, the defined names by the compiler. A guarded declaration is seen on the arms
that turn its guard on.

## C++ linkage (design section 7)

A C++ program built against the same headers links the library's C names only where the headers
declare their functions inside extern "C". For each arm, --check compiles one C++17 translation
unit of the same headers (zig c++, on x86_64-linux-gnu alone: linkage is spelled by the header
text, not by the target) holding the address of every function the C probe accepted, and reads
the object's undefined symbols with readelf. A function asked for by a mangled (_Z) name instead
of its C name fails as declared without C linkage; headers that do not compile as C++ fail with
the compiler's words. Neither is seen by a compile-only check: the failure is the linker's.
"""
from __future__ import annotations

import concurrent.futures
import dataclasses
import functools
import hashlib
import io
import json
import os
import pathlib
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Callable, Collection, Iterable, Iterator
from typing import IO

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from artifact_root import artifact  # noqa: E402
import drop_in_header_gate as dig  # noqa: E402  the one list of the extension headers
import jobs as wz_jobs  # noqa: E402  the one count of every pool's workers

PICO_INCLUDE = ROOT / "vendor" / "zenoh-pico" / "include"
EXT_INCLUDE = dig.EXT.parent
# The extension headers a package holds, each included by its own reader after zenoh-pico.h:
# zext.h by a program, zext_spi.h by an extension library (rule H3 of
# docs/design/zext-conventions.md), which zext.h does not include. The population holds both.
EXT_ROOTS = ("zext.h", "zext_spi.h")
BASELINES = ROOT / "docs" / "abi" / "capi-pico"
FORMAT = "wz-capi-abi-baseline"
FORMAT_VERSION = 2

# One compiler for every target, pinned, so a baseline is the same bytes on every machine: gcc and
# clang spell a type's name differently in DWARF ('long int', 'long'), and two versions of one may
# too. zig ships clang with the C headers of each target (glibc, MinGW-w64), so no target needs a
# toolchain of its own. The one scripts/provision-zig.sh installs (by version and hash) in this
# checkout's products is used first, then a zig on PATH, which must be the same version.
ZIG_VERSION = "0.16.0"
PROVISIONED_ZIG = artifact(f"target/zig-{ZIG_VERSION}") / ("zig.exe" if os.name == "nt" else "zig")
ZIG = str(PROVISIONED_ZIG) if PROVISIONED_ZIG.is_file() else "zig"
# A job that provisions the gate's tools (zig, readelf, kconfiglib) arms it: there an absent tool
# is a provisioning regression, so the gate fails rather than defers.
REQUIRED = bool(os.environ.get("WZ_C0_REQUIRE")) or os.environ.get("WZ_KCONFIG_REQUIRE") == "1"
# The Windows target is laid out by the x86_64-w64-windows-gnu ABI (LLP64, MSVC's struct and
# bit-field layout, which clang's MinGW target follows), written as an ELF object: zig emits
# CodeView for a COFF object and the probe reads DWARF. The object format is the container only.
# Each target names the Rust triple of the library a program on it links: the declared platform the
# arm's header is rendered for is found from it as the package script finds its own
# (`platform_of`), so the header the gate reads is the header the package holds.
TARGETS = {
    "x86_64-linux-gnu": {"flags": ["-target", "x86_64-linux-gnu"], "platform": "ZENOH_LINUX",
                         "triple": "x86_64-unknown-linux-gnu"},
    "aarch64-linux-gnu": {"flags": ["-target", "aarch64-linux-gnu"], "platform": "ZENOH_LINUX",
                          "triple": "aarch64-unknown-linux-gnu"},
    "x86_64-windows": {"flags": ["-target", "x86_64-windows-gnu", "-Xclang", "-triple",
                                 "-Xclang", "x86_64-w64-windows-gnu-elf"],
                       "platform": "ZENOH_WINDOWS", "triple": "x86_64-pc-windows-msvc",
                       # MSVC, the compiler the Windows package is for, reads __asm__ as an
                       # identifier, and zenoh-pico's platform/windows.h defines a function of that
                       # name; clang reads it as a keyword, as the MinGW headers use it. So the
                       # system headers the package ones include are read first, as they are, and
                       # the package ones after, with the name renamed: as MSVC reads them.
                       "head": "".join(f"#include <{h}>\n" for h in (
                           "winsock2.h", "windows.h", "ws2tcpip.h", "assert.h", "limits.h",
                           "stdbool.h", "stddef.h", "stdint.h", "stdio.h", "stdlib.h", "string.h",
                           "sys/timeb.h", "time.h")) + "#define __asm__ __wz_abi_msvc_identifier_asm\n"},
}
# The 32-bit Windows package (`pico_windows_package.ARCHES` x86) is built too, so its layout is
# held with the 64-bit one: ILP32, the i686 MSVC layout, read the same way.
TARGETS["x86-windows"] = dict(TARGETS["x86_64-windows"],
                              flags=["-target", "x86-windows-gnu", "-Xclang", "-triple",
                                     "-Xclang", "i686-w64-windows-gnu-elf"],
                              triple="i686-pc-windows-msvc")

# The enums that may gain a value without breaking a program: every enum the package headers
# declare. Each is a domain of the zenoh protocol or of zenoh-pico's API, which upstream has
# extended across releases (congestion control gained BLOCK_FIRST), and the drop-in follows
# upstream. A program therefore treats a value it does not know as unknown, as every extensible C
# API asks of its callers. Adding a value keeps the enum's size (int on every target); the gate
# refuses one that changes it. The set only grows: --check refuses a baseline that closes one.
OPEN_ENUMS = frozenset({
    "_z_link_cap_flow_t", "_z_link_cap_transport_t", "_z_reply_tag_t", "_z_res_t", "_z_write_filter_state_t",
    "_ze_advanced_publisher_sequencing_t", "z_congestion_control_t", "z_consolidation_mode_t",
    "z_keyexpr_intersection_level_t", "z_locality_t", "z_priority_t", "z_query_target_t",
    "z_reliability_t", "z_reply_keyexpr_t", "z_sample_kind_t", "z_what_t", "z_whatami_t",
    "ze_advanced_publisher_heartbeat_mode_t", "zp_keyexpr_canon_status_t",
})
DEBUG_FLAGS = ["-g", "-Xclang", "-dwarf-version=4", "-fno-eliminate-unused-debug-types"]

#: The arm's own header, beside the trees' headers, and the prefix it states each limit's value by.
ARM_HEADER = "zenoh-pico/config.h"
BUILD_LIMIT_PREFIX = "ZEXT_LIMIT_"
STRUCT_SIZE = "struct_size"
KINDS = ("functions", "variables", "types", "macros")
# The keys of a baseline, in the order --write writes them; a baseline holding another is a finding.
DOC_KEYS = ("format", "version", "major", "revision", "open_enums", "changes", "stamp", "read_from", "names", *KINDS)
# The digest of the program a baseline's functions and types were read of (Unit), by which --write takes them again.
READ_FROM = "read_from"
# Which names a baseline holds (section Which names a baseline holds): every one the headers declare
# (DECLARED), or, where it states none, those of PREFIXED alone, under whose key a probe's facts carry
# that reading beside the kinds.
NAMES = "names"
DECLARED = "declared"
PREFIXED_ALONE = "prefixed_alone"
NAMES_CHANGE = "names: every one the headers declare"
# The reasons --write itself gives a change, of a notation it once wrote and of the names it reads.
OWN_REASONS = ("format 2: notation", NAMES_CHANGE)
ERRATUM = "declared, never exported by this arm"
REMOVED_RE = re.compile(r"function (\S+) removed")
TYPE_REMOVED_RE = re.compile(r"type ([^:]+) removed")
#: The version of the core-to-extension interface, which zext_spi.h states above its two macros:
#: "The major moves when a function or a field changes meaning or goes, the minor when one is added".
#: So a raised minor is an addition, and a lowered one, as any change of the major, is a break.
INTERFACE_MINOR = "ZEXT_INTERFACE_MINOR"
#: The revision zext/version.h states, which "moves with every addition to the zext surface and
#: every change of it, and never moves back": raised, it is an addition as the interface minor is.
ABI_REVISION_MACRO = "ZEXT_ABI_REVISION"
#: The macros a header raises with an addition and never lowers.
RAISED_ONLY = {INTERFACE_MINOR, ABI_REVISION_MACRO}
#: The ABI major zext/version.h states, which names the library's file: a baseline written before
#: baselines recorded their major belongs to the one its macros state (`major_of`).
ABI_MAJOR_MACRO = "ZEXT_ABI_MAJOR"
INT_MACRO_RE = re.compile(r"= (\d+)")
ERRATUM_MARK = "wz_abi_erratum_"
CAPABILITY_MACRO_RE = re.compile(r"(?:ZEXT|Z)_FEATURE_\w+")
# The header rules (section Header rules): the key of a probe's findings, the capability guard a
# type or a constant may not stand under, the macros such a guard may define since they state the
# capability itself, and the names of error codes, zenoh-pico's (Z_EINVAL, Z_ERR_*, _Z_ERR_*) and
# zext's (ZEXT_ERR_*).
RULES = "rules"
FEATURE_GUARD_RE = re.compile(r"\bZEXT_FEATURE_\w+")
CAPABILITY_STATEMENTS = ("ZEXT_FEATURE_", "ZEXT_HAS_")
ERROR_NAME_RE = re.compile(
    r"\b(?:_?Z_ERR(?:_[A-Z0-9]+)+|ZEXT_ERR(?:_[A-Z0-9]+)+|Z_E[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)*)\b")
DEFINE_RE = re.compile(r"\s*#\s*define\s+([A-Za-z_]\w*)(\()?")


class Refusal(Exception):
    pass


class Unjudged(Exception):
    """A judgement that needs the pinned compiler, which this machine lacks: deferred, not passed."""


# ---------------------------------------------------------------------------------------------
# Arms

def arms() -> dict[str, dict]:
    """Each pico-ABI arm the package script can build: its config.h rendered for the platform of
    each target (`headers`, by target), and the capabilities it turns on. A header is the one a
    program on that platform compiles against: a switch zenoh-pico's port there has not is 0 in it
    (`wz_config.pico_config_header`), so one arm's headers can differ by target, as the Windows
    one states 0 the serial and raw Ethernet links zenoh-pico's Windows port has not."""
    import pico_windows_package as pk
    import wz_config

    decl = wz_config.load_decl()
    out = {}
    for name, build in arm_builds(decl):
        try:
            out[name] = arm_of(decl, build)
        except pk.Refusal as err:
            raise Refusal(f"arm {name} does not resolve: {err}") from err
    return out


def arm_of(decl: dict, build: dict) -> dict:
    """The arm of 'build' (`pico_windows_package.resolve_build`), as `arms` holds each."""
    import pico_windows_package as pk

    return {"headers": {target: pk.arm_header(decl, build["features"], build["env"], platform_of(decl, target))
                        for target in TARGETS},
            "on": set(build["features"]) & set(decl["caps"])}


def arm_builds(decl: dict) -> Iterator[tuple[str, dict]]:
    """Each pico-ABI arm by its name, with the build the package script resolves it to: the presets
    it builds and each registered profile of the pico ABI."""
    import pico_windows_package as pk
    import wz_config

    names = [("--preset", o) for o in pk.PRESETS]
    for path in sorted(wz_config.PROFILES.glob("*.conf")):
        base = wz_config.preset_header(path.read_text(encoding="utf-8")).get("base")
        if wz_config.BASE_ABI.get(base) == "pico":
            names.append(("--profile", path.stem))
    for option, name in names:
        try:
            yield name, pk.resolve_build(decl, option, name, ext=False)
        except pk.Refusal as err:
            raise Refusal(f"arm {name} does not resolve: {err}") from err


def platform_of(decl: dict, target: str) -> str:
    """The declared platform of 'target': the one whose triple is the target's, found by
    `wz_config.platform_of_triple`, as `pico_windows_package.package_header` finds the platform a
    package's header is rendered for. A triple no platform declares is refused."""
    import wz_config

    try:
        return wz_config.platform_of_triple(decl, TARGETS[target]["triple"])
    except ValueError as err:
        raise Refusal(f"target {target}: {err}") from err


def held_on(on: set[str], target: str, decl: dict | None = None) -> tuple[bool | None, str]:
    """Whether an arm with the capabilities 'on' is held on 'target': the platform the catalogue
    (deploy/wz-config.toml) declares for the target provides every facility the arm may ask for.
    None, with the reason, when the catalogue cannot say: such a pair is not judged, which is not
    a pass. 'decl' is the declaration where the caller has read it."""
    import wz_config

    decl = wz_config.load_decl() if decl is None else decl
    try:
        platform = platform_of(decl, target)
    except Refusal as err:
        return None, str(err)
    try:
        gaps = wz_config.platform_gaps(decl, platform, on)
    except KeyError:
        return None, f"the platform catalogue declares no platform {platform}"
    if gaps is None:
        return None, f"platform {platform} states no os_provides"
    if gaps:
        return False, f"{platform} does not provide {', '.join(sorted(gaps))}"
    return True, ""


# ---------------------------------------------------------------------------------------------
# The population (section The population)

# The directory of a probe's work tree that the population's generated headers are written in,
# searched ahead of its roots.
OVERLAY = "overlay"


def unreserved(name: str) -> bool:
    """Whether a program may name 'name': C reserves one that starts with an underscore, at file scope,
    and zenoh-pico writes what is its own under such names."""
    return bool(name) and not name.startswith("_")


@dataclasses.dataclass(frozen=True)
class Names:
    """Which of the names the package headers declare a reading keeps: those with one of 'prefixes'
    (macros: of 'macro_prefixes'), or, where they are None, every unreserved one. Whether a header is
    the package's is told by where it lies, never by a name."""
    prefixes: tuple[str, ...] | None = None
    macro_prefixes: tuple[str, ...] | None = None

    @property
    def every(self) -> bool:
        return self.prefixes is None

    def holds(self, name: str) -> bool:
        return unreserved(name) if self.prefixes is None else name.startswith(self.prefixes)

    def holds_macro(self, name: str) -> bool:
        return unreserved(name) if self.macro_prefixes is None else name.startswith(self.macro_prefixes)


EVERY_NAME = Names()
# What a baseline that states no NAMES holds: written before the package headers alone told a name.
PREFIXED = Names(("z_", "zp_", "zext_"), ("Z_", "ZP_", "ZEXT_"))


@dataclasses.dataclass(frozen=True)
class Population:
    """What one probe reads, as a value: the headers a program includes (`entries`, found under
    `roots`, the trees whose declarations are the population's), the names it keeps of them (`prefixes`
    and `macro_prefixes`, as Names holds them), and how the compiler reads them
    (`target`, a key of TARGETS; `std`, `flags`, `defines`; `prelude`, text before the entries).
    `search` is searched after the roots and holds no declaration of the population; `overlay`
    holds generated headers, (path, text), written ahead of the roots and counted with them; the
    header rules hold the headers under `rule_roots`. The core's population is one value of it
    (`core_population`); --extract reads any other (`population_of`)."""
    name: str
    target: str
    roots: tuple[pathlib.Path, ...]
    entries: tuple[str, ...]
    prefixes: tuple[str, ...] | None = None
    macro_prefixes: tuple[str, ...] | None = None
    search: tuple[pathlib.Path, ...] = ()
    defines: tuple[str, ...] = ()
    flags: tuple[str, ...] = ()
    std: str = "gnu11"
    prelude: str = ""
    overlay: tuple[tuple[str, str], ...] = ()
    rule_roots: tuple[pathlib.Path, ...] = ()

    @property
    def names(self) -> Names:
        return Names(self.prefixes, self.macro_prefixes)


CORE_POPULATION = "wz-capi-pico"


def core_population(arm_header: str, target: str) -> Population:
    """The core's population for one arm and target: zenoh-pico.h through the arm's config.h, then
    each root of EXT_ROOTS, on the target's platform, keeping every name they declare; the header rules
    hold the extension headers."""
    spec = TARGETS[target]
    return Population(name=CORE_POPULATION, target=target, roots=(PICO_INCLUDE, EXT_INCLUDE),
                      entries=("zenoh-pico.h", *EXT_ROOTS), defines=(spec["platform"],),
                      prelude=spec.get("head", ""),
                      overlay=(("zenoh-pico/config.h", arm_header),), rule_roots=(EXT_INCLUDE,))


# The keys of a population file: those --extract requires, then those it may hold.
POPULATION_REQUIRED = ("target", "roots", "entries", "prefixes", "macro_prefixes")
POPULATION_OPTIONAL = ("name", "search", "defines", "flags", "std", "prelude")
PREFIX_RE = re.compile(r"[A-Za-z_]\w*")


def population_of(spec: object, base: pathlib.Path, name: str) -> Population:
    """The population a population file states ('spec', its JSON), its paths relative to 'base';
    'name' when it states none. A key it does not know, a required key it lacks, a value of the
    wrong shape, a target TARGETS does not hold and a root that is no directory are refused: a
    population read past a mistake would be a reading of other headers."""
    if not isinstance(spec, dict):
        raise Refusal("a population is a JSON object")
    unknown = sorted(set(spec) - set(POPULATION_REQUIRED) - set(POPULATION_OPTIONAL))
    if unknown:
        raise Refusal(f"a population holds {', '.join(unknown)}, which --extract does not read")
    missing = [key for key in POPULATION_REQUIRED if key not in spec]
    if missing:
        raise Refusal(f"a population states no {', '.join(missing)}")

    def strings(key: str, *, needed: bool) -> tuple[str, ...]:
        value = spec.get(key, [])
        if not isinstance(value, list) or not all(isinstance(v, str) and v for v in value):
            raise Refusal(f"a population's {key} is a list of non-empty strings")
        if needed and not value:
            raise Refusal(f"a population's {key} is empty")
        return tuple(value)

    def text(key: str, default: str) -> str:
        value = spec.get(key, default)
        if not isinstance(value, str):
            raise Refusal(f"a population's {key} is a string")
        return value

    def dirs(key: str, *, needed: bool) -> tuple[pathlib.Path, ...]:
        out = tuple((base / d).resolve() for d in strings(key, needed=needed))
        absent = [str(d) for d in out if not d.is_dir()]
        if absent:
            raise Refusal(f"a population's {key} names {absent[0]}, which is no directory")
        return out

    target = text("target", "")
    if target not in TARGETS:
        raise Refusal(f"a population's target {target!r} is none of {', '.join(TARGETS)}")
    prefixes, macro_prefixes = strings("prefixes", needed=True), strings("macro_prefixes", needed=False)
    odd = [p for p in (*prefixes, *macro_prefixes) if not PREFIX_RE.fullmatch(p)]
    if odd:
        raise Refusal(f"a population's prefix {odd[0]!r} is no start of a C identifier")
    return Population(name=text("name", name) or name, target=target,
                      roots=dirs("roots", needed=True), entries=strings("entries", needed=True),
                      prefixes=prefixes, macro_prefixes=macro_prefixes,
                      search=dirs("search", needed=False), defines=strings("defines", needed=False),
                      flags=strings("flags", needed=False), std=text("std", "gnu11"),
                      prelude=text("prelude", ""))


def population_file(path: pathlib.Path) -> Population:
    """The population the JSON file at 'path' states (population_of), named by its stem when it
    states no name."""
    try:
        spec = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as err:
        raise Refusal(f"{path}: no population read: {err}") from err
    return population_of(spec, path.resolve().parent, path.stem)


# ---------------------------------------------------------------------------------------------
# The probe

def run(cmd: list[str], cwd: pathlib.Path) -> str:
    done = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if done.returncode != 0:
        errors = [l for l in done.stderr.splitlines() if "error:" in l] or [done.stderr.strip()]
        raise Refusal(f"{' '.join(cmd[:2])} failed: {' | '.join(errors[:5])[:800]}")
    return done.stdout


def in_shipped(path: str, dirs: list[str]) -> bool:
    p = os.path.realpath(path)
    return any(p == d or p.startswith(d + os.sep) for d in dirs)


def shipped_file(name: str, work: pathlib.Path, dirs: list[str]) -> str | None:
    """The real path of the file a compiler location names ('name', relative to 'work' or
    absolute) when it is a file of the package trees; None otherwise. The compiler also names
    places that are no file (<built-in>, <command line>, <scratch space>): joined to a directory
    they look like paths inside it, so only a file that exists is one a header declares in."""
    if not name:
        return None
    path = os.path.realpath(os.path.join(work, name))
    return path if os.path.isfile(path) and in_shipped(path, dirs) else None


def cc1_ast_dump(target_flags: list[str], flags: list[str], work: pathlib.Path,
                 name_filter: str | None = None, source: str = "probe_head.c") -> list[str]:
    """The compiler's own frontend command for 'source' (zig cc -###), its action changed from
    an object to a JSON dump of the whole translation unit, or of the declarations whose names hold
    'name_filter': the same include paths, macros and target the probe is compiled with."""
    done = subprocess.run([ZIG, "cc", "-###", *target_flags, *flags, "-c", source, "-o",
                           "unused.o"], cwd=work, capture_output=True, text=True)
    lines = [l for l in done.stderr.splitlines() if '"-cc1"' in l]
    if done.returncode != 0 or len(lines) != 1:
        raise Refusal(f"zig cc -### did not name one frontend command: {done.stderr.strip()[:400]}")
    out, skip = [], False
    for arg in shlex.split(lines[0]):
        if skip:
            skip = False
        elif arg in ("-o", "-dependency-file", "-MT"):
            skip = True
        elif arg not in ("-sys-header-deps", "-MD"):
            out.append("-ast-dump=json" if arg == "-emit-obj" else arg)
    return out if name_filter is None else [*out, "-ast-dump-filter", name_filter]


# The kinds of declaration the dump is read for, a function a program compiles its own copy of apart.
AST_KINDS = {"FunctionDecl": "function", "TypedefDecl": "typedef", "RecordDecl": "struct",
             "EnumDecl": "enum", "VarDecl": "variable"}
STATIC_FUNCTION = "static function"
FUNCTIONS = ("function", STATIC_FUNCTION)


def ast_objects(dump: IO[bytes], prefix: str) -> Iterator[dict]:
    """Each object of a filtered JSON AST dump that holds a name with 'prefix'. The dump writes one
    object per declaration the filter matched, each closing with a line '}' of its own."""
    named = b'"name": "' + prefix.encode()
    ends = b"\n}\n"
    for text in dump.read().split(ends)[:-1]:
        if named in text:
            yield json.loads(text + ends)


#: A file or a line of a place in a dump, and what stands before the file an including directive is in,
#: which is no part of the place.
WRITTEN_FILE_RE = re.compile(rb'"file": ("(?:[^"\\]|\\.)*")')
WRITTEN_LINE_RE = re.compile(rb'"line": (\d+)')
INCLUDED_FROM_RE = re.compile(rb'"includedFrom": \{\s*$')


def last_place(text: bytes, file: str, line: int) -> tuple[str, int]:
    """The file and the line in force after 'text' of a dump, 'file' and 'line' those before it: the dump
    writes either only where it differs from the one it wrote last."""
    at = text.rfind(b'"line": ')
    if at >= 0:
        line = int(WRITTEN_LINE_RE.match(text, at).group(1))
    at = len(text)
    while (at := text.rfind(b'"file": ', 0, at)) >= 0:
        if not INCLUDED_FROM_RE.search(text, max(0, at - 1000), at):
            return json.loads(WRITTEN_FILE_RE.match(text, at).group(1)), line
    return file, line


def unit_declarations(dump: IO[bytes]) -> Iterator[tuple[bytes, str, int]]:
    """The text of each declaration at the top of an unfiltered JSON AST dump, with the file and the line
    in force where it begins (last_place). They are the lines at four spaces of the one object the dump is:
    it is cut there a block at a time and never held whole, a Windows header's being 400 MB of them."""
    begins, ends = b"\n    {\n", b"\n    }"
    rest, file, line = b"", "", 0
    while block := dump.read(1 << 22):
        *parts, rest = (rest + block).split(ends)
        for part in parts:
            at = part.find(begins)
            if at >= 0:
                text = part[at:] + ends
                yield text, file, line
                file, line = last_place(text, file, line)


def declared_at(obj: dict, file: str = "", line: int = 0) -> tuple[str, int]:
    """The file and line a dumped declaration is written at: where its name is expanded. Its first
    token can come from a macro another file defines (stdbool.h's bool, a package macro that writes
    declarations), and a name a macro pastes is spelled in the compiler's scratch space, so neither
    the start of its range nor the spelling of its name says which header declares it; the
    expansion of its name does. The dump writes a file and a line only where they differ from the
    location it wrote before ('file' and 'line'), a macro location's spelling first."""
    loc = obj.get("loc", {})
    for part in ((loc.get("spellingLoc", {}), loc["expansionLoc"]) if "expansionLoc" in loc
                 else (loc,)):
        file, line = part.get("file", file), part.get("line", line)
    return file, line


def kinds_of(obj: dict) -> list[tuple[str, str]]:
    """(kind, name) of each name the dumped declaration 'obj' declares, the kind as C names it (function,
    typedef, struct, union, enum, variable), a function a program compiles its own copy of as
    STATIC_FUNCTION and each constant of an enum as an enumerator. A struct it only announces is declared by
    whoever writes its members."""
    kind, name = AST_KINDS.get(obj.get("kind")), obj.get("name", "")
    if kind == "function" and obj.get("storageClass") == "static":
        kind = STATIC_FUNCTION
    elif kind == "struct":
        kind = obj.get("tagUsed", "struct") if obj.get("completeDefinition") else None
    found = [(kind, name)] if kind else []
    if kind == "enum":
        found += [("enumerator", inner["name"]) for inner in obj.get("inner", [])
                  if inner.get("kind") == "EnumConstantDecl"]
    return found


def declarations(target_flags: list[str], flags: list[str], work: pathlib.Path, dirs: list[str],
                 names: Names) -> list[tuple[str, str, str, int]]:
    """(kind, name, file, line) of each declaration the package headers make of a name 'names' holds: the
    compiler's own reading, its AST of the whole translation unit, so a typedef of a function type or a macro
    of a call is never taken for a function, and what tells a package's declaration from a system header's
    is the file it is written in."""
    found = []
    places: dict[str, str | None] = {}
    err_path = work / "ast_dump.err"
    cmd = cc1_ast_dump(target_flags, flags, work)
    with open(err_path, "w", encoding="utf-8") as err, \
            subprocess.Popen(cmd, cwd=work, stdout=subprocess.PIPE, stderr=err) as proc:
        for text, file, line in unit_declarations(proc.stdout):
            # A declaration's place stands before its range; the rest is read of the package's own alone.
            place = text.partition(b',\n      "range": {')[0]
            file, line = declared_at(json.loads(place + b"}" if place != text else text), file, line)
            if file not in places:
                places[file] = shipped_file(file, work, dirs)
            if places[file]:
                found += [(kind, name, places[file], line) for kind, name in kinds_of(json.loads(text))
                          if names.holds(name)]
    if proc.returncode != 0:
        stderr = err_path.read_text(encoding="utf-8")
        errors = [l for l in stderr.splitlines() if "error:" in l] or [stderr.strip()]
        raise Refusal(f"the AST dump of {cmd[0]} failed: {' | '.join(errors[:5])[:800]}")
    return list(dict.fromkeys(found))


@dataclasses.dataclass(frozen=True)
class Unit:
    """What the preprocessor ('cc -E -dD') makes of the headers: the object-like macros the package ones
    leave defined, by name, those of them that guard a package header against a second inclusion, the package
    headers it includes, and the digest of the program that is left."""
    macros: dict[str, str]
    guards: frozenset[str]
    included: frozenset[str]
    digest: str


#: What of this file decides the digest beside the program: a reading by other code is another reading.
READER = hashlib.sha256(pathlib.Path(__file__).read_bytes()).hexdigest()


#: A header's guard against a second inclusion, over the comments that may stand before each of its lines.
COMMENTS = r"(?:\s|/\*.*?\*/|//[^\n]*\n)*"
INCLUDE_GUARD_RE = re.compile(rf"{COMMENTS}#\s*ifndef\s+(\w+)\s*\n{COMMENTS}#\s*define\s+\1[ \t\r]*\n", re.S)


@functools.lru_cache(maxsize=None)
def include_guard(header: str) -> str | None:
    """The macro the file 'header' guards itself by, which says nothing to a program."""
    guard = INCLUDE_GUARD_RE.match(pathlib.Path(header).read_text(encoding="utf-8", errors="replace"))
    return guard.group(1) if guard else None


def unit_of(target_flags: list[str], flags: list[str], work: pathlib.Path, dirs: list[str],
            names: Names) -> Unit:
    """probe_head.c as a compiler's parser meets it. A macro is a package header's by the file its line
    marker names. The digest is of the program without its macro definitions, which are in effect
    already: every use is expanded and every #if taken, so two programs of one digest declare the same
    functions and types, whatever the macros they were made of say. With each line goes whether a
    package header holds it, since only a declaration of one is in the population, and no line number,
    which a comment moves. A file the program names (an assert's __FILE__) is named from the include
    directory it was found under, so the digest is the same in every checkout of the headers."""
    macros: dict[str, str] = {}
    included: set[str] = set()
    program = hashlib.sha256("\0".join([READER, ZIG_VERSION, *target_flags, *(
        flag for flag in flags if not flag.startswith(("-I", "-D")))]).encode())
    places: dict[str, str | None] = {}
    path, arm_header, was = None, False, False
    named_from = [f"-fmacro-prefix-map={flag[2:]}=." for flag in flags if flag.startswith("-I")]
    text = run([ZIG, "cc", *target_flags, "-E", "-dD", *flags, *named_from, "probe_head.c"], work)
    for line in text.splitlines():
        if line.startswith("# ") and '"' in line:
            named = line.split('"')[1]
            if named not in places:
                places[named] = shipped_file(named, work, dirs)
            path = places[named]
            if path:
                included.add(path)
                arm_header = path.replace(os.sep, "/").endswith("/" + ARM_HEADER)
        elif line.startswith(("#define ", "#undef ")):
            m = re.match(r"#define\s+([A-Za-z_]\w*)(\(?)\s*(.*)", line) if path else None
            if arm_header and m and m.group(1).startswith(BUILD_LIMIT_PREFIX):
                continue
            if m and not m.group(2) and names.holds_macro(m.group(1)):
                macros[m.group(1)] = " ".join(m.group(3).split())
        elif line and not line.isspace():
            if (path is not None) is not was:
                was = path is not None
                program.update(b"\0package\n" if was else b"\0outside\n")
            program.update(line.encode() + b"\n")
    guards = frozenset(guard for guard in map(include_guard, included) if guard)
    return Unit(macros, guards, frozenset(included), program.hexdigest())


def macro_facts(target_flags: list[str], flags: list[str], work: pathlib.Path, macros: dict[str, str]) -> dict[str, str]:
    """The fact of each macro: its value as the compiler evaluates it as an integer constant, else its text.
    Each is an enumerator of one translation unit, read from the compiler's AST: the frontend goes on past one
    it refuses, so one reading says the values and the refusals, where an object needs a second without them.
    '0 +' makes the value an integer's, which a constant of an enum's or of a boolean's type is not printed as; after
    the name it would make a type's name a cast of it."""
    ordered = sorted(name for name, text in macros.items() if text)
    facts = {name: f"text {text}" for name, text in macros.items()}
    if not ordered:
        return facts
    (work / "probe_macros.c").write_text('#include "probe_head.c"\n' + "".join(
        f"enum {{ wz_abi_m_{name} = 0 + ({name}) }};\n" for name in ordered), encoding="utf-8")
    done = subprocess.run(cc1_ast_dump(target_flags, [*flags, "-w", "-ferror-limit=0"], work, "wz_abi_m_", "probe_macros.c"),
                          cwd=work, capture_output=True)
    refused = {int(line) for line in re.findall(rb"probe_macros\.c:(\d+):", done.stderr)}
    values = {}
    for read in ast_objects(io.BytesIO(done.stdout), "wz_abi_m_"):
        value = read
        while "value" not in value and value.get("inner"):
            value = value["inner"][0]
        values[read["name"]] = value.get("value", "")
    for line, name in enumerate(ordered, 2):
        if line in refused:
            continue
        value = values.get(f"wz_abi_m_{name}", "")
        if not re.fullmatch(r"-?\d+", value):
            raise Refusal(f"the compiler gives {name} the value {value!r}: {done.stderr.decode('utf-8', 'replace').strip()[:400]}")
        facts[name] = f"= {value}"
    if done.returncode != 0 and not refused:
        raise Refusal(f"the macros' probe does not compile: {done.stderr.decode('utf-8', 'replace').strip()[:400]}")
    return facts


#: The probe's variable of a function and of a variable of the headers, before its name.
PROBE_OF = {"function": "wz_abi_f_", "variable": "wz_abi_v_"}


def probe_source(asked: Iterable[tuple[str, str]]) -> str:
    """The probe: a variable of the pointer type of each function and variable asked for ((kind of
    PROBE_OF, name)), so its type is in DWARF whether or not the compiler describes an unused
    declaration (clang does not)."""
    return "\n".join(['#include "probe_head.c"',
                      *(f"__typeof__(&{name}) {PROBE_OF[kind]}{name} = &{name};" for kind, name in sorted(asked))]) + "\n"


def compile_probe(target_flags, flags, work, asked):
    """Compile the probe. A name the compiler takes no address of (a function a header marks
    unavailable) is dropped where it refuses it, and the probe is compiled again."""
    asked = set(asked)
    for _ in range(12):
        ordered = sorted(asked)
        (work / "probe.c").write_text(probe_source(ordered), encoding="utf-8")
        done = subprocess.run([ZIG, "cc", *target_flags, *DEBUG_FLAGS, "-c", "-O0", "-w",
                               "-ferror-limit=0", *flags, "probe.c", "-o", "probe.o"], cwd=work,
                              capture_output=True, text=True)
        if done.returncode == 0:
            return work / "probe.o", asked
        refused = {ordered[n - 2] for n in {int(x) for x in re.findall(r"probe\.c:(\d+):", done.stderr)}
                   if 2 <= n <= len(ordered) + 1}
        if not refused:
            raise Refusal(f"the probe does not compile: {done.stderr.strip()[:400]}")
        asked -= refused
    raise Refusal("the probe did not compile after dropping what the compiler refused")


# ---------------------------------------------------------------------------------------------
# DWARF, as binutils prints it

DIE_RE = re.compile(r"^\s*<(\d+)><([0-9a-f]+)>: Abbrev Number: \d+ \((DW_TAG_\w+)\)")
ATTR_RE = re.compile(r"^\s*<[0-9a-f]+>\s+(DW_AT_\w+)\s*:\s*(.*)$")
TAG_KW = {"DW_TAG_structure_type": "struct", "DW_TAG_union_type": "union",
          "DW_TAG_enumeration_type": "enum"}
QUALIFIERS = {"DW_TAG_const_type": "const ", "DW_TAG_volatile_type": "volatile ",
              "DW_TAG_atomic_type": "_Atomic "}
AGGREGATE_TAGS = ("DW_TAG_structure_type", "DW_TAG_union_type")


FORM_RE = re.compile(r"^\(\w+\)\s*")
# A DW_FORM_udata constant readelf printed with a sign: binutils 2.38, the hosted runner's, prints
# every udata as signed (binutils/dwarf.c @ `printf ("%c%s", delimiter, dwarf_vmatoa ("d", uvalue));`)
# where 2.42 prints it unsigned (same file @ `printf ("%c%" PRIu64, delimiter, uvalue);`).
SIGNED_UDATA_RE = re.compile(r"^\(udata\)\s*(-\d+)$")


def attr_value(raw: str) -> str:
    """An attribute's value as readelf prints it, without its form ('(ref4) <0x33>, int' is
    '<0x33>, int') and without the place of a string ('(offset: 0x12): name' is 'name'). A udata
    constant is unsigned whichever readelf printed it: one printed with a sign is the 64-bit value
    it was read as ('(udata) -1' is '18446744073709551615'), so an enumerator of UINT64_MAX reads
    the same on every binutils."""
    signed = SIGNED_UDATA_RE.match(raw.strip())
    if signed:
        return str(int(signed.group(1)) + (1 << 64))
    raw = FORM_RE.sub("", raw.strip())
    if raw.startswith("(") and "): " in raw:
        return raw.split("): ", 1)[1].strip()
    return raw.strip()


POINTER_SIZE_RE = re.compile(r"^\s*Pointer Size:\s*(\d+)")
POINTER_TAGS = ("DW_TAG_pointer_type", "DW_TAG_reference_type", "DW_TAG_ptr_to_member_type")


def read_dies(obj: pathlib.Path) -> dict[int, dict]:
    # readelf reads the DWARF of an ELF object of any architecture. clang writes a pointer type
    # without a size; its unit's header states one, kept with each pointer as 'pointer_size'.
    text = run(["readelf", "--debug-dump=info", "--wide", str(obj)], obj.parent)
    dies, stack, current, pointer = {}, [], None, None
    for line in text.splitlines():
        p = POINTER_SIZE_RE.match(line)
        if p:
            pointer = int(p.group(1))
            continue
        m = DIE_RE.match(line)
        if m:
            depth, off, tag = int(m.group(1)), int(m.group(2), 16), m.group(3)
            current = {"tag": tag, "attrs": {}, "children": [], "off": off}
            if tag in POINTER_TAGS:
                current["pointer_size"] = pointer
            dies[off] = current
            del stack[depth:]
            if stack:
                stack[-1]["children"].append(current)
            stack.append(current)
            continue
        a = ATTR_RE.match(line)
        if a and current is not None:
            current["attrs"][a.group(1)] = attr_value(a.group(2))
    return dies


def ref(value: str | None) -> int | None:
    m = re.match(r"<0x([0-9a-f]+)>", value or "")
    return int(m.group(1), 16) if m else None


def number(value: str) -> int:
    """An attribute's constant as readelf prints it, decimal or 0x hexadecimal."""
    try:
        return int(value.strip(), 0)
    except ValueError:
        raise Refusal(f"a DWARF constant this gate does not read: {value!r}") from None


def dims(die: dict) -> list[int | None]:
    """An array's length in each dimension, None where it states none (a flexible array member).
    clang writes a length as DW_AT_count; DWARF lets a compiler write DW_AT_upper_bound instead."""
    out: list[int | None] = []
    for c in die["children"]:
        if c["tag"] != "DW_TAG_subrange_type":
            continue
        a = c["attrs"]
        if "DW_AT_count" in a:
            out.append(number(a["DW_AT_count"]))
        elif "DW_AT_upper_bound" in a:
            out.append(number(a["DW_AT_upper_bound"]) + 1)
        else:
            out.append(None)
    return out


class Model:
    """The layouts a probe's public names reach by value, named as C spells them."""

    def __init__(self, dies: dict[int, dict]):
        self.dies = dies
        self.types: dict[str, str] = {}
        # The struct, union or enum each key of 'types' that is one was read from.
        self.offsets: dict[str, int] = {}
        # An anonymous struct, union or enum is named by the typedef that names it, so two
        # anonymous types of one size never share a key. Every name a typedef gives a type is
        # kept too: a compiler for a Windows target writes an anonymous struct's typedef name as
        # the struct's own, which keys it as a typedef-named type all the same.
        self.typedef_of: dict[int, str] = {}
        self.typedef_names: dict[int, set[str]] = {}
        for d in dies.values():
            target = ref(d["attrs"].get("DW_AT_type"))
            if d["tag"] == "DW_TAG_typedef" and target is not None:
                self.typedef_of.setdefault(target, d["attrs"].get("DW_AT_name", ""))
                self.typedef_names.setdefault(target, set()).add(d["attrs"].get("DW_AT_name", ""))

    def of(self, die: dict) -> int | None:
        return ref(die["attrs"].get("DW_AT_type"))

    def label(self, off: int) -> str | None:
        """The key a struct, union or enum is recorded under; None for one no name reaches,
        which is spelled in full where it is used."""
        d = self.dies[off]
        kw, name = TAG_KW[d["tag"]], d["attrs"].get("DW_AT_name")
        if name and name in self.typedef_names.get(off, ()):
            return f"{kw} <{name}>"
        if name:
            return f"{kw} {name}"
        if off in self.typedef_of:
            return f"{kw} <{self.typedef_of[off]}>"
        return None

    def spell(self, off: int | None, by_value: bool = True) -> str:
        """The type at 'off' as C spells it; with 'by_value' its layout is held too."""
        if off is None:
            return "void"
        d = self.dies[off]
        tag, a = d["tag"], d["attrs"]
        if tag == "DW_TAG_base_type":
            if by_value:
                self.types.setdefault(a["DW_AT_name"],
                                      f"base {a['DW_AT_name']} size={a.get('DW_AT_byte_size')}")
            return a["DW_AT_name"]
        if tag == "DW_TAG_typedef":
            if by_value:
                self.define(off)
            return a["DW_AT_name"]
        if tag in TAG_KW:
            label = self.label(off)
            if label is None:
                return self.body(off)
            if by_value and "DW_AT_declaration" not in a:
                self.define(off)
            return label
        if tag in QUALIFIERS:
            # A qualifier of a pointer follows its star, as C writes it (char *const); one of
            # any other type precedes it (const char).
            quals, beneath = [QUALIFIERS[tag].strip()], self.of(d)
            while beneath is not None and self.dies[beneath]["tag"] in QUALIFIERS:
                quals.append(QUALIFIERS[self.dies[beneath]["tag"]].strip())
                beneath = self.of(self.dies[beneath])
            if beneath is not None and self.dies[beneath]["tag"] == "DW_TAG_pointer_type":
                return self.pointer(beneath, " ".join(quals))
            return QUALIFIERS[tag] + self.spell(self.of(d), by_value)
        if tag == "DW_TAG_restrict_type":
            return self.spell(self.of(d), by_value) + " restrict"
        if tag == "DW_TAG_pointer_type":
            return self.pointer(off)
        if tag == "DW_TAG_array_type":
            return self.spell(self.of(d), by_value) + "".join(
                "[]" if n is None else f"[{n}]" for n in dims(d))
        if tag == "DW_TAG_subroutine_type":
            return self.subroutine(off)
        return f"<{tag}>"

    def params(self, d: dict) -> str:
        out = [self.spell(self.of(c)) for c in d["children"] if c["tag"] == "DW_TAG_formal_parameter"]
        if any(c["tag"] == "DW_TAG_unspecified_parameters" for c in d["children"]):
            out.append("...")
        return ", ".join(out) or "void"

    def pointer(self, off: int, quals: str = "") -> str:
        """The pointer at 'off', its own qualifiers 'quals' after its star; its pointee's layout
        is not held with it."""
        target = self.of(self.dies[off])
        if target is not None and self.dies[target]["tag"] == "DW_TAG_subroutine_type":
            return self.subroutine(target, quals)
        return self.spell(target, by_value=False) + " *" + quals

    def subroutine(self, off: int, quals: str = "") -> str:
        d = self.dies[off]
        return f"{self.spell(self.of(d))} (*{quals})({self.params(d)})"

    def define(self, off: int) -> None:
        d = self.dies[off]
        tag, a = d["tag"], d["attrs"]
        key = a["DW_AT_name"] if tag == "DW_TAG_typedef" else self.label(off)
        if key in self.types:
            return
        self.types[key] = "pending"
        if tag == "DW_TAG_typedef":
            self.types[key] = f"typedef {key} = {self.spell(self.of(d))}"
            return
        self.offsets[key] = off
        self.types[key] = self.body(off)

    def size_of(self, off: int | None) -> int:
        """The size in bytes of the type at 'off'; 0 for an array that states no length."""
        if off is None:
            raise Refusal("a member of no type in the probe's DWARF")
        d = self.dies[off]
        if "DW_AT_byte_size" in d["attrs"]:
            return number(d["attrs"]["DW_AT_byte_size"])
        if d.get("pointer_size") is not None:
            return d["pointer_size"]
        if d["tag"] == "DW_TAG_array_type":
            count = 1
            for length in dims(d):
                if length is None:
                    return 0
                count *= length
            return count * self.size_of(self.of(d))
        if d["tag"] in ("DW_TAG_typedef", "DW_TAG_restrict_type", *QUALIFIERS):
            return self.size_of(self.of(d))
        raise Refusal(f"the probe's DWARF states no size of a {d['tag']}")

    def spans(self, off: int, base: int = 0) -> list[tuple[int, int, str]]:
        """(first bit, bit past the last, member) of each member of the struct or union at 'off',
        from bit 'base'. A member of a struct or union no name reaches is spelled in its holder's
        body, so its own members are read in its place: their padding is the holder's."""
        out = []
        for c in self.dies[off]["children"]:
            if c["tag"] != "DW_TAG_member":
                continue
            ca = c["attrs"]
            name = ca.get("DW_AT_name", "<anonymous>")
            if "DW_AT_bit_size" in ca:
                if "DW_AT_data_bit_offset" not in ca:
                    raise Refusal(f"bit-field {name} states no DW_AT_data_bit_offset")
                first = base + number(ca["DW_AT_data_bit_offset"])
                out.append((first, first + number(ca["DW_AT_bit_size"]), name))
                continue
            first = base + 8 * number(ca.get("DW_AT_data_member_location", "0"))
            inner = self.of(c)
            if (inner is not None and self.dies[inner]["tag"] in AGGREGATE_TAGS
                    and self.label(inner) is None):
                out += self.spans(inner, first)
            else:
                out.append((first, first + 8 * self.size_of(inner), name))
        return out

    def holes(self, off: int) -> list[tuple[int, int, str | None]]:
        """The bits of the struct or union at 'off' that no member occupies, its implicit
        padding: (first bit, bit past the last, the member after it or None at its end)."""
        end, at, found = 8 * self.size_of(off), 0, []
        for first, past, name in sorted(self.spans(off)):
            if first > at:
                found.append((at, first, name))
            at = max(at, past)
        if at < end:
            found.append((at, end, None))
        return found

    def body(self, off: int) -> str:
        """A struct's, union's or enum's layout: its key or keyword, its size, its members."""
        d = self.dies[off]
        a = d["attrs"]
        head = self.label(off) or TAG_KW[d["tag"]]
        size = a.get("DW_AT_byte_size", "?")
        if d["tag"] == "DW_TAG_enumeration_type":
            values = [f"{c['attrs']['DW_AT_name']}={c['attrs'].get('DW_AT_const_value')}"
                      for c in d["children"] if c["tag"] == "DW_TAG_enumerator"]
            return f"{head} size={size} {{{', '.join(values)}}}"
        members = []
        for c in d["children"]:
            if c["tag"] != "DW_TAG_member":
                continue
            ca = c["attrs"]
            where = ca.get("DW_AT_data_member_location", "0")
            if "DW_AT_data_bit_offset" in ca:
                where = f"bit{ca['DW_AT_data_bit_offset']}"
            bits = f":{ca['DW_AT_bit_size']}" if "DW_AT_bit_size" in ca else ""
            members.append(f"{ca.get('DW_AT_name', '<anonymous>')}@{where}{bits}:{self.spell(self.of(c))}")
        return f"{head} size={size} {{{'; '.join(members)}}}"


def facts_of(model: Model, decls: list[tuple[str, str, str, int]], unit: Unit, macros: dict[str, str],
             names: Names) -> dict:
    """The facts of the names 'names' holds: the declarations 'decls' as 'model' lays them out, and the
    'macros' (macro_facts) of 'unit' but its include guards. A reading of every name carries under
    PREFIXED_ALONE what one of PREFIXED kept of the same headers, include guards and all, and tells a
    function a program compiles its own copy of, which no library exports, by the word static."""
    if not names.every:
        return spelled_facts(model, decls, macros, names)
    facts = spelled_facts(model, decls, {name: fact for name, fact in macros.items() if name not in unit.guards}, names)
    own = {name for kind, name, _, _ in decls if kind == STATIC_FUNCTION}
    facts["functions"] = {name: f"static {fact}" if name in own else fact for name, fact in facts["functions"].items()}
    prefixed = spelled_facts(Model(model.dies), [d for d in decls if PREFIXED.holds(d[1])],
                             {name: fact for name, fact in macros.items() if PREFIXED.holds_macro(name)}, PREFIXED)
    del prefixed["variables"]
    return {**facts, PREFIXED_ALONE: prefixed}


def spelled_facts(model: Model, decls: list[tuple[str, str, str, int]], macros: dict[str, str], names: Names) -> dict:
    dies = model.dies
    named: dict[str, set[str]] = {}
    for kind, name, _, _ in decls:
        named.setdefault(kind, set()).add(name)
    # A type is held by the name a typedef gives it, and in a reading of every name by its own tag and by
    # any constant of it too: a program writes them all.
    tags = {tag: named.get(word, set()) if names.every else set() for tag, word in TAG_KW.items()}
    constants = named.get("enumerator", set()) if names.every else set()
    read: dict[str, dict[str, str]] = {"function": {}, "variable": {}}
    for d in dies.values():
        a, tag = d["attrs"], d["tag"]
        name = a.get("DW_AT_name", "")
        kind = next((k for k, prefix in PROBE_OF.items() if name.startswith(prefix)), None) if tag == "DW_TAG_variable" else None
        if kind is not None:
            pointer, name = model.of(d), name[len(PROBE_OF[kind]):]
            to = model.of(dies[pointer]) if pointer is not None else None
            if kind == "variable":
                read[kind][name] = f"{model.spell(to)} {name}"
            elif to is None or dies[to]["tag"] != "DW_TAG_subroutine_type":
                raise Refusal(f"the probe's {PROBE_OF[kind]}{name} is not a pointer to a function")
            elif name in named.get("function", set()) | named.get(STATIC_FUNCTION, set()):
                read[kind][name] = f"{model.spell(model.of(dies[to]))} {name}({model.params(dies[to])})"
        elif tag == "DW_TAG_typedef" and name in named.get("typedef", set()):
            model.define(d["off"])
        elif tag in TAG_KW and "DW_AT_declaration" not in a and (
                name in tags[tag] or tag == "DW_TAG_enumeration_type"
                and any(c["attrs"].get("DW_AT_name") in constants for c in d["children"])):
            model.define(d["off"])
    return {"functions": dict(sorted(read["function"].items())),
            "variables": dict(sorted(read["variable"].items())),
            "types": dict(sorted((k, v) for k, v in model.types.items() if v != "pending")),
            "macros": dict(sorted(macros.items()))}


def probe_in(work: pathlib.Path, target_flags: list[str], flags: list[str], dirs: list[str],
             ext_dirs: list[str] | None = None, *, names: Names = EVERY_NAME, recorded: dict | None = None) -> dict:
    """The facts of probe_head.c in 'work', of the names 'names' holds, with the digest of the program they were
    read of under READ_FROM (Unit) and the findings of the header rules under RULES: those hold the headers of
    'ext_dirs' (every package tree when None).

    'recorded' is a baseline of these headers. Where it was read of a program of the same digest its
    functions, variables and types are taken from it and its macros alone are read, which is all a landing moves
    that numbers a change of no declaration: 21 of 30 landings to 2026-12-26. The rules are not read then."""
    unit = unit_of(target_flags, flags, work, dirs, names)
    macros = macro_facts(target_flags, flags, work, unit.macros)
    if (recorded is not None and recorded.get("version") == FORMAT_VERSION and recorded.get(NAMES) == DECLARED
            and recorded.get(READ_FROM) == unit.digest):
        held = {name: fact for name, fact in macros.items() if name not in unit.guards}
        return {**current(recorded), "macros": dict(sorted(held.items())), READ_FROM: unit.digest}
    decls = declarations(target_flags, flags, work, dirs, names)
    asked = {("function" if kind in FUNCTIONS else kind, name) for kind, name, _, _ in decls
             if kind in FUNCTIONS or kind == "variable"}
    obj, taken = compile_probe(target_flags, flags, work, asked)
    model = Model(read_dies(obj))
    facts = {**facts_of(model, decls, unit, macros, names), READ_FROM: unit.digest}
    missing = sorted(name for kind, name in taken if name not in facts["functions" if kind == "function" else "variables"])
    if missing:
        raise Refusal(f"the probe's DWARF has no type of {len(missing)} name(s), first {missing[0]}")
    held = [p for p in sorted(unit.included) if in_shipped(p, ext_dirs if ext_dirs is not None else dirs)]
    if recorded is None:
        facts[RULES] = rule_findings(model, decls, held,
                                     lambda names: undefined_constants(names, target_flags, flags, work))
    return facts


def stage(work: pathlib.Path, population: Population) -> tuple[list[str], list[str]]:
    """Writes the population's generated headers (its overlay) and probe_head.c (its entries as a
    program of its target includes them) in 'work'. Returns the macros and include paths a compiler
    reads them with, without a language standard, and the population's include directories."""
    roots = list(population.roots)
    if population.overlay:
        overlay = work / OVERLAY
        write_tree(overlay, dict(population.overlay))
        roots.insert(0, overlay)
    (work / "probe_head.c").write_text(population.prelude
                                       + "".join(f'#include "{h}"\n' for h in population.entries),
                                       encoding="utf-8")
    dirs = [str(pathlib.Path(d).resolve()) for d in roots]
    return ([f"-D{d}" for d in population.defines]
            + [f"-I{d}" for d in (*roots, *population.search)]), dirs


def extract(population: Population, recorded: dict | None = None) -> dict:
    """The facts of one population (probe_in, 'recorded' as it takes it), its header rules holding its
    rule_roots."""
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        includes, dirs = stage(work, population)
        return probe_in(work, TARGETS[population.target]["flags"],
                        [f"-std={population.std}", *population.flags, *includes], dirs,
                        [str(d.resolve()) for d in population.rule_roots],
                        names=population.names, recorded=recorded)


def probe(arm_header: str, target: str, baseline: pathlib.Path | None = None) -> dict:
    """The facts of one arm and target; those its 'baseline' records of the same program, where one is named."""
    return extract(core_population(arm_header, target), None if baseline is None else load(baseline))


# ---------------------------------------------------------------------------------------------
# The guard of a declaration (section An erratum)

def split_comments(lines: list[str]) -> tuple[list[str], list[str]]:
    """Each line as its code, without its comments, and as its comments' text."""
    code, notes, in_block = [], [], False
    for line in lines:
        kept, said, i = "", "", 0
        while i < len(line):
            if in_block:
                end = line.find("*/", i)
                if end < 0:
                    said, i = said + line[i:], len(line)
                else:
                    said, in_block, i = said + line[i:end] + " ", False, end + 2
            elif line.startswith("/*", i):
                in_block, i = True, i + 2
            elif line.startswith("//", i):
                said, i = said + line[i + 2:], len(line)
            else:
                kept += line[i]
                i += 1
        code.append(kept)
        notes.append(said)
    return code, notes


def code_of(lines: list[str]) -> list[str]:
    """Each line without its comments, so a function a comment names is not taken for its
    declaration."""
    return split_comments(lines)[0]


def line_conditions(code: list[str]) -> list[list[str]]:
    """For each line of 'code', the #if blocks it is inside, outermost first, each as the
    condition its branch stands on (an #elif or #else branch on its block's earlier conditions
    being false), without the header's include guard."""
    # Each block: the conditions of its earlier branches, and the condition of the branch in force.
    frames: list[list] = []
    guard = None
    out: list[list[str]] = []
    i = 0
    while i < len(code):
        state = [" && ".join([f"!({c})" for c in earlier] + ([current] if current else []))
                 for earlier, current in (f for f in frames if f is not guard)]
        out.append(state)
        text = code[i]
        while text.rstrip().endswith("\\") and i + 1 < len(code):
            i += 1
            text = text.rstrip()[:-1] + " " + code[i]
            out.append(state)
        m = re.match(r"\s*#\s*(if|ifdef|ifndef|elif|else|endif|define)\b(.*)", text)
        i += 1
        if not m:
            continue
        kw, rest = m.group(1), " ".join(m.group(2).split())
        if kw == "define":
            if guard is None and frames == [[[], f"!defined({rest})"]]:
                guard = frames[0]
        elif kw == "if":
            frames.append([[], rest])
        elif kw == "ifdef":
            frames.append([[], f"defined({rest})"])
        elif kw == "ifndef":
            frames.append([[], f"!defined({rest})"])
        elif kw in ("elif", "else") and frames:
            frames[-1][0].append(frames[-1][1])
            frames[-1][1] = rest if kw == "elif" else ""
        elif kw == "endif" and frames:
            frames.pop()
    return out


def enclosing_conditions(code: list[str], at: int) -> list[str]:
    """The #if blocks line 'at' is inside (line_conditions)."""
    return line_conditions(code)[at]


def capability_condition(condition: str) -> bool:
    """Whether 'condition' names capability macros and nothing else."""
    names = set(re.findall(r"[A-Za-z_]\w*", condition)) - {"defined"}
    return bool(names) and all(CAPABILITY_MACRO_RE.fullmatch(n) for n in names)


def guard_proof(headers: dict[str, str], names: list[str], preprocess) -> dict[str, str | None]:
    """For each function in 'names': None when the file of 'headers' (each header's text by its
    path under the include directory) that declares it declares it only under capability guards
    that 'preprocess' (the headers, as marked, preprocessed as one arm and target read them) turns
    off; otherwise why not. A marker line is put before each declaration, in the file that holds
    it, so the preprocessor itself says whether the declaration is in the arm's reading."""
    codes = {path: code_of(text.splitlines()) for path, text in headers.items()}
    proof: dict[str, str | None] = {}
    marks: dict[str, dict[int, str]] = {}
    for name in names:
        found = next(((path, i) for path, code in codes.items() for i, c in enumerate(code)
                      if not c.lstrip().startswith("#") and re.search(rf"\b{re.escape(name)}\s*\(", c)),
                     None)
        if found is None:
            proof[name] = "the headers declare no such function"
            continue
        path, at = found
        conditions = enclosing_conditions(codes[path], at)
        other = [c for c in conditions if not capability_condition(c)]
        if not conditions:
            proof[name] = "declared under no guard"
        elif other:
            proof[name] = f"declared under #if {other[0]}, which names more than capability macros"
        else:
            marks.setdefault(path, {})[at] = name
    if marks:
        marked = {}
        for path, text in headers.items():
            at_names = marks.get(path)
            if not at_names:
                marked[path] = text
                continue
            lines = []
            for i, line in enumerate(text.splitlines()):
                if i in at_names:
                    lines.append(ERRATUM_MARK + at_names[i])
                lines.append(line)
            marked[path] = "\n".join(lines) + "\n"
        seen = set(re.findall(ERRATUM_MARK + r"(\w+)", preprocess(marked)))
        for path, at_names in marks.items():
            for at, name in at_names.items():
                proof[name] = (f"the arm's config.h turns its guard on: "
                               f"{' && '.join(enclosing_conditions(codes[path], at))}"
                               if name in seen else None)
    return proof


def ext_headers() -> dict[str, str]:
    """The text of each extension header a package holds, by its path under EXT_INCLUDE: zext.h
    and the zext/ headers it includes (drop_in_header_gate.ext_headers), then the other roots of
    EXT_ROOTS."""
    paths = [*dig.ext_headers(EXT_INCLUDE / EXT_ROOTS[0]), *(EXT_INCLUDE / root for root in EXT_ROOTS[1:])]
    return {p.relative_to(EXT_INCLUDE).as_posix(): p.read_text(encoding="utf-8") for p in paths}


def preprocessed(work: pathlib.Path, target_flags: list[str], flags: list[str]) -> str:
    return run([ZIG, "cc", *target_flags, "-E", "-P", *flags, "probe_head.c"], work)


def write_tree(root: pathlib.Path, files: dict[str, str]) -> None:
    """Each of 'files' (text by relative path) written under 'root'."""
    for rel, text in files.items():
        dest = root / rel
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(text, encoding="utf-8")


def guard_prover(arm_header: str, target: str, why_not: str | None):
    """The guard proof of the package extension headers for one arm and target: the arm's config.h
    and the target's platform, as the probe reads them, with the marked copies of zext.h and of the
    zext/ headers ahead of the package ones on the include path, so each include among them
    resolves to a marked copy. Without the pinned compiler it raises Unjudged."""
    def prove(names: list[str]) -> dict[str, str | None]:
        if why_not:
            raise Unjudged(why_not)

        def preprocess(marked: dict[str, str]) -> str:
            population = core_population(arm_header, target)
            with tempfile.TemporaryDirectory() as tmp:
                work = pathlib.Path(tmp)
                includes, _ = stage(work, population)
                write_tree(work / OVERLAY, marked)
                return preprocessed(work, TARGETS[target]["flags"],
                                    [f"-std={population.std}", *includes])

        return guard_proof(ext_headers(), names, preprocess)
    return prove


# ---------------------------------------------------------------------------------------------
# Header rules (section Header rules)

def shown(path: str) -> str:
    """A header as a finding names it: from the checkout's root, or by its file name when it lies
    outside the checkout (a fixture)."""
    p = pathlib.Path(path)
    return p.relative_to(ROOT).as_posix() if p.is_relative_to(ROOT) else p.name


def sized_findings(model: Model) -> list[str]:
    """Each struct of the population whose struct_size is not its first member at offset 0 or not
    a size_t: a struct grows by its size only when that is so (section 4)."""
    found = []
    for key, off in sorted(model.offsets.items()):
        d = model.dies[off]
        if d["tag"] != "DW_TAG_structure_type":
            continue
        members = [c for c in d["children"] if c["tag"] == "DW_TAG_member"]
        for n, c in enumerate(members, 1):
            if c["attrs"].get("DW_AT_name") != STRUCT_SIZE:
                continue
            at = number(c["attrs"].get("DW_AT_data_member_location", "0"))
            if n != 1 or at != 0:
                found.append(f"sized struct: {key}: struct_size is member {n} at offset {at}, not "
                             "the first at offset 0")
            spelled = model.spell(model.of(c), by_value=False)
            if spelled != "size_t":
                found.append(f"sized struct: {key}: struct_size is {spelled}, not size_t")
    return found


def extent(first: int, past: int) -> str:
    if first % 8 == 0 and past % 8 == 0:
        return f"{(past - first) // 8} byte(s) at offset {first // 8}"
    return f"{past - first} bit(s) at bit {first}"


def padding_findings(model: Model) -> list[str]:
    """The implicit padding of each zext_ struct or union of the population: bits no member names,
    which a program cannot set, a compiler need not clear and a later revision cannot give a
    meaning, so every bit of a zext_ layout is a member (reserved_* where it means nothing yet)."""
    found = []
    for key, off in sorted(model.offsets.items()):
        if model.dies[off]["tag"] not in AGGREGATE_TAGS or not type_name(key).startswith("zext_"):
            continue
        for first, past, after in model.holes(off):
            where = f"before {after}" if after else "at its end"
            found.append(f"padding: {key}: {extent(first, past)} {where}")
    return found


def feature_guard(conditions: list[str]) -> str | None:
    return next((c for c in conditions if FEATURE_GUARD_RE.search(c)), None)


def guard_findings(decls: list[tuple[str, str, str, int]], code: dict[str, list[str]]) -> list[str]:
    """Each declaration but a function's, and each object-like macro but one that states a
    capability, that a header of 'code' (path: its lines without comments) writes under a
    ZEXT_FEATURE_* guard. A type or a constant costs the library nothing, and one that comes and goes
    with a capability makes two arms' programs compile by different layouts and values; a door,
    which the library carries, is what an arm leaves out."""
    conditions = {path: line_conditions(lines) for path, lines in code.items()}
    found = []
    for kind, name, path, line in decls:
        if kind in FUNCTIONS or path not in conditions or not 0 < line <= len(conditions[path]):
            continue
        guard = feature_guard(conditions[path][line - 1])
        if guard:
            found.append(f"feature guard: {shown(path)}:{line}: {kind} {name} stands under "
                         f"#if {guard}; only a function may")
    for path, lines in sorted(code.items()):
        for n, text in enumerate(lines):
            m = DEFINE_RE.match(text)
            if not m or m.group(2) or m.group(1).startswith(CAPABILITY_STATEMENTS):
                continue
            guard = feature_guard(conditions[path][n])
            if guard:
                found.append(f"feature guard: {shown(path)}:{n + 1}: macro {m.group(1)} stands "
                             f"under #if {guard}; only a function may")
    return found


def error_findings(notes: dict[str, list[str]], undefined) -> list[str]:
    """Each error name a comment of the headers of 'notes' (path: its lines' comment text) names
    that 'undefined' (undefined_constants) finds no package header defines: a door's documented
    code is one a program can compare with, by that name."""
    places: dict[str, list[tuple[str, int]]] = {}
    for path, lines in sorted(notes.items()):
        for n, said in enumerate(lines, 1):
            for name in ERROR_NAME_RE.findall(said):
                places.setdefault(name, []).append((path, n))
    found = []
    for name in sorted(undefined(set(places))):
        path, n = places[name][0]
        found.append(f"error name: {shown(path)}:{n}: a comment names {name}, which no package "
                     f"header defines as an integer constant ({len(places[name])} mention(s))")
    return found


def undefined_constants(names: set[str], target_flags: list[str], flags: list[str],
                        work: pathlib.Path) -> set[str]:
    """The names of 'names' that probe_head.c, compiled as the probe is, does not define as an
    integer constant: each is evaluated as an enumerator, as the probe evaluates a macro, and the
    compiler refuses those it cannot."""
    if not names:
        return set()
    ordered = sorted(names)
    lines = ['#include "probe_head.c"'] + [f"enum {{ wz_abi_e_{n} = ({n}) }};" for n in ordered]
    (work / "probe_errors.c").write_text("\n".join(lines) + "\n", encoding="utf-8")
    done = subprocess.run([ZIG, "cc", *target_flags, "-c", "-O0", "-w", "-ferror-limit=0", *flags,
                           "probe_errors.c", "-o", "probe_errors.o"], cwd=work,
                          capture_output=True, text=True)
    if done.returncode == 0:
        return set()
    refused = {int(x) for x in re.findall(r"probe_errors\.c:(\d+):", done.stderr)}
    found = {ordered[n - 2] for n in refused if 2 <= n <= len(ordered) + 1}
    if not found:
        raise Refusal(f"the error-name probe does not compile: {done.stderr.strip()[:400]}")
    return found


def rule_findings(model: Model, decls: list[tuple[str, str, str, int]], headers: list[str],
                  undefined) -> list[str]:
    """The findings of every header rule on one probe: the population's sized structs and zext_
    layouts ('model'), and the guards and comments of 'headers' (the included headers the rules
    hold), each finding once."""
    code, notes = {}, {}
    for path in headers:
        code[path], notes[path] = split_comments(
            pathlib.Path(path).read_text(encoding="utf-8").splitlines())
    held = [d for d in decls if d[2] in code]
    return sorted(set(sized_findings(model) + padding_findings(model)
                      + guard_findings(held, code) + error_findings(notes, undefined)))


def rule_lines(facts: dict[tuple[str, str], dict]) -> list[str]:
    """The header rules' findings of every probe, each once, with the arms and targets it holds on;
    sorted, so each rule's findings stand together."""
    where: dict[str, set[tuple[str, str]]] = {}
    for (arm, target), f in facts.items():
        for line in f.get(RULES, []):
            where.setdefault(line, set()).add((arm, target))
    return [f"header rule {line} ({len({a for a, _ in held})} arm(s) on "
            f"{', '.join(sorted({t for _, t in held}))})" for line, held in sorted(where.items())]


# ---------------------------------------------------------------------------------------------
# C++ linkage

# A C++ program links a function of a C header by its C name only when the header declares it
# inside extern "C"; without that the compiler asks the linker for a mangled name the library does
# not export, which no compile-only reading of the headers sees. Linkage is spelled by the header
# text, not by the target, so one target reads it: x86_64-linux-gnu, an ELF object (readelf) whose
# Itanium C++ ABI mangles a free function as _Z<length><name>..., so a mangled symbol names its
# function back without a demangler. A declaration only another target's platform header makes is
# not read here; the targets' baselines record one function set per arm.
CXX_TARGET = "x86_64-linux-gnu"
# The standard without GNU extensions, as a compiler other than clang or gcc reads the headers.
CXX_STD = "-std=c++17"
MANGLED_RE = re.compile(r"_ZL?(\d+)")


def mangled_function(symbol: str) -> str | None:
    """The free function an Itanium-mangled symbol names (_Z for external linkage, _ZL for
    internal), or None for a symbol that is not one."""
    m = MANGLED_RE.match(symbol)
    return symbol[m.end():m.end() + int(m.group(1))] if m else None


def linkage_source(functions: list[str]) -> str:
    """The C++ probe: a global holding each function's address, so the object asks the linker for
    every function the headers do not define."""
    lines = ['#include "probe_head.c"']
    lines += [f"decltype(&{f}) wz_abi_x_{f} = &{f};" for f in sorted(functions)]
    return "\n".join(lines) + "\n"


def linkage_in(work: pathlib.Path, includes: list[str], functions: list[str]) -> list[str]:
    """Findings of a C++ translation unit of probe_head.c in 'work' that takes the address of each
    function in 'functions' (the ones the C probe accepted): the headers that do not compile as
    C++, and each function the object asks for by a mangled name instead of its C name. A function
    the headers define (a static inline) is in the object and asks the linker for nothing."""
    (work / "probe_cxx.cpp").write_text(linkage_source(functions), encoding="utf-8")
    done = subprocess.run([ZIG, "c++", *TARGETS[CXX_TARGET]["flags"], CXX_STD, "-c", "-O0", "-w",
                           *includes, "probe_cxx.cpp", "-o", "probe_cxx.o"], cwd=work,
                          capture_output=True, text=True)
    if done.returncode != 0:
        errors = [l for l in done.stderr.splitlines() if "error:" in l] or [done.stderr.strip()]
        return [f"the headers do not compile as C++ ({CXX_STD}): {' | '.join(errors[:5])[:800]}"]
    undefined, defined = set(), set()
    for line in run(["readelf", "--syms", "--wide", "probe_cxx.o"], work).splitlines():
        parts = line.split()
        if len(parts) >= 8 and parts[0].endswith(":") and parts[0][:-1].isdigit():
            (undefined if parts[6] == "UND" else defined).add(parts[7])
    mangled = {}
    for symbol in undefined | defined:
        name = mangled_function(symbol)
        if name is not None:
            mangled.setdefault(name, []).append(symbol)
    findings = []
    for f in sorted(functions):
        if f in undefined or f in defined:
            continue
        asked = sorted(s for s in mangled.get(f, []) if s in undefined)
        if asked:
            findings.append(f"{f}: declared without C linkage: a C++ program links {asked[0]}, "
                            "which the library does not export")
        elif not mangled.get(f):
            findings.append(f"{f}: the C++ probe neither asks for nor defines it")
    return findings


def linkage(arm_header: str, functions: list[str]) -> list[str]:
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        includes, _ = stage(work, core_population(arm_header, CXX_TARGET))
        return linkage_in(work, includes, functions)


def linkage_all(jobs: list[tuple[str, str, list[str]]]) -> dict[str, list[str]]:
    """The C++ linkage findings of every (arm, header, functions) in 'jobs', side by side as
    probe_all runs the probes."""
    return side_by_side(linkage, {arm: (header, functions) for arm, header, functions in jobs},
                        wz_jobs.process_pool)


def side_by_side(run: Callable, calls: dict, pool: wz_jobs.PoolOf) -> dict:
    """`run(*args)` of each key's `args` in `calls`, by key, on `pool` (`wz_jobs.process_pool`
    for a run); a call that raises raises here as it would alone."""
    if not calls:
        return {}
    with pool(len(calls)) as running:
        futures = {key: running.submit(run, *args) for key, args in calls.items()}
        return {key: future.result() for key, future in futures.items()}


# ---------------------------------------------------------------------------------------------
# Comparison

def members_of(fact: str):
    m = re.match(r"(.*?) size=(\S+) \{(.*)\}$", fact)
    if not m:
        return None
    sep = ", " if m.group(1).startswith("enum ") else "; "
    return m.group(1), m.group(2), [x for x in m.group(3).split(sep) if x]


def grown(old: str, new: str, name: str, open_enums: set[str]) -> bool:
    """Whether 'new' only adds to 'old' as design section 4 allows."""
    po, pn = members_of(old), members_of(new)
    if not po or not pn or po[0] != pn[0]:
        return False
    if po[0].startswith("enum "):
        opened = bool({name, po[0], po[0].removeprefix("enum ").strip("<>")} & open_enums)
        return opened and po[1] == pn[1] and set(po[2]) < set(pn[2])
    sized = bool(po[2]) and po[2][0].startswith(STRUCT_SIZE + "@0:")
    if sized and len(pn[2]) > len(po[2]) and pn[2][:len(po[2])] == po[2]:
        return True
    return reserved_named(po[1:], pn[1:], sized)


# A member that means nothing yet (section 4): its bytes are zero in every program and every library
# that writes the struct, so the bytes take a meaning by a name whose zero means what they meant.
RESERVED_MEMBER_RE = re.compile(r"reserved(?:_\w+)?")


def member_offset(member: str) -> tuple[str, int] | None:
    """The name and offset of a member as members_of lists it ('name@offset:type')."""
    m = re.match(r"(\w+)@(\d+):", member)
    return (m.group(1), int(m.group(2))) if m else None


def reserved_named(old: tuple, new: tuple, sized: bool) -> bool:
    """Whether 'new' (size, members) is 'old' with bytes of its reserved members given names, and,
    where 'sized', members appended: every other member of 'old' is in 'new' as it was, every member
    of 'new' that is not lies within the bytes of one reserved member of 'old' and ends where they do
    or before, or after the end of 'old', and the size is the same unless 'sized'. A reserved
    member's bytes are zero in a program built before, so a name whose zero means what the bytes
    meant reads the same there: an addition, as an appended member is."""
    if not old[0].isdigit() or not new[0].isdigit():
        return False
    old_size, new_size = int(old[0]), int(new[0])
    if new_size < old_size or (new_size > old_size and not sized):
        return False
    placed = [member_offset(member) for member in old[1]]
    if None in placed or not any(RESERVED_MEMBER_RE.fullmatch(name) for name, _ in placed):
        return False
    spans = []
    for n, (name, at) in enumerate(placed):
        if RESERVED_MEMBER_RE.fullmatch(name):
            end = placed[n + 1][1] if n + 1 < len(placed) else old_size
            spans.append((at, end))
        elif old[1][n] not in new[1]:
            return False
    kept = set(old[1])
    laid = [member_offset(member) for member in new[1]]
    if None in laid:
        return False
    for n, member in enumerate(new[1]):
        if member in kept:
            continue
        at = laid[n][1]
        if at >= old_size:
            continue
        end = laid[n + 1][1] if n + 1 < len(laid) else new_size
        if not any(start <= at and end <= stop for start, stop in spans):
            return False
    return new[1] != old[1]


def minor_raised(kind: str, name: str, old: str, new: str) -> bool:
    """Whether 'new' is a raise-only macro (RAISED_ONLY) raised past 'old'."""
    if kind != "macros" or name not in RAISED_ONLY:
        return False
    o, n = INT_MACRO_RE.fullmatch(old), INT_MACRO_RE.fullmatch(new)
    return bool(o and n) and int(n.group(1)) > int(o.group(1))


def capability_turned_on(kind: str, name: str, old: str, new: str) -> bool:
    """Whether 'new' turns on a capability macro (CAPABILITY_MACRO_RE) that 'old' states off: the
    declarations under its guards join and nothing a program compiled before reads changes. Any
    other move of one, off from on among them, is a break."""
    if kind != "macros" or not CAPABILITY_MACRO_RE.fullmatch(name):
        return False
    o, n = INT_MACRO_RE.fullmatch(old), INT_MACRO_RE.fullmatch(new)
    return bool(o and n) and int(o.group(1)) == 0 and int(n.group(1)) == 1


#: A line of classify's for a capability macro turned on (capability_turned_on), its macro group 1.
TURNED_ON_RE = re.compile(r"macro ((?:ZEXT|Z)_FEATURE_\w+): = 0 -> = 1$")


@dataclasses.dataclass(frozen=True)
class Statements:
    """Which capabilities of the catalog state each capability macro of an arm's header (`states`:
    a capability's ZEXT_FEATURE_* macro, and the zenoh-pico switches its `maps` rows or its
    pico_flags_all give it, `wz_config.pico_switches`), and what each capability implies
    (`implies`): how a turned-on macro is named by a record (section Declared changes)."""
    states: dict[str, frozenset[str]]
    implies: dict[str, frozenset[str]]


def statements(decl: dict) -> Statements:
    """The Statements of the declaration 'decl' (`wz_config.load_decl`), over its pico capabilities."""
    import wz_config

    states: dict[str, set[str]] = {}
    for cid, cap in decl["caps"].items():
        if "pico" not in cap["abis"]:
            continue
        for macro in (wz_config.wz_feature_macro(cid), *wz_config.pico_switches(decl, cid)[0]):
            states.setdefault(macro, set()).add(cid)
    return Statements({macro: frozenset(cids) for macro, cids in states.items()},
                      {cid: frozenset(cap["implies"]) for cid, cap in decl["caps"].items()})


def unnamed_turn_ons(adds: list[str], records: list[dict], said: Statements) -> list[str]:
    """Each capability macro 'adds' turns on (classify's lines over every arm and target) that a
    capability states and no record of change = "addition" or "break" names, by adds or turns_on,
    itself or through what a named capability implies (section Declared changes)."""
    named: set[str] = set()
    stack = [cid for record in records if record["change"] in ("addition", "break")
             for cid in (*record["adds"], *record["turns_on"])]
    while stack:
        cid = stack.pop()
        if cid not in named:
            named.add(cid)
            stack.extend(said.implies.get(cid, ()))
    unnamed: dict[str, list[str]] = {}
    for line in adds:
        turned = TURNED_ON_RE.search(line)
        stating = said.states.get(turned.group(1), frozenset()) if turned else frozenset()
        if stating and not stating & named:
            unnamed.setdefault(turned.group(1), []).append(line)
    return [f"{macro} turned on in {len(lines)} baseline(s), and no pending record names "
            f"{' or '.join(sorted(said.states[macro]))} in adds or turns_on; first: {lines[0]}"
            for macro, lines in sorted(unnamed.items())]


# The numbers a landing writes from the register, and the interface minor that moves with an
# addition: no change a record declares (section Declared changes).
NUMBER_LINE_RE = re.compile(r"(?:^|: )macro (?:ZEXT_ABI_REVISION|ZEXT_ABI_MAJOR|ZEXT_INTERFACE_MINOR)[ :]")


def declared() -> list[dict]:
    """The pending records of this checkout, each held to the rules of a record by abi_register.py."""
    import abi_register

    try:
        return abi_register.records_fs(ROOT)
    except abi_register.Refusal as err:
        raise Refusal(f"a pending record does not read: {err}") from err


def unnumbered(lines: list[str]) -> list[str]:
    """'lines' of classify without the numbers a landing writes (NUMBER_LINE_RE)."""
    return [line for line in lines if not NUMBER_LINE_RE.search(line)]


def undeclared(added: list[str], broken: list[str], kinds: set[str]) -> list[str]:
    """What of 'added' and 'broken' (unnumbered) needs a record of a change not among 'kinds'."""
    found = []
    if broken and "break" not in kinds:
        found.append(f"{len(broken)} break(s) of a signature, a value or a layout, and no pending "
                     f'record declares change = "break"; first: {broken[0]}')
    if added and not kinds & {"addition", "break"}:
        found.append(f"{len(added)} addition(s), and no pending record declares change = "
                     f'"addition"; first: {added[0]}')
    return found


def kind_findings(adds: list[str], breaks: list[str], records: list[dict],
                  said: Statements | None = None) -> list[str]:
    """What keeps the change the headers show ('adds' and 'breaks', classify's lines over every arm
    and target) from being the one 'records' declare (section Declared changes); with 'said', the
    capability macros turned on that no record names (unnamed_turn_ons)."""
    kinds = {record["change"] for record in records}

    def named(kind: str) -> str:
        return ", ".join(record["name"] for record in records if record["change"] == kind)

    def numbers(kind: str, key: str) -> bool:
        return any(record[key] for record in records if record["change"] == kind)

    added, broken = unnumbered(adds), unnumbered(breaks)
    found = undeclared(added, broken, kinds)
    if "addition" in kinds and not added and not numbers("addition", "adds"):
        found.append(f'{named("addition")}: change = "addition", and the headers add no name and '
                     "the record numbers no capability: a change of what a door does is "
                     'change = "meaning", with its approver (abi_register.py, section Approvers)')
    if "break" in kinds and not broken and not numbers("break", "retires"):
        found.append(f'{named("break")}: change = "break", and no signature, value or layout '
                     "changed, the default build's stamp lost nothing and the record retires no "
                     'capability: a change of what a door does is change = "meaning"')
    if said is not None:
        found += unnamed_turn_ons(adds, records, said)
    return found


# The family whose default build abi_stamp_gate.py pins and this gate holds, and the file that pins
# it (section Declared changes).
STAMP_FAMILY = "capi-pico"
STAMP_GATE = ROOT / "scripts" / "lib" / "abi_stamp_gate.py"


def stamp_change(old: dict | None, new: dict | None) -> tuple[list[str], list[str]]:
    """(additions, breaks) of the layout abi_stamp_gate.py pins for the default build, from 'old'
    to 'new', as classify's lines: a capability stated on and now off, a key gone or any other value
    moved is a break, as a capability macro turned off is; a capability turned on or a key added is
    an addition. Nothing where either side pins none."""
    if old is None or new is None:
        return [], []
    adds, breaks = [], []
    for key in sorted(set(old) | set(new)):
        line = f"{STAMP_GATE.name}: the default build's stamp {key}"
        if key not in new:
            breaks.append(f"{line} removed")
        elif key not in old:
            adds.append(f"{line} added")
        elif old[key] != new[key]:
            moved = f"{line}: {old[key]!r} -> {new[key]!r}"
            (adds if old[key] is False and new[key] is True else breaks).append(moved)
    return adds, breaks


def pinned_stamp() -> dict | None:
    """The layout abi_stamp_gate.py pins for the default build in the checkout; None where it pins
    none."""
    import abi_stamp_gate

    return abi_stamp_gate.pinned_layouts(STAMP_GATE.read_text(encoding="utf-8")).get(STAMP_FAMILY)


@functools.cache
def pinned_stamp_at(rev: str) -> dict | None:
    """The layout abi_stamp_gate.py pinned for the default build at the revision 'rev'; None where
    the file was not there or pinned none."""
    import abi_stamp_gate

    rel = STAMP_GATE.relative_to(ROOT).as_posix()
    done = subprocess.run(["git", "show", f"{rev}:{rel}"], cwd=ROOT, capture_output=True,
                          text=True)
    if done.returncode != 0:
        return None
    return abi_stamp_gate.pinned_layouts(done.stdout).get(STAMP_FAMILY)


def pinned_when_written(path: pathlib.Path, rev: str = "HEAD") -> dict | None:
    """The default build's stamp pinned at the commit that last wrote the baseline at 'path' as of
    the revision 'rev'; None for a baseline no commit wrote."""
    rel = path.relative_to(ROOT).as_posix()
    done = subprocess.run(["git", "log", "-1", "--format=%H", rev, "--", rel], cwd=ROOT,
                          capture_output=True, text=True)
    written = done.stdout.strip() if done.returncode == 0 else ""
    return pinned_stamp_at(written) if written else None


def recorded_stamp(base: dict, when_written: Callable[[], dict | None]) -> dict | None:
    """The default build's stamp a baseline records: the one it holds, or, for a baseline written
    before baselines recorded it, the pin when it was written ('when_written', asked only then)."""
    return base["stamp"] if "stamp" in base else when_written()


def stamp_against(recorded: Iterable[dict | None], pinned: dict | None
                  ) -> tuple[list[str], list[str]]:
    """stamp_change from each stamp the baselines record to the one pinned now, each line once: the
    baselines a landing writes together record one stamp, so one change is one line."""
    adds: list[str] = []
    breaks: list[str] = []
    for stamp in recorded:
        more_adds, more_breaks = stamp_change(stamp, pinned)
        adds += [line for line in more_adds if line not in adds]
        breaks += [line for line in more_breaks if line not in breaks]
    return adds, breaks


TYPEDEF_RE = re.compile(r"typedef (\w+) = ([\w ]+)")
IDENTIFIER_RE = re.compile(r"\b[A-Za-z_]\w*\b")


def synonyms(types: dict[str, str]) -> dict[str, str]:
    """Each typedef of 'types' that names an arithmetic type, by whatever typedefs lie between, with
    the arithmetic type it names. A typedef is another name of its type and no type of its own (C11
    6.7.8), so a program compiled with one name of it calls and lays out alike with another."""
    beneath = {m.group(1): m.group(2) for m in map(TYPEDEF_RE.fullmatch, types.values()) if m}
    found = {}
    for name in beneath:
        at, seen = name, set()
        while at in beneath and at not in seen:
            seen.add(at)
            at = beneath[at]
        if types.get(at, "").startswith("base "):
            found[name] = at
    return found


def spelled_beneath(fact: str, names: dict[str, str]) -> str:
    """'fact' with each typedef of 'names' (synonyms) spelled as the type it names, but for the names
    of a struct's members, which are a program's words whatever they are."""
    return IDENTIFIER_RE.sub(lambda m: m.group(0) if fact[m.end():m.end() + 1] == "@"
                             else names.get(m.group(0), m.group(0)), fact)


def differences(old: dict, new: dict, open_enums: set[str]) -> list[dict]:
    """Each name whose fact differs from old facts to new, kind by kind and name by name: its kind,
    its name, the change (added, removed, changed), whether design section 4 counts it an addition
    or a break, and its fact in 'old' ("a") and in 'new' ("b"), None where it is absent."""
    found = []
    old_names, new_names = synonyms(old.get("types", {})), synonyms(new.get("types", {}))
    for kind in KINDS:
        o, n = old.get(kind, {}), new.get(kind, {})
        for name in sorted(set(o) | set(n)):
            if name not in n:
                change, added = "removed", False
            elif name not in o:
                change, added = "added", True
            elif o[name] != n[name]:
                change = "changed"
                was = spelled_beneath(o[name], old_names) if kind != "macros" else o[name]
                now = spelled_beneath(n[name], new_names) if kind != "macros" else n[name]
                added = (was == now or grown(was, now, name, open_enums)
                         or minor_raised(kind, name, o[name], n[name])
                         or capability_turned_on(kind, name, o[name], n[name]))
            else:
                continue
            found.append({"kind": kind, "name": name, "change": change,
                          "class": "addition" if added else "break",
                          "a": o.get(name), "b": n.get(name)})
    return found


def classify(old: dict, new: dict, open_enums: set[str]) -> tuple[list[str], list[str]]:
    """(additions, breaks) from old facts to new, each a line of its difference (differences)."""
    adds, breaks = [], []
    for d in differences(old, new, open_enums):
        line = (f"{d['kind'][:-1]} {d['name']}: {d['a']} -> {d['b']}" if d["change"] == "changed"
                else f"{d['kind'][:-1]} {d['name']} {d['change']}")
        (adds if d["class"] == "addition" else breaks).append(line)
    return adds, breaks


def source_version() -> tuple[int, int, tuple[int, ...]]:
    """The ABI major, the revision and the released majors the ABI crate states
    (WZ_CAPI_PICO_ABI_MAJOR, WZ_CAPI_PICO_ABI_REVISION, WZ_CAPI_PICO_RELEASED_MAJORS in
    revision_generated.rs, generated from the register), read by the package script's own readers, so the major this gate judges a break by
    is the one the DLL is named with and the released majors are the ones its --release holds."""
    import pico_windows_package as pk

    text = pk.REVISION_RS.read_text(encoding="utf-8")
    try:
        return pk.abi_major(text), pk.abi_revision(text), pk.released_majors(text)
    except pk.Refusal as err:
        raise Refusal(f"{pk.REVISION_RS.relative_to(ROOT)}: {err}") from err


def major_of(base: dict) -> int:
    """The ABI major a baseline belongs to: the one it records, or, for a baseline written before
    baselines recorded it, the ZEXT_ABI_MAJOR its own macros state; one that states neither, or
    a major that is not an integer of 1 or more, is refused."""
    if "major" in base:
        major = base["major"]
        if not isinstance(major, int) or isinstance(major, bool) or major < 1:
            raise Refusal(f"a baseline that records the major {major!r}, not an integer of 1 or more")
        return major
    stated = INT_MACRO_RE.fullmatch(base.get("macros", {}).get(ABI_MAJOR_MACRO, ""))
    if not stated:
        raise Refusal(f"a baseline that records no major and no {ABI_MAJOR_MACRO} among its macros")
    return int(stated.group(1))


def document(major: int, rev: int, open_enums: list[str], changes: list[dict], facts: dict,
             stamp: dict | None = None) -> dict:
    """A baseline as --write writes it: the keys of DOC_KEYS, in that order, 'stamp' the default
    build's stamp pinned as it is written."""
    return {"format": FORMAT, "version": FORMAT_VERSION, "major": major, "revision": rev,
            "open_enums": open_enums, "changes": changes, "stamp": stamp, READ_FROM: facts.get(READ_FROM),
            NAMES: DECLARED, **current(facts)}


def document_findings(base: dict, major: int, rev: int) -> list[str]:
    """What keeps a committed baseline from being the one --write writes at the source's ABI major
    'major' and revision 'rev', apart from its facts: a key --write does not write, another major
    or another revision."""
    found = []
    other = sorted(set(base) - set(DOC_KEYS))
    if other:
        found.append(f"holds {', '.join(other)}, which --write does not write: rewrite it with --write")
    if base.get("major") != major:
        found.append(f"records ABI major {base.get('major')}, the source states {major}: rewrite it "
                     "with --write")
    if base.get("revision") != rev:
        found.append(f"records revision {base.get('revision')}, the source states {rev}: rewrite it "
                     "with --write")
    return found


def baseline_path(arm: str, target: str, directory: pathlib.Path = BASELINES) -> pathlib.Path:
    return directory / f"{arm}--{target}.json"


def load(path: pathlib.Path) -> dict | None:
    return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else None


def current(facts: dict) -> dict:
    """The kinds of 'facts' (a probe's or a baseline's), of the names it holds."""
    return {k: facts.get(k, {}) for k in KINDS}


def as_held(base: dict, facts: dict) -> dict:
    """A probe's 'facts' of the names the baseline 'base' holds (section Which names a baseline holds), so
    that a name it was not read for is no change of the headers."""
    if base.get("version") != FORMAT_VERSION:
        raise Refusal(f"a baseline of format {base.get('version')}, which this gate does not read")
    return current(facts) if base.get(NAMES) == DECLARED else facts[PREFIXED_ALONE]


def type_name(key: str) -> str:
    """A type's key without its struct, union or enum keyword and the <> of a type keyed by its
    typedef."""
    return re.sub(r"^(?:struct|union|enum) ", "", key).removeprefix("<").removesuffix(">")


def public_type(key: str, fact: str = "") -> bool:
    """Whether a type's key names a type a program may name: unreserved, and no type of the language, whose
    'fact' says so."""
    return unreserved(type_name(key)) and not fact.startswith("base ")


def declared_statements() -> Statements:
    """The Statements of the checkout's declaration (deploy/wz-config.toml)."""
    import wz_config

    return statements(wz_config.load_decl())


def erratum_of(breaks: list[str], reason: str | None, prove,
               types: dict[str, str]) -> tuple[list[str], list[str], str]:
    """The functions a baseline drops within its major as an erratum (section An erratum), the
    non-public types that left the population with them, or neither and why the breaks are not
    one. 'prove' maps the removed functions to their guard proof, and 'types' is what the baseline
    holds of the types."""
    names, held, others = [], [], []
    for b in breaks:
        function, held_type = REMOVED_RE.fullmatch(b), TYPE_REMOVED_RE.fullmatch(b)
        if function:
            names.append(function.group(1))
        elif held_type and not public_type(held_type.group(1), types.get(held_type.group(1), "")):
            held.append(held_type.group(1))
        else:
            others.append(b)
    if others:
        return [], [], ("a change other than a function's removal or a non-public type leaving "
                        f"with it: {others[0]}")
    if not names:
        return [], [], f"a non-public type left with no function removed: {held[0]}"
    if not reason:
        return [], [], "no --reason names why"
    if prove is None:
        return [], [], "no guard of the headers was read"
    proof = prove(names)
    unproven = [f"{n}: {proof.get(n, 'not read')}" for n in names
                if n not in proof or proof[n] is not None]
    if unproven:
        return [], [], (f"{len(unproven)} function(s) not declared under a guard the arm turns "
                        f"off; first: {unproven[0]}")
    return names, held, ""


def judge_write(old: dict | None, facts: dict, major: int, rev: int, reason: str | None,
                prove=None, *, released: Collection[int], stamp: dict | None = None,
                recorded: dict | None = None) -> tuple[dict, list[str]]:
    """The baseline --write makes from 'facts' (a probe's) at the source's ABI major 'major' and
    revision 'rev', and the refusals that keep it from writing (section The ABI major). 'released'
    is the majors recorded as released: a break of one of them moves the major, a break of any
    other the revision alone. 'prove' reads the guards of removed functions for an erratum
    (guard_prover). 'stamp' is the default build's stamp the baseline records, 'recorded' the one
    'old' records (recorded_stamp): a change between them is an addition or a break as a change of
    the headers is (stamp_change)."""
    if old is None:
        return document(major, rev, sorted(OPEN_ENUMS), [], facts, stamp), []
    was = major_of(old)
    adds, breaks = classify(old, as_held(old, facts), set(old.get("open_enums", [])))
    stamp_adds, stamp_breaks = stamp_change(recorded, stamp)
    adds, breaks = adds + stamp_adds, breaks + stamp_breaks
    refusals, erratum, held = [], [], []
    if major < was:
        refusals.append(f"WZ_CAPI_PICO_ABI_MAJOR is {major}, below the major {was} the baseline "
                        "belongs to: a major never moves back")
    if adds and rev <= old["revision"]:
        refusals.append(f"{len(adds)} addition(s) but WZ_CAPI_PICO_ABI_REVISION is {rev}, as the "
                        f"baseline records: move it; first: {adds[0]}")
    if breaks and major > was:
        if rev <= old["revision"]:
            refusals.append(f"{len(breaks)} break(s) but WZ_CAPI_PICO_ABI_REVISION is {rev}, as the "
                            f"baseline records: a break moves it too; first: {breaks[0]}")
        if not reason:
            refusals.append(f"{len(breaks)} break(s) need --reason; first: {breaks[0]}")
    elif breaks and was not in released:
        if rev <= old["revision"]:
            refusals.append(f"{len(breaks)} break(s) but WZ_CAPI_PICO_ABI_REVISION is {rev}, as the "
                            f"baseline records: a break moves it; first: {breaks[0]}")
        if not reason:
            refusals.append(f"{len(breaks)} break(s) need --reason; first: {breaks[0]}")
    elif breaks:
        erratum, held, why_not = erratum_of(breaks, reason, prove, old.get("types", {}))
        if not erratum:
            refusals.append(f"{len(breaks)} break(s) within ABI major {was}, which is recorded "
                            f"as released, not an erratum ({why_not}): a break moves "
                            f"WZ_CAPI_PICO_ABI_MAJOR; first: {breaks[0]}")
    changes = list(old.get("changes", []))
    if old.get(NAMES) != DECLARED:
        changes.append({"revision": rev, "reason": NAMES_CHANGE})
    if erratum:
        change = {"revision": rev, "reason": reason, "erratum": ERRATUM, "functions": erratum}
        if held:
            change["types"] = held
        changes.append(change)
    elif breaks and reason:
        changes.append({"major": major, "revision": rev, "reason": reason, "breaks": breaks})
    open_enums = sorted(set(old.get("open_enums", [])) | OPEN_ENUMS)
    return document(major, rev, open_enums, changes, facts, stamp), refusals


def judge_history(before: dict | None, after: dict, facts: dict | None = None,
                  prove=None, *, released: Collection[int],
                  recorded: dict | None = None) -> list[str]:
    """A committed baseline's own change, judged as --write judges one at the major and revision
    the baseline records. A change of the names it holds is judged against 'facts', the probe of the
    headers the baseline is for (Unjudged without it), since only that reading tells a name the headers had;
    'prove' reads an erratum's guards; 'recorded' is the default build's stamp 'before' records
    (recorded_stamp), which 'after' records too unless it holds one of its own."""
    if before is None:
        return []
    if set(before.get("open_enums", [])) - set(after.get("open_enums", [])):
        return ["an open enum was closed"]
    new_changes = after.get("changes", [])[len(before.get("changes", [])):]
    stated = [c for c in new_changes if c.get("reason") not in OWN_REASONS]
    reason = stated[-1].get("reason") if stated else None
    if after.get("version") != before.get("version"):
        return [f"moved from format {before.get('version')} to {after.get('version')}, which this "
                "gate does not write"]
    if after.get(NAMES) == before.get(NAMES):
        read = {**current(after), PREFIXED_ALONE: current(after)}
    elif after.get(NAMES) != DECLARED:
        return ["no longer holds every name the headers declare"]
    elif facts is None:
        raise Unjudged("a change of the names a baseline holds is judged against the headers' own reading, "
                       "which needs the pinned compiler")
    elif current(after) != current(facts):
        return ["rewritten to hold every name with facts that are not the headers' reading, so what of it is a "
                "change of the headers cannot be judged"]
    elif len(new_changes) == len(stated):
        return [f"rewritten to hold every name without {NAMES_CHANGE!r} in its changes"]
    else:
        read = facts
    return judge_write(before, read, major_of(after), after.get("revision", 0), reason, prove,
                       released=released, stamp=recorded_stamp(after, lambda: recorded),
                       recorded=recorded)[1]


def committed(path: pathlib.Path, rev: str) -> dict | None:
    rel = path.relative_to(ROOT).as_posix()
    done = subprocess.run(["git", "show", f"{rev}:{rel}"], cwd=ROOT, capture_output=True, text=True)
    return json.loads(done.stdout) if done.returncode == 0 else None


def grew_from() -> str | None:
    """The landing HEAD grew from, read off its own history (abi_register.py, section Check)."""
    import abi_register

    try:
        return abi_register.landed_before("HEAD", abi_register.landing_message())
    except abi_register.Refusal as err:
        raise Refusal(str(err)) from err


def compiler() -> str | None:
    """Why the pinned compiler cannot judge here, or None when it can. A zig of another version is a
    refusal, not a deferral: its reading of the headers is not the baseline's."""
    if not shutil.which(ZIG) or not shutil.which("readelf"):
        return (f"zig {ZIG_VERSION} and readelf are not both on this machine "
                "(scripts/provision-zig.sh installs the compiler)")
    done = subprocess.run([ZIG, "version"], capture_output=True, text=True)
    if done.stdout.strip() != ZIG_VERSION:
        raise Refusal(f"zig {done.stdout.strip()} is not the pinned {ZIG_VERSION}")
    return None


def interpreter() -> str | None:
    """Why the arms cannot be resolved here, or None when they can: they are resolved by the one
    pinned Kconfig interpreter."""
    import wz_config

    if wz_config.kconfiglib_module() is not None:
        return None
    return "kconfiglib is absent, so no arm resolves (scripts/provision-kconfiglib.sh)"


def pairs() -> list[tuple[str, dict, str, bool | None, str]]:
    """Every arm and target, with whether the arm is held there and why not."""
    import wz_config

    decl = wz_config.load_decl()
    return [(arm, spec, target, *held_on(spec["on"], target, decl))
            for arm, spec in arms().items() for target in TARGETS]


def probe_all(jobs: list[tuple[str, dict, str]], recorded: bool = False) -> dict[tuple[str, str], dict]:
    """The facts of every (arm, target) in `jobs`. Each probe is its own compiler runs in its own
    directory and its own reading of their output, so they run side by side in processes (the
    reading is Python, which threads would serialise); a probe that fails raises here as it
    would alone. 'recorded': each takes from its baseline what it records of the same program (probe_in)."""
    return side_by_side(probe, {(arm, target): (spec["headers"][target], target,
                                                *([baseline_path(arm, target)] if recorded else []))
                                for arm, spec, target in jobs}, wz_jobs.process_pool)


def undeclared_enums(base: dict, declared: frozenset, types: dict[str, str] | None = None) -> list[str]:
    """Each enum's openness is declared by the gate, never left to a default: a baseline that records
    another open set, or an enum outside the declared set among the headers' 'types' (the baseline's own
    where none is given), is a finding. A baseline that does not hold every name records those of its own."""
    def enums(facts: dict[str, str]) -> set[str]:
        return {type_name(key) for key, fact in facts.items() if fact.startswith("enum ")}

    found = []
    recorded, own = set(base.get("open_enums", [])), base.get("types", {})
    if recorded != (declared if base.get(NAMES) == DECLARED else declared & (recorded | enums(own))):
        found.append(f"records open enums {sorted(recorded)}, the gate declares "
                     f"{sorted(declared)}: rewrite it with --write")
    found += [f"enum {e} is declared by the headers and is not declared open or closed: add it to "
              "OPEN_ENUMS" for e in sorted(enums(own if types is None else types) - declared)]
    return found


def written_as(base: dict, facts: dict) -> str:
    """The bytes of the baseline 'base' holding the facts 'facts' (a probe's) of the names it holds, as
    --write writes a baseline: --check holds each committed baseline to them, so the core's
    population read as a value (core_population) reproduces every baseline byte for byte."""
    return json.dumps(dict(base, **as_held(base, facts)), indent=1) + "\n"


def cmd_check(against: str | None) -> int:
    major, rev, released = source_version()
    findings, deferred, expected = [], [], set()
    why_not = compiler()
    since = against or grew_from()
    records = declared()
    seen_adds: list[str] = []
    seen_breaks: list[str] = []
    stamps: list[dict | None] = []
    prefixed = 0
    no_arms = interpreter()
    if REQUIRED and (why_not or no_arms):
        raise Refusal(f"required (WZ_C0_REQUIRE or WZ_KCONFIG_REQUIRE set) but {no_arms or why_not}")
    if no_arms:
        print(f"capi_abi_baseline_gate: DEFERRED every arm: {no_arms} (not a pass)")
        return 0
    findings += filing_findings()
    every = pairs()
    facts = {} if why_not else probe_all([(arm, spec, target)
                                          for arm, spec, target, held, _ in every if held])
    for arm, spec, target, held, reason in every:
        path = baseline_path(arm, target)
        if held is False:
            continue
        if held is None:
            deferred.append(f"{arm} on {target}: not judged, {reason}")
            continue
        expected.add(path.name)
        base = load(path)
        if base is None:
            findings.append(f"{path.relative_to(ROOT)}: no baseline for arm {arm} on {target}")
            continue
        prefixed += base.get(NAMES) != DECLARED
        stamps.append(recorded_stamp(base, lambda path=path: pinned_when_written(path)))
        findings += [f"{path.name}: {line}" for line in undeclared_enums(
            base, OPEN_ENUMS, facts[(arm, target)]["types"] if (arm, target) in facts else None)]
        findings += [f"{path.name}: {line}" for line in document_findings(base, major, rev)]
        if since:
            before = committed(path, since)
            was = None if before is None else recorded_stamp(
                before, lambda path=path: pinned_when_written(path, since))
            try:
                findings += [f"{path.name} since {since[:10]}: {r}"
                             for r in judge_history(before, base, facts.get((arm, target)),
                                                    guard_prover(spec["headers"][target], target,
                                                                 why_not), released=released,
                                                    recorded=was)]
            except Unjudged as err:
                deferred.append(f"{arm} on {target}: its change since {since[:10]} is not "
                                f"judged: {err}")
        if why_not:
            deferred.append(f"{arm} on {target}: {why_not}")
            continue
        adds, breaks = classify(base, as_held(base, facts[(arm, target)]),
                                set(base.get("open_enums", [])))
        if records:
            # The checkout's declared change, which its landing writes into the baselines.
            seen_adds += [f"{path.name}: {line}" for line in adds]
            seen_breaks += [f"{path.name}: {line}" for line in breaks]
            continue
        if not adds and not breaks and written_as(base, facts[(arm, target)]) != path.read_text(
                encoding="utf-8"):
            findings.append(f"{path.name}: the core population, read as a value, does not write it "
                            "byte for byte; rewrite it with --write")
        findings += [f"{path.name}: {line}" for line in breaks[:20]]
        if len(breaks) > 20:
            findings.append(f"{path.name}: {len(breaks) - 20} more break(s)")
        if adds:
            findings.append(f"{path.name}: {len(adds)} addition(s) the baseline does not record "
                            f"(first: {adds[0]}), and no pending record declares them: a change of "
                            "the headers lands with one (docs/abi/pending/)")
    stamp_adds, stamp_breaks = stamp_against(stamps, pinned_stamp())
    if records and facts:
        findings += kind_findings(seen_adds + stamp_adds, seen_breaks + stamp_breaks, records,
                                  declared_statements())
    if not records:
        findings += [f'{line}, which the baselines do not record, and no pending record declares '
                     'change = "break"' for line in stamp_breaks]
        findings += [f'{line}, which the baselines do not record, and no pending record declares '
                     'change = "addition"' for line in stamp_adds]
    if facts:
        findings += cxx_findings(every, facts, deferred)
        findings += rule_lines(facts)
    if BASELINES.is_dir():
        findings += [f"{p.name}: a baseline of no arm and target this gate holds"
                     for p in sorted(BASELINES.glob("*.json")) if p.name not in expected]
    for line in deferred:
        print(f"capi_abi_baseline_gate: DEFERRED {line} (not a pass)")
    for line in findings:
        print(f"capi_abi_baseline_gate: FAIL {line}")
    if prefixed:
        print(f"capi_abi_baseline_gate: {prefixed} baseline(s) hold the names of {', '.join(PREFIXED.prefixes)} alone "
              "until the next filing writes them: another name the headers lose is not judged")
    if findings:
        return 1
    print(f"capi_abi_baseline_gate: PASS ABI major {major} revision {rev}, "
          f"{len(expected)} baseline(s), {len(deferred)} deferred")
    return 0


# ---------------------------------------------------------------------------------------------
# The capability macros alone (section Declared changes, --macros)

# The capability macros zenoh-pico's template defines with no value (its `#cmakedefine`): on, the header
# defines the name and says nothing more, and off it does not define it. The selftest reads the template.
VALUELESS_MACROS = frozenset({"Z_FEATURE_UNSTABLE_API"})
# The fact of a macro defined with no value (spelled_facts).
VALUELESS = "text "


def stated_macros(decl: dict, features: Iterable[str], platform: str) -> dict[str, str | None]:
    """Each capability macro the declaration answers, as the probe would read it from the header of the
    build of 'features' on 'platform' (`wz_config.pico_config_header`), None where that header defines
    none: read without zenoh-pico's template, whose checkout a clone that only lands has not. A switch
    zenoh-pico alone answers is not among them."""
    import wz_config

    enabled = wz_config.enabled_features(
        wz_config.manifest_features(wz_config.MANIFESTS["pico"]), list(features))
    states = wz_config.pico_switch_values(decl, enabled, platform)
    states.update(dict.fromkeys(wz_config.header_unstated_switches(decl), 0))
    states.update({wz_config.wz_feature_macro(cid): int(cid in enabled)
                   for cid in wz_config.wz_own_header_features(decl, platform)})
    return {name: (VALUELESS if on else None) if name in VALUELESS_MACROS else f"= {on}"
            for name, on in states.items()}


def macro_changes(recorded: dict[str, str], stated: dict[str, str | None]) -> tuple[list[str], list[str]]:
    """classify over the capability macros alone, from a baseline's macros to the ones an arm states.
    A Z_FEATURE_* name of one side alone is left to the headers, but a valueless one, which is off by
    not being there: the template decides which switches are there, and 'stated' names each the
    declaration answers."""
    def held(name: str) -> bool:
        return (name.startswith(CAPABILITY_STATEMENTS[0]) or name in VALUELESS_MACROS
                or name in recorded and name in stated)

    return classify({"macros": {name: fact for name, fact in recorded.items() if held(name)}},
                    {"macros": {name: fact for name, fact in stated.items() if fact is not None and held(name)}},
                    set())


# A line of --macros, after FAIL_PREFIX: the baseline, what changed, and the capabilities that state the
# macro, which a record names.
MACRO_LINE_RE = re.compile(r"(?P<file>\S+\.json): (?P<change>.*?)(?: \[(?P<by>[^\]]*)\])?")


def macro_findings() -> list[str]:
    """Each change of a capability macro an arm of this tree states otherwise than its baseline that no
    pending record declares, one a baseline, over every arm and target with a baseline
    (MACRO_LINE_RE)."""
    import wz_config

    decl = wz_config.load_decl()
    said, records = statements(decl), declared()
    kinds = {record["change"] for record in records}
    out = []
    for name, build in arm_builds(decl):
        on = set(build["features"]) & set(decl["caps"])
        for target in TARGETS:
            path = baseline_path(name, target)
            base = load(path)
            if base is None:
                if held_on(on, target, decl)[0] and not kinds & {"addition", "break"}:
                    out.append(f"{path.name}: an arm with no baseline")
                continue
            adds, breaks = macro_changes(
                base["macros"], stated_macros(decl, build["features"], platform_of(decl, target)))
            for line in [*(a for a in adds if undeclared([a], [], kinds) or unnamed_turn_ons([a], records, said)),
                         *(b for b in breaks if undeclared([], [b], kinds))]:
                by = ", ".join(sorted(said.states.get(line.split()[1].rstrip(":"), ())))
                out.append(f"{path.name}: {line}" + (f" [{by}]" if by else ""))
    return out


def macro_summary(lines: list[str]) -> list[str]:
    """'lines' of --macros as a person reads them: one a change, with how many baselines record the
    macro otherwise, the first of them and the capability whose record would declare it."""
    groups: dict[tuple[str, str], list[str]] = {}
    for line in lines:
        found = MACRO_LINE_RE.fullmatch(line)
        groups.setdefault((found["change"], found["by"] or "") if found else (line, ""), []).append(
            found["file"] if found else "")
    return [change if not files[0] else
            f"{change} in {len(files)} baseline(s), the first {files[0]}"
            + (f": the capability {' or '.join(by.split(', '))}" if by else "") + ", which no pending record declares"
            for (change, by), files in groups.items()]


FAIL_PREFIX = "capi_abi_baseline_gate: FAIL "


def cmd_macros() -> int:
    no_arms = interpreter()
    if no_arms:
        print(f"capi_abi_baseline_gate: the capability macros were not judged: {no_arms}")
        return 2
    findings = macro_findings()
    for line in findings:
        print(f"{FAIL_PREFIX}{line}")
    if findings:
        return 1
    print("capi_abi_baseline_gate: PASS the capability macros every arm states are its baselines' or a "
          "pending record's")
    return 0


# What decides a capability macro's value or which record declares it: an item that moves none of it
# brings no finding.
MACRO_READS = ("configs", ":(glob)deploy/Kconfig*", "deploy/wz-config.toml",
               "crates/wz-capi-pico/Cargo.toml", "docs/abi",
               "scripts/lib/decl_toml.py", "scripts/lib/wz_config.py", "scripts/lib/pico_windows_package.py")
# The files of a commit --macros runs on: those the resolution of a profile and the reading of a
# record open, and the modules that make them. A file it lacks ends --macros without a finding,
# which says it did not judge and is no pass; the process arms of the selftest run it on exactly this.
# Each single file is named whole: the planner of the lanes reads a path out of this text, and the
# half of one an alternation leaves (`deploy/`) is a directory to it, the test records under it too.
MACRO_TREE_FILES = ("bx.toml", "deploy/wz-config.toml",
                    "crates/wz-capi-pico/src/lib.rs",
                    "crates/wz-capi-c/src/lib.rs", "crates/wz-capi-c/include/wz_capi_c.h",
                    "crates/wz-zenoh/DEFAULT_CONFIG.json5", "scripts/requirements-kconfig.txt")
MACRO_TREE_RE = re.compile("|".join([
    *(re.escape(name) for name in MACRO_TREE_FILES),
    r"deploy/Kconfig[^/]*", r"configs/.+", r"docs/abi/.+", r"(?:.+/)?Cargo\.toml",
    r"scripts/lib/[^/]+\.(?:py|toml)"]))


def macros_at(rev: str, repository: pathlib.Path = ROOT) -> tuple[int, list[str]]:
    """What --macros says of the commit 'rev' of 'repository', run by its own copy of this gate on its
    own files: the exit status and the lines, 2 where it did not judge."""
    import wz_config

    names = subprocess.run(["git", "ls-tree", "-r", "-z", "--name-only", rev], cwd=repository,
                           capture_output=True, text=True)
    if names.returncode != 0:
        return 2, [names.stderr.strip()]
    paths = [path for path in names.stdout.split("\0") if MACRO_TREE_RE.fullmatch(path)]
    with tempfile.TemporaryDirectory(prefix="wz-abi-macros-") as tmp, tempfile.TemporaryFile() as refused:
        # From one program to the other: the records of the ABI grow with every landing.
        with subprocess.Popen(["git", "archive", "--format=tar", rev, "--", *paths], cwd=repository,
                              stdout=subprocess.PIPE, stderr=refused) as packing:
            unpacked = subprocess.run(["tar", "-xf", "-", "-C", tmp], stdin=packing.stdout)
        if packing.returncode != 0:
            refused.seek(0)
            return 2, [refused.read().decode("utf-8", "replace").strip()]
        unpacked.check_returncode()
        # Cargo reads the features of a workspace whose targets are there, and not what they hold.
        for path in (path for path in names.stdout.split("\0") if path.endswith(".rs")):
            source = pathlib.Path(tmp, path)
            if not source.exists():
                source.parent.mkdir(parents=True, exist_ok=True)
                source.touch()
        gate = pathlib.Path(tmp) / pathlib.Path(__file__).resolve().relative_to(ROOT)
        # The declaration is judged by its own gates, over the whole workspace, which is not here.
        done = subprocess.run([sys.executable, "-I", "-B", str(gate), "--macros"], cwd=tmp,
                              env={**{name: value for name, value in os.environ.items()
                                      if not name.startswith("GIT_")}, wz_config.UNJUDGED_ENV: "1"},
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    lines = done.stdout.strip().splitlines()
    judged = done.returncode == 0 or any(line.startswith(FAIL_PREFIX) for line in lines)
    return (done.returncode if judged else 2), lines


def cmd_macros_added(base: str, head: str) -> int:
    """--macros of the commit 'head' less what the commit 'base' already has."""
    moved = subprocess.run(["git", "diff", "--name-only", base, head, "--", *MACRO_READS], cwd=ROOT,
                           capture_output=True, text=True)
    if moved.returncode != 0:
        print(f"capi_abi_baseline_gate: the capability macros were not judged: {moved.stderr.strip()}")
        return 2
    if not moved.stdout.strip():
        print("capi_abi_baseline_gate: PASS nothing that decides a capability macro moved")
        return 0
    status, lines = macros_at(head)
    if status != 1:
        print("\n".join(lines[-4:]))
        return status
    # Asked only now: a base that has the finding too is the base's to repay, not this change's. One
    # whose gate has no --macros answers 2, and then every finding is this change's.
    _, before = macros_at(base)
    added = [line for line in lines if line.startswith(FAIL_PREFIX) and line not in before]
    if not added:
        print(f"capi_abi_baseline_gate: PASS {head[:12]} adds no finding to {base[:12]}'s")
        return 0
    for line in macro_summary([line.removeprefix(FAIL_PREFIX) for line in added]):
        print(f"{FAIL_PREFIX}{line}")
    print("  to land it: add docs/abi/pending/<name>.toml to the change: an addition that names each capability "
          "a profile turns on in turns_on, or a break, with its reason and approver, for one turned off "
          "(scripts/lib/abi_register.py, section A pending record)")
    return 1


def cxx_findings(every: list, facts: dict, deferred: list[str]) -> list[str]:
    """The C++ linkage findings of every arm held on CXX_TARGET, over the functions its C probe
    accepted there; an arm not held there leaves its linkage unread, which is said in 'deferred'."""
    held = {arm: spec for arm, spec, target, _, _ in every if (arm, target) in facts}
    jobs = [(arm, spec["headers"][CXX_TARGET], sorted(facts[(arm, CXX_TARGET)]["functions"]))
            for arm, spec in held.items() if (arm, CXX_TARGET) in facts]
    deferred += [f"{arm}: C++ linkage unread, the arm is not held on {CXX_TARGET}"
                 for arm in sorted(held) if (arm, CXX_TARGET) not in facts]
    found = []
    for arm, lines in linkage_all(jobs).items():
        found += [f"{arm} as C++ on {CXX_TARGET}: {line}" for line in lines[:20]]
        if len(lines) > 20:
            found.append(f"{arm} as C++ on {CXX_TARGET}: {len(lines) - 20} more finding(s)")
    if jobs and not found:
        print(f"capi_abi_baseline_gate: C++ linkage of {len(jobs)} arm(s) on {CXX_TARGET}: every "
              "public function links by its C name")
    return found


def restated(doc: dict, revision: int, reason: str) -> dict | None:
    """'doc' with 'reason' as the reason of each of its changes of 'revision' that states one (a
    change --write itself states the reason of is none), or None when it records no such change."""
    changes = doc.get("changes", [])
    at = [i for i, change in enumerate(changes)
          if change.get("revision") == revision and change.get("reason") not in OWN_REASONS]
    if not at:
        return None
    return dict(doc, changes=[dict(change, reason=reason) if i in at else change
                              for i, change in enumerate(changes)])


def cmd_restate(revision: int, reason: str) -> int:
    if not reason.strip():
        print("capi_abi_baseline_gate: NOT WRITTEN --restate needs a reason")
        return 1
    written = 0
    for path in sorted(BASELINES.glob("*.json")):
        doc = restated(load(path) or {}, revision, reason)
        if doc is not None:
            path.write_text(json.dumps(doc, indent=1) + "\n", encoding="utf-8")
            written += 1
    if not written:
        print(f"capi_abi_baseline_gate: NOT WRITTEN no baseline records a change of revision {revision}")
        return 1
    print(f"capi_abi_baseline_gate: restated revision {revision} in {written} baseline(s)")
    return 0


MODEL_FORMAT = "wz-capi-abi-model"
# The keys of a model, in the order --extract writes them: the population it was read from, then
# the kinds a baseline holds, in FORMAT_VERSION's notation.
MODEL_KEYS = ("format", "version", "population", "target", "prefixes", "macro_prefixes", *KINDS)


def model_document(population: Population, facts: dict) -> dict:
    """A model as --extract writes it: the keys of MODEL_KEYS, in that order."""
    return {"format": MODEL_FORMAT, "version": FORMAT_VERSION, "population": population.name,
            "target": population.target, "prefixes": list(population.prefixes),
            "macro_prefixes": list(population.macro_prefixes), **current(facts)}


def cmd_extract(population_path: pathlib.Path, out: pathlib.Path) -> int:
    """Writes the model of the population file at 'population_path' to 'out'. Without the pinned
    compiler nothing is written: a model read by another compiler is not the same reading."""
    population = population_file(population_path)
    why_not = compiler()
    if why_not:
        raise Refusal(f"no model of {population.name} extracted: {why_not}")
    doc = model_document(population, extract(population))
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(doc, indent=1) + "\n", encoding="utf-8")
    print(f"capi_abi_baseline_gate: extracted {population.name} on {population.target}: "
          + ", ".join(f"{len(doc[kind])} {kind}" for kind in KINDS) + f", to {out}")
    return 0


DIFF_FORMAT = "wz-capi-abi-diff"
DIFF_VERSION = 1
# The keys of a comparison, in the order --compare writes them (design section 11).
DIFF_KEYS = ("format", "version", "a", "b", "open_enums", "same", "differences")


def comparable(doc: object, label: str) -> dict:
    """'doc' (read from 'label') when it is a reading --compare compares: a model or a baseline,
    in FORMAT_VERSION's notation, each kind a map of names to spellings. Anything else is refused,
    a baseline of format 1 too: its spelling is another notation (design section 8), so every
    pointer it holds would read as a change."""
    if not isinstance(doc, dict):
        raise Refusal(f"{label}: not a JSON object")
    if doc.get("format") not in (FORMAT, MODEL_FORMAT):
        raise Refusal(f"{label}: format {doc.get('format')!r} is neither a model ({MODEL_FORMAT}) "
                      f"nor a baseline ({FORMAT})")
    if doc.get("version") != FORMAT_VERSION:
        raise Refusal(f"{label}: version {doc.get('version')!r}, not {FORMAT_VERSION}: its facts are "
                      "spelled in another notation; rewrite it before comparing")
    for kind in KINDS:
        # A model written before variables were read states none.
        facts = doc.get(kind, {} if kind == "variables" else None)
        if not isinstance(facts, dict) or not all(isinstance(v, str) for v in facts.values()):
            raise Refusal(f"{label}: its {kind} is no map of names to spellings")
    opened = doc.get("open_enums", [])
    if not isinstance(opened, list) or not all(isinstance(e, str) for e in opened):
        raise Refusal(f"{label}: its open_enums is no list of names")
    return doc


def compare_documents(a: dict, b: dict, a_label: str, b_label: str) -> dict:
    """The comparison --compare writes of the readings 'a' and 'b' (comparable): each difference
    of their kinds (differences), judged with the enums 'a' declares open, as --write judges a
    baseline's change. Readings of two targets are refused: a spelling is one data model's."""
    if a.get("target") and b.get("target") and a["target"] != b["target"]:
        raise Refusal(f"{a_label} is read for {a['target']} and {b_label} for {b['target']}: a "
                      "spelling is one target's, so they do not compare")
    opened = sorted(a.get("open_enums", []))
    both = [kind for kind in KINDS if kind in a and kind in b]
    found = differences({kind: a[kind] for kind in both}, {kind: b[kind] for kind in both}, set(opened))

    def side(doc: dict, label: str) -> dict:
        return {"file": label, "format": doc["format"], "population": doc.get("population"),
                "target": doc.get("target")}

    return {"format": DIFF_FORMAT, "version": DIFF_VERSION, "a": side(a, a_label),
            "b": side(b, b_label), "open_enums": opened, "same": not found, "differences": found}


def cmd_compare(a_path: pathlib.Path, b_path: pathlib.Path, out: pathlib.Path | None) -> int:
    """Writes the comparison of the readings at 'a_path' and 'b_path' to 'out', or to stdout
    alone. Exit 0 whenever they were compared, the same or not: "same" says which."""
    def read(path: pathlib.Path) -> dict:
        try:
            doc = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as err:
            raise Refusal(f"{path}: not read: {err}") from err
        return comparable(doc, str(path))

    diff = compare_documents(read(a_path), read(b_path), str(a_path), str(b_path))
    text = json.dumps(diff, indent=1) + "\n"
    if out is None:
        sys.stdout.write(text)
        return 0
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(text, encoding="utf-8")
    breaks = sum(d["class"] == "break" for d in diff["differences"])
    said = ("the same" if diff["same"] else
            f"{len(diff['differences'])} difference(s), {breaks} break(s)")
    print(f"capi_abi_baseline_gate: compared {a_path} with {b_path}: {said}, to {out}")
    return 0


def cmd_write(reason: str | None) -> int:
    major, rev, released = source_version()
    BASELINES.mkdir(parents=True, exist_ok=True)
    refusals, written = [], 0
    why_not = compiler()
    every = pairs()
    facts = {} if why_not else probe_all([(arm, spec, target)
                                          for arm, spec, target, held, _ in every if held], recorded=True)
    again = sum(PREFIXED_ALONE not in read for read in facts.values())
    print(f"capi_abi_baseline_gate: {again} of {len(facts)} program(s) are the ones the baselines were read of: "
          "their macros alone are read")
    pinned = pinned_stamp()
    recorded: dict[pathlib.Path, dict | None] = {}
    if facts:
        seen_adds: list[str] = []
        seen_breaks: list[str] = []
        for (arm, target), read in sorted(facts.items()):
            path = baseline_path(arm, target)
            old = load(path)
            if old is not None:
                recorded[path] = recorded_stamp(old, lambda path=path: pinned_when_written(path))
                adds, breaks = classify(old, as_held(old, read), set(old.get("open_enums", [])))
                seen_adds += [f"{path.name}: {line}" for line in adds]
                seen_breaks += [f"{path.name}: {line}" for line in breaks]
        stamp_adds, stamp_breaks = stamp_against(recorded.values(), pinned)
        undeclared = kind_findings(seen_adds + stamp_adds, seen_breaks + stamp_breaks, declared(),
                                   declared_statements())
        for line in undeclared:
            print(f"capi_abi_baseline_gate: NOT WRITTEN {line}")
        if undeclared:
            return 1
    for arm, spec, target, held, why_held in every:
        if not held:
            if held is None:
                print(f"capi_abi_baseline_gate: not written for {arm} on {target}: {why_held}")
            continue
        if why_not:
            refusals.append(f"{arm} on {target}: {why_not}")
            continue
        path = baseline_path(arm, target)
        doc, why = judge_write(load(path), facts[(arm, target)], major, rev, reason,
                               guard_prover(spec["headers"][target], target, None), released=released,
                               stamp=pinned, recorded=recorded.get(path))
        if why:
            refusals += [f"{path.name}: {w}" for w in why]
            continue
        path.write_text(json.dumps(doc, indent=1) + "\n", encoding="utf-8")
        written += 1
    for line in refusals:
        print(f"capi_abi_baseline_gate: NOT WRITTEN {line}")
    print(f"capi_abi_baseline_gate: wrote {written} baseline(s)")
    return 1 if refusals else 0


# ---------------------------------------------------------------------------------------------
# What a filing reads (section The landing's action)

#: The action of bx.toml that files a revision, the script it runs and the program that script starts.
FILING_ACTION = "abi-file"
FILING_SCRIPT = "scripts/abi-file.sh"
FILING_PROGRAM = "scripts/lib/capi_abi_baseline_gate.py"


def filing_reads() -> int:
    """Read what a filing reads of the tree whatever records it holds, all but the headers it hands the
    compiler (EXT_INCLUDE and PICO_INCLUDE), and print each module that read it: what filing_findings runs
    under an audit of what it opens."""
    import abi_register

    refused = interpreter()
    if refused:
        raise Refusal(refused)
    read = abi_register.read_fs(ROOT)
    try:
        abi_register.pending_records(read, abi_register.pending_fs(ROOT), abi_register._trees(read))
    except abi_register.Refusal as err:
        raise Refusal(str(err)) from None
    for path in sorted({path for family in abi_register.FAMILIES
                        for path in abi_register.told_documents_fs(ROOT, family)}):
        read(pathlib.Path(path))
    source_version()
    for arm, _, target, held, _ in pairs():
        if held:
            load(baseline_path(arm, target))
    declared()
    declared_statements()
    pinned_stamp()
    for module in list(sys.modules.values()):
        source = getattr(module, "__file__", None)
        if source and ROOT in (path := pathlib.Path(source).resolve()).parents:
            print(path.relative_to(ROOT).as_posix())
    return 0


def input_findings(reads: set[str], started: set[str], inputs: list[str],
                   written: dict[str, list[str]] | None = None) -> list[str]:
    """What the inputs of FILING_ACTION and what a filing 'reads' differ in: a path no input names, at
    which bx refuses the run and the landing returns its item; an input that names nothing read, which
    runs the action again for a change that changes nothing; and one that meets what another action has
    'written', by its name, and no filing reads, for which bx runs that action first. A program it
    'started' reads what is not seen."""
    from bx_patterns import covers, may_overlap

    at = f"bx.toml [actions.{FILING_ACTION}] inputs"
    missing = sorted(path for path in reads if not any(covers(i, path) for i in inputs))
    idle = sorted(i for i in inputs if not any(covers(i, path) for path in reads))
    return [f"a filing starts {name}, and what that reads of the tree is not seen" for name in sorted(started)] + [
        f"{at}: {path!r} is read by a filing and no input names it" for path in missing] + [
        f"{at}: {i!r} names nothing a filing reads" for i in idle] + [
        f"{at}: {i!r} meets {out!r}, which {name} writes and no filing reads, and bx runs {name} first for it"
        for i in inputs for name, outputs in sorted((written or {}).items()) for out in outputs
        if may_overlap(i, out) and not any(covers(out, path) for path in reads)]


def filing_python() -> pathlib.Path:
    """The interpreter FILING_SCRIPT files with: that of the pinned kconfiglib in bx's tool store."""
    import wz_config

    prefix = wz_config.kconfig_tool_prefix()
    if prefix is None:
        raise Refusal("bx.toml declares no kconfiglib, which the filing runs with")
    return prefix / "bin" / "python"


def filing_findings() -> list[str]:
    """input_findings of this checkout, the reads those of FILING_PROGRAM run under the audit of
    changed_gate_selftests.py, of the script that starts it and of the compiler."""
    import changed_gate_selftests as audit
    import tool_memory
    import wz_config

    python = filing_python()
    if not python.is_file():
        return [f"what a filing reads could not be read: {python} is absent, the pinned Kconfig interpreter "
                f"{FILING_SCRIPT} files with (scripts/provision-kconfiglib.sh)"]
    tree = audit.checkout_at(ROOT)
    # As bx runs the action: with the filing's own interpreter, since another finds kconfiglib through bx.toml, and
    # with the action's name, by which a tool holds itself to no budget and reads no table of them.
    status, reads, started, said = audit.audit_arm(tree, FILING_PROGRAM, "--filing-reads", str(python),
                                                   {tool_memory.ACTION_ENV: FILING_ACTION}, looks=True)
    if status != 0:
        return [f"what a filing reads could not be read: {said.strip()[-400:]}"]
    script = "\n".join(line for line in (ROOT / FILING_SCRIPT).read_text(encoding="utf-8").splitlines()
                       if not line.lstrip().startswith("#"))
    headers = EXT_INCLUDE.relative_to(ROOT).as_posix() + "/"
    held = {line for line in said.splitlines() if line in tree.oids}
    held |= {FILING_SCRIPT, *(word for word in re.findall(r"scripts/[\w./-]+", script) if word in tree.oids)}
    held |= {path for path in tree.oids if path.startswith(headers)}
    # A submodule is one entry of the tree: what is read below it is named below it.
    reads = {f"{path}/." if path in tree.gitlinks else path for path in reads | held}
    actions = wz_config.read_decl_toml((ROOT / "bx.toml").read_text(encoding="utf-8"))["actions"]
    written = {name: action.get("outputs") or [] for name, action in actions.items() if name != FILING_ACTION}
    return input_findings(reads, started, actions[FILING_ACTION]["inputs"], written)


# ---------------------------------------------------------------------------------------------
# A profile kept outside this tree (the section of that name)

@dataclasses.dataclass(frozen=True)
class KeptArguments:
    """What --check or --write of a profile kept outside this tree is asked: the profile's file, the
    directory of its baselines, the targets named (none: every one it is held on) and the reason."""
    writes: bool
    profile: pathlib.Path
    directory: pathlib.Path
    targets: tuple[str, ...]
    reason: str | None


def kept_arguments(args: list[str]) -> KeptArguments | None:
    """The arguments of a profile kept outside this tree, or None for words this mode does not take:
    another option, one without its value, one given twice but --target, and --reason beside --check,
    which records nothing."""
    values: dict[str, list[str]] = {"--profile-file": [], "--baselines": [], "--target": [], "--reason": []}
    rest = args[1:]
    if args[:1] not in (["--check"], ["--write"]) or len(rest) % 2 or any(o not in values for o in rest[::2]):
        return None
    for option, value in zip(rest[::2], rest[1::2]):
        values[option].append(value)
    writes = args[0] == "--write"
    if (len(values["--profile-file"]) != 1 or len(values["--baselines"]) != 1
            or len(values["--reason"]) > (1 if writes else 0)):
        return None
    return KeptArguments(writes, pathlib.Path(values["--profile-file"][0]), pathlib.Path(values["--baselines"][0]),
                         tuple(dict.fromkeys(values["--target"])), (values["--reason"] or [None])[0])


def kept_directory_refusal(directory: pathlib.Path) -> str | None:
    """Why 'directory' holds no baselines of a profile kept outside this tree, or None: it lies in this
    checkout where git does not ignore it, so a commit of the core could take another repository's."""
    place = directory.resolve()
    if place != ROOT and ROOT not in place.parents:
        return None
    done = subprocess.run(["git", "check-ignore", "-q", "--", str(place / "baseline.json")], cwd=ROOT,
                          capture_output=True)
    if done.returncode == 0:
        return None
    return (f"{directory} is a directory of this checkout that git does not ignore: the baselines of a profile "
            "kept outside this tree are kept with it, by the repository that builds its library")


def kept_targets(on: set[str], asked: tuple[str, ...], held: Callable = held_on) -> list[str]:
    """The targets a profile with the capabilities 'on' is held on, of 'asked', or of every one when
    none is asked, where one it is not held on is named and left out. One asked that is no target, or
    that it is not held on, is refused, and so is a profile held on none."""
    unknown = [target for target in asked if target not in TARGETS]
    if unknown:
        raise Refusal(f"{unknown[0]!r} is no target ({', '.join(TARGETS)})")
    out = []
    for target in asked or TARGETS:
        is_held, why = held(on, target)
        if is_held:
            out.append(target)
        elif asked:
            raise Refusal(f"the profile is not held on {target}: {why}")
        else:
            print(f"capi_abi_baseline_gate: not held on {target}: {why}")
    if not out:
        raise Refusal("the profile is held on no target, so nothing was read")
    return out


def kept_baseline(path: pathlib.Path) -> dict | None:
    """The baseline its keeper holds at 'path', None when there is none; a file that is no baseline in
    this format is refused, so nothing is written over it or judged by it."""
    try:
        doc = load(path)
    except ValueError as err:
        raise Refusal(f"{path}: no baseline read: {err}") from err
    if doc is not None and (not isinstance(doc, dict) or doc.get("format") != FORMAT
                            or doc.get("version") != FORMAT_VERSION or not isinstance(doc.get("revision"), int)):
        raise Refusal(f"{path} is no baseline of format {FORMAT_VERSION}")
    return doc


def judge_kept(old: dict | None, facts: dict, major: int, rev: int,
               reason: str | None) -> tuple[dict, list[str]]:
    """The baseline --write makes of a profile kept outside this tree from 'facts', read at the core's
    'major' and 'rev' over the one its keeper holds ('old'), and what refuses it: a break, or an older
    core than 'old' records, with no reason."""
    if old is None:
        return document(major, rev, sorted(OPEN_ENUMS), [], facts), []
    _, breaks = classify(old, as_held(old, facts), set(old.get("open_enums", [])))
    was = (major_of(old), old["revision"])
    refusals = []
    if breaks and not reason:
        refusals.append(f"{len(breaks)} break(s) need --reason; first: {breaks[0]}")
    if (major, rev) < was and not reason:
        refusals.append(f"the core read is of major {major} revision {rev}, older than the {was[0]} and {was[1]} "
                        "the baseline records: --reason says why its surface goes back")
    changes = list(old.get("changes", []))
    if old.get(NAMES) != DECLARED:
        changes.append({"revision": rev, "reason": NAMES_CHANGE})
    if breaks or (major, rev) < was:
        changes.append({"major": major, "revision": rev, "reason": reason, "breaks": breaks})
    return document(major, rev, sorted(set(old.get("open_enums", [])) | OPEN_ENUMS), changes, facts), refusals


def kept_findings(text: str, base: dict, facts: dict, major: int, rev: int) -> list[str]:
    """What tells the baseline 'base', whose file holds 'text', from the one --write would leave of
    'facts' at the core's 'major' and 'rev': its numbers, each addition and break, and else its bytes, but
    the digest under READ_FROM: that says what --write may take again without reading it, moves with this
    file's own bytes, and is no fact of the surface."""
    adds, breaks = classify(base, as_held(base, facts), set(base.get("open_enums", [])))
    found = (document_findings(base, major, rev) + [f"break: {line}" for line in breaks]
             + [f"addition: {line}" for line in adds])
    left = {**judge_kept(base, facts, major, rev, None)[0], READ_FROM: base.get(READ_FROM)}
    if not found and text != json.dumps(left, indent=1) + "\n":
        found = ["not the bytes --write writes of it: rewrite it with --write"]
    return found


def cmd_kept(asked: KeptArguments, read: Callable, linked: Callable) -> int:
    """--check or --write of the profile 'asked' names, kept outside this tree. 'read' reads the facts
    of its arm (probe_all) and 'linked' its C++ linkage (cxx_findings), as the core's arms are read."""
    import pico_windows_package as pk
    import wz_config

    refused = kept_directory_refusal(asked.directory) or interpreter() or compiler()
    if refused:
        raise Refusal(f"{asked.profile.name} is not judged: {refused}")
    decl = wz_config.load_decl()
    try:
        build = pk.resolve_profile_file(decl, asked.profile, ext=False)
    except pk.Refusal as err:
        raise Refusal(f"the profile file does not resolve: {err}") from err
    name, arm = build["profile"], arm_of(decl, build)
    targets = kept_targets(arm["on"], asked.targets)
    major, rev, _ = source_version()
    paths = {target: baseline_path(name, target, asked.directory) for target in targets}
    bases = {target: kept_baseline(path) for target, path in paths.items()}
    if asked.writes:
        facts = read([(name, arm, target) for target in targets])
        made = {target: judge_kept(bases[target], facts[(name, target)], major, rev, asked.reason)
                for target in targets}
        refusals = [f"{paths[target].name}: {why}" for target, (_, whys) in made.items() for why in whys]
        for line in refusals:
            print(f"capi_abi_baseline_gate: NOT WRITTEN {line}")
        if refusals:
            return 1
        asked.directory.mkdir(parents=True, exist_ok=True)
        for target, (doc, _) in made.items():
            paths[target].write_text(json.dumps(doc, indent=1) + "\n", encoding="utf-8", newline="\n")
        print(f"capi_abi_baseline_gate: wrote {len(made)} baseline(s) of {name} on {', '.join(targets)}, "
              f"ABI major {major} revision {rev}, to {asked.directory}")
        return 0
    # The C++ linkage of the arm is read on one target, whichever are held (CXX_TARGET).
    probed = targets + [t for t in (CXX_TARGET,) if t not in targets and held_on(arm["on"], t)[0]]
    facts = read([(name, arm, target) for target in probed])
    findings, deferred = [], []
    for target, path in paths.items():
        base = bases[target]
        if base is None:
            findings.append(f"{path}: no baseline of {name} on {target}: --write writes it")
            continue
        findings += [f"{path.name}: {line}" for line in kept_findings(
            path.read_text(encoding="utf-8"), base, facts[(name, target)], major, rev)]
    findings += linked([(name, arm, target, True, "") for target in probed], facts, deferred)
    findings += rule_lines({key: fact for key, fact in facts.items() if key[1] in paths})
    unasked = sorted(p.name for p in asked.directory.glob(baseline_path(name, "*").name)
                     if p not in paths.values())
    for line in [*deferred, *(f"{file}: its target was not asked" for file in unasked)]:
        print(f"capi_abi_baseline_gate: NOT JUDGED {line}")
    for line in findings:
        print(f"capi_abi_baseline_gate: FAIL {line}")
    if findings:
        return 1
    print(f"capi_abi_baseline_gate: PASS {name} on {', '.join(targets)}, ABI major {major} revision {rev}, "
          f"as {asked.directory} holds it")
    return 0


# ---------------------------------------------------------------------------------------------
# Selftest

SELFTEST_INCLUDES = """
#include <stddef.h>
#include <stdint.h>
"""
SELFTEST_DECLS = """typedef struct z_sized_t { size_t struct_size; int32_t a; } z_sized_t;
typedef struct z_plain_t { int32_t a; int32_t b; } z_plain_t;
typedef enum z_open_e { Z_OPEN_A = 0, Z_OPEN_B = 1 } z_open_e;
typedef enum z_closed_e { Z_CLOSED_A = 0 } z_closed_e;
#define Z_LIMIT 16
#define Z_NAME "name"
#define ZEXT_INTERFACE_MAJOR 1
#define ZEXT_INTERFACE_MINOR 3
#define ZEXT_ABI_MAJOR 1
#define ZEXT_ABI_REVISION 2
int z_take(const z_sized_t *in, z_plain_t out);
"""
SELFTEST_HEADER = SELFTEST_INCLUDES + SELFTEST_DECLS
# Prototypes whose qualifiers C writes after a star, as the package headers declare two of them,
# and an anonymous struct named by its typedef alone.
SELFTEST_SPELLING = SELFTEST_INCLUDES + """const char *z_time_now_as_str(char *const buf, unsigned long buflen);
int zext_config_key_ids(void *config, const uint16_t *ids, const char *const *keys, size_t count);
typedef struct { int32_t a; } z_anon_t;
int z_anon_take(z_anon_t in);
typedef struct z_named_t { int32_t a; } z_named_t;
int z_named_take(z_named_t in);
typedef struct z_array_t { uint8_t id[16]; uint8_t grid[2][3]; } z_array_t;
int z_array_take(z_array_t in);
#define ZEXT_ALL_ONES UINT64_MAX
"""
# Declarations a package header makes whose first token a macro of another file writes: stdbool.h's
# bool, and a package macro that pastes the declared name. Through SELFTEST_OUTSIDE, outside.h in
# an include directory outside the package tree: a declaration its macro writes in the package
# header, which is the package header's, and one outside.h makes itself, which is not.
SELFTEST_BOOL = SELFTEST_INCLUDES + """#include <stdbool.h>
#include "outside.h"
#define Z_DECLARE_CHECK(name) bool z_internal_##name##_check(const int32_t *obj);
bool z_flag(int32_t a);
Z_DECLARE_CHECK(thing)
Z_OUTSIDE_DECLARE(made)
int z_plain(void);
"""
SELFTEST_OUTSIDE = """#include <stdbool.h>
#include <stdint.h>
#define Z_OUTSIDE_DECLARE(name) int z_##name##_here(void);
bool z_outside(void);
"""
# Names of no prefix the core once kept, beside a reserved one of each kind: a function, one compiled into a
# program, a variable, a struct by its typedef, one by its tag and one only announced, and enums of a reserved
# name with a constant a program may write and with none. The header it includes guards itself.
SELFTEST_NAMED = SELFTEST_INCLUDES + """#include "other.h"
int z_old(void);
int ze_new(int32_t a);
int _z_own(void);
static inline int ze_copy(void) { return 1; }
extern const int32_t ZP_DATA;
extern const int32_t _z_data;
typedef struct ze_told_t { int32_t a; } ze_told_t;
struct ze_tag_t { int32_t a; };
struct ze_elsewhere_t;
typedef enum { _Z_OWN_A = 0, Z_SHOWN_B = 1 } _z_codes_t;
typedef enum { _Z_OWN_C = 0 } _z_hidden_t;
#define OTHER_LIMIT 3
#define _Z_OWN_LIMIT 4
"""
SELFTEST_NAMED_OTHER = """/* a comment */
#ifndef INCLUDE_OTHER_H
#define INCLUDE_OTHER_H
int other_door(void);
#endif
"""
# A door under a capability guard, one under a switch that is no capability, and one under none,
# for an erratum within a major. GATED_OFF and GATED_ON are the arm's config.h, turning the
# first off and on. A program's #if reads that macro, so it is in the population; an erratum keeps
# it, since its headers move a declaration under a guard and leave the arm as it was, and
# unguarded() gives the headers before the move.
SELFTEST_GUARDED = SELFTEST_INCLUDES + """int z_kept(int32_t a);
#if defined(ZEXT_FEATURE_GATED) && ZEXT_FEATURE_GATED == 1
int z_gated(int32_t a);
#endif
#if defined(Z_OTHER_SWITCH)
int z_other(int32_t a);
#endif
"""
GATED_ON = "#define ZEXT_FEATURE_GATED 1\n"
GATED_OFF = "#define ZEXT_FEATURE_GATED 0\n"
GATED_GUARD = "#if defined(ZEXT_FEATURE_GATED) && ZEXT_FEATURE_GATED == 1\n"


def unguarded(header: str) -> str:
    """'header' before its first ZEXT_FEATURE_GATED block was written: that block's #if and #endif
    taken away, its declarations kept."""
    head, rest = header.split(GATED_GUARD, 1)
    body, tail = rest.split("#endif\n", 1)
    return head + body + tail


# A guarded door holding by value types that nothing else holds: in SELFTEST_HELD a struct of no
# public name and a base type, which leave the population with it; in SELFTEST_HELD_PUBLIC a public
# struct declared under the same guard, which leaves with it as a public type's removal.
SELFTEST_HELD = SELFTEST_INCLUDES + """int z_kept(int32_t a);
typedef struct _wz_held_t { int32_t a; } _wz_held_t;
#if defined(ZEXT_FEATURE_GATED) && ZEXT_FEATURE_GATED == 1
int z_gated(_wz_held_t a, double b);
#endif
"""
SELFTEST_HELD_PUBLIC = SELFTEST_INCLUDES + """int z_kept(int32_t a);
#if defined(ZEXT_FEATURE_GATED) && ZEXT_FEATURE_GATED == 1
typedef struct z_held_t { int32_t a; } z_held_t;
int z_gated(z_held_t a);
#endif
"""


# The header rules on one package header, its capability on: a struct_size narrower than size_t or
# not first; implicit padding between members, at the end, between bit-fields and inside an
# anonymous member of zext_ structs, beside zext_ layouts with none and a padded struct of another
# prefix; a type and a constant under the capability's guard, beside a function, a capability
# statement and a function-like macro there; and error names a comment names, defined by a macro
# or an enumerator, or by nothing.
SELFTEST_RULES = SELFTEST_INCLUDES + """#define ZEXT_FEATURE_RULED 1
typedef struct zext_sized_t { size_t struct_size; uint32_t a; uint32_t b; } zext_sized_t;
typedef struct zext_narrow_t { uint32_t struct_size; uint32_t a; } zext_narrow_t;
typedef struct zext_late_t { uint64_t a; size_t struct_size; } zext_late_t;
typedef struct zext_hole_t { uint8_t a; uint32_t b; } zext_hole_t;
typedef struct zext_tail_t { uint32_t b; uint8_t a; } zext_tail_t;
typedef struct zext_filled_t { uint32_t b; uint8_t a; uint8_t reserved[3]; } zext_filled_t;
typedef struct zext_bits_t { uint32_t a : 3; uint32_t b : 5; uint8_t c; uint16_t d; } zext_bits_t;
typedef struct zext_bit_hole_t { uint32_t a : 3; uint32_t b : 4; uint8_t c; uint16_t d; } zext_bit_hole_t;
typedef struct zext_nested_t { uint32_t a; struct { uint8_t b; uint16_t c; } in; } zext_nested_t;
typedef struct zext_choice_t { uint8_t tag; union { uint8_t small; uint32_t large; } as; } zext_choice_t;
typedef struct z_hole_t { uint8_t a; uint32_t b; } z_hole_t;
typedef enum { Z_ERULED = -3 } z_ruled_result_t;
#define ZEXT_ERR_RULED (-90)
/* zext_ruled returns Z_ERULED, ZEXT_ERR_RULED or ZEXT_ERR_RULED_ABSENT, never Z_ERR_*. */
#if defined(ZEXT_FEATURE_RULED) && ZEXT_FEATURE_RULED == 1
typedef struct zext_guarded_t { uint32_t a; } zext_guarded_t;
#define ZEXT_GUARDED_LIMIT 4
#define ZEXT_HAS_RULED 1
#define zext_ruled_call(x) zext_ruled(x)
int zext_ruled(int32_t a);
#endif
"""


# A population of another library: its own prefixes (qx_, QX_), an entry header that includes one
# of its own and one of a directory searched after its roots, whose declarations are not the
# population's; a name of the core's prefixes, which this population does not keep; and a function
# a define of the population turns on.
SELFTEST_QX_ENTRY = """#ifndef INCLUDE_QX_H
#define INCLUDE_QX_H
#include <stddef.h>
#include <stdint.h>
#include "qx/detail.h"
#include "outside_qx.h"
#define QX_LIMIT 8
#define QX_NAME "qx"
#define qx_call(x) qx_take(x, QX_NAME)
typedef struct qx_point_t { int32_t x; int32_t y; } qx_point_t;
int qx_take(qx_point_t p, const char *name);
int z_take_other(void);
#define Z_OTHER_LIMIT 4
#if defined(QX_WITH_EXTRA)
int qx_extra(void);
#endif
#endif
"""
SELFTEST_QX_FILES = {
    "lib/include/qx.h": SELFTEST_QX_ENTRY,
    "lib/include/qx/detail.h": "typedef enum qx_mode_t { QX_MODE_A = 0, QX_MODE_B = 2 } qx_mode_t;\n"
                               "qx_mode_t qx_mode(void);\n",
    "dep/outside_qx.h": "int qx_outside(void);\n#define QX_OUTSIDE 1\n",
}
SELFTEST_QX = {"target": "x86_64-linux-gnu", "roots": ["lib/include"], "search": ["dep"],
               "entries": ["qx.h"], "prefixes": ["qx_"], "macro_prefixes": ["QX_"],
               "defines": ["QX_WITH_EXTRA"]}


def selftest_extract(root: pathlib.Path, spec: dict, stem: str) -> dict | None:
    """The model --extract writes for the population 'spec', written as root/<stem>.json beside
    SELFTEST_QX_FILES; None when it exits other than 0."""
    write_tree(root, {**SELFTEST_QX_FILES, f"{stem}.json": json.dumps(spec)})
    out = root / "models" / f"{stem}.json"
    if cmd_extract(root / f"{stem}.json", out) != 0:
        return None
    return json.loads(out.read_text(encoding="utf-8"))


def selftest_dies(struct_name: str | None) -> dict[int, dict]:
    """A struct at offset 1 and the typedef z_bytes_t that names it, as readelf's DIEs: with
    'struct_name' the struct carries that name, as a Windows target writes an anonymous one."""
    struct = {"tag": "DW_TAG_structure_type", "attrs": {"DW_AT_byte_size": "8"}, "children": [],
              "off": 1}
    if struct_name:
        struct["attrs"]["DW_AT_name"] = struct_name
    typedef = {"tag": "DW_TAG_typedef", "attrs": {"DW_AT_name": "z_bytes_t", "DW_AT_type": "<0x1>"},
               "children": [], "off": 2}
    return {1: struct, 2: typedef}


# The fixture's declarations as the package headers declare theirs for C++.
SELFTEST_LINKED = (SELFTEST_INCLUDES + '#ifdef __cplusplus\nextern "C" {\n#endif\n' + SELFTEST_DECLS
                   + "#ifdef __cplusplus\n}\n#endif\n")


def selftest_facts(header: str, outside: str | None = None,
                   included: dict[str, str] | None = None, recorded: dict | None = None) -> dict:
    """The facts of a fixture header; 'outside', when given, is outside.h in an include directory
    the probe does not hold as packaged, 'included' the package headers it includes, by their
    path beside it, and 'recorded' a baseline of an earlier reading of it."""
    with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as other:
        work = pathlib.Path(tmp)
        (work / "probe_head.c").write_text(header, encoding="utf-8")
        write_tree(work, included or {})
        flags = []
        if outside is not None:
            (pathlib.Path(other) / "outside.h").write_text(outside, encoding="utf-8")
            flags = [f"-I{other}"]
        return probe_in(work, TARGETS["x86_64-linux-gnu"]["flags"], flags, [str(work.resolve())],
                        recorded=recorded)


def selftest_digest(header: str, target: str) -> str:
    """The digest of a fixture header read from an include directory of its own, another at each call."""
    with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as tree:
        work, include = pathlib.Path(tmp), pathlib.Path(tree) / "include"
        write_tree(include, {"held.h": header})
        flags, dirs = stage(work, Population(name="fixture", target=target, roots=(include,), entries=("held.h",)))
        return unit_of(TARGETS[target]["flags"], flags, work, dirs, EVERY_NAME).digest


def selftest_prover(header: str, included: dict[str, str] | None = None):
    """The guard proof of a fixture header, preprocessed as it is: its own first lines are the
    arm's config.h. 'included' holds the headers it includes, by their path beside it."""
    def prove(names: list[str]) -> dict[str, str | None]:
        def preprocess(marked: dict[str, str]) -> str:
            with tempfile.TemporaryDirectory() as tmp:
                work = pathlib.Path(tmp)
                write_tree(work, marked)
                return preprocessed(work, TARGETS["x86_64-linux-gnu"]["flags"], [])
        return guard_proof({"probe_head.c": header, **(included or {})}, names, preprocess)
    return prove


def selftest_linkage_of(header: str, _functions: list[str]) -> list[str]:
    """`selftest_linkage` in the shape `linkage_all` calls `linkage` in."""
    return selftest_linkage(header)


def selftest_linkage(header: str) -> list[str]:
    """The C++ linkage findings of a fixture header, over the functions its C probe accepts."""
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        (work / "probe_head.c").write_text(header, encoding="utf-8")
        facts = probe_in(work, TARGETS[CXX_TARGET]["flags"], [], [str(work.resolve())])
        return linkage_in(work, [], sorted(facts["functions"]))


def synonym_arms(expect) -> None:
    """A spelling that moves between typedefs of one arithmetic type."""
    width = {"unsigned char": "base unsigned char size=1", "unsigned int": "base unsigned int size=4",
             "uint8_t": "typedef uint8_t = unsigned char", "uint32_t": "typedef uint32_t = unsigned int"}

    def surface(member: str, kind: str = "typedef zext_kind_t = uint8_t", tail: str = "",
                more: dict | None = None) -> dict:
        return {"functions": {"zext_put": f"int zext_put({member}, const {member} *)"},
                "types": {**width, "zext_kind_t": kind, **(more or {}),
                          "struct zext_o_t": f"struct zext_o_t size={4 + 4 * bool(tail)} "
                                             f"{{struct_size@0:unsigned int; kind@2:{member}{tail}}}"}}

    plain, named = surface("uint8_t"), surface("zext_kind_t")
    expect("a member and a parameter given a type of the same width are additions, either way",
           len(classify(plain, named, set())[0]) == 2 and classify(plain, named, set())[1] == []
           and classify(named, plain, set())[1] == [])
    expect("a typedef that names its type by another typedef is an addition, and so is a use of it",
           classify(plain, surface("zext_kind_t", "typedef zext_kind_t = zext_new_t",
                                   more={"zext_new_t": "typedef zext_new_t = uint8_t"}), set())[1] == [])
    expect("a member retyped by width and a typedef moved to another width are breaks",
           len(classify(plain, surface("uint32_t"), set())[1]) == 2
           and len(classify(named, surface("zext_kind_t", "typedef zext_kind_t = uint32_t"), set())[1]) == 1)
    expect("a struct grown at its end while a member takes a name of its type is an addition",
           classify(plain, surface("zext_kind_t", tail="; more@4:unsigned int"), set())[1] == [])
    expect("a member of a typedef's name is renamed as any other is, a break",
           classify({"types": {**width, "struct s": "struct s size=1 {uint8_t@0:uint8_t}"}},
                    {"types": {**width, "struct s": "struct s size=1 {kind@0:uint8_t}"}}, set())[1] != [])
    expect("a pointer to nothing in particular and one to a type are two types",
           classify({"types": {"struct s": "struct s size=8 {at@0:const void *}"}},
                    {"types": {"struct s": "struct s size=8 {at@0:const z_t *}"}}, set())[1] != [])


def kind_arms(expect) -> None:
    """The rules of section Declared changes on classify's lines, which need no compiler."""
    def record(name: str, change: str, adds: tuple = (), retires: tuple = ()) -> dict:
        return {"name": name, "change": change, "adds": list(adds), "retires": list(retires)}

    numbers = ["a.json: macro ZEXT_ABI_REVISION: = 19 -> = 20",
               "a.json: macro ZEXT_INTERFACE_MINOR: = 3 -> = 4"]
    name = "a.json: function zext_send added"
    layout = "a.json: function zext_send: int (int) -> int (long)"
    addition, meaning, broke = record("a", "addition"), record("m", "meaning"), record("b", "break")

    def says(found: list[str], *needles: str) -> bool:
        return len(found) == len(needles) and all(n in f for n, f in zip(needles, found))

    expect("declared: an addition with a new name passes",
           kind_findings([name, *numbers], [], [addition]) == [])
    expect("declared: an addition that numbers a capability passes",
           kind_findings(numbers, [], [record("a", "addition", adds=("x",))]) == [])
    expect("declared: a meaning with no change of the surface passes",
           kind_findings(numbers, [], [meaning]) == [])
    expect("declared: a break with a break passes", kind_findings([name], [layout], [broke]) == [])
    expect("declared: a break that retires a capability passes",
           kind_findings(numbers, [], [record("b", "break", retires=("x",))]) == [])
    expect("declared: an addition and a meaning of one landing pass together",
           kind_findings([name], [], [addition, meaning]) == [])
    expect("declared: an addition with no new name is refused as a meaning",
           says(kind_findings(numbers, [], [addition]), 'a: change = "addition"'))
    expect("declared: a break with no break is refused as a meaning",
           says(kind_findings(numbers, [], [broke]), 'b: change = "break"'))
    expect("declared: a break under an addition is refused",
           says(kind_findings([name], [layout], [addition]), 'declares change = "break"'))
    expect("declared: a new name under a meaning alone is refused",
           says(kind_findings([name], [], [meaning]), 'declares change = "addition"'))
    expect("declared: a break under a meaning is refused",
           says(kind_findings([], [layout], [meaning]), 'declares change = "break"'))
    expect("declared: a change no record declares is refused",
           says(kind_findings([name], [layout], []), 'declares change = "break"',
                'declares change = "addition"'))
    expect("declared: the numbers a landing writes are no change",
           kind_findings(numbers, ["a.json: macro ZEXT_ABI_MAJOR: = 1 -> = 2"], []) == [])

    stated = {"multi_thread": True, "unstable_api": True, "admin_space": False}
    shrunk = stamp_change(stated, {**stated, "unstable_api": False})
    expect("stamp: a capability the default build stated on and states off is a break",
           shrunk == ([], ["abi_stamp_gate.py: the default build's stamp unstable_api: "
                           "True -> False"]))
    expect("stamp: a capability turned on and a key added are additions",
           stamp_change(stated, {**stated, "admin_space": True, "shared_memory": False})
           == (["abi_stamp_gate.py: the default build's stamp admin_space: False -> True",
                "abi_stamp_gate.py: the default build's stamp shared_memory added"], []))
    expect("stamp: a key gone is a break",
           stamp_change(stated, {"multi_thread": True, "unstable_api": True})
           == ([], ["abi_stamp_gate.py: the default build's stamp admin_space removed"]))
    expect("stamp: no change where the pin did not move, or one side pins none",
           stamp_change(stated, dict(stated)) == ([], [])
           and stamp_change(None, stated) == ([], []) and stamp_change(stated, None) == ([], []))
    expect("declared: a break whose ground is the default build's stamp alone passes",
           kind_findings(numbers + shrunk[0], shrunk[1], [broke]) == [])
    still = stamp_change(stated, dict(stated))
    expect("declared: a break with no break of the headers or of the stamp is refused",
           says(kind_findings(numbers + still[0], still[1], [broke]), 'b: change = "break"'))
    expect("declared: the stamp's break under an addition is refused",
           says(kind_findings([name, *shrunk[0]], shrunk[1], [addition]),
                'declares change = "break"'))

    def unasked() -> dict:
        raise AssertionError("a baseline that records its stamp asks for no pin from history")

    off = {**stated, "unstable_api": False}
    on_record = recorded_stamp({"stamp": stated}, unasked)
    expect("stamp: one the base pins as the checkout does, shrunk against what the last "
           "baseline records, is a break",
           stamp_change(off, dict(off)) == ([], []) and stamp_against([on_record], off) == shrunk)
    expect("stamp: a baseline written before baselines recorded it reads the pin when written",
           recorded_stamp({}, lambda: stated) == stated)
    expect("stamp: baselines that record one stamp give each line once",
           stamp_against([on_record, dict(stated)], off) == shrunk)
    filed = stamp_against([recorded_stamp({"stamp": off}, unasked)], off)
    expect("declared: a break the baselines already record is refused as a second record",
           filed == ([], []) and says(kind_findings(numbers + filed[0], filed[1], [broke]),
                                      'b: change = "break"'))
    expect("declared: a break that landed with no record is recorded late against the baselines",
           kind_findings(numbers, stamp_against([on_record], off)[1], [broke]) == [])


def turned_on_arms(expect) -> None:
    """The rule of section Declared changes on a capability macro turned on, which needs no
    compiler: named by adds or turns_on, itself or through what a named capability implies."""
    said = Statements({"ZEXT_FEATURE_DOOR": frozenset({"door"}), "ZEXT_FEATURE_BASE": frozenset({"base"}),
                       "Z_FEATURE_PLANE": frozenset({"plane", "wide"})},
                      {"door": frozenset({"base"}), "base": frozenset(), "plane": frozenset(),
                       "wide": frozenset(), "other": frozenset()})
    door = ["a.json: macro ZEXT_FEATURE_DOOR: = 0 -> = 1", "b.json: macro ZEXT_FEATURE_DOOR: = 0 -> = 1"]
    base = ["a.json: macro ZEXT_FEATURE_BASE: = 0 -> = 1"]
    plane = ["a.json: macro Z_FEATURE_PLANE: = 0 -> = 1"]
    loose = ["a.json: macro ZEXT_FEATURE_LOOSE: = 0 -> = 1"]

    def record(change: str = "addition", adds: tuple = (), turns_on: tuple = ()) -> dict:
        return {"name": "r", "change": change, "adds": list(adds), "retires": [],
                "turns_on": list(turns_on)}

    found = kind_findings(door, [], [record(adds=("other",))], said)
    # Red if a record of one capability covers another's turn-on, as a filing once wrote four
    # capabilities a profile turned on into the revision of an unrelated record.
    expect("turned on: a capability no record names is refused though a record of another adds one",
           len(found) == 1 and found[0].startswith("ZEXT_FEATURE_DOOR turned on in 2 baseline(s)")
           and "names door in adds or turns_on" in found[0])
    expect("turned on: one a record turns on passes, with what it implies",
           kind_findings(door + base, [], [record(turns_on=("door",))], said) == [])
    expect("turned on: one a record adds passes",
           kind_findings(door, [], [record(adds=("door",))], said) == [])
    expect("turned on: a capability a named one implies does not name what implies it",
           len(kind_findings(door + base, [], [record(turns_on=("base",))], said)) == 1)
    expect("turned on: a zenoh-pico switch is named by any capability that states it",
           kind_findings(plane, [], [record(turns_on=("wide",))], said) == []
           and len(kind_findings(plane, [], [record(turns_on=("door",))], said)) == 1)
    expect("turned on: a macro no capability states is held by the kinds alone",
           kind_findings(loose, [], [record(adds=("other",))], said) == []
           and kind_findings(loose, [], [], said) != [])
    meant = kind_findings(door, [], [record("meaning", turns_on=("door",))], said)
    expect("turned on: a record of a meaning names no turn-on",
           any(found.startswith("ZEXT_FEATURE_DOOR") for found in meant))
    expect("turned on: without the statements, the kinds alone judge",
           kind_findings(door, [], [record(adds=("other",))]) == [])


# The capability the profile arms turn on (selftest_profile_arms): a door of the pico ABI the
# zenoh-pico preset has off.
SELFTEST_TURNED_ON = "peer-slots"
# A registered profile that leaves it off, whose baselines record it 0.
SELFTEST_TURNING_PROFILE = "configs/profiles/host-peer.conf"
# One that turns it on.
SELFTEST_TURNED_PROFILE = "configs/profiles/host-peer-all.conf"


def macro_change_arms(expect) -> None:
    """--macros' comparison of a baseline's macros with the ones an arm states, which needs neither
    a compiler nor the Kconfig interpreter."""
    bare = min(VALUELESS_MACROS)
    recorded = {"ZEXT_FEATURE_DOOR": "= 0", "ZEXT_FEATURE_GONE": "= 1", "Z_FEATURE_PLANE": "= 1",
                "Z_FEATURE_THEIRS": "= 1", "ZEXT_ABI_REVISION": "= 9"}
    same = {"ZEXT_FEATURE_DOOR": "= 0", "ZEXT_FEATURE_GONE": "= 1", "Z_FEATURE_PLANE": "= 1",
            "Z_FEATURE_UNHELD": "= 0", bare: None}
    # Red if a macro only the headers decide is read as one the arm dropped or brought.
    expect("macros: an arm that states what its baseline records has no change",
           macro_changes(recorded, same) == ([], []))
    expect("macros: one turned on is an addition, one turned off a break",
           macro_changes(recorded, {**same, "ZEXT_FEATURE_DOOR": "= 1", "Z_FEATURE_PLANE": "= 0"})
           == (["macro ZEXT_FEATURE_DOOR: = 0 -> = 1"], ["macro Z_FEATURE_PLANE: = 1 -> = 0"]))
    gone = {name: on for name, on in same.items() if name != "ZEXT_FEATURE_GONE"}
    expect("macros: a capability's own macro that comes is an addition, and one that goes a break",
           macro_changes(recorded, {**gone, "ZEXT_FEATURE_NEW": "= 0"})
           == (["macro ZEXT_FEATURE_NEW added"], ["macro ZEXT_FEATURE_GONE removed"]))
    # Red if a switch the template defines with no value is read as one that has a value.
    with_bare = {**recorded, bare: VALUELESS}
    expect("macros: one defined with no value is on where it is defined, and gone where it is off",
           macro_changes(with_bare, {**same, bare: VALUELESS}) == ([], [])
           and macro_changes(with_bare, same) == ([], [f"macro {bare} removed"])
           and macro_changes(recorded, {**same, bare: VALUELESS}) == ([f"macro {bare} added"], []))
    expect("macros: a change is said once, with how many baselines it is of and the capability that states it",
           macro_summary(["a.json: macro ZEXT_FEATURE_DOOR: = 1 -> = 0 [door]",
                          "b.json: macro ZEXT_FEATURE_DOOR: = 1 -> = 0 [door]", "c.json: an arm with no baseline"])
           == ["macro ZEXT_FEATURE_DOOR: = 1 -> = 0 in 2 baseline(s), the first a.json: the capability door, which "
               "no pending record declares",
               "an arm with no baseline in 1 baseline(s), the first c.json, which no pending record declares"])


def macro_process_arms(expect, decl: dict) -> None:
    """--macros BASE..HEAD as a submission and a landing run it, on a repository of the files of
    this checkout it reads (MACRO_TREE_RE)."""
    env = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
    with tempfile.TemporaryDirectory(prefix="wz-abi-macros-selftest-") as tmp:
        root = pathlib.Path(tmp)

        def git(*args: str) -> str:
            return subprocess.run(["git", "-c", "user.name=selftest", "-c", "user.email=selftest@invalid",
                                   "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", *args],
                                  cwd=root, env=env, capture_output=True, text=True, check=True).stdout.strip()

        def commit(files: dict[str, str | None]) -> str:
            """The files committed, each with its text, or as this checkout holds it where that is None."""
            for name, text in files.items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                if text is None:
                    shutil.copyfile(ROOT / name, root / name)
                else:
                    (root / name).write_text(text, encoding="utf-8")
            git("add", "-A")
            git("commit", "-q", "-m", "selftest")
            return git("rev-parse", "HEAD")

        def asked(base: str, head: str) -> tuple[int, str]:
            done = subprocess.run([sys.executable, "-I", "-B", "scripts/lib/" + pathlib.Path(__file__).name,
                                   "--macros", f"{base}..{head}"], cwd=root, env=env,
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            return done.returncode, done.stdout

        tracked = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
                                 cwd=ROOT, env=env, capture_output=True, text=True, check=True).stdout
        git("init", "-q")
        start = commit({name: None if MACRO_TREE_RE.fullmatch(name) else ""
                        for name in tracked.split("\0")
                        if (MACRO_TREE_RE.fullmatch(name) or name.endswith(".rs")) and (ROOT / name).is_file()})
        import wz_config

        # Red if a macro is read otherwise than the baselines' probe reads it, or if this checkout's
        # profiles moved one with no pending record.
        status, said = macros_at("HEAD", root)
        expect(f"--macros: this checkout's arms state what their baselines record: {status} {said[:3]}", status == 0)
        # A break this checkout has yet to land covers any macro turned off, the one below too: the
        # commits below start from a tree that declares none.
        for record in (root / "docs/abi/pending").glob("*.toml"):
            if re.search(r'^change = "break"$', record.read_text(encoding="utf-8"), re.M):
                record.unlink()
        git("add", "-A")
        git("commit", "-q", "--allow-empty", "-m", "selftest")
        start = git("rev-parse", "HEAD")
        profile = (root / SELFTEST_TURNING_PROFILE).read_text(encoding="utf-8")
        line = f"CONFIG_{decl['caps'][SELFTEST_TURNED_ON]['kconfig']}=y\n"
        on = commit({SELFTEST_TURNING_PROFILE: profile + line})
        beside = commit({SELFTEST_TURNING_PROFILE: profile + line + "# a later change\n"})
        turned = (root / SELFTEST_TURNED_PROFILE).read_text(encoding="utf-8")
        off = commit({SELFTEST_TURNED_PROFILE: turned.replace(line, "")})
        git("checkout", "-q", beside)
        recorded = commit({"docs/abi/pending/selftest-turned-on.toml":
                           f'summary = "A door."\nchange = "addition"\nturns_on = ["{SELFTEST_TURNED_ON}"]\n'})
        apart = commit({"README.md": "apart\n"})
        bare = commit({"scripts/lib/wz_config.py": "raise SystemExit(1)\n"})
        git("checkout", "-q", apart)
        # At once: each reads commits, and the checkout they all run in moves no more.
        said_of = side_by_side(asked, {"on": (start, on), "beside": (on, beside), "off": (beside, off),
                                       "recorded": (start, recorded), "apart": (recorded, apart),
                                       "bare": (apart, bare)}, wz_jobs.program_pool)
        status, said = said_of["on"]
        macro = wz_config.wz_feature_macro(SELFTEST_TURNED_ON)
        brought = set(re.findall(r"FAIL macro (\w+)", said))
        # Red if a profile turns a public macro on and the change is let past with no pending record.
        expect(f"--macros: a commit whose profile turns {macro} on with no record is refused, and told how: "
               f"{status} {said}",
               status == 1 and brought <= {wz_config.wz_feature_macro(cid) for cid in wz_config.closure(
                   decl["caps"], {SELFTEST_TURNED_ON})}
               and f"{FAIL_PREFIX}macro {macro}: = 0 -> = 1 in 4 baseline(s)" in said
               and f"the capability {SELFTEST_TURNED_ON}," in said and "docs/abi/pending/" in said)
        status, said = said_of["beside"]
        # Red if a landing that left a macro undeclared is charged to the next one.
        expect(f"--macros: what the base left undeclared refuses no commit on it: {status} {said}",
               status == 0 and "adds no finding" in said)
        status, said = said_of["off"]
        # Red if what the base owes is counted or named beside what the commit brings: whoever reads it
        # repairs another change's macro.
        expect(f"--macros: a commit that turns {macro} off is told of that alone, on a base that owes another: "
               f"{status} {said}",
               status == 1 and said.count(FAIL_PREFIX) == 1
               and f"{FAIL_PREFIX}macro {macro}: = 1 -> = 0 in 4 baseline(s)" in said)
        status, said = said_of["recorded"]
        expect(f"--macros: the same change with the record that names it passes: {status} {said}",
               status == 0 and FAIL_PREFIX not in said)
        status, said = said_of["apart"]
        expect(f"--macros: a commit that moves nothing a macro is decided by is not read: {status} {said}",
               status == 0 and "nothing that decides a capability macro moved" in said)
        status, said = said_of["bare"]
        # Red if a gate that died before it judged reads as a pass or as a refusal.
        expect(f"--macros: a commit it could not read is not judged: {status} {said}", status == 2)


def selftest_profile_arms(expect) -> None:
    """A profile read as the package script reads one kept outside the tree (`--profile-file`),
    once with SELFTEST_TURNED_ON and once without: the header the gate reads of its arm is the
    package's of each Windows arch, it states the capability exactly as the profile does, and a
    baseline that records it off sees the profile turning it on as a change only a record that
    names it covers. Needs the pinned Kconfig interpreter; without it the arms are deferred."""
    import pico_windows_package as pk
    import wz_config

    no_arms = interpreter()
    if no_arms:
        expect(f"the profile arms are read where the gate is required to be: {no_arms}", not REQUIRED)
        print(f"capi_abi_baseline_gate selftest: DEFERRED the profile arms: {no_arms} (not a pass)")
        return
    decl = wz_config.load_decl()
    head = f"# wz-preset: 1\n# catalog: {decl['catalog_version']}\n# base: zenoh-pico\n"
    line = f"CONFIG_{decl['caps'][SELFTEST_TURNED_ON]['kconfig']}=y\n"
    macro = wz_config.wz_feature_macro(SELFTEST_TURNED_ON)
    with tempfile.TemporaryDirectory() as tmp:
        builds = {}
        for name, text in (("abi-selftest-off", head), ("abi-selftest-on", head + line)):
            path = pathlib.Path(tmp) / f"{name}.conf"
            path.write_text(text, encoding="utf-8")
            builds[name] = pk.resolve_profile_file(decl, path)
    headers = {name: pk.arm_header(decl, build["features"], build["env"],
                                   platform_of(decl, "x86_64-linux-gnu"))
               for name, build in builds.items()}
    by_triple = {spec["triple"]: target for target, spec in TARGETS.items()}
    expect("every arch the package script builds is a target the gate holds, by its triple",
           all(triple in by_triple for triple, _ in pk.ARCHES.values()))
    # Red if the gate renders an arm's header for another platform than the package's of that arch.
    expect("the gate's header of an arm on a package's target is the header that package holds",
           all(pk.arm_header(decl, build["features"], build["env"], platform_of(decl, by_triple[triple]))
               == pk.package_header(decl, build["features"], build["env"], arch)
               for build in builds.values() for arch, (triple, _) in pk.ARCHES.items()
               if triple in by_triple))
    states = {name: wz_config.wz_feature_states(header) for name, header in headers.items()}
    expect(f"an arm's header states {macro} as its profile does",
           states["abi-selftest-off"].get(macro) == 0 and states["abi-selftest-on"].get(macro) == 1)
    off, on = (selftest_facts(headers[name])["macros"] for name in ("abi-selftest-off", "abi-selftest-on"))
    adds, breaks = classify({"macros": off}, {"macros": on}, set())
    lines = [f"abi-selftest--x86_64-linux-gnu.json: {line}" for line in adds]
    said = declared_statements()

    def record(change: str = "addition", adds: tuple = (), turns_on: tuple = ()) -> dict:
        return {"name": "r", "change": change, "adds": list(adds), "retires": [],
                "turns_on": list(turns_on)}

    other = next(cid for cid in decl["order"] if "pico" in decl["caps"][cid]["abis"]
                 and cid not in wz_config.closure(decl["caps"], {SELFTEST_TURNED_ON})
                 and SELFTEST_TURNED_ON not in wz_config.closure(decl["caps"], {cid}))
    expect(f"a profile that turns on {macro}, which its baseline records 0, is an addition and no break",
           f"macro {macro}: = 0 -> = 1" in adds and breaks == [])
    # Red if a profile's turn-on passes --check with no pending record.
    expect("a profile that turns on a capability its baseline records off fails with no record",
           kind_findings(lines, breaks, [], said) != [])
    # Red if a record of another capability covers the turn-on (unnamed_turn_ons).
    expect("a profile's turn-on is not covered by a record that names another capability",
           any(macro in found for found in kind_findings(lines, breaks, [record(adds=(other,))], said)))
    expect("a profile's turn-on is covered by a record that turns it on, what it implies with it",
           kind_findings(lines, breaks, [record(turns_on=(SELFTEST_TURNED_ON,))], said) == [])
    for target in TARGETS:
        platform = platform_of(decl, target)
        for name, build in builds.items():
            stated = stated_macros(decl, build["features"], platform)
            rendered = {found[1]: f"= {found[2]}" if found[2] else VALUELESS for found in re.finditer(
                r"^[ \t]*#[ \t]*define[ \t]+((?:ZEXT|Z)_FEATURE_\w+)[ \t]*([01]?)[ \t]*$",
                pk.arm_header(decl, build["features"], build["env"], platform), re.MULTILINE)}
            # Red if --macros reads a macro otherwise than the header a package holds states it.
            expect(f"--macros states each macro of {name} on {target} as the arm's header does",
                   {m: v for m, v in stated.items() if v is not None and (m in rendered or m in VALUELESS_MACROS)}
                   == {m: v for m, v in rendered.items() if m in stated}
                   and {m for m in stated if m.startswith("ZEXT_")} == {m for m in rendered if m.startswith("ZEXT_")})
    template = (PICO_INCLUDE / "zenoh-pico" / "config.h.in").read_text(encoding="utf-8")
    expect("the switches --macros takes to be defined with no value are the template's",
           set(re.findall(r"^\s*#\s*cmakedefine\s+(Z_FEATURE_\w+)\s*$", template, re.MULTILINE)) == VALUELESS_MACROS)
    macro_process_arms(expect, decl)


def refusal_of(call: Callable, kind: type[Exception] = Refusal) -> str | None:
    """The words a call is refused with (an exception of 'kind'), or None for one that is not."""
    try:
        call()
    except kind as err:
        return str(err)
    return None


def selftest_kept(expect) -> None:
    """The baselines of a profile kept outside this tree, with no compiler: what --check and --write of
    one take, where its baselines may lie, the targets it is held on, and how a change of it is judged."""
    words = ["--profile-file", "a.conf", "--baselines", "d"]
    expect("a kept profile's check takes its file, its baselines and each target once",
           kept_arguments(["--check", *words, "--target", "x86-windows", "--target", "x86_64-windows",
                           "--target", "x86-windows"])
           == KeptArguments(False, pathlib.Path("a.conf"), pathlib.Path("d"), ("x86-windows", "x86_64-windows"), None)
           and kept_arguments(["--write", *words, "--reason", "why"])
           == KeptArguments(True, pathlib.Path("a.conf"), pathlib.Path("d"), (), "why"))
    expect("a kept profile's words are refused whole: no file, no baselines, two of either, a word with no value, "
           "another option, and a reason beside --check, which records nothing",
           [kept_arguments(args) for args in (
               ["--check", *words[:2]], ["--check", *words[2:]], ["--check", *words, *words[:2]],
               ["--check", *words, "--target"], ["--check", *words, "--against", "HEAD"],
               ["--check", *words, "--reason", "why"], ["--write", *words, "--reason", "a", "--reason", "b"],
               ["--restate", *words])] == [None] * 8)
    with tempfile.TemporaryDirectory() as tmp:
        expect("a kept profile's baselines lie outside this checkout, or in it where git ignores them",
               kept_directory_refusal(pathlib.Path(tmp)) is None
               and kept_directory_refusal(artifact("target/kept-abi", env={})) is None
               and all("does not ignore" in (kept_directory_refusal(place) or "")
                       for place in (BASELINES, ROOT, ROOT / "configs" / "profiles")))
        stray = pathlib.Path(tmp) / "a--x86-windows.json"
        read = [refusal_of(lambda: kept_baseline(stray))]
        for text in ("{", "[]", "{}", json.dumps({"format": FORMAT, "version": 1, "revision": 3}),
                     json.dumps({"format": FORMAT, "version": FORMAT_VERSION})):
            stray.write_text(text, encoding="utf-8")
            read.append(refusal_of(lambda: kept_baseline(stray)))
        expect("a file that is no baseline of this format is refused, and one that is not there is none",
               read[0] is None and all(why is not None and stray.name in why for why in read[1:]))

    def held(_: set[str], target: str) -> tuple[bool | None, str]:
        return (target.endswith("windows"), "no facility")

    expect("a kept profile is held on the targets asked, and on each it can be had on when none is",
           kept_targets(set(), ("x86-windows",), held) == ["x86-windows"]
           and kept_targets(set(), (), held) == ["x86_64-windows", "x86-windows"])
    expect("a target that is none, one asked the profile is not held on, and a profile held on none are refused",
           "no target" in (refusal_of(lambda: kept_targets(set(), ("x64",), held)) or "")
           and "no facility" in (refusal_of(lambda: kept_targets(set(), (CXX_TARGET,), held)) or "")
           and refusal_of(lambda: kept_targets(set(), (), lambda *_: (None, "no row"))) is not None)

    def facts(*functions: str, door: int = 0) -> dict:
        return {"functions": {name: f"int {name}(void)" for name in functions}, "types": {},
                "macros": {"ZEXT_FEATURE_DOOR": f"= {door}"}}

    first, whys = judge_kept(None, facts("z_a"), 2, 7, None)
    grown, grown_whys = judge_kept(first, facts("z_a", "zext_b", door=1), 2, 7, None)
    expect("a kept baseline is written first as the core's is, and takes what the profile adds at one revision of the "
           "core with no reason",
           not whys and tuple(first) == DOC_KEYS and first["changes"] == []
           and not grown_whys and grown["functions"] == {"z_a": "int z_a(void)", "zext_b": "int zext_b(void)"}
           and grown["changes"] == [] and grown["revision"] == 7)
    taken, taken_whys = judge_kept(grown, facts("z_a"), 2, 7, "the door left the build")
    expect("a break of a kept baseline needs its keeper's reason and is recorded with the core it was read at",
           len(judge_kept(grown, facts("z_a"), 2, 7, None)[1]) == 1 and not taken_whys
           and taken["changes"] == [{"major": 2, "revision": 7, "reason": "the door left the build",
                                     "breaks": ["function zext_b removed",
                                                "macro ZEXT_FEATURE_DOOR: = 1 -> = 0"]}])
    expect("an older core than a kept baseline records needs the reason too, and a newer one none",
           len(judge_kept(first, facts("z_a"), 2, 6, None)[1]) == 1
           and len(judge_kept(first, facts("z_a"), 1, 9, None)[1]) == 1
           and not judge_kept(first, facts("z_a"), 2, 6, "why")[1] and not judge_kept(first, facts("z_a"), 3, 8, None)[1])

    def found(base: dict, read: dict, rev: int = 7, text: str | None = None) -> list[str]:
        return kept_findings(json.dumps(base, indent=1) + "\n" if text is None else text, base, read, 2, rev)

    expect("a kept baseline holds its own reading and no other: an addition, a break, another revision and other bytes "
           "are each a finding that says which",
           found(grown, facts("z_a", "zext_b", door=1)) == [] and found(taken, facts("z_a")) == []
           and found(first, facts("z_a", "zext_b")) == ["addition: function zext_b added"]
           and found(grown, facts("z_a", door=1)) == ["break: function zext_b removed"]
           and len(found(first, facts("z_a"), 8)) == 1
           and len(found(first, facts("z_a"), 7, json.dumps(first))) == 1)
    dated = {**first, READ_FROM: "of another reader"}
    # Red when a baseline whose declarations stand is refused for the digest of the program it was read of.
    expect("a kept baseline read of a program of another digest holds the same surface",
           found(dated, {**facts("z_a"), READ_FROM: "of this reader"}) == [])
    expect("CONTROL: and is refused where one byte of a declaration is another, or of anything else it holds",
           found(dated, {**facts("z_a"), "functions": {"z_a": "int z_a(voie)"}, READ_FROM: "of this reader"}) != []
           and len(found(dated, facts("z_a"), 7, (json.dumps(dated, indent=1) + "\n").replace("z_a(void)", "z_a(voie)"))) == 1)


def selftest_kept_door(expect) -> None:
    """--write and --check of a profile file as a caller asks them, over a reading that holds the
    capability macros each target's header states, in the place of the compiler's."""
    import io
    from contextlib import redirect_stdout

    import wz_config

    decl = wz_config.load_decl()
    head = f"# wz-preset: 1\n# catalog: {decl['catalog_version']}\n# base: zenoh-pico\n"
    line = f"CONFIG_{decl['caps'][SELFTEST_TURNED_ON]['kconfig']}=y\n"
    macro = wz_config.wz_feature_macro(SELFTEST_TURNED_ON)

    def read(jobs: list) -> dict:
        return {(name, target): {"functions": {"z_open": "int z_open(void)"}, "types": {}, RULES: [],
                                 "macros": {m: f"= {on}" for m, on in
                                            wz_config.wz_feature_states(arm["headers"][target]).items()}}
                for name, arm, target in jobs}

    with tempfile.TemporaryDirectory() as tmp:
        profile, kept = pathlib.Path(tmp) / "pkg-mine.conf", pathlib.Path(tmp) / "abi"

        def asked(*args: str) -> tuple[int, str]:
            said = io.StringIO()
            words = [args[0], "--profile-file", str(profile), "--baselines", str(kept), *args[1:]]
            with redirect_stdout(said):
                rc = cmd_kept(kept_arguments(words), read, lambda every, facts, _: (
                    [] if any(target == CXX_TARGET for _, _, target, _, _ in every) else ["no C++ linkage read"]))
            return rc, said.getvalue()

        windows = ("--target", "x86_64-windows", "--target", "x86-windows")
        profile.write_text(head + line, encoding="utf-8")
        absent, wrote, held = asked("--check", *windows), asked("--write", *windows), asked("--check", *windows)
        files = sorted(p.name for p in kept.iterdir())
        expect(f"a profile file's baselines are asked for, written where the caller says, and hold ({absent}, {wrote}, "
               f"{held})",
               absent[0] == 1 and absent[1].count("no baseline of pkg-mine") == 2 and wrote[0] == 0 == held[0]
               and files == ["pkg-mine--x86-windows.json", "pkg-mine--x86_64-windows.json"]
               and not any(BASELINES.glob("pkg-mine*")))
        one = asked("--check", "--target", "x86-windows")
        expect("a baseline whose target is not asked is said to be not judged",
               one[0] == 0 and "NOT JUDGED pkg-mine--x86_64-windows.json" in one[1])
        bytes_before = {name: (kept / name).read_bytes() for name in files}
        profile.write_text(head, encoding="utf-8")
        off, unsaid = asked("--check", *windows), asked("--write", *windows)
        expect(f"a capability the profile no longer turns on breaks both baselines, and --write changes neither "
               f"without a reason ({off}, {unsaid})",
               off[0] == 1 and off[1].count(f"break: macro {macro}: = 1 -> = 0") == 2 and unsaid[0] == 1
               and bytes_before == {name: (kept / name).read_bytes() for name in files})
        said, again = asked("--write", *windows, "--reason", "the door left the build"), asked("--check", *windows)
        expect(f"with the reason both are written and hold ({said}, {again})", said[0] == 0 == again[0])
        profile.write_text(head + line, encoding="utf-8")
        on = asked("--check", *windows)
        expect(f"a capability turned on is an addition the check names and --write takes with no reason ({on})",
               on[0] == 1 and on[1].count(f"addition: macro {macro}: = 0 -> = 1") == 2
               and asked("--write", *windows)[0] == 0 == asked("--check", *windows)[0])
        registered = wz_config.PACKAGE_PICO_PROFILE
        expect("a registered profile is no profile file, so its baselines stay the core's",
               "registered profile" in (refusal_of(lambda: cmd_kept(KeptArguments(
                   False, registered, kept, (), None), read, lambda *_: [])) or ""))


def cmd_selftest() -> int:
    failures = []
    # The fixtures' major 1 is released, so a break of it moves the major or is an erratum.
    shipped = (1,)

    def expect(label: str, ok: bool) -> None:
        if not ok:
            failures.append(label)

    def macro_moves(name: str, old: str, new: str) -> tuple[list[str], list[str]]:
        return classify({"macros": {name: old}}, {"macros": {name: new}}, set())

    expect("a capability macro turned on is an addition, of either prefix",
           macro_moves("ZEXT_FEATURE_LOG_SINK", "= 0", "= 1")
           == (["macro ZEXT_FEATURE_LOG_SINK: = 0 -> = 1"], [])
           and macro_moves("Z_FEATURE_QUERY", "= 0", "= 1")
           == (["macro Z_FEATURE_QUERY: = 0 -> = 1"], []))
    expect("a capability macro turned off is a break",
           macro_moves("ZEXT_FEATURE_LOG_SINK", "= 1", "= 0")
           == ([], ["macro ZEXT_FEATURE_LOG_SINK: = 1 -> = 0"]))
    expect("a capability macro moved other than off to on is a break, and so is any other macro",
           macro_moves("ZEXT_FEATURE_LOG_SINK", "= 1", "= 2")[1]
           and macro_moves("ZEXT_FEATURE_LOG_SINK", "= 0", "= 2")[1]
           and macro_moves("ZEXT_HAS_LOG_SINK", "= 0", "= 1")[1])
    turned_on = ["host-peer-ext--x86-windows.json: macro ZEXT_FEATURE_LOG_SINK: = 0 -> = 1"]
    expect("capabilities turned on are covered by a record of an addition and need one",
           not kind_findings(turned_on, [], [{"name": "doors", "change": "addition",
                                              "adds": [], "retires": []}])
           and kind_findings(turned_on, [], []) != [])
    expect("an anonymous struct is keyed by its typedef on every target",
           Model(selftest_dies(None)).label(1) == "struct <z_bytes_t>"
           and Model(selftest_dies("z_bytes_t")).label(1) == "struct <z_bytes_t>")
    expect("a struct of a tag no typedef shares is keyed by its tag",
           Model(selftest_dies("z_tag_s")).label(1) == "struct z_tag_s")
    nested = code_of(["#ifndef H", "#define H", "/* int z_f(void); in a comment */",
                      "#if defined(A) && \\", "    A == 1", "#else", "int z_f(void);", "#endif",
                      "#endif"])
    expect("a declaration's guards are read without the include guard, an #else as its #if false",
           enclosing_conditions(nested, 6) == ["!(defined(A) && A == 1)"])
    expect("a udata constant reads unsigned whether readelf printed it signed (2.38) or not (2.42)",
           attr_value("(udata) -1") == attr_value("(udata) 18446744073709551615")
           == "18446744073709551615"
           and attr_value("(sdata) -1") == "-1" and attr_value("(udata) 7") == "7")
    expect("a header in a directory under a package include directory is packaged, a sibling tree not",
           in_shipped("/w/include/zext/errors.h", ["/w/include"])
           and not in_shipped("/w/include2/zext.h", ["/w/include"]))
    with tempfile.TemporaryDirectory() as tmp:
        stage(pathlib.Path(tmp), core_population("", "x86_64-linux-gnu"))
        head = (pathlib.Path(tmp) / "probe_head.c").read_text(encoding="utf-8")
    expect("the probe includes zext_spi.h after zext.h, so the interface's version is in the population",
           head.endswith('#include "zenoh-pico.h"\n#include "zext.h"\n#include "zext_spi.h"\n'))
    expect("the guard proof reads zext_spi.h beside zext.h and the zext/ headers",
           {"zext.h", "zext/version.h", "zext_spi.h"} <= set(ext_headers()))
    expect("a guard of capability macros alone is a capability guard, any other name is not",
           capability_condition("defined(ZEXT_FEATURE_X) && ZEXT_FEATURE_X == 1 && Z_FEATURE_Q == 1")
           and not capability_condition("!(defined(A) && A == 1)")
           and not capability_condition("defined(__cplusplus)"))
    recorded = {"format": FORMAT, "version": FORMAT_VERSION, "major": 2, "revision": 3,
                "open_enums": [], "changes": [], "functions": {}, "types": {},
                "macros": {ABI_MAJOR_MACRO: "= 1"}}
    unrecorded = {key: value for key, value in recorded.items() if key != "major"}
    expect("a baseline belongs to the major it records, one that records none to its ZEXT_ABI_MAJOR",
           major_of(recorded) == 2 and major_of(unrecorded) == 1)
    for stated in (dict(unrecorded, macros={}), dict(recorded, major=0), dict(recorded, major=True)):
        try:
            major_of(stated)
            expect(f"a baseline that states no major of 1 or more is refused: {stated.get('major')!r}",
                   False)
        except Refusal:
            pass
    expect("a baseline is held to the source's major and revision and to the keys --write writes",
           document_findings(recorded, 2, 3) == [] and len(document_findings(recorded, 1, 3)) == 1
           and len(document_findings(recorded, 2, 4)) == 1
           and len(document_findings(dict(recorded, frozen=True), 2, 3)) == 1
           and len(document_findings(unrecorded, 1, 3)) == 1)
    synonym_arms(expect)
    kind_arms(expect)
    turned_on_arms(expect)
    macro_change_arms(expect)
    selftest_profile_arms(expect)
    selftest_kept(expect)
    expect("a name is the package headers' by no prefix, and one C reserves is none a program may write",
           all(map(EVERY_NAME.holds, ("z_open", "ze_open", "ZP_DATA", "other_door"))) and EVERY_NAME.holds_macro("TCP_SCHEMA")
           and not any(map(EVERY_NAME.holds, ("_z_open", "__wz", ""))) and not EVERY_NAME.holds_macro("_Z_ERR")
           and PREFIXED.holds("zext_open") and not PREFIXED.holds("ze_open") and not PREFIXED.holds_macro("ZE_OPEN"))
    dump = (b'{\n  "id": "0x1",\n  "kind": "TranslationUnitDecl",\n  "loc": {},\n  "inner": [\n    {\n      "id": "0x2",\n'
            b'      "loc": {\n        "file": "/w/a \\"b\\".h",\n        "line": 7,\n        "col": 1\n      }\n    },\n'
            b'    {\n      "id": "0x3",\n      "loc": {\n        "col": 9,\n        "includedFrom": {\n'
            b'          "file": "/w/main.c"\n        }\n      }\n    },\n    {\n      "id": "0x4"\n    }\n  ]\n}\n')
    # Red when a declaration after another of its header is read as another file's, or as its includer's.
    expect("each declaration of a dump has the file and line in force where it begins, never its includer's",
           [(json.loads(text)["id"], file, line) for text, file, line in unit_declarations(io.BytesIO(dump))]
           == [("0x2", "", 0), ("0x3", '/w/a "b".h', 7), ("0x4", '/w/a "b".h', 7)])
    core = core_population("#define CONFIG 1\n", "x86-windows")
    expect("the core population is zenoh-pico.h then EXT_ROOTS, every name of them, on its platform",
           core.entries == ("zenoh-pico.h", *EXT_ROOTS) and core.names == EVERY_NAME
           and core.defines == ("ZENOH_WINDOWS",)
           and core.overlay == (("zenoh-pico/config.h", "#define CONFIG 1\n"),)
           and core.prelude == TARGETS["x86-windows"]["head"] and core.rule_roots == (EXT_INCLUDE,))
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        write_tree(root, SELFTEST_QX_FILES)
        read = population_of(SELFTEST_QX, root, "fixture")
        expect("a population file is read with its paths from its own directory, named by its stem",
               read.name == "fixture" and read.roots == ((root / "lib/include").resolve(),)
               and read.search == ((root / "dep").resolve(),) and read.std == "gnu11"
               and read.overlay == () and read.rule_roots == ())
        for what, spec in (("a key it does not know", dict(SELFTEST_QX, headers=["qx.h"])),
                           ("no roots", {k: v for k, v in SELFTEST_QX.items() if k != "roots"}),
                           ("a target TARGETS does not hold", dict(SELFTEST_QX, target="riscv64")),
                           ("a root that is no directory", dict(SELFTEST_QX, roots=["lib/none"])),
                           ("no prefix", dict(SELFTEST_QX, prefixes=[])),
                           ("a prefix that starts no identifier", dict(SELFTEST_QX, prefixes=["q-x"])),
                           ("entries that are no list", dict(SELFTEST_QX, entries="qx.h")),
                           ("no object", ["qx.h"])):
            try:
                population_of(spec, root, "fixture")
                expect(f"a population with {what} is refused", False)
            except Refusal:
                pass
    old = {"format": MODEL_FORMAT, "version": FORMAT_VERSION, "population": "fixture",
           "target": "x86_64-linux-gnu", "prefixes": ["qx_"], "macro_prefixes": ["QX_"],
           "functions": {"qx_take": "int qx_take(qx_point_t, const char *)"},
           "types": {"enum <qx_mode_t>": "enum <qx_mode_t> size=4 {QX_MODE_A=0}"},
           "macros": {"QX_LIMIT": "= 8"}}
    grew = dict(old, functions=dict(old["functions"], qx_extra="int qx_extra(void)"),
                types={"enum <qx_mode_t>": "enum <qx_mode_t> size=4 {QX_MODE_A=0, QX_MODE_B=2}"})
    broke = dict(old, functions={"qx_take": "int qx_take(qx_point_t *, const char *)"}, macros={})
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)

        def compared(a: object, b: object) -> dict | None:
            """The comparison --compare writes of 'a' and 'b', or None where it refuses them."""
            write_tree(root, {"a.json": json.dumps(a), "b.json": json.dumps(b)})
            out = root / "diff.json"
            out.unlink(missing_ok=True)
            try:
                cmd_compare(root / "a.json", root / "b.json", out)
            except Refusal:
                return None
            return json.loads(out.read_text(encoding="utf-8"))

        same = compared(old, json.loads(json.dumps(old)))
        expect("--compare of a reading with itself is the same, with the keys it writes",
               same is not None and tuple(same) == DIFF_KEYS and same["same"] is True
               and same["differences"] == [] and same["format"] == DIFF_FORMAT
               and same["a"] == {"file": str(root / "a.json"), "format": MODEL_FORMAT,
                                 "population": "fixture", "target": "x86_64-linux-gnu"})
        added = compared(old, grew)
        expect("--compare names an added function and a grown closed enum, each with both spellings",
               added is not None and added["same"] is False and added["differences"] == [
                   {"kind": "functions", "name": "qx_extra", "change": "added", "class": "addition",
                    "a": None, "b": "int qx_extra(void)"},
                   {"kind": "types", "name": "enum <qx_mode_t>", "change": "changed",
                    "class": "break", "a": "enum <qx_mode_t> size=4 {QX_MODE_A=0}",
                    "b": "enum <qx_mode_t> size=4 {QX_MODE_A=0, QX_MODE_B=2}"}])
        opened = compared(dict(old, format=FORMAT, open_enums=["qx_mode_t"]), grew)
        expect("--compare judges an enum by the open enums its first reading declares",
               opened is not None and opened["open_enums"] == ["qx_mode_t"]
               and [d["class"] for d in opened["differences"]] == ["addition", "addition"])
        broken = compared(old, broke)
        expect("--compare names a changed prototype and a removed macro as breaks",
               broken is not None and broken["differences"] == [
                   {"kind": "functions", "name": "qx_take", "change": "changed", "class": "break",
                    "a": "int qx_take(qx_point_t, const char *)",
                    "b": "int qx_take(qx_point_t *, const char *)"},
                   {"kind": "macros", "name": "QX_LIMIT", "change": "removed", "class": "break",
                    "a": "= 8", "b": None}])
        for what, other in (("a baseline of format 1", dict(old, format=FORMAT, version=1)),
                            ("another format", dict(old, format="other-abi")),
                            ("a kind missing", {k: v for k, v in old.items() if k != "macros"}),
                            ("a spelling that is no string", dict(old, macros={"QX_LIMIT": 8})),
                            ("another target", dict(old, target="x86-windows")),
                            ("no object", [old])):
            expect(f"--compare refuses a reading of {what}", compared(old, other) is None)
    why_not = compiler()
    if REQUIRED and why_not:
        raise Refusal(f"required (WZ_C0_REQUIRE or WZ_KCONFIG_REQUIRE set) but {why_not}")
    if why_not:
        for label in failures:
            print(f"capi_abi_baseline_gate selftest: FAIL {label}")
        if failures:
            return 1
        print(f"capi_abi_baseline_gate selftest: SKIP {why_not} (not a pass)")
        return 0
    if interpreter() is None:
        selftest_kept_door(expect)
    spelled = selftest_facts(SELFTEST_SPELLING)
    expect("a const pointer parameter is spelled with its const after the star",
           spelled["functions"].get("z_time_now_as_str")
           == "const char * z_time_now_as_str(char *const, unsigned long)")
    expect("a pointer to const pointers to const char is spelled as C writes it",
           spelled["functions"].get("zext_config_key_ids")
           == "int zext_config_key_ids(void *, const uint16_t *, const char *const *, size_t)")
    expect("an array member is spelled with its length in each dimension",
           spelled["types"].get("struct <z_array_t>")
           == "struct <z_array_t> size=22 {id@0:uint8_t[16]; grid@16:uint8_t[2][3]}")
    expect("a macro of UINT64_MAX is read as its unsigned value",
           spelled["macros"].get("ZEXT_ALL_ONES") == "= 18446744073709551615")
    expect("an anonymous struct passed by value is held under its typedef's key",
           "struct <z_anon_t>" in spelled["types"]
           and spelled["types"].get("z_anon_t") == "typedef z_anon_t = struct <z_anon_t>")
    read = selftest_facts(SELFTEST_NAMED, included={"other.h": SELFTEST_NAMED_OTHER})
    # Red when a name is kept or left out by how it begins: each stands in a package header, and those C
    # reserves are zenoh-pico's own.
    expect("every function a package header declares is held, whatever its prefix, one compiled into a program so said",
           read["functions"] == {"other_door": "int other_door(void)", "z_old": "int z_old(void)",
                                 "ze_copy": "static int ze_copy(void)", "ze_new": "int ze_new(int32_t)"})
    expect("a variable the headers declare is held with its type", read["variables"] == {"ZP_DATA": "const int32_t ZP_DATA"})
    expect("a macro of any prefix is held, a header's guard against a second inclusion is not",
           read["macros"] == {"OTHER_LIMIT": "= 3"})
    expect("a type is held by its typedef, its tag or a constant a program may write, and not where only announced",
           {"ze_told_t", "struct <ze_told_t>", "struct ze_tag_t", "enum <_z_codes_t>"} <= set(read["types"])
           and not {"enum <_z_hidden_t>", "struct ze_elsewhere_t"} & set(read["types"]))
    before = read[PREFIXED_ALONE]
    expect("the same reading says what the names of the earlier prefixes alone were",
           before["functions"] == {"z_old": "int z_old(void)"} and before["macros"] == {} and "variables" not in before
           and not any(type_name(key).startswith(("ze_", "_z_codes")) for key in before["types"]))
    earlier = {**{key: value for key, value in document(1, 1, [], [], read).items() if key not in (NAMES, "variables")},
               **before}
    # Red when what a baseline now records beside its names is taken for a change of the headers.
    grew, why = judge_write(earlier, read, 1, 1, None, released=shipped)
    expect("a baseline of the earlier prefixes takes every name of the same headers with no revision moved",
           not why and current(grew) == current(read) and grew[NAMES] == DECLARED
           and grew["changes"] == [{"revision": 1, "reason": NAMES_CHANGE}])
    expect("a committed baseline that took every name is judged against the headers' reading",
           judge_history(earlier, grew, read, released=shipped) == []
           and judge_history(earlier, dict(grew, changes=[]), read, released=shipped) != []
           and judge_history(earlier, dict(grew, functions={}), read, released=shipped) != []
           and judge_history(grew, earlier, read, released=shipped) != [])
    expect("a change of the names with no reading of the headers is not judged",
           refusal_of(lambda: judge_history(earlier, grew, released=shipped), Unjudged) is not None)
    fewer = selftest_facts(SELFTEST_NAMED.replace("int ze_new(int32_t a);\n", "").replace("ZP_DATA;", "ZP_OTHER;"),
                           included={"other.h": SELFTEST_NAMED_OTHER})
    # Red when a function or a variable of any prefix leaves the headers unseen.
    expect("a baseline of every name holds each of them: one that goes is a break",
           classify(grew, as_held(grew, fewer), set())
           == (["variable ZP_OTHER added"], ["function ze_new removed", "variable ZP_DATA removed"]))
    expect("an earlier baseline still refuses a change of a name it holds",
           judge_write(dict(earlier, functions={"z_old": "int z_old(int32_t)"}), read, 1, 1, "fixture", released=shipped)[1]
           != [])
    expect("a baseline of a format this gate does not read is refused",
           refusal_of(lambda: judge_write(dict(earlier, version=1), read, 1, 1, None, released=shipped)) is not None)
    expect("an earlier baseline's open enums are those it holds, and an enum the headers now show is still declared",
           undeclared_enums(dict(earlier, open_enums=[]), frozenset({"_z_codes_t"})) == []
           and len(undeclared_enums(dict(earlier, open_enums=[]), frozenset(), read["types"])) == 1
           and undeclared_enums(grew, frozenset({"_z_codes_t"})) != [])
    guarded = GATED_OFF + SELFTEST_GUARDED
    gated, why = judge_write(None, selftest_facts(GATED_OFF + unguarded(SELFTEST_GUARDED)), 1, 1, None, released=shipped)
    gated_off = selftest_facts(guarded)
    dropped, why = judge_write(gated, gated_off, 1, 1, "fixture", selftest_prover(guarded), released=shipped)
    expect("a function declared under a guard the arm turns off is dropped within the major as an "
           "erratum",
           not why and "z_gated" in gated["functions"] and "z_gated" not in dropped["functions"]
           and dropped["changes"] == [{"revision": 1, "reason": "fixture", "erratum": ERRATUM,
                                       "functions": ["z_gated"]}])
    expect("an erratum whose guard the arm turns on is refused",
           bool(judge_write(gated, gated_off, 1, 1, "fixture",
                            selftest_prover(GATED_ON + SELFTEST_GUARDED), released=shipped)[1]))
    resigned = selftest_facts(guarded.replace("int z_kept(int32_t a);", "int z_kept(int64_t a);"))
    expect("an erratum beside a changed prototype is refused",
           bool(judge_write(gated, resigned, 1, 1, "fixture", selftest_prover(guarded), released=shipped)[1]))
    expect("an erratum without a reason is refused",
           bool(judge_write(gated, gated_off, 1, 1, None, selftest_prover(guarded), released=shipped)[1]))
    expect("a committed erratum is judged by the same guards",
           judge_history(gated, dropped, prove=selftest_prover(guarded), released=shipped) == []
           and judge_history(gated, dropped, prove=selftest_prover(GATED_ON + SELFTEST_GUARDED), released=shipped) != [])
    split = {"zext/doors.h": "#ifndef INCLUDE_ZEXT_DOORS_H\n#define INCLUDE_ZEXT_DOORS_H\n"
                             + SELFTEST_GUARDED.removeprefix(SELFTEST_INCLUDES) + "#endif\n"}
    umbrella = SELFTEST_INCLUDES + '#include "zext/doors.h"\n'
    expect("a function a header of the umbrella's declares is proven by that header's guard",
           selftest_prover(umbrella, split)(["z_gated", "z_kept", "z_other", "z_none"])
           == {"z_gated": None, "z_kept": "declared under no guard",
               "z_other": ("declared under #if defined(Z_OTHER_SWITCH), which names more than "
                           "capability macros"),
               "z_none": "the headers declare no such function"}
           and selftest_prover(GATED_ON + umbrella, split)(["z_gated"])["z_gated"]
           == "the arm's config.h turns its guard on: defined(ZEXT_FEATURE_GATED) && ZEXT_FEATURE_GATED == 1")
    turned = selftest_facts(GATED_ON + "#define ZEXT_HAS_GATED 1\n#define _WZ_OTHER_GATED 1\n"
                            + SELFTEST_GUARDED)["macros"]
    expect("the capability macros a program's #if reads are in the population, a reserved name is not",
           gated["macros"].get("ZEXT_FEATURE_GATED") == "= 0"
           and turned.get("ZEXT_FEATURE_GATED") == "= 1" and turned.get("ZEXT_HAS_GATED") == "= 1"
           and "_WZ_OTHER_GATED" not in turned)
    stated = selftest_facts('#include "zenoh-pico/config.h"\n#define ZEXT_LIMIT_OWN_BYTES 4\n', included={
        "zenoh-pico/config.h": "#define ZEXT_LIMIT_MAX_FACES 8\n#define ZEXT_FEATURE_GATED 1\n"})["macros"]
    expect("a limit's value the arm's config.h states is out of the population, another header's is not",
           "ZEXT_LIMIT_MAX_FACES" not in stated and stated.get("ZEXT_FEATURE_GATED") == "= 1"
           and stated.get("ZEXT_LIMIT_OWN_BYTES") == "= 4")
    held_before, why = judge_write(None, selftest_facts(GATED_OFF + unguarded(SELFTEST_HELD)), 1, 1,
                                   None, released=shipped)
    held_off, why = judge_write(held_before, selftest_facts(GATED_OFF + SELFTEST_HELD), 1, 1, "fixture",
                                selftest_prover(GATED_OFF + SELFTEST_HELD), released=shipped)
    left = held_off["changes"][-1].get("types", []) if held_off["changes"] else []
    expect("a function's non-public types leave with it as part of its erratum",
           not why and {"_wz_held_t", "double"} <= set(held_before["types"])
           and not {"_wz_held_t", "double"} & set(held_off["types"])
           and {"_wz_held_t", "double"} <= set(left)
           and not any(public_type(t, held_before["types"][t]) for t in left)
           and held_off["changes"][-1].get("functions") == ["z_gated"])
    public_before, why = judge_write(None, selftest_facts(GATED_OFF + unguarded(SELFTEST_HELD_PUBLIC)),
                                     1, 1, None, released=shipped)
    expect("a public type that leaves with an erratum's function is refused",
           "z_held_t" in public_before["types"]
           and bool(judge_write(public_before, selftest_facts(GATED_OFF + SELFTEST_HELD_PUBLIC), 1, 1,
                                "fixture", selftest_prover(GATED_OFF + SELFTEST_HELD_PUBLIC), released=shipped)[1]))
    rules = selftest_facts(SELFTEST_RULES)[RULES]
    line_of = {key: n for n, text in enumerate(SELFTEST_RULES.splitlines(), 1)
               for key in ("zext_guarded_t {", "ZEXT_GUARDED_LIMIT", "/* zext_ruled") if key in text}
    guard = "#if defined(ZEXT_FEATURE_RULED) && ZEXT_FEATURE_RULED == 1; only a function may"
    expected = {
        "a struct_size narrower than size_t":
            "sized struct: struct <zext_narrow_t>: struct_size is uint32_t, not size_t",
        "a struct_size that is not the first member":
            "sized struct: struct <zext_late_t>: struct_size is member 2 at offset 8, not the first "
            "at offset 0",
        "padding between two members of a zext_ struct":
            "padding: struct <zext_hole_t>: 3 byte(s) at offset 1 before b",
        "padding at the end of a zext_ struct":
            "padding: struct <zext_tail_t>: 3 byte(s) at offset 5 at its end",
        "a bit no bit-field of a zext_ struct holds":
            "padding: struct <zext_bit_hole_t>: 1 bit(s) at bit 7 before c",
        "padding inside an anonymous member of a zext_ struct":
            "padding: struct <zext_nested_t>: 1 byte(s) at offset 5 before c",
        "padding before a union member, none between its arms":
            "padding: struct <zext_choice_t>: 3 byte(s) at offset 1 before small",
        "a typedef under a capability guard":
            f"feature guard: probe_head.c:{line_of['zext_guarded_t {']}: typedef zext_guarded_t "
            f"stands under {guard}",
        "a struct under a capability guard":
            f"feature guard: probe_head.c:{line_of['zext_guarded_t {']}: struct zext_guarded_t "
            f"stands under {guard}",
        "a constant under a capability guard":
            f"feature guard: probe_head.c:{line_of['ZEXT_GUARDED_LIMIT']}: macro "
            f"ZEXT_GUARDED_LIMIT stands under {guard}",
        "an error name a comment names and no header defines":
            f"error name: probe_head.c:{line_of['/* zext_ruled']}: a comment names "
            "ZEXT_ERR_RULED_ABSENT, which no package header defines as an integer constant "
            "(1 mention(s))",
    }
    for what, line in expected.items():
        expect(f"header rule: {what} is a finding", line in rules)
    expect("header rule: nothing else is a finding (sized, filled, bit-packed and other-prefix "
           "layouts; a function, a capability statement and a function-like macro under a guard; "
           "error names a macro or an enumerator defines, a family written with *)",
           set(rules) <= set(expected.values()))
    with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as other:
        work = pathlib.Path(tmp)
        (work / "shipped.h").write_text("", encoding="utf-8")
        (pathlib.Path(other) / "outside.h").write_text("", encoding="utf-8")
        tree = [str(work.resolve())]
        expect("a compiler's place that is no file is no package header, though it joins as one",
               all(shipped_file(place, work, tree) is None
                   for place in ("<built-in>", "<command line>", "<scratch space>", ""))
               and shipped_file("shipped.h", work, tree) == str((work / "shipped.h").resolve())
               and shipped_file(str(pathlib.Path(other) / "outside.h"), work, tree) is None)
    sub_name = "sub.h"
    sub = {f"zext/{sub_name}": "#ifndef SUB_H\n#define SUB_H\n#include <stdint.h>\n"
                         "/* zext_sub returns ZEXT_ERR_SUB_ABSENT. */\n"
                         "#if defined(ZEXT_FEATURE_SUB) && ZEXT_FEATURE_SUB == 1\n"
                         "typedef struct zext_sub_t { uint8_t a; uint32_t b; } zext_sub_t;\n"
                         "#endif\n#endif\n"}
    sub_rules = selftest_facts('#define ZEXT_FEATURE_SUB 1\n#include "zext/sub.h"\n', included=sub)[RULES]
    sub_guard = "#if defined(ZEXT_FEATURE_SUB) && ZEXT_FEATURE_SUB == 1; only a function may"
    expect("the header rules read a header the umbrella includes, by its own lines",
           set(sub_rules) == {
               "padding: struct <zext_sub_t>: 3 byte(s) at offset 1 before b",
               f"feature guard: {sub_name}:6: typedef zext_sub_t stands under {sub_guard}",
               f"feature guard: {sub_name}:6: struct zext_sub_t stands under {sub_guard}",
               f"error name: {sub_name}:4: a comment names ZEXT_ERR_SUB_ABSENT, which no package header "
               "defines as an integer constant (1 mention(s))"})
    expect("a type key is public by the name inside its keyword and brackets, a type of the language is not",
           public_type("struct <z_held_t>") and public_type("zext_t") and public_type("enum ze_e")
           and not public_type("struct <_z_held_t>") and not public_type("double", "base double size=8"))
    proof = selftest_prover(SELFTEST_GUARDED)(["z_gated", "z_other", "z_kept", "z_absent"])
    expect("only a declaration under capability guards the arm turns off is proven",
           proof["z_gated"] is None and all(proof[n] for n in ("z_other", "z_kept", "z_absent")))
    declared = selftest_facts(SELFTEST_BOOL, SELFTEST_OUTSIDE)["functions"]
    expect("a function whose return type is stdbool.h's bool is read",
           declared.get("z_flag") == "_Bool z_flag(int32_t)")
    expect("a function a package macro declares under a pasted name is read",
           declared.get("z_internal_thing_check") == "_Bool z_internal_thing_check(const int32_t *)")
    expect("a function an outside macro declares in a package header is the package header's",
           declared.get("z_made_here") == "int z_made_here(void)")
    expect("a function an outside header declares is not the package headers'",
           "z_outside" not in declared and declared.get("z_plain") == "int z_plain(void)")
    first = selftest_facts(SELFTEST_HEADER)
    expect("the function was read", first["functions"].get("z_take")
           == "int z_take(const z_sized_t *, z_plain_t)")
    expect("the struct passed by value was held", "z_plain_t" in first["types"])
    expect("the integer macro was read as a value", first["macros"].get("Z_LIMIT") == "= 16")
    expect("the text macro was kept by its text", first["macros"].get("Z_NAME") == 'text "name"')
    base, why = judge_write(None, first, 1, 1, None, released=shipped)
    expect("a first baseline is written under the source's major, with the keys --write writes",
           not why and base["major"] == 1 and tuple(base) == DOC_KEYS)
    filed = {"a/x.h", "b/y.py", "sub/."}
    for what, reads, started, inputs, written, said in (
            ("what a filing reads and no more is accepted", filed, set(), ["a/**", "b/y.py", "sub/**"], {"o": ["c/z"]}, []),
            # Red when a filing's new read is not told before the landing returns its item for it.
            ("a path no input names is refused", filed, set(), ["a/**", "sub/**"], {}, ["'b/y.py' is read"]),
            ("an input that names nothing read is refused", filed, set(), ["a/**", "b/*", "sub/**", "c/**"], {},
             ["'c/**' names nothing"]),
            # Red when a wide input puts the filings of other actions before this one.
            ("an input that meets what another action writes is refused", filed, set(), ["a/**", "b/**", "sub/**"],
             {"o": ["b/z.toml", "a/x.h"]}, ["'b/**' meets 'b/z.toml', which o writes"]),
            ("a program it starts is refused", filed, {"cargo"}, ["a/**", "b/*", "sub/**"], {}, ["starts cargo"])):
        found = input_findings(reads, started, inputs, written)
        expect(what, len(found) == len(said) and all(word in line for word, line in zip(said, found)))
    # What the baseline records of the same program is taken from it: 'z_told' is a function of no header.
    noted = {**base, "functions": {"z_told": "int z_told(void)"}}

    def again(header: str) -> dict:
        return selftest_facts(header, recorded=noted)

    moved = again("/* a comment */\n\n" + SELFTEST_HEADER.replace("ZEXT_ABI_REVISION 2", "ZEXT_ABI_REVISION 3")
                  + "#define ZEXT_CAP_NEW ((uint32_t)7)\n")
    # Red when a landing that moves the revision alone reads every declaration again, or takes a macro as recorded.
    expect("where macros alone move, the recorded functions and types are taken and the macros read",
           moved["functions"] == noted["functions"] and moved["types"] == base["types"] and moved["macros"]
           == dict(sorted({**base["macros"], "ZEXT_ABI_REVISION": "= 3", "ZEXT_CAP_NEW": "= 7"}.items())))
    # Red when a change of a declaration is told by the baseline, through whatever macro it was written.
    for what, before, after in (("a member's type", "int32_t b;", "int64_t b;"),
                                ("a value of a macro a declaration takes its size from", "[Z_LIMIT]", "[Z_LIMIT + 1]"),
                                ("a macro a declaration takes its size from", "Z_LIMIT 16", "Z_LIMIT 17"),
                                ("a function under a macro's guard", "#define Z_SHOWN 0", "#define Z_SHOWN 1")):
        written = ("#define Z_SHOWN 0\n" + SELFTEST_HEADER + "typedef struct z_room_t { char at[Z_LIMIT]; } z_room_t;\n"
                   "#if Z_SHOWN\nint z_shown(void);\n#endif\n")
        noted = {**document(1, 1, [], [], selftest_facts(written)), "functions": {"z_told": "int z_told(void)"}}
        expect(f"CONTROL: before {what} changes, the program is the recorded one", "z_told" in again(written)["functions"])
        expect(f"a change of {what} is read of the headers", "z_told" not in again(written.replace(before, after))["functions"])
    outside = "int z_made_here(void);\n"
    noted = {**document(1, 1, [], [], selftest_facts('#include "outside.h"\n', outside)), "functions": {"z_told": ""}}
    expect("and so is a declaration a package header takes over from another's",
           "z_told" not in selftest_facts('#include "in.h"\n', included={"in.h": outside}, recorded=noted)["functions"]
           and "z_told" in selftest_facts('#include "outside.h"\n', outside, recorded=noted)["functions"])
    asserted = "#include <assert.h>\nstatic inline void z_held(int a) { assert(a > 0); }\n"
    # Red when a program that names its file is told by the directory its header lies in.
    expect("the program of one header is the same read from two directories, though its assert names its file",
           all(selftest_digest(asserted, target) == selftest_digest(asserted, target)
               for target in ("x86_64-linux-gnu", "x86-windows")))
    expect("CONTROL: and another program where the assert asks another thing",
           selftest_digest(asserted, "x86_64-linux-gnu")
           != selftest_digest(asserted.replace("> 0", "> 1"), "x86_64-linux-gnu"))
    noted = {**document(1, 1, [], [], selftest_facts(SELFTEST_HEADER)), READ_FROM: None, "functions": {"z_told": ""}}
    expect("a baseline that records no program is not taken", "z_told" not in again(SELFTEST_HEADER)["functions"])
    valued = selftest_facts(SELFTEST_INCLUDES + "#include <stdbool.h>\ntypedef enum z_e { Z_E = 5 } z_e;\n" + "".join(
        f"#define Z_V_{name} {text}\n" for name, text in (
            ("LOW", "INT64_MIN"), ("HIGH", "UINT64_MAX"), ("MINUS", "-1"), ("CHAR", "'a'"), ("BOOL", "((bool)1)"),
            ("ENUM", "((z_e)Z_E)"), ("SIZE", "sizeof(int64_t)"), ("TYPE", "int"), ("NONE", ""), ("REAL", "1.5"),
            ("CALL", "z_nowhere(1)"), ("AFTER", "3"))))["macros"]
    # Red when a value is told as the compiler prints its type, or one it refuses hides those after it.
    expect("a macro is its value as an integer, and its text where it has none", valued == dict(sorted({
        "Z_V_LOW": "= -9223372036854775808", "Z_V_HIGH": "= 18446744073709551615", "Z_V_MINUS": "= -1", "Z_V_CHAR": "= 97",
        "Z_V_BOOL": "= 1", "Z_V_ENUM": "= 5", "Z_V_SIZE": "= 8", "Z_V_TYPE": "text int", "Z_V_NONE": "text ",
        "Z_V_REAL": "text 1.5", "Z_V_CALL": "text z_nowhere(1)", "Z_V_AFTER": "= 3"}.items())))
    stated = {"multi_thread": True, "unstable_api": True}
    off = {**stated, "unstable_api": False}
    on = {**base, "stamp": stated}
    doc, why = judge_write(on, first, 1, 2, "fixture", released=(), stamp=off, recorded=stated)
    expect("a stamp's break is written with its reason, the revision moved, and the stamp recorded",
           not why and doc["stamp"] == off
           and doc["changes"][-1]["breaks"] == ["abi_stamp_gate.py: the default build's stamp "
                                                "unstable_api: True -> False"])
    expect("a stamp's break is refused without a reason, or with the revision unmoved",
           judge_write(on, first, 1, 2, None, released=(), stamp=off, recorded=stated)[1]
           and judge_write(on, first, 1, 1, "fixture", released=(), stamp=off,
                           recorded=stated)[1])
    expect("a stamp unmoved is no change of the baseline",
           not judge_write(on, first, 1, 1, None, released=(), stamp=stated, recorded=stated)[1])
    expect("a baseline whose stamp was changed by hand, with no reason, is refused",
           judge_history(on, {**on, "stamp": off}, released=(), recorded=stated) != [])
    expect("a baseline written by --write with the stamp's break is accepted",
           judge_history(on, doc, released=(), recorded=stated) == [])
    base["open_enums"] = ["z_open_e"]

    def refused(header: str, rev: int = 2, reason: str | None = None, major: int = 1) -> bool:
        return bool(judge_write(base, selftest_facts(header), major, rev, reason, released=shipped)[1])

    def swap(old: str, new: str) -> str:
        assert old in SELFTEST_HEADER, old
        return SELFTEST_HEADER.replace(old, new)

    expect("an unchanged header is clean", not refused(SELFTEST_HEADER, 1))
    added = SELFTEST_HEADER + "int z_more(void);\n"
    expect("an addition without a revision move is refused", refused(added, 1))
    expect("an addition with a revision move is clean", not refused(added))
    expect("a member appended to a sized struct is an addition",
           not refused(swap("int32_t a; } z_sized_t", "int32_t a; int32_t b; } z_sized_t")))
    expect("a middle member of a sized struct is a break",
           refused(swap("size_t struct_size; int32_t a;", "size_t struct_size; int32_t m; int32_t a;")))
    plain = swap("int32_t b; } z_plain_t", "int32_t b; int32_t c; } z_plain_t")
    expect("a member appended to a plain struct is a break", refused(plain))
    event = ("struct <zext_e_t> size=16 {struct_size@0:size_t; kind@8:uint8_t; "
             "reserved@9:uint8_t[3]; place@12:uint32_t}")
    named = event.replace("reserved@9:uint8_t[3]", "answer@9:uint8_t; asks@10:uint8_t; "
                          "reserved@11:uint8_t[1]")
    expect("bytes of a reserved member given names are an addition, the rest still reserved",
           grown(event, named, "zext_e_t", set())
           and grown(event, event.replace("reserved@9:uint8_t[3]", "answer@9:uint8_t"),
                     "zext_e_t", set()))
    unsized = event.replace("struct_size@0:size_t", "first@0:uint64_t")
    expect("bytes of a reserved member of a plain struct given names are an addition too",
           grown(unsized, unsized.replace("reserved@9:uint8_t[3]", "answer@9:uint8_t"),
                 "zext_e_t", set()))
    expect("bytes of a reserved member named, and a member appended to the sized struct, add",
           grown(event, named.replace("size=16", "size=24").replace(
               "place@12:uint32_t}", "place@12:uint32_t; more@16:uint64_t}"), "zext_e_t", set()))
    expect("a name past the reserved bytes, a member of them moved or gone, a size changed, "
           "or a plain struct grown is a break",
           not grown(event, event.replace("reserved@9:uint8_t[3]; place@12:uint32_t",
                                          "answer@9:uint8_t; place@10:uint32_t"), "zext_e_t", set())
           and not grown(event, event.replace("reserved@9:uint8_t[3]; place@12:uint32_t",
                                              "reserved@9:uint8_t[3]; place@12:uint16_t"),
                         "zext_e_t", set())
           and not grown(event, event.replace("kind@8:uint8_t; ", ""), "zext_e_t", set())
           and not grown(event, event.replace("size=16", "size=24"), "zext_e_t", set())
           and not grown(unsized, unsized.replace("size=16", "size=24").replace(
               "place@12:uint32_t}", "place@12:uint32_t; more@16:uint64_t}"), "zext_e_t", set()))
    expect("a struct with no reserved member whose member is renamed is a break",
           not grown(event.replace("reserved@9", "spare@9"),
                     event.replace("reserved@9:uint8_t[3]", "answer@9:uint8_t"), "zext_e_t", set()))
    plain_facts = selftest_facts(plain)
    plain_breaks = classify(base, current(plain_facts), set(base["open_enums"]))[1]
    expect("a break within the major is refused, with a reason too", refused(plain, reason="fixture"))
    moved, why = judge_write(base, plain_facts, 2, 2, "fixture", released=shipped)
    expect("a break with the major and the revision moved is accepted, recorded under the new major",
           not why and plain_breaks and moved["major"] == 2 and current(moved) == current(plain_facts)
           and moved["changes"] == [{"major": 2, "revision": 2, "reason": "fixture",
                                     "breaks": plain_breaks}])
    unshipped, why = judge_write(base, plain_facts, 1, 2, "fixture", released=())
    expect("a break within a major not yet released moves the revision alone, recorded under it",
           not why and unshipped["major"] == 1 and current(unshipped) == current(plain_facts)
           and unshipped["changes"] == [{"major": 1, "revision": 2, "reason": "fixture",
                                         "breaks": plain_breaks}])
    expect("a break within a major not yet released still moves the revision and states why",
           bool(judge_write(base, plain_facts, 1, 1, "fixture", released=())[1])
           and bool(judge_write(base, plain_facts, 1, 2, None, released=())[1]))
    expect("a break in a released major is refused unless it moves, whatever else is released",
           bool(judge_write(base, plain_facts, 1, 2, "fixture", released=(1, 2))[1])
           and not judge_write(base, plain_facts, 2, 2, "fixture", released=(1,))[1])
    added_facts = selftest_facts(added)
    expect("an addition within a released major moves the revision alone",
           not judge_write(base, added_facts, 1, 2, None, released=(1,))[1]
           and bool(judge_write(base, added_facts, 1, 1, None, released=(1,))[1]))
    expect("a committed break within a major not yet released is judged by that record",
           judge_history(base, unshipped, released=()) == []
           and judge_history(base, unshipped, released=shipped) != []
           and judge_history(base, dict(unshipped, changes=[]), released=()) != [])
    expect("a break with the major moved needs a reason", refused(plain, major=2))
    expect("a break with the major moved moves the revision too", refused(plain, 1, "fixture", major=2))
    expect("an addition under a moved major moves the revision too",
           refused(added, 1, "fixture", major=2))
    expect("the major never moves back", bool(judge_write(dict(base, major=2), first, 1, 1, None, released=shipped)[1]))
    majored = swap("#define ZEXT_ABI_MAJOR 1", "#define ZEXT_ABI_MAJOR 2")
    expect("the header's ZEXT_ABI_MAJOR moved is a break, accepted with the major moved",
           refused(majored, reason="fixture") and not refused(majored, reason="fixture", major=2))
    expect("a committed break is judged by the major its baseline records",
           judge_history(base, moved, released=shipped) == []
           and judge_history(base, dict(moved, major=1), released=shipped) != []
           and judge_history(base, dict(moved, changes=[]), released=shipped) != [])
    expect("a changed prototype is a break",
           refused(swap("z_plain_t out);", "z_plain_t *out);")))
    gone = swap("int z_take(const z_sized_t *in, z_plain_t out);", "")
    expect("a removed function is a break", refused(gone))
    expect("a value added to an open enum is an addition",
           not refused(swap("Z_OPEN_B = 1 }", "Z_OPEN_B = 1, Z_OPEN_C = 2 }")))
    expect("a value added to a closed enum is a break",
           refused(swap("Z_CLOSED_A = 0 }", "Z_CLOSED_A = 0, Z_CLOSED_B = 1 }")))
    expect("a renumbered enumerator is a break", refused(swap("Z_OPEN_B = 1 }", "Z_OPEN_B = 7 }")))
    expect("a changed macro value is a break", refused(swap("#define Z_LIMIT 16", "#define Z_LIMIT 32")))
    expect("a changed text macro is a break", refused(swap('"name"', '"other"')))
    raised = swap("#define ZEXT_INTERFACE_MINOR 3", "#define ZEXT_INTERFACE_MINOR 4")
    expect("the interface minor raised is an addition, held to a revision move",
           not refused(raised) and refused(raised, 1))
    expect("the interface minor lowered is a break",
           refused(swap("#define ZEXT_INTERFACE_MINOR 3", "#define ZEXT_INTERFACE_MINOR 2")))
    bumped = swap("#define ZEXT_ABI_REVISION 2", "#define ZEXT_ABI_REVISION 3")
    expect("the revision macro raised is an addition, held to a revision move",
           not refused(bumped) and refused(bumped, 1))
    expect("the revision macro lowered is a break",
           refused(swap("#define ZEXT_ABI_REVISION 2", "#define ZEXT_ABI_REVISION 1"), reason="fixture"))
    expect("the interface major moved is a break",
           refused(swap("#define ZEXT_INTERFACE_MAJOR 1", "#define ZEXT_INTERFACE_MAJOR 2")))
    edited = dict(base, revision=2, **current(selftest_facts(gone)))
    expect("a hand-edited baseline that dropped a function is refused", judge_history(base, edited, released=shipped) != [])
    reasoned = dict(edited, changes=[{"major": 2, "revision": 2, "reason": "fixture", "breaks": []}])
    expect("a committed break with its reason is refused within the major, accepted with it moved",
           judge_history(base, reasoned, released=shipped) != [] and judge_history(base, dict(reasoned, major=2), released=shipped) == [])
    expect("closing an open enum is refused", judge_history(base, dict(base, open_enums=[]), released=shipped) != [])
    enum_keys = [k for k, v in base["types"].items() if v.startswith("enum ")]
    expect("the fixture declares two enums", len(enum_keys) == 2)
    expect("an enum the gate does not declare is a finding",
           len(undeclared_enums(base, frozenset({"z_open_e"}))) == 1)
    expect("a baseline recording another open set is a finding",
           undeclared_enums(dict(base, open_enums=[]), frozenset({"z_open_e"})) != [])
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        model = selftest_extract(root, SELFTEST_QX, "fixture")
        without = selftest_extract(root, {k: v for k, v in SELFTEST_QX.items() if k != "defines"},
                                   "bare")
    expect("a population of other prefixes is extracted as a model with the keys --extract writes",
           model is not None and tuple(model) == MODEL_KEYS and model["format"] == MODEL_FORMAT
           and model["version"] == FORMAT_VERSION and model["population"] == "fixture"
           and model["prefixes"] == ["qx_"] and model["macro_prefixes"] == ["QX_"])
    expect("its functions are its prefix's in its roots, with its defines: not another prefix's, not "
           "the searched directory's",
           model is not None and model["functions"] == {
               "qx_extra": "int qx_extra(void)", "qx_mode": "qx_mode_t qx_mode(void)",
               "qx_take": "int qx_take(qx_point_t, const char *)"})
    expect("its macros are its macro prefix's object-like macros in its roots",
           model is not None and model["macros"] == {"QX_LIMIT": "= 8", "QX_NAME": 'text "qx"'})
    expect("its types are what its functions hold by value and its typedefs, none of another prefix",
           model is not None
           and {"qx_point_t", "struct <qx_point_t>", "qx_mode_t", "enum <qx_mode_t>"} <= set(model["types"])
           and model["types"]["enum <qx_mode_t>"] == "enum <qx_mode_t> size=4 {QX_MODE_A=0, QX_MODE_B=2}"
           and not any(type_name(k).startswith("z_") for k in model["types"]))
    expect("two models compare by their kinds as a baseline does",
           model is not None and without is not None
           and classify(current(without), current(model), set()) == (["function qx_extra added"], [])
           and classify(current(model), current(without), set()) == ([], ["function qx_extra removed"]))
    if model is not None and without is not None:
        expect("--compare of two extracted models names the function a define added",
               compare_documents(without, model, "bare", "fixture")["differences"]
               == [{"kind": "functions", "name": "qx_extra", "change": "added", "class": "addition",
                    "a": None, "b": "int qx_extra(void)"}])
    inline = "static inline int z_inline(void) { return 1; }\n"
    expect("a header with C linkage links every function by its C name",
           selftest_linkage(SELFTEST_LINKED + inline) == [])
    unlinked = selftest_linkage(SELFTEST_HEADER + inline)
    expect("a function outside extern \"C\" is a finding by its name, a static inline is not",
           len(unlinked) == 1 and unlinked[0].startswith("z_take: declared without C linkage")
           and "_Z6z_take" in unlinked[0])
    c_only = selftest_linkage(SELFTEST_LINKED.replace("#endif\ntypedef", "#endif\n"
                                                      "int z_only_c(int *restrict p);\ntypedef"))
    expect("a header only C reads is a C++ compile finding",
           len(c_only) == 1 and c_only[0].startswith("the headers do not compile as C++"))
    alone = {"linked": [], "unlinked": unlinked}
    calls = {"linked": (SELFTEST_LINKED + inline, []), "unlinked": (SELFTEST_HEADER + inline, [])}
    # Red if a probe's findings land under another key than the probe's.
    expect("the probes side by side find what each finds alone, each under its key",
           side_by_side(selftest_linkage_of, calls, wz_jobs.SerialPool) == alone)
    noted = {"revision": 1, "reason": NAMES_CHANGE}
    stated = {"major": 1, "revision": 2, "reason": "a: A break, approved by a session: why", "breaks": ["b"]}
    other = {"major": 1, "revision": 3, "reason": "c: why", "breaks": ["d"]}
    doc = dict(base, changes=[noted, dict(stated, revision=1), stated, other])
    again = restated(doc, 2, "a: A break, approved by the owner: why")
    expect("a restatement rewrites the reason of its revision's changes and nothing else",
           again is not None and again["changes"] == [noted, dict(stated, revision=1),
                                                       dict(stated, reason="a: A break, approved by the owner: why"),
                                                       other]
           and {k: v for k, v in again.items() if k != "changes"} == {k: v for k, v in doc.items() if k != "changes"}
           and doc["changes"][2] == stated)
    expect("a restatement of a revision a baseline records no stated change of writes nothing",
           restated(doc, 4, "why") is None and restated(dict(base, changes=[noted]), 1, "why") is None
           and restated({}, 1, "why") is None)
    expect("a mangled symbol names its function",
           mangled_function("_Z6z_takePK9z_sized_t9z_plain_t") == "z_take"
           and mangled_function("_ZL8z_inlinev") == "z_inline"
           and mangled_function("z_take") is None)
    for label in failures:
        print(f"capi_abi_baseline_gate selftest: FAIL {label}")
    if failures:
        return 1
    print("capi_abi_baseline_gate selftest: PASS")
    return 0


def main(argv: list[str]) -> int:
    args = list(argv)
    try:
        if args[:1] in (["--check"], ["--write"]) and {"--profile-file", "--baselines"} & set(args):
            kept = kept_arguments(args)
            if kept is not None:
                return cmd_kept(kept, probe_all, cxx_findings)
            print("capi_abi_baseline_gate: a profile kept outside this tree is asked as --check or --write "
                  "--profile-file PATH --baselines DIR [--target T]..., --write with [--reason R]", file=sys.stderr)
            return 2
        if not args or args[0] in ("--check", "--against"):
            against = args[args.index("--against") + 1] if "--against" in args else None
            return cmd_check(against)
        if args == ["--write"] or (len(args) == 3 and args[:2] == ["--write", "--reason"]):
            return cmd_write(args[2] if len(args) == 3 else None)
        if len(args) == 4 and args[0] == "--restate" and args[1].isdigit() and args[2] == "--reason":
            return cmd_restate(int(args[1]), args[3])
        if args == ["--filing-reads"]:
            return filing_reads()
        if args == ["--macros"]:
            return cmd_macros()
        if len(args) == 2 and args[0] == "--macros" and all(args[1].partition("..")[::2]):
            return cmd_macros_added(*args[1].partition("..")[::2])
        if args[0] == "--selftest":
            return cmd_selftest()
        if args[0] == "--compare" and (len(args) == 3 or (len(args) == 5 and args[3] == "--out")):
            return cmd_compare(pathlib.Path(args[1]), pathlib.Path(args[2]),
                               pathlib.Path(args[4]) if len(args) == 5 else None)
        if args[0] == "--extract":
            opts = dict(zip(args[1::2], args[2::2]))
            if len(args) == 5 and set(opts) == {"--population", "--out"}:
                return cmd_extract(pathlib.Path(opts["--population"]), pathlib.Path(opts["--out"]))
    except Refusal as err:
        print(f"capi_abi_baseline_gate: FAIL {err}")
        return 1
    print(__doc__)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
