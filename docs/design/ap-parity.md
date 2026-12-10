# The AP presets against upstream zenoh: where each losing cell's cost lies, and the priced steps

Status: design note, 2026-11-30, on the base `6e0274026f`. Nothing in it was built or run for it. Every
figure is READ from a committed table or test (named where it is used), COUNTED from the source of this
tree and of upstream zenoh at `UPSTREAM_VERSION` (1.10.2, the tree `upstream_root()` resolves), or an
ESTIMATE named as one. It prices, cell by cell, the target that `docs/ap-architecture.md` states as
layers, and it fits that target to the one sans-I/O session core of lane U1
(`docs/design/u1-one-session-core.md` on the branch `u1-core-1130`), where K4c to K4e make every send
resolve its row's link and the tokio profile holds its link in an `OwnedRow`.

## 1. The losing cells

### 1.1 What the table holds, and what it does not

`deploy/ap_superiority.json` holds 90 rows: 13 locked WIN, 6 held at or under 1.05 (TIE), **47 held
above 1.05 (LOSS)**, 21 not filled and 3 completeness shortfalls. Every filled row comes from one
reading, the first full run of decision D13:

| reading | date | tree | what is committed |
|---|---|---|---|
| R1 | 2026-11-22 | the branch round 4591 landed; the fill is `233ed1d8d2`, whose parent is `e3acf0a931` | each row's bound: the upper end of the bootstrap 95% interval of the cost ratio (`--fill`) |

The arms' medians of R1 are not in the tree: `--fill` writes the bound, and the run's `reading.json` was
not committed. The point ratios (wz's median cost over upstream's) of some rows of the same reading are
recorded in `docs/router-fanout-cost.md` section 1: the fan-out to 16 subscribers 32.8 (throughput) and
20.7 (CPU), to one 3.3, the router at 8 B 3.2, multi-hop 3.9, scaling 5.3, 2.7, 1.45 and 1.23 at 1, 2, 4
and 8 cores, the router's heap peak 3.0. R1 was taken before the changes that note records (2026-11-22,
after the fill: the routing thread does no destination's I/O, the fan-out's carrier is encoded once, a
frame's messages share a read of the tables, a Put's key is lent), so every row below is older than the
tree of this note. So the "value" of each row below is its held bound, the ratio wz's cost is held at
(upstream's figure over wz's where more is better). Section 4 makes the next run commit its reading, so
the next note can give both arms' medians.

Not LOSS and not in the tables below: the 6 TIE rows (three of `api/lat/r1`, `api/fanout/r1/{1,16}/rss_kib`
and `api/size/bin/0/stripped_bytes`, at 1.0 to 1.049) and the 3 completeness rows (4 test files, 31
example scenarios, 1 configuration key short). The 21 rows not filled are the `flows`, `query` and
`churn` cells, the fan-out at 128 and the two plugin probes; the one later run that reached them
(2026-11-22, tree `9a04c2a887`) kept one valid repetition of each, which gives no interval and fills no
row. Its single readings, for orientation only:

| cell | wz | upstream | cost ratio, one repetition |
|---|---:|---:|---:|
| `router/flows/r1/1000` msgs/s | 924,868 | 1,059,702 | 1.15 |
| `api/query/p2p/0` queries/s | 20,243 | 26,303 | 1.30 |
| `api/query/r1/0` queries/s | 11,920 | 14,021 | 1.18 |
| `router/query/r1/0` queries/s | 12,990 | 12,242 | 0.94 |
| `api/churn/r1/0` tokens/s | 129,823 | 153,811 | 1.18 |
| `router/churn/r1/0` tokens/s | 96,980 | 137,423 | 1.42 |

### 1.2 The 47 rows, by cause

Every row is from R1 (2026-11-22, the tree of section 1.1). The last column names the steps of section 3
that move it.

**G1. The router's data path** (15 rows): a received Put routed and written to its destinations, in the
router pair (upstream's programs on both sides, the router changed).

| row | held | steps |
|---|---:|---|
| `router/thr/r1/8/msgs_per_s` | 3.426 | AP-2, AP-3, AP-4, AP-5, AP-6 |
| `router/thr/r1/8/cpu_ns_per_msg` | 3.385 | AP-2, AP-3, AP-4, AP-5, AP-6 |
| `router/thr/r1/1024/msgs_per_s` | 2.79 | AP-2, AP-3, AP-4, AP-5, AP-6 |
| `router/thr/r1/1024/cpu_ns_per_msg` | 2.62 | AP-2, AP-3, AP-4, AP-5, AP-6 |
| `router/thr/r1/65536/msgs_per_s` | 1.848 | AP-2, AP-3, AP-4, AP-5, AP-6 |
| `router/thr/r1/65536/cpu_ns_per_msg` | 1.59 | AP-2, AP-3, AP-4, AP-5, AP-6 |
| `router/fanout/r1/1/msgs_per_s` | 3.636 | AP-2, AP-3, AP-4, AP-5, AP-6 |
| `router/fanout/r1/1/cpu_ns_per_msg` | 3.532 | AP-2, AP-3, AP-4, AP-5, AP-6 |
| `router/fanout/r1/16/msgs_per_s` | 35.84 | AP-1, AP-2, AP-3, AP-5, AP-6 |
| `router/fanout/r1/16/cpu_ns_per_msg` | 21.324 | AP-1, AP-2, AP-3, AP-5, AP-6 |
| `router/multihop/r2/8/msgs_per_s` | 4.006 | AP-4, AP-6 |
| `router/scaling/r1/1/msgs_per_s` | 7.388 | AP-6 |
| `router/scaling/r1/2/msgs_per_s` | 2.9 | AP-6 |
| `router/scaling/r1/4/msgs_per_s` | 1.522 | AP-6 |
| `router/scaling/r1/8/msgs_per_s` | 1.554 | AP-6 |

**G2. The Rust API's data path** (16 rows): a put by `z_pub_thr` and its delivery to `z_sub_thr`, both
built against `wz-zenoh`; in `r1` the router is zenohd in both arms, so only the two clients differ.

| row | held | steps |
|---|---:|---|
| `api/thr/p2p/8/msgs_per_s` | 4.544 | AP-8, AP-9 |
| `api/thr/p2p/8/cpu_ns_per_msg` | 4.895 | AP-8, AP-9 |
| `api/thr/p2p/1024/msgs_per_s` | 5.193 | AP-7, AP-8, AP-9 |
| `api/thr/p2p/1024/cpu_ns_per_msg` | 4.324 | AP-7, AP-8, AP-9 |
| `api/thr/p2p/65536/msgs_per_s` | 4.175 | AP-7, AP-8, AP-9 |
| `api/thr/p2p/65536/cpu_ns_per_msg` | 2.264 | AP-7, AP-8, AP-9 |
| `api/thr/r1/8/msgs_per_s` | 4.217 | AP-8, AP-9 |
| `api/thr/r1/8/cpu_ns_per_msg` | 5.543 | AP-8, AP-9 |
| `api/thr/r1/1024/msgs_per_s` | 3.917 | AP-7, AP-8, AP-9 |
| `api/thr/r1/1024/cpu_ns_per_msg` | 4.334 | AP-7, AP-8, AP-9 |
| `api/thr/r1/65536/msgs_per_s` | 1.433 | AP-7, AP-8, AP-9 |
| `api/thr/r1/65536/cpu_ns_per_msg` | 1.498 | AP-7, AP-8, AP-9 |
| `api/fanout/r1/1/msgs_per_s` | 4.214 | AP-8, AP-9 |
| `api/fanout/r1/1/cpu_ns_per_msg` | 5.448 | AP-8, AP-9 |
| `api/fanout/r1/16/msgs_per_s` | 2.607 | AP-8, AP-9 |
| `api/fanout/r1/16/cpu_ns_per_msg` | 4.642 | AP-8, AP-9 |

**G3. Resident memory** (12 rows): peak RSS of the programs of a `thr` or `fanout` cell, and an idle peer.

| row | held | steps |
|---|---:|---|
| `api/thr/p2p/8/rss_kib` | 1.375 | M3, AP-10 |
| `api/thr/p2p/1024/rss_kib` | 1.375 | M3, AP-10 |
| `api/thr/p2p/65536/rss_kib` | 1.375 | M3, AP-10 |
| `api/thr/r1/8/rss_kib` | 1.375 | M3, AP-10 |
| `api/thr/r1/1024/rss_kib` | 1.375 | M3, AP-10 |
| `api/thr/r1/65536/rss_kib` | 1.375 | M3, AP-10 |
| `router/thr/r1/8/rss_kib` | 1.375 | M3, AP-10 |
| `router/thr/r1/1024/rss_kib` | 1.375 | M3, AP-10 |
| `router/thr/r1/65536/rss_kib` | 1.375 | M3, AP-10 |
| `router/fanout/r1/1/rss_kib` | 1.235 | M3, AP-10 |
| `router/fanout/r1/16/rss_kib` | 1.235 | M3, AP-10 |
| `api/idle/p2p/0/rss_kib` | 1.089 | M3, AP-10 |

**G4. Heap peak** (2 rows): the `thr` cell at 1,024 B again, with `heap_peak.so` preloaded.

| row | held | steps |
|---|---:|---|
| `router/heap/r1/1024/heap_peak_kib` | 3.52 | M3, AP-10 |
| `api/heap/p2p/1024/heap_peak_kib` | 1.983 | M3, AP-10 |

**G5. Session open** (2 rows): `zenoh::open` in `z_put`, timed around the call.

| row | held | steps |
|---|---:|---|
| `api/open/p2p/0/open_us` | 3.173 | M2, AP-11 |
| `api/open/r1/0/open_us` | 1.589 | M2, AP-11 |

## 2. Per message, upstream against wz

Each subsection lists what one message costs on each side, as the source says: locks (a lock taken and
let go), allocations, task hops (a message handed from one thread or task to another), copies of the
payload and walks of a table. Upstream is read at the pin; wz at the base of this note. A count is a
count of operations in the source, not a time; where a committed test measured it, the test is named.

### 2.1 G1: the router

**Upstream, one received Put** (the link's rx task, `io/zenoh-transport/src/unicast/universal/link.rs`
@ `fn rx_task_non_uring(`):

1. The rx task reads a batch into a buffer of its pool and decodes each message as a view of it: no
   copy of a payload (`io/zenoh-transport/src/unicast/universal/rx.rs` @
   `pub(super) fn read_messages<TBuffer: BacktrackableReader + Buffer + Debug>(`), and the routing is
   called inline, on that task (`io/zenoh-transport/src/unicast/universal/rx.rs` @
   `callback.handle_message(msg)`).
2. One read lock of the tables per message (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
   `let rtables = zread!(tables_ref.tables);`), one lookup of the key's mapping, and the route: one
   cached `Arc<Route>` of the resource for the source's region and node, computed only when the tables'
   version moved (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `fn get_data_route(`). The lock is let
   go before any send.
3. To one destination with the message consumed: no clone of the message, the route's key form
   cloned onto it (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
   `msg.wire_expr = dir.wire_expr.clone();`), an allocation only when that key carries an owned suffix.
   To k destinations: one `Vec` of the directions (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
   `.collect::<Vec<&Direction>>();`) and a `Push` per destination whose payload is a counted reference
   (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `payload: msg.payload.clone(),`). Read: at most one
   allocation at k = 1, at most 1 + k at k.
4. Each destination: one lock of its priority queue, the message encoded into the open batch
   (`io/zenoh-transport/src/common/pipeline.rs` @ `let mut queue = zlock!(self.stage_in[idx]);`), and
   an atomic store that the writer reads; the destination's tx task pulls whole batches and backs off
   while a producer still holds the open one (`io/zenoh-transport/src/common/pipeline.rs` @
   `fn try_pull_deep(`). One task hop per batch, not per message.
5. A destination with no room and a message that may not be dropped: the rx task waits inside the push
   on the queue's refill event. Nothing is copied or queued beside the batch; the source link is not read
   while it waits.

**wz, one received Put** (`crates/wz-runtime-tokio/src/router_forward.rs`; the default `rwlock` value of
the `routing-table-sharing` policy, which the router arm builds). `docs/router-fanout-cost.md` read the
same path for the fan-out and ranked its costs (its section 4); the table is the path at this note's
base, after the changes that note made, and AP-1 and AP-3 below are the two fixes its row 3 names:

| # | where | what it costs | upstream |
|---|---|---|---|
| F1 | `FrameRun::begin`, `ReadRun::begin` | per frame, the tables taken twice (`read_behind_a_writer_waiting(10 ms)` each: a shared atomic read-modify-write on the lock's word by every face's thread), the egress drain pass, `resolve_joined`, a face lookup, and the counters `frame_table_reads` and the delivery scope; then up to 64 messages per read (`TABLE_READS_PER_GUARD`) | one read per message; wz takes fewer at 8 B, the same kind of lock |
| M1 | `FrameRun::route`, `route_lent_push` | per message, the ingress admission, the `data_seen` counter (one cache line every face's thread writes) | the ingress filter, no shared counter |
| M2 | `route_push` head | the key resolved through the face's alias table into a `KeyexprBuf`, the forward stamp, `push_origin` (a second face lookup) | one mapping lookup |
| M3 | `route_push` blocks | the route read block by block for each Put, each block's legs from its own memo where one is kept (no route is computed per Put, `docs/router-fanout-cost.md` section 4): `forward_push_tier` per mesh tier, `bridge_push_cross_mesh`, the crossing filter per destination, `deliver_to_client_subscribers` (a walk of the client hats, `client_leg_for`: the route memo's check, a lookup under the routes' read lock, a counted `Arc<[HeldFace]>`), `dispatch_local_subscribers` (a walk of every hosted subscriber with a key intersection, when the router hosts one), `publish_client_push_into_meshes` (`mesh_regions()` collected into a `Vec` for every client Put, then each mesh's self-publish compute and the gateways owed), the groups' read lock | one cached route, read once |
| D1 | `fan_out_to_held_faces`, `egress_held_shared` | per destination, the `fan_out_face_visits` counter, `sends_shared` (the egress interceptors' read lock and the relay's lane, asked again for every face of one fan-out), the closed flag | the destination's egress interceptors, no lock |
| D2 | `credited_send_shared`, `behind_held` | per destination, the destination's held queue locked to ask whether it is empty, then `try_send_encoded_push_qos`: the conduit's lock, a sequence number, the carrier's bytes copied into the batch; the `data_sent` counter | the queue's lock and the encode into the batch |
| D3 | `hold`, `drain_egress`, `release_gates` | a destination with no room: the carrier made a whole message (an allocation and a copy, once per carrier), the held queue's lock, the `holding` set's lock, the gated map's lock, the loop woken; the publishing face stops reading at its budget and is woken by a later pass over every holding destination, which is a task hop from the destination's writer to the loop and another to the face | the push waits on one event; no copy, no queue, one wake |
| W | the writer task of each destination (`stream_link::writer_task` on the `tx` runtime) | one hop per batch from the routing thread to the writer; frames queued behind the first leave in one write (`next_wire_packed`), and the writer backs off while a producer holds an open batch (`IdleFlush::SenderHeld`) | the same: one hop per batch, the same backoff |

**What a committed test measured.** `crates/wz-runtime-tokio/tests/router_hot_path_cost.rs` counts the
allocations of one forward on the path where every link has room, exactly (the same on every host):

| case | allocations | bytes | upstream, read (point 3 above) |
|---|---:|---:|---|
| `Block`, 1 subscriber | 3 | 139 | at most 1 |
| `Drop`, 1 subscriber | 5 | 442 | at most 1 |
| `Block`, 16 subscribers | 18 | 799 | at most 17 |
| `Drop`, 16 subscribers | 65 | 6,112 | at most 17 |

The matrix's `z_pub_thr` publishes with `CongestionControl::Block`. On the uncongested path wz's
allocations at 16 subscribers are therefore upstream's in number (18 against at most 17). **The 35.8 times
of `router/fanout/r1/16/msgs_per_s` is not explained by the path the test reads.** What the source says
grows with the number of destinations on the wz side and not on upstream's is D1 to D3: two lock pairs
and three shared counters per destination per Put (upstream: one lock pair per destination), and under
the `Block` congestion the hold path D3, which a Put to 16 destinations meets whenever any one of the 16
has no room, where upstream's rx task waits once on the full one. Which of these carries the loss is the
profile's to say (M2, section 4), not this note's. The same holds of `router/scaling/r1/1` (7.4): on one
core every hop of F1, D3 and W is a context switch, and their count per message, not their kind, is what
the profile must read.

### 2.2 G2: the Rust API

**Upstream, a put** (`zenoh/src/api/session.rs` @ `fn resolve_put(` is the head): one read lock of the
session's state to find the primitives and the local callbacks, the `Push` built with the payload as a
counted reference, `send_push_consume` into the face's primitives, which reach the transport's pipeline
of point 4 of 2.1. **A delivery**: the rx task calls the session's `send_push` inline; one read lock of
the state finds the subscribers' callbacks (no allocation for one subscriber,
`zenoh/src/api/session.rs` @ `struct SubscriberCallbacks(SingleOrVec<(Callback<Sample>, KeyExpr<'static>)>);`),
the lock is let go and the callback is called on the rx task with the payload moved in: no copy, no
hop.

**wz, a put** (`crates/wz-zenoh/src/api/session.rs` `resolve_put` to `Engine::publish`, then
`crates/wz-capi-core/src/faces.rs` `publish_on_wire_all` to `fan_out_with`, then per face
`crates/wz-runtime-tokio/src/session/mod.rs` `publish_named`):

- the session registry's lock for the face set (`fan_targets`: `self.lock().fan_targets()`, three
  counted clones);
- the publish options cloned for the stamp and again for the remote legs, and once more per face
  (`remote.clone()` in the loop);
- per face, whether the peer wants the key (`peer_wants_no_put_on`), then the plain put path
  (`send_plain_put_qos`: no owned message) or, for anything but a plain put, an owned `Push` built and
  boxed (`build_publish_push`);
- the loopback leg's check of the local subscribers.

**wz, a delivery** (the face's drive, `wz-session-core`'s `ApplicationLayerObserver` under the session's
mutex, `crates/wz-session-core/src/deferred_fire.rs`, `crates/wz-zenoh/src/api/session.rs`
`subscriber_sink`):

- the observer's mutex held across the registry's walk;
- one boxed job per fire (`pub type FireJob = Box<dyn FnOnce() + Send + 'static>;`) staged under the
  queue's own lock, the queue drained after the observer is let go, under the observer mutex again for
  the take (the drain's serializer);
- the sample's payload copied out of the received batch
  (`ZBytes::from(view.payload().to_vec())` in `payload_of_view`, whose comment says the zero-copy payload
  is owed), its key made, and `Ordered::deliver`.

Per delivered sample that is, against upstream's one read lock: two mutex pairs, one queue lock pair,
one box, one payload copy and its allocation, and the key's. The `65536` rows read the copy most (a 64 KiB
copy per sample); the `8` and `1024` rows read the locks, the box and the per-face clones.

### 2.3 G3 and G4: memory

Counted, not attributed: under `runtime-zero-copy` the AP tokio session's pools are sized at 64 receive
slots and 16 transmit slots of 65,600 B (`out/wz-runtime-tokio/session_rx_pool_ap.rs`,
`session_tx_pool_ap.rs`; whether the arms' builds turn the feature on, and when the slots are taken,
is not read here), against upstream's receive pool of `rx_buffer_size / mtu` buffers allocated
when first taken (`io/zenoh-transport/src/unicast/universal/link.rs` @ `fn rx_task_non_uring(`); the
router holds per face a `SessionLinkActions`, a `FaceRuntime` with its held queues, and, on the API side,
a `TokioSession` with its own application tables per face (`docs/ap-architecture.md` section 3). Which of
these makes the 3.5 times of the router's heap peak is not read: `scripts/host-bench/heap_sites.py`
(landed 2026-11-28) reads a peak by allocation site and has not been run (M3).

### 2.4 G5: the open

Not read here. `docs/ap-architecture.md` section 1.2 counts the open, accept and face lifecycle at
21,108 lines against upstream's 5,329, and the configuration's reader at 9,177 against 3,081; which of
them the 3.2 times of `api/open/p2p` is spent in is M2's profile of `z_put`.

## 3. The target, and the steps

### 3.1 The target structure

The AP data path is the one session core of U1 run by a driver of the AP's choosing (A6 of
`docs/ap-architecture.md`):

- **A face is a row** (U1 section 3.2): its read half (the walk's cursor, the L2 transport value, the
  reassembly chain) under the face's read slot, its session half under the session's lock, its link in
  the pump's column, held as an `OwnedRow` that every send resolves (K4c to K4e).
- **A receive is a walk** (U1 `FaceRead::walk`): the batch the link read is lent to L2, each record is
  handed to `RecordHand`, and a record that pins rows returns `Owed` so their callbacks run with no lock
  held. No record is decoded into an owned message and no payload is copied: a sample's payload is a
  slice of the received batch, whose buffer is counted.
- **A route is read, never computed, on the data path**: the routing's published version (the
  `snapshot` value's form, `docs/router-table-snapshots.md`) carries, per key and source region, the
  whole destination list with each destination's key form and crossing verdict, made by the writer before
  it publishes (phase 11's rule, extended from the client legs to every leg). A thread keeps the version
  it read until the version word moves: one load per batch, no shared write.
- **A send writes into the destination's open batch** through the destination row's place, encoded once
  per fan-out and copied per destination as upstream encodes per destination; one lock, the destination's
  conduit, per destination, and none when the destination is on the routing thread's own core.
- **A full destination stops its sources by a word, not by a queue**: what may not be dropped waits as
  upstream's rx task waits, on the destination's room; nothing is held as an owned message.
- **Drivers**: the router a thread per core, its faces partitioned, each core reading, routing and
  writing its own faces (a destination on another core gets the batch handle through a single-producer
  ring: the one task hop); the Rust API's session a face loop per link whose callbacks complete the
  façade's futures.

Per message that is: no allocation, no lock but the destination conduit's, at most one hop, and one
write per batch.

### 3.2 The steps

Each step is one commit (or names its split), keeps every suite green, and is judged by the rows it
names on the next run (section 4). Expected figures are ESTIMATES unless a committed test reads them; a
step whose share is a profile's to say names that profile as its prerequisite.

| step | what changes | cells it moves | expected after | prerequisite | tests |
|---|---|---|---|---|---|
| AP-1 | a fan-out's carrier decides once per channel whether its faces are sent its shared bytes: the egress interceptors' read lock and the relay's lane are asked once per Put, not once per destination (D1) | `router/fanout/r1/16` cpu, msgs | 15 lock pairs fewer per Put at 16 subscribers; estimate a few percent, no row leaves LOSS | none | a carrier asks its decision once per channel; the fan-out tests of `router_forward` unchanged |
| AP-2 | a client's Put is carried into the meshes, and a mesh Put across them, without collecting the mesh regions into a `Vec` (M3) | `router/thr/r1/*`, `router/fanout/r1/*` cpu, msgs | one allocation (64 B) fewer per forward, read exactly by `router_hot_path_cost` (3 to 2 at `Block`, 1 subscriber); estimate 1 to 2 percent | none | `router_hot_path_cost` re-recorded; the route tests |
| AP-3 | `behind_held` reads a count of the destination lane's held messages kept beside its queue, stored when the queue is let go, instead of locking the queue (D2) | `router/thr/r1/*`, `router/fanout/r1/*` cpu, msgs | one lock pair fewer per destination per Put; estimate a few percent at 16 subscribers | none | the count follows the queue through push, take and clear; the egress tests |
| AP-4 | the whole data route as one memo entry per key and source region, made by the writer before it publishes: the client legs, the mesh legs with their crossing verdicts and gateways, the hosted subscribers, the groups; a Put does one lookup and the fan-out (M2, M3) | `router/thr/*`, `router/fanout/*`, `router/multihop/r2/8` | the block computation's share of M2's profile removed; the target is upstream's per-Put cost for this part | M2 names the share; open-debt item 937 counted (a writer that routes through its draft computes without keeping) | the routes of every scene of `peer_differential_tests` equal before and after; one memo lookup per Put (a counter); both table-sharing values |
| AP-5 | congestion holds bytes, not messages: a destination with no room takes the fan-out's encoded bytes as one counted buffer shared by every destination of the Put, its lane counts bytes, and the publishing face waits on the destination's room word, woken by that destination's writer directly (D3) | `router/fanout/r1/16` msgs, cpu; `router/thr/r1/*` | if M2 shows the hold path carries the fan-out's loss, `router/fanout/r1/16/msgs_per_s` from 35.8 toward the 3.6 of one subscriber | M2 | 16 held destinations share one buffer (one copy); order kept per source and destination; the egress gate and release tests |
| AP-6 | the router a thread per core: faces partitioned, each core walks its faces' batches in place (U1 `FaceRead::walk`), routes under its kept version, appends each leg to the destination's open batch (another core's through a single-producer ring) and writes its faces' batches itself; no writer task, no loop wake, no gate notify | `router/scaling/r1/{1,2,4,8}`, `router/fanout/r1/{1,16}`, `router/thr/r1/*`, `router/multihop/r2/8` | target 1.0 or under on every one: the per-message work is then upstream's in kind and less in count (no allocation, one lock per destination, no hop on one core where upstream always hops rx to tx) | U1 S1 (pump and face rows) and K4c to K4e (on `u1-core-1130`, not on this base); `docs/ap-architecture.md` S5 (routing without a runtime) and S6 (one face lifecycle) | U1's step tests; a face's batches walked only by its core; the ring keeps a source's order; E7s and Layer M |
| AP-7 | the received payload lent: the batch buffer counted (upstream's recycling pool shape), a sample's `ZBytes` a slice of it, the copy in `payload_of_view` gone | `api/thr/*/{1024,65536}` msgs, cpu; `api/fanout/r1/*` | `api/thr/p2p/65536/cpu_ns_per_msg` from 2.26 by the copy's share (M2); target 1.0 | U1 S1 (the pump owns the receive buffer; changing its ownership first is a change S1 makes again) | a sample's payload lies in the batch's buffer; the pool lends another buffer while a sample keeps one; the drop returns it |
| AP-8 | delivery in place (`docs/ap-architecture.md` S3): a sample handed to the subscriber row's callback from the walk through `RecordHand`; the `FireJob` box, the deferred queue's lock and the observer mutex across the walk go | `api/thr/*/*`, `api/fanout/r1/*` msgs, cpu | with AP-7 and AP-9, target 1.0 on every G2 row; this step's share is two mutex pairs, a queue lock pair and a box per sample | U1 `RecordHand` (its S2 sink and E4 hand-off); `docs/ap-architecture.md` S1 and S2 for the AP session | a callback that declares inside itself; order across planes; an allocation count per delivery of 0 after warm-up (a counting allocator, as `router_hot_path_cost`) |
| AP-9 | a put through the publisher's held route: the publisher row keeps its write-filter verdict against the routing's version and the faces its legs reach; a put encodes once and writes each leg through the face row's place; no registry lock, no option clones per leg, no owned message | `api/thr/*/*`, `api/fanout/r1/1` msgs, cpu | with AP-7 and AP-8, target 1.0 | U1 K4d and K4e; `docs/ap-architecture.md` S1 | allocations per put 0 after warm-up; a put to a face that left answers its writer gone; the write filter's epoch tests |
| AP-10 | memory by the link: receive buffers sized by the negotiated batch and taken when first needed, the per-face held queues and session tables reserved lazily; the rest is what M3 names | G3 and G4 rows | by M3's reading; target 1.0 | M3 | the pool sizes follow the link's batch; the idle peer's figure |
| AP-11 | the open as one plan (`docs/ap-architecture.md` A9 and S6): one resolved plan, the faces' loops started with no registry beside the dispatcher | `api/open/p2p`, `api/open/r1` | by M2's profile of the open; target 1.0 | M2; `docs/ap-architecture.md` S1 and S6 | the open's tests of Z8 and C1cc |

Order: AP-1 to AP-3 now (they need nothing). M1 to M3 at the next integration (section 4), then AP-4 and
AP-5 by what M2 reads. AP-6 to AP-9 follow U1's landing; AP-10 follows M3 and AP-11 follows M2 and S6.

## 4. The measurement batch

Run on main once the lanes it measures have landed (no integration branch is made, owner
2026-12-10), in one sitting on one host. No
host is pinned to a lane: choose it at that moment. The CPU sets are disjoint whole cores the chosen host
has idle (the defaults, 4-7, 8-11 and 12-19, assume a host of at least 20 logical CPUs). `<run>` is one
UTC time stamp used by every command.

**M1. Every AP cell, and the reading kept.**

```sh
bx --explain-choice -- python3 scripts/host-bench/ap_matrix.py run --cells all \
    --run target/ap-matrix/runs/<run> --reps 5
bx --host <chosen> -- python3 scripts/host-bench/ap_matrix.py run --cells all \
    --run target/ap-matrix/runs/<run> --reps 5 \
    --client-cpus <4 idle cores> --server-cpus <4 idle cores> --router-cpus <8 idle cores>
python3 scripts/host-bench/ap_matrix.py --gate target/ap-matrix/runs/<run>/reading.json
python3 scripts/host-bench/ap_matrix.py --fill target/ap-matrix/runs/<run>/reading.json --write
```

The gate exits 0 when every row held, 1 on a row that failed, 3 while a row is not measured. Commit the
table the fill wrote together with the run's `reading.json` (its record names the date, the tree, the
CPUs and both arms' medians of every cell), so that the next note reads values and not bounds.

**M2. Profiles of the losing families** (decision S0d of `docs/ap-architecture.md`), on a host whose
`perf_event_paranoid` lets `perf` record a CPU (the build hosts' setting of 4 does not; such a host is
chosen for this, not assumed), with the programs of M1:

```sh
for cell in router/fanout/r1/16 router/thr/r1/8 router/scaling/r1/1; do
  bx --host <chosen> -- perf record -g -C <router cores> \
      -o target/ap-matrix/runs/<run>/prof/$(echo $cell | tr / -).data -- \
      python3 scripts/host-bench/ap_matrix.py run --cells $cell --reps 3 \
      --bin-dir target/ap-matrix/runs/<run>/bin --run target/ap-matrix/runs/<run>/prof/$(echo $cell | tr / -) \
      --client-cpus <4 idle cores> --server-cpus <4 idle cores> --router-cpus <router cores>
done
for cell in api/thr/p2p/8 api/thr/p2p/65536 api/open/p2p/0; do
  bx --host <chosen> -- perf record -g -C <client cores>,<server cores> \
      -o target/ap-matrix/runs/<run>/prof/$(echo $cell | tr / -).data -- \
      python3 scripts/host-bench/ap_matrix.py run --cells $cell --reps 3 \
      --bin-dir target/ap-matrix/runs/<run>/bin --run target/ap-matrix/runs/<run>/prof/$(echo $cell | tr / -) \
      --client-cpus <client cores> --server-cpus <server cores> --router-cpus <4 idle cores>
done
perf report --no-children --sort dso,sym -i target/ap-matrix/runs/<run>/prof/<cell>.data
```

Each profile records both arms (they alternate within the run); the report is read per arm by the
process names, and its shares per crate and module are committed beside the reading. AP-4, AP-5, AP-7
and AP-11 take their expected figures from it.

**M3. The heap by allocation site**, with the programs of M1:

```sh
bx --host <chosen> -- python3 scripts/host-bench/heap_sites.py run \
    --bin-dir target/ap-matrix/runs/<run>/bin --run target/ap-matrix/runs/<run>/heap-sites \
    --arms W,U --size 1024 --seconds 30 \
    --router-cpus <router cores> --server-cpus <server cores> --client-cpus <client cores>
```

**M4. The router's exact allocation count**, any host (it is the same on every host), from `crates/`:

```sh
bx -- cargo test --release -p wz-runtime-tokio --features routing-router-hat \
    --test router_hot_path_cost -- --nocapture
```

It prints one `HOTPATH` line per case and fails on any figure that differs from its `BUDGET`, falling
ones included; AP-2 moves its figures.

## 5. What this note does not claim

- No figure here was measured for it. R1's medians are not in the tree; section 1 gives the held bounds.
- That the loss of any G1 or G2 row lies where section 2 lists costs: the lists are of operations the
  source performs per message, and their shares are M2's to read. Section 2.1 rules out one candidate by a
  committed measurement (the uncongested allocations at 16 subscribers).
- That AP-1 to AP-3 move a row out of LOSS: each removes a lock or an allocation the target does not
  have, and none is expected to be more than a few percent of a row.
- The expected figures of AP-6 to AP-9 are targets the structure allows, not predictions; each is judged
  by the next run after it lands.
