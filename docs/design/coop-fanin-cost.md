# The cooperative engine's fan-in: where each message's cost goes (design draft)

Status: design draft, 2026-12-06, on origin/main `eb6b065edd`. Nothing here is built or measured
by this note but 4.1's **Measured**; 4.2 has landed since the reading (its **Landed**), so section 1
reads a tree without it. Section 1 is the one reading it starts from; sections 2 to 4
are read off the code, file:line on that commit; the effects in section 4 are estimates marked
[estimate], which the measurements of section 5 judge before any code is written.

## 1. The reading

`scripts/pico-compare.sh parity c-engines` on pc4, 24 boots of each arm, run
`host-c-engines-20261206T130358-26`. The arms are `wz-capi-c` built twice from one tree with
`--no-default-features --features <engine>,peer,interest-answer` (`scripts/pico-compare.sh`
@ `parity_engine_words()`): arm P `engine-tokio`, arm W `os-host` (the cooperative engine).
The fan-in step (`scripts/host-bench/parity.py` @ `def fanin(`) runs `work_sub.c` listening on
the server CPUs and N of upstream's `z_pub_thr` (8-byte payload, free-running) on the client
CPUs, every program linked against the SAME arm, and reads the subscriber's own CPU over the
window divided by the messages it counted.

| cell | P (tokio) | W (cooperative) | W / P |
|---|---:|---:|---:|
| `fanin_4p_0us_8B` throughput | | | 0.19 |
| `fanin_4p_0us_8B` subscriber CPU per message | 1,350 ns | 7,046 ns | 5.2 |
| `fanin_4p_1us_8B` throughput (1 us of work in each callback) | | | 0.81 |

Two facts shape everything below:

- The gap is a fixed cost that shrinks when the callback is slower. A cost of the message's own
  bytes would not shrink; a cost that is paid per hand-over between threads, or per pass that
  reads few messages, does: a slower callback leaves more input behind each pass and keeps each
  thread out of the shared state for longer.
- The publishers belong to the arm too. Arm W's subscriber reads what four cooperative
  publishers wrote, arm P's what four tokio publishers wrote, so a cost of the cooperative
  publisher's output lands in arm W's subscriber CPU.

## 1a. The goal

The owner's goal of 2026-12-06: the cooperative engine WINS every cell against the tokio engine,
throughput and CPU per message alike; the floor of decision 5 (no worse than 5 per cent) is not the
goal, and a structure whose predicted end is a tie is not adopted. Section 4 therefore gives, for
each replacement, the ratio to tokio it is predicted to reach (section 4.5), and the set of
replacements is adopted only because its predicted end is a win in both cells.

## 2. The paths, step by step

The build under arm W is the multi-lock form of `wz-capi-coop`: `threads` with the host's face
locks and no `transport-multilink`, so `crates/wz-capi-coop/build.rs` sets `wz_leaders`,
`wz_watches`, `wz_face_places` and `wz_plans`, not `wz_one_lock`; `os-host` turns on
`read-team` (`crates/wz-capi-c/Cargo.toml` @ `"wz-capi-coop/read-team",`), a read task of
`READ_TEAM` = 2 threads (`crates/wz-capi-coop/src/engine.rs:5765`).

### 2.1 Cooperative subscriber (arm W)

Per PASS (one sit in the reader's seat, the faces it claimed stepped after it stands up):

| step | where | system calls | locks of the session (hand-off lock) | wakes, hops |
|---|---|---|---|---|
| sit in the seat, waiting while the other thread sits | `engine.rs:20989` -> `engine/seat.rs:182` (`sit_while`), the seat's mark under `CoreLock` (`engine.rs:3610`) | futex when it waits | 1 take; a condvar wait when seated | a hop each time the seat passes to the other thread |
| the wait: the kept set where no face is lent (`engine/direct.rs:6545`), else gathered anew | `direct.rs:6518` -> `direct.rs:8898` (`link_wait`, `self.live()` at `:8930`) -> `wz-runtime-posix/src/net.rs:198` | 1 `poll` over every face not lent | 1 take where gathered (the usual case with a team: the other thread holds faces lent) | |
| stand up | `engine/seat.rs:257` | futex wake when the other thread waits | 1 take; `notify_all` (`engine.rs:3621`) | wakes the other thread to lead the next pass |
| step each claimed face | `direct.rs:5927` -> `direct.rs:9074` (`walk`) -> `wz-session-core/src/face_read/walk.rs:189` | 1 `recv` (`wz-runtime-coop/src/stream_link.rs:1797` -> `wz-runtime-posix/src/stream.rs:454`), into a 64 KiB buffer | none for the walk itself (`direct.rs` @ `let mut held = None;`) | |
| between units | `walk.rs:348` (`time_now`) | a clock read (vDSO) per unit | | |
| give the rows back | `direct.rs:6116` (`give_back`), `:6192` (`back_off_seat`), `:6209` (`hand_back`) -> `:6246` (`watch`) | an `eventfd` write (`net.rs:321`) where the seated reader must be woken; a `poll` of the watched face | 1 take for the try of the seat, 1 more to stand up from it | a wake of the seated thread |
| the session's own entry where due | `direct.rs:5980` (`serve_stepped`) | | 1 take when due | |

So a pass costs, at the least, one `poll`, one `recv`, four to five takes of the session's lock,
and, while both threads of the team are busy, one or two futex wakes and as many waits.

Per RECORD (each Push of a unit):

| step | where | locks | atomics, copies, allocations |
|---|---|---|---|
| the record handed to the sink | `direct.rs:1193` (`record`) -> `:820` (`hand_record`) -> `:853` (`on_record`) | 1 take of the session's lock (`direct.rs:885`, `CoopEngine::live` at `engine.rs:13398`) | `closed` read twice; the key arena marked held |
| the sample read where it lies, the subscribers pinned | `engine/pinned.rs:51` (`hand_lent_push_held`) -> `:321` (`pin_and_call`) -> `:337` (`pin_walk`) | under that take | key resolved through the face's aliases; every subscriber row matched against the key; a call begun on each row reached |
| the lock let go | `engine.rs:3757` (`CoreGuard::drop`) -> `:3670` (`letting_go`) | the release, a hand-over where a thread sleeps on the lock | `publish_verdicts` (`engine.rs:8665`) reads three counts and compares; `due.leave` (`engine.rs:10189`) reads seven and compares, and stores the due word |
| the calls made | `pinned.rs:401` (`call_pinned`) -> `engine/deliveries.rs:283` (`within`) | where the other thread delivers too: the list lock (`deliveries.rs:505`, `:516`) twice, and the deferred list's at the last delivery's end (`deliveries.rs:461`) | `active`, `owner`, `beside`: SeqCst read-modify-writes on words both threads write |
| the C callback | `engine.rs:7082` (`hand_pinned`) -> `wz-capi-c/src/sub.rs:67` | the marshal's mutex tried (`sub.rs:90`) | `catch_unwind` (`sub.rs:86`); the marshal rewritten in place |
| the call ended | `engine.rs:15958` (`entity_call_ended`) | none while the row stands | an atomic of the row |

The session's lock is `wz_host_sync::RawLock` (`engine.rs:3381` -> `wz-platform/src/os.rs:133`):
a thread that finds it held spins 100 reads (`wz-host-sync/src/lib.rs:217`) and sleeps on a
futex; a release that finds a sleeper HANDS the lock to it (`lib.rs:402`), and the releaser,
taking it again, must wait behind it (`lib.rs:268`). The hand-over was chosen so that a loop of
puts cannot starve the read (`engine.rs:3374`). Its cost under steady contention is a lock
convoy: once one thread sleeps, every take by the other finds the lock handed or held and sleeps
too, so each hand-over is a futex wake, a futex wait and a switch of threads.

### 2.2 Cooperative publisher (arm W's `z_pub_thr`)

Each put is a frame of its own, sealed into a transmit slot and written at once
(`wz-runtime-coop/src/stream_link.rs:2383` -> `:2187` -> `:2107` -> `wz-runtime-posix/src/stream.rs:408`):
one `send` per message, which on a stream with no delay leaves as one segment. Batching exists
only inside the program's window (`zp_batch_start`, `CoopEngine::batching`, `engine.rs:2522`),
which `z_pub_thr` does not open. So arm W's subscriber receives one transport batch, one frame
header, one length prefix and one kernel buffer per message.

### 2.3 Tokio subscriber (arm P)

| step | where | per | cost |
|---|---|---|---|
| a thread per face | `wz-capi-core/src/drive.rs:2208` (`wz-capi-face`), its loop `:2240` | face | 4 threads for 4 publishers; no state shared between them on the read path |
| the wait | `wz-runtime-tokio/src/face_pump.rs:190` (`step`) -> `face_pump/link.rs:310` -> `:190` (`poll_with`) | step | one `poll` of the face's socket and its own wake; a `Box::pin` of the re-arm signal per step (`face_pump.rs:275`) |
| the read | `face_pump/link.rs:284` (`fill`) | read | one `read` |
| a unit taken | `face_pump/link.rs:274` | batch | the batch copied into a `Vec` (an allocation and a copy) |
| each record | `drive.rs:2139` (`PumpedSink`) -> `wz-capi-core/src/faces.rs:9066` -> `:4965` -> `wz-runtime-tokio/src/session/mod.rs:5367` | record | a thread-local round (`:5388`), the face session's `declaration_order` (`:5392`) and observer (`:5422`) locks, both `parking_lot` (`wz-runtime-tokio/src/sync.rs:68`), whose release lets the next taker barge; the deferred fires drained (`:5397`) |
| the C callback | `wz-capi-c/src/sub.rs:67` | record | the same marshal as arm W |

### 2.4 Tokio publisher (arm P's `z_pub_thr`)

A put goes to the link's writer queue, which writes a message on the sender's thread only when
the link has been quiet for `INLINE_MIN_QUIET_NS` (8 us, `wz-runtime-tokio/src/writer_queue.rs:786`)
and otherwise leaves it to the writer, which coalesces a stream of puts into batches
(`writer_queue.rs:539` `a_sender_may_write`), as upstream's pipeline does. So arm P's
subscriber receives many Pushes per batch and per segment.

## 3. What differs, per message

| | arm W subscriber | arm P subscriber |
|---|---|---|
| threads reading | 2, sharing one seat and one lock | 4, one per face, sharing no lock on the read path |
| takes of a lock shared by the reading threads | per record: 1 of the session's (hand-off), up to 3 of the delivery list's; per pass: 4 to 5 of the session's | per record: none shared across faces (two per-face `parking_lot` locks) |
| system calls | per pass: `poll`, `recv`, futex wakes and waits, an `eventfd` write; per message under contention: futex | per step: `poll`, `read` |
| transport batches per message | 1 (the cooperative publisher) | far below 1 (the writer queue) |
| allocations | none on the read path | per batch a `Vec`, per step a `Box` |

## 4. The causes, largest first

### 4.1 A lock convoy on the session's lock, per message

**What.** Two threads of the read team step two faces at once, and each Push takes the session's
lock once (`direct.rs:885`), each pass four or five times, and each delivery the delivery list's
lock (`deliveries.rs:505`) where the other thread delivers too. The session's lock hands itself
to a sleeper on release (`wz-host-sync/src/lib.rs:402`), so once the two threads collide, every
further take of either sleeps and every release wakes: a futex wait, a futex wake and two
switches of threads per message. On Linux that is several microseconds of CPU, which is the size
of the gap (5.7 us per message).

**Why it fits the reading.** The callback's 1 us of work runs with the lock let go
(`pinned.rs` @ `drop(held);`), so a slower callback leaves the lock free for longer and the
convoy breaks up: the ratio rises from 0.19 to 0.81.

**The structural replacement.** Take the delivery of a Push off the session's lock: the
subscribers' table published as versions a reader holds by its count while a writer drafts the
next, the contract the router's tables already have (`crates/wz-router-core/src/tables_hold.rs`,
`TablesHold` with its `snapshot` value; `docs/router-table-snapshots.md`). A Push resolves its
key through the face's own aliases, which only the read that holds the face's slot writes
(`engine/pinned.rs`, module doc), matches the subscribers of the version it holds, and pins a
row by the version, not by a call begun under the lock. The work every release does now
(`letting_go`: the verdicts and the due word) moves to the writers of what they are read off,
which a Push no longer is. The delivery list's per-delivery words go with it: a thread's
delivery is its own, and a deferred let-go waits for the versions in use instead. An image of one
thread keeps the plain form (no reader beside it), as `routing-table-sharing` keeps `rwlock`.

**Expected.** No take of a shared lock per Push; futex calls per message from at least 1 to
about 0; about 3.6 us of the 7.0 us per message gone [estimate]. Alone it does not win (4.5).

**Measured (2026-12-07).** The Push handed out off the session's lock is built only where a read
team steps faces beside each other (`wz_pushes_apart`, `crates/wz-capi-coop/build.rs`). A build
of concurrent reads without a team was measured both ways on one host, release, the two-peer
fan-in of `src/tests/listen_host.rs` at 200,000 puts, ten runs a form in two alternating
sittings. The lock taken per Push (200,000 takes a run): median 1.04 M msgs/s, range 0.92 to
1.25 M. Handed out apart (2 takes a run): median 1.20 M msgs/s, range 0.94 to 1.27 M. The
medians differ by 15%, the ranges overlap almost whole and a rank-sum test reads U = 66 of 100
(two-sided p about 0.2): within this host's noise. Without a team the session's lock is not
contended per message, so that form keeps the lock and not the code the apart path adds.

### 4.2 One transport batch per message from the cooperative publisher

**What.** The cooperative engine writes each put as its own frame with one `send` (2.2), so arm
W's subscriber pays per message what arm P's pays per batch: the length prefix and the frame
header read and judged, the walk's clock read between units (`walk.rs:348`), and the kernel's
own receive of one segment per message. Small segments also fill the receive buffer by their
overhead, not their bytes, so each `recv` brings fewer messages and each pass of 4.3 carries
fewer. The publisher itself pays a system call per message.

**Why it fits the reading.** A slower subscriber lets the publishers' segments pile up and
the kernel coalesce them, so more messages arrive per `recv`.

**The structural replacement.** Automatic batching in the cooperative engine's transmit path:
each face's lane keeps an open batch that a put appends to while the link wrote within the
quiet floor, the rule the tokio writer queue states (`writer_queue.rs:539`), written once in
`wz-runtime-coop`'s stream link; the open batch is written by the next put past the floor, by a
full batch, or at the batching time limit by the thread that already sends the session's
keep-alives beside its read (`lease-beside-read`, `engine/lease_task.rs`). Upstream's pipeline
batches the same way, so this is the preset's behaviour, not a wz addition. A build of one
thread and no lease task keeps writing each put at once, as zenoh-pico does.

**Expected.** Batches per message on the wire from 1 to tens at saturation; `send` per message
on the publisher from 1 to far below 1; about 1.3 us per message gone at the subscriber, and most
of 4.3's per-pass cost amortized over the messages a batch carries [estimate]. With 4.1, about a
tie (4.5): not adopted short of 4.3 and 4.4.

**Landed (2026-12-07, `399ba7eefa`, after section 1's reading).** The thread that sends the
keep-alives beside the read is the writer of the windows the session's senders pace
(`CoopEngine::pace_batches`, `crates/wz-capi-coop/src/engine/lease_turn.rs`): each face that is up,
and each brought up after (`DirectIo::bring_up`, `engine/direct.rs`), is given the window; a put
made while its link was written within the quiet floor (`SENDER_QUIET_FLOOR_US`, 8 us,
`wz-session-core/src/link.rs`) joins the open batch, which the next put past the floor, a full
batch, or the thread at the batching time limit (`run_turns`, `engine/lease_task.rs`) writes.
Whether arm W's programs are paced, followed through the code from `z_open`:

- `wz-capi-c`'s `z_open` on the cooperative engine opens by `open_config`, which asks for the
  keep-alives beside the read whatever the document says (`open_keeping(.., Some(LeaseBesideRead))`,
  `crates/wz-capi-c/src/session/coop_engine.rs`), so `CoopChoices::lease_beside_read` is set and
  the open starts the lease task (`drive.start_lease_task()`); the build carries it (`os-host`
  pulls in `wz-capi-coop/lease-beside-read`, `crates/wz-capi-c/Cargo.toml`).
- `pace_batches` paces nothing where the read sends the keep-alives (`LeaseTurnRefused::InRead`)
  or where the queue does not batch. The queue is the document's keys laid over the ABI's choice
  (`plan.tx_queue.over(choices.tx_queue)`, `crates/wz-capi-coop/src/open_plan.rs`); the choice
  is `TxQueueConf::of_snapshot`, upstream's queue with `batching: true` and a limit of
  `BATCHING_TIME_LIMIT_US` (200 us). A document that states neither
  `transport/link/tx/batching/enabled` nor its `time_limit`, as `z_pub_thr`'s and `work_sub`'s
  do not, keeps both, so every session of arm W is paced.
- The pico C ABI's sessions send their keep-alives from the read (`lease_beside_read: None`,
  `crates/wz-capi-pico/src/session.rs`), as zenoh-pico's do, and keep writing each put at once.

Not measured here: section 1's cells are read again on a tree with this commit (M0, the
`c-engines` fan-in) before 4.3 is taken up.

### 4.3 The read team's pass machinery

**What.** Each pass rebuilds its wait under the session's lock and polls every face not lent
(`direct.rs:8898`), the kept set being passed over whenever the other thread holds a face
(`direct.rs:6545`); the seat passes between the two threads by the session's lock and its
condition (`seat.rs:182`, `:257`); a face given back while the other thread sits is either
watched by a `poll` of its own or rung to the seated thread by an `eventfd` write
(`direct.rs:6192`, `:6246`). Where a pass reads few messages (4.2), these are per-message costs:
a `poll`, futex wakes and waits and a hop of threads each.

**The structural replacement.** Each thread of the team owns a fixed share of the faces, given
when a face comes up and moved only when a face goes, and waits on a readiness set registered
once (`epoll` on a Linux host, the stack's own on an image) holding its faces and its own wake;
the session's own entry and its timers are served by one thread of the team. No seat passes
between the threads, no wait is gathered per pass, and no face is lent and given back. This is
the tokio engine's thread per face (`drive.rs:2208`) bounded to the team's size; a build of one
read thread is the same structure with one owner of every face.

**Expected.** Per pass, from a `poll`, a `recv`, four to five lock takes and up to two futex
pairs to one `epoll_wait` and one `recv`; what is left of the pass's cost after 4.2, about
0.4 us per message, gone [estimate].

**Landed (2026-12-07, `5c1a82dd1c`, then one pool for the process with 4.4, `2e806792bd`;
after section 1's reading).** The owners of `crates/wz-capi-coop/src/engine/owners.rs` are this
structure: each owner waits in a readiness set of its own, registered once
(`LinkWaits::ready_set`), on the faces it was given, and steps a face its wait found ready under
that face's session alone; the session's seat waits only on what no owner owns (its ports, faces
not yet up or given back, its groups, its own entry and timers). Arm W's build has them: `os-host`
turns on `read-team` and `peer` turns on `listen`, the terms on which
`crates/wz-capi-coop/build.rs` sets `wz_owners` on a host's stack. So the re-read of section 1
(M0) reads 4.2, 4.3 and 4.4 at once, and what it leaves is read against the 4.5 row of all four.

### 4.4 One pool of owners for the process, as wide as its CPUs

**What.** The team is 2 threads (`engine.rs:5765`), upstream's default worker count; the tokio
arm reads with one thread per face, 4 at 4 publishers. Where the callback does work (the 1 us
cell), the number of callbacks that run at once bounds the throughput whatever the per-message
overhead: on the server's two whole cores a team of 2 runs 2 callbacks at once, the tokio arm up
to 4. With 4.1 to 4.3 alone the 1 us cell is predicted to LOSE (4.5).

**The structural replacement.** With 4.3's ownership the owners are no longer the session's:
one pool of owners serves every session of the process, as upstream runs every link's receive
task of every session on one runtime of the process (`commons/zenoh-runtime/src/lib.rs` @
`pub static ref ZRUNTIME_POOL: ZRuntimePool = ZRuntimePool::new();`, the task spawned on its
receive runtime at `io/zenoh-transport/src/unicast/universal/link.rs` @
`.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`). Each session keeps one thread of its own,
its seat (the ports, the faces not yet established or not ownable, its groups, its own entry and
its timers); the threads that own faces are the pool's. A width chosen per session instead (as
many owners as CPUs for each session's read task) grows the threads as sessions times
min(faces, CPUs): on a host of 32 CPUs each session made 17, and the host's bound of threads
(`WZ_LIMIT_HOST_THREADS`, 64 by default) refused the read task of the fourth session started at
once (`NoThread`), which is how the listening tests' leg failed 29 of its tests on such a host.
With the pool the threads are at most one a session plus the pool's width, whatever the sessions.

- *Width.* min(max(the CPUs the process may run on, 2), 16): `sched_getaffinity` on a Linux
  host, the online CPUs on another Unix, the process's affinity mask on Windows; the floor of 2 is
  upstream's receive workers (`commons/zenoh-runtime/src/lib.rs` @
  `#[param(worker_threads = 2)]`), which upstream runs on a host of one CPU too, so the callbacks
  of two faces run at once there as upstream's do, and the host's count where it cannot tell. The
  process's `ZENOH_RUNTIME` variable replaces it where it names the worker threads of upstream's
  receive runtime (`rx`, or the runtime `rx` hands over to), read as RON at the process's first
  open, which a text upstream's reader refuses refuses with every open after it
  (`OpenError::RuntimeVariable`); a count the program names comes before both, as it is, one among
  them, from the next owner made on (`name_read_team`, moved from the session to the pool, as the
  variable names the process's runtime and not a session's). `read_team_width` reads the width.
  The floor is the read team's (`read-team`) alone: an image of one thread, an MCU's and the
  pico preset's among them, has no pool and makes no owner.
- *Owners driven by an executor.* An owner is its turns and its wait on its set. By default each
  owner is a thread of the pool's; a program whose executor runs the receive work installs a
  driver once (`drive_read_team`, `driven-reader`), and each owner made from then on is handed to
  it (`DrivenOwner`) and turned by its tasks, waiting on its set's descriptor
  (`DriveHandle::Set`) by the executor's readiness, as upstream's receive tasks run on the workers
  of its receive runtime. Unnamed, a driven pool is as wide as its most (16), whatever the
  variable names (the executor reads it for its workers): an owner is then a
  task, the executor's workers bound how many turn at once, and each face is an owner of its own,
  as each link's receive task is upstream, so no face waits on another face's callback.
  `wz-zenoh` on a POSIX host turns its owners on that runtime, so its callbacks run on its two
  workers, any two links' at once. An owner its driver drops before it ended gives its faces back to
  their seats. A session's read a driver of the library's makes (`arm_driven_team`) gives its
  faces to the pool as the library's read task does; a read a program's own driver makes
  (`arm_driven_reader`) reads its faces alone, its driver's contract.
- *Made as needed.* No owner is made at a start. The seat gives an established face to the pool;
  the pool makes an owner where every owner made holds a face and the width allows one more, and
  gives the face to the owner holding fewest otherwise. An owner that has held no face for one
  linger ends and gives its thread back, so a process with no face established holds no owner, and
  a session's close gives back what its start took.
- *One set an owner, many sessions in it.* An owner's readiness set (4.3) holds faces of any
  session, each under a key naming the session's place in the pool's register and the face's row.
  A turn of a face takes that face's session lock alone, in the form 4.1 leaves it; the pool's own
  lock is taken to give, take back or move a face, never per message. The lock order is the
  session's, then its reader's, then the pool's. An owner's wait is bounded by the earliest due of
  the faces it holds, of whichever session. The per-face state an owner kept to itself (the face's
  wait entry, whether it is fresh) moves into the session's row, so a face can change owners. A
  session's registration holds the session's engine only while one of its faces is owned, so the
  pool never keeps a closed session standing.
- *Of one kind.* The pool's sets are of the kind the first set made is: the kernel's on a Unix
  host, the sockets' events on Windows. A set refuses to hold a handle of another stack's (its
  hold answers `false`), and a face it refuses stays with its seat; a session whose stack makes no
  set (a program's own transport, both stacks side by side) starts its team of leaders as before
  4.3 and gives no face to the pool.
- *Given as soon as it is up.* The seat gives a face at the first pass that holds its slot once
  its link is up: a pass gathered whole, or a pass on the kept set whose wait found the face ready,
  so a quiet session's face is not left with the seat until its wait's bound.

**What does not break.**

1. *A session's stop, restart and close take its faces back first.* The stop moves the session's
   run under its reader's lock, as today, and marks its registration leaving there, so the seat
   gives no face more. It then takes the pool's lock, wakes every owner holding a face of the
   session, and waits on the pool's condition until the session's count of owned faces is 0. An
   owner woken lets go of each face of a leaving session after the turn it is in: the face out of
   its set, the row's mark cleared, the count lowered, the condition told. The faces are then the
   seat's again (`back_unowned`), and the seat's thread is joined as today. A stop called on a
   thread of the pool, from a callback, lets go itself of every face of the session that thread
   holds (the set's let-go is callable from any thread) and waits only for the others, so it never
   waits for its own turn; upstream moves its link's removal off the receive task for the same
   reason (`io/zenoh-transport/src/unicast/universal/link.rs` @
   `// Spawn a task to avoid a deadlock waiting for this same task`). A restart is a stop and a
   start: the start clears the leaving mark under the reader's lock, and the seat gives the faces
   again as they come; a mark of the run before is told from the new run's by the run it carries
   (4.3). A stop or a start made from a callback that an owner runs in a turn of the same session
   is refused as one from the read task's own thread is (`CalledFromReadTask`); the close made
   there goes on, letting go itself of the faces the calling owner holds and waiting for the
   others. An owner counts a face off its session only once the face is back with the seat, so a
   stop that returns finds every face its run gave the seat's again. The close stops the read task
   before anything else (`close`), and closes the links only
   after: no face is let go of after its socket closed, so a descriptor number the close frees and
   another session's socket takes is never let go of from a set by mistake. A stop that waits on a
   callback in flight on another owner waits for it, as zenoh-pico's close waits for the callbacks
   in flight; one whose callback waits in turn for the stopping thread deadlocks as a join of
   today's team would.
2. *A callback that blocks stops one owner, not the sessions behind it.* An owner marks when its
   turn began and clears it when the turn ends, and turns each face it holds under a claim of its
   own, so the read slots of its other faces are free while one face's callback runs. While any
   owner is in a turn, the owners that hold no face bound their waits by the stall bound (an owner
   holding faces waits for them alone, so a stuck turn costs its waits nothing); one that finds an
   owner in the same turn at two looks takes the stuck owner's faces whose read slots are free:
   each out of the stuck set and into its own, its mark moved, under the pool's lock, the face's
   read slot held over the move. At a turn's begin, where every other owner running is in a turn,
   the width allows one more, and another owner runs or the turning one holds two faces or more,
   the pool makes a spare owner, which holds nothing and watches. The stuck owner, when its callback returns, reads its faces again from
   the marks and finds the moved ones gone. So a session whose callback blocks holds the face it is
   on and nothing else: every other session's faces go on while fewer owners than the width are
   stuck. With as many stuck as the width (one, on a host of one CPU or a width named 1), every
   face waits, as every receive task waits on upstream's runtime when all its workers are in a
   callback. Making an owner past the width for a stuck one (as tokio's `block_in_place` does)
   is not part of this.
3. *A thread the host does not give refuses nothing.* The read task's start makes the seat only,
   so its one refusal stays the seat's (`NoThread`), as today. Where the pool asks the host for
   an owner and gets none, the face goes to the owner holding fewest; where the pool has no owner
   at all, the face stays with its seat, read as before 4.3. Neither is an error to the program.

*No counterpart.* The team's tests of a row lent to a pass and given back while another read
sits in the seat have none here: an owner holds a face from its give until the face goes, so no
row is lent and given back per message, and the seat's wait names no owned face.

**Measured.** The listener of two peers that put 20,000 each (a debug build, the listening tests'
measurement): the seat took the session's lock 28 times for the 40,000 puts, the session's turn
14 times, the gathered waits 14, and the takes through `live` other than the sample's dispatch
28; the dispatch takes it once a put, in the form 4.1 leaves it. Before the pool the read task of
one thread took it at its seat once a put (40,004), and a team took it at its seat 52,549 times,
for the session's turn 11,800 and for a gathered wait 12,364. A test holds the first four below
one in 16 puts (`tests::listen_host`).

**The host's threads.** The read team ships in the zenoh-c preset alone (`wz-capi-c`'s `os-host`),
whose limits are zenoh's (`wz-session-core/limits-zenoh`): the host's pool of threads is 1,024
there, the default of 64 being zenoh-pico's, one word of taken bits (`wz-host-sync`'s
`limits_generated.rs`). Upstream bounds no threads by sessions at all: five runtimes of one or two
workers each, and up to 50 blocking threads each (`commons/zenoh-runtime/src/lib.rs` @
`max_blocking_threads: 50,`). So the team's legs build with the preset's limits. The tests of
`tests::listen_host` share one process's threads; 16 of them at once (`--test-threads=16`), five
runs each: with 64, the team of 4.3 failed 12 to 18 tests a run (`NoThread`), the tree before 4.3
4 to 6, and the pool 2 to 5; with the preset's 1,024 the pool failed none in 15 runs of 16 and one
test in the other, which is not of the threads. A build of a team with 64 is no invalid form, only
one whose program opens fewer sessions at once: with the pool its threads are one a session and
the pool's width, so 64 holds 48 sessions with their read tasks.

*A stuck turn.* An owner's turn is stuck once another owner has seen it at one count of turns for
two of the watchers' waits (`STALL_MS`), on the host's monotonic clock (`Seen::look`). Counted in
looks instead, an owner holding faces, which looks at every wake of its own, judged a turn stuck
whose two looks came within a short turn, and took its faces: the two faces of a round trip then
lay on one owner, each side's waits counted twice. The owners are built only for a host's target
(POSIX or Windows), whose stacks are the ones that make readiness sets.

*A marked wait.* A callback that knows it is about to wait for what another face brings marks its
owner blocked (`CoopEngine::blocking_in_callback`, a guard held for the wait): the owner's other
faces are taken at once, with no time for the clock to judge, and the blocked owner is not counted
in the width, so a pool one owner wide still makes the owner the wait needs. Upstream's callback
calls `tokio::task::block_in_place` for the same wait, which hands the worker's other tasks to a
thread of their own.

**Expected.** For one session nothing of 4.5 changes: the pool's width is the team's. As many
callbacks at once as the tokio arm where the faces are as many as the CPUs, with less overhead
each: the 1 us cell wins (4.5). Beside it, the tokio arm pays allocations the cooperative arm does
not (2.3), which section 4.5 counts in its 1,350 ns. For many sessions the threads are N + min(CPUs,
16) for N sessions where they were N times 17: a test opens sessions and asserts it of the
threads the host's pool gave, in a process of its own, since the owner pool is the process's.

### 4.5 The ratio to tokio each step reaches [estimate]

The model: arm P as read (1,350 ns per message at 0 us). Arm W's 7,046 ns split as 3.6 us of
convoy (4.1), 1.3 us of one batch per message (4.2), 1.2 us of pass machinery (4.3), of which
about 0.8 us goes once 4.2 makes a pass carry many messages, and 0.9 us of the delivery itself,
taken as 0.7 to 1.0 us at the end. Each subscriber is taken as saturating the CPU it can use on
the server's two whole cores: the tokio arm's four face threads 2.6 cores' worth (an SMT pair
counted as 1.3 cores), a team of 2 two cores, a team as wide as the CPUs 2.6. The throughput is
that CPU divided by the CPU per message. The read agrees at 0 us (0.19 against a CPU ratio of
1,350 / 7,046 = 0.19, today's team spending its CPU in the convoy). At 1 us the read, 0.81, puts
arm W's overhead at that load at about 1.2 us a message already, about 1.0 us after 4.1 and
0.95 us after 4.2 (2 / (1.2 + 1) against
2.6 / (1.35 + 1)): a slower callback breaks the convoy up (4.1), so the 1 us column moves little
until the team is as wide as the tokio arm's threads.

| after | W CPU per message, 0 us | W / P CPU, 0 us (lower wins) | W / P throughput, 0 us (higher wins) | W / P throughput, 1 us |
|---|---:|---:|---:|---:|
| now (read) | 7,046 ns | 5.2 | 0.19 | 0.81 |
| 4.1 | 3.4 us | 2.5 | 0.31 | 0.88 |
| 4.1 + 4.2 | 1.3 us | 0.96 | 0.80 | 0.92 |
| 4.1 + 4.2 + 4.3 | 0.7 to 1.0 us | 0.52 to 0.74 | 1.04 to 1.46 | 0.90 to 1.06 |
| 4.1 + 4.2 + 4.3 + 4.4 | 0.7 to 1.0 us | 0.52 to 0.74 | 1.35 to 1.9 | 1.2 to 1.4 |

The CPU per message wins from the third row (the second is a tie); the throughput wins in both
cells only in the last.
Only the last row wins every cell, so the four are one plan: each lands on its own and is read
against its row, and the plan is judged on the last. Two conditions the model cannot see, both
read by section 5 before the first line: that arm P's 0 us cell is bound by its subscriber and
not by its publishers (M1 on the publishers' CPU); and that arm W's publishers, once 4.2 batches
them, keep up with a subscriber 1.35 to 1.9 times faster than arm P's (a put that appends to an
open batch pays no system call and no hop to a writer thread, where arm P's pays the hop).
Should the first fail, the 0 us cell is the publishers', and 4.2 is what wins it.

## 5. The measurements that decide

The programs are those the run built, under `$WZ_ARTIFACTS/target/pico-compare/parity/c-engines/bin`
(`work_sub_P`, `work_sub_W`, `z_pub_thr_P`, `z_pub_thr_W`), each linked against its own arm's
library by its rpath, so the arms can be mixed. `SRV` and `CLI` are the CPUs the run printed
(`server_cpus`, `client_cpus`).

```sh
B=$WZ_ARTIFACTS/target/pico-compare/parity/c-engines/bin
EP=tcp/127.0.0.1:27447
# S: the subscriber's arm, Q: the publishers' arm (P or W)
taskset -c "$SRV" "$B/work_sub_$S" -m peer -l $EP -k test/thr -w 0 -n >sub.out &
SUB=$!; sleep 1
for i in 1 2 3 4; do
  taskset -c "$CLI" "$B/z_pub_thr_$Q" 8 -m peer -e $EP --no-multicast-scouting >/dev/null &
done
sleep 3
# M1: system calls, switches and CPU of the subscriber over 10 s; divide by the messages
# work_sub counted in the same 10 s (two of its report lines)
perf stat -e task-clock,context-switches,cpu-migrations,syscalls:sys_enter_futex,\
syscalls:sys_enter_poll,syscalls:sys_enter_recvfrom,syscalls:sys_enter_read,\
syscalls:sys_enter_write -p $SUB -- sleep 10
# M2: per thread, voluntary and involuntary switches
pidstat -t -w -p $SUB 1 5
# M3: where the CPU goes, and how much of it is the lock's sleep and hand-over
perf record -g -p $SUB -o sub.data -- sleep 5
perf report -i sub.data --no-children --stdio --sort sym
perf lock contention -b -p $SUB -- sleep 5
# M4: bytes per recv on the subscriber, sends per message on one publisher
bpftrace -e "tracepoint:syscalls:sys_exit_recvfrom /pid == $SUB/ { @bytes = hist(args->ret); }
  interval:s:5 { exit(); }"
perf stat -e syscalls:sys_enter_sendto -p "$(pgrep -n z_pub_thr_$Q)" -- sleep 5
kill %1 %2 %3 %4 %5
```

M1 to M4 on the four mixes (S, Q) = (W, W), (W, P), (P, W), (P, P), and on arm W' = arm W built
with `WZ_COOP_VALUE_LOCKS=off` (the one-lock form, `crates/wz-capi-coop/build.rs`: no
`wz_leaders`, so one thread of the team reads at a time) against the W publishers.

| hypothesis | what holds it | what refutes it |
|---|---|---|
| 4.1 convoy | on (W, W): futex calls and switches per message of 1 or more; `RawLock::lock_contended`, `hand_over`, `futex_wait` and `schedule` the top of M3; W' clearly below W per message | futex per message far below 1, or W' no better than W |
| 4.2 one batch per message | M4: a publisher `sendto` per message near 1 under Q = W, far below 1 under Q = P; the subscriber's bytes per `recv` far smaller under Q = W; (W, P) far below (W, W) per message | (W, P) as costly as (W, W) per message |
| 4.3 pass machinery | `poll` and `write` (the `eventfd`) per message near or above 1 on (W, W) and still on (W, P) once 4.1 is out of the way (W') | `poll` per message far below 1 on (W, P) |

The three are not exclusive. The order of the replacements follows what M1 to M4 attribute:
4.1 first if the futex share of M3 is the largest; 4.2 is independent of the subscriber's code and
lands on its own; 4.3 is worth its size only once 4.1 and 4.2 have made a pass carry many
messages.

## 6. Not claimed here

- No figure of section 4's "Expected" or of 4.5's table is measured; each is what its replacement
  is held to, and a step that lands short of its row is read again before the next.
- That arm W loses on the 1 publisher cells as well: this note reads the 4 publisher cells only.
- Anything about the pico C ABI's one-thread builds, which have no team, no hand-over between
  reading threads and, per 4.2, the same one frame per put as zenoh-pico.

## 7. The re-read after 4.2 to 4.4 (M0, 2026-12-07)

`scripts/pico-compare.sh parity c-engines`, run `host-c-engines-20261207T140552-2188552`, tree
`c7c018e604` (4.2, 4.3 and 4.4 in it), 24 boots of each arm on one Linux host, the arms of
section 1. W / P (P = the tokio engine):

| cell | W / P | verdict |
|---|---:|---|
| `fanin_1p_0us_8B` throughput | 0.235 | LOSS |
| `fanin_4p_0us_8B` throughput | 0.338 | LOSS |
| `fanin_4p_1us_8B` throughput | 0.418 | LOSS |
| `fanin_1p_0us_8B` subscriber CPU per message | 3.77 (1,611 against 427 ns) | LOSS |
| `fanin_4p_0us_8B` subscriber CPU per message | 0.80 | WIN |
| `fanin_4p_1us_8B` subscriber CPU per message | 0.60 | WIN |
| `rtt_us` | 1.19 | LOSS |

The product of the two per boot reads the cores each subscriber used: arm W 0.88 (1p) and 1.00 (4p,
both work cells), arm P 1.0 (1p) and 3.9 to 4.0 (4p). Arm W does less work per message than arm P
with four publishers and still loses their throughput: it reads on one core where arm P reads on
four.

### 7.1 What the programs do, read off the processes

The same binaries (`target/pico-compare/parity/c-engines/bin` of the run), run on one host with
the subscriber on 4 CPUs and the publishers on 4 others, read by each thread's CPU ticks over 3 s
and by 40 stacks of every thread taken 150 ms apart (`gdb` stopping the process; the host's
`perf` is closed to the user, `perf_event_paranoid` 4). The host was shared, so the shares below
are of samples, not times.

- **Threads.** Arm W's subscriber has three threads: the program's, one read task and the
  keep-alive thread (`wz-lease`); every tick of the read is on the read task, with one publisher
  and with four. Arm P's has one face thread per publisher (`wz-capi-face`), each busy.
- **Why one reader.** The faces go to the pool's owners only where the session admits more than one
  reader (`CoopEngine::give_owner`, `engine/direct.rs`: `sole_reader`), which is the
  `concurrent-reads` policy; its default is `off` (`ConcurrentReads::DEFAULT`,
  `wz-session-core/src/policy_generated.rs`), as in the profiles `standard` and `fixed-keys` of
  `deploy/wz-config.toml` (`on` in `extended`), and the zenoh-c ABI's open selects nothing else. So 4.3 and 4.4 are built into arm W and never reached:
  its read is the seat's pass (`lead_read`) over every face.
- **The subscriber's read task, one publisher** (40 stacks): `recv` 10, `poll` 9, `memcpy` 5 and
  `memset` 3 directly in `lead_read`, the walk of the records and their delivery 13. The two copies
  are the pass's own: `lead_read` makes its `Claims` (a `BoundedVec` of `MAX_FACE_SETS` claims,
  inline) and `ReadyRun` anew at each pass, zeroing 48,056 bytes (`memset` of `0xbbb8`) and then
  moving 48,048 (`memcpy` of `0xbbb0`), about 96 KB written per pass whatever it read.
- **The publisher's put loop** (40 stacks): `send` 19, each of 21 to 77 bytes, one to five puts of
  8 bytes; `face_table::next_held` 12, the put's walk of the face table to the faces it sends on;
  the keep-alive thread waits on a contended lock (`lock_contended`) in 23 of its 40. The publisher's thread runs
  at a whole CPU (arm P's at 0.8) to put about as fast as the subscriber reads.
- **Why the batches are small.** A sender writes the paced window itself once the quiet floor
  (8 us) has passed since the link's last write (`paced_quiet`, `wz-session-core/src/transport_tx.rs`),
  so a publisher that puts every 2 us writes one batch per 8 us, a few puts each. The tokio
  writer's rule asks one thing more past the floor: that the link heard something since the last
  flush, or was quiet for the batching time limit (`a_sender_may_write`,
  `wz-runtime-tokio/src/writer_queue.rs`); a one-way stream has neither, so its puts are the
  writer's and leave in full batches. The paced window has the floor and not the second half.

### 7.2 The replacements, largest first [estimate]

- **R1, the zenoh-c preset reads its faces on the pool's owners.** Upstream reads each link on its
  receive runtime (`io/zenoh-transport/src/unicast/universal/link.rs` @
  `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`), so the preset's contract is concurrent
  reads; the zenoh-c ABI's open selects `concurrent-reads` `on`, as the profile `extended` does,
  the pico C ABI's keeps zenoh-pico's one reader. Moves the 4p cells: from one core to as many as
  the faces and the pool's width (4 here), at 0.8 of arm P's CPU per message. Made so in the
  preset's definition alone: zenoh's and zenoh-c's own value of the policy is `on`
  (`[policy.original_default]` of `concurrent-reads`, `deploy/wz-config.toml`, citing the
  line above), so `SessionPolicy::of_original` opens a session of either at it; the capability is
  the zenoh-c ABI's, in its default build (`wz-capi-c`'s `concurrent-reads`, which carries the
  read team `os-host` named before), and zenoh-pico's value stays the default `off`.
- **R2, the paced window keeps the writer's rule whole.** A sender past the floor writes the window
  only where the link heard something since the last write or the batching time limit passed, as
  the tokio writer's `a_sender_may_write`; otherwise the keep-alive thread writes it at the limit
  or when it fills. A one-way stream's batches then fill; a conversation's turn still leaves at
  once. Moves the publisher's `send` (half its samples) to a few per thousand puts, and the
  subscriber's `poll` and `recv` per message with it. Made so in `TxConduits::paced_may_write`
  (`wz-session-core`), which reads a count of the transport messages the link received
  (`SessionLinkActions::stamp_rx_activity`) against the count the last write took, and the limit
  from the session's queue. The window, its count and every send's question whether it is paced
  are the feature `paced-window`'s, which only the coop engine's `lease-beside-read` carries, so
  a pico build holds none of them.
- **R3, the pass keeps its claims.** `Claims` and the ready run held by the seat across passes
  (`ReaderOwn`), cleared by length, lent by reference to the turn and the give-back, as the ready
  run of the pump already is (`ReadyRun`, `engine/direct.rs`): no 96 KB per pass. Moves the 1p
  CPU per message by the copies' share (8 of 40) and the round trip, which pays a pass on each side.
- **R4, a put reaches its faces without walking the table.** The put's faces from a list of the
  held places kept as they are taken and let go, not a walk of every place
  (`face_table::next_held`, 12 of 40 of the put loop); or, with AP-9, from the publisher's held
  route.

R1 to R4 are each read again on the c-engines family before the next. The pico C ABI is held to its
size and to no allocation after its open: it paces no window (its keep-alives go from the read), and
since R2 its build carries none (`paced-window` off), so R2 only takes code out of it; R3 and R4 run on its path, and their reports name its pico tests.

## 8. The re-read after R1 to R3 (2026-12-10)

`pico-parity-c-engines`, tree `e43af43c74` (R1, R2 and R3 in it), W / P (P = the tokio engine):

| cell | W / P | verdict |
|---|---:|---|
| `fanin_1p_0us_8B` throughput | 0.400 (749 k against 1,872 k messages a second) | LOSS |
| `fanin_4p_0us_8B` throughput | 0.435 | LOSS |
| `fanin_4p_1us_8B` throughput | 0.748 | LOSS |
| subscriber CPU per message, the same three cells | 0.611, 0.420, 0.786 | WIN |
| `rtt_us` | 1.404 (36.5 against 26) | LOSS |

The subscriber no longer decides: it takes less of a core per message than arm P's in every cell.
The throughput cells are the publisher's, which puts at 1.34 us a message (10,857 instructions,
`callgrind` over `z_publisher_put`).

### 8.1 The publisher's put

- **5,540 of its instructions walk the face table** (`face_table::next_held`): a put looks at
  every place the table has, 1,001 in this preset, for the one or four that hold a face. R4, done
  as the table's end: the kinds column ends at the last place held, so a walk is as long as the
  faces taken and not as the table.
- **The rest is the general publish.** The zenoh-c publisher declares a write filter, as upstream's
  does, and a filter's put went by the options path, under the session's lock; the tokio engine
  has a door of its own for it. Done by lifting the filter (`SessionApi::lift_write_filter`): its
  Interest and its matching status stay, its row holds none of its publisher's writes back, and
  the put of a publisher with no options is the prepared put of any plain key, which takes a
  face's send place and nothing of the session.

### 8.2 The round trip

- **Both ends sleep at every turn.** Arm P reads on past a drained socket for up to 50 us
  (`rx-busy-poll`) and is measured 14 us a round trip faster for it; arm W's owner went to
  `epoll_wait` at once, so each message paid the wake of an idle processor, twice a round trip.
  Done in the pool (`OwnerPool::wait`): an owner looks at its set without sleeping for the same
  budget first, and not at waits whose last looks found nothing.
- **A `sched_getaffinity` at every turn.** The owner asked the pool's width before the tests that
  need no call of the host's. Done by asking it last (`OwnerPool::turn_begins`).

## 9. The reading the swap moved on

Run `host-c-engines-20261211T050951-25`, 24 boots of each arm, W / P (P = the tokio engine) with its
95% interval. Every cell is won, which is what decision 5 of `docs/design/tokio-engine-exit.md` asks
of a default that moves.

| cell | W / P | better |
|---|---:|---|
| `fanin_1p_0us_8B` throughput | 1.084 [1.078, 1.089] | higher |
| `fanin_4p_0us_8B` throughput | 1.187 [1.179, 1.205] | higher |
| `fanin_4p_1us_8B` throughput | 1.402 [1.399, 1.406] | higher |
| subscriber CPU per message, the same three cells | 0.508, 0.387, 0.713 | lower |
| `rtt_us` | 0.963 [0.945, 0.981] (25.4 against 26.4) | lower |
| peak resident set of the round trip's program | 0.630 [0.626, 0.636] | lower |
| code bytes of the library | 0.485 | lower |
