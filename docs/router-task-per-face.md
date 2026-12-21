# The router with a task per face

Status: in progress, 2026-11-18.

Step 3 of the plan that began in `docs/router-data-plane-scaling.md` (7.5 to 7.7): the design, its measured
starting point and what each phase built; phases 5 (the session core's own permit) and 6 (chains) are open.

## 1. Why

The router drives every face from ONE loop task (`accept_loop`, `Step::Driven`) and calls
`RouterForwarder::forward` inline from it. Everything that can wait therefore stops every face:

- A send that waits for room stopped the loop for as long as it waited (up to `wait_before_close`, 5 s). The
  credit stage of rounds 3541 to 3568 holds the message instead, and the chain fix of round 3578 sends a chain
  that cannot be held waiting, which still stops the loop for that wait (Layer E7m measured the stall, a 5.0 s
  gap, when the first form of that fix sent 64 KiB chains that way; the form that landed sends only a chain
  longer than the lane).
- The keepalives are served by the control runtime, not by this loop, since round 3482; the loop's own monitor
  tick on a starved router was two to four seconds (7.7), which is why the capacity control has a thread of
  its own.
- A held message is retried when the loop reaches the destination (`drain_egress` on the loop's wake), so one
  loop does the work of every destination's writer-side bookkeeping.

A task per face makes each of these one face's. It is also what the room reservation (7.6) needs a consumer
for: a reservation spares a thread the park only where a TASK is what waits.

## 2. What the data path touches

Measured on `crates/wz-runtime-tokio/src/router_forward.rs` as of round 3603: 8 926 lines outside its test
module, with 58 `RefCell`, 84 `Cell`, 51 `Rc`, 66 `borrow_mut()` and 140 `.borrow()`. `RouterForwarder` has
about fifty interior-mutable fields. A Push (`route_push`) reads:

| State | Where it is | Mutated on the data path? |
|---|---|---|
| Per-region hats: the mesh net, the subscription tables | `hats: RegionMap<Hat>` | no, by declarations and topology only |
| The routes cache of each hat (`data_routes`, `client_routes`) | inside each `Hat`, passed as `Cached { routes, .. }` | YES: a memo, filled on a miss |
| The inbound face's alias table (`keyexpr_table`) | `faces: Rc<RefCell<HashMap<FaceId, RouterFaceState>>>` | no (declarations write it) |
| The inbound face's zid and graph link | `faces` | no |
| Each destination's send seam, and its held queue | `faces`, `RouterFaceState::held` | YES: the held queue |
| The credit (held, bytes, gates, counters) | `credit: Rc<egress::Credit>` | YES: `Cell`s and a `RefCell` |
| The node's hybrid logical clock | `node_hlc` | YES: stamps every Push |
| The ingress and egress interceptor chains and their per-keyexpr caches | `RefCell`s | the caches, YES |
| Local (host) subscribers, multicast groups | `RefCell<Vec<..>>` | no |
| Counters (`data_seen`, `data_sent`, `fan_out_face_visits`, ...) | `Cell<usize>` | YES |

So the data path writes four things (the route memo, the held queues and credit, the HLC, the counters) and
reads the rest. That is the shape that makes a reader-writer split possible, and it is the whole of the
design problem: what must be concurrent on the read side is those four.

## 3. Upstream's shape (read from the pinned source)

`zenoh/src/net/routing/dispatcher/tables.rs` @ `pub struct TablesLock`: `tables: RwLock<Tables>`,
`ctrl_lock: Mutex<()>`, `queries_lock: RwLock<()>`. The data path takes the READ lock
(`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `let rtables = zread!(tables_ref.tables);`); declarations and
topology take the write lock. The routes cache is not behind the tables lock: each resource's context holds its
own route memo (`zenoh/src/net/routing/dispatcher/resource.rs` @ `pub(crate) data_routes: RwLock<DataRoutes>,`),
so a reader that misses fills the memo under that small lock and stays on the shared one.

## 4. The choice

Three structures were weighed.

| | What it is | For | Against |
|---|---|---|---|
| A. Reader-writer tables | `Arc<RouterTables>` with `RwLock<Tables>`; the data path under `read`; the memo, the held queues, the HLC and the counters each behind their own small lock or an atomic | Upstream's structure, so parity is the argument and not a hope; the conversion is `Rc<RefCell<T>>` to `Arc<RwLock<T>>` field by field, in steps that each compile and run | A write (a declaration, a link change) stops the readers for its length; a long fan-out under `read` holds a writer off |
| B. Epoch snapshots (RCU) | A control task owns the tables and publishes an immutable `Arc<Snapshot>`; faces read their snapshot with no lock at all | No reader ever waits; the lock-free read is the textbook form | A snapshot is rebuilt or patched per declaration, which has not been costed here; the memo needs a concurrent map keyed by epoch; a face sees its own declaration only once the epoch it caused is published (read-your-writes needs a wait) |
| C. Shard by loop | N loops, each owning the faces hashed to it, with cross-loop messages for a destination on another | No shared tables | Every Push to a destination on another loop is a message; the tables are copied N times |

**Recommended: A, with B held back for the day the lock is measured to cost.** The argument is the contract of the
zenoh preset (upstream is a preset of wz, and a peer of that preset must observe upstream's behaviour): A is
upstream's structure, and the behaviour a peer observes (a
declaration made before a Push is applied before it, across faces) is upstream's by construction, which B
weakens to per-face read-your-writes. Whether A's read lock is a cost is a measurement and not an opinion, and
the instrument is Step 6 of the plan, built in round 3607 as a count of heap allocations and bytes per forward
(`crates/wz-runtime-tokio/tests/router_hot_path_cost.rs`, section 6), together with Layer E7s's microseconds
per message; B is the answer only if those say the lock is what is being paid for.

**Two axes, each a policy (owner, 2026-10-30: upstream is a preset of wz, not its boundary).** The choice
above is really two, and both are build choices of `deploy/wz-config.toml` and not a structure fixed for every
build:

- **How the faces are driven** is the policy `routing-face-drive`. `task-per-face` is upstream's (each link
  read on a task of its own on the receive runtime, `io/zenoh-transport/src/unicast/universal/link.rs` @
  `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`) and so the default and the value of every upstream
  preset. `one-task` is the loop this document began from: one task, one core, and an order of handling that
  is the order the task polled the faces, which a replayed run needs. Phases 4 to 6 below build the first value;
  the second is kept, not retired.
- **How the tables are shared** is A, B or C of the table. A is the zenoh preset's, because it is upstream's.
  B (snapshots read with no lock) and C (a shard of the faces per loop) are structures upstream does not have;
  each enters, when it is built, as another value of a second policy, off in every upstream preset, so that a
  deployment whose fan-out is the cost (many subscribers per key, as a game world has) can choose it while a
  peer of the zenoh preset still sees upstream's behaviour. That policy is not declared yet: a value enters with
  the code that implements it and the pair of tests that names it, one with the value on and one with it off. B's
  design, its correctness argument and its phases are `docs/router-table-snapshots.md`.

Measuring both values of each axis with the same instrument is what gives the scaling model its parameters: the
contention a value pays (the lock, the cross-loop message) and the coherence it pays (a snapshot republished,
tables copied per loop), per subscriber and per core.

## 5. Phases

Each phase ends with the tree green and the numbers of Layer E7s (microseconds per message at 256, 1024 and
2048 subscribers, with and without churn) no worse than before it. Phases 0 to 3 changed neither the bytes nor
the allocations of a forward (section 6); where a time is not given below, what the one-core instrument read
was inside the host's spread between runs of one tree.

0. **Group (done, round 3619).** `struct Tables` holds nine fields: `hats`, `partition`, `faces`,
   `joined_links`, the local subscribers and queryables and the three future stores (`future_subs`,
   `future_qabls`, `future_tokens`); the forwarder has one `tables: Tables` and the routing code reads
   `self.tables.<field>`. Left out on purpose, because the data path writes them and so each needs a lock or an
   atomic of its own (phases 1 and 2), not a place under one: `pending`, `group_subs`, the interceptor chains
   and their caches, the counters. A field moved by a textual replace has to be checked in every feature
   combination that gates a use of it, not the default set alone: three other types of the file have a `faces`
   field of their own, `cargo fmt` wraps some accesses across lines, and four feature sets each held a
   different leftover.
1. **Counters and HLC (done, round 3623).** The 21 witnesses the router counts with (`data_seen`,
   `data_sent`, `ingested`, `queries_seen`, `timed_out`, `fan_out_face_visits`, the shared-memory drops, the
   interceptor drops and cache recomputes, the future-store pushes, the face-up replays, the multicast ingress
   and peak witnesses, `recomputes`) are `Counter`s, each an `AtomicUsize` with `Relaxed` ordering: a counter
   publishes nothing and no decision on its value has to agree with another memory location, so what it must
   keep is only that no increment is lost, which every read-modify-write does at any ordering. `NodeHlc`
   needed no lock of its own: it holds an `Arc<NodeClock>` over `uhlc::HLC`, which serialises itself, and a
   compile-time test holds it to `Send + Sync`. About eighteen atomic adds per forward did not show above the
   host's spread.
2. **The memo (done, round 3627).** `RouteCache` (`route_cache.rs`), the one type behind the four route
   memos (`DataRoutes`, `ClientRoutes`, `ClientQueryRoutes`, `QueryRoutes`), is behind its own reader-writer
   lock, `PlainRwLock` (`sync.rs`, `parking_lot`'s: not poisoned, and a read guard is one atomic add), and
   counts what it computed with a `Counter`. A hit takes the read lock, clones the route out and lets go; a miss
   computes OUTSIDE the lock and stores under the write lock, so a route that is slow to compute holds no reader.
   The soundness argument is written on the type: every version a route is fresh against is moved by a mutation
   of the tables, and a mutation takes the tables for writing, so the inputs cannot move while a reader holds the
   tables; two threads that miss the same key compute the same route at the same inputs and the second store
   replaces the first with an equal value. The four route types hold `Arc<[T]>` where they held `Rc<[T]>` (the
   allocation is the same, the count is atomic), because a cache of `Rc`s is not `Sync`.
3. **The tables behind a lock**, in steps each of which compiled, passed and was measured, none making the
   forwarder `Sync` before the last:
   - **3a. The credit stage (done, round 3633).** `Credit` and its view are `Send + Sync`; see below.
   - **3b. The rest of the state the data path writes** that is not tables (done, round 3641): the
     pending-query table, the interceptor chains and their per-keyexpr caches, the settings (`autoconnect`,
     `query_timeout`, `interceptor_version`, `mcast_governed`), `clock`, `dial_tx` and the multicast state.
   - **3c. One lock per table (done, round 3651, replaced by 3e).** Each table an `Arc<PlainRwLock<_>>`.
   - **3e. One guard per forward (done, round 3668).** The tables are one value, `Tables`, behind one
     `PlainRwLock`; the data path takes it once per message, as upstream's `zread!` does, and passes it down.
   - **3d. The handlers** of local subscribers and queryables (`Send`), and the forwarder's `Send + Sync`
     proof, with the test of many faces' threads into one router (done with 3e: the one value under one guard
     cannot be `Sync` with a handler that is not `Send` in it).

   **3a, the credit stage.** `Credit`'s fields are each a lock or an atomic: `gated` and `holding` are
   `PlainMutex`es, the held and held-bytes counts are a `Gauge` (`counter.rs`: added to and subtracted from,
   `Relaxed`), the released, abandoned and closed counts are `Counter`s, `credit` is an `Arc`, and a
   destination's held queue (`RouterFaceState::held`) is a `PlainMutex<EgressQueue>`. The locks have one
   order, written on the type: a destination's queue, then `holding` (a leaf under it), then `gated`, and no
   thread holds `gated` while it takes a queue. `hold` lets the queue go and asserts the gate from what it read
   there; `release_gates` reads the destinations' bytes first and takes `gated` after, and a gate that a stale
   reading releases is asserted again by the next message that finds the budget reached, so it costs one frame
   its face had already read. A gauge is added to before the message is pushed, inside the queue's lock, so no
   pass that drains the queue can subtract what has not been added. The face being routed (`Credit::source`,
   which the gate asks whom to gate) is a thread-local scoped by the guard `forward` holds, keyed by the credit
   stage it was set for, and the guard puts back what it interrupted. A thread-local is right here: `forward`
   is a synchronous call that runs to its end on the thread that made it, so the face it routes is a property of
   that call, and passing it as an argument would thread a value fixed for the whole call through some thirty
   sends, several inside fan-out closures. `drain_egress` still holds the destination's queue while a chain,
   which waits for room between its fragments, is sent (phase 6 makes that wait a task).

   **3b, the other state.** Each of the forwarder's other fields is the lock its use asks for. The pending-query
   table (`pending`) is written by every query a face routes and by the tick, so it is a `PlainMutex`; its fan
   target (`QueryFan`) is an `Arc`, which keeps what its last-out gate (`into_inner`, upstream's) promises
   under threads: of two branches that drop the last two references at once, exactly one is told it was the
   last. The interceptor chains and the multicast group state (`mcast_groups`, `mcast_group_members`,
   `group_subs`, `mcast_link`) are read on every message and written by configuration, so they are
   `PlainRwLock`s; their per-keyexpr caches are filled on a miss on the data path, so they are `PlainMutex`es
   taken after the chain they were computed from (the order is interceptor chain, then cache, and
   `set_interceptors` takes the chains for writing without a cache in hand). The settings replaced whole are a
   `PlainCell`, and the version is taken with `update`, a read and a write under one lock, so that two installs
   cannot take the same version. The clock is `Box<dyn Fn() -> Instant + Send + Sync>`. `PlainRwLock::read` is
   the recursive read: the router's methods read a table from inside a method that reads it, and a plain read
   would queue behind a waiting writer and deadlock the pair; the writers of these tables are configuration, so
   the starvation the recursive form allows is not a cost (section 7 bounds it for the tables).

   **Why one guard and not a lock per table (3c to 3e).** A lock per table kept every method's shape, but a
   forward then took 17 read locks at one subscriber and one more per further subscriber, about 3.5 ns each:
   58 to 78 ns more a forward (11 to 15 per cent) at one subscriber on the one-core instrument, a cost and not a
   spread. It also found the memo's `refresh` taking its WRITE lock for every message, which would have
   serialised every face's task; it decides under the read lock now.

   **3e, one guard.** `Tables` is one value (the hats, the partition, the faces table, the joined links, the
   hosts' handlers, the future stores) behind one `PlainRwLock`, and its fields are plain. Every method that
   reads or writes a table is a method of `OnTables<T>`, the forwarder with its tables as the caller holds them:
   `T` is anything that derefs to `Tables`, so a reader is available on a read guard and on a write guard, and a
   writer says `T: DerefMut` and takes `&mut self`. That makes the rule that a method holding the write guard
   must not take the read guard a type error and not a deadlock: a writer calls every reader through its own
   `self`, and a reader can call no writer. The public methods of `RouterForwarder` take the guard they need
   (`on_tables`, `on_tables_mut`) and hand it to the method of the same name. Where a store of the tables is
   written while another table is read (the future stores, written while the hats are folded), the hats are read
   by a function of the hats alone (`merged_qabl_info_in`, `any_sub_matches_in`) and the two fields are borrowed
   apart. `forward` is one method per frame that takes a guard per message and for the kind of work it is: a
   topology message, a declaration and an interest take the write guard and run the ingress check under it; a
   Push, a Request and a Response take the read guard; the head of the frame (the egress drain and the face's
   tier) takes one. A frame of declarations does not hold the tables against the data between them, since the
   guard of one message is dropped before the next is taken. A handler a host registered runs under the read
   guard of the route that found it, so it may read the router (the admin views do) and must not call a method
   that writes the tables. The hosts' handlers are `Send` (`HostedQueryHandler`, `HostedSubscriberHandler`,
   held as `Hosted<H>`, a `PlainMutex` that serialises the calls of one handler across threads and refuses a
   call from inside the handler, which would wait for itself). The forwarder as a whole is `Send + Sync`, which
   a test holds, and a test of eight faces' threads and a writer into one router fails within a minute, and does
   not hang, when a guard is held across a write. A Put takes the tables twice (the head of the frame and the
   message); the locks left on a forward are the route memo's and the interceptor chains'. The 3c cost is gone
   at one subscriber.
4. **A task per face.** The accept loop already spawns a face's drive onto the runtime when its forwarder is
   `Send + Sync` (`SpawnedFaces`, `drive_face_shared`); the router takes that path. The closure watcher
   (`watch_room`) becomes the wake list of a destination, and a gated face awaits its destination's room.

   **4a, what landed.** The path is taken under the policy `routing-face-drive` (section 4, two axes):
   `peer_loop_shared` (`accept_loop.rs`) spawns each face's drive on the runtime's workers under
   `task-per-face` and holds it in the loop's task under `one-task`; the accept, the dials, the tick and the
   multicast planes stay on the loop's task either way. Both router hosts take it: the demo's `--router-hat`
   holds its forwarder in an `Arc` and runs on the demo's runtime of two workers, and the C ABI's router node
   (`wz-capi-core/src/drive/router_node.rs`) builds a runtime of workers under `task-per-face` (two, as
   upstream's receive runtime, or `WZ_CAPI_WORKER_THREADS`) and the runtime of its own thread under
   `one-task`. The pair of tests runs four chatty peers into a probe forwarder through `peer_loop_shared`:
   under `task-per-face` two faces are inside the forwarder at once on two threads or more, under `one-task`
   never. A gated face still waits inside its own drive (`READ_GATE_BACKSTOP`), which is now its own task; the
   wake list of a destination is not built.

   **4a, what it measured.** Layer E7s on pc2, the one tree built with each value in turn (the policy is a
   build value, so the build changes and nothing else), alternating, three runs each (the third pair later the
   same day, `task-per-face` first); six of six pass in all six. Figures are `one-task` runs | `task-per-face`
   runs.

   | E7s figure | `one-task` | `task-per-face` |
   |---|---|---|
   | us per message, 256 / 1024 / 2048 subscribers, no churn | 21.5, 24.2, 24.6; 18.5, 20.9, 20.3; 12.8, 17.5, 14.9 | 9.1, 13.1, 13.8; 26.1, 16.4, 17.6; 13.1, 16.8, 17.9 |
   | us per message, 256 / 1024 with churn | 20.5, 23.3; 30.2, 37.3; 23.6, 21.9 | 12.7, 15.8; 25.9, 24.3; 13.8, 24.5 |
   | starved router (one shared core), forwarded of 40 000/s | 6 400; 5 535; 6 536 | 8 932; 7 916; 8 914 |
   | told 1.32 % of a core, 32 hogs, forwarded per second | 565; 401; 346 | 962; 973; 413 |
   | keepalive lateness at 1024 / 1536 / 2048 sessions, ms | 1849, 4651, 8083; 2821, 5428, 8352; 2125, 2913, 6311 | 1353, 2867, 6300; 2223, 3781, 6312; 1344, 3388, 11851 |
   | sessions ended at 2048 | 404; 646; 73 | 37; 102; 1051 |
   | faces DOWN at 32 hogs; at 64 hogs | 1, 0; 0, 0; 83, 22 | 0, 0; 3, 1; 75, 8 |

   Read as: the router on one shared core forwards about 37 per cent more in all three pairs, which is where
   section 7 expected a task per face to show. At 32 hogs and at 1024 sessions of the lateness table the
   `task-per-face` run is the better of each pair, but the spreads of the two values overlap, so it is recorded
   and not claimed. The uncontended microseconds per message, the lateness at 1536 and 2048 sessions and the
   sessions ended at 2048 go either way between pairs; no direction is claimed for them.

   The faces DOWN are not lost leases. Every DOWN the router logs ends in the one outcome a production drive
   has (`DriverOutcome::Terminated`; `IterationLimit` is for a capped test loop), whether the lease ran out, the peer closed or the router closed the session itself (a probe that
   counted DOWN lines by outcome read `Terminated` for all 75 of the third `task-per-face` run, and was not kept).
   What separates a lost lease is the client's side, which the share tests assert: no client session ended that
   the router did not close (`ended <= shed`, 963 of 963 in every run), and no DOWN past the router's own closes
   (`down <= shed`). Both held in all six runs. The count of DOWN lines in the window is how many of the router's
   own 963 closes its drives logged before the window ended, and it moved from 0 to 83 under `one-task` as well,
   so it is a property of the host's load and not of the value.

   **4b, a gated face is woken by the pass that releases it.** The step as first written ("the closure
   watcher becomes the wake list of a destination") was taken one step further, because a list per
   destination still wakes a face that another destination holds. What 4a left: one `Notify` for every
   gated face, raised by any link's room (`notify_waiters`), and each face woken asked
   `read_gate`, which drained every destination and swept them itself. One face's task did that once; a
   task per face did it once per gated face on every notice, each pass under the queues' locks. Now:
   - a link's room wakes the loop only (`room_waker`), and the loop's `woken` makes the one pass;
   - each face has its own `Notify` (`RouterFaceState::gate_wake`), and `release_gates` wakes, with a
     permit, exactly the faces whose last gate it took away; a face still gated on another destination
     or on the pool is not woken;
   - `read_gate` only reads the gate. The drain is the loop's (on a notice and at the tick, 100 ms) and
     every frame's (`forward` drains first), and the release goes with it; `READ_GATE_BACKSTOP` stays as
     the bound on a forwarder that never wakes.
   It also closes a hole 4a opened. A gate is asserted from what the queue held when it was let go, and
   with a task per face another face's thread can drain that queue in between: its pass released the
   gates it found, this one was not there yet, and a router that then held nothing ran no pass at all
   (`drain_egress` and `sweep_egress` return when nothing is held), so the face stayed gated for ever.
   One task could not interleave there. The face that asserts a gate now reads its destinations once
   more after (`hold_and_recheck`): either the draining pass came after the gate and released it, or
   this reading sees what was drained. A test puts the drain in that window through a test-only hook
   (`between_hold_and_gate`); without the recheck it leaves the face gated (measured: `left: 1`), and a
   stress test of eight filling threads and one draining thread did not catch it in ten runs, so it was
   not kept. When a destination leaves, its gates go through the same release (`forget_egress_and_release`),
   so the faces it held and the faces the returned pool frees are woken by that one pass.
5. **The reservation.** (5a below is what was built first, and why it is not this sentence.) A face task awaits
   `poll_reserve` for the destination's lane and sends under the conduit's lock with the permit (7.6), which is
   the first consumer of the session core's opaque permit; the thread park (`ParkBudget`, `wait_for_room`)
   leaves the router's path.

   **5a, the router holds what it would have parked for.** A route is a synchronous call under the tables'
   guard, so a router that had a permit to await would still have to put the message somewhere and send it when
   the permit came, and that somewhere is the credit stage of phase 4: a destination's queue, offered room by the
   loop on the link's notice. What still parked a face's thread after 4b was a message the stage did not take: a
   declaration, an interest and the final of a query (a request and a response too, 5b below), sent with a wait for
   room. A declaration sent that way was also the one message that could reach the peer before the data the
   destination held, which came first. So the stage takes them: the session core probes them as it probes a
   Push and a link-state message (`dispatch_declare_at`, `dispatch_interest_at`, `dispatch_response_final_at`,
   and the three arms of `try_send_network_message_qos`, each gated as its arm of the waiting send), and the
   router holds one that finds no room in the destination's data lane, behind what it holds (`held_lane`). Held
   whoever sent it, as a link-state message is, since the router makes most of them from a change of its tables.
   Two tests, each shown to fail without the change it holds: a declaration, an interest and a final probed on a
   full link come back whole (`NoRoom`, which only a probe answers), and a declaration for a destination that
   holds a Put is held behind it and reaches the link after it.

   **5b, a request and a response.** Their value and payload may be a buffer of shared memory, whose handoff
   the sender opens before the send; a probe that finds no room must give it back. So they are probed as a Push
   is, inside the sender's transaction (`open_shm_tx`), which the probe commits when the message left and drops
   when it did not (`dispatch_request_at`, `dispatch_response_at`, and the two arms of
   `try_send_network_message_qos`; a response's express flush follows only one that left). The router holds one
   that finds no room as it holds a Push (`held_request`, `held_response`): only when it routes it on behalf of
   a face it can gate, when its QoS does not drop it, and when it carries no shared-memory descriptor, since the
   relay maps such a buffer for its destination in a way a later send cannot undo. Two tests, each shown to fail
   without its change (the router's request arm; the session core's request arm and, separately, its response
   arm): a request and a response probed on a full link come back whole, and a query routed from a face whose
   destination holds a Put is held behind it and reaches the link after it.
   Not yet: a droppable message keeps its one wait of `wait_before_drop`; a message carrying shared memory keeps
   the waiting send; and the session core's own permit, which a synchronous `publish` and the C ABI need to stop
   parking, is not built.
6. **Chains.** The conduit's lock becomes async so that a chain waits as a task and not as a thread; the
   chain fix of 3578 (send waiting, one message) then stops one face.

## 6. The instrument (Step 6), and what it first read

An instruction count was the plan, and the build hosts forbid it: `perf_event_paranoid` is 4 on the
development machine and on the build host, and the build host has no `valgrind`. A wall clock cannot stand in
(the host swings by a third between runs). What can is a count of heap allocations and the bytes they ask for,
read by a counting global allocator around the forwards of a Put: it is EXACT, the same number in debug and in
release and on every host (read both on the build host, identical), it moves when the path gains or loses an
allocation, and an allocation is what a lock or a shared structure changes. It does not see a loop that got
longer; `perf stat` over the same test (the module doc gives the two lines) does, where a host allows it.

The test is a gate (Layer C1AY, a guarded step of exactly one test): each of four cases asserts its exact
figures against `BUDGET`. A deliberate `push.clone()` at the head of `route_push` turned all four red, naming
the new figures (two to three allocations and 24 to 88 bytes more a forward); it was removed.

The uncongested path, per forward of one Put, as first read and after the buffer was sized from the message
(section 6.1):

| Case | Allocations | Bytes first read | Bytes now |
|---|---|---|---|
| droppable, 1 subscriber | 9 | 2 939 | 569 |
| blocking, 1 subscriber | 11 | 3 067 | 708 |
| droppable, 16 subscribers | 69 | 45 374 | 7 454 |
| blocking, 16 subscribers | 86 | 46 462 | 8 718 |

The first reading: each further delivered copy cost about 2.8 KiB and four allocations (69 minus 9 over
fifteen more subscribers; the first copy cost 2.9 KiB), for a Put whose payload is eighteen bytes. The sizes
of the allocations of one forward, recorded by a temporary instrument in the allocator (not kept), read per
delivered copy `6 18 336 2469` bytes: the key expression, the payload, the cloned carrier, and a frame buffer
of 2 469 bytes, which is `Push::MAX_ENCODED_BYTES` (2 456, the generated codec's reserve hint, not a bound)
plus the 13 bytes of frame header and extension slack the frame writer reserves
(`1 + 10 + 2 + worst_case_payload`; `dispatch_push_at` passed the constant as `worst_case_payload`). So 2.4 KiB
of every 2.8 was a buffer an eighteen-byte Put does not fill.

### 6.1 Sizing the buffer from the message (round 3617)

`frame_encode::push_capacity_hint` reads the bound off the message's own fields (every variable-width
integer at ten bytes, text and byte fields at their length, each extension entry at the widest body its kind
carries) and replaces the constant in `dispatch_push`, `dispatch_push_at` and the multicast group send. It is an
UPPER bound, not an estimate, because the lend path asks a link for a slot of that size and a slot a byte too
small is a refused send. A unit test holds it never under what `push_body` writes, for eight shapes (literal,
empty, a 201 byte key, a 2 KiB payload, aliased, delete, and a Put and a Delete carrying every metadata slot),
and far under the constant for the four plain ones.

Allocations did not move (9, 11, 69, 86): the buffer is still one allocation per copy. Bytes fell by 3.4 to
6.2 times (569 against 2 939 for one subscriber, 7 454 against 45 374 for sixteen), and a further copy now
costs about 460 bytes in place of 2.8 KiB. What the figure does not say is what that is worth in time: the
nanoseconds printed beside it swing by a factor of four between two runs on the same host and are not evidence.
Where the allocation is now served from (glibc's thread cache holds sizes to about 1 KiB, and 569 bytes is under
it, 2 469 was not) is the likely mechanism and was not measured.

It is also the figure phase 3's lock will be paid against: the lock has to cost less than the allocator it sits
beside.

## 7. What is not decided, and what could make this wrong

- **Whether a fan-out holds the read lock while it sends.** Upstream computes the route under `read` and
  sends after; wz's fan-out calls `send_one_to_face` per target, each a non-blocking enqueue (the probe) or a
  hold. If it holds `read` across the sends, a writer waits for the slowest of them; if it takes the target list
  under `read` and sends after, a face that left in between is sent to and finds it gone, which `deregister`
  already tolerates. The second was the plan, to be confirmed by a test that deregisters mid-fan-out.
  **Decided by 3e the other way, and held by a test (phase 4c):** a message takes one read guard and sends
  under it, so `deregister`, which writes, waits for every fan-out that found the face and no fan-out after it
  finds the face. Eight publishers' threads fan out to `demo/data` while a ninth registers a subscriber of it
  and deregisters it two hundred times: every thread finishes, the face that stays gets every Put, and no face
  that left is written to after `deregister` returned
  (`a_face_that_leaves_in_the_middle_of_a_fan_out_is_given_nothing_after_it_left`). What a writer waits for is
  the slowest send under the guard; a probe and a hold do not wait, a chain of fragments does (phase 6).
  **What the test found on the way: under `task-per-face` a writer of the tables could wait for ever.** The
  tables' read was the recursive form (`read_recursive`), which does not queue behind a waiting writer, so that
  a method that reads may call one that reads (3b). With one task that was a reader at a time; with a thread per
  face, eight faces routing without pause each took the guard before the last let it go, the lock never went
  without a reader, and a face could not leave (the test's first form, with the churn waiting for the fan-out,
  timed out at sixty seconds with the publishers still routing). Every writer of the tables waits the same way:
  a face coming up, a declaration, a topology list. The top of `forward_frame`, where a face's thread holds no
  guard of the tables, now takes them with `PlainRwLock::read_behind_a_writer_waiting`: the recursive read,
  unless a writer has waited `TABLES_WRITER_FIRST_AFTER` (10 ms) already, when the frame queues behind it
  (parking_lot's fair `read`). Everything under it keeps the recursive read, which it needs. A guard of the
  fair kind must not be taken by a thread that holds one already, and the only callers of `forward_frame` are
  the two face drives of the accept loop, which hold none. With the recursive read put back the test times
  out again, and so does the lock's own test (eight readers holding a millisecond each, a writer that must
  get in twenty times).
  Why the bound and not the fair read at once: Layer E7s on pc2, alternating, the starved router (one shared
  core) forwarded 8215, 8383 and 8445 messages a second with the recursive read; 3846, 4715, 7586 and 7959
  with the fair read, which queued every frame behind every waiting writer and so put every face's thread to
  sleep until a writer starved of the core was given it; 7512 and 7816 with the bound. The bound costs that
  test about eight per cent against the recursive read and none of the collapses, and in return no write of
  the tables waited 250 ms there (the recursive read let one wait 325 ms and one 501 ms). In the share tests
  (32 and 64 hogs) the writers wait 1.7 to 3.4 s under all three: the core, and not the readers, is what they
  wait for there. The probe that reads those waits stays in E7s: each line now ends with how many waits of
  250 ms or more the router logged in the window and the longest.
  The bound, swept on pc2 the same night, one run each and the reference again at the end: 5 ms 7288, 10 ms
  8055 (and 7512, 7816 before), 25 ms 8167, 50 ms 8036 messages a second on the starved router, and no write
  of the tables there waited 250 ms under any of them. From 10 ms up the figures sit inside one another's
  spread, and only 5 ms reads below it; a longer bound buys nothing measured and lets a writer wait longer,
  so the bound stays at 10 ms.
  The test waits, every round, until the fan-out has written to the face before the face leaves: churn that
  runs before the publishers send tests nothing.
- **The multicast ingress plane** (`route_mcast_ingress`, the DR election over `mcast_group_members`) reaches the
  forwarder through a channel into the same loop (`Step::McastIngress`). Under a task per face it becomes one
  more producer, and the member set it elects from has to be read consistently with the tables it routes by.
  **Answered (phase 4c):** the member set is a lock of its own, read once per Put inside the read guard of the
  tables and written by the loop without them (`set_mcast_group_members`), so neither order waits on the other,
  and the election reads one whole set per Put. The group's subscriber set is written under a read guard of the
  tables and read under one, so a writer of the tables, which excludes both, cannot meet it either. A test runs
  four publishers' threads, the group's ingress and the member set moving between "this router is the gateway"
  and "a larger one is" two hundred times each at once; every thread finishes and the client subscriber gets
  every Put of both, the election deciding only the mesh's copy
  (`the_multicast_ingress_routes_beside_the_faces_threads_while_its_member_set_moves`).
- **The shared-memory relay** (`shm_relay`) holds chunk references for the length of a routed Push
  (`open_shm_relay_pass`) and has its own counters; the counters move in phase 1, and the pass guard must not be
  held across an await. **Answered by construction:** the pass (`RelayPass<'_>`) borrows the forwarder, is
  opened at the top of `route_push` and dropped when it returns, and `FaceForwarder::forward` is a synchronous
  call, so no await can fall inside it on either value of `routing-face-drive`. Phase 6, which makes the
  conduit's lock async, is the change that could put one there, and must keep the pass out of it.
- **The gain.** Phase 4 ran (4a): the router on one shared core forwards about 37 per cent more under
  `task-per-face`; the other E7s figures go either way between pairs. B (`docs/router-table-snapshots.md`)
  is the structure for the day the read lock is measured to cost.
