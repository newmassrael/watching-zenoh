# The unicast receive and the get: what a pass pays beside the message (lane ucast-lane-1201)

Status: design and first steps, 2026-12-01, on `int-perf-1201` (main with the multicast lane,
`docs/design/multicast-rtt.md`). Scope: the cells where arm W (the pico ABI on the cooperative
engine, the shipped form without `std`) loses to zenoh-pico 1.10.2 over tcp: a received message,
a get and the get's peer, and the tcp `rtt` rows of the Linux matrix (`rtt_p50` 8 B batching on
14.38 us against 12.24, 1.175; batching off 1024 B 1.194; pong cpu per rtt 1.11 to 1.17). The
instruction counts below are the main session's `callgrind` runs of `scripts/pico-compare.sh` with
`PICO_CMP_TRANSPORT=tcp` on `int-perf-1201`, decomposed by this lane from their profiles; the lane
measured nothing itself, and the effect of each step is reasoned from those readings until the
main session reads the arm again (section 5).

## 1. Readings

**A received message** (`subprofile`, a subscriber of a tcp peer, 8 B, callgrind at 1,000
messages a second, each message a batch of its own, net of the idle run): W 4,205.6 Ir against P
4,041.8 (1.04). Both pay one `poll`/`select` and one `recv` a message. W's whole cost is the read
task's pump (`CoopEngine::pump`); one pump call serves about 50 messages on the kept set (244
calls in 12,000 messages), so what follows is the cost of one pass of it a message:

| part of a pass (W) | Ir a message |
|---|---:|
| the datagram dispatched (`UnicastRx::dispatch_datagram`), of which the records' walk 2,047 (the Push read 732, its hand to the subscriber with the callback 983) | 2,384 |
| the wait, a `poll` (`IdleWait::wait`, inclusive) | 309 |
| the pump's own code (`pump` self, with what is inlined into it) | about 450 |
| `memcpy` called by the pump, 4 a message of 136 bytes: the run of ready entries (`QuietPass::ready`, `BoundedVec<WaitOn, 8>`) moved from the wait to the turn | 120 |
| the delivery entered after the turn though the walk handed the sample already (`deliver`, `deliveries::within`) | 85 |
| the faces' due read for the next wait (`faces_due_us`), a walk of the face table, though the next pass waits on the kept set | 76 |
| the clock read twice: the pass's reading (`quiet_now_us`) and the link step's time to the runtime's next timer (`CoopRuntime::time_to_next_timer_us`), which read it before asking a queue that holds none | 57 |
| the session's due read at the release of its lock (`Core::left_due_ms`, 1.06 a message) | 55 |
| the transport's next due after each unit (`TransportTimers::next_due_ms`) | 52 |
| the link's step around the dispatch (`pump_turn`, `stream_link`, `ip_link`, `link_storage`, `recv`) | about 360 |

zenoh-pico pays 2,704 for the frame (`_z_unicast_handle_frame`, its subscriber's callback and the
`malloc`/`free` of the sample among it) and 1,338 around it (`_z_socket_wait_readable` 383, the
transport message's decode, about 260 of its executor). W's dispatch is 320 Ir cheaper than
zenoh-pico's frame; what W loses is the pass around it, 1,822 against 1,338.

**A get** (`opprofile`, net of the paced loop): op W 13,425.6 against P 11,671.7 (1.15), peer W
11,711.1 against 10,165.4 (1.15). On the op side the program's call (`z_get`) costs 4,987 against
3,656 and the read task's handling of the reply and the final 7,928 against 7,472. Of the call:

| part of the get's call (W) | Ir a get |
|---|---:|
| the Request encoded and sent (`send_to`) | 1,994 |
| the leg held in the face's table of pending gets (`hold_leg`) | 638 |
| the door of the pico ABI around the engine's get (`get_door` self 218, `get_options` about 123, `lend_into` about 162, `asked_on_session` about 104, `take` about 62, `wire_key_of` about 54) | about 720 |
| the faces walked for the legs (`next_face_on`, twice) | 252 |
| the selector's parameters read for each get (`param_value`) | 109 |

zenoh-pico's `z_get` spends about 170 outside `_z_query`, and `_z_query` registers its pending
query for 469. Across the asking side's two threads W releases the session's lock 9.7 times a
get, each release reading the session's due anew where an input of it moved (`left_due_ms`, 414
Ir a get on the op side, 128 on the peer), and the read task's pump copies its run of ready
entries 5.5 times a get (164 Ir). On the peer the reply and its final take the face's send place under a critical section
each (`hold_send` 228 self, 374 with the section), the faces are held for each send
(`hold_faces` 212), and `memcpy` costs 493.

## 2. Why

The read task's pass is the multicast lane's loop over a stream: wait on the kept set, step the face
with no look, hand the records in place, deliver, go again. Its cost beside the message is what each
pass carries from one stage to the next and what it reads again although nothing it reads moved:
the run of ready entries is a value of 136 bytes moved four times from the wait to the turn; the
faces' due is read at every pass's end for a wait only a pass gathered under the lock uses; the
runtime's clock is read for a timer queue that holds none; the delivery is entered after a walk that
handed everything it read. Each is a few tens of instructions a message, and together they are
what W pays past zenoh-pico's read task. The get pays the same pass on its read task, and beside it
the door and the issue of a pico ABI get, which no lane has measured apart yet.

## 3. The structure

The pass reads what it needs once, where it needs it, and carries nothing by value it can lend.

- **U1. A quiet pass lends its ready entries.** The pump holds one run (`direct::ReadyRun`) across
  its passes; the kept set's pass (`CoopEngine::pass_on_kept`) and the quiet pass
  (`CoopEngine::quiet_pass`) clear it and write it in place, and answer their reading alone
  (`PassReading`); the pass the turn reads (`QuietPass<'r>`) borrows the run. Made.
- **U2. The faces' due is read only for a wait gathered under the lock.** The pump read it at its
  start and after every pass; the reading is now made where `pump_wait` gathers the wait
  (`CoopEngine::pass_wait_due`), which a pass on the kept set does not, its wait bounded by the
  faces' quiet deadlines. Made.
- **U3. The time to the runtime's next timer reads the clock only where a timer is registered.**
  `CoopRuntime::time_to_next_timer_us` asks its queue first. A link's step asks it after every unit
  (`LinkSession::due_ms`). Made.
- **U4. No delivery entered for a pass that queued nothing.** A Push handed in place
  (`hand_lent_push_held`) calls its subscribers inside the walk; the round, the face changes and
  the listeners the delivery hands out stay empty. A word that every queuer of the delivery sets
  and the delivery clears lets the pass skip `deliver` (the thread word, the owner's
  compare-exchange and the guards of `deliveries::within`). Designed, not made: every queuer must
  set the word, and the delivery's hand-out order for a callback that reads from inside a callback
  (`Self::read_direct`) must not change.
- **U5. The Push's body read where its record lies.** `read_push` copies the decoded `MsgPutView`
  (168 bytes) twice after `read_with` returns it, two `memcpy` of 30 Ir a message (read off the
  shipped library's disassembly: `mov $0xa8,%edx` before each call). The view is to be read into
  the place its caller keeps it. The read is generated code (`out/wz-codecs`), so the change is the
  codec generator's, made with an SCE session.
- **U6. One word for what the session's due is read off.** `Core::left_due_ms` gathers six counters
  (`DueInputs`: the ledger's, the links', the matching's, the ports', the tickers', the
  retractions') at each release to learn whether the due must be read anew, about 46 Ir a release.
  A single epoch every writer of those inputs moves makes the release compare one word. A received
  message releases the lock about once, a get about ten times across its two threads, so this is
  the get's largest single row.
- **U7. The transport's next due held as the lease's is.** `TransportTimers::next_due_ms` runs after
  every unit for the walk's next due: outside a handshake the lease's and the keep-alive's due are
  already a held word (`held_due_ms`), and what remains (the handshake tracker's poll, the
  application's wake, the runtime's timer) moves only on a state change or a timer registered.
- **G1. The get's door, read apart.** The pico door around `CoopEngine::get` costs about 720 Ir
  against zenoh-pico's 170: the options read twice (`get_options`, then `moved.ask`), the key
  lent and resolved (`lend_into`, `wire_key_of`), the session counted (`asked_on_session`). The
  next step is a reading of each against `z_get_with_parameters_substr`, not a change made blind.
- **G2. The issue's walk and its leg.** Two `next_face_on` a get (one to find the face, one in its
  hold to learn none is past it), the leg's row (`hold_leg`: a slot taken, the key's arena share),
  and the selector's parameters parsed for each get whatever they hold (`param_value`, an empty
  list answering at once is the obvious first cut).
- **G3. The reply and its final on one hold of the send place.** The queryable's peer takes the
  face's send place under a critical section for the reply and again for the final
  (`hold_send`, `cs::enter`); a reply the queryable's callback answers inside the request's hand
  can stage both under one.

## 4. Expected effect

| step | a received message (Ir, est.) | a get, op (Ir, est.) | how it is read |
|---|---:|---:|---|
| before | 4,205.6 (P 4,041.8) | 13,425.6 (P 11,671.7) | the main session's runs |
| U1 | about -120: the four 136-byte copies | about -165: 5.5 copies a get | the shipped library's pump holds no `memcpy` of `0x88` bytes |
| U2 | about -75: `faces_due_us` from 12,053 calls to the 244 gathered waits | small | `faces_due_us` calls a message |
| U3 | about -29: one clock reading a message, where the read path registers no timer | small: whether the get's three readings a step are this one is not read | `now_us` calls from the link's step |
| after U1 to U3 | about 3,980 (0.985) | about 13,260 (1.14) | |
| U4 | about -85 | about -90 | |
| U5 | about -60 | about -60 (the reply's read) | |
| U6 | about -40 | about -370 | `left_due_ms` a release |
| U7 | about -40 | about -40 | |
| G1 to G3 | | up to about -900 (the door 550, the walk 200, the send place 150) | per-function tables of `opprofile` |

The tcp `rtt` rows pay a received message on each side of the trip; at about 0.25 ns an
instruction on the bench host U1 to U3 take some 55 ns off each hop, so they do not close the
2 us of the 8 B row alone. What the rows lose beyond the instructions (the read task's wake, the
`send` of the pong under the face's send place) is read by `perf` in section 5, not reasoned.

## 5. Re-measure

- `env PICO_CMP_TRANSPORT=tcp bash scripts/pico-compare.sh subprofile 8 12000 10000`: a received
  message, Ir and its `strace`, against 4,205.6.
- `env PICO_CMP_TRANSPORT=tcp bash scripts/pico-compare.sh opprofile`: the get, op and peer, against
  13,425.6 and 11,711.1; its `report.txt` holds the per-function tables G1 to G3 are read from.
- `env PICO_CMP_PERF_TRANSPORTS=tcp PICO_CMP_PERF_WORKLOADS=rtt bash scripts/pico-compare.sh perf 3 8,64,1024`.

## 6. Tests

| step | test | red when |
|---|---|---|
| U1 | `engine::direct::kept_wait::a_quiet_pass_lends_the_entries_its_wait_found_ready` | the pass the turn reads holds the run of ready entries by value again |
| U2 | `tests::listen_host::a_pass_on_the_kept_set_reads_no_due_of_the_faces` | the pump reads the faces' dues at a pass whose wait is not gathered (CONTROL: the run went on the kept set) |
| U3 | `runtime_impl::tests::the_time_to_the_next_timer_reads_no_clock_where_none_is_registered` (`wz-runtime-coop`, `alloc`) | the clock is read before the timer queue is asked (CONTROL: a registered timer's time is the deadline less the clock) |
