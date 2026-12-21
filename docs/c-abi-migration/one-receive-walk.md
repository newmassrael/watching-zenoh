# Lane one-receive-walk: one record view, one walk, one sink keyed by kind

Status: design, 2026-11-29, on `capi-c-engine-1128` at 7f8f67d0b2. Nothing in this document was
built or measured by the lane; every byte figure is read off the size ledger's per-body readings
named in each table. The structure it states is `twin-budget.md` section 3.0, layer L3: one
session, every face a row, the kind as data, one receive walk, one sink; shared state holds data
only. It replaces the diet targets of `capi-c-engine.md` section 4.5 (-410 to -760 B): the target
here is the receive at or under zenoh-pico's bytes per case, or each body that cannot reach it
named with why.

Judgement (fixed before any measure): the finished replacement shrinks both
`pico-client-coop-nostd` and `pico-api-coop-nostd` and does not raise the receive Ir of a Push;
a replacement that leaves the old path beside the new is not finished. Intermediate commits may
grow; each names the case bytes and the Ir it expects to move, and one that does not shrink at the
end of its step is reverted.

## 1. How zenoh-pico does the job, by line

zenoh-pico 1.10.2 (`vendor/zenoh-pico`), the unicast client from the read task to a callback.
Bytes per function are `capi-c-engine.md` section 4.5's (explain documents of 2026-11-29, schema
6); a function inlined into its caller is counted in the caller.

| step | rooted path @ needle | what it does | client B | twin B |
|---|---|---|---:|---:|
| read | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(` | one read into the one rx `zbuf`, a stream's length then the batch | 298 | 298 |
| walk of a batch | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(` | `while (_z_zbuf_len(&zbuf) > 0)`: decode one transport message, handle it | 445 | 445 |
| transport message | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `z_result_t _z_unicast_handle_transport_message(` | a switch on the MID: Frame, Fragment, KeepAlive, Close | 191 | 191 |
| walk of a frame | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_frame(` | the SN check, then per record: `_z_network_message_decode`, set its reliability, `_z_handle_network_message`; the next record is read after the last returned | 358 | 358 |
| decode | `vendor/zenoh-pico/src/protocol/codec/network.c` @ `z_result_t _z_network_message_decode(` and the per-kind decoders | ONE record type, `_z_network_message_t`, a tag and a union, slices aliasing the `zbuf` | 2,449 | 2,449 |
| the one sink | `vendor/zenoh-pico/src/session/rx.c` @ `z_result_t _z_handle_network_message(` | `switch (msg->_tag)`: `case _Z_N_DECLARE:` `_z_handle_declare`, `case _Z_N_PUSH:` `_z_trigger_push`, `case _Z_N_REQUEST:`, `case _Z_N_RESPONSE:`, `case _Z_N_RESPONSE_FINAL:`, `case _Z_N_INTEREST:`, `case _Z_N_OAM:` ignored | 659 | 773 |
| push | `vendor/zenoh-pico/src/session/subscription.c` @ `z_result_t _z_trigger_subscriptions_impl(` | key resolved, matching subscriptions taken under the lock, each called after it | 678 | 738 |
| request, replies | `vendor/zenoh-pico/src/session/rx.c` @ `static z_result_t _z_handle_request(`, `_z_trigger_queryables`, `_z_trigger_reply_partial` | a query to the queryables, a reply to its get | 415 | 1,025 |
| the group's walk | `vendor/zenoh-pico/src/transport/multicast/rx.c` @ `z_result_t _z_multicast_handle_transport_message(` and its read task | the same walk over a member's datagram | 20 | 3,986 |
| buffer kept or replaced, the rest | section 4.5's rows not repeated here | | 453 | 608 |
| **receive** | | | **5,966** | **10,871** |

What the code is: one record type every receiver reads; one walk per transport message and one
per frame; one switch on the record's tag that is the session's only dispatch; each case one call
into one plane. There is no event type a record travels in, no second record type a record is
converted to, no per-plane re-match of the kind, and no ingress policy (a client has none).

## 2. wz's receive, priced body by body

Readings: the API twin's per-body map of 2026-11-29 11:30 (`ts10-api`) and the client's of 12:14
(`tt7-client`), whole-body bytes summed over areas. These maps collapse a method's type path to
`<>::`; a body whose owner the name does not fix is marked (owner to confirm) and is priced, not
deleted, here. The control read (`read_control_in_place`, 5,083 / 2,431) and the fragment read
(`fragment_in_place`, 3,137 / 3,242) are `base-transport.md` T3 and T4 and are not counted.

| class | body | client B | twin B | what it is |
|---|---|---:|---:|---|
| read and walk | `UnicastRx::dispatch_datagram` | 2,051 | 2,108 | the batch walk: unit split, SN, frame header, the walk's call |
| read and walk | `drive::dispatch_copied` | 681 | 675 | the in-place control read's entry |
| read and walk | `drive::walk_records_in_place` and its record closure | 338 | (in `take_record`) | `RecordCarrier` unpacked, the walk's consumer |
| read and walk | `CoopEngine::drive_link` | 1,268 | 8,862 | the link's life carried out; the twin's inlines its peers' and the group's steps |
| read and walk | `read_direct` | 591 | (inlined) | the read's step over a face |
| read and walk, group | `GroupRun::step`'s `{closure#2}` | 0 | 14,522 | the group's second walk (B2's, `twin-sessions.md` 6.6) |
| read and walk, group | `FaceId::of_group_member` | 0 | 1,153 | a member's face (B2's) |
| conversion | `report_lent_record` + `lent_in_place` (inlined in the walk's consumer) | in 338 | in 5,311 | `WalkedRecord` matched per kind and made an `InPlaceRecord` holding a second enum of the same kinds (`LentRecord`) |
| conversion, group | `scope_lent_record` (inlined in `take_record`) | 0 | in 5,311 | a member's lent Declare re-made under its column (B2's) |
| walk consumer | `<closure as EachRecord>::take_record` (owner to confirm) | - | 5,311 | the walk's per-record body in the twin: conversion, member scope, the sink's `record` |
| decode | `network_message::read_push` | 2,905 | 3,008 | Push read into `PushRead` |
| decode | `network_message::read_declare` | 3,011 | 2,920 | Declare read into `lent::Declare` (the eager lent form) |
| decode | `read_interest`, `read_oam`, `read_response`, `read_request`, `read_response_final` | 1,800 | 5,358 | the other kinds |
| ext judging | `body_read::read_chain` | 1,348 | 2,190 | a chain walked and judged |
| ext judging | `ext_admit::judge_entry`, `judge_entries` | 969 | 1,535 | the per-entry verdict |
| ext judging | `chain::read_chain_into`, `ExtEntryIn<Lent>::read_into` | 467 | 394 | the lent Declare's eager chain (RD3 deletes) |
| per-kind dispatch | `DirectSink::event` (`hand` inlined) | 2,299 | 7,564 | the session's sink: `lent_push(&event)`, then a chain of guards each re-matching the record's kind (`response()`, `is_reply()`, `request()`, `declare()`), the group's notes and lock let go of and taken again |
| per-kind dispatch | `dispatch_iteration_event_with_local` (five registries) | 1,102 | 4,792 | each registry matching the event again: `InPlace` vs `Poll(FramePayload)`, then the kind |
| per-kind dispatch | `Subscribers::take_control_of_event` | 1,008 | 956 | the subscribers' control side over an `IterationEvent` |
| per-kind dispatch | `dispatch_network_message_in` (owner to confirm) | 898 | 1,120 | an owned message's dispatch in `session_actions` |
| per-kind handlers | `hand_lent_reply`, `hand_lent_query`, `hand_lent_declare` | 0 | 8,968 | the planes' work for one kind each (pico: request + replies 1,025) |
| delivery | `CoopEngine::deliver`'s `{closure#0}` | 752 | 6,275 | what the record's dispatch left to hand out, after each record that is not a Push |
| delivery | `hand_row_by_row`'s `{closure#0}` | 750 | 535 | a Push's rows pinned, each called with the session let go of |
| stats | `count_rx_record`, `RecordClass::of_lent` | 0 | 0 | not in these cases (`transport-stats` off) |
| rejoined | `lend_rejoined`, `end_rejoined` | 0 | 0 | defaults, empty |

The receive's sum in section 4.5's stages (15,274 / 38,479) stands; the rows above split it by
what each body does, and add the dispatch and handler bodies section 4.5 left out of its stages.

What the split shows: the bytes are not in one diet-able body. They are in four structures zenoh-pico
does not have: (a) a record travels inside an event (`IterationEvent::InPlace`) and every
consumer re-matches the event and then the kind; (b) two enums of the same kinds (`WalkedRecord`,
`LentRecord`) and the conversion between them; (c) the group's second walk and second sink
(B2); (d) a delivery pass after each record that is not a Push.

## 3. The target structure

Per `twin-budget.md` section 3.0, L3:

1. **One record view.** `RecordView`, one enum of the lent kinds, made by the one pull
   (`network_message::pull::hand_records`) where the bytes lie; the walk hands it as
   `WalkedRecord::Lent(view)` and the sink receives it as `InPlaceRecord` = the view plus the
   frame's place (reliability, SN, priority, sender), with no per-kind conversion. The kind is data:
   `InPlaceRecord::kind()` answers a `RecordKind` every build has, as `msg->_tag` is zenoh-pico's.
   Declare enters the view as `DeclareView` (the codec lane's RD3; the codec's design is
   `docs/size/steps/codec-parity.md`), which deletes
   the eager lent Declare's chain read.
2. **One walk.** `pull::hand_records` is the record walk of every face: a link's frame, a rejoined
   message, a group member's frame (B2 folds the group's walk into it). Each record is handed before
   the next is read, as `_z_unicast_handle_frame`'s loop does.
3. **One sink keyed by kind.** The session's sink takes a record through `EventSink::record` and
   switches on `record.kind()` once: Push to the subscribers row by row, Response and Final to the
   gets, Request to the queryables, Declare and Interest to the control tables. A record is no
   `IterationEvent`; the event type carries what is not a record (a link's life, its lease, a
   handshake, a wake). The registries take the record by kind (`dispatch_record`) and not an event,
   so the per-registry re-match (`dispatch_iteration_event_with_local`, `take_control_of_event`)
   loses its in-place arms.
4. **Shared state holds data only.** The face (`HeldFace`) and a group member's sender are the
   call's context, passed with the record, so receive stays parallel across faces.
5. **No copying receive.** The unicast copying receive is gone (`dispatch_link_event_in`,
   `dispatch_unit`, `UnicastRx::dispatch_frame` and `parse_frame_payload_out_of_line` are
   deleted), and the tokio runtime's unicast hands its records lent: a host's default intake
   (`RecordIntake for ()` in `wz-runtime-tokio/src/session_glue.rs`) hands each record where its
   frame lies. The group's walk lends its records too (B2), and so owned batches are gone in every
   build: no receive hands a table an owned record, a frame's outcome carries a list of no size
   (`FrameRecords` outside the session core's own tests), and the tables' and hosts' owned arms
   are deleted. What is left of the owned path is the projection of a lent record the lent form
   cannot carry (a payload in shared-memory slices, a key past the bounded buffer, a timestamp
   stack), which the tokio runtime delivers and the C library refuses (`rx-lent-only`).
   A unit that is not a `Frame` (a handshake, a KeepAlive, a Close, a refused JOIN or OAM) is
   read where it lies by one reader in every build, with an allocator or without
   (`inbound::read_control`, judged by `drive::read_control_in_place`): the no-alloc build's
   owned decode of such a unit into an `InboundFrame` slot (`dispatch_unit_borrowed`,
   `read_unit_in`, `decode_unit_in`, `decide_unit_in`) is deleted.

## 4. What the structure deletes, and the steps

Each step compiles alone and carries its red-making test; bytes are the step's expected move, Ir is
the receive's of one Push (client). "In" means the body is inlined into the named caller.

| step | deleted | client B | twin B | Ir |
|---|---|---:|---:|---:|
| S1 one record view | `LentRecord` (becomes `RecordView`, the one type) and `WalkedRecord`'s six lent arms (become `Lent`); `lent_in_place`'s per-kind match (in the walk's consumer) | -100 to -300 | -150 to -400 | -5 to -15 |
| S2 sink keyed by kind | `DirectSink::hand`'s guard chain over the record (`lent_push`, `response()`, `is_reply()`, `request()`, `declare()` re-matched per record) for one `match record.kind()` in `DirectSink::record`; the record no longer wrapped as an event to reach the sink | -150 to -400 | -300 to -800 | -10 to -30 |
| S3 registries by record | the in-place arms of the five `dispatch_iteration_event_with_local`, `take_control_of_event`, `dispatch_event_but_samples`, `dispatch_event_beside_subscribers`; `Registry::dispatch_record(face, record)` keyed by kind | -400 to -800 | -1,500 to -3,000 | -20 to -60 |
| S4 DeclareView (RD3) | `read_chain_into`, `ExtEntryIn<Lent>::read_into`, the lent Declare's wire-expression read; needs the codec lane's RD2 (de02b4e718) merged first | -300 to -450 | -250 to -400 | 0 |
| S5 copying receive deleted | first the adapter (`OwnedRecords`, `OwnedFrames`, `to_owned_outcome`, `with_ingress_qos`); then, after B2 (`twin-sessions.md` section 6.6, the group's walk lent), the nineteen `owned_records` sites, the registries' and hosts' owned arms, `OWNED_RECORDS` and `owned_records` deleted; not the three `drive.rs` control reads (section 3 item 5). Done: owned batches are gone in every build | 0 to -300 | 0 to -300 | 0 |
| S6 projection deleted | the owned projection of a lent record (`OwedToProjection`, `project_push`, `project_reply`, `project_request`), once the lent form carries what it exists for: a payload in shared-memory slices, a key past the bounded buffer, the timestamp stack; with it the tokio runtime's `RX_LENT_ONLY` assert | not measured | not measured | 0 |
| **this lane** | | **-950 to -2,250** | **-2,200 to -4,900** | **not up** |

What lending costs the router, measured after S5 (`wz-runtime-tokio/tests/router_hot_path_cost.rs`,
heap allocations and the bytes they ask for per forward of one Put, against the figures recorded
when the receive handed the router owned records):

| build | case | owned record | lent record |
|---|---|---:|---:|
| `routing-router-hat` | Drop, 1 subscriber | 4, 378 B | 2, 98 B |
| | Block, 1 subscriber | 2, 75 B | 2, 102 B |
| | Drop, 16 subscribers | 64, 6,048 B | 17, 728 B |
| | Block, 16 subscribers | 17, 735 B | 17, 762 B |
| `+ time-hlc` | Drop, 1 / 16 | 8, 424 B / 83, 6,364 B | 2, 112 B / 17, 952 B |
| | Block, 1 / 16 | 2, 116 B / 17, 986 B | unchanged |
| `+ pubsub-ts-stack` | Drop, 1 / 16 | 8, 424 B / 83, 6,364 B | 9, 482 B / 84, 6,422 B |
| | Block, 1 / 16 | 10, 554 B / 100, 7,484 B | 12, 846 B / 102, 7,776 B |

A Put the router may drop is sent the one encoding of its fan-out, as one it may not, so the lent
receive is cheaper there than the owned one was. What lending adds is 27 bytes a forward of a Put
that may not be dropped in the plain build, and in a build with `pubsub-ts-stack` the copy of the
lent Put each fan-out makes (one more allocation and 58 bytes a droppable Put, two and 292 a Put
that may not be dropped): that build records its routing on each destination's message, so no
fan-out is shared and the bytes must outlive the receive buffer.

## 5. Target bytes per case, and what cannot reach zenoh-pico in this lane

| case | today | after this lane | zenoh-pico | the rest, and whose |
|---|---:|---:|---:|---|
| client receive | 15,274 | 13,000 to 14,300 | 5,966 | decode 6,383 vs 2,449: `read_push` and `read_declare` are the codec's (codec lane, one generated codec); read and walk 5,090 vs 1,745: `dispatch_datagram`, `drive_link`, `read_direct` are `base-transport.md` B-steps; the in-place control read is T3 |
| twin receive | 38,479 | 33,500 to 36,300 | 10,871 | the group's walk 14,522 and `of_group_member` 1,153 are B2's (`twin-sessions.md`, one session with face rows); `deliver`'s closure 6,275 is the delivery pass after a record, which S3's per-kind planes leave to each plane's own hand-out (named, not taken here) |

What no step can take: a behaviour zenoh-pico lacks. Two are on this path: the ingress admit (a
policy a client has none of: its fast path must cost nothing where none is stated) and the session's
lock let go of before each callback (`hand_row_by_row`: zenoh-pico takes the subscription list under
its lock and calls after it too, so this one is parity, not excess).

## 6. Verification for the main session

Each step names its measurement point in its commit report: build
`pico-client-coop-nostd` and `pico-api-coop-nostd` at the step's SHA, the receive Ir of one Push
on the client, and the unit tests of the crates the step touched (`wz-session-core`, and
`wz-capi-coop` from S2). No budget or ratchet is raised by any step.

## 7. Instructions of a Declare: every stage, and its target

Section 4 prices a Push; this section prices the record that still costs more than zenoh-pico's. One
operation is one subscriber declared and undeclared by the peer, so two units, two records. The
case is `declare-recv` of `scripts/pico-compare.sh opcount`, over tcp; a figure is
(the count at 80 operations - the count at 16) / 64, read off the raw callgrind files with every
function's own instructions in exactly one stage, so a column sums to the whole. Two trees are read
and neither is the other's base: the preset at 03607b3626, before the relation's chart answers a
pair that parts with no wildcard and before a declaration's chain is judged as it is read, and the
package (`host-peer-ext-admin`) at 7902314bc0, after both. The preset's next count replaces its
column. Targets are the design's, not a measure.

Judgement: the same build against zenoh-pico, the preset and the package each, at or under
zenoh-pico's whole (4,067 to 4,080 as the machines count it). A step that moves instructions from
one build to the other, or that buys bytes with instructions, is no step.

| stage | what it spans in wz | zenoh-pico | preset | target | package | target |
|---|---|---:|---:|---:|---:|---:|
| 1 link and unit | the stream's read, `unit_walk::read_head`, `UnicastRx::dispatch_datagram`, `reads_on`; the package's `frame_in_place`, `admit_head_in_place` and its clock | 670 | 783 | 560 | 1,150 | 690 |
| 2 frame to record | `DirectSink::walk_lent`, `walk_records`, `lend_view`, `lend_slot`, `LentRecords::take_record`, `DirectSink::record` | 262 | 508 | 200 | 906 | 260 |
| 3 decode | `read_declare` and what it calls: the generated reader, the chains, the key | 1,117 | 1,111 | 800 | 981 | 800 |
| 4 entering and leaving | `take_session`, `DirectSink::declare`, `FaceTable::split_mut`, `end_held`, `CoreGuard`'s let-go | 258 | 408 | 130 | 573 | 150 |
| 5 choosing the table | `dispatch_declare_record` (the session's and the observer's), `dispatch_record_with_local`, `lend_ref` | 91 | 441 | 160 | 568 | 200 |
| 6 the peer's rows | `resolve_rows`, `bind`, `apply_undeclared`, the key's text taken and given back; the package's `RawRows`, `lent_raw_space`, `KeySpace::kept` | 1,181 | 572 | 450 | 1,261 | 800 |
| 7 the write filters | `KeyMeets::call`, the walk of the session's own rows, `relate` | 488 | 942 | 420 | 498 | 420 |
| **whole** | | **4,067** | **4,765** | **2,720** | **5,937** | **3,320** |

The targets leave the preset 1,347 and the package 747 under zenoh-pico. A step that comes to less
than its row is paid from that and named in its report; the whole is what is judged.

Where zenoh-pico does the same with less, by line, and what wz does instead:

- **2.** its frame walk is one loop that calls a decoder and a switch
  (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_frame(`);
  wz hands a record through six bodies, two of them by a table of functions, though a link's walk
  has one consumer.
- **4.** it takes a lock three times an operation, 86 each with its release
  (`vendor/zenoh-pico/src/session/interest.c` @ `_z_interest_process_declares(`); wz takes its lock
  once a unit and pays for each the take, the look at whether the session is live, the face's
  parts, the gets that ended, the filters' memo compared and the release: 204 in the preset, 287 in
  the package.
- **5.** its switch on the tag is the choice; wz matches the kind in the sink, in the session's
  dispatch, in the observer's and in the table's.
- **6.** the package's rows live in spans lent to it, and every step over them resolves the span
  again (`lent_raw_space`, eight times an operation, 201) and finds the id again.

The steps. Each deletes the body it replaces in the commit that replaces it, is counted on both
builds, and grows none of the three images (`nostd`, `pdef`, `api`).

| step | the structure | what it deletes | stage | preset | package |
|---|---|---|---|---:|---:|
| I1 one hold for a run of quiet units | the sink keeps the hold a quiet Declare leaves (`DirectSink::held`, the place a step's own hold is in already) and the next record takes it over. It is let go of before any call of the program, before a record that takes a face's send place, before the link is read again or waited for, and at the end of the take, so another thread waits for what one read brought at most. The gets that ended and the filters' verdicts are looked at once, as it is let go of | the take, the live look, the ended gets and the memo's compare of every unit after the first | 4 | -280 | -420 |
| I2 one body from a frame to a kind | one loop reads a record's id, and one body a kind reads the view and hands it to the sink's arm of that kind. A kind keeps a body of its own, so a Push's frame still holds no larger view | `lend_slot`, `LentRecords::take_record` and the function table (`dyn EachRecord`) of a walk; the group's walk and a rejoined message go through the same loop | 2 | -310 | -650 |
| I3 the kind read once | the arm of I2 names the kind and the kind names its table: the view goes to `dispatch_declare_view_with_local` | the matches of `dispatch_declare_record` and `dispatch_record_with_local` on a record already matched, and the second resolve of the table (`lend_ref`) | 5 | -280 | -370 |
| I4 the row found once | storage is resolved once a record and lent to each step; an undeclaration finds its row once, and the row says whether another names its entity | `apply_undeclared`'s further looks at the same rows (the find, the scan for a twin, the take, the alias) | 6 | -120 | -460 |
| I5 the unit's head read in place | a `Frame`'s id, its head, its gates and the start of its records' walk are one body with the walk of the datagram; the stage of a link's fragments is reached for a fragment and for a dropped `Frame` alone, so one body serves either stage. The package's clock read once a take is the single reader's | `UnitStage` and the two bodies of a datagram's dispatch it had, `RxReassembly::dispatch_in_place`, the lend of the Router taken for every unit, the calls between a unit's bytes and its records | 1 | -220 | -460 |
| I6 the declaration's reader | a chain is judged as it is read (done) and a body with none asks nothing of one | what the generated reader still asks of a body with no chain; the rest of it is the codec's | 3 | -310 | -180 |
| I7 a filter read by its facts | a pair is answered where it parts (done); the keys of the session's own rows are walked with the storage resolved once; a peer's row keeps whether its key met a filter, under the count of the filters' moves, so its undeclaration reads no key while they stand | the resolve of each row's span (`SpanCols::place`) at each step, and the second read of a key against every filter | 7 | -520 | -280 |

Verification. I1: a unit that calls the program lets go of the hold first; a close seen between two
units of a run leaves the second undispatched; a writer on another thread gets the lock between two
reads of the link; a verdict moved inside a run is published as the run ends. I2 and I3: the tests
of the walk as they stand, each kind handed once. I4: a twin of an entity keeps it declared, an id
the table does not hold changes nothing. No step changes what a callback is told or in which order.

Finished: the bodies named as deleted are gone, and the count of both builds is at or under
zenoh-pico's.

The whole, counted as above at 9dc3894d29 on one machine, every step in:

| build | zenoh-pico | wz | wz over zenoh-pico |
|---|---:|---:|---:|
| preset | 4,120 | 3,094 | 0.75 |
| package | 4,097 | 4,001 | 0.98 |

Both builds are under zenoh-pico, and neither reaches its target (2,720 and 3,320). The package's
largest bodies are the one that reads a Declare and hands it on (540), the one a link hands its
datagram to (512) and the session's and its peer's rows (365), over the spans those rows lie in. The images are smaller than the tree the steps started from, by
the sections the size verdict reads: `api` 136 bytes, `pdef` 296, `nostd` 1,008, and the RAM of
each unchanged. Two things hold that down where a record is read for links and for groups alike:

- the head of a unit and the judgement of a chain are one body each, out of line, and the read a
  link needs of a `Frame` with no chain is the one copy kept in line;
- a Declare alone is handed on inside the body that reads it. The other kinds are handed through
  one shared body, as a declaration is what a link carries in runs and they are not.
