# The receiving session: the wake-up and the declaration tables

Status: map, 2026-12-23. Three steps are made, on a branch: one-read 4a (2.2),
rxs-W3 (2.4) and IDLE-1 (2.5).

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

The first estimates of one-read 4 and 5 and the link's steps take 1,535 of undecl/pub, which is 512
short. An estimate is not a margin, so each step is given a target that leaves a fifth over what is
to go. A put of receive/8, estimated and aimed at, not measured:

| body | now | step | first estimate | target |
|---|---:|---|---:|---:|
| `seat_wait`, `row_turn`, `rows_due_us`, `pump`, `step_reported`, `zext_session_step` | 1,962 | one-read 5 | 700 | 450 |
| `walk_read` | 119 | one-read 5 | 60 | 30 |
| `OnUnit` take_input | 195 | one-read 4 | 60 | 0 |
| the link read's layer | 1,247 | rxs-L1 | 1,070 | 1,070 |
| `wait_ready`, `to_front` | 300 | rxs-L2 | 180 | 150 |
| taken, of 3,823 | | | 1,753 | 2,123 |

At the targets undecl/pub is about 3,465, 76 under the reference, if a declaration's wake-up falls
by as much more as a put's. A step that comes out over its target says what of the rest it leaves to which row. In the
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
25 misses, in `pump` and `row_turn`, which grew. The lines are instructions, not
data: of a put's first-level misses 3,978 are of instructions and 312 of data, and over a socket no
data line is missed before or after. They are owed, and one-read is judged on giving them back, from
main's 5,186 and 242.25 and not from the figures here. Its register row names the steps that do.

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

### 2.5 A step that finds nothing asks the links and reads the dues once (IDLE-1)

A program that steps its session calls the step each millisecond. The step that finds nothing cost
1,050 to 1,224 with rxs-W3, for a wait gathered, an entry found or not, and the rows' dues walked
again for the report. The step needs two answers, and each has its owner already:

- **is there something to read**: the links' stack, asked of each link, port and opening the session
  waits on (`LinkWaits::holds`);
- **when is the earliest due**: the rows' due words and the session's (`SessionDue`), read where they
  stand, in the one walk of the rows that asks the links.

With no link holding anything, nothing owed and the earliest due later than now, the step ends: no
wait is gathered, no row turned, no lock taken, and the walk hands its due to the report
(`StepRead::left_us`). No copy is kept of either answer.

**The stack answers in three ways** (`LinkHolds`): nothing, something, or that it keeps no word of
the entry. A link of the program's transport has its mark, one bit of the transport's ready word. A
socket of the system has none, and only a wait finds out. The third answer is not the second: a
socket read as holding input had every step turn every row and make every receive call. So an entry
its stack keeps no word of has the step gather its wait as before; and as the answer stands as long
as the entry does, the reader keeps it (`ReaderOwn::untold`) and asks no more until the links move.

**What a step does with the answer.**

| found | the step |
|---|---|
| nothing held, owed or due | ends there |
| a link holds something, a due came, or a row is owed a turn | turns the rows, the marked ones read, with no wait gathered |
| an entry with no word, a row lent to another read, a port with a connection, a dial's answer, a link waiting for a buffer or for room | gathers its wait and looks, as before |

**No input is lost between two steps that find nothing.** A link's mark is raised and lowered only
under its transport's lock: raised in the hold that wrote the input, lowered in the hold whose read
left the link with nothing. A look that came too early is answered by the next. No waker is kept for
it. A read that sleeps does not rest on the mark: it keeps its waker under the same lock.

**A due widened to one word was left out.** The first design kept the earliest due of the session,
its rows and its links in one word, lowered by every write of a due. It puts a load and a compare in
each such write, a mark and a fence for a build of threads, and it is a second copy of what the rows
hold. The walk reads the originals. On the program's transport it costs about 300 instructions a face at each
step, which a session of many faces pays: one-read is judged on that slope.

**The clock.** A due is compared as an absolute time, so a clock that goes back leaves every due
unserved until it catches up, with or without this step. `ClockSource` promises that it does not.

**What goes, and when.** IDLE-1 takes the wait out of a step whose links tell, and the second walk of
the dues out of every step whose look found nothing. The bodies a session over sockets still takes
went with one-read 5b, which writes the turn in one loop: `Session::rows_due_us` as a walk of its
own, and `Session::step_asks` as a body apart from `Session::seat_wait`. `Session::rung_alone` stood
here too and went with rxs-K
(2.7).

**Measured on the program's transport**, session 2, the first form of the step against rxs-W3:

| case | from | to | zenoh-pico |
|---|---:|---:|---:|
| recover | 1,322,024 | 805,507 | 828,118 |
| settle | 135,119 | 81,410 | 97,711 |
| warm | 34,731 | 30,317 | 31,651 |
| receive/8 | 5,300 | 4,331 | 3,669 |

The step wins the first three and not receive/8, whose rest is one-read 4 and 5 and rxs-L1.

**Over sockets** the first form took a second answer for a third, and its idle step got worse. The
form above, at `12b9af43127`, ends it. Instructions, listener with 1 and 8 faces:

| case | main | rxs-W3 | first form | this form |
|---|---:|---:|---:|---:|
| idle step, a session that dialled | 1,102 | 1,124 | 2,020 | 1,022 |
| idle step, a listener, 1 face | 1,303 | 1,326 | 1,385 | 1,179 |
| idle step, a listener, 8 faces | 3,333 | 3,503 | 3,506 | 2,922 |
| receive of 8 B, 1 face | 3,365 | 3,446 | 3,531 | 3,466 |
| receive of 8 B, 8 faces | 6,616 | 6,844 | 6,873 | 6,808 |

One-read is not done while any of the five stands above main's: the two receives do, by 101 and 192.

**What it owes besides.** At `12b9af43127` against main, the C library's code is 4,288 bytes more, and
a receive on the program's transport misses 25 first-level lines more at 8 B and 28 at 1,024 B (twenty
orders of the link). The cause of the misses is open: they came with `554a5c0a4ab`, which added 32
instructions and about 20 lines.

**Tried and left out: one body of the wait.** The whole wait lies twice in the library, in
`Session::pump` and in `Session::lead_read`. One body for both took 9 instructions of a receive on the
program's transport and none of the misses, so the second body is not their cause. Measured from
`12b9af43127` to that form, which is kept as commit `0b7d7f07230` on `wait-apart-1224`:

| what | change |
|---|---:|
| code, bytes | -512 |
| read-only data, bytes | -32 |
| stack of two sessions, bytes | +16 |
| put, instructions | -4 |
| receive of 8 B, the program's transport | -9 |
| query | -34 |
| declaration | +24 |
| idle step over sockets, dialler; listener of 1 and 8 faces | +9; +8, -6 |
| receive of 8 B over sockets, 1 and 8 faces | +14, +7 |

No cell turns by it, and a receive over sockets is already over main's, so it does not land alone. It
lands with the change that mends the receive, if that change takes away what the call costs.

### 2.6 What a step still reads twice

A receive of 8 B is two steps, one that finds the batch and one that finds nothing, and each calls
`step_asks` once, 284 instructions. The step that finds the batch reads these again:

| fact | read by |
|---|---|
| the row's due word | `step_asks`, `row_turn` (`step_due`), `rows_due_us` for the report |
| what the row owes unasked | `step_asks` (`look_unwaited`), `row_turn`'s look |
| what the row's link waits for | `step_asks` (`row_wait`), `row_turn`'s look |
| whether the link holds input | `step_asks` (`LinkWaits::holds`), the link's read under the table's lock |
| the rows of the table | `step_asks`, `walk_rows`, `rows_due_us`, a walk each |

**The walk that asks turns the row.** A step bounded at nothing walks the rows once. A row that owes
nothing, with its due to come and its link empty, gives the walk its due. A row that owes a turn is
turned where it is found, with the facts just read, and gives the walk the due its turn left. The
walk's end has the session's own entry served and the report's due in hand. What goes: the marks a
walk leaves for a second (`ReadyRows`) and `walk_rows` on this path, `rows_due_us`, and
`row_turn`'s own reading of due and facts. No answer is kept past the step.

Of undecl/pub, second session, measured now and estimated after:

| body | now | after |
|---|---:|---:|
| `step_asks` | 568 | 330 |
| `row_turn` | 326 | 230 |
| `pump` | 253 | 130 |
| `step_reported` | 183 | 130 |
| `zext_session_step` | 200 | 170 |
| `rows_due_us` | 78 | 0 |
| `walk_read` | 119 | 100 |
| sum | 1,727 | 1,090 |

These estimates stand in place of one-read 5's in 2.2 and 2.4, which were made before IDLE-1.

A receive over sockets is not this path. Its stack has no word of the input, so its step gathers a
wait, and the 101 and 192 it owes lie in that wait and in the read after it.

### 2.7 A read keeps its wait while its rows tell the same (rxs-K)

Every wait of a read put the entries of its rows anew and moved the ones found to the front, though
between two messages no link had moved. Now the entries stay in the reader's rows
(`ReaderOwn::room`), and a step reads the rows' words alone (`Session::look_rows`).

**What says the entries stand.** Each row counts every tell of what its link waits on
(`SiteFacts`); the count only rises. The key is the sum of the counts with how far the walk
reached (`FacesNamed`). Within one reach a row's rise cannot be made up by another's fall, since
no count falls; the reach is in the key because a row past it takes its count along. The premise is
held by `a_rows_count_only_rises_over_the_links_it_is_given`, and the key by a search over the
orders of a gather against a placing, with the sum alone as its control.

**A ring between the look and the wait is not lost.** The key is read before any entry. A link
placed after that rings the wake the wait names, and its count is not the key's, so the next look
reads the entries again. A row lent to another read, or one whose entry is more than its count
tells (input held, a buffer or room waited for, writes owed), leaves no key.

**Where nothing is kept.** A build with QUIC or DTLS gathers each wait: the stack's own timer moves
an entry with no tell (`wz_link_steps`). The next step for those is that the stack tells its
entry's due as it tells its input; then one way of making the wait remains, for every link.

**What went**: `Session::rung_alone`, the second reading of the moved entries, and the port, scout
and dial flags kept apart (`SessionWaits` holds them). `mark_found` answers what `rung_alone` asked.

**What stands twice.** `Session::seat_wait` holds the kept way and the way that puts the entries
anew, 493 bytes more. The step after rxs-K owes them, with the turn's second reading of the words the look read
(`step_due`, `step_owed`) and `rows_due_us`. Not repaid by the end of one-read, it counts against
the replacement.

Measured over sockets, `bd583812519` to `74400f2533e`, instructions a step with the report's:

| case | from | to |
|---|---:|---:|
| receive of 8 B and of 64 B, 1 face | 3,468 | 3,289 |
| receive of 1,024 B, 1 face | 3,525 | 3,346 |
| receive of 8 B, 8 faces | 6,810 | 5,886 |
| idle step, a listener, 1 face | 1,181 | 1,000 |
| idle step, a listener, 8 faces | 2,924 | 1,987 |
| idle step, a session that dialled | 1,024 | 875 |

The estimate was 503 for one face and the step took 179. A row was counted at 35 and costs about
95, and an entry's `pollfd` is still written at each poll.

### 2.8 One message, whole: what each body costs and what it needs

A receive of 8 B on a listener of one face, 3,289 instructions a step, of them 2,972 in the read.
A read in its own thread is taken as 2,903 (derived from the thread's 3,082 on `12b9af43127`, less 179). The floor is an estimate, counted from the words
the body must read, write and compare with no frame of its own beyond one call. Marks: **M** needed
by each message, **O** settled at the open or when a link moves, **B** once for a batch.

| body | now | floor | what is not the message's |
|---|---:|---:|---|
| `seat_wait` | 338 | 120 | the dial's row walked though it rests, about 95 (O); a loop over places made for lent rows (B) |
| `poll_on` | 179 | 45 | three entries turned into `pollfd`s that did not change (O) |
| `wait_ready`, `wait_rows` | 94 | 40 | the entries found swapped to the front, then read back to mark the rows (B) |
| clock, `poll`, `recv`, thread's name | 70 | 70 | |
| `pump` | 315 | 110 | the rows walked a second time, the wait's answer laid out on the stack four times (B) |
| `row_turn` | 326 | 120 | due and facts read again before the walk (B); the facts told again word by word though none changed (O) |
| `input_held`, `waits_for_buffer`, `send_answers_owed`, `reads_stop_for_room`, `holds_input` | 106 | 10 | asked of a socket that holds nothing inside (O) |
| `read_direct`, `sit` | 65 | 40 | |
| `walk_read`, `take_held` | 180 | 65 | the hand and the lend made of six references (B) |
| `receive`, `stream_try_read`, `datagram_times_out` | 267 | 180 | |
| the closure of a unit | 230 | 90 | the frame's fields laid out as a walk, 17 words (B) |
| `read_vle_inner`, `memcmp`, `in_use` | 74 | 39 | the pool's use asked at each record (B) |
| `walk_lent` | 420 | 150 | the walk copied in, 14 addresses of the known records made before one is compared (B); the sample written, then written again for the callback (M, once) |
| handing the sample: `begin_repeat`, `enter`, `leave`, `claim`, `viewing`, `write_cell`, `memcpy`, `answer_put_off`, `entity_call_ended`, `walked`, `insert_bit` | 268 | 110 | the subscriber claimed and let go by each batch, the sample's 128 bytes copied (B) |
| `delivers_here`, `turn_sorted`, the rest | 40 | 15 | |
| **the read** | **2,972** | **1,204** | |
| the step's door and report | 317 | 110 | not in a read's thread; of it `rows_due_us` 121, a third walk of the rows |

Of all 3,289, 794 are frames and values put aside on the stack and 908 are compares and jumps.

**Verdict.** The floors sum to about 1,200, and the last estimate came out at 0.36 of itself: at that
yield the read lands near 2,340. Over sockets the figures are a line not to lose; the cell the steps
are judged on is the next table's.

**The same on the program's transport.** The cell receive/8 is counted there, with no socket, no
`poll` and no wait gathered: `step_asks` stands in the place of all three. A receive is two steps, one that
finds nothing. IDLE-1 in its first form (`3477be82033`), 4,330 for a receive against the
cell's 3,669:

| body | now | floor | also over sockets |
|---|---:|---:|---|
| `step_asks`, two steps | 568 | 220 | no: `seat_wait` there |
| `row_turn` | 326 | 120 | yes |
| `pump` | 253 | 60 | in part |
| the step's door and report | 383 | 280 | in part |
| `rows_due_us` | 78 | 0 | yes |
| `read_direct`, `sit` | 130 | 70 | yes |
| what the link holds inside, asked | 118 | 15 | yes |
| `walk_read`, `take_held` | 180 | 65 | yes |
| `receive`, `stream_try_read` | 353 | 230 | yes |
| the link of the program's (`received_meta`, `push`, `take_into`, `admit`, `wake`, its door) | 411 | 290 | no: rxs-L1, rxs-L3 |
| the closure of a unit | 231 | 90 | yes |
| `read_vle_inner`, `memcmp`, `in_use` | 68 | 39 | yes |
| `walk_lent` | 402 | 150 | yes |
| handing the sample, with its copies | 338 | 160 | yes |
| clock, thread's name | 92 | 92 | |
| the simulator and the program | 347 | 347 | |
| `delivers_here`, `turn_sorted` | 52 | 20 | yes |
| **sum** | **4,330** | **2,248** | |

The floors are estimates. They sum under 3,669, and at a yield of 0.36 the cell comes to 3,580, a margin
too thin to count as won; each step writes its own yield. The link of the program's is another
lane's and is counted by what that lane measures. rxs-K takes nothing here, and neither does the row that rests in a session of one row. What takes the most here: `step_asks` 348,
`walk_lent` 252, `row_turn` 206, `pump` 193.

**The row that rests.** A listener's first row is the dial's. It holds no link and rests, and
`walk_rows` passes it over by its mark, yet `look_rows` and `rows_due_us` read its due, its facts
and its marks. A row that rests has no life to look at and no link, so the look needs its count
alone, which must stay in the key: a face that comes to rest would take its count from the sum. No
list of the rows in use is needed; the mark is in the word the walk already loads.

### 2.9 A step that finds nothing knows it before it walks (rxs-Q), before any code

d9's count of a receive in the simulator, `bd583812519`, `b097d356a51` and zenoh-pico's place in the
cell: 8 B 4,308, 4,271, 3,669; 64 B 4,330, 4,293, 3,669; 1,024 B 4,593, 4,556, 3,678. The program steps
twice for a message: one step finds nothing, and one turns the row. The one that finds nothing costs about
690 by the bodies: `step_asks` 271, `pump` 128, `zext_session_step` 100, `step_reported` 85,
`read_direct` 48, the seat 17, the clock and `delivers_here` 41. By the sending session's steps it is about
773. (This note first said four steps at 336: the count of calls held both sessions'.)

**The question at the head of a step.** Is there anything to ask? The step that last asked everything
and found nothing leaves in the reader's seat the earliest due it read and the bits of its links in
the transport's one word of marks (`ReadyWord`). The next step compares, in this order, and returns
where nothing differs:

| word | who writes it apart from a read in the seat | how the step knows |
|---|---|---|
| the links' marks | the program's calls into its transport | one load for all links, against the kept bits |
| `stirred`, one flag of the session | every writer of a row's life or pump due, after its write | one load |
| each row's due word | a send that brings a deadline forward, with no lock of the session | read for each row not at rest |
| each row's count of writes owed | a send its link had no room for | read with it |
| the end asked of a row's link | the session, of a link it lets go of | read with it |
| the session's own due | every hold of the session's lock as it lets go | read as now |
| the clock | time | read, against the earliest of the dues |

What only a read in the seat moves (the facts a step tells, a link placed or let go, a row's rest,
the end of a link served) needs no word: a step that turns a row or gathers a wait leaves nothing
kept. A step beside a read task, with a row lent or held back by the router, or of a session that
joins groups, whose sends lower their row's due through a pointer, keeps nothing either.

**When it is kept.** A step that turned a row walks the rows once more for its report
(`rows_due_us`). That walk asks as `step_asks` does and leaves the words, so the step after a message is
short. `rows_due_us` stays for a session over sockets, whose stack marks nothing.

**The flag, and what may be lost.** A writer writes its due, then sets the flag by an exchange. The
look clears the flag by an exchange, then reads the rows. Of two exchanges of one word one comes
first: the writer's, and the look reads its due; or the look's, and the flag stands for the next
step. A writer that loads the flag first and leaves one already set alone is not enough: it may read the
flag set before the look clears it, and the look read the due before it is written. The model checker searches both, the
second as the control that must fail.

| order | why nothing is lost | the test |
|---|---|---|
| a due brought forward beside a look | the exchange above | `a_due_brought_forward_beside_a_look_is_read_by_it_or_the_next` |
| the same, a flag found set left alone | lost | its control |
| input beside a short step | the mark stands until a read leaves the link with none | `a_short_step_finds_what_came_since_the_last` |
| a put between two steps brings a deadline forward | the row's due word is read | `a_short_step_reads_a_due_a_send_brought_forward` |
| a declaration, a timer, a close between two steps | the session's due, the flag, the closed flag | `a_short_step_ends_at_what_the_session_owes` |

**What goes**: from a step that finds nothing, `pump`, `step_asks` and the walk of every other word of
the rows; from the report of a step on the program's transport, `rows_due_us`. `step_asks` stands as
the one full look. **What it does not take**: the turn itself, 1.

**A row's words, or a flag its sends set.** The rows' due and owed words could go from the table if the
sends that write them set the flag as well. Counted by hand, not measured:

| | where it is paid | instructions |
|---|---|---|
| the words read off each row not at rest | each short step, one to a message | about 15 a row |
| the flag set by the send door | every put: the due word before and after, compared | about 8 a put |
| the flag set where the due is lowered | the rare send that lowers it | 0 a put, and 8 B a row for the way to the session |

The second takes from the put cell to give to the receive cell, and the third adds RAM to every row.
The words are read, and a send pays nothing. A short step grows by a row's 15 for each link that is
up; the walk it replaces reads more of each.

**What the kept wait added.** d9's count of `6d9d655b2f2`: `pump` +5 a step, in a step that finds
nothing as in one that turns a row, and `seat_wait` +16 a wait put anew. A short step ends before both. A
wait is still gathered where a stack cannot tell or a link waits for room, and there the 16 stay.

**The two doors.** `zext_session_step` (50 a step) guards the call, checks the report the program sized
and finds the session; `step_reported` (42) steps and makes the report, which the first copies out. The
engine's body has one caller in the library, so the two can be one: the report written where the
program lent it and no second frame. What stays is the guard, the size check and the handle. How much
goes is measured in a step of its own, after this one.

**Estimate**, not measured: the step that finds nothing at about 350 against 690, 339 less once, and 193 more
for the look the turning step leaves (271 where `rows_due_us` was 78): **146** of the 602. The 336
first written here took 131 three times over and 57 for the look, from the wrong count of steps.
Left are the doors, that look, `row_turn` and the questions of 2.8.

**Of a receive of 1,024 B**, 263 more than one of 64 B, 206 is `memcpy`: the payload is copied into the
link's ring (`RxRing::push`) and out of it (`RxRing::take_into`), 103 more each way. `read_vle_inner`
is 36 of the rest and `walk_lent` 21. The reference reads into its window and grows by 9. The step after
this one is 2.10.

### 2.10 A payload is copied once (rxs-R), before any code

Of the 263 a receive of 1,024 B costs over one of 64 B, 206 is the second copy and the first one's
length: `RxRing::push` into the link's ring, `RxRing::take_into` out of it into the stream's buffer.
Two forms copy once.

| | the reader's empty window posted | the run lent where the ring holds it |
|---|---|---|
| who copies | the program's call, into the window | the program's call, into the ring |
| a link whose buffer is a pool's | cannot post: a posted read keeps the buffer for as long as the peer is quiet (`StreamFlow::read_room`), and the other links have none | the pool's buffer is not taken at all |
| when | the look after a turn posts, the next hand-in fills | the read that finds a batch whole lends it |
| a read's hold of the table | none | one, as now |
| RAM a link | about 12 B | 4 B |
| the body left beside it | the ring, for what the window does not hold | the copy out, for a batch the ring cuts at its end or holds in part |

**The run lent is the form.** The builds whose tables lie in lent memory share one pool of receive
buffers among their links, so a posted window reaches only the builds that take their memory on use;
the lent run reaches both.

**Who waits when the reader takes back what it lent: nobody.** The hand-in writes under the table's lock
and only past the ring's last byte. The run lent is still counted in the ring, so no hand-in writes in it, and
the reader reads it with no lock. It gives the run back by one store in the link's row; the next holder
of the table's lock takes that count and moves the ring's head. A read never waits for a hand-in's
copy but at the lock it takes today.

**The word that orders the bytes** is the ring's length, written under the table's lock alone. The count
given back moves the head and never the length's end, so a byte handed in lies behind every byte handed in
before it, lent or not.

| what overlaps | what holds | the test |
|---|---|---|
| a hand-in beside a run being read | the run's bytes do not change | model: the reader's bytes in order, over every order of two hand-ins and one read |
| a run given back beside a hand-in | the head moves before the room is counted, or the next hand-in counts it | the same; its control gives back by a store of the head itself |
| the link let go of while a run is lent | the row is not freed until the run is back | a unit test of the table |
| a payload kept past the callback | copied by its keeper, as from a datagram lent in place | the test of a datagram's, over a stream |

**What changes for a program.** A hand-in made from inside the callback of a sample still lent finds the
ring holding it: a chunk that does not fit beside it is answered full, and the program is told when
the link drained, as for any full queue. Now an empty ring takes it. The header must already say that any
hand-in may be answered full and is told of when it drained; where it does not, that line goes in first.

**The notice is never lost.** The count given back and a refusal are one word of the row. A refusal sets
its bit there with an exchange and looks once more: where the run came back before it, the ring has the room and the
chunk is taken. Giving back swaps the word: where it finds the bit, the reader takes the table's lock and
tells the program once, after the callback. One of the two is first, so the program is either taken or
told. The model searches it, its control a refusal that sets the bit and does not look again.

| further tests | what holds |
|---|---|
| a chunk longer than half the ring, handed in beside a lent one | answered full, told once, taken after |
| `accepted_order` past the end of a `u32` | the older of two waiting links is still the first, by the sign of their difference |

**RAM first.** The count is 4 B a row. `Link::accepted_order` is a `u64` that only orders the links waiting on
one listener; as a `u32` compared by its difference it gives the 4 B back. That goes in first, alone.

**Estimate**, not measured, by the counts of `docs/size/steps/decl-receive.md` 8.1: of a receive of 64 B
107 of `take_into` less about 25 to lend and give back, 80; of one of 1,024 B 103 more, 180. It stands on
rxs-L1 and rxs-L3, which write the same calls, and comes after them.

**The program's own bytes are not read in place.** The door would then hold the program to memory
that outlives its call.

**Over sockets** none of this and none of 2.9 is reached: a socket's bytes wait in its stack and are read
once into the window, and a socket's stack keeps no mark. The hardware cell is a line not to lose, not one
these two steps move.

### 2.11 A turn asks once: the resting row, the row's facts, what a link holds inside

Three steps, each its own commit. The figures are counted off the listing of `74400f2533e` over sockets
(receive/8), and none is measured yet.

| step | what goes | counted | the excess of 2.8 |
|---|---|---:|---:|
| a row that rests | its due, facts and end, read by the four looks that still did; its count stays | 95 a resting row, 0 in a session of one row | 95 |
| a row's facts | read twice before the walk and three times after it, now once and twice; compared and told as words, and not told where they did not change; the row's due compared in its own milliseconds; the wait for room's end stored twice a step, now read | about 60 | 206 |
| what is held inside | the frame of `send_answers_owed` where nothing is owed; the call of `reads_stop_for_room`; the pool asked before a socket that holds nothing | about 55 | 96 |

**The second is under 0.4 of its excess**, and this is why: of `row_turn`'s 326, 26 save and restore
registers, 32 judge after the walk whether the face's life is looked at (five words of five owners), 35
work out the pump's next due, and the calls of the walk and of the link's two questions stay. None
of those is a second read of one word, so this step does not reach them. Its floor of 120 took them for
free and is raised to 200.

**A stack that says ready once.** A read shorter than its room is not followed by another
(`StreamFlow::input_held`), so the next wait must find what came after it. By the kind of the wait:

| wait | after a short read |
|---|---|
| `poll` (POSIX, and Zephyr's `zsock_poll`) | reads the level: answers again while anything is unread |
| `WSAPoll` (Windows) | reads the level; a read posted ahead holds its bytes until the link takes them (`PostedRead::Done`) |
| `epoll`, `kqueue` (an owner's set, `wz-runtime-posix/src/net/ready.rs`) | registered with no edge flag, so the level |
| lwIP (`wz-link-lwip`) | no wait names the link: each pass steps it, and each step's read asks the stack |
| the program's own transport | the table's mark is set by each hand-in and the ring is asked (`holds_unread`), so nothing hangs on one notice |
| a secure channel | what it opened or has yet to open is told by `holds_unread`, whatever its stream's wait says |

No link of wz's runs over FreeRTOS+TCP. One that did, or an edge-triggered wait, would have to read until a
read comes back empty, and says so where it makes its wait.

### 2.12 The sum: what the steps leave of the cell, and what they do not reach

The cell receive in the simulator, instructions a message. **Measured** is d9's count. **Estimate** is counted
from listings or by hand, and no line of it is a result.

| | 8 B | 64 B | 1,024 B | |
|---|---:|---:|---:|---|
| `b097d356a51`, `6d9d655b2f2` | 4,271 | 4,293 | 4,556 | measured |
| target | 3,669 | 3,669 | 3,678 | measured |
| to go | 602 | 624 | 878 | |
| rxs-Q, a short step (2.9), `587ba26dfe3` | +130 | +130 | +130 | measured; estimated -146 |
| one door, the row at rest, the row's facts, what is held inside, an empty step at the door, `0c3766a5abb` | -63 | -63 | -63 | measured together; estimated -50, 0, -60, -48, -150 |
| **now** | **4,338** | **4,360** | **4,623** | measured |
| to go | 669 | 691 | 945 | |
| no closing look (2.13, b) | -400 | -400 | -400 | estimate, off the 411 of its call |
| the opening look off the marks (2.13, c) | -160 | -160 | -160 | estimate |
| rxs-L1, rxs-L3 (`decl-receive.md` 9) | -190 | -190 | -190 | estimate, another lane's |
| rxs-R (2.10) | -29 | -29 | -132 | estimate, on top of rxs-L1 |
| **every estimate whole** | **3,559** | **3,581** | **3,741** | -110, -88, **+63** |

**Why the two measured lines miss.** The empty step fell as designed: 665 to 405 with rxs-Q, 773 to 464 in the
second count. The step that turns a row pays for it: it asks its links twice, once before the turn and once after
it for its report, and one asking costs 376 and 354 in the first form, 388 and 411 in the second. The estimate
counted 193 for the two. The working step rose 3,335 to 3,720, which takes all of the empty step's gain. So the
closing look must go, not shrink: the turn leaves what it read. The other cells of the same count: a put -618, a
query -558, the second session's stack 9,224 to 9,144, a declaration +80, L1 misses a receive +9 to +18.

rxs-R's 80 and 180 of 2.10 counted `take_into` whole; rxs-L1 takes 53 of it first. The rows the wait
found, turned alone, are about 40 more and wait until after 2.13. Every estimate whole wins 8 B and 64 B by a
little and loses 1,024 B, and the steps measured so far gave less than their estimates, so no cell is counted
won before it is measured. The lines that make up the rest are read next: the door with the step as one body, and
the turn on what the look before it read.

**The boundaries.** Over sockets (`74400f2533e`, one receive, 3,289): 346 instructions save and restore
registers and frames, 52 are calls and 396 move values to and from the stack, 794 together.

| frames one inside the other, from the door to the sample's callback | |
|---|---|
| now, 9 | `zext_session_step`, `step_reported`, `read_direct`, `pump`, `row_turn`, `walk_read`, `receive`, the unit's closure, `walk_lent` |
| the door and the report as one (done), 8 | |
| the step's work in one door and one turn, 5 | the step, the turn with `walk_read`, `receive`, the closure, `walk_lent` |
| zenoh-pico, 7 | its read task, `_z_unicast_handle_transport_message`, `_z_unicast_handle_frame`, `_z_handle_network_message`, `_z_trigger_push`, `_z_trigger_subscriptions_impl`, the callback's caller |

zenoh-pico's are the bodies of its source; which of them its compiler folds is not read.

**Beside zenoh-pico**, the same simulator, 8 B, 3,659 (its arm's own count, `6a881c21dad`). wz's column is
the 64 B list of `b097d356a51` grouped by hand:

| what is done | wz now | zenoh-pico | |
|---|---:|---:|---|
| the step: who may read, what is owed, how long nothing is due | 1,489, two steps | 84, its read task's loop, entered once a message | **the lump** |
| the bytes in: the program's call, the ring, the framing | about 950 | 149 | the call and the ring are the program's transport's |
| the row's turn: facts, dues, the hand | 537 | 108, `_z_unicast_handle_frame` | |
| decode and delivery | about 920 | 2,346: decode 459, key 373, the rest its copies, allocations and locks | wz is under |

### 2.13 An empty step is known at the door, before any code

**Why twice.** The simulator's loop delivers what the network has due, steps each session once, and moves the
clock to the next event. A message is two passes: the one the program makes right after its put, when
nothing arrived yet, and the one after the delivery. Neither is made because our door answered that there
is more: the step that reads the message hands over all its link holds and answers its next due. So no
promise of the door can take the first step away. The compared library is stepped by the same loop, twice as
well; zenoh-pico's reads run in a task the loop resumes only when its input came, so its task is
entered once. The empty step can only be made cheap.

**Three steps**, each a commit of its own:

| | now | after | |
|---|---:|---:|---|
| a. the empty step: the door asks the kept look, and sits only where it does not stand | 284 with 2.9 and one door | about 135 | nothing is moved, so no seat is needed |
| b. the closing look of a step that turned a row: the rows' dues, with the bits the last full look kept | 271 | about 90 | what it asks of each link stands in the word of marks |
| c. the opening look: a row whose bit is up is turned | 271 | about 110 | the table of the transport is not asked link by link |

**a. What the door reads**, in this order, and answers empty where all hold:

| word | written by | |
|---|---|---|
| the report's size, the handle, whether this thread may step and is not inside a step | as now | the refusals come first and are unchanged |
| whether a delivery runs on this thread | as now | the answer from inside a callback is unchanged |
| the kept look's due, 0 for none | who holds the seat | read first and once more at the end |
| the kept look's bits, against the word of marks | who holds the seat; the program's calls | |
| the flag, the closed flag, the session's due, each awake row's due, owed and end words | as 2.9 | |
| the clock | | |

The kept look moves from the reader's seat to two words of the session: no RAM more.

**The orders.** A step that is not seated clears nothing, so it can lose nothing: a mark, a flag or a due stays for
the next step. What it can do is answer from a look that is over, and tell the program a due later than one
that stands. So:

1. Who sits puts 0 in the kept due before it clears the flag or moves anything.
2. A look that ends empty writes the bits, then the due.
3. The door reads the due, then every other word, then the due again. Where the two differ, it sits.

| what overlaps | why the answer holds | the test |
|---|---|---|
| a due brought forward and told by the flag, beside the door | the flag stands, or the door read before it was told and the next step reads it | model: a step that begins after the tell does not answer the old due |
| the same, and a seated look takes the flag meanwhile | the kept due was cleared before the flag was, so the door's second read differs; the same due again means the new look read what was told | the same body with a third thread; its control reads the due once and answers the old one |
| a link placed or let go beside the door | both are made in the seat, whose first act clears the kept due | the same |
| input marked beside the door | the mark stands until a read takes it | `a_short_step_finds_what_came_since_the_last` |
| bits of one look with the due of another | the due is cleared between the two looks | a second control: a look that does not clear it |

**b. The bits stay good through a turn** as long as no link was placed or let go: the count the table of rows
moves by (`PumpRows::moves`) says so. A turn that moved it has the full look made, as now.

**What goes**: the seat, `read_direct` and the look from an empty step; `step_asks` as the closing look; the
question of the transport's table for each link in the opening one. The full look stays for a stack that cannot
tell.

### 2.14 A step that finds marks alone turns their rows, before any code

Measured by d9 from main `399f0a003b8`, with rxs-K, rxs-Q, rxs-F and the two steps of 2.13 in it. This step
takes the place of both of 2.13's.

| | main `399f0a003b8` | with 2.14 | target | to go |
|---|---:|---:|---:|---:|
| a receive of 8 B, instructions | 4,341 | 3,825 | 3,669 | 156 |
| of 64 B | 4,363 | 3,847 | 3,669 | 178 |
| of 1,024 B | 4,626 | 4,110 | 3,678 | 432 |
| L1 misses, 8 B, one layout | 261.6 | 233.3 | | 6 to 8 |
| of 64 B | 265 | 239 | | 6 to 8 |
| of 1,024 B | 282.4 | 254.4 | | 6 to 8 |
| a put, instructions | 4,341 | 3,641 | | |
| the second session's stack, bytes | 9,272 | 9,160 | | |

The step was counted at -850 off the bodies and took 516.

**What is left, and who takes it.** The estimates are not results.

| step | 8 B | 64 B | 1,024 B | |
|---|---:|---:|---:|---|
| rxs-L1, rxs-L3 (`decl-receive.md` 9) | -190 | -190 | -190 | estimate |
| rxs-R (2.10), on top of rxs-L1 | -29 | -29 | -132 | estimate |
| rxs-S (2.16) | -82 | -82 | -82 | what main's `sample_of` added, measured |
| `read_direct`, now 381 with what is folded in it | not read | | | the largest new body |
| `step_at`, now 302 | not read | | | the door's look |

The cell is won when a message takes no more instructions than the target and its L1 misses, 215 at most, are fewer
over twenty layouts and with both linkers. One layout spreads by 10 misses, so a step is judged by its
instructions and L1 by twenty. A code line a receive need not read again is one miss less: the misses are of
the cache's size, not of where the lines lie, as d9 measured with a cache that knows no conflict.

**The one look.** `Session::door` answers one of three: nothing came; input came on marked links and all else
stands; look. In the second everything a look would read was read, so the step sits, checks that the kept
due is the one the door read, and turns the rows its marks name. No other row is reached: each was seen quiet.

**What is left behind.** The kept due is the least of the rows' and the session's as they stood. A turn moves its
own row's due later (input feeds the lease) or sooner (a KeepAlive, a chain). The step leaves the lesser of the
kept one and the row's new one. It may be sooner than the truth, never later: the step at that time
looks at all and leaves the true one. So a lease brings one full look in each of its periods, and the report may
name a time sooner than the session needs, which costs one empty step.

| what may go wrong | why it does not | the test |
|---|---|---|
| another thread read the session between the door and the seat | who sits clears the kept due first, so the seated check differs and the full look is made; the same due again was kept by a look made since, which read all | a step made between a door and its seat, the link gone in it |
| the turn places or lets go a link, or leaves its row owing or holding | the row's count of its entry, its facts and whether it was looked at are read after the turn; any of them moved, and nothing is left | a link closed by the peer, in the step that reads its Close |
| input for a second link while the first is turned | its mark is in the word, and the bits kept name it | `a_short_step_finds_what_came_since_the_last` with two links |
| a send brings a due forward beside the turn | it sets the flag, which this step does not clear | `a_short_step_reads_a_due_a_send_brought_forward` |
| a mark on an entry that is no row's input: a port, a dial | the step gathers a wait, as now | the listener's tests |

**What goes**: the look of one word in `step_asks` (2.13 c), and the look after the turn (2.13 b), which this
step replaces. One full look stays, for the first step after a change and for a stack that marks nothing.

### 2.15 The build of one thread: what 2.14 cost a step that finds nothing

Measured by d9, the build of one thread, the second session's recover: main `23e56125455` against `3277bf771a9`.
Both make 1,121 steps, nearly all of which find nothing. Own instructions:

| body | main | with 2.14 | a step |
|---|---:|---:|---:|
| `read_direct` | 0, no symbol of its own | 47,082 | +42.0 |
| `pump` | 110,672 | 140,802 | +26.9 |
| `seat_wait` | 281,642 | 243,714 | -33.8 |
| `zp_spin_once` | 48,203 | 40,356 | -7.0 |
| the rest | | | -0.4 |
| the whole recover | 925,634 | 956,573 | +27.6 |

The second session's stack rose with it, 8,152 to 8,408 bytes. A receive of 8 B fell 6,123 to 5,910.

Read off the source, not off a listing:

| where | what a step that finds nothing does that main did not | the change |
|---|---|---|
| `read_direct` | the turn of marked rows lies in its body, which the compiler no longer folds into `zp_spin_once`, whose reads are told no marks | the turn is a body of its own |
| `pump` | it empties the set of ready rows, the ports' and the scouting group's marks after every wait; main ended the read first | a read that ends at its wait marks nothing |
| `pump` | it clears the kept due, one store | stays: a look kept by another step must fall |

Whether these two give back all of the 27.6 and the 256 bytes is to be measured. A step that finds nothing must
cost no more than on main before the replacement is done.

### 2.16 A lent sample is written once (rxs-S)

Since main's `4c6f5c796b6` the body that reads a lent Push's sample, `sample_of`, is called apart from
`hand_lent_push_held`, and a message costs 82 more: its own body 92, the caller 40 less, `memcpy` 30 more.
The copies are of the whole sample: the body gave it to a map that paired it with the key's plan, and a second map
took the pair apart into the answer.

| now | the change |
|---|---|
| `sample_of` answers an `Option`, wrapped and paired by each of its three callers | it answers the caller's own type, written where the caller's caller reads it |
| the plan travels beside the sample | it is written to its place before the sample is made |
| the self-echo is judged on the sample made | it is judged on the source read, before the sample |
| the range of a shared frame is named by a map in every build | only in a build that shares frames |

Not measured yet.

### 2.17 The whole receive as one structure, before any code

d9 counted `22299b8a538` line by line, 8 B, on the program's transport, with no Push taken from the one before it:
the mean of the first eight messages, 5,140 instructions, the cell being 5,037. The split by layer is this note's,
by function; a body that holds two layers is put whole in the larger. The target's layers are of an older
count of the same 3,669, split by its functions' names, so 100 either way may be the split.

| layer | bodies | now | code lines | target | behind |
|---|---|---:|---:|---:|---:|
| the hand-in | `zext_transport_received` 58, `received_meta` 108, `admit` 31, `Link::push` 37, `RxRing::push` 63, `wake` 23 | 351 | 28 | | |
| the link's read | `receive` 252, `try_read` 110, `take_into` 79, `input_held` 70, the pool's `claim` and `in_use` 45, `waits_for_buffer` 17 | 603 | 47 | both 545 | +409 |
| the frame | `OnUnit` 224, `walk_read` 126, `walk_lent` 103, `take_held` 61 | 514 | 52 | 365 | +149 |
| the record | `read_push` 136, `walk_chain_with` 206, `MsgPutView` 146, `admit_judged` 103, `judge_entry_body` 43, the length reads 68, the entry's 38, the rest 145 | 885 | 84 | 188 | +697 |
| the key and who hears it | `lend_view` 313, `KeyFacts::of` 112, `fan_reaches` and `hears` 58, the rest 84 | 567 | 50 | 543 | +24 |
| the step's door | `zext_session_step` 314, `step_at` 302, `delivers_here` 60, the clock 42, `pthread_self` 30 | 750 | 4 | | |
| the turn | `read_direct` 381, `row_turn` 256, the rest 51 | 688 | 69 | | |
| the hand-out | `call_pinned` 148, `sample_of` 92, `Deliveries` 52, the program's callback 77, the rest 108 | 477 | 50 | the three 1,535 | +380 |
| the simulator | | 285 | | 493 | -208 |
| sum | | 5,120 | 384 | 3,669 | 1,451 |

**What is asked twice.** Each put is two steps, one that reads and one that finds nothing, so the door is paid
twice: 157 and 151 of it each. The calling thread is asked for ten times (30 instructions at 3 a call), the clock is
read twice, `delivers_here` asked three times, `input_held` twice. The table's lock is taken twice. Within the turn,
`row_turn` asks what the row owes in five words of its own before the read and writes each fact back after it.

**What is read twice.** The payload is moved twice, into the ring and out of it. The key's bytes are read by
`KeyFacts::of` and by the comparison. The entry of the Push's own chain, two bytes, passes through 430 instructions,
and is moved three times. A `MsgPutView` with no chain moves two empty 48-byte entries twice.

**The scene it is judged on.** d9 now measures a scene the kept Pushes do not know again: a Put with a timestamp, on
the shipped switches, several threads, `4805007fc9c`. It stands for the figures above that were read with
`push-runs` off, which still say where the instructions lie. Provisional.

| receive | main `9abbb28` | `4805007fc9c` | target | behind |
|---|---:|---:|---:|---:|
| 8 B | 6,023 | 5,556 | 3,952 | 1,604 |
| 64 B | 6,043 | 5,576 | 3,952 | 1,624 |
| 1,024 B | 6,283 | 5,816 | 3,961 | 1,855 |
| 8 B, first-level cache lines missed | | 437 | 253 | 184 |

The plain Put of 8 B costs 4,001 there: the time costs 1,555 here and 296 in the target.

**The form.** One pass forward over the bytes where they lie; what a layer found is handed to the next as a value and
asked by none after it.

| layer | the form | estimate | owner | goes |
|---|---|---:|---|---|
| the door | the questions are asked once a step. A word that every writer beside the seat raises would bring it to 240, and is not built: each send would pay for it, and the send cells would lose | 590 | ST-8 | `refuses_step` and `delivers_here` as questions of their own |
| the turn | a row holds one word of what it owes; none owed, the read follows at once. Its facts are written where the read changed them, and the look after the turn is that comparison | 300 | RXS | the five questions in `row_turn` and `walk`, `ReadyRows` on this path, `answer_put_off`, the second `input_held` |
| the hand-in and the link's read, no new door | the ring is the read's window (2.10): the length is read at its front and the batch handed where it lies | 455 | GET, DECL-rx, RXS | `RxRing::take_into`, `read_stream`'s copy, the pool's claim a message |
| the same, with the lent door below | the bytes are written once, by the stack | 420 | RXS | `RxRing::push` for a program that uses it |
| the frame | the link's state, the serial number and the gates are read once and handed to the walk of the records | 280 | GET, DECL-rx | the header written to memory, `take_held`'s and `walk_lent`'s own reads of the same facts |
| the record | a generated straight read of the known entries, each to its place | 220 | SCE | `walk_chain_with`, `admit_judged`, `judge_entry_body`, `RuleScan` on a known entry |
| the key | a key's facts are not read where the row's pattern is the same text; the view's places are written once | 320 | DECL-rx, RXS | `KeyFacts::of` on this path, the view's default |
| the hand-out | one subscriber, one sample: the call follows the pin | 270 | DECL-rx, RXS | the walk's kind asked again in `call_pinned`, `Deliveries::enter` and `leave` for the reader's own thread |
| the simulator | | 285 | | |
| **sum** | | **2,720** | | |

**What the sum says.** On the count above the replacement wins only if more than 60% of its estimate comes true: 2,400
less is estimated, 1,451 is needed. On the scene it is judged on, it needs 1,604 of the same 2,400, which is 67%. The
steps measured so far gave about half of theirs. At half, that message costs about 4,360, which is 400 more than the
target, so it is not shown to win. Without the record's part, 665, it needs 92% of the rest. What the layers save of
the time's own 1,555 is not in the estimate.

**The kept Push and a field that always changes.** `says_no_more` keeps no Put with a timestamp, so each is read
whole. The rest of such a Put repeats: the bytes before the time, then the length of its clock's id, the id and the
payload's head. A kept Push could be two runs of bytes with the time read between them, as its payload's length is
read now.

| of the 1,555 | instructions |
|---|---:|
| gone, named by d9: `lend_view` 382, `walk_chain_with` 180, `MsgPutView` 137, `read_push` 119, `walk_behind_front` 118, `read_vle_inner` 106, `KeyFacts::of` 98, `admit_judged` 90 | 1,230 |
| not known whether it goes: `call_pinned` 112 and the rest not named 213, which hold the time's hand-over to the program | 325 |
| comes back, estimated: the time's nine bytes 45, the second run compared 30, the time put in the sample and handed 30 to 60 | 105 to 135 |
| **less, estimated** | **1,095 to 1,450** |

So the message would cost about 4,100 to 4,460, still 150 to 510 more than the target: it needs the turn's and the
door's steps as well, which the repeat pays in full. It is an estimate and nothing of it is built. It also hides
nothing it does not reach: a Put whose attachment, source or key changes is read whole as now, so the scene where every
record differs keeps a cell of its own, and the layers above are judged there and not by this.

The step that finds nothing comes before the message, and the scene's program calls it; the target is called at the
same time. Nothing in it is to be changed.
Code lines: 384 now, and the target's misses are 228 to 243. The record and the turn hold 153 of them.

**The record's straight read exists in the generator, past wz's pin.** A frame is read by an admission its caller
names (`read_frame_by`). By the document's own rules the known entries are read where they lie and an entry is judged
before it is moved; by a set named at run time the chains go through the walker, as now. How wz takes it:

- **Where it is called.** `read_push` alone at first: a Push, its Put or Del and their entries. The rules are the
  document's wherever `ChainRules::adds_body_rules` is false. In a build without `ext-body-rules` that is known when
  compiled, so one read is built. In one with it the policy names the set at run time, so that build keeps the walker:
  building both reads would pay for both.
- **What is declared hot.** `HOT_DECODE_CODECS` in `xtask/src/main.rs` names `push` already, and what it reaches,
  `msg_put` and `ext_entry`, is hot at those places. The generated tree is one for every image, so an image cannot
  turn a codec's heat off. What an image can choose is the admission, by a type named under a `cfg`: the four images
  keep the walker, unless they are measured to shrink.
- **What else moves.** A kept entry whose body the document names becomes that body's view: the source info of a Put, a
  Del and a Query, a Response's responder, the key of an undeclaration. Their readers in wz read an entry's bytes now.
- **What is left to the generator.** An entry is still moved after it is read, and a chain's keeping is closed out of
  line. A length of two bytes is read in place there already.

It is measured on a branch that is thrown away, and wz's pin does not move for it.

**The record, if the pin does not move.** One walk stays, so wz can cut only what stands beside it: read with
no set of rules on the cursor and judge each entry shown in the hook the reads already have. That takes
`admit_judged` and `judge_entry_body`, 146, and adds about 30. It also puts the rules of the entries in wz's hook
beside the documents that state them, two places for one fact, so it is written here and not recommended. The rest,
about 430, cannot be reached from wz.

**With time, encoding or an attachment.** Not measured by entry: d9 says only that such Puts cost more. By the source
a time and an encoding are fields, read straight; an attachment is an entry of the inner chain and goes through the
same general walk, so it should cost what the QoS entry costs, about 430, and its body besides. The straight read
serves both chains.

**A length of two bytes** costs 36 in `read_vle_inner` from 64 to 1,024 B, and 9 in the target. The first byte is read
in place and every longer length by a loop out of line. The generator past wz's pin reads the second in place too.

**The lent door: a place to receive into.** This is a door of the ABI, and the owner's to decide. No code is made.

A session over the system's sockets has it already: `StreamFlow::receive` hands the free end of its window to the
socket's read, and the library moves nothing. On the program's transport `zext_transport_received` takes bytes
the program holds, so one copy is the least. The target's harness reads by a socket call into the target's own
buffer; that is the form the lent door gives here.

| state of the link's receive | the program may | the session may | next |
|---|---|---|---|
| free | ask for a place of at least `n` bytes | read what the ring holds | lent; or no place, noted as a refused hand-in is |
| lent | give it back unused | read what the ring held before | armed when the stack takes it, which the library is not told |
| armed | nothing on this link but wait: the place neither moves nor goes | the same | done, with a length; or withdrawn, with none |
| done | ask for the next place, at once | read the new bytes | free |
| closing, a place lent | hand the place back, with a length or none | nothing: what comes is dropped | the row is let go of |

- **How long the place stands.** From the lend to the give-back, over any number of steps. The row counts what it
  lent; a row with a lent place is not done, so neither a closed link nor a session let go of frees its storage. A table
  already keeps a row its link still holds after its lender went, and hands the storage back later. A program that lent
  the storage may free it only after the transport's `drop`, as now.
- **One receive at a time.** The next place is another run of the same ring, past the bytes the session still reads. The
  two never overlap, so there is no second buffer, and nothing is allocated after the open.
- **No room.** Nothing is lent and the refusal is noted. The `drained` notice that follows a refused
  `zext_transport_received` follows this one too, by the same word.
- **What is moved.** A place is always one run. A part of a batch at the ring's end, whose rest would not fit behind it,
  is moved to the front when the next place is asked for: nothing is lent to the stack then. It must also wait until no
  callback reads from the ring; if one does, there is no room yet. Less than one batch is moved, and only where the
  ring's end cuts one. An empty ring starts again at its front.
- **The old door** keeps its meaning. It costs one more test, of the lent count. While a place is lent on the link it
  answers a code of its own, which no program that never asks for a place can meet.
- **A stack that receives into buffers it registered beforehand** cannot use the door. It keeps the old one and one copy:
  the same as the other at 8 B but for the copy's call, and about 103 more at 1,024 B, where it loses by about 130.
- **RAM.** The row's count fits in the 4 bytes `accepted_order` gives up (2.10). The window a link takes beside its
  ring is still taken, for a batch no run can hold, until the ring's least length is shown to spare it.

### 2.18 The turn of a marked row asks once (rxs-O)

d9 split the inlined chains of `22299b8a538`: of `read_direct`'s 381 nearly all is spent finding which row to read, and
of `row_turn`'s 256 `walk` holds 60 and the word of the read's facts 23.

| asked now | the change |
|---|---|
| the marked entries are read into a set of rows, then every row made is asked whether it is in the set | the look that keeps the marks keeps apart those of a port or a dial; the entries' own rows are turned, with no set |
| the session's due is read once to know whether it came and once for how long is left | once |
| the turn asks whether a look is owed, and its caller asks the same after it | the turn alone: one that made no look found none owed |
| the row's entry count is read before and after the turn | not at all: only a look places a link or lets one go |
| the facts are packed by seven branches, taken apart for the look, and compared three times | packed with none, read off the word, and compared once |
| whether the thread delivers is asked at the door and again as the read sits | at the door, where the door found the marks |
| the places of the threads that deliver are read at each asking | only while a delivery is counted in |
| what the link owed ends its wait before the read and after it | after it only where it still owed before |

Estimated at 120 to 160 of the 637 from the door's answer to the read. Not measured yet. The reader keeps 4 bytes more,
beside a byte that left room for them. What the turn still holds after it is its frame: `turn_marked`, `row_turn` and
the link's read each save and restore their own registers.

### 2.19 One door for every read the program makes (ST-RX1)

The door of 2.12 to 2.14 opened for a step bounded at nothing (`zext_session_step(.., 0)`) alone. A program of
one thread drives a session by `zp_spin_once`, twice for each message: once with the message there, once with
nothing. Its config bounds a read's wait at nothing (`PICO_SOCKET_TIMEOUT_MS` 0), so its reads wait no longer than
such a step, but they gathered a whole wait to find it out.

**The one condition.** A read's wait is the lesser of what its caller gives and what the config does
(`Session::program_wait_us`), known before the seat and with no lock. Where it is nothing the door is asked
(`Session::read_for_program`). `zp_spin_once`, `zp_read` and the session step enter here, and the door that stood
in `step_at` goes. The read task and the driven read enter past it, at `read_direct`, as before.

Measured by d9 on main `3277bf771a9`, the one-thread form, instructions for a message of 8 B: 5,910, against
4,250; L1 misses 373 against 205. What follows is estimated and not a result.

| step | now | with the door |
|---|---:|---:|
| the empty step: `zp_spin_once` 36, `read_direct` 42, `pump` 126, `seat_wait` 217, and the wait asked of the stack | 421 and the wait | 170 |
| the receiving step: the same head, then the row's turn and the walk | the head as above | the head becomes the door and `turn_marked` |
| both, for a message of 8 B | 5,910 | 3,800 to 4,200 |
| L1 misses | 373 | 240 |

At the upper end 50 instructions are left under the target; B1 (-148) lies on top of this step and is not in
it. About 30 L1 misses stay over the target: the lines of `read_direct` and `walk_lent`, and the walk's unit.
A message passes the same bodies below the door as before: the door ends only the step that finds nothing.

**The stack is not less.** The deepest chain goes through the turn of a row to the walk, with no frame of
`seat_wait` under it.

Measured by d9 on `eae609a9fac` against main `9abbb284680`, the one-thread form. The branch holds rxs-M (2.14) too,
which that main does not, so what follows is the two steps together: the door opens, and past it rxs-M turns the
marked row.

| scene | main | branch | target |
|---|---:|---:|---:|
| instructions, receive 8 B | 6,173 | 5,069 | 4,250 |
| instructions, receive 1,024 B | 6,411 | 5,307 | 4,259 |
| instructions, undeclare a publisher, second session | 4,508 | 3,493 | 4,238 |
| instructions, a warm open's second session | 32,646 | 27,623 | 30,094 |
| L1 misses, receive | 383 | 384 | 206 |
| L1 misses, undeclare a publisher, second session | 245 | 277 | 240 |
| L1 misses, declare a publisher, second session | 281 | 319 | 307 |
| stack at its peak, second session | 7,768 | 7,864 | |

The receive did not reach the 3,800 to 4,200 estimated: what is left is under the door (`read_direct`, `row_turn`, the
walk). Its L1 misses did not fall, and two scenes grew by 32 and 38: `read_direct` and `row_turn` lie side by side, and
the step that makes them one body is rxs-U.

**What the stack grew by, and what gives it back.** The frames of the peak, inner ones equal to the byte:
`row_turn` 272 to 256, `pump` 176 gone for `read_direct` 224, `zp_spin_once` 48 to 112. The last was
the door's own: what it left the read (`StepRead`) was six words of the program's frame, and four registers were saved
for values the door kept over its call of the clock. It leaves two words now (the clock, and how long from
there nothing is due), the marks read anew in the seat, and reads the clock before the words it holds against it. The 48 of `read_direct` over `pump` go with rxs-U.

**The branch whole.** Measured by d9 at `9e1b333940e` against main `cbb475cae40`, the one-thread form: rxs-K, rxs-Q, rxs-F,
rxs-M, ST-RX1 and ST-RX2 together, no step's share known apart. Of 766 cells 151 were lost and 134 are: 20 lost no more,
3 lost now.

| scene | main | branch | target |
|---|---:|---:|---:|
| instructions, publish 8 B | 4,392 | 2,944 | 8,823 |
| instructions, receive 8 B | 6,148 | 5,033 | 4,286 |
| instructions, undeclare a publisher, second session | 4,538 | 3,423 | 4,238 |
| instructions, a warm open's second session | 32,461 | 27,382 | 30,217 |
| L1 misses, a gathered receive | 376 | 508 | 168 |
| L1 misses, a gathered receive of deletes with options | 428 | 553 | 521 |
| L1 misses, declare a publisher, second session | 297 | 315 | 298 |
| L1 misses, declare a subscriber, second session | 747 | 822 | 825 |
| stack at its peak, second session | 7,320 | 7,384 | 5,656 |

No cell's instructions grew. The L1 misses grew where many messages are gathered and in the second session's
declarations; the last three L1 rows are the cells lost now, the subscriber's judged so at 822 against 825. What made
them grow is not known: no line count was made at this tip. The next step, ST-RX3, is judged by the gathered
receive. The stack grew 64, its frames not counted anew. The images against the same main: nostd -16, pdef
+1,312 (`seat_wait` 848 of it), api +1,296, ship +1,108, RAM +0 in the four. What each grew by is owed in
`turn-work.md`, section 8.

**The empty step (ST-RX2).** Every message has three of them in the compared scene, so a line of the door counts three
times. Taken out of it: whether the thread delivers (asked where something is there, before the seat), a second read
of the thread's word in a session its application drives, a second count of the links up and the remainder of the
division a wait becomes milliseconds by. About 70 instructions a message, estimated from the lines and not measured.

**What stays**

| left | why | estimate |
|---|---|---:|
| a session that joined a group | the walk of the group's row tells a read of no flow (`ReadTook::NoDatagram`), and the marks that would open the door leave a group's out | it keeps the 1,700 to 2,100 for each message this step takes elsewhere |
| a build whose stack tells no input held (sockets alone) | the door reads marks, which only the program's transport keeps | the door is not compiled |
| a build whose session takes its dial role's face alone | it keeps no due beside the lock | the door is not compiled |

**What must not change**: a session whose config gives a read a wait keeps its sleep, its deadline and its wake.
Its bound was already held to the config's in every wait gathered (`Timing::own_waits`), so the lesser of the two is
the wait it made.

| said | test |
|---|---|
| a read of a session that waits for nothing ends at the door | `a_read_of_a_session_that_waits_for_nothing_ends_as_a_step_does` |
| a read of a session that waits makes its wait, though a step left word that nothing is there | `a_read_of_a_session_that_waits_makes_its_wait_though_a_step_found_nothing` |
| its wait is ended by a wake | `a_get_asked_during_a_programs_read_ends_its_wait` |

### 2.20 One way of making a wait (rxs-W), not designed yet

The steps rxs-K to rxs-M grew the wait and nothing took it back. From main `9abbb284680` to `b8bb984f012`, bytes:

| body | pdef | api |
|---|---:|---:|
| `seat_wait` | +635 | +734 |
| `SiteFacts::wait` | +79 | +79 |
| `poll_on` | +76 | +76 |
| `wait_rows` | +53 | +53 |
| `placed_wait` | 0 | +84 |

The fix that keeps a row in its reader's wait while the holder of its place writes (`134852079a0`) added to it: nostd +16,
pdef +144, api +144, ship +64, RAM +0, of which `seat_wait` is +158 in pdef. It is a defect fix, right by itself, and its
bytes are owed here.

**Target**: these bodies together, in pdef and in api, at or below what they were at `9abbb284680`, and nostd's 16 repaid.

The way: a wait is made one way, and the one that puts its entries anew at each wait goes (2.7). It stays today for the
links whose stacks move an entry by their own timer and tell no row of it, QUIC's and DTLS's. **The design answers
first** which row tells their dues: whether each stack writes its due into the row's one due cell, so that the wait
reads the least of the rows' cells and nothing of a stack. It is written after rxs-F1.

### 2.21 A kept Push is known by the bytes before what changes (rxs-F1)

In the scene of 2.17 a Put's time and payload are another each time and all before them is the same. A kept Push was
known by its bytes up to its payload's length, and one with a time was not kept. Now it is known by its bytes up to its
Put's header, that byte among them, which says which parts follow: the time, the encoding, then the payload's length. A
repeat reads those by the codecs' own readers; the key, its row and the call come from what was kept.

- One reader: a run is this read repeated, and a Push that says neither part reads its length as before.
- A Put with an extension other than one attachment is read whole. An attachment and a deletion are
  known again since V2 (2.23), a source since rxs-S1.
- The header is found by reading the Push from its front, so a number not written shortest changes nothing (V2).
- The build of one thread hands its repeats by the same body, in a step of its own below.

**What is known again, and what is not.** The front is compared, never what changes: a time's digits and an
attachment's length lie behind it, so none is passed over by a compare.

| the record | what happens |
|---|---|
| the same front, channel and priority; behind it a Put or a Del, with any of a time, an encoding, one source and one attachment, or none | a repeat; what is behind the front is read |
| another set of parts than the last, or another encoding | a repeat (since rxs-S1): the header and the encoding are read again |
| an extension on the body that is not its source or its one attachment (the mark of shared memory, a stack of times, one not known, a second one) | not kept, read whole |
| a source with no number, with bytes behind it, or whose zid ends in a zero | no repeat: the whole read judges it |
| a record cut anywhere, a clock's id past sixteen bytes | no repeat: the whole read judges it |
| a key on an id of our own space, a key and front past 88 B, a key more than one subscriber hears | not kept |

**One compare.** Four Pushes are kept where there are threads, and the four were compared from the first place at each
record: a publisher whose Push lay in the fourth paid four. The one found last is compared first, so the Pushes of one
publisher are known by one. d9 measured the branch before this (`aa2dd155ce0`) at 70 to 580 instructions a message over
its parent in the cells with a priority, an express mark or a batch; what this gives back of it is not measured yet.

**What a link holds.** By the compiler, x86-64, a link's kept Pushes are 496 B in the build of threads and 136 B in that of
one thread, which held none. Before, each kept Push had a room for its key and one for its front, and each link the handle of
the receive pool: about 900 B with threads, by its fields.

| the bytes of one | B |
|---|---:|
| the key and the front in one room, the key once where the front holds it | 88 |
| how much of the room is written | 8 |
| where the key and the front lie in it | 4 |
| whether one is noted, the body's header, the channel, the priority, a put or a deletion, the reliability, the QoS, whether it is plain | 9, and 3 of padding |
| its subscriber's row | 8 |
| once a link: the count of the rows, the three places, whether any is kept and 3 of padding | 16 |

The pool's handle lies once in the session now, read with nothing of the session held (`RxShares`).

**Two estimates of it.** 2.17 says 4,100 to 4,460; d9's design says 3,750 to 3,800.

| line | 2.17 | d9 | the difference |
|---|---:|---:|---|
| the message it starts from | 5,556, less what goes: 4,001 | 3,666, plus what comes | 335: the scene's plain mean holds one Push of eight that is read whole |
| `call_pinned` 112 and 213 not named | 0 to 325 go | all go | 0 to 325: a plain repeat pays neither, so d9's holds unless handing the time keeps some |
| the time read and handed | 105 to 135 | 80 to 130 | none to speak of |

From one starting message the two agree. The cell is judged on the mean, the Push read whole among its eight, so the
step alone comes to about 4,100 to 4,140 and does not win: 150 to 190 more must go.

d9's pair of the plain put at `22299b8a538`, the kept Pushes off and on, says where the open lines lie. Each number is
of a put, a mean of eight.

| line | off | on | what it says |
|---|---:|---:|---|
| `call_pinned` | 148 | 16 | the whole read's alone: it goes with a repeat but for the one Push of eight |
| the 213 not named: `sample_of`, `judge_entry_body`, `fan_reaches`, `WireexprView`, `PublicationBody::lent`, `ExtEntryView`, `hears` | 300 | 30 | the same. They are the whole read's bodies: that they are those of the 213 is read from their being in no repeat, not from a profile of a put with a time |
| the first Push's, in the mean of a scene of repeats: the read's bodies 169, `note` 10 of them | | 169 | what is taken off the whole read comes off here by an eighth: the chain of one entry 44, `KeyFacts::of` 14, the empty value 3 |
| `begin_repeat` | 0 | 46 | a repeat's own, once a frame |
| copies of memory | 59 | 122 | 63 more with the repeats than without. Not known yet whether the first Push's or each repeat's |

So the sum for the scene is 4,100 to 4,140, less 120 to 160 by rxs-O, less about 60 by the whole read's rows above:
3,880 to 3,960 against 3,952. That is at the line and not a win that is shown; the 63 of the copies are the next thing to
read. All of it is an estimate.

**The build of one thread** hands repeats by the same body: `push-runs` no longer asks for `threads`, and the single-threaded
profiles that are twins of one with the capability carry it. Its link keeps one Push where the others keep four, so what a
link holds grows by one kept Push, 136 B by the compiler, and nothing by the messages. Left of a receive there are 647
instructions, all in the read (d9, `904b84d5d7c`): the walk of the extensions 309, `pin_walk` 177, `MsgPutView` 146,
`read_push` 136, `KeyFacts::of` 112. A repeat runs none of them. In a batch of
sixteen the target takes 18,432 instructions and this build 43,587, 2,724 a message, where the build of threads takes 469
(d9, main `3d42cc1a496`). That distance is the kept Push's. This step is not measured yet.

### 2.23 One body reads what a publication says after its key (rxs-V), V2 and V1 built

d9's cells of main `3d42cc1a496`, the build of threads, the program reading the attachment and the encoding it is handed.
Sixteen messages in one batch, the target's and then ours:

| what each message says | instructions | L1 misses |
|---|---:|---:|
| a payload | 20,371 / 7,506 | 215 / 257 |
| a time | 24,899 / 39,994 | 258 / 476 |
| an attachment | 40,675 / 47,026 | 328 / 478 |
| an encoding | 21,731 / 39,884 | 242 / 465 |
| a payload in two slices | 20,371 / 7,736 | 253 / 301 |
| a deletion | 43,187 / 33,552 | 345 / 427 |

One message by itself: an attachment 4,960 / 6,473, an encoding 3,776 / 6,035, a deletion 5,179 / 5,628.

**The cause is one.** A message that is no repeat is read whole, and only a plain Put repeated before rxs-F1. rxs-F1 takes the
time and the encoding in, but hands each such message in a call and a delivery of its own, and reads the same encoding each
time. An attachment and a deletion are still read whole.

**The structure.** What a publisher's messages share is what comes before the body: the Push's header, its key and its own
chain. What each says of itself is the body: a Put or a Del, its time, its encoding, its chain, its payload. So:

| part | what it is |
|---|---|
| the front kept | the bytes up to the body's header, that byte among them; a Push that begins with them has the same key, QoS, rows and parts |
| the encoding kept | its bytes. A body whose encoding begins with them takes the one kept, and reads none. Where no time comes before it, it is part of the front, and the message costs what one with a payload alone does |
| the tail | one body reads the rest in the order of the wire: the time, the encoding where it is another, the chain once, the payload. An entry is judged where it is read, so one the rules refuse ends the read there |
| the stretch | every message of one front is handed in one delivery and one call, whatever its tail says |

A Push whose front is not kept reads its key and its chain, and then its body by the same tail. The two ways differ in who
says the key and the rows, and in nothing after it.

**The stretch asks for one store.** `SampleCallback::hand_each` asks today that its samples differ in their payload alone,
because the C sample's views of the other parts are written when a program first asks (`SampleMarshal::bound`), and one
written of the first sample would answer for the second. A stretch whose tails say other parts clears those bits before
each call; the encoding's bit stays while the encoding is the one kept.

**The chains.** `walk_chain_with` at 416 for an attachment is two chains walked once each, the Push's own (its QoS) and the
body's, read from the source. The front takes the first away. The second is one entry, for which the walk of a chain
of any length costs 206. The straight read is SCE's to give (`read_frame_by`, asked for as F2). Until it stands the tail
calls the walk that is there. `admit_judged` is not a chain's: it admits a frame's sequence number (`sn.rs`), 103
a frame.

**What it deletes** from the receive of a lent Push:

- `PushView::decode_with` in the walk's read of a Push, and with it `MsgPutView` and `MsgDelView` there. The owned parse and
  the observer keep them.
- `PublicationBody::lent` for a Push, and the part of `sample_of` that copies a body's fields.
- `says_no_more`, `bytes_after_header`, `bytes_of` and `read_parts` of `repeated_push.rs`: the tail says where it began.
- `FrameRepeat::says_payload_alone` and the delivery of one message it makes.

**Target**: a message in a batch below 1,534 for each part it may say, and each batch above at or below the target's
instructions. The estimate, not measured: a plain repeat is 469 a message now (7,506 over 16, the batch's share in it). A
time adds its read and one store, 105 to 135 by 2.17; an encoding that is the one kept, a compare, about 20; an attachment, the
walk's 206 and its field, about 240; a deletion, less a payload. So each comes to 490 to 720.

**The images**: each step is written with its four. A build with no `push-runs` keeps no front, and has the tail alone in
the place of the views: the target there is no byte more.

**L1.** Our batches miss more in every form, the plain one too: 257 to 215, 42 a batch and not a message's (16 repeats run the
same lines). Which they are is not known. Two guesses from the source: the four kept Pushes are about 1,000 B that a
look for the front walks, a line or two of each; and a batch's first message runs the bodies of a repeat beside those of the
read. The next reading that parts code lines from data lines says which.

**Order**, each landing by itself: V2, the tail reads the body of a repeat, an attachment and a deletion with it; V1, the
stretch takes any part, and an encoding with no time before it is of the front; V3, the Push read whole reads its body by the
tail, and the bodies above go. V2 goes first: d9's cells of rxs-F1 lose on an attachment, all options and a batch of deletions.

**V2, as it is built** (`rxs-V2`), its cells in one thread measured and won (the row says them):

| part | what it is |
|---|---|
| the front | up to the header of the Put or the Del, found by reading the Push from its start: its key and its own chain by their readers, so a Push with a QoS is kept with it |
| an attachment | taken where the body's one extension is its own body's attachment and says that none follows. Any other chain is the walk's, which picks and judges among entries |
| no judge asked | neither set of rules reads an attachment's bytes, which a test holds: a rule that comes to read one turns it red |
| a deletion | its front ends in the Del's header. It says a time and an attachment, no encoding and no payload |
| a message that can be no repeat | a link that keeps nothing is asked for no stretch, and forgetting writes one word there. The call of a run begins and ends in the read of its run, so the sink of a frame holds none and ends none at each record |

- It deletes the front found by counting back (`bytes_of`, `bytes_after_header`, `read_parts`), the refusal to keep a deletion
  or a Put of no payload, and the run's call in `DirectSink` with its three ends.
- What a link holds is the same by the compiler: 496 B with threads and 136 B in one thread.
- A length of two bytes, a payload's or an attachment's of 128 B to 16,383 B, is read where it lies (`rxs-N`), and a
  longer one by the reader of any length. Estimated at 40 a message, not measured. The same step writes each part
  straight to the sample and checks the body's header once, as the Push is kept: V2 checked it at each repeat and
  copied the parts by a value of their own, 21 a message with a time and 19 with an encoding by its cells.

**V1, as it is built** (`rxs-V1`). What it does with another encoding was changed by S1 below:

| part | what it is |
|---|---|
| an encoding with no time before it | one of the bytes the Push is known by. The Push is kept as one that says none behind them, so a repeat with nothing else runs the read of a payload alone, and its sample says the encoding once a stretch |
| where there is no room | an encoding that ends past the 88 B of a kept Push, or whose packed id is wider than two bytes, stays each repeat's to read, as in V2 |
| another encoding | in V1's first form another front, so another kept Push: a publisher that took turns among eight was read whole each time, where V2 knew it. One such receive went from 3,880 to 6,324 instructions and sixteen in a batch from 18,199 to 43,110 (d9, with threads, `bd451fe66a8` to `1e7dab9f3d6`), so V1 lands with S1 alone |
| behind a time | read by each repeat. Comparing it with the kept one costs what reading a number of one byte costs |
| the stretch | every message of one front in one delivery and one call. All of one front write the same parts, so nothing of one is left in the next |
| the C sample's views | all are taken for unwritten between two messages, by one store. The encoding's view is written again where the program asks for it: telling that it need not be would ask a question of each message of every stretch |

- The arms no repeat takes, in its hand and in the program's hand-in of a link's bytes (`received_meta`), are said cold
  where they stand (`core::hint::cold_path`): they lie behind the body with no call and no body of their own.
- It deletes `FrameRepeat::says_payload_alone`, `FrameRepeat::payload`, the delivery of one message they made, and the kept
  kind of a sample, which the body's header says.
- What a link holds is not to grow: where the encoding's schema lies and its packed id take three bytes, within the padding.
- Left: a message that is no Push on a link that does keep one is still asked, and forgets it.

**S1, a repeat is told by its front alone** (`rxs-S1`). At main `705ac2c67ac` d9 counts a
receive of a Put that says a source, with threads and in one thread, and the same with none:

| receive | with a source | with none |
|---|---:|---:|
| one | 6,022 / 5,993 | 3,469 / 3,044 |
| sixteen in a batch | 49,898 / 55,139 | 6,877 / 6,737 |

The source itself is not what costs: `says_no_more` kept no such Push, so each was read whole. The one thread's
5,241 more in a batch are the same reading, by `hand_lent_push_held`.

What is among the bytes a Push is known by is lost where a publisher changes it: V1's encoding, and as well a
source, which two nodes on one key say in turn, or the header, which moves when a part comes and goes. In a build of
one thread, which keeps one Push, each of those puts out the one kept. So the front is what comes before the body,
and nothing of the body is.

| part | what it is |
|---|---|
| the header and an encoding right behind it | kept behind the front as the last record said them. A record is compared with all of it in one go, so one that says the same runs V1's read, and one that says nothing but a payload V2's |
| a record that says another | the front is compared alone, and the two are read of the record. At the start of a stretch they take the place of the kept ones (`RepeatedPush::turned_by`); within one the next is compared with the record's own bytes, where they lie, and nothing is copied (`FrameRepeat::next`) |
| the source | read of each record where it lies, as its time is: its zid is named in the frame. No node's is kept |
| what the whole read may refuse of a source | a zid of zeros, bytes behind the number, a number or an entity past 32 bits: no repeat, so the rules of the session judge it |
| a session's own sample come back | an engine whose reads are told who the session is drops it by its zid. The engine that keeps Pushes tells its reads of none, and hands it on as it did; a test holds that |

- One stretch takes every record of one front, a put after a deletion as well: `turn` writes each part of the sample anew.
- The receive buffer is named once a stretch, not once a record. That a payload of no byte keeps none is asked where one
  is kept (`ByteBuf::try_clone`, `SampleParts::write_kept`).
- A let-go owed as a stretch begins is told as a move of the count each record asks, so no record asks a second question.
- A sample's record names its source where the bytes lie (`SourceRef`), as it names its timestamp and its encoding. Who keeps a
  sample past its callback copies the zid with the rest it copies: `SourceRef::to_info` in the engine's own keepers, and the
  one block of a kept C sample.
- It deletes the `&mut Option<SourceInfo>` each way of a receive carried down to `sample_of`, the 16 bytes copied into it
  with no holder to keep them, `SampleParts::source_info` with its pointing anew, and the kept key's place and the kept plain
  mark of `RepeatedPush`.
- What a link holds is the same.

**Measured** (d9, instructions a receive, `bd451fe66a8` to the step with the group lane's in one tree, `5a325e2b08f`; the
one thread's build has `push-runs` on, as its package does; the reference's figure where it has one):

| receive | one, threads | sixteen, threads | one, one thread | sixteen, one thread |
|---|---|---|---|---|
| with a source, one node's | 6,001 to 3,646 (5,037) | 49,891 to 10,248 (41,937) | 5,984 to 3,260 (5,628) | 55,160 to 10,402 (40,128) |
| two nodes' sources in turn | 6,001 to 3,646 | 49,891 to 10,248 | 5,984 to 3,260 | 55,160 to 10,402 |
| a source here and gone | 4,719 to 3,735 | 37,807 to 10,468 | 4,514 to 3,342 | 46,472 to 10,872 |
| a deletion with a source | 5,790 to 3,551 (5,719) | 46,523 to 8,736 (52,849) | 5,782 to 3,165 (6,189) | 51,936 to 8,890 (49,104) |
| of one encoding | 3,702 to 3,584 | 15,345 to 9,062 | 3,311 to 3,197 | 14,789 to 9,260 |
| an encoding of eight in turn | 3,880 to 4,086 (3,796) | 18,199 to 15,591 (22,081) | 3,489 to 3,692 (4,379) | 17,643 to 16,029 (20,144) |
| a put and a deletion in turn | 3,449 to 3,563 (4,358) | 12,877 to 7,630 (30,569) | 5,393 to 3,169 (4,853) | 39,002 to 8,034 (27,728) |
| plain | 3,608 to 3,612 | 6,838 to 6,877 | 3,200 to 3,198 | 7,091 to 7,075 |

None of the 25 functions of the read of a whole Push that a changing encoding called at `1e7dab9f3d6` is called.

**Owed**, and the next step's: one receive whose body does not begin as the last's, 206 more with threads and 203 in one
thread for an encoding of eight in turn (which loses to the reference with threads, as it did before by 84), 114 with
threads for a put and a deletion in turn; one of one encoding, 26 over what the first form of V1 took, 3,558; sixteen
plain ones, 39 more with threads. A record that turns the kept Push is compared twice and copied into its room, which a
stretch of one gets nothing back for.

**S2, nothing of a body is kept** (`rxs-S2`):

| part | what it is |
|---|---|
| what is compared at the start of a stretch | the front alone, once. The header and the encoding S1 kept behind it, and `RepeatedPush::turned_by` that wrote them anew, are gone |
| the first record of a stretch | its body is read whole where it lies (`RepeatedPush::first`) |
| each one behind it | compared with the front, the header and the encoding of the record before, in the frame itself; where they differ, the front is compared alone and the body read (`FrameRepeat::next`) |
| an encoding | an id of one byte or two and a schema's length of one are read with no cursor, and any other by the codec's reader (`read_encoding`), as one is now read at each stretch |
| what a link holds | less by the kept encoding's id and place |

So a stretch of one pays one compare whatever its body says. Asking first whether a second record follows would add its own
cost to each of them.

The step of a stretch is a type of its own (`FrameStretch`, `SampleStretch`), laid always in the one loop a stretch is made
for, a C callback's; every other form of a callback asks for it by one body out of line (`next_apart`). As a closure asked
for at five places it was laid in or called as the compiler weighed it: this step's first form (`042ece90fe1`) had it called
with threads and laid in with one, 969 instructions of sixteen plain ones, and that batch took 7,254. The bytes the next
record is compared with are handed by value where they change, so none is read from memory again for each record.

**Measured** (d9, instructions a receive, the receive buffer's step `c6f2f601319` to this one on it, `c159ebfe967`; the
reference's figure where it has one):

| receive | one, threads | sixteen, threads | one, one thread | sixteen, one thread |
|---|---|---|---|---|
| plain | 3,498 to 3,450 | 6,793 to 6,760 (20,641) | 3,025 to 2,977 | 6,901 to 6,346 (18,743) |
| of one encoding | 3,468 to 3,455 (3,792) | 8,946 to 8,933 (22,017) | 3,021 to 2,995 (4,375) | 9,054 to 8,518 (20,080) |
| an encoding of eight in turn | 3,956 to 3,619 (3,796) | 15,251 to 13,723 (22,081) | 3,502 to 3,159 (4,379) | 15,599 to 13,278 (20,144) |
| a put and a deletion in turn | 3,449 to 3,224 (4,358) | 7,547 to 7,164 (30,569) | 2,995 to 2,768 (4,853) | 7,860 to 6,733 (27,728) |
| with a source | 3,533 to 3,515 (5,037) | 10,165 to 10,222 (41,937) | 3,086 to 3,062 (5,628) | 10,228 to 9,814 (40,128) |
| a source here and gone | 3,622 to 3,399 | 10,385 to 10,038 | 3,168 to 2,943 | 10,698 to 9,607 |

What S1 owed on instructions is paid. **Owed** by this one: sixteen with a source take 57 more with threads, and sixteen
deletions with one 62, in `read_body`; why is not read yet.

**First-level misses**, twenty link orders, 95 %, twenty receives: nine fewer than the reference, six not told apart, five
more by 8 to 11: one of an encoding, of a publisher's encoding and with a time in one thread, sixteen of an encoding of either
with threads. They are code, and of the functions every receive runs: a turn's code ends about where the first level does.

**S3, a source is one value wherever it is read** (`rxs-S3`). S1 names a sample's source where its bytes lie
(`SourceRef`: the zid as a slice, the entity and the number). A query, a reply and an answer still read it into the
24 bytes of a `SourceInfo` and lent that, so each of them kept room for one and copied a zid of any length into it:

| who | before | now |
|---|---|---|
| a query a link brings (`AskedQuery`, `QueryRef`) | the copy in its record, lent by reference | the value, its zid in the frame |
| a reply a link brings (`LentBody`, `ReplyRoom`, `ReplyRef`) | a copy laid in the caller's room | the value; the room holds the composed key alone |
| an answer of a queryable or of a cache (`AnswerParts`, `PartsKind`) | `answer_from_ring` copied each record's | the value, its zid in the ring |
| a record of a cache or of a held sample | the 24 bytes | three words and the bytes the zid has |
| a sample or a query kept past its callback | `SourceRef::to_info` where it is kept | the same: the one place left that copies |
| a C sample in a build with no `z_sample_source_info` | the source copied with a clone and never read | none kept (`SampleMarshal::source_parts`) |

The four views of a kept C sample are written by one body (`SampleMarshal::write_over`), which a kept sample and a kept
reply had each laid in.

The end of a stretch that hands and moves nothing now fails its build's assertion, and a build with none ends the read:
the engine asked again without end (`hand_repeats`).

**Measured**, bytes of the images against `70001b58307`, RAM 0 in each; beside it what S1 and S2 had added:

| image | S1 and S2 | S3 | left |
|---|---:|---:|---:|
| nostd | +64 | -176 | -112 |
| pdef | +400 | -400 | 0 |
| api | +1,344 | -528 | +816 |
| ship | +1,184 | -732 | +452 |

**Left in api and ship**: `QueryMarshal::write_at`, `SampleParts::write_kept`, `send_on_advanced`,
`lend_view` of a Request and `Record::write`, 85 to 153 bytes each, where the parts of a source are written one by one;
and the receive buffer's own bodies of `rxs-B4-1` (`shared_head`, `try_clone`, `share_of_cell`). `rxs-S4` repays
them. No instruction of a receive was counted on this step.

**S4, a source is its bytes** (`rxs-S4`). The body of the source extension says its own length: a nibble for the zid, then
two numbers, each a VLE. So `SourceRef` is that body where it lies and nothing else, one slice in place of the zid's slice
and two numbers, and `SourceInfo` is the same bytes with a place of their own:

| who | S3 | now |
|---|---|---|
| a Request, a Response and a Push that state one | wrote its nibble, its zid and its numbers (`Layout::identity`) | lay the run (`Layout::zbuf`) |
| a record of a cache or of a held sample | three words and the zid's bytes | the run behind the one byte of its length |
| a kept C sample or query | copied the zid, and the two numbers beside it | copies the run |
| a source this process states | the parts kept, written at each send | written once, by one body (`SourceInfo::laid`), and lent from there |
| who asks for a number | read a field | `SourceRef::eid_and_sn`, one walk of the bytes behind the zid by the slice reader (`vle::read_vle_u64`) |
| whether a body is whole | `read_source_info`, by a cursor for each number | `said`, the same one walk, out of line |

- A source of no node is no value: `SourceInfo::new` takes 1 to 16 bytes of a zid, `z_source_info_t::checked` is the one place
  that reads the C ABI's null source, and no writer and no reader asks again whether a zid is empty.
- An answer of a query is lent to the engine (`QueryAnswer` holds a reference), where it was moved by value.
- A push's metadata takes its source by reference, as its timestamp.
- A build without `unstable-api` has no source field in any options, and reads none: `SendParts::source_info` is `None` there
  before a field is looked for.
- It deletes `sample::read_source_info`, the sequence number `Layout::identity` wrote (which is a replier's identity alone
  now), the source's numbers in the records' layout, the copies of the zid apart from its numbers in
  `QueryMarshal::write_at` and `SampleParts::write_kept`, and the filters for an empty zid.

**Measured**, bytes of the images against `74feb83c2f1`, RAM 0 in each; beside it what the three steps before had left:

| image | left by S1 to S3 | S4 | the four steps |
|---|---:|---:|---:|
| nostd | -112 | -208 | -320 |
| pdef | 0 | -984 | -984 |
| api | +816 | -848 | -32 |
| ship | +452 | -668 | -216 |

**The 57 and 62 of `read_body`** that S2 owed are not the source's: `source_at` is the same in S1 and S2. What S2 changed on
that way is `read_stamps`. S1 asked once whether a time or an encoding follows, and S2 asks for the time and then for the
encoding, a test and a branch more for each record that has neither: 32 of a stretch of sixteen. The other 25 and 30 have
no line of the source to them and are not explained. S4 leaves that as it is, and the instructions of a receive were not
counted on this step.

**S5, a source is what its read judged** (`rxs-S5`). The codec's read of a source, and of a replier's name, now judges the
body as its document says it and hands its parts, and keeps no run of the whole body. The run of S4 would be a second walk of
bytes already judged. So the wire's form is one writer's and one reader's, and everything between holds the parts:

| who | S4 | now |
|---|---|---|
| `SourceRef` | the body's run | the zid where it lies, and the two numbers in the order the body says them |
| a view's source | read again, by `said` | `SourceRef::judged`, one question for the 32 bits of both numbers |
| bytes no view judged (a repeat of a Push, an owned chain) | `said` | `SourceRef::read`, the one reader |
| a Request, a Response and a Push that state one | lay the run | `Layout::source`, the one writer, by the body a replier's name is written by |
| who asks for a number | a walk of the bytes | a field |
| a record of a cache | the run behind its length | the two numbers and the zid's length, and the zid behind them |
| a reply left past its read (`LentBody`, `ReplyAsk`) | the runs of its source and its replier, read as it was handed | their parts |

It deletes `SourceInfo::laid`, `SourceRef::kept` with its unsafe contract, `bytes`, `eid_and_sn`, `id_and_sn` and `said`.
A Hello is read by its document as every other message is, where the build has one rule for its chain
(`ScoutingExtRule::HELD`), so such a build links no walk by a set.

**Owed: instructions.** S4 made a source its bytes for who receives one, sends one on and keeps one. Those are the cells that
must not lose, each against the commit before S5:

- a receive of a put with one node's source, with two nodes' in turn, with a source here and gone, and of a deletion with a
  source: one and sixteen in a batch, with threads and in one thread;
- a kept C sample with a source, and an advanced cache's record of one, kept and replayed;
- a put, a query and a reply that state a source.

`SourceRef` takes 24 bytes on a target of 64 bits, 16 before, so a query and a reply each hold eight more.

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

**Step rxs-L1, as it is built,** moves a ring's bytes in one copy where they lie straight; the second copy of an
empty rest is gone from `RxRing::push` and `take_into`. The copy itself is taken out by rxs-R (2.10), which reads
the batch where it lies in the ring. What follows is the form first drawn for it and not built.

A stream link of the program's transport takes the program's bytes into the
room of the link's stream buffer, where the framing reads them. The ring keeps only what does not
fit, and a datagram, whose bounds it keeps. This is one copy, as zenoh-pico's read is.

The constraint is the one `StreamFlow::receive` states: a lent batch is not written under. So
bytes the program hands while a batch is lent go to the ring, and the next receive takes them as
today.

- Deletes: the ring's copy for a stream link with room (`RxRing` push and `take_into` on that
  path).
- The files are the transport lane's (`app_link.rs`, `app_link_table.rs`), as one-read step 1's
  are (`one-read.md` section 8, question 1).
- Estimate: 160 to 180 off receive/8's link read of 1,247: `take_into` 79, `RxRing::push` 37 and one
  copy of the bytes. The holds of the table and the framing stay. Not measured.
- Taken over and counted again in `decl-receive.md` 9: 95 of an item of one record, 137 of one of two (E).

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
| IDLE-1 | turn | `IDLE-1`, after rxs-W3 | yes | a step that finds nothing; no wait in the step that reads |
| rxs-K | turn, over sockets | `rxs-K`, after IDLE-1 | yes | a receive and an idle step over sockets, 2.7 |
| rxs-Q, rxs-F, rxs-M | turn | the same names, after rxs-K | yes | receive/8 and the empty step, 2.9, 2.11, 2.14 |
| rxs-T1 | tables | `rxs-T1`, after `LG-2` | yes | tables, decl/sub, decl/qbl, undecl/sub |
| rxs-T3 | tables | `rxs-T3` | withdrawn (4.3) | |
| rxs-T2 | tables | none until read | | `from_utf8` a declaration |
| RX-2 | turn, over sockets | `RX-2` | yes | waits and kernel cycles a message |

Each step lands as it is ready, its deltas written in its row, with the tests of its area green.
The cell is judged when they are done: the totals of section 1 against zenoh-pico's, no second
path, no RAM grown.

### 6.1 What the steps leave, decl/sub

The reference is beaten at -3,880 (12,118.5 against 8,238). The steps above, with two not yet rows,
come to about -3,300 to -4,000 (estimates, not measured). The sum counts rxs-L1, whose link read is paid
by a declaration as by a Push:

| layer | wz now | zenoh-pico | steps | after, estimated | left against zenoh-pico |
|---|---:|---:|---|---:|---:|
| link read | 1,784 | 145 | rxs-L1 -170 | ~1,614 | +1,469 |
| batch and frame head | 453 | 474 | | 453 | -21 |
| message decode | 1,032 | 652 | DEC's straight read of the Declare (section 5), -200 to -445 | 587 to 832 | -65 to +180 |
| dispatch | 4,650 | 1,022 | one-read 4 and 5 -1,362; `dispatch_declare_record`'s path -150 to -300 | 2,988 to 3,138 | +1,966 to +2,116 |
| tables | 3,593 | 732 | rxs-T1 -1,200 to -1,500; rxs-T2 -243 | 1,850 to 2,150 | +1,118 to +1,418 |
| callback, memcpy, harness | 606 | 828 | | 606 | -222 |
| total | 12,118.5 | 3,853 | | ~8,100 to ~8,800 | +4,245 to +4,940 |

The two not yet rows: the Declare as a hot root of DEC waits for SCE's straight read, and
`dispatch_declare_record`'s path (405 self, with `DirectSink::declare`'s 270) is not read line by
line yet. rxs-T1 is narrowed in `decl-receive.md` (6), and what it takes from this case is that
note's to say.

After these steps decl/sub lies between 140 under the reference and 555 over it, so they do not
settle it, and it stays 2.1 to 2.3 times zenoh-pico's. What is left is the next target of this map, not opened as rows:

- **Dispatch, +2,000.** decl/sub's dispatch layer is 1,772 more than receive/8's. The layers are
  cut by file, so `publish_verdicts_at` (`engine.rs`) may be counted there and not in the
  tables, and then rxs-T1 and the turn's steps count one body twice. The measuring lane's split of
  the bodies decides it, and the estimates of rxs-T1 and one-read are corrected on it. What stays
  after that is read body by body against zenoh-pico's mutex, frame and handler (2.1).
- **Link read, +1,500.** After rxs-L1 the application link's read keeps its table holds and its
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
