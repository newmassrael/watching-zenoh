# The C ABI baseline

Status: reference, 2026-12-22.

What the pico C ABI's baseline holds, how `scripts/lib/capi_abi_baseline_gate.py` reads it, and
which changes it accepts: the surface only grows within one ABI major, and a break moves the major
(section 10). The baselines are `docs/abi/capi-pico/*.json`; the numbers they record come from the
register (`docs/design/abi-revision-at-landing.md`).

## 1. What a program depends on

A C program compiled against the public headers and linked to the built library depends on:

- the **names** it links: the functions and data the library exports;
- the **prototypes** of those functions: the return type and each parameter's type, as the
  calling convention lays them out;
- the **layouts** of the types it allocates, reads or passes by value: each struct's and union's
  size and alignment, and each member's offset, size and type;
- the **values** it compiles in: the enumerators and the integer macros of the headers.

A change to any of these, other than one the program cannot observe, breaks a program built
before it. That is the whole population. The library's behaviour is not part of it; the parity,
stability and formal gates hold behaviour.

## 2. Where each fact is read

Nothing is parsed out of header text. A gate that read the text would pin what the author just
edited, and a C header's layout is not written in its text: it is the compiler's reading of the
text for one target. So each fact is read from what a compiler or a linker produced:

| Fact | Read from |
|---|---|
| exported names | the built library: `nm -D --defined-only` (ELF), the export table (PE) |
| the functions declared | the compiler's AST of the public headers (its own frontend command, `zig cc -###`, with the action changed to a JSON dump), kept to the declarations whose names are expanded in the public include trees, whatever they start with; a function the headers define `static` is held with that word |
| prototypes, layouts, enumerators | DWARF of a probe object: the public headers compiled with `-g`, one translation unit holding a variable of the pointer type of each function and variable (clang leaves an unused declaration out of DWARF) |
| integer macros | the same compiler's `-E -dD`, kept to the macros the public headers define, the arm's capability macros `ZEXT_FEATURE_*` among them, but for the one a header guards itself by, each evaluated as an enumerator of one translation unit, whose value the same AST dump says |
| the linkage a C++ program asks for | the undefined symbols (`readelf --syms`) of a C++ object of the same headers (section 7) |

What tells a public name from a system header's is where its header lies, never how it is spelled: a list of
prefixes once kept every `ze_` function and type out of the baselines. A name C reserves, an underscore
first, is left out: zenoh-pico writes what is its own so. A type a public one holds by value is held whatever its name, since a
program that allocates the one allocates the other.

A declaration belongs to the header its name is expanded in. Neither the start of its source range
nor the spelling of its name says that: a function returning `bool` starts with stdbool.h's macro,
spelled in the compiler's own header, and a name a macro pastes (`z_internal_##name##_check`) is
spelled in the compiler's scratch space. Reading the range's start once kept every function that
returns `bool` out of the population. The JSON dump states each macro location's expansion beside
its spelling, so the gate reads the expansion of the name. A place the compiler names that is no
file (`<built-in>`, `<command line>`, `<scratch space>`) is in no public tree, though joined to
the probe's directory it reads as a path inside it: every location the gate reads, of a
declaration or of a line marker, counts only when it is a file that exists.

**A landing reads again only what the headers declare otherwise.** `--write` is part of every landing that
numbers a change, and most number none of a declaration: of the 30 landings to 2026-12-26 that wrote the
baselines, 21 moved macros alone, the revision among them. A baseline therefore records the digest of the
program its functions and types were read of (`read_from`): the preprocessor's output, every macro
expanded and every `#if` taken, without the definitions themselves, which are in effect already, and
without line numbers. Where the headers still make that program, `--write` takes the recorded functions
and types and reads the macros alone; where they make another, the pair of arm and target is read whole. The
digest holds the gate's own text and the compiler's version, so another reader reads anew. `--check` takes
nothing recorded: it reads every pair whole and compares, and is what finds a baseline edited by hand.

This is how libabigail reads an ABI (DWARF of the artifact). libabigail itself is not used, because it is
not installed here and is not pinned. The probe is the only reading that sees a header as a
program's compiler sees it: through the `config.h` of the library's arm, with the target's data
model.

## 3. Which builds are held

The probe is compiled once for each pair of arm and target.

- **Arms.** Each arm is a pico-ABI build the package script can make (`pico_windows_package.py`
  `resolve_build`):
  - the preset of every original whose base ABI is `pico`;
  - every registered profile whose base is `zenoh-pico`.

  The arm decides `config.h` (`wz_config.pico_config_header`) and the exported set. The arm
  list is derived. An arm with no baseline is a failure, so a new arm is held on
  purpose.
- **Targets.** Each target has its own data model:
  - `x86_64-linux-gnu` (LP64), on platform `linux-x86_64-glibc`;
  - `aarch64-linux-gnu` (LP64, AAPCS64), on platform `linux-aarch64-glibc`;
  - `x86_64-windows` (LLP64, MSVC's layout), on platform `windows-x86_64-msvc`;
  - `x86-windows` (ILP32, MSVC's i686 layout), on platform `windows-x86-msvc`: the 32-bit
    build beside the 64-bit one.

  A target names the Rust triple of the library a program there links, and its platform is the
  one `wz_config.platform_of_triple` finds for that triple, as `pico_windows_package.package_header`
  finds the platform a package's header is rendered for. So the `config.h` the gate reads of an
  arm is the one the profile builds, from the profile's text through the one
  Kconfig resolver, never a header kept beside it; the selftest holds the two equal for every arch
  the package script builds, and holds that a profile turning a capability on turns its macro on.

  The thumbv7em MCU target joins once a pico platform header for it compiles without a board's
  SDK. Today every MCU platform header of zenoh-pico includes its RTOS.

- **Which pairs are held.** An arm is held on a target when the target's platform in the
  catalogue (`deploy/wz-config.toml`, `[[platform]]`) provides every facility the arm's
  capabilities may ask for (`os_needs`, read with `wz_config.platform_gaps`). A raw Ethernet arm
  is therefore held on Linux and not on Windows, by the same declaration the entry contract reads.
  When the catalogue cannot say, the pair is **not judged**. That is printed, and it is not a pass.
  Every target's platform has a row,
  so every pair is judged today. The Windows row (`windows-x86_64-msvc`, libc `msvc`) states
  the facilities wz's own Windows code provides: threads, TCP and UDP sockets, multicast, the
  file system, entropy, the wall clock, the interface list and name resolution. It does not
  state Unix sockets or raw Ethernet, so the raw Ethernet arm is not held there.

- **One compiler.** gcc and clang spell a type's name differently in DWARF (`long int`,
  `long`), and two versions of one compiler may too. A baseline that a machine's own compiler
  wrote would differ from machine to machine. Every target is therefore read by one pinned
  compiler: `zig cc` (zig 0.16.0). It carries clang and the C headers of each target (glibc,
  MinGW-w64), and a zig of another version is a refusal.
  - `scripts/provision-zig.sh` installs it from ziglang.org's release archive, pinned by the
    SHA-256 ziglang.org publishes, in the checkout's products (`target/zig-0.16.0`), where the gate
    looks first; a zig on PATH serves when it is the same version.
  - The gate runs in Layer C0, which provisions the compiler first; a change of a profile selects
    its unit (docs/design/abi-revision-at-landing.md, section 7).
    Where zig, `readelf` or kconfiglib is absent it defers out loud, which is not a pass; under
    `WZ_C0_REQUIRE` or `WZ_KCONFIG_REQUIRE` it fails instead, because that job provisions them.
  - DWARF is read with `readelf`, which reads an ELF object of any architecture.
  - The Windows target is compiled for the `x86_64-w64-windows-gnu` ABI. Its struct and
    bit-field layout is MSVC's (checked on a struct with a bit-field: `long` 4 bytes, the
    bit-field in its own `int` unit). It is emitted as an ELF object, because zig writes CodeView
    for COFF. The object format is only the container.
  - zenoh-pico's `platform/windows.h` defines a function named `__asm__`, which MSVC reads as an
    identifier and clang as a keyword. The probe therefore includes the system headers first and
    renames that identifier for the public headers only, reading them as MSVC does.

## 4. What may change

The baseline is one JSON file per arm and target under `docs/abi/capi-pico/`. It is declared, not
derived: a baseline that followed the population could not fail. A change compared with the
baseline falls into exactly one class.

**Additions** are compatible:
- a new exported name, with its prototype;
- a new type;
- a new enumerator in an enum the baseline declares open. The gate declares the open enums
  (`OPEN_ENUMS` in the gate) and `--write` records them in each baseline; an enum the headers
  declare outside that set is a finding, so no enum is closed by being forgotten. Every enum of
  the public headers is open: each is a domain of the zenoh protocol or of zenoh-pico's API,
  which upstream has extended across releases (congestion control gained `BLOCK_FIRST`), and a
  program treats a value it does not know as unknown, as every extensible C API asks of its
  callers. A new value keeps the enum's size. Moving an enum from open to closed is a break. (`capi_unknown_value_policy.py` holds
  `wz_dissect.h`'s value families, not these enums.)
- a new macro;
- a member added at the end of a sized struct, that is a struct whose first member is
  `size_t struct_size` (`docs/design/zext-abi-extensibility.md` section 1). The struct's size
  grows, and the offset, size and type of every member it had stay as they were;
- a member, a parameter or a return spelled by another typedef of the same arithmetic type, as when a
  family of constants held in a `uint8_t` is given a type of its own. A typedef is another name of a
  type and no new one (C11 6.7.8), so a program built before calls and lays out as it did, and its
  source compiles. A typedef moved to another type is a break.

**Breaks** are every other change:
- a name removed;
- a prototype changed in any parameter or in the return type;
- a type's size or alignment changed, except a sized struct that grew;
- a member moved, resized, given another type or removed;
- a member added anywhere but the end, or added to a struct that is not sized;
- an enumerator's value changed or removed, or one added to a closed enum;
- a macro's value changed or removed.

**How a change is accepted.** The gate never rewrites the baseline. `--write` does, at the landing
of the change and nowhere else (`docs/design/abi-revision-at-landing.md`): a lane declares its
change in a pending record (`docs/abi/pending/<name>.toml`: an addition; a meaning, which
changes what a door does and no signature, value or layout; or a break; a meaning and a break
carry their reason and who approved them), the gate holds the declared kind to the change it
finds (its section "Declared changes"), and the landing queue's `abi-file` action numbers it in
the register (`docs/abi/capi-pico/register.toml`), writes the files generated from the register
and runs `--write` with the pinned compiler, judged against the baselines of the tip it lands
on. A lane writes no number and no baseline. The landing moves one of two numbers, and the gate
checks that it did:
- **Additions** require the stamp's revision to move (`WZ_CAPI_PICO_ABI_REVISION` in the generated
  `crates/wz-capi-pico/src/revision_generated.rs`, which the stamp carries; `abi_stamp_gate.py`
  reads it out of the `wz-abi-stamp` note and holds it to the register's revision). The baseline
  records the revision it was written at. A program can then ask whether a door is there.
- **Breaks** require the revision to move and a reason line in the baseline's `changes` list,
  and, within a major marked released (`WZ_CAPI_PICO_RELEASED_MAJORS`), the ABI major to
  move (`WZ_CAPI_PICO_ABI_MAJOR`, beside the revision in `revision_generated.rs`; the landing of
  a break record moves it when the current major is released), which is a new library name
  (section 10). Within a released major a break is refused, but for the erratum of section 5.

## 5. No freeze, and the erratum

No baseline is frozen and the gate has no one-time re-baseline: a break is judged by the ABI major
(section 10, the owner's ruling of 2026-12-04).

**An erratum.** A major holds what a program can link. A function the headers declared and the
arm never exported could not be linked by any program, so dropping its declaration from that arm
breaks no program and does not move the major. The gate does not leave that judgement to a person.
A baseline loses functions within its major only when all three of these hold, and both `--write`
and `--check` (on a committed baseline's change) prove them:
1. every break is a function's removal: no type, prototype, member, enumerator or macro changed;
2. the extension headers (`zext.h` and the `zext/` headers it includes) still declare each
   removed function, only under `#if` blocks of the file that declares it that name capability
   macros (`ZEXT_FEATURE_*`, `Z_FEATURE_*`) and nothing else, and the arm's own `config.h` turns
   them off. The gate proves the second half with the preprocessor: it puts a marker line before
   each declaration in a copy of the file that declares it, places the copies of every extension
   header ahead of the public ones, preprocesses them as the probe reads that arm and target, and
   the marker must be gone;
3. `--reason` names why.

The change is recorded in the baseline's `changes` as
`{"erratum": "declared, never exported by this arm", "functions": [...]}` with its reason. Every
other break within a major is refused: it moves the major. That the arm's library exports exactly what
`zext.h` declares under its `config.h` is the export side of the same statement, and
`scripts/pico-additional-forms.sh` holds it on the built libraries.

## 6. Tests of the gate

`--selftest` drives each class of section 4 over a fixture header and a fixture symbol list, on
the host's compiler:
- each break is refused by name;
- each addition passes once the revision moves, and fails without that;
- a sized struct that gained a middle member is refused;
- a closed enum that gained a value is refused;
- an arm with no baseline is refused;
- a target with no compiler is reported as deferred;
- a fixture declared inside `extern "C"` links every function by its C name, the same fixture
  without it fails by the function's name, and a static inline function, which the object
  defines, is not a finding;
- a fixture only C reads (`restrict`) fails as a C++ compile, with the compiler's words;
- a baseline that holds the names of the prefixes alone is judged by those, moves no revision for the
  names it lacks, and is rewritten whole by the next `--write` (section 8);
- a function returning stdbool.h's `bool`, one a public macro declares under a pasted name, and
  one a macro of a header outside the public tree declares in a public header are read; one that
  outside header declares itself is not;
- an array member is spelled with its length in each dimension;
- the arm's capability macros (`ZEXT_FEATURE_*`) and `ZEXT_HAS_*` are in the population. A program compiles by them (`#if ZEXT_FEATURE_X == 1`), so a capability that
  goes or changes its value is a break of the arm, as any macro is;
- a function declared under a capability guard the arm turns off is dropped within its major as
  an erratum; the same removal is refused when the arm's `config.h` turns the guard on, when a
  prototype changed beside it, and without a reason;
- a break within the major is refused, with a reason too; with the major and the revision moved
  and a reason it is accepted and recorded under the new major; with the major moved it is refused
  without a reason or without the revision moved, as an addition is without the revision moved;
  the major moved back is refused; the header's `ZEXT_ABI_MAJOR` moved is accepted with the major
  and refused without; a committed break is judged by the major its baseline records;
- a baseline belongs to the major it records, or, written before baselines recorded one, to the
  `ZEXT_ABI_MAJOR` its macros state; one that states neither is refused; a baseline whose major
  or revision is not the source's, or that holds a key `--write` does not write (`frozen`), is a
  finding.

- the header rules (section 9) on one fixture header: each kind of finding by its exact line, and
  nothing else (a sized struct, a filled one, bit-fields that fill their unit, a struct of another
  prefix, a function, a capability statement and a function-like macro under a guard, error names
  a macro or an enumerator defines).
- the population as a value (section 11): the core's value is `zenoh-pico.h` then `zext.h` and
  `zext_spi.h` on the target's platform, every name they declare; a population file is refused for
  a key it does not know, a required key it lacks, a target the gate does not hold, a root that is
  no directory, no prefix or a prefix that starts no identifier; a fixture library of other
  prefixes (`qx_`, `QX_`) is extracted as a model holding exactly its own functions and macros
  (not a name of the core's prefixes, not one of a directory searched after its roots, one its
  define turns on), and two models of it compare by `classify`;
- a population with one value changed (the fixture without its define) reads another model;
- `--compare` of a reading with itself is the same; an added function and a grown enum are named
  with both spellings, the enum a break unless the first reading declares it open; a changed
  prototype and a removed macro are breaks; a baseline of format 1, another format, a kind missing,
  a spelling that is no string and a reading of another target are refused.

- a profile kept outside this tree (section 12): the words the mode takes and refuses, where its
  baselines may lie, the targets it is held on, a change judged by its keeper's reason, and the
  whole door on a profile file, from no baseline to one written, broken, refused and written again.

The gate joins the pre-push list beside `drop_in_header_gate.py` and `run-ci.sh`.

## 7. C++ linkage

A C++ program includes the same headers and links the same library. It links a function by its C
name only when the header declares it inside `extern "C"`; otherwise the compiler asks the linker
for a mangled name the library does not export. A compile-only check (`-fsyntax-only`) does not
see that, because the failure is the linker's. `zext.h` once stood without the block, and a C++
program failed to link every `zext_*` door.

So `--check` reads each arm's linkage from an object:
- **The translation unit.** One C++17 source (`-std=c++17`, without GNU extensions, as a compiler
  other than clang or gcc reads the headers) includes `probe_head.c`, the same prelude the C probe
  compiles, under the arm's `config.h`. It holds a global of each function's address, over the
  functions the C probe accepted (the ones it dropped are not functions).
- **The compiler and the target.** `zig c++` (the pinned zig) on `x86_64-linux-gnu` alone.
  Linkage is spelled by the header text, not by the target, and that target's object is ELF, read
  by `readelf` as the DWARF is. Its Itanium C++ ABI mangles a free function as
  `_Z<length><name>...`, so a mangled symbol names its function without a demangler. The arms'
  baselines record one function set on every target, so no target declares a function the others
  do not.
- **The verdict.** Each function must appear among the object's symbols by its C name. A function
  the object asks for by a mangled name fails, with its name, as declared without C linkage. A
  function the object defines (a `static inline` of the headers) asks the linker for nothing and
  is not a finding. Headers that do not compile as C++ fail with the compiler's words.

The check reads linkage only. Whether the library exports each name is the export table's
question (section 2), and `--write` does not record linkage: a baseline holds what may change,
and C linkage may not.

## 8. The baseline's format

A baseline records the format its facts are spelled in (`version`). Changing the notation is not
changing the ABI, and the gate proves that rather than leaving it to a reading of the diff.

- **Format 2** writes a pointer's own qualifier after its star, as C does (`char *const`), and
  keys a struct, union or enum that a typedef of its own name names as `struct <T>` on every
  target.
- **Format 1** wrote every qualifier in front, so `char *const` and `const char *` were both
  `const char *`, and keyed such a type by its tag. A Windows target's compiler gives an anonymous
  struct its typedef's name as a tag, so the same struct had two keys across targets.

Every baseline is of format 2, and the gate refuses another. A baseline rewritten from format 1 says
`format 2: notation` in its `changes`.

**Which names it holds.** A baseline that states `"names": "declared"` holds the population of section 1 whole. One that states none was
written while the gate kept the names of `z_`, `zp_` and `zext_` alone. What it lacks is no change of the
headers, so it takes no revision: the probe reads both populations from one DWARF, such a baseline is
judged by the names it holds, and the next `--write` rewrites it whole and records `names: every one
the headers declare` in its `changes`. `--check` says how many are left, and judges a committed rewrite against
the headers' own reading. The names of wz's own headers were always held.

An array is spelled with its length in each dimension (`uint8_t[16]`, `uint8_t[2][3]`), read from
each subrange's `DW_AT_count`, which clang writes, or its `DW_AT_upper_bound`; `[]` is left for
an array that states none, a flexible array member. Both notations spell arrays so. Baselines
written while the gate read the upper bound alone spell every array `[]`, so their next rewrite
records each array's length as a break.

## 9. Header rules

The baseline holds what may change; four rules hold what the headers must be, and `--check` fails
on each finding, on every arm and target, naming the arms and targets it holds on. A finding is the
headers' to fix, not the rule's to relax. "zext's headers" below are the extension headers the
probe includes: `zext.h` and every `zext/` header it includes, each read by its own lines (the
probe's line markers name them), and a finding names the header and line it stands at.

1. **A sized struct's size is a `size_t` at offset 0.** Section 4 lets a struct grow only when its
   first member is `size_t struct_size`; a `struct_size` that is narrower or elsewhere makes a
   struct that looks sized and is not. Read from DWARF: the member's offset and its type's name.
2. **A `zext_` struct or union has no implicit padding.** A byte no member names cannot be set by a
   program, need not be cleared by a compiler and cannot be given a meaning by a later revision,
   since a program built before it left it as it was. Every bit is a member, `reserved_*` where it
   means nothing yet. Read from DWARF: each member's bits (a bit-field's own offset and width, the
   members of an anonymous struct or union in its place, a union's arms over one another), and
   every bit of the size no member holds is a finding, with the member it precedes or "at its end".
3. **A `ZEXT_FEATURE_*` guard in zext's headers encloses functions only.** A type or a constant
   costs the library nothing, and one that comes and goes with a capability makes two arms'
   programs compile by different layouts and values; a door, which the library carries, is what an
   arm leaves out. Read from the AST (each declaration's kind and the line its name is expanded
   at, section 2) and from the headers' `#if` lines, as the erratum reads guards (section 5). An
   object-like macro under such a guard is a finding too, except one that states the capability
   itself (`ZEXT_FEATURE_*`, `ZEXT_HAS_*`); a function-like macro is not. A declaration is seen
   on the arms that turn its guard on, so a guard no arm turns on is not read.
4. **A documented error code has a name a program can compare with.** Every error name a comment
   of zext's headers names (`Z_EINVAL` and zenoh-pico's other `Z_E*`, `Z_ERR_*`, `_Z_ERR_*`,
   `ZEXT_ERR_*`) must be an integer constant a public header defines for that arm: the probe
   evaluates each as an enumerator, as it evaluates macros, and the compiler names those it cannot.

## 10. The ABI major

There is no freeze, ever (owner's ruling, 2026-12-04; rule R0 of `docs/design/zext-conventions.md`).
The C ABI takes the long-term-correct structure whenever it is found, whatever the cost, and the
gate's one rule is:

- **Within one ABI major, only additions** (section 4), each moving the revision.
- **A break moves the major.** The major is one number of the register
  (`docs/abi/capi-pico/register.toml`), generated as `WZ_CAPI_PICO_ABI_MAJOR` in
  `crates/wz-capi-pico/src/revision_generated.rs`, beside the revision. `pico_windows_package.py` names
  the DLL with it where no product version is given (`<library>-<major>.dll`,
  `pico_windows_package.abi_major`; a product version names it instead, zext-conventions V5) and
  states it in the manifest's `core.abi_major` either way, which `--release` holds, the gate reads it with that same reader, `zext_library_get_version_info` answers it at run
  time (`abi_major`), and `zext/version.h` states it as `ZEXT_ABI_MAJOR` for a program's
  compile-time check, through the `zext/revision.h` it includes, generated from the same register.
  A library of a new major is a new file, so no program built against the old major loads it, and
  both install side by side. A break also needs `--reason`, and the revision moves with it. The
  major never moves back.
- **Each baseline records the major it belongs to** (`major`). A baseline written before baselines
  recorded it belongs to the `ZEXT_ABI_MAJOR` its own macros state. A break is recorded in its
  `changes` as `{"major": M, "revision": N, "reason": R, "breaks": [...]}`.
- **A major binds once it is marked released.** The released majors are one record,
  `released_majors` of the register, generated as `WZ_CAPI_PICO_RELEASED_MAJORS` beside the major
  in `revision_generated.rs` and recorded by the landing of a pending record with
  `release = true`, read by `pico_windows_package.py`'s `released_majors`, whose `--release` refuses
  a major the commit does not record. A break of a major not recorded there moves the
  revision alone, with its reason, since no program can have been built against it; from the commit
  that records the major, its breaks move it.
- `--write` refuses a break of a released major whose major did not move (unless it is the erratum of
  section 5), any break without a reason or a revision move, and an addition whose revision did not
  move; `--check` refuses a baseline whose major or revision is not the
  source's, one that holds a key `--write` does not write, and a committed baseline change that
  `--write` would have refused, judged at the major and revision that baseline records.

**The revision does not restart under a new major.** It stays one monotone integer (rule V1), as
libtool's `current` interface number counts on across incompatible changes (its `age` is what
resets) and Vulkan's `VK_HEADER_VERSION` kept counting from 1.2 into 1.3. Semantic versioning
restarts its minor under a new major because a reader compares the two as a pair; a program reads
the revision alone (`#if ZEXT_ABI_REVISION >= N`, V1). Kept monotone, a "since revision N" note
names one surface whatever the major, and a program's test keeps its meaning when the program is
rebuilt against a later major, where a count restarted at 1 would turn such a test off without a
word. The major alone says which library a program can load; the
revision orders the headers. The pair (major, revision) is what `zext_library_get_version_info` answers and
the DLL's version resource carries (`major.revision`).

The re-baseline of revision 12 (the extension's final form) was made under the earlier form of R0,
before any major was marked released, by a one-time path the gate no longer has; its entries stay in each baseline's
`changes` as history.

## 11. The population as a value

Sections 1 to 3 describe one population: the core's headers, read through an arm's `config.h` for
one target. The probe itself knows nothing of the core. What it reads is one value, `Population` in
the gate, and the core's population is one instance of it (`core_population`). Another library's
headers, another reference library say, are read by the same probe as another value, so the
two ABIs are two readings by one method and one notation. A second extractor would make two
readings of the same facts that drift apart.

| Field | Meaning | The core's value |
|---|---|---|
| `roots` | include directories searched in order; a declaration in them is the population's | `vendor/zenoh-pico/include`, `crates/wz-capi-port/include` |
| `overlay` | generated headers, written ahead of the roots and counted with them | the arm's `zenoh-pico/config.h` |
| `search` | include directories searched after the roots; their declarations are not the population's | none |
| `entries` | the headers a program includes, in order | `zenoh-pico.h`, `zext.h`, `zext_spi.h` |
| `prefixes` | the names of functions, variables and types kept, by what they start with | none stated: every one but the reserved |
| `macro_prefixes` | the same of object-like macros | none stated: every one but the reserved and the guards |
| `defines` | `-D` the compiler reads them with | the target's platform (`ZENOH_LINUX`, `ZENOH_WINDOWS`) |
| `std`, `flags` | the language standard and any other compile flag | `gnu11`, none |
| `target` | one of the gate's targets (section 3), with its flags | each target in turn |
| `prelude` | text before the entries | the Windows target's system headers and its `__asm__` rename |
| `rule_roots` | the directories whose headers the header rules (section 9) hold | `crates/wz-capi-port/include` |

Another library's headers may hold what is not its interface, so its population states the prefixes that are. The AST
dump is of the whole translation unit, read a declaration at a time and never held whole.

**The core's results do not move.** `--check` compares every committed baseline with the core's
population read through the value, fact by fact as before, and also rewrites each baseline from
that reading and compares the bytes with the committed file (`written_as`): a baseline whose facts
agree and whose bytes do not is a finding. That comparison needs the real headers of every arm and
target, so it belongs to `--check`, which runs where its memory is budgeted
(`scripts/lib/tool_budgets.toml`), not to `--selftest`, which runs fixtures on the session's
machine. Without kconfiglib `--check` defers every arm out loud, and under `WZ_C0_REQUIRE` or
`WZ_KCONFIG_REQUIRE` it fails. The Layer C0 job provisions kconfiglib and sets both
(`.github/workflows/ci.yml`, step "Layer C0 (armed)"), and a fleet unit of the lane does the same,
because it replays that step's provisioning lines and env (`scripts/lib/runci_plan.py`, "What a
unit is").

**`--extract --population <file> --out <model>`** reads a population file and writes its model.
The file is a JSON object:

- required: `target`, `roots`, `entries`, `prefixes` (not empty), `macro_prefixes` (may be
  empty);
- optional: `name` (the file's stem by default), `search`, `defines` (`NAME` or
  `NAME=VALUE`), `flags`, `std` (`gnu11` by default), `prelude`;
- paths are relative to the file's own directory. A key the gate does not read, a required key
  missing, a value of the wrong shape, a target the gate does not hold, a root that is no directory
  and a prefix that starts no C identifier are each refused: a population read past a mistake is a
  reading of other headers. `overlay` and `rule_roots` are the core's alone.

Extraction needs the pinned compiler, as `--write` does; without it nothing is written.

**The model** holds the keys `format` (`wz-capi-abi-model`), `version` (2, the baseline's
format, section 8), `population`, `target`, `prefixes`, `macro_prefixes`, then `functions`,
`variables`, `types` and `macros`, spelled exactly as a baseline of format 2 spells them. It holds no
`major`, `revision`, `open_enums` or `changes`, and it is judged by neither the header rules
nor C++ linkage. Those belong to the core's own surface: which change the core may make, and
what the core's headers must be. A model only states what a library's headers are.

**Comparing two readings.** The comparable form of a model and of a baseline is the same: its four
kinds, each a map from a name to its spelling (the gate's `current`). Two readings are the same
ABI when those maps are equal. `classify` sorts their difference into additions and breaks by
section 4's rules, given the enums the comparer declares open. Both readings must be of the same
target and come from the pinned compiler, since the spelling is that compiler's DWARF for that
data model (section 3).

**`--compare <a> <b> [--out <diff>]`** is that comparison as a command, so another tree reads its
result as data and does not import the gate. Each input is a model or a baseline of format 2. A
baseline of format 1, any other format, a kind that is no map of names to strings, and two readings
that state different targets are refused. The result goes to `<diff>`, or to stdout alone, and the
exit is 0 whenever the two were compared, the same or not. It is a JSON object:

| Key | Value |
|---|---|
| `format` | `wz-capi-abi-diff` |
| `version` | 1 |
| `a`, `b` | each input: `file` as given, `format`, `population` and `target` (`null` for a baseline) |
| `open_enums` | the enums the first input declares open (a baseline's `open_enums`; none for a model) |
| `same` | `true` when no name differs |
| `differences` | one object per name that differs, by kind (`functions`, `variables`, `types`, `macros`) and then by name |

Each difference holds `kind`, `name`, `change` (`added`, `removed` or `changed`), `class` and
the name's spelling in each input, `a` and `b` (`null` where it is absent). `class` is
`addition` or `break`, by section 4's rules: an added name is an addition, and a removed one is a
break. A changed one is an addition only when it grew a sized struct, or added a value to an enum
`open_enums` names, or raised a raise-only macro, or turned a capability macro from 0 to 1. `--check` and `--write` sort a baseline's
change by the same function (`differences`), so the command and the gate cannot disagree.

## 12. A profile kept outside this tree

Section 3's arms are wz's own: the presets and the profiles registered in `configs/profiles/`. A
repository that builds a library of a profile of its own (`--profile-file`,
docs/target-build-contract.md T13) holds that library's surface with the same probe:

- **`--write --profile-file PATH --baselines DIR [--target T]... [--reason R]`** writes
  `DIR/<ID>--<target>.json`, a baseline of format 2 as the core's are (its `stamp`, the core's default
  build's, is `null`);
- **`--check --profile-file PATH --baselines DIR [--target T]...`** compares the headers with them.

**Where they live is the caller's to say.** The profile and its baselines belong to the repository that
builds the library. `DIR` may lie in this checkout only where git ignores it, so a commit of the core
cannot take them.

**Which targets.** `--target` is given once for each target held: `x86_64-windows` and `x86-windows` are
the Windows x64 and x86 builds. Without it the profile is held on every target its capabilities can be
had on (section 3), and one it is not held on is named. A baseline of the profile in `DIR` whose target
was not asked is named as not judged, so a narrower question is not read as a whole one.

**Who answers for a change.** Section 4's classes hold, and section 10's rules do not: they ask for a
move of the core's revision or major, or a record in its register, none of which the profile's keeper
makes. A profile that turns a capability on changes its library's surface at the same revision of the
core. So:

| Change since the baseline | `--check` | `--write` |
|---|---|---|
| none | passes | writes the same bytes |
| an addition | fails, naming it | writes it |
| a break | fails, naming it | writes it with `--reason` alone, kept in `changes` with the core's major and revision |
| an older core than the baseline records | fails | the same |
| a newer core, with nothing else | fails | writes the new numbers |

What a break asks of the library's own version is its keeper's rule, as its version is
(`--product-version`, docs/design/capi-library-build.md section 4). The gate reads nothing of the
keeper's history: that a baseline was not edited by hand is for the repository that holds it.

`--check` also holds the arm to the header rules (section 9) and to C++ linkage (section 7), since a
profile no lane here builds may turn on a combination no arm here has; such a finding is the core's to
fix. A run that cannot judge is refused and never deferred: the caller asked about one library, and has
no other reading of it.
