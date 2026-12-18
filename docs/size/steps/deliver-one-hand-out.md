# DELIVER: a received sample handed to the subscribers

Status: read, 2026-12-18, lane rx-deliver-1218 (lane RXD, its DELIVER part). Read from the explain
line report of main `40e52bfc6e` that the coordinating session ran for `pico-api-coop-nostd`,
`pico-client-coop-nostd` and `pico-peer-coop` (`size_ledger_gate.py --explain --lines '.'`,
zenoh-pico pin `6a881c21dad1`), and from the sources at that commit. No file this note reads
(`engine/pinned.rs`, `engine/deliveries.rs`, `engine/push/receive.rs`, `pubsub/in_place.rs`,
`row_callback.rs`, `reply_hold.rs`, `session_tables.rs`, `network_message.rs`) changed on main
between `40e52bfc6e` and `03f0d6056a`, so every figure is as of `40e52bfc6e` and stands for that
main. Nothing of this note was measured by an experiment; every figure not read off the report is
an estimate and says so. Bytes are whole bodies on the api case unless a line says otherwise.

The job is DELIVER of the sessions map (`docs/size/steps/sessions-map.md` section 4.2): a Push
read off a link, its sample laid out, the subscribers its key reaches found, and each called with
no lock held. Section 3 finds no structural replacement in it: most of what the sessions area reads
as DELIVER's excess is zenoh-pico's same work lying in other areas, and work of other jobs that the
one hand-out carries. What stands is about 1,500 B across areas, in four pieces (section 3.3), and
one diet (section 4).

## 1. zenoh-pico: the same job

The path of a Push to its subscribers' callbacks, 6,584 B on the api case in three areas:

| function (file @ function) | B | area | what it does |
|---|---:|---|---|
| `src/session/subscription.c` @ `_z_trigger_subscriptions_impl` | 1,356 | sessions | the key resolved, the reached subscriptions taken as one reference-counted list under the session mutex (`_z_subscription_get_infos` and `__unsafe_z_get_subscriptions_by_key` inlined), the list walked with the mutex let go of |
| `src/net/sample.c` @ `_z_sample_steal_data` | 328 | sessions | the decoded body moved into one sample |
| `src/net/sample.c` @ `_z_sample_copy`, `_z_sample_copy_data` | 591 | sessions | a copy for every subscriber but the last |
| `src/net/sample.c` @ `_z_sample_clear` | 214 | sessions | |
| `src/session/push.c` @ `_z_trigger_push` | 167 | sessions | a put or a delete to the trigger |
| the list's and the cache entry's drops and copies (`_z_subscription_rc_elem_clear` twice, `_z_subscription_rc_elem_copy`, `_z_subscription_cache_data_clear`) | 323 | sessions | |
| `z_closure_sample_call`, `_z_encoding_copy`, `_z_bytes_copy` | 101 | sessions | |
| `_z_lru_cache_insert`, `_get`, `_clear`, `_init`, `_delete` | 1,542 | language | the reached list kept per key (`Z_FEATURE_RX_CACHE`), shared with the queryables' cache |
| the Push decoded: `_z_push_decode`, `_z_push_decode_ext_cb`, `_z_push_body_decode`, `_z_push_body_decode_extensions`, `_z_put_decode`, `_z_del_decode`, `_z_source_info_decode`, `_z_timestamp_decode`, `_z_encoding_decode`, `_z_payload_decode_na`, `_z_push_body_steal` and the three clears | 1,962 | codec | |

The list is taken once under the mutex
(`vendor/zenoh-pico/src/session/subscription.c` @ `static z_result_t _z_subscription_get_infos(`),
from the cache where the key was seen
(`cache_entry = _z_subscription_lru_cache_get(&zn->_subscription_cache, out);`), and walked once
after it, one sample for all but the last subscriber, which a copy serves
(`ret = _z_sample_copy(&sample_copy, &sample);`). A subscription undeclared meanwhile stays alive
by the list's reference until the walk ends; its undeclaration waits for its callbacks by a sync
group (`vendor/zenoh-pico/src/net/primitives.c` @
`_z_sync_group_wait(&sub->_callback_drop_sync_group)`, 1,164 B of `_z_sync_group_*` in the
language area, shared with the queryables), which the table above does not count on either side.
A liveliness subscription is triggered by the same body, its kind given as a value. Queries,
replies and history are handed out by bodies of their own (`_z_trigger_queryables`,
`_z_trigger_query_reply_partial`, `_z_liveliness_subscription_trigger_history`).

## 2. wz: every body of the job

12 bodies, 10,297 B on the api case; on the client case 7 bodies, 4,733 B (the hand-out is one
closure of 875 B there: no threads, no gets, no tokens).

| body | api B | client B |
|---|---:|---:|
| `engine::Session::call_pinned` (the one hand-out) | 3,659 | 176 + 875 (`OneThreadDeliveries::hand`'s closure) |
| `engine::Session::hand_lent_push_held` | 2,610 | 1,520 |
| `engine::Session::pin_walk` | 1,617 | 380 |
| `network_message::read_push` | 1,152 | 1,171 |
| `PinReach::reaches` | 514 | 499 |
| `Deliveries::pay_owed`, `leave`, `enter`, `is_beside`, `tell_let_go`, `delivers_here` | 603 | - |
| `engine::Session::pin_and_call` | 142 | 112 |

By the work each line does, read from the source function its line table names:

| work | lines (file @ function) | api B |
|---|---|---:|
| the record read and its sample laid out | `read_push`; in `hand_lent_push_held`: `pubsub/in_place.rs` (`sample_of`, `lent_body`, `lend_sample_apart`, `count_in`), `ext_view.rs` (`last_of_each_in`, `plain_zbuf`, `header`), `sample.rs` (`extract_source_info_in`, `zid_prefix`), `byte_cells.rs` @ `head_of`, `wireexpr_resolve.rs`, `network_message.rs` @ `body`, `driver_loop.rs` @ `effective_qos`, `push/receive.rs` | 3,438 |
| the rows reached and the room they are pinned in | `session_tables.rs` (`pin`, `resume_at`, `pattern_of`, `iter`, `subscriber`, `reaches`, `fan_reaches`, `hears`, `through`, `own_space`), `row_pool.rs` @ `next`, `slot_map.rs` @ `next`, `wz-keyexpr-match` @ `keyexpr_intersects`, `bounded.rs` (`put`, `take`, `room`) | 1,310 |
| the rows held across the calls: each row's call latch | `row_callback.rs` (`AtomicWord::update`, `finish`, `begin`, `load`) and the atomics they inline, in `pin_walk`, `call_pinned` and `reaches` | 510 |
| the rows held across the calls: the deliveries | `deliveries.rs` (`Deliveries::deliver`, `park`, `Entered::drop` inlined into `call_pinned`; the six bodies out of line) | 956 |
| the calls: the hand-out's own lines on the sample's path | `pinned.rs` @ `call_pinned` (its loop, the re-pin, 353 B of no line), `pin_walk`, `pin_and_call`, `hand_subscriber`, `pin_hold` | 1,255 |
| the calls: the sample handed across the ABI | `wz-capi-pico/src/pubsub.rs` @ `viewing`, `callbacks.rs` @ `hand`, `sink.rs` (`new`, `without_timestamp`) | 617 |
| a get's reply and end (the arms of `Walk::Reply` and `Walk::Ended`) | `reply_hold.rs` @ `record` (554) and its kin, `engine/get.rs`, `pinned.rs` lines 326 to 345 | 1,196 |
| a liveliness subscriber's history | `pinned.rs` @ `pin_history`, `liveliness_subscriber.rs` @ `next_known_token`, `registry.rs` @ `next_history_token`, the key copied into the walk | 554 |
| a peer token, a query, a verdict (their arms) | `engine.rs` @ `tell_token`, `pinned.rs` lines 404 to 437, `matching.rs` | 241 |
| other lines | `engine.rs`, `registry.rs`, `query.rs`, `key_arena.rs` and five more | 220 |

## 3. The structural cause

### 3.1 Where the sessions area puts the bytes

The sessions map reads DELIVER at 8,586 against 3,242 in the sessions area alone. The two sides do
not hold the same work there: zenoh-pico's reached-list cache (1,542, language) and its decode of
the Push (1,962, codec) lie in other areas, while wz reads the record where it lies, inside
`hand_lent_push_held` (2,286 B of its lines, sessions). Read across areas (section 3.3) the over
is under a third of the 5,344 the sessions area shows.

### 3.2 One hand-out carries the other jobs' arms

`call_pinned` is the one hand-out of every walk (`crates/wz-capi-coop/src/engine/pinned.rs` @
`fn call_pinned`): samples, peer tokens, a history's replay, queries, verdicts, a get's replies
and its end, each an arm of one match. `pin_walk` pins for every walk, a history's included. The
arms of other jobs hold 1,991 B of DELIVER's bodies: a get's 1,196 (GET's, `F5-8`'s subject,
which wants them in this hand-out), the history's 554 (LIVE's), a token's, a query's and a
verdict's 241. zenoh-pico keeps the same work in bodies of their own (section 1). Taking an arm out
of line moves its bytes and deletes none, so it is no step.

### 3.3 What stands, across areas

The sample's path alone, against zenoh-pico's of section 1:

| work | wz | zenoh-pico | over |
|---|---:|---:|---:|
| the record read and the sample laid out | 3,438 | 2,671 (decode 1,962, `_z_sample_steal_data` 328, `_z_sample_clear` 214, `_z_trigger_push` 167) | 767 |
| the rows reached | 1,310 | 2,318 (the list taken, 776 of `_z_trigger_subscriptions_impl`'s lines; the cache 1,542) | -1,008 |
| the rows held across the calls | 1,466 | 507 (the list's and the entries' drops and copies, the slices' clears) | 959 |
| the calls | 1,872 | 1,088 (the walk's own 396, the copies 591, the closure's call and two copies 101) | 784 |
| **sum** | **8,086** | **6,584** | **1,502** |

- **The rows reached** are fewer bytes than zenoh-pico's because the api image reads no plan of the
  rows a key reaches (no line of `crates/wz-session-core/src/session_tables/plans.rs` is in it):
  each sample is matched against every row's pattern (`PinReach::reaches` over
  `keyexpr_intersects_text_with`), where zenoh-pico finds the list in its cache. Without the cache
  the line reads 1,310 against 776, over by 534.
- **The rows held** are a call latch on each row (`crates/wz-session-core/src/row_callback.rs` @
  `struct Counter`: a call begun under the tables' lock, ended with none) and the deliveries
  (`crates/wz-capi-coop/src/engine/deliveries.rs`): what zenoh-pico does with a reference count
  on its heap and, for the undeclaration's wait, its sync group. The latch is the no-heap form of
  that count, one word in the row. The deliveries hold three behaviours zenoh-pico does not have
  (section 3.4).
- **The calls**: the hand-out's frame (353 B of lines with no source line, in a body of seven arms),
  its re-pin when the room is full (105: the loop's test of `whole` and the `pin_walk` after it), and
  the end of a call made in each arm (`unsafe { super::finish(call) }` in four arms, each inlining
  `Counter::finish` and its `try_update` loop: 346 B of `row_callback.rs` and atomic lines in
  `call_pinned`).
- **The record**: the Push's extensions walked by generic readers (`ext_view.rs` 231 B, the
  source info 135, the encoding's head 116), where zenoh-pico's decode reads them in one callback.
  Not read further here.

### 3.4 What the job does that zenoh-pico's does not

| behaviour | api B | zenoh-pico's contract | left out |
|---|---:|---|---|
| a callback that steps its session hands out nothing itself: the delivery it is inside of hands out what it queued, in order (`Deliveries::deliver`, `Entry::Inside`) | part of 956 | no: a nested read calls the callbacks again on the same stack | a callback's step would hand out inside the call it runs in, one frame of the hand-out deeper each time: kept |
| threads deliver beside each other with no lock: the owner's word, places beside it, a list in their frames (`Deliveries::enter`, `leave`, `is_beside`) | part of 956 | the mutex is let go of before the callbacks: any thread calls them | kept: what the read team needs |
| a row's let-go deferred to the last delivery's end and paid there (`pay_owed`, `tell_let_go`) | part of 956 | yes: the list's reference keeps the row until the walk ends | the counterpart of zenoh-pico's count, kept |
| a sample's verdict judged once for every subscriber (`sample-verdict`) | 0 | no | not built in the api image |
| a lost link's token retractions handed past the session's close (`past_close`) | part of the token arm | no | LIVE's |

## 4. The target

No replacement of the hand-out. The work that stands (section 3.3) is the no-heap form of
zenoh-pico's own; its shape is zenoh-pico's (one list taken under the lock, walked after it) with
the list kept in a room on the stack and a latch in each row in place of a counted list on the
heap. `OL-2d` (`docs/size/win-design/sessions-one-layer.md` section 4) names `pinned` and
`deliveries` among the engine's modules its relation deletes: read here, neither is a view of the
core's tables. `pinned` is the hand-out and `deliveries` the threads' hold; the core has no second
copy of either, so moving them into the core deletes none of DELIVER's bytes.

One diet, RXD-D1: a call ended once, after the arms. Each arm of `call_pinned` that ends its call
by `super::finish` (the sample's, the token's, the verdict's and the other kinds') lets the match
answer the call and ends it after the match, so `Counter::finish` is inlined once; the query's
arm, which ends its call by its own type, answers its end the same way. It deletes:

| body or lines | B (api) |
|---|---:|
| the copies of `Counter::finish` past the first in `call_pinned` | part of 346 (`row_callback.rs` and atomic lines in `call_pinned`) |

Estimate (not measured): 80 to 200 B on the api image, less on the client and peer images, whose
hand-out holds fewer arms. No behaviour changes.

## 5. Completion proof

Not measured. Rule (c) of the lane holds RXD-D1 until a single-form experiment of it is measured on
nostd and api. For the hand-out (section 4) the proof is the reading: the work that stands is
zenoh-pico's own, in the no-heap form, and the bytes the sessions area shows over it are other
areas' and other jobs' (sections 3.1 and 3.2).

## 6. Steps

- RXD-D1: a call ended once, after the arms (section 4); not started, an experiment first.
- `OL-2d`: its DELIVER part (`pinned`, `deliveries`) deletes nothing (section 4). Its estimate
  stands or falls on the other modules it names (`registry`, `reach`, `hold`, `column`,
  `ledger`, `filter_scope`), CONN's and DECL's, which this note does not read: handed to the
  coordinating session.
- `F5-8`: the get's arms stay in the one hand-out by its design; their 1,196 B are GET's.
- The history's walk (554, `pin_history` and `next_known_token`, one token a pin) is LIVE's.
- The rows reached with no plan on the zenoh-pico preset (section 3.3) is a question of speed, not
  of bytes: wz is under zenoh-pico there by the cache's 1,542.
