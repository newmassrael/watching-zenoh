# The locks of one put, sent and received

Status: design, 2026-12-21, lane `fold-codec`. Nothing is built for it. The code is read at `70c2f1adc0`
(main `1232f06ec2`), in the form `host-peer-admin` with threads: one send lock a session, every send ends
in its call, the faces' places behind locks of their own, a read task of the library's, one face, one
subscriber. The target is 8 takes or fewer for a put sent and received.

**Counted by reading the code.** The sending side agrees with a counted run: `RawLock::unlock` 10.0
instructions a put at 5 a call is S1 and S3 (S2 lets go by its own body), and `TxHalf::hold` 28 at 14 a call
is S4 and S5. The receiving side is in no counted run: it is not measured.

## 1. What is taken

### 1.1 A put sent, of a publisher whose last put is kept

| | body | lock | what it guards | without it | zenoh-pico's |
|---|---|---|---|---|---|
| S1 | `Session::put_prepared` | the session's send lock, `RawLock` | the kept put while it is read; one sender at a time | the kept put is forgotten while read; two messages' order on two links differs | `_mutex_tx` (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_send_n_msg(`) |
| S2 | `FaceSite::lend`, under `lend_after_take` | the face's place, `RawLock` with notes | the link's parts stay while they are written; a link is placed after its number | a link is let go of under its send | `_mutex_peer`, round the same call (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_peer_mutex_lock(ztc);`) |
| S3 | `TxRoute::push`, `with_conduit` | the conduit's own, `RawLock` | the open batch and its sequence number | a put and the read's KeepAlive write one batch | none: under `_mutex_tx` |
| S4 | `StreamFlow::room_for` | the link's send half, `TxHalf::held`, a flag spun on | the ring's record is claimed | a put and the read's KeepAlive claim one record | none: under `_mutex_tx` |
| S5 | `StreamFlow::hand_over` | the same flag, again | the ring and the write on the stream | their bytes mix on the stream | none: under `_mutex_tx` |

**5 takes, against zenoh-pico's 2.** The session's lock is taken 0 times. A put that is not kept takes it once
more (`Session::live`). A payload the program makes anew for each put takes the process pool's lock twice, once
made and once let go of, where zenoh-pico calls the heap.

### 1.2 A put received

| | body | lock | what it guards | without it | zenoh-pico's |
|---|---|---|---|---|---|
| R1 | `Session::seat_slot`, once a step of a face | the row's read slot, `RawLock` | nothing the seat does not: the one reader holds the seat | drive lane (one-read 2b-2) | `_mutex_peer`, once a step (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _zp_unicast_process_peer_event(`) |
| R2 | `DirectSink::take_session`, let go in `Session::pin_and_call` before the callback | the session's lock | the key's alias, the rows the key reaches, pinned | a subscriber is undeclared while it is looked up | `_mutex_inner`, twice: the alias (`vendor/zenoh-pico/src/session/resource.c` @ `z_result_t _z_get_keyexpr_from_wireexpr(`), then the subscribers (`vendor/zenoh-pico/src/session/subscription.c` @ `static z_result_t _z_subscription_get_infos(`) |

**2 takes, against zenoh-pico's 3.** Both sides wait with more: the seat, the wait, the pass's end and the
requests asked from outside are the drive lane's, and zenoh-pico's executor holds a mutex of its own round its
tasks. A step whose timer came due takes the lock of the staged requests once (`check_out_of_band`), though
`OutOfBand::staged` answers by one load: drive lane.

Read-modify-writes that are no lock: the subscriber's latch 2 (`RowCall` begun and ended) and the delivery's
place 1. zenoh-pico counts its subscription's holders up and down there too.

**Together 7 against 5.** By this count the target of 8 is met with a read task of the library's. A program that
steps its sessions itself takes the drive lane's on top, four steps a put when `one-read.md` counted them:
that form is not recounted here.

## 2. What `session-holds.md` takes off these lines

Its items 1 (one number a link) and 2 (an answer written under the send lock alone) take **nothing off a put sent
and nothing off a put received**: neither holds the session for what they move. They take one session hold off
a reply sent and one off a query's Final, estimated there at 81 instructions each.

What a take costs, as counted: the session's 22 to take and 5 to let go, and 53 more in its two guards' drops;
the send half's 14, its clearing store apart; the place's 17 in its two calls (`taken_called` 6,
`let_go_called` 11), what is inlined round them apart. The conduit's is not counted by itself beyond its
`unlock`, 5.

## 3. One cause behind three of them

S3, S4 and S5 are one lock taken three times, for one reason: **the read writes its KeepAlive under no lock a put
holds**. `send-pico.md` section 8 found it for the conduit (a lockset run), `links-pico.md` for the send half. Each
was closed alone, since alone it did not pay for what the read needs. zenoh-pico's KeepAlive takes the lock a put
takes (`vendor/zenoh-pico/src/transport/common/tx.c` @ `z_result_t _z_transport_tx_send_t_msg(`).

The bodies for it exist. The read already sends what it owes under the send lock and the place, by a try, and is
woken by the holder where the try fails (`Session::send_owed_at`, `try_place_turn`). A KeepAlive that did not
leave already stays owed on a flag (`keep_alive_owed`) and is sent at a next turn (`send_owed_keep_alive`).

## 4. What can go, the largest first

### 4.1 One lock folded into another

| | step | takes a put | deletes | what guards the data after | whose |
|---|---|---:|---|---|---|
| PL-1 | the read's KeepAlive is sent where the read sends what it owes: under the send lock and the place, by a try | 5 to 5, and opens PL-2 and PL-3 | the KeepAlive's send from inside the timers' service | | link lane (`send_keep_alive`, `judge_keepalive`), drive lane (the step) |
| PL-2 | the send half's flag, both takes | 5 to 3 | `TxHalf::held`, `hold`, `try_hold` in the form of sends that end in their call | the face's place, which each writer of the link holds | link lane |
| PL-3 | the conduit's lock | 3 to 2 | `OwnLock` of `TxConduits::conduits` in that form, the value held as the session's others are, its takers checked by a debug build | the same place | this lane |
| PL-4 | the face's place into the send lock | 2 to 1 | the lock word of every row's place, `SendTell` and its fence: the notes a place keeps go to the send lock's word and to the row | the send lock, held by every send | this lane for the put, session lane for placing a link |

After PL-3 a put sent takes 2, as zenoh-pico's; after PL-4, 1. With R1 gone by the drive lane a put received
takes 1. Together 7, then 4, 3 and 2.

PL-4 costs something the others do not. A link is placed or let go of by a try of its own face's place. With one
lock, a send that waits for room on one face puts off the placing of a link on another, for that send's deadline
at most. zenoh-pico waits there too: its put holds `_mutex_peer` for the whole of its write. The read here still
waits for nothing: what its try finds held is left and its holder wakes it.

### 4.2 An atomic word in a lock's place

None of the five and none of the two. Each guards more than a word: a batch, a ring, a link's parts, the rows.
R1 becomes the seat's word, which the drive lane has.

### 4.3 The same value asked twice

| | asked | by | to |
|---|---|---|---|
| PL-5 | the send half taken for the room and again for the hand-over of the same record (S4, S5) | `room_for`, `hand_over` | one hold, or none after PL-2. Built alone it is one take less, and PL-2 deletes it: not worth a step if PL-2 comes |
| | whether the link owes a write, after a send that left none (`told_owes`, 13) | `tell_written` | link lane, `LNK-2`; no lock |
| | who holds the send lock, marked for the lane and again for its one face (`SendingOn`) | `write_lane`, `write_face` | plain stores; no lock |

## 5. What is not known

- No step's instructions are estimated as a gain: only what section 2 counts of a take is. The bytes of PL-3 alone
  were probed, 0 in nostd and -128 in api (`send-pico.md` section 8). PL-1, PL-2 and PL-4 were not probed.
- The handshake writes its sequence number into the conduit in the read (`reseed_tx_sn`), under no place.
  No put reaches that link yet, but the debug build's lock check does not know that. PL-3's probe has to show
  whether it is made under the place or before the conduit is shared.
- A build that answers a WebSocket Ping in its receive tries the send half there. PL-2 covers it or keeps the flag
  in that build.
- Whether every close writes its Close under the place was read for `close_held` alone.
- A KeepAlive put off by a send that waits on another face goes out late by that send's deadline. A test has to
  hold that the peer's lease outlasts it.

## 6. The order

PL-1 first, with PL-2 and PL-3 measured in one probe on top of it, since each alone was found not to pay. PL-4
after the three, with a probe of its own. A put sent and received then has a test that counts every take of it,
which section 1 has for the sending side from a run and for the receiving side from nothing.
