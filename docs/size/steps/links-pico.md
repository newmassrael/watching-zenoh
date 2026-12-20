# The link as zenoh-pico's: each call of a link ends in the call

Status: 2026-12-20, lane `one-owner-1218`, structural replacement `LNK`. Step 1 is built
(`links-send-1220`); the rest is design.

Cell: the job `links` of `deploy/size_ledger.json`. The line tables are the explain reports of main
`88695c4b12` for `pico-client-coop-nostd` (nostd) and `pico-api-coop-nostd` (api), zenoh-pico pin
`6a881c21dad1`. At main `edc8512338` the nostd image reads 13,223 B of wz against 5,522 B. A pair is
nostd / api. Every target is an estimate. A figure called measured comes from a size receipt.

## 1. What zenoh-pico does, function by function

A link is a socket and a table of functions. It owes nothing after a call: the open returns with
the connection made, the send returns with every byte written, the close returns with the socket
let go of. No function below keeps a state for a later call.

| function (`src/link`) | B | what it does |
|---|---:|---|
| `_z_open_link`, `_z_listen_link` (`link.c`) | 287, 287 | the endpoint read, the protocol chosen, the link made, `_open_f` or `_listen_f` called, the link cleared on a refusal |
| `_z_link_send_wbuf` (`link.c`) | 230 | each slice written in a loop until it is whole; a failed or short write is the send's failure |
| `_z_link_recv_zbuf`, `_recv_exact_zbuf`, `_socket_recv_zbuf` (`link.c`) | 25, 22, 27 | one read into the transport's buffer, its write end moved |
| `_z_link_clear`, `_z_link_free`, `_z_link_get_socket` (`link.c`) | 44, 47, 19 | close, free, endpoint cleared |
| `_z_new_link_tcp`, `_z_new_peer_tcp`, `_z_endpoint_tcp_valid` (`unicast/tcp.c`) | 291, 80, 49 | the table filled, the address resolved |
| `_z_f_link_open_tcp`, `listen`, `write`, `write_all`, `read`, `read_exact`, `read_socket`, `close`, `free`, `mtu` | 67, 19, 27, 11, 11, 27, 5, 12, 12, 6 | one call each |
| `_z_new_link_udp_unicast`, `_z_endpoint_udp_unicast_valid` (`unicast/udp.c`) | 301, 49 | as for TCP |
| `_z_f_link_open_udp_unicast`, `listen`, `write`, `write_all`, `read`, `read_exact`, `read_socket`, `close`, `free`, `mtu` | 93, 67, 52, 18, 11, 27, 5, 12, 12, 6 | one call each; the open and the listen read the timeout of the endpoint's config |
| `_z_tcp_endpoint_init`, `_clear` (`transport/tcp/tcp_posix.c`) | 71, 33 | `getaddrinfo`, `freeaddrinfo` |
| `_z_tcp_open` | 349 | per address of the answer: `socket`, `SO_RCVTIMEO`, `SO_KEEPALIVE`, `TCP_NODELAY`, `SO_LINGER`, a blocking `connect`; the next address on a refusal |
| `_z_tcp_listen`, `_z_tcp_accept` | 447, 284 | bind and listen; accept and the four options |
| `_z_tcp_close`, `_read`, `_read_exact`, `_write` | 41, 30, 117, 10 | `shutdown` both ways and `close`; `recv`; `recv` until whole; `send` |
| `_z_udp_unicast_endpoint_init`, `_clear` (`transport/udp/udp_posix.c`) | 71, 8 | as for TCP |
| `_z_udp_unicast_open` | 590 | `socket`, `SO_RCVTIMEO`, the interface's address found (`getifaddrs`), `bind`, `IP_MULTICAST_IF` |
| the interface walk: `next`, `init`, `clear`, `deref` | 216, 86, 26, 14 | the interfaces one by one |
| `_z_udp_unicast_listen`, `_close`, `_read`, `_read_exact`, `_write` | 6, 29, 54, 146, 15 | one system call, or a loop of it |
| `_z_open_socket`, `_z_socket_set_blocking`, `_z_socket_wait_readable`, `_z_socket_close` | 103, 83, 340, 41 | the last but one is the read task's `select` over its peers |
| the raw Ethernet stubs | 54 | refusals |

`link/endpoint.c`, `transport/{tcp,udp}/address.c` and `transport/common/{address,endpoints}.c` are in
other jobs of the ledger, or in no image of this comparison but the api's (the ends written as text,
read from the kernel when a program asks for them). `src/link/multicast/udp.c` and its socket file are
the group's job. The walk over a session's locators, `_z_open_connect_locator` (1,353 / 1,385), is in
zenoh-pico's session job; wz's (`dial::begin`, `dial::dial_step`, `dial::held`, 1,245) is in `links`.

| work | zenoh-pico | wz | over |
|---|---:|---:|---:|
| open, the link made | 2,800 / 2,800 | 5,348 / 7,246 | 2,548 / 4,446 |
| listen, accept | 1,110 / 1,288 | 0 / in the rows above and below | |
| send | 375 / 375 | 3,880 / 4,600 | 3,505 / 4,225 |
| close, free | 317 / 317 | 694 / 580 | 377 / 263 |
| receive | 847 / 850 | 2,329 / 3,179 | 1,482 / 2,329 |
| wait, glue of the engine, the group's sockets, stubs | 73 / 73 | 987 / 2,827 | |
| the job | 5,522 / 5,703 | 13,238 / 18,432 | 7,716 / 12,729 |

## 2. The cause

A wz link may owe something after a call, so every side of it carries a state for the next call:

- **The send.** A stream that takes part of a frame leaves the rest owed. The ring keeps whose
  record it is and what is left of it; the next step, the read, the flush, the batch door and the
  close each ask and write it; the face keeps two counts of it (`written`, `drained`) so the read
  knows; the room is asked before a frame so that the part is rarely needed.
- **The wait.** The room, the rest of a frame and the input are waited for inside the link, so the link
  reads a clock to bound the wait and takes a lock of its own because the read may find a tail to write
  (section 2.1).
- **The close.** It may find a tail owed, so it is a turn the engine steps, with a due and a clock,
  and it reads the peer to its end.
- **The open.** The form can leave a dial under way, so a link made in its call is still handed back
  through the shapes of one that is not (`Begun`, `DialBegun`, `DialStart`, `BodyPlace`), the host's
  addresses are copied into a walk that outlives the call, and each address is written three times:
  the resolver's answer, `SocketAddr`, `RawAddr`.

The images do not use this. They are builds without `reader-never-waits`: a send ends in the call
that makes it and waits there for its link's room, whoever makes it, under the transmit lock and not
under the lock the read needs (`docs/design/reader-stops-for-room.md` section 7, `wz_in_place` and
`wz_one_link` in `crates/wz-capi-coop/build.rs`). They are also builds without `dial-in-flight`. So
a blocking write adds no wait they do not already make, and the rejection of it in
`docs/design/link-tx-ring.md` section 6.4 does not hold for them: it was written of a place the
reader waits for.

One record that keeps a tail is not enough. The spike of that design's section 6.6 (`7734439313`)
was measured over the link's bodies (`StreamFlow`, `LinkBody`, `TxRegion`, the TCP socket) at
-1,727 nostd, -1,378 pdef, -1,335 api. That leaves the send of this cell several times
zenoh-pico's, because the tail keeps every body that asks about it.

### 2.1 The clock, the locks and the waits inside the link

zenoh-pico's link functions read no clock and take no lock: the transmit lock and the write buffer are
its transport's, and a wait is the socket's own. In wz (`crates/wz-runtime-coop/src/stream_link.rs`
where no file is named):

| in the link | where | where it goes |
|---|---|---|
| a clock read | `PosixTcpSocket::wait_writable` (`wz-runtime-posix/src/stream.rs`) reads it before and after its poll, for `room_for`'s sum of time waited | the turn's deadline (`PushDeadline`), the one that bounds the send already |
| a clock counted | `close`'s `CloseClock`, `close_turn`'s due | deleted with the drain |
| a lock taken, waiting | `TxHalf::hold` in `room_now`, `lend_in`, `hand_over`, `tx_slot_abort`, `tx_last`, `close`, `close_turn`, `write_kept_close`, `shape_tx_queue`, `lend_datagram`, `send_datagram_frame` | deleted: a send has the face's transmit lock already, and with no tail the read never writes. Step 2 shows it for every sender with the lockset check before the lock goes |
| a lock tried | `TxHalf::try_hold` in `receive` (twice), `owes`, `service` (twice), `owes_write_if_free`, `write_owed_now` | deleted: each asks about the tail |
| a wait for room | `room_for`, `service`, `close`, `may_write` (a poll of no time), `write_all` | the turn: `LinkWaits::wait_room`, which exists |
| a wait for input | `service`, `close`, `wait_for_datagram` (three), `serve_datagram` | the turn's one wait over its links, which exists; the link's step only reads |

Builds other than the images add `wait_paced` and `keep_paced` (`stream_link/paced.rs`), `room_apart`,
`send_apart`, `tx_slot_park` and the promises of room. They stay with the ring (section 6, 2).

## 3. The structure

A link is its socket, its receive buffer and one record of bytes to send, which its sender writes in
place. It reads no clock, takes no lock and waits for nothing: a write takes what the socket takes and
answers how much, a step reads what is there. The sender, under the transmit lock it holds, waits and
gives the link the rest until the frame is whole, so the place in the frame is a value of that call and
no word of the link. The open alone waits in the socket, as zenoh-pico's does: no link stands yet, and
the kernel bounds it with no clock of wz's. Each operation has one body.

| body that stays | does | zenoh-pico's | target B |
|---|---|---|---:|
| `StreamFlow::hand_over` | the length written, then one `write` from where the sender says, answering how much was taken; the sender's loop and its wait are the turn's, about 140 of the target, counted here though they leave this job | `_z_link_send_wbuf`, `_z_tcp_write` | 260 |
| `StreamFlow::tx_slot_send`, its datagram arm alone | a datagram sent whole | `_z_f_link_write_udp_unicast` | 90 |
| `StreamFlow::lend_in` | where the record's bytes start | | 70 |
| `LinkWaits::wait_room` of the turn, for a droppable message too | the one wait for room | | 60 |
| `StreamFlow::end`, `FirstError::set`, `link_mtu` | the cause kept, the link ended, its size answered | | 200 |
| `StreamFlow::close` | `shutdown`, then the socket dropped | `_z_tcp_close`, `_z_link_clear`, `_z_link_free` | 200 |
| `PosixTcpSocket::connect_within` | one `socket`, its options and one `connect` bounded by the kernel (`SO_SNDTIMEO`), at the resolver's own address | `_z_tcp_open`, `_z_open_socket`, `_z_tcp_endpoint_init` | 480 |
| `PosixUdpSocket::open` | `socket`, the interface's address, `bind`, `IP_MULTICAST_IF` | `_z_udp_unicast_open` and the interface walk | 900 |
| `IpLinks::begin_initiator_for` | the protocol chosen, the socket opened, the link written in its row | `_z_open_link`, `_z_new_link_tcp`, `_z_new_link_udp_unicast` | 800 |
| `dial::begin` | the endpoint read, the resolver's answers tried in turn | `_z_open_connect_locator` | 600 |
| `name_of` | one end read from the kernel where it is asked for | `_z_socket_get_endpoints` | 120 |
| `StreamFlow::receive` | one read, the batch found in it, handed on | the six `read` and `recv` bodies | 1,500 / 2,100 |

## 4. What is deleted

Whole bodies, B of nostd / api. A body with no figure is inlined in the one before it.

- **Send** (steps 1 and 2): `TxHalf` with `hold` 31 / 31 and `try_hold` 19 / 19,
  `StreamFlow::write_owed` 515 / 552,
  `wait_for_room_lent` 601 / 115, `room_for` 0 / 817, `room_now`,
  `owes_held` 26 / 32, `discard`, `tx_slot_abort` 86 / 118, `end_for_failed_write` 73 / 73;
  `LinkBody::send_blocking` 142 / 142, `tx_last` 131 / 131, `fact_write_owed_now`,
  `fact_owes_write_if_free`; `TxRegion::lend` 130 / 142, `lend_clear` 140 / 152, `slotted` 70 / 70,
  `discard` 89 / 138; `net::poll_writable` 179 / 179 and `wait_writable` into the one poll; the
  stream arm of `tx_slot_send` 463 / 477; `faces::told_owes` 81 / 81.
- **Send, in other jobs** (step 2): the face's `wrote`, `read_wrote`, `owes_write`, `first_owed`,
  `write_owed_now` with the counts `written` and `drained` and `WriteMark` (`faces.rs`), and
  `Session::batch_written` with `WindowOwes` (`engine.rs`). About 420 / 700 B by source function.
- **Close** (step 3): `close_turn` 512 / 518, `read_to_peer_end`, the loop and the clock of `close`
  (`CloseClock`, `CloseTurn`, `CloseWait`), `LinkSupervisor::drain_closes` 0 / 205.
- **Open** (step 4): `HostWalk` with its array, `LinkPlan`, `Begun`, `DialStart`, `dial_step`
  310 / 310, `dial::held` 72 / 72, `LinkPlace::link` 0 / 890, `LinkShape::claim` 0 / 166,
  `made_now`, `begin_by`, `connect_started_with`, `connect_error`, `RawAddr` (`of` 152, `empty` 45),
  `socket_addr_at` 111, `call_at` 76, `learn_ends`, the stored `local` and `peer`,
  `bind_on_interface` 659 / 0 as a body beside `open`, `set_nonblocking` 81 / 97.
- **Receive** (step 5): the arms of `receive` that write what is owed, `waits_for_buffer` 0 / 94,
  `admit` and the second path of `RowRx`, as far as the lent view leaves them; `service`'s waits,
  `wait_for_datagram` and `owner_waits` with its setters, so the link's step only reads
  (`owner-waits-1220`, `1be985d605`, deletes the last of these).

## 5. The target

| work | now | target | zenoh-pico | why it stays larger |
|---|---:|---:|---:|---|
| send | 3,880 / 4,600 | 900 / 1,050 | 375 / 375 | 218 / 355 of it are lines of `batch_door`, the batching of the C ABI; 220 are the wait's bound and the cause it ends the link with, where zenoh-pico waits without end |
| close | 694 / 580 | 200 / 200 | 317 / 317 | |
| open | 5,348 / 7,246 | 2,900 / 3,900 | 2,800 / 2,800, with the walk 4,153 / 4,185 | api: `open_ports` (726), the listener of section 1's 1,288 |
| receive | 2,329 / 3,179 | 1,500 / 2,100 | 847 / 850 | the batch is found in the link, which zenoh-pico does in its transport job |
| wait, glue, group | 987 / 2,827 | 880 / 2,470 | 73 / 73 | the engine's wait and the group's sockets, which are other lanes' |
| the job | 13,238 / 18,432 | 6,380 / 9,720 | 5,522 / 5,703 | |
| the job, both walks counted | 13,238 / 18,432 | 6,380 / 9,720 | 6,875 / 7,088 | |

RAM: the record loses its bounds and its owner's word, the face two counts, the stream its close's
due and wait. Nothing is added.

## 6. What was decided

1. **A begun frame is written whole in its call.** The wait is the one the contract has
   (`wait_before_close`, within the lease) and a link whose peer takes nothing for that long ends, as
   clause 2 of `reader-stops-for-room.md` section 7 says. zenoh-pico waits without end. A droppable
   message still asks for room first and is dropped without it. In the one-lock form the wait of a
   begun frame is made under the session's lock, where the images wait for their room today, as
   zenoh-pico's is under its executor's.
2. **The link has one body.** Its write answers how much the socket took, and what is done with the rest
   is decided in one place of the sending side. By default the send waits and gives the rest again
   (`stream_link/in_call.rs`). A build whose reader never waits keeps it in a module of its own
   (`stream_link/rest.rs`, the feature `keeps-rest`, which `reader-never-waits` names): no code of the
   ring stands in the link's other bodies, and the images, which do not name it, hold none of it. The
   rest is written on from the record it lies in, uncopied, over any stream whose write answers how
   much it took, by the turn that the stream's room wakes; past the bound it is refused as a full queue
   is. The application's transport (`app_link.rs`, another lane's) gives up its own remainder for it.
3. **The close is zenoh-pico's**: `shutdown`, `close`, and the same `SO_LINGER`. The peer's unread bytes
   are not waited for, and a close with input unread may reset the stream. No profile asks for the
   close of today, so no policy keeps it.
4. **The local end is read when asked.** `datagram_fits` and the link's facts read it from the
   kernel, as zenoh-pico does.

## 7. Steps

Each step deletes what section 4 lists under it. `ltx-T1` and `ltx-T2` are replaced by steps 1 and 2 and
are withdrawn with them, and step 4 takes the connect of `lopen-1` (`links-open-e2-1218`) and the claim
after the socket of `lopen-2` (`links-open-e1-1218`), both built and not landed.

| step | row | files | waits for |
|---|---|---|---|
| 1 a frame written whole in its call | `LNK-1` | `stream_link.rs`, `stream_link/in_call.rs`, `stream_link/rest.rs` | |
| 2a one writer of a link at a time | `LNK-2a` | `drive.rs`, `transport_timers.rs`, `session_init_params.rs` of the session core, `direct.rs` | step 1 |
| 2 nothing owed above the link | `LNK-2` | `stream_link.rs`, `link_body.rs`, `faces.rs`, `engine.rs`, `drive.rs` and `session_actions.rs` of the session core | step 2a |
| 3 close | `LNK-3` | `stream_link.rs`, `faces.rs` | step 2 |
| 4 open | `LNK-4` | `dial.rs`, `ip_stack.rs`, `udp_link.rs`, `wz-runtime-posix` `net.rs` and `stream.rs` | the lent view's work in `dial::begin`, `dial_step` and `begin_initiator_for`; the bound of a connect on Windows, which `SO_SNDTIMEO` does not bound |
| 5 receive | `LNK-5` | `stream_link.rs`, `stream_link/datagram.rs` | the step `stay-in-take` of the lent view |

What step 1 leaves, all of it step 2's: the wait stands in the link (`StreamFlow::write_whole`) and not in
the turn; `TxHalf` keeps its flag; the faces count writes nothing owes. Step 2a makes the flag
guard nothing: what a read sends (the KeepAlive, a Close, a step of the handshake) it sends under
the lock the session's sends take (`EventSink::sends`), as `_zp_unicast_send_keep_alive` does, so it
waits behind a send that waits. Where several links wait behind one lock that wait is
`min(wait_before_close, lease, lease - 2 keep-alive intervals)` (`blocking_wait_us`), 3.334 s at the
defaults, so a stalled link leaves another its KeepAlive within the lease. Not held by it: two
stalled links wait one after the other and their sum may pass the lease, and a peer that takes a byte
now and then gives its link the whole wait again, as zenoh-pico's `SO_SNDTIMEO` does.

`app_link.rs` implements the same traits and is another lane's: step 1 leaves the trait's calls as
they are and changes what the IP link does in them. The stacks for Windows, Zephyr and lwIP write
through `StreamSocket::write` and `wait_writable`, which step 1 keeps.

Tests first, each red before its step: a stream that takes a frame in parts has it whole when the send
returns; a peer that reads nothing ends the link at the bound with its cause and no second frame
follows the part; a droppable message without room leaves no byte on the stream; a close returns with
the stream ended and reads nothing; a host of two addresses is dialled at the second when the first
refuses, with the resolver asked once. Those of the 18 tests of `tests/short_writes.rs` that expect a
tail owed after a send say the new contract in step 1, or keep the old one in a leg with
`reader-never-waits`.
