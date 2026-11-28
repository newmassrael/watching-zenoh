# Lane capi-c-engine-1128: the zenoh-c family's receive onto the cooperative path

Status: design, steps E1 to E4, the lean receive's receipt, E3 kept neutral for the pico preset,
subprofile-c judged by the receiving threads, and E5a to E5c, 2026-11-28, on branch
`capi-c-engine-1128` (from `int-1128m` at `cd4e64b41a`, `main` `7dad16d25f` merged in at
`143502cab6`). Nothing was built or run by this lane: the figures are the
main session's `scripts/pico-compare.sh subprofile-c` reading at that tip and the per-stage
reading of `capi-c-receive.md` section 2 (tree `4738110d4b`), less what its steps A to D took
out. Every number is Ir per received message, 8-byte payloads over TCP, the subscriber listening.

## 1. The gap

| arm | Ir per message |
|---|---:|
| P, zenoh-c 1.10.2 | 7,615 |
| W, `wz-capi-c` (`wz-zenoh-c_defconfig`) | 11,020 |
| W/P | **1.45** |

What `capi-c-receive-1128` left (its section 4.2), by the stage table of its section 2:

| what | where | Ir |
|---|---|---:|
| the housekeeping `SharedSession::dispatch` runs after every event | `wz-capi-core/src/faces.rs` | 895 |
| six readings of the clock a message | `drive_core` x3, the get sweep, `stamp_rx_activity`, the liveliness-get sweep | about 600 |
| the frame's storage, an `Arc<dyn RxStorage>` made and freed per frame | `poll_framed`, `drop_glue<DriverLoopOutcome>` | 367 + 221 |
| the per-face observer's lock and the staged delivery | `SlotObserverOf`, `DeferredSampleSink`, `DeferredFireQueue` | about 2,500 |

## 2. The two receives, read in the code

The pico ABI (`wz-capi-pico` over `wz-capi-coop`) and the zenoh-c ABI (`wz-capi-c` over
`wz-capi-core` and `wz-runtime-tokio`) share the codec (L1) and the subscriber match: both
call `SubscriberPeer::dispatch_iteration_event` (`wz-session-core/src/pubsub.rs`), generic over
the table (`LocalSubscribers`) and the delivery (`SampleDelivery`). Everything around the match
is held twice.

| layer | `wz-capi-c` today | `wz-capi-coop` |
|---|---|---|
| L0, the wait | a thread per face with a current-thread tokio runtime; `drive_core` (`wz-runtime-tokio/src/session_glue.rs`) races the link, the out-of-band signal, the revision `Notify` and one timer in a `select!` | the read task steps the face's `LinkPump` where the bytes lie (`wz-capi-coop/src/engine/direct.rs`) |
| L0, time | `now()` read twice at the loop head and once at the take; the stamp reads its own | read once a turn and handed down (`stamp_rx_activity_at`) |
| L0, housekeeping | every event runs the get and liveliness-get sweeps and a second drain (`SharedSession::dispatch`) | the timer table: a sweep runs at its deadline |
| L2, the frame | `poll_and_dispatch_one` -> `wz_session_core::drive::dispatch_link_event`; an owned `DriverLoopOutcome` per frame over `RxBytes` (an `Arc<dyn RxStorage>` over a recycled box) | records lent where the datagram lies (`IterationEvent::InPlace`) |
| L3, tables | a `TokioSession` per face, each with an `ApplicationLayerObserver` behind a mutex, and `SharedSession` holding the C entities once more and declaring each on every face | `SessionTables` rows, one per entity, in the session region |
| L3, delivery | `BoxedSink` -> `DeferredSampleSink` (`wz-runtime-tokio/src/session/subscriber.rs`) stages a job a frame on `DeferredFireQueue` (`wz-session-core/src/deferred_fire.rs`); the callback is an `FnMut` in a `DeferredListenerCell`, taken out, called and put back | `RoundDelivery` (`wz-capi-coop/src/engine.rs`) begins a call on the row's latch under the lock; the round hands the sample to the row's `Fn` with no lock held |

So the excess is not the read or the decode (`capi-c-receive.md` section 3) but the engine
around them: L0 decisions taken per event that belong to the wake, an L2 frame owned and freed
per message, and L3 held per face with a delivery that boxes a job because a per-face lock is
held while the rows match.

## 3. The target

`docs/c-abi-architecture.md` section 3: "The AP (tokio) engine and the router are other
DRIVERS of the same L2/L3." For `wz-capi-c` that is: each face driven by the same L2 (the
in-place receive, its records lent) and the same L3 rows (one table set for the session, the
callback in the row as a shared-borrow `Fn`, P11) as `wz-capi-coop`; only L0 differs: a
thread per face over a blocking link, a task for the links that need an async driver (TLS, QUIC,
websocket), concurrent across faces because a C closure of this ABI is `Sync`
(`capi-c-receive.md` 3.1). What goes: the per-face `TokioSession` and its observer, the copies
`SharedSession` declares on each face, `DeferredSampleSink` and the sample plane's use of
`DeferredFireQueue`, and the per-event housekeeping.

The order below takes the L0 facts first (each one owner, as the coop driver holds them), then
L2's frame, then L3's delivery and tables, so that each step lands green on its own and the last
ones change only which engine the face runs.

## 4. Steps

| step | layer | what moves | expected Ir per message | expected bytes |
|---|---|---|---:|---|
| E1 | L0 | the get and liveliness-get sweeps and the drain after them run at the face's deadline wake (the `Lease` event the wake reports), not after every event: a received frame cannot have expired a get, and the wake is armed for the face's earliest deadline (`next_reply_deadline_ms`, the revision `Notify` a get rings) | about -450 (the sweep 159, its clock 106, the liveliness sweep, an empty drain's three locks and the drain depth's two TLS reads) | `wz-capi-c`: a few tens fewer; pico cases: none (not linked there) |
| E2 | L0 | the loop head reads the clock once and the reassembly sweep takes that reading | about -110 (one `clock_gettime` and its `sub_timespec` and millisecond division) | none |
| E3 | L0/L2 | the time of the turn handed to L2: `poll_and_dispatch_one` reads the clock once when the link returns, the stamp takes it (`stamp_rx_activity_at`) and so does the take; precondition: an `_at` form of `dispatch_link_event` beside the one the MCU loop calls | about -110 | none |
| E4 | L2 | the frame's storage: the pool's slot is the shared owner, so a frame is a count taken on a slot and not an `Arc` made and freed with a lock taken to send the box home | about -300 | `wz-capi-c`: a few hundred |
| E5 | L3 | subscriber delivery by the row's shared callback on the AP engine: the row holds the C closure as an `Fn`; the dispatch gathers the calls the rows matched under the observer and makes them after it, in the same dispatch, from a list that keeps its room; no queue job, no cell, no ticket; an undeclare waits on the row's latch for the calls begun, as `LatchedRow` does | about -1,500 (staging 1,365 and the drain's cell, job and queue, less the round's own) | `wz-capi-c`: the deferred sink's code out |
| E6 | L3 | one observer for the session's faces (phase 4 of the architecture): the face's drive reaches its tables without the registry lookup, the `TokioSession` clone and a second lock | about -500 | `wz-capi-c`: down |
| E7 | L2/L0 | a face over a blocking link stepped by the cooperative `LinkPump`; `drive_core` stays the driver of the async links only | the rest of the drive loop's 1,798 | `wz-capi-c`: down |

Expected after E1 and E2: about 10,460 against 7,615, W/P about **1.37**. E1 to E6 together
come to about 7,940 (1.04); E7 is the step that takes the drive loop's own work and is where W
goes under P. The zenoh-pico preset cases do not move in E1 to E4: `wz-capi-core` and
`wz-runtime-tokio` are not linked in the cooperative pico library. E5 and E6 touch shared L3
code (`wz-session-core`) only where a row's delivery is generic, and are to be read against
the pico explain (`explain-pico-client-coop-nostd.json`) before they land.

### 4.1 Landed on this branch

| step | commit | what it does | test, and the line whose change turns it red | expected Ir per message |
|---|---|---|---|---:|
| E1 | `5c9503e3f8` | `SharedSession::dispatch` (`wz-capi-core/src/faces.rs`) runs the get sweep, the liveliness-get sweep and the drain after them only for the `IterationEvent::Lease` a due wake reports; a frame's dispatch ends with the drain `dispatch_iteration_event_with` already makes, which is what runs a fire a C thread staged on the face | `faces::dispatch_wake_tests::a_due_get_is_swept_at_the_wake_and_not_by_a_frame` (`query`): a get of one millisecond on an established face, twenty milliseconds past it a `Poll` event dispatched leaves its final uncalled and a `Lease` event calls it once. Red on `deadline_wake` true for every event (the sweeps back after each frame), and on the drain after the sweeps taken out (the staged final is not run at the wake) | about -450 |
| E2 | `e734b5b582` | `SessionDrive::head` (`wz-runtime-tokio/src/session_glue.rs`) reads `now` once, hands it to the reassembly sweep and decides the deadline at it; a sweep that reported an eviction ran the observer, so the deadline then takes a reading of its own | `session_glue::tests::a_loop_head_reads_the_clock_once` (`reassembly`): a head lent a counting `now` over an idle session reads it once. Red on the deadline's own `now()` read back after the sweep | about -110 |

| E1, its wake under traffic | `7a9a3f7a7b` | no code moves: E1 moved the get sweeps off frames, so under steady traffic a get's deadline is kept only if every get leg rings the face's revision `Notify`. The test drives the face with `drive_session_until_terminal_with_extra_deadline` and the hooks a C face is driven with (`SharedSession::dispatch`, `ingress`, `next_reply_deadline_ms`, `deadline_revised`), over a link the test feeds a peer's Put each millisecond, on paused time, the drive and the test one task. `wz-runtime-tokio-test-support` gains `establish_pair_with_responder_engine` (the responder's engine, standing in `Established`) | `faces::dispatch_wake_tests::a_get_under_steady_traffic_ends_at_its_deadline_wake` (`query`) and `a_liveliness_get_under_steady_traffic_ends_at_its_deadline_wake` (`liveliness-get`): the face leg ends in the `Lease` event of the wake at its deadline, 8 ms, after eight frames. Red on `revised.notify_one()` taken out of `fan_query`'s face leg (or out of `liveliness_get_on_links`): the wake stays at the keepalive's deadline and the leg ends there | 0 |
| E3 | `0162d77856` | every receive stamps the link's last receipt at the time of its turn, which its caller holds: `dispatch_link_event_at` and `dispatch_pending_at` (`wz-session-core/src/drive.rs`) beside the forms that read the session's clock, and the in-place reader's control messages (`dispatch_copied` to `dispatch_control_in_place` or `dispatch_unit_borrowed`) at the datagram's `received_ms`; `observe_control` takes the time, and the out-of-line `stamp_rx_activity` that read the clock is gone. The tokio loop's turn (`poll_and_dispatch_timed`, `session_glue.rs`) reads the clock once, when the link returns or a parked rest is taken, and hands the reading to the stamp and to `SessionDrive::take`; an outcome held by a wake keeps its reading. The cooperative `UnicastRx` hands its turn's `now_ms` to the copying forms too | `session_glue::tests::a_turn_stamps_its_receipt_at_its_one_reading_of_the_clock` (`codec-keep-alive`): one reading, the receipt at it; red on a decode that stamps a reading of its own or a turn that reads twice. `bundle_tests::unicast_transport::the_copying_receive_stamps_each_message_at_the_time_it_is_handed` (`alloc`, `codec-keep-alive`; a unit's rest, parked, at its own turn's time) and `a_control_message_read_in_place_stamps_its_receipt_at_the_time_of_its_turn` (`rx-in-place`, `codec-keep-alive`): red on `observe_control` reading the clock | about -110 (W). Pico: a data frame unchanged (it was stamped at the turn already), a control message read in place one clock read less, the out-of-line stamp out of the text |
| the lean receive's receipt | `04fa154ef7` | a defect, established by reading both lean receives: a lowlatency session's unit that is a bare batch of network messages (`dispatch_lean_unit` on the copying path, `lean_in_place` in place, `wz-session-core/src/drive.rs`) moved the link's last receipt on neither path, while every other transport message does (`observe_control`, `admit_head_in_place`). A lowlatency peer that only sends data marks its keepalive tick as spoken and sends no KeepAlive (`check_keepalive_deadline`), so it was expired one lease after the establishment. Both lean paths now stamp the receipt at the time of their turn once the batch is read whole, as a `Frame` does | `bundle_tests::unicast_transport::a_lean_unit_of_data_keeps_its_lowlatency_peers_lease` (`transport-lowlatency`; the in-place half under `rx-in-place` as well): an established lowlatency session's lease counts from the establishment (CONTROL), a lean OAM unit handed at 7,000 is read as a lean batch (CONTROL) and moves the last receipt and the lease's expiry to 7,000; read in place at 9,000, to 9,000. Red on the `stamp_rx_activity_at` in `dispatch_lean_unit` (or in `lean_in_place`) taken out | 0 on the measured TCP receive (not lowlatency); one store a lean unit. Pico: not linked (no `transport-lowlatency`) |
| E4 | `5d012188fe` | the stream link's frame is a count on a pooled slot. `RecyclingArena` (`wz-runtime-tokio/src/frame_arena.rs`) holds a ring of `Arc<Slot>` made once the link's batch is settled (`OnceLock`, the first settlement stands); `take` takes a slot whose one handle is the pool's (a `taking` flag raised around the judgement, so two clones of one arena, the streams of a multistream link, never take the same slot; an acquire fence orders the last range's reads before the next fill), the frame writes it while it alone holds it, and `FrameArena::hand_up` (which replaces `complete`) hands the slot itself up as the `Arc<dyn RxStorage>`: no `Arc` made, no mutex, no `Weak`, no push home; the slot is free again when its last range drops. A frame read before the settlement, wider than a slot or finding none free is a buffer of its own, as before. `poll_framed` hands its frame up through the arena and no longer bounds the buffer by `RxStorage`; the zero-copy arena's `hand_up` is its completion edge and the `Arc` it made before | `frame_arena::tests::a_frame_handed_up_is_a_count_on_its_slot`: the ring's handle count is 1 free, 2 while filling, still 2 once the frame is handed up and 3 with a range of it; red on a `hand_up` that shares the frame behind a storage of its own. `a_clone_takes_from_the_same_ring_and_never_a_held_slot`: two clones' frames hold the two slots of one ring and a third frame takes neither; red on a clone with a ring of its own or a take that does not judge a slot held. The twelve tests of the arena that stood keep their claims (a slot goes home when its frame drops, a dry pool's frame is a batch wide, the first settlement stands) | about -200 (an `Arc` allocation and its free, two lock and unlock pairs, a `Weak` upgrade and the push and pop of the free list, less a compare-exchange and a store of the flag). `wz-capi-c`: down by the free list's mutex and `RecycledBuf`'s drop. Pico: not linked |

Expected after E1 to E3: about 10,350 Ir a message, W/P about 1.36. The zenoh-pico preset cases
are touched by E3 only on the control-message path (KeepAlive, handshake): its text loses the
stamp function and its clock read; the receive of a data frame does not move.

Expected after E1 to E4: about 10,150 Ir a message, W/P about 1.33.

Landed after main's reading of `30308f0be8` and `53804ecaa3`:

| step | commit | what it does | test, and the line whose change turns it red | expected Ir per message |
|---|---|---|---|---:|
| E3, the preset kept neutral | `01eb75e572` | E3 threaded the turn's time through the in-place reader's control path and the cooperative `UnicastRx`'s copying forms, which grew the zenoh-pico preset cases (client +69 B, API twin +159 B, main's reading of `30308f0be8`) for no instruction the preset spends on a data frame. The copying chain (`dispatch_link_event_in`, `dispatch_unit`, `dispatch_unit_in`, `read_unit_in`, `decode_unit_in`, `handle_inbound_consuming_(in_)into`, `observe_inbound`, `observe_control`) is now generic over a `Receipt` (`wz-session-core/src/session_actions.rs`): `TurnTime(ms)`, the reading a loop took for its turn (the tokio loop, through `dispatch_link_event_at` and `dispatch_pending_at`), or `ReadClock`, a zero-sized choice that stamps through the out-of-line `stamp_rx_activity` as before E3. The in-place control read (`dispatch_copied` and its callers), `dispatch_unit_borrowed`, `dispatch_parked_in_place` and `UnicastRx` take `ReadClock` and their pre-E3 signatures, so the preset's monomorphizations are the pre-E3 code. Folds in main's clippy red of `5d012188fe` (`explicit_auto_deref`, `frame_arena.rs` two slot reads) | `bundle_tests::unicast_transport::a_control_message_read_in_place_stamps_its_receipt_at_the_sessions_clock` (`rx-in-place`, `codec-keep-alive`, replaces E3's in-place control test): a KeepAlive read in place stamps the receipt at the session's clock (0), not at the turn's 7,000; red on an in-place control read that stamps nothing or carries the turn's time down again. E3's copying test (`the_copying_receive_stamps_each_message_at_the_time_it_is_handed`) and the tokio turn test stand unchanged | W as E3. Pico: back to the pre-E3 text on every path the preset links |
| subprofile-c by thread | `e2d8bccb45` (cherry-picked `4a96700d03` of open-next), `6c41fa4a0f` | the zenoh-c family's figure moved across runs of one tree (P 5,244 to 7,772, W 6,079 to 11,020 Ir a message) because both arms run several threads a process and the whole-process window charged their other work to the receive. `subprofile-c` now runs its callgrind legs with `--separate-threads=yes` (`subprofile_separate`, also on request with `PICO_CMP_SEPARATE_THREADS=1`) and judges each arm by its receiving threads: the threads that called count_sub's `on_sample` in the window, summed, the larger run past the smaller over the messages received (`op_stages.py received`); every thread's total is printed beside it, and the summary's rows are `receiving` and `process` | `op_stages.py --selftest` (68 checks; run once by this lane, 68 of 68): the reader keys a window's thread files by thread, counts the callback's calls, sums the threads that called it (two receiving threads in one run included), writes the tsv row, and refuses a run with no window dump, one whose window closed twice, one no thread of which called the callback, and no message past the smaller run | none (a measuring change). The repeatability, three runs of one tree within 1%, is main's to read |
| E5a | `beb44e66ce` | a subscriber may be declared with a shared callback (`Session::declare_subscriber_shared`, `declare_subscriber_aliased_shared`, unicast). Its row's sink (`SharedSampleSink`, `wz-runtime-tokio/src/session/sample_round.rs`) holds the callback as an `ArcCallback` (the closure and the latch of its calls, `wz-session-core/src/row_callback.rs`, now `Clone`, with `Shared::retired`). Under the observer a frame's first matched `Put` begins a call on the latch and is owed to the dispatch's span on this thread (`RoundScope`, a thread-local round: owed calls, steps and key text kept with their room); each later `Put` is one step. `dispatch_iteration_event_with` opens the span before it takes its locks and ends it after them and before the queue's drain, which hands every owed sample over in the order matched and ends each call (`Begun`'s drop, so a span that unwinds ends its calls unmade). Where no span is open (a loopback publish) or the queue holds something staged before, the sink stages one job a sample, begun when it runs. The exclusive form (`FnMut`) keeps its deferred cell; the declarations share `register_subscriber_local` through `CallbackForm` | `sample_round::tests` (nine): a frame owed in a span is handed at its end, in order, key repeats told (red on staging or calling under the lock); with no span it is staged, one job a `Put`; a staged sample of an undeclared subscriber is not handed; a frame behind a staged job is staged behind it (red on owing whatever the queue holds); an undeclare before the span ends hands nothing and ends the call; an unwinding span ends its calls; a joined span makes nothing; an earlier span's route is not reused (red on a route trusted without its span's number); a whole sample keeps its place among a frame's `Put`s. `session::tests`: `a_shared_callback_hears_a_frame_of_plain_puts_from_the_dispatch_that_matched_it`, `a_shared_callback_that_undeclares_itself_is_not_handed_the_rest_of_its_frame`, `a_shared_callback_hears_a_loopback_publish_before_the_publish_returns`. `row_callback::tests::a_clone_of_a_rust_closure_retires_the_same_row` | 0 until E5c routes the C subscribers through it |
| E5b | `bb5fdfc276` | a staged job holds the shared callback through a `WeakCallback` (`row_callback.rs`) and begins its call when it runs: an undeclared subscriber's closure goes with its row and its handle, not when a drain reaches the job, so the C ABI's undeclare, which waits for the closure's drop (`SinkRelease`), never waits on a queue | `sample_round::tests::a_staged_sample_does_not_keep_its_callback_alive`: the closure is dropped with the sink and the handle before the drain, which hands nothing; red on a job that holds the callback. `row_callback::tests::a_weak_rust_closure_begins_a_call_only_while_its_row_stands` | 0 |
| E5c | `973efcc1e5` | `wz-capi-core`'s per-face subscriber callback (`faces::SubscriberSink`) is `Fn + Send + Sync` and each face declares it with `declare_subscriber_shared` / `declare_subscriber_aliased_shared`; the group faces keep the exclusive form (a shared closure is an `FnMut`). `wz-capi-c`'s face callback keeps its marshal behind a mutex taken with `try_lock`: a call that overlaps another (two threads, or a delivery inside a callback) builds a marshal of its own; a node's data plane takes the shared callback wrapped as its exclusive handler | `sub::tests::a_call_that_overlaps_another_is_handed_a_marshal_of_its_own` (wz-capi-c): a callback called again from inside its C call reaches the C side twice and returns; red on a callback that waits for its own marshal or drops the call | about -1,300 a message on the receiving thread (the cell's ticket and take, the boxed job, the queue's stage and the per-item cell lock gone; a latch begin and end, an `Arc` count, a thread-local round instead). Pico: not linked |

Next: E5d, the queue's drain read without its locks when nothing is staged (an atomic count beside the jobs in `DeferredFireQueue`, so the frame's drain and `SharedSampleSink`'s `is_empty` are one load); E5e, `Subscriber::undeclare` of a shared callback waits on its latch for the calls begun unless this thread is making calls (`making_here`), as `LatchedRow` does; then E6 and E7 as designed (section 4).

## 5. Verification for the main session

Each a single command from the tree's root:

- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-core --lib a_due_get_is_swept_at_the_wake_and_not_by_a_frame` (one test)
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --features transport-fragmentation --lib a_loop_head_reads_the_clock_once` (one test; without `reassembly` it passes on the base too)
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-core --lib under_steady_traffic` (two tests, the second under `liveliness-get`, a default feature)
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib a_turn_stamps_its_receipt_at_its_one_reading_of_the_clock` (one test)
- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features codec-keep-alive --lib the_copying_receive_stamps_each_message_at_the_time_it_is_handed` (one test)
- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features rx-in-place,codec-keep-alive --lib stamps_its_receipt_at_the_time_of_its_turn` (two tests: the control message and the existing `Frame` one)
- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib`
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio-test-support`
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-core --lib`
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-c` (the get and liveliness-get timeouts end to end, through the wake)
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib session_glue`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-core --all-targets -- -D warnings`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-tokio --all-targets -- -D warnings`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-tokio --features transport-fragmentation --all-targets -- -D warnings`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --all-targets -- -D warnings`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --features rx-in-place,codec-keep-alive --all-targets -- -D warnings`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-tokio-test-support --all-targets -- -D warnings`
- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features transport-lowlatency --lib a_lean_unit_of_data_keeps_its_lowlatency_peers_lease` (one test, the copying half)
- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features transport-lowlatency,rx-in-place --lib a_lean_unit_of_data_keeps_its_lowlatency_peers_lease` (one test, both halves)
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --features transport-lowlatency,transport-unicast,transport-link-tcp --test lowlatency_e2e` (the lean receives end to end)
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --features transport-lowlatency,rx-in-place --all-targets -- -D warnings`
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-session-core --no-default-features --features transport-lowlatency -- -D warnings`
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib frame_arena::tests` (fourteen tests, two of them new)
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib poll_framed_lowlatency_tests`
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --features runtime-zero-copy --lib link_rx_arena` (the zero-copy arena's `hand_up`)
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-runtime-tokio --features runtime-zero-copy --all-targets -- -D warnings`
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-c` (every stream receive of the zenoh-c ABI through the ring)
- the cooperative and pico crates over the changed receive (`wz-runtime-coop`, `wz-capi-coop`, `wz-capi-pico`), each by the nondefault-features gate's own feature sets: E3 changes the no-allocator path (`dispatch_unit_borrowed`, `dispatch_copied`) as well
- `scripts/pico-compare.sh subprofile-c` against `cd4e64b41a`, and `scripts/pico-compare.sh subprofile` (the pico receive must not rise)
- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --features rx-in-place,codec-keep-alive --lib stamps_its_receipt` (E3 kept neutral: the Frame test at the turn's time, the control test at the clock)
- `cargo test --manifest-path crates/Cargo.toml -p wz-session-core --lib row_callback` (the clone and weak handle tests among them)
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib sample_round` (ten tests, E5b's among them)
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib shared_callback` (three session tests)
- `cargo test --manifest-path crates/Cargo.toml -p wz-runtime-tokio --lib plain_puts` (the exclusive form's frame tests, unchanged)
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-c --lib a_call_that_overlaps_another_is_handed_a_marshal_of_its_own`
- `cargo test --manifest-path crates/Cargo.toml -p wz-capi-core --lib` and `cargo test --manifest-path crates/Cargo.toml -p wz-capi-c` (every C subscriber now through the shared form)
- the nondefault-features gate's sets of `wz-runtime-tokio` without `transport-unicast` (the shared form and `sample_round` are unicast-gated)
- `cargo clippy --manifest-path crates/Cargo.toml -p wz-capi-c --all-targets -- -D warnings`
- `python3 -I scripts/host-bench/op_stages.py --selftest`, then `scripts/pico-compare.sh subprofile-c` three times on one tree (the receiving threads' line within 1%)
