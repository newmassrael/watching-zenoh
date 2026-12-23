# The faces of a session as one row each: the peers cell against zenoh-pico's (peers-one-row)

Status: design, 2026-12-17, on `abd85582c6`. Structural replacement of the `peers` cell (family
`peers`, areas sessions, transport and driver) of `pico-api-coop-nostd`, `pico-peer-coop` and
`pico-client-coop-nostd`. Nothing here was built or measured by this lane. Every wz figure is the size
ledger's explain report of that case of 2026-12-17, its rows given to the family by the register's
patterns (`deploy/size_register.toml`) and summed over the three areas a body's inlined copies lie in;
every zenoh-pico figure is the same reports' (per case) or the line table of the reference build of
`pico-api-coop-nostd` (`objdump -dl`, which counts a function's alignment bytes too: 992 B where the
explain reads 931 B for `_z_transport_peer_unicast_add`). An estimate is named as one.

It builds on `docs/size/steps/peer-rows.md` (faces as rows of one transport, R1 to R8, landed), whose
section 8.3 leaves "the accept and the walks" and "the one-face-per-node rule" as what stays of the
peer step, and on `docs/size/win-design/win-wire.md` section 5 (WW-E, WW-R2, WW-ROW), whose steps stay
with their owners: WW-ROW and WW-E link-slots', WW-R2 folded into l3-W1-L5. It changes neither; where it disagrees it says so.

## 1. Who deletes what

The cell's bodies by the step that deletes them. A body is in one row only. "Registered" is a
step's `deletes` as the register holds it; "proposed" is this note's reading, sent to the step's
owner and written into its row only once the owner agrees. The bytes are api / peer / client.

| step (owner) | bodies | B | state |
|---|---|---:|---|
| WP-1 (l3-readturn-1215) | `AddedFaces::dial_besides` | 1,032 / 1,157 / 0 | registered |
| WP-1 or l3-W1 (l3-readturn-1215) | `Session::walk` (the face's read step; inlined into `session_turn` in the peer image), `LinkSupervisor::seen` (the read's wait over the faces) | 1,553 / 266 / 0 | proposed |
| WP-2 (session-open-1215) | `TransportState::listen_row`, `LinkPlan::open_ports`, `LinkPlan::port_refused`, `Ports::settle` | 3,217 / 3,195 / 0 | registered |
| WP-2 (session-open-1215) | `AddedFaces::hold_ports_while_handshaking` (the ports') | 105 / 105 / 0 | proposed |
| OI-1 (session-open-s1c-1216) | `OpenHold::listen_rows` ("OpenHold and its methods") and `lend_peer_pools` (folded into OI-1's one lend) | 350 / 245 / 0 | registered on OI-1's branch, its owner's answer |
| OL-8b (readturn) | `Session::engine_of` (the engine made at the open) | 779 / 283 / 410 | registered |
| OL-8b (readturn) and WW-ROW | `Session::place_link_session`: OL-8b's `deletes` name it; WW-ROW deletes its layers (6.2) and leaves the row's init | 2,826 / 2,452 / 1,913 | registered in OL-8b; to agree with its owner |
| the read's lane (readturn) | `walk_ended` (the refusal a walk over the endpoints ends with; OI-1's owner reads it as the links' open) | 17 / 13 / 131 | proposed; family patterns, section 9 |
| none: the open's claim of a session row, which OI-1 keeps | `EngineRows::claim` | 319 / 0 / 0 | family patterns, section 9 |
| WS-4 (ws-adv-1216) | `Session::walk_turn`, `Session::walk_column` (an advanced subscriber's column walk) | 592 / 0 / 0 | proposed; family patterns, section 9 |
| WW-E (link-slots) | `LinkSupervisor::answer_dial`, `LinkSupervisor::end_dial`, `LinkSupervisor::put_dial` | 1,035 / 1,005 / 341 | registered (`docs/size/steps/ww-e-chart.md`) |
| none: the dial is not a losing job (section 5) | `Dial::answer_on`, `Dial::let_go_in`, `SiteFacts::node`, `SiteFacts::tell_node`, `LinkPlan::goes_on_without`, `LinkPlan::rest_unreached` | 496 / 482 / 70 | - |
| none: at zenoh-pico's bytes | `FaceWires::has_router_peer` (zenoh-pico's 128) | 140 / 139 / 139 | - |
| **PR-1** (this lane) | the face table's bodies, of which PR-1 deletes the walk's layers, section 6.1 | 1,613 / 1,172 / 571 | this note |
| WW-ROW (link-slots) | the placing of a link but `place_link_session`: the link's body and the dial's place, section 6.2 | 2,644 / 2,456 / 1,947 | registered (`docs/size/steps/ww-u-row.md`); the bodies past its `deletes` proposed to its owner |
| **PR-2** (this lane) | the end of a face and of the faces, section 6.3 | 2,957 / 1,999 / 1,095 | this note |
| l3-W1-L5 (l3-readturn), WW-R2 folded into it | `Session::owe_placing` | 62 / 0 / 0 | registered |

The family's total, the rows above summed: api 19,737, peer 14,969, client 6,617 B, against
zenoh-pico's 7,160, 5,713 and 4,199 B. This lane's steps, PR-1 and PR-2, take api 4,570, peer 3,171 and
client 1,666 B of it; with WW-ROW's placing and `owe_placing` the cell's rows of one face are api
10,102, peer 8,079 and client 5,526 B, `place_link_session` counted with them.

## 2. zenoh-pico, read by line

### 2.1 A peer added: `_z_transport_peer_unicast_add` and `_z_new_peer`

`_z_transport_peer_unicast_add`, 992 B by the line table
(explain 931 / 322 / 322; the api build inlines the connected event's copy), each
row the statements it names (`vendor/zenoh-pico/src/transport/peer.c` @
`z_result_t _z_transport_peer_unicast_add(_z_transport_unicast_t *ztu, _z_transport_unicast_establish_param_t *param,`):

| statements | B |
|---|---:|
| entry and the event's locals, two address buffers of 160 B | 228 |
| the list's push of an empty record (`slist_push_empty`), its refusal | 56 |
| the record's fields written: buffer, socket, sn, zid, whatami, strings, patch, batches | 319 |
| the link's mtu, flow and reliability read | 54 |
| the two endpoints' text (`_z_socket_get_endpoints`, `_z_transport_make_endpoint`) | 128 |
| the connected event (copy, `_z_connectivity_peer_connected`, clear), the peers' mutex, the weak session | 151 |
| the out pointer and the return | 56 |

`_z_new_peer`, 566 B (explain 513 / 266 / 266), the dial of one locator
(`vendor/zenoh-pico/src/transport/manager.c` @ `z_result_t _z_new_peer(_z_transport_t *zt, const _z_id_t *session_id, const _z_string_t *locator,`):

| statements | B |
|---|---:|
| the socket opened (`_z_open_socket`) and its refusal | 109 |
| the handshake (`_z_unicast_open_peer`) and back to non-blocking, the closes | 95 |
| the peer's add, the declarations pushed | 81 |
| the connected event inlined (`_zp_unicast_dispatch_connected_event`: a walk of the peers under their mutex) | 227 |
| the return | 54 |

The rest of the add's job, each one body: `_z_new_peer_tcp` 117 B (an endpoint read, `_z_tcp_open`),
`_z_transport_peer_unicast_copy` 104 B and `_z_transport_peer_common_copy` 238 B (a peer copied for
the connectivity event: the strings and the batches). The shape: one record a peer, a node of one
list, its fields written once by one body under the peers' mutex; the event built from the record.

### 2.2 A peer and the peers ended

The end of one peer is its record's clear, through the list's free: `_z_transport_peer_unicast_clear`
69 B (the buffer, the socket's close) and `_z_transport_peer_common_clear` 133 B in the api build, 50 B
in the others (the batches, the zid, the remote resources). The end of all of them is the transport's,
by the line table:

| body | statements | B |
|---|---|---:|
| `_z_unicast_send_close` | a Close made and sent on the transport (`_z_transport_tx_send_t_msg`) | 112 |
| `_z_send_close` | the transport's kind read, the unicast or multicast close called | 60 |
| `_z_unicast_transport_close`, `_z_transport_close` | the calls | 30 |
| `_z_transport_clear` | the kind read, the unicast clear, the state | 71 |
| `_z_unicast_transport_clear` | the peers' list freed, the pending peers, the common clear | 48 |
| `_z_transport_common_clear` | the mutexes, the buffers, the link freed | 89 |
| `_z_transport_free` | the clear and the free | 51 |

A lost peer (`_zp_unicast_failed_result`, 514 B, family `lease`) tells the connectivity event, closes
the transport and spawns the reopen task: its end is the same clear. So zenoh-pico's end of a peer
and of the peers is api 672, peer 565, client 565 B, read as the bodies above. zenoh-pico's end sends one Close
through the transport's send (`_z_transport_tx_send_t_msg`) and has no drain of its own.

### 2.3 The dial and its retries (counted for section 5)

| body | statements | api / peer / client B |
|---|---|---:|
| `_z_open_connect_locator` | the open's walk of the connect locators, each one's transport made, its backoff sleep and the time left (196, 366, 429, 364, 71 by its rows) | 1,125 / 1,093 / 1,093 |
| `_z_client_reopen_task_fn` | the session's weak count (380 by the line table), the reopen, the declaration cache sent again, the tasks resumed | 892 / 876 / 876 |
| `_zp_add_peers_task_fn`, `_z_add_peers`, `_z_add_peers_impl` | the pending locators dialled by `_z_new_peer` with a backoff (WP-1's counterpart) | 982 / 982 / 0 |
| `_z_pending_peers_*` (copy from locators, move, clear, has pending, null) | the pending locators' vector | 590 / 590 / 590 |
| `_z_client_reopen_task_drop` | | 55 / 55 / 55 |

### 2.4 The table

There is no table: the peers are a singly linked list (`_Z_SLIST_DEFINE(_z_transport_peer_unicast, ...)`),
pushed by the add (56 B of it, section 2.1), counted by the accept's room (`_z_transport_peer_unicast_slist_len`,
10 B) and walked where a question needs it: `_z_session_has_router_peer` 128 B. zenoh-pico keeps each link a
peer of its own; it has no rule for two links to one node.

## 3. wz, read by body

### 3.1 The placing of a link (WW-ROW)

| body | api | peer | client |
|---|---:|---:|---:|
| `Session::place_link_session` | 2,826 | 2,452 | 1,913 |
| `LinkRx::serve` | 662 | 648 | 648 |
| `LinkRx::take_held` | 709 | 576 | 576 |
| `UnicastLink::init_in` | 307 | 300 | 300 |
| `LinkSession::init_in` | 301 | 305 | 310 |
| `PlacedLink::lend_link` | 267 | 193 | 0 |
| `place_session_with_router` | 113 | 113 | 113 |
| `LendInto::on` | 44 | 138 | 0 |
| `Session::make_row` | 78 | 78 | 0 |
| `TurnOn::on` | 75 | 75 | 0 |
| `ActOn::on` | 30 | 30 | 0 |
| `LinkRooms::take_place` | 58 | 0 | 0 |

`place_link_session`'s 2,786 B in the api image, by its frames: its own 534; `TransportState::place_wire`
1,406, of which `build_wire` 1,096 (the link's session, its transport and its actions made from the
opened link); the send parts filled into the face's site (`SitePlacing::fill`, `fill_held`) 226;
`link_params` 195; `link_tables` 72; the life's placing 67; `dialled_for` 47; `found_node`, `link_reader`,
`face_id`, `arm_pump`, `first_take_after` and the opened link's drop 22 to 34 each. The link is written
four times, once for each layer that keeps a view of it (win-wire 5.2): the pump in the row's read
column (`LinkRx`), the session's actions in the row's room, the send parts in the face's site, and a
handle on the row in the transport's record (`DirectPlaced`), through which every read of the link goes
again (`PlacedLink::lend_link` and the `OnLink` visitors `LendInto`, `TurnOn`, `ActOn`).

### 3.2 The end of a face and of the faces (PR-2)

| body | api | peer | client |
|---|---:|---:|---:|
| `LinkSupervisor::drain_closes` | 490 | 465 | 0 |
| `Ending::end_links` | 664 | 0 | 0 |
| `LinkSupervisor::tell_end` | 0 | 493 | 382 |
| `FaceLinks::remove_face` | 315 | 177 | 0 |
| `DirectFace::drop_link` | 254 | 182 | 112 |
| `FaceRow::give_back` | 138 | 138 | 0 |
| `close_held` | 141 | 111 | 123 |
| `FaceTable::release` | 118 | 118 | 118 |
| `FaceSite::carry_late` | 182 | 0 | 0 |
| `FaceLinks::lose_link` | 93 | 84 | 84 |
| `SiteFacts::clear` | 74 | 74 | 70 |
| `RejoinBuf::clear` | 58 | 58 | 58 |
| `FaceSite::hold_send` | 102 | 0 | 56 |
| `TablePlace::clear` | 48 | 48 | 41 |
| `LinkSupervisor::abort_link` | 45 | 45 | 45 |
| `FaceSite::let_go_called` | 58 | 0 | 0 |
| `FaceSite::taken_if_free_called` | 55 | 0 | 0 |
| `FaceSite::taken_called` | 42 | 0 | 0 |
| `FaceSite::carry_after` | 28 | 0 | 0 |
| `wake_reader` | 24 | 0 | 0 |
| `FaceSite::look_after_let_go` | 22 | 0 | 0 |
| `link_cells::lent_head` | 3 | 3 | 3 |
| `link_cells::give_back` | 3 | 3 | 3 |

The end of the faces (`end_links`, `LinkSupervisor::tell_end`, `drain_closes`): api 1,154, peer 958,
client 382 B; a table of one face ends its link by the link's own end already (close-D1,
`docs/size/steps/close-drain.md` section 3). The end of one face, the rest: api 1,803, peer 1,041, client
713 B, written by each layer that keeps a part of the face: the session's record (`remove_face`,
`lose_link`), the engine's face (`DirectFace::drop_link`), the face table's place (`FaceTable::release`,
`TablePlace::clear`), the row of the face's tables (`FaceRow::give_back`), the send site (`close_held`,
`SiteFacts::clear`, and in a build with `threads` the site's late and after paths, `FaceSite::*`), the
rejoin buffer (`RejoinBuf::clear`) and the link's task (`abort_link`).

### 3.3 The table (PR-1)

| body | api | peer | client |
|---|---:|---:|---:|
| `LinkSupervisor::link_to_node` | 316 | 316 | 0 |
| `FaceTable::take` | 298 | 263 | 244 |
| `AddedFaces::push_face` | 239 | 217 | 0 |
| `AddedFaces::faces_full` | 384 | 0 | 0 |
| `next_held` | 122 | 122 | 81 |
| `LinkSupervisor::put_link` | 89 | 89 | 88 |
| `FaceTable::split_mut` | 73 | 73 | 73 |
| `HeldMut::next` | 32 | 32 | 29 |
| `Held::next` | 29 | 29 | 26 |
| `FaceRow::write_face` | 23 | 23 | 22 |
| `FaceRow::write_set_over_zero` | 8 | 8 | 8 |

The places are a table of fixed rows already (peer-rows R2 to R8): what is left is the table's
second forms around them. A walk of the held places is an iterator of an iterator
(`Held` over `PlaceStore`, a `FilterMap` of the record over it, `next_held` out of line); a face's
room is a count by that walk at each accept (`faces_full`: `self.faces.faces().count() > max_faces`,
and in the api image the departed faces kept for their watchers, `full_for_untold` 237 of its 412 by its frames); a
face's place is taken in two steps, the row then the record (`push_face`: `take_row`, then
`vacant_place` and `fill`); and a node's link is a third walk (`link_to_node`, 247 of its 334 by its frames the
`find_map` over the same iterator).

### 3.4 The dial

| body | api | peer | client |
|---|---:|---:|---:|
| `LinkSupervisor::answer_dial` | 622 | 592 | 233 |
| `LinkSupervisor::end_dial` | 285 | 285 | 108 |
| `LinkPlan::goes_on_without` | 226 | 131 | 0 |
| `SiteFacts::node` | 129 | 129 | 0 |
| `LinkSupervisor::put_dial` | 128 | 128 | 0 |
| `LinkPlan::rest_unreached` | 58 | 54 | 0 |
| `Dial::answer_on` | 53 | 53 | 42 |
| `SiteFacts::tell_node` | 0 | 85 | 0 |
| `Dial::let_go_in` | 30 | 30 | 28 |

## 4. Where wz is larger, and why

| job | zenoh-pico | wz | excess |
|---|---:|---:|---:|
| a link placed as a face (2.1 against 3.1) | 1,818 / 863 / 863 | 5,470 / 4,908 / 3,860 | +3,652 / +4,045 / +2,997 |
| a face and the faces ended (2.2 against 3.2) | 672 / 565 / 565 | 2,957 / 1,999 / 1,095 | +2,285 / +1,434 / +530 |
| the table (2.4 against 3.3) | 66 / 66 / 66 | 1,613 / 1,172 / 571 | +1,547 / +1,106 / +505 |

1. **A link written once a layer.** zenoh-pico's add writes one record's fields (319 B) in one body;
   wz's placing makes a session, a transport and actions behind handles (`build_wire`), fills the send
   parts into a site of their own, and leaves a handle on the row that every later read goes through.
   The read's entry into a placed link is then two more bodies (`LinkRx::serve`, `LinkRx::take_held`),
   1,371 B in the api image, which exist because the link is reached through the row's column, not read
   where it lies.
2. **An end written once a layer.** Each layer that keeps a part of the face clears it in a body of its
   own (3.2). zenoh-pico's peer is one record, freed by one clear.
3. **A table walked three ways.** The places' walk, the room's count and the node's search are three
   bodies over one iterator of two layers; zenoh-pico's list is walked inline where asked.

What wz keeps that zenoh-pico does not have, and which the targets below keep: the session's end
drains the links side by side (the end waits for its slowest link, not the sum: `drain_closes`'s
contract, close-drain section 2 says why it is not the read's wait); one link a node
(`link_to_node`, peer-rows 8.3: a behaviour of wz's); a bounded table of places (P3), whose room is a
count, not a list's length.

## 5. Not losing: the dial

wz's dial bodies (3.4), api 1,531, peer 1,487, client 411 B, stand against zenoh-pico's dial and its
retries (2.3: the open's connect walk, the reopen task and the pending locators), 2,662, 2,614 and 2,614 B
in these cases, of which wz counts the open's walk in `open-close`. By the job the dial is not a losing
cell: no step of this note is a dial step. WW-E's chart keeps the two dial bodies its row names
(`answer_dial`, `end_dial`), as part of the life it makes one machine, and is judged as its own design
says (win-wire 5).

## 6. The structure: a face is one row, written once and ended once

A face's row is the one record of the face: its link (the flow by value, WW-L), its transport (the
sequence numbers, the receive state, the lease and keep-alive dues), its life (`UnicastLink`'s state,
later WW-E's chart instance), the facts read without its slot, and the send half under the row's send
lock as a field. peer-rows section 5.1 states that record; what this note adds is the three bodies over
it that still have a second form, each deleted whole.

### 6.1 PR-1: one walk of the faces, the filter inside its one step

Read by frame in the api image (`frames-pico-api-coop-nostd` of 2026-12-17), the table's bodies of 3.3
are mostly the job itself, not the table: `FaceTable::take`'s 341 B are the row's columns written
where the place lies (its maker), `link_to_node`'s 237 B of `find_map` are the one-link-a-node rule's
match, `push_face`'s 239 B are the face built in its record. What is the table's own is the walk: each
caller of `placed`, `faces`, `placed_mut` and the rows' walks stacks a filter of its own
(`FilterMap<Held>`, `Filter<Held>`) on the table's step, and inlines it with the adapters' `try_fold`
(`any_declares` 212 B, of which the walk's 90; `held` 118, of which 87); and the step itself is three
out-of-line bodies deep (`Held::next`, `HeldMut::next`, `next_held`).

PR-1 makes each walk one named iterator whose out-of-line step reads the table's step and passes over
what the walk does not hand out: `Placed`, `PlacedMut` and `BesideFaces` (a place with no face,
`wz-runtime-coop` `faces`), `Standing` (a place kept for its departed face, `wz-capi-coop`
`registry`); the table's `Held::next` and `HeldMut::next` are inlined into them, so `next_held` is the
one call under each. A caller's `find`, `any` or `count` is then a loop over one call.

Deletes: `face_table::Held::next` and `face_table::HeldMut::next` as bodies of their own, and each
caller's `FilterMap` or `Filter` over them.

Not done, each read and left: the room as a count kept by the table (`faces_full`'s walk is 85 B of its
412, the rest `full_for_untold`, WS-1f's, and a count would be a second record of what the places hold:
the walk counts faces, not places, and a place holds a row with no face while it is made and after
`FacePlaces::free`); `push_face` and `FaceTable::take` as one body (the take is the row's writing, which
stays); `LinkSupervisor::put_link` (WW-ROW's R3 changes its neighbours in the same block);
`FaceRow::write_face` and `write_set_over_zero` (the row's writes, 23 and 8 B).

Per message: a put's legs and a declaration's tell walk the faces through `Placed::next`, one call a
face as before (`Held::next` was out of line), with the filter in it.

### 6.2 WW-ROW (link-slots): a link placed by one write of its face's row

WW-ROW is link-slots' step, designed in `docs/size/steps/ww-u-row.md` and under way there (its R2 and
R3); the boundary its owner gave and the coordinating session ruled: the link's body and the dial's place
are WW-ROW's, the faces' table and the face's end are this lane's (PR-1, PR-2). What this section adds is
the reading of the placing by frame, sent to its owner. As win-wire 5.2 states it, now with the placing read by frame (3.1): placing a link writes the face's row
once, the link's transport, life and send half initialised in place from the opened link and the
session's parameters (one `init_in` of the row, not `LinkSession::init_in` and `UnicastLink::init_in`
behind a session made by `build_wire`); a read steps the row it holds, where the link lies; a send holds
the row's send half.

What the reading would have it delete, its row's `deletes` and, proposed past them:
`TransportState::place_wire` and `build_wire`, `SitePlacing::fill` and `fill_held`, `link_params`
as a step of the placing (read once into the row), `LinkSession` and its `init_in`, `SessionPump`,
`LinkRx` (`serve`, `take_held`) and `ReadColumn`, `DirectPlaced` and `PlacedLink::lend_link`, the
`OnLink` visitors (`LendInto`, `TurnOn`, `ActOn`), `OnUnit`, `SessionDatagramLink::lend` and
`recv_with`, `place_session_with_router` (the pump it builds in its place goes with `SessionPump`), `LinkRooms::take_place` (the
row's room made with it), and `Session::place_link_session` as a body above the row's init (what is
left of it is the row's `init_in` and the face's id).

Smaller by construction: zenoh-pico's add writes one record (2.1); the row is that record, written
where it lies. Per message: no handle read and no cell borrowed between the read and the link.

### 6.3 PR-2: a face ended by the one end of its row; the faces ended by one walk

The end of one face is one body over its row: its link let go of (its task ended, its socket closed),
its send half told to close or closed whole by the holder that lets go of it, its words cleared, its
reassembly cleared, its row of the face's tables given back and its place freed, in that order, under
the session's lock as today. The end of the faces tells every row and drains them side by side as
`drain_closes` does (close-drain section 2), over the loop of 6.1, and ends each row by that one end.

Read again by its completion proof (`docs/size/steps/link-set-life.md` section 6): what follows
deletes at most api 174, client 14, peer 157 B by itself; the layers' clears go with WW-ROW's one
record, and PR-2's row holds the re-read scope.

Deletes: `FaceLinks::remove_face`, `FaceLinks::lose_link` and `DirectFace::drop_link` as three bodies
(one is kept, the row's end), `FaceTable::release` and `TablePlace::clear` (the place freed by the row's
end), `FaceRow::give_back` (given back by it), `close_held` and `SiteFacts::clear` (the send half's close
and its words, one body), `RejoinBuf::clear`, `LinkSupervisor::abort_link` as a body of its own, and in a
build with `threads` the site's late and after paths (`FaceSite::carry_late`, `carry_after`,
`let_go_called`, `taken_called`, `taken_if_free_called`, `look_after_let_go`, `hold_send`, `wake_reader`)
as bodies apart from the row's end; `Ending::end_links` and `LinkSupervisor::tell_end` as two walks (one
walk is kept, which tells, drains and ends).

Smaller by construction: zenoh-pico's peer is freed by one clear (2.2); the row is one record, so its
end is one body, and the drain that zenoh-pico does not do stays one body. Per message: none.

### 6.4 The steps beside them

- **WW-R2**: the reader the row's only writer, folded into l3-W1-L5 (l3-readturn);
  `Session::owe_placing` is this cell's part of it.
- **WW-E** (link-slots): the one transport chart (`docs/size/steps/ww-e-chart.md`); the dial bodies it
  names are not this note's.
- **router-egress-one-form** (registered, this lane): the router's egress in one form
  (`docs/size/steps/one-declaration-writer.md` section 5), a step of the all-doors library judged against the
  zenoh router; it reaches no byte of the three cases here.

Order: PR-1, then WW-ROW (link-slots' own order), then PR-2, which ends the row WW-ROW makes and so
comes after it. Each step lands as it is ready and its measured deltas go in its register row; the replacement is judged when PR-2 lands.

## 7. The target, by case

| job | zenoh-pico | wz today | target | step |
|---|---:|---:|---:|---|
| a link placed as a face | 1,818 / 863 / 863 | 5,470 / 4,908 / 3,860 | 2,000 / 1,200 / 1,100 | WW-ROW (link-slots) |
| a face and the faces ended | 672 / 565 / 565 | 2,957 / 1,999 / 1,095 | 1,000 / 800 / 500 | PR-2 |
| the table | 66 / 66 / 66 | 1,613 / 1,172 / 571 | 1,250 / 900 / 450 | PR-1 |
| `owe_placing` | 0 | 62 / 0 / 0 | 0 | l3-W1-L5 |
| **this lane's steps (PR-1, PR-2)** | 738 / 631 / 631 | 4,570 / 3,171 / 1,666 | **2,250 / 1,700 / 950** | |
| the rows of one face, all four steps | 2,556 / 1,494 / 1,494 | 10,102 / 8,079 / 5,526 | 3,600 / 2,500 / 1,900 | |

The targets are estimates: each stands above zenoh-pico's by what wz keeps (section 4: the side-by-side
drain, one link a node, the bounded table) and by the session's parameters a row is initialised from,
which zenoh-pico's add reads from the transport. A step whose measurement leaves its job above its
target says by how much and why in its register row; the replacement is not finished until each job is
at its target or the excess is named and ruled.

Every wz body this lane's steps delete is the bodies of sections 3.2 and 3.3 as PR-1 and PR-2 name
them (6.1, 6.3); those of 3.1 are WW-ROW's, and `Session::owe_placing` l3-W1-L5's. No old path stays beside a new one: each step deletes
the bodies it replaces in the commit that writes the new body.

## 8. Held by

- PR-1: the face table's tests (`wz-session-core` `face_table`, `wz-runtime-coop` `faces`) as they stand;
  added: the walks of the faces pass over a held place with no face, to read, to change and beside a
  split face (`faces`), and a departed face is found by no id (`registry`).
- WW-ROW (its owner's): the link and read tests of `wz-runtime-coop` and `wz-capi-coop` (a link placed, read, its send
  held from another thread) as they stand; added: a link placed over a row whose last link went reads
  nothing of the last link.
- PR-2: the close tests (close-drain section 3's, the drain's own) as they stand; added, red first: a
  face ended while another thread holds its send half is closed whole by that holder, once.
- Performance: none of the three is on the data path's per-message work except WW-ROW, whose read
  reaches the link with no handle read; the receive arm of each case is the check.

## 9. Family patterns, proposed

The register's `peers` patterns give the family bodies of other jobs in the api image: `engine_of`,
`EngineRows`, `peer_pools` and `walk_ended` are the open's (`open-close`); `walk_turn` and `walk_column` an
advanced subscriber's column (`advanced`); `::walk\b` matches the face's read step (`read-turn`); and
`LinkSupervisor` takes the read's wait (`seen`, `read-turn`). Moving them is the register's change, which
the coordinating session makes with the refresh of the readings; until it does, section 1 counts them
where the patterns put them and names their steps.

## 10. What this note does not claim

- No figure here is measured by this lane, and no step is built. Each step is read on its tip against the
  four images.
- zenoh-pico's peer case and client case line tables were not read; their bodies are read by the explain
  reports' bytes, and the line tables of the api build stand for their shape.
- The client on use's case is not read; its rows are the client's in shape.
