# One received Push against zenoh-pico

Status: in progress, 2026-12-21.

One received Push, from the socket to the callback. Kind: structural replacement `rx-per-message`, step 0 (this note; no code); its steps are RX-1 (step 1),
RX-4 (step 2), RX-5'a (step 3), RX-5'b (step 4), RX-3, RX-5 and RX-6, RX-2 withdrawn (section 4.2). Lane: `decl` (worktree
`decl-lost-w`). Register row: `deploy/size-steps/register/rx-per-message.toml`.

The multi-threaded pico C library loses most of its CPU per message on the receive side. This note
reads one received Push line by line in zenoh-pico and in wz, in the library's default form, marks
each piece of work only wz does, and names the bodies each step deletes and the step count each case
reaches. No count of instructions is claimed here: every figure is marked R (read off the code) or
E (estimated), and the per-function Ir reading that judges the steps comes from the measurement
lane and is written into each step's register row as it lands.

The note covers the work of one message. What a pass costs whatever it carries (the walk of the
faces, the wait, the session's dues, the clock read at each body, the transport table's crossings)
is `docs/design/pass-cost.md`'s (PC-1 to PC-5) and `docs/design/one-drive.md`'s; section 3 names
where a stage of this path is theirs, and no step here touches those bodies.

Lines are of `4c195d9b66` for wz; zenoh-pico is cited by an anchor in its file at the pinned
version (1.10.2).

## 1. The form

The library is `wz-capi-pico` with its default features (`os-host`, `link-udp`, `link-tcp`,
`peer`, `multicast-transport`, `scout`, `query`, `queryable`, `liveliness`,
`liveliness-get`, `multi-thread`, `lease-expiry-close`, `tables-on-use`). Only the bodies that
form compiles are read. What `crates/wz-capi-coop/build.rs` makes of it on a 64-bit host:

| cfg | in this form | why (build.rs) |
|---|---|---|
| `wz_one_lock` | off | `threads && !face_locks()`, and a host has the face's locks |
| `wz_one_face_read` | off | the build takes faces (`listen`, `group`): `pump` is the multi-row form, direct.rs:10198 |
| `wz_leaders`, `wz_pushes_apart`, `wz_push_runs` | off | no `concurrent-reads`, `read-team`, `push-runs` |
| `wz_plans` (send plans) | on | `threads && !one_lock && !send_lock` |
| `wz_owes_answers` | off | `in_place` is on |
| `wz_links_lent` | off | `tables-on-use` takes the `OnUse` link supply (build.rs:857) |
| `wz_hands_samples`, `wz_face_set_lends`, `wz_on_use`, `told_at_once` | on | `push`, `group`, `tables-on-use` |
| `stamp-received`, `link-peer`, `link-dispatch`, `sample-verdict`, `advanced` | off | not features of the form |

The tables keep delivery plans in this form: `OnUse` names `PlanPresence = KeyPlans`
(`crates/wz-session-core/src/bounded.rs:1401`), so a key the sender declared by its id carries the
plan of the rows it reaches (section 3, W9).

The measurement's twin, the multi-threaded profile `host-peer-ext-admin`, adds `session-step`, `config-drive`,
`link-tasks`, `link-dispatch`, `task-attributes`, `task-deadlines`, `push-runs` and
`concurrent-reads` to these. Its line reading shows `engine/push/repeats.rs` inlined in
`DirectSink::walk_lent`: there every Push of a key after the first on its link is handed as a
repeat of the one its read kept (`Session::hand_stretch`), and the record pull, the report and the
sink's arms (W8 to W10) read the first alone. Section 4.4 is written for that path.

## 2. zenoh-pico's receive

One read task (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(`), run by the executor.
Every step is one call of the stage below it; the callback runs on the read task's thread. Each
stage cites the body it runs; the calls inside it are named.

| # | stage | body | locks | heap |
|---:|---|---|---|---|
| P1 | read the socket into the transport's buffer | client: `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static bool _z_unicast_client_read(` (`_z_link_socket_recv_zbuf`); peer: `_z_unicast_wait_peer_event`, then `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _zp_unicast_process_peer_event(` over the peers | peer: the transport's peer mutex around the walk of the peers, once a batch | none |
| P2 | walk the batch's transport messages | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(`: `_z_zbuf_view`, a loop of `_z_transport_message_decode` and `_z_unicast_handle_transport_message`, the read position moved once | none | none |
| P3 | the frame: SN, then each network message | `vendor/zenoh-pico/src/protocol/codec/transport.c` @ `z_result_t _z_frame_decode(` (its payload a view of the batch); `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_frame(`: the SN (`_z_sn_precedes`), then a loop of `_z_network_message_decode` and `_z_handle_network_message` | none | none |
| P4 | decode the Push | `vendor/zenoh-pico/src/protocol/codec/network.c` @ `z_result_t _z_push_decode(` (wire expression, extensions, body); `vendor/zenoh-pico/src/protocol/codec/message.c` @ `z_result_t _z_push_body_decode(` (the payload a view of the batch) | none | none |
| P5 | dispatch | `vendor/zenoh-pico/src/session/rx.c` @ `z_result_t _z_handle_network_message(`, its Push arm `_z_trigger_push`, then `vendor/zenoh-pico/include/zenoh-pico/session/subscription.h` @ `static inline z_result_t _z_trigger_subscriptions_put(` | none | none |
| P6 | resolve the key | `vendor/zenoh-pico/src/session/resource.c` @ `z_result_t _z_get_keyexpr_from_wireexpr(`: a declared id found by a linear search of the peer's resources (`_z_get_resource_by_id_inner`), its text concatenated (`_z_string_concat`) | the session mutex | one string |
| P7 | find the subscribers | `vendor/zenoh-pico/src/session/subscription.c` @ `static z_result_t _z_subscription_get_infos(`: a counted vector made by `__unsafe_z_get_subscriptions_rc_by_key`, filled by `vendor/zenoh-pico/src/session/subscription.c` @ `static z_result_t __unsafe_z_get_subscriptions_by_key(`: a walk of the subscription list matched by `_z_keyexpr_intersects`, each match's count raised. No cache (`Z_FEATURE_RX_CACHE` is 0 by default) | the session mutex | two vectors |
| P8 | call | `vendor/zenoh-pico/src/session/subscription.c` @ `z_result_t _z_trigger_subscriptions_impl(`: `_z_sample_steal_data`; one subscriber: `vendor/zenoh-pico/src/session/subscription.c` @ `sub_info->_callback(&sample, sub_info->_arg);`; several: `_z_sample_copy` for each but the last | none | several: a sample copy each |
| P9 | clear | the wire expression, the sample and the vector's counts, at the end of `_z_trigger_subscriptions_impl`; once a batch `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `z_result_t _z_unicast_update_rx_buffer(` | none | frees |

Per Push: eight stages (P2 to P9), two takes of the session's mutex, three allocations and their
frees, no table of faces: the transport holds its one peer. The C callback is called with
zenoh-pico's own sample; there is no marshal between them.

## 3. wz's receive, stage by stage

The read task is started by `zp_start_read_task` (`crates/wz-capi-pico/src/session.rs:7038`), its
thread running `ReaderBody::run` (`crates/wz-capi-coop/src/engine.rs:7442`), which sits in the
reader's seat and loops `Session::pump` (`crates/wz-capi-coop/src/engine/direct.rs:10200`). In the
tables below `dir` is `crates/wz-capi-coop/src/engine/direct.rs`, `sd`
`crates/wz-runtime-coop/src/session_drive.rs`, `drv` `crates/wz-session-core/src/drive.rs`, `dl`
`crates/wz-session-core/src/driver_loop.rs`.

wz-only work is tagged: [L] a lock, [C] a copy, [2] a second lookup of what was found, [T] a walk
of a table, [H] a hop (a layer that hands the call on), [K] a clock reading, [A] an atomic.

### 3.1 Per pass (not this note's: PC-1 to PC-5, one-drive)

| stage | wz bodies | wz-only work | owner |
|---|---|---|---|
| wait | `pump_wait` dir:10374: `seat_wait` dir:11412 (the faces' entries, the session's lock for its own entries, `face_entries` dir:12998), `wait_rows`, the clock again after the wait, `mark_found` dir:11047, `pass_reading` dir:11380 | [L] [K] [T] | PC-2, PC-3, PC-4, one-drive |
| walk the faces | `turn_rows` dir:10554, `walk_rows` dir:10639: every row, its read slot taken (`seat_slot` dir:11243) | [T] [L] | PC-4 |
| a row's turn | `row_turn` dir:12360: `step_due` :12454, `step_owed` :12469, `walk` dir:13248 (facts, `sweep_chains`), `walk_read` dir:13148; the dues read again after the step | [K] [H] | PC-3, PC-4 |
| end | `settle_pass`, `end_pass` dir:10859 | [K] | PC-4 |

### 3.2 Per lend of the link (one or more batches)

| # | stage | wz bodies | wz-only work | pico |
|---:|---|---|---|---|
| W1 | the face's walk | `FaceRead::walk_beside` `crates/wz-session-core/src/face_read/walk.rs:219`, `through_rx` :385, `walk_rx` :414, `run_rx` :428 | [H] x3 | P1 |
| W2 | the record's take | `RowRx::take_held` dir:3708, `LinkRx::stepped` dir:3594, `take_input_now` sd:4754, `take_or_lose` sd:4940, `take_input` sd:4962 | [H] x4; the actions handle copied at each lend (`self.actions().clone()` sd:4974) and in `due_ms` (sd:4780): in this form a reference that counts nothing (`CoopActions`, `crates/wz-runtime-coop/src/session_runtime.rs:372`), one pointer copied | P1 |
| W3 | the socket's read and the frame's length | `StreamLink::lend` `crates/wz-runtime-coop/src/stream_link.rs:5125`, `receive` :3487: `try_borrow_mut` :3498, the asked state, the length, `f.call` :3544 | [A]-like: a `RefCell` borrow flag | P1 |

### 3.3 Per transport unit (one batch's frame)

| # | stage | wz bodies | wz-only work | pico |
|---:|---|---|---|---|
| W4 | the datagram into the session | `InputTurn::datagram` `crates/wz-session-core/src/unicast_transport.rs:203`, `dispatch_datagram` `crates/wz-session-core/src/unicast_rx.rs:571` (`router.ready()`), `dispatch_datagram_in` drv:1465, `account_datagram` drv:1524 (no statistics in this form), `dispatch_units` drv:1622, `walk_units` `crates/wz-session-core/src/unit_walk.rs:116` | [H] x5 | P2 |
| W5 | the unit's head | `dispatch_unit` drv:1665: `LinkStep::of(engine.get_current_state())` drv:1682 read for every unit; `read_unit` drv:2723 (`read_link_head`, `frame_head_in_place`) | [H] | P2 (`_z_transport_message_decode`) |
| W6 | the frame: SN, then its records | `frame_in_place` drv:2344, `admit_head_in_place` drv:1040 (the SN gate, as P3), `walk_records_in_place` drv:2535 (`LentWalk::new`, `on_event.walk_lent`), `walk_lent` dl:1846, `walk_lent_payload` dl:2657, `walk_lent_into` dl:2685, `walk_each_record` `crates/wz-session-core/src/network_message.rs:2194` | [H] x6 | P3 |
| W7 | the clock between units | `run_rx` walk.rs:488: `rx.time_now()` after each unit that leaves input | [K] | none |

### 3.4 Per Push

| # | stage | wz bodies | wz-only work | pico |
|---:|---|---|---|---|
| W8 | decode | `hand_records` `crates/wz-session-core/src/network_message/pull.rs:28` (`each.takes` asked :41), `lend_next` :108, `lend_view` :178, `hand_over` :220; `read_push` `crates/wz-session-core/src/network_message/push_read.rs:42` (the generated codec's view and the chain's admission); `report_lent_record` dl:2006, `lent_in_place` dl:2313 | [H] x5; the sink asked per record | P4 |
| W9 | to the session | `DirectSink::record` dir:2391, `record_under_hold` dir:2092, `hand_record` dir:1469, `on_record` dir:1589, `take_session` dir:1104 (`Session::live` engine.rs:17329, the session's lock, engine.rs:4458), `hand_lent_push_held` `crates/wz-capi-coop/src/engine/push/receive.rs:116` | [H] x4; [L] one take (pico takes two, P6 and P7) | P5 |
| W10 | resolve the key | `lend_push` `crates/wz-capi-coop/src/engine/registry.rs:2807`: `plans_turn_due` (session_tables.rs:4992), `face_set` registry.rs:2334 (a lookup of the face, through `&mut dyn FaceSets`); `lend_in_place_apart` `crates/wz-session-core/src/pubsub/in_place.rs:386` and :534, `lend_sample_apart` :722: `resolve_viewed_parts_planned` `crates/wz-session-core/src/wireexpr_resolve.rs:1627` finds the declared row and copies its text into the `KeyexprRow` (:1641), `read_plan` in_place.rs:750, `sample_of` :263 | [H] x3; [C] the key's text (pico allocates and concatenates it, P6: both copy) | P6 |
| W11 | the face's class and link | `hand_sample_held` receive.rs:223: `peer_class` receive.rs:262 (:511) and `peer_link` :263 (:517), each a lookup of the face `lend_push` found | [2] x2 (dynamic calls) | none: the transport holds its peer |
| W12 | find the subscribers | `PinnedFanOut::of_peer` `crates/wz-session-core/src/session_tables.rs:9522`; `pin_and_call` `crates/wz-capi-coop/src/engine/pinned.rs:207`, `PinnedSubscribers::new` :217, `pin_walk` :231, `SessionTables::pin` session_tables.rs:7986: `reach_rows` :8024, `fan_admitted` :8045 (the key gate), `walk_rows` :8062 and `planned` :8080 (the plan read again), the cursor over the table's entities with a bit test for each, `begin` per row reached | [T] over every entity row; [A] one per row begun; [H] x3 | P7 (walk and match the list, a count each) |
| W13 | let go of the session | `drop(held)` pinned.rs:223 (the guard's let-go compares the verdicts' inputs, pass-cost.md section 1) | [L] the let-go's checks | P7's unlock |
| W14 | call | `call_pinned` pinned.rs:288, `deliveries.hand` :372 (`crates/wz-capi-coop/src/engine/deliveries.rs:451`, `deliver` :458: the thread's word, the standing owner, its unpark), `calls.take`, `call.row()`, `entity.callback()`, `hand_subscriber` pinned.rs:489, `SubscriberRow::hand` engine.rs:9021, `PicoSample::hand` `crates/wz-capi-pico/src/callbacks.rs:131`, `marshal_sample` `crates/wz-capi-pico/src/pubsub.rs:1158` (`SampleMarshal::lent` :1165, its cell, `InCallback::call` :1169) | [H] x7; [A] the delivery's entry and exit; the marshal | P8 |
| W15 | end | `finish` engine.rs (each call's end, [A]), `entity_call_ended` engine.rs:19068 | [A] one per row | P9 (the counts dropped) |

### 3.5 What the comparison shows

- wz does no allocation on this path and takes the session's lock once per Push against
  zenoh-pico's two takes and three allocations (R). The loss is not in a lock or the heap.
- wz pays hops: from the link's lend to the codec about 18 bodies in W1 to W6 against zenoh-pico's
  four (P1 to P3), and from the record to the C callback about 25 in W8 to W14 against six (P4 to
  P8) (R: bodies on the path; which of them are out-of-line calls is the measurement's to say).
- wz pays per Push two second lookups of the face it found (W11), a walk of every entity row of
  the table with the plan read again (W12), the delivery's entry (W14) and a marshal of the sample
  into the C form (W14), which zenoh-pico does not: its callback reads the sample it built.
- Per lend and per unit, wz borrows the link's buffer through a flag (W3), reads the link's state
  (W5) and the clock (W7).

## 4. The steps

Each step deletes bodies or work and adds no type, trait or wrapper; each lands with its tests
green and is measured by the measurement lane, its figure written in its register row. The order is
the order of certainty: the first three are local and their deletion is plain; the last three are
read again on the measurement before their deletions are named exactly.

### 4.1 RX-1: one lookup of the face per Push

`lend_push` holds the face's set (registry.rs:2825) and returns the sample; `hand_sample_held`
looks the face up twice more for its class and its link (receive.rs:262, :263). The class and the
link are read off the set `lend_push` holds and returned with the sample, as a pair of the values
the two lookups return.

Deletes: `peer_class` (receive.rs:511) and `peer_link` (receive.rs:517) and their two lookups; the
projected Push (`hand_projected_push_held`, receive.rs:190) reads the two off the set its
`project_push` (registry.rs:2964) looks up, so `hand_sample_held` takes them from its caller on
both paths.

Case target: W11 gone (0 lookups beside `lend_push`'s).

### 4.2 RX-2: withdrawn

The four `self.actions().clone()` of `session_drive.rs` (sd:4745, :4780, :4905, :4974) were read
as a counted handle raised and dropped at each lend. In this form the handle is `CoopActions`
(`crates/wz-runtime-coop/src/session_runtime.rs:372`), a reference that counts nothing, whose
clone copies one pointer (:405); only the `session-slot` form's handle counts. The actions lie in
the engine the call borrows mutably beside them, so the copy is what lets both be passed; there is
nothing to delete.

### 4.3 RX-3: the clock once per lend, not per unit

`run_rx` reads the clock after each unit that leaves input (walk.rs:488). The walk's own reading
(`now_ms`, walk.rs:483) is the one reading; a due that comes between two units of the same lend is served
by the turn after it, as zenoh-pico's lease task serves its own. This is PC-3's rule applied to the
units; it lands as part of PC-3 where PC-3 reaches `run_rx` first.

Deletes: the per-unit `time_now` of `run_rx` (walk.rs:487 to :496).

### 4.4 RX-4: a frame's run asks for no stretch past the frame's end

The reading (twin, one Push a frame, per message): `DirectSink::walk_lent` spends 491 Ir of its
own, 67 of them on `RepeatedPush::on_frame` (repeated_push.rs:123), which is eight calls of it.
`hand_repeats` (repeats.rs:340) asks `hand_stretch` again after the stretch that handed the
frame's last record, on no bytes; that call reads the run's cut count, the closed word, the face's
join count and the rows' count before `find` asks each of the four Pushes kept and finds none.
zenoh-pico's frame reads records while its payload has bytes
(`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `while (_z_zbuf_len(msg->_payload) > 0) {`).
The step ends the loop at the frame's end.

Deletes: the stretch asked of each frame past its last record, with its four atomic loads, its
look into the face table and its four `on_frame`.

The layers this section first named (`InputTurn::datagram` to `walk_lent_into`) are inlined in
the twin, so folding them deletes no instruction; what `take_input`'s closure spends (195 Ir over
65 lines, none above 10) is the frame head, the SN gate and the walk of the units, zenoh-pico's P2
and P3 as well.

### 4.5 RX-5: the sink takes the Push in one body

W8 to W10 hand a Push through the record pull (`takes`, `lend_next`, `lend_view`, `hand_over`),
the report (`report_lent_record`, `lent_in_place`) and four arms of the sink (`record`,
`record_under_hold`, `hand_record`, `on_record`) before the session is taken. The step makes the
sink's arm for a Push the body that takes the session and calls `hand_lent_push_held`, the others
folded into it. In the twin these bodies read a key's first Push on its link alone (section 1):
the step is for the forms without `push-runs`.

Deletes: named on the measurement of such a form.

### 4.5' RX-5': the hand-out of a repeat against zenoh-pico's `_z_trigger_push`

zenoh-pico makes the sample once and calls each subscription's callback with its address
(`vendor/zenoh-pico/src/session/subscription.c` @ `_z_trigger_subscriptions_impl`), with no mark
of the calling thread; the match's count is raised and dropped around the calls. The twin's reading
of what `DirectSink::walk_lent` spends on one repeat besides the callback itself, by size:

| what | Ir per message | where |
|---|---|---|
| the C sample: the marshal (`SampleMarshal::viewing`, out of line), its cell (`write_cell`), the stretch's closure | about 85 | `marshal_samples`, pubsub.rs:1180; its closure 59 of its own |
| the call begun and ended on the row, once a frame | about 60 | `begin_repeat` 53, `Counter::finish` (row_callback.rs:162) |
| the sample written from the one kept | 40 | repeated_push.rs:134 |
| the mark of the thread inside a callback, which nothing read without `supervision` | 33 | `InCallback::run_thin`, ffi.rs |
| the delivery's own mark (`Deliveries::within`): the let-go a callback defers waits on it | about 20 | deliveries.rs:465, :855 |

Steps, the deletable first:

- RX-5'a: the thread is marked around a callback only where `supervision` is built, the mark's
  one asker (a hook replaced from inside a callback is refused); `zext_interface_run_in_callback`
  marks as the callbacks do. Deletes, in every build without `supervision`, the mark's two forms
  (`thread_set_depth`, `one_thread_depth`), `run_thin` and its thin body (`CallbackBody`), and
  per callback a read of the thread's word, a compare-and-swap and a store. Since 2026-12-31 no
  build has the mark: the supervisor's callback may be replaced from inside its own call
  (`wz_node_time::program_closure`), so the last asker went, and the builds with `supervision` lost
  the same.
- RX-5'b: the Push kept keeps what a plain Put says beside its key and payload (its reliability,
  QoS and the build's flags of it), not a whole sample: the sample of a repeat is written once from
  those, as a sample made anew is, and each kept Push holds a sample's room less. Deletes the kept
  sample (`RepeatedPush::sample`'s field) and `standing`, which wrote it.
- RX-5'c: withdrawn on the line reading below.

#### RX-5'c read against zenoh-pico's hand-out

zenoh-pico in its default form (no `Z_FEATURE_RX_CACHE`), one subscriber matched:

| where | what | atomic read-modify-writes |
|---|---|---|
| `vendor/zenoh-pico/src/session/subscription.c` @ `_Z_CLEAN_RETURN_IF_ERR(_z_session_mutex_lock_if_open(zn), _z_keyexpr_clear(&out->ke));` | the session's mutex taken for the look-up alone | 1 |
| `vendor/zenoh-pico/src/session/subscription.c` @ `*sub_infos = _z_subscription_rc_svec_rc_new_undefined();` | a counted vector made for this message | 0, one allocation |
| `vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_rc_t sub_clone = _z_subscription_rc_clone(sub);` | each matched subscription held by its count | 1 a subscriber |
| `vendor/zenoh-pico/src/session/subscription.c` @ `_z_session_mutex_unlock(zn);` | the mutex let go before any callback | 1 |
| `vendor/zenoh-pico/src/session/subscription.c` @ `sub_info->_callback(&sample, sub_info->_arg);` | each callback called with no lock, its subscription held | 0 |
| `vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_cache_data_clear(&sub_infos);` | each subscription's count and the vector's let go | 1 a subscriber, 1 |
| `vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_rc_drop(sub);` | an undeclaration takes the subscription off the list under the mutex and drops its own count; a callback running holds the last | 1 |

wz's repeat, per frame of Pushes on one row:

| where | what | atomic read-modify-writes |
|---|---|---|
| `crates/wz-capi-coop/src/engine/push/repeats.rs` @ `let reading = self.rows_moved.read();` | the read counted in, so no row told gone after it is let go before it leaves | 1 |
| `crates/wz-capi-coop/src/engine/push/repeats.rs` @ `let call = unsafe { row.as_ref() }.begin();` | the row's call counted on its latch | 1 |
| `crates/wz-capi-coop/src/engine/push/repeats.rs` @ `drop(reading);` | the read counted out | 1 |
| `PushRun::end`, `finish` | the call counted out; the last of a retired row lets it go | 1 |
| `crates/wz-session-core/src/session_tables.rs` @ `self.published.withdrawn(handle.place());` | an undeclaration moves the count and waits for the reads counted in, then retires the latch; a call running keeps the row | 0 |

The two keep one meaning: a callback runs on a subscriber that cannot go before it returns, and
nothing of the session is held while it runs. zenoh-pico keeps it by the subscription's count,
taken under the mutex; wz by the row's latch, begun inside the reads' count. They match pair for
pair, the mutex's two against the reads' count in and out, the subscription's count against the
latch, and wz does it once a frame where zenoh-pico does it, with an allocation, once a message.
The reads' count cannot go: a declaration writes a whole row into a let-go slot with no atomic
write (`crates/wz-session-core/src/session_tables.rs` @ `let (handle, row) = vacant.insert(SubscriberRow {`),
so a latch begun before the count is read could meet that write. A call held across the frames of
a lend saves nothing where a lend carries one frame, the measured case, and holds an undeclaration
for as long as no Push comes. Of the about 85 counted to the marshal in the table above, the
closure that walks the stretch is 59; the marshal's own work, `viewing` and `write_cell`, is
about 30, against zenoh-pico's `_z_sample_steal_data` and the C sample it is read through.
RX-5'c deletes nothing that zenoh-pico does not do as well, so it is withdrawn.

The twin's hand-out of a Push is level: `DirectSink::walk_lent` 925 inclusive a message against
`_z_trigger_subscriptions_impl` with its key look-up 918. The receive cell (6,393 against 3,669)
is lost outside the hand-out, in the steps that drive it, which are the drive lane's.

The marshal and its cell stay (section 6); the delivery's mark stays, as the let-go a callback
defers is run at its end.

### 4.6 RX-6: the pin walks the rows the plan names

The pin's cursor visits every entity row of the table and tests each against the plan's bits
(session_tables.rs:7998 to :8016), after reading the plan the lend already read (`walk_rows` and
`planned` again, :8062, :8080). With a plan read, the walk visits the set bits alone and the plan
is read once per Push. Subscribers of other kinds and rows the key does not reach are not visited.

Deletes: the second reading of the plan per Push, the visit and test of each row the plan does not
name.

## 5. Cases and targets

Stages counted as in section 2 (zenoh-pico) and as the stage bodies section 3 lists (wz); "after"
is after RX-1 to RX-6. Ir per case is the measurement's, not this note's.

| case | zenoh-pico | wz now | wz after |
|---|---|---|---|
| one Push, a key declared by its id, one subscriber, one Push a batch | 8 stages, 2 locks, 3 allocations | 15 stages (W1 to W15), 1 lock, 0 allocations, 2 extra face lookups, a walk of every row | 13 stages: W1 to W6 as two bodies (lend, unit), W8 to W10 as one, no W11, W12 over the named rows |
| a literal key (id 0 and a suffix) | P6 concatenates and allocates | no copy: the key is the frame's (`KeyAt::Frame`, wireexpr_resolve.rs:1606); no plan, every row matched | as now; RX-1, RX-4, RX-5 apply |
| three subscribers of the key | two `_z_sample_copy` | no copy: the one lent sample is handed to each; one call's begin and end each | as now; RX-6 visits three rows |
| a batch of N Pushes | P2 to P3 once, P4 to P9 N times | W1 to W7 once a lend (W7 once per unit), W8 to W15 N times | the clock once a lend (RX-3) |

The goal is a Push in as many stages as zenoh-pico's P2 to P9, each one body: the lend and the unit
(P1 to P3), the decode (P4), the session's take and the key (P5, P6), the pin (P7), the call (P8)
and its end (P9).

## 6. What stays, and why

- The session's one lock per Push: zenoh-pico takes two; wz's guard is what the tables' safety
  rests on.
- The key copy into `KeyexprRow`: the callbacks run after the session is let go, and the key must
  not borrow the tables; zenoh-pico copies too (P6).
- The begin and end of each call (W12, W15): what lets a callback undeclare its own row while it
  runs; zenoh-pico's counted vector pays the same per match.
- The SN gate (W6): zenoh-pico's P3 is the same work.
- The marshal into the C sample (W14): the C ABI's sample is not the engine's; a step that writes
  the engine's sample in the C form is a change of the ABI's layout and is not part of this
  replacement.

## 7. Order and the other lanes

- pass-cost (PC-1 to PC-5) and one-drive own section 3.1; RX-3 is PC-3's rule and lands with it.
- RX-1 is local (receive.rs, registry.rs) and lands first; RX-6 next (session_tables.rs, the pin);
  RX-4 (named on the twin's lines, 4.4) next; RX-5 after a form without `push-runs` is measured.
- Every step is measured on the multi-threaded library's receive and its bytes recorded; a step that
  moves no image's bytes up is judged on the measurement alone.

## 8. Risks

- RX-5 folds bodies other forms reach (a group's walk, the client form, the one-face read);
  each fold keeps one body for every form, or it is not made.
- RX-6 changes the order the pin visits rows only where the plan names them: the table's order is
  kept, as the bits are read in place order.
- RX-6 walks the rows the plan names in place of the walk of every row, and keeps no second path
  beside it: a route kept beside the walk grew every image and was withdrawn
  (`deploy/size-steps/register/rx-route.toml`).
