# The shipped C library: no source paths, its own name, a build a pinning repository reuses

Status: built. The design is of 2026-12-01: the measurement of 3.1 is read (3.1.1) and the owner
ruled the questions of section 7 the same day. Sections 3 to 5 are built; the hosted runs on which
each debt's paid condition was read are listed under step 6 of section 6. Closing the three debts
in the store is the ledger round's, not this note's.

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
| profile `capi-nostd` and its `package` tables | `Cargo.toml` 465 to 520 | cargo applies the root workspace's profiles only |
| code generation flags, linker | `crates/.cargo/capi-nostd.toml` | reusable already, by path (`--config <file>`) |
| linker scripts | `capi-discard-unwind-tables.toml` 22, `capi-run-text.toml` 20 | named relative to `crates/`, rustc's directory for a member of wz's workspace only |
| SONAME, system import libraries | `crates/wz-capi-pico-lib/build.rs` 13 to 57 | `NAMED_SYSTEM_LIBRARIES` is a constant of that build script |
| the C runtime of an MSVC target | `crates/wz-capi-pico-lib/Cargo.toml` 63 to 64 | `c_library_runtime!` writes `extern crate wz_msvc_runtime` (`src/os/no_std_host.rs` 351 to 352), so the caller depends on it |
| features, limits, policies | `wz_config.py --resolve-build pico PRESET...` (line 8364) | reusable already, presets by path; the features are spelled `abi/<f>`, wz's own dependency key |
| lock, patches, toolchain | `Cargo.lock`, `[patch.crates-io]` (`Cargo.toml` 529), `rust-toolchain.toml` | a dependency's lock, patches and toolchain do not apply to its dependents |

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

### 3.1.1 Readings, 2026-12-01

M1 on Platform run 46359901659 (main fc2d85d5c4), package
`wz-capi-pico-0.1.0-host-peer-ext-windows-x64-nostd-fc2d85d5c4`, release DLL 1,461,760 bytes. The
debug DLL's lines were read from the same strings files; M3 ran in this lane's worktree on
3cf2c5de2c, with the package's own features, for both targets.

| Reading | Result |
|---|---|
| P1, P2, P3 | 0 in the release DLL (ASCII and UTF-16) and in its import library |
| P4 | no package name of the graph. The `wz-*` strings are the session ids of 13 SCE machines, `sce_rust_runtime::session_id!("wz-session-unicast")` (`crates/wz-session-core/src/drive.rs` 3595) and twelve more in the engine crates (`wz-app-link`, `wz-clock-quality`, `wz-reassembly-slot`, ...); and the file names `wz_capi_pico.pdb` and `.dll` (CodeView, export directory) |
| P5, P6 | the name tables the configuration reader matches (limits such as `MAX_QUERIERS`, policies such as `tx-expiry-keeps-session`): the configuration document's vocabulary (`deploy/wz-config.toml`). No symbol, no panic text |
| P7 | sections `.text .rdata .data .pdata .reloc`, no debug section; CodeView names `wz_capi_pico.pdb` alone |
| debug DLL | 110 lines of host paths (`D:\a\watching-zenoh\watching-zenoh\crates\...`, `C:\Users\runneradmin\.cargo\registry\src\index.crates.io-...\heapless-0.8.0\...`), 465 of `/rustc/<commit>/library\...`, 892 source file names, 74 panic texts. Generated sources are named through `..`: `crates\wz-codecs/../../out/wz-codecs/decl_subscriber.rs` |
| PDB (43.6 MB) | 387 lines of host, runner, crate and toolchain paths, among them the linker's command line (`/DEF:`, `/LIBPATH:`, `/OUT:`, `/IMPLIB:` under `D:\a\...\crates\target\pico-nostd\...`) |
| H1 | 4 lines: `zenoh-pico/config.h` 329 (`scripts/lib/wz_config.py`, `deploy/wz-config.toml`, written by the renderer), `zext.h` 11 (`scripts/lib/drop_in_header_gate.py`), 1606 (`wz_config.py`), 1669 (`crates/wz-capi-pico/examples/c/periodic.c`) |
| H2 | 0 |
| M3 | `ring` and `quinn-udp` are not in the graph, `socket2` and `cc` print nothing (normal and build edges): no package wz patches and no C compiler. The graph is 48 packages on x64 Windows and 46 on x64 Linux (`windows-link`, `windows-sys` and `wz-msvc-runtime` on Windows only, `libc` on Linux only): the wz crates, the `sce-*` path packages of `vendor/sce` and crates.io packages |
| M2 | not read: the one-crate build ran on a bx host and its file stayed there. The Linux `.symtab` (Q4) is still unmeasured |

What the readings change:

- The release DLL carries no path: fat LTO with an aborting panic handler drops every location.
  There the remap is a guard and the check of 3.4 is what holds it.
- The package is not clean: its debug DLL and both PDBs ship in the same zip and carry every
  path. The remap is needed for the debug build, and it cannot reach the linker's command line in
  the PDB, which names the target directory. That makes Q1 the first decision of this debt.
- A remap matches a path by its leading components as the compiler sees them, so
  `crates\wz-codecs/../../out/...` maps under the including package's root and keeps the generated
  directory, which is named after the crate. 21 files include SCE-generated sources as
  `concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/<crate>", ...)` (3.2, the generated sources).
- The leaks a program can see in the release DLL are the header comments (H1, 3.5) and the SCE
  machines' session ids (P4, 3.6). The configuration vocabulary (P5, P6) is the contract the
  configuration document states, not an internal name.
- 5.5 needs no patch table and no C flags for this graph; it still refuses a patched package, so a
  later graph that gains one is told.

### 3.2 The generated list and where it is applied

One generator, in `scripts/lib/build_normalization.py`, already the one rule of paths in measured
bytes: a ship rule beside the gate rule. The owner ruled the per-file form (Q2): every source file
the library is compiled from is mapped to one neutral name, so no host, no crate and no file name
survives. Its inputs are `cargo metadata` of the build (manifest path, package, features, target)
and `rustc -vV`; its output is one `--remap-path-prefix=FROM=TO` for each spelling under which the
compiler reads a source file:

1. every `.rs` file under the directory of each package of the library's graph, by its absolute
   path: the workspace members, the path packages under `vendor/` and `third-party/`, the registry
   sources and, for a pinning repository, wz's git checkout under the cargo home;
2. the same files of each workspace member also by their path relative to the workspace root,
   the spelling cargo hands the compiler for a member (the debug DLL's relative names, 3.1.1);
3. every file of the SCE-generated directory a package includes, by the spelling of its includes,
   `<package directory>/../../out/<package>/<file>`: a remap compares leading path components as
   the compiler sees them, `..` included, so only that spelling matches (3.1.1);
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
`ShipNames` reads a shipped library's paths back as the gate's rule writes them (a name or a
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
(128 KiB a string). The generator writes them into an argument file and passes the compiler one
flag, `@<target dir>/wz-ship-remap-<sha256 of the list>.args`; the content in the name makes cargo
rebuild when the list changes, which it would not notice in the file. The flag reaches every crate
of the library through a configuration file the generator writes beside it
(`target.'cfg(all())'.rustflags`, joined by cargo with the tables of `capi-nostd.toml`; with
`--target` it does not reach the build scripts, which do not ship), or, in the size gate, after the
flags it merges. An environment `RUSTFLAGS` would replace the configuration's flags, so it is not
the channel. Every build of a shipped C library takes it:

- `pico_windows_package.py` `build`, release and debug;
- `wz_package.py` for the pico row;
- the pinning entry of 5.5;
- every size case the measurement gates build (`capability_cost_gate.case_build`, read by the size
  gate, the size ledger, the inline-copies gate and the capacity-text gate), so the library they
  measure is the one that ships, in one build.

A case builds in a target directory of its own; the rule maps that directory as the target's
(`_target`), and the case names its target, the host's own too, as every build of a shipped C
library names it (`capi_library_build.target_args`), so its files are under `<target>/<profile>`
and its bytes are those of the shipped build's. The measurement gates place each
byte by the source path its line table names, which the rule takes away; they read the paths back
through the rule's inverse (`ShipNames`, carried by the case's plan as `CaseBuild.names`), which
gives the path a build by the gate's rule would hold. A name or a token the rule did not give
refuses the reading, by name, so no byte is owned by no area. A case build whose compiler does not
read the rule's argument file last is refused (`refuse_unshipped`).

No C compiler is in the graph (M3), so no `-ffile-prefix-map` list is passed; the generator gives
one from the same entries when a later graph has one.

### 3.3 What ships, and what is kept apart

The owner ruled (Q1, Q4) that no debug information ships:

- **Windows.** The package carries, for each build, the DLL and its import library; the PDBs leave
  the package. `--build` writes them beside the zip as a symbols archive of the same run
  (`<name>.symbols.zip`, with its own `.sha256` line and the package's name and commit in a manifest
  of its own), which the workflows upload as an artifact of their own and a crash dump is read
  against. The DLL still names its PDB by file name (`/PDBALTPATH:%_PDB%`), which is how a debugger
  finds the kept file. The package's manifest drops the `.pdb` rows; its format version moves.
- **Linux.** The shipped pico library loses `.symtab` as well as its debug sections
  (`llvm-objcopy --strip-all`; its `.dynsym`, the exports, stays), and the debug file the package
  entry already writes beside it (`DEBUG_SUFFIX`) leaves the package for the same kept archive.

The debug DLL still ships, so it is built with the list of 3.2 as the release one is.

### 3.4 The check of a shipped file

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
  passes (a product lists its own);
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

It runs on every file the package ships under `bin/` and `lib/` of each build and on the
`include/` tree (a refusal, as `library_findings` is one now in `packaged`, line 1429), in `--test`
on a zip, and on the Linux pico file in `wz_package.py`.

No file a package ships holds a name of the core (owner, 2026-12-04): `core_name_findings` reads
each by the three rules of a consumer's release check (`CORE_NAME_RULES`: `wz` as a word in either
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
ships (`licence` in the manifest), whose files are read for their names alone. The Windows packager
refuses such a package when it makes it, and `--test`, `--verify` and `--release` find one
(`package_core_name_findings`).

### 3.5 The headers

H1 found four lines: `zenoh-pico/config.h` 329, which `wz_config.py`'s renderer writes, and
`zext.h` 11, 1606 and 1669. They are rewritten to name what the package holds (the build
statement, `examples/periodic.c`); `zext.h` 2904 names the library `(wz_capi_pico)` and is rewritten
as "the core library", so a package of another name carries no foreign one. `zext_*` stays the
contract name of wz's own doors (owner, Q5), and the header's prose keeps naming wz.

### 3.6 The `wz-*` strings of the release DLL, one by one

| String | What it is | Class |
|---|---|---|
| `wz_capi_pico.dll`, `wz_capi_pico.pdb` | the library's file name in the export directory and the CodeView record | the library's own name; follows `--library` (section 4) |
| limit names (`MAX_QUERIERS`, `PICO_LEASE_MS`, ...), policy names (`tx-expiry-keeps-session`, ...), `status-only`, `last-value` | the tables the configuration reader matches a document's keys and values against | public: the configuration document's contract (`deploy/wz-config.toml`, `deploy/wz-config.schema.json`, shipped in the package as `config/config.schema.json`) |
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
  turns on, a profile kept in the shipping repository (`<ID>.conf`), read and refused as a
  registered profile is, by the one module every build takes a profile through
  (`scripts/lib/profile_input.py`, docs/target-build-contract.md T13), which says how a run on
  another machine is given the file. wz's own defaults are zenoh-pico's, so which extensions a
  shipped library carries is that repository's input, as its name is. The manifest names the file
  and the digest of its bytes (`profile_file`), and that repository holds the library's C ABI to
  baselines of its own (docs/design/capi-abi-baseline.md section 12);
- `--product-version MAJOR.MINOR.PATCH`, default none: the version the one library's DLL is named
  and versioned by, `<NAME>-<major>.dll` from 1.0 on and `<NAME>-0_<minor>.dll` before it, in place
  of the ABI major's `<NAME>-<abi major>.dll` (zext-conventions V5). It must be the version of
  `--crate`, which the package's name and its release tag carry, and the split form refuses it.
  The core's build is given it (`WZ_CAPI_PICO_PRODUCT_VERSION`), so the DLL's version resource
  states it and the file name; the manifest states it as `product_version`, beside `core`'s ABI
  major and revision;
- `--rust-toolchain MAJOR.MINOR.PATCH`, default none: the release of Rust the package is built with in
  the place of the one wz's `rust-toolchain.toml` pins, to judge the library another compiler makes. It
  must be installed with the standard library of each width, and one that is not is refused by its
  name; nothing is installed and no other is taken. The manifest states the compiler that built the
  package and the pinned one (`toolchain.rustc`, `toolchain.rustc_of_tree`) and, where they differ, that
  it is `made_for` `judging`, which `--release` refuses. With the option `RUSTUP_TOOLCHAIN` is not read;
  without it a compiler that is not the pinned release is refused, that variable's too.

What follows the arguments:

- the DLL, PDB and import library file names (`copy_library` takes the name already), and, through
  the link, the DLL name the export directory and the import library record;
- the package's own name, which begins with the library's, `_` written `-` (`wz-capi-pico` for
  the default), and so the package's directory, its zip, its `.zip.sha256` and its symbols' zip.
  `--verify`, `--test` and `--release` hold the manifest's `name`, the zip's top directory and
  the zip's file name to the name the manifest makes it (`name_findings`);
- `README.md`, which becomes a template rendered with the library and header names, as
  `RELEASE-NOTES.md` is now; the notices and the release notes take the names already;
- the examples and the two test programs copied into the package, whose `#include "zext.h"` line
  is written with the header's name;
- the manifest: `libraries` (there already) and a new `headers` (`{"ext": NAME}`), format version 5;
- every reader (`read_package`, `test` and its compile line, `--size-plan`, `--size-judge`,
  `--release`) takes the names from the manifest; a version 4 manifest reads as the defaults;
- the version: the package is the product of the crate that builds it (the pinning crate `--crate`
  names, `wz-capi-pico-lib` by default), so its name and its manifest's `version` are that
  crate's version. Format version 6 states beside it the wz it was built over, `wz`
  (`{"abi_revision": N, "commit": SHA}`, the ABI crate's `WZ_CAPI_PICO_ABI_REVISION` and this
  checkout's commit), and the crate itself, `crate` (`{"name": PACKAGE, "manifest": PATH}`, the
  path of its workspace's manifest from this checkout). `--test` reads the internal names the
  check of 3.4 refuses from that crate's graph, so a pinning repository's package is judged by
  its own graph and not by wz's (owner, 2026-12-02).

`--ext-library NAME`, default `zext_pico`, names the split form's additional library: its build is
told the core's name (`WZ_CAPI_PICO_CORE_NAME`), which its imports from the core name, and it is
linked again under its own, as the one library is (docs/capi-pico-additional-library.md).

The licence is an input too, and the build refuses without it: `--license-file PATH` (once or more;
each ships at the package's root under its own name), `--notice-name NAME` (how the notices name
the library), `--spdx-id EXPRESSION` and `--copyright TEXT`, which replace the values of the
`SPDX-License-Identifier` and `SPDX-FileCopyrightText` tags of every text of the core the package
ships. The packager ships no licence of its own: the core's packages are made with the core's
licence named the same way (`.github/actions/pico-windows-package/action.yml`), and the notices
leave out the crates of the core's workspace, which are the library itself. `--measure` and `--size-features` build wz's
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

`[profile.capi-nostd]` and its `package` tables move from `Cargo.toml` into
`crates/.cargo/capi-nostd.toml` (cargo reads `[profile]` from a configuration file, a named profile
and its `package` tables included). The table states every stable key itself (`inherits =
"release"`, then opt-level, debug, split-debuginfo, strip, debug-assertions, overflow-checks, lto,
panic, incremental, codegen-units, rpath), so neither wz's `ship` nor a product's `release` reaches
it. The commit that moves it names the file in every command that names the profile: the size
gate names none today (it keeps its own merge of the flags beside it), and
`scripts/lib/reduced-features-gate.sh` and the host bench are read there. A command that names
the profile without the file fails loudly (no such profile). wz's library stays the same bytes, and the size gate's
figures not moving is the witness of the commit that moves it.

The file also gives every target `-C panic=abort` (`target.'cfg(all())'.rustflags`), beside the
profile's `panic = "abort"`. cargo chooses a dependency of a `[target.'cfg(panic = "abort")']`
table by `rustc --print cfg` under the target's flags and never by a profile, and the crates that
link the runtime of a library without `std` only where nothing unwinds name it in such a table
(`wz-capi-pico-ext`'s `wz-cdylib-runtime`, that crate's `wz-msvc-runtime`), so a build that unwinds
does not carry them. This is part of the contract a pinning repository takes: it builds the library
with the file named, and an environment `RUSTFLAGS`, which replaces the file's flags, leaves those
crates out and the build fails to resolve them, where it used to build.

### 5.2 Linker scripts by absolute path

The two configurations that add a linker script keep naming it by its path from wz's `crates/`,
which is where cargo runs the linker for a member of wz's workspace, so wz's own builds and the size
gate's reading of those flags (`link_args`, `reference_build`, `link_findings`) do not change. A
pinning repository's linker runs in its own workspace, so `capi_library_build.py` (5.5) renders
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
  `Cargo.lock` (an equivalent library needs the same graph; a lock is generated state, so it
  is checked, not shared);
- a package wz patches (`[patch.crates-io]`) in the graph, if M3 shows one there, until the same
  configuration file gives the patch table.

**The form.** On GNU/Linux the library is released in one form, `RELEASE_FORM`: relative relocations
packed, unwind tables discarded, the run's code laid out together, each a configuration file
(docs/c-abi-size-diet.md T6, T7; docs/size/win-budget/rss.md section 5.4). `--release-form` names them
all, and `--without NAME` leaves one out; a build that composes its own command takes the same files
from `release_configs(target, out_dir, without)`. The size gate's release cases take the same list,
so what a pinning repository ships and what the gate measures are one form. A build that names
`capi-nostd.toml` alone has the profile and not the form: a pinning repository's library built so,
read 2026-12-11, held 236K of unwind tables and 63K of unpacked relocations. The reference such a
library is measured against is built alike (`reference_form`: linker arguments and C flags).
A library whose features are not those of wz's own list runs other code, so its repository lays it out
by its own list: link it in the form without one (`--without capi-run-text`), run the repository's
programs on it under `run_text.py trace`, write the list with `run_text.py make`, and link it again by
`--run-text LIST` (`release_command(..., run_text_list=LIST)`), which compiles no dependency again. The
Windows package takes the same list (`pico_windows_package.py --run-text LIST`).
`--form-of LIBRARY` reads the linked file back: the oldest glibc that loads it, and a finding for
each configuration that did not reach it, since a linker that drops one ends 0.

**The lock.** A pinning repository's lock starts from `Cargo.lock` (copied over its own, then
`cargo metadata`), and starts again so on every pin move: cargo keeps the seeded version of every
package the crate reaches. Cargo resolves a lockfile with the crate's own features, not the build's,
so the crate declares a feature that is never built, `wz-lock`, naming the ABI crate's own
`pinning-lock`, which reaches every other feature of the ABI crate; without it the first pinned run
resolved thiserror, syn and others at newer versions than wz's, never written to the lock. The list
of features is the ABI crate's alone: a pinning repository that listed them itself fell behind the
first time wz added one. The printed build is `--locked`, `--print` refuses a `wz-lock` that does
not name `pinning-lock` and a `pinning-lock` that misses a feature (`wz-capi-pico` names it
`refused` for its documentation sets, as no build holds it), and a package wz patches cannot reach a
dependent (its build is refused).

`pico_windows_package.py` composes its builds with `cargo_command`, and `wz_package.py` builds the
library of a GNU/Linux platform in the form `form_items` gives, the one the size gate's release cases
and `--release-form` read, less the packed relocations where the platform cannot have them
(`wz_package.packed_relocs_refusal`): they need glibc 2.36, so the platform's row states the oldest
glibc its devices run (`libc_floor`; the aarch64 board wz packages for runs 2.35, and a row that states
none is not assumed to have it), and a probe link shows the platform's linker writes them. So the form
wz's package ships and the form the gate measures are one list; on any other target the form is
empty and the package's build is its profile's alone. It needs Python 3 and the pinned Kconfig
interpreter, as `wz_config.py` does now.

### 5.6 The fixture

`examples/pinned-library/`, a workspace of its own with its own lock, whose one member is the
library's crate, `library/`: a manifest whose `[lib] name` is not wz's, a dependency on
`wz-capi-pico` and a build dependency on `wz-cdylib-build` by path under `wz/` (in this repository
the path stands for the git pin), the build script of 5.3 and the root of 5.4. A pinning repository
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

The lane also builds it once through a git source (owner, Q3), so the remap of a cargo git
checkout is exercised, not only the generator's selftest of that layout. Two things a pinning
repository meets there, both measured on the first run (one process, 20 GB it could not give back,
25 minutes, all before any build):

- cargo's built-in git (libgit2) fetched the whole repository and indexed it in memory. The git
  program fetches the same objects in a fraction of the memory, so the fixture's
  `.cargo/config.toml` says `net.git-fetch-with-cli = true`, which a pinning repository copies, and
  the leg also runs cargo with `CARGO_NET_GIT_FETCH_WITH_CLI=true`.
- a git dependency has cargo fetch every submodule of the commit, recursively, with no way to say
  otherwise, and this repository's include SCE's own (an HTTP library, a JavaScript engine and its
  conformance suite, tens of thousands of files), none of which the library reads. The leg's git
  source is therefore a snapshot made with the git program (`pinned_library_gate.git_source`): a
  depth-1 bare repository of `HEAD` whose one commit is `HEAD`'s tree with only the submodules a
  package of the library's graph lies under (`vendor/sce`), each a depth-1 bare repository of its
  pinned commit without submodules of its own, named in a `.gitmodules` by its local URL. A graph
  package under a submodule of a submodule is refused by name. A pinning repository that pins wz's
  published commit fetches every submodule today; making that fetch smaller is wz's to decide (a
  release branch without the SCE submodule's own, or the runtime crates published apart).

## 6. Order of the work

Each commit names the debt it works toward; the repaying round closes the three in the ledger.

1. The measurement of 3.1, run by the main session; its readings added here.
2. debt-capi-library-build-not-reusable-by-pinning-repo, the foundations: 5.1 to 5.4. wz's library
   must not change by a byte; the size gate's figures are the witness.
3. debt-capi-shipped-library-carries-source-paths: 3.2 to 3.6.
4. debt-capi-package-library-name-fixed: section 4.
5. debt-capi-library-build-not-reusable-by-pinning-repo, the rest: 5.5, 5.6 and its lanes.
6. A hosted run's release DLL shown to pass 3.4, then the ledger round. Read on 2026-12-08:
   - **source paths.** Platform run 47740171324 (main bcdccde0ca), `package-windows` x64 single
     (job 146418678746) and x86 single (job 146418678830): `release/bin`, `release/lib`,
     `debug/bin`, `debug/lib` and `include` each "holds no path of a build and no internal name:
     PASS". Platform run 47994178989 (main 88c2ab6ef5) reads the same five lines PASS for x64
     single (job 147233381186, step 4) and for the pinning repository's package (job
     147233381297).
   - **library name.** `package-windows-pinned-library` (the package of `pinned_pico`, built from
     the fixture's crate) green on Platform runs 47725216179, 47735287512, 47740171324 and
     47994178989 (main 88c2ab6ef5, job 147233381297): the manifest, imports and exports, the DLL
     name both import libraries record, the layout pins, every example and the no-heap ratchet,
     each under the fixture's names. Its two reds between the last two were not of the name: run
     47779114505 failed the no-heap ratchet (`nostd-mt-subscriber`, an allocation after open),
     run 47816658022 refused a core name in `examples/config_file.json5`, which the package of
     wz's own name refused alike.
   - **pinning repository.** Layer C1pl green on nightly run 47775651872 (main e9e0533bc8, job
     146482178273): the fixture against wz's own library, PASS from the path pin and from the git
     source.

## 7. The owner's rulings, 2026-12-01

- **Q1.** The PDBs and the Linux debug files are not in the shipped package; they are kept apart
  and a crash dump is read against them (3.3).
- **Q2.** Panic locations: the per-file map, so file names go too (3.2).
- **Q3.** The fixture is also built once from a git source (5.6).
- **Q4.** The shipped Linux library has no `.symtab` (3.3).
- **Q5.** `zext_*` stays the contract name (3.5).
- The `wz-*` strings are classified one by one (3.6).

## 8. The DLL lanes of a commit, for a pinning repository's pin

A repository that pins wz and ships the DLL moves its pin to a newer commit of wz when that
commit's DLL lanes hold fewer reds than the pinned commit's, a lane not judged counted as a red, and
keeps moving it until they are all green (owner, 2026-12-09, 2026-12-11). Which lanes are the DLL's is derived, never listed:
`scripts/lib/dll_lanes.py` derives them from the DLL's crate closure by the definitions of the
commit it is asked about, so a lane added, split or moved to another job is counted from the
commit that makes the change on.

### 8.1 The derivation

1. **The builds.** The shipped library is `wz-capi-pico-lib` (`pico_windows_package.LIB_CRATE`)
   over the ABI crate, under the name its repository gives it; the name changes no crate of the
   graph. Its features are those of a profile of the pico ABI, resolved as `--build` resolves
   them: the profiles of wz's release (`RELEASE_PROFILES`) and every profile of both threading
   arms (`THREAD_ARMS`), which hold `host-peer-all`, the build with every extension on that a
   shipping repository's own profile is a subset of.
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
gitlink no such repository holds (a pinning repository's clone fills only the submodules it
builds) is read from the machine's one store of them (`~/.cache/wz-gitlinks/store.git`), fetched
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
clone whose receipts count (8.4), prints one JSON line for each `SHA`, in their order, that a pinning
repository reads:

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
