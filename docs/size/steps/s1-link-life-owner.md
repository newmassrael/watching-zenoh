# S1: one owner of a face's life

What the session job's closure reading (`docs/size/readings/session-job-closure.md`) named S1 is read here part by
part: which layer holds the state of each part of a face's life, which layer steps it, and what
each costs beside zenoh-pico. The reading corrects the size S1 was given there.

## 1. Method

- Peer image (`pico-peer-coop`), `size_ledger_gate.py --explain pico-peer-coop --lines .` at
  b8e1c846cb, measured on the build fleet.
- Both sides are counted the same way: the bytes of lines in the `session`, `unicast` and
  `tasks` jobs. wz's lines are those of the files of a face's life (`engine/direct.rs`,
  `engine/faces_added.rs`, `look_up.rs`, `open_source.rs`, `wz-runtime-coop/src/faces*`,
  `transport/state.rs`, `session_drive.rs`, `link_life.rs`, the timers' and the handshake's
  files of the core), each line given to the function that defines it, so every inlined copy is
  counted where its source is. zenoh-pico's are the lines of the bodies of its open, reopen,
  accept, lease, keep-alive, read and handshake functions and of its executor.
- A part is named by the function's name; a function whose name says two parts is put in one, so
  each part is a reading within a few hundred bytes, not a measurement.

## 2. The parts, their owners and their bytes

State: who keeps what the part is made of across steps. Stepped by: whose code moves it. e/r/c:
the C ABI engine, the runtime's faces, the session core.

| part | state held by | stepped by | wz e/r/c | wz | pico | gap |
|---|---|---|---|---:|---:|---:|
| dial walk and the life's machine | core: `UnicastLink` (endpoint row, walk, deadlines, retry pace) in the face table's row; runtime: the dial (`Dial<D>`) in the same place's record, the endpoints' texts | engine: `DirectFace::next_input` reads the dial's answer, `DirectIo::dial` begins one, under the core's `look` and `carry` | 3,096/1,388/3,294 | 7,778 | 5,376 | +2,402 |
| lookup | engine: `Lookup`; core: the walk's rows (`walk_over`, `hold_dial_until`) | engine: `step_look`, `begin_look` inside `next_input` | 2,342/0/0 | 2,342 | 236 | see 2.2 |
| accept | runtime: the ports (`PortRow`, held, pace), `TransportState::listen_row` | engine: `LinkTurn::accept_links`, `take_link`, `Besides` | 845/1,227/0 | 2,072 | 1,536 | +536 |
| handshake's start and the node it reached | runtime: the made link in the record (`opened`), the send place, the node stood by for, the tie; core: the sieve, the initial sn | engine: `begin_handshake`, `place_link_session`, `read_node`, through the runtime's `read_dial_node` | 915/2,150/1,337 | 4,402 | 3,069 | +1,333 |
| dues | core: the life's deadlines, `TransportTimers`, the due words; engine: `SessionDue`, the rows' and links' bounds; runtime: the idle wait's room | engine: `walk_dues`, `link_wait`, `pump_wait`; runtime: `SessionRole::due_ms` | 743/1,794/1,378 | 3,915 | 3,028 | +887 |
| a link lost and the session's end | engine: the end flags; runtime: the send place's close mark; core: the life's departure and `FaceUp` | engine: `read_ends`, `DirectIo::lose`; runtime: `end_faces`, `drain_closes`; core: `carry` | 794/777/241 | 1,812 | 409 | +1,403 |
| the turn and the reach of a face | the face table (core) and the engine's per-face halves (`DirectFace`: read slot, send site, end flags) | engine: `LinkTurn` (`open_links`, `turn_rows`, `session_turn`); runtime: `FacePlaces` over the core's table | 3,955/5,271/1,003 | 10,229 | 3,292 | +6,937 |
| total | | | | 32,550 | 16,946 | +15,604 |

zenoh-pico keeps the whole of it in one record, the unicast transport and its peers
(`include/zenoh-pico/transport/transport.h` @ `} _z_transport_unicast_t;`), stepped by its own
tasks: the read (`src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(void *ztu_arg, _z_executor_t *executor) {`),
the lease (`src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_lease_task_fn(void *ztu_arg, _z_executor_t *executor) {`),
the accept (`src/transport/unicast/accept.c` @ `_z_fut_fn_result_t _zp_unicast_accept_task_fn(void *ctx, _z_executor_t *executor) {`)
and the reopen (`src/net/session.c` @ `_z_fut_fn_result_t _z_client_reopen_task_fn(void *ztc_arg, _z_executor_t *executor) {`).
A link lost is one call in the task that read it (`src/transport/unicast/lease.c` @ `return _zp_unicast_failed_result(ztu, executor);`).

### 2.1 What the table says about the owner

- The state of a face's life already has one owner. The core's face table holds, at one place,
  the life (`FaceRow::life`), the record of the link and of the dial under way (the runtime's
  `TablePlace`, the place's `record`), what the life left of its link (`FaceUp`) and what the
  watchers are still to be told. The runtime's supervisor holds no face of its own
  (`FacePlaces`: "the supervisor is behaviour over this table"); it holds the session-wide
  ports and the node stood by for. The engine's `DirectFace` holds the halves of a face that are
  reached with no lock of the session (read slot, send site, end flags), which the threaded
  builds need apart from the session's lock.
- What is not one is the stepping. A look at a face is read by the engine before the core's look
  (`DirectFace::next_input`: the link's establishment and end, the dial's answer, the lookup, the
  node), handed to the core's `look`, whose `carry` calls back into the engine through two
  traits (`LinkIo` over `StateLook`, then `FaceIo` over `DirectIo`), which call the runtime's
  supervisor over the core's table through a third (`FacePlaces`). Each hop reaches the face
  again from its place number: `FacePlaces::place`, `place_mut`, `face`, `face_mut`,
  `TablePlace::get`, `face_and_row_mut`, `DirectFace::at`, `UnicastLink::phase` are 1,497 B
  of copies in this image, each inlined in 3 to 12 bodies.
- So the target is not a new owner of the state but one stepper: the core's look asks the face's
  I/O once for what came of its link (one read) and carries the effects through one trait, and
  the engine reaches the face's place once per look and hands it down, rather than each layer
  reaching it again.

### 2.2 The lookup is placed apart from zenoh-pico's

The engine's lookup is 2,342 B in the session job; zenoh-pico's scout is in its `scouting` job
(5,645 B with its codec and collections lines; 236 B in the three jobs read here). The lookup is
smaller than zenoh-pico's scout, and its bytes are in a different job from zenoh-pico's: a
placement for the size ledger to settle (the lookup's rows by the scout's job), not a structural
excess, and not S1's.

### 2.3 Correction of the size given to S1

`docs/size/readings/session-job-closure.md` gave S1 -8,000 to -15,000 B from the gap of the jobs whole (wz 53,659
against 22,200). That gap holds the receive and the send too: wz's other lines of the `unicast`
and `tasks` jobs (`session_actions.rs` 7,333, `drive.rs` 3,560, `transport_tx*` 2,275,
`driver_loop.rs` 865, the fragments' 734 and the rest) are 18,858 B against zenoh-pico's
7,413 (`tx.c`, `rx.c`, the fragment). Those are S3's send and the receive's, not the life's.
The life's own gap is +15,604 B, of which the lookup's 2,106 is placement (2.2), the turn and
reach 6,937, and the parts 6,561. S1's estimate is therefore -1,500 to -3,000 B (section 3);
S2 (declarations, about +10,000) and S3 with the receive (about +11,500) are the larger.

## 3. Steps

Each step is one commit, measured on the build fleet against the commit before it, the peer,
client and api images, and reverted where it does not shrink. Behaviour does not change; the
tests named for each are those that read what the step moves, and the lanes are those that judge
it on the merged lane.

| step | the structure | functions it changes | estimate (peer) | tests that read it | lanes |
|---|---|---|---:|---|---|
| S1-1 | one read of a face for its life: the core's look asks the face's I/O once (`FaceIo::read`) for what came of its link, its dial, its lookup and its node, and the engine stops reading them before the look | `DirectFace::next_input`, `take_dial_answer`, `step_look`, `read_node`, `departure_of`, `LinkTurn::look`; `link_life::look`, `StateLook`, `FaceIo` | -500 to -1,000 | wz-session-core `link_life` (its 50 tests, `state_look_tests` among them); wz-capi-coop `one_face`, `redial_wait`, `dial_in_flight`, `node_dial`, `walk_lookup`, `listen`, `faces`, `ended_session` | wz-session-core and wz-capi-coop suites; C ABI drop-in (Layer E); pico upstream API tests on wz |
| S1-2 | one trait between the life and its I/O: `carry` over `FaceIo` with the place handed in, `LinkIo` and `StateLook` gone; the place reached once per look and lent down | `link_life::carry`, `StateLook`, `LinkIo` and its test double; `DirectIo`'s methods that reach the place again | -400 to -800 | as S1-1, with the `Recording` tests moved onto the one trait | as S1-1 |
| S1-3 | a link's end in one body: the life's `lose` and the read's end flags end the link where they meet, as `_zp_unicast_failed_result` does, the session's end (`end_faces`, `drain_closes`) apart | `DirectIo::lose`, `LinkTurn::read_ends`, `drop_receive`, `ReadColumn::drop_link`, `DirectFace::drop_recorded_link` | withdrawn (section 6) | wz-capi-coop `ended_session`, `close_tells`, `close_ports`, `lease_turn`, `face_rejoin`, `face_order` | as S1-1; routing three-node lane for a listening build |
| S1-4 | one bound of the dues: the engine's bounds over the core's due words become the core's (`session_timers`) alone | `SessionDue`, `RowsTimers`, `LinkTimers`, `walk_dues`, `link_wait`, `pump_wait` | -300 to -600 | wz-capi-coop `lease_turn`, `redial_wait`, `open_walk_time`, `ticker`; wz-session-core `due_word`, `session_timers` | as S1-1 |

S1-1 and S1-2 go first: they are the turn and reach row, the largest gap, and they decide the
shape S1-3 and S1-4 are written in.

## 4. Other lanes over the same files

Read on each lane's branch against its merge base with origin/main, by the function each changed
hunk lies in.

| lane | the functions it changes that S1 is near | S1 step it meets |
|---|---|---|
| c1ccres-1209 / -1209b | `SessionLinkActions::enter_established`, `batch_mtu_for`, `own_batch_advertisement`, `send_link_close`; engine.rs `OpenError`, `EngineParts` declare and cache rows | none |
| nr-tests-1209 / -1209b | `DirectIo::place_link_session`, `send_final_reserved` and the final replies; `LinkMaking::tell_made` | none of S1-1 to S1-4; a handshake step would meet `place_link_session` and waits for it |
| hostcpu-1209 | `DirectIo::write_plan`, `DirectIo::on_dial_unheld`; engine.rs put and room functions | S1-2 if it moves `DirectIo`'s dial reach: S1-2 leaves `on_dial_unheld` as it is |
| opcost-1209 | `SessionDue::leave`, `SessionDue::holds_left_by`, `DirectIo::on_dial_unheld`; engine.rs `CoreGuard` | S1-4: it waits for opcost to land |
| redc1cc-1209 | `RecordActions::shm_stamp`; engine.rs put and declare | none |

No lane changes `link_life.rs`, `faces.rs`, `DirectFace::next_input`, `LinkTurn::look` or the
loss functions, so S1-1, S1-2 and S1-3 are clear of them; S1-4 follows opcost.

## 5. Before code: what S1-1 and S1-2 would remove

The look's body (`LinkTurn::look` with what is inlined into it, 3,022 B in this image) was read
by the function each line is of, before writing S1-1:

- the lookup's stepping, inlined into every look though only the dial role's face runs it:
  `Lookup::step` 353, `Lookup::write_rows` 344, `step_look` 220, `Lookup::end` 56,
  `Lookup::until_us` 38 and the scout's window and hello about 120: about 1,130 B;
- the look's own lines, 555 B, and the reads of the link (`read_link`, whether it is over,
  `read_dial_node`, `next_input`): about 220 B;
- the reaches of the face's place (`FacePlaces::place`, `face`, `face_mut`, `place_mut`,
  `TablePlace::get`, `face_and_row_mut`, `DirectFace::at`, `UnicastLink::phase`): 251 B.

S1-1 moves the reads into the core's look as one call of the face's I/O: the reads are the same
code in another body, so what it can remove is the reaches it makes once rather than again, at
most the 251 B, against a call it adds; `docs/size/steps/b1-read-turn.md` section 7 measured that such a move
alone grows the image. S1-2 folds `StateLook` into `carry`, a body the image holds once (418 B).
Neither is a structure that removes a copy, so neither is done as a step of its own: their
estimates in section 3 are withdrawn, and S1's estimate is what S1-3 and S1-4 remove (section 6
withdraws S1-3 too).
The look's largest part is the lookup's stepping, which is `docs/size/steps/b1-read-turn.md` section 8's (a
stepped scout), not S1's.

## 6. Before code: what S1-3 would remove

The row "a link lost and the session's end" (1,812 B against zenoh-pico's 409) was read the same
way, by the function each line of the peer base is of:

- the engine's end of one link, 553 B: `drop_receive` 140, `ReadColumn::drop_link` 139 (the
  pump's drop, the image's one copy of it: no other function of `direct.rs` holds that drop
  glue), `read_ends` 109, `drop_recorded_link` 58, `DirectFace::let_go` 44, `let_go_link` 40,
  `DirectFace::drop_link` 23. `DirectIo::lose` holds no line of its own: what it does is in the
  bodies it calls;
- the session's end, 653 B: `end_faces` 290 and `drain_closes` 363;
- the core's departure, about 140 B (`ended_by`, `UnicastLink::lost`).

The loss (`lose`) and the read's end of a closed session (`read_ends`) already meet in one body:
both end the link through `DirectFace::drop_link`, which is out of line for that reason, and the
pump's drop under it is held once. S1-3 would move `read_ends`' walk over the faces into the
life's `lose`, the same calls in another body: it removes no copy, and section 7 of
`docs/size/steps/b1-read-turn.md` measured that such a move grows the image. S1-3 is withdrawn.

What the row holds over zenoh-pico's is the session's end, and it is a capability, not a copy:
`drain_closes` drains the Close of every link side by side, each held to its own stack's wait
(room, the stack's own timers for QUIC), so a session of several links ends with its slowest link
and not their sum, as zenoh's close does (`io/zenoh-transport/src/unicast/universal/transport.rs`
@ `p.push_transport_message(msg, Priority::Background);`). zenoh-pico's session has one link,
and its close writes one Close and frees it. That is wz's extension past the preset, and it stays.

S1 is then S1-4 alone (the dues, 300 to 600 B), which follows the opcost lane.

## 7. S1-4 read on main `66025eb6bf` (lane sz-dleft-1210, 2026-12-10)

Read by the source at that commit, not by a build. The read's pass keeps three bounds of what it
waits for, each written and walked apart (`crates/wz-capi-coop/src/engine/direct.rs`):

- `RowsTimers`, a `SessionTimers<ReadWord>` over the rows' entries (a face's life and pump);
- `LinkTimers`, a `SessionTimers<LinkWord>` over the rows' link due words (the lease and the
  keep-alive), lowered by each write of a word through its lend (`wz_session_core::due_word`);
- `SessionDue`, the session's own due word, in milliseconds, written by every hold as it lets go,
  beside the lock where a read task reads.

`walk_dues(links)` walks the rows for the first two; `settle_timers` and `timers_due_us` read
both bounds and the session's word apart; `kept_wait_ms` converts the session's due to milliseconds
for the kept wait. 8.2 of `docs/design/receive-one-reader.md` kept the words' own bound because
their word kind is the link's (a cell under the session's lock in the confined form) and the rows'
the read half's.

**The structure.** One bound per session, `wz_session_core::session_timers`'s, over every due the
read waits for: the rows' entries, the link due words and the session's own due as one more entry
(8.2's `Session` entry), each lowering the one bound as it is written. A word of the link's kind
lowers a bound of the read half's kind through `WordCell`'s compare-exchange, which both kinds
implement, so the kinds stay as they are and only the bound is one. The engine keeps no bound of
its own.

| step | change | deletes | test, red when | estimate (api) |
|---|---|---|---|---|
| S1-4a | the link due words lower the rows' bound (`RowsTimers`), lent with each word in place of `LinkTimers`; one walk reads entries and words | `LinkTimers`, `walk_dues`'s `links` arm, the second bound's reads in `settle_timers` and `timers_due_us` | a link word written on another thread during a wait lowers the one bound, and the next wait ends at it (red when the word lowers a bound the wait does not read); `due_word`'s and `session_timers`' tests restated over the one bound | 150 to 300 |
| S1-4b | the session's own due an entry of the same bound, on the session's clock in microseconds | `SessionDue`'s word in milliseconds and its conversion (`due_ms`, `due_us`, `kept_wait_ms`'s division) | a hold that leaves the session due sooner than every row ends a wait on the kept set at that due (red when the session's due is read apart from the bound) | 150 to 300 |

Order: S1-4a, then S1-4b; R1 of `docs/size/readings/inlined-runtime-bytes.md` after both. The
read turn's own rows (`session_turn`, `pump`) are the sessions lane's step rem-P7, which these
steps do not write.

### 7.1 State (branch `sz-dleft-1210`)

- **S1-4a on the branch.** `Session::due_bound` lends each link's word the rows' bound;
  `LinkTimers`, `links_due_us` and `walk_dues`'s `links` arm are gone, and one walk folds each
  row's entries and its link's word (`SessionTimers::walk`). A row's entries and its link's word
  are words of one kind in every form (`ReadWord` is the lock kind's word: an atomic with
  `threads`, a cell without), so the bound needs no second kind; the lend's `NonNull` type makes
  the compiler hold that. Test: `tests::listen::a_lent_link_word_lowers_the_rows_bound`, red on
  main (the lend lowered `LinkTimers` and left the rows' bound at its due), and
  `the_rows_bound_stands_under_each_links_due` for the walk.
- **S1-4b goes into R1b.** The session's own due cannot join the rows' bound. Its "owed now"
  value lasts across waits: a clock the program moves with no wake, and a port asked at every
  step, read as owed at each hold (`Timing::quiet_due_ms`). A bound at nothing would bound every
  gathered wait at nothing. Those waits today read the faces' bound apart from the session's
  owed state, which they serve under the lock (`Timing::idle_wait`). What is left of S1-4b is the
  word's milliseconds and their conversion back (`SessionDue::due_ms`, `due_us`). Its inputs are
  millisecond counts (the replay's turns, the gets' deadlines and the periodic jobs, each times
  1000), so it moves with R1b's microsecond bounds and not before them.
- **S1-4b on the branch, after R1b's first part.** The word holds microseconds from the session's
  epoch (`Timing::quiet_due_us`, `CoopTime::us_at`), and `SessionDue::due_us` reads it back
  with no conversion; `due_word::hold_own` takes the holder's unit. A due past the word's bits
  (some nine years from the epoch) is held as one being read, so each wait ends at once and no
  due is missed. Test: `tests::listen::the_sessions_own_due_reads_back_to_the_microsecond`.
  On main it is red: a periodic job's due, off a millisecond of the epoch, read back 700 us early
  (49300 against 50000).

## 8. One driver of a face's life (lane s1life-1212, 2026-12-12)

The lane named S1 "one driver of a face's life": a face's link lifecycle, its dial and redial and
the making of its link's session are L2's, as sans-I/O effects; the wait set and the read task
L0's (`docs/c-abi-architecture.md` 5.6). This section reads what of that is left at
`d18e3baac2`, the bytes on both sides, and the replacement that removes what is written twice.

### 8.1 What of S1 is on main

- S1-4a (`7d23c1ac22`) and S1-4b (`7c35501cf6`) landed: one bound of the rows' dues and link
  words, and the session's own due in microseconds.
- S1-1, S1-2 and S1-3 were withdrawn (sections 5 and 6): each, done alone, moved a body without
  removing a copy.
- The round's deletion (`76e32a1ff4`) took the engine's last call of the runtime's own reading
  of a face (`TransportState::face_step` over `LinkSupervisor::read_face`). Both are still
  there, called by the runtime's tests alone, beside the engine's reading of the same face
  (`DirectFace::next_input`, `take_dial_answer`, `departure_of`, `read_node`): a second
  driver of the life left beside the live one. They differ in one reading: the engine reads a
  link as over when its pump ended or the session asked it to end (`EndFlags::over`), the
  runtime when its pump ended (`LinkEnd::finished`).

### 8.2 zenoh-pico's same job

The face's life in zenoh-pico 1.10.2 (`vendor/zenoh-pico` at `6a881c21dad1`), each body's bytes
in the API case (`pico-api-coop-nostd`, the size base's explain report of 2026-12-09, a symbol's
bytes summed over its areas):

| part | bodies | bytes |
|---|---|---:|
| open and its locators | `_z_open` 744, `_z_open_locators` 455, `_z_open_locators_client` 180, `_z_open_locators_peer` 462, `_zp_start_transport_tasks` 415 | 2,256 |
| a dial of one locator, a listener bound | `_z_open_connect_locator` 1,426, `_z_open_bind_listener` 496 | 1,922 |
| the dial walk and its retry | `_z_add_peers` 380, `_z_add_peers_impl` 286, `_zp_add_peers_task_fn` 466, `_z_transport_open_error_is_retryable` 28, the pending peers' five bodies 772 | 1,932 |
| a link's transport and its handshake | `_z_new_transport` 925, `_z_new_peer` 566, `_z_unicast_handshake_open` 887, `_z_unicast_handshake_listen` 655, `_z_unicast_transport_create` 616, `_z_unicast_open_peer` 156, `_z_unicast_open_client` 17 | 3,822 |
| the read task and its wait | `_zp_unicast_read_task_fn` 1,712, `_zp_unicast_read` 285, `_z_unicast_client_read` 264, the wait iterator's four bodies 124 | 2,385 |
| lease, keep-alive, a link lost, the reopen | `_zp_unicast_lease_task_fn` 726, `_zp_unicast_keep_alive_task_fn` 501, `_zp_unicast_failed_result` 514, `_zp_unicast_send_keep_alive` 93, `_zp_unicast_peer_is_expired` 12, `_z_client_reopen_task_fn` 983, `_z_client_reopen_task_drop` 55 | 2,884 |
| accept and a peer kept | `_zp_unicast_accept_task_fn` 810, `_z_transport_peer_unicast_add` 992, `_z_transport_peer_unicast_clear` 69, `_z_transport_make_endpoint` 299 | 2,170 |
| close and clear | `_z_unicast_send_close` 112, `_z_unicast_transport_close` 15, `_z_unicast_transport_clear` 48, `_z_transport_clear` 71, `_z_transport_free` 51, `_z_transport_close` 15, `_z_send_close` 60, `_z_session_has_router_peer` 128 | 500 |
| total | | 17,871 |

Its executor (`src/runtime/executor.c`, the background executor) is about 4,200 more and is
the read task's and every other task's. Line by line, zenoh-pico keeps a face's life in one
record, stepped by its tasks:

- a dial and its handshake are one blocking call, which the open and the reopen make
  (`src/net/session.c` @ `static z_result_t _z_open_connect_locator(_z_session_rc_t *zn, _z_pending_peers_t *pending_peers, const _z_id_t *zid,`);
- the walk of the locators not reached yet is a task over the pending peers, which dials each
  again until all are reached or the time is over
  (`src/transport/manager.c` @ `_z_fut_fn_result_t _zp_add_peers_task_fn(void *ztu_arg, _z_executor_t *executor) {`);
- a link lost is one call in the task that saw it, which closes the transport and spawns the
  reopen (`src/transport/unicast/lease.c` @ `_z_fut_fn_result_t _zp_unicast_failed_result(_z_transport_unicast_t *ztu, _z_executor_t *executor) {`);
- a peer reached is added to the transport's list with its handshake's parameters
  (`src/transport/peer.c` @ `z_result_t _z_transport_peer_unicast_add(_z_transport_unicast_t *ztu, _z_transport_unicast_establish_param_t *param,`).

wz's engine never blocks: a dial, a handshake and a lookup are each under way across the read's
turns, so the life is a machine of its own (`UnicastLink`, 4,300 B in the same reading) where
zenoh-pico's is the call stack of a blocking open. That machine is the cooperative engine's, a
capability of the engine's model, and stays.

### 8.3 Each fact, where it is, and its owner

| fact | today | owner (5.6) | after |
|---|---|---|---|
| the life: walk, deadlines, pace, phases, effects | `wz_session_core::link_life::UnicastLink` | L2 | unchanged |
| the face's link in each of its forms: a dial under way, the link a dial made before its handshake, the placed link | three places: the place's row of dials (`TablePlace`'s `row`, runtime), the record's `opened` (engine), the record's `link` (runtime's `Link`) | L2 holds the face's place; the dial's and the link's types are L0's | one value in the record: `Link` with a variant for each form |
| the reading of a face's link for its life: a dial's answer, the handshake's establishment, the link's end, the departure held, the node reached | the engine's `next_input` (live), the runtime's `read_face` (tests only) | L0 reads, L2 decides | `LinkSupervisor::read_face` alone |
| the dial of an endpoint | the engine's `dial_endpoint` over the supervisor's `begin_dial` and `put_dial`; the supervisor's `ask_dial` (tests only) | L0 | `LinkSupervisor::ask_dial` alone; the lookup's row stays the engine's (B1b2) |
| the effects' I/O | `LinkIo` (L2), `StateLook` (L2's adaptor), `FaceIo` (L2), the engine's `DirectIo` | L2's trait, one implementation | `FaceIo` alone, carried by `SessionState::carry` |
| the session's tables at a link up, lost, a face taken out | the engine's `DirectIo::bring_up`, `lose`, `take_out`, over the core's state | L3 | unchanged |
| the wait set, the read task, the dues | the engine (`link_wait`, `pump_wait`, `walk_dues`) | L0 | not this lane (B1, D1, irb) |

### 8.4 The replacement and what it deletes

Bytes are the API case's in the reading of 8.2 (each byte to the innermost frame outside the
language's library); every name is deleted in the same branch, no old path left beside the new.

| step | the structure | deletes | API bytes of what it deletes |
|---|---|---|---:|
| S1R-1 | withdrawn before code: a dial lies beside the face and not in its link so that a link is as large as a handle whatever its dial (`a_link_is_as_large_whatever_its_dial`); held in the link, every link written and every frame that holds one grows by the dial | none | 0 |
| S1R-2 | one reader and one dialler of a face's link, the supervisor's: the engine's look reads its face through `LinkSupervisor::read_face`, inlined as the look's body, and dials through `LinkSupervisor::ask_dial`; a dial's answer is asked and placed in one cold body, `LinkSupervisor::answer_dial`, from a read that finds no wire and from a dial put in its face, the made link held by the record (`FaceRecord::hold_made`) and a refusal kept in the place; `read_face` reads a link's end as the engine does (`LinkEnd::over`) | `DirectFace::take_dial_answer`, `DirectFace::dial_answered`, `DirectFace::departure_of`, `DirectFace::read_node`, the engine's own reading in `DirectFace::next_input`, `LinkSupervisor::read_dial_node`, `LinkSupervisor::answer_face_dial` and `FaceDialAnswer`, `TransportState::face_step` and its `FaceStep`, `dial_row`, `dialled`, `dial_settled` | 653 |
| S1R-3 | one trait between the life and its I/O: `SessionState::look` tells the life its input and carries the effects over `FaceIo` with the state and the place handed in, the refusal kept and the bring-up noted by the look itself | `LinkIo`, `StateLook`, `link_life::look`, `link_life::carry`, the public `SessionState::carry`, the `Recording` double of `LinkIo` (its tests move onto `FaceIo`) | 1,134 (`carry` and `look`, held once; what goes is the adaptor's reaches) |

S1R-2 and S1R-3 measured together at `8fa2d7438b` against `d18e3baac2`
(`scripts/size-verdict.sh`): nostd -12 B, pdef -80 B, api -168 B. The dial's answer body
(`answer_dial`, 238 to 630 B) takes the place of the engine's (`take_dial_answer`, 345 to 751 B),
and the look grows by what the one reading reads that the engine's did not (`LinkEnd::over` through
the wire).

The bodies that replace them are the supervisor's `read_face` and `ask_dial`, instantiated in
no image today. What is removed is what the image holds twice over: the reaches of the place
three readers make where one makes one (`face_and_row_mut` 315, `place_mut` 307, `place` 302,
`face` 291 in this reading, each a sum of inlined copies), the dial's three homes and the
adaptor's reach per effect.

### 8.5 Target bytes

The target is zenoh-pico's same job plus what wz does that zenoh-pico does not, each with its
ground (8.8): 20,821 B in the peer case against 30,637 today, so 9,816 B of structure to take back.
S1R-2 and S1R-3 take back what is written twice (150 to 550 B; S1R-1 is withdrawn, 8.4);
S1R-4 to S1R-9 (8.9) take back the rest by part. At the tip, each of nostd, api and pdef at or below the base, and the `session`,
`tasks` and `unicast` jobs at or below their ceilings. A step that does not shrink at its tip is
reverted there, not kept for its shape.

### 8.6 Tests

Every test of the behaviour replaced keeps passing, run by name: wz-session-core `link_life`
(`state_look_tests` and `tests`), wz-runtime-coop `faces` (the `read_face` and dial
tests), wz-capi-coop `one_face`, `redial_wait`, `dial_in_flight`, `node_dial`,
`walk_lookup`, `listen`, `faces`, `ended_session`. New, each red on the line named:

- S1R-2: a link the session asked to end is read as over before its pump ends (red where the
  reading asks `LinkEnd::finished` alone, as the runtime's did);
- S1R-3: an endpoint refused at the session's end is kept and handed out once by `carry` over
  `FaceIo` (red where the refusal is kept by an adaptor `carry` no longer has).

### 8.7 What this lane does not do

The session's drain of the closes owed (a write the engine's sockets owe, which zenoh-pico's
blocking send of each Close does inline), the lookup's place (B1b2), the handshake's sieve and the
rejoin of a face's links (features with cells of their own: `docs/size/steps/handshake-sieve.md`).

### 8.8 The life's bytes by body: capability or structure

Read from the peer case's explain frames at `d18e3baac2` (`size_ledger_gate.py --explain
pico-peer-coop pico-client-coop-nostd pico-api-coop-nostd --lines .`, `frames-pico-peer-coop.json.gz`), each byte to the innermost frame outside the language's
library, so an inlined copy is counted where its source is. The files are section 1's; a body of
them that receives, sends or encodes (`face_rejoin::fragment`, `handshake_encode`, the read's
`live_on_link`, `note_owing`, `on_record`, the send place's `write`, 4208 B in all) is the
read's and S3's, not the life's. zenoh-pico's bytes are its bodies' in the same case's explain
report; its handshake's protocol steps (`_z_unicast_handshake_open` 887, `_z_unicast_handshake_listen`
655) are left out as wz's establishment in the core is.

| part | label | wz bodies | wz | zenoh-pico bodies | pico | gap |
|---|---|---|---:|---|---:|---:|
| the life's machine and its dues | structure | `link_life::input` 345, `link_life::carry` 308, `unicast_link_sm::sce_select` 264, `transport_timers::check_link_deadlines` 247, `link_life::walk` 225, `session_drive::init_in` 223, `link_life::next_wait_us` 216, `link_life::phase` 199, `engine::sleep_us` 197, `link_life::{closure#0}` 181, `link_life::wake_at` 174, `session_drive::{closure#0}` 173, `link_life::look` 163, `link_life::dialing` 157, `due_word::rearm` 131, `link_life::drive` 125, `session_drive::open_step` 123, `engine::now_us` 114, `session_drive::due_ms` 109, `link_life::left` 100, `link_life::after` 99, `session_drive::wake_budget_ms` 98, `engine::rest_dial` 96, `link_life::us` 94; 65 more, 1911 | 6072 | `_z_open_connect_locator` 1,418, `_z_client_reopen_task_fn` 951, `_z_client_reopen_task_drop` 55, `_zp_add_peers_task_fn` 466, `_z_add_peers` 380, `_z_add_peers_impl` 286, the pending peers' five bodies 772, `_z_transport_open_error_is_retryable` 28, `_zp_unicast_lease_task_fn` 521, `_zp_unicast_keep_alive_task_fn` 477, `_zp_unicast_send_keep_alive` 93, `_zp_unicast_peer_is_expired` 12 | 5,459 | +613 |
| the dial and the endpoints | structure | `faces_added::dial_added` 357, `open_source::write_into` 347, `faces_added::dial_besides` 311, `direct::take_dial_answer` 273, `open_source::write_text` 154, `faces::put_dial` 140, `open_source::and>` 128, `direct::dial_endpoint` 125, `direct::give_up_dial` 119, `faces::answer_face_dial` 117, `faces::take_endpoint` 113, `engine::dial_refusal` 110, `faces_added::{closure#0}` 108, `faces::relink` 105, `engine::has_router_peer` 88, `engine::open_links_until` 74, `faces_added::besides_pending` 73, `faces::end_in` 72, `faces_added::eq` 70, `faces::into_named` 61, `direct::dial_row` 61, `open_source::is_udp` 59, `open_source::texts` 58, `faces_added::note_besides_up` 56; 21 more, 538 | 3717 | `_z_open` 744, `_z_open_locators` 447, `_z_open_locators_client` 180, `_z_open_locators_peer` 462, `_z_session_has_router_peer` 128 | 1,961 | +1756 |
| the lookup | placement | `look_up::begin` 296, `direct::step_look` 230, `direct::begin_look` 198, `look_up::rows` 152, `look_up::{closure#1}` 94, `direct::tell_found` 75, `engine::look_ask` 70, `look_up::step` 68, `look_up::placed` 53, `engine::looks_up` 53; 13 more, 206 | 1495 | zenoh-pico's scout, in its `scouting` job (2.2) | 0 | +1495 |
| accept and the ports | structure, 731 capability | `faces::keep_listener` 471, `engine::open_ports` 410, `direct::accept_links` 258, `faces::accept_at` 256, `state::listen_row` 249, `engine::listen_retrying` 245, `faces::ports_again_us` 232, `direct::take_link` 223, `faces_added::handshakes_full` 166, `engine::port_refused_at` 125, `faces_added::take_face` 124, `faces_added::faces_full` 115, `engine::listen_again` 112, `faces::listen_again_at` 110, `faces::ports_to_ask` 86, `faces::again_us` 81, `faces::port_due_again` 77, `faces::ports_listening` 75, `direct::open_besides` 73, `engine::listen_again_pace` 62, `faces::port_pace` 57, `faces::advance_face_id` 56, `faces::port_row` 54, `faces::port_listens` 50; 10 more, 312 | 4079 | `_zp_unicast_accept_task_fn` 552, `_z_open_bind_listener` 488 | 1,040 | +3039 |
| a link made into a session | structure | `direct::place_link_session` 360, `state::place_wire` 266, `direct::begin_handshake` 232, `engine::link_params` 220, `faces::fill_held` 168, `direct::init_at` 161, `faces::init_at` 156, `engine::bring_up_with` 113, `engine::session_zid` 109, `engine::wire_zid` 108, `engine::made_wire` 76, `state::holds_transport` 58, `state::build_wire` 45, `faces::vacant` 45, `direct::bring_up` 35, `faces::write_holding` 24; 10 more, 125 | 2301 | `_z_new_transport` 917, `_z_new_peer` 311, `_z_unicast_transport_create` 469, `_z_unicast_open_peer` 156, `_z_unicast_open_client` 17, `_zp_start_transport_tasks` 227, `_z_transport_peer_unicast_add` 326 | 2,423 | -122 |
| a second link to a node | capability | `faces::write_node` 113, `direct::wake_standing_by` 75, `faces::tie_links_by` 44, `faces::tell_node` 21, `faces::held` 20, `faces::node` 18, `faces::has_node` 14, `faces::held_mut` 9 | 314 | none | 0 | +314 |
| a link lost, the session's end | structure | `faces::drain_closes` 405, `faces::end_faces` 336, `engine::let_go_of_rows` 175, `direct::read_ends` 121, `engine::close` 113, `faces::clear` 68, `faces::close_turn` 67, `engine::is_closed` 67, `direct::let_go_link` 65, `direct::drop_link` 56, `direct::over` 53, `direct::drop` 52, `direct::let_go` 48, `direct::drop_recorded_link` 45, `direct::drop_receive` 43, `direct::finished` 40; 13 more, 197 | 1951 | `_zp_unicast_failed_result` 261, `_z_unicast_send_close` 112, `_z_unicast_transport_close` 15, `_z_unicast_transport_clear` 48, `_z_transport_clear` 71, `_z_transport_free` 51, `_z_transport_close` 15, `_z_send_close` 60, `_z_transport_peer_unicast_clear` 69 | 702 | +1249 |
| the turn, the wait and the reach of a face | structure | `wait::idle_wait` 902, `direct::open_links` 689, `direct::look` 573, `engine::dues` 452, `direct::{closure#0}` 352, `faces::get` 287, `direct::turn_rows` 262, `direct::session_turn` 252, `direct::walk` 248, `faces::placed` 230, `faces::of` 229, `faces::place` 219, `faces::face_and_row_mut` 219, `faces::place_mut` 204, `faces::on` 204, `faces::moved` 196, `direct::link_wait` 191, `engine::engine_of` 188, `wait::seen` 179, `face_table::at` 172, `faces::face_mut` 165, `direct::at` 160, `face_table::keep` 146, `wait::wait` 136, `face_table::take` 133, `faces::{closure#0}` 125, `faces::carry_out` 121, `faces::face` 114, `direct::row_turn` 107, `face_table::held_places` 106; 82 more, 3147 | 10708 | `_zp_unicast_read_task_fn` 1,469, `_zp_unicast_read` 285, `_z_unicast_client_read` 264, the wait iterator's four bodies 124, the executor (`_z_executor_spin` 1,329, `_z_executor_null` 1,170, `_z_executor_get_next_fut` 797, `_z_executor_spawn` 556, and four more 702) 4,554 | 6,696 | +4012 |
| total | | | 30637 | | 18,281 | +12356 |

The grounds of what is not structure:

- The lookup is zenoh-pico's scout, counted in its `scouting` job (2.2): placement, 1495 B.
- A second link to a node a face holds is judged, kept or refused, by the rule zenoh's transport
  manager keeps (`io/zenoh-transport/src/unicast/manager.rs` @
  `self.init_existing_transport_unicast(`). zenoh-pico adds every peer its accept or its dial
  reaches with no look for the node (`src/transport/peer.c` @
  `ztu->_peers = _z_transport_peer_unicast_slist_push_empty(ztu->_peers);`): capability, 314 B.
- A port listened on again after the open, at its own pace (`listen_again`, `listen_again_at`, `listen_again_pace`, `ports_again_us`, `again_us`, `port_due_again`, `port_pace`): zenoh-pico listens
  on one locator (`src/net/session.c` @ `_Z_ERROR("Multiple listen locators are not supported in zenoh-pico");`)
  and retries it only inside the open (`src/net/session.c` @
  `if (!_z_backoff_sleep(&now, timeout_ms, &sleep_ms)) {`): capability, 731 B. The rest of the
  ports' bodies are the same job as zenoh-pico's accept task and bind, in a larger shape.
- The life's machine (`UnicastLink`, its SCE machine and the dues) is not exempt: zenoh-pico's
  same job is the open's retry over its locators, the reopen task, the add-peers task over the
  pending peers and the lease and keep-alive tasks, 5,459 B; wz's is 6072, +613.
- A cooperative engine's turn is not exempt: zenoh-pico's read task and the executor that steps
  it are 6,696 B; wz's turn, wait and reach 10708, +4012.

So capability and placement are 2540 B, and the target 18,281 + 2540 = 20821 B.

### 8.9 Steps to the target

Each step builds the new body and deletes the old in the lane's branch; the estimates are peer bytes
removed, before measurement.

| step | the structure | deletes | part | estimate |
|---|---|---|---|---:|
| S1R-2, S1R-3 | 8.4 | 8.4 | dial, turn | 150 to 550 |
| S1R-4 | one look at a face's life, the open's and the read's, each reaching the face's place once after the life's look; the walk turns a row with no call of its own (8.10) | the open's copy of the look, `Session::after_look`, `LinkSupervisor::dial_answered_between_steps`, `Session::face_pass`, `FacePass` | turn | 300 to 800 |
| S1R-5 | one wait: its bound the rows' dues alone, a face's next look read once as its row's due, as zenoh-pico's wait iterator walks its peers' sockets; a pass on the kept set the walk's (8.10) | the wait's reading of each face's life (`idle_wait`'s clock closure and `wake_at`), `Timing::idle_wait_after`, `Session::kept_turn` | turn | 300 to 900 |
| S1R-6 | one owner of a port's life, the supervisor: a refusal judged into its next try or its letting go by one body, its pace the life's `RetryPace` kept in the port's row, its next try one word the session's due reads (8.12) | `SessionState::port_refused_at`, `LinkSupervisor::port_pace`, `LinkSupervisor::listen_again_at`, `LinkSupervisor::ports_again_us`, `LinkSupervisor::again_us` | accept | 300 to 700 |
| S1R-7 | one body of a face dialled beside the dial role's, whether it is named by the program or by the endpoints, and the start of the faces dialled beside told by the look, as zenoh-pico's pending peers are one list its add-peers task walks (8.14) | `AddedFaces::dial_added`, `dial_named` (into `dial_face`), `besides_due` (into the look), the trait's `dial_besides` | dial | 50 to 200 |
| S1R-8 | the session's end is the life's `Close` to each face, carried by the session's look as any other input, and a link lost one body where the life and the read's end meet, as `_zp_unicast_failed_result` is | `LinkSupervisor::end_faces`, `keep_dial_only`, `close_turn`; the engine's `let_go_of_rows`, `read_ends`, `drop_recorded_link`, `let_go_link` | end | 400 to 800 |
| S1R-9 | the dues of a link (lease, keep-alive, the handshake's deadline) written by one body, the timers' step, into the link's due word, which every driver reads and nothing else (8.13) | `TransportTimers::next_due_ms`, `read_link_due`, `UnicastTransport::due_ms`, `LinkSession::wake_budget_ms` | machine | 300 to 600 |
| sum | | | | 2,350 to 5,550 |

Read in code (8.10), S1R-4 and S1R-5 take back less than this table first said: the steps sum to
3,050 to 6,850 B of 8.5's 9,816 B of structure. What they leave is named by a step once a reading
finds its copy, not estimated ahead of one.

S1R-8 keeps one path as it is: a face's row is given back through the registry's `let_go_set`,
`FaceRow::give_back` and `forget_peer`, which reset the peer's key aliases and the receive
routes held beside them. The receive lane's tests of a sample after `lose_face`, `remove_face`
and `faces_ended` (no row reached through the face's old route) are S1R-8's regression check.

S1R-4 and S1R-5 meet the read turn's lane (`docs/size/steps/b1-read-turn.md`) and the group
lane's turn (lane `group1-1212`, which keeps `row_turn`'s kind branch): 8.10 says what each
changes in code and 8.11 what a kind's arm of the turn is handed. The rest are clear of both.

### 8.10 S1R-4 and S1R-5 read in code

Read at `14b3bfbf15` (S1R-2 and S1R-3 on `d18e3baac2`), each body's bytes in the three judged
images (`scripts/size-verdict.sh`'s receipts of `8fa2d7438b`'s tree, the same code), nostd /
pdef / api; `-` where the body is inlined into its caller:

| body | nostd | pdef | api | what it holds of the turn |
|---|---:|---:|---:|---|
| `Session::open_links` | 645 | 8,140 | 6,980 | the open: the key gates, the ports, the groups' first steps, a look of its own at the dial role's face, the read until the face opened, the endpoints besides |
| `Session::look` | 1,211 | 2,413 | 2,564 | a read's look at a face's life, under the session's lock |
| `Session::after_look` | 64 | 79 | 83 | the life's next look armed; out of line for its two callers, the open's look and the read's |
| `Session::row_turn` | 931 | 795 | 795 | a row's turn: look, step, look again; a group's row by `group_row_turn`, inlined |
| `Session::face_pass` | 9 | 191 | 169 | a row passed over or turned, with the slot kept across the wait or one taken |
| `Session::pump` | 315 | 4,828 | 4,874 | the read's passes: `pump_wait`, `turn_rows` and `kept_turn` inlined |
| `Session::link_wait` | 1,465 | 3,117 | 3,101 | the wait gathered under the lock: `Timing::idle_wait`, `idle_wait_after` and `LinkSupervisor::idle_wait` inlined |
| `Session::end_pass`, `end_wait` | - | 510, 171 | 510, 171 | the end of a pass's wait: told, the session's entry served, the buffer put back |
| `Session::session_turn` | - | 4,795 | 6,415 | the session's own entry: its bookkeeping, then the accepts, the endpoints besides, the gossip, the router, the jobs |

What of 8.9's S1R-4 and S1R-5 rows the code bears out, and what it does not:

- `turn_rows`, `end_pass` and `session_turn` are each written once and reached from the read's
  pass; none is a copy of another. `session_turn` is large for the work it carries (the accepts,
  the endpoints besides), which S1R-6 and S1R-7 shrink at their bodies. S1R-4 deletes none of
  them, and its estimate is restated below.
- The open holds a second look at the dial role's face beside the read's: its own `DirectIo`,
  its own call of `SessionState::look`, of `dial_answered_between_steps` and of `after_look`,
  its own reading of a life settled with no link and its own arming of a placing owed. That is
  the copy S1R-4 removes.
- The read's look reaches the face's place by number five times after the life's look (the dial
  answered between two steps, the replay owed and the link brought up, the facts of a face at
  rest, the life settled, and, with the router, the link up). S1R-4 reaches it once.
- The wait reckons each face's next look twice: the look arms the row's due at the wake the life
  answers (`after_look`, `arm_life`), and the wait reads it again off every face's life
  (`LinkSupervisor::idle_wait`'s `life.wake_at`, over the clock closure `Timing::idle_wait_after`
  hands it). S1R-5 reads it once, as the row's due.

#### S1R-4: the open's look is the read's look, and the look reaches its place once

1. `Session::look(face, slot, wait, turn)` takes what it looks for as `LookOf`:
   `LookOf::Read(Option<&IdleWait>)`, a read's look telling what its wait found, as now, or
   `LookOf::Open`, the open's, whose input is `LinkInput::Open` and not read off the face
   (`look_input` is not asked). Every other line of the look is the open's as it is the read's:
   the placing owed taken before the lock, the life told, `after_look`'s arming, the facts of a
   face at rest, `carry_look` once the lock is let go of, `dial_opened` stored where the dial
   role's face opened or, with `listen`, settled with no link.
2. `open_links` keeps its two takes of the lock up to `rest_or_require`, lets the lock go, and
   looks at the dial role's face with `LookOf::Open` and a `LinkTurn::unset()` of its own,
   holding the read slot it holds now. A look that ended the session (`turn.ended`) and a read
   of the loop after it that found it ended set one flag, and the open reads why once after the
   loop: why the session ended (`ended_by`) as the open's refusal (`dial_refusal`),
   `OpenError::NoEndpoint` where none was kept.
3. Deleted: the open's `DirectIo`, its `placing` and `lost_joined` locals, its calls of
   `dial_answered_between_steps` and `after_look`, its settled reading and its `arm_life`; the
   loop's own mapping of `ended_by`; `after_look` as a body of its own (one caller left, inlined).
4. The look reads the face's place once after the life's look: one
   `LinkSupervisor::place_mut(&mut core.faces, at)` gives `Looked { between, replays,
   brought_up, rests, settled, up }` (`rests` the place's half of the facts of a face at rest:
   its life idle or closed, no link made and held, no dial under way; `settled` with `listen`;
   `up` with `router`), read before `read_matching` takes the whole state.
   `dial_answered_between_steps` loses its last caller and is deleted with `face_dial`'s use by
   it; `Session::link_up` stays for `route_face`.
5. `face_pass` is folded into `turn_rows`, its one caller, and `FacePass` with it: the row passed
   over (free, a group's without `group`, a face at rest) and the slot chosen (kept across the
   wait for the dial role's face, else `seat_slot`) are the walk's lines. `row_turn` keeps its
   signature and its other callers (the leaders' walk, `step_lent`).

What changes in behaviour, each the read's look's already: an open whose look ended the session
marks the session closed (`end_with_links`) before it returns the refusal, as a read whose look
ended it does; in the form without `listen` and `group` the open's look serves the session's
bookkeeping where the ledger owes it, as that form's every look does; the open's look carries its
turn (`carry_look`: the gets it ended, `tell_faces`) where the open's own carried nothing.

Tests that hold it, run by name: wz-capi-coop `one_face`, `redial_wait`, `dial_in_flight`,
`node_dial`, `ended_session`, `listen` and `faces`; `direct_receive`'s tests of the read's
first look after the open. New: an open whose every endpoint is refused at its look returns the last
refusal and leaves the session closed (red where the open maps no `turn.ended` and returns `Ok`).

Estimate: 300 to 800 B in each image (the open's copy of the look about 150 to 350, the look's
four reaches 100 to 300, `face_pass`'s call where it is a body 20 to 60). The 1,500 to 3,000 B
of 8.9 counted the pass's own bodies, which hold no copy (above).

Measured at `6f784c65fd` against `40ec2df858` (`scripts/size-verdict.sh`): nostd -48 B, pdef
-340 B, api -235 B. By body, pdef: `open_links` -317, `face_pass` -191 (its body gone, `pump`
+61 where the walk holds its lines), `after_look` -79 and `settled_without_link` -40 (inlined
into their one caller), `Session::look` +206 (what the open's look and the one reach add to it).
The look's growth is what keeps the step below its estimate in the images with `listen`.

#### S1R-5: a face's next look is read once, as its row's due

1. `LinkSupervisor::idle_wait` stops reading each face's life: its `now_us` parameter, the
   `read_now` closure and `dial_left_us`'s reading of `life.wake_at` go. Every face's next look is
   the row's life entry, armed by the look that answered it (`after_look` → `arm_life`; a face
   dialled beside the dial role's is armed at once by `hold_dialled`), and so in the rows' dues
   the engine bounds the wait by (`pass_wait_due`, `timers_due_us`). A wait with no entry to wait
   on already sleeps its bound where it has time left, so the bound the row's due set is slept to
   with nothing added. A stack's own timer (`quic`'s `step_due_ms`) stays the wait's to read
   (`stack_left_us`).
2. `Timing::idle_wait_after` folds into `Timing::idle_wait`, its one caller; its `clock_now`
   parameter and clock closure go with the reading they served. `EngineState::idle_wait` reads the
   clock only for the bound of a due, as now.
3. S1R-5b: `kept_turn` folded into `turn_rows`, kept because it measures smaller: a pass the
   kept set served steps the set's faces (`KeptWaits::owns`) in `turn_rows` ahead of the walk,
   which it skips, and both end by one tail (`settle_pass`, the steady reading, `goes_on`,
   `end_pass`). A face the set no longer finds as the pass left it turns the next pass whole, as
   now (`turned_whole`). With one caller left, `end_pass` is inlined into `pump`.

Tests (S1R-5a, and the kept set's for S1R-5b): wz-runtime-coop `faces`' wait tests, the two that handed the wait a clock to
read a dial's next look rewritten to hand it the bound the row gives
(`a_reads_sleep_ends_at_its_bound_to_the_microsecond`,
`a_read_sleeps_its_bound_whatever_its_faces_lives_and_does_not_wait_on_held_input`, and the
first half of `a_wake_beside_the_links_joins_their_wait_and_ends_a_sleep`); wz-capi-coop
`redial_wait`, `dial_in_flight`, `one_face`, `step`, `direct_receive` and `listen_host`. New:
`a_read_while_a_lost_link_waits_to_be_dialled_again_waits_no_longer_than_that` (`threads`):
a read after a refused redial waits no longer than the redial wait (red where the look that met
the refusal arms no next look in the row, the wait then the config's 100 ms).

Estimate: 300 to 900 B in each image (the lives' reading in the wait 150 to 300, the fold of
`idle_wait_after` 20 to 60, `kept_turn`'s copy of the quiet step and of the pass's tail, pdef and
api only, 150 to 500).

Measured, S1R-5a at `f19e2fbd49` against S1R-4's `7a011ec046`, both on `40ec2df858`
(`scripts/size-verdict.sh`): `Session::link_wait` -399 B nostd, -348 B pdef, -448 B api, no
other body moved. S1R-5b at `0c68c9e083` against `f19e2fbd49`: nostd 0, pdef -374
(`end_pass` -510 inlined, `pump` +136), api -513 (`end_pass` -510, `pump` -3). The tip
against `40ec2df858` is nostd -447, pdef -1,062, api -1,196.

### 8.11 The row's one turn: what a kind's arm is handed

The boundary agreed with the group lane (`docs/size/steps/group-face-kind.md` 8): S1R-4 keeps
`row_turn`'s kind branch at its head as it is, one call of `group_row_turn` for a group's row,
since three other callers keep `group_row_turn` (`first_group_steps`, the read team's owner
pass `own_pass` and the leaders' pass `lead`); GK2 replaces the branch with the group's arm once
GK3 and GK2 have taken those callers, under this contract, which is the face's arm's today:

1. The caller (`turn_rows`) holds the row's read slot (the one kept across the wait, or
   `seat_slot`) and hands the row its `RowWalk` (the wait found and not told, the reading of the
   last row turned, the time the wait made no wait for, the bound of a burst), the pass's
   `QuietPass` where it read the clock with nothing held, and the turn `LinkTurn` a look writes.
2. The turn is: a first look (a face's unless the pass is quiet and its life not due; a group's
   always), nothing more where it ended the session (`turn.ended`), the step of the row's pump (a
   face's `walk`, a group's `group_step`), and a second look where the step left the life due or
   its session ended. One `FaceStep` answers it; `None` once the session closed.
3. Every look takes its holds in one order: the read slot (held by the caller), the row's send
   place where the last look left a change of the row's send half owed, then the session's lock. A
   look that finds such a change owed under the lock does not let the lock go to take the place: it
   owes it (`places_first`) and arms the row's life at once, so the turn's second look, or the next
   pass's first, takes the place first (`Session::owe_placing`, `hold_for_placing`). The group's
   look takes its holds in the same order and does not let the lock go to take them again.
4. What the step came to is the second look's to read: a face's step leaves its link's end in the
   slot (`end_cause_of`, `closed_whole_of`), which the look reads (`end_closed_facts`); a group's
   step answers whether its session ended, which the look takes as its `after` and closes the link
   under the send place.
5. A look that answers `None` found the session closed (a face's: `live()` gave none; a group's:
   after `leave_group_row`), and the walk ends the pass with `SessionClosed`.

Where both lanes write one body (`Session::look`, `Session::row_turn`, `open_links`, whose group
block GK3 changes), the lane that lands second merges onto the first.

### 8.12 S1R-6 read in code: a port stays a row of its own

Read at `7f665a0f70`. The bodies of a port's life in the images that listen (pdef / api; nostd
listens on nothing): `TransportState::listen_row` 2,153 / 1,626 (the endpoint parsed, the stack
asked to listen: the one body that opens a port, at the open and after it),
`SessionState::port_refused_at` 461 / 452, `LinkSupervisor::ports_again_us` 311 / 300,
`SessionState::listen_again_pace` 249 / 249 (shared with a group's retry); `keep_listener`,
`accept_at`, `port_pace`, `listen_again_at` and `port_due_again` are inlined into their callers.

8.9's first reading of S1R-6, a port as a place of the face table whose life listens, is not
taken: a place of the face table holds what a face's link reads and writes through (its read
half, its pump's place, its buffers, laid out per place by the open's plan), which a port uses
none of, so each port would cost the RAM of a face, and every pass's walk would turn it. A port
keeps its row (`PortRow`, its bytes `ListenRows::ROW_BYTES`); what is copied is the life around
it, the pace and the next try, which the engine and the supervisor each hold half of.

The owner of each part, after the step:

- `wz-session-core`: nothing changes. `RetryPace` is the one pace, a dial's backoff and a port's
  next try both read `next_wait_us`.
- `wz-runtime-coop`, `LinkSupervisor` (`faces.rs`): the port's whole life. One body,
  `port_refused(row, next) -> bool`, takes a refusal of the network: `next` reads the pace the
  port's row keeps (`None` for its first refusal) into the next try, the port kept to be listened
  on again then (`true`), or its row made free once the pace is over (`false`). The ports' next try is one word (`ports_again_at`), written by each change of a
  port's row, which the session's due and `port_due_again` read with no scan of the rows.
- `wz-capi-coop`, the engine (`engine.rs`): the pace's rule, `OpenPersistence::listen_next`
  (what was `listen_again_pace`, the one body a port's and a group's retry read, now the
  persistence's own so the supervisor's body can read it under the engine's borrow), and the
  session judged without a port let go of (`judge_ports`, `rest_or_end`, `goes_on_without`),
  nothing of the port's state. `port_refused` hands the supervisor a refusal of the network and
  judges where the port was let go of; `listen_behind` and `listen_again` call the same body.
- `wz-runtime-coop`, `transport/state.rs`: nothing changes; `listen_row` stays the one body
  that opens a port.

Deleted: `SessionState::port_refused_at`, `LinkSupervisor::port_pace`,
`LinkSupervisor::listen_again_at` (both into `port_refused`), `LinkSupervisor::ports_again_us`
and `again_us` (into the word). No change in behaviour: each refusal is paced, let go of and
judged as now.

Tests: wz-capi-coop `app_listen` and `dial_set` (a port refused at the open and after it,
listened on again at its pace, let go of once the pace is over), and wz-runtime-coop `faces`'
port tests, those that set a port's pace through `listen_again_at` rewritten through
`port_refused`. New: `a_ports_next_try_is_written_by_every_change_of_its_row`, the word read
after a first refusal, a port listened on again, a later refusal (its pace read back), the port
let go of, and (`listen-in-background`) a port kept apart and the rows cleared with the links;
seen red at `4589eb8b94`, where only the letting go wrote the word.

Estimate: 300 to 700 B in pdef and api (`port_refused_at` and `ports_again_us` gone, less the one
body that takes their place), nostd 0.

### 8.13 S1R-9 read in code: one writer of a link's due

Read at `f0e0707a7e`. A link's due had two writers: the timers' step
(`TransportTimers::fire_due`), which judges the deadlines and holds the next in the link's due
word, and the drivers' reader (`TransportTimers::next_due_ms`), which, in a handshake or on a
word left to be read anew, read the lease's and the keep-alive's stamps again
(`read_link_due`) and held what it read. Each driver of a link called that reader through a
body of its own: the cooperative pump's `LinkSession::due_ms` and `wake_budget_ms`, the
thread's `UnicastTransport::due_ms`, the async task's `FacePump::wait_ms`.

The owner of each part, after the step:

- `wz-session-core`, `TransportTimers::fire_due`: the one writer. It reads the deadlines and
  holds the first instant the next is to be judged; in a handshake that is the earlier of the
  link's dues and the handshake's deadline, which a state seen for the first time arms there.
- `wz-session-core`, `transport_timers::due_ms`: the one reader, the word and the application
  layer's wake, writing nothing. A word to be read anew (re-armed by a receipt, a write or a
  duty changed) is due at once, which the next step reads; a word whose read is under way
  (`DUE_READING`) is the step's that holds it, not a waiter's: `due_word::wait_value` reads it
  as no due, so a wait over it neither ends at once nor spins.
- The drivers (`wz-runtime-coop` `session_drive`, `wz-runtime-tokio` `face_pump`): the wait,
  read from `due_ms`, and nothing of the deadlines.

Deleted: `TransportTimers::next_due_ms` and `read_link_due` (the second writer),
`UnicastTransport::due_ms` and `LinkSession::wake_budget_ms` (copies of the reader). No new
field: the word is the one the step already held, so RAM is unchanged. One change in behaviour:
a link whose due was re-armed is due at once and served by one step more, which reads it, where
the reader read it in place.

Tests: wz-session-core `due_word`'s
`a_wait_over_a_due_being_read_ends_at_once_at_most_once` (a wait over a word being read, read
ten times, ends at once at most once), and `session_actions`' `link_stamps` tests
`a_step_in_a_handshake_holds_its_bound_in_the_links_word` (a step in a handshake holds its
deadline) and `a_rearmed_due_is_read_by_the_next_step_and_by_no_reader` (the reader writes
nothing, the next step does); all three seen red at `6085d75314`. The drivers' tests of the
wait (`session_drive::wake_budget_tests`, the engine's `step`, `lease` and `keep_alive`
tests) read the due after a step.

Estimate: 300 to 600 B in each image (`next_due_ms` and its copies gone; the reader one load).

### 8.14 S1R-7 read in code: one dial beside, started by the look

Read at `3d409f8963`. A face dialled beside the dial role's had two bodies, each a copy of the
same walk (the faces counted, a place found, the read's row made, the dial begun, the face
placed, its dial put, its life opened): `AddedFaces::dial_added` for an endpoint of the
session's own (`DialSet::Every`) and `AddedFaces::dial_named` for one named apart (the
program's `attach_face`, the gossip). Each was compiled once per pair of closures its callers
handed it. When the endpoints besides the dial role's were owed their faces was read by
`besides_due`, which looked at the dial role's life through the face table at every serve of
the session's entry and at every reading of the session's quiet due.

After the step:

- `AddedFaces::dial_face(Beside, ..)`: the one body. `Beside::Row` is an endpoint of the
  session's own, its life walking the session's endpoints from its row while what is left of the
  dial role's retry lasts, a dial refused at once its first try where the retry lasts;
  `Beside::Named` is one named apart, dialled once, a dial refused at once refusing the face.
  `Session::dial_face` is its one caller, so the body is compiled once.
- `Besides::Due`: written by the look at the dial role's face, the one place its life moves
  (`Besides::look_at`): owed now while that face is up or held, owed once again where it fell
  back before they were dialled. The session's entry and its quiet due compare the variant;
  `besides_dialled` turns it into `Dialled` and hands `Session::dial_besides` the row the dial
  role's face settled on and the retry left, read off its life once.

Deleted: `AddedFaces::dial_added`, `dial_named`, `besides_due` and the trait's
`dial_besides` (its walk is `Session::dial_besides`'s). One change in behaviour: a face named
apart whose place is not made after its dial was begun is refused, where it was counted as
dialled. No RAM: `Due` holds nothing. A name dialled apart is borrowed until the face's dial
copies it, so `Beside` is two words and a tag, not a locator's length.

Tests: wz-capi-coop `faces_added`'s
`the_look_owes_the_besides_their_faces_while_the_dial_role_is_settled` (the look's transitions,
the refused cases of a session whose endpoints were dialled or are alternatives), and the
existing `dial_set`, `one_face`, `node_dial`, `dial_in_flight`, `face_rejoin`,
`multilink_join`, `router_role` and gossip tests of both kinds of dial. No red: the step moves no
behaviour a test can reach but the place not made, which no test can make.

### 8.15 S1R-8: a close reaches each face through its life

Read at `616689322f`. The close told each face's life `Close` and read none of what it answered
(`LinkSupervisor::end_faces`): the life asked to let go of the dial or the link, and the end let
go of every face alike. An established link the close ended was lost by no body: its room and
the legs of its gets went with the whole table (`forget_all`, `faces_ended`), and what its
peer declared stayed in the tables.

After the step:

- The source (`sources/session/unicast_link.scxml`): `Up`'s `link.close` asks `lose_link`
  before `let_go`. The other states' close is unchanged: no link is held there, or it was let
  go of on the way in.
- `SessionState::close_face`: the one way a close reaches a life, carrying `LoseIo::lose` then
  `LetGoIo::let_go` as the life answers. `LoseIo` is shared with the look (`FaceIo: LoseIo`);
  `LetGoIo` is the close's alone, so neither I/O carries a method it never reaches.
- The end: `tell_end` tells every peer and drains the closes side by side, then each place's
  life is closed through `EndIo`, whose loss is `lose_face_link`, the read's loss's body: the
  link is left in its place for the let-go, nothing is written, and no loss is counted or logged,
  as the close is the program's (a read counts and logs its own, `note_link_lost`, and lets its
  link go after). A group's link is its group's to let go of, which no unicast life names.
- The watchers of the faces end before the links (`FacePlane::close`), as zenoh's close takes
  its listeners of transports and links before it closes a transport and zenoh-pico's clears
  them before its transport goes: a close tells no watcher a departure.
- A close from a callback of a read's step: the close lets go of every link whose slot it can
  take under the seat, and passes over one a step holds; that read lets go of its rows by the
  same body once its step is done (`Session::let_go_links`, from `read_ends` and
  `let_go_link`).

Tests: wz-session-core `link_life`'s `a_close_lets_go_of_a_dial_or_a_link_and_closes` (a close of
an established link loses it) and
`the_close_of_a_face_loses_an_established_link_before_it_lets_go`; `face_plane`'s
`the_close_stops_every_watcher_and_hands_back_their_sinks`; wz-capi-coop `faces`'
`the_close_of_two_faces_tells_no_watcher_writes_nothing_after_and_holds_no_link`, `group`'s
`a_close_leaves_no_link_in_the_table_and_its_group_left` and `close_tells`' one-face table.

### 8.16 S1R-8b: a close is each row's look at its life

After S1R-8 the close closed every life under its lock through an I/O of its own (`EndIo`), and
let go of each row's link after, under the row's slot: two bodies for one end, and the loss's
body reached from two callers. After this step a row's close is the one body, under the row's
slot, as a read's look is:

- Under the session's lock, once: the groups leave, every peer is told and the closes drained,
  and each wire is ended (`LinkSupervisor::tell_end`: a table of one face's own end tells its
  peer there). `EngineHalf::released` is set in the same hold of the lock.
- The lock is let go of. Under the reader's seat, each row's slot is taken, then the lock
  (`Session::close_row`): where `released` is set, the life is looked at with
  `LinkInput::Close` through the look every input takes (`SessionState::look`, whose carry now
  carries the let-go: `FaceIo: LoseIo + LetGoIo`, and `close_face` is gone) with the read's
  I/O (`DirectIo`): its loss is the read's loss's body, with no loss counted or logged, and
  its let-go lets go of the dial under way and the record's link; the place goes with it
  (`FacePlaces::let_go_place`, in place of `keep_dial_only`). What is left of the row's
  parts goes under the same lock (`DirectFace::let_go`), or, where a link that joined another
  row's face goes under that face's place (`wz_joins_apart`), with the lock let go of.
- A group's tables go with its group (`Registry::group_ended`, from `drop_groups`), not with
  the whole table.
- The engine's drop closes a session never closed the same way: the drain, then each row's
  close.

The order that keeps the window between the drain and the rows' closes safe:

1. `closed` is set before the close takes the lock, so no read looks at a life from then on
   (`Session::live` answers none), and a read that ends reads the session closed and closes
   the rows it can take (`read_ends`).
2. `released` is set under the lock the drain is made under, before that lock is let go of.
   A row's close reads it under the lock, so a read in the window closes a life only once the
   peers were told, and the loss it carries out is no loss of the peer's: it is not counted.
   Set after the lock is let go of, a read in the window would leave the life open and the
   close's pass would find it; set by no one, no life would close.
3. A life closed is `Closed`, a final state: a second `Close` answers nothing, so a row
   closed by a read and again by the close's pass ends once.

Test: wz-capi-coop `faces`'
`a_read_between_the_drain_and_the_rows_close_ends_each_link_once_and_counts_no_loss` makes the
read in that window (`Takes::close_window`): it finds the session closed with both links held
and closes both rows; each link is lost once (`Takes::links_lost_by_lives`), none counted
(`Takes::losses_noted`), and nothing is written on either link.

A close that finds the reader's seat taken by a reader of another thread cannot close the rows
there. The reader closes them as it stands up instead of leaving them to the engine's drop:

4. A reader that stands up reads `closed` (Acquire) and, where it is set, closes the rows
   (`Session::hand_over_close`, at the stand-up of a read, of a driven reader's wait and of a
   wait's due). The close sets `closed` (Release) before it takes the lock it drains under and
   sets `released` under, and then tries the seat, whose mark is read and cleared under that
   lock: either the close finds the seat free and closes the rows itself, or the reader stood
   up after the close's try and reads the session closed and its links drained. No mark of its
   own is kept: a row closed already is closed again to no effect, as a read's end on a closed
   session (`read_ends`) closes it again. The read task stops before the close tries the seat,
   and a close from inside a read is that read's to finish.

Test: wz-capi-coop `faces`'
`a_close_that_finds_the_seat_taken_leaves_the_rows_to_the_reader_as_it_stands_up` holds the
seat on another thread while the close runs: the close leaves both links held, and the reader's
stand-up closes both rows, each link lost once, no loss counted, nothing written.
