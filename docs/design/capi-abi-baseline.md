# The C ABI baseline: what is frozen, how it is read, and what may change

Pays the last condition of `debt-capi-surface-not-frozen`: "the ABI baseline is committed and a gate
fails any change to it that is not an addition the size field covers". This note fixes the shape
of that baseline and of its gate before either is written. The surface itself is frozen only once
the debts that change it are paid, and a later commit moves `frozen` (section 5).

## 1. What a program depends on

A C program compiled against the shipped headers and linked to the shipped library depends on:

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
| prototypes, layouts, enumerators | DWARF of a probe object: the shipped headers compiled by the target's C compiler with `-g`, one translation unit that names every declared type and takes the address of every declared function |
| integer macros | the same compiler's `-E -dD`, kept to the macros the shipped headers define, each evaluated by the probe |

This is how libabigail reads an ABI (DWARF of the artifact). It is not used itself because it is not
installed here and is not pinned. The probe is the only reading that sees a header the way a
consumer's compiler sees it: through the `config.h` of the library's arm, with the target's data model.

## 3. Which builds are frozen

The probe is compiled once for each pair of arm and target.

- **Arms.** Each arm is a pico-ABI build the package script can make (`pico_windows_package.py`
  `resolve_build`):
  - the preset of every original whose base ABI is `pico`;
  - every registered profile whose base is `zenoh-pico`.

  The arm decides `config.h` (`wz_config.pico_config_header`) and the exported set. The arm
  list is derived. An arm with no baseline is a failure, so a new shipped arm is frozen on
  purpose.
- **Targets.** Each target has its own data model:
  - `x86_64-linux-gnu` (LP64);
  - `aarch64-linux-gnu` (LP64, AAPCS64);
  - `thumbv7em-none-eabi` (ILP32, the MCU; `arm-none-eabi-gcc -mcpu=cortex-m4 -mthumb`);
  - `x86_64-windows` (LLP64; `x86_64-w64-mingw32-gcc`).

  The MinGW compiler lays out a C struct as MSVC does, including `#pragma pack`. Bit-fields
  follow MSVC only under `-mms-bitfields`, which the probe passes explicitly rather than relying
  on the default. zenoh-pico's own headers use bit-fields (`link/link.h`), so refusing them is not
  an option. A target whose compiler is missing on the machine is reported as not judged
  there. That is a deferral, printed, and not a pass. The hosted lane has every compiler.

## 4. What may change

The baseline is one JSON file per arm and target under `docs/abi/capi-pico/`. It is declared, not
derived: a baseline that followed the population could not fail. A change compared with the
baseline falls into exactly one class.

**Additions** are compatible:
- a new exported name, with its prototype;
- a new type;
- a new enumerator in an enum the baseline declares open. The baseline lists its open enums by
  name, and every other enum is closed. Moving an enum from closed to open is an addition;
  moving one from open to closed is a break. (`capi_unknown_value_policy.py` holds
  `wz_dissect.h`'s value families, not these enums.)
- a new macro;
- a member added at the end of a sized struct, that is a struct whose first member is
  `size_t struct_size` (`docs/design/zext-abi-extensibility.md` section 1). The struct's size
  grows, and the offset, size and type of every member it had stay as they were.

**Breaks** are every other change:
- a name removed;
- a prototype changed in any parameter or in the return type;
- a type's size or alignment changed, except a sized struct that grew;
- a member moved, resized, retyped or removed;
- a member added anywhere but the end, or added to a struct that is not sized;
- an enumerator's value changed or removed, or one added to a closed enum;
- a macro's value changed or removed.

**How a change is accepted.** The gate never rewrites the baseline. `--write` does, as an
author's own act in the commit that makes the change. The commit then has to move one of two
numbers, and the gate checks that it did:
- **Additions** require the stamp's revision to move (`WZ_CAPI_PICO_ABI_REVISION` in
  `crates/wz-capi-pico/src/revision.rs`, which `abi_stamp_gate.py` reads out of the
  `wz-abi-stamp` note). The baseline records the revision it was written at. A program can then ask whether a door is there.
- **Breaks** before the freeze are allowed only with a reason line in the baseline's `changes`
  list. After the freeze they are refused unless the family's major number moves, which is a new
  library name.

## 5. Before and after the freeze

The baseline carries `frozen: false` until `debt-capi-surface-not-frozen`'s other debts are paid.
The gate runs from now on:
- additions are recorded and the revision moves;
- a break must say why, so no break goes in unseen.

The commit that pays the debt sets `frozen: true` in every baseline file. From then on, the gate
refuses every break of section 4.

## 6. Tests of the gate

`--selftest` drives each class of section 4 over a fixture header and a fixture symbol list, on
the host's compiler:
- each break is refused by name;
- each addition passes once the revision moves, and fails without that;
- a sized struct that gained a middle member is refused;
- a closed enum that gained a value is refused;
- an arm with no baseline is refused;
- a target with no compiler is reported as deferred.

The gate joins the pre-push list beside `drop_in_header_gate.py` and `run-ci.sh`.
