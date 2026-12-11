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

### 2.2 One writer point: the epoch

Every table a lane reads is held in a `Watched<T>`:

| table | written today by | layer |
|---|---|---|
| the faces and their places (a face up, down, joined, let go; a link given to a place) | the face lifecycle, under the session's lock | L2 |
| each face's conduits and their send state (drop flag, deferrals, batching) | the link's session and its policy | L2 |
| the write filters, their ways and verdicts, the routing facts (which faces a key goes to) | the declaration and matching rounds (`publish_verdicts_at`) | L3 |
| the declarations a face is owed | the replay and the declaration rounds | L3 |
| the session's own subscribers | the entity tables | L3 |
| the lines of waiters for room (`LinkRooms`) | a send that stands in or leaves a line | L0 |

`Watched<T>` gives shared reads and no `DerefMut`: the only way to a `&mut T` is
`Watched::write(&mut self, &LaneEpoch) -> WriteGuard<T>`, which makes the epoch odd on entry and
even again, moved by two, when the guard drops. Nothing outside that function can write a watched
table, so a new writer cannot forget to make the lanes stale: the type refuses it. The epoch is one
`AtomicU64` in the session region.

A put reads the epoch with acquire under the hold its write takes (the send lock, or the face's
place) and writes through its lane only where it is even and equal to the lane's. A table whose
change touches what the write touches (a face's place, a conduit) is written under that same hold,
so no such change falls between the check and the write. A change of what the session declares
(a filter, a subscriber) is ordered before or after the put, as it is in zenoh-pico.

This replaces the six inputs compared at each let-go of the session's lock today
(`VerdictInputs`: the links' generation, the matching written, the subscribers' epoch, the
declarations' epoch, the filters left unasked, the router speaking) and `forget_all`: they become
watched tables, and their one word is the epoch.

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
| `Watched<T>` and the epoch | L3, written by L0, L2 and L3 through the one type | `wz-session-core` | the routing facts are L3's |
| the dispatch plan and `write_lane`'s frame | L2 | `wz-session-core` `transport_tx`, `send_place` | "a face's send state" |
| deciding a stale lane (the session's take) | L3 | `wz-capi-coop` engine, moving with phase 4 | 6c: L3's routing names the faces |
| the place's hold, the waiter lines | L0 | `wz-capi-coop` engine (`LinkRooms`) | "the waits of `LinkRooms`" |
| the socket's write of a sealed slot | L0 | `wz-runtime-coop` `stream_link` | the driver |

## 4. Tests

- **The table.** One test walks every watched table (the list the `Watched` fields are declared
  by), writes each through its writer and asserts a lane built before the write is stale after
  it and a put through it takes the decision again. A table added to the list is in the test.
- **The kinds of write.** On that, one test a kind: a face up, down and let go; a link given to a
  place; a filter's way and verdict; a declaration owed; a subscriber of the session; a waiter
  standing in and leaving a line; a conduit's drop flag.
- **The semantics.** The congestion suites (`tests::congestion::`, `stalled_link`), the plain
  put suite and the listener's every-face tests hold in every form, unchanged.

## 5. Steps

Each lands alone, with its images at or under base, and is measured on pc5: put, receive and
multicast put, so no other cell moves.

1. **1a.** `Watched<T>` and the epoch around the tables of 2.2; `VerdictInputs` and
   `forget_all` read the epoch. No put changes. The table test.
2. **1b.** The lane in the row: `PreparedPuts` keeps the epoch and the faces' places; a put checks
   the epoch and calls `write_lane`, which is the walk's write today (`legs_after_take`'s send)
   with its checks moved to the building of the lane.
3. **1c.** Every put through `write_lane`: the take builds a lane and calls it; the passes call
   it. The general walk's other bodies leave.
4. **2.** The dispatch plan (2.4).
5. **3.** The link's write (2.5).

Expected, not measured: the session body from 789 toward zenoh-pico's 135 (1a-1c), the transport
and encoding from 1,270 toward 800 (2), the link from 288 toward 190 (3): a put under 2,541.

## 6. Rejected

- **A list of reasons a lane goes stale**, each called where its write is: a new writer forgets
  it, and nothing refuses that. The type does.
- **A lane laid beside the walk**, a fast body and the general one: two write bodies, and an image
  that grows by the second; refused in S3-5 too.
- **Diets of the checks one at a time**: each put would still decide again; the gap is the
  decision, not its cost.
