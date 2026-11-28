# Lane capi-c-engine-1128: the zenoh-c family's receive onto the cooperative path

Status: design and steps E1 to E3, 2026-11-28, on branch `capi-c-engine-1128` (from
`int-1128m` at `cd4e64b41a`). Nothing was built or run by this lane: the figures are the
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

Expected after E1 to E3: about 10,350 Ir a message, W/P about 1.36. The zenoh-pico preset cases
are touched by E3 only on the control-message path (KeepAlive, handshake): its text loses the
stamp function and its clock read; the receive of a data frame does not move.

Next: E4 (the frame's storage). The premise holds in the code: `poll_framed`
(`wz-runtime-tokio/src/lib.rs`, the `ReadState::Payload` completion) wraps each completed
`RecycledBuf` in a fresh `Arc<dyn RxStorage>`, and the `RecycledBuf`'s drop takes its free
list's mutex to push the box home. The shape to land is the one `uring_reactor.rs`'s
`LinkRxFrame` already has: the arena owns a ring of `Arc<Slot>` (a slot: its box and the
frame's width); `alloc` takes the next slot out of the ring when it is unique
(`Arc::get_mut`), and writes through that uniqueness while the frame fills; `complete` puts a
clone back in the ring and hands the other up as the storage (`Arc<Slot>` to
`Arc<dyn RxStorage>` is an unsizing, no allocation). A frame is then one count taken and one
given back, no lock and no allocation; a slot still shared when the ring comes round to it is
passed over, and a ring with none free makes a one-shot slot, as the dry free list does now.
E5 and E6 are read against the pico explain of `int-1128m` before they are written, because
they change the delivery generics `wz-session-core` shares with the cooperative engine.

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
- the cooperative and pico crates over the changed receive (`wz-runtime-coop`, `wz-capi-coop`, `wz-capi-pico`), each by the nondefault-features gate's own feature sets: E3 changes the no-allocator path (`dispatch_unit_borrowed`, `dispatch_copied`) as well
- `scripts/pico-compare.sh subprofile-c` against `cd4e64b41a`, and `scripts/pico-compare.sh subprofile` (the pico receive must not rise)
