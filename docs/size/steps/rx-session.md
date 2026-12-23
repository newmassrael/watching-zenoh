# The receiving session: the wake-up and the declaration tables

Status: map, 2026-12-23. Two steps are made, on a branch: one-read 4a (2.2)
and rxs-W3 (2.4).

The cell is what a session pays to take in what its peer sent: a Push, and a declaration or an
undeclaration of the peer's. It is split on two axes. The first is what every wake-up costs before
and around the message: the turn of the session and the read of the link. The second is what a
received declaration costs in the session's tables. The decode of the messages is DEC's
(`docs/size/steps/dec.md`), and section 5 says how much of this cell it reaches.

This note maps the cell and names the steps. Axis 1's turn is already designed in
`docs/design/one-read.md`. This note takes that row over and reads its lines again against the
figures below. It does not write it again.

## 0. Where the figures come from

Instructions are Callgrind's, measured by the measuring lane on 2026-12-22. The core is at
`fc4d44604c0` and zenoh-pico at 1.10.2 (`6a881c21dad1`, the core's submodule). The run is the
deterministic simulator: two sessions in one process, and only the receiving session is counted.
Each figure is `(n_hi - n_lo) / (hi - lo)` over two run lengths.

- wz is the all-doors library, read line by line from its own line tables.
- zenoh-pico is the simulator's pico arm. That harness is not `scripts/pico-compare.sh`'s, so its
  figures are not that script's.
- The reference implementation gives layer sums only.

Layers are cut by function and file rules. A few hundred instructions can move between layers by
the rule; the sums cannot. Lines of wz are of the worktree's base, `c2975fdaa81`.

## 1. The cell

| case | wz | reference | zenoh-pico | wz / pico |
|---|---:|---:|---:|---:|
| receive/8, a Push of 8 B | 5,190 | 3,669 | 3,659 | 1.42 |
| decl/pub, a publisher's declaration | 7,013 | 4,631 | 2,149 | 3.26 |
| decl/sub, a subscriber's declaration | 12,118.5 | 8,238 | 3,853 | 3.15 |
| decl/qbl, a queryable's declaration | 11,850 | 9,004 | 3,825 | 3.10 |
| undecl/pub | 6,505 | 3,541 | 1,914 | 3.40 |
| undecl/sub | 11,428 | 7,580 | 3,451 | 3.31 |

The layers, wz (by file) / zenoh-pico:

| layer | receive/8 | decl/pub | decl/sub | undecl/sub |
|---|---|---|---|---|
| link read | 1,247 / 149 | 1,247 / 98 | 1,784 / 145 | 1,784 / 145 |
| batch and frame head | 289 / 237 | 269 / 237 | 453 / 474 | 515 / 474 |
| message decode | 76 / 473 | 484 / 323 | 1,032 / 652 | 1,148 / 663 |
| dispatch: turn, session, locks, clock | 2,878 / 1,038 | 3,604 / 755 | 4,650 / 1,022 | 4,587 / 954 |
| tables: keys, matching, declarations | 177 / 552 | 1,011 / 187 | 3,593 / 732 | 2,836 / 643 |
| callback | 111 / 172 | 14 / 0 | 14 / 0 | 14 / 0 |
| memcpy, memset, alloc | 127 / 601 | 157 / 220 | 269 / 431 | 221 / 212 |
| harness | 285 / 437 | 227 / 329 | 323 / 397 | 323 / 360 |

**Per message and per wake-up.** A run over real sockets (145 messages to a batch) gives the
receiving thread 145.8 Ir a message for wz and 568 for the reference. Solving the two forms for a
fixed cost F per batch and a cost m per message gives wz m ~ 111, F ~ 5,080, and the reference
m ~ 546, F ~ 3,120. This is an estimate that joins two harnesses. It says that wz wins per message
and loses per wake-up. The losses are the dispatch layer and the link read, which every wake-up
pays, and the tables, which every declaration pays.

## 2. Axis 1: the turn of a wake-up

### 2.1 zenoh-pico's read

A peer's read task:

1. `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(void *ztu_arg, _z_executor_t *executor) {`
   checks the state and the mode.
2. A peer waits on its sockets: `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_wait_peer_event(_z_transport_unicast_t *ztu) {`,
   by an iterator over the peers (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `static bool _z_unicast_wait_iter_next(_z_socket_wait_iter_t *iter) {`).
3. `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _zp_unicast_process_peer_event(_z_transport_unicast_t *ztu) {` takes
   the peers' mutex once. For each pending peer, `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static int _z_unicast_peer_read(`
   reads the socket into the transport's one buffer
   (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `read_size = _z_link_socket_recv_zbuf(ztu->_common._link, &ztu->_common._zbuf, peer->_socket);`)
   and takes the length.
4. `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(` views the batch where it lies
   (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `zbuf = _z_zbuf_view(&ztu->_common._zbuf, to_read);`), decodes and handles each
   message, and moves the read position.
5. The buffer is reset and the mutex let go
   (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_transport_peer_mutex_unlock(&ztu->_common);`).

Measured, self Ir an op:

| case | read_task_fn | process_messages | wait_iter_next | mutex lock + unlock |
|---|---:|---:|---:|---:|
| receive/8 | 84 | | | 118 + 80 |
| decl/pub | 84 | 61 | 52 | 81 + 57 |
| decl/sub | 105 | 122 | | 155 + 103 |

`_z_executor_spin` adds 62 in decl/pub. What zenoh-pico pays around a message is about 500 of
its 1,038 in receive/8. The rest of its dispatch is `_z_unicast_handle_frame` (108) and
`_z_handle_network_message`.

### 2.2 wz's turn, body by body

receive/8, self Ir an op, with the lines that carry the most:

| body | where | self | the lines |
|---|---|---:|---|
| `zext_session_step` | `wz-capi-pico/src/session_step.rs:103` | 200 | the door, the report, the drive thread |
| `step_reported` closure | `session_step.rs:154` | 210 | :154 34, `due_word.rs:75` 18, atomics |
| `Session::pump` | `wz-capi-coop/src/engine/direct.rs:10488` | 330 | :10683 28, :10488 26, :10534 16, :10748 16 |
| `Session::seat_wait` | `direct.rs:11726` | 726 | `due_word.rs:75` 38, atomic 34, compares 50, `faces/wait.rs:388` 24 |
| `AppWaits::wait_ready` | `wz-runtime-coop/src/app_link.rs:1420` | 176 | the found entries swapped to the front, :1432 |
| `to_front` | `app_link.rs:1259` | 124 | each entry asked by its mark, or of the table where no mark answers |
| `Session::row_turn` | `direct.rs:12677` | 340 | atomics 39, `due_word.rs:75` 12, :12677 11 |
| `Session::rows_due_us` | `direct.rs:12636` | 156 | :12652 16, :12636 14, `due_word.rs:75` 12 |
| `OnUnit` take_input | `wz-runtime-coop/src/session_drive.rs` | 195 | `thin_call.rs:74`, :86 |
| `DirectSink::walk_lent` | `direct.rs:2570` | 391 | `push/repeats.rs` 48, `sink.rs:187` 16 |

These bodies come to about 2,850, against zenoh-pico's 500 around the message. Read line by line,
the gap is not in any one line. It is in how often the same facts are read:

- The rows' due words are read in `seat_wait`, again in `rows_due_us`, and again in
  `row_turn`'s `step_due` (`due_word.rs:75` appears in all three, and in `step_reported`).
- The wait's entries are gathered from the rows (`seat_wait`), then passed over once more for
  their marks (`to_front` under `Found::pending`), and the link is asked again by its read.
- The step's door and its report read the clock and the dues once more.

zenoh-pico reads a peer's state once, under one mutex, and reads its socket where the wait found
it ready.

`docs/design/one-read.md` section 3.1 cuts the same turn into five lines, measured on the putting
session's step. Its target is a step with input at 1,175 and a step that finds nothing at 685,
against 3,689 now. Section 5 of that note lists the bodies that go. Steps 1 and 2 are made (the
wait that says what it found is `AppWaits::wait_ready` with `to_front` as they stand), and step 3
was taken back. Two steps are left:

- **one-read step 4**: the receive answers its unit; `OnUnit` and its closure go. Its first part,
  4a (row `one-read-4a`), is made: a take reads on from every unit its link holds whole, whatever
  the unit called, and `EventSink::runs_on`, `DirectSink::loud` and `AfterRecord` go. A
  callback's time inside a take is paid as zenoh-pico pays it: its read handles what one receive
  left with no reading of the clock between (`vendor/zenoh-pico/src/transport/unicast/read.c` @
  `zbuf = _z_zbuf_view(&ztu->_common._zbuf, to_read);`), and the run that holds the take is
  bounded (`RUN_UNITS`).
- **one-read step 5**: the turn in one loop. `seat_wait`, `row_turn`, `rows_due_us`,
  `step_due`, `step_owed`, `walk` and `walk_read` become the pump's one loop, which reads
  each row's word once.

Read against the figures above, they reach receive/8's dispatch layer as follows (estimates, not
measured):

| step | bodies it takes | receive/8 Ir now | after |
|---|---|---:|---:|
| one-read 4 | `OnUnit` take_input 195 | 195 | ~60 |
| one-read 5 | `seat_wait` 726, `row_turn` 340, `rows_due_us` 156, `pump` 330, `step_reported` 210, `zext_session_step` 200 | 1,962 | ~700 |

That is about -1,400 a wake-up, which leaves dispatch at about 1,550 against zenoh-pico's 1,038.

The wait over the application link (`wait_ready` 176, `to_front` 124) reads the transport's
marks with no lock first (`app_link.rs:1296`, `:1372`), and asks the table only where no mark
answers. Its 300 is a pass over the entries the seat gathered: the measured session is a peer
that listens, so its read is the rows' form and not `one_face_wait` (`direct.rs:10597`). Step 5
gathers the entries once a pass, which is where this shrinks. It is not counted above.

`walk_lent` (391) is the hand-out of the message. `docs/design/rx-per-message.md` found it
level with zenoh-pico's hand-out (925 against 918) and it is not this axis.

### 2.3 Over sockets: the wait a full read leaves

The simulator's figures have no socket wait. Over sockets, `docs/size/steps/rx-path.md` section
4.2 (row `RX-2`) keeps a stream's `more` from a read that filled its room until the link is read
again, so the turn reads the next frames before it waits, and one `poll` a pass goes. It is judged
on the waits and the kernel cycles a message, not on this cell's instructions, and it is a step of
this axis.

### 2.4 The fixed share, covered body by body

**A step, not a message.** A put of receive/8 is two steps of the receiving session, one that
finds the batch and one that finds nothing, so each body of 2.2 runs twice in it: `seat_wait` is
363 a step, `zext_session_step` 100. The fixed cost of section 1, 5,080 against the reference's
3,120, is over both. zenoh-pico's is not solved, as it has no figure over a batch. Of the 1,960
between them 1,521 is the measured difference of receive/8, and 435 is the message cost wz does
not pay (111 against 546), as good as the two harnesses joined.

**The cells these steps have to win.** Measured; the last column is what is to go.

| cell | wz | reference | to go |
|---|---:|---:|---:|
| undecl/pub, once the declaration lane's first step is in | 5,588 | 3,541 | 2,047 |
| warm open, second session | 34,712 | 32,533 | 2,179 |
| recover, second session | 1,319,589 | 828,118 | 491,471 |
| receive/8, instructions | 5,186 | 3,669 | 1,517 |
| receive/8, L1 misses | 242.3 | 227.7 | 14.6 |

The first estimates of one-read 4 and 5 and the link's steps take 1,912 of undecl/pub, which is 135
short. An estimate is not a margin, so each step is given a target that leaves a fifth over what is
to go. A put of receive/8, estimated and aimed at, not measured:

| body | now | step | first estimate | target |
|---|---:|---|---:|---:|
| `seat_wait`, `row_turn`, `rows_due_us`, `pump`, `step_reported`, `zext_session_step` | 1,962 | one-read 5 | 700 | 450 |
| `walk_read` | 119 | one-read 5 | 60 | 30 |
| `OnUnit` take_input | 195 | one-read 4 | 60 | 0 |
| the link read's layer | 1,247 | rxs-L1 | 700 | 500 |
| `wait_ready`, `to_front` | 300 | rxs-L2 | 180 | 150 |
| taken, of 3,823 | | | 2,123 | 2,693 |

At the targets undecl/pub is about 3,100, if a declaration's wake-up falls by as much more as a
put's. A step that comes out over its target says what of the rest it leaves to which row. In the
warm open the six bodies and `wait_ready` are 9,637, so a cut of 23 % closes it; the target is 77 %.

**A step that finds nothing.** The reference's usual one is 873 in the open's settle and 364 in the
recover. wz's was 1,460 where the pass turned the rows, 1,168 where it ended at the wait, and 3,170
while a lost link waited to be dialled again.

**What rxs-W3 measured**, at `d93ec7c8d69` against main at `6a5fb28f9dd`, second session:

| what | main | rxs-W3 | reference |
|---|---:|---:|---:|
| a step in the open's settle | 1,459 | 1,224 | 873 |
| a step before the time to dial again | 3,169 | 1,050 | 364 |
| a step after a message | 1,168 | 1,190 | 977 |
| the recover | about 3,485,000 | 1,319,589 | 828,118 |
| receive/8, instructions | 5,186 | 5,302 | 3,669 |
| receive/8, L1 misses | 242.25 | 270.25 | 227.7 |
| receive of 1,024 B, L1 misses | 260 | 285 | 246 |

The recover's steps stay in number, 1,122, as the program makes one each millisecond, so it still
loses; it breaks even at about 623 a step. **Receiving got worse**, by 116 instructions and by 28 and
25 misses, in `pump` and `row_turn`, which grew. These bytes and lines are owed: one-read 4 and
rxs-L1 are judged on giving them back as well as on their own targets, from main's 5,186 and 242.25
and not from the figures here.

- **Before the time to dial again.** The end of a lost link stood until the next link was placed,
  and each pass that found it standing looked at the face's life. A row with no link was also owed
  a turn in which nothing could be done. In 50 steps before that time the engine made 50 passes over
  the rows, 50 looks, 50 turns of the session and 150 holds of its lock; with rxs-W3 it makes none
  (`a_step_before_the_time_to_dial_again_turns_no_row_and_holds_nothing`). A row's next look is its
  life's time, which its due holds alone.
- **Links up.** A program that moves the clock rings the session's wake at each move. The step's
  look found that wake ready and had the rows turned for it. With rxs-W3 a look of no time that
  finds the wake alone ends there: the dues were read by the moved clock as the look was gathered.

| what | step | from | to | how it is known |
|---|---|---:|---:|---|
| a look or a turn with nothing due | rxs-W3 | 3,169 and 1,459 | 1,050 and 1,224 | measured |
| four passes over the wait's entries | rxs-L2 | 1,224 | ~1,110 | estimated |
| the seat, the pump, the door and the report in one loop | one-read 5 | ~1,110 | 500 | target |

**Tried and left out.** A dial's answer waited on by name cost +1 a settle step and +12 a dialling
one; the due handed from the wait to the report cost +30 and +25 and saved 48 in the steps that end
at the wait. Neither deletes an old body. The bookkeeping's own due rested on the settle's steps
serving the session, and those take no lock.

**Step rxs-L2.** A wait of the program's transport passes over its entries four times where one
pass answers: `AppWaits::bound` asks whether any is another stack's, `Found::pending` whether
any waits for room, `to_front` which are ready, and `AppWaits::wait_ready` again which are
another stack's. The seat puts the entries, so it can say both facts as it puts them. An entry of
another stack's is still answered ready, and still bounds the wait at a look.

**Order.** rxs-W3, then one-read 4 and one-read 5, which needs 4. rxs-L1 and rxs-L2 are in the
transport lane's files and wait for none. Over sockets there is no ring and no `AppWaits`, so
those two take nothing there. The same bodies turn a declaration: decl/pub's `seat_wait` and
`row_turn` cost what receive/8's do.

### 2.5 A step that finds nothing ends at two words (IDLE-1)

A program that steps its session calls the step each millisecond. The step that finds nothing costs
1,050 to 1,224 with rxs-W3, for a wait gathered, an entry found or not, and the rows' dues walked
again for the report. The step needs two answers, and each has one owner:

- **is there something to read**: each link's bit in its transport's ready word (`ReadyWord`). The word
  is the transport's and other sessions share it, so a session asks the bits of its own links and
  ports, one load each;
- **when is the earliest due**: the session's due word (`SessionDue`), widened from the session's
  own due to the earliest of the session's, the rows' and the links'.

A fact of the session that is neither, a lost link's end, a buffer that came free, the router's
rouse, a row's owed parts, input its read took and left, is work owed now: the function that writes
it lowers the due to now, as a chain staged beside the read does already.

With no bit up and the earliest due later than now, the step ends: no seat, no row, no entry, and its
report is that due less now. No copy is kept of either answer.

**Who writes a due today, and whether it passes the session's word.**

| due | written by | outside the seat | passes the word | in IDLE-1 |
|---|---|---|---|---|
| the session's own: ledger, timers, tickers, ports, router tick | each hold's let-go (`SessionDue::leave`) | yes, under the session's lock | yes, as a store that also raises it | lowers it |
| a row's life | `arm_life`, and a look owed at once | slot holder | no | moved to the door |
| a row's pump | `arm_pump`, `arm_pump_earlier`, `RowWake::arm`, a chain staged beside | yes | no | moved to the door |
| a link's lease, keep-alive and handshake | `DueWord::rearm`, `lower`, `hold`, in the row's word | yes: a paced send, the application's wake | no | the row's lend carries the session's word, lowered after the row's |

The door is one function that takes the entry and the session's word. The entry's field is private,
so a write that skips the word does not compile.

**The rule.** It is the link word's own (`due_word`), used once more:

- a nearer due lowers the word; a later one, or one withdrawn, leaves it. The word may be early and is
  never late;
- it is raised only by a read whose word came: the read marks the word as being read, counts every due
  again, and holds the earliest. A lowering made meanwhile takes the mark away, and the hold then
  leaves the word to be read anew. A compare with the value read is not enough: a due nearer than the
  new earliest and later than the old one changes nothing in the word and would be lost;
- a writer writes its due first and the word after. The session's own needs no fence: the read counts
  it under the lock the writer held. A link's due, written with no lock, needs a sequentially
  consistent fence between the two in a build of threads, and the reader one after its mark; a build
  of one thread has neither.

An early word costs one step that counts again. The link's word is early in the same way today.

**Who does not end there.** A session with an entry no bit stands for: a socket or an event polled at
a look, a port asked at each step, a group whose input is no entry, a row lent to another read.

**No input is lost between the two.** A bit is raised and lowered only under the table's lock: raised
in the hold that wrote the input, lowered in the hold whose read left the link with nothing. So at
the end of each hold it says what the queue says, and no lowering covers input that came beside the
read. The look takes no lock: it sees the bit, and what was written before it, or it runs before the
raise and the next step sees it. No waker has to be kept for that. A sleeping read does not rest on the
look: it keeps its waker under the same lock. An end stands in the bit until the link is let go of, a
port's bit stands while a connection waits on it, and a link of the shared bit is always marked and
costs a read.

**The step that reads gathers no wait either.** `row_wait` reads what the last read told, so input
that came since is found only by asking every entry. It asks the link's bit instead, by the link's own
`holds_input`, and a marked link is `FaceEntry::Holds`, which ends the walk with no wait. A port is
asked only where its bit is up. A group's input has no bit, and such a session gathers its wait as
today. A socket of the system has no bit: its row answers as today, and its cost is to be measured,
since the question alone must not cost it.

**The clock.** A due is compared as an absolute time, so a clock that goes back leaves every due
unserved until it catches up, with or without this step. `ClockSource` promises that it does not:
POSIX reads `CLOCK_MONOTONIC`, Windows the performance counter, Zephyr a 64-bit tick, and the
program's time base is held from going back. The FreeRTOS clock breaks the promise: it reads a 32-bit
tick and does not widen it, so it returns to zero after 49.7 days at 1 kHz. That is a defect of the
clock, repaired there.

**What goes.** `rung_alone`; the program clock's ring as an entry the wait finds; the walk of
`rows_due_us`; the entries kept from one idle wait to the next (`kept_ms`, `keep_beside_faces`)
for a session that ends here; the `quiet` flag handed through the wait.

**A step that finds nothing, counted.** Estimated, session 2:

| part | instructions |
|---|---:|
| the program's own tell of the time | 65 |
| the door | 100 |
| the drive's step and the report | 105 |
| the clock | 21 |
| two loads, the word's mark taken off, two compares | 30 |
| together | 321 |

A nearer write costs a load and a compare more, about 6; a receive makes about four, so about 25 an
operation on the steps that do work.

| case, session 2 | measured | expected | reference | |
|---|---:|---:|---:|---|
| recover | 1,319,589 | 498,000 | 828,118 | wins; breaks even at 623 a step |
| settle | 135,104 | 45,200 | 97,711 | wins |
| warm | 34,730 | 30,400 to 30,650 | 31,651 | 3 to 4 %, inside the error of the estimate |
| receive/8, the idle step | 5,302 | about 4,430 | 3,669 | not alone |
| and no wait in the step that reads | | about 3,780 | 3,669 | not alone |
| and the link's bytes read once (one-read 4 and 5, rxs-L1) | | about 3,320 | 3,669 | wins |

**Proved by**, each red on the engine without its part: a step after each kind of fact does its work; a
due that comes is served in the step it comes; a due lowered beside the count is not lost (the model
checker, red with the hold made a store, and red with the value compared in place of the mark); a
session with a socket never ends here; no row is reached and nothing is held by 50 such steps.

## 3. Axis 1: the read of the link

### 3.1 What the simulator's wz reads through

In the simulator, wz's link is the program's own transport, the application link. A received
batch passes through:

1. the program's call, `AppLinkTable::received_meta` (`wz-session-core/src/app_link_table.rs:2266`,
   112), which checks the link and copies the bytes into the link's ring (`:742` to `:746`);
2. the wait over the transport's table (`Found::pending`, `to_front`, 2.2), which takes the
   table's lock only where no mark says the link is ready (`app_link.rs:1372` to `:1381`);
3. the stream's read, `stream_try_read` (`wz-runtime-coop/src/erased_socket.rs:1806`, 107), which
   copies the ring into the stream buffer (`take_into`, `app_link_table.rs:778`);
4. the framing, `StreamFlow::receive` (`wz-runtime-coop/src/stream_link.rs:3509`, 228 self), which
   finds the batch and lends it.

That is two copies of every byte and two holds of the transport's table a batch. zenoh-pico reads
its socket into its one buffer and views the batch where it lies (2.1, steps 3 and 4). Its
layer is 98 to 149, with the harness's copy (`detsim_sim_in`, 154 to 196) counted as harness on
its side.

The like-for-like comparison is therefore wz's 1,247 against zenoh-pico's 149 plus its harness's
copy, about 350.

### 3.2 Over sockets

A link over a socket has no ring: `stream_try_read` reads the socket into the stream buffer.
That is the read the real-socket figure (145.8 Ir a message) runs. The simulator's figure is the
application link's.

### 3.3 The structure

**Step rxs-L1.** A stream link of the program's transport takes the program's bytes into the
room of the link's stream buffer, where the framing reads them. The ring keeps only what does not
fit, and a datagram, whose bounds it keeps. This is one copy, as zenoh-pico's read is.

The constraint is the one `StreamFlow::receive` states: a lent batch is not written under. So
bytes the program hands while a batch is lent go to the ring, and the next receive takes them as
today.

- Deletes: the ring's copy for a stream link with room (`RxRing` push and `take_into` on that
  path).
- The files are the transport lane's (`app_link.rs`, `app_link_table.rs`), as one-read step 1's
  are (`one-read.md` section 8, question 1).
- Estimate: receive/8 link read 1,247 to ~700. Not measured.

## 4. Axis 2: the declaration tables

### 4.1 zenoh-pico's received declaration

`vendor/zenoh-pico/src/session/rx.c` @ `case _Z_DECL_SUBSCRIBER:` hands a subscriber's or a queryable's declaration to
`vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_process_declares(_z_session_t *zn, const _z_n_msg_declare_t *decl,`:

1. It resolves the key from the wire
   (`vendor/zenoh-pico/src/session/interest.c` @ `if (_z_get_keyexpr_from_wireexpr(zn, &key, decl_key, peer, true) != _Z_RES_OK) {`).
2. Under the session's mutex, it finds or registers the remote declaration in a list
   (`vendor/zenoh-pico/src/session/interest.c` @ `_z_declare_data_t *prev_decl = _unsafe_z_get_declare(zn, msg.id, decl_type);`).
3. It collects the session's own interests whose key and flags meet the declaration
   (`vendor/zenoh-pico/src/session/interest.c` @ `__unsafe_z_get_interest_by_key_and_flags(zn, flags, &key, decl->_interest_id);`).
4. It lets the mutex go and calls each interest's callback
   (`vendor/zenoh-pico/src/session/interest.c` @ `_Z_RC_IN_VAL(intr)->_callback(&msg, peer, _Z_RC_IN_VAL(&_Z_RC_IN_VAL(intr)->_arg));`).

A write filter is such an interest. Its callback
(`vendor/zenoh-pico/src/net/filtering.c` @ `static void _z_write_filter_callback(const _z_interest_msg_t *msg, _z_transport_peer_common_t *peer, void *arg) {`)
adds or drops one target `(id, peer)` in the filter's own list
(`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_push_target(ctx, peer, msg->id);`). Its state is "no target and no
local target"
(`vendor/zenoh-pico/src/net/filtering.c` @ `ctx->state = (ctx->targets == NULL && ctx->local_targets == 0) ? WRITE_FILTER_ACTIVE : WRITE_FILTER_OFF;`).
The work is per filter met, not per filter held.

Measured: `_z_interest_process_declares` 1,014 with what it calls (decl/sub), of which
`_z_keyexpr_forward_intersects` is 208. A key declaration costs `_z_register_resource` 512
(decl/pub), and its undeclaration costs `_z_unregister_resource` 396.

### 4.2 wz's received declaration

decl/sub, self (with what it calls):

| body | where | self (incl) |
|---|---|---:|
| `lend_view::<DeclareView>` | `wz-session-core/src/network_message/pull.rs` | 445 (3,257) |
| `SlotObserverOf::dispatch_declare_record` | `wz-session-core/src/slot_observer.rs:1944` | 405 (1,782) |
| `SessionState::publish_verdicts_at` | `wz-capi-coop/src/engine.rs:12868` | 410 (1,713) |
| `wz_keyexpr_match::relate` | `wz-keyexpr-match/src/lib.rs:166` | 343 (804) |
| `keyexpr_walk` | generated, `out/wz-keyexpr-match/keyexpr_walk.rs` | 304 (461) |
| `DirectSink::declare` | `direct.rs` | 270 |
| `from_utf8` | the standard library | 243.5 |

The dispatch (`declarations_of_record`, `slot_observer.rs:2330`) relates the declared key with
the session's own write filters, to decide whether it moves them. Where it does,
`self.matching.wrote()` moves the faces' count of writes. That count is an input of the verdicts
(`PlanInputs::written`, `engine.rs:7905`).

The hold's let-go then publishes the verdicts (`publish_verdicts_at`, `engine.rs:12868` to
`:12937`). This judges every kept write filter again (`tables.judge_filter`). The judgement
(`session_tables.rs:7457`) reaches `peers_answer` (`:7391`), whose kept answer is keyed by the
count of writes (`:7399`). That count has just moved, so each filter asks the peers' declarations
again (`declares_asked`, `declares_at` or `matching_declares`), and each of those relates keys.

So one received declaration relates its key with the filters once at the dispatch, and then every
filter with every declaration of the peers. zenoh-pico relates it with its interests once and
moves one target.

### 4.3 The structure

**Step rxs-T1.** A write filter keeps the count of the declarations that meet it, as zenoh-pico's
keeps its targets.

- The dispatch's relate, which is made already, moves that count for each filter it meets: plus
  one for a declaration, minus one for an undeclaration of one it counted, and every count of a
  face's declarations when that face goes.
- A verdict is read off the counts. `publish_verdicts` writes the words of the filters whose count
  crossed zero.
- One relate is made per declaration and filter met, and none per filter held.

The same walk is the let-go's replacement, `docs/size/steps/let-go-verdicts.md` (rows `LG-1`,
`LG-2`, lane `one-owner-1218`), which is judged on bytes. It keeps the walk and the judge, and it
makes them one: one mark, one walk, one judge, and `WriteFilterRow::verdict` deleted (LG-2).
rxs-T1 comes after LG-2 and changes what that one judge reads: counts, not a relate of every
declaration.

Deletes:

- the filter's walk of the peers' declarations in `peers_answer` (`declares_asked`,
  `declares_at` and `matching_declares` as a filter's answer);
- the walk of every kept row in `publish_verdicts_at` for a declaration (the walk stays for what
  moves every filter at once: a link's coming and going, a change of reach, the open).

The counts are kept per face, so a face's going takes its counts off in the one walk of that face's
declarations that its going makes already.

Estimate: decl/sub, decl/qbl and undecl/sub tables -1,200 to -1,500 each. That is
`publish_verdicts_at`'s 1,713 to a write of the words met, and `relate`'s calls from the
judgement. Not measured.

**Step rxs-T3, withdrawn.** It was to relate two keys with no wildcard by their length and bytes, read
off a bit kept with each key. The general relate already ends at the first byte in which two such
keys differ. The bit of a received key is known only once that key is read to its end, so where the
keys part early, as in the measured cases, the step may cost more than it takes. It was
`decl-receive.md`'s DRX-3 as well, which holds the reading.

**Step rxs-T2, to read first.** `from_utf8` costs 243.5 a declaration. The key is checked as text
on receipt, which zenoh-pico does not do. Its call site is not in the measured lines, so the step
is to find it before anything is claimed. The owner's ruling of 2026-12-19 checks a key's form
where it is made, and a received key is made by the peer.

## 5. What DEC reaches here

- receive/8: decode is 76 against zenoh-pico's 473. The Push is a hot root already
  (`HOT_DECODE_CODECS`, `xtask/src/main.rs`), and there is nothing for DEC to take.
- The declaration cases: decode is 484 to 1,148 against 213 to 663. The Declare is not a hot root,
  so the straight read SCE is making (DEC S1) does not reach it as the build stands. DEC covers
  none of this cell today.
- Adding `"declare"` to `HOT_DECODE_CODECS` once S1 lands would read its chain straight. What it
  can reach is `lend_view::<DeclareView>`'s own 445 and its records' lines, measured as the
  Request and the Response are (the hot line alone, then with SCE's read; `dec.md` section 8.0).
- A participant's read in the core default is judged by the document's set (`dec.md` section
  8.0), so that read can be the static one.

## 6. Steps

| step | axis | row | lands | judged on |
|---|---|---|---|---|
| one-read 4a | turn | `one-read-4a` | yes | bytes; `runs_on`, `loud`, `AfterRecord` gone |
| one-read 4 | turn | `one-read` | yes | receive/8 dispatch |
| one-read 5 | turn | `one-read` | yes | dispatch in every case; the bodies of `one-read.md` section 5 gone |
| rxs-L1 | link | `rxs-L1` | yes | link read, receive/8 and decl/sub |
| rxs-W3 | turn | `rxs-W3` | yes | a step that finds nothing, 1,459 and 3,169 to 1,224 and 1,050 |
| rxs-L2 | link | `rxs-L2` | yes | the wait of the program's transport |
| IDLE-1 | turn | `IDLE-1`, after rxs-W3 | yes | a step that finds nothing, 1,224 to 325; no wait in the step that reads |
| rxs-T1 | tables | `rxs-T1`, after `LG-2` | yes | tables, decl/sub, decl/qbl, undecl/sub |
| rxs-T3 | tables | `rxs-T3` | withdrawn (4.3) | |
| rxs-T2 | tables | none until read | | `from_utf8` a declaration |
| RX-2 | turn, over sockets | `RX-2` | yes | waits and kernel cycles a message |

Each step lands as it is ready, its deltas written in its row, with the tests of its area green.
The cell is judged when they are done: the totals of section 1 against zenoh-pico's, no second
path, no RAM grown.

### 6.1 What the steps leave, decl/sub

The reference is beaten at -3,880 (12,118.5 against 8,238). The steps above, with two not yet rows,
come to about -3,700 to -4,400 (estimates, not measured). The sum counts rxs-L1, whose link read is paid
by a declaration as by a Push:

| layer | wz now | zenoh-pico | steps | after, estimated | left against zenoh-pico |
|---|---:|---:|---|---:|---:|
| link read | 1,784 | 145 | rxs-L1 -550 | ~1,234 | +1,089 |
| batch and frame head | 453 | 474 | | 453 | -21 |
| message decode | 1,032 | 652 | DEC's straight read of the Declare (section 5), -200 to -445 | 587 to 832 | -65 to +180 |
| dispatch | 4,650 | 1,022 | one-read 4 and 5 -1,362; `dispatch_declare_record`'s path -150 to -300 | 2,988 to 3,138 | +1,966 to +2,116 |
| tables | 3,593 | 732 | rxs-T1 -1,200 to -1,500; rxs-T2 -243 | 1,850 to 2,150 | +1,118 to +1,418 |
| callback, memcpy, harness | 606 | 828 | | 606 | -222 |
| total | 12,118.5 | 3,853 | | ~7,700 to ~8,400 | +3,865 to +4,560 |

The two not yet rows: the Declare as a hot root of DEC waits for SCE's straight read, and
`dispatch_declare_record`'s path (405 self, with `DirectSink::declare`'s 270) is not read line by
line yet. rxs-T1 is narrowed in `decl-receive.md` (6), and what it takes from this case is that
note's to say.

After these steps decl/sub lies between 520 under the reference and 175 over it, so they do not
settle it, and it stays 2.0 to 2.2 times zenoh-pico's. What is left is the next target of this map, not opened as rows:

- **Dispatch, +2,000.** decl/sub's dispatch layer is 1,772 more than receive/8's. The layers are
  cut by file, so `publish_verdicts_at` (`engine.rs`) may be counted there and not in the
  tables, and then rxs-T1 and the turn's steps count one body twice. The measuring lane's split of
  the bodies decides it, and the estimates of rxs-T1 and one-read are corrected on it. What stays
  after that is read body by body against zenoh-pico's mutex, frame and handler (2.1).
- **Link read, +1,100.** After rxs-L1 the application link's read keeps its table holds and its
  framing (`received_meta` 112, `stream_try_read` 107, `StreamFlow::receive` 228 self).
  zenoh-pico views the batch where its socket put it, and its harness's copy is counted as harness.
- **Tables, +1,100 to +1,400.** The declaration's own entry, `dispatch_declare_record` and the
  registry, against zenoh-pico's find or register in one list (`_z_interest_process_declares`,
  1,014 with what it calls, 4.1).

## 7. Owners

This note takes the open rows of the receiving session whose lanes stopped:

| row | was | why |
|---|---|---|
| `one-read` | `one-drive-1220` | its worktree's last commit is of 2026-12-20, and no process runs in it |
| `PC-4` | `coop-perpass-1219` | its branches stop at 2026-12-22 03:47, with no worktree; `one-read` takes it over already |

Not moved:

- `ONE-sub`: its lane, `one-owner-1218`, still works.
- Rows that landed (`RX`, `RXU-1`, `RXU-2`, `rx-per-message` and its steps, `drv-rx`,
  `D1-left`, `PC-1`, `PC-5`, `PC-6`, the `one-drive` and `one-read-*` steps).

The branches with commits that did not land (RX steps 2 and 3, `one-drive-3`, the declaration
lane's probes) are read against these steps next. A commit a step uses is taken by cherry-pick,
and the rest are abandoned on the record.

## 8. What this note does not claim

- Every figure under "after" or "estimate" is an estimate. None is measured.
- The pico figures are the simulator's pico arm, not `pico-compare.sh`'s.
- The link read's figure is the application link's; over sockets it is another body.
