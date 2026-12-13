# One owner per value: the session's turn and each face's turn (design O1)

Status: design, fixed before code; of its steps only O0, a reading, was taken, and the turn of 4.2
stands unused (`crates/wz-host-sync/src/turn.rs`). Ruling of 2026-12-13 (10.1): steps O1 to O4 are
folded in the zenoh-pico preset and kept as the design of the zenoh-side presets; O5 was read with
D6.4 and closed there with no code. Figures marked [measured] are read from
the size ledger's explain of the twin `pico-api-coop-nostd` at `8e0b3c7fac` (the Linux twin of the
Windows release library, `scripts/lib/size_ledger_gate.py` @ `twin_case("pico-api-windows-x64", ledger_ids) == "pico-api-coop-nostd"`);
figures marked [estimate] are this note's and are what the steps are measured against, not
results. Line numbers are those of `c8549f339c`.

This note takes up rows C1 and C2 of `docs/design/api-one-body-per-job.md` 3.3 and replaces the
end state of `docs/design/d6-one-lock.md` 4.3 (three holders: the session's lock, a face's send
lock, the reader's seat, with values two of them write) with one owner for each value: the
session's turn for what the session holds, a face's turn for what its connection holds. D6's raw
lock and its address wait are what this note builds on. The coordinator's rulings of 2026-12-07
(10) fixed the unit of ownership: the face.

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
copy. What the owners take from it is the read slots' and the seat's holds (3.2, 3.3), which become
the face's turn.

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
| `engine/push/published.rs` | 2 | 211, 230 |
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
`engine/push/published.rs` 64, 65; `engine/decl_watch.rs` 224, 509; `engine/told.rs:609`;
`engine/lease_task.rs` 37, 44, 45; `engine/router_role.rs` 166 to 209 and 564; `time_base.rs:57`.

### 3.6 Locks that stay

What the program owns and zenoh-pico has as a lock too: `z_mutex_*`, `z_condvar_*`, the
channels (`crates/wz-capi-pico/src/placed_channel.rs:312`, `:313`), a cancellation token
(`crates/wz-capi-port/src/cancellation.rs:114`, `:115`); the process's own statics (the TLS
libraries' tables, `crates/wz-capi-pico/src/supervision.rs:95`, `snapshot.rs:109`, `scout.rs:159`).
They are not the session's state and keep their locks.

## 4. The structure

Sources:

1. **Shared nothing** (Stonebraker, "The Case for Shared Nothing", IEEE Database Engineering
   Bulletin, 1986): each unit of state has one owner, and owners meet only by messages. A
   connection is the natural unit, as an event-driven server owns each connection in one worker.
2. **Flat combining** (Hendler, Incze, Shavit, Tzafrir, "Flat Combining and the
   Synchronization-Parallelism Tradeoff", SPAA 2010): a thread that finds an owner busy publishes
   its operation in a record and waits; the thread holding the owner runs the published operations
   before it lets go. An uncontended call runs on its own thread for one compare-exchange to take
   and one to let go.
3. **One holder of mutable state** (Rust's `&mut`, checked at build): an owner hands its state to a
   closure as `&mut`, and nothing else reaches it.

### 4.1 The owners and what each owns

| owner | what it owns |
|---|---|
| the session's turn, one per session | the session's tables: key expressions, entity rows, declarations and their replay, gets and queries, matching, write filters and their verdicts, the session's timers and due, the face table's membership and the routing columns a put reads (which faces a key goes to), the listeners, scouting |
| a face's turn, one per face (a connection, or a group) | its link's two halves: the stream's framing, the sequence numbers, reassembly, lease and keep-alive, the write batches, the room and the sends owed; its handshake, dial and backoff; what its waits gather |

A value has exactly one owner. A fact both need (a face came up, a peer declared a subscriber, the
session's due moved) is owned by one and told to the other by a record (4.3), never read by the other
in place. What a face's peer declares is the session's (a routing column), told by the face's turn
when it reads the declaration.

### 4.2 The turn

One type serves both owners:

```
Turn::hold(&self) -> Hold          take (waits while held), mark the value taken, run the records
                                   posted meanwhile; the hold reaches the value until it drops
Turn::try_hold(&self)             held: NotNow, nothing done, no wait; else as hold
Hold's drop                       run what was posted, publish the value, release, look again (11.3)
Hold::wait_while(self, cond, keep) the monitor's wait, Mesa's form: while keep holds, mark the
                                   waiter on cond, let go, sleep, take again
Turn::run / try_run(&self, op)    op under one hold: a shell over hold and try_hold
Turn::post(&self, record)         held: the record waits in the turn's list for its holder; free: run now
```

An operation always runs on the thread that called it, except a record posted to a held face,
which that face's holder runs (4.3). The hold is the primary form, as `std`'s `MutexGuard` is: a
door keeps its `LiveCore`, now a wrapper of the session's `Hold` that borrows the door's token
(11.4), so the 187 take lines stay where they are and only what a take is changes. What the
value does at a hold's edges (the key arena's marks, the verdicts and the due published before a
release) is `Owned`, which the session's state implements. The bodies, their orders and their
tests are 11.

### 4.3 The order between owners: a face may wait for the session, never the reverse

- **Face to session** (a face's holder read a Push for the session's own subscribers, a
  Declare, a close): `run` on the session's turn. It may wait, since the session's holder never
  waits for a face.
- **Session to face** (a put's message to each face it goes to, a close of a face): inside the
  session's turn, `try_run` on the face's turn. Free: the work is done now on this thread. Held: a
  record is posted to the face (a push, no wait), and the caller waits for it only after it has let
  the session's turn go. A face's holder runs its records in the order posted, and every post to a
  face is made inside the session's turn, so a face is told in the order the session decided: the
  plan's tickets (`engine/plan.rs`) are this order, with nothing kept for it.
- No owner waits for another while it holds one, except face to session; so no cycle, and no
  deadlock. A debug build checks the order (the lockset check of D6, over turns).

### 4.4 A build of one thread (no `threads`)

Every turn is the `Flag` (D6 4.1): `run` and `try_run` set it, call, clear it, and never find it
held, so no record is ever posted and none is built. The same code runs the face's work and the
session's on the one thread: one owner, folded. A release build calls nothing for a turn; a debug
build fails a re-entry at once. The cells of 4.8 are `Cell`s, as today.

### 4.5 A build of several threads (`threads`)

A turn is D6's raw lock and one word, the head of the list of records posted while it is held:

- **Take**: the raw lock's take. A take that finds the turn held waits as D6's lock waits: on a
  host with D6.1's hand-off, on an image in the kernel's mutex with priority inheritance (D6
  4.1.1). The operation then runs on the calling thread, as zenoh-pico's calls run on theirs.
- **Post** (session to face alone, 4.3): a `Record` in the caller's own frame, pushed onto the
  list by a compare-exchange; no wait. The caller later waits for it by taking the face's turn,
  which its holder lets go of only after running every record posted (11.3).
- **Let go**: run the records posted, release, and look at the list again (11.3).
- **No heap after open, no capacity.** A record lives in its caller's frame, which cannot leave
  before the record ran (11.2). A face's turn is its raw lock and one word in its row.
- **Answers and errors** come back in the record. A panic while running another caller's record
  aborts the process (a guard over each record's run), so no caller waits on a holder that is
  gone; a panic in a door aborts at the C boundary today (`crates/Cargo.toml` @
  `# a panic aborts at the C boundary too, as no ABI door catches one`).

### 4.6 Readers step the faces whose turns they take

- A reader (the read task, an owner of the read team, a program's read) waits on the readiness of
  its faces and the session's wake, and steps each ready face by `try_run` on that face's turn. A
  face whose turn is held is being stepped or written by another thread, whose let-go runs what is
  owed; the reader skips it. Two readers step different faces side by side with no seat, no leader
  and no lent set: `concurrent-reads` is this, not a mechanism of its own.
- The session's own work (its timers, the gets that expire, matching, dialling) is done by whichever
  thread holds the session's turn when it is due; a reader whose wait ends at the session's due
  `try_run`s the session's turn for it.
- With `concurrent-reads`' policy off (zenoh-pico's behaviour, D6 4.2.1), the session keeps one
  field, `reading`, under its turn: a read of the program's that finds it set answers at once, as
  the seat's rule says today. The seat's own lock goes; its condition stays as the session's one
  `Condition`. Who waits for the seat (the read task, `engine.rs` 6677 and 6685; the close, 22911;
  the open, `direct.rs` 5541; a leader, `leader_seat.rs` 388) waits with `Hold::wait_while` on it,
  the turn let go for the wait and the field read again when it is taken back (Mesa's monitor);
  whoever clears the field or ends what the waiter waits for notifies the condition.
- A face read team (`read-team`, `engine/owners.rs`) gives each owner thread faces of any
  session; an owner steps a face by its turn, so the pool's per-face holds are the face's turn.

### 4.7 Sends

A put runs in the session's turn: it decides which faces the message goes to and, for each, does
or posts the face's part (4.3). The face's part is a try of its link's room (`RoomAsk::Tries`):

- room: written now;
- no room, droppable: dropped, as today;
- no room, not droppable: owed in the face's row with the caller's record, which stays waiting; the
  face's waits gather its room, and the holder that finds room writes what is owed in the order owed
  and marks each record `DONE`; a send past its deadline is ended the same way.

A put with every face free writes on the caller's thread with no record. This replaces the plan
(`engine/plan.rs`, `PlanRoom`, `write_plan`, `write_leg`, `legs_unheld`), the room's wait with
nothing held (`engine/room_wait.rs`), the marks of droppable sends behind a waiter
(`wz_behind_waiters`), the face's send place as a lock and the read slot: a face's turn is both.

Deliveries follow the call that caused them. A callback never runs inside a turn (decision D8,
`engine.rs` module doc). What an operation delivers is queued as owned values, as today, and handed out
by the thread that ran the operation after its turns are let go; an operation runs on its caller's
thread (4.2), so a put to the session's own subscribers calls them on the putting thread, as
zenoh-pico does (2). `engine/deliveries.rs`' owner word, places and list (3.4) go.

### 4.8 One owner per value

`FlagCell`, `WordCell`, `CountCell` are `Cell`s in every build; their atomic impls
(`runtime_cell.rs` 83, 118, 153, 194) and the `portable_atomic` they pull leave the engine.
`SessionDue` and the filters' verdicts are fields of the session's turn; a reader learns a nearer due
by the session's wake (`FdWake`, D8) and reads it under the turn. The side tables of 3.5 are fields
of their owner. `plane_lock`'s `Queued` is a field. What stays atomic: the turns' words, a record's
state word, the reader's wake, and `Arc`'s count where D8 keeps `Arc`.

A face's row is the session's to make and free and the face's turn's to use: the session ends a
face by a record to its turn, the face's holder ends its link and tells the session by `run`, and
the session frees the row in that turn, after which no record can reach it.

### 4.9 One form

One form for each value of `threads`, the image's included: `UnderFaceLocks`, `UnderCoreLock` as a
form of its own, and the cfgs `wz_one_lock`, `wz_face_places`, `wz_one_send_place`,
`wz_transmit_hold`, `wz_plans`, `wz_leaders`, `wz_joins_apart`, `wz_dial_alone`
and `wz_behind_waiters` go, with `WZ_COOP_VALUE_LOCKS` (`crates/wz-capi-coop/build.rs` 200 to 266).
A second link joined to a face is a link of that face, under its turn. The features
`face-send-places` and `transmit-hold` go (10, Q2): a put to one face waits behind no other face in
every build, and a face's turn is what the program's hold of every link's transmit admission held.
`concurrent-reads` keeps its meaning (4.6).

## 5. Steps

Each step builds in every form, deletes what it replaces in the same series, adds the tests named,
and does not raise the twin's or the Windows release's text: a step that would is sent with the step
that pays it back, as one landing. Each is measured against O0's bar.

| step | change | deletes | tests (red when) | est. B (twin) |
|---|---|---|---|---:|
| O0 | measure, no code (6.1): the bar, today's release form, and the one-lock form beside it | nothing | none | 0 |
| O1 | the turn (4.2, 4.4, 4.5) as the session's owner in `CoreLock`'s place; `live`, `planned*`, `unreleased` become `run` at every door (3.1); the seat becomes the session's `reading` field (4.6) | `CoreGuard`, `SeatHeld`, `seat.rs`' lock (its condition stays as the session's `Condition`) | the turn's tests of 11.6 in `wz-host-sync`; `a_read_beside_a_reading_read_answers_at_once_with_the_policy_off`; the doors' tests, unchanged | -500 to -2,000 |
| O2 | the face's turn: a face's send place and read slot become its one turn; readers step faces by `try_run` (4.6) | `hold_slot`, `try_slot`, `FacePlace`'s lock, `leader_seat.rs`, `LentSet` | `two_readers_step_two_faces_side_by_side` (red when one waits for the other); `a_reader_skips_a_face_whose_turn_is_held`; `a_face_waits_for_the_session_and_never_the_reverse` (11.4's order, a build failure when a session's operation takes a face's turn by `run`) | -500 to -2,000 |
| O3 | sends by the face's turn (4.3, 4.7) | `plan.rs`, `write_plan`, `write_leg`, `legs_unheld`, `room_wait.rs`, `wz_behind_waiters`, `wz_plans`, `wz_face_places`, `wz_transmit_hold`; the features `face-send-places` and `transmit-hold` and the door `zext_session_hold_transmit` (7) | `a_blocking_send_with_no_room_is_written_when_its_face_finds_room` (red when a turn waits); `a_droppable_send_with_no_room_is_dropped`; `a_face_is_told_in_the_order_the_session_decided` (red when a post is made after the session's turn is let go); `a_put_to_two_faces_writes_the_free_one_at_once` | -4,000 to -9,000 |
| O4 | deliveries follow their call (4.7) | `deliveries.rs`' owner word, places and list | `a_put_run_by_a_reader_calls_the_putters_subscriber_on_the_putting_thread` (red when the holder hands it out) | -300 to -600 |
| O5 | one owner per value (4.8) | `runtime_cell`'s atomic impls, `portable_atomic` in the engine, `SessionDue`, the verdicts' outside reads, the side tables' locks, `plane_lock` | `each_form_lends_a_links_values_under_its_own_lock_kind` restated: every value a `Cell` (red, at build, by an atomic cell); the lockset check over every suite | -3,000 to -5,000 |
| O6 | the read team on face turns (4.6) | the pool's per-face holds | `an_owner_steps_a_face_by_its_turn`; the fan-in lane | 0 to -1,000 |
| O7 | one form (4.9): the build script, the forms, the legs and rows that name what went (the main session's files: `scripts/lib/nondefault_test_legs.toml`, `deploy/wz-config.toml`, `deploy/Kconfig.capabilities`, `scripts/lib/verify_plan.py`) | the cfgs of 4.9, `WZ_COOP_VALUE_LOCKS` | the census, Kconfig and legs gates | about 0 |

Order: O0, then O1 with O2 (one landing if either reads above the base), O3, O4, O5, O6, O7. O1
lands after the session lane's E1k and E1b (8). The estimates replace C1 and C2 of
`api-one-body-per-job.md`. Part of what leaves the system job reappears as plain field reads in the
jobs of the code that reads them; the total is what the coordinator measures.

## 6. Performance

| case | today (the release's face locks) | after O3 | read on |
|---|---|---|---|
| a call with nothing else running | one take and one release of the session's lock | one compare-exchange each on the session's turn | the doors' Ir, the matrix's latency cells |
| a call while a reader steps a face | waits for the session's lock, held for decisions; its writes beside the reader under the face's place | the same shape: the session's turn for the decision; the face being read takes the write as a record and runs it at its let-go, the others are written at once | put latency with a reading session |
| several threads sending to different faces | in parallel, one face's place each | in parallel, one face's turn each | throughput with publishers on several threads |
| reads of one session's faces by several threads | `concurrent-reads`: leaders and followers on the seat | each reader steps the faces whose turns it takes | the fan-in lane (`docs/design/coop-fanin-cost.md`) |
| a build of one thread | a flag | a flag | nothing changes |

The parallelism the face locks bought is kept, since the face is still an owner of its own; what goes
is the second way to each value (the read slot beside the send place, the atomics read with no
holder, the plan kept for a writer behind the session's lock). The one new wait: a face's holder that
needs the session's tables while another thread holds them waits, as today's dispatch waits for the
session's lock. Rule: each step is read against O0's bar on every cell, on Linux and on the Windows
host, and a lost cell is the step's defect to mend before it lands, not a reason to change the
owners.

### 6.1 O0: what is measured

- **The bar**: today's release form (face locks), at the base of the series, with no environment
  set. It is the closest form to the owners: faces written and read in parallel.
- **Beside it, the one-lock form** (`WZ_COOP_VALUE_LOCKS=off`): every face under the session's lock.
  Its size by job says what the face's own holds cost today; its cells say which cells the faces'
  parallelism wins, which are the cells the owners must keep.
- **Size**: the twin's explain by job (system, tasks, sessions, doors), both forms.
- **Linux performance**: the engine pair's matrix (`bx.toml` @ `[commands.pico-parity-c-engines]`),
  both forms.
- **Windows**: the release package and the same package built with `WZ_COOP_VALUE_LOCKS=off`, each
  planned by `perf_matrix.py windows-plan` and run by `scripts/host-bench/windows/perf_matrix.ps1` on
  the Windows host (`docs/pico-perf-matrix.md` 6), judged against
  `deploy/pico_perf_ceiling_windows.json`.

### 6.2 O0's Linux bar, the release form

Measured 2026-12-07 at tree `c7c018e604` by `bx.toml` @ `[commands.pico-parity-c-engines]`:
`wz-capi-c` on the cooperative engine (`os-host`, arm W) against the same library on the tokio
engine (`engine-tokio`, arm P), both with `peer,interest-answer` and zenoh-c's stable API, 24 boots
of each image alternating, client threads on CPUs 2 to 5 and server threads on 6 to 9 of a 32-thread
Linux host with nothing else running. A cell is W's median against P's, the interval over the boots.

| cell | W | P | W / P | verdict |
|---|---:|---:|---|---|
| text (bytes) | 1,694,917 | 3,489,051 | 0.486 | WIN |
| stripped file (bytes) | 1,751,520 | 3,582,688 | 0.489 | WIN |
| rss of the rtt run (KiB) | 6,924 | 11,220 | 0.617 [0.600, 0.631] | WIN |
| rtt (us) | 19 | 16 | 1.188 [1.059, 1.333] | LOSS |
| throughput, fan-in 1 publisher, no gap (msg/s) | 549,858 | 2,339,140 | 0.235 [0.223, 0.274] | LOSS |
| throughput, fan-in 4 publishers, no gap | 659,038 | 1,952,600 | 0.338 [0.277, 0.368] | LOSS |
| throughput, fan-in 4 publishers, 1 us gap | 703,420 | 1,683,370 | 0.418 [0.369, 0.437] | LOSS |
| subscriber CPU per message, fan-in 1, no gap (ns) | 1,611 | 427 | 3.769 [3.163, 3.964] | LOSS |
| subscriber CPU per message, fan-in 4, no gap | 1,518 | 1,901 | 0.799 [0.707, 0.934] | WIN |
| subscriber CPU per message, fan-in 4, 1 us gap | 1,422 | 2,375 | 0.598 [0.573, 0.678] | WIN |

Each step is read against this row cell by cell, by the same command and placement: a cell whose
W / P at the step falls outside this run's interval on the losing side is the step's defect (6).
The LOSS cells are the cooperative engine's gap to the tokio engine at the base, the fan-in cells
the fan-in lane's (`docs/design/coop-fanin-cost.md`); O1 to O6 are read for not widening them. Not
yet measured: the one-lock form beside it (`WZ_COOP_VALUE_LOCKS=off`), the twin's size by job, and
the Windows host.

## 7. Public ABI

O3 deletes the door `zext_session_hold_transmit` (`crates/wz-capi-pico/src/transmit_hold.rs:52`,
a testing door, `testing-doors`, not in the release's lists) and the capability `transmit-hold`:
a break, recorded in `abi_register` with `approved_by` `owner 2026-12-07` and the reason (a face's
turn is the hold; a hold of every face across the program's calls is a second owner of each face,
which the owners do not have), its header, documents and examples changed on the same branch, in the
major revision the coordinator collects. `face-send-places` (`crates/wz-capi-pico/Cargo.toml:1109`,
`deploy/Kconfig.capabilities` @ `config WZ_CAP_FACE_SEND_PLACES`) has no door: its behaviour becomes
every build's, recorded in the feature census. Every other `z_*` and `zext_*` symbol, header,
error code, layout and storage size stays, and so does the thread a callback runs on: the reader's
for what is read, the caller's for what a call delivers to the session's own entities (4.7).
`zp_start_read_task` and `zp_start_lease_task` keep their meaning; the lease task is a reader of
the faces' and the session's dues as 4.6 says.

## 8. Boundaries with other lanes

| lane | owns | O1's side |
|---|---|---|
| session (size-session-1207) | E1k (a declaration's key and entity in one `planned_whole`), E1b (the write filter one kind of the entity relation): the BODIES of `declare_row`, `declare_on`, `declare_filter_on`, `acquire_keyexpr_on`, `undeclare_row_as`, `remove_row`, `take_entity`, `unwatch_filter`, `unwatch` and their `session_tables.rs` parts | O1 owns the takes (the `planned*` and `live` line of those bodies, every other `live` site, all of `direct.rs`); E1k and E1b land first and O1 merges over them |
| sp-1206 (SP1 to SP3) | the send plan's entries and writer | O3 deletes the plan; SP steps that land first are deleted with it |
| doors-links (LK1) | the dial path: `IpLinks::begin_initiator_for`, `dial::begin`, `dial_step`, `LinkPlace::stream` | the dial becomes the face's turn's work in O2; agreed with LK1 before O2, and `wz_dial_alone` goes only after LK1 lands |
| mcast size lane (D4a, D4c, D4d, D5) | the group's send due and placement, the member as a transport peer | a group is a face with a turn of its own; D5's members are that face's peers |
| D1 (receive-one-reader) | the reader's columns, `FaceDue` | they become values of the face's turn |
| D6 | the raw lock, the monitor, the kernel's mutex | O1 keeps `RawLock`'s address wait and the kernel's semaphore for the records' waits |
| D8 | `FdWake`, `Arc`'s releases | the reader's wake stays |

## 9. Rejected

- **One turn for the whole session** (this note's first draft): a put to one face would wait behind
  a read of another, and reads of one session's faces could not run side by side; the ruling of
  2026-12-07 made the face the owner.
- **An owner thread per session that runs every call** (an actor): two thread switches for every
  call, uncontended too, and no thread to post to in a build of one thread.
- **Today's face locks over shared values** (D6 4.3): three holders, values two of them write, and
  the atomics read with none; the lines of the system job.
- **A bounded ring of records reserved at the open**: a capacity to choose and to exceed. A record in
  its caller's frame has neither.
- **A reader-writer lock or snapshots for reads beside the holder**: a second way to the state.

## 10. The coordinator's rulings (2026-12-07)

- **Q1, the unit of ownership: (a), the face.** One owner per connection, shared nothing; the
  session's tables are the session's turn's. This is the structure whatever O0 reads; a build of one
  thread folds the same code into one owner. `concurrent-reads` stays, as what the structure does.
- **Q2, `face-send-places` and `transmit-hold`: deleted**, not kept as switches that do nothing;
  a public name they have is recorded in `abi_register` and the feature census (7).

### 10.1 The ruling of 2026-12-13

- **O1 to O4 are folded in the zenoh-pico preset.** The one send lock of that preset already removed
  the lines they were to delete: its images link no `wz_plans`, `write_plan`, `write_leg`,
  `legs_unheld` or `told_of` (`session-pico-preset.md`, 2026-12-09).
- **They stay the design of the zenoh-side presets**, whose faces send by places of their own.
- **O5 is taken in one step with D6.4** of `d6-one-lock.md`: the locks read one by one for a reader
  outside the session's lock, and the bytes estimated again on the image of that day
  (`docs/size/steps/step-choice.md` 1), before any code. Read the same day (`d6-one-lock.md` 13):
  every side lock has such a reader, so the step is closed with no code in the zenoh-pico preset,
  and stays with O1 to O4 for the presets whose faces own their values.

## 11. The turn, body by body

### 11.1 Where it lives

`crates/wz-host-sync/src/turn.rs` (new), beside `in_place.rs`, built from `core` alone, generic
over D6.6's raw lock trait (`crates/wz-host-sync/src/raw.rs` @ `pub trait RawMutex`): `RawLock` on
a host (`crates/wz-host-sync/src/lib.rs:236`), `KernelLock` on an image
(`crates/wz-platform/src/os.rs:335`), `Flag` on one thread (`raw.rs:69`). The engine chooses the raw
lock as it chooses its session lock today (`crates/wz-capi-coop/src/form.rs`, `SessionMutex`).

### 11.2 Types

```
pub struct Turn<T, R: RawMutex = HostLock> { raw: R, posted: AtomicPtr<Link>, value: UnsafeCell<T> }
unsafe impl<T: Send, R: RawMutex + Sync> Sync for Turn<T, R> {}
pub trait Owned { fn taken(&mut self) {} fn leaving(&mut self) {} }
pub trait Condition { fn waiting(&self) -> u32; fn sleep(&self, seen: u32); fn notify_all(&self); }
pub struct Hold<'a, T: Owned, R: RawMutex>     // Deref to T; !Send: let go where taken
pub struct NotNow;
#[repr(C)] struct Link { next: Cell<*mut Link>, run: unsafe fn(*mut Link, *mut ()) }
#[repr(C)] struct Posting<F, V> { link: Link, op: Cell<Option<F>>, answer: Cell<Option<V>> }
pub struct Record<'t, T: Owned, R: RawMutex, F, V> { posting, turn: &'t Turn<T, R>, stage, PhantomPinned }
```

`Link::run` is one function for each `F`, which casts the link back to its posting, takes the
operation and keeps its answer: no `dyn`, no vtable. A record borrows what its operation needs
from its caller's frame (the key's text, the payload, the options), so nothing is copied into it:
the caller's frame outlives the record because its drop waits for its run. The host's
`RawCondvar` is a `Condition`; an image's monitor implements it beside its kernel mutex.
`NotNow` is a value in every build: a try of a flag the same thread holds is one. The module is
built where a pointer has a compare-exchange (`target_has_atomic = "ptr"`).

### 11.3 Bodies

| body | inline | what it does | orders |
|---|---|---|---|
| `hold(&self)` | yes, a shell | `raw.lock()`; `taken`; `drain` if the list is not empty | the raw lock's own |
| `try_hold(&self)` | yes, a shell | `raw.try_lock()` or `NotNow`; then as `hold` | as `hold` |
| `Hold`'s drop | yes, a call | `let_go` | |
| `run`, `try_run` | yes | `op` under a `hold`, a `try_hold` | theirs |
| `Hold::wait_while(self, cond, keep)` | no | while `keep`: `cond.waiting()`; drop the hold; `cond.sleep(seen)`; `hold` | the waiter's mark under the turn, before its release |
| `post(&self, record: Pin<&Record>)` | no | push the link by a compare-exchange on `posted` (`Release`); a `SeqCst` fence; `try_lock`: `taken`, `let_go` at once | the push before the try |
| `drain_posted` | no, one body for every turn, over `*mut ()` | swap `posted` with null (`Acquire`); reverse the list; run each link under a guard that aborts on unwind | the swap after every push it takes |
| `let_go_posted` | no, one per raw lock type; the value's edges as two function pointers | loop: `drain`; `leaving`; `raw.unlock()`; a `SeqCst` fence; leave if `posted` is null or `try_lock` fails; `taken` | the release before the look |
| `Record::wait`, its drop | no | a `hold` dropped at once if the record was posted and may not have run; then its answer | the take's |

A take back in `let_go` is a try, so a raw lock whose release hands the lock to a thread asleep on
it (`RawLock`, the session's monitor) keeps it that thread's: a loop of puts, each a hold, comes
after the sleeper (the test `puts_one_after_another_do_not_take_the_turn_ahead_of_its_sleeper`).

Each take begins with `drain`, so a record posted before a take runs before the taker's own
operation: a face is told in the order posted, also when the next decision finds the face free
(4.3).

Why no record is left in the list with no holder to run it: a push is followed by a fence and a
try; a let-go's release is followed by a fence and a look. Of the two fences one is first. If the
poster's is first, the holder's look finds the record, and its try either takes the turn and drains
it or fails because a third thread holds the turn, whose own let-go looks again. If the holder's is
first, the holder had released before the push, and the poster's try takes the turn and drains it,
or fails because another thread holds it, which drains it at its let-go. By induction over
let-gos, every pushed record is run by the holder of the next let-go that follows its push.

Why `wait` returns only after its record ran: `wait` takes the turn, and the take begins with
`drain`. A record pushed before the wait's take is in the list the take drains, or was drained by
an earlier holder. Either way it has run when the take's own (empty) operation runs.

### 11.4 The order between owners, at build

A session's `hold` (and `run` over it) borrows a `&mut OutsideSession`, a zero-sized token every door is handed at its
entry and every reader holds outside the session's turn; a face's blocking `run` takes a
`&OutsideSession` too. Inside the session's operation the token is borrowed for the operation's
length, so a face's `run` there does not compile; `try_run` and `post` take no token. A face's
operation may take the session's `run` with the token its reader holds. So 4.3's order is a
type error to break, not a debug check.

### 11.5 What each body of today becomes

| today | after |
|---|---|
| `CoreLock` (`crates/wz-capi-coop/src/engine.rs:3651`): `state` beside `lock`, `changed`, `verdicts`, `due` | `Turn<Confined<Core>, SessionRaw>`; the verdicts and the due are fields of `Core` (4.8) |
| `CoreLock::lock`, `lock_called`, `hold`, `try_lock` (`engine.rs` 3773 to 3805), `CoreGuard`, `SeatHeld` | `hold`, `try_hold`; `CoreGuard::letting_go` and the key arena's marks are `Core`'s `Owned` |
| `LiveCore` | a wrapper of the session's `Hold` that borrows the door's token |
| the seat's condition and its waits (`seat.rs`, `SeatMonitor::wait`) | the session's `Condition`, waited on by `Hold::wait_while` (4.6) |
| `CoopEngine::live` (`engine.rs:14762`) and its 156 sites | a `hold` of the session's turn with the door's token, `None` once the closed flag is set; the sites' lines stay |
| `FacePlace` (`crates/wz-runtime-coop/src/sync.rs:1137`), its `with_place` and `try_lend`, `Lend::Held` | `Turn<FaceOwned, PlaceRaw>` in the face's row; `try_run`, `NotNow` |
| the read slot (`crates/wz-capi-coop/src/engine/direct.rs` 2572 `RowRead`, 4347 `hold_slot`, 4403 `try_slot`) | the same face turn: the read's values are `FaceOwned`'s |
| `PlanRoom` (`engine/plan.rs:443`), its slots and tickets | records in the callers' frames, in the face's list |

### 11.6 Tests (in `turn.rs`; red when)

- `a_take_runs_the_operation_on_the_calling_thread`: red when `run` posts.
- `a_try_of_a_held_turn_is_not_now_and_runs_nothing`.
- `a_record_posted_to_a_held_turn_runs_before_its_holder_lets_go`: red when `let_go` releases before `drain`.
- `a_record_pushed_as_the_holder_lets_go_is_run`: three threads, the push placed between the
  holder's `drain` and its release; red when `let_go` leaves without its look.
- `records_run_in_the_order_posted`: red when `drain` does not reverse the list.
- `a_take_runs_the_records_waiting_before_its_own_operation`: red when `run` or `try_run` skip `drain`.
- `a_wait_returns_after_its_record_ran`, `a_dropped_wait_waits_for_its_record`.
- `a_turn_of_one_thread_posts_nothing`: `NotNow` uninhabited, checked at build.
- `a_face_run_inside_the_session_does_not_compile`: a `compile_fail` doctest of 11.4.
- Miri on the module with three threads (a unit of `scripts/lib/verify_plan.py`, the main
  session's file).

### 11.7 Size [estimate]

`post`, `drain` and `let_go` are about 300 B for each raw lock type a build takes (one or two). A
door's take is the call of `raw.lock` and the call of `let_go`, the same two calls as today's take
and guard; `CoreGuard`'s and `LiveCore`'s drops and their rank marks go. O1's range (5) stands.

## 12. What this note does not claim

- No figure here is a result of the change; every est. B is a range from the bodies named.
- It has not measured the cells; 6.1 says what O0 reads.
- It does not say the system job reaches its ceiling: what remains after O5 is the turns' bodies,
  the host's waits, the C API's platform doors, the panic report and the C heap's shims
  (`wz_cdylib_runtime`).
