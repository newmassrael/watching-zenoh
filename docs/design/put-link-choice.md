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
place.** Today the conduit keeps a lock of its own (`tx-conduit-lock`) because two takers share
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
| a link's life | `abort_lent_batches`, `move_lent_batches_off`, `write_close_on_this_link` | `reset_for_reopen`, `vacate_link`, `del_link` | the session's owner | as above |
| the stats | `batch_lend_counts`, `fragment_lend_counts`, `frame_lend_counts`, `batch_staged_messages` | coop's stats read (`engine.rs` @ `(actions.batch_lend_counts(), actions.frame_lend_counts())`) | any | a try of the place, or the counts kept outside the conduit |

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

### 12.1 The finished structure: one put, one body, to its frame

Measured by d9 (callgrind, the sending thread, from the put's door to the `sendto` it ends in;
perf stat raw counts, the sending thread's user instructions a message):

| | wz Ir a put | reference Ir a put | wz user instr | reference user instr | IPC wz / reference |
|---|---:|---:|---:|---:|---:|
| 8 B | 1,997 | 1,323 | 2,099 | 1,337 | 2.90 / 3.35 |
| 64 B | 2,018 | 1,477 | 2,128 | 1,496 | 2.73 / 2.85 |

70% (8 B) to 87% (64 B) of the user cycles a message costs over the reference is instructions, so
the target is the count: **at most 1,323 Ir a put at 8 B and 1,477 at 64 B**, -674 and -541 from
here. The kernel's share is the same on both sides.

The reference spends it in one static send path (`transport_tx_static_until_accepted`, 418 self),
its frame append (202), the put's row (124) and three lock calls (160). wz spends it in layers,
each with its own prologue, spills and moved arguments:

| layer (self Ir, 8 B) | what it is | folded by |
|---|---|---|
| `write_family` 181, `publish_stated` 75, `publish_filtered` 13, `z_publisher_put` 25 | the capi-pico door, its options and statements read for a bare put that has none | LC-6f |
| `put_on_links` 148 (with `put_on_faces` inlined in the DLL) | the doors' one body, the take and the faces reached | LC-6b |
| `legs_unheld` 89, its closures 58 and 86, `walk_lent_legs` 194 | the walk of the faces' legs, each under its face's send place | LC-6c |
| `send_as` 84, `put_by` 144, `dispatch_network_message_in` 212 | a leg's send: the Push's form, the gate, the message made and dispatched | LC-6d |
| `CoopRuntime::write` 88, `TxRoute::push` (LC-5a), `push_within` 92 | the conduit's take and the place's write | LC-6e |

The finished structure: a bare put of a publisher whose plan stands is one static body from the
door to the place's write: the filter's word, the session's take, the one face the plan reached
(a loop only where the build has more than one), the head the plan kept, and the frame appended
under the conduit's lock. Every layer above is either that body or a cold path beside it (a put
with options, more faces than one, a face with no room, a link that rewrites its keys).

The measured put is a kept plan's: `put_on_links` reads the plan (`put_prepared`) and sends its
legs (`legs_unheld`); `put_on_faces` runs only on a take, so folding it moves no Ir of this put.
The door and the walk are 423 and 536 at the core measured above; at lc5c (51292015f98) they are
308 and 408, and the change between the two is d9's to bisect. Each step is judged against its own
base's measure. No line of either is large (8 to 24 Ir): the cost is the frames (about 15 Ir a
function, some 105 over the seven), compares and branches, and spills.

| step | deletes | Ir a put (8 B), estimated | measured |
|---|---|---:|---:|
| LC-6a | `kept_head_on`, its closure, `SessionLinkActions::kept_head` | 0 (once a way) | pending |
| LC-6c | on every pass of a put's legs: its `on` closure called through `dyn LentLeg`, the frame of `walk_lent_legs`; every pass one body (`unheld_pass`) with the walk and the leg inlined in it, `legs_unheld` one body. Left to delete at the finished replacement: `walk_lent_legs`'s `dyn` walk, taken by the promise passes alone (`promise_faces`, `send_under_promises`) | -100 to -200 | |
| LC-6f | the door's side calls made one judgement: `::of` 36, `take_moved_bytes` 30, `targets_admitted` 17, `retain_live` 14, the two drops 19 (116 at bd94d430850), and `publish_stated`, `publish_filtered` on a bare put: the door reads its publisher's way and calls the one body | -150 to -250 | |
| LC-6d | `dispatch_network_message_in` and `put_by` on a kept put's path: the kept head and the payload go to the conduit's take with no `OutboundMessage` made; `SiteSend`'s drop (70) and `leg_place_of` (32) on the walk's face | -150 to -250 | |
| LC-6e | `CoopRuntime::write` as a layer: the place's append in the take's body | -40 to -80 | |
| LC-6b | `put_on_faces` as a body of its own (the take's path; no Ir of a kept put) | 0 | |

Together -440 to -780 against -674 (8 B) and -541 (64 B): the low end does not reach the
reference, so each step is measured (Ir a put, both sizes, and the four images) before the next
is cut, and the estimate of the steps after it is restated from what it measured.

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
| `WriteFilter::publish_stated` | its life check into the plan's standing (below), its bare-or-options choice into the body's plan read | 6e-3 |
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

Order: 6e-3, then 6d's form, then the push layer; each measured by d9.
