# zext conventions

Status: reference, 2026-12-22.

The rules every declaration of the zext C ABI follows; the headers
(`crates/wz-capi-port/include/zext.h` and `zext/`) hold the doors
themselves. There is no freeze (R0, below): within one ABI major the surface
only grows, and a change a program built against it cannot survive moves the
major.

The rules aim at the final, long-term-correct form, whatever the cost. A rule is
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
| `zext/version.h` | `ZEXT_ABI_REVISION`, `zext_library_get_version_info`, `ZEXT_CAP_*` and `zext_capability_present` (V1, V2, V4, D1); the numbers in the `zext/revision.h` it includes, generated from the register `docs/abi/capi-pico/register.toml` |
| `zext/handles.h` | the generic `zext_loan` / `zext_loan_mut` / `zext_move` / `zext_drop`, the closure types, and the types of `zext_time_base`, of the entropy source and of the calendar clock (L3, C1, C2) |
| `zext/open_table.h` | the constant bytes a session is opened from: their head and its flags |
| `zext/config.h` | config policy, profile and document doors |
| `zext/session.h` | the drive and the step of a session, open and close with declarations |
| `zext/links.h` | link sets, link settings, link events, link facts |
| `zext/transport.h` | the program's own transport (a vtable) |
| `zext/report.h` | what became of a write or of a get: its outcome, and the report of each send link by link |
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
| `zext_spi.h` | the core-to-extension interface (H3), for extension libraries; not included by `zext.h` |
| `zext_testing.h` | test-only doors (H4), behind `testing-doors`; in no package |

The include guard of `zext.h` stays `ZEXT_H`. A sub-header's guard is
`INCLUDE_ZEXT_<NAME>_H`, zenoh-pico's own form; it lies outside the ABI
gate's population, so moving a declaration between sub-headers changes no
fact.

## 2. The rules

### R0. No freeze: a break moves the ABI major

**Rule.** No baseline of the C ABI is ever frozen (owner's ruling,
2026-12-04). Whenever a better structure is found it is taken, whatever it
costs. Within one ABI major the register holds to (`released_majors` of
`docs/abi/capi-pico/register.toml`, the one record, which the package's
`--release` mode holds) the surface only grows: each addition moves the
revision (V1). A break, anything `capi_abi_baseline_gate.py --write` calls
one, is allowed at any time and moves the revision with a reason recorded in
each baseline's changes; within such a major its landing moves the ABI major
too. A major not in that list holds no program to it, so its breaks move the
revision alone. The
major is one number of the register, generated as `WZ_CAPI_PICO_ABI_MAJOR`
beside the revision in `crates/wz-capi-pico/src/revision_generated.rs`: the
package names the DLL with it (V5), the gate reads it with the package script's
reader, `zext_library_get_version_info` answers it (V4), and `zext/version.h` states it as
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
keeps its token, and the copy a package carries has the number written in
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
`struct_size` short of the struct's base is refused with `Z_EINVAL`: the
bytes the whole struct has when the ABI major starts, a table of calls too
(an optional call is NULL, not left out), a number written once for each struct
(`crates/wz-capi-port/src/struct_bases.rs`) and never read from the layout,
which a member a revision of the major adds moves. `abi_register.py --check`
holds each to the headers' layout (check 6i). A longer one whose tail beyond the library's struct holds a
non-zero byte is refused too: that tail is a member the library does not
know. This is the rule of `zext.h`'s SIZED STRUCTS preamble
(`docs/design/zext-abi-extensibility.md`, `crates/wz-capi-pico/src/sized.rs`),
held for every struct.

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
8-aligned on every target, and the pointers and `size_t` members between
`struct_size` and the first of those are even in number, the member right
after `struct_size` is

```c
#if SIZE_MAX == 0xFFFFFFFFu
    uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
```

and its Rust mirror is `pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()]`,
zero bytes on a 64-bit target, held by const offset assertions. Every later
member then sits at one offset on every target. The hole is not filled by
widening a meaningful member to `size_t`. A struct with no 8-aligned member,
or with an odd number of words after `struct_size`, which V3b puts before the
first, has no hole there and no such member; `abi_register.py --check` refuses it
(check 6h). One struct has it for another reason: `zext_open_table_t`, which holds no pointer and is stored, so
its bytes are the same on every target.

**Rationale.** On x86 Windows `size_t` is 4 bytes and `uint64_t` is
8-aligned in a struct, so a `size_t` first member leaves a 4-byte hole there
and nowhere else. No member of one fixed width fills a hole that exists on one
target only, and an implicit hole breaks S1. Naming it once, with one
spelling, lets the gate (G2) and every reader treat it alike.

### V3b. One order of members

**Rule.** The members of a sized struct after `struct_size` lie from the widest
to the narrowest: pointers and `size_t`, then 64, 32 and 16 bits, then arrays
of bytes, then single bytes. What is left to the struct's alignment is ONE
member at its end, `reserved`, zero, as long as the alignment asks on each
pointer width: `uint8_t reserved[sizeof(size_t) - 1]` after one byte, and in an
`#if SIZE_MAX > 0xFFFFFFFFu` where a 32-bit target needs none. No other member is
named as reserved: one the library uses, in storage it lends or a row a program
holds, is named for what it keeps. Within a width the members a program must
state come first and those of one subject lie together. The structs of one
family (the four writes' options) have one order and one size. A new major
lays every struct out again by this rule; within a major a member is appended
(V3), into the reserved bytes where it fits them.

`abi_register.py --check` lays every struct of the headers out on each pointer
width and refuses one that lies otherwise (check 6h).

**Rationale.** Ordered so, a struct has no hole inside, needs no reserved member
there, and is no larger than its members on either pointer width.

### V4. `zext_library_get_version_info` is always exported

**Rule.** `z_result_t zext_library_get_version_info(zext_version_info_t *out)` is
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
compiled with), and the check written out in `zext_library_get_version_info`'s note. The
build script of a pico library (`wz_cdylib_build::emit_pico_library`) links a
compiled resource file into the DLL on an MSVC target: file and product
version the version the DLL is named by (V5; `<major>.<revision>.0` where
the package gives no product version), `OriginalFilename` the file name the
package links it as, `InternalName` that name without `.dll`, and the ABI major and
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
That version is the one the Windows package is given by `--product-version`
where it is given (it names the Windows DLL alone), and then a version before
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
links, and `wz_cdylib_build::dll_file_name`, which names the
file the version resource states; the package holds the DLL's
`OriginalFilename` to the name it links, and the core's build is given
the version the package is given (`WZ_CAPI_PICO_PRODUCT_VERSION`), so the two
cannot name one DLL apart. Below, `<name>-<major>.dll` stands for the name
of either version. The import library keeps `<name>.lib`, which a program links
whatever the version; it records `<name>-<major>.dll`, the file the program
loads. Cargo names a `cdylib` by its target, which holds no `-`, so the
package links the one library twice
(`scripts/lib/pico_windows_package.py`, `named_link`): the second link
writes `<name>-<major>.dll` itself (`/OUT`, given after rustc's own), with
`/IMPLIB` and `/PDB` keeping `<name>.lib` and `<name>.pdb`. The export
directory records the output file's name under both linkers: lld-link
(`rust-lld`, which the package links with) takes it from `/OUT` alone, and
MSVC's link.exe ignores a `LIBRARY` name that differs (LNK4070). The second
link also reads a module-definition file of the first link's exports, each
data export marked `DATA`, whose `LIBRARY` is the same `<name>-<major>.dll`.
The packaging reads the second link's files where it wrote them, and
refuses one whose export table differs from the first's, and its
package check refuses a DLL whose export directory, or whose import
library's entries, name another file than the one it is named as. The symbols
keep the name the link wrote (`<name>.pdb`). The split form, whose
additional library imports the core by its link name, keeps `<name>.dll`.

Before unloading a library, drop every value and close every session. The
memory an undropped value holds stays until the process ends.

On ELF the norm is: SONAME `lib<name>.so.<major>`, the file itself
`lib<name>.so.<major>.<revision>`, and the development link `lib<name>.so`
pointing at it. `dlclose` does not unload the library (it is linked
`-z nodelete`): to replace the file, restart the process. The in-tree build
keeps the SONAME `lib<name>.so`
(`wz_cdylib_build::emit_soname`): no package links a Linux `.so`, and the
link that first does sets the SONAME, as the package's link sets the DLL's
name.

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

**Rationale.** A host program built once runs against libraries built with
different features. It needs to ask, not crash on a missing symbol. An MCU
image built together with its library does not.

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
pushes it to a magic number.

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

### E3. One table, in bands

**Rule.** All `ZEXT_ERR_*` codes live in one table in `zext/errors.h`, with
no feature guard. The library's own codes use -9 to -64, outside
zenoh-pico's result codes, which run from -128 to -65
(`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
`_Z_ERR_NOT_READY = -65,`, the last of `_z_res_t`), and outside -1 to -8,
zenoh-pico's key expression canon statuses
(`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
`Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR = -8`), which
`z_keyexpr_is_canon` and the canonizing doors answer as a `z_result_t`.
A code above 0 of the library's own lies from 64 up. Each domain has a band
within -64 to -9, written at the top of the table, and a new code takes the
next free value of one of its domain's bands. The bands help the reader and
are no promise: a domain whose bands are full goes on from any free value,
and a program tells codes apart by name, never by band:

| Band | Domain |
|---|---|
| -1 to -8 | zenoh-pico's key expression canon statuses; never a code of the library |
| -9 to -16 | what any door answers (`POLICY_OFF`, `UNSUPPORTED`, `NOT_FOUND`), full |
| -17 to -24 | a session's open, scout, drive and step, full |
| -25 to -32 | the program's transport (`LINK_*`) |
| -33 to -40 | a closed key set (`KEY_*`) |
| -41 to -48 | a catalog message's payload (`PAYLOAD_*`) |
| -49 to -52 | the library's log (`LOG_*`) |
| -53 to -56 | a session's open, scout, drive and step, continued |
| -57 to -60 | the process's instruments (`PROCESS_*`) |
| -61 to -64 | what any door answers, continued |

The unit test `result::tests` of `wz-capi-pico` holds the table: every
band of the table's top inside -64 to -9, none overlapping and no value
between two of them, every code inside its section's band, every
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

A getter that takes a handle, an index or the process's state can fail, so
it returns a code and writes its value to `out`. No value of a type stands
for "there is none": an enum names only the states there are, and a code
says why none was read. `ZEXT_ERR_NOT_FOUND` is the code of a value that
does not exist now (no checkpoint supervised, a number spent, no report
due), `Z_EINVAL` that of an index past the last. One value an `out`
receives is zero on every error, so a program that reads it without the code
reads "no" or "none", never what its variable held.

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

**Rationale.** One word per meaning. "Release" meant both returning lent
memory and moving a read mark.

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
zext_X_counts_t *out)` (V3), never one out parameter per counter. A
property of the library itself is the library's:
`zext_library_get_version_info`, `zext_library_get_conformance_digest`. A
name without `get` or `set` says what the door does:
`zext_instance_keyer_index` judges a sample and keeps its value,
`zext_open_table_to_text` writes the same table another way, and a predicate
asks (`zext_locality_allows_remote`, `zext_capability_present`).

**Rationale.** Getters and setters had three forms (`zext_X_Y`,
`zext_X_set_Y`, `zext_X_Y_state`); with one form a reader can predict the
name.

### C1. Callbacks

**Rule.** A callback the library calls again and again is a closure
`zext_owned_closure_<event>_t`. `zext_closure_<event>(&c, call, drop,
context)` builds it, and the door that takes it takes the moved form. Its
`call` is `void call(const T *event, void *context)`: context last, as in
zenoh-pico. A callback that runs only inside the call that takes it (a
visitor, such as `zext_segment_piece_fn`) is a function pointer plus a
context, with the context also last. A callback the library calls again and
again for an answer (`zext_clock_read_fn`, `zext_snapshot_source_fn`) is told
no event, so it has no closure type: the door that registers it takes `read`,
`drop` and `context`, in that order, and owns the three as a closure from the
call on, also when it refuses them. A vtable (`zext_transport_t`,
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
doors). The millisecond clocks (`zext_stream_clock_fn`,
`zext_replay_clock_fn`) are gone; any ms32 form a door needs is derived by the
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

### S3a. One width per kind of number

**Rule.** A length of time a program states is `uint32_t` milliseconds, named
`_ms`. An instant on a clock, and a length of time the library measured, is
`uint64_t`. A count that only grows is `uint64_t`; one told for a span, since
the last report or in a row, or of a session's own tries, is `uint32_t` and
stops at its highest where it can reach it. The number of things a program
states a cap of, which a table of the library holds, has the width of that
table's index. A number of bytes or elements in memory is `size_t`.

**Rationale.** 32 bits of milliseconds are 49 days, past any time a program
states, and a `size_t` there would give a struct a different cap on each target.

**As built.** `zext_link_settings_t`'s `*_ms` members and `max_links`
and `max_members` (`uint16_t`); `zext_close_options_t`'s `timeout_ms`;
`zext_event_get_dropped` (`uint64_t`).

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

**Rule.** Every public header compiles on its own after `zenoh-pico.h`, in
C99 and C++. The header check (each sub-header alone, all features on and
off) is a gate step.

A header includes a sibling for what a program that calls its functions needs
of that sibling: the handle it lends, the options it fills in. A type two
domains share that brings nothing else of either lives in a header of its own
(`zext/open_table.h`, `zext/report.h`) or with the shared forms
(`zext/handles.h`), so `zext/config.h` brings no declaration of
`zext/session.h` for one flags type.

### H3. The SPI lives in `zext_spi.h`

**Rule.** The core-to-extension interface (`zext_interface_*`,
`zext_additional_interface` and its struct types) moves to `zext_spi.h`.
That header is for extension libraries and is not included by
`zext.h`.

**Precedent.** Vulkan's `vk_icd.h` / `vk_layer.h` beside `vulkan.h`;
OpenSSL 3's `core_dispatch.h` for providers.

### H4. Test-only doors live in `zext_testing.h`

**Rule.** A door that exists so a test can force a state
(`zext_session_hold_transmit`) is a test hook of wz, not its public API: it
is declared in `zext_testing.h`, inside `#if ZEXT_FEATURE_TESTING_DOORS`, and
exported only by a build with the capability `testing-doors` (default off,
`deploy/wz-config.toml`), which the capability of every such door implies
(`transmit-hold`, the engine's hold behind that door). wz's own test builds
turn it on in the legs that call the doors; no profile of the package's
`RELEASE_PROFILES` has it, which `wz_config.py --check` holds: such a profile
that turns on `testing-doors` or a capability that implies it is refused, as
is such a capability on by default. The header is in no package and is not
`#include`d by `zext.h`, and `docs/pico-windows-proof.md` has no row
of its doors.

### H5. Stability classes and a Requires line

**Rule.** Each door is Stable (held by the baseline: within its ABI major it
only grows, R0) or Experimental (exported but not held so; marked `@since`
and `Experimental`), and states
`Requires: <capabilities>`. The prose "part of the unstable surface" goes.
`zext.h` states both classes to the program, and a door that says neither is
Stable. A storage the program sizes by a constant and the door is told no size
of is Stable only with room past what the library writes.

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

**Rule.** A public header, an example the package carries and a header of the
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
character literals and the words of the identifiers of those texts, a
phrase that a comment's lines break read whole. The texts the library says
in its log and as a refusal are held to the same words.

### H9. A sentence of one threading arm stands in that arm's block

**Rule.** A package holds the library of one threading arm
(`Z_FEATURE_MULTI_THREAD` 1 or 0), and every text it carries, its headers,
its examples, its configuration documents and its notes, speaks of that arm
alone. The lines of a comment that say what one arm does stand between
` * @arm(multi-threaded)` or ` * @arm(single-threaded)` and ` * @arm-end`,
each a whole line of the comment. No line names an arm, in a block or out of
one: not by its word, not by the switch, and not as one of several arms. A
line in no block is true of both arms, and names no function the builds of one
alone have. A comment under the `#if` of the switch may name the functions the
switch brings, and its Requires line leaves the switch out, which the `#if`
says. A block holds lines of one comment, never a declaration: which functions
an arm has, the preprocessor says. An example that only one arm's program has
a use for is left out of the other's package whole: it may name its own arm,
it has no branch for the other, and no text the other's package carries names
it.

**Rationale.** The two libraries are delivered as two packages. A program's
author reads the texts of the one they have, and a sentence about the other
is a rule that does not bind them, told as if it might. A sentence that says
which library it is of tells them that there is another. Both arms are
written in the one header, side by side, so a change to one is made in sight
of the other and no second copy can fall behind.

**As built.** `capi_headers.py` (`arm_text`) writes the copy a package
carries, with its arm's lines and no mark, and refuses a mark that is
misplaced by its file and line. The reference facts hold the lines of both
arms, each block after a line written from its mark that says whose it is.
`pico_windows_package.py --check` holds each header, example and configuration
document, as a package of each arm that carries it would hold it, to naming no
arm (`carried_texts`, `capi_headers.arm_findings`). The notes are the package's maker's, who
marks an arm's part of them (`<!-- arm: ... -->`); what the packager writes
into them of a build names that build's arm.

### G1. Every function is in the gate's population

**Rule.** The ABI gate's population includes every exported function,
whatever its return type, `bool` included.

### G2. The gate checks the conventions it can

**Rule.** The gate checks, per struct, that `struct_size` is `size_t` and
that there is no implicit padding. It checks the guard rule (H1), and that
every error name in a door's text is defined (E1).

## 3. Where the doors are

The doors, their signatures, their `Requires:` lines and their constant
families are the headers' (section 1); each door's "since revision" note and
the register `docs/abi/capi-pico/register.toml` say when it came. The rules
above are checked where section 2 names a check: the ABI gate
(`capi_abi_baseline_gate.py`, G1 and G2), `capi_manual.py --check` (H8 and
the bare rule ids), `pico_windows_package.py --check` (H9), `result::tests`
of `wz-capi-pico` (E3), and `wz_config.py --check` (H4).
