# A multicast group as a face kind of the one L2 and L3 (group-face-kind)

Status: design, 2026-12-12, lane `group1-1212`, on main `d18e3baac2`. A structural size lane
(owner ruling 2026-11-29): this note fixes the target and what the replacement deletes before any
code; the branch then builds the new and deletes the old, and is judged at its finished tip. It
continues `docs/c-abi-migration/group-face.md` (G0 to G7, U5), `group-rows.md` and
`arch-api-mcast.md`, and applies `docs/c-abi-architecture.md` P1, P2, P5 and section 5.6's
owner table. Nothing here was built or measured by this lane; every figure names its reading.

## 1. Today's figure

The size ledger's explain at origin/main `d18e3baac2` (`size_ledger_gate.py --explain
pico-peer-coop pico-client-coop-nostd pico-api-coop-nostd --lines .`, run by the coordinator
2026-12-12), job by job, beside the committed ceilings of `deploy/size_ledger.json`
(`jobs.ceilings`):

| case | job | wz | zenoh-pico | ratio | ceiling (dated) |
|---|---|---:|---:|---:|---|
| `pico-api-coop-nostd` | `multicast` | 38,617 | 10,601 | 3.64 | 41,288 (2026-12-08; 55,681 on 2026-11-30) |
| `pico-api-coop-nostd` | `session` | 221,200 | 55,865 | 3.96 | 200,476 (2026-12-08), read over by 20,724 at that base |
| `pico-peer-coop` | `multicast` | 1,399 | 85 | 16.46 | none |
| `pico-client-coop-nostd` | `multicast` | 557 | 85 | 6.55 | 561 (2026-11-30) |

The job counts a byte by the source line that wrote it (`jobs.wz`: owners matching
`multicast|group|::join\b|member|datagram_peer|wz_session_mcu|join_decode|host_group`, and
`open_group` of `wz_runtime_coop::transport::state` in the twin), so the engine's turn arms that
lie in `engine.rs` and `engine/direct.rs` count in the `session` job, not here, except where a
`group.rs` line is inlined into them. In the same reading the twin's `wz_capi_coop::engine::group`
owner holds 12,370 B in 80 bodies of the `sessions` area. The image judgement (section 6) catches
both jobs.

## 2. zenoh-pico's same job, read by line

Pinned `vendor/zenoh-pico` `6a881c21dad1` (1.10.2). Bytes are the symbol sizes of the size base's
zenoh-pico reference of the full feature set (`pico-reference/a0cf1c219d9abd41`, multicast,
fragmentation, interest, query, liveliness on; 12,065 B over the job's files), beside the ledger's
10,601 read by line at the ruler's build.

| work | where (`vendor/zenoh-pico/src`) | bytes |
|---|---|---:|
| the receive: one switch on the transport message's MID; a Frame's member found by its source address, its SN checked against that member's ring, each network message handed to the session's ONE handler, the call unicast makes | `transport/multicast/rx.c` @ `switch (_Z_MID(t_msg->_header)) {`, @ `_z_handle_network_message(&ztm->_common, &curr_nmsg, &entry->common)` | 3,043 (`_z_multicast_handle_transport_message`, frame, fragment and join inlined) |
| a JOIN: a new member is a pushed peer entry (zid, SN ring, lease, fragment buffers), an old one renewed | `rx.c` @ `static z_result_t _z_multicast_handle_join_inner(` | in 3,043 |
| the read: a datagram into the common buffer, its source kept | `transport/multicast/read.c` @ `_zp_multicast_process_messages`, `_zp_multicast_read`, `_zp_multicast_read_task_fn`; `rx.c` @ `_z_multicast_recv_zbuf`, `_z_multicast_recv_t_msg`, `_z_multicast_update_rx_buffer` | 280 + 207 + 197 + 263 + 156 + 186 |
| the lease and the beacon: tasks on the transport, members swept by their `_received` mark, a JOIN each interval, a KeepAlive where nothing left | `transport/multicast/lease.c` @ `_zp_multicast_lease_task_fn`, `_zp_multicast_keep_alive_task_fn`, `_zp_multicast_send_join_task_fn`, `_zp_multicast_send_join`, `_zp_multicast_send_keep_alive`, `_zp_multicast_failed_result` | 665 + 365 + 245 + 276 + 92 + 285 |
| the transport: the common part's buffers and SNs, an empty peer list; the open sends one JOIN and waits for no member; the close sends a Close through the common send | `transport/multicast/transport.c` @ `_z_multicast_transport_create`, `_z_multicast_open_peer`, `_z_multicast_send_close`, `_z_multicast_transport_clear` | 593 + 438 + 111 + 92 |
| the session's view of it | `transport/multicast.c` @ `_zp_multicast_info_session`, `_zp_multicast_fetch_zid` | 173 + 129 |
| the UDP multicast link (L0) | `link/transport/udp/udp_multicast_posix.c` (`_z_listen_udp_multicast` 1,454, `_z_open_udp_multicast` 575, `_z_read_udp_multicast` 353, `__get_ip_from_iface` 310, `_z_close_udp_multicast` 288, the rest 196); `link/multicast/udp.c` (`_z_new_link_udp_multicast` 337, the rest 668) | 3,176 + 1,005 |

What zenoh-pico has not got for a group: a second session, a second step, a second send (it sends
through `_send_f` over the common part, `transport.c` @ `ztm->_send_f = _z_transport_tx_send_t_msg_wrapper;`),
a second reply path, a second telling of declarations, a second wait. A member is a peer whose
common part is a unicast peer's (`include/zenoh-pico/transport/transport.h` @
`} _z_transport_peer_multicast_t;`), and the one transport row of the session is a union of the
kinds (`transport.h` @ `_z_transport_multicast_t _multicast;`).

## 3. wz's same job today, body by body

Symbol sizes of the twin (`pico-api-coop-nostd`) at `83cff1b351` (main; the size receipt of tree
`7575c3bc`), pico-default beside where it differs. A body counts whole; generic copies summed.

| row | wz body | api | what it is | zenoh-pico's |
|---|---|---:|---|---|
| D look | `Session::group_look` | 5,873 | the group row's look: the end of its last session read, a join again made, a join the stack answered seated (`build_answered_join` 1,555), its send part placed, its due armed | none: `_z_multicast_open_peer` and the lease task |
| D step | `Session::step_group`, `Session::group_step`, `LinkRx::leave_group`, `Session::leave_group_row` | 3,528 + 1,422 + 959 + 142 | the group arm of the row's turn: the place held for the step's own sends, the session's step lent apart, its replies owed sent after | the read and lease tasks |
| D join | `GroupFaces::join_group`, `GroupRow::place`, `OpenHold::group_table`, `group_refused` | 1,975 + 1,191 + 856 + 361 | the join's parts made by value and moved into the group's row and the row's pump column | `_z_multicast_transport_create` 593 |
| B walk | `GroupStep::read_one`, `::begin`, `::settle` (instantiated over the engine's adapters `StepLink`, `SendsHost`, `MemberRejoin`) | 6,009 + 2,359 + 675 | the step: stop, carrier, held frames, beacon, the reads walked, the lease sweep | rx.c 3,043, lease.c 1,928 |
| E send | `tell_group` and its closures, `GroupTx::publish`, `GroupFace::ask`, `GroupTxCore` (`join_at_once`, `push_encoded`, `send_unframed`, `own_sends`), `multicast_tx_declaration` | 1,540 + 483 + 385 + 1,682 + 448 | a second fan-out of every declaration, retraction, ask and put over the group's own stage | none: the common `tx.c` |
| F replies | `GroupNotes::write_answer`, `::answer_owed`, `StageReplies::offer`, `RowReplies`, `MulticastReplySink` impls, `GroupFace::finals_of`, `DirectSink::answer_member` | 1,046 + 231 + 840 + 212 + 580 + 579 + 881 | the member's answers written by a reply path of the group's own | none |
| F members | `DirectSink::retract_member`, `Session::next_group_member`, `GapLost::row_of`, `RowCells::note_members` | 1,302 + 782 + 642 + 430 | a member's departure, the member list read for the doors | in `lease.c` and `rx.c` |
| A open | `TransportState::open_group`, `parse_group_locator`, socket ops | 6,695 + 1,712 + 1,353 | the stack's join of the group: kept (AD-3's, `arch-api-driver.md`) | link 4,181 |
| L2 kept | `MulticastDispatcher` (`ingest_join_qos`, `find_by_src`, `depart`, `session_duties`, `judge_rejoin`), the JOIN codec | 2,123 + 1,024 | the member table and the JOIN: zenoh-pico's peer list and `_z_join_decode` | in rx.c |

## 4. The target: one row, three halves, each owned by its layer

A group is a row of the face table whose kind is `Group` (`FaceKind::Group`, `RowKind::Group`:
landed, G1). Its read half, send half and session half are the ones every row has, and nothing of
the group is hosted by the engine beside them:

- **Read half (L2).** The row's read column holds the group's session as an L2 pump, the same kind
  of value a link's `DirectPump` is (`SessionPump`): built in place by the transport's one placing
  of a row (a new `TransportState::place_group` beside `place_link`), owning the receive half by value,
  the step state of the session core's one group step (`group_step::GroupStep`) and a handle on the
  member table, and stepped by the row's one walk (`Session::walk`) through the read column's one
  call, whichever kind the column holds. The group's L2 step is already ONE body for the C library and the MCU image, the
  session core's `group_step::GroupStep` (the MCU image's `PumpHost`, the engine's `SendsHost`);
  what goes is the engine's hosting of it apart from the row's turn, not the step.
- **Send half (L2).** The row's send place holds the group's transmit state as the link's wire:
  `GroupTxCore` over its driver is a `PlaceWire` already (`group_drive/driver.rs` @
  `impl<L: GroupPort, P: GroupTxPace> PlaceWire for GroupLinkDriver<L, P>`), so a put, a
  declaration, a retraction, an ask and a reply reach a group row through the one face walk
  (`FaceTx`), framed and numbered by the walk a link's are, with the JOIN a transport message of
  that wire. `RowTx::Group`'s second send part goes.
- **Session half (L3).** What the session tells the group is the face row's `set` column, the
  config's group statement (`GroupDeclarations`) read once at the placing; a member's declarations
  are the session's rows already (`5e1bad6ecd`); a member's query is answered through the face's
  records and drain (`FaceSink`), as a link's is.

The join and the rejoin are the row's placing, made at the row's due: a join the stack has not
answered places nothing and arms the due; one it answered places the pump and the send part where
they lie and sends the first JOIN before any frame (zenoh-pico's `_z_multicast_open_peer`); a
session that ended lets its pump go and arms the rejoin's due. The opening's state
(`GroupOpening`: first, seated, refused, pace, again) is the row's, in the group's row of the
table of groups, which stays as the face table's subtype table (`group-face.md` 3.3).

### 4.1 Who owns each fact moved

| fact | today | owner after | where |
|---|---|---|---|
| the group's session step state (beacon due, tick, resume, link open) | `GroupRun::step` in `GroupPlace` in the table of groups, reached by `GroupPump` handles | L2 | the row's read column (the group pump) |
| the receive half of the group's transport | `GroupSide::rx` in `GroupRun` | L2 | the group pump, by value |
| the send half and the transmit state (SNs, batch, counts) | `GroupRow` in the table of groups, `GroupTx` handle in `RowTx::Group` | L2 | the row's send place as its wire; counts read by L4 as today |
| the member table (zid, SN ring, lease per member) | `MemberPlace` in the table of groups | L2 | unchanged: the table of groups, reached only through the pump |
| the opening of the group (first, seated, refused, pace, again) and its rejoin time | `GroupFace::opening`, `rejoin_at_us`, `passed_over` in `EngineState`'s groups | L2 | the group's row of the table of groups, read at the row's due |
| what the session tells the group | `GroupFace::declarations`, `GroupTx::declarations` (two copies) | L3 | the face row's `set` column, one copy |
| a member's query generation and reply sink | `GroupFace::generation`, `GroupFace::replies` (`MulticastReplySink`) | L3 | the face's records, as a link's |
| the owed answer of a member's Interest | `RowCells::owe_answer` (G7) | L3 | the face's owed answer (`FaceRecords::owed_answer`), as a link's |
| the row's kind, place and due | the face table (L0) | L0 | unchanged |
| the group's plan (parsed endpoint) | `GroupTable::plan` | L2 | unchanged |

No table and no copy is added above its owner: the engine keeps no group state of its own after
the branch, and `GroupFace` goes.

## 5. What the replacement deletes, by name

`crates/wz-capi-coop/src/engine/group.rs`: `GroupPump`, `GroupRowPart`, `GroupJoinPart`,
`PendingJoin`, `GroupColumn`, `GroupPlace`, `GroupRun`, `Vacant`, `SessionStep`, `StepLink`,
`StepSends`, `StageOf`, `SendsHost`, `HeldRow`, `RowSends`, `GroupReads`, `GroupLent`, `GroupStep`,
`StepReader`, `walk_reads`, `RowDue`, `DriverPace`'s engine half, `GroupRowPlace`, `RowReplies`,
`StageReplies`, `GroupNotes`, `GroupRecords`, `GroupSide`, `awaited_input`, `AwaitedReads`,
`read_awaited`, `awaited_alone`, `WAKE_LEFT_MOST_MS`, `GroupFace` (and `GroupFaces`), `GroupTx`,
`GroupPush` and its impl, `GroupPut`, `tell_group`, `ask`, `told_refused`, `sent_literal`, `asked_on`,
`Answering`, `InRow`'s reply enqueue impl, `ClockPace`, `GapLost` (its rows move to the member
table's departure, U5a).

`crates/wz-capi-coop/src/engine/direct.rs`: `Session::group_look`, `group_step`, `step_group`,
`group_row_turn`, `lead_group_row`, `group_entry`, `gives_group`, `answer_owed`,
`leave_group_row`, `group_sent`, `mark_group_due` (its one use becomes the row's due),
`batch_group_rows`, `join_group_rows`, `first_group_steps`, `build_answered_join`,
`note_group_waiting`, `AwaitedGroup`, `GroupRowHold`, `GroupTxOf`, `RowTx::Group`,
`ReadColumn::{group, group_mut, take_group, group_column}` and `ReadColumn::grouped`,
`LinkRx::{group_column, leave_group}`, `DirectFace::{place_group_tx, seat_group_tx, group_place}`,
`GroupPlaces::lend_group`, `DirectSink::answer_member`'s group arm.

`crates/wz-capi-coop/src/engine.rs`: `upkeep_group` (both forms), `group_row_place`,
`join_groups`' second body, the `Groups` trait's group arms that read `GroupFace`
(`group_refused`, `group_join_judged`, `group_link_judged`), `put_on_group_rows`, `ask_group`,
`tell_groups` and `tell_groups_declared` of `Replays`.

`crates/wz-session-core`: `multicast_reply_sink`'s use by the coop engine (the module stays for
the lwIP session, `group-face.md` 5, until that session takes the owed rule), `group_step`'s
`GroupHost` methods no holder uses after (`offer_held`, `flush_before_close` if the pump's send is
the wire).

Kept, and why: the member table (`MulticastDispatcher`, zenoh-pico's peer list), the walk of a
datagram (`multicast_rx`, zenoh-pico's `rx.c`), the session core's one group step
(`group_step::GroupStep`, `lease.c`'s tasks as one due), the JOIN codec, the open of the stack's
sockets (`open_group`, AD-3's), the table of groups as the subtype table.

## 6. Targets, fixed before the code

Basis (corrected 2026-12-12, before any code, after reading the bodies): the session core's
`group_step::GroupStep` is already the one step body of the MCU image and the engine, so it
stays (9,043 B instantiated in the twin), and most of the engine's group bodies are behaviour the
face kind keeps: the rejoin's pace and the refusal's judgement (`upkeep_group`, `group_refused`,
`listen_again_pace`), the asks of a join (keyexprs, liveliness, filters), a member's answers and
its retraction, the group's dialect of telling (`tell_group`), the counters. What goes is the
choreography that repeats the link's turn and the parts moved by value:
`Session::group_look` 5,873, `Session::step_group` 3,528, `Session::group_step` 1,422,
`GroupFaces::join_group` 1,975, `build_answered_join` 1,555, `GroupRow::place` 1,191,
`LinkRx::leave_group` 959 (16,503 B, whole symbols of the twin at `83cff1b351`), against which
the row turn's `Group` arm and the placing in place add back the behaviour they hold. The
figures first written here (image -18,000, job 30,000) had no such basis and are withdrawn.

| measure | base (`d18e3baac2`) | target at the tip |
|---|---:|---:|
| `pico-api-coop-nostd` image (size verdict `api`) | base | at most base - 6,000 (estimate -6,000 to -10,000) |
| `pico-default` image (`pdef`) | base | at most base - 6,000 (estimate -6,000 to -10,000) |
| `pico-client-coop-nostd` image (`nostd`) | base | at most base (builds no group) |
| `multicast` job, twin | 38,617 | at most 35,000 (zenoh-pico 10,601) |
| `session` job, twin | 221,200 | at most 221,200 |
| `engine.rs`, `engine/direct.rs`, `engine/group.rs` lines | 28,202, 15,166, 6,827 | each fewer |
| receive Ir of a member's Frame, put Ir on a group | pc5 at base | not above base |

The Ir commands for the coordinator on pc5, base and tip:
`PICO_CMP_TRANSPORT=multicast bash scripts/pico-compare.sh subprofile` (receive) and
`PICO_CMP_TRANSPORT=multicast bash scripts/pico-compare.sh opprofile` (put).

### 6.1 What stays above zenoh-pico after the branch

At the target the job keeps about 24,400 B above zenoh-pico's 10,601. By body (whole symbols of the
twin at `83cff1b351`), in three shares:

**Capabilities zenoh-pico's group has not got (kept; about 5,400 B):**

| body | bytes | the capability |
|---|---:|---|
| `MemberRejoin::let_go_every`, `MemberRejoin::rejoin` (`face_rejoin`) | 968 + 490 | a member is a peer row of the face table, its declarations rows of the session, let go of and taken again by its rejoin; zenoh-pico drops a member's state at its lease |
| `MulticastSocket::drop_sent_by` (`wz-runtime-posix`) | 645 | the session's own datagrams dropped on the socket, not walked |
| `MemberAnswer`, `MemberAsk::owed`, `SendTo::answer_group` | 185 + 162 + 137 | a member's Interest answered with the session's declarations; zenoh-pico answers it in its session job |
| `MulticastReplySink` (lwIP's and the MCU image's) | 580 | the MCU image's replies on a group |
| `SessionFsmMulticastCompiled`, `MulticastPeerCompiled` | 135 + 130 | the group's and the member's machines from SCE |
| `tell_group`, `GroupFace::ask`, `Groups::ask_group` and its asks | 1,443 + 385 + about 200 | the group's statement of what it is told (`GroupDeclarations`: keyexprs, ids, retractions, the asks of liveliness and filters); zenoh-pico tells a group as a link |

**Structure the steps after this branch take (about 14,400 B, registered as GKN-1 to GKN-5):**

| step | bodies | bytes | zenoh-pico's | gap |
|---|---|---:|---|---:|
| GKN-1, the open: one placing that makes the group's transport and sends its first JOIN, the stack's join of the sockets kept apart (`arch-api-mcast.md` MC-2) | `TransportState::open_group` | 6,695 | `_z_multicast_transport_create` 593, `_z_multicast_open_peer` 438, `_z_open_udp_multicast` 575, `_z_listen_udp_multicast` 1,454 | about 3,600 |
| GKN-2, the walk: the group step read against `rx.c` and `lease.c` (`arch-api-mcast.md` MC-3) | `GroupStep::read_one`, `::begin`, `::settle` | 6,009 + 2,359 + 675 | `_z_multicast_handle_transport_message` 3,043, `lease.c` 1,928 | about 4,000 |
| GKN-3, one locator: the group's endpoint read by the link's one endpoint parse | `parse_group_locator`, `is_group_endpoint`, `opened_group` | 1,712 + 98 + 224 | `_z_endpoint_udp_multicast_valid` 172, `__get_ip_from_iface` 310 | about 1,500 |
| GKN-4, one framer: the group's transmit state framed by the link's `TxWire` walk, not its own | `GroupTxCore::{join_at_once, push_encoded, send_unframed, own_sends}`, `multicast_tx_declaration`, `TxWire::offer` | 1,682 + 448 + 298 | the common `tx.c` | about 2,400 |
| GKN-5, the member table as zenoh-pico's peer list, and the table of groups laid by the arena's plan | `MulticastDispatcher` (`ingest_join_qos`, `find_by_src`, `depart`, `session_duties`, `judge_rejoin`), `let_go_of_member`, `join_patch`, `OpenHold::group_table` | 2,123 + 217 + 201 + 856 | `rx.c`'s peer entries, `_z_multicast_transport_create`'s list | about 2,900 |

**The engine's group behaviour this branch keeps (about 4,600 B):** the rejoin's pace and the
judgement of a refused join (`upkeep_group`, `group_refused`), a member's departure told to the
program (`DirectSink::retract_member` 1,302, `Session::next_group_member` 782), the counters of a
group read by the doors; zenoh-pico holds the like inside its lease and receive tasks. Read again on
the branch's tip, by the explain, before any step is filed for them.

The scouting port over a group (`scout_port::open<LookMembers>` 2,091 and its family) is the
`scouting` family's and not this job's.

## 7. Steps on the branch

Each step compiles and keeps every group test by name; the branch's old path is gone at its tip.
The row's one turn with a kind's life look and pump step under one choreography is S1's (S1R-4,
one walk a turn; S1R-5, one wait; `s1-link-life-owner.md`), by the boundary agreed with that lane
(section 8): S1R-4 builds the turn, and GK2 puts the `Group` arm on it, so the choreography is
built once.

| step | change | deletes | tests that hold it | estimate (twin) |
|---|---|---|---|---:|
| GK4 | one reply path: a member's query and Interest answered through the face's records and drain | `RowReplies`, `StageReplies`, `GroupNotes`, `GroupRecords`, the coop engine's `MulticastReplySink` | `owed::an_answer_the_socket_refuses_part_of_is_owed_and_written_whole_with_one_final`, `owed::a_final_the_socket_refuses_stays_in_its_row_and_leaves_on_a_later_walk` | 1,500 to 2,500 |
| GK3 | one placing: the join and the rejoin built where they lie in the row, at its due | `GroupFace`'s parts moved by value, `GroupFaces::join_group`'s parts, `GroupRow::place`'s by-value parts, `build_answered_join`, `first_group_steps` | `a_join_is_built_in_its_row_and_owes_the_row_nothing`, `a_lost_group_is_joined_again_at_its_rows_due`, `a_groups_row_replaces_a_join_in_place_and_closes_a_refused_joins_transport` | 2,500 to 4,000 |
| GK2 | the group's look and step as the `Group` arm of the row's one turn (on S1R-4) | `Session::group_row_turn`, `lead_group_row`, `group_look`'s and `step_group`'s choreography, `group_step`, `LinkRx::leave_group` | `every_row_a_read_walks_is_turned_by_the_one_row_turn`, `place_tests`, `split_tests`, `side_tests`, `tests::host_group` | 1,700 to 2,500 |
| GK1 | the group row's telling through the face's walk (`FaceTx`), its send part the row's wire | `GroupPlaces::lend_group`, the second `FaceTx::tell_group`, `put_on_group_rows`'s held forms where the face walk's take them | `tests::group` (declarations, retractions, puts on the group), `an_operation_tells_the_group_through_the_group_rows_send_place`, `a_put_on_a_group_is_written_with_the_session_free` | 300 to 1,000 |

Order: GK4, GK3, then GK2 once S1R-4 is on main (or on the branch S1 names), then GK1. A test that
names a deleted body's internal counter (`Takes::group_*`) is rewritten against the behaviour it
guards, the counter kept where the behaviour is the row's (`face_turns` by kind).

## 8. Boundaries with other lanes

| lane | its bodies | boundary |
|---|---|---|
| S1, one driver of a face's life (`s1life-1212`, `s1-link-life-owner.md` 8) | the link's life value (`Link`, `DialRow`, `TablePlace`), `DirectFace::{next_input, take_dial_answer, departure_of, read_node, dial_endpoint}`, the engine's `Face::opened`, `LinkIo`, `StateLook` | agreed with that lane 2026-12-12: the face row's shape (`DirectFace`'s fields) is S1's; the group's read column, its send part and `TransportState::place_group` are this lane's; neither writes the other's bodies; where both write `Session::look`, `Session::row_turn` or a field of `DirectFace`, the lane that lands second merges onto the first. `place_group` makes no `Link` value. The row's one turn (S1R-4) is S1's; GK2 is its `Group` arm, after it |
| D2, multicast the session's one transport (`sized-d2-1210`, `d2-multicast-one-transport.md` 8.3) | MP11: a member's declarations as the session's rows (`MemberDeclarations`, `MemberKeyexprs`, `MulticastDispatcher::departed`) | this branch deletes none of MP11's bodies and reads the member table through its interface; whichever lands second merges |

## 9. What this note does not claim

- No figure of section 6 is measured; the deletion's bytes are whole-body symbol sizes, which
  overcount where a body's lines are shared, and what the `Group` arm and the placing add back is
  an estimate by analogy with the link's (`Session::look` 2,587, `place_link_session` 2,936).
- That the row turn S1R-4 builds takes the group's lock order (a row's read slot, then its send
  place, then the session's lock, `engine/direct.rs`'s module doc) without a change of its own:
  GK2 reads it on S1's branch first and says so in its commit.
- The work form (`wz_round`) keeps its task-driven join until GK3's tip says how it builds.
