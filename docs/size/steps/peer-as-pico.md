# The peer step rebuilt as zenoh-pico's bodies

The peer step is what `pico-peer-coop` holds over `pico-client-coop-nostd`: the listen, the
faces past the first, and the scout that the peer case builds and the client case does not. wz
does that work in 207 bodies of its own. zenoh-pico does it in 24, of which 10 are over 250 B.
Shaving the 207 one at a time has taken back a few hundred bytes a step, while the gap is about
40 KB. This note states one structure for the whole step instead: one wz body for each zenoh-pico
body. Every old body goes whole when its replacement lands, and each behaviour zenoh-pico does
not have folds into one policy, off in the zenoh-pico preset, so that preset builds none of it.

## 1. The reading

| what | source | how read |
|---|---|---|
| wz's step | the libraries the size ledger recorded on 2026-12-15 for `pico-peer-coop` and `pico-client-coop-nostd` | `nm -S -C`, text symbols, the two diffed by name: +49,004 B (+64,981 in 207 new and 97 grown bodies, -15,977 in 41 gone and 41 shrunk) |
| zenoh-pico's step | the reference libraries of the same two cases, the same run (pin `6a881c21dad1`), built apart only by `Z_FEATURE_UNICAST_PEER` and `Z_FEATURE_SCOUTING` | the same diff: +8,514 B text, 24 bodies (84 B of it in bodies under 16 B) |

The body view counts code where it was inlined, on both sides, so a body's bytes include the
helpers its compiler folded into it. Read raw, the step is 5.76 times zenoh-pico's.

**Counting rule (like for like).** A body that zenoh-pico compiles into its client build is counted
in the client column on both sides, even where wz's client case does not link it. The accepting
handshake is such a body. zenoh-pico's client build has `_z_unicast_handshake_listen` (655 B) and its
peer step counts none of it. So wz's accepting handshake, 3,211 B in this reading
(`encode_init_into`, `project_parts`, `send_open_lent`, `send_init_ack_with_cookie`, the
extension and number writers copied for its sink, the accepting states' effects), is counted in the
client column too, not in the step. Read this way the step is **45,793 B against 8,514, 5.38
times**, and every figure below uses this reading. The client case's comparison carries the 3,211,
as zenoh-pico's client carries its 655.

## 2. The area, paired body by body

Each zenoh-pico body is cited at its definition. The wz bodies were sorted into zenoh-pico's duties
by name. A row's wz figure is net: what grew, less what the peer case no longer has of the
client's.

| duty | zenoh-pico body (definition) | pico, B | wz bodies (B, peer over client) | wz, B | times |
|---|---|---:|---|---:|---:|
| P1 take a connection and its handshake | `_zp_unicast_accept_task_fn` (`vendor/zenoh-pico/src/transport/unicast/accept.c` @ `_z_fut_fn_result_t _zp_unicast_accept_task_fn(void *ctx, _z_executor_t *executor) {`, line 65); its handshake `_z_unicast_handshake_listen` is in its client build | 552 | `TransportState::listen_row` 1,540, `encode_init_into` 1,052 (less `write_init` 727), `LinkPlan::open_ports` 769, `LinkPlan::port_refused` 712, `project_parts` 566, `address_text::read_socket_addr` 551, `send_open_lent` 475, `EndpointView::link_config` 468, `ExtEntryWire::write_printed_in` 396, `send_init_ack_with_cookie` 383, `Ports::settle` 260, the extension and number writers copied for the sink | 4,443 (7,654 less the accepting handshake's 3,211, counted in the client column) | 8.0 |
| P2 read every face | `_zp_unicast_read_task_fn` (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(void *ztu_arg, _z_executor_t *executor) {`, line 379) +1,197; its wait iterator `_z_unicast_wait_iter_next` (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static bool _z_unicast_wait_iter_next(_z_socket_wait_iter_t *iter) {`, line 149) 59, `get_socket` 28, `set_ready` 24 | 1,308 | `Session::session_turn` 3,136, `Session::look` 1,245, `SessionState::look` 947, `StreamFlow::receive` 799, `DirectFace::step_look` 740, `Session::link_wait` 637, `DirectFace::begin_look` 624, `read_control_in_place` 538, `Session::pump` 491, `poll_on` 446, `PumpRows::hold_face` 191, `Session::row_turn` 157 | 10,711 | 8.2 |
| P3 lease and keep-alive | `_zp_unicast_lease_task_fn` (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(void *ztu_arg, _z_executor_t *executor) {`, line 128) +247; `_zp_unicast_keep_alive_task_fn` (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_keep_alive_task_fn(void *ztu_arg, _z_executor_t *executor) {`, line 172) +179 | 426 | `LinkSupervisor::drain_closes` 542, `LinkSupervisor::tell_end` 540 (less 401), `Session::walk_dues` 456, `Session::let_go_links` 282, `FaceLinks::remove` 177, `Session::end_wait` 133 | 1,487 | 3.5 |
| P4 dial the other peers | `_z_add_peers` (`vendor/zenoh-pico/src/transport/manager.c` @ `z_result_t _z_add_peers(_z_transport_t *zt, const _z_id_t *session_id, _z_pending_peers_t *pending_peers,`, line 393) 380, `_z_add_peers_impl` (line 300) 286, `_zp_add_peers_task_fn` (line 457) 466 | 1,132 | `Session::dial_besides` 1,209, `Session::open_links` 659, `LinkSupervisor::end_dial` 285 (less 108), `OpenPersistence::listen_next` 235, `LinkSupervisor::put_dial` 141, `LinkPlan::goes_on_without` 131 | 2,571 | 2.3 |
| P5 open as a peer | `_z_open` (`vendor/zenoh-pico/src/net/session.c` @ `z_result_t _z_open(_z_session_rc_t *zn, _z_config_t *config, const _z_id_t *zid) {`, line 510) +314, `_z_new_transport` (`vendor/zenoh-pico/src/transport/manager.c` @ `z_result_t _z_new_transport(_z_transport_t *zt, const _z_id_t *bs, const _z_string_t *locator, z_whatami_t mode,`, line 200) +270, `_z_open_locators_peer` (`vendor/zenoh-pico/src/net/session.c` @ `z_result_t _z_open_locators_peer(_z_session_rc_t *zn, _z_string_t *listen_locator,`, line 309) +95 | 679 | `Session::assemble` 3,529 (the client's 2,552 gone), `open::region::lend_session` +1,309, `place_link_session` +509, `place_session` +487, `AddedFaces::push_face` 486, `open_request` +486, drop glue of the rows 444, `SetSource::build` +437, `FaceTable::take` 309, `ChainSlots::take` 254, `RawRows::bind_place` and `detach` 439 | 8,759 | 12.9 |
| P6 a put to every peer | none in the step: one batch written to every peer's socket by the client build's transmit (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_flush_buffer(`) | 0 | `LinkLeg::send_as` 2,304, `PlaceState::chain_from` 1,685, `Session::send_on_links` 575, `Session::fan_out_unheld` 522, `TxRoute::send_lent_on` 456, `Session::put_on_links` 365, `leg_of` 226, `decide_alone` 194; the client's `put_on_dial` 2,095 and `TxRoute::write` 1,213 gone | 3,944 | - |
| P7 what a new peer is told | none in the step: `_z_interest_push_declarations_to_peer` is in the client build | 0 | `dispatch_declare_record` +566 net, `RemoteDeclPeer` methods, `replay::send_change` 242, `OwedSend::send` 264, against the client's inline table's `apply_declared` and `apply_undeclared` | 350 | - |
| P8 one face for each node | none: each link is a peer of its own (`vendor/zenoh-pico/src/transport/peer.c` @ `z_result_t _z_transport_peer_unicast_add(`) | 0 | `LinkSupervisor::answer_dial` 362, `link_to_node` 334, `seen` 297, `SiteFacts::node` 129, `tell_node` 109 | 1,231 | - |
| P9 the host lock | none: the case is single-threaded on both sides | 0 | `RawLock::lock_contended` 194, the futex calls 62, the queues' `close` 110 | 423 | - |
| S1 the scout's window | `_z_scout_inner` (`vendor/zenoh-pico/src/session/scout.c` @ `_z_hello_slist_t *_z_scout_inner(const z_what_t what, _z_id_t zid, const _z_string_t *locator, const uint32_t timeout,`, line 314, the body compiled where `Z_FEATURE_SCOUTING` is on) 2,970 with its static helpers; `_z_scout` (`vendor/zenoh-pico/src/net/primitives.c` @ `void _z_scout(const z_what_t what, const _z_id_t zid, _z_string_t *locator, const uint32_t timeout,`, line 79) 173; its wait iterator (`vendor/zenoh-pico/src/session/scout.c` @ `static bool _z_scout_wait_readable_next(_z_socket_wait_iter_t *iter) {`, line 200) 75, `set_ready` 65, `reset` 35 | 3,318 | `scout_port::open` 1,832, `read_hello` 840, `ScoutMembers::open_asker` 609, `Scouting::step` 487, `parse_multicast_locator` 412, `interfaces_in` 561, `each_interface` 310, `PosixUdpSocket::bind` 355, `scout_frame` 327, `TableHello::read_each` 312, `scout_port::drain` 304, `Scouting::begin` 302, `multicast::leaving_by` 283, `ScoutingCompiled::process_event` 224 | 9,267 | 2.8 |
| S2 the scout's door | `z_scout` (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_scout(z_moved_config_t *config, z_moved_closure_hello_t *callback, const z_scout_options_t *options) {`, line 810) 533; `_z_scout_process_hello` (`vendor/zenoh-pico/src/session/scout.c` @ `z_result_t _z_scout_process_hello(const _z_s_msg_hello_t *message, _z_hello_slist_t **hellos, bool exit_on_first) {`, line 241) 380; `z_whatami_to_view_string` (line 790) 67; the hello getters 35 | 1,015 | `z_scout` 1,447, `keep_hello` 496, `StringArrayState::copied` 383, `ScoutConfig::read` 289, `config_text` 149, `z_hello_locators` 139, less `z_string_array_clone` 308 | 2,326 | 2.3 |
| other | | 84 | samples and handlers inlined apart, 281 | 281 | |
| the accepting handshake, counted in the client column on both sides | `_z_unicast_handshake_listen`, in zenoh-pico's client build | (655) | the bodies the counting rule names | (3,211) | |
| **the step** | 24 bodies | **8,514** | 207 new bodies, 97 grown, 41 gone, 41 shrunk | **45,793** (49,004 raw) | **5.38** |

## 3. The structure: one body for each of zenoh-pico's

The client is the table of one row (`docs/size/steps/peer-rows.md` section 9, P13). Each duty the
peer does for many faces is the client's body called over the rows. A second body written for many
faces is what goes. No body is specialised for one face beside a general one: that keeps two bodies
and the difference.

| wz body | stands for | what it does | the bodies it deletes, whole |
|---|---|---|---|
| B1 `accept_one` | `_zp_unicast_accept_task_fn` | called by B2 when the listening socket is readable: takes one connection, runs the accepting handshake on it through the session machine's accepting states, and takes a row of the face table for it; a port it cannot listen on refuses the open, as zenoh-pico's open refuses it | the share of `session_turn` that accepts, `listen_row`, `open_ports`, `port_refused`, `Ports::settle`, `hold_ports_while_handshaking`, the listener's own endpoint reader (`read_socket_addr`, `EndpointView::link_config`, `locator_text::socket_addr`; the dial's reader reads a listen locator too), the copied extension and number writers (the client's writers take the acceptor's records) |
| B2 `read_pass` | `_zp_unicast_read_task_fn` and its wait iterator, and the lease tasks (`_zp_unicast_lease_task_fn`, `_zp_unicast_keep_alive_task_fn`) | one wait over the rows' sockets and the port, the host's own set (`docs/size/steps/peer-proportion.md` 9.8), then `row_turn`, the face row's one step, the client's too, for each ready row; each row's due (a KeepAlive to send, a lease run out) is read within that one pass, so no second walk over the rows exists; a link owing a write keeps its room and is not waited on inside the stack; the group's rows join by `cfg` | `Session::look`'s and `SessionState::look`'s many-face arms, `step_look`, `begin_look`, `carry_look`; the dues' walk (`walk_dues`, `drain_closes`, `tell_end`'s per-face form, `let_go_links`, `end_wait`, `FaceLinks::remove`'s second path); the rest of P2's bodies as `docs/size/steps/l3-one-session-body.md` names them. `row_turn` stays |
| B4 `dial_pass` | `_z_add_peers`, `_z_add_peers_impl`, `_zp_add_peers_task_fn` | the client's dial called for each connect endpoint the table does not hold, at the open and again at the retry's due | `dial_besides`, `open_links`' second path, `end_dial`, `put_dial`, `goes_on_without`, `rest_unreached`, `listen_next` |
| B5 `open` | `_z_open`, `_z_new_transport`, `_z_open_locators_peer` | the client's open over a face table whose row count is data: one assemble, each row's memory taken when the row is (the zenoh-pico preset's storage, `OnUse`, `docs/size/steps/heap-native.md` section 9), then B1's port and B4 | the peer form of `assemble`, `lend_session`'s peer part, `SetSource::build`, the peer forms of `FaceTable::take` and `release`, `RawRows`' lent ids and `ChainSlots::take`, `AddedFaces::push_face` |
| (none) | the client build's transmit | a put is the client's writer called over the faces it reaches, under one send place | `LinkLeg::send_as`, the peer copy of `PlaceState::chain_from`, `send_on_links`, `fan_out_unheld`, `decide_alone`, `leg_of`, `live_to_publish`, `TxRoute::send_lent_on` |
| B6 `scout_once` | `_z_scout_inner`, `_z_scout` and its wait iterator | on the caller's thread: one walk of the interfaces opening a socket on each as it is met, the Scout sent on each, one wait over them to the window's end, each Hello decoded once into the caller's list | the scout port (`scout_port::open`, `drain`, `send`, `close`, `Scouting::step`, `begin`, `window`, `Taker::take`), the interface walks past one, `parse_multicast_locator`, the hello table's staging (`read_each`, `stage`) |
| B7 `z_scout` | `z_scout`, `_z_scout_process_hello` | reads the config once, calls B6, hands the hellos over last first (zenoh-pico's order), a kept hello one block | `keep_hello`'s array of strings (`StringArrayState::copied`), `config_text`, `ScoutConfig::read`'s second reading |

That is six bodies (B1, B2, B4 to B7). zenoh-pico has 13 over 100 B and 11 helpers under 100 B (its wait iterators
and hello getters), which stay with their callers on both sides. No duty gets more bodies than
zenoh-pico gives it: its lease and keep-alive tasks are no body here but each row's due read in B2's one pass, its three add-peer bodies
one, its three open bodies one, and its scout's two bodies and door's two one each.

What zenoh-pico does not do becomes one policy each. In the zenoh-pico preset each is off, so
that build compiles none of its code:

| policy | what it keeps on | bytes off in this case | where it is |
|---|---|---:|---|
| `link-admission` | one face for each node (P8) | 1,231 | a capability today; the node rule's bodies go under it |
| `face-send-places` | a send place for each face | in P6's 3,944 | a capability today; its off form is the step's precondition, read on this case first |
| `listen-in-background` | a port listened on again behind the open | in P1's `port_refused` and `listen_next` | a capability today |
| `scout-group-socket` | the scout's group socket | in S1's `multicast::leaving_by` | a capability today (row K1 of the scout lane) |
| re-asking windows | the open's lookup asking again (`Windows::again`) | in S1's `Scouting::step` and `begin` | the scout lane's WS-3, a constant of the socket type |
| `accept-cookie` | a stateless acceptor | 0: already off in this case | a capability today |

The host lock (P9, 423 B) is read before it is claimed. Both cases are single-threaded, so a lock
that only the peer case links is a dependency to remove, not a policy.

### 3.1 B1 by body, against zenoh-pico's accept

Read off the explain reports of `docs/design/read-life-by-events.md` 8.4.2 (`a1bca3395f`) by
body **L**, api / peer; the bytes by line are M3's (that note's 8.4.3), asked with these bodies.

What the accept is in zenoh-pico, `src/transport/unicast/accept.c` @ `_z_fut_fn_result_t _zp_unicast_accept_task_fn(`
(757 / 516), one task run when the executor gives it its turn:

| step | zenoh-pico's lines | wz's lines doing it now | wz body |
|---|---|---|---|
| take one connection | `_z_tcp_accept(&listen_socket, &con_socket)` (284); a closed socket ends the task, any other failure waits 1 s | `next_accepted`'s walk of the ports (inlined), `LinkSupervisor::accept_at`: the port's row, its state (`Ask::Port`, `Not`, `Open`), an open still under way or refused, the found-ready filter, the stack's accept into the place, the port asked at every step after an accept that started work | `accept_links`, `accept_at` 401 / 410 |
| refuse past the bound | `_z_transport_peer_unicast_slist_len(ztu->_peers) >= Z_LISTEN_MAX_CONNECTION_NB`, close, wait 1 s | `room_for_taken` (`handshakes_full`, `faces_full`, `place_for`), `refuse_unplaced` (the connection taken into a frame and closed, told why under `link-refusal`), `hold_ports_while_handshaking` | `accept_links`, `refuse_unplaced` 389, `hold_ports_while_handshaking` 130 |
| the handshake | `_z_socket_set_blocking` (83), `_z_unicast_handshake_listen` (610) blocking, then non-blocking again | `take_link` (inlined): the face's slot and the session's lock, the link put in the row's place, `begin_handshake`, the life told `Taken` and armed; the handshake's steps are read by the row's read from then on | `accept_links`; `begin_handshake` 809 / 650 is the dial's too and stays |
| the peer kept | `_z_transport_peer_unicast_add` (931 / 322), `_z_interest_push_declarations_to_peer` (251 / 78) | `take_face` (the link's times, `push_face`), the replay at the handshake's end | `accept_links` |
| a port that fails | none: the listen is made at the open, which fails with it | `listen_again` (ports due again), the session's `port_refused` (the retry's pace, `listen_next`), `Ports::settle` (the ports' `asked` and `again` read again at each change) | `port_refused` 801 / 794, `Ports::settle` 255 / 255 |

Of wz's bodies, the accept's own are `accept_links` 2,419 / 2,038, `port_refused` 801 / 794,
`accept_at` 401 / 410, `refuse_unplaced` 389 / 389, `Ports::settle` 255 / 255,
`hold_ports_while_handshaking` 130 / 130: 4,395 / 4,016. zenoh-pico's for the same steps, the
handshake and the peer's add apart: 1,165 / 924 (the task, `_z_tcp_accept`, `_z_socket_set_blocking`,
`_z_socket_close` 41).

What is over is the same form as the look's (P2) and the session's due (P4): the ports are a state
machine read at every turn (`Ports::settle` reads every row again at each change, `accept_at`
asks each row its state, `ports_to_ask` and `port_due_again` are polled by the session's turn), and
a port's failure after the open has a pacing of its own. In B1 the port is an entry of the session's
table (read-life-by-events.md 8.4.3), armed by the wait that found it readable and by nothing
else; `accept_one` takes one connection off it, refuses it past the bound as zenoh-pico does,
puts it in a row and begins its handshake; a port that fails is judged once, as the open judges
it, where `listen-in-background` is off (the zenoh-pico preset), and its pacing is that policy's.

M3's lines (`e05fe3eebb`, the explain of the same two cases with these bodies, each line given to
the body it was written in) **L**, by step, api / peer; B1's bytes after it **R**:

| step | wz's lines | api | peer | zenoh-pico's | B1 after, api / peer |
|---|---|---:|---:|---|---|
| take one connection | `accept_at` (out of line 401 / 410, inlined into `accept_links` 220 / 228), `next_accepted`, `ask_for`, the port's hold dropped | 766 | 734 | the task's call of `_z_tcp_accept` | 80 to 150 |
| refuse past the bound | `place_for`, `faces_full`, `room_free`, the refusal's branch, `refuse_unplaced` 389, `hold_ports_while_handshaking` 130 | 831 | 688 | the peers counted, the socket closed | 200 to 350 |
| the handshake begun | `take_link`, `drop_taken`, `row_for`, the row's place, the life told `Taken` | 411 | 348 | apart: `_z_unicast_handshake_listen`, blocking | 250 to 350 |
| the peer kept | `take_face`, the face's id, `placed`, the places' table | 292 | 278 | apart: `_z_transport_peer_unicast_add` | 292 / 278, stays |
| a port that fails | `listen_again`, `port_due_again`, `Ports::again`, the refusal's calls, `port_refused` 801 / 794, `Ports::settle` 255 / 255 | 1,206 | 1,195 | none | 0 to 60 |
| the found port's wait | `FoundPorts::pass`, `FoundPorts::row` | 118 | 80 | the task's own turn | 40 to 80 |
| the loop and its hold | `live`, the lock, `now_us`, the loop's own lines | 363 | 288 | the task | 100 to 200 |
| no source line (the frames, the spills) | | 408 | 405 | | 150 to 300 |
| the stack's accept and the link written into the row's place | `accept_at`'s closure: the socket's accept, its `errno` read and its options (`PosixTcpListener::accept` 217), its ends (`learn_ends` 47), the link composed and written (`stream_opening` 71, the buffers 41, `place.link` 179, `InPlace::open` 45, `Taken::written` 28), the rest 53 | 681 | 681 | `_z_tcp_accept` 284, counted in the 1,165 / 924 | 337 to 534 |
| **all** | | 5,076 | 4,697 | 1,165 / 924 | 1,449 to 2,316 / 1,435 to 2,302 |

Taken back: 2,760 to 3,627 / 2,395 to 3,262, before `listen_row` (B5's) is counted. The lines take
the **R** written before them (2,895 to 3,495 / 2,616 to 3,216, the stack's accept apart) down by
the peer kept, which is zenoh-pico's add of a peer and stays. Over half of what goes is the failing
port's pacing (1,206 / 1,195), which the zenoh-pico preset does not have. Of the stack's accept,
the socket's part (217) is already under zenoh-pico's 284: what B1 takes there is the link composed
through four bodies (364) where one write into the row's place does, and the socket's options set
one call each where one row of them does.

**Folded into B1** (2026-12-18, by the coordinator: the accept cell had two designs, and the other's
lane had stopped): `AC-1`, `AC-2` and `AC-4` of `docs/size/steps/accept-one-outcome.md` 5 are
carried by `PF-4`, their bodies with them (`StreamPort::accept_in`, `LinkPort::accept_in`,
`LinkSupervisor::accept_at`, `PosixTcpListener::accept`); `AC-3` stays folded into WW-ROW R4. B1
takes that note's tests (its 7) with them, red first: each `errno` class of an accept answers its
`Taken` (nothing queued, no descriptor, a bad descriptor, a connection reset before its options) and
a `Gone` port's row is free after it; a held port, a port whose open is under way and a port no
wait found ready are not asked, and each is asked once what it waits on is written.

## 4. The estimate

Each new body is estimated at what its zenoh-pico body takes, times the client case's own ratio
(1.0 to 1.3), plus what wz has to keep:

| body | pico, B | wz after, B | what keeps it over |
|---|---:|---:|---|
| B1 `accept_one` | 552 | 600 to 900 | the handshake it runs is counted in the client column (section 1) |
| B2 `read_pass`, with each row's due | 1,734 | 1,400 to 2,700 | the room kept for a link owing a write is added here, as the read lane's note counts it |
| B4 `dial_pass` | 1,132 | 400 to 1,000 | |
| B5 `open` | 679 | 700 to 1,500 | |
| the put over the rows | 0 | 0 to 400 | the walk of the rows the client's put does not need |
| what a new peer is told | 0 | 0 to 350 | |
| the node rule, policy off | 0 | 0 | |
| the host lock | 0 | 0 to 423 | until read |
| B6 and B7, the scout | 4,333 | 3,600 to 5,400 | the window's SCE machine, one machine for both engines: about 330 B measured on the API case's line view (the generated `scouting_sm.rs` 111, `ScoutingCompiled`'s turn 92, the SCE runtime's compiled turn 110 and place 17), about 200 over the `while` zenoh-pico runs for it; that excess goes to SCE as a request |
| other | 84 | 0 to 281 | |
| **the step** | **8,514** | **6,700 to 12,954** | |

0.79 to 1.52 times zenoh-pico, 1.15 at the middle. The low end is under 1.0. At the middle the
excess is the client case's own ratio carried into each new body, and the scout window's SCE
machine (about 200 B over the hand-written loop), which goes to SCE as a request rather than back
into hand-written code (the SCE and thin seam direction).

## 5. The steps, largest first

Each step deletes the old bodies whole and adds only the body that replaces them. Each step is
held to two figures: the client's image does not grow, and the peer's falls by at least the low
end of the step's range. A step that misses its low end is read again before the next one starts.

| step | lands | deletes, whole (old bodies, B) | expected, B | whose rows it is |
|---|---|---|---:|---|
| PF-1 | B2 `read_pass`, each row's due in it | P2's bodies less `row_turn` (157) and less the share of `session_turn` that accepts (PF-4's), and P3's bodies, 1,487 | -9,343 to -10,643, less the room kept for a link owing a write | the `l3-readturn` lane: its steps 0 to 3 together (`docs/size/steps/l3-one-session-body.md`), each step landed when it reads 0 or less on the four images; counted there, not here |
| PF-2 | B5 `open` | P5's bodies, 8,759 | -7,250 to -8,050 | this lane, first: the peer twin on `OnUse` storage (`docs/size/steps/heap-native.md` 10.2 and 11.1), then the second assemble |
| PF-3 | B6 and B7, the scout | S1 and S2, 11,593 | -6,200 to -8,000 | taken by the C step of the `ws-text-scout` lane: the scout's bodies whole, `interfaces_in`, `each_interface`, `PosixUdpSocket::bind`, `multicast::leaving_by` and `StringArrayState::copied` among them; `parse_multicast_locator` is that lane's A step. Counted there, not here |
| PF-4 | B1 `accept_one` | P1's bodies less the handshake, 4,443, and the share of `session_turn` that accepts | -3,543 to -3,843, and that share as its first reading finds it | this lane |
| PF-5 | the put over the rows | P6's bodies, 3,944 | -3,550 to -3,950 | this lane, after `face-send-places` is read off in this case |
| PF-6 | B4 `dial_pass` | P4's bodies, 2,571 | -1,550 to -2,150 | this lane (`peer-one-form` O2) |
| PF-7 | the node rule under `link-admission` | P8's bodies, 1,231 | -1,231 | this lane |
| PF-8 | the lock, what a new peer is told, other | 1,054 | 0 to -1,054 | read first |

This lane's steps (PF-2 and PF-4 to PF-8): -17,124 to -20,278. The other lanes' steps (PF-1 and
PF-3): -15,543 to -18,643 before PF-1's room, counted in those lanes' rows. Together -32,667 to
-38,921 of the 45,793, which leaves 6,872 to 13,126 and PF-1's room. That is section 4's range
within the rounding of the step ranges.

Each step ends when the old bodies it names are gone from the case's symbol list: each one at 0.

There is no lease pass of its own: each row's due is read within PF-1's one read, so the lease's
bodies are PF-1's and not this lane's. Steps PF-1 and PF-3 are other lanes' rows. This note gives them their target in this case and
names the bodies they delete. It does not count their bytes a second time, and neither lane's
note counts this lane's steps.

## 6. PF-2: one body, the storage a policy

The ruling (c9, 2026-12-17) is neither of the two ways first put to it. Dropping the at-open form
of `listen` and `group` would lose the peer that listens with no heap, which the rulings of
2026-12-01 (no std, no heap) and 2026-11-27 (the host-peer profiles stay at-open) keep. Measuring
only the on-use twin would delete no body. So the face table, its open and its assemble keep one
body, the on-use one, and the region becomes a storage policy given to that body: a pool of fixed
blocks cut at the open from the static region or the caller's memory. A take the on-use body makes
is answered by the pool in place of the heap. A pool with no block left is refused as the region's
lend is refused today. This carries on the 2026-10-21 decision of one path with a storage policy
(the owner's ruling on the storage policies). No document of that name is on main at
`0e010a5642`, so this note cites the ruling and not a file.

**The one place the allocator is chosen.** The on-use tables take every block through one pair of
functions, `wz_heap::take_block` and `give_block`. The session core re-exports them in
`wz_session_core::on_use`, for a column's rows, a key, and a place a session takes for itself.
`wz_heap::GlobalHeap` is already the runtime services' `wz_runtime_core::Allocator` over that
pair. The policy becomes the allocator the on-use storage is given:

- `OnUse`'s tables take their blocks from an allocator handle. The heap's handle is
  `GlobalHeap`. It has no size, so a heap build's tables and code are what they are today: 0 B
  in the default build.
- The pool's handle names the store of the pico ABI's process pools
  (`crates/wz-capi-pico/src/process_pool.rs`), reserved once and counted by kind.
- One cfg in `crates/wz-capi-coop/build.rs` names the handle, the pool's in place of
  `wz_face_spans`.
- The `wz_on_use` and `not(wz_on_use)` arms leave the table code. What is left of the
  difference is the handle's type.

**The pool.** It is cut at the open from the plan's counts, the same counts the region lays out
today: each table's column as one block of its count's rows, and each face's set as the blocks
its tables take at the face's attach. Its bytes are the region's bytes, so the RAM does not grow.
Two rules keep it exact:

- In the pool's form a table of pages (`PagedRows`) takes its count's rows at its first row,
  as a `FirstUse` column does, so no page pattern rounds a table past its count.
- A given-back block goes back to its class, so a face that goes frees its set's blocks for the
  next face, as the region's pools do today.

**The census of the blocks.** A session of the on-use policy in the simulated world, filled
key by key and subscriber by subscriber to its counts
(`tests::on_use::print_the_blocks_of_each_layout_a_session_on_use_takes`, the default features
with `tables-on-use`), takes 32 layouts at its open, each of one size. Four takes have no class
a plan can state yet:

- each key is a block of its own sized by its text (31 to 33 B here), until one key space holds
  them;
- the tables of pages grow a page at a time (64 to 4,096 B for the keys, 432 to 3,456 B for the
  subscribers), until a table in the pool's form takes its count's rows at its first row;
- each declaration takes a copy of its key's text and gives it back inside the same call;
- each subscriber's sink is a block of the program's, outside the pool.

The two blocks of 131,070 B are the simulated world's datagram end, not the session's: its
transmit region of `SESSION_TX_SLOTS` (2) slots of `DEFAULT_LINK_MTU` (65,535)
(`crates/wz-capi-coop/src/tests/sim.rs` @ `tx: TxRegion::heap(SESSION_TX_SLOTS, DEFAULT_LINK_MTU),`).
They are outside the area. The session's own link buffers are a read buffer of its batch and a
write buffer of the smaller of the batch and the link's MTU. zenoh-pico's transport holds the
same two buffers (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
`size_t zbuf_size = param->_batch_size;`, line 49, and `size_t wbuf_size = mtu;`, line 48),
so this is the same contract and also outside the area.

**The steps.** The four images (`pico-client-coop-nostd`, `pico-client-coop-nostd-on-use`,
`pico-peer-coop`, `pico-api-coop-nostd`) are judged at each step.

| step | what lands | bodies that go to 0 | estimate, B |
|---|---|---|---:|
| (1) | the process pools (`process_pool.rs`) as the on-use tables' store and the allocator handle on them, the heap's handle in every image | none | 0 to +200 in every image (the handle is the heap's, its type has no size; the inlining of the generic tables may move) |
| (2) | the peer's at-open form moved to the pool; the at-open listening bodies deleted | the list below | `pico-peer-coop` -1,500 to -4,500, `pico-api-coop-nostd` -1,000 to -5,000, the clients 0 |
| (3) | the client's at-open form moved to the same pool; the region's code arm at 0 | `open::region::lend_session` whole (1,308 in the client), `StateRegion::place`, `RegistryRegion::bind`, the region's `SetSource` | `pico-client-coop-nostd` -1,300 to +3,300, read first |

Step (2) lands only when it is at 0 or below net of step (1)'s growth, so (1) and (2) may land as
one item.

The range of step (3) is wide because the on-use client has read larger than its at-open twin:
+3,702 at its first reading and +4,600 at `9026cc8cb8` (`scripts/lib/capability_cost_gate.py`,
the two cases' notes). Part of that is the heap's entry and the bodies that take each table at
its first row, and the pool form keeps the latter. Step (3) is read on its own and lands only at 0
or below. Where it does not, its residue is named as the on-use bodies that are larger than the
region's placement.

**The bodies step (2) deletes**, read at `0e010a5642`:

- `open::region::lend_session`'s parts for faces beside the dial role's: its sets and
  `write_face_table`;
- `SetSource::reserved`, `build`, `places_at`, `span_start`, `pool_counts` and `peered`, and
  `SetSource`'s span fields;
- `Registry::reserved`, `face_places` and `peer_looks`, and the span form of `remove_face`;
- `described::set_peer_bytes` and `ROW_LINES`;
- the plan's `lay_face_rows`, `lay_port_rows`, `lay_group_rows`, `group_rx_from` and
  `group_rows`, and the hold rows;
- the direct faces' `FaceSlots` and `UnmadeFaceSlots` over `LentOnceRows`, `with_dial_row`,
  `DIRECT_FACE_BYTES` and `make_every_face`;
- the `Lent` forms of `FaceTable::take` and `release`, `RawRows`' lent ids (`bind_place`,
  `detach`) and `ChainSlots::take`;
- the leaked planes that only this form reads (`decl_watch::leaked`, `query::leaked_plane`,
  `leaked_holds`).

The cfg sites that go: `wz_face_spans` 82 in 15 files, and `not(wz_on_use)` with `listen` or
`group` 33.

Measured in section 1's libraries:

- the bodies of the list: 4,523 B in 10 bodies of `pico-peer-coop` (P5's 8,759 in all), and
  5,885 B in 11 bodies of `pico-api-coop-nostd`;
- the pool and the on-use open's bodies are not measured yet. Step (1)'s reading is their first.

**The completion proof (read 2026-12-18 at `40e52bfc`).** The list above was read at
`0e010a5642`; at `40e52bfc` most of its functions are `const` (the plan's `lay_*`), inlined into
`Session::assemble`, or gone, so a body's name alone no longer finds its bytes. The bytes step (2)
deletes are read here from the line table of the explain report, by the source function every byte
of a body lies in, api / client / peer:

| what goes in step (2) | how it links | api | client | peer |
|---|---|---:|---:|---:|
| `SetSource::build` | its own body | 280 | 60 | 280 |
| `RawRows::bind_place`, `detach` | their own bodies | 445 | 0 | 445 |
| `ChainSlots::take`, `lent_at`, `release` | their own bodies | 542 | 0 | 542 |
| the lent ids of `RawRows` (`row_pool.rs` @ `get_lent_id`, `remove_lent_id`, `take_lent_id`, `bind_lent_id`, `find_lent_id`) | inlined into the declarations' readers and their own bodies | 983 | 0 | 682 |
| the peer's part of `open/region.rs` @ `lend_session` | inlined into `Session::assemble` and its closure; the client's 857 B stay for step (3) | 734 | 0 | 529 |
| `arena.rs` @ `sets_of` | inlined into `Session::assemble` | 122 | 0 | 116 |
| **step (2), whole** | | **3,106** | **0** | **2,594** |

The client column is 0 by construction: its form is the region's until step (3). `SetSource::build`'s
60 B there are step (3)'s. `peer_tables::lend_peer_pools` (233 B in api and peer) is also the lent
form's, but OI-Z2 (`docs/size/steps/open-close-one-image.md`) names it and this step does not.

What the on-use form adds in its place is the experiment's to read, not an estimate's. The experiment is
the peer case built in the on-use form, `pico-peer-coop`'s features with `tables-on-use`, measured
against `pico-peer-coop` by the coordinating session. It reads the single body in the heap's form. The
pool adds its take and give-back (`process_pool::take` and `give_back`, linked in every pico image)
and the kinds its plan holds for the tables:

| | api | peer |
|---|---:|---:|
| the at-open bodies deleted (above) | -3,106 | -2,594 |
| the on-use bodies the form adds (the experiment) | to be read | to be read |
| the pool's code and its lay at the open (step (1)'s rest), **R** | 400 to 900 | 400 to 900 |
| **the step** | the sum | the sum |

The low end of this row's estimate (1,500 B in the peer) holds only where the on-use bodies and the
lay add less than about 1,100 B in the peer. The on-use client's reading (+3,702 over its D12 twin,
section 6 above) says they may not: then step (2) is read body by body before it lands, as section 5
holds every step.

With the lay at 400 to 900, the step reads at most 0 where the on-use bodies add at most 1,694 to
2,194 B in the peer and 2,206 to 2,706 B in the api: the experiment (`pico-peer-coop-on-use`
against `pico-peer-coop`, asked of the coordinating session) decides, and no code of step (1)
lands before it reads. Step (1)'s code, in the order it is written once it does:

1. a pico ABI form of the pool: the on-use tables taking their blocks from the process pools
   (`process_pool.rs`) and the heap off, as a size case of its own beside `pico-peer-coop-on-use`;
2. the keys of the on-use form on the session's key arena where the pool is the store (the table
   below);
3. a table of pages taking its count's rows at its first row where the pool is the store;
4. the process pools' plan (`process_pool::Plan`) holding a kind for each class the tables take.

**RAM.** The pool's bytes are the process pools' plan bytes (`Plan::bytes`) of the kinds the open
states, and the classes are cut
from the counts the region lays out today, so the RAM does not grow where every take has a class.
Four takes of the census have none yet (the keys by text, the tables of pages, a declaration's copy
of its key, a subscriber's sink). Until they do, the pool form's RAM is not proven equal to the
region's; it is read with the experiment's pool form, not claimed.

**The four takes in the pool's form**, each given the store the region gives it today, so the RAM
is the region's take by take (read in the code at `87d90d9c4e`):

| take | what it asks on use | its store in the pool's form | RAM against the region |
|---|---|---|---|
| a key, by its text | `on_use::key_layout`: a `KeyHead` and the text, one block of its own, counted against the `KeyBudget` as the key arena's block (`key_arena::block_bytes`) | the session's key arena (`key_arena`), laid as one block of `KEY_ARENA_BYTES` in the pool: the keys of the pool's form are the arena's keys, which the region's form keeps already | the same: one span of the same bytes, the same budget, the same refusal |
| a table of pages (`PagedRows`) | a page as a row first reaches it, the list of pages with the first | its count's rows at its first row, as a `FirstUse` column takes them: one class of one block per table | the same: the region lays the count's rows |
| a declaration's copy of its key | a key's block, given back inside the same call | the key arena, as a key | the same: the arena holds it for the call |
| a subscriber's sink | a block of the program's in the simulated world's census | the program's in that world; in the pico ABI it is to be read in the pool's build before anything is claimed | to be read |

So the classes the open lays are the columns' (one class each, its blocks the sessions or faces
that hold one), the tables of pages' (one block each), and the arena's one block. The pool's code
is the table of chunks' classes (`ChunkTable`'s `class_for_aligned`, `take_place`,
`give_place`, `id_of`, `class_of`), of which `give_place` and the free lists are linked in
the peer already (`wz_heap::chunks::give_place` 220, `ChunkPool` 335), and the lay: the kinds
read off the plan's counts once, in the process pools' one region (`Reserved::region`).

**The store of step (1).** The store is the pico ABI's process pools
(`crates/wz-capi-pico/src/process_pool.rs`): one region reserved at the first object or through
the doors, a pool for each kind, its counts and refusals reported, released when empty. No second
pool of fixed blocks is kept beside it. What is left of step (1): the on-use tables' kinds in the
process pools' plan, and their takes through `process_pool::take`.

**The tests.** None moves to another storage: the region's tests become the pool's, run in the
same builds.

- The region tests of `wz-capi-coop` are rewritten over the pool, each of them read again
  against the bytes it asserted: `tests/arena.rs`'s tests of `listen`, `udp-listen` and
  `group`; `engine/registry.rs` `mod tests` and `test_faces`; `registry/placed.rs`'s
  `a_head_whose_faces_come_and_go_keeps_no_place_of_a_face`; `engine/direct.rs`
  `keep_final_tests`; and `engine/replay.rs`'s three group-and-link tests.
- `wz-capi-c` (768 tests in 114 files), `wz-zenoh`'s cooperative engine (60 in 16) and
  `wz-tls-mbedtls` (44 in 9 targets) keep their storage, the plan's at the open, now as the pool.
  Each of them is in the lane of step (2).
- New, in step (1):
  - a pool refuses past its classes as the region refuses;
  - a block given back is taken again by the next face;
  - the heap's handle has no size;
  - a pool's bytes equal the plan's region bytes for the same config.
