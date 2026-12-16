# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a build of the library is instrumented with, as one value.

A library is built as its profile says, or as its profile says and under one instrumentation: a
sanitizer, or LLVM's source-based coverage at one level. `Instrumentation` is that choice, and whatever differs between two such builds is read
from it: the configuration cargo is given (`cargo_configs`), the target directory
(`directory`), what the processes that run the library are told (`told`) and what the finished
library holds (`lacks`). The tools that build one (`pico_upstream_programs.py`,
`pico_windows_fuzz.py`) hand the value on and ask it.

An instrumented library is no product: its counters and checks are bytes and time of its own. `marks`
names what an image shows of one, by the image alone, so a tool that sizes or packages a library refuses
one whatever it was told of how it was built.
"""

from __future__ import annotations

import json
import pathlib
import re
import sys
from collections.abc import Iterable, Mapping
from dataclasses import dataclass

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import elf_facts  # noqa: E402  (what an ELF image calls and holds)

# The standard library a build under a sanitizer rebuilds under it, since rustc refuses to link
# crates built with another sanitizer, with the abort runtime the profile asks for.
BUILD_STD = ("std", "panic_abort")

# How a DLL under AddressSanitizer registers its globals: by an array each module's constructor
# hands the runtime. LLVM's other way on COFF puts each global in a COMDAT keyed by the global's own
# name, and an internal global's name is not its own once modules instrumented apart are linked
# into one, as the library's fat LTO does: the linker renames the global and not its COMDAT, so a
# global of one module stands as the key of another's, and where the names fall so the code
# generator ends with "Associative COMDAT symbol '...' is not a key for its COMDAT"
# (llvm/llvm-project#126936). Without those COMDATs no name decides whether the build passes.
WINDOWS_ASAN_GLOBALS = "-Cllvm-args=-asan-globals-live-support=0"


@dataclass(frozen=True)
class Sanitizer:
    """A sanitizer a build can be under: what its reports call it, the stem of the runtime the nightly
    ships for it (`librustc-<channel>_rt.<stem>.a`), the call every object instrumented with it makes
    into that runtime as it loads, and the variable and the options its processes run with where the
    caller states none."""

    title: str
    runtime: str
    loads: str
    options_variable: str
    options: str


# The sanitizers, by the name rustc's `-Zsanitizer` and the C compiler's `-fsanitize` give each.
SANITIZERS = {
    "address": Sanitizer("AddressSanitizer", "asan", "__asan_init", "ASAN_OPTIONS",
                         "detect_leaks=0:halt_on_error=1:detect_stack_use_after_return=1"),
    "thread": Sanitizer("ThreadSanitizer", "tsan", "__tsan_init", "TSAN_OPTIONS",
                        "halt_on_error=1:second_deadlock_stack=1"),
}


# The levels of rustc's `-Zcoverage-options`: what a region of the source is counted by.
COVERAGE_LEVELS = ("block", "branch", "condition")
COVERAGE_WORD = "coverage-"
# The file each process of a library under coverage writes its counters to: one a process (`%p`) and an
# image (`%m`), and kept as they are counted (`%c`), since a program of a play that is stopped ends
# without writing anything.
PROFILE_SUFFIX = ".profraw"
PROFILE_FILE = f"%c%p-%m{PROFILE_SUFFIX}"
PROFILE_VARIABLE = "LLVM_PROFILE_FILE"
COVERAGE_SECTIONS = ("__llvm_covmap", "__llvm_prf_cnts")

# What an instrumented image holds and no other does, by section (an ELF's, then a DLL's, whose names
# the header cuts at eight characters) and by symbol. A symbol is named as `nm` or an import table does.
_MARKED_SECTION = re.compile(r"__llvm_(cov|prf_)\w+|__sancov_\w+|asan_globals"
                             r"|\.l(cov|prf)\w*|\.SCOV.*|\.ASAN.*")
_MARKED_SYMBOL = re.compile(r"__(asan|tsan)_\w+|__sanitizer_cov_\w+|__llvm_profile_\w+"
                            r"|(asan|tsan|sancov)\.module_ctor\S*")


def marks(sections: Iterable[str], symbols: Iterable[str] = ()) -> list[str]:
    """What an image whose sections and symbols (imported or its own) are named so shows of an
    instrumentation, sorted; empty for one built under none."""
    return sorted({name for name in sections if _MARKED_SECTION.fullmatch(name)}
                  | {name for name in symbols if _MARKED_SYMBOL.fullmatch(name)})


@dataclass(frozen=True)
class Instrumentation:
    """What a library is built under, or nothing (`NONE`, the one that is false). Made by
    `under_sanitizer`, `with_coverage` or `of_word`, so a build has one instrumentation and never two.
    `fuzzer` is what a fuzzer adds to its sanitizer: the flags that count the edges its inputs reach.
    `coverage` is the level of source-based coverage."""

    sanitizer: str = ""
    fuzzer: tuple[str, ...] = ()
    coverage: str = ""

    @staticmethod
    def under_sanitizer(name: str, fuzzer: tuple[str, ...] = ()) -> Instrumentation:
        if name not in SANITIZERS:
            raise ValueError(f"no sanitizer {name!r}: there are {', '.join(SANITIZERS)}")
        return Instrumentation(sanitizer=name, fuzzer=tuple(fuzzer))

    @staticmethod
    def with_coverage(level: str) -> Instrumentation:
        if level not in COVERAGE_LEVELS:
            raise ValueError(f"no level of coverage {level!r}: there are {', '.join(COVERAGE_LEVELS)}")
        return Instrumentation(coverage=level)

    @staticmethod
    def of_word(word: str) -> Instrumentation:
        """The instrumentation `word` names, a fuzzer's apart: its flags are the fuzzer's own."""
        if word.startswith(COVERAGE_WORD):
            return Instrumentation.with_coverage(word[len(COVERAGE_WORD):])
        return Instrumentation.under_sanitizer(word) if word else NONE

    def __bool__(self) -> bool:
        return self != NONE

    @property
    def word(self) -> str:
        """The name a manifest, a log and a directory know it by; empty for none."""
        if self.coverage:
            return COVERAGE_WORD + self.coverage
        return self.sanitizer + ("-cov" if self.fuzzer else "")

    @property
    def title(self) -> str:
        if self.coverage:
            return f"LLVM source-based coverage ({self.coverage})"
        return SANITIZERS[self.sanitizer].title if self.sanitizer else ""

    def rustflags(self, target: str = "") -> list[str]:
        """The flags that compile the library's crates for `target` under it. Under coverage the legacy
        mangling is what a reader of the profiles demangles, and the counters are relocated as the
        library starts, which the profile's `%c` needs on ELF."""
        if self.coverage:
            return ["-Cinstrument-coverage", f"-Zcoverage-options={self.coverage}", "-Csymbol-mangling-version=legacy",
                    "-Zunstable-options", "-Cllvm-args=-runtime-counter-relocation"]
        if not self.sanitizer:
            return []
        globals_of = [WINDOWS_ASAN_GLOBALS] if target.endswith("-msvc") and self.sanitizer == "address" else []
        return [f"-Zsanitizer={self.sanitizer}", "-Cforce-frame-pointers=yes", *globals_of, *self.fuzzer]

    def cargo_configs(self, target: str, linker: pathlib.PurePath | None = None) -> tuple[str, ...]:
        """The configuration past the release's own that builds the library for `target` under it: the
        standard library rebuilt under a sanitizer, and the flags given to the target, which cargo joins
        after the configuration's own, where a `RUSTFLAGS` would replace them. `linker` is the MSVC
        linker a DLL is linked by, by its path, with its flavor last so it takes the place of the
        toolchain's own linker's: rustc links MSVC's runtime of a sanitizer through the MSVC linker
        alone, and with the toolchain's own it looks for a runtime no toolchain ships for an MSVC target."""
        if not self:
            return ()
        std = (f"unstable.build-std={json.dumps(list(BUILD_STD))}",) if self.sanitizer else ()
        flavor = [] if linker is None else ["-Clinker-flavor=msvc"]
        by = () if linker is None else (f"target.{target}.linker={json.dumps(str(linker))}",)
        return (*std, f"target.{target}.rustflags={json.dumps([*self.rustflags(target), *flavor])}", *by)

    def record(self) -> dict:
        """What a tree built once says of it: its word, and the flags the library's crates were given."""
        return {"word": self.word, "flags": self.rustflags()}

    def directory(self, stem: str) -> str:
        """The target directory of a build under it, from the tree's root, apart from every other build's, so
        none replaces another."""
        return f"target/{stem}-{self.word}"

    def told(self, environ: Mapping[str, str], profiles: pathlib.Path | None = None) -> dict[str, str]:
        """What a process that runs the library is told in its environment, for a caller whose own is
        `environ`: the sanitizer's options, those the caller states before its own; or, under coverage, the
        file in `profiles` it writes its counters to, which the environment never says: a caller that
        names no place for them is refused, since they would go wherever a process stands."""
        if self.coverage:
            if profiles is None:
                raise ValueError(f"no directory for the profiles of a library under {self.title}")
            return {PROFILE_VARIABLE: str(profiles / PROFILE_FILE)}
        if not self.sanitizer:
            return {}
        sanitizer = SANITIZERS[self.sanitizer]
        return {sanitizer.options_variable: environ.get(sanitizer.options_variable, sanitizer.options)}

    def lacks(self, image: bytes) -> list[str]:
        """What a library built under it holds that the ELF `image` does not, so it was not built so. The
        profile runtime is read by the variable it reads, since a stripped library names none of its own
        functions."""
        if self.coverage:
            held = {section.name for section in elf_facts.sections(image)}
            return ([f"{name} section" for name in COVERAGE_SECTIONS if name not in held]
                    + ([] if PROFILE_VARIABLE.encode() in image else ["profile runtime"]))
        if not self.sanitizer:
            return []
        loads = SANITIZERS[self.sanitizer].loads
        return [] if loads in elf_facts.imported_symbols(image) else [f"the call of {loads}"]


NONE = Instrumentation()
