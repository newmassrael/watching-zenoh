# Identical code folding at the link (lane ICF)

Status: acceptance criteria and the facts they rest on, 2026-12-03, on the lane `icf-1203` from
`main` at `027519cb22`. Scope: the per-crate copies of `alloc`'s growth routines that D7
section 8 (`docs/design/d7-one-body-helpers.md`) handed to the link stage, and identical code
folding (ICF) of the shipped images in general. Nothing here was built: every reading is of an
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

| image | its ruler | linker as shipped | ICF in that linker | read from |
|---|---|---|---|---|
| `pico-api-coop-nostd`, `pico-client-coop-nostd` (Linux, `capi-nostd`) | the size gate's Berkeley `size` text (`scripts/lib/capability_cost_gate.py`) | GNU ld 2.42 through `cc -fuse-ld=bfd` | none | `crates/.cargo/capi-discard-unwind-tables.toml` names `-fuse-ld=bfd`; the gate links every case with GNU ld and refuses a library whose `.comment` names another linker (`docs/c-abi-size-diet.md`, "One linker for both arms"); the gate's two builds of 2026-12-03 carry only `GCC: (Ubuntu 13.3.0-6ubuntu2~24.04.1) 13.3.0` and `rustc version 1.97.0` in `.comment`; `ld.bfd --help` lists no `--icf` |
| the Windows DLL, x64 and x86 | the Windows package's size reading | `rust-lld` as `lld-link` | `/OPT:ICF` | `crates/.cargo/capi-nostd.toml`, `[target.x86_64-pc-windows-msvc]`; whether the link line already asks for it is measurement M3 |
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

## 4. What ICF could take at all, read from the shipped images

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

- **A1, the ruler.** An image is judged by its own gate's reading of the whole image as it ships:
  the size gate's text for the Linux library, Layer Q's `.text` for an MCU binary. A fold counts
  only when that reading falls.
- **A2, the linker.** ICF is taken in the linker the image already ships with, and only where that
  linker has it: `rust-lld` for the MCU binaries, `lld-link` for the Windows DLL. The Linux
  library and the Zephyr images take it only if an image linked by a folding linker reads below
  the same image linked as today with T6 and T7, which section 7 expects not to happen; they are
  not changed unless M1 says otherwise.
- **A3, addresses.** Every symbol a C program can name keeps an address of its own. Rust's own
  functions may fold. Data is not folded.
- **A4, behaviour.** An MCU binary linked with ICF passes the lane that runs it (its QEMU or board
  test) as it did without.
- **A5, where it is written.** The flag is written where the image's link arguments already are
  (`-Tlink.x` in each binary's `build.rs` or `.cargo/config.toml`), and a Layer Q baseline that
  moves is rebased in the same commit, as `rust-toolchain.toml` asks of a baseline move.
- **A6, the copies it was handed.** `finish_grow` is not ICF's (section 3); its rows leave with D7
  section 9, which the one-body gate's rows hold.

## 9. Measurements asked of the main session

- **M1, the Linux library, twin and client.** Linked (a) as shipped; (b) by lld with no folding
  (`-C link-arg=-fuse-ld=lld` in place of `capi-discard-unwind-tables.toml`, which names GNU
  ld); (c) by lld with `-Wl,--icf=all`; (d) as (c) with `-Wl,--print-icf-sections`, to read
  whether exported symbols were folded; (e) by lld with `-Wl,--icf=safe`. For each: the size
  gate's text, `.text`, `.eh_frame` with `.eh_frame_hdr`, and `.relr.dyn`.
- **M2, the MCU binaries of Layer Q.** Each linked as shipped and with `-C link-arg=--icf=all` and
  `-C link-arg=--icf=safe`: `.text`, and `--print-icf-sections` of the first.
- **M3, the Windows DLL, x64.** Linked as shipped and with `-C link-arg=/OPT:NOICF`: if the two
  read the same, the DLL is not folded today and `/OPT:ICF` is the row to measure next.
- **M4, gold, optional.** The Linux twin linked by gold (`-fuse-ld=gold`) with the two link
  scripts: whether it links, and its text against (a).
