# A link's life told where its events happen: the read without a look

Design of the read job's structural replacement for `pico-api-coop-nostd`, written for the lane that owns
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
| L5 | WW-R2's rest, folded into this replacement: each look takes its face's send place before the session's lock, waiting for a send that holds it, in the one order of the session's locks (section 4.1), so a placing or a drop of the link the look makes is made under that hold | `Session::owe_placing` (62 B), the look's try of the place (`FaceSite::try_hold_for_placing`), the placing a look owes its next (`FaceRecord::handshake_owed`, the link's use of `DirectFace::places_first` and the life's due armed again for it) | a handshake begun while a send holds the place is placed by the same look, once the send lets go, with no placing owed; a look that drops a lost link while a send holds the place drops it under its own hold |

### 4.1 The order of the session's locks (L5)

A thread takes the session's locks in one order: the reader's seat, a face's read slot, the face's
send place, the session's lock. The order is declared once, in the runtime
(`wz_runtime_coop::sync::HoldRank`), and every wait for one of these locks is marked with its rank
(`RankHeld::waited`): a debug build on `std` fails, at once, a wait made under a lock of a later rank,
which is the edge that would close a cycle. A try waits for nothing and closes no cycle. This is the
lock hierarchy of the textbook (a total order on the locks, each thread taking them in that order), and
it is the whole of the session's deadlock avoidance.

Before L5 the look broke the order's spirit to keep its letter: it took the session's lock first and
then only tried the face's send place, since a send holds the place while it waits for that lock. A try
that found the place held left the placing of a made link to the next look (`Session::owe_placing`,
the record's `handshake_owed`, `DirectFace::places_first` and the life's due armed again), and a
drop of the link to the place's holder (`FaceSite::empty_or_next`). L5 takes the place in the order:
the look waits for it before the session's lock (`Session::place_first`), as the taken link's placing
already does, so every placing and drop the look makes is made under its own hold and none is owed.
Since L1 to L4 a look comes only with an event of the face's life (a loss, a due, the open, a close), so
the wait is one take of the place an event, and a send lets go of the place whatever the read holds: a
send never waits for a read's slot.

What stays: a close the program asks of a row is made under the session's lock by the program's
thread, which holds no place, so the drop of the link it makes is still left to the place's holder
(`FaceSite::empty_or_next`) until that close is a word the read takes at its next pass (WW-R1's close
word, whose register row deletes it). A group's row keeps its own owed change of its send half
(`Session::group_first`, `Session::group_input`, its second look) until the group's lane takes it
under the same rule, the field `DirectFace::places_first` with it.

The order is a model checker's target too: the own-kernel lane's loom tests are to hold a look that
waits for a place against a send that holds the place and waits for the session's lock, both ways, with
no interleaving left waiting.

## 5. The estimate

Two readings, which differ, and the step is judged on the image:

| reading | L1 to L4 | why |
|---|---:|---|
| the `read_pass` cell | -9,000 to -11,000 B | the cell counts `session_turn` whole, so the accept (2,555 B) and the ticker (1,396 B) it inlines leave the cell when they leave `session_turn` |
| the api image | not read yet, far less than the cell | the accept and the ticker move to cells of their own and stay; what goes is the look's bodies (L1 to L3) and the session's wiring (L4: about 560 B of `session_turn`'s own, `seen`'s 281 B, the ready mark); each step's measurement reads it |

The accept (`accept_at` 1,234 B against zenoh-pico's `_z_tcp_accept`, accept task and `_z_unicast_handshake_listen`)
and the ticker (1,396 B) are cells of their own, with lanes of their own, not this replacement's.

After L4 the `read_pass` cell still holds `pump` (4,544 B: the pass on the kept set 874 B, `walk_rows`'s
`next_declared` 884 B, the kept set's `keep` 391 B) and `Session::look` (`look_input` 1,389 B, the carry).
The next replacement's candidates: the kept set, which a pass whose wait names its rows' entries
(as L4 (a) names the ports') no longer needs to hold apart from the walk; and the look's body, which
L1 to L3 left as the one carry of a face's input, against zenoh-pico's `_z_unicast_process_messages`.
Each step's measurement is the register row's (`deploy/size-steps/register/l3-W1.toml`).

## 6. The measurement asked for (L0)

The explain reading of `pico-api-coop-nostd` with `--bodies`, read in section 1.1 **L**:

- wz: `Session<.*>::(look|face_look|row_turn|row_step|walk|session_turn|serve_session|pump|link_wait)$|SessionState<.*>::look|DirectFace<.*>::(begin_look|step_look)`
- zenoh-pico: `_zp_unicast_read_task_fn|_zp_unicast_read$|_zp_unicast_lease_task_fn|_z_unicast_process_messages|_z_unicast_recv_t_msg|_z_link_recv_t_msg|_z_socket_wait_readable`

## 7. What this note does not claim

It claims no figure past sections 1.1 and 5 before each step is measured. It does not change the life machine's transitions or
their effects (bring-up, loss, let-go), which stay bounded in the handshake and close jobs. It does not take
the read turn's other steps (`win-wire.md` section 10 lists their owner).
