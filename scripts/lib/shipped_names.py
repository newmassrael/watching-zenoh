#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R4828 (debt-capi-shipped-library-carries-source-paths) -- the check that a packaged file holds no
path of its build and no internal name (docs/design/capi-library-build.md section 3.4).

    shipped_names.py --check PATH... [--own NAME]... [--internal NAME]... [--names-file FILE]
    shipped_names.py --uninhabited PATH...
    shipped_names.py --release-image PATH...
    shipped_names.py --imports PATH...
    shipped_names.py --selftest

A file a deployer receives (a C library, its import library, a header) is read as text the way
`strings` reads it, every run of four printable characters or more, as ASCII and as UTF-16LE, and
each run is held to the rules below. A finding names the file, the rule and the run. A directory is
checked file by file.

* A path of the build: a mapped prefix or file left as it was (the packaging rule's list of
  `build_normalization.py`, given by the caller), a drive or home path, the cargo home, the
  toolchain's own home, a directory of this repository (`crates/`, `scripts/`, `third-party/`), or a
  source file name (`.rs`, `.py`, `.ld`). The toolchain's library sources are the toolchain's
  public names (`library/core/src/...` under the virtual root of the pinned toolchain's commit or
  under the packaging rule's neutral name, which the toolchain cannot list file by file) and are
  not a finding, for the crates of its library a packaged library links (`TOOLCHAIN_LINKED_CRATES`;
  another, such as `test`, and any crate under another commit's root, is a finding); nor are the
  sources of the published crates its prebuilt libraries are built from, which the toolchain names
  under `/cargo/registry/<index>/<crate>-<version>/` and a library that links `std` carries, for the directories
  the pinned toolchain's own prebuilt libraries name there (another version, or another crate, is a
  finding). A root is read wherever it stands in a run: a string's bytes carry no end, so a run
  is the strings the linker laid one after another, and the root is the toolchain's by its own
  words, not by what comes before it. `--selftest` holds every source path the pinned toolchain's
  prebuilt Windows libraries name, and every run they hold one in, read from them as `strings` reads
  them, to this rule.
* An internal name: by default the names of the path packages of the library's graph in both
  spellings (wz's crates and the trees vendored beside them), and the names of the engine's
  machines (`wz-<word>` standing alone), and the C surface of the tests' simulated world
  (`zext_internal_sim_world_*`), which a library built for a deployer never compiles; a caller adds
  its own. The library's own names (its file name as the export directory and the import library
  record it) are not a finding.
* In an ELF, a symbol table (`.symtab`) or a debug section: a packaged library keeps its exports
  (`.dynsym`) alone, and its debug information is kept apart (owner, 2026-12-01).
* In an ELF, a strong symbol it leaves undefined that no library it needs defined, by that
  library's symbol version (`elf_facts.unbound_imports`): a program that links the library must
  define it, and a linker refuses the program that does not (a Rust crate's link-time hook, such as
  `critical-section`'s `_critical_section_1_0_acquire`, left by a graph that links no
  implementation of it). A platform whose C library gives its symbols no versions says nothing this
  way, so there the caller hands over what each needed library exports, read from the SDK
  (`Rule.exports`): a symbol none of them exports is the finding, and one that only a library that
  could not be read might export is said to be not measured (`judged_imports`). Every build of a C library a program links is held to this rule alone,
  a debug one too (`--imports`), against its row of `deploy/library_imports.json`: the symbols it
  leaves to the program on purpose, and a library with no row is refused.
* In a packaged text a program or a tool reads (a header, a configuration file; `text_findings`),
  besides the rules above: a directory of the source tree a citation names (`vendor/`, `docs/`,
  `deploy/`), and the name of a file the package carries under another name (wz's extension header
  renamed by the package).
* In every file a package carries, its name included (`core_name_findings`): the core's own names,
  read by three rules
  (`CORE_NAME_RULES`): `wz` as a word in either case, alone or after `lib`; `wz` or `Wz` as a
  word of a camel-case name; and the repository's name in any case and spelling. A text is read line
  by line, any other file (a library, an import library) in its maximal runs of the characters a
  name is written in, four bytes or more, as ASCII and as UTF-16LE (`token_runs`), so its exports,
  its imports and its strings alike, and, for `wz` as a word of a sentence (`wz: the link ...`), which
  is no such run, beside a space and the word next to it (`sentence_names`). The code sections of a PE
  image, of an ELF and of each member of a static or an import library are not read, their
  instructions being no text (`outside_code`); an overlay is, and a file whose code cannot be told apart from the rest (code over its headers or
  another section, or holding a directory a name is read from) is read whole. Nor is one of AES's eight
  round tables read (`outside_aes_tables`), which Mbed TLS keeps as constants
  (`MBEDTLS_AES_ROM_TABLES`) among an image's strings: their words are public arithmetic on the cipher's
  S-box, and the one of the S-box's 0x2D is 'wZ--', '-wZ-' and '--wZ' in three of them. No name is missed
  by it: only a whole table is left unread, its 1024 bytes each what the arithmetic gives, so a name laid
  over any byte of one, or beside it, leaves bytes that are no table or stands outside it, and is read.
  Only the package's own words are no finding: the names its maker gives it (its libraries, its header,
  its crate) and the licence it carries.
  A file a text carries in a `data:` URI is read as what the URI decodes to and not as the letters it
  is written in (`text_parts`), here and by the three rules below: a PNG in its texts, as they are or
  compressed, and in every chunk that is not its pixels or a number of its own (`png_texts`); a text,
  an SVG image among them, as any text of the package is, the URIs it carries in turn too. One that does
  not decode, or decodes to anything else, is a finding, since nothing says what it holds.
* In a text the core writes for a package (`design_word_path_findings`): a word of the core's own
  design (`DESIGN_WORDS`): a rule's id, 'door' for a function, a path of its design documents.
  Another project's text the package carries (zenoh-pico's headers) is not read.
* In a text of a library's contract, which capi_manual.py reads (its headers and the examples a
  package carries; `implementation_words`), and in every text the core writes for a package, which
  pico_windows_package.py reads (`implementation_word_path_findings`): a word of the core's own
  implementation (`IMPLEMENTATION_WORDS`): the name of an engine, the core's words for what runs a
  session and for the end of a link in it, the language the library is written in, a component of
  the library and a file of a library's sources; and what the other builds of the library do
  (`every other library`), since a text speaks of the library it comes with.
* These words and those of the two rules beside this one are read over the lines a text is wrapped
  at (`unwrapped`), the `*` or `//` a line of a comment opens with among them, so a phrase two lines
  hold is found, at the line it starts on.
* In the same texts, read by the same two (`verification_words`,
  `verification_word_path_findings`): a word of the core's own verification
  (`VERIFICATION_WORDS`): its continuous integration and its runs, a check it runs on itself (a
  gate, a lane), a tool of its own, the landing that took a change in, its own record of the ABI, and
  the library's own tests and their files.
* The compiler's message for a value of a type that has none (`attempted to instantiate uninhabited
  type`): an unoptimised build keeps it wherever its code declares such a value made, naming the
  type by its crate's path, and no type that has no value may reach such code in any image (owner,
  2026-12-02). A debug image, which keeps its paths and symbols, is held to this rule alone
  (`--uninhabited`).
* In the release image of a library without `std` (`release_image_findings`, `--release-image`),
  besides the rules above: what tells a reader the toolchain it was built with and how it is made
  (owner, 2026-12-15), which the rules above leave to the toolchain as its public names: the
  toolchain's virtual root (`/rustc/<commit>`), a source path of the toolchain's library under any
  root, and the start of a panic's report (`panicked at`). Each is the place of a panic or its
  report, which such a library's panic handler does not read in a release build, so none is linked.
  A build that asks for the report (`panic-report-formatted`) keeps them by design and is not held
  to this rule.
* In the symbols of a Windows library (`symbol_findings`), which are kept beside the package and name
  its functions by design: a directory of the build, in any case and by either separator. The
  library's identity is a digest of them, so one such name makes the library another in another
  directory.

Exit 0 when nothing is found, 1 on a finding, 2 on a refusal.
"""

from __future__ import annotations

import argparse
import base64
import binascii
import bisect
import functools
import hashlib
import itertools
import json
import os
import pathlib
import re
import struct
import sys
import tempfile
import tracemalloc
import zlib
from collections.abc import Callable, Iterable, Iterator, Mapping
from dataclasses import dataclass
from urllib.parse import unquote_to_bytes

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import build_normalization  # noqa: E402  (the packaging rule and the library's graph)
import elf_facts  # noqa: E402  (the one reader of an ELF's sections)
import pdb_facts  # noqa: E402  (the one reader of a PDB's streams)

#: The shortest run read, as `strings` reads by default.
MIN_RUN = 4
#: Findings printed for one file and rule before the rest are counted.
SHOWN = 5
#: The most bytes of a text of the symbols a finding shows.
SHOWN_TEXT = 200
SHT_SYMTAB = 2

_ASCII_RUN = re.compile(rb"[\x20-\x7e]{%d,}" % MIN_RUN)
_UTF16_RUN = re.compile(rb"(?:[\x20-\x7e]\x00){%d,}" % MIN_RUN)

#: (rule, pattern) of a path of the build in a run.
PATH_RULES: tuple[tuple[str, re.Pattern[str]], ...] = (
    # A drive, then a directory named under it: a build's paths are always that deep, and a run of
    # five bytes of a library's data that happens to read `A:\$4` is not one.
    ("a drive path", re.compile(r"(?<![A-Za-z0-9])[A-Za-z]:[\\/][A-Za-z0-9_.$ -]+[\\/]")),
    ("a home directory", re.compile(r"(?<![A-Za-z0-9_.-])/(?:home|Users|root)/")),
    ("the cargo home or a toolchain home",
     re.compile(r"[\\/]\.cargo[\\/]|registry[\\/]src[\\/]|git[\\/]checkouts[\\/]|[\\/]\.rustup[\\/]")),
    ("a directory of the repository",
     re.compile(r"(?<![A-Za-z0-9_.-])(?:crates|scripts|third-party)[\\/][A-Za-z0-9_.-]")),
)
SOURCE_FILE = re.compile(r"[A-Za-z0-9_-]+\.(?:rs|py|ld)(?![A-Za-z0-9_])")
#: The crates of the toolchain's library a packaged library links, by their directories under its
#: `library/`: `core` and `alloc`, and the prebuilt standard library with the crates of the
#: toolchain it is linked from (`compiler-builtins` is that crate's directory). The panic runtime is
#: one: the prebuilt `std`'s own thread cleanup names `panic_abort`'s `__rust_panic_cleanup`, so a
#: library that links `std` with `panic = "abort"` carries that function's panic location. A crate
#: of the library no packaged library links (`test`, `proc_macro`) is not one.
TOOLCHAIN_LINKED_CRATES = ("core", "alloc", "std", "compiler-builtins", "panic_abort", "panic_unwind",
                           "unwind", "std_detect", "windows_link")
#: The root the toolchain's own build names the sources of the published crates its prebuilt
#: libraries are built from by, which a library that links `std` (the split form's additional
#: library) carries with it.
TOOLCHAIN_DEPS_ROOT = "/cargo/registry/"
#: That root, with the name cargo gives the index the crates are from.
TOOLCHAIN_DEPS = re.escape(TOOLCHAIN_DEPS_ROOT) + r"[0-9a-f]{16}[\\/]"
#: A directory under `TOOLCHAIN_DEPS` as a prebuilt library names it: a crate and its version.
TOOLCHAIN_DEP = re.compile(TOOLCHAIN_DEPS.encode("ascii")
                           + rb"([A-Za-z0-9_.-]+-[0-9]+\.[0-9]+\.[0-9]+[A-Za-z0-9_.+-]*)[\\/]")
#: The Windows targets of the package (`pico_windows_package.py --arch`), whose prebuilt libraries
#: `--selftest` reads.
WINDOWS_TARGETS = ("x86_64-pc-windows-msvc", "i686-pc-windows-msvc")


def toolchain_library(commit: str | None, deps: Iterable[str] = ()) -> re.Pattern[str]:
    """The toolchain's library sources of `TOOLCHAIN_LINKED_CRATES`, under the packaging rule's
    token for the toolchain's root or under the virtual root `/rustc/<commit>` of the toolchain of
    `commit` (none when it is None), and the sources under `TOOLCHAIN_DEPS` in the directories
    `deps` (`toolchain_deps`). No root asks what stands before it (module doc)."""
    roots = [re.escape(build_normalization.ship_role_token(build_normalization.SHIP_TOOLCHAIN_ROLE))]
    if commit:
        roots.append(re.escape(f"/rustc/{commit}"))
    crates = "|".join(re.escape(crate) for crate in TOOLCHAIN_LINKED_CRATES)
    library = r"(?:" + "|".join(roots) + r")[\\/]library[\\/](?:" + crates + r")[\\/]"
    named = sorted(set(deps))
    if not named:
        return re.compile(library)
    return re.compile(library + r"|" + TOOLCHAIN_DEPS + r"(?:"
                      + "|".join(re.escape(dep) for dep in named) + r")[\\/]")


def toolchain_deps(data: bytes) -> set[str]:
    """The directories `<crate>-<version>` under `TOOLCHAIN_DEPS` the bytes of a prebuilt
    library of the toolchain name."""
    return {match.group(1).decode("ascii") for match in TOOLCHAIN_DEP.finditer(data)}


@functools.lru_cache(maxsize=None)
def pinned_toolchain_facts() -> tuple[str | None, str | None]:
    """The sysroot and the commit of the toolchain this checkout pins (`rust-toolchain.toml`), as
    its compiler states them, so the toolchain's roots move with the pin; None for what no compiler
    states."""
    return build_normalization.rustc_facts(build_normalization.CHECKOUT)


@functools.lru_cache(maxsize=None)
def pinned_toolchain_deps() -> tuple[str, ...]:
    """`toolchain_deps` of every prebuilt library of every target of the pinned toolchain, which
    are the libraries a packaged library of any of them links; none when no compiler states its
    sysroot, so their sources are then a finding."""
    sysroot = pinned_toolchain_facts()[0]
    if not sysroot:
        return ()
    found: set[str] = set()
    for rlib in sorted(pathlib.Path(sysroot, "lib", "rustlib").glob("*/lib/*.rlib")):
        found |= toolchain_deps(rlib.read_bytes())
    return tuple(sorted(found))


@functools.lru_cache(maxsize=None)
def pinned_toolchain_library() -> re.Pattern[str]:
    """`toolchain_library` of the pinned toolchain."""
    return toolchain_library(pinned_toolchain_facts()[1], pinned_toolchain_deps())


#: The compiler's message for a value of a type that has none, which an unoptimised build keeps where
#: its code declares one made (`MaybeUninit::assume_init` of such a type), the type named after it.
UNINHABITED = re.compile(r"attempted to instantiate uninhabited type")
UNINHABITED_KIND = "the compiler's message for a value of a type that has none"
#: (rule, pattern) of what the release image of a library without `std` holds none of
#: (`release_image_findings`): the toolchain's virtual root, under which its prebuilt library names
#: its sources; a source path of the toolchain's library under any root, the packaging rule's
#: neutral name included, since the path itself names the language; and the start of the line a
#: panic handler writes, its own and `core`'s.
RELEASE_IMAGE_RULES: tuple[tuple[str, re.Pattern[str]], ...] = (
    ("the toolchain's virtual root", re.compile(r"/rustc/[0-9a-f]{7,40}(?![0-9a-f])")),
    ("a source path of the toolchain's library",
     re.compile(r"(?<![A-Za-z0-9_])library[\\/](?:core|alloc|std|compiler_builtins)[\\/]src[\\/]")),
    ("the start of a panic's report", re.compile(r"panicked at")),
)
#: The names of the engine's machines, `wz-<word>` standing alone (not inside a longer word), and a
#: vendor keyword in the core's name (`x-<core>-<word>`), whose public namespace is the extension's.
INTERNAL_PATTERNS: tuple[str, ...] = (
    r"(?<![A-Za-z0-9_-])(?:x-)?wz-[a-z][a-z0-9]*(?:-[a-z0-9]+)*",
    # The C surface of the tests' simulated world, which only a test build compiles.
    r"(?<![A-Za-z0-9_])zext_internal_sim_world_[A-Za-z0-9_]*",
)


#: The core's own names, which no file of a package holds (`core_name_findings`), read by three
#: rules: `wz` as a word in either case, alone or
#: after `lib`; `wz` or `Wz` as the first word of a camel-case name, or `Wz` as a later one; and the
#: repository's name in any case and spelling.
CORE_NAME_RULES: tuple[re.Pattern[str], ...] = (
    re.compile(r"(?<![A-Za-z0-9])(?:lib)?[Ww][Zz](?![A-Za-z])"),
    re.compile(r"(?<![A-Za-z0-9])[Ww][Zz](?=[A-Z][a-z])|(?<=[a-z0-9])Wz(?=[A-Z])"),
    re.compile(r"(?i)watching[-_ ]?zenoh"),
)
CORE_NAME_KIND = "a name of the core"
#: A run of a file that is not text the core-name rules read, as those rules read one: a
#: maximal run of the characters a name is written in, four bytes or more, as ASCII and as UTF-16LE
#: (two characters there).
_TOKEN_RUN = re.compile(rb"[A-Za-z0-9_.:$-]{4,}")
_TOKEN_RUN_UTF16 = re.compile(rb"(?:[A-Za-z0-9_.:$-]\x00){2,}")
#: `wz` as a word of a sentence a file that is not text holds: a space and two letters of the next
#: word on one side of it (of the two next, after an article), punctuation between them or not. The
#: word alone is under the four bytes a run of `_TOKEN_RUN` takes, and a compiler lays one string
#: right after another with nothing between them, so a letter before the name (`the interfacewz: `)
#: does not end it; bytes that are no text hold a space and a word there by no chance worth counting.
_SENTENCE_NAME = re.compile(r"(?<![_.:$-])[Ww][Zz](?=[.:,;)]{0,2} [(\[{<`'\"#]{0,2}(?:[A-Za-z]{2}|[AaI] [A-Za-z]))"
                            r"|(?<=[A-Za-z]{2} )[(\[{<`'\"]?[Ww][Zz](?![A-Za-z0-9_$-]|[.:][A-Za-z0-9])")
#: The directories of the source tree a citation in a packaged text names; the ones every packaged
#: file is held to (`PATH_RULES`) are found there already.
SOURCE_DIRECTORY = re.compile(r"(?<![A-Za-z0-9_.-])(?:vendor|docs|deploy)[\\/][A-Za-z0-9_.-]")
SOURCE_DIRECTORY_KIND = "a directory of the source tree"
ABSENT_KIND = "a file the package carries under another name"
#: The words of the core's own design, which no text the core writes for a package says: a
#: program's author has the package and not the core's design documents. A rule's id names a row of
#: those documents, "door" is their word for what the headers declare, a function, a path under
#: docs/design/ is one of them, and a round (R2300, R311y748, Round 2300) or an item of the debt
#: register names a row of the core's own record. A name that spells the word inside it (the capability switch-doors)
#: is a name and not the word.
DESIGN_WORDS: tuple[tuple[re.Pattern[str], str], ...] = (
    (re.compile(r"\b[Rr]ules? [A-Z][0-9]+[a-z]?(?:(?:,| and|, and) [A-Z][0-9]+[a-z]?)*\b"),
     "the id of a rule of the core's design; say what the rule asks"),
    (re.compile(r"(?<![\w-])doors?(?![\w-])", re.I), "the core's word for a function; say function"),
    (re.compile(r"\bdocs/design/"), "a design document of the core, which no package carries"),
    (re.compile(r"(?<![\w-])(?:R[0-9]{3,5}(?:[a-z][0-9]*)?|[Rr]ound [0-9]{3,5}[a-z]?)(?![\w-])"),
     "a round of the core's record; say what it decided"),
    (re.compile(r"\b[Oo]pen[- ]debt\b|\bdebt item\b"), "an item of the core's debt register"),
)
DESIGN_WORD_KIND = "a word of the core's design"
#: The words of the core's own implementation, which no text of a library's contract says: its
#: headers and the examples its package carries are what another implementation of the same contract
#: is held to and what a program's author reads, so they state a behaviour by the capability, the
#: policy or the value that states it, and never by the engine that runs a session, the language
#: the library is written in, a component of it or a file of its sources, or of another library's
#: (src/..., which says how that library does it, not what a program sees). A name that spells a
#: word inside it (the cargo feature engine-tokio, a capability) is a name and not the word.
IMPLEMENTATION_WORDS: tuple[tuple[re.Pattern[str], str], ...] = (
    (re.compile(r"(?<![\w-])(?:tokio|cooperative|coop)(?![\w-])", re.I),
     "the name of an engine of the core's; state the behaviour by a capability or a policy"),
    (re.compile(r"(?<![\w-])engines?(?![\w-])", re.I),
     "the core's word for what runs a session; say the library or the session"),
    # `faces_up`, a member a header declares, read with its underscore a space, is a name; so is a
    # limit's id, which is in capitals.
    (re.compile(r"(?<![\w-])(?:[Mm]ax[ _])?[Ff]aces?(?![\w-]| up\b)"),
     "the core's word for the end of a link; say the link or the node"),
    (re.compile(r"(?i:(?<![\w-])(?:every|any|all|most|in) other (?:librar(?:y|ies)|builds?)(?![\w-]))"),
     "what another build of the library does; say what this one does, or the condition it does it under"),
    (re.compile(r"(?<![\w-])(?:rust|rustc|cargo|crates?)(?![\w-])", re.I),
     "the language the library is written in; say what a program sees"),
    (re.compile(r"(?<![\w-])(?:sce|statecharts?|scxml)(?![\w-])", re.I),
     "a component of the library; say what it does"),
    (re.compile(r"(?<![\w./-])(?:src|vendor)/[\w./-]*\w"),
     "a file of a library's sources; say what that library does"),
)
IMPLEMENTATION_WORD_KIND = "a word of the core's implementation"
#: The words of the core's own verification, which no text of a package says: a program's author
#: has the package and not the runs that judged it, so a text states what the code does and what a
#: run of it shows, never the continuous integration and its runs, a check the core runs on itself
#: (a gate, a lane), a tool of the core's, the landing that took a change in, the core's own record
#: of its ABI, or the library's own tests and their files. A name that spells a word inside it (the
#: capability link-history-gate, a delivery lane, a hosted node) is a name and not the word.
VERIFICATION_WORDS: tuple[tuple[re.Pattern[str], str], ...] = (
    (re.compile(r"(?<![\w-])CI(?![\w-])"
                r"|(?i:(?<![\w-])(?:continuous integration|workflows?|hosted (?:runs?|jobs?|builds?))(?![\w-]))"),
     "the core's continuous integration and its runs; say what the library does"),
    (re.compile(r"(?i:(?<![\w-])(?:ABI|layout|CI|landing|release|static|size|push|pre-push|verification|test)"
                r" (?:gates?|lanes?)(?![\w-]))"),
     "a check the core runs on itself; say what it holds a program to"),
    (re.compile(r"(?<![\w./-])(?:bx|verify-once|run-ci|land\.sh|(?i:selftest))(?![\w-])"),
     "a tool of the core's own; say what the library does"),
    (re.compile(r"(?i:(?<![\w-])(?:landings?|landed)(?![\w-]))"),
     "the core's taking in of a change; say what a program sees"),
    (re.compile(r"(?i:(?<![\w-])register of (?:the|this library's|its) ABI(?![\w-]))"),
     "the core's own record of its ABI; say what the header states"),
    (re.compile(r"(?i:(?<![\w-])pinned (?:checkouts?|trees?)(?![\w-]))"),
     "the core's own checkout of another project; name the release the library is built against"),
    (re.compile(r"(?i:(?<![\w-])(?:(?:the library's own|our) (?:tests?|checks?)"
                r"|(?:unit|integration|package|regression|differential) tests?"
                r"|test (?:programs?|harness(?:es)?|suites?|runners?|runs?|legs?)|the tests?)(?![\w-]))"),
     "the library's own tests; say what the code does and what a run of it shows"),
    (re.compile(r"(?<![\w./-])tests/[\w./-]*\w"),
     "a file of the library's own tests; name it as the package carries it"),
)
VERIFICATION_WORD_KIND = "a word of the core's verification"
BARE_RULE = "the id of a rule of the core's design, named bare; say what the rule asks"


@dataclass(frozen=True)
class Rule:
    """What a packaged file must not hold: the mapped paths of its build (`forbidden`), the
    internal names (`internal`, plus `patterns`), except the library's own names (`own`)."""
    forbidden: tuple[str, ...] = ()
    internal: tuple[str, ...] = ()
    own: tuple[str, ...] = ()
    patterns: tuple[str, ...] = INTERNAL_PATTERNS
    #: The toolchain's public sources (`toolchain_library`); the pinned toolchain's when None.
    toolchain: re.Pattern[str] | None = None
    #: What each library the file needs exports, by SONAME, None for one that could not be read
    #: (`judged_imports`): for a platform whose C library gives its symbols no versions, and None itself
    #: for every other, whose files name the version of each symbol they bind.
    exports: Mapping[str, frozenset[str] | None] | None = None


def runs(data: bytes) -> list[str]:
    """Every run of printable characters in `data`, as ASCII and as UTF-16LE."""
    found = [m.group().decode("ascii") for m in _ASCII_RUN.finditer(data)]
    found += [m.group().decode("utf-16-le") for m in _UTF16_RUN.finditer(data)]
    return found


def _own_spans(run: str, own: Iterable[str]) -> list[tuple[int, int]]:
    spans = []
    for name in own:
        start = run.find(name)
        while start >= 0:
            spans.append((start, start + len(name)))
            start = run.find(name, start + 1)
    return spans


def _inside(span: tuple[int, int], spans: list[tuple[int, int]]) -> bool:
    return any(lo <= span[0] and span[1] <= hi for lo, hi in spans)


@functools.lru_cache(maxsize=None)
def _name_pattern(name: str) -> re.Pattern[str]:
    """`name` standing as a name: no letter or digit on either side, so a crate's name inside a
    longer word (`ring` in `string`) is not that name, while one joined by `_`, `-` or `.`
    (`__IMPORT_DESCRIPTOR_wz_capi_pico`, `ring_core_0_17`) still is."""
    return re.compile(r"(?<![A-Za-z0-9])" + re.escape(name) + r"(?![A-Za-z0-9])")


def run_findings(run: str, rule: Rule) -> list[tuple[str, str]]:
    """(rule, what matched) of one run, the mapped paths of the build apart (`findings`)."""
    out: list[tuple[str, str]] = []
    toolchain = bool((rule.toolchain or pinned_toolchain_library()).search(run))
    for what, pattern in PATH_RULES:
        # The toolchain's library sources are its public names: a `crates` directory inside them
        # (core's stdarch) is the toolchain's, not one of the repository.
        if toolchain and what == "a directory of the repository":
            continue
        if pattern.search(run):
            out.append((what, run))
    if not toolchain:
        match = SOURCE_FILE.search(run)
        if match:
            out.append(("a source file name", match.group()))
    uninhabited = UNINHABITED.search(run)
    if uninhabited:
        out.append((UNINHABITED_KIND, run[uninhabited.start():]))
    own = _own_spans(run, rule.own)
    for name in rule.internal:
        if name in rule.own:
            continue
        for match in _name_pattern(name).finditer(run):
            if not _inside(match.span(), own):
                out.append(("an internal name", name))
                break
    for pattern in rule.patterns:
        for match in re.finditer(pattern, run):
            if not _inside(match.span(), own):
                out.append(("an internal name", match.group()))
    return out


#: The finding of a symbol a library leaves to the program that links it (`import_findings`).
IMPORT_KIND = "a symbol no library it needs defines, which a program linking it must"


#: The C libraries a program links and the symbols each leaves to it (`read_import_table`).
IMPORT_TABLE = pathlib.Path(__file__).resolve().parents[2] / "deploy" / "library_imports.json"
IMPORT_SCHEMA = "wz-library-imports/1"


def judged_imports(data: bytes, left: frozenset[str] = frozenset(),
                   exports: Mapping[str, frozenset[str] | None] | None = None) -> tuple[list[str], list[str]]:
    """The findings of the symbols an ELF leaves to the program that links it, and what could not be
    measured of them; nothing for another format.

    Each strong symbol it leaves undefined with no version of a library it needs
    (`elf_facts.unbound_imports`) is a finding, but those its library's row leaves to the program
    (`left`). With `exports` (`Rule.exports`) such a symbol is held to what the libraries the file needs
    export: one of them exports it and it is none, every one was read and none does and it is a finding,
    and otherwise whether one defines it is not measured, which is said and is no pass."""
    if not data.startswith(b"\x7fELF"):
        return [], []
    try:
        names = [name for name in elf_facts.unbound_imports(data) if name not in left]
        needed = elf_facts.dynamic_facts(data)["needed"] if exports is not None else []
    except elf_facts.ElfError as err:
        return [f"an ELF that cannot be read: {err}"], []
    if exports is not None:
        read = [exports.get(library) for library in needed]
        names = [name for name in names if not any(library and name in library for library in read)]
        unread = [library for library, symbols in zip(needed, read) if symbols is None]
        if unread:
            return [], [f"whether a library it needs defines {name!r}: {', '.join(unread)} could not be read"
                        for name in names]
    return [f"{IMPORT_KIND}: {name!r}" for name in names], []


def import_findings(data: bytes, left: frozenset[str] = frozenset(),
                    exports: Mapping[str, frozenset[str] | None] | None = None) -> list[str]:
    """The findings of `judged_imports` alone."""
    return judged_imports(data, left, exports)[0]


def read_import_table(text: str) -> dict[str, frozenset[str]]:
    """Each library's file name and the symbols its row leaves to the program, from the text of
    `deploy/library_imports.json`; `ValueError` for a table not in its form."""
    table = json.loads(text)
    if not isinstance(table, dict) or set(table) != {"about", "schema", "libraries"}:
        raise ValueError("the table's keys are not about, schema and libraries")
    if table["schema"] != IMPORT_SCHEMA:
        raise ValueError(f"the table's schema is {table['schema']!r}, not {IMPORT_SCHEMA!r}")
    rows = table["libraries"]
    if not isinstance(rows, dict) or not rows:
        raise ValueError("the table names no library")
    out: dict[str, frozenset[str]] = {}
    for name, row in rows.items():
        left = row.get("left_to_the_program") if isinstance(row, dict) and set(row) == {"left_to_the_program"} else None
        if not isinstance(left, list) or not all(isinstance(s, str) and s for s in left) or left != sorted(set(left)):
            raise ValueError(f"{name}: its row is not one sorted list of names, left_to_the_program")
        out[name] = frozenset(left)
    return out


def elf_findings(data: bytes, exports: Mapping[str, frozenset[str] | None] | None = None) -> list[str]:
    """A symbol table or a debug section of an ELF, and each symbol it leaves to the program that
    links it (`import_findings`, `exports` with it); nothing for another format."""
    if not data.startswith(b"\x7fELF"):
        return []
    try:
        secs = elf_facts.sections(data)
    except elf_facts.ElfError as err:
        return [f"an ELF that cannot be read: {err}"]
    return [f"the section {s.name}, which a packaged library does not keep" for s in secs
            if s.kind == SHT_SYMTAB or s.name.startswith((".debug", ".zdebug"))] + import_findings(data, exports=exports)


def findings(data: bytes, rule: Rule, what: str) -> list[str]:
    """The findings of the bytes of the packaged file named `what`."""
    out = [f"{what}: {finding}" for finding in elf_findings(data, rule.exports)]
    # Read once over the bytes, not run by run: the list is thousands of paths.
    out += [f"{what}: a mapped path of the build: {path!r}"
            for path in build_normalization.ship_leaks(data, [(p, "") for p in rule.forbidden if p])]
    counted: dict[str, int] = {}
    for run in runs(data):
        for kind, matched in run_findings(run, rule):
            counted[kind] = counted.get(kind, 0) + 1
            if counted[kind] <= SHOWN:
                out.append(f"{what}: {kind}: {matched!r}")
    out += [f"{what}: {kind}: {count - SHOWN} more" for kind, count in counted.items() if count > SHOWN]
    return out


def build_directories(paths: Iterable[str]) -> list[str]:
    """The absolute paths of `paths` that lie under no other of them, as `symbol_findings` reads them:
    in lower case, by `\\`, with no separator after them."""
    folded = {path.replace("/", "\\").rstrip("\\").lower() for path in paths
              if re.match(r"[\\/]|[A-Za-z]:[\\/]", path)}
    kept: list[str] = []
    for path in sorted(folded - {""}, key=lambda path: (len(path), path)):
        if not any(path.startswith(f"{above}\\") for above in kept):
            kept.append(path)
    return kept


def directory_texts(parts: Iterable[bytes], directories: Iterable[str]) -> Iterator[tuple[str, str]]:
    """Each place the text `parts` hold end to end names one of `directories` (`build_directories`), as
    UTF-8 or as UTF-16LE: the directory, and the text from there. The places are those of the whole text,
    wherever its parts are cut, while no more is held than a part and what a place is read by: a part's
    last bytes are kept until what follows them is known."""
    patterns = {directory: re.compile(b"|".join(
        re.escape(directory.encode(encoding)) + rb"(?![a-z0-9_.-])" for encoding in ("utf-8", "utf-16-le")))
        for directory in directories}
    # A place is read by its name and the one byte after it, and shown by `SHOWN_TEXT`.
    reach = max([SHOWN_TEXT, *(len(directory.encode("utf-16-le")) + 1 for directory in patterns)])
    held, after = b"", dict.fromkeys(patterns, 0)
    for part in itertools.chain(parts, [None]):
        held += part or b""
        known = len(held) if part is None else len(held) - reach
        if known <= 0:
            continue
        folded = held.replace(b"/", b"\\").lower()
        for directory, pattern in patterns.items():
            for match in pattern.finditer(folded, after[directory]):
                if match.start() >= known:
                    break
                after[directory] = match.end()
                wide = match.end() - match.start() > len(directory.encode("utf-8"))
                text = held[match.start():match.start() + SHOWN_TEXT]
                yield directory, text.decode("utf-16-le" if wide else "utf-8", "replace").split("\0")[0]
        held = held[known:]
        after = {directory: max(0, end - known) for directory, end in after.items()}


def symbol_findings(path: pathlib.Path, rule: Rule) -> list[str]:
    """The directories of the build (`rule`'s mapped paths, `build_directories`) the symbols of a Windows
    library in the file `path` name, each once with the first text that holds it. Each stream is read as
    one text, since the container cuts a text at its blocks, and in any case and by either separator,
    since a compiler records a path as it was given it. A file that is no PDB is a finding."""
    what = path.name
    directories = build_directories(rule.forbidden)
    found: dict[str, tuple[int, str]] = {}
    with path.open("rb") as file:
        try:
            symbols = pdb_facts.MsfFile(file)
        except pdb_facts.PdbError as err:
            return [f"{what}: symbols that cannot be read: {err}"]
        for stream in range(len(symbols)):
            for directory, text in directory_texts(symbols.parts(stream), directories):
                count, first = found.get(directory, (0, text))
                found[directory] = (count + 1, first)
    return [f"{what}: a directory of the build in the symbols: {first!r}" + (f", {count} times" if count > 1 else "")
            for count, first in found.values()]


def uninhabited_findings(data: bytes, what: str) -> list[str]:
    """The compiler's messages for a value of a type that has none in the bytes of the image named
    `what`, each with the type it names, past `SHOWN` counted."""
    found = [run[m.start():] for run in runs(data) for m in [UNINHABITED.search(run)] if m]
    out = [f"{what}: {UNINHABITED_KIND}: {message!r}" for message in found[:SHOWN]]
    if len(found) > SHOWN:
        out.append(f"{what}: {UNINHABITED_KIND}: {len(found) - SHOWN} more")
    return out


def release_image_findings(data: bytes, what: str) -> list[str]:
    """What the bytes of the release image named `what` hold of `RELEASE_IMAGE_RULES`, each run
    once a rule and past `SHOWN` a rule counted."""
    counted: dict[str, int] = {}
    out: list[str] = []
    for run in runs(data):
        for kind, pattern in RELEASE_IMAGE_RULES:
            if pattern.search(run):
                counted[kind] = counted.get(kind, 0) + 1
                if counted[kind] <= SHOWN:
                    out.append(f"{what}: {kind}: {run!r}")
    out += [f"{what}: {kind}: {count - SHOWN} more" for kind, count in counted.items() if count > SHOWN]
    return out


def uninhabited_path_findings(path: pathlib.Path, root: pathlib.Path | None = None) -> list[str]:
    """`uninhabited_findings` of a file, or of every file under a directory, each named by its path
    from `root` (the path itself when not given)."""
    if path.is_dir():
        out: list[str] = []
        for child in sorted(p for p in path.rglob("*") if p.is_file()):
            out += uninhabited_path_findings(child, root or path)
        return out
    name = path.relative_to(root).as_posix() if root is not None else str(path)
    return uninhabited_findings(path.read_bytes(), name)


def path_findings(path: pathlib.Path, rule: Rule, root: pathlib.Path | None = None) -> list[str]:
    """The findings of a file, or of every file under a directory, each named by its path from
    `root` (the path itself when not given)."""
    if path.is_dir():
        out: list[str] = []
        for child in sorted(p for p in path.rglob("*") if p.is_file()):
            out += path_findings(child, rule, root or path)
        return out
    name = path.relative_to(root).as_posix() if root is not None else str(path)
    return findings(path.read_bytes(), rule, name)


@functools.lru_cache(maxsize=None)
def _file_pattern(name: str) -> re.Pattern[str]:
    """`name` standing as a file name: no letter, digit or `_` on either side."""
    return re.compile(r"(?<![A-Za-z0-9_])" + re.escape(name) + r"(?![A-Za-z0-9_])")


def core_names(text: str, own: Iterable[str] = ()) -> list[str]:
    """The core's names `text` holds (`CORE_NAME_RULES`), each rule's matches in order, a match
    inside one of the package's own words `own` apart."""
    found = [match for rule in CORE_NAME_RULES for match in rule.finditer(text)]
    if not found:
        return []
    spans = _own_spans(text, own)
    return [match.group() for match in found if not _inside(match.span(), spans)]


def token_runs(data: bytes) -> list[str]:
    """Every maximal run of the characters a name is written in, four bytes or more, as ASCII and
    as UTF-16LE: what the core-name rules read of a file that is not text."""
    found = [m.group().decode("ascii") for m in _TOKEN_RUN.finditer(data)]
    found += [m.group().decode("utf-16-le") for m in _TOKEN_RUN_UTF16.finditer(data)]
    return found


def sentence_names(data: bytes) -> list[tuple[str, str]]:
    """Each `wz` that is a word of a sentence in the bytes of a file that is not text (`_SENTENCE_NAME`),
    with the words it stands among, in the runs of printable characters `runs` reads."""
    return [(match.group()[-2:], run[max(0, match.start() - 40):match.end() + 60])
            for run in runs(data) for match in _SENTENCE_NAME.finditer(run)]


def is_text(data: bytes) -> bool:
    """Whether a file is text, read line by line: UTF-8 with no NUL byte."""
    if b"\x00" in data:
        return False
    try:
        data.decode("utf-8")
    except UnicodeDecodeError:
        return False
    return True


#: The start of a `data:` URI (RFC 2397) up to the comma its content follows: a media type and its
#: parameters, either left out, the last `base64` where the content is written so.
DATA_URI = re.compile(r"(?<![A-Za-z0-9_-])data:(?P<head>(?:[\w.+-]+/[\w.+-]+)?(?:;[\w.+-]+(?:=[^\s;,\"'<>()]*)?)*),",
                      re.ASCII | re.IGNORECASE)
#: Where the content of a URI ends that no quote opens; what is past it is read as the text it is.
DATA_URI_END = re.compile(r"[\s\"'`<>()&\\]")
UNREAD_URI_KIND = "a data: URI whose content cannot be read for names"
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
#: The chunks of a PNG that hold its pixels or numbers about them, and no text.
PNG_WORDLESS = frozenset({b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"cHRM", b"gAMA", b"sBIT", b"sRGB", b"cICP",
                          b"bKGD", b"hIST", b"pHYs", b"tIME", b"acTL", b"fcTL", b"fdAT"})
#: The most bytes a compressed text of an image is taken to, far past any an image of a manual has.
INFLATED_MOST = 1 << 26


def _inflated(data: bytes) -> bytes:
    """The whole zlib stream `data` decompressed; a ValueError where it is not one, whole and alone, or
    is past `INFLATED_MOST`."""
    stream = zlib.decompressobj()
    try:
        out = stream.decompress(data, INFLATED_MOST)
    except zlib.error as err:
        raise ValueError(f"a compressed text of the PNG does not decompress ({err})") from None
    if not stream.eof or stream.unused_data:
        raise ValueError("a compressed text of the PNG is cut short, too long or followed by other bytes")
    return out


def png_texts(data: bytes) -> list[str]:
    """The texts of the PNG `data`, each after its chunk's type: of `tEXt`, `zTXt` and `iTXt` the keyword and
    the text, decompressed where it is compressed; of any other chunk but those of `PNG_WORDLESS` its
    token runs (`token_runs`), a colour profile's decompressed. A ValueError where the chunks do not read
    to the end of the file by their lengths and check sums."""
    out: list[str] = []
    at, kind = len(PNG_MAGIC), b""
    while kind != b"IEND":
        if at + 12 > len(data):
            raise ValueError("the PNG ends before its IEND chunk")
        size, kind = struct.unpack_from(">I4s", data, at)
        body = data[at + 8:at + 8 + size]
        if at + 12 + size > len(data) or zlib.crc32(kind + body) != struct.unpack_from(">I", data, at + 8 + size)[0]:
            raise ValueError("a chunk of the PNG does not match its length or its check sum")
        at += 12 + size
        if kind in PNG_WORDLESS:
            continue
        name = kind.decode("latin-1")
        keyword, _, rest = body.partition(b"\0")
        if kind == b"tEXt":
            texts = [keyword.decode("latin-1"), rest.decode("latin-1")]
        elif kind == b"zTXt":
            texts = [keyword.decode("latin-1"), _inflated(rest[1:]).decode("latin-1")]
        elif kind == b"iTXt":
            language, _, more = rest[2:].partition(b"\0")
            translated, _, text = more.partition(b"\0")
            text = _inflated(text) if rest[:1] == b"\1" else text
            texts = [keyword.decode("latin-1"), language.decode("latin-1"), translated.decode("utf-8", "replace"),
                     text.decode("utf-8", "replace")]
        elif kind == b"iCCP":
            texts = [keyword.decode("latin-1"), *token_runs(_inflated(rest[1:]))]
        else:
            texts = token_runs(body)
        out += [f"{name}: {line}" for text in texts for line in text.splitlines()]
    if at != len(data):
        raise ValueError("bytes follow the PNG's IEND chunk")
    return out


def _uri_content(head: str, written: str) -> bytes:
    """The bytes the content `written` of a `data:` URI of the head `head` stands for, read as a browser
    reads it: percent codes first, then base64 past its white space, its padding there or not. A
    ValueError where it is no base64."""
    data = unquote_to_bytes(written)
    if not head.lower().endswith(";base64"):
        return data
    letters = b"".join(data.split()).rstrip(b"=")
    try:
        return base64.b64decode(letters + b"=" * (-len(letters) % 4), validate=True)
    except binascii.Error as err:
        raise ValueError(f"it is no base64 ({err})") from None


def text_parts(text: str) -> tuple[list[tuple[int, str]], list[tuple[int, str]]]:
    """(parts, unread) of a packaged text. The parts, each after the line of 'text' it stands at: the text
    itself with the content of each `data:` URI left out, its lines where they were, then the texts each
    URI holds: a PNG's (`png_texts`), or the parts of a text. The unread: the line of each URI whose content
    is neither or does not decode, with why. A URI a quote opens ends at the next one like it."""
    kept: list[str] = []
    held: list[tuple[int, str]] = []
    unread: list[tuple[int, str]] = []
    at = 0
    while (uri := DATA_URI.search(text, at)) is not None:
        opened = text[uri.start() - 1:uri.start()]
        ends = re.compile(f"[{opened}\\\\]") if opened in ("'", '"', "`") else DATA_URI_END
        end = found.start() if (found := ends.search(text, uri.end())) else len(text)
        written = text[uri.end():end]
        kept += [text[at:uri.end()], "\n" * written.count("\n")]
        line, at = text.count("\n", 0, uri.start()) + 1, end
        try:
            content = _uri_content(uri["head"], written)
            if content.startswith(PNG_MAGIC):
                held += [(line, said) for said in png_texts(content)]
            elif is_text(content):
                parts, left = text_parts(content.decode("utf-8"))
                held += [(line, part) for _, part in parts]
                unread += [(line, why) for _, why in left]
            else:
                raise ValueError("it is neither a PNG nor a text")
        except ValueError as err:
            unread.append((line, f"{uri.group()[:80]!r}: {err}"))
    return [(1, "".join([*kept, text[at:]])), *held], unread


#: The characteristics of a PE or COFF section that say it holds the machine's instructions
#: (`IMAGE_SCN_CNT_CODE`, `IMAGE_SCN_MEM_EXECUTE`).
PE_CODE_FLAGS = 0x00000020 | 0x20000000
#: The data directories of a PE image a name is read from: its exports, imports, resources, debug
#: directory, import address table and late imports. A code section that holds one (a link that
#: merged it there, `/MERGE`) is no code alone.
PE_NAMED_DIRECTORIES = (0, 1, 2, 6, 12, 13)
#: The machines of a COFF object a static or an import library holds: x86, x64, ARM64 and ARM.
COFF_MACHINES = frozenset({0x014C, 0x8664, 0xAA64, 0x01C4})
Span = tuple[int, int]


def _code_alone(code: list[Span], others: list[Span]) -> list[Span] | None:
    """`code` when no span of it overlaps another code span or a span of `others` (the headers, the
    section table, every other stored byte the file names); None, the file read whole, when one
    does. An empty span overlaps nothing."""
    every = code + others
    for i, (start, end) in enumerate(code):
        if any(j != i and start < other_end and other_start < end
               for j, (other_start, other_end) in enumerate(every)):
            return None
    return code


def pe_code_spans(data: bytes) -> list[Span] | None:
    """Where the stored bytes of each code section (`PE_CODE_FLAGS`) of the PE image `data` lie in
    the file, as (start, end): none for bytes that are no PE image (no `MZ` header pointing at the
    PE signature); None, the image read whole, when its optional header or section table cannot be
    read, or a code section lies past the file, over the headers or another section, or holds a
    directory a name is read from (`PE_NAMED_DIRECTORIES`). What follows the last section (an
    overlay, a signature) lies in no section and is read."""
    def word(at: int, size: int = 4) -> int:
        return int.from_bytes(data[at:at + size], "little")

    if len(data) < 0x40 or data[:2] != b"MZ":
        return []
    pe = word(0x3C)
    if data[pe:pe + 4] != b"PE\0\0":
        return []
    count, optional = word(pe + 6, 2), word(pe + 20, 2)
    opt = pe + 24
    table = opt + optional
    magic = word(opt, 2)
    if table + 40 * count > len(data) or optional < 64 or magic not in (0x10B, 0x20B):
        return None
    first = opt + (96 if magic == 0x10B else 112)
    if first > table:
        return None
    present = min(word(first - 4), (table - first) // 8)
    directories = [(word(first + 8 * i), word(first + 8 * i + 4)) for i in PE_NAMED_DIRECTORIES if i < present]
    code: list[Span] = []
    others: list[Span] = [(0, max(word(opt + 60), table + 40 * count))]
    for i in range(count):
        row = table + 40 * i
        address, in_memory, stored, start = word(row + 12), word(row + 8), word(row + 16), word(row + 20)
        if start + stored > len(data):
            return None
        if not word(row + 36) & PE_CODE_FLAGS:
            others.append((start, start + stored))
            continue
        if any(size and address <= at < address + max(in_memory, stored) for at, size in directories):
            return None
        code.append((start, start + stored))
    return _code_alone(code, others)


def coff_object_code_spans(data: bytes) -> list[Span] | None:
    """Where the stored bytes of each code section of the COFF object `data` (a member of a static
    or an import library) lie in it: none for bytes that are no such object (no machine of
    `COFF_MACHINES`: the short form an import library keeps a name in, a linker member); None, the
    member read whole, when its section table runs past it, or a code section lies past it or over
    its header, its section table, another section, a section's relocations or its symbol table."""
    def word(at: int, size: int = 4) -> int:
        return int.from_bytes(data[at:at + size], "little")

    if len(data) < 20 or word(0, 2) not in COFF_MACHINES:
        return []
    count, symbols, optional = word(2, 2), word(8), word(16, 2)
    table = 20 + optional
    if table + 40 * count > len(data):
        return None
    code: list[Span] = []
    others: list[Span] = [(0, table + 40 * count)] + ([(symbols, len(data))] if symbols else [])
    for i in range(count):
        row = table + 40 * i
        stored, start, relocations, relocated = word(row + 16), word(row + 20), word(row + 24), word(row + 32, 2)
        if start + stored > len(data):
            return None
        (code if word(row + 36) & PE_CODE_FLAGS else others).append((start, start + stored) if stored else (0, 0))
        if relocated:
            others.append((relocations, relocations + 10 * relocated))
    return _code_alone(code, others)


def elf_code_spans(data: bytes) -> list[Span] | None:
    """Where the bytes of each code section (`elf_facts.SHF_EXECINSTR`) of the ELF `data` lie in it,
    a section that stores no bytes in the file (`elf_facts.SHT_NOBITS`) left out: none for
    bytes that are no ELF; None, the file read whole, when its sections cannot be read
    (`elf_facts.sections`), or a code section lies over its header, its program or section header
    table, or another section's bytes."""
    if data[:4] != b"\x7fELF":
        return []
    try:
        sections = elf_facts.sections(data)
    except elf_facts.ElfError:
        return None
    end = "<" if data[5] == 1 else ">"
    if data[4] == 2:
        phoff, shoff = struct.unpack_from(end + "QQ", data, 0x20)
        header, phsize, phnum, shsize, shnum = struct.unpack_from(end + "HHHHH", data, 0x34)
    else:
        phoff, shoff = struct.unpack_from(end + "II", data, 0x1C)
        header, phsize, phnum, shsize, shnum = struct.unpack_from(end + "HHHHH", data, 0x28)
    code: list[Span] = []
    others: list[Span] = [(0, header), (phoff, phoff + phsize * phnum), (shoff, shoff + shsize * shnum)]
    for section in sections:
        if section.kind == elf_facts.SHT_NOBITS or not section.size:
            continue
        span = (section.offset, section.offset + section.size)
        if span[1] > len(data):
            return None
        (code if section.flags & elf_facts.SHF_EXECINSTR else others).append(span)
    return _code_alone(code, others)


def _blanked(data: bytes, spans: list[Span] | None, out: bytearray, at: int = 0) -> None:
    for start, end in spans or ():
        out[at + start:at + end] = bytes(end - start)


def outside_code(data: bytes) -> bytes:
    """`data` with the bytes of each code section made NUL, so no run crosses one: of a PE image
    (`pe_code_spans`), of an ELF (`elf_code_spans`), and of each member of an archive (a static or
    an import library), by that member's own section table (`coff_object_code_spans`,
    `elf_code_spans`). The machine's instructions are no text, and a run of them that spells a name
    (x86's `ja` and `cmp cl, [esp+0x24]` are `wz:L$$`) names nothing. Every other byte stays where
    it was: the headers, the constants and strings, the import and export tables, the resources, the
    debug directory, an overlay, an archive's own members and symbol tables. A file, or an archive's
    member, whose code cannot be told apart from the rest is read whole (the readers' None), and so is
    an archive whose member headers cannot be read."""
    out = bytearray(data)
    if data.startswith(b"!<arch>\n"):
        at = 8
        while at < len(data):
            head = data[at:at + 60]
            size = head[48:58].decode("ascii", "replace").strip()
            if len(head) < 60 or head[58:60] != b"`\n" or not size.isdigit() or at + 60 + int(size) > len(data):
                return data
            member = data[at + 60:at + 60 + int(size)]
            reader = elf_code_spans if member[:4] == b"\x7fELF" else coff_object_code_spans
            _blanked(member, reader(member), out, at + 60)
            at += 60 + int(size) + int(size) % 2
        return bytes(out)
    _blanked(data, pe_code_spans(data) if data[:2] == b"MZ" else elf_code_spans(data), out)
    return bytes(out)


@functools.lru_cache(maxsize=None)
def aes_tables() -> tuple[bytes, ...]:
    """AES's round tables as a little-endian image holds them: the four of encryption, then the four of
    decryption, each the 256 words of an S-box value times the column the round mixes it by (FIPS 197,
    5.1.3 and 5.3.3), a table's words its neighbour's rotated one byte."""
    def times(a: int, b: int) -> int:
        product = 0
        while b:
            if b & 1:
                product ^= a
            a = (a << 1) ^ (0x11B if a & 0x80 else 0)
            b >>= 1
        return product

    inverse = [0] + [next(b for b in range(1, 256) if times(a, b) == 1) for a in range(1, 256)]
    turned = [value | value << 8 for value in inverse]
    box = [(v >> 8 ^ v >> 7 ^ v >> 6 ^ v >> 5 ^ v >> 4 ^ 0x63) & 0xFF for v in turned]
    unbox = [0] * 256
    for at, value in enumerate(box):
        unbox[value] = at
    tables = []
    for values, column in ((box, (2, 1, 1, 3)), (unbox, (14, 9, 13, 11))):
        words = [bytes(times(value, by) for by in column) for value in values]
        tables += [b"".join(word[4 - turn:] + word[:4 - turn] for word in words) for turn in range(4)]
    return tuple(tables)


def outside_aes_tables(data: bytes) -> bytes:
    """`data` with the bytes of each whole round table of AES (`aes_tables`) made NUL, every other byte
    where it was."""
    for table in aes_tables():
        data = data.replace(table, bytes(len(table)))
    return data


def core_name_findings(data: bytes, what: str, own: Iterable[str] = (), *, content: bool = True) -> list[str]:
    """The core's names in the packaged file named `what` (its path in the package): in that name,
    and, when `content` (not for a file whose words are its maker's own, as the licence it carries),
    in its bytes, a text line by line, with the files its `data:` URIs carry read as those files are
    (`text_parts`) and one that cannot be read a finding, and any other file in its token runs (`token_runs`) and its
    sentences (`sentence_names`), a PE image's less its code (`outside_code`) and any one's less AES's
    tables (`outside_aes_tables`). The package's own words `own` apart; past `SHOWN` counted."""
    own = tuple(own)
    out = [f"{what}: {CORE_NAME_KIND} in the file's name: {name!r}" for name in core_names(what, own)]
    if not content:
        return out
    if is_text(data):
        found, unread = _core_names_of_text(_Read(data), own)
        out += [f"{what}:{line}: {UNREAD_URI_KIND}: {why}" for line, why in unread]
    else:
        read = outside_aes_tables(outside_code(data))
        found = (*((name, unit) for unit in token_runs(read) for name in core_names(unit, own)),
                 *sentence_names(read))
    out += [f"{what}: {CORE_NAME_KIND}: {name!r} in {unit.strip()[:120]!r}" for name, unit in found[:SHOWN]]
    if len(found) > SHOWN:
        out.append(f"{what}: {CORE_NAME_KIND}: {len(found) - SHOWN} more")
    return out


def core_name_path_findings(path: pathlib.Path, own: Iterable[str] = (), root: pathlib.Path | None = None,
                            names_only: Iterable[str] = ()) -> list[str]:
    """`core_name_findings` of a file, or of every file under a directory, each named by its path
    from `root` (the path itself when not given); a file whose path is in `names_only` is read for
    its name alone."""
    own, names_only = tuple(own), frozenset(names_only)
    if path.is_dir():
        out: list[str] = []
        for child in sorted(p for p in path.rglob("*") if p.is_file()):
            out += core_name_path_findings(child, own, root or path, names_only)
        return out
    name = path.relative_to(root).as_posix() if root is not None else str(path)
    return core_name_findings(path.read_bytes(), name, own, content=name not in names_only)


#: What a text is wrapped by: the end of a line and what opens the next, the `*` or `//` of a comment
#: among it. An empty line parts two sentences and is no wrap.
_WRAP = re.compile(r"[ \t]*\r?\n[ \t]*(?:\*(?!/)[ \t]*|//[/!]*[ \t]*)?(?=\S)")


def unwrapped(text: str) -> tuple[str, Callable[[int], int]]:
    """`text` with each wrap (`_WRAP`) one space, and the line of `text`, from 1, that an offset of
    that is of."""
    parts: list[str] = []
    starts, lines = [0], [1]
    at = length = 0
    for wrap in _WRAP.finditer(text):
        parts += [text[at:wrap.start()], " "]
        length += wrap.start() - at + 1
        starts.append(length)
        lines.append(lines[-1] + text.count("\n", at, wrap.end()))
        at = wrap.end()
    parts.append(text[at:])
    joined = "".join(parts)

    def line(offset: int) -> int:
        part = bisect.bisect_right(starts, offset) - 1
        return lines[part] + joined.count("\n", starts[part], offset)

    return joined, line


def _words_said(table: tuple[tuple[re.Pattern[str], str], ...], text: str) -> list[tuple[int, str, str]]:
    """(line, word, why) of each word of `table` in `text` as it reads unwrapped."""
    joined, line = unwrapped(text)
    return sorted((line(match.start()), match.group(0), why)
                  for pattern, why in table for match in pattern.finditer(joined))


def design_words(text: str, ids: Iterable[str] = ()) -> list[tuple[int, str, str]]:
    """(line, word, why) of each word of `DESIGN_WORDS` in `text`, and of each rule id of `ids` it
    names bare, outside those words; its lines counted from 1. A bare id is read only against the
    ids a caller gives, so a word that merely looks like one (C11, E2E) is not taken for one."""
    joined, line = unwrapped(text)
    found = []
    for pattern, why in DESIGN_WORDS:
        found += [(match.start(), match.end(), match.group(0), why) for match in pattern.finditer(joined)]
    ids = tuple(ids)
    if ids:
        bare = re.compile(r"(?<![\w.-])(?:" + "|".join(map(re.escape, ids)) + r")(?![\w-])")
        found += [(match.start(), match.end(), match.group(0), BARE_RULE) for match in bare.finditer(joined)
                  if not any(start <= match.start() < end for start, end, _, _ in found)]
    return sorted((line(start), word, why) for start, _, word, why in found)


def implementation_words(text: str) -> list[tuple[int, str, str]]:
    """(line, word, why) of each word of `IMPLEMENTATION_WORDS` in `text`, its lines counted from 1."""
    return _words_said(IMPLEMENTATION_WORDS, text)


def verification_words(text: str) -> list[tuple[int, str, str]]:
    """(line, word, why) of each word of `VERIFICATION_WORDS` in `text`, its lines counted from 1."""
    return _words_said(VERIFICATION_WORDS, text)


#: How many readings `_words_of` keeps: more than the texts one package holds, which its two arms and
#: its namings mostly share.
WORD_READINGS_KEPT = 512


class _Read:
    """A text of a reading that is kept, known by its digest alone: a cache holds what it was asked by, and
    the texts of a package's stages are many times what was found in them. The text itself is there for
    the reading that is made, and let go with it."""

    __slots__ = ("digest", "held")

    def __init__(self, text: bytes):
        self.digest = hashlib.sha256(text).digest()
        self.held: bytes | None = text

    def __eq__(self, other: object) -> bool:
        return isinstance(other, _Read) and self.digest == other.digest

    def __hash__(self) -> int:
        return hash(self.digest)

    def take(self) -> str:
        """The text, once: the reading asks for it, and a kept one never does."""
        text, self.held = self.held, None
        assert text is not None
        return text.decode("utf-8")


@functools.lru_cache(maxsize=WORD_READINGS_KEPT)
def _words_of(words: Callable[[str], list[tuple[int, str, str]]], text: _Read) -> tuple[tuple[int, str, str], ...]:
    """`words` of `text`, read once for every stage that holds the text."""
    return tuple(words(text.take()))


@functools.lru_cache(maxsize=WORD_READINGS_KEPT)
def _core_names_of_text(data: _Read, own: tuple[str, ...]) -> tuple[tuple[tuple[str, str], ...],
                                                                    tuple[tuple[int, str], ...]]:
    """Each name of the core a line of the text `data` holds (`core_names`), with the line, and each `data:` URI
    of it that cannot be read (`text_parts`), read once for every stage that holds the text."""
    parts, unread = text_parts(data.take())
    return (tuple((name, line) for _, part in parts for line in part.splitlines() for name in core_names(line, own)),
            tuple(unread))


def _words_in(words: Callable[[str], list[tuple[int, str, str]]], text: str,
              spaced: bool = False) -> list[tuple[int, str, str]]:
    """`words` of each part of `text` (`text_parts`), each underscore a space where `spaced`, at the lines of
    `text`: a word a `data:` URI holds at the URI's line, and none in the letters the URI is written in."""
    (_, own), *held = [(line, part.replace("_", " ") if spaced else part) for line, part in text_parts(text)[0]]
    return [*_words_of(words, _Read(own.encode("utf-8"))), *((line, word, why) for line, part in held for _, word, why in words(part))]


def _spaced_word_path_findings(path: pathlib.Path, root: pathlib.Path | None, upstream: tuple[str, ...],
                               words: Callable[[str], list[tuple[int, str, str]]], kind: str) -> list[str]:
    """`words` of a text file, or of every text file under a directory (`is_text`), read with each
    underscore a space so a word of a name is found (zext_engine_t says 'engine'), each named by its
    path from `root` (the path itself when not given) with the line and `kind`; a file whose path
    is in `upstream`, or under a directory of it (one ending in '/'), is another project's words and
    is not read."""
    if path.is_dir():
        out: list[str] = []
        for child in sorted(p for p in path.rglob("*") if p.is_file()):
            out += _spaced_word_path_findings(child, root or path, upstream, words, kind)
        return out
    name = path.relative_to(root).as_posix() if root is not None else str(path)
    if any(name == u or (u.endswith("/") and name.startswith(u)) for u in upstream):
        return []
    data = path.read_bytes()
    if not is_text(data):
        return []
    return [f"{name}:{line}: {kind}: {word!r}, {why}"
            for line, word, why in _words_in(words, data.decode("utf-8"), spaced=True)]


def implementation_word_path_findings(path: pathlib.Path, root: pathlib.Path | None = None,
                                      upstream: Iterable[str] = ()) -> list[str]:
    """`implementation_words` of a text file or of every text file under a directory, as
    `_spaced_word_path_findings` reads them."""
    return _spaced_word_path_findings(path, root, tuple(upstream), implementation_words, IMPLEMENTATION_WORD_KIND)


def verification_word_path_findings(path: pathlib.Path, root: pathlib.Path | None = None,
                                    upstream: Iterable[str] = ()) -> list[str]:
    """`verification_words` of a text file or of every text file under a directory, as
    `_spaced_word_path_findings` reads them."""
    return _spaced_word_path_findings(path, root, tuple(upstream), verification_words, VERIFICATION_WORD_KIND)


def design_word_path_findings(path: pathlib.Path, root: pathlib.Path | None = None,
                              upstream: Iterable[str] = ()) -> list[str]:
    """`design_words` of a text file, or of every text file under a directory (`is_text`), each
    named by its path from `root` (the path itself when not given) with the line; a file whose path
    is in `upstream`, or under a directory of it (one ending in '/'), is another project's words and
    is not read."""
    upstream = tuple(upstream)
    if path.is_dir():
        out: list[str] = []
        for child in sorted(p for p in path.rglob("*") if p.is_file()):
            out += design_word_path_findings(child, root or path, upstream)
        return out
    name = path.relative_to(root).as_posix() if root is not None else str(path)
    if any(name == u or (u.endswith("/") and name.startswith(u)) for u in upstream):
        return []
    data = path.read_bytes()
    if not is_text(data):
        return []
    return [f"{name}:{line}: {DESIGN_WORD_KIND}: {word!r}, {why}"
            for line, word, why in _words_in(design_words, data.decode("utf-8"))]


def text_run_findings(run: str, absent: Iterable[str] = ()) -> list[tuple[str, str]]:
    """(rule, what matched) of one run of a packaged text: a directory of the source tree, and a
    file name of `absent`, the files the package carries under another name. The core's names are
    read in every packaged file (`core_name_findings`)."""
    out: list[tuple[str, str]] = []
    match = SOURCE_DIRECTORY.search(run)
    if match:
        out.append((SOURCE_DIRECTORY_KIND, match.group()))
    for name in absent:
        if _file_pattern(name).search(run):
            out.append((ABSENT_KIND, name))
    return out


def text_findings(data: bytes, what: str, absent: Iterable[str] = ()) -> list[str]:
    """The findings of the packaged text named `what` (`text_run_findings`), read run by run as
    every packaged file is, past `SHOWN` of a rule counted."""
    absent = tuple(absent)
    out: list[str] = []
    counted: dict[str, int] = {}
    for run in runs(data):
        for rule_kind, matched in text_run_findings(run, absent):
            counted[rule_kind] = counted.get(rule_kind, 0) + 1
            if counted[rule_kind] <= SHOWN:
                out.append(f"{what}: {rule_kind}: {matched!r} in {run.strip()[:120]!r}")
    out += [f"{what}: {rule_kind}: {count - SHOWN} more" for rule_kind, count in counted.items() if count > SHOWN]
    return out


def text_path_findings(path: pathlib.Path, root: pathlib.Path | None = None,
                       absent: Iterable[str] = ()) -> list[str]:
    """`text_findings` of a file, or of every file under a directory, each named by its path from
    `root` (the path itself when not given)."""
    if path.is_dir():
        out: list[str] = []
        for child in sorted(p for p in path.rglob("*") if p.is_file()):
            out += text_path_findings(child, root or path, absent)
        return out
    name = path.relative_to(root).as_posix() if root is not None else str(path)
    return text_findings(path.read_bytes(), name, absent)


def patched_copy(pkg: Mapping) -> bool:
    """Whether a path package is a published crate carried with a patch (`PATCH-NOTE.md` beside its
    manifest), whose name is the published crate's."""
    manifest = pkg.get("manifest_path")
    return bool(manifest) and (pathlib.Path(manifest).parent / "PATCH-NOTE.md").is_file()


def internal_names(metadata: Mapping, root: str) -> tuple[str, ...]:
    """The path packages of the library `root`'s graph, by name in both spellings: wz's crates
    and the trees vendored beside them. A registry package's name is public and not listed, and
    so is a patched copy of one carried under `third-party/` (THIRD_PARTY.md): it is the published
    crate with one arm changed, told by the `PATCH-NOTE.md` beside its manifest."""
    names: set[str] = set()
    for pkg in build_normalization.graph_packages(metadata, root):
        if pkg.get("source") is None and not patched_copy(pkg):
            names.update((pkg["name"], pkg["name"].replace("-", "_")))
    return tuple(sorted(names))


def read_names(path: pathlib.Path) -> tuple[str, ...]:
    """The names of a names file: one a line, `#` starting a comment, blank lines skipped."""
    out = []
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.split("#", 1)[0].strip()
        if line:
            out.append(line)
    return tuple(out)


def toolchain_source_paths(data: bytes, commit: str) -> list[str]:
    """The source paths a prebuilt library of the toolchain of `commit` names, read as `strings`
    reads them: under its virtual root `/rustc/<commit>` or under `TOOLCHAIN_DEPS`."""
    found = re.finditer(rb"(?:/rustc/" + re.escape(commit.encode("ascii")) + rb"[\\/]|"
                        + TOOLCHAIN_DEPS.encode("ascii") + rb")[A-Za-z0-9_.\\/-]+?\.rs(?![A-Za-z0-9_])", data)
    return sorted({match.group().decode("ascii") for match in found})


def linked_source(path: str, commit: str) -> bool:
    """Whether `path` (`toolchain_source_paths`) is a source of a crate a packaged library links:
    under `TOOLCHAIN_DEPS`, or under the toolchain's `library/` in a directory `TOOLCHAIN_LINKED_CRATES`
    names."""
    root = f"/rustc/{commit}"
    if not path.startswith(root):
        return True
    parts = re.split(r"[\\/]", path[len(root):].lstrip("\\/"))
    return len(parts) > 1 and parts[0] == "library" and parts[1] in TOOLCHAIN_LINKED_CRATES


def runs_holding(data: bytes, needle: bytes) -> list[str]:
    """The ASCII runs of `data` (`runs`) that hold `needle`, each once, read outward from each
    place it stands, so a large file is not read run by run."""
    out: dict[str, None] = {}
    at = data.find(needle)
    while at >= 0:
        start, end = at, at + len(needle)
        while start > 0 and 0x20 <= data[start - 1] <= 0x7e:
            start -= 1
        while end < len(data) and 0x20 <= data[end] <= 0x7e:
            end += 1
        if end - start >= MIN_RUN:
            out.setdefault(data[start:end].decode("ascii"))
        at = data.find(needle, end)
    return list(out)


def toolchain_arms(expect) -> str | None:
    """The rule on the pinned toolchain's prebuilt Windows libraries, as the package's check reads a
    DLL linked from them: each source path they name is no finding when its crate is one a packaged
    library links and a finding otherwise, a run that names only such paths is no finding whatever
    string stands before them in it, the same path under another commit's root is a finding, and
    `panic_abort`'s panic location is no finding. Why the arms could not run, or None."""
    sysroot, commit = pinned_toolchain_facts()
    if not sysroot or not commit:
        return "no pinned compiler states its sysroot and commit"
    libs = [d for d in (pathlib.Path(sysroot, "lib", "rustlib", t, "lib") for t in WINDOWS_TARGETS) if d.is_dir()]
    if not libs:
        return f"the pinned toolchain has none of {', '.join(WINDOWS_TARGETS)} installed"
    other = "f" * 40 if commit != "f" * 40 else "e" * 40
    rule = Rule()
    wrong: list[str] = []
    wrong_runs: list[str] = []
    unmoved: list[str] = []
    paths = moved = 0
    cleanup: list[bool] = []
    named: set[str] = set()
    for lib in libs:
        for rlib in sorted(lib.glob("*.rlib")):
            data = rlib.read_bytes()
            for path in toolchain_source_paths(data, commit):
                paths += 1
                parts = re.split(r"[\\/]", path[len(f"/rustc/{commit}"):].lstrip("\\/"))
                if path.startswith(f"/rustc/{commit}") and len(parts) > 1 and parts[0] == "library":
                    named.add(parts[1])
                clean = findings(b"\x00" + path.encode("ascii") + b"\x00", rule, "p") == []
                if clean != linked_source(path, commit):
                    wrong.append(f"{lib.parent.name}/{rlib.name}: {path}")
                if path.startswith(f"/rustc/{commit}") and linked_source(path, commit):
                    moved += 1
                    elsewhere = path.replace(commit, other, 1).encode("ascii")
                    if findings(b"\x00" + elsewhere + b"\x00", rule, "p") == []:
                        unmoved.append(path)
            for needle in (f"/rustc/{commit}".encode("ascii"), TOOLCHAIN_DEPS_ROOT.encode("ascii")):
                for run in runs_holding(data, needle):
                    sources = toolchain_source_paths(run.encode("ascii"), commit)
                    if sources and all(linked_source(path, commit) for path in sources) and any(
                            kind in ("a source file name", "a directory of the repository")
                            for kind, _ in run_findings(run, rule)):
                        wrong_runs.append(f"{lib.parent.name}/{rlib.name}: {run}")
            if rlib.name.startswith("libpanic_abort-"):
                located = [run for run in runs(data)
                           if "entered unreachable code" in run and f"/rustc/{commit}" in run]
                cleanup.append(bool(located)
                               and all(findings(run.encode("ascii"), rule, "p") == [] for run in located))
    for line in wrong[:SHOWN]:
        print(f"  shipped-names selftest: judged against the table: {line}", file=sys.stderr)
    expect("every source path of the pinned toolchain's prebuilt Windows libraries is judged by the table "
           "of the crates a packaged library links", paths > 0 and not wrong)
    for line in wrong_runs[:SHOWN]:
        print(f"  shipped-names selftest: a run of linked sources found: {line}", file=sys.stderr)
    expect("every run of the pinned toolchain's prebuilt Windows libraries that names only sources of the "
           "crates a packaged library links is no finding, whatever string stands before them",
           not wrong_runs)
    expect("the pinned toolchain's prebuilt libraries name the directories of the crates they are built "
           "from", bool(pinned_toolchain_deps()))
    expect("panic_abort's panic location, which a library that links std carries, is the toolchain's",
           bool(cleanup) and all(cleanup))
    expect("the linked crates' sources under another commit's root are found", moved > 0 and not unmoved)
    stale = sorted(set(TOOLCHAIN_LINKED_CRATES) - named)
    if stale:
        print(f"  shipped-names selftest: no library of the pinned toolchain names: {', '.join(stale)}",
              file=sys.stderr)
    expect("each crate of the table is a directory the pinned toolchain's libraries name", not stale)
    return None


def selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  shipped-names selftest FAIL: {name}", file=sys.stderr)

    # The fixtures' toolchain is one of a stated commit, so the arms read the same on every machine;
    # the pinned toolchain's own libraries are read by `toolchain_arms`.
    fixture = "0123456789abcdef0123456789abcdef01234567"
    fixture_deps = ("rustc-demangle-0.1.27", "hashbrown-0.15.2")
    rule = Rule(forbidden=("/srv/tree/crates/a/src/lib.rs",), internal=("wz-session-core", "wz_capi_pico"),
                own=("wz_capi_pico",), toolchain=toolchain_library(fixture, fixture_deps))
    clean = b"\x00z_open\x00wz_capi_pico.dll\x00__IMPORT_DESCRIPTOR_wz_capi_pico\x00tx-expiry-keeps-session\x00"
    expect("a library holding its exports, its own name and the configuration's words is clean",
           findings(clean, rule, "f") == [])
    expect("runs are read as ASCII and as UTF-16LE, four characters or more",
           runs(b"ab\x00abcd\x00\x00" + "path".encode("utf-16-le")) == ["abcd", "path"])
    expect("a rule's id, 'door' in any case and a design document are the core's design words, a list of "
           "ids one word; a name that spells one inside it, and a longer word, are not",
           [(n, w) for n, w, _ in design_words("pointer types of the doors (rule D1)\nA Door, "
                                               "rules E2a, L6 and V5; docs/design/x.md")]
           == [(1, "doors"), (1, "rule D1"), (2, "Door"), (2, "docs/design/"), (2, "rules E2a, L6 and V5")]
           and design_words("switch-doors, testing-doors, a doorway, rule of thumb, rule 1") == [])
    expect("a round of the core's record and an item of its debt register are design words; a short or a "
           "longer name is not",
           [w for _, w, _ in design_words("R2300 (open-debt item 631), a debt item; R12, AR2300, R2300-x, R2303b")]
           == ["R2300", "R2303b", "debt item", "open-debt"]
           and [w for _, w, _ in design_words("Round 2441 and R311y748; round 12, R311y-x, a Round 24")]
           == ["R311y748", "Round 2441"])
    expect("a rule's id named bare is a design word, once where 'rule' names it too; C11, E2E and a "
           "longer id are not, and no id is read bare unless the caller gives it",
           [(n, w) for n, w, _ in design_words("the L2 forms\n(rule V3a), V3a.\nC11, E2E, L2b, L2-x",
                                               ("L2", "V3a"))]
           == [(1, "L2"), (2, "V3a"), (2, "rule V3a")]
           and design_words("the L2 forms") == [])
    expect("an engine's name, the core's word for it, the language and a component of the library are "
           "implementation words in any case; a name that spells one inside it, and a longer word, are not",
           [(n, w) for n, w, _ in implementation_words("the tokio engine\nRust's extern, a Cooperative build\n"
                                                       "the SCE runtime, its statecharts; a crate")]
           == [(1, "engine"), (1, "tokio"), (2, "Cooperative"), (2, "Rust"), (3, "SCE"), (3, "crate"),
               (3, "statecharts")]
           and implementation_words("engine-tokio, switch-engines, trust, crusty, scene, coopt, a sceptic") == [])
    expect("a file of a library's sources is an implementation word; a public header's path and a word "
           "that ends in src are not",
           [w for _, w, _ in implementation_words("as its open does (src/net/primitives.c, _z_query)\n"
                                                  "see vendor/x.h")] == ["src/net/primitives.c", "vendor/x.h"]
           and implementation_words("zenoh-pico/utils/result.h, a gsrc/x, include/zenoh-pico.h") == [])
    expect("a face, max_faces with its underscore read either way and what other builds do are "
           "implementation words; a limit's id, a declared member, a capability and a word that ends in one are not",
           [(n, w) for n, w, _ in implementation_words("a face of it, its max_faces\nMax faces 8\nin every other library, "
                                                       "any other build")]
           == [(1, "face"), (1, "max_faces"), (2, "Max faces"), (3, "any other build"), (3, "every other library")]
           and implementation_words("MAX_FACES, MAX FACES, faces_up, faces up, face-send-places, an interface, "
                                    "another library's, the other build, every other node") == [])
    expect("a phrase is read over the lines it is wrapped at, in a comment, a line comment and a plain text, "
           "at the line it starts on, and what follows it at its own; an empty line and a comment's end part two",
           [(n, w) for n, w, _ in implementation_words(
               "/* One.\r\n * It is so in every\r\n *   other\n * library, by an engine.\n */\n// any\n// other build\n"
               "in\nother builds\n\nthe crate")]
           == [(2, "every other library"), (4, "engine"), (6, "any other build"), (8, "in other builds"), (11, "crate")]
           and implementation_words("in every\n\nother library; every\n *\n * other build") == []
           and [(n, w) for n, w, _ in verification_words(" * the library's\n * own\n * tests")]
           == [(1, "the library's own tests")]
           and [(n, w) for n, w, _ in design_words("by rule\n * D1\n\n * an open\n * debt", ("D1",))]
           == [(1, "rule D1"), (4, "open debt")])
    with tempfile.TemporaryDirectory() as tmp:
        tree = pathlib.Path(tmp)
        (tree / "include" / "upstream").mkdir(parents=True)
        (tree / "README.md").write_text("Intro.\nEach door of the library.\n", encoding="utf-8")
        (tree / "include" / "upstream" / "u.h").write_text("/* a door */\n", encoding="utf-8")
        (tree / "lib.dll").write_bytes(b"\x00door\x00")
        found = design_word_path_findings(tree, tree, ("include/upstream/",))
        expect("a packaged text says a design word at its line; another project's text and a file that is "
               "no text are not read",
               found == ["README.md:2: a word of the core's design: 'door', the core's word for a function; "
                         "say function"])
    expect("the core's continuous integration, a check it runs on itself, a tool of its own, a landing, its "
           "record of the ABI and the library's own tests and their files are verification words",
           [(n, w) for n, w, _ in verification_words(
               "the hosted runs build it\nCI and its workflow\nthe ABI layout gate, a size lane\n"
               "bx and verify-once, a selftest\nThe landing of each change\n"
               "the library's own test, our tests, a unit test\nThe test program tests/c/x.c\n"
               "the register of the ABI at the pinned checkout")]
           == [(1, "hosted runs"), (2, "CI"), (2, "workflow"), (3, "layout gate"), (3, "size lane"), (4, "bx"),
               (4, "selftest"), (4, "verify-once"), (5, "landing"), (6, "our tests"),
               (6, "the library's own test"), (6, "unit test"), (7, "The test"), (7, "tests/c/x.c"),
               (8, "pinned checkout"), (8, "register of the ABI")])
    expect("a name that spells a verification word inside it, a capability's gate, a delivery lane, a "
           "receipt, a program's test, a hosted node and a longer word are not verification words",
           verification_words("link-history-gate, the egress gate, a delivery lane, a transfer receipt, a "
                              "program tests one number, the host's loopback, a hosted node, latest, contest, "
                              "attests, a CIDR, LCI, abx, landmark, a package check program, gsrc/tests/x, "
                              "a pinned thread") == [])
    with tempfile.TemporaryDirectory() as tmp:
        tree = pathlib.Path(tmp)
        (tree / "include" / "upstream").mkdir(parents=True)
        (tree / "examples").mkdir()
        (tree / "examples" / "a.c").write_text("/* Intro. */\nint the_hosted_runs;\n", encoding="utf-8")
        (tree / "include" / "upstream" / "u.h").write_text("/* our tests */\n", encoding="utf-8")
        (tree / "lib.dll").write_bytes(b"\x00our tests\x00")
        found = verification_word_path_findings(tree, tree, ("include/upstream/",))
        expect("a packaged text says a verification word at its line, in a name too; another project's text "
               "and a file that is no text are not read",
               found == ["examples/a.c:2: a word of the core's verification: 'hosted runs', the core's "
                         "continuous integration and its runs; say what the library does"])
        read = _words_of.cache_info().misses
        (tree / "b").mkdir()
        (tree / "b" / "a.c").write_bytes((tree / "examples" / "a.c").read_bytes())
        again = verification_word_path_findings(tree / "b", tree / "b")
        expect("a text two stages hold is read once, and each stage's finding names its own file",
               again == [found[0].removeprefix("examples/")] and _words_of.cache_info().misses == read
               and implementation_word_path_findings(tree / "b", tree / "b") == []
               and _words_of.cache_info().misses == read + 1)

    def one(data: bytes, kind: str) -> bool:
        found = findings(data, rule, "f")
        return len(found) >= 1 and all(f.startswith(f"f: {kind}") for f in found)

    built = Rule(forbidden=("C:\\w\\Wz", "C:\\w\\Wz\\target", "C:\\w\\Wz\\a.rs", "D:/cargo/", "src/lib.rs", "/srv/t"))
    expect("the directories of a build are its absolute paths under no other, folded",
           build_directories(built.forbidden) == ["\\srv\\t", "c:\\w\\wz", "d:\\cargo"])
    token = b"_target\\release\\part.o\0src/lib.rs\0C:\\w\\Wzzard\\x.h\0"

    def symbols_of(data: bytes) -> list[str]:
        with tempfile.TemporaryDirectory() as tmp:
            kept = pathlib.Path(tmp) / "w.pdb"
            kept.write_bytes(data)
            return symbol_findings(kept, built)

    expect("symbols that name the build's directories by their tokens, and another directory, are clean",
           symbols_of(pdb_facts.msf_file([b"", token, None])) == [])
    # The first name starts six bytes before its stream's block ends, and the block after it in the file
    # is another stream's, as a linker leaves them, so no run of the file's own bytes holds it.
    cut = b"x" * 506 + b"c:/W/wz/Target/a.c\0"
    symbols = pdb_facts.msf_file([token, cut, "C:\\w\\Wz\\b.h".encode("utf-16-le"), b"d:\\cargo\0"])
    symbols = (symbols[:5 * 512] + symbols[6 * 512:7 * 512] + symbols[5 * 512:6 * 512] + symbols[7 * 512:]).replace(
        struct.pack("<3I", 4, 5, 6), struct.pack("<3I", 4, 6, 5))
    expect("a directory of the build in the symbols is found, in another case, by another separator, over the "
           "cut of two blocks and as UTF-16, once with its count",
           b"c:/W/wz/Target" not in symbols and symbols_of(symbols)
           == ["w.pdb: a directory of the build in the symbols: 'c:/W/wz/Target/a.c', 2 times",
               "w.pdb: a directory of the build in the symbols: 'd:\\\\cargo'"])
    unread = [symbols_of(data) for data in (b"none", pdb_facts.msf_file([b"x" * 600]).replace(
        struct.pack("<2I", 3, 4), struct.pack("<2I", 3, 99)))]
    expect(f"symbols that are none, and ones whose stream lists a block past the file, are a finding ({unread})",
           [len(found) for found in unread] == [1, 1] and "a block index 99 past the 7 blocks" in unread[1][0])
    # Red where a name two parts share is dropped or read twice, where the byte after a name is not
    # waited for ('wzz' is another directory), and where a search starts again inside a name it found.
    named = ["c:\\w\\wz", "\\q\\q"]
    text = (b"x" * 250 + b"c:/W/wz/a.c\0" + b"x" * 250 + b"C:/w/wzz\0/q/q/q\0" + b"x" * 250
            + "C:/w/wz".encode("utf-16-le") + b"\0\0" + b"x" * 250 + b"c:\\w\\wz")
    places = [("\\q\\q", "/q/q/q"), ("c:\\w\\wz", "C:/w/wz"), ("c:\\w\\wz", "c:/W/wz/a.c"), ("c:\\w\\wz", "c:\\w\\wz")]
    apart = [size for size in range(1, len(text) + 1) if places != sorted(directory_texts(
        (text[at:at + size] for at in range(0, len(text), size)), named))]
    expect(f"a text names the same places in parts of any size ({apart[:5]})", apart == [])
    with tempfile.TemporaryDirectory() as tmp:
        # A file with holes, so that what a linker writes in hundreds of megabytes costs no disk here.
        large, block, count = pathlib.Path(tmp) / "large.pdb", 4096, 48 * 1024
        listed = struct.pack(f"<2I{count}I", 1, count * block, *range(3, 3 + count))
        lists = -(-len(listed) // block)
        with large.open("wb") as file:
            file.write(pdb_facts.MSF_MAGIC + struct.pack("<6I", block, 1, 4 + count + lists, len(listed), 0,
                                                         3 + count + lists))
            for at in (100 * pdb_facts.MSF_PART - 6, count * block - 8):
                file.seek(3 * block + at)
                file.write(b"d:/cargo")
            file.seek((3 + count) * block)
            file.write(listed)
            file.seek((3 + count + lists) * block)
            file.write(struct.pack(f"<{lists}I", *range(3 + count, 3 + count + lists)).ljust(block, b"\0"))
        del listed
        tracemalloc.start()
        found = symbol_findings(large, built)
        peak = tracemalloc.get_traced_memory()[1]
        tracemalloc.stop()
        expect(f"symbols of {count * block >> 20} MiB are read whole, a name across two parts and the last bytes "
               f"among them, with {peak >> 20} MiB held at the most ({found})",
               found == ["large.pdb: a directory of the build in the symbols: 'd:/cargo', 2 times"]
               and peak < count * block // 16)
    expect("a mapped path left as it was is found",
           any("a mapped path" in f for f in findings(b"/srv/tree/crates/a/src/lib.rs", rule, "f")))
    expect("a drive path is found", one(b"D:\\a\\tree\\x", "a drive path"))
    expect("a drive and a few bytes with no directory under it are not a drive path",
           findings(b"\x00A:\\$4\x00", rule, "f") == [] and one(b"\x00C:\\Users\\x\x00", "a drive path"))
    expect("a scheme or a host and port is not a drive path",
           findings(b"\x00ws://host:7447/\x00tcp/1.2.3.4:7447\x00", rule, "f") == [])
    expect("a home directory is found", one(b"\x00/home/someone/x\x00", "a home directory"))
    expect("the cargo home is found", any("cargo home" in f for f in findings(b"C:/u/.cargo/x", rule, "f")))
    expect("a directory of the repository is found",
           one(b"\x00see scripts/lib/x\x00", "a directory of the repository"))
    expect("a source file name is found, alone",
           findings(b"\x00_/m.rs\x00", rule, "f") == ["f: a source file name: 'm.rs'"])
    expect("a linker script and a python file are source files",
           one(b"\x00t.ld\x00", "a source file name") and one(b"\x00g.py\x00", "a source file name"))
    expect("the toolchain's library sources are public, under its root or the packaging rule's token for it",
           findings(b"\x00/rustc/0123456789abcdef0123456789abcdef01234567/library/core/src/ptr/mod.rs\x00"
                    b"_rustc\\library\\alloc\\src\\vec\\mod.rs\x00", rule, "f") == [])
    expect("the sources of the crates the prebuilt standard library is built from are the toolchain's",
           findings(b"\x00`fmt::Formatter`/cargo/registry/0123456789abcdef\\rustc-demangle-0.1.27\\src\\v0.rs\x00"
                    b"/cargo/registry/0123456789abcdef/hashbrown-0.15.2/src/raw/mod.rs\x00", rule, "f") == [])
    expect("the toolchain's roots are its own wherever they stand in a run, after the bytes of the "
           "string the linker laid before them",
           findings(b"\x00 + : punycode{}.llvm./cargo/registry/0123456789abcdef\\rustc-demangle-0.1.27\\src\\lib.rs\x00"
                    b"Hash table capacity overflow/cargo/registry/0123456789abcdef\\hashbrown-0.15.2\\src\\raw.rs\x00"
                    b"overflow_rustc\\library\\alloc\\src\\vec\\mod.rs\x00"
                    b"unreachable/rustc/" + fixture.encode() + b"/library\\core\\src\\ptr\\mod.rs\x00",
                    rule, "f") == [])
    expect("a source file under a dependency directory the toolchain's libraries do not name is found: "
           "no crate and version, another version, another crate",
           one(b"\x00/cargo/registry/0123456789abcdef/m.rs\x00", "a source file name")
           and one(b"\x00/cargo/registry/0123456789abcdef/hashbrown-0.15.3/src/raw.rs\x00", "a source file name")
           and one(b"\x00x/cargo/registry/0123456789abcdef/c-1.0.0/m.rs\x00", "a source file name")
           and findings(b"\x00/cargo/registry/0123456789abcdef/rustc-demangle-0.1.27/src/lib.rs\x00",
                        Rule(toolchain=toolchain_library(fixture)), "f")
           == ["f: a source file name: 'lib.rs'"])
    expect("a prebuilt library's dependency directories are read by crate and version, in either "
           "separator, a name with no version left out",
           toolchain_deps(b"x/cargo/registry/0123456789abcdef\\cfg-if-1.0.4\\src\\lib.rs\x00/cargo/registry/0123456789abcdef/hashbrown-0.17.1/src\\raw.rs"
                          b"\x00/cargo/registry/0123456789abcdef/m.rs\x00/cargo/registry/0123456789abcdef/a-b/c.rs\x00")
           == {"cfg-if-1.0.4", "hashbrown-0.17.1"})
    expect("a crates directory inside the toolchain's library sources is the toolchain's",
           findings(b"\x00/rustc/0123456789abcdef0123456789abcdef01234567/library\\core\\src\\..\\..\\"
                    b"stdarch\\crates\\core_arch\\src\\x86\\sse2.rs\x00", rule, "f") == []
           and one(b"\x00see crates/a/src\x00", "a directory of the repository"))
    expect("a library that links std carries the panic runtime's location, which is the toolchain's",
           findings(b"\x00internal error: entered unreachable code/rustc/" + fixture.encode()
                    + b"/library\\panic_abort\\src\\lib.rs\x00", rule, "f") == [])
    expect("compiler-builtins is read at its directory, its libm beside it included",
           findings(b"\x00/rustc/" + fixture.encode() + b"/library\\compiler-builtins\\compiler-builtins"
                    b"\\src\\math\\..\\..\\..\\libm\\src\\math\\support\\int_traits.rs\x00", rule, "f") == [])
    expect("a crate of the toolchain's library no packaged library links is found",
           one(b"\x00/rustc/" + fixture.encode() + b"/library\\test\\src\\lib.rs\x00", "a source file name")
           and one(b"\x00/rustc/" + fixture.encode() + b"/library/proc_macro/src/lib.rs\x00", "a source file name"))
    expect("a linked crate's source under another commit's root, or a toolchain no compiler stated, is found",
           one(b"\x00/rustc/fedcba9876543210fedcba9876543210fedcba98/library\\panic_abort\\src\\lib.rs\x00",
               "a source file name")
           and one(b"\x00/rustc/0123456/library/core/src/ptr/mod.rs\x00", "a source file name")
           and findings(b"\x00/rustc/" + fixture.encode() + b"/library/core/src/ptr/mod.rs\x00",
                        Rule(toolchain=toolchain_library(None)), "f") != [])
    expect("a source file under the toolchain's token outside its library, or under another token, is found",
           one(b"\x00_rustc/library/x/src/m.rs\x00", "a source file name")
           and one(b"\x00_sysroot/library/core/src/m.rs\x00", "a source file name")
           and one(b"\x00_/library/core/src/m.rs\x00", "a source file name"))
    expect("an internal name is found, in either encoding",
           one(b"\x00wz-session-core\x00", "an internal name")
           and one("x wz-session-core".encode("utf-16-le"), "an internal name"))
    expect("a machine's name standing alone and a vendor keyword in the core's name are internal, a "
           "keyword in the extension's namespace is not",
           findings(b"\x00wz-session-unicast\x00", rule, "f") == ["f: an internal name: 'wz-session-unicast'"]
           and findings(b"\x00x-wz-refusals\x00", rule, "f") == ["f: an internal name: 'x-wz-refusals'"]
           and findings(b"\x00x-zext-refusals\x00", rule, "f") == [])
    expect("the C surface of the tests' simulated world is internal, a packaged internal function is "
           "not",
           findings(b"\x00zext_internal_sim_world_new\x00", rule, "f")
           == ["f: an internal name: 'zext_internal_sim_world_new'"]
           and findings(b"\x00zext_internal_message_catalog_null\x00", rule, "f") == [])
    crate = Rule(internal=("ring",))
    expect("a crate's name inside a longer word is not that name, joined by a separator it is",
           findings(b"\x00the string during spring\x00", crate, "f") == []
           and findings(b"\x00ring_core_0_17_8_x\x00", crate, "f") == ["f: an internal name: 'ring'"])
    other = Rule(internal=("wz_capi_pico",), own=("pinned_pico",))
    expect("the default library's name in another library is an internal name",
           findings(b"\x00__IMPORT_DESCRIPTOR_wz_capi_pico\x00", other, "f")
           == ["f: an internal name: 'wz_capi_pico'"])
    many = b"\x00".join(b"/home/u/f%d" % i for i in range(SHOWN + 3))
    shown = findings(many, rule, "f")
    expect("past the shown findings of a rule, the rest are counted",
           len(shown) == SHOWN + 1 and shown[-1] == "f: a home directory: 3 more")
    symtab = elf_facts.build_elf([(".dynsym", 11, b"\x00" * 24, None), (".symtab", SHT_SYMTAB, b"\x00" * 24, None),
                                  (".debug_info", 1, b"\x00" * 8, None)])
    stripped = elf_facts.build_elf([(".dynsym", 11, b"\x00" * 24, None)])
    elf_found = elf_findings(symtab)
    expect("an ELF with a symbol table and a debug section is two findings, one without them none",
           len(elf_found) == 2 and ".symtab" in elf_found[0] and ".debug_info" in elf_found[1]
           and elf_findings(stripped) == [] and elf_findings(b"MZ\x90\x00") == [])
    leaves = elf_facts.build_test_elf(needed=["libc.so.6"], verneed=[("libc.so.6", ["GLIBC_2.2.5"])],
                                      symbols=[("memcpy", False, True, "GLIBC_2.2.5", False),
                                               ("_critical_section_1_0_release", False, False, None, False),
                                               ("__gmon_start__", False, True, None, True)])
    bound = elf_facts.build_test_elf(needed=["libc.so.6"], verneed=[("libc.so.6", ["GLIBC_2.2.5"])],
                                     symbols=[("memcpy", False, True, "GLIBC_2.2.5", False),
                                              ("__gmon_start__", False, True, None, True)])
    expect("a strong undefined symbol no needed library's version names is a finding, and a "
           "versioned or weak one is not",
           import_findings(leaves) == [IMPORT_KIND + ": '_critical_section_1_0_release'"]
           and import_findings(bound) == [] and import_findings(b"MZ\x90\x00") == []
           and any(IMPORT_KIND in finding for finding in elf_findings(leaves)))
    expect("a symbol its library's row leaves to the program is no finding",
           import_findings(leaves, frozenset({"_critical_section_1_0_release"})) == [])
    # A platform whose C library gives its symbols no versions: the file binds the one library that has
    # them by version, and `malloc` and a hook no library defines look alike in it.
    plain = elf_facts.build_test_elf(needed=["libsocket.so.4", "libc.so.5"],
                                     verneed=[("libsocket.so.4", ["libsocket.so.4"])],
                                     symbols=[("socket", False, True, "libsocket.so.4", False),
                                              ("malloc", False, True, None, False),
                                              ("_critical_section_1_0_release", False, False, None, False),
                                              ("__gmon_start__", False, True, None, True)])
    hook = IMPORT_KIND + ": '_critical_section_1_0_release'"
    libc = frozenset({"malloc", "free"})
    expect("with no versions and no exports given, every unversioned symbol is a finding",
           import_findings(plain) == [hook, IMPORT_KIND + ": 'malloc'"])
    expect("a symbol a needed library exports is no finding, and one none of them exports is",
           judged_imports(plain, exports={"libsocket.so.4": frozenset({"socket"}), "libc.so.5": libc}) == ([hook], []))
    expect("a symbol a library the file does not need exports is a finding",
           judged_imports(plain, exports={"libsocket.so.4": frozenset(), "libc.so.5": libc,
                                          "libhook.so": frozenset({"_critical_section_1_0_release"})}) == ([hook], []))
    for unread in ({"libsocket.so.4": None, "libc.so.5": libc}, {"libc.so.5": libc}):
        expect("a symbol only a library that could not be read may define is not measured, and no finding",
               judged_imports(plain, exports=unread)
               == ([], ["whether a library it needs defines '_critical_section_1_0_release': "
                        "libsocket.so.4 could not be read"]))
    expect("with no library read, each unversioned symbol is not measured",
           len(judged_imports(plain, exports={})[1]) == 2 and judged_imports(plain, exports={})[0] == [])
    expect("the rule of a packaged file reads the exports it is given",
           findings(plain, Rule(exports={"libsocket.so.4": frozenset(), "libc.so.5": libc}), "f") == [f"f: {hook}"]
           and findings(plain, Rule(exports={"libsocket.so.4": frozenset(), "libc.so.5": libc
                                             | {"_critical_section_1_0_release"}}), "f") == [])
    # The name the packaging rule gives `core` built from its source is one of the toolchain's, as
    # the prebuilt one's is, and the same file under the sysroot's own token is not.
    source = "/t" + build_normalization.STD_SOURCE + "/library/core/src/option.rs"
    from_source = build_normalization.ship_mappings(
        [], build_normalization.ship_prefixes({"workspace_root": "/w", "target_directory": "/w/t"},
                                              {"CARGO_HOME": "/c"}, "/t", "abc123", std_source=True))
    prebuilt = build_normalization.ship_mappings(
        [], build_normalization.ship_prefixes({"workspace_root": "/w", "target_directory": "/w/t"},
                                              {"CARGO_HOME": "/c"}, "/t", "abc123"))
    expect("a source of the toolchain's library is public as a build from source names it, and a finding "
           "under the sysroot's token",
           findings(build_normalization._remapped(source, from_source).encode(), Rule(), "f") == []
           and findings(build_normalization._remapped(source, prebuilt).encode(), Rule(), "f")
           == ["f: a source file name: 'option.rs'"])
    good = {"about": "a", "schema": IMPORT_SCHEMA, "libraries": {"liba.so": {"left_to_the_program": ["hook"]}}}
    expect("the table is read into each library's names", read_import_table(json.dumps(good))
           == {"liba.so": frozenset({"hook"})})
    for what, broken in [
        ("another schema", {**good, "schema": "x/1"}),
        ("a key of its own", {**good, "extra": 1}),
        ("no library", {**good, "libraries": {}}),
        ("an unsorted row", {**good, "libraries": {"liba.so": {"left_to_the_program": ["b", "a"]}}}),
        ("a row with another key", {**good, "libraries": {"liba.so": {"left_to_the_program": [], "x": 1}}}),
    ]:
        try:
            read_import_table(json.dumps(broken))
            refused = False
        except ValueError:
            refused = True
        expect(f"a table with {what} is refused", refused)
    expect("this tree's table reads", bool(read_import_table(IMPORT_TABLE.read_text(encoding="utf-8"))))
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        (root / "own").mkdir()
        (root / "copy").mkdir()
        (root / "copy" / "PATCH-NOTE.md").write_text("one arm changed\n", encoding="utf-8")
        expect("a path package is internal, a patched copy of a published crate is not",
               patched_copy({"manifest_path": str(root / "copy" / "Cargo.toml")})
               and not patched_copy({"manifest_path": str(root / "own" / "Cargo.toml")})
               and not patched_copy({}))
    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp)
        (top / "include").mkdir()
        (top / "include" / "a.h").write_text("/* see crates/x/src/lib.rs */\n", encoding="utf-8")
        (top / "include" / "b.h").write_text("/* the core library */\n", encoding="utf-8")
        found = path_findings(top, rule)
        expect("a directory is checked file by file, each named by its path in the tree",
               found != [] and all(f.startswith("include/a.h: ") for f in found))
        names = top / "names"
        names.write_text("# the product's own\nprod-core  # a crate\n\nprod_core\n", encoding="utf-8")
        expect("a names file is one name a line, comments and blank lines skipped",
               read_names(names) == ("prod-core", "prod_core"))
    message = b"attempted to instantiate uninhabited type `x::Never`"
    expect("the compiler's message for a value of a type that has none is found in a packaged file",
           findings(b"\x00" + message + b"\x00", Rule(), "f")
           == [f"f: {UNINHABITED_KIND}: 'attempted to instantiate uninhabited type `x::Never`'"])
    debug_image = b"\x00/home/u/src/m.rs\x00" + message + b"\x00wz-session-core\x00"
    expect("a debug image is held to the message alone: its paths and names are not findings there",
           uninhabited_findings(debug_image, "d")
           == [f"d: {UNINHABITED_KIND}: 'attempted to instantiate uninhabited type `x::Never`'"]
           and uninhabited_findings(b"\x00/home/u/src/m.rs\x00wz-session-core\x00", "d") == [])
    expect("past the shown messages, the rest are counted",
           uninhabited_findings(b"\x00".join([message] * (SHOWN + 2)), "d")[-1]
           == f"d: {UNINHABITED_KIND}: 2 more")
    commit = "0123456789abcdef0123456789abcdef01234567"
    release_image = (b"\x00/rustc/" + commit.encode() + b"/library/core\\src\\slice\\iter.rs\x00"
                     + b"_/library/alloc/src/raw_vec/mod.rs\x00panicked at :...\x00")
    expect("a release image's toolchain root, its library's source paths under any root and a panic's "
           "report are findings there, each by its rule",
           [f.split(": ")[1] for f in release_image_findings(release_image, "r")]
           == ["the toolchain's virtual root", "a source path of the toolchain's library",
               "a source path of the toolchain's library", "the start of a panic's report"])
    expect("a release image is read as UTF-16LE too",
           [f.split(": ")[1] for f in release_image_findings("x panicked at y".encode("utf-16-le"), "r")]
           == ["the start of a panic's report"])
    expect("a word that only spells one of them, a library's own word and a short hex run are no finding",
           release_image_findings(b"\x00the task panicked\x00library/corex/src/\x00/rustc/abc\x00"
                                  b"mylibrary/core/src/\x00", "r") == [])
    expect("past the shown runs of a rule, the rest are counted",
           release_image_findings(b"\x00".join([b"panicked at x%d" % i for i in range(SHOWN + 3)]), "r")[-1]
           == "r: the start of a panic's report: 3 more")
    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp)
        (top / "lib").mkdir()
        (top / "lib" / "a.so").write_bytes(b"\x00/home/u/x.rs\x00")
        clean_dir = uninhabited_path_findings(top) == []
        (top / "lib" / "b.so").write_bytes(debug_image)
        found = uninhabited_path_findings(top)
        expect("a directory is read file by file for the message, each file named by its path in it",
               clean_dir and len(found) == 1 and found[0].startswith("lib/b.so: "))
    graph = {
        "workspace_members": ["a"],
        "packages": [{"id": "a", "name": "wz-a", "manifest_path": "/w/a/Cargo.toml", "source": None},
                     {"id": "r", "name": "heapless", "manifest_path": "/c/r/Cargo.toml",
                      "source": "registry+https://example.invalid/index"}],
        "resolve": {"nodes": [{"id": "a", "deps": [{"pkg": "r", "dep_kinds": [{"kind": None}]}]},
                              {"id": "r", "deps": []}]},
    }
    expect("the internal names are the graph's path packages in both spellings, not registry ones",
           internal_names(graph, "wz-a") == ("wz-a", "wz_a"))
    def kinds(found: list[str]) -> list[str]:
        return [f.split(": ")[1] for f in found if not f.endswith(" more")]

    expect("each rule of the core's names finds what it names, and no more",
           [core_names(s) for s in ("wz", "the WZ library", "libwz.so", "x-wz-range", "wz_capi_pico",
                                    "WzSession", "wzConfig", "loadWzConfig", "watching_zenoh", "Watching Zenoh",
                                    "WATCHINGZENOH")]
           == [["wz"], ["WZ"], ["libwz"], ["wz"], ["wz"], ["Wz"], ["wz"], ["Wz"], ["watching_zenoh"],
               ["Watching Zenoh"], ["WATCHINGZENOH"]]
           and [core_names(s) for s in ("wzx", "owz", "zwz-", "Wzx", "WZONE", "LIBWZ", "the zext library",
                                        "x-zext-range", "ZEXT_FEATURE_E2E_SENDER", "watching zen")] == [[]] * 10)
    expect("a name of the core inside one of the package's own words is not a finding",
           core_names("__IMPORT_DESCRIPTOR_wz_capi_pico wz", ("wz_capi_pico",)) == ["wz"]
           and core_names("LicenseRef-watching-zenoh-Commercial", ("LicenseRef-watching-zenoh-Commercial",)) == [])
    expect("a binary is read in maximal runs of a name's characters, four bytes or more, as ASCII and as UTF-16LE",
           token_runs(b"\x00ab\x00a.b:c$d-e_f g\x00wz\x00\x01" + "wz".encode("utf-16-le") + b"\x01")
           == ["a.b:c$d-e_f", "wz"])
    expect("a file with a NUL byte or that is no UTF-8 is not text, a UTF-8 file without one is",
           is_text("a wz line\n".encode("utf-8")) and not is_text(b"a\x00b") and not is_text(b"\xff\xfe"))
    texts = core_name_findings(b"/* ZEXT_FEATURE_E2E_SENDER, zext.h */\n/* the zext_pico library */\n", "include/a.h")
    expect("a text of the maker's words, its name and its lines, holds no name of the core", texts == [])
    found = core_name_findings(b"/* fine */\r\n/* what wz adds */\n", "include/a.h")
    expect("a text's line holding the core's name is a finding that quotes it",
           found == [f"include/a.h: {CORE_NAME_KIND}: 'wz' in '/* what wz adds */'"])
    line = b"the wz_capi_pico library of wz\n"
    # Red when a text read once is taken at that reading for a package of other words, or under its first name.
    expect("a text read again is judged by the words and the name it is read with",
           [core_name_findings(line, name, own) for name, own in (("a", ()), ("a", ("wz_capi_pico",)), ("b", ()))]
           == [[f"{at}: {CORE_NAME_KIND}: 'wz' in 'the wz_capi_pico library of wz'"] * times
               for at, times in (("a", 2), ("a", 1), ("b", 2))])
    expect("a file's name holding the core's name is a finding, and its content is read too",
           core_name_findings(b"x\n", "include/wz_ext.h")
           == [f"include/wz_ext.h: {CORE_NAME_KIND} in the file's name: 'wz'"]
           and len(core_name_findings(b"wz\n", "include/wz_ext.h")) == 2)
    binary = b"MZ\x90\x00z_open\x00zext_version\x00pinned_pico.dll\x00" + "pinned".encode("utf-16-le")
    expect("a library's exports, imports and strings of the maker's words hold no name of the core",
           core_name_findings(binary, "bin/p.dll", ("pinned_pico",)) == [])
    expect("a library's export, its import and its string holding the core's name are each found, in ASCII "
           "and in UTF-16LE",
           [len(core_name_findings(binary + extra, "bin/p.dll", ("pinned_pico",)))
            for extra in (b"\x00wz_open\x00", b"\x00wz_capi_pico.dll\x00", b"\x00by watching-zenoh\x00",
                          "WzCore".encode("utf-16-le"))] == [1, 1, 1, 1])
    # Red when a binary is read in token runs alone, in which the name before a space is two or three bytes.
    expect("the core's name as a word of a sentence of a library's is found once, wherever the string before it "
           "ends, in ASCII and in UTF-16LE",
           [core_name_findings(binary + extra, "p.dll", ("pinned_pico",)) for extra in
            (b"\x00wz: locator #iface=\x00", b"the interfacewz: a link\x00", b"\x00a member wz does not read\x00",
             b"\x00no part of wz\x00", b"\x00no part of wz.\x00",
             b"\x00\x00" + "linkwz: locator".encode("utf-16-le"))]
           == [[f"p.dll: {CORE_NAME_KIND}: 'wz' in {told!r}"] for told in
               ("wz: locator #iface=", "the interfacewz: a link", "a member wz does not read", "no part of wz",
                "no part of wz.", "linkwz: locator")])
    expect("two bytes that spell the core's name beside no word are none of a sentence, and a name read in its "
           "token run is not found again",
           [len(sentence_names(extra)) for extra in
            (b"\x00wz\x00", b"\x01wz \x01ab", b"\x00%wz: 4\x00", b"\x00wzx: ab\x00", b"\x00the wz_open call\x00",
             b"\x00the x-wz: call\x00")] == [0] * 6
           and len(core_name_findings(b"\x00the wz_open call\x00", "p.dll")) == 1)
    def pe_image(sections: list[tuple[bytes, int, bytes, int | None]],
                 directories: dict[int, tuple[int, int]] | None = None, overlay: bytes = b"",
                 count: int | None = None) -> bytes:
        """A PE32 image of the sections (name, characteristics, stored bytes, where the table says they
        lie, after the table in order when None), the section at index i at the address 0x1000 * (i + 1),
        its data directories `directories` (index: address, size) and `overlay` after the last
        section; `count` states another number of sections than it has."""
        optional = bytearray(96 + 16 * 8)
        optional[0:2] = (0x10B).to_bytes(2, "little")
        optional[92:96] = (16).to_bytes(4, "little")
        for index, (address, size) in (directories or {}).items():
            optional[96 + 8 * index:104 + 8 * index] = address.to_bytes(4, "little") + size.to_bytes(4, "little")
        table = 0x40 + 24 + len(optional)
        at = table + 40 * len(sections)
        optional[60:64] = at.to_bytes(4, "little")
        head = bytearray(b"MZ" + b"\0" * 0x3E)
        head[0x3C:0x40] = (0x40).to_bytes(4, "little")
        stated = len(sections) if count is None else count
        head += (b"PE\0\0" + (0x014C).to_bytes(2, "little") + stated.to_bytes(2, "little") + b"\0" * 12
                 + len(optional).to_bytes(2, "little") + b"\0" * 2 + bytes(optional))
        rows, body = b"", b""
        for i, (name, flags, stored, start) in enumerate(sections):
            where = at + len(body) if start is None else start
            rows += (name.ljust(8, b"\0") + len(stored).to_bytes(4, "little") + (0x1000 * (i + 1)).to_bytes(4, "little")
                     + len(stored).to_bytes(4, "little") + where.to_bytes(4, "little") + b"\0" * 12
                     + flags.to_bytes(4, "little"))
            body += stored
        return bytes(head) + rows + body + overlay

    def found(image: bytes) -> int:
        return len(core_name_findings(image, "bin/p.dll"))

    # x86's `ja +0x7a` and `cmp cl, [esp+0x24]`, whose bytes are `wz:L$$`.
    spelled = b"\x90\x77\x7a\x3a\x4c\x24\x24\x90"
    code, rdata = 0x60000020, 0x40000040
    plain = pe_image([(b".text", code, spelled, None), (b".rdata", rdata, b"\0z_open\0", None)])
    first = 0x40 + 24 + 224 + 80
    expect("a run of a PE image's code that spells the core's name is no finding",
           found(plain) == 0 and pe_code_spans(plain) == [(first, first + 8)]
           and len(outside_code(plain)) == len(plain))
    expect("the same bytes, and a name, in a PE image's constants are each a finding",
           [found(pe_image([(b".text", code, b"\x90" * 8, None), (b".rdata", rdata, stored, None)]))
            for stored in (spelled, b"\0wz_open\0")] == [1, 1])
    expect("a name after a PE image's last section (an overlay) is a finding",
           found(pe_image([(b".text", code, spelled, None)], overlay=b"\0wz_open\0")) == 1)
    merged = pe_image([(b".text", code, spelled, None)], directories={1: (0x1000, 8)})
    expect("a PE image whose code section holds its import directory is read whole, its code's run a finding",
           pe_code_spans(merged) is None and found(merged) == 1
           and pe_code_spans(pe_image([(b".text", code, spelled, None)], directories={1: (0x2000, 8)}))
           == [(first - 40, first - 32)])
    over = [pe_image([(b".text", code, spelled, 0x40)]),
            pe_image([(b".text", code, spelled, None), (b".rdata", rdata, b"\0" * 8, first)]),
            pe_image([(b".text", code, spelled, None)], count=40)]
    expect("a PE image whose code lies over its headers or another section, or whose section table runs past "
           "the file, is read whole",
           [pe_code_spans(image) for image in over] == [None] * 3 and [found(image) for image in over] == [1] * 3)
    tables = aes_tables()
    expect("AES's round tables are eight of 256 words, and three of encryption's spell the core's name in one",
           [len(table) for table in tables] == [1024] * 8
           and [core_names(run) for table in tables for run in token_runs(table) if core_names(run)] == [["wZ"]] * 3)
    ciphered = b"\0z_open\0" + b"".join(tables)
    cut, named = bytearray(ciphered), bytearray(ciphered)
    cut[9 + 1024] ^= 1
    named[9 + 100:9 + 109] = b"\0wz_open\0"
    expect("a whole table among an image's constants is no finding, in a PE image and in an ELF",
           found(pe_image([(b".rdata", rdata, ciphered, None)])) == 0
           and found(elf_facts.build_elf([(".rodata", 1, ciphered, None)])) == 0)
    expect("a table one byte of which is another's is read, and so is a name laid over a table, beside one, or "
           "spelled as a table spells it outside one",
           [found(pe_image([(b".rdata", rdata, bytes(stored), None)]))
            for stored in (cut, named, ciphered + b"\0wz_open\0", b"\0--wZ\0")] == [1, 1, 1, 1])
    source = build_normalization.CHECKOUT / "vendor" / "tf-psa-crypto" / "drivers" / "builtin" / "src" / "aes.c"
    if source.is_file():
        words = [bytes.fromhex("".join(reversed(row))) for row in
                 re.findall(r"V\(([0-9A-F]{2}), ([0-9A-F]{2}), ([0-9A-F]{2}), ([0-9A-F]{2})\)",
                            source.read_text(encoding="utf-8"))]
        expect("the tables are the ones the vendored Mbed TLS writes out",
               b"".join(words) == tables[0] + tables[4])
    else:
        print("  shipped-names selftest: SKIP the vendored Mbed TLS's tables: its submodule is not checked out "
              "(not a pass)")
    expect("bytes that are no PE image are read whole",
           pe_code_spans(binary) == [] and outside_code(binary) == binary)

    def coff_object(sections: list[tuple[bytes, int, bytes]], symbols: int = 0) -> bytes:
        """An x86 COFF object of the sections (name, characteristics, stored bytes), its symbol table
        at `symbols` when not 0."""
        at = 20 + 40 * len(sections)
        rows, body = b"", b""
        for name, flags, stored in sections:
            rows += (name.ljust(8, b"\0") + b"\0" * 8 + len(stored).to_bytes(4, "little")
                     + (at + len(body)).to_bytes(4, "little") + b"\0" * 12 + flags.to_bytes(4, "little"))
            body += stored
        return ((0x014C).to_bytes(2, "little") + len(sections).to_bytes(2, "little") + b"\0" * 4
                + symbols.to_bytes(4, "little") + b"\0" * 8 + rows + body)

    def archive(*members: bytes, size: bytes | None = None) -> bytes:
        out = b"!<arch>\n"
        for member in members:
            stated = size if size is not None else str(len(member)).encode()
            out += b"/0".ljust(16) + b"0".ljust(12) + b"0".ljust(6) * 2 + b"644".ljust(8) + stated.ljust(10) + b"`\n"
            out += member + b"\n" * (len(member) % 2)
        return out

    member = coff_object([(b".text", code, spelled), (b".rdata", rdata, b"\0z_open\0")])
    short = b"\0\0\xff\xff" + b"\0" * 16 + b"wz_open\0p.dll\0"
    expect("a static library's object is read by its own section table, its code's run no finding",
           found(archive(member, b"x")) == 0 and len(outside_code(archive(member, b"x"))) == len(archive(member, b"x")))
    expect("a name in an object's constants, in an import library's short member and in a member the "
           "library cannot tell apart is each a finding",
           [found(archive(coff_object([(b".text", code, b"\x90" * 8), (b".rdata", rdata, b"\0wz_open\0")]))),
            found(archive(short)), found(archive(member, size=b"x"))] == [1, 1, 1])
    expect("an object whose code lies over its symbol table is read whole",
           coff_object_code_spans(coff_object([(b".text", code, spelled)], symbols=60)) is None
           and coff_object_code_spans(short) == [])
    elf = bytearray(elf_facts.build_elf([(".text", 1, spelled, None), (".rodata", 1, b"\0z_open\0", None)]))
    shoff = int.from_bytes(elf[0x28:0x30], "little")
    elf[shoff + 64 + 8:shoff + 64 + 16] = (6).to_bytes(8, "little")
    overlapped = bytearray(elf)
    overlapped[shoff + 128 + 24:shoff + 128 + 32] = elf[shoff + 64 + 24:shoff + 64 + 32]
    expect("an ELF's code section (SHF_EXECINSTR) is not read, its constants are, and one whose code lies "
           "over another section is read whole",
           found(bytes(elf)) == 0 and elf_code_spans(bytes(overlapped)) is None and found(bytes(overlapped)) == 1
           and found(bytes(elf).replace(b"\0z_open\0", b"\0wz_ope\0")) == 1)
    expect("a file whose words are its maker's, as the licence it carries, is read for its name alone",
           core_name_findings(b"wz\n", "LICENSE", content=False) == []
           and len(core_name_findings(b"x\n", "wz-LICENSE", content=False)) == 1)

    # The files a text carries in data: URIs. Red where a URI is read as the letters it is written in, or
    # what it holds is not read.
    def png(*chunks: tuple[bytes, bytes], tail: bytes = b"") -> bytes:
        return PNG_MAGIC + b"".join(struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
                                    for kind, body in ((b"IHDR", bytes(13)), *chunks, (b"IEND", b""))) + tail

    def uri(data: bytes, kind: str = "image/png") -> str:
        return f"data:{kind};base64,{base64.b64encode(data).decode('ascii')}"

    def page(source: str, words: str = "The link.", quote: str = '"') -> list[str]:
        return core_name_findings(f"<html>\n<p>{words}</p>\n<img src={quote}{source}{quote}>\n</html>\n".encode("utf-8"), "a.html")

    spelled = [data for data in (png((b"IDAT", bytes(pad) + base64.b64decode("/wz/"))) for pad in range(3))
               if "/wz/" in uri(data)]
    expect("a page whose picture's base64 spells the core's name by chance holds no name of the core, though the "
           "letters it is written in do",
           len(spelled) == 1 and core_names(uri(spelled[0])) == ["wz"] and page(uri(spelled[0])) == []
           and page(uri(spelled[0]).replace("/wz/", "/w\nz/")) == [])
    expect("the core's name in the page's own words is found beside such a picture, and right after its URI",
           page(uri(spelled[0]), "What wz adds.") == [f"a.html: {CORE_NAME_KIND}: 'wz' in '<p>What wz adds.</p>'"]
           and len(page(uri(spelled[0]) + '" alt="of wz')) == 1
           and len(page(uri(spelled[0]) + " of wz", quote="")) == 1)
    expect("the core's name in a text of a picture is found, plain, compressed or of the international kind, in its "
           "keyword, in a colour profile and in a chunk of another kind",
           [page(uri(png(chunk))) for chunk in (
               (b"tEXt", b"Comment\0drawn by wz"), (b"zTXt", b"Comment\0\0" + zlib.compress(b"drawn by wz")),
               (b"iTXt", b"Comment\0\0\0en\0\0drawn by wz"),
               (b"iTXt", b"Comment\0\1\0en\0\0" + zlib.compress(b"drawn by wz")), (b"tEXt", b"by wz\0x"),
               (b"iCCP", b"icc\0\0" + zlib.compress(bytes(4) + b"wz_profile" + bytes(4))), (b"eXIf", b"\0\0wz_draw\0"))]
           == [[f"a.html: {CORE_NAME_KIND}: 'wz' in {told!r}"] for told in
               ("tEXt: drawn by wz", "zTXt: drawn by wz", "iTXt: drawn by wz", "iTXt: drawn by wz", "tEXt: by wz",
                "iCCP: wz_profile", "eXIf: wz_draw")])
    svg = '<svg xmlns="http://www.w3.org/2000/svg"><text>%s</text></svg>'
    percent = "data:image/svg+xml,%3Csvg%3E%3Ctext%3E{}%3C/text%3E%3C/svg%3E"
    expect("an SVG picture is read as the text it is, in base64 or in percent codes, and a picture it carries is read",
           [len(page(source)) for source in
            (uri((svg % "a link").encode("utf-8"), "image/svg+xml"), uri((svg % "wz").encode("utf-8"), "image/svg+xml"),
             percent.format("link"), percent.format("%77z"),
             uri(f'<svg><image href="{uri(png((b"tEXt", b"a" + bytes(1) + b"wz")))}"/></svg>'.encode("utf-8"),
                 "image/svg+xml"))] == [0, 1, 0, 1, 1])
    whole = png((b"tEXt", b"a\0b"))
    broken = {"no base64": "data:image/png;base64,%%%%", "no base64 of its length": "data:image/png;base64,AAAAA",
              "a picture of another kind": uri(b"\xff\xd8\xff\xe0"), "a PNG cut short": uri(whole[:-12]),
              "a chunk whose check sum is another's": uri(whole.replace(b"a\0b", b"a\0c")),
              "bytes after the picture": uri(whole + b"wz"),
              "a compressed text that is none": uri(png((b"zTXt", b"a\0\0wz"))),
              "a compressed text cut short": uri(png((b"zTXt", b"a\0\0" + zlib.compress(b"wz" * 9)[:-3])))}
    for name, source in broken.items():
        told = page(source)
        expect(f"a URI that cannot be read ({name}) is a finding at its line",
               len(told) == 1 and told[0].startswith(f"a.html:3: {UNREAD_URI_KIND}: 'data:"))
    with tempfile.TemporaryDirectory() as tmp:
        tree = pathlib.Path(tmp)
        by_chance = next(data for data in (png((b"IDAT", bytes(pad) + base64.b64decode("a/CI/aaa"))) for pad in range(3))
                         if "/CI/" in uri(data))
        (tree / "a.html").write_text(f'<img src="{uri(by_chance)}">\n<img src="{uri(png((b"tEXt", b"a" + bytes(1) + b"our CI")))}">\n',
                                     encoding="utf-8")
        found = verification_word_path_findings(tree, tree)
        expect("the other word rules read a picture by its texts as well, at the line it stands at, and not the letters "
               "it is written in",
               [w for _, w, _ in verification_words(uri(by_chance))] == ["CI"]
               and len(found) == 1 and found[0].startswith("a.html:2: ") and "'CI'" in found[0])
    many = core_name_findings(b"\n".join([b"wz"] * (SHOWN + 2)), "t")
    expect("past the shown names of a file, the rest are counted",
           len(many) == SHOWN + 1 and many[-1] == f"t: {CORE_NAME_KIND}: 2 more")
    expect("a directory of packaged texts is read for a source directory a citation names, a header's include "
           "path is not one",
           kinds(text_findings(b" * (`vendor/zenoh-pico/CMakeLists.txt` @\n * rule H3 of docs/design/z.md\n", "h"))
           == [SOURCE_DIRECTORY_KIND] * 2
           and text_findings(b"#include <zenoh-pico/config.h>\n", "h") == [])
    expect("a file the package carries under another name is found by that name, not inside a longer one",
           kinds(text_findings(b" * a program includes zext.h after zenoh-pico.h\n", "h", absent=("zext.h",)))
           == [ABSENT_KIND]
           and text_findings(b" * zext_spi.h, INCLUDE_ZEXT_H\n", "h", absent=("zext.h",)) == []
           and text_findings(b" * a program includes zext.h\n", "h") == [])
    with tempfile.TemporaryDirectory() as tmp:
        top = pathlib.Path(tmp)
        (top / "include").mkdir()
        (top / "config").mkdir()
        (top / "include" / "a.h").write_text("/* what wz adds */\n", encoding="utf-8")
        (top / "config" / "c.schema.json").write_text('{"x-zext-foo": "a value"}\n', encoding="utf-8")
        (top / "config" / "e.schema.json").write_text('{"x-wz-foo": "a value"}\n', encoding="utf-8")
        (top / "LICENSE").write_text("the maker's licence names wz\n", encoding="utf-8")
        found = core_name_path_findings(top, (), top, ("LICENSE",))
        expect("a package is read file by file for the core's names, each file named by its path in it, a "
               "licence file for its name alone",
               [f.split(": ")[0] for f in found] == ["config/e.schema.json", "include/a.h"]
               and path_findings(top / "config", Rule(), top)
               == ["config/e.schema.json: an internal name: 'x-wz-foo'"])
    why_not = toolchain_arms(expect)
    if why_not:
        print(f"  shipped-names selftest: SKIP the pinned toolchain's prebuilt libraries: {why_not} (not a pass)")
    print(f"  shipped-names selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="A packaged file's paths and internal names (see the module doc).")
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", nargs="+", metavar="PATH")
    mode.add_argument("--uninhabited", nargs="+", metavar="PATH")
    mode.add_argument("--release-image", nargs="+", metavar="PATH")
    mode.add_argument("--imports", nargs="+", metavar="PATH")
    mode.add_argument("--selftest", action="store_true")
    ap.add_argument("--own", action="append", default=[], metavar="NAME")
    ap.add_argument("--internal", action="append", default=[], metavar="NAME")
    ap.add_argument("--names-file", type=pathlib.Path)
    args = ap.parse_args(argv)
    if args.selftest:
        return selftest()
    if args.uninhabited:
        rc = 0
        for name in args.uninhabited:
            path = pathlib.Path(name)
            if not path.exists():
                print(f"shipped-names: {path} does not exist", file=sys.stderr)
                return 2
            for finding in uninhabited_path_findings(path):
                print(f"  shipped-names FAIL: {finding}", file=sys.stderr)
                rc = 1
        return rc
    if args.release_image:
        rc = 0
        for name in args.release_image:
            path = pathlib.Path(name)
            if not path.is_file():
                print(f"shipped-names: {path} is not a file", file=sys.stderr)
                return 2
            for finding in release_image_findings(path.read_bytes(), str(path)):
                print(f"  shipped-names FAIL: {finding}", file=sys.stderr)
                rc = 1
        return rc
    if args.imports:
        try:
            table = read_import_table(IMPORT_TABLE.read_text(encoding="utf-8"))
        except (OSError, ValueError) as err:
            print(f"shipped-names: {IMPORT_TABLE.name}: {err}", file=sys.stderr)
            return 2
        rc = 0
        for name in args.imports:
            path = pathlib.Path(name)
            if not path.is_file():
                print(f"shipped-names: {path} is not a file", file=sys.stderr)
                return 2
            if path.name not in table:
                print(f"shipped-names: {path.name} has no row in deploy/{IMPORT_TABLE.name}", file=sys.stderr)
                return 2
            for finding in import_findings(path.read_bytes(), table[path.name]):
                print(f"  shipped-names FAIL: {path}: {finding}", file=sys.stderr)
                rc = 1
        return rc
    try:
        extra = read_names(args.names_file) if args.names_file else ()
    except OSError as err:
        print(f"shipped-names: {err}", file=sys.stderr)
        return 2
    rule = Rule(internal=tuple(args.internal) + extra, own=tuple(args.own))
    rc = 0
    for name in args.check:
        path = pathlib.Path(name)
        if not path.exists():
            print(f"shipped-names: {path} does not exist", file=sys.stderr)
            return 2
        for finding in path_findings(path, rule):
            print(f"  shipped-names FAIL: {finding}", file=sys.stderr)
            rc = 1
    return rc


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
