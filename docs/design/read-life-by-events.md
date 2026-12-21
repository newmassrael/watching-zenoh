# A link's life told where its events happen

Status: in progress, 2026-12-21.

The read without a look: design of the read job's structural replacement for `pico-api-coop-nostd`, written for the lane that owns
the read turn (`l3-readturn`), which takes it as the step after its section 8.4 (owner decision
2026-12-17: one owner for the read's bodies, so two lanes never edit the same body). It is
`docs/size/win-design/win-wire.md` WW-R1 read against the code, with the session's own turn added, and with
no wait on WW-E: the life machine of `wz-session-core/src/link_life.rs` stays and is called from the place
each event happens. Figures are marked as `win-wire.md` marks them: **L** read from the explain reports or
a lane's document, **R** read from the code or from the symbol sizes of a build (an estimate before the
explain reading), **M** a measurement the main session is asked for.

## 1. The reading

The api image's families by the size register's reading of 2026-12-15 (wz / zenoh-pico, bytes) **L**:

| family | wz | zenoh-pico | over |
|---|---:|---:|---:|
| doors | 106,039 | 74,440 | 31,599 |
| declare | 31,533 | 5,777 | 25,756 |
| read-turn | 29,330 | 3,576 | 25,754 |
| codec | 60,004 | 36,707 | 23,297 |

By job, the read is the largest gap of the image: 31,620 B against 4,646, 26,974 over (`win-wire.md`
section 4) **L**. Of the read, two parts have no body at all in zenoh-pico: the look at a link's life, and
the session's own turn. zenoh-pico's read task closes the transport where a read fails, and its lease task
expires a silent peer; nothing looks at a link that brought nothing.

The bodies of those two parts, by the symbol sizes of the api image built at `2cf7227fdc` **R**:

| body | bytes |
|---|---:|
| `Session::look` | 7,100 |
| `SessionState::look` (the carry loop inlined in it) | 4,971 |
| `DirectFace::begin_look`, `DirectFace::step_look` and its closures | 1,489 |
| `Session::row_turn` | 780 |
| `Session::session_turn` | 5,105 |

`Session::pump` (4,546) and `Session::link_wait` (2,949) are the pass and its wait, which zenoh-pico has as
well (its read task and its socket wait); they stay, and are not counted here.

### 1.1 The L0 reading

The explain reading of `pico-api-coop-nostd` with the bodies of section 6, wz at L1's tip `ebc1d8824f`
against the zenoh-pico reference `8a5b922d52b4` **L**:

| wz body | bytes | zenoh-pico body | bytes |
|---|---:|---|---:|
| `Session::session_turn` | 5,025 | `_zp_unicast_read_task_fn` | 1,712 |
| `SessionState::look` | 5,002 | `_zp_unicast_lease_task_fn` | 726 |
| `Session::pump` | 4,758 | `_z_socket_wait_readable` | 396 |
| `Session::look` | 1,874 | `_z_unicast_process_messages` | 334 |
| `Session::row_turn` | 1,796 | `_zp_unicast_read` | 285 |
| | | `_z_unicast_client_read` | 264 |
| sum | 18,455 | sum | 3,717 |

`Session::walk` is inlined into `row_turn` (the explain's one `walk` body is another crate's). Of
zenoh-pico's read task, `src/transport/unicast/read.c` holds 1,300 B and `transport.h`, `executor.h` and
`iobuf.h` the rest. Its largest lines are the wait over its peers' sockets, 80 B
(`src/transport/unicast/read.c` @ `_z_socket_wait_iter_t iter = {`), three makes of a peer's flow buffer,
55 B each (`src/transport/unicast/read.c` @ `peer->flow_buff = _z_zbuf_make(`), and the let-go of a peer
whose read failed, 40 B (`src/transport/unicast/read.c` @ `_z_connectivity_peer_disconnected(`). No
line of it, nor of the lease task, looks at a link that brought nothing.

The cells this replacement moves, per case on the api image:

| cell | wz now | zenoh-pico | target after L4 |
|---|---:|---|---:|
| the look (`Session::look`, `SessionState::look`) | 6,876 | none | 0 as bodies; the carry stays |
| the session's own turn (`session_turn`) | 5,025 | none (the lease task, 726) | the entries and marks that replace it, at most 1,000 |
| the pass (`pump`, `row_turn`) | 6,554 | read task and its calls, 2,991 | unchanged here; the pass is the read turn's other steps |


## 2. The contract

A link's life is told an input only where the input happens, and the read looks at no life:

1. **A loss at its step.** The step that reads a link's end (`Session::walk`: the pump ended, the peer's
   Close, a receive's error) carries the loss there, under one take of the session's lock, in the same read
   that read it, as zenoh-pico's read task closes the transport on the read that failed. Today the step arms
   the life due at once (`arm_life(face, now_us)`) and the second look of the same turn carries it.
2. **A due as an entry.** What the life answers as its next time (`Effects::wake_at`: the lease, the
   keep-alive, a handshake's or a dial's bound, a redial's pace) is a timer entry of the row. The pass serves
   the entries that came and carries `LinkInput::Tick` for each. A row whose entry did not come is not
   looked at.
3. **A program's ask at its call.** The open's input is read off the life: a life at `Idle` while the open
   is not over is owed `LinkInput::Open`, as a group's life reads it (L3). A close, or anything else the program asks of a link, is a word on the row that the next pass
   carries, as the room word is.
4. **The session's own work as entries and marks.** The carry sets a mark where it leaves work for the session:
   the tokens of a lost link to retract, the gets it ended, the matching to tell, the endpoints owed a dial.
   A port's waiting connection is the listen row's own step, and the periodic jobs are a ticker entry. The
   pass ends with the marks and entries that came, and takes the session's lock only when one did.

What a caller sees does not change: no wire byte, no C return and no callback order. The one change is that a
pass over links that brought nothing and whose entries did not come ends without the session's lock, as
zenoh-pico's read task touches its session only inside the handling of a message.

## 3. The bodies deleted

`Session::look`, `Session::face_look`, `LookOf`, `LinkTurn`, `Session::look_input`, `Session::carry_look`,
`DirectFace::begin_look`, `DirectFace::step_look`, the first look and the look after the step in
`Session::row_turn` (with the relaxed read of `dial_opened` that keeps the first look on during the open),
`SessionState::look` (the carry, `SessionState::carry`, stays as the one body every event site calls),
`Session::session_turn`, and the telling of the pass's wait (`Session::tell_found`) on every pass.

## 4. The steps

Each step deletes what it names, lands alone, and is measured on the api image before the next.

| step | what it does | deletes | test that turns red without it |
|---|---|---|---|
| L0 | explain reading of the bodies of section 1 on both sides (section 6) | - | - |
| L1 | the loss carried at the step | the look after the step and its due armed at once | a batch whose last message is the peer's Close is answered as a loss by the same read; a pass over a silent link that is up takes the session's lock zero times |
| L2 | the life's due an entry of the row | the look at the life's due in `row_turn` and its first look | a lease that expires is carried by the pass its entry came in, and a pass before it carries nothing |
| L3 | the open's input read off the life, as a group's is: a life at `Idle` while the open is not over is owed the open | `LookOf`, `face_look` (`LinkTurn`, `begin_look` and `step_look` went before L1; `look_input` stays, the one read of a face's and a group's input) | a look after an open that left the life at `Idle` opens nothing; the open's first dial and its refusal codes, as the existing open tests read them |
| L4 | the session's own work split into marks and entries, in four parts: (a) a port's wait entry names its row and the pass asks the ports its waits found off those waits; (b) a dial's answer is its face row's own entry; (c) with nothing left to tell, the pass tells no wait; (d) the session's bookkeeping, seat calls, ticker, besides, gossip and router are reached by the `SessionDue` entry and the marks the carry sets, in one out-of-line body | (a) `LinkSupervisor::seen`, the port's ready mark and its walk of the ports; (b) `look_at_answered_dials` and its walk of the faces; (c) the per-pass `tell_found`; (d) `session_turn` and the double wiring `SessionServed` to `SeatCalls` | (a) a port the pass's wait found is asked off it, and a port not found is not; (d) a lost link's tokens retracted and its gets ended in the pass that carried the loss |
| L5 | WW-R2's rest, folded into this replacement: the read waits for no send (section 4.1). A placing whose try finds the face's send place held is left to the place, one word the place's holder carries out as it lets go, waking the read through the reader the place keeps whether or not it holds parts; the look that wakening brings places the link | `Session::owe_placing` (62 B), the placing a look owed its next (`FaceRecord::handshake_owed`, the life's due armed again at once for it, and the look's wait for the place that followed) | a handshake begun while a send holds the place is placed by the look the place's holder wakes the read for, with no look waiting and no due armed for it; a holder of the empty place wakes the read too |
| L6 | the link a port's take hands a face row placed by the same hand-off (section 4.1): the taken link waits in the face's record as a dial's made link does (`MadeLink`), and its one placing is the look's try | the take's wait for the face's send place, and before it for the session's send lock, ahead of the session's lock (`Session::take_link`'s `hold_for_placing`), and the test hook at that wait (`Takes::before_placing_wait`) | a link taken while a send holds its row's place is left to it, no face up while held, and placed by the look the holder wakes the read for; a taken link whose session is not made takes its face out |
| L7a | a lost joined link's parts let go of by the same hand-off (section 4.2): the read tries the place of the face the link joined, and a held place keeps the parts owed in the link's row (`DirectFace::left`), the table marked owing (`FaceMarks::owes_parts`), a tell left to the place; the session's entry pays what is owed by a try again (`Session::pay_owed_parts`), and a placing into an owing row waits for that payment (`Session::begin_handshake`) | the read's wait for the face's place after the session's lock as a joined link is lost (`DirectFace::let_go`'s `hold_for_placing`), the flag that carried the loss past the lock (`DirectIo::lost_joined`), the let go after the lock in `Session::look` and `Session::close_row`, and the turn kept for it (`Session::let_go_turn`) | a joined link lost while a send holds its face's place: the read returns, the row owes the parts, a link taken into the row begins no handshake until the place is let go of, then is placed; a joined link lost with its face: the place's let go wakes the reader and the parts are paid |
| L7b | an answer the read owes a link, and in the form of one send place the session's send lock before it, taken by a try (section 4.3): a held place keeps the answer in the face's owed mark or its query's row and is told; a held send lock is left a tell in its own word | the read's wait for the face's place in `Session::send_owed_at` and `Session::keep_refused_final`, and the wait for the session's send lock before it (`PlaceTurn`'s `SendHeld` taken by a wait) | an answer owed while a send holds its face's place is sent by the pass the holder wakes, with the read never waiting; in the form of one send place, a read that finds the send lock held returns and is woken by its let go |

### 4.1 The read waits for no send (L5)

The invariant: the read never waits for a send. A send holds its face's send place while it may wait
for the session's lock, and for its link's room, which only the peer's read gives; were the read to
wait for the place, two sessions writing to each other with full buffers would each hold a send that
waits for the other's read, and each read would wait for its own send: a cycle across the network, the
textbook deadlock of finite buffers. So the read takes a face's place by a try alone, and what the try
finds held is handed to the place's holder.

The hand-off is one word beside the place (`FaceSite`'s next change): who finds the place held leaves
a bit of what it would have done, and the holder carries out every bit left as it lets go, and looks
at the word again after (the fence pair of `FaceSite::leave` and `FaceSite::after_let_go`), so a bit
is never left with neither to make it. This is delegation (helping) on a try lock. Its bits are the
link's close and its let go (`FaceSite::empty_or_next`), which the holder makes itself, and a tell
(`FaceSite::tell_reader_or_next`), which wakes the read for what only the read can make: the answer to
an Interest past a held place, and, from L5, the placing of the link a dial made, from L6 that of a
link a port's take hands a face row (`Session::leave_placing`). The row is marked owed its placing (`DirectFace::left`), the life
is armed at no time for it, and the look the wakening brings tries the place again.

The one to wake is the place's reader, not whatever the place holds now: a send that finds the place
empty holds it too, for an instant, and a tell left then has no parts to wake through. So the place
keeps its reader in the room its parts left as they go (the let go a holder makes, a placing's, and the
take as the face goes), and a row is told its reader as it is first made, the dial role's at the open,
before any other thread reaches it (`FaceSite::know_reader`). The place's value names its own empty
state (`PlaceLock` over `Placed`), so the reader takes the room of the parts and the niche an
`Option` of them took: a build asserts, at compile time, that the place is no larger for it
(`FaceSite::KEEPS_READER_IN_PLACE`), so the hand-off grows no row.

Before L5 a try that found the place held left the placing to the next look, armed at once, which then
waited for the place before the session's lock: the wait the invariant forbids. L5 deletes it with the
owed record it kept (`Session::owe_placing`, the record's `handshake_owed`, the life's due armed again).
Before L6 a port's take waited for the place, and in a build of the session's send lock for that lock,
before the session's lock. L6 puts the taken link in the face's record, its endpoint the port's row in
the room a dial's named endpoint takes (`MadeLink`, held to that size at compile time), and places it
by the look's one try, which is the dial's: an idle life with a taken link is placed before it is
opened, and a placing left keeps its row walked.
A group's row keeps its own owed change of its send half (`Session::group_first`,
`Session::group_input`, its second look) until the group's lane takes it under the same rule.

The locks a thread does wait for keep one order: the reader's seat, a face's read slot, the face's send
place, the session's lock, declared once (`wz_runtime_coop::sync::HoldRank`); a debug build on `std`
fails a wait made under a lock of a later rank (`RankHeld::waited`).

Model checking: the runtime's search (`faces::tests::searches`, every schedule of two threads) holds
a placing whose try finds the empty place held by a send against that send's let go, and finds no
schedule in which the read sleeps for good. The own-kernel lane's loom tests are to take the same
target, the let go of the place against the leave of a bit to it, with every bit of the word.

### 4.2 A lost joined link's parts go by the same hand-off (L7a)

A joined link's sends reach it under the send place of the face it joined, so its parts may go only
once that place was free after the link left the face. Before L7a the read that counted the loss let
the session's lock go and waited for that place: a wait of the read for a send, which section 4.1
forbids. L7a tries the place instead (`Session::pay_joined`). Found free, the parts go under the
session's lock. Found held, the row keeps them and is marked owing them, in the one state word a row
already had for a placing left (`DirectFace::left`, its `Left::JoinedOwed`, held to the size of the
flag it replaced at compile time), the table's first row is marked that some row owes
(`FaceMarks::owes_parts`, one bit of the read's word), and a tell is left to the face's place.

The tell is the one way back. The holder wakes the session's reader as it lets go; the pass's own
entry sees the table's mark (`Session::session_came`) and walks the rows that owe once, trying each
place again (`Session::pay_owed_parts`); the mark goes when nothing is owed. A row that owes its parts
is not emptied by anything else: a link the port's take or the dial role's redial hands that row
waits at its placing (`Session::begin_handshake`), which tries the payment first and, finding the
place held again, answers `Tick` with no due armed. So the only thing that wakes such a row is the
tell of the place it owes, made by the holder's let go; a row that waits on a place neither rests nor
is armed meanwhile (`Session::waits_on_a_place`).

Loom targets for the own-kernel lane, the same device as section 4.1: (1) the face's place held, the
joined link lost, the place let go of, the parts paid, and no placing into the row before that
payment; (2) the joined link lost in the same look the face ends, the parts never left owed for good;
(3) a redial or a take into the owing row drops no part before the payment.

A group's row keeps its own wait for its send half; part (c) of this step, the group's lane, takes
it under the same rule.

### 4.3 A send's turn the read needs is taken by a try (L7b)

What the read still waits for after L7a is a send's: an answer it owes a link (a held reply, a
refused Request's Final, a Final left in its query's row: `Session::send_answers_owed`,
`Session::keep_refused_final`) is written under the face's send place, waited for, and, in the
form where the faces share one send place (`wz_send_lock`), under the session's send lock, waited
for before it (`PlaceTurn`, `Session::send_held`). L7b takes both by a try.

The place: a try that finds the face's place held leaves the answer where it is already kept, the
face's owed mark (`owed::OwesMark`) or its query's row, and a tell to the place
(`FaceSite::tell_reader_or_next`); the pass the holder's let go wakes sends it
(`Session::send_answers_owed` at the walk's start). A refused Request's Final has no query's row, and
the parts of the place it lay in (`RowSend::refused`) are reached only by a holder of the place, so
it moves to the face's mark: the mark keeps a ring of `REFUSED_FINALS` (4) slots beside its word,
whose head, tail and a ready bit a slot sit in the word's bits above its debts. The read writes a
Final there with no lock and no wait: a compare-and-swap of the word takes the tail's slot and sets
`FINAL`, the slot is written, and a `Release` set of its ready bit publishes it. The sender, holding
the face's place, reads the head's slot once its ready bit reads set with `Acquire`, sends it after
the face's held replies and before its rows' Finals (`Session::write_owed`), and only then moves
the head by a compare-and-swap that clears the slot's ready bit, and `FINAL` with the last. The ring
has several producers, the reads of the links joined to one face, and one consumer, the place's
holder. A link's read stops while its face owes a Final, so a link never fills it; a group's read
never stops, so a group's Final past the four is dropped and counted in the word (`DROPS`), and
the sender settles that count as its congestion's drops (`GroupTx::count_reply_drop`). A
stream's Request read after the stop goes where a kept Request already goes (`parked::KeptRequests`), no
new store.

The room, per face row (`PLACES` = `ROWS`: each `DirectFace` holds one place and one mark), with
`F` = `size_of::<UnsentFinal>()` = 12 B (two `u32`, a `u16`, a byte):

    before:  place  4 x size_of::<Option<UnsentFinal>>()  >= 4F  (RowSend::refused)
    after:   mark   4 x size_of::<MaybeUninit<UnsentFinal>>() = 4F, the word unchanged
    delta per row = 4F - 4 x size_of::<Option<UnsentFinal>>() <= 0, times ROWS in every build

No build grows: the ring replaces the parts' four slots row for row. A link's row holds four where
one was ever used, as the parts did; a row type of its own for links would make the face table two.

Deleted by L7b: `Session::keep_refused_final` (its waited `PlaceTurn` and `hold_send_under`),
`RowSend::refused`, `RefusedFinals`, `LINK_REFUSED_FINALS`, `OwesMark`'s `seen`, `set_final`,
`clear_final` and its count bits, `OwedAnswers::mark_refused` and `unmark_refused`, and the waited
`place_turn` and `hold_send_under` of `Session::send_owed_at` where places wait
(`wz_place_waits`).

The send lock: the same device. A read that finds the lock held leaves a tell and returns; the
holder carries the tell out as it lets go (`SendHeld`'s drop), after the release, by the fence pair
of `FaceSite::leave` and `FaceSite::after_let_go`, waking the session's reader (the waker
`FaceSite::know_reader` told the dial role's row). Where the tell is kept decides the room:

| where | room | why not |
|---|---:|---|
| a byte of its own beside the lock | 4 B a session: the lock is two 32-bit words (`wz_host_sync::RawLock`'s `state` and `taken`), so a byte beside it pads to a third | grows RAM |
| a bit of the lock's word | 0 | the word's bits above its three flags count its sleepers (`SLEEPER`), and the lock is the host crate's, shared by every place: a bit taken there is taken from every lock |
| a bit of the read's own word, the dial role's row's marks (`FaceMarks`), as L7a's `OWES_PARTS_BIT` | 0 | chosen |

So the tell is `FaceMarks`' bit, which only a read sets and only a send lock's let go clears: a
build asserts at compile time that it is disjoint from the word's other bits and that the marks take
no more room than before (`size_of` and `align_of` of `FaceMarks` equal to its word's).

No wake is lost, by one order on each side. The read: (1) a try of the lock fails; (2) it sets the
bit; (3) it tries the lock once more, and, taking it, goes on; (4) failing again,
it returns. A read whose second try takes the lock leaves the bit set: its own let go takes it, and
a clear there could take the tell another read left. The holder: it lets the lock go, then reads the bit and clears it, and wakes the reader
where it was set. A `SeqCst` fence stands on each side, between the read's set of the bit and its
second try, and between the holder's let go and its read of the bit, as in `FaceSite::leave` and
`FaceSite::after_let_go`: a failed try is a load, and the set before it orders nothing by itself.
With the two fences either the read's second try comes after the let go and takes the lock, or the
holder's read comes after the set and wakes the reader. The bit's other writers, under the session's
lock, write by read-modify-write, so a set made beside them is never lost. What the holder pays where
no read waits is the fence and one load of the bit, its clear made only where the load finds it set.

A group's row keeps its own wait for its send half (`Session::answer_owed`,
`Session::group_row_place`); part (c), the group's lane, takes it under the same rule.

Loom targets for the own-kernel lane: (1) a read's try of the send lock against its let go, the
bit's set and the let go crossing in every order: the reader is woken or takes the lock itself; (2) an owed answer left to a held place against the place's let go, sent once and
in order with the replies before it; (3) the mark's ring of refused Finals, two reads producing
against the place's holder consuming: each Final read once, in the order its slot was taken, none
read before its ready bit, and `FINAL` set exactly while a slot is taken.

## 5. The estimate

Two readings, which differ, and the step is judged on the image:

| reading | L1 to L4 | why |
|---|---:|---|
| the `read_pass` cell | -9,000 to -11,000 B | the cell counts `session_turn` whole, so the accept (2,555 B) and the ticker (1,396 B) it inlines leave the cell when they leave `session_turn` |
| the api image | not read yet, far less than the cell | the accept and the ticker move to cells of their own and stay; what goes is the look's bodies (L1 to L3) and the session's wiring (L4: about 560 B of `session_turn`'s own, `seen`'s 281 B, the ready mark); each step's measurement reads it |

The accept (`accept_at` 1,234 B against zenoh-pico's `_z_tcp_accept`, accept task and `_z_unicast_handshake_listen`)
and the ticker (1,396 B) are cells of their own, with lanes of their own, not this replacement's.

### 5.1 The next replacement: the standing wait and the read with no look (W2)

The cell: `read_pass` on `pico-api-coop-nostd`, 10,711 B against zenoh-pico's 1,308 B, the main
session's reading of 2026-12-17 **L**. After L4 it still holds `pump` (4,544 B: the pass on the kept
set 874 B, `walk_rows`'s `next_declared` 884 B, the kept set's `keep` 391 B) and `Session::look`
(`look_input` 1,389 B, the carry) **L**.

zenoh-pico's read task, line by line (`src/transport/unicast/read.c` of the reference `8a5b922d52b4`):

| line | what it does | bytes | wz's body for it |
|---|---|---:|---|
| `_zp_unicast_read_task_fn` @ `ztu->_common._state == _Z_TRANSPORT_STATE_CLOSED` | a closed transport ends the task | **M** | the pump's closed check |
| @ `!_z_transport_peer_unicast_slist_is_empty(ztu->_peers)` | no peer: wake again later | **M** | none: the dial role's row is always walked |
| `_z_unicast_wait_peer_event` @ `_z_socket_wait_iter_t iter = {` | the wait over the peers as the list stands | 80 **L** | the wait gathered under the session's lock (`Session::link_wait`), or the kept set judged steady (`KeptWaits`, `Session::pass_on_kept`) |
| `_zp_unicast_process_peer_event` @ `curr_peer->_pending = false;` | the peer the wait found, marked on the peer | **M** | `ReadyRows` |
| @ `peer->flow_buff = _z_zbuf_make(` (three) | a peer's flow buffer | 55 each **L** | the row's receive buffer, made at the placing |
| @ `_z_connectivity_peer_disconnected(` | the let go of a peer whose read failed | 40 **L** | the loss at the step (L1) |

No line gathers the wait anew or judges whether the last one still holds: the list of peers is the
wait, changed only where a peer is added or dropped. No line reads what a link brings apart from the
read that brought it.

W2 makes wz's read the same shape, in two parts, each a step that deletes what it names:

- **(a) The standing wait.** Each row's wait entry is written where the row's wait changes, the
  events that move `PumpRows::moves` today (a link placed, let go of, come to rest, woken; a port held
  or let go of as a handshake begins and ends), and the session's own entries and marks (L4) are its
  dues. The pass waits on the entries as they stand, with no take of the session's lock, and the rows
  it found are marked found, as `_pending` is. Deletes: `KeptWaits`'s judgement (`judged`,
  `stepped`, `turned_whole`, `moves`, `begin_pass`, `settle`, `keep`, `hold`, `fresh`,
  `begin_wait`, `take_set`, `faces_turned`, `Turned`, `OnKept`), `Session::pass_on_kept`,
  `Session::step_kept`, `Session::goes_on`, `Session::end_at_bound`, `Session::settle_kept`, the gather
  under the session's lock in `Session::link_wait` (`hold_ports_while_handshaking` as a read,
  `dues`, `counts_moved`), and `Session::rows_due_us`'s walk.
- **(b) The read with no look.** Each input the look reads is told where it happens: a placing left
  to a place by the row's own entry, which the place's tell wakes (`DirectFace::left` read by the
  row's turn, not a look); the open by the open, as it opens each row; the dial's answer by its row's
  entry (L4 (b)); a handshake completed and a link's end by the step that read them (L1); the time by
  the row's due entry (L2); a group's input where the group's step notes it. Deletes:
  `Session::look_input`, `DirectFace::next_input`, `LinkSupervisor::read_face`'s classification, and
  the look's own reading of `dial_opened`.

The first step of (a), (a)1, puts the face half of each row's entry in the row: what a wait on the
link's input names is told to the row's facts as the link is placed (`SiteFacts::tell_wait`, one
word packed from `WaitOn` under a count of its own, as the node is) and cleared as its pump goes, so
the wait over the rows (`SiteWire::input_wait`) and the read's claims (`Session::step_owed`, the
owner's give) read it off the row with nothing of the session's record held. Deletes
`LinkRx::input_on`, the read column's copy of the wait, and `PlacedLink::input`, the record's copy.
The walk over the record's places stays for (a)2, which builds the wait from the rows alone.

(a)2 builds each pass's wait with no take of the session's lock, in two steps:

- **(a)2A, the faces' half off the rows.** Each row gives its entry (`row_wait`: its wait word, its
  read's facts and, where the link's stack keeps a timer of its own, that timer through a try of the
  place), and the entries are gathered in the reader's buffer (`face_waits`) before the session adds
  the dials, the ports and its other entries under its lock (`LinkSupervisor::idle_wait`, which no
  longer reads a face's wire). The word tells a link that waits in its own loop apart from no link:
  a link placed with no handle is told so (`SiteFacts::tell_wait`), and a link whose pump went while
  its wire stays placed (a face carried over its joined links, the engine's drop) is told none
  (`SiteFacts::end_wait`), so the wait passes its row over where it waited on the dead link's
  socket before: no input is lost, as no pump reads that socket. Such a row is let go of by its
  life's due, not by input: the last joined link's loss arms the carried face's life now
  (`DirectIo::lose`'s `ends_face`, `arm_life`), and the look it wakes lets the face go
  (`multilink_join::a_face_carried_over_a_joined_link_tells_its_own_link_went_and_goes_as_the_last`);
  the engine's drop lets go of every row with no wait. Deletes the walk of the record's
  wires in `LinkSupervisor::idle_wait` and its `own_loop` branch on the wire.
- **(a)2B, the session's half in the seat.** The session's entries (its ports, its dials' answer
  words, its groups, its scouting socket, its wake) are written to the reader's seat by the session's
  turn under the lock, and every change of one owes the session's own entry now
  (`quiet_due_us`), as handing the seat to another read does; each pass gathers the rows' half and
  the seat's half with nothing held, and takes the lock only where the session's own entry is due or
  its wait found a session entry. Deletes `KeptWaits` and what judges it (`OnKept`, `Turned`,
  `Session::pass_on_kept`, `step_kept`, `goes_on`, `end_at_bound`, `settle_kept`), the gather
  under the lock in `Session::link_wait`, and `Session::rows_due_us`'s walk.

No wake is lost once the wait is built with no lock (a)2, by the sleep and wake rule: every writer of
a row's entry wakes or tells the read after its write, and the read reads the entries once more
after it has put its wait in place, before it sleeps. Who keeps which half, and in what order:

| entry of the row | writer | its order | the reader's order |
|---|---|---|---|
| the wait on its input (`SiteFacts::tell_wait`) | the placing, holding the row's read slot and the session's lock | count odd, Release fence, the two words, count even (Release), then the pump armed due now (`arm_pump`), whose due wakes the read | count (Acquire), the words, Acquire fence, count again: a torn read reads as a link in its own loop, a look again |
| the same, ended or cleared | the pump's drop (`SiteFacts::end_wait`), holding the slot; the place's clear (`FaceSite::fill`, `take`, `empty`), holding the place | as above, no wake: a row with no link to read gives the wait nothing to miss | as above |
| input held, buffer, a stop for room (`SiteFacts::tell`) | the read's own step, holding the slot | Release store, after the step; no wake, the read is the writer | Acquire load, after the wait is in place (a)2 |
| a write left owed (`SiteFacts::wrote`) | a send of any thread, holding the place | AcqRel count, then the reader woken where the link begins to owe (`FaceSite::tell_written`) | Acquire loads of the two counts, after the wait is in place (a)2 |
| input sorted for it by another link (`SiteFacts::tell_sorted`) | that link's read, any thread | AcqRel CAS, then `wake_reader_of` | Acquire load, after the wait is in place (a)2 |

The invariant (a)2 keeps, stated for a model checker: for every row, a write to its entry that a read
does not see before it sleeps is followed by a wake that ends that sleep. A writer that skips its
wake on what it reads of the read's wait owes a `SeqCst` fence between its write and that read, and
the read one between putting its wait in place and reading the entries again: a load after a store
may pass the store. A writer that always wakes owes none only where its wake is a read-modify-write
of the wait's word (a take, `AcqRel`) and the read puts its wait in place by one of the same word
(a register); a wake that loads the word to decide is the fenced case. (a)2B states, for each writer
of the table, which of the two it keeps (own-kernel I17).

Targets, per case, R until each step is measured: `pico-api-coop-nostd`, the cell down by at least the
bodies named above with bytes, 874 + 391 + 1,389 = 2,654 B, to at most 8,057 B; the rest of
`link_wait`'s gather and of `KeptWaits` is **M**. `pico-client-coop-nostd` holds no kept set (a build
without `listen` and `group` keeps none): (b) alone, down by `look_input`'s share there, **M**. The
target of the whole replacement stays zenoh-pico's cell, 1,308 B. Each step's measurement is its
register row's (`deploy/size-steps/register/l3-W2.toml`).

## 6. The measurement asked for (L0)

The explain reading of `pico-api-coop-nostd` with `--bodies`, read in section 1.1 **L**:

- wz: `Session<.*>::(look|face_look|row_turn|row_step|walk|session_turn|serve_session|pump|link_wait)$|SessionState<.*>::look|DirectFace<.*>::(begin_look|step_look)`
- zenoh-pico: `_zp_unicast_read_task_fn|_zp_unicast_read$|_zp_unicast_lease_task_fn|_z_unicast_process_messages|_z_unicast_recv_t_msg|_z_link_recv_t_msg|_z_socket_wait_readable`

## 7. What this note does not claim

It claims no figure past sections 1.1 and 5 before each step is measured. It does not change the life machine's transitions or
their effects (bring-up, loss, let-go), which stay bounded in the handshake and close jobs. It does not take
the read turn's other steps (`win-wire.md` section 10 lists their owner).

## 8. The completion proof of W1

Owner from 2026-12-18: lane `unit-receive`, by the coordinating session's ruling, which leaves
l3-readturn the read's wait (W2 (a)). Read from the size ledger's explain reports of main
`3123ff3d5f` (zenoh-pico pin `6a881c21dad1`), bytes given as api / client / peer
(`pico-api-coop-nostd`, `pico-client-coop-nostd` whose image is the verdict's `nostd`,
`pico-peer-coop`). A body's bytes are its symbol's summed over the areas the report splits it into
**L**; a line's bytes are **M**, asked in 8.6; **R** is read from the code. Nothing here was
measured by this lane.

### 8.1 zenoh-pico's same work, by line

zenoh-pico has no look at a link's life and no session's own turn. What it has in their place is
the read that closes on its own failure, two timed tasks and a reopen:

| function (rooted path @ needle) | lines and what they do | api | client | peer |
|---|---|---:|---:|---:|
| `src/transport/common/read.c` @ `z_result_t _z_read(` | the switch on the transport's type, one call each | 49 | 30 | 30 |
| `src/net/session.c` @ `z_result_t _zp_read(` | the program's read, one call | 13 | 13 | 13 |
| `src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(` | the first peer; a single read decodes one message and handles it, else the buffer is reset, read (`_z_unicast_client_read`) and processed | 226 | 226 | 226 |
| `src/transport/unicast/rx.c` @ `z_result_t _z_unicast_recv_t_msg(` | the single read: a stream's length then its bytes, or one datagram, then one decode | 340 | 340 | 340 |
| `src/transport/unicast/read.c` @ `static bool _z_unicast_client_read(` | the same read for the task: `false` where the bytes are not all in | 264 | 264 | 264 |
| `src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(` | decode and handle each message; any error returned, which ends the read | 281 | 281 | 281 |
| `src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(` | a closed transport ends the task; a client reads its one peer and, on a failed process, `_zp_unicast_failed_result`: the loss at its step; a peer waits on its peers' sockets (`_z_unicast_wait_peer_event`) and drops a peer whose read failed (`_zp_unicast_process_peer_event`, inlined) | 1,627 | 252 | 1,432 |
| `src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(` | the life's time: a peer that received nothing in a lease is expired (`curr_peer->common._received`), else the flag is cleared and the task wakes after the lease | 673 | 237 | 484 |
| `src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_failed_result(` | the loss: tokens undeclared, connectivity told, the transport closed and cleared, the reopen task spawned | 469 | 220 | 220 |
| `src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_keep_alive_task_fn(` | the keep-alive's time | 464 | 253 | 456 |
| `src/transport/unicast/accept.c` @ `_z_fut_fn_result_t _zp_unicast_accept_task_fn(` | a port's connection taken | 757 | 0 | 516 |
| `src/session/interest.c` @ `void _z_interest_peer_disconnected(` | a lost peer's interests | 218 | 178 | 178 |
| `src/net/session.c` @ `_z_fut_fn_result_t _z_client_reopen_task_fn(` | the redial | 922 | 906 | 906 |

The life's events are each told where they happen: the failed read in the read task, the expiry in
the lease task, a taken connection in the accept task. No line asks a link what it brought apart
from the read that brought it, and no line runs the session's own work after a read. The first six
rows are the read itself, the pass's (W2); the last seven are W1's counterpart: 5,130 / 2,046 / 4,192.

### 8.2 wz's bodies, and what is left of W1 to delete

Of the row's `deletes`, these are no longer on main: `Session::face_look` and `LookOf` (L3),
`LinkTurn`, `Session::carry_look`, `DirectFace::begin_look` and `DirectFace::step_look` (before
L1); L4's `LinkSupervisor::seen` and `SeatCalls::of`, and L5's `Session::owe_placing`, went
with other changes. What is left, as the images link it **L**:

| body | api | client | peer | at W1's end |
|---|---:|---:|---:|---|
| `Session::look` | 1,787 | 1,433 | 2,419 | its own lines go; the carry's call, the place's reading after it and the life's next due stay, in the one body each event calls |
| `Session::look_input` | 1,689 | in `look` | in `look` | its choice of the input goes; the dial it owes, the placing tried again and the link's own input (`DirectFace::next_input`) are made where they happen |
| `Session::row_turn` | 1,421 | 857 | 1,054 | stays; its test of whether to look goes |
| `Session::session_turn` | 5,594 | none | 3,340 | stays as the session's one entry body; its wiring goes (L4) |
| `SessionState::look` | 5,275 | 1,581 | 2,282 | stays: it is the carry (`SessionState::carry` and the effects' I/O inlined), the one body every event calls |
| `Session::look_at_answered_dials` | 0 | 0 | 0 | not linked in these images: their dials name no answer |
| sum | 15,839 | 3,871 | 9,168 | |

`session_turn` is not built where the build has neither `listen` nor `group` (client): there the
dial role's look serves the session's bookkeeping (`books` in `Session::look`).

### 8.3 The cause

The cell is over zenoh-pico's by 10,709 / 1,825 / 4,976, and the most of that is not the look:

- **The carry** (`SessionState::look`, 5,275 / 1,581 / 2,282) is the life's effects carried out:
  bring-up, loss, let go, a handshake's end, a dial given up. zenoh-pico has them in its open, its
  failed result and its reopen. They stay with W1; their size is the life machine's (WW-E).
- **The session's own work** in `session_turn` (5,594 / none / 3,340): a port's connections taken,
  the periodic jobs, the endpoints besides dialled, the ledger, matching and gets. zenoh-pico has its
  accept task and its timed tasks. They stay; the accept and the ticker are cells of their own (5).
- **The look's own form**, what W1 deletes: the input chosen apart from the event that made it
  (`look_input`), the test in `row_turn` that decides to look, the look's test that the life
  moves (`moves_link`), and `session_turn`'s wiring. This is the part zenoh-pico does not have.

### 8.4 The target

| | api | client | peer | zenoh-pico |
|---|---:|---:|---:|---:|
| the cell now (8.2) | 15,839 | 3,871 | 9,168 | 5,130 / 2,046 / 4,192 |
| (a) deleted, at most **R** | 380 to 980 | 180 to 480 | 330 to 880 | |
| (b) added, at most **R** | 100 to 250 | 200 to 550 | 100 to 250 | |
| the cell after W1 **R** | 14,959 to 15,709 | 3,591 to 4,241 | 8,388 to 9,088 | |

(a) by part, api / client / peer, upper bounds from the bodies' structure: `session_turn`'s wiring
(the served calls copied into `SeatCalls`, the per-pass `tell_found`) 150 to 400 / 0 / 100 to 300;
`Session::look`'s own lines (`moves_link`, the client's `books` branch) 150 to 350 / 100 to 250 /
150 to 350; `look_input`'s choice and its frame 50 to 150 each; `row_turn`'s look test 30 to 80
each. (b): each event calls the one carry body with its input (the shape `Session::close_row`
already has, 114 B in the client with its lock and let go), 20 to 50 B a site over five sites (the
walk's loss, the life's due, the open, the placing tried again, a dial's answer); in the client, an
entry of its own for the session's bookkeeping, which rides on the look today, 100 to 300 more.

So W1, finished, takes back at most about 1 KB in api and peer, and in the client it is not shown
to take back anything. The estimate of 9,000 to 11,000 B was the `read_pass` cell's (5), which
counts what moves out of `session_turn` as gone; the image keeps it.

#### 8.4.1 The read whole, and what it is to be in the ultimate structure

The bodies that stay at W1's end (8.2) are the read's work, so the read's target is set on the
whole of it, each wz body against the zenoh-pico lines that do its work, every area summed **L**
(the explain reports of 8). Four parts:

| part | wz bodies | zenoh-pico lines that do the same work | wz | zenoh-pico | over |
|---|---|---|---:|---:|---:|
| P1 the pass and its wait | `Session::pump`, `Session::link_wait`, `Session::end_wait` | `src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(` (the closed check, the client's read, the peers' wait `_z_unicast_wait_peer_event` and `_zp_unicast_process_peer_event` inlined), @ `static bool _z_unicast_client_read(`, @ `static z_result_t _z_unicast_process_messages(`; `_z_socket_wait_readable`, `_z_unicast_update_rx_buffer` | 8,458 / 1,584 / 3,118 | 2,648 / 1,273 / 2,453 | 5,810 / 311 / 665 |
| P2 the look | `Session::row_turn`, `Session::look`, `Session::look_input` (with `next_input`, `dial_left`, `dial_in_room` inlined) | none of its own: the read task's `if (_z_unicast_process_messages(ztu, curr_peer, to_read) != _Z_RES_OK)` and `drop_peer = true;` tell the loss where it is read; a handshake's steps are read in the blocking open (`_z_unicast_handshake_open`, the OPEN job) | 4,897 / 2,290 / 3,473 | 0 | 4,897 / 2,290 / 3,473 |
| P3 the carry | `SessionState::look` (the carry and the effects' I/O), `Session::begin_handshake` | `src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_failed_result(`, @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(`, @ `_z_fut_fn_result_t _zp_unicast_keep_alive_task_fn(`; `src/session/interest.c` @ `void _z_interest_peer_disconnected(`; `src/net/session.c` @ `_z_fut_fn_result_t _z_client_reopen_task_fn(`; `_z_unicast_transport_close`, `_z_transport_clear` | 6,084 / 1,581 / 2,932 | 2,828 / 1,876 / 2,326 | 3,256 / -295 / 606 |
| P4 the session's own turn | `Session::session_turn` (`serve_session`, `make_seat_calls`, the accept and `run_due_tickers` inlined), `dial_besides`, `hand_lost_tokens`, `start_ticker`, `stop_ticker`, `walk_dues`, `Timing::left_dues`, `read_matching`, `tell_matching` | `src/transport/unicast/accept.c` @ `_z_fut_fn_result_t _zp_unicast_accept_task_fn(`; `_z_open_connect_locator` (api, peer); `_z_liveliness_subscription_undeclare_all`; `_z_write_filter_callback`; `_z_pending_query_process_timeout` and its task | 10,119 / 350 / 5,459 | 3,116 / 472 / 2,341 | 7,003 / -122 / 3,118 |
| the read | | | 29,558 / 5,805 / 14,982 | 8,592 / 3,621 / 7,120 | 20,966 / 2,184 / 7,862 |

zenoh-pico's executor (`_z_executor_*`, 7,812 / 4,475 / 4,475 in the driver area) runs its tasks
as wz's own runtime runs its timers; both are left out of every part.

**The target in the ultimate structure**, by case **R**: zenoh-pico's lines of the table, plus the
one work zenoh-pico does not do in its read, a handshake's steps read by a read that does not block
(`begin_handshake` and the link's own input, about 800 to 1,200 / 300 to 500 / 700 to 1,000):

| | api | client | peer |
|---|---:|---:|---:|
| the read now | 29,558 | 5,805 | 14,982 |
| target | 9,400 to 9,800 | 3,900 to 4,100 | 7,800 to 8,100 |
| to take back | 19,750 to 20,150 | 1,700 to 1,900 | 6,880 to 7,180 |

In that structure P2 has no body: a link's loss and its input are lines of the pass (P1), as
zenoh-pico's read task has them, and its times are the timed entries of P3. So what P2 holds is
taken back only where its work goes into P1's and P3's lines within their targets, not by deleting
the look's form alone (8.4, at most 880 B).

**Which replacement is the read's main one**, by what each part is over:

- api: P4, the session's own turn, 7,003 (the accept, `PF-4` and `AC-2`; the tickers and dues,
  given to this lane; the endpoints besides, `WP-1` and `OL-8b`); then P1, 5,810 (W2,
  l3-readturn); then P2, 4,897; P3, the carry, 3,256.
- client: P2 alone, 2,290: the look is the whole of the client's over; the carry and the session's
  work are at or under zenoh-pico's.
- peer: P2 3,473, then P4 3,118.

So the carry (P3) is not the read's main replacement in any case. W1 as written takes back at most
880 B of P2; the read's main replacement is P2 and P4 together: the life's inputs told by the pass's
lines and the session's own work as timed entries, each body one of zenoh-pico's (the read task,
the lease and keep-alive tasks, the accept task), the register's row `RD-1`. W1 folds into it as
its first step.
`session_turn` is named by three rows (`WP-1` 9,000 to 15,000, `OL-8b` 3,354 to 3,764, and W1's
before 8): its bytes are counted once here, in P4.

#### 8.4.2 The M1 reading, by line

The explain reading of origin/main `a1bca3395f` with `--bodies` (the patterns of 8.6), read
2026-12-18 **L**. Between 8's reading and this one the read's seat landed, which moved
`accept_links` out of `session_turn` into a body of its own and the session's entries into
`seat_wait`. The parts of 8.4.1 again, api / client / peer:

| part | wz | zenoh-pico | over |
|---|---:|---:|---:|
| P1 (`pump`, `link_wait`, `seat_wait`, `end_wait`) | 7,974 / 1,301 / 3,107 | 2,648 / 1,273 / 2,453 | 5,326 / 28 / 654 |
| P2 (`look`, `look_input`, `row_turn`) | 4,776 / 2,290 / 3,473 | 0 | 4,776 / 2,290 / 3,473 |
| P3 (`SessionState::look`, `begin_handshake`) | 6,084 / 1,581 / 2,932 | 2,828 / 1,876 / 2,326 | 3,256 / -295 / 606 |
| P4 (`session_turn` 2,379 / none / 805, `accept_links` 2,419 / none / 2,038, the besides, tokens, tickers, dues and matching) | 9,045 / 350 / 4,962 | 3,116 / 472 / 2,341 | 5,929 / -122 / 2,621 |
| the read | 27,879 / 5,522 / 14,474 | 8,592 / 3,621 / 7,120 | 19,287 / 1,901 / 7,354 |

**P2 by line.** The lines of the look that are its own, choosing an input apart from the event:
`Session::look`'s own lines and the reads of a face, a node and a link it makes to choose
(`direct::look`, `faces::read_face`, `faces::read_node`, `faces::node_is_held`,
`link_life::read_link`, `link_life::first_row`), `look_input`'s and `next_input`'s own with
`link_life::read_departure` and `group::life_input`, and `row_turn`'s own lines, where its test
to look is:

| | api | client | peer |
|---|---:|---:|---:|
| `Session::look`, own | 701 of 1,787 | 598 of 1,433 | 894 of 2,419 |
| `Session::look_input`, own | 712 of 1,689 | in `look` | in `look` |
| `Session::row_turn`, `direct::row_turn`'s lines | 150 of 1,300 | 202 of 857 | 150 of 1,054 |
| at most deleted | 1,563 | 800 | 1,044 |

The rest of P2 is work that moves to the event that makes it: the replay's turn (`turn_replay`
60 to 83), the place read after the carry, the life's next due (`arm_life`, `session_timers::arm`),
the dial a life owes (`dial_left`, `dial_in_room`, `dial_row`), the facts a loss ends
(`end_closed_facts`), the standing-by read (`standing`). `direct::look`'s own lines hold the
carry's call too, which stays in the one body each event calls.

**P4 by line**, `session_turn` of the api (2,379): the periodic jobs inlined, 928
(`periodic_jobs::take_next_due` 403, `run_due_tickers` 158, `rearm` 153, `jobs_due_at` 57,
the rest of `periodic_jobs` 124, `take_next_where` 33); the wiring, 637 (`session_turn`'s own 243,
no line 164, the wait's buffer put back 82, `serve_session` 71, `make_seat_calls` 33, the wait's
reads 44); the ledger's work (`wake_standing_by` 77, `ledger::owes`, the gets ended, the
deliveries) the rest. Peer (805): the wiring about 470, the ledger's work the rest.

zenoh-pico's same lines: the client's read task tells its loss in three lines,
`src/transport/unicast/read.c` @ `if (_z_unicast_process_messages(ztu, curr_peer, to_read) != _Z_RES_OK) {`
and the return after it, 49 B; its lease task tells an expiry in two lines,
`src/transport/unicast/lease.c` @ `if (curr_peer->common._received) {` (17 B) and the call of
`_zp_unicast_failed_result` (13 B). That is the size an event's call is to be.

**8.4's bounds read again.** (a), at most: api 1,563 + 637 = 2,200, client 800, peer 1,044 + 470 =
1,514, less the carry's call each `direct::look` keeps (**M2**). (b) as 8.4. So (b) - (a) is
-2,100 to -1,950 api, -600 to -250 client, -1,414 to -1,264 peer, at most, before the carry's
call is counted back: the client is now read to win, and the spike of 8.5 measures it.

#### 8.4.3 P4 by body: the session's own work as timed entries

P4 is taken first: it is the largest part over in the api (5,929) and the second in the peer
(2,621) (8.4.2). Its bodies, by the explain reports of 8.4.2 (`a1bca3395f`) **L**, api / client /
peer, and who takes each:

| wz body | api | client | peer | zenoh-pico's body for the same work | api | client | peer | taken by |
|---|---:|---:|---:|---|---:|---:|---:|---|
| `accept_links` | 2,419 | - | 2,038 | `_zp_unicast_accept_task_fn` | 757 | - | 516 | `PF-4` (B1 of `docs/size/steps/peer-as-pico.md` 3) |
| `dial_besides` | 1,663 | - | 1,313 | `_zp_add_peers_task_fn`, `_z_add_peers`, `_z_add_peers_impl` | 1,119 | - | 1,119 | `WP-1` (B4 there) |
| `session_turn` | 2,379 | - | 805 | the executor's choice of the next task (`_z_executor_get_next_fut`), shared with the read and lease tasks | 760 | 760 | 760 | this section |
| `Timing::left_dues` (`quiet_dues`, `quiet_due_us`, `due_inputs` inlined) | 462 | - | - | none: a task's wake time is written as the task returns (`_z_fut_fn_result_wake_up_after`) | 0 | 0 | 0 | this section |
| `Session::walk_dues` | 466 | - | 456 | the lease task's walk of its peers (`src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(`) | in P3 | in P3 | in P3 | this section, into the pass's walk |
| `start_ticker`, `stop_ticker`, `next_due_ms` | 1,294 | - | - | `_z_executor_spawn`, `_z_executor_cancel_fut` | 739 | 739 | 739 | stays (the program's periodic jobs) |
| `hand_lost_tokens` | 659 | - | - | `_z_liveliness_subscription_undeclare_all`, `_z_interest_peer_disconnected` | 505 | 178 | 178 | stays, called by its entry |
| `read_matching`, `tell_matching` | 401 | 350 | 350 | `_z_write_filter_callback` | 530 | 471 | 471 | stays, called by its entry |
| `time_out_gets` | 295 | - | - | `_z_pending_query_process_timeout` and its task | 135 | 1 | 1 | stays, called by its entry |

zenoh-pico's executor bodies (8.4.1 leaves them out on both sides) are named here only as the
shape wz's own work takes: zenoh-pico has one queue of tasks, each with the time it asked to run
again, and nothing that reads every duty to find when the session is next due. wz reads every
duty at every hold that moved one: `Timing::quiet_due_us` asks nine sources (the ledger owed or
its counts moved, a port to ask, endpoints owed their faces, tokens to retract, the gossip, the
seat, the ledger's time, the jobs' time, a port's time again, the router's tick), `due_inputs` and
`due_unmoved` copy and compare them at each let-go (`Session::let_go_moved`), and `serve_session`
reads them again as flags for `session_turn` to dispatch. That is the look's form again (P2), on
the session's own work: a duty is told by a poll, not by the event that makes it.

**The structure.** The session's own work is a short table of timed entries, one for each kind
of duty, each cfg-gated as its duty is: the ledger (its due time, or now where it is owed), the
program's jobs (the tickers' next due), a port to ask or listen on again, the tokens to retract,
the gossip, the router's tick, the seat. The endpoints owed their faces are not an entry (the
boundaries below). The event that makes a duty arms its
entry where it is made, as zenoh-pico's task returns its wake time: `Ledger::owe`,
`Ledger::owe_leg_due` and the counts' writers arm the ledger; a ticker's start and rearm the jobs;
a port's refusal and a connection waiting the port's; a lost link's
retraction the tokens. An arm lowers the entry and the session's due word together, so the word is
written where a duty is made and read nowhere else: the let-go's copy and compare of the due's
inputs, and `left_dues`, have nothing left to do. The session's turn is one walk of the table: each
entry come by the reading is cleared and its one body called (`accept_links`,
`hand_lost_tokens`, `run_due_tickers`, the ledger's sweep). The rows' bound is not a second walk:
the pass already walks the rows, and lowers the bound as it turns each (`walk_dues` folded into it).

**The seat's entry, and the three things `DUE_READ_ANEW` holds today.** The session's word reads
`DUE_READ_ANEW` (`Timing::quiet_due_us`) for three different things, which the table tells apart:

| what the word says today | why | in the table |
|---|---|---|
| the seat is stale (`Timing::seat_moved`) | the reader's seat holds the session's own entries of a wait (`Timing::seat_waits`, `SeatTarget::Kept`) at a count of them (`EngineHalf::seat_at`) the links' count (`entries_moves`) has moved past, or before the handshakes under way asked the ports held | an entry of its own, the seat's: armed where the links' entries move and where the ports' hold is asked, due now; its body writes the seat again and nothing else. The seat is written in one body, `seat_waits`' `Kept` arm, by the open and the session's turn (l3-readturn's PW-2a); the line that sets `seat_at` there is where the seat's entry is let go of |
| a turn is owed now | the ledger is owed or its counts moved, a port is to be asked, tokens are to be retracted, the gossip owes its answer | the entry of each such duty, armed due now by the event that makes it; the turn serves those come and no other |
| no wait can be bounded by the session's clock | the program moves the clock and gave no wake (`time-base`, `clock_moves` with no `SessionWake`), so every pass must read the session | not an entry: a fact of the session's open. The word is written so once at the open and no arm lowers it past that. A due past the word's bits (`DUE_READING`) is written so by the arm that makes it |

So a stale seat no longer has the whole of the session's work read to rewrite it, and a duty made
now no longer has the seat compared to serve it. Until PW-2a lands, the seat's entry is armed where
`seat_moved` reads today, and moves with the seat's one writer when it lands.

**M3, the reading by line** (`e05fe3eebb`, the explain of `pico-api-coop-nostd` and
`pico-peer-coop` with these bodies, each line given to the body it was written in) **L**, api /
peer. `Timing::seat_moved` is out of line and was not asked; its bytes are its symbol's in the
same run's report:

| what the lines do | body | api | peer | in the table |
|---|---|---:|---:|---|
| the program's jobs run (`take_next_due`, `rearm`, `run_due_tickers`, `jobs_due_at`, the queue's `Vec`, the callback called and dropped) | `session_turn` | 1,087 | 0 | stays, the jobs' entry's body |
| the ledger's work (`wake_standing_by`, the gets ended, `owes`, the matching read and told, the ledger settled) | `session_turn` | 240 | 163 | stays, the ledger's entry's body |
| the lost tokens handed and the deliveries they make (`make_seat_calls`) | `session_turn` | 72 | 0 | stays, the tokens' entry's body |
| the call of `accept_links` | `session_turn` | 28 | 26 | stays, called by the ports' entry |
| the endpoints' flag read (`serve_session`'s `besides`), its branch and the call of `dial_besides` | `session_turn` | 57 | 61 | WP-1a's: it dials the endpoints where the dial role's life goes `Up` or `Held` |
| the waits put back and told, the found port's row (`FoundPorts`, `port_row`, the rows' slots read) | `session_turn` | 324 | 333 | PW-3's lines, written there |
| the dispatch: the flags read (`serve_session`'s `accepts`, `lost_tokens`), `port_due_again`, `Ports::again`, the turn's own branches and its hold | `session_turn` | 179 | 126 | goes: the walk of the entries |
| no source line (the frame, the spills) | `session_turn` | 375 | 77 | in part |
| the due read whole (`left_dues` 111, `quiet_due_us` 103, the ledger's `holds` 77, `quiet_dues` 38, the rest the sources asked) | `Timing::left_dues` | 462 | - | goes |
| the inputs copied at a let-go | `Timing::due_inputs` | 83 | - | goes |
| the seat compared | `Timing::seat_moved` | 109 | - | goes: the seat's entry |
| the rows' due walked (`walk_dues` 146, the rows' slots 86, `word_due_us` 45, the words loaded) | `Session::walk_dues` | 466 | 456 | folded into the pass's walk |

Most of `session_turn` is the bodies the entries call, which stay; what the entries replace in it
is its dispatch and part of its frame. The peer's dispatch (126) is about the size of the walk
that replaces it, so the peer's part is the fold of `walk_dues`.

**The target**, by those lines **L** and by what the table adds **R**, api / client / peer:

| | api | client | peer |
|---|---:|---:|---:|
| now: the bodies of the M3 table | 3,482 | 0 | 1,242 |
| WP-1a's: the endpoints' flag and dial **L** | 57 | 0 | 61 |
| stays: the jobs, the ledger, the tokens, the ports' call **L** | 1,427 | 0 | 189 |
| stays: PW-3's lines as they read now **L** | 324 | 0 | 333 |
| the turn's frame **R** | 200 to 375 | 0 | 40 to 77 |
| the turn's walk of the entries, each calling its body **R** | 100 to 250 | 0 | 80 to 200 |
| the head of the table written at an arm **R** | 40 to 80 | 0 | 30 to 60 |
| the arms, one line each where a duty is made: eight kinds in the api, two in the peer (zenoh-pico's lease expiry is 30 B, 8.4.2) **R** | 120 to 240 | 0 | 30 to 100 |
| the rows' bound in the pass's walk **R** | 30 to 60 | 0 | 30 to 60 |
| **after** | 2,241 to 2,756 | 0 | 732 to 1,019 |
| **taken back** by RD-1, WP-1a's apart | 669 to 1,184 | 0 | 162 to 449 |

The lines take the target down from the **R** written before them (925 to 1,295 / 486 to 736),
which counted the frame and the peer's dispatch as going whole. Two parts are not in it yet, both
api only, both asked as **M3b**: the let-go's compare of the due's inputs (`Timing::due_unmoved`,
inlined into every hold's let-go, `CoreGuard::letting_go`; the out-of-line `CoreGuard` drop is 337
in the api and 101 in the peer, which has no due, so at most 236 of it), and `Timing::dues` (557
whole), whose call of `left_dues` becomes a read of the table's head. The client has no P4 of its
own (its bookkeeping is the look's, P2) and takes no step of it.

**What it deletes**: `Session::session_turn` (its dispatch becomes the walk of the entries),
`Session::serve_session`, `Timing::left_dues`, `Timing::quiet_dues`, `Timing::quiet_due_us`,
`Timing::due_inputs`, `Timing::due_unmoved`, `Timing::seat_moved` (the seat's entry is armed
where it moved), `DueInputs` and the engine's `due_left`, `SessionDue`'s `due_of` (the word is
written by the arms), `Session::walk_dues`.
`SessionServed` is `l3-W1-L4`'s and goes with it.

**The boundaries.** l3-readturn's PW-3 rewrites `session_turn`'s `back`, `told` and `FoundPorts`
lines; the port's entry takes the place of `served.accepts` there, so its line becomes
`entry came || own.ports.row().is_some()`, and the seat (PW-2) arms its own entry where it writes the
seat. `PF-4`'s accept is called by its entry and keeps its own body's steps. The endpoints owed
their faces are no entry of the table: l3-readturn's WP-1a dials them at the edge where the dial
role's life goes `Up` or `Held` and deletes `SeatCalls::besides`, with the besides' flag and
call in `session_turn` (57 / 61 of M3's lines). `make_seat_calls` and the deliveries it makes stay where they are.

**The steps.** (1) **M3**, the explain reading with `--bodies` of the api and the peer, by source
line: wz `Session<.*>::(session_turn|serve_session|walk_dues|run_due_tickers|make_seat_calls|let_go_moved)$|Timing.*::(left_dues|quiet_dues|quiet_due_us|due_inputs|due_unmoved)`,
zenoh-pico `_z_executor_get_next_fut|_z_executor_spawn|_zp_unicast_lease_task_fn|_z_pending_query_process_timeout_task_fn`;
it replaced the **R** of the target by the lines' bytes (above); **M3b**, the same with
`CoreGuard.*::drop$` and `Timing.*::dues`, reads the let-go's compare. (2) The spike, the table and its arms in
the api and the peer, measured against its merge base in the four images (**M4**): it is the
completion proof of 8.5 for P4, and no step lands before it reads at most 0 in every image with no
RAM grown. (3) `walk_dues` folded into the pass's walk, with `PF-2`'s pass. The order with
l3-readturn (c9, 2026-12-18): its PW-3 rewrites `session_turn`'s `back`, `told` and `FoundPorts`
lines and lands first; the code of (2) that moves `session_turn` is written on it.

### 8.5 The proof

A step of W1 starts only where (b) - (a) is at most 0 in every verdict image and RAM does not grow
(owner, 2026-12-18). By 8.4 **R**: api -880 to -130, peer -780 to -80, client -280 to +370, pdef
and ship **M**. The client is not proven, so the first commit of W1 is a spike measured before
anything lands: the look deleted in the client's form (no `listen`, no `group`), its bookkeeping
an entry of its own, every event calling the carry with its input, one body each, no closure and no
`dyn`, measured by the verdict against its merge base in the four images. Where it grows the client,
W1 is closed with what it is (8.2) and no step of it lands; where it does not, the steps of 8.6 follow.

The boundary with l3-readturn, one line: W1 takes the look and the session's turn (`Session::look`,
`look_input`, `DirectFace::next_input`, `row_turn`'s look test, `session_turn`, `tell_found`,
`look_at_answered_dials`, that is W2 (b) as well); l3-readturn keeps every body that builds,
holds or hands in the pass's wait (`link_wait`, `WaitedRows`, `LinkSupervisor::idle_wait`, the
seat, `FoundPorts`, `end_wait`, `session_turn`'s `back` and `told`), and W1 edits
`session_turn` only after W2 (a)2B takes the wait out of it.

### 8.6 The steps, and the measurement asked for

1. **M1**, the explain reading with `--bodies` of the three cases, by source line:
   - wz: `Session<.*>::(look|look_input|row_turn|session_turn|end_wait|close_row|open_links)$|SessionState<.*>::look|DirectFace<.*>::next_input`
   - zenoh-pico: `_z_read$|_zp_read$|_zp_unicast_read$|_z_unicast_recv_t_msg|_z_unicast_client_read|_z_unicast_process_messages|_zp_unicast_read_task_fn|_zp_unicast_lease_task_fn|_zp_unicast_failed_result|_zp_unicast_keep_alive_task_fn`

   It replaces the **R** bounds of 8.4 (a) by the lines' bytes.
2. The spike of 8.5, measured (**M2**). It decides whether W1 goes on.
3. L4 (d): `session_turn`'s wiring, after W2 (a)2B.
4. The look deleted in every form: `look_input` and `next_input` folded into the events that make
   their inputs, `Session::look` reduced to the carry's one caller.

By 8.4.1 these are the first steps of the read's replacement, P2 and P4 together; M1 gives
the lines of both, and P4's steps are read from them before any is designed.
