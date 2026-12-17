# The sessions area won by structure: every job at or under zenoh-pico's same job

Lane `win-sessions`. Status: design, 2026-12-16. Nothing here was built, run or measured by this
lane; every figure is read from the explain reports named in section 1, and every estimate is marked
as one. The owner's charge: the area is won by structure, not by diets, in size and in performance;
a step counts only where it deletes an old path whole, and each of the four images (nostd, pdef, api,
ship) stays at or under its base at every landing.

Area, `pico-api-coop-nostd`: now 155,291 B / target at most 50,269 B / zenoh-pico 55,451 B.

## 1. The reading

The explain reports of `pico-api-coop-nostd` and `pico-client-coop-nostd` (size ledger
`--explain`, zenoh-pico pin `6a881c21dad1`), read 2026-12-15 from main between `0a76673413` and
`c37e188d8b`, on the boundary `0a76673413` set: the cooperative engine's driver (L0) and transport
(L2) modules are counted in driver and transport, its session work in sessions. These reports keep
every body, and sections 3 and 6 split the api and the client by job from them.

The coordinator's reading of main `2046ddc676` (all four cases; its log keeps each area's largest 30
modules and 40 bodies, not every body) gives the figures below. Against the body-level reports it
moves the api by +21 B and the client by +4 B (`wz_capi_coop::engine` +24 and +12,
`wz_session_core::runtime_cell` -4 and -5, every other module of the largest 30 equal), so the job
tables of sections 3 and 6 stand; the peer and the on-use client are split from its module lists.

| case | sessions, wz, `2046ddc676` | zenoh-pico | over | body-level, `0a76673413` | the register's rows (old boundary, `59a1f16e3d`) |
|---|---:|---:|---:|---:|---|
| `pico-api-coop-nostd` | 155,291 | 55,451 | +99,840 | 155,270 | 191,848 against 55,451 (+136,397) |
| `pico-client-coop-nostd` | 49,484 | 27,004 | +22,480 | 49,480 | 55,492 against 27,004 (+28,488) |
| `pico-client-coop-nostd-on-use` | 59,350 | 27,004 | +32,346 | - | - |
| `pico-peer-coop` | 61,314 | 29,888 | +31,426 | - | 73,505 against 29,888 (+43,617) |

The register's `[[row]]` entries still hold the old boundary and are refreshed by the coordinator.

Two facts of the reading shape every structure below:

- **Two layers do one job.** By the owner of each byte's source line, 66,052 B of the area are the
  cooperative engine's (`wz_capi_coop`, of them 35,762 in `engine.rs` alone) and 89,197 are the
  session core's (`wz_session_core`). zenoh-pico does each job in one layer. The seam between the two
  is written out as 38 trait impls of the core's types for the engine's traits (`Declarations`
  3,628 B, `LinkPlan` 1,128, `Replays` 1,101, `FaceSets` 1,017, `AddedFaces` 598, `Timing`
  428, `FaceLinks` 272, `Ending` 157, `FaceWires` 116, `GroupFaces` 95: 8,540 B), and around
  them the values the engine builds to cross it (orders, asks, answers).
- **The core holds layer-L2 code.** 18,875 B of the area are core modules of the transport's layer
  (`send_place` 4,612, `face_table` 3,754, `face_plane` 1,417, `face` 1,225, `byte_run` 1,158,
  `face_rejoin` 932, `due_word` 888, `unit_walk` 797, `tx_ring` 856, `face_read` 614, `placed`
  429, `periodic_jobs` and the rest), and 5,255 B more are the group's session (`multicast_dispatch`,
  `group_step`, `multicast_member_scope`, `member_row`, `multicast_peer*`,
  `session_fsm_multicast`), which `a73668e755` (branch `l3-group-g4`) counts in transport.

## 2. Method

`docs/size/steps/size-steps.md` section 2: each job is bounded by zenoh-pico's same job read on
the same build. A job zenoh-pico does in another area has bound 0 here and its figure is given in that
area's column; the bounds sum to zenoh-pico's area. A job's wz bodies are those that do its work, by
name (the register's families regroup where a family's pattern takes another job's body: `pin_request`
and `settle_leg` are the get's, `note_member` the group's, `Connectivity::declare` the watchers'). A
job already under its bound stays under; the four such jobs (section 3, last rows) leave 5,182 B of
margin, so every job at its bound puts the area at 55,451 - 5,182 = 50,269: the target.

A step is a structure: what it deletes by name, the one body that replaces it, why that body cannot
be larger than zenoh-pico's same job (a reason of construction, not an estimate), and the direction
it moves the instructions, the syscalls and the stack of a message. A move of a module to the area of
its layer is a place, not a step: it changes no image, and it is listed apart (the "place" column).

## 3. The jobs of the api area

wz and zenoh-pico are sessions-area bytes; "elsewhere" is zenoh-pico's same job in another area.
Estimates are bytes removed from the area, low to high.

| job | wz bodies (largest) | wz | zenoh-pico | elsewhere (zenoh-pico) | bound | owner | steps | estimate | place | left |
|---|---|---:|---:|---|---:|---|---|---:|---:|---:|
| DECL own declarations: the row, the key, the admission, the undeclaration | `SessionTables::declare` 3,467, `Session::declare_row` 2,974, `undeclare_row` 1,789, `declare_entity` 1,452, `Declarations::remove_row` 1,144, `admit_listener` 954, `declare_keyexpr_on` 710 (core 13,399, engine 8,194) | 22,191 | 5,283 | - | 5,283 | l3-decl-1216 (L3-1, branch `l3-decl-a`) | L3-1 (a) to (c): the engine's half one door each, the core's half in (c) (section 4.6) | 15,000 to 19,000 | - | 0 to 1,908 |
| READ the read's turn, a face's link life, the faces, the dues | `face_link_at` 1,617, `SessionState::look` 1,516, `session_turn` 1,482, `Session::look` 1,247, `link_wait` 792, `open_ports` 635, `place_link_session` 591, `engine_of` 569 (engine 10,441, core 7,549) | 19,368 | 1,782 | transport 13,545, driver 2,579 | 1,782 | readturn (`l3-one-session-body.md`) | S1 to S5 and the standing wait set (its sections 6, 8.4, 9.5) | 9,000 to 12,000 | 5,000 to 7,000 (4.7) | 0 to 3,600 |
| GROUP a group, its members, its step and join | `StepReads::take` 1,957, `Session::group_step` 1,587, `parse_group_locator` 1,359, `settle_groups` 1,208, `GroupNotes::answer_owed` 1,187, `note_member` 1,029 | 15,873; about 10,618 once `a73668e755` lands | 83 | transport 7,378, driver 4,159 | 83 | l3-group (`f6-group-face.md`) | G1 to G6; the group's tell in L3-2 (held); WS-2's group reader (1,000 to 1,359) | 7,500 to 10,535 | 5,255 (`a73668e755`) | 0 to 3,035 |
| PUT a put decided and written | `put_on_faces` 2,589, `decide_put` 1,797, `push_within` 1,576, `chain_from` 1,144, `publish_verdicts_at` 987, `send_as` 639, `put_on_links` 568, `send_by_passes` 563 (engine 7,496, core 6,193) | 15,276 | 593 | transport 3,723, driver 254 | 593 | perf-tx (`s3-6-put-lane.md`, L3-3), thr-cpu, RTC | S3-6 1b, 1c, 2, 2b; S3-5b | 3,500 to 6,000 | 5,500 (4.7) | 3,183 to 5,683 |
| QUERY a get, its legs, a query, its replies | `get_on` 6,072, `retire_gets_by` 2,838, `registry::admit_to` (a reply's admission) 2,151, `hand_reply` 1,698, `pin_request` 1,401, `run_peer_queryable` 1,226, `Replying::stage` 1,012 (engine 20,075) | 27,162 | 13,467 | doors | 13,467 | sz-get (L3-5), edge-doors (GF-1 to GF-3) | L3-5: the get one row of L3; GF-1 to GF-3 | 5,000 to 8,000 | - | 5,695 to 8,695 |
| OPEN the open and the close | `assemble` 2,902, `lend_session` 1,773, `Session::close` 1,757, `OpenEndpoints::write_into` 452, `place_session` 422 | 9,522 | 4,718 | driver | 4,718 | session-open (`open-close-one-body.md`), readturn S4 | OC1 to OC4; S4 | 3,000 to 5,100 | - | 0 to 1,804 |
| CONN the watchers of the faces and the links | `tell_faces` 3,529, `Connectivity::declare` 914, `link_of_row` 537, `FaceTable` reads | 5,535 | 848 | transport 613; doors `connectivity.c` 5,584 against wz's `connectivity.rs` 6,910 | 848 | ws-conn-1216 | **WS-1** (4.1) | 1,500 to 2,200 | - | 2,487 to 3,187 |
| TEXT an endpoint's text read and written | `read_endpoint` 662, `read_socket_addr` 551, `EndpointView::link_config` 502, `EndpointText::write` 418, `dialled_text` 224 | 3,991 | 0 | driver 4,736 | 0 | ws-text-scout-1216 (beside open-links' accessor) | **WS-2** (4.2): the session's readers and copies | 800 to 1,400 | 2,591 to 3,191 | 0 |
| REMOTE what a peer declares | `dispatch_declare_record` 2,212, `DirectSink::declare` 1,481, `resolve_rows` 501 | 5,264 | 1,650 | - | 1,650 | perf-rx (L3-4) | L3-4 one record hand | 1,500 to 2,500 | - | 1,114 to 2,114 |
| DELIVER a received sample to the rows | `hand_lent_push_held` 2,243, `call_pinned` 1,491, `pin_walk` 1,230 | 7,232 | 3,696 | - | 3,696 | perf-rx (`rx-route-table-1215.md`, L3-4) | L3-4; the route table S1 to S2 | 1,000 to 2,500 | - | 1,036 to 2,536 |
| ADV the advanced publisher and subscriber | `declare_subscriber_state` 614, `stamp_and_send` 369, `Rows::retract` 250, `AdvSubState::keyexpr` 192, `detect_publishers_on` 178 | 4,076 | 1,947 | doors, driver 271 | 1,947 | ws-adv-1216 (`left-advanced`) | **WS-4** (4.4) | 1,000 to 2,100 | - | 29 to 1,129 |
| SCOUT a scout and the open's lookup | `scout_port::open` 840, `z_scout` 496, `Scouting::step` 487, `Scouting::begin` 302, the hello table 541 | 4,212 | 2,597 | - | 2,597 | ws-text-scout-1216 | **WS-3** (4.3); WS-2's scout reader (300 to 412) | 1,500 to 2,212 | - | 0 to 115 |
| REST drop glue and small bodies of no job | `drop_in_place` 297, `ResponseWriter::write_layout` 105, `end_held`, `end_with_links` | 1,912 | 136 | - | 136 | session-open (OC1), WS-F | OC1's one undo; WS-F | 600 to 1,200 | - | 576 to 1,176 |
| FILTER write filters and matching listeners | `declare_filter_matching_listener` 734, `declare_filtered` 488, `unwatch_filter` 423 | 3,414 | 3,227 | doors 608 | 3,227 | L3-1, perf-tx (L3-3) | in L3-1 and L3-3 | 0 to 500 | - | 0 to 187 |
| REPLAY the replay and the Interests | `tell_rows` 1,027, `declared_value` 611, `send_change` 514 | 6,021 | 6,709 | - | 6,709 | (under) | L3-2 (held) | 0 | - | -688 |
| LIVE liveliness | `read_token_view` 839, `hand_lost_tokens` 507 | 2,345 | 6,154 | - | 6,154 | (under) | none | 0 | - | -3,809 |
| TASKS the tasks, the admin space, encodings | `json::escape_pieces` 586, `z_encoding_from_substr` 264 | 1,876 | 2,561 | - | 2,561 | (under) | none | 0 | - | -685 |
| area | | 155,270 | 55,451 | | 55,451 | | | 50,900 to 75,247 | 18,946 to 20,346 | |

The DECL row's estimate holds L3-1's acceptance (api -10,000 or more on the rebased rows, the engine's
bytes of the declarations one door each) and the core's half (section 4.6). The READ, PUT and GROUP
estimates are each lane's deletions read against the bodies above; the lanes state their targets in
instructions (PUT) or across three areas (READ, GROUP), so the sessions figure here is this lane's
estimate of their deletions in this area, not theirs.

## 4. The structures this lane adds

### 4.1 WS-1: the faces' watchers one table, a listener a row of the session's plane

**Deletes.** The hub of `wz-capi-pico` (`connectivity.rs`): `Connectivity` with its `Table`,
`ListenerRow`, `Standing`, `PlaneShares` / `HubShares`, `KeptListener`, `Call`, `LetGo`,
`admit`, `next_listener`, `take`, `let_go`, `fan` and `on_face_row`, and the session's one
watch that fed it (`session_ext.rs` `hub_watch`, `tell_hub`). The trait's history trio (`SessionApi::begin_face_history`, `announced_face_link_at`,
`end_face_history`) and the record's history behind it on the engines that implement it.

**Replaces with.** The session's face plane (`face_plane::FacePlane`) stays the one mechanism that
takes each change out once and tells it; the sinks of the session's own parts stay its list. Beside
them it holds one value of a type the engine's callbacks name (`EngineCallbacks::FaceListeners`,
`()` for an ABI whose programs declare none): the listeners of the program, which it asks whether
any listens, tells each change and closes (`face_plane::FaceListeners`). The pico ABI's are
`connectivity::Listeners`, a row for each listener its limits admit, the transport listeners' rows
before the link listeners'. An arrival is told along the rows and a departure back along them,
which is zenoh-pico's order of a transport and its links. A row is the listener's gate and nothing
beside it: its id (free, held by a listener, or retired), the thread calling it, and the closure
behind its mutex with the number of the first change it is owed (`since`, read as its declare's
history begins). An undeclare waits on the gate for a call on another thread, and a call of its own
thread ends the listener as it returns. A session keeps no more than the plane and the hub took
(`a_listening_plane_is_no_larger_than_the_plane_and_hub_it_replaces`).

**Read first as one table of watchers, and folded.** The first form made the plane's rows hold
sinks and listeners alike, with ranks, standings and a count of calls for each. It measured +4,175
on the api image and +3,784 on the ship image with the hub gone: the plane repeated what each
listener's own gate already says, and the copy-in and copy-out of a row was made once for each rank.
A watcher's state is kept in one place, so the plane keeps none of a listener's.

**What stays, read.** The history is read with no lock held, so each announced row is still copied
out under the session's lock one at a time (`Session::announced_face_link_at`); moving the walk
into the engine moves that round trip, it deletes nothing. The changes untold held in their cells
(each place's `Untold`, ordered by the plane's ring of seats) stay too: a change made while a history is read must be held for after it
(the held test `a_history_is_one_state_whatever_changes_while_it_is_read`).

**Step 2 of the CONN replacement (WS-1s): a queue of seats in place of the stamps.** The
earlier reading ("an epoch ring, about 200 B either way, no structural win") assumed the stamps and
the walk that orders by them stay beside a ring. They do not: the plane keeps one ring of seats,
a seat a change, each naming the cell (a face's place, a joined link's place, a member's row) whose
change it is, and the hand-out pops the front seat and takes the first change of that cell. Deleted
with it: `Order::next` and `Order::stamp`, the stamp in each `Untold` (`came: Option<u64>`,
`went: Option<(u64, T)>` become `bool` and `Option<T>`), `Untold::first` and
`MemberChanges::first`, and the walk of every place and member row that picked the lowest stamp
(`Pick::offer`'s stamp arm). A cell holds its arrival and its departure at most, so two seats a
cell (`SEATS_PER_CELL`) bound the ring and it has no full case: the seats are lent beside the
plane (`SeatedPlace`, `told::FACE_SEATS` in the cooperative engine) and a member table that
grows its rows past the build's asks the ring for two seats more as it grows each row
(`EventSink::room_for_member`), so a push never allocates.

Target: code at or under the stamps' (the ring's push and pop against the stamp, the lowest-stamp
walk and the two `first`s); measured against the merge-base, the numbers in the register row.
RAM per cell, 32-bit target (u64 aligned to 8): a face's or a joined link's `Untold<T>` loses 24
less the alignment of `T` (16 to 20 B), a member's `Untold<()>` 32 to 2 B (30 B), and each
cell gains two 4-byte seats (8 B): at least 8 B less a cell. Once a plane: `Order` loses its
`u64` stamp and gains the ring's pointer and three 32-bit counts, its heap flag beside its other
flags: 32 to 40 B (+8). So no build grows: one cell, the least a build holds, is 0 B, and each
cell more is 8 B less or better. On a 64-bit host `Order` is 48 B (+16) and a face cell at least
8 B less, so a host build of one face would be +8 B; the ship image (an x64 host) reads that.

**Step 3 of the CONN replacement (WS-1o): the order's marks in one word.** The ring's
fields lie flat in `Order` (no `SeatQueue` of its own, whose pointer and three counts padded to
a word more), and its three flags (`owed`, `telling`, the heap's cells) share one 32-bit word
with the count of histories read (`Marks`: the flags in the top bits, the count, at most 2^29 - 1
and held there as the word's count was at its most, below them).

**Step 4 of the CONN replacement (WS-1f): the fold.** Measured, step 3 moved its RAM into code
(api +370, ship +345 against step 2): each arrival's and departure's hold of the ring was copied
into every site that holds one, and the ship image, built for speed, copies each listener row's
call into every row of the hand-out's walk and again into a declare's history. The hold of a
change (`Order::hold`) and a row's call (`ListenerGate::tell`) are each one body out of line.
The count of faces refused for places their departures held (`Order::refused_held`,
`FacePlane::refused_for_untold`, `refusals_held`, `FaceReports::refused_for_untold` and its
forwards, `SessionState::note_refused_for_untold`, and the walk of every place each refusal ran to
feed it, `Telling::full_for_untold`) is withdrawn: nothing read it outside its tests and no preset
counts it. The refusal itself stays, observed by its outcome
(`a_place_owing_a_departure_refuses_a_face_until_it_is_told`). `Order` is then the pointer,
four 32-bit words and the count of the changes taken: 32 B on either width, the stamps' `Order`
(the test `an_order_takes_its_counts_and_no_padding`). So a plane is 0 B and each cell 8 B less
or better, on a 32-bit target and on a 64-bit host alike.

**The verdict of steps 1 to 4 (WS-1v).** Read whole against the merge-base of step 1
(8be639469a) at the tip of step 4 (f5d185d031), in two receipts that chain (e1bf4d75e7 against
8be639469a: api -1,480, ship +2,772; f5d185d031 against e1bf4d75e7: api -312, ship -6,740):
nostd 0, pdef 0, api -1,792, ship -3,968, and RAM less in every image. No path of the hub stays
beside the plane. The ship image's growth at step 3 is paid by step 4, whose two bodies out of
line take `tell_faces` from 9,490 to 3,120 B there.

**RAM.** The listeners lie in the plane's place in the session's region; the hub's array of kept
listeners, its table and its watch go. The unit test above states both.

**Held by.** `history_tests` of `wz-capi-pico` (six, and the two red-first guards: a change
another thread makes while a history is read is told after it; a listener declared inside a call
is told each face once), `listeners_tests` beside them (pico's order, each plane's share, a listener
undeclared inside its own call ended as the call returns), the plane's tests and the coop engine's
face tests.

### 4.2 WS-2: one locator reader, in the driver

**Deletes.** The four readers of an endpoint's text: `endpoint::read_endpoint` with
`EndpointView::link_config` and `host_port` (unicast links), `group_locator::parse_group_locator`
(1,359 B, a group's), `scouting_host::parse_multicast_locator` (412 B, the scout's) and the door's
`endpoint::kept_text`; and the session's copies of the text (`LinkTexts::copied`, `dialled_text`).

**Replaces with.** One `Locator::read(text) -> Locator` (protocol, address, port, the metadata and
configuration spans as offsets into the text) in L0, the layer that opens the socket, called once per
endpoint where the config hands it over; every reader (link, group, scout) takes the `Locator`. The
text is kept once, in the config's own store, and the reports write it from there by one writer
(`EndpointText::write`, moved with the reader).

**Why at most zenoh-pico's.** zenoh-pico reads a locator by one body (`_z_locator_from_string` 423
B, `_z_endpoint_config_from_string` 299, parse of host and port 457) in its driver, and keeps it as
strings it copies and frees (`_z_locator_copy`, `_free`, `_strlen`, `_eq`: about 4,700 B of its
driver in all). WS-2 is one reader of spans over a text that is never copied, so it holds the reader
and none of the copy, free and length bodies. The sessions area keeps no text at all, which is
zenoh-pico's bound (0).

**Performance.** Open-time only: the endpoint is read once where today the link, the group and the
scout each read it. No message's path changes. Stack: no `EndpointView` per reader.

**Held by.** The endpoint, group-locator and scouting-locator tests as they stand (each reader's
cases become the one reader's), and the reference's own locator tests run on wz. Added, red first:
the one reader refuses each text one of the four readers refuses today, and accepts each one they
accept. Touches the session's config reading (open-links' accessor step) and the group's open
(l3-group G4): told to both before it starts.

### 4.3 WS-3: the scout one stepped body over the stack's datagram sockets

**Deletes.** `LookupPort` and `PortPlace` (a table of function pointers over a place laid out for
the scout's own sockets), the `Drain` and `Taker` hand-off, `LookupSockets`' forwards, and the
Hello staging of the window (`HelloRecord`'s `stage`, `commit`, `cut_short`).

**Replaces with.** The scout reads and writes through the stack's datagram sockets, the type the
links already open (`StackSockets`); its step decodes each Hello where it lies and hands it to the
window's table, which dedups by zid as it stores. One body serves `z_scout` and the open's lookup,
as today.

**Why at most zenoh-pico's.** zenoh-pico's scout is one loop (`_z_scout_inner`, 1,992 B) over its
one socket type: open, send, read, decode, dedup, call. WS-3 is the same loop written as steps, with
no layer of its own between the loop and the socket; the window's table is the dedup zenoh-pico
writes as a list walk.

**Performance.** One indirect call less a datagram on a scout; open-time only.

**Held by.** The scout tests of `wz-capi-coop` and the reference's scouting tests; the lookup's
tests of the open (a node found by its scout, a scout no one answers). Added, red first: a Hello read
twice from two interfaces is handed once.

### 4.4 WS-4: the advanced subscriber and publisher rows of the session's tables

**Deletes.** The door's own state of an advanced subscriber (`declare_subscriber_state`,
`AdvSubState::keyexpr`, the miss listener's door rows), the host's walk of its rows
(`advanced_subscriber::host::Rows::retract`, `host::step`, `walk_machine`) and
`detect_publishers_on`'s second declaration of a liveliness subscriber.

**Replaces with.** An advanced subscriber is a subscriber row whose kind carries a miss column and a
recovery query; an advanced publisher is a publisher row with a cache column and a sequence. Both are
declared by the one declaration body, their liveliness token and subscriber by the same body as
plain ones (rows that name the advanced row as their owner), and a sample's miss check is a read of
the row's column in the delivery's one call.

**Why at most zenoh-pico's.** zenoh-pico writes the advanced entities as plain entities with a
state struct beside each (`_ze_advanced_subscriber_*`, `_ze_advanced_publisher_*`, its cache
`_ze_advanced_cache_*`, 1,947 B here). WS-4 keeps the state and drops the separate host and door
layers wz has around it, so what is left is the state's columns and the reads of them.

**Performance.** A sample of an advanced subscriber is checked in the delivery's call, not by a
second walk of the host's rows: fewer instructions a sample; a put of an advanced publisher writes
its cache in the put's one body.

**Held by.** The advanced tests of `wz-ext-pubsub` and `wz-capi-pico` (miss detection, recovery,
publisher detection, history) as they stand. Added, red first: a miss is told once whatever the order
the recovery's replies and the live samples arrive in.

### 4.5 WS-F: the session engine is no layer

**Deletes.** What is left, after the lanes of section 3, of the engine's session methods and of the
seam between the engine and the core: the traits `FaceSets` and those of `LinkPlan`, `AddedFaces`,
`Timing`, `FaceLinks`, `Ending`, `FaceWires` the lanes leave, and the engine's types that
parameterize the core's state (`EngineHalf`, `StateHolds`, `CoopSession`).

**Replaces with.** `docs/c-abi-architecture.md` section 5 (L4 calls L3; no engine keeps protocol
tables of its own) taken to its end: the doors call the core's `SessionState` through one guard of
the session's lock, and the core calls the transport (L2) and the driver (L0) by their own types. The
engine crate keeps the read task, the waits and the links (counted in driver and transport since
`0a76673413`) and no session work.

**Why at most zenoh-pico's.** zenoh-pico's session layer is one layer: a door calls
`_z_declare_subscriber`, which writes its list and sends. Without the seam, a wz job is the core's
body and the door; every value built only to cross the seam (an order, an ask, an answer) and every
trait forward goes, and those exist in no zenoh-pico job.

**Performance.** Every API call crosses one layer less: the order values (`NameAsk`, `RowOrder`,
`FilterAsk`) are not built, moved and read back, so a declare, a put's slow path and a get save their
build and their moves (instructions and stack). The hot paths keep their lanes' forms.

**Held by.** Every engine and door test as it stands; WS-F changes no behaviour. Read after the lanes
land: its estimate (4,000 to 9,000 B) is what the seam holds today less what the lanes take.

### 4.6 The declarations' core half: L3-1 (c)

L3-1 (lane `l3-decl-1216`) moves the engine's half of a declaration into one door each. The core's
half is 13,399 B against zenoh-pico's 5,283 for the whole job. The structure: a declaration is one
row written by one body over static facts of its kind (the callback's kind, the wire declaration,
whether an Interest asks for it, the key's policy), so neither the kind nor the storage form makes a
copy of `SessionTables::declare`, `undeclare_row`, `admit_listener` or `declare_keyexpr_on`
(`docs/size/steps/size-steps.md` SS-3, read again on the code L3-1 leaves). L3-1's owner takes it as
its step (c): `SessionTables::admit_listener`, `declare_keyexpr_on`, `declare_own` and `name_key`
made one body of the tables that reads the kind's facts, after (b) makes
`Session::declare_row` one door and moves its judgement into `SessionTables::declare`. It is
registered with L3-1 by that lane, not as a step of this note, and the DECL row's estimate (15,000 to
19,000) is L3-1's range whole.

### 4.7 Places: the layer's code counted in its area (not steps)

The core's L2 modules of section 1 (18,875 B: the send place, the face table and plane, a face's read
and rejoin, the dues) are counted in sessions only because the ledger places the crate there. They
are moved to transport the way `0a76673413` moved the engine's: by code, where readturn's S1 and
perf-tx's step 2 put them in the transport's crate, or by a ledger rule of the owner's. This changes no
image and is no win; it makes the comparison the one zenoh-pico's layers make (its face reads, its
send and its leases are in its transport). The READ and PUT rows count it in their "place" column.

## 5. What the steps cover, and what is left

| | low | high |
|---|---:|---:|
| over-bound jobs, sum of (wz - bound) | 105,001 | 105,001 |
| the lanes' and this lane's steps (section 3) | 50,900 | 75,247 |
| places (4.7, `a73668e755`, WS-2's move) | 18,946 | 20,346 |
| left over the bounds | 35,155 | 9,408 |
| the area at the end of the table | 85,424 | 59,677 |

The table does not reach the target at either end. What is left lies where the jobs are written
twice, once in each layer: DECL (up to 1,908), CONN (up to 3,187), QUERY (up to 8,695), PUT (up to 5,683), GROUP (up to
3,035), READ (up to 3,600), DELIVER and REMOTE (up to 4,650). The larger structures that cover it:

- **WS-F** (4.5), the engine no layer: 4,000 to 9,000, read after the lanes.
- **WS-R, one relation of the session's rows.** Every job left over is a plane that writes its own
  table, its own declare, its own pin and its own end (subscriber, queryable, token, querier,
  publisher, matching listener, watcher, get). One store of rows whose kind is a column of static
  facts makes declare, undeclare, pin and end one body each for every kind, as the told sets already
  made the replay (REPLAY is under its bound by 688 B) and the key arena made liveliness (under by
  3,809). `docs/design/d9-entity-relation.md` proposed this over the tables of 2026-12-10 and each of
  its steps was refused by its own reading (register, `D9-left`); WS-R is read again on the tables
  L3-1 and L3-5 leave, where the per-kind engine code it was measured against is gone. It is
  registered as a step not started, with no estimate until that reading.

With WS-F at its high end and WS-R taking what is left of the per-kind code, the area reaches its
bounds; the reading on L3-1's tip decides WS-R's estimate before its code. The structure that takes
WS-F and WS-R to their end, with the layers it deletes and its steps' estimates, is
`sessions-one-layer.md`.

## 6. The client and the peer

`pico-client-coop-nostd`, the same jobs:

| job | wz | zenoh-pico | over | owner, steps |
|---|---:|---:|---:|---|
| DECL | 14,266 | 4,892 | +9,374 | L3-1; 4.6 |
| PUT | 7,152 | 518 | +6,634 | perf-tx; 4.7 |
| READ | 5,469 | 1,476 | +3,993 | readturn; 4.7 |
| TEXT | 2,651 | 0 | +2,651 | WS-2 |
| OPEN | 5,550 | 3,828 | +1,722 | session-open, readturn S4 |
| REMOTE | 2,888 | 1,469 | +1,419 | perf-rx |
| REST | 1,338 | 31 | +1,307 | OC1, WS-F |
| FILTER, CONN, GROUP | 3,078 | 2,848 | +230 | L3-1, L3-3 |
| QUERY, REPLAY, TASKS, DELIVER, LIVE, ADV, SCOUT | 7,088 | 11,942 | -4,854 | (under) |
| area | 49,480 | 27,004 | +22,476 | |

`pico-client-coop-nostd-on-use` is the client with the on-use storage policy: +9,866 B over the
client, of them `wz_session_core::on_use` 8,925, `engine::open::on_use` 410 and `row_callback`
351 (the policy's column, paged rows and keys, `docs/size/steps/heap-native.md` N2). Its bound here
is 0 (zenoh-pico's allocator is in the heap area, 1,521 B); `docs/size/steps/size-steps.md` OU-1
(built) to OU-3 own it, and the client's rows above hold for the rest.

`pico-peer-coop`, read from the module lists of `2046ddc676` (the largest 30 of 218 wz modules,
49,636 B, and the largest 20 of 36 zenoh-pico files, 29,088 B). A module does several jobs where
its name does not say one, so a row here is a module's job, not a body's:

| job | wz modules | wz | zenoh-pico files | zenoh-pico | over | owner, steps |
|---|---|---:|---|---:|---:|---|
| the engine and its link-layer core | `engine` 12,522, `face_table` 1,217, `runtime_cell` 1,157, `face_rejoin` 649, `due_word` 523, `push::receive` 403 | 16,471 | `rx.c` 1,040, `weak_session.h` 1,569, `sample.c` 1,432, `cancellation.c` 935 | 4,976 | +11,495 | WS-F; readturn, perf-rx; `face_table`, `face_rejoin`, `due_word` places (4.7) |
| DECL, with the tables' other jobs | `session_tables` 10,333, `own_key` 1,888, `registry` 1,373, `declare::remote` 1,167, `wireexpr_resolve` 824 | 15,585 | `primitives.c` 3,250 (its put too), `session.h` 1,927, `subscription.c` 1,586, `resource.c` 1,323, `subscription.h` 587 | 8,673 | +6,912 | L3-1, WS-R; perf-rx (the remote rows) |
| PUT | `push::put` 2,409, `send_place` 2,186, `push::deciding` 574, `pubsub::in_place` 441, `publish_options` 411 | 6,021 | (in `primitives.c`, the row above) | 0 | +6,021 | perf-tx; `send_place` a place (4.7) |
| TEXT | `endpoint` 1,624, `address_text` 967, `locator_grammar` 750 | 3,341 | `config.c` 310 | 310 | +3,031 | WS-2 |
| SCOUT | `scout_port` 1,306, `hello_table` 948, `scout` 758, `scouting_host` 459 | 3,471 | `scout.c` 2,361 | 2,361 | +1,110 | WS-3, WS-2 (`parse_multicast_locator`) |
| OPEN | `open::region` 890, `open_source` 814 | 1,704 | `session.c` 4,446, `utils.c` 544 | 4,990 | -3,286 | (the engine's open is in its first row) |
| REPLAY | `replay` 849, `replay::at_once` 771, `session_tables::told` 468 | 2,088 | `interest.c` 4,077 | 4,077 | -1,989 | (under) |
| FILTER | `filter_verdicts` 555 | 555 | `filtering.c` 1,532, `filtering.h` 677, `matching.c` 403 | 2,612 | -2,057 | (under) |
| the rest | `encoding_hint` 400 and 188 modules | 12,078 | 16 files and `encoding.h`, `encoding.c`, `query.c` | 1,889 | +10,189 | split by body when a peer report keeps every body |
| area | | 61,314 | | 29,888 | +31,426 | |

The peer's over lies where the api's does: the engine, a layer zenoh-pico does not have (WS-F), and
the declarations' two halves (L3-1). It has no get, group or advanced module, so QUERY, GROUP and ADV
and their steps are not in it. Each step's `cases` in the register names the cases its bodies are in.

## 7. Performance

| structure | per message | per call or event | syscalls | stack |
|---|---|---|---|---|
| WS-1 | none on put or receive | a face's change: each listener called once from the plane, no second fan-out | none | none |
| WS-2 | none | the open: one read of each endpoint, not three | none | no reader's view per reader |
| WS-3 | none | a scout's datagram: one indirect call less | none | none |
| WS-4 | an advanced subscriber's sample: no second walk | none | none | none |
| WS-F | the slow path of a put: no order value built and moved | every declare and get: one layer less | none | the order values out of the frames |
| WS-R | none on a hit; a miss's pin one body | declare, undeclare, pin: one body each | none | none |

No structure here adds a lock, an atomic or a syscall on a message's path; the hot paths are the
lanes' (perf-tx, perf-rx, readturn), whose own designs state their instruction targets.

## 8. The register, the overlaps, and what waits

The register holds WS-1, WS-2, WS-3, WS-4, WS-F and WS-R as steps not started. Their owners: WS-1
`ws-conn-1216`, WS-2 and WS-3 `ws-text-scout-1216`, WS-4 `ws-adv-1216`, WS-F this lane
(`win-sessions-1216`; it is read after the other lanes' steps land and stays a design until then),
WS-R `l3-decl-1216` (set on that lane's branch). The steps of other lanes in section 3 are theirs to
register; this note registers none of them. Overlaps told before any code: WS-1 with readturn (it no
longer touches the change's carry), WS-2 with open-links (the session's config reading) and l3-group
(the group's locator), WS-F with every lane of section 3 (it takes only what they leave), 4.6 with
L3-1's owner (`l3-decl-1216`, which registers L3-1). Waiting: the register's rows refreshed on the
new boundary (the coordinator's), and a peer report that keeps every body, to split the peer's
engine, tables and rest by job.
