# An advanced publisher's history in program bytes, its overflow, and a session's history clock

Status: design note and implementation, 2026-12-02, on the base `545d27117b`. The doors below are
additions to `zext.h` (the pico ABI's extension namespace); no existing door, struct member, enum value
or macro changes, and the ABI revision does not move. The door list is offered for review before it
freezes.

## 1. What was missing

A program that keeps the history of a publisher in memory of its own, sized for that publisher, could
not get from wz the four things such a history is:

1. **Program-owned storage.** The program-owned replay cache (`zext_replay_publisher_new`) keeps
   frames over the program's bytes, but it evicts the oldest and cannot refuse a new sample when full,
   and it keeps frames, not samples: no timestamp, source info, encoding, attachment or kind.
2. **Reply QoS beside program storage.** The advanced publisher's cache answers zenoh's cache queries
   with whole samples on the reply QoS of `ze_advanced_publisher_cache_options_t`, but its storage is
   the session's ring of cached samples (`ADVANCED_CACHE_BYTES`) on the cooperative engine and the
   heap on the tokio engine: never the program's.
3. **Refusing new samples.** No cache could refuse a put rather than let a kept sample go.
4. **A history clock for one session.** `zext_clock_source_register` sets the process's clock; no clock
   could be set for one session's history stamps.

A subscriber that recovers history over zenoh's cache-query protocol holds the live samples back while
its late-join query is in flight; that hold-back lies in a build-sized span of the subscriber's part.

## 2. Root cause

wz had two caches, each with half of what a program-owned history needs. The advanced publisher's cache
(`wz_ext_pubsub::advanced_cache`) keeps full sample records and answers zenoh's `@adv` protocol on its
reply QoS, but its records lie in the session's shared ring (or on the heap), which lets the oldest
record of ANY cache of the session go for a new one: it can neither promise a depth nor refuse. The
replay cache lies in program bytes but keeps E2E frames. The fix is not a third cache: it is to let the
one record ring the advanced cache already uses lie in bytes the program lends one cache alone, with an
overflow policy, and to read one session's history stamps from a clock the program sets for it.

## 3. The doors (for review)

All are in `zext.h`, section "an advanced publisher's history", in a library built with the
`advanced` capability. The publisher door is declared where the drop-in header has
`Z_FEATURE_ADVANCED_PUBLICATION`.

```c
#define ZEXT_HISTORY_STORAGE_ALIGN 8
#define ZEXT_HISTORY_EVICT_OLDEST 0
#define ZEXT_HISTORY_REFUSE_NEW 1

typedef void zext_history_release_fn(void *context, void *bytes);

typedef struct zext_history_storage_t {
  size_t struct_size;
  void *bytes;
  size_t len;
  zext_history_release_fn *release;
  void *release_context;
  uint8_t overflow;
} zext_history_storage_t;

size_t zext_history_storage_size(size_t samples, size_t sample_bytes);

z_result_t zext_declare_advanced_publisher_in(
    const z_loaned_session_t *session, ze_owned_advanced_publisher_t *pub,
    const z_loaned_keyexpr_t *keyexpr,
    const ze_advanced_publisher_options_t *options,
    const zext_history_storage_t *storage);

z_result_t zext_session_history_clock(const z_loaned_session_t *session,
                                        zext_clock_read_fn *read, void *context);
```

The storage struct follows the sized-struct rule (`crates/wz-capi-pico/src/sized_in.rs`): a later
field is added at its end, read as zero by an older program.

## 4. Semantics

### 4.1 Lent bytes

- `bytes` lies on 8 bytes and `len` is at least `zext_history_storage_size(1, 0)` (the ring's 32-byte
  state and one record header of 88 bytes). `zext_history_storage_size(n, b)` is the ring's state plus
  `n` records of `b` bytes of key, payload, encoding schema and attachment, each padded to 8.
- The library zeroes the bytes and owns them from the call until it calls `release(release_context,
  bytes)`, once, on every path once the struct was read: before the door returns when it refuses (no
  cache asked, a null handle, no place, a refused key, an unknown overflow, bytes off alignment or too
  few), and during `ze_undeclare_advanced_publisher` otherwise, after any cache answer still reading
  them has finished (the cache's lock orders the two). A NULL struct, or one the sized-struct rule
  refuses, is not read and not released.
- The records are the advanced cache's own (`advanced_cache/ring.rs`): key, payload, encoding and
  schema, attachment, timestamp, source info and kind. The answer is the advanced cache's
  (`answer_from_ring`): `_sn`, `_max` and `_time` filters and the cache options' reply QoS.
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
  (`SampleKeep::withdraw`). A cache that refuses lets nothing go, so its records lie one after another
  and the room is exact.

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

## 5. Engines

| part | cooperative engine | tokio engine |
|---|---|---|
| lent cache | `LentCache` in the publisher place's kept part, read by the cache queryable's answer; ended by the place's `END` | `CacheStore::lent`, shared with the queryable's handler; `let_go` at the undeclare whatever clone the handler holds |
| overflow | `LentCache::check_room` / `keep` / `withdraw` | the same, through `CacheStore` |
| history clock | `SessionTime::history_stamp` | the same |

## 6. Not in this change

- **A program-sized hold-back for the recovering subscriber.** The hold-back span could be lent the
  same way (the record ring is the same), but the subscriber's staging of held records to hand on is a
  queue sized by the build (`SPAN_RECORDS` in `advanced_subscriber/state.rs`), so a larger span
  would hold no more samples, only longer ones. Doing it properly needs that queue in the lent bytes
  too. Proposed door, for review and not implemented: `zext_declare_advanced_subscriber_in(session,
  sub, keyexpr, callback, options, storage)`, `ZEXT_HISTORY_EVICT_OLDEST` only (a hold-back that
  refuses a sample would lose its order).
- The zenoh-c ABI (`wz-capi-c`) has no counterpart doors yet.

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
