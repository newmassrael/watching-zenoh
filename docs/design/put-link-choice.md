# A put's link chosen where it is known: at the link's settling and at the publisher's keep

Status: design, 2026-12-21, lane `link-pick-1221`, structural replacement `LC`. The cell is the
throughput and CPU a message of the packaged library's threaded form (`face-send-places`, one peer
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
| `TxRoute::push` | 55 | its take's match and try loop deleted where the conduit is the send place's (LC-5b) | the conduit's lock is a second lock of the same face (section 11) |
| `TxRoute::write` | 75 (87 at the LC-4 tip) | merged into `push`'s body (LC-5a) | its one caller is `push`; the call and the copies across it are 54 (section 11) |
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
| LC-5 | `write` as `push`'s body (LC-5a); the conduit a value of the face's send place (LC-5b) | `TxRoute::write`'s call and the copies across it; the conduit's own lock, the take's match and try loop, `SenderInside` on a unicast route (section 11) | -35 to -50 (5a), -25 to -30 (5b) |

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
| LC-4 | judged, on `lc4g-1221` | `48e09d74af3` | 1,857.7 | -279.0 | below |
| LC-5 | after LC-4 | | target 1,780 to 1,820 | -315 to -360 | section 11 |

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

## 11. LC-5: one body from the conduit's take to the place, and one lock a send

Measured on the LC-4 tip `48e09d74af3` (8 B, the calling thread, 1,248,448 puts; the DLL's MT
twin, whose conduit is taken by `wz_host_sync::RawLock`): `TxRoute::push` 55 Ir a put and
`TxRoute::write` 87, each entered once a put. By instruction:

| share | where | Ir a put |
|---|---|---:|
| the take's match (`ConduitTake`) | `push` @ `let held_drop = match take {` | 11 |
| the try's answer matched (`taken`) | `push` @ `match taken {` | 7 |
| `write` as a call of its own: the call, its prologue and epilogue, the arguments moved | `push` and `write` | 23 |
| `FrameEmit` copied to `push_riding` | `write` @ `emit.deadline,` | 8 |
| `PushOn` unpacked | `write` @ `reserved,` | 4 |
| `Pushed` made and read again | `write` @ `match pushed {` and its `Pushed::Written`, `push`'s return | 19 |
| `SenderInside`'s two stores | `write` | 2 |
| the conduit's lock: `lock cmpxchg` and the call of `RawLock::unlock` | `push` | 7 |
| `left`, `writer_gone`, `room_within` | not reached on this way | 0 |

The rest, some 70, is the work itself: the windows read, the link's budget and ring set on the
place, the place's call (`push_within`) and `push`'s own frame.

Two steps, each a replacement of its own body:

**LC-5a, every form: `write` is `push`'s body.** `write` has one caller, `push`'s closure,
reached on three arms (the take that ends in its call, `Wait`, the try loop), which keeps it out
of line. The take becomes one call of the conduit with the body inlined into it, the place's
answer handed back as it is but for the chain put down (`Pushed::ChainPutDown`, the one case
`write` reads, which stays as a test of that answer alone), and `FrameEmit` and `PushOn` read
where they are, not copied into the place's arguments. Deleted: `TxRoute::write` as a symbol,
its frame, the copy of `FrameEmit`, the unpacking of `PushOn`, the making of `Pushed` and its
reading again in `push`. Estimate -35 to -50 Ir a put (the 54 of the call, the copies and
`Pushed`, less what the chain's test and the one remaining take keep), in every form whatever its
lock.

**LC-5b, the threads form with `reader-never-waits`: the conduit a value of the face's send
place.** (Done by LC-7 7c-6, step 3b, which deleted `tx-conduit-lock`.) The conduit kept a lock of its own because two takers shared
no lock: a publish's leg holds the face's send place, the read's own send (`judge_keepalive` ->
`flush_open_batch` -> `drain_conduits`) holds the reader's seat and the face's read slot
(`docs/design/one-lock.md` 4.3.2, the one value the check failed). zenoh-pico has one transmit
lock a transport, which its lease task takes for a keep-alive as a send does
(`vendor/zenoh-pico/src/transport/common/tx.c` @
`ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`). So the read's
writes on a link try the face's send place, as they try the conduit now and leave a held conduit's
frame to its holder; with every taker under the place, the conduit is a value of it
(`OwnerHeld`), as every other value a link's session is lent already is. Deleted on that way: the
conduit's own lock (its `cmpxchg` and `RawLock::unlock`), the take's match and the try loop
(18), `SenderInside` on a unicast route (2), the conduit's entry in `OwnLocked`. Estimate -25
to -30 Ir a put, before `RawLock::unlock`'s own body. What it must show first: each taker of a
conduit in that form (the read's step: keep-alives, a handshake's answer, a window's flush; the
life's look: the reset of a reopen; the stats' sums) holds the face's send place or tries it, read
from the source and held by the owner check of `Confined<UnderFaceLocks>` over every suite.

The takers of a conduit in session-core, each by the body that takes it (`TxConduits::with_conduit`
/ `try_with_conduit`, `hold_conduit` / `try_conduit`), and what each must hold under LC-5b. The
column "today" is what one-lock 4.3.2a says of its kind and is read again, taker by taker, before
the step's code:

| kind | taker (`transport_tx.rs` / `session_actions.rs`) | reached from | today | under LC-5b |
|---|---|---|---|---|
| a send | `TxRoute::push`, `room_within`, `writer_gone` | `dispatch_network_message_in`, `wait_for_wire_room` | the face's send place | the place's hold, no take |
| a send | `dispatch_network_message_in`'s two drains (`drain_conduits` of the control band and the rest) | the send itself | the face's send place | as above |
| a send | `promise_frames` (`room_is_owed`), `try_reserve_wire_room` / `_frames` (`with_conduit_link`) | a promised send | the face's send place | as above |
| a send | `keeps_chain_for`, `kept_chain_sent` | coop's passes of a put | the face's send place | as above |
| a send | `next_sn`, `mint`, `advertise` | a fragment chain's numbers, a group's join (`send_join`) | the face's send place; the group's own | as above; the group keeps its own |
| the read's step | `flush_open_batch` (`drain_conduits`, every band, waiting) | `end_burst`, `batch_flush`, `batch_stop`, `end_behind`, `release_replies`, `end_auto_batching`, `end_paced_window`, `close_and_take_down` | the reader's seat and read slot | a try of the face's send place; held: the holder's frame, left to it |
| the read's step | `try_flush_open_batch`, `flush_express` | the keep-alive's judgement, an express send | as above | as above |
| the read's step | `offer_kept` (`send_open_lent_batches`) | `offer_kept_under`, `carry_link_intents`, `end_link`; coop's `write_owed_now`, `close_turn` | the place where the face's wire says so; the read's otherwise | as above |
| a link's life | `reset`, `start_at` | `reset_for_reopen`, the establishment | the session's owner, no sender live | the place's hold, taken |
| a link's life | `abort_lent_batches`, `move_lent_batches_off`, `close_here` | `reset_for_reopen`, `vacate_link`, `del_link` | the session's owner | as above |
| the stats | `batch_lend_counts`, `fragment_lend_counts`, `frame_lend_counts`, `batch_staged_messages` | coop's stats read (`engine.rs` @ `(actions.batch_lend_counts(), actions.frame_lend_counts())`) | any | a try of the place, or the counts kept outside the conduit |

Each way `wz-capi-coop` and `wz-runtime-coop` reach a taker, by the handle it goes through, and the
hold it is made under in every form whose places are locks (`wz_place_waits`):

| way to the conduit | handle | hold |
|---|---|---|
| a put, a declaration, a reply, a get, a batch step, the turn of the lease and of the paced window, the router's sends and closes, `write_owed_now`, `close_turn`, the end of a link | the wire a lend of the face's parts gives (`SiteWire`, `lend_actions`) | the face's send place: there is no wire without the lend |
| the read's KeepAlive, a Close and the link intents it carries, a step of the handshake, `offer_kept_under` | the session's own, in the step (`step_session`, `judge_keepalive`, `SessionLinkActions::send_keep_alive`) | the face's send place, taken by the sink around the step (`EventSink::sends`) |
| the replies a read held of a query's | the wire | the face's send place (`Session::answer`) |
| the answer to a linked peer's Interest | the records' own (`RecordActions::sink`) | the face's send place, tried: the sink is lent for a `LinkWriter` alone, which the try gives |
| `del_link` of a joined link and of a face's own | the records' own | the face's send place, taken by the look (`DirectPlacing`, `joined_to`), asserted |
| a group's sends, its keep-alive and its JOIN | the group's own actions | the row's own send place |
| the Close of a link refused at its join (`send_link_close`) | the records' own | no conduit: the message is unframed, on a link no send has reached |
| `batch_start`, `pace_link_window`, the counters read off `KernelCount` | the records' own, the record's | no conduit: atomics |

The ways through the records' own handle are the ones a lend does not guard. The answer to an
Interest was the one of them that writes and took the session's lock alone where the faces share a
send lock.

A form whose conduit lock is the session's one lock (no `reader-never-waits`) has no second lock to
delete; LC-5a is its step.

Tests: a sender on a route whose conduit try can fail marks the conduit while it writes and lets the
mark go (`bundle_tests::conduit_sender_mark`), and a group's sender does
(`group_tx_tests::a_group_reads_a_sender_inside_its_conduit`), both through LC-5a unchanged; under
LC-5b, a read's keep-alive behind a sender that holds the face's send place leaves its frame to that
sender and is not written twice.

## 12. LC-6: the bytes LC-4 grew, paid back

LC-4 merged with main (`c9-lc4`, `87562d09781`) measured nostd +272 and pdef +1,568 with no RAM
change; the replacement is judged finished only where all four images are at or below their base.
The pdef symbol diff, by the body that owns each line:

| body | bytes | whose |
|---|---:|---|
| `LinkLeg::send_as` +661, `LinkLeg`'s `LegAfterTake::send_on` -673, `Leg`'s `send_on` +49 | +37 | LC-4: the take's leg renamed and wrapped |
| `KeptLeg::send_as` | +451 | LC-4: the kept put's leg |
| `kept_head_on`'s closure as `SendTo::send_to` | +141 | LC-4: the head asked of the first link |
| `OwedSend::send_to` | +177 | not read yet: a callee inlined into it |
| `Session::put_on_faces` +411, `put_on_links` -69 | +342 | LC-4: the first pass inlined, the kept put asked first |
| `SendParts::take_moved` +232, `stated_levels` +108, `release` +55, `write_family` +95, `send_reply` +186, `SendParts::of` -167, its drop -55 | +454 | LC's own: `e6a85c0310c`, a step of LC-4 (on `lc4d`, not on main), the options read only where a write has some |
| `class_budget` +103, `settle_class` -141, `enter_established` +25 | -13 | LC-2/LC-3: the class words |
| `lend_on` -192, `TxRoute::push` -7, `at_once::send` +7 | -192 | LC-4 |

`put_on_links` and `put_on_faces` are not an old way beside a new one: `put_on_links` is the doors'
body and calls `put_on_faces` once in each form (`wz_face_places`, `wz_send_lock`), so the one put
walks both. Each is out of line for the same reason (every door's put goes through it), so the second
frame is the cost of the split alone.

The merge of the two legs' sends into one body (`b7e19613467`, `cfd6c70eb97`) was measured and
reverted: one body cost the kept put +10.8 Ir (six callee-saved registers for the take's arm), and a
cold take's arm +5.9 Ir and +67 B. The two legs keep a body each.

Steps, each its own landing, each measured on the four images and on Ir:

| step | what | deletes | bytes (pdef) | Ir a put |
|---|---|---|---:|---:|
| LC-6a | the head is judged once by the Push's form (`PushParts::kept_head`), the same over every link, and refused where the session's links are made in a namespace: no first link is asked | `kept_head_on`, its closure's `SendTo::send_to`, `SessionLinkActions::kept_head` | -250 to -350 | 0 (once a way) |
| LC-6b | `put_on_faces` is `put_on_links`'s body in each form | the second frame and the `PutOn`, `droppable` and `remote` passed across it | -80 to -150 | -8 to -15 |
| LC-6c | a write's options read once, as `SendParts` takes them: `stated_levels` and `release` folded into `take_moved`, `write_family` the one reader | `SendParts::stated_levels`, `SendParts::release` as bodies of their own | -150 to -300 | 0 to -5 |
| LC-6d | `OwedSend::send_to` read against its base, and what LC-4 inlined into it put back | as read | -100 to -177 | 0 |
| LC-5a | `TxRoute::write` is `push`'s body (section 11) | `TxRoute::write`, its frame, the `FrameEmit` / `PushOn` copies, `Pushed` made and read again | -100 to -250 | -35 to -50 |

Together -680 to -1,227 against +1,568: short by 340 at the best. What is left is `KeptLeg::send_as`
(+451), the body the kept put is: its share is read once LC-6a returns the head from the take, when the
kept leg's arguments are the head and the payload alone.

### 12.1 The target structure: the compared stack's body and pico's

The target is not wz's layers made thinner but the bodies of the two stacks wz is measured against,
in the same form (the package's MT build, the sending thread, from the put's door to the `sendto`
it ends in). The compared stack («비교 대상»; it is not named in this repository) and zenoh-pico are
read layer by layer, and each wz layer is set against what they do in its place.

**The compared stack** (d9, 8 B): 1,323 Ir a put in four layers, self Ir: one static send body
from the put to the link (418), its frame append (202), the publisher's put row (124) and three
lock calls (160); the rest is in what those call (the encode of the payload, the socket write),
which wz calls too. Above its send body it passes three frames (165 Ir).

**zenoh-pico**, `z_publisher_put` read line by line (its Ir is measured in a form of its own, below):

| body | lines | what it judges | locks |
|---|---|---|---|
| `_z_publisher_put_impl` | `src/api/api.c` 1481-1576 | options NULL (1491), encoding NULL (1504), the session open (1514, a weak upgrade), the transport multicast (1554), the write filter active (1556, one load) | the session's count, up and down (1514, 1568) |
| `_z_write` | `src/net/primitives.c` 170-205 | the locality remote (178), the sample's kind (181), the send's result (192), local delivery (199) | |
| `_z_send_n_msg` | `src/transport/common/tx.c` 486-526 | the transport's type (499), the mode client (502), peers (504), the batch holding the peer lock (505), one peer or all (508) | the peers' lock (506) |
| `_z_transport_tx_send_n_msg` | `tx.c` 286-306 | the batch holding the transmit lock, and the lock taken or dropped by congestion (292-297) | the transmit lock (293) |
| `_z_transport_tx_send_n_msg_inner`, `_flush_or_incr_batch`, `_flush_buffer` | `tx.c` 223-250, 160-172, 139-158 | a batch open (227: else the buffer, the SN and the frame header, 229-232), the encode fitting (236), express (238), batching (163), one socket or the peers' (142) | |

Five bodies, some twenty judgement sites, two locks and the session's count. No plan: each put
reads its publisher's facts where they lie and encodes the message whole.

pico's put is measured (d9) in its own form, not the compared stack's: the host-peer-admin
package against zenoh-pico 1.10.2, core `f1fd4603227`, TCP, 8 B, Ir by opcount. Its numbers sit
in this table alone and are not set in one column with the compared stack's 1,323:

| a put, 8 B | pico | wz | wz / pico |
|---|---:|---:|---:|
| whole | 2,227.0 | 1,924.9 | 0.86 |
| net of the paced loop | 2,071.7 | 1,769.9 | 0.85 |

wz wins this form. pico's weight is in what wz does not do on a put: allocation (`malloc` and
`free`, 99), its locks (144) and its encode layer (the `wbuf` and five encodes). wz's self Ir
is spread over layers of one size: `push_within` 92, `dispatch_network_message_in` 81,
`write_family` 77, `put_on_links` 71, `TxRoute::push` 57, `write_lane` 44, `send_as` 38,
`publish_stated` 38. That is the compared stack's shape, a send body and its locks, so the
body each wz layer is set against below is the compared stack's; pico's column names the body
that does the same work, not a target.

**wz against both**, layer by layer, for a publisher's kept put with NULL options (Ir self, 8 B, at
lc6c2 `d2601f5a95f`; the bodies are those of 12.2):

| wz layer, now | Ir now | the compared stack | pico | target | wz bodies it deletes |
|---|---:|---|---|---:|---|
| the door: `z_publisher_put`, `write_family` and its side calls, `publish_stated`, `life_refusal`, `Session::publish_filtered` | 308 | the put row, 124 | `_z_publisher_put_impl`, `_z_write` | 124 | `publish_stated` and `Session::publish_filtered` on this path, the options' readings for NULL options, the life and word checks (the plan's read answers them, as pico's session count and filter load do) |
| `put_on_links` | ~150 | none | none (`_z_write` calls the send) | 0 | `put_on_links` on this path: the door calls the plan's read |
| the walk: `legs_unheld`, `unheld_pass`, `walk`, `face_leg`, `leg_place_of`, `send_alone`, `Leg::send_to` | 425 | in its send body | `_z_send_n_msg`: one transport, its peers walked in the socket write | in the send body | for a plan of one face, the walk and the leg's frames; a walk is a loop of the send body only where more faces are reached |
| the leg's send: `KeptLeg::send_as`, `put_written`, `dispatch_network_message_in` | 68 + 88 + 212 | the send body, 418 | `_z_transport_tx_send_n_msg` and its inner body | 418 | `put_written` as a layer; of the dispatch, every judgement the target bodies do not make (the stage and what it decides, the Control barrier, block-first) |
| the frame: `TxRoute::push`, `PlaceState::push_within` | 127 + 92 | the append, 202 | the inner body's encode and batch | 202 | one of the two layers |
| locks: the puts' lock 15, the conduit's 14, the face's place 10 (23 with its body) | 52 | three, 160 | two and the session's count | already under it | none: wz wins this row by 108 |
| atomics outside the locks: `TxHalf::try_hold` cmpxchg (in `told_owes`), `owes_held` xchg, `legs_unheld` xadd, `DynCount` retain and release | in the above | | the session's count, up and down (1514, 1568) | the count's pair | `told_owes`'s try and `owes_held` (neither body has them), `legs_unheld`'s count (with the walk); `DynCount`'s pair is pico's session count |

Target, a put: **1,323 Ir at 8 B and 1,477 at 64 B**. The other cases:

| case | path | target |
|---|---|---|
| a publisher's put with options | the door reads the options (as pico does at 1489-1509), no plan stands; the take decides it and sends it through the same send body | no measure to set against (the compared stack's build leaves metadata out, so it is not the same form); wz's target is the plain put's send body |
| a put to the groups | `put_prepared_group` and `GroupPut`, a send of its own; pico sends its multicast transport through the same `_z_send_n_msg` | no measure to set against, as above; wz's target is the plain put's send body |

The gap of 457.8 Ir (6e-2) by row: the door 176 over the put row, `put_on_links` 150 and the walk
425 that neither body has; the send's rows are 33 under the compared send body and append, the
locks 108 under, and what lies below the frame 153 under. So the whole gap is above the send.

So a step of 6e-3 and 6d is judged by one rule: it deletes a judgement the two bodies do not make,
or a frame they do not have, and records the gap left to 1,323. The gap now:

| step | Ir a put, 8 B | gap |
|---|---:|---:|
| lc6c2 (6c) | 1,782.8 | 459.8 |
| 6e-2 | 1,780.8 | 457.8 |
| 6e-3 | pending (d9) | |

### 12.2 The layers above the send, and what each judges

A kept put at 6c2 passes eight frames above its send body, where the reference passes three
(its put door, its publisher's put row and its send of a plain put)
and spends 165 Ir above its send against wz's ~883 (door 308 at lc5c, `put_on_links` ~150 at
bd94d430850, the walk 425 at 6c2). Each judgement below is marked by when its answer can change:
**put** (it must be read by each put), **plan** (it changes only under the session's lock, so the
take that keeps a plan can read it once and the plan stands for it, as the head already does),
**open** (fixed for the session's life or the door's type).

| frame | Ir (self, side) | judges | when |
|---|---:|---|---|
| `z_publisher_put` | 14 | NULL options (6f: the body is chosen by type) | open |
| `write_family_of` | 147, side 56 | the options' parts, attachment, levels (constants for NULL); the source's kind and its links and retry admitted (`DoorLinks::NONE`, `DoorRetry::NONE` for this door) | open |
| | | the payload taken (`take_moved_bytes` 30), its drop (12) | put |
| | | the publisher's handle and its session held for the call (`retain_live` 14) | put |
| | | options made or not (`Del`, retry, statements, `carry`) | open for this door |
| `publish_stated` | 65, side 13 | the session's life (`life_refusal`: closed, not started) | plan: a close or a start moves every plan |
| | | the publisher's word says more than its facts (`says_more`) | plan |
| `Session::publish_filtered` | 13 | none: builds `PutOn` | (frame only) |
| `put_on_links` | ~148 | a router speaks for the session | open |
| | | droppable (`drops_put`: the put's congestion control and the session's) | plan |
| | | the session joins groups, the put is bare, the filter's row | open / plan |
| | | the plan stands (`prepared_lock`, `prepared.read`), its leg and `reached` copied out | put (the read) |
| `legs_unheld` | ~89 | the sender's name (`chain_sender`), `held-publish-drop = every-face` (`drops_whole`) | open (policy), put (sender) |
| | | every face judged before any where whole (`held_past_first`) | put, only where more than one face |
| `unheld_pass` (walk, `face_leg`, `on`) | ~336 | the set's words walked, each face's row, up when read (twice), behind a waiter (`BehindWaiters`) | put |
| | | the face's place tried or held (`leg_place_of` 32, its drop 70) | put: the reference's lock |
| | | the put's mark on the row (`PutOnRow`), a chain owed before it (`passes_over_owing`, `kept_before`), the sender named on the link (`set_chain_sender`) | put |
| `KeptLeg::send_as` | 84 | the leg's answer read into `LegFate` | put |

What can be read once: the door's type (6f), the session's life and the publisher's word (the plan
stands only while they do: a close, a start and a settings change already take the session's lock),
droppable and the `drops_whole` policy, the router and the groups (the plan is kept only where
neither is), and the walk of a plan that reached one face (its place kept in the plan, so the put
reads one row and no set). What stays per put: the payload, the handle's hold of its session, the
plan's read, the face's place and its drop, and the send.

So the order: **6e** first, a kept put as one body from the door's plan read to its face's send:
`publish_stated`, `Session::publish_filtered`, `put_on_links` and `legs_unheld` leave the kept
put's path (they stay the body of a put with no plan), the plan holds what is marked plan and open
above, and a plan of one face holds its place. Then **6d**, the send below `send_as` (`put_by`,
`dispatch_network_message_in`), with d9's lines of it.

### 12.3 LC-6e: every put of a publisher through one body

**The body.** One body sends every put that reaches the session's links: it reads the put's
plan, kept by a take before (`HeldPuts`), or, where none stands, has a take of the session make
one on the stack (what `put_on_faces` decides today), and then sends the plan's leg to the faces
the plan reached, each under its face's place (`unheld_pass`, the one body of a pass). A put
with options is planned by the take as a bare put is; a kept plan is only ever one a take made.
So no put has a body of its own above the pass: the door calls the body, and the body is the only
caller of the take and of the pass.

**Deletes** (each named where it goes; at the finish none is left):

| body | goes into | step |
|---|---|---|
| `WriteFilter::publish_stated` on the kept path | stays as the judging body of a put with no plan, out of the kept path: the plan's read answers its life check, the door's plan read its bare-or-options choice | 6e-3 |
| `write_family`'s readings of NULL options (`SendParts::of`, `sent_attachment`, `levels`, the source's links and retry admitted) | read once, as the plan's standing: a door whose options are NULL and whose publisher's plan stands reads the plan and none of them; the readings stay in the one body for a put with options. This is LC-6f, absorbed here: a body made for each answer of the options (`write_family_of::<O>`) was a second body of 1,568 B for 22 Ir | 6e-3 |
| `Session::publish_filtered` (the `SessionApi` door's frame) | inlined: the door names the put and calls the body | 6e-2 |
| `Session::put_on_links` | is the body: its plan read first, its take only where no plan stands | 6e-2 |
| `Session::legs_unheld` | the body's call of the pass and its cold wait, once the body is its only caller | 6e-4 |
| `Session::put_on_faces` as a sender (its legs) | the take returns the plan; the body sends it | 6e-4 |

**What a standing plan answers for**, so the put that reads one asks none of it: the session's
life (not closed, not closing, started), the publisher's word (`says_more`), droppable, the
router and the groups (a plan is kept only where neither speaks for the session), and the faces
reached. A plan therefore has to be forgotten, under the puts' lock (`prepared_lock`, or the
send lock where every face shares it), before any put can read the session in the state that
moves one of these. The invalidation points, each with its deterministic test (the test runs the
move at a named point of a put, by the hook the tests already use for such points, and asserts
that a put that read no plan after the move is sent nowhere and answered as the move says):

| point | today | 6e makes it | test |
|---|---|---|---|
| close begins (`closing`) | the door reads `life_refusal` once; plans go at the let-go of the close's hold | a plan is read only while neither `closing` nor `closed` is set, both read under the puts' lock by the put (6e-1): the read judges, so the close needs no lock to begin | a put whose plan read follows the close's start is sent to no link and answered closed; one whose read precedes it is the close's to finish, as a put taken before a close is today |
| a session ended with its links (`end_with_links`) | as close | as close | as close |
| start of a prepared session | no plan can stand before the first take, and the door refuses a put before start | unchanged: a plan is kept only by a take of a started session | a put before start keeps no plan and is answered not started |
| publisher undeclared, or its settings change its word | its row's way and the declared epoch move; plans go at the let-go | unchanged, and the plan keeps the word it was made under: a word that differs at the read is no plan | a put after a settings change that says more is sent with its record, not from the plan |
| a face's link up, lost or replaced | the links' generation moves; plans go at the let-go; each face's leg reads `up_when_read` | unchanged | a put whose plan named a face whose link was replaced since is not sent on the new link by the old plan (the face is read when held) |
| the router speaks for the session, a group joined or left | `speaks` and the groups' asking are verdict inputs | unchanged; the plan states it was made with neither | a put after a group join is not sent from a plan made before it |

**Steps.** 6e-1: a kept plan is read only while the session's close has not begun, and the
tests above, with the door's life check still in place (no answer changes; the tests pin the
order). 6e-2: `Session::publish_filtered` inlined, the door's put named in its caller's frame.
6e-3: the door's life check, the word's check and its readings of NULL options are the plan's
standing on the kept path, `publish_stated` deleted. 6e-4: the take hands its plan to the body
instead of sending its own legs, and `legs_unheld` is the body's. Each step is measured (Ir a
put, both sizes, and the four images).

### 12.4 LC-6e-3 and LC-6d: judgements a standing plan answers, folded into it

Each step below is judged by 12.1's rule: what it deletes is a judgement or a frame the compared
stack's body and pico's do not have, and it records the gap left.

**6e-3, the door.** A publisher's write with NULL options, no statements, no retry and no sample
judge (`config-e2e`) is the only write a plan can stand for: every judgement of the door then has
the same answer, the one the take that kept the plan read. So the door's one body asks for the
plan first, before it judges anything but the moved payload, and judges only where none stands:

| judgement | today, a put | with a plan standing |
|---|---|---|
| `SendParts::of`, `sent_attachment`, `levels` | read | not read: NULL options have one answer |
| the source's links, the retry admitted | read | not read: a publisher's door has neither |
| `filtered_at`, `reach` (the row and the engine) | read | read: they find the plan |
| the options made or not (`send_on_publisher`) | judged | not judged: a plan stands only for a bare put |
| `life_refusal` | read | the plan's read under the puts' lock (6e-1), none before a start |
| the word says more (`PublisherBits::says_more`) | read | not read: a word comes to say more only by a settings change, under a hold of the session that withdraws the plain way and forgets every plan; 6e-3 pins it with a test |

Done in 6e-3: `SessionApi::publish_kept` is the one place a plan is read (`Session::put_prepared`, and
`Session::put_prepared_group` from it under the send lock as under each face's place); the take's
path reads none, and the door asks it first. Left as bodies: `publish_stated`, the judging body of a put with no
plan, out of the kept path (the first put of a plan, a put with options), one callable body
because a protected put (`config-e2e`) hands its frame to it from a callback; and `put_on_links`,
the take's path. The design as it was set before the step:

The engine's door takes one more form of write, a put answered only from a standing plan
(`FilteredWrite::Kept(facts)`, answered `FilteredPut::Unplanned` with nothing taken where none
stands), and `FilteredWrite::Bare` becomes the take's alone: it decides the put and keeps its plan,
and reads none. So the plan is read once on either path, and `put_on_links` reads it no more.
`publish_stated` is deleted: its life and word checks are the door's, on the path where no plan
stands, and its options branch is the door's own options path. The coop tests that send a bare
put send it as the door does (`Kept`, then `Bare` where unplanned), through one helper.

**6d, the dispatch (d9's put-lines2, 8 B).** Of `dispatch_network_message_in`'s self of 212 Ir, 60
are compares and branches and 49 stack moves; `put_written` adds 88. Much of what they judge is
fixed by the put's facts and its pass, which a plan fixes:

| judgement | reads | for a kept put |
|---|---|---|
| the stage (`Fresh`), reserved, covered, to the end, probing, of a group | the pass | fixed: a kept put's pass is its own first send |
| block-first, express, the wire reliability, the frame's class | the put's QoS | fixed by the plan's parameters |
| the Control barrier, both halves | the priority | fixed: a put is never Control |
| droppable by the queue profile, the conduit take (`Try` or `Wait`), the deadline's kind | QoS and the session's queue parameters | fixed at the plan's making |
| the conduit's priority as the link negotiated it, lowlatency | the link | read: cheap, and a plan is forgotten when a link moves |
| sends open, deferred sends, drops for room, the caller's window, the lease | the session now | read at each put |

The one body: `dispatch_network_message_in` is cut into its head, which makes a `DispatchForm`
of the pass and the message (the fixed rows above), and its body, which takes a form and reads the
rest. Every sender calls the head and then the body, as today; a kept put's plan holds the form
its take made with the same head, and its send calls the body with it. No sender has a body of its
own, and the stage's branches leave the kept put's path. Second, `TxRoute::push` and
`PlaceState::push_within` are one layer: `push_within` is called from `push` alone.

**6d, what the face's let-go asks of its link.** A send that lets go of its face's place tells the
place whether its link owes the stream a write (`tell_parts`, `told_owes`), and asks it by taking
the link's send half again: `TxHalf::try_hold` (a compare-exchange), `owes_held`, and the hold's
release (a store). Neither the compared stack's send body nor pico's has a second take of its
transmit half after the write: what a send leaves owed is known where it writes, under the hold it
writes under. So the half's word keeps it: the word that marks a hold also carries whether the ring
owed the stream at the last let-go (a let-go reads the ring it holds and stores both in its one
release store), and the place's let-go reads the word with one load, nothing owed told only where no
hold stands, as `owes_write_if_free` answers today. The ring is reached only under a hold, so what
the word says stands until the next hold; the framing's own units (`owes_control`) are read as
now. Deletes, on every let-go of a face's place: `TxHalf::try_hold` and its release in
`told_owes`, and `owes_held` there; `owes_held` stays the body of the holders' own questions
(room, the rest written).

**6d, what 6e-3's measure leaves to delete** (d9, MT, lc6r against its merge-base
`4727cc1049c`: .text +1,296, .eh_frame +128; the put path's functions 19,768 to 19,560, -208; every
function +1,280). Of the growth, +1,323 is `unheld_pass`, +2,371 with its closure (-1,048)
inlined into it. That is the walk's row (425 Ir), and goes with it: a plan that reached one face
keeps that face's place and its send is made with no walk, so `unheld_pass` and its closure are
deleted from the kept put's path and stay only the take's pass over faces it decides. `write_family`
grew by 650 (2,141 to 2,791) with the door's kept branch: a second take of the moved payload
(`take_moved_bytes` and its two refusals), a second exit through `publish_code`, and the payload
handed from the branch to the general path (`taken`). The door takes the payload once, before it
asks for the plan, and leaves by one exit; `publisher_kept` (+128) and `publish_kept` (+1,117)
are the one read of the plan, as 6e-3 set.

Order: 6e-3, then 6d's form, then the push layer; each measured by d9. The let-go's question is
the first step of 6d: it deletes two of the four atomics outside the locks and changes no body
above the link.

### 12.5 LC-7: a kept plan sent on its face's place, with no walk and no leg layers

The owner's direction (2026-12-22) is structural wins only: the bit walk's shave (6d-3) is
stopped, and the two large pieces left on a kept put are deleted by one structure. The put beats
pico in its form (0.86, 12.1). This section sets it against the compared stack in the same form
(the package's MT build, Release, batches of 2,048, the sending thread, a plain put with no
metadata, Ir by opcount), by share and by layer.

The compared stack's put and wz's are read in the same five shares (d9, lc-split, 2026-12-22):
each instruction of the sending thread counted once, in the first share its rule names (the
other object it lies in, a locked instruction, the function it is in, the body it was inlined
from, else a compare or a branch to the judgement and the rest to the layers above). The
compared stack's table has no frame lines, so wz's frames (line 0, pushes and pops, stack moves,
the stack pointer and the return) are counted in the function they belong to. wz at `f4deaa53ae1`
(the 6d-2 fix; 1,599.0 Ir a put at 8 B, 1,623.3 at 64 B):

| share | the compared stack, 8 B / 64 B | wz now, 8 B / 64 B | wz target, 8 B / 64 B | how |
|---|---:|---:|---:|---|
| the layers above (entry, the row's choice, the wrappers; wz's frames between its layers) | 165 / 165 | 803.5 / 805.1 | 150 / 150 | the layers merged: frames deleted with the layers they are of |
| encode (the frame's append, the integers, the payload's copy) | 253 / 249 | 231.5 / 240.6 | 231 / 240 | kept at or under what it is |
| locks (the peer's lock and its let-go, the mutex, the tries) | 269 / 268 | 148.4 / 149.9 | 148 / 149 | kept at or under what it is |
| judgements (route, admission, the send's own branches) | 560 / 558 | 383.8 / 386.4 | 300 / 300 | the dispatch's rows fixed by the put's facts made once at the keep |
| socket (the batch's write) | 55 / 160 | 2.3 / 11.7 on the sending thread | 25 / 60 | counted with the engine turn's flush divided by the puts it carried (d9), so the share is the same work on both sides |
| other | 21 / 80 | 29.5 / 29.5 | 26 / 30 | |
| **a put** | **1,323 / 1,479** | **1,599.0 / 1,623.3** | **880 / 929** | |

wz loses one share, the layers above, by 638 (803.5 against 165), and wins every other. Of the
layers above, 638.9 Ir are frames (line 0 220.6, pushes and pops 170.7, stack moves 159.3, the stack
pointer and the return 64.2, `lea` 24): the share is the number of layers a put passes, not their
work. The layers it passes (put-lines3, 8 B, self Ir):

| layer | self Ir |
|---|---:|
| the door: `z_publisher_put`, `write_family`, the payload's take | ~300 above the plan |
| the plan's read: `publish_kept` (`put_prepared`, `HeldPuts::read`, `kept_leg`, `SendWait`) | 110 |
| the pass: `legs_unheld` 84, `unheld_pass` 232 (the walk, `face_leg`, the leg's closure, line 0 72) | 316 |
| the face's place: `leg_place_of` 32, its let-go 51 | 83 |
| the leg's send: `KeptLeg::send_as`, `put_written` | 156 |
| the dispatch: `dispatch_network_message_in` (81 of it the `FrameEmit` built on the stack) | 212 |
| the push: `TxRoute::push` 127, `push_within` 91.5 | 218.5 |

A kept put passes eleven frames from its door to its write (`z_publisher_put`, `write_family`,
`publish_kept`, `legs_unheld`, `unheld_pass`, `leg_place_of`, `KeptLeg::send_as`, `put_written`,
`dispatch_network_message_in`, `TxRoute::push`, `push_within`); the compared stack passes four
(its entry, its row, its send body, its append). The target passes five: the door, the plan's read
with the face's send inlined in it (`send_on_place`), the session's one send body, and the write.

**The structure.** One body sends a message on one face: `Session::send_on_place`. It has two
halves, each one body:

- the place: the face's place held (`leg_place_of`, the one hold, tried for a droppable put), the
  face read up under the hold, the put's mark on the row, and the place let go by its word (6d-1);
- the link: the message sent on the held link, under the sender's name where one is named, and its
  answer read where it is made into the leg's fate (`LegSent`). Today this half is `Leg::send_to`
  with `send_alone` around it and `KeptLeg::send_as` or `LinkLeg::send_as` out of line under it.

A form whose faces share one hold (the send lock), one link (`wz_one_link`) or the dial role's one
face holds its own way and calls the link half; the link half is the only send of a leg in every
form. Every sender on a face goes through it:

- a kept plan of one face (the most of them) names its face's place (the lead place, the lowest of
  `reached`, kept in `Kept`'s room past the head, its size pinned by a const assertion), and
  `publish_kept` calls `send_on_place` on it with no pass and no walk;
- a plan of more faces, the take's pass and the passes of the wait for room walk the set and call
  the same body for each face; the pass's own bookkeeping (a chain owed before the leg, the faces
  that had no room, the wait's answer) stays in the pass, around the call;
- the get's Request, Reply and Final (GET-T) send by the same body, its message one more kind of
  leg, made a trait then (the second use), not before;
- a reply sent under a callback (ST-8i) asks the link half to write into the face's open batch and
  leave the link's write to the face's turn once the receive returns, the batch handed over in place
  by the same body where it fills: the flush point is one of the body's arguments (now, or at the
  face's turn), not a second body.

Below the link half, the session's one send body: `send_kept`, `put_written` and the body of
`dispatch_network_message_in` are one layer, which takes a form (the dispatch's head: the stage,
block-first, express, the Control barrier, the class, the conduit take's kind, the deadline's kind,
12.4) and reads only the rows a put must read (the sends open, the deferred sends, a drop for room,
the caller's window, the lease). A kept plan holds its form, made by the head once at the keep; a
take, a get's message and a reply make theirs by the same head. `TxRoute::push` and `push_within`
are one layer under it.

**Deletes**, at the finish, from every form (each with the step that deletes it):

| body | goes into | step |
|---|---|---|
| `face_leg`, the leg closure of `unheld_pass`, `send_alone` | `send_on_place`'s place half; the pass keeps its bookkeeping around the call | LC-7a |
| `Leg::send_to` as a layer over `KeptLeg::send_as` and `LinkLeg::send_as` | `send_on_place`'s link half, the leg's two sends inlined in it | LC-7a |
| the pass, the walk and `legs_unheld`'s hot part on a plan of one face; `SendWait` made and answered by a put that waits for nothing | `publish_kept` calls `send_on_place` on the lead place; the wait is made only where a face had no room | LC-7a |
| `KeptLeg::send_as`, `put_written` as frames; `dispatch_network_message_in`'s head made per put | the session's one send body, its form made at the keep | LC-7b |
| `FrameEmit` built on the stack between the dispatch and the push | the form and the message read where they lie | LC-7b |
| `TxRoute::push` and `PlaceState::push_within` as two layers | one push layer | LC-7c |

Kept as bodies: `leg_place_of` (the one hold), `unheld_pass` (the walk's loop over more faces, and the
wait's passes), `until_room` (the cold wait), `write_message` (the write). No body is copied, and no
old path is left beside a new one.

**Steps**, each landed when ready and measured by d9 (the five shares at 8 B and 64 B, and the four
images), its measured row written in `deploy/size-steps/register/LC-7.toml`; a step may grow an
image for a while, and the replacement is judged when finished:

| step | what | a put, 8 B, after it |
|---|---|---:|
| LC-7a | `send_on_place`, and the kept plan of one face sent by it from `publish_kept` | 1,150 |
| LC-7b | the session's one send body, the form made at the keep | 960 |
| LC-7c | the push one layer | 880 |

**Tests**, deterministic, each in its step: a kept put to one face takes that face's place once and
walks no set (the tests' place and walk counts); a plan whose lead face's link was replaced since is
not sent on the new link (12.3); a kept put that finds no room on its face waits and is sent once room
is made, as a take's put is; a plan of two faces is sent to both through the walk; a droppable kept
put is dropped where another holder has the place, as a take's is; a reply written under a callback
reaches the link at the face's turn, and one that fills the batch hands it over in place.

**RAM**: none grows. The lead place lies in `Kept`'s room past the head, pinned by a const
assertion on `Kept`'s size, and the form replaces the rows of `PlainPutParams` it is made from or
lies in the same room; a step that would grow the slot does not land.

### 12.6 LC-7c: one send place, its link told apart at the socket's write alone

The target, as zenoh-pico holds it: one place (its state, its lender, its wire) is one concrete
type, and a link and a group are told apart at one point, the socket's write. pico sends a network
message of every transport through one body, `_z_transport_tx_send_n_msg`
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg(`),
over one type, `_z_transport_common_t`: the unicast session calls it with its common part (same
file @ `_z_transport_tx_send_n_msg(ztc, z_msg, reliability, cong_ctrl, NULL);`) and the multicast
session with its own (same file @ `_z_transport_tx_send_n_msg(&zn->_tp._transport._multicast._common,
z_msg, reliability, cong_ctrl, NULL);`). The buffer (`_wbuf`), the numbers
(`_z_transport_tx_get_sn`) and the batch state are fields of that one type; what differs per
transport is reached under the batch's write alone (same file @
`_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`), the link's write function.

**What wz has.** Two places with one body, `PlaceState`, generic over its lender and numbers
(`send_place.rs` `SendPlace<L, N>`). Where a build has both (`wz_place_one_body`, set by
`wz-session-core/build.rs` where `session-multicast`, `session-unicast`, `storage-profile` and a
data send are on: the pico DLL is such a build), the body is compiled once over `dyn` adapters
(`as_body`, `as_numbers`) and kept out of line (`#[cfg_attr(wz_place_one_body, inline(never))]` on
`PlaceState::push_within` and `PlaceState::push_lean`). In the measured put (put-lines3, lc6d4)
the adapters were resolved to one type by LTO (`IoOf::claim`, `IoOf::keeps_open` and
`ConduitTxSn::count` lie inlined in `push_within`), so the put pays no indirect call; it pays the
frame the shared body was kept in: `push_within` 91.5 self, 15 of it its prologue and epilogue,
240 B of stack. A build that sends to a group pays the indirect calls too.

What each place asks of the body (one line a use):

| use | the link's place (`wz-session-core`) | the group's place (`wz-session-mcu` `group_drive`) |
|---|---|---|
| the place | `SendPlace<PlaceLend, ConduitTxSn>` (`transport_tx.rs` `pub(crate) place:`) | `SendPlace<OwnBatch<GroupBatch>>`, numbers `MulticastTxConduits` (`tx_state.rs` `SendPlace::new(`) |
| the lender | the link's ring record (`RingLend`, `wz_ring_place`) or a lent slot (`LinkLend`): bytes the link lends | bytes the place owns (`OwnBatch`), as pico's `_wbuf` |
| the numbers | one conduit's (`ConduitTxSn`: the priority names the conduit, the ring is restated per send) | every conduit's (`MulticastTxConduits`: one `TxSn` a priority, or one) |
| a push | `push_riding`, `push_lean` (`TxRoute::push`) | `push_riding` (`stage.rs`), `push_at_once` (`tx_state.rs`) |
| a flush, a kept batch | `flush`, `offer_held` (`transport_tx.rs`) | `flush`, `offer_held` (`tx_state.rs`) |
| a frame's limits | restated per send (`frame_by`, `numbers_mut().on_ring`, `lend_mut().size_next_frame`) | fixed at the open (`GroupTxLimits`) |
| an unframed message | `TxRoute::send_unframed` (no place) | `send_unframed` (the JOIN) |
| the JOIN's numbers | none | `advertise`, `start_at` |
| the wire's offer (the socket's write) | `LinkWire::offer` (`link_place.rs`), or the lender's own offer of its record | `TxWire::offer` -> `GroupLinkDriver::offer` -> `GroupPort::send_now` |
| the wait for room | none (`LinkWire::wait_room` answers at once) | `GroupLinkDriver::wait_room` (the host's tasks, then `wait_writable`) |
| the frame's room | `LinkWire::frame_room` (the link's lanes) | none (the default: free at once) |
| a chain's admission | `LinkWire::admit_chain`, `take_fragment` | the defaults |
| loss | `TELLS_LOSS` true, `lost_messages`, `dropped_for_room` | `TELLS_LOSS` false, `lost_messages` counted in `GroupTxCounts` |
| `KEEPS_CHAINS` | `!R::SENDS_END_IN_CALL` | `!R::SENDS_END_IN_CALL` (already said as the link says it) |

**The structure.** One place type: one lender, one numbers type, and one wire whose only part that
differs by transport is the socket's write and its wait for room, reached as pico reaches its link's
write. `wz-session-core` cannot name `group_drive`'s socket (the group crate depends on it), so the
group's write comes in as the one point of difference: a socket half the place holds (a function
pair, or one `dyn` socket at the write alone), not an adapter around the whole body.

- the lender: the group's batch lent from a one-record ring of the same type as the link's
  (`RingLend` over a `TxRegion` the group owns), so the lender is one type and `OwnBatch` goes;
- the numbers: one type, `PlaceSn`, a row for each conduit the place sends on (a link's one, a
  group's one for each priority it carries), so `ConduitTxSn` and the `TxNumbers` trait go and no
  link's place holds rows for priorities it does not send on (7c-2, below);
- the wire: the link's room, admission and loss read from the place's facts (a group answers them as
  the defaults do today), so `PlaceWire` shrinks to the socket half, and `TxWire`'s counting moves
  to the group's socket half.

**Bodies it deletes.** `PushIo`, `PlaceIo` and `Io` with their impls for `IoOf`; `as_body`,
`as_numbers` and the `dyn` boundary; `IoOf`; the `TxNumbers` trait and its three impls (`TxSn`,
`MulticastTxConduits`, `ConduitTxSn`) down to one type; `OwnBatch` and its `BatchLend`;
`BatchLend`'s generic wire parameter; the `wz_place_one_body` cfg and its two
`cfg_attr(.., inline(never))` (`push_within`, `push_lean`), whose reason (a body shared over
`dyn` kept once) is gone with the `dyn`. `write_message` and `send_batch` are out of line for a
reason of their own (each has several callers in the body, and the copies were measured larger than
the call); each is kept or inlined as its callers count in the one type, measured.

**The link's layers under the place** (`wz-runtime-coop` `stream_link.rs`: the record's lend
`tx_lend` -> `lend_in`, the hand-over `tx_slot_send` / `tx_offer`, and the lock kind
`LinksLent`): twelve `#[cfg_attr(all(feature = "alloc", not(feature = "session-slot")),
inline(never))]` with no reason written at them. The cfg reads a heap build as one whose bodies
have many callers; `b779936f799` already found that whether a build holds a heap says nothing of who
calls a body, and inlined the close's turn where it has one caller. The same replacement asks each
of the twelve who calls it in the one place type, inlines each with one caller and deletes the cfg.

**Steps** (Ir a put at 8 B, against the step before; bytes of the pico DLL; d9 and c9 measure each):

| step | what | deleted | Ir (estimate) | bytes (estimate) |
|---|---|---|---:|---:|
| 7c-1 | the leg's send inlined in the pass: `Leg::send_to` and the leg's closure one body under `send_on_place` | the closure's frame (69 self, 128 B), `Leg::send_to`'s frame (65 self, 64 B) | -60 to -90 | -100 to -300 |
| 7c-2 | one numbers type | `TxNumbers`, `ConduitTxSn`'s impl, `as_numbers` | -5 to -15 | -200 to -600 |
| 7c-3 | the group's batch lent from a ring record: one lender | `OwnBatch`, `BatchLend`'s wire parameter | 0 | -500 to +500 |
| 7c-4 | the wire down to the socket half: one place type, no `dyn` | `PushIo`, `PlaceIo`, `Io`, `IoOf`, `as_body`, `wz_place_one_body` and its `inline(never)` | -40 to -70 (`push_within`'s frame, its spills) | -1,000 to -3,000 (the adapters, the vtables, the group's copy of the shims) |
| 7c-5 | the link's layers under the place: the twelve `cfg_attr` asked by caller | the cfg; the frames of each body with one caller | -40 to -100 | -200 to +800 |

The estimates are read from put-lines3 and the frames named there; the steps are judged by d9's runs,
written in the register row as each lands. 7c-1 is apart from the rest and walks first.

**7c-2, one numbers type.** A place's numbers are one type, `PlaceSn<T>` (sn.rs): the ring its
sender stated last and, for each conduit the place sends on, the counts of its two channels, each
read as its position on the ring. A link's place sends on its one conduit (`ConduitSn`, one row);
a group's on each conduit the group carries (`GROUP_SN_CONDUITS`): one where the build carries no
priorities, which every image the compared stack is measured against is, so a link's place and a
group's number their frames from the same type there, and one per priority under
`transport-qos`, where the place's body takes both as the counts' unsized form
(`PlaceSn<[[Sn; 2]]>`), so the body stays one. A count is held in the build's sequence word, not in
64 bits: masking a count of the word is the same ring walk, since every ring a build of 32-bit words
runs is at most 28 bits wide and `from_wire` keeps the low bits. Deleted: the trait `TxNumbers`
and its three implementations, `as_numbers` (both forms) and `ConduitTxSn`, with its tests moved
to `PlaceSn`'s. `MulticastTxConduits` stays what a JOIN is encoded from, filled from the place
(`SendPlace::advertise`), and is no place's numbers. RAM a place, in bytes, for a 32-bit and a
64-bit word:

| place | before | after |
|---|---|---|
| a link's conduit | 24 / 24 (`ConduitTxSn`: two `u64` counts and the ring) | 12 / 24 |
| a group's, no priorities | 12 / 24 (`TxSn`: a mask and two numbers) | 12 / 24 |
| a group's, priorities | 96 / 192 (eight `TxSn`, a mask each) | 68 / 136 |

**7c-3/4 as landed: the body compiled for its one place.** No measured image builds two places: the
four images and the twin library send to a group through the session's link actions
(`wz-capi-coop` `engine/group.rs` `GroupTx`'s `actions`), so each instantiates one place,
`SendPlace<RingLend, 1>` over `LinkWire`; the group's own place (`GroupTxCore`, `OwnBatch`) is
instantiated by the MCU shells alone (`wz-session-lwip`, `wz-mcu-multicast-e2e`) and by the coop
engine's tests, as the crates' sources read (d9's symbol list of the measured image is the check). The `dyn` one-body form was built for the pico DLL by its feature set alone
(`wz_place_one_body`), not by a second place in it. Deleted: `PushIo`, `PlaceIo`, `Io` and their
impls, `as_body` (both forms), the `wz_place_one_body` cfg and its five
`cfg_attr(.., inline(never))`; the body takes its place's lender and wire as one plain pair
(`IoOf { lend, wire }`), so each call it makes of them is the place's own and inlines where it is
made. Kept: `LinkLend::count` out of line, as each batch the body opens counts and the count
inlined at each was larger than the call. Left, and named as this replacement's residue: the
group's place of the MCU shells, a second instantiation of the same body (7c-3's one lender
moves it onto a ring record, after which `OwnBatch` and `BatchLend`'s wire parameter go).
 the audit below is the step's first deliverable).** A put in the
pico DLL takes two locks: its face's send place (`FaceSite::hold_send`, a `RawLock` in place) and
the conduit the push writes (`TxRoute::push` -> `take_conduit`). The DLL builds
`wz-session-core` without `tx-conduit-lock` (`cargo tree -e features`, before 7c-6 step 3b deleted it), so the conduit is
`R::Mutex<BatchTx>` (`transport_tx.rs` `type HeldConduit<R>`), which the cooperative runtime
makes `LockKind::Mutex`, on a host `wz_host_sync::in_place::Mutex`: a second `RawLock` with its
own lock and unlock, two of the eleven locked operations a put pays. The build's own words say why it
need not be one: without `tx-conduit-lock` "the session makes every send, its read's own among them,
under one transmit lock, as zenoh-pico does, and the conduit is a value of that lock's"
(the feature's note in `wz-session-core/Cargo.toml` then), as zenoh-pico's one transmit mutex
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc,`). In the
DLL that one transmit lock is the conduit's `R::Mutex`, and the face's place is a second lock above
it. The place does not exclude every other holder of the conduit: a send of a program reaches the
session's actions through its face's place (`direct.rs` `fn lend_actions`), but the read steps its
pump "with nothing of the session held" (`direct.rs` `fn walk`), and its step's own writes reach
the conduit without the place: the batch window's flushes and the dispatch's drains
(`session_actions.rs` `dispatch_network_message_in`, `flush_open_batch`, `flush_express`,
`try_flush_open_batch`), the session's periodic jobs, the link's end. The conduit's lock is what keeps
those apart from a put on another thread.

The structure: the face's place is the face's one transmit lock, as zenoh-pico's tx mutex is: every
write of the read's step that reaches a conduit takes its face's place for that write alone (not
across a record's callback, whose send takes the place itself and would find it held), and the
conduit is then a value of the place's (a cell the place's hold makes exclusive, no atomic of its
own, a debug build checking the hold). A put then takes one lock; the read pays a take of the place
on the writes it makes, which zenoh-pico's read task pays on its tx mutex for the same writes.

**The forms it is judged in.** The losing cells were measured (d9: the 8 B rate, ipc-8b, lc7c-run)
on the package's release recipe, the twin static library, whose recipe names `face-send-places`,
`reader-never-waits` and `prepared-group-puts`: there the conduit kept a lock of its own
(`tx-conduit-lock`, named by `reader-never-waits` until 7c-6 step 3b), each face keeps its own send place (`wz_face_places`), and the prepared
puts have a lock of their own (`Session::prepared_lock`). The completion is judged in that form.
The pico DLL (`wz-capi-pico-lib`) names none of the three: its form is the send lock's
(`wz_send_lock`, `wz_one_send_place` in `wz-capi-coop/build.rs`), the conduit has no lock of
its own (`R::Mutex<BatchTx>`), the prepared puts are read under the send lock and there is no
`prepared_lock`. The DLL is judged by the cells against zenoh-pico; each step of this replacement
records beside d9's run of the measured form that the DLL's did not grow.

`reader-never-waits` says the read waits for no link's ROOM, not that it takes no lock: a send in
this engine waits for room with nothing of the session or of any face held (`room_wait.rs`
`until_room`: "a wait under a face's place or the session's lock would hold up the read that
steps the link"), so a face's place is held for one pass's in-call write and no longer, as zenoh-pico's
tx mutex is. A read that waits for the place waits for one such write, never for room; the
conduit's own lock is there today only because the read reaches the conduit with nothing held, not
because a holder of the place waits on it. The read's step already names each write it makes that may
wait behind a send: `EventSink::sends(waits, step)` (`driver_loop.rs`), which the send-lock form
answers with the send lock (`direct.rs` `DirectSink::sends`) and the face form leaves at its default,
which runs the step with nothing taken. The step makes the face form answer it with the face's place,
waited for where `waits` and tried otherwise, the session's lock let go of first as the send-lock
form does (the place is taken before the session's lock).

**The audit** (the conduit's takers, `transport_tx.rs` and `session_actions.rs`, by their callers in
the coop engine; "place" is the face's send place, "send lock" the session's):

| # | taker (what reaches the conduit) | caller in the coop engine | held today, face form | held today, DLL form | after the step, face form |
|---|---|---|---|---|---|
| 1 | `TxRoute::push` (`take_conduit`), from `dispatch_network_message_in` | a program's send: a put's leg (`FaceLeg::send` under `FaceSite::hold_send`), an operation's write under its face's place (`wz_plans`), a callback's send (`lend_actions`) | place, then the conduit's lock | send lock, face tried, conduit's lock | place alone |
| 2 | the same, from the read's own sends: the answer of an Interest, what a face is owed (`Session::write_owed`, `write_told_of`) | the read's step | place (tried, reader-stops-for-room.md 6) | send lock | place alone |
| 3 | `drain_conduits` from `flush_express`, `flush_open_batch`, `try_flush_open_batch` and the dispatch's own drains | the program's send that ends a window or an express message (1); the batch window's steps (`batch_link`, under the session's walk of the faces) | place, or the session's lock and a try of the place | send lock | place alone; a window's step takes each face's place for its flush |
| 4 | `drain_conduits` and the KeepAlive (`send_owed_keep_alive`, `transport_timers`) | the read's step, through `EventSink::sends(false, ..)` | nothing; the conduit tried | send lock within the socket's timeout | place tried; one found held stays owed, as `SendWireError::HeldConduit` says today |
| 5 | `offer_kept` (`offer_kept_under`, `carry_link_intents`, `step_session`, `answer_peer_close`, `pace_link`) | the read's step, through `EventSink::sends(true, ..)` | nothing; the conduit waited for | send lock | place waited for, one in-call write at most |
| 6 | `offer_kept`, `write_owed_now`, `close_turn`, `end` (`FaceWire`, `faces.rs`) | a holder of the place carrying out what was left to it | place | send lock | place alone |
| 7 | `keeps_chain_for`, `kept_chain_sent`, `room_is_owed` (`promise_frames`) | a put's passes (`passes_over`), the wait's answers (`engine.rs` `answered`), `try_session` | place (or a try of it) | send lock | place alone |
| 8 | `start_at` (`reseed_tx_sn`), `abort_lent_batches` and `reset` (`reset_for_reopen`), `move_lent_batches_off` (`vacate_link`) | the open and the placing of a link: the place is taken before the session's lock as a placing takes it (`direct.rs` 8) | the placing's hold | the placing's hold | place alone |
| 9 | `send_close_with_reason` from `refuse_link` (`drive.rs` admission) | the read's step, outside `EventSink::sends` | nothing | nothing | to be moved under `EventSink::sends(true, ..)`, as `answer_peer_close` is; until it is, the step is refused |
| 10 | `advertise` (`send_join`), `end_behind`, `send_message` (group) | a group's row, under the group row's place | group's place | send lock | unchanged: a group's place is the group's conduit's one holder |
| 11 | `next_outbound_frame_sn` (`mint`), `batch_staged_messages` | no caller in the coop engine | - | - | - |

**The order of the locks** is a rule of the hierarchy, not of each caller: the reader's seat, a face's
read slot, a face's send place, the session's lock, in that order (`HoldRank`, `wz-runtime-coop`
`sync.rs`): no lock of an earlier rank is waited for under one of a later rank. A debug build on
`std` keeps each thread's holds by rank (`RankHeld`) and fails at once on a wait for an earlier rank
made under a later one; the step's take of the place in `DirectSink::sends` is marked at its rank
as the send-lock form's `send_held` is, after the session's lock is let go of, so a reach left under
the session's lock fails every debug test that walks it.

The read of the read's own writes, made: the session core's step names every write it may make
behind a send through `EventSink::sends` (`drive.rs` `step_session` and its KeepAlive and pacing,
`transport_timers.rs`, `offer_kept_under`, `answer_peer_close`), and `refuse_link` alone writes
outside it (row 9). The KeepAlives and declarations the engine's own turns send
(`keep_alive_judge.rs` `OnLease`, `replay.rs` `ControlMsg`, `batch_link`) are `SendTo`s sent through
each face's place (`engine.rs` `send_through`: the held place, or a try of it), so their
`driver_loop::Unread` sink is right: their caller holds what their sends are made under. A peer's
Interest is answered under its face's place, tried, taken before the session's lock
(`direct.rs` `answer_link_interest`), and its burst's drain (`end_burst`) runs under that hold. A
reach found later outside `EventSink::sends` and outside a hold of the place is moved under one, or the
step is folded.

Invariant line at the conduit: "the conduit is written by a holder of its face's place alone", with
a debug assert of the hold (`FaceSite` already knows its holder). Deleted: the conduit's lock and
unlock a put (2 locked operations) and `tx-conduit-lock`'s `OwnLock<BatchTx>`; RAM: the conduit's
`RawLock` (8 B a conduit) goes and nothing is added (the place's hold is the proof). The step's first
commit moves `refuse_link`'s Close under `EventSink::sends(true, ..)`, with a test that the refusal's
Close and another thread's put on the same face do not interleave on the wire.

In the DLL form the same step is "the conduit as a value of the send lock": rows 1 to 8 already run
under it, row 9 is the one reach to move, and the conduit's `R::Mutex` is the redundant pair.

**7c-8, the prepared puts read with no lock.** `prepared_lock` (`engine.rs`, an `in_place::Mutex<()>`,
8 B) guards the slots of `HeldPuts` (`filter_verdicts/held.rs`): a take keeps a put under the
session's lock and this one (`keep`, `keep_group`), a bare put reads its slot under this one alone
and copies its leg and its faces out (`put_prepared`), letting it go before any face's place is
taken; `forget_all` clears the marks under the session's lock alone. It is not needed while a place
is held, and zenoh-pico reads a publisher's facts under no lock. The structure: one sequence word for
the whole table (writes are rare and the session's lock already orders them, so one word suffices and
a read retried for another slot's write does not happen in the measured scene). Reader: an
`Acquire` load of the word, odd answers `None`; the slot copied as words with relaxed atomic loads;
an `Acquire` fence and the word loaded again, a change answers `None`; `None` sends the put by a
take, as a slot not marked does. Writer (under the session's lock): the odd value stored, a
`Release` fence, the slot written as words with relaxed atomic stores, the even value stored with
`Release`. The slot is held as words, its fields put in and read out by name, so no padding byte is
read as a word (`FaceSlots`' unwritten words are not copied: only `used` of them). The model
checker's `at_slots` assertion goes with the lock. Test: a deterministic step test whose read lands
between the writer's odd store and its even store answers `None`, and after it the kept put. RAM: the
8 B lock goes, the word (4 B) comes: no growth. Deleted: `prepared_lock` and its 2 locked operations a
put.

**Completion.** 7c is complete when a put's send is one body over one place type as above, every
body named deleted is gone, RAM does not grow, and a stream of 8 B puts goes at least as fast as the
compared stack's. d9 split main's 8 B (`fc4d44604c0`, the publishing thread, pc6): the batch (145
messages a write) and the waits are the same on both sides, and the receive is cheaper on wz, so the
sending thread's cycles a message set the batch's period. A message costs 573 cycles against 306:
1,637 instructions at an IPC of 2.89 against 1,318 at 4.22. Of the 267 cycles more, 192 are cycles
the dispatch stalled on a full store queue (0.3 on the other side): wz issues 361 stores a message
against 193, about 290 of them to the stack (arguments and answers passed as structures on the stack,
registers saved by large frames), and 10.8 locked read-modify-writes against 6. Cache misses and
mispredicted branches are not the cause (0.7 and 0.14 a message). The 8 B cell is therefore the
send's, and its condition is cycles, not instructions: `I_send / IPC <= 306`. At today's IPC a
message may cost at most 884 instructions; at the compared stack's, 1,291. Matching the instructions
alone leaves 1.45 of the cycles (d9). The replacement answers both terms, each with a count d9 reads
at every step beside the Ir:

1. Stores a message at or under the compared stack's (193). Paid by the steps that build no passing
   structure and use each value where it lies: the push's arguments to `push_within` (built on the
   stack by `TxRoute::push`, 7c-4), the `PushWire` that `KeptLeg::send_as` builds for
   `put_written` (7c-4, with the push one layer), the `Self { .. }` that `put_written` builds
   (transport_tx.rs, 7c-4), and the copy of `UnheldLegs` the first pass made for the wait (7c-1c).
2. Locked read-modify-writes a message at or under 6. Each of wz's eleven, why a put takes it, and
   the step that deletes it where it can go, against zenoh-pico's put (its session's count taken and
   given back, `vendor/zenoh-pico/src/api/api.c` @ `_z_session_weak_upgrade_if_open(&pub->_zn)`,
   and its transmit mutex taken and let go,
   `vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc,`):

| # | where | what it holds for the put | the compared stack | step |
|---|---|---|---|---|
| 1, 2 | `DynCount::retain_live`, `DynCount::release` (wz-own count.rs) | the engine held for the put's length (`EngineHold::hold_at`, engine/hold.rs), so a close on another thread cannot free it under the put | pico's session count, the same two | kept |
| 3, 4 | `FaceSite::hold_send`, `SiteSend::drop` (wz-runtime-coop faces.rs, `RawLock`) | the face's send place: the one transmit lock of the face | pico's transmit mutex, the same two | kept |
| 5, 6 | `TxRoute::push` (the conduit's take), `RawLock::unlock` | the conduit's lock, taken under the face's place | none | 7c-6: the conduit a value of the face's place, the read's writes under the place (the audit above) |
| 7, 8 | `RawLock::lock`, `RawLock::unlock` | `Session::prepared_lock`, around the copy of a kept put's leg (`put_prepared`); in the DLL form the session's send lock (`send_held`) in its place | none for the copy; the DLL's send lock is zenoh-pico's tx mutex | 7c-8: the kept puts read under a sequence word; the DLL's send lock kept |
| 9 | `TxHalf::try_hold` (stream_link.rs, `fetch_or`) | the link's send half, held to write the record the push filled | none (pico's write is under its transmit mutex) | 7c-5: the half's hold folded into the place's, one hold a send |
| 10 | `StreamFlow::owes_held` (`xchg`) | what the ring owes its stream, read and cleared at the hand-over | none | 7c-5, with 9 |
| 11 | `Session::chain_sender` (`lock xadd`, room_wait.rs) | a name for the put's sender, minted for every put so a chain its link cut is gone on with by the same sender | none | a name minted when a chain is cut, not for every put: an 8 B put cuts none |

Completion count of the locked read-modify-writes, the measured form (face places, `reader-never-waits`):
d9's 9.03 a message, less the conduit's pair (7c-6, 2), `prepared_lock`'s pair (7c-8, 2) and the
sender's name minted for every put (7c-7, 1), leaves about 4 against the 6 the condition allows:
`DynCount`'s pair and the face's place's pair, which zenoh-pico pays as its session count and its tx
mutex. The table's rows add to 11 against the 9.03 d9 counted, so which of rows 9 and 10 a message
still pays is read from d9's count of each locked instruction at every step. In the DLL form the third pair is the
session's send lock, zenoh-pico's tx mutex, and stays; the DLL is judged by the cells against
zenoh-pico, each step recording that it did not grow.

The IPC each step wins is measured with its Ir: d9 reads stores, locked operations and cycles a
message on the publishing thread beside callgrind's Ir.

### 12.7 LC-K: a publisher's write that names nodes or asks a report, sent from its kept plan

A publisher's put that names a list of nodes, or asks what became of it on each link, had options made
of it and went the general way: the options judged, the session taken, the faces walked and a leg
built for each, at every put. The kept plan already holds what that work finds, for every face the
publisher reaches. What the plan does not say is each face's node and slot, which the face's own words
say.

**What it is measured against.** Sixteen puts gathered in one batch, instructions and first-level
misses, wz against the reference, main 98c14191105:

| cell | instructions | misses |
|---|---:|---:|
| a delete with a report | 75,770 / 49,586 | 3,407 / 907 |
| a put to one node of four, chosen | 115,477 / 114,450 | 3,102 / 1,875 |
| the same with a report | 120,677 / 114,994 | 3,381 / 1,876 |

**What pico does.** Nothing of the two asks: its put goes to every peer
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg(`), and
answers one code for all of them. So the bound is a bare put's body and, for each face, one comparison
of a node and one entry noted.

**The structure.** The write states its asks beside its levels and its body (`WriteOwn::asks`, one word,
empty for a write that asks nothing). `put_prepared` reads them once, after the plan is read and before
the kept put is made: a face the list does not name is dropped from the send (`Session::narrow_kept`),
and each face left has its entry noted before any is sent, so the report's order is the general way's. A leg settles its entry as
the general way's does, by the same two bodies (`ReportedLegs`), and reads the report off the kept put
itself (`KeptPut::beside`), so a leg is handed down as two words whatever is asked. The plan is kept
for every face the publisher reaches, never for the faces of the list that made it. A set sent to all of
its nodes or none is judged before anything is sent and goes the general way, as does a write of an entity declared for
one node.

**What it deletes.** Little, and said so: the options made of a publisher's put for these two asks at the
pico door, and `WriteStatements::states_levels_alone`, whose question `goes_by_plan` asks. The general way
stays for a session's own puts, a set, a group and an attachment stated beside the write.

**What it costs a put that asks nothing.** The word of its asks read once, the place of a report written
once and read after each send (LC-K2; the first step carried the report in each leg by value). The kept
put lies in the frame of the call that sends it, made there of its head, its payload and its body
(`HeadPut::of`, `HeadPut::saying`, `KeptPut::of`), so nothing is handed to a body that calls its sender
back (LC-K3). **RAM:**
one byte a face for its link's slot, in room the row's alignment leaves, in a build with `link-sets` alone.

**What a pair's count costs a put (LC-K6).** A key expression's declaration and the message made on it
leave in one frame, and a frame lost loses both. The sender said so in a word of its own beside the
message, which every put then moved to its place, stored there and read back: six instructions a put,
for a message that is never a put. The word is one of three a message can be to its frame, and no
message is two of them: alone, a reply its link's read holds, or a pair. So it is said in the byte that
already went to the place for the reply (`Rides`), and the place asks it of the message in hand and
keeps nothing of it. What this deletes: `OutboundMessage::pair`, `PushOn::pair`, `PlaceMessage::pair`,
`BatchLoss::pair` with `BatchLoss::adds`, and the bound on a count of messages that no batch can
reach. RAM: the place's record is one byte less where the count is built, before its alignment.

**What the byte is read by (LC-K7).** The byte's first form had no order of its bits, so each read of it
was a comparison: three instructions and a spill for the count of a message's frame, two conditional
moves for its window, and the count again for the sender's own losses. Sixteen bare puts in one thread
rose by 67 for it (`ea55cee4d65` to `711fe75e13b`), where its step had estimated a fall of 95, and one
cell that was ahead fell behind: `put-gathered-reset`, 20,193 to 20,260 against 20,200. The lowest bit
now says whether the hold of the replies takes the message and the bits above it count its messages, so
the hold's question tests one bit and the count is one shift. The sender's own count is asked only where
its message was lost. The conduit of a message and what it is pushed on (`Conduit`, `PushOn`) state the
order of their fields, so the channel and the ride are handed on as one word whatever values a field has.
`put-gathered-reset` was measured at 20,125 with it, ahead again.

**What a put hands on is read as it was written (LC-K8).** A value stored in pieces and loaded whole makes
the load wait until the pieces reach the cache: about a dozen cycles each time, and a bare put did it
twice. The head of a kept put went from its slot's words into the fields of an enum, four stores, and
`Session::publish_kept` loaded the first eight of its bytes at once. The hold of a face's place came back
from `FaceSite::hold_send` through memory as three words, and `Session::legs_unheld` copied it to its own
frame sixteen bytes at a time. Now the kept put keeps the slot's words as they are (`Kept`), its head is
laid from them where it is handed on, and its faces' lists are read beside it, so the rest of it needs no
frame. A send held as a value (`SiteSend`) names the place by its site and keeps the hold as its mark
alone, two registers' worth, checked as the build is made; its drop hands both to one out-of-line body.

A write's own quality was solved twice: the door read the stated members into fields, and the engine
asked the fields again whether they are plain. The door now lays what is stated over the publisher's word
as bits (`StatedLevels::over`), the word goes to the end, and it holds the byte the wire carries, so the
plain way reads that byte and nothing decodes the word between.

| a put in an open window, one thread | instructions | stores |
|---|---:|---:|
| bare | 951.8 to 890.8 | 211.9 to 189.9 |
| with a priority of its own | 1,755.8 to 1,556.8 | 359.9 to 334.9 |
| stated express | 2,976.2 to 2,787.2 | 604.1 to 579.1 |

Counted by stepping the processor through sixteen puts of a paired session over the program's transport, in
the features the package's one-thread library of a peer is built with; the program's own part is in both.

**What the lines of LC-K to LC-K6 are.**

| | added | removed |
|---|---:|---:|
| product code | 740 | 312 |
| documentation comments | 178 | 67 |
| tests | 610 | 132 |

LC-K is 471 of the 740 and 70 of the 312: the asks of a write read beside its kept plan. The steps after
it are 269 and 242, each a body written in place of another. No body stood for a middle step alone: every
name they made is called.

### 12.8 LC-K9, LC-K10: a kept plan under a key-id dictionary and a filter for each peer

A publisher's put is sent from its kept plan only where one stands, and two deployments never had one: a
session that names its keys by the ids of a dictionary its peers share, and one that sends each put to the
peers that declared a match alone (`write-filter-scope = link`). A session with both decided every put
anew: who is reached, by a walk of each peer's subscribers, and how the key is named, by a search of the
dictionary for each link.

**The name is the links' (LC-K9).** The plan was kept where every link named the key as the session does,
which a dictionary's id is not. It is now the name the first link the put goes to gives the key, kept
where every other such link gives the same: the session's declaration its peer was told, the dictionary's
id and an id of the build's key table are one case. A link the put does not go to is not asked. The head is
made of that name as the plan is kept, so the filter's row keeps none.

**Who is reached is the plan's (LC-K10).** A kept put already held the faces its take found, and every
kept put is forgotten as a peer declares, retracts or ends its first declarations, as a link moves and as
a filter is lifted (`Declarations::write_verdicts_at`). The filter for each peer stood outside that by one
condition (`FilterMatch::stands_kept`), which is deleted: a filtered put and one that goes to every face
take the same way.

**A refusal is kept too.** Links that name a key apart, or by no one id, keep no plan, and each put asked
them all again. The answer stands as long as the links do, so it is marked beside the kept puts
(`HeldPuts::name_apart`) and forgotten with them. A link that could not be asked, or owes its peer the
key's declaration, is not marked: the next put finds it otherwise.

| cells of 57 of a gathered put that lose | threads | one thread |
|---|---:|---:|
| the dictionary and the filter for each peer | 37 to 1 | 56 to 1 |
| each key declared, and the filter for each peer | 36 to 1 | 38 to 1 |
| neither | 0 to 0 | 0 to 0 |

Sixteen gathered puts with both, threads: 74,155 to 18,331 instructions, and to four peers 195,806 to
50,366. Over `11ab118b5ea`, at `4ab71116b5a`. The cell that still loses is `put-gathered-fan-publisher-to`,
a publisher declared to one node: its puts are decided anew under every form, 131,681 against 101,467
with threads and 130,105 against 81,658 in one, and with neither they rose by 272 and 432. **RAM:** one bit
a filter's row in a build that keeps puts.

**A publisher for one node keeps its put too (LC-K11).** Its row was refused a plain way in three places,
as a plain write went to every face. It no longer does: who is reached is read off the row's node as off a
filter's match, and a kept put holds the faces its take found. The three refusals are deleted, the way it
is declared with, the way stated after and the bit of the filter's word. The one plan that does go to every
face, the row's own where no put is kept, is made for no such row. The session's own subscribers no longer
turn its put away from the plain way: none of them is handed one node's put.

| `put-gathered-fan-publisher-to`, instructions | threads | one thread |
|---|---:|---:|
| neither | 71,723 to 19,227 | 70,118 to 18,022 |
| the dictionary and the filter for each peer | 131,861 to 19,317 | 130,253 to 18,109 |
| each key declared, and the filter for each peer | 124,805 to 19,317 | 123,197 to 18,109 |
| the reference, in its default form | 101,467 | 81,658 |

Counted at `3e251007fc2` over `f843e6a4197`. The other 336 values of the gathered puts are as they were.
