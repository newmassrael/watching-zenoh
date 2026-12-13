# Lane capi-c-receive-1128: the zenoh-c family's receive, by stage

Status: reading and four steps, 2026-11-28, on branch `capi-c-receive-1128` (from `origin/main` with
`int-1128m` merged). Nothing was built or run by this lane. The figures are the callgrind files of the
first `scripts/pico-compare.sh subprofile-c` run with the W arm built in the programs' header arm
(tree `4738110d4b`, host run `host-20261128T100851`), re-read per function as the difference of
the `n=12000` and `n=2000` windows over 10,000 messages. Every number below is Ir per received
message, 8-byte payloads over TCP, the subscriber listening and the publisher dialling in.

## 1. The cell

| arm | Ir per message | net of the idle run |
|---|---:|---:|
| P, zenoh-c 1.10.2 | 7,104.2 | 7,207.5 |
| W, `wz-capi-c` (`wz-zenoh-c_defconfig`) | 12,694.5 | 12,779.2 |
| W/P | **1.79** | 1.77 |

The pico ABI's receive is 0.79 of zenoh-pico's (`subprofile`). Section 3 says why this one is not.

## 2. W's receive by stage

W runs the AP engine. The session has a multi-thread tokio runtime of its own (`open_blocking`,
`crates/wz-capi-core/src/drive.rs`), and under `FaceDrive::PerFace`, which `wz-capi-c` opens with
(`crates/wz-capi-c/src/session.rs`), each accepted face is driven on a thread of its own with a
current-thread runtime (`GateFaces` -> `run_on_own_thread`). Each face is a whole `TokioSession`,
with its own observer behind a mutex, and `SharedSession` (`crates/wz-capi-core/src/faces.rs`)
multiplexes the C entities over the faces.

| stage | functions (inclusive) | W |
|---|---|---:|
| the session runtime's worker, woken once a message and running nothing | `multi_thread::worker::run`: park, I/O driver turn, `ScheduledIo::wake` of the face thread's waker, `mio::Waker::wake` | 978 |
| the session's drive thread (scouting, wall-clock driven, not per message) | `open_blocking` thread | 250 |
| the face thread's runtime: park, turn of its eventfd, clock, metrics | `run_on_own_thread` minus the face's poll | 1,399 |
| read gate | `Pausable::poll`, `ReadGate::note_poll` | 166 |
| the drive loop's own work | `drive_core` self 468, `SessionDrive::head` 583, three `Instant::elapsed` 291, `Sleep` 139, `Notified` 137, `select!`'s `thread_rng_n` 89, `ParkedLoops` 49, `Turn` 42 | 1,798 |
| read the link | `InboundLink::poll_event` (`poll_framed` 1,150, of which the socket read 442) | 1,346 |
| decode and judge the frame | `dispatch_unit` (decode 584, `read_plain_puts` 579, the rest of `decide_unit_in` 325), `poll_and_dispatch_one` self 187 | 1,844 |
| the outcome's drop | `drop_glue<DriverLoopOutcome>` (the frame's `Arc<dyn RxStorage>`, the put list) | 367 |
| the observer's table walk, every plane | `SlotObserverOf::dispatch_event_among` self 159, the empty reply, query, remote, liveliness tables 236 | 395 |
| subscriber match and staging | `SubscriberPeer::dispatch_iteration_event` self 251, `DeferredSampleSink::plain` 464 and `plain_frame_end` 337, list growth 125, frees 95, alias 51 | 1,365 |
| the deferred drain | `DeferredFireQueue::drain_marked` x2 minus the C callback: cell ticket and job 576, queue 270, frees 190, `BTreeSet` of running batches 160 | 1,235 |
| the C callback | `make_subscriber_callback` 357 (`SampleMarshal::reload` 280), the row's closure 60 | 417 |
| `SharedSession::dispatch`'s epilogue on every event | self 288; `sweep_expired_queries_staged` 159, a clock read 106, `take_owed_declarations` 83, `Draining` 80, `RegistryHold` 62, `take_pending_final_rids` 39, `drain_get_prunes` 33, the owed list's drop 30 | 895 |

P's line, by the same reading: tokio's worker (park, driver turn, scheduling) about 3,300; the
transport's `read_loop` 3,742, of which the link's `read_exact` 882 and the routing and the
callback (`DeMux::handle_message` -> `route_data` -> `send_push` -> the C closure) 798. zenoh-c
reads, routes and calls back on one worker of one runtime, with one registration of the socket.

### 2.1 The thread hop

The face's socket was never moved to the face thread's reactor. A dialled face's leg rebinds it
(`drive_face_on`, `session.inbound.rebind_to_current_runtime()`), but an accepted face is spawned
by the accept loop through `FaceExecutor::wrap`, and `drive_face_shared` read on the face thread
through the registration the accept made on the session runtime. Every message: the session
runtime's worker leaves `epoll_wait`, turns its driver, wakes the face thread's `block_on` through
its eventfd (a write system call, `mio::Waker::wake` 0.82 per message), and parks again; the face
thread then leaves its own wait for that eventfd. The 978 above is the worker's half; the face
thread's eventfd turn is inside its 1,399.

Even a rebound reader left the hop's first half. `TcpRead::rebind_to_current_runtime` registered a
duplicate of the descriptor and dropped the read half, but tokio's `into_split` halves share one
`TcpStream` and so one registration, which the write half kept alive with readability in its
interest: every segment still woke the runtime that made the link.

The read of `current_thread::Handle::wake_by_ref` (tokio 1.52.3,
`src/runtime/scheduler/current_thread/mod.rs` @ `If we are already running on the runtime, then
it's not required to wake up the runtime.`) settles the remaining eventfd write: a wake of the
`block_on` future from the thread's own driver does not unpark, so once the socket is the face
thread's own the write goes with the hop and the future needs no move into a task.

## 3. Why the pico ABI's receive is 0.79 and this one 1.79

The pico ABI runs on the cooperative engine (`wz-capi-coop`): one read task reads the face where
the bytes lie, the sans-I/O transport judges the frame, and the subscriber's row calls its callback
directly (`crates/wz-capi-coop/src/engine/direct.rs`). There is no runtime whose worker the socket
wakes, no second thread, no observer mutex, no staged job and no per-face session: the layers of
`docs/c-abi-architecture.md` section 3, L0 to L3, each hold their own fact once.

`wz-capi-c` runs the AP engine, which keeps every one of those layers twice: a tokio runtime per
session and one per face (L0), a whole `TokioSession` per face behind `SharedSession` (L3 held per
face, then once more across the faces), and a delivery that stages the callback on a queue because
the face's observer is locked while it matches (section 2: 1,365 + 1,235 + 895 against a callback of
417). The read and the decode (1,346 + 1,844) are within a few hundred of P's `read_loop`; the
excess is the engine around them.

### 3.1 Should it run the same receive path?

Yes, at L2 and L3. Section 3 of the architecture is the answer already written: "The AP (tokio)
engine and the router are other DRIVERS of the same L2/L3 ... No engine keeps protocol tables of its
own." The zenoh-c family differs from the pico family only at L0: its callbacks are concurrent across
links (`FaceDrive::PerFace`, a `CClosure` is `Sync`), and its links include TLS, QUIC and websocket,
which need an async driver. So the target is a face thread (or a task, for the async links) that
drives the cooperative engine's sans-I/O transport and its row tables, with delivery by the row's
`Fn` callback (P11) and no deferred queue; the per-face `TokioSession` and `SharedSession` go.
That is phases 4 to 6 of the migration for the AP engine, not a step of this lane: its preconditions
are the one table set (phase 4) and the row's shared-borrow callback across threads, which the coop
engine holds for one read task today.

Until then, the steps of section 4 take out what the AP engine pays that no engine needs: a second
thread woken for each message, and allocations per frame in the delivery.

## 4. Steps

### 4.1 Landed on this branch

| step | commit | what it does | test, and the line whose change turns it red | expected Ir per message |
|---|---|---|---|---|
| A | `c32e05cbe1` | `wz-runtime-tokio` `link_pipeline`: on unix a TCP link's halves have registrations of their own. The reader owns the `TcpStream`; the writer is a duplicate of the socket registered for writability alone (`WritableSocket`, `AsyncFd::with_interest(.., Interest::WRITABLE)`), so an arriving segment, an event of readability, wakes no reactor but the reader's. A rebind now drops the reader's old registration with it. A socket that cannot be duplicated or registered falls back to tokio's split, as every other platform splits. | Two facts, no clock and no count of wakes. `link_pipeline::tests::the_write_half_of_a_tcp_link_is_registered_for_writability_alone`: `split_tcp` gives a reader that owns the stream and a `WritableSocket` whose registration was made with `Interest::WRITABLE`. Red on `split_tcp` falling back to tokio's split, or on `WritableSocket::of` asking for readability. `link_pipeline::tests::a_rebound_reader_reads_on_after_the_runtime_that_made_the_link_is_gone`: the reader is rebound on its own thread, the runtime the link was made on is shut down, and only then are forty bytes sent; the reader takes them all, and the writer, registered on a third runtime, writes and ends the stream. Red on `rebind_to_current_runtime` keeping the old registration (tokio's reactor-gone error), or on halves that share it. | with B: about -980 (the worker's 978) and two system calls per message (the worker's wake and the eventfd write) |
| B | `abcb419db2` | `FaceExecutor::polls_on_its_own_reactor` (default no); `GateFaces` answers yes, and `drive_face_shared` rebinds the accepted face's link at its first poll, on the face thread, as a dialled face's leg does. | `drive::tests::only_a_per_face_node_moves_an_accepted_faces_socket_to_the_faces_thread` and `accept_loop::tests::a_plain_executor_polls_the_drives_on_the_loops_own_reactor`. Red on `GateFaces::polls_on_its_own_reactor` answering `false`. | as A |
| C | `b93663072c` | `wz-session-core` `DeferredFireQueue`: the job list keeps its room across a drain (an empty list is not taken; a run batch's list is handed back), and the running batches are a `Vec` in place of a `BTreeSet` that made and freed a node per batch. | `wz-runtime-tokio/tests/deferred_fire_allocations.rs`: a hundred fires staged and drained allocate nothing (a counting allocator, this thread's allocations only). Red on `take_batch` taking an empty list, or on `restore_storage` not swapping. | about -400: the list's growth 120 and its free, the set's insert and remove 160 and its node |
| D | `19051fe53d` | `DeferredSampleSink`: a frame's job hands its key and item lists back to the sink (`PlainLists`), and the next frame gathers into them, its keys written over the earlier text (`PlainBatch::key_entry`, which looks only at this frame's keys). | `subscriber::plain_lists_tests::a_frame_gathered_in_the_lists_of_the_frame_before_delivers_its_own_keys`. Red on `key_entry` searching every key held, not this frame's. | about -400: three allocations and three frees per frame (the two lists and the key's text), less two short locks |

Expected after A to D: about 10,900 against 7,104, W/P about **1.53**. The pico receive does not
move: none of the four is linked in the pico library (the coop engine has its own links and no
deferred queue). Size: `wz-capi-c` gains the writable registration's code (`WritableSocket`,
`TcpWrite`'s dispatch, about 1 KB) and loses the `BTreeSet<u64>` it held only here; the zenoh-pico
preset cases do not change.

### 4.2 Next, not done here

1. **The dispatch epilogue on every event (895).** `SharedSession::dispatch` sweeps expired gets and
   liveliness gets, drains the local fires, and the session takes the owed declarations, the final
   reply ids and the get prunes, each under a lock, whatever the event was. Each is work a received
   `Put` cannot have made: the session should say what is due (a dirty mark set where the work is
   staged, a deadline the drive's wake already folds in) and the epilogue run only then.
2. **One clock reading a turn (about 600).** Six `tokio::time::Instant::elapsed` reads a message
   (`drive_core`'s `now` three times, the dispatch's sweep, `stamp_rx_activity`), each a
   `clock_gettime` and a subtraction. A turn's time is one fact; read once at the loop head and
   handed down.
3. **The received frame's storage (367 + 221).** The frame is an `Arc<dyn RxStorage>` made and freed
   per frame over a recycled buffer; the arena's slot itself should be the shared owner.
4. **The engine (sections 3 and 3.1).** The rest of the excess is the AP engine's layers; it goes with
   the one table set and the cooperative receive under a per-face driver.
5. **The idle window.** The `n=0` run of W reads 177,432,268 Ir against P's 370,592, 156 M of it
   `memset` on the session's drive thread after the program says it is ready. Not per message, and
   not in W/P, but a start that zeroes about half a gigabyte is a fact the open's reading
   (`open-path-1128`) should own.

## 5. Verification for the main session

Each a single command from the tree's root:

- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib the_write_half_of_a_tcp_link_is_registered_for_writability_alone`
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib a_rebound_reader_reads_on_after_the_runtime_that_made_the_link_is_gone`
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib a_plain_executor_polls_the_drives_on_the_loops_own_reactor`
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib a_frame_gathered_in_the_lists_of_the_frame_before_delivers_its_own_keys`
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --test deferred_fire_allocations` (one test)
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-core --lib only_a_per_face_node_moves_an_accepted_faces_socket_to_the_faces_thread`
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --test wz_runtime_tokio_it deferred_fire` (the queue's existing order and settle tests)
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --test wz_runtime_tokio_it link_pipeline`
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-c`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-tokio --all-targets -- -D warnings`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --features deferred-fire --all-targets -- -D warnings`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-core --all-targets -- -D warnings`
- `scripts/pico-compare.sh subprofile-c` and `scripts/pico-compare.sh subprofile` (the pico receive must not rise)
