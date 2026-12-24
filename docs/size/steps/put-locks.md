# The locks of one put, sent and received

Status: PL-1, PL-2 and PL-3 are built, 2026-12-21 (section 7). Sections 1 to 6 are the design as it was
written before them, lane `fold-codec`. The code is read at `70c2f1adc0` (main `1232f06ec2`), in the form `host-peer-admin` with threads: one send lock a session, every send ends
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
steps its sessions itself is section 1.3.

### 1.3 A put whose program steps its sessions

Read off the code, not measured. `one-read.md` found 36 holds of the session a put in this form, nine in each of
four steps. Its steps 1, 2a and 2b-1 are on main, and these are left of the 36:

| | taken by | when | a put |
|---|---|---|---:|
| P1 | `Session::seat_wait`, the session's lock | the wait's entries are put anew; none where they are kept | 0, or 1 a step that puts them |
| P2 | `Session::session_turn`, the session's lock | a count moved or a time came; none in a step that found nothing | 0 to 1 |
| P3 | the row's read slot, R1 | a step that turns the row: the one that finds the message | 1 |

So a put stepped by its program takes what sections 1.1 and 1.2 count, and P1 and P2 over it: 7 to 9 at
`70c2f1adc0`, and 4 to 6 after PL-3. A session that keeps no entry for its next wait (a group's, a port asked at
each step) pays P1 in every step.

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

## 6. The order, as designed

PL-1 first, with PL-2 and PL-3 measured in one probe on top of it, since each alone was found not to pay. PL-4
after the three, with a probe of its own. A put sent and received then has a test that counts every take of it,
which section 1 has for the sending side from a run and for the receiving side from nothing.

## 7. What was built

**PL-1 and PL-2 are the link lane's LNK-2a and LNK-2.** The read runs each step that may write (the KeepAlive, a
Close, a step of the handshake) under the session's send lock (`EventSink::sends`). The send half keeps no flag.
One send of the read was left outside: the Close that answers a peer's Close (`loss-close`). It is written there
too now.

**The KeepAlive waits in the lock's line for a bounded while.** Neither of the two plain ways holds:

| how the read takes the lock for its KeepAlive | the test it fails |
|---|---|
| waits to the end (LNK-2a as it landed) | `two_sessions_whose_puts_fill_each_others_stream_both_go_on_reading_past_a_due_keep_alive`: each put holds its session's lock for room only the other's read makes, both reads stand behind their own put, and both puts wait out their bound (2 reads stood, 10 s waited). Main before the bundle passes it: its KeepAlive took the conduit, not this lock. |
| tries once | `sends_with_no_gap_between_them_leave_the_idle_peer_its_keep_alives` and `a_keep_alive_behind_a_stalled_send_stays_within_the_peers_lease`: a program that puts faster than one slow peer reads leaves no gap a try finds, and the idle peer ends the link at its lease. |

So the read takes the lock as `pthread_mutex_timedlock` does: `RawLock::try_lock_for`, the lock's one contended
body (`lock_contended`) given a deadline, `None` for every other take, so the uncontended take is the one exchange
it was. A waiter is counted in the word as any is, so a release within its wait hands it the lock however soon
the holder takes it again; one whose time runs out counts itself out, and a release that handed it the lock first
fails that exchange, so the lock is taken after all. The wait is `PICO_SOCKET_TIMEOUT_MS` (100 ms), as long as
zenoh-pico's read waits on its socket before it turns to its other tasks. A KeepAlive kept out past it is owed
(`SendWireError::HeldConduit` sets `keep_alive_owed`, as `NoRoom` does) and leaves by
`send_owed_keep_alive`, due at once rather than a tick on: the next take waits its turn likewise, so the read
reads between two waits and stands behind no put for longer than one.

Where zenoh-pico's own read is, at each send of the read (its read, KeepAlive, lease and accept tasks are one
executor thread's, added together at the transport's start: `vendor/zenoh-pico/src/net/session.c` @
`tasks[_Z_TRANSPORT_TASK_READ] = _zp_unicast_read_task_fn;`):

| the read's send | zenoh-pico: the task, and what it waits for | wz, in the form that waits in place |
|---|---|---|
| KeepAlive | the keep-alive task, `_mutex_tx` to the end, so its read stops too | the send lock 100 ms in its line, then owed |
| InitAck, OpenAck | the accept task, `_z_link_send_t_msg` on the socket, no transmit lock | the send lock to the end |
| Close on a lease's end, a refusal, the session's close | the lease task or the program, `_mutex_tx` to the end | the send lock to the end |
| the answer to a peer's Close | none is sent | the send lock to the end |
| a query's reply and its Final, an interest's answer | the read task, in the program's callback, `_mutex_tx` and the socket (`BLOCK`) | the send lock and the link's room, to its bound |

The sends below the first wait as zenoh-pico's do, or longer where zenoh-pico takes no lock; none of them is made
at every tick, and each of the replies waits on the program's own call.

**PL-3 is SND-2b.** The conduit is held as the session's other values are, and the debug build checks its takers.
A put sent takes S1 and S2: 2, as zenoh-pico's.

| the lock that went | what guards its data now |
|---|---|
| S3, the conduit's | the session's send lock, held by every put and by every send of the read |
| S4 and S5, the send half's flag | the same |

**The form that keeps both: `reader-never-waits`** (and what names it: `face-send-places`, `atomic-tx`,
`publish-targets`, `interest-answer`, `app-transport`). Its read waits for no send, so it cannot stand behind the
one that holds the link. The read's own sends take the face's place (`EventSink::sends`), as every send on the
face does and as a close the place's holder carries out does, a send holding the place for its write alone and
waiting for room with nothing held; the conduit keeps no lock of its own (LC-7 7c-6, step 3b), and the half's
flag (`keeps-rest`) is what the capability turns on. No build has both ways: each of the two is chosen when the
crate is built.

What holds the order, each with a test:

| | test |
|---|---|
| a KeepAlive pushed back by a put that waits is inside the peer's lease | `a_keep_alive_pushed_back_by_a_put_that_waits_reaches_the_other_peer_within_the_lease` |
| the handshake's number and a put's are never drawn beside each other | `a_handshake_numbers_its_link_apart_from_the_puts_beside_it` |
| the puts of several threads and the KeepAlives mix no byte | `the_puts_of_several_threads_and_the_reads_keep_alives_reach_the_peer_whole` |

and the three of the line: `two_sessions_whose_puts_fill_each_others_stream_both_go_on_reading_past_a_due_keep_alive`,
`sends_with_no_gap_between_them_leave_the_idle_peer_its_keep_alives`,
`a_keep_alive_behind_a_stalled_send_stays_within_the_peers_lease`, and the lock's own
(`a_timed_take_of_a_lock_held_past_its_wait_is_refused_and_counts_itself_out`,
`a_timed_take_is_handed_a_lock_let_go_within_its_wait`, and the model
`a_timed_take_beside_a_holder_takes_the_lock_or_leaves_no_trace`).

The first is not true of the worst case of the default times. A line that spoke just after a tick began is silent
up to two intervals before its KeepAlive is due (6.67 s of a lease of 10 s), and a put that holds the lock then
waits up to `min(wait_before_close, lease)`, 5 s: 11.67 s. The promise holds only for a put's wait under a third of
the lease. The bound `docs/size/steps/links-pico.md` section 7 names, `min(wait, lease, lease - 2 intervals)`, is
not the one `blocking_wait_us` computes; that bound is the link lane's.

PL-4 is not built. One face's wait would put off the placing of another's link, and what that costs is not measured.

## 8. What a put may cost for 8 B to win

Main `6a5fb28f9dd` on pc5, 30 runs: 8 B puts go at 0.963 [0.931, 0.984] of the compared stack's rate. Read on
`28cedd45878` on the same machine: both sides put 145 messages in a batch of 2,035 bytes and send it once, full,
and each read of the receiver finds one batch. So the receiver is ahead, and the sender sets the rate:

| a message, 8 B | wz | the compared stack |
|---|---|---|
| sender, processor | 250.7 ns | 233.8 ns |
| sender, user instructions / cycles | 1,496 / 706 | 1,349 / 595 |
| sender, kernel instructions / cycles | 189 / 209 | 207 / 254 |
| receiver, processor | 105.7 ns | 166.1 ns |

The processor a message adds both ends, and the receiver wins it; no receive work moves the rate. The sender
sleeps once a batch on both sides, about 33 us (estimated), and the sleep is the runner's and no library's: a filter
on the send asks a supervisor. It adds the same to both and pulls each rate of the runner toward 1.

| user instructions a put | rate with the runner's sleep, estimated | without it, estimated |
|---|---|---|
| 1,496, `28cedd45878` | 0.96 | 0.93 |
| 1,350, break-even | 1.00 | 1.00 |
| 880, LC-7's target | 1.14 | 1.31 |

LC-7's target of 880 is no longer the condition: its steps gave a fifth of what was promised of them, and the
condition is the five cells below. By the sender's own samples the put's
cycles are `legs_unheld` with what is inlined in it 20.6%, `dispatch_network_message_in` 7.4%, `publish_kept` 6.3%,
`push_within` 5.4%, `write_family` 4.6%, `send_kept` 4.0%, `slice_from` 3.9%, `TxRoute::push` 3.7%. That core
holds LC-7 up to 7c-5b, 7a too: a put to one face was sent with no walk by 7a and is sent by the one walk since
7b-3, which deleted the branch. So what `legs_unheld` holds is taken by a step that makes the one walk cheaper, not
by a second path beside it.

What each step leaves (callgrind, 8 B; the put's instructions follow its time only as far as its cycles do: 7c-1
took 70 instructions and 47 cycles):

| the tip | Ir a put, 8 B | left to 1,350 | left to 880 |
|---|---|---|---|
| 7a (`e5e2c50206d`) | 1,513.8 | 164 | 634 |
| 7c (`0504b7429bf`) | 1,562.8 | 213 | 683 |
| 7c-1 (`fd2120b752d`) | 1,492.8 | 143 | 613 |
| 7c-5b (`8b864ce04de`) | 1,494.8 | 145 | 615 |
| 7c-3/4, 7c-3w, 7c-6 (`lc7c6-1223`) | not measured | | |

The step is done when the sender's five losing cells, of the eighteen counted on pc5 (`28cedd45878`, 7 runs, a
message), are at or under the compared stack's. The other thirteen are won and stay so: the receiver's nine, and
among the sender's a 64 B put's cycles, 864 against 959.

| the sender, a message | wz | not over |
|---|---|---|
| 8 B, locked operations | 9.06 | 6.20 |
| 8 B, stores | 326.5 | 201.0 |
| 8 B, cycles | 702 | 580 |
| 64 B, locked operations | 9.28 | 6.87 |
| 64 B, stores | 331.9 | 234.0 |

What each step takes from them. A put's instructions are one count at 8 and at 64 B, so a step takes its locked
operations and stores from both sizes. Locked operations are read in the code, a lock's take and its release being two;
stores are counted by site in one put's executed instructions but where marked (E), and cycles are estimated.

| step, in order | locked operations | stores | cycles, 8 B |
|---|---|---|---|
| 7c-6, the conduit's lock | 2 | with the two below: 9 | 40 |
| 7c-3w and 7c-3/4, the answer in a register, the place's one wire | 0 | 14 | 19 to 33 |
| 7c-8, `prepared_lock` | 2 | counted with 7c-6 | 40 |
| M, with 7c-8: the kept put's one copy made as the record the encoder reads | 0 | 23 | 15 |
| 7c-7, the sender's name | 1 | counted with 7c-6 | 20 |
| W, the walk's state made only for a wait | 0 | 21 to 28 | 45 |
| D, the message's form held by the plan | 0 | 26 | 30 |
| N, a head laid in one slice | 0 | 20 (E) | 12 |
| P-1, the static buffer's door | 0 | 8 (E) | 35 |
| R, `write_family`'s frame for a bare put | 0 | 10 (E) | 24 |
| all | 5, leaving 4.1 at 8 B and 4.3 at 64 B | 131 to 138, leaving 188 to 195 and 194 to 201 | 280 to 294 |

The kept put is written down again at each level it passes, where the compared stack makes its message once and
passes the address. M ends that: a kept put and a take's make one record, `send_kept` has nothing left to make, and
`PushWire` and `OutboundMessage` are not built below it. It is one step with 7c-8, which writes the same copy anew
under its sequence word. N and R are another lane's, in `head.write` and `write_family`.

7c-6 and 7c-8 alone bring the locked operations under both bounds. The stores come under theirs at 8 B by 6 to 13
only, and without M, N and R stay at about 245; so each tip carries its stores, locked operations and cycles counted on
pc5. Then both throughput cells are run, 30 runs each, won when the whole interval is above 1; at 8 B that is
expected at 548 cycles or less (estimated).

### 8.1 The send as one body

Read on main `bd712704361` and on `3dd82bc46a8` (N and R on it), a message; ours by callgrind over a real TCP
socket, the compared stack's stores and locked operations by pc5's counters:

| 8 B | instructions | stores | locked operations |
|---|---|---|---|
| main, sent on end | 1,495 | 326.4 | 9.1 |
| `3dd82bc46a8`, sent on end | 1,350 | 282.5 | 9.1 |
| the compared stack, sent on end | 1,335 ± 3 | 198.2 ± 1.3 | 6.1 |
| main, a put of the application's thread | 2,226 | 482 | 17 |
| `3dd82bc46a8`, the same | 2,080 | 438 | 17 |
| the compared stack, the same | 2,078 | 316 | 14 |
| main, a put inside a callback | 2,120 | 467 | 18 |
| `3dd82bc46a8`, the same | 1,974 | 423 | 18 |
| the compared stack, the same | 2,055 | 318 | 14 |

The body is done when a message sent on end is under all three at once: 1,335 instructions, 198 stores, 6.1 locked
operations. A put on the other two paths passes the same body and is read with it. A newer main sends on end at
1,491.5 / 325.3 / 9.1, the base a step's tip is read against.

What a message writes, by body, and what is a frame's own there: the registers it saves, its return address and the
arguments its caller lays in memory for it. The compared stack's send is three bodies of 86, 27 and 26, 139 in all;
ours of the same work is seven of 218.

| body | stores | the frame's own |
|---|---|---|
| `legs_unheld` | 67 | |
| `dispatch_network_message_in` | 41 | 7, and 17 of the records it lays for `push` |
| `TxRoute::push` | 30 | 10 |
| `publish_kept` | 28 | |
| `send_kept` | 21 | 6 |
| `push_within` | 17 | 13 |
| `write_message` | 14 | |

One body of `send_kept`, the dispatch, `push` and `push_within`, laid in the leg's own, writes none of the last
column: 53. What each part takes from 282.5, counted in the code and not measured:

| part | stores | left |
|---|---|---|
| the one body | 53 | 229.5 |
| the payload's count, of bytes the put only borrows (`slice_from` 10, its drop 8, `store_bytes` 3, the count 2) | 23 | 206.5 |
| taking the place in the leg's frame: the frames of `hold_send` 4, `leg_place_of` 3, `leg_outcome` 1 of its 16 | 8 | 198.5 |

That is even with the compared stack and not under it, so neither the body nor the payload is a win alone, and the
three together are not one that a count shows. A merged body also spills what four frames held in registers, which
only a build tells. Three things are not in the sum. LC-7 took 5.0 stores and 2.0 locked operations a message on pc5.
7c-8 with M takes 2 locked operations and some of the same records, so its stores are not added here. And the 13 of
`z_publisher_put` are not read by line. The locked operations are the one target the sum passes: 9.1 less 4 is 5.1.
So the body starts from a measured tip that holds LC-7, LC-8, N and R, and its sum is written again from that.

What the body is held to:

- The judgement stays one in the source (`dispatch_network_message_in` in `session_actions.rs`), and the callers
  beside a kept put, a taken put, a callback's, a group's and a router's, keep the one body built today. Only a kept
  put's leg lays it in place.
- Its price is that second copy. The shared bodies are 2,537 B in `pdef` and in `api` (`push_within` 1,191, the
  dispatch 907, `push` 237, `send_kept` 202) and 2,498 B in `nostd` (742 and 1,756, `push_within` laid in `push`),
  which holds no kept put and is to pay nothing. The copy is smaller by what a kept put never asks, a group's stage and the second ask, taken out by type and not by a flag;
  how much smaller is not known before it is built.
- No table is added. A put's leg calls through none on its way: the calls by pointer there are the message's writer in
  `write_message` and two jump tables of `leg_outcome`. `SendTo`'s tables are the declarations' and answers', which
  a put does not pass, so a `match` in their place costs a put no instruction and gives back their 192 B apart.
- One session's stack stays at 6,440 B or under, read by the stack gate: a body laid in the leg's frame adds its
  spills to a frame that is under every send.

## 9. The time of a stamped put

Read at `9abbb284680`, in a build with `advanced` or `clock-source`, whose sessions' nodes hold a clock. A program
that stamps its put asks `z_timestamp_new` first; zenoh-pico holds the session's mutex round one comparison and one
store there (`vendor/zenoh-pico/src/api/api.c` @ `z_result_t z_timestamp_new(`).

| | read-modify-writes before | after |
|---|---:|---:|
| the lock of the session's last time given, taken and let go | 2 | 0 |
| the node clock's word, stamping and then learning the time given | 2 | 1 |
| the registry's lock, taken and let go at each read of a registered clock | 4 | 2 |
| in all, counted (d9, a build of threads, a clock registered) | 8 | 3 |

The promise is zenoh-pico's: a session's time is past the last one it gave, else that one plus one, and it is
refused once the greatest time was given. A second one is the node clock's: a time it gives is past every time it
absorbed from another node. The second read of the source kept neither of them. It judged how far ahead of the
clock the session's own time was, a bound that is for another node's times.

**One word keeps both.** The last time given of a session whose node holds a clock is that clock's last stamp. A
stamp of the clock is given as it was made; a wall clock's reading is given by the clock (`HlcCore::give`). A node
that holds no clock leaves the word to the session (`LastTimestamp`), advanced by one compare-and-swap.

**A history clock is another line of time**, a recording's or a simulation's, far behind the node's or far ahead. A
session that is given one keeps its own word from then on, under the lock its setting is guarded by, and starts it
from the node clock's last stamp only where that clock gave the session a time.

| what holds the order | test |
|---|---|
| a program's and a publisher's stamps, across a change of clock | `a_programs_and_a_publishers_stamps_are_one_order_across_a_change_of_clock` |
| a stamp is past what the node absorbed | `a_stamp_is_past_a_time_the_node_learned` |
| two threads stamping one session, in every schedule searched | `programs_and_publishers_on_threads_are_given_distinct_increasing_times` |
| a history clock set beside a stamping program, likewise | `a_history_clock_set_beside_a_stamping_program_keeps_one_order` |

**Left: the registry's lock**, taken and let go once for each read of a registered clock. Unregistering a clock
promises that no read of it runs afterwards, on whichever thread, so a reader has to be seen by the one who
unregisters. A program that registers no clock does not take it.
