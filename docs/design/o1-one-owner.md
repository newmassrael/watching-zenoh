# One owner: the session's state held by one turn, every door handed to it (design O1)

Status: design, fixed before code. Nothing below is built. Figures marked [measured] are read from
the size ledger's explain of the twin `pico-api-coop-nostd` at `8e0b3c7fac` (the Linux twin of the
Windows release library, `scripts/lib/size_ledger_gate.py` @ `twin_case("pico-api-windows-x64", ledger_ids) == "pico-api-coop-nostd"`);
figures marked [estimate] are this note's and are what the steps are measured against, not
results. Line numbers are those of `c8549f339c`.

This note takes up rows C1 and C2 of `docs/design/api-one-body-per-job.md` 3.3 and replaces the
end state of `docs/design/d6-one-lock.md` 4.3 (three holders: the session's lock, a face's send
lock, the reader's seat) with one holder. D6's monitor, its raw lock and its one-lock form are what
this note builds on.

## 1. Readings

The system job, the twin [measured]:

| job | wz | zenoh-pico | ceiling |
|---|---:|---:|---:|
| system | 18,169 | 4,399 | 25,954 |
| tasks | 24,799 | 10,531 | |

The system job's owners [measured] (bytes / bodies whose lines it owns):

| owner | bytes | bodies | the bodies that carry most of it |
|---|---:|---:|---|
| `wz_host_sync` | 4,357 | 163 | `start_reader` 235, `lock_contended` 156, `open_links` 115, `stop_reader` 115, `wait_until` 107, `publish` 100, `close` 94 |
| `wz_session_core::runtime_cell` | 3,562 | 122 | `write_leg` 233, `GroupStep::read_one`'s closure 186, `send_final_reserved` 128, `pump` 126, `dispatch_network_message_in` 121 |
| `wz_cdylib_runtime` | 3,154 | 110 | `reported_at` 1,055 (the panic report), the C heap's shims |
| `wz_host_sync::in_place` | 1,813 | 123 | `tell_faces` 72, `publish` 63, `held_window` 56, `look` 55, `run` 54 |
| `wz_host_sync::unix` | 1,037 | 45 | `sleep_us` 125, `futex::wait` 111, the clocks |
| `portable_atomic` (both rows) | 1,079 | 63 | `put_on_faces` 94, `close` 67, `write_leg` 42, `group_leg_held` 39 |
| `wz_capi_pico::os::unix` | 869 | 24 | the C API's platform doors at parity with `system.c` |
| `alloc::sync`, `core::sync` | 197 | 20 | `Arc`'s count |

Each body carries about 30 B of the job: a take's call and its test, a guard's release, an atomic
read-modify-write. The takes are calls already (`crates/wz-host-sync/src/lib.rs:256` `lock`,
`:386` `unlock`, `crates/wz-host-sync/src/in_place.rs:120`, all `#[inline(never)]`), so moving them
out of line again gives nothing back (`api-one-body-per-job.md` 3.7). What is left is the NUMBER of
places that take a lock or touch an atomic, and that number is set by how many holders the state
has.

The twin's sends [measured], the bodies of the form in which a face's send lock is a second holder
(`wz_plans`, `wz_face_places`): `put_on_faces` 6,215, `tell_faces` 4,009, `write_leg` 3,864,
`write_plan` 1,942, `legs_unheld`'s closure 316, `group_leg_held` 200. They sit in the sessions
job, not in the system job, and are part of what one holder deletes (5, O3).

The tasks job holds no two bodies that do one job (read 2026-12-07, body by body: `drive`,
`transport::state`, `driver_loop`, `session_drive`, `faces`); its gap to zenoh-pico is the reactor's
gather, the second link's tie rule, fragment staging and the lease and keep-alive deadlines, not a
copy. What one holder takes from it is the read slots' and the seat's holds (3.2, 3.3).

## 2. zenoh-pico, read to the line

- **The lock bodies.** One call into pthread each: `src/system/unix/system.c:136` `_z_mutex_lock`,
  `:140` `_z_mutex_unlock`, `:138` `_z_mutex_try_lock`, `:175` `_z_condvar_wait`.
- **The tasks have one owner.** The background executor runs every task (the read, the lease) with
  its mutex held: `src/runtime/background_executor.c:56` takes it, `:69` `_z_executor_spin` runs
  inside it, `:76` lets it go only while it waits for the next wake-up. A call that needs the
  executor counts itself in (`:32` `_z_atomic_size_fetch_add(&be->_waiters, 1, ...)`) and takes the
  same mutex (`:33`); the executor, finding waiters, waits on its condition until they are done
  (`:58` to `:64`). That is ownership handed over by suspension: one holder of the tasks at a time.
- **The session's tables have a second lock.** `include/zenoh-pico/net/session.h:123`
  `_mutex_inner` and `:124` `_mutex_transport`. A put to the session's own subscribers takes it,
  copies what it delivers and lets it go before it calls (`src/session/subscription.c:317`, `:325`),
  so the callback runs on the thread that put.
- **Without threads there is no lock.** `include/zenoh-pico/session/utils.h` @
  `static inline void _z_session_mutex_unlock(_z_session_t *zn) { _ZP_UNUSED(zn); }`.

So zenoh-pico has one owner for its tasks and a lock for its tables, and its system job is small
because a take is one call into the C library: a transport's values are under its peer lock and
its transmit lock (`include/zenoh-pico/transport/transport.h` @ `_z_mutex_t _mutex_tx;`), and no
value carries a lock or an atomic of its own.

## 3. wz's holders today

`crates/wz-capi-coop/build.rs` states the forms. On a POSIX or Windows host with `threads` (the
twin and the Windows DLL) the form is face locks (`crates/wz-capi-coop/src/form.rs:124`
`type SessionLock = Confined<UnderFaceLocks>;`); on an image, or a host built with
`WZ_COOP_VALUE_LOCKS=off`, it is the one-lock form (`build.rs:204` `wz_one_lock`, `form.rs:131`); a
build without `threads` is one thread (`form.rs:159`). In the face-lock form the session's state
has four kinds of holder, and the lines of each are the system job's.

### 3.1 The session's lock

`crates/wz-capi-coop/src/engine.rs:3651` `struct CoreLock` (the state beside a
`SessionMutex<()>`, a condition, the filters' verdicts and the session's due). Every door takes it
through `CoopEngine::live` (`engine.rs:14762`, out of line) or through `planned`, `planned_with`,
`planned_whole`, `unreleased`, `live_or_unreleased`. The takes, 156 by `live` and 31 by the others:

| file | takes by `live` | lines |
|---|---:|---|
| `engine.rs` | 96 | 12564, 13943, 13969, 13991, 14017, 14045, 14058, 14076, 14086, 14159, 14173, 14192, 14217, 14237, 14263, 14288, 14299, 14528, 14697, 14813, 14886, 14914, 14984, 14991, 15023, 15040, 15119, 15127, 15178, 15367, 15632, 15673, 15893, 16603, 16697, 16808, 16851, 16921, 17009, 17425, 18250, 18423, 19005, 19059, 19157, 19176, 19434, 19777, 19975, 20342, 20351, 20546, 20610, 20628, 20645, 20755, 20770, 20782, 20886, 20905, 20994, 21002, 21029, 21055, 21182, 21196, 21213, 21227, 21324, 21384, 21410, 21456, 21482, 21966, 21972, 22005, 22078, 22090, 22114, 22156, 22288, 22309, 22409, 22459, 22481, 22488, 22501, 22522, 22601, 22628, 22735, 22778, 22931, 22943, 22959, 22982 |
| `engine/direct.rs` | 30 | 5695, 5702, 6284, 7543, 7612, 8263, 8365, 8604, 8715, 9020, 9310, 9330, 9462, 9519, 9686, 9891, 10422, 10485, 10538, 10656, 10667, 10752, 11127, 11683, 11710, 11886, 12062, 12298, 12432, 12506 |
| `engine/router_role.rs` | 14 | 1071, 1094, 1195, 1503, 1530, 1605, 1623, 1713, 1746, 1768, 1787, 1845, 1970, 2274 |
| `engine/pinned.rs` | 4 | 266, 342, 370, 629 |
| `engine/gossip.rs` | 4 | 262, 287, 295, 348 |
| `engine/faces_added.rs` | 3 | 501, 539, 570 |
| `engine/room_wait.rs` | 2 | 97, 127 |
| `engine/published.rs` | 2 | 211, 230 |
| `engine/queries.rs` | 1 | 178 |

| file | takes by `planned*`, `unreleased` | lines |
|---|---:|---|
| `engine.rs` | 23 | 14817, 14834, 14860, 15233, 15429, 17667, 17675, 17770, 18145, 18171, 18455, 18678, 19508, 19591, 19648, 19690, 19809, 20540, 20592, 20603, 21097, 21503, 21790 |
| `engine/lease_turn.rs` | 3 | 138, 186, 226 |
| `engine/router_role.rs` | 2 | 1809, 1822 |
| `engine/direct.rs` | 2 | 10628, 10704 |
| `engine/gossip.rs` | 1 | 327 |

### 3.2 The reader's seat and the read slots

The seat, `crates/wz-capi-coop/src/engine/seat.rs:51` `SeatMark` under the session's lock, and its
condition; sat at `direct.rs` 5749, 5835, 6314, 6424, 6902, 8394, 9449, 9603, 12137, 12578 and
`engine.rs` 22904, 22913, 22918. The read slots of each face (`direct.rs:4347` `hold_slot`,
`:4403` `try_slot`), held where the read steps a face with no session's lock held
(`direct.rs` @ `// Such a read reaches a face's values with no session's lock held`). Leaders and
followers on the seat (`concurrent-reads`, `wz_leaders`): `engine/leader_seat.rs` (its own
`Mutex<SeatMark>` and `Condvar` at 326, 327), `direct.rs` 120, 2676, 2908, 5849, 5867, 6323, 6443,
6731, 6877; the read team's owners (`read-team`): `engine/owners.rs` (its locks at 1439 to 1492).

### 3.3 A face's send place

`crates/wz-runtime-coop/src/sync.rs:1137` `FacePlace`, `:1207` `try_lend`;
`crates/wz-runtime-coop/src/faces.rs:750` `try_lend`, `:814` `hold_for_placing`;
`crates/wz-session-core/src/face_table.rs:53`. Taken in `direct.rs` at 1688, 3730, 4147, 4293, 4309,
4403, 4571, 5542, 5973, 6101, 6357, 6699, 6766, 7779, 7781, 7813, 7817, 7856, 8398, 8567, 8668,
8713, 9016, 9309, 9452, 9457, 10065, 10476, 10483, 11381, 11496, 11628, 11764, 12077, 12333, 12543,
12567, 12585, 12589, 12628, 12729 (41 sites). The plan that exists because a writer may stand behind
the session's lock (`wz_plans`, `build.rs:244`): `engine/plan.rs:443` `PlanRoom` with its own
`Mutex<u64>` and `Condvar` (449, 450), written at `direct.rs` 10692, 10743, 10772, 10780, 10788,
12458, 12920, `engine.rs` 13449, 13564, `engine/replay.rs:3269`. A blocking send's wait with
nothing held (`engine/room_wait.rs`), and the marks of droppable sends behind it
(`wz_behind_waiters`, `build.rs:260`).

### 3.4 Values read with no holder

- The session's due, read by the read task with nothing held: `direct.rs:2073` `SessionDue`, used
  at `direct.rs` 2087, 7441, 7501, 7518, 7901, 8082, 8587 and `engine.rs` 3648, 3665, 3739, 6875,
  11275, 11389, 13025.
- The write filters' verdicts, read by a put with nothing held: `engine.rs` 3647, 17452, 20129.
- The runtime's cells (`crates/wz-session-core/src/runtime_cell.rs`: `FlagCell`, `WordCell`,
  `CountCell`, the atomic impls at 83, 118, 153, 194 beside the `Cell` ones at 101, 135, 232),
  named at 294 lines of the session core: `transport_tx.rs` 65, `session_actions.rs` 46, `row_link.rs` 38, `multicast_rx.rs` 27, `group_step.rs` 21, `runtime_cell.rs` 15, `multicast_dispatch.rs` 13, `byte_cells.rs` 10, `due_word.rs` 9, `session_timers.rs` 9, `link_facts.rs` 7, `sn.rs` 5, `send_gate.rs` 5, `send_place.rs` 5, `link_intent.rs` 4, `face_read.rs` 4, `owned_row.rs` 3, `peer_rx.rs` 3, `link.rs` 3, `lib.rs` 1, `transport_tx/link_place.rs` 1.
- The deliveries' owner word and places (`engine/deliveries.rs:194` `places: [AtomicUsize; PLACES]`,
  `:57`), and its list under a lock (`:199`, `:204`, `:239`, `:240`).
- The query and face planes' pending flags (`crates/wz-session-core/src/plane_lock.rs:19`
  `LockFamily`, `:76` `Queued`), used in `face_plane.rs`, `query_plane.rs`, `session_state.rs` 318,
  509, 520 and `engine.rs` 9077, 9104.

### 3.5 Side tables with a lock of their own

`engine.rs` 2758 `handed`, 2856 `reader`, 2864 `reader_ended`, 2888 `cache`, 4065 `rooms`;
`engine/published.rs` 64, 65; `engine/decl_watch.rs` 224, 509; `engine/told.rs:609`;
`engine/lease_task.rs` 37, 44, 45; `engine/router_role.rs` 166 to 209 and 564; `time_base.rs:57`.

### 3.6 Locks that stay

What the program owns and zenoh-pico has as a lock too: `z_mutex_*`, `z_condvar_*`, the
channels (`crates/wz-capi-pico/src/placed_channel.rs:312`, `:313`), a cancellation token
(`crates/wz-capi-port/src/cancellation.rs:114`, `:115`); the process's own statics (the TLS
libraries' tables, `crates/wz-capi-pico/src/supervision.rs:95`, `snapshot.rs:109`, `scout.rs:159`).
They are not the session's state and keep their locks.

## 4. The structure

Sources:

1. **One owner of mutable state** (Rust's `&mut`: one holder at a time, checked at build; the
   reactor, Schmidt, "Reactor", Pattern Languages of Program Design, 1995: one thread
   demultiplexes the events and dispatches them).
2. **Flat combining** (Hendler, Incze, Shavit, Tzafrir, "Flat Combining and the
   Synchronization-Parallelism Tradeoff", SPAA 2010): a thread that finds the owner busy publishes
   its operation in a record and waits; the thread that holds the owner runs the published
   operations before it lets go. An uncontended call runs on its own thread at the cost of one
   compare-exchange to take and one to let go.
3. **The monitor** (Hoare 1974; Lampson and Redell 1980) for what a caller waits for, as D6 4.2.

### 4.1 The turn

A session has ONE turn: a word (`Turn`) and the state beside it (`StateCell<Core>`, as today). The
state is reached only by a `&mut Core` handed to a closure inside a turn:

```
Turn::run(&self, op: impl FnOnce(&mut Core) -> R) -> Option<R>     // None once the session closed
   free -> held            : run op here, then the records posted meanwhile, then let go
   held                    : post a record, wait on it, read its answer
   let go                  : held -> free, unless records were posted: run them first
```

Every door is one `run` with one closure: the door's lines become the closure's body and its
take is the one call of `run`. There is no other way to the state: no guard type a door holds, no
`LiveCore`, no `planned*`. `run` is the only body that touches the word (`#[inline(never)]`, one
copy per session type).

### 4.2 A build of one thread (no `threads`)

The turn is the `Flag` (D6 4.1): `run` sets it, calls `op`, clears it. A `run` while it is set
is a call from inside a turn, which no door makes (a callback runs outside the turn, 4.4); a debug
build fails at once, a release build calls nothing. No record, no list, no atomic. This is the
one-thread form of today with the seat's flag gone (the seat is the turn, 4.5).

### 4.3 A build of several threads (`threads`)

The word holds `FREE`, `HELD`, and, while held, the head of a list of posted records:

- **Take**: a compare-exchange of `FREE` to `HELD`. Won: run `op` on this thread.
- **Post**: lost, the word is held: write a `Record` in this caller's own frame (the operation as a
  `&mut dyn FnMut(&mut Core)`, its answer's place, a state word, the next record) and push it onto
  the word's list with a compare-exchange (a Treiber push). Wait on the record's state word (the
  host's address wait: `futex` on Linux, `WaitOnAddress` on Windows; on an image the kernel's
  semaphore, D6 4.1.1) until it reads `DONE`. Read the answer from the record.
- **Let go**: swap the list out of the word, run each record in the order posted (the list
  reversed), mark each `DONE` and wake its waiter; then a compare-exchange of `HELD` (no list) to
  `FREE`. A failure means records were posted meanwhile: run them and try again.
- **No heap after open.** A record lives in its caller's frame for as long as the caller waits, and
  the caller does not return before `DONE`. Nothing is reserved at the open, and there is no
  capacity to exceed: as many records as threads call at once.
- **Answers and errors** come back in the record. A panic while running another caller's record
  aborts the process (a guard over each record's run), so no caller waits on a holder that is
  gone; a panic in a door aborts at the C boundary today (`crates/Cargo.toml` @
  `# a panic aborts at the C boundary too, as no ABI door catches one`).

### 4.4 Callbacks and deliveries follow the call that caused them

A callback never runs inside a turn (decision D8, `engine.rs` module doc). What an operation
delivers is queued as owned values, as today, tagged with the record that made it. After `DONE`,
the POSTER hands out its own deliveries on its own thread, so a put to the session's own
subscribers calls them on the putting thread whichever thread ran the turn, as zenoh-pico does
(2). What the read made is handed out by the reader after it lets go. A callback that calls its
session takes or posts as any caller does. `engine/deliveries.rs`' owner word, places and list
(3.4) go: whether a thread is inside a delivery is a field of its own frame's record or of the
reader's pass.

### 4.5 The reader is the holder of a turn

- The read task takes the turn for each pass and lets it go across its wait for input, as zenoh-pico's
  executor does (2). Between two faces' steps it runs the records posted meanwhile, so a caller
  waits at most one face's step, not the whole pass.
- A caller that finds the turn free while the reader waits runs its own operation; nothing wakes
  the reader for it. An operation that changes what the reader waits for (a new face, a nearer due)
  writes it under the turn, and the reader reads it when it next holds the turn; where the wait must
  end at once (a close, a new link), the operation rings the reader's wake (`FdWake`, D8), as today.
- The seat is the turn: a read is the reader while it holds the turn. A read that finds the turn
  held by another read posts nothing and answers at once, as D6 4.2.1 rules. `seat.rs`, the read
  slots, `leader_seat.rs` and the deliveries' places go.
- The read team (`read-team`, `engine/owners.rs`): an owner thread steps a face by taking that face's
  session's turn, or, if the turn is held, by posting the step as a record. The team's parallelism
  across sessions stays; its parallelism across the faces of ONE session goes (6).

### 4.6 Sends never wait inside a turn

A send is written inside the turn by a try of its link's room (`RoomAsk::Tries` today). A send that
may be dropped and finds no room is dropped, as today. A send that may not be dropped and finds no
room is left owed in its face's row with its record, which the caller keeps waiting on; the
reader's wait gathers the face's room (`write` interest, as `room_wait.rs` gathers it today), and
the turn that finds room writes what is owed in the order owed and marks each record `DONE`. A send
past its deadline is ended the same way. This replaces `room_wait.rs`' wait with nothing held,
`wz_behind_waiters`' marks, the face's send place as a lock, and the plan: a send is decided and
written in one turn, so nothing is decided under one hold and written under another.

### 4.7 One holder per value

With one turn, every value of the session has one holder. `FlagCell`, `WordCell`, `CountCell` are
`Cell`s in every build; their atomic impls (`runtime_cell.rs` 83, 118, 153, 194) and the
`portable_atomic` they pull leave the engine. `SessionDue` and the filters' verdicts are fields read
inside the turn. The side tables of 3.5 are fields of `Core`. `plane_lock`'s `Queued` is a field
too. What stays atomic: the turn's word, a record's state word, the reader's wake, and `Arc`'s
count where D8 keeps `Arc`.

The forms collapse to two, one per value of `threads`: `UnderFaceLocks` and the cfgs `wz_face_places`,
`wz_one_send_place`, `wz_transmit_hold`, `wz_plans`, `wz_finals_kept`, `wz_leaders`,
`wz_joins_apart`, `wz_dial_alone`, `wz_behind_waiters` and `wz_one_lock` itself go, with
`WZ_COOP_VALUE_LOCKS` (build.rs 200 to 266). The features `face-send-places` and `transmit-hold` lose their meaning. `concurrent-reads` is a
behaviour the Windows release carries, off until a session's policy turns it on
(`scripts/lib/pico_windows_package.py` @ `RELEASE_BEHAVIOURS = (`): reads from several threads
step different faces of one session side by side. One turn per session cannot keep that; Q1 (11)
asks which form keeps it.

## 5. Steps

Each step builds in every form, deletes what it replaces in the same series, adds the tests named,
and does not raise the twin's or the Windows release's text (a step that would is sent together with
the step that pays it back). No step changes the public C ABI (7).

| step | change | deletes | tests (red when) | est. B (twin) |
|---|---|---|---|---:|
| O0 | measure, no code: the twin and the Windows release built in today's one-lock form (`WZ_COOP_VALUE_LOCKS=off`) against the face-lock form, size by job and the perf matrix's cells (6) | nothing | none | 0 |
| O1 | the turn (4.1 to 4.3) in `CoreLock`'s place; `live`, `planned*`, `unreleased` become `run` with a closure at every door (3.1); the seat and the read slots are the turn (4.5) | `LiveCore`, the guards, `seat.rs`, `hold_slot`, `try_slot`, `leader_seat.rs` | `a_call_that_finds_the_turn_free_runs_on_its_own_thread` (red when `run` posts while free); `a_call_that_finds_the_turn_held_is_run_by_the_holder_before_it_lets_go` (red when the let-go frees a word with records); `records_are_run_in_the_order_posted`; `a_read_beside_the_holding_read_answers_at_once`; Miri on the turn with three threads | -1,000 to -3,000 |
| O2 | deliveries follow their call (4.4) | `deliveries.rs`' owner word, places and list | `a_put_run_by_the_reader_calls_the_putters_subscriber_on_the_putting_thread` (red when the holder hands it out) | -300 to -600 |
| O3 | one form for `threads` (4.6, 4.7): sends decided and written in one turn; a blocking send owed in its face's row | `UnderFaceLocks`, `plan.rs`, `write_plan`, `write_leg`, `legs_unheld`, `room_wait.rs`, the face's send place as a lock, the cfgs of 4.7 | `a_blocking_send_with_no_room_is_written_when_the_reader_finds_room` (red when the turn waits); `a_droppable_send_with_no_room_is_dropped`; `sends_to_a_face_are_written_in_the_order_decided`; the one-lock form's suites, now the only threads form | -6,000 to -12,000 (O0 reads it) |
| O4 | one holder per value (4.7) | the atomic impls of `runtime_cell`, `portable_atomic` in the engine, `SessionDue`, the verdicts' outside reads, the side tables' locks, `plane_lock` | `each_form_lends_a_links_values_under_its_own_lock_kind` restated: every value `Cell` (red, at build, by an atomic cell); the lockset check over every suite | -3,000 to -5,000 |
| O5 | the read team on the turn (4.5) | the owners' per-face holds | `an_owner_steps_a_face_by_the_sessions_turn`; the fan-in lane | 0 to -1,000 |
| O6 | the features and legs: `face-send-places`, `transmit-hold`, `concurrent-reads`, the nondefault legs that name them, `WZ_COOP_VALUE_LOCKS` (the main session's files) | their rows | the census and Kconfig gates | about 0 |

Order: O0 first, since it decides O3. Then O1 (with O2), O3, O4, O5, O6. O1 lands after the
session lane's E1k and E1b (8). The estimates are not additive with `api-one-body-per-job.md`'s
C1 and C2, which this note replaces. Part of what leaves the system job reappears as plain field
reads in the jobs of the code that reads them; the total is what the coordinator measures.

## 6. Performance

Predictions [estimate], and the measurement that decides each:

| case | today (face locks) | after O3 | decided by |
|---|---|---|---|
| a call with nothing else running | one take and one release | the same: one compare-exchange each | the doors' Ir in the perf matrix (C1 of the plan note keeps them) |
| a call while the reader steps | waits for the session's lock, held for decisions only; its writes run beside the reader under the face's place | runs as a record by the reader between two faces' steps: waits at most one face's step | put latency from a program thread with a reading session, the matrix's latency cells |
| several program threads sending to different faces | written in parallel, one face's place each | written one after another by the turn's holder | the matrix's throughput cells with publishers on several threads; the Windows host's cells |
| a session's faces read by a read team | stepped in parallel under each face's read slot | stepped one at a time under the session's turn | the fan-in lane (`docs/design/coop-fanin-cost.md`) |
| a build of one thread | a flag | a flag | nothing changes |

zenoh-pico itself makes every case in the last three rows one at a time: its read task runs with
the executor's lock and a put holds the session's lock (2). So the one-turn form loses no cell
against the preset; the risk is against today's wz on the cells where face locks were measured to
win (several threads, several faces). Rule: O3 lands only if O0 reads every cell of the matrix
within its noise or better, on Linux and on the Windows host (the owner's rule that coop wins
every cell). If a cell is lost, the partition changes, not the model: a face becomes an owner of its
own (its link's halves), the session's tables another, and a face's step reaches the tables only by
a record to the tables' turn. That is the shared-nothing form, rejected for now (9) because it
costs a hop per message; it is the fallback O0 would choose.

## 7. Public ABI

None of this changes the public C ABI: the `z_*` and `zext_*` symbols, the headers, the error
codes, the layouts and the storage sizes stay. The thread a callback runs on stays zenoh-pico's:
the read task for what is read, the calling thread for what a call delivers to the session's own
entities (4.4). `zp_start_read_task` and `zp_start_lease_task` keep their meaning; the lease task is
a holder of the turn as the read task is. No break, nothing for `abi_register`, unless Q1 (10) is answered (b): then
`concurrent-reads`' policy changes meaning, recorded there in the coordinator's major revision.

## 8. Boundaries with other lanes

| lane | owns | O1's side |
|---|---|---|
| session (size-session-1207) | E1k (a declaration's key and entity in one `planned_whole`), E1b (the write filter one kind of the entity relation): the BODIES of `declare_row`, `declare_on`, `declare_filter_on`, `acquire_keyexpr_on`, `undeclare_row_as`, `remove_row`, `take_entity`, `unwatch_filter`, `unwatch` and their `session_tables.rs` parts | O1 owns the takes (the `planned*` and `live` line of those bodies, every other `live` site, all of `direct.rs`); E1k and E1b land first and O1 merges over them |
| sp-1206 (SP1 to SP3) | the send plan's entries and writer | O3 deletes the plan; SP steps that land first are deleted with it |
| doors-links (LK1) | the dial path: `IpLinks::begin_initiator_for`, `dial::begin`, `dial_step`, `LinkPlace::stream` | O1 to O4 do not touch the dial's bodies; O3's removal of `wz_dial_alone` is agreed with LK1 before it lands |
| mcast size lane (D4a, D4c, D4d, D5) | the group's send due and placement, the member as a transport peer | the group's step already holds the session's lock (D6 4.3.4); O1 changes only its take |
| D6 | the raw lock, the monitor, the kernel's mutex | O1 keeps `RawLock`'s address wait and the kernel's semaphore for the records' waits; the monitor's condition becomes the records' states |
| D8 | `FdWake`, `Arc`'s releases | the reader's wake stays |

## 9. Rejected

- **An owner thread that runs every call** (an actor): two thread switches for every call, also
  uncontended; loses the latency cells and has no thread to post to in a build of one thread.
  Combining runs the uncontended call on its own thread.
- **Keeping the face's send place as a second holder** (D6 4.3): the holds, the plan and the cells
  that make the system job stay; the owner's ruling of 2026-12-07 chose one owner.
- **A bounded ring of records reserved at the open**: a capacity to choose and to exceed. A record in
  its caller's frame has neither.
- **A reader-writer lock or snapshots for reads beside the holder**: a second way to the state, and
  versions to keep, for reads the turn makes cheap.
- **Shared-nothing per face now**: a hop per message; the fallback of 6 if O0 reads a loss.

## 10. Questions for the coordinator

- **Q1, `concurrent-reads`.** (a) It becomes the partition of 6's fallback in the builds that
  carry it: each face an owner of its own, the session's tables another, so reads step different
  faces side by side as today and reach the tables by a record; the release keeps the behaviour and
  its policy's meaning. (b) It is retired: reads from several threads take turns on the session's
  one turn; its policy is accepted and does nothing, a meaning change recorded in `abi_register`
  (`owner 2026-12-07`) in the major revision the coordinator collects. This note proposes (a) if
  O0 reads a cell the behaviour wins, else (b).
- **Q2, `face-send-places` and `transmit-hold`.** Deleted with their rows in O6, or kept as accepted
  no-ops for a revision. Neither is in the release's lists.

## 11. What this note does not claim

- No figure here is a result of the change; every est. B is a range from the bodies named, and O0's
  reading of the one-lock form replaces O3's range before O3 is built.
- It has not measured the perf matrix in the one-lock form; 6 says what decides.
- It does not say the system job reaches its ceiling: what remains after O4 is the host's waits,
  the C API's platform doors, the panic report and the C heap's shims (`wz_cdylib_runtime`).
