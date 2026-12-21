# One session body: one read, one face table, one open

Status: in progress, 2026-12-17.

The skeleton of the body reconstruction the five-family reading asks
for; the look's fold (section 7) and the kept set's removal are built, `session_turn` stands. It folds bodies; it is not a list of diets. Behaviour is held by the tests named in section 6,
not by the bodies that hold it today.

## 1. The reading it answers

The api twin `pico-api-coop-nostd`, the families of `deploy/size_register.toml` counted by the
register's own rule (`size_register_gate.family_of`: areas sessions, driver and transport; wz
names keyed by `generic_key`), from the explain of 2026-12-15:

| family | wz | reference | wz bodies above the whole reference family |
|---|---:|---:|---|
| read-turn | 29,353 | 3,576 | `Session::look` 7.8K, `session_turn` 4.8K, `SessionState::look` 4.8K, `pump` 4.2K, `link_wait` 2.8K |
| peers | 19,595 | 7,674 | none alone; `place_link_session` 2.7K, `face_link_at` 1.7K, `listen_row` 1.5K, `walk` 1.3K, `dial_besides` 1.0K |
| open-close | 13,146 | 3,652 | `assemble` 3.7K, `close` 2.3K; `lend_session` 2.4K, `open_links` 1.3K |
| lease | 3,255 | 1,834 | `TransportTimers::read_due` 1.2K against the reference's lease task 0.55K |
| tasks | 2,167 | 1,332 | none |
| five | 67,516 | 18,068 | |

Named by symbol, a wz body counts what is inlined into it. Re-read by the source line of each
byte, about 5.5K of read-turn is other families' work inlined there (multicast 2.6K, transport
1.2K, platform 0.5K, links 0.5K, query 0.3K), so the like-for-like gap is about 62K to 18K.
Of the 31 read-turn and peers bodies read by line (33.0K), the bytes are: the duty the reference
does too 61%, the lock and place machinery of the read (place waits, seats, slots, kept waits,
room, cells) 14%, the same small accessor inlined into several bodies 9%, spill and frame of
large bodies with no source line 13%, panics and bounds 2%. Monomorphization adds nothing: the
image instantiates each engine body once.

So removing the machinery alone stops near 2.5 times the reference. What makes the duty itself
larger is structural: the read decides under the session's lock and writes what it decided into a
record (`LinkTurn`, the duty outbox), which a second body carries out after the lock is let go;
a face lives in two tables kept parallel by its row number (the session core's `FaceTable`
of `FacePlace { row, told, up, record }` under the session's lock, whose record is the
supervisor's of the link and the registry's of what the declarations told the face, and the
engine's `DirectRows`, `PumpRows<FaceSlots<DirectFace>>`, whose read slot and send site are under
the face's locks, laid out and made by a lend and a maker of its own), with `LinkSupervisor`'s
methods and ports over the first, and each body reconciles the two; the session's own work (accept, periodic jobs, dials
owed) runs in an entry apart from the faces' turns; and the open lays out each table by a lend
of its own.

## 2. The reference's structure

One transport holds its peers in one list. Each peer holds its socket, its receive buffer, its
lease and its sends under a mutex of its own (`mutex_tx`); the read task owns the receive side
and takes no session lock to read. A read is: wait on the sockets, read a batch, decode it,
dispatch each message; the dispatch takes the session's mutex where it touches the session's
tables and lets it go around a callback. The lease task walks the same list. The accept task adds
a peer to the list after its handshake. The open makes the session and the transport and opens
each locator by one call.

## 3. The structure

**One face table.** `FaceTable<Row>` is the only place a face exists. A row holds the link (its
socket, its receive buffer and the receive cursor), the send part under the row's own lock (the
one place a send waits), the life (one value of the link machine), the peer's zid, the row's
lease and keep-alive dues, and the interest bits the read waits on. A listen endpoint is a row of
kind listener whose readable event is an accept. Membership (add, remove) is the session lock's;
nothing else of the read is.

One table does not mean one borrow. A place has two parts: the part the session's lock guards
(the life, the dues, the zid, what the declarations told the face), reached through the table as
today, and the part a read and a send reach without it (the link body, the read slot, the send
place, the routes), which a `&mut` of the first must never cover. The table's store lays both
parts of a place out together, at one address computed from the place's number, under one kinds
column, one bound of held places, one maker and one let-go. What goes is the second table
(`PumpRows`, `FaceSlots`, `LentOnceRows`, `OnceRows`), its own lend at the open
(`lay_direct_faces`), its own makers (`count_face_rows`, `make_face_row`), its own held bound and
the walks that reconcile the two.

The row's fields and the lanes whose parts they are:

| field | today | lifetime and lock |
|---|---|---|
| link | the link body (`StreamFlow`, `DatagramFlow`) in the link driver: socket, receive buffer | the link's; the read alone receives |
| tx ring | `TxRegion` (`link/records.rs`): `TxRing` + record length + bytes + parked, inside the link body behind its send half's lock (`TxHold`) | kept whole; the read's `try_hold` never waits; the send half's lock stays a layer below the send place's |
| send place | `SendPlace<RingLend>` (`transport_tx/ring_lend.rs`) and `LinkTx.batch_slots` | the row's send place lock, the one place a send waits |
| routes | `PushRepeats` / `PushApart` today, one `LinkRoutes` (`push/routes.rs`) in the rx lane | the link's: empty for a new link, emptied on any event of the link, a record not a push, a move of the session's rows or of the face's joins; written and read by the link's read alone, lent to its walk, no lock |
| life | the link machine's value | the read's |
| dues | lease, keep-alive, the open's handshake deadline | the read's; the table's due is their least |
| interest | the bits W waits on: readable, and room only while a write was refused for room | the read's, changed at edges |
| zid | the peer's | set once by the handshake |

A group is a row of kind group: its socket, interest, receive and send parts and one due. Its
members are not rows of the table: they are the rows of the group's receive machine
(`MulticastDispatcher`), each holding its own sequence numbers, chains, lease and what is told of
it; the group's step judges their leases and departures and answers the least lease as the group
row's due. Readers walk members through the group face (`members`, `announced_members`,
`first_untold_member`, `take_member_untold`). A member made a row would carry a socket, a
buffer, a ring and a lock it never uses, once for each member.

**One read function.** `read_once(until)`:
1. wait on the table's one registered interest set (W: the readable rows, a row's room only while
   a write of it was refused for room), bounded by the earliest due of the table;
2. for each ready row: a listener accepts into a new row in `Handshaking`; a link reads into its
   buffer, the transport step decodes and dispatches (a call to the existing dispatch, not an
   inline), and the life takes what the link brought (`life.step(input)`) and its effect is done
   on the row there, with no record carried to a second body;
3. each row whose due came, turned by its own step: its lease, its keep-alive, its open's
   handshake deadline, its dial owed; the session's row holds the periodic jobs. No walk of
   every row: the table's earliest due bounds the wait of step 1, and only the rows it names
   are turned.

The life is the SCE link machine; with the switches that hold what the reference lacks off by
default it is `Handshaking -> Up -> Closed` plus the reopen the reference makes. Its effects are
calls on the row, not duties of an outbox.

**One open, one close.** `open(config)` lays the session out as one region of one computed
layout, then opens a row for each endpoint and runs `read_once` until the first face is up or
the open's deadline passes (the non-blocking handshake as states of the life, driven by the read).
`close()` walks the table once: each row sends its close and lets its link go; the region goes
back whole.

**The two drivers.** The threads driver runs `read_once` in the read task and the dues in it too
(one task where the reference has a read and a lease task); the cooperative driver calls
`read_once` from the program's spin. One implementation; the drivers differ by who calls it.

## 4. What folds into what

| today | becomes |
|---|---|
| `pump`, `pump_wait`, `pass_on_kept`, `turn_rows`, `walk_rows`, `end_pass`, `KeptWaits`, `PumpRows` and `LentOnceRows` holds | `read_once` steps 1 and 2 |
| `link_wait`, `idle_wait`, `put_wait`, `dues` | `read_once` step 1 (W) |
| `row_turn` | stays: the face row's one step, the client's (a table of one row) and the peer's |
| `kept_turn`, `walk`, `step_look`, `begin_look` | `read_once` step 2, one row (`row_turn`) |
| `Session::look`, `carry_look`, `after_look`, `LinkTurn`, the duty outbox, `SessionState::look` and `DirectIo` | `life.step` and its effect on the row |
| `session_turn`, `serve_session`, `accept_links`, `take_link`, `accept_at`, `listen_again` | a listener row's turn, and step 3 |
| `TransportTimers::read_due`, `walk_dues`, `left_dues`, `next_due_ms`, `run_due_tickers`, `take_next_due` | each row's due, turned by the row's step (step 3) |
| the session core's `FaceTable<FacePlace>`, the engine's `DirectRows` (`PumpRows<FaceSlots<DirectFace>>`, `FaceSite`), the registry's `FaceTable<FaceRec>`, `LinkSupervisor`'s face methods, `face_link_at` | `FaceTable<Row>` |
| `place_link_session`, `push_face`, `faces_full`, `remove_face`, `drain_closes`, `end_links`, `dial_besides`, `open_ports`, `port_refused`, `listen_row` | `FaceTable`'s add and remove, and `open_row(endpoint, role)` |
| `assemble`, `lend_session`, `engine_of`, `open_links` | `open` |
| `Session::close`, `let_go_state`, `CoreGuard` drops | `close` |

Each family's new bodies are held at or under the reference's family: read-turn 3.6K, peers
7.7K, open-close 3.65K, lease 1.8K, tasks 1.3K.

## 5. What it costs and what it must keep

- The reader never waits (owed.rs, room_wait.rs): kept by construction, since the read takes no
  lock a send holds except a row's membership; a send waits only on its row's send part, as the
  reference's `mutex_tx`. The Windows posted-completion layer is a driver of W.
- What the reference lacks stays behind one policy, off in the zenoh-pico preset, which then
  builds none of it; switched on it is a state of the life and a field of the row, not a
  structure of its own. What the reference does is parity and stays in that preset too: its body
  is brought to the reference's size by structure, not switched off.
- Concurrent reads (`concurrent-reads`, off in the api) lead and follow over the same table; it
  is not in the reading above and is laid out after the one-reader form lands.

### 5.1 The duties of a look, against the reference

Each duty the read's look carries in the zenoh-pico preset (`pico-default`, whose engine builds
`listen`, `liveliness`, `query`, `lookup-walk` and `threads`), the reference's source for the
same case, and the verdict. The reference is `vendor/zenoh-pico` at its pin.

| duty | wz body | the reference | verdict |
|---|---|---|---|
| a lost link's tokens retracted to the local liveliness subscribers | `hand_lost_tokens` | client: every remote token retracted as the transport fails (`src/transport/unicast/lease.c:78`, `_z_liveliness_subscription_undeclare_all`); peer: a dropped peer's tokens are not retracted, its drop reaching only the write filters (`src/transport/unicast/read.c:358`, `src/net/filtering.c:217`) | client: parity, stays. Peer, a link of several: policy, after a test that holds what the reference leaves |
| the gets asked over a lost link ended at once | `lose_face_link` marking them, `end_gets` | a get ends at its deadline (`src/session/query.c:57`) or as the session is cleared (`src/session/utils.c:203`, its dropper called at `src/session/query.c:31`); a dropped peer ends none | policy, after a test that a get over a lost link still ends at its deadline |
| the write filters of a lost peer dropped (matching) | the matching read after the loss | `src/net/filtering.c:217` | parity, stays |
| the declarations sent to a peer that comes up | `replay_face`'s first turn | `src/transport/unicast/accept.c:149`, `src/transport/manager.c:245` | parity, stays |
| the replay paced over turns | `replay_face` past its first turn, `replays_under_way` | all in one call (`src/session/interest.c:194`) | policy |
| a second link to a node judged, crossing links settled | `LinkSupervisor::read_node` | each link a peer of its own, pushed with no look at its zid (`src/transport/peer.c:200`): none judged | policy |
| the dial role standing by for a node another face holds, and dialling it again | `stood_by`, the life's stand-by | a dialled peer is marked done once added and not dialled again (`src/transport/manager.c:320`) | policy |
| the node of the dial looked up by a scout | `lookup_turn` | scouted in the open (`src/net/session.c:72`, in `_z_open` at `src/net/session.c:510`) | parity, stays; where it runs (the open) is the open's step |

A policy row is switched off in the zenoh-pico preset only once a test holds what the reference
does in the same case, so a case it leaves (a stale token, a get that waits for its deadline) is a
behaviour the preset states, not a loss nobody saw.

## 6. Steps and tests

| step | what lands | held by |
|---|---|---|
| S1 | `FaceTable<Row>` as the one face structure; the other four read through it | the listen, multilink and connectivity tests |
| S2 | W: the one interest set, edges only | the §7 window stop and the 64KB buffer reproduction, the reader-never-waits tests |
| S3 | `read_once` with the life's effects on the row; `look`/`carry_look`/`session_turn` deleted | the listen, kept and close tests; the reference's API tests |
| S4 | `open` and `close` as one each | the open and close tests; the reference's open tests |
| S5 | the dues as each row's own, turned by its step; no walk of every row | the lease and keep-alive tests |

Each step deletes the bodies it replaces in its own commit and is read against the table of
section 1. S3 lands first, as one step with the old bodies deleted (section 7): the bytes are
there. S1's fold of the two tables' storage follows it; alone it moves about half a kilobyte.

## 7. S3: the look carries its effects where it stands

The first step to land. It deletes the split of a look into a decision under the session's lock,
a record of it (`LinkTurn`, `SessionServed`, the duty outbox) and a second body that carries the
record out, and the session's own entry apart from the faces' turns (`session_turn`).

### 7.1 What a look does today

A look (`Session::look`) holds, in the order of the locks, the face's read slot, where a placing
is owed the face's send place (`places_first`, taken only on the look after the one that found
the placing owed), then the session's lock. Under the lock it reads what the read's step left
(`end_closed_facts`), makes the life's input (`look_input`), runs the life
(`SessionState::look`, which tells the link machine the input and carries each effect it names
through `DirectIo`), reads the face's place again (`Placed`) and writes `LinkTurn`. With the
lock let go, `carry_look` hands out what the look decided.

| effect the life names | carried by today | needs |
|---|---|---|
| give up a dial at its deadline | `DirectIo::give_up_dial` under the lock | the session's lock |
| end a handshake, its refusal kept | `DirectIo::end_handshake` | the session's lock, the link's slot |
| lose an established link | `lose_face_link`: the face's declarations dropped, tokens marked to retract, gets marked ended | the session's lock; the callbacks after it |
| let a link go | `LetGoIo::let_go`, `DirectFace::drop_link` | the read slot and the send place |
| bring a link up | `standing::bring_up`, `FaceUp::brought_up` | the session's lock; the replay's first turn after it |
| take a face out | `DirectIo::take_out`, `remove_face` | the session's lock, the send place |
| tell a departure | `DirectIo::departure` (`face-departures`) | the session's lock; the callback after it |
| begin a handshake | `begin_handshake`, `place_link_session` | the send place, else the placing is owed to the next look |
| dial | `DirectIo::dial` | the session's lock |
| retract a lost link's tokens | `hand_lost_tokens` in `carry_look` | nothing held: callbacks |
| end the gets of a lost link or past their deadline | `end_gets` in `carry_look` | nothing held: callbacks |
| tell a matching listener | `tell_matching` | nothing held: callbacks |
| tell the faces' watchers | `tell_faces` | nothing held: callbacks |
| the replay's turn of a link brought up | `replay_face` in `carry_look` | the send place, not the session's lock |

The session's own entry (`session_turn`, `serve_session`, `SessionServed`) carries the same
kinds once a pass is done: periodic jobs, accepts on the ports, the dials owed besides the dial
role, tokens, gets and matching.

### 7.2 What it becomes

One look of a row, called by the read wherever the row's life moves (an input other than a tick,
or its time came):

1. the read holds the row's read slot (it does already);
2. it takes the session's lock. It takes the row's send place first, before that lock, only
   where the row says a placing is owed (`places_first`): the one effect that puts parts in the
   place (beginning a handshake) is made under a hold of it, never left as a change
   (`FaceSite::hold_for_placing`). Every other change of the place (a close, a let go, a take
   out) is left by the place's own word and waits for nothing (`FaceSite::close_or_next`,
   `FaceSite::empty_or_next`): a holder of the place carries it as it lets go. Under the
   session's lock the place is only tried, as the order of the locks asks: a sender of the
   send-lock form decides under the session's lock while it holds the transmit lock. So a placing
   the try finds held is owed to the row, one bit the same look body reads at the row's next
   look, and no second body;
3. under the lock, the life's step and each effect it names are carried at once on the row: give up,
   end a handshake, lose, let go, bring up, take out, begin a handshake, dial;
4. what must run with nothing held, because it calls the program, is carried once the look lets
   the lock go and before the row's step hands out what it reads after the change: a token the
   loss retracts goes before what a link brings after the loss, and the faces are told before the
   face's step hands out its records. So the carrying stays one for each look, not one for the
   pass (section 8.2).

`Placed` and `after_look` go, and the placing's owed bit stays; `SessionState::look` keeps the
machine loop with its I/O as calls on the row under the locks the look holds. `serve_session` and
`session_turn` go with the session's own entry (section 8).

### 7.3 What it keeps

- A read takes nothing a send holds while it reads a link; only a look that owes a placing takes
  the send place. The Windows posted-completion layer and the reader-never-waits tests hold that.
- A look waits for no sender's room. A loss and a let go leave their change beside the place, and
  the loss ends the link's stream through the read's own half, which the look holds: a sender that
  waits in place for its room (`wz_in_place`, `StreamFlow::room_for`) wakes, finds the link
  ended and answers the loss, not its deadline. A placing waits only for a holder of its own
  place, whose link has gone, so whose hold is short, or, where one transmit lock serves every
  face (`wz_send_lock`), for the read's own send behind that lock, which section 7 of
  `reader-stops-for-room.md` makes the contract of that build.
- No callback runs under the session's lock or a send place.
- The order of what the program is told is the order the outbox names: tokens of a lost link
  before what a link brings after the loss, gets ended before a face is told gone.

### 7.4 Tests

The tests that hold the behaviour stay as they are: the listen, kept, close, replay and connectivity
tests and the reference's API tests. Added with the step: a sender that waits in place for the room
of a full socket while its link is lost by the read's look: the look ends without waiting for the
sender's deadline, and the sender answers the loss; a pass's callbacks are handed after its last
row's look, in the outbox's order.

## 8. Every duty a row kind's own step

### 8.1 The map

Bytes of the API library of the reference's preset, read from the frames of its build (each
function with what is inlined into it, the union of its ranges), the five families together 67,516
against the reference's 18,068:

| Duty today | Bytes | Where it goes | Reference, same duty |
|---|---:|---|---:|
| The read's turn: `Session::look` 7,987, `SessionState::look` 4,887, `pump` 4,209, `link_wait` 2,820, `row_turn`, the walk and the pass's end ~3,000, `tell_faces` 3,940 | ~26,800 | one step for each row kind (8.2) | read task 1,460, handling ~3,600 |
| The session's own entry: `session_turn` 5,105, of it accepting 2,213 | 5,105 | the listener's row, the session's row (8.4 A) | accept task 810, accept 329 |
| Periodic jobs: `take_next_due`, `rearm`, `jobs_due_at` 769 of `run_due_tickers` 1,452 | 1,452 | each row's due (8.4 B) | keep alive and lease tasks 885 |
| A group's turn in the look: `group_first`, `group_locked`, `group_input`, `group_after`, `group_last`, `leave_group_row` | 3,714 | the group row's step (8.4 C) | multicast lease 561, open peer 438 |
| A link's session up and down: `place_link_session` 2,785, `bring_up` 1,034, `lose_face_link` 647, `end_closed_facts`, `owe_placing` | 4,815 | one body of the link's life (8.4 D) | peer add 967, handshake open 873 |

### 8.2 The structure

One table of rows, each of a kind: a face, a group, a listener, the session's own. Each kind has one
step, and the read's pass is: wait on the table's inputs until its earliest due; step each row its
wait found ready or whose due came, in the order of the table. A row's step reads what its input
holds and hands it out, looks at its life where its life's time came or what it read moved the
life, and writes its next due and the input it waits on. A look carries what calls the program
before the step hands out what it reads after the change (section 7.2, item 4), so the order the
callbacks are made in is the step's, and no outbox outlives a look.

### 8.3 Each pass of the read today

- The quiet pass, a face stepped with no look at its life: the reference's read task reads its
  peers with no look at their leases, which its lease task reads. It is the step of 8.2 and stays,
  in every form: a form that looks at every face in each pass today looks at a row's life only at
  its due or where its step moved it.
- The kept set, a wait kept across steady passes and waited on with nothing of the session held:
  it stays in every form. The reference gathers its wait over its list of peers with no lock held
  and then takes the peer's lock and the session's, two takes a message; a pass that gathered
  under the session's lock would take it a third time, which the test of one round trip's cost
  holds at two. What goes is gathering the wait under the session's lock when the kept set is
  stale: each row writes its entry of a standing wait set as its input changes, as a reactor's
  registered interest, and the read waits on that set with nothing held. A row's room entry is
  changed by a sender, so the set's contract with the send path is designed first (section 9).
- The reads that lead and follow each other: the reference has one read task a session, and the
  reference's preset builds none already (`concurrent-reads` off).
- The session's own entry, its accepts, its ports, its wake and its ledger's and timers' dues: the
  reference accepts in a task and reads its leases in another, so the duty stays, as the
  listener's row and the session's row of the table (8.4 A, B).

### 8.4 Steps, the largest first, each removing the path it replaces

0. The standing wait set of 8.3 (section 9): the bodies that go are the gathering under the lock
   (`link_wait`, `LinkSupervisor::idle_wait`), the kept set's checks (`pass_on_kept`, the
   kept set's settle, keep and whole) and the two ways of `pump_wait`. Designed before it is
   made, as the send path writes the set too.
1. The read's turn is the row's step of 8.2: one look a row (`look`) at its due or where its step
   moved its life, in every form; `first` and the whole turn's unconditional look go.
2. C: the group's turn leaves the look for the group row's own turn (`group_turn`), its look a
   body of its own (`group_life`); the look and the row's step hold no group branch.
3. A: accepting is the listener row's step; `session_turn`'s accepting and the dials beside it go.
4. D: a link's session up and down is one body of the link's life, writing the two tables once.
5. B: periodic jobs are each row's due; the session's timer list goes.

Each step is judged by the four images not growing and the five families' sum, and keeps the tests
of section 7.4.

## 9. The standing wait set

The read waits on one set that stands for the life of the session, as zenoh-pico's read task waits
on its peers' sockets (`_z_unicast_wait_peer_event`): an entry a row, read off the row by the wait
with nothing of the session held. Nothing is gathered under the session's lock before a wait, and nothing found is told to every face after it:
the wait hands back the rows it found ready, and the read turns those rows and the rows whose due
came, and no other.

### 9.1 What stands in the set

- A face's row: its link's input, and its room while the link owes a write or a sender waits for
  room on it (`WireLook::OwesWrite`, `WaitsForRoom`, `StoppedForRoom`); nothing while its link
  holds input already (the row is then ready without a wait) or waits for a buffer. Read off the
  row just before the wait (9.2): the handles its slot holds, the interest its facts tell.
- A dial's answer, where the stack names one (`PendingDial::answer_wait`): the face's row, as the
  dial starts and ends.
- A port, while the session takes connections off it: the listener's row, at its step.
- A group's input: the group's row (`group_turn`), at its step.
- The session's wake: a fixed entry, the session's row.

The set is a table indexed by row, the length of the face table plus the ports and the wake,
reserved at the open as the wait room is today; the wait hands the stack the entries that name a
wait, in row order, and the stack marks those it found ready.

### 9.2 The contract with the send path

A sender never writes the set and takes no lock for it, and the set keeps no word of its own for
a sender's debt: what a face's entry waits for is read off the face's row just before the wait,
its input and its room as the row's slot holds them (`try_slot`: a row another holder steps is
passed over, as a lent row is), and whether it waits for input, for room or for nothing off the
row's facts (`SiteFacts::read`, `SiteFacts::owes_write`), which a send already tells with no
lock as it leaves a write owed or drains one. The send path keeps `TxRegion` whole, `try_hold`
non-waiting and its two lock layers, and adds nothing.

### 9.3 The pass

1. Wait on the set's entries for at most the earliest due of the rows and the session.
2. For each entry found ready, in row order, turn its row by its kind's own step (`row_turn`,
   `group_turn`, the listener's, the session's), then each row whose due came.
3. A step writes nothing for the wait: what it changed is in the row's slot and facts.

### 9.4 What goes

- The gathering: `Session::link_wait`, `LinkSupervisor::idle_wait`, `LinkSupervisor::seen`,
  `Session::tell_found`, `WaitRoom::put_back` and the buffer's round trip.
- The kept set whole: `KeptWaits`, `Session::pass_on_kept`, `kept_face`, `kept_turn`, the two
  ways of `Session::turn_rows`, `QuietPass`, `ReadyRun`.
- The walk of every row: `Session::walk_rows` turns the ready and the due rows only; the
  `told`, `back` and `kept_found` of `Session::end_pass` and `session_turn` go with it.
- `Session::pump_wait`'s two ways become one.

### 9.5 Steps, each one that deletes

1. The faces' entries read off their rows, the wait reading them; the gathering under the
   session's lock deleted in the same step.
2. The kept set deleted: the standing set is what it kept.
3. The walk of every row replaced by the ready and due rows.

## 10. The peer case's read step

`docs/size/steps/peer-as-pico.md` names this section's work PF-1, its body B2 `read_pass`. The two
documents count the same bodies at the same steps:

| step | lands | deletes, whole |
|---|---|---|
| 1 | the look folded: one body a row, its effects carried where it stands (section 7) | `DirectFace::begin_look` and `step_look` (one `lookup_turn`), `carry_look`, `LinkTurn`, `Placed`, `after_look` |
| 0 | the faces' entries read off their rows before the wait (section 9) | the gathering under the session's lock: `Session::link_wait`'s walk of the faces in `LinkSupervisor::idle_wait`, `Session::tell_found`'s face part |
| 2 | the standing set as what the kept set kept | `KeptWaits`, `Session::pass_on_kept`, `kept_face`, `kept_turn`, `QuietPass`, `ReadyRun`, `turn_rows`' second way |
| 3 | the ready and the due rows turned, no other | `Session::walk_rows`' walk of every row, the `told`, `back` and `kept_found` of `end_pass` and `session_turn` |
| P | each policy row of 5.1, one step each, its test first | the duty's body, off in the zenoh-pico preset |

The steps land in the order of the table, step 1 first. The folds of steps 1 to 3 move a few
hundred bytes each; the bytes of PF-1's estimate are mostly the policy steps', the duties the
reference does not carry (5.1).

PF-1 is the sum of the steps; each lands alone, the bodies it replaces deleted in it, and is judged
by the four images not growing.

- `row_turn` stays: it is the face row's one step, the client's (a table of one row) and the
  peer's, and the read for each ready row calls it.
- The room entry of a link that owes a write stays (9.1, 9.2), read off the facts a send tells:
  one mechanism serves every preset.
- `session_turn`'s accepting is the listener row's step (8.4, step A), counted in PF-4
  (`accept_one`), not here.
- The lease and the keep-alive are each row's due, turned by the row's step in the same read
  (8.4, step B): no walk of every row stands beside the read, and PF-8's bodies fold into it.
- A group's row is a kind of its own under `group`, which the peer case does not build.
