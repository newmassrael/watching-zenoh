# The unicast job of the three images, body by body: a map of its work and its owners

Status: reading, 2026-12-18, lane `unit-receive`. Nothing was built, run or measured by this lane.
Every figure is read from the explain report of main `40e52bfc` that the coordinating session ran
for `pico-api-coop-nostd`, `pico-client-coop-nostd` and `pico-peer-coop` (`size_ledger_gate.py
--explain --lines '.'`, zenoh-pico pin `6a881c21dad1`), bytes given as api / client / peer. Every
estimate is marked as one. The register and the lanes' branches are read at origin/main
`3c696f0ff3` and on 2026-12-18. The method is `docs/size/steps/links-map.md` section 1's.

The job `unicast` (`deploy/size_ledger.json` `jobs`: "the unicast transport and the transport
common to both"), as the ledger reads it: wz 34,704 / 16,088 / 26,126 B against zenoh-pico 16,379 /
10,996 / 12,522 B, over by 18,325 / 5,092 / 13,604.

## 1. Method

- **A byte's job** is the ledger's (`links-map.md` section 1). For wz the job's rows are
  `wz_runtime_coop::faces`, `once_rows`, `pump_rows` and `transport`, and the session core's
  modules of the link and its actions (`session_actions`, `link_life`, `transport_tx`, `sn`, the
  admission and the reassembly); for zenoh-pico, `transport/`. This reading places 33,581 / 15,895 /
  25,906 B of wz (the ledger 34,704 / 16,088 / 26,126): a byte of no source line is placed by its
  body's module, which the ledger reads off the symbol, and 3% / 1% / 1% falls elsewhere. zenoh-pico's
  side is exact.
- **A work** is what a body does, read from its name and, where the name does not say, from the
  source function holding most of its job bytes. A body is counted under one work. The works are
  the drive's jobs of `docs/size/steps/one-drive.md` as this job holds them.
- **zenoh-pico's same work in another job** is named in the last column, by its bytes in that job.
  wz's bodies of these works hold rows in other jobs as well (the tasks and session jobs, chiefly);
  those are counted in their jobs' maps, not here.
- **An owner** is a step of `deploy/size-steps/register/` not in `landed.toml` whose `deletes`
  names the body ("named"), or a design that takes the body with no step naming it ("by design"). A
  lane is alive when its branch moved in the last day.

## 2. The works

wz and zenoh-pico are the job's bytes, with the number of bodies; "over" is wz minus zenoh-pico.
The largest bodies are given with the peer image's bytes (the api's where the peer has none).

| work | wz | zenoh-pico | wz over | wz bodies (largest, B) | zenoh-pico bodies (largest, B) | zenoh-pico's same work in another job (B) |
|---|---:|---:|---:|---|---|---|
| READ the read's turn over the faces, the look at a link's life, the face's row and its walks | 11,110 / 3,792 / 7,472 (121 / 40 / 66) | 2,469 / 1,388 / 1,421 (35 / 32 / 35) | 8,641 / 2,404 / 6,051 | `Session::look` 1,074, `SessionState::look` 933, `Session::session_turn` 868 | `_z_transport_peer_unicast_add` 322, `_z_new_peer` 266, `_z_transport_peer_unicast_copy` 100 | 2,313 / 993 / 2,207 (tasks, collections): `_zp_unicast_read_task_fn` 1,271, `_z_unicast_process_messages` 279, `_z_unicast_client_read` 225, `_zp_unicast_read` 206 |
| SEND a network message sent: the entry of each kind, the dispatch, the route, the batch | 9,113 / 5,613 / 7,262 (50 / 32 / 36) | 3,925 / 3,645 / 3,645 (15 / 15 / 15) | 5,188 / 1,968 / 3,617 | `LinkLeg::send_as` 1,518, `SessionLinkActions::dispatch_network_message_in` 947, `TxRoute::write` 736 | `_z_transport_tx_send_n_msg_inner` 1,272, `_z_send_n_msg` 443, `_z_transport_tx_send_t_msg` 408 | each kind's sender, in the session job: `_z_interest_send_decl_subscriber` 717, `_z_interest_send_decl_resource` 703, `_z_interest_send_declare_final` 167, `_z_send_declare` 76, `_z_send_undeclare` 76 |
| HANDSHAKE the link's machine: the handshake, its messages, the session core made, the lease's deadlines | 5,697 / 4,509 / 5,379 (30 / 20 / 28) | 2,328 / 1,882 / 1,969 (6 / 4 / 4) | 3,369 / 2,627 / 3,410 | `UnicastLink::input` 1,384, `record_established_at` 607, `SessionLinkActions::init_core` 596 | `_z_unicast_handshake_open` 836, `_z_unicast_handshake_listen` 601, `_z_unicast_transport_create` 424 | 1,668 / 757 / 1,120 (tasks, session): `_zp_unicast_keep_alive_task_fn` 456, `_zp_unicast_lease_task_fn` 366, `_zp_unicast_failed_result` 173 |
| PORTS the open's links, the ports listened on and accepted, the peers dialled beside, the faces ended | 4,757 / 687 / 4,275 (20 / 8 / 19) | 3,383 / 1,556 / 2,907 (14 / 9 / 13) | 1,374 / -869 / 1,368 | `TransportState::listen_row` 551, `LinkSupervisor::drain_closes` 494, `SessionState::port_refused` 347 | `_z_new_transport` 826, `_zp_unicast_accept_task_fn` 322, `_z_add_peers` 290 | 505 / 0 / 492 (tasks, session, system): `_zp_unicast_accept_task_fn` 194, `_zp_add_peers_task_fn` 192, `_z_add_peers` 90 |
| RECEIVE a unit read: the control messages, the fragments | 1,616 / 1,294 / 1,518 (10 / 9 / 9) | 2,547 / 2,406 / 2,461 (11 / 11 / 11) | -931 / -1,112 / -943 | `drive::read_control_in_place` 618, `drive::fragment_in_face` 391, `LinkRx::take_held` 152 | `_z_unicast_handle_fragment_inner` 772, `_z_unicast_recv_t_msg` 285, `_z_unicast_handle_frame` 276 | 147 (collections) |
| GROUP the group's life and step in this job's modules | 1,288 / 0 / 0 (11 / 0 / 0) | 844 / 119 / 119 (13 / 4 / 4) | 444 / -119 / -119 | `Session::group_life` 296, `Session::settle_groups` 278, `StepReads::take` 201 | `_z_transport_peer_multicast_copy` 95, `_z_transport_peer_multicast_clear` 13 | in the multicast job |
| CONN the transports' and links' info and events | 0 / 0 / 0 | 883 / 0 / 0 (10 / 0 / 0) | -883 / 0 / 0 | in wz's connectivity job | `z_info_links` 133, `_ze_admin_space_query_handler_impl` 126, `z_declare_transport_events_listener` 121 | - |
| total | 33,581 / 15,895 / 25,906 | 16,379 / 10,996 / 12,522 | 17,202 / 4,899 / 13,384 | | | |

`RingLend::lend` (547 in the peer), named in `links-map.md` under TX, is SEND's here, by design the
perf-tx lane's (section 3). `session::batch_door`, the batch a link owes written out, is SEND's,
against zenoh-pico's `_z_send_n_batch` (`link-set-life.md` section 3).

The peer's 13,384 is READ 6,051, SEND 3,617, HANDSHAKE 3,410 and PORTS 1,368, less RECEIVE's 943 and
GROUP's 119. The client listens on no port and dials no peer beside its one: its PORTS is under.

## 3. The owners

| work | wz over | rows (owner: ids, status) | named / by design / none (B) | lane alive | state |
|---|---:|---|---|---|---|
| READ | 8,641 / 2,404 / 6,051 | `l3-readturn`: l3-W1 (`Session::look`, `SessionState::look`, `session_turn`, `look_input`), l3-W2; `readturn`: OL-8b (`place_link_session`, `session_turn`); `l3-readturn-1215`: WP-1 (`session_turn`, `PumpRows::hold_face`, `walk_dues`). By design: PR-1 (`peers-one-row.md`: the `Placed` walks, `SiteFacts::clear`), WW-ROW (`lend_row_link`, `make_row`), PR-2 (`close_held`, `drop_link`), `row_turn`, `link_wait` and `pump` in l3-W1's design (`read-life-by-events.md`) | 5,309 / 1,940 / 4,126; 2,900 / 1,141 / 2,161; 2,901 / 711 / 1,185 | l3-readturn: yes, `l3-wait-mut` 2026-12-18 12:51; OL-8b: no, `readturn-b-1215` last 2026-12-16 02:31; WP-1: no branch (its `deletes` lie inside l3-W1's) | owned; 33 bodies in the peer no step names (section 4.4) |
| SEND | 5,188 / 1,968 / 3,617 | `perf-tx`: OL-3a (`LinkLeg::send_as`), OL-8d1 (`TxRoute::write`). By design: OL-8d1 (`docs/design/put-transport-one-send.md`: `dispatch_network_message_in`, `TxRoute::send_lent_on`, `TransportTx::emit_on_link`, `PlaceState::send_batch`) and the ring (`RingLend::lend`; the coordinating session's ruling of 2026-12-18 gives the tx ring to perf-tx after GQ-2) | 2,540 / 757 / 2,336; 2,041 / 2,348 / 2,514; 4,532 / 2,508 / 2,412 | yes: `put-one-1218` 2026-12-18 13:39 | owned; **the entries of each kind none** (4.1) |
| HANDSHAKE | 3,369 / 2,627 / 3,410 | `link-slots`: WW-E (`UnicastLink::input`, `walk_on`, the compiled charts, `TransportTimers::read_due`, the lease's and keep-alive's deadlines). By design: WW-E (`record_established_at`, nearest by `link-set-life.md` section 3), WW-ROW (`UnicastLink::init_in`) | 2,961 / 2,503 / 2,726; 872 / 907 / 907; 1,864 / 1,099 / 1,746 | yes: `ww-e1` 2026-12-18 01:42, `ww-row-ac3` 2026-12-18 10:16 | owned; **the actions and the core's making none** (4.2) |
| PORTS | 1,374 / -869 / 1,368 | `session-open-1215`: WP-2 (`listen_row`, `port_refused`, `open_ports`, `listen_next`); `sz-get`: AC-2 (`accept_at`); `l3-readturn-1215`: WP-1 (`dial_besides`); `link-slots`: WW-E (`end_dial`, `put_dial`). By design: PR-2 (`link-set-life.md`: `drain_closes`, `tell_end`, `end_links`); `peer-as-pico.md` PF-2 (`assemble`), PF-6 (`open_links`) and PF-7 (`link_to_node`), steps with no register row | 2,308 / 53 / 2,308; 1,588 / 311 / 1,561; 861 / 323 / 406 | WP-2: no, `session-open-1215` last 2026-12-16 08:20; AC-2: `sz-get-anyke-body` 2026-12-17 20:15; PR-2: its lane `preset-wire` wrote its note on 2026-12-18, no step branch | owned in name, two lanes stopped; **the endpoint texts none** (4.3) |
| RECEIVE | -931 / -1,112 / -943 | closed: D6 (`unit-receive.md`, RXU-1 and RXU-2); `link-slots`: WW-ROW (`LinkRx`) | 341 / 226 / 226; 1,275 / 1,068 / 1,292 | - | under zenoh-pico |
| GROUP | 444 / 0 / 0 | `group-one`: G0-o, G0-f, G0-g, OL-8c | 698 / 0 / 0; - ; 590 / 0 / 0 | yes: `g0o-w2` 2026-12-18 12:56 | owned, api only |

What is owned in name is not owned in effect where the lane stopped: WP-2 (the listen, 1,411 B in the
peer named) since 2026-12-16, OL-8b and WP-1 (their bodies lie inside l3-W1's, whose lane is
alive), and PR-2 and the `peer-as-pico.md` steps, written as designs with no step branch.

## 4. The largest works no step names

Each is read from the line table: the bytes of a source function inside every body of the work,
api / client / peer (one figure where the three agree). The causes are hypotheses read from the
table and the source at `40e52bfc`; nothing was measured.

### 4.1 SEND, the entries of each kind: 4,532 / 2,508 / 2,412 B

| source function (file @ function) | B | bodies |
|---|---:|---|
| `wz-session-core/src/session_actions.rs` @ `send_interest` | 288 / 224 / 224 | 1: `SessionLinkActions::send_interest` |
| `wz-session-core/src/session_actions.rs` @ `send_declare_entity_in` | 269 / 77 / 229 | 2: `SessionLinkActions::send_declare_entity_in`, `replay::send_change` |
| `wz-session-core/src/session_actions.rs` @ `dispatch_reply_parts` | 257 / 0 / 0 | 1: `SessionLinkActions::dispatch_reply_parts` |
| (no source line) | 252 / 122 / 121 | 7: `SessionLinkActions::send_interest`, `SessionLinkActions::dispatch_reply_parts`, `SessionLinkActions::send_declare_entity_in` ... |
| `wz-session-core/src/session_actions.rs` (no line) | 227 / 200 / 99 | 7: `replay::send_change`, `SessionLinkActions::send_interest`, `{closure#0}::write_lent` ... |
| `wz-session-core/src/session_actions.rs` @ `write_control` | 156 / 0 / 0 | 1: `{closure#0}::write_lent` |
| `wz-session-core/src/session_actions.rs` @ `send_push_at` | 45 / 154 / 45 | 2: `{closure#0}::write_wire`, `Session::put_on_dial::{closure#0}` |
| `wz-session-core/src/session_actions.rs` @ `route` | 135 / 97 / 71 | 7: `SessionLinkActions::dispatch_reply_parts`, `SessionLinkActions::hand_close`, `engine::batch_link` ... |
| `wz-runtime-coop/src/faces.rs` @ `on` | 64 / 0 / 135 | 2: `TurnOn::on`, `LendInto::on` |
| `wz-session-core/src/transport_tx.rs` @ `telling` | 121 / 79 / 40 | 3: `Session::get_on`, `SessionLinkActions::send_interest`, `Session::put_on_dial::{closure#0}` |
| `wz-session-core/src/transport_tx.rs` @ `on` | 110 / 0 / 0 | 2: `SessionLinkActions::dispatch_reply_parts`, `SessionLinkActions::send_response_final` |
| `wz-runtime-coop/src/faces.rs` @ `place` | 101 / 59 / 66 | 5: `at_once::tell_rows`, `Session::write_at_query_place`, `at_once::retracted` ... |
| `wz-session-core/src/transport_tx.rs` @ `emit` | 100 / 65 / 65 | 3: `IoOf::offer_lent`, `SessionLinkActions::hand_close`, `SessionLinkActions::send_keep_alive` |
| `wz-runtime-coop/src/faces.rs` @ `write_owed_now` | 96 / 92 / 92 | 1: `session::batch_door` |

What the table says:

- **Each kind writes its message in its entry.** `send_interest` holds the interest's message
  (its own function 224 B), `replay::send_change` inlines the declaration's
  (`send_declare_entity_in`, 229 B in the peer); `dispatch_reply_parts` and the control writers
  are the api's.
- **The route and the telling are inlined into each entry.** `route` lies in seven bodies,
  `transport_tx.rs` @ `telling` in three; `batch_door` writes what a link owes
  (`write_owed_now`, `first_owed`) as `engine::batch_link` and `flush_open_batch` do for the open.
- **zenoh-pico's same work is larger.** Its senders of each kind are in its session job
  (`_z_interest_send_decl_subscriber` 717, `_z_interest_send_decl_resource` 703 and the others of
  section 2's SEND row), and each calls `_z_send_n_msg`. wz's `send_interest` and `send_change`
  together are 887 B in the peer.

`link-set-life.md` section 2 read the entries' own plumbing at about 335 B of the api's. Hypothesis
(estimate): one entry with the kind as a value, the route and the telling held once in it, takes back
about 300 B of the api and 100 to 250 B of the client and the peer. The rest is each kind's work,
under zenoh-pico's: a diet beside OL-8d1, not a structure. Nearest lane: perf-tx.

### 4.2 HANDSHAKE, the actions and the core's making: 1,864 / 1,099 / 1,746 B

| source function (file @ function) | B | bodies |
|---|---:|---|
| `wz-session-core/src/session_actions.rs` @ `write_fields!` | 563 / 475 / 507 | 1: `SessionLinkActions::init_core` |
| `wz-runtime-coop/src/faces.rs` @ `of` | 98 / 0 / 79 | 1: `Session::begin_handshake` |
| `wz-session-core/src/session_actions.rs` @ `init_ack_sizes` | 77 / 0 / 97 | 1: `send_init_ack_with_cookie` |
| `wz-session-core/src/session_actions.rs` @ `send_open_lent` | 94 / 24 / 88 | 2: `send_open_ack`, `send_open_syn` |
| `wz-session-core/src/session_actions.rs` @ `send_init_lent` | 73 / 38 / 76 | 2: `send_init_ack_with_cookie`, `send_init_syn` |
| `wz-session-core/src/session_actions.rs` @ `init_core` | 71 / 35 / 71 | 1: `SessionLinkActions::init_core` |
| `wz-session-core/src/session_actions.rs` @ `write_close_on_this_link` | 68 | 2: `SessionLinkActions::tell_link_end`, `send_close_frame_with_reason` |
| `wz-session-core/src/session_actions.rs` @ `init_caps` | 50 / 49 / 64 | 2: `send_init_ack_with_cookie`, `send_init_syn` |
| `wz-runtime-coop/src/faces.rs` @ `end_handshake` | 63 / 59 / 60 | 1: `DirectIo::end_handshake` |
| `wz-session-core/src/session_actions.rs` @ `send_init_ack_with_cookie` | 60 / 0 / 56 | 1: `send_init_ack_with_cookie` |
| `wz-session-core/src/session_actions.rs` @ `route` | 50 | 2: `SessionLinkActions::tell_link_end`, `send_close_frame_with_reason` |

What the table says:

- **The core's making is a third of it and stays.** `init_core` writes the session core in place,
  field by field (`write_fields!`, 507 B in the peer), so the core is never on a stack;
  zenoh-pico's `_z_unicast_transport_create` (424 B) is the same work. `ww-e-chart.md` keeps it.
- **The handshake's messages already have two writers** (`send_init_lent`, `send_open_lent`); each
  action entry around them (`send_init_syn`, `send_init_ack_with_cookie`, `send_open_syn`,
  `send_open_ack`) still reads the sizes and the capabilities it writes (`init_caps` inlined into
  both init messages, `init_ack_sizes` into the ack).
- **The close is written twice.** `tell_link_end` and `send_close_frame_with_reason` each inline
  `write_close_on_this_link` and `route` (118 B over the two copies).
- **The face's side of the handshake** (`Session::begin_handshake` @ `of`, `DirectIo::end_handshake`)
  is 288 B in the peer, the steps of the link's life that WW-E makes one chart.

zenoh-pico writes and decides its handshake in two bodies, `_z_unicast_handshake_open` 836 and
`_z_unicast_handshake_listen` 601, against which WW-E's chart and these actions are one work.
Hypothesis (estimate): the close written by one action and the init's sizes and capabilities read
once take back about 150 to 300 B per image. The actions are the chart's interface: the nearest owner
is WW-E's lane, `link-slots`, as a step after its chart.

### 4.3 PORTS, the endpoint texts: 861 / 323 / 406 B

| source function (file @ function) | B | bodies |
|---|---:|---|
| `wz-session-core/src/link.rs` (no line) | 245 / 0 / 0 | 1: `LinkTexts::read` |
| `wz-session-core/src/link.rs` @ `text_at` | 130 / 0 / 0 | 1: `LinkTexts::read` |
| `wz-runtime-coop/src/faces.rs` @ `write` | 121 | 1: `EndpointTexts::write` |
| `wz-session-core/src/link.rs` @ `facts` | 43 / 0 / 0 | 1: `LinkTexts::read` |
| `wz-session-core/src/link.rs` @ `write_locator` | 40 / 0 / 0 | 1: `LinkTexts::read` |
| `wz-runtime-coop/src/faces.rs` @ `face_and_row_mut` | 35 / 18 / 35 | 2: `LinkSupervisor::hold_dialled`, `LinkSupervisor::put_link` |
| `wz-runtime-coop/src/faces.rs` @ `place_mut` | 35 / 30 / 35 | 2: `LinkSupervisor::hold_dialled`, `LinkSupervisor::put_link` |
| `wz-runtime-coop/src/faces.rs` @ `hold_dialled` | 33 / 23 / 33 | 1: `LinkSupervisor::hold_dialled` |

What the table says: `LinkTexts::read` (api 458 B) writes the locators of a face row's two ends
for a reader outside the row's lock (a watcher told of the row, a walk of the faces), an api work;
`EndpointTexts::write` (143 B) writes the endpoints a face was dialled and listened on;
`hold_dialled` and `put_link` place a dialled link in its face's row (`face_and_row_mut`, `place_mut`
in both). These are the endpoint readers and writers the coordinating session gave the `driver-links` lane with OPEN on
2026-12-18. Hypothesis (estimate): the texts written once, where the link is placed, take back under
200 B in the peer; `LinkTexts::read` is the watchers' work, which zenoh-pico counts in CONN.

### 4.4 The read's small bodies

2,901 / 711 / 1,185 B of READ are bodies no step names: 33 in the peer, the largest 76 B
(`session::declaration_prologue` 76, `Session::has_transport` 73, `SessionLinkActions::dispatch_written`
66, `zp_read` 66, `DirectFace::dial_endpoint` 64, `place_record_with_router` 62), and in the api
`FaceSite::carry_late` 273 and the threads build's face site. They are the read turn's helpers, called
from the bodies l3-W1, WP-1 and OL-8b delete; no structure of their own takes them, and they go or
stay with their callers. Not a work to own.

## 5. What the map does not say

- A work's "over" is not a target. Where zenoh-pico does the work in another job, its bytes are
  named, not subtracted; READ and HANDSHAKE are the read and lease tasks' in zenoh-pico's tasks job.
- The works are read by name; a body doing two works is counted in the one its name says.
- The four-image verdict of any hypothesis above is not read.
