# zext: memory the program places, and the session's tasks and topology

Pays `debt-capi-ext-memory-and-topology-doors`: the C ABI covers zenoh-pico's behaviour and the
extension surface a product compares the library against before the surface is frozen. Six
capabilities are missing from `zext.h` (`crates/wz-capi-core/include/zext.h`). This note states,
for each, what the library does today and why that falls short, the doors that answer it, their
answers, and their tests. Every door is an ADDITION to the frozen revision-7 surface: no existing
door, member, enumerator or macro changes (`docs/design/capi-abi-baseline.md` section 4).

| # | Capability | Today | Section |
|---|---|---|---|
| 1 | The object pools counted kind by kind | counted by size class only | 1 |
| 2 | The TLS library's memory from the program | a 4 MiB block of the heap, never given back | 2 |
| 3 | A session's arena over memory the program hands over | the system's pages or the heap | 3 |
| 4 | The session's tasks run on the program's threads | the library makes its read task's thread | 4 |
| 5 | Queryables kept for history caches apart from `MAX_QUERYABLES` | one quota for every queryable | 5 |
| 6 | A session described part by part | one connect and one listen key, session-wide settings | 6 |

Sections 1 to 4 are built in this lane. Sections 5 and 6 are designed here and need a decision
before they are built (section 7).

## 1. The object pools, kind by kind

**Today.** `zext_object_pool_class` reports the pools by size class: the pools of every kind whose
slots fall in one class are summed. A program that holds samples and configs of the same slot size
cannot tell which of them fills the class, and a refusal is not traced to the kind that was
refused. Each kind already has a pool of its own (`crate::process_pool`, "the pool of one kind
never lends a slot to another"); only the count is kept per class.

**The door** (capability `object-pool`):

```c
#define ZEXT_OBJECT_POOL_KIND_SESSION 0       /* the tokio engine's sessions */
#define ZEXT_OBJECT_POOL_KIND_SAMPLE 6
#define ZEXT_OBJECT_POOL_KIND_REPLY 7
#define ZEXT_OBJECT_POOL_KIND_QUERY 8
#define ZEXT_OBJECT_POOL_KIND_CONFIG 10
#define ZEXT_OBJECT_POOL_KIND_HELLO 11
#define ZEXT_OBJECT_POOL_KIND_QUERIER 12
#define ZEXT_OBJECT_POOL_KIND_KEYEXPR 13
#define ZEXT_OBJECT_POOL_KIND_ENCODING 14
#define ZEXT_OBJECT_POOL_KIND_GET 15
#define ZEXT_OBJECT_POOL_KIND_LIVELINESS_GET 16
#define ZEXT_OBJECT_POOL_KIND_DECL_WATCH 18
#define ZEXT_OBJECT_POOL_KIND_TRANSPORT_EVENTS_LISTENER 19
#define ZEXT_OBJECT_POOL_KIND_ADVANCED_PUBLISHER 20
#define ZEXT_OBJECT_POOL_KIND_ADVANCED_SUBSCRIBER 21
#define ZEXT_OBJECT_POOL_KIND_LINK_EVENTS_LISTENER 22
#define ZEXT_OBJECT_POOL_KIND_SMALL_PAYLOAD_BLOCK 23
#define ZEXT_OBJECT_POOL_KIND_MEDIUM_PAYLOAD_BLOCK 24
#define ZEXT_OBJECT_POOL_KIND_LARGE_PAYLOAD_BLOCK 25
#define ZEXT_OBJECT_POOL_KINDS 26

typedef struct zext_object_pool_kind_t {
  size_t struct_size;
  size_t slot_bytes;  /* the bytes of one slot of the kind */
  size_t slots;
  size_t in_use;
  size_t high_water;
  size_t refused;
  size_t bytes;       /* slots * slot_bytes */
} zext_object_pool_kind_t;

z_result_t zext_object_pool_kind(size_t kind, zext_object_pool_kind_t *out);
```

The numbers are the library's own numbers of its kinds, which each keeps in every build; a gap is a
kind that no longer takes a slot (a publisher, a subscriber, a queryable, a liveliness token or
subscriber, a payload, a matching listener: each is its row in its session's table, which its limit
bounds). The three pools of payload blocks follow the kinds.

**Answers.** `Z_OK`; `Z_ERR_NULL` for a NULL `out`; `Z_EINVAL` for a `struct_size` short of the
struct (nothing written), a number at or past `ZEXT_OBJECT_POOL_KINDS`, or a gap;
`ZEXT_ERR_UNSUPPORTED` for a kind this build keeps no pool of (a reply in a build without queries,
a session or an entity on the cooperative engine, each of which lies in its session's own arena,
whose limits bound it; the build's plans give such a kind no slot bytes). With no pools
reserved, `slot_bytes` alone is written non-zero.

**Counted where.** Beside the class counts, under the same `object-pool` gate: a take counts in its
pool, a give-back uncounts in the pool the place lies in, an open refused for stating more of a held
value than its pool holds counts as a refusal of that pool, and a payload no pool has a free block
for counts against the smallest pool whose blocks would hold it (none when no pool's blocks do,
where the class still counts it).

**Tests.** Each count follows takes and give-backs of its own kind and no other kind of the same
slot size; a refusal is counted in its own kind; an open past a held value is counted in that
value's pool; a payload refused counts in the smallest pool that holds it; a gap, a number past the
last and a short struct are refused; with no pools reserved the slot size alone is reported.

## 2. The TLS library's memory, from the program

**Today.** The host build starts Mbed TLS on its first `tls/` link over a block of
`HOST_ARENA` = 4 MiB taken from the heap and leaked (`crates/wz-capi-coop/src/tls.rs`,
`ensure_started`). The size is the library's guess, not the program's budget, the block is never
given back, and a program that places all its memory cannot place this.

**Why not given back once used.** Mbed TLS's allocator is process-wide
(`mbedtls_memory_buffer_alloc_init`), and the identities and the sets of roots made from it are
made once for each distinct PEM and lent for the program's life (`identity`, `trust`): a channel
borrows them `'static`. Once the library has started on the memory, the memory is the library's
until the process ends. Before it has started, the memory is still the program's.

**The doors** (a library with the cooperative engine's TLS channel, `tls-mbedtls`):

```c
z_result_t zext_tls_memory_place(void *base, size_t len);
z_result_t zext_tls_memory_release(void);
```

`zext_tls_memory_place` hands the library `len` bytes at `base`; the first `tls/` link of the
process starts the library on them instead of the heap. A second call before that replaces the
first, which is the program's again. `zext_tls_memory_release` gives the memory back while the
library has not started on it. A program that calls neither keeps today's behaviour.

**Answers.** `zext_tls_memory_place`: `Z_OK`; `Z_ERR_NULL` for a NULL `base`; `Z_EINVAL` for a
`len` of 0, or once the library has started (on the heap's block, or on memory placed before).
`zext_tls_memory_release`: `Z_OK`, also with nothing placed; `Z_EINVAL` once the library has
started on the placed memory, which it keeps.

**Tests.** Placed memory is what the library starts on (its peak lies in it); a second place before
the start replaces the first; release before the start gives it back and the next start takes the
heap's block; a place and a release after the start are refused; a NULL base and a length of 0 are
refused.

## 3. A session's arena over memory the program hands over

**Today.** An open on the cooperative engine reserves its session's one arena from a memory the
build fixes (`PRESET_MEMORY` in `crates/wz-capi-pico/src/session.rs`): the system's fresh pages on
a host, the heap on an image. The engine already takes the memory as an argument
(`OpenStorage::memory`, `ArenaMemory` in `crates/wz-capi-coop/src/arena.rs`); no door lets the
program choose it.

**The doors** (capability `object-pool-region`, which places the object pools over the program's
memory as well; the cooperative engine):

```c
#define ZEXT_SESSION_REGION_ALIGN 16
#define ZEXT_SESSION_REGION_HEAD_BYTES 64

z_result_t zext_config_session_region(z_loaned_config_t *config, void *base, size_t len);

typedef struct zext_session_region_state_t {
  size_t struct_size;
  size_t asked_bytes; /* what the last open asked of it, head included, fit or not */
  size_t held_bytes;  /* what a session's arena holds of it, head included; 0: free */
} zext_session_region_state_t;

z_result_t zext_session_region_state(const void *base, zext_session_region_state_t *out);
```

The session opened from the config reserves its arena in the region at `base`. The library keeps
its record of the region in the region's first `ZEXT_SESSION_REGION_HEAD_BYTES` and lays the arena
after it. The region is the session's from the open until the arena is given back, which is when
the session and every entity of it are dropped; `held_bytes` says when that has happened.

**Sizing.** The bytes an arena takes depend on the config's limits and endpoints, which the open
computes once. The open asks the region for that many bytes: a region too short refuses the open
with `_Z_ERR_SYSTEM_OUT_OF_MEMORY` before anything is bound or dialled, as a memory with none to give
does, and `asked_bytes` holds what it asked. A program sizes its region by an open that asks, as
`snprintf` sizes a buffer, or by `zext_session_memory` of a session opened under the same limits.

**The record.** A region's head is zero when the program first hands it, or holds the record of an
earlier use: the head is the library's from the first config that names the region. Two opens over
one region are refused while one holds it.

**Answers.** `zext_config_session_region`: `Z_OK`; `Z_ERR_NULL` for a NULL config or base;
`Z_EINVAL` for a base not aligned to `ZEXT_SESSION_REGION_ALIGN`, a `len` not past the head, or a
head that holds no record of the library's; `ZEXT_ERR_UNSUPPORTED` on the tokio engine, whose
session lies in no arena. A second call replaces the first. `z_open`: as today, and
`_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a region too short or held by another session.
`zext_session_region_state`: `Z_OK`; `Z_ERR_NULL` for a NULL argument; `Z_EINVAL` for a short
struct, a base not aligned, or a head that holds no record.

**A build whose tables take their memory on use** (`tables-on-use`) reserves only the session's
state in its arena; its tables take their rows of the allocator as they fill. The region then holds
that state, and the rows are not the region's.

**The record's word.** The head holds a mark and two bits: an open is under way (from its claim
until it ends, opened or refused) and an arena lies there (from its reserve until it is given
back). Each bit changes by one atomic step, so an arena given back while its open is still ending,
or an open ending while its arena lives on, leaves the other's bit as it is; the region is free
when neither is set.

**Tests.** An open over a region of exactly what an open asked lays its arena in it (`held_bytes`
is what it asked, the head included); the arena goes back when the session is dropped
(`held_bytes` 0) and the region opens again; a region one byte short refuses the open with what it
asked written; a region a session holds refuses a second open; a misaligned base, a length within
the head and a head that is neither zero nor the library's are refused, the last left as it was;
the region is free only once both its open has ended and its arena is given back, in either order;
the tokio engine refuses the door.

## 4. The session's tasks, run on the program's threads

**Today.** In the multi-threaded arm the library makes the thread its read task runs on
(`zp_start_read_task`, `CoopEngine::start_reader`), with the system's default stack and priority.
A program that places its threads itself (its own stack, priority, affinity, an RTOS task it
created) can only step the session from its own loop (`zext_session_step`), and then a close made
on another thread does not wait for that loop's step, so a callback may run after `z_close` has
returned.

**The tasks of a session.** The cooperative engine runs one task per session, its read task: it
reads every link of the session, keeps each lease, dials a lost link again and runs what is due.
Every link of a session shares it; there is no task per link or per group. The doors count and name
the tasks, so a later engine with more roles adds rows, not doors.

**The doors** (capability `session-step`, multi-threaded arm):

```c
z_result_t zext_session_task_count(const z_loaned_session_t *session, size_t *out);
z_result_t zext_session_task_name(const z_loaned_session_t *session, size_t index,
                                  const char **out);
z_result_t zext_session_task_arm(const z_loaned_session_t *session, size_t index);
z_result_t zext_session_task_run(const z_loaned_session_t *session, size_t index);
z_result_t zext_session_task_cancel(const z_loaned_session_t *session, size_t index);
```

**The protocol.** The program arms a task (`arm`) before it makes the thread: from then on the
task is the program's, and `zp_stop_read_task` and `z_close` wait for it. On its thread the
program calls `run`, which runs the task until it is told to stop (`zp_stop_read_task`, `z_close`,
the session's drop) and returns `Z_OK`. A program that could not make its thread calls `cancel`,
which withdraws the arm; a run that has begun is not cancelled. A stop waits for the run to return,
or for the cancel. When `run` has returned the library holds nothing of the thread, so there is no
confirmation to make: the run's return is it.

**Answers.** `count`: `Z_OK` with 1 on the cooperative engine, 0 for a session the application
drives (`ZEXT_DRIVE_APPLICATION`), which runs no task; `ZEXT_ERR_UNSUPPORTED` on the tokio engine.
`name`: `"read"`, static. `arm`: `Z_OK`; `ZEXT_ERR_READ_TASK_RUNS` while the library's read task
runs or the task is armed already; `ZEXT_ERR_APP_DRIVEN` for a session the application drives;
`Z_ERR_SESSION_CLOSED`. `run`: `Z_OK` once the run ended; `Z_EINVAL` for a task not armed, or
armed and run already; `Z_ERR_SESSION_CLOSED` for a session closed before the run began. `cancel`:
`Z_OK`; `Z_EINVAL` for a task not armed or whose run has begun. Every door: `Z_ERR_NULL` for a NULL
session or out, `Z_EINVAL` for an index past the count.

**Tests.** A run on the program's thread reads the session (a sample put by a peer reaches a
callback on that thread); `zp_stop_read_task` from another thread ends the run and returns after it
returned; `z_close` likewise, and no callback runs after it returned; a run not armed, a second run
and a run after cancel are refused; a cancel after the run began is refused; an arm while the
library's task runs, and on an application-driven session, are refused; a stop of an armed task
waits for the cancel.

## 5. Queryables kept for history caches, apart from `MAX_QUERYABLES`

**Today.** An advanced publisher's cache answers through a queryable of its own, and a replay
publisher's serve through `z_declare_queryable`; each takes a row of the session's queryables, held
to `MAX_QUERYABLES`, as an application queryable does. A program cannot keep room for its caches
apart from its own queryables, nor change that room after the open.

**The design.** A session limit `MAX_HISTORY_QUERYABLES` reserves, at the open, rows of the session's
one table set for the queryables of history caches, beside `MAX_QUERYABLES`'s. The queryable a cache
declares is marked as a cache's (`EntityOrder::Queryable` gains the mark) and counted against a share
of those rows; an application's queryable is never counted there. The share is the session's to
change after the open, within the rows the open reserved:

```c
z_result_t zext_session_history_queryables(const z_loaned_session_t *session, size_t share);
```

`Z_OK`; `Z_EINVAL` for a share past the rows reserved; a lower share keeps the caches already
declared, as a lowered limit keeps what it holds, and refuses the next.

**Why not built here.** A new session limit is declared in `deploy/wz-config.toml` and its reading
is generated into `wz-session-core` (`limits_generated.rs`, `caps_generated.rs`,
`caps_binding_generated.rs`) and `deploy/Kconfig.limits` by `scripts/lib/wz_config.py --write`,
which this lane does not run; the table set's row accounting is engine work in
`wz-session-core::session_tables` and `wz-capi-coop`'s arena plan.

## 6. A session described part by part

**Today.** A pico config names one connect and one listen locator (`Z_CONFIG_CONNECT_KEY`,
`Z_CONFIG_LISTEN_KEY`); the session's link settings are session-wide policies and limits
(`zext_config_policy`, `zext_config_document`). The engine already holds lists of dials and
listeners (`CoopConfig::endpoints`, `CoopConfig::listen`) and several groups (`CoopConfig::groups`).

**The parts**, each a sized struct handed to a door that checks it at once, as `zext_config_policy`
does, and composed by the open:

| Part | Door | What the engine has |
|---|---|---|
| a listener, with its own link settings | `zext_config_add_listener` | a list of listeners; settings session-wide |
| a dial, with its own link settings | `zext_config_add_dial` | a list of dials; settings session-wide |
| a group | `zext_config_add_group` | several groups |
| links that share one receive task | (none) | every link of a session shares its one read task |
| a dispatcher task for the callbacks of chosen links | `zext_config_add_dispatcher` | callbacks run on the reading thread |
| a publisher with a retry budget | `zext_publisher_options_t` member | a put blocks or drops by its congestion control |

**What it needs.** The first three need the open to read several endpoints of each kind from the
config, and settings per link that the engine keeps per session today. Links sharing one receive
task is what every session is: it needs no door. A dispatcher task and a retry budget per publisher
are behaviours the engine does not have; they change how a session is run, which is a structural
lane's work.

## 7. Decisions asked

- Section 4: the confirmation the reference surface has is not a door here, because the run's return
  is the confirmation (the library holds nothing of the thread after it). Asked: accept that ruling.
- Section 5: who runs the limit generator for `MAX_HISTORY_QUERYABLES`: this lane, once allowed, or
  the integrator before the lane builds the doors.
- Section 6: whether the dispatcher task and the retry budget are offered (a structural lane) or ruled
  out of the surface; and whether settings per link are offered as parts or stay session-wide.

## 8. The door list

| Door or name | Kind | Section | Gate |
|---|---|---|---|
| `ZEXT_OBJECT_POOL_KIND_*`, `ZEXT_OBJECT_POOL_KINDS` | macros | 1 | `object-pool` |
| `zext_object_pool_kind_t` | sized struct | 1 | `object-pool` |
| `zext_object_pool_kind` | function | 1 | `object-pool` |
| `zext_tls_memory_place` | function | 2 | `tls-mbedtls` |
| `zext_tls_memory_release` | function | 2 | `tls-mbedtls` |
| `ZEXT_SESSION_REGION_ALIGN`, `ZEXT_SESSION_REGION_HEAD_BYTES` | macros | 3 | `object-pool-region` |
| `zext_config_session_region` | function | 3 | `object-pool-region` |
| `zext_session_region_state_t` | sized struct | 3 | `object-pool-region` |
| `zext_session_region_state` | function | 3 | `object-pool-region` |
| `zext_session_task_count` | function | 4 | `session-step` |
| `zext_session_task_name` | function | 4 | `session-step` |
| `zext_session_task_arm` | function | 4 | `session-step` |
| `zext_session_task_run` | function | 4 | `session-step` |
| `zext_session_task_cancel` | function | 4 | `session-step` |
| `zext_session_history_queryables` | function, designed | 5 | a new limit |
| `zext_config_add_listener`, `_add_dial`, `_add_group`, `_add_dispatcher` | functions, designed | 6 | ruling first |
