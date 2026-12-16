# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a build of the library is instrumented with, as one value.

A library is built as its profile says, or as its profile says and under one instrumentation: a
sanitizer. `Instrumentation` is that choice, and whatever differs between two such builds is read
from it: the configuration cargo is given (`cargo_configs`), the target directory
(`directory`), what the processes that run the library are told (`told`) and what the finished
library holds (`lacks`). The tools that build one (`pico_upstream_programs.py`,
`pico_windows_fuzz.py`) hand the value on and ask it.
"""

from __future__ import annotations

import json
import pathlib
import sys
from collections.abc import Mapping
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


@dataclass(frozen=True)
class Instrumentation:
    """What a library is built under, or nothing (`NONE`, the one that is false). Made by
    `under_sanitizer` or `of_word`, so a build has one instrumentation and never two. `fuzzer` is what a
    fuzzer adds to its sanitizer: the flags that count the edges its inputs reach."""

    sanitizer: str = ""
    fuzzer: tuple[str, ...] = ()

    @staticmethod
    def under_sanitizer(name: str, fuzzer: tuple[str, ...] = ()) -> Instrumentation:
        if name not in SANITIZERS:
            raise ValueError(f"no sanitizer {name!r}: there are {', '.join(SANITIZERS)}")
        return Instrumentation(sanitizer=name, fuzzer=tuple(fuzzer))

    @staticmethod
    def of_word(word: str) -> Instrumentation:
        """The instrumentation `word` names, a fuzzer's apart: its flags are the fuzzer's own."""
        return Instrumentation.under_sanitizer(word) if word else NONE

    def __bool__(self) -> bool:
        return self != NONE

    @property
    def word(self) -> str:
        """The name a manifest, a log and a directory know it by; empty for none."""
        return self.sanitizer + ("-cov" if self.fuzzer else "")

    @property
    def title(self) -> str:
        return SANITIZERS[self.sanitizer].title if self.sanitizer else ""

    def rustflags(self, target: str = "") -> list[str]:
        """The flags that compile the library's crates for `target` under it."""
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

    def told(self, environ: Mapping[str, str]) -> dict[str, str]:
        """What a process that runs the library is told in its environment, for a caller whose own is
        `environ`: the sanitizer's options, those the caller states before its own."""
        if not self.sanitizer:
            return {}
        sanitizer = SANITIZERS[self.sanitizer]
        return {sanitizer.options_variable: environ.get(sanitizer.options_variable, sanitizer.options)}

    def lacks(self, image: bytes) -> list[str]:
        """What a library built under it holds that the ELF `image` does not, so it was not built so."""
        if not self.sanitizer:
            return []
        loads = SANITIZERS[self.sanitizer].loads
        return [] if loads in elf_facts.imported_symbols(image) else [f"the call of {loads}"]


NONE = Instrumentation()
