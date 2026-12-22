# The library's static state: what the process holds before its first object

Replacement `BSS`: a structural replacement of the cell "static RAM of the shared C library",
under the owner's ruling of 2026-12-19 (one engine; memory taken only at the open; the process's
state in the context the open lays, unless the C ABI's contract names a process static). Its row is
`deploy/size-steps/register/BSS.toml`. A wz byte figure is d9's (section 1) or read off the types
and marked E; the coordinator measures each step. Line numbers are of origin/main at f1fd4603227,
zenoh-pico's of `vendor/zenoh-pico` at 6a881c21dad.

## 1. The cell

d9's reading (2026-12-22) of the twin: the pico C ABI's shared library, multi-thread, of the release
build the package ships, at core 9224477a524, Linux, against the comparison target's library of the
same form.

| section | wz | comparison target |
|---------|---:|------------------:|
| `.bss` | 1,944 (21 symbols, 1,894 B) | 8 (the C runtime's `completed.0`, 1 B, and its alignment) |
| `.data` | 248 (16 symbols) | 8 |
| anonymous pages the writable segment adds past its file | 1 | 0 |

The writable segment that holds `.data` and `.bss` is the second `RW` load: vaddr 0x1a0a98, file
size 0xf8, memory size 0x8a0, so it ends at 0x1a1338, 0x338 = 824 B past the page boundary
0x1a1000. Those 824 B are a page of anonymous memory the comparison target does not have. So the
cell's target is the segment's memory size 824 B smaller, on this layout. `.data` and `.bss` count
alike there, as the segment's end is its start plus both (E: d9 read it as `.bss`).

The comparison target carries no TLS library: it needs only the C library and has no `mbedtls_` or
`psa_` symbol, where the twin links 436 statically. The TLS library's static state is therefore
outside the same-form comparison and is counted apart (column "TLS" below). It still lies in the
segment, so it counts toward the page of the layout.

## 2. The symbols, read to their lines

"Process-wide" says whether the fact must outlive every object of the library (a static, or a word
that reaches a block), or can lie in a block the library lays at its first object and gives back at
its last. The library's context is that block: `process_pool::Context`
(`crates/wz-capi-pico/src/process_pool.rs:1413`), laid by the first object at the head of the process
pools' region (`Reserved::region_from`, :1642, and `Reserved::lay`, :1674), on the host's fresh
pages, and let go when no object holds it (`Reserved::decide_release`, `Context::let_go`, :1433).
Its head is page 0 of that region, which the open writes already
(`docs/size/steps/listener-face-at-open.md` section 8.5). "TLS: outside" marks the TLS library's
share, outside the same-form comparison.

### 2.1 `.bss`

| # | B | symbol | where | what it is | sized by | process-wide | TLS | owner |
|---|--:|--------|-------|------------|----------|--------------|-----|-------|
| S1 | 1,064 | `wz_capi_coop::engine::owners::PROCESS` | `crates/wz-capi-coop/src/engine/owners.rs:751`, the type at :703, its state at :509 and :521 | the pool of receive owners every session gives its faces to: per owner its set, liveness, share, turns, the session it turns, its blocked mark and its thread word; under one lock each owner's thread and the register of runs | `MOST_OWNERS` = `MOST_RECEIVE_OWNERS` (:75), Kconfig `CONFIG_WZ_LIMIT_MOST_RECEIVE_OWNERS`, core default 16 (`deploy/wz-config.toml:6531`) | shared by every session by design (one receive pool, as upstream's receive runtime) | no | RL-6 (section 5.1) |
| S2 | 368 | `global_data` (C) | `vendor/tf-psa-crypto/core/psa_crypto_slot_management.c:191`, the type just above it (:189) | PSA Crypto's dynamic key store: a pointer to each of 23 slices and the first free index of 22 | `KEY_SLOT_VOLATILE_SLICE_COUNT` 22 (:93), a constant of the library's source, not of its configuration; `MBEDTLS_PSA_KEY_STORE_DYNAMIC` (`crates/wz-tls-mbedtls/config/wz_tls_crypto_config.h:62`) | yes: PSA Crypto is initialised once per process (`psa_crypto_init`, `crates/wz-tls-mbedtls/csrc/wz_tls.c:136`) and keeps its state in its own statics | outside | kept |
| S3 | 200 | `wz_node_time::instruments::PROCESS` | `crates/wz-node-time/src/instruments.rs:430`, the type at :192 | the process's instruments: the state word and the count of doors in (8 B), the event log's head (`event-ring`) and the clock registry's head (`clock-source`); their slots lie already in the context's tail (`Tail`, `process_pool.rs:1994`) | the two heads' types | the word and the count, yes: a reader counts itself in before it reaches the block, so they outlive it; the heads, no | no | RL-6 (section 5.2) |
| S4 | 88 | `heap` (C) | `vendor/tf-psa-crypto/platform/memory_buffer_alloc.c:68` | Mbed TLS's own allocator over the channel's arena: its buffer, length, first and first free block, its check flag (40 B), and with `MBEDTLS_MEMORY_DEBUG` six counters (48 B) | `MBEDTLS_MEMORY_BUFFER_ALLOC_C` and `MBEDTLS_MEMORY_DEBUG` (`wz_tls_crypto_config.h:120`, :121) | no: it describes the arena | outside | BSS-3, on the coordinator's word (section 5.3) |
| S5 | 40 | `wz_capi_pico::log_sink::ATTACHED` | `crates/wz-capi-pico/src/log_sink.rs:647`, the type at :479 | the reach of the context's log by the threads that write and deliver records: the log's address, the epoch and the two counts of pins, the waiting flag | the type | yes: a pin is counted before the log is reached, so the counts outlive the context | no | kept (section 5.4) |
| S6 | 24 | `global_data` (C) | `vendor/tf-psa-crypto/core/psa_crypto.c:128`, the type at :122-:126 | PSA Crypto's initialised flags and the context of the external generator (two words, `MBEDTLS_PSA_CRYPTO_EXTERNAL_RNG`, `wz_tls_crypto_config.h:97`) | the library's types | yes, as S2 | outside | kept |
| S7 | 16 | `wz_capi_pico::process_pool::RESERVED` | `process_pool.rs:1821`, the type at :1465 | the lock and the one word that reach the library's context | the type | yes: the once-word of the context itself | no | kept: the one word this replacement leaves |
| S8 | 16 | `wz_capi_coop::engine::reach::ENGINES` | `crates/wz-capi-coop/src/engine/reach.rs:447`, the type at :330 | the process's table of engine rows on the heap policy: the newest row grown and the held flag | `EngineRows<0, true>` (`wz_session_core::bounded::Profile` = `Heap`, `crates/wz-session-core/src/bounded.rs:1536`) | yes: a reach a program keeps outlives every session and every context (reach.rs:28-:36) | no | kept |
| S9 | 8 | `wz_tls_mbedtls::lock::locked::LIBRARY` | `crates/wz-tls-mbedtls/src/lock.rs:23` | the one lock over every call into the TLS library (`host-lock`) | the host's in-place mutex | yes, as S2: it orders calls on S2, S4 and S6 | outside | kept, with S2 |
| S10 | 8 | `wz_runtime_coop::link_cells::HELD_PAST_COUNT` | `crates/wz-runtime-coop/src/link_cells.rs:629`, written at :1316 | how often a cell was cloned past the most its count holds | one word | no reader but a test: `held_past_count` (:1300) is called by `a_clone_past_the_count_is_counted_and_keeps_the_count` (:2389) alone | no | BSS-1 |
| S11 | 8 | `wz_capi_pico::os::c_number::c_locale::C_LOCALE` | `crates/wz-capi-pico/src/os/unix.rs:720` (Windows `os/windows.rs:623`) | the C locale's numeric category, made by the first number read (`newlocale`, :728) and kept | one word | no: every reader holds an object, so the context is laid | no | BSS-2 |
| S12 | 8 | `wz_capi_coop::engine::reach::ROWS_LOCK` | `reach.rs:95` | the one lock of every row of S8 | the type | yes, with S8 | no | kept |
| S13 | 16 | `wz_capi_coop::engine::reach::PAGES_LEFT` (two, 8 B each) | `reach.rs:280` | what is left of the last run of host pages S8's rows were carved from | `host-pages` | yes, with S8: the rows are never given back | no | kept |
| S14 | 16 | `log::STATE`, `log::MAX_LOG_LEVEL_FILTER` | the `log` crate, set by `wz_session_core::diag` (`crates/wz-session-core/src/diag.rs:144`, :173, :180) | the process's logger of the `log` facade, which the library's sink installs (`log-sink`) | the crate | yes, by the facade's API | no | RL-8 (`docs/size/steps/reloc-free.md` section 5.2, "`log::Log` (2)") |
| S15 | 12 | `c.0`, `done.1` (C), `started` (C) | `vendor/tf-psa-crypto/drivers/builtin/src/aesni.c:63`, :62; `crates/wz-tls-mbedtls/csrc/wz_tls.c:54` | whether the processor's AES instructions were probed and what was found; whether the TLS library started | words | yes, as S2 | outside | kept |
| S16 | 1 | `log_sink::INSTALLED` | `log_sink.rs:653` | whether the facade's logger is the library's | a byte | goes with S14 | no | RL-8 |
| - | 1 | `completed.0` | the C runtime | the runtime's own | - | - | both sides | - |

The rows sum to 1,894 B. The TLS share is S2, S4, S6, S9 and S15: 500 B. The same-form share is the
rest less `completed.0`: 1,393 B against the comparison target's 0.

### 2.2 `.data`

d9 named 11 of the 16 symbols, 233 B:

| B | symbol | where | what it is | TLS | owner |
|--:|--------|-------|------------|-----|-------|
| 88 | `wz_session_core::process_limits::snapshot::PROCESS` | `crates/wz-session-core/src/process_limits/snapshot.rs:79` | the process's runtime limits as stated, with the build's rows as their value before any statement (`Process::BUILD`, :47), so not zero | no | PS-1 (`docs/size/steps/host-data.md` section 6, unassigned) |
| 32 | `wz_capi_coop::tls::mbedtls::ARENA` | `crates/wz-capi-coop/src/tls/mbedtls.rs:256` | where the TLS library's arena comes from, settled once for the process | outside | PS-1 |
| 32, 32 | `roots::MADE`, `identity::MADE` | `mbedtls.rs:335`, :321 | the roots and identities made, once for each distinct PEM (section 7) | outside | PS-1 |
| 16 | `log::LOGGER` (two words) | the `log` crate | the facade's logger | no | RL-8 |
| 8 | `DW.ref.rust_eh_personality` | the Rust runtime | the unwinder's personality reference | no | - |
| 16 | `mbedtls_calloc_func`, `mbedtls_free_func` (C) | `vendor/tf-psa-crypto/platform/platform.c:44` under `MBEDTLS_PLATFORM_MEMORY` without the two macros | the allocator's two functions, set at run time | outside | BSS-3 (section 5.3) |
| 8 | `mbedtls_platform_dev_random` (C) | the library's entropy source of the platform | the device it reads | outside | kept |
| 1 | `log_sink::LEVEL` | `log_sink.rs:650` | the program's level, which starts at a value that is not zero | no | kept |

## 3. zenoh-pico's body for the same facts, with its bytes

zenoh-pico keeps no static state in a host build: its file-scope statics are the test hooks under
`Z_TEST_HOOKS` (`src/api/api.c:406`-:408, `src/transport/common/tx.c:28`-:31,
`src/session/loopback.c:31`-:32, `src/protocol/codec/transport.c:495`-:496), not built in a
release, and the platform ports of other systems (`src/system/zephyr/system.c:75`-:78,
`src/system/rpi_pico/usb_uart.c:176`-:178), not built on a host. Each fact of section 2 lies:

| fact | zenoh-pico's body | when | static B |
|------|-------------------|------|---------:|
| S1, the receive threads | one background executor a session, its inner block allocated at the session's init: `src/session/utils.c:146` (`_z_runtime_init`) to `src/runtime/background_executor.c:186`-:188 (`z_malloc(sizeof(_z_background_executor_inner_t))`: the executor, a mutex, a condvar, counters and the thread, :4-:13), the thread started by `zp_start_read_task` (`src/api/api.c:2522`) or at the open (:961); no pool across sessions | the open | 0 |
| S2, S4, S6, S9, S15, the TLS library | in the same-form comparison, none: the comparison target links no TLS library (section 1). zenoh-pico's own TLS link, where built, is section 5.3's | - | 0 |
| S3, the instruments | none: the time is read from the platform's clock at each use; no event log | - | 0 |
| S5, S14, S16, the log | the compile-time macros of `include/zenoh-pico/utils/logging.h:51`-:57, printing through `ZENOH_LOG_PRINT` (`printf`, :28); no sink a program sets, no level held at run time | - | 0 |
| S7, the library's context | none: each object is its own allocation | - | 0 |
| S8, S12, S13, the reach of a session | the session's reference count and its weak count, in the session's own allocation (`_z_session_weak_t`); no table of the process | the open | 0 |
| S10, a count past its most | the count kept and an error logged, no counter (`src/collections/refcount.c:48`-:49) | - | 0 |
| S11, the C locale | none: `strtod` under the program's locale (`src/utils/time_range.c:93`) | - | 0 |
| the process's runtime limits (`.data`, 88 B) | none: zenoh-pico's limits are its build's constants | - | 0 |

So zenoh-pico's 0 is what every fact of wz's but the process-wide ones of section 2 can reach, and
the process-wide ones are wz beyond zenoh-pico: a receive pool across sessions (S1), reaches that
outlive a session (S8), a sink of the library's log (S5).

## 4. The target

The cell's target is the writable segment's memory size 824 B or more under its present 0x8a0 on
the twin's layout, so the segment adds no anonymous page (section 1), with no resident page added
elsewhere. What each part moves, on the twin, `.bss` and `.data` together:

| part | owner | moves | state |
|------|-------|------:|-------|
| the owner pool's places at the profile's count of 2 (section 5.1) | RL-6 (step 1 on main) | -1,036 E (RL-6's figure); -812 E by this note's reading of the types | the package profile's line (capacity 2); RL-6 step 1 is on main |
| BSS-1 | this replacement | -8 | ready |
| BSS-2 | this replacement | -8 | ready |
| the instruments' heads (section 5.2) | RL-6 | about -184 E | RL-6's step |
| the log facade (S14, S16, `LOGGER`) | RL-8 | -33 | RL-8's step |
| `process_limits` and the TLS port's statics of `.data` | PS-1 | -88 to -184 E | not started, unassigned |
| BSS-3, the TLS allocator (outside the same form) | this replacement, on the coordinator's word | -88 `.bss` -16 `.data`, one word added | section 5.3 |

This note's reading of the pool, from the types of main: a place is 34 B of per-owner words (35
with `driven-reader`) and a slot of 24 B (`Option<os::JoinHandle>`, a `wz_host_sync::Thread` of
three words, `crates/wz-host-sync/src/lib.rs:1206`), 58 B, so 16 places are 928 B of the 1,064 and
2 places leave about 252 B: -812 E. RL-6's -1,036 was read at 1,440 B before its second step took
`Slot::faces` off. The pool's line alone may therefore stop 12 B short of 824; with BSS-1 and BSS-2
it is 828 E, at the edge, so the profile line is to be measured with them, and RL-8's -33 and
PS-1's .data are the margin. The page is the layout's: an alignment that moves the segment's start
moves the threshold, so the target is re-read on every measured tip.

The same-form share of `.bss` (1,393 B against 0) has as its floor the process-wide words of
section 2 that are no TLS library's: S5, S7, S8, S12, S13, the pool's shared words and the
instruments' word and count, about 360 E with the pool at 2 places.

The four images and the release DLL of the verdict (`pico-ship-dll`, no `tls-mbedtls`, no
`read-team`): not read here; no growth at any step.

## 5. What each fact becomes, and the bodies deleted

### 5.1 The owner pool (S1): RL-6's

PROCESS owners -1,036 E: (a), RL-6's (step 1 on main), by the ruling of 2026-12-22. The receive
width is 2 by default; the capacity (`CONFIG_WZ_LIMIT_MOST_RECEIVE_OWNERS`, core default 16) is
apart from the width, and a width past the capacity is refused at the open. The package's release
profile states a capacity of 2: that line is the package repository's, and RL-6 step 1, which it
rests on, is on main. The pool stays a static; laying it in the library's context is not done. This replacement touches none of its body. Section 4 gives this note's reading of the bytes
beside RL-6's.

### 5.2 The instruments' heads (S3): RL-6's

`deploy/size-steps/register/RL.toml` names them RL-6's ("static RAM 1,552 + 200 B of process statics
to one word each (RL-6)"). RL-6's withdrawal of 2026-12-21 (`reloc-free.md` section 3.8) was of the
pool alone: a pool made on the heap at the first open moves its bytes and takes none off. For the
instruments the same section leaves the form to RL-6's step: they are opened by a door of their
own, before any session, and whether that door's contract names a process-wide instrument is read
in the step. What this note reads for it: the word and the count stay (8 B), as the count is what
keeps a release waiting for the doors in; the heads of the log and the registry can lie in the
block before their slots (`Tail::placed`, `process_pool.rs:2038`), reached through one more word;
a node that reads the time reads the registry under the registry's own lock without counting
itself in (instruments.rs:35-:38), and with the registry in the block that reading counts itself
in as a door does, two more atomic operations a reading.

### 5.3 The TLS library's allocator (S4): BSS-3, what it changes

Outside the same-form comparison (section 1); the coordinator decides it on this section.

**Now.** `wz_tls_crypto_config.h:118`-:126 configures `MBEDTLS_PLATFORM_C` and
`MBEDTLS_PLATFORM_MEMORY` with the run-time allocator words (`mbedtls_calloc_func` and
`mbedtls_free_func`, 16 B of `.data`), first set to functions that refuse
(`MBEDTLS_PLATFORM_STD_CALLOC` `wz_tls_no_calloc`, `wz_tls.c:59`), and
`MBEDTLS_MEMORY_BUFFER_ALLOC_C` with `MBEDTLS_MEMORY_DEBUG`: `wz_tls_start` hands the arena to the
buffer allocator (`mbedtls_memory_buffer_alloc_init`, `wz_tls.c:129`), which sets the two words
to its own functions and keeps its state in S4. Every allocation of Mbed TLS and PSA Crypto (each
link's SSL context and its record buffers at its handshake, the key slices, the certificates and
keys parsed for the roots and identities) is then carved from the arena, never from the heap. The
arena is the program's memory when it placed one (`place_arena`, `provide_arena`,
`crates/wz-capi-coop/src/tls/mbedtls.rs:267`, :278), else a heap block of `HOST_ARENA` (section 7).

**After** (made, on the coordinator's word of 2026-12-22). `MBEDTLS_MEMORY_BUFFER_ALLOC_C` and
`MBEDTLS_MEMORY_DEBUG` off; `MBEDTLS_PLATFORM_CALLOC_MACRO` and `MBEDTLS_PLATFORM_FREE_MACRO`
(`vendor/tf-psa-crypto/include/mbedtls/platform.h:124`-:129) name `wz_tls_calloc` and
`wz_tls_free` of `csrc/wz_tls.c`, which call the two functions of the arena's head
(`crates/wz-tls-mbedtls/src/arena.rs`, `take` and `give`) through the one word `arena_head`. The
crate's Rust side lays that head at the arena's start, the C side's `struct wz_tls_arena` followed
by `wz-heap`'s TLSF over the rest (`crates/wz-heap/src/tlsf.rs:71`, `Tlsf<2, 1>`, the parameters
of the process pools' payload arena), only where the library is not started yet
(`wz_tls_started`), so memory a started library refuses is handed back as it came. The two
functions are reached through the head rather than by name so that no Rust symbol is exported from
a C library. Before the start the C side refuses, as before. The allocations go where they went,
into the same arena at the same moments; the image keeps one allocator body in place of two.

**Allocations after the open.** Of the heap: none, before or after BSS-3. Of the arena: each
handshake carves its SSL context and buffers, after the open for an accepted or redialed link, as
now, from memory taken before; BSS-3 adds none and removes none. What is taken at the open and
never given back is the arena block itself where the program placed none (section 7), which BSS-3
does not change.

**Bytes.** -88 B `.bss` (the buffer allocator's state) and -16 B `.data` (`mbedtls_calloc_func`,
`mbedtls_free_func`, which `platform.c` does not define under the two macros), one word added
(`arena_head`); text: `memory_buffer_alloc.c` out of the link, `wz_tls_calloc`, `wz_tls_free`,
`take`, `give` and the lay in. The peak is the two functions' count: the bytes Mbed TLS asked for and
the blocks held, as the buffer allocator counted them (`wz_tls_arena_peak`, its reset now to the
present use as `wz_tls.h` states), read unchanged by `channel::arena_peak` and its readers
(`crates/wz-tls-mbedtls/src/tests.rs`, `tests/chain_trust.rs`, `tests/arena_exhaustion.rs`,
`benches/record_cost.rs`, `crates/wz-capi-coop/tests/tls_sessions.rs`). An image whose platform
serves Mbed TLS's allocations (`start_on_platform_arena`, Zephyr's Kconfig) does not change: it
builds without `vendored`, so `src/arena.rs` and `wz-heap` are not in its graph, and compiles
`csrc/wz_tls.c` against its own configuration, without `WZ_TLS_ARENA`, so the old branches are
the ones it compiles.

Deleted: `memory_buffer_alloc.c` from the link with `MBEDTLS_MEMORY_BUFFER_ALLOC_C` and
`MBEDTLS_MEMORY_DEBUG` in the crate's configuration; `wz_tls_no_calloc` and `wz_tls_no_free` with
`MBEDTLS_PLATFORM_STD_CALLOC` and `MBEDTLS_PLATFORM_STD_FREE`; `mbedtls_calloc_func` and
`mbedtls_free_func`; the configuration's `MBEDTLS_PLATFORM_EXIT_MACRO`, which only the buffer
allocator's corruption exit called.

**zenoh-pico's TLS link for the same work.** No arena: a TLS context a socket of the heap,
`_z_tls_context_new` (`src/link/transport/upper/tls_stream.c:181`-:182, `z_malloc`), made by
`_z_open_tls` (:375; during `z_open` for its dial, after it for a reconnect), `_z_listen_tls` (:497,
during the open) and `_z_tls_accept` (:560 the socket and :567 the context, after the open for each
peer accepted); Mbed TLS's own allocations, the SSL context's record buffers at `mbedtls_ssl_setup`
(:434, :599) among them, from the platform's `calloc` of the library as built: the heap, after the
open, at every accept. So zenoh-pico allocates after the open where wz carves from an arena.

### 5.4 The log (S5, S14, S16)

S5 stays: a thread that writes a record reaches the context's log with no lock, so the pins are
counted in words that outlive the context, as S3's count is. S14, S16 and `LOGGER` go with RL-8's
sink as one function of the C ABI's callback in place of the `log` facade (`diag.rs:144`-:180):
33 B, recorded here when RL-8 lands it.

### 5.5 The count past its most (S10): BSS-1

Deleted: `HELD_PAST_COUNT` (link_cells.rs:629), its write in `hold` (:1315-:1320) and
`held_past_count` (:1300) with its mention in the module's head (:60). A clone past the most keeps
the count at its most as before, which is what keeps the value; the debug assertion (:1311) stays.
The test becomes `a_clone_past_the_count_keeps_the_count`: the handles counted stay at their most.

### 5.6 The C locale (S11): BSS-2

The locale is made where the context is laid (`Reserved::lay`), held in the context, and freed at
its let-go (`Context::let_go`, by the drop of `os::CLocale`). A number is read with a copy of its
handle (`os::CReader`) taken under the lock the context is held behind (`process_pool::c_reader`)
and read after it, so a read waits for no other holder of the lock and takes it again from no path
(`a_number_is_read_while_another_thread_holds_the_context`). The copy reads while the context
stands: a time is read by the cache of an open session's advanced publisher, and `release` lets
the context go only while no session is open. Deleted: `C_LOCALE` on both systems and
`c_locale`'s make at the first number read, an allocation of the C library's after the open. A
context whose locale cannot be made is laid without one, and a number is then read as before where
none could be made (`None`).

## 6. Steps

Each step lands as it is ready with its tests green, is measured by the coordinator (the twin's
writable segment and the size verdict of the five images), and records its deltas in its row.

- **BSS-0**: this note and its row.
- **BSS-1** (section 5.5): `wz-runtime-coop`. -8 B of `.bss` where linked, a few bytes of text.
- **BSS-2** (section 5.6): `wz-capi-pico`. -8 B of `.bss`; the context grows by a word, inside its
  first page.
- **BSS-3** (section 5.3): `wz-tls-mbedtls`, taken on the coordinator's word of 2026-12-22.
- **RL, RL-6, RL-8, PS-1**: as their rows; this row records what each moves on the twin.

The replacement is judged when the pool's line and RL-6's and RL-8's steps have landed: the
segment's memory size 824 B or more under 0x8a0 on the layout then read, none of S10 and S11 (and
S4 if BSS-3 is taken) left beside what replaced it, and no resident page added.

## 7. Overlaps, debts and questions

- **RL, RL-6, RL-8** (`docs/size/steps/reloc-free.md`): S1 and S3 are RL-6's (sections 5.1,
  5.2), S14 and S16 RL-8's. This replacement edits none of their bodies.
- **PS-1** (`docs/size/steps/host-data.md` section 6, unassigned): the `.data` of
  `process_limits` and of the TLS port.
- **AO** (`docs/size/steps/listener-face-at-open.md`): AO accounts the pages of the session's block
  and of the process pools' region (its classes K4 and K7, section 8.1). BSS-2 adds a word to the
  context's head, page 0 of that region, which `HEAD` rounds to the slot's alignment (16 B,
  `process_pool.rs:126`, :1452): recorded in both rows.
- **The on-use form of the tables** (`CONFIG_WZ_TABLE_MEMORY_ON_USE`, `tables-on-use`, the question
  with the owner): no symbol of section 2 is compiled or sized by it; the twin is `AT_OPEN`. The
  answer moves allocations after the open (AO's C5 to C7), not the static segment.
- **Allocations past the ruling of 2026-12-19 found in these bodies** (read off the code):
  - The owner pool, RL-6 step 3 (docs/size/steps/reloc-free.md 3.8.3, after RL-3):
    - the register of runs grows (`seat`, `owners.rs:1927`, from `give_held`, :1214, :1239)
      at a give of a session's run: after the open for every face accepted or redialed after it;
      whether a face dialed in the open is given before the open returns is not read here;
    - the calls owed grow (`state.owed.push`, :1118, in `owe_held`, :1093): after the open, at
      each call a seat's pass leaves owed;
    - an owner's set is made and boxed (`made()` and `Box::new`, :1303-:1306, in `spawn`,
      :1286) at the owner's first thread, from a give (:1272), an owe (:1104), a blocked owner
      (:1060) or a stuck owner's take (:1613): after the open whenever the owner is first made for
      a face or a call that came after it; kept for the process;
    - an owner's thread start is boxed at its spawn (:801, :831) and its entries grow at a
      take-in (:1506, :1520): the same step's.
  - The TLS library's arena, no owner: `vec![0u8; HOST_ARENA].leak()`
    (`crates/wz-capi-coop/src/tls/mbedtls.rs:237`, 4 MiB, :52) in `Arena::started` (:209),
    reached from `ensure_started` (`crates/wz-capi-coop/src/tls.rs:332`) in
    `HostTls::from_config` (:358), `from_config_at_link` (:388) and `with_endpoints` (:462),
    and from `HostDtls::from_session` (`crates/wz-capi-coop/src/tls/dtls.rs:122`): in the pico
    ABI from `LinkSources::parts` (`crates/wz-capi-pico/src/session.rs:6236`), inlined into the
    open; in the zenoh-c ABI from `open_keeping` (`crates/wz-capi-c/src/session/coop_engine.rs:1285`,
    :1292). When: during the first open whose config states TLS material, where the program placed
    no arena; never given back, past the last close.
  - The TLS identities, roots and keys made, no owner: a `Box::leak` and a push on a static
    `Vec` each (`identity`, `mbedtls.rs:327`-:328; `roots`, :341-:342; `psk`, :375-:376), from
    `dial_of` and `listen_of` (`tls.rs:515`, :523, :561, :571) in the same constructors as the
    arena's start. When: during an open, once for each distinct PEM or key, the first open that
    names it; never given back. The statics are PS-1's `.data`; the allocations have no owner.
