# Receive and delivery: one reader, one dispatch, direct delivery

Status: in progress, 2026-12-21.

Design D1, read on `2ba62534de` and ruled go on 2026-12-02; built one step at a time, each step's
readings in section 8.1. Sections 1 to 7 are the design as it was written before any code; what is
built and what is left is section 8.9. It answers the owner's standing order of 2026-12-02 (design the most long-term correct,
textbook structure ignoring cost, then build it) for the receive and delivery path, the largest
single gap of the whole-image breakdown
(`claudedocs/size-whole-image-breakdown-2026-12-02.md`, cited below as "the breakdown"). It amends
`docs/c-abi-architecture.md` section 8 (section 9 below says where and why).

The yardstick is the owner's of 2026-12-02: loaded bytes (the ALLOC sections of the stripped file)
against zenoh-pico's best build (public API exported, LTO, gc-sections), per area, on
`pico-client-coop-nostd` and `pico-api-coop-nostd`. The breakdown's figures are the size ledger's
function bytes (the old ruler); they locate the work, and the acceptance criteria of section 7 are
read on the new ruler at the base commit before any code.

## 1. The problem, measured

**Bytes.** The breakdown groups the bodies that do each job and sets them against zenoh-pico's
bodies for the same job (its section 4). Receive and delivery is the widest gap:

| job | wz bodies (api) | wz B | client B | zenoh-pico bodies | pico B | ratio |
|---|---|---:|---:|---|---:|---:|
| receive and delivery | `pump` 13,339; `deliver::{closure#0}` 7,618; `drive_link` 6,207; `pump_turn` 5,328; `look` 5,237; `hand_lent_push_held` 4,205; `link_wait` 3,359; `drain_query_replies` 3,244; `dispatch_record_but_samples` 3,006; `drain_declare_replies` 3,000; `read_control_in_place` 2,874; `DirectSink::hand_response/request/declare` 2,476/2,205/1,872; the rest | 97,607 | 27,324 | `_zp_unicast_read_task_fn` 1,300; `_z_handle_network_message` 746; `_z_handle_request` 471; `_z_trigger_subscriptions_impl` 812+577; `_z_trigger_queryables` 881+516; `_z_unicast_handle_fragment_inner` 825 | 12,700 | 7.7 |

By area (the breakdown's section 3): sessions (4b) +34,175 (42,318 against 8,143), driver tasks and
executor (4a) +12,339 (19,298 against 6,959), transport in-place receive and reassembly (4b) +2,877
(7,422 against 4,545). Of the inlined helper copies (68.5 KB gross), the receive's own
(`wz_host_sync::unlock` in 72 bodies, `slot_map::find` in 44, `face_table::next` in 31) are a large
share. 28 frames of 1 KiB or more are in the api image; the two largest (4,096 B) are
`Core::join_group` and `drain_declare_replies`.

**Instructions.** M0 (`0e84586930`, read on the window harness that `pico-compare subprofile`
now runs: callgrind over the subscriber's connected window, net of the idle run) puts the receive of
a small message at or under zenoh-pico's on both transports: 8 B over TCP 3,930.5 against 4,035.4
(0.97), over multicast 3,416.1 against 3,526.9 (0.97). It loses on the fragmented message: 4,000 B
over TCP 8,053.5 against 7,604.1 (1.06). (A get, op 1.12 and peer 1.03, is the query design's and
is not read here.) wz wins at 8 B on its records (no allocation, no copy of the sample), not on its
driving. The driving's own rows of the callgrind files, each function's exclusive count with what
is inlined in it (`pump`, `pump_turn` with the receive's front inlined in it, `row_turn`,
`face_pass`, `look`, `link_wait`, `IdleWait::wait`, `left_due_ms`,
`TransportTimers::next_due_ms`, `faces_due_us`, `face_table::next_held`, `live`, `claim`,
`now_us`, `deliver`, `poll`, the clock), are 1,454 a message at 8 B over TCP against
zenoh-pico's 794 (its read task, `_z_socket_wait_readable`, `select`, the peers' mutex, the
executor's spin, the wait iterator), and 3,225 at 4,000 B against 1,476: every pass between two
fragments of a message turns the face whole, since a staged chain makes the face's look due
(`CoopEngine::look_due`, `NotQuiet::ChainStaged`), so the pass takes the session's lock, reads
the clock and the dues, gathers its wait anew and walks the face table again (`look` 369,
`link_wait` 358, `next_held` 590, `left_due_ms` 154). Over multicast the group's driving rows
(`group_turn`, `step_group`, `left_due_ms`, the clock) are 407 against zenoh-pico's 434.
Section 8.13 of `docs/c-abi-architecture.md` (2026-11-26, by function, before the window harness:
5,687 against 2,723) is kept only as where the driving was then. The lanes since (section 8.14,
`docs/c-abi-migration/one-drive.md` sections 16 to 23, U1 S1) folded the quiet run into one turn
and kept the wait set; they kept the structure that pays the driving: every face has a read slot
any thread may try, the face's life is looked at from the read, each record crossed four
kind-matches before it reached its rows (D1.2 made it one), and the calls a record owes are queued
in five lists drained by five passes.

**Why the structure costs this.** Section 8 of `docs/c-abi-architecture.md` chose, for every
build, that any thread may read any face at any time (a read slot per face, tried; a read from
another thread waits behind it), and that the faces are read in parallel. Those are guarantees zenoh-pico does not give. (An
undeclare that waits for its row's calls in flight is zenoh-pico's own contract, section 2; its
cost is the form wz pays it in, section 5.) Each is paid on every
message whether or not the program uses it: a try and a release of a slot per face per pass, a look
at each face's life under the session's lock to learn whether the slot may be stepped, words that
let another reader see what this one saw, and the latch protocol on every pinned row, which pays
zenoh-pico's undeclare contract in a dearer form than its sync group. The contract
ruling of 2026-12-02 (a preset's contract is exactly the contract of what it replaces; a stronger
guarantee is a switch, OFF in the pico preset) makes the pico preset's read the reader zenoh-pico
has, and the stronger guarantees switches that cost only where a wz profile states them.

## 2. The same work in zenoh-pico

One transport per session, one read task per transport
(`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(void *ztu_arg, _z_executor_t *executor) {`):

1. **Demultiplex.** One `select` over the peers' sockets, the ready peers marked
   (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`).
2. **Read.** For each ready peer, under the peers' mutex, one receive into the transport's buffer;
   a partial batch kept in the peer's own flow buffer
   (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `peer->flow_buff = _z_zbuf_make(peer->flow_curr_size);`).
3. **Decode and dispatch, run to completion.** Each transport message decoded and switched on its
   id (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `switch (_Z_MID(t_msg->_header)) {`); a
   frame's network messages handed to the session's one switch
   (`vendor/zenoh-pico/src/session/rx.c` @ `switch (msg->_tag) {`), one call per kind.
4. **Deliver.** Each trigger takes the session's mutex for its lookup alone, takes the matching
   subscriptions as one reference-counted vector, lets the mutex go and calls each callback
   (`vendor/zenoh-pico/src/session/subscription.c` @ `static z_result_t _z_subscription_get_infos(` and
   `sub_info->_callback(&sample, sub_info->_arg);`). An undeclare drops the row's reference; a
   callback running on the read task keeps it alive until it returns, and the undeclare then waits until no notifier of the row is alive
   (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t wait_ret = _z_sync_group_check(&sub->_callback_drop_sync_group)`;
   `src/collections/sync_group.c` @ `while (!state->is_closed && !__unsafe_z_sync_group_has_no_alive_notifiers(sync_group)) {`),
   and the last reference's clear drops the notifier after the dropper
   (`src/session/subscription.c` @ `_z_sync_group_notifier_drop(&sub->_subscriber_callback_drop_notifier);`),
   so the undeclare returns after the calls in flight and the drop of the callback.
5. **Liveness.** The read marks the peer heard (`peer->common._received = true;`); the lease task,
   a task of its own, checks and clears the mark once a lease period
   (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `if (curr_peer->common._received) {`). No clock
   is read and no life is looked at for a message.

## 3. The textbook structure and its sources

Each part of the structure is a named, published pattern; the reason it applies is stated with it.

1. **Reactor: synchronous event demultiplexing and dispatch** (Schmidt, Stal, Rohnert, Buschmann,
   *Pattern-Oriented Software Architecture, Vol. 2: Patterns for Concurrent and Networked Objects*,
   2000, "Reactor"; Stevens, *Unix Network Programming* vol. 1, chapter 6, I/O multiplexing). One
   demultiplexer (the session's wait set) waits on every handle the session reads (faces, port,
   wake); on readiness it dispatches the handle's event to its handler, run to completion. This is
   zenoh-pico's read task and it is the portable form: `poll`, `select`, `WSAPoll`, lwIP's
   `select` and Zephyr's `zsock_poll` are all synchronous demultiplexers.
2. **Leader/Followers for reads from several threads** (POSA2, "Leader/Followers"; Schmidt, O'Ryan,
   Kircher, Pyarali, Buschmann, "Leader/Followers", PLoP 2000). Where a profile lets any thread read,
   the threads share the one demultiplexer: one leader waits, takes one ready handle, promotes a
   follower to lead, and processes its event; no event is handed between threads (no queue), and
   faces are processed in parallel. wz's "the read task leads, a second read waits behind it"
   (`one-drive.md` section 23) is this pattern's first half; D1 makes it the switch's whole body and
   leaves the pico preset the plain reactor.
3. **Ownership by the one writer** (data-oriented design: Acton, "Data-Oriented Design and C++",
   CppCon 2014; Fabian, *Data-Oriented Design*, 2018; Rust's aliasing-xor-mutability). A face's
   receive state (stream framing, receive sequence numbers, reassembly chains, the heard mark) is
   written by its reader alone, so it lives in the reader's own columns and takes no lock. The face
   row keeps what other threads write (the send half, under the send place) and what the session
   writes (the life, under the session's lock): each column has one writer, so no column needs a
   lock it does not have.
4. **One dispatch per message kind, specialised at compile time** (the interpreter and its partial
   evaluation: Futamura, "Partial Evaluation of Computation Process", 1971; Jones, Gomard, Sestoft,
   *Partial Evaluation and Automatic Program Generation*, 1993). The generated codec is the decoder
   specialised to the protocol (SCE); the dispatch is an exhaustive `match` on the decoded kind,
   which the compiler lowers to one jump table, each arm a direct call of the table that owns the
   fact. No kind is matched twice and no trait object stands between the decode and the table: one
   engine per build (P5) makes a dynamic dispatch layer pure cost.
5. **No call-out while holding the monitor; two-phase delivery** (Lampson and Redell, "Experience
   with Processes and Monitors in Mesa", CACM 1980, the nested-monitor and call-out hazards; Hoare,
   "Monitors", CACM 1974). Under the session's lock a handler resolves the key and pins the rows it
   reaches (phase one); it lets the lock go and calls them (phase two). The pins keep each row and
   its callback alive across the call, as zenoh-pico's reference-counted vector does. The calls are
   made by the handler that pinned them, on its thread, at once: no queue, no hand-out pass.
6. **Timers own their deadlines; lazy expiration for liveness** (Varghese and Lauck, "Hashed and
   Hierarchical Timing Wheels", SOSP 1987; the keep-alive timers of TCP, RFC 1122 4.2.3.6). The
   lease and the keep-alive are the session's timers (`TransportTimers`): a receipt stores its
   stamp and a send its mark, neither moves a deadline, and the timers' due is held and read again
   only when it comes (lazy expiration). A message gathers no deadline.
7. **Thin generic over a non-generic core** (P5; Stroustrup, *The C++ Programming Language*, 4th ed.,
   section 25.3, "Templates and hierarchies"; the Rust standard library's `Vec`/`RawVec` split). The
   reader's loop, the transport's walk and the dispatch are compiled once for the build's one
   engine; where a second link kind or engine is selected at build time it is one generic instance,
   never a trait object on the receive.

Rejected sources and why are in section 6.

## 4. The structure

```
 demultiplexer (wait set of the session: faces, port, wake)            L0, one per session
   │ ready handle
   ▼
 Reader::run_once
   ├─ port ready      -> accept, Session::look(face, Taken)               under the session lock
   ├─ wake / timer    -> Timers::fire(now): lease, keep-alive, gets, jobs under the session lock
   └─ face ready      -> FaceRx::receive(link) into the reader's buffer   no lock (reader owns it)
                          └─ L2 walk: batch -> frame/fragment -> records (views, P4)
                               └─ Session::on_message(face, view)         one match per kind
                                    ├─ lock; resolve; pin rows; unlock    phase one
                                    └─ call pinned callbacks; unpin       phase two, no lock
```

### 4.1 L0: the reader

- **One reader per session** (the pico preset): the read task with `threads` (zenoh-pico's), the
  program's `zp_read`/`zext_session_step` without. It owns the demultiplexer and every face's
  receive columns; nothing else touches them, so they take no lock. A read call made while the
  read task runs, or from inside a callback, reads nothing and answers at once (zenoh-pico's
  contract: a program that starts the read task does not read).
- **With the switch `concurrent-reads` (section 5)**: Leader/Followers over the same demultiplexer,
  on the one reader's seat (8.4). A thread that reads waits for the seat, a follower; the read in
  the seat leads: it waits on the faces no other read steps, claims each face its pass owes a step
  by a try of that face's read slot, lends the claimed rows and stands up, which lets the next
  follower lead; it steps its claims with the seat free and gives their rows back after. Faces are
  processed in parallel, one thread per face at a time.
- **The wait set is kept** (`one-drive.md` sections 17, 23): rebuilt only by an event that changes a
  handle (a face placed or taken out, a port opened), which the session's lock already serialises.
- **A link of the program's transport is no handle of the set.** A session that holds the program's
  transport waits on the system's waits with the system's wake beside them, which every wake of the
  program's links wakes, after asking those links without waiting (`JoinedWaits`,
  `crates/wz-runtime-coop/src/either_links.rs`). When the reader's seat waits on a readiness set
  (D1.5), the system's side of `JoinedWaits` is that set.

### 4.2 L2: a face's receive in the reader's columns

`FaceRx` (one per face, a column of the reader indexed by the face's row): the stream framing and
the partial batch, the receive sequence numbers and the reassembly chains, and the heard mark. The
walk is today's `face_read::FaceRead::walk` over a lent batch (U1 S1d) without the look: it never
takes the session's lock except through the dispatch, and it never reads the clock. A Close, a
lease loss or a decode error ends the face: the walk returns `Ended` and the reader calls
`Session::look(face, Lost)` once, under the session's lock.

### 4.3 L3: one dispatch per message kind

```rust
impl SessionState {
    /// One record of `face`, a view of the batch the reader lent. One match, each arm one call of the
    /// table that owns the fact; the arms that deliver return the pins they took, which the caller
    /// calls with the lock let go.
    pub fn on_message(&mut self, face: FaceRef<'_>, msg: &MessageView<'_>, pins: &mut Pins) -> OnMessage {
        match msg.kind() {
            Kind::Push(push) => self.subscribers.pin(face, push, pins),
            Kind::Request(req) => self.queryables.pin(face, req, pins),     // the Final owed in the query's hold
            Kind::Response(rsp) => self.gets.admit(face, rsp, pins),
            Kind::ResponseFinal(fin) => self.gets.end_leg(face, fin, pins),
            Kind::Declare(decl) => self.remote.declare(face, decl, pins),    // tokens' news pinned
            Kind::Interest(int) => self.interests.answer(face, int),
            Kind::Oam(_) => OnMessage::Done,
        }
    }
}
```

`Pins` is a bounded array in the reader's frame of (row handle, call kind): what the arm reached,
each row pinned (its call count raised) under the lock. The reader's loop:

```rust
let handed = { let mut s = session.lock(); s.on_message(face, &view, &mut pins) };  // phase one
pins.call_all(&session, &view);                                                   // phase two, no lock
```

`call_all` makes each call from the pinned row's callback with the record's view, then unpins; the
last unpin of a row retired meanwhile drops its callback and lets the undeclare that waits for it
return (section 5, C3). What replaces what today:
`DirectSink`, `RecordsLent`, `Registry::lend_record`, `planes_of_record`, the slot observer's
per-plane dispatch, `hand_lent_push(_held)`, `hand_pinned`, `let_go_of_drained` and the
`RecordHand` trait (whose one implementor this becomes) are the one `on_message` and the one
`call_all`. The drains of replies (`drain_query_replies`, `drain_declare_replies`) are the arms'
own sends, written through the face's send place after phase one, as zenoh-pico's
`_z_handle_request` sends its Final. What an Interest is answered with is D4's; where it is written
is D1.9's (8.5).

**Phase one at most once a batch.** A Push that repeats one its link's read kept
(`one-message-paths.md` R1, R2) takes no phase one of its own: the first Push of a run is read
whole under the lock and kept, and each Push after it that repeats it pins the kept row with no
lock (`Session::begin_repeat`). The read counts itself in as a reader of the count of the rows'
moves, reads the count unmoved, and raises the row's call count, whose rise refuses a retired row
in the same atomic change; each step sequentially consistent (`engine/push/rows_moved.rs`). A row
told gone moves the count and then waits until no reader is counted in, before the tables retire
it and let its slot go: a pin the count let through was counted in before the move, so the
retirement finds its call running and leaves the row to it, and a read that came in after the move
reads the count moved and pins nothing. The wait spins, then pauses between looks, so a reader
taken off its core under a writer of higher priority gets its core back. A read team's build pins
in the list of rows it holds (`published`) instead. A batch whose first Push is read whole takes
the lock once; a batch whose first Push repeats one kept takes it none
(`tests::push_runs::a_frame_of_pushes_takes_the_sessions_lock_for_its_first_alone`).

### 4.4 Calls not made by a record

A face's change (up, down), a get's end at its deadline, a matching verdict and a token's news on a
lost face are produced by the session's look or its timers, under the session's lock. The producer
uses the same two phases: it pins under the lock and calls after it lets the lock go, on its own
thread (the reader's or the timer's). No owed list and no hand-out pass remains:
`hand_out_entered` and its five passes go. The face change's event is read at the call from the
face row's plain fields (U1's `told` mark).

### 4.5 The life, the lease and the keep-alive

The face's life is looked at on events only: the link established or ended by its walk, an accept,
a dial answered, a timer. The lease and the keep-alive stay the session's timers
(`TransportTimers`): the lease judged at the lease after the later of the establishment and the
last receipt, from the stamp a receipt stores, the keep-alive at the end of a tick the line was
silent in, from the sent mark. Their due is held and read again only when it comes, so a message
reads no deadline. The reader's wait is bounded by the session's next due, read lazily as the
timers hold it. The per-face deadlines gathered after each step (`FaceDue`, `faces_due_us`) and the
look from the read go with the per-face read slot, in D1.5.

**Dropped: a lease judged by marks once a check period** (coordinator, 2026-12-02). An earlier
draft judged the lease as zenoh-pico's lease task does, a heard mark cleared once a check period,
lost within (lease, 2 x lease]. It is not part of D1. A mark store costs a message what the stamp
store costs, and the due is already held and read lazily, so it saves nothing per message. And the
expiry at the lease is the contract every driver keeps, the tokio driver's tests among them. A
pico-shaped bound, if a preset ever needs one, is a preset switch with a reading of its own.

### 4.6 The open

The handshake runs on the opening thread as zenoh-pico's `_z_unicast_handshake_open` runs it: send
the InitSyn, receive the InitAck, send the OpenSyn, receive the OpenAck, each receive bounded by the
open's timeout, through the face's own `FaceRx` and send place; the face is then handed to the
reader established. The open's turns of the reader (`Pumping::Open`, `open_turn` folded into
`pump`) go. An accepted face's handshake runs on the reader, the face's events dispatched to the
transport's establishment machine (SCE) until it is established, as today.

### 4.7 A group

A group is a face of the reader whose `FaceRx` demultiplexes by the datagram's source to a member
row (receive order, lease mark). Whether a group stands beside unicast faces, and whether its
declarations are scoped per member, are the multicast design's switches (the breakdown's S2), not
this one's; the reader reads whichever faces the session has.

The seam with the multicast design is one trait, written once, settled with that design's owner
on 2026-12-02. The multicast design owns the group transport (its sockets, its member rows, its
join and lease, its sends); this design owns the reader and the face trait a face plugs into. A
group session is one L3 face row, so a group is one `FaceRx`:

```rust
pub trait FaceRx {
    /// What the reader's wait set watches for this face: one socket or stack token. A group's
    /// receive is its one receive socket; its send socket is never waited on.
    fn handle(&self) -> WaitHandle;
    /// Read what is ready and walk it, each record handed to `hand` (the one dispatch), with no
    /// lock taken and no clock read; `marks.heard` set when anything arrived. A group's members
    /// arrive and leave through `hand.event`, and each record's view names the member's peer row.
    fn receive<H: RecordHand>(&mut self, marks: &mut RxMarks, hand: &mut H) -> Received;
    /// The face's timers' tick (4.5): a link's transport timers judged at their due (the lease
    /// from its stamps, the keep-alive from its sent mark); a group's member rows judged at its
    /// own period. A member lost goes through `hand.event`.
    fn lease_tick<H: RecordHand>(&mut self, hand: &mut H) -> LeaseTick;
}

pub enum Received { Walked, Idle, Ended(EndCause) }
pub enum LeaseTick { Alive { next_ms: u32 }, Lost }
```

- **The tick's time is the face's.** `LeaseTick::Alive` carries when the face is next judged: a
  link's next transport timers' due, read lazily, a group's own period, which follows the leases
  its members' Joins state. The reader schedules the face's next tick from it.
- **A group's end is no session's end.** `Received::Ended` of a group's face has the session
  rejoin at its own due (the multicast design's two-phase join); a link's ends the face.
- **The view names the member.** A record of a group carries its member's peer row (index and
  generation) beside the face, which the per-member declaration scope keys on (keyexpr aliases,
  remote declaration rows; zenoh-pico's `_remote_resources`). Reliability and channel ride in the
  frame header as today.
- **Order.** Within one `receive`, a member's arrival event comes before its first record, and its
  last records before its loss event. The two-phase dispatch keeps events and records in that
  order: an event is dispatched where it falls among the records, never batched after them.
- **No send in the trait.** A group's Join and a link's keep-alive are the face's one send due on
  the send side; the replies a record owes go through the face's send place. The reader holds no
  send place (C7).
- **Static, not `dyn`.** The reader is generic over its faces, or matches an enum of them once a
  wake, never a `dyn FaceRx`. In the pico preset a session's carrier is its links or one group, so
  a group session's reader holds one handle and the wake, and the links' walk is not instantiated
  on its read path, though both carriers' code is in the image, as in zenoh-pico.
- **No lock in `receive` or `lease_tick`.** A group's step no longer holds the session across
  its records, so the group's special hold (`GroupHold`, `DirectSink::hand_push_held`) goes in
  D1.5.

## 5. Contracts it changes, and the switch that keeps the stronger one

| # | contract | zenoh-pico | wz today | pico preset after D1 | switch (ON in wz profiles) |
|---|---|---|---|---|---|
| C1 | reads from several threads at once (a program's read beside the read task, or several program threads) | one reader: the read task, or the program's `zp_read` | any thread reads any face; a face held is waited behind | one reader; a read while another reads (the task, or a callback's thread) reads nothing and answers at once | `concurrent-reads`: Leader/Followers (4.1) |
| C2 | faces processed in parallel | one read task, peers in turn | each face's slot taken by whichever thread finds it free | the reader processes ready faces in turn | `concurrent-reads` (the followers) |
| C3 | an undeclare returns after its row's calls in flight have returned and its callback has been dropped (P11) | the same: the undeclare waits on the row's sync group until no notifier is alive (section 2) | the latch: undeclare waits (not for its own thread's call) | kept in every build, not a switch (coordinator's ruling, 2026-12-02): it is zenoh-pico's contract. D1.6 makes the one path as cheap as pico's: a count of calls in flight on the row, raised by the pin and lowered by the unpin, the last unpin of a retired row dropping its callback and waking the waiter | none |
| C3a | an undeclare from the row's own callback (or from a callback a local put reached while the row's call is lower on the same stack) | a deadlock with the read task (the call's reference keeps the notifier alive), an error in the single-threaded build | it does not wait for its own thread's call | kept in every build (a deadlock is a defect, not a contract a preset reproduces; `contract-switches.md` C68); what is chosen at build time is how the own call is detected: the threads form may keep the per-thread registry, the one-thread and cooperative forms read the session's delivering mark (one byte), never a table | none: the detection's form is cut by `threads`, its size an acceptance row of D1.6 |
| C4 | lease expiry bound | lost within (lease, 2 x lease] of the last receipt | lost at lease after the last receipt (the session's timers) | unchanged: D1 does not move it (4.5) | none in D1 |
| C5 | a callback's read reads nothing; a record is handed before the next is read; a callback finds the session free and sees what the records before its own did | same | same | kept | none |
| C6 | a face's records are handed in arrival order; a face change is told before the records of the face that follow it | same | same | kept | none |
| C7 | a send never waits for a read (a callback that sends on its own face) | the transmit lock is not the read's | the send place is not the read slot | kept: the reader holds no send place | none |

**C1 and C2 as built** (read 2026-12-14 on `a2f0e97d60`). The readers of a read team are shards:
one pool of owners for the process, as wide as its CPUs or as configured, each owner waiting on a
readiness set of its own and stepping the faces it was given, a face going to the owner that holds
fewest (`engine/owners.rs:4-28`, `coop-fanin-cost.md` 4.4). One reader a link holds in every form:
a face's read slot is only ever tried (`engine/direct.rs:5798`, `DirectFace::try_slot`). The read path
still waits on a lock at four places:

- (a) the seat is a field under the session's lock: a sit takes it (`engine/seat.rs:269`), and a
  follower waits on its condition (`engine/seat.rs:295-299`); four takes a pass, 286 Ir in 8.11's
  read, which K1 removed for a session with one reader and not for one whose policy is on;
- (b) a run of a publisher's Pushes began its call under the session's lock in a build with no read
  team; it begins with none (4.3);
- (c) a peer's Interest answered, and an answer resumed, inside the read held the face's send place
  first, waiting behind another send; they try it now (`engine/direct.rs:1695`,
  `DirectSink::answer_under_place`), and a place held leaves the answer owed from its start
  (`engine/replay.rs:2083`), the face stepped each pass (`engine/direct.rs:4779`) and its read
  woken by the holder as it lets go (`wz-runtime-coop/src/faces.rs:835`);
- (d) what no owner owns (the ports, a link not up yet or given back, the groups, the session's own
  entry and timers) is read in the session's seat (`engine/owners.rs:13-15`).

The order the steps are taken in: (b), then (c) with the answer left to the face's writer as what
the face owes, then the session's own rows apart from its lock past the subscribers' (`published`
for Responses, Declares and Interests), then (a). Each step holds every image at its size or under
it, and is read in the one-message cell and the batched one.

The one switch is a capability row of `deploy/wz-config.toml` (`CONFIG_WZ_CAP_CONCURRENT_READS`),
`n` in `configs/zenoh-pico_defconfig` as
`CONFIG_WZ_CAP_FACE_SEND_PLACES` is today, `y` in the wz profiles
that state a wz contract (`configs/profiles/host-peer-ext.conf`). Not in
`host-peer.conf`: that profile is the zenoh-pico preset's like-for-like twin
(`scripts/lib/pico_windows_package.py` @ `LIKE_PROFILE = "host-peer"`), built as
`pico-api-coop-nostd`, and keeps every wz behaviour off. The switch joins `RELEASE_BEHAVIOURS` there,
so `--size-features` holds it to a ratchet of its own over the twin. The census, the
no-allocator gate and the prose-name gate learn the name in the step that adds it.

The join does not wait for a call its own thread is inside (C3a). With one thread every call in
flight is that thread's, so the join never waits: the row is retired and its last unpin drops the
callback; the session's delivering mark (one byte) says whether a call is in flight. With
`threads`, which calls a thread is inside is a fact of that thread, not of the row: a word in each
pin could name its caller, but the waiter would still have to count the row's calls in flight by
thread, a list of callers mutated outside the session's lock. So the threads form asks the
per-thread record of calls in progress (the callback-thread registry, the one-call-path design's
K5) through a hook the session core declares and the library implements. Neither form is a switch;
`threads` picks the form, and each form's bytes are a row of D1.6's readings.

### 5.1 You don't pay for what you don't use: where each generality is cut

The coordinator's cross-cutting rule for every D-design (Stroustrup's zero-overhead principle,
*The Design and Evolution of C++*, 1994, section 4.5): a generality is cut at compile time or by a
switch, so the pico preset's image holds only the paths the preset uses. For this area:

| generality | kept where | cut by | in the pico preset image |
|---|---|---|---|
| reads from several threads (Leader/Followers: the followers' wait for the reader's seat, the rows lent to the reads that stepped them and given back, 8.4) | profiles that state `concurrent-reads` | cargo feature `concurrent-reads` from `CONFIG_WZ_CAP_CONCURRENT_READS`; the leader's pass, its steps of the faces it claimed and the rows lent are `cfg`ed out, and the reader's columns are its plain fields | absent |
| an undeclare that joins its row's calls in flight (C3) | every build: zenoh-pico's own contract | not cut; D1.6 makes its one path a count on the row and a wake on the last unpin, as cheap as zenoh-pico's sync group | present, as in zenoh-pico |
| how the join finds its own thread's call (C3a) | every build | `threads` picks the form: the per-thread registry with it, the delivering mark (one byte) without; never a table in a build of one thread | the mark alone in `pico-client-coop-nostd`; the registry in `pico-api-coop-nostd` (`threads`) |
| a face read by any thread (the per-face read slot, its try and `held_elsewhere`) | nowhere | deleted by D1.5 in every build: `concurrent-reads` claims a handle, not a slot | absent |
| the owed lists and their hand-out passes (`hand_out_entered`, `Deliveries`' queues) | the round form alone (`wz_round`: `threads` with no value locks), whose round is itself the queue between the producers and the callbacks | deleted by D1.3 in every form without the round; the round form's `hand_out_entered` and owed lists are deleted with the form by D6.5b (`docs/design/d6-one-lock.md` section 4.1.1: after D6.5b an image's threads form is the one-lock form, with no round) | absent |
| the life looked at from the read, the dues gathered per pass (`FaceDue`, `faces_due_us`) | nowhere | deleted by D1.5 in every build (D1.4's rest, folded into it) | absent |
| a second link kind or engine on the receive (a trait object between the walk and the dispatch) | where a build selects two (P5) | one generic instance chosen by the build's `L`, `C`; the pico preset has one | one instance, no vtable on the receive |
| kinds of message the build has no plane for (Request without `queryable`, Declare of tokens without `liveliness`) | builds with the plane | the arm of `on_message` is `cfg`ed with its plane's feature; an absent plane's kind is the one drop arm | only the planes the preset has |
| the group read beside unicast faces, per-member declaration scope | the multicast design's switches (S2) | that design's switch; this design reads whichever faces the session has | per the multicast design |

**Check, not a promise.** The capability cost gate already holds each case to patterns of
demangled symbols a build must not carry (`scripts/lib/capability_cost_gate.py`: `Case(forbid=...)`,
the module-level patterns such as `THREADED` and `COOP_LISTEN`) and the same patterns required
of a build that has the capability. Step D1.5 adds one pattern, with the switch and the body it
names, which only the switch compiles: `CONCURRENT_READS` (the follower body,
`wz_runtime_coop::reader::Followers`), forbidden in `pico-client-coop-nostd` and
`pico-api-coop-nostd` and required in a case built from `host-peer-ext`, which D1.5 adds if the
gate has none by then. The bodies D1.3 to D1.5 delete everywhere are listed as `Removed` patterns of the
gate (`capability_cost_gate.py` @ `LINK_TURN: Removed("pico-client-coop-nostd", r"\bfn\s+link_turn\b"),`),
so a source that brings one back is refused: `hand_out_entered`, `held_elsewhere`,
`fn try_read_slot`, `struct FaceDue`, `fn faces_due_us`. The unreached-bytes reading of the
breakdown's addendum is this area's figure to meet at the end (section 7).

## 6. Alternatives and why they are rejected

- **Keep section 8's read and trim it** (the path of 8.13, 8.14, `one-drive.md` 16 to 23, U1 S1):
  each step moved the cost and kept the structure (8.14.8's last bullet says so of its own
  attempts); the gap is still 97.6 KB against 12.7 KB and, at M0, 1,454 Ir of driving against 794. The
  per-face read slot, the look from the read and the five owed lists are what the guarantees of C1
  and C2 cost, so trimming cannot remove them while the guarantees are every build's.
- **Proactor (completion-based I/O: `io_uring`, IOCP)** (POSA2, "Proactor"): not available on the
  MCU stacks (lwIP, Zephyr, FreeRTOS+TCP) the same reader serves, and its completion queue is a
  queue between the receive and the handler, which 8.1 measured as the round's cost.
- **Half-Sync/Half-Async with a queue between the read and the handlers** (POSA2), and SEDA's
  staged queues (Welsh, Culler, Brewer, SOSP 2001): the round of deliveries was this, removed by 8.1
  for its pass per message.
- **A thread per face blocked in its own receive**: 8.14.8 rejected it (a stack per face, against
  the RSS row; the listening form still needs a demultiplexer for its port).
- **One owed list drained by one hand-out pass** (`docs/design/l3-parity.md` 3.3): one queue instead
  of five, but still an intermediate layer and a second take of the lock per record. The producer
  that pinned the calls is the thread that holds them and can make them at once.
- **A table of function pointers per kind** (`l3-parity.md` 2.3, `KindEntry`): an interpreter's
  dispatch table where the compiler can partially evaluate a `match` (section 3, 4); the pointers
  forbid inlining a one-call arm and cost a load per record.
- **A lock-free snapshot of the subscriber list (RCU)**: the pins already give a reader a stable view
  of its rows with one lock take per record; RCU's reclamation (grace periods or epochs) is a second
  memory discipline the no-heap region does not need.

## 7. Acceptance criteria, fixed before code

Read once on the base commit (M0: the commit of step D1.0, whose code is origin/main `0e84586930`) and again after each step; the final step is accepted only if every row holds. No axis may be
worse than M0 at any step's end; a step that moves an axis up is not landed.

| axis | measure | holds when |
|---|---|---|
| size, per area | the 12-02 ruler (loaded bytes; zenoh-pico's best build), `pico-client-coop-nostd` and `pico-api-coop-nostd`, every area | every area at or under M0 |
| size, the job | the bodies of the breakdown's receive-and-delivery row and the bodies that replace them, summed by name from the case's symbol table (`nm -S`; the list is fixed in the M0 commit of this note) | api at or under 0.45 x M0; client at or under 0.75 x M0 |
| size, the total | the case's total on the 12-02 ruler | api at least 45 KB under M0; client at least 5 KB under M0 |
| receive Ir | `scripts/pico-compare.sh subprofile 8` and `subprofile 4000`, each over TCP and with `PICO_CMP_TRANSPORT=multicast`: the window harness's net Ir a message (`docs/size/win-budget/ir-receive.md` section 1; callgrind counting the connected window only, `bench_window_open`/`bench_window_close`) | D1's end: each of the four workloads at or under zenoh-pico's figure in the same run, the margin at 8 B (0.97 over TCP and over multicast at M0) not shrinking. Each step: the driving's own Ir (the function rows section 1 names, read from the callgrind files under the run directory its log names) at or under its parent's on every workload, and no workload's net figure above its parent's. A get is the query design's and is not read here |
| open Ir | `scripts/pico-compare.sh opprofile open` (`scripts/host-bench/op_probe.c`: a configuration made, a session opened and closed) | at or under M0 |
| fragment Ir | `scripts/pico-compare.sh subprofile 4000`: a payload past one batch (2,048), so every message is reassembled from fragments | the receive row's: at D1's end at or under zenoh-pico's in the same run (1.06 over TCP at M0) |
| stack bound | the stack rows of `deploy/resource_budget.json` (Layer Qzk's bound and chain for each MCU image) and the host's 1 KiB frame count of each case | no bound raised; no new frame of 1 KiB or more in either case |
| MCU footprint | `deploy/session_slot_bytes.json` (mcu-admin-node, zephyr-admin-node) and the no-allocator gate's text of the MCU images | at or under M0 |
| zero overhead | the capability cost gate on both cases: the `CONCURRENT_READS` pattern absent from the pico preset's images and present in the case built from `host-peer-ext`; the `Removed` patterns of section 5.1 absent from every source; the unreached bytes of this area (the breakdown's addendum) at or under its figure | every check passes |
| behaviour | every test of section 8.10 of `docs/c-abi-architecture.md` and of 8.14.7, run with `concurrent-reads` OFF and ON; zenoh-pico's API tests and examples on the library of `host-peer-ext-admin` (P12) | all pass; the tests the switches add (section 8 below) red when the switch's body is removed |

### 7.1 The job's bodies, fixed at D1.0

The "size, the job" row sums the bodies below and nothing else. The list is fixed here before any
code; a step that moves work out of these bodies into one the list does not name has to name it in
the row of replacement bodies, in the commit that adds it.

How a body is read: the text symbols (`t`, `T`) of `nm -S -C` of the case's library, one per address
(an alias is counted once), each named by its head, which is the demangled name with every generic
argument list removed (a `<` that follows a name character opens one; a `<` that opens a qualified
path such as `<A as B>::f` stays). A body is the job's when its head matches a row; the job's bytes
are the sum of its sizes.

| row | head matches |
|---|---|
| the engine's read and delivery methods | `^<wz_capi_coop::engine::CoopEngine>::(pump\|pump_turn\|drive_link\|look\|link_wait\|deliver\|hand_[a-z_]+\|read_matching)(::\|$)` |
| the direct face read, its group and dial rows excepted | `^<?wz_capi_coop::engine::direct::(?!.*(?:[Gg]roup\|dial))` |
| the delivery queues | `^<?wz_capi_coop::engine::deliveries::` |
| the registry's dispatch and departures | `^<?wz_capi_coop::engine::registry::(Dispatch>\|Departed>\|let_go\|drain_pending_finals)` |
| the slot observer | `^<?wz_session_core::slot_observer::` |
| the drive, the driver loop, the face read | `^<?wz_session_core::(drive\|driver_loop\|face_read)::` |
| the unicast receive and reassembly | `^<?wz_session_core::(unicast_rx\|reassembly_dispatch\|reassembly_slot)::` |
| the transport timers and the due word | `^<?wz_session_core::(transport_timers\|due_word)::` |
| the held pays | `^<?wz_runtime_coop::faces::pay_held` |
| the replacement bodies | `^<?(wz_session_core::pins::\|wz_runtime_coop::reader::)` and `::on_message(::\|$)` |

The group transport's bodies (`group_step`, `engine::group`, `multicast_dispatch`) and the open's
(`PartsAt::init`, the dial rows) are not the job's: they are the multicast design's and step D1.7's
rows. Read on the symbol tables the breakdown read (int-1202w2), the list gives 93,632 B for
`pico-api-coop-nostd` and 28,177 B for `pico-client-coop-nostd`, against the breakdown's hand-made
97,607 and 27,324; the acceptance reads M0 on this list, not those figures.

## 8. Migration steps, each landable alone

Each step builds, passes its tests in every form, deletes what it replaces, and is measured on the
rows of section 7 before it lands.

| step | change | deletes | tests it adds (red when) | expected |
|---|---|---|---|---|
| D1.0 | M0: the readings of section 7 at the base; the job's body list committed in this note | nothing | none | the baseline |
| D1.1 | folded into D1.5: the switch lands with the off form it selects and its gate pattern with the body the pattern names. A capability row whose off form is not built would state a contract no build keeps, and a required pattern needs a body to name | nothing | none | 0 |
| D1.2 | one dispatch: one match on the record's kind under one take of the session, each arm the one plane that reads the kind, its room in a frame of its own; phase two as today's pinned calls | the per-kind entry table (`entry_of`, `KindHand`, `RecordHanded`), each entry's own take, `hand_lent_push` | the record tests of `tests/direct_receive.rs` restated on the one dispatch (one take a kind, the frame's order, an Interest dropped untaken) | api -1 to -3 KB: the bodies the entries call are the work of reading each kind (reply, push and key resolution, about 1.1 to 1.6 KB a kind in `objdump -l`), which zenoh-pico's handlers do too; the layer itself is a few hundred bytes. Receive Ir: a few instructions a record |
| D1.3 (after D1.5) | calls not made by a record pinned and made by their producer (4.4), in every form without the round (5.1) | `hand_out_entered` and its five passes, `Deliveries`' queues, outside `wz_round` | `a_face_change_is_told_before_the_records_that_follow_it`; `a_get_end_is_called_by_its_timer_with_no_lock` | api -6 to -9 KB (`deliver::{closure#0}` 7,618 and the passes it calls) |
| D1.4 | a staged chain's deadline as the pump's due (D1.4a, `f7329dd798`); the rest folded into D1.5, the lease part dropped (4.5) | the look a staged chain forced at every pass (`look_due`'s Router check, `NotQuiet::ChainStaged`, `life_turn`'s chain sweep) | `a_chain_staged_in_a_quiet_faces_router_costs_the_face_no_look_a_batch`; `a_chain_staged_in_a_quiet_faces_router_ends_at_its_deadline` | driving Ir at 4,000 B over TCP: a pass between two fragments no longer turns the face whole (`look`, `link_wait`, the dues and the table walks it adds, about 1,200 of M0's 3,225) |
| D1.5 | one reader: the receive columns owned by the reader; the `concurrent-reads` capability row (`deploy/wz-config.toml`, `upstream_off = ["zenoh-pico"]`) and its cargo features, OFF in the pico preset; ON keeps Leader/Followers | the per-face read slot and its tries, `held_elsewhere`, `link_wait`'s lock; D1.4's rest: `FaceDue`, `faces_due_us`, the look from the read, the dues gathered per pass (`pump`, `pump_turn`, `IdleWait::wait`, `row_turn` named in 8.1 as what it deletes); the wait bounded by the session's next timers' due, read lazily | `a_read_while_the_task_reads_reads_nothing` (OFF); `a_message_reads_no_clock` (a counting clock; red if the walk reads it); `two_faces_are_processed_in_parallel` (ON); 8.10's restated per switch; `CONCURRENT_READS` forbidden in the pico preset's cases | every receive cell at or under zenoh-pico's in the same run (8 B over TCP and multicast, 4,000 B), driving Ir toward zenoh-pico's (794 at 8 B over TCP at M0): one wait on the reader's set, no slot try, no due gathered and no walk of the face table a pass; api -15 to -25 KB (`pump` 13,339, `pump_turn` 5,328, `link_wait` 3,359: `turn_rows`, `pump_wait`, `claim`, `idle_wait`); client -3 to -6 KB |
| D1.6 | the undeclare's join as one path in every build, as cheap as zenoh-pico's: a count of calls in flight on the row, raised by the pin and lowered by the unpin, the last unpin of a retired row dropping the callback and waking the waiter; the own call found by the delivering mark without `threads` and by the per-thread registry with it (C3a) | today's latch wait table and every form of it but these two | `an_undeclare_returns_after_its_call_on_another_thread_and_the_drop` (threads); `an_undeclare_in_its_own_callback_returns_and_the_drop_follows_the_call` (both forms); the size of each detection form a reading of this step | api -1 to -3 KB |
| D1.7 | the open as a sequential handshake (4.6) | `Pumping::Open`, the open's turns | `the_open_returns_established_with_no_read_turn`; open timeout tests restated | open Ir down; job api -4 to -6 KB: the life's dial and handshake states, which `look`'s carry holds inlined in `drive_link` (5,154 at c3a), leave the life for the open's straight line; the open's own bodies, outside the job, shrink too (8.3) |
| D1.9 | replies and interest answers sent where they are made: a queryable's reply written to the face's wire inside the reply call, under the face's send place, as zenoh-pico's `_z_send_reply`; an Interest's answer written by the Interest's arm of the one dispatch; a query's Final sent when the last holder of the query lets it go, as zenoh-pico's query drop sends it, so no Final overtakes a reply by construction | the reply stage's drains (`drain_query_replies`, `drain_declare_replies`, `flush_pending_replies`) and the stage rows they read | `a_reply_is_on_the_wire_when_its_reply_call_returns`; `a_final_follows_every_reply_of_its_query` restated on the drop | job api -5 to -7 KB (the drains, 6,507 at c3a); the stage's rows and their writes outside the job -1 to -3 KB. Closed with no code (8.8): the engine already writes where it answers and reaches no drain, so the bytes left the image before the step; the drains that stand are the tokio host's, P5's |
| D1.10 | a face's fragments rejoined in zenoh-pico's shape, one buffer a peer and a reliability, the reassembly Router behind the `reassembly-router` switch, off in the zenoh-pico preset; the Router's lend and its wait for a buffer leave the face's batch loop (`d1-10-pico-face-reassembly.md`) | in the off form: the Router, `RouterLend`, `FragmentHeld`, the chains' due in the pump. The row's first deletes (`dispatch_copied`, the control read's own walk) went with `431653cc63` | that note's section 5 | that note's section 5: api -3.5 KB or more, client -2.5 KB or more, no Router symbol in the off form |
| D1.11 | one hand-out of a sample: the pinned callbacks of a Push called by one body for every source (a lent Push, a held one, a history's replay), as zenoh-pico's `_z_trigger_subscriptions_impl` | `hand_lent_push_held`, `hand_history::{closure#0}` and `hand_pinned::{closure#0}` as bodies of their own | `a_held_and_a_lent_push_reach_the_same_callbacks_in_one_order` | job api -3 to -5 KB (the three, 7,269 at c3a, to one of about 2,500) |
| D1.12 | the kind matched once: the one dispatch's arm calls the plane that reads its kind, with no second match below it (`SlotObserverOf::dispatch_record_but_samples`, `planes_of_record`) and no sink layer between the face's walk and the arms (`RecordHand`, `HandSink`, `EventSink`, `RecordsLent::dispatch`) | the second match and the sink traits' bodies | the record tests restated with a counting dispatch: one match a record | job api -4 to -6 KB |
| D1.8 | the documents brought in line (section 9) | the superseded sections | none | 0 |

The order is D1.2, D1.4, D1.5, D1.3, D1.6, D1.7, then D1.9 to D1.12, which give the bytes the
others leave to the job's bound (8.3), and D1.8 (coordinator, 2026-12-02: the big structural wins
first). The expected bytes are estimates from the breakdown's bodies, D1.2's re-read from
the inline attribution of its bodies before its code; they overlap (D1.2 and D1.3 both shrink
`deliver`), so their sum is not the job's. The groups' read is the multicast design's step; until it
lands a group face keeps its present read inside the one reader.

### 8.1 Measured, per step

Each step's readings of section 7, taken from that step's own run, go in this table before its
commit is reported; the estimate it is read against is the row of the table above. A step that
misses its estimate but keeps every axis at or under M0 lands; one that raises any axis does not.
Area rows and the job are in bytes on the 12-02 ruler (api / client), Ir is the net count of a
message (receive TCP, receive multicast, open, fragment), stack is the bound of each MCU image and
the count of host frames of 1 KiB or more.

| step | commit | areas (each against M0) | job api / client | receive Ir tcp / mcast | open Ir | fragment Ir | stack | zero overhead |
|---|---|---|---|---|---|---|---|---|
| M0 | `0e84586930` (main) | api: sessions 244,783, doors 122,676, transport 39,307, driver 73,316, keyexpr 11,334, codec 63,826, language 33,887, heap 5,705, total 594,868; client: 60,258, 32,535, 20,572, 20,312, 9,609, 31,926, 8,900, 3,022, total 187,134 | 93,605 / 28,281 | 3,930.5 (P 4,035.4, 0.97) / 3,416.1 (P 3,526.9, 0.97); driving 1,454 (P 794) / 407 (P 434) | 37,966.7 (P 49,828.4, 0.76) | 8,053.5 (P 7,604.1, 1.06; subprofile 4000, tcp); driving 3,225 (P 1,476) | bound: zephyr client-fixed 2,720, client-heap 2,720, client-fixed-batching 2,744, client-fixed-get 2,992, client-fixed-tls 4,972, admin-fixed-tls 11,916; host frames: not read | the baseline |
| D1.5c c3 (c3a + c3b) | `9758b5408a` | totals only, against c2 (`nm` t/T sum): api 595,166 (c2 596,139, -973); client 188,460 (c2 188,320, +140). The client's +140, accepted at this step and summed at the lane's judgment (owner's rule of 11-29: a structural replacement is judged where it is complete): `row_turn` +69 (a step tells the life an event: the established and close comparisons and the arm), `pump` +56, `look` +53, `DueWord::write` +19, `SessionTimers::lower` +14 (out of line, new), the rest -71 | not read at this step | not read at this step | not read at this step | not read at this step | not read at this step | not read at this step |
| D1.5c c4 | `58a45c27fb` | not read at this step: the bytes of the rows lent and given back, built only with `concurrent-reads`, are the coordinator's size row (8.4) | not read at this step | not read at this step | not read at this step | not read at this step | not read at this step | not read at this step |

### 8.2 D1.5c c3: one timer structure per session, the look on events

Fixed 2026-12-02 before any code of the step, on c2 (`224cb696fc`). The step deletes the per-face
dues a pass scans and the look a pass makes to learn whether a face is quiet. It lands as two
commits, each measured against its parent by the criteria below: c3a the timer structure (the
per-face dues move into it, the scans go), c3b the look on events (the quiet judgment goes).

**The structure.** `SessionTimers` in `wz-session-core`, beside `transport_timers`: one column of
entries per face row and one entry of the session's own, each a word on the session's clock, and
`next`, a lower bound of every entry. An arm stores the entry and lowers `next` to it; nothing
raises `next`. A read compares its one reading of the clock with `next`; where it came, the read
walks the entries (only then), serves those that came and writes `next` anew from the rest: lazy
expiration (Varghese and Lauck, section 3, source 6), a walk of the rows per firing, none per pass.
The lowering is one compare-exchange loop, one body generic over `WordCell`: an atomic word with
`threads`, a `Cell` without, the same type shell, no `unsafe`.

| due | entry | written by | how an earlier one reaches the reader |
|---|---|---|---|
| a face's life: dial wake, handshake, departure, backoff | `Life(row)` | the look, under the session's lock | the arm lowers `next`; the look runs on the reader |
| batch flush, chain deadlines | `Pump(row)` | the reader after a step | the arm lowers `next` |
| a link's lease and keep-alive (its held due word) | the row's lent word itself, under a bound of its own (`LinkTimers`) lent with the word | every write of the link that takes (`DueWord`'s re-arm, read, hold) | the write lowers the words' bound to at once, and the next wait walks the words; a write on another thread during a wait is read at the next wait, as before c3 |
| the replay's pace, the ledger (links, gets), the periodic jobs, ports to ask, retractions | `Session` | every hold of the session's lock as it lets go | as the row above; "owed now" (ledger owed, counts moved) arms it at 0 rather than being read each pass |
| a group's row (join beacon, members' leases, its batch) | one `Group(row)` entry | the group's step | until D2, the multicast design's step, replaces it with that design's own tick (4.7, `FaceRx::lease_tick`); the row is D2's to remove |

Not timers, and kept as the bound of the wait: `idle_wait_ms` (zenoh-pico's socket timeout), and
a handle that gives no wait (a link waiting in its own loop, a port that gives none), polled at
that bound. A clock the program moves with no wake is read by the read's one reading against
`next`.

**Deleted.** c3a: `FaceDue`, `faces_due_us`, `wait_due_us` and `word_due_us` as scans of the rows
(a row's due word is read by the walk of the words and by its own face's turn alone). The words
keep their own bound because their word kind is the link's (a cell under the session's lock in the
confined form) and the rows' is the read half's; a session whose only face is the dial role's keeps
no bound, its one row read whole. c3b: `look_due`, `FaceMarks::quiet_until_us`, `quiet_until` and
`NotQuiet`, `look_owed` (the first face turned whole for the session's bookkeeping), the lock taken
by `quiet_pass`. After c3b a face's life is looked at only where its `Life` entry came or its step
told an event (ended, established, a change of its send place owed, a link opened); the session's
bookkeeping (service, jobs, accepts) runs where its `Session` entry came, as its own handler (4.1),
not inside a face's look.

**Kept.** The walk's interface to the reassembly (`face_read::walk` over
`reassembly_dispatch`) is not changed: its bounds sites are D8.3's.

**Acceptance, each of c3a and c3b against its parent on every row but size, c3 as a whole against
c2 on size** (c2 as its size was brought under c1's: the walk that tells whether a face is awake is
one out-of-line body, and the reader's kept set is written where it stays). Size is read once c3b
lands (coordinator, 2026-12-03, on the owner's rule of 11-29 that a structural replacement is judged
where it is complete): c3a's timer structure costs about 250 B of its own in the api case (the walk
of the rows' dues beside the scan it replaces, the two bounds' first writes, an arm's lowering in
place of a store, the bound a lent due word carries), which the deletions of c3b pay; and what a
build of c3a alone reads beyond that, 100 to 250 B either way, is the placement of bodies c3a does
not change (`pump`, `pump_turn`, `drive_link`), which moves with any edit of them.

| axis | reading | criterion |
|---|---|---|
| size | loaded bytes of `pico-api-coop-nostd` and `pico-client-coop-nostd` | c3 at or under c2's |
| receive Ir | W/P of tcp 8 B, mcast 8 B, 4000 B, read in one run beside c2, with W split into its wakes: the reader's wakes per message, `pump`'s cost per wake (its self and its callees but `dispatch_datagram`) and `dispatch_datagram` per message | no cell worse than c2's, read on the split: per wake and per message |
| clock per message | `a_message_reads_no_clock`: a counting clock across a burst of messages on a steady face | 0 readings a message, pinned by the test |
| behaviour | every test of the crate in each form c2 was checked in | all pass |

Why the split. At 10,000 messages a second a wake of the reader under callgrind lasts about as long
as the gap between two messages, so how many messages a wake finds varies from run to run, and W
per message moves with it, as P does: c1 and c2 read in one run each gave the reader 0.937 and 0.987
wakes a message on tcp 8 B, and zenoh-pico, unchanged, 0.905 and 0.996. W per message rose by 42
while the cost per wake fell (1,307.7 to 1,282.6). So a cell is judged by its cost per wake and its
work per message, W/P read beside them.

Tests the step adds, each red where named: `a_message_reads_no_clock` (a step reads the clock);
`a_due_armed_from_another_thread_ends_the_wait` (an arm that lowers no `next` or wakes no reader);
`a_quiet_face_is_not_looked_at_until_its_life_entry_comes` (c3b: a look made by a pass); the
tests that count `NotQuiet` terms restated as events (c3b).

### 8.3 Bytes left to the acceptance, and the steps that give them

The step estimates of the table above, D1.2 to D1.7, sum to 23 to 40 KB, against section 7's
bound of the api total at least 45 KB under M0 and of the job at or under 0.45 of M0. Read after
c3a (`81387d5ea8`) on this host, with section 7.1's list over `nm -S` of the api case, the job is
92,772 B against M0's 93,605: the steps so far moved the reader's structure, not its bytes. What is
left, and which step gives it:

| reading | api |
|---|---:|
| the job at M0 | 93,605 |
| its bound, 0.45 of M0 | 42,122 |
| the job at c3a | 92,772 |
| left to give | 50,650 |

The job at c3a by what its bodies do, each against zenoh-pico's same work (the breakdown's
section 4, 12.7 KB in all), and the steps that take it down:

| group | bodies at c3a (B) | bytes | zenoh-pico's | steps | expected after |
|---|---|---:|---|---|---:|
| G1 the reader's loop | `pump` 15,921: `turn_rows` 7,361 (of it the listen role's accepts 3,324 and the periodic jobs 1,713, inlined), `pump_wait` 6,205 (`link_wait` 3,007, `quiet_pass` 1,120, `pass_on_kept` 1,026) | 15,921 | `_zp_unicast_read_task_fn` 1,300 | c3b: the quiet pass, the look made for the session's bookkeeping, the accepts and the jobs run by the `Session` entry's own handler; c4: `link_wait`'s lock and slot tries, the hand-back | 9,000-11,000, or 4,000-6,000 with the handler out of the job |
| G2 a face's step | `pump_turn` 5,770 (its link's batch loop 4,191) | 5,770 | inside the read task | D1.10 | 4,000-4,800 |
| G3 the life | `drive_link` 6,217 (the life's carry 5,154, inlined), `look` 5,107 (`life_turn` 3,338: the quiet mark 735, the session's bookkeeping 660; `carry_look` 900) | 11,324 | the lease task and the open's handshake, about 2,000 | c3b (the quiet mark and the bookkeeping leave the look), D1.7 (the dial and the handshake leave the life) | 5,300-7,300 |
| G4 delivery | `deliver::{closure#0}` 7,618, `hand_lent_push_held` 4,205, `hand_history` 2,248, `hand_pinned` 816, the queues 826 | 17,032 | `_z_trigger_subscriptions_impl` 1,389 | D1.3 -6 to -9 KB, D1.11 -3 to -5 KB | 3,000-8,000 |
| G5 records | the slot observer 9,513 (`drain_query_replies` 3,244, `drain_declare_replies` 3,000, `dispatch_record_but_samples` 3,006), the dispatch's arms 7,795, `RecordsLent` 3,065, the registry's dispatch 2,409 | 22,782 | `_z_handle_network_message` 746, `_z_handle_request` 471, `_z_trigger_queryables` 1,397, `_z_trigger_query_reply_partial_inner` 528, the declare and interest handlers about 2,000 | D1.9 -5 to -7 KB, D1.12 -4 to -6 KB | 9,800-13,800 |
| G6 the transport's receive | `rejoin_fragment` 3,036, `read_control_in_place` 2,874, `dispatch_datagram` 2,195, the record reader 1,486, `fragment_in_place` 879, `dispatch_copied` 721, the timers and the due word 1,071 | 16,406 | `_z_unicast_handle_transport_message` and `_z_unicast_handle_fragment_inner`, about 2,300 | D1.10 | 10,400-12,400 |
| G7 the rest of the direct read | `lend_face_rows` 1,397, `SiteDebt` 950, `drop_link` 434 | 3,537 | none of its own | c3b (a change of the send place owed told as an event) | 2,500-3,000 |
| the job | | 92,772 | 12,700 | | 39,000-55,300, or 44,000-60,300 with the handler in the job |

What this reads:

- The steps reach the job's bound only in the upper half of their estimates, and only with the
  `Session` entry's handler out of the job. Its 5,037 B are the listen role's accepts and the
  periodic jobs, which are not receive work and sit in `pump` only by inlining. Ruled out of the job
  (coordinator, 2026-12-03) on two conditions: the bytes are counted, unchanged, in the jobs they
  belong to (tasks and session), moved and not gone; and D1's last word on size is the image's
  total, the api at least 45 KB under M0, not the job's bound alone.
- The total's bound (45 KB under M0) takes the job's own reductions, 32 to 49 KB without the
  handler's move, which changes no total, and what the steps take outside the job: the open's bodies
  (D1.7, 3 to 6 KB), the reply stage's rows and writes (D1.9, 1 to 3 KB), the latch wait table (D1.6,
  1 to 3 KB). That is 39 to 63 KB with the 1.7 KB already read: the total's bound is met from the
  middle of the range.
- If the job stands above its bound after D1.12, the next body to replace is G6 with G5's arms: the
  face's walk and the record reader are generic over the face's kind and the sink (`FaceRx`,
  `RecordHand`), two layers zenoh-pico does in one function a message kind; one non-generic walk
  that hands a record view to the dispatch's match is that step, read before its code as D1.2's was.
- The client's job (28,281 at M0, its bound 21,211) has no queryable, no group and no history: D1.5,
  D1.3, D1.10, D1.11 and D1.12 are the steps that move it; it is read with each of them.

### 8.4 D1.5c c4: Leader/Followers on the reader's seat

Ruled 2026-12-03 under the owner's delegation, before the code of the step, on c3. The step is the
`concurrent-reads` form of 4.1, built on the one reader's seat (D6, `engine/seat.rs`) and on
nothing beside it.

- **The followers and the promotion are the seat's.** A read that reads waits for the seat in
  `ReaderSeat::sit`, a follower while another read sits there; the read in the seat is the leader.
  It stands up once its pass has claimed what it steps, and the next read the seat lets in leads
  the next pass. No promotion of its own is kept.
- **The claim of a handle is the face's read slot, taken by a try** (`DirectFace::try_slot`), as
  the reads took it before the step. No claim type and no claim column: a face whose slot a read
  holds is stepped by that read alone, from the claim to the give-back, so no face is stepped by
  two threads at once.
- **The rows lent are the leader's** (`LentSet`, a bit a row, in the seat with the buffer of its
  waits, `ReaderOwn`), so whichever read sits next knows them. The leader's wait leaves out every
  face whose row is lent: such a face's input is that step's, and a wait over it would find it at
  once, again and again.
- **The give-back.** A read gives back the rows it stepped once their slots are let go of. Where
  the seat is free it sits there for no time (`sit(0)`), takes the rows out of the rows lent and
  tells the kept set what its turns came to; no read is woken, since none leads. Where a read leads,
  the rows are marked given back (`ReturnedRows`, one word a group of 64 rows, set with a release),
  and the leader's wait is woken only where it leaves out what a row brings now: an entry of the
  face's own, input it holds, a write it owes, or a due before the wait ends, read from the end the
  leader's wait publishes as it begins (`ReturnedRows::begin_wait`, ordered against the give-back by
  a fence on each side). The next leader folds what was given back into the rows lent as it begins
  its pass.
- **The kept set** (`KeptWaits`) is the seat's across reads in every form; a pass waits on it only
  with no row lent, since the set names every face.
- **Deleted**: `HandBack`, the wait of one read behind another (a read that found the seat taken
  slept until the reader in it ended a pass, served by that pass), held for good by the capability
  cost gate's `Removed` pattern `HAND_BACK` (case `pico-default`).
- **Cost accepted**: the rows lent and given back (`LentSet` in the seat, `ReturnedRows` beside
  it), built only with `concurrent-reads`; their bytes are a reading of the coordinator's size row.
  Without the switch, as in the zenoh-pico preset, none of it is built and the gate forbids the
  leader's bodies there (`CONCURRENT_READS`: `lead_read`, `step_lent`).
- **Acceptance**: no face stepped by two threads at once (`Takes::rows_stepped_twice` read by
  `two_program_threads_read_a_two_link_session_one_reader_at_a_time` and
  `two_faces_are_processed_in_parallel`; the seat's and the lent rows' own tests under `seat::`,
  the Miri lane's filter); faces processed in parallel (`two_faces_are_processed_in_parallel`).

### 8.5 D1.9's boundaries with D4 and S11

Fixed 2026-12-03 before any code of D1.9, read off D4's note (`docs/design/d4-declarations-once.md`
sections 3.3, 4.1, 7 and 10, at its branch's `bba8940932`) and S11's
(`docs/size/steps/s11-value-records.md`, the D1 and D4 rows of its boundaries and its step S11.4).
Neither had landed on main when this was written.

- **An Interest's answer: WHAT is D4's, WHERE it is written is D1.9's.** Which declarations
  answer an Interest, in which order, with which ids and in which dialect, and its `DeclareFinal`,
  are D4's `transfer` (a linked peer's Interest, D4.5, under `interest-answer`) and
  `replay::answer_member` (a group member's CURRENT Interest, D4.3c). D1's Interest arm hands the
  received Interest to that body and nothing more (D4 section 10). What D1.9 changes is the stage
  between them and the wire: today the answer is held as owed rows and written by a pass after the
  step (`drain_declare_replies`, the staged `send_declare_final_reply`, `flush_pending_replies`);
  after D1.9 the body D4 owns writes through the face's send place inside the arm, and the stage's
  rows and drains go. The arm tries the place: one another send holds leaves the answer owed from
  its start, and the holder tells the reader as it lets go. Landed in either order, the second keeps the first's half: D4 first leaves
  D1.9 one answer body to call from the arm, D1.9 first leaves D4 an arm that calls today's answer
  with no stage behind it.
- **A query's reply: WHERE is D1.9's, the SURFACE is S11.4's.** D1.9 writes a queryable's reply to
  the face's wire inside the reply call (zenoh-pico's `_z_send_reply`); S11.4 turns `ReplyOut`'s
  reply shapes into `send(ReplyParts)` and `send_err(ErrParts)`. Both rewrite `ReplyOut`'s one
  implementor (`QueryResponder`), each its own half: where S11.4 is on main when D1.9's code begins,
  D1.9 writes through `send` and `send_err` alone; where it is not, D1.9 writes through today's
  shapes and S11.4 puts that one write-through body under `send`.
- **A query's Final** is sent when the last holder of the query lets it go (D1.9). S11.5q makes the
  held query a record (`SharedQuery`); the drop that sends the Final stays the holder's, so the
  record carries no Final of its own.
- **Not shared.** D4's fan-out of the session's own declarations and its transfer at a face's
  coming up are not received records and do not pass the dispatch; S11's records of a sample and a
  reply are what the arms hand the callbacks, read by D1's bodies as they find them.

### 8.6 D1.12 as built

D1.12a (`06876fe30b`) and D1.12b (`1705d10579`) match the kind once in the direct form and
bring the walk's hand to one trait. Two parts of the row are kept, each for a reason the row did
not weigh.

- **The kind is matched once in the direct form.** `CoopEngine::on_record` matches the record's
  kind and hands each kind to its own entry under one take of the session: a Push and a Request to
  their planes as D1.2 made them, a Declare to `SlotObserverOf::dispatch_declare_record`, an
  Interest to `dispatch_interest_record` (the entries counted by `Takes::record_entries`).
  `dispatch_record_but_samples` and `SubscriberPeer::take_control_of_record` are gone, split into
  those entries and `take_declare_of_record` / `take_interest_of_record`.
- **`planes_of_record` stays** behind `dispatch_record_among` and
  `dispatch_event_beside_subscribers`, the bodies by which a caller that does not match the kind
  itself reads a record (the round form's `Registry::dispatch_record`, the observer's fan in
  `observer.rs`): its match is that caller's first, not a second.
- **One sink trait.** `EventSink` is the one sink the receive (`FaceRx`, `lend_batch`, the unicast
  receive) hands what it reads to; `RecordHand` is that sink with the one question only a walk
  asks (`reads_on`: whether the walk reads another unit once the session closed). `HandSink`, the
  adapter between the two, and `Walked::Owed` are gone: a hand makes the calls a record pinned
  before it returns (D1.3, D1.11), so no record leaves a walk owing. `EventSink` itself is kept,
  against the row: it is the seam through which every host reads the one walk (the direct form's
  `DirectSink`, a group's step, the tokio host's `HostSink` and `DriveSink`, the router's
  `FaceRead`), and every receive takes it as a type parameter, so a build compiles one body for its
  one sink and calls it directly. What the row priced is the adapter and the second match.

### 8.7 D1.6: one join for every wait on a call in flight

Read 2026-12-04 on main `78bcc5672b` (D4.5 and the D6 lifecycle landed), before the step's code.
Ruled by the coordinator the same day on the three points this section names.

**What stands.** Five waits on a call in flight, and two ways of knowing the caller's own call:

| wait | where | what it waits on |
|---|---|---|
| a row's join | `CoopEngine::let_go_when_joined` (entities, a get's cancel, the close's walk) | the row's `CallLatch`: `JOINED` said before the row is retired, woken by the last call's end (`CallEnd::Joined`) |
| an undeclaration after the close | `CoopEngine::wait_for_closed_row` | the row out of its table and no drop under way (`RowReleases`), counted by the close's walk and by `call_ended` |
| a matching listener's undeclaration | `CoopEngine::undeclare_listener` | a scan of the listener's slot under the session's lock |
| a periodic job's stop | `stop_ticker` | a scan of the job's row (`Tickers::holds`), its own run known by the runner's word |
| the door's owners | `wz_capi_pico::ffi::OpenClosures::wait_none` | a count of closures per owner (G3's second copy; D3-10 removes it) |

The caller's own call is known by the engine's deliveries (`Deliveries::delivers_here`: one byte
without `threads`, the owner's word and a list of the threads beside it with them, per engine) and by
the door's process-wide table (`ffi::callback_table`, a table of one entry in a build of one thread).

**The rulings.**

1. An undeclaration made after the close waits for its row's drop, wherever the row is let go of (the
   close's walk, or the last call of a row the close did not join because it was made inside a
   callback). It is zenoh-pico's contract, held by
   `an_undeclaration_after_the_close_waits_for_the_rows_call_and_answers_closed`. The count of drops
   under way stays, inside the one join's body.
2. The registry of the caller's own call is the engine's: `Deliveries`, per engine, as the port's
   contract states (`wz_capi_port::EngineDeliveries`: an undeclaration made inside another
   session's callback waits). The door asks it through a hook, and the process-wide table goes in
   every build.
3. A periodic job is a program's or the advanced plane's job (`Tick`), and its stop keeps the
   undeclaration's contract (a run in flight waited for, the job dropped after its last run, at once
   inside its own run or a delivery of the engine). It is joined by the same body.
4. Two questions, two answers, both kept. Whether the calling thread delivers for one engine (an
   undeclaration's wait) is that engine's `Deliveries`. Whether it is inside any of the program's
   callbacks (the exported `zext_interface_run_in_callback`, whose signature names no session and
   stays as it is; the supervision hook's replacement from inside a hook; the advanced plane's miss
   callbacks; the door's own waits until D3-10) is a mark of the thread, raised around each call of
   the program and lowered as it returns or unwinds, in three forms: a thread-local count where
   `std` is linked (the tokio engine's build); without `std` and with threads, a set each thread
   is in by the owner's word or by a link in its own frame (`wz_platform::os::ThreadSet`, the
   shape of the engine's `Deliveries`), as an MCU kernel gives a Rust image no thread-local
   storage; and one count in the single-threaded arm. None has a room to fill, so a refusal is
   structurally absent: `zext_callbacks_get_refused` stays exported and answers 0.

   Read again on 2026-12-21 (`docs/design/rx-per-message.md`, RX-5'a): of the four askers, three
   are gone. The door's waits went with D3-10, and the advanced plane's miss callbacks and
   `zext_interface_run_in_callback` mark the thread but ask nothing. The supervision hook's
   replacement is the one asker left, so the mark is raised only in a build with `supervision`;
   every other build calls the program with no mark, as zenoh-pico does.

**The step.**

- **D1.6a, one join in L3** (as built). One body, `CoopEngine::join`: it waits with no lock held,
  on the deliveries' one notice, until what it is handed reads no call in flight, and returns at
  once on a thread that delivers for the session and in a build of one thread. Every wait is it:
  an entity's or a get's row joined on its `CallLatch` (`let_go_when_joined`, which then lets
  the row go and drops it); an undeclaration after the close, over the row out of its table and no
  drop under way (`RowReleases`); a matching listener's row, whose calls never run two at once
  and whose callback is out of its row for the one that runs, which is its pin, so it carries no
  latch; and a periodic job's stop, over a job that runs once at a time, moved out of its row. A
  job's run is now a delivery of the session, so the runner's word went: a stop made inside its
  own run, or inside any delivery of the session, returns at once. Deleted:
  `wait_for_closed_row`, the waits of `undeclare_listener` and `stop_ticker` of their own,
  `ticker::runner_word` and `Stopped::InItsRun`. Tests: those named here were on main already
  (`tests/local.rs`, `tests/closure_drops.rs`, the close's above); added
  `a_stop_on_another_thread_returns_after_the_run_and_the_jobs_drop` (threads).
- **D1.6b, the mark of a thread in a callback, with no room.** Ruling 4: `InCallback::run` marks
  the calling thread around each call of the program (every site that called `InCallback::enter`,
  which could refuse), and `InCallback::here` reads the mark. Deleted: `ffi::callback_table`,
  its room and its count of refusals. The set's tests run two threads beside the owner, each
  nesting, out of the middle of the list and off its head, and a section that unwinds; the
  interpreter's lane reads them (`os::`, the unit `host-os`). Not moved: the answer heads of the
  engine's queries (`Heads<CALLBACK_THREADS>`), a value per thread rather than a set, which
  `CALLBACK_THREADS` now bounds alone.

**Expected bytes** (estimates before the code, on the 12-02 ruler): api (`pico-api-coop-nostd`,
`threads`) -1.0 to -2.5 KB, client (`pico-client-coop-nostd`) -0.3 to -0.8 KB; read by the
coordinator once the step lands.

### 8.8 D1.9 as found

Read 2026-12-04 on `17d52d8b71`, before any code of the step: the cooperative engine already does
what the row asks, so the step closes with no code.

- **A query's reply is written where it is made.** The engine's `Onward`
  (`crates/wz-capi-coop/src/engine/query.rs` @ `pub(super) struct Onward<`) writes each reply into
  the link's transmit slot inside the reply call (`CoopEngine::send_reply`), and the query's Final
  leaves when its last hold is let go of, as zenoh-pico's `_z_send_reply` and its query's drop do.
- **A link's Interest is answered in its own arm** (D4.5, `replay::answer_link`), so no answer is
  staged for a drain.
- **No drain of the stage is reached from the engine.** `SlotObserverOf::flush_pending`,
  `flush_pending_replies` and `drain_interest_answers`, and through them `drain_query_replies`
  and `drain_declare_replies`, have no caller in `wz-capi-coop`; 8.3's G5 figures for them were
  read at c3a. The two lines of `crates/wz-capi-pico/link/run-text.ld` that still name
  `flush_pending_replies` place nothing; the file is written by `scripts/pico-compare.sh
  run-text`, and its stale lines go with its next regeneration, once the structural lanes settle.
- **What is left is the tokio host's.** `Observer::flush_pending`, `flush_pending_replies` and
  the slot observer's drains are reached from `wz-runtime-tokio` and session-core's own tests
  alone: they go with the tokio engine's path, P5's, not with this lane.

### 8.9 What is left, read on main `66025eb6bf` (lane sz-dleft-1210, 2026-12-10)

Read by the source at that commit, not by a build; the cells are the register's
(`docs/size/README.md`, read at `f4a5cf0e13`).

| step | on main | evidence |
|---|---|---|
| D1.2, D1.12 | in | `8f001280bc`; 8.6 |
| D1.4 | in (D1.4a), the rest folded into D1.5 | `f7329dd798` |
| D1.5 | in (c1 to c4) | 8.1, 8.4 |
| D1.3 | in: no owed list or hand-out pass is left; a callback that steps its session leaves its calls to the delivery it is inside of (`Deliveries::within`) | `engine/deliveries.rs` |
| D1.6 | in (D1.6a, D1.6b) | 8.7 |
| D1.7 | in: the open waits in its own body, `open_wait` gone | `bbb8ccf710` |
| D1.9 | closed with no code | 8.8 |
| D1.10 | in: the `reassembly-router` switch, off in the zenoh-pico preset | `c031403b30`, `cedeb9f228` |
| D1.11 | in for the Push, the query and the verdict (`pin_and_call`, `call_pinned` over `Walk`); the liveliness history since D1-L1 (`ecd184278a`, 2026-12-11) | `54ff885f90`, `17abee41fc`; `engine/pinned.rs` `fn tell_history` |

**What the cells still hold, and why.** The read-turn cells (sessions 21,038 B and driver 11,794 B
in the api twin against zenoh-pico's 3 and 953) and the inbound cells (sessions 15,739 against 3,143,
transport 3,720 against 0) are, after the steps above, three structures zenoh-pico does not have:

1. The face's walk and its record reader are generic over the face's kind and the sink (`FaceRx`,
   `EventSink`): each sink a build names compiles its own walk, inlined into the reader's pass.
   zenoh-pico reads a batch in one function a message kind (8.3's last paragraph but one).
2. The reader's pass keeps three bounds of the dues (the rows' entries, the rows' link due words and
   the session's own due word, each walked or read apart): step S1-4 of
   `docs/size/steps/s1-link-life-owner.md`, which this lane holds too.
3. The liveliness history was handed by a loop of its own, beside the one hand-out every other
   source goes through; D1-L1 took it into the hand-out.

**The lane's steps.**

| step | change | deletes | test, red when | estimate (api) |
|---|---|---|---|---|
| D1-L1, in (`ecd184278a`) | the liveliness history handed through the one hand-out: a `Walk` arm for a token the history owes, pinned and called as a live token is | `hand_history`'s and `tell_history`'s own loop | a subscriber declared with history is handed the known tokens and then a live one through the one hand-out, in that order (red when the history is handed by a loop of its own: the hand-out's count of pinned calls stays short of the tokens handed) | 300 to 1,500 (`hand_history` read 2,248 B at c3a, 8.3 G4; an upper bound) |
| D1-L2 | one non-generic walk of a face's batch: the walk hands a record view to the dispatch's match, and the sink is a value the walk is handed, not a type parameter of it | the walk's copies per sink | the record tests of `tests/direct_receive.rs` restated over the one walk; the capability-cost gate holds one body of the walk by name | 2,000 to 5,000 (G6 with G5's arms, 8.3; an upper bound read again before code) |

**D1-L2 is closed with no code (2026-12-13).** Its estimate was of copies of the walk, one for each
sink. The symbols of the images main built at `6e81be7263` (`scripts/size-verdict.sh`'s receipts,
`pico-api-coop-nostd` and `pico-client-coop-nostd`) hold each body of the walk once, for the one
sink they name, `DirectSink`:

| body | api | client |
|---|---:|---:|
| `UnicastRx::dispatch_datagram` | 1,483 | 1,774 |
| `drive::fragment_in_face`, and its closure | 1,407 + 460 | 1,709 + 381 |
| `drive::read_control_in_place` | 2,509 | 1,523 |
| `network_message::walk_records`, which names no sink | 500 | 460 |
| `LinkRx::take_held`, `LinkRx::serve` | 568, 598 | 575, 602 |
| `DirectSink::record` (the client's `on_record`), `event`, `walk_lent` | 2,717, 543, 283 | 242, 142, 258 |

A type parameter with one type costs no byte, so the sink as a value removes nothing and adds a call
through a pointer for each record. The group's receive walks its members' datagrams beside the
link's; the two heads are one body (`d4r-group-receive.md`), and both walks through one `dyn`
reader were built and taken back in that lane (`191e04dc2f`, `9e1a18174b`).

What the read-turn cell holds instead are single bodies larger than zenoh-pico's whole read:
`Session::look` 9,083 B, `SessionState::look` 7,329, `session_turn` 6,161 and `pump` 4,693 in the
api image, 1,258, 1,979, none of its own and 319 in the client's. That is the step `left-read` of
`docs/size/steps/step-choice.md` 3.

Left of D1: nothing. The order the two steps had: S1-4 first, which changed the waits D1-L2's pass
calls. The
read turn's own rows (`session_turn`, `pump`) are the sessions lane's step rem-P7
(`docs/design/sessions-remainder.md` 4b): D1-L2 does not write them, and is read again on the tree
rem-P7 leaves.

### 8.10 The read task stands: a hand-out counts no delivery in or out

Ruled by the coordinator 2026-12-12 (lane E2), after a delivery held across a step's records (E1')
was measured on pc5 at +40.6 Ir a message over main: the read hands out one record a step, so a
delivery kept across the step pays its own entry and leave on top of each record's, and saves
nothing. What a message pays is the delivery's entry and leave themselves: two calls out of line,
the thread's word read, a count in and out and the owner's place taken and let go of. Of these the
read needs the place alone, which says the thread delivers.

**The structure.** The read task's thread stands for its run (`Deliveries::stand`, in
`ReaderBody::run`; one thread at a time, a read team's next thread hands out as any other). Its
hand-out of a record (`Deliveries::hand`, in `call_pinned` and in a run's repeat) takes the
owner's place where it is free, uncounted, before the first callback (`Deliveries::unpark`), lets it
go as the last returns, then reads what is owed and pays it where no delivery is in flight
(`Deliveries::park`, `pay_owed`): no count, and no call out of line where nothing is owed. Whether a
delivery is in flight reads the owner's place beside `active` (`none_in_flight`), in a deferral and
in the last delivery's leave alike; a counted delivery holds the place only while it is counted, so
the place read held with none counted is the standing hand-out. Whether a thread delivers reads the
owner's word as before, so no other site reads more. A hand-out that finds the place held, by
another thread's delivery or by the standing thread's own (a callback's put to the session's own
subscribers), is entered as any delivery is, and inside one of its own is none. Every other thread,
and the standing thread outside a hand-out (a periodic job's run), delivers as before
(`Deliveries::within`).

**The order, and the bound.** A deferral counts its let-go owed, then reads under the list's lock
whether a delivery is in flight; the park lets the owner's place go, then reads what is owed; every
access of the three words is `SeqCst`. Either the deferral reads the hand-out in flight and links the
let-go, which the park then reads owed and pays, or it reads the place free and runs the let-go
itself, on its own thread: the waiter pays for the parked delivery, and no wait stands behind a read
that blocks. The rows a hand-out calls are pinned before it takes the place. A wait for what is
owed lasts the calls in flight when its let-go was counted owed, one hand-out on the standing thread, as zenoh-pico's undeclaration waits on the copy of the
subscriptions one message's hand-out took (`vendor/zenoh-pico/src/net/primitives.c` @
`_z_undeclare_subscriber`, `vendor/zenoh-pico/src/session/subscription.c` @
`_z_trigger_subscriptions_impl`). The rows are held by their own count of calls (8.7), which this
does not touch. A let-go is taken out of the list under its lock and run with none held.

**The model.** `docs/formal/deliveries/StandingDeliveries.tla`: the standing thread parked, handing
in the owner's place, or counted where it is held; a thread counted in and out that takes the place
where it is free; a thread that defers and waits; `Protected` (no let-go runs while a call in
flight at its deferral runs), `RunOnce`, `NoPayUnderLock`, `Bounded` (a let-go
linked has a call in flight or a payer on its way) and the progress `Paid`, each part with a run
that takes it out.

**Tests** (`deliveries::tests`, each with the line it turns red on in its comment).
`a_let_go_deferred_while_the_standing_thread_is_parked_runs_at_once_on_the_deferrer` (CONTROL: a
delivery entered links it); `a_wait_for_a_let_go_deferred_in_a_standing_hand_out_lasts_that_call`,
ordered by the waiter's count of itself, no sleep;
`a_delivery_ending_beside_a_standing_hand_out_leaves_its_let_go_to_the_park`;
`a_hand_out_inside_a_standing_hand_out_parks_nothing`;
`one_thread_stands_at_a_time_and_stands_down_as_its_stand_drops`. The seat's count of calls
(`seat_calls`) counts a standing hand-out as it counted an entry.

### 8.11 A session with one reader keeps its seat

Design, 2026-12-14, read on `c616cf4aa8`; K1 is built, the rest is not. Asked for as one place that skips, with one question,
what a received message asks of settings nobody made: the debts, the node's clock, the link's peer,
the sample's verdict, the advanced path. For a Push that repeats one its link read before, a run
asks none of the last four: nothing is kept while one of them has a say
(`docs/design/one-message-paths.md`). What is left a message is the read's turn around the Push,
and most of that is the leader's protocol run by a session that has no follower.

**Read.** Callgrind of one 8 B Push a frame over TCP, the read thread, the profile
`host-peer-ext-admin`, instructions a message. The rows are the run of 2026-12-14 with `push-runs` on;
the parts of a row are read by caller and by line from a run of the day before without it, whose
`lead_read` row is 1,450. That the measured session's policy is off is read from the preset's
default, which the profile does not state otherwise, not from the process:

| where | Ir | of it |
|---|---:|---|
| the Push handed | 714 | one take of the session's lock, to begin the call |
| the frame and its records read | 472 | a reading of the clock for the peer's mark, 37 |
| the link's receive | 494 | |
| `Session::walk` and `step_lent` beside them | 576 | the two rounds of what the face owes (K3) |
| `lead_read` | 1,457 | the wait 361; four takes of the session's lock for the seat, 286 |
| all | 3,728 | zenoh-pico 4,065 |

The seat's four takes are its two sits and two stand-ups: the read sits to lead, stands up to step
what it claimed, sits again to give the row back, and stands up. D6.3 made the seat's mark a field
under the session's lock when its reader sat once a run, where a take a sit cost nothing a message;
8.4 made the leaders sit a pass. The policy came after 8.4: a build may carry `concurrent-reads`
and a session of it have the policy off, as every session of the zenoh-pico preset has. Such a
session has one reader (its policy, `Session::sole_reader`): no read of the program's is let
in beside the read task, no face is given to the pool's owners, no path runs a receive task. It
claims, lends, stands up, sits again and gives back for a follower that cannot come. 4.1 says what
it should be: one reader that sits for its run.

**The structure.** One question, asked once a run and not once a message: does this session have one
reader, on one thread (`sole_reader`, and no team that leads and follows, `team_follows`)? Where it
does, the reader is 4.1's plain reactor.

| step | change | counted | not counted |
|---|---|---:|---|
| K1 | the read task of a session with one reader keeps its seat from a pass its kept set served to the next, and steps each face that pass found in the seat, with no claim, no row lent and no give-back | 286 | the claims, the lent rows and the give-back, some 150 of `lead_read`'s and `step_lent`'s own lines |
| K2 | the peer's mark, and a get's deadline, are read at the pass's reading, made once the wait returned, instead of at a reading each | 37 a Push | a get's, one a Response and one a Final |
| K3 | what a face owes is one word of the face, written by who comes to owe and read once before the link's input and once after | none | under 200 of `walk`'s 445 |

K1 as built. The faces of such a pass are stepped by `Session::step_kept`, which asks which of them
is ready by the one body the claims of 8.4 ask by (`Session::kept_face`), and `lead_read` keeps its
one loop, which hands the seat on to its next pass. The pump of a build whose reads never lead keeps
its own loop in `turn_rows`: one body for both was built, and grew `pump` by 27 B in the api image. A pass gathered whole is led as 8.4 has it, the seat free while its faces are stepped: it
turns the rows of the groups, which a close from a callback leaves itself, in the seat
(`Session::leave_group_rows`), and no kept set names a group. While a read waits for the seat (the
read task of a run begun as another ends) every pass is led so, and that read sits by the end of the
next turn. The read stands up before the calls a pass left. The session whose policy is on keeps 8.4
as it is.

**What does not change.** A close from another thread finds the seat taken while a callback runs, as
it finds it now while the reader waits, and leaves the rows to the reader
(`Session::hand_over_close`). A callback's put asks whether its thread delivers as well as whether it
sits, so a reader that sits while it calls answers it the same. The ranks are the pump's: the seat,
a face's slot, the session's lock.

**The stages, and the target of each.** Instructions a message, one Push a frame. zenoh-pico's column
is measured: callgrind of its subscriber on the same harness (8 B, TCP, one key, no batching, the
difference of 2,000 and 12,000 messages), every function's own instructions in one stage. Where it
is a range, 634 of locks and of calls through the linkage table serve two stages, and the larger
figure counts them here. wz's
"before" and "K1" are measured the same way on the tree K1 was built on, without it and with it; the
columns after them are targets.

| stage | zenoh-pico | before | K1 | K2 | K3 | K4 and K5 |
|---|---:|---:|---:|---:|---:|---:|
| the wait and the turn (`lead_read`, `walk`) | 711 to 981 | 2,029 | 1,313 | 1,313 | 1,068 | 981 (K5) |
| the link's receive | 193 | 494 | 494 | 494 | 494 | 193 (K4) |
| the frame and its records | 944 | 472 | 472 | 435 | 435 | 435 |
| the Push handed | 1,567 to 1,931 | 714 | 714 | 714 | 714 | 714 |
| **all**, 15 of wz's in no stage | **4,049** | **3,724** | **3,009** | **2,971** | **2,726** | **2,338** |

The two totals are measured; the split of "before" is the one read of an earlier run of 3,728, with
the difference put in the turn. K1 was to take 286 and took 715: the prediction counted the seat's own
calls, and a pass that stays seated also builds no claims and lends no rows, which were in the 810 of
`lead_read` no line had been read for. K3's 245 was read before K1 and is read again before it is cut.

The whole is under zenoh-pico's. Two stages are over it. What the profile of K1 names in them:

- K4, the link's 494: the body of `StreamFlow::receive` 347, of which 97 are on no source line and 34
  are `Behind::need`; the read of the stream with its system call 86; the claim of the pooled buffer
  21; the call through the link's tag 40.
- K5, the turn's 1,313: the wait 362 (`poll_on` 171), the pass's own clock 37, the body of
  `lead_read` 434, that of `walk` 292, and 166 of what `walk` asks of the link and of the face before
  and after the receive. K3 cuts in the last two; the wait's 362 is the largest with no step of its own.

Neither has a body named for deletion yet: these are where the instructions are, not what goes.

K1 deletes no body: the claims, the rows lent and the give-back are the turn of a session whose policy
is on, and of a pass gathered whole. What K2 and K3 delete is the readings of the clock and the two
rounds of asking what a face owes. Of a get, K2 can take four readings of the seven, 148
instructions: the two a Response and a Final make, and the two that mark the peer heard.

**K2's bound.** The pass's reading is made after the wait and before the link is read. A read that
blocks in the link itself would leave it behind, so a late answer could reach a get past its
deadline; the reading handed on is therefore the last one made after a wait or a blocked receive
returned, and a unit that called the program is followed by a new one.

**K3's condition.** The word's writers are the sends, the declarations owed and the answers owed. Two
of them are in the declaration lane's hands, so K3 is written after that lane's work is in, and is
read again before it: it is worth doing only if the walk's lines still say so.

**Tests, each red before its step.**

- K1 (`tests::listen_host::the_one_reader_*`): the takes of the seat over 64 messages are those of
  the passes turned whole; they were four a message. A read that comes to wait for the seat has it
  before the next turn is over. Past a burst, and before each receive, the reader holds neither the
  session's lock nor a send place. A session the C ABI opened from a config that states nothing has
  one reader (`Session::has_one_reader`).
- K2: the clock's readings a message with no get waiting are one. An answer read after the get's
  deadline passed while the receive blocked does not reach the get.
- K3: each debt, made from another thread between two messages, is served by the next turn.

**Order and acceptance.** K1, K2, K3, each its own landing. The three images of the size ledger do not
carry `concurrent-reads`, so K1 moves none of them; the `host-peer-ext-admin` library's own bytes are reported. K1
is accepted where one Push a frame is received in no more than 3,450 instructions, measured as above.

### 8.12 The receive's bodies on main, and the next one to delete

Read 2026-12-17 from callgrind of `c37e188d8b`, the package of `host-peer-ext-admin`, 8 B, TCP, one
key, `push-runs` on: 60,000 reads of one frame, of 3.33 and of 20 messages, less the idle run. Each
function's own instructions; what grows with the messages is a message's, the rest a read's. A read
brought one frame in these runs, so a read's and a frame's are told apart by the function, not by the
runs. Net is a message's part and a twentieth of a read's.

| part | a message | a read | net | its bodies, a read unless said |
|---|---:|---:|---:|---|
| the Push handed, in a stretch | 83 | 468 | 106.4 | `DirectSink::walk_lent` 83 a message and 402; `in_use` 29, `begin_repeat` 24, `entity_call_ended` 13 |
| the callback | 86 | 3 | 86.1 | a message: `run_thin` 30, `PicoSample::hand` 29, `InCallback::call` 15, the body 6, the program's 3, the thread's word 3 |
| whether the read stops for room | 25 | 0 | 25.0 | `Session::reads_stop_for_room` |
| the bytes compared | 19 | 0 | 19.0 | `memcmp` |
| the reader's pass | 1.3 | 418 | 22.3 | `lead_read` 400, the face's row 18 |
| the face's turn | 0.9 | 397 | 20.8 | `walk` 280, `due_ms` 49, `send_answers_owed` 28, `holds_input` 25, `waits_for_buffer` 16 |
| the link's receive | 0.4 | 378 | 19.3 | `receive` 246, its caller 57, the read and its system call 49, `claim` 19, `owes_held` 7 |
| the wait | 0.9 | 291 | 15.5 | `poll_on` 155, `wait_ready` 82, `IdleWait::wait` 32, `poll` 22 |
| the frame's head and gates | 0 | 284 | 14.2 | the unit's walk 232, its VLE 52 |
| the clock, twice | 0 | 73 | 3.7 | |
| the C library's cancellation points | 0.2 | 60 | 3.2 | |
| the rest | 0.1 | 20 | 1.0 | |
| **all** | **216.8** | **2,393** | **336.5** | |

**The body to delete** is the asking of what a face owes, K3 of 8.11, which reaches further than it
was drawn. The answer is the same for every message of a stream with no query, and it is asked at
three places:

| where | asks | counted |
|---|---|---:|
| between two Pushes of a run | `reads_stop_for_room`, out of line: 16 of its 25 save and restore registers for the walk of the kept Requests it does not take | 25 a message |
| the face's turn, before its input and after | the marks of the replies and the Finals (`owes_of`, `finals_owed_at`) three times, `send_answers_owed` twice, the Requests kept twice, then the link's input, its buffer and its send half, and the facts written again | about 150 a read |
| the reader's next pass | the facts just written, read again by `pass_on_kept` and by `kept_face`, with the face's row looked up twice | about 45 a read |

The first is the largest body of the receive outside the program's callback, and it is a question a
Push has no part in. The stop it asks for keeps room for the next Request and for the one refused
Final a link's place holds (`docs/design/reader-stops-for-room.md`, "Where the read stops"). A Push
takes neither. The walk asks the same before the first Push of a run and before the record after
its last, so the run's own asking decides nothing a Request would see.

**Step E1, built: a run asks no room.** The walk of the records is the one place that asks
(`EventSink::takes_another`); `RepeatSink::take_repeats` is told of no stop. What changes is when a
link that comes to owe under a run stops: at the run's end and not at the next Push, so at most one
frame later. Deleted: the run's question of the
room and of the Interest's answer, and the stop handed down to it. Estimated, not measured: 25 a
message, so a per of about 192 and a net of about 311 in these runs. The images held against
zenoh-pico name no `push-runs` and do not move.

**Step E2, built: one word of what the face owes.** The face's mark (`owed::OwesMark`) holds a
bit a debt: a refused Request's Final its place keeps (`FINAL`), replies held (`REPLIES`),
declarations not told (`TOLD`, the declarations' lane), a Final left in its query's row (`ROW`)
and Requests kept undispatched (`KEPT`). Who comes to owe sets its bit after it wrote the debt: the
read that left a Final in a row (`DirectSink::mark_left_unsent`) or a turn of an answer that did
(`Session::end_answer`), and the read that kept a Request. The sender of a place's answers takes
`ROW` with the place held before it reads the rows and sets it again for a Final it leaves; the
read clears `KEPT` and asks the store again after, so a Request another read of the face kept
meanwhile sets it again. The walk reads the word once before its input and once after
(`owed::Debts`); a record's stop and a Request's keep read it once each.

Deleted by E2: `Session::owes_of` and `Session::finals_owed_at`, the plane's note of unsent
Finals (`QueryPlane::unsent`, `note_unsent`, `unsent_noted`, `take_unsent_note`), which was the
session's where the bit is the face's, the rows' own walk for the places owed
(`FinalHolds::owed_place`, `FinalHolds::owes_at`) beside the walk of the marks, the store's
question of the Requests kept in the walk (`KeptRequests::holds_at` twice a read) and
`OwesMark::holds_final` as a question of its own. The second `send_answers_owed` stays: with no
face marked it is one load of the count, and it sends what the step's own writes made room for.
Estimated, not measured: 100 to 170 a read.

**Tests of E2**: `owed::tests::a_final_left_in_a_row_is_owed_counted_once_and_taken_once` and
`a_request_kept_is_no_answer_owed_and_is_cleared_once_none_is_held`, beside the room tests of the
queries, which a Final left in its row and Requests kept are served by.

**After them**, in order of what is left a read: the stretch's 468 (the kept sample copied for each
stretch, 41; the delivery entered and left), the link's 378 (K4), the wait's 291, where `poll_on` and
`wait_ready` turn the kept set into the system's form and back on every wait. E1 and E2 reach about
305; the 300 the receive is held to needs one of these too.

### 8.13 The stretch and the callback by source line, and the library's six times

Read 2026-12-17 from the same callgrind files as 8.12 (`c37e188d8b`, the package of
`host-peer-ext-admin`), each function's own instructions split by the source line they came from,
inlined lines under the line of their own file. The library's are of the same tree, in the form the
size gate holds (`pico-client-coop-nostd`), from the same runs as the second column of
`docs/design/rx-route-table-1215.md`.

**The Push handed in a stretch, 83 a message and 468 a read.** What a message pays, and whether it
can be paid once a stretch:

| a message | where | what | once a stretch |
|---:|---|---|---|
| 19 | `memcmp` | the kept Push's bytes before its payload, compared through the C library | no: each Push is known by its own bytes; a compare of the kept front as whole words, inline, pays the call's dispatch once |
| 17 | integer helpers | the cursor and the length moved with overflow checks, and each Push's front sliced again (`rest.get(*read..)`) | yes: the stretch's bounds are read once and its Pushes walked by one cursor over the slice |
| 10 | `PushRun`, `repeated_push` | the frame's reliability and priority compared again for each Push, and its payload's length read | the frame's two: yes, they are the frame's; the length: no |
| 9 | `hand_stretch` | the session's end, the rows' moves, the let-goes owed (a sequentially consistent load) and the run's stop, asked after each Push | one word that each of them moves, read once a Push in their place: three loads become one |
| 7 | `Session::reads_stop_for_room` and its closure | the run's question of room | deleted by E1 (8.12), with the 25 of its own body |
| 7 | `hand_subscriber`, `column_route`, `PicoCallbacks::hand` | which hand the row's sink is (a column, a closure, a C call) matched for each Push | yes: the row is the stretch's, so its hand is |
| 3 | `hand_stretch` | the sample's payload and its cell | no |
| 30 | the rest | lines of no one owner: the slice compare's own 5, options, atomics' loads | |

Of the 468 a read: the kept sample copied for the stretch (`RepeatedPush`'s `SampleRef`) 41, the
first Push's search 34 and 43 of the file's own lines, the delivery entered and left
(`Deliveries::hand`) 12, the call begun and ended on the row (`begin_repeat`,
`entity_call_ended`) 20, and the pool's count of its buffers in use (`in_use`) 29, which walks each
buffer's cell to count them: a count kept as buffers are taken and given back pays it once.

**The callback, 86 a message.** Four bodies wrap the program's 3:

| a message | body | what | once a stretch |
|---:|---|---|---|
| 30 | `InCallback::run_thin` | the thread marked inside a callback and unmarked (`callback_depth`), its word read through `pthread_self` and compared with the set's owner | yes: the callbacks of a stretch run one after another on the reader's thread, and nothing between them calls the program; the mark is set before the first and cleared after the last |
| 29 | `PicoSample::hand` | the loaned sample built, its key buffer zeroed, its key, encoding and kind written | the payload only is the message's; the rest is the stretch's |
| 15 | `InCallback::call` | the call's arguments handed to `run` | with the mark, once |
| 6 | `catch` | the call guarded | with the mark, once |
| 3 | `pthread_self` | | with the mark, once |

What can be paid once a stretch is up to about 100 a message of the 181 the stretch and the callback
take besides E1's: the mark and its wrapping (54), the sample's fixed fields and the closure's
dispatch (25 of `PicoSample::hand`'s 29), the sink's hand (7), the frame's two fields (7), the four
questions as one (6 of 9), and half the walk's bounds (8 of 17). Estimated from these lines, not
measured: with E1's 32, a per near 85 and a net near 205 in these runs, at most.

**The library, 2,014.7 net, is six times the package for one reason: it hands no Push as a run.**
Its build names no `push-runs`, so each Push walks the whole record path, under the session's hold:

| a message | the library | the package |
|---|---:|---:|
| the record decoded (`read_push`, `read_with`, `take_record_apart`, `lend_view`, the VLE) | 640 | 83, the stretch's walk |
| the key resolved and the rows walked (`walk_chain_with`, `resolve_rows`, `next_row`, `reaches`, `place_of_id`, the key copied) | 347 | 0 |
| the Push handed under the hold, its rows pinned, called and let go of (`hand_lent_push_held`, `pin_walk`, `call_pinned`, `pin_and_call`, the drops) | 665 | 0 |
| the sample shown and noted, the payload copied (`show`, `note`, `memcpy`) | 209 | 0 |
| the callback | 52 | 86 |
| the bytes compared | 19 | 19 |
| the run's question of room | 0 | 25 |
| **all**, a message | **1,932** | **216.8** |
| a read | 1,652 | 2,393 |

The library's read is cheaper (one face, `pump`, no seat); its message is nine times dearer. What
would bring it to the package's is `push-runs` in its form, which needs a read task beside the
program's calls (`multi-thread`, which it has) and a face place or the send lock, and costs the
image the run's bodies: that is a size question for the form's owner, not the receive's. Inside the
record path, the three largest are one each per record and none of them per stretch: the decode, the
key's resolution, and the pin of the rows, so the run is the structure that removes them, not a
diet of each.

## 9. Documents it amends, and why

Brought in line at D1.8: each section named below opens with a note of what this design replaced
in it, pointing here, and keeps its text as the record other notes cite.
`docs/zenoh-logic-as-sce-kinds/S1.md` row 90 is restated on the walk as built (8.6).

- `docs/c-abi-architecture.md` **section 8** (the read): 8.2 (every face read by any thread) becomes
  the reactor of 4.1, with Leader/Followers as the `concurrent-reads` switch; 8.3's read slot per face
  becomes the reader's columns (4.2); 8.4's lock order loses the read slot in the pico preset (the
  reader's columns take no lock) and keeps it, as the claim of a handle, under `concurrent-reads`;
  8.5's undeclare keeps its join in every build, as a count on the row (C3, D1.6), and its own-call
  detection by form (C3a); 8.9's cost per message drops the look and the dues gathered per pass; 8.13 and
  8.14 stay as the measured history that led here. **Why**: section 8 made C1 and C2 every build's;
  the contract ruling of 2026-12-02 makes them a switch, and the measured cost (section 1) is
  theirs; C3 is zenoh-pico's own contract and stays every build's (ruling of the same day).
- `docs/c-abi-architecture.md` **section 3**, L0 and L3: L0's "the read task" is the reader; L3's
  delivery "calls it from the row, holding the row pinned" is the two phases of 4.3, made by the
  thread that pinned.
- `docs/c-abi-migration/one-drive.md` **section 4** (the target): the one turn's look per due face
  becomes the life on events (4.5).
- `docs/design/u1-one-session-core.md` **sections 3.3 and 3.4** and S1's remaining steps (S1g-4b and
  after): the read half's slot and the `look` from the read are replaced by 4.1 to 4.5; `RecordHand`
  is `on_message`.
- `docs/design/l3-parity.md` **sections 2.3 and 3.3**: the function-pointer kind table and the one
  owed list are replaced by the `match` and the producer's two phases (section 6 says why).
- `docs/size/win-budget/ir-receive.md` **section 3.2**: stage 1's "with `threads`, a face's read is one
  blocking `recv` on its own socket" is replaced by the reader's demultiplexer (8.14.5 already set it
  aside for the listening form).

## 10. What this note does not claim

- No figure here was measured by this note; every expected figure is an estimate from the
  breakdown's bodies on the old ruler. M0 fixes the baseline on the new ruler before D1.2.
- The breakdown estimates the whole job at 50 to 70 KB (api) and 5 to 10 KB (client); the steps'
  ranges are inside that and overlap.
- Leader/Followers under `concurrent-reads` is the pattern's standard form; its cost against today's
  slot tries is not measured and is read at D1.5 on the wz profile (host-peer-ext) as well as the
  preset.
