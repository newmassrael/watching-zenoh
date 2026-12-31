# A multicast group as a face kind of the one L2 and L3 (group-face-kind)

Status: design, 2026-12-12, lane `group1-1212`, on main `d18e3baac2`. A structural size lane
(owner ruling 2026-11-29): this note fixes the target and what the replacement deletes before any
code; the branch then builds the new and deletes the old, and is judged at its finished tip. It
continues `docs/c-abi-migration/group-face.md` (G0 to G7, U5, which carry the group rows lane's R1 to R4) and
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
| the owed answer of a member's Interest | `RowCells::owe_answer` (G7) | L3 | an `OwedAnswer` as a link's, kept in the row's cells (`RowCells::owed`) |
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

Kept, and why: of the member table (`MulticastDispatcher`, zenoh-pico's peer list), the member's
machine and its row alone, until U5-7 moves the machine to the table engine (GKN-5 folds the rest
into the member's peer row); the walk of a datagram (`multicast_rx`, zenoh-pico's `rx.c`), the
session core's one group step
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

| measure | base (`d18e3baac2`) | target at the branch's tip |
|---|---:|---:|
| `pico-api-coop-nostd` image (size verdict `api`) | base | at most base - 5,500 (estimate -5,700 to -9,300, the sum of section 7) |
| `pico-default` image (`pdef`) | base | at most base - 5,500 (estimate -5,700 to -9,300) |
| `pico-client-coop-nostd` image (`nostd`) | base | at most base (builds no group: 307 B of group symbols, no `GroupStep`) |
| MCU multicast image `deploy/mcu-multicast-e2e`, `thumbv7m-none-eabi` and `thumbv7em-none-eabihf` | base | text at most base, data + bss at most base, on both |
| MCU two-session image `mcu-freertos-two-session` (`stack_frame_gate.py` key `frt2`) | 6,080 | static chain at most base |
| `multicast` job, twin | 38,617 | at most 35,000 (zenoh-pico 10,601) |
| `session` job, twin | 221,200 | at most 221,200 |
| `engine.rs`, `engine/direct.rs`, `engine/group.rs` lines | 28,202, 15,166, 6,827 | each fewer |
| receive Ir of a member's Frame, put Ir on a group | pc5 at base | not above base |

Every tip reported, not only the last, holds the rows of the three images and the two MCU images
at or below base: a step that moves bytes from one image to another is not reported.

`GroupStep` is the session core's, linked by the MCU images through `wz-session-lwip`'s
`multicast_drive` and `wz_session_mcu::group_drive::MulticastPump`, so a change to it is judged on
them as well. No Zephyr image builds a group (`deploy/zephyr-admin-node` enables neither `group`
nor `transport-multicast`, and the one run of `deploy/upstream_parity.json` is the unicast W1),
so the MCU judgement is read on the two images Layer Q builds, by the coordinator, at base and tip:

- `deploy/mcu-multicast-e2e` (Layer Q.5, `scripts/run-ci.sh` @ `# ── Q.5`), for each of the two
  triples: `WZ_LWIP_PORT=<the cross-test port> cargo build --release --manifest-path
  deploy/mcu-multicast-e2e/Cargo.toml --target <triple> --bin mcu-multicast-e2e`, then
  `bash scripts/check-footprint.sh <triple> multicast-e2e` (text, data, bss);
- `mcu-freertos-two-session` (Layer Q.frt2): `WZ_FREERTOS_CONFIG=@deploy/mcu-freertos-demo
  WZ_LWIP_PORT=crates/lwip-sys/port/cross-test-mcast
  CARGO_TARGET_DIR=<artifacts>/deploy/mcu-freertos-demo/target-two-session cargo build --release
  --manifest-path deploy/mcu-freertos-demo/Cargo.toml --target thumbv7m-none-eabi --features
  two-session --bin mcu-freertos-two-session`, then `python3 scripts/lib/stack_frame_gate.py
  --check frt2` (the static chain from `wz_task`).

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
| GKN-3, one locator: the group's endpoint read by the link's one endpoint parse | `parse_group_locator`, `is_group_endpoint`, `opened_group` | 1,712 + 98 + 224 | `_z_endpoint_udp_multicast_valid` 172, `__get_ip_from_iface` 310 | about 1,500 (section 6.2: what folds) |
| GKN-4, one transmit: the group's transmit the link's, with the group's addressing (`api-one-body-per-job.md` 3.4 D4): its transmit state a `TxRoute` over the group's link, as a link's is; the framer is one body already (`send_place.rs` `as_body`, D4a) | `GroupTxCore` (`join_at_once`, `push_encoded`, `send_unframed`, `own_sends`, its counts and its `SendCell`), `TxWire`, the MCU's `LentCore`, `multicast_tx_declaration` | 1,670 + 448 + 597 (read at `bfa2e5beed`: the four bodies, `multicast_tx_declaration`, `TxWire::offer` with the group's `IoOf` adapter) | the common `tx.c` | about 2,700 (withdrawn: closed, not built, below) |
| GKN-5, the member table as zenoh-pico's peer list, and the table of groups laid by the arena's plan: (a) the dispatcher's named bodies folded into one body of the member's peer row (D5 of `api-one-body-per-job.md` 3.4 less the machine, which stays in its row until U5-7); (b) the groups' rows taken zeroed with the image, their zero the empty row, so the open writes none (`session-laid-out-by-build.md` D5-L1) | `MulticastDispatcher` (`ingest_join_qos`, `find_by_src`, `depart`, `session_duties`, `judge_rejoin`), `let_go_of_member`, `join_patch`, `OpenHold::group_table` | 1,764 + 187 + 201 + 295 (read at `bfa2e5beed`) | `rx.c`'s peer entries, `_z_multicast_transport_create`'s list | about 2,400 |

**Acceptance of GKN-4 and GKN-5, one branch (fixed before the code, 2026-12-14).** Both are judged
at the branch's finished tip, by the coordinator's measurement, against the main it merged:

- GKN-4: the bodies named in its row gone from every image, no group send left beside the
  `TxRoute`, the build's one send place; `pico-api-coop-nostd` -1,800 to -2,700 B (2,746 B named
  at `bfa2e5beed`, less the group's instance of the link's transmit).
- GKN-5: the named dispatcher bodies, `let_go_of_member`, `join_patch` and the open's store of the
  groups' rows gone; `pico-api-coop-nostd` -1,200 to -2,400 B (2,447 B named at `bfa2e5beed`).
  Built as (a) alone (2026-12-14, coordinator): (b) is not built, since a row whose zero is empty
  asks every `Option` of the row (the join, the plan, the run, four of the row's cells) for a flag
  and a `MaybeUninit`, and the members' staging and keys out of the row, for at most
  `group_table`'s 295 B. `find_by_src` (each datagram's lookup), `depart` (the one departure) and
  `session_duties` (the machine's row, until U5-7) stay; the JOIN's bodies are `meet_join`.
- both: `pico-client-coop-nostd` not above its base (it builds no group; GKN-4 changes the shared
  transmit, so it is read), the MCU multicast images no larger, and the multicast receive Ir
  (`PICO_CMP_TRANSPORT=multicast bash scripts/pico-compare.sh subprofile`) not above its base.

**GKN-4 closed, not built (2026-12-14, coordinator).** The row's 2,700 B counted the four
`GroupTxCore` bodies as gone; moving the group onto `transport_tx::GroupTx` replaces them and
deletes only `TxWire::offer` 305 and its `IoOf` adapter 292, about 600 B, about 1 KB at most with
the wrappers that shrink (`pico-api-coop-nostd` at `bfa2e5beed`). What the move would add, read in
the code at `0ad445b96e`:

1. The group's link as a value of the session's link type, `LinkBody::Added`
   (`crates/wz-runtime-coop/src/link_body.rs`: 46 arms written `LinkBody::Added`, and every
   `on_flow!` at line 87): an arm today only where the set adds no link (`NoLink`, line 176,
   whose arms drop out) becomes live code in the group's build, and the arms inlined in the
   receive walk (`service` line 728, `lend` 753, `lost` 757, `uses_wake_budget` 741) add a
   compare to every unicast message received.
2. A driver of the group's own behind that arm (lend, offer, abort, room, copied send, bounds):
   bodies the group does not have today.
3. `GroupTx` holds a whole `TransportTx` (`crates/wz-session-core/src/transport_tx.rs:2409`):
   `TX_CONDUITS` locked conduits (line 3407, 3457), each with its own
   `SendPlace<PlaceLend, ConduitTxSn>` (line 2872), and `TX_CONDUITS` is `Priority::NUM` with
   `transport-qos` (`crates/wz-session-core/src/link.rs:1939`): eight send places a group where
   `GroupTxCore` holds one (`crates/wz-session-mcu/src/group_drive/tx_state.rs:80`), on the
   host and in the MCU's `GroupTransmit` that holds the state by value.
4. A link's wire waits for no room under its conduit's lock
   (`crates/wz-session-core/src/transport_tx/link_place.rs:127`), and a cooperative runtime's
   room asks are made with no wait (`for_links(R::LINKS_WAIT_FOR_ROOM)`, `link_place.rs:159`
   and 844, `transport_tx/ring_lend.rs:185`, `transport_tx.rs:1776`). The group's wait of its
   `tx_queue` would need a flag of the link read in that shared path: one more load and branch
   on every unicast room ask.
5. A datagram the socket refused is offered again by the group's step
   (`GroupTxCore::offer_held`, `tx_state.rs:563`); on the link's path it is the conduits' kept
   batch (`TxRoute::offer_kept`, `transport_tx.rs:1565`), so the send hold, the coalescing of
   `group-tx-coalesce`, the reply quota's count of the held datagram, the lost counts and the
   group's counters shared with its receive would each be built again on that path.

About 1 KB removed against an estimated 2,500 to 4,500 B added, eight send places a group, and a
compare on every unicast message: the move loses by its structure, so it is not built and the
row's figure is withdrawn. `transport_tx::GroupTx` stays the tokio engine's
(`crates/wz-runtime-tokio/src/multicast_pipeline.rs:152`) and is deleted by T9, as
`docs/design/one-send-place.md` states.

**The engine's group behaviour this branch keeps (about 4,600 B):** the rejoin's pace and the
judgement of a refused join (`upkeep_group`, `group_refused`), a member's departure told to the
program (`DirectSink::retract_member` 1,302, `Session::next_group_member` 782), the counters of a
group read by the doors; zenoh-pico holds the like inside its lease and receive tasks. Read again on
the branch's tip, by the explain, before any step is filed for them.

The scouting port over a group (`scout_port::open<LookMembers>` 2,091 and its family) is the
`scouting` family's and not this job's.

### 6.2 The structural steps first, read against zenoh-pico by line

The coordinator's order (2026-12-12): the larger structural gap first, GKN-2, then GKN-3 (the
endpoint's readers, read for one parse on the link's side), then GKN-1, each read
against zenoh-pico's functions by line, with target bytes and the bodies that go; the three GK steps
after S1R-4. The figures are the explain's attribution of each body's bytes to the source line they
came from (`d18e3baac2`, case `api`), summed by function; zenoh-pico's are the reference build's
(`vendor/zenoh-pico` at its pin) by the same attribution.

#### GKN-2, the receive walk and the lease

zenoh-pico 4,971 B: `_z_multicast_handle_transport_message` 3,043 (`src/transport/multicast/rx.c`:
the fragment arm, lines 233-362, 760; the JOIN arm, 371-459, 702; `_z_find_peer_entry` and what is
inlined above line 177, 469; the switch, 468-546, 424; the frame arm, 179-231, 298; the transport
header's inlines 323) and `lease.c` 1,928 (`_zp_multicast_lease_task_fn` 665,
`_zp_multicast_keep_alive_task_fn` 365, `_zp_multicast_failed_result` 285,
`_zp_multicast_send_join` 276, `_zp_multicast_send_join_task_fn` 245,
`_zp_multicast_send_keep_alive` 92).

wz 9,043 B in `GroupStep::read_one` 6,009, `::begin` 2,359, `::settle` 675 (8,804 attributed), and
`MemberRejoin::let_go_every` 968 beside them, by the same parts:

| part | zenoh-pico | wz (functions, bytes inlined into the three bodies) | wz |
|---|---:|---|---:|
| fragment | 760 | `face_rejoin` (`RejoinPair::fragment` 581, `member_row` 128, `clear` 67, ...), `chain_staging` 456 (`claim` 191, `append_fitted` 76, `release` 50, `keep` 46), `stage_member_fragment` 128, `sweep_reassembling` 117, `MemberChains::rejoin` 319 | about 2,000 |
| JOIN and the peer entry | 1,171 | `group_control` 690, `join_decode` 335, `multicast_peer_lost::from_wire` 239, `multicast_peer_rows` 168, `peer_zid_by_src` 114, `ingest_join` 97, `multicast_join` 88, `admit_member_head` 84 | about 1,800 |
| frame and the switch | 1,045 | `unit_walk` 384, `walk_kept` 215, `multicast_rx` without a line 211, `peer_rx` 126, `sn` 125, `member_sender` 99 | about 1,160 |
| lease, beacon, lifecycle | 1,928 + `read.c` 684 | `group_step` 891, `session_duties` 352, `duty_outbox` 161, `leave` 159, `runtime_cell` 174, `due_word` 145, `sweep_one` 130, `with_member` 111, the posix group's `stop` 100, `member_closed` 81, `let_go` 75 | about 2,400 |
| the members let go at once | none (the peer list freed whole) | `MemberRejoin::let_go_every` | 968 |

What the line reading finds is not a second walk but the same bodies compiled more than once, and
one loop the compiler unrolled. Three changes, one commit each:

| item | change | what goes | target (`api`, `pdef`) |
|---|---|---|---:|
| R1 | the members' rows walked as data in `MemberRejoin::let_go_every`, as `init_in` already writes them (`crate::bounded::room`), so the 32 rows are one loop and not 64 calls laid out | the unrolled body of `let_go_every` (968 to about 80) | -850 to -900 |
| R2 | one fragment body for a link's face and a group's member: `RejoinPair::fragment` out of line where the group is built (`cfg_attr(feature = "session-multicast", inline(never))`), so `FaceRejoin::fragment` and `MemberRejoin::fragment` call the one `<2, 4096, LentStaging>` body; a build without groups keeps it inlined in its one caller | the copy of the fragment arm and its `chain_staging` calls inlined into `GroupStep::read_one` (one of the two copies, today in `read_one` and in `drive::fragment_in_face`) | -450 to -700 |
| R3 | the group's lifecycle duties one body each: `MulticastDispatcher::session_duties` and `PeerSlot::leave` out of line, as `sweep_one` and the member lookup already are | the copies inlined into `GroupStep::begin` (stop, link lost), `build_answered_join` (create, link ready) and the eviction paths | -300 to -500 |

GKN-2 target: `api` and `pdef` each -1,600 to -2,100, `GroupStep`'s three bodies with
`let_go_every` from 10,011 to at most 8,400; `nostd` unchanged (it builds neither `MemberRejoin`
nor `session-multicast`, so R2's attribute is off there and R1, R3 are not in it); the MCU images
down by R1 and R3 for their own member count, and R2 neither way where the image has no unicast
face (one caller, one copy). The fragment and the lifecycle are off the hot path of a put and of a
member's Frame, so neither Ir moves; a fragment pays one call.

What stays above zenoh-pico after GKN-2, about 3,400 B, is capability and not a copy: zenoh's JOIN
rule beside zenoh-pico's (the `GroupJoinRule::Zenoh` arms, `peer_zid_by_src`, `judge_rejoin`,
`turn_away_at_capacity`, about 400 B; both presets reach the engine, `wz-open-plan`'s
`zenoh_group_profile` and the pico door), a member's QoS seeds and patch level read off its JOIN,
a member's arrival and departure told with its reason (`from_wire`), the session's one due word
(`due_word`, `runtime_cell`), the chains' deadlines judged at the lease sweep, and the member's
declarations retracted by its row (`multicast_member_scope`).

#### GKN-1, the open

zenoh-pico 3,370 B: `_z_listen_udp_multicast` 1,454, `_z_multicast_transport_create` 593
(`transport.c` L31), `_z_open_udp_multicast` 575, `_z_multicast_open_peer` 438 (L116),
`__get_ip_from_iface` 310 (`udp_multicast_posix.c`).

wz `TransportState::open_group` 6,695 B (one symbol; the posix stack inlined into it): `state.rs`'s
own `open_group` 886; `wz-runtime-posix` `multicast.rs` about 3,800 (`split_receive` 364,
`lay_link_told` 300, `joined_on` 298, `join_groups` 281, `sent_from` 278, `laid` 247,
`resolve` 232, `with_rx` 220, `pinned_by_holder` 158, `iface_selector_v6` 147,
`iface_selector_v4` 104, and 725 without a line); `interfaces.rs` about 460
(`unicast_of_interface_in` 277, `link_interface_in` 98, ...); `host_group.rs` 386;
`group_transport.rs` 290; `net.rs` 174.

Most of the gap is what zenoh-pico's link has not got: the IPv6 sender scoped to its interface, an
interface named by an address its holder has (`pinned_by_holder`), the destinations a shared port
judges (`group-destinations`), the hop limit and loopback policy stated by keys, and the receive half
held apart for a read task (`split_receive`). The items, sharpened by reading `open_group` by line at
the start of the step:

| item | change | what goes | target |
|---|---|---|---:|
| O1 | one interface selector for both families: `iface_selector_v4` and `iface_selector_v6` as one reading of the literal and one walk of the stated interface (`iface_selector`), `pinned_by_holder` kept for an IPv6 literal and the scout's pinning | the two per-family selectors | -50 to -150 |
| O2 | `open_group`'s own 886 B read against `_z_multicast_transport_create` and `_z_multicast_open_peer`: the stack's open hands the two halves apart (`GroupJoiner::join` and `SessionLinks::open_group` answer `GroupHalves`), so no half is put in its transport to be taken out (`SplitGroup::split_receive`, 347 B in `wz-runtime-posix`) and built again (`state.rs`'s `Ok(GroupHalves { transport, receive })`, 811 B) | `split_receive` and the open's rebuilding of the halves; the `Option` of the receive half goes from the raw Ethernet group, and stays in the host's and the program's transports only for their whole form (`HostGroupTransport::with_rx`, `AppGroupTransport::join`), which no session's open builds | -400 to -700 |

The halves written into the group's row where they lie, with no value of them returned, are
GK3's, which owns `GroupRow::place`. O3, the receive half split only by a build with a read task, is withdrawn: the coop engine sends a
member's answer from inside the read (`TransportState::open_group`), so the halves are apart in
every build that answers a member.

GKN-1 target: `api` and `pdef` each -400 to -700 (the register's estimate before the reading,
2,500 to 3,600, is withdrawn with this one); `nostd` unchanged; the MCU images do not link the
posix open, so neither moves. It follows GKN-3.

#### GKN-3, one walk of an endpoint's text

Five readers of an endpoint's text are in the `api` image: `parse_group_locator` 1,712 (`read`
502, its own 357, the joins' `heapless::Vec` 282, `ascii_split::split_once` 128, `kept_metadata`
69), `locator_text::reading` 724, `scouting_host::parse_multicast_locator` 681,
`endpoint::read_endpoint` 662 and `EndpointView::link_config` 573. Read by line:

- The text is already cut once, by `read_endpoint`, for all of them: scheme, address, metadata and
  config are views it gives. That is the link's one endpoint parse, and nothing above it re-cuts
  the text.
- Each reader of a `key=value;...` span walked the pairs with a copy of its own: the group's
  metadata's `ascii_split` walk, the scout's `pairs` closure, `link_config`, the dial's `metadata_part`, a `tls/` locator's keys, a
  serial link's options and `names_only`. These fold: `locator_grammar::pairs` is the one walk,
  each piece `split_byte` gives cut at its first `=`, an empty one handed as a pair naming no
  key, which the readers that refuse such a pair pass over first, as their references do
  (`config_values`, which passes over both, keeps the two shared cuts it already read by); out
  of line in a build with groups, where its readers multiply, in line in a build without, where the two left
  (`link_config` and `metadata_part`) cost less as copies than as calls.
- The rule each reader applies to the keys does not fold, because each mirrors another reference:
  `link_config` reads as zenoh-pico's link (up to the first unknown key, the last value standing,
  a pair with no `=` refusing the endpoint); the group as upstream's `Parameters::get` (the first
  value standing, every `join`, an unknown key passed over); the scout as zenoh-pico's scouting
  link (an unknown key and any metadata refused by name); the dial's metadata as upstream's
  transport (an unknown key passed over and told once). One reader of keys would change one of
  those answers.
- `locator_text::reading`'s own 184 B is the dial's scheme match to its link kinds; it reads no
  group and keeps its place.
- `parse_group_locator`'s own rest is the group's address (`read_socket_addr`, the shared
  reader), the one copy of the text its row keeps, and the joins: capability zenoh-pico's 482 B
  (`_z_endpoint_udp_multicast_valid`, `__get_ip_from_iface`) has not got.

GKN-3 target: `api` and `pdef` each -100 to -300; `nostd` not above base. Measured on the
branch (`size-verdict.sh` against GKN-2's tip): `api` -158, `pdef` -149, `nostd` -10; the one walk
(`Pairs::next`, 175 B out of line) against `parse_multicast_locator` -124, `parse_group_locator`
-98, `link_config` -90 and `locator_text::reading` -21. The register's 1,000 to
1,500, which assumed the group's keys read by `link_config`, is withdrawn with this reading.

## 7. Steps on the branch

Each step compiles and keeps every group test by name; the branch's old path is gone at its tip,
and each tip holds the rows of section 6 for the images. The order is the coordinator's
(2026-12-12): GKN-2, GKN-3, GKN-1, then the three GK steps once S1R-4, the row's one turn, is on main (or on
the branch S1 names). S1R-4 builds the turn and GK2 puts the `Group` arm on it, so the
choreography is built once (section 8).

| step | change | deletes | tests that hold it | estimate (`api`) |
|---|---|---|---|---:|
| GKN-2 | section 6.2: R1, R2, R3 | the unrolled `let_go_every`, the second fragment arm, the inlined lifecycle copies | `face_rejoin`'s (`a_member_that_leaves_gives_its_buffers_back`, `a_member_past_the_fixed_rows_rejoins_in_a_grown_row`, `a_message_in_fragments_is_rejoined_in_its_faces_buffer_and_walked_once`), `group_step`'s and `multicast_dispatch`'s by name, a new one that every fixed and grown row is let go | 1,600 to 2,100 |
| GKN-3 | section 6.2: one walk of a span's pairs | each endpoint reader's own walk of its pairs | `locator_grammar`'s (`the_pairs_of_a_span_are_its_pieces_cut_at_their_first_equals`), `group_locator`'s (`two_bad_keys_are_refused_for_the_first_one_judged`, `an_empty_pair_of_either_span_is_passed_over`), `scouting_host`'s, `endpoint`'s, `locator_text`'s and `tls_config`'s by name | 100 to 300 (measured 158) |
| GKN-1 | section 6.2: O1, O2 | two interface selectors, `split_receive` and the open's rebuilding of the halves | `wz-runtime-posix`'s `multicast` plan and halves tests, `wz-runtime-coop`'s `open_group` tests and `a_groups_halves_are_held_as_their_own_kind`, `wz-capi-coop`'s `host_group` tests (lane) | 400 to 700 |
| GK4 | one owed answer: a member's Interest whose answer the socket refused is owed in the row's cells (`RowCells::owed`, an `OwedAnswer` as a link's, kept and gone on with where it lies, reached by the group's notes with the read slot held) and goes on from the refused reply, as a link's does, not written again from its first row; the row's look arms the row's tick while one is owed. Not in the face's records nor in the read slot's pump: `FaceRecords::owed_answer` stays a field of a build that answers a linked peer (`interest-answer`), and a key buffer in the pump would grow every face's read column | `OwedAsk`, `MemberAsk::owed`, `RowCells`' owed flag and its moves (`owe_answer`, `RowCells::owes_answer`, `take_owed`) | `owed::an_answer_the_socket_refuses_part_of_is_owed_and_goes_on_with_one_final` (red on the old body, which wrote the answer again whole), `owed::an_interest_that_comes_while_an_answer_is_owed_is_dropped_and_counted`, `owed::a_final_the_socket_refuses_stays_in_its_row_and_leaves_on_a_later_walk`, `replay::tests::a_member_answer_stops_at_a_refusal_and_goes_on_where_it_stopped`, `replay::tests::a_link_and_a_member_answer_go_on_alike_past_rows_that_came_and_went` | 400 to 800 |
| GK3 | the facts of a join written where they lie in the row, not copied in by value: the join held in its row by the body that makes it, which carries the open by `GroupOpening::after`, and built by its row's turn alone, the seat out of line (`build_answered_join`), which inlined into the look grows the pdef image; the open's first turns stay after every group is joined, so a group whose first step fails is judged with the groups after it held | the open's own seat of a join, `GroupRow::place`'s by-value parts, `hold_group_room`, `GroupFace::carry_opening`, `GroupFace::owe_liveliness_ask`, `GroupFace::room` | `a_group_joined_at_the_open_is_built_and_stepped_by_one_turn_of_its_row`, `a_groups_place_names_the_row_it_was_placed_for`, `a_lost_group_is_joined_again_at_its_rows_due`, `a_join_again_goes_on_with_the_open_where_the_join_before_left_it`, `a_group_joined_again_is_asked_again_for_a_liveliness_subscribers_tokens` | 800 to 1,500 |
| GK2 | the group's look, step and telling as the `Group` arm of the row's one turn (on S1R-4), its send part the row's wire, and one door for the group's replies: a query's replies written with the row's send place held before the session's lock, the order of the turn (`s1-link-life-owner.md` 8.11), so none is tried and dropped while another holder has the place | `Session::group_row_turn`, `lead_group_row`, `group_look`'s and `step_group`'s choreography, `Session::group_step`, `LinkRx::leave_group`, `GroupPlaces::lend_group`, `RowReplies`, `GroupReplies` | `every_row_a_read_walks_is_turned_by_the_one_row_turn`, `place_tests`, `split_tests`, `side_tests`, `tests::group`, `tests::host_group` (lane) | 2,300 to 3,600 |
| GK5a | the group's link life: the life's role `LinkRole::Group` and one event, `link.dropped`, Up to Backoff with `lose_link` under `group-role` (below); nothing of the engine drives it yet | nothing | `link_life`'s tests of the group role: a group lost once joined backs off to the redial and is joined again past it; a group's end that warrants no join again goes as a taken face's | 0 (a few bytes added) |
| GK5b | the group's upkeep as its row's life: the join, the build of an answered join, the end's reading and a join again driven by `SessionState::look` with the read's I/O (`DirectIo`), each duty with a group arm; the open's refusals paced by the life's `open_retry`, given the listen persistence; whether an end warrants a join again is the host's (`MulticastOutcome::warrants_rejoin`) | `Groups::upkeep_group`, `Groups::group_join_judged`, `Groups::group_link_judged`, `Groups::group_refused`, `GroupOpening`, `GroupFace::changes_send_half` | `tests::group_congested`'s two lock-order pins (GK2c), the two deadline tests (below), `tests::group`, `tests::host_group` (lane) | 800 to 1,800 |
| GK5c | the group's row turned by the row's one turn (`Session::row_turn`) and looked at by the one look of every row's life (`Session::look`): its life brought what the group came to by one early arm of `DirectFace::next_input` (`GroupFace::life_input`), its duties the group arms of `DirectIo`, the join's dial and its giving up written in those arms; the group's reading, seat and placing the look's group arms (`group_first`, `group_locked`, `group_input`, `group_after`, `group_last`); its step the row's step (`Session::row_step`), made at its look's reading, what it came to left in the row's pump for the look after it (`GroupPump::stepped`) as a link's pump leaves its end in the read slot; a step's read bound held by the row's pump (`GroupPump::most`) | `Session::group_row_turn`, `Session::group_look`, `look_group_life`, `group_look_placed`, the turn's own dispatch of the group's step, `join_group_row`, `give_up_group_join`, `RowWalk::read_us`, `RowWalk::most` | `tests::group`, `tests::group_congested`'s lock-order pins, `tests::host_group` (lane), the one-lock and one-thread forms' group tests by name | 700 to 1,200 |

**What GK5c leaves, its own step (`group-turn`, 2026-12-14).** The group's step is still read through
types of its own: `AwaitedWalk`, `GroupHand`, `AwaitedGroup` and the traits and functions
`StepReader`, `AwaitedReads`, `AwaitedRun`, `run_awaited` and `read_awaited`. With `Session::group_step`,
`GroupStep::begin`, `LendTx`'s calls, `LinkRx::leave_group` and the `await_input` bodies they are 10,619 B
in `pico-api-coop-nostd` on 2026-12-13. The target is 6,000 B or less, the eight named gone: the row's step
reads a group's datagrams as it reads a link's. The group's arms of the look (4,414 B) are counted
apart, in `docs/design/one-lock.md` 14.1.

Recounted on 2026-12-14 at `9e87b15e86`: 7,130 B, so the 6,000 is not met. The bodies the 10,619 named
are 5,856 of it (`Session::group_step` 4,493 with `begin` and `await_input` inside it, `LendTx`'s calls
1,060, `LinkRx::leave_group` 303); the step also calls four bodies now out of line, 1,274
(`read_socket` 528, `GroupStep::stop` 317, `perform_link_duties` 237, `GroupPlace::stop` 192), which
were inside the bodies named when they were counted or are called by them, and a count that left them
out would take a move for a saving. Seven of the eight types and functions are gone. `GroupHand` stays:
it is the hand of the wait in the group's receive, which lets the session's lock go for the wait.

What `Session::group_step` is made of, read from the image of `729f2e63e2`, where it was 4,572 B; the 79
since came off the due and the members' walk and were not read apart:

| part | B |
|---|---:|
| the step over its reads (`GroupPlace::step`, the reads' loop) | 1,389 |
| the row's place, the place's check and what the step came to (`Session::group_step`, `step_group`) | 840 |
| `begin`: the carrier, the beacon and the tick (682), the sends held back (181) | 863 |
| the walk of the members' leases, at the first lapse alone | 454 |
| the due's end and whether a send is owed (`settle`, `owes_sends`) | 469 |
| the wait in the group's receive | 257 |
| the send place held and let go of | 185 |
| the rest of a member's answer | 115 |

A step that finds nothing due walks no member and judges no chain: the table holds its members' first
lapse and the chains their first deadline, and the step's end states the due as the first of those and
of its sends. One writer of every declaration the group is told was built and withdrawn
(`group-declare-writer`): it grew both images.

A member's owed answer goes on from where it stopped as a link's does, so the two share the
rule of section 4.1 and the one scan (`replay::answer_interest`), and differ only in what a row is
told as and where the reply is written. Its progress is taken at the Interest's reading
(`AnswerProgress::start`), `made_from` the session's next entity id then, not `None`: an
entity declared after the Interest is passed over by the answer wherever its slot lies, as the
group is told it by its own declaration, which every entity the dialect answers a member with is
told the group by (`GroupDeclarations::announced_id`); with `None` a row declared after the
stop in a slot past it would be told twice, by the answer and by its declaration, and one in a
slot before it once. A row told before the stop that went is not told again, and its retraction
reaches the group as every retraction does; a row past the stop that went is not told. The
group's read does not stop while an answer is owed, as a link's does, since it serves every member:
a new member's ask finds the owed answer first and, still refused, is answered with nothing and
counted as one dropped reply. GK2a (below) deletes `RowReplies`; `StageReplies` stays, the one
body every reply to a group is written by.

Landed, as the register states them (`deploy/size_register.toml`), each figure the `api` image's
against the main its landing merged onto. GK4 -1,159, at the landing that carried the first half of
GK3 with it (`937a583727`, the join held in its row as it is made), whose bytes that figure holds.
GK3 -295, its second half (`28132fcd80`, `b4b90114be`: the join built by its row's first turn,
the seat out of the look); the four bodies GK3 names (`hold_group_room`,
`GroupFace::carry_opening`, `GroupFace::owe_liveliness_ask`, `GroupFace::room`) are on main no
more (read at `f353a33bc5`). GK2 -621, its halves GK2a and GK2b. Of the bodies GK2 named, the
group's look, step, row turn and the link's leave of a group are not deleted by it: they are
GK5's, and the seat's own turn (`lead_group_row`) GK2c's.

GK2a, one door for a group's replies. No reply is written to a group under the session's lock:
each is written under the group row's send place, held before that lock, the order of the turn
(`s1-link-life-owner.md` 8.11). By path, what the writer holds as it waits for the place:

- a program's reply (`Session::send_reply`, `Legs::own_group`): the plan's leg to the row waits
  for the place once the decision let the session's lock go; a form that writes no plan holds the
  faces' places before it takes that lock, as every operation of it does;
- a Final left in its query's row, and a refused Request's Final: nothing of the session; the
  walk after the record holds the place, then the lock (`Session::send_answers_owed`,
  `Session::keep_refused_final`);
- a member's Interest: the row's read slot; the place, then the lock (`GroupNotes::hold_row`);
- the step's own sends: the read slot; the place is held at the due before the lock and let go
  of before any record is handed out (`SendsHost::sent`), so a walk that hands a record holds no
  place of its own when a reply the record causes waits for one.

The read slot comes before the send place on every path (`engine/direct.rs`'s module doc), so
none waits for a slot while it holds a place. `RowReplies`, the try under the lock that dropped a
reply while another holder had the place, was reached by one arm alone: the Final of a query no
row holds, sent at once by `RecordsLent::owe_final`. No query reaches that arm: the walk owes
the Final only of a query its pin took a row for (`crates/wz-session-core/src/query/pinned.rs` @
`let arrival = Arrival::answering(&mut *pending_final_rids, request.rid, qos)?;`), a row still
arriving is taken out by nothing but the Final it owes (`crates/wz-session-core/src/query_rows.rs`
@ `if hold.holds > 0 || hold.stage != Stage::Held {`), and no body of the engine clears the
table. The arm now leaves the Final as a refused Request's is (`keep_final`), and a group's
records hold no sink: `RecordActions::sink` is a link's alone.

GK2b, a group's send part leaves its row due itself, as a link's parts do. The part
(`GroupTx`) is given, as it is placed in the row's send place (`Session::group_look`), what a
link's parts are lent: the row's pump entry, the rows' bound and the session's reader's wake
(`direct::RowWake`). Every holder of the place ends a send through the part with
`GroupTx::left`, which arms the row and rings the wake where the driver holds a frame its socket
refused, as a link's holder tells what its writes left (`FaceSite::tell_written`); a JOIN owed
does the same (`GroupTx::join_now`). The arm writes two words a wait reads with no lock and
rings the wake a link's parts ring: it takes no lock of the session and calls nothing of the
program's, so it runs under the place and, in the one-lock form, the session's lock. With that,
an operation that writes no plan tells a group by a try of the row's place it reaches from the
group (`GroupFace::tell_now`), and the session's table of the groups' places (`GroupPlaces`,
`lend_group`, the hold's `groups` field) and `Session::{group_sent, mark_group_due}` go. The
stop's reader (`driver_loop::Unread`) is handed a step that carries no reading
(`StepReader::READS`), and `keep_final`'s unreached arm is one cold body
(`leave_unheld_final`). `LinkRx::leave_group` stays a wrapper of the row's `let_go`: the link's
let-go holds no key of the place, so the group's arm of it would add a branch to every link's.
Pinned in three forms (one thread, the send lock, the one lock) and with plans:
`tests::group_congested::a_declaration_the_full_socket_refused_marks_the_groups_row_due_at_once`,
`tests::group::cut::a_declaration_whose_frame_the_socket_refused_marks_its_groups_row_due_at_once`,
red in each form with `left` emptied.

GK2c, a group's look in the order of a face's (`s1-link-life-owner.md` 8.11-3: the read slot,
the send place where the look owes it, then the session's lock). A look that finds under the lock
a change of the group's send half owed (`GroupFace::changes_send_half`) no longer lets the lock
go and takes it again. Where another thread's send may hold the place (`wz_place_waits`) the look
leaves the place owed in the row (`DirectFace::places_first`, the field a face's look reads; the
group writes no `handshake_owed`), and its turn makes the next look at once
(`Session::face_look`), which takes the place and then the lock, so the open's first JOIN
still leaves in the open's own turn. On one thread the place is taken under the lock, as a face's
parts are placed there (`Session::begin_handshake`): no take on one thread waits, and no rank is
checked (`crate::form::rank_waited`). The one-lock form is unchanged. Every read that turns a
group's row takes the one arm, `Session::group_row_turn`: the walk's, the open's first, an
owner's and the seat's, whose giving of the row to an owner (`lead`) replaces
`lead_group_row`. Pinned in four forms by
`tests::group_congested::a_lost_groups_end_is_read_by_looks_that_take_the_session_once` and
`tests::group_congested::a_lost_group_is_joined_again_by_looks_that_take_the_session_once`,
which count a look's takes of the lock (`Takes::group_look_locks`) against its looks: red in the
plans, send-lock and one-thread forms on the body that let the lock go and took it again, green
in the one-lock form, which never did.

GK5, a group's upkeep as its row's life, in three landings: the life's role and its event (GK5a),
the upkeep through the life (GK5b), the group's turn as the row's one turn (GK5c). The group row holds a link life already
(`Groups::join_group_face` makes its place with `LinkRole::Taken`), which nothing drives.
GK5 gives it a role of its own, `LinkRole::Group`, and the row's one look drives it as a face's
look drives its link (`Session::look`, `DirectFace::next_input`, the `FaceIo` duties). The
group's own look, step and judgment of its open go: there is one machine and one I/O for a row
of either kind.

The open, read against zenoh-pico by line. zenoh-pico's open of a group waits for no answer from
a member: `_z_new_transport_peer` lets the link go where the open fails and builds the
transport otherwise (`transport/manager.c` @
`ret = _z_multicast_open_peer(&tp_param, zl, local_zid);`), and the open sends one JOIN and
returns what that send came to (`transport/multicast/transport.c` @
`ret = _z_link_send_t_msg(zl, &jsm, NULL);`). Its one refusal is the socket's, given in the
call (`link/transport/udp/udp_multicast_posix.c` @ `_z_listen_udp_multicast`). Members are
learnt later, from the JOIN sent again each interval (`transport/multicast/lease.c` @
`return _z_fut_fn_result_wake_up_after(Z_JOIN_INTERVAL);`). wz's open is the same in kind: the
stack's answer to the join, then the session's first step (its JOIN), past which the group is
joined (`GroupFace::seated`, `GroupFace::went_on`). So the life's one rule covers it:

| the life | the group row |
|---|---|
| `link.open`, Dialing, `dial_endpoint` | `GroupFaces::join_group`; the stack's answer is `DialMade` (joined), `DialRefused`, or `DialPending` while it is under way (`GroupOpen::UnderWay`), read by `next_input` from the row's column |
| `dial.made`, `begin_handshake` | the session built on the answered join (`build_answered_join`), placed in the row's send place |
| Handshaking, `handshake.done`, Up, `bring_up` | the session went past its first step: the group joined, its liveliness subscribers' tokens asked again (`ask_group`) in the replay turn |
| a refusal before Up (`dial.next`, `dial.exhausted`, `handshake.*`) | tried again at the open's retry pace (`LinkTimes::open_retry`, counted from the first refusal); past it, `dial.gone` rests the row (the group passed over) or `dial.ended` ends the session, as `rest_or_end` judges today |
| Up, `link.dropped`, Backoff, `lose_link` | a joined group lost: its members went, its row retired and counted; Backoff is armed at the redial, and `backoff.over` joins it again through Dialing |
| `link.close`, Closed, `let_go` | the close's look (`Session::close_row` gives the life `LinkInput::Close`; its `let_go` duty calls `LetGoIo::let_go` in one place): the row leaves its group |

The deadline. A join the stack answers after the call returned is wz's own (a program's stack);
today it waits with no deadline (`GroupFace::join_under_way`). Under GK5 it is given up at the
dial's deadline, `open_timeout_ms`, and judged as a refusal, so it goes to the retry pace. A
preset that waits without end states an `open_timeout_ms` without end: a setting, not a branch.
zenoh-pico's stack answers in the call, so its preset sees no change. Two new tests hold it: a
join under way past the deadline is tried again at the open's pace, and one under an open timeout
without end is still waited for.

The machine. One event is added to `sources/session/unicast_link.scxml`: `link.dropped`, Up to
Backoff with `lose_link`, under a new feature of `wz-session-core`, `group-role`, which
requires `link-dial-walk` and which `wz-capi-coop`'s `group` turns on. The life raises it for
`LinkRole::Group` where it raises `link.lost` for the dial role (`UnicastLink::lost`). The
name is no prefix of `link.lost`, whose transitions would otherwise match it. No feature of the
generator is new, and `Departing` is not borrowed. The generator writes each transition and
event under its own requirement (`out/wz-session-core/unicast_link_sm.rs`), so a build without
`group-role` compiles the table it compiles today; every build of the cooperative engine holds
`link-dial-walk` already (`wz-session-mcu` and `wz-runtime-coop`'s `session-unicast` turn
it on without `group`), and `mcu-multicast-e2e` holds no cooperative engine. The client
image (`nostd`) holds no `group`: it stays at +0 by construction. `out/**` is derived by the
landing queue from the SCXML commit; the coordinator measures that tip.

A test that names a deleted body's internal counter (`Takes::group_*`) is rewritten against the
behaviour it guards, the counter kept where the behaviour is the row's (`face_turns` by kind).

## 8. Boundaries with other lanes

| lane | its bodies | boundary |
|---|---|---|
| S1, one driver of a face's life (`s1life-1212`, `s1-link-life-owner.md` 8) | the link's life value (`Link`, `DialRow`, `TablePlace`), `DirectFace::{next_input, take_dial_answer, departure_of, read_node, dial_endpoint}`, the engine's `Face::opened`, `LinkIo`, `StateLook` | agreed with that lane 2026-12-12: the face row's shape (`DirectFace`'s fields) is S1's; the group's read column, its send part and `TransportState::place_group` are this lane's; neither writes the other's bodies; where both write `Session::look`, `Session::row_turn` or a field of `DirectFace`, the lane that lands second merges onto the first. `place_group` makes no `Link` value. The row's one turn (S1R-4) is S1's; GK2 is its `Group` arm, after it. Agreed for GK5 (2026-12-12): S1R-8b (`s1close2-1212`) keeps `next_input`, `LookOf` and the `FaceIo` signatures, and closes a row by `Session::close_row`, a look with `LinkInput::Close` whose `let_go` duty calls `LetGoIo::let_go` in one place (`FaceIo` takes `LoseIo` and `LetGoIo`); GK5 lands after it and adds one early arm to `next_input` before `read_face`, one `group` arm to each duty, the let-go's leaving the group, and keeps one of that arm and `drop_groups`' `GroupTable::let_go_next` |
| D2, multicast the session's one transport (`sized-d2-1210`, `multicast-one-transport.md` 8.3) | MP11: a member's declarations as the session's rows (`MemberDeclarations`, `MemberKeyexprs`, `MulticastDispatcher::departed`) | this branch deletes none of MP11's bodies and reads the member table through its interface; whichever lands second merges |

## 9. What this note does not claim

- No figure of section 6 is measured; the deletion's bytes are whole-body symbol sizes, which
  overcount where a body's lines are shared, and what the `Group` arm and the placing add back is
  an estimate by analogy with the link's (`Session::look` 2,587, `place_link_session` 2,936).
- That the row turn S1R-4 builds takes the group's lock order (a row's read slot, then its send
  place, then the session's lock, `engine/direct.rs`'s module doc) without a change of its own:
  GK2 reads it on S1's branch first and says so in its commit.
- The work form (`wz_round`) keeps its task-driven join until GK3's tip says how it builds.

## 10. What a member declares is its node's (member-rows-by-node)

Status: design and code, 2026-12-31, on no build yet: nothing of this section was compiled, run or
measured. A structural replacement for one rule in one body, not for bytes: what it deletes is small
(`hand_over` 1,535 B, of which a part, and the walks of the group's notes, 639 B, of which a part).

A node may stand at more than one address of a group: it moved, it started again within the lease of
the address it left, or it is heard from two. A number names one entity in all a node's life, wherever
it says it, and so does the key of an entity it numbers by 0. Nothing on the wire names the life. What a
session can tell apart at most is the address, so the address is no part of the key an entity is held
by, and stays as a value of its row: where the node said it last.

| what | whose | where |
|---|---|---|
| a subscriber, a queryable, a token | the node's, by its number or its key | one row, under the address that said it last (`engine/registry.rs` @ `fn name_entity<`) |
| the number of a key | the address's | the rows of that address, read by what comes from it |
| what the node owes an answer for | the node's | one row of the member table for as long as the node stands (`NodeDebt`) |
| when a life or an address is over | the address's | the row of the address (`Standing`) |

What a word does, the first that fits:

| the word | what it does |
|---|---|
| names what the same address said | that row alone |
| an answer to an ask made since | the entity is said there from now on |
| from the address the node was met at last, or began again at: a declaration on the same key | the entity is said there from now on |
| from there, a declaration of the number on another key | the entity before ends with its address, or a token at once where no answer is awaited |
| from there, a retraction | the entity ends at whichever address it was said; a token taken back by a number alone that is not held there is left to an answer |
| from any other, a declaration | it is held as said there, and the node is asked |
| from any other, a retraction of what stands elsewhere | nothing ends, and the node is asked |

The last two are the words of the life the node is in, said by turns from two addresses, or those of a
life before that came late. The wire says the same of both, so neither is guessed.

Kept as it was: a row that remembers a member let go of keeps the numbers of its channels, by which the
JOIN of one that comes back counts what was lost; a row that remembers one is cleared before another is
seated in it; what a node says under no name it gave is asked for, and is over by the lease of the life
that said it; one coming and one going are told of a token for each node.

The bodies deleted: the row a node's second address held of each subscriber and queryable, with the
collision of two of them as an address ends; the debt handed from row to row as one ends, and the look
for a row of the node that holds none; the look for a free number from the top down; a rename of its own
for tokens.
