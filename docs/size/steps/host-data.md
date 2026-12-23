# The shared library's data class by symbol, and the Windows port's index of held sockets

Status: reading and design, 2026-12-21, on `081f9042d0`. Register steps `WSI-1` and `PS-1`
(`deploy/size-steps/register/`). The tables of constants that hold addresses, and the owner pool, are
replacement **RL**'s (`docs/size/steps/reloc-free.md`). Section 2 maps this reading onto RL's items
and adds zenoh-pico's form of each table. It is a reading for RL; RL's note is unchanged.

## 1. What is read

**Image 1: the common-row shared library.** This is the pico C ABI over the cooperative engine, in
the multi-threaded host profile, x86_64 Linux, linked with `--gc-sections` by LLD 23.1.5. It is read
from its link map, its relocations (`readelf -r`) and its symbols (`nm -C`). A `.Lanon` piece is read
by the targets of the relocations inside it. Its data class is 13,080 B:

| output section | B | what it holds |
|---|---:|---|
| `.data.rel.ro` | 9,952 | constants that hold an address, written at load (9,808 + 144 of the linker's alignment) |
| `.data` | 1,792 | writable statics whose first value is not all zero bits |
| `.got` | 752 | 94 slots: 73 `GLOB_DAT` (about 64 C library functions, the rest the library's own exported doors called by their exported name), 21 `RELATIVE` |
| `.dynamic` | 384 | the linker's |
| `.got.plt` | 184 | 20 slots, the linker's |
| `.init_array`, `.fini_array` | 16 | the toolchain's start files |

**Image 2: `ship`**, the all-doors DLL of the size verdict (Windows x64, PE). It is read from its
size-verdict receipt (`scripts/size-verdict.sh`, receipt `ship.r3.fd76f40057a735d7` of tree
`d414dd9ae0`).
- Its sections: `.text` 469,073, `.rdata` 58,856, `.data` 2,305, `.pdata` 14,280, `.rsrc` 760,
  `.reloc` 604.
- A PE image has no `.data.rel.ro`. A constant that holds an address is laid in `.rdata`, and its
  address is one 2 B entry of `.reloc`.
- lld-link lays the zero-initialised statics in `.data` too. The receipt's 23 data symbols hold
  2,289 B; 2,048 of them are `wz_runtime_posix::windows::posted::BUCKETS` (section 5).

So the writable static data of the shared library is 1,792 B. The other 11,288 B of its data class
are what a position-independent ELF library makes of constant tables of addresses. Those tables cost
the same words in `.rdata` and `.reloc` in the DLL, and `.rodata` with no relocation in a static
image.

## 2. The tables of addresses, at 081f9042d0, by RL's items, with zenoh-pico's form

| item | B in `.data.rel.ro` | where | RL step | zenoh-pico 1.10.2: the same job's form |
|---|---:|---|---|---|
| trait-object vtables (72, 3 of them `RawWaker` tables, 96 B) | 3,128 | the `dyn` sites: wz_capi_coop 27 (1,296 B), wz_session_core 22 (920 B), wz_runtime_coop 6 (200 B), the rest 17 (712 B) | RL-2, RL-8 (core's `RawWakerVTable`s kept, RL note 4) | no vtable: a callback is a function pointer and an argument in the value, filled when the value is made (`include/zenoh-pico/session/session.h:88-89`, `_callback`, `_dropper`) |
| `erased_socket` tables (6 of 240 B: app stream, app datagram, TLS stream, TCP, UDP link socket, app group) | 1,440 | `crates/wz-runtime-coop/src/erased_socket.rs:383` (`SocketOps`), `:561` and `:690` (`const OPS`) | RL-3 | the link value holds its nine calls as fields (`include/zenoh-pico/link/link.h:144-152`), written when the link is made (`src/link/unicast/tcp.c:116-121`): no table, nine words of RAM a link |
| codec chain sites (30 of 32 B: two names each) | 960 | `out/wz-codecs/*.rs` `*_EXTENSIONS_SITE` (e.g. `decl_final.rs:714`), generated | RL-4 for the names; the generator's (RL-7) | no site value: the decoder passes its extension callback to the walk (`src/protocol/codec/network.c:102`, `:216`, `:345`, `:446`), an address taken in the code |
| codec `*_EXTENSIONS_ADMIT` and the chain tables they name (10 of 64 B, 8 smaller) | 848 | `out/wz-codecs/{err,msg_put,msg_del,push,query,request,response}.rs`, `shared_bodies.rs:19` | RL-7 (asked of the generator) | as above |
| the TLS library's OID, key and cipher-suite tables | 824 | the TLS library's C sources | none: the TLS library's own (RL note 4) | the same library, the same tables |
| the locator option table (25 rows of 32 B) | 800 | `crates/wz-session-core/src/locator_grammar.rs:908` (`const TABLE`) | RL-4 | built on the stack at each parse (`include/zenoh-pico/link/config/tcp.h:33-36`, `src/link/config/tcp.c:41-44`): no static table |
| a `match` answering policy names, made a table of 81 addresses by the compiler | 648 | `crates/wz-session-core/src/policy_document.rs:2038`, `write_layer`, its `select_each` inlined | RL-4 | no such document |
| `[&str]` tables: limit names 128, `Role::ALL` 120, task names 48, publisher defaults 40, endpoint tails 72, two texts 32 | 440 | `crates/wz-capi-coop/src/engine/runtime_variable.rs:103`, `crates/wz-capi-coop/src/endpoint_tails.rs:145-147`, `crates/wz-capi-coop/src/engine/path_tasks.rs:83`, `crates/wz-capi-pico/src/pubsub.rs:5282` | RL-4 | an array of `char *` where it has one (`src/api/encoding.c:89`, `ENCODING_VALUES_ID_TO_STR`): the same form, in `.data.rel.ro` of its shared library |
| pico door descriptors (`DeclareRow`, `EntityFacts`, 18 of 24 B) | 432 | `crates/wz-capi-pico/src/pubsub.rs:5320`, `:5331`, `:5584`, `:5592`, `liveliness.rs:106`, `:221`, `:348`, `:395`, `connectivity.rs:2498`, `:2506`, `:2556`, `:2564`, `query.rs`, `querier.rs` | RL-5 | a function a door (`src/api/api.c:2079`, `:2374`, `src/api/liveliness.c:59`): no descriptor |
| row pool metadata (size, alignment, drop function; 6 of 32 B) | 192 | `crates/wz-session-core/src/row_pool.rs:724` | RL-2 (small function-pointer records) | no row pool |
| the scout port's call table | 96 | `crates/wz-capi-coop/src/scout_port.rs:102` | RL-3 | no port |
| **sum** | **9,808** | | | |

## 3. Bytes of the index form, by case

One address in a constant table costs, by image:

| image | the address now | as an offset or an index (RL 3.4, 3.5) | as a match (RL 3.3) |
|---|---|---|---|
| shared library, x86_64 ELF | 8 B of `.data.rel.ro` and a 24 B `R_X86_64_RELATIVE` in `.rela.dyn`; its page is written at load | 2 B of `.rodata`, no relocation | 0 B of data; the call is a branch in the reader's code |
| all-doors DLL, x64 PE | 8 B of `.rdata` and a 2 B `.reloc` entry (plus a block head each 4 KiB page) | 2 B of `.rdata` | as on ELF |
| static image (the ledger's cases, 32-bit) | 4 B of `.rodata`, no relocation | 2 B of `.rodata` | as on ELF |

So on the shared library, the 9,808 B of section 2 less the TLS library's 824 B is 8,984 B of
`.data.rel.ro`. With them go about as many relocations as address words, about 1,100 at 24 B. The
replacement's own estimate and its verdict are RL's (RL note 5). In the static images the same steps
move only the 2 B a word, which is why `WSI-1` and `PS-1` below name no case of the ledger.

## 4. Writable statics

`.data` 1,792 B, by symbol:

| B | symbol | where | why it is `.data` | its form |
|---:|---|---|---|---|
| 1,552 | `wz_capi_coop::engine::owners::PROCESS` | `crates/wz-capi-coop/src/engine/owners.rs:613` (`OwnerPool::new` 632-659, `Slot::new` 400-405) | 19 of its 194 words are not zero. 18 are a `Vec::new()`'s dangling address (8): the sixteen slots' `faces`, `register` and `owed`. One is all ones | RL-6: the pool made at the first open and reached through one word |
| 88 | `wz_session_core::process_limits::snapshot::PROCESS` | `crates/wz-session-core/src/process_limits/snapshot.rs:79` | its first value is the build's limits (`Process::BUILD`) | `PS-1` |
| 64 | `<MbedTls as HostChannel>::{roots,identity}::MADE` | `crates/wz-capi-coop/src/tls/mbedtls.rs:321`, `:335` | `Mutex<Vec<..>>`: the dangling address again | `PS-1` |
| 32 | `wz_capi_coop::tls::mbedtls::ARENA` | `crates/wz-capi-coop/src/tls/mbedtls.rs:256` | one word is 2 | `PS-1` |
| 16 | `log::LOGGER` | the `log` crate | its first value is the address of its no-op logger | kept: not wz's |
| 24 | the TLS library's calloc and free hooks and its random device's name | the TLS library's platform sources | addresses as first values | kept: the TLS configuration's (the hooks go with its macros) |
| 16 | `DW.ref.rust_eh_personality`, `__dso_handle` | the toolchain's | | kept |

## 5. The Windows port's index of held sockets (WSI-1)

`crates/wz-runtime-posix/src/windows/posted.rs:147`:

```
static BUCKETS: [AtomicPtr<Slot>; CHAINS]
```

- **What it is.** `CHAINS` is 256 (`:112`). The index finds the slot a socket holds by its handle
  (`find`, `:944`; `chain_of`, `:922`). It is read on every call that asks a socket's state
  (`:1066`, `:1336`, `:1535`, `:1584`, `:1649`, `:2139`, `:2168`).
- **What it costs.** Its first value is all zero bits. So its 2,048 B are static RAM the process
  holds whether or not a session opens. In the PE image lld-link lays them inside `.data`, which
  the receipt reads as 2,305 B.
- **zenoh-pico's form.** No index of the process: the link value holds its socket, and a read waits
  on that socket alone (`src/system/windows/network.c:66`).
- **The ultimate form.** The slot is reached from what holds the socket: the link's row keeps its
  slot beside the handle, and the completion key names the slot. So no process-wide index is left.
  Where a lookup by handle stays, its index is laid in the open-time arena and sized by the plan's
  socket count (owner ruling 2026-12-19: allocation only at open), and the process keeps one word.
- **Measured.** `ship`: 2,048 B of static RAM (section 1). No case of the ledger builds the
  Windows port.

### 5.1 The step taken (one step)

- **The look.** A slot is already the session's: its run is made at the session's open, on pages
  of its own, one slot for each link the session may hold (`Port::keep_slots`). The look by
  handle reads those runs: `RUNS`, one word, heads the list of every run made (`Run::next_made`),
  and `find` reads each run's slots for the handle (`Run::holding`). A session's port looks in its
  own run alone (`Port::found`, for `held_key`, `holds` and `tells_room`, the calls a wait makes
  for each socket), so a wait reads as many slots as its session has links, as zenoh-pico's select
  reads the session's sockets (`src/system/windows/network.c:45-83`). An owner's port, which keeps
  no run, and the calls that hold only a handle (`Posted::slot` once, `wait_room`, the owner
  sets) read every run.
- **The record.** The handle stays where it was, `Slot::socket`: written under `SLOTS`' lock as
  the port associates the socket and set to the invalid handle as it lets it go, which is what took
  the slot out of the chains before. No second record of it is kept.
- **RAM.**
  - Static: -2,048 B (`BUCKETS`) +8 B (`RUNS`): -2,040 B, whether or not a session opens.
  - Each session: +8 B in its run's head (`next_made`). A slot loses `next_held` (8 B), but its
    256 B alignment keeps it 512 B on x64 (768 B with `owner-ports`), read from its fields'
    sizes, not measured.
  - No table sized by anything but the session's links.
- **Deleted.** `BUCKETS`, `CHAINS`, `chain_of`, the chain walk of `find_in`, `index`,
  `unindex`, `Slot::next_held`.
- **Measured.** Not yet: the ship image's `.data` is read by the next size verdict.

## 6. The process statics RL-6 does not name (PS-1)

- `snapshot::PROCESS` (88 B) and the TLS port's `ARENA` (32 B) and `MADE` lists (64 B) are
  process-wide state of the same kind as the owner pool.
- Under the same ruling they move to the open-time context, or start as all zero bits with
  their built values read from constants. Then each is `.bss` or one word.
- The step follows RL-6 (`after`), so the owner pool's form is the one these take.

## 7. The exported doors called through the GOT (reading, no step)

- About 20 of the 73 `GLOB_DAT` slots are the library's own exported doors (`zext_declare_*`,
  `wz_tls_*`). An exported name can be preempted in an ELF shared library, so a call from inside
  goes through the GOT.
- A call through a hidden alias of each name would take those slots: about 160 B of `.got` and
  their relocations.
- The all-doors DLL has no such slots, and the static images have none either.

## 8. Lanes that meet here

| file | lane |
|---|---|
| `owners.rs` | the drive lane |
| `erased_socket.rs` | the link lane |
| `out/wz-codecs` | the code generator's: a change is an SCE request (RL-7) |
| `posted.rs` | the Windows port's |

The register's owner of `PS-1` is left for the coordinator to name; `WSI-1` is one-owner's.
