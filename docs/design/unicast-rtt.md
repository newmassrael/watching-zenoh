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
- **U4. No delivery entered for a pass that queued nothing.** In a build that keeps no round, what
  a delivery hands out is announced by a word its queuer sets under the session's lock before the
  queuer's own delivery: a listener's verdict (`matching_owed`), a change of the faces
  (`FacePlane::owed`), a declaration watch's event (`DeclWatches::owes`), a get that ended
  (`gets_ended`). `CoopEngine::deliver` reads them first (`CoopEngine::owes_delivery`) and enters
  nothing where none is set; a Push handed in its walk sets none. A word another thread sets after
  the read is handed out by that thread's delivery. A build with a round enters as before. Made.
- **U5. The Push's body read where its record lies.** `read_push` copies the decoded `MsgPutView`
  (168 bytes) twice after `read_with` returns it, two `memcpy` of 30 Ir a message (read off the
  shipped library's disassembly: `mov $0xa8,%edx` before each call). The view is to be read into
  the place its caller keeps it. The read is generated code (`out/wz-codecs`), so the change is the
  codec generator's, made with an SCE session. Left to that session.
- **U6. One word for what the session's due is read off: not made.** Read again, `left_due_ms`
  already compares a value of six counters that are each one field, and reads the due anew only
  where one moved (`DueInputs`); a release of a get moves the ledger, so the 46 Ir a release are
  mostly the due read anew, which one epoch word would not save. An epoch every writer moves
  crosses three crates for some 20 Ir a release; it waits for a reading that shows the gather, not
  the reading, is what a release pays.
- **U7. The transport's next due: not made.** `TransportTimers::next_due_ms` already reads the
  link's held due word outside a handshake; its 52 Ir are the handshake tracker's look at the
  machine's state, that word and the application's wake. Nothing in it is read again needlessly.
- **G1. The get's door, read.** The pico door around `CoopEngine::get` costs about 870 Ir inclusive
  of its own (`get_door` 218 self, `lend_into` 162, `get_options` 123, `asked_on_session` 104,
  `take` 62, `wire_key_of` 54) against zenoh-pico's 170 outside `_z_query`. No row of it is a
  copy or a walk a change can take out whole: it is the moved options' adoption, the session
  counted for its close, the key resolved to its wire form and the get's place filled. Its next
  step needs a reading at the instruction level (callgrind with `--dump-instr=yes` on the door).
- **G2. The issue's walk and its leg.** Made: the faces a get asks are found in one walk of the
  places, each read once for its link, its reach and its id (`Core::next_face_on`), where each
  call walked for the least face up and again for its reach; and an empty parameter list answers
  at once (`selector_params::param_value`), where the split and the trim of the separators cost a
  get 109 Ir for the consolidation's time range. Not made: the leg's row (`hold_leg`, 638), a slot
  of the pending gets taken and the key's arena share.
- **G3. The send places an operation holds.** Made: the hold of the faces' send places
  (`CoopEngine::hold_faces`) tries the rows a read walks and no further. It tried every row the
  table made, a critical section each: on a peer with one face and room for ten, a get's reply and
  its final tried 22 places. The reply and the final in one hold of the send place, as designed,
  saves two tries after that and is not made.
- **G4. A query's calls pinned into rows left unwritten.** The queryables a query reaches were
  pinned into a static table (`BoundedVec` of `MAX_QUERYABLES` calls) its empty value wrote whole
  (`memset` of 808 bytes) and moved whole into the calls' walk (`memcpy` of as many). They now go
  into `bounded::PinnedCalls`, lent to the walk, and `SessionTables::pin_queryables` takes any
  `PinRoom`, as the subscribers' pin does since the multicast lane's R6. Made.
- **G5. The room a held reply is handed from.** `HeldReply::room` is made on the stack at each
  delivery of ended gets; its rows (`BoundedVec<u8, HOLD_ROW_BYTES, Static>`, a `heapless::Vec`)
  are written whole by the empty value, a `memset` of 1,306 bytes (92 Ir) a get on the asking
  side. The cure is G4's, rows written only as bytes are put, for the static policy's byte rows;
  it changes `bounded::Static`'s sequence, which every static table holds, and is not made here.

## 4. Expected effect

| step | a received message (Ir, est.) | a get, op (Ir, est.) | its peer (Ir, est.) | how it is read |
|---|---:|---:|---:|---|
| before | 4,205.6 (P 4,041.8) | 13,425.6 (P 11,671.7) | 11,711.1 (P 10,165.4) | the main session's runs |
| U1 | about -120: the four 136-byte copies | about -165: 5.5 copies a get | about -160 | the pump holds no `memcpy` of `0x88` bytes |
| U2 | about -75 | small | small | `faces_due_us` calls a message |
| U3 | about -29 | small | small | `now_us` calls from the link's step |
| measured after U1 to U3 (main session) | 3,930.7 (P 4,035.4, 0.97) | 13,161.6 (P 11,666.7, 1.13) | 11,451.8 (P 10,163.1, 1.13) | |
| G3 | | about -110: 11 tries to 2 | about -540: 22 tries to 4 | `hold_send` calls a get |
| G4 | | | about -177: the `memset` and the `memcpy` of 808 bytes | `memset` and `memcpy` callers in `hand_request` |
| G2 | | about -250: `next_face_on` 252 to about 100, `param_value` 109 to a few | | the issue's callees |
| U4 | about -85 | about -60 | about -80 | `deliveries::within` calls a pass |
| after these (est.) | about 3,850 (0.95) | about 12,750 (1.09) | about 10,650 (1.05) | |
| G5, U5 (not made) | -60 | -150 | -60 | |
| `hold_leg`, the door (not made) | | up to about -1,000 | | |

The get is not at zenoh-pico's count after the steps made: about 1,100 Ir a get remain on the
asking side and about 500 on the peer. The rows left are G1's door, the leg's row and G5's room on
the asking side, and on the peer what remains of the queryable's hand (`hand_request`) and of the
reply's encode, which section 1 does not decompose yet.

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
| G3 | `tests::listen::an_operation_tries_the_places_of_the_walked_rows_alone` | an operation's hold tries the place of a row past those a read walks (CONTROL: the table keeps such rows; the client's place is held) |
| G2 | `selector_params` tests (`an_empty_list_holds_no_key`), the get and link-set tests of `wz-capi-coop` | an empty list answers a key; a get asks a face out of its reach or skips one in it |
| G4 | `query::pinned::tests::a_querys_pin_takes_every_queryable_it_reaches_in_one_hold` (its last pin) | a pin into `PinnedCalls` takes other rows than a pin into a table |
| U4 | `tests::direct_receive::a_read_that_handed_its_records_in_its_walk_enters_no_delivery` | a read whose Pushes were handed in its walk enters a delivery (CONTROL: one ask a read, the batch heard) |
