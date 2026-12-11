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

Sections 1 to 5 are built in this lane. Section 6 is a description assembled from doors that
exist; the one part none of them states is left to the structural lane (section 7).

## 1. The object pools, kind by kind

**Today.** `zext_object_pool_get_class` reports the pools by size class: the pools of every kind whose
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
#define ZEXT_OBJECT_POOL_KIND_KEYEXPR 13
#define ZEXT_OBJECT_POOL_KIND_ENCODING 14
#define ZEXT_OBJECT_POOL_KIND_GET 15
#define ZEXT_OBJECT_POOL_KIND_LIVELINESS_GET 16
#define ZEXT_OBJECT_POOL_KIND_ADVANCED_PUBLISHER 20
#define ZEXT_OBJECT_POOL_KIND_ADVANCED_SUBSCRIBER 21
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

z_result_t zext_object_pool_get_kind(size_t kind, zext_object_pool_kind_t *out);
```

The numbers are the library's own numbers of its kinds, which each keeps in every build; a gap is a
kind that no longer takes a slot (a publisher, a subscriber, a queryable, a liveliness token or
subscriber, a payload, a querier, a matching listener, a declaration watch: each is its row in its
session's table, a publisher's and a querier's their write filter's, which its limit bounds). The three pools of payload blocks follow the kinds.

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
process starts the library on them instead of the heap. A place and its release are a pair: a
second place while memory is placed is refused and the first block stays placed, so no place drops
a block the program has not been told is its own again, and a release with nothing placed gives
nothing back and is refused. `zext_tls_memory_release` gives the memory back while the library has
not started on it, or after a start the program made itself, which left it unused. A program that
calls neither keeps today's behaviour. Neither zenoh nor zenoh-pico has a door to the TLS library's
memory: the pair is wz's own.

**Answers.** `zext_tls_memory_place`: `Z_OK`; `Z_ERR_NULL` for a NULL `base`; `Z_EINVAL` for a
`len` of 0, while memory is placed (release it first), or once the library has started (on the
heap's block, or on memory placed before). `zext_tls_memory_release`: `Z_OK`; `Z_EINVAL` with no
memory placed, and once the library has started on the placed memory, which it keeps. Each
refusal takes and gives back nothing. `Z_EINVAL` is zenoh-pico's code for a call its object's
state cannot take.

**Tests.** Placed memory is what the library starts on (its peak lies in it); a second place before
the start is refused and the library starts on the first block, not on the refused one; a release
with nothing placed, and a second release, are refused; release before the start gives it back and
the next start takes the heap's block; a place and a release after the start are refused; a NULL
base and a length of 0 are refused (`wz-capi-pico` `tls_memory_door`, `tls_memory` unit tests).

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

z_result_t zext_config_set_session_region(z_loaned_config_t *config, void *base, size_t len);

typedef struct zext_session_region_state_t {
  size_t struct_size;
  size_t asked_bytes; /* what the last open asked of it, head included, fit or not */
  size_t held_bytes;  /* what a session's arena holds of it, head included; 0: free */
} zext_session_region_state_t;

z_result_t zext_session_region_get_state(const void *base, zext_session_region_state_t *out);
```

The session opened from the config reserves its arena in the region at `base`. The library keeps
its record of the region in the region's first `ZEXT_SESSION_REGION_HEAD_BYTES` and lays the arena
after it. The region is the session's from the open until the arena is given back, which is when
the session and every entity of it are dropped; `held_bytes` says when that has happened.

**Sizing.** The bytes an arena takes depend on the config's limits and endpoints, which the open
computes once. The open asks the region for that many bytes: a region too short refuses the open
with `_Z_ERR_SYSTEM_OUT_OF_MEMORY` before anything is bound or dialled, as a memory with none to give
does, and `asked_bytes` holds what it asked. A program sizes its region by an open that asks, as
`snprintf` sizes a buffer, or by `zext_session_get_memory` of a session opened under the same limits.

**The record.** A region's head is zero when the program first hands it, or holds the record of an
earlier use: the head is the library's from the first config that names the region. Two opens over
one region are refused while one holds it.

**Answers.** `zext_config_set_session_region`: `Z_OK`; `Z_ERR_NULL` for a NULL config or base;
`Z_EINVAL` for a base not aligned to `ZEXT_SESSION_REGION_ALIGN`, a `len` not past the head, or a
head that holds no record of the library's; `ZEXT_ERR_UNSUPPORTED` on the tokio engine, whose
session lies in no arena. A second call replaces the first. `z_open`: as today, and
`_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a region too short or held by another session.
`zext_session_region_get_state`: `Z_OK`; `Z_ERR_NULL` for a NULL argument; `Z_EINVAL` for a short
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
z_result_t zext_session_get_task_count(const z_loaned_session_t *session, size_t *out);
z_result_t zext_session_get_task_name(const z_loaned_session_t *session, size_t index,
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
publisher's serve through the queryable door; each took a row of the session's queryables, held to
`MAX_QUERYABLES`, as an application queryable does. A program could not keep room for its caches
apart from its own queryables, nor change that room after the open. Neither upstream keeps such
room: zenoh's cache declares its queryable into the session's one map
(`zenoh-ext/src/advanced_cache.rs` @ `.declare_queryable(&queryable_key_expr)`), zenoh-pico's onto
its one list (`vendor/zenoh-pico/src/collections/advanced_cache.c` @
`res = z_declare_queryable(zs, &cache->_queryable, z_keyexpr_loan(&ke), z_closure_query_move(&callback), NULL);`).

**The limit.** `MAX_HISTORY_QUERYABLES` (`deploy/wz-config.toml`, a session bound counted at the
open, default 0) is the rows of the session's one table of entities the open keeps for the
queryables of history caches, beside `MAX_QUERYABLES`'s: the arena lends them with the queryables'
(`ArenaPlan::tables`, `TableRows::history_queryables`). The default keeps none, so no build's
memory changes until an image states some (`CONFIG_WZ_LIMIT_MAX_HISTORY_QUERYABLES`, or
`zext/limits` lowering it at the open).

**The mark.** A queryable's order says whether it answers for a history cache
(`EntityOrder::Queryable::history`); the row keeps it (the row's `history` fact, which a
liveliness subscriber's row reads as its own). An advanced publisher's cache declares through
`PlainQueryable::declare_cache`, a replay publisher's through `query::declare_history_queryable`;
every other queryable, an application's, the admin space's and the zenoh-c ABI's own, is not
marked, but the zenoh-c ABI's advanced publisher marks its cache's.

**The admission** (`SessionTables::queryables_have_room`). With `share` the rows the caches take
now: a cache's queryable takes a kept row while fewer than `share` caches are declared; past them,
and for an application's queryable, the common rows hold the applications' queryables and every
cache past the share, under `MAX_QUERYABLES`. Where none is kept a cache takes a common row, as
before the limit. The kept rows are never an application's, so a share lowered below the kept rows
leaves the rows it no longer covers idle rather than lend them to applications.

**The door** (capability `queryable`):

```c
z_result_t zext_session_set_history_queryables(const z_loaned_session_t *session, size_t share);
```

The share is every kept row at the open; the door states it from then on. `Z_OK`; `Z_EINVAL` for
a share past the rows kept, nothing changed; `Z_ERR_SESSION_CLOSED` for a closed session;
`Z_ERR_NULL` for a NULL session; `ZEXT_ERR_UNSUPPORTED` on the tokio engine, whose runtime keeps
no row for caches and counts a cache's queryable as any queryable. A lower share keeps the caches
declared and sends the next one past it to the common rows.

**Tests.** `wz-session-core`: the caches take the kept rows and then a common one, an application
never takes a kept row; with none kept a cache takes a common row; a share past the kept rows is
refused and a lowered share keeps the caches declared. `wz-capi-coop`
(`a_history_cache_takes_a_kept_row_and_then_the_common_one`): the same through the engine's
declaration, read against the build's value, so a build that states rows
(`WZ_LIMIT_MAX_HISTORY_QUERYABLES=2`) runs the kept path and the default build the common one.
`wz-capi-pico` (`it`, `history_queryables_door`): the door's answers on both engines.

## 6. A session described part by part

**Ruling.** No new structure: a session is described from the doors that exist, each part checked
by its own door when it is stated and composed by the open. Only the part none of them can state
is left to the structural lane.

| Part | Door | Where it is stated |
|---|---|---|
| a dial and a listener | `Z_CONFIG_CONNECT_KEY`, `Z_CONFIG_LISTEN_KEY` (`zp_config_insert`) | upstream's config keys |
| what one link is opened with (its sequence width, its first number, its stack) | `zext_link_settings_t`, `zext_config_set_link_settings(config, locator, settings)` | the per-link settings lane |
| a group, its binding and interface | the group's locator and its `bind=` and `iface=` keys | the config keys, read per link |
| the session's policies and limits | `zext_config_set_policy`, `zext_config_apply_document` (`zext/limits`) | existing |
| the session's arena over the program's memory | `zext_config_set_session_region` | section 3 |
| the TLS library's memory | `zext_tls_memory_place` | section 2 |
| the rows kept for history caches | `MAX_HISTORY_QUERYABLES`, `zext_session_set_history_queryables` | section 5 |
| the session's tasks on the program's threads | `zext_session_task_arm`, `_run`, `_cancel` | section 4 |
| a put's bounded retry for links with no room | `zext_retry_t`, the `retry` member of `zext_put`'s and `zext_publisher_put`'s options | the admission retry lane |
| links that share one receive task | none: every link of a session shares its one read task | the engine as it is |

A program describes a session so: it inserts each endpoint, states for an endpoint what its link is
opened with, states the session's policies, limits and region, opens, and then runs the session's
task on a thread it made and states the share of its caches' rows; a publisher that must not drop a
put for want of room puts with a retry. The names and forms above are the two sibling lanes' as
they stand on their branches; the lanes merge in the integration branch.

**Left to the structural lane.** A dispatcher task that runs the callbacks of chosen links on a
thread apart from the one that reads them changes how the engine hands a delivery out (today every
callback runs on the thread that reads its link); no door above states it, and none is added here.

## 7. Rulings

- Section 4: no confirmation door; the run's return is the confirmation, as the library holds
  nothing of the thread after it.
- Section 5: built in this lane. The limit row was declared here and the generated files were made
  from it by the integrator's run of the generator.
- Section 6: assembled from the doors that exist (the table above); the dispatcher task is the
  structural lane's.

## 8. The door list

| Door or name | Kind | Section | Gate |
|---|---|---|---|
| `ZEXT_OBJECT_POOL_KIND_*`, `ZEXT_OBJECT_POOL_KINDS` | macros | 1 | `object-pool` |
| `zext_object_pool_kind_t` | sized struct | 1 | `object-pool` |
| `zext_object_pool_get_kind` | function | 1 | `object-pool` |
| `zext_tls_memory_place` | function | 2 | `tls-mbedtls` |
| `zext_tls_memory_release` | function | 2 | `tls-mbedtls` |
| `ZEXT_SESSION_REGION_ALIGN`, `ZEXT_SESSION_REGION_HEAD_BYTES` | macros | 3 | `object-pool-region` |
| `zext_config_set_session_region` | function | 3 | `object-pool-region` |
| `zext_session_region_state_t` | sized struct | 3 | `object-pool-region` |
| `zext_session_region_get_state` | function | 3 | `object-pool-region` |
| `zext_session_get_task_count` | function | 4 | `session-step` |
| `zext_session_get_task_name` | function | 4 | `session-step` |
| `zext_session_task_arm` | function | 4 | `session-step` |
| `zext_session_task_run` | function | 4 | `session-step` |
| `zext_session_task_cancel` | function | 4 | `session-step` |
| `zext_session_set_history_queryables` | function | 5 | `queryable` |
