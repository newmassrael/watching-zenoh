# An advanced publisher's history in program bytes, its overflow, and a session's history clock

Status: design note and implementation, 2026-12-02, on the base `545d27117b`; the subscriber's
lent hold-back (§4.4) implemented 2026-12-03, on the base `6edc2edbfb`. The doors below are
additions to `zext.h` (the pico ABI's extension namespace), in the names and shapes of the zext
conventions (`docs/design/zext-conventions.md`).

## 1. What was missing

A program that keeps the history of a publisher in memory of its own, sized for that publisher, could
not get from wz the four things such a history is:

1. **Program-owned storage.** The program-owned replay cache (`zext_replay_publisher_new`) keeps
   frames over the program's bytes, but it evicts the oldest and cannot refuse a new sample when full,
   and it keeps frames, not samples: no timestamp, source info, encoding, attachment or kind.
2. **Reply QoS beside program storage.** The advanced publisher's cache answers zenoh's cache queries
   with whole samples on the reply QoS of `ze_advanced_publisher_cache_options_t`, but its storage is
   the session's cache memory (`ADVANCED_CACHE_BYTES`) on the cooperative engine and the
   heap on the tokio engine: never the program's.
3. **Refusing new samples.** No cache could refuse a put rather than let a kept sample go.
4. **A history clock for one session.** `zext_clock_source_register` sets the process's clock; no clock
   could be set for one session's history stamps.

A subscriber that recovers history over zenoh's cache-query protocol holds the live samples back while
its late-join query is in flight; that hold-back lay in a build-sized span of the subscriber's part, and
the queue of held records staged to hand on was sized by the build beside it.

## 2. Root cause

wz had two caches, each with half of what a program-owned history needs. The advanced publisher's cache
(`wz_ext_pubsub::advanced_cache`) keeps full sample records and answers zenoh's `@adv` protocol on its
reply QoS, but its records lie in the session's shared ring (or on the heap), which lets the oldest
record of ANY cache of the session go for a new one: it can neither promise a depth nor refuse. The
replay cache lies in program bytes but keeps E2E frames. The fix is not a third cache: it is to let the
one record ring the advanced cache already uses lie in bytes the program lends one cache alone, with an
overflow policy, and to read one session's history stamps from a clock the program sets for it.

## 3. The doors (for review)

All are in `zext/memory.h`, section "an advanced publisher's history", in a library built with the
`advanced` capability. The publisher door is declared where the drop-in header has
`Z_FEATURE_ADVANCED_PUBLICATION`, the subscriber door where it has
`Z_FEATURE_ADVANCED_SUBSCRIPTION`.

```c
typedef uint8_t zext_history_overflow_t;
#define ZEXT_HISTORY_EVICT_OLDEST ((zext_history_overflow_t)0)
#define ZEXT_HISTORY_REFUSE_NEW ((zext_history_overflow_t)1)
#define ZEXT_HISTORY_STORAGE_ALIGN ((size_t)8)

typedef void zext_history_release_fn(void *bytes, void *context);

typedef struct zext_history_storage_t {
  void *bytes;
  size_t len;
  zext_history_release_fn *release;
  void *release_context;
  zext_history_overflow_t overflow;
  uint8_t reserved[7];
} zext_history_storage_t;

typedef struct zext_advanced_publisher_options_t {
  size_t struct_size;
  zext_history_storage_t storage;
} zext_advanced_publisher_options_t;

typedef struct zext_advanced_subscriber_options_t {
  size_t struct_size;
  zext_history_storage_t storage;
} zext_advanced_subscriber_options_t;

z_result_t zext_history_storage_size(size_t samples, size_t sample_bytes,
                                     size_t *out);

void zext_advanced_publisher_options_default(
    zext_advanced_publisher_options_t *options);

z_result_t zext_declare_advanced_publisher(
    const z_loaned_session_t *session, ze_owned_advanced_publisher_t *publisher,
    const z_loaned_keyexpr_t *keyexpr,
    const ze_advanced_publisher_options_t *options,
    const zext_advanced_publisher_options_t *ext);

z_result_t zext_advanced_subscriber_storage_size(size_t samples,
                                                 size_t sample_bytes,
                                                 size_t *out);

void zext_advanced_subscriber_options_default(
    zext_advanced_subscriber_options_t *options);

z_result_t zext_declare_advanced_subscriber(
    const z_loaned_session_t *session,
    ze_owned_advanced_subscriber_t *subscriber,
    const z_loaned_keyexpr_t *keyexpr, z_moved_closure_sample_t *callback,
    ze_advanced_subscriber_options_t *options,
    const zext_advanced_subscriber_options_t *ext);

z_result_t zext_session_set_history_clock(const z_loaned_session_t *session,
                                          zext_clock_read_fn *read,
                                          void *context);
```

The options follow the sized-struct rule (`crates/wz-capi-pico/src/sized_in.rs`): a later
field is added at their end, read as zero by an older program. The storage is a bundle of them
(`docs/design/zext-conventions.md`, rule N1), with no `struct_size` of its own and its reserved
bytes zero; `bytes` NULL lends nothing, the declaration then that of zenoh-pico's door, and every
other member of the bundle must then be zero.

## 4. Semantics

### 4.1 Lent bytes

- `bytes` lies on 8 bytes and `len` is at least `zext_history_storage_size(1, 0)`: the table's head
  and two chunks, one for the cache's queue and one for a sample of no bytes.
  `zext_history_storage_size(n, b)` is the table's head plus one chunk for the queue and `n` chains
  of the chunks a sample's header and `b` bytes of payload, encoding schema and attachment take
  (`lent_span_bytes` in `advanced_cache/memory.rs`). The key is not kept: every sample of a cache is
  on its publisher's key, which the answer is handed.
- The library zeroes the bytes and owns them from the call until it calls `release(bytes,
  release_context)`, once, on every path once the options were read: before the door returns when it
  refuses (no cache asked, a null handle, no place, a refused key, an unknown overflow, a reserved
  byte set, bytes off alignment or too few), and during `ze_undeclare_advanced_publisher` otherwise,
  after any cache answer still reading them has finished (the cache's lock orders the two). NULL
  options, options the sized-struct rule refuses, and a bundle with no bytes but another member set
  (refused with `Z_EINVAL`) are not taken and not released.
- `zext_history_storage_size` and `zext_advanced_subscriber_storage_size` answer the size in an out
  parameter (rule E4): `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and 0 for one past the address space.
- The samples are the advanced cache's own queue of chunks (`advanced_cache/chunks.rs`): payload,
  encoding and schema, attachment, timestamp, source info and kind. The answer is the advanced
  cache's (`answer_from_ring`): `_sn`, `_max` and `_time` filters and the cache options' reply QoS.
- `options` must enable the cache (`Z_EINVAL` otherwise); `max_samples` bounds the samples kept, as
  the bytes do.

### 4.2 Overflow

- `ZEXT_HISTORY_EVICT_OLDEST`: past `max_samples` or the bytes, the oldest samples go, as zenoh's
  cache does. The bytes are the publisher's alone, so no other publisher's samples take them.
- `ZEXT_HISTORY_REFUSE_NEW`: a put or delete the cache could keep only by letting a kept sample go is
  refused before it takes a time or a sequence number, and nothing is sent
  (`_Z_ERR_SYSTEM_OUT_OF_MEMORY`, the code every full fixed room of this ABI answers). The cache counts
  what it admitted and has not kept yet, so two puts in flight cannot both take the last room; a put
  refused after its admission (by the send, by the clock) gives its room back
  (`SampleKeep::withdraw`). A cache that refuses lets nothing go, and a sample's chain is taken whole
  when it is admitted, so the room is exact.

### 4.3 The session's history clock

- The clock is read through `zext_clock_read_fn` (seconds and nanoseconds since the Unix epoch, 0 when
  read). It is kept in the session's shared time (`last_timestamp.rs`), which every holder of the
  session's time reads, so it applies to every advanced publisher of the session, declared before or
  after, on both engines.
- Every stamp is still ordered by the session's last time given: a clock behind it is stamped past it.
- A read that answers non-zero, or a nanosecond past the second, refuses the put
  (`_Z_ERR_TIMESTAMP_GENERATION_FAILED`), and nothing is sent. The node clock does not stand in: the
  program chose this clock.
- The program's clock is not held back by the `trusted-only` stamping policy, which judges the node
  clock.
- A NULL `read` gives the stamps back to the node clock. As with `zext_clock_source_unregister`, a
  call already inside the old clock may still be running when the door returns.

### 4.4 A subscriber's lent hold-back

- The bytes hold the subscriber's ring of held records and, after it on 8 bytes, the two queues of its
  host's staging: what the engine had no room for (`kept_outs`: 2R + 2S + 4 entries for a ring of at
  most R records and S source rows, below) and the records staged to be handed on (one for each the
  ring holds). The ring takes the most bytes whose queues still fit (`carve` in
  `advanced_subscriber/state.rs`), so a larger span holds more samples, not only longer ones. The span the library keeps for a subscriber
  that is lent none is laid out the same way: `ADVANCED_SUBSCRIBER_PENDING_BYTES` of ring and its
  queues beside it.
- `zext_advanced_subscriber_storage_size(n, b)` is the ring's 32-byte state plus `n` records of an
  88-byte header and `b` bytes of key, payload, encoding schema and attachment, each padded to 8,
  plus the queues of that ring; `zext_advanced_subscriber_storage_size(1, 0)` is the least the door
  takes (`Z_EINVAL` below it).
- Overflow, for a sample the ring has no room for: `ZEXT_HISTORY_EVICT_OLDEST` gives up the wait, as
  the build's span does: what its source holds goes on first, in order, a miss told for each hole given
  up, and then it. `ZEXT_HISTORY_REFUSE_NEW` neither holds nor delivers it and keeps what is held: the
  order of what is delivered is kept, and a sequenced source's refused sample is a hole its recovery
  asks for again, or a miss once given up; a timestamped source's is lost, as zenoh loses a
  timestamped sample its buffer lets go.
- The staging queue never fills, however many walks a round owes, because what it keeps is bounded
  by kind (`kept_outs` in `advanced_subscriber/state.rs`): held samples and the keys a get is asked
  on are records of the ring, R at most; gets on a source or the history, one per row and the
  history's, S + 1 (a get past them is ended unasked, as an engine's refusal ends it); the place of
  the walk's own sample, one; holes, R + 1 + (S + 1), because a hole joins the last hole of its
  source unless a sample of that source was kept after it, so a source's holes are at most one more
  than its samples kept. A hole past that bound, which only more than S + 1 sources each with a hole
  and no sample after it reach, is counted as below. Each push asserts the bound in a test build.
  Coalescing was chosen over refusing new walks while a round owes: it changes no engine's contract
  (the round still walks ticks, get ends and retention while it owes), and a joined hole is the miss
  the listener would have summed.
- A sample of no source (timestamped, or with neither number nor time) that is lost names no miss
  listener: one `ZEXT_HISTORY_REFUSE_NEW` refuses, one a round owes whose place it finds gone, one
  whose staging has no place. The subscriber counts it, and `zext_advanced_subscriber_get_losses` reads the
  count into a sized struct (`unattributed`, saturating). The miss listener was not used: its
  `ze_miss_t` names a source, and upstream tells no miss of a timestamped source;
  `zext_stream_loss_t` is a stream's supervision, not a subscriber's samples. The count lies in the
  subscriber's place beside its part (`AdvSubKept::losses`), lent to the part
  (`LentCore::counting_losses_in`), so the door reads it through the loaned subscriber.
- The bytes are the library's from the call until the subscriber's part is gone: the release runs in
  the give-back of the part's place (`give_back_core` in `advanced.rs`), before the hold of the
  place goes, so no walk or hand-out still reads them. A refusal releases them before the door
  returns: an unknown overflow, bytes off alignment or too few, no place, a refused key. A null handle
  releases them and leaves the closure the caller's, as `ze_declare_advanced_subscriber` does; every
  other refusal consumes the closure.

### 4.5 Against a program-owned sample store of fixed cells

A store a program owns for a subscriber's held samples can be fixed cells, each with a payload stride
of the longest sample, refusing a new sample when every cell is taken or when it is longer than a
stride, and refusing its own teardown while a subscriber is attached. The lent hold-back gives the same
function: the program sizes the bytes for `n` samples of up to `b` bytes, and a full span under
`ZEXT_HISTORY_REFUSE_NEW` refuses the new sample and keeps what it holds; a sample longer than the
span's room for records is refused under that policy too. Records are packed rather than strided, so
shorter samples take less and the same bytes hold more of them. The bytes have no teardown of their
own while attached: they go back through the release the program named, once the subscriber's part is
gone. One difference remains: how many sources one subscriber orders is the build's
(`MAX_ADVANCED_SOURCES`, a table in each subscriber), not sized by the lent bytes.

## 5. Engines

| part | cooperative engine | tokio engine |
|---|---|---|
| lent cache | `CacheMemory` in the publisher place's kept part, read by the cache queryable's answer; ended by the place's `END` | `CacheStore::lent`, shared with the queryable's handler; `let_go` at the undeclare whatever clone the handler holds |
| overflow | `CacheIn::check_room` / `keep` / `withdraw` | the same, through `CacheStore` |
| history clock | `SessionTime::history_stamp` | the same |

## 6. Not in this change

- **The number of sources a subscriber orders, sized by its program.** It stays the build's
  (`MAX_ADVANCED_SOURCES`).
- **A source's held samples the retention sweep lets go of.** They go untold, as upstream's
  `gc_task` drops them.
- **One memory model.** The lent hold-back becomes one case of the single memory model the owner
  decided on (lane `mem-provider-1203`); this change keeps its structure as it is.
- The zenoh-c ABI (`wz-capi-c`) has no counterpart doors yet, the losses door among them.

## 7. Tests

- `wz-ext-pubsub`: `advanced_cache::ring::tests::a_keep_within_a_bound_refuses_rather_than_let_a_kept_record_go`,
  `advanced_cache::tests::a_lent_cache_*`, `lent_bytes_too_short_or_misaligned_make_no_cache`,
  `advanced_publisher::tests::a_lent_cache_that_refuses_new_refuses_past_its_depth_and_a_failed_put_gives_its_room_back`.
- `wz-capi-pico`, cooperative engine: `advanced::tests::a_publisher_over_lent_bytes_*`,
  `lent_bytes_a_declaration_refuses_are_released_before_it_answers`,
  `the_history_clock_door_stamps_the_sessions_publishers`; both engines:
  `history_storage::tests::*`, `last_timestamp::tests::a_history_clock_set_for_a_session_*`; tokio
  engine: `advanced_block::engine_tests::a_publisher_in_lent_bytes_*`,
  `a_history_clock_stamps_the_sessions_samples_under_trusted_only`.
- The subscriber's hold-back: `wz-ext-pubsub` `advanced_subscriber::state::tests::a_lent_hold_back_*`,
  `a_hold_back_span_is_its_ring_then_the_queues_that_ring_needs`,
  `advanced_subscriber::host::tests::a_subscriber_holds_samples_back_in_the_bytes_its_host_lends`,
  the four `*_lent_ring_*` cases of a copy that finds no room,
  `a_sample_of_no_source_a_round_owes_with_the_lent_ring_full_is_counted_lost`,
  `random_holes_and_samples_over_many_walks_never_fill_the_staging_and_lose_nothing_untold` (the
  property test: 12 seeds, each walked by a round's engine and by one with no round),
  `state::tests::a_hole_joins_its_sources_last_hole_and_one_past_the_bound_is_counted`,
  `a_staging_entry_takes_the_bytes_a_span_is_sized_by`;
  `wz-capi-pico` `advanced::tests::the_losses_door_refuses_a_short_struct_or_no_subscriber`;
  `wz-capi-pico` `advanced::tests::a_subscriber_over_lent_bytes_*`,
  `lent_bytes_a_subscriber_declaration_refuses_are_released_before_it_answers`,
  `the_subscriber_storage_size_is_its_ring_and_its_queues`, and on both engines the `it` file
  `advanced_subscriber_lent_hold_back` (two sessions on loopback, each overflow, and a timestamped
  publisher whose refused samples the losses door counts).

## 8. The time, read with no session

**Upstream.** zenoh-pico reads the time since the Unix epoch inside its library
(`vendor/zenoh-pico/include/zenoh-pico/system/common/platform.h` @
`z_result_t _z_get_time_since_epoch(_z_time_since_epoch *t);`) and hands it to a program only as a
timestamp of a session (`z_timestamp_new`, which needs an open session) or as the platform's own
wall time (`z_time_now`), which is the system's clock whatever the program registered. A program
that registered its device's clock (`zext_clock_source_register`) and wants that time before it
opens a session, or with no session at all, has no door.

**The door.**

```c
z_result_t zext_clock_get_time(uint64_t *secs, uint32_t *nanos);
```

The time since the Unix epoch as whole seconds and the nanoseconds within the second, from the clock
`z_timestamp_new` reads: the first registered source that can say what time it is, and the system
clock when none is registered (`wz_node_time::clock_registry::RegisteredOrSystem`). `Z_OK` with
both written; `Z_ERR_NULL` for a NULL `secs` or `nanos`; `ZEXT_ERR_TIMESTAMP_GENERATION_FAILED`,
zenoh-pico's code for a time it cannot read, when sources are registered and none can say what time
it is (the system clock does not stand in for a clock the program chose, as in section 4.3), both
left as they were. No session's last time given is applied: the door reads a clock, it does not give
a session's stamp, so two reads may answer the same time or, across a registration, an earlier one.
The `trusted-only` stamping policy is not applied either, as `z_timestamp_new` does not apply it to
a program that asks for the time. In the `clock-source` capability, beside the doors that register
the clock it reads. No heap, no lock past the registry's read.

**Tests.** With nothing registered the door answers the system's time (within the second of a read
of the system clock beside it); with a source registered, that source's time; with every registered
source unable to say, `ZEXT_ERR_TIMESTAMP_GENERATION_FAILED` and both outputs untouched; a NULL
output answers `Z_ERR_NULL`.
