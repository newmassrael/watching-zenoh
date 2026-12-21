# pass-cost: the fixed cost of an engine pass, per operation of the pico C library

Kind: structural replacement `pass-cost`, step 0 of 5 (this note and its register rows; no code).
Lane: `coop-perpass-1219`. Register rows: `deploy/size-steps/register/PC-1.toml` to `PC-5.toml`.

The pico C library over the cooperative engine executes about 2.75 times the instructions of
zenoh-pico for one small put and one small receive. Both operations run two engine passes, and
the gap is a fixed cost paid at every pass, not the work of the message: walks of the transport's
table, takes of the session's lock that do nothing, readings of the clock, a layer of calls in
front of the table and three bodies that each walk the faces. This note reads that cost with its
counts, names the structure that pays each part once per pass or not at all, every wz body each
step deletes, the estimate of each step and the floor the design reaches.

The unit is the instruction count Cachegrind reads (Ir per operation), not bytes: the board is
`pico-ir` of `deploy/perf_goals.json`, read by `scripts/pico-compare.sh opcount`
(docs/pico-perf-matrix.md section 3.1). Bytes are measured per step all the same, and recorded in
the step's register row.

## 1. The reading

Read at core `946d475d81` (60 commits behind this note's base `13619cd1a8`), the two-session
harness, an 8-byte payload. Lines cited below are of `13619cd1a8`.

| case | wz Ir/op | zenoh-pico Ir/op | ratio | engine passes per op |
|---|---:|---:|---:|---:|
| put/8 | 24,254 | 8,821 | 2.75 | 2 |
| recv/8 | 11,948 | 4,254 | 2.81 | 2 |

The contributors, each a cost paid at every pass:

| # | part | Ir/op (put) | Ir/op (recv) | calls/op (put) | where |
|---:|---|---:|---:|---|---|
| 1 | the table's linear searches | 3,050 | 612 | `Walk::step` 224 (2,192 Ir: `TableCall::run` 168, `wait_link` 56); `Rows::find` 40 (858 Ir, 21 each) | `crates/wz-session-core/src/app_link_table/rows.rs:87`, `:151` |
| 2 | locks | 2,923 | 1,838 | `RawLock` 112 takes, 117 lets; `PortLock::lock_with` 55 (555 Ir); `CoreGuard` drop 34 (1,240 Ir, 36 each) | `crates/wz-capi-coop/src/program_port.rs:191`, `crates/wz-capi-coop/src/engine.rs:4884` |
| 3 | the clock | 956 | 475 | `TimeBase::now_ns` 19, `now_us` 18 (`seat_wait` 8, `step_reported` 4, `lead_read` 4, `session_turn` 2) | `crates/wz-node-time/src/time_base.rs:585` |
| 4 | the turn's bodies | ~4,300 | ~2,743 | `lead_read` 1,204, `seat_wait` 892, `row_turn` 604, `session_turn` 524, `walk_dues` 306, `step_once` 294, `walk_lent_legs` 258, `walk_read` 206 | `crates/wz-capi-coop/src/engine/direct.rs` |
| 5 | the transport's crossings | ~2,438 | - | `TableCall::run` ~1,700, `Ports::settle` 416, `accept_at` 322 | `crates/wz-session-core/src/app_transport.rs:257`, `crates/wz-runtime-coop/src/app_link.rs` |
| | sum of the five | ~13,667 | ~5,668 | | |
| | the rest | ~10,587 | ~6,280 | | other bodies of the pass, and the message's own work |

The message's own work is a small part of the rest: the comparison lane's reading of the same run
puts what a put must do at about 640 Ir (its encoding and write: `push_within`, `put_on_links`,
the copy) and the socket's write, beside the harness's 746 Ir and one turn. Most of the rest is
the pass's too, which is why section 4's floor is well below zenoh-pico's figure.

The `CoreGuard` drop costs 36 Ir each without writing anything: `letting_go` compares the
verdicts' inputs (`let_go_unmoved`, engine.rs:4733, and `filters_left_unasked` behind it) and
marks the key arena let go (`owner_lock_released`). During a put `let_go_moved` runs 0 times: 17
holds per pass are taken and let go of having moved nothing (`LiveCore` 18 per op, `step_once` 8,
`ReaderSeat::sit` 4, `lead_read` 4).

### 1.1 The other form: the shipped library on the host's sockets

The reading above is the DLL's two-session harness, in which both sessions run over the program's
transport (`app-link`): a put crosses the transport's table and runs two engine passes. The
comparison lane's `pico-opcount` reads another form, the size gate's `pico-client-coop-nostd`
library on the host's TCP sockets (pc6, core `13619cd1a8`, 8 bytes, the per-operation difference
of runs of 2,000 and 12,000). That form builds no `app-link`, and its put writes the batch on the
socket from the caller's thread: no table, no pass and no turn. Its figures are not the DLL's and
the two are not compared with each other.

| op | wz Ir/op | zenoh-pico Ir/op | ratio |
|---|---:|---:|---:|
| put | 2,529.9 | 2,227.0 | 1.14 |
| declare-sub | 17,426.2 | 12,853.2 | 1.36 |
| declare-pub | 13,210.3 | 10,290.8 | 1.28 |
| declare-qbl | 18,050.3 | 12,489.3 | 1.45 |

A put's own Ir by part (self cost of each function, summed; `opprofile` of that run):

| part | wz | zenoh-pico | wz bodies (Ir/op) |
|---|---:|---:|---|
| the harness (`op_put`, its clock and sleep) | 151 | 145 | |
| the socket's write (`send`, the cancellation points, the link's write) | 128 | 162 | `PosixTcpSocket::write` 31 |
| the message's encoding, its batch and frame, the copy | 578 | 839 | `PlaceState::push_within` 193, `EncodeBuf::append` 78, `PushWire::write_wire` 74, `send_batch` 65, memcpy 46, `encode_zint_out` 30, `batch_from` 27, `emit_on_link` 26 |
| the API's entry (publisher, payload, options) | 410 | 525 | `write_family` 121, `SendParts::fold` and `of` 88, `Flat::of` 31, `Moved::joined_for_send` 28 |
| zenoh-pico's transport, its locks and its heap | - | 482 | |
| wz's route to the link, its lend and the stream's flow | 1,263 | 74 | below |
| sum | 2,530 | 2,227 | |

wz's route, by body: the face chosen (`Session::put_on_links` 224, `FaceSlots::only` 31,
`publish_filtered` 21), the session's dispatch of the message
(`SessionLinkActions::dispatch_network_message_in` 191), the face lent and let go
(`LinkLeg::send_as` 116, `FaceSite::lend` 79, `told_owes` 23, the let-go's marks 17), the
transmit ring lent (`RingLend::lend` 108, `IoOf::offer_lent` 58, `TxRegion::lend_clear` 30),
`TxRoute::write` 99, the stream's flow (`StreamFlow::hand_over` 111, `room_for` 66) and the
holds (`TxHalf::try_hold` and `hold` 35, `RawLock::unlock` 10).

The parts both libraries must do (the harness, the write, the encoding and the API's entry) are
1,267 Ir in wz against 1,671 in zenoh-pico, which pays its heap and its copies of the payload
there. wz's whole excess is the route's 1,263 against zenoh-pico's transport, locks and heap
(556). The steps of this replacement do not reach that row: it is the structure of a put on the
host's links, not of a pass.

A declaration of a subscriber writes four messages in each library (four `send` calls per
operation). wz pays about 818 Ir per message on the same route as a put, the slot maps' searches
(`locate_row` 529, `next_row` 443, `find_row` 308, `SlotMap::get_in` 264: 1,775), the
session's tables (1,877), the replay to the faces (`tell_rows` 562 and the rest of
`replay::at_once`: 1,284) and the session's guards (726). zenoh-pico pays its heap (2,153), its
mutexes (1,554) and its lists and counts (1,882). The encoding is alike (3,241 against 3,056).

## 2. zenoh-pico's operation

zenoh-pico's put is one call chain under one lock: `z_put` encodes and hands the network message
to `_z_send_n_msg` (`vendor/zenoh-pico/src/transport/common/tx.c` @
`z_result_t _z_send_n_msg(`), which takes the transport's tx mutex once
(`vendor/zenoh-pico/src/transport/common/tx.c` @
`static z_result_t _z_transport_tx_send_n_msg(`), writes the batch and sends it on the socket the transport holds.
Its receive is one task, `_zp_unicast_read_task_fn`
(`vendor/zenoh-pico/src/transport/unicast/read.c` @
`_z_fut_fn_result_t _zp_unicast_read_task_fn(`), run by the executor (`executor_run` 408 Ir/op), which reads its
peer's socket and hands each message to `_z_handle_network_message`; the subscriber's callback
runs from there (the listener tasks, ~1,300 Ir/op). Eight mutex pairs per operation, no table of
links: the transport holds its socket, and no clock is read but the lease task's own.

## 3. The steps

Each step is one structure that replaces several bodies, lands on its own with its tests green,
and leaves no old path beside the new one. The estimate is Ir per put/8 and recv/8 removed.

### 3.1 PC-1: the table answers by handle and by count

Today every question of the table by handle walks its rows (`Rows::find`, `Rows::find_mut`), and
every question of what is due walks them all (`owes_calls`, `next_due_where` up to three times,
`take_drained`, `wait_link`'s look for links accepted on the link asked about). A pass asks these
at every crossing (section 3.5), so a table of a few rows costs 3,050 Ir per put.

The structure:

1. **A handle names its row's place.** The handle's low bits hold where its row lies (the heap's
   index, or a lent run's tag and index); its high bits stay the count of links ever named, so a
   handle is still never 0 and never reused. The table reaches the row at once and checks it holds
   the handle; a row a withdraw moved to the heap (`Rows::withdraw`) is the one case found by the
   walk, which no pass takes. `free_if_done`'s two searches and its run lookup become one reach.
2. **What is due is counted where it is made.** The table keeps how many closes, drained and wakes
   its rows hold, written by the one body that sets or clears each (a link's `drive`, `wake` and
   `note_read`, and the table's `next_due_where`, `release`, `close_done`, `withdraw`). The
   flags stay in the rows, the one record of which link owes what; the counts answer "anything?",
   so `owes_calls` and `take_drained` are one load and `next_due_where` walks only when one is
   there and stops at it.
3. **Links waiting on a listener are counted.** `wait_link` and `next_accepted` walk for links
   accepted on the link asked only while the table holds one not taken yet.
4. **A row's lender is its place.** `Row::lent` repeats which run a row lies in; the walk knows
   it. The field goes, which pays the counts' bytes back (8 B a row against 16 B a table).

Deletes: the linear search of `Rows::find` and `Rows::find_mut`, `AppLinkTable::owes_calls`'s
walk, `take_drained`'s walk, the walks of `next_due_where` that find nothing, `wait_link`'s walk
while no accepted link waits, `free_if_done`'s second search, `Row::lent`.

Estimate: put 3,050 to ~420 (-2,630); recv 612 to ~150 (-460).

### 3.2 PC-2: one hold of the session per pass

The pass takes the session's lock once, at its start, and hands the hold down to every body that
takes it today (`LiveCore` from `Session::live`, `step_once`, `ReaderSeat::sit`, `lead_read`);
the let-go's comparison runs once per pass. A body that must let the session go (a call into the
program that may re-enter, a wait) lets it go and takes it again as the one hold, which is what
`CoreGuard::wait` does already.

Deletes: the takes of `Session::live` inside a pass, the per-body `CoreGuard` of `step_once`,
`ReaderSeat::sit` and `lead_read`, and the let-go comparison of each.

Estimate: 34 holds per put (1,240 Ir of drops, ~600 Ir of takes) to 4 (two sessions, two passes):
put -1,600; recv -1,000.

### 3.3 PC-3: the clock read once per pass

The pass reads the clock once, at its start (`PassReading`, direct.rs:10785, which exists), and
every body below takes that reading: `step_reported`, `session_turn`'s `core.now_us()`, the
second reading `lead_read` makes after a turn (direct.rs:9479, 9529). A wait that blocks reads it
again once, after it wakes. `seat_wait`'s readings go with `seat_wait` (one-drive, section 6).

Deletes: the readings of `now_us` below a pass's own; `Session::now_us`'s callers in a pass.

Estimate: 19 readings per put (~50 Ir each) to 4 to 6: put -700; recv -325.

### 3.4 PC-4: one turn: `lead_read`, `seat_wait` and `row_turn` as one body

A pass today is three bodies that each walk the faces: `lead_read` (direct.rs:8437 and :8878, by
form) chooses the faces it owns and turns each, `seat_wait` (direct.rs:10812) walks them again for
the wait and the dues, and `row_turn` (direct.rs:12063) steps one row, with `step_once`,
`walk_lent_legs` and `walk_read` between them. One turn function makes the pass: it waits once,
walks the rows the wait found once and steps each where it lies, the session's dues served in the
same walk, as zenoh-pico's read task is one body (`executor_run` 408 Ir/op and the listener tasks
~1,300). wz goes below zenoh-pico's figure only with this step: the three bodies are ~2,700 Ir per
put by themselves.

Deletes: `lead_read`'s own walk and gate of each face, `seat_wait` (one-drive deletes it in its
form; this step takes what one-drive leaves of it), `step_once`, `walk_lent_legs` as a walk of
its own, `walk_read` as a body apart from the turn, `session_turn` and `walk_dues` where
one-drive has not. Named exactly when one-drive has landed and this step is read again on it.

Estimate: ~4,300 to ~1,000 (-3,300 put), recv ~2,743 to ~800 (-1,900); one-drive takes
`seat_wait`'s, `session_turn`'s and `walk_dues`' part of it (-1,722 put) where it lands first.

### 3.5 PC-5: the `TableCall` layer gone, one crossing per side of a link per pass

Each crossing into the transport's table goes through a layer of its own: `AppTransport::with`
builds a `Once`, calls the boxed `TableLock` (`PortLock::lock_with`), which calls the
`TableCall` back through its table of methods (app_transport.rs:107 to :132, program_port.rs:188
to :194); ~1,700 Ir per put are this layer's alone. Every ABI makes the table's lock the
platform's (`wz_platform::sync::Lock`, program_port.rs:92), so the transport holds the table under
that lock itself and a crossing is a take of it and the table's method, with no trait object
between.

A link's write today crosses seven times (`flush`'s `settle` and `offer_remainder`,
`holds_remainder`, `send_once`'s gate, the call's mark in and out, `send_answered`), a read four
(`flush`, `read_stream` with `end_cause`, `tell_drained`), a wait two per link (`settle`,
`owes_program` with `wait_link`): 55 crossings per put. The program's due calls are made once per
pass (`settle` at the pass's start, not at every flush, read and wait); a read takes its bytes, its
end and what it drained in one crossing; a write asks the gate and holds what was not taken in one.

Deletes: `TableCall`, `TableLock`, `LockedCall`, `Once`, `PortLock`; `Held::tell_drained`
(its take joins each read's hold); `holds_remainder` as a crossing of its own (the offer says
whether bytes are held, `Offered`); the send's separate holds for the leave to call, the gate,
the call's mark in and out and the answer (`AppTransport::send_once`: two holds).

The `settle` in `Held::flush`, `AppWaits::wait` and `AppWaits::any_ready` stays in this step:
a pass does not reach a wait every time (no wait is gathered, or a driven step has no wake), so
the one settle at a pass's start has to be the pass's own, a body of the turn. It moves with PC-4,
which makes that turn one body.

Estimate: the layer ~1,700 to 0 and 55 crossings to ~16: put -2,900; recv -800.

## 4. Targets and the floor

| after | put/8 Ir/op | ratio | recv/8 Ir/op | ratio |
|---|---:|---:|---:|---:|
| reading | 24,254 | 2.75 | 11,948 | 2.81 |
| PC-1 | 21,624 | 2.45 | 11,488 | 2.70 |
| PC-3 | 20,924 | 2.37 | 11,163 | 2.62 |
| PC-2 | 19,324 | 2.19 | 10,163 | 2.39 |
| PC-5 | 16,424 | 1.86 | 9,363 | 2.20 |
| PC-4 | 13,124 | 1.49 | 7,463 | 1.75 |

The table's searches, the holds and the clock's repeats alone leave wz near 2x (about 18k per
put by the comparison lane's reading, 19.3k by the estimates above). The rows above are made only
of the contributors section 1 names, each replaced by its step's measurement as it lands. Below
zenoh-pico's figure (put 8,821, recv 4,254) takes the two structural steps, PC-4's one turn and
PC-5's table with no `TableCall` layer, and then what the measurement after them shows of section
1's rest, most of which is the pass's too: the step after PC-4 reads it and names its bodies.

The floor in the DLL's form: what a put must do is its encoding and write (~640 Ir), the socket's
write, the harness's 746 and one turn; the comparison lane reads it at about 4,000 to 5,000 Ir per
put (half of zenoh-pico's) and 2,000 to 2,500 per receive. A pass reaches it as one hold, one
reading of the clock, one turn function and one crossing per side of a link; each step here is one
of those four.

The floor in the form on the host's sockets (section 1.1) is the four parts both libraries do,
1,267 Ir per put, and one route to the link. With a route of zenoh-pico's cost (its transport,
locks and heap, 556) a put is about 1,820 Ir (0.82 of zenoh-pico's 2,227); one that chooses the
face and writes the ring with no lend, dispatch or flow of its own, near the write's own 128,
leaves about 1,400 (0.63). No step of this note moves that form's figure.

## 5. Bytes and RAM

PC-1 adds three counts and a listener count to a table (16 B per transport, of the heap) and takes
`Row::lent` out of every row (8 B a row): no image's RAM grows. Each step's bytes are measured and
recorded in its register row; the code each step deletes is larger than what it adds except
PC-1's place decoding (estimated +100 to +300 B of code).

## 6. Order and the other lanes

- one-drive (`docs/design/one-drive.md`, lane `one-drive-1219`) deletes `seat_wait`,
  `session_turn` and `walk_dues` and keeps `row_turn`; PC-3's readings in those bodies and PC-4
  follow it (`after` in PC-3's and PC-4's rows).
- The lane changing `end_pass` and `turn_sorted` in direct.rs: each step fetches main before it
  starts and is kept small, so the two meet at most in one step.
- Order: PC-1 (the table, no engine body), PC-3, PC-2, PC-5 (the `TableCall` layer, no engine
  body), PC-4 (after one-drive).

## 7. Risks

- PC-1 changes what a handle reads as; the C ABIs hand it on as a `uint64_t` and no program of
  the tree reads a handle as an index. The table's model (`docs/formal/app-transport`,
  `OneCallPerLink`, `FreeWhenNoCallOut`) is unchanged: the counts summarize the flags, which stay
  the record, and the table's tests recount them after every call they make.
- PC-2 keeps the session held across bodies that today let it go between them; a call into the
  program made under it must not re-enter the session (`AppTransport::in_program_call`), and a
  wait lets it go as today.
- PC-5 takes the lock out of the ABIs' hands; a test lock in session-core's tests
  (app_transport.rs:548, :1197) that counts or blocks becomes a test of the platform lock's form.

## 8. The reading again, on the driven form at the step-at-rest tip

PC-1 and PC-5 landed, and one-drive (`docs/design/one-drive.md`) and step-at-rest
(`docs/design/step-at-rest.md`, rest-1 to rest-3) replaced the bodies sections 3.2 to 3.4 were to
change. This section counts what a put and its receive still cross, on the tip of rest-3
(`85a32d5185`), to choose the next step. The counts are of the code, not of instructions: two
sessions over one program's transport each (the at-rest tests' `Carry`, `wz-capi-coop`
`tests::app_listen`), both bound to the test's thread as a program that drives its sessions binds
them, the listener a peer with the pico preset's limits (10 faces, 1 handshake), the dialler a
client, a put of 8 bytes followed by two rounds of a step of each (four steps a put).

| per put, both sides | count | where |
|---|---:|---|
| takes of a session's lock | 1 | the put's own (`live_to_publish`); no step takes it |
| readings of the clock | 4 | one a step |
| holds of the transport's table | 9 | below |

The nine holds:

| hold | per put | needed |
|---|---:|---|
| `AppTransport::waits_are_looks`, asked by `AppWaits::bound` at every step's wait | 4 | no: it reads the drive's binding |
| `AppTransport::send_once`'s gate (the leave to call and the link's gate) | 1 | yes |
| `AppTransport::send_answered` (the program's answer to the send) | 1 | yes |
| `AppTransport::received` (the program hands the bytes to the other side) | 1 | yes |
| `AppStreamSocket::try_read` (the bytes, their end and what was drained) | 1 | yes |
| `Held::holds_input`, asked by the stream link after its read | 1 | no: the row's mark answers it |

With the build's own limits in place of the preset's (1,000 faces), each session lends more rows
than a word has bits, no word marks them, and every step's look asks the table (13 holds a put).
A session of the pico preset lends fewer rows than a word has bits: the listener's are its dial
role's, its 10 faces', its handshake's and its port's, the client's its dial's.

zenoh-pico does the same work so:

| zenoh-pico | wz after PC-6 |
|---|---|
| a put takes the transport's tx mutex once (`vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`) and writes the socket under it | the put takes the session once; the send is the gate's hold and the answer's, the program called between them with no hold (PC-5, section 3.5: a call into the program under the table's lock could re-enter it) |
| the socket's receive is the kernel's | the program's `received`: one hold |
| the client's read task reads its socket with no lock (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `if (!_z_unicast_client_read(ztu, curr_peer, &to_read)) {`); a pass with nothing to read is one receive that finds nothing | a step reads the clock once and its look reads the rows' marks with no hold; a step with nothing to read takes no hold |
| the read's bytes are taken by `_z_link_socket_recv_zbuf` | `try_read`: one hold |
| the read task reads no clock; the lease task reads its own | one reading a step |

So sections 3.2 and 3.3 hold already on this form: a step takes no hold of the session and reads the
clock once, and the put takes the session once. Their rows (`PC-2`, `PC-3`) are withdrawn with
that reason (coordinator, 2026-12-21); they were not read on the form whose sessions each run a
read thread (`threads`), where the reading is the thread's loop. Section 3.4 (`PC-4`) is a count
of instructions in the turn's bodies, which this count cannot see: it is read again from a profile
of the same put on main once rest-3 lands.

### 8.1 PC-6: the words read with no hold lie outside the table

Two of the facts a step asks of the table are words it could read with no hold: whether a thread
is bound to drive the transport (`AppLinkTable::is_bound`), asked by every wait, and whether a
link has something to read, which the row's mark says (`ReadyWord`) and which the stream link asks
of the table after each read. The marks of a run of rows a session lent already lie in that run's
storage. The heap's mark word and the drive's binding lie in the table's own bytes, which every
hold reaches as `&mut AppLinkTable`: that reach claims every byte of the table as its own, so a
word read through a pointer an earlier hold made is read through a reach the newer hold ended. Read
under the language's aliasing rules, that is a defect of rest-3's heap word, not observed failing:
item 1 lands first, as its fix, with a test that the word lies outside the table's bytes
(`the_heap_s_word_lies_where_no_hold_of_the_table_reaches`, which the interpreter's lane, Vmiri,
runs too).

The structure:

1. **The table's words lie beside the table, in its transport** (`TableWords`: the drive's
   binding, the count of the sessions that bound it and the heap's mark word), in the memory the
   transport and its table already share, which stands for as long as the table: no allocation of
   its own. Each word is written in a hold of the table alone, so the holds keep their order, and
   read with none: `AppTransport::is_bound`, `AppTransport::waits_are_looks` and
   `AppTransport::in_program_call` read the binding, `AppTransport::marks` takes the heap word's
   place. The binding is the transport's (`AppTransport::bind_drive_to`), which the table never
   read but through its callers; the table holds the heap word's place (`Rows`), written at the
   start of every hold from the transport the hold is made through (`AppTransport::with`).
2. **Every link is marked in the transport's one word, and its read asks its mark whether it
   holds more** (`Held::holds_input`, `AppTransport::marked`). A link's bit is named by the count
   in its handle, and the table names each link by a count whose bit no link open beside it holds
   (`Rows::count_from`), skipping the counts between; so a link finds its bit from the transport
   alone, whichever rows hold it, the heap's or a run of any length, and the read of one link
   lowers no other's. The link carries nothing for it, nor do the session's waits or its lease:
   the run heads' words, `LinkMarks`, `ReadyAt` and `RowsLease::ready` go, and with them the
   table's answer for a row no word marked (a run of more than 32 rows, a heap row past 32),
   which every look and every link's read asked under the table's lock. Up to 31 links open at
   once on one transport each have a bit of their own; one past them takes the word's last bit,
   which is shared, raised as each is named and never lowered, so a look at such a link asks the
   table. A session of the pico preset opens at most 13 rows (its 10 faces, its handshake, its
   dial role and its port), so two of them on one transport never reach it. The answer is the
   table's: the table raises the mark in the hold that brings the link something and lowers it
   in the hold whose read leaves it nothing (`Link::lower_if_read`). A mark raised by room
   alone answers once, and the read after it lowers it.

Deletes: `AppLinkTable`'s `drive` and `drive_binders` fields and its `is_bound`,
`bind_drive`, `release_drive` and `may_call` (the binding is the transport's), `Rows`'s
`heap_ready` word (its place stays), `AppLinkTable::heap_ready_word`, the holds of
`AppTransport::waits_are_looks`, `AppTransport::in_program_call`, `AppTransport::may_call`,
`AppTransport::marks` (item 1); the hold of `Held::holds_input`, the run head's word
(`Run::ready`, `Run::ready_word`), `ReadyWord::marked_in` and `MarkedIn`, `Rows::heap_word`,
`Rows::word_of`, `Rows::ready_of`, `AppLinkTable::ready_word`, `LinkMarks`, `ReadyAt`,
`RowsLease::ready`, `AppTransport::marks`, `AppWaits::told` and the marks fields of `Held`
and `AppWaits` (item 2).

Estimate: 9 holds a put to 4 (the gate, the answer, the hand-in, the read); a hold is the
platform's lock taken and let go and the call it makes, about 30 to 40 instructions, so about
-150 to -200 Ir a put on this form. RAM: the table loses its binding and count (16 bytes) and its
heap word gives way to that word's place (`Rows` stays 56 bytes, its padding taken); the
transport gains the three words (16 bytes): 0. Item 2 takes 16 bytes off every session's waits
(`AppWaits`, each clone of them included) and 8 off its lease, adds nothing to a link, and leaves
the run head its size (the word lay in its padding): below 0. It does not close the gap
section 1 reads: what this form still pays beyond zenoh-pico is in the turn's bodies (`PC-4`).
