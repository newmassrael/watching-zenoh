# The transport area by owner, and the life of the link set read for a structural cell (link-set-life)

Status: reading and completion proof, 2026-12-18, lane preset-wire, on main `8932f1398d`. Nothing was
built or measured by this lane. Every wz and zenoh-pico figure is the size ledger's explain report of
main `40e52bfc6e` (`size_ledger_gate.py --explain --lines '.'`, run by the coordinating session) for
`pico-api-coop-nostd` (api), `pico-client-coop-nostd` (client) and `pico-peer-coop` (peer); a body's
bytes are its whole linked bytes over every area its inlined copies lie in unless a column says
"transport share". `pdef` was not read. Between `40e52bfc6e` and this note's base, WW-ROW's steps
R3b and R4 (link-slots) landed and rewrote the placing of a link in
`crates/wz-capi-coop/src/engine/direct.rs`, so the figures of sections 5.2 and 5.3 for the placing
are the image before them.

It answers two briefs: a map of the transport area of api (wz 84,090 B against zenoh-pico's 25,185)
by owner, and whether the life of the link set (a face made from a dialled or taken link, and ended)
is a structural cell of its own. Answer to the second: no. Section 6 gives the completion proof: the
one structure that is this lane's to write (a row ended by one body, the faces by one walk) deletes
at most api 175, client 15, peer 155 B; the rest of the excess is the layers WW-ROW's one record
deletes, the life WW-E and l3-W1 make one, and behaviour of wz's that zenoh-pico does not have.

## 1. The transport area by owner

api, the area's bodies by the job they do, with the register rows that delete them:

| part | wz | zenoh-pico | rows (owner) |
|---|---:|---:|---|
| the read: pump, the turn, the look, the link's wait, its input | ~28,000 | ~5,000 | l3-W1 and its L1 to L7, l3-W2 (l3-readturn), OL-3b, OL-8b (readturn) |
| multicast: the group's read, life, join, tell and settle | ~23,600 | ~6,500 | G0-* (group-one), GK* (group1-1212), OL-6c, OL-8c (group-one) |
| the send: dispatch, `TxRoute`, `PlaceState`, the sends of each kind | ~13,200 | ~3,800 | OL-8d1, OL-8d, OL-3a (perf-tx), WP-4 (perf-tx-struct-1215), WW-ROW (link-slots) |
| links and the open: the handshake and its charts, the link set, the ports | ~17,900 | ~6,500 | WW-E, WW-ROW (link-slots), WP-2, OI-1 (session-open), PR-1, PR-2, OL-8b, WP-1 |
| lease and keep-alive | ~1,400 | ~1,250 | WW-E (its deadlines), LO-1 to LO-4 (lease-one) |
| **the area** | **84,090** | **25,185** | |

zenoh-pico's last ~2,100 B are the admin space's and the info calls' (`_ze_admin_space_*`,
`_zp_unicast_info_session`, `z_info_links`), which wz counts in other areas.

## 2. One send entry: not a cell

The question was whether the sends of each kind enter the transport through bodies of their own that
one entry would delete. 21 bodies were read, api 7.5 KB, of which the transport's share is ~3.0 KB.
What one entry would delete is the entries' own plumbing, their lines of argument and frame:

| body | api | its entry's bytes |
|---|---:|---:|
| `SessionLinkActions::send_interest` | 898 | 60 |
| `SessionLinkActions::dispatch_reply_parts` | 463 | 83 |
| `SessionLinkActions::send_response_final` | 101 | 58 |
| `SessionLinkActions::dispatch_written` | 66 | 57 |
| `SessionLinkActions::dispatch_asked` | 141 | 72 |
| the other 16 | | 0 |

About 335 B. The rest of the 7.5 KB is each kind's own work: its gates, its message's builder, its
records, the handshake's messages (`write_lent` 606, `send_init_ack_with_cookie` 435, `send_open_syn`
and `send_open_ack` 223 each) and the replay's `send_change` 954. The send's core
(`dispatch_network_message_in` 1,329 whole, `TxRoute`, `PlaceState`) is OL-8d1's
(`docs/design/put-transport-one-send.md`). A diet of at most ~300 B, not a structural cell.

## 3. Bodies no register row names

The transport's share in api of the bodies no row's `deletes` names, the largest first, with the
nearest design that reaches them and zenoh-pico's body of the same job:

| body | B | nearest design | zenoh-pico |
|---|---:|---|---|
| `SessionLinkActions::dispatch_network_message_in` | 1,070 | OL-8d1, WW-ROW | `_z_transport_tx_send_n_msg` 1,328 |
| `session::batch_door` | 655 | none | `_z_send_n_batch` 514 |
| `SessionLinkActions::init_core` | 652 | none (WW-E leaves it, `ww-e-chart.md`) | `_z_unicast_transport_create` 571 |
| `SessionActionsBinding::record_established_at` | 576 | WW-E | `_z_transport_peer_unicast_add` 923 |
| `DirectFace::drop_link` | 359 | WW-ROW (link-slots) | `_z_transport_peer_unicast_clear` 61 |
| `UnicastLink::init_in` | 307 | WW-ROW | (in the add) |
| `Session::write_at_query_place` | 278 | none | - |
| `faces::lend_row_link` | 255 | gone by WW-ROW R4 | - |
| `DirectSink::declare` | 206 | none | - |
| `TxRoute::send_lent_on` | 197 | OL-8d1 | - |
| `Session::make_row` | 184 | WW-ROW | - |
| `IoOf::offer_lent` | 173 | none | - |
| `OpenPersistence::listen_next` | 170 | WP-2 | `_z_listen_link` 465 |
| `TransportTx::emit_on_link` | 145 | OL-8d1 | `_z_link_send_t_msg` 247 |
| `handed::count_bits`, `handed::insert_bit` | 265 | none | - |
| `session::declaration_prologue` | 139 | none | - |
| `DirectSink::request`, `DirectSink::publish_request` | 235 | none | - |
| `IoOf::admit_chain` | 133 | none | - |
| `SessionState::push_face` | 122 | PR-1 | (the list's push, 56) |
| `engine::batch_link` | 120 | none | - |
| `DirectFace::hold_tx`, `DirectFace::try_tx` | 218 | WW-ROW | - |
| `SessionState::hold_ports_while_handshaking` | 105 | WP-2 (proposed, `peers-one-row.md` 1) | - |
| `credential_identity::lowercase_hex`, `zid_from_wire` | 178 | none | - |

About 10.4 KB in 104 bodies; most of it lies beside a row's bodies and is that row's to read when it
lands. What stands with no design at all (`batch_door`, `init_core`, `write_at_query_place`, the
`DirectSink` requests, `handed`, `declaration_prologue`, `offer_lent`, `admit_chain`,
`batch_link`, `credential_identity`) is ~3.0 KB, each body at or near zenoh-pico's of the same job
where it has one.

## 4. The life of the link set, by job

The life of the link set is what makes a face from a link (dialled at the open, dialled beside the
dial role's face, or taken on a port) and what ends a face and the faces. zenoh-pico's peer is one
record of a list, added by one body and freed by one clear (`docs/size/steps/peers-one-row.md`
section 2 reads it by line). By job, api / client / peer:

| job | zenoh-pico | wz | rows |
|---|---:|---:|---|
| the peers dialled beside the first (4.1) | 2,444 / 1,078 / 2,197 | 1,847 / 110 / 1,474 | WP-1 |
| a link placed as a face | 931 / 322 / 322 (the add) | 2,679 / 1,897 / 2,370 | WW-ROW, OL-8b |
| the handshake begun and ended as steps of the life | (blocking, in the dial: `_z_unicast_open_peer` 156) | 1,843 / 395 / 1,565 | WW-E, WW-ROW |
| a face and the faces ended (section 5) | 672 / 565 / 565 | 2,641 / 1,232 / 1,902 | PR-2 |
| kept by wz, beside the end (section 5) | 0 | 1,470 / 0 / 636 | - |

The dialling is at zenoh-pico's or below it; the placing is WW-ROW's (and is being rewritten by it);
the handshake's steps are the life's, which WW-E makes one chart. What is left as a job of its own is
the end.

### 4.1 The peers dialled beside the first

zenoh-pico: `_zp_add_peers_task_fn` 453, `_z_add_peers` 380, `_z_add_peers_impl` 286, `_z_new_peer`
513 / 266 / 266, the pending locators' vector (`_z_pending_peers_copy_from_locators` 337, `_move` 129,
`_clear` 89, `_has_pending` 67, `_z_pending_peer_elem_clear` 45, `_null` 41), `_z_new_peer_tcp` 80 and
`_z_transport_open_error_is_retryable` 24 (`vendor/zenoh-pico/src/transport/manager.c` @
`static z_result_t _z_add_peers_impl(_z_transport_t *zt, const _z_id_t *session_id, _z_pending_peers_t *pending_peers,`).
wz: `Session::dial_besides` 1,690 / 0 / 1,317 (`AddedFaces::dial_face` inlined) and
`LinkSupervisor::hold_dialled` 157 / 110 / 157. Not a losing job.

## 5. wz's end, by body

| class | body | api / client / peer | entry and exit (signature and closing lines) | unattributed |
|---|---|---:|---:|---:|
| E1 | `SessionState::remove_face` | 315 / 0 / 177 | 39 / 0 / 17 | 12 / 0 / 12 |
| E1 | `SessionState::lose_link` | 93 / 84 / 84 | 14 / 14 / 14 | 0 / 0 / 0 |
| E1 | `LinkSupervisor::abort_link` | 45 / 45 / 45 | 3 / 3 / 3 | 9 / 9 / 9 |
| E2 | `DirectFace::drop_link` | 444 / 313 / 203 | 42 / 29 / 22 | 0 / 7 / 21 |
| E2 | `FaceTable::release` | 102 / 102 / 102 | 6 / 6 / 6 | 7 / 7 / 7 |
| E2 | `TablePlace::clear` | 54 / 26 / 54 | 6 / 1 / 6 | 7 / 0 / 7 |
| E2 | `FaceRow::give_back` | 157 / 0 / 157 | 22 / 0 / 22 | 0 / 0 / 0 |
| E2 | `faces::close_held` | 178 / 132 / 120 | 18 / 20 / 20 | 6 / 3 / 3 |
| E2 | `SiteFacts::clear` | 138 / 130 / 138 | 2 / 2 / 2 | 2 / 2 / 2 |
| E2 | `RejoinBuf::clear` | 83 / 83 / 83 | 1 / 1 / 1 | 4 / 4 / 4 |
| E3 | `SessionState::end_links` (api), `LinkSupervisor::tell_end` (client, peer) | 638 / 317 / 426 | 32 / 27 / 40 | 43 / 20 / 36 |
| E4 | `Session::let_go_links` (`close_row` inlined) | 394 / 0 / 313 | 43 / 0 / 25 | 75 / 0 / 49 |
| K | `LinkSupervisor::drain_closes` | 652 / 0 / 636 | 72 / 0 / 83 | 109 / 0 / 129 |
| K | `SessionState::let_go_if_spent` | 159 / 0 / 0 | 24 / 0 / 0 | 18 / 0 / 0 |
| K | `Session::hand_lost_tokens` | 659 / 0 / 0 | 38 / 0 / 0 | 37 / 0 / 0 |
| S | `FaceSite::carry_late`, `carry_after`, `let_go_called`, `taken_called`, `taken_if_free_called`, `look_after_let_go`, `hold_send`, `faces::wake_reader` | 697 / 59 / 0 | 107 / 17 / 0 | 16 / 3 / 0 |

E1 is the end of one face's record; E2 the clear of each layer that keeps a part of the face (the
send place's parts and facts, the face table's place, the row of the face's tables, the rejoin
buffer); E3 the end of the faces' links (the ports cleared, every peer told, the drain, each link
closed and its task ended); E4 the end of each row (its life told `Close` through the look, its place
let go of, its link's parts dropped). K is wz's behaviour beside the end: the closes drained side by
side (the end waits for its slowest link, `docs/size/steps/close-drain.md` section 2), and a departed
face kept for its watchers and its lost tokens. S is the send place's protocol with a send of another
thread, which the end uses but which every hold of the place runs: WW-ROW-R4 and site-W1's.

Each E2 body is one already: `SiteFacts::clear` has five callers, `FaceTable::release` two (the
let go and the table's drop), `TablePlace::clear` two (the free and the place's drop),
`RejoinBuf::clear` every way a fragment's chain ends, each out of line for that reason.

## 6. Where the end is larger, the one structure, and its completion proof

### 6.1 Why

zenoh-pico ends a peer by one clear of one record and the peers by one close and one clear of the
transport (672 / 565 / 565). wz's end has the same two passes (E3, the links' I/O; E4, the rows'
state), but each pass reaches the face through every layer that keeps a part of it, and E4 ends each
row through its life. Of the excess (api +1,969, client +667, peer +1,337 over E1 to E4):

- the layers' clears (E2, api 1,156 / 786 / 857) are the job of each layer, not a second form of one;
  they go when the layers go, which is WW-ROW's one record of a link (`docs/size/steps/ww-u-row.md`:
  the facts, the parts and the link in the row, written once);
- E4's body is the look's `Close` (`close_row`), the life's, which l3-W1 and WW-E make one;
- what is the end's own is the entries and exits of E1 to E4 and the second walk.

### 6.2 The one structure

A face ended by one body over its row (`remove_face` the one body, `lose_link` folded into it: the
record's link let go of, its tables given back, its place freed), calling the layers' clears as today;
the faces ended by one walk that tells, drains (K, kept) and ends each row by that body (E3 and E4 one
walk). `abort_link` stays a body: five callers of the replay's end call it besides the end's.

### 6.3 Completion proof

What the structure deletes, read from the bodies' lines (upper bounds: every entry and exit byte of the
folded bodies and every byte the report attributes to no line), less what it writes:

| | api | client | peer |
|---|---:|---:|---:|
| `lose_link` folded into `remove_face`, the one body: its entry, exit and unattributed bytes | -14 | -14 | -14 |
| `abort_link`, E2 called from that body as today: each has callers besides the end | 0 | 0 | 0 |
| E3 and E4 one walk: E4's entry, exit and unattributed bytes and its walk of the rows (`once_rows`) | -160 | 0 | -143 |
| the one body and the one walk: no frame beside the ones kept | 0 | 0 | 0 |
| **new minus deleted, at most** | **-174** | **-14** | **-157** |

Against the end's excess of api +1,969, client +667, peer +1,337, and against PR-2's estimate of
1,700 to 2,000: the structure of this lane's own takes at most 12 percent of the end's excess (2 in
the client, whose end has one face and no second walk), by frames and one walk. That is a diet's size, so the end is not a structural cell of its own: the
cell is WW-ROW's record (the layers' clears) and the life (E4), and PR-2 is the diet after them.

No spike was made: the only new shape is one body over the same calls, whose bytes the table reads
from the frames already; a spike of the record whose clears would go is WW-ROW's, whose steps
(R3b, R4) are measured in their rows.

### 6.4 Withdrawn (2026-12-25)

The one walk of E3 and E4 does not hold any more: the close waits for its peers with no lock held and
ends the rows only after it let go of them, so a program's other calls go on while it waits. The walk
that tells and drains and the walk that ends the rows are apart by that order. Without the one walk the
table above leaves `lose_link` folded into `remove_face`, 14 B at most, which is no step.

## 7. The register

- PR-2 went to this lane (the coordinating session's ruling of 2026-12-18) and is withdrawn
  (section 6.4); its estimate was read again by section 6.3 and its `deletes` kept the end's own bodies: the send place's protocol
  (S) is the place's (WW-ROW-R4, site-W1), and the layers' clears (E2) stay bodies of their own
  while their other callers do.
- No row is made for the dialling or the placing (section 4): the dialling does not lose, the placing
  is WW-ROW's and OL-8b's, `AddedFaces::dial_besides` stays in WP-1's `deletes`.

## 8. What this note does not claim

- No figure here is measured by this lane, and no step is built.
- The placing's bytes are the image before WW-ROW's R3b and R4; that row's `measured` holds them.
- zenoh-pico's client and peer line tables were not read; their bodies are read by the explain
  reports' bytes.
- The entries' and exits' bytes are the lines the report gives the signature and the closing brace
  of each body, and its bytes with no line; a fold may save more where a call's arguments are built
  twice, which section 6.3's row of calls bounds.
