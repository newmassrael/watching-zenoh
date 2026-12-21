# Advanced as kinds of the session's rows (advanced-as-kind)

The structural lane of step B7 (`twin-budget.md` section 4) under the owner's ruling of its section
3.0: advanced is an extension on the one session's rows, with no host of its own. It follows
the advanced lane's AS1 to AS8 (the steps that thinned the host in place) and replaces the host
where that lane trimmed it: the advanced publisher and subscriber become kinds of the session's
entity rows, and their doors the plain pub/sub doors with an option block.

Nothing in this document was built or measured by it. Bytes are whole bodies summed over the areas
main's explain report of the API twin splits them into (`explain-pico-api-coop-nostd.json`, schema
6, 2026-11-28, zenoh-pico `6a881c21dad1`, GNU ld 2.42, cc 13.3.0), or the per-feature reading of
2026-11-29, or an estimate marked "est." with its basis.

## 1. The reading

| step | wz | zenoh-pico | excess | the three largest areas of the excess |
|---|---:|---:|---:|---|
| `advanced` (per-feature, `pico-api-coop-nostd`, 2026-11-29) | +91,270 | +33,748 | +57,522 | doors +32,458, sessions +17,564, driver +4,531 |

Bodies named for advanced in the twin's explain run, by part (wz: a body whose symbol or line
owner names `advanced`, `ext_pubsub`, a miss listener or the listener rows; zenoh-pico: its
`advanced_*`, `lru_cache` and `ze_serialize*` bodies):

| part | wz | zenoh-pico | wz over |
|---|---:|---:|---:|
| subscriber (declare, forms, state machine, sources, plans, host, recovery gets) | 38,889 | 16,582 | 22,307 |
| publisher (declare, put, plane, beacon, retraction) | 14,185 | 6,373 | 7,812 |
| cache (ring, answer, selector, time range over the wall clock) | 9,523 | 5,380 | 4,143 |
| miss listeners | 2,588 | 742 | 1,846 |
| `@adv` keys | 1,533 | (in the declares) | 1,533 |
| the heartbeat's serializer | (in the codec) | 3,424 | -3,424 |
| total | 66,718 | 32,501 | 34,217 |

The other 23,305 of the step's excess are bodies not named for advanced that the step links or
widens: the `engine-host` feature of `wz-ext-pubsub` turns on the session core's get, selector
parameters, timeout, target, consolidation and reply source info (`crates/wz-ext-pubsub/Cargo.toml`
@ `engine-host = [`), which zenoh-pico's base holds under `query`; the `_time` grammar over
the wall clock (`decimal_digits` 1,981, `parse_edge` 1,655, `add_secs` 877,
`parse_duration_with` 361: 4,874 in sessions) where zenoh-pico calls the C library's `strtod`
outside its count (`twin-budget.md` section 2.4); the engine's periodic job table, listener rows
and recovery rows. Which of the 23,305 each is, is main's step-library explain to read (section 8).

## 2. How zenoh-pico does the same job, line by line

### 2.1 The publisher: a plain publisher, a cache pointer in the plain put, one job

- **The declaration** (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
  `z_result_t ze_declare_advanced_publisher(`, 2,635 B): a plain publisher
  (`z_declare_publisher`), then, only with miss detection, one heap state of a counter, a mode,
  the last sequence number sent, the heartbeat's publisher and its job's handle
  (`_ze_advanced_publisher_state_init`), the `@adv` suffix built once into an owned key
  (`_ze_advanced_publisher_ke_suffix`), the cache (`_ze_advanced_cache_new`), the token and the
  heartbeat's publisher on the joined key, and one job spawned on the session's runtime whose
  context is a weak count of the state (`f._fut_arg = ctx;`). The suffix and the joined key are
  dropped before the call returns: nothing keeps a copy of a key.
- **The put** (`ze_advanced_publisher_put` 470 B, `_ze_advanced_publisher_sequencing_options`
  inlined): the source info from the publisher's id and `_z_atomic_size_fetch_add` of the
  state's counter, the session's `z_timestamp_new`, then the PLAIN put with the cache handed in:
  `vendor/zenoh-pico/src/api/advanced_publisher.c` @
  `return _z_publisher_put_impl(z_publisher_loan(&pub->_publisher), payload, &opt.put_options, pub->_cache);`.
  The plain put copies the sample into the cache before it writes
  (`vendor/zenoh-pico/src/api/api.c` @ `res = _ze_advanced_cache_add(cache, &sample);`). So the
  advanced put is the plain put with two options and a cache pointer; there is no second put body.
- **The heartbeat** (`_ze_advanced_publisher_heartbeat_handler` 519 B): one static function over
  the weak count; it upgrades, reads the counter, decides by the mode, serializes one `u32` and
  puts it on the heartbeat's publisher, and asks to be woken a period later. Its dropper (45 B)
  lets the weak count go.
- **The retraction** (`_ze_undeclare_advanced_publisher_clear` 460 B): the publisher, the token,
  the state's count (whose last holder cancels the job and retracts the heartbeat's publisher,
  `_ze_advanced_publisher_state_clear` 254 B), the cache.

### 2.2 The cache: a sample ring beside a queryable

`vendor/zenoh-pico/src/collections/advanced_cache.c` @ `_ze_advanced_cache_new(`: 878 B makes a ring
of `max_samples` heap samples and an outbox, two mutexes, an optional token and a queryable whose
handler (`_ze_advanced_cache_query_handler` 1,617 B) parses `_sn`, `_max` and `_time`, copies
the matching samples into the outbox under the ring's lock and replies them after it;
`_ze_advanced_cache_add` 166 B pushes a heap copy, letting the oldest go. The ring is
`lru_cache.c`'s (1,527 B).

### 2.3 The subscriber: three plain subscribers, one counted state, gets as plain gets

- **The declaration** (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
  `z_result_t ze_declare_advanced_subscriber(`, 3,241 B): one counted state
  (`_ze_advanced_subscriber_state_new`), then plain entities in order, each handed a count of the
  state as its closure's context: the subscriber, the history get (`_ze_advanced_subscriber_initial_query`,
  a plain `z_get` through `_ze_advanced_subscriber_run_query` 737 B), the late publishers'
  liveliness subscriber, the heartbeats' subscriber, the token. A refusal after the subscriber
  stands runs the one undeclare (`_ze_advanced_subscriber_undeclare` 447 B).
- **The sample** (`__unsafe_ze_advanced_subscriber_handle_sample` 2,732 B): per source, a
  hashmap entry of the last sequence number delivered, the pending gets and a sorted map of the
  samples held back (`_ze_advanced_subscriber_sequenced_state_t`, keyed by the entity global id);
  the timestamped sources likewise by zid. The miss handlers are an intmap of closures in the state
  (`_ze_closure_miss_intmap_t _miss_handlers;`).
- **The periodic query**: one job per SOURCE (`_periodic_query_handle` in each sequenced state,
  `__unsafe_ze_advanced_subscriber_spawn_periodic_query` 433 B,
  `_ze_advanced_subscriber_periodic_query_handler` 783 B), each with a count of the state.
- **The heartbeat** (`_ze_advanced_subscriber_heartbeat_callback` 811 B): an ordinary subscriber
  callback that reads the `u32` and asks a get when the source is behind.

zenoh-pico's whole advanced feature is therefore its plain entities, three small counted states
and two kinds of job; what its code adds over the plain API is the state machine of a sample and
the selector of a get, about 9,000 B of the 32,501 (est.: `handle_sample` 2,732, the cache's
handler 1,617, `populate_query_params` 1,201, the liveliness callback 1,099, the heartbeat
callback 811, the periodic handler 783, and the flushes).

## 3. How wz does it now

The composition is written once over a plane (`AdvancedPublisherOn<P: AdvancedPublisherPlane>`,
`EngineSubscriber<E>` over `SessionEngine`), and every ABI lends it a plane:

| wz body | bytes | what zenoh-pico does in its place |
|---|---:|---|
| `ze_declare_advanced_publisher` (the composite's `declare_in` inlined) | 5,479 | the declaration, 2,635 |
| `AdvancedPublisherOn<PicoPlane>::put_sample` | 2,183 | the plain put with the cache pointer, 470 plus the cache add 166 |
| `PicoPlane::declare_cache_queryable::{closure#0}` (the answer, shared) | 2,076 | the handler, 1,617 |
| `PicoPlane::declare_publisher`, `retained_key`, `time_number` | 1,177 | none: the plain declare, the key in the sample |
| `declare_in::{closure#2}` (the beacon's `Arc<dyn Fn>` tick), `Arc<BeaconPublisher>::drop_slow`, `AdvancedPublisherError`'s drop | 581 | the heartbeat handler 519, dropper 45 |
| `declare_subscriber_state` (the host's `declare_in` and `declare_over` inlined) | 8,156 | the declaration, 3,241 |
| `PicoSubscriberForms::form`, its drop, `retain` | 3,093 | none: the C closure is the callback |
| `on_late_publisher`, `on_heartbeat`, `issue_recovery_query`, `issue_get`, `Finish::run`, `periodic_tick`, `on_reply`, `on_live` | 8,270 | the liveliness and heartbeat callbacks, the run query, the drop handlers: about 5,400 |
| `State::admit`, `drain_timestamped`, `Outlet::hold`, `hold_sequenced`, `flush_sequenced`, `hold_timestamped`, `Outlet::find`, the two `vacant_slot`s | 9,227 | `handle_sample` 2,732 and the flushes it inlines |

The cause is the one `twin-doors.md` 7.2 read: each part keeps its own form of something the
session has, reached through counts because the plane is a party outside the session. On the
publisher's side specifically: the key is kept twice as `String`s (the key and the `@adv` key),
the counter is an `Arc<AtomicU32>` shared with an `Arc<dyn Fn>` tick that holds a weak count of an
`Arc` of the beacon's publisher and a third `String`, a refusal is boxed as a `PlaneError`, and
the put is a body of its own beside the plain put rather than the plain put with an option block.

## 4. The target structure

As section 3.0 of `twin-budget.md` writes it, for advanced:

- **An advanced entity is a kind of the session's entity row.** The publisher is the plain
  publisher's row plus an option block (a sequence column, a cache, a beacon, a token); the
  subscriber is the plain subscriber's row plus an option block (a per-source sequence column, the
  held-back samples, its gets, its jobs, its miss listener rows). The door is the plain door's
  family with the block as data: the advanced put is the plain put, stamped from the block and
  retained into it, as zenoh-pico's advanced put is its plain put with a cache pointer.
- **The cache is the row's retained samples**: records in the session's ring of cached samples
  (`CacheStore::in_ring`, already the cooperative engine's form), the queryable an ordinary
  queryable row whose handler reads them.
- **A beacon, a heartbeat re-ask and the retention sweep are one static periodic job over rows**:
  the engine's job table holds a row and a kind, not a closure; a job's context is a count of the
  entity's block, which its last holder lets go of (the one counted part zenoh-pico also keeps,
  because a job may run while its entity is retracted).
- **A late publisher's or a history get is an ordinary get row** (AS8 made the record a kind of the
  session's get place, `GetRecord`'s `Recovery`).
- **Miss detection is a per-source sequence column** (today `Sources<EntityGlobalId, SourceState>`
  in `wz_ext_pubsub::advanced_subscriber::state::sources`, fixed tables per subscriber).
- **Shared state holds data only**: the block is data; what a call needs (the engine, the key) is
  passed down from the row, never copied into the block.

When the L3 entity tables land (`docs/c-abi-migration/entity-machine.md`; K1
`SessionTables::release_drained_row` is landed, a declaration as `DeclaredRow` of a
`DeclaredTable`), the advanced kinds become variants of that table's row kind and their blocks
its columns; this lane writes its rows on the doors' and the port's existing entity rows
(`PlainPublisher`, `PlainQueryable`, `EntityRow`) and edits none of that lane's files.

## 5. What the structure deletes, by step

| step | deletes (bytes from section 3) | adds (est.) | twin, est. | client | receive Ir |
|---|---|---:|---:|---:|---|
| **P1** the pico door's advanced publisher as the plain publisher's row with an option block | `PicoPlane` and its five plane bodies (1,177 and the shared answer's wrapper), the composite's instance for it (`declare_in` inlined 5,479, `put_sample` 2,183, the `Arc<dyn Fn>` tick and the beacon's `Arc` drop 581, `AdvancedPublisherError`'s drop 126), the `String` keys and `Arc<AtomicU32>` | the door's declare about 2,600 (zenoh-pico's 2,635 for the same sequence), the put's block about 700, the beacon's one static job about 350, one counted block | -3,000 to -5,000 | 0 | 0 (no receive body changes) |
| **P2** the zenoh-c ABI's and the Rust API's publisher on the same block, the composite and its plane trait deleted | `AdvancedPublisherOn`, `AdvancedPublisherPlane` and its three other planes (tokio runtime, the two zenoh-c planes) | the block's rules (stamp, retain, beacon decision) once in `wz-ext-pubsub`, non-generic | 0 to -300 in the twin (the composite is no longer linked by P1) | 0 | 0 |
| **S1** the beacon, the heartbeat re-ask and the sweep as rows of one job kind in the engine's table | `Tick::Shared`'s arm where no Rust program asks it, `start_job`'s per-kind contexts | a kind column in the job table | -400 to -900 | 0 to -200 if the table's closure arm goes from the client's build | 0 |
| **S2** the subscriber's forms as the plain subscriber's callback row | `PicoSubscriberForms::form`, its drop and `retain` (3,093), `SampleKept` | the block's callback column | -2,000 to -2,800 | 0 | must not rise (the sample's hand-off) |
| **S3** the subscriber's declaration as zenoh-pico's sequence over the rows, the block written in the subscriber's place | the host's `declare_in`/`declare_over` inlined in `declare_subscriber_state` (3,950), `Strong<Shared>`'s drop glue (435), `AdvSubKept::engine` | the door's sequence over the plain declares | -2,500 to -4,000 | 0 | 0 |
| **S4** the late-publisher, heartbeat and periodic gets as one get row path with the selector as data | `on_late_publisher`'s and `on_heartbeat`'s inlined issue paths, `issue_get`/`issue_get_on` | none | -1,500 to -3,000 | 0 | 0 |
| **S5** the per-source column under the session's lock, the subscriber's own lock gone | the host's lock and `Shared`'s count around `State` | the column in the block | -800 to -1,500 | 0 | must not rise |

Target by case, at the end of the replacement (restated in 5.1; the figure that stood here,
+80,000 to +82,000, was the steps' sum, a diet of the host and not its replacement):

| case | now | target | basis |
|---|---:|---:|---|
| `pico-api-coop-nostd`, the `advanced` step | +91,270 (excess +57,522) | at or under +33,748 (excess 0), each part at or under zenoh-pico's (5.1) | the structure of section 4 priced from zenoh-pico's own bodies; the parts that cannot reach it are 5.2's rows, each with its cost |
| `pico-client-coop-nostd` | unchanged by advanced | 0 to -200 | the client links no advanced body; only S1 can move it, through the job table it shares |

The judgement of the task (both cases shrink) can hold for the client only through S1's shared
table; every other step is a twin-only change, and main is asked to read the client at each SHA to
confirm it does not grow.

### 5.1 The target, priced from the structure

When an advanced entity is the plain entity's row plus an option block, the heartbeat and the
beacon one static periodic job kind, a recovery or history get an ordinary get row and miss
detection a per-source column, then what an advanced step adds over the plain API is three things:
the cache store, the option block's readers (the declaration that writes the block, the put that
stamps from it, the sample walk that reads the per-source column, the retraction) and the periodic
job bodies. zenoh-pico's advanced is exactly that shape (its advanced put is its plain put with a
cache pointer, `vendor/zenoh-pico/src/api/advanced_publisher.c` @
`return _z_publisher_put_impl(z_publisher_loan(&pub->_publisher), payload, &opt.put_options, pub->_cache);`),
so its bodies price each part:

| part | what remains in the structure | zenoh-pico's bodies | target |
|---|---|---:|---:|
| cache store | the ring of a row's samples, its add, the queryable's answer (`_sn`, `_max`, `_time`) | `_ze_advanced_cache_new` 878, `_ze_advanced_cache_query_handler` 1,617, `_ze_advanced_cache_add` 166, `lru_cache.c` 1,527, the rest of `advanced_cache.c` | 5,380 |
| publisher block | the declaration's sequence over the plain declares, the put's two stamps and its retention, the retraction | `ze_declare_advanced_publisher` 2,635, `ze_advanced_publisher_put` 470, `_ze_undeclare_advanced_publisher_clear` 460, `_ze_advanced_publisher_state_clear` 254, the rest | 5,809 |
| publisher job | the heartbeat's run over a weak count of the block | `_ze_advanced_publisher_heartbeat_handler` 519, its dropper 45 | 564 |
| subscriber block | the declaration's sequence, the sample walk over the per-source column and its flushes, the late-publisher and heartbeat callbacks, the get's selector | `ze_declare_advanced_subscriber` 3,241, `__unsafe_ze_advanced_subscriber_handle_sample` 2,732, the liveliness callback 1,099, the heartbeat callback 811, `populate_query_params` 1,201, `run_query` 737, `_ze_advanced_subscriber_undeclare` 447, the rest | 15,366 |
| subscriber job | the periodic query's run | `_ze_advanced_subscriber_periodic_query_handler` 783, `__unsafe_ze_advanced_subscriber_spawn_periodic_query` 433 | 1,216 |
| miss listeners | a listener row's declare and call | 742 | 742 |
| the heartbeat's payload | zenoh-pico serializes the `u32` (3,424); the twin writes its four bytes in place (`heartbeat_payload`, P1) | 3,424 | 0 |
| what the step links outside the named bodies | the step's own wiring | 1,247 | 1,247 |
| **total** | | **33,748** | **30,324** |

The sum of the parts' targets is under zenoh-pico's step because the payload's serializer is no
part of the structure. The step's target is held at +33,748, the 3,424 left as room for what 5.2
does not settle.

### 5.2 What cannot reach it, and why

| row | bytes now | why the structure does not remove it | what settles it |
|---|---:|---|---|
| the session core's get family the step turns on (`engine-host`: selector parameters, timeout, target, consolidation, reply source info) | part of the 23,305 not named for advanced (section 1) | zenoh-pico's advanced needs `Z_FEATURE_QUERY`, and its query step counts that code; whether the twin's per-feature base for `advanced` holds `query` decides whether this belongs to the step at all | main's per-feature reading with `query` in the base of `advanced` (section 8, item 2); counted in the step, it is an attribution row for the owner (`twin-budget.md` section 7), not a body this lane can delete |
| the `_time` grammar (`decimal_digits` 1,981, `parse_edge` 1,655, `add_secs` 877, `parse_duration_with` 361) | 4,874 | the number itself is already read by the C library's `strtod` on a unix host (`time_number`), as zenoh-pico reads it; what is left is the grammar that refuses a selector zenoh-pico's reader takes as far as it parses | a behaviour row under D-API-1 (`twin-budget.md` section 2.4), cost 4,874 |
| a miss listener that may retract itself in its own call (`crates/wz-ext-pubsub/src/advanced_subscriber/miss_listeners.rs`) | 1,846 over zenoh-pico's 742 | the call is counted so the retraction waits for it; zenoh-pico's intmap has no such wait | a behaviour row under D-API-1, cost at most 1,846 |

With both behaviour rows kept, the finished replacement is at or under +40,468 (33,748 + 4,874 +
1,846); the step's own target, everything else, is +33,748.

## 6. What structure cannot close

- The session core's get family the step turns on (`engine-host`): zenoh-pico counts the same
  code in its `query` step's base. An attribution for the owner (`twin-budget.md` section 7), not
  a step here.
- The `_time` grammar over the wall clock (4,874 B in sessions): zenoh-pico's `strtod` is outside
  its count (`twin-budget.md` section 2.4).
- The miss listeners' calls counted so a listener may retract itself in its own call
  (`crates/wz-ext-pubsub/src/advanced_subscriber/miss_listeners.rs`): a behaviour zenoh-pico's intmap lacks; kept.

## 7. P1 in detail: the pico door's advanced publisher

**The put** (`ze_advanced_publisher_put`, `ze_advanced_publisher_delete`): the plain
publisher's `publish` with the block's stamps (a time from the session's clock ordered by the
session's times, as now; the source info from the counter when sequenced) and its retention into
the store, in the composite's order (room checked first, then the time, then the number). One body
for a put and a delete, as now.

**The beacon**: one static job body over a weak count of `Sequenced`, started on the engine's job
table (`Tickers::start_ticker` with `Tick::raw`, the id kept and stopped by `stop_ticker`, so no
handle holds an engine count); a run upgrades the count, decides by `heartbeat_due` (periodic:
always; sporadic: when the counter moved; nothing before the first sample), puts the last number's
four bytes on the beacon's publisher (`heartbeat_payload`, the bytes `z_serialize::<u32>` writes,
so the beacon links no serializer), and keeps the counter it sent for. The counted part is the one
zenoh-pico also counts (its state's `_ze_advanced_publisher_state_weak_t`), for the same reason: a
run may be under way while the publisher is retracted, and the last holder retracts the beacon's
publisher.

**The retraction** (the state's `Drop`, one body for an undeclare and a refusal part way): the
publisher, the key no cached sample took, the token, the job stopped and the `Sequenced` count let
go, the cache's queryable, the store, the key a cached sample took. The order the composite has now
(`crates/wz-ext-pubsub/src/advanced_publisher.rs` @
`impl<P: AdvancedPublisherPlane> Drop for AdvancedPublisherOn<P> {`), which is zenoh-pico's.

**What stays the same**: every refusal code (`Z_EINVAL` for a zero heartbeat period and for an
`@adv` key no peer could take, `Z_ERR_SYSTEM_OUT_OF_MEMORY` for a full place or no ring room,
`Z_ERR_GENERIC` for a refused declaration, the put's codes of `advanced_publish_code`), the
handle's layout, the loan of the publisher's own key, the cache's answer, the token's key.

**Tests** (`wz-capi-pico` `advanced` tests):

| test | holds | red if |
|---|---|---|
| `the_sequenced_block_numbers_puts_and_deletes_from_one_counter` | two puts and a delete take 0, 1, 2 and the beacon decision reads 3 | the delete leaves the counter, or a put takes a number before its time |
| `a_sporadic_beacon_sends_only_when_the_counter_moved` | the static job body over a `Sequenced`: periodic sends every run, sporadic only after a put | the mode's test in the job body |
| `a_beacon_job_whose_publisher_is_gone_ends` | a run after the last strong count went answers `false` and sends nothing | the job's upgrade |
| the existing `an_advanced_publisher_lies_in_a_place_of_its_session` and `an_advanced_publisher_holds_its_engine_through_its_place_and_its_plane` (renamed, one count) | the place and the engine count | the state keeping a second engine count |

## 8. What main is asked to read

1. At each step's SHA, `size_ledger_gate.py --per-feature pico-api-coop-nostd` (the `advanced`
   row) and the totals of `pico-client-coop-nostd` and `pico-api-coop-nostd`.
2. Once, the step-library explain before and after `advanced`: which bodies the 23,305 B of the
   step's excess not named for advanced are (section 1).
3. `pico-compare.sh subprofile` receive at P1's SHA (expected unchanged: no receive body changes).

## 9. Landed steps

| commit | what | coherent measurement point |
|---|---|---|
| `a6bbb3e00d` | this document | (docs) |
| `2fff97539a` | AS7's three commits taken back (the twin grew 2,523 B over them, main's reading of `17fea3c620`) | yes: the host as AS8 left it |
| `90fbd1f2ea` | AS8's compile and clippy reds: a recovery get's row taken with no record handed back by value, `no_get_stands` on the token | yes: the first SHA of this lane expected to build |
| `b1b926b954` | the target priced from zenoh-pico's own bodies (5.1, 5.2) | (docs) |
| `2eb7b120c4` | P1: the pico door's advanced publisher as a plain publisher and its block (`advanced_block.rs`); `PicoPlane` and the composite's pico instance deleted; `proposed_stamp`, `heartbeat_payload`, `heartbeat_due` and `SampleBody::of_bytes` written once in `wz-ext-pubsub` for both | yes: expected `pico-api-coop-nostd` -3,500 to -6,500 B, `pico-client-coop-nostd` 0, receive Ir 0 |
| `31516b8be5`, `834bad6897` | P1's compile reds: the retraction's atomic read, a tokio build without `connectivity` (the engine traits imported for the cooperative engine only, the anchor test on the test heap's counter) | `834bad6897` replaces `2eb7b120c4` as P1's point |
| `60af584766` | the beacon test's session opened with two publishers: the heartbeat's publisher is the session's second, past the one a pico-preset session opens with (as before P1: the plane declared it the same way) | (test) |
| `d2c8e163f2` | S2: the host declares the subscriber's four entities through a `Declarer` (`Literal` for the hosts with no plain doors); the pico door's `PlainEntities` declares each as its plain entry point does, so the session's record of each entity holds its keys and the subscriber keeps none. `PicoSubscriberForms`, `AnchorRooms` (`advanced_forms.rs`), the host's `wire_of`, `form_of`, `identity_of`, `Held` and the forms the subscriber kept for its background are deleted, with the four `DeclaredKeyexpr` constructors only they called. A key the session cannot declare now refuses the subscriber, as the plain doors and zenoh-pico refuse it, where the forms fell back to the literal | yes: expected `pico-api-coop-nostd` -2,000 to -3,500 B, `pico-client-coop-nostd` 0, receive Ir 0 (the sample's hand-off is unchanged) |
| `da3786056a` | S3: the subscriber's entities and jobs are rows of the engine's tables held with one count of the engine (`Rows`), retracted in the tokio runtime's order by one drop; `Subscription`, `Token` and the subscriber's two `Ticker` handles (four engine counts and their drops) deleted; the pico state reads its subscriber's engine and keeps no count of its own | yes: expected `pico-api-coop-nostd` -400 to -900 B, client 0, receive Ir 0 |
| `8e9b2c1000` | S4: every get of the subscriber takes one path, `ask`, its key as data (`GetOn`: the history's, a source's cache, a token's own key) beside its parameters; the four history and late-publisher issuers and `issue_get_on` deleted | yes: expected `pico-api-coop-nostd` -800 to -2,000 B, client 0, receive Ir 0 |
| `42adf88e9a` | S1: a job's shared closure arm (`Tick::Shared`) only in builds with `shared-sinks` (the Rust API, the tokio engine); the cooperative C library's ticker table runs and drops plain jobs alone | yes: expected `pico-api-coop-nostd` -100 to -300 B, client 0 (the client build runs no jobs), receive Ir 0 |
| `cf18c85600` | P1's reading (+291 B where -3,500 was expected) and its two clippy reds. Where the bytes went: the deleted plane held the publisher's put, its declare and its retraction each as one out-of-line body (the composite's `put_sample`, `PicoPlane::declare_publisher`, the composite's `Drop`); the block wrote them as plain methods, which the optimizer copied into each caller: `Block::publish` into the put and the delete, `PlainPublisher::declare` (the key's declaration and the filter's) into the publisher's and the heartbeat's, `Block::retract` into the undeclare and the refused declaration. Each is out of line again. The pending get's row is a union each kind writes and reads (`GetRecord`), so the recovery take reads no other kind's record and has no arm for one | yes: expected `pico-api-coop-nostd` -2,000 to -4,000 B against `834bad6897`, client 0 |

| `357d5b49ea` | a heartbeat's number read from its four bytes in place (`heartbeat_number`), so the subscriber links no deserializer, as the publisher since P1 links no serializer; one non-generic search of a free source row (`vacant_among`) for the sequenced and the timestamped tables | yes: expected `pico-api-coop-nostd` -300 to -700 B, client 0, receive Ir 0 |

| `36234db8fc` | the publisher's cache as data of its place: a cache's rows in the session's ring (`CacheRows`: owner, depth, ring bytes, reply QoS) with the ring's bytes handed to each call; the publisher's place an `Answering` one (`AdvPubPlace`) whose kept part holds the rows, and the cache's queryable a plain function over the place it keeps (`answer_cache`, the `queryable_sink_at` pattern). Deleted on the cooperative engine: the store's `Arc<Samples>`, its boxed reach of the ring (`SessionCacheBytes`) and that reach's engine count, and the shared closure of the queryable. The tokio engine keeps the heap store | yes: expected `pico-api-coop-nostd` -800 to -1,800 B, client 0, receive Ir 0 |
| `c3a210f637` | the sequenced and the timestamped sources in one table keyed by source (`SourceKey`), the kind a column of each row (`SourceRow`): one table's bodies, one owner numbering, one idle test, one walk for the sweep and the flushes. The table's `MAX_ADVANCED_SOURCES` rows are now shared by both kinds | yes: expected `pico-api-coop-nostd` -600 to -1,500 B, client 0, receive Ir 0 |

### 9.1 What is left of the replacement

- **S5, the per-source column under the session's lock.** The subscriber's machine (`State`: the
  per-source sequence rows, the held-back samples, the miss handlers) still sits behind the host's
  own lock in the shared part (`Shared::state`). Moving it under the session's lock needs the
  engine to run the sample walk inside its own delivery (a kind of the subscriber row whose sink is
  the walk), which is the L3 entity-table lane's row kind (section 4, the last paragraph): this lane
  edits none of that lane's files. Until then the lock and its count stay; their cost is the
  `Shared` lodging and the `CalledGuard` bodies (est. 800 to 1,500 B).
- **P2, the zenoh-c ABI's and the Rust API's publisher on the block.** Does not move the pico twin
  (the composite is not linked there since P1); it deletes `AdvancedPublisherOn` and its plane trait
  from `wz-ext-pubsub`.
- **The rows of section 5.2** (the get family `engine-host` turns on, the `_time` grammar, the
  self-retracting miss listeners) stand as written there.

Main is asked to read the twin at `cf18c85600`: if the `advanced` step is still over +33,748 B, the
step-library explain before and after `advanced` (section 8, item 2) names the bodies over, and the
next step is chosen from those bodies, not from this list.

### 9.2 The bodies left that this lane owns, and what each would take

Read from the explain of the integration tip before P1 (`explain-grr5-api.json`, 2026-11-29), the
bodies it names for advanced in the twin, less those P1 to S4 deleted:

| body (B) | what it is | what removing it takes |
|---|---|---|
| `declare_subscriber_state` 6,430, `ze_declare_background_advanced_subscriber` 1,013 | the host's declaration inlined in the door, now over the declarer and the rows (S2, S3) | re-read at `cf18c85600` before anything more: S2 and S3 deleted the forms, the per-entity counts and the anchors this body carried |
| `State::admit` 2,163, `drain_timestamped` 1,338, `Outlet::hold` 991, `hold_sequenced` 908, `flush_sequenced` 906, `RecordRing::write` 864 | the sample walk over the held-back samples, which lie in a ring of the subscriber's own bytes (no heap), where zenoh-pico keeps a heap map | the subscriber's row kind in the engine's table (9.1, S5); the ring is the no-heap form of the held samples, a structure cost, not a copy |
| the cache's answer (`query_handler_reading` closures 1,119 + 577, `selector_u32` 429) and `Samples::keep` 971 | the cache's queryable answering `_sn`, `_max` and `_time` from the session's ring, over `Arc<Samples>` and a boxed reach of the ring | the store as data of the publisher's row (its owner id and depth in the session's ring) answered by a plain function over the row: it needs the publisher's place counted while a query reads it, as a plain queryable's place is (`queryable_sink_at`), since an undeclare of a queryable does not wait for a query in flight |
| `time_range` 5,827 | the `_time` grammar | a behaviour row (5.2) |

### 9.3 The bodies at `e4f941ec71`

From the twin's bodies at `e4f941ec71` (`bodies-adv5-pico-api-coop-nostd.txt`), summed over every
owner of each body whose owner or name is advanced's: 54,918 B in all. The largest:

| B | body | what it is, and what is left to do |
|---:|---|---|
| 5,110 | `answer_cache` | the cache's answer over the publisher's place (P1, `36234db8fc`): the `_time` grammar 2,014 of it (a behaviour row, 5.2), the walk and the replies the rest |
| 4,343 | `ze_declare_advanced_publisher` | the door's declaration with `Block::begin` and `declare_rest` inlined, zenoh-pico's 2,635 the measure; the `@adv` key is made twice (once to check it before anything is declared) |
| 4,287 | `declare_subscriber_state` | the subscriber's declaration over the declarer and the rows (S2, S3) |
| 2,287 | `State::admit` | the sample walk (9.2) |
| 2,199 | `Block::publish` | the put's stamps and its keep in the ring |
| 1,534 + 1,218 | `on_late_publisher`, `on_heartbeat` | the callbacks, each over a parsed `@adv` key whose zid is a `Vec` (`AdvPublisherSource`), which the tokio runtime's subscriber reads too |
| 1,080 + 1,053 | `fire_adv_miss`, the listener rows' `insert` and `leave` | the miss listeners as rows of the session's (a behaviour row, 5.2) |

`c100a95cf5` takes the subscriber's kept count of the engine away on the cooperative engine, where
the place's lender holds one already.

### 9.4 Steps after `5b27345410`, and what is left to decide

| commit | what | measurement point |
|---|---|---|
| `debd1d3c4f` | the reds of `e4f941ec71`'s tests, both in tests whose claims were this lane's: a cached publisher holds two engine counts, its place's lender and the publisher's key its cache keeps (the key's text holds the engine, as every kept key's does), not one; the plain-door entity test derives the publishers' key rather than spelling it, as the file's own rule asks | (tests) |
| `903c3a58f6` | a token's and a beacon's zid held in place (`AdvPublisherSource` over `TimestampZid`): the parse allocates nothing, `handle_heartbeat` and the tokio runtime's late-publisher get take the zid lent | yes: expected `pico-api-coop-nostd` -200 to -600 B |
| `a0ac32d015` | a publisher's `@adv` key written in fixed memory (`write_entity_adv_ke`), checked once at the widest id before anything is declared, and written once with the publisher's own: no `String` made twice, and a key too long for a session refused with nothing declared | yes: expected `pico-api-coop-nostd` -300 to -700 B |

At `e4f941ec71` main read the twin at 604,981 B, -7,661 B from the integration base's 612,642,
and the client unchanged at 178,498 B.

Two questions only the owner or main can settle, and the lane goes on with what does not wait on
them:

1. **The target.** The `advanced` step's excess was 57,522 B (section 1). This lane's files hold
   the named advanced bodies (54,918 B at `e4f941ec71`, 9.3); the remainder of the excess lies in
   the session core's get family `engine-host` turns on (5.2, an attribution: zenoh-pico counts it
   in its `query` step), the behaviour rows of 5.2 (the `_time` grammar, the self-retracting miss
   listeners) and the sample walk over the held-back samples, whose move under the session's lock
   is the L3 entity machine's row kind (9.1). The lane cannot bring the step to +33,748 B within its
   own files; it can bring its named bodies toward zenoh-pico's and name the rest, as 9.2 and 9.3
   do.
2. **"No old path beside the new" for the other presets.** In the pico twin no old path is left:
   the composite (`AdvancedPublisherOn`), `PicoPlane`, the subscriber's forms and anchors are not
   linked. The composite and its plane trait still serve the zenoh-c ABI (`CPlane`, `NodePlane`)
   and the Rust API (`SessionPlane`); moving those onto the block is P2, which moves neither nostd
   image. Whether P2 belongs to this lane's finish is the owner's call.

### 9.5 The owner's rulings, and P2

| commit | what | measurement point |
|---|---|---|
| `9c1b7b7175` | ruling 2, the `_time` grammar as a build switch (`advanced-time-grammar`): on in wz's profiles, off in the zenoh-pico preset, where the cache reads a range as zenoh-pico's `_z_time_range_from_str` does (`now(...)` bounds alone, the number C's `strtod` reads at a duration's head) and links none of the grammar | yes: expected `pico-api-coop-nostd` down by most of the grammar's 4,874 B |
| `7b792d1671` | ruling 2, the self-retracting miss listeners as a build switch (`advanced-miss-self-retract`, the port's `ext-listeners-reentrant`): off in the zenoh-pico preset, the rows are called with their lock held and count no call, as zenoh-pico calls its miss handlers under its subscriber's lock | yes: expected `pico-api-coop-nostd` down by most of the 1,846 B over zenoh-pico's 742 |
| `db8854f6dd` | ruling 4 (P2): the zenoh-c ABI's session and node publishers and the Rust API's publisher are each their host's plain declarations and `wz-ext-pubsub`'s block (`PublisherPlan` refuses before anything is declared, `PublisherBlock` stamps, keeps and decides the beacon); `AdvancedPublisherOn`, `AdvancedPublisherPlane` and the recording plane's tests are deleted, the block's own tests in their place | neither nostd image moves; the zenoh-c and Rust API builds lose the composite's generic copies |

Ruling 1 (the get family `engine-host` turns on, attributed to the query step) has no owner map to
go in: `size_ledger_gate.py --per-feature` reads each step as a build (`feature_steps`), and its
owner rules place bytes in areas, not in steps. The query step already comes before `advanced`
in the twin's feature order (`deploy/wz-config.toml`), and the cooperative engine's `query`
already turns on the same session-core features (`crates/wz-capi-coop/Cargo.toml` `query`):
`engine-host` adds only `reply-source-info` and `ext-pubsub-serde-codec`. The bytes the advanced
step adds there are code the subscriber's host reaches through the port's get that the plain
`z_get` does not link. Moving them needs either a step attribution in the ledger (a gate change for
main) or the host's gets on the plain get's path; this is main's call.

What is left after P2:

- The pico block (`crates/wz-capi-pico/src/advanced_block.rs`) stamps its puts with its own
  `publish`, beside `PublisherBlock::put_sample`: it orders its times through the session
  (`order_data_stamp`) and keeps its samples as rows of the session's ring (`CacheRows`), which
  the shared block does not. One stamping body for both needs the block to take the session's
  order and the ring's cache; the next structural step of this lane.
- The named bodies of 9.3 are single bodies over the shared machine with no second path; what
  remains in them is what they inline, which main's per-body explain at `7b792d1671` names.

### 9.6 After the rulings' answers

| commit | what | measurement point |
|---|---|---|
| `76a0f4ac0b` | the two behaviour switches declared in `core` as every capability is (name-only features of `wz-capi-core`, forwarded by the pico ABI's), the hand-edited outputs taken back; main regenerated them as `eb85553dd1` | (configuration) |
| `001ed407d0` | one put body for every host (`publish_sample`): the pico block stamps through it, its time ordered by the session and its samples kept through its ring (`SampleKeep`), as `PublisherBlock` keeps them in a store; the block's own stamping and `SampleBody::of_bytes` are gone | yes: `pico-api-coop-nostd` expected unchanged within a few hundred bytes (one call site, one body) |

The subscriber host's gets already take the plain `z_get` path at every layer this lane reads:
both call the engine's one `SessionEngine::get_on_wire`, both build their options with the one
`QueryOptionsOf` builder, and both records lie in rows of the one `GetRecord` union of the pico
ABI's `get_row.rs` (a program's closure, or the recovery machine). What differs per get is the
record kind's callback, which is row-kind data. The bodies main counts as a second get family are
asked for from the twin explain before anything more is moved.

### 9.7 From the twin bodies at `dbed29f6a4`

At `dbed29f6a4` main read the twin at 599,034 B, -13,608 B from the integration base's 612,642,
and the client unchanged at 178,498 B. The advanced bodies of the twin's dump sum to 50,439 B
(54,918 B at `e4f941ec71`); the largest by symbol are `declare_subscriber_state` 4,300,
`ze_declare_advanced_publisher` 3,921, `answer_cache` 2,857, `Block::publish` 2,381 and
`State::admit` 2,287, each one body over the shared machine.

| commit | what | measurement point |
|---|---|---|
| `2bc33fc1ae` | the subscriber's detection token and its publishers' detection key written in fixed memory (`write_entity_adv_ke`, `write_publisher_detection_ke`); a key past a session's row refused as the engine refuses it | yes: `entity_adv_ke` 1,071 B and part of `adv_ke` 440 B leave the twin |
| `ed437137fc` | a pico `_time` range resolved once per query (`PicoRange::resolve_at`, `ResolvedRange`), the per-sample `contains_at` gone | yes: `PicoTimeReader::contains` (1,013 B) becomes a comparison |
| `57b21f0d91` | both publisher-detection doors write their key through one helper (`publishers_key`) in fixed memory | yes: the rest of `adv_ke` leaves the twin |

### 9.8 B7: the subscriber's shared part with one holder (S5)

What AS7 did and why it grew: its three commits (`92a9512a9f`, `34c7b8c6fe`, `b3290420df`, taken back
by `2fff97539a`) wrote the subscriber and the publisher into their places, each `Drop` the one
retraction body, and kept `Strong<Shared<E>>` beside them. The place became a holder and the
count stayed one, so every reach paid both, and the twin read +2,523 B. S2 to S4 since did the
entities' and the jobs' half as rows held with one count of the engine. What is left is the shared
part itself.

What holds `Shared<E>` now (`advanced_subscriber/host.rs`): the subscriber (`EngineSubscriber::shared`),
each entity's callback (`own_sink`, a strong count each), each job (a weak count, `job_subscriber`),
and each get in flight (`GetCancel`, `end_get`, `let_go`). The lodge's frames for them are 1,136 B
on the twin (u1 5.8), beside the host's lock (`Shared::state`, `CalledGuard`, the holder word).

The rule for both steps: the subscriber's place is the one holder, and a step that makes it a holder
deletes the count in the same commit. A reach borrows the place within the life its own row
guarantees, and no reach takes a count of its own.

| step | change | deletes | adds (est.) | twin | client | receive Ir |
|---|---|---|---:|---:|---:|---|
| **S5a** | the shared part lies in the subscriber's place, an answering place as a plain subscriber's is (`object_slot::Answering`). Each entity's callback, job and get names the place. Its premise, read to the line before it is written: a retraction returns with the row's callback let go of (the port's undeclare, a ticker's stop and a token's cancel each wait for a running call outside a callback), on both engines. A retraction from inside the subscriber's own call leaves the place to that call's end, through the place's one hold. | `Strong<Shared<E>>` and `WeakRef` in the host, `own_sink`'s and `GetCancel`'s counts, `job_subscriber`'s upgrade, `held`, `let_go_weak`, the lodge's 1,136 B of frames | the place's hold and let-go on the existing answering form, about 300 to 500 | -600 to -900 | 0 | 0 (the sample's hand-off reads the same machine) |
| **S5b** | the per-source machine a column of the subscriber's row, walked by the engine inside its own delivery with the session's lock held: a kind of the subscriber row whose sink is the walk | the host's lock around `State`, `CalledGuard` on this path, the holder word and its re-entry test | the row kind's column and its walk call | -500 to -1,000 | 0 | must not rise: read on the receive bench before it is kept |

S5a waits on nothing in the entity tables: it changes who holds the shared part, not where the
engine keeps rows. Its proof is a test in the host's suite that a subscriber's place goes back with
its last reach whatever the order (undeclare, a get's end, a job's last run), red if any reach still
counts the shared part. S5b is the entity table's row kind (u1 K1 and K3, the session state's tables)
and is written on them once they have merged, in those files' owner's order. The client links
neither step.

**S5a withdrawn: its premise does not hold.** Read on `0ac50f22fb` before anything was written. Three
retraction paths return while a reach of the shared part still runs:

1. A job's stop does not wait for its run. The port states it (`wz-capi-port/src/engine.rs`
   124-125: a tick already running is not interrupted, and none starts after the stop returns), and
   the cooperative engine's table hands a running job to its runner, which lets it go once the run
   is over (`wz-capi-coop/src/engine/ticker.rs` 106-116). On the multi-threaded arm the read task
   runs the tick while the program retracts, so the job's context must outlive `stop_ticker`:
   today `job_subscriber` upgrades a weak count (`host.rs` 1639).
2. A retraction from inside a callback of the session returns at once (`engine.rs` 487-496), and
   the gets' teardown cancels without waiting there (`GetCancel`'s drop, `host.rs` 752;
   `wz-capi-port/src/cancellation.rs` 168-176: what the get reaches stands by a count of its own).
3. A background subscriber is never retracted (`Rows::let_stand`, `host.rs` 703): its part goes
   with whichever row, job or get the session's close lets go of last.

So the part lives as long as the last of its handle, its callbacks, its jobs and its gets: a count,
as zenoh-pico's state is (section 2.3). The count is already the place's own: `SubscriberCore` is
the lodging in the place the host lends (`host.rs` 774, `Strong::lodge_in` at 1048). No second
holder stands to be removed; AS7's +2,523 B came from adding one.

**S5b's ground.** The count goes when the session owns the part's life, which needs:

- **(a)** a stop of a periodic job that waits for a run in flight on another thread, as an
  undeclare waits for a callback, and returns at once only from inside that run;
- **(b)** a retraction made inside a delivery whose free the session defers to the delivery's end:
  one deferred-free list of the session, run where the delivery returns;
- **(c)** a background subscriber held by the session as a kind of its rows, freed by the close once
  every row is down.

**S5b landed** (`c8000d1242` to `b6779250c5`): the machine is the subscription row's column, and
the column is the part's one owner, so the count is gone. The engine holds the part's place for each
reach it makes, the row, each side row tied to it, each get and each job the column owns, and the
last hold's release runs the engine's finisher once (`crates/wz-capi-port/src/column.rs` @
`pub struct ColumnLife {`). (a) is met by a hold instead of a wait: a job the engine runs holds the
place (`HeldJob` on the tokio engine, `JobHold` on the cooperative one), so a run after the stop
reaches a standing place. (b) is the cooperative engine's finisher, which defers the let-go until no
delivery of the engine can reach the place (`crates/wz-capi-coop/src/engine/column.rs` @
`pub(super) fn finisher(deliveries: &Deliveries) -> Finisher {`); the tokio engine's runs it at
once (`Finisher::at_once`). (c): a background subscriber's part goes with the column's let-go when
the engine lets its row go. The lodge's counted forms and pico's part counts are deleted; the pico
place keeps one hold for the part (`core_hold`), given back by that let-go (`give_back_core`).

## 10. Rows D and U4: one kept-sample form, one owner of the subscriber's part, the rest by part

Design for rows D (S5, B8) and U4 of the byte plan. Nothing here was built or measured by this
section; the figures are main's per-body dump of the twin at `1c87ea4763` (whole bodies over every
area), or estimates named as such.

### 10.1 The reading

The advanced bodies of that dump (a symbol or owner naming `advanced` or `ext_pubsub`) sum to
46,787 B. The parts this section prices:

| part | bodies (B) | zenoh-pico's for the same job (B) |
|---|---|---|
| kept samples: write and read | `RecordRing::write` 928, `held` 849, `pop_tail` 277, `oldest_of` 256; `keep` inlined in `Block::publish`, `place` inlined in `Outlet::hold` 1,141 | `_z_sample_copy` (base, not counted), `_ze_advanced_cache_add` 166, `lru_cache.c` 1,527 |
| the cache's answer | `answer_cache` 3,404 (the walk, the replies and the time filter inlined), its closure 379, `param_value` 603, `selector_u32` 429 | `_ze_advanced_cache_query_handler` 1,617 and its parsers |
| the sample walk | `State::admit` 2,269, `drain_timestamped` 1,567, `hold_sequenced` 908, `flush_sequenced` 906, `hold_timestamped` 564, `Outlet::find` 528, `hand_on` 323 | `__unsafe_ze_advanced_subscriber_handle_sample` 2,732 and its flushes |
| the subscriber's host | `on_late_publisher` 1,477, `Finish::run` 1,022, `on_heartbeat` 959, `ask` 951, `issue_get` 809, `periodic_job` 577, `on_live` 403, `on_reply` 298, `end_get` 280, the drop glue of `GetCancel` 229 and `Rows` 145 | the liveliness callback 1,099, the heartbeat callback 811, `run_query` 737, the periodic handler 783 |
| the declarations | `declare_subscriber_state` 4,140, `ze_declare_advanced_publisher` 3,889, `drop_advanced_subscriber` 1,077 | `ze_declare_advanced_subscriber` 2,612 + 583, `ze_declare_advanced_publisher` 2,030 |
| the put | `Block::publish` 2,353, `ze_advanced_publisher_put` 578 | `ze_advanced_publisher_put` 470 over `_z_publisher_put_impl` |

### 10.2 B8: one kept-sample form

**The ruling** (delegated to main, 2026-11-30): one kept-sample representation shared by the
advanced cache's ring and the subscriber's held-back samples, at the shape zenoh-pico keeps, and no
second form.

**zenoh-pico's shape.** One `_z_sample_t`, copied by `_z_sample_copy` into the cache's ring
(`vendor/zenoh-pico/include/zenoh-pico/collections/advanced_cache.h` @ `_z_sample_ring_t _cache;`)
and into each source's sorted map of held samples
(`vendor/zenoh-pico/include/zenoh-pico/api/advanced_subscriber.h` @
`_z_uint32__z_sample_sortedmap_t _pending_samples;`, filled at
`vendor/zenoh-pico/src/api/advanced_subscriber.c` @ `_Z_CLEAN_RETURN_IF_ERR(_z_sample_copy(new_sample, sample)`),
read back as the sample the callback takes and the reply sends
(`vendor/zenoh-pico/src/collections/advanced_cache.c` @ `res = _z_query_reply_sample(query, sample, &opt);`).
One copy in, one sample read back, one reply of it.

**wz now.** The store is already one: a record of `advanced_cache::ring`, the cache's in the
session's ring, the held-back samples in the subscriber's own span. Around it the form is spelled
twice:

- two writers: `RecordRing::keep` from a `SampleBody` and the stamps a put hands it, and
  `RecordRing::place` from a `SampleView`, each with its own loop for room and its own
  `Stamps`;
- two readers: `held` into `Held`, which the answer walks through the `HeldSamples` trait object
  (`OwnedRecords`) and re-spells as a reply field by field, and `view_at` into `RecordView`, the
  `SampleView` the subscriber hands on;
- outside the nostd images, a second form: `CachedSample` on the heap (`cache-heap`: the tokio
  engine, the zenoh-c ABI, the Rust API), and the machine's owned `Sample` (`State::ingest`,
  `Delivery::Held`).

**The form.** A kept sample is a record. It is copied in by one body from a `SampleView` (the
`_z_sample_copy` of the shape), read back as one `SampleView` (`RecordView`), and a cache replies
it by one body from that view (the `_z_query_reply_sample` of the shape). What differs between
the cache and the hold-back is the room each may take, which is an argument, not a form.

**Two placements, kept.** The records stay in two spans: the session's ring under the engine's
lock of it (the caches), and each subscriber's span under its machine's lock (the hold-back). One
span for both was read and refused:

1. A cache's keep takes room from the ring's oldest record whatever its owner, so that a sample
   no longer than the ring is always kept (`CacheStore::check_room` promises it before the put
   takes a number). A held-back sample cannot give its room: taken, it would be lost with its
   order, where the machine now hands on what it holds before it gives up a wait
   (`hold_timestamped`). Either the cache's promise or the hold-back's would break.
2. A held record is handed on where it lies. In the session's ring it would be handed with the
   ring's lock held, and an application callback that puts on an advanced publisher with a cache
   takes that lock again.

zenoh-pico meets neither, because each of its kept samples is an allocation of its own; the two
spans are the no-heap form of that heap.

**Steps.**

| step | change | deletes | twin (est.) |
|---|---|---|---:|
| B8a | one writer: `RecordRing::keep(owner, room, body, stamps)`, out of line, `room` a bound of the owner's records (a cache: its own oldest past `max_samples`, then the ring's oldest of any owner) or the spare room alone (the hold-back: dead records at the tail); a put hands its parts and the stamps it sent with (`Stamps::sent`), a subscriber's view is read into the same parts (`place`) | the second loop for room and the second `Stamps` built inline in each caller | -300 to -700 |
| B8b | one reader, read again at B8a: already one (`held`, which `RecordView` wraps); the answer's walk through `HeldSamples` exists for the heap form and goes with it (B8c) | (with B8c) | 0 to -200 |
| B8c | no second form: the heap cache keeps each sample as a record in a box of its own, written by B8a's writer and read by `RecordView`, its `Retained` beside the box; the machine takes recovered samples as views only | `CachedSample`, `Held::of`, `HeapSamples`, `SampleBody::to_cached`, `State::ingest`, `Delivery::Held`; the callers of `cache_sample` (`wz-runtime-tokio`, `wz-zenoh`, `wz-capi-c`) hand a view | 0 (neither nostd image links the heap form) |

Tests (`wz-ext-pubsub`, `advanced_cache::ring`): a cache's keep lets its own oldest go past its
bound and then the ring's oldest of another owner (red if the bound keeps the owner's oldest, or if
a cache's keep takes only the spare room); the hold-back's keep refuses while every record is live
and keeps once its oldest is let go, the view's reliability read back with it (red if the spare
keep pops a live tail). B8c's tests: the heap cache's answer equals the ring cache's for the same
samples (red if the two placements answer differently).

### 10.3 S5, read against P11

**What the plan asks**: the per-source column under the session's lock, the subscriber's own lock
gone (9.1).

**What main is** (S5b, 9.8). The machine keeps no lock of its own: it is the subscription row's
column, every entry walked by the engine under the lock its deliveries to the row are serialized
by, the session's lock on the cooperative engine and the row's own on the tokio engine
(`crates/wz-capi-port/src/column.rs` @ `so the machine keeps no lock of its own`). What a walk
hands on, the holes it reports and the gets it asks are staged and made after that lock, in the
order staged, so P11 holds: a callback that calls its own session runs with no lock of it held, and
the samples keep their order across every entry. The delivery turn this section designed, on U1's
`RecordHand`, is not written: the staged hand-out does its work.

**One owner of the part.** The column owns the part (9.8, S5b landed), so S5a as designed here
(the lodge's lent form taking the place's count) is withdrawn: the lodge's counted forms are
deleted instead, and a reach borrows the place under one of the engine's holds of it.

**Owed.** The twin reading 10.8 made S5's condition has not been taken for S5b (10.8).

Tests, each red without the hold it names: `the_finisher_runs_once_with_the_last_hold`
(`wz-capi-port`); `the_place_is_let_go_of_once_by_the_last_of_concurrent_releases`,
`a_gets_end_after_its_columns_row_went_reaches_a_standing_place` and
`a_jobs_run_after_its_columns_row_went_reaches_a_standing_place` (`wz-capi-core`);
`a_gets_end_after_its_row_went_reaches_a_standing_place` and
`a_jobs_run_after_a_teardown_it_does_not_wait_for_reaches_a_standing_place` (`wz-capi-coop`);
`a_background_subscriber_is_freed_once_with_its_engine` (`wz-ext-pubsub`).

### 10.4 U4: the rest by part

Each row is read again on main's explain after the steps before it; none is promised before it is
read by line.

| step | body now | what is in it | change | twin (est.) |
|---|---|---|---|---:|
| U4a | `Block::publish` 2,353 | `publish_sample` inlined with the room check, the stamps, the options' fold and the cache's keep | after B8a the keep is one out-of-line call into the ring's writer, and the stamps are the put's own (the plain put's `with_timestamp`/`with_source_info`) | -400 to -800 |
| U4b | `answer_cache` 3,404, `param_value` 603, `selector_u32` 429 | three walks of the selector for `_sn`, `_max` and `_time`, two walks of the records | the three parameters read in one walk of the selector, as zenoh-pico's `_z_query_params_next` loop; the count and the replies over B8b's one walk | -300 to -700 |
| U4c | `ze_declare_advanced_publisher` 3,889 | the door's validation and place, `Block::begin` and `declare_rest` inlined (the `@adv` key checked at the widest id and written again with the publisher's, the cache's rows, the token, the beacon's publisher, its `Arc<Sequenced>` and its job) | one out-of-line declaration over the options; the beacon's job holds a keep of the publisher's place (the `answer_cache` pattern) in place of an `Arc` and its `Weak` | -800 to -1,500 |
| U4d | `declare_subscriber_state` 4,140, `drop_advanced_subscriber` 1,077 | the place, the closure's count, the lent core and its hold, the miss registry, the host's `declare_in` | re-read on S5b's body (the place, the core's one hold, the column's attach, the miss registry, the host's `declare_in`; the part's counts in the lodge and in pico are gone): what is left over zenoh-pico's 3,195 is the declaration's own sequence | -500 to -1,200 |
| U4e | `State::admit` 2,269 and the walks of 10.1 (about 4,800) | the held records found by walks of the ring (`find`, `first`) inlined at each arm | one out-of-line search of an owner's next held record, which the sequenced and timestamped arms share | -400 to -900 |
| U4g | the declarer's four entries (`PlainEntities` as `Declarer`, 642 + 501, and `prefixed_subscription` 805) | one method per entity, each building its own request | one entry with the entity's role and order as data (`Declarer::entity`, `EntityRole`), as the engine declares every kind by one entry since the entity machine's E5 | -300 to -700 |
| U4f | `on_late_publisher` 1,477, `on_heartbeat` 959 | the `@adv` key parsed and the get issued inline in each | one body that turns a publisher's key into a get, shared by both callbacks | -300 to -700 |

**Read on main at `a4655f3c3d`** (after S5b, U4d at `aea7831804`): the change U4a, U4c, U4e and U4f
name is already the code, written by the steps since the dump this table read, so none of them has a
commit of its own. U4a: the cache's keep is the ring's one out-of-line writer
(`crates/wz-ext-pubsub/src/advanced_cache/ring.rs` @ `// Out of line: the cache's put and the subscriber's hold-back keep through this one body.`),
and the put keeps the stamps its options went out with (`crates/wz-ext-pubsub/src/advanced_publisher.rs`
@ `keep.keep(body, opts.source_info.as_ref(), timestamp);`). U4c: one out-of-line declaration
(`crates/wz-capi-pico/src/advanced.rs` @ `// Out of line: one sequence over the options, apart from the door's checks of its arguments.`),
the beacon's job holding a keep of the publisher's place (`crates/wz-capi-pico/src/advanced_block.rs`
@ `crate::object_slot::keep_entity::<AdvPubState, AdvPubKept>(place).into_place();`). U4e: one search
of a chain's held record for both orders (`crates/wz-ext-pubsub/src/advanced_subscriber/state.rs` @
`self.ring.as_ref()?.chain_find(chain, order, key)`). U4f: both callbacks walk the machine, and one
reader of the `@adv` key serves the heartbeat and the late publisher
(`crates/wz-ext-pubsub/src/advanced_subscriber/host.rs` @ `parse_heartbeat_source(token.keyexpr)`).
What each of those bodies weighs now is the explain's to read at this tip; B8c is the step left.

### 10.5 What this section reaches, and the gap

Sum of the ranges: B8 -300 to -900, U4 -2,700 to -5,800: about -3,000 to -6,700 on the twin,
against the plan's -20,450 for D and U4, with S5 landed as S5b and its reading owed (10.8). The plan priced D as removing the
held-back samples' and the cache's record form (about 6,000 and 6,700 over zenoh-pico's sorted maps
and heap ring, `twin-doors.md` 7.5); the owner's ruling keeps the ring as the form both share, and
10.2 reads why the no-heap form keeps two spans, so that part of the estimate does not move. S5
landed as S5b without the delivery turn 10.3 designed.
The rest of the step's excess stands as 5.2 and 9.4 wrote it.

The client links no advanced body; every step here is expected to leave
`pico-client-coop-nostd` unchanged.

### 10.6 Order and the files each step touches

B8a, B8b (`wz-ext-pubsub`: `advanced_cache.rs`, `advanced_cache/ring.rs`,
`advanced_subscriber/state.rs`, `advanced_publisher.rs`; `wz-capi-pico/src/advanced_block.rs`) and
U4b (the same files) are on main, and S5 landed as S5b (9.8: `wz-capi-port/src/column.rs`, each
engine's column, `wz-ext-pubsub/src/advanced_subscriber/host.rs`, `wz-capi-pico/src/advanced.rs`).
U4d is `aea7831804`, and U4a, U4c, U4e and U4f are the code already (10.4). Left: B8c
(`wz-runtime-tokio`, `wz-zenoh`, `wz-capi-c` as well). Every code step is written on main.

### 10.7 Landed in this batch

| commit | step | measurement point |
|---|---|---|
| `b3dd14cc47` | this section | (docs) |
| `fc7f9d1c47` | B8a: one out-of-line `RecordRing::keep` with the room as data; `place` keeps through it | yes: expected `pico-api-coop-nostd` -300 to -700 B, client 0 |
| `c8d544db1e` | U4b's parameters: `selector_params::each_param`, the cache's three parameters read in one walk | yes: expected -200 to -500 B (`param_value`'s three calls) |
| `5e52ce7bc7` | the integration branch's tip `8db9b04200` merged under the lane | (merge) |
| `25cbae9808` | U4g: the subscriber's four entities declared by one entry (`Declarer::entity`, `EntityRole`) | yes: expected -300 to -700 B, client 0 |

Steps not written in this batch: S5a, withdrawn (10.3); S5 landed as S5b on main. U4d is
`aea7831804`; U4a, U4c, U4e and U4f are the code already (10.4); B8c is left (10.6).

### 10.8 Rulings on this section (main, 2026-11-30)

- **S5 keeps P11**: no callback is called under the session's lock. S5 is written as the delivery
  turn per subscriber row of 10.3, on U1 S1's `RecordHand`, once S1 lands (U1's K1c to S3 are
  another lane's), and it is kept only if the twin measures it at or below zero net, the
  subscriber's own lock it deletes counted in. Until then the machine keeps its one lock.
- **B8**: two spans over one record form, as 10.2 reads it, is accepted.
- The integration head this lane merged (`8db9b04200`) is an interim one; the lane merges the
  final tip when it is given.
- **Status on main** (`a4655f3c3d`): S5 landed as S5b (9.8, 10.3) without U1's `RecordHand`; the
  machine's lock is gone and P11 holds. The first ruling's condition is owed: the twin at
  `b6779250c5` against `506a251f1d` (`c8000d1242`'s parent; the line between is the lane's first
  parent with no merge, carrying the ring's span `5674c7e2cd` and the other lanes' compile fixes
  picked into it), read by `python3 scripts/lib/size_ledger_gate.py --explain pico-api-coop-nostd`,
  net at or below zero; `pico-client-coop-nostd` unchanged; and the receive Ir of
  `scripts/pico-compare.sh subprofile`, arm W, read by `scripts/host-bench/op_stages.py received`,
  not above its last reading. The lane's work is on main, so the integration head is closed.
