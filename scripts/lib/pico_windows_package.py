#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R4551 (no register item) -- the Windows packages of the pico C ABI library, one for each
width of Windows: x64 and x86.

    pico_windows_package.py --build OUT --profile ID [--arch x64|x86] [--form single|split]
                            [--library NAME] [--crate PACKAGE] [--manifest-path CARGO_TOML]
                            [--ext-header NAME] [--ext-library NAME] [--plan PLAN | --run-text LIST | --first-link]
                            --license-file PATH [--license-file PATH ...] --notice-name NAME
                            --spdx-id EXPRESSION --copyright TEXT [--license-grants PATH]
                            [--notes DIR] [--rust-toolchain RELEASE]
    pico_windows_package.py --build OUT --profile-file PATH [the options of --profile ID]
    pico_windows_package.py --build OUT --preset ORIGINAL [--with FEATURE] [--arch x64|x86] [--form single]
                            [--plan PLAN | --run-text LIST | --first-link] [--notes DIR]
                            [--rust-toolchain RELEASE]
    pico_windows_package.py --plan PLAN (--profile ID | --profile-file PATH | --preset ORIGINAL [--with FEATURE])
                            [--library NAME] [--crate PACKAGE] [--manifest-path CARGO_TOML]
                            [--rust-toolchain RELEASE]
    pico_windows_package.py --type-check ID [ID ...] [--arch x64|x86] [--form single|split]
    pico_windows_package.py --type-check-release
    pico_windows_package.py --type-check-shipped PLATFORM
    pico_windows_package.py --dll-check-release [--plans DIR]
    pico_windows_package.py --dll-check-shipped x64|x86
    pico_windows_package.py --dll-repro ID [ID ...] [--arch x64|x86]
    pico_windows_package.py --compare-builds A B
    pico_windows_package.py --check [--notes DIR]
    pico_windows_package.py --measure [--arch x64|x86]
    pico_windows_package.py --size-plan ZIP PLAN
    pico_windows_package.py --size-judge ZIP READING-DIR
    pico_windows_package.py --size-features READING-DIR
    pico_windows_package.py --size-libraries ARCH I/N OUT
    pico_windows_package.py --size-wanted ARCH TEXTS-DIR WANTED
    pico_windows_package.py --size-recorded WANTED I/N OUT
    pico_windows_package.py --size-join ARCH TEXTS-DIR RECORDED-DIR
    pico_windows_package.py --pinned-toolchain
    pico_windows_package.py --source [--clean]
    pico_windows_package.py --verify DIR|ZIP [--license-grants PATH]
    pico_windows_package.py --test ZIP [--sanitizer address]
    pico_windows_package.py --release DIR TAG
    pico_windows_package.py --runtime-needs ARCHIVE
    pico_windows_package.py --selftest

`--build` makes, on a Windows host with the MSVC toolchain, a package of the pico C library
(`wz-capi-pico-lib`, which names the features of the ABI crate `wz-capi-pico`) built from a
registered profile (`configs/profiles/<ID>.conf`, resolved strictly by the pinned Kconfig
interpreter, as `wz_config.py --resolve-features pico` resolves it) for each width `--arch` names,
both when it names none: the DLL of the `release` build and its import library, the
headers a program compiles against, the examples, a configuration sample, the
usage notes and release notes its maker gives (`--notes`, below), the licence of the library and
the notices of everything it links, and `manifest.json`, the size and SHA-256 of every other
file. For each width it writes
`OUT/<name>/`, `OUT/<name>.zip` and `OUT/<name>.zip.sha256`, the width in `<name>` and the Rust
target in the manifest's `target`. The symbols of the DLL (its PDB) are not in the package:
they are kept apart, in `OUT/symbols/<name>.symbols.zip` with its `.sha256` line and a manifest of
their own naming the package and its commit, which a crash dump is read against (owner, 2026-12-01).
The builds write in cargo's target directory of the building workspace (`CARGO_TARGET_DIR` when it
is set), under `pico-nostd` and `pico-split`; one whose deepest path, a CMake check under the OUT_DIR
of a crate that builds C with CMake, would pass Windows' limit of 260 characters is refused before
it starts (`path_budget_refusal`), naming the directory: set `CARGO_TARGET_DIR` to a shorter one.

The manifest's `input_digest` (`sha256:<hex>`) is what a verdict on the package is keyed by: the
digest of exactly what its build read (`build_inputs.py`), taken from the build's own records and
no list kept here: rustc's dep-info of every unit of every cargo command that builds what the
package carries (the stable linker's too), its build scripts' `rerun-if-changed` and
`rerun-if-env-changed` declarations, the manifests, lock and configuration files cargo reads, what
this program opens and lists while it makes the package (`build_inputs.ReadLog`), the Rust and
C toolchains (`input_tools`) and the settings of the environment cargo and the compilers read. Every
path is named by the directory of the build it lies under, so a tree built in two places has one
digest; a commit that changes only what the build does not read (a document) leaves it as it was.
A file a unit's dep-info or a build script names that the digest leaves out refuses the package
(`input_record`), and so does a unit no dep-info names a file of. The record the
digest is made of is kept beside the package, in `OUT/inputs/<name>.inputs.json`, so the digest of
another tree is read with no build (`build_inputs.recheck`). `core.commit` and `built_from` stay
as the package's provenance, the commit it was made from, and key nothing.

`--rust-toolchain RELEASE` builds the package with that release of the Rust toolchain (`1.97.1`) in the
place of the one `rust-toolchain.toml` pins, to judge a library of another compiler. It must be
installed, with the standard library of each width built, and one that is not is refused by its name:
no other is taken in its place and none is installed (`toolchain_refusal`). The manifest then states
both, `toolchain.rustc` that built it and `toolchain.rustc_of_tree` that `rust-toolchain.toml` pins, and
what the package is for, `toolchain.made_for`: `judging` where they differ, which its release notes say
too and `--release` refuses, else `release`. The option is the one way to name another: with it
`RUSTUP_TOOLCHAIN` is not read, and without it a build whose compiler is not the pinned release is
refused whatever chose that compiler, that variable too.

`--type-check ID [ID ...]` compiles, without linking and on any host, what `--build` would build of
each registered profile for each width `--arch` names in each form `--form` names (both when
it names none): `cargo check` of each library of the form, in the build a package carries, with
the profile's features and environment, the library's profile and configuration, and every warning
of the library's own crates an error (`type_check_commands`). A width is checked where the
toolchain has its standard library (`rust-toolchain.toml` `targets`), so a Windows compile error
of a package is found on a Linux host before a Windows runner builds it. One verdict line each;
exit 1 when any failed.

`--type-check-release` is `--type-check` of every host profile (`RELEASE_PROFILES`)
in the package form, for x64 and x86 (`release_type_checks`): Layer C1pw runs it on a Linux host,
so a Windows compile error of a package is found on the change that makes it.

`--type-check-shipped PLATFORM` is the same check of the library a program is given on one platform
(`SHIPPED_PROFILE`, the multi-threaded one), named by its row of deploy/wz-config.toml: Windows or
Linux, of either width. Each is one unit of the forms compiled at the landing queue's tip and after a
landing (`leg_forms.SHIPPED`), so a layout only a 32-bit target lays out breaks no landing unseen.

`--dll-check-release` links, on a Linux host, the DLL of every host profile for x64 and
for x86 in the build a package carries, composed as `--build` composes the link (`dll_check_commands`),
and holds the DLL and its import library to what `--build` refuses a package's for
(`linked_findings`): an import of Visual Studio's C runtime, an import of an API set of the C runtime
by a name the set does not export, a DLL that does not take part in Control Flow Guard
(`guard_findings`), a mapped path of the build or an
internal name, a directory of the build in its symbols (`shipped_names.symbol_findings`), a name of
the core in its strings, and what tells how the release image is made
(`shipped_names.release_image_findings`), and the link's map to naming every function the
DLL exports (`map_findings`), since `--build` orders its second link by the map's names. With
`--plans DIR` it holds each host profile's link to the plan `DIR/<ID>.json` as well, as `--build`
holds it, and says what the plan places: how a plan is judged where no Windows host is. It holds the DLL's exports to what the
package's headers declare, as the package test does, the headers read by this host's C preprocessor
(`build_header_doors`), and does the same for each arm of a profile that has one zenoh-pico switch
at 0 and declares other doors for it (`switch_arm_symbols`), a build no host profile is. The
native libraries a Linux host cannot compile for Windows (`UNBUILT_LINKS`, Mbed TLS and its C side)
are stood in for by an object with no code (`pico_windows_c_names.stand_in`) that has the names the Rust
calls and asks for those the C calls, as a Windows host read them (`deploy/pico_windows_c_names.json`), so
a name nothing defines stops the link, and what is read is the DLL less their objects, which the Windows
package job reads. Layer C1pd runs it. One verdict line each; exit 1 when any failed.

`--dll-check-shipped x64|x86` is the same check of the profile that ships alone, for one width, with no
switch arm: what a landing that can break that link waits for (`land_compiles.py`, `WINDOWS_LINK`).

`--dll-repro ID [ID ...] [--arch x64|x86]` builds the link `--dll-check-release` makes of each
registered profile for each width `--arch` names (both when it names none) twice, each from
nothing in a target directory of its own (`dll_repro_places`), the two of other names and lengths,
and holds the DLL, its import library and its symbols of the second build to the first's byte for
byte (`dll_repro`). A difference is printed with the first offset the bytes differ at and the field it lies in: a PE
image's header field, data directory, section row, debug directory entry or CodeView record (the
symbols' GUID and age), a PDB's block. One verdict line a link; exit 1 when any differ.

`--compare-builds A B` holds two builds' outputs to each other byte for byte (`compare_builds`): two
files, or every file under two directories (two `--build` OUT directories), each by its path. A
file under one of them only is a finding; a file that differs is named with its first differing
offset and field as `--dll-repro` names it, and a zip's differing entries each with theirs. Exit 1
when any differ.

`--check` stages the texts a package carries that are its source's and no build's (zenoh-pico's
headers, wz's headers, the configuration documents and the examples, and with `--notes DIR` the
usage notes and the written part of the release notes DIR holds; `stage_source_texts`) as `--build`
stages them, in the default names
and a pinning repository's and for each threading arm, and holds them to what `--build` refuses a
package for in them: a name of the core, a directory of the source tree, wz's header by a name the
package does not carry it under (`source_text_findings`). It holds the ceiling table's rows of this
lane's cases to the CMake the lane builds with and to a stated commit of wz (`off_pin_findings`): a row
read otherwise is one no run of the lane can grade. It builds nothing and runs on any host, in
Layer C0. One line a finding; exit 1 when any.

`--build OUT --preset ORIGINAL` makes the same package of ORIGINAL's own default build in wz in the
place of a profile's: its defconfig alone (`configs/<ORIGINAL>_defconfig`, resolved by the same
interpreter with no preset), the build the host benches measure as arm W
(`wz_config.pico_bench_configuration`), for an original built through the pico ABI (`PRESETS`). It
is the library the performance matrix measures on Windows (docs/pico-perf-matrix.md section 6), in
the package form, and no package of a host profile carries it. Its name says `<ORIGINAL>-preset`
where a profile's package says the profile, and its manifest states `preset` where a profile's
states `profile` (the other key null), which `perf_matrix.py windows-plan` reads. Its regression
test (`--test`) holds it to its manifest, compiles the layout pins and reads each DLL's imports and
exports; the examples and the check program call wz's own doors, which the preset is built without,
so they are not run on it, and `--size-plan` and `--release` refuse it. `--with FEATURE` (preset only)
adds features of `wz-capi-pico` to that build and nothing else: its limits, policies and conformance
statement stay the preset's. The manifest states them (`with`, written only when there are any) and the
name says `<ORIGINAL>-preset-with-<FEATURE>`. The performance matrix measures arm W's udp cells on the
preset with `udp-listen` (`perf_matrix.py windows-plan` takes that package beside the preset's), because
the preset itself has no `udp/` listener, as zenoh-pico's peer has none.

`--build OUT --profile-file PATH` makes the package of a profile kept outside this tree
(`<ID>.conf`), read as a registered profile is and named by the file's stem. Which of wz's
extensions a packaged library turns on is the input of the repository that packages it, as the
library's name is (below), and `configs/profiles` holds only the combinations wz's own lanes
build. A stem that names a registered profile or is a preset's word is refused, so a package's
name says one build. Its manifest names the file and the digest of its bytes (`profile_file`). The
reading is `profile_input.py`'s, the one `wz_package.py`, `ship_image.py` and the bench's package arm
take it by, and its docstring says how a run on another machine is given the file. `--release` holds
a tag's packages to the profiles registered here (`RELEASE_PROFILES`), so it carries no package of a
profile file.

`--notes DIR` gives a package its usage notes and the written part of its release notes, which are
its maker's, as its manual is (owner, 2026-12-09), and wz carries none: DIR holds `README.md`, the
usage notes, of which a package keeps the passages of its own threading arm (`ARM_BLOCK_RE`) and
writes the marks of its licence, its DLL and its configuration documents as it gives them
(`LICENCE_MARKS`, `DLL_MARK`, `CONFIG_ROWS_MARK`), and `RELEASE-NOTES.md`, which marks once each
part the build writes (`BUILD_PARTS`). A DIR without either file is refused, naming it, and so is
the option given twice (`notes_selection`). A package made without it carries neither file, and
everything else as one made with it does.

`--library`, `--crate`, `--manifest-path` and `--ext-header` name the package (`Naming`): the
library, which is the cdylib target of `--crate` in the cargo workspace of `--manifest-path` (a
pinning repository's crate over `wz-capi-pico`, or wz's own), and the file name of wz's own header
in `include/`. Their defaults are wz's own library (`wz_capi_pico`, `wz-capi-pico-lib`,
`Cargo.toml`, `zext.h`). Everything a name reaches follows it: the DLL and its import library,
which record the target's name (a crate whose cdylib is not `NAME` is refused: a library is never
renamed after its link), the usage notes, the release notes and notices, the examples' and the check
program's `#include`, and the manifest (`libraries`, `headers`), from which `--test`, `--size-plan`
and `--size-judge` read them, and the package's own name, which begins with the library's
(`package_stem`: `wz-capi-pico` for wz's own), so its directory, its zip and its symbols' zip
follow it too. `--ext-library NAME` names the split form's additional library (`zext_pico` when
none is named): its build is told the core's name (`WZ_CAPI_PICO_CORE_NAME`), which its imports
name, and it is linked again under its own, as the one library is. A preset's package is wz's own.
The package is the product of the crate that builds it, so the version in its name and its
manifest's `version` are that crate's (`wz-capi-pico-lib`'s for wz's own). The manifest states
beside it the core it was built over (`core`: the ABI crate's revision, `WZ_CAPI_PICO_ABI_REVISION`,
and the commit of this checkout) and the crate that built it (`crate`: its name and the path of
its workspace's manifest from this checkout), whose graph `--test` reads the internal names no
packaged file may hold from, so a pinning repository's package is judged by its own graph.
`--product-version MAJOR.MINOR.PATCH` names the one library's DLL by the product's version
(`dll_file`): `<library>-<major>.dll` from 1.0 on, `<library>-0_<minor>.dll` before it, where the
default names it by the ABI major, `<library>-<abi major>.dll`. It is the building crate's version,
which the package's name and its tag carry, so another is refused, as is the split form.
The core's build is given it (`WZ_CAPI_PICO_PRODUCT_VERSION`), so the DLL's version resource
states it as its file and product version and the file name as its `OriginalFilename`, which the
package holds to the name it carries; the manifest states it as `product_version`, beside the ABI
major and revision of `core`, which `--release` holds a tag to.

The one library's code is laid out by a run (`run_text.py`, docs/design/rss-parity.md section 7.7):
the functions a traced run executed, together ahead of the rest, so a process holds the pages of the
code it runs and few others. What names them is given, and never taken from this tree, since a list
goes stale with the code without saying so:

* `--plan PLAN`, the plan of this build, which `--plan PLAN` as the first word makes on a Linux host
  with the tracer from the same options that name the build (`make_plan`): the same library is built
  for that host and wz's cells are run against it, a side that dials and puts (`pub`, `ping`) and a
  side that listens and receives (`sub`, `pong`), over TCP, UDP and multicast. No cell gets or
  answers a query, so those functions stay in the linker's order. The plan states the source and the
  build it is of, and one of another commit, features, limits or crate is refused;
* `--run-text LIST`, the list a repository made of its own programs' run (`run_text.py make`);
* `--first-link`, no layout, for a build nothing ships: its manifest says so and `--release` refuses it.

The library is linked twice in any event (`named_link`): the first link writes the map its names are
read from, the second is ordered by them. A plan or a list that names too few functions of the
library (`run_text.DLL_HELD_SHARE`) is refused. What it placed is in the manifest's `layout`: its
digest, its lines and how many name a function, and for a plan the functions the DLL has and the
traced library has not, Windows' own sockets and waits, which stay where the linker puts them. The
plan is kept beside the package's input record (`inputs/<name>.plan.json`): the DLL's bytes are those of
the commit and the plan. The split form's two DLLs keep the linker's order and take none of the three.

`--form` names the form of the library, both when it names none: `single`, the one DLL
`wz_capi_pico.dll` the default build makes, the core and the doors of the additional features in it;
or `split`, the same build as two DLLs, the core (the ABI crate compiled with
`--cfg wz_additional_apart`) and the additional library `zext_pico.dll` (`wz-capi-pico-ext`,
the doors' sources over the core's C ABI, importing from the core's DLL), each with its import
library and symbols, from the profile's one feature list (docs/capi-pico-additional-library.md). A
program links every library of its package; the split package's name says `split` and its manifest
`form` and `libraries`.

The C library has no `std` form (docs/size/win-budget/std-heap.md, S1): the DLL is the cooperative
engine over the system's own calls (`os-host`), built with the `capi-nostd` profile and
configuration, as the package carries it (owner, 2026-11-23: docs/c-abi-engine-and-memory.md, E7). A
package carries that build alone and no debug build (owner, 2026-12-08): the DLL links no C runtime
of Visual Studio's, so a program built in Visual Studio's Debug configuration links and runs it as
a Release one does (`PROGRAM_CONFIGURATIONS`, which `--test` compiles every program in), and a
debugger reads its symbols from the symbols kept apart. A profile that turns on the
library with `std` (`host-std`) is refused by name. Every package's name and its manifest's `stdlib` say `nostd`; a
manifest that states another is refused. The split form's additional library is built by the same
profile and configuration, without `std` as the core is, and the package build carries the one
library alone. Each DLL's sizes are printed as it is packaged.

`--measure` builds the size gate's client (`scripts/lib/capability_cost_gate.py`, case
`pico-client-coop-nostd`: the same features, profile and configuration) for each width `--arch`
names, both when it names none, and prints each DLL's sizes, read from its own section table as
`size` reads a library on Linux. That gate reads ELF libraries on Linux; a Windows DLL is measured only on Windows, so these
cases are printed here and gate nothing.

`--size-plan` and `--size-judge` hold the package DLL, of each of zenoh-pico's threading arms
(the one its package's build statement states) and each width, against zenoh-pico built as the same
build in that arm on Windows, by its row of `deploy/pico_host_ceiling.json` (`CEILING_CASES`,
docs/upstream-parity.md D9), the table and the rule of a row the Linux size gate holds its pico cases
by (`pico_host_ceiling.py`). The all-doors DLL has wz's own doors, which zenoh-pico has no switch
of, so it has no win target: its row is a ratchet that only refuses growth (`CASE_TARGETS`, D9 rule
10). The reading states the digest of what the package's build statement says the DLL compiles
(`wz_config.build_digest`) and the row the landing whose build it measures (`pico_host_ceiling.py`):
a DLL of another build, a profile that turns a door on among them, is another product, and its row
is locked again from it, naming that landing, in place of a size verdict; an entry the catalogue
gains off is no other build. Three steps, so that a host with no Python can build the reference:
`--size-plan` derives, from a package zip, zenoh-pico's switches for the package's features (the
derivation the size gate and the host performance matrix use) and the rest of the same build
(`REFERENCE_CMAKE`, the width's CMake platform), and refuses a package of another form than the
package form or one built from a commit whose derivation inputs differ from this tree;
`scripts/host-bench/windows/size_ceiling.ps1` builds zenoh-pico as the plan says with MSVC's compiler,
linked by the Rust toolchain's `lld-link` the package DLL is linked with (`READING_LINKER`), and leaves
its DLL, its config.h, its CMake cache entries, the linker and the toolchain in a reading directory; and
`--size-judge` reads the package's DLL and the reference's, each from its own headers and
section table, and grades the ratio of their texts. The text is `pe_sizes`' (the sections loaded
read-only, the unwind data, import, export and debug directories among them; not the relocations,
which a loaded image drops), as `size` reads a library on Linux. The two DLLs are compared only when
the C of both was compiled by one build of cl (`one_compiler`: the reading states the reference's, and the
record of the package's build, kept beside the zip, the package's), they are of the width's machine, were written by one linker of one version, both hold unwind data or
neither does, and the reference's CMake cache holds every argument the plan asked; any other reading
is a finding and no figure. A switch zenoh-pico built otherwise than asked is printed, as on Linux.
The Platform workflow's package job runs the three steps for each width on the package it built;
the header of the PowerShell script gives the same run on a Windows host by hand.

`--size-features` is the like-for-like verdict of the same reading. The all-doors DLL carries wz's
own doors (`RELEASE_DOORS`) and wz's own behaviours of every session (`RELEASE_BEHAVIOURS`)
beside the zenoh-pico features its reference is built with, and none of them has a switch of
zenoh-pico's, so the all-doors row counts their bytes on wz's side alone. On the Windows host that
made the reading in `READING-DIR`, it builds, as the all-doors DLL is built (without `std`, the
`capi-nostd` profile and configuration, the same link), the all-doors DLL's like-for-like twin
(`LIKE_PROFILE`: the zenoh-pico preset with the switches of zenoh-pico's the package turns on) and
each door and each behaviour over that library with what it brings (`case_bases`: the features
held apart it implies, and each host of one that rides on others), and grades each against the
reading's zenoh-pico by its row (`FEATURE_CASES`), printing each feature's bytes over each base:
the twin is held to WIN, each door to a size budget of its own the owner approves, the most it
adds over a base, so a row counts its own door's bytes and none of a door it brings, by a ratchet
at its reading until it is within the budget and then by a lock at it, and each behaviour to a
ratchet that only refuses growth (`CASE_TARGETS`). It refuses
a reading whose zenoh-pico is not the same build of a library it builds (a feature that turns a
switch of zenoh-pico's on), a reading of the single-threaded library, whose twin is not built here
(`features_arm_refusal`), and the package's features that are not `LIKE_PROFILE`'s and exactly
`HELD_APART` are a finding. The DLL and the PDB of each library a failed row reads are kept in
`READING-DIR/libraries` (`SIZE_LIBRARIES`), which the job uploads, and so are the twin's on every
run (`kept_after`), which the job uploads apart, so the twin is read by area against its Linux twin
from the run that built it; each failed row of a feature
prints the two `size_ledger_gate.py --explain --dll` runs that read, from those files, where the bytes
it adds are (`explain_lines`): a red row is read function by function from the run that found it, as
the all-doors DLL's is from its symbols, and no build is made again to find its bytes.
The libraries are built side by side, as many at once as the run's cores and memory hold
(`build_width`), each in a target directory no other build is in (`build_places`), and their lines
are printed in one order whatever order they end in. The most memory a build held is printed as it
ends, so a run ended at its reservation says what the builds before it took. Each library built is
kept in the user cache by what it was built from (`library_key`), so a run of the same sources takes
it from there and builds the ones it lacks.

The same verdict in parts, for a host that gives a job less time than the libraries take: `--size-libraries`
builds part I of N of them on a Windows host, with zenoh-pico beside them, and leaves their texts in
`OUT/texts.json` (`TEXTS_FILE`); `--size-wanted` joins the parts, on any host with git, and lists the
libraries of earlier commits their rows are to be read beside, or writes none where they ask for none;
`--size-recorded` builds part I of N of those on a Windows host of the same compiler; and
`--size-join` grades the rows from the texts alone. A library is in one part, and the parts are refused
unless they are the whole.

`--pinned-toolchain` holds a Windows host to the MSVC toolset and the CMake every build this lane
grades is made with (`MSVC_TOOLSET`, `CMAKE_VERSION`): a Visual Studio installation whose default
toolset is the pin, of the newest major version installed, beside whatever other installations the
host keeps at their own defaults (`pinned_instance`), and the cmake a crate's build script runs, each
a finding when it is missing or another (`toolchain_findings`); exit 1 on a finding. The builds of
`--build` and `--size-features` hold cc to that installation (`toolset_env`). The package action runs it before it builds, `--size-features` refuses a host it
finds, and the plan states both, which `size_ceiling.ps1` holds its reference build to.

`--source` prints what this tree is, the one word a package, its plan and its reading are made from
(`Source`): its commit, whether anything is changed over it, the commit's date and the zenoh-pico, the Mbed
TLS and the TF-PSA-Crypto it pins. A tree with a git is asked; one with none (a build machine is sent the files and no `.git`) is told
by `WZ_BUILD_SOURCE`, the word the checkout it was sent from prints, and a tree with neither is refused,
as is a word that names another commit than the git beside it. `--clean` also refuses a tree with a
change: a size is read of a commit.

`--verify` re-hashes a package (a directory, or a zip it extracts first) against its manifest: a
file that differs, one the manifest names that is missing, and one it does not name are each a
finding, and so is a package whose manifest's name, directory or zip is not the name the manifest
makes it (`name_findings`), and one whose files do not say one threading arm of zenoh-pico's: its
build statement's `multi-thread` capability, its config.h's `Z_FEATURE_MULTI_THREAD` and the door of
that arm each build's library exports (`package_findings`), since the libraries of the two arms have
one file name and a DLL carries no ABI stamp, one whose manifest states no `input_digest`, and one whose
licence grants are not as its build judged them (`grant_findings`), against the file `--license-grants` names when it is given. `--test` is the regression test of a zip on a Windows host: it
extracts and verifies it (both checks), then compiles `crates/wz-capi-pico/csrc/pico_layout_pins.c` (whose static assertions hold the words
the library writes into each type a program allocates to what the package's headers give it), every
example and `crates/wz-capi-pico/tests/c/package_check.c` against the package's own `include/` and
import library with MSVC's `cl` of the package's width (its manifest's `target`), in each
configuration of Visual Studio a program is built in (`PROGRAM_CONFIGURATIONS`: Release and Debug),
and runs each with the package's `bin/` on the path; a run passes when it exits 0
and prints every line its source states it prints (`expect-line:`, `expected_lines`, as
`scripts/pico-c-program.sh` reads them). A package of the single-threaded arm carries the examples of
that arm (`package_examples`): a program of one session per process, which it runs as two processes
on one port (`PAIRED_EXAMPLES`), and the examples that step their sessions themselves in either arm
(`BOTH_ARMS_EXAMPLES`); the others pair two sessions in one
process, which a session of one thread that dials cannot answer. It holds every DLL of the package
to the imports and exports `--build` holds it to (`library_findings`) and to Control Flow Guard
(`guard_findings`), and the DLLs of each build to
the package's headers as MSVC's preprocessor reads them for a program (`header_probe`, its own headers
at the top of `include/` with zenoh-pico's and wz's: `package_own_headers`): every
function of the package's own API they declare is exported by one of them, and every name one exports
is declared there (`header_export_findings`). The check program holds the
DLL to the conformance digest of the package's `build-statement.json` and reads the configuration
sample through it. Last, the no-heap reading of the release build (`no_heap_reading`): the DLL held
to the imports a count can stand in front of (`allocator_import_findings`), then
`crates/wz-capi-pico/tests/c/pico_no_heap_after_open.c`, which counts every allocation a DLL of the
package asks of the system after a session opens through the slots of that DLL's import address
table, held to import from every DLL of the package (`unnamed_libraries`), run in its two roles, and
its families of the package's threading arm judged against their rows of
`deploy/no_heap_ratchet.json` as Layer C1nh judges the Linux reading: the split form against the
rows of the one library, its two DLLs in one count. A family of a capability the package's build
statement states off is no path of that package and is not asked (`families_the_build_lacks`).

`--test ZIP --sanitizer address` runs the same programs compiled with MSVC's AddressSanitizer
(`/fsanitize=address`, `program_args`), in each configuration, against the DLL as packaged, which
is not instrumented: what it reads is the programs' own code, their accesses to their own memory, to what
they lend the library and to what the library hands them. Each run finds the sanitizer's runtime
DLL of the toolset on its path (`sanitizer_runtime`); a report ends the program with a non-zero
exit, so a run passes as a run of `--test` does. It holds nothing else of the package, which is
`--test`'s to hold, and refuses a preset's package, whose programs are not run.

`--release` holds the packages `release.yml` is about to attach (the zips and their
`.zip.sha256` files in `DIR`) to the tag `TAG` cut from the checkout's `HEAD`, on any host:
exactly one package of every host profile (`RELEASE_PROFILES`: the all-doors library of each
of zenoh-pico's two threading arms), every width and every form of the package (`RELEASE_FORMS`),
and none of another, each zip matching its `.zip.sha256` and its manifest, each of an ABI major the
commit records (`released_majors`), each package of the arm its profile is, each built
from `HEAD` with no change uncommitted and named as `--build` names it, all of one version, and `TAG` naming that version (`v<version>` or `v<version>-<suffix>`),
and each passing every judgement of `RELEASE_JUDGEMENTS`, which a criterion of the pico Windows
proof cites by its name. Then
it writes `DIR/SHA256SUMS`, the `.zip.sha256` lines of every zip in name order; nothing is written
on a finding.

## Why each piece is what it is

* The headers are zenoh-pico's own, as its CMake install lays them out, made from the vendored
  source (`stage_pico_headers`) and not by building it, with
  `zenoh-pico/config.h` replaced by the one of THIS library's arm, rendered from the build's own
  feature list and limits (the rendering `wz_config.py --pico-config-h` does, called here on the
  exact list the DLL is built with, so no default feature can be assumed on top of it). A program
  compiled against the vendored default `config.h` would allocate the structs of another arm. The
  calls and the types zenoh-pico declares for the other threading arm alone are left out
  (`one_arm_groups`): no program of the package compiles them.
  `zext.h` and the `zext/` headers it includes are beside them: the doors that are wz's own.
* The build environment is the profile's alone. A `WZ_LIMIT_*` or `WZ_POLICY_*` the caller's
  environment states would change the library and not the statement the package carries, so it is
  refused, by name, before anything is built.
* The C library's DLL is linked by the toolchain's own linker (`rust-lld`, `crates/.cargo/capi-nostd.toml`)
  with no library of Visual Studio or the Windows SDK, so it builds where Visual Studio is not
  installed and imports no C runtime DLL of Visual Studio's. Every DLL of each build is read back:
  a DLL it imports that is not the system's own (`SYSTEM_IMPORTS`; `VCRUNTIME140.dll` above all,
  which a machine has only with Visual Studio's redistributable), and a name of the C runtime it
  exports (`RUNTIME_SYMBOLS`), refuse the package. The split form's additional library is linked
  and read back as the core is, and imports the core of its own package beside the system
  (`package_imports`): a library that linked `std` would import the C runtime and a way to find a
  function by name, which the no-heap reading cannot stand in front of. The headers' build and
  `--test` still compile C with MSVC's `cl`.
* What the compiler's own code asks of the C runtime is that runtime's (`wz-msvc-runtime`), so a
  call of a function it has no label of fails the DLL's link, and only on a Windows host.
  `--runtime-needs ARCHIVE` asks it on Linux of the static library of the build a package carries,
  whose Rust code the profile's fat LTO makes one object, the code the DLL's link reads, beside the
  objects of the C it links: each function of the C math library its objects
  call (`archive_needs`, `math_library_names`; the compiler calls `fmod` for a float's `%`) must
  have a label in `MSVC_RUNTIME_LABELS` for each width, by the name that width's compiler calls
  (`runtime_findings`), or it fails, naming the object. A Linux link resolves such a call from
  `libm` without a word, and its `--gc-sections` drops a reference whose code no export reaches,
  so neither the Linux library nor its symbol table shows it; the Windows link refuses every
  name its loaded objects leave unresolved, kept or not. Layer C1st runs it on the build of the
  package's profile and configuration it makes for the host.
* The DLL takes part in Control Flow Guard as a DLL Visual Studio links with `/guard:cf` does: every
  crate of it is compiled with the guard's checks (`-C control-flow-guard`, `crates/.cargo/capi-nostd.toml`),
  which has the compiler hand the linker `/guard:cf` and the linker write the table of the functions
  a call through a pointer may reach, and the C it links follows that flag
  (`wz_cdylib_build::target_c_control_flow_guard`). The load configuration directory Visual Studio's
  C runtime would define, which points the loader at that table, the guard's check and dispatch
  pointers and the security cookie, is `wz-msvc-runtime`'s (`_load_config_used`). Every DLL of each
  build, and every DLL `--dll-check-release` links, is read back (`guard_findings`): one without
  GUARD_CF, without that directory or without the table refuses the package.
* The DLL is linked with `/Brepro` (no clock reading in the image: its time stamp is a digest of its
  bytes) and `/PDBALTPATH:%_PDB%` (the symbols are named by file name, not by the build machine's
  path), through `wz-stable-link` (`StableLink`, `wz_cdylib_build::stable_link`), which runs the
  toolchain's `rust-lld` where every directory the link reads (each of the packaging rule's, and the
  one rustc makes for each link under a name drawn at random) stands under a token, with the
  environment's linker variables ignored: the symbols record no path of the build, so their GUID,
  which is a digest of them, and the time stamps that follow it are the same for two builds of one
  commit, wherever each was made. `cl` compiles Mbed TLS and its C side with the packaging rule's
  directories mapped to the same tokens (`wz_cdylib_build::target_c_path_map_flags`), and a build
  whose C names one still, as that of a `cl` that takes no such option does, is refused
  (`wz_cdylib_build::target_c_names_by_token`), and every crate of it is
  compiled with the packaging rule of `build_normalization.py`: each source file of the library's
  graph maps to one neutral name, so no path of the build host, no crate and no file name is in a
  packaged file. Each packaged file (every DLL and import library, the headers and the
  configuration documents) is held to `shipped_names.py`, and one that holds a path of the build
  or an internal name refuses the package. The headers and the configuration documents are read as
  text too (`shipped_text_findings`): a directory of the source tree, and wz's header by its
  default name in a package that carries it under another, refuse it. And no file of a package holds
  a name of the core (`package_core_name_findings`, by the rules
  `shipped_names.CORE_NAME_RULES`): its name, a text's lines, a library's exports, imports and
  strings, the package's own name, every one, the package's own words alone apart (its libraries,
  its header, its crate and the licence it carries). `--build` refuses such a package and `--test`,
  `--verify` and `--release` find it.
  wz's headers and the examples are written in wz's default names and packaged in the package's
  (`copy_text_named`), so each names wz's header by the name the package gives it. A header, an example and a
  configuration document each hold the text of the package's threading arm alone (`copy_packaged`,
  `capi_headers.arm_text`), and `--check` refuses one that names an arm, apart from a text that arm's
  packages alone carry (`carried_texts`, `capi_headers.arm_findings`). `--dll-repro` builds the DLL twice
  and holds the two to the same bytes, and `--compare-builds` holds two `--build` outputs to each
  other.
* The package DLL tells a reader nothing of how it is made (owner, 2026-12-15): it holds no
  virtual root of the toolchain, no source path of the toolchain's library under any root and no
  panic's report (`shipped_names.release_image_findings`, `release_image_refusal`), since the
  library's panic handler reads nothing of a panic in a release build and so none of the places a
  panic would be handed is linked. `--build` refuses such a DLL, and `--dll-check-release` finds
  it. A build that asks for the panic's report formatted (`PANIC_REPORT_FEATURE`) keeps the places
  of its panics by design, and its package is not held to this.
* The notices are derived, never listed: the packages are the normal-dependency graph of the build
  (`cargo tree` with the profile's features for the target, procedural macros apart), each joined
  with its manifest (`cargo metadata`) for its licence expression, source, and the licence, copyright
  and notice files it ships, which are copied. A package that names no licence at all is refused.
  One whose manifest takes its licence from its workspace (`license.workspace = true`) ships the
  texts at the root of that workspace its expression names, and is refused when a licence or
  exception the expression names has no text there (`package_texts`).
  The Rust standard library, which the compiler links, is noticed from the toolchain's own
  `COPYRIGHT-library.html`; the zenoh-pico headers from the vendored tree's `LICENSE` and notice.
  The crates of the core's own workspace are the library itself and have no row.
  A package its maker is licensed under an agreement of its own is named in a file of grants
  (`--license-grants`, `read_grants`): each grant a package, the versions it covers and the
  agreement's identifier. A package a grant covers has no text under `licenses/` and keeps its
  row, which names the agreement, so the list stays the whole graph; a grant whose package the
  graph lacks, or whose versions hold none the graph has, refuses the package by name. The manifest
  records the file's hash, its grants and what they cover, and `--verify` judges them again
  (`grant_findings`), against the file when it is given. With no file every package has its texts.
* The licence of the library is its maker's, given to `--build` (`Licensing`): the files
  `--license-file` names, placed at the package's root, the name the notices give the library
  (`--notice-name`), and the SPDX expression and copyright line (`--spdx-id`, `--copyright`)
  written into the licence tags of every text of the core the package carries. The packager adds
  no licence of its own and makes no package without them; the core's own lanes name the core's.
* The zip is deterministic for one staged tree: entries in path order, every timestamp the
  commit's (`SOURCE_DATE_EPOCH` when set), one file mode, no directory entries.

Exit 0 on success, 1 on a failed verify, test or runtime check, 2 on a refusal.
"""

from __future__ import annotations

import ast
import concurrent.futures
import contextlib
import ctypes
import dataclasses
import functools
import gc
import hashlib
import io
import itertools
import json
import mmap
import os
import pathlib
import posixpath
import queue
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import tracemalloc
import zipfile
import zlib
from collections.abc import Callable, Iterator, Mapping
from dataclasses import dataclass
from typing import TypeVar

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import decl_toml  # noqa: E402  (a read of part of a file)
import wz_config  # noqa: E402
import profile_input  # noqa: E402  (the one reading of a profile, registered or kept outside this tree)
from profile_input import PRESETS, PROFILE_ID_RE, preset_word  # noqa: E402
import pico_host_ceiling as ceiling  # noqa: E402  (the rule of a row of the ceiling table)
import build_normalization  # noqa: E402  (the packaging rule: no build path in a packaged file)
import shipped_names  # noqa: E402  (the check of a packaged file's paths and names)
import instrumentation  # noqa: E402  (what an image shows of a build that is no product)
import pe_facts  # noqa: E402  (the one reader of a PE image's section table)
import capi_library_build  # noqa: E402  (the library's crate and its build command, shared with a pinning repository)
import run_text  # noqa: E402  (the list a library's code is laid out by)
import pico_windows_c_names  # noqa: E402  (what stands in the DLL's link for the C no Linux host compiles)
from pico_windows_c_names import RUNTIME_LABELS as MSVC_RUNTIME_LABELS, runtime_labels  # noqa: E402
import no_heap_ratchet_gate  # noqa: E402  (the rows the no-heap reading of a package is judged against)
import abi_register  # noqa: E402  (what each ABI revision says, which no packaged text holds)
import capi_headers  # noqa: E402  (a header as packaged: its notes' revisions, its arm's text)
import git_tree  # noqa: E402  (the one reading of a declared path's glob)
import build_inputs  # noqa: E402  (what a build reads, and the digest a package is keyed by)
import pdb_facts  # noqa: E402  (the one reader of a PDB's streams)
import jobs as wz_jobs  # noqa: E402  (the count every pool of the tools takes, from what a run was given)

ROOT = pathlib.Path(__file__).resolve().parents[2]
CRATES = ROOT / "crates"
# What `--selftest` reads of the tree beside the modules it imports (scripts/lib/
# changed_gate_selftests.py, whose `--check` measures it): the declaration, its Kconfig sources and
# the profiles a build is resolved from, the manifests, and the files of a package's library
# that the checks of a package read. A change to one of them runs the selftest before it lands.
ARM_READS = {
    "--selftest": (
        "deploy/wz-config.toml",
        "deploy/Kconfig",
        "deploy/Kconfig.*",
        "configs/**",
        # Of a file many changes touch, the text the selftest reads and no more (`READ_PARTS`): where bx keeps
        # the Kconfig interpreter, the parts the lane of the sizes is cut in, the door of each threading arm.
        ("bx.toml", r"^\[(?:platform\.linux\.)?tools\.kconfiglib\](?:\n(?!\[).*)*"),
        ("bx.toml", r"^\[(?:platform\.linux\.)?tools\.kconfiglib\-hooks\](?:\n(?!\[).*)*"),
        (".github/workflows/platform.yml", r"^  pico-size-libraries:\n(?:.*\n)*?        part: \[[\d, ]+\]$"),
        ("crates/wz-capi-pico/src/session.rs",
         r"^#\[cfg\((?:not\()?feature = \"multi-thread\"\)?\)\]\n#\[no_mangle\]\n"
         r"pub unsafe extern \"C\" fn (?:zp_start_read_task|zp_spin_once)\("),
        "scripts/requirements-*.txt",
        "Cargo.toml",
        "crates/**/Cargo.toml",
        "crates/.cargo/*.toml",
        ".github/actions/pico-windows-package/action.yml",
        ".github/actions/pico-windows-toolchain/action.yml",
        "crates/wz-app-frame/catalog/synthetic.json5",
        "crates/wz-capi-c/include/wz_capi_c.h",
        "crates/wz-capi-c/include/wz_capi_c_revision.h",
        "crates/wz-capi-c/src/lib.rs",
        "crates/wz-capi-c/src/revision_generated.rs",
        "crates/wz-capi-pico/examples/c/*",
        "crates/wz-capi-pico/link/*",
        "crates/wz-capi-pico/src/lib.rs",
        "crates/wz-capi-port/include/**",
        "crates/wz-capi-pico/src/capabilities_generated.rs",
        "crates/wz-capi-pico/src/revision_generated.rs",
        "crates/wz-capi-pico/tests/c/*.c",
        "crates/wz-cdylib-build/no-unwind.cflags",
        "crates/wz-cdylib-build/src/*.rs",
        "crates/wz-msvc-runtime/src/symbols.rs",
        "crates/wz-tls-mbedtls/build.rs",
        "crates/wz-tls-mbedtls/src/**",
        "crates/wz-zenoh/DEFAULT_CONFIG.json5",
        "deploy/message-catalog.schema.json",
        "deploy/no_heap_ratchet.json",
        "deploy/pico_host_ceiling.json",
        "deploy/pico_windows_c_names.json",
        "deploy/wz-config.schema.json",
        # The registers and the pending records of a lane: `*` over the folders, since a tree that
        # declares no change has no pending folder, and a glob of it alone would name no path.
        "docs/abi/*/*.toml",
        "scripts/host-bench/windows/size_ceiling.ps1",
        "scripts/lib/ucrt_apiset_exports.json",
        "vendor/zenoh-pico",
    ),
}
# The part the selftest reads of each file it reads by its part alone, beside bx.toml's, which wz_config reads.
READ_PARTS = {read[0]: read[1] for read in ARM_READS["--selftest"] if isinstance(read, tuple) and read[0] != "bx.toml"}


def declared_part(rel: str) -> str:
    """The part `ARM_READS` declares of the file `rel` of this tree."""
    return decl_toml.read_part(ROOT / rel, READ_PARTS[rel])


# The options that say how the one library's code is laid out (`Layout`), of which a build of it names one.
PLAN_OPTION = "--plan"
RUN_TEXT_OPTION = "--run-text"
FIRST_LINK_OPTION = "--first-link"
# The option of `--dll-check-release` that names the directory of the host profiles' plans.
PLANS_OPTION = "--plans"
# The widths a package is made for: the name the package and `--arch` give it -> (the Rust target
# its DLL is built for, the argument of `vcvarsall.bat` that sets up MSVC's compiler of the same
# width). A program of one width links the package of that width only.
ARCHES = {
    "x64": ("x86_64-pc-windows-msvc", "x64"),
    "x86": ("i686-pc-windows-msvc", "x86"),
}
# The ABI crate, whose features a profile names and whose revision a package's manifest states, and
# the C library's crate, whose DLL cargo builds and whose version a package of wz's own carries,
# naming those features through its dependency on the ABI crate (`abi/<feature>`).
CRATE = "wz-capi-pico"
LIB_CRATE = "wz-capi-pico-lib"
# Where the ABI crate states its revision (`WZ_CAPI_PICO_ABI_REVISION`), read by `abi_revision`: the
# file `abi_register.py` generates from the register of the ABI (docs/abi/capi-pico/register.toml),
# which the crate's `revision.rs` includes.
REVISION_RS = CRATES / "wz-capi-pico" / "src" / "revision_generated.rs"
REVISION_RE = re.compile(r"^pub const WZ_CAPI_PICO_ABI_REVISION: u32 = ([0-9]+);$", re.MULTILINE)
# Where the ABI crate states its ABI major (`WZ_CAPI_PICO_ABI_MAJOR`), read by `abi_major`: the
# one library's DLL is named with it when its package gives no product version (`abi_named`).
MAJOR_RE = re.compile(r"^pub const WZ_CAPI_PICO_ABI_MAJOR: u32 = ([0-9]+);$", re.MULTILINE)
# Where the ABI crate records the ABI majors it records (`WZ_CAPI_PICO_RELEASED_MAJORS`),
# read by `released_majors`: `--release` refuses a package of a major it does not record, and the
# ABI baseline gate asks a break to move the major only within a major it records.
RELEASED_RE = re.compile(r"^pub const WZ_CAPI_PICO_RELEASED_MAJORS: &\[u32\] = &\[([0-9, ]*)\];$", re.MULTILINE)
LIB_DEPENDENCY = "abi"
LIBRARY = "wz_capi_pico"
# The second form of the library: the core alone (`LIB_CRATE` with `APART_CFG` given to the ABI
# crate) and the doors of the additional features as a library of their own (`EXT_CRATE`), which
# imports the core's DLL through C (docs/capi-pico-additional-library.md).
EXT_CRATE = "wz-capi-pico-ext"
# The additional library's cdylib target, the name it is packaged under when the package names none
# (`Naming.ext_library`): a neutral word, so a package that names nothing still carries no
# name of the core.
EXT_LIBRARY = "zext_pico"
# The build input that names the core library the additional library imports from (its build
# script's, `wz_cdylib_build::PICO_CORE_NAME_ENV`): the package's core library.
CORE_NAME_ENV = "WZ_CAPI_PICO_CORE_NAME"
# The build input that gives the core library's copyright line, which its DLL's version resource
# states as its `LegalCopyright` (its build script's, `wz_cdylib_build::PICO_COPYRIGHT_ENV`): the
# package's maker's (`Licensing.copyright`). The core names no holder of its own.
COPYRIGHT_ENV = "WZ_CAPI_PICO_COPYRIGHT"
# The build input that gives the product version the core library's DLL is named and versioned by
# (its build script's, `wz_cdylib_build::PICO_PRODUCT_VERSION_ENV`): a package of the one library
# gives it when its maker gives one (`--product-version`), and takes it out of the build's
# environment otherwise, so the DLL states the name the package carries it under (`product_env`).
PRODUCT_VERSION_ENV = "WZ_CAPI_PICO_PRODUCT_VERSION"
APART_CFG = "wz_additional_apart"
# `cargo rustc` gives the arguments after `--` to the library's own crate alone, so the cfg reaches
# the ABI crate through the target's flags; with `--target` they are not given to build scripts.
APART_CONFIG = f"target.'cfg(windows)'.rustflags = ['--cfg', '{APART_CFG}']"
# The forms of a package: its name for `--form` -> the libraries it carries, in the order a program
# links them. A program is written the same for both and links every library of its package.
FORMS = {
    "single": (LIBRARY,),
    "split": (LIBRARY, EXT_LIBRARY),
}
# The standard library a package's DLL is built with: none (docs/size/win-budget/std-heap.md, S1: a C
# library has no `std` form), the cooperative engine over the system's own calls in its place
# (`ENGINE_FEATURE`). The manifest states it, so a package of a tree that built the library with
# `std` is told apart and refused.
STDLIBS = ("nostd",)
RELEASE_STDLIBS = STDLIBS
# The forms the package carries: the one library (owner, 2026-11-23).
RELEASE_FORMS = ("single",)
ENGINE_FEATURE = wz_config.BASE_ENGINE_FEATURE
# The feature of the host's library with `std` (`host-std`), which links `std` and so builds no
# library of a package.
STD_FEATURE = "host-std"
# The feature that has a panic of the library write its report with its place and its message
# (`wz-cdylib-runtime`'s feature of this name): a build that names it keeps the places of its
# panics, the toolchain's source paths among them, so its DLL is not held to
# `release_image_refusal`.
PANIC_REPORT_FEATURE = "panic-report-formatted"
# How a library without `std` is built (Cargo.toml, crates/.cargo/capi-nostd.toml), each build a
# package carries by the directory it lies in: the `release` build alone, with the profile of the
# Windows image's level (`capi_library_build.IMAGES`; abort, since nothing without `std` unwinds,
# and fat LTO) and its configuration. No debug build is packaged (owner, 2026-12-08): the DLL links
# no C runtime of Visual Studio's, so a program of either configuration links the `release` one
# (`PROGRAM_CONFIGURATIONS`), and a debugger reads its symbols.
NOSTD_PROFILE = capi_library_build.profile_of(capi_library_build.WINDOWS_IMAGE)
NOSTD_CONFIG = ".cargo/capi-nostd.toml"
NOSTD_BUILDS = (("release", ["--profile", NOSTD_PROFILE, "--config", NOSTD_CONFIG]),)
# Windows' limit on a path, MAX_PATH less its terminating NUL: MSBuild's FileTracker cannot create
# a log past it (FTK1011), and a CMake build under the Visual Studio generator tracks every compile
# and link of its checks with such logs. Paths are counted in characters, as Windows counts them.
PATH_LIMIT = 259
# What the target directory of a hosted job keeps unused below the limit (`selftest`): room for a
# CMake or MSBuild release that nests its checks one directory deeper or names a longer log.
PATH_MARGIN = 32
# The deepest file a crate whose build script drives CMake writes under its OUT_DIR: the cmake
# crate's build tree (`out\build`), the scratch project of a compiler check CMake makes at its
# configure step, and that project's MSBuild state beside the FileTracker logs. The random parts
# are the lengths CMake gives them (`TryCompile-` and six characters, `cmTC_` and five).
CMAKE_DEEPEST = ("build", "CMakeFiles", "CMakeScratch", "TryCompile-xxxxxx", "cmTC_xxxxx.dir", "Debug",
                 "cmTC_xxxxx.tlog", "cmTC_xxxxx.lastbuildstate")
# The metadata hash cargo appends to a build script's directory (`build\<package>-<hash>`).
BUILD_SCRIPT_HASH = "0" * 16
# Where a hosted Windows runner keeps a job's temporary files (`RUNNER_TEMP`), and its checkout of
# this repository: the two roots the selftest holds the package action's target directory against.
HOSTED_RUNNER_TEMP = r"D:\a\_temp"
HOSTED_CHECKOUT = r"D:\a\watching-zenoh\watching-zenoh"
# The target directories of the package's builds under cargo's: the one library's, built with
# other profiles than the workspace's own builds, and the split form's, whose core is the same crate
# built with another cfg.
NOSTD_DIR = "pico-nostd"
SPLIT_DIR = "pico-split"
PACKAGE_ACTION = ROOT / ".github" / "actions" / "pico-windows-package" / "action.yml"
TOOLCHAIN_ACTION = ROOT / ".github" / "actions" / "pico-windows-toolchain" / "action.yml"
# The size gate's client on Windows (`--measure`): (case, the ABI crate's features, cargo's profile
# arguments), the features and profile of `capability_cost_gate.py`'s `pico-client-coop-nostd`.
SIZE_CASES = (
    ("pico-client-coop-nostd-windows", f"{ENGINE_FEATURE},link-udp,link-tcp",
     ["--profile", NOSTD_PROFILE, "--config", NOSTD_CONFIG]),
)
# The package DLL, of each of zenoh-pico's threading arms and each width, held against
# zenoh-pico built as the same build, in the same arm, by its row of `deploy/pico_host_ceiling.json`:
# the case -> its width. The stem names the arm (true for the multi-threaded one), which a package's
# build statement states (`statement_multi_threaded`), so the case is read from the package and not
# from its name (`ceiling_case`).
CEILING_STEMS = {True: "pico-release-windows", False: "pico-release-st-windows"}
CEILING_CASES = {f"{CEILING_STEMS[multi]}-{arch}": arch for multi in (True, False) for arch in ARCHES}
# The all-doors DLL's like-for-like twin: zenoh-pico's preset with every switch of zenoh-pico's the
# package turns on (the peer role, the advanced plane, the unstable API, connectivity and the admin
# space), and nothing zenoh-pico has no switch of, so the reference derived from its features is the
# all-doors DLL's and the two texts carry the same work. One reference serves every row because a
# feature that turns a switch of zenoh-pico's on is on in the twin and never held apart: the twin
# and each row over it then ask zenoh-pico for one set of switches. The twin's row is the
# like-for-like verdict (docs/upstream-parity.md D9; the owner's delegated ruling of 2026-11-28,
# form (a), docs/c-abi-migration/api-size.md section 4.1). A switch zenoh-pico's Windows port has
# not (`upstream_absent_on` of its row in `deploy/wz-config.toml`) is off in every reference built
# for Windows, so a feature that turns only such a switch on (`tls-mbedtls`, through `link-tls`)
# asks nothing of zenoh-pico there and is held apart as a plane of wz's own, its row the bytes it
# and what it links statically add over the twin, against zenoh-pico's DLL without it.
LIKE_PROFILE = "host-peer-admin"
# The profiles that are another arm of the header than a base profile: each is the base profile it
# names with one layout switch more (a capability that changes the size of a struct a program
# allocates, `crates/wz-capi-pico/src/revision.rs`) and, at most, other numbers of zenoh-pico's
# value switches (the limits `wz_config.limit_rows` anchors them to). A combination of layout
# switches an arm has not is another arm, never a change of that one (owner's delegated ruling,
# 2026-12-03), since within one ABI major an arm's layout only grows (rule R0 of
# docs/design/zext-conventions.md): the baselines have held `host-peer` and `host-peer-ext` since
# 2026-12-02 without the admin space, whose `auto_start_admin_space` grows the open options, so
# the package and its twin are those two and the admin space, the package at the numbers zenoh-pico's
# build for a host states (owner's delegated ruling, 2026-12-03; configs/profiles/host-peer-ext-admin.conf)
# and the twin at the numbers the zenoh-pico it is compared with is built at, which are the package's
# but for the batches, a session's terms that open at zenoh-pico's CMake defaults whatever bound a
# build holds (docs/design/limit-layers.md), where the base two keep zenoh-pico's CMake defaults. The
# selftest holds each pair to those differences.
LAYOUT_ARMS = {
    "host-peer-admin": ("host-peer", "admin-space"),
    "host-peer-ext-admin": ("host-peer-ext", "admin-space"),
}
# The host profiles' libraries, each width in a package of its own: the all-doors library of
# each of zenoh-pico's two threading arms (owner's delegated ruling, 2026-12-03: a drop-in gives what
# zenoh-pico gives a program on the same host, whose single-threaded build is a library of its own).
# The two arms give the types a program allocates other sizes, so a package of one arm cannot carry
# the other's headers: each package is one build, its name says its profile, and its library is the
# one arm its build statement states (`thread_arm_findings`).
RELEASE_PROFILES = (wz_config.PACKAGE_PICO_PROFILE.stem, "host-peer-ext-admin-st")
# The single-threaded arm of a host profile: the multi-threaded profile it is, with
# `THREAD_SWITCH` off and what implies it left out, and the doors of `THREAD_ARM_DOORS` with it, the
# features the declaration turns on where one of those is off (`off_features` of
# deploy/wz-config.toml), and nothing else (the selftest holds each pair to that difference): the second all-doors library, its
# like-for-like twin, and the single-threaded arm of the build with every extension on
# (configs/profiles/host-peer-all.conf).
THREAD_ARMS = {
    "host-peer-ext-admin-st": "host-peer-ext-admin",
    "host-peer-admin-st": "host-peer-admin",
    "host-peer-all-st": "host-peer-all",
}
# zenoh-pico's threading switch, the capability that is it, and the one door of each arm the library
# exports and the other arm's library does not (`zp_start_read_task` of the multi-threaded arm,
# `zp_spin_once` of the single-threaded one, crates/wz-capi-pico/src/session.rs): the two DLLs have
# one file name, and a DLL of a Windows target carries no ABI stamp (wz-abi-stamp writes its note on
# ELF targets alone), so its exports are what its bytes say of its arm.
THREAD_SWITCH = "multi-thread"
# The door that keeps a session on the thread that opened it, which either arm carries
# (deploy/wz-config.toml) and the single-threaded profiles leave out: their program steps every
# session itself, with zenoh-pico's own calls or with the step of `session-step`, which both arms'
# libraries have.
THREAD_ARM_DOORS = frozenset({"config-drive"})
THREAD_MACRO = capi_headers.THREAD_MACRO
THREAD_EXPORTS = {True: "zp_start_read_task", False: "zp_spin_once"}
THREAD_WORDS = {True: capi_headers.MULTI_THREADED, False: capi_headers.SINGLE_THREADED}
# The features the all-doors DLL has over `LIKE_PROFILE`, as both profiles resolve, in two lists,
# each feature held apart by a row of the twin and that feature alone, as capability_cost_gate.py
# pairs a capability with the build without it: wz's own doors, each to a size budget the owner
# approves, and the behaviours of wz's own the package carries, each off until a session's policy
# turns it on, each to a ratchet only (owner, 2026-12-03; docs/pico-windows-proof.md
# section 9.1 gives the reason each behaviour is on, carried or off). `--size-features` holds the package's features to the two
# lists, so a feature the package gains without its rows is a finding where they are read.
#
# A capability whose code acts only where a config or an endpoint the program writes asks for it is
# a door of the package beside the `zext_*` ones: it changes nothing a session of zenoh-pico's
# default does until asked, as a door changes nothing until called. `config-limits` (a config's
# limits key), `multicast-locator-keys` (an endpoint's keys), `group-interface-auto` (a word of one), `udp-listen` (a `udp/` listen
# endpoint) and `serialize-quota` (a quota the process's runtime limits state, through
# `zext_runtime_limits_apply_document`; it exports nothing) are such, and so is `tx-expiry-run`, held as a door since before the package carried
# a behaviour, whose run only the `tx-expiry-keeps-session` policy asks for; their rows state no
# budget until the owner approves one. `group-port-kept` is such a door too: its table of ports acts
# only where a group's endpoint names port 0 and the group is joined again, and the package carries
# it with `multicast-beside-unicast`, which implies it. A behaviour is wz's own behaviour of
# every session, carried in the package and off, as zenoh-pico's session behaves, until a session's
# policy of the same name turns it on at run time (owner, 2026-12-03: the all-doors DLL carries
# every capability and the session's document or policies turn each behaviour on;
# docs/design/behaviour-capabilities-as-policies.md section 4.4). `accept-cookie` is the one whose
# policy has another name, `handshake-cookie`, at `drawn` in the package, which holds each accept;
# `keep-alive-after-send` (`keep-alive-pace`) and `lease-beside-read` are on in every session the package
# opens, as the owner ruled their defaults (wz_config.py RELEASE_RULED_POLICIES);
# `concurrent-reads`, `lease-beside-read` and `thread-names` are of the multi-threaded arm alone, which each capability
# implies; `push-runs` and `rx-key-plans` have no policy, as a subscriber is handed the
# same samples in the same order with each and without it, nor has `face-send-places`, which changes
# when a send waits for another and not what it sends, nor `prepared-group-puts`, whose puts go to
# the same groups as a take sends them; `lost-declarations-asked` has none because it mends a judged
# defect of zenoh-pico's, so every build has it but the one compared with zenoh-pico's own.
# `interface-list-no-heap` has no policy: it changes where Linux's interface walk takes its memory
# from and none of its entries, and a Windows library reads the system's adapter table either way,
# so its rows read what the twin's do. Section 9.1 names each behaviour the package leaves out, and
# why.
RELEASE_DOORS = (
    "advanced-lent-storage", "app-transport", "call-cause", "callbacks-refused", "capability-query", "clock-source", "config-document",
    "config-drive", "config-e2e", "config-limits", "config-policy", "conformance-digest",
    "declarations-synced-event", "device-requires",
    "e2e-cell-expect", "e2e-receiver", "e2e-sender", "e2e-sender-demux", "e2e-supervision",
    "encoding-parts",
    "entity-link-rules", "entity-link-table", "entropy-source", "event-ring", "get-options", "get-to-peer", "group-interface-auto", "group-port-kept",
    "instance-key",
    "key-set-closed", "key-wire-forms", "keyexpr-on-links", "link-capacity", "link-dtls",
    "link-event-cause", "link-facts",
    "link-history-gate", "link-peer", "link-report", "link-set-reads", "link-settings", "link-times",
    "link-tls-psk", "link-tls-psk-legacy-suite", "link-write-filter", "listen-set", "locality-check", "log-sink", "matching-links",
    "message-catalog", "message-payload", "multicast-beside-unicast", "multicast-locator-keys",
    "object-pool", "object-pool-region",
    "open-declared", "peer-slots", "placed-channels",
    "proto-text", "publication-fallback", "publication-options", "publication-reached-targets", "publication-targets", "publish-retry", "publisher-metadata", "publisher-settings",
    "query-request-id", "redeclare",
    "remote-declaration-watch", "replay-cache", "resource-snapshot", "segment-sender",
    "send-wait", "serialize-quota", "session-counts", "session-groups", "session-memory", "session-step", "shared-key-ids", "supervision", "switch-doors", "time-base",
    "tls-mbedtls", "token-state", "transfer-endpoint", "transfer-receiver", "transfer-sender",
    "tx-expiry-run",
    "udp-listen",
)
RELEASE_BEHAVIOURS = (
    "accept-cookie", "accept-pending-close", "advanced-node-clock",
    "advanced-source-retention", "advanced-time-grammar", "concurrent-reads",
    "dial-address-reader", "ext-body-rules", "face-send-places",
    "group-key-form", "group-link-once", "handshake-regions",
    "handshake-sieve", "interest-answer", "interest-future", "interface-list-no-heap", "link-admission",
    "keep-alive-after-send", "lease-beside-read",
    "listen-in-background", "lost-declarations-asked", "multicast-loopback", "multicast-send-hold",
    "prepared-group-puts",
    "push-runs", "query-replies-with-final",
    "reader-never-waits", "reassembly-router", "rx-key-plans",
    "scout-group-socket", "scout-rx-verdicts", "scouting-ext-read-past", "thread-names",
    "tx-fragment-credit", "tx-held-wait",
)
# Every feature held apart over the twin, the doors first.
HELD_APART = RELEASE_DOORS + RELEASE_BEHAVIOURS
# The like-for-like library of each width and each feature held apart over it, each held under the
# all-doors reading's zenoh-pico by its row of `deploy/pico_host_ceiling.json`: the case -> (its
# width, the feature over the twin, or None for the twin itself). A feature is read over the twin
# with the features held apart it implies, and one that rides on others (`rides_on_any`, `riders`)
# with each host too, and graded on the most it adds over any of those bases (`case_bases`).
FEATURE_CASES = {
    **{f"pico-api-windows-{arch}": (arch, None) for arch in ARCHES},
    **{f"pico-api-windows-{arch}-with-{feature}": (arch, feature)
       for arch in ARCHES for feature in HELD_APART},
}
# What each case of this lane is held to (docs/upstream-parity.md D9 rule 10; owner, 2026-11-28):
# the like-for-like library is zenoh-pico's preset bundle and is held to WIN; the all-doors DLL
# whole does work zenoh-pico does not, so it has no win target and its row only refuses growth; each
# door over the like-for-like library is held to a size budget of its own, the bytes it may add over
# that library, which the owner approves: a ratchet at its reading until it reaches the budget, then
# locked at the budget. The budget is its row's (`budget`). Each behaviour over the like-for-like
# library does work zenoh-pico does not either, and its row only refuses growth (D-API-1).
CASE_TARGETS = {
    **{case: ceiling.TARGET_RATCHET for case in CEILING_CASES},
    **{case: (ceiling.TARGET_WIN if feature is None
              else ceiling.TARGET_BUDGET if feature in RELEASE_DOORS else ceiling.TARGET_RATCHET)
       for case, (_, feature) in FEATURE_CASES.items()},
}
# The machine a DLL of each width states in its COFF header, and the platform CMake's Visual Studio
# generator builds that width for (`-A`).
MACHINES = {"x64": 0x8664, "x86": 0x014C}
CMAKE_PLATFORMS = {"x64": "x64", "x86": "Win32"}
# What `--size-plan` writes, what scripts/host-bench/windows/size_ceiling.ps1 leaves beside a copy
# of it, and the names of the files of that reading directory.
SIZE_PLAN_SCHEMA = "wz-pico-size-windows-plan/4"
SIZE_READING_SCHEMA = "wz-pico-size-windows-reading/2"
# The linker a reading's reference is linked with, as its `--version` names itself: the package DLL is
# linked by the Rust toolchain's `rust-lld` with no library of Visual Studio (`NOSTD_CONFIG`), so the
# reference is linked by the same linker, which the PowerShell script is given (`-Linker`).
READING_LINKER = "LLD "
SIZE_PLAN = "plan.json"
SIZE_READING = "reading.json"
REFERENCE_DLL = "zenohpico.dll"
REFERENCE_HEADER = "config.h"
# Where `--size-features` keeps, in the reading directory, the DLL and the PDB of each library a row
# it failed reads, a directory each (`kept_library_dir`). A target directory builds several libraries
# in turn, so the next build writes over the one before: without these copies the bytes of a red
# row could be found only by building its libraries again. The twin's are kept whatever its rows
# read (`kept_after`): its DLL and PDB are the like-for-like library's by area, which no Linux run reads.
SIZE_LIBRARIES = "libraries"
# The memory the libraries' builds are counted at (`build_width`), of what Windows commits, the measure
# a reservation there is held to: one build at the most any one took, and each other at what it took
# beside that one, since builds side by side are not at their most at once. Read over the 110 libraries
# of x64 built four at a time, six cargo jobs each, on 22 cores (2026-12-14): the most one took was
# 3,362 MB, the whole run 10,417 MB (10,667,340 KB). A run prints what each build took (`tree_memory`),
# from which these are read again. One library at a time with 16 and 18 jobs took 4,242 MB, so a wider
# share of the cores takes more than is counted here.
LIBRARY_BUILD_READ_MB = 3362
LIBRARY_BESIDE_READ_MB = (10417 - LIBRARY_BUILD_READ_MB) // 3
# What is above what was read is room for a library that grows.
LIBRARY_BUILD_MB = LIBRARY_BUILD_READ_MB * 13 // 12
LIBRARY_BESIDE_MB = LIBRARY_BESIDE_READ_MB * 13 // 12
# The most target directories `build_places` names beside the first, each with a number of two digits.
MOST_PLACES = 100
# Where a machine keeps the libraries `--size-features` built, under its user cache, each named by what
# it was built from (`library_key`), and the bytes they may hold: both widths of a few commits, about
# 120 libraries a width, each a DLL and its compressed PDB.
LIBRARY_CACHE = "watching-zenoh/pico-windows-libraries"
LIBRARY_CACHE_LIMIT = 4 << 30
# The directories at the top of the tree no build of the library reads: what a run writes, what git and
# the forge keep, and the documents and captures only tests read. Every other file counts as read.
UNBUILT_DIRS = frozenset({".git", ".github", ".githooks", ".claude", "build", "captures", "docs", "target"})
# The variables that say how a run is made and reach no build.
RUN_VARIABLES = frozenset({"WZ_BUILD_SOURCE", wz_jobs.JOBS_ENV, "WZ_PICO_ARCH", "WZ_PICO_PROGRAMS"})
# zenoh-pico built as the same build, besides its switches: its own Release build (its CMake gives
# an MSVC build of another type `/Od`), shared, without examples and tests, and linked as rustc links
# every optimized DLL, unreferenced code and data removed and identical functions folded. Neither
# side discards unwind data: on x64 it is the ABI's (`.pdata`, `.xdata`), which the system's own
# exception dispatch reads, and both libraries link the C runtime's DLL.
REFERENCE_CMAKE = ("-DCMAKE_BUILD_TYPE=Release", "-DBUILD_SHARED_LIBS=ON", "-DBUILD_EXAMPLES=OFF",
                   "-DBUILD_TESTING=OFF",
                   "-DCMAKE_SHARED_LINKER_FLAGS_RELEASE=/INCREMENTAL:NO /OPT:REF /OPT:ICF")
REFERENCE_CONFIG = "Release"
# The MSVC toolset and the CMake every Windows build this lane grades is made with, on a hosted runner
# and on a host given a plan by hand alike (`off_pin_findings` holds the rows to this CMake). The
# toolset is the one `vcvarsall.bat` sets up (`-vcvars_ver`), of an installation whose default it is
# (`pinned_instance`), since the C a crate's build script compiles (Mbed TLS, through the cc and cmake
# crates) is compiled with a default toolset; CMake is the one `CMAKE_REQUIREMENTS` pins by version
# and hash, first on PATH. Moving either moves the toolchain every row states, so the rows are read
# again on the new one in the same change.
# The toolset is named in full: a runner image's servicing moves its build within one minor version.
# The version its cl states is not pinned: servicing moves it under one toolset's name, and a host
# cannot be given the build it moved from. Both sides of a reading state it (`one_compiler`), and a row
# is compared with a reading of the same one (`pico_host_ceiling.grade_by_compiler`).
MSVC_TOOLSET = "14.52.37025"
CMAKE_VERSION = "4.5.1"
# The compiler and the CMake a reading's toolchain states (`size_ceiling.ps1` writes the compiler's
# banner first, then CMake's version).
READING_MSVC_RE = re.compile(r"^Microsoft \(R\) C/C\+\+ Optimizing Compiler Version (\d+\.\d+\.\d+) for ")
READING_CMAKE_RE = re.compile(r"; cmake version ([^;]+);")
CMAKE_REQUIREMENTS = "scripts/requirements-cmake-windows.txt"
# Where a Visual Studio installation states its default MSVC toolset, the one a build that sets up no
# toolset of its own compiles with.
MSVC_DEFAULT_TOOLSET = ("VC", "Auxiliary", "Build", "Microsoft.VCToolsVersion.default.txt")
# The files the reference's switches are derived from besides the package's feature list: a package
# built from a commit where one of them differs from this tree would be paired with another build of
# pico than its own.
DERIVATION_INPUTS = ("deploy/wz-config.toml", "crates/wz-capi-pico/Cargo.toml", "vendor/zenoh-pico",
                     "scripts/lib/decl_toml.py", "scripts/lib/wz_config.py")
# A PE section's characteristics (the image format's section flags): stored nowhere in the file,
# written at run time, and dropped once the image is loaded.
SCN_CNT_UNINITIALIZED_DATA = 0x00000080
SCN_MEM_DISCARDABLE = 0x02000000
SCN_MEM_WRITE = 0x80000000
# Control Flow Guard as a DLL linked with `/guard:cf` by Visual Studio's linker carries it
# (`guard_findings`): the optional header's DllCharacteristics bit that has the loader take the image's
# table of the functions an indirect call may reach, and on x86 the one that says the image states no
# exception handler; the load configuration directory (the data directory of that index) that names
# what the loader reads; and the bits of its GuardFlags that say the code was compiled with the checks
# and the table is there.
DLLCHARACTERISTICS_NO_SEH = 0x0400
DLLCHARACTERISTICS_GUARD_CF = 0x4000
LOAD_CONFIG_DIRECTORY = 10
GUARD_CF_INSTRUMENTED = 0x00000100
GUARD_CF_FUNCTION_TABLE_PRESENT = 0x00000400
# The fields of the load configuration directory `guard_findings` reads, each (offset, width) in a
# PE32+ image and in a PE32 one: `IMAGE_LOAD_CONFIG_DIRECTORY64` and `IMAGE_LOAD_CONFIG_DIRECTORY32`
# of the Windows SDK's winnt.h.
LOAD_CONFIG_FIELDS = {
    "SecurityCookie": ((88, 8), (60, 4)),
    "SEHandlerTable": ((96, 8), (64, 4)),
    "SEHandlerCount": ((104, 8), (68, 4)),
    "GuardCFCheckFunctionPointer": ((112, 8), (72, 4)),
    "GuardCFDispatchFunctionPointer": ((120, 8), (76, 4)),
    "GuardCFFunctionTable": ((128, 8), (80, 4)),
    "GuardCFFunctionCount": ((136, 8), (84, 4)),
    "GuardFlags": ((144, 4), (88, 4)),
}
# The DLLs the C library may import, compared without case as the loader compares them: the
# system's own, by the names their importers give them (the system calls by DLL name, the C
# runtime's heap, decimal reader and locale (wz-capi-pico `src/os/windows.rs`), and the string and stream
# functions the TLS link's C code calls (wz-tls-mbedtls `build.rs`, `UCRT_IMPORTS`), by the API
# sets the system exports them through, `advapi32` by the import library the library's build
# writes, wz-capi-pico-lib/build.rs). The library's random bytes are the
# process's generator's (`ProcessPrng` in `bcryptprimitives.dll`, which `RtlGenRandom` draws from
# too), so `bcrypt.dll`, which a call of `getrandom`'s `BCryptGenRandom` would load into the
# process, is a finding. Visual Studio's C runtime
# (`VCRUNTIME140.dll`, `MSVCP140.dll`, their debug forms) is not one: the library defines what the
# compiler's code calls of it (`wz-msvc-runtime`), so it builds without Visual Studio and loads on a
# machine without its redistributable.
SYSTEM_IMPORTS = frozenset({
    "kernel32.dll", "api-ms-win-core-synch-l1-2-0.dll", "api-ms-win-crt-heap-l1-1-0.dll",
    "api-ms-win-crt-convert-l1-1-0.dll", "api-ms-win-crt-locale-l1-1-0.dll",
    "api-ms-win-crt-string-l1-1-0.dll", "api-ms-win-crt-stdio-l1-1-0.dll", "advapi32.dll",
    "bcryptprimitives.dll", "ws2_32.dll", "iphlpapi.dll",
})
# The system's DLLs the C library may import by named functions alone, in lower case, with the functions.
# `ntdll.dll` is in every process of every Windows, and most of what it exports is no interface of the
# system's, so no other name of it is taken. `NtSetInformationFile` is a documented call of the I/O
# manager (the driver kit's `ntifs.h`), and the one way to move a socket from one completion port to
# another (`FileReplaceCompletionInformation`), which Win32 has no form of: a library whose read task is a
# team of threads moves a face's socket to its owner's port by it (wz-runtime-posix `owner-ports`).
# `NtCreateWaitCompletionPacket`, `NtAssociateWaitCompletionPacket` and `NtCancelWaitCompletionPacket`
# are the I/O manager's calls that queue a packet to a completion port when an object is signalled,
# which Win32 has no form of either: each session's port ends its dequeue at its instant by its timer
# of high resolution through them, where the system's own wait would end at a tick (wz-runtime-posix
# `windows/completion.rs`).
NAMED_SYSTEM_IMPORTS = {"ntdll.dll": frozenset({
    "NtSetInformationFile", "NtCreateWaitCompletionPacket", "NtAssociateWaitCompletionPacket",
    "NtCancelWaitCompletionPacket",
})}
# What each API set of the C runtime among `SYSTEM_IMPORTS` exports, by DLL, and the source the
# lists are read from (its `source`). The name an x86 import entry holds is not the name the loader
# is told (wz-capi-pico `src/os/windows.rs` says how a C name becomes it), so a link the compiler
# and the linker accept can import a name the DLL does not export, and the loader refuses the whole
# DLL for it (STATUS_ENTRYPOINT_NOT_FOUND). `import_name_findings` holds each import of these sets to
# these lists.
APISET_EXPORTS = pathlib.Path(__file__).resolve().parent / "ucrt_apiset_exports.json"
# The C runtime's names the library defines for itself and must not export: the memory functions
# (`wcslen` among them), the heap, the string searches, the floating remainder, the stack probe, the floating-point marker,
# the entry, the frame handler, the buffer security check's runtime, the load configuration and
# Control Flow Guard's pointers, and x86's 64-bit helpers.
RUNTIME_SYMBOLS = frozenset({
    "memcpy", "memmove", "memset", "memcmp", "strlen", "wcslen", "strchr", "strstr", "malloc", "free",
    "realloc", "fmod", "fmodf",
    "abort", "__chkstk", "_chkstk", "_fltused", "_DllMainCRTStartup", "DllMain",
    "__CxxFrameHandler3",
    "__security_cookie", "__security_check_cookie", "__GSHandlerCheck", "__report_rangecheckfailure",
    "_load_config_used", "__guard_check_icall_fptr", "__guard_dispatch_icall_fptr",
    "_alldiv", "_aulldiv", "_allrem", "_aullrem", "_allmul",
    "_allshl", "_allshr", "_aullshr",
})
# The name x86's compiler calls in place of the one an object of another target names: an `f32`
# remainder is the `f64` one, as that target's C runtime has no `fmodf` (an x86 link of the DLL
# asks for `_fmod` alone where the x64 link of the same code asks for `fmod` and `fmodf`).
X86_WIDENED = {"fmodf": "fmod"}
# The members of a static library that hold the toolchain's builtins: on Linux they define the math
# functions (weakly), on the MSVC targets they do not, so no definition of theirs is one the DLL has.
BUILTINS_MEMBER = "compiler_builtins-"
# The options of `--build` that name its build: a registered profile, a profile kept outside this
# tree (a file), or an original's preset.
BUILD_OPTIONS = ("--profile", "--profile-file", "--preset")
# The option that names the release of Rust a package is built with in the place of the pinned one, and
# what the manifest of such a package says it is made for (`toolchain_record`).
TOOLCHAIN_OPTION = "--rust-toolchain"
MADE_FOR_RELEASE = "release"
MADE_FOR_JUDGING = "judging"
# The capability whose door answers the build's conformance digest to a program.
DIGEST_DOOR = "conformance-digest"
FORMAT = "pico-windows-package"
# 3: `stdlib` joined the manifest; a version-2 manifest cannot say which a DLL is.
# 4: `preset` joined it beside `profile`; a version-3 manifest cannot say whether its build is a
# profile's or an original's own.
# 5: the PDBs left the package for the symbols archive beside it; a version-4 package carries them.
# 6: `version` became the building crate's, and `crate` and `wz` joined the manifest; a version-5
# manifest states the ABI crate's version and no crate whose graph `--test` reads.
# 8: the format took a neutral name and `core` replaced `wz`; a
# version-7 manifest names the core in both.
# 9: the debug build left the package (owner, 2026-12-08); a version-8 package carries a debug DLL
# and its import library.
# 10: `product_version` joined it, stated when the DLL is named by the product's version; a version-9
# manifest's DLL is always named by its ABI major.
# 11: `input_digest` joined it, the digest of what the build read; a version-10 manifest names only
# the commit it was made from.
# 12: `layout` joined it, what laid the DLL's code out; a version-11 manifest cannot say whether the
# list it was ordered by was of its build.
FORMAT_VERSION = 12
# The symbols kept apart from a package, in a directory of the output of their own, so the
# package's zip and its sums are the only zips beside it.
SYMBOLS_DIR = "symbols"
SYMBOLS_FORMAT = "pico-windows-symbols"
# 2: the format took a neutral name; version 1 named the core.
# 3: the debug build's symbols left with that build; a version-2 archive keeps them.
SYMBOLS_FORMAT_VERSION = 3
MANIFEST = "manifest.json"
# The record of what a package's build read (`build_inputs.record`), kept apart from the package in a
# directory of the output of its own, as its symbols are, by the package's name.
INPUTS_DIR = "inputs"
INPUTS_SUFFIX = ".inputs.json"
# The plan a package's DLL was laid out by, kept beside that record.
PLAN_SUFFIX = ".plan.json"
# How the manifest states the digest of what its build read (`build_inputs.digest_of`).
INPUT_DIGEST_RE = re.compile(r"^sha256:[0-9a-f]{64}$")
# The tool of that record that is the version line of the cl the build's C was compiled with
# (`cl_banner`), by which the size lane holds the package and its reference to one compiler.
CL_TOOL = "cl"
STATEMENT = "build-statement.json"

# Full debug information in the build a package carries (`NOSTD_BUILDS`): the symbols are in the
# PDB, kept apart, not in it.
DEBUG_INFO_ENV = {"CARGO_PROFILE_CAPI_NOSTD_DEBUG": "full"}
# Given to the link of the DLL alone (`cargo rustc`), so no dependency is rebuilt for them.
LINK_ARGS = ["-C", "link-arg=/Brepro", "-C", "link-arg=/PDBALTPATH:%_PDB%"]
# The variables a build reads its limits and policies from; the profile states them, nobody else.
POLICY_PREFIX = "WZ_POLICY_"
STATED_PREFIXES = ("WZ_LIMIT_", POLICY_PREFIX)

EXAMPLES_DIR = CRATES / CRATE / "examples" / "c"
# The program the C ABI examples job runs as the example of a transport the program supplies.
TRANSPORT_EXAMPLE = CRATES / CRATE / "tests" / "c" / "pico_app_transport.c"
CHECK_PROGRAM = CRATES / CRATE / "tests" / "c" / "package_check.c"
# The sanitizers `--test ZIP --sanitizer` compiles the package's programs with: MSVC's compiler has
# AddressSanitizer alone for C (`/fsanitize=address`).
SANITIZERS = ("address",)
SANITIZER_NAMES = {"address": "AddressSanitizer"}
# The AddressSanitizer runtime of each width, a DLL of the toolset since Visual Studio 17.7, which a
# program compiled with it loads whichever C runtime it links.
ASAN_RUNTIME = {"x64": "clang_rt.asan_dynamic-x86_64.dll", "x86": "clang_rt.asan_dynamic-i386.dll"}
# The configurations of Visual Studio `--test` compiles each program of the package in, by the
# switches of `cl` each is (`program_args`), both linked against the one build a package carries: a
# Release program, with the C runtime's DLL, and a Debug one, with its debug DLL and no optimisation,
# which loads the same library since that library links no C runtime of Visual Studio's.
PROGRAM_CONFIGURATIONS = (("release", "/MD /O2"), ("debug", "/MDd /Od"))
# The warnings a package's examples are compiled under, after their configuration's switches
# (`example_switches`): every warning of level 4, each an error, as the strictest build of a program
# does, so an example that compiles with a warning fails here rather than in a program's build.
EXAMPLE_WARNINGS = "/W4 /WX"
# The example a package of the single-threaded arm carries in place of those which pair two
# sessions in one process: a session of that arm that dials waits in `z_open` for an answer the other
# session of the same thread could never give, so it is one program run as two processes, in the
# roles `PAIRED_EXAMPLES` names.
SINGLE_THREAD_EXAMPLE = CRATES / CRATE / "tests" / "c" / "pico_single_thread.c"
PAIRED_EXAMPLES = {SINGLE_THREAD_EXAMPLE.name: ("listen", "dial")}
# The examples a package of either arm carries, whose program steps its own sessions, each a member of
# a group, whose open waits for no other end; and the files they include.
BOTH_ARMS_EXAMPLES = (EXAMPLES_DIR / "group_cycle.c", EXAMPLES_DIR / "example_common.h",
                      EXAMPLES_DIR / "example_number.h")
# The static assertions that hold the Rust layer's word counts to the program's header.
LAYOUT_PINS = CRATES / CRATE / "csrc" / "pico_layout_pins.c"
# The program that counts what the library allocates after a session opens, run as two processes
# in its roles against the `release` build of a package (`no_heap_reading`), whose library is what
# the package carries.
NO_HEAP_PROGRAM = CRATES / CRATE / "tests" / "c" / "pico_no_heap_after_open.c"
NO_HEAP_ROLES = ("listen", "dial")
NO_HEAP_BUILD = "release"
# What the program counts on Windows, by the name a DLL imports each by: the allocators whose slots
# of the DLL's import address table it points at a counter (its `HOOKS`). An allocator the DLL
# imports that it has no counter for, or a way to find a function at run time, which reaches what
# no slot shows (its `UNCOUNTED_ALLOCATORS` and `DYNAMIC_RESOLVERS`), is refused, as is any of
# them imported late or a function imported by ordinal; the selftest holds these lists to the
# program's.
COUNTED_ALLOCATORS = ("HeapAlloc", "HeapReAlloc", "VirtualAlloc", "malloc", "calloc", "realloc",
                      "_aligned_malloc", "_aligned_realloc")
UNCOUNTED_ALLOCATORS = ("RtlAllocateHeap", "RtlReAllocateHeap", "RtlCreateHeap", "HeapCreate", "LocalAlloc",
                        "LocalReAlloc", "GlobalAlloc", "GlobalReAlloc", "VirtualAllocEx", "VirtualAllocExNuma",
                        "VirtualAlloc2", "NtAllocateVirtualMemory", "ZwAllocateVirtualMemory", "CoTaskMemAlloc",
                        "CoTaskMemRealloc", "_recalloc", "_expand", "_malloc_base", "_calloc_base",
                        "_realloc_base", "_aligned_offset_malloc", "_aligned_offset_realloc",
                        "_aligned_recalloc", "_malloc_dbg", "_calloc_dbg", "_realloc_dbg")
DYNAMIC_RESOLVERS = ("GetProcAddress", "LdrGetProcedureAddress", "LdrGetProcedureAddressEx",
                     "LdrGetProcedureAddressForCaller")
EXT_HEADER = ROOT / wz_config.ZEXT_INCLUDE / "zext.h"
# The headers EXT_HEADER includes, one per domain, carried as `include/zext/` under every package
# name: the name a package gives wz's header is the file a program includes, not this directory.
EXT_DIR = EXT_HEADER.parent / "zext"
# The core-to-extension interface (docs/design/zext-conventions.md, H3), carried beside EXT_HEADER
# under its own name for an extension library to include; EXT_HEADER does not include it.
SPI_HEADER = EXT_HEADER.parent / "zext_spi.h"
PICO_TREE = ROOT / "vendor" / "zenoh-pico"
# The capabilities a program reads a configuration document through: the message catalog's
# (`zext_message_catalog_new`) and the run-time configuration's (`zext_config_apply_document`,
# `zext_config_apply_file`, `zext_runtime_limits_apply_document`).
CATALOG_DOOR = "message-catalog"
CONFIG_DOCUMENT_DOOR = "config-document"
# The catalog sample, which the check program is handed (`run_programs`).
CATALOG_SAMPLE = "config/message-catalog.sample.json5"


@dataclass(frozen=True)
class FixedFile:
    """A file a package copies as it is: its path in the package, its source, the capability a
    program reads it through and what the usage notes call it. A build without that capability
    has no door that reads the file, so its package does not carry it (`fixed_files_of`)."""
    rel: str
    src: pathlib.Path
    capability: str
    what: str


# The licence files are not among them: a package carries the licence its maker gives it (`Licensing`).
FIXED_FILES = (
    FixedFile(CATALOG_SAMPLE, CRATES / "wz-app-frame" / "catalog" / "synthetic.json5", CATALOG_DOOR,
              "a message catalog sample"),
    FixedFile("config/message-catalog.schema.json", ROOT / "deploy" / "message-catalog.schema.json", CATALOG_DOOR,
              "the schema of the message catalog"),
    FixedFile("config/config.schema.json", ROOT / "deploy" / "wz-config.schema.json", CONFIG_DOCUMENT_DOOR,
              "the schema of the run-time configuration"),
)
# The directories of the files a program or a tool reads besides the binaries: the headers and the
# configuration documents, read as text by `shipped_text_findings`.
SHIPPED_TEXT_DIRS = ("include", "config")
# The usage notes and the written part of the release notes, which are the package's maker's as
# its manual is (owner, 2026-12-09): given to `--build` and `--check` as one directory that holds
# both (`notes_selection`), the usage notes rendered with the package's names (`named_text`). A
# package made without them carries neither.
NOTES_OPTION = "--notes"
USAGE_NOTES_FILE = "README.md"
RELEASE_NOTES_FILE = "RELEASE-NOTES.md"
NOTES_FILES = (USAGE_NOTES_FILE, RELEASE_NOTES_FILE)
# A package carries no manual of the core's: the manual is its maker's, made in the maker's own
# repository from the facts `capi_manual.py --export` writes, and added there (owner, 2026-12-09).
# Nor does any text of it carry the revision history (`revision_history_findings`).
HISTORY_WORDS = 8
# The texts a package carries that are zenoh-pico's words and not the core's, as `stage_pico_headers`
# lays them out: the design words of the core are not looked for there.
UPSTREAM_TEXTS = ("include/zenoh-pico.h", "include/zenoh-pico/")

# A file a package carries that states its licence, copyright or notices, by its name.
LICENSE_FILE_RE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)([-._].*)?$", re.IGNORECASE)
# A directory of licence texts (the REUSE layout).
LICENSE_DIRS = ("LICENSES",)
# The base words of a licence file (`LICENSE_FILE_RE`) that state copyright or notices, which a
# package ships whatever licence its expression names.
NOTICE_WORDS = ("copyright", "notice")
# The extensions a licence text is written with, which name no licence.
TEXT_EXTENSIONS = (".md", ".markdown", ".txt", ".rst", ".html")
# The operators of an SPDX licence expression (all upper or all lower case, SPDX annex D).
SPDX_OPERATORS = frozenset({"AND", "OR", "WITH", "and", "or", "with"})
# What an SPDX identifier carries around the name of its licence or exception: the prefix of one
# its user defines, and the version range of a GNU licence.
SPDX_ID_PREFIXES = ("LicenseRef-", "AdditionRef-")
SPDX_ID_SUFFIXES = ("-only", "-or-later", "+")
# The keys of a package's manifest that state its licence, each of which it can take from its
# workspace (`license.workspace = true`).
LICENCE_KEYS = ("license", "license-file")
# A manifest's line that opens a table or an element of an array of tables, and the key it opens.
MANIFEST_HEADER_RE = re.compile(r"^\s*\[\[?\s*([^\]]+?)\s*\]")
# A line of `[package]` that takes a licence key from the workspace, as a dotted key or an inline
# table, and one of `[package.<key>]` that does.
INHERITED_KEY_RE = re.compile(r"^\s*(license|license-file)\s*(?:\.\s*workspace\s*=\s*true\b"
                              r"|=\s*\{[^}]*\bworkspace\s*=\s*true\b)")
INHERITED_TABLE_RE = re.compile(r"^\s*workspace\s*=\s*true\b")
# The line of `[package]` that names the root of its workspace (`package.workspace`).
WORKSPACE_PATH_RE = re.compile(r'^\s*workspace\s*=\s*"([^"]*)"')
# A manifest that is the root of a workspace: one with a `[workspace]` table, or a table under it.
WORKSPACE_TABLE_RE = re.compile(r"^\s*\[\s*workspace\s*[\].]", re.MULTILINE)
# A copy of a crates.io package carried under `third-party/` with one changed arm says how here.
PATCH_NOTE = "PATCH-NOTE.md"
CRATES_IO_SOURCES = ("registry+https://github.com/rust-lang/crates.io-index", "sparse+https://index.crates.io/")
# Zip timestamps cannot be earlier than this.
ZIP_EPOCH_FLOOR = 315532800  # 1980-01-01T00:00:00Z


# The package will not be made as asked: one class with the profile's, so a profile no build is made
# from is refused where every other refusal is said.
Refusal = profile_input.Refusal


# ---------------------------------------------------------------------------
# Pure pieces (the selftest drives them)
# ---------------------------------------------------------------------------


def stated_in_environment(environ: dict[str, str]) -> list[str]:
    """The limit and policy variables an environment states, which a package build refuses."""
    return sorted(name for name in environ if name.startswith(STATED_PREFIXES))


def parse_env_lines(lines: list[str]) -> dict[str, str]:
    """`NAME=value` lines (the --resolve-env form) as a mapping."""
    out: dict[str, str] = {}
    for line in lines:
        name, sep, value = line.partition("=")
        if not sep or not name:
            raise Refusal(f"`{line}` is not NAME=value")
        out[name] = value
    return out


def package_stem(library: str) -> str:
    """The first word of a package's name: its library's name (the first of its form's), with `-`
    for `_` as a package's name is written, so wz's own is `wz-capi-pico`. A library's name is a C
    identifier, which has no `-`, so two libraries never make one stem."""
    return library.replace("_", "-")


def package_name(version: str, build: str, arch: str, commit: str, form: str = "single",
                 library: str = LIBRARY) -> str:
    """The package's name, `build` the word of its build (`build_word`) and `library` the first
    library of its form (`package_stem`): the one library's carries no form, the split one's says
    `split`; every one says `nostd`, the standard library its DLL is built without, as the
    manifest's `stdlib` does. The package's directory, its zip and its symbols' zip are this name."""
    shape = "" if form == "single" else f"-{form}"
    return f"{package_stem(library)}-{version}-{build}-windows-{arch}{shape}-{STDLIBS[0]}-{commit[:10]}"


def manifest_with(manifest: dict) -> list[str]:
    """The features a package's manifest states were added to its preset (`with`, absent when none).
    A value that is no list of feature names, one with a name twice, and one on a manifest that states
    no preset are refused."""
    added = manifest.get("with", [])
    if not isinstance(added, list) or not all(isinstance(f, str) and f for f in added) or len(set(added)) != len(added):
        raise Refusal(f"the manifest's `with` is no list of distinct feature names ({added!r})")
    if added and manifest.get("preset") is None:
        raise Refusal("the manifest adds features to no preset; a profile's build is its own")
    return added


def manifest_preset(manifest: dict) -> str | None:
    """The original whose own default build in wz a package's manifest states it is (`preset`),
    or None for a package of a profile (`profile`), whose file it names (`profile_file`) when that is
    one kept outside this tree. A manifest that states both, or neither, the file of another profile,
    or the preset of an original not built through the pico ABI, is refused."""
    preset, profile = manifest.get("preset"), manifest.get("profile")
    if preset is None:
        if not isinstance(profile, str) or not PROFILE_ID_RE.match(profile):
            raise Refusal(f"the manifest states neither a profile nor a preset ({profile!r})")
        kept = manifest.get("profile_file")
        if kept is not None and not (isinstance(kept, dict) and set(kept) == {"name", "sha256"}
                                     and kept["name"] == f"{profile}.conf"
                                     and re.fullmatch(r"[0-9a-f]{64}", str(kept["sha256"]))):
            raise Refusal(f"the manifest's `profile_file` is not the file of its profile {profile} ({kept!r})")
        return None
    if preset not in PRESETS:
        raise Refusal(f"`{preset}` is no original built through the pico ABI ({', '.join(PRESETS)})")
    if profile is not None or manifest.get("profile_file") is not None:
        raise Refusal(f"the manifest states the preset {preset} and the profile "
                      f"{profile or manifest['profile_file']}; a build is one")
    return preset


def build_word(manifest: dict) -> str:
    """The word a package's name gives the build its manifest states (`manifest_preset`)."""
    preset = manifest_preset(manifest)
    return str(manifest["profile"]) if preset is None else preset_word(preset, manifest_with(manifest))


def form_of(manifest: dict) -> str:
    """The form a package's manifest states; a form no package is made in is refused."""
    form = manifest.get("form")
    if form not in FORMS:
        raise Refusal(f"`{form}` is the form of no package ({', '.join(FORMS)})")
    return form


def stdlib_of(manifest: dict) -> str:
    """The standard library a package's manifest states its DLL is built with; any other word, or
    none, is refused."""
    stdlib = manifest.get("stdlib")
    if stdlib not in STDLIBS:
        raise Refusal(f"`{stdlib}` is the standard library of no package ({', '.join(STDLIBS)})")
    return stdlib


def library_features(features: list[str], table: dict[str, list[str]]) -> list[str]:
    """A profile's feature list as the C library is built with it, which is the cooperative engine
    on the host (`ENGINE_FEATURE`): the list as it is. `table` is the ABI crate's feature table,
    read for what each feature turns on. A list that names no `ENGINE_FEATURE`, a feature that
    turns the library with `std` on (`STD_FEATURE`), and a feature the crate does not have are
    refused by name, before a build."""
    if ENGINE_FEATURE not in features:
        raise Refusal(f"the C library is the cooperative engine on the host, and the profile's list "
                      f"names no `{ENGINE_FEATURE}`")
    try:
        with_std = [f for f in features if STD_FEATURE in wz_config.enabled_features(table, [f])]
    except KeyError as err:
        raise Refusal(f"the feature list names what the crate does not have: {err}") from err
    if with_std:
        raise Refusal(f"{', '.join(with_std)} turn(s) on the library with `std`, so no C library "
                      "carries this profile")
    return list(features)


def library_args(features: list[str], dependency: str = LIB_DEPENDENCY,
                 patches: list[str] | tuple[str, ...] = ()) -> list[str]:
    """Cargo's arguments of the C library's crate for the ABI crate's `features`: each named
    through the crate's dependency `dependency` on the ABI crate, over none of the defaults, then
    the configuration's `patches` (`wz_config.resolved_patches`)."""
    return ["--no-default-features", "--features", ",".join(f"{dependency}/{f}" for f in features), *patches]


def ext_library_args(ext_list: list[str], patches: list[str] | tuple[str, ...] = ()) -> list[str]:
    """Cargo's arguments of the additional library's crate (`EXT_CRATE`) for its own feature list
    `ext_list`, over none of its defaults, then the configuration's `patches`: it reaches the
    session core, so a package's build that left them off would link the tree's slot in it."""
    return ["--no-default-features", *(["--features", ",".join(ext_list)] if ext_list else []), *patches]


# A product version as a package's maker gives it: `major.minor.patch`, each a decimal number with no
# leading zero, and at most `VERSION_PART_MAX`, since a DLL's version resource states each in 16
# bits (`wz_cdylib_build::ProductVersion::parse`, which the core's build reads it with).
PRODUCT_VERSION_RE = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")
VERSION_PART_MAX = 0xFFFF


@dataclass(frozen=True)
class ProductVersion:
    """A version a package's DLL is named by (`dll_file`): the product's, `major.minor.patch`, as
    its maker gives it, or, where it gives none, the ABI major's (`abi_named`)."""
    major: int
    minor: int
    patch: int

    @property
    def text(self) -> str:
        return f"{self.major}.{self.minor}.{self.patch}"


def product_version(text: str) -> ProductVersion:
    """The product version `text` states (`PRODUCT_VERSION_RE`). A text that is no such version, a
    pre-release or build suffix among them, or one with a number past `VERSION_PART_MAX`, is
    refused."""
    found = PRODUCT_VERSION_RE.fullmatch(text)
    if found is None:
        raise Refusal(f"`{text}` is not a product version: major.minor.patch, each a number with no leading zero")
    parts = [int(part) for part in found.groups()]
    if max(parts) > VERSION_PART_MAX:
        raise Refusal(f"`{text}` has a number past {VERSION_PART_MAX}, which a DLL's version resource cannot state")
    return ProductVersion(*parts)


def abi_named(major: int) -> ProductVersion:
    """The version the DLL of a package whose maker gives no product version is named by: the ABI
    major's, which is 1 or more (`abi_major`), so the name carries the major alone
    (`<library>-<major>.dll`, docs/design/zext-conventions.md, V5)."""
    return ProductVersion(major, 0, 0)


def dll_tag(version: ProductVersion) -> str:
    """The part of a DLL's file name the version it is named by gives: the major from 1.0 on, and
    `0_<minor>` before it, since before 1.0 every minor may break the one before and so must be a
    file of its own (`wz_cdylib_build::ProductVersion::file_tag`, the same rule). It holds no `.`:
    `LoadLibrary` reads what follows a name's last dot as its extension and appends `.dll` only to a
    name that has none."""
    return str(version.major) if version.major else f"0_{version.minor}"


# The names a package takes after its build (`Naming`): a library's name is a C identifier, as the
# loader and the linker read it; wz's own header is a file name in `include/` beside zenoh-pico's.
LIBRARY_NAME_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
HEADER_NAME_RE = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9_.-]*\.h$")
DEFAULT_EXT_HEADER = EXT_HEADER.name
# The options of `--build` that name the package's library and header, each at most once, and the
# product version its one library's DLL is named by.
NAMING_OPTIONS = ("--library", "--crate", "--manifest-path", "--ext-header", "--ext-library", "--product-version")


@dataclass(frozen=True)
class Naming:
    """What a package is named after: its library (the cdylib target's name, the name the DLL and
    its import library record), the crate that builds it in the cargo workspace of `manifest`, and
    the file name of wz's own header in `include/`, the additional library of the split form,
    which imports the core by the core's name, and the product version the one library's DLL is
    named and versioned by, None naming it by the ABI major. The default is wz's own library."""
    library: str = LIBRARY
    crate: str = LIB_CRATE
    manifest: pathlib.Path = ROOT / "Cargo.toml"
    ext_header: str = DEFAULT_EXT_HEADER
    ext_library: str = EXT_LIBRARY
    product_version: ProductVersion | None = None


# The options of `--build` that give the licence a package carries, which its maker states and the
# packager never supplies: the licence files (`--license-file`, once or more, each placed at the
# package's root under its own name), the name the notices give the library, and the SPDX licence
# expression and the copyright line that every text of the core in the package carries in place
# of the core's own (`licensed_text`). A package is made only with all of them.
LICENSING_OPTIONS = ("--license-file", "--notice-name", "--spdx-id", "--copyright")
# An SPDX licence expression: identifiers (`LicenseRef-...` among them), operators and parentheses,
# words separated by one space.
SPDX_EXPRESSION_RE = re.compile(r"^[A-Za-z0-9.+:()-]+(?: [A-Za-z0-9.+:()-]+)*$")
# A name or a line the package's texts carry: one line of printable characters, no space at either
# end.
ONE_LINE_RE = re.compile(r"^[^\x00-\x1f\x7f\s](?:[^\x00-\x1f\x7f]*[^\x00-\x1f\x7f\s])?$")
# A tag of a text of the core that states its licence or its copyright (REUSE's), its value up to the
# end of the line or a comment's close on it (`licensed_text`).
SPDX_TAG_RE = re.compile(r"(SPDX-(?:License-Identifier|FileCopyrightText):)[ \t]*([^\r\n]*?)"
                         r"(?=[ \t]*(?:\*/)?[ \t]*\r?$)", re.MULTILINE)
# The places in the usage notes that name the package's licence, written as the package gives it
# (`licensed_notes`): its files, its SPDX expression and the name the notices give the library.
LICENCE_MARKS = ("<!-- licence: files -->", "<!-- licence: spdx -->", "<!-- licence: name -->")
# The place in the usage notes that names the one library's DLL, written with the file name it is
# packaged as (`dll_notes`, `package_dll`), which a text in wz's default names cannot say: it is of
# the product version the package's maker gives.
DLL_MARK = "<!-- library: dll -->"
# The row of the usage notes' table of the package's files that its configuration documents take:
# one row a document the package carries, none when it carries none (`config_rows`).
CONFIG_ROWS_MARK = "| <!-- config: files --> |\n"


@dataclass(frozen=True)
class Licensing:
    """The licence a package carries, as its maker gives it (`LICENSING_OPTIONS`): the licence
    files, the name the notices give the library, and the SPDX licence expression and copyright line
    of every text of the core the package carries."""
    files: tuple[pathlib.Path, ...]
    notice_name: str
    spdx_id: str
    copyright: str

    @property
    def names(self) -> tuple[str, ...]:
        """The file names the licence files are packaged under, at the package's root."""
        return tuple(path.name for path in self.files)

    @property
    def own(self) -> tuple[str, ...]:
        """What the package's texts carry of its maker's, which the `shipped_names` check reads as
        the package's own words."""
        return (self.notice_name, self.spdx_id, self.copyright)


def licensing_selection(options: list[str]) -> tuple[list[str], Licensing]:
    """`--build`'s options without the ones that give the package's licence (`LICENSING_OPTIONS`),
    and the `Licensing` they give. Every one is required, `--license-file` once or more and the
    others once, each with its value: the packager adds no licence of its own. A licence file whose
    name does not read as one (`LICENSE_FILE_RE`) or that another shares, an SPDX expression that is
    none, and a name or a copyright that is not one line are refused."""
    rest: list[str] = []
    files: list[pathlib.Path] = []
    given: dict[str, str] = {}
    words = list(options)
    while words:
        word = words.pop(0)
        if word not in LICENSING_OPTIONS:
            rest.append(word)
            continue
        if not words or (word != "--license-file" and word in given):
            raise Refusal(f"`{word}` is given with its value, once unless it is `--license-file`")
        value = words.pop(0)
        if word == "--license-file":
            files.append(pathlib.Path(value).resolve())
        else:
            given[word] = value
    missing = [word for word in LICENSING_OPTIONS
               if not (files if word == "--license-file" else word in given)]
    if missing:
        raise Refusal("a package carries the licence its maker gives it, and the packager has none of its own: "
                      f"{', '.join(missing)} not given")
    names = [path.name for path in files]
    for named in names:
        if not LICENSE_FILE_RE.match(named):
            raise Refusal(f"`{named}` does not read as the name of a licence file (LICENSE, COPYING, NOTICE, ...)")
    if len(set(names)) != len(names):
        raise Refusal(f"two licence files would be packaged under one name at the package's root: {', '.join(names)}")
    if not SPDX_EXPRESSION_RE.match(given["--spdx-id"]):
        raise Refusal(f"`{given['--spdx-id']}` is not an SPDX licence expression")
    for word in ("--notice-name", "--copyright"):
        if not ONE_LINE_RE.match(given[word]):
            raise Refusal(f"`{word}` takes one line of text, not {given[word]!r}")
    return rest, Licensing(tuple(files), given["--notice-name"], given["--spdx-id"], given["--copyright"])


# The option of `--build` and `--verify` that names the packages of the build's graph its maker is
# licensed under an agreement of its own (`read_grants`): a TOML file of `[[grant]]` tables, each a
# package by its name (`crate`), the versions it covers (`versions`, comparators of full versions
# parted by commas, `>=1.2.0, <2.0.0`) and the agreement's identifier (`contract`). A package a
# grant covers has no licence text and keeps its row in the notices, naming the agreement; with no
# file every package has its texts, as without the option.
GRANTS_OPTION = "--license-grants"
GRANT_KEYS = frozenset({"crate", "versions", "contract"})
# A package's name as cargo takes one, and an agreement's identifier: one word a notice can quote.
CRATE_NAME_RE = re.compile(r"^[A-Za-z0-9_-]+$")
CONTRACT_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._:/-]*$")
# A comparator of a grant's versions: an operator and a version of all three numbers, so no reader
# has to know what a version of fewer numbers is short for.
COMPARATOR_RE = re.compile(r"^(>=|<=|>|<|=)\s*(\d+)\.(\d+)\.(\d+)$")
# A package's version (SemVer): three numbers, a pre-release and build metadata.
VERSION_RE = re.compile(r"^(\d+)\.(\d+)\.(\d+)(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$")
# What the notices say in the texts cell of a package a grant covers (`notice_table`).
AGREEMENT_CELL = "none shipped: under a separate agreement (`{}`)"


@dataclass(frozen=True)
class Grant:
    """One package of a build's graph its maker is licensed under an agreement of its own."""
    crate: str
    versions: str
    contract: str


@dataclass(frozen=True)
class Grants:
    """The grants a package is made with (`GRANTS_OPTION`) and the SHA-256 of the file that states
    them, which the manifest records."""
    grants: tuple[Grant, ...]
    sha256: str


def comparators(versions: str) -> list[tuple[str, tuple[int, int, int]]]:
    """The comparators of a grant's `versions` (`COMPARATOR_RE`), in order; any other text, and an
    empty one, are refused."""
    out = []
    for part in versions.split(","):
        match = COMPARATOR_RE.match(part.strip())
        if match is None:
            raise Refusal(f"`{versions}` is not a range of versions (comparators such as `>=1.2.0, <2.0.0`, "
                          "each of a version of three numbers)")
        out.append((match.group(1), (int(match.group(2)), int(match.group(3)), int(match.group(4)))))
    return out


def in_versions(version: str, versions: str) -> bool:
    """Whether a package's `version` is in a grant's `versions` (`comparators`): every comparator
    holds of its three numbers. A pre-release is in no range, as cargo matches one only to a
    comparator that names it, and a version that is no SemVer is in none."""
    match = VERSION_RE.match(version)
    if match is None or match.group(4):
        return False
    have = (int(match.group(1)), int(match.group(2)), int(match.group(3)))
    tests = {">=": have.__ge__, "<=": have.__le__, ">": have.__gt__, "<": have.__lt__, "=": have.__eq__}
    return all(tests[op](bound) for op, bound in comparators(versions))


def read_grants(data: bytes) -> Grants:
    """The grants of a file's bytes (`GRANTS_OPTION`): its `[[grant]]` tables, each of exactly the
    keys of `GRANT_KEYS`, strings, a name a package can have, a range `comparators` reads and an
    identifier `CONTRACT_RE` takes. A file of nothing else; one of no grant, a grant of another key
    or of a value that is none of those, and a package two grants name are refused."""
    try:
        doc = wz_config.read_decl_toml(data.decode("utf-8"))
    except (UnicodeDecodeError, ValueError) as err:
        raise Refusal(f"the licence grants are not a TOML file this reader takes: {err}") from None
    if set(doc) != {"grant"} or not isinstance(doc["grant"], list) or not doc["grant"]:
        raise Refusal("the licence grants are `[[grant]]` tables and nothing else, one or more")
    grants: list[Grant] = []
    for number, table in enumerate(doc["grant"], 1):
        if set(table) != GRANT_KEYS or not all(isinstance(value, str) for value in table.values()):
            raise Refusal(f"grant {number} is not the strings {', '.join(sorted(GRANT_KEYS))}")
        if not CRATE_NAME_RE.match(table["crate"]):
            raise Refusal(f"grant {number}: `{table['crate']}` is not the name of a package")
        if not CONTRACT_RE.match(table["contract"]):
            raise Refusal(f"grant {number}: `{table['contract']}` is not an agreement's identifier")
        comparators(table["versions"])
        grants.append(Grant(table["crate"], table["versions"], table["contract"]))
    names = [grant.crate for grant in grants]
    twice = sorted({name for name in names if names.count(name) > 1})
    if twice:
        raise Refusal(f"a package is named by two grants: {', '.join(twice)}")
    return Grants(tuple(grants), hashlib.sha256(data).hexdigest())


def grants_selection(options: list[str]) -> tuple[list[str], Grants | None]:
    """The options without `GRANTS_OPTION` and its file, and the grants that file states
    (`read_grants`), None when it is not given. Given twice, without a file or with one that is not
    there, it is refused."""
    rest: list[str] = []
    paths: list[pathlib.Path] = []
    words = list(options)
    while words:
        word = words.pop(0)
        if word != GRANTS_OPTION:
            rest.append(word)
            continue
        if not words:
            raise Refusal(f"`{GRANTS_OPTION}` is given with the file that states the grants")
        paths.append(pathlib.Path(words.pop(0)))
    if len(paths) > 1:
        raise Refusal(f"`{GRANTS_OPTION}` is given once")
    if not paths:
        return rest, None
    if not paths[0].is_file():
        raise Refusal(f"the licence grants {paths[0]} are not there")
    return rest, read_grants(paths[0].read_bytes())


def notes_selection(options: list[str]) -> tuple[list[str], pathlib.Path | None]:
    """The options without `NOTES_OPTION` and its directory, and that directory, None when it is not
    given. Given twice or without a directory, or naming one that lacks a file of `NOTES_FILES`, it
    is refused, naming each file it lacks."""
    rest: list[str] = []
    given: list[pathlib.Path] = []
    words = list(options)
    while words:
        word = words.pop(0)
        if word != NOTES_OPTION:
            rest.append(word)
            continue
        if not words:
            raise Refusal(f"`{NOTES_OPTION}` is given with the directory that holds {' and '.join(NOTES_FILES)}")
        given.append(pathlib.Path(words.pop(0)))
    if len(given) > 1:
        raise Refusal(f"`{NOTES_OPTION}` is given once")
    if not given:
        return rest, None
    missing = [name for name in NOTES_FILES if not (given[0] / name).is_file()]
    if missing:
        raise Refusal(f"`{NOTES_OPTION} {given[0]}`: no {' and no '.join(missing)} in it, which the notes "
                      f"of a package are")
    return rest, given[0].resolve()


def grant_contracts(packages: list[tuple[str, str]],
                    grants: tuple[Grant, ...]) -> tuple[dict[tuple[str, str], str], list[str]]:
    """Each package of `packages` (name, version) a grant covers, its name the grant's and its version
    in the grant's range (`in_versions`), to the grant's agreement; and the problems: a grant whose
    package is none of `packages`, and one none of whose versions there is in its range, each named
    with what the graph has."""
    covered: dict[tuple[str, str], str] = {}
    problems: list[str] = []
    for grant in grants:
        versions = sorted(version for name, version in packages if name == grant.crate)
        if not versions:
            problems.append(f"the grant of {grant.crate} (`{grant.contract}`) names no third-party package "
                            "of the build's graph")
            continue
        inside = [version for version in versions if in_versions(version, grant.versions)]
        if not inside:
            problems.append(f"the grant of {grant.crate} (`{grant.contract}`) covers `{grant.versions}`, and the "
                            f"build's graph has {grant.crate} {', '.join(versions)}")
        covered.update({(grant.crate, version): grant.contract for version in inside})
    return covered, problems


def granted(rows: list[dict], covered: dict[tuple[str, str], str]) -> list[dict]:
    """`rows` (`notice_rows`) with each package `covered` names having no text and naming its
    agreement."""
    out = []
    for row in rows:
        contract = covered.get((row["name"], row["version"]))
        out.append(row if contract is None else {**row, "texts": [], "origins": {}, "agreement": contract})
    return out


def grant_findings(directory: pathlib.Path, manifest: dict, grants: Grants | None) -> list[str]:
    """What keeps a package from the judgement its build made of its licence grants, read again from
    its manifest's `license_grants`: its grants as `read_grants` takes them, every package it says
    they cover covered by them (`grant_contracts`) and every grant covering one, each such package
    with no texts under `licenses/` and with its row in the notices naming its agreement; and, when
    `grants` are given, the file that states them the one the manifest records. A package made with
    no grants is judged only against grants given, which it has none of."""
    recorded = manifest.get("license_grants")
    if recorded is None:
        return [f"the package was made with no licence grants, and {GRANTS_OPTION} gives some"] if grants else []
    try:
        stated = tuple(Grant(row["crate"], row["versions"], row["contract"]) for row in recorded["grants"])
        listed = {(row["name"], row["version"]): row["contract"] for row in recorded["covered"]}
        sha = recorded["sha256"]
        for grant in stated:
            comparators(grant.versions)
    except (KeyError, TypeError) as err:
        return [f"the manifest's license_grants are not grants: {err}"]
    except Refusal as err:
        return [f"the manifest's license_grants: {err}"]
    out = []
    if grants is not None and (grants.sha256, grants.grants) != (sha, stated):
        out.append(f"the licence grants given (sha256 {grants.sha256}) are not the ones the package was made "
                   f"with (sha256 {sha})")
    covered, problems = grant_contracts(list(listed), stated)
    out += problems
    if covered != listed:
        out.append("the manifest's covered packages are not the ones its grants cover")
    notices = directory / "THIRD-PARTY-NOTICES.md"
    text = notices.read_text(encoding="utf-8") if notices.is_file() else ""
    for (name, version), contract in sorted(listed.items()):
        if (directory / text_dir({"name": name, "version": version})).exists():
            out.append(f"{name} {version} is under a separate agreement and has texts under "
                       f"{text_dir({'name': name, 'version': version})}")
        row = f"| {cell(name)} | {cell(version)} |"
        if not any(line.startswith(row) and line.endswith(f" {AGREEMENT_CELL.format(contract)} |")
                   for line in text.splitlines()):
            out.append(f"{name} {version}: the notices have no row naming its agreement `{contract}`")
    return out


def licensing_env(licensing: Licensing) -> dict[str, str]:
    """What the build of a package's libraries is given of `licensing`: its copyright line, which
    the core's DLL states in its version resource (`COPYRIGHT_ENV`)."""
    return {COPYRIGHT_ENV: licensing.copyright}


def licensed_text(text: str, licensing: Licensing) -> str:
    """`text`, a text of the core the package carries, with the licence and the copyright its tags
    state (`SPDX_TAG_RE`) replaced by the package's: a package carries its maker's licence, never
    the core's."""
    return SPDX_TAG_RE.sub(lambda m: f"{m.group(1)} "
                           + (licensing.spdx_id if "License" in m.group(1) else licensing.copyright), text)


def licensed_notes(text: str, licensing: Licensing) -> str:
    """The usage notes `text` with their tags as the package gives them (`licensed_text`) and each
    place that names the package's licence (`LICENCE_MARKS`) written with it. Notes that name it in
    none of those places, or keep a mark of another kind, are refused."""
    files_mark, spdx_mark, name_mark = LICENCE_MARKS
    if files_mark not in text:
        raise Refusal(f"the notes name the package's licence nowhere ({files_mark})")
    out = (licensed_text(text, licensing)
           .replace(files_mark, ", ".join(f"`{name}`" for name in licensing.names))
           .replace(spdx_mark, licensing.spdx_id)
           .replace(name_mark, licensing.notice_name))
    if "<!-- licence:" in out:
        raise Refusal("the notes keep a mark of the licence that names nothing the package gives")
    return out


def dll_notes(text: str, dll: str) -> str:
    """The usage notes `text` with each place that names the one library's DLL (`DLL_MARK`) written
    with the file name `dll` it is packaged as. Notes that name it nowhere, or keep a mark of another kind,
    are refused."""
    if DLL_MARK not in text:
        raise Refusal(f"the notes name the library's DLL nowhere ({DLL_MARK})")
    out = text.replace(DLL_MARK, dll)
    if "<!-- library:" in out:
        raise Refusal("the notes keep a mark of the library that names nothing the package gives")
    return out


def config_rows(text: str, statement: object) -> str:
    """The usage notes `text` with their row marked `CONFIG_ROWS_MARK` written as one row a
    configuration document the build of `statement` carries (`fixed_files_of`), each with the
    capability a program reads it through, and none where it carries none. Notes that mark the row
    other than once, or keep a mark of another kind, are refused."""
    marked = text.count(CONFIG_ROWS_MARK)
    if marked != 1:
        raise Refusal(f"the notes mark the row of the configuration documents {marked} times, not once "
                      f"({CONFIG_ROWS_MARK.strip()})")
    out = text.replace(CONFIG_ROWS_MARK, "".join(
        f"| `{fixed.rel}` | {fixed.what}, which a program reads through the `{fixed.capability}` capability |\n"
        for fixed in fixed_files_of(statement)))
    if "<!-- config:" in out:
        raise Refusal("the notes keep a mark of the configuration documents that names nothing the package gives")
    return out


def naming_selection(options: list[str]) -> tuple[list[str], Naming]:
    """`--build`'s options without the ones that name the package (`NAMING_OPTIONS`), and the
    `Naming` they give, the default's for each not given. An option twice or without its value, a
    library name that is no C identifier, an additional library named as the core, a header name
    that is no file name ending `.h` or that is zenoh-pico's own, a manifest path that is no
    `Cargo.toml`, and a product version that is none (`product_version`) are refused."""
    rest: list[str] = []
    given: dict[str, str] = {}
    words = list(options)
    while words:
        word = words.pop(0)
        if word not in NAMING_OPTIONS:
            rest.append(word)
            continue
        if word in given or not words:
            raise Refusal(f"`{word}` is given once, with its value ({', '.join(NAMING_OPTIONS)})")
        given[word] = words.pop(0)
    library = given.get("--library", LIBRARY)
    ext_library = given.get("--ext-library", EXT_LIBRARY)
    for named in (library, ext_library):
        if not LIBRARY_NAME_RE.match(named):
            raise Refusal(f"`{named}` is not a library name: a C identifier, as the loader reads it")
    if ext_library == library:
        raise Refusal(f"`{library}` names both the core and the additional library, which are packaged side by side")
    header = given.get("--ext-header", DEFAULT_EXT_HEADER)
    if not HEADER_NAME_RE.match(header) or header in ("zenoh-pico.h", "config.h"):
        raise Refusal(f"`{header}` is not a header name of wz's own beside zenoh-pico's")
    manifest = pathlib.Path(given.get("--manifest-path", str(ROOT / "Cargo.toml")))
    if manifest.name != "Cargo.toml":
        raise Refusal(f"`{manifest}` is not a cargo manifest (Cargo.toml)")
    stated = given.get("--product-version")
    return rest, Naming(library, given.get("--crate", LIB_CRATE), manifest.resolve(), header, ext_library,
                        None if stated is None else product_version(stated))


def named_text(text: str, naming: Naming) -> str:
    """`text` written in wz's default names (the library `LIBRARY`, the additional library
    `EXT_LIBRARY`, the header `DEFAULT_EXT_HEADER`) with the package's: each name as a whole word, so
    a name inside a longer one is not touched."""
    text = re.sub(rf"(?<![A-Za-z0-9_]){re.escape(LIBRARY)}(?![A-Za-z0-9_])", lambda _: naming.library, text)
    text = re.sub(rf"(?<![A-Za-z0-9_]){re.escape(EXT_LIBRARY)}(?![A-Za-z0-9_])", lambda _: naming.ext_library, text)
    return re.sub(rf"(?<![A-Za-z0-9_.-]){re.escape(DEFAULT_EXT_HEADER)}(?![A-Za-z0-9_])",
                  lambda _: naming.ext_header, text)


def with_ext_header(text: str, header: str) -> str:
    """A C source's `#include` of wz's own header written with the package's name for it."""
    return re.sub(r'(#\s*include\s*[<"])' + re.escape(DEFAULT_EXT_HEADER) + r'([>"])',
                  lambda m: m.group(1) + header + m.group(2), text)


def manifest_libraries(manifest: dict) -> tuple[str, ...]:
    """The libraries a package's manifest names, in link order; its form's default names when it
    names none. A name that is no C identifier is refused."""
    named = manifest.get("libraries")
    libraries = tuple(named) if isinstance(named, list) and named else FORMS[form_of(manifest)]
    for library in libraries:
        if not isinstance(library, str) or not LIBRARY_NAME_RE.match(library):
            raise Refusal(f"the manifest names the library {library!r}, which is no library name")
    return libraries


def manifest_name(manifest: dict) -> str:
    """The name a package's manifest makes it (`package_name`): of its version, build, width, form,
    first library and the commit it was built from. A manifest that states no such package is
    refused."""
    built = manifest.get("built_from")
    commit = built.get("commit") if isinstance(built, dict) else None
    if not isinstance(commit, str) or not commit:
        raise Refusal("the manifest states no commit the package was built from")
    return package_name(str(manifest.get("version", "")), build_word(manifest),
                        arch_of_target(str(manifest.get("target", ""))), commit, form_of(manifest),
                        manifest_libraries(manifest)[0])


def name_findings(manifest: dict, directory: str, archive: str | None = None) -> list[str]:
    """What keeps a package from bearing, everywhere, the name its manifest makes it
    (`manifest_name`): the manifest's own `name`, the package's directory (the zip's one top
    directory), and the zip's file name when it came in one."""
    try:
        name = manifest_name(manifest)
    except Refusal as err:
        return [str(err)]
    held = [("manifest's name", manifest.get("name")), ("directory", directory)]
    if archive is not None:
        held.append(("zip", archive))
    want = {"manifest's name": name, "directory": name, "zip": f"{name}.zip"}
    return [f"its manifest makes it {want[what]}, and its {what} is {have}"
            for what, have in held if have != want[what]]


def abi_revision(text: str) -> int:
    """The revision of the ABI crate's contract its `revision.rs` (`text`) states. A text that
    states it other than once, as the one constant, is refused."""
    found = REVISION_RE.findall(text)
    if len(found) != 1:
        raise Refusal(f"the ABI crate states its revision {len(found)} time(s), not once")
    return int(found[0])


def abi_major(text: str) -> int:
    """The ABI major the ABI crate's `revision.rs` (`text`) states, which the one library's DLL
    is named with when its package gives no product version (`abi_named`). A text that states it
    other than once, as the one constant, or states 0, is refused."""
    found = MAJOR_RE.findall(text)
    if len(found) != 1 or int(found[0]) < 1:
        raise Refusal(f"the ABI crate states its ABI major {len(found)} time(s), not once as 1 or more")
    return int(found[0])


def checkout_abi_major() -> int:
    """The ABI major of the library a build of this checkout makes."""
    return abi_major(REVISION_RS.read_text(encoding="utf-8"))


def released_majors(text: str) -> tuple[int, ...]:
    """The ABI majors the ABI crate's `revision.rs` (`text`) records, in ascending
    order. A text that records them other than once, as the one constant, a major below 1, one
    twice, one out of order, or one past the major it states (`abi_major`), is refused."""
    found = RELEASED_RE.findall(text)
    if len(found) != 1:
        raise Refusal(f"the ABI crate records its majors {len(found)} time(s), not once")
    majors = tuple(int(word) for word in found[0].replace(" ", "").split(",") if word)
    if any(major < 1 for major in majors) or list(majors) != sorted(set(majors)):
        raise Refusal(f"the recorded majors {list(majors)} are not ascending, each once and 1 or more")
    if majors and majors[-1] > abi_major(text):
        raise Refusal(f"the recorded major {majors[-1]} is past the ABI major {abi_major(text)}")
    return majors


def dll_file(library: str, named: ProductVersion | None) -> str:
    """The file name of `library`'s DLL in a package, the one rule every step that writes or reads
    one takes. The one library, the package form, carries the tag of the version `named` it
    is named by (`dll_tag`): the product's where the package's maker gives one, and the ABI major's
    otherwise (docs/design/zext-conventions.md, V5: `<library>-<major>.dll`, as OpenSSL's
    `libcrypto-3-x64.dll` and libcurl's `libcurl-4.dll` do), so a loader that picks a file by name
    never picks a library of another version that may break it, and two install side by side; its
    import library keeps `<library>.lib`, which a program links whatever the version, and its
    symbols the name the link wrote into the DLL (`<library>.pdb`). The split form, which no
    package carries and whose additional library imports the core by its link name (`raw-dylib`),
    keeps `<library>.dll` (`named` None)."""
    return f"{library}.dll" if named is None else f"{library}-{dll_tag(named)}.dll"


def manifest_major(manifest: dict) -> int | None:
    """The ABI major of a package's one library, which `--release` holds to the majors its commit
    records: its manifest's `core.abi_major`, None for the split form. A manifest of
    the one library that states no major is refused."""
    if form_of(manifest) != "single":
        return None
    core = manifest.get("core")
    major = core.get("abi_major") if isinstance(core, dict) else None
    if not isinstance(major, int) or isinstance(major, bool) or major < 1:
        raise Refusal(f"the manifest states no ABI major of its library ({major!r})")
    return major


def manifest_named(manifest: dict) -> ProductVersion | None:
    """The version a package's DLL is named by (`dll_file`): for the one library its manifest's
    `product_version` where it states one, which is the package's `version`, and its ABI major
    (`manifest_major`) otherwise; None for the split form. A manifest whose product version is no
    product version, or not its version, a split form's that states one, and one `manifest_major`
    refuses are refused."""
    stated = manifest.get("product_version")
    major = manifest_major(manifest)
    if major is None:
        if stated is not None:
            raise Refusal(f"the manifest of the {form_of(manifest)} form states a product version ({stated!r}), "
                          "which names the one library's DLL alone")
        return None
    if stated is None:
        return abi_named(major)
    if not isinstance(stated, str):
        raise Refusal(f"the manifest states the product version {stated!r}, which is no text")
    named = product_version(stated)
    if stated != manifest.get("version"):
        raise Refusal(f"the manifest names its DLL by the product version {stated}, and its version is "
                      f"{manifest.get('version')!r}")
    return named


def product_version_refusal(naming: Naming, form: str, version: str) -> str | None:
    """Why a package of `naming`'s names in `form`, whose building crate is of `version`, cannot
    name its DLL by the product version `naming` gives, or None: the split form keeps its link's
    names, and the product version is the package's own, which its name and its tag carry
    (`release_findings`), so it is the building crate's or none."""
    given = naming.product_version
    if given is None:
        return None
    if form != "single":
        return (f"--product-version names the one library's DLL; the {form} form keeps the names its "
                "libraries link under")
    if given.text != version:
        return (f"--product-version {given.text} is not the version {version} of {naming.crate}, the "
                "package's own, which its name and its tag carry")
    return None


def product_env(env: dict[str, str], named: ProductVersion | None) -> dict[str, str]:
    """`env` with the product version the core's build names and versions its DLL by
    (`PRODUCT_VERSION_ENV`): `named`, and none when it is None, so one the caller's environment
    holds never names a DLL the package names otherwise."""
    out = {key: value for key, value in env.items() if key != PRODUCT_VERSION_ENV}
    if named is not None:
        out[PRODUCT_VERSION_ENV] = named.text
    return out


def package_dll(naming: Naming) -> str:
    """The file name the one library's DLL of a package in `naming`'s names is packaged as
    (`dll_file`), which its usage notes name: by its product version, or by the ABI major the ABI
    crate states when it gives none."""
    return dll_file(naming.library, naming.product_version
                    or abi_named(checkout_abi_major()))


def building_manifest(manifest: pathlib.Path) -> str:
    """The path of the cargo manifest a package's crate is built in, from this checkout, as its
    manifest states it (`crate`): no machine's own path. One on another drive, which has none from
    here, is refused."""
    try:
        rel = os.path.relpath(manifest.resolve(), ROOT.resolve())
    except ValueError as err:
        raise Refusal(f"{manifest} has no path from this checkout ({err})") from err
    return pathlib.PurePath(rel).as_posix()


def manifest_crate(manifest: dict) -> tuple[str, pathlib.Path]:
    """The crate that built a package and the cargo manifest of its workspace, as the package's
    manifest states them (`crate`), the path read from this checkout. A manifest that states no
    crate, or a path that is absolute, is refused."""
    stated = manifest.get("crate")
    name = stated.get("name") if isinstance(stated, dict) else None
    path = stated.get("manifest") if isinstance(stated, dict) else None
    if not isinstance(name, str) or not name or not isinstance(path, str) or not path:
        raise Refusal("the manifest states no crate the package was built by (`crate`: its name and manifest)")
    if pathlib.PurePosixPath(path).is_absolute() or pathlib.PureWindowsPath(path).is_absolute():
        raise Refusal(f"the manifest states the crate's manifest by the path {path!r}, not one from the checkout")
    return name, ROOT / path


def manifest_ext_header(manifest: dict) -> str:
    """The file name of wz's own header in a package, as its manifest states it; the default when it
    states none."""
    header = (manifest.get("headers") or {}).get("ext", DEFAULT_EXT_HEADER)
    if not isinstance(header, str) or not HEADER_NAME_RE.match(header):
        raise Refusal(f"the manifest names wz's header {header!r}, which is no header name")
    return header


def ext_features(features: list[str], declared: set[str]) -> list[str]:
    """The features of the core's list the additional library declares, in the list's order: its
    doors and the arm of the C types they read, which the two libraries must agree on."""
    return [feature for feature in features if feature in declared]


def arch_of_target(target: str) -> str:
    """The width a package's manifest `target` is built for; a target no package is made for is
    refused, as a package of it cannot be compiled against with either compiler."""
    for arch, (rust_target, _) in ARCHES.items():
        if rust_target == target:
            return arch
    raise Refusal(f"`{target}` is the target of no Windows package ({', '.join(t for t, _ in ARCHES.values())})")


def vcvars_line(vs: pathlib.Path, vcvars: str) -> str:
    """The batch line that sets up MSVC's compiler, linker and libraries of the width `vcvars` from the
    pinned toolset (`MSVC_TOOLSET`) of the installation `vs`."""
    return f'call "{vs}\\VC\\Auxiliary\\Build\\vcvarsall.bat" {vcvars} -vcvars_ver={MSVC_TOOLSET} > nul\r\n'


# The standard of zenoh-pico's Windows build, and of every C program compiled here.
C_STD = "/std:c11"


def cl_script(vs: pathlib.Path, vcvars: str, work: pathlib.Path, args: str, std: str = C_STD) -> str:
    """A batch file that runs MSVC's `cl` with `args` in `work`, in the environment
    `vcvars_line` sets up: the compiler, linker and libraries of that width. zenoh-pico's
    Windows build is C11 with `ZENOH_WINDOWS`, and so is every C program compiled here; `std` is
    the one standard of the source's language, as cl refuses a C and a C++ one together (D8016)."""
    return ("@echo off\r\n"
            + vcvars_line(vs, vcvars) +
            f'cd /d "{work}"\r\n'
            f"cl /nologo {std} /DZENOH_WINDOWS {args}\r\n")


def parse_tree(text: str) -> set[tuple[str, str]]:
    """The (name, version) of every package `cargo tree --prefix none --format {p}` prints: the
    name, then the version with its `v`, then what cargo adds (the source of a path package, a
    `(proc-macro)` mark, the `(*)` of a package printed before)."""
    out: set[tuple[str, str]] = set()
    for line in text.splitlines():
        words = line.split()
        if len(words) < 2 or not words[1].startswith("v"):
            continue
        out.add((words[0], words[1][1:]))
    return out


def source_of(pkg: dict, roots: tuple[pathlib.Path, ...]) -> str:
    """Where a package came from, in words that name no machine's path. A path package is named by
    its path in the tree it is part of: the deepest of `roots` that holds it (this checkout, and the
    pinning repository's workspace when that lies outside it, as a checkout taken in as a submodule
    beside the workspace does). A path package under none of them is refused."""
    source = pkg.get("source")
    if source is None:
        here = pathlib.Path(pkg["manifest_path"]).parent.resolve()
        holding = [root.resolve() for root in roots if here.is_relative_to(root.resolve())]
        if not holding:
            raise Refusal(f"{pkg['name']} {pkg['version']} is a path package outside the checkout")
        return "path " + here.relative_to(max(holding, key=lambda root: len(root.parts))).as_posix()
    if source.startswith(CRATES_IO_SOURCES):
        return "crates.io"
    return source


def license_texts(pkg_dir: pathlib.Path) -> list[pathlib.Path]:
    """The files a directory holds that state a licence, copyright or notices, and its patch note
    when it is a package's modified copy, as paths relative to the directory, in order."""
    found: set[pathlib.Path] = set()
    for entry in pkg_dir.iterdir():
        if entry.is_file() and (LICENSE_FILE_RE.match(entry.name) or entry.name == PATCH_NOTE):
            found.add(pathlib.Path(entry.name))
        elif entry.is_dir() and entry.name in LICENSE_DIRS:
            found.update(p.relative_to(pkg_dir) for p in entry.rglob("*") if p.is_file())
    return sorted(found, key=lambda p: p.as_posix())


def spdx_components(expression: str) -> list[str]:
    """The licences and exceptions an SPDX expression names, each once, in the order it first names
    them: its words but the operators and the parentheses, cargo's older `/` read as `OR`."""
    out: list[str] = []
    for word in re.split(r"[\s()/]+", expression):
        if word and word not in SPDX_OPERATORS and word not in out:
            out.append(word)
    return out


def without_extension(name: str) -> str:
    """A text's file name without the extension it is written with (`TEXT_EXTENSIONS`); a name
    with another stays whole, as `LICENSE-AGPL-3.0` does."""
    for extension in TEXT_EXTENSIONS:
        if name.lower().endswith(extension):
            return name[:-len(extension)]
    return name


def id_words(component: str) -> frozenset[str]:
    """The words of the name an SPDX identifier gives its licence or exception, in lower case,
    without a user-defined one's prefix and a GNU licence's version range (`SPDX_ID_PREFIXES`,
    `SPDX_ID_SUFFIXES`): `AGPL-3.0-only` is agpl and 3.0, `LicenseRef-X-Commercial` x and
    commercial."""
    name = component.rsplit(":", 1)[-1]
    for prefix in SPDX_ID_PREFIXES:
        name = name.removeprefix(prefix)
    for suffix in SPDX_ID_SUFFIXES:
        name = name.removesuffix(suffix)
    return frozenset(word for word in re.split(r"[-_]", name.lower()) if word)


def text_words(name: str) -> frozenset[str]:
    """The words a licence file's name adds to its base word (`LICENSE_FILE_RE`), in lower case and
    without its extension: `LICENSE-AGPL-3.0.md` is agpl and 3.0, `LICENSE.MIT` mit; none for a
    file of its base word alone (`LICENSE`, `COPYING.md`) and for one that is no licence file."""
    match = LICENSE_FILE_RE.match(name)
    rest = without_extension(match.group(2) or "") if match else ""
    return frozenset(word for word in re.split(r"[-_]", rest[1:].lower()) if word)


def names_component(text: pathlib.Path, component: str) -> bool:
    """Whether the licence text `text` (a path relative to the directory that holds it) is the text
    of `component`, a licence or exception of an SPDX expression: a REUSE text by the identifier it
    is named with (`LICENSES/<id>.txt`), any other by the words its name adds to its base word, each
    a word of the identifier's (`text_words`, `id_words`), as `LICENSE-APACHE` is the text of
    `Apache-2.0`."""
    if len(text.parts) == 2 and text.parts[0] in LICENSE_DIRS:
        return without_extension(text.name).lower() == component.lower()
    words = text_words(text.name) if len(text.parts) == 1 else frozenset()
    return bool(words) and words <= id_words(component)


def general_text(text: pathlib.Path) -> bool:
    """Whether a licence file at the root of a directory states no one licence: the licence in
    general (its base word alone, as `LICENSE`), or copyright or notices (`NOTICE_WORDS`)."""
    match = LICENSE_FILE_RE.match(text.name) if len(text.parts) == 1 else None
    return bool(match) and (not text_words(text.name) or match.group(1).lower() in NOTICE_WORDS)


def manifest_inheritance(text: str) -> tuple[frozenset[str], str | None]:
    """What a package's manifest (the text of its `Cargo.toml`) says of where its licence is stated:
    the keys of `LICENCE_KEYS` it takes from its workspace, as a dotted key, an inline table or a
    table of its own, and the path its `package.workspace` names the root of its workspace by, or
    None. Read by line, for these keys alone: the floor's python has no TOML reader, and
    `wz_config.read_decl_toml` refuses the shapes a package's manifest has."""
    table = ""
    inherited: set[str] = set()
    workspace: str | None = None
    for line in text.splitlines():
        header = MANIFEST_HEADER_RE.match(line)
        if header:
            table = re.sub(r"[\s\"']", "", header.group(1))
            continue
        if table == "package":
            key = INHERITED_KEY_RE.match(line)
            path = WORKSPACE_PATH_RE.match(line)
            if key:
                inherited.add(key.group(1))
            elif path:
                workspace = path.group(1)
        elif table.startswith("package.") and table[len("package."):] in LICENCE_KEYS \
                and INHERITED_TABLE_RE.match(line):
            inherited.add(table[len("package."):])
    return frozenset(inherited), workspace


def is_workspace_root(directory: pathlib.Path) -> bool:
    manifest = directory / "Cargo.toml"
    return manifest.is_file() and bool(WORKSPACE_TABLE_RE.search(
        manifest.read_text(encoding="utf-8", errors="replace")))


def workspace_root(pkg_dir: pathlib.Path, workspace: str | None) -> pathlib.Path | None:
    """The root of the workspace a package is part of, as cargo finds it: the directory its
    `package.workspace` names, or else the nearest from the package's own directory up whose
    manifest has a `[workspace]` table; None when that is no root of a workspace or there is none.
    Paths are joined and not resolved, so a checkout whose files are links stays itself."""
    if workspace is not None:
        named = pathlib.Path(os.path.normpath(pkg_dir / workspace))
        return named if is_workspace_root(named) else None
    here = pathlib.Path(os.path.normpath(pkg_dir.absolute()))
    return next((directory for directory in (here, *here.parents) if is_workspace_root(directory)), None)


def package_texts(pkg: dict) -> tuple[dict[pathlib.Path, pathlib.Path], list[str]]:
    """The texts a package of `cargo metadata` ships, each by the path it ships under in its
    directory of `licenses/` and the file it is copied from, and the problems that keep them from
    covering its licence. The texts are its own directory's (`license_texts`), and its
    `license-file`; when its manifest takes its licence from its workspace (`manifest_inheritance`),
    also the texts at the root of that workspace that name a licence or exception its expression
    names (`names_component`) or state no one licence (`general_text`), and every one its
    expression names must have a text, as a crate that states only its workspace's licence carries
    none of its own. A `license-file` that is not there, or that lies outside the package and the
    workspace it takes it from, is a problem, as is a path two different files would ship under."""
    label = f"{pkg['name']} {pkg['version']}"
    manifest = pathlib.Path(pkg["manifest_path"])
    pkg_dir = pathlib.Path(os.path.normpath(manifest.parent))
    inherited, workspace = manifest_inheritance(
        manifest.read_text(encoding="utf-8", errors="replace") if manifest.is_file() else "")
    root = workspace_root(pkg_dir, workspace) if inherited else None
    if inherited and root is None:
        return {}, [f"{label}: takes its {' and '.join(sorted(inherited))} from its workspace, and its "
                    f"manifest is part of no workspace"]
    texts: dict[pathlib.Path, pathlib.Path] = {}
    problems: list[str] = []

    def ship(rel: pathlib.Path, origin: pathlib.Path) -> None:
        held = texts.get(rel)
        if held is not None and held.read_bytes() != origin.read_bytes():
            problems.append(f"{label}: ships two different files as {rel.as_posix()}")
        texts.setdefault(rel, origin)

    for rel in license_texts(pkg_dir):
        ship(rel, pkg_dir / rel)
    license_file = pkg.get("license_file")
    if license_file:
        named = pathlib.Path(os.path.normpath(pkg_dir / license_file))
        holder = next((base for base in (pkg_dir, root if "license-file" in inherited else None)
                       if base is not None and named.is_relative_to(base)), None)
        if not named.is_file():
            problems.append(f"{label}: its license-file {license_file} is not there")
        elif holder is None:
            problems.append(f"{label}: its license-file {license_file} lies outside the package"
                            + (" and the workspace it takes it from" if "license-file" in inherited else ""))
        else:
            ship(named.relative_to(holder), named)
    expression = pkg.get("license")
    if root is not None and "license" in inherited and expression:
        components = spdx_components(expression)
        for rel in license_texts(root):
            if general_text(rel) or any(names_component(rel, component) for component in components):
                ship(rel, root / rel)
        missing = [component for component in components
                   if not any(names_component(rel, component) for rel in texts)]
        if missing:
            problems.append(f"{label}: takes its licence `{expression}` from its workspace, and no licence "
                            f"text there or in the package names " + ", ".join(f"`{c}`" for c in missing))
    return texts, problems


def core_crates(metadata: dict, root: pathlib.Path) -> frozenset[tuple[str, str]]:
    """The name and version of each crate of the core whose workspace `metadata` describes, `root`
    its tree: a member of the workspace, and a path package of the tree's `crates` that is none, as
    the package slot is (the root manifest's `exclude`: cargo puts no patch in the place of a
    member). The trees beside `crates` hold other makers' code (`vendor`, `third-party`), and a
    package's crate patched into the slot lies outside the tree, so each of those keeps its row."""
    crates = (root / "crates").resolve()
    members = set(metadata["workspace_members"])
    return frozenset(
        (p["name"], p["version"]) for p in metadata["packages"]
        if p["id"] in members
        or (p.get("source") is None and pathlib.Path(p["manifest_path"]).resolve().is_relative_to(crates)))


def notice_rows(ids: set[tuple[str, str]], metadata: dict, roots: tuple[pathlib.Path, ...],
                first_party: frozenset[tuple[str, str]] = frozenset()) -> tuple[list[dict], list[str]]:
    """One row per third-party package of `ids`, and the problems: a package the manifest list does
    not have or has twice, and one that names no licence. Packages of the workspace are the library
    itself and are left out, and so is a package of the core (`first_party`: the name and version
    of each member of the core's own workspace) that no registry gave, as a pinning repository's
    graph names the core's crates: the library is its maker's, under the licence the package
    carries."""
    members = set(metadata["workspace_members"])
    by_key: dict[tuple[str, str], list[dict]] = {}
    for pkg in metadata["packages"]:
        by_key.setdefault((pkg["name"], pkg["version"]), []).append(pkg)
    rows: list[dict] = []
    problems: list[str] = []
    for key in sorted(ids):
        found = by_key.get(key, [])
        if len(found) != 1:
            problems.append(f"{key[0]} {key[1]}: the dependency graph names it and the manifest list has "
                            f"{len(found)} package(s) of that name and version, not one")
            continue
        pkg = found[0]
        if pkg["id"] in members:
            continue
        if key in first_party and not str(pkg.get("source") or "").startswith(CRATES_IO_SOURCES):
            continue
        expression = pkg.get("license")
        license_file = pkg.get("license_file")
        if not expression and not license_file:
            problems.append(f"{key[0]} {key[1]}: names no licence (neither `license` nor `license-file`)")
            continue
        texts, more = package_texts(pkg)
        problems += more
        rows.append({
            "name": pkg["name"],
            "version": pkg["version"],
            "license": expression or f"see {license_file}",
            "source": source_of(pkg, roots),
            "texts": sorted(texts, key=lambda p: p.as_posix()),
            "origins": texts,
        })
    return rows, problems


def text_dir(row: dict) -> str:
    return f"licenses/{row['name']}-{row['version']}"


def cell(text: str) -> str:
    return text.replace("|", "\\|").replace("\n", " ")


def notice_table(rows: list[dict]) -> list[str]:
    out = ["| Package | Version | Licence | Source | Texts |", "|---|---|---|---|---|"]
    for row in rows:
        texts = (AGREEMENT_CELL.format(row["agreement"]) if "agreement" in row
                 else ", ".join(f"`{text_dir(row)}/{t.as_posix()}`" for t in row["texts"]) or "none shipped")
        out.append(f"| {cell(row['name'])} | {cell(row['version'])} | {cell(row['license'])} | "
                   f"{cell(row['source'])} | {texts} |")
    return out


def render_notices(built_as: str, target: str, linked: list[dict], compile_time: list[dict], rust: dict,
                   pico: dict, licensing: Licensing, libraries: tuple[str, ...] = (LIBRARY,),
                   crates: tuple[str, ...] = (CRATE,), named: ProductVersion | None = None,
                   ext_header: str = DEFAULT_EXT_HEADER) -> str:
    """THIRD-PARTY-NOTICES.md: what the libraries link and the texts that cover it, `built_as` the
    build whose features the graph is read with, in words (`resolve_build`'s `said`), each DLL
    named as packaged (`dll_file` of `named`) and wz's header by the name `ext_header` it has
    there. The libraries are named as `licensing` names them, under the licence it gives."""
    textless = [row for row in linked if not row["texts"] and "agreement" not in row]
    agreed = [row for row in linked + compile_time if "agreement" in row]
    one = len(libraries) == 1
    files = " and ".join(f"`{shipped_dll(where, lib, named)}`" for lib in libraries for where, _ in NOSTD_BUILDS)
    graphs = " and ".join(f"`{crate}`" for crate in crates)
    out = [
        "# Third-party notices",
        "",
        f"The {'library' if one else 'libraries'} of this package ({files}) {'is' if one else 'are'}",
        f"{licensing.notice_name}, under `{licensing.spdx_id}`: "
        + ", ".join(f"`{name}`" for name in licensing.names) + ".",
        f"{'It links' if one else 'They link'} the packages listed below, each under its own licence.",
        "",
        "This list is derived from the build, not written by hand: it is the normal-dependency graph of",
        f"{graphs} built with the features of {built_as} for `{target}` (`cargo tree`),",
        "each package joined with its manifest (`cargo metadata`) for its licence expression and its",
        "source. The texts are the licence, copyright and notice files each package ships, copied under",
        "`licenses/`; a package whose licence its workspace states ships the texts at the root of that",
        "workspace its expression names, with the general licence and notice files there; and",
        "a copy of a package carried in the library's source with a changed arm ships its",
        f"`{PATCH_NOTE}`, which says what changed.",
        "",
    ] + ([
        f"{len(agreed)} of the packages below {'is' if len(agreed) == 1 else 'are'} licensed to the maker of this "
        "package under a separate agreement, named in its row by its identifier, and "
        f"{'ships' if len(agreed) == 1 else 'ship'} no licence text",
        "here; each keeps its row, so the list is still the whole graph.",
        "",
    ] if agreed else []) + [
        f"## Linked packages ({len(linked)})",
        "",
    ] + notice_table(linked)
    if textless:
        out += [
            "",
            f"## Linked packages that ship no licence text ({len(textless)})",
            "",
            "Each of these states its licence by expression only; the package carries no file to copy.",
            "",
        ] + [f"- {row['name']} {row['version']}: {row['license']}" for row in textless]
    out += [
        "",
        f"## Compile-time only ({len(compile_time)})",
        "",
        "Procedural macros and what they depend on. They run while the library is compiled and are",
        "not linked into it; the code they generate is.",
        "",
    ] + notice_table(compile_time) + [
        "",
        "## The Rust standard library",
        "",
        f"The compiler links its standard library into the library: `{rust['release']}`. Its copyright",
        f"notice is `{rust['dir']}/{rust['notice']}`, with the licence texts it names beside it.",
        "",
        "## The zenoh-pico headers",
        "",
        f"The headers under `include/`, except `include/{ext_header}`, `include/{SPI_HEADER.name}` and "
        f"`include/{EXT_DIR.name}/`, are",
        "zenoh-pico's",
        f"(version {pico['version']}, commit {pico['commit']}), under Apache-2.0 OR EPL-2.0:",
        f"`{pico['dir']}/LICENSE` and `{pico['dir']}/NOTICE.md`. `include/zenoh-pico/config.h` is",
        "rendered from zenoh-pico's `config.h.in` for this library's build, and four are changed:",
        f"`include/{GENERIC_MACROS_HEADER.as_posix()}`, whose generic macros take in C every type its C++",
        f"overloads take, `include/{UNIX_TYPES_HEADER.as_posix()}`, which includes `<time.h>`, and",
        " and ".join(f"`include/{name.as_posix()}`" for name in ARM_GROUP_HEADERS) + ", which leave out the",
        f"declarations `config.h` turns off by `{THREAD_MACRO}`.",
        "",
    ]
    return "\n".join(out)


def file_rows(directory: pathlib.Path) -> list[dict]:
    """Every file of a package but its manifest, with its size and SHA-256, in path order."""
    out = []
    for path in sorted((p for p in directory.rglob("*") if p.is_file()), key=lambda p: p.relative_to(directory).as_posix()):
        rel = path.relative_to(directory).as_posix()
        if rel == MANIFEST:
            continue
        data = path.read_bytes()
        out.append({"path": rel, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()})
    return out


def render_json(doc: dict) -> str:
    return json.dumps(doc, indent=2, ensure_ascii=True) + "\n"


def shipped_dll(where: str, library: str, named: ProductVersion | None) -> str:
    """The path in a package of the DLL of `library`'s build `where` (`NOSTD_BUILDS`), under its
    file name of the version `named` (`dll_file`): the one place a package names its DLL's path,
    which every step that writes or reads one takes."""
    return f"{where}/bin/{dll_file(library, named)}"


def verify_findings(directory: pathlib.Path) -> list[str]:
    """What differs between a package directory and its manifest."""
    path = directory / MANIFEST
    if not path.is_file():
        return [f"no {MANIFEST} in {directory.name}"]
    try:
        manifest = json.loads(path.read_text(encoding="utf-8"))
        listed = {row["path"]: row for row in manifest["files"]}
    except (ValueError, KeyError, TypeError) as err:
        return [f"{MANIFEST} is not a package manifest: {err}"]
    if manifest.get("format") != FORMAT or manifest.get("format_version") != FORMAT_VERSION:
        return [f"{MANIFEST} is not of format {FORMAT} {FORMAT_VERSION}"]
    present = {row["path"]: row for row in file_rows(directory)}
    out = []
    if not isinstance(manifest.get("input_digest"), str) or not INPUT_DIGEST_RE.match(manifest["input_digest"]):
        out.append(f"{MANIFEST} states no digest of what its build read (input_digest), which the package "
                   f"is keyed by: {manifest.get('input_digest')!r}")
    for rel in sorted(listed.keys() - present.keys()):
        out.append(f"{rel}: the manifest names it and the package does not have it")
    for rel in sorted(present.keys() - listed.keys()):
        out.append(f"{rel}: in the package and not in the manifest")
    for rel in sorted(listed.keys() & present.keys()):
        want, have = listed[rel], present[rel]
        if (want.get("size"), want.get("sha256")) != (have["size"], have["sha256"]):
            out.append(f"{rel}: size {have['size']} sha256 {have['sha256']}, the manifest says "
                       f"size {want.get('size')} sha256 {want.get('sha256')}")
    return out


def statement_capability(statement: object, cid: str) -> bool:
    """Whether a build statement (`wz_config.conformance_statement`) states the capability `cid`
    supported: its one `capabilities` row of that id. A statement lists every capability of its
    ABI, the off ones too, so one with no such row, with it twice, or with a support that is not
    true or false is refused rather than read as off."""
    rows = statement.get("capabilities") if isinstance(statement, dict) else None
    found = ([row.get("supported") for row in rows if isinstance(row, dict) and row.get("id") == cid]
             if isinstance(rows, list) else [])
    if len(found) != 1:
        raise Refusal(f"the build statement states the {cid} capability {len(found)} times, not once")
    if not isinstance(found[0], bool):
        raise Refusal(f"the build statement states the {cid} capability as {found[0]!r}, not true or false")
    return found[0]


def statement_multi_threaded(statement: object) -> bool:
    """Whether a build statement states zenoh-pico's multi-threaded arm. Every layout switch of
    the pico ABI is a capability (`wz_config.arm_switches`), so the arm is the statement's
    `THREAD_SWITCH` capability row (`statement_capability`) and its `arm` list is empty."""
    return statement_capability(statement, THREAD_SWITCH)


def fixed_files_of(statement: object) -> list[FixedFile]:
    """The files of `FIXED_FILES` a package of the build of `statement` carries: those whose
    capability the statement states the build has (`statement_capability`), every one of them where
    it is None, as `--check` stages every text a package may carry. The one judgement of whether a
    package carries a document, what its notes list and whether its check program reads it."""
    return [fixed for fixed in FIXED_FILES if statement is None or statement_capability(statement, fixed.capability)]


def fixed_file_findings(directory: pathlib.Path, statement: object) -> list[str]:
    """The files of `FIXED_FILES` the package `directory` carries and the build of `statement` has
    no door to read, and those it does not carry that the build reads (`fixed_files_of`)."""
    try:
        carried = fixed_files_of(statement)
    except Refusal as err:
        return [str(err)]
    out = []
    for fixed in FIXED_FILES:
        present = (directory / fixed.rel).is_file()
        if fixed in carried and not present:
            out.append(f"no {fixed.rel}, which a program of this build reads through its {fixed.capability} "
                       "capability")
        elif fixed not in carried and present:
            out.append(f"{fixed.rel} is read through the {fixed.capability} capability, which the build statement "
                       "states the build lacks: a package of this build does not carry it")
    return out


def thread_arm_findings(statement: object, header: str, exports: dict[str, list[str]]) -> list[str]:
    """What keeps a package from being, in every file a program reads, the threading arm its build
    statement states (`statement_multi_threaded`): its config.h defines `THREAD_MACRO` once, as the
    statement says, and each DLL (`exports`: its path in the package to the names it exports)
    exports the door of that arm and not the other's (`THREAD_EXPORTS`)."""
    try:
        multi = statement_multi_threaded(statement)
    except Refusal as err:
        return [str(err)]
    word = THREAD_WORDS[multi]
    findings = []
    defined = capi_headers.THREAD_DEFINE.findall(header)
    if len(defined) != 1:
        findings.append(f"its config.h defines {THREAD_MACRO} {len(defined)} times, not once")
    elif (defined[0] != "0") != multi:
        findings.append(f"its config.h defines {THREAD_MACRO} {defined[0]}, and its build statement states "
                        f"the {word} arm")
    if not exports:
        findings.append("it carries no DLL whose exports say its arm")
    for path, names in sorted(exports.items()):
        if THREAD_EXPORTS[multi] not in names:
            findings.append(f"{path} does not export {THREAD_EXPORTS[multi]}, the door of the {word} arm "
                            "its build statement states")
        if THREAD_EXPORTS[not multi] in names:
            findings.append(f"{path} exports {THREAD_EXPORTS[not multi]}, the door of the "
                            f"{THREAD_WORDS[not multi]} arm, and its build statement states the {word} arm")
    return findings


def package_own_words(libraries: tuple[str, ...], header: str, crate: str,
                      licence: tuple[str, ...]) -> tuple[str, ...]:
    """The words of a package that the core-name rule would read as the core's and are the
    package's own: the names its maker gives it (its libraries, the package's name its first
    library begins, its header and the crate that built it) and the words of the licence it carries.
    An empty word is none."""
    return tuple(word for word in (*libraries, package_stem(libraries[0]), header, crate, *licence) if word)


def package_core_name_findings(directory: pathlib.Path, manifest: dict) -> list[str]:
    """The core's names in the package `directory` (`shipped_names.core_name_path_findings`): in its
    own name and in every file it has, the file's path included, a library's exports, imports and
    strings alike. Only the words its manifest states as the package's own are no finding: the names
    its maker gives it (its libraries, the package's name its first library begins, its header and
    the crate that built it) and the licence it carries (`licence`), whose files are read for their
    names alone. A manifest that states no licence is a finding."""
    licence = manifest.get("licence")
    words = ("notice_name", "spdx_id", "copyright")
    if (not isinstance(licence, dict) or not all(isinstance(licence.get(word), str) for word in words)
            or not isinstance(licence.get("files"), list)
            or not all(isinstance(name, str) for name in licence["files"])):
        return ["the manifest states no licence the package carries (`licence`)"]
    try:
        libraries = manifest_libraries(manifest)
        header = manifest_ext_header(manifest)
    except Refusal as err:
        return [str(err)]
    stated = manifest.get("crate")
    crate = stated.get("name") if isinstance(stated, dict) else None
    own = package_own_words(libraries, header, crate if isinstance(crate, str) else "",
                            tuple(licence[word] for word in words))
    found = [f"the package's name: {shipped_names.CORE_NAME_KIND}: {name!r}"
             for name in shipped_names.core_names(directory.name, own)]
    return found + shipped_names.core_name_path_findings(directory, own, directory, licence["files"])


def package_statement(directory: pathlib.Path, manifest: dict) -> dict:
    """The build statement of the package extracted to `directory` (`STATEMENT`), as every reader
    of a package's build takes it. The manifest `manifest` does not hold the statement: it names it
    by its digest (`statement_digest`), so a statement whose digest is not the one the manifest
    names is of another build and is refused, as are a package with no statement, one that is no
    JSON document and a manifest that names no digest."""
    path = directory / STATEMENT
    if not path.is_file():
        raise Refusal(f"no {STATEMENT}, its build statement")
    try:
        statement = json.loads(path.read_text(encoding="utf-8"))
    except ValueError as err:
        raise Refusal(f"its {STATEMENT} is no JSON document: {err}") from None
    named = manifest.get("statement_digest")
    if not isinstance(named, str) or not named:
        raise Refusal(f"its {MANIFEST} names no statement_digest, by which its {STATEMENT} is its build's")
    digest = statement.get("digest") if isinstance(statement, dict) else None
    if digest != named:
        raise Refusal(f"its {STATEMENT} states the digest {digest}, and its {MANIFEST} names the statement "
                      f"{named} (statement_digest): the statement is not of the build the manifest states")
    return statement


def package_findings(directory: pathlib.Path, grants: Grants | None = None) -> list[str]:
    """What keeps a package directory from being the package its manifest says: each file as the
    manifest lists it (`verify_findings`), then its build statement the one its manifest names
    (`package_statement`), then one threading arm in that statement, its
    config.h and the exports of each build's first library (`thread_arm_findings`), since a
    library of either arm has one file name, an example of a capability the build lacks
    (`example_findings`) or of a function its `config.h` has off (`config_off_findings`), a
    configuration document of a capability the build lacks or one missing of a capability it has
    (`fixed_file_findings`), a file its notes name that it does not carry (`reference_findings`), the core's names in what it carries
    (`package_core_name_findings`), a library of a build no package carries
    (`unshipped_library_findings`) or one built instrumented (`instrumented_findings`), and its licence grants as its build judged them, against
    `grants` when given (`grant_findings`)."""
    findings = verify_findings(directory)
    if findings:
        return findings
    try:
        manifest = json.loads((directory / MANIFEST).read_text(encoding="utf-8"))
        libraries = manifest_libraries(manifest)
        named = manifest_named(manifest)
    except Refusal as err:
        return [str(err)]
    library = libraries[0]
    statement_path = directory / STATEMENT
    header_path = directory / "include" / "zenoh-pico" / "config.h"
    dlls = {shipped_dll(where, library, named): directory / shipped_dll(where, library, named)
            for where, _ in NOSTD_BUILDS}
    missing = [rel.relative_to(directory).as_posix() for rel in (statement_path, header_path)
               if not rel.is_file()]
    missing += [rel for rel, path in dlls.items() if not path.is_file()]
    if missing:
        return [f"no {rel}, from which its threading arm is read" for rel in missing]
    try:
        statement = package_statement(directory, manifest)
    except Refusal as err:
        return [str(err)]
    try:
        exports = {rel: pe_exports(path.read_bytes()) for rel, path in dlls.items()}
        instrumented = [f"{rel} {finding}" for rel, path in dlls.items()
                        for finding in instrumented_findings(path.read_bytes())]
    except (ValueError, Refusal) as err:
        return [f"its threading arm cannot be read: {err}"]
    return (thread_arm_findings(statement, header_path.read_text(encoding="utf-8"), exports)
            + example_findings(directory, statement)
            + fixed_file_findings(directory, statement)
            + config_off_findings(directory)
            + reference_findings(directory)
            + grant_findings(directory, manifest, grants)
            + package_core_name_findings(directory, manifest)
            + unshipped_library_findings([path.relative_to(directory).as_posix()
                                          for path in directory.rglob("*") if path.is_file()],
                                         libraries, named)
            + instrumented)


def unshipped_library_findings(files: list[str], libraries: tuple[str, ...] | list[str],
                               named: ProductVersion | None) -> list[str]:
    """The DLLs and import libraries among a package's `files` (paths in it) that are no file of
    the builds a package carries (`NOSTD_BUILDS`): each library of `libraries` carries its DLL
    (`shipped_dll` of `named`) and its import library in each of them, and nothing else does.
    A package that carries a debug build's library, or a library under another name, is the
    package of no build this script makes."""
    shipped = {rel for where, _ in NOSTD_BUILDS for library in libraries
               for rel in (shipped_dll(where, library, named), f"{where}/lib/{library}.lib")}
    return [f"{rel}: a library of no build a package carries ({', '.join(where for where, _ in NOSTD_BUILDS)})"
            for rel in sorted(files) if rel.lower().endswith((".dll", ".lib")) and rel not in shipped]


def zip_time(epoch: int) -> tuple[int, int, int, int, int, int]:
    t = time.gmtime(max(epoch, ZIP_EPOCH_FLOOR))
    return (t.tm_year, t.tm_mon, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec - t.tm_sec % 2)


def write_zip(directory: pathlib.Path, out: pathlib.Path, epoch: int) -> None:
    """The package directory as a zip under its own name, the same bytes for the same tree."""
    stamp = zip_time(epoch)
    files = sorted((p for p in directory.rglob("*") if p.is_file()), key=lambda p: p.relative_to(directory).as_posix())
    with zipfile.ZipFile(out, "w") as archive:
        for path in files:
            info = zipfile.ZipInfo(f"{directory.name}/{path.relative_to(directory).as_posix()}", date_time=stamp)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 0
            info.external_attr = 0o644 << 16
            archive.writestr(info, path.read_bytes(), compresslevel=9)


def extracts_under(root: pathlib.Path, member: str) -> bool:
    """Whether an archive member lands under `root`: the member's path, joined to the root and
    resolved, is relative to the resolved root. A `..` that climbs out, an absolute name and a
    Windows drive name each resolve elsewhere, on either host's path rules."""
    base = root.resolve()
    try:
        (base / member).resolve().relative_to(base)
    except ValueError:
        return False
    return True


def extract_zip(archive: pathlib.Path, into: pathlib.Path) -> pathlib.Path:
    """Extract a package zip and return its one top directory; a zip of anything else is refused."""
    with zipfile.ZipFile(archive) as z:
        names = z.namelist()
        tops = {name.split("/", 1)[0] for name in names}
        if len(tops) != 1 or not all(extracts_under(into, name) for name in names):
            raise Refusal(f"{archive.name} is not one package directory")
        z.extractall(into)
    return into / tops.pop()


def artifact_files(report: str, target_name: str) -> list[str]:
    """The files cargo reports for the library target `target_name` (`compiler-artifact`)."""
    out: list[str] = []
    for line in report.splitlines():
        if not line.startswith("{"):
            continue
        msg = json.loads(line)
        target = msg.get("target") or {}
        if msg.get("reason") == "compiler-artifact" and target.get("name") == target_name and "cdylib" in target.get("kind", []):
            out = list(msg.get("filenames", []))
    return out


# The names zenoh-pico's CMake gives its `configure_file` of `include/zenoh-pico.h.in`, each read
# off `version.txt` (`vendor/zenoh-pico/CMakeLists.txt` @ `set(ZENOH_PICO_MAJOR`).
PICO_VERSION_NAMES = ("ZENOH_PICO", "ZENOH_PICO_MAJOR", "ZENOH_PICO_MINOR", "ZENOH_PICO_PATCH", "ZENOH_PICO_TWEAK")
PICO_VERSION_RE = re.compile(r"(\d+)\.(\d+)\.(\d+)(?:\.(\d+))?")
PICO_NAME_RE = re.compile(r"@([A-Za-z0-9_]+)@")


def pico_version_header(template: str, version: str) -> str:
    """`zenoh-pico.h` as zenoh-pico's CMake writes it from `template` (its `zenoh-pico.h.in`)
    with `@ONLY`: each `@NAME@` the version of `version.txt`, the whole, its major, minor and
    patch, and its tweak or 0 where it has none. The header is written before CMake reads the build
    type, so the patch is `version.txt`'s in every build. A version of another shape, or a name the
    template holds that CMake does not set there, is refused: either would package a header CMake
    would not write."""
    shape = PICO_VERSION_RE.fullmatch(version)
    if shape is None:
        raise Refusal(f"zenoh-pico's version.txt states {version!r}, not MAJOR.MINOR.PATCH[.TWEAK]")
    major, minor, patch, tweak = shape.groups()
    values = dict(zip(PICO_VERSION_NAMES, (version, major, minor, patch, tweak or "0")))

    def value(match: re.Match) -> str:
        if match.group(1) not in values:
            raise Refusal(f"zenoh-pico.h.in names @{match.group(1)}@, which its CMake does not set")
        return values[match.group(1)]

    return PICO_NAME_RE.sub(value, template)


# The generic macros of zenoh-pico's header, which a C program reads as a `_Generic` over the types it
# lists and a C++ one as the overloads of a function by the same name.
GENERIC_MACROS_HEADER = pathlib.PurePath("zenoh-pico", "api", "macros.h")
GENERIC_OPEN_RE = re.compile(r"^#define (z_\w+)\([^)]*\)[ \\\n]*_Generic\(\(\w+\),[ ]*(?:\\\n)?", re.MULTILINE)
GENERIC_ARM_RE = re.compile(r"((?:const )?\w+)\s*(\*?)\s*:\s*(\w+)")
GENERIC_SHARED_RE = re.compile(r"^#define (_Z_GENERIC_\w+) \\\n((?:.*\\\n)*.*)\n", re.MULTILINE)
OVERLOAD_RE = re.compile(
    r"^inline [\w\s*]*?\b(z_\w+)\(((?:const )?\w+)\s*([&*])\s*\w+[^(){}]*\)\s*\{\s*(?:return )?(\w+)\(", re.MULTILINE)
CHANGED_NOTICE = ("// Changed in this copy: in C, a generic macro below takes every type its C++ overloads take. Each\n"
                  "// arm added or named again stands first in its macro.\n\n")


@dataclass(frozen=True)
class GenericUse:
    """One type a generic macro of zenoh-pico's takes in C++: the macro, the type of its argument as
    `_Generic` names it, and the function the overload calls."""
    macro: str
    type: str
    function: str
    conditional: bool = False


def generic_uses(text: str) -> list[GenericUse]:
    """The uses the C++ half of zenoh-pico's `macros.h` declares of the macros its C half spells with
    `_Generic`, in order, each with whether it stands under a condition of the preprocessor."""
    c_half, found, cpp_half = text.partition("\n#else  // __cplusplus\n")
    macros = {m.group(1) for m in GENERIC_OPEN_RE.finditer(c_half)}
    if not found or not macros:
        raise Refusal("zenoh-pico's macros.h has no C half of _Generic macros before its C++ one")
    uses = []
    for m in OVERLOAD_RE.finditer(cpp_half):
        macro, ty, by, function = m.groups()
        if macro in macros:
            before = cpp_half[:m.start()]
            conditional = len(re.findall(r"^#if", before, re.MULTILINE)) > len(re.findall(r"^#endif", before, re.MULTILINE))
            uses.append(GenericUse(macro, ty.removeprefix("const ") if by == "&" else f"{ty}*", function, conditional))
    return uses


def complete_generic_arms(text: str) -> str:
    """zenoh-pico's `macros.h` with every C macro taking the types its C++ overloads take: a type no arm
    of the macro names gets one, first in the macro, and an arm that gives the overload's function to
    another type leaves it to that one. A program in C could otherwise not loan an encoding mutably, nor
    use `z_take_from_loaned` at all, one of whose arms names no type. The text unchanged where nothing is
    missing, and a type taken under a condition alone refused, since the arms here stand under none."""
    shared = {m.group(1): m.group(2) for m in GENERIC_SHARED_RE.finditer(text)}
    uses, changed = generic_uses(text), False
    for opened in reversed(list(GENERIC_OPEN_RE.finditer(text.partition("\n#else  // __cplusplus\n")[0]))):
        end = text.index("\n\n", opened.end())
        body = text[opened.end():end]
        spelled = "\n".join([body] + [arms for name, arms in shared.items() if name in body])
        arms = {f"{ty}{star}": function for ty, star, function in GENERIC_ARM_RE.findall(spelled)}
        missing = [use for use in uses if use.macro == opened.group(1) and use.type not in arms]
        if not missing:
            continue
        gated = [use.type for use in missing if use.conditional]
        if gated:
            raise Refusal(f"zenoh-pico's C++ overloads of {opened.group(1)} take {', '.join(gated)} under a condition "
                          "its C macro does not state, so an arm for it here would name what a build may not declare")
        for use in missing:
            body = re.sub(rf"^.*:\s*{use.function}\b\s*,?[ ]*\\\n", "", body, flags=re.MULTILINE)
        # The arm before the shared ones closes the list: a comma its successor took with it goes.
        body = re.sub(r",(\s*\\\n\s*(?:_Z_GENERIC_\w+\s*\\\n\s*)?\))", r" \1", body)
        added = "".join(f"                  {use.type} : {use.function}, \\\n" for use in missing)
        text, changed = text[:opened.end()] + added + body + text[end:], True
    return text.replace("#ifndef ZENOH_PICO_API_MACROS_H\n", CHANGED_NOTICE + "#ifndef ZENOH_PICO_API_MACROS_H\n", 1) \
        if changed else text


# zenoh-pico's types over a Unix system, whose clock is that system's `struct timespec`.
UNIX_TYPES_HEADER = pathlib.PurePath("zenoh-pico", "system", "platform", "unix.h")
UNIX_CLOCK_INCLUDE = "#include <sys/time.h>\n"
CLOCK_NOTICE = ("// Changed in this copy: it includes <time.h>, which defines the type of its clock in ISO C.\n\n")


def complete_clock_type(text: str) -> str:
    """zenoh-pico's `unix.h` with `<time.h>` included, which defines the `struct timespec` its clock is.
    The header includes `<sys/time.h>` alone, whose glibc copy defines that type under the compiler's
    extensions only, and the multi-threaded arm has it of `<pthread.h>`: a program of the single-threaded
    arm compiled as ISO C would otherwise read a clock of no size. The text unchanged where it includes
    it already; one with no place for it refused, since a pin that moved the include may have moved the
    clock."""
    if "#include <time.h>\n" in text:
        return text
    guard = "#ifndef ZENOH_PICO_SYSTEM_UNIX_TYPES_H\n"
    if text.count(UNIX_CLOCK_INCLUDE) != 1 or text.count(guard) != 1:
        raise Refusal("zenoh-pico's unix.h does not include <sys/time.h> once under its guard")
    return text.replace(UNIX_CLOCK_INCLUDE, UNIX_CLOCK_INCLUDE + "#include <time.h>\n").replace(guard, CLOCK_NOTICE + guard)


# zenoh-pico's headers of the calls and the types one threading arm alone has, each in a group of its
# own under the switch, and the condition of such a group: the switch at a value, alone or beside the
# macro of zenoh-pico's documentation build, which no build of a program defines.
ARM_GROUP_HEADERS = (pathlib.PurePath("zenoh-pico", "api", "primitives.h"), pathlib.PurePath("zenoh-pico", "api", "types.h"))
ARM_GROUP_RE = re.compile(rf"[ \t]*#[ \t]*if[ \t]+{THREAD_MACRO}[ \t]*==[ \t]*([01])"
                          r"(?:[ \t]*\|\|[ \t]*defined\(SPHINX_DOCS\))?\s*")
ARM_GROUP_GUARD_RE = re.compile(r"^#ifndef \w+(\r?\n)", re.MULTILINE)
ARM_GROUP_NOTICE = ("// Changed in this copy: the declarations zenoh-pico/config.h turns off by\n"
                    f"// {THREAD_MACRO} are left out.\n\n")


def one_arm_groups(text: str, multi: bool, shown: str) -> str:
    """The text of zenoh-pico's header `shown` as a package of the threading arm `multi` holds it: without
    each group of lines, its `#if` to its `#endif`, under the switch at the other arm's value alone
    (`ARM_GROUP_RE`), which no program of the package compiles. A group of this arm keeps its
    condition, and a condition that asks another switch too is left as it is. The text unchanged where
    it holds no group of the other arm; such a group with an `#else`, whose lines this arm needs, and
    one that does not end are refused."""
    kept: list[str] = []
    dropped, depth = False, 0
    for line in text.splitlines(keepends=True):
        asked = re.match(r"[ \t]*#[ \t]*(if|elif|else|endif)", line)
        word = asked.group(1) if asked else ""
        group = None if depth else ARM_GROUP_RE.fullmatch(line)
        if depth:
            if depth == 1 and word in ("elif", "else"):
                raise Refusal(f"zenoh-pico's {shown} has an #{word} in a group of the other threading arm, whose lines "
                              "a package of this one needs")
            depth += {"if": 1, "endif": -1}.get(word, 0)
        elif group is not None and (group.group(1) == "1") != multi:
            dropped, depth = True, 1
        else:
            kept.append(line)
    if depth:
        raise Refusal(f"zenoh-pico's {shown} has a group of the other threading arm that does not end")
    if not dropped:
        return text
    # The notice ends its lines as the header does: a checkout on Windows ends them with a carriage return too.
    out, guards = ARM_GROUP_GUARD_RE.subn(lambda guard: ARM_GROUP_NOTICE.replace("\n", guard.group(1)) + guard.group(),
                                          "".join(kept), count=1)
    if not guards:
        raise Refusal(f"zenoh-pico's {shown} has no guard to say above that this copy is changed")
    return out


def generic_uses_program(text: str) -> str:
    """A program that hands each macro each type it takes in C++ (`generic_uses`), which a C compiler
    accepts only of a header whose C macros take them too."""
    second = {"z_take": "NULL", "z_clone": "NULL", "z_take_from_loaned": "NULL", "z_recv": "NULL", "z_try_recv": "NULL",
              "z_call": "NULL"}
    lines = ['#include "zenoh-pico.h"', ""]
    for n, use in enumerate(generic_uses(text)):
        by_value = not use.type.endswith("*")
        rest = f", {second[use.macro]}" if use.macro in second else ""
        ty = use.type.rstrip("*")
        lines.append(f"void use{n}({ty} *x);")
        lines.append(f"void use{n}({ty} *x) {{ (void){use.macro}({'*x' if by_value else 'x'}{rest}); }}"
                     if use.macro not in ("z_drop", "z_internal_null", "z_call")
                     else f"void use{n}({ty} *x) {{ {use.macro}({'*x' if by_value else 'x'}{rest}); }}")
    return "\n".join(lines) + "\n"


def stage_pico_headers(tree: pathlib.Path, include: pathlib.Path, multi: bool) -> None:
    """zenoh-pico's headers as its CMake `install` lays them out (`vendor/zenoh-pico/CMakeLists.txt`
    @ `install(DIRECTORY ${CMAKE_CURRENT_SOURCE_DIR}/include/zenoh-pico`), written under
    `include` from the source `tree`: `zenoh-pico.h` rendered from its template
    (`pico_version_header`) and every file under `include/zenoh-pico` but `config.h`, which the
    install leaves out and the package writes for its own build; a header with a byte outside ASCII
    is given the byte order mark (`cl_read_alike`), its bytes kept, the generic macros take in C
    what they take in C++ (`complete_generic_arms`), the clock of a Unix system is a whole type in
    ISO C (`complete_clock_type`), and the calls and types the threading arm `multi` has not are left
    out (`one_arm_groups`). Made from the source and not by
    building zenoh-pico: the headers are text the build only copies, and the build of the bindings
    beside it needs a C parser (libclang) a host that packages the DLL has no other use for."""
    source = tree / "include"
    template = source / "zenoh-pico.h.in"
    if not template.is_file() or not (tree / "version.txt").is_file():
        raise Refusal(f"{tree.name} has no include/zenoh-pico.h.in or version.txt: is the submodule checked out?")
    version = (tree / "version.txt").read_text(encoding="utf-8").strip()
    header = pico_version_header(template.read_text(encoding="utf-8"), version)
    include.mkdir(parents=True, exist_ok=True)
    (include / "zenoh-pico.h").write_bytes(cl_read_alike(header.encode("utf-8")))
    for src in sorted(p for p in (source / "zenoh-pico").rglob("*") if p.is_file()):
        rel = src.relative_to(source)
        if rel != pathlib.PurePath("zenoh-pico", "config.h"):
            (copy_header if src.suffix == ".h" else copy)(src, include / rel)
    for name, completed in ((GENERIC_MACROS_HEADER, complete_generic_arms), (UNIX_TYPES_HEADER, complete_clock_type)):
        if (include / name).is_file():
            (include / name).write_bytes(completed((include / name).read_text(encoding="utf-8")).encode("utf-8"))
    for name in ARM_GROUP_HEADERS:
        if (include / name).is_file():
            text = (include / name).read_bytes().decode("utf-8")
            (include / name).write_bytes(one_arm_groups(text, multi, name.as_posix()).encode("utf-8"))


def pick(files: list[str], suffix: str) -> pathlib.Path | None:
    hits = [pathlib.Path(f) for f in files if f.lower().endswith(suffix)]
    return hits[0] if len(hits) == 1 else None


# A passage of the package's usage or release notes that speaks of one threading arm stands between
# `<!-- arm: multi-threaded -->` (or `single-threaded`) and `<!-- arm: end -->`, each a line of its
# own: a package keeps the passages of its library's arm and drops the other's (`arm_text`), so the
# notes of each package say what its own library does.
ARM_BLOCK_RE = re.compile(r"^<!-- arm: (?!end -->)([a-z-]+) -->\n(.*?)^<!-- arm: end -->\n", re.S | re.M)


def arm_text(text: str, multi: bool) -> str:
    """`text` with the passages of the threading arm `multi` names kept, without their markers, and
    those of the other arm dropped (`ARM_BLOCK_RE`). A passage of no arm, and a marker left over,
    are refused."""
    def kept(match: re.Match) -> str:
        if match.group(1) not in THREAD_WORDS.values():
            raise Refusal(f"`{match.group(1)}` is no threading arm ({', '.join(THREAD_WORDS.values())})")
        return match.group(2) if match.group(1) == THREAD_WORDS[multi] else ""
    out = ARM_BLOCK_RE.sub(kept, text)
    if "<!-- arm:" in out:
        raise Refusal("a passage of the notes is opened or closed for an arm without its other marker")
    return out


# A passage of the release notes that only the build can write, from its statement: `<!-- build:
# <part> -->` on a line of its own in the written part, which `release_notes` replaces with that
# part's lines (`written_with_build`), so no sentence of the notes says what a build carries, how
# its check program ran or what it is limited by unless the build's statement says so.
BUILD_MARK_RE = re.compile(r"^<!-- build: ([a-z]+) -->\n", re.M)
BUILD_PARTS = ("carries", "examples", "checked", "limits")
# A pointer at a section of another document (a document by its file name, or the manual, then a
# quoted section): the notes of a package say what they say themselves, so they read whole in a
# package whose maker adds other documents than the usage notes (`foreign_section_findings`).
FOREIGN_SECTION_RE = re.compile(r"(?:`[^`\s]+\.md`|\bmanual(?:'s)?)[,:]?\s+\"[^\"]+\"")
# The capabilities the notes of a build read to say how its sessions find their peers.
GOSSIP_CAPABILITY = "gossip"
SCOUT_CAPABILITY = "scout"
# The group batch a session states in a multicast group's Join, and the transport and the door by
# which a config states another: what the notes of a build say of joining a group (`group_batch_line`).
GROUP_BATCH_LIMIT = "PICO_MULTICAST_BATCH_BYTES"
GROUP_TRANSPORT = "multicast-transport"
LIMITS_DOOR = "config-limits"
LIMITS_KEY = "ZEXT_CONFIG_LIMITS_KEY"
# How the sessions of each threading arm are stepped, the first limit the notes of a build state.
THREAD_LIMITS = {
    True: "- Sessions are stepped by their read task, as in zenoh-pico's multi-threaded arm.",
    False: ("- Sessions are stepped by the program, as in zenoh-pico's "
            "single-threaded arm: `zp_read`, `zp_send_keep_alive` and `zp_spin_once` on the program's own "
            "thread, every callback inside those calls, and no thread the library starts."),
}
# A C source as the compiler reads its names: its comments and its literals blanked, so a door named
# in prose or in a printed message is no call (`c_lines`).
C_NOISE_RE = re.compile(r"/\*.*?\*/|//[^\n]*|\"(?:\\.|[^\"\\\n])*\"|'(?:\\.|[^'\\\n])*'", re.S)
# A door of zenoh-pico's API or of the library's own, named before `(`: its call or its declaration.
DOOR_CALL_RE = re.compile(r"\b((?:zext|zp|z)_[A-Za-z0-9_]+)\s*\(")
# The feature macros a condition reads: zenoh-pico's `Z_FEATURE_*` switches and the library's own
# `ZEXT_FEATURE_*` macros, as the package's `config.h` defines them.
FEATURE_MACRO_RE = re.compile(r"\b(?:ZEXT_FEATURE|Z_FEATURE)_[A-Z0-9_]+\b")
CONDITION_RE = re.compile(r"^\s*#\s*(if|ifdef|ifndef|elif|else|endif)\b(.*)$")
# A condition that holds where a macro is 0 or undefined: the side it opens needs no switch on.
OFF_SIDE_RE = re.compile(r"==\s*0\b|!\s*defined")


def c_lines(text: str) -> list[str]:
    """The lines of the C source `text` with its comments and literals blanked and each line a
    backslash continues joined to the next (`C_NOISE_RE`)."""
    blanked = C_NOISE_RE.sub(lambda match: re.sub(r"[^\n]", " ", match.group(0)), text)
    return blanked.replace("\\\n", " ").split("\n")


def conditioned_doors(text: str) -> list[tuple[str, frozenset[str], frozenset[str]]]:
    """Each door the C source `text` names, with the feature macros the conditions it stands under
    need on (the side of an `#if` that holds where they are on; an `#else`, an `#ifndef` and a
    side that holds where one is 0 need none) and every feature macro those conditions read."""
    frames: list[tuple[frozenset[str], frozenset[str]]] = []
    out: list[tuple[str, frozenset[str], frozenset[str]]] = []
    for line in c_lines(text):
        found = CONDITION_RE.match(line)
        if found:
            word, condition = found.groups()
            read = frozenset(FEATURE_MACRO_RE.findall(condition))
            on = frozenset() if word == "ifndef" or OFF_SIDE_RE.search(condition) else read
            if word in ("if", "ifdef", "ifndef"):
                frames.append((on, read))
            elif word == "elif" and frames:
                frames[-1] = (on, frames[-1][1] | read)
            elif word == "else" and frames:
                frames[-1] = (frozenset(), frames[-1][1])
            elif word == "endif" and frames:
                frames.pop()
            continue
        if line.lstrip().startswith("#"):
            continue
        needs = frozenset().union(*(frame[0] for frame in frames))
        reads = frozenset().union(*(frame[1] for frame in frames))
        out.extend((name, needs, reads) for name in DOOR_CALL_RE.findall(line))
    return out


def header_needs(headers: list[pathlib.Path]) -> dict[str, frozenset[str]]:
    """The feature macros each door `headers` declare needs on: those that every place a header
    names it stands under, so a door one header declares with no condition needs none."""
    needs: dict[str, frozenset[str]] = {}
    for path in headers:
        for name, on, _reads in conditioned_doors(path.read_text(encoding="utf-8")):
            needs[name] = needs[name] & on if name in needs else on
    return needs


@functools.lru_cache(maxsize=1)
def shipped_door_needs() -> dict[str, frozenset[str]]:
    """`header_needs` of the headers a package carries: wz's own and zenoh-pico's (`stage_source_texts`)."""
    pico = sorted((PICO_TREE / "include").rglob("*.h")) if (PICO_TREE / "include").is_dir() else []
    return header_needs([EXT_HEADER, SPI_HEADER, *sorted(EXT_DIR.glob("*.h")), *pico])


@functools.lru_cache(maxsize=1)
def declaration() -> dict:
    """This tree's declaration, read once: what the notes of a build read beside its statement, the
    opening of a limit and which capability a macro of the headers states."""
    return wz_config.load_decl()


def own_door_capabilities(decl: dict) -> frozenset[str]:
    """The pico capabilities whose `ZEXT_FEATURE_*` macro a door of the package headers is declared
    under (`shipped_door_needs`): the library's own capabilities a program calls functions of."""
    by_macro = {wz_config.wz_feature_macro(cid): cid for cid, cap in decl["caps"].items() if "pico" in cap["abis"]}
    return frozenset(by_macro[macro] for needs in shipped_door_needs().values() for macro in needs
                     if macro in by_macro)


def statement_rows(statement: dict) -> list[tuple[str, bool]]:
    """Every capability a build statement states, in its order, with whether the build has it."""
    return [(row["id"], row["supported"] is True) for row in statement["capabilities"]]


def capability_list(ids: list[str]) -> str:
    return ", ".join(f"`{cid}`" for cid in ids)


def carries_lines(statement: dict, decl: dict) -> list[str]:
    """What the notes of a build say it carries of zenoh-pico's API and of the library's own
    functions: its threading arm, and the library's own capabilities it has and has not, as its
    statement states them."""
    rows = statement_rows(statement)
    own = own_door_capabilities(decl)
    has = [cid for cid, on in rows if on and cid in own]
    lacks = [cid for cid, on in rows if not on and cid in own]
    out = [f"- zenoh-pico's API as zenoh-pico's own headers declare it, for this library's build: the "
           f"{THREAD_WORDS[statement_multi_threaded(statement)]} arm and the capabilities \"This build\" "
           f"names; `{STATEMENT}` states every capability with whether the build has it."]
    if has:
        out.append(f"- The library's own functions (`zext_*`, `include/{EXT_DIR.name}/`) of the capabilities "
                   f"{capability_list(has)}.")
    if lacks:
        out.append(f"- Not in this build, so its headers declare none of their functions: the library's own "
                   f"capabilities {capability_list(lacks)}.")
    return out


def checked_lines(statement: dict) -> list[str]:
    """What the notes of a build say its check program held: the conformance digest where the build
    answers it, and the catalog sample where the package carries it (`fixed_files_of`)."""
    held = []
    if statement_capability(statement, DIGEST_DOOR):
        held.append(f"holds the library to the conformance digest of `{STATEMENT}`")
    if any(fixed.rel == CATALOG_SAMPLE for fixed in fixed_files_of(statement)):
        sample = CATALOG_SAMPLE.replace("/", "\\")
        held.append(f"reads `{sample}` through it")
    return [f"The check program {' and '.join(held)}."] if held else []


def group_batch_line(statement: dict, decl: dict) -> str:
    """What the notes of a build with the multicast transport say of joining a group: the batch its
    sessions state in a Join where their config states none (`wz_config.limit_opening` of the
    build's value), and whether a config states another up to that value, which only the door of
    `LIMITS_DOOR` does."""
    limit = next(lim for lim in decl["limits"] if lim["id"] == GROUP_BATCH_LIMIT)
    value = statement_limits(statement, "the build's statement")[GROUP_BATCH_LIMIT]
    opens = wz_config.limit_opening(limit, value)
    line = (f"- A session states a batch of {opens:,} bytes in a multicast group's Join"
            + (", zenoh-pico's default" if opens == limit["default"] else "")
            + ", and zenoh-pico refuses a member whose Join states another, so it joins a group whose "
              "members state the same.")
    if value > opens:
        if statement_capability(statement, LIMITS_DOOR):
            line += (f" Its config states up to {value:,}, the build's bound, as `{GROUP_BATCH_LIMIT}=<bytes>` "
                     f"under `{LIMITS_KEY}`.")
        else:
            line += (f" The build holds up to {value:,}, and has no `{LIMITS_DOOR}` capability, by which a config "
                     "would state more: a session states no other.")
    return line


def limit_lines(statement: dict, decl: dict) -> list[str]:
    """The limits the notes of a build state, each read from its statement: how its sessions are
    stepped, how they find their peers without gossip, and the batch they join a group at."""
    out = [THREAD_LIMITS[statement_multi_threaded(statement)]]
    if not statement_capability(statement, GOSSIP_CAPABILITY):
        peers = "the endpoints the program configures" + (
            " and the nodes scouting finds" if statement_capability(statement, SCOUT_CAPABILITY) else "")
        out.append(f"- Gossip, by which a session told of a node by a peer dials it, is not in this build "
                   f"(`{GOSSIP_CAPABILITY}`): a session's peers are {peers}.")
    if statement_capability(statement, GROUP_TRANSPORT):
        out.append(group_batch_line(statement, decl))
    return out


def written_with_build(template: str, parts: dict[str, list[str]]) -> str:
    """`template` with each of its build marks (`BUILD_MARK_RE`) replaced by the lines of its part
    in `parts`, none when the part has none. A mark of no part, and a part marked twice, are refused."""
    seen: list[str] = []

    def part(match: re.Match) -> str:
        name = match.group(1)
        if name not in parts:
            raise Refusal(f"`{name}` is no part of the notes a build writes ({', '.join(parts)})")
        if name in seen:
            raise Refusal(f"the notes mark the part `{name}` twice")
        seen.append(name)
        return "".join(line + "\n" for line in parts[name])
    return BUILD_MARK_RE.sub(part, template)


def foreign_section_findings(name: str, text: str) -> list[str]:
    """The pointers at a section of another document in the text `name` (`FOREIGN_SECTION_RE`)."""
    return [f"{name}: points at a section of another document ({found.group(0)}), which a package need not "
            "carry; say it here" for found in FOREIGN_SECTION_RE.finditer(text)]


# An example states each capability whose functions it calls, one ` * requires: <id>` line each in
# its leading comment (`// requires: <id>` in a file it reads), by the id the build statement gives
# it: a build that lacks one does not carry the example (`build_examples`), its notes name it with
# what the build lacks, and a package that carries it all the same is refused (`example_findings`).
REQUIRES_RE = re.compile(r"^[ \t]*(?:\*|//)[ \t]*requires: ([a-z0-9-]+)[ \t]*$", re.M)
LOCAL_INCLUDE_RE = re.compile(r'^[ \t]*#[ \t]*include[ \t]+"([^"]+)"', re.M)
# The classes of a zenoh-pico switch a build may have off (`maps`, by the capability its row anchors
# to), always has (`always`), and never has (`never`, `n/a`): what a function it guards needs.
SWITCH_ON_CLASSES = ("always",)
SWITCH_MAPPED_CLASS = "maps"


def example_requirements(path: pathlib.Path) -> list[str]:
    """The capabilities the example `path` states it calls the functions of (`REQUIRES_RE`), sorted."""
    return sorted(set(REQUIRES_RE.findall(path.read_text(encoding="utf-8"))))


def lacked_requirements(path: pathlib.Path, statement: dict) -> list[str]:
    """The capabilities the example `path` states that the build of `statement` has not."""
    return [cid for cid in example_requirements(path) if not statement_capability(statement, cid)]


def build_examples(multi: bool, statement: dict) -> tuple[list[pathlib.Path], dict[str, list[str]]]:
    """The examples of the threading arm `multi` (`package_examples`) a package of the build of
    `statement` carries, and those it leaves out by name, each with the capabilities it states and
    the build lacks (`lacked_requirements`); a header no example carried includes goes with those left
    out, and is named by none of them."""
    shipped: list[pathlib.Path] = []
    left: dict[str, list[str]] = {}
    for path in package_examples(multi):
        lacked = lacked_requirements(path, statement)
        if lacked:
            left[path.name] = lacked
        else:
            shipped.append(path)
    included: set[str] = set()
    reading = [path for path in shipped if path.suffix == ".c"]
    while reading:
        path = reading.pop()
        names = set(LOCAL_INCLUDE_RE.findall(path.read_text(encoding="utf-8"))) - included
        included |= names
        reading += [other for other in shipped if other.name in names]
    return [path for path in shipped if path.suffix != ".h" or path.name in included], left


def example_lines(statement: dict) -> list[str]:
    """What the notes of a build say of its examples: those it carries, and those it leaves out,
    each with the capabilities the build lacks of those the example calls (`build_examples`); a file
    the package does not carry is named outside backticks, which name what it does
    (`reference_findings`)."""
    shipped, left = build_examples(statement_multi_threaded(statement), statement)
    out = [f"- The examples of the C API this build compiles, with the files they read: "
           f"{', '.join(f'`{path.name}`' for path in shipped)}."]
    if left:
        out.append("- Not carried, since this build lacks capabilities whose functions they call: "
                   + "; ".join(f"{name} ({capability_list(lacked)})" for name, lacked in sorted(left.items()))
                   + ".")
    return out


def example_findings(directory: pathlib.Path, statement: dict) -> list[str]:
    """The examples a package `directory` carries that call the functions of a capability its build
    statement `statement` states the build lacks (`lacked_requirements`)."""
    examples = directory / "examples"
    if not examples.is_dir():
        return []
    out = []
    for path in sorted(p for p in examples.iterdir() if p.is_file()):
        try:
            lacked = lacked_requirements(path, statement)
        except Refusal as err:
            out.append(f"examples/{path.name}: {err}")
            continue
        if lacked:
            out.append(f"examples/{path.name} calls the functions of {capability_list(lacked)}, which the build "
                       "statement states the build lacks: a package of this build does not carry it")
    return out


# A `#define` of a feature macro in a package's `config.h`, by its value.
FEATURE_DEFINE_RE = re.compile(r"^[ \t]*#[ \t]*define[ \t]+((?:ZEXT|Z)_FEATURE_[A-Z0-9_]+)[ \t]+([01])\b", re.M)
# A file or a directory of a package the usage or the release notes name, in backticks: a name with
# one of the extensions a package's files carry, or a path that ends in a slash.
NOTES_REFERENCE_RE = re.compile(
    r"`([A-Za-z0-9_][A-Za-z0-9_.\\/-]*\.(?:md|json5?|h|c|txt|dll|lib|pdb)|[A-Za-z0-9_][A-Za-z0-9_.\\/-]*/)`")


def build_added_files(naming: Naming, licensing: Licensing, notes: pathlib.Path | None) -> list[str]:
    """The files of a package in `naming`'s names, with `licensing`'s licence, that its build
    writes beside the texts of its source (`stage_source_texts`), its release notes among them when
    its maker gives `notes`: what `--check` stands in for, with no build, to hold what the notes
    name to what a package carries (`reference_findings`)."""
    return [STATEMENT, MANIFEST, "THIRD-PARTY-NOTICES.md", *([RELEASE_NOTES_FILE] if notes is not None else []),
            "licenses/NOTICE", "include/zenoh-pico/config.h", f"release/lib/{naming.library}.lib",
            f"release/bin/{package_dll(naming)}", *(src.name for src in licensing.files)]


def config_off_findings(directory: pathlib.Path) -> list[str]:
    """The calls by an example a package `directory` carries of a function its own headers declare
    under a feature macro its own `config.h` has off (0, or not defined), outside a condition of the
    example's own on that macro (`conditioned_doors`): an example that would not compile against
    the package, read from what it carries and not from what its examples state."""
    config = directory / "include" / "zenoh-pico" / "config.h"
    examples = directory / "examples"
    if not config.is_file() or not examples.is_dir():
        return []
    on = {macro for macro, value in FEATURE_DEFINE_RE.findall(config.read_text(encoding="utf-8")) if value == "1"}
    needs = header_needs(sorted((directory / "include").rglob("*.h")))
    out = []
    for path in sorted(examples.glob("*.c")):
        off = sorted({f"{name} ({macro})" for name, _on, reads in conditioned_doors(program_text(path))
                      for macro in needs.get(name, frozenset()) - reads if macro not in on})
        if off:
            out.append(f"examples/{path.name} calls what the package's config.h has off: {', '.join(off)}")
    return out


def reference_findings(directory: pathlib.Path) -> list[str]:
    """The files and directories the usage and the release notes of a package `directory` name
    (`NOTES_REFERENCE_RE`) that the package does not carry: a path is found at that path, a bare
    name anywhere in the package."""
    present = {path.relative_to(directory).as_posix() + ("/" if path.is_dir() else "")
               for path in directory.rglob("*")}
    names = {pathlib.PurePosixPath(rel.rstrip("/")).name + ("/" if rel.endswith("/") else "") for rel in present}
    out = []
    for notes in NOTES_FILES:
        if not (directory / notes).is_file():
            continue
        for named in dict.fromkeys(NOTES_REFERENCE_RE.findall((directory / notes).read_text(encoding="utf-8"))):
            rel = named.replace("\\", "/")
            if rel not in (present if "/" in rel.rstrip("/") else names):
                out.append(f"{notes} names `{named}`, which the package does not carry")
    return out


def macro_capabilities(decl: dict) -> dict[str, str | None]:
    """Each feature macro of the package's headers, by the pico capability a build has it on with:
    the library's own `ZEXT_FEATURE_*` macros, and zenoh-pico's switches a `maps` row anchors to
    a capability; None for a switch every build has on. A switch no build has on is absent."""
    out: dict[str, str | None] = {wz_config.wz_feature_macro(cid): cid
                                  for cid, cap in decl["caps"].items() if "pico" in cap["abis"]}
    for row in decl["switches"]:
        if row.get("original") != "zenoh-pico":
            continue
        anchor = row.get("anchor") or ""
        if row.get("class") in SWITCH_ON_CLASSES:
            out[row["switch"]] = None
        elif row.get("class") == SWITCH_MAPPED_CLASS and anchor.startswith(wz_config.PICO_DROP_IN):
            out[row["switch"]] = anchor.removeprefix(wz_config.PICO_DROP_IN)
    return out


def program_text(path: pathlib.Path) -> str:
    """The C source `path` with the local headers it includes from its own directory before it,
    as the compiler reads them."""
    text = path.read_text(encoding="utf-8")
    included = [path.parent / name for name in LOCAL_INCLUDE_RE.findall(text)]
    return "".join(header.read_text(encoding="utf-8") + "\n" for header in included if header.is_file()) + text


def called_capabilities(text: str, decl: dict) -> tuple[set[str], list[str]]:
    """The capabilities whose functions the C source `text` calls outside a condition of its own
    on the macro that guards them (`conditioned_doors`, `shipped_door_needs`), and each call of a
    function no build declares."""
    by_macro = macro_capabilities(decl)
    declared = shipped_door_needs()
    needed: set[str] = set()
    never: list[str] = []
    for name, _on, reads in conditioned_doors(text):
        for macro in sorted(declared.get(name, frozenset()) - reads):
            if macro not in by_macro:
                never.append(f"{name} (under {macro}, which no build has on)")
            elif by_macro[macro] is not None:
                needed.add(by_macro[macro])
    return needed, sorted(set(never))


def example_requirement_findings(decl: dict) -> list[str]:
    """Where an example a package may carry states other capabilities than those whose functions
    it calls (`called_capabilities`), states one that is no pico capability, calls a function no
    build declares, or reads a file that states one the example does not."""
    pico = {cid for cid, cap in decl["caps"].items() if "pico" in cap["abis"]}
    out = []
    candidates = list(dict.fromkeys([*package_examples(True), *package_examples(False)]))
    stated = {path.name: example_requirements(path) for path in candidates}
    for path in candidates:
        unknown = [cid for cid in stated[path.name] if cid not in pico]
        if unknown:
            out.append(f"{path.name} states {capability_list(unknown)}, no capability of the pico ABI")
        if path.suffix != ".c":
            continue
        needed, never = called_capabilities(program_text(path), decl)
        if never:
            out.append(f"{path.name} calls what no build declares: {', '.join(never)}")
        if sorted(needed) != stated[path.name]:
            out.append(f"{path.name} states {capability_list(stated[path.name]) or 'no capability'} and calls the "
                       f"functions of {capability_list(sorted(needed)) or 'none'}")
        for arg in PROGRAM_ARG_RE.findall(path.read_text(encoding="utf-8")):
            beyond = sorted(set(stated.get(pathlib.PurePath(arg).name, [])) - set(stated[path.name]))
            if beyond:
                out.append(f"{path.name} reads {arg}, which states {capability_list(beyond)} it does not")
    return out


def package_examples(multi: bool) -> list[pathlib.Path]:
    """The programs a package of the threading arm `multi` has as its examples: the C examples and
    the program-supplied transport, each a pair of sessions in one process, in the multi-threaded
    arm; the program of one session per process (`SINGLE_THREAD_EXAMPLE`) and those of both arms
    (`BOTH_ARMS_EXAMPLES`) in the single-threaded one, whose header declares neither the host mutex the
    others share nor a read task to step their second session."""
    if not multi:
        return [*sorted(BOTH_ARMS_EXAMPLES), SINGLE_THREAD_EXAMPLE]
    return sorted(p for p in EXAMPLES_DIR.iterdir() if p.is_file()) + [TRANSPORT_EXAMPLE]


def release_notes(template: str, facts: dict) -> str:
    """The release notes: the written part, its build marks replaced by what the build's statement
    says it carries, how its check program ran and what limits it (`written_with_build`), then what
    this build is, from its statement."""
    statement = facts["statement"]
    if BUILD_MARK_RE.search(template):
        decl = declaration()
        template = written_with_build(template, {"carries": carries_lines(statement, decl),
                                                 "examples": example_lines(statement),
                                                 "checked": checked_lines(statement),
                                                 "limits": limit_lines(statement, decl)})
    on = [c["id"] for c in statement["capabilities"] if c["supported"]]
    limits = [f"{x['id']} = {x['value']} (default {x['default']})" for x in statement["limits"] if x["value"] != x["default"]]
    policies = [f"{p['id']} = {p['value']} (upstream {p['upstream']})" for p in statement["policies"] if p["value"] != p["upstream"]]
    libraries = tuple(facts.get("libraries") or FORMS[facts.get("form", "single")])
    # The one library's DLL is named by the product version its facts state, or by the ABI major,
    # which they must state then (`dll_file`).
    stated = facts.get("product_version")
    named = None if len(libraries) != 1 else (product_version(stated) if stated else abi_named(facts["abi_major"]))
    files = [dll_file(lib, named) for lib in libraries]
    if named is None:
        file_name = []
    elif stated:
        file_name = [f"- File name: `{files[0]}`, of the library version {stated}: `<library>-<major>.dll` "
                     "from 1.0 on, `<library>-0_<minor>.dll` before it"]
    else:
        file_name = [f"- File name: `{files[0]}`, of the ABI major {named.major}"]
    abi = ([f"- ABI: major {facts['abi_major']}"
            + (f", revision {facts['abi_revision']}" if "abi_revision" in facts else "")]
           if "abi_major" in facts else [])
    preset = facts.get("preset")
    built = (f"- Preset: `{preset}`, the library's default build for the preset, which the "
             "performance matrix alone measures" if preset is not None else
             f"- Profile: `{facts['profile']}`")
    answers = statement_capability(statement, DIGEST_DOOR)
    form = ("one library, `" + files[0] + "`" if len(libraries) == 1 else
            "the core and the additional library built apart from one feature list, "
            + ", ".join(f"`{dll}`" for dll in files) + " (a program links both)")
    out = [
        template.rstrip("\n"),
        "",
        "## This build",
        "",
        f"- Package: `{facts['name']}`",
        f"- Form: {form}",
        f"- Library version: {facts['version']}",
        *file_name,
        *abi,
        f"- Source: commit `{facts['commit']}`" + ("" if facts["tree_clean"] else " with changes not committed"),
        f"- Toolchain: `{facts['toolchain']['rustc']}`, target `{facts['target']}`",
        *([f"- Made for judging, not for release: wz is built with `{facts['toolchain']['rustc_of_tree']}`, which "
           "its rust-toolchain.toml pins"]
          if facts["toolchain"].get("made_for") == MADE_FOR_JUDGING else []),
        built,
        f"- Conformance digest: `{statement['digest']}`" + (" (what `zext_library_get_conformance_digest()` answers)" if answers
                                                        else " (the build has no `zext_library_get_conformance_digest()`)"),
        f"- Standard library: `{files[0]}` links no language's: it runs over the system's own calls, the "
        "process heap is its allocator, and a fault it cannot recover from ends the process",
        f"- Capabilities ({len(on)}): " + ", ".join(f"`{c}`" for c in on),
        "- Limits off their default: " + ("; ".join(limits) if limits else "none"),
        "- Policies off upstream's: " + ("; ".join(policies) if policies else "none"),
        f"- Cargo features: `{','.join(facts['features'])}`",
        "",
    ]
    return "\n".join(out)


def pe_sections(image: bytes) -> list[tuple[str, int, int]]:
    """(name, size in memory, characteristics) of every section of a PE image, read from its own
    section table (`pe_facts.sections`); bytes that are no PE image are refused."""
    try:
        rows = pe_facts.sections(image)
    except pe_facts.PeError as err:
        raise Refusal(str(err)) from None
    return [(row.name, row.size, row.flags) for row in rows]


def pe_sizes(image: bytes) -> dict[str, int]:
    """A PE image's bytes in memory as `size` counts a library's on Linux, which the size gate
    reads: `text` every section loaded read-only (code, constants, the import and export tables,
    the unwind data), `data` every one written to, `bss` what is reserved and not stored. A section
    dropped once the image is loaded (`.reloc`) is none of them."""
    sizes = {"text": 0, "data": 0, "bss": 0}
    for _, size, flags in pe_sections(image):
        if flags & SCN_MEM_DISCARDABLE:
            continue
        if flags & SCN_CNT_UNINITIALIZED_DATA:
            sizes["bss"] += size
        elif flags & SCN_MEM_WRITE:
            sizes["data"] += size
        else:
            sizes["text"] += size
    return sizes


def size_line(image: bytes) -> str:
    """The sizes of a PE image as one line: the three totals, then every section."""
    sizes = pe_sizes(image)
    sections = " ".join(f"{name}={size}" for name, size, _ in pe_sections(image))
    return f"text={sizes['text']} data={sizes['data']} bss={sizes['bss']} ({sections})"


def pe_header(image: bytes) -> tuple[int, str]:
    """(machine, linker) of a PE image: the machine its COFF header states, and the version of the
    linker that wrote it as its optional header records it (`major.minor`). Bytes that are no PE
    image, and an image whose optional header is too short to say, are refused."""
    pe_sections(image)
    coff = int.from_bytes(image[0x3C:0x40], "little") + 4
    if int.from_bytes(image[coff + 16:coff + 18], "little") < 4:
        raise Refusal("not a PE image: its optional header records no linker")
    return int.from_bytes(image[coff:coff + 2], "little"), f"{image[coff + 22]}.{image[coff + 23]}"


def pe_directories(image: bytes) -> tuple[list[tuple[int, int, int, int]], list[tuple[int, int]]]:
    """The sections of a PE image as (address, size in memory, size stored, file offset) and its data
    directories as (address, size), read from its own headers (PE32 and PE32+ alike). Bytes that
    are no PE image are refused."""
    pe_sections(image)
    coff = int.from_bytes(image[0x3C:0x40], "little") + 4
    optional_size = int.from_bytes(image[coff + 16:coff + 18], "little")
    opt = coff + 20
    magic = int.from_bytes(image[opt:opt + 2], "little")
    if magic not in (0x10B, 0x20B):
        raise Refusal("not a PE image: its optional header is neither PE32 nor PE32+")
    first = opt + (96 if magic == 0x10B else 112)
    if first > opt + optional_size:
        raise Refusal("not a PE image: its optional header has no room for its data directories")
    count = min(int.from_bytes(image[first - 4:first], "little"), (opt + optional_size - first) // 8)
    directories = [(int.from_bytes(image[first + 8 * i:first + 8 * i + 4], "little"),
                    int.from_bytes(image[first + 8 * i + 4:first + 8 * i + 8], "little")) for i in range(count)]
    sections = [(row.rva, row.size, row.stored, row.offset) for row in pe_facts.sections(image)]
    return sections, directories


def pe_offset(sections: list[tuple[int, int, int, int]], address: int) -> int:
    """The file offset of the stored byte at `address` of an image; an address in no section, or
    past what its section stores, is refused."""
    for start, in_memory, stored, offset in sections:
        if start <= address < start + max(in_memory, stored):
            if address - start >= stored:
                break
            return offset + address - start
    raise Refusal(f"not a PE image: the address {address:#x} lies in no stored byte of a section")


def pe_name(image: bytes, offset: int) -> str:
    end = image.find(b"\0", offset)
    if end < 0:
        raise Refusal("not a PE image: a name runs past the file")
    return image[offset:end].decode("ascii", "replace")


def pe_imports(image: bytes) -> list[str]:
    """The DLLs a PE image imports from, as its import directory and its delay-load import
    directory name them, in their order."""
    sections, directories = pe_directories(image)
    names: list[str] = []
    # (directory, the size of one of its rows, where in a row the DLL's name is)
    for index, row_size, name_at in ((1, 20, 12), (13, 32, 4)):
        if index >= len(directories) or directories[index][0] == 0:
            continue
        at = pe_offset(sections, directories[index][0])
        while True:
            row = image[at:at + row_size]
            if len(row) < row_size:
                raise Refusal("not a PE image: an import table runs past the file")
            if not any(row):
                break
            names.append(pe_name(image, pe_offset(sections, int.from_bytes(row[name_at:name_at + 4], "little"))))
            at += row_size
    return names


def pe_import_functions(image: bytes) -> list[tuple[str, str | None, bool]]:
    """Each function a PE image imports, as (its DLL, its name or None for one imported by ordinal,
    whether it is imported late), from the names table of each row of its import directory (its
    address table where a row has none, which holds the same names until the image is loaded) and
    of its delay-load import directory, in their order (PE32 and PE32+ alike)."""
    sections, directories = pe_directories(image)
    opt = int.from_bytes(image[0x3C:0x40], "little") + 24
    wide = int.from_bytes(image[opt:opt + 2], "little") == 0x20B
    width = 8 if wide else 4
    by_ordinal = 1 << (width * 8 - 1)
    out: list[tuple[str, str | None, bool]] = []
    # (directory, the size of one of its rows, where in a row the DLL's name is, where its names
    # tables are in the order they are read, whether its imports are late)
    for index, row_size, name_at, tables_at, late in ((1, 20, 12, (0, 16), False), (13, 32, 4, (16,), True)):
        if index >= len(directories) or directories[index][0] == 0:
            continue
        at = pe_offset(sections, directories[index][0])
        while True:
            row = image[at:at + row_size]
            if len(row) < row_size:
                raise Refusal("not a PE image: an import table runs past the file")
            if not any(row):
                break
            dll = pe_name(image, pe_offset(sections, int.from_bytes(row[name_at:name_at + 4], "little")))
            table = next((address for address in (int.from_bytes(row[t:t + 4], "little") for t in tables_at)
                          if address), 0)
            entry = pe_offset(sections, table) if table else None
            while entry is not None:
                word = image[entry:entry + width]
                if len(word) < width:
                    raise Refusal("not a PE image: an import's names table runs past the file")
                thunk = int.from_bytes(word, "little")
                if thunk == 0:
                    break
                name = None if thunk & by_ordinal else pe_name(image, pe_offset(sections, (thunk & 0x7FFFFFFF) + 2))
                out.append((dll, name, late))
                entry += width
            at += row_size
    return out


def allocator_import_findings(image: bytes) -> list[str]:
    """What keeps the no-heap reading of the DLL `image` from counting every allocation it asks of
    the system (`NO_HEAP_PROGRAM`, which points the slot of each allocator the DLL imports at a
    counter): a function imported by ordinal, which cannot be named; an allocator imported late,
    whose slot the loader writes when it is first called; an allocator the program has no counter
    for; and a way to find a function at run time, which reaches an allocator no slot shows."""
    findings = []
    for dll, name, late in pe_import_functions(image):
        if name is None:
            findings.append(f"imports a function of {dll} by ordinal, which the no-heap reading cannot name")
        elif late and (name in COUNTED_ALLOCATORS or name in UNCOUNTED_ALLOCATORS):
            findings.append(f"imports {name} of {dll} late (delay-load), whose slot the loader writes when "
                            f"it is first called")
        elif name in UNCOUNTED_ALLOCATORS:
            findings.append(f"imports {name} of {dll}, an allocator the no-heap reading has no counter for")
        elif name in DYNAMIC_RESOLVERS:
            findings.append(f"imports {name} of {dll}, which finds a function no import slot shows")
    return findings


def unnamed_libraries(program: bytes, files: tuple[str, ...]) -> list[str]:
    """The DLLs of a package (`files`, each by the name it is packaged as) the no-heap program's
    image `program` imports nothing from. The program stands in front of the DLLs it imports the
    open or a door from (`NO_HEAP_PROGRAM`, `stand_in_front`), so what a library it names no
    function of asks of the system is in no count, whatever the count says."""
    named = {dll.lower() for dll in pe_imports(program)}
    return [file for file in files if file.lower() not in named]


def program_import_lists(source: str) -> dict[str, tuple[str, ...]]:
    """The names the no-heap program counts (its `HOOKS`) and refuses (`UNCOUNTED_ALLOCATORS`,
    `DYNAMIC_RESOLVERS`), read from its source; a list the reader finds no initializer of is
    empty."""
    def initializer(declaration: str) -> str:
        found = re.search(re.escape(declaration) + r"\s*=\s*\{(.*?)\};", source, re.S)
        return found.group(1) if found else ""

    return {
        "counted": tuple(re.findall(r"\bHOOK\((\w+)\)", initializer("static const struct hook HOOKS[]"))),
        "uncounted": tuple(re.findall(r'"(\w+)"', initializer("static const char *const UNCOUNTED_ALLOCATORS[]"))),
        "resolvers": tuple(re.findall(r'"(\w+)"', initializer("static const char *const DYNAMIC_RESOLVERS[]"))),
    }


def pe_exports(image: bytes) -> list[str]:
    """The names a PE image exports, from its export directory, in its order."""
    sections, directories = pe_directories(image)
    if not directories or directories[0][0] == 0:
        return []
    at = pe_offset(sections, directories[0][0])
    count = int.from_bytes(image[at + 24:at + 28], "little")
    if count == 0:
        return []
    table = pe_offset(sections, int.from_bytes(image[at + 32:at + 36], "little"))
    return [pe_name(image, pe_offset(sections, int.from_bytes(image[table + 4 * i:table + 4 * i + 4], "little")))
            for i in range(count)]


# A section of a PE image whose bytes are code (IMAGE_SCN_MEM_EXECUTE).
SCN_MEM_EXECUTE = pe_facts.SCN_MEM_EXECUTE


def pe_export_table(image: bytes) -> tuple[str, list[tuple[str, bool]]]:
    """The export directory of a PE image: the DLL name the linker recorded in it, and each name it
    exports with whether it is data (its address in no section of code), in the directory's order.
    An image with no export directory records no name and exports nothing."""
    sections, directories = pe_directories(image)
    if not directories or directories[0][0] == 0:
        return "", []
    at = pe_offset(sections, directories[0][0])
    name = pe_name(image, pe_offset(sections, int.from_bytes(image[at + 12:at + 16], "little")))
    count = int.from_bytes(image[at + 24:at + 28], "little")
    if count == 0:
        return name, []
    functions = pe_offset(sections, int.from_bytes(image[at + 28:at + 32], "little"))
    names = pe_offset(sections, int.from_bytes(image[at + 32:at + 36], "little"))
    ordinals = pe_offset(sections, int.from_bytes(image[at + 36:at + 40], "little"))
    code = [(start, start + max(in_memory, stored))
            for (start, in_memory, stored, _), (_, _, flags) in zip(sections, pe_sections(image))
            if flags & SCN_MEM_EXECUTE]
    rows = []
    for i in range(count):
        export = pe_name(image, pe_offset(sections, int.from_bytes(image[names + 4 * i:names + 4 * i + 4], "little")))
        index = int.from_bytes(image[ordinals + 2 * i:ordinals + 2 * i + 2], "little")
        address = int.from_bytes(image[functions + 4 * index:functions + 4 * index + 4], "little")
        rows.append((export, not any(start <= address < end for start, end in code)))
    return name, rows


def module_definition(dll: str, exports: list[tuple[str, bool]]) -> str:
    """A module-definition file that names the DLL `dll` and exports `exports`, a data export
    marked `DATA`, which the linker reads by `/DEF`: the exports go into the DLL's export
    directory and its import library, a data export with no call thunk in the import library. Its
    `LIBRARY` name does not name the DLL a link writes; the output file does (`named_link`), and
    the name is given equal to it."""
    lines = [f'LIBRARY "{dll}"', "EXPORTS"] + [f"    {name}{' DATA' if data else ''}" for name, data in exports]
    return "\n".join(lines) + "\n"


def import_library_dlls(archive: bytes) -> list[str]:
    """The DLL each short import entry of an import library (a COFF archive) names, in its order:
    the file a program linked against the library loads. Bytes that are no archive are refused."""
    if not archive.startswith(b"!<arch>\n"):
        raise Refusal("not an import library: it has no archive signature")
    at, named = 8, []
    while at + 60 <= len(archive):
        header = archive[at:at + 60]
        if header[58:60] != b"`\n":
            raise Refusal("not an import library: a member's header is malformed")
        size = int(header[48:58].decode("ascii", "replace").strip() or "0")
        data = archive[at + 60:at + 60 + size]
        if len(data) < size:
            raise Refusal("not an import library: a member runs past the file")
        # A short import entry: signatures 0 and 0xFFFF, version 0 (an anonymous object has 1 or more).
        if data[:6] == b"\0\0\xff\xff\0\0" and len(data) > 20:
            symbol_end = data.find(b"\0", 20)
            dll_end = data.find(b"\0", symbol_end + 1) if symbol_end >= 0 else -1
            if dll_end < 0:
                raise Refusal("not an import library: an import entry's names run past it")
            named.append(data[symbol_end + 1:dll_end].decode("ascii", "replace"))
        at += 60 + size + size % 2
    return named


def library_name_findings(image: bytes, implib: bytes, dll: str) -> list[str]:
    """What keeps a package's DLL `image` from bearing the file name `dll` it is packaged under: the
    name its export directory records, and the DLL every import entry of its import library
    `implib` names, which is the file a program linked against it loads, are that name."""
    found = []
    recorded, _ = pe_export_table(image)
    if recorded != dll:
        found.append(f"its export directory names it {recorded or 'nothing'}, not {dll}")
    named = import_library_dlls(implib)
    if not named:
        found.append("its import library has no import entry")
    others = sorted(set(named) - {dll})
    if others:
        found.append(f"its import library imports from {', '.join(others)}, not {dll}")
    return found


def version_string(image: bytes, key: str) -> str | None:
    """The value of the string `key` of a DLL's version resource, read from its bytes as the
    resource lays a string out: the key in UTF-16 with its NUL, the padding to the next
    32-bit boundary, then the value up to its NUL. None when the image holds the key other than once,
    or holds it with no value."""
    wide = (key + "\0").encode("utf-16-le")
    at = image.find(wide)
    if at < 0 or image.find(wide, at + 1) >= 0:
        return None
    at += len(wide)
    while image[at:at + 2] == b"\0\0":
        at += 2
    end = at
    while end + 2 <= len(image) and image[end:end + 2] != b"\0\0":
        end += 2
    return image[at:end].decode("utf-16-le", "replace") or None


def resource_name_findings(image: bytes, dll: str) -> list[str]:
    """What keeps the version resource of the DLL `image` from naming the file `dll` it is packaged
    under: its `OriginalFilename`, which the core's build script writes by the rule the package
    names the file by (`wz_cdylib_build::dll_file_name`), from the product version the build is
    given (`product_env`)."""
    stated = version_string(image, "OriginalFilename")
    return [] if stated == dll else [f"its version resource names it {stated or 'nothing'}, not {dll}"]


def package_imports(libraries: tuple[str, ...], library: str, named: ProductVersion | None) -> tuple[str, ...]:
    """The DLLs of its own package the DLL of `library` may import from, by the file each is
    packaged as: the core's (the first of `libraries`) for the additional library, which runs over
    it, and none for the core, which imports nothing of the library that needs it."""
    return () if library == libraries[0] else (dll_file(libraries[0], named),)


def apiset_exports(path: pathlib.Path = APISET_EXPORTS) -> dict[str, frozenset[str]]:
    """The exports `path` records, by the name of each DLL in lower case, as the loader compares it."""
    recorded = json.loads(path.read_text(encoding="utf-8"))
    return {dll.lower(): frozenset(names) for dll, names in recorded["exports"].items()}


def import_name_findings(image: bytes, exports: dict[str, frozenset[str]]) -> list[str]:
    """Each function the DLL `image` imports, early or late, from a DLL `exports` records that the
    DLL does not export by that name, and each it imports from one by ordinal, which no record
    names: the loader refuses a DLL one import of which it cannot find."""
    findings = []
    for dll, name, _ in pe_import_functions(image):
        known = exports.get(dll.lower())
        if known is None:
            continue
        if name is None:
            findings.append(f"imports a function of {dll} by ordinal, which its recorded exports do not name")
        elif name not in known:
            findings.append(f"imports {name} of {dll}, which that DLL does not export ({APISET_EXPORTS.name}), "
                            f"so the loader refuses the DLL")
    return findings


def unnamed_import_findings(image: bytes) -> list[str]:
    """Each function the DLL `image` imports, early or late, from a DLL of `NAMED_SYSTEM_IMPORTS` that the
    table does not name, one imported by ordinal among them: what such a DLL exports beside is no
    interface of the system's."""
    return [f"imports {name or 'a function by ordinal'} of {dll}, of which the library may import "
            f"{', '.join(sorted(NAMED_SYSTEM_IMPORTS[dll.lower()]))} alone"
            for dll, name, _ in pe_import_functions(image)
            if dll.lower() in NAMED_SYSTEM_IMPORTS and name not in NAMED_SYSTEM_IMPORTS[dll.lower()]]


def instrumented_findings(image: bytes) -> list[str]:
    """What the DLL `image` holds of a build under coverage, a fuzzer's counters or a sanitizer
    (`instrumentation.marks`), which no package carries: its counters and checks are no part of the library."""
    held = instrumentation.marks(row.name for row in pe_facts.sections(image))
    return [f"was built instrumented (it holds {', '.join(held)}), and a package carries the library alone"] if held else []


def library_findings(image: bytes, package: tuple[str, ...] = ()) -> list[str]:
    """What keeps the DLL `image` of the C library from loading on a machine that has the system
    and its own package alone: a DLL it imports that is neither one of `SYSTEM_IMPORTS`, nor one of
    `NAMED_SYSTEM_IMPORTS` with the functions named there alone (`unnamed_import_findings`), nor one of
    `package`, the DLLs of its package it may import from (`package_imports`), Visual Studio's C
    runtime, `VCRUNTIME140.dll`, above all, which a machine has only with Visual Studio's
    redistributable; a function it imports from an API set of the C runtime by a name the set does
    not export (`import_name_findings`); and a name of the C runtime it exports, which a program
    linking its import library would take in place of its own C runtime's; or an instrumented build
    (`instrumented_findings`)."""
    beside = {dll.lower() for dll in package}
    findings = [f"imports {dll}, which is no DLL of the system a machine has without Visual Studio "
                f"({', '.join(sorted(SYSTEM_IMPORTS))})"
                + (f" and no DLL of its package it runs over ({', '.join(package)})" if package else "")
                for dll in pe_imports(image)
                if dll.lower() not in SYSTEM_IMPORTS | beside | NAMED_SYSTEM_IMPORTS.keys()]
    findings += unnamed_import_findings(image)
    findings += import_name_findings(image, apiset_exports())
    findings += [f"exports {name}, a name of the C runtime, which a program linking the library would "
                 f"take in place of its own" for name in pe_exports(image)
                 if name.lstrip("@").split("@")[0] in RUNTIME_SYMBOLS]
    return findings + instrumented_findings(image)


def guard_findings(image: bytes) -> list[str]:
    """What keeps the DLL `image` from taking part in Control Flow Guard as a DLL Visual Studio links
    with `/guard:cf` does, in a process whose program asks for it: no GUARD_CF in its DllCharacteristics,
    so the loader lets an indirect call into it reach any byte; no load configuration directory, or
    one too short to hold GuardFlags (`LOAD_CONFIG_FIELDS`); a security cookie, a check function
    pointer, or on x64 a dispatch function pointer, that lies in no byte of the image, and a pointer
    that holds no address of the image's code, which the call sites call until the loader writes
    its own; GuardFlags without CF_INSTRUMENTED or CF_FUNCTION_TABLE_PRESENT; no table of the
    functions an indirect call may reach, or an empty one; and on x86 an image that states exception
    handlers (no NO_SEH) and names no table of its safe ones, which `/SAFESEH` requires. Empty for a
    DLL that takes part (PE32 and PE32+ alike)."""
    sections, directories = pe_directories(image)
    opt = int.from_bytes(image[0x3C:0x40], "little") + 24
    wide = int.from_bytes(image[opt:opt + 2], "little") == 0x20B
    width = 8 if wide else 4
    characteristics = int.from_bytes(image[opt + 70:opt + 72], "little")
    base = int.from_bytes(image[opt + 24:opt + 32] if wide else image[opt + 28:opt + 32], "little")
    end = base + int.from_bytes(image[opt + 56:opt + 60], "little")
    code = [(row.rva, row.rva + max(row.size, row.stored)) for row in pe_facts.sections(image)
            if row.flags & SCN_MEM_EXECUTE]
    findings = []
    if not characteristics & DLLCHARACTERISTICS_GUARD_CF:
        findings.append("is not marked for Control Flow Guard (no GUARD_CF in its DllCharacteristics), so the "
                        "loader lets an indirect call into it reach any of its bytes")
    if LOAD_CONFIG_DIRECTORY >= len(directories) or directories[LOAD_CONFIG_DIRECTORY][0] == 0:
        return findings + ["has no load configuration directory, which names Control Flow Guard's check, its "
                           "table of the functions an indirect call may reach and the security cookie"]
    at = pe_offset(sections, directories[LOAD_CONFIG_DIRECTORY][0])
    size = int.from_bytes(image[at:at + 4], "little")
    if at + size > len(image):
        raise Refusal("not a PE image: its load configuration runs past the file")

    def field(name: str) -> int | None:
        offset, length = LOAD_CONFIG_FIELDS[name][0 if wide else 1]
        return int.from_bytes(image[at + offset:at + offset + length], "little") if offset + length <= size else None

    def in_image(address: int | None) -> bool:
        return address is not None and base <= address < end

    def holds_code(pointer: int | None) -> bool:
        if not in_image(pointer):
            return False
        try:
            slot = pe_offset(sections, pointer - base)
        except Refusal:
            return False
        held = int.from_bytes(image[slot:slot + width], "little") - base
        return any(start <= held < stop for start, stop in code)

    flags = field("GuardFlags")
    if flags is None:
        return findings + [f"has a load configuration of {size} bytes, which ends before its GuardFlags"]
    if not in_image(field("SecurityCookie")):
        findings.append("names no security cookie of its own in its load configuration")
    pointers = ("GuardCFCheckFunctionPointer", "GuardCFDispatchFunctionPointer") if wide else \
        ("GuardCFCheckFunctionPointer",)
    findings += [f"names no {name} in its load configuration that holds an address of its code"
                 for name in pointers if not holds_code(field(name))]
    wanted = GUARD_CF_INSTRUMENTED | GUARD_CF_FUNCTION_TABLE_PRESENT
    if flags & wanted != wanted:
        findings.append(f"has GuardFlags {flags:#x}, without CF_INSTRUMENTED and CF_FUNCTION_TABLE_PRESENT both")
    if not in_image(field("GuardCFFunctionTable")) or not field("GuardCFFunctionCount"):
        findings.append("names no table of the functions an indirect call may reach in its load configuration "
                        "(GuardCFFunctionTable, GuardCFFunctionCount)")
    if not wide and not characteristics & DLLCHARACTERISTICS_NO_SEH and (
            not in_image(field("SEHandlerTable")) or not field("SEHandlerCount")):
        findings.append("states exception handlers (no NO_SEH in its DllCharacteristics) and names no table of "
                        "its safe ones (SEHandlerTable, SEHandlerCount), which /SAFESEH requires")
    return findings


def archive_needs(listing: str) -> dict[str, str]:
    """What the objects of a static library ask of something else, from `nm -A -P -g`'s `listing`
    of it: each name a member leaves undefined (`U`) that no member defines, with the first member
    that names it. Every object is read, none dropped: a link of the DLL loads an object for
    any one function of it, and the linker refuses every name the objects it loaded leave unresolved,
    whether or not the code that names it is kept. The toolchain's builtins (`BUILTINS_MEMBER`) are
    left out on both sides, since they are the target's own. A listing that names no other member is
    refused: it is no listing of the library's objects."""
    undefined: dict[str, str] = {}
    defined: set[str] = set()
    own = 0
    for line in listing.splitlines():
        row = re.match(r"^.*\[([^\[\]]+)\]: (\S+) (\S)(?: |$)", line)
        if not row or row.group(1).startswith(BUILTINS_MEMBER):
            continue
        own += 1
        member, name, kind = row.groups()
        if kind == "U":
            undefined.setdefault(name, member)
        elif kind.isupper() or kind == "i":
            defined.add(name)
    if not own:
        raise Refusal("the listing names no symbol of an object of the library's own")
    return {name: member for name, member in undefined.items() if name not in defined}


def tool_output(cmd: list[str]) -> str:
    """What `cmd` writes, read as UTF-8; a command that fails is refused with what it said."""
    try:
        proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8",
                              errors="replace")
    except OSError as err:
        raise Refusal(f"`{cmd[0]}` could not be run: {err}") from err
    if proc.returncode != 0:
        said = proc.stderr.strip().splitlines()
        raise Refusal(f"`{' '.join(cmd[:2])}` failed with exit status {proc.returncode}"
                      + (f": {said[0]}" if said else ""))
    return proc.stdout


def math_library_names() -> frozenset[str]:
    """The names the host's C math library (`libm.so.6`, where the C compiler finds it) defines,
    without their versions: what a Linux link resolves an object's call of a math function to
    without a word, and a link of the DLL without the C runtime finds nowhere but in the runtime it
    links. A library this cannot find or read, or one with no `fmod`, is refused."""
    path = pathlib.Path(tool_output(["cc", "-print-file-name=libm.so.6"]).strip())
    if not path.is_absolute() or not path.is_file():
        raise Refusal(f"the C compiler finds no libm.so.6 ({path}), whose functions are the math library's")
    names = frozenset(line.split()[0].split("@")[0]
                      for line in tool_output(["nm", "-D", "--defined-only", "-P", str(path)]).splitlines()
                      if line.strip())
    if "fmod" not in names:
        raise Refusal(f"{path} defines no fmod: it is no C math library this check can read")
    return names


def runtime_findings(needs: dict[str, str], math: frozenset[str],
                     labels: dict[str, frozenset[str]]) -> list[str]:
    """What keeps the DLL of a library whose objects ask `needs` (`archive_needs`) from linking
    without the C runtime: a function of the math library (`math`) they call that the MSVC runtime
    defines no label of (`labels`, `runtime_labels`) for a width, by the name that width's compiler
    calls it by (`X86_WIDENED`), one finding a width."""
    source = MSVC_RUNTIME_LABELS.relative_to(ROOT).as_posix()
    findings = []
    for name in sorted(set(needs) & math):
        for arch in ARCHES:
            asked = X86_WIDENED.get(name, name) if arch == "x86" else name
            if asked not in labels[arch]:
                findings.append(f"{needs[name]} calls {name}, which the {arch} DLL asks of the C runtime as "
                                f"{asked} and {source} defines no label of: its link without the C runtime "
                                f"leaves {asked} unresolved")
    return findings


def unwind_bytes(image: bytes) -> int:
    """The bytes of a PE image's exception directory (`.pdata`), the table of every function's
    unwind data that x64 requires and x86 has no form of."""
    return sum(size for name, size, _ in pe_sections(image) if name == ".pdata")


def ceiling_case(arch: str, multi: bool) -> str:
    """The ceiling case of the all-doors DLL of the width `arch` in zenoh-pico's multi-threaded arm
    (`multi`) or its single-threaded one."""
    case = f"{CEILING_STEMS[multi]}-{arch}"
    if CEILING_CASES.get(case) != arch:
        raise Refusal(f"no all-doors DLL is of the width {arch}")
    return case


def size_facts(manifest: dict, statement: object, table: dict, decl: dict) -> dict:
    """What a reading of the package whose manifest is `manifest` and whose build statement is
    `statement` (the one it carries, `package_statement`) measures, as this tree derives it:
    its ceiling case and width, and zenoh-pico built as the same build, every switch
    `wz_config.pico_reference` derives from the package's features (the size gate's and the host
    performance matrix's derivation) and every value switch its build statement's limits state
    otherwise than zenoh-pico's default (`reference_facts`), with the CMake platform of the width
    and `REFERENCE_CMAKE`.
    The case is the one of the threading arm the package's build statement states
    (`statement_multi_threaded`), each arm's package library read alike, and zenoh-pico is
    built in that arm: the switch of the arm (`THREAD_MACRO`) derived from the package's features
    must say the statement's arm.
    `table` is the feature table of wz-capi-pico, `decl` the declaration. A package of another form
    than the package form, a preset's package, one whose statement states no arm or one its
    features do not build, and one naming a feature the crate does not have, are refused."""
    arch = arch_of_target(manifest.get("target", ""))
    stdlib, form = stdlib_of(manifest), form_of(manifest)
    if form not in RELEASE_FORMS:
        raise Refusal(f"the ceiling holds the package DLL ({stdlib}, {', '.join(RELEASE_FORMS)}), "
                      f"and this package is {stdlib} {form}")
    if manifest.get("preset") is not None:
        raise Refusal(f"the ceiling holds the package DLL, and this package is "
                      f"{manifest['preset']}'s preset")
    features = manifest.get("features")
    if not isinstance(features, list) or not features or not all(isinstance(f, str) for f in features):
        raise Refusal("the package's manifest lists no features of its build")
    limits = statement_limits(statement, "the package's build statement")
    multi = statement_multi_threaded(statement)
    facts = reference_facts(arch, features, table, decl, limits)
    derived = facts["reference_switches"].get(THREAD_MACRO)
    if derived != int(multi):
        raise Refusal(f"the package's build statement states the {THREAD_WORDS[multi]} arm, and its features "
                      f"ask zenoh-pico for {THREAD_MACRO} {derived}: its reference would not be built in "
                      f"the package's arm")
    return {"case": ceiling_case(arch, multi), **facts}


def statement_limits(statement: object, said: str) -> dict[str, int]:
    """The number of every limit a build statement (`wz_config.conformance_statement`) states, by
    the limit's id. A statement that states none is refused (`said` names it): a build always
    states every limit, so a reference derived without them would be silently at the defaults."""
    rows = statement.get("limits") if isinstance(statement, dict) else None
    if (not isinstance(rows, list) or not rows
            or not all(isinstance(r, dict) and isinstance(r.get("id"), str) and isinstance(r.get("value"), int)
                       for r in rows)):
        raise Refusal(f"{said} states no limits of its build")
    return {r["id"]: r["value"] for r in rows}


def reference_facts(arch: str, features: list[str], table: dict, decl: dict, limits: dict[str, int]) -> dict:
    """The width `arch` of a DLL of `features` and the limits `limits` (limit id to number), and
    zenoh-pico built as its same build: every switch `wz_config.pico_reference` derives from the
    features for the width's target (a switch zenoh-pico's Windows port has not is off) and every
    value switch the limits state otherwise than zenoh-pico's default, at the build's number
    (`wz_config.pico_reference_values`), with the CMake platform of the width and
    `REFERENCE_CMAKE`. `table` is the feature table of wz-capi-pico, `decl` the
    declaration. A feature the crate does not have is refused."""
    try:
        enabled = wz_config.enabled_features(table, features)
    except KeyError as err:
        raise Refusal(f"the build names a feature this tree's {CRATE} does not have: {err}") from None
    return {"arch": arch, "vcvars": ARCHES[arch][1], "cmake_platform": CMAKE_PLATFORMS[arch],
            "features": sorted(features),
            "reference_switches": {**wz_config.pico_reference(decl, enabled, ARCHES[arch][0]),
                                   **wz_config.pico_reference_values(decl, limits)},
            "reference_cmake": list(REFERENCE_CMAKE), "reference_config": REFERENCE_CONFIG,
            "msvc_toolset": MSVC_TOOLSET, "cmake_version": CMAKE_VERSION}


def features_arm_refusal(plan: dict) -> str | None:
    """Why `--size-features` cannot grade the reading of `plan`, or None: the like-for-like library
    and every feature held apart over it are built from `LIKE_PROFILE`, of zenoh-pico's multi-threaded
    arm, so only a reading of the all-doors DLL of that arm is a same build of them. A reading of
    the single-threaded library is graded by `--size-judge` alone."""
    arch = plan.get("arch")
    if arch in ARCHES and plan.get("case") == ceiling_case(arch, True):
        return None
    return (f"the reading is of {plan.get('case')}, and the like-for-like library and the features over it "
            f"are read beside the all-doors DLL of the multi-threaded arm ({LIKE_PROFILE}): grade this "
            f"reading with --size-judge alone")


def plan_mismatch(plan: dict, facts: dict) -> list[str]:
    """The entries of a plan that differ from what this tree derives for its package (`size_facts`)."""
    return sorted(key for key, value in facts.items() if plan.get(key) != value)


# What of a plan is its reference: the width and the build of zenoh-pico, and not the case or the
# features of the DLL it was made for. A DLL is judged against a reading made for another only when
# these are the same for it.
REFERENCE_KEYS = ("arch", "vcvars", "cmake_platform", "reference_switches", "reference_cmake",
                  "reference_config", "msvc_toolset", "cmake_version")


def reference_mismatch(plan: dict, facts: dict) -> list[str]:
    """The entries of the reference `plan` was made with that differ from the one `facts`
    (`reference_facts` of another DLL) derive: none when that reading is a same build of it."""
    return sorted(key for key in REFERENCE_KEYS if plan.get(key) != facts.get(key))


def riders(decl: dict) -> dict[str, list[str]]:
    """Each capability that rides on others (its `rides_on_any` in the declaration) to its hosts:
    its code is built only beside one of them, so alone it builds nothing."""
    return {cid: list(cap["rides_on_any"]) for cid, cap in decl["caps"].items() if cap.get("rides_on_any")}


def ride_findings(rides: dict[str, list[str]]) -> list[str]:
    """What keeps a feature held apart that rides on others from being read over its hosts: a host
    that is not held apart too, whose library over the like-for-like one this lane never builds."""
    return [f"{feature} rides on {host}, which is not held apart: its bytes are read over the library "
            f"with {host}, which this lane builds only for a feature held apart"
            for feature, hosts in rides.items() if feature in HELD_APART
            for host in hosts if host not in HELD_APART]


def held_closure(caps: dict, on: set[str]) -> tuple[str, ...]:
    """The features held apart among `on` and what it implies, transitively (`caps`, the
    declaration's capabilities), in `HELD_APART`'s order: the one name of the library they make
    over the like-for-like one, however the features that make it are listed."""
    brought = wz_config.closure(caps, set(on))
    return tuple(feature for feature in HELD_APART if feature in brought)


def case_bases(caps: dict, rides: dict[str, list[str]]) -> dict[str, list[tuple[str, ...]]]:
    """Each feature held apart to the libraries over the like-for-like one its bytes are read over
    (owner, 2026-12-03): the features held apart it implies, transitively, and, for a feature that
    rides on others (`rides`, `riders`), each of its hosts with what that host implies, one base
    per host. What the feature adds over a base is the text of the base with the feature less the
    base's own, so a row counts the bytes of its own feature alone and none of a feature it brings,
    which that feature's own row counts."""
    bases = {}
    for feature in HELD_APART:
        implied = wz_config.closure(caps, {feature}) - {feature}
        hosts = rides.get(feature) or [None]
        bases[feature] = [held_closure(caps, implied | ({host} if host else set())) for host in hosts]
    return bases


def base_findings(bases: dict[str, list[tuple[str, ...]]]) -> list[str]:
    """What keeps a feature held apart from being read over a base: a base that holds the feature
    itself (what it implies implies it again), over which it adds nothing."""
    return [f"{feature} is read over {library_name(base)}, which holds {feature} already: what it "
            f"implies implies it again"
            for feature, feature_bases in bases.items() for base in feature_bases if feature in base]


def with_feature(base: tuple[str, ...], feature: str) -> tuple[str, ...]:
    """The library `base` with `feature` over it, named as `held_closure` names it."""
    return tuple(held for held in HELD_APART if held in base or held == feature)


def library_name(library: tuple[str, ...]) -> str:
    """How a library over the like-for-like one is named in a line of the lane."""
    return f"{LIKE_PROFILE} with {', '.join(library)}" if library else LIKE_PROFILE


def kept_library_dir(library: tuple[str, ...]) -> str:
    """The directory under `SIZE_LIBRARIES` that `--size-features` keeps `library`'s DLL and PDB in:
    the like-for-like profile and each feature held apart over it, joined by `+`, a name every file
    system the lane runs on takes and one per library (`held_closure` orders its features)."""
    return "+".join((LIKE_PROFILE, *library))


def kept_after(red: set[str]) -> set[str]:
    """The libraries `--size-features` keeps once every row is graded: each a red row reads, and the
    like-for-like twin whatever it read, whose DLL and PDB the Platform job uploads on every
    run, so the twin is read by area (`size_ledger_gate.py --explain --dll`) without a build."""
    return set(red) | {kept_library_dir(())}


def build_width(libraries: int, env: Mapping[str, str], given: wz_jobs.Limits) -> tuple[int, int]:
    """How many of `libraries` builds run at once in a run given `given`, and the cargo jobs of each:
    the cores and the memory the run was given bound them (`wz_jobs.derive`: `LIBRARY_BUILD_MB` for one
    build and `LIBRARY_BESIDE_MB` for each beside it), and the cores are shared among them. A library's
    link is one thread, so builds side by side are what keeps the cores busy."""
    if given.memory_mb is not None:
        given = given._replace(memory_mb=max(0, given.memory_mb - LIBRARY_BUILD_MB + LIBRARY_BESIDE_MB))
    at_once, _, _ = wz_jobs.derive(env.get(wz_jobs.JOBS_ENV), env.get(wz_jobs.GRANT_ENV), given, LIBRARY_BESIDE_MB)
    width = max(1, min(libraries, at_once, MOST_PLACES))
    return width, max(1, -(-wz_jobs.cores(env, given) // width))


def memory_lines(memory: Mapping[tuple[str, ...], int | None]) -> list[str]:
    """The most one of a run's builds held (`memory`, by library) against what one is counted at
    (`LIBRARY_BUILD_MB`)."""
    read = [(held, library_name(library)) for library, held in memory.items() if held is not None]
    if not read:
        return [f"what its {len(memory)} builds held was not read"] if memory else []
    most, by = max(read)
    return [f"a build is counted at {LIBRARY_BUILD_MB} MB and the most one of {len(read)} held is {most} MB ({by})"
            + (", which is more: a run of several may pass its reservation" if most > LIBRARY_BUILD_MB else "")]


def build_places(first: pathlib.Path, width: int) -> list[pathlib.Path]:
    """The target directories `width` builds run in at once: `first`, and others beside it. Two cargos
    never share one, since the second would wait for the first. Each name is as long as `first`'s: the
    path of a file a build script wrote is in the library's constants, so a library measured in a
    directory of a longer name would read larger."""
    return [first, *(first.with_name(f"{first.name[:-2]}{at:02d}") for at in range(1, width))]


class Places:
    """The target directories of a run, each lent to one build at a time."""

    def __init__(self, directories: list[pathlib.Path]) -> None:
        self._free: queue.SimpleQueue[pathlib.Path] = queue.SimpleQueue()
        for directory in directories:
            self._free.put(directory)

    @contextlib.contextmanager
    def one(self) -> Iterator[pathlib.Path]:
        """A directory no other build has, until the caller is done with it. There is one for each build
        a run makes at once, so asking for one more is the run's own mistake, and `queue.Empty`."""
        directory = self._free.get_nowait()
        try:
            yield directory
        finally:
            self._free.put(directory)


Item = TypeVar("Item")
Made = TypeVar("Made")


@contextlib.contextmanager
def side_by_side(items: list[Item], places: Places, make: Callable[[Item, pathlib.Path], Made],
                 pool: concurrent.futures.Executor | wz_jobs.SerialPool
                 ) -> Iterator[dict[Item, concurrent.futures.Future[Made]]]:
    """`make(item, place)` of each item on `pool`, which runs no more at once than `places` has; every
    item's future, which holds what `make` returned or raised, so the caller reads them in its own order.
    Leaving it starts no further item and waits for the ones running."""
    def one(item: Item) -> Made:
        with places.one() as place:
            return make(item, place)

    try:
        yield {item: pool.submit(one, item) for item in items}
    finally:
        pool.shutdown(wait=True, cancel_futures=True)


def whole_path(path: pathlib.Path, windows: bool = sys.platform == "win32") -> pathlib.Path:
    """The absolute `path` as a program on Windows opens it whatever its length: one of more than
    `PATH_LIMIT` characters is not found there by its plain name on a host that does not turn long paths
    on, and a submodule's documents are named that long under a build machine's checkout."""
    return type(path)(f"\\\\?\\{path}") if windows else path


def source_word(path: pathlib.Path) -> str:
    """What `sources_digest` counts of the file or link `path`: a file's content; a link's text, with the
    content of the file it leads to. One that leads to a directory, or to nothing, has its text alone:
    opening a directory is refused on every system, as another error on each."""
    link = os.readlink(path) if path.is_symlink() else None
    said = hashlib.sha256()
    try:
        with open(path, "rb") as f:
            while block := f.read(1 << 20):
                said.update(block)
    except OSError:
        if link is None:
            raise
        return f"a link to {link}, no file"
    return said.hexdigest() if link is None else f"a link to {link}, {said.hexdigest()}"


def sources_digest(root: pathlib.Path, products: pathlib.Path) -> str:
    """One SHA-256 over every file under `root` a build of the library may read, by its path
    (`source_word`): all of them but those of `UNBUILT_DIRS`, cargo's `products` and the bytecode Python
    writes. A build script reads files of the tree cargo is told nothing of, so no file is left out
    because no crate names it. The files a link to a directory leads to are counted where they stand in
    the tree. Such a link is listed among the directories or among the files, by system."""
    digest = hashlib.sha256()
    root, products = whole_path(root), whole_path(products)
    for directory, names, files in os.walk(root):
        here = pathlib.Path(directory)
        left_out = {"__pycache__"} | (UNBUILT_DIRS if here == root else frozenset())
        names[:] = sorted(name for name in names if name not in left_out and here / name != products)
        links = [name for name in names if (here / name).is_symlink()]
        names[:] = [name for name in names if name not in links]
        for name in sorted([*files, *links]):
            path = here / name
            digest.update(f"{path.relative_to(root).as_posix()}\0{source_word(path)}\n"
                          .encode("utf-8", "surrogateescape"))
    return digest.hexdigest()


def library_key(sources: str, command: list[str], place: pathlib.Path, env: Mapping[str, str],
                toolchain: str) -> str:
    """The name a library is kept under (`LibraryCache`), one SHA-256 of what its build reads: the tree's
    `sources_digest`, the cargo `command` with no target directory, the directory `place` the target
    directories are in (a path of it is in the library), the settings of `env` that reach the code and
    each variable of wz's own but `RUN_VARIABLES`, and what built it (`toolchain`)."""
    reach = {name: value for name, value in env.items()
             if build_normalization.codegen_setting(name) or name in ("CARGO_HOME", "VCToolsVersion")
             or (name.startswith("WZ_") and name not in RUN_VARIABLES)}
    return hashlib.sha256(json.dumps([sources, command, str(place), reach, toolchain],
                                     sort_keys=True).encode("utf-8")).hexdigest()


def library_cache_root(env: Mapping[str, str], home: pathlib.Path) -> pathlib.Path:
    """`LIBRARY_CACHE` under the user cache: `$XDG_CACHE_HOME` where it is absolute, else `~/.cache`."""
    xdg = pathlib.Path(env.get("XDG_CACHE_HOME", ""))
    return (xdg if xdg.is_absolute() else home / ".cache") / LIBRARY_CACHE


@dataclass(frozen=True)
class LibraryCache:
    """The libraries kept in `root` by their `library_key`, at most `limit` bytes of them: the DLL and
    the PDB of each in one zip, written whole under another name and renamed, whose own checksums say
    it is what was written. Nothing here fails a run: a library that cannot be kept, or read back whole, is
    one that is built again."""
    root: pathlib.Path
    limit: int

    def take(self, key: str, directory: pathlib.Path) -> bool:
        """Whether the library of `key` was kept, its files written into `directory`."""
        path = self.root / f"{key}.zip"
        try:
            with zipfile.ZipFile(path) as kept:
                directory.mkdir(parents=True, exist_ok=True)
                for name in (f"{LIBRARY}.dll", f"{LIBRARY}.pdb"):
                    with kept.open(name) as held, open(directory / name, "wb") as out:
                        shutil.copyfileobj(held, out)
            os.utime(path)
        except (OSError, KeyError, EOFError, zipfile.BadZipFile, zlib.error):
            return False
        return True

    def keep(self, key: str, directory: pathlib.Path) -> None:
        """Keep the library in `directory` as `key`'s, then let go of the ones used longest ago past
        `limit`. One another run is reading is let go by a later run, where the system refuses it now."""
        part = self.root / f"{key}.{os.getpid()}.part"
        with contextlib.suppress(OSError):
            self.root.mkdir(parents=True, exist_ok=True)
            try:
                with zipfile.ZipFile(part, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as kept:
                    for name in (f"{LIBRARY}.dll", f"{LIBRARY}.pdb"):
                        kept.write(directory / name, name)
                os.replace(part, self.root / f"{key}.zip")
            finally:
                part.unlink(missing_ok=True)
            held = 0
            for used, size, path in sorted(((at.st_mtime, at.st_size, path) for path in self.root.glob("*.zip")
                                            for at in (path.stat(),)), reverse=True):
                held += size
                if held > self.limit:
                    with contextlib.suppress(OSError):
                        path.unlink()


def explain_lines(case: str, base: str, over: str) -> list[str]:
    """The runs that read where the bytes of the row `case` are, from the libraries `--size-features`
    kept (`SIZE_LIBRARIES`, relative to the reading directory): `size_ledger_gate.py --explain
    --dll` of the base `base`, then of the library `over` it read the feature in, both under the
    case's id, so the second report is printed against the first and both are kept as JSON. The
    twin's row, read over no base, is one run."""
    libraries = (base,) if base == over else (base, over)
    return [f"python3 scripts/lib/size_ledger_gate.py --explain --dll "
            f"{SIZE_LIBRARIES}/{library}/{LIBRARY}.dll {case}"
            for library in libraries]


def feature_builds(bases: dict[str, list[tuple[str, ...]]]) -> list[tuple[str, ...]]:
    """The libraries `--size-features` builds for a width, each named by the features held apart
    over the like-for-like library (`held_closure`): the like-for-like library and, for each feature
    of `HELD_APART` in its order, each base it is read over (`case_bases`) and that base with it,
    each library once, so a base that is another feature's own library is built for both. They are
    built fewest features first, in that order among as many, so every base is built before any
    library over it, whichever feature first named it."""
    libraries: list[tuple[str, ...]] = [()]
    for feature in HELD_APART:
        for base in bases[feature]:
            for library in (base, with_feature(base, feature)):
                if library not in libraries:
                    libraries.append(library)
    return sorted(libraries, key=len)


def provided(decl: dict) -> dict[str, list[str]]:
    """Each capability a provider brings (its `provided_by` in the declaration) to its providers."""
    return {cid: list(cap["provided_by"]) for cid, cap in decl["caps"].items() if cap.get("provided_by")}


def door_findings(release: list[str], like: list[str], providers: dict[str, list[str]],
                  behaviours: tuple[str, ...] = RELEASE_BEHAVIOURS) -> list[str]:
    """What keeps the all-doors DLL's features `release` from being the like-for-like library's
    `like` and exactly the features held apart, `RELEASE_DOORS` and `behaviours`
    (`RELEASE_BEHAVIOURS` unless a test names others): a feature of the like-for-like library the
    all-doors DLL has not, a feature it has over it with no rows, and a feature with rows it
    has not. A feature a provider brings (`providers`, from `provided`) has no build without
    one, so it is no finding over the twin while a provider of it is held apart or is itself so
    carried: its bytes are that provider's row's. A door's link may bring what the link provides
    (`tls-mbedtls` brings `link-tls`, which brings the TLS policies' code), so the carrying is
    followed down the chain."""
    held_apart = RELEASE_DOORS + tuple(behaviours)
    over = [feature for feature in release if feature not in like]
    carried: set[str] = set()
    bearers = set(held_apart)
    while True:
        more = {feature for feature in over if feature not in bearers
                and set(providers.get(feature, [])) & set(over) & bearers}
        if not more:
            break
        carried |= more
        bearers |= more
    findings = [f"{LIKE_PROFILE} has {feature}, which the all-doors DLL has not: it is no twin of "
                f"the all-doors DLL" for feature in like if feature not in release]
    findings += [f"the all-doors DLL has {feature} over {LIKE_PROFILE}, a feature with no rows: "
                 f"add it to RELEASE_DOORS (a door, `zext_*`) or RELEASE_BEHAVIOURS (a behaviour of "
                 f"every session) with a row of each width"
                 for feature in over if feature not in held_apart and feature not in carried]
    findings += [f"{feature} has rows, and the all-doors DLL does not have it over {LIKE_PROFILE}: "
                 f"take it out of {'RELEASE_DOORS' if feature in RELEASE_DOORS else 'RELEASE_BEHAVIOURS'} "
                 f"with its rows" for feature in held_apart if feature not in over]
    return findings


def size_findings(facts: dict, wz_image: bytes, pico_image: bytes, header: str,
                  cache: dict) -> tuple[list[str], list[str]]:
    """The findings and the notes of a reading of the all-doors DLL `wz_image` against zenoh-pico's
    `pico_image`, built as `facts` asks: both of the width's machine, both written by one version
    of the linker, both holding unwind data or neither, and the reference configured with every
    CMake argument it was asked (`cache`, the entries of its CMake cache). With a finding the two
    texts are no figure a row is set from or graded by. A switch zenoh-pico built otherwise than
    asked (`header`, the config.h it generated) is a note, as the size gate prints it on Linux: the
    derivation's to answer, not the reading's."""
    findings: list[str] = []
    notes: list[str] = []
    arch = facts["arch"]
    sides = {"the all-doors DLL": wz_image, "the zenoh-pico reference": pico_image}
    linkers: dict[str, str] = {}
    for side, image in sides.items():
        machine, linkers[side] = pe_header(image)
        if machine != MACHINES[arch]:
            findings.append(f"{side} is built for the machine {machine:#06x}, not {arch}'s "
                            f"{MACHINES[arch]:#06x}")
    if len(set(linkers.values())) != 1:
        findings.append("the two DLLs were written by two linkers ("
                        + ", ".join(f"{side} by a linker of version {version}"
                                    for side, version in linkers.items())
                        + "): a ratio of two links is not a ratio of one build")
    unwind = {side: unwind_bytes(image) for side, image in sides.items()}
    if len({bool(size) for size in unwind.values()}) != 1:
        findings.append("one DLL holds unwind data and the other none ("
                        + ", ".join(f"{side} .pdata={size}" for side, size in unwind.items())
                        + "): the two were not built under one rule")
    for argument in facts["reference_cmake"]:
        key, _, value = argument.removeprefix("-D").partition("=")
        if cache.get(key) != value:
            findings.append(f"the reference's CMake cache holds {key}={cache.get(key)!r} where it was "
                            f"asked {value!r}")
    on, _ = wz_config.pico_flag_states(header)
    asked = facts["reference_switches"]
    refused = [s for s, v in asked.items() if s.startswith("Z_FEATURE_") and (s in on) != bool(v)]
    values = {s: v for s, v in asked.items() if not s.startswith("Z_FEATURE_")}
    if values:
        macros = wz_config.pico_value_macros(wz_config.PICO_CONFIG_IN.read_text(encoding="utf-8"))
        refused += wz_config.pico_unstated_values(values, header, macros)
    refused = sorted(refused)
    if refused:
        notes.append(f"zenoh-pico built {', '.join(refused)} otherwise than asked, so the two builds "
                     f"differ there")
    return findings, notes


# ---------------------------------------------------------------------------
# The build (a Windows host with the MSVC toolchain)
# ---------------------------------------------------------------------------


def trace(cmd: list[str]) -> None:
    """The command about to run, on standard error as a shell's trace is: a diagnostic, never part of
    what a caller reads from standard output (`pico_upstream_programs.py --list`'s ids)."""
    print("+ " + " ".join(cmd), file=sys.stderr, flush=True)


class JobLimits(ctypes.Structure):
    """Windows' JOBOBJECT_EXTENDED_LIMIT_INFORMATION, each member by its size: the first eight are its
    JOBOBJECT_BASIC_LIMIT_INFORMATION, `io` its IO_COUNTERS."""

    _fields_ = (("process_time", ctypes.c_int64), ("job_time", ctypes.c_int64), ("flags", ctypes.c_uint32),
                ("least_set", ctypes.c_size_t), ("most_set", ctypes.c_size_t), ("processes", ctypes.c_uint32),
                ("affinity", ctypes.c_size_t), ("priority", ctypes.c_uint32), ("scheduling", ctypes.c_uint32),
                ("io", ctypes.c_uint64 * 6), ("process_memory", ctypes.c_size_t), ("job_memory", ctypes.c_size_t),
                ("process_peak", ctypes.c_size_t), ("job_peak", ctypes.c_size_t))


# JobObjectExtendedLimitInformation, and JOB_OBJECT_LIMIT_JOB_MEMORY of its flags.
JOB_LIMITS = 9
JOB_MEMORY_FLAG = 0x200


@contextlib.contextmanager
def tree_memory(process: subprocess.Popen) -> Iterator[Callable[[], int | None]]:
    """The most memory, in MB, `process` and every program it starts have committed at once, asked until it
    is left: None where the system does not say, which is every system but Windows. They run in a job of
    their own, inside whatever job this process is in, whose limit, past any machine's memory, is what has
    Windows count it. It is a reading of a build, so nothing here fails one."""
    if sys.platform != "win32" or ctypes.sizeof(ctypes.c_size_t) < 8:
        yield lambda: None
        return
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateJobObjectW.restype = ctypes.c_void_p
    job = ctypes.c_void_p(kernel.CreateJobObjectW(None, None))
    limits = JobLimits(flags=JOB_MEMORY_FLAG, job_memory=1 << 40)
    counted = bool(job.value) and bool(kernel.SetInformationJobObject(
        job, JOB_LIMITS, ctypes.byref(limits), ctypes.sizeof(limits))) and bool(
        kernel.AssignProcessToJobObject(job, ctypes.c_void_p(int(process._handle))))

    def most() -> int | None:
        read = JobLimits()
        if not counted or not kernel.QueryInformationJobObject(job, JOB_LIMITS, ctypes.byref(read),
                                                               ctypes.sizeof(read), None):
            return None
        return read.job_peak >> 20

    try:
        yield most
    finally:
        if job.value:
            kernel.CloseHandle(job)


def run(cmd: list[str], cwd: pathlib.Path, env: dict[str, str] | None = None, held: bool = False,
        took: Callable[[int | None], None] | None = None) -> str:
    """What `cmd` printed on standard output; a failure is refused. `held`: what it says on standard
    error is printed in one piece once it ends, so commands run side by side are read apart. `took` is
    told the most memory it held, failed or not (`tree_memory`)."""
    trace(cmd)
    # The tools read here (cargo, git) write UTF-8; without `encoding` Python decodes a pipe with the
    # host's code page (cp1252 on a hosted Windows runner) and a single byte of another script ends
    # the build (2026-11-21: `cargo metadata`, byte 0x81).
    # A compiler a build script runs may say its own words in that code page, which are only shown.
    with subprocess.Popen(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE if held else None,
                          encoding="utf-8", errors="replace" if held else "strict") as proc, tree_memory(proc) as most:
        try:
            said, complained = proc.communicate()
        except BaseException:
            proc.kill()
            raise
        if took is not None:
            took(most())
    if complained:
        print(complained, end="", file=sys.stderr, flush=True)
    if proc.returncode != 0:
        raise Refusal(f"`{' '.join(cmd[:3])}` failed with exit status {proc.returncode}")
    return said


def members_metadata_command(manifest: pathlib.Path) -> list[str]:
    """The `cargo metadata` of the members of the workspace of `manifest` alone, held to the
    workspace's lock as the package's builds are: a stale lock fails the reading and is not written
    into the tree. The graph's readings are the packaging rule's (`build_normalization.metadata_command`)."""
    return ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked", "--manifest-path", str(manifest)]


def resolve_profile(decl: dict, profile: str, extra: tuple[pathlib.Path, ...] = (), ext: bool = True) -> dict:
    """The build of the registered profile `profile` (`resolve_build`), with the fragments `extra`
    merged after it by `resolve_profile_at`'s rule (a run's own values of the build's limits). A
    name `profile_input.registered` refuses is refused."""
    return resolve_profile_at(decl, profile_input.registered(profile), extra, ext)


def resolve_profile_file(decl: dict, path: pathlib.Path, extra: tuple[pathlib.Path, ...] = (),
                         ext: bool = True) -> dict:
    """The build of a profile kept outside this tree (`--profile-file PATH`), named by its file's
    stem and read as a registered profile is, with the fragments `extra` merged after it
    (`resolve_profile_at`, which states the rule of their order and overlap). Which extensions a
    packaged library turns on is the input of the repository that packages it, as its library's name
    is (`Naming`): wz registers only the combinations its own lanes build. A file
    `profile_input.kept_outside` refuses is refused, and so is one whose library, read with every
    fragment merged, may not be packaged (`profile_input.refuse_unshippable`)."""
    profile = profile_input.kept_outside(path)
    plan = resolve_profile_at(decl, profile, extra, ext)
    profile_input.refuse_unshippable(profile, plan["features"],
                                     wz_config.manifest_features(wz_config.MANIFESTS["pico"]))
    return plan


def ext_environment(decl: dict, kconf, env_lines: list[str], features: list[str]) -> dict[str, str]:
    """The environment the split form's additional library (`EXT_CRATE`) is built in, for the
    configuration `kconf` whose library is built with `features` in `env_lines`: the library's
    limits, and the policies as the additional library's own session core carries them
    (`wz_config.linked_policy_env`). That crate links the session core for itself, with the
    capabilities its features reach (`wz_config.linked_session_core`), so the library's policy
    environment, written for the capabilities the library carries, would state values a build
    without their code refuses. A policy both carry runs at the configuration's value in both."""
    declared = set(wz_config.manifest_features(CRATES / EXT_CRATE / "Cargo.toml")) - {"default"}
    try:
        carries = wz_config.linked_session_core(EXT_CRATE, ext_features(features, declared))
        policies = wz_config.linked_policy_env(decl, kconf, carries)
    except (KeyError, ValueError) as err:
        raise Refusal(f"the additional library's environment: {err}") from err
    limits = [line for line in env_lines if not line.startswith(POLICY_PREFIX)]
    env = parse_env_lines(limits + policies)
    findings = wz_config.linked_route_findings(decl, kconf, carries, env)
    if findings:
        raise Refusal("the additional library's environment: " + "; ".join(findings))
    return env


def resolve_profile_at(decl: dict, given: profile_input.Profile, extra: tuple[pathlib.Path, ...] = (),
                       ext: bool = True) -> dict:
    """The build of the profile `given`, with the fragments `extra` merged after it: its features, the
    environment of its limits and policies, that of the additional library (`ext`, `resolve_build`), its conformance statement, which names the files it was
    derived from in the order they were merged, and what its manifest says of a profile kept outside
    this tree (`profile_file`: `profile_input.record`, of the profile's own file alone).

    The order and overlap of fragments. The base original's defconfig is merged first, then the
    profile, then each fragment in the order it is given; every one of them names the same base.
    Where several state one symbol, the value of the last to state it stands, whatever the earlier
    ones state; a symbol only one states has that one's value, wherever it is among them. The values
    that stand are then held together: each must be the value the merged configuration gives its
    symbol, so a fragment that turns off what an earlier statement needs is refused until it, or a
    later one, withdraws that statement too. Nothing stated is dropped in silence."""
    profile, path = given.id, given.path
    refused = profile_input.abi_refusal(given, "pico")
    if refused:
        raise Refusal(refused)
    for fragment in extra:
        if not fragment.is_file():
            raise Refusal(f"`{fragment}` is no fragment to merge after the profile {profile} (no such file)")
    try:
        kconf = wz_config.resolve([path, *extra])
        # The limits and policies the one resolver gives the build (`wz_config.resolved_build`),
        # and the patches every cargo run of it takes; its feature arguments are the ABI crate's,
        # which the library names through its dependency (`library_args`).
        _, env_lines = wz_config.resolved_build(decl, "pico", kconf, [path, *extra])
        patches = wz_config.resolved_patches(kconf, [path, *extra])
        # The profile's capabilities on the engine it chose, as `--resolve-features pico` prints them.
        features = wz_config.resolved_features(decl, "pico", kconf)
    except wz_config.PresetError as err:
        raise Refusal(f"profile {profile} does not resolve: {err}") from err
    statement = wz_config.resolved_statement(decl, "pico", kconf,
                                             {"kind": "presets", "inputs": [path.name, *(p.name for p in extra)]})
    return {"features": features, "env": parse_env_lines(env_lines), "patches": patches,
            **({"ext_env": ext_environment(decl, kconf, env_lines, features)} if ext else {}), "statement": statement,
            "profile": profile, "profile_file": profile_input.record(given), "preset": None, "with": [],
            "word": profile, "said": f"profile `{profile}`"}


def resolve_preset(decl: dict, original: str, with_features: tuple[str, ...] = (), ext: bool = True) -> dict:
    """The build of `original`'s own default build in wz (`resolve_build`): its defconfig alone,
    resolved strictly by the pinned interpreter with no preset merged onto it, as a host bench
    resolves arm W (`wz_config.pico_bench_configuration`), and read as `resolve_profile` reads a
    profile: the limits and policies it gives the build, and its capabilities on the engine it
    chooses; with `with_features` (`--with`), those features of wz-capi-pico over it and nothing else, as
    `perf_matrix.py wz-arm --features` builds a bench arm over the preset. An original not built through
    the pico ABI, a feature the crate does not have and one the preset already has are refused."""
    if original not in PRESETS:
        raise Refusal(f"`{original}` is no original built through the pico ABI ({', '.join(PRESETS)})")
    defconfig = wz_config.defconfig_path(original)
    try:
        kconf = wz_config.resolve([], original=original)
        _, env_lines = wz_config.resolved_build(decl, "pico", kconf)
        patches = wz_config.resolved_patches(kconf)
        features = wz_config.resolved_features(decl, "pico", kconf)
    except wz_config.PresetError as err:
        raise Refusal(f"{defconfig.name} does not resolve: {err}") from err
    statement = wz_config.resolved_statement(decl, "pico", kconf, {"kind": "presets", "inputs": [defconfig.name]})
    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    for feature in with_features:
        if feature not in table:
            raise Refusal(f"`{feature}` is no feature of wz-capi-pico, so `--with` cannot add it")
        if feature in features:
            raise Refusal(f"{original}'s preset already has `{feature}`, so `--with` adds nothing")
    added = list(with_features)
    said = f"the library's default build for the preset `{original}`"
    return {"features": [*features, *added], "env": parse_env_lines(env_lines), "patches": patches,
            **({"ext_env": ext_environment(decl, kconf, env_lines, [*features, *added])} if ext else {}),
            "statement": statement,
            "profile": None, "profile_file": None, "preset": original, "with": added,
            "word": preset_word(original, added),
            "said": said + (f" with {', '.join(added)}" if added else "")}


def resolve_build(decl: dict, option: str, name: str, with_features: tuple[str, ...] = (), ext: bool = True) -> dict:
    """The build `--build`'s `--profile ID` (`resolve_profile`), `--profile-file PATH`
    (`resolve_profile_file`) or `--preset ORIGINAL` (`resolve_preset`, with the features `--with` adds) names: its features, the environment of its limits
    and policies, its conformance statement, the `profile` and `preset` its manifest states (one of them
    None), the features added to a preset (`with`), the `word` its package's name gives it and what it is
    in words (`said`). `--with` beside a profile is refused: a profile's build is its own. With `ext`,
    `ext_env` is the environment of the split form's additional library (`ext_environment`), which is read
    of the manifest of every crate that library reaches; a reader of the library alone asks for none."""
    if option not in BUILD_OPTIONS:
        raise Refusal(f"`{option}` names no build ({', '.join(BUILD_OPTIONS)})")
    if option != "--preset" and with_features:
        raise Refusal("`--with` adds features to a preset; a profile's build is its own")
    if option == "--profile":
        return resolve_profile(decl, name, ext=ext)
    if option == "--profile-file":
        return resolve_profile_file(decl, pathlib.Path(name), ext=ext)
    return resolve_preset(decl, name, with_features, ext)


def build_digest(build: dict, stdlib: str = "nostd") -> str:
    """The digest of what a build compiles: its resolved features, the environment of its limits and
    policies, and its standard library, and nothing of the route that named it, so a build made with
    flags beside these (an instrumented one) is the package library's own exactly when its digest is
    that of the profile's `resolve_profile`. A build of the features alone (no limit or policy set)
    is another digest."""
    body = {"features": sorted(set(build["features"])), "env": dict(sorted(build["env"].items())),
            "stdlib": stdlib}
    return hashlib.sha256(json.dumps(body, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def arm_header(decl: dict, features: list[str], env: dict[str, str], platform: str) -> str:
    """zenoh-pico's config.h of the build of exactly `features`, with the limits `env` states,
    rendered for `platform` (a declared platform's id; `wz_config.pico_config_header`): a header
    is always the one a program on some platform compiles against."""
    try:
        table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
        enabled = wz_config.enabled_features(table, features)
        header = wz_config.pico_config_header(decl, enabled, env, platform=platform)
    except (KeyError, ValueError, OSError) as err:
        raise Refusal(f"the header of the library's arm did not render: {err}") from err
    conflicts = wz_config.pico_header_conflicts(decl, "pico", header)
    if conflicts:
        raise Refusal("the rendered header does not read back as the build: " + "; ".join(conflicts))
    return header


def width_statement(decl: dict, plan: dict, arch: str) -> dict:
    """The conformance statement of the build `plan` resolves for the width `arch`: the plan's own,
    which is a 64-bit library's, with each limit the build takes another default of on a target of
    32-bit addresses (`[limit.narrow]`) as that library has it, so the statement a package carries
    is the one its library answers (`wz_config.env_statement`)."""
    try:
        platform = wz_config.platform_of_triple(decl, ARCHES[arch][0])
        width = wz_config.platform_width_env(decl, platform)
        if not wz_config.narrow_addresses(width):
            return plan["statement"]
        # A preset's statement is of its own build, without what `--with` adds to it.
        own = [feature for feature in plan["features"] if feature not in plan["with"]]
        return wz_config.env_statement(decl, "pico", own, {**plan["env"], **width},
                                       plan["statement"]["derived_from"])
    except ValueError as err:
        raise Refusal(f"the statement of the {arch} library: {err}") from err


def package_header(decl: dict, features: list[str], env: dict[str, str], arch: str) -> str:
    """The `zenoh-pico/config.h` a package of `arch` carries: the arm's header (`arm_header`)
    rendered for the declared platform of that width, so a switch zenoh-pico's Windows port has not
    is 0 in it, as in zenoh-pico's own Windows header, and the capability of this library it names
    is stated by its own macro."""
    try:
        platform = wz_config.platform_of_triple(decl, ARCHES[arch][0])
    except ValueError as err:
        raise Refusal(f"the {arch} package's target is no declared platform: {err}") from err
    return arm_header(decl, features, env, platform)


def with_selection(options: list[str]) -> tuple[list[str], tuple[str, ...]]:
    """`--build`'s options without `--with F` (at most once, F one or more feature names joined by commas),
    and the features it names, none when it is not given. `--with` given twice, without its value, or with
    an empty name or a name twice is refused."""
    rest: list[str] = []
    added: tuple[str, ...] | None = None
    words = list(options)
    while words:
        word = words.pop(0)
        if word != "--with":
            rest.append(word)
            continue
        if added is not None or not words:
            raise Refusal("`--with` is given once, with the features it adds (--with F[,F...])")
        added = tuple(words.pop(0).split(","))
        if not all(added) or len(set(added)) != len(added):
            raise Refusal(f"`--with {','.join(added)}` names no feature, or one twice")
    return rest, added or ()


@dataclass(frozen=True)
class Layout:
    """How the one library's code is laid out: by the `plan` of its build or the `lines` of a list, each read from
    `path` with `digest` its bytes' SHA-256, or, where `path` is None, as the linker orders it (`--first-link`)."""

    path: pathlib.Path | None = None
    digest: str = ""
    lines: tuple[str, ...] = ()
    plan: run_text.BuildPlan | None = None


def read_plan(path: pathlib.Path) -> Layout:
    """The `Layout` by the plan in the file `path` (`run_text.read_build_plan`), refused when it is none."""
    try:
        data = path.read_bytes()
        plan = run_text.read_build_plan(data.decode("utf-8"))
    except (OSError, UnicodeDecodeError, run_text.Refused) as err:
        raise Refusal(f"{path} is no plan of a build (`{PLAN_OPTION} PLAN` makes one on a Linux host): {err}") from err
    return Layout(path, hashlib.sha256(data).hexdigest(), plan.lines, plan)


def layout_selection(options: list[str]) -> tuple[list[str], Layout | None]:
    """`--build`'s options without the one that says how the one library's code is laid out, and the `Layout` it
    names, None when none is given. Two of them, one twice or without the file it names, and a file that is not
    what its option takes are refused."""
    rest: list[str] = []
    named: Layout | None = None
    words = list(options)
    while words:
        word = words.pop(0)
        if word not in (PLAN_OPTION, RUN_TEXT_OPTION, FIRST_LINK_OPTION):
            rest.append(word)
            continue
        if named is not None or (word != FIRST_LINK_OPTION and not words):
            raise Refusal(f"one of `{PLAN_OPTION} PLAN`, `{RUN_TEXT_OPTION} LIST` and `{FIRST_LINK_OPTION}` is given, "
                          "once, with the file it names")
        if word == FIRST_LINK_OPTION:
            named = Layout()
            continue
        path = pathlib.Path(words.pop(0)).resolve()
        if word == PLAN_OPTION:
            named = read_plan(path)
            continue
        try:
            text, lines = capi_library_build.run_text_lines(path)
        except capi_library_build.Refusal as err:
            raise Refusal(str(err)) from err
        named = Layout(path, hashlib.sha256(text.encode("utf-8")).hexdigest(), tuple(lines))
    return rest, named


def layout_refusal(layout: Layout | None, form: str) -> str | None:
    """Why a library of `form` is not built as `layout` says, or None: the one library is given how its code is laid
    out, and the split form's two, which keep the linker's order, are given nothing."""
    if form != "single":
        return (f"the {form} form's DLLs keep the linker's order: it takes no {PLAN_OPTION}, {RUN_TEXT_OPTION} or "
                f"{FIRST_LINK_OPTION}") if layout is not None else None
    return (f"the DLL's code is laid out by the plan of its build, and none is given: make it on a Linux host "
            f"(`{PLAN_OPTION} PLAN` and the options that name the build) and give it here, or a repository's own "
            f"list (`{RUN_TEXT_OPTION} LIST`); a build nothing ships names `{FIRST_LINK_OPTION}`"
            ) if layout is None else None


def plan_refusal(plan: run_text.BuildPlan, source: str, build_of: str, crate: str) -> str | None:
    """Why `plan` is not of the build `build_of` (`build_digest`) of the library of `crate` from `source`
    (`Source.word`), or None: a plan of another build names functions this one may not have, and lays out what is
    left of them without saying so."""
    differs = [f"{what} {of} and not {here}" for what, of, here in
               (("made from", plan.source, source), ("of the build", plan.build, build_of),
                ("of the crate", plan.crate, crate)) if of != here]
    return f"the plan is {'; '.join(differs)}: make it again of this build" if differs else None


def ordered_link(target: str, layout: Layout, link_map: pathlib.Path,
                 scratch: pathlib.Path) -> tuple[tuple[str, ...], dict]:
    """The arguments of the second link that lay the DLL out as `layout` says, by the names of its first link's map
    (`capi_library_build.ordered_link_args`, its refusal this module's), and what the manifest's `layout` says of it."""
    if layout.path is None:
        return (), {"by": "first-link"}
    try:
        args, placed = capi_library_build.ordered_link_args(
            target, layout.path, layout.lines, link_map, scratch,
            None if layout.plan is None else layout.plan.functions)
    except capi_library_build.Refusal as err:
        raise Refusal(str(err)) from err
    return args, {"by": "list" if layout.plan is None else "plan", "sha256": layout.digest, "lines": placed.lines,
                  "held": placed.held, **({} if placed.own is None else {"own_functions": placed.own})}


def layout_line(said: dict) -> str:
    """The manifest's `layout`, `said`, in words."""
    if said["by"] == "first-link":
        return "laid out by no plan (its first link)"
    own = said.get("own_functions")
    return (f"laid out by the {said['by']} {said['sha256'][:12]}: {said['held']} of its {said['lines']} line(s) name a "
            f"function of the DLL" + ("" if own is None else f"; {own} function(s) the traced library has not, "
                                      "Windows' own sockets and waits among them, stay in the linker's order"))


def layout_findings(manifest: dict) -> list[str]:
    """What keeps a package of the manifest `manifest` off a tag for how its DLL is laid out: a tag carries a library
    laid out by the plan of its own build."""
    said = manifest.get("layout")
    if not isinstance(said, dict) or said.get("by") != "plan":
        by = said.get("by") if isinstance(said, dict) else None
        return [f"its DLL is not laid out by the plan of its build ({by or 'its manifest does not say'}), and no tag "
                "carries it"]
    return []


def map_findings(listing: str, exports: list[str], underscored: bool) -> list[str]:
    """What keeps the map `listing` of a DLL's first link from ordering its second: a name the DLL exports that the
    map does not hold as the list's names are read (`run_text.link_sections`), so the map is of another form."""
    held = {name for names in run_text.link_sections(listing, underscored) for name in names}
    lost = [name for name in exports if name not in held]
    if not exports:
        return ["the DLL exports nothing to read the link's map by"]
    return [f"the link's map names {len(exports) - len(lost)} of the {len(exports)} exported function(s), first "
            f"missing {', '.join(lost[:3])}: a second link cannot be ordered by it"] if lost else []


def make_plan(out: pathlib.Path, option: str, name: str, with_features: tuple[str, ...], naming: Naming,
              rust_toolchain: str | None) -> None:
    """The plan of the build `option` and `name` give (`resolve_build`, as `--build` resolves it), written to `out`:
    the same library, its crate and its features those of the DLL, linked for this host and run against wz's cells
    under the tracer (`capi_library_build.plan_of_build`), whose list and functions it states with the source and the
    build it is of (`plan_refusal`). A width is no word of it: the two share the build. Refused where nothing can be
    traced, and nothing is written."""
    stated = stated_in_environment(dict(os.environ))
    if stated:
        raise Refusal(f"the environment states {', '.join(stated)}; the package's build is its profile's "
                      "alone, so unset them")
    decl = wz_config.load_decl()
    resolved = resolve_build(decl, option, name, with_features)
    features = library_features(resolved["features"], wz_config.manifest_features(wz_config.MANIFESTS["pico"]))
    try:
        host = capi_library_build.host_target()
        lib = capi_library_build.library_crate(naming.manifest, naming.crate, host, naming.library, rust_toolchain)
        args = library_args(features, lib.key, resolved["patches"])
        capi_library_build.graph_refusal(lib, host, args)
        env = {**os.environ, **resolved["env"]}
        target_dir, given = capi_library_build.placed_target_dir(lib.metadata, env)
        made = capi_library_build.plan_of_build(
            lib, host, ["--features", ",".join(features)], args, env, decl,
            target_dir / capi_library_build.RENDERED_DIR, (), {} if given is None else {"target_dir": given})
        _, lines = capi_library_build.run_text_lines(made.listed)
        functions = run_text.library_functions(made.first)
    except (capi_library_build.Refusal, run_text.Refused, OSError) as err:
        raise Refusal(f"no plan of the build was made: {err}") from err
    plan = run_text.BuildPlan(tree_source().word(), build_digest(resolved), naming.crate, tuple(lines), functions)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(plan.text(), encoding="utf-8", newline="\n")
    print(f"pico-package-plan: {resolved['said']}: {len(plan.lines)} line(s) of the {len(plan.functions)} function(s) "
          f"of its {host} library, written to {out}, sha256 {hashlib.sha256(out.read_bytes()).hexdigest()}")


def toolchain_selection(options: list[str]) -> tuple[list[str], str | None]:
    """`--build`'s options without `--rust-toolchain RELEASE` (at most once), and the release it names,
    None when it is not given. A name that moves (`stable`, `1.97`) or is of no release is refused: the
    manifest states one compiler, and the build is held to it."""
    rest: list[str] = []
    named: str | None = None
    words = list(options)
    while words:
        word = words.pop(0)
        if word != TOOLCHAIN_OPTION:
            rest.append(word)
            continue
        if named is not None or not words:
            raise Refusal(f"`{TOOLCHAIN_OPTION}` is given once, with the release it names ({TOOLCHAIN_OPTION} 1.97.1)")
        named = words.pop(0)
        if re.fullmatch(r"\d+\.\d+\.\d+", named) is None:
            raise Refusal(f"`{TOOLCHAIN_OPTION} {named}` names no one release of Rust (MAJOR.MINOR.PATCH)")
    return rest, named


def rustup_env(environ: Mapping[str, str]) -> dict[str, str]:
    """The environment `environ` with rustup kept from installing a toolchain, a component or a target."""
    return {**environ, "RUSTUP_AUTO_INSTALL": "0"}


def rustup_run(release: str, words: list[str], environ: Mapping[str, str]) -> tuple[int, str]:
    """The exit status and the output of `words` run by the toolchain `release` in the environment
    `environ` its caller runs under, which rustup is kept from installing (`rustup_env`)."""
    try:
        done = subprocess.run(["rustup", "run", release, *words], cwd=CRATES, encoding="utf-8", errors="replace",
                              env=rustup_env(environ), stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    except FileNotFoundError as err:
        raise Refusal(f"no rustup is found, which `{TOOLCHAIN_OPTION}` is run by") from err
    return done.returncode, done.stdout


def toolchain_refusal(release: str, arches: list[str],
                      runs: Callable[[str, list[str]], tuple[int, str]]) -> str | None:
    """Why the toolchain `release` cannot build a package of each width of `arches`, or None: it is not
    installed, is not that release, or lacks a width's standard library. `runs` runs a toolchain's
    command (`rustup_run` in the environment of the build that asks)."""
    targets = [ARCHES[arch][0] for arch in arches]
    install = (f"rustup toolchain install {release} --profile minimal "
               + " ".join(f"--target {target}" for target in targets))
    status, said = runs(release, ["rustc", "-vV"])
    if status != 0:
        return (f"rustc {release} is not installed, and the package is built with no other in its place: "
                f"`{install}`")
    finding = capi_library_build.toolchain_finding(said, release, release)
    if finding:
        return finding
    for target in targets:
        status, said = runs(release, ["rustc", "--print", "target-libdir", "--target", target])
        if status != 0 or not pathlib.Path(said.strip()).is_dir():
            return f"rustc {release} has no standard library of {target}: `{install}`"
    return None


def toolchain_record(rustc: str, asked: str | None, pinned: str) -> dict[str, str]:
    """What a manifest states of the toolchain that built it, `rustc` (`rustc 1.97.1`): that alone for a
    build that `asked` for none, and for one that did also the release rust-toolchain.toml pins and what
    the package is made for."""
    if asked is None:
        return {"rustc": rustc}
    return {"rustc": rustc, "rustc_of_tree": f"rustc {pinned}",
            "made_for": MADE_FOR_RELEASE if asked == pinned else MADE_FOR_JUDGING}


def build_selection(options: list[str], made: tuple[str, ...] = tuple(FORMS)) -> tuple[list[str], list[str]]:
    """The widths and forms `--build`'s options name (`--arch A`, `--form F`, each at most once):
    every width and every form of `made` (the forms the build is made in) for an option not given.
    A word that is no option, an option given twice or without its value, and a value no package
    is made for are refused."""
    chosen: dict[str, str] = {}
    rest = list(options)
    while rest:
        option = rest.pop(0)
        if option not in ("--arch", "--form") or option in chosen or not rest:
            raise Refusal(f"`{option}` is not an option of --build here (--arch A, --form F, each once)")
        chosen[option] = rest.pop(0)
    arches = [chosen["--arch"]] if "--arch" in chosen else list(ARCHES)
    forms = [chosen["--form"]] if "--form" in chosen else list(made)
    for arch in arches:
        if arch not in ARCHES:
            raise Refusal(f"`{arch}` is not a width a package is made for ({', '.join(ARCHES)})")
    for form in forms:
        if form not in made:
            raise Refusal(f"`{form}` is not a form this package is made in ({', '.join(made)})")
    return arches, forms


def type_check_selection(words: list[str]) -> tuple[list[str], list[str], list[str]]:
    """The profiles `--type-check` names, the words before its first option, and the widths and
    forms its options name, as `build_selection` reads them. A check that names no profile is
    refused."""
    names: list[str] = []
    for word in words:
        if word.startswith("--"):
            break
        names.append(word)
    if not names:
        raise Refusal("--type-check names at least one registered profile")
    arches, forms = build_selection(words[len(names):])
    return names, arches, forms


def measure_selection(options: list[str]) -> list[str]:
    """The widths `--measure`'s options name (`--arch A`, at most once): every width when it is
    not given. Anything else is refused, as `build_selection` refuses it."""
    if not options:
        return list(ARCHES)
    if len(options) != 2 or options[0] != "--arch":
        raise Refusal(f"`{' '.join(options)}` is not an option of --measure (--arch A, once)")
    if options[1] not in ARCHES:
        raise Refusal(f"`{options[1]}` is not a width a package is made for ({', '.join(ARCHES)})")
    return [options[1]]


def git_command(*args: str) -> list[str]:
    """The command line of a git reading of this repository, as every one here runs it. A pinned
    submodule's tree holds paths longer than Windows reads without long paths turned on, and git
    on Windows reads them only with `core.longpaths`: without it a status finds a clean
    submodule changed and the package calls its tree dirty. Given with `-c`, the setting reaches
    the git processes a reading starts in its submodules too; elsewhere it changes nothing."""
    return ["git", "-c", "core.longpaths=true", "-C", str(ROOT), *args]


def git(*args: str) -> str:
    return subprocess.run(git_command(*args), check=True, stdout=subprocess.PIPE,
                          encoding="utf-8").stdout.strip()


#: What tells a tree with no git the source it was sent from: the word `--source` prints there.
SOURCE_ENV = "WZ_BUILD_SOURCE"
SOURCE_RE = re.compile(r"commit=([0-9a-f]{40}),clean=(yes|no),date=([0-9]{1,12}),zenoh-pico=([0-9a-f]{40}),"
                       r"mbedtls=([0-9a-f]{40}),tf-psa-crypto=([0-9a-f]{40})")
#: The functions that ask git, each with an answer for a tree that has none; the selftest refuses another.
GIT_READERS = ("build_reference", "commit_tree", "derivation_drift", "git", "git_source", "pico_pin")


@dataclass(frozen=True)
class Source:
    """What a build of this tree is made from: the commit, whether no tracked file differs from it,
    its date in seconds since the epoch, and the commits it pins of zenoh-pico and of the Mbed TLS and
    TF-PSA-Crypto it vendors."""

    commit: str
    clean: bool
    date: int
    pico: str
    mbedtls: str
    tf_psa_crypto: str

    def word(self) -> str:
        return (f"commit={self.commit},clean={'yes' if self.clean else 'no'},date={self.date},"
                f"zenoh-pico={self.pico},mbedtls={self.mbedtls},tf-psa-crypto={self.tf_psa_crypto}")


def stated_source(word: str) -> Source:
    """The source `word` states, every part of it, as `Source.word` writes it."""
    found = SOURCE_RE.fullmatch(word)
    if found is None:
        raise Refusal(f"{SOURCE_ENV} is `{word}`, not a source as `pico_windows_package.py --source` prints it")
    return Source(found.group(1), found.group(2) == "yes", int(found.group(3)), *found.group(4, 5, 6))


def holds_git(root: pathlib.Path) -> bool:
    """Whether `root` is a git checkout's own root. Asked of the directory itself: git run in a tree
    with none answers for a repository the tree happens to lie in."""
    return (root / ".git").exists()


def git_source() -> Source:
    return Source(git("rev-parse", "HEAD"), git("status", "--porcelain", "--untracked-files=no") == "",
                  int(git("show", "-s", "--format=%ct", "HEAD")),
                  *(git("rev-parse", f"HEAD:vendor/{pin}") for pin in ("zenoh-pico", "mbedtls", "tf-psa-crypto")))


def tree_source(root: pathlib.Path = ROOT, env: Mapping[str, str] | None = None) -> Source:
    """The source of the tree at `root`, this one: what its git says, or where it has none what
    `SOURCE_ENV` states in `env` (None: this process's). Nothing is made up: a tree with neither is
    refused, and so is a statement of another commit than the git's, which is a word left from an
    earlier run."""
    # Read by its name: no plan can key a program that reads the whole environment
    # (`lane_digest._environ_reads`), so it would run every time.
    word = (os.environ if env is None else env).get(SOURCE_ENV, "")
    stated = stated_source(word) if word else None
    if holds_git(root):
        read = git_source()
        if stated is not None and stated.commit != read.commit:
            raise Refusal(f"{SOURCE_ENV} names commit {stated.commit[:12]} and this checkout is at "
                          f"{read.commit[:12]}")
        return read
    if stated is None:
        raise Refusal(f"{root} has no .git to read the commit of a build from, and {SOURCE_ENV} states none: set "
                      f"it to what `pico_windows_package.py --source` prints in the checkout the tree was sent from")
    return stated


def source_at(commit: str, root: pathlib.Path, env: Mapping[str, str] | None) -> Source:
    """The stated source of the tree at `root`, which has no git, held to be `commit` with nothing
    changed over it: with no git no other commit can be read here, nor what a change touches."""
    made = tree_source(root, env)
    if made.commit != commit:
        raise Refusal(f"the package was built from {commit[:12]} and this tree is {made.commit[:12]}, with no git to "
                      f"read the other in")
    if not made.clean:
        raise Refusal(f"this tree is changed over {made.commit[:12]} and has no git to say where")
    return made


def pico_pin(commit: str, root: pathlib.Path = ROOT, env: Mapping[str, str] | None = None) -> str:
    """The zenoh-pico commit the commit `commit` of this repository pins."""
    if not holds_git(root):
        return source_at(commit, root, env).pico
    return git("rev-parse", f"{commit}:vendor/zenoh-pico")


def copy(src: pathlib.Path, dst: pathlib.Path) -> None:
    if not src.is_file():
        raise Refusal(f"{src.relative_to(ROOT).as_posix() if src.is_relative_to(ROOT) else src.name} is missing")
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, dst)


# cl reads a source file that does not open with the UTF-8 byte order mark in the code page of its
# host, so a byte outside ASCII in a header a program includes is warning C4819 where that page
# cannot map it, and an error in a build with /WX: every header a package carries is ASCII or opens
# with the mark (`header_encoding_findings`).
UTF8_BOM = b"\xef\xbb\xbf"


def cl_read_alike(data: bytes) -> bytes:
    """`data`, the bytes of a header of zenoh-pico's a package carries, as cl reads them alike in every
    code page: unchanged where they are ASCII or open with the byte order mark (`UTF8_BOM`), and
    the mark before them otherwise. wz's own headers are written in ASCII and are not given it."""
    return data if data.isascii() or data.startswith(UTF8_BOM) else UTF8_BOM + data


def copy_header(src: pathlib.Path, dst: pathlib.Path) -> None:
    """Copy a header of zenoh-pico's as a package carries it: its bytes, with the byte order mark
    before them where one is outside ASCII (`cl_read_alike`)."""
    if not src.is_file():
        raise Refusal(f"{src.relative_to(ROOT).as_posix() if src.is_relative_to(ROOT) else src.name} is missing")
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.write_bytes(cl_read_alike(src.read_bytes()))


def header_encoding_findings(include: pathlib.Path, stage: pathlib.Path) -> list[str]:
    """Each header under `include` that cl would read in the code page of its host: one with a byte
    outside ASCII that does not open with the byte order mark (`UTF8_BOM`), by its path under
    `stage`."""
    out = []
    for path in sorted(include.rglob("*.h")):
        data = path.read_bytes()
        if not data.isascii() and not data.startswith(UTF8_BOM):
            out.append(f"{path.relative_to(stage).as_posix()} holds a byte outside ASCII and does not open "
                       "with the UTF-8 byte order mark: cl reads it in the host's code page, warning C4819 "
                       "where that page cannot map it and an error under /WX")
    return out


def source_text(src: pathlib.Path) -> str:
    """A source of the tree the package carries changed, as its bytes are: decoded as UTF-8 with
    its line ends kept. Python's text mode turns a CRLF into a LF, so a header read that way would
    be packaged with other line ends than the checkout's (CRLF on Windows, `core.autocrlf`)."""
    return src.read_bytes().decode("utf-8")


def copy_named(src: pathlib.Path, dst: pathlib.Path, header: str) -> None:
    """Copy a C program compiled against the package and not in it, its `#include` of wz's own
    header written with the name `header` the package gives it (`with_ext_header`); byte for byte
    under the default name."""
    if header == DEFAULT_EXT_HEADER:
        copy(src, dst)
        return
    if not src.is_file():
        raise Refusal(f"{src.name} is missing")
    text = with_ext_header(source_text(src), header)
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.write_text(text, encoding="utf-8", newline="")


def copy_packaged(src: pathlib.Path, dst: pathlib.Path, multi: bool, numbers: capi_headers.Numbers | None = None,
                  rewritten: Callable[[str], str] = str) -> None:
    """Copy a text of wz's own a package of the threading arm `multi` carries: the text of that arm
    alone, with each note's revision written in (`capi_headers.shipped_text`), numbered by `numbers`
    where a caller copying many reads the registers once for them all, as `rewritten` writes it with
    the package's names and licence. A text of neither is its source's bytes. The one door of every
    text a package has of this tree, whose sources `carried_texts` names."""
    if not src.is_file():
        raise Refusal(f"{src.name} is missing")
    try:
        text = capi_headers.shipped_text(src, THREAD_WORDS[multi], numbers=numbers)
    except capi_headers.Unshippable as err:
        raise Refusal(f"{src.name} cannot be packaged: {err}") from err
    dst.parent.mkdir(parents=True, exist_ok=True)
    dst.write_text(rewritten(text), encoding="utf-8", newline="")


def copy_text_named(src: pathlib.Path, dst: pathlib.Path, naming: Naming, licensing: Licensing, multi: bool,
                    numbers: capi_headers.Numbers | None = None) -> None:
    """`copy_packaged` of a header or an example, written in wz's default names, with the package's names in it
    (`named_text`), so it names no file the package does not carry, and its licence tags with the
    package's (`licensed_text`)."""
    copy_packaged(src, dst, multi, numbers, lambda text: licensed_text(named_text(text, naming), licensing))


def shipped_text_findings(stage: pathlib.Path, rule: shipped_names.Rule, naming: Naming) -> list[str]:
    """What the headers and the configuration documents of the package staged in `stage`
    (`SHIPPED_TEXT_DIRS`) hold that a packaged file must not: `rule`'s findings, which every
    packaged file is held to, and, read as text (`shipped_names.text_findings`), a directory of the
    source tree and wz's header by its default name when the package carries it under another, and a
    header cl would read in its host's code page (`header_encoding_findings`). The core's names are
    read in every file of the finished package (`package_core_name_findings`)."""
    absent = renamed_away(naming)
    out: list[str] = []
    for directory in SHIPPED_TEXT_DIRS:
        if (stage / directory).is_dir():
            out += shipped_names.path_findings(stage / directory, rule, stage)
            out += shipped_names.text_path_findings(stage / directory, stage, absent)
    if (stage / "include").is_dir():
        out += header_encoding_findings(stage / "include", stage)
    return out


def renamed_away(naming: Naming) -> tuple[str, ...]:
    """The default names a package in `naming`'s names does not carry, which its texts
    therefore must not name: wz's header by its default name when the package gives it another."""
    return () if naming.ext_header == DEFAULT_EXT_HEADER else (DEFAULT_EXT_HEADER,)


def stage_headers(stage: pathlib.Path, naming: Naming, licensing: Licensing, multi: bool,
                  numbers: capi_headers.Numbers | None = None) -> None:
    """The headers a package of the threading arm `multi` carries but its `config.h`, written under
    `stage`'s `include` in `naming`'s names and with `licensing`'s licence tags: zenoh-pico's and wz's
    own (`EXT_HEADER`, `SPI_HEADER`, the headers of `EXT_DIR`), numbered by one reading of the
    registers, `numbers` where the caller has made it."""
    numbers = numbers or capi_headers.Numbers(ROOT)
    stage_pico_headers(PICO_TREE, stage / "include", multi)
    copy_text_named(EXT_HEADER, stage / "include" / naming.ext_header, naming, licensing, multi, numbers)
    copy_text_named(SPI_HEADER, stage / "include" / SPI_HEADER.name, naming, licensing, multi, numbers)
    for src in sorted(EXT_DIR.glob("*.h")):
        copy_text_named(src, stage / "include" / EXT_DIR.name / src.name, naming, licensing, multi, numbers)


def stage_source_texts(stage: pathlib.Path, naming: Naming, licensing: Licensing, multi: bool,
                       statement: dict | None, notes: pathlib.Path | None) -> None:
    """The texts a package carries that are its source's and no build's, written under `stage` as
    the package carries them, in `naming`'s names and with `licensing`'s licence tags: zenoh-pico's
    headers, wz's own (`EXT_HEADER`, `SPI_HEADER`, the headers of `EXT_DIR`), the configuration
    documents (`fixed_files_of`), the usage notes of the directory `notes` its maker gives, which
    list them (`config_rows`), none where it is None, and the examples the build of `statement`
    carries (`build_examples`), every one of them where it is None: each the text of the threading
    arm `multi` alone.
    What a build adds (its `config.h`, the libraries, the notices, the facts of the release notes)
    is `build`'s; `--check` stages these alone, with no build."""
    numbers = capi_headers.Numbers(ROOT)
    stage_headers(stage, naming, licensing, multi, numbers)
    for fixed in fixed_files_of(statement):
        copy_packaged(fixed.src, stage / fixed.rel, multi, numbers)
    if notes is not None:
        usage = config_rows(arm_text((notes / USAGE_NOTES_FILE).read_text(encoding="utf-8"), multi), statement)
        (stage / USAGE_NOTES_FILE).write_text(
            licensed_notes(dll_notes(named_text(usage, naming), package_dll(naming)), licensing),
            encoding="utf-8", newline="\n")
    for src in package_examples(multi) if statement is None else build_examples(multi, statement)[0]:
        copy_text_named(src, stage / "examples" / src.name, naming, licensing, multi, numbers)


def carried_texts() -> dict[pathlib.Path, tuple[str, ...]]:
    """The texts of wz's own packages copy from the tree (`stage_source_texts`), by their paths there,
    each with the threading arms whose packages carry it, as `capi_headers.arm_findings` is given
    them: the headers and the configuration documents both, an example the arm it is one of."""
    carried = capi_headers.carried_headers(ROOT)
    carried.update({fixed.src.relative_to(ROOT): capi_headers.ARMS for fixed in FIXED_FILES})
    for multi, word in THREAD_WORDS.items():
        for src in package_examples(multi):
            rel = src.relative_to(ROOT)
            carried[rel] = (*carried.get(rel, ()), word)
    return carried


def release_notes_template(multi: bool, licensing: Licensing, notes: pathlib.Path) -> str:
    """The written part of the release notes of the threading arm `multi`, as the directory `notes`
    its maker gives holds it (`RELEASE_NOTES_FILE`), with `licensing`'s licence tags, which
    `release_notes` follows with what the build is."""
    return licensed_text(arm_text((notes / RELEASE_NOTES_FILE).read_text(encoding="utf-8"), multi), licensing)


def source_text_findings(stage: pathlib.Path, naming: Naming, licensing: Licensing) -> list[str]:
    """What the texts staged under `stage` in `naming`'s names, with `licensing`'s licence, hold
    that `build` refuses a package for, read as `build` reads them: the core's names in every file
    (`shipped_names.core_name_path_findings`), every name the package gives itself its own
    (`package_own_words`, the additional library's among them, so the texts either form carries are
    read alike), and, in the headers and the configuration documents, a directory of the source
    tree and a default name the package does not carry (`renamed_away`); and in every text the
    core writes for a package, zenoh-pico's headers apart (`UPSTREAM_TEXTS`), a word of the core's
    design (`shipped_names.design_word_path_findings`), a word of its implementation
    (`shipped_names.implementation_word_path_findings`) and a word of its verification
    (`shipped_names.verification_word_path_findings`); and, in the usage and the release notes, a
    pointer at a section of another document (`foreign_section_findings`); and a header cl would
    read in its host's code page (`header_encoding_findings`)."""
    own = package_own_words((naming.library, naming.ext_library), naming.ext_header, naming.crate, licensing.own)
    out = shipped_names.core_name_path_findings(stage, own, stage)
    out += shipped_names.design_word_path_findings(stage, stage, UPSTREAM_TEXTS)
    out += shipped_names.implementation_word_path_findings(stage, stage, UPSTREAM_TEXTS)
    out += shipped_names.verification_word_path_findings(stage, stage, UPSTREAM_TEXTS)
    for directory in SHIPPED_TEXT_DIRS:
        if (stage / directory).is_dir():
            out += shipped_names.text_path_findings(stage / directory, stage, renamed_away(naming))
    if (stage / "include").is_dir():
        out += header_encoding_findings(stage / "include", stage)
    for notes in NOTES_FILES:
        if (stage / notes).is_file():
            out += foreign_section_findings(notes, (stage / notes).read_text(encoding="utf-8"))
    return out


# The names and the licence `--check` stages a package's texts under: wz's own names, and a pinning
# repository's (`examples/pinned-library`), whose package carries none of the names the default
# ones are, so a text that names the core by its library or its crate is found, and whose DLL is
# named by its product version, so the notes name the file its package carries; and a licence
# that is no core's, as every package's is (`Licensing`).
CHECK_NAMINGS = (("the default names", Naming()),
                 ("a pinning repository's names", Naming(library="checked_pico", crate="checked-pico-lib",
                                                         ext_header="checked_ext.h", ext_library="checked_more",
                                                         product_version=ProductVersion(0, 1, 0))))
CHECK_LICENSING = Licensing((pathlib.Path("LICENSE"),), "Checked Library", "LicenseRef-Checked",
                            "Copyright (c) the maker")



def reading_pin_findings(toolchain: str) -> list[str]:
    """What of the toolchain a reading states (`size_ceiling.ps1`'s `toolchain`) is not the lane's
    pin: its CMake other than `CMAKE_VERSION`, or that or an MSVC compiler not stated."""
    compiler = READING_MSVC_RE.match(toolchain)
    cmake = READING_CMAKE_RE.search(toolchain)
    found = []
    if not compiler:
        found.append("it states no version of MSVC's cl")
    if not cmake or cmake.group(1).strip() != CMAKE_VERSION:
        found.append(f"its CMake is {cmake.group(1).strip() if cmake else 'not stated'}, not the pinned "
                     f"CMAKE_VERSION {CMAKE_VERSION}")
    return found


def off_pin_findings(rows: dict) -> list[str]:
    """The rows of this lane's cases (`CASE_TARGETS`) with a reading, its own or one by another
    compiler, that was not made with the CMake the lane builds with (`reading_pin_findings`), or that
    names no commit of wz (`pico_host_ceiling.COMMIT`): a compiler the case has no reading of is
    answered by building that commit. It is found on the tree that commits it, not first by a hosted
    run. A row with no reading yet is left to its own rule."""
    out: list[str] = []
    for case in sorted(CASE_TARGETS):
        row = rows.get(case)
        reading = row.get("reading") if isinstance(row, dict) else None
        if not isinstance(reading, dict):
            continue
        for one in (reading, *(row.get(ceiling.OTHERS) or [])):
            toolchain = str(one.get("toolchain", ""))
            off = reading_pin_findings(toolchain)
            if ceiling.COMMIT not in one:
                off.append(f"it names no `{ceiling.COMMIT}` of wz it measured")
            if off:
                out.append(f"{case}: its row was read with {toolchain or 'no stated toolchain'}: "
                           f"{'; '.join(off)}, so no run of the lane grades it: read it again on the pin (the "
                           f"Platform workflow's package jobs print the row each reading sets)")
    return out


def words_of(text: str) -> str:
    """`text` as its words alone, one space apart: a sentence reads the same wrapped in a comment's
    stars, a Markdown list or a JSON string."""
    return " ".join(re.findall(r"\w+", text.lower()))


def revision_summaries(register: dict) -> list[str]:
    """What each revision of `register` says to a reader (`abi_register.shown_summary`), whole, as
    `words_of` gives it; one of fewer than `HISTORY_WORDS` words is left out. A whole summary and
    not a sentence of it: a header may say one sentence of what a revision changed, as the revision
    says it, and that is the header's text and no history."""
    out: list[str] = []
    for row in register["revisions"]:
        words = words_of(abi_register.shown_summary(register, row["revision"]))
        if len(words.split()) >= HISTORY_WORDS and words not in out:
            out.append(words)
    return out


def revision_history_findings(stage: pathlib.Path, summaries: list[str]) -> list[str]:
    """Each text staged under `stage` that says what a revision says (`revision_summaries`): that is
    the register's record, and no file of a package carries it, a manual (owner, 2026-12-09) or
    any other. A file that is no UTF-8 text is not read."""
    out = []
    for path in sorted(p for p in stage.rglob("*") if p.is_file()):
        try:
            words = words_of(path.read_text(encoding="utf-8"))
        except UnicodeDecodeError:
            continue
        said = next((summary for summary in summaries if f" {summary} " in f" {words} "), None)
        if said is not None:
            out.append(f"{path.relative_to(stage).as_posix()}: says what a revision of the ABI says "
                       f"({' '.join(said.split()[:HISTORY_WORDS])} ...), and a package carries no revision history")
    return out


def staged_text_findings(notes: pathlib.Path | None, summaries: list[str],
                         namings: tuple[tuple[str, Naming], ...] = CHECK_NAMINGS) -> tuple[dict[str, list[str]], int]:
    """The texts a package carries of its source (`stage_source_texts`), with the notes of the
    directory `notes` its maker gives and the written part of the release notes they hold when it is
    not None, staged as `build` stages them in each naming of `namings` and each threading arm, and
    held to what `build` refuses a package for in them (`source_text_findings`, `reference_findings`)
    and to holding no summary of `summaries` (`revision_history_findings`): each finding with the
    stagings it is found in, and the number of stagings."""
    found: dict[str, list[str]] = {}
    stagings = 0
    for label, naming in namings:
        for multi in (True, False):
            with tempfile.TemporaryDirectory() as tmp:
                stage = pathlib.Path(tmp) / "package"
                stage_source_texts(stage, naming, CHECK_LICENSING, multi, None, notes)
                if notes is not None:
                    (stage / RELEASE_NOTES_FILE).write_text(release_notes_template(multi, CHECK_LICENSING, notes),
                                                            encoding="utf-8", newline="\n")
                with tempfile.TemporaryDirectory() as whole:
                    carried = pathlib.Path(whole) / "package"
                    shutil.copytree(stage, carried)
                    for rel in build_added_files(naming, CHECK_LICENSING, notes):
                        (carried / rel).parent.mkdir(parents=True, exist_ok=True)
                        (carried / rel).touch()
                    for finding in reference_findings(carried):
                        found.setdefault(finding, []).append(f"{label}, {THREAD_WORDS[multi]} arm")
                for finding in (source_text_findings(stage, naming, CHECK_LICENSING)
                                + revision_history_findings(stage, summaries)):
                    found.setdefault(finding, []).append(f"{label}, {THREAD_WORDS[multi]} arm")
            stagings += 1
    return found, stagings


def check(notes: pathlib.Path | None) -> int:
    """`--check`: the texts a package carries of its source, with the usage notes and the written
    part of the release notes of the directory `notes` its maker gives when it is not None, staged
    and held as `staged_text_findings` holds them, those of its source held to naming no threading
    arm, or no other than the one whose packages alone carry them (`capi_headers.arm_findings`), and the
    rows of this lane's cases held to the toolchain the lane builds with (`off_pin_findings`). No build
    and no Windows host: a text that would refuse every package, or a row no run of the lane can grade,
    is found where the change that wrote it lands. One line a finding, with the stagings it is found in; exit 1 when any."""
    found, stagings = staged_text_findings(notes, revision_summaries(abi_register.corrected_register(ROOT)))
    for finding, where in found.items():
        print(f"  pico-package check: {finding} ({'; '.join(where)})", file=sys.stderr)
    print(f"  pico-package check: the texts a package has of its source, staged {stagings} ways: "
          f"{'FAIL' if found else 'OK'}")
    texts = carried_texts()
    other_arm = capi_headers.arm_findings(ROOT, texts)
    for finding in other_arm:
        print(f"  pico-package check: {finding}", file=sys.stderr)
    print(f"  pico-package check: the {len(texts)} texts of its source, each naming no threading arm but one "
          f"whose packages alone carry it: {'FAIL' if other_arm else 'OK'}")
    off_pin = off_pin_findings(ceiling.ceiling_rows(ceiling.load_ceiling()))
    for finding in off_pin:
        print(f"  pico-package check: {finding}", file=sys.stderr)
    print(f"  pico-package check: the rows of the lane's {len(CASE_TARGETS)} cases, each of a commit "
          f"and on CMake {CMAKE_VERSION}: {'FAIL' if off_pin else 'OK'}")
    upstream = upstream_disagreement_findings(PICO_TREE)
    for finding in upstream:
        print(f"  pico-package check: {finding}", file=sys.stderr)
    print(f"  pico-package check: zenoh-pico's {len(UPSTREAM_UNDECLARED)} door its "
          f"library exports and no header declares, its {len(UPSTREAM_SWITCHED_FAMILIES)} families they disagree on "
          f"with a switch off, and its programs' {len(PROGRAM_HEADERS)} headers past its own, at the pinned tree: "
          f"{'FAIL' if upstream else 'OK'}")
    return 1 if found or other_arm or off_pin or upstream else 0


def rust_notice(stage: pathlib.Path, release: str) -> dict:
    sysroot = pathlib.Path(run(["rustc", "--print", "sysroot"], CRATES).strip())
    docs = sysroot / "share" / "doc" / "rust"
    notice = next((n for n in ("COPYRIGHT-library.html", "COPYRIGHT") if (docs / n).is_file()), None)
    if notice is None:
        raise Refusal("the toolchain ships no copyright notice of its standard library "
                      "(share/doc/rust/COPYRIGHT-library.html)")
    version = release.split()[1] if len(release.split()) > 1 else "unknown"
    rel = f"licenses/rust-std-{version}"
    copy(docs / notice, stage / rel / notice)
    for text in sorted((docs / "licenses").glob("*")) if (docs / "licenses").is_dir() else []:
        if text.is_file():
            copy(text, stage / rel / "licenses" / text.name)
    for text in ("LICENSE-APACHE", "LICENSE-MIT"):
        if (docs / text).is_file():
            copy(docs / text, stage / rel / text)
    return {"release": release, "dir": rel, "notice": notice}


def pico_notice(stage: pathlib.Path) -> dict:
    rel = "licenses/zenoh-pico"
    copy(PICO_TREE / "LICENSE", stage / rel / "LICENSE")
    copy(PICO_TREE / "NOTICE.md", stage / rel / "NOTICE.md")
    version = (PICO_TREE / "version.txt").read_text(encoding="utf-8").strip()
    return {"version": version, "commit": tree_source().pico[:10], "dir": rel}


def copy_texts(stage: pathlib.Path, rows: list[dict]) -> None:
    for row in rows:
        for text in row["texts"]:
            copy(row["origins"][text], stage / text_dir(row) / text)


@dataclass(frozen=True)
class LinkedLibrary:
    """The files one link of a library wrote: its DLL, its import library and its symbols."""
    dll: pathlib.Path
    implib: pathlib.Path
    pdb: pathlib.Path


def reported_link(report: str, library: str, which: str) -> LinkedLibrary:
    """The files of the link of `library` cargo's `report` names, `which` saying which link. The
    linker writes the import library and the symbols beside the DLL, by its name, whether or not
    cargo lists them; `copy_library` refuses one that is not there."""
    files = artifact_files(report, library)
    dll = pick(files, ".dll")
    if dll is None:
        raise Refusal(f"cargo reported no single DLL of {library} for the {which}: {files}")
    return LinkedLibrary(dll, pick(files, ".dll.lib") or dll.parent / f"{dll.name}.lib",
                         pick(files, ".pdb") or dll.with_suffix(".pdb"))


def copy_library(linked: LinkedLibrary, library: str, where: str, stage: pathlib.Path,
                 symbols: pathlib.Path, named: ProductVersion | None = None) -> None:
    """Copy the DLL of `library`'s link `linked`, under its file name in the package (`dll_file`
    of `named`), and its import library into the `where` build of the package `stage`, and its
    symbols into the same build of the kept symbols `symbols`."""
    copy(linked.dll, stage / shipped_dll(where, library, named))
    copy(linked.pdb, symbols / where / "bin" / f"{library}.pdb")
    copy(linked.implib, stage / where / "lib" / f"{library}.lib")


def cargo_link_sources(report: str, library: str) -> list[pathlib.Path]:
    """The source file cargo compiles the library target `library` from, as its `report` names it
    (`src_path`), each once. Cargo compiles and links a unit again, with the arguments it was given,
    when a source of it is newer than what it made (`touched` of `linked_with`); where it keeps
    what it made is its own (its build directory), and is read nowhere here."""
    out: list[pathlib.Path] = []
    for line in report.splitlines():
        if not line.startswith("{"):
            continue
        msg = json.loads(line)
        target = msg.get("target") or {}
        if (msg.get("reason") == "compiler-artifact" and target.get("name") == library
                and "cdylib" in target.get("kind", []) and target.get("src_path")):
            path = pathlib.Path(target["src_path"])
            if path not in out:
                out.append(path)
    return out


def linked_with(link: Callable[[pathlib.Path], str], names: tuple[str, ...], key: Callable[[str], str],
                kept: pathlib.Path, touched: Callable[[str], list[pathlib.Path]]) -> tuple[str, pathlib.Path]:
    """The report of a link cargo made or already had, and the directory that holds the files `names`
    of that same link: its map, or a DLL written under another name than cargo's. `link` runs cargo
    with arguments that have the linker write those files into the directory it is called with, and
    `key` names the link its report is of, by content.

    Cargo does not know these files. It links again when the sources or the arguments move, and
    otherwise answers from the link it holds: a run whose files were taken away, or overwritten by
    the link of another feature list, then has none, however often it is repeated. So the files are
    kept in `kept` under the link's key, copied there when a link writes them, and read from there
    when cargo made none. Where that copy is gone too, the sources of the link (`touched` of its
    report, `cargo_link_sources`) are given the time of now, their bytes kept, and the link is asked
    for again with the same directory, so cargo links with the arguments it had: a directory of
    another name would be named in the DLL's symbols, by which two builds of one commit would
    differ. A link that writes none of them even so is refused."""
    written = kept / "link"
    for again in (False, True):
        for name in names:
            (written / name).unlink(missing_ok=True)
        written.mkdir(parents=True, exist_ok=True)
        report = link(written)
        place = kept / key(report)
        # Written last, so a copy cut short is no copy.
        whole = place / "whole"
        missing = [name for name in names if not (written / name).is_file()]
        if not missing:
            whole.unlink(missing_ok=True)
            for name in names:
                copy(written / name, place / name)
            whole.write_text("", encoding="utf-8")
        if whole.is_file() and all((place / name).is_file() for name in names):
            return report, place
        for path in touched(report):
            os.utime(path)
    raise Refusal(f"a link wrote no {', '.join(missing)} into the directory it was given")


def dll_key(report: str, library: str) -> str:
    """The content of the DLL of `library` cargo's `report` names, as `linked_with` names its link."""
    return hashlib.sha256(reported_link(report, library, "first link").dll.read_bytes()).hexdigest()[:32]


# The map a first link writes for the second to be ordered by (`ordered_link`).
FIRST_LINK_MAP = "first-link.map"


def named_link(first: str, link_again, built: str, library: str, named: ProductVersion | None,
               scratch: pathlib.Path, laid_out: tuple[str, ...] = ()) -> LinkedLibrary:
    """A library linked under the file name it is packaged as (`dll_file` of `library` and `named`),
    and the files that link wrote. Cargo names a cdylib by its target `built`, which holds no `-`,
    so the first link (`first`, cargo's report) writes `<built>.dll`: the one library's carries no
    version's tag, and the additional library's target is its default name (`EXT_LIBRARY`), not the one
    the package gives it. The same build is linked again (`link_again`, called with the compiler's
    arguments that reach the linker after rustc's own) with `/OUT:<directory>/<file>`. Both linkers
    take the last `/OUT` given and record the output file's name in the export directory: lld-link
    takes it from `/OUT` alone, and MSVC's link.exe ignores a `LIBRARY` name that differs from it
    (warning LNK4070). A `LIBRARY`
    name names only the import library's entries, under lld-link, so it is given equal to the
    output file's. `/IMPLIB:<directory>/<library>.lib` and `/PDB:<directory>/<library>.pdb` keep the
    import library and the symbols under the library's name, the symbols' name being the one the
    DLL records (`/PDBALTPATH:%_PDB%`). The first link's export table, each data export marked, is
    handed over as the module-definition file `<directory>/<library>.def` (the last `/DEF` given is
    the one read). `laid_out` is what lays its code out, given after those. The files are read from where
    `linked_with` keeps that link's under `scratch`, never from cargo's report, which names the first
    link's. A second link that exports otherwise than the first, or whose export directory records
    another name, is refused."""
    first_dll = reported_link(first, built, "first link").dll
    _, exports = pe_export_table(first_dll.read_bytes())
    if not exports:
        raise Refusal(f"{first_dll.name} exports nothing")
    name = dll_file(library, named)
    rows = module_definition(name, exports)
    files = (name, f"{library}.lib", f"{library}.pdb")

    def link(directory: pathlib.Path) -> str:
        definition = directory / f"{library}.def"
        definition.write_text(rows, encoding="utf-8", newline="\n")
        out, implib, pdb = (directory / file for file in files)
        return link_again(("-C", f"link-arg=/DEF:{definition}", "-C", f"link-arg=/OUT:{out}",
                           "-C", f"link-arg=/IMPLIB:{implib}", "-C", f"link-arg=/PDB:{pdb}", *laid_out))

    # Everything the second link is made of: the first link's library and what it is given beside.
    key = hashlib.sha256("\0".join((dll_key(first, built), rows, *laid_out)).encode()).hexdigest()[:32]
    _, place = linked_with(link, files, lambda _: key, scratch, lambda made: cargo_link_sources(made, built))
    linked = LinkedLibrary(*(place / file for file in files))
    recorded, exported = pe_export_table(linked.dll.read_bytes())
    if exported != exports:
        raise Refusal(f"the link of {name} exports otherwise than the link it was made from: "
                      f"{sorted(set(exported) ^ set(exports))[:8]}")
    if recorded != name:
        raise Refusal(f"the link of {name} records the DLL as {recorded or 'nothing'}")
    return linked


def profile_dir(profile_args: list[str]) -> str:
    """The directory cargo writes a build of `profile_args` in under its target's: the profile's
    name, `debug` for the dev profile, which a build naming no profile is."""
    profile = profile_args[profile_args.index("--profile") + 1] if "--profile" in profile_args else "dev"
    return "debug" if profile == "dev" else profile


def cmake_builders(ids: set[tuple[str, str]], metadata: dict) -> list[str]:
    """The packages of `ids` (name and version, `parse_tree`) whose build script drives CMake, by
    a build dependency on the `cmake` crate, each name once and sorted: each builds a CMake tree
    under its OUT_DIR, the deepest directories a build of the library writes."""
    return sorted({pkg["name"] for pkg in metadata["packages"] if (pkg["name"], pkg["version"]) in ids
                   and any(dep["name"] == "cmake" and dep.get("kind") == "build"
                           for dep in pkg.get("dependencies", ()))})


def deepest_build_path(directory: str, target: str, profile_dirs: list[str],
                       builders: list[str]) -> pathlib.PureWindowsPath | None:
    """The deepest path a build for `target` in the target directory `directory` writes, in the
    longest of its profiles' directories `profile_dirs`, for the longest-named of the crates
    `builders` whose build scripts drive CMake (`CMAKE_DEEPEST`); None when no crate does."""
    if not builders:
        return None
    return pathlib.PureWindowsPath(directory, target, max(profile_dirs, key=len), "build",
                                   f"{max(builders, key=len)}-{BUILD_SCRIPT_HASH}", "out", *CMAKE_DEEPEST)


def path_budget_refusal(directories: list[pathlib.Path] | list[str], target: str, profile_dirs: list[str],
                        builders: list[str]) -> str | None:
    """Why a build for `target` in one of the target directories `directories` would write a
    path past Windows' limit (`PATH_LIMIT`, `deepest_build_path`), or None. The target directory
    is cargo's (`CARGO_TARGET_DIR`), so the refusal names it, and not a setting of the host that
    lifts the limit: a package is built on any Windows host as it is on a hosted runner."""
    for directory in directories:
        deepest = deepest_build_path(str(directory), target, profile_dirs, builders)
        if deepest is not None and len(str(deepest)) > PATH_LIMIT:
            return (f"a build in {directory} ({len(str(directory))} characters) writes {deepest}, "
                    f"{len(str(deepest))} characters, past Windows' limit of {PATH_LIMIT} (a CMake check "
                    f"of {max(builders, key=len)}'s build script): set CARGO_TARGET_DIR to a directory at "
                    f"least {len(str(deepest)) - PATH_LIMIT} characters shorter")
    return None


def ship_rule(crates: tuple[tuple[str, dict], ...], target: str, directory: pathlib.Path,
              libraries: tuple[str, ...]) -> tuple[pathlib.Path, pathlib.Path, shipped_names.Rule]:
    """The packaging rule's configuration for the libraries of `crates` built for `target`, written
    into `directory` (`build_normalization.write_ship_config`), the argument file it names, which the
    link reads the rule's directories from (`StableLink`), and the check every file packaged of
    them is held to: no mapped path of the build left, no internal name of their graphs, their own
    names `libraries` apart. Each crate comes with `cargo metadata` of the workspace it is built
    in, read for the target; one configuration maps the files and the directories of every one of
    them, since each build reads it. The toolchain's virtual root is mapped and not refused: its
    library sources are the toolchain's public names (`shipped_names.py`)."""
    sources = list(dict.fromkeys(source for crate_name, metadata in crates
                                 for source in build_normalization.ship_sources(metadata, crate_name)))
    maps = build_normalization.ship_mappings(sources, build_prefixes(crates))
    config = build_normalization.write_ship_config(maps, directory, target)
    args = build_normalization.write_ship_args(maps, directory)
    internal = sorted({found for crate_name, metadata in crates
                       for found in shipped_names.internal_names(metadata, crate_name)})
    return config, args, shipped_names.Rule(forbidden=tuple(src for src, _ in maps if not src.startswith("/rustc/")),
                                      internal=tuple(internal), own=tuple(libraries))


def build_prefixes(crates: tuple[tuple[str, dict], ...]) -> list[tuple[str, str]]:
    """The directories of the build of the libraries of `crates` (each with `cargo metadata` of the
    workspace it is built in), each with its role (`build_normalization.ship_prefixes`): the ones the
    packaging rule maps and the input digest names its reads by (`build_inputs.Roots`)."""
    sysroot, commit = build_normalization.rustc_facts(CRATES)
    return list(dict.fromkeys(prefix for _, metadata in crates
                              for prefix in build_normalization.ship_prefixes(metadata, None, sysroot, commit)))


def input_roots(crates: tuple[tuple[str, dict], ...], products: tuple[pathlib.Path, ...] = ()) -> build_inputs.Roots:
    """The directories the reads of the build of `crates` are named by (`build_prefixes`), with the
    directories `products` it writes beside cargo's, and the system's directory of temporary files."""
    return build_inputs.Roots.of(build_prefixes(crates), (*(str(p) for p in products), tempfile.gettempdir()))


def input_tools(target: str, c_compiler: Mapping[str, str]) -> dict[str, str]:
    """What builds a library for `target`, as the input digest states it: the Rust toolchain's own
    words (`rustc -vV`, `cargo -vV`, run where the toolchain file pins them), the target, and the C
    compiler and CMake a build script runs (`c_compiler`, empty where none runs)."""
    return {"rustc": run(["rustc", "-vV"], CRATES).strip(), "cargo": run(["cargo", "-vV"], CRATES).strip(),
            "target": target, **c_compiler}


def c_compiler_identity(instances: list[dict], cmake_said: str | None, banner: str) -> dict[str, str]:
    """The C compiler a crate's build script compiles with on a Windows host: the MSVC toolset of the
    pinned installation (`pinned_instance`), which `toolset_env` holds cc to, the `banner` its cl
    states (`cl_banner`), since two builds of the compiler are installed under one toolset's name, and
    the first line of what its cmake printed (`host_toolchain`)."""
    chosen = pinned_instance(instances)
    lines = (cmake_said or "").strip().splitlines()
    return {"msvc": f"MSVC {chosen['toolset']}" if chosen else "none", CL_TOOL: banner if chosen else "none",
            "cmake": lines[0].strip() if lines else "none"}


def input_record(runs: list[build_inputs.CargoRun], roots: build_inputs.Roots, more: build_inputs.Reads,
                 env: Mapping[str, str], tools: Mapping[str, str]) -> dict:
    """The record of a build that ran the cargo commands `runs` and read `more` beside them, in the
    environment `env`, with `tools` (`build_inputs.record`). A file the build's dep-info or build
    scripts name that the record does not hold refuses it (`build_inputs.misses`), and so does a
    unit no dep-info names a file of (`build_inputs.DepInfos`)."""
    reads = build_inputs.Reads()
    try:
        for made in runs:
            reads.merge(build_inputs.run_reads(made, roots))
        reads.merge(more)
        reads.env.update(build_inputs.reaching_env(env))
        held = build_inputs.record(reads, roots, tools)
    except build_inputs.InputError as err:
        raise Refusal(f"what the build read is not known: {err}") from err
    missed = [miss for made in runs for miss in build_inputs.misses(build_inputs.dep_info_reads(made, roots.windows),
                                                                    held, roots)]
    if missed:
        raise Refusal("the input digest leaves out what the build read: " + "; ".join(missed[:8])
                      + (f" and {len(missed) - 8} more" if len(missed) > 8 else ""))
    return held


def merged_metadata(*metadatas: dict) -> dict:
    """`cargo metadata` of the packages of every workspace of `metadatas`, each package once (by its
    id, which names its source, so one package of two workspaces is one) and each workspace's
    members members of it: the libraries of a package are built in more than one workspace when a
    pinning repository builds the core, and the notices cover what any of them links."""
    packages = {pkg["id"]: pkg for metadata in metadatas for pkg in metadata["packages"]}
    members = list(dict.fromkeys(m for metadata in metadatas for m in metadata["workspace_members"]))
    return {**metadatas[0], "packages": list(packages.values()), "workspace_members": members}


# What `--type-check` adds to each build's configuration: every warning of the library's own crates
# is an error. A key of the configuration's and not `RUSTFLAGS`: cargo joins the flags of every
# table that matches the target, so these join the configuration's own (the split form's cfg
# among them), where `RUSTFLAGS` would replace them all.
TYPE_CHECK_CONFIG = "target.'cfg(windows)'.rustflags = ['-D', 'warnings']"


def type_check_config(target: str) -> str:
    """`TYPE_CHECK_CONFIG` for a check of `target`, whose family names the table the flags stand in."""
    return TYPE_CHECK_CONFIG if "-windows-" in target else TYPE_CHECK_CONFIG.replace("cfg(windows)", "cfg(unix)")


# The directory under cargo's target directory the type checks write in, apart from the builds.
TYPE_CHECK_DIR = "pico-type-check"
# The native libraries a type check does not build, by package and by its `links` name: a check
# links nothing, and each is C its build script compiles for the target (Mbed TLS through CMake),
# which a host with no C compiler of that target cannot. Cargo runs no build script of a `links`
# name the configuration overrides for the target (`target.<triple>.<links>`), so an override that
# links nothing stands in for it. That holds the check to the build only while the build script's
# output is link directives and metadata alone; a `rustc-cfg` or `rustc-env` would change what
# the crate compiles to, and the selftest refuses one (`override_findings`). The C side itself is
# compiled by the package's build on Windows.
UNBUILT_LINKS = (("wz-tls-mbedtls", "wz_tls_mbedtls"),)


def unbuilt_config(target: str, links: str) -> str:
    """The configuration that stands in for the build script of the `links` name `links` for
    `target`: no library linked."""
    return f"target.{target}.{links}.rustc-link-lib = []"


def override_findings(manifest: str, build_script: str, links: str) -> list[str]:
    """Why a package whose manifest is `manifest` and build script `build_script` cannot have its
    build script stood in for in a type check under the `links` name `links`: the manifest names
    another, or the script prints what changes the crate's compile and not only its link."""
    findings = []
    if not re.search(rf'^links\s*=\s*"{re.escape(links)}"\s*$', manifest, re.MULTILINE):
        findings.append(f"its manifest names no `links = \"{links}\"`")
    for key in ("rustc-cfg", "rustc-env"):
        if re.search(rf"cargo::?{key}=", build_script):
            findings.append(f"its build script prints `{key}`, which a stand-in would not")
    return findings


def type_check_commands(features: list[str], env: dict[str, str], ext_env: dict[str, str],
                        ext_declared: set[str], target: str, form: str, target_root: pathlib.Path,
                        patches: list[str]) -> list[tuple[str, list[str], dict[str, str]]]:
    """The cargo checks `--type-check` runs of a profile's build for `target` in `form`: each build
    of `NOSTD_BUILDS` of each library of the form, composed as `build` composes that library's
    link (`capi_library_build.cargo_command`: the profile, the configuration, the profile's feature
    list with its `patches` and its environment `env`), with `cargo check` in the
    place of the link, `type_check_config` after the configuration and the native libraries of
    `UNBUILT_LINKS` stood in for (`unbuilt_config`); the additional library takes
    the features of the list it declares (`ext_declared`) and its own environment (`ext_env`,
    `ext_environment`). The packaging rule's configuration is left
    out: it maps the paths a build writes, which no check reads. Each check is (what it checks, the
    command, its environment over the caller's)."""
    lib_args = library_args(features, patches=patches)
    ext_args = ext_library_args(ext_features(features, ext_declared), patches)
    crates = [(LIB_CRATE, lib_args, env)] + ([(EXT_CRATE, ext_args, ext_env)] if form == "split" else [])
    configs: list[pathlib.Path | str] = [capi_library_build.NOSTD_CONFIG,
                                         *([APART_CONFIG] if form == "split" else []), type_check_config(target),
                                         *(unbuilt_config(target, links) for _, links in UNBUILT_LINKS)]
    checks = []
    for where, profile_args in NOSTD_BUILDS:
        profile = profile_args[profile_args.index("--profile") + 1] if "--profile" in profile_args else None
        for crate, args, crate_env in crates:
            checks.append((f"{crate} {where}", capi_library_build.cargo_command(
                ROOT / "Cargo.toml", crate, target, list(configs), args, profile=profile, tool="check",
                target_dir=target_root / TYPE_CHECK_DIR), dict(crate_env)))
    return checks


# The widths `--type-check-release` checks the host profiles for: every width a package is made for
# (`ARCHES`). A file compiled for Windows alone, in one profile's feature set (a Windows file of the
# single-threaded arm that reaches a module of the multi-threaded one), is compiled by no check of a
# Linux host but this one, and by the Windows package job only after the change lands.
# `--dll-check-release` links for its own widths (`RELEASE_DLL_CHECK_ARCHES`).
RELEASE_CHECK_ARCHES = ("x64", "x86")
# The profile of the library a program is given on each platform, the multi-threaded host profile.
SHIPPED_PROFILE = RELEASE_PROFILES[0]


def release_type_checks() -> tuple[list[str], list[str], list[str]]:
    """What `--type-check-release` checks, as `type_check` takes it: every host profile
    (`RELEASE_PROFILES`), for each width of `RELEASE_CHECK_ARCHES`, in each package form
    (`RELEASE_FORMS`)."""
    return list(RELEASE_PROFILES), list(RELEASE_CHECK_ARCHES), list(RELEASE_FORMS)


def shipped_target(decl: Mapping, platform: str) -> str:
    """The triple `--type-check-shipped` checks the shipped library for: the platform's row's."""
    found = [p["triple"] for p in decl["platforms"] if p["id"] == platform]
    if not found:
        raise Refusal(f"{platform} is no platform of the build declaration ({', '.join(p['id'] for p in decl['platforms'])})")
    return found[0]


def cargo_checked(cmd: list[str], env: dict[str, str]) -> tuple[int, str]:
    """The exit of `cmd`, a cargo command whose words go on to standard error as it says them, and the
    compiler's first error of them."""
    import first_error  # noqa: PLC0415 -- an ABI's filing imports this module, and is keyed by all it reads

    with subprocess.Popen(cmd, cwd=CRATES, env={**os.environ, **env}, stderr=subprocess.PIPE, encoding="utf-8",
                          errors="replace") as cargo:
        error = first_error.heard(cargo.stderr, sys.stderr)
    return cargo.returncode, error


def type_check(profiles: list[str], arches: list[str], forms: list[str], shipped: str | None = None) -> int:
    """`--type-check`: every check `type_check_commands` composes of each registered profile of
    `profiles` for each width of `arches` in each form of `forms`, or for the platform `shipped` in the
    place of the widths and in a target directory of its own, on any host the target's
    standard library is installed on, each with its verdict line; 1 when any failed. The profile
    is resolved as `build` resolves it, and an environment that states a limit or a policy is
    refused as there."""
    stated = stated_in_environment(dict(os.environ))
    if stated:
        raise Refusal(f"the environment states {', '.join(stated)}; the package's build is its profile's "
                      "alone, so unset them")
    decl = wz_config.load_decl()
    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    metadata = json.loads(run(members_metadata_command(ROOT / "Cargo.toml"), CRATES))
    ext = next((p for p in metadata["packages"] if p["name"] == EXT_CRATE), None)
    if ext is None:
        raise Refusal(f"{EXT_CRATE} is no package of the crates workspace")
    declared = set(ext["features"]) - {"default"}
    target_root = pathlib.Path(metadata["target_directory"])
    targets = {arch: ARCHES[arch][0] for arch in arches}
    if shipped is not None:
        targets, target_root = {shipped: shipped_target(decl, shipped)}, target_root / shipped
    failed = 0
    errors: list[str] = []
    for name in profiles:
        plan = resolve_build(decl, "--profile", name)
        features = library_features(plan["features"], table)
        for arch, target in targets.items():
            for form in forms:
                for what, cmd, env in type_check_commands(features, plan["env"], plan["ext_env"], declared,
                                                          target, form, target_root, plan["patches"]):
                    trace(cmd)
                    code, error = cargo_checked(cmd, env)
                    failed += code != 0
                    if code != 0 and error:
                        errors.append(error)
                    say(f"pico-type-check: {name} {arch} {form}: {what}: {'OK' if code == 0 else 'FAIL'}")
    if errors:
        import first_error  # noqa: PLC0415 -- as in `cargo_checked`

        # Last, since bx carries only the last lines of the form this is run as (leg_forms.error_of).
        say(first_error.told(errors[0]))
    return 1 if failed else 0


# The directory under cargo's target directory the DLL checks link in, apart from the builds and the
# type checks.
DLL_CHECK_DIR = "pico-dll-check"


def dll_check_stand_in(target: str, target_root: pathlib.Path) -> tuple[pathlib.Path, bytes]:
    """The object a DLL check hands the linker for the C it does not build (`UNBUILT_LINKS`), and where it stands: it
    defines what the Rust of the library calls of that C and asks for what that C calls, so the linker refuses a name
    nothing defines. It is named by its bytes, since cargo links again for another argument and not for another file."""
    try:
        data = pico_windows_c_names.tree_stand_in(target)
    except pico_windows_c_names.Refusal as err:
        raise Refusal(str(err)) from err
    return (target_root / DLL_CHECK_DIR
            / f"{pico_windows_c_names.CRATE}-{hashlib.sha256(data).hexdigest()[:16]}.obj"), data


# The link of a DLL whose bytes name no directory of the build (`wz_cdylib_build::stable_link`): the
# program `wz-stable-link` of the crate, built for the host, is the target's linker, and runs the
# toolchain's `rust-lld` where each directory of the packaging rule stands under its token. rustc links in
# a directory it names at random for each link, and `lld-link` records the paths it read in the
# symbols, whose digest is the image's identity and its `/Brepro` time stamp: linked by `rust-lld`
# alone, two builds of one commit differed in both.
STABLE_LINK_CRATE = "wz-cdylib-build"
STABLE_LINK_PROGRAM = "wz-stable-link"
# The variable the program reads the packaging rule's arguments from (`stable_link::LINK_ROOTS_ENV`).
LINK_ROOTS_ENV = "WZ_LINK_ROOTS"
# Where the program is built, in the target directory of the build that links through it.
STABLE_LINK_DIR = "wz-stable-link"
# What a package's build sets for its target and a build of the program for the host must not read.
TARGET_BUILD_VARS = ("CARGO_BUILD_TARGET", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")


@dataclass(frozen=True)
class StableLink:
    """The linker program `program` a DLL is linked through, and the packaging rule's argument file
    `roots` it reads the directories of the build from, each with its token; and the cargo command
    that built the program, whose reads are the build's too (`built`, None for a program given)."""
    program: pathlib.Path
    roots: pathlib.Path
    built: build_inputs.CargoRun | None = None

    def config(self, target: str) -> str:
        """The configuration that has `target`'s DLL linked through the program. Given after the
        library's own (`capi_library_build.NOSTD_CONFIG`, which names `rust-lld`), it is the one
        cargo takes. A path a TOML literal string cannot hold is refused."""
        if "'" in str(self.program):
            raise Refusal(f"{self.program} has a quote in its path, which a TOML literal string cannot hold")
        if not re.fullmatch(r"[A-Za-z0-9_.-]+", target):
            raise Refusal(f"{target!r} is not a target triple")
        return f"target.{target}.linker = '{self.program}'"

    def env(self) -> dict[str, str]:
        """The environment of a link through the program: the packaging rule's argument file."""
        return {LINK_ROOTS_ENV: str(self.roots)}


def stable_link_command(target_root: pathlib.Path) -> list[str]:
    """The build of the program for the host, in `STABLE_LINK_DIR` of the target directory
    `target_root`, held to the workspace's lock, its report in JSON (the input digest reads its units)."""
    return ["cargo", "build", "--manifest-path", str(ROOT / "Cargo.toml"), "-p", STABLE_LINK_CRATE,
            "--bin", STABLE_LINK_PROGRAM, "--release", "--locked", "--target-dir", str(target_root / STABLE_LINK_DIR),
            "--message-format=json-render-diagnostics"]


def stable_link_program(target_root: pathlib.Path, windows: bool) -> pathlib.Path:
    """Where `stable_link_command` writes the program on a host of Windows or another."""
    return target_root / STABLE_LINK_DIR / "release" / f"{STABLE_LINK_PROGRAM}{'.exe' if windows else ''}"


def stable_link(target_root: pathlib.Path, roots: pathlib.Path, env: Mapping[str, str]) -> StableLink:
    """The link through the program with the packaging rule's argument file `roots`, the program
    built first (`stable_link_command`, which cargo answers from its build when nothing moved) in
    the environment `env` less what it sets for the package's target (`TARGET_BUILD_VARS`)."""
    command = stable_link_command(target_root)
    host_env = {key: value for key, value in env.items() if key not in TARGET_BUILD_VARS}
    report = run(command, CRATES, host_env)
    program = stable_link_program(target_root, sys.platform == "win32")
    if not program.is_file():
        raise Refusal(f"the build of {STABLE_LINK_PROGRAM} wrote no {program}")
    return StableLink(program, roots, build_inputs.CargoRun(report, tuple(command), str(CRATES), host_env, str(ROOT)))


def release_link_commands(features: list[str], env: dict[str, str], target: str, target_dir: pathlib.Path,
                          configs: tuple[pathlib.Path | str, ...] = (), rustc_args: tuple[str, ...] = (),
                          *, patches: list[str]) -> list[tuple[str, list[str], dict[str, str]]]:
    """The links of wz's one library of a profile for `target`, each build of `NOSTD_BUILDS` composed
    as `build` composes that library's link (`capi_library_build.cargo_command`: the profile and
    its configuration, then `configs`, the profile's feature list with its `patches`
    (`library_args`) and its environment `env` with the debug information of `DEBUG_INFO_ENV`,
    `LINK_ARGS` and then `rustc_args`), in the target directory `target_dir`. Each link is (which
    build, the command, its environment over the caller's)."""
    out = []
    for where, profile_args in NOSTD_BUILDS:
        profile = profile_args[profile_args.index("--profile") + 1] if "--profile" in profile_args else None
        out.append((where, capi_library_build.cargo_command(
            ROOT / "Cargo.toml", LIB_CRATE, target, [capi_library_build.NOSTD_CONFIG, *configs],
            library_args(features, patches=patches), profile=profile, tool="rustc", target_dir=target_dir,
            message_format="json-render-diagnostics", rustc_args=(*LINK_ARGS, *rustc_args)),
            {**env, **DEBUG_INFO_ENV}))
    return out


def dll_check_commands(features: list[str], patches: list[str], env: dict[str, str], target: str,
                       target_root: pathlib.Path, ship_config: pathlib.Path, link_map: pathlib.Path,
                       stable: StableLink) -> list[tuple[str, list[str], dict[str, str]]]:
    """The links `--dll-check-release` runs of a profile's one library for `target`: the package's
    links (`release_link_commands`) with the packaging rule's `ship_config`, through the linker
    `stable` as a package's are, in a target directory of its own, with the native libraries of
    `UNBUILT_LINKS` stood in for (`unbuilt_config`, `dll_check_stand_in`), and the map written
    to `link_map` as a package's first link writes it."""
    return release_link_commands(features, {**env, **stable.env()}, target, target_root / DLL_CHECK_DIR,
                                 (ship_config, stable.config(target),
                                  *(unbuilt_config(target, links) for _, links in UNBUILT_LINKS)),
                                 (*capi_library_build.first_link_args(link_map),
                                  "-C", f"link-arg={dll_check_stand_in(target, target_root)[0]}"), patches=patches)


def release_image_refusal(features: list[str], where: str, image: bytes, file: str) -> list[str]:
    """What `build` refuses the `where` build's DLL `image`, packaged as `file`, of a library of
    `features` for, as the release image of a library without `std`
    (`shipped_names.release_image_findings`): nothing of another build than the release's, nor of a
    build that asks for the panic's report formatted (`PANIC_REPORT_FEATURE`), which keeps the
    places of its panics by design."""
    if where != "release" or PANIC_REPORT_FEATURE in features:
        return []
    return shipped_names.release_image_findings(image, file)


def linked_findings(linked: LinkedLibrary, rule: shipped_names.Rule, own: tuple[str, ...]) -> list[str]:
    """What `build` refuses a package for in the DLL and the import library of the one library's link
    `linked`: an import or an export that keeps the DLL from loading on a machine without Visual
    Studio (`library_findings`), what keeps it from taking part in Control Flow Guard
    (`guard_findings`), a mapped path of the build or an internal name (`rule`), a name of the
    core (`shipped_names.core_name_findings`), the package's own words `own` apart, and what tells
    how the DLL is made (`shipped_names.release_image_findings`), since the DLL is a host
    profile's, which asks for no panic's report formatted; and a directory of the build in its symbols
    (`shipped_names.symbol_findings`), of which its identity is a digest. Each finding names its file by
    its file name."""
    image = linked.dll.read_bytes()
    out = [f"{linked.dll.name}: {finding}" for finding in library_findings(image) + guard_findings(image)]
    out += shipped_names.release_image_findings(image, linked.dll.name)
    for path in (linked.dll, linked.implib):
        out += shipped_names.path_findings(path, rule, path.parent)
        out += shipped_names.core_name_findings(path.read_bytes(), path.name, own)
    return out + shipped_names.symbol_findings(linked.pdb, rule)


# The widths `--dll-check-release` links the host profiles for: every width a package is made for.
# What the loader refuses can be in the DLL of one width alone: an x86 import entry's name is not the
# name the loader is told, and an x64 one's is (`import_name_findings`).
RELEASE_DLL_CHECK_ARCHES = ("x64", "x86")


def release_dll_checks() -> tuple[list[str], list[str]]:
    """What `--dll-check-release` links, as `dll_check` takes it: every host profile
    (`RELEASE_PROFILES`), for each width of `RELEASE_DLL_CHECK_ARCHES`, in the one package form,
    whose library is the one library."""
    return list(RELEASE_PROFILES), list(RELEASE_DLL_CHECK_ARCHES)


# The widths `--dll-check-release` links the switch arms of each host profile for
# (`switch_arm_symbols`): which doors a switch leaves out is the headers' and the library's at either
# width, and a width the package itself is linked for apart.
SWITCH_ARM_ARCHES = ("x64",)
# A line of a profile's header that a fragment merged after it states as the profile does.
FRAGMENT_HEAD_RE = re.compile(r"#\s*(?:wz-preset|catalog|base):")


def switch_arm_symbols(decl: dict, features: list[str], off: set[str]) -> list[tuple[str, tuple[str, ...]]]:
    """The arms `--dll-check-release` holds a package library of `features` to besides its own
    build: one for each capability of the library that a zenoh-pico switch (`Z_FEATURE_*`) maps to,
    a `maps` row of the declaration's `upstream_switch`, while a header states one of its switches,
    none of them being among `off` (`wz_config.header_off_switches`); each once, in the
    declaration's order. An arm is the capability and the Kconfig symbols an arm without it sets n:
    its own and that of every capability of the library that implies it, directly or through
    another, so the arm is the library with the capability's switches at 0 and nothing that needs
    them."""
    caps = decl["caps"]

    def implied(cid: str, seen: set[str]) -> set[str]:
        for other in caps[cid].get("implies", []):
            if other in caps and other not in seen:
                seen.add(other)
                implied(other, seen)
        return seen

    switches: dict[str, list[str]] = {}
    for row in decl["switches"]:
        cid = str(row.get("anchor", "")).removeprefix(wz_config.PICO_DROP_IN)
        if (row.get("original") == "zenoh-pico" and row.get("class") == "maps"
                and str(row.get("switch", "")).startswith("Z_FEATURE_") and cid in caps and cid in features):
            switches.setdefault(cid, []).append(row["switch"])
    arms = []
    for cid, named in switches.items():
        if set(named) <= off:
            continue
        needing = sorted(other for other in caps if other in features and cid in implied(other, set()))
        arms.append((cid, tuple(caps[name]["kconfig"] for name in (cid, *needing))))
    return arms


# The arms of a host profile that no build is: the profile states a choice that holds the
# capability on, so the resolver refuses the arm without it. By capability: the Kconfig symbol the
# profile states `y` that does, and why. `arm_resolution` holds the rows both ways: an arm that does
# not resolve with no row, a row whose arm resolves, and a row whose symbol the profile does not state
# are each a finding.
UNBUILDABLE_ARMS = {
    "link-tcp": ("WZ_POLICY_TLS_EMPTY_ROOTS_REFUSED",
                 "the profile states the tls-empty-roots-refused policy, which only a build with a TLS link has, "
                 "and the tls/ link dials over TCP"),
    "peer": ("WZ_ROLE_PEER", "the profile's role is peer, and that role selects the capability"),
}


def arm_resolution(cid: str, profile_text: str, refused: str | None) -> tuple[str | None, str | None]:
    """What the DLL check says of the arm without `cid` of the profile whose text is `profile_text`,
    `refused` the resolver's words where it refused the arm and None where it resolved: the line it
    says where the arm is no build (`UNBUILDABLE_ARMS`), and the finding where the table and the
    resolver disagree. (None, None) for an arm that resolves and has no row."""
    row = UNBUILDABLE_ARMS.get(cid)
    if refused is None:
        return None, (f"the arm without {cid} resolves, so the row of UNBUILDABLE_ARMS that says no build is it "
                      "no longer holds" if row else None)
    if row is None:
        return None, f"the arm without {cid} does not resolve and no row of UNBUILDABLE_ARMS says why: {refused}"
    symbol, why = row
    if f"CONFIG_{symbol}=y" not in profile_text.splitlines():
        return None, (f"the arm without {cid} does not resolve, and the profile does not state CONFIG_{symbol}=y, "
                      f"which its row of UNBUILDABLE_ARMS gives as why: {refused}")
    return f"not linked, no build is it: {why} (CONFIG_{symbol}=y)", None


def arm_fragment(profile_text: str, symbols: tuple[str, ...]) -> str:
    """The fragment merged after the profile whose text is `profile_text` that sets each of the
    Kconfig symbols `symbols` n: the profile's own header lines (`FRAGMENT_HEAD_RE`), which a
    fragment states as its profile does, and a line for each symbol."""
    head = [line for line in profile_text.splitlines() if FRAGMENT_HEAD_RE.match(line)]
    return "".join(f"{line}\n" for line in head) + "".join(f"CONFIG_{symbol}=n\n" for symbol in symbols)


def dll_check_link(plan: dict, features: list[str], target: str, target_root: pathlib.Path,
                   ship_config: pathlib.Path, stable: StableLink, at: int,
                   where: str) -> tuple[LinkedLibrary, pathlib.Path, build_inputs.CargoRun]:
    """The files of the link `at` of `dll_check_commands` of the one library of `features`, the
    library's of the resolved build `plan`, whose patches and environment the link takes, for `target`, the `where` build, the directory that holds its map (`linked_with`), and the cargo
    command that made the link, whose units the input digest reads."""
    made: list[build_inputs.CargoRun] = []

    def link(directory: pathlib.Path) -> str:
        placed, data = dll_check_stand_in(target, target_root)
        placed.parent.mkdir(parents=True, exist_ok=True)
        placed.write_bytes(data)
        _, cmd, link_env = dll_check_commands(features, plan["patches"], plan["env"], target, target_root, ship_config,
                                              directory / FIRST_LINK_MAP, stable)[at]
        run_env = {**os.environ, **link_env}
        report = run(cmd, CRATES, run_env)
        made.append(build_inputs.CargoRun(report, tuple(cmd), str(CRATES), run_env, str(ROOT)))
        return report
    report, place = linked_with(link, (FIRST_LINK_MAP,), lambda made: dll_key(made, LIBRARY),
                                target_root / DLL_CHECK_DIR / "first", lambda made: cargo_link_sources(made, LIBRARY))
    return reported_link(report, LIBRARY, f"{where} build"), place, made[-1]


def shipped_dll_check(width: str) -> tuple[list[str], list[str]]:
    """What `--dll-check-shipped` links, as `dll_check` takes it: the profile that ships, for `width`."""
    if width not in RELEASE_DLL_CHECK_ARCHES:
        raise Refusal(f"--dll-check-shipped takes one of {', '.join(RELEASE_DLL_CHECK_ARCHES)}, not {width!r}")
    return [SHIPPED_PROFILE], [width]


def dll_check(profiles: list[str], arches: list[str], plans: pathlib.Path | None = None, *, arms: bool = True) -> int:
    """`--dll-check-release`: each link `dll_check_commands` composes of each registered profile
    of `profiles` for each width of `arches`, on any host the target's standard library is
    installed on, the DLL and its import library held to `linked_findings` under the packaging rule
    of the library's graph (`ship_rule`) and the default names' own words, and the DLL's exports to
    what the package's headers declare (`header_export_findings`, the headers read by
    `build_header_doors`). For each width of `SWITCH_ARM_ARCHES`, each arm of each profile
    (`switch_arm_symbols`) whose headers declare other doors than the profile's is linked too and
    its exports held to its headers: a door a switch leaves in the headers and out of the DLL, or
    the reverse, is found in the build that has the switch off, which no host profile is. An arm
    that no build is (`UNBUILDABLE_ARMS`, held to the resolver by `arm_resolution`), or is the build
    of another check, is not linked, and says so; one that does not resolve with no row is a
    failure. Each link has its verdict line, an arm's with the seconds its link took; 1 when any
    failed. With `plans`, each host profile's links are held to its plan there (`<ID>.json`, `ordered_link`) and
    what it places is said. Without `arms` no switch arm is linked. A link that fails is refused (exit 2). The profile is resolved as `build` resolves it, and an environment
    that states a limit or a policy is refused as there. Each link of a host profile is a build
    the input digest is held to: one that leaves out a file the link's units or build scripts name
    is a failure of that link (`input_record`)."""
    stated = stated_in_environment(dict(os.environ))
    if stated:
        raise Refusal(f"the environment states {', '.join(stated)}; the package's build is its profile's "
                      "alone, so unset them")
    decl = wz_config.load_decl()
    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    own = package_own_words((LIBRARY,), DEFAULT_EXT_HEADER, LIB_CRATE, ())
    failed = 0
    for arch in arches:
        target = ARCHES[arch][0]
        try:
            lib_crate = capi_library_build.library_crate(ROOT / "Cargo.toml", LIB_CRATE, target, LIBRARY)
            platform = wz_config.platform_of_triple(decl, target)
        except (capi_library_build.Refusal, ValueError) as err:
            raise Refusal(str(err)) from err
        target_root = pathlib.Path(lib_crate.metadata["target_directory"])
        ship_config, ship_roots, ship_check = ship_rule(((LIB_CRATE, lib_crate.metadata),), target,
                                                        target_root / DLL_CHECK_DIR, (LIBRARY,))
        stable = stable_link(target_root, ship_roots, os.environ)
        roots = input_roots(((LIB_CRATE, lib_crate.metadata),))
        tools = input_tools(target, {})
        released: dict[str, tuple[list[str], set[str]]] = {}
        digests: set[str] = set()
        for name in profiles:
            plan = resolve_build(decl, "--profile", name)
            features = library_features(plan["features"], table)
            with tempfile.TemporaryDirectory() as tmp:
                declared, defined, switches = build_header_doors(decl, features, plan["env"], arch,
                                                                 pathlib.Path(tmp))
            released[name] = (features, declared)
            digests.add(build_digest(plan))
            layout = None if plans is None else read_plan(plans / f"{name}.json")
            if layout is not None:
                refused = plan_refusal(layout.plan, tree_source().word(), build_digest(plan), LIB_CRATE)
                if refused:
                    raise Refusal(refused)
            for at, (where, _) in enumerate(NOSTD_BUILDS):
                linked, place, made = dll_check_link(plan, features, target, target_root, ship_config, stable,
                                                     at, where)
                found = linked_findings(linked, ship_check, own)
                # The build's own reads held to the digest made of them, on a build of the library.
                try:
                    digest = input_record([made, *([stable.built] if stable.built else [])], roots,
                                          build_inputs.Reads(), made.env, tools)["digest"]
                    say(f"pico-dll-check: {name} {arch} {where}: its input digest {digest} holds every file "
                        f"the build read: OK")
                except Refusal as err:
                    found.append(str(err))
                exports = pe_exports(linked.dll.read_bytes())
                link_map = place / FIRST_LINK_MAP
                found += map_findings(link_map.read_text(encoding="utf-8", errors="replace"), exports,
                                      target.startswith("i686-"))
                if layout is not None:
                    try:
                        say(f"pico-dll-check: {name} {arch} {where}: "
                            f"{layout_line(ordered_link(target, layout, link_map, place)[1])}")
                    except Refusal as err:
                        found.append(str(err))
                found += header_export_findings(declared, defined, {linked.dll.name: exports}, switches)
                for finding in found:
                    print(f"  pico-dll-check: {finding}", file=sys.stderr)
                failed += bool(found)
                say(f"pico-dll-check: {name} {arch} {where}: {'FAIL' if found else 'OK'}")
        if not arms or arch not in SWITCH_ARM_ARCHES:
            continue
        off = wz_config.header_off_switches(decl, platform)
        for name in profiles:
            features, base_declared = released[name]
            profile_text = profile_input.registered(name).source.decode("utf-8")
            for cid, symbols in switch_arm_symbols(decl, features, off):
                label = f"{name} without {cid} {arch}"
                with tempfile.TemporaryDirectory() as tmp:
                    fragment = pathlib.Path(tmp) / f"{name}-without-{cid}.conf"
                    fragment.write_text(arm_fragment(profile_text, symbols), encoding="utf-8")
                    try:
                        arm = resolve_profile(decl, name, (fragment,))
                        refused = None
                    except Refusal as err:
                        refused = str(err)
                    said, finding = arm_resolution(cid, profile_text, refused)
                    if finding is not None:
                        print(f"  pico-dll-check: {finding}", file=sys.stderr)
                        failed += 1
                        say(f"pico-dll-check: {label}: FAIL")
                    if refused is not None:
                        if said is not None:
                            say(f"pico-dll-check: {label}: {said}")
                        continue
                    if build_digest(arm) in digests:
                        say(f"pico-dll-check: {label}: not linked, it is the build of another check")
                        continue
                    digests.add(build_digest(arm))
                    arm_features = library_features(arm["features"], table)
                    declared, defined, switches = build_header_doors(decl, arm_features, arm["env"], arch,
                                                                     pathlib.Path(tmp) / "headers")
                if declared == base_declared:
                    say(f"pico-dll-check: {label}: not linked, its headers declare what {name}'s do")
                    continue
                for at, (where, _) in enumerate(NOSTD_BUILDS):
                    started = time.monotonic()
                    linked, _, _ = dll_check_link(arm, arm_features, target, target_root, ship_config,
                                                  stable, at, where)
                    found = header_export_findings(declared, defined,
                                                   {linked.dll.name: pe_exports(linked.dll.read_bytes())}, switches)
                    for finding in found:
                        print(f"  pico-dll-check: {finding}", file=sys.stderr)
                    failed += bool(found)
                    say(f"pico-dll-check: {label} {where}: its headers declare what its DLL exports: "
                        f"{'FAIL' if found else 'OK'} (linked in {round(time.monotonic() - started)} s)")
    return 1 if failed else 0


# ---------------------------------------------------------------------------
# Two builds of one commit, byte for byte
# ---------------------------------------------------------------------------


def laid_out(rows: tuple[tuple[str, int], ...]) -> tuple[tuple[str, int, int], ...]:
    """Fields of (name, size) in order as (name, offset, size), each after the one before it."""
    out, at = [], 0
    for name, size in rows:
        out.append((name, at, size))
        at += size
    return tuple(out)


# The headers of a PE image by winnt.h's names: `IMAGE_FILE_HEADER`, the optional header of PE32 and of
# PE32+ up to its data directories (`IMAGE_OPTIONAL_HEADER32`, `IMAGE_OPTIONAL_HEADER64`), a row of the
# section table (`IMAGE_SECTION_HEADER`), an entry of the debug directory (`IMAGE_DEBUG_DIRECTORY`) and
# the CodeView record a debug entry points at, which names the symbols by their GUID and age.
COFF_FIELDS = laid_out((("Machine", 2), ("NumberOfSections", 2), ("TimeDateStamp", 4), ("PointerToSymbolTable", 4),
                        ("NumberOfSymbols", 4), ("SizeOfOptionalHeader", 2), ("Characteristics", 2)))
OPTIONAL_HEAD = (("Magic", 2), ("MajorLinkerVersion", 1), ("MinorLinkerVersion", 1), ("SizeOfCode", 4),
                 ("SizeOfInitializedData", 4), ("SizeOfUninitializedData", 4), ("AddressOfEntryPoint", 4),
                 ("BaseOfCode", 4))
OPTIONAL_MIDDLE = (("SectionAlignment", 4), ("FileAlignment", 4), ("MajorOperatingSystemVersion", 2),
                   ("MinorOperatingSystemVersion", 2), ("MajorImageVersion", 2), ("MinorImageVersion", 2),
                   ("MajorSubsystemVersion", 2), ("MinorSubsystemVersion", 2), ("Win32VersionValue", 4),
                   ("SizeOfImage", 4), ("SizeOfHeaders", 4), ("CheckSum", 4), ("Subsystem", 2),
                   ("DllCharacteristics", 2))
DATA_DIRECTORIES = ("Export", "Import", "Resource", "Exception", "Security", "BaseRelocation", "Debug",
                    "Architecture", "GlobalPtr", "TLS", "LoadConfig", "BoundImport", "IAT", "DelayImport",
                    "CLRRuntime", "Reserved")
SECTION_FIELDS = laid_out((("Name", 8), ("VirtualSize", 4), ("VirtualAddress", 4), ("SizeOfRawData", 4),
                           ("PointerToRawData", 4), ("PointerToRelocations", 4), ("PointerToLinenumbers", 4),
                           ("NumberOfRelocations", 2), ("NumberOfLinenumbers", 2), ("Characteristics", 4)))
DEBUG_FIELDS = laid_out((("Characteristics", 4), ("TimeDateStamp", 4), ("MajorVersion", 2), ("MinorVersion", 2),
                         ("Type", 4), ("SizeOfData", 4), ("AddressOfRawData", 4), ("PointerToRawData", 4)))
CODEVIEW_FIELDS = laid_out((("Signature", 4), ("Guid", 16), ("Age", 4)))
DEBUG_TYPES = {2: "CODEVIEW", 12: "VC_FEATURE", 13: "POGO", 14: "ILTCG", 16: "REPRO", 20: "EX_DLLCHARACTERISTICS"}


def optional_fields(pe32: bool) -> tuple[tuple[str, int, int], ...]:
    """The fields of a PE32 (`pe32`) or a PE32+ optional header before its data directories."""
    width = 4 if pe32 else 8
    base = (("BaseOfData", 4), ("ImageBase", 4)) if pe32 else (("ImageBase", 8),)
    return laid_out((*OPTIONAL_HEAD, *base, *OPTIONAL_MIDDLE, ("SizeOfStackReserve", width),
                     ("SizeOfStackCommit", width), ("SizeOfHeapReserve", width), ("SizeOfHeapCommit", width),
                     ("LoaderFlags", 4), ("NumberOfRvaAndSizes", 4)))


def field_in(fields: tuple[tuple[str, int, int], ...], offset: int) -> str | None:
    return next((name for name, at, size in fields if at <= offset < at + size), None)


def pe_debug_field_at(image: bytes, offset: int) -> str | None:
    """The field of the debug directory of `image` (or of the data an entry of it points at) its byte
    at `offset` belongs to; None for a byte of neither."""
    try:
        sections, directories = pe_directories(image)
        if len(directories) <= 6 or not directories[6][0]:
            return None
        start = pe_offset(sections, directories[6][0])
    except Refusal:
        return None
    for index in range(directories[6][1] // 28):
        entry = start + 28 * index
        kind = int.from_bytes(image[entry + 12:entry + 16], "little")
        label = f"debug directory entry {index} ({DEBUG_TYPES.get(kind, kind)})"
        if entry <= offset < entry + 28:
            return f"{label}: {field_in(DEBUG_FIELDS, offset - entry)}"
        size = int.from_bytes(image[entry + 16:entry + 20], "little")
        data = int.from_bytes(image[entry + 24:entry + 28], "little")
        if data <= offset < data + size:
            if kind == 2 and image[data:data + 4] == b"RSDS":
                return f"{label} data: {field_in(CODEVIEW_FIELDS, offset - data) or 'PdbFileName'}"
            return f"{label} data +{offset - data:#x}"
    return None


def pe_field_at(image: bytes, offset: int) -> str:
    """The field of the PE image `image` its byte at `offset` lies in, by winnt.h's names: a field of
    a header, of a data directory or of a row of the section table, of an entry of the debug
    directory or of the record it points at (the symbols' GUID and age), else the section it lies in
    and its offset there. Bytes that are no PE image say so."""
    try:
        rows = pe_facts.sections(image)
    except pe_facts.PeError:
        return "no PE image"
    if offset < 0x40:
        return f"DOS header: {'e_magic' if offset < 2 else 'e_lfanew' if offset >= 0x3C else 'a field before e_lfanew'}"
    pe = int.from_bytes(image[0x3C:0x40], "little")
    if offset < pe:
        return "DOS stub"
    if offset < pe + 4:
        return "PE signature"
    coff = pe + 4
    if offset < coff + 20:
        return f"COFF header: {field_in(COFF_FIELDS, offset - coff)}"
    opt = coff + 20
    table = opt + int.from_bytes(image[coff + 16:coff + 18], "little")
    if offset < table:
        fields = optional_fields(int.from_bytes(image[opt:opt + 2], "little") == 0x10B)
        named = field_in(fields, offset - opt)
        if named is not None:
            return f"optional header: {named}"
        index, part = divmod(offset - opt - (fields[-1][1] + fields[-1][2]), 8)
        directory = DATA_DIRECTORIES[index] if index < len(DATA_DIRECTORIES) else f"#{index}"
        return f"optional header: DataDirectory[{directory}].{'Size' if part >= 4 else 'VirtualAddress'}"
    if offset < table + 40 * len(rows):
        index, part = divmod(offset - table, 40)
        return f"section header {rows[index].name}: {field_in(SECTION_FIELDS, part)}"
    debug = pe_debug_field_at(image, offset)
    if debug is not None:
        return debug
    for row in rows:
        if row.offset <= offset < row.offset + row.stored:
            return f"section {row.name} +{offset - row.offset:#x}"
    return "past every section's stored bytes" if rows and offset >= max(r.offset + r.stored for r in rows) else "headers' padding"


# The records of a zip by APPNOTE.TXT's names: a local file header (4.3.7), a central directory
# header (4.3.12) and the end of the central directory (4.3.16).
ZIP_LOCAL_FIELDS = laid_out((("signature", 4), ("version needed", 2), ("flags", 2), ("compression", 2),
                             ("last modified time", 2), ("last modified date", 2), ("CRC-32", 4),
                             ("compressed size", 4), ("uncompressed size", 4), ("name length", 2),
                             ("extra length", 2)))
ZIP_CENTRAL_FIELDS = laid_out((("signature", 4), ("version made by", 2), ("version needed", 2), ("flags", 2),
                               ("compression", 2), ("last modified time", 2), ("last modified date", 2),
                               ("CRC-32", 4), ("compressed size", 4), ("uncompressed size", 4), ("name length", 2),
                               ("extra length", 2), ("comment length", 2), ("disk number", 2),
                               ("internal attributes", 2), ("external attributes", 4), ("local header offset", 4)))
ZIP_END_FIELDS = laid_out((("signature", 4), ("disk number", 2), ("central directory disk", 2),
                           ("entries on this disk", 2), ("entries", 2), ("central directory size", 4),
                           ("central directory offset", 4), ("comment length", 2)))


def zip_field_at(data: bytes, offset: int) -> str:
    """The record of the zip `data` its byte at `offset` lies in and its field, by APPNOTE.TXT's
    names, each entry by its name: a local header's field, its name or its compressed data, a
    central directory header's, or the end record's. Bytes no zip reader reads say so."""
    def u16(at: int) -> int:
        return int.from_bytes(data[at:at + 2], "little")

    def u32(at: int) -> int:
        return int.from_bytes(data[at:at + 4], "little")

    end = data.rfind(b"PK\x05\x06")
    if end < 0 or end + 22 > len(data):
        return "no zip"
    if offset >= end:
        return f"end of central directory: {field_in(ZIP_END_FIELDS, offset - end) or 'comment'}"
    central = u32(end + 16)
    entries: list[tuple[str, int, int]] = []
    at = central
    for _ in range(u16(end + 10)):
        if data[at:at + 4] != b"PK\x01\x02":
            return "no zip"
        name = data[at + 46:at + 46 + u16(at + 28)].decode("utf-8", "replace")
        size = 46 + u16(at + 28) + u16(at + 30) + u16(at + 32)
        if at <= offset < at + size:
            return f"central directory header of {name}: {field_in(ZIP_CENTRAL_FIELDS, offset - at) or 'name, extra or comment'}"
        entries.append((name, u32(at + 42), u32(at + 20)))
        at += size
    for name, local, compressed in entries:
        header = 30 + u16(local + 26) + u16(local + 28)
        if local <= offset < local + 30:
            return f"local header of {name}: {field_in(ZIP_LOCAL_FIELDS, offset - local)}"
        if local + 30 <= offset < local + header:
            return f"local header of {name}: name or extra"
        if local + header <= offset < local + header + compressed:
            return f"compressed data of {name} +{offset - local - header:#x}"
    return "bytes of no record"


def first_difference(a: bytes, b: bytes) -> int | None:
    """The offset of the first byte `a` and `b` differ at, the shorter one's length where it is the
    start of the other; None for the same bytes."""
    common, step = min(len(a), len(b)), 1 << 16
    for start in range(0, common, step):
        end = min(start + step, common)
        if a[start:end] != b[start:end]:
            return start + next(i for i, (x, y) in enumerate(zip(a[start:end], b[start:end])) if x != y)
    return None if len(a) == len(b) else common


# The start of a PDB, the MSF container (`llvm/DebugInfo/MSF/MSFCommon.h`, `Magic`).
MSF_MAGIC = b"Microsoft C/C++ MSF 7.00\r\n\x1aDS\0\0\0"


def field_at(data: bytes, offset: int) -> str:
    """Where `offset` lies in `data`, read by what the bytes are: a PE image's field
    (`pe_field_at`), a zip's (`zip_field_at`), a PDB's block, or an archive's or other bytes."""
    if data[:2] == b"MZ":
        return pe_field_at(data, offset)
    if data[:4] == b"PK\x03\x04":
        return zip_field_at(data, offset)
    if data[:len(MSF_MAGIC)] == MSF_MAGIC and len(data) >= 36:
        block = int.from_bytes(data[32:36], "little") or 1
        return f"MSF block {offset // block} +{offset % block:#x} of a PDB"
    if data[:8] == b"!<arch>\n":
        return "an archive's bytes"
    return "bytes of no known layout"


def difference_findings(name: str, a: bytes, b: bytes) -> list[str]:
    """How the bytes of `name` in one build (`a`) and another (`b`) differ: the first offset and
    the field it lies in (`field_at`), and for two zips each entry that differs, read the same way,
    or is in one of them only. None for the same bytes."""
    at = first_difference(a, b)
    if at is None:
        return []
    out = [f"{name}: the bytes differ first at offset {at:#x} ({field_at(a, at)}), {len(a)} and {len(b)} bytes"]
    if a[:4] == b[:4] == b"PK\x03\x04":
        try:
            with zipfile.ZipFile(io.BytesIO(a)) as one, zipfile.ZipFile(io.BytesIO(b)) as other:
                first = {info.filename: info for info in one.infolist()}
                second = {info.filename: info for info in other.infolist()}
                for entry in sorted(first.keys() | second.keys()):
                    if entry not in first or entry not in second:
                        out.append(f"{name}!{entry}: in {'the first' if entry in first else 'the second'} build only")
                        continue
                    out += difference_findings(f"{name}!{entry}", one.read(entry), other.read(entry))[:1]
        except zipfile.BadZipFile as err:
            out.append(f"{name}: not read as a zip ({err})")
    return out


@contextlib.contextmanager
def file_bytes(path: pathlib.Path) -> Iterator[bytes | mmap.mmap]:
    """The bytes of a file, mapped and not held: the symbols of two builds are hundreds of megabytes."""
    with path.open("rb") as file:
        if not os.fstat(file.fileno()).st_size:
            yield b""  # which no map is made of
            return
        with mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as held:
            yield held


def file_difference_findings(name: str, a: pathlib.Path, b: pathlib.Path) -> list[str]:
    """`difference_findings` of the files `a` and `b`, which are `name` in their builds."""
    with file_bytes(a) as one, file_bytes(b) as other:
        return difference_findings(name, one, other)


def compare_builds(a: pathlib.Path, b: pathlib.Path) -> list[str]:
    """`--compare-builds A B`: what two builds' files hold apart, `difference_findings` of each file
    of both: two files, or each file under two directories by its path there, a file under one of
    them only being a finding too. Anything else is refused."""
    if a.is_file() and b.is_file():
        return file_difference_findings(a.name, a, b)
    if not (a.is_dir() and b.is_dir()):
        raise Refusal(f"{a} and {b} are not two files or two directories")
    files = [{path.relative_to(root).as_posix() for path in root.rglob("*") if path.is_file()} for root in (a, b)]
    out = []
    for rel in sorted(files[0] | files[1]):
        if rel not in files[0] or rel not in files[1]:
            out.append(f"{rel}: under {a if rel in files[0] else b} only")
            continue
        out += file_difference_findings(rel, a / rel, b / rel)
    return out


# The directory `--dll-repro` builds under, in the workspace's target directory.
DLL_REPRO_DIR = "pico-dll-repro"


def dll_repro_places(target_dir: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path]:
    """The two target directories of `--dll-repro`'s builds under `target_dir`: their paths differ in
    their spelling and in their length, so what follows the directory a build is made in differs
    between them. Each is given as cargo's own (`CARGO_TARGET_DIR`), as a package's build is moved."""
    root = target_dir / DLL_REPRO_DIR
    return root / "one", root / "another-place"


def dll_repro_selection(words: list[str]) -> tuple[list[str], list[str]]:
    """The profiles `--dll-repro` names, the words before its first option, and the widths its
    options name (`measure_selection`). A run that names no profile is refused."""
    names = list(itertools.takewhile(lambda word: not word.startswith("--"), words))
    if not names:
        raise Refusal("--dll-repro names at least one registered profile")
    return names, measure_selection(words[len(names):])


def dll_repro(profiles: list[str], arches: list[str]) -> int:
    """`--dll-repro`: each link `dll_check_commands` composes of each registered profile of
    `profiles` for each width of `arches`, built twice from nothing, each build in a target directory of
    its own (`dll_repro_places`) the packaging rule names by the one token, and the DLL, its import
    library and its symbols of the second build held to the first's byte for byte
    (`difference_findings`), on any host the target's standard library is installed on. One verdict line a link; 1 when any differ. The
    profile is resolved as `build` resolves it, and an environment that states a limit or a policy
    is refused as there."""
    stated = stated_in_environment(dict(os.environ))
    if stated:
        raise Refusal(f"the environment states {', '.join(stated)}; the package's build is its profile's "
                      "alone, so unset them")
    decl = wz_config.load_decl()
    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    failed = 0
    for arch in arches:
        target = ARCHES[arch][0]
        try:
            lib_crate = capi_library_build.library_crate(ROOT / "Cargo.toml", LIB_CRATE, target, LIBRARY)
        except capi_library_build.Refusal as err:
            raise Refusal(str(err)) from err
        target_root = pathlib.Path(lib_crate.metadata["target_directory"])
        places = []
        for root in dll_repro_places(target_root):
            metadata = {**lib_crate.metadata, "target_directory": str(root)}
            ship_config, ship_roots, _ = ship_rule(((LIB_CRATE, metadata),), target, root, (LIBRARY,))
            places.append((root, ship_config, stable_link(target_root, ship_roots, os.environ)))
        for name in profiles:
            plan = resolve_build(decl, "--profile", name)
            features = library_features(plan["features"], table)
            for at, (where, _) in enumerate(NOSTD_BUILDS):
                builds = []
                for root, ship_config, stable in places:
                    shutil.rmtree(root / DLL_CHECK_DIR, ignore_errors=True)
                    linked, _, _ = dll_check_link(plan, features, target, root, ship_config, stable, at, where)
                    builds.append((linked.dll, linked.implib, linked.pdb))
                found = [line for one, other in zip(*builds)
                         for line in file_difference_findings(one.name, one, other)]
                for finding in found:
                    print(f"  pico-dll-repro: {finding}", file=sys.stderr)
                failed += bool(found)
                say(f"pico-dll-repro: {name} {arch} {where}: two builds' DLL, import library and symbols are "
                    f"{'not ' if found else ''}the same bytes: {'FAIL' if found else 'OK'}")
    return 1 if failed else 0


def build(out: pathlib.Path, option: str, name: str, arch: str, form: str,
          with_features: tuple[str, ...] = (), naming: Naming = Naming(), *,
          licensing: Licensing, notes: pathlib.Path | None, layout: Layout | None,
          grants: Grants | None = None, rust_toolchain: str | None = None,
          logs: tuple[build_inputs.ReadLog, ...]) -> pathlib.Path:
    """The package of the build `option` and `name` give (`resolve_build`, with the features `--with` adds
    to a preset) for `arch` in `form`, named as `naming` says, under the licence `licensing` gives,
    with the usage and the release notes of the directory `notes` its maker gives, none where it is
    None, the packages `grants` cover under their agreements (`grant_contracts`), the one library's code
    laid out as `layout` says, written to `out`; its zip. `rust_toolchain` is the release the caller
    named, which the commands here are run by already (`main`), None for the pinned one. `logs` are
    what this process read for the package (`build_inputs.ReadLog`), which its input digest counts
    beside what its cargo commands read (`input_record`)."""
    if sys.platform != "win32":
        raise Refusal("the package is built on a Windows host: its DLL, import library and symbols are "
                      "the MSVC toolchain's")
    if arch not in ARCHES:
        raise Refusal(f"`{arch}` is not a width a package is made for ({', '.join(ARCHES)})")
    if form not in FORMS:
        raise Refusal(f"`{form}` is not a form a package is made in ({', '.join(FORMS)})")
    refused = layout_refusal(layout, form)
    if refused:
        raise Refusal(refused)
    target = ARCHES[arch][0]
    stated = stated_in_environment(dict(os.environ))
    if stated:
        raise Refusal(f"the environment states {', '.join(stated)}; the package's build is its profile's "
                      "alone, so unset them")
    decl = wz_config.load_decl()
    plan = resolve_build(decl, option, name, with_features)
    if plan["preset"] is not None and form not in RELEASE_FORMS:
        raise Refusal(f"{plan['preset']}'s preset is made in the package form "
                      f"({', '.join(RELEASE_FORMS)}), the one the performance matrix measures")
    features = library_features(plan["features"], wz_config.manifest_features(wz_config.MANIFESTS["pico"]))
    multi = THREAD_SWITCH in features
    header = package_header(decl, features, plan["env"], arch)
    plan = {**plan, "statement": width_statement(decl, plan, arch)}
    env = product_env({**os.environ, **plan["env"], **DEBUG_INFO_ENV, **toolset_env(vs_instances()),
                       **licensing_env(licensing)}, naming.product_version)

    # The workspace the library is built in: wz's own, or a pinning repository's, whose crate builds
    # the library over the ABI crate under the library's own name.
    # The crate is held as a pinning repository's is (`capi_library_build.library_crate`): its cdylib
    # is the library, it depends on the ABI crate of this checkout, the toolchain is wz's, and its lock
    # holds what a build can bring.
    workspace = naming.manifest.parent
    try:
        lib_crate = capi_library_build.library_crate(naming.manifest, naming.crate, target, naming.library,
                                                     rust_toolchain)
    except capi_library_build.Refusal as err:
        raise Refusal(str(err)) from err
    metadata = lib_crate.metadata
    found = [p for p in metadata["packages"] if p["name"] == CRATE]
    if len(found) != 1:
        raise Refusal(f"{CRATE} is {len(found)} package(s) of the build's graph, not one")
    dependency = lib_crate.key
    libraries = (naming.library,) if form == "single" else (naming.library, naming.ext_library)
    # The additional library is wz's crate, built in wz's own workspace whichever builds the core.
    # Its workspace's members are the core's own crates, which the notices leave out (`notice_rows`).
    own_workspace = workspace.resolve() == ROOT.resolve()
    ext_metadata = metadata if own_workspace else json.loads(run(
        build_normalization.metadata_command(ROOT / "Cargo.toml", target), CRATES))
    first_party = core_crates(ext_metadata, ROOT)
    ext = next((p for p in ext_metadata["packages"]
                if p["name"] == EXT_CRATE and p["id"] in ext_metadata["workspace_members"]), None)
    if form == "split" and ext is None:
        raise Refusal(f"{EXT_CRATE} is no package of wz's workspace, and the split form is built with it")
    # Every library of the form, by the crate that builds it, the metadata of its workspace and that
    # workspace's directory.
    built = [(naming.crate, metadata, workspace)] + ([(EXT_CRATE, ext_metadata, ROOT)] if form == "split" else [])
    # The package is the product of the crate that builds it: its version is the package's, and the
    # wz it is built over is stated beside it.
    try:
        builder = capi_library_build.member(metadata, naming.crate)
    except capi_library_build.Refusal as err:
        raise Refusal(str(err)) from err
    version = builder["version"]
    refused = product_version_refusal(naming, form, version)
    if refused:
        raise Refusal(refused)
    built_by = {"name": naming.crate, "manifest": building_manifest(naming.manifest)}
    revision = abi_revision(REVISION_RS.read_text(encoding="utf-8"))
    abi = checkout_abi_major()
    # The one library's DLL is named by the product version given, or by the ABI major; the split
    # form keeps its link's names.
    named = (naming.product_version or abi_named(abi)) if form == "single" else None
    made_from = tree_source()
    if layout is not None and layout.plan is not None:
        refused = plan_refusal(layout.plan, made_from.word(), build_digest(plan), naming.crate)
        if refused:
            raise Refusal(refused)
    commit = made_from.commit
    name = package_name(version, plan["word"], arch, commit, form, libraries[0])
    stage = out / name
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir(parents=True)
    symbols = out / SYMBOLS_DIR / f"{name}.symbols"
    if symbols.exists():
        shutil.rmtree(symbols)
    symbols.mkdir(parents=True)
    # Every crate of every library of the form is compiled with the packaging rule, and every file
    # the package carries is held to its check.
    ship_config, ship_roots, ship_check = ship_rule(
        tuple((crate_name, crate_metadata) for crate_name, crate_metadata, _ in built), target,
        pathlib.Path(metadata["target_directory"]) / NOSTD_DIR, libraries)

    # The texts of the source are the same for either width (a width is the compiler's, and the
    # config.h of the build's switches, rendered above for the width's platform, is written below).
    stage_source_texts(stage, naming, licensing, multi, plan["statement"], notes)
    (stage / "include" / "zenoh-pico" / "config.h").write_text(header, encoding="utf-8", newline="\n")
    for src in licensing.files:
        copy(src, stage / src.name)
    found = shipped_text_findings(stage, ship_check, naming)
    if found:
        raise Refusal("the headers and the configuration documents hold what a packaged file must not: "
                      + "; ".join(found))

    lib_args = library_args(features, dependency, plan["patches"])
    try:
        capi_library_build.graph_refusal(lib_crate, target, lib_args)
    except capi_library_build.Refusal as err:
        raise Refusal(str(err)) from err
    # The additional library's own list: the profile's features it declares, over none of its
    # defaults, so the two libraries are built from the one list of the profile.
    ext_list = ext_features(features, set(ext["features"]) - {"default"}) if ext is not None else []
    ext_args = ext_library_args(ext_list, plan["patches"])
    # The split form's core is the same crate built with another cfg, so it is built in a target
    # directory of its own and the one library's build is not overwritten by it; the additional
    # library shares it when both are built in one workspace, so the crates both link compile once.
    split_dir = pathlib.Path(metadata["target_directory"]) / SPLIT_DIR
    ext_dir = pathlib.Path(ext_metadata["target_directory"]) / SPLIT_DIR
    # The library is built with another profile over every crate it links (abort, fat LTO), so it
    # has a target directory of its own, and the workspace's own builds keep theirs.
    nostd_dir = pathlib.Path(metadata["target_directory"]) / NOSTD_DIR

    def packaged(linked: LinkedLibrary, library: str, where: str) -> None:
        """The library of the link `linked` into the package, and the sizes of the `release` build's
        DLL printed. A DLL of the package, the core or the additional library, that would not load
        without Visual Studio's C runtime is refused, and so is one whose export directory or
        import library names another file than the one it is packaged as, or, for the one library,
        whose version resource does (`resource_name_findings`: the split form's core keeps its
        link's name, which its resource does not state), and one that does not take part in Control
        Flow Guard as a DLL linked with `/guard:cf` does (`guard_findings`)."""
        copy_library(linked, library, where, stage, symbols, named)
        dll = linked.dll
        file = dll_file(library, named)
        findings = (library_findings(dll.read_bytes(), package_imports(libraries, library, named))
                    + guard_findings(dll.read_bytes()))
        if findings:
            raise Refusal(f"the {where} build's {file} " + "; ".join(findings))
        shipped = (stage / shipped_dll(where, library, named), stage / where / "lib" / f"{library}.lib")
        misnamed = library_name_findings(shipped[0].read_bytes(), shipped[1].read_bytes(), file)
        if named is not None:
            misnamed += resource_name_findings(shipped[0].read_bytes(), file)
        if misnamed:
            raise Refusal(f"the {where} build's {file}: " + "; ".join(misnamed))
        told = release_image_refusal(features, where, dll.read_bytes(), file)
        if told:
            raise Refusal(f"the {where} build's {file} tells how it is made: " + "; ".join(told))
        found = [finding for path in shipped for finding in shipped_names.path_findings(path, ship_check, stage)]
        found += shipped_names.symbol_findings(linked.pdb, ship_check)
        if found:
            raise Refusal(f"the {where} build's {library} holds what a packaged file must not: " + "; ".join(found))
        if where == "release":
            say(f"pico-package-size on Windows {arch}: {name}: {file} {size_line(dll.read_bytes())}")

    # Every library of the form links its own graph; the notices cover what any of them links, and
    # the path budget reads the crates of it whose build scripts drive CMake.
    graphs = [(naming.crate, lib_args, workspace)] + ([(EXT_CRATE, ext_args, ROOT)] if form == "split" else [])
    linked_ids: set[tuple[str, str]] = set()
    all_ids: set[tuple[str, str]] = set()
    for crate_name, args, directory in graphs:
        tree_args = ["cargo", "tree", "-p", crate_name, *args, "--target", target, "--prefix", "none",
                     "--format", "{p}"]
        linked_ids |= parse_tree(run(tree_args + ["-e", "normal,no-proc-macro"], directory, env))
        all_ids |= parse_tree(run(tree_args + ["-e", "normal"], directory, env))
    graph_metadata = merged_metadata(*(crate_metadata for _, crate_metadata, _ in built))
    # Held before any build starts: a target directory too deep fails in a CMake check minutes in,
    # with an error that names a log file and not the directory.
    budget = path_budget_refusal([nostd_dir] if form == "single" else [split_dir, ext_dir], target,
                                 [profile_dir(args) for _, args in NOSTD_BUILDS],
                                 cmake_builders(all_ids, graph_metadata))
    if budget:
        raise Refusal(budget)

    # Every library of the form is linked through the program that has its DLL and its symbols name
    # no directory of the build (`StableLink`), so two builds of the commit give the same bytes.
    stable = stable_link(pathlib.Path(metadata["target_directory"]), ship_roots, env)
    env = {**env, **stable.env()}
    # Every cargo command that builds what the package carries, kept with its report for the input digest.
    cargo_runs = [stable.built] if stable.built is not None else []

    def cargo(cmd: list[str], cwd: pathlib.Path, run_env: dict[str, str], root: str) -> str:
        report = run(cmd, cwd, run_env)
        cargo_runs.append(build_inputs.CargoRun(report, tuple(cmd), str(cwd), run_env, root))
        return report

    laid_said = {"by": "linker"}
    for where, profile_args in NOSTD_BUILDS:
        # The library's one build command (`capi_library_build.cargo_command`), by `cargo rustc` for
        # the link arguments of the DLL alone: the profile the build names, the configuration by its
        # path in this checkout, so a pinning repository's build reads it, and the packaging rule.
        profile = profile_args[profile_args.index("--profile") + 1] if "--profile" in profile_args else None
        configs: list[pathlib.Path | str] = [capi_library_build.NOSTD_CONFIG, ship_config, stable.config(target)]
        if form == "single":
            def single(extra: tuple[str, ...], configs=tuple(configs), profile=profile) -> str:
                return cargo(capi_library_build.cargo_command(
                    naming.manifest, naming.crate, target, list(configs), lib_args, profile=profile,
                    tool="rustc", target_dir=nostd_dir, message_format="json-render-diagnostics",
                    rustc_args=tuple(LINK_ARGS) + extra), workspace, env, metadata["workspace_root"])
            # Linked once as cargo names it, its map written, and again under the name it is
            # packaged as (`named_link`), its code laid out by the names of that map.
            scratch = nostd_dir / "named-link" / where
            first, place = linked_with(
                lambda directory, single=single: single(
                    capi_library_build.first_link_args(directory / FIRST_LINK_MAP)),
                (FIRST_LINK_MAP,), lambda report: dll_key(report, naming.library), scratch / "first",
                lambda report: cargo_link_sources(report, naming.library))
            laid_out, laid_said = ordered_link(target, layout, place / FIRST_LINK_MAP, scratch)
            say(f"pico-package on Windows {arch}: {name}: {layout_line(laid_said)}")
            linked = named_link(first, single, naming.library, naming.library, named, scratch, laid_out)
            packaged(linked, naming.library, where)
            continue
        configs.append(APART_CONFIG)
        # The split form's core keeps its link's name (`dll_file`), which its crate's target is.
        report = cargo(capi_library_build.cargo_command(
            naming.manifest, naming.crate, target, configs, lib_args, profile=profile, tool="rustc",
            target_dir=split_dir, message_format="json-render-diagnostics", rustc_args=tuple(LINK_ARGS)),
            workspace, env, metadata["workspace_root"])
        packaged(reported_link(report, naming.library, f"{where} build"), naming.library, where)
        # The additional library's imports name the core's DLL themselves (`raw-dylib`), by the name
        # its build is given (`CORE_NAME_ENV`), so its link needs no import library of the core. It
        # takes the core's flags, so the crates both link are compiled once.
        ext_env = {**{key: value for key, value in env.items() if key not in plan["env"]},
                   **plan["ext_env"], CORE_NAME_ENV: naming.library}

        def ext_link(extra: tuple[str, ...], configs=tuple(configs), profile=profile, ext_env=ext_env) -> str:
            return cargo(capi_library_build.cargo_command(
                ROOT / "Cargo.toml", EXT_CRATE, target, list(configs), ext_args, profile=profile,
                tool="rustc", target_dir=ext_dir, message_format="json-render-diagnostics",
                rustc_args=tuple(LINK_ARGS) + extra), CRATES, ext_env, ext_metadata["workspace_root"])
        # Linked as cargo names it, and again under the name the package gives it when that is another.
        report = ext_link(())
        linked = (reported_link(report, EXT_LIBRARY, f"{where} build") if naming.ext_library == EXT_LIBRARY
                  else named_link(report, ext_link, EXT_LIBRARY, naming.ext_library, None,
                                  ext_dir / "named-link" / where))
        packaged(linked, naming.ext_library, where)

    (stage / STATEMENT).write_text(render_json(plan["statement"]), encoding="utf-8", newline="\n")

    # A path package is named by its path in the tree it is part of: this checkout, or the pinning
    # repository's workspace when that lies outside it (`source_of`).
    notice_roots = (ROOT,) if workspace.is_relative_to(ROOT) else (ROOT, workspace)
    linked, problems = notice_rows(linked_ids, graph_metadata, notice_roots, first_party)
    compile_time, more = notice_rows(all_ids - linked_ids, graph_metadata, notice_roots, first_party)
    problems += more
    covered: dict[tuple[str, str], str] = {}
    if grants is not None:
        covered, more = grant_contracts([(row["name"], row["version"]) for row in linked + compile_time],
                                        grants.grants)
        problems += more
        linked, compile_time = granted(linked, covered), granted(compile_time, covered)
    if problems:
        raise Refusal("the notices cannot be made: " + "; ".join(problems))
    copy_texts(stage, linked + compile_time)
    rustc = run(["rustc", "-vV"], CRATES)
    release = next((line for line in rustc.splitlines() if line.startswith("release:")), "release: unknown")
    rust = rust_notice(stage, "rustc " + release.split(":", 1)[1].strip())
    pico = pico_notice(stage)
    (stage / "THIRD-PARTY-NOTICES.md").write_text(
        render_notices(plan["said"], target, linked, compile_time, rust, pico, licensing, libraries,
                       # The additional library's graph is named by the library, as the package
                       # names it, not by the core's crate that builds it.
                       tuple(naming.ext_library if crate_name == EXT_CRATE else crate_name
                             for crate_name, _, _ in graphs), named, naming.ext_header),
        encoding="utf-8", newline="\n")

    toolchain = toolchain_record(rust["release"], rust_toolchain, capi_library_build.pinned_channel(
        capi_library_build.TOOLCHAIN_FILE.read_text(encoding="utf-8")))

    # Asked again: a build that changed a tracked file is not one of the commit.
    tree_clean = tree_source().clean
    facts = {"name": name, "version": version, "commit": commit, "tree_clean": tree_clean,
             "toolchain": toolchain, "target": target, "profile": plan["profile"], "preset": plan["preset"],
             "features": features,
             "statement": plan["statement"], "form": form, "libraries": libraries, "abi_major": abi,
             "abi_revision": revision,
             **({"product_version": naming.product_version.text} if naming.product_version else {})}
    if notes is not None:
        (stage / RELEASE_NOTES_FILE).write_text(release_notes(release_notes_template(multi, licensing, notes), facts),
                                                encoding="utf-8", newline="\n")

    # What the package's build read, by the build's own records, and the digest of it, which the
    # package is keyed by; the record is kept beside the package, as its symbols are.
    roots = input_roots(tuple((crate_name, crate_metadata) for crate_name, crate_metadata, _ in built), (out,))
    packager = build_inputs.Reads()
    for log in logs:
        packager.merge(log.reads(roots))
    inputs = input_record(cargo_runs, roots, packager, env, input_tools(target, c_compiler_identity(
        *host_toolchain(), cl_banner(vs_root(), ARCHES[arch_of_target(target)][1]))))
    (out / INPUTS_DIR).mkdir(exist_ok=True)
    (out / INPUTS_DIR / f"{name}{INPUTS_SUFFIX}").write_text(render_json(inputs), encoding="utf-8", newline="\n")
    if layout is not None and layout.plan is not None:
        copy(layout.path, out / INPUTS_DIR / f"{name}{PLAN_SUFFIX}")

    manifest = {
        "format": FORMAT,
        "format_version": FORMAT_VERSION,
        "name": name,
        "version": version,
        # The version the DLL is named and versioned by, stated only when the package's maker gives
        # it, so a manifest that states none names the DLL by the ABI major (`manifest_named`).
        **({"product_version": naming.product_version.text} if naming.product_version else {}),
        "crate": built_by,
        "core": {"abi_revision": revision, "abi_major": abi, "commit": commit},
        "profile": plan["profile"],
        # The file of a profile kept outside this tree, by its name and the digest of its bytes, stated
        # only for one: a registered profile's content is the commit's.
        **({"profile_file": plan["profile_file"]} if plan["profile_file"] is not None else {}),
        "preset": plan["preset"],
        "target": target,
        "form": form,
        "stdlib": STDLIBS[0],
        "libraries": list(libraries),
        "headers": {"ext": naming.ext_header},
        # The licence the package carries, as its maker gave it.
        "licence": {"files": list(licensing.names), "notice_name": licensing.notice_name,
                    "spdx_id": licensing.spdx_id, "copyright": licensing.copyright},
        # The grants it was made with, stated only when there are any, so the manifest of every
        # other package is as it was: the file's hash, its grants and the packages they cover.
        **({"license_grants": {
            "sha256": grants.sha256,
            "grants": [{"crate": g.crate, "versions": g.versions, "contract": g.contract} for g in grants.grants],
            "covered": [{"name": n, "version": v, "contract": c} for (n, v), c in sorted(covered.items())],
        }} if grants is not None else {}),
        "built_from": {"commit": commit, "tree_clean": tree_clean},
        # What a verdict on the package is keyed by: the digest of what its build read
        # (`build_inputs`), which a commit that changes nothing the build reads leaves as it was.
        "input_digest": inputs["digest"],
        # What laid the DLL's code out (`ordered_link`); the split form's two keep the linker's order.
        "layout": laid_said,
        "toolchain": toolchain,
        "statement_digest": plan["statement"]["digest"],
        "features": features,
        # The features added to a preset (`--with`), stated only when there are any, so the manifest of
        # every other build is as it was.
        **({"with": plan["with"]} if plan["with"] else {}),
        "files": file_rows(stage),
    }
    (stage / MANIFEST).write_text(render_json(manifest), encoding="utf-8", newline="\n")
    # The name every reader derives from the manifest is the one the package was made under.
    found = name_findings(manifest, stage.name, f"{name}.zip")
    if found:
        raise Refusal("the package is not named as its manifest makes it: " + "; ".join(found))
    # A package carries no name of the core in any file, its name and its libraries' bytes included.
    found = package_core_name_findings(stage, manifest)
    if found:
        raise Refusal("the package holds a name of the core: " + "; ".join(found))

    epoch = int(os.environ.get("SOURCE_DATE_EPOCH") or made_from.date)
    archive = out / f"{name}.zip"
    write_zip(stage, archive, epoch)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    (out / f"{name}.zip.sha256").write_text(f"{digest}  {archive.name}\n", encoding="ascii", newline="\n")
    print(f"pico-package: {archive.name} sha256 {digest}, {len(manifest['files'])} files, "
          f"input digest {inputs['digest']}")

    kept = {"format": SYMBOLS_FORMAT, "format_version": SYMBOLS_FORMAT_VERSION, "package": name,
            "built_from": {"commit": commit, "tree_clean": tree_clean}, "files": file_rows(symbols)}
    (symbols / MANIFEST).write_text(render_json(kept), encoding="utf-8", newline="\n")
    kept_archive = out / SYMBOLS_DIR / f"{name}.symbols.zip"
    write_zip(symbols, kept_archive, epoch)
    kept_digest = hashlib.sha256(kept_archive.read_bytes()).hexdigest()
    (out / SYMBOLS_DIR / f"{kept_archive.name}.sha256").write_text(f"{kept_digest}  {kept_archive.name}\n",
                                                                   encoding="ascii", newline="\n")
    print(f"pico-package: {kept_archive.name} sha256 {kept_digest}, kept apart from the package")
    return archive


def measure(arch: str) -> list[tuple[str, dict[str, int]]]:
    """Build the size gate's client for `arch` (`SIZE_CASES`) and print each DLL's sizes; the
    sizes, by case."""
    if sys.platform != "win32":
        raise Refusal("the client is measured on a Windows host: its DLL is the MSVC toolchain's")
    stated = stated_in_environment(dict(os.environ))
    if stated:
        raise Refusal(f"the environment states {', '.join(stated)}; the size gate's cases are built with "
                      "the build's defaults, so unset them")
    target = ARCHES[arch][0]
    rows: list[tuple[str, dict[str, int]]] = []
    for case, features, cargo_profile in SIZE_CASES:
        report = run(["cargo", "rustc", "-p", LIB_CRATE, "--lib", "--target", target,
                      *library_args(features.split(",")), *cargo_profile,
                      "--message-format=json-render-diagnostics"], CRATES)
        dll = pick(artifact_files(report, LIBRARY), ".dll")
        if dll is None:
            raise Refusal(f"cargo reported no single DLL of {LIBRARY} for {case}")
        image = dll.read_bytes()
        rows.append((case, pe_sizes(image)))
        say(f"pico-size on Windows {arch}: {case} ({features}): {size_line(image)}")
    return rows


# ---------------------------------------------------------------------------
# The size ceiling of the all-doors DLL (any host with git; the reference is built on Windows)
# ---------------------------------------------------------------------------


def derivation_drift(commit: str, root: pathlib.Path = ROOT, env: Mapping[str, str] | None = None) -> list[str]:
    """The inputs of the reference's derivation (`DERIVATION_INPUTS`) that differ between `commit`,
    the package's, and this tree as it is; a submodule is read at the commit it is checked out at,
    since what a build leaves in its tree is no change of its pin. A commit git does not know is
    refused, and where there is no git, every one but the tree's own (`source_at`)."""
    if not commit:
        raise Refusal("the package's manifest names no commit it was built from")
    if not holds_git(root):
        source_at(commit, root, env)
        return []
    known = subprocess.run(git_command("cat-file", "-e", f"{commit}^{{commit}}"), capture_output=True)
    if known.returncode != 0:
        raise Refusal(f"this repository does not have the package's commit {commit[:12]}; fetch it first")
    drift = []
    for path in DERIVATION_INPUTS:
        same = subprocess.run(git_command("diff", "--quiet", "--ignore-submodules=dirty", commit, "--",
                                          path), capture_output=True)
        if same.returncode != 0:
            drift.append(path)
    return drift


def read_package(package: pathlib.Path) -> tuple[dict, dict, bytes]:
    """The manifest of a package zip, the build statement it carries (`package_statement`) and the
    bytes of its all-doors DLL, the package held to its manifest first."""
    with tempfile.TemporaryDirectory() as scratch:
        top = extract_zip(package, pathlib.Path(scratch))
        findings = package_findings(top)
        if findings:
            raise Refusal(f"{package.name} does not match its manifest: {'; '.join(findings)}")
        manifest = json.loads((top / MANIFEST).read_text(encoding="utf-8"))
        statement = package_statement(top, manifest)
        library = manifest_libraries(manifest)[0]
        shipped = shipped_dll("release", library, manifest_named(manifest))
        dll = top / shipped
        if not dll.is_file():
            raise Refusal(f"{package.name} carries no {shipped}")
        return manifest, statement, dll.read_bytes()


def package_facts(manifest: dict, statement: dict) -> dict:
    """`size_facts` of a package of the manifest `manifest` and the build statement `statement`
    (`read_package`), derived in this tree, which must not differ from the package's commit in any
    input of the derivation."""
    commit = (manifest.get("built_from") or {}).get("commit", "")
    drift = derivation_drift(commit)
    if drift:
        raise Refusal(f"the package was built from {commit[:12]}, and this tree differs from it in "
                      f"{', '.join(drift)}, from which the reference is derived: use a checkout of that "
                      f"commit")
    return size_facts(manifest, statement, wz_config.manifest_features(wz_config.MANIFESTS["pico"]),
                      wz_config.load_decl())


def size_plan(package: pathlib.Path) -> dict:
    """The plan of a reading of the reference for the package zip `package` (`--size-plan`)."""
    manifest, statement, _ = read_package(package)
    facts = package_facts(manifest, statement)
    return package_plan(package, manifest, facts,
                        pico_pin(manifest["built_from"]["commit"]))


def package_plan(package: pathlib.Path, manifest: dict, facts: dict, reference_pin: str) -> dict:
    """The plan `size_plan` writes for the package zip `package` of the manifest `manifest`,
    `facts` what this tree derives for it and `reference_pin` the zenoh-pico commit its commit
    pins. The two are given because deriving them reads this repository at the package's commit,
    which a package laid out by the selftest is not built from."""
    return {"schema": SIZE_PLAN_SCHEMA, **facts,
            "package": {"name": manifest.get("name"), "zip": package.name,
                        "sha256": hashlib.sha256(package.read_bytes()).hexdigest(),
                        "commit": manifest["built_from"]["commit"], "target": manifest.get("target")},
            "reference_pin": reference_pin}


def read_reading(reading_dir: pathlib.Path) -> tuple[dict, dict]:
    """The plan and the reading a run of scripts/host-bench/windows/size_ceiling.ps1 left in
    `reading_dir`, each of its schema, the reading stating its toolchain, date and CMake cache, and
    its reference linked by the linker the package DLL is linked with (`READING_LINKER`)."""
    plan = json.loads((reading_dir / SIZE_PLAN).read_text(encoding="utf-8"))
    reading = json.loads((reading_dir / SIZE_READING).read_text(encoding="utf-8"))
    if plan.get("schema") != SIZE_PLAN_SCHEMA:
        raise Refusal(f"{reading_dir.name}/{SIZE_PLAN} is not a plan of schema {SIZE_PLAN_SCHEMA}")
    if reading.get("schema") != SIZE_READING_SCHEMA:
        raise Refusal(f"{reading_dir.name}/{SIZE_READING} is not a reading of schema {SIZE_READING_SCHEMA}")
    toolchain, date, cache = reading.get("toolchain"), reading.get("date"), reading.get("reference_cache")
    if not (isinstance(toolchain, str) and toolchain and isinstance(date, str) and date
            and isinstance(cache, dict)):
        raise Refusal(f"{reading_dir.name}/{SIZE_READING} states no toolchain, date or CMake cache")
    linker = reading.get("linker")
    if not (isinstance(linker, str) and linker.startswith(READING_LINKER)):
        raise Refusal(f"{reading_dir.name}/{SIZE_READING} states its reference linked by {linker!r}, not by "
                      f"the Rust toolchain's lld-link the package DLL is linked with: give size_ceiling.ps1 "
                      f"that linker as -Linker")
    off_pin = reading_pin_findings(toolchain)
    if off_pin:
        raise Refusal(f"{reading_dir.name}/{SIZE_READING} is a reading off the lane's pin, which no row is "
                      f"compared with: {'; '.join(off_pin)}. Build on the pin, or move the pin "
                      f"(CMAKE_VERSION) and read the rows again in that change")
    return plan, reading


def package_compiler(package: pathlib.Path, manifest: dict) -> str:
    """The version line of the cl the package zip `package` of the manifest `manifest` was built with, as
    the record of its build states it (`CL_TOOL` of the record `INPUTS_DIR` beside the zip holds). The
    record is held to the digest the manifest names, so it is this package's; one that is not there, or
    that states no compiler, is refused, since a side whose compiler is not known is compared with none."""
    path = package.parent / INPUTS_DIR / f"{manifest.get('name')}{INPUTS_SUFFIX}"
    if not path.is_file():
        raise Refusal(f"{package.name} has no record of its build beside it ({INPUTS_DIR}/{path.name}), which "
                      f"states the compiler of its C: judge the package in the directory its build left it in")
    held = json.loads(path.read_text(encoding="utf-8"))
    try:
        digest = build_inputs.digest_of(held)
    except (KeyError, TypeError):
        digest = None
    if digest is None or digest != manifest.get("input_digest"):
        raise Refusal(f"{INPUTS_DIR}/{path.name} is not the record of {package.name}: its manifest names "
                      f"{manifest.get('input_digest')}, and the record reads {digest}")
    banner = held["tools"].get(CL_TOOL)
    if not isinstance(banner, str) or not READING_MSVC_RE.match(banner):
        raise Refusal(f"{INPUTS_DIR}/{path.name} states no version of the cl that compiled its C ({banner!r}): "
                      f"build the package again")
    return banner


def one_compiler(wz: str, toolchain: str) -> None:
    """Refuse a comparison of two libraries of different compilers: `wz` is the version line of the cl
    that compiled wz's C, `toolchain` the reading's, whose first part is the reference's
    (docs/upstream-parity.md D9 rule 1)."""
    pico = toolchain.split(";")[0].strip()
    if wz != pico:
        raise Refusal(f"the two sides were built by two compilers, wz's library by {wz!r} and zenoh-pico by "
                      f"{pico!r}: the ratio of their texts is no comparison of the libraries. Build both in one run")


# The licence a recorded commit's package is made with, which its size does not read: the core's own, as
# the package action gives it.
RECORDED_LICENCE = ("--license-file", "LICENSE", "--license-file", "LICENSE-COMMERCIAL.md", "--notice-name",
                    "watching-zenoh", "--spdx-id",
                    "LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial",
                    "--copyright", "Copyright (c) 2026 newmassrael")


def recorded_wanted(points: Mapping[str, dict], rows: dict) -> dict[tuple[str, str | None], list[str]]:
    """The commits to build with this run's compiler to grade `points` (case -> reading) by `rows`
    (`pico_host_ceiling.commit_to_build`), each with the profile of the package its cases are read
    from, None for the libraries `--size-features` builds, and those cases."""
    wanted: dict[tuple[str, str | None], list[str]] = {}
    for case, point in points.items():
        commit = ceiling.commit_to_build(case, rows.get(case), point)
        if commit is not None:
            profile = None if case in FEATURE_CASES else \
                RELEASE_PROFILES[0 if case.startswith(CEILING_STEMS[True] + "-") else 1]
            wanted.setdefault((commit, profile), []).append(case)
    return wanted


def recorded_readings(points: Mapping[str, dict], compiler: str, where: str, read: Callable[..., dict[str, dict]],
                      clock: Callable[[], float]) -> dict[str, dict]:
    """The reading of each case of `points` that is graded beside its recorded commit
    (`recorded_wanted`), given by `read` of the commit, its package's profile and the cases, and
    timed on `clock`. A commit that could not be read is said, and its cases have no reading, which
    their grade is a finding of."""
    out: dict[str, dict] = {}
    for (commit, profile), cases in recorded_wanted(points, ceiling.ceiling_rows(ceiling.load_ceiling())).items():
        say(f"{where}: {len(cases)} rows have no reading by {compiler}: they are read beside commit "
            f"{commit[:12]}, which they measure, built by it")
        began = clock()
        try:
            got = read(commit, profile, cases)
        except (Refusal, OSError, subprocess.CalledProcessError) as err:
            say(f"{where}: commit {commit[:12]} was not read: {err}")
            got = {}
        out.update({case: {**point, ceiling.COMMIT: commit, ceiling.WZ_COMPILER: compiler}
                    for case, point in got.items() if case in cases})
        say(f"{where}: commit {commit[:12]} gave {len(got)} of {len(cases)} readings in "
            f"{clock() - began:.0f} s")
    return out


#: Short, since the deepest file a build writes lies about 200 characters below it (`path_budget_refusal`).
COMMIT_TREE_PREFIX = "z"


class CommitTree:
    """A checkout of an earlier commit outside this one (`commit_tree`), with a target directory of its
    own: its root `tree`, a directory `base` for what is made of it, and the commands run in it."""

    def __init__(self, commit: str, base: pathlib.Path) -> None:
        self.commit, self.base, self.tree = commit, base, base / "w"
        # What the commit's lane prints for its own job is not this job's summary,
        # nor is it asked of the repository a hook runs in.
        self.env = {name: value for name, value in os.environ.items()
                    if name != "GITHUB_STEP_SUMMARY" and not name.startswith("GIT_")}
        self.env["CARGO_TARGET_DIR"] = str(base / "t")
        # An earlier commit may look for the Kconfig interpreter where its own provisioner put it, in a
        # checkout this one is not, so it is given the one of this run.
        kconfig = wz_config.kconfiglib_module()
        if kconfig is not None:
            self.env["PYTHONPATH"] = str(pathlib.Path(kconfig.__file__).parent)

    def step(self, words: list[str], cwd: pathlib.Path | None = None) -> None:
        trace(words)
        done = subprocess.run(words, cwd=cwd or self.tree, env=self.env)
        if done.returncode != 0:
            raise Refusal(f"`{' '.join(words[:4])}` at commit {self.commit[:12]} ended {done.returncode}")

    def asked(self, command: str, out: str, *rest: str, whole: bool = True) -> dict:
        """What the commit's own size lane answers `command` of `pico_windows_recorded.py`: the file
        `out` it wrote, refused where it ended on a finding and its answer must be `whole`."""
        path = self.base / out
        words = [sys.executable, str(ROOT / "scripts" / "lib" / "pico_windows_recorded.py"), command, str(self.tree),
                 str(path), *rest]
        trace(words)
        done = subprocess.run(words, cwd=self.tree, env=self.env)
        if not path.is_file() or (whole and done.returncode != 0):
            raise Refusal(f"its own size lane ended {done.returncode} at {command}")
        return json.loads(path.read_text(encoding="utf-8"))

    def submodules(self) -> None:
        """Check out what its builds read beside its own files. An absolute `-C` after this
        repository's is the one git runs in."""
        self.step(git_command("-C", str(self.tree), "submodule", "update", "--init", "--recursive", "--depth", "1"))

    def reference(self, compiler: str, package: str, arch: str) -> pathlib.Path:
        """The reading of its own zenoh-pico, built by `compiler` by its own `size_ceiling.ps1`: a
        commit whose build asks zenoh-pico for other switches is a same build of no other's."""
        self.asked("--plan", "plan.json", compiler, package, arch)
        return build_reference(self.tree, self.base, self.step, lambda cmd: run(cmd, self.tree, self.env))


def kconfig_pin(tree: pathlib.Path) -> str:
    """The version of the Kconfig interpreter the files of `tree` pin."""
    pinned = (tree / "scripts" / "requirements-kconfig.txt").read_text(encoding="utf-8")
    return re.search(r"^kconfiglib==(\S+)", pinned, re.MULTILINE).group(1)


@contextlib.contextmanager
def commit_tree(commit: str, root: pathlib.Path = ROOT) -> Iterator[CommitTree]:
    """The files of `commit` of the repository `root` checked out for as long as the block runs."""
    if not holds_git(root):
        raise Refusal("this tree has no git to check the commit out of")
    made = CommitTree(commit, pathlib.Path(tempfile.mkdtemp(prefix=COMMIT_TREE_PREFIX, dir=os.environ.get("RUNNER_TEMP"))))
    try:
        at = ("-C", str(root))
        if subprocess.run(git_command(*at, "cat-file", "-e", f"{commit}^{{commit}}"), env=made.env,
                          capture_output=True).returncode != 0:
            made.step(git_command(*at, "fetch", "--refmap=", "--no-tags", "--depth", "1", "origin", commit), root)
        made.step(git_command(*at, "worktree", "add", "--detach", str(made.tree), commit), root)
        if kconfig_pin(made.tree) != kconfig_pin(root):
            raise Refusal(f"commit {commit[:12]} pins another Kconfig interpreter than this tree, which would read "
                          f"its declaration")
        yield made
    finally:
        subprocess.run(git_command("-C", str(root), "worktree", "remove", "--force", "--force", str(made.tree)),
                       env=made.env, capture_output=True)
        shutil.rmtree(made.base, ignore_errors=True)


def build_reference(tree: pathlib.Path, base: pathlib.Path, step: Callable[[list[str]], None],
                    answer: Callable[[list[str]], str]) -> pathlib.Path:
    """Build zenoh-pico as the plan `base/plan.json` asks by `tree`'s own `size_ceiling.ps1`, from its
    pinned tree in an archive, which holds no untracked file, and linked by the toolchain's own
    linker: the directory of the reading. `step` runs a command and `answer` gives what one prints."""
    if not holds_git(tree / "vendor" / "zenoh-pico"):
        raise Refusal("this tree has no git to read zenoh-pico's pinned files from")
    source, reading = base / "zenoh-pico.zip", base / "reading"
    step(git_command("-C", str(tree / "vendor" / "zenoh-pico"), "archive", "--format=zip", "--prefix=zenoh-pico/",
                     "-o", str(source), "HEAD"))
    host = re.search(r"^host: (\S+)$", answer(["rustc", "-vV"]), re.MULTILINE).group(1)
    linker = pathlib.Path(answer(["rustc", "--print", "sysroot"]).strip()) / "lib" / "rustlib" / host / "bin" / \
        "gcc-ld" / "lld-link.exe"
    step(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
          str(tree / "scripts" / "host-bench" / "windows" / "size_ceiling.ps1"), "-Plan", str(base / "plan.json"),
          "-PicoSource", str(source), "-Linker", str(linker), "-Work", str(base / "build"), "-Out", str(reading)])
    return reading


def recorded_layout(packager: str) -> tuple[str, ...]:
    """What a recorded commit's own `--build`, whose text is `packager`, is told of the layout of the library whose
    size is read: no plan, where it takes the word, since a layout moves code and not how much of it there is; one
    from before the word orders its link by the list it carries."""
    return (FIRST_LINK_OPTION,) if f'"{FIRST_LINK_OPTION}"' in packager else ()


def read_recorded(commit: str, profile: str | None, cases: list[str], arch: str, compiler: str) -> dict[str, dict]:
    """What `cases` read at `commit`, its libraries and its reference built here by `compiler` and read
    by its own size lane: from its package of `profile` for a case of the all-doors DLL, and from the
    libraries `--size-features` builds for the others."""
    with commit_tree(commit) as at:
        at.submodules()
        if profile is None:
            pairs = at.asked("--cases", "cases.json", *cases)
            return library_points(read_libraries(at, compiler, arch, pairs, case_libraries(pairs)), lambda _: None)[0]
        packager = at.tree / "scripts" / "lib" / "pico_windows_package.py"
        at.step([sys.executable, str(packager), "--build", str(at.base / "p"), "--profile", profile, "--arch", arch,
                 "--form", "single", *recorded_layout(packager.read_text(encoding="utf-8")), *RECORDED_LICENCE])
        made = sorted((at.base / "p").glob("*.zip"))
        if len(made) != 1:
            raise Refusal(f"the commit's build left {len(made)} packages, not one")
        reading = at.reference(compiler, str(made[0]), arch)
        return at.asked("--release", "readings.json", compiler, str(made[0]), str(reading), *cases)


def read_libraries(at: CommitTree, compiler: str, arch: str, cases: dict[str, list[list[str]]],
                   names: list[str]) -> dict:
    """The texts (`texts_record`) of the libraries `names` of the commit `at`, built by `compiler` with
    its own reference, `cases` the ones they are read in."""
    said = at.asked("--libraries", "libraries.json", compiler, str(at.reference(compiler, "-", arch)), *names,
                    whole=False)
    return texts_record(arch, at.commit, compiler, said["toolchain"], said["date"], said["pin"], said["pico_text"],
                        names, said["texts"], cases)


# ---------------------------------------------------------------------------
# The texts of the libraries `--size-features` builds, and what is read from them
# ---------------------------------------------------------------------------
# One build of the like-for-like library and the features over it is about a hundred and twenty libraries,
# more than one hosted job holds, so jobs build them in parts and another grades them. What passes
# between them is a record of texts (`texts_record`), and one process that builds them all grades the
# same record, so a row is read by one body however its libraries were built.

TEXTS_SCHEMA = "wz-pico-size-texts/1"
WANTED_SCHEMA = "wz-pico-size-wanted/1"
#: The file a job of a part leaves its record in, named by nothing of the part: each lies in its artifact's
#: own directory, and `read_records` finds every one.
TEXTS_FILE = "texts.json"
#: The most libraries a part holds. A library took 65 s on x64 and 70 s on x86 built one at a time on a
#: hosted runner (Platform run 48194602401, 92 libraries in 99 min and 108 min), so this many end
#: within an hour, half of what the job is given.
PART_LIBRARIES = 50


def texts_record(arch: str, commit: str, compiler: str, toolchain: str, date: str, pin: str, pico_text: int,
                 libraries: list[str], texts: Mapping[str, int], cases: dict[str, list[list[str]]]) -> dict:
    """The texts of `libraries`, by their names (`kept_library_dir`), of the width `arch` at `commit`:
    those built whole in `texts`, zenoh-pico's own `pico_text` at `pin`, the compiler of each side,
    and `cases`, each case with the pairs (base, over) it is read over."""
    return {"schema": TEXTS_SCHEMA, "arch": arch, "commit": commit, "compiler": compiler, "toolchain": toolchain,
            "date": date, "pin": pin, "pico_text": pico_text, "libraries": list(libraries), "texts": dict(texts),
            "cases": cases}


def own_cases(arch: str, bases: dict[str, list[tuple[str, ...]]]) -> dict[str, list[list[str]]]:
    """Each case of `FEATURE_CASES` of the width `arch` with the pairs of library names it is read
    over: the twin over itself, a feature over each of its bases (`bases`, from `case_bases`)."""
    return {case: [[kept_library_dir(()), kept_library_dir(())]] if feature is None else
            [[kept_library_dir(base), kept_library_dir(with_feature(base, feature))] for base in bases[feature]]
            for case, (width, feature) in FEATURE_CASES.items() if width == arch}


def case_libraries(cases: Mapping[str, list[list[str]]]) -> list[str]:
    """The names of the libraries `cases` are read over, each once."""
    return sorted({name for pairs in cases.values() for pair in pairs for name in pair})


def part_of(items: list, at: int, of: int) -> list:
    """The part `at` (from 1) of `items` cut in `of` runs of their order, each item in one part: names
    that share what is compiled lie together, and so do the libraries of one commit. More parts than
    items are refused: a job with nothing to build would pass having judged nothing."""
    if not 1 <= at <= of:
        raise Refusal(f"part {at}/{of} is no part")
    if of > len(items):
        raise Refusal(f"{of} parts of {len(items)}: one of them holds none")
    return items[(at - 1) * len(items) // of:at * len(items) // of]


def part_selection(word: str) -> tuple[int, int]:
    """The part `I/N` names."""
    found = re.fullmatch(r"(\d{1,3})/(\d{1,3})", word)
    if found is None:
        raise Refusal(f"`{word}` names no part: give I/N")
    return int(found.group(1)), int(found.group(2))


def read_records(directory: pathlib.Path, arch: str) -> list[dict]:
    """The records of the width `arch` under `directory`, each of its schema."""
    out = []
    for path in sorted(directory.rglob(TEXTS_FILE)):
        record = json.loads(path.read_text(encoding="utf-8"))
        for one in record if isinstance(record, list) else [record]:
            if one.get("schema") != TEXTS_SCHEMA:
                raise Refusal(f"{path} is no record of schema {TEXTS_SCHEMA}")
            if one["arch"] == arch:
                out.append(one)
    return out


def joined_texts(records: list[dict], libraries: list[str]) -> dict:
    """The record the parts `records` make together, refused unless they are of one commit, one
    compiler and one zenoh-pico and hold `libraries` between them, each in one part."""
    if not records:
        raise Refusal("no part of the libraries was read")
    first = records[0]
    alike = ("arch", "commit", "compiler", "toolchain", "pin", "pico_text", "cases")
    differ = sorted({key for record in records for key in alike if record[key] != first[key]})
    if differ:
        raise Refusal(f"the parts differ in {', '.join(differ)}, so no row is read from them together")
    held = [name for record in records for name in record["libraries"]]
    twice = sorted({name for name in held if held.count(name) > 1})
    missing, strange = sorted(set(libraries) - set(held)), sorted(set(held) - set(libraries))
    if twice or missing or strange:
        raise Refusal("the parts are not the whole of the libraries: "
                      + "; ".join(f"{word} {', '.join(names)}" for word, names in
                                  (("no part holds", missing), ("two hold", twice), ("no case reads", strange)) if names))
    return {**first, "libraries": sorted(held), "date": min(record["date"] for record in records),
            "texts": {name: text for record in records for name, text in record["texts"].items()}}


def library_points(record: dict, tell: Callable[[str], None]) -> tuple[dict[str, dict], dict[str, list[str]], bool]:
    """What each case of `record` reads: the twin on its own text, a feature on the most it adds over
    any of its bases, the text of the library it adds that much in. The readings, the pair each was
    read over, and whether one could not be, for a library not built whole; `tell` is told each."""
    texts, points, pairs_read, whole = record["texts"], {}, {}, True
    for case, pairs in record["cases"].items():
        feature = FEATURE_CASES[case][1] if case in FEATURE_CASES else case.partition("-with-")[2] or None
        unread = sorted({name for pair in pairs for name in pair if name not in texts})
        if unread:
            tell(f"{case}: FAIL: it is read over {', '.join(unread)}, which this run did not build whole")
            whole = False
            continue
        read = [(texts[over] - texts[base], texts[over], base, over) for base, over in pairs]
        if feature is not None:
            for adds, _, base, _ in read:
                tell(f"{case}: {feature} adds {adds:+d} bytes of text to {base}, and nothing "
                     f"to zenoh-pico, which has no switch of it")
        adds, wz_text, base, over = max(read)
        if len(read) > 1:
            tell(f"{case}: {feature} adds at most {adds:+d} bytes of text, over {base}; its row is graded on it")
        # A door's budget is the bytes it adds over its base, built beside it; a behaviour's row is
        # a ratchet of its ratio alone, so its reading states none.
        points[case] = ceiling.ceiling_reading(wz_text, record["pico_text"], record["pin"], record["toolchain"],
                                               record["date"], adds if feature in RELEASE_DOORS else None,
                                               commit=record["commit"], wz_compiler=record["compiler"])
        pairs_read[case] = [base, over]
    return points, pairs_read, whole


def grade_libraries(record: dict, where: str, read: Callable[..., dict[str, dict]],
                    clock: Callable[[], float]) -> tuple[bool, set[str]]:
    """Grade each case of `record` by its row of the ceiling table, the commits rows of an earlier
    compiler measure given by `read`, each asked for once for all of them: whether every row holds,
    and the names of the libraries a failed one reads."""
    points, pairs, whole = library_points(record, lambda line: say(f"{where}: {line}"))
    recorded = recorded_readings(points, record["compiler"], where, read, clock)
    remeasure = f"`pico_windows_package.py --size-features` on a reading of {record['arch']}"
    red: set[str] = set()
    for case, point in points.items():
        graded, notes = ceiling_grade(case, point, f"{where}: {case}", remeasure, recorded)
        for note in notes:
            say(f"{where}: {case}: {note}")
        for finding in graded:
            say(f"{where}: {case}: FAIL: {finding}")
        if graded:
            red.update(pairs[case])
            for line in explain_lines(case, *pairs[case]):
                say(f"{where}: {case}: where its bytes are, read from the libraries this run kept: {line}")
            whole = False
    return whole, red


def library_places(decl: dict) -> dict[str, list[tuple[str, ...]]]:
    """The bases each feature held apart is read over, as this tree declares them (`case_bases`)."""
    return case_bases(decl["caps"], {feature: hosts for feature, hosts in riders(decl).items() if feature in HELD_APART})


def size_libraries(arch: str, part: str, out: pathlib.Path) -> int:
    """Build part `part` of the libraries of `--size-features` for the width `arch` in `out`, with the
    zenoh-pico of this tree beside them, and leave their texts in `out`/`TEXTS_FILE` for
    `--size-join` (`--size-libraries`): 1 when one was not built whole. It grades nothing."""
    # The plan reads this module as it does a commit's. By its name and not from `sys.modules`, through which any
    # name could be reached: every program that imports this one then reads all of it, and has no key.
    import pico_windows_package as lane  # noqa: PLC0415
    import pico_windows_recorded  # noqa: PLC0415

    names = part_of([kept_library_dir(library) for library in feature_builds(library_places(wz_config.load_decl()))],
                    *part_selection(part))
    out.mkdir(parents=True, exist_ok=True)
    (out / "plan.json").write_text(json.dumps(pico_windows_recorded.own_plan(lane, arch, None)), encoding="utf-8")

    def step(words: list[str]) -> None:
        trace(words)
        subprocess.run(words, cwd=ROOT, check=True)

    made = build_libraries(build_reference(ROOT, out, step, lambda cmd: run(cmd, ROOT)), names)
    if made is None:
        return 1
    record, red = made
    (out / TEXTS_FILE).write_text(json.dumps(record), encoding="utf-8")
    say(f"pico-size-ceiling on Windows {arch}: part {part}: {len(record['texts'])} of {len(names)} libraries read")
    return 1 if red or len(record["texts"]) != len(names) else 0


def own_record(directory: pathlib.Path, arch: str) -> dict:
    """The record the parts of this tree's libraries under `directory` make together."""
    bases = library_places(wz_config.load_decl())
    record = joined_texts(read_records(directory, arch), [kept_library_dir(library) for library in feature_builds(bases)])
    if record["cases"] != own_cases(arch, bases):
        raise Refusal("the parts were built for other cases than this tree declares")
    return record


def size_wanted(arch: str, texts: pathlib.Path, out: pathlib.Path) -> int:
    """Write to `out` the libraries of earlier commits the rows of the texts under `texts` are to be read
    beside (`--size-wanted`). Where the table has a reading by this run's compiler for every row that
    asks for one, there is none, which is said, and `out` is not written."""
    record = own_record(texts, arch)
    points, _, _ = library_points(record, lambda _: None)
    commits: dict[str, dict] = {}
    for (commit, _), cases in recorded_wanted(points, ceiling.ceiling_rows(ceiling.load_ceiling())).items():
        with commit_tree(commit) as at:
            commits[commit] = at.asked("--cases", "cases.json", *cases)
    say(f"pico-size-ceiling on Windows {arch}: {len(wanted_libraries(commits))} libraries of {len(commits)} earlier "
        f"commits are asked for beside this one's, all built by {record['compiler']}")
    if commits:
        out.write_text(json.dumps({"schema": WANTED_SCHEMA, "arch": arch, "compiler": record["compiler"],
                                   "commits": commits}), encoding="utf-8")
    return 0


def wanted_libraries(commits: Mapping[str, dict]) -> list[tuple[str, str]]:
    """The libraries `commits` (commit -> its cases) are read over, each with its commit."""
    return [(commit, name) for commit in sorted(commits) for name in case_libraries(commits[commit])]


def size_recorded(wanted: pathlib.Path, part: str, out: pathlib.Path) -> int:
    """Build part `part` of the libraries `wanted` lists (`--size-wanted`) by the compiler it names,
    and leave their texts in `out`/`TEXTS_FILE` for `--size-join` (`--size-recorded`). Of fewer
    libraries than parts, one each is given to the first of them and the others say so; the join
    holds the parts to the whole list."""
    said = json.loads(wanted.read_text(encoding="utf-8"))
    if said.get("schema") != WANTED_SCHEMA:
        raise Refusal(f"{wanted.name} is not of schema {WANTED_SCHEMA}")
    arch, compiler, commits = said["arch"], said["compiler"], said["commits"]
    where = f"pico-size-ceiling on Windows {arch}: earlier commits, part {part}"
    here = cl_banner(vs_root(), ARCHES[arch][1])
    if here != compiler:
        raise Refusal(f"this host compiles by {here}, and the libraries they are compared with by {compiler}")
    whole, (at, of) = wanted_libraries(commits), part_selection(part)
    mine = [] if at > len(whole) else part_of(whole, at, min(of, len(whole)))
    if not mine:
        say(f"{where}: {len(whole)} libraries are asked for, none of them of this part")
    records, failed = [], False
    for commit in sorted({commit for commit, _ in mine}):
        names, began = [name for of_commit, name in mine if of_commit == commit], time.monotonic()
        with commit_tree(commit) as tree:
            tree.submodules()
            records.append(read_libraries(tree, compiler, arch, commits[commit], names))
        read = len(records[-1]["texts"])
        failed = failed or read != len(names)
        say(f"{where}: commit {commit[:12]} gave {read} of {len(names)} libraries in {time.monotonic() - began:.0f} s")
    out.mkdir(parents=True, exist_ok=True)
    (out / TEXTS_FILE).write_text(json.dumps(records), encoding="utf-8")
    return 1 if failed else 0


def recorded_points(records: list[dict], commit: str, cases: list[str]) -> dict[str, dict]:
    """What `cases` read at `commit`, from the parts of its libraries among `records`."""
    of_commit = [record for record in records if record["commit"] == commit]
    if not of_commit:
        raise Refusal("no part of its libraries was read")
    points = library_points(joined_texts(of_commit, case_libraries(of_commit[0]["cases"])), lambda _: None)[0]
    return {case: point for case, point in points.items() if case in cases}


def size_join(arch: str, texts: pathlib.Path, recorded: pathlib.Path) -> int:
    """Grade the rows of the libraries the parts under `texts` read, beside the earlier commits' under
    `recorded` (`--size-join`): 0 when each holds, 1 on a finding."""
    where = f"pico-size-ceiling on Windows {arch}"
    record = own_record(texts, arch)
    earlier = read_records(recorded, arch) if recorded.is_dir() else []
    if any(one["compiler"] != record["compiler"] for one in earlier):
        raise Refusal("the earlier commits were built by another compiler than this tree's libraries")
    holds, _ = grade_libraries(record, where, lambda commit, _, cases: recorded_points(earlier, commit, cases),
                               time.monotonic)
    say(f"{where}: the like-for-like library and the features over it: {'PASS' if holds else 'FAIL'}")
    return 0 if holds else 1


def ceiling_grade(case: str, point: dict, where: str, remeasure: str,
                  recorded: Mapping[str, dict] | None = None) -> tuple[list[str], list[str]]:
    """The findings and the notes of the reading `point` of `case` against its row of the ceiling
    table, the row the reading sets printed first; a case with no row, or with a malformed one, is a
    finding. `remeasure` names the command that prints the row again, and `recorded` the readings of
    the recorded commits this run built (`recorded_readings`)."""
    table = ceiling.load_ceiling()
    row = ceiling.ceiling_rows(table).get(case)
    debt = row.get("debt") if isinstance(row, dict) else None
    budget = row.get("budget") if isinstance(row, dict) else None
    target = CASE_TARGETS[case]
    then = row.get("reading") if isinstance(row, dict) else None
    # A reading of the row's own build keeps the row's landing; one of another has it unnamed.
    landing = (row.get(ceiling.LANDING) if isinstance(then, dict) and
               then.get(ceiling.BUILD_DIGEST) == point.get(ceiling.BUILD_DIGEST) else None)
    owes = row.get(ceiling.OWES) if isinstance(row, dict) else None
    sets = ceiling.ceiling_row(point, debt if isinstance(debt, str) else None, target,
                               budget if type(budget) is int else None, landing, owes if isinstance(owes, list) else None)
    say(f"{where}: the row this reading sets: {ceiling.format_row(case, sets)}")
    if row is None:
        return [f"{case} has no row in {ceiling.HOST_CEILING.relative_to(ROOT).as_posix()}"], []
    shape = ceiling.row_findings(case, row, target)
    if shape:
        return shape, []
    return ceiling.grade_by_compiler(case, row, point, remeasure, owed=ceiling.table_owed(table),
                                     recorded=(recorded or {}).get(case))


def size_judge(package: pathlib.Path, reading_dir: pathlib.Path) -> int:
    """Grade the all-doors DLL of the package zip `package` against the reference a run of
    scripts/host-bench/windows/size_ceiling.ps1 left in `reading_dir` (`--size-judge`), by the
    case's row of the ceiling table: 0 when it holds, 1 on a finding."""
    plan, reading = read_reading(reading_dir)
    if hashlib.sha256(package.read_bytes()).hexdigest() != (plan.get("package") or {}).get("sha256"):
        raise Refusal(f"{package.name} is not the package the plan was made from")
    toolchain, date, cache = reading["toolchain"], reading["date"], reading["reference_cache"]
    manifest, statement, wz_image = read_package(package)
    facts = package_facts(manifest, statement)
    wz_compiler = package_compiler(package, manifest)
    one_compiler(wz_compiler, toolchain)
    differ = plan_mismatch(plan, facts)
    if differ:
        raise Refusal(f"the plan's {', '.join(differ)} differ from what this tree derives for the "
                      f"package: judge a reading in the tree its plan was made in")
    pico_image = (reading_dir / REFERENCE_DLL).read_bytes()
    header = (reading_dir / REFERENCE_HEADER).read_text(encoding="utf-8")
    case, arch = facts["case"], facts["arch"]
    pin = str(plan.get("reference_pin", ""))[:12]
    where = f"pico-size-ceiling on Windows {arch}: {case}"
    findings, notes = size_findings(facts, wz_image, pico_image, header, cache)
    wz_text, pico_text = pe_sizes(wz_image)["text"], pe_sizes(pico_image)["text"]
    say(f"{where}: the all-doors DLL {size_line(wz_image)}")
    say(f"{where}: zenoh-pico {pin} as the same build {size_line(pico_image)}")
    say(f"{where}: wz text {wz_text} against {pico_text}, {wz_text / pico_text:.4f} times it ({toolchain})")
    if not findings:
        point = ceiling.ceiling_reading(wz_text, pico_text, pin, toolchain, date,
                                        build_digest=wz_config.build_digest(statement),
                                        commit=manifest["built_from"]["commit"], wz_compiler=wz_compiler)
        graded, more = ceiling_grade(case, point, where,
                                     f"`pico_windows_package.py --size-judge` on a reading of {arch}",
                                     recorded_readings({case: point}, wz_compiler, where,
                                                       lambda commit, profile, cases:
                                                       read_recorded(commit, profile, cases, arch, wz_compiler),
                                                       time.monotonic))
        findings += graded
        notes += more
    for note in notes:
        say(f"{where}: {note}")
    for finding in findings:
        say(f"{where}: FAIL: {finding}")
    say(f"{where}: {'FAIL' if findings else 'PASS'}")
    return 1 if findings else 0


def size_features(reading_dir: pathlib.Path) -> int:
    """Build the like-for-like library and every library the doors and behaviours are read over
    (`build_libraries`), and grade each case against the reading's zenoh-pico by its row of the ceiling
    table (`--size-features`), each feature's bytes over each of its bases printed: 0 when every row
    holds, 1 on a finding."""
    made = build_libraries(reading_dir)
    if made is None:
        return 1
    record, red = made
    arch, compiler = record["arch"], record["compiler"]
    where = f"pico-size-ceiling on Windows {arch}"
    holds, read_red = grade_libraries(record, where, lambda commit, profile, cases:
                                      read_recorded(commit, profile, cases, arch, compiler), time.monotonic)
    # The libraries a failed row reads: their DLLs and PDBs stay kept, every other library's go.
    for name in set(record["libraries"]) - kept_after(red | read_red):
        shutil.rmtree(reading_dir / SIZE_LIBRARIES / name, ignore_errors=True)
    holds = holds and not red
    say(f"{where}: the like-for-like library and the features over it: {'PASS' if holds else 'FAIL'}")
    return 0 if holds else 1


def build_libraries(reading_dir: pathlib.Path, only: list[str] | None = None) -> tuple[dict, set[str]] | None:
    """Build the like-for-like library, each base a door or a behaviour is read over and each base
    with it (`feature_builds`, `case_bases`), or of them the ones `only` names, for the width of the
    reading `size_ceiling.ps1` left in `reading_dir`, each as the all-doors DLL is built: the record of
    their texts (`texts_record`) and the names of the ones found at fault, each library's DLL and PDB
    kept under `SIZE_LIBRARIES`, or None where the profiles do not hold what is read apart. The reading is the all-doors DLL's (`--size-plan` makes its plan from
    the package), so it is a same build of each library only while no feature held apart turns a
    switch of zenoh-pico's on, which is held here library by library."""
    if sys.platform != "win32":
        raise Refusal("the libraries are built on a Windows host: their DLLs are the MSVC toolchain's")
    stated = stated_in_environment(dict(os.environ))
    if stated:
        raise Refusal(f"the environment states {', '.join(stated)}; the libraries are built with their "
                      "profile's limits and policies alone, so unset them")
    plan, reading = read_reading(reading_dir)
    # The libraries built here carry C a build script compiles, which the reading's toolchain does not
    # state, so the host is held to the pin the reading's own build was held to.
    instances, cmake_said = host_toolchain()
    pinned = toolchain_findings(instances, cmake_said)
    if pinned:
        raise Refusal("; ".join(pinned))
    toolchain, date, reference_cache = reading["toolchain"], reading["date"], reading["reference_cache"]
    arch, release = plan.get("arch"), plan.get("features")
    if arch not in ARCHES:
        raise Refusal(f"{reading_dir.name}/{SIZE_PLAN} names no width a package is made for")
    if not isinstance(release, list) or not release or not all(isinstance(f, str) for f in release):
        raise Refusal(f"{reading_dir.name}/{SIZE_PLAN} lists no features of the all-doors DLL")
    unread = features_arm_refusal(plan)
    if unread:
        raise Refusal(f"{reading_dir.name}/{SIZE_PLAN}: {unread}")
    wz_compiler = cl_banner(vs_root(), ARCHES[arch][1])
    one_compiler(wz_compiler, toolchain)
    commit = tree_source().commit
    decl = wz_config.load_decl()
    table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
    like_plan = resolve_profile(decl, LIKE_PROFILE)
    like = library_features(like_plan["features"], table)
    where = f"pico-size-ceiling on Windows {arch}"
    rides = {feature: hosts for feature, hosts in riders(decl).items() if feature in HELD_APART}
    bases = case_bases(decl["caps"], rides)
    findings = door_findings(release, like, provided(decl)) + ride_findings(rides) + base_findings(bases)
    if findings:
        for finding in findings:
            say(f"{where}: FAIL: {finding}")
        say(f"{where}: the like-for-like library and the features over it: FAIL")
        return None
    pico_image = (reading_dir / REFERENCE_DLL).read_bytes()
    header = (reading_dir / REFERENCE_HEADER).read_text(encoding="utf-8")
    pin = str(plan.get("reference_pin", ""))[:12]
    pico_text = pe_sizes(pico_image)["text"]
    say(f"{where}: zenoh-pico {pin} as the all-doors DLL's same build {size_line(pico_image)}")
    # Built as the package DLL is, the first of them in its target directory, so what the
    # package's build compiled of the crates beneath is not compiled again there.
    target = ARCHES[arch][0]
    metadata = json.loads(run(build_normalization.metadata_command(ROOT / "Cargo.toml", target), CRATES))
    target_root = pathlib.Path(metadata["target_directory"])
    release_dirs = [profile_dir(dict(NOSTD_BUILDS)["release"])]
    env = {**os.environ, **like_plan["env"], **DEBUG_INFO_ENV, **toolset_env(instances)}
    libraries = [library for library in feature_builds(bases) if only is None or kept_library_dir(library) in only]
    unknown = sorted(set(only or ()) - {kept_library_dir(library) for library in libraries})
    if unknown:
        raise Refusal(f"no feature is read over {', '.join(unknown)}")
    # What this process holds is not counted against the builds, which are programs of their own.
    width, jobs = build_width(len(libraries), os.environ, wz_jobs.limits(room=lambda: None))
    places = Places(build_places(target_root / NOSTD_DIR, width))
    env["CARGO_BUILD_JOBS"] = str(jobs)
    print(f"{where}: {len(libraries)} libraries, {width} at a time, {jobs} cargo job(s) each", flush=True)
    sources = sources_digest(ROOT, target_root)
    built_by = run(["rustc", "-vV"], CRATES, env) + str(toolchain)
    cache = LibraryCache(library_cache_root(os.environ, pathlib.Path.home()), LIBRARY_CACHE_LIMIT)
    # The text of each library built whole over the like-for-like one: the twin's, each base a
    # feature is read over and each base with its feature.
    texts: dict[str, int] = {}
    kept = reading_dir / SIZE_LIBRARIES
    shutil.rmtree(kept, ignore_errors=True)
    red: set[str] = set()
    like_limits = statement_limits(width_statement(decl, like_plan, arch), f"{LIKE_PROFILE}'s build statement")
    facts = {library: reference_facts(arch, like + list(library), table, decl, like_limits)
             for library in libraries}
    differs = {library: reference_mismatch(plan, facts[library]) for library in libraries}

    # The most memory each build made here held, None where the system did not say.
    memory: dict[tuple[str, ...], int | None] = {}

    def took(library: tuple[str, ...], held_mb: int | None) -> None:
        memory[library] = held_mb
        if held_mb is not None:
            print(f"{where}: {library_name(library)}: its build held at most {held_mb} MB", flush=True)

    def made(library: tuple[str, ...], place: pathlib.Path) -> bool:
        """Put `library`'s DLL and PDB in its kept directory, built in the target directory `place`
        unless a run before this one kept them: whether one did."""
        features = library_args(like + list(library))
        directory = kept / kept_library_dir(library)
        command = ["cargo", "rustc", "-p", LIB_CRATE, "--lib", "--target", target, *features,
                   *dict(NOSTD_BUILDS)["release"], "--message-format=json-render-diagnostics"]
        key = library_key(sources, [*command, *LINK_ARGS], target_root, env, built_by)
        if cache.take(key, directory):
            return True
        ids = parse_tree(run(["cargo", "tree", "-p", LIB_CRATE, *features, "--target", target,
                              "-e", "normal", "--prefix", "none", "--format", "{p}"], CRATES, env, held=True))
        budget = path_budget_refusal([place], target, release_dirs, cmake_builders(ids, metadata))
        if budget:
            raise Refusal(budget)
        report = run([*command, "--target-dir", str(place), "--", *LINK_ARGS], CRATES, env, held=True,
                     took=lambda held_mb: took(library, held_mb))
        linked = reported_link(report, LIBRARY, library_name(library))
        for path, suffix in ((linked.dll, ".dll"), (linked.pdb, ".pdb")):
            copy(path, directory / f"{LIBRARY}{suffix}")
        cache.keep(key, directory)
        return False

    reused = 0
    with side_by_side([library for library in libraries if not differs[library]], places, made,
                      concurrent.futures.ThreadPoolExecutor(max_workers=width)) as builds:
        for library in libraries:
            said = f"{where}: {library_name(library)}"
            if differs[library]:
                say(f"{said}: FAIL: its zenoh-pico differs from the reading's in {', '.join(differs[library])}, "
                    f"so the reading is no same build of it")
                red.add(kept_library_dir(library))
                continue
            try:
                reused += builds[library].result()
            except Refusal as err:
                say(f"{said}: FAIL: {err}")
                red.add(kept_library_dir(library))
                continue
            image = (kept / kept_library_dir(library) / f"{LIBRARY}.dll").read_bytes()
            found, notes = size_findings(facts[library], image, pico_image, header, reference_cache)
            wz_text = pe_sizes(image)["text"]
            say(f"{said}: {size_line(image)}")
            say(f"{said}: wz text {wz_text} against {pico_text}, {wz_text / pico_text:.4f} times it ({toolchain})")
            for note in notes:
                say(f"{said}: {note}")
            for finding in found:
                say(f"{said}: FAIL: {finding}")
            if found:
                red.add(kept_library_dir(library))
                continue
            texts[kept_library_dir(library)] = wz_text
    print(f"{where}: {reused} of {len(libraries)} libraries are of an earlier run of the same sources", flush=True)
    for line in memory_lines(memory):
        print(f"{where}: {line}", flush=True)
    names = [kept_library_dir(library) for library in libraries]
    return texts_record(arch, commit, wz_compiler, toolchain, date, pin, pico_text, names, texts,
                        own_cases(arch, bases)), red


# ---------------------------------------------------------------------------
# The regression test (a Windows host with the MSVC toolchain)
# ---------------------------------------------------------------------------


def say(line: str) -> None:
    print(line, flush=True)
    summarize([line])


def summarize(lines: list[str]) -> None:
    """`lines` added to the job's summary, where a job has one (`GITHUB_STEP_SUMMARY`)."""
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary and lines:
        with open(summary, "a", encoding="utf-8") as f:
            f.write("".join(line + "\n" for line in lines))


def vs_instances() -> list[dict]:
    """Every Visual Studio installation vswhere names, of any product (Build Tools among them), each as
    its path, its version and the default MSVC toolset it states (`MSVC_DEFAULT_TOOLSET`; None where it
    states none); none where the host has no vswhere."""
    vswhere = pathlib.Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")) / \
        "Microsoft Visual Studio" / "Installer" / "vswhere.exe"
    if not vswhere.is_file():
        return []
    listed = json.loads(subprocess.run([str(vswhere), "-utf8", "-all", "-products", "*", "-format", "json"],
                                       check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout or "[]")
    found = []
    for one in listed:
        path = pathlib.Path(str(one.get("installationPath", "")))
        default = path.joinpath(*MSVC_DEFAULT_TOOLSET)
        found.append({"path": path, "version": str(one.get("installationVersion", "")),
                      "toolset": default.read_text(encoding="utf-8-sig").strip() if default.is_file() else None})
    return found


def version_key(version: str) -> tuple[int, ...]:
    """A dotted version as numbers, for ordering; a part that is not a number orders first."""
    return tuple(int(part) if part.isdigit() else 0 for part in version.split("."))


def pinned_instance(instances: list[dict]) -> dict | None:
    """The installation of `instances` (`vs_instances`) whose default MSVC toolset is the pin
    (`MSVC_TOOLSET`), the newest by version where more than one is; None where none is. A host keeps
    other installations for other work at their own defaults, so the one the pin names is chosen by its
    default and not as the newest."""
    held = [one for one in instances if one["toolset"] == MSVC_TOOLSET]
    return max(held, key=lambda one: version_key(one["version"]), default=None)


def vs_root() -> pathlib.Path:
    """The installation MSVC's compiler is set up from: the pinned one (`pinned_instance`), else the
    newest, whose `vcvarsall.bat` is asked for the pinned toolset all the same (`vcvars_line`)."""
    instances = vs_instances()
    if not instances:
        raise Refusal("vswhere names no Visual Studio installation: the MSVC toolchain is not installed")
    chosen = pinned_instance(instances) or max(instances, key=lambda one: version_key(one["version"]))
    return chosen["path"]


def toolset_env(instances: list[dict]) -> dict[str, str]:
    """The variable that holds the C a crate's build script compiles with cc to the pinned installation
    (`pinned_instance` of `instances`): cc passes over every installation that lacks the toolset
    `VCToolsVersion` names (find-msvc-tools `vs15plus_vc_read_version`), where it would otherwise take
    the first that has a compiler. Empty where no installation is pinned."""
    chosen = pinned_instance(instances)
    return {"VCToolsVersion": chosen["toolset"]} if chosen else {}


def toolchain_findings(instances: list[dict], cmake_said: str | None) -> list[str]:
    """What of a host's MSVC and CMake is not the pin (`MSVC_TOOLSET`, `CMAKE_VERSION`), given its
    Visual Studio installations (`vs_instances`) and what its cmake printed for `--version` (None where
    it has no cmake). The C a crate's build script compiles is held to the pinned installation by
    `toolset_env` where cc compiles it, and by the generator where the cmake crate does: that crate
    takes the Visual Studio generator of the newest major version installed (find-msvc-tools
    `find_vs_version`) and MSBuild its default toolset, so the pinned installation is of that version."""
    findings = []
    chosen = pinned_instance(instances)
    if chosen is None:
        stated = "; ".join(f"{one['path']} ({one['version']}): {one['toolset'] or 'none'}" for one in instances)
        findings.append(f"no Visual Studio installation states MSVC {MSVC_TOOLSET} (MSVC_TOOLSET) as its default "
                        f"toolset ({stated or 'no installation at all'}): install one whose default it is beside "
                        f"the others, or move the pin and read the ceiling rows again on the toolset it names")
    else:
        newest = max(instances, key=lambda one: version_key(one["version"]))
        if version_key(newest["version"])[:1] != version_key(chosen["version"])[:1]:
            findings.append(f"the newest Visual Studio installation, {newest['path']} ({newest['version']}), is of "
                            f"another major version than the pinned one, {chosen['path']} ({chosen['version']}): "
                            f"the cmake crate builds with the newest one's generator and its default toolset")
    lines = (cmake_said or "").strip().splitlines()
    said = lines[0].strip() if lines else ""
    if said != f"cmake version {CMAKE_VERSION}":
        found = "no cmake is found" if cmake_said is None else f"the cmake found says {said!r}"
        findings.append(f"{found}, not 'cmake version {CMAKE_VERSION}' (CMAKE_VERSION): put the pinned one "
                        f"first on PATH with python -m pip install --require-hashes -r {CMAKE_REQUIREMENTS}")
    return findings


def host_toolchain() -> tuple[list[dict], str | None]:
    """This host's Visual Studio installations (`vs_instances`) and what the cmake a crate's build script
    runs printed for `--version`: the one the `CMAKE` variable names, as the cmake crate reads it, else
    the one on PATH; None where there is none."""
    instances = vs_instances()
    cmake = os.environ.get("CMAKE") or shutil.which("cmake")
    if not cmake:
        return instances, None
    said = subprocess.run([cmake, "--version"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          encoding="utf-8", errors="replace").stdout
    return instances, said


def pinned_toolchain() -> int:
    """`--pinned-toolchain`: 0 when this Windows host builds with the pinned MSVC toolset and CMake
    (`toolchain_findings`), the installation it builds with named; 1 with each finding printed."""
    if sys.platform != "win32":
        raise Refusal("the toolchain is held on a Windows host: its compiler is MSVC's")
    instances, said = host_toolchain()
    findings = toolchain_findings(instances, said)
    for finding in findings:
        say(f"pico-package toolchain: {finding}")
    chosen = pinned_instance(instances)
    if chosen is not None:
        say(f"pico-package toolchain: MSVC {chosen['toolset']} of {chosen['path']} ({chosen['version']})")
    say(f"pico-package toolchain: MSVC {MSVC_TOOLSET} and CMake {CMAKE_VERSION}: {'FAIL' if findings else 'OK'}")
    return 1 if findings else 0


# A line a program's source states its run prints: ` * expect-line: <line>` in its comment, as
# `scripts/pico-c-program.sh` reads it (crates/wz-capi-pico/examples/c/example_common.h).
EXPECT_LINE_RE = re.compile(r"^[ \t]*\*[ \t]*expect-line: (.*\S)\s*$", re.M)
# A file a program's source states it reads, relative to the source's directory (`stated_files`).
PROGRAM_ARG_RE = re.compile(r"^[ \t]*\*[ \t]*program-arg: (.*\S)\s*$", re.M)


def expected_lines(source: str) -> list[str]:
    """The lines a program's source states its run prints, in the order it states them."""
    return EXPECT_LINE_RE.findall(source)


def stated_files(src: pathlib.Path) -> list[str]:
    """The files a program's source states it reads (` * program-arg: <path>`, each relative to the
    source's directory), as the absolute paths its run is handed, in the order stated: what
    `scripts/pico-c-program.sh` hands the same program, so it finds its data from any directory."""
    return [str((src.parent / arg).resolve()) for arg in PROGRAM_ARG_RE.findall(src.read_text(encoding="utf-8"))]


def missing_lines(expected: list[str], output: str) -> list[str]:
    """The lines of `expected` that are not a whole line of `output`, a CR before a line's end
    apart (a Windows program's text output)."""
    printed = {line.rstrip("\r") for line in output.split("\n")}
    return [line for line in expected if line not in printed]


def run_verdict(src: pathlib.Path, exe: pathlib.Path, args: list[str], env: dict[str, str]) -> str:
    """The verdict of one run of `exe`, the program of `src`: PASS when it exits 0 and prints every
    line its source states; its output is printed once the run ends."""
    try:
        proc = subprocess.run([str(exe), *args], env=env, timeout=600, stdout=subprocess.PIPE,
                              encoding="utf-8", errors="replace")
    except subprocess.TimeoutExpired:
        return "no answer within 600 s: FAIL"
    print(proc.stdout, end="", flush=True)
    if proc.returncode != 0:
        return f"exit {proc.returncode}: FAIL"
    missing = missing_lines(expected_lines(src.read_text(encoding="utf-8")), proc.stdout)
    if missing:
        return "printed no line " + ", ".join(f"`{line}`" for line in missing) + ": FAIL"
    return "PASS"


def run_pair_verdict(src: pathlib.Path, exe: pathlib.Path, roles: tuple[str, str], env: dict[str, str]) -> str:
    """The verdict of a program of one session per process (`run_pair`)."""
    return run_pair(src, exe, roles, env)[0]


def run_pair(src: pathlib.Path, exe: pathlib.Path, roles: tuple[str, str],
             env: dict[str, str]) -> tuple[str, str]:
    """The verdict of a program of one session per process (`PAIRED_EXAMPLES`) and what its two
    processes printed: `exe` run as two processes on one port drawn at random, the first role
    started before the second, PASS when both exit 0 and their output holds every line the source
    states; the output is printed once both end."""
    port = str(20000 + secrets.randbelow(20000))
    first = subprocess.Popen([str(exe), roles[0], port], env=env, stdout=subprocess.PIPE,
                             encoding="utf-8", errors="replace")
    try:
        second = subprocess.run([str(exe), roles[1], port], env=env, timeout=600, stdout=subprocess.PIPE,
                                encoding="utf-8", errors="replace")
        first_out, _ = first.communicate(timeout=600)
    except subprocess.TimeoutExpired:
        first.kill()
        first.communicate()
        return "no answer within 600 s: FAIL", ""
    output = first_out + second.stdout
    print(output, end="", flush=True)
    failed = [f"{role} exit {code}" for role, code in ((roles[0], first.returncode), (roles[1], second.returncode))
              if code != 0]
    if failed:
        return ", ".join(failed) + ": FAIL", output
    missing = missing_lines(expected_lines(src.read_text(encoding="utf-8")), output)
    if missing:
        return "printed no line " + ", ".join(f"`{line}`" for line in missing) + ": FAIL", output
    return "PASS", output


def run_cl(vs: pathlib.Path, vcvars: str, work: pathlib.Path, name: str, args: str, std: str = C_STD) -> bool:
    """Whether `cl` with `args` in the standard `std`, in the environment of `vcvars`, succeeded
    (`cl_script`)."""
    return subprocess.run(["cmd.exe", "/c", str(cl_bat(vs, vcvars, work, name, args, std))]).returncode == 0


def cl_bat(vs: pathlib.Path, vcvars: str, work: pathlib.Path, name: str, args: str, std: str) -> pathlib.Path:
    """The batch file of `cl_script`, written in `work` under `name`."""
    bat = work / f"cl-{name}.bat"
    bat.write_text(cl_script(vs, vcvars, work, args, std), encoding="ascii")
    return bat


def run_cl_said(vs: pathlib.Path, vcvars: str, work: pathlib.Path, name: str, args: str,
                std: str = C_STD) -> tuple[bool, str]:
    """`run_cl`, with what the batch printed (cmd's, vcvarsall's and cl's words, standard output and
    error as one stream) handed back rather than passed through: for a caller that puts a failure's
    own words under its verdict line."""
    done = subprocess.run(["cmd.exe", "/c", str(cl_bat(vs, vcvars, work, name, args, std))],
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")
    return done.returncode == 0, done.stdout


def cl_banner_script(vs: pathlib.Path, vcvars: str) -> str:
    """A batch file that runs `cl` alone, in the environment `vcvars_line` sets up, which prints its
    version line. `VSLANG` 1033 asks for it in English, which `READING_MSVC_RE` reads: Visual Studio
    prints it in the language of its installation otherwise."""
    return "@echo off\r\nset VSLANG=1033\r\n" + vcvars_line(vs, vcvars) + "cl\r\n"


def stated_banner(said: str) -> str | None:
    """The version line of cl in what a batch printed, or None where it holds none."""
    return next((line.strip() for line in said.splitlines() if READING_MSVC_RE.match(line.strip())), None)


def cl_banner(vs: pathlib.Path, vcvars: str) -> str:
    """The version line of the `cl` the environment `vcvars` sets up from `vs`, as
    `size_ceiling.ps1` states the reference's. cl ends non-zero with no input, so the line is the answer
    and not the status; a cl that states none is refused."""
    with tempfile.TemporaryDirectory() as tmp:
        bat = pathlib.Path(tmp) / "cl-banner.bat"
        bat.write_text(cl_banner_script(vs, vcvars), encoding="ascii")
        said = subprocess.run(["cmd.exe", "/c", str(bat)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              encoding="utf-8", errors="replace").stdout
    banner = stated_banner(said)
    if banner is None:
        raise Refusal(f"the cl vcvarsall.bat {vcvars} sets up from {vs} states no version: "
                      f"{' / '.join(line.strip() for line in said.splitlines() if line.strip())!r}")
    return banner


def cl_script_finds(vs: pathlib.Path, vcvars: str, work: pathlib.Path) -> str:
    """A batch file that asks, in the environment `vcvars_line` sets up, where `cl` is: it ends 1
    where that environment has none on its PATH."""
    return "@echo off\r\n" + vcvars_line(vs, vcvars) + f'cd /d "{work}"\r\nwhere cl\r\n'


def cl_missing(vs: pathlib.Path, vcvars: str, work: pathlib.Path) -> str | None:
    """Why no `cl` runs in the environment `vcvars` sets up from `vs`, with what the batch printed;
    None where one is found (`cl_script_finds`)."""
    bat = work / "cl-where.bat"
    bat.write_text(cl_script_finds(vs, vcvars, work), encoding="ascii")
    done = subprocess.run(["cmd.exe", "/c", str(bat)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          encoding="utf-8", errors="replace")
    if done.returncode == 0:
        return None
    said = " / ".join(line.strip() for line in done.stdout.splitlines() if line.strip())
    return (f"MSVC's cl is not on the PATH vcvarsall.bat {vcvars} sets up from {vs}"
            + (f" ({said})" if said else ""))


# What ends the arguments of a `cl` call that links a program compiled under a sanitizer: the link
# without incremental linking, which the sanitizer does not take.
SANITIZED_LINK = "/link /INCREMENTAL:NO"


def sanitized_cl(sanitizer: str, pdb: pathlib.Path) -> str:
    """What opens the arguments of a `cl` call under `sanitizer`: the sanitizer, and the debug
    information its reports name lines by, written to `pdb`."""
    return f'/fsanitize={sanitizer} /Zi /Fd:"{pdb}"'


def program_args(package: pathlib.Path, where: str, src: pathlib.Path, exe: pathlib.Path,
                 libraries: tuple[str, ...], sanitizer: str | None = None, switches: str = "") -> str:
    """The arguments of `cl` that compile `src` against the package's headers and link it against the
    import library of every library of its form into `exe`, after the `switches` of the
    configuration it is built in (`PROGRAM_CONFIGURATIONS`); with `sanitizer`, compiled with it and
    with the debug information its reports name lines by, and linked without incremental linking,
    which the sanitizer does not take (`SANITIZERS`)."""
    imports = " ".join(f'"{package / where / "lib" / (library + ".lib")}"' for library in libraries)
    args = f'{switches + " " if switches else ""}/I"{package / "include"}" "{src}" {imports} /Fe:"{exe}"'
    if sanitizer is None:
        return args
    return f'{sanitized_cl(sanitizer, exe.parent / f"{exe.stem}-cl.pdb")} {args} {SANITIZED_LINK}'


def example_switches(switches: str) -> str:
    """The switches of `cl` an example of the package is compiled with in the configuration of
    `switches` (`PROGRAM_CONFIGURATIONS`): those, then the warnings of the strictest build of it
    (`EXAMPLE_WARNINGS`)."""
    return f"{switches} {EXAMPLE_WARNINGS}"


def compile_program(vs: pathlib.Path, vcvars: str, package: pathlib.Path, where: str, src: pathlib.Path,
                    work: pathlib.Path, libraries: tuple[str, ...], sanitizer: str | None = None,
                    switches: str = "") -> pathlib.Path | None:
    """The program compiled and linked as `program_args` says, as a program of that package is."""
    exe = work / f"{where}-{src.stem}.exe"
    built = run_cl(vs, vcvars, work, f"{where}-{src.stem}",
                   program_args(package, where, src, exe, libraries, sanitizer, switches))
    return exe if built and exe.is_file() else None


def toolset_file(vs: pathlib.Path, vcvars: str, work: pathlib.Path, name: str) -> pathlib.Path | None:
    """The file `name` the path of the environment `vcvars` sets up finds first, which is the
    toolset's own where it holds one, or None where that path holds none."""
    bat = work / f"where-{name}.bat"
    bat.write_text("@echo off\r\n" + vcvars_line(vs, vcvars) + f"where {name}\r\n", encoding="ascii")
    found = subprocess.run(["cmd.exe", "/c", str(bat)], stdout=subprocess.PIPE, encoding="utf-8",
                           errors="replace").stdout
    for line in found.splitlines():
        path = pathlib.Path(line.strip())
        if line.strip() and path.is_file():
            return path
    return None


def sanitizer_runtime(vs: pathlib.Path, vcvars: str, work: pathlib.Path, arch: str) -> pathlib.Path | None:
    """The directory of the AddressSanitizer runtime DLL of the toolset `vcvars` sets up, where that
    toolset's own path holds it, or None where it holds none."""
    found = toolset_file(vs, vcvars, work, ASAN_RUNTIME[arch])
    return None if found is None else found.parent


def layout_pins_hold(vs: pathlib.Path, vcvars: str, package: pathlib.Path, work: pathlib.Path) -> bool:
    """Whether the layout pins compile against the package's headers with the compiler of its
    width: each is a static assertion that a type a program allocates holds the words the library
    writes into it, so a compile is the verdict and there is nothing to link or run."""
    return run_cl(vs, vcvars, work, "layout-pins",
                  f'/I"{package / "include"}" /c "{LAYOUT_PINS}" /Fo:"{work / "pico_layout_pins.obj"}"')


# The names of a package's own API, zenoh-pico's and wz's: a function its headers declare under one
# is one a program may call, so a DLL of the package exports it. The headers declare zenoh-pico's
# internal functions too (`_z_*`), which its macros name and a DLL exports only where they need one.
HEADER_DOOR_PREFIXES = ("z_", "zp_", "ze_", "zext_")
# What a C text writes before a parenthesis at file scope that declares no name of its own.
NON_DECLARATORS = frozenset({"__declspec", "__attribute__", "_Alignas", "alignas", "_Static_assert",
                             "static_assert", "__typeof__", "typeof", "sizeof", "_Alignof", "__alignof"})
# A line marker of a preprocessed text, MSVC's (`#line 12 "C:\\dir\\file.h"`) or a GNU one
# (`# 12 "/dir/file.h" 1`): the file the lines after it are written in.
LINE_MARK_RE = re.compile(r'^\s*#\s*(?:line\s+)?\d+\s+"((?:\\.|[^"\\])*)"')
C_TOKEN_RE = re.compile(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])*\'|[A-Za-z_]\w*|\d[\w.]*|\S')
C_IDENTIFIER_RE = re.compile(r"[A-Za-z_]\w*")
POINTER_DECLARATOR_RE = re.compile(r"\(\*[A-Za-z_]\w*\)")
C_CLOSERS = {"(": ")", "[": "]", "{": "}"}


# The headers past `zenoh-pico.h` that zenoh-pico's own programs include for a function they call,
# which the package has and a DLL of it exports for them: its throughput example sizes its payload
# by the codec's `_z_zint_len` (`vendor/zenoh-pico/examples/unix/c11/z_pub_thr.c` @
# `#include "zenoh-pico/protocol/codec.h"`; `crates/wz-capi-pico/src/codec.rs`).
PROGRAM_HEADERS = ("zenoh-pico/protocol/codec.h",)
# Where zenoh-pico's headers and its library disagree at the pinned version. The package's headers
# are zenoh-pico's installed tree and its library answers zenoh-pico's, so it disagrees where
# upstream exports a door that no header of it declares, which a program declares itself. Each row is
# the file and the text that defines the door, held to the pinned tree by `--check`
# (`upstream_disagreement_findings`), so a row upstream no longer bears out is found. The reverse has
# no row: a door upstream's headers declare and no build of upstream defines (three of its liveliness
# and cancellation tokens') has a body here.
UPSTREAM_UNDECLARED = {
    "z_close_options_default": ("src/api/api.c", "void z_close_options_default(z_close_options_t *options)"),
}
# The families zenoh-pico's headers declare whatever a switch is and its library defines only with
# the switch on: a program built against a build with it off names them and links with neither
# upstream nor this library. The declarations stay because the generic selections of zenoh-pico's
# `macros.h` (`z_move`, `z_loan`) name the thread families in both arms. Each row is the switches the definition stands under (all of them on,
# `Z_FEATURE_UNSTABLE_API` by being defined and each other by being 1), the file and the text that
# declares the family, the file and the text that defines it, which `--check` holds to stand under
# each of the switches in the pinned tree (`upstream_disagreement_findings`), and the family's doors,
# those upstream defines in no build among them: its prefix, its name, the doors of its own and those
# of its `_internal_` pair. A build whose
# `config.h` has one of the switches off agrees with upstream there, and that is no finding
# (`header_export_findings`); with all on, its DLL exports them.
UPSTREAM_SWITCHED_FAMILIES = (
    (("Z_FEATURE_MULTI_THREAD",),
     ("include/zenoh-pico/system/common/platform.h", "_Z_OWNED_FUNCTIONS_SYSTEM_DEF(task)"),
     ("src/system/common/platform.c", "_Z_OWNED_FUNCTIONS_SYSTEM_IMPL(_z_task_t, task)"),
     "z", "task", ("drop", "loan", "loan_mut", "move", "take", "init", "join", "detach"), ("null",)),
    (("Z_FEATURE_MULTI_THREAD",),
     ("include/zenoh-pico/system/common/platform.h", "_Z_OWNED_FUNCTIONS_SYSTEM_DEF(mutex)"),
     ("src/system/common/platform.c", "_Z_OWNED_FUNCTIONS_SYSTEM_IMPL(_z_mutex_t, mutex)"),
     "z", "mutex", ("drop", "loan", "loan_mut", "move", "take", "init", "lock", "try_lock", "unlock"), ("null",)),
    (("Z_FEATURE_MULTI_THREAD",),
     ("include/zenoh-pico/system/common/platform.h", "_Z_OWNED_FUNCTIONS_SYSTEM_DEF(condvar)"),
     ("src/system/common/platform.c", "_Z_OWNED_FUNCTIONS_SYSTEM_IMPL(_z_condvar_t, condvar)"),
     "z", "condvar", ("drop", "loan", "loan_mut", "move", "take", "init", "signal", "wait", "wait_until"),
     ("null",)),
    (("Z_FEATURE_QUERY",),
     ("include/zenoh-pico/api/primitives.h", "_Z_OWNED_FUNCTIONS_DEF(reply)"),
     ("src/api/api.c", "_Z_OWNED_FUNCTIONS_VALUE_IMPL(_z_reply_t, reply,"),
     "z", "reply", ("clone", "drop", "loan", "loan_mut", "move", "take", "take_from_loaned"), ("check", "null")),
    (("Z_FEATURE_QUERY",),
     ("include/zenoh-pico/api/primitives.h", "_Z_OWNED_FUNCTIONS_NO_COPY_NO_MOVE_DEF(querier)"),
     ("src/api/api.c", "_Z_OWNED_FUNCTIONS_VALUE_NO_COPY_NO_MOVE_IMPL(_z_querier_t, querier,"),
     "z", "querier", ("drop", "loan", "loan_mut", "move", "take"), ("check", "null")),
    (("Z_FEATURE_QUERYABLE",),
     ("include/zenoh-pico/api/primitives.h", "_Z_OWNED_FUNCTIONS_DEF(query)"),
     ("src/api/api.c", "_Z_OWNED_FUNCTIONS_RC_IMPL(query)"),
     "z", "query", ("clone", "drop", "loan", "loan_mut", "move", "take", "take_from_loaned"), ("check", "null")),
    (("Z_FEATURE_QUERYABLE",),
     ("include/zenoh-pico/api/primitives.h", "_Z_OWNED_FUNCTIONS_NO_COPY_NO_MOVE_DEF(queryable)"),
     ("src/api/api.c", "_Z_OWNED_FUNCTIONS_VALUE_NO_COPY_NO_MOVE_IMPL(_z_queryable_t, queryable,"),
     "z", "queryable", ("drop", "loan", "loan_mut", "move", "take"), ("check", "null")),
    (("Z_FEATURE_LIVELINESS",),
     ("include/zenoh-pico/api/liveliness.h", "_Z_OWNED_FUNCTIONS_DEF(liveliness_token)"),
     ("src/api/liveliness.c", "_Z_OWNED_FUNCTIONS_VALUE_NO_COPY_NO_MOVE_IMPL(_z_liveliness_token_t, liveliness_token"),
     "z", "liveliness_token", ("clone", "drop", "loan", "loan_mut", "move", "take", "take_from_loaned"),
     ("check", "null")),
    (("Z_FEATURE_UNSTABLE_API", "Z_FEATURE_QUERY"),
     ("include/zenoh-pico/api/primitives.h", "_Z_OWNED_FUNCTIONS_DEF(cancellation_token)"),
     ("src/api/api.c", "_Z_OWNED_FUNCTIONS_RC_IMPL(cancellation_token)"),
     "z", "cancellation_token", ("clone", "drop", "loan", "loan_mut", "move", "take", "take_from_loaned"),
     ("check", "null")),
    (("Z_FEATURE_ADVANCED_PUBLICATION",),
     ("include/zenoh-pico/api/advanced_publisher.h",
      "_Z_OWNED_FUNCTIONS_NO_COPY_NO_TAKE_FROM_LOANED_DEF_PREFIX(ze, advanced_publisher)"),
     ("src/api/advanced_publisher.c",
      "_Z_OWNED_FUNCTIONS_VALUE_NO_COPY_NO_MOVE_IMPL_PREFIX(ze, _ze_advanced_publisher_t, advanced_publisher,"),
     "ze", "advanced_publisher", ("drop", "loan", "loan_mut", "move", "take"), ("check", "null")),
    (("Z_FEATURE_ADVANCED_SUBSCRIPTION",),
     ("include/zenoh-pico/api/advanced_subscriber.h",
      "_Z_OWNED_FUNCTIONS_NO_COPY_NO_TAKE_FROM_LOANED_DEF_PREFIX(ze, advanced_subscriber)"),
     ("src/api/advanced_subscriber.c",
      "_Z_OWNED_FUNCTIONS_VALUE_NO_COPY_NO_MOVE_IMPL_PREFIX(ze, _ze_advanced_subscriber_t, advanced_subscriber,"),
     "ze", "advanced_subscriber", ("drop", "loan", "loan_mut", "move", "take"), ("check", "null")),
    (("Z_FEATURE_ADVANCED_SUBSCRIPTION",),
     ("include/zenoh-pico/api/advanced_subscriber.h",
      "_Z_OWNED_FUNCTIONS_NO_COPY_NO_TAKE_FROM_LOANED_DEF_PREFIX(ze, sample_miss_listener)"),
     ("src/api/advanced_subscriber.c",
      "_Z_OWNED_FUNCTIONS_VALUE_NO_COPY_NO_MOVE_IMPL_PREFIX(ze, _ze_sample_miss_listener_t, sample_miss_listener,"),
     "ze", "sample_miss_listener", ("drop", "loan", "loan_mut", "move", "take"), ("check", "null")),
)
# Each door of `UPSTREAM_SWITCHED_FAMILIES` by its name: the switches its definition stands under.
UPSTREAM_SWITCHED = {
    name: switches
    for switches, _, _, prefix, family, own, internal in UPSTREAM_SWITCHED_FAMILIES
    for name in (*(f"{prefix}_{family}_{door}" for door in own),
                 *(f"{prefix}_internal_{family}_{door}" for door in internal))
}
# A `config.h` line that states a zenoh-pico switch, with its value where it gives one.
SWITCH_DEFINE_RE = re.compile(r"^\s*#\s*define\s+(Z_FEATURE_\w+)(?:[ \t]+(\S+))?", re.M)


def config_switches(config_h: str) -> dict[str, bool]:
    """Which zenoh-pico switches the `config.h` text `config_h` has on: one defined with no value
    (`Z_FEATURE_UNSTABLE_API`) or with any value but 0. A switch it does not define is off, as a
    `#if` and an `#ifdef` of it both read it."""
    return {m.group(1): m.group(2) != "0" for m in SWITCH_DEFINE_RE.finditer(config_h)}


def enclosing_guards(text: str, needle: str) -> list[str] | None:
    """The conditional lines (`#if`, `#ifdef`, `#ifndef`) the first line of the C text `text` that
    holds `needle` stands under, outermost first; one it stands in the `#else` or `#elif` arm of
    is given as that arm's line. None where no line holds it."""
    stack: list[str] = []
    for line in text.splitlines():
        word = line.strip()
        if re.match(r"#\s*(?:if|ifdef|ifndef)\b", word):
            stack.append(word)
        elif re.match(r"#\s*(?:elif|else)\b", word) and stack:
            stack[-1] = word
        elif re.match(r"#\s*endif\b", word) and stack:
            stack.pop()
        elif needle in line:
            return stack
    return None


def guards_switch(guard: str, switch: str) -> bool:
    """Whether the conditional line `guard` holds what follows it to the switch `switch` being on:
    `#ifdef` of it, `#if defined(...)` of it, or `#if` of it equal to 1."""
    name = re.escape(switch)
    return bool(re.match(rf"#\s*ifdef\s+{name}\b", guard) or re.match(rf"#\s*if\s+defined\s*\(?\s*{name}\b", guard)
                or re.match(rf"#\s*if\s+{name}\s*==\s*1\b", guard))


def header_probe(ext_header: str, own: tuple[str, ...] = ()) -> str:
    """The C file whose preprocessing is every declaration a program of a package reads: the headers
    `CHECK_PROGRAM` includes, in its order, wz's own under the name `ext_header` the package gives it,
    after zenoh-pico's own those its programs include besides (`PROGRAM_HEADERS`), and last the
    package's own headers beside them (`own`, `package_own_headers`)."""
    return ("#include <zenoh-pico.h>\n" + "".join(f"#include <{header}>\n" for header in PROGRAM_HEADERS)
            + f'#include "{ext_header}"\n#include "{SPI_HEADER.name}"\n'
            + "".join(f'#include "{header}"\n' for header in own))


def package_own_headers(include: pathlib.Path, ext_header: str) -> tuple[str, ...]:
    """The headers at the top of a package's `include` (the directory `include`) other than
    zenoh-pico's and wz's (`zenoh-pico.h`, `ext_header`, `SPI_HEADER`), by name: what a library
    made of the package carries of its own beside them, a program including each by name as it includes
    wz's, so a name its DLL exports is declared there. The headers under a directory of `include`
    are reached through those at its top: the ones zenoh-pico's platforms other than the package's and
    its templates are not headers a program includes."""
    known = {"zenoh-pico.h", ext_header, SPI_HEADER.name}
    return tuple(sorted(path.name for path in include.glob("*.h") if path.is_file() and path.name not in known))


def upstream_disagreement_findings(tree: pathlib.Path) -> list[str]:
    """Each row of `UPSTREAM_SWITCHED_FAMILIES` and `UPSTREAM_UNDECLARED` that the zenoh-pico tree
    `tree` does not bear out, and each header of `PROGRAM_HEADERS` that none of its programs
    includes: a family upstream declares whatever its switches are is still declared by its text
    under none of them and defined by its text under each (`enclosing_guards`), and a door upstream
    defines is still defined by its text and named by no header."""
    def text(rel: str) -> str:
        path = tree / rel
        return path.read_text(encoding="utf-8", errors="replace") if path.is_file() else ""

    def named_under(rel: str, name: str) -> bool:
        word = re.compile(rf"\b{re.escape(name)}\b")
        return any(word.search(path.read_text(encoding="utf-8", errors="replace"))
                   for path in sorted((tree / rel).rglob("*")) if path.suffix in (".c", ".h") and path.is_file())

    if not (tree / "include").is_dir():
        return [f"{tree} holds no zenoh-pico tree to hold upstream's disagreements to"]
    findings = []
    for switches, (header, declares), (source, defines), prefix, family, _, _ in UPSTREAM_SWITCHED_FAMILIES:
        if declares not in text(header):
            findings.append(f"{header} no longer declares the {prefix}_{family} family by `{declares}`")
        else:
            guards = enclosing_guards(text(header), declares) or []
            if any(guards_switch(guard, switch) for guard in guards for switch in switches):
                findings.append(f"{header} declares the {prefix}_{family} family under {', '.join(switches)} now")
        guards = enclosing_guards(text(source), defines)
        if guards is None:
            findings.append(f"{source} no longer defines the {prefix}_{family} family by `{defines}`")
        else:
            for switch in switches:
                if not any(guards_switch(guard, switch) for guard in guards):
                    findings.append(f"{source} defines the {prefix}_{family} family by `{defines}` outside "
                                    f"{switch} now")
    for name, (source, defines) in sorted(UPSTREAM_UNDECLARED.items()):
        if defines not in text(source):
            findings.append(f"{source} no longer defines {name} by `{defines}`")
        if named_under("include", name):
            findings.append(f"a header of zenoh-pico names {name}, which upstream declared nowhere")
    for header in PROGRAM_HEADERS:
        if not any(f'#include "{header}"' in path.read_text(encoding="utf-8", errors="replace")
                   for path in sorted((tree / "examples").rglob("*.c"))):
            findings.append(f"no program of zenoh-pico includes {header} any more")
    return findings


def path_spelling(path: str) -> str:
    """A path spelled one way whatever wrote it: `/` for `\\`, `.` and `..` folded and in lower
    case, as Windows compares a path."""
    return posixpath.normpath(path.replace("\\", "/")).lower()


def marked_path(text: str) -> str:
    """The file a line marker names (`text`, its quoted part, whose backslashes are escaped), as
    `path_spelling` spells it."""
    return path_spelling(re.sub(r"\\(.)", r"\1", text))


def header_tokens(preprocessed: str, include: str) -> list[tuple[str, bool]]:
    """The tokens of a preprocessed C text, each with whether the file it is written in lies under
    the directory `include` (its line markers say which file), a pragma's apart: a directive line
    and each `__pragma(...)` or `_Pragma(...)`, which declares nothing and ends no declaration."""
    within = path_spelling(include).rstrip("/") + "/"
    ours = False
    tokens: list[tuple[str, bool]] = []
    for line in preprocessed.splitlines():
        mark = LINE_MARK_RE.match(line)
        if mark:
            ours = marked_path(mark.group(1)).startswith(within)
        elif not line.lstrip().startswith("#"):
            tokens += [(token, ours) for token in C_TOKEN_RE.findall(line)]
    out: list[tuple[str, bool]] = []
    at = 0
    while at < len(tokens):
        if tokens[at][0] in ("__pragma", "_Pragma") and at + 1 < len(tokens) and tokens[at + 1][0] == "(":
            depth, at = 0, at + 1
            while at < len(tokens):
                depth += {"(": 1, ")": -1}.get(tokens[at][0], 0)
                at += 1
                if depth == 0:
                    break
            continue
        out.append(tokens[at])
        at += 1
    return out


def group_end(tokens: list[tuple[str, bool]], at: int) -> int:
    """The index past the bracket that closes the one opening at `at`, brackets of every kind counted."""
    depth = 0
    while at < len(tokens):
        token = tokens[at][0]
        depth += 1 if token in C_CLOSERS else -1 if token in C_CLOSERS.values() else 0
        at += 1
        if depth == 0:
            break
    return at


def collapsed_group(tokens: list[tuple[str, bool]], at: int, end: int) -> tuple[str, bool]:
    """The bracket group of `tokens` from `at` to `end` as one element of a statement: its two
    brackets (`()`, `[]`, `{}`), or, for a parenthesis that opens with `*`, the declarator of a
    pointer to a function, `(*name)`, which declares `name` and is no parameter list."""
    token, ours = tokens[at]
    if token == "(" and at + 1 < end and tokens[at + 1][0] == "*":
        named = next((inner for inner in tokens[at + 1:end] if C_IDENTIFIER_RE.fullmatch(inner[0])), None)
        return (f"(*{named[0]})", named[1]) if named is not None else ("(*)", ours)
    return token + C_CLOSERS[token], ours


def declarator_before(statement: list[tuple[str, bool]]) -> tuple[str, bool] | None:
    """The name a function definition's body follows: the statement so far, each bracket group one
    element (`()`, `[]`, `{}`), ends with a name and its parameters, a trailing attribute apart;
    None when it does not, so the brace opens a struct's body or an initializer."""
    end = len(statement)
    while end >= 2 and statement[end - 1][0] == "()" and statement[end - 2][0] in ("__attribute__", "__declspec"):
        end -= 2
    if end < 2 or statement[end - 1][0] != "()":
        return None
    name = statement[end - 2]
    return name if C_IDENTIFIER_RE.fullmatch(name[0]) and name[0] not in NON_DECLARATORS else None


def file_scope_names(statement: list[tuple[str, bool]]) -> tuple[list[tuple[str, bool]], list[tuple[str, bool]]]:
    """What one declaration at file scope (`statement`, as `declarator_before` takes it) declares:
    the names a program links from a library, and the functions it declares `static`, which are
    the header's own. A function is a name followed by its parameters that no `=` precedes; a
    variable the last name of an `extern` declaration of no function. A typedef declares neither."""
    words = [token for token, _ in statement]
    if "typedef" in words:
        return [], []
    functions = [statement[at] for at in range(len(statement) - 1)
                 if statement[at + 1][0] == "()" and C_IDENTIFIER_RE.fullmatch(statement[at][0])
                 and statement[at][0] not in NON_DECLARATORS and "=" not in words[:at]]
    if "static" in words:
        return [], functions
    if functions or "extern" not in words:
        return functions, []
    names = [(element[0][2:-1], element[1]) if POINTER_DECLARATOR_RE.fullmatch(element[0]) else element
             for element in statement
             if C_IDENTIFIER_RE.fullmatch(element[0]) or POINTER_DECLARATOR_RE.fullmatch(element[0])]
    return names[-1:], []


def header_doors(preprocessed: str, include: str) -> tuple[set[str], set[str]]:
    """What the headers under the directory `include` declare, read off a preprocessed text of them
    (`header_tokens`): the functions and variables they declare with external linkage, which a
    program links from a library, and the functions they define or declare `static`, which a
    program compiles in. A file outside `include` (a system header) is not read."""
    tokens = header_tokens(preprocessed, include)
    declared: set[str] = set()
    defined: set[str] = set()
    statement: list[tuple[str, bool]] = []
    at = 0
    while at < len(tokens):
        token, ours = tokens[at]
        if token == ";":
            linked, own = file_scope_names(statement)
            declared |= {name for name, mine in linked if mine}
            defined |= {name for name, mine in own if mine}
            statement = []
            at += 1
        elif token in C_CLOSERS:
            end = group_end(tokens, at)
            name = declarator_before(statement) if token == "{" else None
            if name is not None:
                if name[1]:
                    defined.add(name[0])
                statement = []
            else:
                statement.append(collapsed_group(tokens, at, end))
            at = end
        else:
            statement.append((token, ours))
            at += 1
    return declared, defined


def header_export_findings(declared: set[str], defined: set[str], exports: dict[str, list[str]],
                           switches: dict[str, bool]) -> list[str]:
    """What keeps a package's headers and its DLLs of one build from being one surface (`declared`
    and `defined` as `header_doors` reads them, `exports` the names each DLL of the build exports,
    by its path in the package): a function of its own API (`HEADER_DOOR_PREFIXES`) the headers
    declare that no DLL exports, which a program that calls it fails to link, and a name a DLL
    exports that no header declares or defines, which no program is told of. The DLLs of a build are
    one library, so a door either exports is the build's. Where upstream's own headers and library
    disagree (`UPSTREAM_UNDECLARED`, and `UPSTREAM_SWITCHED` where the build's `config.h` has one of
    the switches of the door off, `switches` as `config_switches` reads it) the package agrees with upstream and that is no finding. No declaration at all is a finding: a
    reader that stopped matching reads as headers that ask nothing."""
    if not declared:
        return ["its headers declare no function, so their reader no longer reads them"]
    exported: dict[str, str] = {}
    for dll, names in sorted(exports.items()):
        for name in names:
            exported.setdefault(name, dll)
    upstream_off = {name for name, under in UPSTREAM_SWITCHED.items()
                    if not all(switches.get(switch, False) for switch in under)}
    findings = [f"its headers declare {name}, which no DLL of it exports: a program that calls it does not link"
                for name in sorted(declared - defined - exported.keys() - upstream_off)
                if name.startswith(HEADER_DOOR_PREFIXES)]
    findings += [f"{dll} exports {name}, which no header of it declares"
                 for name, dll in sorted(exported.items())
                 if name not in declared | defined | UPSTREAM_UNDECLARED.keys()]
    return findings


def headers_preprocessed(vs: pathlib.Path, vcvars: str, package: pathlib.Path,
                         work: pathlib.Path, ext_header: str) -> tuple[str | None, str]:
    """What MSVC's preprocessor of the package's width reads of its headers as a program includes
    them (`header_probe`), its line markers kept, so each declaration is read with the file it is
    written in; None, with cl's words, when they do not preprocess."""
    probe = work / "header_probe.c"
    own = package_own_headers(package / "include", ext_header)
    probe.write_text(header_probe(ext_header, own), encoding="utf-8")
    out = work / "header_probe.i"
    done, said = run_cl_said(vs, vcvars, work, "header-probe",
                             f'/I"{package / "include"}" /P /Fi:"{out}" "{probe}"')
    if not done or not out.is_file():
        return None, " / ".join(line.strip() for line in said.splitlines() if line.strip())[:800]
    return out.read_text(encoding="utf-8", errors="replace"), said


# What MSVC's preprocessor of each width predefines that a package's headers test, and the macro a
# program of a package is compiled with (`cl_bat`): what `host_header_doors` gives the C preprocessor
# of a host without MSVC in their place. No header of a package compares `_MSC_VER` with a number,
# which the selftest holds, so its presence alone is given.
HOST_CPP_DEFINES = {
    "x64": ("_WIN32", "_WIN64", "_M_X64", "_M_AMD64", "_MSC_VER", "ZENOH_WINDOWS"),
    "x86": ("_WIN32", "_M_IX86", "_MSC_VER", "ZENOH_WINDOWS"),
}
INCLUDE_RE = re.compile(r'^\s*#\s*include\s*([<"])([^>"]+)[>"]', re.M)


def outside_headers(include: pathlib.Path) -> set[str]:
    """The headers the headers under `include` include that no file under it is: the system's, and
    those of the platforms other than Windows zenoh-pico's headers name. A name in quotes is looked
    for beside the file that names it first, as a preprocessor looks for it; one in angle brackets
    is not. A header is read past the UTF-8 byte order mark a package may carry it with, which would
    hide an include on its first line."""
    names: set[str] = set()
    for path in sorted(include.rglob("*.h")):
        for quote, name in INCLUDE_RE.findall(path.read_text(encoding="utf-8-sig", errors="replace")):
            if not (include / name).is_file() and not (quote == '"' and (path.parent / name).is_file()):
                names.add(name)
    return names


def host_cpp_command(include: pathlib.Path, outside: pathlib.Path, probe: pathlib.Path, arch: str) -> list[str]:
    """The command `host_header_doors` preprocesses the probe `probe` with: this host's `cc`, with
    no macro of its own predefined and no directory of its own searched, the package's headers
    under `include`, the empty files of `outside` for what they include from outside it, and the
    macros of `HOST_CPP_DEFINES` of the width `arch`, in the C standard a program of the package is
    compiled in."""
    return ["cc", "-E", "-undef", "-nostdinc", "-std=c11", "-I", str(include), "-isystem", str(outside),
            *(f"-D{name}" for name in HOST_CPP_DEFINES[arch]), str(probe)]


def host_header_doors(include: pathlib.Path, ext_header: str, arch: str,
                      work: pathlib.Path) -> tuple[set[str], set[str]]:
    """What the package headers under `include` declare and define (`header_doors`) as a program of
    the width `arch` includes them (`header_probe`, wz's header under the name `ext_header`), read
    by this host's C preprocessor (`host_cpp_command`) rather than MSVC's, each header of
    `outside_headers` an empty file in `work`: what the headers declare of the package is read off
    the package's own files alone, and a system header's text is not read. A host with no `cc`,
    and headers that do not preprocess, are refused."""
    if shutil.which("cc") is None:
        raise Refusal("this host has no C preprocessor (`cc`) to read a package's headers with")
    include = include.resolve()
    outside = work / "outside"
    outside.mkdir(parents=True, exist_ok=True)
    for name in outside_headers(include):
        (outside / name).parent.mkdir(parents=True, exist_ok=True)
        (outside / name).write_text("", encoding="utf-8")
    probe = work / "header_probe.c"
    probe.write_text(header_probe(ext_header, package_own_headers(include, ext_header)), encoding="utf-8")
    done = subprocess.run(host_cpp_command(include, outside, probe, arch), capture_output=True,
                          encoding="utf-8", errors="replace")
    if done.returncode != 0:
        said = " / ".join(line.strip() for line in done.stderr.splitlines() if line.strip())
        raise Refusal(f"the package's headers do not preprocess: {said[:800]}")
    return header_doors(done.stdout, str(include))


def build_header_doors(decl: dict, features: list[str], env: dict[str, str], arch: str,
                       work: pathlib.Path) -> tuple[set[str], set[str], dict[str, bool]]:
    """What the headers of a package of the build of `features` and `env` for the width `arch`
    declare and define, read on this host (`host_header_doors`), and the zenoh-pico switches its
    `config.h` has on (`config_switches`): its headers in the default names (`stage_headers`) and
    its `config.h` (`package_header`), staged under `work`."""
    stage = work / "stage"
    stage_headers(stage, Naming(), CHECK_LICENSING, THREAD_SWITCH in features)
    config_h = package_header(decl, features, env, arch)
    (stage / "include" / "zenoh-pico" / "config.h").write_text(config_h, encoding="utf-8", newline="\n")
    return (*host_header_doors(stage / "include", DEFAULT_EXT_HEADER, arch, work), config_switches(config_h))


def test(archive: pathlib.Path, sanitizer: str | None = None) -> int:
    if sys.platform != "win32":
        raise Refusal("the package is tested on a Windows host: its programs are compiled with MSVC's cl")
    vs = vs_root()
    with tempfile.TemporaryDirectory() as tmp:
        package = extract_zip(archive, pathlib.Path(tmp) / "package")
        findings = package_findings(package)
        if not findings:
            manifest = json.loads((package / MANIFEST).read_text(encoding="utf-8"))
            findings = name_findings(manifest, package.name, archive.name)
        for finding in findings:
            say(f"pico-package-test: {finding}")
        if findings:
            say(f"pico-package-test on Windows: {archive.name} does not match its manifest: FAIL")
            return 1
        arch = arch_of_target(manifest.get("target", ""))
        vcvars = ARCHES[arch][1]
        libraries = manifest_libraries(manifest)
        header = manifest_ext_header(manifest)
        preset = manifest_preset(manifest)
        failed = 0
        if sanitizer is not None:
            if preset is not None:
                raise Refusal(f"{preset}'s preset is built without wz's own doors, which every program "
                              "of the package calls: none is run under a sanitizer")
            statement = package_statement(package, manifest)
            programs = sorted(p for p in (package / "examples").glob("*.c"))
            if not programs:
                raise Refusal("the package carries no example")
            runtime = sanitizer_runtime(vs, vcvars, pathlib.Path(tmp), arch)
            say(f"pico-package-test on Windows {arch}: {ASAN_RUNTIME[arch]} "
                + (f"found in {runtime}" if runtime else "is not on the toolset's path"))
            failed = run_programs(vs, vcvars, package, pathlib.Path(tmp), arch, libraries, header,
                                  statement, programs, sanitizer, runtime)
            return 1 if failed else 0
        # What every packaged file of the package must not hold, read from the graph of the crate
        # that built the package's libraries, as its manifest names it (`crate`; a pinning
        # repository's own): no internal name, no path of a build (the build host's own paths are
        # its build's to refuse, `build`).
        built_by, workspace_manifest = manifest_crate(manifest)
        metadata = json.loads(run(build_normalization.metadata_command(workspace_manifest, ARCHES[arch][0]),
                                  workspace_manifest.parent))
        crates = (built_by,) + ((EXT_CRATE,) if form_of(manifest) == "split" else ())
        check = shipped_names.Rule(
            internal=tuple(sorted({found for crate_name in crates
                                   for found in shipped_names.internal_names(metadata, crate_name)})),
            own=tuple(libraries))
        for part in [*(f"{where}/{sub}" for where, _ in NOSTD_BUILDS for sub in ("bin", "lib")), "include"]:
            found = shipped_names.path_findings(package / part, check, package)
            for finding in found:
                say(f"pico-package-test on Windows {arch}: {finding}")
            failed += bool(found)
            say(f"pico-package-test on Windows {arch}: {part} holds no path of a build and no internal "
                f"name: {'FAIL' if found else 'PASS'}")
        if any(package.rglob("*.pdb")):
            failed += 1
            say(f"pico-package-test on Windows {arch}: the package carries symbols (.pdb), which are kept "
                "apart: FAIL")
        statement = package_statement(package, manifest)
        programs = sorted(p for p in (package / "examples").glob("*.c"))
        if not programs:
            raise Refusal("the package carries no example")
        pins_work = pathlib.Path(tmp) / "work-layout"
        pins_work.mkdir()
        verdict = "PASS" if layout_pins_hold(vs, vcvars, package, pins_work) else "did not compile: FAIL"
        failed += not verdict.startswith("PASS")
        say(f"pico-package-test on Windows {arch}: {LAYOUT_PINS.name}: {verdict}")
        named = manifest_named(manifest)
        for where, _ in NOSTD_BUILDS:
            for library in libraries:
                file = dll_file(library, named)
                findings = library_findings((package / shipped_dll(where, library, named)).read_bytes(),
                                            package_imports(libraries, library, named))
                for finding in findings:
                    say(f"pico-package-test on Windows {arch}: {where} {file} {finding}")
                failed += bool(findings)
                say(f"pico-package-test on Windows {arch}: {where} {file} imports and exports: "
                    f"{'FAIL' if findings else 'PASS'}")
                image = (package / shipped_dll(where, library, named)).read_bytes()
                unguarded = guard_findings(image)
                for finding in unguarded:
                    say(f"pico-package-test on Windows {arch}: {where} {file} {finding}")
                failed += bool(unguarded)
                say(f"pico-package-test on Windows {arch}: {where} {file} Control Flow Guard: "
                    f"{'FAIL' if unguarded else 'PASS'}")
                implib = (package / where / "lib" / f"{library}.lib").read_bytes()
                misnamed = library_name_findings(image, implib, file)
                if named is not None:
                    misnamed += resource_name_findings(image, file)
                for finding in misnamed:
                    say(f"pico-package-test on Windows {arch}: {where} {file} {finding}")
                failed += bool(misnamed)
                say(f"pico-package-test on Windows {arch}: {where} {file} and lib/{library}.lib name "
                    f"{file}: {'FAIL' if misnamed else 'PASS'}")
        headers_work = pathlib.Path(tmp) / "work-headers"
        headers_work.mkdir()
        include = package.resolve() / "include"
        text, said = headers_preprocessed(vs, vcvars, package.resolve(), headers_work, header)
        for where, _ in NOSTD_BUILDS:
            if text is None:
                found = [f"its headers do not preprocess: {said}"]
            else:
                declared, defined = header_doors(text, str(include))
                found = header_export_findings(declared, defined, {
                    shipped_dll(where, library, named): pe_exports((package / shipped_dll(where, library, named)).read_bytes())
                    for library in libraries}, config_switches(
                        (include / "zenoh-pico" / "config.h").read_text(encoding="utf-8", errors="replace")))
            for finding in found:
                say(f"pico-package-test on Windows {arch}: {where} {finding}")
            failed += bool(found)
            say(f"pico-package-test on Windows {arch}: {where} its headers declare what its DLLs export, and no "
                f"more: {'FAIL' if found else 'PASS'}")
        if preset is not None:
            say(f"pico-package-test on Windows {arch}: the examples and {CHECK_PROGRAM.name}: not run, "
                f"they call wz's own doors, which {preset}'s preset is built without")
            return 1 if failed else 0
        failed += run_programs(vs, vcvars, package, pathlib.Path(tmp), arch, libraries, header,
                               statement, programs)
        failed += no_heap_reading(vs, vcvars, package, pathlib.Path(tmp), arch, libraries, header, statement,
                                  named)
        return 1 if failed else 0


def run_programs(vs: pathlib.Path, vcvars: str, package: pathlib.Path, tmp: pathlib.Path, arch: str,
                 libraries: tuple[str, ...], header: str, statement: dict, programs: list[pathlib.Path],
                 sanitizer: str | None = None, runtime: pathlib.Path | None = None) -> int:
    """How many of the package's programs, the examples and the check program, failed to compile,
    link or pass their run against each build's DLL, each compiled in every configuration of
    `PROGRAM_CONFIGURATIONS`, an example under the warnings of the strictest build of it
    (`example_switches`); compiled with `sanitizer` when one is named, each run then finding
    the sanitizer's runtime in `runtime`."""
    failed = 0
    under = f" under {SANITIZER_NAMES[sanitizer]}" if sanitizer else ""
    for where, _ in NOSTD_BUILDS:
        path = [str(package / where / "bin"), *([str(runtime)] if runtime else []), os.environ.get("PATH", "")]
        env = {**os.environ, "PATH": os.pathsep.join(path)}
        for configuration, switches in PROGRAM_CONFIGURATIONS:
            work = tmp / "-".join(["work", where, configuration, *([sanitizer] if sanitizer else [])])
            work.mkdir()
            runs = [(src, stated_files(src), example_switches(switches)) for src in programs]
            # The check program as a program of this package includes wz's header by its name here.
            check = work / CHECK_PROGRAM.name
            copy_named(CHECK_PROGRAM, check, header)
            runs.append((check, [statement["digest"], str(package / CATALOG_SAMPLE)], switches))
            for src, args, compiled_with in runs:
                exe = compile_program(vs, vcvars, package, where, src, work, libraries, sanitizer, compiled_with)
                if exe is None:
                    verdict = "did not compile or link: FAIL"
                elif src.name in PAIRED_EXAMPLES:
                    verdict = run_pair_verdict(src, exe, PAIRED_EXAMPLES[src.name], env)
                else:
                    verdict = run_verdict(src, exe, args, env)
                failed += not verdict.startswith("PASS")
                say(f"pico-package-test on Windows {arch}: {where} DLL, {configuration} program "
                    f"{src.name}{under}: {verdict}")
    return failed


def no_heap_reading(vs: pathlib.Path, vcvars: str, package: pathlib.Path, tmp: pathlib.Path, arch: str,
                    libraries: tuple[str, ...], header: str, statement: dict,
                    named: ProductVersion | None) -> int:
    """1 when the no-heap reading of the package's `release` build failed, 0 when it held: each
    library held to the imports its count can stand in front of (`allocator_import_findings`),
    then `NO_HEAP_PROGRAM` compiled against the package, held to import from every library of it
    (`unnamed_libraries`), so the one count of its process is of them all, and run in its two
    roles, each appending its family's line to a reading, and the families of the package's
    threading arm judged against their rows (`no_heap_ratchet_gate`, `--check --arm`), a family the
    package is built without the capability of left out (`families_the_build_lacks`), a row not
    filled yet failing as NOT-MEASURED fails Layer C1nh. A form of two libraries is judged against
    the rows of the one library: what the two ask together is held to what the one may. The program
    includes wz's header by the name `header` the package gives it, as the check program does."""
    multi = statement_multi_threaded(statement)
    said = f"pico-package-test on Windows {arch}: {NO_HEAP_BUILD} {NO_HEAP_PROGRAM.name} ({THREAD_WORDS[multi]})"
    findings = [f"{dll_file(library, named)} {finding}" for library in libraries
                for finding in allocator_import_findings(
                    (package / shipped_dll(NO_HEAP_BUILD, library, named)).read_bytes())]
    for finding in findings:
        say(f"{said}: {finding}")
    if findings:
        say(f"{said}: the DLL imports what the reading cannot count: FAIL")
        return 1
    work = tmp / "work-no-heap"
    work.mkdir()
    program = work / NO_HEAP_PROGRAM.name
    copy_named(NO_HEAP_PROGRAM, program, header)
    exe = compile_program(vs, vcvars, package, NO_HEAP_BUILD, program, work, libraries)
    if exe is None:
        say(f"{said}: did not compile or link: FAIL")
        return 1
    unnamed = unnamed_libraries(exe.read_bytes(), tuple(dll_file(library, named) for library in libraries))
    if unnamed:
        say(f"{said}: the program imports nothing from {', '.join(unnamed)}, so its count does not stand "
            "in front of what that library allocates: FAIL")
        return 1
    reading = work / "reading.txt"
    env = {**os.environ, "PATH": os.pathsep.join([str(package / NO_HEAP_BUILD / "bin"), os.environ.get("PATH", "")]),
           "WZ_NO_HEAP_READING": str(reading)}
    verdict = run_pair_verdict(NO_HEAP_PROGRAM, exe, NO_HEAP_ROLES, env)
    if not verdict.startswith("PASS"):
        say(f"{said}: {verdict}")
        no_heap_sites(exe, env, work, said)
        return 1
    text = reading.read_text(encoding="utf-8", errors="replace") if reading.is_file() else ""
    only = no_heap_ratchet_gate.program_arm_families(NO_HEAP_PROGRAM.read_text(encoding="utf-8"), multi)
    table = (ROOT / no_heap_ratchet_gate.TABLE).read_text(encoding="utf-8")
    status, lacked, judged = no_heap_verdict(text, table, only, statement)
    for family, capability in sorted(lacked.items()):
        say(f"{said}: {family}: not asked, the package is built without {capability}")
    for line in judged:
        say(f"{said}: {line.strip()}")
    say(f"{said}: {'PASS' if status == 0 else 'FAIL'}")
    if status != 0:
        no_heap_sites(exe, env, work, said)
    return 0 if status == 0 else 1


def families_the_build_lacks(reading: str, table: str, only: set[str], statement: object) -> dict[str, str]:
    """The families of `only` that `reading` prints not-built and the build has no capability for,
    each with that capability: one the ratchet `table` says the family measures
    (`no_heap_ratchet_gate.load_capabilities`) and the package's build `statement` states off. Such
    a family is none of the package's paths, whatever profile it is built from; one printed not-built
    of a build that has every capability it measures is not here, so it fails as not measured."""
    found, _ = no_heap_ratchet_gate.parse_reading(reading)
    rows = no_heap_ratchet_gate.load_capabilities(table)
    out: dict[str, str] = {}
    for family in sorted(only):
        if family not in found or found[family].built:
            continue
        for capability in sorted(cid for cid, row in rows.items() if family in row.families):
            if not statement_capability(statement, capability):
                out[family] = capability
                break
    return out


def no_heap_verdict(reading: str, table: str, only: set[str],
                    statement: object) -> tuple[int, dict[str, str], list[str]]:
    """The no-heap ratchet's status of `reading` (`no_heap_ratchet_gate.check`: 0 held, 1 failed, 3
    not measured), judged against the rows of `only` less the families the build lacks
    (`families_the_build_lacks`, returned), and every line the gate printed, in the order printed:
    its outcome for each family, a failed one's reason among them, and its summary. The gate writes a
    failed family's line to stderr and the rest to stdout; both are taken here, so the caller says
    each in the one log and summary of the job."""
    lacked = families_the_build_lacks(reading, table, only, statement)
    printed = io.StringIO()
    with contextlib.redirect_stdout(printed), contextlib.redirect_stderr(printed):
        status = no_heap_ratchet_gate.check(without_families(reading, set(lacked)), table, None,
                                            only - set(lacked))
    return status, lacked, printed.getvalue().splitlines()


def without_families(reading: str, families: set[str]) -> str:
    """`reading` less the lines of `families`."""
    return "".join(line for line in reading.splitlines(keepends=True)
                   if line.split()[:1] != [no_heap_ratchet_gate.PREFIX] or line.split()[1:2] == []
                   or line.split()[1] not in families)


# What `NO_HEAP_PROGRAM` prints of each allocation it counted when `WZ_NO_HEAP_SITES` asks.
NO_HEAP_SITE = "no-heap-site: "


def site_lines(output: str) -> list[str]:
    """The lines of a run of `NO_HEAP_PROGRAM` that say where its counted allocations were made,
    in the order printed; none from a run that did not ask for them."""
    return [line for line in output.splitlines() if line.startswith(NO_HEAP_SITE)]


def no_heap_sites(exe: pathlib.Path, env: dict[str, str], work: pathlib.Path, said: str) -> None:
    """A failed no-heap reading run once more with its sites asked for (`WZ_NO_HEAP_SITES`), so the
    job that failed says where the allocations were made: the program has one family a role, so the
    run is of the families that failed. The lines go to the log and the job's summary, each frame
    a module and an address relative to it, which `llvm-symbolizer --relative-address` reads
    against the uploaded DLL and PDB. The run's reading is a file of its own that nothing judges:
    the records allocate nothing, but the verdict is the run before's."""
    sited = {**env, "WZ_NO_HEAP_SITES": "1", "WZ_NO_HEAP_READING": str(work / "reading-sites.txt")}
    verdict, output = run_pair(NO_HEAP_PROGRAM, exe, NO_HEAP_ROLES, sited)
    lines = site_lines(output)
    say(f"{said}: run again with WZ_NO_HEAP_SITES=1 ({verdict}): {len(lines)} site line(s)")
    summarize(lines)


# ---------------------------------------------------------------------------
# The tag's package set (any host)
# ---------------------------------------------------------------------------

# A tag names the packages' version, with an optional suffix (`v0.1.0`, `v0.1.0-rc1`).
RELEASE_TAG_SUFFIX = r"(-[0-9A-Za-z][0-9A-Za-z.-]*)?"
SUMS = "SHA256SUMS"


def sha256_line(archive: pathlib.Path) -> str:
    """The `.zip.sha256` line of a zip, as `--build` writes it (`sha256sum`'s format)."""
    return f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}\n"


# The judgements `--release` holds every package it is about to attach to, beyond its files, its
# build and its arm, each by the name the criterion of docs/pico-windows-proof.md that it
# proves cites (release judgement `<name>`); release_proof_ledger_gate.py reads this table, and a
# criterion naming a judgement not in it proves nothing. A manual and the proof of its translation
# are the package maker's, judged in the maker's own lanes.
RELEASE_JUDGEMENTS: tuple = ()


def release_findings(directory: pathlib.Path, commit: str, tag: str, *,
                     released: tuple[int, ...]) -> tuple[list[str], str]:
    """What keeps the packages in `directory` off the tag `tag` cut from `commit`, and the
    text of the SHA256SUMS that names them (meant to be written only when there is no finding).
    `released` is the ABI majors the commit records (`released_majors`): a package of
    another major is a finding, so a tag is cut only from a commit that records its major, and
    from that commit on a break of that major moves the major (capi_abi_baseline_gate.py)."""
    findings: list[str] = []
    sums: list[str] = []
    seen: dict[tuple[str, str, str], str] = {}
    versions: set[str] = set()
    archives = sorted(directory.glob("*.zip"))
    for side in sorted(directory.glob("*.zip.sha256")):
        if not side.with_name(side.name[: -len(".sha256")]).is_file():
            findings.append(f"{side.name}: no zip of that name beside it")
    for archive in archives:
        line = sha256_line(archive)
        sums.append(line)
        side = archive.with_name(archive.name + ".sha256")
        if not side.is_file():
            findings.append(f"{archive.name}: no {side.name} beside it")
        elif side.read_bytes() != line.encode("utf-8"):
            findings.append(f"{side.name} does not state the sha256 of {archive.name}")
        with tempfile.TemporaryDirectory() as tmp:
            try:
                package = extract_zip(archive, pathlib.Path(tmp))
            except (Refusal, zipfile.BadZipFile) as err:
                findings.append(f"{archive.name}: {err}")
                continue
            verified = package_findings(package)
            findings += [f"{archive.name}: {finding}" for finding in verified]
            if verified:
                continue
            for _, judge in RELEASE_JUDGEMENTS:
                findings += [f"{archive.name}: {finding}" for finding in judge(package)]
            manifest = json.loads((package / MANIFEST).read_text(encoding="utf-8"))
            statement = package_statement(package, manifest)
        try:
            arch = arch_of_target(str(manifest.get("target", "")))
            form = form_of(manifest)
            stdlib_of(manifest)
            preset = manifest_preset(manifest)
            major = manifest_major(manifest)
        except Refusal as err:
            findings.append(f"{archive.name}: {err}")
            continue
        if major is not None and major not in released:
            findings.append(f"{archive.name}: ABI major {major}, which the tag's commit does not record "
                            "(released_majors of docs/abi/capi-pico/register.toml)")
        if form not in RELEASE_FORMS:
            findings.append(f"{archive.name}: the {form} form, which no tag carries "
                            f"({', '.join(RELEASE_FORMS)})")
            continue
        if manifest.get("toolchain", {}).get("made_for") == MADE_FOR_JUDGING:
            findings.append(f"{archive.name}: built with {manifest['toolchain']['rustc']}, where rust-toolchain.toml "
                            f"pins {manifest['toolchain']['rustc_of_tree']}: made for judging, and no tag carries it")
            continue
        findings += [f"{archive.name}: {finding}" for finding in layout_findings(manifest)]
        if preset is not None:
            findings.append(f"{archive.name}: {preset}'s preset, a build the performance matrix measures "
                            "and no tag carries")
            continue
        version = str(manifest.get("version", ""))
        profile = str(manifest.get("profile", ""))
        if profile not in RELEASE_PROFILES:
            findings.append(f"{archive.name}: the profile {profile}, the library of no tag "
                            f"({', '.join(RELEASE_PROFILES)})")
            continue
        # The arm each host profile is, held against what the package's own files say it is
        # (`package_findings` has held those to one another).
        stated = statement_multi_threaded(statement)
        if stated == (profile in THREAD_ARMS):
            findings.append(f"{archive.name}: the profile {profile} is the {THREAD_WORDS[not stated]} library, "
                            f"and its build statement states the {THREAD_WORDS[stated]} arm")
            continue
        built = manifest.get("built_from")
        if not isinstance(built, dict):
            built = {}
        if built.get("commit") != commit:
            findings.append(f"{archive.name}: built from commit {built.get('commit')}, the tag is of {commit}")
        if built.get("tree_clean") is not True:
            findings.append(f"{archive.name}: built from a tree with changes not committed")
        findings += [f"{archive.name}: {finding}" for finding in name_findings(manifest, package.name, archive.name)]
        if (arch, form, profile) in seen:
            findings.append(f"{archive.name}: a second package of {profile} {arch} {form}, beside "
                            f"{seen[(arch, form, profile)]}")
        seen.setdefault((arch, form, profile), archive.name)
        versions.add(version)
    missing = [f"{profile} {arch} {form}" for profile in RELEASE_PROFILES for arch in ARCHES
               for form in RELEASE_FORMS if (arch, form, profile) not in seen]
    if missing:
        findings.append(f"no package of {', '.join(missing)}")
    if len(versions) > 1:
        findings.append(f"the packages are of versions {', '.join(sorted(versions))}, not one")
    for version in sorted(versions):
        if not re.fullmatch(rf"v{re.escape(version)}{RELEASE_TAG_SUFFIX}", tag):
            findings.append(f"the tag `{tag}` does not name version {version} (v{version} or v{version}-<suffix>)")
    return findings, "".join(sums)


# ---------------------------------------------------------------------------
# selftest
# ---------------------------------------------------------------------------


def source_selftest(expect) -> None:
    """The door a build asks for its source by: in a directory with no `.git`, run as a build machine
    runs it, and then in a repository of one commit made there."""
    commit, pico, other = "a1" * 20, "b2" * 20, "c3" * 20
    mbedtls, crypto = "d4" * 20, "e5" * 20
    stated = Source(commit, True, 1700000000, pico, mbedtls, crypto)

    def says(call: Callable[[], object]) -> str:
        try:
            call()
        except Refusal as err:
            return str(err)
        return ""

    expect("a source's word reads back as it, a changed tree's too",
           all(stated_source(made.word()) == made for made in (stated, dataclasses.replace(stated, clean=False))))
    for part in (stated.word().replace(commit, commit[:12]), stated.word().replace("clean=yes", "clean="),
                 stated.word().rsplit(",", 1)[0], stated.word() + "\n", "HEAD"):
        expect(f"a word that does not state the whole source is refused ({part!r})",
               SOURCE_ENV in says(lambda part=part: stated_source(part)))
    # Red when a place that needs a tree's commit asks git itself, so a run with no .git stops there.
    asking = sorted(f.name for _, tree in parsed_parts(pathlib.Path(__file__).read_text(encoding="utf-8"))
                    for f in tree.body if isinstance(f, ast.FunctionDef) and f.name != "selftest"
                    and any(isinstance(n, ast.Call) and isinstance(n.func, ast.Name)
                            and n.func.id in ("git", "git_command") for n in ast.walk(f)))
    expect(f"git is asked by the readers of a tree's source alone, not by {asking}", asking == sorted(GIT_READERS))

    with tempfile.TemporaryDirectory() as tmp:
        bare = pathlib.Path(tmp) / "sent"
        (bare / "scripts" / "lib").mkdir(parents=True)
        env = {SOURCE_ENV: stated.word()}
        expect("a tree with no git is what it is told", tree_source(bare, env) == stated)
        expect("a tree with no git and nothing told is refused, the variable and the command that fills it named",
               all(word in says(lambda: tree_source(bare, {})) for word in (SOURCE_ENV, "--source")))
        expect("with no git a package of the tree's own commit has no drift, and the pin is the one told",
               derivation_drift(commit, bare, env) == [] and pico_pin(commit, bare, env) == pico)
        changed = {SOURCE_ENV: dataclasses.replace(stated, clean=False).word()}
        for ask in (derivation_drift, pico_pin):
            expect(f"with no git {ask.__name__} refuses another commit and a changed tree",
                   other[:12] in says(lambda: ask(other, bare, env))
                   and "changed over" in says(lambda: ask(commit, bare, changed)))

        # This module and those it imports alone, which are what a run of it reads (`ARM_READS`).
        import changed_gate_selftests
        for rel in changed_gate_selftests.import_closure(
                f"scripts/lib/{pathlib.Path(__file__).name}", changed_gate_selftests.read_tracked,
                set(changed_gate_selftests.lib_modules_on_disk())):
            shutil.copyfile(ROOT / rel, bare / rel)
        clean = {k: v for k, v in os.environ.items() if not k.startswith("GIT_") and k != SOURCE_ENV}

        def asked(*words: str, **more: str) -> tuple[int, str, str]:
            done = subprocess.run([sys.executable, str(bare / "scripts" / "lib" / pathlib.Path(__file__).name), *words],
                                  env={**clean, **more}, capture_output=True, text=True, encoding="utf-8")
            return done.returncode, done.stdout.strip(), done.stderr.strip()

        def fixture(*words: str) -> str:
            return subprocess.run(["git", "-c", "user.name=wz", "-c", "user.email=wz@invalid",
                                   "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "-C", str(bare), *words],
                                  env=clean, check=True, capture_output=True, text=True,
                                  encoding="utf-8").stdout.strip()

        told = asked("--source", "--clean", **env)
        expect(f"the command answers in a tree with no git by what it is told ({told})",
               told == (0, stated.word(), ""))
        untold = asked("--source")
        expect(f"the command refuses a tree with no git and nothing told ({untold})",
               untold[0] == 2 and untold[1] == "" and SOURCE_ENV in untold[2])
        expect("a size is not read of a changed tree, which a package may still be built of",
               asked("--source", "--clean", **changed)[0] == 2 and asked("--source", **changed)[0] == 0)

        fixture("init", "-q")
        (bare / "kept").write_text("1\n", encoding="utf-8")
        fixture("add", "kept")
        for pin, at in (("zenoh-pico", pico), ("mbedtls", mbedtls), ("tf-psa-crypto", crypto)):
            (bare / "vendor" / pin).mkdir(parents=True)
            fixture("update-index", "--add", "--cacheinfo", f"160000,{at},vendor/{pin}")
        fixture("commit", "-q", "-m", "one")
        head = fixture("rev-parse", "HEAD")
        read = asked("--source", "--clean")
        made = stated_source(read[1]) if read[0] == 0 else None
        expect(f"a tree with a git is asked: its commit, clean, with the three it pins ({read})",
               made is not None and (made.commit, made.clean, made.pico, made.mbedtls, made.tf_psa_crypto)
               == (head, True, pico, mbedtls, crypto))
        expect("a word left from another commit is refused beside a git, and the commit's own is not",
               asked("--source", **env)[0] == 2 and asked("--source", **{SOURCE_ENV: read[1]}) == read)
        (bare / "kept").write_text("2\n", encoding="utf-8")
        expect("a change of a tracked file is a changed tree",
               asked("--source")[1] == read[1].replace("clean=yes", "clean=no"))


def commit_tree_cases(expect: Callable[[str, bool], None]) -> None:
    """The checkout of an earlier commit (`commit_tree`), of a repository made here."""
    import pico_windows_recorded

    with tempfile.TemporaryDirectory() as tmp:
        repo = pathlib.Path(tmp) / "repo"
        lib, pins = repo / "scripts" / "lib", repo / "scripts" / "requirements-kconfig.txt"
        lib.mkdir(parents=True)
        # The dates of the commits are stated, so their names are the same in every run: git prints
        # the name of the commit it checks out.
        clean = {**{name: value for name, value in os.environ.items() if not name.startswith("GIT_")},
                 "GIT_AUTHOR_DATE": "@0 +0000", "GIT_COMMITTER_DATE": "@0 +0000"}

        def fixture(*words: str) -> str:
            return subprocess.run(["git", "-c", "user.name=wz", "-c", "user.email=wz@invalid",
                                   "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "-C", str(repo), *words],
                                  env=clean, check=True, capture_output=True, encoding="utf-8").stdout.strip()

        def commit(lane: str, pin: str) -> str:
            (lib / "pico_windows_package.py").write_text(lane, encoding="utf-8")
            pins.write_text(f"kconfiglib=={pin} \\\n", encoding="utf-8")
            fixture("add", "scripts")
            fixture("commit", "-q", "-m", "one")
            return fixture("rev-parse", "HEAD")

        fixture("init", "-q")
        (lib / "beside.py").write_text("WORD = 'the commit'\n", encoding="utf-8")
        other_pin = commit(pico_windows_recorded.STAND_IN, "1.0")
        earlier = commit(pico_windows_recorded.STAND_IN, "2.0")
        commit("raise SystemExit('the later commit was asked')\n", "2.0")
        with commit_tree(earlier, repo) as at:
            pairs, place = at.asked("--cases", "cases.json", "b"), at.base
        expect("an earlier commit's own files answer for it, and its checkout is gone afterwards",
               pairs == {"b": [["like+a", "like+a+b"]]} and not place.exists()
               and len(fixture("worktree", "list").splitlines()) == 1)
        try:
            with commit_tree(other_pin, repo):
                said = ""
        except Refusal as err:
            said = str(err)
        expect("a commit that pins another Kconfig interpreter is refused, and leaves no checkout",
               "another Kconfig interpreter" in said and len(fixture("worktree", "list").splitlines()) == 1)


def repro_cases(expect: Callable[[str, bool], None]) -> None:
    """The reading of two builds' bytes (`first_difference`, `pe_field_at`, `zip_field_at`,
    `difference_findings`, `compare_builds`), the link through `StableLink`, and `linked_with`'s
    second asking, on bytes and files made here."""

    def pe_with_debug(stamp: int, guid: bytes, pe32: bool = False) -> bytes:
        """A PE image laid out as lld-link lays out a `/Brepro` one: the COFF time stamp `stamp`, one
        section .rdata at 0x1000 stored at 0x400 that holds the debug directory, a CodeView entry
        whose record names the symbols by `guid` and age 1, and a REPRO entry of that digest."""
        stored, first = 0x400, 96 if pe32 else 112
        image = bytearray(b"MZ" + b"\0" * 0x3E)
        image[0x3C:0x40] = (0x80).to_bytes(4, "little")
        image += b"\0" * (0x80 - len(image)) + b"PE\0\0"
        coff = bytearray(20)
        coff[0:2] = (0x14C if pe32 else 0x8664).to_bytes(2, "little")
        coff[2:4] = (1).to_bytes(2, "little")
        coff[4:8] = stamp.to_bytes(4, "little")
        coff[16:18] = (first + 16 * 8).to_bytes(2, "little")
        optional = bytearray(first + 16 * 8)
        optional[0:2] = (0x10B if pe32 else 0x20B).to_bytes(2, "little")
        optional[first - 4:first] = (16).to_bytes(4, "little")
        optional[first + 48:first + 56] = (0x1000).to_bytes(4, "little") + (56).to_bytes(4, "little")
        section = bytearray(40)
        section[0:8] = b".rdata\0\0"
        for at, value in ((8, 0x200), (12, 0x1000), (16, 0x200), (20, stored), (36, 0x40000040)):
            section[at:at + 4] = value.to_bytes(4, "little")
        image += coff + optional + section
        image += b"\0" * (stored - len(image))

        def entry(kind: int, size: int, at: int) -> bytes:
            return (b"\0" * 4 + stamp.to_bytes(4, "little") + b"\0" * 4 + kind.to_bytes(4, "little")
                    + size.to_bytes(4, "little") + (0x1000 + at).to_bytes(4, "little") + (stored + at).to_bytes(4, "little"))

        record = b"RSDS" + guid + (1).to_bytes(4, "little") + b"wz.pdb\0"
        body = bytearray(0x200)
        body[0:56] = entry(2, len(record), 0x40) + entry(16, 20, 0x80)
        body[0x40:0x40 + len(record)] = record
        body[0x80:0x94] = (16).to_bytes(4, "little") + guid
        return bytes(image + body)

    guid = bytes(range(16))
    one, other = pe_with_debug(0x11111111, guid), pe_with_debug(0x22222222, bytes(range(1, 17)))
    coff, opt, table = 0x84, 0x98, 0x98 + 240
    named = {at: pe_field_at(one, at) for at in (0x3C, 0x50, 0x80, coff + 4, opt + 64, opt + 112 + 52, table,
                                                  table + 20, 0x404, 0x449, 0x454, 0x458, 0x485, 0x5F0, 0x700)}
    expect(f"every byte of a PE image is named by the field it lies in ({named})", named == {
        0x3C: "DOS header: e_lfanew", 0x50: "DOS stub", 0x80: "PE signature", coff + 4: "COFF header: TimeDateStamp",
        opt + 64: "optional header: CheckSum", opt + 112 + 52: "optional header: DataDirectory[Debug].Size",
        table: "section header .rdata: Name", table + 20: "section header .rdata: PointerToRawData",
        0x404: "debug directory entry 0 (CODEVIEW): TimeDateStamp", 0x449: "debug directory entry 0 (CODEVIEW) data: Guid",
        0x454: "debug directory entry 0 (CODEVIEW) data: Age",
        0x458: "debug directory entry 0 (CODEVIEW) data: PdbFileName",
        0x485: "debug directory entry 1 (REPRO) data +0x5", 0x5F0: "section .rdata +0x1f0",
        0x700: "past every section's stored bytes"})
    narrow = pe_with_debug(0x11111111, guid, pe32=True)
    expect("a PE32 image's optional header is read by its own layout, a PE32+ one's by its own",
           pe_field_at(narrow, opt + 24) == "optional header: BaseOfData"
           and pe_field_at(one, opt + 24) == "optional header: ImageBase"
           and pe_field_at(narrow, opt + 96 + 52) == "optional header: DataDirectory[Debug].Size")
    expect("bytes that are no PE image are named so", pe_field_at(b"MZ", 0) == "no PE image")
    expect("the first differing byte: none for the same bytes, the shorter one's length for a start of the other",
           first_difference(b"abc", b"abc") is None and first_difference(b"abc", b"abd") == 2
           and first_difference(b"ab", b"abc") == 2
           and first_difference(bytes(200000), bytes(150001) + b"\1" + bytes(49998)) == 150001)
    expect("two links of one commit that differ in their time stamp are named by the COFF header's field first",
           difference_findings("wz.dll", one, other)
           == [f"wz.dll: the bytes differ first at offset 0x88 (COFF header: TimeDateStamp), {len(one)} and {len(other)} bytes"])
    same_stamp = pe_with_debug(0x11111111, bytes(range(1, 17)))
    expect("two links that differ in their symbols' identity alone are named by the CodeView record's GUID",
           difference_findings("wz.dll", one, same_stamp)[0].startswith(
               "wz.dll: the bytes differ first at offset 0x444 (debug directory entry 0 (CODEVIEW) data: Guid)"))
    expect("the same bytes are no finding", difference_findings("wz.dll", one, bytes(one)) == [])
    expect("a PDB's difference is named by its MSF block",
           field_at(MSF_MAGIC + (4096).to_bytes(4, "little") + bytes(10000), 5000) == "MSF block 1 +0x388 of a PDB")

    with tempfile.TemporaryDirectory() as tmp:
        stage = pathlib.Path(tmp) / "pkg"
        (stage / "bin").mkdir(parents=True)
        (stage / "a.txt").write_text("a\n", encoding="utf-8")
        (stage / "bin" / "wz.dll").write_bytes(one)
        zips = pathlib.Path(tmp) / "zips"
        zips.mkdir()

        def zipped(name: str, epoch: int = 1700000000) -> bytes:
            write_zip(stage, zips / name, epoch)
            return (zips / name).read_bytes()

        first = zipped("1.zip")
        expect("a zip of one tree written twice is the same bytes, and no finding", zipped("2.zip") == first
               and difference_findings("p.zip", first, zipped("2.zip")) == [])
        timed = difference_findings("p.zip", first, zipped("3.zip", 1800000000))
        expect(f"zips of two times are named by the first entry's local header time ({timed})",
               len(timed) == 1 and "(local header of pkg/a.txt: last modified time)" in timed[0])
        central = int.from_bytes(first[-6:-2], "little")
        expect("a zip's central directory and end record are named by their fields",
               zip_field_at(first, central + 38) == "central directory header of pkg/a.txt: external attributes"
               and zip_field_at(first, len(first) - 2) == "end of central directory: comment length"
               and zip_field_at(first, 31) == "local header of pkg/a.txt: name or extra"
               and zip_field_at(b"PK\3\4", 0) == "no zip")
        (stage / "bin" / "wz.dll").write_bytes(other)
        moved = difference_findings("p.zip", first, zipped("4.zip"))
        expect(f"zips whose DLL differs name the entry's header and the DLL's own first field ({moved})",
               len(moved) == 2 and "(local header of pkg/bin/wz.dll: CRC-32)" in moved[0]
               and moved[1].startswith("p.zip!pkg/bin/wz.dll: the bytes differ first at offset 0x88 "
                                       "(COFF header: TimeDateStamp)"))
        expect("two zips' files differ as their bytes do", compare_builds(zips / "1.zip", zips / "4.zip")
               == [finding.replace("p.zip", "1.zip") for finding in moved])
        (stage / "extra.txt").write_text("x", encoding="utf-8")
        with_extra = zipped("5.zip")
        expect("the same tree zipped twice holds nothing apart",
               difference_findings("p.zip", with_extra, zipped("6.zip")) == [])
        (stage / "extra.txt").unlink()
        extra = difference_findings("p.zip", zipped("7.zip"), with_extra)
        expect(f"an entry in one zip only is named ({extra})", "p.zip!pkg/extra.txt: in the second build only" in extra)

        builds = [pathlib.Path(tmp) / side for side in ("a", "b")]
        for side, dll in zip(builds, (one, other)):
            (side / "sub").mkdir(parents=True)
            (side / "sub" / "y.txt").write_text("1", encoding="utf-8")
            (side / "x.dll").write_bytes(dll)
        (builds[1] / "z.txt").write_text("z", encoding="utf-8")
        found = compare_builds(*builds)
        expect(f"two builds' directories: each differing file and each file of one only ({found})",
               len(found) == 2 and found[0].startswith("x.dll: the bytes differ first at offset 0x88")
               and found[1] == f"z.txt: under {builds[1]} only")
        expect("a directory held to itself, and a file to itself, are no finding",
               compare_builds(builds[0], builds[0]) == [] and compare_builds(builds[0] / "x.dll", builds[0] / "x.dll") == [])
        # Red where the two builds' symbols are held to compare them. The files have holes and take no disk.
        size, pdbs = 64 << 20, [side / "w.pdb" for side in builds]
        for last, pdb in enumerate(pdbs):
            with pdb.open("wb") as file:
                file.write(MSF_MAGIC + (4096).to_bytes(4, "little"))
                file.seek(size - 1)
                file.write(bytes([last]))
        tracemalloc.start()
        large = file_difference_findings("w.pdb", *pdbs)
        peak = tracemalloc.get_traced_memory()[1]
        tracemalloc.stop()
        expect(f"symbols of {size >> 20} MiB that differ in their last byte are named by its block, with "
               f"{peak >> 10} KiB held at the most ({large})",
               large == [f"w.pdb: the bytes differ first at offset {size - 1:#x} (MSF block {size // 4096 - 1} +0xfff "
                         f"of a PDB), {size} and {size} bytes"] and peak < size // 16)
        (builds[0] / "none").write_bytes(b"")
        expect("a file of no bytes is compared, with itself and with another",
               compare_builds(builds[0] / "none", builds[0] / "none") == []
               and compare_builds(builds[0] / "none", builds[1] / "z.txt")
               == ["none: the bytes differ first at offset 0x0 (bytes of no known layout), 0 and 1 bytes"])
        try:
            compare_builds(builds[0], builds[0] / "x.dll")
            expect("a directory and a file are refused", False)
        except Refusal:
            pass

    stable = StableLink(pathlib.Path("/t/wz-stable-link/release/wz-stable-link"), pathlib.Path("/t/r.args"))
    expect("the link through the program names it as the target's linker, and the argument file in its environment",
           stable.config("x86_64-pc-windows-msvc")
           == "target.x86_64-pc-windows-msvc.linker = '/t/wz-stable-link/release/wz-stable-link'"
           and stable.env() == {LINK_ROOTS_ENV: "/t/r.args"})
    for bad, target in ((StableLink(pathlib.Path("/t/o'k/wz-stable-link"), pathlib.Path("/t/r.args")), "x86_64-pc-windows-msvc"),
                        (stable, "x86_64 pc")):
        try:
            bad.config(target)
            expect(f"a linker path with a quote, or a target of another shape, is refused ({target})", False)
        except Refusal:
            pass
    expect("the program is built for the host, held to the lock, in a target directory of its own",
           stable_link_command(pathlib.Path("/t")) == [
               "cargo", "build", "--manifest-path", str(ROOT / "Cargo.toml"), "-p", "wz-cdylib-build", "--bin",
               "wz-stable-link", "--release", "--locked", "--target-dir", str(pathlib.Path("/t") / "wz-stable-link"),
               "--message-format=json-render-diagnostics"]
           and stable_link_program(pathlib.Path("/t"), True).name == "wz-stable-link.exe"
           and stable_link_program(pathlib.Path("/t"), False) == pathlib.Path("/t/wz-stable-link/release/wz-stable-link"))
    pinned = {"path": "C:/VS/18", "version": "18.0.1", "toolset": MSVC_TOOLSET}
    said_by_cl = "Microsoft (R) C/C++ Optimizing Compiler Version 19.52.37032 for x64"
    expect("the C compiler a package's input digest states is the pinned installation's toolset, the version "
           "its cl states and the first line its cmake printed, none where there is none",
           c_compiler_identity([pinned, {**pinned, "toolset": "14.0.1"}],
                               f"cmake version {CMAKE_VERSION}\n\nmore\n", said_by_cl)
           == {"msvc": f"MSVC {MSVC_TOOLSET}", CL_TOOL: said_by_cl, "cmake": f"cmake version {CMAKE_VERSION}"}
           and c_compiler_identity([{**pinned, "toolset": "14.0.1"}], None, said_by_cl)
           == {"msvc": "none", CL_TOOL: "none", "cmake": "none"})
    expect("cl's version line is read out of what its batch printed, and a batch that printed none has none",
           stated_banner(f"\r\n{said_by_cl}\r\nCopyright (C) Microsoft Corporation.\r\n\r\nusage: cl\r\n")
           == said_by_cl and stated_banner("'cl' is not recognized\r\n") is None)
    banner_script = cl_banner_script(pathlib.Path("C:/VS"), "x86")
    expect("cl is asked for that line in English, by the environment the width's C is compiled in",
           banner_script.index("set VSLANG=1033\r\n") < banner_script.index("vcvarsall.bat")
           and vcvars_line(pathlib.Path("C:/VS"), "x86") in banner_script and banner_script.endswith("\r\ncl\r\n"))
    one_compiler(said_by_cl, f"{said_by_cl}; cmake version {CMAKE_VERSION}; linker LLD 1")
    try:
        one_compiler(said_by_cl.replace("37032", "37029"), f"{said_by_cl}; cmake version {CMAKE_VERSION}")
        expect("two sides of two builds of the compiler are refused", False)
    except Refusal as err:
        expect(f"two sides of two builds of the compiler are refused, naming both ({err})",
               "37029" in str(err) and "37032" in str(err))
    with tempfile.TemporaryDirectory() as tmp:
        zipped = pathlib.Path(tmp) / "p.zip"
        body = {"files": {}, "trees": {}, "listed": {}, "env": {}, "commands": [], "tools": {CL_TOOL: said_by_cl}}
        kept_record = zipped.parent / INPUTS_DIR / f"p{INPUTS_SUFFIX}"

        def compiler_of(held: dict | None, manifest: dict) -> str:
            shutil.rmtree(kept_record.parent, ignore_errors=True)
            if held is not None:
                kept_record.parent.mkdir()
                kept_record.write_text(render_json(held), encoding="utf-8")
            try:
                return package_compiler(zipped, manifest)
            except Refusal as err:
                return f"refused: {err}"

        named = {"name": "p", "input_digest": build_inputs.digest_of(body)}
        old = {**body, "tools": {"msvc": f"MSVC {MSVC_TOOLSET}"}}
        expect("a package's compiler is the one the record of its build states",
               compiler_of(body, named) == said_by_cl)
        expect("a package without its record is refused", "no record of its build" in compiler_of(None, named))
        expect("another package's record, and a file that is none, are refused",
               all("is not the record" in compiler_of(held, {**named, "input_digest": digest})
                   for held, digest in ((body, "sha256:" + "0" * 64), ({}, None))))
        expect("a record that states a toolset's name and no version of its cl is refused",
               "states no version" in compiler_of(old, {**named, "input_digest": build_inputs.digest_of(old)}))
    with tempfile.TemporaryDirectory() as tmp:
        place = pathlib.Path(tmp).resolve() / "w"
        # The library as cargo 1.100 leaves it: linked in its unit's directory beside rustc's dep-info,
        # which names it, and copied up into the profile's directory, which the report names.
        built = place / "target" / "release" / "build" / "l" / "0123456789abcdef" / "out"
        built.mkdir(parents=True)
        (place / "src").mkdir()
        (place / "src" / "lib.rs").write_text("// l\n", encoding="utf-8")
        (built / "l.dll").write_bytes(b"MZ")
        (built / "l.d").write_text(f"{built / 'l.d'}: src/lib.rs\n\n{built / 'l.dll'}: src/lib.rs\n\nsrc/lib.rs:\n\n"
                                   "# env-dep:WZ_LIMIT_X=3\n", encoding="utf-8")
        os.link(built / "l.dll", place / "target" / "release" / "l.dll")
        unit = json.dumps({"reason": "compiler-artifact", "package_id": "l",
                           "target": {"name": "l", "kind": ["cdylib"]}, "manifest_path": str(place / "Cargo.toml"),
                           "filenames": [str(place / "target" / "release" / "l.dll")]})
        made = build_inputs.CargoRun(unit, ("cargo",), str(place), {}, str(place))
        roots = build_inputs.Roots.of([("checkout", str(place)), ("target", str(place / "target"))])
        held = input_record([made], roots, build_inputs.Reads(), {"RUSTFLAGS": "-C x", "WZ_JOBS": "2"},
                            {"rustc": "r"})
        expect("a package's input record holds what its cargo commands read, the settings that reach the code "
               "and its tools, and no variable that only says how the run is made",
               "checkout/src/lib.rs" in held["files"] and held["env"] == {"WZ_LIMIT_X": "3", "RUSTFLAGS": "-C x"}
               and held["tools"] == {"rustc": "r"} and INPUT_DIGEST_RE.match(held["digest"]) is not None)
        (built / "l.d").unlink()
        try:
            input_record([made], roots, build_inputs.Reads(), {}, {})
            expect("a build whose unit no dep-info names a file of is refused its record", False)
        except Refusal as err:
            expect("a build whose unit no dep-info names a file of is refused its record", "dep-info" in str(err))
    def artifact(name: str, kind: str, src: str | None) -> str:
        return json.dumps({"reason": "compiler-artifact", "filenames": [f"/t/release/{name}.dll"],
                           "target": {"name": name, "kind": [kind], **({"src_path": src} if src else {})}})

    report = "\n".join(("not json", artifact("wz", "cdylib", "/w/src/lib.rs"), artifact("wz", "cdylib", "/w/src/lib.rs"),
                        artifact("wz", "rlib", "/w/src/other.rs"), artifact("dep", "cdylib", "/d/lib.rs")))
    expect("the sources of a link are its library target's, each once, another target's and kind's apart",
           cargo_link_sources(report, "wz") == [pathlib.Path("/w/src/lib.rs")]
           and cargo_link_sources(artifact("wz", "cdylib", None), "wz") == [] and cargo_link_sources(report, "x") == [])

    with tempfile.TemporaryDirectory() as tmp:
        source = pathlib.Path(tmp) / "src" / "lib.rs"
        source.parent.mkdir()
        source.write_text("// the library\n", encoding="utf-8")
        held = pathlib.Path(tmp) / "held.dll"
        held.write_bytes(b"held")
        os.utime(source, ns=(10**12, 10**12))
        os.utime(held, ns=(2 * 10**12, 2 * 10**12))
        reported = artifact("wz", "cdylib", str(source))
        given: list[pathlib.Path] = []

        def cargo(directory: pathlib.Path) -> str:
            """A link as cargo answers it: from the link it holds, writing nothing, until a source of it
            is newer than that link."""
            given.append(directory)
            if source.stat().st_mtime_ns > held.stat().st_mtime_ns:
                held.write_bytes(b"linked")
                (directory / FIRST_LINK_MAP).write_text("map", encoding="utf-8")
            return reported

        kept = pathlib.Path(tmp) / "kept"
        _, place = linked_with(cargo, (FIRST_LINK_MAP,), lambda _: "key", kept,
                               lambda made: cargo_link_sources(made, "wz"))
        expect("a link cargo answers from the link it holds, no copy kept, is asked again in the same directory once "
               "its source is newer, so the link names no other directory and its source keeps its bytes",
               given == [kept / "link", kept / "link"] and (place / FIRST_LINK_MAP).read_text(encoding="utf-8") == "map"
               and held.read_bytes() == b"linked" and source.read_text(encoding="utf-8") == "// the library\n")
        given.clear()
        shutil.rmtree(kept)
        try:
            linked_with(lambda directory: given.append(directory) or reported, (FIRST_LINK_MAP,), lambda _: "key",
                        kept, lambda made: cargo_link_sources(made, "wz"))
            expect("a link that writes its files neither time is refused", False)
        except Refusal as err:
            expect(f"a link that writes its files neither time is refused ({err})",
                   f"wrote no {FIRST_LINK_MAP}" in str(err) and given == [kept / "link", kept / "link"])


def linked_twice_cases(expect: Callable[[str, bool], None]) -> None:
    """`linked_with` over cargo itself, on a library of one function: the order in which a package is
    built twice in one target directory. The map is the one this host's linker writes."""
    with tempfile.TemporaryDirectory() as tmp:
        crate = pathlib.Path(tmp) / "twice"
        (crate / "src").mkdir(parents=True)
        (crate / "Cargo.toml").write_text(
            '[package]\nname = "twice"\nversion = "0.0.0"\nedition = "2021"\n\n[lib]\ncrate-type = ["cdylib"]\n\n'
            '[features]\nmore = []\n\n[profile.dev]\npanic = "abort"\n\n[workspace]\n', encoding="utf-8")
        (crate / "src" / "lib.rs").write_text(
            '#![no_std]\n#[panic_handler]\nfn panic(_: &core::panic::PanicInfo<\'_>) -> ! {\n    loop {}\n}\n'
            '#[no_mangle]\npub extern "C" fn twice_one() -> i32 {\n    1\n}\n'
            '#[cfg(feature = "more")]\n#[no_mangle]\npub extern "C" fn twice_more() -> i32 {\n    2\n}\n',
            encoding="utf-8")
        kept = pathlib.Path(tmp) / "kept"
        env = {key: value for key, value in os.environ.items()
               if key not in ("CARGO_TARGET_DIR", "CARGO_BUILD_TARGET", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")}

        def built(*features: str) -> tuple[bool, str]:
            """Whether cargo answered from a link it held, and the map of the link it answered with."""
            fresh: list[bool] = []

            def link(directory: pathlib.Path) -> str:
                report = run(["cargo", "rustc", "--quiet", "--offline", "--manifest-path", str(crate / "Cargo.toml"),
                              "--target-dir", str(crate / "target"), "--message-format", "json-render-diagnostics",
                              *(("--features", ",".join(features)) if features else ()), "--",
                              "-C", f"link-arg=-Wl,-Map={directory / FIRST_LINK_MAP}"], ROOT, env)
                fresh.append(next(row["fresh"] for row in map(json.loads, report.splitlines())
                                  if row["reason"] == "compiler-artifact"))
                return report

            def key(report: str) -> str:
                file = next(path for path in artifact_files(report, "twice") if path.endswith(".so"))
                return hashlib.sha256(pathlib.Path(file).read_bytes()).hexdigest()

            _, place = linked_with(link, (FIRST_LINK_MAP,), key, kept,
                                   lambda report: cargo_link_sources(report, "twice"))
            return fresh[0], (place / FIRST_LINK_MAP).read_text(encoding="utf-8", errors="replace")

        first = built()
        expect("a link cargo makes has its map", not first[0] and "twice_one" in first[1])
        expect("the same build again, which cargo answers without linking, has the map of the link it holds",
               built() == (True, first[1]))
        more = built("more")
        expect("another feature list's link has its own map", "twice_more" in more[1])
        expect("the first build again, after another wrote its map in the same place, has its own map and not the "
               "other's", built()[1] == first[1])
        shutil.rmtree(kept)
        fresh, again = built()
        expect("a build whose map was taken away is linked again for it, cargo holding the link or not",
               fresh and "twice_one" in again and "twice_more" not in again)


def selftest_notes(directory: pathlib.Path) -> pathlib.Path:
    """`directory`, with notes a package's maker could give (`NOTES_OPTION`) written in it for the
    selftest: usage notes with a passage of each threading arm and each mark the packager writes
    (`LICENCE_MARKS`, `DLL_MARK`, `CONFIG_ROWS_MARK`), and the written part of the release notes
    with each part a build writes marked once (`BUILD_PARTS`). Their tags state a licence and a
    copyright that are no package's, which a package's replace."""
    tags = ("<!--\nSPDX-License-Identifier: LicenseRef-core\nSPDX-FileCopyrightText: Copyright (c) the core\n"
            "-->\n\n")
    files_mark, spdx_mark, name_mark = LICENCE_MARKS
    usage = (f"{tags}# A library for Windows\n\n"
             f"This package holds `{DLL_MARK}`, a library, and the headers a program compiles against.\n\n"
             "<!-- arm: multi-threaded -->\nA session is stepped by its read task.\n<!-- arm: end -->\n"
             "<!-- arm: single-threaded -->\nThe program steps every session itself.\n<!-- arm: end -->\n\n"
             "| Path | What it is |\n|---|---|\n"
             f"| `release/bin/{DLL_MARK}` | the library |\n"
             f"| `release/lib/{LIBRARY}.lib` | its import library |\n"
             f"| `include/{DEFAULT_EXT_HEADER}` | the declarations of the library's own functions |\n"
             "| `examples/` | programs that use the library |\n"
             f"{CONFIG_ROWS_MARK}"
             f"| `{RELEASE_NOTES_FILE}` | the facts of this build |\n"
             f"| {files_mark} | the licence of the library |\n\n"
             f"{name_mark} is under `{spdx_mark}`: {files_mark}.\n")
    written = (f"{tags}# Notes: a library for Windows\n\n## What it carries\n\n"
               "- The library for one width of Windows and its import library.\n"
               "<!-- build: carries -->\n"
               f"- The usage notes, `{USAGE_NOTES_FILE}`, and the licence of the library.\n"
               "<!-- build: examples -->\n\n## How it was checked\n\n"
               f"Every file was held to `{MANIFEST}`.\n<!-- build: checked -->\n\n"
               "## Known limits\n\n<!-- build: limits -->\n- The library is not code-signed.\n")
    directory.mkdir(parents=True, exist_ok=True)
    (directory / USAGE_NOTES_FILE).write_text(usage, encoding="utf-8")
    (directory / RELEASE_NOTES_FILE).write_text(written, encoding="utf-8")
    return directory


def parsed_parts(source: str) -> Iterator[tuple[int, ast.Module]]:
    """The Python text `source` as trees of a function or a class at a time, with what stands between it and
    the next, each after the line it starts at: the one tree of this script takes 80 MB, and a reader of
    it needs none past the next. A part ends before a line that opens a function or a class at the
    margin, where what was read so far is whole: a string that holds such a line is not, nor a decorator."""
    lines = source.split("\n")
    first = 0
    for at, line in enumerate(lines):
        if at > first and line.startswith(("def ", "class ", "@")):
            try:
                tree = ast.parse("\n".join(lines[first:at]))
            except SyntaxError:
                continue
            yield first + 1, tree
            del tree
            first = at
    yield first + 1, ast.parse("\n".join(lines[first:]))


def undecoded_pipes(source: str) -> list[int]:
    """The lines of the Python text `source` that read a pipe as text and state no encoding: such a
    pipe is decoded with the host's code page, which on a Windows runner is not the UTF-8 the tools
    write."""
    return [first + node.lineno - 1 for first, tree in parsed_parts(source) for node in ast.walk(tree)
            if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
            and node.func.attr in ("run", "check_output", "Popen")
            and any(k.arg in ("text", "universal_newlines") for k in node.keywords)
            and not any(k.arg == "encoding" for k in node.keywords)]


def selftest() -> int:
    failures: list[str] = []
    # An arm below resolves the build of its own fragments once, so the builds a tool keeps for the next
    # ask of the same are ones no arm asks for again. One let go refers to itself, so the collector alone
    # frees it, which it does once a quarter of what it watches is new: not of the modules' own as well.
    wz_config.RESOLVED_KEPT = 1
    gc.freeze()

    def expect(label: str, condition: bool) -> None:
        if not condition:
            failures.append(label)

    expect("a pipe read as text with no encoding is found by its line, and one with an encoding, or of bytes, is not",
           undecoded_pipes("import subprocess as s\ns.run(['a'], text=True)\ns.run(['a'])\n"
                           "s.run(['a'], text=True, encoding='utf-8')\n") == [2])
    # Red where a line at the margin of a string, or a decorator, is taken for the start of a part.
    in_parts = ("import subprocess as s\nA = '''\ndef a(\n'''\n@s.x\ndef b():\n    s.run(['a'], text=True)\n\n\n"
                "async def c():\n    pass\nclass D:\n    s.run(['a'], text=True)\ns.run(['a'], text=True)\n")
    expect("a source is read part by part at its own lines, whatever a string of it holds",
           [first for first, _ in parsed_parts(in_parts)] == [1, 5, 12]
           and sorted(undecoded_pipes(in_parts)) == [7, 13, 14])
    undecoded = undecoded_pipes(pathlib.Path(__file__).read_text(encoding="utf-8"))
    expect(f"every pipe this script reads as text states its encoding (lines {undecoded})", not undecoded)
    expect("a limit and a policy in the environment are named, nothing else is",
           stated_in_environment({"WZ_LIMIT_A": "1", "WZ_POLICY_B": "on", "WZ_ARTIFACT_ROOT": "/x", "PATH": "p"})
           == ["WZ_LIMIT_A", "WZ_POLICY_B"])
    expect("an empty environment states nothing", stated_in_environment({}) == [])
    expect("the site lines of a no-heap run are read in their order, and no other line is",
           site_lines("no-heap: put allocs=1\nno-heap-site: put #0 size=48\nput: 1 check(s)\n"
                      "no-heap-site: put #0   wz.dll+0x10\n")
           == ["no-heap-site: put #0 size=48", "no-heap-site: put #0   wz.dll+0x10"])
    expect("a run that asked for no site has no site line", site_lines("no-heap: put allocs=0\n") == [])
    with tempfile.TemporaryDirectory() as tmp:
        summary = pathlib.Path(tmp) / "summary.md"
        held = os.environ.get("GITHUB_STEP_SUMMARY")
        os.environ["GITHUB_STEP_SUMMARY"] = str(summary)
        try:
            summarize(["no-heap-site: put #0 size=48", "no-heap-site: put #0   wz.dll+0x10"])
            summarize([])
        finally:
            if held is None:
                os.environ.pop("GITHUB_STEP_SUMMARY", None)
            else:
                os.environ["GITHUB_STEP_SUMMARY"] = held
        expect("the summary takes each line it is handed, one a line, and nothing for none",
               summary.read_text(encoding="utf-8")
               == "no-heap-site: put #0 size=48\nno-heap-site: put #0   wz.dll+0x10\n")
    # The licence a package's maker gives it, which every check of what a package carries reads.
    licensing = Licensing((pathlib.Path("/p/LICENSE"), pathlib.Path("/p/NOTICE.txt")), "Pinned Pico",
                          "LicenseRef-pinned OR MIT", "Copyright (c) 2026 a maker")
    # The notes a package's maker gives (`NOTES_OPTION`), which the checks of the notes below read.
    notes_scratch = tempfile.TemporaryDirectory()
    maker_notes = selftest_notes(pathlib.Path(notes_scratch.name))

    # Every build statement a check below reads is one `wz_config.conformance_statement` writes from
    # the declaration this tree carries, so no fixture states a shape a package's statement has not.
    statement_decl = wz_config.load_decl()

    def built_statement(features: list[str], limits: dict[str, int] | None = None,
                        policies: dict[str, str] | None = None) -> dict:
        unknown = sorted(set(limits or {}) - {lim["id"] for lim in statement_decl["limits"]}
                         | set(policies or {}) - {pol["id"] for pol in statement_decl["policies"]})
        if unknown:
            raise ValueError(f"no limit or policy of the declaration is named {', '.join(unknown)}")
        return wz_config.conformance_statement(
            statement_decl, "pico", features,
            {**{lim["id"]: lim["default"] for lim in statement_decl["limits"]}, **(limits or {})},
            {**{pol["id"]: pol["default"] for pol in statement_decl["policies"]}, **(policies or {})},
            {"kind": "test"})

    def thread_rows(supported: list[object]) -> dict:
        """A statement of this tree's shape whose multi-thread row is stated once per item."""
        base = built_statement([])
        return {**base, "capabilities": [c for c in base["capabilities"] if c["id"] != THREAD_SWITCH]
                + [{"id": THREAD_SWITCH, "supported": s} for s in supported]}

    expect("a pico statement states the threading arm as its multi-thread capability and no layout "
           "switch, and the arm is read from that row",
           built_statement([THREAD_SWITCH])["arm"] == [] and built_statement([])["arm"] == []
           and statement_multi_threaded(built_statement(["query", THREAD_SWITCH])) is True
           and statement_multi_threaded(built_statement(["query"])) is False)
    for statement, word in ((thread_rows([]), "0 times, not once"), (thread_rows([True, True]), "2 times, not once"),
                            (thread_rows(["yes"]), "not true or false"), ({}, "0 times, not once"),
                            ({**thread_rows([]), "arm": [{"id": THREAD_SWITCH, "on": True}]}, "0 times, not once")):
        try:
            statement_multi_threaded(statement)
            expect(f"a statement whose multi-thread row is not one true or false is refused ({word})", False)
        except Refusal as err:
            expect(f"the refusal of a statement's multi-thread row says so ({word}: {err})", word in str(err))
    digest_of = {"features": ["b", "a"], "env": {"WZ_LIMIT_A": "3"}}
    expect("a build's digest is of its features as a set, its environment and its standard library",
           build_digest(digest_of) == build_digest({"features": ["a", "b", "a"], "env": {"WZ_LIMIT_A": "3"}})
           and build_digest(digest_of) != build_digest({**digest_of, "features": ["a", "b", "c"]})
           and build_digest(digest_of) != build_digest({**digest_of, "env": {}})
           and build_digest(digest_of) != build_digest(digest_of, "std"))
    expect("env lines read as a mapping", parse_env_lines(["WZ_LIMIT_A=3", "WZ_POLICY_B=x=y"])
           == {"WZ_LIMIT_A": "3", "WZ_POLICY_B": "x=y"})
    expect("a git reading turns long paths on, before the repository it reads",
           git_command("status", "--porcelain")
           == ["git", "-c", "core.longpaths=true", "-C", str(ROOT), "status", "--porcelain"])
    spelled_apart = pathlib.Path(__file__).read_text(encoding="utf-8").count('"git", ' + '"-C"')
    expect("no git command of the packager is spelled apart from git_command", spelled_apart == 0)
    source_selftest(expect)
    try:
        parse_env_lines(["no-equals"])
        expect("a line with no `=` is refused", False)
    except Refusal:
        pass
    expect("the name carries version, profile, host, width and ten digits of the commit",
           package_name("0.1.0", "host-peer-ext-admin", "x64", "0123456789abcdef")
           == "wz-capi-pico-0.1.0-host-peer-ext-admin-windows-x64-nostd-0123456789")
    expect("the two widths make two names",
           package_name("0.1.0", "host-peer-ext-admin", "x86", "0123456789abcdef")
           == "wz-capi-pico-0.1.0-host-peer-ext-admin-windows-x86-nostd-0123456789")
    expect("each width is built for its own target and compiled against with its own compiler",
           ARCHES == {"x64": ("x86_64-pc-windows-msvc", "x64"), "x86": ("i686-pc-windows-msvc", "x86")})
    expect("a manifest's target names its width",
           arch_of_target("x86_64-pc-windows-msvc") == "x64" and arch_of_target("i686-pc-windows-msvc") == "x86")
    try:
        arch_of_target("aarch64-pc-windows-msvc")
        expect("a target no package is made for is refused", False)
    except Refusal:
        pass
    script = cl_script(pathlib.Path("C:/VS"), "x86", pathlib.Path("C:/w"), "/c a.c")
    expect("the compiler of the x86 width is set up by vcvarsall with its argument, of the pinned toolset",
           f'\\VC\\Auxiliary\\Build\\vcvarsall.bat" x86 -vcvars_ver={MSVC_TOOLSET} > nul\r\n' in script
           and script.endswith("cl /nologo /std:c11 /DZENOH_WINDOWS /c a.c\r\n"))
    script = cl_script(pathlib.Path("C:/VS"), "x64", pathlib.Path("C:/w"), "/c a.cpp", "/std:c++14")
    expect("a source of another language is compiled in its standard alone, never beside C11's",
           script.endswith("cl /nologo /std:c++14 /DZENOH_WINDOWS /c a.cpp\r\n") and C_STD not in script)
    pinned_cmake = f"cmake version {CMAKE_VERSION}\n\nCMake suite maintained and supported by Kitware.\n"
    vs22 = {"path": pathlib.Path("C:/VS22"), "version": "17.14.36717.8", "toolset": "14.44.35207"}
    vs26 = {"path": pathlib.Path("C:/BT26"), "version": "18.0.11205.157", "toolset": MSVC_TOOLSET}
    expect("the installation whose default toolset is the pin is the one built with, whatever is installed "
           "beside it and in whatever order vswhere lists them",
           pinned_instance([vs22, vs26]) is vs26 and pinned_instance([vs26, vs22]) is vs26)
    expect("of two installations whose default is the pin, the newer is built with",
           pinned_instance([vs26, {**vs26, "version": "18.1.0.1"}])["version"] == "18.1.0.1")
    expect("cc is held to the pinned installation by the full toolset it states, and to none where none is",
           toolset_env([vs22, vs26]) == {"VCToolsVersion": MSVC_TOOLSET} and toolset_env([vs22]) == {})
    pin_build = MSVC_TOOLSET.rsplit(".", 1)
    serviced = {**vs26, "toolset": f"{pin_build[0]}.{int(pin_build[1]) + 4}"}
    expect("an installation of another build of the pin's minor version is not the pin",
           pinned_instance([serviced]) is None and len(toolchain_findings([serviced], pinned_cmake)) == 1)
    one_build, other_build = "19.52.37029", "19.52.37032"

    def read_with(compiler: str, cmake: str) -> dict:
        return {"ratio_at_most": 1.5, "reading": {ceiling.COMMIT: "c" * 40, "toolchain": (
            f"Microsoft (R) C/C++ Optimizing Compiler Version {compiler} for x64; cmake version {cmake}; "
            "generator Visual Studio 18 2026 x64; linker LLD 22.1.6")}}

    on_pin = read_with(one_build, CMAKE_VERSION)
    case, other_case = "pico-api-windows-x64", "pico-api-windows-x86"
    expect("a row of the lane read on the pinned CMake is no finding, by whatever compiler, nor is an "
           "unfilled row or a case of another lane",
           off_pin_findings({case: on_pin, other_case: {**read_with(other_build, CMAKE_VERSION),
                                                        ceiling.OTHERS: [on_pin["reading"]]},
                             "pico-release-windows-x64": {"target": "ratchet", "ratio_at_most": None},
                             "not-a-windows-case": read_with("19.44.35216", "4.2.1")}) == [])
    off = {case: {**on_pin, ceiling.OTHERS: [read_with(other_build, "4.2.0")["reading"]]},
           other_case: read_with(one_build, "4.2.1"),
           "pico-api-windows-x64-with-scout-rx-verdicts": {"ratio_at_most": 1.5, "reading": {
               "toolchain": on_pin["reading"]["toolchain"]}},
           "pico-api-windows-x64-with-udp-listen": {"ratio_at_most": 1.5, "reading": {"toolchain": "gcc 13"}},
           "pico-release-windows-x86": {"ratio_at_most": 1.5, "reading": {}}}
    found_off = off_pin_findings(off)
    expect("a row of the lane read with another CMake, its reading by another compiler among them, one that "
           "names no commit, a toolchain that is not MSVC's or none stated is a finding each, naming the "
           "case, what it was read with and the pin it misses",
           len(found_off) == 5
           and all(any(f.startswith(f"{c}: ") for f in found_off) for c in off)
           and any(other_build in f and "CMake is 4.2.0" in f for f in found_off)
           and any(one_build in f and "names no `commit`" in f for f in found_off)
           and any("CMake is 4.2.1" in f and CMAKE_VERSION in f for f in found_off)
           and any("no version of MSVC's cl" in f and "gcc 13" in f for f in found_off)
           and any("no stated toolchain" in f for f in found_off))
    expect("the committed table's rows of the lane are all read on the pinned CMake, each of a commit",
           off_pin_findings(ceiling.ceiling_rows(ceiling.load_ceiling())) == [])
    expect("a host whose newest installation's default is the pin and whose cmake is the pinned one is held "
           "to nothing, another installation beside it kept at its own default",
           toolchain_findings([vs22, vs26], pinned_cmake) == [])
    other_toolset = toolchain_findings([vs22], pinned_cmake)
    expect("a host where no installation's default is the pin is a finding naming each one's and the pin",
           len(other_toolset) == 1 and "14.44.35207" in other_toolset[0] and MSVC_TOOLSET in other_toolset[0])
    expect("a toolset whose version only begins with the pin's digits is not the pin",
           len(toolchain_findings([{**vs26, "toolset": f"{MSVC_TOOLSET}0.1"}], pinned_cmake)) == 1)
    expect("an installation that states no default toolset, and a host with none, are findings",
           len(toolchain_findings([{**vs26, "toolset": None}], pinned_cmake)) == 1
           and len(toolchain_findings([], pinned_cmake)) == 1)
    newer = toolchain_findings([vs26, {"path": pathlib.Path("C:/VS27"), "version": "19.0.1.1",
                                       "toolset": "14.60.1"}], pinned_cmake)
    expect("a newer major version installed beside the pinned one is a finding, its generator being the "
           "cmake crate's", len(newer) == 1 and "C:" in newer[0] and "19.0.1.1" in newer[0])
    other_cmake = toolchain_findings([vs26], "cmake version 4.5.0\n")
    expect("a cmake of another version is a finding naming it and how the pinned one is installed",
           len(other_cmake) == 1 and "'cmake version 4.5.0'" in other_cmake[0]
           and CMAKE_REQUIREMENTS in other_cmake[0])
    expect("no cmake at all is a finding",
           len(toolchain_findings([vs26], None)) == 1
           and "no cmake is found" in toolchain_findings([vs26], None)[0])
    expect("versions order by their numbers", version_key("18.0.11205.157") > version_key("17.14.36717.8")
           and version_key("18.10.1") > version_key("18.9.1"))
    requirements = [line for line in (ROOT / CMAKE_REQUIREMENTS).read_text(encoding="utf-8").splitlines()
                    if line.strip() and not line.startswith("#")]
    expect(f"{CMAKE_REQUIREMENTS} pins cmake at CMAKE_VERSION and every line of it carries a hash",
           requirements[0].startswith(f"cmake=={CMAKE_VERSION} ")
           and all("--hash=sha256:" in line for line in requirements[1:]) and len(requirements) >= 2)
    ps1 = (ROOT / "scripts/host-bench/windows/size_ceiling.ps1").read_text(encoding="utf-8")
    expect("size_ceiling.ps1 reads plans of this schema and holds its build to the toolset and the CMake "
           "the plan states, the toolset's default and vcvarsall's alike",
           f"$PlanSchema = '{SIZE_PLAN_SCHEMA}'" in ps1 and "$planDoc.msvc_toolset" in ps1
           and "msvc_compiler" not in ps1
           and "$planDoc.cmake_version" in ps1 and "-vcvars_ver=" in ps1
           and "Microsoft.VCToolsVersion.default.txt" in ps1 and "-all -products" in ps1
           and "-latest" not in ps1)
    plain = program_args(pathlib.Path("C:/p"), "release", pathlib.Path("C:/w/a.c"),
                         pathlib.Path("C:/w/release-a.exe"), ("lib_a", "lib_b"))
    expect("a program is compiled against the package's headers and every import library of its form",
           plain.startswith('/I"') and '"C:/p/release/lib/lib_a.lib" "C:/p/release/lib/lib_b.lib"' in plain.replace("\\", "/")
           and "/fsanitize" not in plain and "/link" not in plain)
    sanitized = program_args(pathlib.Path("C:/p"), "release", pathlib.Path("C:/w/a.c"),
                             pathlib.Path("C:/w/release-a.exe"), ("lib_a",), "address")
    expect("a sanitized program is compiled with the sanitizer and debug information, and linked last "
           "without incremental linking",
           sanitized.startswith("/fsanitize=address /Zi /Fd:") and sanitized.endswith("/link /INCREMENTAL:NO")
           and '"C:/p/release/lib/lib_a.lib"' in sanitized.replace("\\", "/"))
    configured = {name: program_args(pathlib.Path("C:/p"), "release", pathlib.Path("C:/w/a.c"),
                                     pathlib.Path(f"C:/w/{name}-a.exe"), ("lib_a",), switches=switches)
                  for name, switches in PROGRAM_CONFIGURATIONS}
    expect("a program is compiled in Visual Studio's Release and Debug configurations, the C runtime's DLL "
           "and its debug DLL, each against the import library of the one build a package carries",
           [name for name, _ in PROGRAM_CONFIGURATIONS] == ["release", "debug"]
           and configured["release"].startswith('/MD /O2 /I"') and configured["debug"].startswith('/MDd /Od /I"')
           and all('"C:/p/release/lib/lib_a.lib"' in args.replace("\\", "/") for args in configured.values()))
    examples = {name: program_args(pathlib.Path("C:/p"), "release", pathlib.Path("C:/w/a.c"),
                                   pathlib.Path(f"C:/w/{name}-a.exe"), ("lib_a",), switches=example_switches(switches))
                for name, switches in PROGRAM_CONFIGURATIONS}
    expect("an example is compiled in each configuration with every warning of level 4 an error, after "
           "the configuration's switches, as the strictest build does; the check program is not",
           examples["release"].startswith('/MD /O2 /W4 /WX /I"')
           and examples["debug"].startswith('/MDd /Od /W4 /WX /I"')
           and all("/W4" not in args and "/WX" not in args for args in configured.values()))
    sanitized_debug = program_args(pathlib.Path("C:/p"), "release", pathlib.Path("C:/w/a.c"),
                                   pathlib.Path("C:/w/debug-a.exe"), ("lib_a",), "address", "/MDd /Od")
    expect("a sanitized program keeps its configuration's switches after the sanitizer's",
           sanitized_debug.startswith("/fsanitize=address /Zi /Fd:") and ' /MDd /Od /I"' in sanitized_debug
           and sanitized_debug.endswith("/link /INCREMENTAL:NO"))
    expect("each width names the AddressSanitizer runtime DLL of its own architecture",
           set(ASAN_RUNTIME) == set(ARCHES) and ASAN_RUNTIME["x86"].endswith("-i386.dll")
           and ASAN_RUNTIME["x64"].endswith("-x86_64.dll"))
    expect("every sanitizer the packager takes has a name it reports runs under",
           set(SANITIZERS) == set(SANITIZER_NAMES))
    expect("a profile name is a word list, not a path",
           PROFILE_ID_RE.match("host-peer-ext-admin") is not None and PROFILE_ID_RE.match("../x") is None
           and PROFILE_ID_RE.match("a--b") is None)

    tree = "\n".join([
        "wz-capi-pico v0.1.0 (C:\\w\\crates\\wz-capi-pico)",
        "tokio v1.48.0 (C:\\w\\third-party\\tokio)",
        "cfg-if v1.0.0",
        "tokio-macros v2.5.0 (proc-macro)",
        "cfg-if v1.0.0 (*)",
        "",
        "[build-dependencies]",
    ])
    expect("the tree's packages are read with their versions, once each",
           parse_tree(tree) == {("wz-capi-pico", "0.1.0"), ("tokio", "1.48.0"), ("cfg-if", "1.0.0"),
                                ("tokio-macros", "2.5.0")})

    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp) / "checkout"
        reg = pathlib.Path(tmp) / "registry"

        def pkg(name: str, version: str, where: pathlib.Path, files: dict[str, str], **fields) -> dict:
            where.mkdir(parents=True)
            (where / "Cargo.toml").write_text(fields.get("manifest", ""), encoding="utf-8")
            for rel, body in files.items():
                (where / rel).parent.mkdir(parents=True, exist_ok=True)
                (where / rel).write_text(body, encoding="utf-8")
            return {"name": name, "version": version, "id": f"{name}@{version}",
                    "manifest_path": str(where / "Cargo.toml"), "source": fields.get("source"),
                    "license": fields.get("license"), "license_file": fields.get("license_file")}

        crates_io = CRATES_IO_SOURCES[0]
        packages = [
            pkg("ours", "0.1.0", root / "crates" / "ours", {"LICENSE": "x"}, license="LicenseRef-x"),
            pkg("dual", "1.2.3", reg / "dual-1.2.3", {"LICENSE-MIT": "m", "LICENSE-APACHE": "a", "README.md": "r",
                                                      "src/LICENSE": "nested"},
                source=crates_io, license="MIT OR Apache-2.0"),
            pkg("patched", "4.5.6", root / "third-party" / "patched", {"LICENSE": "l", PATCH_NOTE: "p"},
                license="MIT"),
            pkg("reuse", "0.0.1", reg / "reuse-0.0.1", {"LICENSES/MIT.txt": "m", "COPYRIGHT": "c"},
                source=crates_io, license="MIT"),
            pkg("filed", "2.0.0", reg / "filed-2.0.0", {"docs/TERMS.txt": "t"}, source=crates_io,
                license_file="docs/TERMS.txt"),
            pkg("bare", "3.0.0", reg / "bare-3.0.0", {}, source=crates_io, license="MIT"),
            pkg("nameless", "1.0.0", reg / "nameless-1.0.0", {"LICENSE": "?"}, source=crates_io),
            pkg("twice", "1.0.0", reg / "twice-a", {}, source=crates_io, license="MIT"),
            pkg("twice", "1.0.0", reg / "twice-b", {}, source="git+https://example.invalid/twice", license="MIT"),
        ]
        metadata = {"workspace_members": ["ours@0.1.0"], "packages": packages}
        good = {("ours", "0.1.0"), ("dual", "1.2.3"), ("patched", "4.5.6"), ("reuse", "0.0.1"),
                ("filed", "2.0.0"), ("bare", "3.0.0")}
        rows, problems = notice_rows(good, metadata, (root,))
        by = {row["name"]: row for row in rows}
        expect("a workspace package is the library itself and has no row", "ours" not in by)
        expect("the rows are every other package, in name order", [r["name"] for r in rows]
               == ["bare", "dual", "filed", "patched", "reuse"])
        expect("nothing is wrong with packages that each name a licence", problems == [])
        expect("a package's top-level licence files are its texts, a README and a nested file are not",
               [t.as_posix() for t in by["dual"]["texts"]] == ["LICENSE-APACHE", "LICENSE-MIT"])
        expect("a modified copy ships its patch note with its licence",
               [t.as_posix() for t in by["patched"]["texts"]] == ["LICENSE", PATCH_NOTE])
        expect("a patched copy in the checkout is named by its path in the checkout",
               by["patched"]["source"] == "path third-party/patched")
        expect("a registry package is from crates.io", by["dual"]["source"] == "crates.io")
        expect("a LICENSES directory is read whole",
               [t.as_posix() for t in by["reuse"]["texts"]] == ["COPYRIGHT", "LICENSES/MIT.txt"])
        expect("a license-file is a text, and the licence cell points at it",
               [t.as_posix() for t in by["filed"]["texts"]] == ["docs/TERMS.txt"]
               and by["filed"]["license"] == "see docs/TERMS.txt")
        expect("a package that ships no text has an empty list, not a refusal", by["bare"]["texts"] == [])
        _, problems = notice_rows({("nameless", "1.0.0")}, metadata, (root,))
        expect("a package that names no licence is refused by name",
               len(problems) == 1 and problems[0].startswith("nameless 1.0.0: names no licence"))
        _, problems = notice_rows({("twice", "1.0.0")}, metadata, (root,))
        expect("a name and version the manifest list has twice is refused", len(problems) == 1 and "2 package(s)" in problems[0])
        _, problems = notice_rows({("ghost", "9.9.9")}, metadata, (root,))
        expect("a package the graph names and the list lacks is refused", len(problems) == 1 and "0 package(s)" in problems[0])
        outside = pkg("outside", "1.0.0", pathlib.Path(tmp) / "elsewhere", {"LICENSE": "x"}, license="MIT")
        try:
            source_of(outside, (root,))
            expect("a path package outside the checkout is refused", False)
        except Refusal:
            pass
        # A pinning repository: its workspace beside the checkout it takes in as a submodule.
        pinning = pathlib.Path(tmp) / "pinning"
        core = pkg("core-part", "1.0.0", pinning / "external" / "core" / "crates" / "part", {}, license="MIT")
        own = pkg("own-part", "1.0.0", pinning / "dll" / "part", {}, license="MIT")
        roots = (pinning / "external" / "core", pinning / "dll")
        expect("a checkout's package beside a pinning workspace is named in the checkout",
               source_of(core, roots) == "path crates/part")
        expect("the pinning workspace's own package is named in the workspace",
               source_of(own, roots) == "path part")
        expect("the deepest tree that holds a package names it",
               source_of(core, (pinning, pinning / "external" / "core")) == "path crates/part")
        try:
            source_of(outside, roots)
            expect("a path package under neither tree is refused", False)
        except Refusal:
            pass

        notices = render_notices("p", "i686-pc-windows-msvc", rows, [],
                                 {"release": "rustc 1.0.0", "dir": "licenses/rust-std-1.0.0",
                                  "notice": "COPYRIGHT-library.html"},
                                 {"version": "1.0", "commit": "abc", "dir": "licenses/zenoh-pico"}, licensing)
        expect("the notices list each linked package with the place of its texts",
               "| dual | 1.2.3 | MIT OR Apache-2.0 | crates.io | `licenses/dual-1.2.3/LICENSE-APACHE`, "
               "`licenses/dual-1.2.3/LICENSE-MIT` |" in notices)
        expect("the notices name the target the graph was read for",
               "for `i686-pc-windows-msvc` (`cargo tree`)" in notices)
        expect("the notices name wz's header by the name the package carries it under",
               "except `include/zext.h`, `include/zext_spi.h` and `include/zext/`, are" in notices
               and "except `include/pinned_ext.h`, `include/zext_spi.h`" in render_notices(
                   "p", "i686-pc-windows-msvc", rows, [],
                   {"release": "rustc 1.0.0", "dir": "licenses/rust-std-1.0.0", "notice": "COPYRIGHT-library.html"},
                   {"version": "1.0", "commit": "abc", "dir": "licenses/zenoh-pico"}, licensing, ext_header="pinned_ext.h"))
        expect("a package with no text is listed under its own heading",
               "## Linked packages that ship no licence text (1)" in notices and "- bare 3.0.0: MIT" in notices)
        expect("the same rows give the same notices",
               notices == render_notices("p", "i686-pc-windows-msvc", rows, [],
                                         {"release": "rustc 1.0.0", "dir": "licenses/rust-std-1.0.0",
                                          "notice": "COPYRIGHT-library.html"},
                                         {"version": "1.0", "commit": "abc", "dir": "licenses/zenoh-pico"}, licensing))
        expect("the notices name no tree the library is built in, only its source",
               "a copy of a package carried in the library's source" in notices
               and "watching-zenoh tree" not in notices)
        expect("the notices name the library as its maker does, under the licence the package carries, and "
               "not the core",
               "is\nPinned Pico, under `LicenseRef-pinned OR MIT`: `LICENSE`, `NOTICE.txt`." in notices
               and "watching" not in notices.lower() and "LICENSE-COMMERCIAL" not in notices)
        core_crate = pkg("core-crate", "0.1.0", pinning / "external" / "core" / "crates" / "core-crate", {},
                         license="LicenseRef-core")
        published = pkg("core-crate", "0.2.0", reg / "core-crate-0.2.0", {}, source=crates_io, license="MIT")
        rows, problems = notice_rows({("core-crate", "0.1.0"), ("core-crate", "0.2.0")},
                                     {"workspace_members": [], "packages": [core_crate, published]}, roots,
                                     frozenset({("core-crate", "0.1.0"), ("core-crate", "0.2.0")}))
        expect("a crate of the core's own workspace that no registry gave has no row in a pinning "
               "repository's notices, and a published crate of the same name keeps its row",
               problems == [] and [(row["name"], row["version"]) for row in rows] == [("core-crate", "0.2.0")])
        expect("a pipe in a licence cell does not split the table", cell("A | B") == "A \\| B")
        core_root = pathlib.Path(tmp) / "core-tree"
        own = {"name": "own", "version": "0.1.0", "id": "own-id", "source": None,
               "manifest_path": str(core_root / "crates" / "own" / "Cargo.toml")}
        slot = {"name": "slot", "version": "0.1.0", "id": "slot-id", "source": None,
                "manifest_path": str(core_root / "crates" / "slot" / "Cargo.toml")}
        vendored = {"name": "engine", "version": "0.1.0", "id": "engine-id", "source": None,
                    "manifest_path": str(core_root / "vendor" / "engine" / "Cargo.toml")}
        patched = {"name": "slot", "version": "0.2.0", "id": "patched-id", "source": None,
                   "manifest_path": str(core_root / "profile-input" / "slot" / "Cargo.toml")}
        registry = {"name": "dep", "version": "1.0.0", "id": "dep-id", "source": crates_io,
                    "manifest_path": str(reg / "dep-1.0.0" / "Cargo.toml")}
        expect("the core's crates are its members and a crate of its crates directory that is no member, "
               "and not a vendored crate, a package's crate patched into the slot or a registry's",
               core_crates({"workspace_members": ["own-id"],
                            "packages": [own, slot, vendored, patched, registry]}, core_root)
               == frozenset({("own", "0.1.0"), ("slot", "0.1.0")}))

        # A vendored workspace whose crates take their licence from it: the texts are at its root, beside
        # texts of what else it ships, and none is in a crate's own directory.
        engine_licence = "AGPL-3.0-only WITH AdditionRef-Engine-Linking-Exception OR LicenseRef-Engine-Commercial"
        engine = root / "vendor" / "engine"
        engine.mkdir(parents=True)
        (engine / "Cargo.toml").write_text('[workspace]\nmembers = ["crates/*"]\n\n[workspace.package]\n'
                                           f'license = "{engine_licence}"\n', encoding="utf-8")
        for name in ("LICENSE", "LICENSE-AGPL-3.0.md", "LICENSE-EXCEPTION.md", "LICENSE-COMMERCIAL.md",
                     "LICENSE-GENERATED.md", "LICENSE-THIRD-PARTY.md", "README.md"):
            (engine / name).write_text(name, encoding="utf-8")
        engine_texts = ["LICENSE", "LICENSE-AGPL-3.0.md", "LICENSE-COMMERCIAL.md", "LICENSE-EXCEPTION.md"]
        dotted = '[package]\nname = "engine-part"\nlicense.workspace = true\n\n[lib]\npath = "src/lib.rs"\n'
        part = pkg("engine-part", "0.1.0", engine / "crates" / "part", {}, license=engine_licence, manifest=dotted)
        rows, problems = notice_rows({("engine-part", "0.1.0")}, {"workspace_members": [], "packages": [part]},
                                     (root,))
        expect("a crate that takes its licence from its workspace ships the texts at the workspace's root its "
               "expression names and the general licence there, not the root's texts of what else it ships",
               problems == [] and [t.as_posix() for t in rows[0]["texts"]] == engine_texts)
        expect("an inherited text is copied from the workspace's root, under the crate's directory of texts",
               all(rows[0]["origins"][t] == engine / t for t in rows[0]["texts"]))
        copy_texts(pathlib.Path(tmp) / "texts", rows)
        expect("copying an inherited text writes the root's file under the crate's name and version",
               (pathlib.Path(tmp) / "texts" / "licenses" / "engine-part-0.1.0" / "LICENSE-COMMERCIAL.md")
               .read_text(encoding="utf-8") == "LICENSE-COMMERCIAL.md")
        inherited_notices = render_notices("p", "i686-pc-windows-msvc", rows, [],
                                           {"release": "rustc 1.0.0", "dir": "licenses/rust-std-1.0.0",
                                            "notice": "COPYRIGHT-library.html"},
                                           {"version": "1.0", "commit": "abc", "dir": "licenses/zenoh-pico"},
                                           licensing)
        expect("the notices give an inherited licence as the crate's expression states it, with its texts",
               f"| engine-part | 0.1.0 | {engine_licence} | path vendor/engine/crates/part | "
               "`licenses/engine-part-0.1.0/LICENSE`, `licenses/engine-part-0.1.0/LICENSE-AGPL-3.0.md`, "
               "`licenses/engine-part-0.1.0/LICENSE-COMMERCIAL.md`, "
               "`licenses/engine-part-0.1.0/LICENSE-EXCEPTION.md` |" in inherited_notices
               and "ship no licence text" not in inherited_notices)
        expect("a manifest takes its licence from its workspace as a dotted key, an inline table or a table "
               "of its own",
               manifest_inheritance(dotted) == (frozenset({"license"}), None)
               and manifest_inheritance('[package]\nlicense = { workspace = true }\n'
                                        'license-file.workspace = true\n')[0] == frozenset(LICENCE_KEYS)
               and manifest_inheritance('[package]\nname = "x"\n\n[package.license]\nworkspace = true\n')[0]
               == frozenset({"license"}))
        expect("a licence the manifest states, and a workspace key of another table, are not taken from the "
               "workspace",
               manifest_inheritance('[package]\nlicense = "MIT"\n\n[lints]\nworkspace = true\n\n'
                                    '[dependencies]\nlicense = { workspace = true }\n') == (frozenset(), None))
        inline = pkg("engine-inline", "0.1.0", root / "beside" / "inline", {}, license=engine_licence,
                     manifest='[package]\nworkspace = "../../vendor/engine"\nlicense = { workspace = true }\n')
        texts, problems = package_texts(inline)
        expect("a crate whose `package.workspace` names its workspace's root takes the texts there",
               problems == [] and sorted(t.as_posix() for t in texts) == engine_texts)
        astray = pkg("engine-astray", "0.1.0", root / "astray", {}, license=engine_licence,
                     manifest='[package]\nworkspace = ".."\nlicense.workspace = true\n')
        _, problems = package_texts(astray)
        expect("a crate that takes its licence from a workspace that is none is refused",
               problems == ["engine-astray 0.1.0: takes its license from its workspace, and its manifest is "
                            "part of no workspace"])
        lacking_root = pathlib.Path(tmp) / "lacking"
        lacking_root.mkdir()
        (lacking_root / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
        for name in ("LICENSE", "LICENSE-AGPL-3.0.md"):
            (lacking_root / name).write_text(name, encoding="utf-8")
        lacking = pkg("engine-lacking", "0.1.0", lacking_root / "part", {}, license=engine_licence, manifest=dotted)
        _, problems = notice_rows({("engine-lacking", "0.1.0")}, {"workspace_members": [], "packages": [lacking]},
                                  (pathlib.Path(tmp),))
        expect("a crate that takes its licence from its workspace is refused, each by name, for a licence or "
               "exception of its expression that has no text there",
               len(problems) == 1 and problems[0].startswith("engine-lacking 0.1.0: takes its licence")
               and problems[0].endswith("names `AdditionRef-Engine-Linking-Exception`, "
                                        "`LicenseRef-Engine-Commercial`"))
        filed_part = pkg("engine-filed", "0.1.0", engine / "crates" / "filed", {}, license_file="../../LICENSE",
                         manifest="[package]\nlicense-file.workspace = true\n")
        texts, problems = package_texts(filed_part)
        expect("a license-file taken from the workspace ships by its path from the workspace's root",
               problems == [] and texts == {pathlib.Path("LICENSE"): engine / "LICENSE"})
        (reg / "LICENSE").write_text("x", encoding="utf-8")
        escaping = pkg("escaping", "1.0.0", reg / "escaping-1.0.0", {}, source=crates_io, license_file="../LICENSE")
        lost = pkg("lost", "1.0.0", reg / "lost-1.0.0", {}, source=crates_io, license_file="TERMS.txt")
        expect("a license-file outside a package that does not take it from its workspace is refused",
               package_texts(escaping) == ({}, ["escaping 1.0.0: its license-file ../LICENSE lies outside "
                                                "the package"]))
        expect("a license-file that is not there is refused",
               package_texts(lost) == ({}, ["lost 1.0.0: its license-file TERMS.txt is not there"]))
        own = pkg("engine-own", "0.1.0", engine / "crates" / "own", {"LICENSE": "another"}, license=engine_licence,
                  manifest=dotted)
        same = pkg("engine-same", "0.1.0", engine / "crates" / "same", {"LICENSE": "LICENSE"},
                   license=engine_licence, manifest=dotted)
        expect("a crate's own text and its workspace's of one name are refused when their bytes differ",
               package_texts(own)[1] == ["engine-own 0.1.0: ships two different files as LICENSE"]
               and package_texts(same)[1] == [])
        expect("an SPDX expression's components are its licences and exceptions, each once, without its "
               "operators and parentheses",
               spdx_components("(MIT OR Apache-2.0) AND Unicode-3.0 AND (MIT)") == ["MIT", "Apache-2.0", "Unicode-3.0"]
               and spdx_components("MIT/Apache-2.0") == ["MIT", "Apache-2.0"]
               and spdx_components(engine_licence) == ["AGPL-3.0-only", "AdditionRef-Engine-Linking-Exception",
                                                       "LicenseRef-Engine-Commercial"])
        expect("a licence text names a component by its REUSE name or by the words its name adds to its base "
               "word, each a word of the identifier's",
               names_component(pathlib.Path("LICENSE-APACHE"), "Apache-2.0")
               and names_component(pathlib.Path("LICENSE-MIT.txt"), "MIT")
               and names_component(pathlib.Path("COPYING.GPL-2.0"), "GPL-2.0+")
               and names_component(pathlib.Path("LICENSES/MIT.txt"), "MIT")
               and not names_component(pathlib.Path("LICENSE"), "MIT")
               and not names_component(pathlib.Path("LICENSE-MIT"), "Apache-2.0")
               and not names_component(pathlib.Path("LICENSE-THIRD-PARTY.md"), "LicenseRef-Engine-Commercial")
               and not names_component(pathlib.Path("docs/LICENSE-MIT"), "MIT"))

        # The licence grants (`--license-grants`): a package of the graph a grant covers has no text and
        # keeps its row, naming its agreement; with none, every package has its texts.
        grant_file = b'# grants\n[[grant]]\ncrate = "dual"\nversions = ">=1.2.0, <2.0.0"\ncontract = "AGR-7"\n'
        given = read_grants(grant_file)
        expect("a file of grants is read: each package, its versions and its agreement, and the file's hash",
               given == Grants((Grant("dual", ">=1.2.0, <2.0.0", "AGR-7"),), hashlib.sha256(grant_file).hexdigest()))
        grant_rows, _ = notice_rows(good, metadata, (root,))
        packages = [(row["name"], row["version"]) for row in grant_rows]
        covered, problems = grant_contracts(packages, given.grants)
        agreed_rows = granted(grant_rows, covered)
        by_agreed = {row["name"]: row for row in agreed_rows}
        expect("a package a grant covers has no text and names its agreement, and the others are as they were",
               problems == [] and covered == {("dual", "1.2.3"): "AGR-7"}
               and by_agreed["dual"]["texts"] == [] and by_agreed["dual"]["origins"] == {}
               and by_agreed["dual"]["agreement"] == "AGR-7"
               and [r for r in agreed_rows if r["name"] != "dual"] == [r for r in grant_rows if r["name"] != "dual"])
        agreed_notices = render_notices("p", "i686-pc-windows-msvc", agreed_rows, [],
                                        {"release": "rustc 1.0.0", "dir": "licenses/rust-std-1.0.0",
                                         "notice": "COPYRIGHT-library.html"},
                                        {"version": "1.0", "commit": "abc", "dir": "licenses/zenoh-pico"}, licensing)
        expect("the notices keep a covered package's row, naming its agreement, and name no text of it",
               "| dual | 1.2.3 | MIT OR Apache-2.0 | crates.io | none shipped: under a separate agreement (`AGR-7`) |"
               in agreed_notices
               and "licenses/dual-1.2.3" not in agreed_notices and "- dual 1.2.3" not in agreed_notices
               and "1 of the packages below is licensed to the maker of this package" in agreed_notices)
        expect("with no grants every package has its texts and the notices say nothing of an agreement",
               granted(grant_rows, {}) == grant_rows and "separate agreement" not in notices)
        _, problems = grant_contracts(packages, (Grant("ghost", ">=1.0.0", "AGR-1"),))
        expect("a grant of a package the graph lacks is refused by the package's name",
               len(problems) == 1 and problems[0].startswith("the grant of ghost (`AGR-1`) names no third-party"))
        covered, problems = grant_contracts(packages, (Grant("dual", ">=2.0.0", "AGR-7"),))
        expect("a grant whose versions hold none of the graph's is refused, naming the versions the graph has",
               covered == {} and len(problems) == 1 and problems[0].endswith("the build's graph has dual 1.2.3"))
        expect("a version is in a range when every comparator holds of its three numbers, a pre-release in none",
               in_versions("1.2.3", ">=1.2.3, <1.3.0") and not in_versions("1.3.0", ">=1.2.3, <1.3.0")
               and in_versions("1.2.3", "=1.2.3") and in_versions("1.2.3+build.5", "=1.2.3")
               and in_versions("2.0.0", ">1.9.9, <=2.0.0") and not in_versions("1.9.9", ">1.9.9")
               and not in_versions("1.2.3-rc.1", ">=1.0.0") and not in_versions("1.2", ">=0.0.0"))
        line = '[[grant]]\ncrate = "{}"\nversions = "{}"\ncontract = "{}"\n'
        for data, why in ((b"", "nothing else"), (line.format("a", "=1.0.0", "X").replace("[[grant]]", "[grant]").encode(), "nothing else"),
                          (b'[[grant]]\ncrate = "a"\ncontract = "X"\n', "is not the strings"),
                          ((line.format("a", "=1.0.0", "X") + 'note = "n"\n').encode(), "is not the strings"),
                          (line.format("a b", "=1.0.0", "X").encode(), "not the name of a package"),
                          (line.format("a", "^1.2.0", "X").encode(), "not a range of versions"),
                          (line.format("a", ">=1.2", "X").encode(), "not a range of versions"),
                          (line.format("a", "=1.0.0", "-X").encode(), "not an agreement's identifier"),
                          ((line.format("a", "=1.0.0", "X") + line.format("a", "=2.0.0", "Y")).encode(), "two grants"),
                          (b"[[grant]]\ncrate: a\n", "not a TOML file")):
            try:
                read_grants(data)
                expect(f"a file of grants that is no such file is refused ({why})", False)
            except Refusal as err:
                expect(f"a file of grants that is no such file is refused ({why}): {err}", why in str(err))
        expect("with no file of grants the options are as given", grants_selection(["--arch", "x64"]) == (["--arch", "x64"], None))
        (pathlib.Path(tmp) / "grants.toml").write_bytes(grant_file)
        expect("the file of grants is read where the option names it, and taken out of the options",
               grants_selection(["--arch", "x64", GRANTS_OPTION, str(pathlib.Path(tmp) / "grants.toml")])
               == (["--arch", "x64"], given))
        for words in ([GRANTS_OPTION], [GRANTS_OPTION, str(pathlib.Path(tmp) / "absent.toml")],
                      [GRANTS_OPTION, str(pathlib.Path(tmp) / "grants.toml")] * 2):
            try:
                grants_selection(words)
                expect(f"{words} is refused", False)
            except Refusal:
                pass
        # --verify judges the grants again from the manifest, against the file when it is given.
        held = pathlib.Path(tmp) / "granted"
        held.mkdir()
        (held / "THIRD-PARTY-NOTICES.md").write_text(agreed_notices, encoding="utf-8")
        recorded = {"license_grants": {"sha256": given.sha256,
                                       "grants": [{"crate": "dual", "versions": ">=1.2.0, <2.0.0", "contract": "AGR-7"}],
                                       "covered": [{"name": "dual", "version": "1.2.3", "contract": "AGR-7"}]}}
        expect("a package made with grants verifies as its build judged them, with the file and without it",
               grant_findings(held, recorded, None) == [] and grant_findings(held, recorded, given) == [])
        expect("a package made with no grants verifies with no file, and not against one",
               grant_findings(held, {}, None) == [] and len(grant_findings(held, {}, given)) == 1)
        expect("a file of grants other than the one the package was made with is a finding",
               len(grant_findings(held, recorded, read_grants(grant_file + b"# another\n"))) == 1)
        moved = {"license_grants": {**recorded["license_grants"],
                                    "covered": [{"name": "dual", "version": "2.1.0", "contract": "AGR-7"}]}}
        expect("a covered version outside its grant's range is a finding",
               any("covers `>=1.2.0, <2.0.0`" in f for f in grant_findings(held, moved, None)))
        (held / "licenses" / "dual-1.2.3").mkdir(parents=True)
        expect("a covered package that has texts is a finding",
               grant_findings(held, recorded, None) == ["dual 1.2.3 is under a separate agreement and has texts "
                                                        "under licenses/dual-1.2.3"])
        (held / "licenses" / "dual-1.2.3").rmdir()
        (held / "THIRD-PARTY-NOTICES.md").write_text(notices, encoding="utf-8")
        expect("notices whose row of a covered package names no agreement are a finding",
               grant_findings(held, recorded, None) == ["dual 1.2.3: the notices have no row naming its agreement `AGR-7`"])

        stage = pathlib.Path(tmp) / "out" / "wz-capi-pico-x"
        (stage / "include" / "zenoh-pico").mkdir(parents=True)
        (stage / "include" / "zenoh-pico" / "config.h").write_text("#define X 1\n", encoding="utf-8")
        (stage / "README.md").write_text("read me\n", encoding="utf-8")
        manifest = {"format": FORMAT, "format_version": FORMAT_VERSION, "input_digest": "sha256:" + "0" * 64,
                    "files": file_rows(stage)}
        expect("the manifest lists every file but itself, in path order",
               [r["path"] for r in manifest["files"]] == ["README.md", "include/zenoh-pico/config.h"])
        # Red when `verify_findings` stops holding the manifest to its input digest.
        for digest in (None, "", "sha256:" + "0" * 63, "0" * 64, 7):
            (stage / MANIFEST).write_text(render_json({**manifest, "input_digest": digest}), encoding="utf-8")
            expect(f"a manifest that states no input digest of its build is a finding ({digest!r})",
                   len(verify_findings(stage)) == 1 and "input_digest" in verify_findings(stage)[0])
        (stage / MANIFEST).write_text(render_json(manifest), encoding="utf-8")
        expect("a package as written verifies", verify_findings(stage) == [])

        first = pathlib.Path(tmp) / "a.zip"
        second = pathlib.Path(tmp) / "b.zip"
        write_zip(stage, first, 1700000000)
        write_zip(stage, second, 1700000000)
        expect("the same tree and time give the same zip bytes", first.read_bytes() == second.read_bytes())
        with zipfile.ZipFile(first) as z:
            infos = z.infolist()
            expect("the zip holds the files under the package's name, in path order, and no directory",
                   [i.filename for i in infos] == ["wz-capi-pico-x/README.md",
                                                   "wz-capi-pico-x/include/zenoh-pico/config.h",
                                                   f"wz-capi-pico-x/{MANIFEST}"])
            expect("every entry carries the given time", all(i.date_time == zip_time(1700000000) for i in infos))
        expect("a time before 1980 is the zip format's first second", zip_time(0) == (1980, 1, 1, 0, 0, 0))
        extracted = extract_zip(first, pathlib.Path(tmp) / "x")
        expect("an extracted zip verifies against its manifest", verify_findings(extracted) == [])

        (stage / "README.md").write_text("read me!\n", encoding="utf-8")
        expect("a changed file is a finding", any(f.startswith("README.md: size") for f in verify_findings(stage)))
        (stage / "README.md").write_text("read me\n", encoding="utf-8")
        (stage / "extra.txt").write_text("x", encoding="utf-8")
        expect("a file the manifest does not name is a finding",
               verify_findings(stage) == ["extra.txt: in the package and not in the manifest"])
        (stage / "extra.txt").unlink()
        (stage / "include" / "zenoh-pico" / "config.h").unlink()
        expect("a file the manifest names and the package lacks is a finding",
               verify_findings(stage) == ["include/zenoh-pico/config.h: the manifest names it and the package "
                                          "does not have it"])
        (stage / MANIFEST).write_text(render_json({"format": "other", "format_version": 1, "files": []}),
                                      encoding="utf-8")
        expect("a manifest of another format is a finding", len(verify_findings(stage)) == 1)

        stray = pathlib.Path(tmp) / "stray.zip"
        with zipfile.ZipFile(stray, "w") as z:
            z.writestr("one/a", "a")
            z.writestr("two/b", "b")
        try:
            extract_zip(stray, pathlib.Path(tmp) / "y")
            expect("a zip of two directories is not a package", False)
        except Refusal:
            pass
        climbing = pathlib.Path(tmp) / "climbing.zip"
        with zipfile.ZipFile(climbing, "w") as z:
            z.writestr("pkg/a", "a")
            z.writestr("pkg/../../outside", "b")
        try:
            extract_zip(climbing, pathlib.Path(tmp) / "z")
            expect("a member that climbs out of the extraction directory is refused", False)
        except Refusal:
            pass
        expect("a member under the package's directory extracts under the root",
               extracts_under(pathlib.Path(tmp) / "z", "pkg/include/zenoh-pico.h"))
        expect("an absolute member does not", not extracts_under(pathlib.Path(tmp) / "z", "/etc/passwd"))
        expect("a member that climbs out does not",
               not extracts_under(pathlib.Path(tmp) / "z", "pkg/../../outside"))

    report = "\n".join([
        "warning text",
        json.dumps({"reason": "compiler-artifact", "target": {"name": "wz_capi_pico", "kind": ["cdylib", "rlib"]},
                    "filenames": ["/t/wz_capi_pico.dll", "/t/wz_capi_pico.dll.lib", "/t/wz_capi_pico.pdb",
                                  "/t/libwz_capi_pico.rlib"]}),
        json.dumps({"reason": "compiler-artifact", "target": {"name": "other", "kind": ["lib"]}, "filenames": ["/t/o"]}),
    ])
    files = artifact_files(report, LIBRARY)
    expect("the DLL, its import library and its symbols are told apart by suffix",
           pick(files, ".dll") == pathlib.Path("/t/wz_capi_pico.dll")
           and pick(files, ".dll.lib") == pathlib.Path("/t/wz_capi_pico.dll.lib")
           and pick(files, ".pdb") == pathlib.Path("/t/wz_capi_pico.pdb"))
    with tempfile.TemporaryDirectory() as tmp:
        built = pathlib.Path(tmp) / "t"
        built.mkdir()
        for suffix in (".dll", ".dll.lib", ".pdb"):
            (built / f"{LIBRARY}{suffix}").write_bytes(suffix.encode("ascii"))
        local = report.replace("/t/", built.as_posix() + "/")
        staged, kept = pathlib.Path(tmp) / "stage", pathlib.Path(tmp) / "kept"
        copy_library(reported_link(local, LIBRARY, "release build"), LIBRARY, "release", staged, kept)
        expect("a package's build carries its DLL and its import library, and its symbols are kept apart",
               (staged / "release" / "bin" / f"{LIBRARY}.dll").read_bytes() == b".dll"
               and (staged / "release" / "lib" / f"{LIBRARY}.lib").read_bytes() == b".dll.lib"
               and not any(staged.rglob("*.pdb"))
               and (kept / "release" / "bin" / f"{LIBRARY}.pdb").read_bytes() == b".pdb")
        staged, kept = pathlib.Path(tmp) / "stage-major", pathlib.Path(tmp) / "kept-major"
        copy_library(reported_link(local, LIBRARY, "release build"), LIBRARY, "release", staged, kept, abi_named(1))
        expect("the one library's DLL is packaged under its ABI major, its import library and its symbols "
               "under the library's name",
               (staged / "release" / "bin" / f"{LIBRARY}-1.dll").read_bytes() == b".dll"
               and not (staged / "release" / "bin" / f"{LIBRARY}.dll").exists()
               and (staged / "release" / "lib" / f"{LIBRARY}.lib").read_bytes() == b".dll.lib"
               and (kept / "release" / "bin" / f"{LIBRARY}.pdb").read_bytes() == b".pdb")
        staged, kept = pathlib.Path(tmp) / "stage-product", pathlib.Path(tmp) / "kept-product"
        copy_library(reported_link(local, LIBRARY, "release build"), LIBRARY, "release", staged, kept,
                     product_version("0.1.0"))
        expect("a DLL named by a product version before 1.0 is packaged under its minor, its import library and "
               "its symbols under the library's name",
               (staged / "release" / "bin" / f"{LIBRARY}-0_1.dll").read_bytes() == b".dll"
               and not (staged / "release" / "bin" / f"{LIBRARY}-1.dll").exists()
               and (staged / "release" / "lib" / f"{LIBRARY}.lib").read_bytes() == b".dll.lib"
               and (kept / "release" / "bin" / f"{LIBRARY}.pdb").read_bytes() == b".pdb")
    expect("the symbols are kept in a directory of their own, so the package's zip is the only one "
           "beside it", SYMBOLS_DIR == "symbols" and FORMAT_VERSION == 12)
    expect("a library the report does not name has no files", artifact_files(report, "absent") == [])
    template = "// h\n#define ZENOH_PICO \"@ZENOH_PICO@\"\n#define ZENOH_PICO_MAJOR @ZENOH_PICO_MAJOR@\n" \
        "#define ZENOH_PICO_MINOR @ZENOH_PICO_MINOR@\n#define ZENOH_PICO_PATCH @ZENOH_PICO_PATCH@\n" \
        "#define ZENOH_PICO_TWEAK @ZENOH_PICO_TWEAK@\n"
    expect("zenoh-pico.h takes each name of the version as CMake sets it, the tweak 0 where it has none",
           pico_version_header(template, "1.10.2") == "// h\n#define ZENOH_PICO \"1.10.2\"\n"
           "#define ZENOH_PICO_MAJOR 1\n#define ZENOH_PICO_MINOR 10\n#define ZENOH_PICO_PATCH 2\n"
           "#define ZENOH_PICO_TWEAK 0\n")
    expect("a version with a tweak gives it", pico_version_header("@ZENOH_PICO_TWEAK@", "1.2.3.4") == "4")
    for version, words in (("1.10", "not MAJOR.MINOR.PATCH"), ("1.10.2-dev", "not MAJOR.MINOR.PATCH")):
        try:
            pico_version_header(template, version)
            expect(f"version {version!r} is refused", False)
        except Refusal as err:
            expect(f"version {version!r} is refused for its shape", words in str(err))
    try:
        pico_version_header("@ZENOH_PICO_BUILD@", "1.10.2")
        expect("a name CMake does not set is refused", False)
    except Refusal as err:
        expect("a name CMake does not set is refused by name", "@ZENOH_PICO_BUILD@" in str(err))
    with tempfile.TemporaryDirectory() as tmp:
        tree, include = pathlib.Path(tmp) / "pico", pathlib.Path(tmp) / "include"
        (tree / "include" / "zenoh-pico" / "api").mkdir(parents=True)
        (tree / "version.txt").write_text("1.10.2\n", encoding="utf-8")
        (tree / "include" / "zenoh-pico.h.in").write_text(template, encoding="utf-8")
        (tree / "include" / "zenoh-pico" / "api" / "types.h").write_bytes(b"types\r\n")
        author = "/* \u0141 */\r\n".encode("utf-8")
        (tree / "include" / "zenoh-pico" / "api" / "author.h").write_bytes(author)
        (tree / "include" / "zenoh-pico" / "notes.md").write_bytes(author)
        (tree / "include" / "zenoh-pico" / "config.h.in").write_bytes(b"in")
        (tree / "include" / "zenoh-pico" / "config.h").write_bytes(b"a configured copy")
        stage_pico_headers(tree, include, True)
        expect("the staged headers are the install's: the rendered zenoh-pico.h, every file under "
               "zenoh-pico byte for byte, and no config.h",
               sorted(p.relative_to(include).as_posix() for p in include.rglob("*") if p.is_file())
               == ["zenoh-pico.h", "zenoh-pico/api/author.h", "zenoh-pico/api/types.h", "zenoh-pico/config.h.in",
                   "zenoh-pico/notes.md"]
               and "#define ZENOH_PICO_MINOR 10" in (include / "zenoh-pico.h").read_text(encoding="utf-8")
               and (include / "zenoh-pico" / "api" / "types.h").read_bytes() == b"types\r\n")
        expect("a header with a byte outside ASCII is staged with the UTF-8 byte order mark before its "
               "bytes, which are kept, and a file that is no header is staged as it is",
               (include / "zenoh-pico" / "api" / "author.h").read_bytes() == UTF8_BOM + author
               and (include / "zenoh-pico" / "notes.md").read_bytes() == author)
        expect("the staged headers are read alike in every code page", header_encoding_findings(include, include) == [])
        macros = "// h\n#ifndef ZENOH_PICO_API_MACROS_H\n#define ZENOH_PICO_API_MACROS_H\n#define _Z_GENERIC_MORE \\\n" \
            "    , \\\n    z_owned_c_t* : z_c_take\n#define z_loan(x) _Generic((x), \\\n    z_owned_a_t : z_a_loan \\\n" \
            "    )(&x)\n\n#define z_take(this_, x)  \\\n    _Generic((this_),  \\\n    z_owned_a_t *: z_a_take, \\\n" \
            "    z_b_t* : z_b_take \\\n    _Z_GENERIC_MORE \\\n    )(this_, x)\n\n#else  // __cplusplus\n" \
            "inline const z_loaned_a_t* z_loan(const z_owned_a_t& x) { return z_a_loan(&x); }\n" \
            "inline const z_loaned_b_t* z_loan(const z_view_b_t& x) { return z_view_b_loan(&x); }\n" \
            "inline void z_take(z_owned_a_t* this_, z_moved_a_t* x) {\n    z_a_take(this_, x);\n}\n" \
            "inline void z_take(z_owned_b_t* this_, z_moved_b_t* x) {\n    z_b_take(this_, x);\n}\n" \
            "#if Z_FEATURE_MORE == 1\ninline void z_take(z_owned_c_t* this_, z_moved_c_t* x) { z_c_take(this_, x); }\n#endif\n"
        path = tree / "include" / GENERIC_MACROS_HEADER
        path.write_text(macros, encoding="utf-8")
        stage_pico_headers(tree, include, True)
        staged = (include / GENERIC_MACROS_HEADER).read_text(encoding="utf-8")
        expect("a type a macro takes in C++ and not in C has an arm of the overload's function in the staged header, "
               "and an arm that gives that function to another type leaves it",
               staged == complete_generic_arms(macros)
               and "z_view_b_t : z_view_b_loan, \\\n    z_owned_a_t : z_a_loan \\\n" in staged
               and "z_owned_b_t* : z_b_take, \\\n    z_owned_a_t *: z_a_take  \\\n    _Z_GENERIC_MORE" in staged
               and "z_b_t* : z_b_take \\\n" not in staged.replace("z_owned_b_t*", ""))
        expect("a changed header says it is changed, and one that lacks nothing is staged as it is",
               CHANGED_NOTICE in staged and complete_generic_arms(staged) == staged)
        for text, words in ((macros.replace("z_owned_c_t* : z_c_take", "z_owned_d_t* : z_d_take"), "z_owned_c_t* under"),
                            (macros.replace("#else  // __cplusplus", "#else"), "no C half")):
            try:
                complete_generic_arms(text)
                expect(f"a header no arm can be told from is refused ({words})", False)
            except Refusal as err:
                expect(f"a header no arm can be told from is refused ({words})", words in str(err))
        clock = "// h\n#ifndef ZENOH_PICO_SYSTEM_UNIX_TYPES_H\n#include <sys/time.h>\ntypedef struct timespec z_clock_t;\n#endif\n"
        path = tree / "include" / UNIX_TYPES_HEADER
        path.parent.mkdir(parents=True)
        path.write_text(clock, encoding="utf-8")
        stage_pico_headers(tree, include, True)
        staged = (include / UNIX_TYPES_HEADER).read_text(encoding="utf-8")
        expect("the staged Unix header includes the one that defines its clock before it names it, says it is "
               "changed, and is changed once",
               "#include <sys/time.h>\n#include <time.h>\ntypedef struct timespec" in staged
               and CLOCK_NOTICE in staged and complete_clock_type(staged) == staged)
        try:
            complete_clock_type(clock.replace("<sys/time.h>", "<sys/clock.h>"))
            expect("a Unix header that takes its clock from elsewhere is refused", False)
        except Refusal as err:
            expect("a Unix header that takes its clock from elsewhere is refused", "<sys/time.h>" in str(err))
        # Red where a group of the other arm is staged, or a line the arm compiles is not.
        other = {True: "#if Z_FEATURE_MULTI_THREAD == 0\r\ns\r\n#endif\r\n",
                 False: "#if Z_FEATURE_MULTI_THREAD == 1 || defined(SPHINX_DOCS)\nm\n#if Z_FEATURE_X == 1\nx\n#else\ny\n"
                        "#endif\n#endif\n"}
        groups = ("// h\n#ifndef GUARD_H\n#define GUARD_H\n" + other[False] + other[True]
                  + "#if Z_FEATURE_X == 0 && (Z_FEATURE_MULTI_THREAD == 0)\nb\n#endif\n#endif\n")
        for multi, gone in other.items():
            (tree / "include" / ARM_GROUP_HEADERS[1]).write_bytes(groups.encode("utf-8"))
            stage_pico_headers(tree, include, multi)
            staged = (include / ARM_GROUP_HEADERS[1]).read_bytes().decode("utf-8")
            expect(f"a staged header of the {THREAD_WORDS[multi]} arm leaves out the group of the other whole, keeps every "
                   "other line as it is and says it is changed, once",
                   staged == groups.replace(gone, "").replace("#ifndef", ARM_GROUP_NOTICE + "#ifndef")
                   and one_arm_groups(staged, multi, "types.h") == staged)
        # Red where the guard is looked for with the line end of one system alone.
        windows = groups.replace("\r\n", "\n").replace("\n", "\r\n")
        expect("a header checked out with Windows line ends is staged as the same one with those of Unix, its ends kept",
               one_arm_groups(windows, True, "types.h")
               == one_arm_groups(groups.replace("\r\n", "\n"), True, "types.h").replace("\n", "\r\n"))
        for text, words in ((groups.replace("s\r\n", "s\n#else\nm\n"), "#else in a group"),
                            (groups.replace("s\r\n", "s\n#elif 1\nm\n"), "#elif in a group"),
                            ("#ifndef G\n#if Z_FEATURE_MULTI_THREAD == 0\ns\n", "does not end"),
                            (other[True], "no guard")):
            try:
                one_arm_groups(text, True, "types.h")
                expect(f"a header whose groups cannot be left out is refused ({words})", False)
            except Refusal as err:
                expect(f"a header whose groups cannot be left out is refused ({words}: {err})", words in str(err))
        (tree / "version.txt").unlink()
        try:
            stage_pico_headers(tree, pathlib.Path(tmp) / "again", True)
            expect("a tree with no version.txt is refused", False)
        except Refusal:
            pass
    # zenoh-pico's own headers, staged for each arm. Red where a program of the arm reads another
    # declaration or macro of them than of the whole ones, or a declaration of the other arm is staged.
    if (PICO_TREE / "version.txt").is_file():
        with tempfile.TemporaryDirectory() as tmp:
            top = pathlib.Path(tmp)
            (top / "probe.c").write_text("#include <zenoh-pico.h>\n", encoding="utf-8")
            read: dict[bool, set[str]] = {}
            for multi, word in THREAD_WORDS.items():
                include, whole, outside = top / f"arm-{multi}", top / f"whole-{multi}", top / f"outside-{multi}"
                stage_pico_headers(PICO_TREE, include, multi)
                config = (PICO_TREE / "include" / "zenoh-pico" / "config.h.in").read_text(encoding="utf-8")
                config = re.sub(r"^#cmakedefine ZP_.*\n", "", config, flags=re.MULTILINE).replace("#cmakedefine", "#define")
                config = PICO_NAME_RE.sub(lambda name: str(int(multi or name.group(1) != THREAD_MACRO)), config)
                (include / "zenoh-pico" / "config.h").write_text(config, encoding="utf-8")
                shutil.copytree(include, whole)
                for name in ARM_GROUP_HEADERS:
                    shutil.copyfile(PICO_TREE / "include" / name, whole / name)
                changed = [name.name for name in ARM_GROUP_HEADERS
                           if ARM_GROUP_NOTICE in (include / name).read_text(encoding="utf-8")]
                expect(f"both headers of the {word} arm leave a group out and say so ({changed})",
                       changed == [name.name for name in ARM_GROUP_HEADERS])
                said = [path.relative_to(include).as_posix() for path in sorted(include.rglob("*.h"))
                        for line in path.read_text(encoding="utf-8-sig").splitlines()
                        if re.search(rf"single[- ]?thread|{THREAD_MACRO} is disabled", line, re.IGNORECASE)]
                noted = [name.name for name in ARM_GROUP_HEADERS
                         if f"Note: only if {THREAD_MACRO} is enabled" in (include / name).read_text(encoding="utf-8")]
                if multi:
                    expect(f"the headers of the {word} arm speak of a single thread in one line, a note of an inner "
                           f"function's ({said})", said == ["zenoh-pico/net/session.h"])
                else:
                    expect(f"the headers of the {word} arm hold no declaration noted as the other's ({noted})", noted == [])
                if shutil.which("cc") is None:
                    continue
                for name in outside_headers(whole):
                    (outside / name).parent.mkdir(parents=True, exist_ok=True)
                    (outside / name).write_text("", encoding="utf-8")
                texts = []
                for headers in (whole, include):
                    command = host_cpp_command(headers, outside, top / "probe.c", "x64")
                    done = subprocess.run([*command[:2], "-P", "-dD", *command[2:]], capture_output=True, encoding="utf-8",
                                          errors="replace")
                    # The words alone, in one digest: the whole text split is tens of megabytes of them.
                    words = hashlib.sha256()
                    for found_word in re.finditer(r"\S+", done.stdout):
                        words.update(found_word.group().encode("utf-8") + b" ")
                    texts.append((done.returncode, words.hexdigest()))
                    read[multi] = {name for name in ("z_open", "zp_start_read_task", "zp_spin_once")
                                   if re.search(rf"\b{name}\(", done.stdout)}
                expect(f"a program of the {word} arm reads of the staged headers the declarations and the macros it reads "
                       f"of the whole ones ({texts}, {done.stderr[:300]!r})",
                       texts[0] == texts[1] and texts[0][0] == 0 and "z_open" in read[multi])
            if read:
                expect("and those of its own arm: zp_start_read_task of the one, zp_spin_once of the other",
                       [("zp_start_read_task" in read[multi], "zp_spin_once" in read[multi]) for multi in (True, False)]
                       == [(True, False), (False, True)])
    with tempfile.TemporaryDirectory() as tmp:
        stage = pathlib.Path(tmp)
        (stage / "include" / "zext").mkdir(parents=True)
        outside = "/* \u0142 \u017c */\n".encode("utf-8")
        (stage / "include" / "plain.h").write_bytes(b"/* plain */\n")
        (stage / "include" / "marked.h").write_bytes(UTF8_BOM + outside)
        (stage / "include" / "zext" / "unmarked.h").write_bytes(outside)
        (stage / "include" / "notes.md").write_bytes(outside)
        found = header_encoding_findings(stage / "include", stage)
        expect(f"a header with a byte outside ASCII and no byte order mark is a finding by its path, an "
               f"ASCII one, a marked one and a file that is no header none ({found})",
               len(found) == 1 and found[0].startswith("include/zext/unmarked.h ") and "C4819" in found[0])
        expect("the byte order mark goes before a header outside ASCII alone, once",
               cl_read_alike(outside) == UTF8_BOM + outside and cl_read_alike(b"ascii") == b"ascii"
               and cl_read_alike(UTF8_BOM + outside) == UTF8_BOM + outside)
    # zenoh-pico commits the header its CMake writes, so the vendored copy is a reading of what CMake
    # makes of its template: the rendering is held to it where the submodule is checked out.
    vendored = PICO_TREE / "include" / "zenoh-pico.h"
    if vendored.is_file():
        expect("zenoh-pico.h rendered from the vendored template is the one zenoh-pico's CMake wrote",
               pico_version_header((PICO_TREE / "include" / "zenoh-pico.h.in").read_text(encoding="utf-8"),
                                   (PICO_TREE / "version.txt").read_text(encoding="utf-8").strip())
               == vendored.read_text(encoding="utf-8"))

    statement = built_statement(["query"], {"PICO_UNICAST_BATCH_BYTES": 4096}, {"tx-no-progress-deadline": "on"})
    notes = release_notes("# Notes\n\nwritten\n", {
        "name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": False, "toolchain": {"rustc": "rustc 1.0.0"},
        "target": "i686-pc-windows-msvc", "profile": "host-peer-ext-admin", "features": ["std", "a"],
        "statement": statement, "abi_major": 1})
    expect("the release notes keep the written part first", notes.startswith("# Notes\n\nwritten\n\n## This build"))
    expect("the release notes name the build's target", "target `i686-pc-windows-msvc`" in notes)
    expect("the release notes name the capabilities the build has and no other", "Capabilities (1): `query`" in notes)
    expect("the release notes name what is off its default, and only that",
           "PICO_UNICAST_BATCH_BYTES = 4096 (default 2048)" in notes and "MAX_KEYEXPR_BYTES" not in notes
           and "tx-no-progress-deadline = on (upstream off)" in notes)
    expect("a tree with changes says so", "with changes not committed" in notes)
    judged_notes = release_notes("# Notes\n", {
        "name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": True,
        "toolchain": toolchain_record("rustc 1.0.0", "1.0.0", "1.1.0"),
        "target": "i686-pc-windows-msvc", "profile": "host-peer-ext-admin", "features": ["std", "a"],
        "statement": statement, "abi_major": 1})
    expect("the notes of a package built with another compiler than the pinned one say it is for judging, "
           "and no other package's do",
           "- Toolchain: `rustc 1.0.0`, target" in judged_notes
           and "Made for judging, not for release: wz is built with `rustc 1.1.0`" in judged_notes
           and "judging" not in notes)
    expect("a build that states no form is the one library, its DLL named with the ABI major",
           "- Form: one library, `wz_capi_pico-1.dll`" in notes)
    expect("the notes say the library links no standard library, and name no engine",
           "- Standard library: `wz_capi_pico-1.dll` links no language's: it runs over the system's own "
           "calls" in notes and "Engine" not in notes)
    split_notes = release_notes("# Notes\n", {
        "name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": True, "toolchain": {"rustc": "rustc 1.0.0"},
        "target": "x86_64-pc-windows-msvc", "profile": "host-peer-ext-admin", "features": ["std"],
        "statement": statement, "form": "split"})
    expect("the split form's notes name both libraries",
           "`wz_capi_pico.dll`, `zext_pico.dll` (a program links both)" in split_notes)
    named_split = release_notes("# Notes\n", {
        "name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": True, "toolchain": {"rustc": "rustc 1.0.0"},
        "target": "x86_64-pc-windows-msvc", "profile": "host-peer-ext-admin", "features": ["std"],
        "statement": statement, "form": "split", "libraries": ("pinned_pico", "pinned_more")})
    expect("a split package of other names' notes name its two libraries",
           "`pinned_pico.dll`, `pinned_more.dll` (a program links both)" in named_split)
    named_notes = release_notes("# Notes\n", {
        "name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": True, "toolchain": {"rustc": "rustc 1.0.0"},
        "target": "x86_64-pc-windows-msvc", "profile": "host-peer-ext-admin", "features": ["std"],
        "statement": statement, "form": "single", "libraries": ("pinned_pico",), "abi_major": 2})
    expect("a package of another name's notes name its library and not wz's",
           "- Form: one library, `pinned_pico-2.dll`" in named_notes
           and "`pinned_pico-2.dll` links no language's" in named_notes and "wz_capi_pico" not in named_notes)
    expect("a package named by its ABI major says so, and states the major it is of",
           "- File name: `pinned_pico-2.dll`, of the ABI major 2" in named_notes
           and "- ABI: major 2\n" in named_notes)
    product_notes = release_notes("# Notes\n", {
        "name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": True, "toolchain": {"rustc": "rustc 1.0.0"},
        "target": "x86_64-pc-windows-msvc", "profile": "host-peer-ext-admin", "features": ["std"],
        "statement": statement, "form": "single", "libraries": ("pinned_pico",), "abi_major": 1,
        "abi_revision": 7, "product_version": "0.1.0"})
    expect("a package named by its product version names its DLL by the rule and states the ABI apart",
           "- Form: one library, `pinned_pico-0_1.dll`" in product_notes
           and "- File name: `pinned_pico-0_1.dll`, of the library version 0.1.0" in product_notes
           and "- ABI: major 1, revision 7" in product_notes and "pinned_pico-1.dll" not in product_notes)
    expect("the split form's notes state no file name of a version",
           "- File name:" not in split_notes and "- ABI:" not in split_notes)
    rest, named = naming_selection(["--arch", "x64", "--library", "pinned_pico", "--ext-header", "pinned_ext.h",
                                    "--crate", "pinned-lib", "--manifest-path", "/w/p/Cargo.toml",
                                    "--ext-library", "pinned_more"])
    expect("the naming options are taken out of --build's and give the package's names",
           rest == ["--arch", "x64"] and named.library == "pinned_pico" and named.crate == "pinned-lib"
           and named.ext_header == "pinned_ext.h" and named.manifest == pathlib.Path("/w/p/Cargo.toml").resolve()
           and named.ext_library == "pinned_more" and named.product_version is None)
    rest, versioned = naming_selection(["--library", "pinned_pico", "--product-version", "0.2.3", "--arch", "x64"])
    expect("--product-version is a naming option and gives the version the DLL is named by",
           rest == ["--arch", "x64"] and versioned.product_version == ProductVersion(0, 2, 3)
           and dll_file(versioned.library, versioned.product_version) == "pinned_pico-0_2.dll")
    for words in (["--product-version", "0.1"], ["--product-version", "v0.1.0"], ["--product-version"],
                  ["--product-version", "0.1.0", "--product-version", "0.1.0"]):
        try:
            naming_selection(words)
            expect(f"{words} is refused", False)
        except Refusal:
            pass
    expect("the additional library's default name holds no name of the core",
           Naming().ext_library == "zext_pico" and not shipped_names.core_names(Naming().ext_library))
    expect("a build that names nothing is named as wz's own library",
           naming_selection(["--form", "single"]) == (["--form", "single"], Naming()))
    for words, why in ((["--library", "9x"], "C identifier"), (["--library"], "once"),
                       (["--library", "a", "--library", "b"], "once"), (["--ext-header", "zext"], "header name"),
                       (["--ext-header", "zenoh-pico.h"], "header name"),
                       (["--ext-library", "x-y"], "C identifier"),
                       (["--library", "same", "--ext-library", "same"], "names both"),
                       (["--manifest-path", "/w/x.toml"], "cargo manifest")):
        try:
            naming_selection(words)
            expect(f"{words} is refused", False)
        except Refusal as err:
            expect(f"{words} is refused, saying why ({err})", why in str(err))
    renamed = Naming(library="pinned_pico", ext_header="pinned_ext.h", ext_library="pinned_more")
    expect("the usage notes take the package's names, each name a whole word",
           named_text('`wz_capi_pico.dll` and `zext_pico.dll`, include/zext.h, #include "zext.h"', renamed)
           == '`pinned_pico.dll` and `pinned_more.dll`, include/pinned_ext.h, #include "pinned_ext.h"'
           and named_text("wz_capi_pico_x, zext_pico_y", renamed) == "wz_capi_pico_x, zext_pico_y"
           and named_text("`wz_capi_pico.dll`, zext.h", Naming()) == "`wz_capi_pico.dll`, zext.h")
    with tempfile.TemporaryDirectory() as tmp:
        src = pathlib.Path(tmp) / "src" / "h.h"
        src.parent.mkdir()
        src.write_bytes(b'/* Part of zext.h; wz_capi_pico.dll */\n#include "zext/api.h"\n')
        kept, named = pathlib.Path(tmp) / "kept" / "h.h", pathlib.Path(tmp) / "named" / "h.h"
        copy_text_named(src, kept, Naming(), licensing, True)
        copy_text_named(src, named, renamed, licensing, True)
        expect("wz's headers are packaged byte for byte under the default names, and in the package's names under "
               "its own, their includes of the zext/ headers kept",
               kept.read_bytes() == src.read_bytes()
               and named.read_bytes() == b'/* Part of pinned_ext.h; pinned_pico.dll */\n#include "zext/api.h"\n')
        # Red where a staging reads the registers for each header it copies.
        readings: list[pathlib.Path] = []
        record_numbers = abi_register.record_numbers

        def counted_numbers(*given: object) -> dict:
            readings.append(src)
            return record_numbers(*given)

        abi_register.record_numbers = counted_numbers
        try:
            stage_headers(pathlib.Path(tmp) / "staged-once", Naming(), licensing, True)
        finally:
            abi_register.record_numbers = record_numbers
        expect(f"the headers one staging copies are numbered by one reading of the registers ({len(readings)})",
               len(readings) == 1)
        # A Windows checkout's sources end their lines with CRLF (`core.autocrlf`): what the package
        # carries of them keeps those line ends, renamed or not.
        crlf = pathlib.Path(tmp) / "src" / "crlf.h"
        crlf.write_bytes(b'/* zext.h */\r\n#include "zext.h"\r\n')
        crlf_kept, crlf_named = (pathlib.Path(tmp) / where / "crlf.h" for where in ("kept-crlf", "named-crlf"))
        copy_text_named(crlf, crlf_kept, Naming(), licensing, True)
        copy_text_named(crlf, crlf_named, renamed, licensing, True)
        expect("a text of CRLF line ends is packaged with them, under the default names and the package's",
               crlf_kept.read_bytes() == crlf.read_bytes()
               and crlf_named.read_bytes() == b'/* pinned_ext.h */\r\n#include "pinned_ext.h"\r\n')
        # Red where an example names wz's header, in its include or in its comments, by a name the package
        # gives no file.
        named_examples: dict[str, str] = {}
        for multi in THREAD_WORDS:
            named_stage = pathlib.Path(tmp) / f"staged-renamed-{multi}"
            stage_source_texts(named_stage, renamed, CHECK_LICENSING, multi, None, None)
            named_examples |= {path.name: path.read_text(encoding="utf-8") for path in (named_stage / "examples").iterdir()}
        expect("every example of a package that renames wz's header names it by the package's name alone",
               TRANSPORT_EXAMPLE.name in named_examples
               and "plus pinned_ext.h, linked" in named_examples[TRANSPORT_EXAMPLE.name]
               and not [name for name, text in named_examples.items() if named_text(text, renamed) != text])
        # Red where a package's headers are staged for no arm, or for the other one.
        armed = pathlib.Path(tmp) / "src" / "armed.h"
        armed.write_bytes(b"/* zext.h\n * @arm(multi-threaded)\n * m\n * @arm-end\n"
                          b" * @arm(single-threaded)\n * s\n * @arm-end\n */\n")
        arm_copies = {multi: pathlib.Path(tmp) / f"arm-{multi}" / "armed.h" for multi in (True, False)}
        for multi, copied in arm_copies.items():
            copy_text_named(armed, copied, renamed, licensing, multi)
        expect("a header is packaged with the text of the package's threading arm alone, and without its marks",
               arm_copies[True].read_bytes() == b"/* pinned_ext.h\n * m\n */\n"
               and arm_copies[False].read_bytes() == b"/* pinned_ext.h\n * s\n */\n")
        armed.write_bytes(b"/* @arm(multi-threaded) */\n")
        try:
            copy_packaged(armed, arm_copies[True], True)
            expect("a text whose mark is refused is not packaged", False)
        except Refusal as err:
            expect(f"a text whose mark is refused is not packaged, and is named ({err})",
                   "armed.h cannot be packaged" in str(err))
        # Red where a text of the package is copied by another door than its arm's, or is one the
        # check of the arms is not given. Each arm by a sentence of its block in session.h.
        said = {True: "The library's read task makes them on its thread", False: "No task reads a session"}
        carried = carried_texts()
        for multi, word in THREAD_WORDS.items():
            staged_arm = pathlib.Path(tmp) / f"staged-{multi}"
            stage_source_texts(staged_arm, Naming(), CHECK_LICENSING, multi, None, None)
            own = [path for path in sorted(staged_arm.rglob("*")) if path.is_file()
                   and not path.relative_to(staged_arm).as_posix().startswith(UPSTREAM_TEXTS)]
            wrong = [path.name for path in own
                     if re.search(rf"{re.escape(THREAD_WORDS[not multi])}|{capi_headers.MARK.pattern}",
                                  path.read_text(encoding="utf-8"))]
            expect(f"the texts of a package of the {word} library hold that arm's text alone, and no mark ({wrong})",
                   wrong == [] and [sentence in (staged_arm / "include" / EXT_DIR.name / "session.h").read_text(encoding="utf-8")
                                    for sentence in (said[multi], said[not multi])] == [True, False])
            named_as = {fixed.src.relative_to(ROOT): pathlib.PurePath(fixed.rel).name for fixed in FIXED_FILES}
            read = {named_as.get(rel, rel.name) for rel, arms in carried.items() if word in arms}
            unjudged = sorted({path.name for path in own} - read)
            expect(f"every one of them is a text the check of the arms reads for that arm ({unjudged})",
                   own != [] and unjudged == [])
        stage = pathlib.Path(tmp) / "stage"
        (stage / "include" / "zext").mkdir(parents=True)
        (stage / "config").mkdir()
        (stage / "include" / "pinned_ext.h").write_text("/* under ZEXT_FEATURE_* */\n", encoding="utf-8")
        (stage / "include" / "zext" / "a.h").write_text("/* Part of pinned_ext.h. */\n", encoding="utf-8")
        (stage / "config" / "s.json").write_text(
            '{"$comment": "The keywords prefixed `x-zext-` are rules.", "x-zext-range": [0, 1]}\n', encoding="utf-8")
        own_rule = shipped_names.Rule(own=("pinned_pico",))
        expect("a package's headers and configuration documents in its own names hold nothing a packaged "
               "file must not", shipped_text_findings(stage, own_rule, renamed) == [])
        (stage / "include" / "zext" / "b.h").write_text(
            " * Part of zext.h, with what wz adds\n * (`vendor/zenoh-pico/CMakeLists.txt` @\n", encoding="utf-8")
        (stage / "config" / "t.json").write_text('{"x-wz-range": [0, 1]}\n', encoding="utf-8")
        found = [finding.split(": ")[:2] for finding in shipped_text_findings(stage, own_rule, renamed)]
        expect(f"wz's header by its default name in a renamed package and a source directory in a header, "
               f"and a schema keyword in the core's name, are findings ({found})",
               found == [["include/zext/b.h", shipped_names.ABSENT_KIND],
                         ["include/zext/b.h", shipped_names.SOURCE_DIRECTORY_KIND],
                         ["config/t.json", "an internal name"]])
        default = pathlib.Path(tmp) / "default"
        (default / "include").mkdir(parents=True)
        (default / "include" / "zext.h").write_text("/* zext.h, the library wz_capi_pico */\n", encoding="utf-8")
        expect("a package of the default names carries wz's header and library by those names",
               shipped_text_findings(default, shipped_names.Rule(own=(LIBRARY,)), Naming()) == [])

    # The texts of a package's source, held without a build (`--check`): a header whose comments
    # give a log module in the core's name and an example's configuration whose comment names the
    # core each refuse the package `--build` makes, in either naming.
    node_red = (' * The module of a record: "wz::link" for a link\'s end and an endpoint that\n'
                ' * came to no link, "wz::log" for the dropped\n')
    example_red = "// zenoh-c program; the zext member is wz's: the profile and the policies.\n"
    with tempfile.TemporaryDirectory() as tmp:
        for index, (label, naming) in enumerate(CHECK_NAMINGS):
            stage = pathlib.Path(tmp) / f"naming-{index}"
            (stage / "include" / "zext").mkdir(parents=True)
            (stage / "examples").mkdir()
            # The package's own words, in every text: its library, its header, its licence.
            (stage / "include" / naming.ext_header).write_text(
                f"/* SPDX-License-Identifier: {CHECK_LICENSING.spdx_id} */\n"
                f"/* {naming.ext_header}, the library {naming.library}.dll and {naming.ext_library}.dll, "
                f"built by {naming.crate}; {CHECK_LICENSING.notice_name} */\n", encoding="utf-8")
            node = stage / "include" / "zext" / "node.h"
            example = stage / "examples" / "config_file.json5"
            node.write_text(' * The module of a record: "link" for a link\'s end\n', encoding="utf-8")
            example.write_text("// zenoh-c program; the zext member is the library's.\n", encoding="utf-8")
            expect(f"texts in {label} that name the package by its own words alone hold nothing "
                   f"({source_text_findings(stage, naming, CHECK_LICENSING)})",
                   source_text_findings(stage, naming, CHECK_LICENSING) == [])
            (stage / "README.md").write_text("Each door of the library.\n", encoding="utf-8")
            (stage / "include" / "zenoh-pico").mkdir()
            (stage / "include" / "zenoh-pico" / "api.h").write_text("/* a door */\n", encoding="utf-8")
            found = source_text_findings(stage, naming, CHECK_LICENSING)
            expect(f"a word of the core's design in a text the core writes is a finding in {label}, and in "
                   f"zenoh-pico's headers none ({found})",
                   [f.split(": ")[:2] for f in found] == [["README.md:1", shipped_names.DESIGN_WORD_KIND]])
            (stage / "README.md").write_text("Each session runs on the coop engine.\n", encoding="utf-8")
            found = [f.split(": ")[:2] for f in source_text_findings(stage, naming, CHECK_LICENSING)]
            expect(f"a word of the core's implementation in a text the core writes is a finding in {label} ({found})",
                   found == [["README.md:1", shipped_names.IMPLEMENTATION_WORD_KIND]] * 2)
            (stage / "README.md").unlink()
            node.write_text(node_red, encoding="utf-8")
            example.write_text(example_red, encoding="utf-8")
            found = [finding.split(": ")[:2] for finding in source_text_findings(stage, naming, CHECK_LICENSING)]
            expect(f"a log module and an example's comment in the core's name are findings in {label} ({found})",
                   sorted(found) == [["examples/config_file.json5", shipped_names.CORE_NAME_KIND]]
                   + [["include/zext/node.h", shipped_names.CORE_NAME_KIND]] * 2)
        renamed_stage = pathlib.Path(tmp) / "naming-1"
        (renamed_stage / "include" / "zext" / "node.h").write_text(
            "/* Part of zext.h; wz_capi_pico.dll */\n", encoding="utf-8")
        (renamed_stage / "examples" / "config_file.json5").write_text("{}\n", encoding="utf-8")
        found = [finding.split(": ")[:2]
                 for finding in source_text_findings(renamed_stage, CHECK_NAMINGS[1][1], CHECK_LICENSING)]
        expect(f"wz's header and library by their default names are findings in a package of other names ({found})",
               sorted(found) == sorted([["include/zext/node.h", shipped_names.ABSENT_KIND],
                                        ["include/zext/node.h", shipped_names.CORE_NAME_KIND]]))
    expect("--check stages the texts in the default names and a pinning repository's, under no licence of the core's",
           [naming for _, naming in CHECK_NAMINGS][0] == Naming()
           and all(naming.library != LIBRARY and naming.crate != LIB_CRATE and naming.ext_header != DEFAULT_EXT_HEADER
                   and naming.ext_library != EXT_LIBRARY for _, naming in CHECK_NAMINGS[1:])
           and not shipped_names.core_names(" ".join(CHECK_LICENSING.own)))
    expect("the libraries' build is given the maker's copyright line, by the name the core's build script reads",
           licensing_env(licensing) == {COPYRIGHT_ENV: "Copyright (c) 2026 a maker"}
           and f'pub const PICO_COPYRIGHT_ENV: &str = "{COPYRIGHT_ENV}";'
           in (CRATES / "wz-cdylib-build" / "src" / "pico.rs").read_text(encoding="utf-8")
           and f'pub const PICO_CORE_NAME_ENV: &str = "{CORE_NAME_ENV}";'
           in (CRATES / "wz-cdylib-build" / "src" / "pico.rs").read_text(encoding="utf-8"))
    rest, given = licensing_selection(["--arch", "x64", "--license-file", "/p/LICENSE", "--notice-name", "Pinned Pico",
                                       "--spdx-id", "LicenseRef-pinned OR MIT", "--license-file", "/p/NOTICE.txt",
                                       "--copyright", "Copyright (c) 2026 a maker"])
    expect("the licence options are taken out of --build's and give the package's licence, its files in order",
           rest == ["--arch", "x64"] and given.names == licensing.names and given.own == licensing.own
           and given.files[0].is_absolute())
    full = ["--license-file", "/p/LICENSE", "--notice-name", "N", "--spdx-id", "MIT", "--copyright", "C"]
    for words, why in (([], "the packager has none of its own"),
                       (full[2:], "--license-file not given"),
                       (full[:6], "--copyright not given"),
                       (full + ["--spdx-id", "MIT"], "once unless"),
                       (full + ["--license-file"], "with its value"),
                       (full + ["--license-file", "/q/README.md"], "does not read as the name of a licence file"),
                       (full + ["--license-file", "/q/LICENSE"], "under one name"),
                       (full[:5] + ["MIT; rm"] + full[6:], "not an SPDX licence expression"),
                       (full[:3] + ["two\nlines"] + full[4:], "one line of text"),
                       (full[:7] + [" padded"], "one line of text")):
        try:
            licensing_selection(words)
            expect(f"{words} is refused", False)
        except Refusal as err:
            expect(f"{words} is refused, saying why ({err})", why in str(err))
    expect("a text of the core is packaged with the package's licence and copyright in its tags, whatever comments "
           "them, and nothing else of it changes",
           licensed_text("/*\n * SPDX-License-Identifier: LicenseRef-core\n * SPDX-FileCopyrightText: (c) core\n */\n"
                         "# SPDX-License-Identifier: A OR B\r\n/* SPDX-License-Identifier: C */\nbody SPDX\n", licensing)
           == "/*\n * SPDX-License-Identifier: LicenseRef-pinned OR MIT\n * SPDX-FileCopyrightText: Copyright (c) "
           "2026 a maker\n */\n# SPDX-License-Identifier: LicenseRef-pinned OR MIT\r\n"
           "/* SPDX-License-Identifier: LicenseRef-pinned OR MIT */\nbody SPDX\n")
    expect("the usage notes name the package's licence files, its expression and its name where they mark them",
           licensed_notes("SPDX-License-Identifier: X\n| <!-- licence: files --> | the licence |\n"
                          "<!-- licence: name --> is under `<!-- licence: spdx -->`.\n", licensing)
           == "SPDX-License-Identifier: LicenseRef-pinned OR MIT\n| `LICENSE`, `NOTICE.txt` | the licence |\n"
           "Pinned Pico is under `LicenseRef-pinned OR MIT`.\n")
    # Not `notes`: the release notes' checks below read the notes made above under that name.
    for marked, why in (("no licence here\n", "nowhere"),
                        ("<!-- licence: files --> <!-- licence: holder -->\n", "names nothing")):
        try:
            licensed_notes(marked, licensing)
            expect(f"notes {marked!r} are refused", False)
        except Refusal as err:
            expect(f"notes {marked!r} are refused, saying why ({err})", why in str(err))
    readme = licensed_notes(named_text(arm_text((maker_notes / USAGE_NOTES_FILE).read_text(encoding="utf-8"), True),
                                       Naming()), licensing)
    expect("the package's usage notes name its maker's licence and not the one their tags state",
           "`LICENSE`, `NOTICE.txt`" in readme and "Pinned Pico" in readme
           and "LicenseRef-pinned OR MIT" in readme and "LicenseRef-core" not in readme
           and "(c) the core" not in readme)
    history = {"revisions": [{"revision": 1, "major": 1, "records": None, "summary": "The first.\n"},
                             {"revision": 2, "major": 1, "records": None,
                              "summary": "It moved to 2 when the size of a pool's slot became its\n"
                                         "object's own. A program built against 1 reads it wrongly.\n"}],
               "corrections": [{"revision": 2, "records": None, "reason": "why\n", "approved_by": "x",
                                "summary": "It moved to 2 when a pool's slot took its object's own size,\n"
                                           "which a program built against 1 reads wrongly.\n"}]}
    summaries = revision_summaries(history)
    expect(f"the history is what each revision says to a reader, its correction applied, whole and as its "
           f"words alone, a short one left out ({summaries})",
           summaries == ["it moved to 2 when a pool s slot took its object s own size which a program built "
                         "against 1 reads wrongly"])
    with tempfile.TemporaryDirectory() as tmp:
        stage = pathlib.Path(tmp)
        (stage / "include").mkdir()
        (stage / "include" / "a.h").write_text("/* It moved to 2 when a pool's slot took its object's own\n"
                                               " * size, which a program built against 1 reads wrongly. */\n",
                                               encoding="utf-8")
        (stage / "README.md").write_text("It moved to 2 when a pool's slot took its object's own size.\n",
                                         encoding="utf-8")
        (stage / "lib.dll").write_bytes(b"\xff\xfe It moved to 2")
        found = revision_history_findings(stage, summaries)
        expect(f"a staged text that says what a revision says, wrapped in a comment's stars, is a finding, and "
               f"one sentence of it or a file that is no text is not ({found})",
               len(found) == 1 and found[0].startswith("include/a.h: says what a revision of the ABI says"))
        (stage / "include" / "a.h").write_text("/* Rit moved to 2 when a pool's slot took its object's own size, "
                                               "which a program built against 1 reads wrongly. */\n",
                                               encoding="utf-8")
        expect("a summary is matched by whole words", revision_history_findings(stage, summaries) == [])
    expect("--check holds the staged texts to the register's history",
           len(revision_summaries(abi_register.corrected_register(ROOT))) > 0)
    # The history above is read with the pending records of the tree, and a tree with none shows the
    # audit no read of them; the files a landing generates from a register are read up to the first
    # that is not as its pending records would have it. Red where the declaration leaves one out.
    records = [abi_register.PICO_REGISTER.as_posix(), (abi_register.PENDING / "lane.toml").as_posix()]
    records += [path.as_posix()
                for family, (_, stated) in zip(abi_register.FAMILIES, abi_register.stated_registers(ROOT).values())
                for path in abi_register.generated(stated, family)]
    expect("the selftest declares the registers, the pending records and the generated files it reads",
           all(any(git_tree.glob_regex(glob).fullmatch(record) for glob in ARM_READS["--selftest"]
                   if isinstance(glob, str)) for record in records))
    arm_notes = "a\n<!-- arm: multi-threaded -->\nm\n<!-- arm: end -->\nb\n<!-- arm: single-threaded -->\ns\n<!-- arm: end -->\n"
    expect("the notes of a package keep its arm's passages, without their markers, and drop the other's",
           arm_text(arm_notes, True) == "a\nm\nb\n" and arm_text(arm_notes, False) == "a\nb\ns\n"
           and arm_text("plain\n", True) == "plain\n")
    for broken, why in (("<!-- arm: threaded -->\nx\n<!-- arm: end -->\n", "no threading arm"),
                        ("<!-- arm: multi-threaded -->\nx\n", "without its other marker"),
                        ("x\n<!-- arm: end -->\n", "without its other marker")):
        try:
            arm_text(broken, True)
            expect(f"notes with {broken!r} are refused", False)
        except Refusal as err:
            expect(f"notes with {broken!r} are refused, saying why ({err})", why in str(err))
    written = (maker_notes / USAGE_NOTES_FILE).read_text(encoding="utf-8")
    expect("the usage notes speak of each arm in passages of their own, and a package of either keeps "
           "the passages of its arm alone",
           all("<!-- arm:" not in arm_text(written, multi) for multi in (True, False))
           and arm_text(written, True) != arm_text(written, False))
    written_notes = (maker_notes / RELEASE_NOTES_FILE).read_text(encoding="utf-8")
    expect("the written release notes leave each part a build writes to its statement, once, and speak of "
           "no arm themselves: the arm is the statement's",
           [found.group(1) for found in BUILD_MARK_RE.finditer(written_notes)] == list(BUILD_PARTS)
           and arm_text(written_notes, True) == arm_text(written_notes, False) == written_notes)
    for marked, why in (("<!-- build: nothing -->\n", "no part"),
                        ("<!-- build: limits -->\n<!-- build: limits -->\n", "twice")):
        try:
            written_with_build(marked, {part: [] for part in BUILD_PARTS})
            expect(f"notes marked {marked!r} are refused", False)
        except Refusal as err:
            expect(f"notes marked {marked!r} are refused, saying why ({err})", why in str(err))
    expect("a part with no line leaves nothing where it was marked, and a part's lines stand in its place",
           written_with_build("a\n<!-- build: checked -->\nb\n", {"checked": []}) == "a\nb\n"
           and written_with_build("a\n<!-- build: checked -->\n", {"checked": ["x", "y"]}) == "a\nx\ny\n")
    for words, why in (([NOTES_OPTION], "with the directory"), ([NOTES_OPTION, str(maker_notes)] * 2, "once")):
        try:
            notes_selection(words)
            expect(f"{words} is refused", False)
        except Refusal as err:
            expect(f"{words} is refused, saying why ({err})", why in str(err))
    expect("the notes' directory is taken out of the options, the rest left as they are, and none given is no notes",
           notes_selection(["--arch", "x64", NOTES_OPTION, str(maker_notes)]) == (["--arch", "x64"], maker_notes.resolve())
           and notes_selection(["--arch", "x64"]) == (["--arch", "x64"], None))
    with tempfile.TemporaryDirectory() as tmp:
        for name in NOTES_FILES:
            lacking = pathlib.Path(tmp) / f"without-{name}"
            lacking.mkdir()
            for other in NOTES_FILES:
                if other != name:
                    shutil.copy(maker_notes / other, lacking / other)
            try:
                notes_selection([NOTES_OPTION, str(lacking)])
                expect(f"a notes directory without {name} is refused", False)
            except Refusal as err:
                expect(f"a notes directory without {name} is refused, naming it and no other ({err})",
                       f"no {name}" in str(err) and all(f"no {other}" not in str(err)
                                                         for other in NOTES_FILES if other != name))
        try:
            notes_selection([NOTES_OPTION, str(pathlib.Path(tmp) / "absent")])
            expect("a notes directory that is not there is refused", False)
        except Refusal as err:
            expect(f"a notes directory that is not there is refused, naming both files ({err})",
                   all(f"no {name}" in str(err) for name in NOTES_FILES))
        without = pathlib.Path(tmp) / "staged"
        stage_source_texts(without, Naming(), CHECK_LICENSING, True, None, None)
        expect("a staging without notes carries neither the usage nor the release notes, and the rest of its texts",
               not any((without / name).exists() for name in NOTES_FILES)
               and (without / "include" / DEFAULT_EXT_HEADER).is_file() and any((without / "examples").glob("*.c")))
        expect("a build adds its release notes when its maker gives notes, and none when it gives none",
               RELEASE_NOTES_FILE in build_added_files(Naming(), CHECK_LICENSING, maker_notes)
               and RELEASE_NOTES_FILE not in build_added_files(Naming(), CHECK_LICENSING, None))
        register_summaries = revision_summaries(abi_register.corrected_register(ROOT))
        judged, stagings = staged_text_findings(maker_notes, register_summaries)
        expect(f"--check with notes stages them in every naming and arm and judges them, finding nothing in "
               f"notes that hold nothing a package is refused for ({judged})",
               stagings == 2 * len(CHECK_NAMINGS)
               and not [finding for finding in judged if any(name in finding for name in NOTES_FILES)])
        refused_notes = pathlib.Path(tmp) / "refused"
        shutil.copytree(maker_notes, refused_notes)
        with (refused_notes / USAGE_NOTES_FILE).open("a", encoding="utf-8") as usage:
            usage.write("Each door of the library.\n")
        judged, _ = staged_text_findings(refused_notes, register_summaries, CHECK_NAMINGS[:1])
        expect(f"--check with notes finds in them what a package is refused for ({judged})",
               any(finding.startswith(f"{USAGE_NOTES_FILE}:") and shipped_names.DESIGN_WORD_KIND in finding
                   for finding in judged))
    shipped_multi, shipped_single = package_examples(True), package_examples(False)
    expect("a package of the multi-threaded arm carries the examples and the program-supplied transport, "
           "one of the single-threaded arm the program of one session per process, run in its two roles, and "
           "the examples of both arms",
           TRANSPORT_EXAMPLE in shipped_multi and EXAMPLES_DIR / "periodic.c" in shipped_multi
           and SINGLE_THREAD_EXAMPLE not in shipped_multi
           and shipped_single == [*sorted(BOTH_ARMS_EXAMPLES), SINGLE_THREAD_EXAMPLE]
           and set(BOTH_ARMS_EXAMPLES) <= set(shipped_multi)
           and all(path.is_file() for path in shipped_multi + shipped_single)
           and set(PAIRED_EXAMPLES) == {SINGLE_THREAD_EXAMPLE.name})
    # A package carries the examples its build compiles and no other. Each states the capabilities
    # whose functions it calls (` * requires: <id>`, one a line), which the headers it is compiled
    # against declare those functions under; a build without one of them leaves it out and its notes
    # say why, and the package's check refuses a packaged example its statement does not cover.
    expect("every program a package may carry states exactly the capabilities whose functions it calls, and "
           "a file a program reads needs none the program does not state",
           example_requirement_findings(statement_decl) == [])
    sender_only = built_statement([THREAD_SWITCH, "e2e-sender"])
    carried_lines = carries_lines(sender_only, statement_decl)
    own_rows = [cid for cid, _ in statement_rows(sender_only) if cid in own_door_capabilities(statement_decl)]
    expect("the notes name each of the library's own capabilities once, among those the build has when its "
           "statement says it has it and among those it lacks otherwise",
           own_rows and "e2e-sender" in own_rows
           and all(sum(f"`{cid}`" in line for line in carried_lines) == 1 for cid in own_rows)
           and "`e2e-sender`" in carried_lines[1] and "`e2e-receiver`" in carried_lines[2])
    expect("the capabilities a program calls the functions of are read from the headers that declare them",
           called_capabilities(program_text(EXAMPLES_DIR / "e2e.c"), statement_decl)[0]
           == {"e2e-receiver", "e2e-sender"})
    call = "void f(void) { z_declare_queryable(0, 0, 0, 0, 0); }\n"
    expect("a call of a function a switch guards needs its capability, one under the program's own condition "
           "on that switch does not, and one named in a comment or a message is no call",
           called_capabilities(call, statement_decl) == ({"queryable"}, [])
           and called_capabilities(f"#if Z_FEATURE_QUERYABLE == 1\n{call}#endif\n", statement_decl) == (set(), [])
           and called_capabilities('/* z_declare_queryable(x) */ const char *s = "z_declare_queryable(";\n',
                                   statement_decl) == (set(), []))
    trimmed = built_statement([THREAD_SWITCH, "multicast-transport", "time-base", "session-step", "app-transport",
                               "config-document", "config-policy", "query", "queryable"])
    trimmed_shipped, trimmed_left = build_examples(True, trimmed)
    expect("a build without end-to-end protection, supervision, instances, the replay cache and open tables "
           "leaves out the examples of them, each with the capabilities it lacks, and carries the rest",
           trimmed_left == {"e2e.c": ["e2e-receiver", "e2e-sender"],
                            "history.c": ["e2e-receiver", "e2e-sender", "replay-cache"],
                            "keyed.c": ["instance-key"], "open_table.c": ["open-table", "open-table-tool"],
                            "supervision.c": ["e2e-supervision"]}
           and sorted(path.name for path in trimmed_shipped)
           == sorted(path.name for path in shipped_multi
                     if path.name not in ("e2e.c", "history.c", "keyed.c", "open_table.c", "supervision.c")))
    expect("a build of every capability the examples call leaves none out",
           build_examples(True, built_statement(
               [THREAD_SWITCH, "time-base", "session-step", "app-transport", "config-document", "config-policy",
                "query", "queryable", "e2e-sender", "e2e-receiver", "e2e-supervision", "instance-key",
                "replay-cache", "open-table", "open-table-tool"]))[1] == {})
    expect("one example of the single-threaded arm needs nothing a build of that arm may lack, and a build with "
           "the step carries the group's beside it, with the headers it includes",
           build_examples(False, built_statement([]))
           == ([SINGLE_THREAD_EXAMPLE], {"group_cycle.c": ["session-step"]})
           and build_examples(False, built_statement(["session-step"])) == (shipped_single, {}))
    trimmed_notes = release_notes(release_notes_template(True, licensing, maker_notes), {
        "name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": True,
        "toolchain": {"rustc": "rustc 1.0.0"}, "target": "x86_64-pc-windows-msvc", "profile": "release",
        "features": ["std"], "statement": trimmed, "abi_major": 1})
    expect("the notes of a build that leaves examples out name each with what the build lacks of it",
           "e2e.c (`e2e-receiver`, `e2e-sender`)" in trimmed_notes
           and "keyed.c (`instance-key`)" in trimmed_notes and "`periodic.c`" in trimmed_notes
           and "`e2e.c`" not in trimmed_notes)
    with tempfile.TemporaryDirectory() as tmp:
        carried = pathlib.Path(tmp)
        (carried / "examples").mkdir()
        shutil.copy(EXAMPLES_DIR / "e2e.c", carried / "examples" / "e2e.c")
        shutil.copy(EXAMPLES_DIR / "periodic.c", carried / "examples" / "periodic.c")
        found = example_findings(carried, trimmed)
        expect("a package that carries an example of a capability its statement lacks is refused, by the "
               "example and the capability",
               len(found) == 1 and "examples/e2e.c" in found[0] and "`e2e-sender`" in found[0])
        expect("a package whose statement covers every example it carries is not",
               example_findings(carried, built_statement([THREAD_SWITCH, "e2e-sender", "e2e-receiver"])) == [])
    with tempfile.TemporaryDirectory() as tmp:
        shipped_tree = pathlib.Path(tmp)
        (shipped_tree / "include" / "zenoh-pico").mkdir(parents=True)
        (shipped_tree / "examples").mkdir()
        (shipped_tree / "include" / "zext.h").write_text(
            "#if defined(ZEXT_FEATURE_FOO) && ZEXT_FEATURE_FOO == 1\nint zext_foo(void);\n#endif\n"
            "#if Z_FEATURE_BAR == 1\nint z_bar(void);\n#endif\nint z_open(void);\n", encoding="utf-8")
        (shipped_tree / "examples" / "a.c").write_text(
            "int main(void) { z_open(); zext_foo();\n#if Z_FEATURE_BAR == 1\nz_bar();\n#endif\nreturn 0; }\n",
            encoding="utf-8")
        config = shipped_tree / "include" / "zenoh-pico" / "config.h"
        config.write_text("#define ZEXT_FEATURE_FOO 0\n#define Z_FEATURE_BAR 0\n", encoding="utf-8")
        off = config_off_findings(shipped_tree)
        expect("an example that calls a function its package's config.h has off is found, and one it calls "
               "under its own condition on that switch is not",
               len(off) == 1 and "examples/a.c" in off[0] and "zext_foo (ZEXT_FEATURE_FOO)" in off[0]
               and "z_bar" not in off[0])
        config.write_text("#define ZEXT_FEATURE_FOO 1\n#define Z_FEATURE_BAR 0\n", encoding="utf-8")
        expect("an example whose functions its package's config.h has on is not",
               config_off_findings(shipped_tree) == [])
        (shipped_tree / "README.md").write_text(
            "See `examples/`, `zext.h`, `include/zenoh-pico/config.h`, `manual.md` and `guide/`.\n",
            encoding="utf-8")
        (shipped_tree / "RELEASE-NOTES.md").write_text("Read `include\\zext.h`.\n", encoding="utf-8")
        staged_whole = shipped_tree / "whole"
        full = built_statement([THREAD_SWITCH, DIGEST_DOOR, CATALOG_DOOR, "multicast-transport", "config-limits"],
                               {"PICO_MULTICAST_BATCH_BYTES": 8192})
        stage_source_texts(staged_whole, Naming(), CHECK_LICENSING, True, full, maker_notes)
        for rel in build_added_files(Naming(), CHECK_LICENSING, maker_notes):
            (staged_whole / rel).parent.mkdir(parents=True, exist_ok=True)
            (staged_whole / rel).touch()
        (staged_whole / "RELEASE-NOTES.md").write_text(release_notes(release_notes_template(True, CHECK_LICENSING, maker_notes), {
            "name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": True,
            "toolchain": {"rustc": "rustc 1.0.0"}, "target": "x86_64-pc-windows-msvc", "profile": "release",
            "features": ["std"], "statement": full, "abi_major": checkout_abi_major()}), encoding="utf-8")
        expect("every file the usage and the release notes of a package name, the parts its build writes "
               f"among them, is one the package carries ({reference_findings(staged_whole)})",
               reference_findings(staged_whole) == [])
        expect("the notes' names of files the package does not carry are found, and the rest are not",
               reference_findings(shipped_tree) == ["README.md names `manual.md`, which the package does not carry",
                                                    "README.md names `guide/`, which the package does not carry"])
    # A package carries a configuration document only where its build has the capability a program
    # reads it through, so a build without the catalog carries no catalog sample nor its schema; its
    # notes list what it carries and its own check refuses a document its build has no door for.
    everything = ["config/config.schema.json", "config/message-catalog.sample.json5",
                  "config/message-catalog.schema.json"]
    with tempfile.TemporaryDirectory() as tmp:
        stated_as = {"bare": built_statement([THREAD_SWITCH]),
                     "catalog": built_statement([THREAD_SWITCH, CATALOG_DOOR]),
                     "documents": built_statement([THREAD_SWITCH, CATALOG_DOOR, CONFIG_DOCUMENT_DOOR]),
                     "check": None}
        documents_of = {}
        for label, stated in stated_as.items():
            stage = pathlib.Path(tmp) / label
            stage_source_texts(stage, Naming(), CHECK_LICENSING, True, stated, maker_notes)
            documents_of[label] = sorted(p.relative_to(stage).as_posix() for p in stage.glob("config/*"))
        expect(f"a package carries the configuration documents of the capabilities its build has, every one "
               f"where no build is named ({documents_of})",
               documents_of == {"bare": [], "catalog": everything[1:], "documents": everything, "check": everything})
        bare_notes = (pathlib.Path(tmp) / "bare" / "README.md").read_text(encoding="utf-8")
        catalog_notes = (pathlib.Path(tmp) / "catalog" / "README.md").read_text(encoding="utf-8")
        expect("the usage notes list each configuration document the package carries with the capability it is "
               "read through, and none it does not carry",
               "config/" not in bare_notes and "<!-- config:" not in bare_notes
               and f"| `{CATALOG_SAMPLE}` | a message catalog sample, which a program reads through the "
                   f"`{CATALOG_DOOR}` capability |" in catalog_notes
               and "config/config.schema.json" not in catalog_notes)
        for label in ("bare", "catalog"):
            stage = pathlib.Path(tmp) / label
            for rel in build_added_files(Naming(), CHECK_LICENSING, maker_notes):
                (stage / rel).parent.mkdir(parents=True, exist_ok=True)
                (stage / rel).touch()
        expect("the usage notes of a build with fewer documents name no file its package does not carry",
               reference_findings(pathlib.Path(tmp) / "bare") == []
               and reference_findings(pathlib.Path(tmp) / "catalog") == [])
        carrying = fixed_file_findings(pathlib.Path(tmp) / "documents", stated_as["bare"])
        expect(f"a package that carries a configuration document its build has no capability to read is refused, "
               f"by the file and the capability ({carrying})",
               carrying == [f"{fixed.rel} is read through the {fixed.capability} capability, which the build "
                            "statement states the build lacks: a package of this build does not carry it"
                            for fixed in FIXED_FILES]
               and sorted(fixed.rel for fixed in FIXED_FILES) == everything)
        missing = fixed_file_findings(pathlib.Path(tmp) / "bare", stated_as["documents"])
        expect(f"a package that lacks a configuration document its build reads is refused ({missing})",
               missing == [f"no {fixed.rel}, which a program of this build reads through its {fixed.capability} "
                           "capability" for fixed in FIXED_FILES])
        expect("a package that carries the configuration documents of its build's capabilities and no other is not "
               "refused",
               all(fixed_file_findings(pathlib.Path(tmp) / label, stated_as[label]) == []
                   for label in ("bare", "catalog", "documents")))
    expect("the check program is said to read the catalog sample only where the package carries it",
           any(CATALOG_SAMPLE.replace("/", "\\") in line for line in checked_lines(built_statement([CATALOG_DOOR])))
           and checked_lines(built_statement([CONFIG_DOCUMENT_DOOR])) == [])
    for rows_marked, why in (("| a |\n", "0 times"), (CONFIG_ROWS_MARK * 2, "2 times"),
                             (CONFIG_ROWS_MARK + "<!-- config: other -->\n", "names nothing")):
        try:
            config_rows(rows_marked, None)
            expect(f"notes {rows_marked!r} are refused", False)
        except Refusal as err:
            expect(f"notes {rows_marked!r} are refused, saying why ({err})", why in str(err))
    single_source = SINGLE_THREAD_EXAMPLE.read_text(encoding="utf-8")
    expect("the roles the single-threaded example is run in are the ones its source takes, and it is "
           "a program of that arm",
           all(f"{SINGLE_THREAD_EXAMPLE.stem} {role} <port>" in single_source
               for role in PAIRED_EXAMPLES[SINGLE_THREAD_EXAMPLE.name])
           and "#if Z_FEATURE_MULTI_THREAD == 0" in single_source)
    expect("a C source compiled against a package takes its name for wz's header in the include, and its prose does not",
           with_ext_header('#include "zext.h"\n#  include <zext.h>\n/* zext.h */\n', "p.h")
           == '#include "p.h"\n#  include <p.h>\n/* zext.h */\n')
    expect("a manifest's libraries and wz's header are its own, or its form's defaults",
           manifest_libraries({"form": "single"}) == (LIBRARY,)
           and manifest_libraries({"form": "split"}) == (LIBRARY, EXT_LIBRARY)
           and manifest_libraries({"form": "single", "libraries": ["pinned_pico"]}) == ("pinned_pico",)
           and manifest_ext_header({}) == DEFAULT_EXT_HEADER
           and manifest_ext_header({"headers": {"ext": "p.h"}}) == "p.h")
    for bad_manifest, call in (({"form": "single", "libraries": ["a b"]}, manifest_libraries),
                               ({"headers": {"ext": "../x.h"}}, manifest_ext_header)):
        try:
            call(bad_manifest)
            expect(f"{bad_manifest} is refused", False)
        except Refusal:
            expect(f"{bad_manifest} is refused", True)
    expect("a profile's notes name its profile, and a build without the digest's door says it has none",
           "- Profile: `host-peer-ext-admin`" in notes and "configs/" not in notes
           and "(the build has no `zext_library_get_conformance_digest()`)" in notes and "- Preset:" not in notes)
    preset_notes = release_notes("# Notes\n", {
        "name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": True, "toolchain": {"rustc": "rustc 1.0.0"},
        "target": "x86_64-pc-windows-msvc", "profile": None, "preset": "zenoh-pico", "features": ["os-host"],
        "statement": built_statement(["os-host", DIGEST_DOOR]), "abi_major": 1})
    expect("a preset's notes name the preset and no profile, and a build with the "
           "digest's door says it answers it",
           "- Preset: `zenoh-pico`, the library's default build for the preset," in preset_notes
           and "configs/" not in preset_notes
           and "- Profile:" not in preset_notes
           and "(what `zext_library_get_conformance_digest()` answers)" in preset_notes)
    # A build of fewer capabilities than the host profiles' (a pinning repository's own profile) is
    # said to carry what its statement states and nothing else: not end-to-end protection it lacks,
    # not the name of a profile it was not built from, and not a group batch its config cannot state.
    lean = built_statement([THREAD_SWITCH, "multicast-transport", "time-base"],
                           {"PICO_MULTICAST_BATCH_BYTES": 8192})
    lean_facts = {"name": "n", "version": "0.1.0", "commit": "c" * 40, "tree_clean": True,
                  "toolchain": {"rustc": "rustc 1.0.0"}, "target": "x86_64-pc-windows-msvc",
                  "profile": "release", "features": ["std"], "statement": lean, "abi_major": 1}
    lean_notes = release_notes(release_notes_template(True, licensing, maker_notes), lean_facts)
    expect("the notes of a build without end-to-end protection, supervision, instances, the catalog "
           "and the replay cache say it carries none of them",
           all(said not in lean_notes for said in ("end-to-end protection", "supervision of periodic",
                                                   "message instances", "the message catalog",
                                                   "replay cache")))
    expect("the notes name no profile the build was not built from", "host-peer-ext-admin" not in lean_notes)
    expect("the notes name the library's own capabilities the build lacks",
           "`e2e-sender`" in lean_notes and "`instance-key`" in lean_notes and "`replay-cache`" in lean_notes)
    expect("a build without config-limits is not told its config raises the group batch, and is told the "
           "batch its sessions state and the bound it holds",
           "ZEXT_CONFIG_LIMITS_KEY" not in lean_notes and "a batch of 2,048 bytes" in lean_notes
           and "8,192" in lean_notes and "`config-limits`" in lean_notes)
    limited = built_statement([THREAD_SWITCH, "multicast-transport", "config-limits"],
                              {"PICO_MULTICAST_BATCH_BYTES": 8192})
    limited_notes = release_notes(release_notes_template(True, licensing, maker_notes), {**lean_facts, "statement": limited})
    expect("a build with config-limits is told its config states the group batch up to the build's bound",
           "up to 8,192" in limited_notes and "ZEXT_CONFIG_LIMITS_KEY" in limited_notes)
    small = built_statement([THREAD_SWITCH, "multicast-transport"], {"PICO_MULTICAST_BATCH_BYTES": 1024})
    small_notes = release_notes(release_notes_template(True, licensing, maker_notes), {**lean_facts, "statement": small})
    expect("a build whose group batch is under zenoh-pico's default is told its own",
           "a batch of 1,024 bytes" in small_notes and "2,048" not in small_notes)
    unicast = built_statement([THREAD_SWITCH])
    expect("a build without the multicast transport is told nothing of a group's batch",
           "multicast group" not in release_notes(release_notes_template(True, licensing, maker_notes),
                                                  {**lean_facts, "statement": unicast}))
    for label, text in (("the usage notes", (maker_notes / USAGE_NOTES_FILE).read_text(encoding="utf-8")),
                        ("the release notes of a lean build", lean_notes),
                        ("the release notes of a build with config-limits", limited_notes)):
        expect(f"{label} point at no section of another document", foreign_section_findings(label, text) == [])
    expect("a pointer at a section of another document is found, and one at a section of the notes is not",
           len(foreign_section_findings("n", 'See `README.md`, "Threads and callbacks", and the manual\'s '
                                             '"Building a program".')) == 2
           and foreign_section_findings("n", '"This build" below names the target.') == [])
    expect("a build without the conformance digest and the catalog is told no check of either ran, and a "
           "build with both is told the check program held both",
           "The check program" not in lean_notes
           and "The check program holds the library to the conformance digest of `build-statement.json` and "
               "reads `config\\message-catalog.sample.json5` through it."
           in release_notes(release_notes_template(True, licensing, maker_notes),
                            {**lean_facts, "statement": built_statement([THREAD_SWITCH, DIGEST_DOOR, CATALOG_DOOR])}))
    expect("a build without gossip or scouting is told its peers are the endpoints the program configures, "
           "and one with gossip is told nothing of it",
           "(`gossip`): a session's peers are the endpoints the program configures." in lean_notes
           and "Gossip" not in release_notes(release_notes_template(True, licensing, maker_notes),
                                             {**lean_facts, "statement": built_statement([THREAD_SWITCH, "gossip"])}))
    expect("a build of the single-threaded arm is told the program steps its sessions",
           "stepped by the program, as in zenoh-pico's single-threaded arm" in release_notes(
               release_notes_template(False, licensing, maker_notes), {**lean_facts, "statement": built_statement([])}))
    # Red where what the packager writes into the notes of a build names the other arm's.
    for multi, features in ((True, [THREAD_SWITCH]), (False, [])):
        own_arm, other_arm = THREAD_WORDS[multi], THREAD_WORDS[not multi]
        written = release_notes(release_notes_template(multi, licensing, maker_notes),
                                {**lean_facts, "features": features, "statement": built_statement(features)})
        named = sorted({found.group() for found in re.finditer(capi_headers.ARM_WORDS[other_arm], written, re.I)})
        expect(f"the notes of a build of the {own_arm} arm name that arm and not the other ({named})",
               named == [] and f"{own_arm} arm" in written)

    expect("the one library's package says it is built without `std`",
           package_name("0.1.0", "p", "x64", "0123456789abc") == "wz-capi-pico-0.1.0-p-windows-x64-nostd-0123456789")
    expect("the split package says so in its name, before the standard library",
           package_name("0.1.0", "p", "x86", "0123456789abc", "split")
           == "wz-capi-pico-0.1.0-p-windows-x86-split-nostd-0123456789")
    expect("a package's name begins with its library's, so another library's package is named after it",
           package_stem(LIBRARY) == CRATE
           and package_name("0.1.0", "p", "x64", "0123456789abc", library="pinned_pico")
           == "pinned-pico-0.1.0-p-windows-x64-nostd-0123456789")
    named_manifest = {"version": "0.1.0", "profile": "p", "preset": None, "target": ARCHES["x64"][0],
                      "form": "single", "libraries": ["pinned_pico"], "built_from": {"commit": "0123456789abc"},
                      "name": "pinned-pico-0.1.0-p-windows-x64-nostd-0123456789"}
    expect("a package of another library bearing its own name everywhere has no name finding",
           manifest_name(named_manifest) == named_manifest["name"]
           and name_findings(named_manifest, named_manifest["name"], named_manifest["name"] + ".zip") == [])
    wz_named = "wz-capi-pico-0.1.0-p-windows-x64-nostd-0123456789"
    expect("a package of another library under the default library's name, in its directory or its zip, "
           "is a finding",
           name_findings(named_manifest, wz_named) == [
               f"its manifest makes it {named_manifest['name']}, and its directory is {wz_named}"]
           and name_findings(named_manifest, named_manifest["name"], wz_named + ".zip") == [
               f"its manifest makes it {named_manifest['name']}.zip, and its zip is {wz_named}.zip"]
           and len(name_findings({**named_manifest, "name": wz_named}, named_manifest["name"])) == 1)
    expect("a manifest that names no library is named after its form's first, wz's own",
           manifest_name({k: v for k, v in named_manifest.items() if k != "libraries"}) == wz_named)
    expect("a manifest that states no commit makes no name",
           name_findings({**named_manifest, "built_from": {}}, named_manifest["name"])
           == ["the manifest states no commit the package was built from"])
    expect("the ABI crate's major is read from its one constant, which states it",
           abi_major("//! text\npub const WZ_CAPI_PICO_ABI_MAJOR: u32 = 3;\n") == 3
           and checkout_abi_major() >= 1)
    for text in ("// no major\n", "pub const WZ_CAPI_PICO_ABI_MAJOR: u32 = 1;\n" * 2,
                 "pub const WZ_CAPI_PICO_ABI_MAJOR: u32 = 0;\n"):
        try:
            abi_major(text)
            expect(f"a major stated as {text!r} is refused", False)
        except Refusal:
            pass
    expect("the one library's DLL carries the ABI major, the split form's keep their link's name",
           dll_file(LIBRARY, abi_named(1)) == "wz_capi_pico-1.dll"
           and dll_file(EXT_LIBRARY, None) == f"{EXT_LIBRARY}.dll"
           and manifest_major({"form": "single", "core": {"abi_major": 1}}) == 1
           and manifest_major({"form": "split"}) is None)
    # The one rule a DLL's name follows (`dll_file`): by the minor before 1.0, by the major from it.
    for text, name in (("0.1.0", "x-0_1.dll"), ("0.2.3", "x-0_2.dll"), ("0.10.0", "x-0_10.dll"),
                       ("1.0.0", "x-1.dll"), ("1.2.3", "x-1.dll"), ("2.0.7", "x-2.dll")):
        expect(f"a DLL named by the product version {text} is {name}", dll_file("x", product_version(text)) == name)
    expect("a DLL's name holds no dot but its extension's, whatever the version it is named by",
           all(dll_file("x", version).count(".") == 1 and dll_file("x", version).endswith(".dll")
               for version in (product_version("0.0.0"), product_version("0.65535.1"), product_version("1.2.3"),
                               product_version("65535.0.0"), abi_named(1), abi_named(12))))
    expect("the default, the ABI major, is named through the same rule",
           abi_named(3) == ProductVersion(3, 0, 0) and dll_file("x", abi_named(3)) == "x-3.dll"
           and dll_tag(abi_named(3)) == "3")
    expect("a product version reads back as it was written",
           product_version("0.12.3") == ProductVersion(0, 12, 3) and product_version("0.12.3").text == "0.12.3"
           and product_version("65535.65535.65535").text == "65535.65535.65535")
    for bad in ("", "1", "1.2", "1.2.3.4", "1.2.", ".1.2", "1..2", "01.2.3", "1.02.3", "1.2.03", "1.2.3-rc1",
                "1.2.3+b", "v1.2.3", "-1.2.3", "+1.2.3", " 1.2.3", "1.2.3 ", "a.b.c", "65536.0.0", "0.65536.0",
                "0.0.65536", "\u0661.0.0"):
        try:
            product_version(bad)
            expect(f"{bad!r} is refused as a product version", False)
        except Refusal:
            pass
    cdylib_build = (CRATES / "wz-cdylib-build" / "src" / "pico.rs").read_text(encoding="utf-8")
    expect("the core's build is given the product version by the name its build script reads, which "
           "reads it to the same bound",
           f'pub const PICO_PRODUCT_VERSION_ENV: &str = "{PRODUCT_VERSION_ENV}";' in cdylib_build
           and f"pub const VERSION_PART_MAX: u32 = 0x{VERSION_PART_MAX:X};"
           in (CRATES / "wz-cdylib-build" / "src" / "dll_name.rs").read_text(encoding="utf-8"))
    expect("a build is given the product version named, and none where none is named, whatever the "
           "caller's environment holds",
           product_env({"A": "1", PRODUCT_VERSION_ENV: "9.9.9"}, product_version("0.1.0"))
           == {"A": "1", PRODUCT_VERSION_ENV: "0.1.0"}
           and product_env({"A": "1", PRODUCT_VERSION_ENV: "9.9.9"}, None) == {"A": "1"})
    versioned = Naming(library="x", crate="x-lib", product_version=ProductVersion(0, 1, 0))
    expect("a product version that is the building crate's names the one library, and none is no refusal",
           product_version_refusal(versioned, "single", "0.1.0") is None
           and product_version_refusal(Naming(), "split", "9.9.9") is None)
    expect("a product version that is not the building crate's is refused, saying both",
           "--product-version 0.1.0 is not the version 0.2.0 of x-lib"
           in (product_version_refusal(versioned, "single", "0.2.0") or ""))
    expect("a product version in the split form is refused",
           "the split form keeps the names" in (product_version_refusal(versioned, "split", "0.1.0") or ""))
    single = {"form": "single", "version": "0.1.0", "core": {"abi_major": 1}}
    expect("a manifest that states no product version names its DLL by the ABI major, one that does by it",
           manifest_named(single) == abi_named(1)
           and manifest_named({**single, "product_version": "0.1.0"}) == ProductVersion(0, 1, 0)
           and manifest_named({"form": "split"}) is None)
    for stated in ({**single, "product_version": "0.2.0"}, {**single, "product_version": "0.1"},
                   {**single, "product_version": 1}, {"form": "split", "product_version": "0.1.0"},
                   {"form": "single", "version": "0.1.0", "product_version": "0.1.0"}):
        try:
            manifest_named(stated)
            expect(f"a manifest stating {stated} is refused", False)
        except Refusal:
            pass
    expect("the usage notes name the DLL where they mark it",
           dll_notes(f"holds `{DLL_MARK}`; put `{DLL_MARK}` beside it", "x-0_1.dll")
           == "holds `x-0_1.dll`; put `x-0_1.dll` beside it"
           and package_dll(versioned) == "x-0_1.dll"
           and package_dll(Naming()) == dll_file(LIBRARY, abi_named(checkout_abi_major())))
    for text in ("no mark", f"{DLL_MARK} <!-- library: other -->"):
        try:
            dll_notes(text, "x-1.dll")
            expect(f"notes {text!r} are refused", False)
        except Refusal:
            pass
    resource = (b"\x00" * 6 + "StringFileInfo\0".encode("utf-16-le") + b"\x00\x00" * 3
                + "OriginalFilename\0".encode("utf-16-le") + b"\x00\x00" + "x-0_1.dll\0".encode("utf-16-le")
                + "ProductVersion\0".encode("utf-16-le") + "0.1.0\0".encode("utf-16-le"))
    expect("a version resource's strings are read from the image's bytes",
           version_string(resource, "OriginalFilename") == "x-0_1.dll"
           and version_string(resource, "ProductVersion") == "0.1.0"
           and version_string(resource, "InternalName") is None
           and version_string(resource + resource, "OriginalFilename") is None)
    expect("a DLL whose version resource names the packaged file is no finding, one that names "
           "another or none is",
           resource_name_findings(resource, "x-0_1.dll") == []
           and resource_name_findings(resource, "x-1.dll") == ["its version resource names it x-0_1.dll, not x-1.dll"]
           and resource_name_findings(b"MZ", "x-1.dll") == ["its version resource names it nothing, not x-1.dll"])
    for stated in ({"form": "single"}, {"form": "single", "core": {"abi_major": 0}},
                   {"form": "single", "core": {"abi_major": True}}, {"form": "single", "core": {"abi_major": "1"}}):
        try:
            manifest_major(stated)
            expect(f"a manifest of the one library stating {stated.get('core')} as its major is refused", False)
        except Refusal:
            pass
    major_two = "pub const WZ_CAPI_PICO_ABI_MAJOR: u32 = 2;\n"
    expect("the recorded majors are read from their one constant, none or ascending, and the ABI "
           "crate's own record reads",
           released_majors(major_two + "pub const WZ_CAPI_PICO_RELEASED_MAJORS: &[u32] = &[];\n") == ()
           and released_majors(major_two + "pub const WZ_CAPI_PICO_RELEASED_MAJORS: &[u32] = &[1, 2];\n")
           == (1, 2)
           and isinstance(released_majors(REVISION_RS.read_text(encoding="utf-8")), tuple))
    for listed in ("", "pub const WZ_CAPI_PICO_RELEASED_MAJORS: &[u32] = &[];\n" * 2, "&[2, 1]", "&[1, 1]",
                   "&[0]", "&[3]"):
        text = major_two + (listed if not listed.startswith("&[") else
                            f"pub const WZ_CAPI_PICO_RELEASED_MAJORS: &[u32] = {listed};\n")
        try:
            released_majors(text)
            expect(f"recorded majors written as {listed!r} are refused", False)
        except Refusal:
            pass
    expect("the ABI crate's revision is read from its one constant, which states it",
           abi_revision("//! text\npub const WZ_CAPI_PICO_ABI_REVISION: u32 = 7;\n") == 7
           and abi_revision(REVISION_RS.read_text(encoding="utf-8")) >= 1)
    for text in ("// no revision\n", "pub const WZ_CAPI_PICO_ABI_REVISION: u32 = 1;\n" * 2):
        try:
            abi_revision(text)
            expect(f"a revision stated {text.count('u32')} time(s) is refused", False)
        except Refusal:
            pass
    expect("the building crate's manifest is stated by its path from the checkout, and read back",
           building_manifest(ROOT / "Cargo.toml") == "Cargo.toml"
           and manifest_crate({"crate": {"name": LIB_CRATE, "manifest": "Cargo.toml"}})
           == (LIB_CRATE, ROOT / "Cargo.toml")
           and building_manifest(ROOT.parent / "pin" / "Cargo.toml") == "../pin/Cargo.toml")
    for stated in ({}, {"crate": {"name": LIB_CRATE}}, {"crate": {"name": "", "manifest": "Cargo.toml"}},
                   {"crate": {"name": LIB_CRATE, "manifest": "/abs/Cargo.toml"}},
                   {"crate": {"name": LIB_CRATE, "manifest": "C:\\abs\\Cargo.toml"}}):
        try:
            manifest_crate(stated)
            expect(f"a manifest stating the crate {stated.get('crate')!r} is refused", False)
        except Refusal:
            pass
    expect("a manifest's form is read", form_of({"form": "split"}) == "split")
    for manifest in ({}, {"form": "double"}):
        try:
            form_of(manifest)
            expect(f"a manifest of form {manifest.get('form')} is refused", False)
        except Refusal:
            pass
    expect("the additional library takes the features it declares, in the list's order",
           ext_features(["std", "host-std", "replay-cache", "unstable-api", "e2e-sender"],
                        {"e2e-sender", "replay-cache", "std", "unstable-api"})
           == ["std", "replay-cache", "unstable-api", "e2e-sender"])
    expect("no option builds every width in every form",
           build_selection([]) == (list(ARCHES), list(FORMS)))
    expect("an option narrows its axis only",
           build_selection(["--form", "split"]) == (list(ARCHES), ["split"])
           and build_selection(["--form", "single", "--arch", "x86"]) == (["x86"], ["single"])
           and build_selection(["--arch", "x86"]) == (["x86"], list(FORMS)))
    for options in (["--form"], ["--form", "split", "--form", "single"], ["--arch", "arm64"],
                    ["--form", "double"], ["--target", "x"], ["--stdlib", "nostd"], ["--stdlib", "std"]):
        try:
            build_selection(options)
            expect(f"--build {' '.join(options)} is refused", False)
        except Refusal:
            pass
    expect("a preset's package is made in the package form alone, every width when none is named",
           build_selection([], RELEASE_FORMS) == (list(ARCHES), ["single"])
           and build_selection(["--arch", "x64"], RELEASE_FORMS) == (["x64"], ["single"]))
    try:
        build_selection(["--form", "split"], RELEASE_FORMS)
        expect("the split form of a preset's package is refused", False)
    except Refusal:
        pass

    # Red if a type check that fails is told by cargo's word that something did, or its words do not go on.
    words = "error[E0080]: evaluation panicked: too wide\n  --> w/src/lib.rs:2:9\nerror: could not compile `w` (lib)\n"
    with contextlib.redirect_stderr(io.StringIO()) as went_on:
        told = cargo_checked([sys.executable, "-c", "import sys; sys.stderr.write(sys.argv[1]); sys.exit(101)", words], {})
    expect("a failed type check is told by the compiler's first error and its place", told == (
        101, "error[E0080]: evaluation panicked: too wide --> w/src/lib.rs:2:9") and went_on.getvalue() == words)

    # A profile's type checks: each build of each library of the form, composed as its link is.
    root = pathlib.Path("/t")
    slot = ["--config", "patch.crates-io.slot.path='/pkg/face'"]
    single = type_check_commands(["os-host", "door"], {"WZ_LIMIT_X": "3"}, {"WZ_LIMIT_Y": "4"}, {"door"},
                                 "i686-pc-windows-msvc", "single", root, slot)
    expect("the single form is checked once for each build, the core alone",
           [what for what, _, _ in single] == [f"{LIB_CRATE} {where}" for where, _ in NOSTD_BUILDS])
    checked = {what: (cmd, env) for what, cmd, env in single}
    release_cmd, release_env = checked[f"{LIB_CRATE} release"]
    expect("the `release` check is the library's build command with check in the place of the link",
           release_cmd == capi_library_build.cargo_command(
               ROOT / "Cargo.toml", LIB_CRATE, "i686-pc-windows-msvc",
               [capi_library_build.NOSTD_CONFIG, TYPE_CHECK_CONFIG,
                *(unbuilt_config("i686-pc-windows-msvc", links) for _, links in UNBUILT_LINKS)],
               library_args(["os-host", "door"], patches=slot),
               profile=NOSTD_PROFILE, tool="check", target_dir=root / TYPE_CHECK_DIR))
    expect("the `release` check carries the profile's environment alone",
           release_env == {"WZ_LIMIT_X": "3"})
    expect("a warning is an error by a configuration key, so no RUSTFLAGS replaces the configuration's flags",
           all(TYPE_CHECK_CONFIG in cmd and "RUSTFLAGS" not in env for _, cmd, env in single)
           and "'-D', 'warnings'" in TYPE_CHECK_CONFIG)
    # The shipped library on a platform: red if a check of Linux lets a warning by, for its table names Windows.
    linux = type_check_commands(["os-host", "door"], {}, {}, {"door"}, "i686-unknown-linux-gnu", "single", root, [])
    expect("a check of the other family states its warnings where that family reads them",
           all("target.'cfg(unix)'.rustflags = ['-D', 'warnings']" in cmd and TYPE_CHECK_CONFIG not in cmd
               and unbuilt_config("i686-unknown-linux-gnu", links) in cmd for _, cmd, _ in linux for _, links in UNBUILT_LINKS))
    platforms = {"platforms": [{"id": "linux-x86-glibc", "triple": "i686-unknown-linux-gnu"}]}
    expect("the shipped library is checked for the platform's own triple",
           shipped_target(platforms, "linux-x86-glibc") == "i686-unknown-linux-gnu")
    try:
        shipped_target(platforms, "linux-x86")
        expect("a platform with no row is refused", False)
    except Refusal:
        pass
    expect("the shipped library is the multi-threaded one", SHIPPED_PROFILE in RELEASE_PROFILES
           and SHIPPED_PROFILE in THREAD_ARMS.values())
    split = type_check_commands(["os-host", "door"], {"WZ_POLICY_A": "on"}, {"WZ_LIMIT_Y": "4"}, {"door"},
                                "x86_64-pc-windows-msvc", "split", root, slot)
    expect("the split form checks the core and the additional library in each build",
           [what for what, _, _ in split] == [f"{crate} {where}" for where, _ in NOSTD_BUILDS
                                              for crate in (LIB_CRATE, EXT_CRATE)])
    expect("the split form's core and additional library are checked with its cfg",
           all(APART_CONFIG in cmd for _, cmd, _ in split) and all(APART_CONFIG not in cmd for _, cmd, _ in single))
    ext_cmd = next(cmd for what, cmd, _ in split if what == f"{EXT_CRATE} release")
    expect("the additional library is checked with the list's features it declares alone",
           ext_cmd[ext_cmd.index("--features") + 1] == "door" and "--no-default-features" in ext_cmd)
    # Red where a check leaves the patches off: it reads the tree's empty slot and not the package's crate.
    expect("each library of the split form is checked with the patches of the profile's build",
           split != [] and all(any(cmd[at:at + len(slot)] == slot for at in range(len(cmd))) for _, cmd, _ in split))
    split_envs = {what: env for what, _, env in split}
    expect("each library of the split form is checked in its own environment, the additional "
           "library's that of the session core it links",
           split_envs[f"{EXT_CRATE} release"] == {"WZ_LIMIT_Y": "4"}
           and split_envs[f"{LIB_CRATE} release"] == {"WZ_POLICY_A": "on"})
    # The type checks (`--type-check-release`, Layer C1pw). Red if a host profile, the package
    # form or a width a package is made for leaves them.
    expect("the type checks are every host profile, for every width a package is made for, in the "
           "package form",
           release_type_checks() == (list(RELEASE_PROFILES), ["x64", "x86"], list(RELEASE_FORMS))
           and list(RELEASE_CHECK_ARCHES) == list(ARCHES)
           and [ARCHES[arch][0] for arch in RELEASE_CHECK_ARCHES] == ["x86_64-pc-windows-msvc",
                                                                       "i686-pc-windows-msvc"])
    if wz_config.kconfiglib_module() is not None:
        # The single-threaded host profile's check compiles the Windows files of the library
        # without the modules of the multi-threaded arm, so a Windows file's `use` of one of them is
        # an error of that check, as of that package's build, and of no host's. Red if the type
        # checks lose that arm, or compile either arm for another target.
        release_decl = wz_config.load_decl()
        release_table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
        arms: dict[bool, bool] = {}
        for name in RELEASE_PROFILES:
            features = library_features(resolve_build(release_decl, "--profile", name)["features"], release_table)
            commands = type_check_commands(features, {}, {}, set(), ARCHES["x64"][0], "single", root, [])
            arms[THREAD_SWITCH in features] = bool(commands) and all(ARCHES["x64"][0] in cmd for _, cmd, _ in commands)
        expect(f"the type checks compile both threading arms for x64 Windows ({arms})",
               arms == {True: True, False: True})
    bare = type_check_commands(["os-host"], {}, {}, {"door"}, "x86_64-pc-windows-msvc", "split", root, [])
    expect("an additional library that declares none of the list's features is checked with none",
           "--features" not in next(cmd for what, cmd, _ in bare if what == f"{EXT_CRATE} release"))
    try:
        type_check_selection(["--arch", "x86"])
        expect("a type check that names no profile is refused", False)
    except Refusal:
        pass
    expect("a type check reads its profiles up to its first option and the width that option names",
           type_check_selection(["os-host", "door", "--arch", "x86"]) == (["os-host", "door"], ["x86"], list(FORMS)))
    expect("a native library a check does not build is stood in for for the check's own target",
           all(unbuilt_config("x86_64-pc-windows-msvc", links) in cmd for _, cmd, _ in split for _, links in UNBUILT_LINKS)
           and unbuilt_config("x86_64-pc-windows-msvc", "n") == "target.x86_64-pc-windows-msvc.n.rustc-link-lib = []")
    for package, links in UNBUILT_LINKS:
        found = override_findings((CRATES / package / "Cargo.toml").read_text(encoding="utf-8"),
                                  (CRATES / package / "build.rs").read_text(encoding="utf-8"), links)
        expect(f"{package}'s build script is stood in for by its links name and only links: {found}", not found)
    expect("a manifest of another links name, and a script that sets a cfg or an env, are not stood in for",
           len(override_findings('links = "b"\n', 'println!("cargo:rustc-cfg=x");\n'
                                 'println!("cargo::rustc-env=Y=1");', "a")) == 3
           and override_findings('links = "a"\n', 'println!("cargo:rustc-link-lib=static=a");', "a") == [])

    expect("a package is made as the preset of the original a bench measures, the pico ABI's alone",
           PRESETS == ("zenoh-pico",) and wz_config.PICO_BENCH_ORIGINAL in PRESETS
           and BUILD_OPTIONS == ("--profile", "--profile-file", "--preset"))
    expect("a preset package's name says the original's preset where a profile's says the profile",
           package_name("0.1.0", preset_word("zenoh-pico"), "x64", "0123456789abc")
           == "wz-capi-pico-0.1.0-zenoh-pico-preset-windows-x64-nostd-0123456789")
    expect("a manifest of a profile states no preset, and one of a preset no profile",
           manifest_preset({"profile": "host-peer-ext-admin", "preset": None}) is None
           and manifest_preset({"profile": "host-peer-ext-admin"}) is None
           and manifest_preset({"profile": None, "preset": "zenoh-pico"}) == "zenoh-pico")
    expect("a package's name gives its build the profile, or the preset's word",
           build_word({"profile": "host-peer-ext-admin", "preset": None}) == "host-peer-ext-admin"
           and build_word({"profile": None, "preset": "zenoh-pico"}) == "zenoh-pico-preset"
           and build_word({"profile": None, "preset": "zenoh-pico", "with": ["udp-listen"]})
           == "zenoh-pico-preset-with-udp-listen")
    expect("a manifest's added features are a list of distinct names on a preset, none when absent",
           manifest_with({"profile": None, "preset": "zenoh-pico"}) == []
           and manifest_with({"profile": None, "preset": "zenoh-pico", "with": ["udp-listen"]}) == ["udp-listen"])
    for manifest in ({"profile": "host-peer-ext-admin", "preset": None, "with": ["udp-listen"]},
                     {"profile": None, "preset": "zenoh-pico", "with": "udp-listen"},
                     {"profile": None, "preset": "zenoh-pico", "with": ["a", "a"]},
                     {"profile": None, "preset": "zenoh-pico", "with": [""]}):
        try:
            manifest_with(manifest)
            expect(f"the added features of {manifest} are refused", False)
        except Refusal:
            pass
    expect("--with is taken out of --build's options and the rest is left as given",
           with_selection(["--arch", "x64", "--with", "udp-listen"]) == (["--arch", "x64"], ("udp-listen",))
           and with_selection(["--form", "single"]) == (["--form", "single"], ())
           and with_selection(["--with", "a,b"]) == ([], ("a", "b")))
    with tempfile.TemporaryDirectory() as tmp:
        own_list = pathlib.Path(tmp).resolve() / "own.ld"
        own_plan = own_list.with_name("own.plan.json")
        own_map = own_list.with_name("own.map")
        door, wait = (run_text.section_patterns(name) or "" for name in ("z_put", "win_wait"))
        own_list.write_text("/* head */\n" + run_text.run_text_body([door]), encoding="utf-8")
        made_plan = run_text.BuildPlan("commit=a", "d1", LIB_CRATE, (door,), (door,))
        own_plan.write_text(made_plan.text(), encoding="utf-8", newline="\n")
        digests = {path: hashlib.sha256(path.read_bytes()).hexdigest() for path in (own_list, own_plan)}
        by_list = Layout(own_list, digests[own_list], (door,))
        by_plan = Layout(own_plan, digests[own_plan], (door,), made_plan)
        expect("the plan, the list and the first link are each taken out of --build's options, a file with its "
               "digest and its lines, and none of them is none",
               layout_selection(["--arch", "x64"]) == (["--arch", "x64"], None)
               and layout_selection(["--run-text", str(own_list), "--form", "single"])
               == (["--form", "single"], by_list)
               and layout_selection(["--plan", str(own_plan)]) == ([], by_plan)
               and layout_selection(["--first-link", "--arch", "x86"]) == (["--arch", "x86"], Layout()))
        for options, why in ((["--run-text"], "once, with the file"), (["--plan"], "once, with the file"),
                             (["--run-text", str(own_list), "--run-text", str(own_list)], "once, with the file"),
                             (["--plan", str(own_plan), "--first-link"], "once, with the file"),
                             (["--first-link", "--run-text", str(own_list)], "once, with the file"),
                             (["--run-text", str(ROOT / "Cargo.toml")], "is no list"),
                             (["--run-text", "/nonexistent/list.ld"], "is no list"),
                             (["--plan", str(own_list)], "is no plan of a build"),
                             (["--plan", "/nonexistent/plan.json"], "is no plan of a build")):
            try:
                layout_selection(options)
                expect(f"{options} is refused", False)
            except Refusal as err:
                expect(f"{options} is refused, saying why ({err})", why in str(err))
        expect("the one library is not built without a word on its layout, which names the ways to give one, and the "
               "split form's two take none",
               layout_refusal(None, "split") is None and layout_refusal(by_plan, "single") is None
               and layout_refusal(Layout(), "single") is None
               and all(word in (layout_refusal(None, "single") or "") for word in ("--plan", "--run-text", "--first-link"))
               and "keep the linker's order" in (layout_refusal(Layout(), "split") or ""))
        expect("a plan lays out the build it is of, and one of another commit, features or crate is refused with both "
               "said",
               plan_refusal(made_plan, "commit=a", "d1", LIB_CRATE) is None
               and [plan_refusal(made_plan, *of) for of in
                    (("commit=b", "d1", LIB_CRATE), ("commit=a", "d2", LIB_CRATE), ("commit=a", "d1", "own-lib"))]
               == [f"the plan is {why}: make it again of this build" for why in
                   ("made from commit=a and not commit=b", "of the build d1 and not d2",
                    f"of the crate {LIB_CRATE} and not own-lib")])
        own_map.write_text("Address  Size     Align Out     In      Symbol\n00001000 00000020  4096 .text\n"
                           "00001000 00000010    16         b.o:(.text)\n00001000 00000000     0                 z_put\n"
                           "00001010 00000010    16         b.o:(.text)\n00001010 00000000     0                 "
                           "win_wait\n", encoding="utf-8")
        x64 = "x86_64-pc-windows-msvc"
        said = {name: ordered_link(x64, layout, own_map, own_list.parent) for name, layout in
                (("plan", by_plan), ("list", by_list), ("first", Layout()))}
        expect("a second link is ordered by what is given and says in the manifest what that placed: a plan with the "
               "DLL's own functions, a list without them, and the first link orders nothing",
               said["plan"][1] == {"by": "plan", "sha256": digests[own_plan], "lines": 1, "held": 1, "own_functions": 1}
               and said["list"][1] == {"by": "list", "sha256": digests[own_list], "lines": 1, "held": 1}
               and said["first"] == ((), {"by": "first-link"}) and said["plan"][0] == said["list"][0] != ()
               and "1 of its 1 line(s)" in layout_line(said["plan"][1])
               and "1 function(s) the traced library has not" in layout_line(said["plan"][1])
               and "traced library" not in layout_line(said["list"][1]) and "no plan" in layout_line(said["first"][1]))
        try:
            ordered_link(x64, dataclasses.replace(by_plan, lines=(door, "*(.text.gone)")), own_map, own_list.parent)
            expect("a plan half of whose functions the DLL has not is refused", False)
        except Refusal as err:
            expect(f"a plan half of whose functions the DLL has not is refused ({err})", "1 of its 2 line(s)" in str(err))
        expect("a tag carries a DLL laid out by its build's plan alone",
               layout_findings({"layout": said["plan"][1]}) == []
               and [len(layout_findings(manifest)) for manifest in
                    ({"layout": said["list"][1]}, {"layout": said["first"][1]}, {"layout": {"by": "linker"}}, {})]
               == [1, 1, 1, 1])
        listing = own_map.read_text(encoding="utf-8")
        expect("a first link's map orders a second when it names every exported function: a name it misses, and a DLL "
               "that exports nothing, are findings",
               map_findings(listing, ["z_put", "win_wait"], False) == []
               and "1 of the 2 exported" in map_findings(listing, ["z_put", "z_get"], False)[0]
               and len(map_findings(listing, [], False)) == 1
               and map_findings(listing.replace(" z_put", " _z_put"), ["z_put"], True) == [])
        expect("a recorded commit's own build is told of no layout where it takes the word, and nothing before it did",
               recorded_layout((ROOT / "scripts/lib/pico_windows_package.py").read_text(encoding="utf-8"))
               == ("--first-link",) and recorded_layout("RUN_TEXT_LIST = 1") == ())
    expect("--rust-toolchain is taken out of --build's options with the release it names, and none is named when "
           "it is not given",
           toolchain_selection(["--arch", "x64"]) == (["--arch", "x64"], None)
           and toolchain_selection(["--rust-toolchain", "1.97.1", "--form", "single"])
           == (["--form", "single"], "1.97.1"))
    for options, why in ((["--rust-toolchain"], "given once"),
                         (["--rust-toolchain", "1.97.1", "--rust-toolchain", "1.97.1"], "given once"),
                         (["--rust-toolchain", "stable"], "names no one release"),
                         (["--rust-toolchain", "1.97"], "names no one release"),
                         (["--rust-toolchain", "nightly-2026-10-08"], "names no one release")):
        try:
            toolchain_selection(options)
            expect(f"{options} is refused", False)
        except Refusal as err:
            expect(f"{options} is refused, saying why ({err})", why in str(err))
    expect("a manifest of a build that named no toolchain states the compiler alone",
           toolchain_record("rustc 1.1.0", None, "1.1.0") == {"rustc": "rustc 1.1.0"})
    expect("one of a build that named a toolchain states the compiler and the pinned one, for judging where "
           "they differ and for `release` where they do not",
           toolchain_record("rustc 1.0.0", "1.0.0", "1.1.0")
           == {"rustc": "rustc 1.0.0", "rustc_of_tree": "rustc 1.1.0", "made_for": "judging"}
           and toolchain_record("rustc 1.1.0", "1.1.0", "1.1.0")
           == {"rustc": "rustc 1.1.0", "rustc_of_tree": "rustc 1.1.0", "made_for": "release"})
    with tempfile.TemporaryDirectory() as tmp:
        def installed(release: str, targets: tuple[str, ...]) -> Callable[[str, list[str]], tuple[int, str]]:
            """rustup with the toolchain `release` alone, which has the standard library of `targets`."""
            def runs(asked: str, words: list[str]) -> tuple[int, str]:
                if asked != release:
                    return 1, f"error: toolchain '{asked}-x86_64-pc-windows-msvc' is not installed\n"
                if words == ["rustc", "-vV"]:
                    return 0, f"rustc {release} (x)\nrelease: {release}\n"
                return 0, f"{tmp if words[-1] in targets else pathlib.Path(tmp) / 'none'}\n"
            return runs

        both = tuple(target for target, _ in ARCHES.values())
        expect("an installed toolchain with the standard library of every width asked is taken",
               toolchain_refusal("1.97.1", list(ARCHES), installed("1.97.1", both)) is None)
        absent = toolchain_refusal("1.97.1", ["x86"], installed("1.100.0", both)) or ""
        expect(f"one that is not installed is refused by its name, whatever else is installed ({absent})",
               absent.startswith("rustc 1.97.1 is not installed") and "1.100.0" not in absent
               and "rustup toolchain install 1.97.1 --profile minimal --target i686-pc-windows-msvc" in absent)
        short = toolchain_refusal("1.97.1", list(ARCHES), installed("1.97.1", both[:1])) or ""
        expect(f"one with no standard library of a width asked is refused, naming the width's target ({short})",
               short.startswith(f"rustc 1.97.1 has no standard library of {both[1]}"))
        linked = toolchain_refusal("1.97.1", ["x64"], lambda _release, _words: (0, "release: 1.97.0\n"))
        expect(f"a toolchain of that name that is another release is refused ({linked})",
               linked == "the toolchain is rustc 1.97.0, and the build asks for 1.97.1")
        expect("a toolchain's command runs in the environment it is handed, rustup kept from installing",
               rustup_env({"PATH": "p", "RUSTUP_AUTO_INSTALL": "1"}) == {"PATH": "p", "RUSTUP_AUTO_INSTALL": "0"})
    with tempfile.TemporaryDirectory() as tmp:
        try:
            ordered_link("x86_64-pc-windows-msvc", Layout(pathlib.Path(tmp) / "own.ld", "", ("*(.text.z_put)",)),
                         pathlib.Path(tmp) / "none.map", pathlib.Path(tmp))
            expect("a first link that wrote no map refuses the package", False)
        except Refusal as err:
            expect(f"a first link that wrote no map refuses the package ({err})", "wrote no map" in str(err))
    for options in (["--with"], ["--with", "a", "--with", "b"], ["--with", "a,,b"], ["--with", "a,a"]):
        try:
            with_selection(options)
            expect(f"--build's options {options} are refused", False)
        except Refusal:
            pass
    for manifest, word in (({}, "neither"), ({"profile": "../x"}, "neither"),
                           ({"profile": "host-peer-ext-admin", "preset": "zenoh-pico"}, "a build is one"),
                           ({"profile": None, "preset": "zenoh-c"}, "zenoh-c"),
                           ({"profile": "mine", "profile_file": {"name": "other.conf", "sha256": "0" * 64}},
                            "profile_file"),
                           ({"profile": "mine", "profile_file": {"name": "mine.conf", "sha256": "0"}},
                            "profile_file"),
                           ({"profile": None, "profile_file": {"name": "mine.conf", "sha256": "0" * 64},
                             "preset": "zenoh-pico"}, "a build is one")):
        try:
            manifest_preset(manifest)
            expect(f"a manifest {manifest} is refused", False)
        except Refusal as err:
            expect(f"the refusal of {manifest} names {word} ({err})", word in str(err))
    for call, word in ((lambda: resolve_preset({}, "zenoh-c"), "zenoh-c"),
                       (lambda: resolve_profile({}, preset_word("zenoh-pico")), "preset package"),
                       (lambda: resolve_build({}, "--original", "zenoh-pico"), "--original")):
        try:
            call()
            expect(f"a build of {word} is refused before anything is resolved", False)
        except Refusal as err:
            expect(f"the refusal names {word} ({err})", word in str(err))
    with tempfile.TemporaryDirectory() as tmp:
        outside = pathlib.Path(tmp)
        registered = wz_config.PACKAGE_PICO_PROFILE
        kept = outside / "pkg-release.conf"
        kept.write_text(registered.read_text(encoding="utf-8"), encoding="utf-8")
        (outside / registered.name).write_text("", encoding="utf-8")
        for path, word in ((outside / "absent.conf", "no profile file"),
                           (outside / registered.name, "registered profile")):
            try:
                resolve_build({}, "--profile-file", str(path))
                expect(f"a build of the profile file {path.name} is refused before anything is resolved", False)
            except Refusal as err:
                expect(f"the build's refusal of {path.name} names {word} ({err})", word in str(err))
        try:
            resolve_build({}, "--profile-file", str(kept), ("udp-listen",))
            expect("--with beside a profile file is refused", False)
        except Refusal as err:
            expect(f"the refusal of --with beside a profile file names --with ({err})", "--with" in str(err))
        if wz_config.kconfiglib_module() is not None:
            decl = wz_config.load_decl()
            outside_plan = resolve_build(decl, "--profile-file", str(kept))
            inside_plan = resolve_profile(decl, registered.stem)
            expect("a profile file builds what the same lines registered build, under the file's name",
                   outside_plan["features"] == inside_plan["features"]
                   and outside_plan["env"] == inside_plan["env"]
                   and outside_plan["profile"] == "pkg-release" == outside_plan["word"]
                   and outside_plan["preset"] is None and outside_plan["with"] == []
                   and outside_plan["statement"]["derived_from"] == {"kind": "presets",
                                                                     "inputs": [kept.name]})
            # A package keeps its crate beside its profile file: the path is read from the file's directory.
            slot_value = pathlib.Path(os.path.relpath(wz_config.ROOT / "crates" / wz_config.PACKAGE_SLOT_CRATE,
                                                      outside)).as_posix()
            slotted = outside / "pkg-slotted.conf"
            slotted.write_text(registered.read_text(encoding="utf-8")
                               + f'CONFIG_{wz_config.PACKAGE_SLOT_SYMBOL}="{slot_value}"\n', encoding="utf-8")
            slotted_plan = resolve_build(decl, "--profile-file", str(slotted))
            patches = wz_config.package_slot_args(slot_value, slotted)
            expect("a profile file that names a package's crate hands every cargo run of its build the "
                   "slot's patch, the library's and the additional library's alike, and one that names "
                   f"none hands none ({slotted_plan['patches']})",
                   patches != [] and slotted_plan["patches"] == patches
                   and outside_plan["patches"] == [] == inside_plan["patches"]
                   and library_args(["os-host"], LIB_DEPENDENCY, slotted_plan["patches"])[-len(patches):] == patches
                   and ext_library_args(["door"], slotted_plan["patches"])[-len(patches):] == patches
                   and library_args(["os-host"]) == library_args(["os-host"], LIB_DEPENDENCY, outside_plan["patches"]))
            test_kconfig = decl["caps"][wz_config.TEST_DOORS]["kconfig"]
            tested = outside / "pkg-tested.conf"
            tested.write_text(registered.read_text(encoding="utf-8") + f"CONFIG_{test_kconfig}=y\n",
                              encoding="utf-8")
            try:
                resolve_build(decl, "--profile-file", str(tested))
                expect("a profile file that turns on wz's test doors is refused", False)
            except Refusal as err:
                expect(f"the refusal of the test doors names them ({err})", "test doors" in str(err))

            # The rule of the fragments beside a profile file (`resolve_profile_file`), clause by clause.
            def fragment(name: str, *lines: str, base: str = "zenoh-pico") -> pathlib.Path:
                path = outside / f"{name}.conf"
                path.write_text("\n".join(("# wz-preset: 1", f"# catalog: {decl['catalog_version']}",
                                           f"# base: {base}", *lines, "")), encoding="utf-8")
                return path

            def limits_of(plan: dict) -> tuple[str | None, str | None]:
                return plan["env"].get("WZ_LIMIT_MAX_PENDING_QUERIES"), plan["env"].get("WZ_LIMIT_HELD_HELLOS")

            fewer = fragment("fewer", "CONFIG_WZ_LIMIT_MAX_PENDING_QUERIES=100", "CONFIG_WZ_LIMIT_HELD_HELLOS=7")
            more = fragment("more", "CONFIG_WZ_LIMIT_MAX_PENDING_QUERIES=200")
            merged = resolve_profile_file(decl, kept, (fewer, more))
            turned = resolve_profile_file(decl, kept, (more, fewer))
            expect("of two fragments beside a profile file that state one symbol the later one's value stands, over "
                   f"the profile's, and what one alone states stands wherever it is ({limits_of(merged)}, "
                   f"{limits_of(turned)})",
                   limits_of(merged) == ("200", "7") and limits_of(turned) == ("100", "7")
                   and limits_of(outside_plan) == ("10000", None) and merged["features"] == outside_plan["features"])
            expect("the statement of a build with fragments names the profile file and each of them, in their order",
                   merged["statement"]["derived_from"]["inputs"] == [kept.name, fewer.name, more.name]
                   and turned["statement"]["derived_from"]["inputs"] == [kept.name, more.name, fewer.name]
                   and merged["profile_file"] == outside_plan["profile_file"])
            slots, doors = (decl["caps"][cap]["kconfig"] for cap in ("peer-slots", "switch-doors"))
            with_slots = fragment("with-slots", f"CONFIG_{slots}=y")
            no_doors = fragment("no-doors", f"CONFIG_{doors}=n")
            no_slots = fragment("no-slots", f"CONFIG_{slots}=n")
            for extra, word in (((with_slots, no_doors), doors),
                                ((fragment("test-doors", f"CONFIG_{test_kconfig}=y"),), "test doors"),
                                ((fewer, fragment("of-another", base="zenoh-c")), "one original"),
                                ((fewer, outside / "absent.conf"), "absent.conf")):
                names = ", ".join(path.name for path in extra)
                try:
                    resolve_profile_file(decl, kept, extra)
                    expect(f"a profile file with the fragments {names} is refused", False)
                except Refusal as err:
                    expect(f"the refusal of the fragments {names} names {word} ({err})", word in str(err))
            expect("a fragment withdraws what the profile or an earlier one turned on by stating it off, and a later "
                   "one turns it on again",
                   "peer-slots" in outside_plan["features"]
                   and "peer-slots" not in resolve_profile_file(decl, kept, (with_slots, no_slots))["features"]
                   and resolve_profile_file(decl, kept, (no_slots, with_slots))["features"] == outside_plan["features"])
    if wz_config.kconfiglib_module() is not None:
        # The preset's package is the build `perf_matrix.py windows-plan` holds it to: the features
        # and the statement a bench derives for arm W from the same defconfig.
        decl = wz_config.load_decl()
        pico_table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
        kconf = wz_config.pico_bench_configuration()
        preset_plan = resolve_preset(decl, wz_config.PICO_BENCH_ORIGINAL)
        expect("the preset's package is arm W of a bench: its features and its statement's digest",
               wz_config.enabled_features(pico_table, preset_plan["features"])
               == wz_config.preset_features("coop", [], pico_table, "nostd", decl, kconf)
               and preset_plan["statement"]["digest"]
               == wz_config.resolved_statement(decl, "pico", kconf, {"kind": "test"})["digest"]
               and library_features(preset_plan["features"], pico_table) == preset_plan["features"])
        expect("the preset's package states what it is, and its name says so",
               preset_plan["preset"] == "zenoh-pico" and preset_plan["profile"] is None
               and preset_plan["word"] == "zenoh-pico-preset"
               and preset_plan["said"] == "the library's default build for the preset `zenoh-pico`"
               and preset_plan["statement"]["derived_from"] == {"kind": "presets",
                                                                "inputs": ["zenoh-pico_defconfig"]})
        # A package of the 32-bit width states the limits its library takes there, and its header says
        # the same; what `--with` adds stays out of the statement in either width.
        narrow = wz_config.narrow_defaults(decl["limits"])
        wide_limits, narrow_limits = (statement_limits(width_statement(decl, preset_plan, arch), arch)
                                      for arch in ("x64", "x86"))
        expect("the x86 package's statement is the plan's with each limit's default for 32-bit addresses, "
               "and the x64 one's the plan's own",
               width_statement(decl, preset_plan, "x64") is preset_plan["statement"]
               and narrow and narrow_limits == {**wide_limits, **narrow} != wide_limits)
        expect("the header of either width states the limits of its statement",
               all(f"#define {wz_config.ZEXT_LIMIT_PREFIX}{lid} {limits[lid]}\n"
                   in package_header(decl, preset_plan["features"], preset_plan["env"], arch)
                   for arch, limits in (("x64", wide_limits), ("x86", narrow_limits)) for lid in narrow))
        with_udp = resolve_preset(decl, wz_config.PICO_BENCH_ORIGINAL, ("udp-listen",))
        expect("a preset with a feature added states its own build in the x86 width too",
               width_statement(decl, with_udp, "x86")["digest"]
               == width_statement(decl, preset_plan, "x86")["digest"])
        told = {**preset_plan, "env": {**preset_plan["env"], **{wz_config.TARGET_WIDTH_STATED_BY: "33"}}}
        expect("the width of a package is its target's, whatever the environment says",
               width_statement(decl, told, "x86")["digest"]
               == width_statement(decl, preset_plan, "x86")["digest"])
    expect("no option measures every width, and --arch one",
           measure_selection([]) == list(ARCHES) and measure_selection(["--arch", "x86"]) == ["x86"])
    for options in (["--arch"], ["--arch", "arm64"], ["--form", "single"], ["--arch", "x64", "--arch", "x86"]):
        try:
            measure_selection(options)
            expect(f"--measure {' '.join(options)} is refused", False)
        except Refusal:
            pass
    expect("the size gate's client is measured as that gate builds it, without `std`",
           [case for case, _, _ in SIZE_CASES] == ["pico-client-coop-nostd-windows"]
           and SIZE_CASES[0][1] == "os-host,link-udp,link-tcp"
           and SIZE_CASES[0][2] == ["--profile", NOSTD_PROFILE, "--config", NOSTD_CONFIG])
    expect("a package carries the `release` build alone, built by the profile that does not unwind with the "
           "configuration of the library without `std`, and no debug build",
           NOSTD_BUILDS == (("release", ["--profile", NOSTD_PROFILE, "--config", NOSTD_CONFIG]),))
    expect("the debug information is asked of the profile the packaged build is built with, and of no other",
           DEBUG_INFO_ENV == {f"CARGO_PROFILE_{NOSTD_PROFILE.upper().replace('-', '_')}_DEBUG": "full"})
    expect("the C library is its crate's, each feature named through the crate's dependency on the ABI crate",
           library_args(["os-host", "link-udp"])
           == ["--no-default-features", "--features", "abi/os-host,abi/link-udp"]
           and LIB_CRATE == "wz-capi-pico-lib")
    expect("the core apart takes its cfg through the Windows target's flags, which reach the ABI crate",
           APART_CONFIG == "target.'cfg(windows)'.rustflags = ['--cfg', 'wz_additional_apart']")

    table = {"host-std": ["os-host"], "os-host": ["dep:x"], "link-udp": ["x?/link-udp"],
             "peer": ["link-udp"], "quic": ["host-std"], "timed": ["quic"]}
    expect("the C library's list is the profile's list on the cooperative engine, as it is",
           library_features(["os-host", "peer", "link-udp"], table) == ["os-host", "peer", "link-udp"]
           and ENGINE_FEATURE == "os-host")
    for features, word in ((["peer"], "os-host"),
                           (["os-host", "host-std"], "host-std"),
                           (["os-host", "timed"], "timed"),
                           (["os-host", "absent"], "absent")):
        try:
            library_features(features, table)
            expect(f"a list of {features} is refused", False)
        except Refusal as err:
            expect(f"the refusal of {features} names {word} ({err})", word in str(err))
    expect("a manifest's standard library is read", stdlib_of({"stdlib": "nostd"}) == "nostd")
    for manifest in ({}, {"stdlib": "alloc"}, {"stdlib": "std"}):
        try:
            stdlib_of(manifest)
            expect(f"a manifest of standard library {manifest.get('stdlib')} is refused", False)
        except Refusal:
            pass

    def pe_image(rows: list[tuple[bytes, int, int]], optional: int = 0, machine: int = 0x8664,
                 linker: tuple[int, int] = (14, 44)) -> bytes:
        """A PE image of the section rows (name, size in memory, characteristics), its header
        where an MZ header points, as the linker lays one out, the linker's version in its
        optional header when that has room for it."""
        image = bytearray(b"MZ" + b"\0" * 0x3E)
        image[0x3C:0x40] = (0x40).to_bytes(4, "little")
        image += b"PE\0\0" + machine.to_bytes(2, "little") + len(rows).to_bytes(2, "little")
        header = bytearray(optional)
        if optional >= 4:
            header[2:4] = bytes(linker)
        image += b"\0" * 12 + optional.to_bytes(2, "little") + b"\0" * 2 + bytes(header)
        for name, size, flags in rows:
            image += name.ljust(8, b"\0") + size.to_bytes(4, "little") + b"\0" * 24 + flags.to_bytes(4, "little")
        return bytes(image)

    image = pe_image([(b".text", 1000, 0x60000020), (b".rdata", 300, 0x40000040), (b".data", 50, 0xC0000040),
                      (b".bss", 20, 0xC0000080), (b".reloc", 8, 0x42000040)], optional=240)
    expect("a PE image's sections are read from its own table, past its optional header",
           pe_sections(image) == [(".text", 1000, 0x60000020), (".rdata", 300, 0x40000040),
                                  (".data", 50, 0xC0000040), (".bss", 20, 0xC0000080), (".reloc", 8, 0x42000040)])
    expect("text is what is loaded read-only, data what is written, bss what is not stored, and the "
           "relocations none of them",
           pe_sizes(image) == {"text": 1300, "data": 50, "bss": 20})
    expect("the size line has the totals, then every section",
           size_line(image) == "text=1300 data=50 bss=20 (.text=1000 .rdata=300 .data=50 .bss=20 .reloc=8)")
    for bad in (b"", b"ZM" + b"\0" * 0x3E, image[:0x40] + b"XX\0\0" + image[0x44:], image[:-10]):
        try:
            pe_sections(bad)
            expect(f"bytes that are no PE image are refused ({len(bad)} bytes)", False)
        except Refusal:
            pass

    # The C library's imports and exports: a DLL that would need Visual Studio's C runtime on the
    # machine that loads it, or that exports a name of the C runtime, is a finding.
    def pe_with_tables(imports: list[str], exports: list[str], delay: tuple[str, ...] = (),
                       pe32: bool = False, guarded: bool = True) -> bytes:
        """A PE image of one section at 0x1000 holding an import directory of `imports`, a delay-load
        one of `delay` and an export directory of `exports`, where its optional header points. When
        `guarded`, Control Flow Guard as a `/guard:cf` link leaves it: GUARD_CF (and on x86 NO_SEH, an
        image of no exception handler) in its DllCharacteristics, and a load configuration of the
        SDK's size laid out at winnt.h's offsets, written here by number and not by the reader's table,
        that names the cookie, the check pointer (and on x64 the dispatch one), each holding the
        address of a routine of a code section at 0x10000, and a table of two functions there."""
        base, stored_at, code_at = 0x1000, 0x200, 0x10000
        image_base, width = (0x10000000, 4) if pe32 else (0x180000000, 8)
        body = bytearray()

        def put(data: bytes) -> int:
            at = base + len(body)
            body.extend(data)
            body.extend(b"\0" * (-len(body) % 4))
            return at

        dll_names = [put(n.encode() + b"\0") for n in imports]
        delay_names = [put(n.encode() + b"\0") for n in delay]
        export_names = [put(n.encode() + b"\0") for n in exports]
        import_dir = put(b"".join(b"\0" * 12 + n.to_bytes(4, "little") + b"\0" * 4 for n in dll_names) + b"\0" * 20)
        delay_dir = put(b"".join(b"\0" * 4 + n.to_bytes(4, "little") + b"\0" * 24 for n in delay_names) + b"\0" * 32)
        name_table = put(b"".join(n.to_bytes(4, "little") for n in export_names) or b"\0" * 4)
        export_dir = put(b"\0" * 24 + len(exports).to_bytes(4, "little") + b"\0" * 4
                         + name_table.to_bytes(4, "little") + b"\0" * 4)
        load_config = (0, 0)
        if guarded:
            def va(rva: int) -> bytes:
                return (image_base + rva).to_bytes(width, "little")

            cookie = put(b"\0" * width)
            check = put(va(code_at))
            dispatch = put(va(code_at + 1))
            table = put(code_at.to_bytes(4, "little") + (code_at + 16).to_bytes(4, "little"))
            fields = bytearray(0xC0 if pe32 else 0x140)
            fields[0:4] = len(fields).to_bytes(4, "little")
            for (wide_at, narrow_at, value) in ((88, 60, va(cookie)), (112, 72, va(check)),
                                                (120, 76, b"" if pe32 else va(dispatch)),
                                                (128, 80, va(table)), (136, 84, (2).to_bytes(width, "little")),
                                                (144, 88, (0x10500).to_bytes(4, "little"))):
                at = narrow_at if pe32 else wide_at
                fields[at:at + len(value)] = value
            load_config = (put(bytes(fields)), len(fields))
        assert len(body) < code_at - base
        first = 96 if pe32 else 112
        optional = bytearray(first + 16 * 8)
        optional[0:2] = (0x10B if pe32 else 0x20B).to_bytes(2, "little")
        optional[2:4] = bytes((14, 0))
        optional[first - 4:first] = (16).to_bytes(4, "little")
        for index, address in ((0, export_dir), (1, import_dir), (13, delay_dir if delay else 0)):
            optional[first + 8 * index:first + 8 * index + 4] = address.to_bytes(4, "little")
        code = b"\xc3" * 32
        if guarded:
            optional[24 if not pe32 else 28:32] = image_base.to_bytes(8 if not pe32 else 4, "little")
            optional[56:60] = (code_at + 0x1000).to_bytes(4, "little")
            optional[70:72] = (0x4000 | (0x0400 if pe32 else 0)).to_bytes(2, "little")
            optional[first + 80:first + 88] = (load_config[0].to_bytes(4, "little")
                                               + load_config[1].to_bytes(4, "little"))
        image = bytearray(b"MZ" + b"\0" * 0x3E)
        image[0x3C:0x40] = (0x40).to_bytes(4, "little")
        image += (b"PE\0\0" + (0x014C if pe32 else 0x8664).to_bytes(2, "little")
                  + (2 if guarded else 1).to_bytes(2, "little")
                  + b"\0" * 12 + len(optional).to_bytes(2, "little") + b"\0" * 2 + bytes(optional))
        image += (b".rdata\0\0" + len(body).to_bytes(4, "little") + base.to_bytes(4, "little")
                  + len(body).to_bytes(4, "little") + stored_at.to_bytes(4, "little") + b"\0" * 12
                  + (0x40000040).to_bytes(4, "little"))
        if not guarded:
            return bytes(image.ljust(stored_at, b"\0") + body)
        image += (b".text\0\0\0" + len(code).to_bytes(4, "little") + code_at.to_bytes(4, "little")
                  + len(code).to_bytes(4, "little") + (stored_at + len(body)).to_bytes(4, "little") + b"\0" * 12
                  + (0x60000020).to_bytes(4, "little"))
        return bytes(image.ljust(stored_at, b"\0") + body + code)

    system = ["KERNEL32.dll", "api-ms-win-core-synch-l1-2-0.dll", "api-ms-win-crt-heap-l1-1-0.dll",
              "bcryptprimitives.dll", "ADVAPI32.dll", "WS2_32.dll", "IPHLPAPI.DLL"]
    clean = pe_with_tables(system, ["z_open", "z_close"])
    expect("a DLL's imports are read from its import directory, and its exports from its export one",
           pe_imports(clean) == system and pe_exports(clean) == ["z_open", "z_close"])
    expect("a DLL that imports the system's DLLs alone, of any case, and exports the C ABI is no finding",
           library_findings(clean) == [])

    def with_section(image: bytes, name: bytes) -> bytes:
        """`image`, its code section named `name`: what is read of an instrumented DLL is a section's name."""
        return image.replace(b".text\0\0\0", name.ljust(8, b"\0"), 1)

    marked = {name: library_findings(with_section(clean, name)) for name in (b".lcovmap", b".lprfc", b".SCOV", b".ASAN")}
    expect(f"a DLL built under coverage, a fuzzer's counters or a sanitizer is a finding, named by the section it "
           f"holds ({marked})",
           all(len(found) == 1 and "instrumented" in found[0] and name.decode() in found[0]
               for name, found in marked.items()))
    # Control Flow Guard: a DLL as a `/guard:cf` link leaves it is no finding, at either width; one as
    # the link without it leaves it (no GUARD_CF, no load configuration) is a finding of each.
    expect(f"a DLL that takes part in Control Flow Guard is no finding, x64 and x86 "
           f"({guard_findings(clean)}, {guard_findings(pe_with_tables(system, ['z_open'], pe32=True))})",
           guard_findings(clean) == [] and guard_findings(pe_with_tables(system, ["z_open"], pe32=True)) == [])
    for pe32 in (False, True):
        unguarded = guard_findings(pe_with_tables(system, ["z_open"], pe32=pe32, guarded=False))
        expect(f"a DLL linked without /guard:cf is a finding of its flag and of its load configuration, "
               f"{'x86' if pe32 else 'x64'} ({unguarded})",
               len(unguarded) == 2 and "GUARD_CF" in unguarded[0] and "load configuration" in unguarded[1])

    def guard_patched(pe32: bool, what: str, value: int) -> list[str]:
        """The findings of a guarded image with one thing changed: `characteristics` (the
        DllCharacteristics), `directory` (the load configuration's data directory address), or a
        field of `LOAD_CONFIG_FIELDS` (`Size` its first word), or the word the check pointer's slot
        holds (`check slot`), written as `value`."""
        image = bytearray(pe_with_tables(system, ["z_open"], pe32=pe32))
        opt = 0x40 + 24
        first = opt + (96 if pe32 else 112)
        sections, directories = pe_directories(bytes(image))
        at = pe_offset(sections, directories[LOAD_CONFIG_DIRECTORY][0])
        base = int.from_bytes(image[opt + 28:opt + 32] if pe32 else image[opt + 24:opt + 32], "little")
        if what == "characteristics":
            where, length = opt + 70, 2
        elif what == "directory":
            where, length = first + 8 * LOAD_CONFIG_DIRECTORY, 4
        elif what == "Size":
            where, length = at, 4
        elif what == "check slot":
            pointer, _ = LOAD_CONFIG_FIELDS["GuardCFCheckFunctionPointer"][1 if pe32 else 0]
            where = pe_offset(sections, int.from_bytes(image[at + pointer:at + pointer + (4 if pe32 else 8)],
                                                       "little") - base)
            length = 4 if pe32 else 8
        else:
            where, length = LOAD_CONFIG_FIELDS[what][1 if pe32 else 0]
            where += at
        image[where:where + length] = value.to_bytes(length, "little")
        return guard_findings(bytes(image))

    for pe32, what, value, word in (
            (False, "characteristics", 0, "GUARD_CF"), (True, "characteristics", 0x0400, "GUARD_CF"),
            (False, "directory", 0, "no load configuration"), (True, "directory", 0, "no load configuration"),
            (False, "Size", 0x40, "ends before its GuardFlags"), (True, "Size", 0x40, "ends before its GuardFlags"),
            (False, "SecurityCookie", 0, "security cookie"), (True, "SecurityCookie", 0, "security cookie"),
            (False, "GuardCFCheckFunctionPointer", 0, "GuardCFCheckFunctionPointer"),
            (True, "GuardCFCheckFunctionPointer", 0, "GuardCFCheckFunctionPointer"),
            (False, "check slot", 0, "GuardCFCheckFunctionPointer"),
            (True, "check slot", 0x10000000 + 0x1000, "GuardCFCheckFunctionPointer"),
            (False, "GuardCFDispatchFunctionPointer", 0, "GuardCFDispatchFunctionPointer"),
            (False, "GuardFlags", 0x100, "CF_FUNCTION_TABLE_PRESENT"), (True, "GuardFlags", 0x400, "CF_INSTRUMENTED"),
            (False, "GuardCFFunctionCount", 0, "GuardCFFunctionTable"),
            (True, "GuardCFFunctionTable", 0, "GuardCFFunctionTable"),
            (True, "characteristics", 0x4000, "/SAFESEH")):
        found = guard_patched(pe32, what, value)
        expect(f"a {'x86' if pe32 else 'x64'} DLL whose {what} is {value:#x} is one finding that says {word} "
               f"({found})", len(found) == 1 and word in found[0])
    expect("x86 has no dispatch pointer, so its load configuration names none and is no finding",
           guard_patched(True, "GuardCFDispatchFunctionPointer", 0) == [])
    # The DLL check (`--dll-check-release`, Layer C1pd): the DLL a Linux host links, held to what a
    # package's DLL is refused for. A log module in the core's name among its strings, as a change of
    # the tree once compiled into the library, is a finding; the library's own names are not.
    with tempfile.TemporaryDirectory() as tmp:
        linked = LinkedLibrary(pathlib.Path(tmp) / f"{LIBRARY}.dll", pathlib.Path(tmp) / f"{LIBRARY}.dll.lib",
                               pathlib.Path(tmp) / f"{LIBRARY}.pdb")
        own_words = package_own_words((LIBRARY,), DEFAULT_EXT_HEADER, LIB_CRATE, ())
        linked.implib.write_bytes(b"!<arch>\n" + f"{LIBRARY}.dll\0z_open\0__IMPORT_DESCRIPTOR_{LIBRARY}\0".encode())
        linked.dll.write_bytes(pe_with_tables(system, ["z_open"]) + f"\0{LIBRARY}.pdb\0link\0log\0".encode())
        linked.pdb.write_bytes(pdb_facts.msf_file([b"_target\\release\\part.o\0"]))
        expect(f"a DLL and an import library that carry the library's own names alone hold nothing "
               f"({linked_findings(linked, shipped_names.Rule(own=(LIBRARY,)), own_words)})",
               linked_findings(linked, shipped_names.Rule(own=(LIBRARY,)), own_words) == [])
        # Red where the symbols, of which the DLL's identity is a digest, are not read.
        named_place = linked_findings(linked, shipped_names.Rule(forbidden=("/w/target",), own=(LIBRARY,)), own_words)
        linked.pdb.write_bytes(pdb_facts.msf_file([b"/w/target/release/part.o\0"]))
        expect("a directory of the build in the library's symbols is a finding of them",
               named_place == [] and [finding.split(": ")[:2] for finding in linked_findings(
                   linked, shipped_names.Rule(forbidden=("/w/target",), own=(LIBRARY,)), own_words)]
               == [[linked.pdb.name, "a directory of the build in the symbols"]])
        linked.pdb.write_bytes(pdb_facts.msf_file([]))
        linked.dll.write_bytes(pe_with_tables(system, ["z_open"]) + b"\0wz::link\0wz::log\0")
        found = [finding.split(": ")[:2] for finding in linked_findings(linked, shipped_names.Rule(own=(LIBRARY,)),
                                                                        own_words)]
        expect(f"a log module in the core's name among a DLL's strings is a finding of the DLL ({found})",
               found == [[linked.dll.name, shipped_names.CORE_NAME_KIND]] * 2)
        linked.dll.write_bytes(pe_with_tables(system, ["z_open"]) + b"\0panicked at :...\0")
        found = [finding.split(": ")[:2] for finding in linked_findings(linked, shipped_names.Rule(own=(LIBRARY,)),
                                                                        own_words)]
        expect(f"a panic's report among the DLL's strings is a finding of the DLL ({found})",
               found == [[linked.dll.name, "the start of a panic's report"]])
        linked.dll.write_bytes(pe_with_tables(system + ["VCRUNTIME140.dll"], ["z_open"]))
        expect("a DLL the Linux host links that imports Visual Studio's C runtime is a finding",
               len(linked_findings(linked, shipped_names.Rule(own=(LIBRARY,)), own_words)) == 1)
        linked.dll.write_bytes(pe_with_tables(system, ["z_open"], guarded=False))
        unguarded = linked_findings(linked, shipped_names.Rule(own=(LIBRARY,)), own_words)
        expect(f"a DLL the Linux host links without Control Flow Guard is a finding of the DLL ({unguarded})",
               len(unguarded) == 2 and all(finding.startswith(f"{linked.dll.name}: ") for finding in unguarded))
    told = b"\0/rustc/" + b"0" * 40 + b"/library/core/src/x.rs\0panicked at :...\0"
    expect("a DLL of a library without the formatted report is refused for what tells how it is "
           "made, each run by its rule",
           [f.split(": ")[1] for f in release_image_refusal(["os-host"], "release", told, "w.dll")]
           == ["the toolchain's virtual root", "a source path of the toolchain's library",
               "the start of a panic's report"])
    expect("a build that asks for the formatted report, and a build that is not the release's, are not "
           "held to it",
           release_image_refusal(["os-host", PANIC_REPORT_FEATURE], "release", told, "w.dll") == []
           and release_image_refusal(["os-host"], "debug", told, "w.dll") == []
           and release_image_refusal(["os-host"], "release", b"\0z_open\0", "w.dll") == [])
    ship = pathlib.Path("/t/ship.toml")
    stable = StableLink(pathlib.Path("/t/wz-stable-link/release/wz-stable-link"), pathlib.Path("/t/ship.args"))
    links = dll_check_commands(["os-host", "door"], slot, {"WZ_LIMIT_X": "3"}, "x86_64-pc-windows-msvc",
                               pathlib.Path("/t"), ship, pathlib.Path("/t/x.map"), stable)
    expect("the DLL check links the one library once for each build",
           [where for where, _, _ in links] == [where for where, _ in NOSTD_BUILDS])
    linked_cmd = {where: (cmd, env) for where, cmd, env in links}
    x64_stand_in, x64_names = dll_check_stand_in("x86_64-pc-windows-msvc", pathlib.Path("/t"))
    # Red where the linker is told to write a DLL whose names it did not find.
    expect("the DLL check's link is the package's, the packaging rule's configuration and the stand-ins "
           "among its configuration, and the object that stands for the C its one input more",
           linked_cmd["release"][0] == capi_library_build.cargo_command(
               ROOT / "Cargo.toml", LIB_CRATE, "x86_64-pc-windows-msvc",
               [capi_library_build.NOSTD_CONFIG, ship,
                "target.x86_64-pc-windows-msvc.linker = '/t/wz-stable-link/release/wz-stable-link'",
                *(unbuilt_config("x86_64-pc-windows-msvc", stood_in) for _, stood_in in UNBUILT_LINKS)],
               library_args(["os-host", "door"], patches=slot), profile=NOSTD_PROFILE, tool="rustc",
               target_dir=pathlib.Path("/t") / DLL_CHECK_DIR, message_format="json-render-diagnostics",
               rustc_args=(*LINK_ARGS, "-C", f"link-arg=/lldmap:{pathlib.Path('/t/x.map')}", "-C",
                           "link-arg=/demangle:no", "-C", f"link-arg={x64_stand_in}"))
           and not any("FORCE" in word for word in linked_cmd["release"][0]))
    x86_stand_in, _ = dll_check_stand_in("i686-pc-windows-msvc", pathlib.Path("/t"))
    expect("the object is one for each width, defines the C the Rust calls and asks for what that C does",
           x86_stand_in != x64_stand_in and x64_stand_in.parent == pathlib.Path("/t") / DLL_CHECK_DIR
           and pico_windows_c_names.object_symbols(x64_names, 0x8664)[0] == pico_windows_c_names.declared_names()
           and "memcpy" in pico_windows_c_names.object_symbols(x64_names, 0x8664)[1])
    expect("the DLL check's link carries the profile's environment, the package's debug information and the "
           "packaging rule's argument file the linker reads",
           linked_cmd["release"][1] == {"WZ_LIMIT_X": "3", LINK_ROOTS_ENV: "/t/ship.args", **DEBUG_INFO_ENV})
    # Red where a link of the check takes another build's patches, or none.
    ran: list[list[str]] = []
    placed: list[list[bytes]] = []
    kept_doors = {name: globals()[name] for name in ("run", "reported_link", "linked_with")}
    with tempfile.TemporaryDirectory() as tmp:
        link_root = pathlib.Path(tmp)

        def ran_link(cmd: list[str], *_: object) -> str:
            ran.append(cmd)
            placed.append([path.read_bytes() for path in (link_root / DLL_CHECK_DIR).glob("*.obj")])
            return ""

        globals().update({"run": ran_link, "reported_link": lambda *_: None,
                          "linked_with": lambda link, *_: (link(link_root / "first"), link_root / "first")})
        try:
            dll_check_link({"patches": slot, "env": {"WZ_LIMIT_X": "3"}}, ["os-host", "door"], "x86_64-pc-windows-msvc",
                           link_root, ship, stable, 0, NOSTD_BUILDS[0][0])
        finally:
            globals().update(kept_doors)
        expect("a link of the DLL check is made with the patches of the build it is of",
               ran == [dll_check_commands(["os-host", "door"], slot, {"WZ_LIMIT_X": "3"}, "x86_64-pc-windows-msvc",
                                          link_root, ship, link_root / "first" / FIRST_LINK_MAP, stable)[0][1]])
        expect("the object that stands for the C is written before the link that reads it", placed == [[x64_names]])
    released = release_link_commands(["os-host"], {"WZ_LIMIT_X": "3"}, "x86_64-pc-windows-msvc",
                                     pathlib.Path("/t/s"), ("a=b",), ("-C", "x"), patches=[])
    expect("the package's link takes the configuration a caller adds after the profile's own, and the "
           "arguments a caller adds after the package's",
           [cmd for _, cmd, _ in released] == [capi_library_build.cargo_command(
               ROOT / "Cargo.toml", LIB_CRATE, "x86_64-pc-windows-msvc", [capi_library_build.NOSTD_CONFIG, "a=b"],
               library_args(["os-host"]), profile=NOSTD_PROFILE, tool="rustc", target_dir=pathlib.Path("/t/s"),
               message_format="json-render-diagnostics", rustc_args=(*LINK_ARGS, "-C", "x"))])
    expect("a cl call under a sanitizer opens with it and the debug information its reports read",
           sanitized_cl("address", pathlib.Path("C:/w/a.pdb")) == '/fsanitize=address /Zi /Fd:"C:/w/a.pdb"')
    expect("the DLL check links every host profile for every width a package is made for",
           release_dll_checks() == (list(RELEASE_PROFILES), ["x64", "x86"])
           and set(RELEASE_DLL_CHECK_ARCHES) == set(ARCHES) and RELEASE_FORMS == ("single",))
    try:
        told = str(shipped_dll_check("arm"))
    except Refusal as err:
        told = str(err)
    expect("a landing's link is the shipped profile's alone, for the width it names, and another word is refused",
           [shipped_dll_check(width) for width in RELEASE_DLL_CHECK_ARCHES]
           == [([SHIPPED_PROFILE], ["x64"]), ([SHIPPED_PROFILE], ["x86"])] and "not 'arm'" in told)
    expect("an x86 image (PE32) is read as an x64 one is",
           library_findings(pe_with_tables(system, ["z_open"], pe32=True)) == []
           and pe_imports(pe_with_tables(["bcrypt.dll"], [], pe32=True)) == ["bcrypt.dll"])
    bcrypt = library_findings(pe_with_tables(system + ["bcrypt.dll"], ["z_open"]))
    expect("a DLL that imports bcrypt.dll, a module the process's generator does not need, is a finding",
           len(bcrypt) == 1 and bcrypt[0].startswith("imports bcrypt.dll"))
    vcruntime = library_findings(pe_with_tables(system + ["VCRUNTIME140.dll"], ["z_open"]))
    expect("a DLL that imports Visual Studio's C runtime is a finding that names it",
           len(vcruntime) == 1 and vcruntime[0].startswith("imports VCRUNTIME140.dll"))
    expect("a C runtime DLL imported late (delay-load) is a finding too",
           len(library_findings(pe_with_tables(system, [], delay=("MSVCP140.dll",)))) == 1)
    expect("the C runtime's API sets the library does not import are findings",
           len(library_findings(pe_with_tables(["api-ms-win-crt-runtime-l1-1-0.dll",
                                                "api-ms-win-crt-time-l1-1-0.dll"], []))) == 2)
    exported = library_findings(pe_with_tables(system, ["z_open", "memcpy", "_DllMainCRTStartup", "__chkstk"]))
    expect("an export of a name of the C runtime is a finding, each one",
           len(exported) == 3 and all(f.startswith("exports ") for f in exported))
    # The additional library is held as the core is, and imports the core of its own package.
    split = FORMS["split"]
    expect("the core imports no DLL of its package, and the additional library the core's, by its file",
           package_imports(split, split[0], None) == ()
           and package_imports(split, split[1], None) == (f"{LIBRARY}.dll",)
           and package_imports(FORMS["single"], LIBRARY, abi_named(1)) == ())
    over_core = pe_with_tables(system + [f"{LIBRARY.upper()}.DLL"], ["zext_additional_interface"])
    expect("an additional library that imports the system and its package's core, of any case, is no finding",
           library_findings(over_core, package_imports(split, split[1], None)) == [])
    alone = library_findings(over_core)
    expect("the same import in a DLL that runs over no library of its package is a finding",
           len(alone) == 1 and alone[0].startswith(f"imports {LIBRARY.upper()}.DLL"))
    with_std = library_findings(pe_with_tables(system + [f"{LIBRARY}.dll", "VCRUNTIME140.dll",
                                                         "api-ms-win-crt-runtime-l1-1-0.dll"],
                                               ["zext_additional_interface"]),
                                package_imports(split, split[1], None))
    expect("an additional library that imports the C runtime, as one linked with std does, is a finding "
           "that names what it runs over",
           len(with_std) == 2 and with_std[0].startswith("imports VCRUNTIME140.dll")
           and all(f"({LIBRARY}.dll)" in finding for finding in with_std))

    # The C runtime the DLL links in Visual Studio's place, read from its source: the names of each
    # width, every one of which the export check refuses, and the math functions the library's
    # objects call held to them.
    labels = runtime_labels(MSVC_RUNTIME_LABELS.read_text(encoding="utf-8"))
    expect(f"the runtime's labels are read for each width ({sorted(labels['x64'])}, {sorted(labels['x86'])})",
           {"memcpy", "strlen", "fmod", "fmodf", "__chkstk", "_fltused", "_DllMainCRTStartup",
            "__GSHandlerCheck", "__security_check_cookie"} <= labels["x64"]
           and {"memcpy", "fmod", "_chkstk", "_alldiv", "_DllMainCRTStartup", "__security_check_cookie"}
           <= labels["x86"])
    expect("a label under one width's cfg is that width's alone",
           "fmodf" not in labels["x86"] and "__chkstk" not in labels["x86"] and "_alldiv" not in labels["x64"]
           and "__GSHandlerCheck" not in labels["x86"])
    unrefused = sorted((labels["x64"] | labels["x86"]) - RUNTIME_SYMBOLS)
    expect(f"every name the runtime defines is one the DLL may not export ({unrefused})", not unrefused)
    expect("a label is read at the top of the file only, under the cfg right above it, and a macro's own "
           "global_asm names none",
           runtime_labels('#[cfg(target_arch = "x86")]\njump_label!("a", x);\n/// b\njump_label!("b", y);\n'
                          '#[cfg(target_arch = "x86_64")]\n/// c\nglobal_asm!(\n    ".text",\n'
                          '    concat!(".globl ", symbol!("c")),\n);\nmacro_rules! m {\n    () => {\n'
                          '        global_asm!(\n            concat!(".globl ", symbol!("m")),\n        );\n'
                          '    };\n}\nglobal_asm!(\n    concat!(".globl ", fastcall_symbol!("d", "4")),\n);\n')
           == {"x64": frozenset({"b", "c", "d"}), "x86": frozenset({"a", "b", "d"})})
    member = "sce_forge_runtime-1.sce_forge_runtime.a-cgu.4.rcgu.o"
    listing = "\n".join([
        f"lib.a[{member}]: fmod U         ",
        f"lib.a[{member}]: fmodf U         ",
        f"lib.a[{member}]: _ZN4expr5arith17h0E T 0 40",
        f"lib.a[{member}]: memcpy U         ",
        "lib.a[wz_runtime_posix-2.wz_runtime_posix.b-cgu.0.rcgu.o]: socket U         ",
        "lib.a[wz_runtime_posix-2.wz_runtime_posix.b-cgu.0.rcgu.o]: _ZN4expr5arith17h0E U         ",
        "lib.a[wz_runtime_posix-2.wz_runtime_posix.b-cgu.0.rcgu.o]: helper U         ",
        "lib.a[wz_codecs-3.wz_codecs.c-cgu.0.rcgu.o]: helper t 0 4",
        "lib.a[compiler_builtins-9.compiler_builtins.d-cgu.1.rcgu.o]: fmod W 0 20",
        "lib.a[compiler_builtins-9.compiler_builtins.d-cgu.1.rcgu.o]: sqrt U         ",
    ])
    needs = archive_needs(listing)
    expect(f"an object's undefined name is asked of something else unless another object defines it; a "
           f"local definition defines nothing for another object, and the toolchain's builtins neither "
           f"define nor ask ({needs})",
           needs == {"fmod": member, "fmodf": member, "memcpy": member,
                     "socket": "wz_runtime_posix-2.wz_runtime_posix.b-cgu.0.rcgu.o",
                     "helper": "wz_runtime_posix-2.wz_runtime_posix.b-cgu.0.rcgu.o"})
    try:
        archive_needs("lib.a[compiler_builtins-9.compiler_builtins.d-cgu.1.rcgu.o]: fmod W 0 20\n")
        expect("a listing of the toolchain's builtins alone is refused", False)
    except Refusal:
        pass
    math = frozenset({"fmod", "fmodf", "sin", "sqrt"})
    expect("a library whose math calls the runtime defines for both widths is no finding, an f32 remainder "
           "being fmod on x86", runtime_findings(needs, math, labels) == [])
    no_remainder = {arch: names - {"fmod", "fmodf"} for arch, names in labels.items()}
    missing = runtime_findings(needs, math, no_remainder)
    expect(f"a runtime with no remainder fails a library that calls one, for each width by the name its "
           f"compiler calls, naming the object ({missing})",
           len(missing) == 4 and all(f.startswith(f"{member} calls fmod,") for f in missing[:2])
           and " x64 DLL asks of the C runtime as fmod " in missing[0]
           and " x86 DLL asks of the C runtime as fmod " in missing[1]
           and missing[2].startswith(f"{member} calls fmodf, which the x64 DLL asks of the C runtime as fmodf ")
           and missing[3].startswith(f"{member} calls fmodf, which the x86 DLL asks of the C runtime as fmod "))
    no_fmodf = {"x64": labels["x64"] - {"fmodf"}, "x86": labels["x86"]}
    expect("an x64 runtime with no fmodf fails a library that calls it, on x64 alone",
           [f.split(", which the ")[1].split(" DLL")[0] for f in runtime_findings(needs, math, no_fmodf)]
           == ["x64"])
    expect("a call of a math function no width's runtime defines is a finding for each width",
           len(runtime_findings({"sin": member}, math, labels)) == 2)
    expect("a name the math library does not define is not the runtime's to define",
           runtime_findings({"socket": member, "memcpy": member}, math, no_remainder) == [])
    if sys.platform.startswith("linux"):
        host_math = math_library_names()
        expect("the host's math library is read by its unversioned names, the remainders among them and no "
               "memory function", {"fmod", "fmodf", "sin"} <= host_math and "memcpy" not in host_math)
    try:
        pe_offset(pe_directories(clean)[0], 0x9000)
        expect("an address in no section is refused", False)
    except Refusal:
        pass

    # The no-heap reading's imports: a DLL whose allocators the program counts is no finding; one
    # that imports an allocator it does not count, a way to find a function at run time, a function
    # by ordinal or an allocator late is one, each.
    def pe_with_functions(imports: list[tuple[str, list[str | int]]],
                          delay: list[tuple[str, list[str | int]]] = (), pe32: bool = False) -> bytes:
        """A PE image of one section at 0x1000 holding an import directory of `imports` and a
        delay-load one of `delay`, each (a DLL, its functions: a name, or an ordinal by number),
        with each row's names table, where its optional header points."""
        base, stored_at = 0x1000, 0x200
        width = 4 if pe32 else 8
        flag = 1 << (width * 8 - 1)
        body = bytearray()

        def put(data: bytes) -> int:
            at = base + len(body)
            body.extend(data)
            body.extend(b"\0" * (-len(body) % 8))
            return at

        def names_table(functions: list[str | int]) -> int:
            entries = [flag | f if isinstance(f, int) else put(b"\0\0" + f.encode() + b"\0") for f in functions]
            return put(b"".join(e.to_bytes(width, "little") for e in entries) + b"\0" * width)

        rows = [(put(dll.encode() + b"\0"), names_table(functions)) for dll, functions in imports]
        late = [(put(dll.encode() + b"\0"), names_table(functions)) for dll, functions in delay]
        import_dir = put(b"".join(t.to_bytes(4, "little") + b"\0" * 8 + n.to_bytes(4, "little") + b"\0" * 4
                                  for n, t in rows) + b"\0" * 20)
        delay_dir = put(b"".join(b"\0" * 4 + n.to_bytes(4, "little") + b"\0" * 8 + t.to_bytes(4, "little")
                                 + b"\0" * 12 for n, t in late) + b"\0" * 32)
        first = 96 if pe32 else 112
        optional = bytearray(first + 16 * 8)
        optional[0:2] = (0x10B if pe32 else 0x20B).to_bytes(2, "little")
        optional[2:4] = bytes((14, 0))
        optional[first - 4:first] = (16).to_bytes(4, "little")
        for index, address in ((1, import_dir), (13, delay_dir if delay else 0)):
            optional[first + 8 * index:first + 8 * index + 4] = address.to_bytes(4, "little")
        image = bytearray(b"MZ" + b"\0" * 0x3E)
        image[0x3C:0x40] = (0x40).to_bytes(4, "little")
        image += (b"PE\0\0" + (0x014C if pe32 else 0x8664).to_bytes(2, "little") + (1).to_bytes(2, "little")
                  + b"\0" * 12 + len(optional).to_bytes(2, "little") + b"\0" * 2 + bytes(optional))
        image += (b".rdata\0\0" + len(body).to_bytes(4, "little") + base.to_bytes(4, "little")
                  + len(body).to_bytes(4, "little") + stored_at.to_bytes(4, "little") + b"\0" * 12
                  + (0x40000040).to_bytes(4, "little"))
        return bytes(image.ljust(stored_at, b"\0") + body)

    counted_imports = [("KERNEL32.dll", ["GetProcessHeap", "HeapAlloc", "HeapReAlloc", "HeapFree", "VirtualAlloc"]),
                       ("api-ms-win-crt-heap-l1-1-0.dll", ["malloc", "free", "realloc"]),
                       ("WS2_32.dll", ["send", "recv"])]
    for pe32 in (False, True):
        counted_image = pe_with_functions(counted_imports, pe32=pe32)
        expect(f"a DLL's imported functions are read by name from each row's names table (pe32 {pe32})",
               pe_import_functions(counted_image) == [(dll, name, False) for dll, names in counted_imports
                                                      for name in names])
        expect(f"a DLL whose allocators the no-heap reading counts is no finding (pe32 {pe32})",
               allocator_import_findings(counted_image) == [])
    for label, extra, delay, word in (
            ("an allocator the reading has no counter for", [("ntdll.dll", ["RtlAllocateHeap"])], [],
             "RtlAllocateHeap"),
            ("a resolver of a function by name", [("KERNEL32.dll", ["GetProcAddress"])], [], "GetProcAddress"),
            ("the system's own resolver", [("ntdll.dll", ["LdrGetProcedureAddress"])], [], "LdrGetProcedureAddress"),
            ("a function by ordinal", [("WS2_32.dll", [23])], [], "by ordinal"),
            ("a counted allocator imported late", [], [("KERNEL32.dll", ["HeapAlloc"])], "late"),
            ("a resolver imported late", [], [("KERNEL32.dll", ["GetProcAddress"])], "GetProcAddress")):
        found = allocator_import_findings(pe_with_functions(counted_imports + extra, delay))
        expect(f"a DLL that imports {label} is one finding that names it ({found})",
               len(found) == 1 and word in found[0])
    # The functions of `ntdll.dll` a library imports, the one that moves a socket's completion port and
    # those that tie a port's timer to it, and no other of it.
    for pe32 in (False, True):
        moved = pe_with_functions([("ntdll.dll", ["NtSetInformationFile"])], pe32=pe32)
        expect(f"a DLL that imports the call that moves a socket's completion port is no finding (pe32 {pe32}, "
               f"{library_findings(moved)})", library_findings(moved) == [])
        timed = pe_with_functions([("ntdll.dll", ["NtCreateWaitCompletionPacket", "NtAssociateWaitCompletionPacket",
                                                   "NtCancelWaitCompletionPacket"])], pe32=pe32)
        expect(f"a DLL that imports the calls that tie a port's timer to it is no finding (pe32 {pe32}, "
               f"{library_findings(timed)})", library_findings(timed) == [])
    for label, early, delay, word in (
            ("another function of it", ["NtSetInformationFile", "NtClose"], [], "NtClose"),
            ("a function of it by ordinal", [9], [], "by ordinal"),
            ("another function of it late", [], [("NTDLL.dll", ["NtClose"])], "NtClose")):
        found = library_findings(pe_with_functions([("ntdll.dll", early)] if early else [], delay))
        expect(f"a DLL that imports {label} is one finding that names it ({found})",
               len(found) == 1 and word in found[0])
    expect("no DLL is both imported whole and by named functions, and each named one names some",
           not SYSTEM_IMPORTS & NAMED_SYSTEM_IMPORTS.keys() and all(NAMED_SYSTEM_IMPORTS.values()))
    expect("the late imports are read from the delay-load directory as late",
           pe_import_functions(pe_with_functions([], [("KERNEL32.dll", ["HeapAlloc", 7])]))
           == [("KERNEL32.dll", "HeapAlloc", True), ("KERNEL32.dll", None, True)])
    # The names a DLL imports from the C runtime's API sets, held to what each set exports. An x86
    # DLL whose imports of `_strtod_l`, `_create_locale` and `_free_locale` reach the loader without
    # their own underscore is the one no program could load.
    recorded = apiset_exports()
    expect("the exports are recorded for every API set of the C runtime the library may import, none empty",
           set(recorded) == {dll for dll in SYSTEM_IMPORTS if dll.startswith("api-ms-win-crt-")}
           and all(recorded.values()))
    crt_imports = [("api-ms-win-crt-heap-l1-1-0.dll", ["malloc", "free", "realloc"]),
                   ("api-ms-win-crt-convert-l1-1-0.dll", ["_strtod_l"]),
                   ("API-MS-WIN-CRT-LOCALE-L1-1-0.DLL", ["_create_locale", "_free_locale"]),
                   ("api-ms-win-crt-string-l1-1-0.dll", ["strcmp", "strncmp", "strncpy"]),
                   ("api-ms-win-crt-stdio-l1-1-0.dll", ["__acrt_iob_func", "__stdio_common_vfprintf",
                                                        "__stdio_common_vsprintf"]),
                   ("KERNEL32.dll", ["GetProcessHeap"])]
    for pe32 in (False, True):
        expect(f"a DLL whose every import of an API set, of any case, is a name the set exports is no finding "
               f"(pe32 {pe32})",
               import_name_findings(pe_with_functions(crt_imports, pe32=pe32), recorded) == []
               and library_findings(pe_with_functions(crt_imports, pe32=pe32)) == [])
    stripped = library_findings(pe_with_functions(
        [("api-ms-win-crt-heap-l1-1-0.dll", ["malloc", "free", "realloc"]),
         ("api-ms-win-crt-convert-l1-1-0.dll", ["strtod_l"]),
         ("api-ms-win-crt-locale-l1-1-0.dll", ["create_locale", "free_locale"])], pe32=True))
    expect(f"an x86 DLL that imports the C runtime's underscore names without their underscore is a finding "
           f"for each, naming it and its DLL ({stripped})",
           len(stripped) == 3
           and stripped[0].startswith("imports strtod_l of api-ms-win-crt-convert-l1-1-0.dll")
           and stripped[1].startswith("imports create_locale of api-ms-win-crt-locale-l1-1-0.dll")
           and stripped[2].startswith("imports free_locale of api-ms-win-crt-locale-l1-1-0.dll"))
    late = import_name_findings(pe_with_functions([], [("api-ms-win-crt-convert-l1-1-0.dll", ["strtod_l"])]),
                                recorded)
    expect(f"a late import of an API set is held to its exports as an early one is ({late})",
           len(late) == 1 and late[0].startswith("imports strtod_l of"))
    ordinal = import_name_findings(pe_with_functions([("api-ms-win-crt-heap-l1-1-0.dll", [3])]), recorded)
    expect(f"an import of an API set by ordinal is a finding ({ordinal})",
           len(ordinal) == 1 and "by ordinal" in ordinal[0])
    expect("an import of a DLL no export list is recorded for is not held to one",
           import_name_findings(pe_with_functions([("KERNEL32.dll", ["NoSuchFunction"])]), recorded) == [])
    # The program counts the libraries it imports from: one of the package it names nothing of is
    # outside its count.
    both = (f"{LIBRARY}.dll", f"{EXT_LIBRARY}.dll")
    expect("a program that imports from every library of its package, of any case, leaves none unnamed",
           unnamed_libraries(pe_with_tables(["KERNEL32.dll", f"{LIBRARY.upper()}.DLL", both[1]], []), both) == []
           and unnamed_libraries(pe_with_tables([f"{LIBRARY}-1.dll"], []), (f"{LIBRARY}-1.dll",)) == [])
    expect("a program that imports from the core alone leaves the additional library unnamed",
           unnamed_libraries(pe_with_tables(["KERNEL32.dll", both[0]], []), both) == [both[1]])
    expect("a library imported under another major's file name is unnamed",
           unnamed_libraries(pe_with_tables([f"{LIBRARY}-2.dll"], []), (f"{LIBRARY}-1.dll",)) == [f"{LIBRARY}-1.dll"])
    no_heap_source = NO_HEAP_PROGRAM.read_text(encoding="utf-8")
    expect("the no-heap program asks the doors' library its interface before it opens a session, which is "
           "its import from that library",
           re.search(r"in_front = stand_in_front\(\);\s*ask_additional\(\);", no_heap_source) is not None
           and "zext_additional_interface(&needed)" in no_heap_source)
    held_lists = program_import_lists(no_heap_source)
    expect(f"the no-heap program counts and refuses the names this script holds a DLL to ({held_lists})",
           held_lists == {"counted": COUNTED_ALLOCATORS, "uncounted": UNCOUNTED_ALLOCATORS,
                          "resolvers": DYNAMIC_RESOLVERS})

    # A package of any profile is asked the families it has: the log's where its build carries a sink.
    ratchet_table = (ROOT / no_heap_ratchet_gate.TABLE).read_text(encoding="utf-8")
    single_families = no_heap_ratchet_gate.program_arm_families(no_heap_source, False)
    log_family = "nostd-log-subscriber"
    zeros = "".join(f"no-heap: {family} allocs=0 bytes=0 rounds=50 windows=1 max_allocs=0 grown=0\n"
                    for family in sorted(single_families - {log_family}))
    no_log_line = f"no-heap: {log_family} not-built\n"
    silent, logging = built_statement(["query"]), built_statement(["query", "log-sink"])
    expect("the log's family of a package built without log-sink is not asked of it, and no other is left out",
           log_family in single_families
           and families_the_build_lacks(zeros + no_log_line, ratchet_table, single_families, silent)
           == {log_family: "log-sink"}
           and without_families(zeros + no_log_line, {log_family}) == zeros
           and without_families(zeros + no_log_line, set()) == zeros + no_log_line)
    expect("a family printed not-built of a build that has its capability, or of none it lacks, is still asked",
           families_the_build_lacks(zeros + no_log_line, ratchet_table, single_families, logging) == {}
           and families_the_build_lacks("no-heap: nostd-put not-built\n", ratchet_table, single_families, silent) == {}
           and families_the_build_lacks(zeros, ratchet_table, single_families, silent) == {})
    # A package's reading as a single-threaded package without log-sink printed it: its subscriber's
    # and put's families held at 0, its log's not built. Judged as the package judges it, it holds;
    # the same reading of a build with log-sink is the NOT-MEASURED the package failed on before.
    st_reading = ("no-heap: nostd-subscriber allocs=0 bytes=0 rounds=150 windows=1 max_allocs=0 grown=0\n"
                  "no-heap: nostd-put allocs=0 bytes=0 rounds=100 windows=1 max_allocs=0 grown=0\n"
                  f"no-heap: {log_family} not-built\n")
    st_held = no_heap_verdict(st_reading, ratchet_table, single_families, silent)
    st_unmeasured = no_heap_verdict(st_reading, ratchet_table, single_families, logging)
    expect("a reading with the log's family not built and every other held holds for a build without log-sink",
           st_held[:2] == (0, {log_family: "log-sink"})
           and st_held[2][-1].strip().startswith("no-heap-ratchet: PASS, 2 family(ies): 2 held, 0 failed, 0 not"))
    expect("the same reading of a build with log-sink is not measured, its log's family named",
           st_unmeasured[:2] == (3, {})
           and st_unmeasured[2][-1].strip().startswith(
               "no-heap-ratchet: NOT-MEASURED, 3 family(ies): 2 held, 0 failed, 1 not measured")
           and any(line.strip().startswith(f"no-heap-ratchet NOT-MEASURED {log_family}:") for line in st_unmeasured[2]))
    # A failed family's reason is among the lines the package says, before the summary.
    multi_families = no_heap_ratchet_gate.program_arm_families(no_heap_source, True)
    mt_reading = ("no-heap: nostd-mt-subscriber allocs=2 bytes=64 rounds=150 windows=1 max_allocs=2 grown=0\n"
                  "no-heap: nostd-mt-put allocs=0 bytes=0 rounds=100 windows=1 max_allocs=0 grown=0\n"
                  "no-heap: nostd-mt-log-subscriber not-built\n")
    mt_status, mt_lacked, mt_lines = no_heap_verdict(mt_reading, ratchet_table, multi_families, silent)
    mt_reasons = [at for at, line in enumerate(mt_lines)
                  if line.strip().startswith("no-heap-ratchet FAIL nostd-mt-subscriber: ")]
    expect("a family that allocated fails with its own reason line, said before the summary",
           (mt_status, mt_lacked) == (1, {"nostd-mt-log-subscriber": "log-sink"})
           and len(mt_reasons) == 1 and mt_reasons[0] < len(mt_lines) - 1
           and "2 allocation(s) of 64 byte(s)" in mt_lines[mt_reasons[0]]
           and mt_lines[-1].strip().startswith("no-heap-ratchet: FAIL, 2 family(ies): 1 held, 1 failed"))

    # The package's headers read off a preprocessed text of them: MSVC's markers, escapes and all, and
    # a GNU one; a system header's declarations are not the package's.
    preprocessed = "\n".join((
        '#line 1 "C:\\\\t\\\\probe.c"',
        '#line 1 "C:\\\\t\\\\package\\\\include\\\\zenoh-pico.h"',
        '#line 1 "C:\\\\Kits\\\\um\\\\winsock2.h"',
        "__declspec(dllimport) int __stdcall WSAStartup(unsigned short v, void *d);",
        "__pragma(pack(push, 8))",
        '#line 40 "C:\\\\t\\\\package\\\\include\\\\zenoh-pico/api/primitives.h"',
        "z_result_t z_open(z_owned_session_t *zs, z_moved_config_t *config,",
        "                  const z_open_options_t *options);",
        "#pragma warning(disable: 4200)",
        "typedef void (*z_closure_drop_callback_t)(void *context);",
        "typedef struct { void (*call)(void *arg, void *context); void *context; } z_owned_closure_hello_t;",
        "extern const z_owned_encoding_t ZP_ENCODING_TEXT_PLAIN;",
        "extern void (*zp_hook)(int);",
        "void (*zp_slot)(int);",
        "static inline z_locality_t z_locality_default(void) { return Z_LOCALITY_ANY; }",
        "inline void __asm__(char *instruction) { (void)(instruction); }",
        "z_moved_hello_t *z_hello_move(z_owned_hello_t *x); void z_hello_drop(z_moved_hello_t *x);",
        '_Static_assert(sizeof(int) == 4, "int is four bytes");',
        "struct __declspec(align(16)) z_aligned { int a; };",
        "typedef struct __declspec(align(16)) { int b; } z_aligned_t;",
        "static z_result_t _z_kept(int x);",
        'const char *z_text = "{(;";',
        '#line 12 "C:\\\\t\\\\package\\\\include\\\\zext/../zext/session.h"',
        "__declspec(dllimport) z_result_t __cdecl zext_session_step(const z_loaned_session_t *s, int *out);",
        "void _z_pending_clear(void *p);",
        '#line 3 "C:\\\\t\\\\probe.c"',
        "int z_probe_own(void);",
    ))
    declared, defined = header_doors(preprocessed, "c:\\t\\Package\\include")
    expect("the headers' declarations are read with the files they are written in, a system header's apart",
           declared == {"z_open", "ZP_ENCODING_TEXT_PLAIN", "zp_hook", "z_hello_move", "z_hello_drop",
                        "zext_session_step", "_z_pending_clear"}
           and defined == {"z_locality_default", "__asm__", "_z_kept"})
    gnu = '# 1 "/w/package/include/zenoh-pico.h" 1\nint z_close(void);\n# 2 "/usr/include/stdio.h" 1\nint printf(const char *f, ...);\n'
    expect("a GNU line marker places a declaration as an MSVC one does",
           header_doors(gnu, "/w/package/include") == ({"z_close"}, set()))
    expect("a marker that names another directory reads nothing",
           header_doors(gnu, "/w/other/include") == (set(), set()))
    exports = {"release/bin/l.dll": ["z_open", "z_hello_move", "_z_pending_clear", "zext_session_step",
                                     "ZP_ENCODING_TEXT_PLAIN", "zp_hook"]}
    expect("headers and DLLs that agree are no finding, a door either DLL of a build exports being the build's",
           header_export_findings(declared, defined, {**exports, "release/bin/e.dll": ["z_hello_drop"]}, {}) == [])
    expect("a door the headers declare and no DLL exports is a finding, an internal function of pico's is not",
           header_export_findings(declared | {"_z_unexported"}, defined, exports, {})
           == ["its headers declare z_hello_drop, which no DLL of it exports: a program that calls it does not link"])
    expect("a name a DLL exports that no header declares is a finding, one a header defines is not",
           header_export_findings(declared, defined, {"release/bin/l.dll": [
               *exports["release/bin/l.dll"], "z_hello_drop", "z_whatami_to_view_string", "z_locality_default"]}, {})
           == ["release/bin/l.dll exports z_whatami_to_view_string, which no header of it declares"])
    expect("headers read as declaring nothing are a finding, whatever the DLLs export",
           header_export_findings(set(), defined, exports, {}) != [])
    expect("the probe includes what the check program includes, wz's header by the package's name, and "
           "the headers zenoh-pico's programs include past its own",
           header_probe("checked_ext.h")
           == ('#include <zenoh-pico.h>\n#include <zenoh-pico/protocol/codec.h>\n#include "checked_ext.h"\n'
               '#include "zext_spi.h"\n')
           and all(f"#include {name}" in CHECK_PROGRAM.read_text(encoding="utf-8")
                   for name in ("<zenoh-pico.h>", '"zext.h"', '"zext_spi.h"')))
    expect("a package's own headers are included last, by name, in the order given",
           header_probe("checked_ext.h", ("a_layer.h", "b_layer.h")).endswith(
               '#include "zext_spi.h"\n#include "a_layer.h"\n#include "b_layer.h"\n'))
    expect("a door upstream exports and declares nowhere is upstream's own and no finding; a door upstream "
           "declares and defines nowhere, and one of wz's, are",
           header_export_findings(declared | {"z_liveliness_token_clone", "zext_unexported"}, defined, {
               "release/bin/l.dll": [*exports["release/bin/l.dll"], "z_close_options_default", "_z_unheard"],
               "release/bin/e.dll": ["z_hello_drop"]}, {"Z_FEATURE_LIVELINESS": True})
           == ["its headers declare z_liveliness_token_clone, which no DLL of it exports: a program that calls it "
               "does not link",
               "its headers declare zext_unexported, which no DLL of it exports: a program that calls it does not link",
               "release/bin/l.dll exports _z_unheard, which no header of it declares"])
    switched = declared | {"z_mutex_init", "z_reply_drop", "z_cancellation_token_drop"}
    unlinked = "which no DLL of it exports: a program that calls it does not link"
    for switches, missing in (
            ({}, []),
            ({"Z_FEATURE_QUERY": True}, ["z_reply_drop"]),
            ({"Z_FEATURE_QUERY": True, "Z_FEATURE_UNSTABLE_API": True, "Z_FEATURE_MULTI_THREAD": False},
             ["z_cancellation_token_drop", "z_reply_drop"]),
            ({"Z_FEATURE_QUERY": False, "Z_FEATURE_UNSTABLE_API": True, "Z_FEATURE_MULTI_THREAD": True},
             ["z_mutex_init"])):
        found = header_export_findings(switched, defined, {**exports, "release/bin/e.dll": ["z_hello_drop"]}, switches)
        expect(f"a door upstream defines under switches is upstream's own where the build has one of them off, "
               f"and a finding where it has all on ({switches}: {found})",
               found == [f"its headers declare {name}, {unlinked}" for name in missing])
    expect("a config.h states a switch on by defining it with no value or with one other than 0",
           config_switches("#define Z_FEATURE_UNSTABLE_API\n#define Z_FEATURE_QUERY 1\n"
                           "#define Z_FEATURE_MULTI_THREAD 0\n#define ZEXT_FEATURE_X 1\n")
           == {"Z_FEATURE_UNSTABLE_API": True, "Z_FEATURE_QUERY": True, "Z_FEATURE_MULTI_THREAD": False})
    guarded = ("#ifndef H\n#if Z_FEATURE_A == 1\n#ifdef Z_FEATURE_B\nint inner;\n#endif\n#else\nint other;\n"
               "#endif\nint outer;\n#endif\n")
    expect("a line is read under the conditionals it stands in, an #else arm as that arm, none past its #endif",
           enclosing_guards(guarded, "inner") == ["#ifndef H", "#if Z_FEATURE_A == 1", "#ifdef Z_FEATURE_B"]
           and enclosing_guards(guarded, "other") == ["#ifndef H", "#else"]
           and enclosing_guards(guarded, "outer") == ["#ifndef H"]
           and enclosing_guards(guarded, "absent") is None)
    expect("a conditional holds a line to a switch being on by #ifdef, #if defined or #if == 1 of it alone",
           guards_switch("#ifdef Z_FEATURE_B", "Z_FEATURE_B") and guards_switch("#if Z_FEATURE_A == 1", "Z_FEATURE_A")
           and guards_switch("#if defined(Z_FEATURE_A)", "Z_FEATURE_A")
           and not guards_switch("#if Z_FEATURE_A == 0", "Z_FEATURE_A")
           and not guards_switch("#if Z_FEATURE_AB == 1", "Z_FEATURE_A") and not guards_switch("#else", "Z_FEATURE_A"))
    # The headers of a package read on a host without MSVC (`host_header_doors`), as the DLL check
    # reads them: what they include from outside the package is empty, and the width's macros stand.
    with tempfile.TemporaryDirectory() as tmp:
        include = pathlib.Path(tmp) / "include"
        (include / "zenoh-pico" / "system").mkdir(parents=True)
        (include / "zenoh-pico.h").write_text('#include "zenoh-pico/api.h"\n#include <stdint.h>\n'
                                              '#include "zenoh_generic_platform.h"\n', encoding="utf-8")
        (include / "zenoh-pico" / "api.h").write_text('#include "zenoh-pico/system/windows.h"\n#include "local.h"\n'
                                                      '#include "marked.h"\n'
                                                      '#include "zenoh-pico/config.h"\n#if Z_FEATURE_SCOUTING == 1\n'
                                                      'void z_scout(void);\n#endif\n#if defined(_WIN64)\n'
                                                      'int z_wide(void);\n#endif\nint z_open(void);\n',
                                                      encoding="utf-8")
        (include / "zenoh-pico" / "local.h").write_text("static inline int z_local(void) { return 0; }\n",
                                                        encoding="utf-8")
        (include / "zenoh-pico" / "config.h").write_text("#define Z_FEATURE_SCOUTING 0\n", encoding="utf-8")
        # A header of zenoh-pico's outside ASCII is packaged with the UTF-8 byte order mark before its
        # first line, which may be an include.
        (include / "zenoh-pico" / "marked.h").write_text("\ufeff#include <marked_system.h>\n/* \u0142 */\n"
                                                         "int z_marked(void);\n", encoding="utf-8")
        (include / "zenoh-pico" / "system" / "windows.h").write_text("#include <windows.h>\nint printf(void);\n",
                                                                     encoding="utf-8")
        for name in (*PROGRAM_HEADERS, "checked_ext.h", SPI_HEADER.name):
            (include / name).parent.mkdir(parents=True, exist_ok=True)
            (include / name).write_text("", encoding="utf-8")
        # A header a library made of the package carries of its own, at the top of include/ beside wz's:
        # the names its DLL exports are declared there, and no header includes it.
        (include / "own_layer.h").write_text('#include "checked_ext.h"\nint own_layer_send(void);\n',
                                             encoding="utf-8")
        expect("a package's own headers are those at the top of include/ past zenoh-pico's and wz's, none "
               "under a directory of it",
               package_own_headers(include, "checked_ext.h") == ("own_layer.h",))
        expect("the headers a package's headers include from outside it are the system's and the other "
               "platforms', a name in quotes found beside the file that names it and one in angle brackets not",
               outside_headers(include) == {"stdint.h", "zenoh_generic_platform.h", "windows.h", "marked_system.h"})
        try:
            read = {arch: host_header_doors(include, "checked_ext.h", arch, pathlib.Path(tmp) / arch)
                    for arch in HOST_CPP_DEFINES}
        except Refusal as err:
            read = {}
            expect(f"a package's headers are read on this host: {err}", False)
        expect(f"the host reads what the headers declare under their switches and each width's macros, an "
               f"empty system header and a static function of a header apart ({read})",
               read == {"x64": ({"z_open", "z_wide", "printf", "z_marked", "own_layer_send"}, {"z_local"}),
                        "x86": ({"z_open", "printf", "z_marked", "own_layer_send"}, {"z_local"})})
    expect("a width a package is made for is a width the host reads its headers for",
           set(HOST_CPP_DEFINES) == set(ARCHES))
    compared = [str(path) for path in sorted([*(PICO_TREE / "include").rglob("*.h"), *EXT_HEADER.parent.rglob("*.h")])
                if re.search(r"_MSC_VER\s*[<>=!]", path.read_text(encoding="utf-8", errors="replace"))]
    expect(f"no header a package carries compares _MSC_VER with a number, so the host gives its presence "
           f"alone ({compared})", compared == [])
    # The arms of a host profile's library the DLL check links, each a zenoh-pico switch at 0.
    arm_decl = {"caps": {"a": {"kconfig": "WZ_CAP_A", "implies": []},
                         "b": {"kconfig": "WZ_CAP_B", "implies": ["a"]},
                         "c": {"kconfig": "WZ_CAP_C", "implies": ["b"]},
                         "d": {"kconfig": "WZ_CAP_D", "implies": []},
                         "x": {"kconfig": "WZ_CAP_X", "implies": ["a"]}},
                "switches": [
                    {"original": "zenoh-pico", "switch": "Z_FEATURE_A", "class": "maps", "anchor": "wz-capi-pico/a"},
                    {"original": "zenoh-pico", "switch": "Z_FEATURE_A_TOO", "class": "maps",
                     "anchor": "wz-capi-pico/a"},
                    {"original": "zenoh-pico", "switch": "Z_FEATURE_D", "class": "maps", "anchor": "wz-capi-pico/d"},
                    {"original": "zenoh-pico", "switch": "Z_FEATURE_C", "class": "maps", "anchor": "wz-capi-pico/c"},
                    {"original": "zenoh-pico", "switch": "Z_FEATURE_B", "class": "always", "anchor": "wz-capi-pico/b"},
                    {"original": "zenoh-pico", "switch": "BATCH_UNICAST_SIZE", "class": "maps", "anchor": "limit:B"},
                    {"original": "zenoh-c", "switch": "Z_FEATURE_A", "class": "maps", "anchor": "wz-capi-c/a"}]}
    expect("an arm is a capability of the library a zenoh-pico switch maps to, once, with every capability of "
           "the library that implies it; one the library has not, one whose switches a header leaves at 0, "
           "and a row of another class or original are none",
           switch_arm_symbols(arm_decl, ["a", "b", "c"], {"Z_FEATURE_C"})
           == [("a", ("WZ_CAP_A", "WZ_CAP_B", "WZ_CAP_C"))])
    expect("a capability with one switch a header states is an arm",
           switch_arm_symbols(arm_decl, ["a", "b", "c"], {"Z_FEATURE_A"})
           == [("a", ("WZ_CAP_A", "WZ_CAP_B", "WZ_CAP_C")), ("c", ("WZ_CAP_C",))])
    expect("an arm's fragment states its profile's header lines and each symbol n, and nothing else of it",
           arm_fragment("# wz-preset: 1\n# catalog: 2\n# base: zenoh-pico\n#\n# words\nCONFIG_WZ_CAP_Q=y\n",
                        ("WZ_CAP_A", "WZ_CAP_B"))
           == "# wz-preset: 1\n# catalog: 2\n# base: zenoh-pico\nCONFIG_WZ_CAP_A=n\nCONFIG_WZ_CAP_B=n\n")
    peer_profile = "# base: zenoh-pico\nCONFIG_WZ_ROLE_PEER=y\n"
    said, finding = arm_resolution("peer", peer_profile, "WZ_CAP_PEER was assigned the value 'n' but got the value 'y'")
    expect(f"an arm no build is, by a row whose symbol the profile states, is said and no finding ({said}, {finding})",
           said is not None and "role is peer" in said and "CONFIG_WZ_ROLE_PEER=y" in said and finding is None)
    for cid, text, refused, word in (
            ("scout", peer_profile, "refused", "no row of UNBUILDABLE_ARMS says why"),
            ("peer", "# base: zenoh-pico\nCONFIG_WZ_ROLE_CLIENT=y\n", "refused", "does not state CONFIG_WZ_ROLE_PEER=y"),
            ("peer", peer_profile, None, "no longer holds")):
        said, finding = arm_resolution(cid, text, refused)
        expect(f"an arm the table and the resolver disagree on is a finding that says how ({word}: {finding})",
               said is None and finding is not None and word in finding)
    expect("an arm that resolves and has no row is neither said nor a finding",
           arm_resolution("scout", peer_profile, None) == (None, None))
    if wz_config.kconfiglib_module() is not None:
        # Every arm of every host profile resolves or is a row of UNBUILDABLE_ARMS the profile bears
        # out, read without a link, so a profile or a table that moves is found where it moves.
        resolve_decl = wz_config.load_decl()
        resolve_table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
        resolve_off = wz_config.header_off_switches(
            resolve_decl, wz_config.platform_of_triple(resolve_decl, ARCHES[SWITCH_ARM_ARCHES[0]][0]))
        unbuilt: set[str] = set()
        for release in RELEASE_PROFILES:
            release_text = profile_input.registered(release).source.decode("utf-8")
            release_features = library_features(resolve_profile(resolve_decl, release)["features"], resolve_table)
            for cid, symbols in switch_arm_symbols(resolve_decl, release_features, resolve_off):
                with tempfile.TemporaryDirectory() as tmp:
                    fragment = pathlib.Path(tmp) / "arm.conf"
                    fragment.write_text(arm_fragment(release_text, symbols), encoding="utf-8")
                    try:
                        resolve_profile(resolve_decl, release, (fragment,))
                        refused = None
                    except Refusal as err:
                        refused = str(err)
                        unbuilt.add(cid)
                said, finding = arm_resolution(cid, release_text, refused)
                expect(f"the arm of {release} without {cid} resolves or no build is it, as a row says: {finding}",
                       finding is None)
        expect(f"each row of UNBUILDABLE_ARMS is an arm of a host profile that does not resolve ({sorted(unbuilt)})",
               set(UNBUILDABLE_ARMS) <= unbuilt)
        # The all-doors library without scouting, its headers read as the DLL check reads them, held to
        # a DLL that ties the hello family to the scouting switch and leaves z_whatami_to_view_string
        # out of it: zenoh-pico declares the family whatever the switch and that door only under it.
        arm_decl = wz_config.load_decl()
        release = RELEASE_PROFILES[0]
        arm_table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
        arms = dict(switch_arm_symbols(
            arm_decl, library_features(resolve_profile(arm_decl, release)["features"], arm_table),
            wz_config.header_off_switches(arm_decl, wz_config.platform_of_triple(arm_decl, ARCHES["x64"][0]))))
        expect(f"scouting is an arm of the all-doors library ({sorted(arms)})", "scout" in arms)
        hello = ("z_closure_hello", "z_closure_hello_call", "z_closure_hello_drop", "z_closure_hello_loan",
                 "z_closure_hello_move", "z_closure_hello_take", "z_hello_clone", "z_hello_drop", "z_hello_loan",
                 "z_hello_loan_mut", "z_hello_move", "z_hello_take", "z_hello_take_from_loaned",
                 "z_internal_closure_hello_check", "z_internal_closure_hello_null", "z_internal_hello_check",
                 "z_internal_hello_null")
        with tempfile.TemporaryDirectory() as tmp:
            declared, defined, switches = set(), set(), {}
            fragment = pathlib.Path(tmp) / "without-scout.conf"
            fragment.write_text(arm_fragment(profile_input.registered(release).source.decode("utf-8"),
                                             arms.get("scout", ())), encoding="utf-8")
            try:
                arm = resolve_profile(arm_decl, release, (fragment,))
                declared, defined, switches = build_header_doors(
                    arm_decl, library_features(arm["features"], arm_table), arm["env"], "x64",
                    pathlib.Path(tmp) / "headers")
            except Refusal as err:
                expect(f"the all-doors library without scouting resolves and its headers are read: {err}", False)
        exported = declared - defined
        found = header_export_findings(declared, defined,
                                       {"bin/l.dll": sorted((exported - set(hello)) | {"z_whatami_to_view_string"})},
                                       switches)
        expect(f"the all-doors library without scouting whose DLL ties the hello family to the switch and "
               f"exports z_whatami_to_view_string is a finding for each of the 18 ({found})",
               found == [*(f"its headers declare {name}, which no DLL of it exports: a program that calls it "
                           "does not link" for name in hello),
                         "bin/l.dll exports z_whatami_to_view_string, which no header of it declares"])
        expect("the all-doors library without scouting whose DLL exports what its headers declare is no finding",
               header_export_findings(declared, defined, {"bin/l.dll": sorted(exported)}, switches) == [])
    with tempfile.TemporaryDirectory() as tmp:
        tree = pathlib.Path(tmp)
        for switches, (header, declares), (source, defines), _, _, _, _ in UPSTREAM_SWITCHED_FAMILIES:
            for rel, written in ((header, declares + "\n"),
                                 (source, "".join(f"#if {switch} == 1\n" for switch in switches) + defines + "\n"
                                  + "#endif\n" * len(switches))):
                (tree / rel).parent.mkdir(parents=True, exist_ok=True)
                with (tree / rel).open("a", encoding="utf-8") as sink:
                    sink.write(written)
        for rel, written in UPSTREAM_UNDECLARED.values():
            with (tree / rel).open("a", encoding="utf-8") as sink:
                sink.write(written + "\n")
        (tree / "examples").mkdir()
        (tree / "examples" / "thr.c").write_text('#include "zenoh-pico/protocol/codec.h"\n', encoding="utf-8")
        expect(f"a zenoh-pico tree that bears out every disagreement and program header is no finding "
               f"({upstream_disagreement_findings(tree)})",
               upstream_disagreement_findings(tree) == [])
        platform_c = tree / "src" / "system" / "common" / "platform.c"
        kept_platform = platform_c.read_text(encoding="utf-8")
        platform_c.write_text(kept_platform.replace("#if Z_FEATURE_MULTI_THREAD == 1\n", "", 1), encoding="utf-8")
        found = upstream_disagreement_findings(tree)
        expect(f"a family upstream came to define outside its switch is a finding by its source ({found})",
               found == ["src/system/common/platform.c defines the z_task family by "
                         "`_Z_OWNED_FUNCTIONS_SYSTEM_IMPL(_z_task_t, task)` outside Z_FEATURE_MULTI_THREAD now"])
        platform_c.write_text(kept_platform, encoding="utf-8")
        platform_h = tree / "include" / "zenoh-pico" / "system" / "common" / "platform.h"
        kept_header = platform_h.read_text(encoding="utf-8")
        platform_h.write_text("#if Z_FEATURE_MULTI_THREAD == 1\n" + kept_header + "#endif\n", encoding="utf-8")
        found = upstream_disagreement_findings(tree)
        expect(f"a family upstream came to declare under its switch is a finding by its header ({found})",
               len(found) == 3 and all(" declares the z_" in line and "under Z_FEATURE_MULTI_THREAD now" in line
                                       for line in found))
        platform_h.write_text(kept_header, encoding="utf-8")
        (tree / "include" / "zenoh-pico" / "api" / "close.h").write_text(
            "void z_close_options_default(z_close_options_t *options);\n", encoding="utf-8")
        (tree / "examples" / "thr.c").write_text("int main(void) { return 0; }\n", encoding="utf-8")
        expect("a door upstream came to declare, and a program header no program includes, are findings",
               upstream_disagreement_findings(tree) == [
                   "a header of zenoh-pico names z_close_options_default, which upstream declared nowhere",
                   "no program of zenoh-pico includes zenoh-pico/protocol/codec.h any more"])
        expect("a directory with no zenoh-pico tree is a finding, not a pass",
               upstream_disagreement_findings(tree / "absent") != [])

    def pe_exported(*names: str) -> list[str]:
        """The exports of a DLL that exports `names`, as `pe_exports` reads them back."""
        return pe_exports(pe_with_tables([], list(names)))

    session_rs = declared_part("crates/wz-capi-pico/src/session.rs")

    # The threading arm of a package: its build statement, its config.h and each DLL's exports say
    # one arm, since a DLL of either has one file name.
    def arm_statement(on: bool) -> dict:
        return built_statement(["unstable-api", *([THREAD_SWITCH] if on else [])])

    multi_dlls = {"release/bin/l.dll": pe_exported("zp_start_read_task")}
    single_dlls = {"release/bin/l.dll": pe_exported("zp_spin_once")}
    expect("a package of either arm whose statement, config.h and exports agree has no finding",
           thread_arm_findings(arm_statement(True), "#define Z_FEATURE_MULTI_THREAD 1\n", multi_dlls) == []
           and thread_arm_findings(arm_statement(False), "#define Z_FEATURE_MULTI_THREAD 0\n", single_dlls) == [])
    for statement, header, dlls, word in (
            (arm_statement(False), "#define Z_FEATURE_MULTI_THREAD 1\n", single_dlls, "defines Z_FEATURE_MULTI_THREAD 1"),
            (arm_statement(True), "#define Z_FEATURE_MULTI_THREAD 1\n", single_dlls, "does not export zp_start_read_task"),
            (arm_statement(False), "#define Z_FEATURE_MULTI_THREAD 0\n", multi_dlls, "exports zp_start_read_task"),
            (arm_statement(True), "#define X 1\n", multi_dlls, "0 times, not once"),
            (arm_statement(True), "#define Z_FEATURE_MULTI_THREAD 1\n", {}, "no DLL"),
            (thread_rows(["yes"]), "#define Z_FEATURE_MULTI_THREAD 1\n", multi_dlls, "not true or false"),
            (thread_rows([]), "#define Z_FEATURE_MULTI_THREAD 1\n", multi_dlls, "not once"),
            ({}, "#define Z_FEATURE_MULTI_THREAD 1\n", multi_dlls, "not once")):
        found = thread_arm_findings(statement, header, dlls)
        expect(f"a package whose arm is not one in every file is a finding that says so ({word}: {found})",
               bool(found) and any(word in f for f in found))
    both = thread_arm_findings(arm_statement(True), "#define Z_FEATURE_MULTI_THREAD 1\n",
                               {"release/bin/l.dll": pe_exported("zp_start_read_task", "zp_spin_once")})
    expect("a DLL that exports the door of each arm is a finding naming the other arm's",
           len(both) == 1 and "exports zp_spin_once" in both[0])
    expect("each arm's door is one the library declares for that arm alone",
           all(f"#[cfg({'' if multi else 'not('}feature = \"multi-thread\"{'' if multi else ')'})]\n#[no_mangle]\n"
               f"pub unsafe extern \"C\" fn {THREAD_EXPORTS[multi]}(" in session_rs for multi in (True, False)))

    def pe_with_export(recorded: str, exports: list[tuple[str, bool]], pe32: bool = False) -> bytes:
        """A PE image of a code section at 0x1000 and a read-only one at 0x2000, whose export
        directory records the DLL name `recorded` and exports `exports` (name, is data): a code
        export's address is in the code section, a data export's in the other one."""
        code_at, rdata_at, stored_at = 0x1000, 0x2000, 0x400
        body = bytearray()

        def put(data: bytes) -> int:
            at = rdata_at + len(body)
            body.extend(data)
            body.extend(b"\0" * (-len(body) % 4))
            return at

        name_rva = put(recorded.encode() + b"\0")
        names = [put(name.encode() + b"\0") for name, _ in exports]
        functions = put(b"".join(((rdata_at + 8 * i) if data else (code_at + 16 * i)).to_bytes(4, "little")
                                 for i, (_, data) in enumerate(exports)) or b"\0" * 4)
        name_table = put(b"".join(n.to_bytes(4, "little") for n in names) or b"\0" * 4)
        ordinals = put(b"".join(i.to_bytes(2, "little") for i in range(len(exports))) or b"\0" * 2)
        count = len(exports).to_bytes(4, "little")
        export_dir = put(b"\0" * 12 + name_rva.to_bytes(4, "little") + b"\0" * 4 + count + count
                         + functions.to_bytes(4, "little") + name_table.to_bytes(4, "little")
                         + ordinals.to_bytes(4, "little"))
        first = 96 if pe32 else 112
        optional = bytearray(first + 16 * 8)
        optional[0:2] = (0x10B if pe32 else 0x20B).to_bytes(2, "little")
        optional[first - 4:first] = (16).to_bytes(4, "little")
        optional[first:first + 4] = export_dir.to_bytes(4, "little")
        image = bytearray(b"MZ" + b"\0" * 0x3E)
        image[0x3C:0x40] = (0x40).to_bytes(4, "little")
        image += (b"PE\0\0" + (0x014C if pe32 else 0x8664).to_bytes(2, "little") + (2).to_bytes(2, "little")
                  + b"\0" * 12 + len(optional).to_bytes(2, "little") + b"\0" * 2 + bytes(optional))
        code = b"\xc3" * 0x100
        for section, address, size, offset, flags in (
                (b".text\0\0\0", code_at, len(code), stored_at, 0x60000020),
                (b".rdata\0\0", rdata_at, len(body), stored_at + len(code), 0x40000040)):
            image += (section + size.to_bytes(4, "little") + address.to_bytes(4, "little")
                      + size.to_bytes(4, "little") + offset.to_bytes(4, "little") + b"\0" * 12
                      + flags.to_bytes(4, "little"))
        return bytes(image.ljust(stored_at, b"\0") + code + body)

    def import_library(entries: list[tuple[str, str]]) -> bytes:
        """A COFF archive of a linker member, then one short import entry per (symbol, DLL)."""

        def member(name: bytes, data: bytes) -> bytes:
            header = (name.ljust(16) + b"0".ljust(12) + b"".ljust(6) + b"".ljust(6) + b"0".ljust(8)
                      + str(len(data)).encode().ljust(10) + b"`\n")
            return header + data + b"\n" * (len(data) % 2)

        out = b"!<arch>\n" + member(b"/", b"\0\0\0\0")
        for symbol, dll in entries:
            out += member(b"x.dll/", b"\0\0\xff\xff\0\0" + b"\0" * 14 + symbol.encode() + b"\0" + dll.encode() + b"\0")
        return out

    shipped_as = "wz_capi_pico-1.dll"
    export_rows = [("z_open", False), ("zext_version", True), ("z_close", False)]
    for pe32 in (False, True):
        expect(f"a DLL's export directory gives the name the link recorded and each export, data told "
               f"apart from code by its section ({'PE32' if pe32 else 'PE32+'})",
               pe_export_table(pe_with_export(shipped_as, export_rows, pe32)) == (shipped_as, export_rows))
    no_exports = bytearray(pe_with_tables(system, []))
    directory_at = 0x40 + 4 + 20 + 112
    no_exports[directory_at:directory_at + 4] = b"\0\0\0\0"
    expect("an image with no export directory records no name and exports nothing",
           pe_export_table(bytes(no_exports)) == ("", []))
    # The core's names in every file of a package: each surface is clean in a package of the maker's
    # own words, and each holding one of the core's names is a finding of that file.
    with tempfile.TemporaryDirectory() as tmp:
        stage = pathlib.Path(tmp) / "pinned-pico-0.1.0-p-windows-x64-split-nostd-0123456789"
        for rel in ("release/bin", "release/lib", "include"):
            (stage / rel).mkdir(parents=True)
        made_by = {"form": "split", "libraries": ["pinned_pico", "pinned_more"], "headers": {"ext": "pinned_ext.h"},
                   "crate": {"name": "pinned-lib", "manifest": "../p/Cargo.toml"},
                   "licence": {"files": ["LICENSE"], "notice_name": "Pinned Pico",
                               "spdx_id": "LicenseRef-pinned OR MIT", "copyright": "Copyright (c) 2026 a maker"}}
        (stage / MANIFEST).write_text(render_json(made_by), encoding="utf-8")
        (stage / "LICENSE").write_text("Pinned Pico's licence, which may say wz: its maker's words\n", encoding="utf-8")
        clean = {
            "include/pinned_ext.h": b"/* SPDX-License-Identifier: LicenseRef-pinned OR MIT */\n"
                                    b"/* ZEXT_FEATURE_E2E_SENDER: pinned_pico.dll, built by pinned-lib */\n",
            "release/bin/pinned_pico.dll": pe_with_tables(["KERNEL32.dll"], ["z_open", "zext_version"]),
            "release/bin/pinned_more.dll": pe_with_tables(["pinned_pico.dll"], ["zext_e2e_sender_new"])
            + "zext-only".encode("utf-16-le"),
            "release/lib/pinned_more.lib": import_library([("zext_e2e_sender_new", "pinned_more.dll")]),
        }
        for rel, data in clean.items():
            (stage / rel).write_bytes(data)
        expect("a package of its maker's own words holds no name of the core: its texts, its file names, its "
               "libraries' exports, imports and strings, its import library and the licence it carries",
               package_core_name_findings(stage, made_by) == [])
        for rel, data, surface in (
                ("include/pinned_ext.h", b"/* what wz adds */\n", "text"),
                ("include/wz_ext.h", b"/* the extension */\n", "file name"),
                ("release/bin/pinned_pico.dll", pe_with_tables(["KERNEL32.dll"], ["z_open", "wz_version"]), "export"),
                ("release/bin/pinned_more.dll", pe_with_tables(["wz_capi_pico.dll"], []), "import"),
                ("release/bin/pinned_more.dll", pe_with_tables(["pinned_pico.dll"], []) + b"\0by watching-zenoh\0",
                 "ASCII string"),
                ("release/bin/pinned_more.dll", pe_with_tables(["pinned_pico.dll"], []) + "libWz".encode("utf-16-le"),
                 "UTF-16LE string"),
                ("release/lib/pinned_more.lib", import_library([("z_open", "wz_capi_pico.dll")]),
                 "import library's entry")):
            path = stage / rel
            path.write_bytes(data)
            found = package_core_name_findings(stage, made_by)
            expect(f"the core's name in a package's {surface} is a finding of that file ({found})",
                   found != [] and all(f.startswith(f"{rel}: {shipped_names.CORE_NAME_KIND}") for f in found))
            if rel in clean:
                path.write_bytes(clean[rel])
            else:
                path.unlink()
        (stage.parent / "wz-pinned").mkdir()
        expect("the package's own name is read, and a manifest that states no licence is a finding",
               package_core_name_findings(stage.parent / "wz-pinned", made_by)
               == [f"the package's name: {shipped_names.CORE_NAME_KIND}: 'wz'"]
               and package_core_name_findings(stage, {**made_by, "licence": None})
               == ["the manifest states no licence the package carries (`licence`)"])
    expect("the module definition names the DLL it is packaged as and marks each data export DATA",
           module_definition(shipped_as, export_rows)
           == 'LIBRARY "wz_capi_pico-1.dll"\nEXPORTS\n    z_open\n    zext_version DATA\n    z_close\n')
    implib = import_library([("z_open", shipped_as), ("__imp_zext_version", shipped_as)])
    expect("an import library's short import entries name the DLL a program loads, past its linker member",
           import_library_dlls(implib) == [shipped_as, shipped_as])
    for bad in (b"MZ", b"!<arch>\n" + b"/".ljust(58) + b"xx"):
        try:
            import_library_dlls(bad)
            expect(f"{bad[:8]!r} is refused as an import library", False)
        except Refusal:
            pass
    expect("a DLL whose export directory and import library both name the file it is packaged as is no finding",
           library_name_findings(pe_with_export(shipped_as, export_rows), implib, shipped_as) == [])
    unnamed = library_name_findings(pe_with_export("wz_capi_pico.dll", export_rows),
                                    import_library([("z_open", "wz_capi_pico.dll")]), shipped_as)
    expect("a DLL linked under cargo's name, its import library naming that name, is a finding of each",
           len(unnamed) == 2 and "names it wz_capi_pico.dll, not wz_capi_pico-1.dll" in unnamed[0]
           and "imports from wz_capi_pico.dll" in unnamed[1])
    expect("an import library with no import entry is a finding",
           library_name_findings(pe_with_export(shipped_as, export_rows), import_library([]), shipped_as)
           == ["its import library has no import entry"])
    with tempfile.TemporaryDirectory() as tmp:
        named_dir = pathlib.Path(tmp) / "t"
        named_dir.mkdir()
        dll_path = named_dir / f"{LIBRARY}.dll"
        linked_report = json.dumps({"reason": "compiler-artifact",
                                    "target": {"name": LIBRARY, "kind": ["cdylib"]},
                                    "filenames": [dll_path.as_posix()]})
        given: list[tuple[str, ...]] = []

        def lld_link(exports: list[tuple[str, bool]], recorded: str | None = None, writes: bool = True):
            """A second link as lld-link makes it: the DLL written to the last `/OUT` given, its
            export directory recording that file's name (or `recorded`), the import library and
            the symbols to theirs; cargo's report still names the first link's DLL."""
            def link_again(extra: tuple[str, ...]) -> str:
                given.append(extra)
                paths = {arg.split(":", 1)[0]: pathlib.Path(arg.split(":", 1)[1])
                         for arg in (a.removeprefix("link-arg=") for a in extra if a != "-C")}
                if writes:
                    out = paths["/OUT"]
                    out.write_bytes(pe_with_export(recorded or out.name, exports))
                    paths["/IMPLIB"].write_bytes(b"!<arch>\n")
                    paths["/PDB"].write_bytes(b"pdb")
                return linked_report
            return link_again

        dll_path.write_bytes(pe_with_export(f"{LIBRARY}.dll", export_rows))
        scratch = pathlib.Path(tmp) / "named"
        linked = named_link(linked_report, lld_link(export_rows), LIBRARY, LIBRARY, abi_named(1), scratch)
        wrote = scratch / "link"
        definition = wrote / f"{LIBRARY}.def"
        expect("the one library is linked again under its packaged file, its import library and "
               "its symbols under the library's name, with a module definition of the first link's "
               "exports naming that file",
               given == [("-C", f"link-arg=/DEF:{definition}", "-C", f"link-arg=/OUT:{wrote / shipped_as}",
                          "-C", f"link-arg=/IMPLIB:{wrote / LIBRARY}.lib",
                          "-C", f"link-arg=/PDB:{wrote / LIBRARY}.pdb")]
               and definition.read_text(encoding="utf-8") == module_definition(shipped_as, export_rows))
        place = linked.dll.parent
        expect("the files of the link as packaged are read from where that link's are kept, not from cargo's "
               "report of the first link",
               place.parent == scratch
               and linked == LinkedLibrary(place / shipped_as, place / f"{LIBRARY}.lib", place / f"{LIBRARY}.pdb")
               and pe_export_table(linked.dll.read_bytes()) == (shipped_as, export_rows)
               and pe_export_table(dll_path.read_bytes())[0] == f"{LIBRARY}.dll")
        for second, why in ((lld_link(export_rows[:2]), "exports otherwise"),
                            (lld_link(export_rows, f"{LIBRARY}.dll"), "records the DLL as"),
                            (lld_link(export_rows, writes=False), f"wrote no {shipped_as}, {LIBRARY}.lib")):
            try:
                named_link(linked_report, second, LIBRARY, LIBRARY, abi_named(1), pathlib.Path(tmp) / why[:5])
                expect(f"a second link that {why} is refused", False)
            except Refusal as err:
                expect(f"a second link that {why} is refused, saying so ({err})", why in str(err))
        expect("the same second link made again, cargo holding it and writing nothing, is read from the files kept "
               "of it",
               named_link(linked_report, lld_link(export_rows, writes=False), LIBRARY, LIBRARY, abi_named(1),
                          scratch) == linked)
        try:
            named_link(linked_report, lld_link(export_rows, writes=False), LIBRARY, LIBRARY, abi_named(1), scratch,
                       ("-C", "link-arg=/ORDER:@other"))
            expect("a second link of another layout that wrote nothing is not read as the kept one", False)
        except Refusal as err:
            expect(f"a second link of another layout that wrote nothing is not read as the kept one ({err})",
                   f"wrote no {shipped_as}" in str(err))
        dll_path.write_bytes(pe_with_export(f"{LIBRARY}.dll", export_rows) + b"moved")
        try:
            named_link(linked_report, lld_link(export_rows, writes=False), LIBRARY, LIBRARY, abi_named(1), scratch)
            expect("a second link that wrote nothing for a first link that moved is not read as the kept one", False)
        except Refusal as err:
            expect(f"a second link that wrote nothing for a first link that moved is not read as the kept one ({err})",
                   f"wrote no {shipped_as}" in str(err))
        dll_path.write_bytes(pe_with_export(f"{LIBRARY}.dll", export_rows))
        renamed_scratch = pathlib.Path(tmp) / "renamed"
        given.clear()
        relinked = named_link(linked_report, lld_link(export_rows), LIBRARY, "pinned_more", None, renamed_scratch)
        expect("a library of no major is linked again under the name the package gives it, the first link "
               "of its target read for its exports",
               [path.name for path in (relinked.dll, relinked.implib, relinked.pdb)]
               == ["pinned_more.dll", "pinned_more.lib", "pinned_more.pdb"]
               and pe_export_table(relinked.dll.read_bytes()) == ("pinned_more.dll", export_rows)
               and f"link-arg=/OUT:{renamed_scratch / 'link' / 'pinned_more.dll'}" in given[0])

    repro_cases(expect)
    commit_tree_cases(expect)
    if sys.platform == "linux":
        linked_twice_cases(expect)

    # The size ceiling of the all-doors DLL: its cases, the headers it reads, the derivation of the
    # reference, and what keeps a reading from being a figure.
    expect("one ceiling case per threading arm and width, named by both, with its machine and CMake platform",
           CEILING_CASES == {"pico-release-windows-x64": "x64", "pico-release-windows-x86": "x86",
                             "pico-release-st-windows-x64": "x64", "pico-release-st-windows-x86": "x86"}
           and ceiling_case("x86", True) == "pico-release-windows-x86"
           and ceiling_case("x86", False) == "pico-release-st-windows-x86"
           and set(MACHINES) == set(ARCHES) == set(CMAKE_PLATFORMS)
           and CMAKE_PLATFORMS["x86"] == "Win32" and MACHINES["x86"] == 0x014C)
    expect("a PE image's machine and linker are read from its own headers",
           pe_header(image) == (0x8664, "14.44")
           and pe_header(pe_image([(b".text", 1, 0x60000020)], optional=240, machine=0x014C,
                                  linker=(14, 38))) == (0x014C, "14.38"))
    try:
        pe_header(pe_image([(b".text", 1, 0x60000020)]))
        expect("an image whose optional header cannot hold the linker's version is refused", False)
    except Refusal:
        pass
    wz_dll = pe_image([(b".text", 5000, 0x60000020), (b".rdata", 1000, 0x40000040),
                       (b".pdata", 120, 0x40000040), (b".reloc", 40, 0x42000040)], optional=240)
    pico_dll = pe_image([(b".text", 4000, 0x60000020), (b".pdata", 100, 0x40000040)], optional=240)
    expect("the unwind data is the exception directory's bytes, and an image without one has none",
           unwind_bytes(wz_dll) == 120 and unwind_bytes(image) == 0)
    expect("the text of a DLL counts its unwind data and not its relocations",
           pe_sizes(wz_dll)["text"] == 6120 and pe_sizes(pico_dll)["text"] == 4100)

    feature_table = {"os-host": [], "query": [], "link-udp": [], "std": [], THREAD_SWITCH: []}
    drop_in = wz_config.PICO_DROP_IN
    switch_rows = {"switches": [
        {"original": "zenoh-pico", "switch": "Z_FEATURE_QUERY", "class": "maps", "anchor": drop_in + "query"},
        {"original": "zenoh-pico", "switch": "Z_FEATURE_LINK_UDP_UNICAST", "class": "maps",
         "anchor": drop_in + "link-udp"},
        {"original": "zenoh-pico", "switch": "Z_FEATURE_LIVELINESS", "class": "always"},
        {"original": "zenoh-pico", "switch": THREAD_MACRO, "class": "maps", "anchor": drop_in + THREAD_SWITCH},
        {"original": "zenoh-pico", "switch": "Z_FEATURE_RAWETH_TRANSPORT", "class": "never"},
        {"original": "zenoh-pico", "switch": "FRAG_MAX_SIZE", "class": "maps", "anchor": drop_in + "query"},
        {"original": "zenoh-pico", "switch": "Z_FEATURE_LINK_TLS", "class": "maps", "anchor": drop_in + "query",
         "upstream_absent_on": ["windows-x86_64-msvc", "windows-x86-msvc"]},
        {"original": "zenoh-pico", "switch": "BATCH_UNICAST_SIZE", "class": "maps",
         "anchor": "limit:PICO_UNICAST_BATCH_BYTES"},
        {"original": "zenoh-c", "switch": "Z_FEATURE_SHARED_MEMORY", "class": "always"}],
        "limits": [lim for lim in statement_decl["limits"] if lim["id"] == "PICO_UNICAST_BATCH_BYTES"],
        "platforms": [{"id": "windows-x86_64-msvc", "triple": "x86_64-pc-windows-msvc"},
                      {"id": "windows-x86-msvc", "triple": "i686-pc-windows-msvc"}]}
    at_defaults = built_statement(["query", "os-host", THREAD_SWITCH])
    shipped = {"target": "x86_64-pc-windows-msvc", "stdlib": "nostd", "form": "single",
               "features": ["query", "os-host", THREAD_SWITCH]}
    asked = {"Z_FEATURE_QUERY": 1, "Z_FEATURE_LINK_UDP_UNICAST": 0, "Z_FEATURE_LIVELINESS": 1,
             THREAD_MACRO: 1, "Z_FEATURE_RAWETH_TRANSPORT": 0, "Z_FEATURE_LINK_TLS": 0}
    facts = size_facts(shipped, at_defaults, feature_table, switch_rows)
    expect("the reference of a package is its width's, its switches derived from its features, "
           "and a switch zenoh-pico's Windows port has not off though the feature it maps is on",
           facts == {"case": "pico-release-windows-x64", "arch": "x64", "vcvars": "x64",
                     "cmake_platform": "x64", "features": ["multi-thread", "os-host", "query"],
                     "reference_switches": asked, "reference_cmake": list(REFERENCE_CMAKE),
                     "reference_config": "Release", "msvc_toolset": MSVC_TOOLSET,
                     "cmake_version": CMAKE_VERSION})
    # The single-threaded library is read as the multi-threaded one is, by the arm its statement
    # states and not by its profile's name, beside zenoh-pico built in that arm.
    single = {**shipped, "profile": RELEASE_PROFILES[1], "features": ["query", "os-host"]}
    single_statement = built_statement(["query", "os-host"])
    single_facts = size_facts(single, single_statement, feature_table, switch_rows)
    expect("a package of the single-threaded library is read by its own case, its zenoh-pico built in "
           "that arm and otherwise as the multi-threaded package's",
           single_facts == {**facts, "case": "pico-release-st-windows-x64", "features": ["os-host", "query"],
                            "reference_switches": {**asked, THREAD_MACRO: 0}})
    expect("the single-threaded x86 package is read by the single-threaded x86 case",
           size_facts({**single, "target": "i686-pc-windows-msvc"}, single_statement, feature_table,
                      switch_rows)["case"] == "pico-release-st-windows-x86")
    expect("a package's case is the arm its statement states, whatever its profile is named",
           size_facts({**shipped, "profile": RELEASE_PROFILES[1]}, at_defaults, feature_table, switch_rows)["case"]
           == "pico-release-windows-x64")
    expect("only a reading of the multi-threaded all-doors DLL is graded by the like-for-like rows",
           features_arm_refusal({"arch": "x64", "case": "pico-release-windows-x64"}) is None
           and "--size-judge alone" in (features_arm_refusal({"arch": "x64", "case": single_facts["case"]}) or "")
           and features_arm_refusal({"arch": "arm", "case": "pico-release-windows-arm"}) is not None)
    lowered = built_statement(shipped["features"], {"PICO_UNICAST_BATCH_BYTES": 1024})
    expect("a package whose statement states a value switch's limit under the number its sessions "
           "open at asks zenoh-pico for that number beside its on/off switches",
           size_facts(shipped, lowered, feature_table, switch_rows)["reference_switches"]
           == {**asked, "BATCH_UNICAST_SIZE": 1024})
    # A bound past the opening is memory the build holds for a session that states more: its
    # sessions still open at zenoh-pico's default, so zenoh-pico is asked for that default.
    raised = built_statement(shipped["features"], {"PICO_UNICAST_BATCH_BYTES": 65535})
    expect("a package whose statement raises a value switch's bound past the number its sessions "
           "open at asks zenoh-pico for the number they open at, its default",
           size_facts(shipped, raised, feature_table, switch_rows)["reference_switches"] == asked)
    expect("the x86 package's reference is built for Win32 with the x86 compiler",
           size_facts({**shipped, "target": "i686-pc-windows-msvc"}, at_defaults, feature_table, switch_rows)
           ["cmake_platform"] == "Win32")
    expect("the reference is pico's own Release build, linked as an optimized DLL is",
           "-DCMAKE_BUILD_TYPE=Release" in REFERENCE_CMAKE and REFERENCE_CONFIG == "Release"
           and "-DCMAKE_SHARED_LINKER_FLAGS_RELEASE=/INCREMENTAL:NO /OPT:REF /OPT:ICF" in REFERENCE_CMAKE)
    # A manifest does not hold its package's statement (`package_statement` reads it beside it), so
    # one that held a statement under that key would still be read with none.
    for manifest, statement, word in (({**shipped, "stdlib": "std"}, at_defaults, "std"),
                                      ({**shipped, "form": "split"}, at_defaults, "split"),
                                      ({**shipped, "preset": "zenoh-pico"}, at_defaults, "preset"),
                                      ({**single, "features": ["query", "os-host", THREAD_SWITCH]}, single_statement,
                                       "single-threaded"),
                                      ({**shipped, "features": ["query", "os-host"]}, at_defaults, "multi-threaded"),
                                      (shipped, {**at_defaults, "capabilities": thread_rows([])["capabilities"]},
                                       "multi-thread capability 0 times"),
                                      ({**shipped, "features": ["query", "absent"]}, at_defaults, "absent"),
                                      ({**shipped, "features": []}, at_defaults, "features"),
                                      (shipped, {}, "limits"),
                                      (shipped, None, "limits"),
                                      ({**shipped, "statement": at_defaults}, None, "limits"),
                                      ({**shipped, "target": "aarch64-pc-windows-msvc"}, at_defaults, "aarch64")):
        try:
            size_facts(manifest, statement, feature_table, switch_rows)
            expect(f"a package not of the package form, or names {word}, is refused", False)
        except Refusal as err:
            expect(f"the refusal names {word} ({err})", word in str(err))
    plan = {"schema": SIZE_PLAN_SCHEMA, **facts, "package": {"sha256": "0" * 64}, "reference_pin": "p"}
    expect("a plan made by this tree's derivation differs from it nowhere", plan_mismatch(plan, facts) == [])
    expect("a plan whose switches or width were changed is named by those entries",
           plan_mismatch({**plan, "reference_switches": {**asked, "Z_FEATURE_QUERY": 0}, "arch": "x86"}, facts)
           == ["arch", "reference_switches"])
    expect("another DLL of the reading's reference differs from its plan in nothing the reference is, "
           "whatever its case and features",
           reference_mismatch(plan, {**facts, "case": "pico-api-windows-x64", "features": ["os-host"]}) == [])
    expect("another DLL whose zenoh-pico or width is not the reading's is named by those entries",
           reference_mismatch(plan, {**facts, "reference_switches": {**asked, "Z_FEATURE_QUERY": 0},
                                     "cmake_platform": "Win32"}) == ["cmake_platform", "reference_switches"])
    expect("the reference of a DLL is derived from its features as the package's is",
           reference_facts("x64", ["query", "os-host", THREAD_SWITCH], feature_table, switch_rows, {"UNICAST": 2048})
           == {key: value for key, value in facts.items() if key != "case"})
    built = "\n".join(f"#define {s} {v}" for s, v in asked.items()) + "\n"
    asked_cache = dict(a.removeprefix("-D").split("=", 1) for a in REFERENCE_CMAKE)
    expect("a reading of one machine, one linker, both unwind tables and the asked build is a figure",
           size_findings(facts, wz_dll, pico_dll, built, asked_cache) == ([], []))
    other_link = pe_image([(b".text", 4000, 0x60000020), (b".pdata", 100, 0x40000040)], optional=240,
                          linker=(14, 38))
    found, _ = size_findings(facts, wz_dll, other_link, built, asked_cache)
    expect("two linkers are a finding naming both versions",
           len(found) == 1 and "14.44" in found[0] and "14.38" in found[0])
    nostd_config = (CRATES / NOSTD_CONFIG).read_text(encoding="utf-8")
    expect("the package DLL of each width is linked by rust-lld, the linker a reading's reference is held to",
           all(re.search(rf'^\[target\.{re.escape(target)}\]\nlinker = "rust-lld"$', nostd_config, re.M)
               for target, _ in ARCHES.values()))
    with tempfile.TemporaryDirectory() as tmp:
        reading_dir = pathlib.Path(tmp)
        (reading_dir / SIZE_PLAN).write_text(json.dumps({"schema": SIZE_PLAN_SCHEMA}), encoding="utf-8")
        stated = {"schema": SIZE_READING_SCHEMA, "date": "d", "reference_cache": {}, "linker": "LLD 20.1.8",
                  "toolchain": read_with(one_build, CMAKE_VERSION)["reading"]["toolchain"]}
        for compiler in (other_build, one_build):
            (reading_dir / SIZE_READING).write_text(json.dumps(
                {**stated, "toolchain": read_with(compiler, CMAKE_VERSION)["reading"]["toolchain"]}), encoding="utf-8")
            expect(f"a reading whose reference the Rust toolchain's lld-link linked is read, by cl {compiler}",
                   read_reading(reading_dir)[1]["linker"] == "LLD 20.1.8")
        for linker in ("Microsoft (R) Incremental Linker Version 14.52.37029.0", None):
            (reading_dir / SIZE_READING).write_text(json.dumps({**stated, "linker": linker}), encoding="utf-8")
            try:
                read_reading(reading_dir)
                expect(f"a reading whose reference was linked by {linker!r} is refused", False)
            except Refusal as err:
                expect(f"the refusal names the linker to give ({err})", "-Linker" in str(err))
        for toolchain in (f"gcc 13; cmake version {CMAKE_VERSION}; linker LLD 20.1.8",
                          read_with(one_build, "4.2.1")["reading"]["toolchain"]):
            (reading_dir / SIZE_READING).write_text(json.dumps({**stated, "toolchain": toolchain}),
                                                    encoding="utf-8")
            try:
                read_reading(reading_dir)
                expect(f"a reading off the pin ({toolchain}) is refused", False)
            except Refusal as err:
                expect(f"a reading off the pin is refused, naming what it misses ({err})",
                       "off the lane's pin" in str(err) and ("MSVC's cl" in str(err) or CMAKE_VERSION in str(err)))
        (reading_dir / SIZE_READING).write_text(
            json.dumps({**stated, "schema": "wz-pico-size-windows-reading/1"}), encoding="utf-8")
        try:
            read_reading(reading_dir)
            expect("a reading of the schema that stated no linker is refused", False)
        except Refusal as err:
            expect(f"the refusal names the schema ({err})", SIZE_READING_SCHEMA in str(err))
    found, _ = size_findings(facts, pe_image([(b".text", 5000, 0x60000020), (b".pdata", 1, 0x40000040)],
                                             optional=240, machine=0x014C), pico_dll, built, asked_cache)
    expect("a DLL of another machine than the width's is a finding naming its side",
           len(found) == 1 and found[0].startswith("the all-doors DLL") and "0x014c" in found[0])
    found, _ = size_findings(facts, pe_image([(b".text", 5000, 0x60000020)], optional=240), pico_dll, built,
                             asked_cache)
    expect("unwind data on one side alone is a finding", len(found) == 1 and ".pdata=0" in found[0])
    found, _ = size_findings(facts, wz_dll, pico_dll, built,
                             {**asked_cache, "CMAKE_SHARED_LINKER_FLAGS_RELEASE": "/INCREMENTAL:NO"})
    expect("a reference configured otherwise than asked is a finding naming the entry",
           len(found) == 1 and "CMAKE_SHARED_LINKER_FLAGS_RELEASE" in found[0])
    found, _ = size_findings(facts, wz_dll, pico_dll, built, {})
    expect("a cache that holds none of the asked entries is a finding for each",
           len(found) == len(REFERENCE_CMAKE))
    found, said = size_findings(facts, wz_dll, pico_dll, built.replace("Z_FEATURE_QUERY 1", "Z_FEATURE_QUERY 0"),
                                asked_cache)
    expect("a switch pico built otherwise than asked is a note and no finding",
           found == [] and len(said) == 1 and "Z_FEATURE_QUERY" in said[0])
    valued = {**facts, "reference_switches": {**asked, "BATCH_UNICAST_SIZE": 65535}}
    found, said = size_findings(valued, wz_dll, pico_dll, built + "#define Z_BATCH_UNICAST_SIZE 2048\n",
                                asked_cache)
    expect("a value switch pico built at another number than asked is a note naming it",
           found == [] and len(said) == 1 and "BATCH_UNICAST_SIZE" in said[0])
    expect("a value switch pico built at the number asked is no note",
           size_findings(valued, wz_dll, pico_dll, built + "#define Z_BATCH_UNICAST_SIZE 65535\n", asked_cache)
           == ([], []))
    committed_table = ceiling.load_ceiling()
    committed_rows = ceiling.ceiling_rows(committed_table)
    committed_owed = ceiling.table_owed(committed_table)
    expect("the committed ceiling table has a well-formed row for the all-doors DLL of each arm and width",
           all(case in committed_rows
               and ceiling.row_findings(case, committed_rows[case], CASE_TARGETS[case]) == []
               for case in CEILING_CASES))
    expect("the committed ceiling table has a well-formed row for the like-for-like library and for "
           "each door over it, of each width",
           all(case in committed_rows
               and ceiling.row_findings(case, committed_rows[case], CASE_TARGETS[case]) == []
               for case in FEATURE_CASES))
    expect("every case of this lane has its target: the like-for-like library the win target, each "
           "door a budget, and the all-doors DLL and each behaviour a ratchet",
           set(CASE_TARGETS) == set(CEILING_CASES) | set(FEATURE_CASES)
           and all(CASE_TARGETS[case] == ceiling.TARGET_RATCHET for case in CEILING_CASES)
           and CASE_TARGETS["pico-api-windows-x64"] == CASE_TARGETS["pico-api-windows-x86"]
           == ceiling.TARGET_WIN
           and all(CASE_TARGETS[case] == ceiling.TARGET_BUDGET
                   for case, (_, feature) in FEATURE_CASES.items() if feature in RELEASE_DOORS)
           and all(CASE_TARGETS[case] == ceiling.TARGET_RATCHET
                   for case, (_, feature) in FEATURE_CASES.items() if feature in RELEASE_BEHAVIOURS)
           and CASE_TARGETS["pico-api-windows-x86-with-udp-listen"] == ceiling.TARGET_BUDGET
           and sum(target == ceiling.TARGET_BUDGET for target in CASE_TARGETS.values())
           == len(ARCHES) * len(RELEASE_DOORS)
           and sum(target == ceiling.TARGET_RATCHET for target in CASE_TARGETS.values())
           == len(CEILING_CASES) + len(ARCHES) * len(RELEASE_BEHAVIOURS))
    expect("no feature is both a door and a behaviour, and none is listed twice",
           not set(RELEASE_DOORS) & set(RELEASE_BEHAVIOURS)
           and len(set(HELD_APART)) == len(HELD_APART) == len(RELEASE_DOORS) + len(RELEASE_BEHAVIOURS))
    # A behaviour's row starts unfilled: well formed, and its first reading fails with the
    # ratchet row to paste, which states no door's bytes and no budget.
    behaviour_case = "pico-api-windows-x64-with-behaviour-x"
    unfilled_behaviour = {"target": ceiling.TARGET_RATCHET, "ratio_at_most": None}
    behaviour_found, _ = ceiling.grade_ceiling(
        behaviour_case, unfilled_behaviour,
        ceiling.ceiling_reading(1_100_000, 408_138, "6a881c21dad1", "t", "2026-11-28"))
    expect("a behaviour's unfilled row is well formed and its first reading prints a ratchet row",
           ceiling.row_findings(behaviour_case, unfilled_behaviour, ceiling.TARGET_RATCHET) == []
           and len(behaviour_found) == 1 and '"target": "ratchet"' in behaviour_found[0]
           and ceiling.DOOR_BYTES not in behaviour_found[0] and '"budget"' not in behaviour_found[0])
    # The budgets the owner approved on 2026-11-28 (docs/c-abi-migration/arch-win-ext.md section 7,
    # docs/upstream-parity.md D9 rule 10), in bytes a door adds over the library without it, x64 and
    # x86, and switch-doors' of 2026-12-01 (its reading on the owner's Windows host and the gate's
    # tolerance beside it); every other door's is the owner's rule of 2026-12-03 (W04 of
    # docs/pico-windows-proof.md): its reading on pc3-win at e184d6f6de, the bytes it adds
    # over the like-for-like library of that width, times 1.025 and rounded up. A budget moves only
    # by the owner's ruling. The five doors of 2026-12-02 split off switch-doors and proto-text, each
    # read over its own base (`case_bases`: the closure it implies and each host it rides on), are
    # the same rule at 8e2b907bfa.
    approved = {
        "app-transport": (24_000, 23_000), "config-policy": (12_000, 11_000),
        "config-document": (22_000, 20_000), "device-requires": (4_000, 4_000),
        "shared-key-ids": (11_000, 10_000), "time-base": (5_000, 5_000),
        "remote-declaration-watch": (7_000, 7_000), "e2e-supervision": (8_000, 8_000),
        "switch-doors": (9_086, 11_357),
        "callbacks-refused": (58, 54), "clock-source": (7_922, 8_057), "config-drive": (66, 78),
        "conformance-digest": (132, 128), "declarations-synced-event": (15_851, 14_437),
        "e2e-receiver": (77_445, 67_814), "e2e-sender": (81_135, 70_516),
        "e2e-sender-demux": (80_078, 70_926), "encoding-parts": (230, 197),
        "event-ring": (2_046, 1_968), "get-options": (1_612, 1_202), "get-to-peer": (2_481, 2_506),
        "instance-key": (106_650, 95_067), "key-set-closed": (4_232, 4_592),
        "link-event-cause": (1_476, 1_251), "link-facts": (4_605, 4_551),
        "link-peer": (2_776, 2_862), "link-settings": (5_732, 5_294), "locality-check": (115, 111),
        "message-catalog": (129_593, 111_615), "message-payload": (249_141, 220_310),
        "object-pool": (5_720, 5_068), "object-pool-region": (7_352, 6_565),
        "open-declared": (1_985, 1_866), "placed-channels": (6_692, 5_335),
        "publication-options": (10_054, 9_107), "publisher-settings": (1_837, 1_419),
        "redeclare": (1_612, 1_276), "replay-cache": (170_856, 156_666),
        "resource-snapshot": (22_464, 35_174), "segment-sender": (56_371, 46_367),
        "session-memory": (5_962, 5_544), "session-step": (3_736, 3_600),
        "supervision": (4_109, 4_416), "tls-mbedtls": (250_424, 193_771),
        "token-state": (9_529, 10_505),
        "entity-link-table": (2_694, 2_444), "keyexpr-on-links": (542, 632),
        "link-set-reads": (1_107, 919), "matching-links": (10_652, 11_341),
        "proto-text": (102_062, 93_300), "publish-retry": (10_484, 11_165),
    }
    # A run by a compiler the committed rows have no reading of asks each commit once, by the lane its
    # cases are read in, and grades beside what that commit read.
    by_other = f"Microsoft (R) C/C++ Optimizing Compiler Version {other_build} for x64"
    twin_case, all_case = "pico-api-windows-x64", ceiling_case("x64", True)

    def read_by_other(case: str, grown: int = 0) -> dict:
        was = committed_rows[case]["reading"]
        return {**was, "toolchain": f"{by_other}; cmake version {CMAKE_VERSION}; linker LLD 1",
                "wz_text": was["wz_text"] * (100 + grown) // 100, ceiling.COMMIT: "d" * 40}

    asked_points = {case: read_by_other(case) for case in (twin_case, all_case, f"{twin_case}-with-udp-listen")}
    wanted = recorded_wanted(asked_points, committed_rows)
    expect("a compiler the committed rows have no reading of asks for the commits they measure, the "
           "all-doors DLL's from its package's profile, and one they have asks for none",
           wanted == {(committed_rows[twin_case]["reading"][ceiling.COMMIT], None):
                      [twin_case, f"{twin_case}-with-udp-listen"],
                      (committed_rows[all_case]["reading"][ceiling.COMMIT], RELEASE_PROFILES[0]): [all_case]}
           and recorded_wanted({case: committed_rows[case]["reading"] for case in asked_points}, committed_rows) == {})
    asked_of: list[tuple] = []

    def stand_in(commit: str, profile: str | None, cases: list[str]) -> dict[str, dict]:
        asked_of.append((commit, profile))
        if profile is not None:
            raise Refusal("its build ended 1")
        return {case: read_by_other(case, 10) for case in cases}

    beside = recorded_readings(asked_points, by_other, "selftest", stand_in, lambda: 0.0)
    grown_code, _ = ceiling_grade(twin_case, read_by_other(twin_case, 14), "selftest", "", beside)
    by_the_compiler, _ = ceiling_grade(twin_case, read_by_other(twin_case, 10), "selftest", "", beside)
    not_read, _ = ceiling_grade(all_case, asked_points[all_case], "selftest", "", beside)
    expect("each commit is built once, and one that was not leaves its cases a finding that names it",
           sorted(asked_of, key=str) == sorted(wanted, key=str) and all_case not in beside
           and len(not_read) == 1 and committed_rows[all_case]["reading"][ceiling.COMMIT] in not_read[0])
    expect("a case the new compiler made a tenth larger passes at its recorded commit's size, and one the "
           "library grew over it fails",
           by_the_compiler == [] and len(grown_code) == 1 and "over its ratchet" in grown_code[0])
    # The libraries read in parts: the lane's own jobs, then the rows graded from their texts alone.
    places_read = library_places(wz_config.load_decl())
    every = [kept_library_dir(library) for library in feature_builds(places_read)]
    lane_parts = re.search(r"^        part: \[([\d, ]+)\]$", declared_part(".github/workflows/platform.yml"),
                           re.MULTILINE)
    parts = [int(word) for word in lane_parts.group(1).split(",")] if lane_parts else [1]
    cut = [part_of(every, at, len(parts)) for at in parts]
    expect("the lane's parts are the whole of the libraries, each in one, and none is longer than a job's half",
           parts == list(range(1, len(parts) + 1)) and sorted(sum(cut, [])) == sorted(every)
           and max(map(len, cut)) <= PART_LIBRARIES)

    def refuses(call: Callable[[], object]) -> bool:
        try:
            call()
        except Refusal:
            return True
        return False

    expect("a part that holds nothing, or is none of the parts, is refused",
           refuses(lambda: part_of(every, 1, len(every) + 1)) and refuses(lambda: part_of(every, 0, 3))
           and refuses(lambda: part_of(every, 4, 3)) and refuses(lambda: part_selection("1of3")))
    twin_row = committed_rows[twin_case]["reading"]
    door_case = f"{twin_case}-with-udp-listen"

    def part_record(names: list[str], grown: int = 100, **moved: object) -> dict:
        return {**texts_record("x64", "e" * 40, by_other, read_by_other(twin_case)["toolchain"], "2026-12-24",
                               str(twin_row["pico_pin"]), twin_row["pico_text"], names,
                               {name: twin_row["wz_text"] * grown // 100 + len(name) for name in names},
                               own_cases("x64", places_read)), **moved}

    halves = [part_record(part_of(every, at, 2)) for at in (1, 2)]
    whole = joined_texts(halves, every)
    expect("the parts join to the texts of every library, and not with one missing, one held twice, one no case "
           "reads or one of another compiler",
           sorted(whole["texts"]) == sorted(every)
           and refuses(lambda: joined_texts([], every)) and refuses(lambda: joined_texts(halves[:1], every))
           and refuses(lambda: joined_texts([*halves, halves[0]], every))
           and refuses(lambda: joined_texts(halves, every[1:]))
           and refuses(lambda: joined_texts([halves[0], {**halves[1], "compiler": by_other.replace(other_build, one_build)}],
                                             every)))
    read_points, read_pairs, all_read = library_points(whole, lambda _: None)
    short = {**whole, "texts": {name: text for name, text in whole["texts"].items() if name != read_pairs[door_case][1]}}
    short_points, _, short_read = library_points(short, lambda _: None)
    expect("a case reads the text of its library, a door its bytes over its base too, and a case over a library "
           "not built whole reads nothing",
           all_read and set(read_points) == set(whole["cases"])
           and read_points[twin_case]["wz_text"] == whole["texts"][LIKE_PROFILE]
           and ceiling.DOOR_BYTES not in read_points[twin_case]
           and read_points[door_case][ceiling.DOOR_BYTES] > 0
           and not short_read and door_case not in short_points and twin_case in short_points)
    of_commit = twin_row[ceiling.COMMIT]
    earlier_names = case_libraries({twin_case: whole["cases"][twin_case]})
    earlier = part_record(earlier_names, 110, commit=of_commit, cases={twin_case: whole["cases"][twin_case]})
    expect("an earlier commit's rows are read from its parts, and one no part read, or read in part, is refused",
           recorded_points([earlier], of_commit, [twin_case])[twin_case]["wz_text"] == earlier["texts"][LIKE_PROFILE]
           and refuses(lambda: recorded_points([earlier], "f" * 40, [twin_case]))
           and refuses(lambda: recorded_points([{**earlier, "libraries": []}], of_commit, [twin_case])))
    expect("the libraries of earlier commits asked for are each named with its commit, once",
           wanted_libraries({"b": {"c": [["x", "y"], ["x", "z"]]}, "a": {"c": [["x", "x"]]}})
           == [("a", "x"), ("b", "x"), ("b", "y"), ("b", "z")])
    expect("each door's committed row states the budget the owner approved for its width, or none",
           set(approved) <= set(RELEASE_DOORS)
           and all(committed_rows[case].get("budget")
                   == (approved[door][list(ARCHES).index(width)] if door in approved else None)
                   for case, (width, door) in FEATURE_CASES.items() if door in RELEASE_DOORS))
    # A door's row is a ratchet at its reading until the door reaches its budget: at that reading it
    # passes and prints its distance to the budget, grown past the tolerance it fails, and within
    # its budget it is to be locked at it. The row is the one the measuring lane sets
    # (`ceiling_row`) for a door's committed reading with the door over its budget, so the rule is
    # held whichever of the committed doors have reached theirs.
    door_case = "pico-api-windows-x86-with-time-base"
    door_then = committed_rows[door_case]["reading"]
    door_budget = committed_rows[door_case]["budget"]

    def door_reading(wz_text: int, door_bytes: int | None) -> dict:
        return ceiling.ceiling_reading(wz_text, door_then["pico_text"], door_then["pico_pin"],
                                       door_then["toolchain"], "2026-11-28", door_bytes)

    door_row = ceiling.ceiling_row(door_reading(door_then["wz_text"], 21_504), None, ceiling.TARGET_BUDGET,
                                   door_budget)
    door_found, door_said = ceiling.grade_ceiling(door_case, door_row, door_reading(door_then["wz_text"], 21_504))
    door_grown, _ = ceiling.grade_ceiling(door_case, door_row,
                                          door_reading(door_then["wz_text"] * 103 // 100, 21_504))
    door_in, _ = ceiling.grade_ceiling(door_case, door_row, door_reading(door_then["wz_text"], 4_900))
    expect("a door's row is a budget row with no debt and no lock while it is over its budget",
           door_row.get("target") == ceiling.TARGET_BUDGET and door_row.get("budget") == 5_000
           and "debt" not in door_row and "verdict" not in door_row)
    expect("a door under its ratchet but over its budget passes and prints the distance",
           door_found == [] and len(door_said) == 1 and "16504 over its budget of 5000" in door_said[0])
    expect("a door grown past its ratchet fails",
           len(door_grown) == 1 and "budget of its own" in door_grown[0])
    expect("a door within its budget is to be locked at it",
           len(door_in) == 1 and '"verdict": "budget"' in door_in[0] and '"budget": 5000' in door_in[0])
    # Locked, the row holds the door to its budget whatever the library under it reads.
    door_locked = ceiling.ceiling_row(door_reading(door_then["wz_text"], 4_900), None, ceiling.TARGET_BUDGET,
                                      door_budget)
    held_found, held_said = ceiling.grade_ceiling(door_case, door_locked,
                                                  door_reading(door_then["wz_text"] * 103 // 100, 5_000))
    over_found, _ = ceiling.grade_ceiling(door_case, door_locked, door_reading(door_then["wz_text"], 5_001))
    expect("a door that reached its budget is a locked row with no ratchet",
           door_locked.get("verdict") == ceiling.LOCKED[ceiling.TARGET_BUDGET]
           and door_locked.get("budget") == 5_000 and "ratio_at_most" not in door_locked)
    expect("a locked door at its budget passes over a library that grew, and one byte over it fails",
           held_found == [] and len(held_said) == 1 and "within its budget of 5000" in held_said[0]
           and len(over_found) == 1 and "1 over its budget of 5000" in over_found[0])
    # The all-doors DLL's row refuses growth and nothing more: read against its committed row, a DLL
    # over zenoh-pico at its ratchet passes with no note, one that grew past the tolerance fails,
    # and one that reads WIN passes with no lock asked of it.
    release_case = ceiling_case("x64", True)
    release_row = committed_rows[release_case]
    then = release_row["reading"]

    def release_reading(wz_text: int, digest: str | None = then.get(ceiling.BUILD_DIGEST)) -> dict:
        return ceiling.ceiling_reading(wz_text, then["pico_text"], then["pico_pin"], then["toolchain"],
                                       "2026-11-28", build_digest=digest)

    expect("the all-doors DLL's row of each width in the multi-threaded arm, which the Platform job"
           " grades, states the build it was read from and the landing it measures",
           all(ceiling.BUILD_DIGEST in committed_rows[ceiling_case(arch, True)]["reading"]
               and ceiling.landing_findings(ceiling_case(arch, True), committed_rows[ceiling_case(arch, True)]) == []
               for arch in ARCHES))
    moved_build, _ = ceiling.grade_ceiling(release_case, release_row,
                                           release_reading(then["wz_text"], "sha256:" + "f" * 64), owed=committed_owed)
    expect("an all-doors DLL of another build is not graded by its size: its row is to be locked again "
           "from it",
           len(moved_build) == 1 and "another product" in moved_build[0])

    expect("the all-doors DLL's row states no debt and is held to no WIN",
           release_row.get("target") == ceiling.TARGET_RATCHET
           and "debt" not in release_row and "verdict" not in release_row)
    owes = ceiling.owed_target(release_case, release_row, committed_owed)
    at_ratchet, at_ratchet_said = ceiling.grade_ceiling(release_case, release_row, release_reading(then["wz_text"]),
                                                        owed=committed_owed)
    expect("an all-doors DLL over zenoh-pico at its ratchet passes, its one note, where its row owes growth, the "
           "ratio it reads once that is taken back",
           then["wz_text"] > then["pico_text"] and at_ratchet == []
           and len(at_ratchet_said) == (0 if owes is None else 1)
           and all(f"taken back is {owes}" in note for note in at_ratchet_said))
    grown, _ = ceiling.grade_ceiling(release_case, release_row, release_reading(then["wz_text"] * 103 // 100),
                                     owed=committed_owed)
    expect("an all-doors DLL that grew past its ratchet fails, saying the row refuses growth",
           len(grown) == 1 and "refuses growth" in grown[0])
    won, tighter = ceiling.grade_ceiling(release_case, release_row, release_reading(then["pico_text"] - 1),
                                         owed=committed_owed)
    asked = [note for note in tighter if "taken back is" not in note]
    expect("an all-doors DLL that reads WIN passes, asked only to commit the tighter ratchet, which keeps what "
           "its row owes",
           won == [] and len(asked) == 1 and '"target": "ratchet"' in asked[0] and '"verdict":' not in asked[0]
           and len(tighter) == (1 if owes is None else 2)
           and (owes is None or json.dumps(release_row[ceiling.OWES]) in asked[0]))
    expect("an all-doors DLL row held to WIN, or a like-for-like row held to no WIN, is a finding",
           ceiling.row_findings(release_case, {k: v for k, v in release_row.items() if k != "target"},
                                CASE_TARGETS[release_case]) != []
           and ceiling.row_findings("pico-api-windows-x64", committed_rows["pico-api-windows-x64"],
                                    ceiling.TARGET_RATCHET) != [])
    expect("one like-for-like case of each width and one of each feature held apart and width, none "
           "an all-doors case",
           len(FEATURE_CASES) == len(ARCHES) * (1 + len(HELD_APART))
           and FEATURE_CASES["pico-api-windows-x86"] == ("x86", None)
           and FEATURE_CASES["pico-api-windows-x64-with-replay-cache"] == ("x64", "replay-cache")
           and FEATURE_CASES["pico-api-windows-x64-with-udp-listen"] == ("x64", "udp-listen")
           and not set(FEATURE_CASES) & set(CEILING_CASES))
    like = ["os-host", "link-udp", "peer"]
    plain = {feature: [()] for feature in HELD_APART}
    expect("the like-for-like library is built first, then each door and each behaviour over it "
           "alone, in HELD_APART's order, when none brings another",
           feature_builds(plain) == [()] + [(feature,) for feature in HELD_APART])
    caps = {feature: {"implies": []} for feature in HELD_APART}
    caps["x-mid"] = {"implies": ["link-set-reads"]}
    caps["link-set-reads"] = {"implies": ["switch-doors"]}
    caps["keyexpr-on-links"] = {"implies": ["switch-doors"]}
    caps["entity-link-table"] = {"implies": ["x-mid"]}
    rides = {"proto-text": ["message-payload", "instance-key"]}
    bases = case_bases(caps, rides)
    expect("a feature is read over the features held apart it implies, transitively and in "
           "HELD_APART's order, one that rides on others over each host, and one that brings none "
           "over the twin",
           bases["keyexpr-on-links"] == [("switch-doors",)]
           and bases["entity-link-table"] == [held_closure(caps, {"link-set-reads", "switch-doors"})]
           and len(bases["entity-link-table"][0]) == 2
           and bases["proto-text"] == [("message-payload",), ("instance-key",)]
           and bases["switch-doors"] == [()] and base_findings(bases) == [])
    libraries = feature_builds(bases)
    expect("each library is built once, fewest features first, a base before the feature over it, "
           "and a base that is another feature's own library is that library",
           len(libraries) == len(set(libraries)) and libraries[0] == ()
           and [len(library) for library in libraries] == sorted(len(library) for library in libraries)
           and libraries.count(("switch-doors",)) == 1
           and all(libraries.index(base) < libraries.index(with_feature(base, feature))
                   for feature, feature_bases in bases.items() for base in feature_bases)
           and with_feature(("switch-doors",), "keyexpr-on-links") in libraries
           and with_feature(("instance-key",), "proto-text") in libraries)
    def given(cpus: int, memory_mb: int | None) -> wz_jobs.Limits:
        return wz_jobs.Limits(cpus, None, memory_mb, "a grant")

    per, beside = LIBRARY_BUILD_MB, LIBRARY_BESIDE_MB
    ample = per + 17 * beside
    expect("as many libraries are built at once as the cores and the memory given hold, no more than there are, the "
           "cores shared among them",
           [build_width(112, {}, given(18, ample)), build_width(112, {}, given(18, per + 5 * beside - 1)),
            build_width(3, {}, given(18, ample)), build_width(112, {wz_jobs.GRANT_ENV: "4"}, given(18, ample)),
            build_width(112, {}, given(4, None)), build_width(112, {}, given(18, 100))]
           == [(18, 1), (5, 4), (3, 6), (4, 1), (4, 1), (1, 18)])
    expect("the most one build took is the whole of one, and of each beside it what was read beside it",
           [build_width(112, {}, given(18, mb))[0] for mb in (per, per + beside - 1, per + beside)] == [1, 1, 2]
           and beside < per)
    expect("the most one build of a run held is said, and one past what a build is counted at is named",
           memory_lines({(): per, ("a",): per + 1, ("b",): None})
           == [f"a build is counted at {per} MB and the most one of 2 held is {per + 1} MB ({LIKE_PROFILE} with a), "
               "which is more: a run of several may pass its reservation"]
           and memory_lines({(): None}) == ["what its 1 builds held was not read"] and memory_lines({}) == [])
    wide = ctypes.sizeof(ctypes.c_size_t) == 8
    expect("a job's limits are laid out as Windows reads them",
           not wide or (ctypes.sizeof(JobLimits), JobLimits.flags.offset, JobLimits.io.offset,
                        JobLimits.job_memory.offset, JobLimits.job_peak.offset) == (144, 16, 64, 120, 136))
    told: list[int | None] = []
    expect("a command's memory is told, or that the system does not say it, and its output is read all the same",
           run([sys.executable, "-c", "print('said')"], ROOT, held=True, took=told.append) == "said\n"
           and len(told) == 1 and (told[0] is None) == (sys.platform != "win32"))
    places = build_places(pathlib.Path("/t/target") / NOSTD_DIR, MOST_PLACES)
    expect("the builds that run at once each have a target directory of their own, the package's first, every "
           "name as long as its",
           places[0] == pathlib.Path("/t/target") / NOSTD_DIR and len(set(places)) == MOST_PLACES
           and {len(str(place)) for place in places} == {len(str(places[0]))}
           and build_places(places[0], 1) == places[:1])
    lent = Places(places[:2])
    with lent.one() as one:
        with lent.one() as other:
            try:
                with lent.one():
                    expect("a third build at once in two directories is refused", False)
            except queue.Empty:
                expect("a third build at once in two directories is refused", True)
        with lent.one() as returned:
            expect("a directory is lent to one build at a time, and to the next one once it is given back",
                   {one, other} == set(places[:2]) and returned == other)

    def make(item: int, _place: pathlib.Path) -> int:
        if item == 1:
            raise Refusal("the second")
        return item * 10

    with side_by_side([0, 1, 2], lent, make, wz_jobs.SerialPool()) as runs:
        expect("each item is read by its own name, and one that is refused keeps no other from being made",
               (runs[0].result(), str(runs[1].exception()), runs[2].result()) == (0, "the second", 20))
    with lent.one(), lent.one():
        expect("a build that is refused gives its directory back", True)
    with tempfile.TemporaryDirectory() as tmp:
        tree = pathlib.Path(tmp) / "tree"
        for name in ("crates/a/src/lib.rs", "crates/a/docs/x.md", "deploy/d.toml", "docs/d.md", "target/o", "built/o"):
            (tree / name).parent.mkdir(parents=True, exist_ok=True)
            (tree / name).write_text(name, encoding="utf-8")
        first = sources_digest(tree, tree / "built")
        for name in ("docs/d.md", "target/o", "built/o"):
            (tree / name).write_text("moved", encoding="utf-8")
        unmoved = sources_digest(tree, tree / "built")
        moves = []
        for name in ("crates/a/src/lib.rs", "crates/a/docs/x.md", "deploy/d.toml"):
            (tree / name).write_text("moved", encoding="utf-8")
            moves.append(sources_digest(tree, tree / "built"))
        (tree / "deploy" / "d.toml").rename(tree / "deploy" / "e.toml")
        moves.append(sources_digest(tree, tree / "built"))
        expect("a tree's digest moves with each file a build may read and with its name, and with none of the "
               "documents or the products", unmoved == first and len({first, *moves}) == 5)
        wide = whole_path(pathlib.PureWindowsPath("C:\\r\\0"), windows=True)
        expect("a long path is opened on Windows by the name that has no limit, and its place in the tree is the same",
               (str(wide), (wide / "a" / "b").relative_to(wide).as_posix()) == ("\\\\?\\C:\\r\\0", "a/b")
               and whole_path(tree, windows=False) == tree)
        # The links as git checks them out, one to a directory and one to a file.
        led = {}
        for at, (name, to) in enumerate((("dir", "src"), ("dir", "docs"), ("dir", "gone"),
                                         ("file", "docs/x.md"), ("file", "../../docs/d.md"))):
            link = tree / "crates" / "a" / name
            link.unlink(missing_ok=True)
            link.symlink_to(to, target_is_directory=name == "dir")
            led[at] = sources_digest(tree, tree / "built")
        (tree / "docs" / "d.md").write_text("moved again", encoding="utf-8")
        led["read"] = sources_digest(tree, tree / "built")
        # Red when a link to a directory is opened as a file, or passed over where the walk lists it apart.
        expect("a tree's digest moves with where a link to a directory, to a file and to nothing leads, and with "
               "the file one leads to", len({moves[-1], *led.values()}) == 7)

        base = {"sources": "s", "command": ["cargo", "a"], "place": pathlib.Path("/t"),
                "env": {"WZ_POLICY_X": "on", "PATH": "/bin"}, "toolchain": "r"}
        same = [{**base, "env": {**base["env"], **more}} for more in (
            {"PATH": "/other"}, {"WZ_BUILD_SOURCE": "c"}, {"WZ_JOBS": "3"}, {"CARGO_BUILD_JOBS": "3"})]
        others = [{**base, **more} for more in (
            {"sources": "t"}, {"command": ["cargo", "b"]}, {"place": pathlib.Path("/u")}, {"toolchain": "q"},
            {"env": {**base["env"], "WZ_POLICY_X": "off"}}, {"env": {**base["env"], "RUSTFLAGS": "-C x"}},
            {"env": {**base["env"], "VCToolsVersion": "14"}})]
        key = library_key(**base)
        expect("a library is of the sources, the command, the place, the toolchain and the settings that reach the "
               "code, and of nothing that only says how the run is made",
               {library_key(**words) for words in same} == {key}
               and len({key, *(library_key(**words) for words in others)}) == 1 + len(others))

        made = pathlib.Path(tmp) / "made"
        made.mkdir()
        (made / f"{LIBRARY}.dll").write_bytes(b"dll" * 100)
        (made / f"{LIBRARY}.pdb").write_bytes(b"pdb" * 100)
        store = LibraryCache(pathlib.Path(tmp) / "store", 1 << 20)
        before = store.take(key, pathlib.Path(tmp) / "again")
        store.keep(key, made)
        again = pathlib.Path(tmp) / "again"
        expect("a library kept by its key is given back byte for byte, and none of another key",
               not before and store.take(key, again)
               and [(again / f"{LIBRARY}{end}").read_bytes() for end in (".dll", ".pdb")] == [b"dll" * 100, b"pdb" * 100]
               and not store.take("0" * 64, again)
               and [path.name for path in store.root.iterdir()] == [f"{key}.zip"])
        whole = (store.root / f"{key}.zip").read_bytes()
        taken = []
        # The second: the library's own bytes, right after the header zip writes before them.
        stored = 30 + len(f"{LIBRARY}.dll")
        for damaged in (whole[:-30], whole[:stored] + b"\0" * 4 + whole[stored + 4:], b""):
            (store.root / f"{key}.zip").write_bytes(damaged)
            taken.append(store.take(key, again))
        expect(f"one that is not read back whole is none ({taken})", taken == [False] * 3)
        small = LibraryCache(pathlib.Path(tmp) / "small", 2 * len(whole))
        for at, name in enumerate(("a", "b")):
            small.keep(name, made)
            os.utime(small.root / f"{name}.zip", (1000 + at, 1000 + at))
        small.take("a", again)
        small.keep("c", made)
        expect("past its limit the cache lets go of the library used longest ago, which a reading moves",
               sorted(path.name for path in small.root.iterdir()) == ["a.zip", "c.zip"])
        blocked = pathlib.Path(tmp) / "file"
        blocked.write_text("", encoding="utf-8")
        LibraryCache(blocked / "store", 1).keep(key, made)
        expect("a cache that cannot be written keeps nothing and ends no run", True)
    expect("the cache is in the user's, where XDG_CACHE_HOME says when it names a place",
           library_cache_root({}, pathlib.Path("/h")) == pathlib.Path("/h/.cache") / LIBRARY_CACHE
           and library_cache_root({"XDG_CACHE_HOME": "x"}, pathlib.Path("/h")) == pathlib.Path("/h/.cache") / LIBRARY_CACHE
           and library_cache_root({"XDG_CACHE_HOME": "/x"}, pathlib.Path("/h")) == pathlib.Path("/x") / LIBRARY_CACHE)
    expect("each library is kept under a directory of its own, the like-for-like profile and the "
           "features over it",
           len({kept_library_dir(library) for library in libraries}) == len(libraries)
           and kept_library_dir(()) == LIKE_PROFILE
           and kept_library_dir(("switch-doors", "keyexpr-on-links"))
           == f"{LIKE_PROFILE}+switch-doors+keyexpr-on-links")
    expect("a red row of a feature is read from its base's kept DLL and then its own library's, both "
           "under the row's id, and the twin's from its one library",
           explain_lines("c", LIKE_PROFILE, f"{LIKE_PROFILE}+x") == [
               f"python3 scripts/lib/size_ledger_gate.py --explain --dll {SIZE_LIBRARIES}/"
               f"{LIKE_PROFILE}/{LIBRARY}.dll c",
               f"python3 scripts/lib/size_ledger_gate.py --explain --dll {SIZE_LIBRARIES}/"
               f"{LIKE_PROFILE}+x/{LIBRARY}.dll c"]
           and explain_lines("t", LIKE_PROFILE, LIKE_PROFILE) == [
               f"python3 scripts/lib/size_ledger_gate.py --explain --dll {SIZE_LIBRARIES}/"
               f"{LIKE_PROFILE}/{LIBRARY}.dll t"])
    expect("the twin's library is kept whatever its rows read, beside each library a red row reads, "
           "and no other",
           kept_after(set()) == {LIKE_PROFILE}
           and kept_after({kept_library_dir(("x",))}) == {LIKE_PROFILE, f"{LIKE_PROFILE}+x"})
    looped = {**caps, "switch-doors": {"implies": ["keyexpr-on-links"]}}
    expect("a feature that what it implies implies again is a finding, as is a host not held apart",
           len(base_findings(case_bases(looped, {}))) == 2
           and ride_findings(rides) == []
           and len(ride_findings({"proto-text": ["message-payload", "gossip"]})) == 1)
    release = like + list(HELD_APART)
    without_door = [f for f in release if f != RELEASE_DOORS[0]]
    expect("a build of the like-for-like library and exactly the features with rows is no "
           "finding", door_findings(release, like, {}) == []
           and door_findings(list(reversed(release)), like, {}) == [])
    expect("a feature a held-apart provider brings is carried by that provider's row, and one whose "
           "provider is not held apart is a finding",
           door_findings(release + ["link-x"], like, {"link-x": [RELEASE_DOORS[0]]}) == []
           and len(door_findings(release + ["link-x"], like, {"link-x": ["gossip"]})) == 1)
    expect("what a carried feature provides is carried down the chain, and a chain that reaches no "
           "held-apart provider is a finding for each of its features",
           door_findings(release + ["link-x", "code-x"], like,
                         {"link-x": [RELEASE_DOORS[0]], "code-x": ["link-x"]}) == []
           and len(door_findings(release + ["link-x", "code-x"], like,
                                 {"link-x": ["gossip"], "code-x": ["link-x"]})) == 2)
    # A behaviour of a test's own, held apart beside the package's, whose rows the package lacks.
    behaviours = RELEASE_BEHAVIOURS + ("behaviour-x",)
    for features, base, word, held in ((release + ["gossip"], like, "gossip", RELEASE_BEHAVIOURS),
                                       (release, like, behaviours[-1], behaviours),
                                       (without_door, like, RELEASE_DOORS[0], RELEASE_BEHAVIOURS),
                                       (release, like + ["raweth-transport"], "raweth-transport",
                                        RELEASE_BEHAVIOURS)):
        found = door_findings(features, base, {}, held)
        expect(f"a feature with no rows, rows of no feature and a like-for-like feature the package "
               f"has not are each one finding naming it ({word}: {found})",
               len(found) == 1 and word in found[0])
    expect("a door with rows the package lacks is told to leave RELEASE_DOORS, a behaviour "
           "RELEASE_BEHAVIOURS",
           "RELEASE_BEHAVIOURS" in door_findings(release, like, {}, behaviours)[0]
           and "RELEASE_DOORS" in door_findings(without_door, like, {})[0])
    if wz_config.kconfiglib_module() is not None:
        twin_decl = wz_config.load_decl()
        twin_table = wz_config.manifest_features(wz_config.MANIFESTS["pico"])
        twin = library_features(resolve_profile(twin_decl, LIKE_PROFILE)["features"], twin_table)
        # Each layout arm is its base profile and its one layout switch: the features differ by
        # that switch and what it implies alone, the policies not at all, and the limits only where
        # a value switch of zenoh-pico's is anchored, whose numbers its reference is built at, or
        # where a limit is derived from those alone (`[limit.derived]`), whose number the resolver
        # computes from them and no profile states, or takes one of their numbers as its default
        # (`default_from`), which it follows where no profile states it.
        symbols = {lim["id"]: lim["kconfig"] for lim in twin_decl["limits"]}
        value_ids = {lid for _, lid in wz_config.limit_rows(twin_decl)}
        value_ids |= {lim["id"] for lim in twin_decl["limits"]
                      if "derived" in lim and set(wz_config.derivation_sources(lim)) <= value_ids}
        value_ids |= {lim["id"] for lim in twin_decl["limits"] if lim.get("default_from") in value_ids}
        value_symbols = {symbols[lid] for lid in value_ids}
        # The file of the session profiles a build declares goes with its numbers: a profile
        # that opens a session at a bound past the defaults is declared where the bound is.
        numbers = value_symbols | {wz_config.SESSION_PROFILES_SYMBOL}

        def unexplained(env: dict[str, str], base_env: dict[str, str]) -> list[str]:
            """What two environments state apart beyond the numbers of zenoh-pico's value switches."""
            return sorted({key for key in set(env) | set(base_env) if env.get(key) != base_env.get(key)}
                          - numbers)

        arm_values = {}
        arm_envs = {}
        for arm, (base_profile, switch) in LAYOUT_ARMS.items():
            arm_plan, base_plan = resolve_profile(twin_decl, arm), resolve_profile(twin_decl, base_profile)
            arm_envs[arm] = (arm_plan["env"], base_plan["env"])
            added = set(arm_plan["features"]) - set(base_plan["features"])
            arm_values[arm] = wz_config.pico_reference_values(
                twin_decl, {lid: int(arm_plan["env"][symbols[lid]]) for lid in value_ids
                            if symbols[lid] in arm_plan["env"]})
            left = unexplained(arm_plan["env"], base_plan["env"])
            expect(f"{arm} is {base_profile} and {switch}, and nothing else but the numbers of zenoh-pico's "
                   f"value switches ({left} differ otherwise)",
                   switch in added
                   and added <= wz_config.closure(twin_decl["caps"], {switch})
                   and set(base_plan["features"]) <= set(arm_plan["features"])
                   and not left)
        arm_env, base_env = arm_envs["host-peer-admin"]
        found = unexplained({**arm_env, "WZ_LIMIT_HELD_SAMPLES": "800"}, base_env)
        expect(f"a limit no value switch of zenoh-pico's anchors, stated by an arm alone, is named ({found})",
               found == ["WZ_LIMIT_HELD_SAMPLES"])
        # The package may hold more than its twin of a limit a session opens under: what it
        # declares past the number a session opens at is its capacity, and the zenoh-pico each is
        # compared with is built at what their sessions open at.
        expect("the package and its twin ask zenoh-pico for its value switches at the same numbers, so "
               "the zenoh-pico each is compared with is one build",
               arm_values[LIKE_PROFILE] == arm_values[wz_config.PACKAGE_PICO_PROFILE.stem])
        twin_env = resolve_profile(twin_decl, LIKE_PROFILE)["env"]
        expect("the twin holds no more of a batch than the number its sessions open at, so it holds what "
               "the zenoh-pico it is compared with holds",
               all(int(twin_env.get(lim["kconfig"], lim["default"])) <= wz_config.limit_opening(lim, lim["default"])
                   for lim in twin_decl["limits"] if lim["id"] in value_ids and "opening" in lim))
        expect("the package and its twin are layout arms of the base pair",
               {LIKE_PROFILE, wz_config.PACKAGE_PICO_PROFILE.stem} <= set(LAYOUT_ARMS))
        # Each single-threaded arm is its multi-threaded profile with the threading switch off and
        # what implies it left out: its features that profile's without them and with what the
        # declaration turns on in a build without each, its limits and policies the same but for those of
        # a capability left out, so the line of one changed alone is a finding.
        for arm, multi_profile in THREAD_ARMS.items():
            arm_plan, multi_plan = resolve_profile(twin_decl, arm), resolve_profile(twin_decl, multi_profile)
            of_the_arm = {feature for feature in multi_plan["features"] if feature in twin_decl["caps"]
                          and (feature in THREAD_ARM_DOORS
                               or THREAD_SWITCH in wz_config.closure(twin_decl["caps"], {feature}))}
            turned_on = {feature for off in of_the_arm
                         for feature in twin_decl["caps"][off].get("off_features", {}).get("pico", [])}
            differ = set(arm_plan["features"]) ^ ((set(multi_plan["features"]) - of_the_arm) | turned_on)
            # A policy of a capability the arm leaves out has no value in it to state.
            unheld = {pol["kconfig"] for pol in twin_decl["policies"] if pol.get("capability") in of_the_arm}
            multi_env = {name: value for name, value in multi_plan["env"].items() if name not in unheld}
            expect(f"{arm} is {multi_profile} without {THREAD_SWITCH}, what implies it and "
                   f"{sorted(THREAD_ARM_DOORS)}, with what the declaration turns on without them "
                   f"({sorted(turned_on)}), and nothing else "
                   f"({sorted(differ)} differ, the environment {'the same' if arm_plan['env'] == multi_env else 'not'})",
                   THREAD_SWITCH in multi_plan["features"] and THREAD_SWITCH not in arm_plan["features"]
                   and not differ and arm_plan["env"] == multi_env)
        release_mt, release_st = (resolve_profile(twin_decl, profile)["features"] for profile in RELEASE_PROFILES)
        expect("the package's single-threaded library is the all-doors library's arm, its twin the twin's arm, "
               "and it leaves out the door that keeps a session on the thread that opened it, not the step of one",
               THREAD_ARMS[RELEASE_PROFILES[1]] == RELEASE_PROFILES[0]
               and THREAD_ARMS.get(f"{LIKE_PROFILE}-st") == LIKE_PROFILE
               and THREAD_ARM_DOORS <= set(release_mt)
               and not (THREAD_ARM_DOORS | {THREAD_SWITCH}) & set(release_st)
               and "session-step" in set(release_mt) & set(release_st))
        release_plan = resolve_profile(twin_decl, wz_config.PACKAGE_PICO_PROFILE.stem)
        release_features = library_features(release_plan["features"], twin_table)
        # The config.h each width's package carries is rendered for that width's platform: a switch
        # zenoh-pico's Windows port has not is 0 in it (at 1 a program compiles the port's absent
        # plane: the TLS stream's Mbed TLS includes), and the package's tls/ link, wz's own plane
        # on Windows, is stated by its own macro and read back.
        for arch in ARCHES:
            shipped_header = package_header(twin_decl, release_features, release_plan["env"], arch)
            expect(f"the {arch} package's config.h is ASCII, which cl reads alike in every code page",
                   shipped_header.isascii())
            off = wz_config.absent_switches(
                twin_decl, wz_config.platform_of_triple(twin_decl, ARCHES[arch][0]))
            expect(f"the {arch} package's config.h states 0 each switch zenoh-pico's Windows port has "
                   "not, the tls/ link's among them, and the package's tls/ link by its own macro",
                   "Z_FEATURE_LINK_TLS" in off
                   and all(f"#define {switch} 0\n" in shipped_header for switch in off)
                   and wz_config.wz_feature_states(shipped_header).get("ZEXT_FEATURE_LINK_TLS") == 1
                   and "link-tls" in wz_config.read_config(twin_decl, shipped_header))
        expect("the twin's profile carries none of the features held apart, and the package "
               "profile is the twin and exactly them",
               not set(twin) & set(HELD_APART)
               and door_findings(release_features, twin, provided(twin_decl)) == []
               and {"peer", "advanced", "unstable-api", "connectivity"} <= set(twin))
        # The split form's additional library links the session core for itself, carrying what its
        # own features reach: its environment is its own (`ext_environment`), and the library's, written
        # for the capabilities the library carries, is refused by its build where it states a policy
        # whose code that build has not (a TLS one, as the package carries). Red if the additional
        # library is built in the library's environment.
        ext_declared = set(wz_config.manifest_features(CRATES / EXT_CRATE / "Cargo.toml")) - {"default"}
        split_ok, library_refused = True, False
        for path in sorted(wz_config.PROFILES.glob("*.conf")):
            if wz_config.BASE_ABI[wz_config.preset_header(path.read_text(encoding="utf-8"))["base"]] != "pico":
                continue
            kconf = wz_config.resolve([path])
            plan = resolve_profile(twin_decl, path.stem)
            carries = wz_config.linked_session_core(EXT_CRATE, ext_features(plan["features"], ext_declared))
            split_ok &= wz_config.linked_route_findings(twin_decl, kconf, carries, plan["ext_env"]) == []
            library_refused |= bool(wz_config.linked_route_findings(twin_decl, kconf, carries, plan["env"]))
        expect("the split form's additional library is built, for every profile of the pico ABI, in an "
               "environment its build takes and that runs each policy it carries at the profile's value, "
               "which the library's own environment is not",
               split_ok and library_refused)
        shipped = case_bases(twin_decl["caps"], riders(twin_decl))
        expect("each feature held apart that rides on others is read over hosts held apart too, no "
               "feature is read over a base that holds it, and a door that implies switch-doors is "
               "read over it",
               ride_findings(riders(twin_decl)) == [] and base_findings(shipped) == []
               and shipped["link-set-reads"] == [("switch-doors",)]
               and len(shipped["proto-text"]) == 2)
    two = render_notices("p", "x86_64-pc-windows-msvc", [], [],
                         {"release": "rustc 1.0.0", "dir": "licenses/rust-std-1.0.0",
                          "notice": "COPYRIGHT-library.html"},
                         {"version": "1.0", "commit": "abc", "dir": "licenses/zenoh-pico"}, licensing,
                         FORMS["split"], (CRATE, EXT_CRATE))
    one = render_notices("p", "x86_64-pc-windows-msvc", [], [],
                         {"release": "rustc 1.0.0", "dir": "licenses/rust-std-1.0.0",
                          "notice": "COPYRIGHT-library.html"},
                         {"version": "1.0", "commit": "abc", "dir": "licenses/zenoh-pico"}, licensing,
                         named=abi_named(1))
    expect("the one library's notices name its DLL as packaged, with the ABI major",
           "The library of this package (`release/bin/wz_capi_pico-1.dll`) is" in one)
    expect("the split package's notices name both libraries and both graphs",
           "The libraries of this package (`release/bin/wz_capi_pico.dll`" in two
           and "`release/bin/zext_pico.dll`" in two
           and f"`{CRATE}` and `{EXT_CRATE}` built with" in two)
    with tempfile.TemporaryDirectory() as tmp:
        commit = "0123456789abcdef0123456789abcdef01234567"

        def release_dir(rows: list[tuple[str, str, dict]]) -> pathlib.Path:
            """A directory of packages as `release.yml` downloads them: (width, form, what differs).
            Each package's build statement, config.h and DLLs state the threading arm of its profile,
            or the one `arm_multi` names, and its DLLs export `exports_multi`'s arm's door. Its
            manifest names its statement by the digest `statement_digest` gives, the statement's own
            unless given, and none when it is None, as `--build` lays a package out. Its DLLs are
            named after the first of its libraries, or after `dll_library` when given."""
            out = pathlib.Path(tempfile.mkdtemp(dir=tmp))
            for arch, form, differs in rows:
                built = {"commit": differs.get("commit", commit), "tree_clean": differs.get("clean", True)}
                version = differs.get("version", "0.1.0")
                stdlib = differs.get("stdlib", STDLIBS[0])
                preset = differs.get("preset")
                profile = differs.get("profile", RELEASE_PROFILES[0])
                word = profile if preset is None else preset_word(preset)
                libraries = differs.get("libraries") or list(FORMS[form])
                name = differs.get("name") or package_name(version, word, arch, built["commit"], form, libraries[0])
                multi = differs.get("arm_multi", profile not in THREAD_ARMS)
                stage = pathlib.Path(tempfile.mkdtemp(dir=tmp)) / name
                (stage / "include" / "zenoh-pico").mkdir(parents=True)
                (stage / "README.md").write_text("r\n", encoding="utf-8")
                (stage / "include" / "zenoh-pico" / "config.h").write_text(
                    f"#define {THREAD_MACRO} {int(multi)}\n", encoding="utf-8")
                features = ["query", "os-host", *([THREAD_SWITCH] if multi else [])]
                statement = built_statement(features)
                (stage / STATEMENT).write_text(render_json(statement), encoding="utf-8", newline="\n")
                major = differs.get("major", 1) if form == "single" else None
                product = differs.get("product_version")
                named = (product_version(product) if product else abi_named(major)) if major is not None else None
                for where, _ in NOSTD_BUILDS:
                    dll = stage / shipped_dll(where, differs.get("dll_library", libraries[0]), named)
                    dll.parent.mkdir(parents=True)
                    dll.write_bytes(with_section(pe_with_tables([], [THREAD_EXPORTS[differs.get("exports_multi", multi)]]),
                                                 differs.get("dll_section", b".text")))
                named = differs.get("statement_digest", statement["digest"])
                manifest = {"format": FORMAT, "format_version": FORMAT_VERSION, "name": name, "version": version,
                            "input_digest": "sha256:" + "1" * 64,
                            **({"product_version": product} if product else {}),
                            "profile": profile if preset is None else None, "preset": preset,
                            "target": ARCHES[arch][0], "form": form, "stdlib": stdlib,
                            "built_from": built, "files": file_rows(stage),
                            "core": {"abi_revision": 1, "abi_major": major, "commit": built["commit"]},
                            "licence": {"files": [], "notice_name": "n", "spdx_id": "MIT", "copyright": "c"},
                            "features": features,
                            "layout": {"by": differs.get("layout", "plan")},
                            **({"statement_digest": named} if named is not None else {}),
                            **({"libraries": libraries} if "libraries" in differs else {}),
                            **({"toolchain": differs["toolchain"]} if "toolchain" in differs else {})}
                (stage / MANIFEST).write_text(render_json(manifest), encoding="utf-8", newline="\n")
                archive = out / f"{name}.zip"
                write_zip(stage, archive, 1700000000)
                (out / f"{name}.zip.sha256").write_text(sha256_line(archive), encoding="ascii", newline="\n")
            return out

        lacking = pathlib.Path(tempfile.mkdtemp(dir=tmp)) / "lacking"
        lacking.mkdir()
        (lacking / MANIFEST).write_text(render_json({"format": FORMAT, "format_version": FORMAT_VERSION,
                                                     "input_digest": "sha256:" + "2" * 64,
                                                     "form": "single", "core": {"abi_major": 1},
                                                     "files": []}), encoding="utf-8")
        expect("a package with no statement, config.h or DLL to read its threading arm from is a finding "
               "for each, after its files are held to its manifest",
               verify_findings(lacking) == []
               and package_findings(lacking)
               == [f"no {rel}, from which its threading arm is read"
                   for rel in (STATEMENT, "include/zenoh-pico/config.h",
                               *(shipped_dll(where, LIBRARY, abi_named(1)) for where, _ in NOSTD_BUILDS))])
        shipped_files = ["release/bin/l-1.dll", "release/lib/l.lib", "include/zext.h", "manifest.json"]
        expect("a package of the one build a package carries has no library of another",
               unshipped_library_findings(shipped_files, ("l",), abi_named(1)) == []
               and unshipped_library_findings(["release/bin/l.dll", "release/bin/x.dll", "release/lib/l.lib",
                                               "release/lib/x.lib"], ("l", "x"), None) == [])
        unshipped = unshipped_library_findings(
            shipped_files + ["debug/bin/l-1.dll", "debug/lib/l.lib", "release/bin/l.dll", "release/bin/other.DLL"],
            ("l",), abi_named(1))
        expect(f"a debug build's DLL and import library, a DLL under another name than the major's and "
               f"another library are each a finding ({unshipped})",
               [finding.split(":")[0] for finding in unshipped]
               == ["debug/bin/l-1.dll", "debug/lib/l.lib", "release/bin/l.dll", "release/bin/other.DLL"]
               and all("no build a package carries (release)" in finding for finding in unshipped))

        def release_in_major(directory: pathlib.Path, at: str, tag: str) -> tuple[list[str], str]:
            return release_findings(directory, at, tag, released=(1,))

        every = [(arch, form, {"profile": profile})
                 for profile in RELEASE_PROFILES for arch in ARCHES for form in RELEASE_FORMS]
        expect("a tag's set is the one library without `std` alone, in each threading arm, one package per "
               "width and arm",
               RELEASE_STDLIBS == ("nostd",)
               and every == [(arch, "single", {"profile": profile})
                             for profile in RELEASE_PROFILES for arch in ARCHES]
               and RELEASE_PROFILES[0] == wz_config.PACKAGE_PICO_PROFILE.stem
               and [THREAD_ARMS.get(profile) for profile in RELEASE_PROFILES] == [None, RELEASE_PROFILES[0]])
        good = release_dir(every)
        findings, sums = release_in_major(good, commit, "v0.1.0")
        expect(f"one package of every arm, width and package form, of the tag's commit, is a whole set "
               f"({findings})",
               findings == [])
        expect("the sums are every zip's own .zip.sha256 line, in name order",
               sums == "".join(p.read_text(encoding="ascii") for p in sorted(good.glob("*.zip.sha256")))
               and len(sums.splitlines()) == len(every))
        expect("a tag with a suffix names the version", release_in_major(good, commit, "v0.1.0-rc1")[0] == [])
        versioned_release = release_dir([(arch, form, {**differs, "product_version": "0.1.0"})
                                         for arch, form, differs in every])
        findings, _ = release_in_major(versioned_release, commit, "v0.1.0")
        expect(f"a set whose DLLs are named by the product version is a whole set, held to the ABI major "
               f"its manifests state apart ({findings})",
               findings == [] and all(any(name.endswith(f"/release/bin/{LIBRARY}-0_1.dll")
                                          for name in zipfile.ZipFile(archive).namelist())
                                      for archive in versioned_release.glob("*.zip")))
        findings, _ = release_in_major(release_dir([(arch, form, {**differs, "product_version": "0.2.0"})
                                                    for arch, form, differs in every]), commit, "v0.1.0")
        expect(f"a package whose product version is not its version is a finding ({findings[:1]})",
               sum("names its DLL by the product version 0.2.0, and its version is '0.1.0'" in finding
                   for finding in findings) == len(every))
        expect("`--release` runs no judgement of its own beside its files, its build and its arm",
               RELEASE_JUDGEMENTS == ())
        unrecorded, _ = release_findings(good, commit, "v0.1.0", released=())
        expect("a package of a major the tag's commit does not record is a finding, "
               "one for each package",
               len(unrecorded) == len(every)
               and all("ABI major 1, which the tag's commit does not record" in f
                       for f in unrecorded))
        expect("the packages of the two arms of a width are told apart by their names",
               len({p.name for p in good.glob("*.zip")}) == len(every)
               and sum(f"-{RELEASE_PROFILES[1]}-windows-" in p.name for p in good.glob("*.zip")) == len(ARCHES))
        renamed_release = release_dir([(arch, "single", {"libraries": ["pinned_pico"], "profile": profile})
                                       for profile in RELEASE_PROFILES for arch in ARCHES])
        findings, _ = release_in_major(renamed_release, commit, "v0.1.0")
        expect(f"a set of another library, each package named after it, is a whole set ({findings})",
               findings == [] and all(p.name.startswith("pinned-pico-0.1.0-host-peer-ext-admin")
                                      for p in renamed_release.glob("*.zip")))
        findings, _ = release_in_major(release_dir(
            [(arch, "single", {"libraries": ["pinned_pico"], "profile": profile,
                               "name": package_name("0.1.0", profile, arch, commit, library="other_pico")})
             for profile in RELEASE_PROFILES for arch in ARCHES]), commit, "v0.1.0")
        expect("packages of another library under a third library's name are each a finding, in their "
               f"manifest's name, their directory and their zip ({findings})",
               len(findings) == 3 * len(every)
               and all(": its manifest makes it pinned-pico-0.1.0-host-peer-ext-admin" in f for f in findings))
        # The default library's name holds the core's, which refuses the package before its name is
        # held to its manifest's.
        findings, _ = release_in_major(release_dir(
            [(arch, "single", {"libraries": ["pinned_pico"], "profile": profile,
                               "name": package_name("0.1.0", profile, arch, commit)})
             for profile in RELEASE_PROFILES for arch in ARCHES]), commit, "v0.1.0")
        refused = [f for f in findings if not f.startswith("no package of ")]
        expect("packages of another library under the default library's name each hold a name of the "
               f"core in their name, which keeps each out of its place in the set ({findings})",
               sum(": the package's name: " in f for f in refused) == len(every)
               and all(shipped_names.CORE_NAME_KIND in f for f in refused)
               and len(findings) == len(refused) + 1)
        expect("a tag of another version is a finding",
               release_in_major(good, commit, "v0.2.0")[0]
               == ["the tag `v0.2.0` does not name version 0.1.0 (v0.1.0 or v0.1.0-<suffix>)"])
        expect("a tag that runs on past the version is a finding", len(release_in_major(good, commit, "v0.1.00")[0]) == 1)
        last_arch, last_form, last = every[-1]
        # Beside every arm's good package, under a name of its own: a package refused on its manifest
        # is no package of its arm, so taking an arm's only package would add that arm's absence.
        no_major = package_name("0.1.0", last["profile"], last_arch, commit) + "-no-major"
        findings, _ = release_in_major(release_dir(every + [(last_arch, last_form,
                                                             {**last, "major": None, "name": no_major})]),
                                       commit, "v0.1.0")
        expect(f"a package of the one library whose manifest states no ABI major is a finding ({findings})",
               findings == [f"{no_major}.zip: the manifest states no ABI major of its library (None)"])
        of_another = toolchain_record("rustc 1.0.0", "1.0.0", "1.1.0")
        findings, _ = release_in_major(release_dir([(arch, form, {**differs, "toolchain": of_another})
                                                    for arch, form, differs in every]), commit, "v0.1.0")
        judged = [f for f in findings if "built with rustc 1.0.0" in f]
        expect(f"packages built with another compiler than the pinned one are each refused of a set ({judged[:1]})",
               len(judged) == len(every) and all(f.endswith("made for judging, and no tag carries it") for f in judged))
        findings, _ = release_in_major(release_dir(
            [(arch, form, {**differs, "toolchain": toolchain_record("rustc 1.1.0", asked, "1.1.0")})
             for (arch, form, differs), asked in zip(every, [None, "1.1.0"] * len(every))]), commit, "v0.1.0")
        expect(f"and built with the pinned one, named or not, they are a whole set ({findings})", findings == [])
        findings, _ = release_in_major(release_dir([(arch, form, {**differs, "layout": "first-link"})
                                                    for arch, form, differs in every]), commit, "v0.1.0")
        unlaid = [f for f in findings if "is not laid out by the plan of its build (first-link)" in f]
        expect(f"packages laid out by no plan are each refused of a set ({unlaid[:1]})",
               len(unlaid) == len(findings) == len(every))
        other = "f" * 40
        findings, _ = release_in_major(good, other, "v0.1.0")
        expect("packages of another commit are each a finding",
               sum(f.endswith(f"the tag is of {other}") for f in findings) == len(every))
        findings, _ = release_in_major(release_dir(every[:-1]), commit, "v0.1.0")
        expect("an arm, width and form with no package is named",
               findings == [f"no package of {last['profile']} {last_arch} {last_form}"])
        findings, _ = release_in_major(release_dir(every[:-1] + [(last_arch, last_form, {**last, "clean": False})]),
                                       commit, "v0.1.0")
        expect("a package built from a tree with changes is a finding",
               len(findings) == 1 and findings[0].endswith("built from a tree with changes not committed"))
        findings, _ = release_in_major(release_dir(every[:-1] + [(last_arch, last_form, {**last, "version": "0.2.0"})]),
                                       commit, "v0.1.0")
        expect("packages of two versions are a finding, and the tag misses one of them",
               "the packages are of versions 0.1.0, 0.2.0, not one" in findings
               and any(f.startswith("the tag `v0.1.0` does not name version 0.2.0") for f in findings))
        for differs, word in (({"exports_multi": True}, "exports zp_start_read_task"),
                              ({"arm_multi": True, "exports_multi": False}, "does not export zp_start_read_task"),
                              ({"arm_multi": True}, "its build statement states the multi-threaded arm")):
            findings, _ = release_in_major(release_dir(every[:-1] + [(last_arch, last_form, {**last, **differs})]),
                                           commit, "v0.1.0")
            expect(f"a package of the single-threaded library whose files say another arm is a finding, and "
                   f"its place in the set is missing ({word}: {findings})",
                   any(word in f for f in findings)
                   and f"no package of {last['profile']} {last_arch} {last_form}" in findings)
        instrumented = release_dir(every[:-1] + [(last_arch, last_form, {**last, "dll_section": b".lprfc"})])
        findings, _ = release_in_major(instrumented, commit, "v0.1.0")
        expect(f"a package whose DLL was built under coverage is a finding, and no package of a set ({findings})",
               any("instrumented" in f and ".lprfc" in f for f in findings)
               and f"no package of {last['profile']} {last_arch} {last_form}" in findings)
        try:
            read_package(next(release_dir([("x64", "single", {"dll_section": b".lprfc"})]).glob("*.zip")))
            expect("a package whose DLL was built under coverage is not weighed", False)
        except Refusal as err:
            expect(f"a package whose DLL was built under coverage is not weighed, saying why ({err})",
                   "instrumented" in str(err) and ".lprfc" in str(err))
        # A package as `--build` lays it out: the manifest names its build statement by digest and
        # does not hold it, and the statement is the package's own file beside it.
        laid_out = next(release_dir([("x64", "single", {})]).glob("*.zip"))
        try:
            read_manifest, read_statement, _ = read_package(laid_out)
            read_facts = size_facts(read_manifest, read_statement, feature_table, switch_rows)
        except Refusal as err:
            read_manifest, read_statement, read_facts = {}, {}, {"refused": str(err)}
        expect(f"--size-plan reads a package's build statement from its {STATEMENT}, the one its manifest "
               f"names by digest, and derives the package's reference from it ({read_facts})",
               "statement" not in read_manifest
               and read_statement.get("digest") == read_manifest.get("statement_digest")
               and read_facts == size_facts({"target": ARCHES["x64"][0], "stdlib": "nostd", "form": "single",
                                             "features": ["query", "os-host", THREAD_SWITCH]},
                                            at_defaults, feature_table, switch_rows))
        # A package of another library's name, as a pinning repository's build lays it out: the plan
        # and the judge read the package DLL the manifest's `libraries` names, and the case from the
        # package's build, so it is planned and held to the row wz's own package of its width is.
        pinned_dll = shipped_dll("release", "pinned_pico", abi_named(1))
        pinned_zip = next(release_dir([("x64", "single", {"libraries": ["pinned_pico"]})]).glob("*.zip"))
        try:
            pinned_manifest, pinned_statement, pinned_image = read_package(pinned_zip)
            pinned_facts = size_facts(pinned_manifest, pinned_statement, feature_table, switch_rows)
            pinned_plan = package_plan(pinned_zip, pinned_manifest, pinned_facts, "0" * 40)
        except Refusal as err:
            pinned_manifest, pinned_image, pinned_facts, pinned_plan = {}, b"", {"refused": str(err)}, {}
        with zipfile.ZipFile(pinned_zip) as archive:
            carried = archive.read(f"{pinned_zip.name[: -len('.zip')]}/{pinned_dll}")
        expect(f"--size-plan reads a package of another library's name: the package DLL its manifest "
               f"names ({pinned_dll}), the case and the reference of wz's own package of the width, and "
               f"a plan the judge takes for it ({pinned_facts})",
               pinned_zip.name.startswith(package_stem("pinned_pico") + "-")
               and manifest_libraries(pinned_manifest) == ("pinned_pico",)
               and pinned_image == carried
               and "refused" not in read_facts and pinned_facts == read_facts
               and pinned_facts.get("case") == "pico-release-windows-x64"
               and plan_mismatch(pinned_plan, pinned_facts) == []
               and pinned_plan.get("package", {}).get("name") == pinned_manifest.get("name"))
        misnamed = next(release_dir([("x64", "single", {"libraries": ["pinned_pico"],
                                                         "dll_library": LIBRARY})]).glob("*.zip"))
        try:
            read_package(misnamed)
            expect("a package whose DLL is not of the library its manifest names is refused", False)
        except Refusal as err:
            expect(f"a package whose DLL is not of the library its manifest names is refused, not read "
                   f"under wz's own name ({err})", f"no {pinned_dll}" in str(err))
        for differs, word in (({"statement_digest": "sha256:" + "0" * 64}, "not of the build the manifest states"),
                              ({"statement_digest": None}, "names no statement_digest")):
            unnamed = next(release_dir([("x64", "single", differs)]).glob("*.zip"))
            try:
                read_package(unnamed)
                expect(f"a package whose statement is not the one its manifest names is refused ({word})", False)
            except Refusal as err:
                expect(f"a package whose statement is not the one its manifest names is refused, saying why "
                       f"({word}: {err})", word in str(err))
        tampered = release_dir(every)
        side = sorted(tampered.glob("*.zip.sha256"))[0]
        side.write_text("0" * 64 + side.read_text(encoding="ascii")[64:], encoding="ascii", newline="\n")
        findings, _ = release_in_major(tampered, commit, "v0.1.0")
        expect("a .zip.sha256 that states another digest is a finding",
               findings == [f"{side.name} does not state the sha256 of {side.name[: -len('.sha256')]}"])
        bare = release_dir(every)
        lone = sorted(bare.glob("*.zip"))[0]
        lone.with_name(lone.name + ".sha256").unlink()
        expect("a zip with no .zip.sha256 is a finding",
               release_in_major(bare, commit, "v0.1.0")[0] == [f"{lone.name}: no {lone.name}.sha256 beside it"])
        stray = release_dir(every)
        (stray / "gone.zip.sha256").write_text("0" * 64 + "  gone.zip\n", encoding="ascii")
        expect("a .zip.sha256 with no zip is a finding",
               release_in_major(stray, commit, "v0.1.0")[0] == ["gone.zip.sha256: no zip of that name beside it"])
        twice = release_dir(every)
        first = sorted(twice.glob("*.zip"))[0]
        copy_name = first.name[: -len(".zip")] + "-copy.zip"
        shutil.copyfile(first, twice / copy_name)
        (twice / f"{copy_name}.sha256").write_text(sha256_line(twice / copy_name), encoding="ascii", newline="\n")
        findings, _ = release_in_major(twice, commit, "v0.1.0")
        expect("a second package of one arm, width and form, under another name, is a finding",
               any(f.startswith(f"{copy_name}: its manifest makes it") for f in findings)
               and any(": a second package of " in f for f in findings))
        for arch, form, differs, word in (
                # A DLL built with `std` was named without the standard library's word, so it lands
                # beside the set's package of its width and form, not over it.
                ("x64", "single", {"stdlib": "std", "name": "wz-capi-pico-0.1.0-p-windows-x64-0123456789"},
                 "`std` is the standard library of no package (nostd)"),
                ("x86", "split", {}, "the split form, which no tag carries (single)"),
                ("x64", "single", {"preset": "zenoh-pico"},
                 "zenoh-pico's preset, a build the performance matrix measures and no tag carries"),
                ("x64", "single", {"profile": "host-peer-ext"},
                 f"the profile host-peer-ext, the library of no tag ({', '.join(RELEASE_PROFILES)})")):
            findings, _ = release_in_major(release_dir(every + [(arch, form, differs)]), commit, "v0.1.0")
            expect(f"a package of {arch} {form} {differs} beside a whole set is a finding ({findings})",
                   len(findings) == 1 and findings[0].endswith(word))
        findings, _ = release_in_major(release_dir([(arch, "split", {"profile": profile})
                                                    for profile in RELEASE_PROFILES for arch in ARCHES]),
                                       commit, "v0.1.0")
        expect("the split packages alone are no set: each is a finding, and every single one is missing",
               sum(f.endswith("the split form, which no tag carries (single)") for f in findings)
               == len(every)
               and "no package of " + ", ".join(f"{profile} {arch} single" for profile in RELEASE_PROFILES
                                               for arch in ARCHES) in findings)
        expect("an empty directory names every arm, width and package form", release_in_major(
            pathlib.Path(tempfile.mkdtemp(dir=tmp)), commit, "v0.1.0")[0]
            == ["no package of " + ", ".join(f"{profile} {arch} {form}" for profile in RELEASE_PROFILES
                                            for arch in ARCHES for form in RELEASE_FORMS)])

    stated = " * what\n * expect-line: a: 1 cycles  \r\n *expect-line: b\nexpect-line: c\n// expect-line: d\n"
    expect("a source states the lines of its comment that say expect-line, trailing space and CR apart",
           expected_lines(stated) == ["a: 1 cycles", "b"])
    expect("a source with no expect-line states nothing", expected_lines("int main(void) { return 0; }\n") == [])
    expect("a stated line is printed only as a whole line, a CR before its end apart",
           missing_lines(["a", "b", "c"], "a\r\nx b\nc") == ["b"])
    expect("nothing stated is nothing missing", missing_lines([], "") == [])
    expect("the example of a stepped session states its cycles and its samples",
           expected_lines((EXAMPLES_DIR / "periodic_step.c").read_text(encoding="utf-8"))
           == ["example-periodic-step: 25 cycles, 25 samples received"])
    expect("the example of a config file is handed its sample by an absolute path beside it",
           stated_files(EXAMPLES_DIR / "config_file.c")
           == [str((EXAMPLES_DIR / "config_file.json5").resolve())])
    expect("an example that states no file is handed none",
           stated_files(EXAMPLES_DIR / "periodic_step.c") == [])

    # The path budget: the model is no shorter than the log the hosted runner could not create, it
    # refuses the target directory that log was under, it holds the package action's target directory
    # to a margin below the limit, and it refuses one character past the limit and no sooner.
    nostd_dirs = [profile_dir(args) for _, args in NOSTD_BUILDS]
    expect(f"a build names the profile directories cargo writes it in ({nostd_dirs})",
           nostd_dirs == [NOSTD_PROFILE] and profile_dir(["--profile", "dev"]) == "debug"
           and profile_dir(["--profile", "release"]) == "release")
    x64 = ARCHES["x64"][0]
    pinned_default = HOSTED_CHECKOUT + r"\examples\pinned-library\target" + "\\" + NOSTD_DIR
    observed = (pinned_default + r"\x86_64-pc-windows-msvc\capi-nostd\build\wz-tls-mbedtls-753c2fd7fdc4e7cb\out"
                r"\build\CMakeFiles\CMakeScratch\TryCompile-sbgkco\cmTC_02df7.dir\Debug\cmTC_02df7.tlog"
                r"\link-cvtres.write.1.tlog")
    modelled = deepest_build_path(pinned_default, x64, nostd_dirs, ["wz-tls-mbedtls"])
    expect(f"the modelled deepest path is no shorter than the log MSBuild could not create under the same "
           f"target directory ({len(str(modelled))} against {len(observed)})",
           modelled is not None and str(modelled).startswith(pinned_default + "\\")
           and len(str(modelled)) >= len(observed) > PATH_LIMIT)
    refused = path_budget_refusal([pinned_default], x64, nostd_dirs, ["wz-tls-mbedtls"])
    expect(f"a pinning repository's own target directory in the hosted checkout is refused, naming the "
           f"directory and CARGO_TARGET_DIR ({refused})",
           refused is not None and pinned_default in refused and "CARGO_TARGET_DIR" in refused)
    expect("a build with no crate that drives CMake has no modelled deepest path and is not refused",
           deepest_build_path(pinned_default, x64, nostd_dirs, []) is None
           and path_budget_refusal([pinned_default], x64, nostd_dirs, []) is None)
    tail = len(str(deepest_build_path("D:\\d", x64, nostd_dirs, ["wz-tls-mbedtls"]))) - len("D:\\d")
    at_limit = "D:\\" + "d" * (PATH_LIMIT - tail - len("D:\\"))
    expect("a target directory whose deepest path is the limit is built, and one a character longer is refused",
           len(str(deepest_build_path(at_limit, x64, nostd_dirs, ["wz-tls-mbedtls"]))) == PATH_LIMIT
           and path_budget_refusal([at_limit], x64, nostd_dirs, ["wz-tls-mbedtls"]) is None
           and path_budget_refusal(["D:\\d" + at_limit[len("D:\\"):]], x64, nostd_dirs,
                                   ["wz-tls-mbedtls"]) is not None)
    expect("the longest of several crates that drive CMake is the one the budget reads",
           path_budget_refusal([at_limit], x64, nostd_dirs, ["wz-tls-mbedtls", "a-longer-cmake-sys"]) is not None)
    cmake_metadata = {"packages": [
        {"name": "a-sys", "version": "1.0.0", "dependencies": [{"name": "cmake", "kind": "build"}]},
        {"name": "b", "version": "1.0.0", "dependencies": [{"name": "cmake", "kind": None}]},
        {"name": "c-sys", "version": "2.0.0", "dependencies": [{"name": "cmake", "kind": "build"}]},
        {"name": "c-sys", "version": "1.0.0", "dependencies": [{"name": "cc", "kind": "build"}]}]}
    expect("a crate of the graph drives CMake by a build dependency on cmake alone, at the version the graph has",
           cmake_builders({("a-sys", "1.0.0"), ("b", "1.0.0"), ("c-sys", "1.0.0")}, cmake_metadata) == ["a-sys"])
    action = PACKAGE_ACTION.read_text(encoding="utf-8")
    exported = re.search(r'^\s*run: echo "CARGO_TARGET_DIR=\$\(cygpath -w "\$RUNNER_TEMP/([^"]+)"\)" '
                         r'>> "\$GITHUB_ENV"$', TOOLCHAIN_ACTION.read_text(encoding="utf-8"), re.M)
    named_at = action.find("uses: ./.github/actions/pico-windows-toolchain")
    builds_at = action.find("python scripts/lib/pico_windows_package.py --build")
    expect("the package action names the job's cargo target directory among its temporary files before it builds",
           exported is not None and 0 <= named_at < builds_at)
    # The workspace's own crates, read by cargo as a build reads them (a target's build
    # dependencies included), and judged by the rule the build's own graph is.
    expect("every reading of a workspace is held to its lock, so a stale lock fails it and is not written",
           members_metadata_command(pathlib.Path("/w/Cargo.toml"))
           == ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked", "--manifest-path",
               str(pathlib.Path("/w/Cargo.toml"))]
           and "--locked" in build_normalization.metadata_command(pathlib.Path("/w/Cargo.toml"), ARCHES["x64"][0]))
    members = json.loads(run(members_metadata_command(ROOT / "Cargo.toml"), CRATES))
    builders = cmake_builders({(p["name"], p["version"]) for p in members["packages"]}, members)
    expect(f"the crates of the workspace whose build scripts drive CMake are found ({builders})",
           "wz-tls-mbedtls" in builders)
    if exported is not None:
        hosted = str(pathlib.PureWindowsPath(HOSTED_RUNNER_TEMP, *exported.group(1).split("/")))
        worst = max((str(deepest_build_path(str(pathlib.PureWindowsPath(hosted, leg)), triple, nostd_dirs, builders))
                     for leg in (NOSTD_DIR, SPLIT_DIR) for triple, _ in ARCHES.values()), key=len)
        expect(f"the deepest path a hosted package build writes, {worst} ({len(worst)} characters), keeps "
               f"{PATH_MARGIN} below Windows' limit of {PATH_LIMIT}", len(worst) <= PATH_LIMIT - PATH_MARGIN)
        beside = CommitTree("0" * 40, pathlib.PureWindowsPath(HOSTED_RUNNER_TEMP, COMMIT_TREE_PREFIX + "x" * 8))
        worst = max((str(deepest_build_path(str(pathlib.PureWindowsPath(beside.env["CARGO_TARGET_DIR"], NOSTD_DIR)),
                                            triple, nostd_dirs, builders)) for triple, _ in ARCHES.values()), key=len)
        expect(f"the deepest path a hosted build of an earlier commit writes, {worst} ({len(worst)} characters), is "
               f"within that limit", len(worst) <= PATH_LIMIT)

    notes_scratch.cleanup()
    for failure in failures:
        print(f"  pico_windows_package selftest FAIL: {failure}", file=sys.stderr)
    if failures:
        return 1
    print("  pico_windows_package selftest: OK")
    return 0


def main(argv: list[str]) -> int:
    try:
        if len(argv) == 2 and argv[1] == "--selftest":
            return selftest()
        if len(argv) >= 5 and argv[1] == "--build" and argv[3] in BUILD_OPTIONS:
            # What the options name is read for every package of the run, and each package's build
            # reads the rest under a log of its own (`build`).
            with build_inputs.ReadLog() as given:
                options, added = with_selection(argv[5:])
                options, naming = naming_selection(options)
                options, layout = layout_selection(options)
                options, licensing = licensing_selection(options)
                options, grants = grants_selection(options)
                options, notes = notes_selection(options)
                options, rust_toolchain = toolchain_selection(options)
            if argv[3] == "--preset" and naming != Naming():
                raise Refusal("a preset's package is wz's own library, which takes no other name")
            arches, forms = build_selection(options, RELEASE_FORMS if argv[3] == "--preset" else tuple(FORMS))
            for form in forms:
                refused = layout_refusal(layout, form)
                if refused:
                    raise Refusal(refused)
            if rust_toolchain is not None:
                refused = toolchain_refusal(rust_toolchain, arches,
                                            functools.partial(rustup_run, environ=os.environ))
                if refused:
                    raise Refusal(refused)
                # Every command of the build is one of this process's, and rustup takes this variable
                # before the rust-toolchain.toml of the directory a command runs in.
                os.environ["RUSTUP_TOOLCHAIN"] = rust_toolchain
            out = pathlib.Path(argv[2]).resolve()
            out.mkdir(parents=True, exist_ok=True)
            for arch in arches:
                for form in forms:
                    with build_inputs.ReadLog() as log:
                        build(out, argv[3], argv[4], arch, form, added, naming, licensing=licensing,
                              notes=notes, layout=layout, grants=grants, rust_toolchain=rust_toolchain,
                              logs=(given, log))
            return 0
        if len(argv) >= 5 and argv[1] == PLAN_OPTION and argv[3] in BUILD_OPTIONS:
            options, added = with_selection(argv[5:])
            options, naming = naming_selection(options)
            options, rust_toolchain = toolchain_selection(options)
            if options:
                raise Refusal(f"`{' '.join(options)}` is not an option of a plan, which is of a build and not of its "
                              "package")
            if argv[3] == "--preset" and naming != Naming():
                raise Refusal("a preset's package is wz's own library, which takes no other name")
            if rust_toolchain is not None:
                os.environ["RUSTUP_TOOLCHAIN"] = rust_toolchain
            make_plan(pathlib.Path(argv[2]).resolve(), argv[3], argv[4], added, naming, rust_toolchain)
            return 0
        if len(argv) >= 3 and argv[1] == "--type-check":
            names, arches, forms = type_check_selection(argv[2:])
            return type_check(names, arches, forms)
        if len(argv) == 2 and argv[1] == "--type-check-release":
            return type_check(*release_type_checks())
        if len(argv) == 3 and argv[1] == "--type-check-shipped":
            return type_check([SHIPPED_PROFILE], [], list(RELEASE_FORMS), argv[2])
        if len(argv) in (2, 4) and argv[1] == "--dll-check-release" and argv[2:3] in ([], [PLANS_OPTION]):
            return dll_check(*release_dll_checks(), pathlib.Path(argv[3]).resolve() if len(argv) == 4 else None)
        if len(argv) == 3 and argv[1] == "--dll-check-shipped":
            return dll_check(*shipped_dll_check(argv[2]), arms=False)
        if len(argv) >= 3 and argv[1] == "--dll-repro":
            return dll_repro(*dll_repro_selection(argv[2:]))
        if len(argv) == 4 and argv[1] == "--compare-builds":
            first, second = pathlib.Path(argv[2]), pathlib.Path(argv[3])
            findings = compare_builds(first, second)
            for finding in findings:
                print(f"  pico-compare-builds: {finding}", file=sys.stderr)
            say(f"pico-compare-builds: {first} and {second}: {'FAIL' if findings else 'OK'}")
            return 1 if findings else 0
        if len(argv) >= 2 and argv[1] == "--check":
            rest, notes = notes_selection(argv[2:])
            if rest:
                raise Refusal(f"`{' '.join(rest)}` is not an option of --check ({NOTES_OPTION} DIR, once)")
            return check(notes)
        if len(argv) >= 2 and argv[1] == "--measure":
            for arch in measure_selection(argv[2:]):
                measure(arch)
            return 0
        if len(argv) == 4 and argv[1] == "--size-plan":
            plan = size_plan(pathlib.Path(argv[2]))
            out = pathlib.Path(argv[3])
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(render_json(plan), encoding="utf-8", newline="\n")
            print(f"  pico-size-plan: {plan['case']}: {len(plan['reference_switches'])} switches of "
                  f"zenoh-pico {plan['reference_pin'][:12]}, written to {out}")
            return 0
        if len(argv) == 4 and argv[1] == "--size-judge":
            return size_judge(pathlib.Path(argv[2]), pathlib.Path(argv[3]))
        if len(argv) == 3 and argv[1] == "--size-features":
            return size_features(pathlib.Path(argv[2]))
        if len(argv) == 5 and argv[1] == "--size-libraries" and argv[2] in ARCHES:
            return size_libraries(argv[2], argv[3], pathlib.Path(argv[4]).resolve())
        if len(argv) == 5 and argv[1] == "--size-wanted" and argv[2] in ARCHES:
            return size_wanted(argv[2], pathlib.Path(argv[3]), pathlib.Path(argv[4]).resolve())
        if len(argv) == 5 and argv[1] == "--size-recorded":
            return size_recorded(pathlib.Path(argv[2]), argv[3], pathlib.Path(argv[4]).resolve())
        if len(argv) == 5 and argv[1] == "--size-join" and argv[2] in ARCHES:
            return size_join(argv[2], pathlib.Path(argv[3]), pathlib.Path(argv[4]))
        if len(argv) == 2 and argv[1] == "--pinned-toolchain":
            return pinned_toolchain()
        if argv[1:] in (["--source"], ["--source", "--clean"]):
            made = tree_source()
            if len(argv) == 3 and not made.clean:
                raise Refusal(f"this tree is changed over {made.commit[:12]}: commit the change, or read it there")
            print(made.word())
            return 0
        if len(argv) in (3, 5) and argv[1] == "--verify":
            rest, grants = grants_selection(argv[3:])
            if rest:
                raise Refusal(f"`{' '.join(rest)}` is not an option of --verify ({GRANTS_OPTION} PATH, once)")
            target = pathlib.Path(argv[2])
            with tempfile.TemporaryDirectory() as tmp:
                directory = extract_zip(target, pathlib.Path(tmp)) if target.is_file() else target
                findings = package_findings(directory, grants)
                if not findings:
                    manifest = json.loads((directory / MANIFEST).read_text(encoding="utf-8"))
                    findings = name_findings(manifest, directory.name, target.name if target.is_file() else None)
            for finding in findings:
                print(f"  pico-package verify: {finding}", file=sys.stderr)
            print(f"  pico-package verify: {target.name}: {'FAIL' if findings else 'OK'}")
            return 1 if findings else 0
        if len(argv) == 3 and argv[1] == "--test":
            return test(pathlib.Path(argv[2]))
        if len(argv) == 5 and argv[1] == "--test" and argv[3] == "--sanitizer":
            if argv[4] not in SANITIZERS:
                raise Refusal(f"no sanitizer {argv[4]!r}: MSVC's compiler has {', '.join(SANITIZERS)}")
            return test(pathlib.Path(argv[2]), argv[4])
        if len(argv) == 3 and argv[1] == "--runtime-needs":
            archive = pathlib.Path(argv[2])
            needs = archive_needs(tool_output(["nm", "-A", "-P", "-g", str(archive)]))
            math = math_library_names()
            findings = runtime_findings(needs, math,
                                        runtime_labels(MSVC_RUNTIME_LABELS.read_text(encoding="utf-8")))
            for finding in findings:
                print(f"  pico-package runtime: {finding}", file=sys.stderr)
            called = sorted(set(needs) & math)
            print(f"  pico-package runtime: {archive.name}: its objects call "
                  f"{', '.join(called) or 'no function'} of the C math library: {'FAIL' if findings else 'OK'}")
            return 1 if findings else 0
        if len(argv) == 4 and argv[1] == "--release":
            directory = pathlib.Path(argv[2])
            findings, sums = release_findings(directory, tree_source().commit, argv[3],
                                              released=released_majors(REVISION_RS.read_text(encoding="utf-8")))
            for finding in findings:
                print(f"  pico-package release: {finding}", file=sys.stderr)
            if findings:
                print(f"  pico-package release: {argv[3]}: FAIL")
                return 1
            (directory / SUMS).write_text(sums, encoding="ascii", newline="\n")
            print(f"  pico-package release: {argv[3]}: {len(sums.splitlines())} packages, {SUMS} written: OK")
            return 0
    except Refusal as err:
        print(f"  pico-package REFUSED: {err}", file=sys.stderr)
        return 2
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv))
