# The links job of the three images, body by body: a map of its work and its owners

Status: reading, 2026-12-18, lane `unit-receive`. Nothing was built, run or measured by this lane.
Every figure is read from the explain report of main `40e52bfc` that the coordinating session ran
for `pico-api-coop-nostd`, `pico-client-coop-nostd` and `pico-peer-coop` (`size_ledger_gate.py
--explain --lines '.'`, zenoh-pico pin `6a881c21dad1`), bytes given as api / client / peer. Every
estimate is marked as one. The register and the lanes' branches are read at origin/main
`3c696f0ff3`.

The job `links` (`deploy/size_ledger.json` `jobs`: "the links: unicast sockets and the link
layer"), as the ledger reads it: wz 19,010 / 14,054 / 17,175 B against zenoh-pico 5,703 / 5,522 /
5,522 B, over by 13,307 / 8,532 / 11,653.

## 1. Method

- **A byte's job** is the ledger's: the first row of `jobs.wz` (`jobs.pico`) whose `owner` matches
  the byte's owner label in the line table and whose `name`, when stated, matches its body's name.
  For wz the job's rows are `wz_runtime_coop` and `wz_runtime_posix` less the modules earlier rows
  give to `tasks`, `unicast` and `system`, with the link records and the tx ring of
  `wz_session_core`; for zenoh-pico, `src/link/`, `link/transport` and `system/unix/network`.
  This reading places 18,615 / 13,770 / 16,883 B of wz (the ledger 19,010 / 14,054 / 17,175): a
  byte of no source line is placed here by its body's module, which the ledger reads off the symbol,
  and about 2% falls elsewhere. zenoh-pico's side is exact.
- **A work** is what a body does, read from its name and, where the name does not say, from the
  source function holding most of its job bytes. A body is counted under one work.
- **zenoh-pico's same work in another job** is named by body, whole bytes, in the last column; it is
  an indication, not a bound: those bodies also do their own job's work.
- **An owner** is a step of `deploy/size-steps/register/` not in `landed.toml` whose `deletes`
  names the body ("named"), or whose design takes the work with no body named ("by design"). A lane
  is alive when its branch moved in the last day.

## 2. The works

wz and zenoh-pico are the job's bytes, with the number of bodies; "over" is wz minus zenoh-pico.
The largest bodies are given with the peer image's bytes (the api's where the peer has none).

| work | wz | zenoh-pico | wz over | wz bodies (largest, B) | zenoh-pico bodies (largest, B) | zenoh-pico's same work in another job (whole, B) |
|---|---:|---:|---:|---|---|---|
| OPEN a link opened: the dial, the connect, the socket, the link written in its row | 7,050 / 6,403 / 6,868 (24) | 2,767 / 2,767 / 2,767 (24) | 4,283 / 3,636 / 4,101 | `IpLinks::begin_initiator_for` 2,210, `LinkPlace::link` 1,041, `dial::begin` 863 | `_z_udp_unicast_open` 590, `_z_tcp_open` 349, `_z_new_link_udp_unicast` 301 | `_z_open_connect_locator` 1,385 / 1,353 / 1,353 (session), `_z_new_transport` 845 / 618 / 853 (unicast) |
| TX a link's send: the ring, its room, the write of what is owed | 4,141 / 3,446 / 3,460 (31) | 381 / 381 / 381 (10) | 3,760 / 3,065 / 3,079 | `StreamFlow::wait_for_room_lent` 600, `StreamFlow::hand_over` 525, `StreamFlow::write_owed` 462 | `_z_link_send_wbuf` 230, `_z_f_link_write_udp_unicast` 52, `_z_f_link_write_tcp` 27 | `_z_transport_tx_send_n_msg` 1,328 / 1,272 / 1,272, `_z_send_n_batch` 514 / 260 / 260, `_z_link_send_t_msg` 247 (unicast; they hold the batch's encoding too) |
| RX a link's receive: the read, the stream's framing, the datagram | 3,457 / 2,527 / 3,499 (11) | 516 / 513 / 513 (15) | 2,941 / 2,014 / 2,986 | `StreamFlow::receive` 2,319, `LinkRx::serve` 384, `PosixUdpSocket::receive` 291 | `_z_udp_unicast_read_exact` 146, `_z_tcp_read_exact` 117, `_z_udp_unicast_read` 54 | `_z_unicast_client_read` 264, `_zp_unicast_read` 226 (tasks), `_z_link_recv_t_msg` 246, `_z_unicast_update_rx_buffer` 136 (unicast) |
| CLOSE a link closed: the stream drained and ended, its faults | 1,014 / 940 / 886 (13) | 331 / 331 / 331 (13) | 683 / 609 / 555 | `StreamFlow::close_turn` 471, `StreamFlow::close` 141, `StreamFlow::end` 79 | `_z_link_free` 47, `_z_link_clear` 44, `_z_socket_close` 41 | `_z_unicast_send_close` 65, `_z_unicast_transport_close` 11 (unicast) |
| WAIT the wait on the sockets | 785 / 454 / 621 (13) | 340 / 340 / 340 (1) | 445 / 114 / 281 | `net::poll_on` 371, `Session::row_turn` 73, `IdleWait::wait` 68 | `_z_socket_wait_readable` 340 | - |
| GROUP a group's and a scout's sockets | 815 / 0 / 210 (17) | 0 / 0 / 0 (0) | 815 / 0 / 210 | `scout_port::open` 84, `scout_port::send` 58, `multicast::leaving_by` 34 | - | in the multicast and scouting jobs |
| LISTEN a port listened on, a connection accepted | 1,353 / 0 / 1,339 (5) | 1,368 / 1,190 / 1,190 (7) | -15 / -1,190 / 149 | `TransportState::listen_row` 637, `InPlace::open` 614, `SessionState::port_refused` 34 | `_z_tcp_listen` 447, `_z_listen_link` 287, `_z_tcp_accept` 284 | `_zp_unicast_accept_task_fn` 757 / 0 / 516 (tasks, unicast) |
| total | 18,615 / 13,770 / 16,883 | 5,703 / 5,522 / 5,522 | 12,912 / 8,248 / 11,361 | | | |

`RingLend::lend`, the batch's record reserved in its link's ring, is the TX work's but the unicast
job's by its module (`wz_session_core::transport_tx::ring_lend`): 682 / 663 / 667 B whole, not in
the figures above.

The client image listens on no port: its LISTEN is 0 where zenoh-pico's client holds 1,190 B.

## 3. The owners

| work | wz over | rows (owner: ids, status) | named in `deletes` (B) | lane alive | state |
|---|---:|---|---:|---|---|
| OPEN | 4,283 / 3,636 / 4,101 | `readturn`: OL-8b (`Session::place_link_session`) | 123 / 164 / 126 of 7,050 / 6,403 / 6,868 | - | **none** |
| TX | 3,760 / 3,065 / 3,079 | `sized-gap2-1211`: ltx-S5r (`docs/design/link-tx-ring.md`, no `deletes`) | 0 | no: ltx-S5r has no branch, its owner stopped | **none in effect** |
| RX | 2,941 / 2,014 / 2,986 | `link-slots`: WW-ROW (`LinkRx`; `StreamFlow::receive` by design, `docs/size/steps/ww-u-row.md` section 4, WW-U folded into it) | 472 / 484 / 484 of 3,457 / 2,527 / 3,499 | yes: `ww-row-ac3` 2026-12-18 10:16 | owned (by design) |
| CLOSE | 683 / 609 / 555 | - | 0 | - | **none** |
| WAIT | 445 / 114 / 281 | `pp-wait`: WP-7 (`net::poll_on`); `readturn`: OL-8b; `l3-readturn-1215`: WP-1, l3-W1; `link-slots`: WW-E (the turns' few bytes here) | 420 / 6 / 402 of 785 / 454 / 621 | yes: `d5-engine-1218` 2026-12-18 11:44 | owned |
| GROUP | 815 / 0 / 210 | `group-one`: G0-o, G0-f; `unowned`: WW-S (`scout_port::open`, `drain`, `ScoutMembers::open_asker`) | 639 / 0 / 146 of 815 / 0 / 210 | yes: `g0o-w2` 2026-12-18 12:56 | owned, rest `unowned` |
| LISTEN | -15 / -1,190 / 149 | `session-open-1215`: WP-2 (`TransportState::listen_row`, `LinkPlan::port_refused`); `sz-get`: AC-2 (`LinkSupervisor::accept_at`) | 683 / 0 / 669 of 1,353 / 0 / 1,339 | WP-2: no (`session-open-1215` last 2026-12-16 08:20) | under on api and client, owned |

No open row names a body of OPEN, TX or CLOSE: `StreamFlow`, `dial`, `ip_stack`, `ip_link`,
`udp_link`, `LinkBody`, `TxRegion`, `tx_ring` and `wz_runtime_posix` appear in no `deletes`. The
landed steps that wrote this job's present shape are WW-L (one link flow, `StreamFlow`), WW-ROW-R3b
(the link written in its row's place, `LinkPlace::link`) and WW-ROW-R4 (the send half under the
row's lock).

## 4. The three largest works no step names

Each is read from the line table: the bytes of a source function inside every body of the work,
api / client / peer (one figure where the three agree). The causes are hypotheses read from the
table and the source at `40e52bfc`; nothing was measured.

### 4.1 OPEN, over by 4,283 / 3,636 / 4,101

| source function (file @ function) | B | bodies |
|---|---:|---|
| `wz-runtime-coop/src/ip_stack.rs` @ `made_now` | 389 / 358 / 392 | 1: `IpLinks::begin_initiator_for` |
| `wz-runtime-posix/src/net.rs` @ `bind_on_interface` | 404 / 359 / 391 | 2: inlined in `begin_initiator_for`; its own body in the client |
| `wz-runtime-coop/src/stream_link.rs` @ `kind_in` | 351 / 298 / 351 | 1: `LinkPlace::link` |
| `wz-runtime-coop/src/udp_link.rs` @ `dial_socket` | 280 / 218 / 287 | 1: `begin_initiator_for` |
| `wz-runtime-coop/src/dial.rs` @ `begin` | 283 | 1: `dial::begin` |
| `wz-runtime-posix/src/stream.rs` @ `connect_within` | 268 | 1: `PosixTcpSocket::connect_within` |
| `wz-runtime-coop/src/ip_stack.rs` @ `link` | 238 / 211 / 238 | 1: `LinkPlace::link` |
| `wz-runtime-coop/src/ip_link.rs` @ `open_link` | 227 / 209 / 239 | 1: `LinkPlace::link` |
| `wz-runtime-posix/src/net.rs` @ `open` | 318 / 227 / 227 | 1: `PosixUdpSocket::open` |
| `wz-runtime-coop/src/dial.rs` @ `dial_step` | 226 | 1: `dial::dial_step` |
| `wz-runtime-posix/src/stream.rs` @ `connect_started_with` | 211 / 206 / 206 | 1: `connect_within` |
| `wz-runtime-posix/src/resolve.rs` @ `terminated` | 184 | 1: `dial::begin` |

What the table says:

- **A dial crosses four bodies.** `dial::begin` walks a host's addresses and reads a name
  (`resolve.rs`); `begin_initiator_for` claims the link's buffers and picks the protocol;
  `made_now` makes the socket (`dial_socket` and `bind_on_interface` for a datagram link,
  `connect_within` for a stream); `LinkPlace::link` writes the made link into its row
  (`kind_in`, `open_link`, `ip_stack.rs` @ `link`). zenoh-pico's open is one chain of small
  calls, `_z_open_link` 287 to `_z_new_link_tcp` 291 to `_z_tcp_open` 349, its connect blocking.
- **The connect is written twice.** The connect a dial waits for in its call (`connect_within`)
  inlines the connect begun (`connect_started_with`, 206 B), which the in-flight dial
  (`dial::dial_step`) begins and polls as well.
- **The datagram bind has two copies in the client** (inlined, and its own body of 478 B).

zenoh-pico's shape: one blocking open a protocol and one function a layer it crosses; the endpoint's
configuration is read in `_z_new_link_*` and the interface walk in
`_z_udp_unicast_interface_iterator_*`. Its walk over a session's locators
(`_z_open_connect_locator`, in the session job) is the work `dial::begin` and `dial_step` do here.

Hypothesis (estimate): the link written into its row as its socket is made (`made_now` handing the
socket to the row's place, not a made link to `LinkPlace::link`), and one connect (the begun one,
waited for by the dial that waits), take back about 600 to 1,000 B per image. The in-flight dial and
the interface bind are work zenoh-pico's preset does not do.

### 4.2 TX, over by 3,760 / 3,065 / 3,079

| source function (file @ function) | B | bodies |
|---|---:|---|
| `wz-runtime-coop/src/stream_link.rs` @ `room_for` | 233 / 147 / 129 | 2: `StreamFlow::room_for`, `wait_for_room_lent` |
| `wz-runtime-coop/src/stream_link.rs` @ `room_now` | 187 / 140 / 136 | 2: `StreamFlow::room_for`, `wait_for_room_lent` |
| `wz-runtime-coop/src/stream_link.rs` @ `FirstError::held` | 197 / 165 / 165 | 7: `hand_over`, `fact_write_owed_now`, `wait_for_room_lent` ... |
| `wz-runtime-posix/src/net.rs` @ `poll_writable` | 176 | 1: `net::poll_writable` |
| `wz-runtime-coop/src/stream_link.rs` @ `write_owed` | 172 / 171 / 171 | 1: `StreamFlow::write_owed` |
| `wz-runtime-posix/src/stream.rs` @ `write` | 144 | 2: `StreamSocket::write`, inlined in `write_owed` |
| `wz-runtime-coop/src/stream_link.rs` @ `hand_over` | 132 / 139 / 139 | 1 |
| `wz-session-core/src/tx_ring/book.rs` @ `leave` | 108 | 4: `hand_over`, `write_owed`, `TxRegion::discard` ... |
| `wz-runtime-coop/src/erased_socket.rs` @ `cause` | 80 | 2: `fact_write_owed_now`, `end_for_failed_write` |
| `wz-session-core/src/tx_ring/book.rs` @ `reserved` | 77 / 72 / 72 | 3 |
| `wz-runtime-coop/src/stream_link/datagram.rs` @ `send_datagram` | 74 / 73 / 73 | 1: `tx_slot_send` |

What the table says:

- **The room is asked in two bodies, each with the whole question.** `room_now` and `room_for`
  are inlined into both `StreamFlow::room_for` and `wait_for_room_lent`: 420 / 287 / 265 B, of
  which one copy is the second.
- **A kept failure is read wherever the ring is held.** `FirstError::held` is inlined into seven
  bodies.
- **The send is a ring, not a write.** A frame is reserved in the ring (`TxRegion::lend`,
  `RingLend::lend` in the unicast job), handed over (`hand_over`) and written as far as the stream
  takes it now (`write_owed`, `poll_writable`); zenoh-pico writes its one buffer whole, blocking
  (`_z_link_send_wbuf` 230).

Hypothesis (estimate): the room asked by one body (`wait_for_room_lent` a caller of `room_for`,
not a second copy of it) and the kept failure read once a hold of the ring take back about 300 to
600 B per image. The ring is the non-blocking send's work and stays. ltx-S5r's design
(`link-tx-ring.md`) names `RingLend`'s contract; with its owner stopped, the work has no lane.

### 4.3 CLOSE, over by 683 / 609 / 555

| source function (file @ function) | B | bodies |
|---|---:|---|
| `wz-runtime-coop/src/stream_link.rs` @ `close_turn` | 202 | 1: `StreamFlow::close_turn` |
| (no source line) | 91 | 3: `close_turn`, `close`, `end` |
| `wz-runtime-coop/src/stream_link.rs` @ `FirstError::set` | 47 | 1 |
| `wz-runtime-coop/src/stream_link.rs` @ `close` | 41 / 65 / 42 | 1: `StreamFlow::close` |
| `wz-runtime-coop/src/stream_link.rs` @ `read_to_peer_end` | 38 | 1: `close_turn` |
| `wz-runtime-posix/src/stream.rs` @ `wait_writable`, `try_read`, `shutdown` | 89 / 95 / 89 | 2: `close`, `close_turn` |

What the table says: the close is work, not form. `close_turn` writes what the ring owes without
waiting, ends the stream's sending half behind it, lingers until the peer has it all and reads to
the peer's end, as upstream zenoh's link bounds the drain of each batch
(`io/zenoh-transport/src/unicast/universal/link.rs` @ `keep_alive_tracker.timeout(),`, cited by
`crates/wz-runtime-coop/src/stream_link.rs` @ `pub(crate) fn close_turn(`). zenoh-pico closes the
socket (`_z_tcp_close` 41, `_z_socket_close` 41). A preset that does as zenoh-pico does would leave the drain off; inside
the body, no structure takes back more than its copies (estimate under 100 B).

## 5. What the map does not say

- A work's "over" is not a target. Where zenoh-pico does the work in another job, its bytes are
  named, not subtracted.
- The works are read by name; a body doing two works is counted in the one its name says.
- The four-image verdict of any hypothesis above, and the RAM of the ring, are not read.
