# The zenoh-pico C library build: no source paths, its own name, a reusable build

Status: reference, 2026-12-22.

How wz's zenoh-pico C library is built so that its files hold no source path or internal name, take their
library and header names as inputs, and can be built by an outside workspace from the same entry
points as wz's own build. Each section is built; the history of the three debts the design paid
(`debt-capi-shipped-library-carries-source-paths`, `debt-capi-package-library-name-fixed`,
`debt-capi-library-build-not-reusable-by-pinning-repo`) is the ledger's. Renaming a built file
reaches none of these: the import library and the DLL's export directory record the name the
linker was given, which is the cdylib target's `[lib] name`.

## 3. debt-capi-shipped-library-carries-source-paths

### 3.1 What the reading of the built files found

Read on 2026-12-01 from a hosted build of the x64 package (the `strings` of each DLL and import
library, ASCII and UTF-16, the crate names of the library's graph, the sections and the CodeView
record, the headers' comments):

- The optimised DLL carries no path: fat LTO with an aborting panic handler drops every location.
  There the remap is a guard and the check of 3.4 is what holds it.
- The debug DLL and both PDBs carried every path (host, runner, crate, toolchain, and the linker's
  command line in the PDB, which no remap reaches), so the PDBs leave the package (3.3) and the
  debug build takes the remap too.
- A remap matches a path by its leading components as the compiler sees them, so
  `crates\wz-codecs/../../out/...` maps under the including package's root and keeps the generated
  directory, which is named after the crate. 21 files include SCE-generated sources as
  `concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/<crate>", ...)` (3.2).
- What a program could see in the optimised DLL was the header comments (3.5) and the SCE machines'
  session ids (3.6). The configuration vocabulary is the contract the configuration document
  states, not an internal name.
- The graph holds no package wz patches and no C compiler; the build of 5.5 still refuses a patched
  package, so a later graph that gains one is told.

### 3.2 The generated list and where it is applied

One generator, in `scripts/lib/build_normalization.py`, already the one rule of paths in measured
bytes: a packaging rule beside the gate rule. The owner ruled the per-file form (2026-12-01): every source file
the library is compiled from is mapped to one neutral name, so no host, no crate and no file name
survives. Its inputs are `cargo metadata` of the build (manifest path, package, features, target)
and `rustc -vV`; its output is one `--remap-path-prefix=FROM=TO` for each spelling under which the
compiler reads a source file:

1. every `.rs` file under the directory of each package of the library's graph, by its absolute
   path: the workspace members, the path packages under `vendor/` and `third-party/`, the registry
   sources and, for an outside workspace, wz's git checkout under the cargo home;
2. the same files of each workspace member also by their path relative to the workspace root,
   the spelling cargo hands the compiler for a member (the debug DLL's relative names, 3.1);
3. every file of the SCE-generated directory a package includes, by the spelling of its includes,
   `<package directory>/../../out/<package>/<file>`: a remap compares leading path components as
   the compiler sees them, `..` included, so only that spelling matches (3.1);
4. every file a module names by its `path` attribute, by that path joined to the directory of each
   spelling of the file naming it, and below it the files of its own module tree: the compiler
   joins the attribute without folding `..` (on Windows reading its `/` as `\`), so the split
   form's additional library, which compiles the core's door files by
   `#[path = "../../wz-capi-pico/src/<file>"]`, reads them as
   `wz-capi-pico-ext/src/../../wz-capi-pico/src/<file>`, a spelling of neither package; each maps
   to the name the core's own entry gives the file;
5. then the broad prefixes, in the order `mappings` proves, for what no file entry names (a build
   script's `OUT_DIR`, a file added after the list was made): the checkout, the artifact root, the
   workspace, the target directory, the cargo home, the toolchain's sysroot and its virtual root
   `/rustc/<commit>`.

A broad prefix maps to the token of its role, `_` and the role's word (`SHIP_ROLES`: `_checkout`,
`_artifacts`, `_workspace`, `_target`, `_cargo-home`, `_sysroot`, `_rustc`; a second directory of
one role takes an ordinal, `_workspace2`). A role token names no host, no user and no package: it
says which kind of directory of the build a path was under, as every build has one. Each file maps
to a neutral name of its own, `_` and twelve hex digits of the digest of its package and its path
there (`ship_name`), the same on every host.
So the rule is one to one: each name stands for one file and each token for one directory, and
`ShipNames` reads a built library's paths back as the gate's rule writes them (a name or a
token the rule did not give is refused, by name).
One name for every file is not possible: the compiler's source map knows a file by the name it maps
to, and with one name a crate's modules were read as one file (typenum failed to compile, 108
errors, on the first pinned run). The toolchain's own library sources stay named under `_rustc`
(`library/core/src/...`, the toolchain's public names), since the pinned toolchain has no
`rust-src` to list them file by file; the check of 3.4 reads them as public. A platform with no
prebuilt standard library compiles it from `rust-src` in the sysroot of the toolchain its caller
puts first (`wz_package.py` `builds_std`, the QNX rows). In that build the directory
`<sysroot>/lib/rustlib/src/rust`, the tree the toolchain's own build names `/rustc/<commit>`, is what
`_rustc` stands for, so the sources keep the same public names; the virtual root, which no file of
such a build is under, takes `_rustc2`. No other build's list names the directory, so its list, and
the flag named by the list's digest, are what they were.

The list is a few thousand flags (734 source files in the wz crates of the graph, 126 generated,
the SCE runtime and the registry packages), past what one environment variable carries on Linux
(128 KiB a string). The generator writes them into an argument file and passes the compiler the
flag `@<target dir>/wz-ship-remap-<sha256 of the list>.args`; the content in the name makes cargo
rebuild when the list changes, which it would not notice in the file. Before it goes a map that maps
nothing (`build_normalization.SHIP_UNNAMED`): cargo names a unit, its directory and the objects of its
library by the flags unless one of them is a path map, and it reads no argument file, so the file's
path named the objects by the build's directory, a Windows link copied the names into the symbols,
and the DLL's identity, a digest of the symbols, followed the directory. The arguments of the
library's own compile (the link's outputs, its map and its order) take the same map
(`capi_library_build.cargo_command`). Cargo's fingerprint holds the flags whole, so a build by another
list is made again; `build_path_independence.py --check` holds both. The C of the library is mapped by
the directories of the same list: by `-ffile-prefix-map`, and by MSVC's `cl` with
`/experimental:deterministic` and `/pathmap` (`wz_cdylib_build::target_c_path_map_flags`; measured with
`cl` 19.52, x64 and x86). No two of `cl`'s maps hold one path: given the target directory's before and
after the checkout's around it, `cl` 19.52 named the objects by the checkout's, so the trees the C is
compiled from are mapped in place of the checkout. A `cl` that does not know the options warns (D9002)
and maps nothing; its objects name the build's directories, so the build script refuses the library it
made and the build stops (`names_by_token`, which says the bytes it read), and nothing depending on the
directory is shipped. The flag reaches every crate
of the library through a configuration file the generator writes beside it
(`target.'cfg(all())'.rustflags`, joined by cargo with the tables of `capi-nostd.toml`; with
`--target` it does not reach the build scripts, which are not in the library), or, in the size gate, after the
flags it merges. An environment `RUSTFLAGS` would replace the configuration's flags, so it is not
the channel. Every build of the C library takes it:

- `pico_windows_package.py` `build`, release and debug;
- `wz_package.py` for the pico row;
- the pinning entry of 5.5;
- every size case the measurement gates build (`capability_cost_gate.case_build`, read by the size
  gate, the size ledger, the inline-copies gate and the capacity-text gate), so the library they
  measure is the one the package build makes, in one build.

A case builds in a target directory of its own; the rule maps that directory as the target's
(`_target`), and the case names its target, the host's own too, as every build of the C
library names it (`capi_library_build.target_args`), so its files are under `<target>/<profile>`
and its bytes are those of the package build's. The measurement gates place each
byte by the source path its line table names, which the rule takes away; they read the paths back
through the rule's inverse (`ShipNames`, carried by the case's plan as `CaseBuild.names`), which
gives the path a build by the gate's rule would hold. A name or a token the rule did not give
refuses the reading, by name, so no byte is owned by no area. A case build whose compiler does not
read the rule's argument file last is refused (`refuse_unshipped`).

No C compiler is in the graph (3.1), so no `-ffile-prefix-map` list is passed; the generator gives
one from the same entries when a later graph has one.

### 3.3 What the package holds, and what is kept apart

The owner ruled (2026-12-01) that no debug information is in the package:

- **Windows.** The package carries, for each build, the DLL and its import library; the PDBs leave
  the package. `--build` writes them beside the zip as a symbols archive of the same run
  (`<name>.symbols.zip`, with its own `.sha256` line and the package's name and commit in a manifest
  of its own), which the workflows upload as an artifact of their own and a crash dump is read
  against. The DLL still names its PDB by file name (`/PDBALTPATH:%_PDB%`), which is how a debugger
  finds the kept file. The package's manifest drops the `.pdb` rows; its format version moves.
- **Linux.** The packaged pico library loses `.symtab` as well as its debug sections
  (`llvm-objcopy --strip-all`; its `.dynsym`, the exports, stays), and the debug file the package
  entry already writes beside it (`DEBUG_SUFFIX`) leaves the package for the same kept archive.

The debug DLL stays in the package, so it is built with the list of 3.2 as the optimised one is.

### 3.4 The check of a packaged file

A new `scripts/lib/shipped_names.py`, with a selftest, reads a file's bytes as ASCII and as
UTF-16LE and refuses:

- any `FROM` of the generated list (the test `build_normalization.leaked` already makes, over the
  longer list);
- any source path left: a drive or home prefix, `registry/src`, `git/checkouts`, `crates/`,
  `scripts/`, `out/`, a file name ending `.rs`, `.py` or `.ld`, except the toolchain's library
  sources under the toolchain root's token `_rustc` (3.2) and the published crates its standard library is built from
  under `/cargo/registry/<index>/<crate>-<version>/`, the root the toolchain's own build maps them to: the
  prebuilt standard library carries them into a library with `std` (the panic hook's backtrace
  holds `rustc-demangle`'s on Windows) and no flag of this build reaches them;
- any configured internal name: by default the package names of the library's graph in both
  spellings (`cargo metadata`), except the library's own name, plus the names of a file the caller
  passes (an outside build lists its own);
- in an ELF, a `.symtab` section or a debug section;
- in an ELF, a strong symbol it leaves undefined that no library it needs defines: a program that
  links the library would have to. The file says which library's version of a symbol it binds, except
  on a platform whose C library gives its symbols no versions (QNX's, `wz_package.py`
  `UNVERSIONED_LIBC`); there the symbol is looked for among what each library the file needs exports,
  read from the SDK's own files. Where one of those cannot be read, a symbol none of the others exports
  is printed as `NOT MEASURED`, not passed;
- the compiler's message for a value of a type that has none (`attempted to instantiate
  uninhabited type`), which an unoptimised build keeps where its code declares such a value made,
  naming the type by its crate's path: no type that has no value (a placeholder for a datagram
  socket, stream or link a build has none of) may reach such code in any image (owner,
  2026-12-02). Each placeholder answers the hand-on every link maker takes its socket or link by
  (`DatagramSocket::kept_by`, `SessionDatagramLink::kept_by`, `StreamLink::over_in`) with no
  body. `--uninhabited` holds a debug image, which keeps its paths and symbols, to this rule
  alone; Layer C1st builds the Linux pico library's debug image and holds it to it.

It runs on every file the package holds under `bin/` and `lib/` of each build and on the
`include/` tree (a refusal, as `library_findings` is one now in `packaged`, line 1429), in `--test`
on a zip, and on the Linux pico file in `wz_package.py`.

No file a package holds carries a name of the core (owner, 2026-12-04): `core_name_findings` reads
each by three rules (`CORE_NAME_RULES`: `wz` as a word in either
case, alone or after `lib`; `wz` or `Wz` as a word of a camel-case name; the repository's name in
any case and spelling), a text line by line and a library or an import library in its maximal runs
of `[A-Za-z0-9_.:$-]` of four bytes or more, as ASCII and as UTF-16LE, so its exports, imports and
strings alike, and every file's path in the package. The code sections of a PE image, of an ELF
and of each member of a static or an import library are not read (`outside_code`): instructions
are no text, and x86 code spells `wz:L$$` (`ja`, then `cmp cl, [esp+0x24]`) where no name is. What
follows the last section (an overlay) is read, and a file whose code cannot be told apart from the
rest (its section table unreadable, code over the headers or another section, or a code section
holding the export, import, resource or debug directory, as `/MERGE` makes one) is read whole. Only the package's own words are no finding:
the names its maker gives it (libraries, header, crate, the package's name) and the licence it
carries (`licence` in the manifest), whose files are read for their names alone. The Windows packager
refuses such a package when it makes it, and `--test`, `--verify` and `--release` find one
(`package_core_name_findings`).

### 3.5 The headers

H1 found four lines: `zenoh-pico/config.h` 329, which `wz_config.py`'s renderer writes, and
`zext.h` 11, 1606 and 1669. They are rewritten to name what the package holds (the build
statement, `examples/periodic.c`); `zext.h` 2904 names the library `(wz_capi_pico)` and is rewritten
as "the core library", so a package of another name carries no foreign one. `zext_*` stays the
contract name of wz's own doors (owner, 2026-12-01), and the header's prose keeps naming wz.

### 3.6 The `wz-*` strings of the optimised DLL, one by one

| String | What it is | Class |
|---|---|---|
| `wz_capi_pico.dll`, `wz_capi_pico.pdb` | the library's file name in the export directory and the CodeView record | the library's own name; follows `--library` (section 4) |
| limit names (`MAX_QUERIERS`, `PICO_LEASE_MS`, ...), policy names (`tx-expiry-keeps-session`, ...), `status-only`, `last-value` | the tables the configuration reader matches a document's keys and values against | public: the configuration document's contract (`deploy/wz-config.toml`, `deploy/wz-config.schema.json`, in the package as `config/config.schema.json`) |
| `wz-session-unicast`, `wz-session-multicast`, `wz-unicast-link`, `wz-multicast-peer`, `wz-peer-connection`, `wz-app-link`, `wz-reassembly-slot`, `wz-replay-round`, `wz-replay-serving`, `wz-stream-activation`, `wz-clock-quality`, `wz-scouting`, `wz-supervision` | the `_sessionid` the engine crates give each SCE machine (`sce_rust_runtime::session_id!`, e.g. `crates/wz-session-core/src/drive.rs` 3595), an SCXML Nmtoken the machine keeps and no door of the C ABI returns | internal: the names of the engine's machines |

The internal ones are renamed in the engine crates to ids that say the machine's role without the
framework's prefix (`session-unicast`, ...): a machine reads its `_sessionid` only as an Nmtoken, so
nothing but the string changes. The check then holds the prefix: `wz-` followed by a word is an
internal name in wz's default list, except the strings of the public tables above, which the check
takes from the configuration declaration rather than from a list of its own.

## 4. debt-capi-package-library-name-fixed

`pico_windows_package.py --build` takes:

- `--library NAME`, default `wz_capi_pico`;
- `--manifest-path PATH` and `--crate PACKAGE`, the cargo workspace and the cdylib crate that is the
  library, default `Cargo.toml` and `wz-capi-pico-lib`. The build reads the crate's cdylib
  target name from `cargo metadata` and refuses one that is not `NAME`: the name is the target's,
  never a file renamed after the link;
- `--ext-header NAME`, default `zext.h`: the file name of wz's own header in `include/`. zenoh-pico's
  headers are the API a program includes and keep their names;
- `--profile-file PATH` in the place of `--profile ID`: the combination of extensions the library
  turns on, a profile kept in the calling repository (`<ID>.conf`), read and refused as a
  registered profile is, by the one module every build takes a profile through
  (`scripts/lib/profile_input.py`, docs/target-build-contract.md T13), which says how a run on
  another machine is given the file. wz's own defaults are zenoh-pico's, so which extensions a
  library built so carries is its caller's input, as its name is. The manifest names the file
  and the digest of its bytes (`profile_file`), and that repository holds the library's C ABI to
  baselines of its own (docs/design/capi-abi-baseline.md section 12);
- `--plan PLAN`, `--run-text LIST` or `--first-link`, one of them for the one library and none for the split form:
  what its code is laid out by (docs/design/rss-parity.md section 7.7). No default stands in for a caller that
  names none, since a list of another build lays out nothing without saying so;
- `--product-version MAJOR.MINOR.PATCH`, default none: the version the one library's DLL is named
  and versioned by, `<NAME>-<major>.dll` from 1.0 on and `<NAME>-0_<minor>.dll` before it, in place
  of the ABI major's `<NAME>-<abi major>.dll` (zext-conventions V5). It must be the version of
  `--crate`, which the package's name carries, and the split form refuses it.
  The core's build is given it (`WZ_CAPI_PICO_PRODUCT_VERSION`), so the DLL's version resource
  states it and the file name; the manifest states it as `product_version`, beside `core`'s ABI
  major and revision;
- `--rust-toolchain MAJOR.MINOR.PATCH`, default none: the version of Rust the package is built with in
  the place of the one wz's `rust-toolchain.toml` pins, to judge the library another compiler makes. It
  must be installed with the standard library of each width, and one that is not is refused by its
  name; nothing is installed and no other is taken. The manifest states the compiler that built the
  package and the pinned one (`toolchain.rustc`, `toolchain.rustc_of_tree`) and, where they differ, that
  it is `made_for` `judging`, which `--release` refuses. With the option `RUSTUP_TOOLCHAIN` is not read;
  without it a compiler that is not the pinned version is refused, that variable's too.

What follows the arguments:

- the DLL, PDB and import library file names (`copy_library` takes the name already), and, through
  the link, the DLL name the export directory and the import library record;
- the package's own name, which begins with the library's, `_` written `-` (`wz-capi-pico` for
  the default), and so the package's directory, its zip, its `.zip.sha256` and its symbols' zip.
  `--verify`, `--test` and `--release` hold the manifest's `name`, the zip's top directory and
  the zip's file name to the name the manifest makes it (`name_findings`);
- `README.md`, a template rendered with the library and header names; the notices take the
  names already;
- the examples and the two test programs copied into the package, whose `#include "zext.h"` line
  is written with the header's name;
- the manifest: `libraries` (there already) and a new `headers` (`{"ext": NAME}`), format version 5;
- every reader (`read_package`, `test` and its compile line, `--size-plan`, `--size-judge`,
  `--release`) takes the names from the manifest; a version 4 manifest reads as the defaults;
- the version: the package is named and versioned by the crate that builds it (the crate `--crate`
  names, `wz-capi-pico-lib` by default), so its name and its manifest's `version` are that
  crate's version. Format version 6 states beside it the wz it was built over, `wz`
  (`{"abi_revision": N, "commit": SHA}`, the ABI crate's `WZ_CAPI_PICO_ABI_REVISION` and this
  checkout's commit), and the crate itself, `crate` (`{"name": PACKAGE, "manifest": PATH}`, the
  path of its workspace's manifest from this checkout). `--test` reads the internal names the
  check of 3.4 refuses from that crate's graph, so a package of another crate is judged by
  its own graph and not by wz's (owner, 2026-12-02).

`--ext-library NAME`, default `zext_pico`, names the split form's additional library: its build is
told the core's name (`WZ_CAPI_PICO_CORE_NAME`), which its imports from the core name, and it is
linked again under its own, as the one library is (docs/capi-pico-additional-library.md).

The licence is an input too, and the build refuses without it: `--license-file PATH` (once or more;
each lies at the package's root under its own name), `--notice-name NAME` (how the notices name
the library), `--spdx-id EXPRESSION` and `--copyright TEXT`, which replace the values of the
`SPDX-License-Identifier` and `SPDX-FileCopyrightText` tags of every text of the core the package
carries. The packager adds no licence of its own: the core's packages are made with the core's
licence named the same way (`.github/actions/pico-windows-package/action.yml`), and the notices
leave out the crates of the core's workspace, which are the library itself. `--measure` and `--size-features` build wz's
own library and take no name. No `.def` or pkg-config file exists to follow the name; one
added later is generated from the exports with it.

The non-default name is proved by the fixture of 5.6: the Platform workflow builds its package (x64,
single) with `--library` and the fixture's crate and runs `--test` on it (imports, exports, layout
pins, examples, the check of 3.4), and the selftest covers the renderings and the refusals with a
synthetic name.

## 5. debt-capi-library-build-not-reusable-by-pinning-repo

The rule: each input of the library's build has one definition in wz; an outside workspace names
it by path or calls it; wz's own library is built through the same entry points, so the two cannot
drift. The outside workspace's own files are its manifest, a build script of one call and a library
root of three items.

### 5.1 The profile in a configuration file

`[profile.capi-nostd]` and its `package` tables move from `Cargo.toml` into
`crates/.cargo/capi-nostd.toml` (cargo reads `[profile]` from a configuration file, a named profile
and its `package` tables included). The table states every stable key itself (`inherits =
"release"`, then opt-level, debug, split-debuginfo, strip, debug-assertions, overflow-checks, lto,
panic, incremental, codegen-units, rpath), so neither wz's `ship` profile nor another workspace's
`release` reaches it. The commit that moves it names the file in every command that names the profile: the size
gate names none today (it keeps its own merge of the flags beside it), and
`scripts/lib/reduced-features-gate.sh` and the host bench are read there. A command that names
the profile without the file fails loudly (no such profile). wz's library stays the same bytes, and the size gate's
figures not moving is the witness of the commit that moves it.

The file also gives every target `-C panic=abort` (`target.'cfg(all())'.rustflags`), beside the
profile's `panic = "abort"`. cargo chooses a dependency of a `[target.'cfg(panic = "abort")']`
table by `rustc --print cfg` under the target's flags and never by a profile, and the crates that
link the runtime of a library without `std` only where nothing unwinds name it in such a table
(`wz-capi-pico-ext`'s `wz-cdylib-runtime`, that crate's `wz-msvc-runtime`), so a build that unwinds
does not carry them. This is part of the contract an outside workspace takes: it builds the library
with the file named, and an environment `RUSTFLAGS`, which replaces the file's flags, leaves those
crates out and the build fails to resolve them, where it used to build.

### 5.2 Linker scripts by absolute path

The two configurations that add a linker script keep naming it by its path from wz's `crates/`,
which is where cargo runs the linker for a member of wz's workspace, so wz's own builds and the size
gate's reading of those flags (`link_args`, `reference_build`, `link_findings`) do not change. An
outside workspace's linker runs in its own workspace, so `capi_library_build.py` (5.5) renders
each such configuration into the repository's target directory with the script named by its
absolute path in the pinned checkout (`rendered_config`), and names the rendered file; a
configuration that names no relative path is named where it is. The rendering is generated from the
one file each time, not kept, so it cannot drift. The helper of 5.3 watches the scripts by their
absolute path (`PICO_LINK_SCRIPTS`). This replaces the `[env]` variable first planned here, which
would have moved the scripts out of the flags every reading of the size gate is derived from.

### 5.3 The build helper

`wz-cdylib-build` gains `emit_pico_library(lib_name)`: the SONAME (`emit_soname`), the system
import libraries of the pico graph (the list moves from `wz-capi-pico-lib/build.rs` into the
helper) and the linker scripts of 5.2. `wz-capi-pico-lib/build.rs` becomes that one call, and so is
an outside workspace's.

### 5.4 The library root

`wz-msvc-runtime` becomes a dependency of `wz-capi-pico` on MSVC targets, named only under the
macro's own cfg, and `c_library_runtime!` reaches it through `$crate`; `wz-capi-pico-lib` drops the
dependency. A build with `std` still never loads it, since nothing outside that cfg names it. A
library root is then three items, the same in wz and in an outside workspace:

```rust
#![cfg_attr(panic = "abort", no_std)]
extern crate abi;
#[cfg(panic = "abort")]
abi::c_library_runtime!();
```

### 5.5 The command that prints the resolved build

`scripts/lib/capi_library_build.py --print` takes the outside workspace's manifest path, its
cdylib crate, the target and the build's presets by path (profiles of wz's `configs/profiles/` or
the workspace's own fragments, resolved by `wz_config.build_of` as `--resolve-build` resolves them),
and prints the cargo command (the profile, the files of 5.1 and 3.2 by absolute path, `--target`,
the features spelled through the crate's own dependency key on `wz-capi-pico`, read from metadata
rather than assumed to be `abi`) and its environment (`WZ_LIMIT_*`, `WZ_POLICY_*`, the profile's
debug level). It finds wz through `cargo metadata` (the directory of the package `wz-capi-pico`),
so a git pin and a path pin work alike, and it refuses, by name:

- a crate that does not depend on `wz-capi-pico`, or whose cdylib name is not the one asked;
- a toolchain other than the pin of wz's `rust-toolchain.toml`;
- a package of the library's graph whose version or source differ between the workspace's lock and
  `Cargo.lock` (an equivalent library needs the same graph; a lock is generated state, so it
  is checked, not shared);
- a package wz patches (`[patch.crates-io]`) in the graph, until the same
  configuration file gives the patch table.

**The form.** On GNU/Linux the optimised library has one form, `RELEASE_FORM`: relative relocations
packed, unwind tables discarded, the run's code laid out together, each a configuration file
(docs/c-abi-size-diet.md T6, T7; docs/size/win-budget/rss.md section 5.4). `--release-form` names them
all, and `--without NAME` leaves one out; a build that composes its own command takes the same files
from `release_configs(target, out_dir, without)`. The size gate's cases of that form take the same list,
so what an outside workspace builds and what the gate measures are one form. A build that names
`capi-nostd.toml` alone has the profile and not the form: a library built so, read
2026-12-11, held 236K of unwind tables and 63K of unpacked relocations. The reference such a
library is measured against is built alike (`reference_form`: linker arguments and C flags).
A library whose features are not those of wz's own list runs other code, so its repository lays it out
by its own list: link it in the form without one (`--without capi-run-text`), run the repository's
programs on it under `run_text.py trace`, write the list with `run_text.py make`, and link it again by
`--run-text LIST` (`release_command(..., run_text_list=LIST)`), which compiles no dependency again. The
Windows package takes the same list (`pico_windows_package.py --run-text LIST`), or the plan wz's own cells make
of the library's build on a Linux host (`--plan`, docs/design/rss-parity.md section 7.7).
`--form-of LIBRARY` reads the linked file back: the oldest glibc that loads it, and a finding for
each configuration that did not reach it, since a linker that drops one ends 0.

**The lock.** An outside workspace's lock starts from `Cargo.lock` (copied over its own, then
`cargo metadata`), and starts again so on every pin move: cargo keeps the seeded version of every
package the crate reaches. Cargo resolves a lockfile with the crate's own features, not the build's,
so the crate declares a feature that is never built, `wz-lock`, naming the ABI crate's own
`pinning-lock`, which reaches every other feature of the ABI crate; without it the first pinned run
resolved thiserror, syn and others at newer versions than wz's, never written to the lock. The list
of features is the ABI crate's alone: a workspace that listed them itself fell behind the
first time wz added one. The printed build is `--locked`, `--print` refuses a `wz-lock` that does
not name `pinning-lock` and a `pinning-lock` that misses a feature (`wz-capi-pico` names it
`refused` for its documentation sets, as no build holds it), and a package wz patches cannot reach a
dependent (its build is refused).

`pico_windows_package.py` composes its builds with `cargo_command`, and `wz_package.py` builds the
library of a GNU/Linux platform in the form `form_items` gives, the one the size gate's cases of that form
and `--release-form` read, less the packed relocations where the platform cannot have them
(`wz_package.packed_relocs_refusal`): they need glibc 2.36, so the platform's row states the oldest
glibc its devices run (`libc_floor`; the aarch64 board row runs 2.35, and a row that states
none is not assumed to have it), and a probe link shows the platform's linker writes them. So the form
`wz_package.py` builds and the form the gate measures are one list; on any other target the form is
empty and the package's build is its profile's alone. It needs Python 3 and the pinned Kconfig
interpreter, as `wz_config.py` does now.

### 5.6 The fixture

`examples/pinned-library/`, a workspace of its own with its own lock, whose one member is the
library's crate, `library/`: a manifest whose `[lib] name` is not wz's, a dependency on
`wz-capi-pico` and a build dependency on `wz-cdylib-build` by path under `wz/` (in this repository
the path stands for the git pin), the build script of 5.3 and the root of 5.4. An outside workspace
holds wz under the workspace's root, at `wz/` (its submodule), excluded from the members: cargo names
a path package outside the workspace's root by its absolute path in every crate's `-C metadata`,
which the library's symbols carry and no remap reaches, so a checkout in another directory would
build other bytes. This repository does not carry `wz/` there, since a link to the checkout's own
root is a cycle for every tool that follows links; a tool that has cargo read the workspace lays it
out outside the checkout first, with `wz` a link to the checkout (`scripts/lib/pinning_layout.py`:
the lane, Layer L, the pre-commit lock check, the merge driver of the lock and the Windows package
leg). The workspace also has a `rust-toolchain.toml` naming wz's
channel and a `.cargo/config.toml` whose one key is `net.git-fetch-with-cli = true`, and nothing
else: no `[profile]`, no `[patch]`, no build or target setting, no linker script. A lane (on Linux, and the Windows package
leg of section 4):

1. builds the fixture with the command 5.5 prints, and wz's own library with the same presets;
2. holds the two to the same exported names, the same imports and the size check of the same case,
   their texts equal up to the difference of the library names' lengths, and both to the check of
   3.4;
3. lints the fixture: the files above are all it has, its workspace the one member with wz
   excluded and not carried, its build script the one call, its root the three items;
4. builds the fixture once more as a repository checked out in another directory, laid out under a
   path of another length with wz under it cloned from the git source below, and holds its library
   to the same bytes as the first.

The lane also builds it once through a git source (owner, 2026-12-01), so the remap of a cargo git
checkout is exercised, not only the generator's selftest of that layout. Two things an outside
workspace meets there, both measured on the first run (one process, 20 GB it could not give back,
25 minutes, all before any build):

- cargo's built-in git (libgit2) fetched the whole repository and indexed it in memory. The git
  program fetches the same objects in a fraction of the memory, so the fixture's
  `.cargo/config.toml` says `net.git-fetch-with-cli = true`, which an outside workspace copies, and
  the leg also runs cargo with `CARGO_NET_GIT_FETCH_WITH_CLI=true`.
- a git dependency has cargo fetch every submodule of the commit, recursively, with no way to say
  otherwise, and this repository's include SCE's own (an HTTP library, a JavaScript engine and its
  conformance suite, tens of thousands of files), none of which the library reads. The leg's git
  source is therefore a snapshot made with the git program (`pinned_library_gate.git_source`): a
  depth-1 bare repository of `HEAD` whose one commit is `HEAD`'s tree with only the submodules a
  package of the library's graph lies under (`vendor/sce`), each a depth-1 bare repository of its
  pinned commit without submodules of its own, named in a `.gitmodules` by its local URL. A graph
  package under a submodule of a submodule is refused by name. A workspace that pins a commit of
  wz's remote fetches every submodule today; making that fetch smaller is wz's to decide (a branch
  without the SCE submodule's own, or the runtime crates in a repository of their own).

## 8. The DLL lanes of a commit

A pin of wz for the DLL moves to a newer commit of wz when that
commit's DLL lanes hold fewer reds than the pinned commit's, a lane not judged counted as a red, and
keeps moving it until they are all green (owner, 2026-12-09, 2026-12-11). Which lanes are the DLL's is derived, never listed:
`scripts/lib/dll_lanes.py` derives them from the DLL's crate closure by the definitions of the
commit it is asked about, so a lane added, split or moved to another job is counted from the
commit that makes the change on.

### 8.1 The derivation

1. **The builds.** The library is `wz-capi-pico-lib` (`pico_windows_package.LIB_CRATE`)
   over the ABI crate, under whatever name it is given; the name changes no crate of the
   graph. Its features are those of a profile of the pico ABI, resolved as `--build` resolves
   them: the profiles `RELEASE_PROFILES` names and every profile of both threading
   arms (`THREAD_ARMS`), which hold `host-peer-all`, the build with every extension on that any
   outside profile is a subset of.
2. **The crate closure.** For each build, the packages `lane_graph.feature_closure` reaches from
   the library crate with its features, read from the commit's `Cargo.lock` and manifests.
   The local packages are the DLL's crates; each one's files are its tracked files less what a
   build of it as a dependency does not compile (tests, benches, examples, test-only modules:
   `lane_graph.test_free`), and what those files name outside every package (a generated source
   an `include!` names: `lane_graph.named_reach`) is the DLL's too.
3. **The lanes.** Every lane step of `ci.yml` (`lane_verdicts.units`), and what
   `lane_digest.analyse` reads of each unit of it (`Analysis.why`). A lane is a DLL lane when
   what it judges is the DLL's, on one of two grounds:
   - **(a)** a crate of step 2 is a package the lane builds, tests or lints: a `-p` or
     `--manifest-path` call of cargo it runs, its entry's `packages`, its leg ledger's;
   - **(b)** a file of step 2, a generated source under `out/` that a crate includes among them,
     is a file the lane judges: one a text it runs or a gate port it runs names, one under a
     directory those name, one a glob of its entry matches.

   A manifest or a lock (every build reads them), a gitlink, a directory above a crate (the root,
   `crates/`: where a text runs, or the tree a walk covers) and a reading every lane has (the
   dispatch script's preamble) make no lane the DLL's. A lane that only they tie to the DLL reads
   its inputs only, and `--check` names it so; it names each DLL lane's ground beside it.
4. **The jobs.** Each DLL lane's `ci.yml` job by the name a run gives it, and the step that runs
   the lane.

The commit's definition is read from git's objects alone: its tree is unpacked into a temporary
directory, with what cargo reads of each submodule at the commit's gitlink, read from the
submodule's repository among the clone's git directories (`<common dir>/modules/<path>`, then
the worktree's own), never from the submodule checked out in the caller's work tree
(`gitlinks.py`; the hosted plan's check that cargo loads a commit reads them the same way). A
gitlink no such repository holds (a clone that fills only the submodules it builds) is read from the machine's one store of them (`~/.cache/wz-gitlinks/store.git`), fetched
there from the URL the commit's .gitmodules names in two fetches at most (the commit with its
trees, then the blobs the placing reads); the clone is not written. The placing reads the bytes of
a submodule's manifests alone and writes every file that decides the targets cargo discovers
empty, and no repository is read for a blob it lacks, so no read fetches
(docs/design/derive-content-addressed.md, 4.4). One that
still cannot be had refuses the derivation (exit 2,
`the commit cannot be derived: <path> <sha> is in no repository of the clone, and <why>`, a
failed fetch with git's words), so a derivation is a function of the commit alone. The code that reads it is
the code that runs, never the commit's own: a pinned commit is older than the reader and may hold
none of it. The running reader's modules (`scripts/lib` beside `dll_lanes.py`) are written over
the unpacked tree's, so the tree's manifests, configurations, lane declarations and workflow are
read as that commit has them, and the lanes are planned by the commit's own script's parting
(`lane_digest.lanes`, `judged=False`). The program runs in place, from a checkout or an
unpacked tree of the reader's commit.

### 8.2 What it is not

- The closure is the lock's and the manifests', not cargo's resolve for one target: a dependency
  of another platform is in it, and a manifest shape the graph reader does not follow makes it
  wider, never narrower (`lane_graph.py`, "Why the lock file").
- A lane is judged by what the reader of `lane_digest` sees it name. A gate that walks the
  whole tree or `crates/` (a license header, a census) judges the DLL's files too and is not
  counted; a lane whose command names a path the reader does not take (`git diff -- out/`, a
  path built from a variable) is not counted for it; a python call of cargo whose words are
  computed counts as building every package, so (a) holds for it. A lane that builds a crate the
  DLL shares (the session core, the codec) is a DLL lane even when its red is in a file of its
  own. A path the reader misses may be missing from the lane's key too, so the fix is the reader's.
- A job of `ci.yml` that runs no lane step (the Windows DLL packages, a hosted-only job) is no
  lane of the derivation: its inputs are the whole tree, and its verdict is the package's own.
- Only `ci.yml` is read: the lanes of `nightly.yml`, `mutation.yml` and `platform.yml` are not.
- A text the reader cannot read the mode of is read whole: an older tree whose guarded-test helper
  ran `test_legs.py` through an interpreter named by a variable (`"$_wz_gt_python" -I ...`) has
  every lane that runs a guarded test read that module's selftest, whose cargo lists build every
  package, so (a) holds for each of them there (146 DLL lanes at such a tree, 76 at one whose
  helper names `python3`). The reader's key of those lanes holds the same over-count.
- The running reader reads an older tree's data. Its lane declaration is read by the rules of the
  schema word it states (`lane_decl.py`), and a leg table in the shell form of a tree from before
  the row tables is read as that form, so a pinned commit's lanes, and the reds a pin moves on,
  are its own. A tree with no lane declaration (before `wz-lanes/1`) has no lane to count: its
  line says so (`predates`), and `--pick` never picks it. Any other definition the reader no longer reads
  as that tree wrote it (a profile, a dispatch script it cannot part) refuses the derivation
  there, with the reason, and is not guessed.

### 8.3 The contract

`dll_lanes.py --lanes [--at REV]` prints the derivation as one JSON line and reads no network.
`dll_lanes.py --reds SHA [SHA ...] [--at REV] [--repo OWNER/NAME]`, run in a worktree of the
clone whose receipts count (8.4), prints one JSON line for each `SHA`, in their order:

    {"sha": SHA, "at": REV, "lanes": [lane, ...], "jobs": [job, ...], "digests": {unit: digest},
     "reds": [{"lane", "unit", "job", "conclusion", "judged_at"}, ...],
     "unjudged": [{"lane", "unit", "job", "why"}, ...],
     "hosted": {SHA: {"runs": [{"run", "status", "conclusion"}]} or {"unread": why}}}

- `at` is the commit whose definition names the lanes, `SHA` itself unless `--at` names another.
- A derivation is kept by the hash of `at`'s tree and of the running reader (every module of
  `scripts/lib`), under
  `$XDG_CACHE_HOME/wz-dll-lanes` (default `~/.cache`), written by a rename: a tree is derived once
  on a machine, and the SHAs of one call share it. One made, not read back, says what it cost on
  stderr.
- A tree no store holds analyses for (a clone that never planned, or a commit that changes the
  planner's reader) makes every unit's analysis: some 440, about ten minutes on one worker. The
  workers are what the run was given (`jobs.py`: the least of its CPUs, its cgroup's quota, bx's
  grant and the workers of 512 MB its memory holds, said on stderr as a `wz-jobs:` line), unless
  `WZ_JOBS` asks; the caller may name another clone's planner store with `WZ_PLAN_STORE`
  (`plan_store.py`).
- **A verdict is this clone's own.** A hosted run judges nothing here: a push's run is replaced
  while it waits, so most commits of main have none, and a rule that waits for one holds the pin
  where it is (owner, 2026-12-11; the pin stood two days). A unit of a lane (the lane, or one part
  of a parted one) has the verdict the clone's receipts (`gate_ledger.py`, `<git common
  directory>/wz-receipts`) give its digest at `SHA`, whichever commit they were judged on: a lane no
  change moved is judged once. `hosted` names the runs of `ci.yml` of the commit for a person.
- A unit is in `reds` when its receipts failed (`failure`) or both passed and failed (`flaky`),
  `judged_at` the commit of the newest, and in `unjudged` when none judged it: `not run`, or `not
  measured: <why>` when the fleet ran it and gave no verdict. A DLL lane no unit of `SHA` runs is
  `not owed`, which counts nothing.
- A commit whose tree has no lane declaration has no lane to count: `predates` says so.
- `--pick PINNED CANDIDATE...` answers the pin, the candidates given newest first. A commit counts
  its reds and its units not judged, each as a red. The candidate that counts fewest is picked when
  that is fewer than the pinned commit counts; of several that count as few, the newest. When the
  pinned commit counts none, the newest candidate that counts none is, so a green pin moves to the
  newest green commit. All green stays the goal: what is loosened is only that a commit with a
  unit not judged can be picked. Never picked: the pinned commit, one that predates the
  declaration, one no unit of which a receipt judges. The answer is the line of the commit picked, or
  of the newest candidate, with `pinned`, `pick` (null for none), `because`, `pin_reds` and
  `pin_unjudged` (the pinned commit's two lists), and `lines`, the counts of each commit read.
- Each unit that counts is said by name on stderr, a unit not judged with why, under its
  commit's counts and the seconds of its derivation and receipts.
- Exit 0 answered; 2 a usage error, or a definition or units that cannot be read (the reason on
  stderr, and no line for that SHA and those after it).

### 8.4 The judging for a pin

`dll_lanes.py --judge SHA --tree DIR` runs the units of `SHA` no receipt judges and no other, in one
`bx --checks ci` call from the worktree `DIR`, as `scripts/postsubmit.sh` does: every unit runs
whatever fails, each ends as a receipt that names the call's log. It prints the line of `--reds`; 0
when every unit is judged then, 1 when not. `--plan` says how many would run, which, and the time
bx's timings give them, and runs nothing (it needs no `DIR`).

`dll_lanes.py --follow PINNED --tree DIR` is the one command of a service that keeps a pin: it
fetches main, judges its tip and the pinned commit, and prints what `--pick` of the two prints as
the last line of its stdout. A pinned commit's units are run once; after that a call runs what
main's tip moved. This is no step of a landing: no lane runs before `scripts/land.sh` (owner,
2026-12-05), and what runs here judges a commit that landed, for the pin.

- `DIR` is a worktree of the clone made for the judging alone, with a detached HEAD: it is checked
  out at each commit judged, since bx sends a checkout and a receipt binds to committed bytes. One on
  a branch, with changes, of another clone, or the one the program runs from is refused.
- One judging of a clone runs at a time. A second waits for the first, and then finds its
  receipts; with `--no-wait` it ends at once with exit 5.
- It ends with the process that started it, and its bx job ends a while after nobody waits for it.
- A unit the fleet did not measure twice at one digest is not run again for six hours, so a unit
  no machine can run is not asked for at every call; `--again` asks at once.
- A commit that cannot be judged (no bx, a worktree refused) keeps its units not judged, each
  counted as a red, and the pick is made of what is known.
