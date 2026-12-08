# Generic SCE documents instantiated at build: the serialization format over the application's types

Status: design, 2026-12-08, base `origin/main`. Decided by the coordinator on 2026-12-08 (the
bound of the output by the storage policy axis, the seam, the upstream preset's default). Nothing
here is built or measured yet; section 6 orders the work and section 7 states what each step is
held to.

It answers the two census rows of gap U14, a document generic over the application's types
(`docs/zenoh-logic-as-sce-kinds.md`, section 4): S3 row 55, the serialization format's codec
(`crates/wz-session-core/src/serde_codec.rs`), and S6 row 115, zenoh-ext's serialization over the
zenoh crate's `ZBytes` (`crates/wz-zenoh-ext/src/serialization.rs`). Both rows also carry U10,
an output of no stated bound, which section 3 answers.

## 1. What SCE gives at wz's pin

The pin `ac5e3072e04` carries SCE ADR 0166 through its step 5:

- A document of kind `algorithm`, `event-schema`, `union` or a CBOR `codec` declares type,
  bound and algorithm parameters (`<sce:type-param name="W" of="integer"/>`), is checked once with
  its parameters abstract, and generates nothing alone (`type-param/uninstantiated`).
- An import passes the arguments (`<sce:type-arg>`, `<sce:bound-arg>`, `<sce:algorithm-arg>`),
  and the command line binds a root document's own (`--type-arg NAME=TYPE`, `--bound-arg`,
  `--algorithm-arg`). The flags are refused on a set (`type-param/argument-flag-in-a-set`), so a
  root instance is generated one document at a time.
- Each instance is generated as the written document its arguments make, with no type erased and
  none at run time, named by its generic and an encoding of its arguments (ADR 0166 items 28 to
  31, step 5 commit `03336e8675b`). On the Rust lane under `--no-std` the unit names no `std`,
  `alloc`, `Vec` or `Box` (SCE's answer to wz's request of 2026-12-08, measured on an instance
  of its `orset_union`; the 33 SCE commits between the pin and that measurement touch no type
  parameter and no Rust emission of an algorithm).
- The classes a type parameter ranges over are a closed list (`SCE_FORGE.md`, "The classes"). The
  ones this design reads are `unsigned` (`uint8` to `uint64`, with `_x.types.$W.bits`, `.min`,
  `.max`), `float` (`float32`, `float64`, with `.bits` and no bit cast to an integer), `record`
  and `wire`.

`SCE_FORGE.md` line 561 at the pin still says an instance's unit is refused "until step 5"; the
step is built and the sentence is stale, which SCE has been told.

## 2. Where the format lies today

`serde_codec.rs` is a trait pair (`Serialize`, `Deserialize`) over a serializer that appends to
a `Vec<u8>` and a deserializer that reads a borrowed slice, with `z_serialize` and
`z_deserialize` above them. Its parts: the numbers (`impl_num!`, little-endian fixed width,
twelve types), `bool`, the LEB128 `VarInt` (not the protocol VLE), a sequence as its count and
its elements, a text as its UTF-8 bytes, a tuple as its members with no framing, and a map or a set
as its count and its entries. `wz-zenoh-ext` writes the same format into `ZBytes`; the two are
held byte-equal by its tests and upstream's `binary_format` vectors.

The type a value has is the application's: `z_serialize::<T>` is called with a type the
application declares, so the format cannot be one document compiled at wz's build for every type.
It is a family of generic documents, one per part, and each type an application serializes is an
instance of them, generated in the build that knows the type.

## 3. The bound of the output (U10)

The output is a byte string with a bound in its type, `bytes[$N]`, as every collection of
`docs/zenoh-logic-as-sce-kinds.md` section 5.0 is, and the deployment chooses its storage along
the storage policy axis (owner, 2026-11-27):

- **MCU preset: storage the caller lends.** The serializer writes into a `bytes[N]` the caller
  lends, its `N` read at the open under the build's ceiling, the path U16's runtime-sized lent
  storage takes (SCE ADR 0206, accepted 2026-12-08, not at the pin). A value whose encoding is
  longer than `N` is refused before a byte is written, and the refusal is counted.
- **AP preset: storage that grows.** The serializer's buffer grows on use. A build may declare a
  quota, a limit of `deploy/wz-config.toml` added with the code; past it the write is refused and
  counted, as wz's other limits are.
- **One door below both.** `Serialize` writes into any storage (`serde_format::Sink`), and what
  a storage refuses is in its type: storage that grows refuses nothing (`Infallible`), lent
  storage refuses a write past its end (`Lent`, `Full`), and a quota is a storage over another
  (`Quota`, refusing `QuotaExceeded`). `serialize_into` writes a value under a quota whole or not
  at all, measuring it under the quota first; the MCU form and the AP form call it alike.
- **The upstream preset declares no quota.** Its `z_serialize(&T) -> ZBytes` keeps upstream's
  signature and never fails, as upstream's does not: the preset's quota is unbounded by default,
  and only a build that declares one sees `serialize_into` refuse. A failure to grow is then the
  allocator's, where upstream's is.

## 4. The seam: a build-script helper the application's build calls

### 4.1 What wz defines and what the application writes

wz defines the trait boundary alone: `Serialize` and `Deserialize` as `serde_codec.rs` states
them, the serializer's storage contract of section 3, and the instances wz itself needs (the
numbers, `bool`, the texts and the byte strings, and their sequences, maps, sets and tuples).

An application that serializes a type of its own writes the type as an SCE record document (its
payload schema) and names, in its `build.rs`, the generic and the record it instantiates it at.
The helper generates the unit and an `impl` of wz's traits over it into `$OUT_DIR`, and the
application includes it. An application whose payloads are only wz's own instances writes no
document and needs no helper.

### 4.2 The helper crate

A crate of wz, `wz-sce-instances`, taken as a build-dependency, never linked into an image. It is
`std` and runs only in a build script. It holds:

- the generic documents of the format, carried in the crate (`include_str!`) and written to a
  scratch directory before a run, so an application needs no wz checkout;
- the pin token of the SCE its documents were checked against (`SCE_PIN_TOKEN`), written by the
  crate's own build from `vendor/sce`, by the token `wz_codegen_build::vendored_source_token`
  computes;
- one entry per run: `sce-codegen generate --language rust --no-std --type-arg NAME=TYPE
  --output-dir <dir> <generic>`, its inner attributes stripped as `wz_codegen_build`'s emits
  strip them, then the `impl` shim of wz's traits over the unit's record.

wz's own build reaches the same entry through `wz-codegen-build`, so the instances wz generates
for itself and those an application generates are one command's output. The entry lives in
`wz-codegen-build` (an `emit_instance` beside `emit_algorithm`); `wz-sce-instances` is that
entry with the out-of-tree locator below and the documents it carries.

### 4.3 Which `sce-codegen` runs

- **In a wz checkout:** `wz_codegen_build::SceCodegen::locate`, as every build script of wz: the
  oracle store's entry for `vendor/sce`'s state, else the checkout's build, each held to the
  `.sce-codegen.pin` stamp beside it against `vendored_source_token`.
- **In an application's build:** the variable `WZ_SCE_CODEGEN_BIN` names the binary, the name the
  shell library `scripts/lib/sce-codegen-oracle.sh` already gives the checkout's build. The stamp
  beside it must name `SCE_PIN_TOKEN`; a binary with another stamp or none is refused with the
  words `wz_codegen_build::Provenance::explain` gives a mismatch.

### 4.4 The no_std boundary

Every unit is generated `--no-std` and holds what section 3 says: a `bytes[$N]` written into
storage the caller gives, no allocator, no `std`. The growing storage of the AP preset is the
door's, behind the storage contract, not the unit's. The helper itself is `std`, and nothing of
it reaches a target: a crate that names it outside `[build-dependencies]` is refused by its own
build script.

### 4.5 An application that builds without SCE

The helper's build-script entry panics with one sentence, held to its words by a test:

> wz-sce-instances: no sce-codegen built from SCE <token>: set WZ_SCE_CODEGEN_BIN to the one built
> from that pin (scripts/build-sce.sh in a wz checkout); an application that serializes only
> numbers, text, bytes and their sequences, maps and tuples needs none

`<token>` is `SCE_PIN_TOKEN`. A run that the binary refuses (a document that does not check, an
argument outside its class) panics with the binary's own diagnostic, unchanged.

## 5. The first unit: the fixed-width numbers

The numbers of `impl_num!` are the first unit: two generic algorithm documents with
`<sce:type-param name="W" of="unsigned"/>`, `serde_unsigned_byte`, which answers byte `k` of a
value of `$W`, of the `_x.types.$W.bits / 8` bytes the format writes least significant first,
and `serde_unsigned_value`, which reads them back and refuses fewer bytes than the width. The
bytes are answered one at a time rather than built into a byte string, so the caller writes
them into the storage its preset gives (section 3). wz's build instantiates each at
`uint8`, `uint16`, `uint32` and `uint64`.

The eight instances serve ten of the twelve number types. The bytes of a signed integer are the
bytes of the unsigned integer of the same bits, two's complement being how the format writes it,
and the bytes of a float are the bytes of its IEEE 754 bits; so `impl_num!`'s body for `i16`
hands the instances at `uint16` the value `as u16` and reads it back `as i16`, and the body for
`f32` hands the instances at `uint32` its `to_bits()` and reads it back with `f32::from_bits`.
The reinterpretation is the trait's, a change of representation at the seam; the format's rule,
which bytes in which order, is the document's. The pin has no conversion between an integer's
signedness or a float's bits in an expression (`SCE_ACCEPTED_SUBSET.md` §3.4.1), so the seam is
where the reinterpretation belongs and no gap is asked of SCE for it.

What stays hand-written after it: `i128` and `u128`, since the `unsigned` class is the four
types up to 64 bits. A 128-bit integer type is the gap requested of SCE on 2026-12-08.

The bytes are held to the golden vectors `serde_codec.rs`'s tests already hold.

## 6. Order of work

1. This record.
2. The two documents of section 5 and wz's eight instances: `emit_instance` in
   `wz-codegen-build`, the xtask's eight runs into `out/wz-session-core/`, and `impl_num!`
   calling them for the ten fixed-width number types.
3. The format's parts that no application type changes: the LEB128 `VarInt` (`serde_leb128_length`
   and `serde_leb128_byte` write it a byte at a time, `serde_leb128_value` reads it back as its
   value and the count of bytes it took) and `bool` (`serde_bool_byte`, `serde_bool_value`). A
   sequence, a text, a map, a set and a tuple are a `VarInt` count and their elements' own
   writes, so they reach the documents through these.
4. `wz-sce-instances`: the carried documents, `SCE_PIN_TOKEN`, the out-of-tree locator, the
   refusal of section 4.5, and an application fixture in the workspace that instantiates a record
   of its own. Held until SCE answers two gaps requested on 2026-12-08, since without them no
   generic document can write an application's record: a record class that walks a record's
   fields, and on Rust the call of an algorithm that returns a byte string from another body
   (`SCE_FORGE.md` §4.12, "A text an algorithm returns"). Built before them, the helper would fix
   a contract no caller has.
5. Section 3's storage: the AP form and its quota now; the MCU form when SCE ADR 0206 lands at
   the pin.
6. S6 row 115 over the same units, written into `ZBytes`.

## 7. What each step is held to

- The bytes: every golden vector of `serde_codec.rs` and `wz-zenoh-ext`'s `binary_format`
  vectors, unchanged.
- The boundary: a unit names no `std`, `alloc`, `Vec` or `Box`, read from the generated file
  by a test of the step that adds it.
- The refusals: section 4.5's sentence and the provenance mismatch, each by its words.
- The upstream preset: `z_serialize` keeps its signature and fails on no input in a build that
  declares no quota.
