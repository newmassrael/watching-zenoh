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
after the first. Per-line counts are asked of the coordinator (section 10); the column "moves"
says where each piece of the choice belongs.

| function | Ir | what the put does there | moves |
|---|---:|---|---|
| `SessionLinkActions::dispatch_network_message_in` | 231 | the deferral flag; the conduit's band (`conduit_priority`, the QoS read); the payload class; the gate and the link's frame budget and number ring (`negotiated_tx_limits_for`); the reassembly bound; the deadline chosen among five forms; the lease bound of a message that may not be dropped; the barrier halves of a control message; how the conduit is taken; the answer matched | the budget, ring and bound to the link's settling (LC-1); the band, deadline and take to the keep (LC-4); the gate stays, one load |
| `Session::walk_lent_legs` | 205 | every row up to the last held one walked (`PumpRows::walked_at`), each asked whether the take reached it (`reached_by`) and whether a blocking send waits on it (`BehindWaiters::drops`) | the faces named by the kept set's bits alone (LC-2) |
| `Session::put_on_links` | 148 | the router form asked; whether the put drops (`drops_put`); the kept slot read under the puts' lock; the key named; the put's body built again from the kept facts (`prepared_body`); the reached set copied | the body read as kept, not built (LC-4) |
| `SessionLinkActions::put_by` | 143 | the form asked of the parts; whether the link rewrites keys; the QoS made; the stats class; the Push's writer; its size worked out; the stage; the message made; the room asked of the owner (`asked_pass`) | the form, rewrite and size of a kept head to the keep (LC-4) |
| `Session::legs_unheld` and its closure | 89 + 92 | a sender's name minted (`chain_sender`, an atomic add a put); the pass's closure; the first-pass questions that a first pass answers with no (`passes_over`, `kept_before`); the leg's fate noted | the first pass called by its put, its questions gone (LC-3) |
| `SendPass::new::call` | 58 | the thin callback the first pass is called through | deleted: the put calls its first pass (LC-3) |
| `SiteSend::drop`, `faces::told_owes`, `owes_held` | 32 + 23 + 8 | what the write left owed, told to the face | the link lane's (`LNK`), not this one |
| `FaceSite::hold_send`, `Session::leg_place_of` | 18 + 14 | the face's place tried | stays: zenoh-pico's transmit lock |
| `DynCount::retain_live` | 24 | the link's session lent by a count | stays |
| `BlockRows::row` | 10 | a row of the walk | gone with the walk (LC-2) |
| the link's sender named and named back (`LinkLeg::send_to`, `set_chain_sender` twice) | in `send_as` | the leg's sender written on the link and restored | named once for the put (LC-3) |

## 4. Where each piece of the choice belongs

| fact | known when | read today | after |
|---|---|---|---|
| the link's frame budget, number ring and reassembly bound | the link is settled (`settle_tx_limits`) | each message: `negotiated_tx_limits_for`, `max_reassembly_bytes`, then `frame_by` and `on_ring` on the place under the conduit | written on each conduit's place once, when the link is settled; a message reads none (LC-1) |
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

| step | what | deletes | estimate, Ir a put |
|---|---|---|---:|
| LC-1 | the link's limits written on its conduits' places when it is settled | the per-message reads of `negotiated_tx_limits_for`, `max_reassembly_bytes`, `conduit_priority`; `FrameEmit`'s `mtu`, `sn_mask`, `max_reassembly_bytes`; the calls of `frame_by` and `on_ring` in `TxRoute::write` | -60 to -100 |
| LC-2 | the faces of a put walked by the bits of its set | the walk of every row in `walk_face_legs` and `reached_by` asked of each | -120 to -160 |
| LC-3 | a put's first pass called by it | `SendPass` and its `call`; `until_room`'s first-pass arm (its callers hand the first pass made); the per-leg naming of the sender | -90 to -130 |
| LC-4 | a kept put's riding facts read as kept, one put body from the door to `put_by`, with `ONE-put` | `prepared_body`'s rebuild, `drops_put` on a kept put, the form and size asked in `put_by` of a kept head, `send_as`, and `ONE-put`'s deletes (section 9) | -100 to -150, and A's share of `ONE-put` |
| LC-5 | the conduit reached by the holder of its face's place | `TxRoute::push`'s try on that way, `SenderInside` there | -50 to -80 |

Together -420 to -620 a put: from 2,137 to some 1,520 to 1,720 (1.13 to 1.28 of the reference).
C alone from 1,101 to some 650. The order is LC-2, LC-3, LC-1, LC-4, LC-5: the first two touch one
crate each and are the largest.

## 8. What each step must show

Each step lands with its size verdict at or under zero in the four images (the ruling of
2026-12-19), its Ir a put measured by the same paired run, RAM unchanged. The completion table of
the ruling of 2026-12-18 needs the bytes the deleted bodies link today, by image; they are asked of
the coordinator, and LC-2's spike measures the new walk before the next step.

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

1. The per-line annotation of the run (`callgrind_annotate --auto=yes` over the sources of the 17
   functions), and the names and lines of the reference's twelve functions under C.
2. The linked bytes of each body section 7 deletes, by image, for the completion table.
3. Answered: `ONE-put` is taken into LC-4's step (section 9).
