# The advanced publisher and subscriber on a neutral core

Status: reference, 2026-12-22.

Why the advanced plane (zenoh-ext, zenoh-pico's `ze_advanced_*`; atom 5.25) is written once,
without a runtime, in `wz-ext-pubsub`, and each engine is a host that drives it; where each part
lives; and what a host must give it. The crates' own docs own the mechanism.

## 1. Why one neutral core

Both C ABIs and the Rust API host the advanced plane, and a zenoh-pico C ABI build on the
cooperative engine must not link the tokio engine (the size gate refuses `wz_capi_core::` and
`wz_runtime_tokio::` symbols in an `os-host` build). Writing the plane a second time for the
cooperative engine would let two readings of zenoh-ext drift, so its mechanism left the tokio crate
and every engine hosts the one copy, as an extension protocol over the session's own pub/sub, query
and liveliness primitives, the way zenoh-ext is over zenoh.

## 2. The structure

The advanced plane is an extension protocol over the session's own pub/sub, query and liveliness
primitives, as zenoh-ext is over zenoh. Its mechanism is therefore written once, **without a
runtime**, and each engine is a host that drives it.

- **The crate `wz-ext-pubsub`** (named after the catalog's `ext-pubsub-*` atoms). Pure and std-based (a host profile: the advanced plane is
  not in the MCU profile, so there is no `no_std` case to keep; the crate says std plainly). It holds
  the `@adv` grammar, the cache ring, the time-range grammar, the sequencing and miss rules, the
  history merge, the recovery plan and the beacon's content. It reads no clock and spawns nothing.
- **Time is an input.** A rule that needs "now" takes it as an argument: the ring's `_time` filter takes the
  NTP64 "now" from a function its host passes, and the subscriber's machine takes the host's
  reading in milliseconds.
- **A machine per entity, by events and commands.** The publisher's beacon and the subscriber are
  state machines: an event (a sample arrived, a token appeared or went, a recovery answer or its
  deadline arrived, a tick) goes in, commands (deliver a sample, report a miss, ask a range, arm a
  timer, undeclare) come out. It is the shape of `wz_session_core::scouting_host` and
  `replay_cursor`, and the generated statecharts of this repository, so a host pumps it and does
  not reimplement it. The three periodic jobs become ticks.
- **The hosts supply the facts.** Declaring, sending, asking and delivering are the host's, through
  the plane traits that exist (`AdvancedPublisherPlane`, `DeclarationForms`) and a subscriber plane
  of the same kind. The tokio host keeps its tasks and its channels as adapters. The cooperative
  host gives the machine its ticks from the step that already advances the session, and a clock for
  the stamps from its own clock source.

The publisher is not designed first and the subscriber after: the subscriber is what asks for
cancellable queries, liveliness events with history and a timer, and a facade cut from the publisher
alone would be cut again. The two share one vocabulary.

## 3. The subscriber's vocabulary

What the machine (`State`) takes and gives.

**Events in** (each a method; `now_ms` is the host's clock reading):

| Event | Method | What the machine does |
|---|---|---|
| a live sample | `handle_live` / `ingest(sample, true)` | routes by shape (sequenced, timestamped, neither); delivers in order, buffers a gap, drops a duplicate; may ask for a recovery |
| a recovered sample | `ingest(sample, false)` | the same path, with no new recovery asked (the get that produced it is the one in flight) |
| a get's terminal Final, or a get that could not be issued | `finish_recovery(key)`, `finish_history()`, `finish_timestamped_recovery(zid)` | closes the in-flight slot; when it was the last one, flushes the buffer in order and reports a `Miss` for each hole left |
| a heartbeat beacon `(zid, eid, last_sn)` | `handle_heartbeat` | asks for a bounded `_sn=last+1..hb` get when the beacon is ahead |
| a publisher's liveliness token, put or delete | `handle_late_publisher`, `handle_late_timestamped_publisher`, `open_global_history_slot`, `set_source_alive` | opens a history slot for a publisher seen late, and marks it alive or gone for the sweep |
| the periodic tick | `periodic_requests` | asks `_sn=last+1..` for every source with no get in flight |
| the retention tick | `reclaim_expired_sources(now, period)` | drops the sources not heard from, sparing the live ones |
| a listener declared or retracted | `MissHandlers::register` / `unregister` | the registry the misses fire into |

**Commands out**: a sample to the application's callback, a `Miss` to each listener (both called
by the machine), and the one thing handed back to the host to do: a `RecoveryRequest`
(`zid`, `eid`, `from_sn`, optional `to_sn`), or "issue the history get", or "issue the late
publisher's get". A request becomes a get through a **plan**, a plain value the host executes: the
key expression (`recovery_get_ke`, `history_get_ke`), the selector (`history_selector`, the `_sn`
range, always with `_anyke`), the timeout (`recovery_query_timeout_ms`), the target `All`, no
consolidation, the exposed timestamp, the locality. The plan is pure, so it moves with the
machine and both hosts issue the same get.

**The host's seam**, which is small: issue a plan and give each reply and the terminal Final back
(`Session::query` on the heap session, the engine's `get_on_wire` on the cooperative one); cancel
what is in flight at teardown (the in-flight set, `PendingGets`, is pure bookkeeping over request
ids and moves too, with its cancel-before-recorded ordering); run the two timers as ticks; declare
the four entities in the retraction order `DeclarationForms` already fixes. Replies are turned into
samples by `recovered_sample_from_reply`, which reads a `ReplyRef` and so moves as well.

**The clock**: every method that reaches a source takes the host's reading in milliseconds (a
source's retention, the touch of a source on a sample, beacon or reply, the sweep's "now"), so a
test chooses the instant and the cooperative engine passes its clock source (`SessionEngine::now_ms`).

**The publisher's beacon** is smaller: it publishes the last sequence number every period, or on
demand (`emit_heartbeat_once`). Whether a beacon is due and what it says is a value of the
publisher's state; the host's part is the timer (`start_beacon_timer`).

**Tests**: the tests that drive `State` and the helpers run against no session in `wz-ext-pubsub`;
the ones that need a session (a real publisher, a cache queryable and a subscriber on one loopback
session) stay with the tokio host as its end-to-end legs.

## 4. What a cooperative host cannot give

A cooperative session moves only when the program calls `read` (or runs its read task). A tick
that falls between two reads is seen at the next, so a recovery deadline, a heartbeat or a
retention sweep is as late as the program is slow to read. That is the engine's definition, not a
defect of this plane; it is documented on the plane and not worked around with a thread of its own.

## 5. Where each part lives

- `wz-ext-pubsub`: the `@adv` key grammar, the `_time` selector (`time_range`), the cache ring
  and its answer (`advanced_cache`: `CacheStore`, the `_sn`/`_max`/`_time` filters, the reply
  arms); the publisher's composite (`AdvancedPublisherOn`: the four declarations in the reference
  order, what a put stamps, retains and sends, the beacon's decision) and its plane trait, which has
  no clock: a plane starts the beacon's timer and the composite drops the timer's handle before it
  retracts the beacon's publisher; the subscriber's machine, options and plans (features
  `advanced-subscriber`, `advanced-recovery`, `advanced-history`); and the engine-port host
  (`advanced_subscriber::host`, feature `engine-host`).
- `wz-node-time`: the wall clock in NTP64, the node HLC with its per-role switch and forward-path
  stamp, and the fallback stamper. Time is not the advanced plane's: the router's forwarders, the
  storage services and the session stamp through it as well.
- The engine port: `start_ticker`, `stop_ticker` and `Ticker` (the periodic jobs) and
  `SessionEngine::now_ms`. The cooperative engine runs a job from the call that steps the session:
  the wait of a read is cut short to the job's time, and the job runs after the step with no lock
  held, one at a time, a period after its last run ended.
- `EngineSubscriber` declares the tokio host's entities in its order (the subscription, the
  retention job, the periodic job, the startup get, the late-publisher subscription, the heartbeat
  subscription, the detection token). A get ends when the last leg's reply callback is dropped, so
  its legs share one counted end and the host holds a reference while the legs are issued; a
  teardown sets a closing flag before it cancels the gets in flight, because a get ended by a
  cancellation is indistinguishable from one that ended by itself.
- Both C ABIs host the neutral crate's publisher and subscriber (the zenoh-c ABI's publisher as the
  composite on `CPlane`); the face registry's per-face advanced entities of `wz-capi-core` are
  gone. The tokio runtime keeps the Rust API's typed publisher and subscriber, `SessionPlane` and
  the session-bound `AdvancedCache`, over the same machine.

## 6. Why the two hosts are not run against each other

The typed host needs a session the port cannot give it, so a harness feeding both the same events
would be a third host written for the comparison. Each host is held to the stronger oracle instead,
the upstream library: the typed host by the zenoh-ext interop legs
(`wz_advanced_pubsub_zenoh_ext_interop`), the port's by the legs against zenoh-c and zenoh-pico
(`apfull_advanced_pubsub_pico_interop`, `advanced_subscriber_faces`). A difference between the two
would show as one of them failing its own oracle.

## 7. The two `time_range` readings

`wz-ext-pubsub`'s `time_range` (wz's own grammar and tests) and the `zenoh-util` family member's
(`crates/wz-zenoh-util`, derived from upstream's file) are not the same code, and are kept apart:
neither `wz-runtime-tokio` nor `wz-ext-pubsub` gains a dependency edge to the family member. The
family copy is held to upstream by its own differential file and departs from it in two places (a
lone `s` as a duration, and an overflow of the `start;duration` form that is an error and not a
panic); a test in the neutral crate that feeds both readings the same strings is the one place their
disagreements would be written down.
