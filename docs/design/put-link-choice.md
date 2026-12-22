# A put's link chosen where it is known: at the link's settling and at the publisher's keep

Status: design, 2026-12-21, lane `link-pick-1221`, structural replacement `LC`. The cell is the
throughput and CPU a message of the shipped library's threaded form (`face-send-places`, one peer
face), read as the calling thread's instructions per put. Every number under "measured" is from the
paired callgrind run of the scoreboard of `34c7` (section 4.8); every target is an estimate until
its step's spike measures it.

## 1. What was measured

Calling thread, instructions per put, 8 B payload (64 B moves C and D by under 10):

| work | reference | wz | gap |
|---|---:|---:|---:|
| A the door and the payload | 174 | 397 | +223 |
| B the write filter | 14 | 105 | +91 |
| C the route and the link chosen | 598 | 1,101 | +503 |
| D the message encoded into the batch | 280 | 499 | +219 |
| E locks (two a put on both sides) | 250 | 22 | -228 |
| whole put | 1,341 | 2,137 | +796 |

This lane is C, and the layers of D between the leg and the batch (section 6). A is the door
lane's (`ONE-put`, `write_family`), B the filter's.

## 2. How zenoh-pico chooses the link of one put

The choice is made when the session opens: a session has one transport, and a peer's transport
holds its peers in one list. A put reads which kind it is and hands the list on; the list is walked
only when the batch is flushed, once for some 145 puts at this payload.

| line | what it does | instructions |
|---|---|---:|
| `vendor/zenoh-pico/src/net/primitives.c` @ `if (_z_locality_allows_remote(allowed_destination)) {` | whether the put goes to the transport | about 2 |
| `vendor/zenoh-pico/src/transport/common/tx.c` @ `z_result_t _z_send_n_msg(_z_session_t *zn, const _z_network_message_t *z_msg, z_reliability_t reliability,` | the transport's kind, one load (`switch`) | about 3 |
| `vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_send_n_msg(ztc, z_msg, reliability, cong_ctrl, NULL);` | a client sends on its one link | about 2 |
| `vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_peer_mutex_lock(ztc);` | a peer with any peer takes the peer lock and sends to the whole list | about 2 |
| | `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(` | the open frame joined or a new one begun | about 4 |
| `vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(` | each peer's socket written, at the flush | once a batch |

All of the choice is some 15 instructions and one load of the transport. The 598 the scoreboard
counts under C on the reference side is twelve functions with one of 417 (names withheld in the
shared copy): which of them is the choice and which the message's making is asked of the
coordinator (section 10), and the table above is completed from the per-line annotation.

## 3. How wz chooses it today, function by function

The way of a put whose filter's plan is kept (`Session::put_prepared`), every put of the gate's run
after the first. The counts are the calling thread's own instructions in each function, from an
annotation of that run line by line (861,440 puts); the column "by line" names the lines that carry
them and the step that takes each share, and "moves" says where each piece of the choice belongs.

| function | Ir | what the put does there | by line | moves |
|---|---:|---|---|---|
| `SessionLinkActions::dispatch_network_message_in` | 231 | the deferral flag; the conduit's band (`conduit_priority`, the QoS read); the payload class; the gate and the link's frame budget and number ring (`negotiated_tx_limits_for`); the reassembly bound; the deadline chosen among five forms; the lease bound of a message that may not be dropped; the barrier halves of a control message; how the conduit is taken; the answer matched | 39 the link's facts (`FrameEmit` built 24, `mask_from_res` 9, the limits word 5); 62 the message's ride (`TxDeadline` 19 and its two matches 4, the stage's matches 15, the Control test 6, the take 9, `from_flags` 4); 52 the push and its answer (the call 20, `route` 4, `NotTaken` and the probe 11, `match pushed` 17); 78 stays (frame 24, atomics 18, no line 26) | LC-1 the 39; LC-4 the 62; LC-5 the push's 52 but the call |
| `Session::walk_lent_legs` | 205 | every row up to the last held one walked (`PumpRows::walked_at`), each asked whether the take reached it (`reached_by`) and whether a blocking send waits on it (`BehindWaiters::drops`) | 70 the walk (`Take` 36, range, compare, index, bound 23, `reached_by` 11); 60 the leg's way (`face_leg` and its answer 20, `leg_place_of` called 13, `FaceTx` built 15, the frame 17); 8 `BehindWaiters::drops`; the rest no line | LC-2 the walk; LC-3 the leg's way |
| `Session::put_on_links` | 148 | the router form asked; whether the put drops (`drops_put`); the kept slot read under the puts' lock; the key named; the put's body built again from the kept facts (`prepared_body`); the reached set copied | 58 the body built again (`PutBody` 10, the kept reads 13, the by-arms 7, `drops` 4, the set 4, the groups test 3, key and QoS 9); 26 the pass made (`SendPass` 8, `LinkLeg` 8, its outcome 8); 64 stays (frame 26, the lock 4, the rest no line) | LC-4 the 58; LC-3 the 26 |
| `SessionLinkActions::put_by` | 143 | the form asked of the parts; whether the link rewrites keys; the QoS made; the stats class; the Push's writer; its size worked out; the stage; the message made; the room asked of the owner (`asked_pass`) | 50 the kept head's form (`PushWire` 8, the stage 12, metadata and key 15, the rewrite test 7, the sample's class 8); 11 the pass told its sender; 82 stays (frame 41, the dispatch call and its answer 20) | LC-4 the 50; LC-3 the 11 |
| `Session::legs_unheld` and its closure | 89 + 92 | a sender's name minted (`chain_sender`, an atomic add a put); the pass's closure; the first-pass questions that a first pass answers with no (`passes_over`, `kept_before`); the leg's fate noted | 89: the pass's questions (`room_wait` 22, the set 12, deliveries and seat 7), frame 20, the atomic 10; 92: the closure's frame 35, `passes_over` and `send_alone` 8, the report 7, `send_as` 6 | LC-3 all but `send_as` (LC-4) |
| `SendPass::new::call` | 58 | the thin callback the first pass is called through | the thin call 19, the closure `on` 12, `walk_lent_legs` called 9, the first-pass test 6 | deleted: the put calls its first pass (LC-3) |
| `SiteSend::drop`, `faces::told_owes`, `owes_held` | 32 + 23 + 8 | what the write left owed, told to the face | frames 12, the owed write 3, the hold tried 4 | the link lane's (`LNK`), not this one |
| `FaceSite::hold_send`, `Session::leg_place_of` | 18 + 14 | the face's place tried | the place matched 2, the CAS 3, frames 14 | stays: zenoh-pico's transmit lock |
| `DynCount::retain_live`, `release`, `Owed::drop` | 14 + 10 + 2 | the link's session lent by a count | the count's two tests 8 | stays |
| `BlockRows::row` | 10 | the row of the face | the made bit 2, the bound 2 | stays: the face is read by its place |
| `handed::count_bits` | 4 | the set's size asked by a pass | | LC-3 |
| the link's sender named and named back (`LinkLeg::send_to`, `set_chain_sender` twice) | in `send_as` | the leg's sender written on the link and restored | | named once for the put (LC-3) |

## 4. Where each piece of the choice belongs

| fact | known when | read today | after |
|---|---|---|---|
| the link's frame budget, number ring and reassembly bound | the link is settled (`settle_tx_limits`) | each message: `negotiated_tx_limits_for`, `max_reassembly_bytes`, then `frame_by` and `on_ring` on the place under the conduit | kept on the link, settled once; a message reads them off the link it leaves by under the conduit, which the links of a session share (LC-1) |
| the conduit a publisher's band rides | the link's QoS outcome and the declaration | each message: `conduit_priority`, then `conduit_of` in the place | one of the two (LC-1) |
| whether the put drops, its deadline and how it takes the conduit | the declaration (congestion) and the session's open (queue profile) | each put: `drops_put`, `Outbound::droppable`, `PushDeadline`'s five forms, `ConduitTake` | read off the kept put (LC-4) |
| the faces it goes to | the take that keeps the put | each put: every row walked and asked | the kept set's bits (LC-2) |
| the Push's form and size | the keep (the head) | each put: `parts.form`, `rewrites_originated_keys`, `size_hint` | the kept head (LC-4) |
| the sender's name | the put | twice a leg | once a put (LC-3) |

What is left of the choice on a put is one load of the kept set's word, its lowest bit, the face's
place tried and the face's up stamp compared under it (a link given the place since the keep), and
the gate's one load. That is the "one load" of the target: the faces are read off the word the
keep wrote, as zenoh-pico reads its transport's kind.

## 5. The structure

A put of a kept plan: the kept slot read under the puts' lock as now; for each bit of its set, the
face's place tried, the up stamp compared, and `put_by` handed the kept head and the kept riding
facts; `dispatch_network_message_in` asks the gate and nothing of the link's limits; the place
writes the message into the open frame or opens one. Nothing new is made: the kept slot (`Kept`)
holds the head, the riding facts and the set already (`filter_verdicts/held.rs`); the place holds
its frame already; the steps delete what reads them again.

A put with no kept plan goes the take's way (`put_on_faces`), which keeps the plan; after LC-2 and
LC-3 it walks and passes as the kept put does, so no second walk stands beside the first.

## 6. The six write layers of D

| layer | Ir | verdict | why |
|---|---:|---|---|
| `LinkLeg::send_as` | 84 | deleted (LC-4) | a put's alone: the form, the shm arm and the ask are the keep's; the leg calls `put_by` |
| `TxRoute::push` | 55 | deleted for a sender that holds its face's place (LC-5) | the conduit's try is a second lock of the same face; the group's send keeps it |
| `TxRoute::write` | 75 | merged into the place's push (LC-1, LC-5) | what it does per message is the link's settling (`frame_by`, `on_ring`) and the message's facts |
| `PlaceState::push_within` | 92.5 | stays | the one body that joins or opens a frame |
| `PlaceState::write_message` | 55.5 | stays out of line | kept apart for bytes (its comment): three callers inlining it cost more than the call |
| `PushWire::write_wire` | 68.5 | stays | the encoder every kind of message is handed by, the codec's |

Three of six deleted or merged, three stay. `Layout::bytes` (40, two calls) and the two copies of
the payload (28) are the codec lane's.

## 7. Steps

The estimates read the shares of section 3, less what a step adds back (`first_bit_from` in LC-2,
the first pass's call in LC-3). The walk's own share is 70 of the 205 of `walk_lent_legs`, not the
whole: the rest is the leg's way, LC-3's.

| step | what | deletes | estimate, Ir a put |
|---|---|---|---:|
| LC-1 | the link's limits kept on the link (`TxLimits` on `LinkTx`), settled once and read by each send off the link it leaves by | the per-message reads of `negotiated_tx_limits_for`, `max_reassembly_bytes`, `conduit_priority` and `mask_from_res`; `FrameEmit`'s `mtu`, `sn_mask`, `max_reassembly_bytes`; `SessionCore::max_reassembly_bytes` | -40 to -60 |
| LC-2 | the faces of a put walked by the bits of its set, the row the walk holds handed to the leg | the walk of every row in `walk_face_legs` and `reached_by` asked of each; the set's bit asked again of a place read off its bits; the leg's `face_owes`, which read the face's row again by its place (LC-3's hand-off) | -50 to -70 |
| LC-3 | a put's first pass called by it | `SendPass` and its `call`; `until_room`'s first-pass arm (its callers hand the first pass made); the per-leg naming of the sender; the rest of the leg's way through `face_leg` | -110 to -150 |
| LC-4 | a kept put's riding facts read as kept, one put body from the door to `put_by`, with `ONE-put` | `prepared_body`'s rebuild, `drops_put` on a kept put, the form and size asked in `put_by` of a kept head, `send_as`, and `ONE-put`'s deletes (section 9) | -120 to -160, and A's share of `ONE-put` |
| LC-5 | the conduit reached by the holder of its face's place | `TxRoute::push`'s try on that way, `SenderInside` there | -30 to -45 |

Together -350 to -485 a put in C: from 1,101 to some 615 to 750, against the reference's 597.

LC-1's limits are the link's: the two classes' budgets and the ring they share, in 8 bytes on
every target, and the reassembly bound apart. Where `Sn` is 32 bits and the target has 64-bit
atomics they are one word, the ring mask itself in its high half and each class's budget in 16
bits of the low half at the class's `repr(u8)` value, so a frame reads its budget and mask with
one load and two shifts and rebuilds no ring. A 64-bit ring's mask leaves no room for the budgets,
and a target with no 64-bit atomic would take a lock for one, so there they are a 32-bit word a
class, indexed by the class's value: the budget in its low 16 bits and the count of high bits of
`Sn` the mask leaves clear in the next 8. Either way a frame reads one relaxed word and no lock.
The link's send gate publishes the words. Establishment writes them while the gate is shut and
then opens it (a release), and the two senders that reach `TxRoute::push`, the unicast dispatch
and the group's push, ask the gate (an acquire) before they write a frame. So no send that asked a
shut gate reaches `TxRoute::write`. A reopen shuts the gate first and settles the words again at
the next establishment, before the gate opens again.

What can still read a word while it changes is a send that passed the gate before the reopen shut
it. The reopen does not keep it out: it resets the conduits under each one's lock
(`TxConduits::reset`), and a send that takes the lock after that writes its frame into the new
life's conduit. Since a class's budget and ring are one word, that frame is cut and numbered by one
life's limits whole, the last or the next, never a budget of one with the ring of the other, and
`TxRoute::write` sets the conduit's ring again on every frame. Whether that frame should leave on
the new link at all is a question of the reopen, not of the limits, and stays as it was before LC-1.

The same work in the reference, by the stages of its one send body and the eleven functions it
calls (calling thread, 922,048 puts):

| work | reference | wz now | wz after | steps |
|---|---:|---:|---:|---|
| the route kept for the put checked by its generation and address, the transport pinned, the link's kind, the key's filter, the route's leave asked three times | 204 | 245 | 175 | LC-2 |
| the direct send made ready, one send, the payload's class | 124 | 530 | 270 | LC-3, LC-4 |
| the batch appended to, its state, the transport's failure and its reliability, the session's close | 63 | 231 | 100 | LC-1, LC-4, LC-5 |
| the send lock's section and its wrapper, the atomic reads | 86 | 32 | 32 | stays |
| the result tidied: the peer's lock left, the leave given back | 29 | 63 | 63 | `LNK` |
| the retry loop's door, frames, the API shell, the filter's switch | 91 | | | in the rows above |
| C | 597 | 1,101 | some 640 | |

The reference keeps the route of a put written beforehand and checks it with one generation compare
a put; the kept set of LC-2 and the kept head of LC-4 are that record. Its send lock costs more
than ours; what it does not spend is the walk, the pass and the body built again a put.

## 8. What each step must show

Each step lands with its Ir a put measured by the same paired run below its base, its size verdict
read against the table below, RAM unchanged. The table is the completion table of the ruling of
2026-12-18: the bytes each body links today in two images, `pico-api-coop-nostd` / `pico-peer-coop`
(the symbol census of main after d9c30d7c65). "Whole" are the bodies a step deletes; "shares of"
are the bodies it takes a part of, given at their whole size, the part measured when the step is.

| step | whole, api / peer | shares of, api / peer |
|---|---|---|
| LC-2 | none: `get_legs::first_bit_from` (74 / -) keeps its other walks | `Session::put_on_links` (1,163 / 1,148), where the walk is inlined |
| LC-3 | none: `SendPass`'s call is inlined | `Session::put_on_links` |
| LC-1 | none | `SessionLinkActions::dispatch_network_message_in` (1,161 / 840) |
| LC-4 with `ONE-put` | `write_family` 1,382 / 1,520, `batch_door` 1,099 / 474, `SendParts::options` 427 / 358, `SendParts::of` 167 / 167, `SendParts`'s drop 55 / 55, `PlaceState::send_batch` 218 / 103, `LinkLeg::send_as` - / 617: 3,348 / 3,294 | `Session::call_pinned` (3,311 / 176, and its closure - / 779), `Session::pin_walk` (1,530 / 380), `Session::put_on_links` |
| LC-5 | `TxRoute::push` on the way of a held place (262 / 1,833) | `TxRoute::send_lent_on` (249 / 238), `commit_record` (106 / 80), `flush_conduit` (71 / 30) |

LC-4's bodies deleted whole link 3,348 B in the API image and 3,294 B in the peer's, before what
the one put body adds back.

Where the replacement stands. The Ir a put are the calling thread's, 8 B, each paired in one run with
the base `d9c30d7c65` (2,137.1; 64 B moves every row by under 1), from the scoreboard's spike runs:

| step | state | commit measured | Ir a put | against base | deleted |
|---|---|---|---:|---:|---|
| LC-2 | judged, in the landing queue | `97e43fad2e` | 2,109.9 | -27.0 | the walk of every row in `walk_face_legs`; `reached_by` asked of a row the take did not reach; `Session::face_owes` asked by a leg; `FaceSlots::contains` asked twice a face; `BlockRows::row` read again (10 to 0) |
| LC-1 | on `link-pick-1221`, its last two commits measured next | `c7e04389be` | 2,091.9 | -45.1 | `session_actions::TxLimits` and `LinkState::tx_limits`; `SessionCore::max_reassembly_bytes`; `FrameEmit`'s `mtu`, `sn_mask`, `max_reassembly_bytes`; `mask_from_res` and `negotiated_tx_limits_for` a message; a second `select_link` a message of an aggregated session; the settled bit and `unsettle`; `from_reliable_bool` in `TxRoute::write` (`fbd6aaf064`) |
| LC-3 | not started; taken into LC-4 | | | | |
| LC-4 | next, on `lc4-1221` | | target 1,780 to 1,860 | -280 to -360 | below |
| LC-5 | after LC-4 | | target 1,735 to 1,830 | -305 to -400 | `TxRoute::push`'s try on the way of a held place; `SenderInside` there |

The estimates of section 7 ran about twice what LC-1 and LC-2 measured (LC-2 -27 against -50 to
-70, LC-1 -18 against -40 to -60), so the targets above take the low end of each estimate.

LC-3 goes into LC-4: its deletes (`SendPass` and its call, `until_room`'s first-pass arm, the
sender named and named back on each leg) lie in the body LC-4 makes one, from the door to
`put_by`. Kept apart, LC-3 would write a first pass that LC-4 then deletes. LC-4's target is LC-3's
and its own estimate together at their low ends (-110 and -120), against the 2,091.9 of LC-1.

What LC-4 deletes, by where each body lives today:

| body | where | what takes its work |
|---|---|---|
| `write_family` | `wz-capi-pico` `pubsub.rs` | the one put body, called from the door |
| `batch_door` | `wz-capi-pico` `session.rs`, `wz-capi-coop` `engine.rs` | the one put body |
| `Session::call_pinned`, `Session::pin_walk` | `wz-capi-coop` `engine/pinned.rs` | the kept put read under the puts' lock, as now |
| `Session::put_on_dial` | `wz-capi-coop` `engine/push/put.rs` | the take's way (`put_on_faces`) |
| `SendParts::of`, `SendParts::options`, `SendParts`'s drop | `wz-capi-pico` | the kept head's riding facts |
| `PlaceState::send_batch` | `wz-session-core` `send_place.rs` | the place's flush |
| `LinkLeg::send_as`, `prepared_body`'s rebuild, `drops_put` on a kept put | `wz-capi-coop` `engine/push/put.rs` | `put_by` handed the kept head and riding facts |
| `SendPass` and its call, `until_room`'s first-pass arm | `wz-capi-coop` `engine/room_wait.rs` | the put calls its first pass |
| the form and size asked in `put_by` of a kept head | `wz-session-core` | the kept head |

## 9. Lanes this touches

- `ONE-put` (`docs/size/steps/one-owner.md` 6.2) is this lane's since 2026-12-21: two owners of
  one put body would conflict at each merge and leave the old body beside the new. Its deletes
  (`write_family`, `batch_door`, `Session::call_pinned`, `Session::pin_walk`, `SendParts::of`,
  `PlaceState::send_batch`, `Session::put_on_dial`) go in LC-4's step, which makes
  `put_on_links`, `put_by` and `send_as` with them one put body.
- `SND` (`docs/size/steps/send-pico.md`) closed with SND-3 and SND-4 not built; LC-5 is SND-3's
  deletion of the conduit's try, and LC-4 is the part of SND-4 that its section 5 named "the five
  forms of one value", measured there for bytes only.
- `LNK` keeps `SiteSend::drop`, `told_owes` and `owes_held` (63 Ir a put).

## 10. Asked of the coordinator

1. Answered: the per-line annotation of the run and the reference's twelve functions by stage
   (sections 3 and 7).
2. Answered: the linked bytes of each body, by image (section 8).
3. Answered: `ONE-put` is taken into LC-4's step (section 9).

## 11. LC-5: the conduit reached by the holder of its face's place

Where every value a link's session is lent is reached under one lock of the face's or the
session's (`Confined<UnderFaceLocks>`, `Confined<UnderCoreLock>`, `crates/wz-capi-coop/src/form.rs`)
and the conduit keeps no lock of its own (no `tx-conduit-lock`, which only `reader-never-waits`
names and the zenoh-pico preset leaves off), the conduit is a value of the lock its sender already
holds: `Confined::try_with` always runs its closure (`crates/wz-runtime-coop/src/sync.rs`, "No
other thread reaches the value"). zenoh-pico takes one transmit lock a send
(`vendor/zenoh-pico/src/transport/common/tx.c` @
`ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`); the face's
place is that lock in wz, and the conduit's take behind it is a second one that cannot fail.

What `TxRoute::push` and `TxRoute::write` spend on that way, by the code at `9170b531147`:

| body | what it does a message | read by | on the held way |
|---|---|---|---|
| `push`'s closure and `left` | wraps `write` with the deadline a wait behind a holder left (`tx-held-wait`) | the try loop's wait | deleted: no try fails, so nothing waits |
| `push`'s match of `ConduitTake` and its loop | `Wait` takes, `Once` and `Try` try until free, `write.take()` through an `Option` | a lock that can be held | deleted: one take |
| `push` as a call of its own | `inline(never)`, `write` its one callee, `FrameEmit`, `PushOn` and `Pushed` copied across both | the two callers sharing one body | merged: `write` is `push`'s body, one frame |
| `SenderInside` in `write` | a relaxed store on take and on let go, the flag indexed by priority | a failed try (`push`), `GroupTx::sending` | kept for the group's route and the forms whose try can fail; not made on a unicast route whose try cannot |

Deleted on that way: `TxRoute::push`'s try loop, its `ConduitTake` match and `left`;
`TxRoute::write` as a symbol of its own (its one caller is `push`, which becomes its body);
`SenderInside`'s two stores on a unicast route. Kept: the try for the forms whose conduit lock can
be held (`tx-conduit-lock`, and a runtime whose `try_with` answers `None`), with `SenderInside`
there; the group's marks, which `GroupTx::sending` reads to leave a group's input in its socket.

How the build knows the way: the runtime states whether a conduit's try can fail, a constant of
the lock kind beside `SENDS_END_IN_CALL` (`false` for `Confined`, `true` for the host's
locks and for an own lock), and `push` takes the conduit once where it cannot, as it already does
where `SENDS_END_IN_CALL` holds. No new body: the held way is the `Wait` arm `push` already has,
made the only one there.

Estimate, by the shares of section 6 (`push` 55, `write` 75 before LC-1): the closure, the take's
match and loop and `left` some 15, the call and the copies of `FrameEmit`, `PushOn` and
`Pushed` some 15 to 20, `SenderInside` some 5: -30 to -45 Ir a put, the low end the target as
LC-1 and LC-2 measured half their estimates (section 8). Bytes: `push`'s loop and its wait
(`writer_gone`, whose one caller it is, and its call of `room_within`) leave the images whose
runtime is `Confined`;
`TxRoute::push` 262 / 1,833 is the whole of section 8, less the one take that stays. RAM: none moves
(`sending` stays for the group and the other forms).

What the step must show besides its Ir and bytes: a test that a unicast send on a `Confined`
runtime leaves the conduit's `sending` flag down while it writes, and one that a group's send
raises it; the forms with `reader-never-waits` keep their try and its drop behind another sender
(`bundle_tests::behind_a_holder_picos_profile_drops_at_once` and `tx_limits_tests`, run in a form
whose try can fail).

Asked of d9 before code: the per-line annotation of `TxRoute::push` and `TxRoute::write` on the
LC-4 tip, to replace the shares above by measured lines.
