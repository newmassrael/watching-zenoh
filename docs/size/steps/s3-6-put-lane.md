# S3-6: the put lane

Status: design, 2026-12-12. The coordinator chose the direction on 2026-12-12 from the reading of
section 1 (the bytes written are even; what loses is the decision every put makes again) and set
its conditions: invalidation by structure, one write body, a fixed lane with no heap, the owners
read against `docs/c-abi-architecture.md` section 5 item 6, and each step measured on put,
receive and multicast put. Nothing here is built or measured yet beyond section 1.

## 1. Where a put loses to zenoh-pico

The host opprofile of base `185189c651` (2026-12-11, tcp, 8 B, one face, `PICO_CMP_OPPROF_INCLUSIVE=40`):
instructions per put, self, each function given to the body that does its work, the run of 12,000
less the run of 2,000 over 10,000. zenoh-pico (P) 2,541.0, wz (W) 2,852.9.

| body | P | W | W - P | the largest functions (W; P) |
|---|---:|---:|---:|---|
| session: decide and walk the faces | 135 | 789 | +654 | `put_on_links` 266, `legs_after_take` 245, `send_prepared` 104, `LinkLeg::send_as` 70; `_z_write` 74, `_z_send_n_msg` 52 |
| transport: dispatch, batch, slot | 684 | 901 | +217 | `push_within` 200, `dispatch_network_message_in` 193, `RingLend::lend` 104, `TxRoute::write` 92, `send_batch` 78; `_z_wbuf_*` 420, `_z_transport_tx_send_n_msg` 117 |
| link: the socket's write | 181 | 288 | +107 | `StreamFlow::hand_over` 104, `wait_for_room_lent` 51; `_z_link_send_wbuf` 70 |
| the message's encoding | 347 | 369 | +22 | `push_as` 97, `write_wire` 65, `send_push_at` 59; `_z_push_body_encode` 79, `_z_zint64_encode` 69 |
| door: API, sample, key, bytes | 526 | 272 | -254 | |
| call stubs | 206 | 14 | -192 | |
| heap | 132 | 0 | -132 | |
| locks | 176 | 66 | -110 | |
| harness | 154 | 154 | 0 | |

The bytes a put writes cost the two sides about the same. wz loses where each put decides again
what was already decided: the session walks its faces through the checks of a general fan-out
(the row's way, the put's body and leg made, the waiters ahead, the declarations owed, the face
marks, the chain kept, the answer, whether the link was reached by the take), and the transport
asks six layers in turn (`send_as`, `push_as`, `send_push_at`, `dispatch_network_message_in`,
`TxRoute::write`, `push_within`) the gate, the form, the stats class, the size, the deferral, the
drop flag, the priority clamp and the batching of a conduit whose answers did not move.

## 2. The structure

A put whose decision has not moved since it was made writes its bytes and nothing else. The
decision is made once, kept in a lane, and every write that could move it makes the lane stale by
construction.

This is not a planned lane laid over the walks that are (refused by S3-5): the lane replaces the
walk. Every put is written by the lane's one body (2.3); a put whose lane is stale or not kept
builds its lane first and then takes that same body.

### 2.1 What a lane holds

A lane is the `PreparedPuts` slot of the publisher's write filter row
(`wz-session-core` `filter_verdicts`), widened: fixed size, no heap, one per row
(`FILTER_ROWS`), read by a put with nothing taken under its `seq` word as today.

- the epoch it was built at (2.2);
- the Put's head (`PutHead`, as today) and the key's text;
- the faces it writes (`FaceSlots`, as today), and for each the face's place and the
  conduit's dispatch plan (2.4): priority, reliability, express, droppable, stats class, batching;
- whether the session's own subscribers take the put (so a put no local subscriber wants
  does not ask).

A put by options, or one whose row keeps no lane, builds a lane of the same type on its own
stack: one type, so one write body.

The MCU form keeps the same lane with one face (`WORDS` of its face count), in the same fixed
row table of the session's region.

### 2.2 What a lane stands on: inputs checked where they move

Built (`crates/wz-session-core/src/rising_count.rs`, `crates/wz-capi-coop/src/engine/push/deciding.rs`):
a lane is invalidated where what it stands on moves, once, by the hold that moved it, and not
checked at each put.

| lane | stands on | made stale by |
|---|---|---|
| a write filter's plan, read under the session's lock (`decide_put`) | the faces' links (`LinkSupervisor::generation`), their peers' declarations (`MatchingRead::written`), the session's own subscribers (`LocalSubscribers::epoch`) | the let-go of a hold that moved one of them, which forgets every plan in the verdicts' walk (`publish_verdicts_at`) |
| a prepared put, read with nothing held (`Session::put_prepared`) | being kept in its row's slot | the same let-go, which forgets every prepared put kept (`PreparedPuts::forget_all`, a walk of the kept slots alone) before the lock is let go of |

Each count is a `RisingCount`: made at zero, moved only by `wrote`, which adds one (a `u64` that
does not come back to zero in a session's life; a debug build asserts it), so a count read equal
is no write since. The let-go reads them already, to know whether to publish the verdicts, so the
check costs a put nothing.

A plan is read at the start of its take, before anything of the session is read or written under
it, so no write of the same hold falls between the plan's last forgetting and its read. The types
hold this: the decision reads only a `Fresh` take, which only a take of its own makes and which
hands nothing of the session out until the put is decided, so a write and then a decision under
one hold does not compile.

A prepared put is read under its slot's sequence word, so a put that reads one the let-go has not
forgotten yet is ordered before that let-go: the linearization point of the lane is the release of
the hold that built it. The forgetting costs the let-go the puts kept and costs a put nothing. The
lock is not reentrant and no callback runs under it, so no put reads a slot on a thread that holds
the session (a debug assertion says so).

### 2.3 One write body

`write_lane(lane, payload) -> per face: sent | no room | dropped`: for each face of the lane, the
face's place lent its slot, the frame's sequence number, the head, the payload's length and the
payload written, and the slot sealed (2.4). Nothing in it decides.

- A put whose lane stands calls it once.
- A put whose lane is stale takes the session, decides (`decide_put` and the face walk's checks:
  the waiters ahead, the declarations owed, the faces a take reached), builds the lane into its row
  or its stack (the faces a decision holds back are left out of the lane's faces and answered as
  no room), lets the session go and calls the same body.
- The passes of a put that found no room (`until_room`) call the same body on the faces left.

So the checks of `legs_after_take` leave the write: each becomes either a fact a lane is built
from or a watched table whose change makes it stale.

### 2.4 The transport part

The dispatch plan of a conduit (2.1) is what `dispatch_network_message_in` and the five layers
above it work out for each put today. The lane keeps it; the transport's one function
(`transport_tx`) takes the place's slot and the plan and writes the frame: no trait object
encoder, no size closure, no gate or stats class asked again. The batching window and the
fragmentation of an oversize payload stay the transport's, entered from that function where the
plan says so.

### 2.5 The link part

A slot sealed on a stream whose ring holds nothing unwritten is written by one call to the socket,
with no hand-over through the ring; only what the socket did not take is published to the ring.

## 3. Owners

Read against `docs/c-abi-architecture.md` section 5 item 6:

| part | owner | crate today | there |
|---|---|---|---|
| the lane (which faces, the head, the key, local subscribers) | L3 | `wz-session-core` `filter_verdicts` | "which faces a publish goes to" |
| the counts (`rising_count`) | L3, counted by L2 and L3 where each table is written | `wz-session-core` | the routing facts are L3's |
| the dispatch plan and `write_lane`'s frame | L2 | `wz-session-core` `transport_tx`, `send_place` | "a face's send state" |
| deciding a stale lane (the session's take) | L3 | `wz-capi-coop` engine, moving with phase 4 | 6c: L3's routing names the faces |
| the place's hold, the waiter lines | L0 | `wz-capi-coop` engine (`LinkRooms`) | "the waits of `LinkRooms`" |
| the socket's write of a sealed slot | L0 | `wz-runtime-coop` `stream_link` | the driver |

## 4. Tests

- **The table.** One test makes each kind of write a prepared put stands on through the engine
  and asserts the put kept before it is not sent as prepared after the hold that wrote lets go
  (`every_write_of_a_table_a_prepared_put_reads_makes_it_stale`).
- **The two schedules.** A hold that writes what a plan stands on leaves none for the put after
  it (`a_write_in_a_hold_leaves_no_plan_for_the_put_after_it`; a decision after a write in the
  same hold does not compile), and a put after another thread's hold that wrote, under every
  schedule the model checker runs of the two threads
  (`searches::a_put_after_another_threads_hold_that_wrote_takes_the_session`, `model`).
- **The kinds of write.** On that, one test a kind: a face up, down and let go; a link given to a
  place; a filter's way and verdict; a declaration owed; a subscriber of the session; a waiter
  standing in and leaving a line; a conduit's drop flag.
- **The semantics.** The congestion suites (`tests::congestion::`, `stalled_link`), the plain
  put suite and the listener's every-face tests hold in every form, unchanged.

## 5. Steps

Each lands alone, with its images at or under base, and is measured on pc5: put, receive and
multicast put, so no other cell moves.

1. **1a.** The counts of 2.2 and the decision of a fresh take; `forget_all` stays. No put
   changes. The table test.
2. **1b.** The lane in the row: `PreparedPuts` keeps the epoch, a version the let-go moves in
   place of `forget_all`, and the faces' places; a put checks the epoch and calls `write_lane`, which is the walk's write today (`legs_after_take`'s send)
   with its checks moved to the building of the lane.
3. **1c.** Every put through `write_lane`: the take builds a lane and calls it; the passes call
   it. The general walk's other bodies leave.
4. **2.** The dispatch plan (2.4).
5. **3.** The link's write (2.5).

Expected, not measured: the session body from 789 toward zenoh-pico's 135 (1a-1c), the transport
and encoding from 1,270 toward 800 (2), the link from 288 toward 190 (3): a put under 2,541.

## 6. Rejected

- **A list of reasons a lane goes stale**, each called where its write is: a new writer forgets
  it, and nothing refuses that. The let-go compares what a lane stands on instead.
- **A word every write moves as it writes** (a generation over the writes under way, told to each
  table): a cost at every write of every table, paid in each image for a check the let-go already
  makes.
- **A check of the counts at each put under the lock**: three loads and a compare at every put
  (+12 Ir a put measured on pc5) for what the let-go already compares once.
- **The version alone in 1a**, a word the let-go moves in place of `forget_all` and a prepared put
  compares with the one its slot was kept at: two loads and a compare at every put (+12 Ir a put
  measured on pc5) where the walk of the kept slots costs a put nothing. It comes with the lane
  (1b), whose read of it replaces the walk's checks.
- **A lane laid beside the walk**, a fast body and the general one: two write bodies, and an image
  that grows by the second; refused in S3-5 too.
- **Diets of the checks one at a time**: each put would still decide again; the gap is the
  decision, not its cost.
