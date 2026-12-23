# S3-6: the put lane

Status: design, 2026-12-12. The coordinator chose the direction on 2026-12-12 from the reading of
section 1 (the bytes written are even; what loses is the decision every put makes again) and set
its conditions: invalidation by structure, one write body, a fixed lane with no heap, the owners
read against `docs/c-abi-architecture.md` section 5 item 6, and each step measured on put,
receive and multicast put. Nothing here is built or measured yet beyond section 1.

## 1. Where a put loses to zenoh-pico

The opcount of put-one's tip `560c374d6b` (2026-12-18, base `3123ff3d5f`) in the default arm,
the size gate's `pico-client-coop-nostd`, whose faces share the session's send lock
(`wz_send_lock`): tcp, 8 B, one face, instructions per put, self, the run of 12,000 less the run
of 2,000 over 10,000. zenoh-pico (P) 2,227.0, wz (W) 2,675.1; a put of the batch window of 16, P
1,640.3, W 1,986.5. The run printed the twenty largest functions of each side, W 1,440 of its
2,675 and P 1,340 of its 2,227; what lies under them, each function below 31, is given to no body
here and is read by a run with `PICO_CMP_OPPROF_INCLUSIVE`.

| body | P | W | W - P | the functions (W; P) |
|---|---:|---:|---:|---|
| door: the API's put | 102 | 102 | 0 | `write_family`; `_z_publisher_put_impl` |
| session: decide and walk the faces | 117 | 305 | +188 | `put_on_faces` 72, `put_on_links` 57, `send_by_passes` 85, `LinkLeg::send_as` 91; `_z_write` 64, `_z_send_n_msg` 53 |
| transport and the message's encoding | 598 | 699 | +101 | `push_within` 193, `dispatch_network_message_in` 191, `TxRoute::write` 99, `send_batch` 65, `offer_lent` 58, `EncodeBuf::append` 48, `RingLend::lend` 45; `_z_wbuf_write_bytes` 172, `_z_transport_tx_send_n_msg` 123, `_z_push_body_encode` 75, `_z_wbuf_write` 66, `_z_push_encode` 59, `_z_zint64_encode` 54, `_z_bytes_encode` 49 |
| link: the socket's write | 65 | 205 | +140 | `StreamFlow::hand_over` 111, `StreamFlow::room_for` 63, `PosixTcpSocket::write` 31; `_z_link_send_wbuf` 65 |
| heap and the message's copies | 200 | 0 | -200 | ; `_int_free` 54, `_z_svec_copy` 54, `_z_n_msg_make_push_put` 47, `malloc` 45 |
| locks | 144 | 0 | -144 | ; `pthread_mutex_unlock` 63, `pthread_mutex_lock` 44, `pthread_mutex_trylock` 37 |
| harness (the `none` operation) | 155 | 155 | 0 | |

A put of the window walks the same 305 of the session; the transport's `push_within` takes 146,
`TxRoute::write` 94 and `dispatch_network_message_in` 191, and the link's bodies are the flush's.

The package library is read in the package arm: `PICO_CMP_PACKAGE_PROFILE=host-peer-ext-admin`
(`face-send-places`, `reader-never-waits`) given to the run's own environment
(`bx -- env PICO_CMP_PACKAGE_PROFILE=... bash scripts/pico-compare.sh opcount ...`; a variable
set before `bx` does not reach a run on another machine, whose environment `bx.toml` `[env]`
passes). Both arms build zenoh-pico by the pinned compiler, and it reads the same in each: at main
`b7a12b4b06` (2026-12-18) P 2,227, W 1,987 a put and P 1,640, W 1,655 a put of the window of 16
(section 8.1). The two arms are judged apart (section 8).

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

Expected, not measured, in the default arm of section 1: the session body from 305 toward
zenoh-pico's 117 (1b, 1c), the transport and encoding from 699 by about 250 (2), the link from 205
toward 65 (3): a put near 2,130 and a put of the window near 1,550, under zenoh-pico's 2,227 and
1,640.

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
the zenoh-pico preset), `l3-session-owners.md` (L3-3: the verdicts and the plan in L3) and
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

Instructions a put of the window, 8 B, one link, 16 a window, at main `b7a12b4b06` (2026-12-18):
the default arm 2,028, the package arm 1,655, zenoh-pico 1,640 in both. The column below was
estimated, from the bodies above, against an older reading that built zenoh-pico by another
compiler, and is replaced by the reading of each tip.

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

## 8. The replacement as approved (2026-12-18)

The coordinator approved steps 1b, 1c, 2, 3 and the window's door as one structural replacement,
each landed as it is ready and the whole judged when it is done, in the order 1c, 2, 1b, 4, 3,
the largest loss first: after 1c's first two steps (main `6eb30e98ae`, the default arm 2,712 to
2,520 a put) the hold of each face's place a put takes (2b) costs about 222 a put in both arms,
the lane's front (1b) about 150, and the window's door (4) about 70 a put of the window alone.
Each is a row of the size register:

| row | step | what it is | where |
|---|---|---|---|
| `S3-6-1b` | 1b | the lane in the row | sections 7.2 and 8.3, in both forms below |
| `S3-6-1e` | 1b | one store of prepared puts, and D4's door | sections 8.3 and 8.4 |
| `S3-6-1f` | 1b | what of the front still stands | section 8.3 |
| `S3-6-1g` | 1b | no chain kept where sends end in their call | section 8.4 |
| `S3-6-1h` | 1b | a bare put kept at the take that first sends it | section 8.4 |
| `S3-6-1i` | 1b | a session's transport asked in one body | section 8.4 |
| `S3-6-1j` | 1b | a put that goes to no peer decided in the one take | section 8.4 |
| `S3-6-1k` | 1b | whether a bare put may be dropped asked once | section 8.4 |
| `S3-6-1l` | 1b | a publisher's write made its options in one place | section 8.4 |
| `S3-6-1m` | 1b | a put that is not plain left to its door | section 8.4 |
| `S3-6-1n` | 1b | a put kept as its own take decided it | section 8.4 |
| `S3-6-1o` | 1b | whether a put may be dropped asked once in the face-places form | section 8.4 |
| `S3-6-1p` | 1b | a kept put sent from where it is kept | section 8.4 |
| `S3-6-1c` | 1c | every put through `write_lane` | section 7.2 |
| `S3-6-2` | 2 and 2b | the dispatch plan and one hold | sections 2.4, 7.2 and 8.2 |
| `S3-6-3` | 3 | the link's one write | section 2.5 |
| `S3-6-4` | 4 | the window's door | section 8.1 |

Section 7 reads the face-places form, the package library's. The default arm's form shares the
session's send lock (`wz_send_lock`), whose prepared puts are kept as plain values under that
lock (`HeldPuts`), and whose walk of a put is `put_on_faces`, `put_by_passes`,
`send_by_passes`, `legs_after_take`, `lend_after_take`, the leg's `send_on` through
`dyn LegAfterTake`, `LinkLeg::send_as` and `push_on` before the one send `send_put`. Step 1c
takes that walk out of a put in this form too: `write_lane` holds each face of the lane under the
send lock the put holds, marks it as the send's (`SendingOn`), as a droppable put that tries the
lock reads it, and calls `send_put`. `send_by_passes` and `legs_after_take` stay a get's
request's (`own_after_take`), another message.

**What the whole is judged by.** In the default arm a put at or under zenoh-pico's 2,227 and a put
of the window at or under 1,640; in the package arm a put of the window at or under 1,640 and no
put slower than at the base the replacement began on; every body the five rows delete gone; the
RAM of no image grown.

**What a lane may not hide.** Two facts a put reads today become facts a lane is built from, and a
test of each holds that its write makes every lane stale, so the put after it takes the session:

- a link given to a face's place after the lane was kept (today `DirectFace::reached_by`, the
  link's number against the set's mark, read for each face of each put);
- a waiter standing in the line of a face of the lane, and one leaving it (today
  `BehindWaiters` and `passes_over_owing`, read for each face of each put where sends do not end
  in their calls).

### 8.1 The window's door

The package arm at main `b7a12b4b06` (2026-12-18, `PICO_CMP_OPPROF_INCLUSIVE=40`, the window of
16): a put 1,987 against zenoh-pico's 2,227, a put of the window 1,655 against 1,640. Inside the
put of the window wz is the cheaper: the door's own work about 378 against zenoh-pico's 422, the
session and transport (`put_on_links`) 845 against `_z_write`'s 983. What loses is the window's
door: `zp_batch_start` and `zp_batch_stop` (`batch_door`) take 138 a put, about 2,200 a window,
where zenoh-pico's are under the run's fortieth function (45 a put).

zenoh-pico opens its one transport's window by a flag and closes it by one flush of its buffer
under its transmit lock. wz's start stores the session's window word, takes the session to read
the faces that are up, walks them each under its place and opens each face's window
(`batch_link`); its stop does the same walk to flush, and a client then takes the session again
in `batch_written` and a third time in `has_transport`. The step: a start is the session's word
alone, which a face's first write of the window reads to open its own window; a stop flushes each
face that wrote in the window and reads what a client's link owes in the same take. The target is
`batch_door` at or under 45 a put.

The step lands in two parts. Part 1 takes the session's lock out of the door; part 2 makes a start
the session's word alone and deletes `batch_link` and `BatchSteps`.

Part 1, measured on the default arm at `d65c16fbdd` (one run, `PICO_CMP_OPPROF_INCLUSIVE=150`, the
window of 16), `batch_door` 112.7 a put: `zp_batch_stop` 70.9, `zp_batch_start` 42.0. Of those,
`has_transport` 14.3 (the door's, and the stop's once its link owes nothing), the walks of the
face rows under the session's lock about 27, the per-link step with its flush (`send_to`) 32.8,
and the drain of the conduits 27.3. The door and the stop each took the session's lock twice, and
a client's stop a third time to write and read what its link owes.

| Body | Before | After part 1 |
|---|---|---|
| The door's transport check | `has_transport`, under the session's lock, before the step | read off the step: a link or group that took it, or lost what it held; `has_transport` only where none took it (cold) |
| The faces a step reaches | read under the session's lock (`live_on_link` in the send-lock form, `faces_reached` in the face-places form) | the rows a read walks, read with no lock (`walked_at`), each face's place held alone, the send lock held where the faces share one |
| A client's stop | `batch_written`: the session's lock, `write_owed_now` and `first_owed` over the face table, then `has_transport` | the link writes what it owes under the hold the step took (`LentLink::write_owed_now`), and the place's facts say whether it still owes; the old loop only while it does |
| A link brought up during a step | read the word under the session's lock the step took after writing it | fences before it reads the word; the step fences after writing it, so one of them sees the other (`DirectIo::bring_up`, `Session::window_step`) |

Part 1 deletes the door's `has_transport` before the step, the step's `any_awake`, `live_on_link` and
`send_through` in the send-lock form, `faces_reached` and `on_face_legs` in the face-places form,
and the client stop's walk of the face table where its link owes nothing. It adds
`step_face_windows` (one walk of the rows) and `refuses_unlinked_step` (cold). The one-lock form
and the dial-alone forms keep the session's lock: there the faces' places are the session's lock.

A start the door refuses, made on a session with no transport, closes the window again under the
session's lock (a link is brought up under it), and a stop the door refuses still closes it: a
link that comes up later is batched by no start its program was told failed. Before, a refused
stop left the window open. Expected: `has_transport`, two to three takes of the session's lock
and the walk of the face table gone, about 40 to 50 a put off `batch_door` on the default arm.

### 8.2 One hold of a face's place (2b)

The default arm at `47ef228c58` (2026-12-18, `PICO_CMP_OPPROF_INCLUSIVE=150`, function by
function; the run gives no line counts yet): a put 2,520, of which `put_on_links` less the one
send below it (`LinkLeg::send_as`) is 414. About 222 of that is the hold of the face's place a
put's send is made under, in both arms, as each lends the face's place for the send:

| body, per put | what it does | instructions |
|---|---|---:|
| `FaceSite::lend`, inlined in `put_on_links` | the place's lock taken, the next change looked at, the parts and the wire matched, the write's mark read, the drain stored, the lock let go | 91 |
| `FaceSite::taken_called` | the take, out of line | 20 |
| `FaceSite::let_go_called` | the let-go, out of line, the next change looked at again | 32 |
| `FaceSite::look_after_let_go` | a sequentially consistent fence and a third look at the next change | 5 |
| `told_owes` | through `dyn LinkReadiness` and the link's kind to `StreamFlow::owes_write_if_free`: the failed write, the opening, a try of the stream's send half (21), `owes_held`, its let-go (15) | 74 |

zenoh-pico holds one lock for a send: `_z_transport_tx_send_n_msg` takes its transmit lock,
waiting for it or trying it as the message's congestion control says, encodes and flushes, and
lets it go (`vendor/zenoh-pico/src/transport/common/tx.c` @
`ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`); its keep-alive
takes the same lock (`_z_transport_tx_send_t_msg`) and its reader writes nothing.

wz holds four below a session's send lock: the face's place, the next-change word beside it, the
conduit's lock in the transport (`TxRoute::write`, which marks the sender inside it,
`SenderInside`) and the stream's send half (`StreamFlow::tx`), the last tried again after the send
only to read what the link owes. The step makes the place the one hold of what lies under it:

- **The place's word carries its next change.** The bits that `NEXT_CLOSE`, `NEXT_EMPTY` and
  `NEXT_TELL` name today in a word beside the lock lie in the lock's own word: a leaver sets its
  bit where the place is held and takes the place where it is free; a holder lets go by one
  compare-and-swap that fails where a bit was left, and carries the change out first. No fence and
  no look after the let-go are left, and the take and the let-go are a few instructions inline.
- **What the link owes is read under the hold.** A holder of the place holds the stream's send
  half with it, so the owed write is read off the ring as the let-go tells it, with no try and no
  answer of "another holder has it". Every write of the stream is made under the place: the read's
  write of what a link owes takes the place as a send does, and one that finds it held leaves the
  tell it leaves today (`FaceSite::tell_reader_or_next`).
- **The conduit is the place's.** A writer of a conduit holds the place, so the conduit needs no
  lock of its own and no mark of a sender inside it; a droppable send that finds the place held
  reads the place's holder, as one that finds the session's send lock held reads `SendingOn`.

What it deletes, each confirmed by a walk of every hold of it before the commit that removes it:
`FaceSite::taken_called`, `FaceSite::let_go_called`, `FaceSite::after_let_go`,
`FaceSite::look_after_let_go`, `FaceSite::carry_after`, the next-change word (`PlaceNext`),
`told_owes`, `owes_write_if_free` of `LinkReadiness`, `SessionDatagramLink` and `StreamFlow`,
`SiteFacts::read_wrote`, the stream's send-half lock (`StreamFlow::tx` and its twenty holds,
each moved under the place or shown to be made under it), the conduit's lock and
`SenderInside`. The target is the hold at or under 40 a put in both arms, about 180 off a put and
off a put of the window, and no byte of RAM: the place's word replaces two words.

The step lands in parts, each green: the place's word first (the take, the let-go and the leave,
with the model checker's schedules of a leaver against a holder), then the stream's writes under
the place and the owed write read under it, then the conduit's lock.

**Part 1 measured** (`cf4058daf5` against `d65c16fbdd`, one run, the default arm,
`PICO_CMP_OPPROF_INCLUSIVE=150`): a put 2,523.0 to 2,517.0, a put of the window 1,837.7 to
1,830.0. By function, a put: `FaceSite::look_after_let_go` 5 gone (the fence and the third look),
`FaceSite::let_go_called` 32 to 29 (the look at the next-change word), `FaceSite::taken_called`
20 to 21 (the notes the take is handed, tested); the place's lock 10 to 18: the take and the
release were calls before (`RawLock::lock` 5, `RawLock::unlock` 5 of 15) and are calls now
(`RawLock::lock_noted` 9, `RawLock::unlock_noted` 9), each a few instructions longer for the
notes it answers. So of the 15 to 25 expected, the looks went as planned and the lock's two calls,
which part 1 kept, took back 8. The next commit makes the noted take and release inline in the
place's hold, the wait and the release with a note left out of line as before (`lock_contended`,
`release_noted`): the place's take and let-go are then one call each, `taken_called` and
`let_go_called`, as the step above says.

**The inline take measured** (`9f64386971` against `5cc06a8d2a`, one run, the default arm,
`PICO_CMP_OPPROF_INCLUSIVE=150`): a put 2,516.9 to 2,501.0, a put of the window 1,830.0 to
1,813.3, about 16 off each, twice the 8 expected: with the noted take and release inline, the
place's hold keeps the registers the two calls saved around them.

#### 8.2.1 Where the link's send half is held today

Each hold of `StreamFlow::tx` (`crates/wz-runtime-coop/src/stream_link.rs`), by its holder, read at
`64689c08b5`. Part 2 of 8.2 moves every row whose holder is the read under the face's place, after
which the place's hold is the send half's and `tx`'s lock goes (part 3).

| line | body | holder | under the face's place now | after part 2 |
|---|---|---|---|---|
| 3350, 3360 | `receive`, the peer's end and a refused unit: what is owed written before the link ends | the read (its slot) | no: `tx` tried | the place tried; held, its holder's let-go writes what is owed |
| 3533 | `open`, the opening answer read: what is owed written | the read | no: `tx` tried | as 3350 |
| 3783 | `owes`, asked by the read's service and its wait | the read | no: `tx` tried, held read as owing | the place tried, held read as owing |
| 5046, 5060 | `service`, what is owed written each step and after a wait for room | the read | no: `tx` tried | the place tried; held, the holder writes it, the read waits for nothing |
| 5126 | `owes_write_if_free`, the tell of what a write left owed | a holder's let-go (`told_owes`) and the read (`SiteFacts::read_wrote`) | the let-go's yes, the read's no | the let-go reads `owes_held` with no try; the read tells under the place it took, or leaves the tell to the holder (`NEXT_TELL`) |
| 4651, 4730 | `close_turn`, `write_kept_close` | the read's turn, through `on_row_link` | yes: the place tried | unchanged, `tx` not taken |
| 5133 | `write_owed_now`, the room wait's pass | a put waiting for room, through `on_row_link` | yes | unchanged, `tx` not taken |
| 4047, 4212, 4264, 4275, 4365, 4408, 4450, 4530, 4978, 4998 | the send's room, lend, park, hand-over, abort, the close's last frame | a send | yes | unchanged, `tx` not taken |
| 4570 | `close` | a holder's `close_held` | yes | unchanged, `tx` not taken |
| 4897 | `shape_tx_queue`, the queue shaped as the session is established | the read's step, through the session's transport (`SessionLinkActions`, `self.link.tx.hold()`) | no | the place tried with the rest of the step's write, or the shape kept for the holder |

Beside them, the read's step in `Session::walk` (`crates/wz-capi-coop/src/engine/direct.rs`) takes
the write mark before the step and tells what the step left (`tell_facts` to
`SiteFacts::read_wrote`); part 2 takes the mark and tells under the place the step's write holds.
`Session::walk`'s signature and what its answer means are not changed: the read-life rows
(`l3-W1`, `RD-1`) read that answer as the step's event, and touch none of the rows above.

### 8.3 The lane's front (1b)

Read at step 2 of 1c (`3e7c41acd2`, the default arm, `PICO_CMP_OPPROF_INCLUSIVE=150`, a put of 8 B
on one link). The front is what a put runs in `put.rs` between the door's `publish_filtered` and
the face's one send: `put_on_links`'s own lines 111 a put and the `Option` lines inlined into it
38, about 150, beside the hold of section 8.2 and the send below. zenoh-pico's `_z_write` reads
its publisher's key and its options from the publisher and writes; it builds nothing a put
before it built.

| body | what a put makes again | form |
|---|---|---|
| `put_on_links`, `put_prepared` | the `PutBy` matched twice, the row's handle decoded twice (`row_of`), the mark read before the lock and the slot's mark again under it (`HeldPuts::marked`, `HeldPuts::kept`) | both |
| `HeldPuts::read` | the kept put copied out whole: the faces' set (`FaceSlots`, its words and its mark), the head and the facts | send lock |
| `PreparedPuts::read` | the slot's fifteen words read between two counts and decoded (`PutHead::from_words`, `way_of`, `FaceSlots::of_words`) | face places |
| `PreparedPut::of` | the key named again from the head (`NamedKey::by_head`: the text checked, the declaration's id checked) | both |
| `prepared_body`, `LinkLeg` | a `PutBody` made from the facts (`SendAs`, `PushMetadata`, the head) and a leg around it | both |
| `send_prepared`, `SendWait` | the drop flag and the congestion read again from the facts | face places |

**The step.** The slot keeps the lane in the form it is sent in, made once by the take that keeps
it: the key already named (its declaration's id checked as it is kept), the head, the send's facts
as the one send reads them (`SendAs` and the QoS of `PushMetadata`), whether it may be dropped,
and the faces' set. A put reads the slot once, under the lock where every face shares the send lock
and under the puts' own lock where each face's place is apart, and hands the face's one send
the lane by reference with its payload beside it: no `PreparedPut`, no `PutBody` made for a
put, no copy of the faces' set. The lane is valid while the version it was kept at stands: the
let-go of a hold that moves what a lane stands on moves the version (`forget_all`), and a put
that reads another version takes the session, as one that finds no lane does now.

**What goes.** `PreparedPut` and `PreparedPut::of`, `prepared_body`, `send_prepared`; in the
face-places form `PutHead::from_words`, `way_of`'s decoding for a prepared put and
`FaceSlots::of_words`; the second `row_of` and the second mark read of a put.

**Target.** The front at or under 60 a put in the default arm (about -90), the same bodies gone in
the package arm; no RAM grown: the slot keeps what it keeps now, in another order.

**Lands in two parts**, the send-lock form first (`HeldPuts`, the default arm), then the
face-places form (`PreparedPuts`), each with its test that a lane kept before a hold that moves
the version is not sent from.

**What the two parts did** (2026-12-19). The send-lock put decodes its row once. The face-places
form keeps its puts in the same `HeldPuts`, under a lock of the puts' own held for the copy of one
slot, so the word slots (`PreparedPuts`), `PutHead::from_words` and `FaceSlots::of_words` are gone
and one store of prepared puts is left. A put there takes one short lock where it read between two
counts, so it may wait for another put's copy of a slot; its instructions are not yet counted.
Still standing: `prepared_body` and `send_prepared`, and `way_of`, which the filters' plain ways
read (`S3-6-1f`). `PreparedPut` went with `S3-6-1p`.

### 8.4 The send-lock form's put from the door to the Push writer (2026-12-19)

Read on main `88695c4b12`, `pico-compare.sh opcount` on pc6 (the default arm, a put of 8 B on
one link, the counts of 12,000 puts less those of 2,000, a put each): zenoh-pico 2,227 Ir, wz 2,533.
zenoh-pico's bytes are its reference library's (`nm -S`; the library has no line table, so its
lines are read in S3-5 section 2.1 and its instructions by function here). wz's are the api image's
(`size-verdict.sh api`, the tree of `5580db14cd`).

zenoh-pico, `z_publisher_put` to the socket, by function:

| function (source) | own Ir | with callees | B |
|---|---:|---:|---:|
| `_z_publisher_put_impl` (`vendor/zenoh-pico/src/api/api.c` @ `_z_publisher_put_impl(`) | 102 | 1,895 | 953 |
| `_z_session_weak_upgrade_if_open` | 23 | 72 | 133 |
| `_z_write` (`src/net/primitives.c` @ `z_result_t _z_write(_z_session_t *zn,`) | 64 | 1,525 | 295 |
| `_z_n_msg_make_push_put` | 47 | 47 | 426 |
| `_z_declared_keyexpr_alias_to_wire` | 26 | 26 | 104 |
| `_z_send_n_msg` (`src/transport/common/tx.c` @ `_z_send_n_msg(`) | 53 | 1,388 | 397 |
| `_z_transport_tx_send_n_msg` (`tx.c` @ `_z_transport_tx_send_n_msg(`) | 123 | 1,238 | 1,328 |
| `__unsafe_z_prepare_wbuf`, `__unsafe_z_finalize_wbuf` | 49 | 151 | 150 |
| `_z_transport_message_encode` | 27 | 170 | 241 |
| `_z_network_message_encode` (the Push's encoders under it) | 10 | 524 | 91 |
| `_z_link_send_wbuf` | 65 | 169 | 252 |
| the four mutex calls | 32 | 176 | 84 |
| `z_bytes_clone`, `z_bytes_drop` | 11 | 320 | 38 |

wz, `z_publisher_put` to the socket, by body (own Ir includes what is inlined into it):

| body | own Ir | with callees | B (api) |
|---|---:|---:|---:|
| `write_family`, `SendParts::of`, `SendParts::fold` | 212 | 2,293 | 1,722 + 251 + 890 |
| `put_on_links` (`publish_filtered`, `put_prepared`, `prepared_body`, `write_lane`, `write_face`, `lend_actions` inlined) | 224 | 1,913 | 2,519 |
| `FaceSite::lend` of `write_face`'s step, `told_owes` | 102 | 1,683 | 338 + 89 |
| `LinkLeg::send_as` (`send_to`, `push_on`, `send_put`, `put_by` inlined) | 116 | 1,511 | 992 |
| `dispatch_network_message_in` | 191 | 1,395 | 1,329 |
| `TxRoute::write`, `PlaceState::push_within` | 292 | 1,199 | 514 + 2,120 |
| `RingLend::lend`, `StreamFlow`'s room | 285 | 555 | 82 + 817 |
| `PushWire::write_wire`, `EncodeBuf::append` | 152 | 278 | 387 + 437 |
| `PlaceState::send_batch`, `hand_over`, the socket's write | 154 | 476 | 368 + 643 |

A take's put in this form walks its faces by a second walk: `put_on_faces` (2,959 B) calls
`send_by_passes::<LinkLeg>` (1,133 B), `legs_after_take` and the leg's `send_on`, the same
faces by the same send as `write_lane`.

**The structure.** One walk and one writer: the door reads the publisher's lane, `write_lane`
holds each face's place and the face's one send writes the Push from the put's parts into the
link's batch (`PushWire`), as zenoh-pico's `_z_write` makes the Push and `_z_send_n_msg` writes
it under the transmit lock. No type is added; each step deletes the layer that only hands the
put on.

| step | what changes | deletes | target |
|---|---|---|---|
| D1 | a take's put walked by `write_lane`, as a prepared put is; `send_by_passes` and `legs_after_take` a get's request's alone (section 8) | the copy `send_by_passes::<LinkLeg>` with its `legs_after_take` (the get's copy stays) | api about -800 B; a take's put one call less |
| D2 | the face's send is its walk's: `LinkLeg::send_as`, whose one caller in this form is `write_face`'s step once D1 lands, is written there, and the Push's parts are read where `send_put` writes them | the out-of-line `LinkLeg::send_as` and its call, the `PushParts` handed between them | api about -150 B, a put about -20 Ir |
| D2b | `write_lane` one body out of line, called by `put_on_links` and `put_on_faces` alike: D1 inlined it into both | the copy of the walk in `put_on_faces` (+1,065 B at D2) | api about -1,000 B, a put one call more |
| D3 | a Push the send lock's holder sends asks at one stage (S3-6-2's plan) | `put_by`'s ask match and `asked_pass` loop for a Push sent under the lock | a put about -100 Ir |
| D4 | the door hands a bare publisher put to the lane (S3-6-1e) | `SendParts::fold`; `SendParts::of` still stands | measured: nostd -96 B, pdef -64 B, api -80 B, ship -116 B; `write_family` took 346 B of the 890 B `fold` left in api, `SendParts::options` 497 B; a put's instructions not counted yet |
| D5 | a send that ends in its call is asked one way and keeps no chain: the runtime says which sends do (`SessionRuntime::SENDS_END_IN_CALL`), the place's wire hands it on (`PlaceWire::KEEPS_CHAINS`), and no feature or policy is added (S3-6-1g) | `message_digest` and `dispatch_asked` in pdef and api, `dispatch_asked` in nostd; ship keeps both | measured: nostd -768 B, pdef -1,696 B, api -1,744 B, ship +144 B; `push_within` 2,120 to 1,715 B, `dispatch_network_message_in` 1,329 to 891 B in api; a put's instructions not counted yet |
| D6 | the first bare put's take keeps the put itself (`HeldPuts::keep`), where a form keeps puts: no plan is made in the row for a second take to find (S3-6-1h). A hold that moves what any kept put stands on forgets them all, so the next bare put of each filter names its key once more and is kept again | the row's plan read, written and forgotten in pdef, api and ship (`planned_put`, `forget_plan`, `PlanInputs` kept in the engine), each inlined where it stood; nostd keeps it | measured: nostd +48 B, pdef -848 B, api -672 B, ship -1,520 B; a put's instructions not counted yet |
| D7 | whether the session holds a transport is asked in one body, `transport_under`, out of line where ports or groups are read for it (S3-6-1i). It is not kept as a word: a port that finishes its open and a group that finishes its join move none of the counts a hold compares, so a kept "no transport" could refuse a put that has one | the copies in `has_transport`, `publish_verdicts_at`, `refuses_unlinked_step`, `declaration_prologue` and `decide_put` | measured: nostd +0 B, pdef -656 B, api -592 B, ship -496 B |
| D8 | where the faces share a send lock, the one body that sends a put (`put_on_faces`) decides every put of an open session (S3-6-1j). One that goes to no peer takes no send lock; one that its caller names with options and no peer is sent takes the session once, where it took nothing | `decide_alone` in pdef and api; ship keeps it, nostd never had it | measured: nostd +0 B, pdef -140 B, api -156 B, ship +0 B |
| D9 | whether a bare put may be dropped is asked once, for the kept put and for the take alike, and a kept put that finds the send lock held is left to the take, which asks who holds it (S3-6-1k) | the second question, and the answers to a held lock in `put_on_links` | measured: api -144 B; a put's instructions not counted yet |
| D10 | a publisher's write has its options made and laid over in one place, whether its caller brought some or its publisher carries more than its row's facts (S3-6-1l) | the second laying, with the empty `SendParts` it started from, in `write_family` and the advanced publisher's send | measured: api -240 B; nostd -272 B with D9 |
| D11 | a bare put the session does not send plain is answered so, and its door sends it with the publisher's options: no engine makes them from the row (S3-6-1m) | `put_as_kept`, with the copies of it in the shared session and the router node | measured: api -384 B; a put's instructions not counted yet |
| D12 | the kept put is made of the record its take decided, the key, the head and how it rides, by one body for a put of the faces and one of the groups (S3-6-1n) | the row found and read again for it (`WriteFilterRow::way_named`) | measured: api -416 B; nostd -304 B and pdef -656 B with D11 |
| D13 | where each face's leg is sent apart, the take's put is dropped by the answer its caller had, not by one asked again of its record (S3-6-1o) | the second question in `put_on_faces` of that form | measured: api +0 B; ship with D14 |
| D14 | a kept put is sent from its slot, read under the lock it is sent under; its faces alone are copied, and only where that lock is let go before the put is done: the puts' own lock, and the send lock of sends by passes (S3-6-1p) | `PreparedPut` and `PreparedGroupPut`, the slot's copies, `prepared_of`, and the second read `HeldPuts::read_group` | measured: nostd +0 B, pdef -144 B, api -144 B, ship -260 B with D13; a put's instructions not counted yet |

Looked at after D7 and not taken, the last two over D10:

- The kept puts are forgotten at any declaration, not at one that meets the put's key. Narrowing it
  is not measured: it would compare each kept put's key at every declaration received, and is of
  worth only where declarations come often.
- A send lock found held keeps its question of who holds it (`send_to_publish`, 154 B in api).
  zenoh-pico drops at its failed try, but holds its transmit mutex for the write alone, where a
  declaration here holds the send lock while it works the tables: dropping unasked would drop puts
  zenoh-pico sends, under the same error value.
- The window's door walks the links by the step's walk and, where a client's link is left owing,
  by the session's. One walk for both made api 32 B larger (`batch_door` -741 B, the walk out of
  line +760 B).
- `decide_put` written in its one caller where the faces share a send lock made api 416 B larger
  (`decide_put` -1,676 B, `put_on_faces` +2,090 B).
- The decision answering what a put's record is made from, and the leg that sends it making the
  record, made api 256 B larger.

Each step lands as it is ready, measured in its row (`S3-6-1d`); the whole is judged as section 8
says.
