# The shipped C library: no source paths, its own name, a build a pinning repository reuses

Status: design, 2026-12-01. Nothing below is built. Section 3.1 is a measurement the main session
runs before any code of section 3 is written; its readings are added to this note.

## 1. What is asked

Three release-blocking debts of the open-debt register (owner, 2026-12-01: paid before the first
release), worked as one lane because they meet in one place, the build of the pico C library:

- **debt-capi-shipped-library-carries-source-paths.** Nothing keeps source paths and internal
  names out of a shipped library. Paid when the library build maps every source prefix (in tree
  and under a cargo git checkout of a pinned wz) to a neutral one from a list wz generates, the
  package check fails on any source path or configured internal name in the DLL, the import
  library and the headers, and the release DLL is shown to pass it.
- **debt-capi-package-library-name-fixed.** The Windows package names its library and its header
  as constants, so a product cannot ship the same checked package under its own names. Paid when
  the package build and its checks take the library name and the header set as inputs, a
  non-default name builds and passes them, and the default stays `wz_capi_pico`.
- **debt-capi-library-build-not-reusable-by-pinning-repo.** A product repository that pins wz and
  builds its own thin cdylib over `wz-capi-pico` cannot reuse what builds the shipped library.
  Paid when a pinning repository builds an equivalent library (same exports, imports and size
  check) from documented entry points, proved by a fixture that pins wz.

Renaming a built file reaches none of them: the import library and the DLL's export directory
record the name the linker was given, which is the cdylib target's `[lib] name`.

## 2. What exists (read on a9f74d0307)

### 2.1 How the shipped library is built

- **Windows package.** `build` of `scripts/lib/pico_windows_package.py` (line 1365) runs, for the
  release and the debug build (`NOSTD_BUILDS`, line 232), from `crates/`:
  `cargo rustc -p wz-capi-pico-lib --lib --target <triple> --no-default-features --features
  abi/<f>,... --profile capi-nostd --config .cargo/capi-nostd.toml --target-dir <dir>/pico-nostd
  -- -C link-arg=/Brepro -C link-arg=/PDBALTPATH:%_PDB%` (lines 1440 to 1446), with full debug
  information asked of both profiles (`DEBUG_INFO_ENV`, line 370). No `RUSTFLAGS` and no
  `--remap-path-prefix` reach it: the code generation flags are those of
  `crates/.cargo/capi-nostd.toml` (lines 27, 36, 51, 55) alone. The package carries
  `release/bin/<lib>.dll`, `.pdb` and `release/lib/<lib>.lib`, and the same under `debug/`
  (`copy_library`, line 1348). The Platform workflow uploads it as the artifact
  `pico-windows-package-<arch>-<form>`, kept 7 days (`.github/workflows/platform.yml` 1414 to 1421).
- **Linux package.** `scripts/lib/wz_package.py` builds the pico row with the row's own profile and
  configuration (`deploy/wz-config.toml` 815 to 816, `cargo_argv` line 1161) and ships the file
  through `llvm-objcopy --strip-debug` (`strip_debug`, line 1287), which keeps `.symtab`.
- **Size gate.** `case_build` of `scripts/lib/capability_cost_gate.py` (line 2555) builds the C
  library cases with `--profile capi-nostd` and no `--config`: it reads the configuration files
  itself (`case_config`, line 2366) and puts their flags into `CARGO_ENCODED_RUSTFLAGS` after the
  normalization of `scripts/lib/build_normalization.py`, which maps the checkout and the artifact
  root to `/wz` and the cargo home to `/cargo` (lines 115, 116, 179). That rule makes one commit
  measure the same on every host; it keeps the crate names (`/wz/crates/wz-session-core/src/...`)
  and neither package applies it.

### 2.2 Where the library and header names are fixed

- `LIBRARY = "wz_capi_pico"` (line 200) is read by the build, by `read_package` (line 1587, the
  size plan and judge), `measure` (1544), `size_features` (1757) and `test` (1905). The manifest
  states `libraries` already, and no reader uses it.
- `README.md` is copied as it is (`FIXED_FILES`, line 386) and names the DLL and its import library
  by file name (`crates/wz-capi-pico/package/README.md`, lines 8 to 273). The release notes and the
  notices are rendered and take the library names as an argument already (`render_notices`,
  `release_notes`).
- The header set is zenoh-pico's headers (the API a program includes, named by zenoh-pico), a
  rendered `zenoh-pico/config.h`, and `include/zext.h` (`EXT_HEADER`, line 383), which eight
  examples, `tests/c/package_check.c` and `tests/c/pico_app_transport.c` include by that name.
  `crates/wz-capi-pico/include/wz_capi_pico.h`, which the debt row names, is not in the Windows
  package.
- Neither package script makes a `.def` or a pkg-config file: the import library is lld-link's,
  from the target name.
- The split form's additional library imports the core by the literal name `wz_capi_pico`
  (`#[link(name = "wz_capi_pico", kind = "raw-dylib")]`,
  `crates/wz-capi-pico-ext/src/core_view.rs` 113, 157, 243), which no build input can change.

### 2.3 What a pinning repository would have to copy today

| Input | Where it is | Why its dependency does not give it |
|---|---|---|
| profile `capi-nostd` and its `package` tables | `crates/Cargo.toml` 465 to 520 | cargo applies the root workspace's profiles only |
| code generation flags, linker | `crates/.cargo/capi-nostd.toml` | reusable already, by path (`--config <file>`) |
| linker scripts | `capi-discard-unwind-tables.toml` 22, `capi-run-text.toml` 20 | named relative to `crates/`, rustc's directory for a member of wz's workspace only |
| SONAME, system import libraries | `crates/wz-capi-pico-lib/build.rs` 13 to 57 | `NAMED_SYSTEM_LIBRARIES` is a constant of that build script |
| the C runtime of an MSVC target | `crates/wz-capi-pico-lib/Cargo.toml` 63 to 64 | `c_library_runtime!` writes `extern crate wz_msvc_runtime` (`src/os/no_std_host.rs` 351 to 352), so the caller depends on it |
| features, limits, policies | `wz_config.py --resolve-build pico PRESET...` (line 8364) | reusable already, presets by path; the features are spelled `abi/<f>`, wz's own dependency key |
| lock, patches, toolchain | `crates/Cargo.lock`, `[patch.crates-io]` (`crates/Cargo.toml` 529), `rust-toolchain.toml` | a dependency's lock, patches and toolchain do not apply to its dependents |

## 3. debt-capi-shipped-library-carries-source-paths

### 3.1 Measurement, before any code

The main session runs this; nothing in it builds wz. M1 reads a DLL a hosted run built, the build
a release ships (the release workflow runs the same composite action).

```sh
# M1: the x64 release package of the newest green Platform run on main, from the main checkout
run=$(gh run list --workflow platform.yml --branch main --status success --limit 1 \
      --json databaseId --jq '.[0].databaseId')
m=$(mktemp -d)
gh run download "$run" -n pico-windows-package-x64-single -D "$m/zip"
unzip -q "$m"/zip/*.zip -d "$m/pkg"
p=$(ls -d "$m"/pkg/*/)
for f in release/bin/wz_capi_pico.dll release/lib/wz_capi_pico.lib debug/bin/wz_capi_pico.dll; do
  out="$m/$(echo "$f" | tr / _)"
  strings -a -n 4 "$p/$f" > "$out.ascii"
  strings -a -n 4 -e l "$p/$f" > "$out.utf16"
done
# The crate names of the library's own graph, both spellings, from the package's own features.
features=$(jq -r '.features | map("abi/" + .) | join(",")' "$p/manifest.json")
(cd crates && cargo tree -p wz-capi-pico-lib --no-default-features --features "$features" \
   --target x86_64-pc-windows-msvc -e normal,no-proc-macro --prefix none --format '{p}') \
   > "$m/graph.txt"
awk '{print $1}' "$m/graph.txt" | sort -u > "$m/crates.txt"
sed 'p; s/-/_/g' "$m/crates.txt" | sort -u > "$m/names.txt"
d="$m/release_bin_wz_capi_pico.dll.ascii"
grep -nE '[A-Za-z]:[\\/]|/home/|/Users/|runneradmin|[\\/]\.cargo[\\/]|registry[\\/]src|index\.crates\.io|git[\\/]checkouts|\.rustup|rustlib' "$d" > "$m/P1-host-paths.txt"
grep -nE '/rustc/[0-9a-f]{40}' "$d" > "$m/P2-toolchain-paths.txt"
grep -nE '[A-Za-z0-9_./\\-]+\.(rs|c|h|py|ld)\b' "$d" > "$m/P3-source-files.txt"
grep -noFf "$m/names.txt" "$d" | cut -d: -f2 | sort | uniq -c | sort -rn > "$m/P4-crate-names.txt"
grep -nE '_ZN[0-9]|_R[0-9A-Za-z_]{8,}|\$LT\$|[a-z_]+::[A-Za-z_]+' "$d" > "$m/P5-symbol-names.txt"
grep -nE 'unwrap|out of bounds|overflow|panicked|assertion' "$d" > "$m/P6-panic-texts.txt"
"$(rustc --print sysroot)"/lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-readobj \
   --sections --coff-debug-directory "$p/release/bin/wz_capi_pico.dll" > "$m/P7-sections.txt"
grep -rnE 'crates/|scripts/|\.rs\b|\.py\b|/home/|[A-Za-z]:\\' "$p/include" > "$m/H1-header-paths.txt"
grep -rnoFf "$m/names.txt" "$p/include" | cut -d: -f3 | sort | uniq -c | sort -rn > "$m/H2-header-names.txt"
wc -l "$m"/*.txt "$m"/*.ascii "$m"/*.utf16
```

When no green run of the last 7 days holds the artifact, `gh workflow run platform.yml -f
host=windows` makes one. P1 to P5 are read on the import library's and the two UTF-16 files too
(`d` set to each).

```sh
# M2: the Linux form as the Linux package ships it (the pico row's profile and configuration,
# then the package's strip), where the built file is readable after the build
cd crates
bx -- cargo build -p wz-capi-pico-lib --no-default-features --features "$features" \
   --profile capi-nostd --config .cargo/capi-nostd.toml --target x86_64-unknown-linux-gnu
so=target/x86_64-unknown-linux-gnu/capi-nostd/libwz_capi_pico.so
t="$(rustc --print sysroot)"/lib/rustlib/x86_64-unknown-linux-gnu/bin
"$t/llvm-objcopy" --strip-debug "$so" "$m/shipped.so"
"$t/llvm-readelf" -S "$m/shipped.so" > "$m/L-sections.txt"
"$t/llvm-nm" --defined-only "$m/shipped.so" > "$m/L-symtab.txt"
strings -a -n 4 "$m/shipped.so" > "$m/L.ascii"     # then P1 to P6 with d="$m/L.ascii"

# M3: what the graph holds that a pinning repository would not get from its dependency
for t3 in x86_64-pc-windows-msvc x86_64-unknown-linux-gnu; do
  for pkg in ring socket2 quinn-udp cc; do
    cargo tree -p wz-capi-pico-lib --no-default-features --features "$features" \
      --target "$t3" -e normal,build -i "$pkg" > "$m/M3-$t3-$pkg.txt" 2>&1
  done
done
```

What each reading decides:

| Reading | Non-empty means | Decides |
|---|---|---|
| P1 | the runner's checkout or cargo home is in the DLL | whether the package needs the remap at all |
| P3, P4 | source files and crate names ship: panic locations survive fat LTO and an aborting handler | whether 3.2 is enough or 3.3's stronger form is needed |
| P4 outside a path | a crate name in a message, a version string or a type name | a code change at that string, which the check of 3.4 then holds |
| P2 | the toolchain's own virtual root (`/rustc/<commit>`) ships | whether that root is in the generated list |
| P5 | symbol or type names ship | none expected in the DLL (exports only); on Linux, `L-symtab.txt` is Q4 |
| P6 | panic texts survive | nothing alone; read with P3 |
| P7 | the sections and the CodeView record | the PDB is named by file name (`/PDBALTPATH:%_PDB%`), no debug section is in the DLL |
| H1, H2 | repository paths or names in the headers' comments | the header edits of 3.5 |
| M3 | a patched package or a C compiler in the library's graph | whether 5.5 carries the patch table and the C flags |

### 3.2 The generated list and where it is applied

One generator, in `scripts/lib/build_normalization.py`, already the one rule of paths in measured
bytes: a ship rule beside the gate rule. Its inputs are `cargo metadata` of the build (manifest
path, package, features, target), `rustc --print sysroot` and `rustc -vV`; its output is one
`--remap-path-prefix=FROM=TO` for:

1. the directory of every package of the library's graph (the parent of its `manifest_path`): the
   workspace members, the path packages under `vendor/` and `third-party/`, the registry sources
   (`<cargo home>/registry/src/<index>/<name>-<version>`) and, for a pinning repository, wz's git
   checkout (`<cargo home>/git/checkouts/<repo>-<hash>/<rev>/crates/<name>`);
2. then the build's broad prefixes, for a path under no package (a build script's `OUT_DIR`, a
   generated file): the checkout, the artifact root, the target directory, the cargo home, the
   toolchain's sysroot and, when P2 is non-empty, `/rustc/<commit>`;

each to one fixed neutral root, the same for every entry and every host. The order is the one
`mappings` already proves (the last match wins, so a prefix another one starts with comes first),
so a package's own directory matches before any broad prefix and no crate's name survives. The C
flags are the same list as `-ffile-prefix-map` when M3 shows a C compiler in the graph.

The flags reach every crate of the library through a configuration file the generator writes into
the build's target directory (`target.'cfg(all())'.rustflags`, which cargo joins with the tables of
`capi-nostd.toml`; with `--target` they do not reach the build scripts, which do not ship). An
environment `RUSTFLAGS` would replace the configuration's flags, so it is not the channel. Every
build of a shipped C library takes the list:

- `pico_windows_package.py` `build`, release and debug;
- `wz_package.py` for the pico row;
- `capability_cost_gate.py` for the C library cases, after the flags it already merges, so the gate
  measures the file a deployer receives. That moves the committed figures of those cases and of
  the Windows rows of `deploy/pico_host_ceiling.json` once (the paths get shorter); the commit that
  applies the rule rebases them, as the gate rule's own text requires of a changed replacement;
- the pinning entry of 5.5.

### 3.3 If P3 shows panic locations

A map of each package's directory leaves the path inside the package (`<root>/src/session/tx.rs`):
no host, no crate name, still a file name. The debt's paid condition asks for the prefix map, and
the check of 3.4 reads a path under the neutral root as mapped, not as a source path. The stronger
form, every source file of the graph mapped to the neutral root alone, works on the pinned stable
toolchain (a `FROM` may be a whole file path) at one flag per source file; the flag that drops the
locations at the source (`-Z location-detail=none`) is nightly only. Which form the release takes is
Q2; the generator writes the stronger form as a second list of the same shape.

### 3.4 The check of a shipped file

A new `scripts/lib/shipped_names.py`, with a selftest, reads a file's bytes as ASCII and as
UTF-16LE and refuses:

- any `FROM` of the generated list (the test `build_normalization.leaked` already makes, over the
  longer list);
- any source-tree path under no neutral root: a drive or home prefix, `registry/src`,
  `git/checkouts`, `crates/<name>/`, a file name ending `.rs`, `.py` or `.ld`;
- any configured internal name: by default the package names of the library's graph in both
  spellings (`cargo metadata`), except the library's own name, plus the names of a file the caller
  passes (a product lists its own);
- in an ELF's `.symtab`, a defined symbol that is not exported, if Q4 rules that the Linux file
  ships without it.

It runs on the DLL, the import library and the `include/` tree of every package build (a refusal,
as `library_findings` is one now in `packaged`, line 1429), in `--test` on a zip, and on the
Linux pico file in `wz_package.py`. The PDB and the Linux debug file are outside it (Q1).

### 3.5 The headers

H1 is expected non-empty: comments of `zext.h` name repository files and the library (line 1606
`wz_config.py`, 1669 `crates/wz-capi-pico/examples/c/periodic.c`, 2904 `(wz_capi_pico)`). They are
rewritten to name what the package holds (`examples/periodic.c`, the core library), so the check
passes on wz's package and on one of another name. The word "wz" in the header's prose is the
framework's public name, not an internal name of wz's own build; whether a product may list it is
Q5.

## 4. debt-capi-package-library-name-fixed

`pico_windows_package.py --build` takes:

- `--library NAME`, default `wz_capi_pico`;
- `--manifest-path PATH` and `--crate PACKAGE`, the cargo workspace and the cdylib crate that is the
  library, default `crates/Cargo.toml` and `wz-capi-pico-lib`. The build reads the crate's cdylib
  target name from `cargo metadata` and refuses one that is not `NAME`: the name is the target's,
  never a file renamed after the link;
- `--ext-header NAME`, default `zext.h`: the file name of wz's own header in `include/`. zenoh-pico's
  headers are the API a program includes and keep their names.

What follows the arguments:

- the DLL, PDB and import library file names (`copy_library` takes the name already), and, through
  the link, the DLL name the export directory and the import library record;
- `README.md`, which becomes a template rendered with the library and header names, as
  `RELEASE-NOTES.md` is now; the notices and the release notes take the names already;
- the examples and the two test programs copied into the package, whose `#include "zext.h"` line
  is written with the header's name;
- the manifest: `libraries` (there already) and a new `headers` (`{"ext": NAME}`), format version 5;
- every reader (`read_package`, `test` and its compile line, `--size-plan`, `--size-judge`,
  `--release`) takes the names from the manifest; a version 4 manifest reads as the defaults.

Refused by name: `--form split` with a library name other than the default, since the additional
library imports the core by the literal name (2.2). `--measure` and `--size-features` build wz's
own library and take no name. No `.def` or pkg-config file exists to follow the name (2.2); one
added later is generated from the exports with it.

The non-default name is proved by the fixture of 5.6: the Platform workflow builds its package (x64,
single) with `--library` and the fixture's crate and runs `--test` on it (imports, exports, layout
pins, examples, the check of 3.4), and the selftest covers the renderings and the refusals with a
synthetic name.

## 5. debt-capi-library-build-not-reusable-by-pinning-repo

The rule: each input of the library's build has one definition in wz; a pinning repository names
it by path or calls it; wz's own library is built through the same entry points, so the two cannot
drift. A pinning repository's own files are its manifest, a build script of one call and a library
root of three items.

### 5.1 The profile in a configuration file

`[profile.capi-nostd]` and its `package` tables move from `crates/Cargo.toml` into
`crates/.cargo/capi-nostd.toml` (cargo reads `[profile]` from a configuration file, a named profile
and its `package` tables included). The table states every stable key itself (`inherits =
"release"`, then opt-level, debug, split-debuginfo, strip, debug-assertions, overflow-checks, lto,
panic, incremental, codegen-units, rpath), so neither wz's `ship` nor a product's `release` reaches
it. The commit that moves it names the file in every command that names the profile: the size
gate names none today (it keeps its own merge of the flags beside it), and
`scripts/lib/reduced-features-gate.sh` and the host bench are read there. A command that names
the profile without the file fails loudly (no such profile). wz's library stays the same bytes, and the size gate's
figures not moving is the witness of the commit that moves it.

### 5.2 Linker scripts by absolute path

The two configurations that add a linker script stop naming its path. Each sets a variable in
`[env]` with `relative = true` (resolved against the configuration's own directory, so it holds
wherever the file is read from), and the helper of 5.3 turns it into
`cargo:rustc-cdylib-link-arg=-Wl,-T,<absolute path>`, with `rerun-if-changed` on the script (what
`wz-capi-pico-lib/build.rs` lines 46 to 57 do now). `-fuse-ld=bfd` stays a flag. The ABI crate's
refusal of the discarding script beside `std` (`crates/wz-capi-pico/build.rs`) reads the variable,
and the size gate's reference link (`link_args`, `reference_build`) takes the scripts from it.

### 5.3 The build helper

`wz-cdylib-build` gains `emit_pico_library(lib_name)`: the SONAME (`emit_soname`), the system
import libraries of the pico graph (the list moves from `wz-capi-pico-lib/build.rs` into the
helper) and the linker scripts of 5.2. `wz-capi-pico-lib/build.rs` becomes that one call, and so is
a pinning repository's.

### 5.4 The library root

`wz-msvc-runtime` becomes a dependency of `wz-capi-pico` on MSVC targets, named only under the
macro's own cfg, and `c_library_runtime!` reaches it through `$crate`; `wz-capi-pico-lib` drops the
dependency. A build with `std` still never loads it, since nothing outside that cfg names it. A
library root is then three items, the same in wz and in a product:

```rust
#![cfg_attr(panic = "abort", no_std)]
extern crate abi;
#[cfg(panic = "abort")]
abi::c_library_runtime!();
```

### 5.5 The command that prints the resolved build

A new `scripts/lib/capi_library_build.py --print` takes the pinning repository's manifest path, its
cdylib crate, the target and the build's presets by path (profiles of wz's `configs/profiles/` or
the product's own fragments, resolved by `wz_config.build_of` as `--resolve-build` resolves them),
and prints the cargo command (the profile, the files of 5.1 and 3.2 by absolute path, `--target`,
the features spelled through the crate's own dependency key on `wz-capi-pico`, read from metadata
rather than assumed to be `abi`) and its environment (`WZ_LIMIT_*`, `WZ_POLICY_*`, the profile's
debug level). It finds wz through `cargo metadata` (the directory of the package `wz-capi-pico`),
so a git pin and a path pin work alike, and it refuses, by name:

- a crate that does not depend on `wz-capi-pico`, or whose cdylib name is not the one asked;
- a toolchain other than the pin of wz's `rust-toolchain.toml`;
- a package of the library's graph whose version or source differ between the product's lock and
  `crates/Cargo.lock` (an equivalent library needs the same graph; a lock is generated state, so it
  is checked, not shared);
- a package wz patches (`[patch.crates-io]`) in the graph, if M3 shows one there, until the same
  configuration file gives the patch table.

`pico_windows_package.py` and `wz_package.py` call its Python function for their own builds, so the
command a product runs and the one wz's release runs are one code path. It needs Python 3 and the
pinned Kconfig interpreter, as `wz_config.py` does now.

### 5.6 The fixture

`examples/pinned-library/`, a workspace of its own (an empty `[workspace]` table, as the images
under `deploy/` have) with its own lock: a manifest whose `[lib] name` is not wz's, a dependency on
`wz-capi-pico` and a build dependency on `wz-cdylib-build` by path (in this repository the path
stands for the git pin), the build script of 5.3 and the root of 5.4, and nothing else: no
`[profile]`, no `[patch]`, no `.cargo/`, no linker script. A lane (on Linux, and the Windows package
leg of section 4):

1. builds the fixture with the command 5.5 prints, and wz's own library with the same presets;
2. holds the two to the same exported names, the same imports and the size check of the same case,
   their texts equal up to the difference of the library names' lengths, and both to the check of
   3.4;
3. lints the fixture: the files above are all it has, its build script is the one call, its root
   the three items.

Whether the lane also builds it once through a git source (cargo fetching the checkout under test
by a `file://` URL, which exercises the remap of a cargo git checkout) is Q3; the generator's
selftest covers that layout either way.

## 6. Order of the work

Each commit names the debt it works toward; the repaying round closes the three in the ledger.

1. The measurement of 3.1, run by the main session; its readings added here.
2. debt-capi-library-build-not-reusable-by-pinning-repo, the foundations: 5.1 to 5.4. wz's library
   must not change by a byte; the size gate's figures are the witness.
3. debt-capi-shipped-library-carries-source-paths: 3.2 with its rebase of the C library figures,
   3.4, 3.5.
4. debt-capi-package-library-name-fixed: section 4.
5. debt-capi-library-build-not-reusable-by-pinning-repo, the rest: 5.5, 5.6 and its lanes.
6. A hosted run's release DLL shown to pass 3.4, then the ledger round.

## 7. Questions for the owner

- **Q1.** The package carries the PDB (the Linux package a debug file beside the library), which
  holds every function's name, crate paths included. Keep it in the package, ship it apart (a
  symbols artifact of the same run), or reduce it to public symbols?
- **Q2.** If panic locations ship (P3), is the map of each package's directory (crate-relative file
  names under a neutral root) the paid state, or the map of each file (no file names at all)?
- **Q3.** Does the fixture's lane also build once through a git source, or are the path pin and the
  generator's selftest enough?
- **Q4.** Does the shipped Linux library keep its `.symtab` (`--strip-debug` now) or ship with its
  exports only (`--strip-all`, the symbols in the debug file)?
- **Q5.** May a product list "wz" itself among its internal names? Then the prose of `zext.h` has to
  stop saying it, a larger rewrite than 3.5.
