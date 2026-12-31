# One turn and one read, as zenoh-pico's read task and its call chain

Status: in progress, 2026-12-21.

Structural replacement `one-read`, five steps (section 6). Made: step 1, the seat of
step 2 (2a, 3.6), the step that finds nothing (2b-1, 3.7), one thread's due word (2c-1, 3.8), the
row's mark as its state (2c-2, 3.9) and the sole reader's rows under its seat (2b-2, 3.10).
Step 3 was built and taken back (section 1).
Register row: `deploy/size-steps/register/one-read.toml`. It follows
`docs/design/one-drive.md`, whose section 2 reads zenoh-pico's read line by line, and takes over
what that note's steps 3 and 4 leave and the rows PC-2, PC-3 and PC-4 of
`docs/design/pass-cost.md`.

Bytes of wz are symbols of the images measured at `fade9e81cc` (api) and `9dc66c1ad2` (nostd), in
whole bodies; zenoh-pico's are its reference build's, api / client / peer. Instructions are
Callgrind's. Lines of wz are of `f66dfdd01f`. Every figure under "target" is an estimate and none
of it is measured.

## 1. The two looks

| | `Session::look` (direct.rs:12450) | `SessionState::look` (link_life.rs:2253) |
|---|---|---|
| bytes, api / nostd | 4148 / 1202 | 4542 / 1509 |
| what it does | takes the session's lock, reads again why the link ended, chooses the event (`look_input`), tells the second look, reads the place again, arms the due, then makes the calls owed with the lock let go | tells the life one event and carries out what the life answers, until it answers nothing |
| callers | `open_links`, `row_turn` | `Session::look`, `close_row` (with `LinkInput::Close`) |
| zenoh-pico | `_zp_unicast_failed_result` 469 / 220 / 220, told why by its caller | `_z_client_reopen_task_fn` 922 / 906 / 906 |

**Why there are two.** The read step knows what happened to the link and answers a bool
(`Session::walk`: "moved"). The event is lost there. `Session::look` is the body that finds it
again from the state, and `SessionState::look` is the body that acts on it. zenoh-pico has no body
that finds: the read that failed calls `_zp_unicast_failed_result` itself
(`unicast/read.c:401` to `:404`).

**Can they be one.** Not by handing the event over, as this note first had it. What the step saw is
not yet the life's event: whether a link that ended is lost, refused or closed by its peer is judged
by `DirectFace::next_input` from the node the row asks, the refusal kept and the dial's answer, and a
look made because a time came saw no event at all. So one finding stays, `look_input`.

Step 3 made it the only one, with `close_row` written into `Session::look` told to close, and was
taken back: told so, the look cost the api 64 bytes more than the two bodies apart and saved no
instruction. The finding goes where the read, the accept and the dial's answer say what they know: step 5.

The second look stays a body, with one caller. Written into that caller it took the api 1152 more
than apart and the nostd 672: it was one copy already, so nothing went, and its effects' frame lay
under every call the look makes with the lock let go. The two are not the duplicate this section
took them for: `_zp_unicast_failed_result` and `_z_client_reopen_task_fn` are two as well. What is
above zenoh-pico in the life is the effects themselves, which no step here removes (3.3).

One family stays a risk: a link whose send place is held when the look wants it (`placing_left`,
`leave_to_place`, `room_takes_link`). It exists because the look takes the place by a try under the
session's lock. Taking the place before the lock, as zenoh-pico takes its transmit mutex, would
delete it, but a program may hold the transmit across its own calls (`wz_transmit_hold`). It stays
until that case is answered.

## 2. A step that finds nothing is a whole turn

Read in the form whose program steps its sessions over its own transport, one put of 8 bytes. The
program steps each session four times and each step is one turn of the engine. In the receiving
session one of the four finds the message and in the putting session none does, yet every step
costs the same.

**Why.** The wait over the program's transport does not say which entry it found. `AppWaits`
(`app_link.rs:948`) has no `wait_ready` of its own, so it takes the provided one
(`session_drive.rs:786`), which answers every entry as ready. Then `mark_found` marks every face,
`step_owed` is true for each, and each link's stream is read; the ports are marked too, so the
session's turn asks every port for a connection (6 `accept_at` a put, 1362 instructions at
`86e9183176`). The wait did ask each link (`AppWaits::ready`, in `AnyReady::pending`) and dropped
the answer. zenoh-pico marks each peer it found (`unicast/read.c:166` to `:170`) and passes over
the rest (`:309`), and its executor runs no task whose time has not come
(`runtime/executor.c:92` to `:95`).

**The rule.** A step whose wait found nothing, and to which nothing is due, ends at the wait. It
takes no hold of the session and reads the clock once.

## 3. One pass, body by body

### 3.1 The program's step, in five lines

Instructions, the putting session at `f66dfdd01f`: 14754 in the four steps of a put, 3689 a step.
The bound set for a step is 1190.

| line | a put | a step | stays, a step that finds input | stays, a step that finds nothing | what stays | what is deleted |
|---|---:|---:|---:|---:|---|---|
| entry and guards | 3124 | 781 | 225 | 225 | the door 60, the closed word and the drive thread 45, one clock reading 55, the report 50, the three words of the transport's table below 15 | `step_reported`'s clock reading and two holds, `step_once`'s hold of the dials and its two takes of the lock to call, `report_read`'s second gathering of the dues |
| the reader's seat | 2164 | 541 | 60 | 60 | one mark taken and let go, the pump's loop | `lead_read`, `lead`, `ReaderSeat::sit`'s hold, `step_lent`, `give_back`, `make_seat_calls`, the claims, for a sole read |
| the wait | 3204 | 801 | 400 | 400 | `seat_wait` 170 of its 492: the walk of the faces' entries and the due; the links asked 230 of 308 | `seat_wait`'s own clock reading and hold where its entries are kept, the faces walked again for the due, the second settle of the ports |
| `row_turn` | 2978 | 745 | 370 | 0 | the receive 250, the row's marks and its due 120 | `row_turn`, `walk`, `walk_read`, `RowRx::take_held`, `RowRx::serve`, `LinkRx::stepped`, `StreamFlow::lend` with its closure |
| `session_turn` | 3284 | 821 | 120 | 0 | one hold and the let-go's one comparison, where a count moved or a time came | `session_turn`, `serve_stepped`, `accept_links` where no port was found ready, the walk of the jobs before their due |
| sum | 14754 | 3689 | 1175 | 685 | | |

The sum with input is 1175, under the bound by 15, so no line is over; the line that could put it
over is the wait, whose 230 is the transport's table asked by its handle (`Rows::find`, 44 a put),
the transport lane's PC-1. A connection taken off a port is about 340 more, in the step that finds
the port ready.

The counts that go with it, a put: 36 holds of the session let go to at most 1 a step with input
and 0 in one without; 14 clock readings to 4; 16 `lock_called` to 0.

The report's count of links up is taken on the faces the wait's walk passes, so the report takes no
hold. The due it answers is written once, as the step ends: the least of the faces' dues and the
session's.

What the transport's table is asked beside the wait is three words, each read without its lock:

- `settle`, as the step ends (`DriveThread::step`), makes the closes and the drained links the table
  still owes. They are no due of the report's. One atomic read where nothing is owed.
- `in_program_call` stays: a step made from inside a call into the program's transport is refused by
  it alone. The thread that asks is the one that would have written the word, so it needs no lock.
- `take_sends_not_made` stays, the report's count, on the wake the session's links share: one swap.

The last two take the table's lock today, 4 each a put. Their file is the transport lane's.

| one operation | now | after this note | zenoh-pico's structure asks | what is left |
|---|---:|---:|---|---|
| put of 8 bytes, its steps with it | 18542 | 6528 | four spins that find no task | none |
| the same received | 11239 | 5090 | one read among them | the message 1184 with the program's call 251 in it, and the bytes handed in 676 |

The received put is 1175, three steps of 685, the message 1184 and the handing in 676 (both read at
`86e9183176`). It is not yet under the 4254 it is compared with: the 836 over it are in the two
last parts and in the links asked, none of them the turn's. A query and a declaration keep costs
this note does not read, and none is claimed for them.

### 3.2 The read task over sockets, instructions per get

The asking session; main `6186b4490a`. The whole get is 13423 against zenoh-pico's 10549.

| part | wz | target | zenoh-pico |
|---|---:|---:|---|
| `pump`, `seat_wait`, `poll_on`, `IdleWait::wait` | 744 | 420 | 421 and the executor's 133: `read_task_fn` 154, `socket_wait` 126, `select` 91, the iterator 50 |
| `row_turn`, `walk_read`, `take_held`, `due_ms`, `faces_reached` | 619 | 190 | `process_messages` 118 |
| `StreamFlow::receive` with the frame inlined in it | 761 | 520 | 458: `handle_frame` 208, the two decodes 106, `update_rx_buffer` 58, `zbuf_view` 50, `handle_transport_message` 36 |
| `walk_lent` | 186 | 186 | `handle_network_message` 71 |
| holds and clocks: `CoreGuard::drop`, `live`, `now_us`, `RawLock`, the clock | 660 | 380 | 743: its mutexes |
| sum | 2970 | 1696 | 1944 |

This takes about 1270 off a get. The rest of the gap, about 1600, is not the read's: it is the
request, the answer's decode and the calls. This note does not claim the whole get.

### 3.3 Bytes, api / nostd

| part | wz bodies | wz | zenoh-pico | target | why above zenoh-pico |
|---|---|---:|---:|---:|---|
| the wait, the walk, the accept, the books | `pump` 1608 / 968, `seat_wait` 3170 / 0, `session_turn` 3416 / 0, `poll_on` 446 / 0 | 8640 / 968 | 2836 / 856 | 4200 / 900 | entries of ports, dials and groups in one wait; periodic jobs |
| the turn of a row and the receive | `row_turn` 1527 / 760, `walk_read` 736 / 636, `take_held` 741 / 644, `serve` 582 / 651, `receive` 3941 / 3731, `dispatch_network_message_in` 888 / 1047 and, api, `read_link_head` inlined | 8415 / 7469 | 2183 / 2183 | 3200 / 2900 | datagram and stream framings in one link; a refused head reported with its cause |
| the life | `Session::look`, `SessionState::look`, `UnicastLink::input` 1154 / 942, `tell_faces` 1090 / 0 | 10934 / 3653 | 2768 / 1126 | 4600 / 2100 | what 3.4 finds no pair for and a capability asks: dials of a list beside each other, a paced replay, the close written before the link goes |
| own time | `read_due` 1060 / 1031, `due_ms` 225 / 229 | 1285 / 1260 | 1183 / 536 | 1100 / 900 | one body for the lease and the keep-alive, with the open's times |
| sum | | 29274 / 13350 | 8970 / 4701 | 13100 / 6800 | |

Beside it and not in the sum, two decodes:

- The declarations', `lend_view::<DeclareView>` 4108 / 4048 against zenoh-pico's 1592. About 900
  of it are `read_into_with` and 885 the runtime's `chain.rs:1111`, each written once per kind of
  declaration, where zenoh-pico's four undeclares share one body of 108 and one of 241. It is the
  codec generator's output and its runtime: work of the generator's lane, not a step here.
- The transport's control messages', `read_control` with `read_control_in_place` 5654 / 4643 against
  zenoh-pico's 1188 for the four read here (`_z_transport_message_decode` 241, `_z_init_decode`
  614, `_z_open_decode` 307, `_z_keep_alive_decode` 26). It is written here and reads through the
  generated codecs, so part of it may be a step after step 5; it has not been read line by line.

### 3.4 The life, job by job

zenoh-pico's jobs are read line by line off `src/transport/unicast/lease.c` and
`multicast/lease.c`, its bytes by the line table of its reference build (api). What a job's lines
call inline from its headers is counted with the body (`transport.h` 92 to 205 and `executor.h` 19
to 170 a body). wz's bodies are api / nostd at `e90b1f0f46`; the bytes inside a body are by the line
table at `dbe6b92fda`, where `SessionState::look` was 5275, so they name the parts and their sizes
to each other, not the bytes of today.

| job | zenoh-pico, by line | bytes | wz's body for it | bytes |
|---|---|---:|---|---|
| a link was silent for its lease: judged, the mark cleared, the next reading set | `unicast/lease.c:126` to `:167` | 544 of `_zp_unicast_lease_task_fn` 673 | `TransportTimers::read_due`, `LinkSession::due_ms` | 1060, 225 / 940, 229; counted in "own time", at zenoh-pico's size |
| a keep-alive where nothing was sent | `:172` to `:215`, `:66` to `:72` | 464, 46 | in `read_due` | above |
| a link failed: its tokens retracted | `:75` to `:77` | 26, `_z_liveliness_subscription_undeclare_all` 287 | `Session::hand_lost_tokens` | 688 / 0 |
| its loss told to the listeners | `:79` to `:95`, `:36` to `:62` | 105, 129, `_z_connectivity_peer_disconnected` 364, the event's copies 268 | `DirectIo::lose`, `lose_face_link`, `went`, `listening` in `SessionState::look`; `Session::tell_faces` | about 690; 1090 / 0 |
| the link closed and let go | `:96` to `:104` | 21, `_z_transport_clear` 71, `_z_unicast_transport_close` 11 | `let_go`, `take_out` in `SessionState::look`; `DirectIo::end_handshake` | about 300; 359 / 260 |
| the session set to open again | `:105` to `:123` | 118, the weak handle 55 | `UnicastLink::input`: the event to the life's next state | 1154 / 942 |
| opened again, its declarations sent | `net/session.c:554` to `:612` | `_z_client_reopen_task_fn` 922, half of it the handle's count | `dial`, `begin_handshake`, the replay's first turn | about 150; 772 / 0; about 150 |
| a link up, told to the listeners | `_z_connectivity_peer_connected` | 376 | `bring_up` in `SessionState::look` | about 900 |
| a group's lease, keep-alive, JOIN and loss | `multicast/lease.c:98` to `:200` | 612, 348, 234 with 233, 244 | the group's arms of both looks, `tell_group`, and the making of a join | 3752 in `SessionState::look`, 1253 in `Session::look`, 941; the group's lane deletes them |

What wz has beside those, with no line of zenoh-pico's to pair it, is the list to delete:

| wz's body | bytes | why it is there | goes at step |
|---|---|---|---:|
| `look_input` with `next_input`, `read_face`, `read_departure` and the node's read: the event found again from the state | 1689 / not read | the read, the accept and the dial's answer each knew it, and answer a bool | 5 |
| `end_cause_of`, `end_closed_facts`, `closed_whole_of`, `read_departure`, `ended_by`: why a link ended, decided in each body | about 170 | zenoh-pico's caller passes the reason to the one close | 5 |
| `give_up_dial`, `give_up`: a dial ended by a body of its own beside `let_go` | 213 | zenoh-pico closes a link that did not open where it closes any | 5 |
| the place read again after the life answered, and its next look armed by a second reading | about 220 of `Session::look` | the life's answer does not carry its next time | 5 |
| the clock read by the look, and again after a dial | 2 readings | the pass read it already | 2 |
| the dues walked apart: `arm_life`, `arm_pump`, the link's due word, the session's dues and the group's | in `seat_wait`, `row_turn` and `session_turn` | zenoh-pico has one time a task, in one heap | 2, 5 |
| `carry`'s loop: an effect answered as the next input, the states between gone through one by one | 297, and 289 no line names | zenoh-pico's caller calls the next job | 5 |

**The target.** zenoh-pico's bytes for the jobs wz does here are 2768 in the api (the
failed and the reopened body 1391, the events 1008, the tokens 287, the two lets go 82) and 1126 in
the client. To them is added what a capability asks and no line of zenoh-pico's does:
the walk of a list of endpoints, which its open has (`UnicastLink::input` 1154 / 942), the queue that
tells a listener with nothing held (about 500 of `tell_faces`), and the placing of a link whose place
a send holds (about 200). It is 4622 / 2068, written 4600 / 2100. It is a target and nothing here
proves it: the step that deletes a row above writes what it measured beside it.

A callback into the program may end the session or ask its time from inside a look, so the look still
lets go of the session before it tells a loss. That is one let go a look that tells something, and
none in a step that does not.

**The holds of the session**

Read at `86e9183176` in the form whose program steps its sessions: 36 a put, nine in each of its four
steps. A completed step takes the session once, and one with nothing to do takes no lock and reads
the due word.

| taken by | a put | becomes |
|---|---:|---|
| `step_reported`, the links up and the due of the report (`live`) | 8 | gone, step 2b-1: read off the rows and the words the last hold left |
| the sole read's mark taken and let go of around `Session::step_once`'s read (`lock_called`) | 8 | gone, step 2a |
| `Session::step_once`, the dials asked (`live`) | 4 | gone, step 2b-1, where no row is dialling; in the one hold, step 2b-2 |
| `ReaderSeat::sit` (`lock_called`) | 4 | gone, step 2a |
| the stand-up in `Session::lead_read` (`lock_called`) | 4 | gone, step 2a |
| `Session::seat_wait`, where its entries are put anew (`live`) | 4 | in the one hold, step 2b; none where the entries are kept |
| `Session::session_turn` (`live`) | 4 | in the one hold, step 5; gone already in a step that found nothing |

So 12 go into the one hold and 24 are gone, 16 of them with 2a. The figures count every call of the
two sessions a put reaches, the other session's among them; only the rows' order and what becomes
of each is read off them. Beside them the reader's word is asked under a lock by
`read_task_is_running` (4), which a bit of the run's own word answers from 2b-1 on, and a row's read
slot is tried (`try_lock`, 4), which from 2a on is the seat's where the session has one reader and
stays where reads lead and follow each other. The 3 of
`RowRx::serve` guard the requests staged on a link's session from outside its drive, a close asked or
a congestion that ended it (`OutOfBand::take`, session core): each service takes the lock to find
none, though `OutOfBand::staged` says so in one load. They go at step 5 with `RowRx::serve`, whose
line of the pump asks `staged` first.

The clock is read 16 times a put: `seat_wait` 6, `lead_read` 4, the report 4, `session_turn` 2.
A step that did not wait reads it once and one that waited twice, from step 2 on.

### 3.5 The idle step

Step 1 of section 6, over the transport lane's `AppWaits::wait_ready`. A wait that found nothing,
with nothing owed when it was gathered and nothing come due since, ends the read there
(`Session::pump_wait`). What is owed and no entry of a wait brings is read off the entry each row
gives as the wait gathers it (`Session::walk_faces`, `owes`): none from a row that does not rest,
its link not established or waiting for another link's buffer; one waited on for its room, its link
owing its stack a write; and `Session::look_unwaited` (an end that is over, a placing left to its
place). Whether the wait ended for nothing is the read's own bound against the dues it gathered, one
comparison, so the read makes no second reading of the clock to know it.

| body | what became of it |
|---|---|
| `Session::whole_bound_ends`, `wait_left_us`, `Waited::spent`, `Waited::found_any` | deleted: the pump's own reading of whether its wait ended for nothing |
| `walk_rows`, `turn_rows`, `session_turn`, `end_pass` in an idle step | not reached; the bodies stay, deleted at step 5 |
| `lead`'s walk of the claims (`claim_owed`, `step_lent`) | stays where reads lead and follow; a sole read reaches it no more (3.6) |
| `step_owed`, the look at a link the wait did not name | stays for what no entry brings; deleted at step 5, where the loop turns the rows the wait named |

A session that joins groups still turns its groups' rows after an idle wait, as a group's input is
no entry of it; that arm goes with the group's lane.

How many steps were idle is read off an instruction profile by the line, with no counter of the
code's: the calls of `Session::seat_wait` less the times `Session::pump_wait` went on to
`Session::mark_found`, which a step does that found something or owes something and an idle one
does not.

### 3.6 The seat, one word

Step 2a. The seat had a mark under the session's lock (`SeatMark`), a second mark for the one read
a session has (`SoleRead`) and a hold that lent the first out of the engine's state (`SeatHeld`). It
has one word, its sitter's (`ReaderSeat::sitter`): zenoh-pico's read task has no mark at all, being
the one reader by construction, and this word is what says so where a program may read too. A build
of one thread reads and writes it with no atomic exchange.

| deleted | what did its work |
|---|---|
| `SeatMark` and its field of the engine's state, `SeatHeld` | `ReaderSeat::sitter` |
| `SoleRead`, `Session::stays_seated`, `Lead::stays` | the seat itself: a session's one reader sits for its run |
| `Session::seat_waiting`, `SeatMonitor::note_waiting` | `ReaderSeat::waiting`, one count |
| `lead_read` with its claims, its lent rows and its give-back, for a sole read | `Session::pump`, as zenoh-pico's read task |

What guards the data at each lock that went:

| the lock guarded | guarded now by |
|---|---|
| the seat's mark, two sitters at once | the exchange that finds the word clear, acquiring; the clearing store, releasing |
| what the reader owns (`ReaderOwn`), from one sitter to the next | that pair: each sitter's reach is ordered after the one before it |
| a waiter that looks as the sitter leaves | a fence on each side, between the word and the count of those who wait: one of the two finds the other |
| a close that looks as the sitter leaves | a fence on each side, between the word and the closed word: the links are let go of by one of the two |
| a row's read slot asked from outside a read (`Session::rows_due_us`) | the seat: a due word to be read anew is read in it, and where a reader sits there it reads it |

The two fences are searched by the host's model checker, each turned red by leaving one out
(`a_stand_up_beside_a_waiter_loses_no_wake`, `a_close_beside_a_stand_up_lets_the_links_go_by_one_of_them`).

**2a is complete** with the bodies above gone and no image grown by steps 1 and 2a together, RAM
unchanged. Measured over main `fa9e07fbbd`, flash: nostd -272, pdef -16, api -16, ship -116; RAM +0 in
each. In the api `seat_wait` is +147 and the told wait +85, which step 1's reading of what is owed
and the stand-up's tell are, paid by the close -167, the sit -38, the run's closure -23 and the open
-13. No image of the four carries `concurrent-reads`, whose form holds `pump` beside `lead_read` as a
session there may have either policy: what that costs it is not measured here.

### 3.7 The step that finds nothing

Step 2b-1, over 3.5 and 3.6: such a step takes the session not once and reads the clock once, as a
spin of zenoh-pico's executor that finds no task due does. A step that waited reads the clock twice.

| deleted | what did its work |
|---|---|
| `Session::next_due_ms_with` and its hold | `Session::report_read`: the rows' dues, the session's due word and the count of links its last hold left (`SessionDue`) |
| the clock readings of the report, the pass and the session's turn | one argument, the read's last reading, handed up and down |
| `Timing::left_us` and `wait_until` where a hold writes the session's due | `Session::due_left_us`, for the wait and the report |
| the hold of `Session::ask_dials_at_step` | the rows' marks: the session is held for a row neither at rest nor established |
| the reader's lock in `Session::read_task_is_running` | a bit of `Session::reader_run`, as zenoh-pico's `_started` (`runtime/background_executor.c:284`) |
| `Seated::tell_waiting` | `seat::tell_waiting`, the one body for a stand-up and a run over |
| the closed word read again by the pass that goes on, and by its idle end | the wait's own reading, and the read's end |

What guards the data at each lock that went:

| the lock guarded | guarded now by |
|---|---|
| the session's due and its links up, read by the report | two words the hold that moved them wrote before it let go, releasing; the report's reading acquires. A hold between the two words is a change the next report tells |
| a row's dues, its facts and its marks | words of the row itself, written by its reader in the seat |
| the read task's being | one word, written under the reader's lock alone: the start before a thread is made, the stop as it ends the run |
| a task that ended unstopped | the closed word: the library's thread ends so only on a closed session |

A session that joins groups holds itself once for its report, for the input and the life of its
groups, and turns their rows after an idle wait (3.5). The due of a report counts from the step's last
reading of the clock, so a callback that ran long after it shows in the due as time to go.

A session that closed itself reads as having no read task before its thread ended
(`Session::read_task_is_running`). Who asks it are a step's refusal (`Session::step_at`) and the
doors of the C API and of the ports, each to tell the program who steps the session; none gives
memory back by the answer, which the stop's join does.

Measured over main `8b63f26613` with steps 1 and 2a, flash: nostd -272, pdef -32, api -64, ship
-100; RAM +0 in each.

### 3.8 One thread reads the same word

Step 2c-1. A build of one thread that takes faces past the dial role's made its pass another way: it
kept no due beside the lock, so each pass took the session to read the clock, again to serve the
session's own entry whatever was due, and the report once more. The flag that is its lock made the
holds cheap and hid that the bodies were two. It reads the session's due word (`SessionDue`) now, as
a build with a read task does, so a step that finds nothing holds the session not once there too.
zenoh-pico's read is one body in both of its forms, its mutex calls compiled out of one.

| deleted, in that form | what did its work |
|---|---|
| `walk_rows`' own hold and reading of the clock | the pass's reading (`Session::pass_at`) |
| the second body of `Session::end_pass`, a `session_turn` each pass | `Session::session_due_us`, compared once with the pass's clock |
| the second bodies of `Session::report_read` and `Session::due_us_unheld` | the one `report_read` of 3.7 |
| `Timing::left_us`, and the ports' time to be listened on again in it | `Session::due_left_us`; `Timing::own_timers_us`, which the word is written from |
| `QuietPass::lent` and `Waited::run` | the rows the wait found, lent as with threads |

Nothing guards the word there but the one thread. What the read keeps of its wait
(`ReaderOwn::kept_ms`) it keeps where the stack gives no wake too: nothing moves the entries while
the one thread waits. Where the program moves the clock and no wake is made, the wait is bounded at a
look and its entries are put anew.

A hold that lets go writes the word where its inputs moved, which a put of one thread did not do
before: the comparisons are the put's, and what they cost it is judged by its instruction count
before and after. A build of the dial role's face alone keeps `left_us` and the second bodies, as it
keeps no word.

None of the four images is of that form: with the steps before it, over main `8b63f26613`, they stand
where 2b-1 left them (3.7).

### 3.9 A row's mark is its state

Step 2c-2. zenoh-pico's wait asks its sockets and marks each peer it found ready on the peer
(`_z_unicast_wait_iter_set_ready`, `transport/unicast/read.c:166`); the kernel's answer is a state,
true until the bytes are read. The program's transport told a row's readiness as an event: a wait
took the whole word of marks, the read that left bytes behind raised its mark again, and the first
look of every wait asked the table under its lock. The mark is a state now, as a socket's readiness
is: the program's call raises it, and the read that finds the row empty lowers it
(`rows::ReadyWord`, session core). Both are made under the table's lock; only the look is made with
none.

| deleted | what did its work |
|---|---|
| the take of the word by a wait (`take_ready`) and the second mark after a read that left input | the mark itself, which stands until the read that empties the row |
| the mark raised again for what no step of a pass claimed, and the port's and the dial's second look | the same |
| the bit the rows past the word's shared | a run of more than 32 rows has no word, and its session asks the table as it did |
| the table's hold in the first look of a wait (`AppWaits`) | one load for each row (`AppWaits::marked`) |
| the walk of the rows for dials under way that a step made before its read | the dial's answer among the wait's entries (`Session::dial_answered`); a build of one face, whose empty step makes no wait, asks its one dial |
| the second walk of the rows for a step's report | the walk of their dues (`Session::rows_due_us`), 0 where one holds input |
| the count of handshakes among what the session's due is read off | nothing: the due reads no such count |

No wake is lost between a look that reads no mark and the sleep after it. The program's call makes
its change, raises the mark and takes the waker kept for the row, in one hold of the table. Before a
wait sleeps it keeps its waker and asks the table in one hold of its own. Of the two holds one is
first: where it is the call's, the wait's finds the input; where it is the wait's, the call finds the
waker and wakes it. The mark read before either decides nothing about sleep. Nor is input lost under
a mark that was lowered: the read lowers it in the hold in which it saw the row empty, so what comes
after raises it again. What can remain is a mark with nothing to read, which costs one read.

Where a wait does not read the wake:

| place | why nothing is lost |
|---|---|
| a look bounded at nothing (`Found::pending` with no waker) | it does not sleep; what comes after it is marked for the next |
| a look that found a row marked | the same: the row is read, and the rest stay marked |
| a session over both stacks whose program's links came | the system's wake is left unread, with its mark (`Waits::beside_waited`), so it ends the next wait that sleeps |

The orders of these are searched by the host's model checker, and turned red by each of: a mark
lowered outside the hold, a mark raised before the write, and the write of the system's wake left
out under a raised mark.

Which stacks a session's links lie on is fixed at its open (`Sides`), so it is read with no lock. A
look bounded at nothing, by the stacks:

| the session's links | locks | system calls | rows walked |
|---|---:|---:|---|
| the program's alone | 0 | 0 | the program's, one load each |
| the system's alone | 0 | 1 | the system's, as before |
| both | 0 | 1 | each stack its own |

A wait over both answered every link of the program's once anything had come; it answers what came.

Measured over main `1ff2802d48` with step 2c-1, flash: nostd +0, pdef -32, api -64, ship -48; RAM +0
in each. None of the four holds the program's transport, so what the marks took away is not in
these; what an empty step executes there is counted apart.

### 3.10 The sole reader's rows, under its seat

Step 2b-2. zenoh-pico's read reads the transport's buffer under no lock
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(`): its read task is the one reader, so nothing else reaches the
buffer. A session of one reader took each row's read slot as a lock at every turn of the row, though
the seat already kept every other taker out. Where reads lead and follow each other
(`concurrent-reads`) a read that stood up keeps the faces it claimed, so the slot stays a lock there
(`HeldSlot`); elsewhere the seat is its guard and the slot is lent with nothing taken
(`form::lend_guarded`). A debug build and a test still try the lock under the lend and fail where
another holds it, so the tests check the guard the release build trusts.

| deleted | what did its work |
|---|---|
| the take and the let-go of a row's read slot at each turn, in a release build without `concurrent-reads` | the reader's seat: every taker of a slot (the read, the open, the close, a step's report, the router's walk) sits there or owns the session whole |
| the wait of `Session::seat_slot` for a slot found held | nothing: under the seat no slot is found held |
| `LockForm::lock` and `LockForm::try_lock` in those builds | `LockForm::data_ptr`, the place the lend reaches |
| a read beside another answered as one that went well (`Session::read_nothing`) | `StepRefused::ReadUnderWay` (`Session::reads_nothing`) |

The router's walk of the faces (`Session::route_faces`) sits in the seat, as a read's turns do; it
took each slot before, waiting while a read held it.

**The refusal by name** (8, item 4). A step made while another read is under way, or from inside a
callback the session runs, reads nothing and is refused `StepRefused::ReadUnderWay`; a step that
asks a report still gets one. At the doors of a step (`zext_session_step`,
`wz_capi_c_session_step`) it answers `Z_OK` with its report written. The read task, the open and
`zp_read` take it as a read that took nothing (`direct::took_nothing`), which `zp_read` answers
`Z_NO_DATA_PROCESSED`, as zenoh-pico's does where it took nothing (`vendor/zenoh-pico/src/transport/unicast/read.c` @
`return _Z_NO_DATA_PROCESSED;`).

**One hold.** A step that hands a sample out takes the session once at most, for the link's first
record of its key, and reads the clock once where it did not wait
(`a_step_that_hands_a_sample_out_takes_the_session_once_at_most`).

The sizes of this step are pending its measurement.

## 4. The bodies that stay, one for each of zenoh-pico's

| stays | zenoh-pico's |
|---|---|
| `Session::pump`: the read task, a step, a read of the program's | `_zp_unicast_read_task_fn`, `_zp_unicast_process_peer_event` |
| `Session::seat_wait` | `_z_unicast_wait_peer_event` |
| `StreamFlow::receive`: fills, and answers the front unit | `_z_unicast_peer_read`, `_z_unicast_client_read` |
| `dispatch_units`: one loop over a unit's messages | `_z_unicast_process_messages`, `_z_unicast_handle_transport_message` |
| `frame_in_place` | `_z_unicast_handle_frame` |
| `DirectSink::walk_lent` and its record | `_z_handle_network_message` |
| `Session::look` with `SessionState::look` | `_zp_unicast_failed_result`, `_z_client_reopen_task_fn` |
| `TransportTimers::read_due` | `_zp_unicast_lease_task_fn`, `_zp_unicast_keep_alive_task_fn` |
| `Session::accept_links`, where a port was found ready | `_zp_unicast_accept_task_fn` |
| `Session::serve_session` with the jobs | the executor's timed tasks |

## 5. The bodies that go

- The seat where one read is all there is: `lead_read`, `lead`, `step_lent`, `give_back` and
  `make_seat_calls` on that path, gone with 2a (3.6). `lead` stays for a session two reads really
  come to, which the `concurrent-reads` policy promises; the policy tells the two apart.
- The second walks of the table: `turn_rows`, `walk_rows`, `one_face_turn`, `one_face_wait`,
  `pass_books` beside `end_pass`, `session_turn`, `serve_stepped`, `pass_reading`.
- The turn in pieces: `row_turn`, `walk` and `walk_read` become lines of the pump's loop, with
  `FaceStep`, `Looked`, `RowWalk`, `step_due` and `step_owed`.
- The look's second finding: the reading of causes beside `look_input`, and `Session::close_row`.
- The read's ledger for a link: `RowRx::take_held`, `RowRx::serve`, `LinkRx::stepped`,
  `FaceRead::walk_beside` and the walks beside it, `run_rx`, `ReadInput`, `ThroughInput`,
  `InputTurn`.
- The call back out of the receive: `OnUnit`, `lend`, `Asked`, `keep`, `read_on`,
  `keeps_input`, `EventSink::runs_on` with its implementations, `DirectSink::loud`, `AfterRecord`.
  Step 4a (`one-read-4a`) takes the last three out. The branch `stay-in-take-1220` wrote them out
  over a take that read the clock between two units, which main's bounded run (`RUN_UNITS`)
  replaced, so they are written again over main's read and that branch's change is superseded.
- In a step: its own reading of the clock, its two holds for the report, its hold of the dials.

No type, wrapper or place is added. The one function added answers for a method that exists:
`AppWaits::wait_ready`, by `AppWaits::ready`.

## 6. The steps

1. **A wait says what it found.** `AppWaits::wait_ready`; a step that found nothing and owes
   nothing ends at the wait; a port is asked only when found ready. Moves the program's form alone.
   The file is the transport lane's (`app_link.rs`), so the step is asked of it or made with it.
2. **One reader, one mark.** In two. 2a, made: a session's sole read runs `pump` in every form and
   the seat is one word (3.6). 2b, in two: 2b-1, made, takes the session out of a step that finds
   nothing and hands its one clock reading down (3.7); 2b-2, made, leaves one hold of the session at
   most in a step that finds input and lends a sole reader's rows under its seat (3.10). 2c, before 2b-2, in two: 2c-1, made, has a build of one thread read the
   session's due word (3.8); 2c-2, made, has a step look at the rows the program's transport marked alone, by marks that are
   states (3.9). A read that
   finds the session read already is refused by the seat and says so (`StepRefused::ReadUnderWay`,
   3.10). Under `concurrent-reads` a step with a bound waits for the leader and then
   leads, and a step with none is refused the same way.
3. **One look.** Built and taken back (section 1); what is left of it is step 5's.
4. **The receive answers its unit.** `receive` fills and answers the front; the pump's loop spends it.
   A part of a frame stays in the link's buffer and the read returns, as today. A socket that lends
   each datagram where it queued it (`DatagramSocket::LENT_CAPACITY`) hands it inside a call:
   it keeps that call, at the same loop. 4a, on a branch: a take reads on from every unit its link
   holds whole, whatever the unit called, and `runs_on`, `loud` and `AfterRecord` go (section 5).
5. **The turn in one loop.** The pieces of the turn go, and the walks beside it. In four, 6.1.

Each step is landed as it is ready, its deltas written in the register row, with the tests of its
area green and a unit test for each branch it adds. The replacement is judged at step 5: the five
lines of 3.1 and the cells of 3.3 reduced, no second path, no RAM grown.

A group's row is turned as a link's is. The group's replacement (`ONE-group`,
`docs/size/steps/group-by-the-links-bodies.md`) deletes `group_turn`, `group_look`, `read_group` and
`JoinLife` first, and changes the group's arms of `UnicastLink` and of the look; this note has no
turn, no look and no read of a group's, and step 4 of `one-drive` is that row's. Its first step is
the base of step 1 here. `run_rx` and the walks beside `walk_beside` then have one caller, the
pump's loop.

The code starts too over OP-4 (one waker word a link), which moves `lend_wake`, `lend_heap_wake` and
`beside_waited`.

### 6.1 Step 5, by the tip that deletes each body

Lines are those of main `57d5640d7da`, in `crates/wz-capi-coop/src/engine/direct.rs` where no file is
named.

| body | lines | deleted by |
|---|---:|---|
| `turn_rows`, `walk_rows`, `RowsWalked` | 181 | 5a: the pump's loop |
| `FaceStep`, `RowStepped`, `Looked` | 34 | 5a: what the walk carries, `RowWalk` |
| `wait_due` | 5 | 5a: `row_due_us` |
| the pump, its wait and its gather for a session of one face where reads lead or a driver drives (`wz_one_face_read`) | 96 | 5a: the one-face read, whoever makes it |
| `turn_marked`'s loop beside the pump's, `step_asks` beside `seat_wait` | 251 | 5b |
| `rows_due_us`, the report's own walk of the dues | 23 | 5b |
| `session_turn`, `serve_stepped`, `pass_reading`, `pass_books` | 130 | 5c |
| `lead_read` and `step_lent` for a session of many faces and again for one | 137 | 5c |
| `row_turn`, `step_due`, `step_owed` as calls apart | 38 | 5c |
| `walk`, `walk_read`, `RowRx::take_held`, `RowRx::serve`, `LinkRx::stepped` | 350 | 5d |
| `walk_beside`, `run_rx`, `ReadInput`, `ThroughInput` (`face_read/walk.rs`), `InputTurn` (`unicast_transport.rs`) | 192 | 5d |
| `Asked` (`stream_link.rs`) and the call back out of the receive, `OnUnit` | 25 | 5d |

What each body new to the receive since `4b5e47a8740` replaced, in the threads library, in bytes. A body
split in two is read with its other half.

| bodies | before | at `57d5640d7da` | what it is |
|---|---:|---:|---|
| `take_repeats` 4,939, `walk_behind_front` 2,555, `walk_lent` 167 | 9,162 | 7,661 | one body in three places |
| `look` 3,606, `look_life` 3,359 | 6,376 | 6,965 | split for the stack a look's calls stand on |
| `row_step` 4,035 | 3,226 | 4,035 | `row_turn` under another name |
| `step_asks` 2,264, `turn_marked` 1,637 | 0 | 3,901 | a second way beside `pump` and `seat_wait`, whose old bodies stood: both gone by 5b |

The step is complete when no body stands beside `pump` and `seat_wait` that does their work: one loop
and one wait, chosen by nothing.

What the step is to give back, read on the official board and not estimated here:

| cell | behind by | whose |
|---|---:|---|
| a batch received with nothing beside the bytes, one thread (`receive-gathered`) | 6,928 against 6,645 with threads, up from 6,737 | S1 and S2 took it from 6,737 to 6,229; the rest came after `c159ebfe967` and is 5b's and 5d's |
| a declaration of a subscriber received, with threads | about 1,000 | `lend_view` 459, `dispatch_declare_record` 404, `step_asks` 396, `step_at` 289; `step_asks` went with 5b, `lend_view` is 5d's, the other two are no body of this step |
| four batches put with nothing beside the bytes, one thread | 45 to 285 | no body of this step: the kept put's (LC-K5, LC-K6) |

**5a** has the walk say what its turns came to. `row_turn` answers whether the session stands; whether a
row was looked at, when, and whether it was given to a thread of the read team lie in `RowWalk`, which each
caller made four answers of. The session's timers are settled at the last look's reading of the clock,
a group's look included. A session of one face has one read: where reads lead, the row lent to another
read's step is left out of its wait, and a driver is handed the rows the read gathers.

**5b** has one wait and one loop for every step. A step whose door found its look standing but for a
mark (`Session::door`) gathers nothing: the entries and the dues of that look are its own, its
links' stack is asked which rows hold input, and the pump's loop passes the rows not told of. Any
other step that waits for nothing gathers first and asks the stack in place of the wait
(`Session::links_tell`). The look a turning step was made by is left to the steps after it, until the
earliest due of what it turned, so a step after a message does not look again.

| deleted by 5b | what does its work |
|---|---|
| `Session::step_asks`, `StepFinds`, `step_found` | `seat_wait`, which every other read waits by, then `links_tell` |
| `Session::turn_marked`, `read_unmarked` | `Session::pump`, its loop told which rows are named |
| `asks_after`, `look_after` | `Session::leaves_look`, which reads no row |
| `stand_up`, `stands_up` | the end of the one read a program makes |
| `session_came`, `ReaderOwn::others` | `session_due_us`; what `links_tell` answers of an entry that is no row's |
| the walk of the dues in `rows_due_us` | `Session::walk_faces`, the walk `seat_wait` makes |

The four images hold neither body: their links are the kernel's, which never tell
(`LinkWaits::TELLS`), and the code of a look that stands is left out of them. What moved there is the
one body laid out anew, in bytes against main `a8f80274054`: `pump` -53 and `seat_wait` +24 in pdef
and api, +98 and +16 in ship. 5c writes both again. 3,901 bytes of the threads library's two bodies
above go from a build over the program's transport, and what `pump`, `seat_wait` and `links_tell` grew
there is not measured yet.

Of the bodies a message with a new key goes through (one thread, main `39031ca2ecd`, in instructions):
5b deletes `turn_marked` 229; 5c `row_turn` 145; 5d `walk_read` 94, the call of `OnUnit` 206 and
`take_held` 51. `lend_view`, `read_push` and `MsgPutView::read_into_with` are no body of this step.

**5c** serves the session's entry from one body, whoever's turns moved it, and leads a pass from one
body, however many faces the session takes.

| deleted by 5c | what does its work |
|---|---|
| `Session::serve_stepped` | `Session::session_turn`, which reaches nothing of the seat's where the read stood up |
| `Session::pass_reading`, two readings made by hand | `Session::pass_at` |
| `Session::step_due` | `Session::step_owed`, which answers both |
| `lead_read` and `step_lent` of a session of one face | the ones of a session of many |
| `row_turn` as a call in one thread | lines of the pump's loop |

Two bodies the table above gives to 5c stand. `Session::pass_books` is the entry of a build of one
face, whose pump has no `end_pass`; it and `session_turn` share `serve_ledger`, and no build holds
both. `Session::lead` keeps a form for one face: the form for many reads the tables of rows such a build
does not carry (`ReadyRows`, `SessionDue`, the quiet look), which would cost it memory.

**5d** turns the read of a link's input over: the walk asks the link for its next unit and tells it when
the unit is done with, where the link called the session back from inside its receive. A unit lies where
the link holds it between the two calls, so what was kept for the way out of the callback goes with it.

A take ends at a record it leaves (a Query, a Reply, a run for the program). The walk hands that record
with the take's frames gone, and the next take reads on in the unit the link still holds; a walk that
ends first lets go of it (`FaceRx::end`). So the program's callback stands on the walk's frame and not
on the take's.

| the link's calls | what they do |
|---|---|
| `next_unit` | reads as far as the next whole unit, and holds it where it lies: in the buffer, in the stream's own place, or at the head of a lending socket's queue |
| `unit_over` | passes the unit or keeps it, lets go of its place, and answers whether the link holds more |
| `unit_after` | passes the unit for a session that reads on, and hands the next: a place that holds more stays the link's, and the front behind the unit is read once, as the next one's |

| goes with 5d | why it stood |
|---|---|
| `OnUnit`, `SessionDatagramLink::lend` | the call back out of the receive |
| `Asked`, `leave_lent`, `let_go_lent` | a record handed only once the receive had returned, its bytes still lying in the link |
| `FaceRx::let_go`, `FaceRx::LEAVES_RECORDS`, `hand_left` | the walk's half of the same |
| the second lend of a datagram a Query was left in | the walk reads on in the unit it holds |
| `take_or_lose` beside `take_input`, `UdpPort::put_back` | a take of its own for the link's end, and a datagram put back behind its slot |

As first landed it cost a gathered batch lines, where fewer had been estimated: read on
`receive-gathered-keys-4`, one thread, the receive's bodies took 13 instructions fewer and about 5
lines more, 4.4 of them `unit_over`, called for each batch. **5d2** adds `unit_after`, which lets go
in line of a place its batch ends, and leaves `unit_over` to a buffer, a unit kept and a walk that
ended; the front between two units of one place, read twice since 5d, is read once. The images grew by
192 (nostd), 304 (pdef), 304 (api) and 288 (ship) at 5d; that is paid at the sum of the steps below.

**5e** turns the rows a mark names with nothing gathered. The step's door read the look standing but
for the marks (`Session::door`); the pump reads the marks once more in the seat
(`Session::rows_named`) and its loop takes the rows off the entries the seat holds, each entry's link
named by its bit. A port's or a dial's mark is no row's: that step waits on the entries as they lie,
as a dial answered since they were put names none of its own again.

| deleted by 5e | what does its work |
|---|---|
| `links_tell` and the set of ready rows on a step a mark called for | the bit of each entry (`Session::next_named`) |
| the marked arms of `pump_wait` | `rows_named`, before it |

`links_tell` stays for a step that gathered its wait.

**5f** has a step with nothing to do end by one word. `QuietKept` keeps the due the last look left; the
same word says that a look is under way, and that something a look reads was moved. A writer beside the
seat makes its write and then takes the look away (`stir`), so the door (`Session::door`) asks none of
what the writers wrote.

Of a step with nothing to do, read on main `81988fb4501` with threads: `zext_session_step` 129
instructions and `step_at` 134. What the door read then and reads now:

| read | before | now |
|---|---|---|
| the look's due and marks (`QuietKept`) | twice | twice with threads, once without |
| the links' marks | once | once |
| the clock, by the program's call | once | once |
| the session's due word, each row's due word | once | once |
| `stirred`, beside the look | once | deleted: `QuietKept::stir` |
| the closed word | once | the close stirs (`Session::close`, `end_with_links`) |
| the read task's run | once | a task begun stirs (`begin_run`), and no look is kept beside one (`keep_look`) |
| each row's bytes owed to its stack | once a row | the row's due word is read anew (`begins_to_owe`) |
| each row's end asked | once a row | the row's due word is read anew (`DirectEnd::abort`) |

What may be moved beside the seat, and why no step ends by a look that missed it:

| the move | when | why |
|---|---|---|
| any write, then `stir` | before a look began | the look reads what was written |
| the same | while a look is under way | `keep` finds the word moved and keeps nothing |
| the same | after a look was kept | the door finds no look |
| the same | between the door's two readings | the second reading differs; one that finds the same due finds a look made since, which read the write |
| a row's or the session's due word | at any of these | the door reads the words themselves, in any order with the look: a due only a look lets go of |
| a link's mark | at any of these | the door reads it after the look's bits, and it stands until the link is read |

Each order is walked by the searches of `faces.rs` over `QuietKept`, and each writer by a test of
`app_step`.

A row's word is read anew by the row only while a link holds it, which the word's mark says
(`due_word::rearm_lent`), however often a row ended a lend before it placed its next link. The
writers' part is compiled only over a stack that tells what it holds (`Session::look_moved`,
`DirectEnd::abort`).

| deleted by 5f | what does its work |
|---|---|
| `Stirred`, a word of its own | the look's own word |
| the row's look at the end asked and at the bytes owed (`DirectFace`) in the door | the row's due word |
| the reads of the closed word and of the task's run in the door | their writers |

**5f2** makes the wait of a step that waits for nothing as every other read's: the stack finds the rows
ready by the links' marks, with no lock (`AppWaits::wait_ready`), and the pump marks what was found
once. What is left to the steps after it is one body behind that wait (`Session::look_stands`): the bits
of what the entries name, and nothing where a mark cannot stand for one of them. A look left is made of
no entry a dial answered since has taken out, so a wait on the entries as they lie leaves none.

| deleted by 5f2 | what does its work |
|---|---|
| `links_tell`, a second look for what the links hold and a second marking of the rows found | `wait_rows` and `Session::mark_found` |
| `LinkWaits::holds` and `LinkHolds`, the stack's second answer beside its marks | `LinkWaits::mark_of` and `marks` |
| `ReaderOwn::asks_links`, `SessionWaits::UNTOLD` | an entry `mark_of` names no bit for leaves no look |
| the arms `told` and `looks_anew` of `pump_wait` | the one wait |

The set of ready rows and the walk of every row stay: a wait that found a row turns the rows whose due
came as well, which no entry names. `ReaderOwn::others` stays: it is what sends a port's or a dial's
mark to the wait.

**5i** walks a read in one loop. The walk's loop (`run_rx`) asked its receive for a run of units, and the
receive ran a loop of its own over the link (`take_input_now`), each with a count, a bound and an answer
for what the link holds. A take is one unit now (`FaceRx::take`), and the walk's loop is the only one.
The unit stays the receive's until the next take or the walk's end (`FaceRx::over`), so the link is
still told of a unit and asked for the next at once (`unit_after`), and still asks nothing twice.

| deleted by 5i | what does its work |
|---|---|
| the loop of `take_input_now`, its count and its bound | the loop of `run_rx` |
| `FaceRx::leaves_record` | what a take ended at (`TakeEnd::Record`) |
| `FaceRx::holds_input`, `TakeRest::holds_input` | `FaceRx::over`, the link's last word or one ask |
| `LinkSession::end_unit`, `let_go` of `LinkSession` and of `LinkRecord` | the front of `take_input_now` and `LinkSession::over` |
| the sink told of a run by each take | the walk, once for a run (`FaceRx::runs`) |
| `FaceRead::walk_beside_through` and the walk run whole inside `walk_read` | `WalkBeside`, stepped by the row's turn |

A record a take leaves for the program is handed past the walk's frame. A walk that ends at one is
stopped there (`StoppedAt`, the units counted and what the walk began by), the row's turn has the record
handed and a walk goes on from there: a Query's callback answers inside the hand, the deepest a read
goes, and the frame of the walk with the take in it is not under it.

A session that ended at a unit is asked after each unit now and not after a run of them: nothing behind
the peer's Close is read, where a take read on to what the link held behind it.

**5i2** takes back what 5i cost a unit. A step of a walk (`WalkBeside::step`) takes the receive and gives
it back where it ends at a record alone, so the unit it holds and the marks beside it are its own frame's
and not written through its caller's for each unit. A walk that only serves its face is the read's walk
with no unit taken (`run_rx`), where it had a body beside it (`serve_rx`, `through_rx`).

**5i3** makes the hand and the walk in the frame that walks, in every build. 5i made them in the caller's,
so that a record for the program is handed over none of the walk. Now a walk that ends at such a record
alone leaves a note (`WalkStop`), and the record is handed by a hand of its own (`Session::hand_left`).
The note says what the row does not: the unit held and what the walk had counted. The record lies in the
row's room, and the place it is handed from is made of that room again (`AskPlace::left_in`). Most such
records are the last of what their link holds, and the hand says so once its record is handed
(`Session::hand_left`): the step that goes on counts the walk's units and makes no walk to find it.
Whether the session stands is asked before a walk's units and past a record: a take that read the unit
the session left establishment by says so itself (`TakeEnd::Last`). Measured, the hand's cost moved with
it and did not go: the walk hands it on by reference, so each of its fields is written wherever it is
made. A message alone costs 21 instructions more with threads and 7 fewer with one, a hundred gathered
in one unit about a hundred fewer.

**5i4** makes the step of a link's row and its walk one body in every form (`Session::row_step`), out of
line, where a build with threads had two and a build of one thread had the step in the pump and the walk
beside it. The program is called on none of it: a step that finds the Requests kept while the link owed,
or ends at a record for the program, leaves what it goes on by (`StepStop`) and returns, and the row's turn
(`Session::row_turn`) hands it and makes the step again. A group's row is told apart in the turn, over none
of a link's step.

| deleted by 5i3 and 5i4 | what does its work |
|---|---|
| the hand and the walk's state in the frame of the walk's caller | `Session::walk_read`'s own, in the step |
| `Session::walk_link`, the walk of a build that leaves no record | the one walk |
| `WalkBeside::leaves_record`, `WalkBeside::hand_left` | `WalkBeside::stopped` and the note |
| the session's word asked after each unit | the take's own end |
| the call from the step to the walk, and the step inside a one-thread pump | `Session::row_step` |
| the Requests kept handed inside the step | the row's turn |

The four images hold neither the look nor its marks, so 5e to 5i4 owe them what 5a and 5d left from
`row_step`, `walk_read` and the take alone.

**5i6** reads the faces of a wait by one body (`Session::walk_faces`). A wait read its rows by two: the look
(`Session::look_rows`), which asks whether each row told what it told before, and the walk that put the
entries (`Session::face_entries`), which read again of each row all that the look does. The one walk is
handed the wait's rows where it puts (`FacesPut`), and nothing where it looks; `gather_faces` calls it in one
place, in a loop that goes round again only where a look found that a row told another entry. What each way
answers of held input, of the earliest due and of a turn owed is one reading, so the two cannot come to
differ.

| deleted by 5i6 | what does its work | held by |
|---|---|---|
| `Session::look_rows` | `Session::walk_faces` with nothing to put in | `a_wait_whose_rows_told_the_same_reads_no_entry` |
| `Session::face_entries`, its iterator of `EntryRead` | `Session::walk_faces` with the wait's rows | `held_input_ends_a_gather_whichever_walk_finds_it` |
| the loop of `put_face_entries`, its held length and its bounds | `FacesPut`, which the one-face read puts by too | `the_faces_entries_stop_at_held_input_and_never_grow_the_rows` |

Expected of it: in bytes, at most 0 in nostd and about 400 fewer in pdef and in api, what the size verdict
read of the same change over main `e8df055e824`; RAM and the frame of `seat_wait` not larger; a step whose
rows told the same, no instruction more than a test of the handed rows for each row.

## 7. Risks

- A step that ends at the wait trusts the wait. Input a link holds already taken from its stack, a
  write it owes and a buffer it waits for are no wait's to find: the walk of the faces' entries
  reads each of them before the wait and makes it none, as it does now. A test for each stands or
  is added.
- Over the program's transport a datagram link reads its units one at a time and may leave more
  queued; the next wait finds them, so none waits for a program that steps only when told.
- The order of what one read does (answers owed, the own time, the input, the life) is what tests
  of the lease and of the close check; the loop keeps it.
- A callback may close the session or ask its next due from inside the read. The loop asks the
  closed word after each record, as `takes_another` does.

## 8. What the coordinator decides

1. Whether step 1's `wait_ready` is the transport lane's to write or this lane's.
2. Whether the claims of `lead` stay behind `concurrent-reads`, as written here.
3. Which lane has the two decodes of 3.3.
4. The code of a step refused because another read is under way (step 2). Decided: inside the engine
   a refusal of its own name, and at the C doors zenoh-pico's `_Z_NO_DATA_PROCESSED`, which its
   `zp_read` answers where it took nothing (`src/transport/unicast/read.c:140`). The doc of
   `zp_read`, which says `Z_OK` for it, moves with the code.
