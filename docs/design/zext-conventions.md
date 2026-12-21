# zext conventions and the door map

Status: normative for every declaration of the zext C ABI. There is no
freeze (R0, below): within one ABI major the surface only grows, and a
change a program built against it cannot survive moves the major. Section 3
maps each door of today to its final name and signature, and says which lane
carries it.

The decisions come from an audit of the zext surface at the int-dll-1202 tip.
They aim at the final, long-term-correct form, whatever the cost. A rule is
named by its id (V1, E2, ...); a door's documentation, a gate's message and a
lane's commit cite that id. Each rule gives its rationale and the textbook
interface it follows. A precedent shows that the shape works at scale; it is
not a dependency.

## 1. Header layout

`zext.h` is an umbrella. It declares nothing itself and includes one header
per domain from `include/zext/`. A program includes `zenoh-pico.h`, then
`zext.h`. A sub-header may also be included alone after `zenoh-pico.h`: it
includes the siblings it needs with the quote form, so it compiles with no
extra `-I` (H2).

| Header | Holds |
|---|---|
| `zext/api.h` | `ZEXT_API` and `ZEXT_CALL`, the marks of every door (H7); `zext.h` includes it first |
| `zext/errors.h` | every result code a door answers, by name (E1, E3); unconditional |
| `zext/version.h` | `ZEXT_ABI_REVISION`, `zext_version_info`, `ZEXT_CAP_*` and `zext_capability_present` (V1, V2, V4, D1); the numbers in the `zext/revision.h` it includes, generated from the register `docs/abi/capi-pico/register.toml` |
| `zext/handles.h` | the generic `zext_loan` / `zext_loan_mut` / `zext_move` / `zext_drop`, the closure types, and `zext_time_base`'s types (L3, C1, C2) |
| `zext/config.h` | config policy, profile and document doors |
| `zext/session.h` | the drive and the step of a session, open and close with declarations |
| `zext/links.h` | link sets, link settings, link events, link facts |
| `zext/transport.h` | the program's own transport (a vtable) |
| `zext/routing.h` | the declare verbs with their extension struct, the declaration listener, get, key sets and ids |
| `zext/publication.h` | the put and delete verbs with their extension struct, the segment sender, publisher settings, encoding parts |
| `zext/memory.h` | object pool, placed channels, TLS memory, session memory, history storage, session region |
| `zext/node.h` | clock sources, event ring, supervision, resource snapshot, time base |
| `zext/e2e.h` | end-to-end sender, receiver and stream supervisor |
| `zext/replay.h` | replay publisher and subscriber |
| `zext/transfer.h` | the transfer receiver and sender: a message larger than one frame, protected per segment |
| `zext/transfer_endpoint.h` | the transfer endpoint: a node of a transfer protocol the program describes, the program carrying the samples |
| `zext/catalog.h` | the message catalog |
| `zext/payload.h` | instance keyer, payload schema, message payload |
| `zext_spi.h` | the core-to-extension interface (H3); shipped for extension libraries, not included by `zext.h` |
| `zext_testing.h` | test-only doors (H4), behind `testing-doors`; not shipped, in no release |

The include guard of `zext.h` stays `ZEXT_H`. A sub-header's guard is
`INCLUDE_ZEXT_<NAME>_H`, zenoh-pico's own form; it lies outside the ABI
gate's population, so moving a declaration between sub-headers changes no
fact.

## 2. The rules

The lane named after a rule is the one that defines it and adds its gate check
(section 4). Every domain lane applies every rule to its own rows. So no two
lanes in a wave edit the same header.

### R0. No freeze: a break moves the ABI major

**Rule.** No baseline of the C ABI is ever frozen (owner's ruling,
2026-12-04). Whenever a better structure is found it is taken, whatever it
costs. Within one ABI major a release has shipped the surface only grows:
each addition moves the revision (V1). A break, anything
`capi_abi_baseline_gate.py --write` calls one, is allowed at any time and
moves the revision with a reason recorded in each baseline's changes; within a
shipped major (the released majors of the register
`docs/abi/capi-pico/register.toml`, the one record, which the package's
`--release` holds) its landing moves the ABI major too. Before a major ships
no program can be built against it, so its breaks move the revision alone. The
major is one number of the register, generated as `WZ_CAPI_PICO_ABI_MAJOR`
beside the revision in `crates/wz-capi-pico/src/revision_generated.rs`: the
package names the DLL with it (V5), the gate reads it with the package script's
reader, `zext_version_info` answers it (V4), and `zext/version.h` states it as
`ZEXT_ABI_MAJOR` through the generated `zext/revision.h` it includes. Each
baseline records the major it belongs to, and the major never moves back.
The gate's form of the rule is `docs/design/capi-abi-baseline.md` section 10.

**Rationale.** Compatibility is owed to the binaries someone holds, and a
new major keeps that debt paid without holding the structure back: a library
of a new major is a new file (V5), so a program built against the old one
never loads it, and both install side by side. A freeze would trade the
long-term-correct form for a promise the major already keeps.

**Precedent.** Semantic versioning 2.0.0, item 8: the major is incremented
for any backwards-incompatible change. OpenSSL 1.1 to 3 and libcurl's
`.so.3` to `.so.4` moved the file name with the break.

**History.** The earlier form of R0 (2026-12-03) held the 12-02 freeze as
provisional and re-baselined the surface once, to this document's form, while
`docs/abi/releases.toml` recorded no release (revision 12). The ruling of
2026-12-04 removed the freeze itself, and with it that one-time path and its
ledger.

### V1. One revision number

**Rule.** `ZEXT_ABI_REVISION` is one monotone integer. It moves with every
addition or change to the surface and never moves back. A member or door
note says "since revision N". It does not restart when the ABI major moves
(R0): "since revision N" then names one surface under every major, and a
program's `#if ZEXT_ABI_REVISION >= N` keeps its meaning when the program is
rebuilt against a later major.

**Where the number comes from.** No change writes the revision. A change
declares itself in a pending record (`docs/abi/pending/<name>.toml`: an
addition; a meaning or a break, each with its reason and who approved it),
and its "since revision N" notes are written `@abi-revision(<record>)`, naming
the record. The landing queue numbers the records of one landing as one
revision, the register's last + 1, in the register
`docs/abi/capi-pico/register.toml`, whose row lists the records, and generates
`zext/revision.h` and `revision_generated.rs` from the register; a header
keeps its token, and the copy a package ships has the number written in
(`scripts/lib/capi_headers.py`)
(`docs/design/abi-revision-at-landing.md`). The order of landings is the
order of the revisions, which only the queue knows, so two changes made at once
never take one number.

**Rationale.** A single total order answers "does this library have what my
header declares" with one comparison. A pair such as (minor, patch) needs a
rule about which part counts.

**Precedent.** Android's API level; Vulkan's `VK_HEADER_VERSION`;
`SQLITE_VERSION_NUMBER`.

### V2. One public version: the ABI major and the revision

**Rule.** The program sees exactly two numbers: the ABI major (in the file
name, V5) and the revision (V1). `ZEXT_INTERFACE_MAJOR` and
`ZEXT_INTERFACE_MINOR` leave the program header, because the
core-to-extension interface they number moves to `zext_spi.h` (H3).

**Rationale.** A second version scheme in the program header makes the
program ask a question it cannot act on.

**Precedent.** Vulkan keeps the loader-driver interface version
(`vk_icd.h`) out of `vulkan_core.h`.

### V3. `struct_size` is `size_t`, under one sized rule

**Rule.** Every sized struct's first member is `size_t struct_size`, which
the program sets to `sizeof` the struct it compiled with. A door reads no
further than `struct_size` and writes no further than it. A
`struct_size` short of the struct's revision-1 form is refused with
`Z_EINVAL`. A longer one whose tail beyond the library's struct holds a
non-zero byte is refused too: that tail is a member the library does not
know. This is the rule of `zext.h`'s SIZED STRUCTS preamble
(`docs/design/zext-abi-extensibility.md`, `crates/wz-capi-pico/src/sized.rs`),
held for every struct. Today `zext_interface_version_t`,
`zext_session_facts_t` and `zext_runtime_facts_t` declare `uint32_t struct_size`; they move to
`size_t` with H3.

`struct_size` is the ONE means by which a struct grows: a new member is
appended and the revision moves. There is no second means, no
`{struct_size, type, next}` chain. A bundle that several structs share
(N1) has no `struct_size` of its own and never grows; a new member goes
into each struct that needs it.

**Rationale.** One type, so that one gate check covers every struct and no
reader has to ask which width this struct uses. The non-zero-tail refusal
turns a newer program running on an older library into an explicit error
instead of a silently ignored request.

**Precedent.** Win32 `cbSize` (`OSVERSIONINFOEXW::dwOSVersionInfoSize`,
`WNDCLASSEXW::cbSize`). Linux's `copy_struct_from_user` refuses a non-zero
tail (`openat2`, `clone3`).

### V3a. `reserved_size` after `struct_size`

**Rule.** When a sized struct holds a `uint64_t`, or any other member that is
8-aligned on every target, the member right after `struct_size` is

```c
#if SIZE_MAX == 0xFFFFFFFFu
    uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
```

and its Rust mirror is `pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()]`,
zero bytes on a 64-bit target, held by const offset assertions. Every later
member then sits at one offset on every target. The hole is not filled by
widening a meaningful member to `size_t`, and members are not reordered only
to hide it. A struct with no 8-aligned member has no such member; its holes
are `reserved*` bytes of a fixed width (S1).

**Rationale.** On x86 Windows `size_t` is 4 bytes and `uint64_t` is
8-aligned in a struct, so a `size_t` first member leaves a 4-byte hole there
and nowhere else. No member of one fixed width fills a hole that exists on one
target only, and an implicit hole breaks S1. Naming it once, with one
spelling, lets the gate (G2) and every reader treat it alike.

### V4. `zext_version_info` is always exported

**Rule.** `z_result_t zext_version_info(zext_version_info_t *out)` is
exported by every build, whatever its features. Its sized struct carries
`abi_major`, `revision` and the layout bits (pointer width and the
`Z_FEATURE_*` / `ZEXT_FEATURE_*` arms that change a struct's layout); it names
no engine (H8), and its last word is reserved, zero. The header defines
`ZEXT_ABI_REVISION`. The documented start-up
check is: runtime `revision >= ZEXT_ABI_REVISION`, the majors equal, and the
layout bits equal. The DLL carries a PE `VERSIONINFO` resource with the same
numbers.

**As built.** `zext/version.h` states `ZEXT_ABI_MAJOR`, `ZEXT_ABI_REVISION`
(through `zext/revision.h`, generated from the register with the crate's
`revision_generated.rs`, so the two cannot disagree), the layout bits `ZEXT_LAYOUT_*` in the stamp's order with the
pointer width last, `ZEXT_LAYOUT` (the bits of the switches the program
compiled with), and the check written out in `zext_version_info`'s note. The
build script of a pico library (`wz_cdylib_build::emit_pico_library`) links a
compiled resource file into the DLL on an MSVC target: file and product
version the version the DLL is named by (V5; `<major>.<revision>.0` where
the package gives no product version), `OriginalFilename` the file name it
ships under, `InternalName` that name without `.dll`, and the ABI major and
revision in its `FileDescription`.

**Rationale.** A compile-time macro tells what the program was built
against; only a call can tell what it is running on. A program that checks
both turns a mismatched library into an error at start-up, not a crash at
the first sized call.

**Precedent.** `sqlite3_libversion_number()` against
`SQLITE_VERSION_NUMBER`. `curl_version_info()`, whose struct grows by
age. Vulkan's `vkEnumerateInstanceVersion`.

### V5. The library file name carries the version it may break at

**Rule.** The shared library is named with the version it is named by:
`<name>-<major>.dll` on Windows, SONAME `lib<name>.so.<major>` elsewhere.
That version is the product's where the package that ships the library gives
one (`--product-version` of the Windows package, which names the Windows DLL
alone), and then a version before
1.0 names the file by its minor, `<name>-0_<minor>.dll`, since before 1.0
each minor may break the one before (the owner's ruling of 2026-12-09); where
the package gives none it is the ABI major. The name holds no `.` but its
extension's: `LoadLibrary` reads what follows the last dot as the extension.
A version that may break is a new file, and both can be installed side by
side. The ABI major and revision stay the compatibility check a program
makes (V4) and the manifest states (`core`), whatever names the file.

**Rationale.** A loader that picks a file by name must not pick an
incompatible one. Windows has no SONAME, so the name itself carries the
version at which the library may break: the major, or before 1.0 the minor.

**Precedent.** OpenSSL 3 (`libcrypto-3-x64.dll`, `libssl.so.3`); libcurl
(`libcurl.so.4`, `libcurl-4.dll`). Both name the DLL with the major and
keep the import library and the development link without it
(`libcrypto.lib`, `libcurl.lib`, `libcurl.so`).

**As built.** One rule names the file, written twice: `dll_file` of
`scripts/lib/pico_windows_package.py`, which names the file the package
links and ships, and `wz_cdylib_build::dll_file_name`, which names the
file the version resource states; the package holds the DLL's
`OriginalFilename` to the name it ships under, and the core's build is given
the package's product version (`WZ_CAPI_PICO_PRODUCT_VERSION`), so the two
cannot name one DLL apart. Below, `<name>-<major>.dll` stands for the name
of either version. The import library keeps `<name>.lib`, which a program links
whatever the version; it records `<name>-<major>.dll`, the file the program
loads. Cargo names a `cdylib` by its target, which holds no `-`, so the
package links the one library twice
(`scripts/lib/pico_windows_package.py`, `named_link`): the second link
writes `<name>-<major>.dll` itself (`/OUT`, given after rustc's own), with
`/IMPLIB` and `/PDB` keeping `<name>.lib` and `<name>.pdb`. The export
directory records the output file's name under both linkers: lld-link
(`rust-lld`, which links the released DLL) takes it from `/OUT` alone, and
MSVC's link.exe ignores a `LIBRARY` name that differs (LNK4070). The second
link also reads a module-definition file of the first link's exports, each
data export marked `DATA`, whose `LIBRARY` is the same `<name>-<major>.dll`.
The packaging reads the second link's files where it wrote them, and
refuses one whose export table differs from the first's, and its
package check refuses a DLL whose export directory, or whose import
library's entries, name another file than the one it ships as. The symbols
keep the name the link wrote (`<name>.pdb`). The split form, which no
release carries and whose additional library imports the core by its link
name, keeps `<name>.dll`.

On ELF the norm is: SONAME `lib<name>.so.<major>`, the file itself
`lib<name>.so.<major>.<revision>`, and the development link `lib<name>.so`
pointing at it. The in-tree build keeps the SONAME `lib<name>.so`
(`wz_cdylib_build::emit_soname`): a Linux `.so` is no release artifact
today, and the link that makes the first Linux package sets the SONAME, as
the package's link sets the DLL's name.

### D1. Capability discovery

**Rule.** Every capability has a stable id `ZEXT_CAP_*` of type
`zext_capability_t`. The ids are declared unconditionally; they cost
nothing in the image. `bool zext_capability_present(zext_capability_t cap)`
answers at run time. It is behind the capability `capability-query`: off in
the MCU presets, on in the host profiles. Every door `zext_X` has a pointer
typedef `zext_pfn_X_t`, so a program that loads the library dynamically can
type what it looks up. Within a major the export set never shrinks.

**Where the ids come from.** No change writes an id. A change that adds a
capability names it in its pending record's `adds` (and one it retires in
`retires`), and the landing gives it the largest id ever given + 1 in the
register `docs/abi/capi-pico/register.toml`; a retired id stays taken and is
never given again. `ZEXT_CAP_*` in `zext/revision.h` and the table of the
crate's `capabilities_generated.rs` are generated from the register
(`docs/design/abi-revision-at-landing.md`).

**Rationale.** A host program shipped once runs against libraries built with
different features. It needs to ask, not crash on a missing symbol. An MCU
image built for one deployment does not.

**Precedent.** Vulkan's `PFN_vk*` typedefs and `vkGetInstanceProcAddr`.
OpenGL extension queries.

### D2. The feature macros are part of the surface

**Rule.** The ABI gate's population includes the `ZEXT_FEATURE_*` and
`ZEXT_HAS_*` macros that a program compiles by. Renaming one, or removing
one, is a recorded change.

**Rationale.** A program written as `#if ZEXT_FEATURE_X` breaks as surely as
one that calls a removed door.

**Precedent.** zenoh-pico's `Z_FEATURE_*` in its generated `config.h`.

### E1. Every code has a public name

**Rule.** Every code a door can answer has a public name, defined in
`zext/errors.h` or by zenoh-pico's public header. A code that zenoh-pico
names only as a reserved enumerator (`_Z_ERR_*`) gets a `ZEXT_ERR_*` alias
with zenoh-pico's value. Documentation names only such public names.

**Rationale.** A program compares against names. A name it cannot spell
pushes it to a magic number. Lane 0 added the aliases (`ZEXT_ERR_NULL`,
`ZEXT_ERR_GENERIC`, ...) and moved the text to them.

**Precedent.** SQLite's `SQLITE_*` result codes: every code an API returns
is a public macro.

### E2. One invalid-argument code

**Rule.** An argument the door cannot use is `Z_EINVAL` (-75), zenoh-pico's
code for it. The library's own `ZEXT_ERR_INVALID` (-1) goes. A door that
answered -1 for a different meaning gets a name of its own for that meaning:
a look-up that finds nothing (a catalog's find, the peer of a message's
link, a publisher's encoding) answers `ZEXT_ERR_NOT_FOUND`, and a redeclare
of an entity whose declaration no longer stands answers
`ZEXT_ERR_ENTITY_UNKNOWN`, the code zenoh-pico's undeclaration of a
subscriber answers for one it no longer holds
(`vendor/zenoh-pico/src/net/primitives.c` @
`z_result_t _z_undeclare_subscriber(_z_subscriber_t *sub) {`). An identifier the library gave
or declares (a stream, a clock handle, a checkpoint, a catalog index) that
names nothing is an argument the door cannot use: `Z_EINVAL`.

**Rationale.** Two codes for one condition make every caller test both. A
reader cannot tell whether "invalid" meant "bad argument" or "absent".

**Precedent.** POSIX `EINVAL`; zenoh-pico's own doors.

### E3. One table, bands reserved

**Rule.** All `ZEXT_ERR_*` codes live in one table in `zext/errors.h`, with
no feature guard. The library's own codes use -9 to -64, outside
zenoh-pico's result codes, which run from -128 to -65
(`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
`_Z_ERR_NOT_READY = -65,`, the last of `_z_res_t`), and outside -1 to -8,
zenoh-pico's key expression canon statuses
(`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
`Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR = -8`), which
`z_keyexpr_is_canon` and the canonizing doors answer as a `z_result_t`.
Each domain gets a reserved band of eight within that range, written at the
top of the table, and a new code takes the next value in its domain's band:

| Band | Domain |
|---|---|
| -1 to -8 | zenoh-pico's key expression canon statuses; never a code of the library |
| -9 to -16 | what any door answers (`POLICY_OFF`, `UNSUPPORTED`, `NOT_FOUND`) |
| -17 to -24 | a session's open, scout, drive and step |
| -25 to -32 | the program's transport (`LINK_*`) |
| -33 to -40 | a closed key set (`KEY_*`) |
| -41 to -48 | a catalog message's payload (`PAYLOAD_*`) |
| -49 to -64 | not given out yet |

The unit test `result::tests` of `wz-capi-pico` holds the table: every
band inside -64 to -9 and none overlapping, every code inside its band, every
constant the library returns named by a header, and every code name the
headers and the package README use defined.

**Rationale.** A guarded code disappears from a build that still returns it
through another door. Bands keep a later code from colliding with a
neighbour's.

**Precedent.** Windows HRESULT facilities; SQLite's extended result codes,
grouped by primary code.

### E4. `z_result_t` carries status only

**Rule.** A door's return value says whether it worked. A count, a size or
a flag goes to an out parameter. A function that cannot fail returns its
value directly (`size_t`, `bool`). A computation that can overflow is a
`z_result_t` door with a `size_t *out`. So every storage size is
`z_result_t zext_X_storage_size(..., size_t *out)` (L5); none returns a
`size_t` in which 0 means "overflowed".

**Rationale.** A return that is sometimes a count and sometimes an error
makes `if (rc < 0)` and `if (rc != Z_OK)` disagree.

**Precedent.** Vulkan: `VkResult`, with counts in `pPropertyCount`.

### E5. One refusal channel

**Rule.** A door that can explain a refusal takes `z_owned_string_t
*refusal` as its last parameter. It may be NULL; on a refusal it holds the
sentence, otherwise the null state. No handle keeps a "last refusal" to be
read by another door: `zext_message_payload_refusal` goes.

**Rationale.** A refusal stored on a handle belongs to whichever call ran
last, and with several threads that is a race. A parameter belongs to its
call.

**Precedent.** SQLite's `sqlite3_exec(..., char **errmsg)`; GLib's
`GError **error` last parameter.

### L1. Mutable loans

**Rule.** A door takes the mutable loan `zext_loaned_X_t *` only when its
purpose is to change the handle's observable state: a value one of the
handle's own getters reads. These are the setters (`zext_X_set_Y`), an add
to a handle's set, and a clear, reset or decode into it. Such a handle has
`zext_X_loan_mut(zext_owned_X_t *) -> zext_loaned_X_t *`. A door that only
sends or reads through the handle (put, protect, judge, poll, receive) takes
`const zext_loaned_X_t *`. That holds even when the door moves a counter or
statistic that records the operation, under the handle's own lock.

**Rationale.** The const tells the reader which calls change what the
program put in or reads back. A send that also numbers its message is
still a send; internal locking is not visible in the type.

**Precedent.** zenoh-pico's send takes the const loan although it moves the
publisher's sequence number:
`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @ `z_result_t z_publisher_put(const z_loaned_publisher_t *pub`.
Its `z_config_loan_mut` serves `zp_config_insert`, a setter. Rust's
`&mut` against `&` with interior mutability.

### L2. Every handle has the full set of forms

**Rule.** Every handle has the following forms. A struct with resources (one
that is cloned and dropped) is a handle.

- the types `zext_owned_X_t`, `zext_loaned_X_t` and `zext_moved_X_t`;
- the doors `zext_X_loan`, `zext_X_move` and `zext_X_drop(zext_moved_X_t *)`;
- `zext_internal_X_null` and `zext_internal_X_check`;
- for a declared entity, also `zext_undeclare_X(zext_moved_X_t *)`.

**Rationale.** One shape lets the generic macros (L3) and every wrapper
generator treat each handle the same.

**Precedent.** zenoh-pico's owned/loaned/moved model, `z_internal_*_null` /
`_check`, and `z_undeclare_subscriber(z_moved_subscriber_t *)`.

### L3. Generic handle macros

**Rule.** `zext_loan`, `zext_loan_mut`, `zext_move` and `zext_drop` select
the door by the handle's type: with C11 `_Generic` in C, and with overloads
in C++. Every handle is listed in every build, as its type is (H1). The lists
name the handle's forwarders, `zext_internal_generic_<handle>_loan` /
`_move` / `_drop`: static inline functions of `zext/handles.h` that call the
handle's door in a build with its capability and, in one without, do what the
door does to a handle that holds nothing. So each door keeps its capability's
guard, the library exports only the doors it has, and a program that uses the
macros compiles in every build. A new handle is added to `zext/handles.h` in
four places: its tags and doors declared again by tag, its forwarders, the
C11 lists and the C++ overloads.

**Precedent.** zenoh-pico's `z_loan` / `z_move` / `z_drop`, with `_Generic`
in C (`vendor/zenoh-pico/include/zenoh-pico/api/macros.h` @
`#define z_loan(x) _Generic((x),`) and overloads in C++
(`vendor/zenoh-pico/include/zenoh-pico/api/macros.h` @
`inline const z_loaned_keyexpr_t* z_loan(const z_owned_keyexpr_t& x)`).

### L4. Drop, release, advance

**Rule.** `_drop` ends a handle. `_release` only returns memory the program
lent (`zext_object_pool_release`, `zext_tls_memory_release`). The event
ring's read mark moves with `zext_event_advance`.

**Rationale.** One word per meaning. "Release" today means both returning
lent memory and moving a read mark.

### L5. Declare, new, from; one spelling of each word

**Rule.** Each verb has one meaning:

- `zext_declare_X(session, out, ...)` declares an entity on a session.
- `zext_X_new(out, ...)` builds a value from its parts.
- `zext_X_from_Y(out, y, ...)` builds it from another representation.
- `zext_X_new_in(out, storage, ...)` builds it in storage the program gives.
- `zext_X_storage_size(..., size_t *out)` says how much storage that takes.

One word has one spelling: `declaration`, not `decl`; `storage_size`, not
`bytes` beside `storage_size`.

**Precedent.** zenoh-pico's `z_declare_*` / `z_*_new`; Vulkan's
`vkCreate*` / `vkAllocate*` split.

### L6. The out parameter comes first in a constructor

**Rule.** A door that builds or declares something takes its out handle
first, or second after the session for a declaration. Where a door also
yields a closure that the program passes on, the closure comes first, as in
zenoh-pico's channels.

**Precedent.** zenoh-pico's `z_bytes_copy_from_buf(z_owned_bytes_t *this_,
...)` and `z_fifo_channel_sample_new(callback, handler, capacity)`.

### L7. Getters and setters

**Rule.** A door that reads one named property of an object is
`zext_X_get_Y(const X *, Y *out)`, or returns Y when it cannot fail. One
that writes a property is `zext_X_set_Y(X *, Y)`. This covers config
setters (`zext_config_set_Y`) and counters. A door that reads several
counters writes one sized struct, `zext_X_get_counts(const X *,
zext_X_counts_t *out)` (V3), never one out parameter per counter.

**Rationale.** Today the getters and setters use three forms (`zext_X_Y`,
`zext_X_set_Y`, `zext_X_Y_state`); with one form a reader can predict the
name.

### C1. Callbacks

**Rule.** A callback the library calls again and again is a closure
`zext_owned_closure_<event>_t`. `zext_closure_<event>(&c, call, drop,
context)` builds it, and the door that takes it takes the moved form. Its
`call` is `void call(const T *event, void *context)`: context last, as in
zenoh-pico. A callback that runs only inside the call that takes it (a
visitor, such as `zext_segment_piece_fn`) is a function pointer plus a
context, with the context also last. A vtable (`zext_transport_t`,
`zext_time_base_t`) passes its context first, as the receiver. A type never
mixes the two orders.

**Rationale.** A closure owns its context and states when it is dropped,
which a bare pointer pair cannot. One order per kind lets a reader see which
kind it is.

**Precedent.** zenoh-pico's `z_closure_sample(&c, call, drop, ctx)`
(`vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
`z_result_t z_closure_sample(z_owned_closure_sample_t *closure,`), whose
closure has the owned, loaned and moved forms
(`vendor/zenoh-pico/include/zenoh-pico/api/types.h` @
`_Z_OWNED_TYPE_VALUE(_z_closure_sample_t, closure_sample)`); COM vtables and
Linux `file_operations` (the object first).

### C2. One time abstraction

**Rule.** Everywhere the library reads monotonic time, it reads it from a
`zext_time_base` (`zext/handles.h` for the types, `zext/node.h` for its
doors). The millisecond clocks of today (`zext_stream_clock_fn`,
`zext_replay_clock_fn`) go; any ms32 form a door needs is derived by the
library from the time base. A door that takes the time as an argument
(`now_ms`) keeps it. The calendar clock source (`zext_clock_read_fn`,
seconds and nanoseconds since an epoch) is a different quantity and stays.

**Rationale.** Two clocks that disagree make a supervisor and a replay cache
judge the same silence differently.

### C3. The contract preamble and fixed tags

**Rule.** `zext.h`'s preamble states the defaults: who owns a passed
pointer, which thread may call, whether a door may be re-entered from a
callback, and what NULL means. A door states only how it departs from them,
using the fixed tags `@errors`, `@ownership`, `@threads`, `@callback`,
`@since` and `@requires`.

**Rationale.** Prose that each door repeats drifts. Tags can be checked: the
gate reads `@errors` against `zext/errors.h` (G2).

**Precedent.** Doxygen `@param` / `@return`; Vulkan's "Valid Usage" blocks.

### N1. One door per upstream verb

**Rule.** Each zenoh verb (put, delete, get, declare_X, open, close) has
one zext door: the upstream signature plus ONE sized options struct,
`ext`, as its last parameter. NULL takes the defaults. Each verb's struct
is its own, one to one with zenoh-pico's `z_X_options_t` and named
`zext_X_options_t`, with `zext_X_options_default` to fill it. No struct is
shared between verbs.

| Verb | Upstream options | zext options | Members (bundles in italics) |
|---|---|---|---|
| `zext_put` | `z_put_options_t` | `zext_put_options_t` | *qos*, *links*, *retry*, destination, attachment, report |
| `zext_delete` | `z_delete_options_t` | `zext_delete_options_t` | *qos*, *retry*, destination, attachment, report |
| `zext_publisher_put` | `z_publisher_put_options_t` | `zext_publisher_put_options_t` | *qos*, *retry*, destination, attachment, report |
| `zext_publisher_delete` | `z_publisher_delete_options_t` | `zext_publisher_delete_options_t` | *qos*, *retry*, destination, attachment, report |
| `zext_declare_publisher` | `z_publisher_options_t` | `zext_publisher_options_t` | *links*, destination |
| `zext_declare_subscriber` | `z_subscriber_options_t` | `zext_subscriber_options_t` | *links* |
| `zext_declare_queryable` | `z_queryable_options_t` | `zext_queryable_options_t` | *links* |
| `zext_declare_querier` | `z_querier_options_t` | `zext_querier_options_t` | *links* |
| `zext_liveliness_declare_token` | `z_liveliness_token_options_t` | `zext_liveliness_token_options_t` | *links* |
| `zext_liveliness_declare_subscriber` | `z_liveliness_subscriber_options_t` | `zext_liveliness_subscriber_options_t` | *links* |
| `zext_declare_keyexpr` | none upstream | `zext_keyexpr_options_t` | *links* |
| `zext_get` | `z_get_options_t` | `zext_get_options_t` | *links*, ended, destination, fallback |
| `zext_liveliness_get` | `z_liveliness_get_options_t` | `zext_liveliness_get_options_t` | ended, destination, fallback |
| `zext_open` | `z_open_options_t` | `zext_open_options_t` | declarations, count |
| `zext_close` | `z_close_options_t` | `zext_close_options_t` | declarations, count |
| `zext_declare_advanced_publisher` | `ze_advanced_publisher_options_t` | `zext_advanced_publisher_options_t` | *storage* |
| `zext_declare_advanced_subscriber` | `ze_advanced_subscriber_options_t` | `zext_advanced_subscriber_options_t` | *storage* |

A group of members that several verbs share is a bundle: a member struct of
ONE type, placed in each options struct that needs it. The bundles are:

- `zext_qos_t qos`: `stated`, congestion control, priority, reliability,
  express.
- `zext_link_set_t links`.
- `zext_retry_t retry`: attempts and delay.
- `zext_history_storage_t storage`: bytes, length, release, overflow.

A bundle has a fixed layout with explicit `reserved` members (S1) and no
`struct_size`. It grows only by a new member of the options structs that
need it (V3). `zext_session_step` has no upstream verb options: its report
stays an optional out parameter.

A door that merges several capabilities is present in a build with ANY
capability one of its `ext` members needs, and its Requires line names
them as "any of":

- `zext_put`: publication-options (qos, destination, attachment, report),
  publish-retry (retry) or switch-doors (links);
- `zext_delete`, `zext_publisher_put`, `zext_publisher_delete`:
  publication-options or publish-retry;
- `zext_declare_publisher`: publication-options or switch-doors (links);
- `zext_get`: Z_FEATURE_QUERY and get-options (ended), get-to-peer
  (destination) or switch-doors (links).

A member whose capability this build lacks, set to a non-default value, is
refused with `ZEXT_ERR_UNSUPPORTED`, and so is a reserved member set;
nothing is sent. A per-feature door duplicate (`_on_links`, `_with_retry`,
`_to_peer`, `_with_options`, `_report`) goes, and so do the structs that
several verbs shared.

**Rationale.** Features multiply, while verbs do not. A door per feature
pair is a combinatorial surface, and each pair has its own guard. One
struct per verb, mirroring upstream's, lets a program read the zext
options beside the upstream ones it already fills. A struct shared between
verbs would grow members that most of its verbs ignore.

**Precedent.** zenoh-pico's one `z_X_options_t` per verb with
`z_X_options_default`; Win32's `cbSize` as the only growth means.

### N2. No `void *` records

**Rule.** A record that holds one of several kinds is a tagged union of
per-kind structs: `zext_declaration_t`'s `callback`, `options` and
`entity` become `union { zext_declaration_subscriber_t subscriber; ... }`
under `kind`.

**Rationale.** A `void *` cannot be checked by the compiler, and the gate
cannot record its layout.

**Precedent.** Xlib's `XEvent` and SDL's `SDL_Event`: a type member,
then a union of per-kind structs.

### S1. No implicit padding

**Rule.** Every struct is laid out with no compiler-inserted padding, on
every target the ABI names. A gap is an explicit `reserved_*` member, which
the program must set to zero, and a door refuses a struct handed to it with a
reserved byte set (`ZEXT_ERR_UNSUPPORTED`), so a later revision that gives
the byte a meaning never reads an old program's garbage as a request. The gate
checks the layout (G2), and `pico_option_field_reader_gate.py` that every
reserved member of an options struct is read.

**Rationale.** Implicit padding differs between targets and carries stack
garbage across the boundary. An explicit member can later become a field.

**Precedent.** The Linux uAPI rule for ioctl structs (explicit `__u32 pad`).

### S2. `bool` for every truth value

**Rule.** A parameter, member or return that is true or false is `bool`
(`<stdbool.h>`). A `uint8_t` that holds 0 or 1 goes.

### S3. Typed constant families, no C enums

**Rule.** Every family of constants has a type, `typedef uintN_t
zext_X_t`, and casted `#define`s: `#define ZEXT_X_A ((zext_X_t)1)`. No C
`enum` crosses the boundary.

**Rationale.** `-fshort-enums` (common on MCU toolchains) changes an enum's
size. A typed integer has the same size on every compiler.

**Precedent.** The Linux uAPI; Vulkan forces 32 bits with `*_MAX_ENUM =
0x7FFFFFFF` for the same reason.

### S4. Dead members renamed `reserved_*`

**Rule.** A member no door reads any more keeps its place and is renamed
`reserved_<n>`, documented "must be zero".

### S5. One definition per struct

**Rule.** A struct is defined once, in one header. Where several structs
share a part, they include it as a member; nothing is defined twice under
different guards.

### S6. Every struct is tagged

**Rule.** `typedef struct zext_X_t { ... } zext_X_t;`. An anonymous struct
cannot be forward-declared, and C++ mangles its name by its typedef.
`zext_link_set_t` is anonymous today.

### H1. Feature guards on functions only

**Rule.** `ZEXT_FEATURE_*` guards wrap function declarations only. Types,
constants and error codes are declared in every build.

**Rationale.** A program that names a type in a struct of its own must
compile whatever the library's features; only calling a missing door may
fail. The gate's population then does not change with features.

**Precedent.** Vulkan declares every extension's types in `vulkan_core.h`;
the commands are what one checks for.

### H1a. Upstream-conditional types

**Rule.** A zext type that names a zenoh-pico type which zenoh-pico declares
only under a `Z_FEATURE_*` follows that type's condition: a struct with such
a member, the member of a union or struct that holds it, and a
`zext_pfn_X_t` with such a parameter are declared under the same
`Z_FEATURE_*`, and under nothing else (a `ZEXT_FEATURE_*` still never guards a
type). Such a member never decides the size of what holds it, so the layout
is one in every build, and the header check compiles every header under a
zenoh-pico configuration with those features off as well as with all on and
all off (`zext_declaration_token_t` and `Z_FEATURE_LIVELINESS`).

### H2. A header includes what it uses and compiles alone

**Rule.** Every shipped header compiles on its own after `zenoh-pico.h`, in
C99 and C++. Lane 0's check (each sub-header alone, all features on and
off) stays as a gate step.

### H3. The SPI lives in `zext_spi.h`

**Rule.** The core-to-extension interface (`zext_interface_*`,
`zext_additional_interface` and its struct types) moves to `zext_spi.h`.
That header is shipped for extension libraries and not included by
`zext.h`.

**Precedent.** Vulkan's `vk_icd.h` / `vk_layer.h` beside `vulkan.h`;
OpenSSL 3's `core_dispatch.h` for providers.

### H4. Test-only doors live in `zext_testing.h`

**Rule.** A door that exists so a test can force a state
(`zext_session_hold_transmit`) is a test hook of wz, not its product API: it
is declared in `zext_testing.h`, inside `#if ZEXT_FEATURE_TESTING_DOORS`, and
exported only by a build with the capability `testing-doors` (default off,
`deploy/wz-config.toml`), which the capability of every such door implies
(`transmit-hold`, the engine's hold behind that door). wz's own test builds
turn it on in the legs that call the doors; no release has it, which
`wz_config.py --check` holds: a release profile that turns on `testing-doors`
or a capability that implies it is refused, as is such a capability on by
default. The header is in no package and is not `#include`d by `zext.h`, and
the release-proof ledger has no row of its doors.

### H5. Stability classes and a Requires line

**Rule.** Each door is Stable (held by the baseline: within its ABI major it
only grows, R0) or Experimental (exported but not held so; marked `@since`
and `Experimental`), and states
`Requires: <capabilities>`. The prose "part of the unstable surface" goes.

**Precedent.** Vulkan's beta extensions (`VK_ENABLE_BETA_EXTENSIONS`).

### H6. Constants in their own section

**Rule.** Within a sub-header, the constant families come first, in a
section of their own, before the types and doors that use them.

### H7. `ZEXT_API` and `ZEXT_CALL` on every declaration

**Rule.** Every door is `ZEXT_API <ret> ZEXT_CALL zext_X(...)`, and every
function type that crosses the ABI has the convention `ZEXT_CALL`: each
`zext_pfn_X_t`, and each function the program hands the library, which the
library calls back: a closure's call (`zext_closure_<event>_callback_t`), a
vtable member (`zext_transport_t`, `zext_time_base_t`), a `zext_*_fn`
typedef and a function parameter (`zext_interface_run_in_callback`'s
`body`). The drop of a closure keeps zenoh-pico's
`z_closure_drop_callback_t`, which this library does not declare. `ZEXT_API`
expands to `__declspec(dllimport)` on Windows and to nothing elsewhere; a
program that links the library statically defines it empty first. The
library's build needs no `dllexport` and no visibility attribute: its doors
are Rust functions, which the Rust compiler exports. `ZEXT_CALL` fixes the
calling convention (`__cdecl` on Windows x86, nothing elsewhere). Both are
defined in `zext/api.h`, which `zext.h` includes first and every
sub-header that declares a door includes.

**Rationale.** dllimport saves a thunk on every call, and an explicit
convention keeps an x86 program built with `/Gz` from calling the library
wrongly.

**Precedent.** Vulkan's `VKAPI_ATTR` / `VKAPI_CALL`; Win32's `WINAPI`;
zlib's `ZEXPORT`. zenoh-pico marks none of its functions: its Windows DLL
exports every symbol of its build
(`vendor/zenoh-pico/CMakeLists.txt` @ `set(CMAKE_WINDOWS_EXPORT_ALL_SYMBOLS ON)`),
and a program reaches them through the linker's stubs.

### H8. A header states the contract, not the implementation

**Rule.** A shipped header, an example a package ships and a header of the
zenoh-c ABI's library say what a program sees, and state a behaviour by the
capability, the policy, the value or the code that states it. No comment,
string or identifier of them names the engine that runs a session, the
core's word "engine" for it, the language the library is written in, or a
component of the library. A behaviour two libraries may differ in is stated
by what tells them apart (a capability, a policy, a code a library may
answer, as in "ZEXT_ERR_UNSUPPORTED from a library that steps every session
on a thread of its own"), never by which engine one runs. No value a
program reads names a component either: a log record's module is a word of
what the record is about.

**Rationale.** Another implementation implements the same headers and
replaces the library, and a program's author reads them without the core's
design. A sentence that names an engine binds the contract to one
implementation, and a constant that names one makes every other
implementation answer a value that is not its own.

**As built.** `capi_manual.py --check` refuses each word of
`shipped_names.IMPLEMENTATION_WORDS` in the comments, the string and
character literals and the words of the identifiers of those texts.

### G1. Every function is in the gate's population

**Rule.** The ABI gate's population includes every exported function,
whatever its return type. Today 23 zext functions that return `bool`, and
`z_internal_session_check`, are missed; the suspected cause is where
`<stdbool.h>` is read from.

### G2. The gate checks the conventions it can

**Rule.** The gate checks, per struct, that `struct_size` is `size_t` and
that there is no implicit padding. It checks the guard rule (H1), and that
every error name in a door's text is defined (E1).

## 3. The door map

The table below lists every door of today, by sub-header (318 doors). Its
columns:

- **Final**: "as today" when the name and the parameter list stay; else the
  final signature, or the door it merges into.
- **Rules**: the rules that change the door. Every door also takes `ZEXT_API` /
  `ZEXT_CALL` (H7), a `zext_pfn_*_t` (D1), the C3 tags and a "since revision"
  note (V1). E1 and E2 also apply to its text. None of these is repeated per
  row.
- **Requires**: the build condition of today; for a door N1 gives an `ext`
  struct, that of its final form (N1). H5 writes it as the door's Requires
  line.
- **Lane**: the lane that writes the row.

Of the 318 doors:

- 154 stay as they are, apart from the rules applied to every door;
- 9 keep their signature and change header;
- 138 change name or signature;
- 17 merge into another door or go.

Lane names: L-version, L-errors and L-handles are Wave 1. W2-routing is
routing/publication, W2-config is config, and W2-session is
session/links/transport. W2-memory, W2-node and W2-features are Wave 2 too.
A row of `links.h` that N1 merges belongs to W2-routing, which owns the verbs.

A parameter written as `zext_loaned_X_t *` without `const` is an L1 change.

### 3.1 Doors of today

| Door today | Final header | Final | Rules | Requires | Lane |
|---|---|---|---|---|---|
| `zext_interface_version` | zext_spi.h | as today | H3 V2 V3 | any of e2e-sender / e2e-receiver / e2e-supervision / instance-key / message-catalog / replay-cache | W2-features |
| `zext_interface_session_facts` | zext_spi.h | as today | H3 V3 | any of e2e-sender / e2e-receiver / e2e-supervision / instance-key / message-catalog / replay-cache / Z_FEATURE_QUERY | W2-features |
| `zext_interface_runtime_facts` | zext_spi.h | as today | H3 V3 | any of e2e-sender / e2e-receiver / e2e-supervision / instance-key / message-catalog / replay-cache | W2-features |
| `zext_interface_bytes_view` | zext_spi.h | as today | H3 | any of e2e-sender / e2e-receiver / e2e-supervision / instance-key / message-catalog / replay-cache | W2-features |
| `zext_interface_run_in_callback` | zext_spi.h | as today | H3 C1 | any of e2e-sender / e2e-receiver / e2e-supervision / instance-key / message-catalog / replay-cache | W2-features |
| `zext_interface_declare_history_queryable` | zext_spi.h | as today | H3 | any of e2e-sender / e2e-receiver / e2e-supervision / instance-key / message-catalog / replay-cache, replay-cache | W2-features |
| `zext_interface_major_1` | zext_spi.h | as today | H3 V2 | any of e2e-sender / e2e-receiver / e2e-supervision / instance-key / message-catalog / replay-cache | W2-features |
| `zext_additional_interface` | zext_spi.h | as today | H3 V2 V3 | any of e2e-sender / e2e-receiver / e2e-supervision / instance-key / message-catalog / replay-cache | W2-features |
| `zext_conformance_digest` | zext/version.h | as today | H5 | conformance-digest | L-version |
| `zext_callbacks_refused` | zext/handles.h | `size_t zext_callbacks_get_refused(void)` | L7 | callbacks-refused | L-handles |
| `zext_config_policy` | zext/config.h | `z_result_t zext_config_set_policy(z_loaned_config_t *config, const char *policy, const char *value)` | L7 | config-policy | W2-config |
| `zext_config_profile` | zext/config.h | `z_result_t zext_config_set_profile(z_loaned_config_t *config, const char *profile)` | L7 | config-policy | W2-config |
| `zext_config_document` | zext/config.h | `z_result_t zext_config_apply_document(z_loaned_config_t *config, const char *json5)` | L5 | config-document | W2-config |
| `zext_runtime_limits_document` | zext/config.h | `z_result_t zext_runtime_limits_apply_document(const char *json5)` | L5 | config-document | W2-config |
| `zext_config_device_requires` | zext/config.h | `z_result_t zext_config_get_device_requires(const z_loaned_config_t *config, z_owned_string_t *out_requirement)` | L7 | device-requires | W2-config |
| `zext_config_drive` | zext/session.h | `z_result_t zext_config_set_drive(z_loaned_config_t *config, zext_drive_t drive)` | L7 S3 | Z_FEATURE_MULTI_THREAD, config-drive | W2-session |
| `zext_session_step_report` | zext/session.h | merged into `zext_session_step` | N1 | Z_FEATURE_MULTI_THREAD, session-step | W2-session |
| `zext_session_task_count` | zext/session.h | `z_result_t zext_session_get_task_count(const z_loaned_session_t *session, size_t *out)` | L7 | Z_FEATURE_MULTI_THREAD, session-step | W2-session |
| `zext_session_task_name` | zext/session.h | `z_result_t zext_session_get_task_name(const z_loaned_session_t *session, size_t index, const char **out)` | L7 | Z_FEATURE_MULTI_THREAD, session-step | W2-session |
| `zext_session_task_arm` | zext/session.h | as today | - | Z_FEATURE_MULTI_THREAD, session-step | W2-session |
| `zext_session_task_run` | zext/session.h | as today | - | Z_FEATURE_MULTI_THREAD, session-step | W2-session |
| `zext_session_task_cancel` | zext/session.h | as today | - | Z_FEATURE_MULTI_THREAD, session-step | W2-session |
| `zext_session_history_queryables` | zext/session.h | `z_result_t zext_session_set_history_queryables(const z_loaned_session_t *session, size_t share)` | L7 | Z_FEATURE_QUERYABLE | W2-session |
| `zext_session_hold_transmit` | zext_testing.h | as today | H4 | testing-doors (hold: transmit-hold, Z_FEATURE_MULTI_THREAD) | W2-session |
| `zext_open_declared` | zext/session.h | `z_result_t zext_open(z_owned_session_t *session, z_moved_config_t *config, const z_open_options_t *options, const zext_open_options_t *ext)` | N1 N2 (declarations in ext, zext_declaration_t a tagged union) | open-declared | W2-session |
| `zext_close_declared` | zext/session.h | `z_result_t zext_close(z_loaned_session_t *session, const z_close_options_t *options, const zext_close_options_t *ext)` | N1 N2 | open-declared | W2-session |
| `zext_session_step` | zext/session.h | `z_result_t zext_session_step(const z_loaned_session_t *session, uint32_t timeout_ms, zext_session_step_report_t *report)` | N1 (report NULL: no report) | Z_FEATURE_MULTI_THREAD, session-step | W2-session |
| `zext_link_set_from_slots` | zext/links.h | `z_result_t zext_link_set_from_slots(zext_link_set_t *out, const uint8_t *slots, size_t count)` | L6 S6 | switch-doors | W2-session |
| `zext_declare_publisher_on_links` | zext/links.h | merged into `zext_declare_publisher` | N1 (ext.links) | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_declare_subscriber_on_links` | zext/links.h | merged into `zext_declare_subscriber` | N1 (ext.links) | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_declare_queryable_on_links` | zext/links.h | merged into `zext_declare_queryable` | N1 (ext.links) | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_liveliness_declare_token_on_links` | zext/links.h | merged into `zext_liveliness_declare_token` | N1 (ext.links) | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_liveliness_declare_subscriber_on_links` | zext/links.h | merged into `zext_liveliness_declare_subscriber` | N1 (ext.links) | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_declare_querier_on_links` | zext/links.h | merged into `zext_declare_querier` | N1 (ext.links) | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_get_on_links` | zext/links.h | merged into `zext_get` | N1 (ext.links) | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_put_on_links` | zext/links.h | merged into `zext_put` | N1 (ext.links) | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_declare_keyexpr_on_links` | zext/links.h | merged into `zext_declare_keyexpr` | N1 (ext.links) | keyexpr-on-links | W2-routing |
| `zext_publisher_get_matching_links` | zext/links.h | as today | - | matching-links, Z_FEATURE_QUERY | W2-session |
| `zext_querier_get_matching_links` | zext/links.h | as today | - | matching-links, Z_FEATURE_QUERY | W2-session |
| `zext_publisher_link_set` | zext/links.h | `z_result_t zext_publisher_get_link_set(const z_loaned_publisher_t *publisher, zext_entity_links_t *out)` | L7 | link-set-reads, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-session |
| `zext_subscriber_link_set` | zext/links.h | `z_result_t zext_subscriber_get_link_set(const z_loaned_subscriber_t *subscriber, zext_entity_links_t *out)` | L7 | link-set-reads, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-session |
| `zext_queryable_link_set` | zext/links.h | `z_result_t zext_queryable_get_link_set(const z_loaned_queryable_t *queryable, zext_entity_links_t *out)` | L7 | link-set-reads, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-session |
| `zext_querier_link_set` | zext/links.h | `z_result_t zext_querier_get_link_set(const z_loaned_querier_t *querier, zext_entity_links_t *out)` | L7 | link-set-reads, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-session |
| `zext_liveliness_token_link_set` | zext/links.h | `z_result_t zext_liveliness_token_get_link_set(const z_loaned_liveliness_token_t *token, zext_entity_links_t *out)` | L7 | link-set-reads, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-session |
| `zext_keyexpr_link_set` | zext/links.h | `z_result_t zext_keyexpr_get_link_set(const z_loaned_keyexpr_t *keyexpr, zext_entity_links_t *out)` | L7 | keyexpr-on-links | W2-session |
| `zext_config_link_sets` | zext/links.h | `z_result_t zext_config_set_link_sets(z_loaned_config_t *config, const zext_link_set_t *sets, size_t count)` | L7 | entity-link-table | W2-session |
| `zext_link_settings_default` | zext/links.h | as today | - | link-settings | W2-session |
| `zext_config_link_settings` | zext/links.h | `z_result_t zext_config_set_link_settings(z_loaned_config_t *config, const char *locator, const zext_link_settings_t *settings)` | L7 | link-settings | W2-session |
| `zext_sample_link_peer` | zext/links.h | `z_result_t zext_sample_get_link_peer(const z_loaned_sample_t *sample, z_id_t *out)` | L7 | link-peer | W2-session |
| `zext_query_link_peer` | zext/links.h | `z_result_t zext_query_get_link_peer(const z_loaned_query_t *query, z_id_t *out)` | L7 | link-peer, Z_FEATURE_QUERYABLE | W2-session |
| `zext_query_get_request_id` | zext/links.h | `z_result_t zext_query_get_request_id(const z_loaned_query_t *query, uint32_t *out)` | L7 | query-request-id, Z_FEATURE_QUERYABLE | W2-session |
| `zext_reply_link_peer` | zext/links.h | `z_result_t zext_reply_get_link_peer(const z_loaned_reply_t *reply, z_id_t *out)` | L7 | link-peer, Z_FEATURE_QUERY | W2-session |
| `zext_declare_link_events_listener` | zext/links.h | `z_result_t zext_declare_link_events_listener(const z_loaned_session_t *session, z_owned_link_events_listener_t *listener, zext_moved_closure_link_event_with_cause_t *callback, z_link_events_listener_options_t *options)` | C1 | Z_FEATURE_CONNECTIVITY, link-event-cause | W2-session |
| `zext_link_event_cause` | zext/links.h | `z_result_t zext_link_event_get_cause(const zext_loaned_link_event_with_cause_t *event, zext_link_cause_t *out)` | L7 L2 | Z_FEATURE_CONNECTIVITY, link-event-cause | W2-session |
| `zext_link_event_with_cause_clone` | zext/links.h | `z_result_t zext_link_event_with_cause_clone(zext_owned_link_event_with_cause_t *dst, const zext_loaned_link_event_with_cause_t *src)` | L2 | Z_FEATURE_CONNECTIVITY, link-event-cause | W2-session |
| `zext_link_event_with_cause_drop` | zext/links.h | `void zext_link_event_with_cause_drop(zext_moved_link_event_with_cause_t *event)` | L2 | Z_FEATURE_CONNECTIVITY, link-event-cause | W2-session |
| `zext_link_facts` | zext/links.h | `z_result_t zext_link_get_facts(const z_loaned_session_t *session, const z_loaned_link_t *link, zext_link_facts_t *out)` | L7 | Z_FEATURE_CONNECTIVITY, link-facts | W2-session |
| `zext_session_links` | zext/links.h | `z_result_t zext_session_get_links(const z_loaned_session_t *session, zext_session_links_t *out)` | L7 | Z_FEATURE_CONNECTIVITY, link-facts | W2-session |
| `zext_transport_new` | zext/transport.h | as today | - | app-transport | W2-session |
| `zext_config_transport` | zext/transport.h | `z_result_t zext_config_set_transport(z_loaned_config_t *config, const zext_loaned_transport_t *transport)` | L7 | app-transport | W2-session |
| `zext_transport_received` | zext/transport.h | as today | - | app-transport | W2-session |
| `zext_transport_event` | zext/transport.h | `z_result_t zext_transport_event(const zext_loaned_transport_t *transport, zext_link_t link, zext_link_event_t event)` | S3 (zext_link_event_t a uint8_t typedef) | app-transport | W2-session |
| `zext_transport_failed` | zext/transport.h | as today | - | app-transport | W2-session |
| `zext_transport_accepted` | zext/transport.h | as today | - | app-transport | W2-session |
| `zext_transport_loan` | zext/transport.h | as today | L2 | app-transport | W2-session |
| `zext_transport_move` | zext/transport.h | as today | L2 | app-transport | W2-session |
| `zext_transport_drop` | zext/transport.h | as today | L2 | app-transport | W2-session |
| `zext_internal_transport_null` | zext/transport.h | as today | L2 | app-transport | W2-session |
| `zext_internal_transport_check` | zext/transport.h | as today | L2 | app-transport | W2-session |
| `zext_group_binding` | zext/transport.h | `z_result_t zext_group_binding_from_locator(zext_group_binding_t *out, const char *locator)` | L5 L6 | app-transport | W2-session |
| `zext_decl_watch_declare` | zext/routing.h | `z_result_t zext_declare_declaration_listener(const z_loaned_session_t *session, zext_owned_declaration_listener_t *listener, zext_entity_kind_t entity, zext_moved_closure_declaration_event_t *callback, const zext_declaration_listener_options_t *options)` | L5 C1 S3 N1 (options NULL: defaults) | any of remote-declaration-watch / declarations-synced-event | W2-routing |
| `zext_decl_watch_drop` | zext/routing.h | `void zext_undeclare_declaration_listener(zext_moved_declaration_listener_t *listener)` | L2 L5 (and zext_declaration_listener_drop) | any of remote-declaration-watch / declarations-synced-event | W2-routing |
| `zext_decl_watch_options_default` | zext/routing.h | `void zext_declaration_listener_options_default(zext_declaration_listener_options_t *options)` | L5 | any of remote-declaration-watch / declarations-synced-event | W2-routing |
| `zext_decl_watch_declare_with_options` | zext/routing.h | merged into `zext_declare_declaration_listener` | N1 L5 | any of remote-declaration-watch / declarations-synced-event | W2-routing |
| `zext_get_to_peer` | zext/routing.h | merged into `zext_get` | N1 (ext.destination) | Z_FEATURE_QUERY, get-to-peer | W2-routing |
| `zext_get_options_default` | zext/routing.h | as today | - | Z_FEATURE_QUERY, any of get-options / get-to-peer / switch-doors | W2-routing |
| `zext_get` | zext/routing.h | `z_result_t zext_get(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr, const char *parameters, z_moved_closure_reply_t *callback, z_get_options_t *options, const zext_get_options_t *ext)` | N1 (ext gains links) | Z_FEATURE_QUERY, any of get-options / get-to-peer / switch-doors | W2-routing |
| `zext_liveliness_get` | zext/routing.h | `z_result_t zext_liveliness_get(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr, z_moved_closure_reply_t *callback, z_liveliness_get_options_t *options, const zext_liveliness_get_options_t *ext)` | N1 (its own options struct) | Z_FEATURE_QUERY, get-options, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_config_key_set` | zext/routing.h | `z_result_t zext_config_set_key_set(z_loaned_config_t *config, const zext_key_set_t *set)` | L7 | key-set-closed | W2-routing |
| `zext_liveliness_token_state` | zext/routing.h | `z_result_t zext_liveliness_token_get_state(const z_loaned_liveliness_token_t *token, zext_liveliness_token_state_t *out)` | L7 | token-state | W2-routing |
| `zext_redeclare` | zext/routing.h | `z_result_t zext_session_redeclare(const z_loaned_session_t *session)` | L5 | redeclare | W2-routing |
| `zext_subscriber_redeclare` | zext/routing.h | as today | - | redeclare | W2-routing |
| `zext_queryable_redeclare` | zext/routing.h | as today | - | redeclare, Z_FEATURE_QUERYABLE | W2-routing |
| `zext_liveliness_token_redeclare` | zext/routing.h | as today | - | redeclare, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_config_key_ids` | zext/routing.h | `z_result_t zext_config_set_key_ids(z_loaned_config_t *config, const uint16_t *ids, const char *const *keys, size_t count)` | L7 | shared-key-ids | W2-routing |
| `zext_config_key_wire_form_for` | zext/routing.h | `z_result_t zext_config_set_key_wire_form(z_loaned_config_t *config, const char *locator, const char *form)` | L7 | shared-key-ids | W2-routing |
| `zext_segment_sender_new` | zext/publication.h | as today | - | segment-sender | W2-routing |
| `zext_segment_put_options_default` | zext/publication.h | as today | - | segment-sender | W2-routing |
| `zext_segment_sender_put` | zext/publication.h | as today | - | segment-sender | W2-routing |
| `zext_segment_sender_split` | zext/publication.h | `z_result_t zext_segment_sender_split(const zext_loaned_segment_sender_t *this_, const uint8_t *message, size_t len, size_t chunk_bytes, zext_segment_piece_fn *emit, void *context, zext_segment_result_t *result, z_owned_string_t *refusal)` | C1 (emit takes context last) | segment-sender | W2-routing |
| `zext_segment_sender_next` | zext/publication.h | `bool zext_segment_sender_get_next(const zext_loaned_segment_sender_t *this_, uint64_t *out)` | L7 | segment-sender | W2-routing |
| `zext_segment_sender_set` | zext/publication.h | `z_result_t zext_segment_sender_set_next(zext_loaned_segment_sender_t *this_, uint64_t value)` | L7 L1 | segment-sender | W2-routing |
| `zext_segment_sender_loan` | zext/publication.h | as today | L2 | segment-sender | W2-routing |
| `zext_segment_sender_move` | zext/publication.h | as today | L2 | segment-sender | W2-routing |
| `zext_segment_sender_drop` | zext/publication.h | as today | L2 | segment-sender | W2-routing |
| `zext_internal_segment_sender_null` | zext/publication.h | as today | L2 | segment-sender | W2-routing |
| `zext_internal_segment_sender_check` | zext/publication.h | as today | L2 | segment-sender | W2-routing |
| `zext_put_with_retry` | zext/publication.h | merged into `zext_put` | N1 (ext.retry) | publish-retry | W2-routing |
| `zext_delete_with_retry` | zext/publication.h | merged into `zext_delete` | N1 (ext.retry) | publish-retry | W2-routing |
| `zext_publisher_put_with_retry` | zext/publication.h | merged into `zext_publisher_put` | N1 (ext.retry) | publish-retry | W2-routing |
| `zext_publisher_delete_with_retry` | zext/publication.h | merged into `zext_publisher_delete` | N1 (ext.retry) | publish-retry | W2-routing |
| `zext_locality_allows_local` | zext/publication.h | as today | - | locality-check | W2-routing |
| `zext_locality_allows_remote` | zext/publication.h | as today | - | locality-check | W2-routing |
| `zext_locality_is_valid` | zext/publication.h | `bool zext_locality_is_valid(z_locality_t locality)` | - | locality-check | W2-routing |
| `zext_encoding_parts` | zext/publication.h | `z_result_t zext_encoding_get_parts(const z_loaned_encoding_t *encoding, zext_encoding_parts_t *out)` | L7 | encoding-parts | W2-routing |
| `zext_publication_options_default` | zext/publication.h | removed: one default per verb, `zext_put_options_default`, `zext_delete_options_default`, `zext_publisher_put_options_default`, `zext_publisher_delete_options_default` | N1 | publication-options | W2-routing |
| `zext_put` | zext/publication.h | `z_result_t zext_put(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr, z_moved_bytes_t *payload, const z_put_options_t *options, const zext_put_options_t *ext)` | N1 (qos, links, retry bundles) | any of publication-options / publish-retry / switch-doors | W2-routing |
| `zext_delete` | zext/publication.h | `z_result_t zext_delete(const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr, const z_delete_options_t *options, const zext_delete_options_t *ext)` | N1 (qos, retry bundles) | any of publication-options / publish-retry | W2-routing |
| `zext_publisher_put` | zext/publication.h | `z_result_t zext_publisher_put(const z_loaned_publisher_t *publisher, z_moved_bytes_t *payload, const z_publisher_put_options_t *options, const zext_publisher_put_options_t *ext)` | N1 (qos, retry bundles) | any of publication-options / publish-retry | W2-routing |
| `zext_publisher_delete` | zext/publication.h | `z_result_t zext_publisher_delete(const z_loaned_publisher_t *publisher, const z_publisher_delete_options_t *options, const zext_publisher_delete_options_t *ext)` | N1 (qos, retry bundles) | any of publication-options / publish-retry | W2-routing |
| `zext_publisher_declare_options_default` | zext/publication.h | `void zext_publisher_options_default(zext_publisher_options_t *options)` | N1 (its verb's own struct) | any of publication-options / switch-doors | W2-routing |
| `zext_declare_publisher` | zext/publication.h | `z_result_t zext_declare_publisher(const z_loaned_session_t *session, z_owned_publisher_t *publisher, const z_loaned_keyexpr_t *keyexpr, const z_publisher_options_t *options, const zext_publisher_options_t *ext)` | N1 (links bundle) | any of publication-options / switch-doors | W2-routing |
| `zext_publisher_settings` | zext/publication.h | `z_result_t zext_publisher_get_settings(const z_loaned_publisher_t *publisher, zext_publisher_settings_t *out)` | L7 | publisher-settings | W2-routing |
| `zext_publisher_set_settings` | zext/publication.h | as today | - | publisher-settings | W2-routing |
| `zext_publisher_encoding` | zext/publication.h | `z_result_t zext_publisher_get_encoding(const z_loaned_publisher_t *publisher, zext_encoding_parts_t *out)` | L7 | publisher-settings | W2-routing |
| `zext_object_pool_bytes` | zext/memory.h | `z_result_t zext_object_pool_storage_size(const zext_object_pool_counts_t *counts, size_t *out)` | L5 | object-pool | W2-memory |
| `zext_object_pool_reserve` | zext/memory.h | as today | - | object-pool | W2-memory |
| `zext_object_pool_place` | zext/memory.h | as today | - | object-pool, object-pool-region | W2-memory |
| `zext_object_pool_class` | zext/memory.h | `z_result_t zext_object_pool_get_class(size_t class_index, zext_object_pool_class_t *out)` | L7 | object-pool | W2-memory |
| `zext_object_pool_release` | zext/memory.h | as today | - | object-pool | W2-memory |
| `zext_channel_options_default` | zext/memory.h | as today | - | placed-channels | W2-memory |
| `zext_channel_storage_held` | zext/memory.h | as today | - | placed-channels | W2-memory |
| `zext_channel_sample_bytes` | zext/memory.h | `z_result_t zext_channel_sample_storage_size(const zext_channel_options_t *options, size_t *out)` | L5 | placed-channels | W2-memory |
| `zext_channel_sample_place` | zext/memory.h | `z_result_t zext_channel_sample_new_in(z_owned_closure_sample_t *callback, zext_owned_channel_sample_t *channel, void *storage, size_t len, const zext_channel_options_t *options)` | L5 L6 | placed-channels | W2-memory |
| `zext_channel_sample_try_recv` | zext/memory.h | as today | - | placed-channels | W2-memory |
| `zext_channel_sample_recv` | zext/memory.h | as today | - | placed-channels, Z_FEATURE_MULTI_THREAD | W2-memory |
| `zext_channel_sample_counts` | zext/memory.h | `z_result_t zext_channel_sample_get_counts(const zext_loaned_channel_sample_t *channel, zext_channel_counts_t *out)` | L7 | placed-channels | W2-memory |
| `zext_channel_sample_loan` | zext/memory.h | as today | L2 | placed-channels | W2-memory |
| `zext_channel_sample_move` | zext/memory.h | as today | L2 | placed-channels | W2-memory |
| `zext_channel_sample_drop` | zext/memory.h | as today | L2 | placed-channels | W2-memory |
| `zext_internal_channel_sample_null` | zext/memory.h | as today | L2 | placed-channels | W2-memory |
| `zext_internal_channel_sample_check` | zext/memory.h | as today | L2 | placed-channels | W2-memory |
| `zext_channel_query_bytes` | zext/memory.h | `z_result_t zext_channel_query_storage_size(const zext_channel_options_t *options, size_t *out)` | L5 | placed-channels, Z_FEATURE_QUERYABLE | W2-memory |
| `zext_channel_query_place` | zext/memory.h | `z_result_t zext_channel_query_new_in(z_owned_closure_query_t *callback, zext_owned_channel_query_t *channel, void *storage, size_t len, const zext_channel_options_t *options)` | L5 L6 | placed-channels, Z_FEATURE_QUERYABLE | W2-memory |
| `zext_channel_query_try_recv` | zext/memory.h | as today | - | placed-channels, Z_FEATURE_QUERYABLE | W2-memory |
| `zext_channel_query_recv` | zext/memory.h | as today | - | placed-channels, Z_FEATURE_QUERYABLE, Z_FEATURE_MULTI_THREAD | W2-memory |
| `zext_channel_query_counts` | zext/memory.h | `z_result_t zext_channel_query_get_counts(const zext_loaned_channel_query_t *channel, zext_channel_counts_t *out)` | L7 | placed-channels, Z_FEATURE_QUERYABLE | W2-memory |
| `zext_channel_query_loan` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERYABLE | W2-memory |
| `zext_channel_query_move` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERYABLE | W2-memory |
| `zext_channel_query_drop` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERYABLE | W2-memory |
| `zext_internal_channel_query_null` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERYABLE | W2-memory |
| `zext_internal_channel_query_check` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERYABLE | W2-memory |
| `zext_channel_reply_bytes` | zext/memory.h | `z_result_t zext_channel_reply_storage_size(const zext_channel_options_t *options, size_t *out)` | L5 | placed-channels, Z_FEATURE_QUERY | W2-memory |
| `zext_channel_reply_place` | zext/memory.h | `z_result_t zext_channel_reply_new_in(z_owned_closure_reply_t *callback, zext_owned_channel_reply_t *channel, void *storage, size_t len, const zext_channel_options_t *options)` | L5 L6 | placed-channels, Z_FEATURE_QUERY | W2-memory |
| `zext_channel_reply_try_recv` | zext/memory.h | as today | - | placed-channels, Z_FEATURE_QUERY | W2-memory |
| `zext_channel_reply_recv` | zext/memory.h | as today | - | placed-channels, Z_FEATURE_QUERY, Z_FEATURE_MULTI_THREAD | W2-memory |
| `zext_channel_reply_counts` | zext/memory.h | `z_result_t zext_channel_reply_get_counts(const zext_loaned_channel_reply_t *channel, zext_channel_counts_t *out)` | L7 | placed-channels, Z_FEATURE_QUERY | W2-memory |
| `zext_channel_reply_loan` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERY | W2-memory |
| `zext_channel_reply_move` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERY | W2-memory |
| `zext_channel_reply_drop` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERY | W2-memory |
| `zext_internal_channel_reply_null` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERY | W2-memory |
| `zext_internal_channel_reply_check` | zext/memory.h | as today | L2 | placed-channels, Z_FEATURE_QUERY | W2-memory |
| `zext_object_pool_kind` | zext/memory.h | `z_result_t zext_object_pool_get_kind(size_t kind, zext_object_pool_kind_t *out)` | L7 | object-pool | W2-memory |
| `zext_tls_memory_place` | zext/memory.h | as today | - | tls-mbedtls | W2-memory |
| `zext_tls_memory_release` | zext/memory.h | as today | - | tls-mbedtls | W2-memory |
| `zext_session_memory` | zext/memory.h | `z_result_t zext_session_get_memory(const z_loaned_session_t *session, zext_session_memory_t *out)` | L7 | session-memory | W2-memory |
| `zext_session_memory_row` | zext/memory.h | `z_result_t zext_session_get_memory_row(const z_loaned_session_t *session, size_t index, zext_session_memory_row_t *out)` | L7 | session-memory | W2-memory |
| `zext_history_storage_size` | zext/memory.h | `z_result_t zext_history_storage_size(size_t samples, size_t sample_bytes, size_t *out)` | E4 L5 | Z_FEATURE_ADVANCED_PUBLICATION | W2-memory |
| `zext_advanced_subscriber_storage_size` | zext/memory.h | `z_result_t zext_advanced_subscriber_storage_size(size_t samples, size_t sample_bytes, size_t *out)` | E4 L5 | Z_FEATURE_ADVANCED_SUBSCRIPTION | W2-memory |
| `zext_declare_advanced_publisher_in` | zext/memory.h | `z_result_t zext_declare_advanced_publisher(const z_loaned_session_t *session, ze_owned_advanced_publisher_t *publisher, const z_loaned_keyexpr_t *keyexpr, const ze_advanced_publisher_options_t *options, const zext_advanced_publisher_options_t *ext)` | N1 (storage bundle) | Z_FEATURE_ADVANCED_PUBLICATION | W2-memory |
| `zext_declare_advanced_subscriber_in` | zext/memory.h | `z_result_t zext_declare_advanced_subscriber(const z_loaned_session_t *session, ze_owned_advanced_subscriber_t *subscriber, const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback, ze_advanced_subscriber_options_t *options, const zext_advanced_subscriber_options_t *ext)` | N1 (storage bundle) | Z_FEATURE_ADVANCED_SUBSCRIPTION | W2-memory |
| `zext_advanced_subscriber_losses` | zext/memory.h | `z_result_t zext_advanced_subscriber_get_losses(const ze_loaned_advanced_subscriber_t *sub, zext_advanced_subscriber_losses_t *out)` | L7 | Z_FEATURE_ADVANCED_SUBSCRIPTION | W2-memory |
| `zext_session_history_clock` | zext/memory.h | `z_result_t zext_session_set_history_clock(const z_loaned_session_t *session, zext_clock_read_fn *read, void *context)` | L7 C1 (read takes context last) | Z_FEATURE_ADVANCED_PUBLICATION | W2-memory |
| `zext_config_session_region` | zext/memory.h | `z_result_t zext_config_set_session_region(z_loaned_config_t *config, void *base, size_t len)` | L7 | object-pool-region | W2-memory |
| `zext_session_region_state` | zext/memory.h | `z_result_t zext_session_region_get_state(const void *base, zext_session_region_state_t *out)` | L7 | object-pool-region | W2-memory |
| `zext_clock_source_register` | zext/node.h | `z_result_t zext_clock_source_register(uint32_t *out_handle, zext_clock_read_fn *read, void *context)` | L6 C1 | clock-source | W2-node |
| `zext_clock_source_unregister` | zext/node.h | as today | - | clock-source | W2-node |
| `zext_clock_report` | zext/node.h | `z_result_t zext_clock_report(zext_clock_event_t event)` | S3 | clock-source | W2-node |
| `zext_clock_get_time` | zext/node.h | `z_result_t zext_clock_get_time(uint64_t *secs, uint32_t *nanos)` | L7 | clock-source | W2-node |
| `zext_event_emit` | zext/node.h | as today | - | event-ring | W2-node |
| `zext_event_read` | zext/node.h | as today | - | event-ring | W2-node |
| `zext_event_release` | zext/node.h | `z_result_t zext_event_advance(uint64_t upto)` | L4 | event-ring | W2-node |
| `zext_event_dropped` | zext/node.h | `uint32_t zext_event_get_dropped(void)` | L7 | event-ring | W2-node |
| `zext_supervision_set_hook` | zext/node.h | `z_result_t zext_supervision_set_hook(zext_moved_closure_supervision_t *hook)` | C1 | supervision | W2-node |
| `zext_supervision_start` | zext/node.h | as today | - | supervision | W2-node |
| `zext_supervision_feed` | zext/node.h | as today | - | supervision | W2-node |
| `zext_supervision_stop` | zext/node.h | as today | - | supervision | W2-node |
| `zext_supervision_check` | zext/node.h | as today | - | supervision | W2-node |
| `zext_supervision_healthy` | zext/node.h | `bool zext_supervision_get_healthy(void)` | L7 S2 | supervision | W2-node |
| `zext_supervision_state` | zext/node.h | `zext_supervision_state_t zext_supervision_get_state(uint8_t checkpoint)` | L7 S3 | supervision | W2-node |
| `zext_snapshot_set_source` | zext/node.h | `z_result_t zext_snapshot_set_source(zext_snapshot_source_fn *read, void *context)` | C1 (read takes context last) | resource-snapshot | W2-node |
| `zext_snapshot_poll` | zext/node.h | as today | - | resource-snapshot | W2-node |
| `zext_snapshot_size` | zext/node.h | `size_t zext_snapshot_get_size(void)` | L7 | resource-snapshot | W2-node |
| `zext_snapshot_read` | zext/node.h | as today | - | resource-snapshot | W2-node |
| `zext_time_base_new` | zext/node.h | as today | - | time-base | W2-node |
| `zext_config_time_base` | zext/node.h | `z_result_t zext_config_set_time_base(z_loaned_config_t *config, const zext_loaned_time_base_t *time_base)` | L7 C2 | time-base | W2-node |
| `zext_time_base_advanced` | zext/node.h | as today | C2 | time-base | W2-node |
| `zext_time_base_loan` | zext/node.h | as today | L2 | time-base | W2-node |
| `zext_time_base_move` | zext/node.h | as today | L2 | time-base | W2-node |
| `zext_time_base_drop` | zext/node.h | as today | L2 | time-base | W2-node |
| `zext_internal_time_base_null` | zext/node.h | as today | L2 | time-base | W2-node |
| `zext_internal_time_base_check` | zext/node.h | as today | L2 | time-base | W2-node |
| `zext_stream_supervisor_new` | zext/e2e.h | `z_result_t zext_stream_supervisor_new(zext_owned_stream_supervisor_t *this_, zext_stream_slot_t *slots, size_t slot_count, uint8_t *values, size_t value_cell, uint32_t start_delay_ms, const zext_loaned_time_base_t *time_base)` | C2 | e2e-supervision | W2-features |
| `zext_stream_supervisor_add` | zext/e2e.h | `z_result_t zext_stream_supervisor_add(zext_loaned_stream_supervisor_t *this_, uint32_t period_ms, uint16_t factor, uint32_t sender, bool awaited, uint32_t *out_stream)` | L1 | e2e-supervision | W2-features |
| `zext_stream_supervisor_received` | zext/e2e.h | as today | - | e2e-supervision | W2-features |
| `zext_stream_supervisor_set_condition` | zext/e2e.h | `z_result_t zext_stream_supervisor_set_condition(zext_loaned_stream_supervisor_t *this_, bool holds)` | L1 | e2e-supervision | W2-features |
| `zext_stream_supervisor_set_sender_present` | zext/e2e.h | `z_result_t zext_stream_supervisor_set_sender_present(zext_loaned_stream_supervisor_t *this_, uint32_t sender, bool present)` | L1 | e2e-supervision | W2-features |
| `zext_stream_supervisor_set_callback` | zext/e2e.h | `z_result_t zext_stream_supervisor_set_callback(zext_loaned_stream_supervisor_t *this_, zext_moved_closure_stream_loss_t *callback)` | L1 C1 | e2e-supervision | W2-features |
| `zext_stream_supervisor_poll` | zext/e2e.h | as today | - | e2e-supervision | W2-features |
| `zext_stream_supervisor_stream_errors` | zext/e2e.h | `z_result_t zext_stream_supervisor_get_stream_errors(const zext_loaned_stream_supervisor_t *this_, uint32_t stream, uint8_t *out)` | L7 | e2e-supervision | W2-features |
| `zext_stream_supervisor_node_errors` | zext/e2e.h | `uint8_t zext_stream_supervisor_get_node_errors(const zext_loaned_stream_supervisor_t *this_)` | L7 | e2e-supervision | W2-features |
| `zext_stream_supervisor_phase` | zext/e2e.h | `zext_stream_phase_t zext_stream_supervisor_get_phase(const zext_loaned_stream_supervisor_t *this_)` | L7 S3 | e2e-supervision | W2-features |
| `zext_stream_supervisor_notify` | zext/e2e.h | `zext_stream_notify_t zext_stream_supervisor_get_notify(const zext_loaned_stream_supervisor_t *this_)` | L7 S3 (`ZEXT_STREAM_NO_SUPERVISOR` split per family: `ZEXT_STREAM_NOTIFY_NO_SUPERVISOR`, 255) | e2e-supervision | W2-features |
| `zext_stream_supervisor_start_task` | zext/e2e.h | as today | - | e2e-supervision, Z_FEATURE_MULTI_THREAD | W2-features |
| `zext_stream_supervisor_stop_task` | zext/e2e.h | as today | - | e2e-supervision, Z_FEATURE_MULTI_THREAD | W2-features |
| `zext_stream_supervisor_loan` | zext/e2e.h | as today | L2 | e2e-supervision | W2-features |
| `zext_stream_supervisor_move` | zext/e2e.h | as today | L2 | e2e-supervision | W2-features |
| `zext_stream_supervisor_drop` | zext/e2e.h | as today | L2 | e2e-supervision | W2-features |
| `zext_internal_stream_supervisor_null` | zext/e2e.h | as today | L2 | e2e-supervision | W2-features |
| `zext_internal_stream_supervisor_check` | zext/e2e.h | as today | L2 | e2e-supervision | W2-features |
| `zext_e2e_sender_options_default` | zext/e2e.h | as today | - | e2e-sender | W2-features |
| `zext_e2e_sender_new` | zext/e2e.h | as today | - | e2e-sender | W2-features |
| `zext_e2e_sender_frame_size` | zext/e2e.h | `z_result_t zext_e2e_sender_get_frame_size(const zext_loaned_e2e_sender_t *this_, size_t payload_len, size_t *out)` | L7 | e2e-sender | W2-features |
| `zext_e2e_sender_protect` | zext/e2e.h | as today | - | e2e-sender | W2-features |
| `zext_e2e_sender_next` | zext/e2e.h | `bool zext_e2e_sender_get_next(const zext_loaned_e2e_sender_t *this_, size_t stream, uint64_t *out)` | L7 | e2e-sender | W2-features |
| `zext_e2e_sender_set` | zext/e2e.h | `z_result_t zext_e2e_sender_set_next(zext_loaned_e2e_sender_t *this_, size_t stream, uint64_t value)` | L7 L1 | e2e-sender | W2-features |
| `zext_e2e_sender_loan` | zext/e2e.h | as today | L2 | e2e-sender | W2-features |
| `zext_e2e_sender_move` | zext/e2e.h | as today | L2 | e2e-sender | W2-features |
| `zext_e2e_sender_drop` | zext/e2e.h | as today | L2 | e2e-sender | W2-features |
| `zext_internal_e2e_sender_null` | zext/e2e.h | as today | L2 | e2e-sender | W2-features |
| `zext_internal_e2e_sender_check` | zext/e2e.h | as today | L2 | e2e-sender | W2-features |
| `zext_e2e_receiver_options_default` | zext/e2e.h | as today | - | e2e-receiver | W2-features |
| `zext_e2e_receiver_new` | zext/e2e.h | as today | - | e2e-receiver | W2-features |
| `zext_e2e_receiver_judge` | zext/e2e.h | as today | - | e2e-receiver | W2-features |
| `zext_e2e_receiver_counts` | zext/e2e.h | `z_result_t zext_e2e_receiver_get_counts(const zext_loaned_e2e_receiver_t *this_, zext_e2e_receiver_counts_t *out)` | L7 V3 (a sized counts struct) | e2e-receiver, e2e-sender-demux | W2-features |
| `zext_e2e_receiver_slot_sender` | zext/e2e.h | `bool zext_e2e_receiver_get_slot_sender(const zext_loaned_e2e_receiver_t *this_, size_t slot, uint64_t *out)` | L7 | e2e-receiver, e2e-sender-demux | W2-features |
| `zext_e2e_receiver_loan` | zext/e2e.h | as today | L2 | e2e-receiver | W2-features |
| `zext_e2e_receiver_move` | zext/e2e.h | as today | L2 | e2e-receiver | W2-features |
| `zext_e2e_receiver_drop` | zext/e2e.h | as today | L2 | e2e-receiver | W2-features |
| `zext_internal_e2e_receiver_null` | zext/e2e.h | as today | L2 | e2e-receiver | W2-features |
| `zext_internal_e2e_receiver_check` | zext/e2e.h | as today | L2 | e2e-receiver | W2-features |
| `zext_replay_publisher_storage_size` | zext/replay.h | `z_result_t zext_replay_publisher_storage_size(const zext_replay_shape_t *shape, size_t *out)` | E4 L5 | replay-cache | W2-features |
| `zext_replay_publisher_new` | zext/replay.h | as today | - | replay-cache | W2-features |
| `zext_replay_publisher_record` | zext/replay.h | as today | - | replay-cache | W2-features |
| `zext_replay_publisher_put` | zext/replay.h | `z_result_t zext_replay_publisher_put(const zext_loaned_replay_publisher_t *this_, size_t instance, uint64_t time_ms, const uint8_t *frame, size_t len, zext_replay_kind_t kind, zext_replay_dispatch_t *dispatch)` | S3 | replay-cache | W2-features |
| `zext_replay_serve_options_default` | zext/replay.h | as today | - | replay-cache | W2-features |
| `zext_replay_publisher_serve` | zext/replay.h | as today | - | replay-cache | W2-features |
| `zext_replay_publisher_phase` | zext/replay.h | `zext_replay_phase_t zext_replay_publisher_get_phase(const zext_loaned_replay_publisher_t *this_)` | L7 S3 | replay-cache | W2-features |
| `zext_replay_publisher_counts` | zext/replay.h | `z_result_t zext_replay_publisher_get_counts(const zext_loaned_replay_publisher_t *this_, zext_replay_publisher_counts_t *out)` | L7 | replay-cache | W2-features |
| `zext_replay_publisher_loan` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_replay_publisher_move` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_replay_publisher_drop` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_internal_replay_publisher_null` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_internal_replay_publisher_check` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_replay_subscriber_options_default` | zext/replay.h | as today | - | replay-cache | W2-features |
| `zext_replay_subscriber_new` | zext/replay.h | `z_result_t zext_replay_subscriber_new(zext_owned_replay_subscriber_t *this_, const z_loaned_session_t *session, const z_loaned_keyexpr_t *keyexpr, const char *suffix, zext_moved_e2e_receiver_t *receiver, zext_moved_closure_replay_sample_t *callback, const zext_replay_subscriber_options_t *options)` | C1 C2 (clock leaves options for a time base) | replay-cache | W2-features |
| `zext_replay_subscriber_poll` | zext/replay.h | as today | - | replay-cache | W2-features |
| `zext_replay_subscriber_phase` | zext/replay.h | `zext_replay_phase_t zext_replay_subscriber_get_phase(const zext_loaned_replay_subscriber_t *this_)` | L7 S3 | replay-cache | W2-features |
| `zext_replay_subscriber_counts` | zext/replay.h | `z_result_t zext_replay_subscriber_get_counts(const zext_loaned_replay_subscriber_t *this_, zext_replay_subscriber_counts_t *out)` | L7 | replay-cache | W2-features |
| `zext_replay_subscriber_loan` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_replay_subscriber_move` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_replay_subscriber_drop` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_internal_replay_subscriber_null` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_internal_replay_subscriber_check` | zext/replay.h | as today | L2 | replay-cache | W2-features |
| `zext_message_catalog_new` | zext/catalog.h | as today | - | message-catalog | W2-features |
| `zext_message_catalog_len` | zext/catalog.h | as today | - | message-catalog | W2-features |
| `zext_message_catalog_find` | zext/catalog.h | as today | - | message-catalog | W2-features |
| `zext_message_catalog_find_id` | zext/catalog.h | as today | - | message-catalog | W2-features |
| `zext_message_catalog_node` | zext/catalog.h | `z_result_t zext_message_catalog_find_node(const zext_loaned_message_catalog_t *this_, const char *name, size_t *out_node)` | L5 | message-catalog | W2-features |
| `zext_message_catalog_entry` | zext/catalog.h | `z_result_t zext_message_catalog_get_entry(const zext_loaned_message_catalog_t *this_, size_t index, zext_message_entry_t *out)` | L7 | message-catalog | W2-features |
| `zext_message_catalog_direction` | zext/catalog.h | `zext_message_direction_t zext_message_catalog_get_direction(const zext_loaned_message_catalog_t *this_, size_t index, size_t node)` | L7 S3 | message-catalog | W2-features |
| `zext_message_catalog_supervision_start_delay` | zext/catalog.h | `uint32_t zext_message_catalog_get_supervision_start_delay(const zext_loaned_message_catalog_t *this_)` | L7 | message-catalog | W2-features |
| `zext_message_catalog_e2e_sender_new` | zext/catalog.h | `z_result_t zext_e2e_sender_from_catalog(zext_owned_e2e_sender_t *this_, const zext_loaned_message_catalog_t *catalog, size_t index, size_t node, const zext_e2e_sender_options_t *options, z_owned_string_t *refusal)` | L5 L6 | message-catalog, e2e-sender | W2-features |
| `zext_message_catalog_e2e_receiver_new` | zext/catalog.h | `z_result_t zext_e2e_receiver_from_catalog(zext_owned_e2e_receiver_t *this_, const zext_loaned_message_catalog_t *catalog, size_t index, size_t node, z_owned_string_t *refusal)` | L5 L6 | message-catalog, e2e-receiver | W2-features |
| `zext_message_catalog_supervision_rows` | zext/catalog.h | `z_result_t zext_message_catalog_get_supervision_rows(const zext_loaned_message_catalog_t *this_, size_t index, size_t node, size_t *out_rows, z_owned_string_t *refusal)` | L7 | message-catalog, e2e-supervision | W2-features |
| `zext_message_catalog_supervise` | zext/catalog.h | as today | - | message-catalog, e2e-supervision | W2-features |
| `zext_message_catalog_loan` | zext/catalog.h | as today | L2 | message-catalog | W2-features |
| `zext_message_catalog_move` | zext/catalog.h | as today | L2 | message-catalog | W2-features |
| `zext_message_catalog_drop` | zext/catalog.h | as today | L2 | message-catalog | W2-features |
| `zext_internal_message_catalog_null` | zext/catalog.h | as today | L2 | message-catalog | W2-features |
| `zext_internal_message_catalog_check` | zext/catalog.h | as today | L2 | message-catalog | W2-features |
| `zext_instance_keyer_options_default` | zext/payload.h | as today | - | instance-key | W2-features |
| `zext_instance_keyer_from_descriptor_set` | zext/payload.h | as today | - | instance-key | W2-features |
| `zext_instance_keyer_new` | zext/payload.h | as today | - | instance-key, proto-text | W2-features |
| `zext_instance_keyer_instances` | zext/payload.h | `z_result_t zext_instance_keyer_get_instances(const zext_loaned_instance_keyer_t *this_, size_t *out)` | L7 | instance-key | W2-features |
| `zext_instance_keyer_index` | zext/payload.h | as today | - | instance-key | W2-features |
| `zext_instance_keyer_flush` | zext/payload.h | as today | - | instance-key | W2-features |
| `zext_instance_keyer_counts` | zext/payload.h | `z_result_t zext_instance_keyer_get_counts(const zext_loaned_instance_keyer_t *this_, zext_instance_keyer_counts_t *out)` | L7 V3 (a sized counts struct) | instance-key | W2-features |
| `zext_instance_keyer_last` | zext/payload.h | `z_result_t zext_instance_keyer_get_last(const zext_loaned_instance_keyer_t *this_, size_t instance, uint8_t *out, size_t capacity, size_t *len)` | L7 | instance-key | W2-features |
| `zext_instance_keyer_set_last` | zext/payload.h | `z_result_t zext_instance_keyer_set_last(zext_loaned_instance_keyer_t *this_, size_t instance, const uint8_t *value, size_t len)` | L1 | instance-key | W2-features |
| `zext_instance_keyer_judge` | zext/payload.h | as today | - | instance-key, e2e-receiver | W2-features |
| `zext_instance_keyer_protect` | zext/payload.h | as today | - | instance-key, e2e-sender | W2-features |
| `zext_instance_keyer_loan` | zext/payload.h | as today | L2 | instance-key | W2-features |
| `zext_instance_keyer_move` | zext/payload.h | as today | L2 | instance-key | W2-features |
| `zext_instance_keyer_drop` | zext/payload.h | as today | L2 | instance-key | W2-features |
| `zext_internal_instance_keyer_null` | zext/payload.h | as today | L2 | instance-key | W2-features |
| `zext_internal_instance_keyer_check` | zext/payload.h | as today | L2 | instance-key | W2-features |
| `zext_payload_schema_from_descriptor_set` | zext/payload.h | as today | - | message-payload | W2-features |
| `zext_payload_schema_new` | zext/payload.h | as today | - | message-payload, proto-text | W2-features |
| `zext_payload_schema_loan` | zext/payload.h | as today | L2 | message-payload | W2-features |
| `zext_payload_schema_move` | zext/payload.h | as today | L2 | message-payload | W2-features |
| `zext_payload_schema_drop` | zext/payload.h | as today | L2 | message-payload | W2-features |
| `zext_internal_payload_schema_null` | zext/payload.h | as today | L2 | message-payload | W2-features |
| `zext_internal_payload_schema_check` | zext/payload.h | as today | L2 | message-payload | W2-features |
| `zext_message_payload_options_default` | zext/payload.h | as today | - | message-payload | W2-features |
| `zext_message_payload_storage_size` | zext/payload.h | `z_result_t zext_message_payload_storage_size(size_t fields, size_t bytes, size_t *out)` | E4 L5 | message-payload | W2-features |
| `zext_message_payload_new` | zext/payload.h | as today | - | message-payload | W2-features |
| `zext_message_payload_key_expr` | zext/payload.h | `const char * zext_message_payload_get_key_expr(const zext_loaned_message_payload_t *this_)` | L7 | message-payload | W2-features |
| `zext_message_payload_set_int` | zext/payload.h | `z_result_t zext_message_payload_set_int(zext_loaned_message_payload_t *this_, const char *path, int64_t value, z_owned_string_t *refusal)` | L1 E5 | message-payload | W2-features |
| `zext_message_payload_set_uint` | zext/payload.h | `z_result_t zext_message_payload_set_uint(zext_loaned_message_payload_t *this_, const char *path, uint64_t value, z_owned_string_t *refusal)` | L1 E5 | message-payload | W2-features |
| `zext_message_payload_set_double` | zext/payload.h | `z_result_t zext_message_payload_set_double(zext_loaned_message_payload_t *this_, const char *path, double value, z_owned_string_t *refusal)` | L1 E5 | message-payload | W2-features |
| `zext_message_payload_set_bool` | zext/payload.h | `z_result_t zext_message_payload_set_bool(zext_loaned_message_payload_t *this_, const char *path, bool value, z_owned_string_t *refusal)` | L1 E5 | message-payload | W2-features |
| `zext_message_payload_set_string` | zext/payload.h | `z_result_t zext_message_payload_set_string(zext_loaned_message_payload_t *this_, const char *path, const char *value, z_owned_string_t *refusal)` | L1 E5 | message-payload | W2-features |
| `zext_message_payload_set_bytes` | zext/payload.h | `z_result_t zext_message_payload_set_bytes(zext_loaned_message_payload_t *this_, const char *path, const uint8_t *data, size_t len, z_owned_string_t *refusal)` | L1 E5 | message-payload | W2-features |
| `zext_message_payload_get_int` | zext/payload.h | `z_result_t zext_message_payload_get_int(const zext_loaned_message_payload_t *this_, const char *path, int64_t *out, z_owned_string_t *refusal)` | E5 | message-payload | W2-features |
| `zext_message_payload_get_uint` | zext/payload.h | `z_result_t zext_message_payload_get_uint(const zext_loaned_message_payload_t *this_, const char *path, uint64_t *out, z_owned_string_t *refusal)` | E5 | message-payload | W2-features |
| `zext_message_payload_get_double` | zext/payload.h | `z_result_t zext_message_payload_get_double(const zext_loaned_message_payload_t *this_, const char *path, double *out, z_owned_string_t *refusal)` | E5 | message-payload | W2-features |
| `zext_message_payload_get_bool` | zext/payload.h | `z_result_t zext_message_payload_get_bool(const zext_loaned_message_payload_t *this_, const char *path, bool *out, z_owned_string_t *refusal)` | E5 | message-payload | W2-features |
| `zext_message_payload_get_string` | zext/payload.h | `z_result_t zext_message_payload_get_string(const zext_loaned_message_payload_t *this_, const char *path, char *out, size_t capacity, size_t *len, z_owned_string_t *refusal)` | E5 | message-payload | W2-features |
| `zext_message_payload_get_bytes` | zext/payload.h | `z_result_t zext_message_payload_get_bytes(const zext_loaned_message_payload_t *this_, const char *path, uint8_t *out, size_t capacity, size_t *len, z_owned_string_t *refusal)` | E5 | message-payload | W2-features |
| `zext_message_payload_count` | zext/payload.h | `z_result_t zext_message_payload_get_count(const zext_loaned_message_payload_t *this_, const char *path, size_t *out, z_owned_string_t *refusal)` | L7 E5 | message-payload | W2-features |
| `zext_message_payload_clear` | zext/payload.h | `z_result_t zext_message_payload_clear(zext_loaned_message_payload_t *this_, const char *path, z_owned_string_t *refusal)` | L1 E5 | message-payload | W2-features |
| `zext_message_payload_reset` | zext/payload.h | `z_result_t zext_message_payload_reset(zext_loaned_message_payload_t *this_)` | L1 | message-payload | W2-features |
| `zext_message_payload_encode` | zext/payload.h | `z_result_t zext_message_payload_encode(const zext_loaned_message_payload_t *this_, uint8_t *out, size_t capacity, size_t *written, z_owned_string_t *refusal)` | E5 | message-payload | W2-features |
| `zext_message_payload_decode` | zext/payload.h | `z_result_t zext_message_payload_decode(zext_loaned_message_payload_t *this_, const uint8_t *bytes, size_t len, z_owned_string_t *refusal)` | L1 E5 | message-payload | W2-features |
| `zext_message_payload_refusal` | zext/payload.h | removed: the refusal parameter of each door | E5 | message-payload | W2-features |
| `zext_message_payload_loan` | zext/payload.h | as today | L2 | message-payload | W2-features |
| `zext_message_payload_move` | zext/payload.h | as today | L2 | message-payload | W2-features |
| `zext_message_payload_drop` | zext/payload.h | as today | L2 | message-payload | W2-features |
| `zext_internal_message_payload_null` | zext/payload.h | as today | L2 | message-payload | W2-features |
| `zext_internal_message_payload_check` | zext/payload.h | as today | L2 | message-payload | W2-features |

### 3.2 New doors

| Door | Header | Signature | Rules | Requires | Lane |
|---|---|---|---|---|---|
| `zext_version_info` | zext/version.h | `z_result_t zext_version_info(zext_version_info_t *out)` | V4 | always | L-version |
| `zext_capability_present` | zext/version.h | `bool zext_capability_present(zext_capability_t cap)` | D1 | capability-query | L-version |
| `zext_loan`, `zext_loan_mut`, `zext_move`, `zext_drop` | zext/handles.h | macros: C11 `_Generic` over every handle, C++ overloads | L3 | always | L-handles |
| `zext_closure_<event>` with `zext_closure_<event>_loan` / `_move` / `_drop` / `_call` and `zext_internal_closure_<event>_null` / `_check`, for the events `declaration_event`, `link_event_with_cause`, `supervision`, `stream_loss`, `replay_sample`, `transfer` | zext/handles.h | `z_result_t zext_closure_<event>(zext_owned_closure_<event>_t *closure, void (*call)(const <T> *event, void *context), void (*drop)(void *context), void *context)` | C1 L2 | the door that takes it | L-handles |
| `zext_declare_subscriber` | zext/routing.h | `z_result_t zext_declare_subscriber(const z_loaned_session_t *session, z_owned_subscriber_t *subscriber, const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback, const z_subscriber_options_t *options, const zext_subscriber_options_t *ext)` | N1 | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_declare_queryable` | zext/routing.h | `z_result_t zext_declare_queryable(const z_loaned_session_t *session, z_owned_queryable_t *queryable, const z_loaned_keyexpr_t *keyexpr, z_moved_closure_query_t *callback, const z_queryable_options_t *options, const zext_queryable_options_t *ext)` | N1 | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_declare_querier` | zext/routing.h | `z_result_t zext_declare_querier(const z_loaned_session_t *session, z_owned_querier_t *querier, const z_loaned_keyexpr_t *keyexpr, z_querier_options_t *options, const zext_querier_options_t *ext)` | N1 | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_liveliness_declare_token` | zext/routing.h | `z_result_t zext_liveliness_declare_token(const z_loaned_session_t *session, z_owned_liveliness_token_t *token, const z_loaned_keyexpr_t *keyexpr, const z_liveliness_token_options_t *options, const zext_liveliness_token_options_t *ext)` | N1 | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_liveliness_declare_subscriber` | zext/routing.h | `z_result_t zext_liveliness_declare_subscriber(const z_loaned_session_t *session, z_owned_subscriber_t *subscriber, const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback, z_liveliness_subscriber_options_t *options, const zext_liveliness_subscriber_options_t *ext)` | N1 | switch-doors, Z_FEATURE_QUERY, Z_FEATURE_QUERYABLE, Z_FEATURE_LIVELINESS | W2-routing |
| `zext_declare_keyexpr` | zext/routing.h | `z_result_t zext_declare_keyexpr(const z_loaned_session_t *session, z_owned_keyexpr_t *declared, const z_loaned_keyexpr_t *keyexpr, const zext_keyexpr_options_t *ext)` | N1 | keyexpr-on-links | W2-routing |
| `zext_X_options_default` for X in `put`, `delete`, `publisher_put`, `publisher_delete`, `subscriber`, `queryable`, `querier`, `liveliness_token`, `liveliness_subscriber`, `keyexpr`, `liveliness_get`, `open`, `close` | the verb's header | `void zext_X_options_default(zext_X_options_t *options)`: nothing stated, written no further than `struct_size` | N1 | as the verb | W2-routing (`open`, `close`: W2-session) |
| `zext_advanced_publisher_options_default`, `zext_advanced_subscriber_options_default` | zext/memory.h | as above | N1 | as the verb | W2-memory |
| `zext_declaration_listener_loan` / `_move` / `_drop`, `zext_internal_declaration_listener_null` / `_check` | zext/routing.h | the L2 set over `zext_owned_declaration_listener_t` | L2 | as the listener | W2-routing |
| `zext_link_event_with_cause_loan` / `_move`, `zext_internal_link_event_with_cause_null` / `_check` | zext/links.h | the L2 set over `zext_owned_link_event_with_cause_t` | L2 | as the event | W2-session |
| `zext_X_loan_mut` for X in `segment_sender`, `e2e_sender`, `stream_supervisor`, `instance_keyer`, `message_payload` | the X's header | `zext_loaned_X_t *zext_X_loan_mut(zext_owned_X_t *this_)` | L1 | as X | W2-features (`segment_sender`: W2-routing) |
| `zext_transfer_receiver_storage_size`, `_options_default`, `_new_in`, `_receive`, `_poll`, `_reset`, `_get_phase`, `_get_counts`, `_loan`, `_loan_mut`, `_move`, `_drop`, `zext_internal_transfer_receiver_null` / `_check` | zext/transfer.h | as the header states them (`docs/design/zext-transfer.md` section 8): `new_in` takes the moved `zext_moved_e2e_receiver_t` and the moved `zext_moved_closure_transfer_t` on every path, the refusal last | L1 L2 L5 L6 L7 E5 C1 C2 V3 | transfer-receiver | W2-features |
| `zext_transfer_sender_options_default`, `_new`, `_put`, `_split`, `_get_frame_size`, `_get_next`, `_set_next`, `_loan`, `_loan_mut`, `_move`, `_drop`, `zext_internal_transfer_sender_null` / `_check` | zext/transfer.h | as the header states them (`docs/design/zext-transfer.md` section 8): `new` takes the moved `zext_moved_e2e_sender_t` on every path, `split` hands each frame to a `zext_transfer_frame_fn` with the context last, the refusal last | L1 L2 L7 E5 C1 V3 | transfer-sender | W2-features |
| `zext_transfer_endpoint_storage_size`, `_options_default`, `_new_in`, `_find_channel`, `_receive`, `_send`, `_send_keyed`, `_cancel`, `_cancel_received`, `_node_gone`, `_poll`, `_get_next_due`, `_next_put`, `_settle`, `_next_event`, `_give_back`, `_loan`, `_move`, `_drop`, `zext_internal_transfer_endpoint_null` / `_check` | zext/transfer_endpoint.h | as the header states them: `new_in` takes the program's storage and the protocol as JSON text, the refusal last; every door that moves the endpoint's time takes `now_ms`; a link lost is the program's to say (`_node_gone`); no door calls into the program, what came of a message is pulled (`_next_event`) | L1 L2 L5 L7 E5 C2 V3 V3a S1 | transfer-endpoint | W2-features |
| `zext_transfer_binding_options_default`, `zext_transfer_endpoint_bind`, `_drive` | zext/transfer_endpoint.h | the endpoint bound to a session, the adapter over the doors above made of public doors: a subscriber on each channel's key, its sample received from the node at the far end of its link (`zext_sample_get_link_peer`), a transport closed ending the transfers with its node, and the puts made by `_drive` through `zext_put`'s destination; the binding keeps the endpoint's time, so the doors that hand a bound endpoint samples, puts or a time are refused (`Z_EINVAL`) | L1 L2 L5 L7 E5 S1 | Z_FEATURE_CONNECTIVITY, transfer-endpoint, publication-options, link-peer | W2-features |
| `zext_e2e_sender_protect_cell` | zext/e2e.h | `z_result_t zext_e2e_sender_protect_cell(const zext_loaned_e2e_sender_t *this_, size_t stream, const zext_e2e_cell_t *cell, const uint8_t *payload, size_t len, uint8_t *out, size_t capacity, size_t *written, uint64_t *counter, z_owned_string_t *refusal)`: a frame that states its message cell, on the stream's one counter | V3 E5 | e2e-sender | W2-features |
| `zext_e2e_receiver_judge_no_data` | zext/e2e.h | `z_result_t zext_e2e_receiver_judge_no_data(const zext_loaned_e2e_receiver_t *this_, size_t stream, uint64_t now_ms, zext_e2e_verdict_t *out)`: the verdict on a cycle with no frame, `ZEXT_E2E_NO_NEW_DATA`, moving nothing | V3 E5 | e2e-receiver | W2-features |
| `zext_e2e_receiver_preset_counter` | zext/e2e.h | `z_result_t zext_e2e_receiver_preset_counter(const zext_loaned_e2e_receiver_t *this_, size_t stream, uint64_t counter)`: the counter a stream holds as accepted before its next frame, so its first frame is judged as a step | V3 E5 | e2e-receiver | W2-features |
| `zext_e2e_receiver_judge_cell` | zext/e2e.h | `z_result_t zext_e2e_receiver_judge_cell(const zext_loaned_e2e_receiver_t *this_, size_t stream, const zext_e2e_cell_t *cell, const uint8_t *frame, size_t len, uint64_t now_ms, zext_e2e_verdict_t *out)`: a frame judged with the parts of its message cell expected for it alone, in place of the receiver's | V3 E5 | e2e-cell-expect | W2-features |
| `zext_pfn_<door>_t` for every door | the door's header | a pointer typedef of the door's final signature | D1 | none (types are unconditional, H1) | the lane of the door |

### 3.3 Callback types

| Type today | Final | Rules | Lane |
|---|---|---|---|
| `zext_decl_watch_fn`, `zext_decl_watch_drop_fn` | `zext_owned_closure_declaration_event_t` (call `(const zext_declaration_event_t *, void *)`) | C1 L5 | L-handles (type), W2-routing (door) |
| `zext_link_event_with_cause_callback_t` | `zext_owned_closure_link_event_with_cause_t` | C1 | L-handles, W2-session |
| `zext_supervision_hook_fn` | `zext_owned_closure_supervision_t` (call `(const zext_supervision_expiry_t *, void *)`) | C1 N2 | L-handles, W2-node |
| `zext_stream_loss_fn` | `zext_owned_closure_stream_loss_t` (call `(const zext_stream_loss_t *, void *)`) | C1 | L-handles, W2-features |
| `zext_replay_deliver_fn`, `zext_replay_drop_fn` | `zext_owned_closure_replay_sample_t` (call `(const zext_replay_sample_t *, void *)`) | C1 | L-handles, W2-features |
| `zext_stream_clock_fn` | removed: a `const zext_loaned_time_base_t *` | C2 | W2-features |
| `zext_replay_clock_fn` | removed: a time base in `zext_replay_subscriber_options_t` and in the replay publisher's options | C2 | W2-features |
| `zext_get_end_fn` | `void (*)(zext_get_end_t end, void *context)`, a member of `zext_get_options_t` and `zext_liveliness_get_options_t` | C1 S3 | W2-routing |
| `zext_segment_piece_fn` | `z_result_t (*)(const uint8_t *piece, size_t len, void *context)` (a visitor) | C1 | W2-routing |
| `zext_transfer_frame_fn` | `z_result_t (*)(const uint8_t *frame, size_t len, void *context)` (a visitor) | C1 | W2-features |
| `zext_history_release_fn` | `void (*)(void *bytes, void *context)` | C1 | W2-memory |
| `zext_clock_read_fn` | `z_result_t (*)(uint64_t *secs, uint32_t *nanos, void *context)` (a calendar clock, C2 keeps it) | C1 E1 | W2-node |
| `zext_snapshot_source_fn` | `z_result_t (*)(zext_resource_reading_t *out, void *context)` | C1 E1 | W2-node |
| `zext_transport_t`, `zext_time_base_t` | vtables, context first, as today | C1 | W2-session, W2-node |

The `int8_t` returns of today's source functions become `z_result_t`, so a
source answers in the same codes as a door (E1).

### 3.4 Constant families

Each family is a typed integer under S3. A getter that answers for a null or
dropped handle answers a value of its own family for that (255); no constant
belongs to two families.

| Type | Header | Constants | Lane |
|---|---|---|---|
| `zext_message_direction_t` | zext/catalog.h | `ZEXT_MESSAGE_PUBLISHES`, `ZEXT_MESSAGE_SUBSCRIBES` | W3-b |
| `zext_message_has_t` | zext/catalog.h | `ZEXT_MESSAGE_HAS_PERIOD`, `ZEXT_MESSAGE_HAS_PROTECTION`, `ZEXT_MESSAGE_HAS_SENDERS`, `ZEXT_MESSAGE_HAS_INSTANCE_KEY`, `ZEXT_MESSAGE_HAS_REPLAY`, `ZEXT_MESSAGE_HAS_SUPERVISION`, `ZEXT_MESSAGE_HAS_SEGMENT_PROFILE` | W3-b |
| `zext_stream_phase_t` | zext/e2e.h | `ZEXT_STREAM_UNCLOCKED`, `ZEXT_STREAM_DELAYING`, `ZEXT_STREAM_INACTIVE`, `ZEXT_STREAM_ACTIVE`, `ZEXT_STREAM_NO_SUPERVISOR` | W3-b |
| `zext_stream_notify_t` | zext/e2e.h | `ZEXT_STREAM_NOTIFY_STATUS_ONLY`, `ZEXT_STREAM_NOTIFY_LAST_VALUE`, `ZEXT_STREAM_NOTIFY_NO_SUPERVISOR` | W3-b |
| `zext_e2e_rollover_t` | zext/e2e.h | `ZEXT_E2E_ROLLOVER_REFUSE`, `ZEXT_E2E_ROLLOVER_WRAP` | W3-b |
| `zext_e2e_keying_t` | zext/e2e.h | `ZEXT_E2E_KEYING_INDEXED`, `ZEXT_E2E_KEYING_SENDERS_ARRIVAL`, `ZEXT_E2E_KEYING_SENDERS_BOUND` | W3-b |
| `zext_e2e_status_t` | zext/e2e.h | `ZEXT_E2E_OK`, `ZEXT_E2E_FIRST`, `ZEXT_E2E_REPEATED`, `ZEXT_E2E_OUT_OF_RANGE`, `ZEXT_E2E_COUNTER_ERROR`, `ZEXT_E2E_INTEGRITY`, `ZEXT_E2E_UNSLOTTED`, `ZEXT_E2E_NO_NEW_DATA` | W3-b |
| `zext_e2e_failed_t` | zext/e2e.h | `ZEXT_E2E_FAILED_CRC`, `ZEXT_E2E_FAILED_IDENT`, `ZEXT_E2E_FAILED_LENGTH`, `ZEXT_E2E_FAILED_SHORT`, `ZEXT_E2E_FAILED_FIELD`, `ZEXT_E2E_FAILED_SIZE` | W3-b |
| `zext_e2e_unslotted_t` | zext/e2e.h | `ZEXT_E2E_SLOTTED`, `ZEXT_E2E_NOT_LISTED`, `ZEXT_E2E_SLOTS_FULL` | W3-b |
| `zext_e2e_has_t` | zext/e2e.h | `ZEXT_E2E_HAS_COUNTER`, `ZEXT_E2E_HAS_STEP`, `ZEXT_E2E_HAS_KIND`, `ZEXT_E2E_HAS_RESULT`, `ZEXT_E2E_HAS_SENDER`, `ZEXT_E2E_HAS_STREAM`, `ZEXT_E2E_HAS_SILENCE` | W3-b |
| `zext_replay_kind_t` | zext/replay.h | `ZEXT_REPLAY_SEND_PERIODIC`, `ZEXT_REPLAY_SEND_EVENT` | W3-b |
| `zext_replay_dispatch_t` | zext/replay.h | `ZEXT_REPLAY_SENT`, `ZEXT_REPLAY_HELD`, `ZEXT_REPLAY_HELD_REPLACED`, `ZEXT_REPLAY_DEFERRED`, `ZEXT_REPLAY_DEFERRED_OVERWROTE` | W3-b |
| `zext_replay_phase_t` | zext/replay.h | `ZEXT_REPLAY_SERVING_IDLE`, `ZEXT_REPLAY_SERVING_ANSWERING`, `ZEXT_REPLAY_SERVING_RELEASING`, `ZEXT_REPLAY_NO_CACHE`, `ZEXT_REPLAY_ROUND_IDLE`, `ZEXT_REPLAY_ROUND_ASKING`, `ZEXT_REPLAY_ROUND_ANSWERING`, `ZEXT_REPLAY_ROUND_ABANDONED`, `ZEXT_REPLAY_ROUND_LIVE`, `ZEXT_REPLAY_NO_SUBSCRIBER` | W3-b |
| `zext_replay_shape_kind_t` | zext/replay.h | `ZEXT_REPLAY_SHAPE_FRAME_PER_SAMPLE`, `ZEXT_REPLAY_SHAPE_SEGMENTED` | W3-b |
| `zext_replay_live_t` | zext/replay.h | `ZEXT_REPLAY_LIVE_DELIVER`, `ZEXT_REPLAY_LIVE_HOLD_BACK` | W3-b |
| `zext_transfer_outcome_t` | zext/transfer.h | `ZEXT_TRANSFER_FIRST`, `ZEXT_TRANSFER_CONTINUING`, `ZEXT_TRANSFER_CLOSING`, `ZEXT_TRANSFER_WHOLE`, `ZEXT_TRANSFER_DUPLICATE`, `ZEXT_TRANSFER_DUPLICATE_DIFFERS`, `ZEXT_TRANSFER_LATE`, `ZEXT_TRANSFER_REFUSED`, `ZEXT_TRANSFER_NOT_INTACT`, `ZEXT_TRANSFER_NOT_SEGMENT`, `ZEXT_TRANSFER_UNSLOTTED` | W3-b |
| `zext_transfer_refusal_t` | zext/transfer.h | `ZEXT_TRANSFER_REFUSAL_NONE`, `ZEXT_TRANSFER_REFUSAL_EMPTY_TOTAL`, `ZEXT_TRANSFER_REFUSAL_TOTAL_PAST_MAX`, `ZEXT_TRANSFER_REFUSAL_EMPTY_CHUNK`, `ZEXT_TRANSFER_REFUSAL_PAST_TOTAL`, `ZEXT_TRANSFER_REFUSAL_MISALIGNED`, `ZEXT_TRANSFER_REFUSAL_WRONG_LENGTH`, `ZEXT_TRANSFER_REFUSAL_END_MARKER_DISAGREES`, `ZEXT_TRANSFER_REFUSAL_TOTAL_DISAGREES` | W3-b |
| `zext_transfer_ending_t` | zext/transfer.h | `ZEXT_TRANSFER_ENDING_NONE`, `ZEXT_TRANSFER_ENDING_SUPERSEDED`, `ZEXT_TRANSFER_ENDING_SILENCE`, `ZEXT_TRANSFER_ENDING_DEADLINE`, `ZEXT_TRANSFER_ENDING_RESET` | W3-b |
| `zext_transfer_rollover_t` | zext/transfer.h | `ZEXT_TRANSFER_ROLLOVER_REFUSE`, `ZEXT_TRANSFER_ROLLOVER_RESTART` | W3-b |
| `zext_transfer_phase_t` | zext/transfer.h | `ZEXT_TRANSFER_IDLE`, `ZEXT_TRANSFER_RECEIVING`, `ZEXT_TRANSFER_COMPLETE`, `ZEXT_TRANSFER_NO_RECEIVER` | W3-b |
| `zext_transfer_class_t` | zext/transfer_endpoint.h | `ZEXT_TRANSFER_CLASS_OFFER`, `ZEXT_TRANSFER_CLASS_ANSWER`, `ZEXT_TRANSFER_CLASS_PIECE`, `ZEXT_TRANSFER_CLASS_END`, `ZEXT_TRANSFER_CLASS_END_ANSWER`, `ZEXT_TRANSFER_CLASS_ABORT`, `ZEXT_TRANSFER_CLASS_ABORT_ANSWER` | W3-b |
| `zext_transfer_to_t` | zext/transfer_endpoint.h | `ZEXT_TRANSFER_TO_KEY`, `ZEXT_TRANSFER_TO_NODE` | W3-b |
| `zext_transfer_put_outcome_t` | zext/transfer_endpoint.h | `ZEXT_TRANSFER_PUT_SENT`, `ZEXT_TRANSFER_PUT_UNREACHABLE` | W3-b |
| `zext_transfer_event_kind_t` | zext/transfer_endpoint.h | `ZEXT_TRANSFER_EVENT_NONE`, `ZEXT_TRANSFER_EVENT_RECEIVED`, `ZEXT_TRANSFER_EVENT_FAILED`, `ZEXT_TRANSFER_EVENT_RECEIVER_ENDED`, `ZEXT_TRANSFER_EVENT_OVER` | W3-b |
| `zext_transfer_end_t` | zext/transfer_endpoint.h | `ZEXT_TRANSFER_END_RELEASED`, `ZEXT_TRANSFER_END_SENT`, `ZEXT_TRANSFER_END_UNCONFIRMED`, `ZEXT_TRANSFER_END_REFUSED`, `ZEXT_TRANSFER_END_UNANSWERED`, `ZEXT_TRANSFER_END_ABORTED`, `ZEXT_TRANSFER_END_GONE`, `ZEXT_TRANSFER_END_CANCELLED` | W3-b |
| `zext_transfer_failure_t` | zext/transfer_endpoint.h | `ZEXT_TRANSFER_FAILURE_BROKEN`, `ZEXT_TRANSFER_FAILURE_INCOMPLETE`, `ZEXT_TRANSFER_FAILURE_ABORTED`, `ZEXT_TRANSFER_FAILURE_LEASE`, `ZEXT_TRANSFER_FAILURE_CANCELLED`, `ZEXT_TRANSFER_FAILURE_VERSION`, `ZEXT_TRANSFER_FAILURE_GONE` | W3-b |
| `zext_transfer_has_t` | zext/transfer_endpoint.h | `ZEXT_TRANSFER_HAS_SENDER`, `ZEXT_TRANSFER_HAS_TARGET`, `ZEXT_TRANSFER_HAS_TOTAL`, `ZEXT_TRANSFER_HAS_REASON`, `ZEXT_TRANSFER_HAS_RESULT`, `ZEXT_TRANSFER_HAS_KEY` | W3-b |
| `zext_instance_key_status_t` | zext/payload.h | `ZEXT_INSTANCE_KEY_INDEXED`, `ZEXT_INSTANCE_KEY_UNDECODABLE`, `ZEXT_INSTANCE_KEY_ABSENT`, `ZEXT_INSTANCE_KEY_NOT_LISTED` | W3-b |
| `zext_instance_key_last_t` | zext/payload.h | `ZEXT_INSTANCE_KEY_LAST_NOT_KEPT`, `ZEXT_INSTANCE_KEY_LAST_RECORDED`, `ZEXT_INSTANCE_KEY_LAST_NOT_INTACT`, `ZEXT_INSTANCE_KEY_LAST_TOO_LONG` | W3-b |

## 4. Lanes and what each one checks

Lane 0, the header split, has landed (`zext.h` is the umbrella). The lanes
after it:

| Lane | Wave | Rules it defines | Headers it edits |
|---|---|---|---|
| L-gate | parallel | G1, G2, D2, R0 (its earlier form's one-time path) | the gate and its selftest only |
| L-version | 1 | V1, V2, V4, V5, D1 | zext/version.h, the revision text, the package name, the DLL resource |
| L-errors | 1 | E1, E2, E3 | zext/errors.h; the error text of every sub-header |
| L-handles | 1 | L3, C1 (the closure types), C2 (the time base types) | zext/handles.h |
| W2-routing | 2 | N1, L7, S2 | zext/routing.h, zext/publication.h, and the N1 rows of zext/links.h |
| W2-config | 2 | S3, H1 | zext/config.h |
| W2-session | 2 | E4, N2, L2, H4 | zext/session.h, zext/links.h (not its N1 rows), zext/transport.h, zext_testing.h |
| W2-memory | 2 | S4, S5, L4 | zext/memory.h |
| W2-node | 2 | C2 (its doors), L4 | zext/node.h |
| W2-features | 2 | L1, L2, L5, L6, E5, H3 | zext/e2e.h, zext/replay.h, zext/transfer.h, zext/transfer_endpoint.h, zext/catalog.h, zext/payload.h, zext_spi.h |

In Wave 2, W2-routing and W2-session both edit `zext/links.h`: W2-routing
deletes the N1 rows, and W2-session edits the rest. They merge with W2-routing
first.

S1 and S6 are each lane's own, checked by G2. S6's one case today is
`zext_link_set_t` (W2-session). H2, H5 and H6 are each lane's own too.

The integration after Wave 2 is serial:

1. one revision move;
2. `capi_abi_baseline_gate.py --write` with R0's reason on every arm and target;
3. the release notes;
4. an MSVC x64 and x86 compile and run of the examples;
5. a check that the export set equals the declaration set;
6. `abi_stamp_gate`;
7. no freeze: from here on a break moves the ABI major (R0).

## 5. Structs that break a rule today

These are known from reading the headers. G2 measures them; until it does,
this list is not complete. Padding (S1) is not listed, because it has not been
measured on every target.

| Struct | Header | Rule | Change |
|---|---|---|---|
| `zext_link_set_t` | zext/links.h | S6 | tag it: `typedef struct zext_link_set_t { uint64_t slots; } zext_link_set_t;` |
| `zext_interface_version_t` | zext/version.h, then zext_spi.h | V3 | `uint32_t struct_size` becomes `size_t` |
| `zext_session_facts_t` | zext/version.h, then zext_spi.h | V3, S2, S3 | `size_t struct_size`; its truth members (`closed`, `replay_serve_holds_sends`, `targeted_query`) become `bool`; `replay_reply_shape` and `replay_live_before_answer` take the families `zext_replay_shape_kind_t` and `zext_replay_live_t` of zext/replay.h; `outbound_key_canon` (`bool`, reserved since, always false) and `reserved_tail[7]` follow `replay_depth_max`, written only into a struct whose `struct_size` covers them (interface minor 6); `targeted_publication` and `link_peer_carried` (`bool`) take the first two of those reserved bytes, which leaves `reserved_tail[5]` (interface minor 9) |
| `zext_runtime_facts_t` | zext/version.h, then zext_spi.h | V3 | `size_t struct_size` |
| `zext_declaration_t` | zext/session.h | N2, S3 | a tagged union under `zext_declaration_kind_t kind` |
| `zext_message_entry_t` | zext/catalog.h | S2 | `supervision_awaited` becomes `bool` |
| `zext_session_memory_t`, `zext_session_memory_row_t` | zext/memory.h | S2 | `bounded` and `enforced` become `bool` |
| `zext_e2e_verdict_t` | zext/e2e.h | S2 | `timeout` becomes `bool` |
| `zext_instance_key_t` | zext/payload.h | S2 | `reported` becomes `bool` |
| `zext_link_event_with_cause_t` | zext/links.h | L2 | owned / loaned / moved forms |
| `zext_publication_options_t`, `zext_publisher_declare_options_t` | zext/publication.h | N1 | removed: one options struct per verb; their QoS members become the `zext_qos_t` bundle |
| `zext_admission_retry_t` | zext/publication.h | N1, V3 | becomes the bundle `zext_retry_t`, without `struct_size` |
| `zext_history_storage_t` | zext/memory.h | N1, V3, S3 | a bundle without `struct_size`, the `storage` member of the advanced options; `overflow` typed |
