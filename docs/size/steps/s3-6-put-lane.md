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

## 7. The lane on the code after S3-5's one send (2026-12-15)

Read on the branch that takes S3-5's `send_put` onto main `c37e188d8b`; steps 1a's counts and
fresh take are built, 1b to 3 are not. Searched before this section was written, and kept as they
are: S3-5 (the one walk and the one send body, whose L3 walk is step 1c here), S3-1 (the one record
of a put, its sections 6 and 7 the passes), `one-message-paths.md` (P1 to P6, the caches in front
of the send), `sessions-one-send-path.md` (one value, one write, one walk per form; superseded for
the zenoh-pico preset), `l3-sessions-1215.md` (L3-3: the verdicts and the plan in L3) and
`link-tx-ring.md` (the ring below the place, not this lane's). None places the steps below; this
section does, in the order of section 5.

### 7.1 What a put of the window does, body by body

The face-places form (`wz_face_places`, the form of every host build that is measured), one face,
a bare publisher put whose prepared put stands. Each row is what the put runs every time, though
nothing it reads moved since the put before it.

| body | what it reads or makes again | atomics |
|---|---|---|
| the door (`write_family`, `put_options`, `SendParts::of`, `fold`) | a whole `PublishOptions` made for a put that states none | |
| `put_on_links`, `put_prepared`, `prepared_of` | the router asked, the slot's fifteen words read and `PreparedPut` made from them (`PutHead::from_words`, `way_of`, `NamedKey::by_head`, `FaceSlots::of_words`) | seq twice |
| `prepared_body`, `LinkLeg`, `send_prepared` | the put's body and its `PushMetadata` made, the drop flag and the congestion read, a `SendWait` and an empty set of the faces not named | |
| `legs_unheld`, `until_room`, `walk_lent_legs`, `walk_face_legs` | a name minted for the send's chain, every face of the table walked and tested against the set, the waiters ahead read, the face's link read twice (before and under the hold) | `chain_senders` add |
| `leg_place_of`, `face_leg`, the pass's closure | the place tried, the put marked on the row, the face's declarations, the line ahead and the kept chain asked | place CAS, mark add and sub |
| `send_alone`, `send_to`, `send_as`, `push_on` | the chain's name set and set back, the shm and the key form asked, the parts made | |
| `send_put`, `put_by`, `dispatch_asked` | the form, the key rewriting, the QoS, the size, the room ask | |
| `dispatch_network_message_in` | the deferral, the drop flag, the priority clamp, the gate and the limits, the reassembly bound, the deadline, the Control barrier, the take | |
| `TxRoute::push`, `TxRoute::write` | the conduit tried, the sender marked inside it, the windows read, the place framed by the limits again | conduit CAS, mark set and clear |
| `PlaceState::push_within`, `PlaceState::join`, `PutHead::write` | the room, the frame joined, the head and the payload written in the batch's rest | |
| after the push, `SiteSend`'s drop | the count, the window read again, the link's owed write told, the next holder carried, the let-go | `tell_written`, a `SeqCst` fence |

Six read-modify-writes and a full fence where zenoh-pico's put takes one mutex, and every row above
the last two decides again what the take that kept the prepared put decided. The bytes written are
the place's and are already under zenoh-pico's (section 1).

In the build the twin is measured against (`face-send-places`, `reader-never-waits`,
`prepared-group-puts`, `push-runs`, no `transport-qos`, `transport-lowlatency`,
`transport-stats` or `routing-namespace`), no fact of the session is taken under its lock by a
put: the priority clamp and the lean link are not built. In a build with `transport-qos` the clamp
takes the session's facts lock once a put (`conduit_priority`, `fact_is_qos`), with
`transport-lowlatency` the lean read takes it again; step 2 takes both out of the put in every
build.

### 7.2 The steps, with what each deletes and what a put of the window costs after it

Instructions a put of the window, 8 B, one link, 144 a batch, on the host profile: 1,183 before
S3-5's one send, the twin 1,329, zenoh-pico 1,820. The figures after each step are estimates read
from the bodies above and are replaced by the reading of each tip.

| step | what is built | what goes, whole | a put after |
|---|---|---|---:|
| 1b | **The lane in the row.** The slot keeps what the put is sent as, in the form it is sent in: the head's bytes and length, the lane's priority, reliability, express and whether it may be dropped, the faces' set and its mark, the key's text; `forget_all` is the version the let-go moves, which a put compares with the one its lane was kept at. The door hands a bare publisher put to the lane with no options value | `PreparedPut` and its making (`PutHead::from_words`, the way's word decoded, `FaceSlots::of_words`), `prepared_body`, `send_prepared`, the walk of the kept slots in `forget_all`; the door's `put_options` and `fold` for a bare put | 950 |
| 1c | **One walk, `write_lane`.** For each face of the lane's set, in the set's order, the face's place held as `leg_place_of` holds it and its link compared with the lane's mark, then the face's one send (`send_put`); the faces with no room kept in one set, which the room wait's passes (`until_room`, `first` given) hand to the same body. A take that finds no lane builds one (on its stack where its row keeps none) and calls it. The checks of the walk move to the building: the declarations owed, the waiters ahead and the faces' marks are read when the lane is built and their writes move the version | `put_on_faces`'s leg walk and `legs_unheld` (for every put, not only a prepared one), `LinkLeg` and its impl, `walk_lent_legs`, `face_leg`, the pass's closure, `send_alone`, `send_to`, `send_as`, `push_on`, the full walk of the face table for a put, a chain's name minted on a first pass that keeps no chain | 650 |
| 2 | **The dispatch plan.** What `dispatch_network_message_in` works out from a link that does not move while it is established (the limits, the conduit, the clamp, the lean link, the reassembly bound, the deadline's waits) is one word settled with the limits (`TxLimits`) and read once, behind the send gate; a put whose lane names its conduit writes through the conduit's place with no trait object and no size closure | for a Push: `put_by`'s and `dispatch_asked`'s readings, `dispatch_network_message_in`'s derivations, `TxRoute::write`'s framing of the place; the facts lock of the clamp and of the lean read in every build | 450 |
| 2b | **One hold.** The face's place owns its conduits: a holder of the place writes the conduit with no second lock, the writer's flush takes the place as a sender does; the put's row mark and the sender's mark inside the conduit are the place's hold; the let-go tells the link's owed write and fences only where a reader waits on the place | the conduit's try and its marks under a held place, `PutOnRow`, `SenderInside` on that path, the fence and `tell_written` of a let-go no reader waits for | 380 |
| 3 | The link's write (section 2.5): the thread lane's, below the place | | |

1b and 1c land as one replacement with S3-5's one send: none of them is a lane beside the walk
(section 6), each takes the old body out in the commit that adds the new one, and a put whose lane
is stale builds it and takes the same body. 2 and 2b are each one replacement of their own.

### 7.3 What holds across the steps

- **A reader never waits.** The lane's walk holds one place at a time and waits for room with
  nothing held, by the room wait it hands its faces to; a put on the reader's thread waits for
  nothing (`waits_for_no_room`), as now.
- **The completion layer and the expiry.** A put's answer and its expiry are the one send's
  (`send_put`), so a blocking put that finds no room within its deadline expires as it does now,
  and the session's `tx-expiry-keeps-session` policy settles it.
- **Windows.** No step adds a primitive the Windows build lacks: the version is a `RisingCount`,
  the slot's words are the atomics it reads now, and the hold is the place's.
- **The tests of section 4**, and S3-5's of its section 6, hold in every form.
