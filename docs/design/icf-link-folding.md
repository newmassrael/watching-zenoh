# Identical code folding at the link

Status: reference, 2026-12-03.

The acceptance criteria of identical code folding and the facts they rest on, read at
`027519cb22`; the fold is taken for the two MCU binaries of section 10. Scope: the per-crate copies of `alloc`'s growth routines that D7
section 8 (`docs/design/d7-one-body-helpers.md`) handed to the link stage, and identical code
folding (ICF) of the images in general. Every reading is of an
image the size gate had already built, read with `nm`, `objdump` and `readelf`, or of a tool's
own documentation, each named beside it. The sizes the criteria are judged by are measured by the
main session (section 8).

## 1. What the lane was handed

D7 section 8 left `<alloc::raw_vec::RawVecInner>::finish_grow`, 7 copies and 926 bytes past the
largest in the twin, to "the link stage's identical-code folding lane (which folds the
byte-identical copies)". ICF merges two input sections when their bytes are equal and their
relocations name the same targets or targets folded together, so the lane's first question is
whether the copies are byte-identical at all, and its second whether a linker that folds can link
the images at all without losing what the images already gained at the link.

## 2. What links each image today

| image | its ruler | linker today | ICF in that linker | read from |
|---|---|---|---|---|
| `pico-api-coop-nostd`, `pico-client-coop-nostd` (Linux, `capi-nostd`) | the size gate's Berkeley `size` text (`scripts/lib/capability_cost_gate.py`) | GNU ld 2.42 through `cc -fuse-ld=bfd` | none | `crates/.cargo/capi-discard-unwind-tables.toml` names `-fuse-ld=bfd`; the gate links every case with GNU ld and refuses a library whose `.comment` names another linker (`docs/c-abi-size-diet.md`, "One linker for both arms"); the gate's two builds of 2026-12-03 carry only `GCC: (Ubuntu 13.3.0-6ubuntu2~24.04.1) 13.3.0` and `rustc version 1.97.0` in `.comment`; `ld.bfd --help` lists no `--icf` |
| the Windows DLL, x64 and x86 | the Windows library's size reading | `rust-lld` as `lld-link` | `/OPT:ICF` | `crates/.cargo/capi-nostd.toml`, `[target.x86_64-pc-windows-msvc]`; whether the link line already asks for it is measurement M3 |
| the MCU binaries on `cortex-m-rt` (`deploy/mcu-*`, Layer Q) | Layer Q's absolute `.text` | `rust-lld` (LLD 22.1.6 in the pinned 1.97.0) | `--icf=all`, `--icf=safe`, `--keep-unique`, `--print-icf-sections` | the rustc book of 1.97.0, `platform-support/arm-none-eabi`: "By default, the lld linker included with Rust will be used"; `rust-lld -flavor gnu --version`; `ld.lld --help` |
| the Zephyr kit images (`deploy/zephyr-*`), wz as a static library | the kit lane's image reading | the Zephyr SDK's GNU ld (2.43.1 in SDK 1.0.1) | none | the SDK's `cmake/zephyr/gnu/generic.cmake:6` `set(LINKER ld)`; `arm-zephyr-eabi-ld.bfd --help` lists no `--icf` |

Gold (`ld.gold`, binutils 2.42, gold 1.16) has `--icf [none,all,safe]`, `--keep-unique` and
`--print-icf-sections`; mold 2.30.0 has `--icf=[all,safe,none]`; LLD 18.1.3 and the toolchain's
LLD 22.1.6 have `--icf=all|safe|none` and `--keep-unique` (each read from its `--help`).

## 3. The `finish_grow` copies are not identical

In the gate's twin build of 2026-12-03 the seven copies are 152, 152, 152, 154, 154, 162 and 170
bytes. Three of 152 bytes, disassembled side by side: the `wz_capi_port` and `wz_capi_coop`
copies are equal up to their sixth instruction and differ there, and the `wz_runtime_posix` copy
differs from both from its fourth:

| copy (instantiating crate) | instructions 6 and 7 |
|---|---|
| `wz_capi_port` | `shl $0x4,%r14`, `shr $0x3c,%rcx` |
| `wz_capi_coop` | `shl $0x5,%r14`, `shr $0x3b,%rcx` |
| `wz_runtime_posix` | `mov %r8,%rax`, `mul %rcx` |

The first two copies have an element size put into them as a constant (16 and 32 bytes), and the
third multiplies by a size it is handed. Bytes that differ are not folded by any linker, so ICF does not take these copies. They
leave the image only with D7 section 9's change, which takes the growing vectors out.

## 4. What ICF could take at all, read from the images

The estimate: each function of `.text` disassembled (`objdump -d -w --no-show-raw-insn`), a
jump inside the function written as its offset from the function's start, a RIP-relative operand
written as the address it reaches, and every other target kept as the address it names. Functions
whose texts are then equal are one group, and a group of n functions of s bytes (to the next
function's start, padding included) would save (n - 1) * s. It is one pass: a linker iterates, and
two functions that differ only in calling two copies it folds become equal in a later round, so the
figure is a floor of what `--icf=all` folds. It is read on x86-64 alone.

| image (gate build, 2026-12-03) | `.text` | functions | groups | one-pass bytes | in a group with an exported C entry point | address stored in data (vtables) | neither | with every exported symbol kept unique |
|---|---|---|---|---|---|---|---|---|
| twin (`pico-api-coop-nostd`) | 599,932 | 1,901 | 67 | 3,321 (0.55 %) | 864 | 2,144 | 313 | 2,729 |
| client (`pico-client-coop-nostd`) | 188,424 | 874 | 17 | 880 (0.47 %) | 336 | 496 | 48 | 544 |

Most groups are bodies of 16 bytes kept out of line as trait methods or drops (`EventSink`
defaults, `drop_row` of a type with nothing to drop, getters of one field). Exported C entry points fall in 17 of the twin's groups, for example
`_z_rc_strong_count`, `z_query_loan` and `z_slice_loan`; `z_clock_elapsed_ms`,
`z_time_elapsed_ms` and `zp_batch_flush`; `ze_serialize_int8` and `ze_serialize_uint8`.

## 5. Whose code depends on a function's address

- **Rust.** A function has no identity a Rust program may rely on: `core::ptr::fn_addr_eq`
  (1.97.0) says the comparison "May return true unexpectedly, in cases where functions are
  equivalent". No crate of the workspace calls `fn_addr_eq`, and the `ptr::eq` and
  `ptr::addr_eq` a search of the image's crates finds compare data (for example
  `wz-capi-coop/src/engine/group.rs:1724`, `engine/direct.rs:144`, `:4542`, `:8263`), and a
  vtable is data, so folding functions moves neither. Folding data is a separate request
  (`--ignore-data-address-equality`), which this lane does not make.
- **C.** The exported entry points are C functions, and C holds two different functions to compare
  unequal; mold's manual states it: "It is guaranteed in C and C++ that two pointers pointing two
  different functions will never be equal, but `--icf=all` breaks that assumption". So every
  symbol of the dynamic symbol table keeps an address of its own, by `--keep-unique` for each or by
  a mode that treats the dynamic symbols as address-significant (measurement M1 reads which).
- **`--icf=safe`** folds only what the objects say is never address-taken, from their
  `.llvm_addrsig` sections (mold's manual: with a compiler that writes none it "can't optimize at all"). The pinned
  toolchain's prebuilt `libcore` for `x86_64-unknown-linux-gnu` and for `thumbv7m-none-eabi`
  carry no `.llvm_addrsig` section (`readelf -S`), so the safe mode is expected to fold nothing
  from Rust code; M1 and M2 read it.

## 6. Rust's side: no compiler flag

The build compiler is stable 1.97.0 (`rust-toolchain.toml`). ICF is a linker's, asked for with
`-C link-arg`: `-Wl,--icf=all` through the C compiler for the Linux library, `--icf=all` to
`rust-lld` for the MCU targets, `/OPT:ICF` to `lld-link`. No `-Z` option and no nightly
compiler is needed for it. Merging functions in the compiler (LLVM's function merging on its IR) is
a different mechanism, and would not take section 3's copies either: what differs between them is
a constant the optimizer put into each.

## 7. What a linker change costs the Linux library

The Linux library is linked by GNU ld because two size steps need it:

- T7, the unwind tables of the prebuilt `core` and `alloc` discarded by a link script, 32.8K in
  the no_std form. Only GNU ld honours the discard: LLD 22.1.6 kept `.eh_frame` and mold refuses a
  `SECTIONS` script (`docs/c-abi-size-diet.md`, T7, "Compatibility").
- T6, relative relocations packed (DT_RELR), 37.7K in the no_std form, which needs GNU ld 2.38 or
  lld 15 (`docs/c-abi-size-diet.md`, T6). Gold 1.16's `--help` names no
  `pack-relative-relocs`.

Against a fold of at most about 3.3K (twin) and 0.9K (client), lld loses T7 and gold loses T6:
each change costs the library roughly ten times what ICF would save it. The Zephyr images are
linked by the kit's own toolchain, whose GNU ld has no ICF, and changing a kit's toolchain is not
this lane's to decide.

## 8. Acceptance criteria

- **A1, the ruler.** An image is judged by its own gate's reading of the whole image as it is linked:
  the size gate's text for the Linux library, Layer Q's `.text` for an MCU binary. A fold counts
  only when that reading falls.
- **A2, the linker.** The size diet is held on the MCU images alone; the Linux library and the
  Windows DLL are not held to a size by it (main session, 2026-12-03). So ICF is taken only in the
  linker an MCU image already links with, `rust-lld` for the `cortex-m-rt` binaries. The Zephyr
  images keep the kit's GNU ld, which has none; the Linux library and the DLL change nothing here.
  The MCU C library (`wz-capi-pico` as a staticlib) is linked by the linker of the program
  that links it, so whether it folds is that link's choice, not wz's.
- **A3, addresses.** An image that exports C entry points takes `--icf=all` only with every
  exported symbol kept unique, and `--icf=safe` folds nothing from Rust (section 5; M2 read 0).
  An image wz links whole takes `--icf=all` when no code linked into it compares two functions by
  address and expects them to differ: Rust gives a function no identity (section 5), and the C
  code of the image is read for such a comparison (section 10). Data is not folded.
- **A4, behaviour.** An MCU binary linked with ICF passes the lane that runs it (its QEMU boot) as
  it did without, in the lane that builds it with the flag.
- **A5, where it is written.** In the binary's `build.rs`, beside its `-Tlink.x`: Layer Q exports
  `RUSTFLAGS`, which replaces a `.cargo/config.toml` `rustflags` (`scripts/run-ci.sh:21477-21481`),
  so a flag written in the configuration would not reach the build the gate reads. A Layer Q
  baseline that moves is moved in the same commit, by the measured difference.
- **A6, the copies it was handed.** `finish_grow` is not ICF's (section 3); its rows leave with D7
  section 9, which the one-body gate's rows hold.

- **A7, which images.** An image takes the fold where a gate reads its size and the gain was
  measured (the main session's rule: a measured gain is applied). Another image takes it when its
  own reading is taken; one whose ELF a reader keys by function name takes it only once that
  reader holds two names at one address (section 10).

## 9. The measurement asked of the main session

M1 (the Linux library), M3 (the DLL) and M4 (gold) are not taken, by A2. M2 is Layer Q's two
footprint-gated binaries, built as Layer Q builds them, three times each: without ICF, with
`-C link-arg=--icf=safe` and with `-C link-arg=--icf=all` added to the flags Layer Q exports.

| binary | Layer Q's build (`scripts/run-ci.sh`) | targets | the ELF the gate reads (`scripts/check-footprint.sh`) |
|---|---|---|---|
| `mcu-qemu-demo` | `:21719-21721`, `WZ_LWIP_PORT="$lwip_port" cargo build --release --manifest-path deploy/mcu-qemu-demo/Cargo.toml --target "$target" --bin mcu-qemu-demo`, no features; `$lwip_port` is `realpath crates/lwip-sys/port/cross-test` (`:21564-21565`) | the sub-lanes of `:21677-21682`: `thumbv6m-none-eabi` (microbit), `thumbv7m-none-eabi` (mps2-an385), `thumbv7em-none-eabihf` (mps2-an386, mps2-an500); the footprint is read once a triple (`:21752-21760`) | `:1240-1241`, `$WZ_ARTIFACTS/deploy/mcu-qemu-demo/target/<target>/release/mcu-qemu-demo` |
| `mcu-multicast-e2e` | `:22046-22048`, the same with `--manifest-path deploy/mcu-multicast-e2e/Cargo.toml --bin mcu-multicast-e2e`, no features | `:22041`, `thumbv7m-none-eabi` and `thumbv7em-none-eabihf` | `:1245-1246`, `$WZ_ARTIFACTS/deploy/mcu-multicast-e2e/target/<target>/release/mcu-multicast-e2e` |

- **The flags.** Layer Q exports `RUSTFLAGS="$(footprint_remap_rustflags)"` (`:21482-21487`),
  which is `python3 scripts/lib/build_normalization.py --rustflags --repo-root "$repo_root"
  --artifacts "$WZ_ARTIFACTS"` (`:661-664`). The variant appends `-C link-arg=--icf=all` or
  `-C link-arg=--icf=safe` to that one line. The environment's `RUSTFLAGS` replaces each binary's
  `.cargo/config.toml` `rustflags`, which is safe because every one of these binaries' `build.rs`
  gives `-Tlink.x` itself (`:21477-21481`). For these targets `rustc` runs `rust-lld` itself,
  so the option goes to it bare, with no `-Wl,`.
- **The reading.** `arm-none-eabi-size --format=berkeley` of the ELF: text, data, bss
  (`check-footprint.sh:1344-1346`); the gate holds text and data within 256 bytes of its baseline
  (`:1222`), so a fold reads as a text figure, not as the gate's verdict. Which functions folded
  is read from the ELF: two function symbols at one address in `arm-none-eabi-nm -n`.
- **Apart.** The three builds of one binary write the same path, so each is read before the next
  is built, or each is given a `CARGO_TARGET_DIR` of its own and read there.
- **A4.** The `mcu-qemu-demo` build that folds boots in QEMU as Layer Q boots it (`:21739-21749`,
  `run_qemu_case` on each machine with `run`).

## 10. M2 read, and what is taken

The main session's reading at `027519cb22` (`arm-none-eabi-size` text, rust-lld):

| binary | target | without ICF | `--icf=safe` | `--icf=all` |
|---|---|---|---|---|
| `mcu-qemu-demo` | thumbv6m-none-eabi | 19,928 | 19,928 | 19,904 (-24) |
| `mcu-qemu-demo` | thumbv7m-none-eabi | 23,872 | 23,872 | 23,848 (-24) |
| `mcu-qemu-demo` | thumbv7em-none-eabihf | 23,924 | 23,924 | 23,896 (-28) |
| `mcu-multicast-e2e` | thumbv7m-none-eabi | 61,388 | 61,388 | 60,848 (-540) |
| `mcu-multicast-e2e` | thumbv7em-none-eabihf | 61,440 | 61,440 | 60,888 (-552) |

`--icf=safe` folds nothing, as section 5 expected. `--icf=all` takes 0.1 % of the demo and 0.9 %
of the multicast image.

**Taken.** Both binaries link with `--icf=all` (`deploy/mcu-qemu-demo/build.rs`,
`deploy/mcu-multicast-e2e/build.rs`). They export no C entry point; the C code linked into them is
lwIP's core, IPv4 and Ethernet files and `crates/lwip-sys/shim.c` (`crates/lwip-sys/build.rs`).
Its one comparison of a function by address is `sys_untimeout`
(`vendor/lwip/src/core/timeouts.c:328`, `(t->h == handler) && (t->arg == arg)`), and nothing in
these images calls `sys_untimeout`, so two handlers sharing an address change no outcome. The
fold reaches every build of the two crates: the default ones Layer Q gates, the fixed-memory ones
the no-allocator gate reads and the loopback multicast build Layer Q boots (Q.6). The baselines of
`scripts/check-footprint.sh` move by the measured difference for each target read.

**Not taken.** `mcu-freertos-demo` is read by the stack gate (`scripts/lib/stack_frame_gate.py`),
which keys its contract rules by function name; the FreeRTOS kernel compares a task's code
with `prvIdleTask` by address, though only with `configNUMBER_OF_CORES > 1`, which the demo's
`FreeRTOSConfig.h` does not set. `mcu-session-acceptor`, `mcu-admin-node`,
`mcu-noheap-probe` and `mcu-link-noalloc-probe` have no size reading of their own, so no gain was
measured on them. Each takes the fold when its own reading is asked for (A7).

**Read after the merge.** Layer Q of this tree merged onto main (rustc 1.97.0, gcc 13.2.1) reads
`mcu-qemu-demo` at 19,904 / 23,848 / 23,896 on the three targets above, +0 against the moved
baselines, and the `thumbv8m.main-none-eabi` build it also gates at 24,840, 24 under its old
baseline, which moves to it. It reads `mcu-multicast-e2e` at 60,976 (v7m) and 60,948 (v7em). The
gate's multicast baselines (85,116 and 85,152) were stale, not the reading: they date from the
2026-11-22 reading, and main's image shrank by about 23.6 KB after it with no baseline following.
They move to the folded readings, so the fold's 540 and 552 bytes are inside them.

## 11. What the fold took, asked of the main session

To name the functions behind -540 and -24, on the two builds of the same tree:

1. `mcu-multicast-e2e` for `thumbv7m-none-eabi` as Layer Q builds it (section 9), once with the
   fold and once without it (remove the `--icf=all` line of its `build.rs`, or build the commit
   before it), each with a `CARGO_TARGET_DIR` of its own.
2. In the folded ELF: `arm-none-eabi-nm -n -S -C --defined-only`, the function symbols
   (`t`, `T`, `w`, `W`) grouped by address; every address with two names or more, each name with
   its size.
3. For each such group: the sizes of the same names in the unfolded ELF
   (`arm-none-eabi-nm -S -C --defined-only`), and the sum over the groups of (names - 1) times the
   size, against the text difference (540); what is left is alignment.
4. The same for `mcu-qemu-demo` on `thumbv7m-none-eabi` (24).
5. Optional: `-C link-arg=--print-icf-sections` on the folded build prints lld's own list of the
   sections kept and removed, if the linker's output is shown (`-W linker-messages`).
