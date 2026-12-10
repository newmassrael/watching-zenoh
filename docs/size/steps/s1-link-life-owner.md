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
- the look's own lines, 555 B, and the reads of the link (`read_link`, `EndFlags::over`,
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
