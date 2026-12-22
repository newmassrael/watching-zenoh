# The library's static state: what the process holds before its first object

Replacement `BSS`: a structural replacement of the cell "static RAM of the shared C library",
under the owner's ruling of 2026-12-19 (one engine; memory taken only at the open; the process's
state in the context the open lays, unless the C ABI's contract names a process static). Its row is
`deploy/size-steps/register/BSS.toml`. Nothing here was built or measured when it was written: a wz
byte figure is d9's (section 1) or read off the types and marked E, and the coordinator measures
each step. Line numbers are of origin/main at f1fd4603227, zenoh-pico's of `vendor/zenoh-pico` at
6a881c21dad.

## 1. The cell

d9's reading (2026-12-22) of the twin: the pico C ABI's shared library, multi-thread, of the release
build the package ships, at core 9224477a524, Linux, against the comparison target's library of the
same form.

| section | wz | comparison target |
|---------|---:|------------------:|
| `.bss` | 1,944 | 8 (the C runtime's `completed.0`, 1 B, and its alignment) |
| `.data` | 248 | 8 |
| the library's anonymous tail at run time (`.bss` and what follows `.data` in its page) | 12 KiB | 8 KiB |

The comparison target keeps no static state: what it holds for the process it allocates at its open.
wz's `.bss` is 21 symbols, 1,894 B, the rest their alignment. The page of the tail is the RAM the
cell costs: 4 KiB of the process's resident memory when written, which the bytes of `.bss` decide
only through where their last byte falls (Q2, section 7).

## 2. The symbols, read to their lines

"Process-wide" says whether the fact must outlive every object of the library (a static, or a word
that reaches a block), or can lie in a block the library lays at its first object and gives back at
its last. The library's context is that block: `process_pool::Context`
(`crates/wz-capi-pico/src/process_pool.rs:1413`), laid by the first object at the head of the process
pools' region (`Reserved::region_from`, :1642, and `Reserved::lay`, :1674), on the host's fresh
pages, and let go when no object holds it (`Reserved::decide_release`, `Context::let_go`, :1433).
Its head is page 0 of that region, which the open writes already (`docs/size/steps/listener-face-at-open.md`
section 8.5).

| # | B | symbol | where | what it is | sized by | process-wide | owner |
|---|--:|--------|-------|------------|----------|--------------|-------|
| S1 | 1,064 | `wz_capi_coop::engine::owners::PROCESS` | `crates/wz-capi-coop/src/engine/owners.rs:751`, the type at :703, its state at :509 and :521 | the pool of receive owners every session gives its faces to: per owner its set, liveness, share, turns, the session it turns, its blocked mark and its thread word, and under one lock each owner's thread and the register of runs | `MOST_OWNERS` = `MOST_RECEIVE_OWNERS` (:75), Kconfig `CONFIG_WZ_LIMIT_MOST_RECEIVE_OWNERS`, default 16 (`deploy/wz-config.toml:6531`); the twin's profile `configs/profiles/host-peer-admin.conf` states none, so 16 places, about 74 B each | shared by every session by design (one receive pool, as upstream's receive runtime); whether it must outlive the library's last object: section 5.1 | RL-6 |
| S2 | 368 | `global_data` (C) | `vendor/tf-psa-crypto/core/psa_crypto_slot_management.c:191`, the type just above it (:189) | PSA Crypto's dynamic key store: a pointer to each of 23 slices and the first free index of 22 | `KEY_SLOT_VOLATILE_SLICE_COUNT` 22 (:93), a constant of the library's source, not of its configuration; `MBEDTLS_PSA_KEY_STORE_DYNAMIC` (`crates/wz-tls-mbedtls/config/wz_tls_crypto_config.h:62`) | yes: PSA Crypto is initialised once per process (`psa_crypto_init`, `crates/wz-tls-mbedtls/csrc/wz_tls.c:136`) and keeps its state in its own statics | the TLS library's; kept (section 5.3) |
| S3 | 200 | `wz_node_time::instruments::PROCESS` | `crates/wz-node-time/src/instruments.rs:430`, the type at :192 | the process's instruments: the state word and the count of doors in (8 B), the event log's head (`event-ring`) and the clock registry's head (`clock-source`); their slots lie already in the context's tail (`Tail`, `process_pool.rs:1994`) | the two heads' types | the word and the count, yes: a reader counts itself in before it reaches the block, so they outlive it; the heads, no | RL-6 (`RL.toml`: "1,552 + 200 B of process statics to one word each") |
| S4 | 88 | `heap` (C) | `vendor/tf-psa-crypto/platform/memory_buffer_alloc.c:68` | Mbed TLS's own allocator over the channel's arena: its buffer, length, first and first free block, its check flag (40 B), and with `MBEDTLS_MEMORY_DEBUG` six counters (48 B) | `MBEDTLS_MEMORY_BUFFER_ALLOC_C` and `MBEDTLS_MEMORY_DEBUG` (`wz_tls_crypto_config.h:120`, :121) | no: it describes the arena, which lies where the library starts it (`crates/wz-capi-coop/src/tls/mbedtls.rs:138`) | this replacement (BSS-3) |
| S5 | 40 | `wz_capi_pico::log_sink::ATTACHED` | `crates/wz-capi-pico/src/log_sink.rs:647`, the type at :479 | the reach of the context's log by the threads that write and deliver records: the log's address, the epoch and the two counts of pins, the waiting flag | the type | yes: a pin is counted before the log is reached, so the counts outlive the context | kept (section 5.4) |
| S6 | 24 | `global_data` (C) | `vendor/tf-psa-crypto/core/psa_crypto.c:128`, the type at :122-:126 | PSA Crypto's initialised flags and the context of the external generator (two words, `MBEDTLS_PSA_CRYPTO_EXTERNAL_RNG`, `wz_tls_crypto_config.h:97`) | the library's types | yes, as S2 | the TLS library's; kept |
| S7 | 16 | `wz_capi_pico::process_pool::RESERVED` | `process_pool.rs:1821`, the type at :1465 | the lock and the one word that reach the library's context | the type | yes: the once-word of the context itself | kept: the one word this replacement leaves |
| S8 | 16 | `wz_capi_coop::engine::reach::ENGINES` | `crates/wz-capi-coop/src/engine/reach.rs:447`, the type at :330 | the process's table of engine rows on the heap policy: the newest row grown and the held flag | `EngineRows<0, true>` (`wz_session_core::bounded::Profile` = `Heap`, `crates/wz-session-core/src/bounded.rs:1536`) | yes: a reach a program keeps outlives every session and every context (reach.rs:28-:36) | kept |
| S9 | 8 | `wz_tls_mbedtls::lock::locked::LIBRARY` | `crates/wz-tls-mbedtls/src/lock.rs:23` | the one lock over every call into the TLS library (`host-lock`) | the host's in-place mutex | yes, as S2: it orders calls on S2, S4 and S6 | kept, with S2 |
| S10 | 8 | `wz_runtime_coop::link_cells::HELD_PAST_COUNT` | `crates/wz-runtime-coop/src/link_cells.rs:629`, written at :1316 | how often a cell was cloned past the most its count holds | one word | no reader but a test: `held_past_count` (:1300) is called by `a_clone_past_the_count_is_counted_and_keeps_the_count` (:2389) alone | this replacement (BSS-1) |
| S11 | 8 | `wz_capi_pico::os::c_number::c_locale::C_LOCALE` | `crates/wz-capi-pico/src/os/unix.rs:720` (Windows `os/windows.rs:623`) | the C locale's numeric category, made by the first number read (`newlocale`, :728) and kept | one word | no: every reader holds an object, so the context is laid | this replacement (BSS-2) |
| S12 | 8 | `wz_capi_coop::engine::reach::ROWS_LOCK` | `reach.rs:95` | the one lock of every row of S8 | the type | yes, with S8 | kept |
| S13 | 16 | `wz_capi_coop::engine::reach::PAGES_LEFT` (two, 8 B each) | `reach.rs:280` | what is left of the last run of host pages S8's rows were carved from | `host-pages` | yes, with S8: the rows are never given back | kept |
| S14 | 16 | `log::STATE`, `log::MAX_LOG_LEVEL_FILTER` (and `log::LOGGER`, 16 B of `.data`) | the `log` crate, set by `wz_session_core::diag` (`crates/wz-session-core/src/diag.rs:144`, :173, :180) | the process's logger of the `log` facade, which the library's sink installs (`log-sink`) | the crate | yes, by the facade's API | RL-8 (`docs/size/steps/reloc-free.md` section 5.2, "`log::Log` (2)") |
| S15 | 6 E | `log_sink::LEVEL`, `log_sink::INSTALLED` (C: `wz_tls.c:54` `started`) | `log_sink.rs:650`, :653; `crates/wz-tls-mbedtls/csrc/wz_tls.c:54` | the program's level and whether the facade is installed; whether the TLS library started | bytes | `LEVEL` and `started` yes; `INSTALLED` goes with S14 | kept; `INSTALLED` RL-8 |

Sum of the rows: 1,886 B of d9's 1,894. d9's symbols of 4 B or less are 14 B; S15 is 6 B of them
by its types, and the other 8 B are not read here (Q3).

## 3. zenoh-pico's body for the same facts, with its bytes

zenoh-pico keeps no static state in a host build: its file-scope statics are the test hooks under
`Z_TEST_HOOKS` (`src/api/api.c:406`-:408, `src/transport/common/tx.c:28`-:31,
`src/session/loopback.c:31`-:32, `src/protocol/codec/transport.c:495`-:496), not built in a
release, and the platform ports of other systems (`src/system/zephyr/system.c:75`-:78,
`src/system/rpi_pico/usb_uart.c:176`-:178), not built on a host. Each fact of section 2 lies:

| fact | zenoh-pico's body | when | static B |
|------|-------------------|------|---------:|
| S1, the receive threads | one background executor a session, its inner block allocated at the session's init: `src/session/utils.c:146` (`_z_runtime_init`) to `src/runtime/background_executor.c:186`-:188 (`z_malloc(sizeof(_z_background_executor_inner_t))`: the executor, a mutex, a condvar, counters and the thread, :4-:13), the thread started by `zp_start_read_task` (`src/api/api.c:2522`) or at the open (:961); no pool across sessions | the open | 0 |
| S2, S6, S9, the TLS library's process state | a TLS context a socket, allocated at its connect or accept (`src/link/transport/upper/tls_stream.c:182`), holding its own entropy and generator (`include/zenoh-pico/link/transport/tls_stream.h:41`); the Mbed TLS the platform carries, as built | the link's open | 0 in zenoh-pico; the TLS library's own statics wherever it is linked (Q1) |
| S3, the instruments | none: the time is read from the platform's clock at each use; no event log | - | 0 |
| S4, the TLS allocator | the platform's `malloc`, the library built with no allocator of its own | - | 0 |
| S5, S14, S15, the log | the compile-time macros of `include/zenoh-pico/utils/logging.h:51`-:57, printing through `ZENOH_LOG_PRINT` (`printf`, :28); no sink a program sets, no level held at run time | - | 0 |
| S7, the library's context | none: each object is its own allocation | - | 0 |
| S8, S12, S13, the reach of a session | the session's reference count and its weak count, in the session's own allocation (`_z_session_weak_t`); no table of the process | the open | 0 |
| S10, a count past its most | the count kept and an error logged, no counter (`src/collections/refcount.c:48`-:49) | - | 0 |
| S11, the C locale | none: `strtod` under the program's locale (`src/utils/time_range.c:93`) | - | 0 |

So zenoh-pico's 0 is what every fact of wz's but the process-wide ones of section 2 can reach, and
the process-wide ones are wz beyond zenoh-pico: a receive pool across sessions (S1), reaches that
outlive a session (S8), a sink of the library's log (S5), and the TLS library started once for the
process (S2, S6, S9) where zenoh-pico starts one per link.

## 4. The target, by case

| case | now | after BSS-1 to BSS-3 | after RL-6 and RL-8 as their rows state | target |
|------|----:|---------------------:|----------------------------------------:|-------:|
| the twin (section 1), `.bss` | 1,944 | about 1,850 E | about 600 E | at most the process-wide words of section 2 and the TLS library's state: S2, S5 to S9, S12, S13, S15, one word each for S1 and S3, and one for S4's allocator: about 560 E |
| the twin, the anonymous tail | 12 KiB | 12 KiB | 8 KiB if the last byte falls under the page (Q2) | 8 KiB, the comparison target's |
| the four images and the release DLL of the verdict (`pico-ship-dll`, no `tls-mbedtls`, no `read-team`) | not read | S10 less (8 B) where `link_cells` is linked | - | no growth at any step |

The target counts the TLS library's state (S2, S6, S9, 400 B) on wz's side. Whether the comparison
target carries it in its own library or in the TLS library's shared one decides whether those
bytes are the cell's or the form's (Q1): a static of a library the process loads is the process's
RAM wherever it lies, so the same-form figure is the process's, both libraries summed.

## 5. What each fact becomes, and the bodies deleted

### 5.1 The owner pool (S1): RL-6's, and what this replacement reads for it

RL-6 (`docs/size/steps/reloc-free.md` section 3.8, branches `rl6s-1221`, `rl6w-1221`) owns the
pool, and this replacement touches none of it. Its step 1, on main, sizes the places by
`MOST_RECEIVE_OWNERS`; its section 3.8 keeps the pool a static, as a pool made on the heap at the
first open would move its bytes and take none off (withdrawn 2026-12-21). Two readings for its next
decision, the coordinator's to take:

- **The profile's count.** The twin's profile states no `CONFIG_WZ_LIMIT_MOST_RECEIVE_OWNERS`, so
  it holds 16 places and runs 2 (`OwnerPool::width`, the owner's ruling of 2026-12-22 on the
  width). A profile that states 2 takes about 1,036 B off (RL-6's figure, section 3.8.1), and a
  width named past it is refused at the name or the open: the largest single figure of the cell,
  one line of a profile.
- **The context's head is not the heap.** The library's context is laid at the first object, before
  any open, on pages the open writes already (page 0 of the process pools' region). Places laid
  there take their bytes off `.bss` and add no page; the comparison the withdrawal made was with a
  block of the allocator. What it needs: the context's let-go ends the pool's owners and waits for
  their threads (`OwnerPool::end` lets a thread go detached, owners.rs:1709-:1735, and each set
  is a box leaked for the process, :709), and the zenoh-c ABI, which lays no such context
  (`crates/wz-capi-c/src/config.rs:887` opens the instruments on pages of their own, never given
  back), lays the pool in that block. The pool stays one body; where it lies is the ABI's.

### 5.2 The instruments' heads (S3): RL-6's

The word and the count stay (8 B), as the count is what keeps a release waiting for the doors in. The
heads of the log and the registry can lie in the block before their slots (`Tail::placed`,
`process_pool.rs:2038`), reached through one more word. A node that reads the time reads the
registry under the registry's own lock without counting itself in (instruments.rs:35-:38); with the
registry in the block that reading counts itself in as a door does, two more atomic operations a
reading. RL-6 reads it in its step, as its section 3.8 says.

### 5.3 The TLS library's state (S2, S4, S6, S9)

S2, S6 and S9 stay: PSA Crypto's key store and its flags are its own source's statics, with no
configuration that moves them, and the static store (`MBEDTLS_PSA_KEY_STORE_DYNAMIC` off) would
put the slots themselves in `.bss` and a second bound on sessions
(`wz_tls_crypto_config.h:51`-:61). S4 goes (BSS-3): the image carries two allocators, Mbed TLS's
first-fit buffer allocator and `wz-heap`'s TLSF (`crates/wz-heap/src/tlsf.rs:71`, the process
pools' payload allocator), and the channel's arena is served by the second, its control laid at the
arena's start, through `MBEDTLS_PLATFORM_CALLOC_MACRO` and `MBEDTLS_PLATFORM_FREE_MACRO` in place
of the buffer allocator. Deleted: `MBEDTLS_MEMORY_BUFFER_ALLOC_C` and `MBEDTLS_MEMORY_DEBUG` of
the host's configuration (`wz_tls_crypto_config.h:120`, :121), the buffer allocator's body
(`memory_buffer_alloc.c`) from the link, `mbedtls_memory_buffer_alloc_init` in `wz_tls_start`
(`wz_tls.c:128`-:130), and the debug counters `wz_tls_arena_peak` reads (:144-:160), whose peak
the TLSF reports instead or the step adds it there (read in the step). An image whose platform
serves Mbed TLS's allocations (`start_on_platform_arena`, `crates/wz-tls-mbedtls/src/channel.rs:113`)
does not change.

### 5.4 The log (S5, S14, S15)

S5 stays: a thread that writes a record reaches the context's log with no lock, so the pins are
counted in words that outlive the context, as S3's count is. S14 and `INSTALLED` go with RL-8's
sink as one function of the C ABI's callback in place of the `log` facade (`diag.rs:144`-:180):
16 B of `.bss` and 16 B of `.data`, recorded here when RL-8 lands it.

### 5.5 The count past its most (S10): BSS-1

Deleted: `HELD_PAST_COUNT` (link_cells.rs:629), its write in `hold` (:1315-:1320) and
`held_past_count` (:1300) with its mention in the module's head (:60). A clone past the most keeps
the count at its most as before, which is what keeps the value; the debug assertion (:1311) stays.
The test becomes `a_clone_past_the_count_keeps_the_count`: the handles counted stay at their most.

### 5.6 The C locale (S11): BSS-2

The locale is made where the context is laid (`Reserved::lay`), held in the context, and freed at
its let-go (`Context::let_go`); `strtod_c` (unix.rs:696, and Windows') reads it through the
reservation. Deleted: `C_LOCALE` on both systems and `c_locale`'s make at the first number read,
which is an allocation of the C library's after the open. A context whose locale cannot be made
is laid without one and a number is then read as now where none could be made (`None`).

## 6. Steps

Each step lands as it is ready with its tests green, is measured by the coordinator (`.bss` of the
twin and the size verdict of the five images), and records its deltas in its row.

- **BSS-0**: this note and its row.
- **BSS-1** (section 5.5): `wz-runtime-coop`. -8 B of `.bss` where linked, a few bytes of text.
- **BSS-2** (section 5.6): `wz-capi-pico`. -8 B of `.bss`; the context grows by a word, inside its
  first page. Red first: a number read through `strtod_c` after a context is laid makes no locale
  of its own; the context's let-go frees the one it made.
- **BSS-3** (section 5.3): `wz-tls-mbedtls`, on the coordinator's word, as it changes the TLS
  library's host configuration. -88 B of `.bss` and one word added; text: the buffer allocator's
  body less a shim of two functions, read at the step's tip.
- **RL-6 and RL-8**: as their rows; this row records the `.bss` each moves on the twin.

The replacement is judged when RL-6's step on the pool's bytes and RL-8's on the log have landed:
the twin's `.bss` at the target of section 4, none of S4, S10, S11 left beside what replaced it,
the anonymous tail at the comparison target's and no resident page added.

## 7. Overlaps and questions

- **RL-6 and RL-8** (`docs/size/steps/reloc-free.md`): S1 and S3 are RL-6's, S14 and `INSTALLED`
  RL-8's. This replacement edits none of their bodies; its sections 5.1, 5.2 and 5.4 are readings for
  their steps.
- **AO** (`docs/size/steps/listener-face-at-open.md`): AO accounts the pages of the session's block
  and of the process pools' region (its classes K4 and K7, section 8.1). BSS-2 adds a word to the
  context's head, page 0 of that region, which `HEAD` rounds to the slot's alignment (16 B,
  `process_pool.rs:126`, :1452): recorded in both rows. A pool laid in the context (section 5.1) would
  move page 0's written bytes in AO's figure of the region: that step is RL-6's and is told to AO.
- **The on-use form of the tables** (`CONFIG_WZ_TABLE_MEMORY_ON_USE`, `tables-on-use`, the question
  with the owner): no symbol of section 2 is compiled or sized by it; the twin is `AT_OPEN`. The
  answer moves allocations after the open (AO's C5 to C7), not `.bss`.
- **Found on the way, for the coordinator**: allocations after the open in the bodies read here, none
  of them this replacement's: the pool's register and owed calls grow as `Vec`s and each owner's set
  is a box made with its first thread (owners.rs:511-:514, :709); the TLS library's arena is a block
  of the heap of `HOST_ARENA` (4 MiB, `crates/wz-capi-coop/src/tls/mbedtls.rs:52`) taken at its first
  start, which a first secure link may make after the open; the identities and roots the channel
  makes are kept in `Vec`s of statics with boxes leaked (mbedtls.rs:321, :335, :370).
- **Q1** (d9): does the comparison target carry a TLS library, and is it inside its library or a
  shared one? If shared, its static state is the process's and the same-form figure sums both.
- **Q2** (d9): where the twin's writable segment starts in its page and how many bytes of `.bss` must
  go for the tail to lose its page; and whether that page is written at R4 (`Private_Dirty`), so that
  its loss is resident memory and not address space alone.
- **Q3** (d9): the twin's `.data`, 248 B, by symbol, and the `.bss` symbols of 4 B or less, to
  read them as section 2 reads the rest.
